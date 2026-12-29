use anyhow::{Context, Result, ensure};
use reqwest::{Url, blocking::Client};
use std::{
    io::Read,
    net::{IpAddr, Ipv4Addr, ToSocketAddrs},
    time::Duration,
};
pub const MAX: usize = 20 * 1024 * 1024;

fn public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 198 && (b == 18 || b == 19))
        || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99))))
}
fn validate(data: &[u8]) -> Result<()> {
    ensure!(
        data.len() <= MAX
            && data.starts_with(b"%PDF-")
            && data[data.len().saturating_sub(2048)..]
                .windows(5)
                .any(|s| s == b"%%EOF"),
        "invalid PDF"
    );
    Ok(())
}
// 외부 공개 자료만 독립 클라이언트로 읽고, 리디렉션마다 목적지를 다시 확인합니다.
pub fn download(raw: &str) -> Result<Vec<u8>> {
    let mut url = Url::parse(raw).context("주소 형식 오류")?;
    for _ in 0..4 {
        ensure!(
            url.scheme() == "https"
                && url.port_or_known_default() == Some(443)
                && url.username().is_empty()
                && url.password().is_none(),
            "unsafe URL"
        );
        let host = url.domain().context("domain required")?;
        let addresses: Vec<_> = (host, 443)
            .to_socket_addrs()
            .context("DNS 조회 실패")?
            .filter(|a| matches!(a.ip(),IpAddr::V4(ip) if public(ip)))
            .collect();
        ensure!(!addresses.is_empty(), "no public address");
        let client = Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host, &addresses)
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(12))
            .user_agent("DailyBriefing/10")
            .build()
            .context("PDF 연결 준비 실패")?;
        let res = client
            .get(url.clone())
            .header("Accept", "application/pdf")
            .send()
            .map_err(|e| {
                anyhow::anyhow!(if e.is_timeout() {
                    "PDF 수신 시간 초과"
                } else if e.is_connect() {
                    "PDF 연결 실패"
                } else {
                    "PDF 요청 실패"
                })
            })?;
        if res.status().is_redirection() {
            url = url.join(
                res.headers()
                    .get("location")
                    .context("missing redirect")?
                    .to_str()?,
            )?;
            continue;
        }
        ensure!(
            res.status().as_u16() == 200,
            "PDF HTTP {}",
            res.status().as_u16()
        );
        ensure!(
            res.content_length().is_none_or(|n| n <= MAX as u64),
            "20MiB 초과"
        );
        let mut data = Vec::new();
        res.take(MAX as u64 + 1)
            .read_to_end(&mut data)
            .context("PDF 전송 중단")?;
        ensure!(data.len() <= MAX, "20MiB 초과");
        validate(&data)?;
        return Ok(data);
    }
    anyhow::bail!("redirect limit")
}

#[test]
fn restricted_targets_and_invalid_files() {
    for ip in [
        "127.0.0.1",
        "169.254.169.254",
        "10.0.0.1",
        "100.64.0.1",
        "192.168.1.1",
        "0.0.0.0",
    ] {
        assert!(!public(ip.parse().unwrap()));
    }
    assert!(validate(b"<html>Login</html>").is_err());
    assert!(validate(b"%PDF-1.7 truncated").is_err());
    assert!(validate(b"%PDF-1.7\n%%EOF").is_ok());
}
