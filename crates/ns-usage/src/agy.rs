//! Antigravity CLI（agy）官方登录剩余额度（对齐 cc-switch `services/subscription_agy.rs`）：
//! 调用 agy 自己的 `/usage` 命令（`agy --print /usage --output-format json`），
//! 解析按分组/时间窗口划分的额度桶并转换为 `Usage`。

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::Usage;

/// 单档额度。
#[derive(Debug, Clone, PartialEq)]
pub struct AgyQuotaTier {
    /// 桶 id（如 `gemini-5h`）。
    pub id: String,
    /// 展示名。
    pub label: String,
    /// 已用百分比（0–100）。
    pub utilization: f64,
    /// 重置时间（Unix 秒）。
    pub reset_at: Option<i64>,
}

/// 桶 id → 展示名（不认识的桶跳过）。
fn tier_label(bucket_id: &str) -> Option<&'static str> {
    match bucket_id {
        "gemini-5h" => Some("Gemini 5 小时"),
        "gemini-weekly" => Some("Gemini 每周"),
        "gemini-argon-wtu-weekly" => Some("Gemini Argon 每周"),
        "3p-5h" => Some("第三方 5 小时"),
        "3p-weekly" => Some("第三方 每周"),
        _ => None,
    }
}

/// 桶 id → 排序权重。
fn sort_order(bucket_id: &str) -> usize {
    match bucket_id {
        "gemini-5h" => 0,
        "gemini-weekly" => 1,
        "gemini-argon-wtu-weekly" => 2,
        "3p-5h" => 3,
        "3p-weekly" => 4,
        _ => 5,
    }
}

/// 解析 RFC 3339 时间戳为 Unix 秒（复用 gemini 模块实现）。
fn parse_time(s: &str) -> Option<i64> {
    crate::gemini::parse_rfc3339_secs(s)
}

/// 解析 `agy /usage --output-format json` 输出。
pub fn parse_agy_quota_usage(stdout: &str) -> Option<Vec<AgyQuotaTier>> {
    let v: serde_json::Value = serde_json::from_str(stdout).ok()?;
    if v.get("status").and_then(|s| s.as_str()) != Some("SUCCESS") {
        return None;
    }
    let groups = v
        .get("command")?
        .get("data")?
        .get("groups")?
        .as_array()?;
    let mut tiers: Vec<AgyQuotaTier> = Vec::new();
    for group in groups {
        let Some(buckets) = group.get("buckets").and_then(|b| b.as_array()) else {
            continue;
        };
        for bucket in buckets {
            let Some(id) = bucket.get("id").and_then(|i| i.as_str()) else {
                continue;
            };
            let Some(label) = tier_label(id) else {
                continue;
            };
            let Some(remaining) = bucket.get("remaining_fraction").and_then(|r| r.as_f64()) else {
                continue;
            };
            let remaining = remaining.clamp(0.0, 1.0);
            let reset_at = bucket
                .get("reset_time")
                .and_then(|r| r.as_str())
                .and_then(parse_time);
            tiers.push(AgyQuotaTier {
                id: id.to_string(),
                label: label.to_string(),
                utilization: (1.0 - remaining) * 100.0,
                reset_at,
            });
        }
    }
    if tiers.is_empty() {
        return None;
    }
    tiers.sort_by_key(|t| sort_order(&t.id));
    tiers.dedup_by(|a, b| a.id == b.id);
    Some(tiers)
}

/// 把额度档转换为 `Usage`（取已用最高的档）。
pub fn agy_quota_to_usage(tiers: &[AgyQuotaTier]) -> Usage {
    let Some(top) = tiers.iter().max_by(|a, b| {
        a.utilization
            .partial_cmp(&b.utilization)
            .unwrap_or(std::cmp::Ordering::Equal)
    }) else {
        return Usage {
            source: "Antigravity 配额（agy /usage）无数据".into(),
            ..Default::default()
        };
    };
    Usage {
        used: Some(top.utilization),
        remaining: Some((100.0 - top.utilization).max(0.0)),
        total: Some(100.0),
        reset_at: top.reset_at,
        unit: "%".into(),
        currency: None,
        source: format!("Antigravity 配额（agy /usage）· {}", top.label),
        window_secs: None,
    }
}

