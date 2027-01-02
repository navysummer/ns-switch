//! 供应商可达性探测（对齐 cc-switch `services/stream_check.rs`）：
//! 只探测 `base_url` 是否可达（读响应头，不发送模型请求）：
//! - 收到任意 HTTP 响应（200/4xx/5xx）即判定可达；
//! - 仅 DNS / 连接被拒 / TLS / 超时等网络级错误判定不可达；
//! - TTFB 超过降级阈值（默认 6000ms）判定「较慢」（Degraded）；
//! - 仅超时类失败重试（默认最多 1 次）。

use std::time::Instant;

/// 网络级失败分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkErrorKind {
    Timeout,
    Dns,
    ConnectionRefused,
    Tls,
    Other,
}

impl NetworkErrorKind {
    pub fn label(self) -> &'static str {
        match self {
            NetworkErrorKind::Timeout => "超时",
            NetworkErrorKind::Dns => "DNS 解析失败",
            NetworkErrorKind::ConnectionRefused => "连接被拒绝",
            NetworkErrorKind::Tls => "TLS 握手失败",
            NetworkErrorKind::Other => "网络错误",
        }
    }
}

/// 健康状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthStatus {
    Operational,
    Degraded,
    Failed,
}

impl HealthStatus {
    pub fn label(self) -> &'static str {
        match self {
            HealthStatus::Operational => "正常",
            HealthStatus::Degraded => "较慢",
            HealthStatus::Failed => "不可达",
        }
    }
}

/// 探测参数。
#[derive(Debug, Clone)]
pub struct ReachabilityConfig {
    pub timeout_secs: u64,
    pub max_retries: u32,
    pub degraded_threshold_ms: u64,
}

impl Default for ReachabilityConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 8,
            max_retries: 1,
            degraded_threshold_ms: 6000,
        }
    }
}

/// 探测结果。
#[derive(Debug, Clone, PartialEq)]
pub struct ReachabilityResult {
    pub status: HealthStatus,
    pub success: bool,
    pub message: String,
    pub response_time_ms: Option<u64>,
    pub http_status: Option<u16>,
    pub tested_at: i64,
    pub retry_count: u32,
    pub error_kind: Option<NetworkErrorKind>,
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 根据 curl 退出码分类网络错误。
pub fn classify_exit(code: i32) -> NetworkErrorKind {
    match code {
        28 => NetworkErrorKind::Timeout,
        6 => NetworkErrorKind::Dns,
        7 => NetworkErrorKind::ConnectionRefused,
        35 | 51 | 53 | 54 | 58 | 59 | 60 | 77 | 83 | 90 | 91 => NetworkErrorKind::Tls,
        _ => NetworkErrorKind::Other,
    }
}

/// 根据一次 curl 输出判定结果（纯函数，便于单测）。
///
/// `stdout` 格式为 `%{http_code} %{time_total}`。
pub fn evaluate_curl(
    exit_code: i32,
    stdout: &str,
    stderr: &str,
    config: &ReachabilityConfig,
) -> ReachabilityResult {
    let mut parts = stdout.split_whitespace();
    let code = parts
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|c| *c > 0);
    let secs = parts
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    let ms = (secs * 1000.0).round() as u64;
    if let Some(http) = code {
        let status = if ms > config.degraded_threshold_ms {
            HealthStatus::Degraded
        } else {
            HealthStatus::Operational
        };
        return ReachabilityResult {
            status,
            success: true,
            message: format!("HTTP {http} · {ms} ms · {}", status.label()),
            response_time_ms: Some(ms),
            http_status: Some(http),
            tested_at: now_secs(),
            retry_count: 0,
            error_kind: None,
        };
    }
    let kind = classify_exit(exit_code);
    let detail = stderr.trim();
    let message = if detail.is_empty() {
        format!("{}（curl 退出码 {exit_code}）", kind.label())
    } else {
        format!("{}：{}", kind.label(), detail.chars().take(120).collect::<String>())
    };
    ReachabilityResult {
        status: HealthStatus::Failed,
        success: false,
        message,
        response_time_ms: if ms > 0 { Some(ms) } else { None },
        http_status: None,
        tested_at: now_secs(),
        retry_count: 0,
        error_kind: Some(kind),
    }
}

