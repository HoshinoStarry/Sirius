use axum::http::HeaderMap;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ciborium::Value as CborValue;
use rand::RngCore;
use reqwest::Url;
use ring::signature::{
    UnparsedPublicKey, ECDSA_P256_SHA256_ASN1, ED25519, RSA_PKCS1_2048_8192_SHA256,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CHALLENGE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
pub struct PasskeyChallenge {
    pub kind: String,
    pub web_user_id: Option<i64>,
    pub challenge_b64u: String,
    pub rp_id: String,
    pub origin: String,
    pub created_at: Instant,
}

#[derive(Debug, Clone)]
pub struct VerifiedRegistration {
    pub credential_id: String,
    pub public_key_cose: String,
    pub alg: i32,
    pub sign_count: u32,
}

static CHALLENGE_STORE: OnceLock<Mutex<HashMap<String, PasskeyChallenge>>> = OnceLock::new();

fn challenge_map() -> &'static Mutex<HashMap<String, PasskeyChallenge>> {
    CHALLENGE_STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn random_b64u(len: usize) -> String {
    let mut buf = vec![0u8; len];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(&buf)
}

pub fn create_challenge(
    kind: &str,
    web_user_id: Option<i64>,
    rp_id: String,
    origin: String,
) -> (String, String) {
    let challenge_id = random_b64u(18);
    let challenge_b64u = random_b64u(32);
    let now = Instant::now();
    let entry = PasskeyChallenge {
        kind: kind.to_string(),
        web_user_id,
        challenge_b64u: challenge_b64u.clone(),
        rp_id,
        origin,
        created_at: now,
    };
    let mut guard = challenge_map().lock().unwrap_or_else(|p| p.into_inner());
    guard.retain(|_, v| now.duration_since(v.created_at) < CHALLENGE_TTL);
    if guard.len() > 2048 {
        guard.clear();
    }
    guard.insert(challenge_id.clone(), entry);
    (challenge_id, challenge_b64u)
}

pub fn consume_challenge(
    challenge_id: &str,
    expected_kind: &str,
    expected_user_id: Option<i64>,
) -> std::result::Result<PasskeyChallenge, String> {
    let cid = challenge_id.trim();
    if cid.is_empty() {
        return Err("missing passkey challenge_id".to_string());
    }
    let now = Instant::now();
    let entry = {
        let mut guard = challenge_map().lock().unwrap_or_else(|p| p.into_inner());
        guard.retain(|_, v| now.duration_since(v.created_at) < CHALLENGE_TTL);
        guard.remove(cid)
    };
    let Some(ch) = entry else {
        return Err("passkey challenge expired or invalid".to_string());
    };
    if ch.kind != expected_kind {
        return Err("passkey challenge type mismatch".to_string());
    }
    if expected_user_id.is_some() && ch.web_user_id != expected_user_id {
        return Err("passkey challenge user mismatch".to_string());
    }
    Ok(ch)
}

fn origin_string(u: &Url) -> Option<String> {
    let host = u.host_str()?;
    let scheme = u.scheme();
    let default_port = match scheme {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    };
    Some(match (u.port(), default_port) {
        (Some(p), Some(dp)) if p != dp => format!("{scheme}://{host}:{p}"),
        _ => format!("{scheme}://{host}"),
    })
}

fn is_allowed_origin(u: &Url) -> bool {
    let Some(host) = u.host_str() else {
        return false;
    };
    match u.scheme() {
        "https" => true,
        "http" => host == "localhost" || host == "127.0.0.1",
        _ => false,
    }
}

fn host_only(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') {
        if let Some(end) = trimmed.find(']') {
            return trimmed[1..end].to_ascii_lowercase();
        }
    }
    trimmed
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

pub fn resolve_rp_and_origin(
    headers: &HeaderMap,
    public_portal_url: &str,
) -> std::result::Result<(String, String), String> {
    let req_host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(axum::http::header::HOST))
        .and_then(|v| v.to_str().ok())
        .map(host_only)
        .filter(|s| !s.is_empty());

    let portal_url = Url::parse(public_portal_url.trim()).ok();
    let portal_host = portal_url
        .as_ref()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()));

    if let Some(raw_origin) = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if let Ok(u) = Url::parse(raw_origin.trim()) {
            if is_allowed_origin(&u) {
                let oh = u.host_str().unwrap_or("").to_ascii_lowercase();
                let host_matches = req_host.as_deref() == Some(oh.as_str())
                    || portal_host.as_deref() == Some(oh.as_str())
                    || oh == "localhost"
                    || oh == "127.0.0.1";
                if host_matches {
                    if let Some(orig) = origin_string(&u) {
                        return Ok((oh, orig));
                    }
                }
            }
        }
    }

    if let Some(u) = portal_url.filter(is_allowed_origin) {
        if let (Some(h), Some(orig)) = (u.host_str(), origin_string(&u)) {
            return Ok((h.to_ascii_lowercase(), orig));
        }
    }

    if let Some(h) = req_host {
        let orig = if h == "localhost" || h == "127.0.0.1" {
            let full_host = headers
                .get("x-forwarded-host")
                .or_else(|| headers.get(axum::http::header::HOST))
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .unwrap_or(&h);
            format!("http://{full_host}")
        } else {
            format!("https://{h}")
        };
        return Ok((h, orig));
    }

    Err("unable to determine WebAuthn RP ID and origin".to_string())
}

