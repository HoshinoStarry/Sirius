use anyhow::{bail, Context, Result};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair as RingKeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const APK_SIG_BLOCK_MAGIC: &[u8; 16] = b"APK Sig Block 42";
const APK_SIGNATURE_SCHEME_V2_BLOCK_ID: u32 = 0x7109_871a;
const VERITY_PADDING_BLOCK_ID: u32 = 0x4272_6577;
const SIG_ECDSA_WITH_SHA256: u32 = 0x0201;
const CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB

// SubjectPublicKeyInfo ASN.1 DER prefix for uncompressed ECDSA P-256 (26 bytes + 65-byte point = 91 bytes)
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

pub struct ApkSigningKey {
    pub key_pair: EcdsaKeyPair,
    pub cert_der: Vec<u8>,
    pub spki_der: Vec<u8>,
    pub cert_sha256: String,
}

impl ApkSigningKey {
    pub fn load_or_generate(clients_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(clients_dir)?;
        let key_path = clients_dir.join("android_signing_key.pkcs8.der");
        let cert_path = clients_dir.join("android_signing_cert.der");

        let (pkcs8_der, cert_der) = if key_path.is_file() && cert_path.is_file() {
            (std::fs::read(&key_path)?, std::fs::read(&cert_path)?)
        } else {
            let mut params = CertificateParams::default();
            let mut dn = DistinguishedName::new();
            dn.push(DnType::CommonName, "Sirius Client Patcher");
            dn.push(DnType::OrganizationName, "Sirius");
            params.distinguished_name = dn;
            // Fixed wide validity window so generated APKs stay valid across decades
            params.not_before = rcgen::date_time_ymd(2024, 1, 1);
            params.not_after = rcgen::date_time_ymd(2054, 1, 1);

            let kp = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
                .context("failed to generate ECDSA P-256 signing key")?;
            let cert = params
                .self_signed(&kp)
                .context("failed to self-sign Android signing cert")?;
            let pkcs8 = kp.serialize_der();
            let cert_bytes = cert.der().to_vec();

            std::fs::write(&key_path, &pkcs8)?;
            std::fs::write(&cert_path, &cert_bytes)?;
            (pkcs8, cert_bytes)
        };

        Self::from_der(&pkcs8_der, &cert_der)
    }

    pub fn from_der(pkcs8_der: &[u8], cert_der: &[u8]) -> Result<Self> {
        let rng = SystemRandom::new();
        let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8_der, &rng)
            .map_err(|e| anyhow::anyhow!("invalid PKCS#8 ECDSA P-256 key: {e:?}"))?;

        let pub_bytes = key_pair.public_key().as_ref();
        if pub_bytes.len() != 65 || pub_bytes[0] != 0x04 {
            bail!("unexpected P-256 public key format (len={})", pub_bytes.len());
        }
        let mut spki_der = Vec::with_capacity(P256_SPKI_PREFIX.len() + pub_bytes.len());
        spki_der.extend_from_slice(&P256_SPKI_PREFIX);
        spki_der.extend_from_slice(pub_bytes);

        // Verify byte-for-byte match against X.509 certificate SPKI
        if !cert_der.windows(spki_der.len()).any(|w| w == spki_der.as_slice()) {
            bail!("SPKI DER mismatch with X.509 certificate");
        }

        let cert_sha256 = hex::encode(Sha256::digest(cert_der));
        Ok(Self {
            key_pair,
            cert_der: cert_der.to_vec(),
            spki_der,
            cert_sha256,
        })
    }
}

fn push_len_prefixed(dst: &mut Vec<u8>, bytes: &[u8]) {
    dst.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    dst.extend_from_slice(bytes);
}

fn hash_chunk(chunk: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update([0xa5u8]);
    h.update(&(chunk.len() as u32).to_le_bytes());
    h.update(chunk);
    h.finalize().into()
}

fn compute_content_digest(
    file: &mut File,
    section1_end: u64,
    cd_bytes: &[u8],
    eocd_bytes: &[u8],
) -> Result<[u8; 32]> {
    if eocd_bytes.len() < 22 {
        bail!("invalid EOCD length {}", eocd_bytes.len());
    }

    // Per APK Signature Scheme v2 spec, Section 4 (EOCD) must have its cd_offset set to
    // the offset of the APK Signing Block (i.e. section1_end) before computing digests.
    let mut eocd_for_digest = eocd_bytes.to_vec();
    eocd_for_digest[16..20].copy_from_slice(&(section1_end as u32).to_le_bytes());

    let mut chunk_digests: Vec<[u8; 32]> = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    let mut remaining = section1_end;
    let mut buf = vec![0u8; CHUNK_SIZE];
    while remaining > 0 {
        let to_read = remaining.min(CHUNK_SIZE as u64) as usize;
        file.read_exact(&mut buf[..to_read])?;
        chunk_digests.push(hash_chunk(&buf[..to_read]));
        remaining -= to_read as u64;
    }

    if cd_bytes.is_empty() {
        chunk_digests.push(hash_chunk(&[]));
    } else {
        for chunk in cd_bytes.chunks(CHUNK_SIZE) {
            chunk_digests.push(hash_chunk(chunk));
        }
    }

    for chunk in eocd_for_digest.chunks(CHUNK_SIZE) {
        chunk_digests.push(hash_chunk(chunk));
    }

    let mut top = Sha256::new();
    top.update([0x5au8]);
    top.update(&(chunk_digests.len() as u32).to_le_bytes());
    for d in &chunk_digests {
        top.update(d);
    }
    Ok(top.finalize().into())
}

