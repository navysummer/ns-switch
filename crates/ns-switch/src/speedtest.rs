//! 端点测速（对齐 cc-switch `services/speedtest.rs`）。
//!
//! 对一组 URL 并发请求，返回延迟（毫秒）、HTTP 状态码与错误信息；
//! 使用 curl 子进程（ns-switch 无 HTTP 依赖），超时 2–30 秒（默认 8）。

/// 端点测速结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointLatency {
    pub url: String,
    /// 响应延迟（毫秒）。
    pub latency_ms: Option<u128>,
    pub status: Option<u16>,
    pub error: Option<String>,
}

const DEFAULT_TIMEOUT_SECS: u64 = 8;
const MIN_TIMEOUT_SECS: u64 = 2;
const MAX_TIMEOUT_SECS: u64 = 30;

/// 超时钳制（对齐 cc-switch `sanitize_timeout`）。
pub fn sanitize_timeout(timeout_secs: Option<u64>) -> u64 {
    match timeout_secs {
        None => DEFAULT_TIMEOUT_SECS,
        Some(v) => v.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS),
    }
}

/// 校验 URL（仅接受 http/https 且带主机）。
pub fn validate_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL 不能为空".to_string());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "URL 无效：需以 http:// 或 https:// 开头".to_string())?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err("URL 无效：缺少主机名".to_string());
    }
    Ok(())
}

/// 测速单个端点（curl `-w "%{http_code} %{time_total}"`）。
fn probe_one(url: &str, timeout_secs: u64, proxy: Option<&str>) -> EndpointLatency {
    if let Err(err) = validate_url(url) {
        return EndpointLatency {
            url: url.to_string(),
            latency_ms: None,
            status: None,
            error: Some(err),
        };
    }
    let mut cmd = std::process::Command::new("curl");
    cmd.arg("-sS")
        .arg("-o")
        .arg("/dev/null")
        .arg("-w")
        .arg("%{http_code} %{time_total}")
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("-I")
        .arg(url.trim());
    if let Some(p) = proxy.map(str::trim).filter(|p| !p.is_empty()) {
        cmd.env("HTTPS_PROXY", p)
            .env("HTTP_PROXY", p)
            .env("ALL_PROXY", p)
            .env("NO_PROXY", "127.0.0.1,localhost");
    }
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut parts = text.trim().split_whitespace();
            let status = parts.next().and_then(|s| s.parse::<u16>().ok()).filter(|c| *c > 0);
            let latency_ms = parts
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .map(|secs| (secs * 1000.0).round() as u128);
            EndpointLatency {
                url: url.to_string(),
                latency_ms,
                status,
                error: if status.is_none() {
                    Some("未收到 HTTP 响应".to_string())
                } else {
                    None
                },
            }
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            EndpointLatency {
                url: url.to_string(),
                latency_ms: None,
                status: None,
                error: Some(if err.is_empty() {
                    "请求失败".to_string()
                } else {
                    err
                }),
            }
        }
        Err(e) => EndpointLatency {
            url: url.to_string(),
            latency_ms: None,
            status: None,
            error: Some(format!("curl 执行失败: {e}")),
        },
    }
}

/// 并发测试一组端点（保持输入顺序返回）。
pub fn test_endpoints(
    urls: Vec<String>,
    timeout_secs: Option<u64>,
    provider_proxy: Option<&str>,
) -> Vec<EndpointLatency> {
    if urls.is_empty() {
        return Vec::new();
    }
    let timeout = sanitize_timeout(timeout_secs);
    let proxy = provider_proxy.map(str::to_string);
    let results: Vec<std::sync::Mutex<Option<EndpointLatency>>> =
        (0..urls.len()).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for (idx, url) in urls.iter().enumerate() {
            let proxy_ref = proxy.as_deref();
            let slot = &results[idx];
            scope.spawn(move || {
                let r = probe_one(url, timeout, proxy_ref);
                if let Ok(mut g) = slot.lock() {
                    *g = Some(r);
                }
            });
        }
    });
    results
        .into_iter()
        .zip(urls)
        .map(|(m, url)| {
            m.into_inner().ok().flatten().unwrap_or(EndpointLatency {
                url,
                latency_ms: None,
                status: None,
                error: Some("未执行".to_string()),
            })
        })
        .collect()
}

/// 测速结果的人类可读标签（如 `HTTP 200 · 1024 ms`）。
pub fn latency_label(r: &EndpointLatency) -> String {
    match (&r.status, &r.latency_ms, &r.error) {
        (Some(code), Some(ms), _) => format!("HTTP {code} · {ms} ms"),
        (Some(code), None, _) => format!("HTTP {code}"),
        (_, _, Some(err)) => format!("失败：{err}"),
        _ => "未知".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_timeout_clamps() {
        assert_eq!(sanitize_timeout(None), 8);
        assert_eq!(sanitize_timeout(Some(1)), 2);
        assert_eq!(sanitize_timeout(Some(100)), 30);
        assert_eq!(sanitize_timeout(Some(10)), 10);
    }

    #[test]
    fn validate_url_accepts_http_and_rejects_garbage() {
        assert!(validate_url("https://api.example.com/v1").is_ok());
        assert!(validate_url("http://127.0.0.1:8080").is_ok());
        assert!(validate_url("").is_err());
        assert!(validate_url("ftp://x").is_err());
        assert!(validate_url("https://").is_err());
    }

    #[test]
    fn invalid_urls_reported_without_request() {
        let out = test_endpoints(vec!["".into(), "not-a-url".into()], Some(2), None);
        assert_eq!(out.len(), 2);
        assert!(out[0].error.is_some());
        assert!(out[1].error.is_some());
        assert!(out.iter().all(|r| r.latency_ms.is_none() && r.status.is_none()));
    }

    #[test]
    fn latency_label_formats() {
        let ok = EndpointLatency {
            url: "u".into(),
            latency_ms: Some(120),
            status: Some(200),
            error: None,
        };
        assert_eq!(latency_label(&ok), "HTTP 200 · 120 ms");
        let bad = EndpointLatency {
            url: "u".into(),
            latency_ms: None,
            status: None,
            error: Some("超时".into()),
        };
        assert_eq!(latency_label(&bad), "失败：超时");
    }
}