#[derive(Deserialize)]
struct ClientDataJson {
    #[serde(rename = "type")]
    typ: String,
    challenge: String,
    origin: String,
}

fn verify_client_data(
    client_data_b64u: &str,
    expected_type: &str,
    expected_challenge: &str,
    expected_origin: &str,
) -> std::result::Result<Vec<u8>, String> {
    let raw = URL_SAFE_NO_PAD
        .decode(client_data_b64u.trim())
        .map_err(|_| "invalid clientDataJSON base64url".to_string())?;
    let parsed: ClientDataJson =
        serde_json::from_slice(&raw).map_err(|_| "invalid clientDataJSON payload".to_string())?;
    if parsed.typ != expected_type {
        return Err("clientDataJSON type mismatch".to_string());
    }
    if parsed.challenge != expected_challenge {
        return Err("clientDataJSON challenge mismatch".to_string());
    }
    if parsed.origin.trim_end_matches('/') != expected_origin.trim_end_matches('/') {
        return Err(format!(
            "passkey origin mismatch (got {}, expected {expected_origin})",
            parsed.origin
        ));
    }
    Ok(raw)
}

fn cbor_map_get<'a>(entries: &'a [(CborValue, CborValue)], key: i128) -> Option<&'a CborValue> {
    entries.iter().find_map(|(k, v)| match k {
        CborValue::Integer(n) if i128::from(*n) == key => Some(v),
        _ => None,
    })
}

fn cbor_map_get_text<'a>(entries: &'a [(CborValue, CborValue)], key: &str) -> Option<&'a CborValue> {
    entries.iter().find_map(|(k, v)| match k {
        CborValue::Text(s) if s == key => Some(v),
        _ => None,
    })
}

fn cbor_int(v: &CborValue) -> Option<i128> {
    match v {
        CborValue::Integer(n) => Some(i128::from(*n)),
        _ => None,
    }
}

fn cbor_bytes(v: &CborValue) -> Option<&[u8]> {
    match v {
        CborValue::Bytes(b) => Some(b.as_slice()),
        _ => None,
    }
}

