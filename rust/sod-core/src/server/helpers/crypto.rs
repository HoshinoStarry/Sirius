//! Exact Rust port of server-of-dreams/helpers/crypto.py (AES-256-CBC + Brotli)

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use anyhow::{bail, Result};
use std::io::{Read, Write};

type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;
type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;

pub const NOTATION_KEY: &[u8; 32] = b"k8teTB%QH.v-hY+e)7wees8bxYSLQdAg";
pub const MUSIC_CONFIG_KEY: &[u8; 32] = b"X)|9Vs+&AB5qKBrzqWq)quqEjFug8LaK";

pub fn decrypt_aes(content: &[u8], key: &[u8; 32]) -> Result<Vec<u8>> {
    if content.len() < 16 {
        bail!("AES ciphertext too short");
    }
    let (iv, ct) = content.split_at(16);
    let mut buf = ct.to_vec();
    let dec = Aes256CbcDec::new(key.into(), iv.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|e| anyhow::anyhow!("AES decrypt failed: {e:?}"))?;
    Ok(dec.to_vec())
}

pub fn encrypt_aes(plaintext: &[u8], key: &[u8; 32], iv: Option<[u8; 16]>) -> Result<Vec<u8>> {
    let iv = iv.unwrap_or_else(rand::random);
    let mut buf = vec![0u8; plaintext.len() + 16];
    buf[..plaintext.len()].copy_from_slice(plaintext);
    let ct_len = Aes256CbcEnc::new(key.into(), (&iv).into())
        .encrypt_padded_mut::<Pkcs7>(&mut buf, plaintext.len())
        .map_err(|e| anyhow::anyhow!("AES encrypt failed: {e:?}"))?
        .len();
    let mut out = Vec::with_capacity(16 + ct_len);
    out.extend_from_slice(&iv);
    out.extend_from_slice(&buf[..ct_len]);
    Ok(out)
}

pub fn decrypt_notation(content: &[u8]) -> Result<Vec<u8>> {
    let compressed = decrypt_aes(content, NOTATION_KEY)?;
    let mut out = Vec::new();
    let mut dec = brotli::Decompressor::new(compressed.as_slice(), 4096);
    dec.read_to_end(&mut out)?;
    Ok(out)
}

pub fn encrypt_notation(data: &[u8]) -> Result<Vec<u8>> {
    let mut compressed = Vec::new();
    {
        let mut comp = brotli::CompressorWriter::new(&mut compressed, 4096, 5, 22);
        comp.write_all(data)?;
        comp.flush()?;
    }
    encrypt_aes(&compressed, NOTATION_KEY, None)
}
