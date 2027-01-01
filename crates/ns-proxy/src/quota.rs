//! Codex 官方额度保护（对齐 cc-switch `codex_quota_protection.rs` 精简版）。
//!
//! 官方响应头携带 5h / 周窗口用量（`x-codex-primary/secondary-used-percent` 等），
//! 代理按账号（api_key）记录最近读数；下一次请求若任一窗口用量达到阈值
//! （且读数新鲜、窗口未重置）则返回 403 暂停官方请求，第三方模型不受影响。

use std::collections::HashMap;
use std::sync::Mutex;


use ns_store::CodexQuotaProtection;

/// 读数有效期（秒）：超过后不再拦截（等待重新观察）。
const SNAPSHOT_TTL_SECS: i64 = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub used_percent: f64,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub five_hour: Option<Window>,
    pub weekly: Option<Window>,
    pub observed_at: i64,
}

/// 按账号记录最近读数（跨请求共享）。
pub type QuotaStore = Mutex<HashMap<String, Snapshot>>;

/// 从响应头提取并记录用量读数（`headers` 为小写头名 → 值）。
pub fn observe(store: &QuotaStore, key: &str, headers: &[(String, String)], now: i64) {
    let get = |name: &str| -> Option<&str> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let parse_window = |prefix: &str| -> Option<Window> {
        let used = get(&format!("x-codex-{prefix}-used-percent"))
            .and_then(|v| v.trim().parse::<f64>().ok())?;
        let reset_at = get(&format!("x-codex-{prefix}-reset-at"))
            .and_then(|v| v.trim().parse::<i64>().ok());
        Some(Window {
            used_percent: used,
            resets_at: reset_at,
        })
    };
    let primary = parse_window("primary");
    let secondary = parse_window("secondary");
    if primary.is_none() && secondary.is_none() {
        return;
    }
    // 通过窗口时长区分 5h（300 分钟）与周（10080 分钟）；缺省时 primary=5h、secondary=周。
    let minutes = |prefix: &str| -> Option<i64> {
        get(&format!("x-codex-{prefix}-window-minutes")).and_then(|v| v.trim().parse::<i64>().ok())
    };
    let (five_hour, weekly) = match (minutes("primary"), minutes("secondary")) {
        (Some(300), _) => (primary, secondary),
        (Some(10080), _) => (secondary, primary),
        (_, Some(300)) => (secondary, primary),
        _ => (primary, secondary),
    };
    let mut map = store.lock().unwrap();
    let entry = map.entry(key.to_string()).or_default();
    // 同一窗口内取更高读数（并发响应可能乱序到达）。
    let merge = |slot: &mut Option<Window>, incoming: Option<Window>| {
        let Some(inc) = incoming else { return };
        let same_window = match slot.as_ref().and_then(|w| w.resets_at) {
            Some(cur) => inc.resets_at.map(|r| r <= cur + 60).unwrap_or(true),
            None => true,
        };
        if same_window {
            if slot.as_ref().map(|w| inc.used_percent > w.used_percent).unwrap_or(true) {
                *slot = Some(inc);
            }
        } else {
            *slot = Some(inc);
        }
    };
    merge(&mut entry.five_hour, five_hour);
    merge(&mut entry.weekly, weekly);
    entry.observed_at = now;
}

/// 判断是否应暂停官方请求：返回 Some(原因) 表示拦截。
pub fn blocked(
    store: &QuotaStore,
    key: &str,
    cfg: &CodexQuotaProtection,
    now: i64,
) -> Option<String> {
    if !cfg.enabled || cfg.validate().is_err() {
        return None;
    }
    let map = store.lock().unwrap();
    let snap = map.get(key)?;
    if now - snap.observed_at >= SNAPSHOT_TTL_SECS {
        return None;
    }
    let fresh = |w: &Window| w.resets_at.map(|r| r > now).unwrap_or(true);
    if let Some(w) = &snap.five_hour {
        if fresh(w) && w.used_percent >= f64::from(cfg.five_hour_threshold) {
            return Some(format!(
                "cc_switch_codex_quota_protection: 5 小时窗口用量 {:.1}% 已达阈值 {}%，已暂停新的官方请求；使用率回落或窗口重置后自动恢复。",
                w.used_percent, cfg.five_hour_threshold
            ));
        }
    }
    if let Some(w) = &snap.weekly {
        if fresh(w) && w.used_percent >= f64::from(cfg.weekly_threshold) {
            return Some(format!(
                "cc_switch_codex_quota_protection: 周窗口用量 {:.1}% 已达阈值 {}%，已暂停新的官方请求；使用率回落或窗口重置后自动恢复。",
                w.used_percent, cfg.weekly_threshold
            ));
        }
    }
    None
}

/// 上游是否 Codex 官方（仅对官方请求做额度保护）。
pub fn is_codex_official(provider: &str, base_url: &str) -> bool {
    provider.to_lowercase().contains("codex")
        || base_url.to_lowercase().contains("chatgpt.com")
        || base_url.to_lowercase().contains("api.openai.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn observes_and_blocks_over_threshold() {
        let store = QuotaStore::new(HashMap::new());
        let cfg = CodexQuotaProtection::default();
        let now = 1_000_000;
        // 无读数 → 放行。
        assert!(blocked(&store, "k", &cfg, now).is_none());
        observe(
            &store,
            "k",
            &h(&[
                ("x-codex-primary-window-minutes", "300"),
                ("x-codex-primary-used-percent", "40"),
                ("x-codex-primary-reset-at", "1005000"),
                ("x-codex-secondary-window-minutes", "10080"),
                ("x-codex-secondary-used-percent", "10"),
                ("x-codex-secondary-reset-at", "10000000"),
            ]),
            now,
        );
        assert!(blocked(&store, "k", &cfg, now).is_none());
        // 5h 达到 95% → 拦截。
        observe(
            &store,
            "k",
            &h(&[
                ("x-codex-primary-window-minutes", "300"),
                ("x-codex-primary-used-percent", "96"),
                ("x-codex-primary-reset-at", "1005000"),
            ]),
            now + 10,
        );
        let msg = blocked(&store, "k", &cfg, now + 10).unwrap();
        assert!(msg.contains("5 小时窗口用量 96.0%"));
        // 读数过期 → 放行。
        assert!(blocked(&store, "k", &cfg, now + 10 + SNAPSHOT_TTL_SECS).is_none());
        // 窗口已重置 → 放行。
        assert!(blocked(&store, "k", &cfg, 1_005_001).is_none());
        // 周阈值（98%）触发。
        let store2 = QuotaStore::new(HashMap::new());
        observe(
            &store2,
            "k",
            &h(&[
                ("x-codex-primary-window-minutes", "10080"),
                ("x-codex-primary-used-percent", "99"),
                ("x-codex-primary-reset-at", "10000000"),
            ]),
            now,
        );
        assert!(blocked(&store2, "k", &cfg, now).unwrap().contains("周窗口用量 99.0%"));
        // 关闭开关 → 不拦截。
        let off = CodexQuotaProtection { enabled: false, ..cfg.clone() };
        assert!(blocked(&store2, "k", &off, now).is_none());
    }

    #[test]
    fn codex_official_detection() {
        assert!(is_codex_official("Codex Official", "https://api.openai.com/v1"));
        assert!(is_codex_official("x", "https://chatgpt.com/backend-api/codex"));
        assert!(!is_codex_official("DeepSeek", "https://api.deepseek.com/v1"));
    }
}