fn validate_cose_public_key(cose_bytes: &[u8]) -> std::result::Result<(i32, Vec<u8>), String> {
    let val: CborValue = ciborium::from_reader(cose_bytes)
        .map_err(|_| "invalid COSE public key CBOR".to_string())?;
    let CborValue::Map(entries) = &val else {
        return Err("COSE public key must be a CBOR map".to_string());
    };
    let kty = cbor_map_get(entries, 1)
        .and_then(cbor_int)
        .ok_or_else(|| "COSE key missing kty".to_string())?;
    let alg = cbor_map_get(entries, 3)
        .and_then(cbor_int)
        .ok_or_else(|| "COSE key missing alg".to_string())?;

    let alg_i32 = i32::try_from(alg).map_err(|_| "invalid COSE alg".to_string())?;
    let canonical_bytes = match (kty, alg_i32) {
        // EC2 P-256 ES256
        (2, -7) => {
            let crv = cbor_map_get(entries, -1).and_then(cbor_int);
            let x = cbor_map_get(entries, -2).and_then(cbor_bytes);
            let y = cbor_map_get(entries, -3).and_then(cbor_bytes);
            if crv != Some(1) {
                return Err("unsupported EC2 curve for ES256".to_string());
            }
            let (Some(x), Some(y)) = (x, y) else {
                return Err("EC2 key missing x/y coordinates".to_string());
            };
            if x.len() != 32 || y.len() != 32 {
                return Err("invalid P-256 coordinate length".to_string());
            }
            let mut out = Vec::with_capacity(65);
            out.push(0x04);
            out.extend_from_slice(x);
            out.extend_from_slice(y);
            out
        }
        // OKP Ed25519 EdDSA
        (1, -8) => {
            let crv = cbor_map_get(entries, -1).and_then(cbor_int);
            let x = cbor_map_get(entries, -2).and_then(cbor_bytes);
            if crv != Some(6) {
                return Err("unsupported OKP curve for EdDSA".to_string());
            }
            let Some(x) = x else {
                return Err("OKP key missing public bytes".to_string());
            };
            if x.len() != 32 {
                return Err("invalid Ed25519 public key length".to_string());
            }
            x.to_vec()
        }
        // RSA RS256 -> ASN.1 DER RSAPublicKey SEQUENCE { INTEGER n, INTEGER e }
        (3, -257) => {
            let n = cbor_map_get(entries, -1)
                .and_then(cbor_bytes)
                .ok_or_else(|| "RSA key missing modulus".to_string())?;
            let e = cbor_map_get(entries, -2)
                .and_then(cbor_bytes)
                .ok_or_else(|| "RSA key missing exponent".to_string())?;
            encode_rsa_public_key_der(n, e)
        }
        _ => {
            return Err(format!("unsupported passkey algorithm kty={kty} alg={alg_i32}"));
        }
    };
    Ok((alg_i32, canonical_bytes))
}

fn der_len(len: usize, out: &mut Vec<u8>) {
    if len < 0x80 {
        out.push(len as u8);
    } else if len <= 0xff {
        out.push(0x81);
        out.push(len as u8);
    } else {
        out.push(0x82);
        out.push((len >> 8) as u8);
        out.push(len as u8);
    }
}

fn der_uint(bytes: &[u8], out: &mut Vec<u8>) {
    let trimmed = match bytes.iter().position(|&b| b != 0) {
        Some(idx) => &bytes[idx..],
        None => &[0u8][..],
    };
    let needs_pad = trimmed.first().map(|&b| b & 0x80 != 0).unwrap_or(false);
    out.push(0x02);
    der_len(trimmed.len() + usize::from(needs_pad), out);
    if needs_pad {
        out.push(0x00);
    }
    out.extend_from_slice(trimmed);
}

fn encode_rsa_public_key_der(n: &[u8], e: &[u8]) -> Vec<u8> {
    let mut seq_body = Vec::new();
    der_uint(n, &mut seq_body);
    der_uint(e, &mut seq_body);
    let mut out = Vec::with_capacity(4 + seq_body.len());
    out.push(0x30);
    der_len(seq_body.len(), &mut out);
    out.extend_from_slice(&seq_body);
    out
}