fn build_v2_signing_block(top_digest: &[u8; 32], key: &ApkSigningKey) -> Result<Vec<u8>> {
    // 1. signed_data
    let mut digest_entry = Vec::new();
    digest_entry.extend_from_slice(&SIG_ECDSA_WITH_SHA256.to_le_bytes());
    push_len_prefixed(&mut digest_entry, top_digest);
    let mut digests = Vec::new();
    push_len_prefixed(&mut digests, &digest_entry);

    let mut certs = Vec::new();
    push_len_prefixed(&mut certs, &key.cert_der);

    let mut signed_data = Vec::new();
    push_len_prefixed(&mut signed_data, &digests);
    push_len_prefixed(&mut signed_data, &certs);
    push_len_prefixed(&mut signed_data, &[]); // additional attributes

    // 2. sign signed_data
    let rng = SystemRandom::new();
    let sig = key
        .key_pair
        .sign(&rng, &signed_data)
        .map_err(|e| anyhow::anyhow!("ECDSA signing failed: {e:?}"))?;

    let mut sig_entry = Vec::new();
    sig_entry.extend_from_slice(&SIG_ECDSA_WITH_SHA256.to_le_bytes());
    push_len_prefixed(&mut sig_entry, sig.as_ref());
    let mut signatures = Vec::new();
    push_len_prefixed(&mut signatures, &sig_entry);

    // 3. signer
    let mut signer = Vec::new();
    push_len_prefixed(&mut signer, &signed_data);
    push_len_prefixed(&mut signer, &signatures);
    push_len_prefixed(&mut signer, &key.spki_der);

    let mut signers = Vec::new();
    push_len_prefixed(&mut signers, &signer);
    let mut v2_value = Vec::new();
    push_len_prefixed(&mut v2_value, &signers);

    // 4. ID-value pair for APK Signature Scheme v2
    let pair_len = 4u64 + v2_value.len() as u64;
    let mut pairs = Vec::with_capacity(8 + pair_len as usize);
    pairs.extend_from_slice(&pair_len.to_le_bytes());
    pairs.extend_from_slice(&APK_SIGNATURE_SCHEME_V2_BLOCK_ID.to_le_bytes());
    pairs.extend_from_slice(&v2_value);

    // Optional 4096-byte alignment padding pair
    let base_total = 8 + pairs.len() + 8 + 16;
    let rem = base_total % 4096;
    if rem != 0 {
        let mut needed = 4096 - rem;
        if needed < 12 {
            needed += 4096;
        }
        let pad_val_len = needed - 12;
        let pad_pair_len = 4u64 + pad_val_len as u64;
        pairs.extend_from_slice(&pad_pair_len.to_le_bytes());
        pairs.extend_from_slice(&VERITY_PADDING_BLOCK_ID.to_le_bytes());
        pairs.resize(pairs.len() + pad_val_len, 0);
    }

    let size_of_block = (pairs.len() + 8 + 16) as u64;
    let mut block = Vec::with_capacity(8 + size_of_block as usize);
    block.extend_from_slice(&size_of_block.to_le_bytes());
    block.extend_from_slice(&pairs);
    block.extend_from_slice(&size_of_block.to_le_bytes());
    block.extend_from_slice(APK_SIG_BLOCK_MAGIC);
    Ok(block)
}

