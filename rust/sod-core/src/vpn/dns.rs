use std::collections::HashMap;
use std::net::Ipv4Addr;
use tokio::net::UdpSocket;

pub fn default_domain_map() -> HashMap<String, Ipv4Addr> {
    let mut m = HashMap::new();
    m.insert(
        "lb-api.wds-stellarium.com".to_string(),
        Ipv4Addr::new(198, 18, 0, 1),
    );
    m.insert(
        "assets-e.wds-stellarium.com".to_string(),
        Ipv4Addr::new(198, 18, 0, 2),
    );
    m.insert(
        "lb-realtime.wds-stellarium.com".to_string(),
        Ipv4Addr::new(198, 18, 0, 3),
    );
    m
}

pub fn parse_dns_question(pkt: &[u8]) -> Option<(String, u16, usize)> {
    if pkt.len() < 12 {
        return None;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]);
    if qdcount == 0 {
        return None;
    }
    let mut labels = Vec::new();
    let mut pos = 12usize;
    loop {
        if pos >= pkt.len() {
            return None;
        }
        let len = pkt[pos] as usize;
        pos += 1;
        if len == 0 {
            break;
        }
        if (len & 0xC0) != 0 || pos + len > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[pos..pos + len]).to_ascii_lowercase());
        pos += len;
    }
    if pos + 4 > pkt.len() {
        return None;
    }
    let qtype = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
    let question_end = pos + 4;
    Some((labels.join("."), qtype, question_end))
}

pub fn build_dns_a_response(req: &[u8], question_end: usize, ip: Option<Ipv4Addr>) -> Vec<u8> {
    let mut out = Vec::with_capacity(question_end + 16);
    out.extend_from_slice(&req[..question_end]);
    // QR=1, Opcode=0, AA=1, RD=req.RD, RA=1, RCODE=0
    let rd = req[2] & 0x01;
    out[2] = 0x84 | rd;
    out[3] = 0x80;
    // QDCOUNT = 1
    out[4] = 0;
    out[5] = 1;
    // ANCOUNT = 1 or 0
    out[6] = 0;
    out[7] = if ip.is_some() { 1 } else { 0 };
    // NSCOUNT = 0, ARCOUNT = 0
    out[8] = 0;
    out[9] = 0;
    out[10] = 0;
    out[11] = 0;

    if let Some(addr) = ip {
        out.extend_from_slice(&[0xC0, 0x0C]); // Name pointer to offset 12
        out.extend_from_slice(&1u16.to_be_bytes()); // TYPE A
        out.extend_from_slice(&1u16.to_be_bytes()); // CLASS IN
        out.extend_from_slice(&60u32.to_be_bytes()); // TTL 60s
        out.extend_from_slice(&4u16.to_be_bytes()); // RDLENGTH 4
        out.extend_from_slice(&addr.octets());
    }
    out
}

pub fn resolve_domain(
    qname: &str,
    custom_domains: &HashMap<String, String>,
) -> Option<Ipv4Addr> {
    let clean = qname.trim_end_matches('.').to_ascii_lowercase();
    if let Some(v) = custom_domains.get(&clean) {
        if let Ok(ip) = v.parse::<Ipv4Addr>() {
            return Some(ip);
        }
    }
    let defaults = default_domain_map();
    if let Some(ip) = defaults.get(&clean) {
        return Some(*ip);
    }
    if clean.ends_with(".wds-stellarium.com") {
        return Some(Ipv4Addr::new(198, 18, 0, 1));
    }
    None
}

pub async fn handle_dns_query(
    query: &[u8],
    upstream: &str,
    custom_domains: &HashMap<String, String>,
) -> Option<(Vec<u8>, Option<(String, Ipv4Addr)>)> {
    let (qname, qtype, qend) = parse_dns_question(query)?;
    if let Some(ip) = resolve_domain(&qname, custom_domains) {
        let resp = if qtype == 1 {
            build_dns_a_response(query, qend, Some(ip))
        } else {
            // Return empty NOERROR for AAAA or other record types to force IPv4
            build_dns_a_response(query, qend, None)
        };
        return Some((resp, Some((qname, ip))));
    }

    // Forward non-game DNS queries to upstream DNS directly
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.send_to(query, upstream).await.ok()?;
    let mut buf = vec![0u8; 2048];
    let n = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        sock.recv(&mut buf),
    )
    .await
    .ok()?
    .ok()?;
    buf.truncate(n);
    Some((buf, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_dns_resolves_wds_and_blocks_aaaa() {
        let mut q = vec![
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        for label in ["lb-api", "wds-stellarium", "com"] {
            q.push(label.len() as u8);
            q.extend_from_slice(label.as_bytes());
        }
        q.push(0);
        q.extend_from_slice(&1u16.to_be_bytes()); // A
        q.extend_from_slice(&1u16.to_be_bytes()); // IN

        let (name, qtype, qend) = parse_dns_question(&q).unwrap();
        assert_eq!(name, "lb-api.wds-stellarium.com");
        assert_eq!(qtype, 1);

        let ip = resolve_domain(&name, &HashMap::new()).unwrap();
        assert_eq!(ip, Ipv4Addr::new(198, 18, 0, 1));

        let resp = build_dns_a_response(&q, qend, Some(ip));
        assert_eq!(resp[7], 1); // ANCOUNT = 1
        assert_eq!(&resp[resp.len() - 4..], &[198, 18, 0, 1]);

        let resp_aaaa = build_dns_a_response(&q, qend, None);
        assert_eq!(resp_aaaa[7], 0); // ANCOUNT = 0 (NOERROR)
    }
}