pub fn verify_registration_response(
    challenge: &PasskeyChallenge,
    client_data_b64u: &str,
    attestation_b64u: &str,
) -> std::result::Result<VerifiedRegistration, String> {
    verify_client_data(
        client_data_b64u,
        "webauthn.create",
        &challenge.challenge_b64u,
        &challenge.origin,
    )?;

    let att_bytes = URL_SAFE_NO_PAD
        .decode(attestation_b64u.trim())
        .map_err(|_| "invalid attestationObject base64url".to_string())?;
    let att_val: CborValue = ciborium::from_reader(att_bytes.as_slice())
        .map_err(|_| "invalid attestationObject CBOR".to_string())?;
    let CborValue::Map(att_entries) = &att_val else {
        return Err("attestationObject must be a CBOR map".to_string());
    };
    let auth_data = cbor_map_get_text(att_entries, "authData")
        .and_then(cbor_bytes)
        .ok_or_else(|| "attestationObject missing authData".to_string())?;

    if auth_data.len() < 55 {
        return Err("authData too short for attested credential".to_string());
    }
    let expected_rp_hash = Sha256::digest(challenge.rp_id.as_bytes());
    if auth_data[0..32] != expected_rp_hash[..] {
        return Err("authenticator rpIdHash mismatch".to_string());
    }
    let flags = auth_data[32];
    if flags & 0x01 == 0 {
        return Err("user presence flag not set".to_string());
    }
    if flags & 0x40 == 0 {
        return Err("attested credential data flag not set".to_string());
    }
    let sign_count = u32::from_be_bytes([auth_data[33], auth_data[34], auth_data[35], auth_data[36]]);
    let cred_id_len = u16::from_be_bytes([auth_data[53], auth_data[54]]) as usize;
    if cred_id_len == 0 || auth_data.len() < 55 + cred_id_len {
        return Err("invalid credential ID length in authData".to_string());
    }
    let cred_id = &auth_data[55..55 + cred_id_len];
    let cose_bytes = &auth_data[55 + cred_id_len..];
    if cose_bytes.is_empty() {
        return Err("missing COSE public key in authData".to_string());
    }

    let (alg, _) = validate_cose_public_key(cose_bytes)?;
    Ok(VerifiedRegistration {
        credential_id: URL_SAFE_NO_PAD.encode(cred_id),
        public_key_cose: URL_SAFE_NO_PAD.encode(cose_bytes),
        alg,
        sign_count,
    })
}