pub fn sign_apk_v2(
    file: &mut File,
    section1_end: u64,
    cd_bytes: &[u8],
    eocd_bytes: &[u8],
    key: &ApkSigningKey,
) -> Result<()> {
    let top_digest = compute_content_digest(file, section1_end, cd_bytes, eocd_bytes)?;
    let sig_block = build_v2_signing_block(&top_digest, key)?;

    let new_cd_offset = section1_end + sig_block.len() as u64;
    if new_cd_offset > u32::MAX as u64 {
        bail!("signed APK Central Directory offset exceeds 4 GiB");
    }

    let mut final_eocd = eocd_bytes.to_vec();
    final_eocd[16..20].copy_from_slice(&(new_cd_offset as u32).to_le_bytes());

    file.seek(SeekFrom::Start(section1_end))?;
    file.write_all(&sig_block)?;
    file.write_all(cd_bytes)?;
    file.write_all(&final_eocd)?;
    let end_pos = file.stream_position()?;
    file.set_len(end_pos)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_patcher::zip_io::{AlignedZipWriter, ZipReader};
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};
    use std::io::Cursor;

    #[test]
    fn generates_key_signs_apk_v2_and_verifies_signature() {
        let dir = std::env::temp_dir().join(format!(
            "sod_apk_sign_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let key = ApkSigningKey::load_or_generate(&dir).unwrap();
        assert_eq!(key.spki_der.len(), 91);

        // Reload from disk to test persistence
        let key2 = ApkSigningKey::load_or_generate(&dir).unwrap();
        assert_eq!(key.cert_sha256, key2.cert_sha256);

        let apk_path = dir.join("test.apk");
        let file = File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(true)
            .open(&apk_path)
            .unwrap();
        let mut zw = AlignedZipWriter::new(file).unwrap();
        zw.write_stored_entry("resources.arsc", b"ARSC_DUMMY_DATA", 0, 0, 0, 4)
            .unwrap();
        zw.write_deflated_entry("AndroidManifest.xml", b"MANIFEST_DUMMY", 0, 0, 0)
            .unwrap();
        let (mut file, sec1_end, cd, eocd) = zw.finish_for_apk_signing().unwrap();
        sign_apk_v2(&mut file, sec1_end, &cd, &eocd, &key2).unwrap();
        drop(file);

        // Read back with ZipReader to ensure ZIP structure stays intact
        let all_bytes = std::fs::read(&apk_path).unwrap();
        let mut zr = ZipReader::new(Cursor::new(&all_bytes[..])).unwrap();
        assert_eq!(zr.entries().len(), 2);
        let entry = zr.find_entry("AndroidManifest.xml").unwrap();
        assert_eq!(zr.read_decompressed(&entry).unwrap(), b"MANIFEST_DUMMY");

        // Verify APK Signing Block magic right before Central Directory
        let magic_start = sec1_end as usize + {
            // Find CD offset from EOCD
            let eocd_off = all_bytes.len() - 22;
            u32::from_le_bytes(all_bytes[eocd_off + 16..eocd_off + 20].try_into().unwrap()) as usize
        } - sec1_end as usize
            - 16;
        assert_eq!(&all_bytes[magic_start..magic_start + 16], APK_SIG_BLOCK_MAGIC);

        // Verify ECDSA signature inside v2 block with ring
        let block_size =
            u64::from_le_bytes(all_bytes[sec1_end as usize..sec1_end as usize + 8].try_into().unwrap());
        assert_eq!((8 + block_size) % 4096, 0);
        let first_pair_len = u64::from_le_bytes(
            all_bytes[sec1_end as usize + 8..sec1_end as usize + 16]
                .try_into()
                .unwrap(),
        );
        let id = u32::from_le_bytes(
            all_bytes[sec1_end as usize + 16..sec1_end as usize + 20]
                .try_into()
                .unwrap(),
        );
        assert_eq!(id, APK_SIGNATURE_SCHEME_V2_BLOCK_ID);
        let v2_val = &all_bytes[sec1_end as usize + 20..sec1_end as usize + 16 + first_pair_len as usize];
        let signers_len = u32::from_le_bytes(v2_val[0..4].try_into().unwrap()) as usize;
        let signers = &v2_val[4..4 + signers_len];
        let signer_len = u32::from_le_bytes(signers[0..4].try_into().unwrap()) as usize;
        let signer = &signers[4..4 + signer_len];
        let sd_len = u32::from_le_bytes(signer[0..4].try_into().unwrap()) as usize;
        let signed_data = &signer[4..4 + sd_len];
        let sigs_off = 4 + sd_len;
        let sigs_len = u32::from_le_bytes(signer[sigs_off..sigs_off + 4].try_into().unwrap()) as usize;
        let sigs = &signer[sigs_off + 4..sigs_off + 4 + sigs_len];
        let sig_entry_len = u32::from_le_bytes(sigs[0..4].try_into().unwrap()) as usize;
        let sig_entry = &sigs[4..4 + sig_entry_len];
        let sig_len = u32::from_le_bytes(sig_entry[4..8].try_into().unwrap()) as usize;
        let sig_bytes = &sig_entry[8..8 + sig_len];

        let verifier = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key2.key_pair.public_key().as_ref());
        verifier.verify(signed_data, sig_bytes).unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
}
