//! 出口 IP 诊断（对齐 cc-switch `services/ip_diagnostics.rs`）。
//!
//! 通过两个独立来源（icanhazip / ipify）采样出口 IP，并用 ipwho.is 解析归属地；
//! 纯 curl 子进程实现（无 HTTP 依赖），支持指定代理 URL（空 = 跟随系统/全局代理）。

use serde_json::Value;
use std::time::Instant;

const EXIT_SOURCES: [(&str, &str); 2] = [
    ("icanhazip.com", "https://ipv4.icanhazip.com/"),
    ("ipify.org", "https://api.ipify.org/"),
];
const LOCATION_URL: &str = "https://ipwho.is/";

#[derive(Debug, Clone, PartialEq)]
pub struct ExitSample {
    pub source: &'static str,
    pub ip: Option<String>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct IpLocation {
    pub ip: String,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub isp: Option<String>,
    pub org: Option<String>,
    pub asn: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct IpReport {
    pub samples: Vec<ExitSample>,
    pub location: Option<IpLocation>,
    pub location_error: Option<String>,
}

/// 运行出口 IP 诊断（`proxy_url` 为空时跟随系统代理/全局代理环境）。
pub fn diagnose(proxy_url: &str) -> IpReport {
    let proxy = proxy_url.trim();
    let mut samples = Vec::new();
    for (source, url) in EXIT_SOURCES {
        let start = Instant::now();
        let res = curl_get(url, proxy, 8);
        let latency_ms = start.elapsed().as_millis() as u64;
        let (ip, error) = match res {
            Ok(body) => {
                let text = body.trim().to_string();
                if is_ipv4(&text) {
                    (Some(text), None)
                } else {
                    (None, Some("invalidResponse".to_string()))
                }
            }
            Err(e) => (None, Some(e)),
        };
        samples.push(ExitSample {
            source,
            ip,
            latency_ms,
            error,
        });
    }
    let (location, location_error) = match curl_get(LOCATION_URL, proxy, 8) {
        Ok(body) => match parse_location(&body) {
            Some(loc) => (Some(loc), None),
            None => (None, Some("invalidResponse".to_string())),
        },
        Err(e) => (None, Some(e)),
    };
    IpReport {
        samples,
        location,
        location_error,
    }
}

/// 解析 ipwho.is 响应为归属地信息。
pub fn parse_location(body: &str) -> Option<IpLocation> {
    let v: Value = serde_json::from_str(body).ok()?;
    if v.get("success").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let ip = v.get("ip").and_then(Value::as_str)?.trim().to_string();
    if ip.is_empty() {
        return None;
    }
    let conn = v.get("connection");
    let tz = v.get("timezone");
    let _ = tz;
    Some(IpLocation {
        ip,
        country: v.get("country").and_then(Value::as_str).map(str::to_string),
        region: v.get("region").and_then(Value::as_str).map(str::to_string),
        city: v.get("city").and_then(Value::as_str).map(str::to_string),
        isp: conn
            .and_then(|c| c.get("isp"))
            .and_then(Value::as_str)
            .map(str::to_string),
        org: conn
            .and_then(|c| c.get("org"))
            .and_then(Value::as_str)
            .map(str::to_string),
        asn: conn
            .and_then(|c| c.get("asn"))
            .and_then(Value::as_u64)
            .map(|n| n as u32),
    })
}

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
}

fn curl_get(url: &str, proxy: &str, timeout_secs: u64) -> Result<String, String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("-L");
    if !proxy.is_empty() {
        cmd.arg("-x").arg(proxy);
    }
    cmd.arg(url);
    let out = cmd
        .output()
        .map_err(|_| "network".to_string())?;
    if !out.status.success() {
        return Err("network".to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipwho_location() {
        let body = r#"{"ip":"1.2.3.4","success":true,"country":"Japan","region":"Tokyo","city":"Tokyo","connection":{"asn":2516,"isp":"KDDI","org":"KDDI Corp"}}"#;
        let loc = parse_location(body).unwrap();
        assert_eq!(loc.ip, "1.2.3.4");
        assert_eq!(loc.country.as_deref(), Some("Japan"));
        assert_eq!(loc.isp.as_deref(), Some("KDDI"));
        assert_eq!(loc.asn, Some(2516));
        // 失败响应/缺 ip。
        assert!(parse_location(r#"{"success":false,"message":"invalid"}"#).is_none());
        assert!(parse_location("not json").is_none());
    }

    #[test]
    fn validates_ipv4_text() {
        assert!(is_ipv4("203.0.113.7"));
        assert!(!is_ipv4("not-an-ip"));
        assert!(!is_ipv4("1.2.3"));
        assert!(!is_ipv4("999.1.1.1"));
    }
}
