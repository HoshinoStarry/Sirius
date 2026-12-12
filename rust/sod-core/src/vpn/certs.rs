use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    IsCa, KeyPair, KeyUsagePurpose, SanType,
};
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tokio_rustls::TlsAcceptor;

static CRYPTO_INIT: OnceLock<()> = OnceLock::new();

pub fn ensure_crypto_provider() {
    CRYPTO_INIT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

pub struct CertBundle {
    pub ca_cert_pem: String,
    pub server_cert_pem: String,
    pub server_key_pem: String,
    pub mobileconfig_xml: String,
    pub tls_acceptor: TlsAcceptor,
}

pub fn load_or_generate_certs(certs_dir: &Path) -> Result<CertBundle> {
    ensure_crypto_provider();
    std::fs::create_dir_all(certs_dir)?;

    let ca_cert_path = certs_dir.join("ca.crt");
    let ca_key_path = certs_dir.join("ca-key.pem");
    let srv_cert_path = certs_dir.join("server.pem");
    let srv_key_path = certs_dir.join("server-key.pem");

    let (ca_pem, srv_pem, srv_key_pem) = if ca_cert_path.is_file()
        && ca_key_path.is_file()
        && srv_cert_path.is_file()
        && srv_key_path.is_file()
    {
        (
            std::fs::read_to_string(&ca_cert_path)?,
            std::fs::read_to_string(&srv_cert_path)?,
            std::fs::read_to_string(&srv_key_path)?,
        )
    } else {
        let mut ca_params = CertificateParams::default();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "Sirius Local CA");
        dn.push(DnType::OrganizationName, "Sirius");
        ca_params.distinguished_name = dn;
        ca_params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let ca_key = KeyPair::generate()?;
        let ca_cert = ca_params.self_signed(&ca_key)?;

        let mut srv_params = CertificateParams::default();
        let mut sdn = DistinguishedName::new();
        sdn.push(DnType::CommonName, "*.wds-stellarium.com");
        srv_params.distinguished_name = sdn;
        srv_params.subject_alt_names = vec![
            SanType::DnsName("*.wds-stellarium.com".try_into()?),
            SanType::DnsName("lb-api.wds-stellarium.com".try_into()?),
            SanType::DnsName("assets-e.wds-stellarium.com".try_into()?),
            SanType::DnsName("lb-realtime.wds-stellarium.com".try_into()?),
            SanType::DnsName("localhost".try_into()?),
            SanType::IpAddress(IpAddr::V4([127, 0, 0, 1].into())),
            SanType::IpAddress(IpAddr::V4([198, 18, 0, 1].into())),
            SanType::IpAddress(IpAddr::V4([198, 18, 0, 2].into())),
            SanType::IpAddress(IpAddr::V4([198, 18, 0, 3].into())),
        ];
        srv_params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        srv_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let srv_key = KeyPair::generate()?;
        let srv_cert = srv_params.signed_by(&srv_key, &ca_cert, &ca_key)?;

        let ca_pem = ca_cert.pem();
        let ca_key_pem = ca_key.serialize_pem();
        let srv_pem = srv_cert.pem();
        let srv_key_pem = srv_key.serialize_pem();

        std::fs::write(&ca_cert_path, &ca_pem)?;
        std::fs::write(&ca_key_path, &ca_key_pem)?;
        std::fs::write(&srv_cert_path, &srv_pem)?;
        std::fs::write(&srv_key_path, &srv_key_pem)?;

        (ca_pem, srv_pem, srv_key_pem)
    };

    let mobileconfig_xml = build_ios_mobileconfig(&ca_pem)?;
    let tls_acceptor = build_tls_acceptor(&srv_pem, &srv_key_pem)?;

    Ok(CertBundle {
        ca_cert_pem: ca_pem,
        server_cert_pem: srv_pem,
        server_key_pem: srv_key_pem,
        mobileconfig_xml,
        tls_acceptor,
    })
}

pub fn build_tls_acceptor(cert_pem: &str, key_pem: &str) -> Result<TlsAcceptor> {
    ensure_crypto_provider();
    let mut cert_reader = std::io::BufReader::new(cert_pem.as_bytes());
    let certs: Vec<_> = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()?;
    let mut key_reader = std::io::BufReader::new(key_pem.as_bytes());
    let key = rustls_pemfile::private_key(&mut key_reader)?
        .ok_or_else(|| anyhow::anyhow!("未找到服务器私钥"))?;

    let mut config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
    // Game client uses BestHTTP/2 (h2) and HTTP/1.1
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

pub fn build_ios_mobileconfig(ca_pem: &str) -> Result<String> {
    let mut reader = std::io::BufReader::new(ca_pem.as_bytes());
    let certs: Vec<_> = rustls_pemfile::certs(&mut reader)
        .collect::<Result<Vec<_>, _>>()?;
    let der = certs
        .first()
        .ok_or_else(|| anyhow::anyhow!("CA PEM 为空"))?
        .as_ref();
    let b64 = B64.encode(der);
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadCertificateFileName</key>
      <string>sod-root-ca.cer</string>
      <key>PayloadContent</key>
      <data>{b64}</data>
      <key>PayloadDescription</key>
      <string>Sirius Local CA (Optional for debugging; unpatched client skips cert validation for API/Assets)</string>
      <key>PayloadDisplayName</key>
      <string>Sirius Local CA</string>
      <key>PayloadIdentifier</key>
      <string>host.hoshino.sirius.mobileserver.ca.cert</string>
      <key>PayloadType</key>
      <string>com.apple.security.root</string>
      <key>PayloadUUID</key>
      <string>28F6D30C-B3E2-4B7E-9A40-9C65E1B8E201</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDescription</key>
  <string>Install Sirius Local Root CA</string>
  <key>PayloadDisplayName</key>
  <string>Sirius Local CA</string>
  <key>PayloadIdentifier</key>
  <string>host.hoshino.sirius.mobileserver.ca.profile</string>
  <key>PayloadRemovalDisallowed</key>
  <false/>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>28F6D30C-B3E2-4B7E-9A40-9C65E1B8E202</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>"#
    ))
}