/// 在 PATH 中查找 agy 可执行文件。
fn find_agy() -> Option<std::path::PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in ["agy", "agy.exe"] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// 查询 Agy 官方配额：运行 `agy --print /usage --output-format json`（带超时）。
pub fn query_agy_quota() -> Result<Vec<AgyQuotaTier>, String> {
    query_agy_quota_with_timeout(Duration::from_secs(30))
}

/// 带超时的 Agy 配额查询（便于测试）。
pub fn query_agy_quota_with_timeout(timeout: Duration) -> Result<Vec<AgyQuotaTier>, String> {
    let bin = find_agy().ok_or_else(|| "未找到 agy CLI（请先安装 Antigravity CLI）".to_string())?;
    let mut child = Command::new(&bin)
        .args(["--print", "/usage", "--output-format", "json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动 agy: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx_out, rx_out) = mpsc::channel::<String>();
    let (tx_err, rx_err) = mpsc::channel::<String>();
    let out_thread = std::thread::spawn(move || {
        if let Some(mut s) = stdout {
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            let _ = tx_out.send(buf);
        }
    });
    let err_thread = std::thread::spawn(move || {
        if let Some(mut s) = stderr {
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            let _ = tx_err.send(buf);
        }
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("agy /usage 查询超时".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("等待 agy 退出失败: {e}"));
            }
        }
    };
    let out = rx_out.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let err = rx_err.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let _ = out_thread.join();
    let _ = err_thread.join();
    if !status.success() {
        let brief: String = err.chars().take(200).collect();
        return Err(format!("agy /usage 失败: {brief}"));
    }
    parse_agy_quota_usage(&out).ok_or_else(|| "agy /usage 未返回有效额度".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_usage_groups() {
        let raw = r#"{
            "status": "SUCCESS",
            "command": {
                "data": {
                    "groups": [
                        {"buckets": [
                            {"id": "gemini-weekly", "remaining_fraction": 0.4, "reset_time": "2026-12-01T00:00:00Z"},
                            {"id": "gemini-5h", "remaining_fraction": 0.75, "reset_time": "2026-11-30T12:00:00Z"}
                        ]},
                        {"buckets": [
                            {"id": "3p-5h", "remaining_fraction": 1.0},
                            {"id": "unknown-bucket", "remaining_fraction": 0.1}
                        ]}
                    ]
                }
            }
        }"#;
        let tiers = parse_agy_quota_usage(raw).unwrap();
        // 不认识的桶跳过；按排序权重排列（gemini-5h, gemini-weekly, 3p-5h）
        assert_eq!(tiers.len(), 3);
        assert_eq!(tiers[0].id, "gemini-5h");
        assert!((tiers[0].utilization - 25.0).abs() < 1e-6);
        assert!(tiers[0].reset_at.is_some());
        assert_eq!(tiers[1].id, "gemini-weekly");
        assert!((tiers[1].utilization - 60.0).abs() < 1e-6);
        assert_eq!(tiers[2].id, "3p-5h");
        assert!((tiers[2].utilization - 0.0).abs() < 1e-6);

        let u = agy_quota_to_usage(&tiers);
        assert_eq!(u.used, Some(60.0));
        assert_eq!(u.remaining, Some(40.0));
        assert_eq!(u.unit, "%");
        assert!(u.source.contains("Gemini 每周"), "{}", u.source);
        assert!(u.reset_at.is_some());
    }

    #[test]
    fn rejects_failed_or_empty_usage() {
        assert!(parse_agy_quota_usage(r#"{"status":"ERROR"}"#).is_none());
        assert!(parse_agy_quota_usage(r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#).is_none());
        assert!(parse_agy_quota_usage("not json").is_none());
    }

    #[test]
    fn argon_weekly_bucket_is_recognized() {
        let raw = r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[
            {"id":"gemini-argon-wtu-weekly","remaining_fraction":0.9,"reset_time":"2026-12-02T00:00:00Z"}
        ]}]}}}"#;
        let tiers = parse_agy_quota_usage(raw).unwrap();
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].label, "Gemini Argon 每周");
        assert!((tiers[0].utilization - 10.0).abs() < 1e-6);
    }
}
