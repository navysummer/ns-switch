//! 诊断日志（对齐 cc-switch `LogConfigPanel`）：开关 + 级别过滤，
//! 写入 `~/.ns-switch/logs/ns-switch.log`（best-effort，单文件上限 1 MiB 轮转）。

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// 日志级别：0=error 1=warn 2=info 3=debug 4=trace。
static LEVEL: AtomicU8 = AtomicU8::new(2);
static ENABLED: AtomicBool = AtomicBool::new(true);

const MAX_LOG_BYTES: u64 = 1024 * 1024;

pub fn level_from_str(s: &str) -> u8 {
    match s.trim().to_lowercase().as_str() {
        "error" => 0,
        "warn" | "warning" => 1,
        "debug" => 3,
        "trace" => 4,
        _ => 2,
    }
}

pub fn level_name(level: u8) -> &'static str {
    match level {
        0 => "ERROR",
        1 => "WARN",
        3 => "DEBUG",
        4 => "TRACE",
        _ => "INFO",
    }
}

/// 从设置初始化日志开关与级别。
pub fn configure(enabled: bool, level: &str) {
    ENABLED.store(enabled, Ordering::Relaxed);
    LEVEL.store(level_from_str(level), Ordering::Relaxed);
}

pub fn log_path() -> PathBuf {
    ns_store::default_data_dir().join("logs").join("ns-switch.log")
}

/// 写入一条日志（未启用或级别不足时忽略）。
pub fn log(level: u8, msg: &str) {
    if !ENABLED.load(Ordering::Relaxed) || level > LEVEL.load(Ordering::Relaxed) {
        return;
    }
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // 超过上限时轮转为 .old（保留一份）。
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let old = path.with_extension("log.old");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&path, &old);
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{now}] {} {msg}", level_name(level));
    }
}

pub fn info(msg: &str) {
    log(2, msg);
}

pub fn warn(msg: &str) {
    log(1, msg);
}

pub fn error(msg: &str) {
    log(0, msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_mapping_roundtrip() {
        for (s, l, name) in [
            ("error", 0, "ERROR"),
            ("warn", 1, "WARN"),
            ("info", 2, "INFO"),
            ("debug", 3, "DEBUG"),
            ("trace", 4, "TRACE"),
            ("unknown", 2, "INFO"),
        ] {
            assert_eq!(level_from_str(s), l);
            assert_eq!(level_name(l), name);
        }
    }
}