pub fn verify_authentication_response(
    challenge: &PasskeyChallenge,
    stored_cose_b64u: &str,
    stored_sign_count: u32,
    client_data_b64u: &str,
    auth_data_b64u: &str,
    signature_b64u: &str,
) -> std::result::Result<u32, String> {
    let client_data_raw = verify_client_data(
        client_data_b64u,
        "webauthn.get",
        &challenge.challenge_b64u,
        &challenge.origin,
    )?;

    let auth_data = URL_SAFE_NO_PAD
        .decode(auth_data_b64u.trim())
        .map_err(|_| "invalid authenticatorData base64url".to_string())?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature_b64u.trim())
        .map_err(|_| "invalid signature base64url".to_string())?;

    if auth_data.len() < 37 {
        return Err("authenticatorData too short".to_string());
    }
    let expected_rp_hash = Sha256::digest(challenge.rp_id.as_bytes());
    if auth_data[0..32] != expected_rp_hash[..] {
        return Err("authenticator rpIdHash mismatch".to_string());
    }
    let flags = auth_data[32];
    if flags & 0x01 == 0 {
        return Err("user presence flag not set".to_string());
    }
    let new_sign_count =
        u32::from_be_bytes([auth_data[33], auth_data[34], auth_data[35], auth_data[36]]);
    if stored_sign_count > 0 && new_sign_count > 0 && new_sign_count <= stored_sign_count {
        return Err("passkey sign_count did not increment (possible clone)".to_string());
    }

    let stored_cose = URL_SAFE_NO_PAD
        .decode(stored_cose_b64u.trim())
        .map_err(|_| "corrupt stored passkey public key".to_string())?;
    let (alg, key_bytes) = validate_cose_public_key(&stored_cose)?;

    let client_hash = Sha256::digest(&client_data_raw);
    let mut signed_msg = Vec::with_capacity(auth_data.len() + 32);
    signed_msg.extend_from_slice(&auth_data);
    signed_msg.extend_from_slice(&client_hash);

    let verified = match alg {
        -7 => UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &key_bytes)
            .verify(&signed_msg, &signature),
        -8 => UnparsedPublicKey::new(&ED25519, &key_bytes).verify(&signed_msg, &signature),
        -257 => UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &key_bytes)
            .verify(&signed_msg, &signature),
        _ => return Err("unsupported stored passkey algorithm".to_string()),
    };
    verified.map_err(|_| "passkey signature verification failed".to_string())?;

    Ok(new_sign_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{
        EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING,
    };

    fn make_cose_ec2(pub_uncompressed: &[u8]) -> Vec<u8> {
        assert_eq!(pub_uncompressed.len(), 65);
        assert_eq!(pub_uncompressed[0], 0x04);
        let map = CborValue::Map(vec![
            (CborValue::Integer(1.into()), CborValue::Integer(2.into())),
            (CborValue::Integer(3.into()), CborValue::Integer((-7).into())),
            (CborValue::Integer((-1).into()), CborValue::Integer(1.into())),
            (
                CborValue::Integer((-2).into()),
                CborValue::Bytes(pub_uncompressed[1..33].to_vec()),
            ),
            (
                CborValue::Integer((-3).into()),
                CborValue::Bytes(pub_uncompressed[33..65].to_vec()),
            ),
        ]);
        let mut out = Vec::new();
        ciborium::into_writer(&map, &mut out).unwrap();
        out
    }

    fn make_cose_ed25519(pub_bytes: &[u8]) -> Vec<u8> {
        assert_eq!(pub_bytes.len(), 32);
        let map = CborValue::Map(vec![
            (CborValue::Integer(1.into()), CborValue::Integer(1.into())),
            (CborValue::Integer(3.into()), CborValue::Integer((-8).into())),
            (CborValue::Integer((-1).into()), CborValue::Integer(6.into())),
            (
                CborValue::Integer((-2).into()),
                CborValue::Bytes(pub_bytes.to_vec()),
            ),
        ]);
        let mut out = Vec::new();
        ciborium::into_writer(&map, &mut out).unwrap();
        out
    }

    fn make_attestation(rp_id: &str, cred_id: &[u8], cose_key: &[u8], sign_count: u32) -> String {
        let mut auth_data = Vec::new();
        auth_data.extend_from_slice(&Sha256::digest(rp_id.as_bytes()));
        auth_data.push(0x45); // UP | UV | AT
        auth_data.extend_from_slice(&sign_count.to_be_bytes());
        auth_data.extend_from_slice(&[0u8; 16]); // AAGUID
        auth_data.extend_from_slice(&(cred_id.len() as u16).to_be_bytes());
        auth_data.extend_from_slice(cred_id);
        auth_data.extend_from_slice(cose_key);
        let obj = CborValue::Map(vec![
            (
                CborValue::Text("fmt".to_string()),
                CborValue::Text("none".to_string()),
            ),
            (
                CborValue::Text("attStmt".to_string()),
                CborValue::Map(vec![]),
            ),
            (
                CborValue::Text("authData".to_string()),
                CborValue::Bytes(auth_data),
            ),
        ]);
        let mut cbor_out = Vec::new();
        ciborium::into_writer(&obj, &mut cbor_out).unwrap();
        URL_SAFE_NO_PAD.encode(cbor_out)
    }

    #[test]
    fn es256_and_ed25519_registration_and_assertion_roundtrip() {
        let rng = SystemRandom::new();
        let pkcs8_ec = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let ec_kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8_ec.as_ref(), &rng).unwrap();
        let cose_ec = make_cose_ec2(ec_kp.public_key().as_ref());

        let (cid_reg, ch_reg) = create_challenge(
            "register",
            Some(1),
            "sirius.hoshino.games".to_string(),
            "https://sirius.hoshino.games".to_string(),
        );
        let ch = consume_challenge(&cid_reg, "register", Some(1)).unwrap();
        let cd_reg = URL_SAFE_NO_PAD.encode(
            serde_json::json!({
                "type": "webauthn.create",
                "challenge": ch_reg,
                "origin": "https://sirius.hoshino.games"
            })
            .to_string()
            .as_bytes(),
        );
        let att_ec = make_attestation("sirius.hoshino.games", b"cred-ec-1", &cose_ec, 1);
        let reg_ec = verify_registration_response(&ch, &cd_reg, &att_ec).unwrap();
        assert_eq!(reg_ec.alg, -7);
        assert_eq!(reg_ec.sign_count, 1);

        // Login assertion ES256
        let (cid_log, ch_log) = create_challenge(
            "login",
            None,
            "sirius.hoshino.games".to_string(),
            "https://sirius.hoshino.games".to_string(),
        );
        let ch2 = consume_challenge(&cid_log, "login", None).unwrap();
        let cd_get_raw = serde_json::json!({
            "type": "webauthn.get",
            "challenge": ch_log,
            "origin": "https://sirius.hoshino.games"
        })
        .to_string()
        .into_bytes();
        let cd_get = URL_SAFE_NO_PAD.encode(&cd_get_raw);
        let mut auth_data_get = Vec::new();
        auth_data_get.extend_from_slice(&Sha256::digest(b"sirius.hoshino.games"));
        auth_data_get.push(0x05);
        auth_data_get.extend_from_slice(&2u32.to_be_bytes());
        let mut signed_msg = auth_data_get.clone();
        signed_msg.extend_from_slice(&Sha256::digest(&cd_get_raw));
        let sig_ec = ec_kp.sign(&rng, &signed_msg).unwrap();
        let new_cnt = verify_authentication_response(
            &ch2,
            &reg_ec.public_key_cose,
            1,
            &cd_get,
            &URL_SAFE_NO_PAD.encode(&auth_data_get),
            &URL_SAFE_NO_PAD.encode(sig_ec.as_ref()),
        )
        .unwrap();
        assert_eq!(new_cnt, 2);

        // Cloned authenticator sign_count rejection
        assert!(verify_authentication_response(
            &ch2,
            &reg_ec.public_key_cose,
            2,
            &cd_get,
            &URL_SAFE_NO_PAD.encode(&auth_data_get),
            &URL_SAFE_NO_PAD.encode(sig_ec.as_ref()),
        )
        .is_err());

        // Ed25519 roundtrip
        let pkcs8_ed = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let ed_kp = Ed25519KeyPair::from_pkcs8(pkcs8_ed.as_ref()).unwrap();
        let cose_ed = make_cose_ed25519(ed_kp.public_key().as_ref());
        let att_ed = make_attestation("sirius.hoshino.games", b"cred-ed-1", &cose_ed, 0);
        let reg_ed = verify_registration_response(&ch, &cd_reg, &att_ed).unwrap();
        assert_eq!(reg_ed.alg, -8);

        let sig_ed = ed_kp.sign(&signed_msg);
        assert_eq!(
            verify_authentication_response(
                &ch2,
                &reg_ed.public_key_cose,
                0,
                &cd_get,
                &URL_SAFE_NO_PAD.encode(&auth_data_get),
                &URL_SAFE_NO_PAD.encode(sig_ed.as_ref()),
            )
            .unwrap(),
            2
        );

        // Wrong origin rejected
        let bad_cd = URL_SAFE_NO_PAD.encode(
            serde_json::json!({
                "type": "webauthn.get",
                "challenge": ch2.challenge_b64u,
                "origin": "https://evil.example.com"
            })
            .to_string()
            .as_bytes(),
        );
        assert!(verify_authentication_response(
            &ch2,
            &reg_ed.public_key_cose,
            0,
            &bad_cd,
            &URL_SAFE_NO_PAD.encode(&auth_data_get),
            &URL_SAFE_NO_PAD.encode(sig_ed.as_ref()),
        )
        .is_err());
    }
}