/// 执行一次 curl 探测。
fn probe_once(url: &str, timeout_secs: u64, config: &ReachabilityConfig) -> ReachabilityResult {
    let started = Instant::now();
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "-o",
            "/dev/null",
            "-m",
            &timeout_secs.to_string(),
            "-w",
            "%{http_code} %{time_total}",
            "-I",
            url,
        ])
        .output();
    match out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let stderr = String::from_utf8_lossy(&o.stderr);
            let code = o.status.code().unwrap_or(-1);
            let mut r = evaluate_curl(code, &stdout, &stderr, config);
            if r.response_time_ms.is_none() {
                r.response_time_ms = Some(started.elapsed().as_millis() as u64);
            }
            r
        }
        Err(e) => ReachabilityResult {
            status: HealthStatus::Failed,
            success: false,
            message: format!("执行 curl 失败: {e}"),
            response_time_ms: None,
            http_status: None,
            tested_at: now_secs(),
            retry_count: 0,
            error_kind: Some(NetworkErrorKind::Other),
        },
    }
}

/// 带重试的可达性探测（仅超时类失败重试）。
pub fn check_with_retry(base_url: &str, config: &ReachabilityConfig) -> ReachabilityResult {
    let mut last = probe_once(base_url, config.timeout_secs, config);
    let mut retries = 0;
    while retries < config.max_retries
        && last.error_kind == Some(NetworkErrorKind::Timeout)
    {
        retries += 1;
        last = probe_once(base_url, config.timeout_secs, config);
    }
    last.retry_count = retries;
    last
}

/// 默认参数探测。
pub fn check(base_url: &str) -> ReachabilityResult {
    check_with_retry(base_url, &ReachabilityConfig::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_http_responses() {
        let cfg = ReachabilityConfig::default();
        // 403 也算可达，且低延迟 → Operational
        let r = evaluate_curl(0, "403 0.421\n", "", &cfg);
        assert!(r.success);
        assert_eq!(r.status, HealthStatus::Operational);
        assert_eq!(r.http_status, Some(403));
        assert_eq!(r.response_time_ms, Some(421));
        assert!(r.error_kind.is_none());
        // 超过降级阈值 → Degraded
        let r = evaluate_curl(0, "200 6.5", "", &cfg);
        assert!(r.success);
        assert_eq!(r.status, HealthStatus::Degraded);
        assert_eq!(r.response_time_ms, Some(6500));
    }

    #[test]
    fn classifies_network_failures() {
        let cfg = ReachabilityConfig::default();
        let r = evaluate_curl(28, "000 8.001", "", &cfg);
        assert!(!r.success);
        assert_eq!(r.status, HealthStatus::Failed);
        assert_eq!(r.error_kind, Some(NetworkErrorKind::Timeout));
        assert!(r.http_status.is_none());
        assert!(r.message.contains("超时"));

        let r = evaluate_curl(6, "000 0.01", "Could not resolve host: bad.example", &cfg);
        assert_eq!(r.error_kind, Some(NetworkErrorKind::Dns));
        assert!(r.message.contains("DNS"));
        assert!(r.message.contains("Could not resolve host"));

        let r = evaluate_curl(7, "", "", &cfg);
        assert_eq!(r.error_kind, Some(NetworkErrorKind::ConnectionRefused));

        let r = evaluate_curl(60, "", "SSL certificate problem", &cfg);
        assert_eq!(r.error_kind, Some(NetworkErrorKind::Tls));
    }

    #[test]
    fn exit_codes_map_to_kinds() {
        assert_eq!(classify_exit(28), NetworkErrorKind::Timeout);
        assert_eq!(classify_exit(6), NetworkErrorKind::Dns);
        assert_eq!(classify_exit(7), NetworkErrorKind::ConnectionRefused);
        assert_eq!(classify_exit(35), NetworkErrorKind::Tls);
        assert_eq!(classify_exit(60), NetworkErrorKind::Tls);
        assert_eq!(classify_exit(1), NetworkErrorKind::Other);
    }
}
