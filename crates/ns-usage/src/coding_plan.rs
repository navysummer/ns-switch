//! Coding Plan / 编程套餐额度查询（Kimi / 智谱 GLM / MiniMax / ZenMux）——
//! 对齐 cc-switch `src-tauri/src/services/coding_plan.rs` 的核心子集。
//!
//! 纯 `curl` 子进程；各供应商解析返回统一 `QuotaTierLine` 列表。

use crate::subscription::{QuotaTierLine, tiers_to_usage};
use crate::{Usage, parse_rfc3339_secs};

const FIVE_HOURS: i64 = 5 * 3600;
const SEVEN_DAYS: i64 = 7 * 86400;
const THIRTY_DAYS: i64 = 30 * 86400;

/// 识别出的编程套餐供应商。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodingPlanProvider {
    Kimi,
    ZhipuCn,
    ZhipuEn,
    MiniMaxCn,
    MiniMaxEn,
    ZenMux,
}

impl CodingPlanProvider {
    /// 中文名（用于 `Usage.source`）。
    pub fn label(self) -> &'static str {
        match self {
            Self::Kimi => "Kimi For Coding",
            Self::ZhipuCn | Self::ZhipuEn => "智谱 GLM Coding Plan",
            Self::MiniMaxCn | Self::MiniMaxEn => "MiniMax Coding Plan",
            Self::ZenMux => "ZenMux",
        }
    }
}

fn host_ends_with(url: &str, hosts: &[&str]) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.split_once("://").map(|(_, r)| r).unwrap_or(&lower);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or(host);
    hosts.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

/// 根据 `base_url` 识别编程套餐供应商（与 cc-switch `detect_provider` 一致）。
pub fn detect_provider(base_url: &str) -> Option<CodingPlanProvider> {
    let lower = base_url.trim().to_ascii_lowercase();
    let rest = lower.split_once("://").map(|(_, r)| r).unwrap_or(&lower);
    let path = rest.find(['/', '?', '#']).map(|i| &rest[i..]).unwrap_or("");
    let path = path.split(['?', '#']).next().unwrap_or("");
    if host_ends_with(base_url, &["api.kimi.com", "api.kimi.ai"]) && path.starts_with("/coding") {
        Some(CodingPlanProvider::Kimi)
    } else if host_ends_with(base_url, &["bigmodel.cn"]) {
        Some(CodingPlanProvider::ZhipuCn)
    } else if host_ends_with(base_url, &["api.z.ai"]) {
        Some(CodingPlanProvider::ZhipuEn)
    } else if host_ends_with(base_url, &["api.minimaxi.com", "api.minimax.cn"]) {
        Some(CodingPlanProvider::MiniMaxCn)
    } else if host_ends_with(base_url, &["api.minimax.io"]) {
        Some(CodingPlanProvider::MiniMaxEn)
    } else if host_ends_with(base_url, &["zenmux.ai"]) {
        Some(CodingPlanProvider::ZenMux)
    } else {
        None
    }
}

/// 解析重置时间：字符串（RFC3339/ISO）或数字（秒/毫秒）→ Unix 秒。
fn reset_time(v: Option<&serde_json::Value>) -> Option<i64> {
    let v = v?;
    if let Some(s) = v.as_str() {
        return parse_rfc3339_secs(s);
    }
    if let Some(n) = v.as_i64() {
        if n <= 0 {
            return None;
        }
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    None
}

fn f64_of(v: Option<&serde_json::Value>) -> Option<f64> {
    match v? {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// 解析 Kimi `/coding/v1/usages` 响应。
pub fn parse_kimi_usages(body: &serde_json::Value) -> Vec<QuotaTierLine> {
    let mut tiers: Vec<QuotaTierLine> = Vec::new();
    if let Some(limits) = body.get("limits").and_then(|v| v.as_array()) {
        for item in limits {
            if let Some(detail) = item.get("detail") {
                let limit = f64_of(detail.get("limit")).unwrap_or(1.0);
                let remaining = f64_of(detail.get("remaining")).unwrap_or(0.0);
                let used = (limit - remaining).max(0.0);
                let util = if limit > 0.0 { used / limit * 100.0 } else { 0.0 };
                tiers.push(QuotaTierLine {
                    name: "five_hour".into(),
                    utilization: util,
                    resets_at: reset_time(detail.get("resetTime")),
                    window_secs: Some(FIVE_HOURS),
                });
            }
        }
    }
    let has_window = |field: &str| {
        body.get("usages")
            .and_then(|u| u.get(field))
            .is_some_and(|e| e.is_object())
    };
    let weekly_removed = !has_window("limit_7d")
        && ["limit_5h", "limit_month_total", "limit_month_code"]
            .into_iter()
            .any(has_window);
    if let Some(usage) = body.get("usage").filter(|_| !weekly_removed) {
        let limit = f64_of(usage.get("limit")).unwrap_or(1.0);
        let remaining = f64_of(usage.get("remaining")).unwrap_or(0.0);
        let used = (limit - remaining).max(0.0);
        let util = if limit > 0.0 { used / limit * 100.0 } else { 0.0 };
        tiers.push(QuotaTierLine {
            name: "weekly_limit".into(),
            utilization: util,
            resets_at: reset_time(usage.get("resetTime")),
            window_secs: Some(SEVEN_DAYS),
        });
    }
    if let Some(usages) = body.get("usages") {
        for (field, name, window) in [
            ("limit_5h", "five_hour", FIVE_HOURS),
            ("limit_7d", "weekly_limit", SEVEN_DAYS),
            ("limit_month_total", "kimi_monthly_total", THIRTY_DAYS),
            ("limit_month_code", "kimi_monthly_code", THIRTY_DAYS),
        ] {
            if tiers.iter().any(|t| t.name == name) {
                continue;
            }
            let Some(entry) = usages.get(field) else { continue };
            let Some(ratio) = f64_of(entry.get("used_ratio")) else { continue };
            if ratio < 0.0 {
                continue;
            }
            tiers.push(QuotaTierLine {
                name: name.into(),
                utilization: ratio * 100.0,
                resets_at: reset_time(entry.get("reset_time")),
                window_secs: Some(window),
            });
        }
    }
    tiers
}

/// 解析智谱 `data.limits[]`（`TOKENS_LIMIT` / `CREDIT_LIMIT`）。
pub fn parse_zhipu_quota(data: &serde_json::Value) -> Vec<QuotaTierLine> {
    let mut five_hour: Option<QuotaTierLine> = None;
    let mut weekly: Option<QuotaTierLine> = None;
    let mut unclassified: Vec<QuotaTierLine> = Vec::new();
    if let Some(limits) = data.get("limits").and_then(|v| v.as_array()) {
        for item in limits {
            let ty = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if !(ty.eq_ignore_ascii_case("TOKENS_LIMIT") || ty.eq_ignore_ascii_case("CREDIT_LIMIT")) {
                continue;
            }
            let percentage = f64_of(item.get("percentage")).unwrap_or(0.0);
            let resets_at = reset_time(item.get("nextResetTime"));
            let unit = item.get("unit").and_then(|v| v.as_i64());
            let line = |name: &str, window: i64| QuotaTierLine {
                name: name.into(),
                utilization: percentage,
                resets_at,
                window_secs: Some(window),
            };
            match unit {
                Some(3) if five_hour.is_none() => five_hour = Some(line("five_hour", FIVE_HOURS)),
                Some(6) if weekly.is_none() => weekly = Some(line("weekly_limit", SEVEN_DAYS)),
                _ => unclassified.push(line("unknown", FIVE_HOURS)),
            }
        }
    }
    unclassified.sort_by_key(|t| t.resets_at.is_some());
    let mut fallback = unclassified.into_iter();
    let mut tiers = Vec::new();
    for (name, window, slot) in [
        ("five_hour", FIVE_HOURS, five_hour),
        ("weekly_limit", SEVEN_DAYS, weekly),
    ] {
        if let Some(mut t) = slot.or_else(|| fallback.next()) {
            t.name = name.into();
            t.window_secs = Some(window);
            tiers.push(t);
        }
    }
    tiers
}

/// 解析 MiniMax `/v1/api/openplatform/coding_plan/remains` 响应。
pub fn parse_minimax_remains(body: &serde_json::Value) -> Vec<QuotaTierLine> {
    let mut tiers = Vec::new();
    let Some(items) = body.get("model_remains").and_then(|v| v.as_array()) else {
        return tiers;
    };
    let Some(item) = items.iter().find(|i| {
        i.get("model_name").and_then(|v| v.as_str()) == Some("general")
    }) else {
        return tiers;
    };
    if let Some(remain) = f64_of(item.get("current_interval_remaining_percent")) {
        tiers.push(QuotaTierLine {
            name: "five_hour".into(),
            utilization: (100.0 - remain).clamp(0.0, 100.0),
            resets_at: reset_time(item.get("end_time")),
            window_secs: Some(FIVE_HOURS),
        });
    }
    let status = item.get("current_weekly_status").and_then(|v| v.as_i64());
    if matches!(status, Some(1) | Some(2)) {
        if let Some(remain) = f64_of(item.get("current_weekly_remaining_percent")) {
            tiers.push(QuotaTierLine {
                name: "weekly_limit".into(),
                utilization: (100.0 - remain).clamp(0.0, 100.0),
                resets_at: reset_time(item.get("weekly_end_time")),
                window_secs: Some(SEVEN_DAYS),
            });
        }
    }
    tiers
}

/// 解析 ZenMux 额度响应（`data.quota_5_hour` / `data.quota_7_day`）。
pub fn parse_zenmux_quota(body: &serde_json::Value) -> Vec<QuotaTierLine> {
    let mut tiers = Vec::new();
    let Some(data) = body.get("data") else {
        return tiers;
    };
    for (field, name, window) in [
        ("quota_5_hour", "five_hour", FIVE_HOURS),
        ("quota_7_day", "weekly_limit", SEVEN_DAYS),
    ] {
        let Some(q) = data.get(field) else { continue };
        let pct = f64_of(q.get("usage_percentage")).unwrap_or(0.0) * 100.0;
        tiers.push(QuotaTierLine {
            name: name.into(),
            utilization: pct,
            resets_at: reset_time(q.get("resets_at")),
            window_secs: Some(window),
        });
    }
    tiers
}

fn curl_get(url: &str, auth_header: Option<(&str, String)>) -> anyhow::Result<serde_json::Value> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sS", "-m", "15", "-w", "\n%{http_code}", "-H", "Accept: application/json"]);
    if let Some((name, value)) = auth_header {
        cmd.arg("-H").arg(format!("{name}: {value}"));
    }
    cmd.arg(url);
    let out = cmd.output().map_err(|e| anyhow::anyhow!("curl 启动失败: {e}"))?;
    if !out.status.success() {
        anyhow::bail!("curl 失败: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = match text.rfind('\n') {
        Some(i) => (&text[..i], text[i + 1..].trim()),
        None => (text.as_ref(), ""),
    };
    let code: u16 = code.parse().unwrap_or(0);
    if code == 401 || code == 403 {
        anyhow::bail!("认证失败（HTTP {code}）");
    }
    if code == 0 || !(200..300).contains(&code) {
        anyhow::bail!("HTTP {code}: {}", body.chars().take(200).collect::<String>());
    }
    serde_json::from_str(body).map_err(|e| anyhow::anyhow!("解析响应失败: {e}"))
}

/// 查询编程套餐额度（按 `base_url` 自动识别供应商）。
pub fn query_coding_plan_quota(
    base_url: &str,
    api_key: &str,
) -> anyhow::Result<Vec<QuotaTierLine>> {
    let provider = detect_provider(base_url)
        .ok_or_else(|| anyhow::anyhow!("未识别的编程套餐供应商: {base_url}"))?;
    let bearer = format!("Bearer {api_key}");
    match provider {
        CodingPlanProvider::Kimi => {
            let base = if host_ends_with(base_url, &["api.kimi.ai"]) {
                "https://api.kimi.ai/coding/v1"
            } else {
                "https://api.kimi.com/coding/v1"
            };
            let body = curl_get(&format!("{base}/usages"), Some(("Authorization", bearer)))?;
            Ok(parse_kimi_usages(&body))
        }
        CodingPlanProvider::ZhipuCn | CodingPlanProvider::ZhipuEn => {
            // 智谱不加 Bearer 前缀。
            let base = if provider == CodingPlanProvider::ZhipuCn {
                "https://open.bigmodel.cn"
            } else {
                "https://api.z.ai"
            };
            let body = curl_get(
                &format!("{base}/api/monitor/usage/quota/limit"),
                Some(("Authorization", api_key.to_string())),
            )?;
            if body.get("success").and_then(|v| v.as_bool()) == Some(false) {
                anyhow::bail!(
                    "API error: {}",
                    body.get("msg").and_then(|v| v.as_str()).unwrap_or("Unknown error")
                );
            }
            let data = body
                .get("data")
                .ok_or_else(|| anyhow::anyhow!("响应缺少 data 字段"))?;
            Ok(parse_zhipu_quota(data))
        }
        CodingPlanProvider::MiniMaxCn | CodingPlanProvider::MiniMaxEn => {
            let domain = if provider == CodingPlanProvider::MiniMaxCn {
                "api.minimaxi.com"
            } else {
                "api.minimax.io"
            };
            let body = curl_get(
                &format!("https://{domain}/v1/api/openplatform/coding_plan/remains"),
                Some(("Authorization", bearer)),
            )?;
            if let Some(base) = body.get("base_resp") {
                let code = base.get("status_code").and_then(|v| v.as_i64()).unwrap_or(0);
                if code != 0 {
                    anyhow::bail!(
                        "API error ({code}): {}",
                        base.get("status_msg").and_then(|v| v.as_str()).unwrap_or("Unknown error")
                    );
                }
            }
            Ok(parse_minimax_remains(&body))
        }
        CodingPlanProvider::ZenMux => {
            let url = if base_url.contains("/quota") {
                base_url.trim_end_matches('/').to_string()
            } else {
                "https://zenmux.ai/api/usage".to_string()
            };
            let body = curl_get(&url, Some(("Authorization", bearer)))?;
            if body.get("success").and_then(|v| v.as_bool()) != Some(true) {
                anyhow::bail!(
                    "API error: {}",
                    body.get("message").and_then(|v| v.as_str()).unwrap_or("Unknown error")
                );
            }
            Ok(parse_zenmux_quota(&body))
        }
    }
}

/// 查询并折算为单条 `Usage`（取最高利用率档位，保留重置时间与周期时长）。
pub fn query_coding_plan_usage(base_url: &str, api_key: &str) -> anyhow::Result<Usage> {
    let provider = detect_provider(base_url)
        .ok_or_else(|| anyhow::anyhow!("未识别的编程套餐供应商: {base_url}"))?;
    let tiers = query_coding_plan_quota(base_url, api_key)?;
    Ok(tiers_to_usage(
        &tiers,
        &format!("{} 套餐配额", provider.label()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_coding_plan_providers() {
        assert_eq!(
            detect_provider("https://api.kimi.com/coding/v1"),
            Some(CodingPlanProvider::Kimi)
        );
        assert_eq!(
            detect_provider("https://api.kimi.ai/coding"),
            Some(CodingPlanProvider::Kimi)
        );
        assert_eq!(
            detect_provider("https://open.bigmodel.cn/api/paas/v4"),
            Some(CodingPlanProvider::ZhipuCn)
        );
        assert_eq!(
            detect_provider("https://api.z.ai/api/anthropic"),
            Some(CodingPlanProvider::ZhipuEn)
        );
        assert_eq!(
            detect_provider("https://api.minimaxi.com/v1"),
            Some(CodingPlanProvider::MiniMaxCn)
        );
        assert_eq!(
            detect_provider("https://api.minimax.io/anthropic"),
            Some(CodingPlanProvider::MiniMaxEn)
        );
        assert_eq!(
            detect_provider("https://zenmux.ai/api/v1"),
            Some(CodingPlanProvider::ZenMux)
        );
        // 按量付费入口不命中。
        assert_eq!(detect_provider("https://api.moonshot.cn/v1"), None);
        assert_eq!(detect_provider("https://api.kimi.com/v1"), None);
        assert_eq!(detect_provider("https://api.anthropic.com"), None);
    }

    #[test]
    fn parses_kimi_usages_variants() {
        // 旧响应：limits + usage（周额度）。
        let old = serde_json::json!({
            "limits": [{"detail": {"limit": 100, "remaining": 40, "resetTime": "2026-12-31T12:00:00Z"}}],
            "usage": {"limit": 1000, "remaining": 750, "resetTime": 1900000000}
        });
        let tiers = parse_kimi_usages(&old);
        assert_eq!(tiers.len(), 2, "{tiers:?}");
        assert_eq!(tiers[0].name, "five_hour");
        assert_eq!(tiers[0].utilization, 60.0);
        assert!(tiers[0].resets_at.is_some());
        assert_eq!(tiers[1].name, "weekly_limit");
        assert_eq!(tiers[1].utilization, 25.0);
        assert_eq!(tiers[1].resets_at, Some(1900000000));
        // 新响应：usages 比例字段（无 limit_7d → 不读顶层 usage）。
        let new = serde_json::json!({
            "usage": {"limit": 1000, "remaining": 1000},
            "usages": {
                "limit_5h": {"used_ratio": 0.2, "reset_time": 1900000100},
                "limit_month_total": {"used_ratio": 0.5, "reset_time": 1902000000}
            }
        });
        let tiers = parse_kimi_usages(&new);
        assert_eq!(tiers.len(), 2, "{tiers:?}");
        assert!(tiers.iter().any(|t| t.name == "five_hour" && (t.utilization - 20.0).abs() < 1e-6));
        assert!(tiers.iter().any(|t| t.name == "kimi_monthly_total" && t.window_secs == Some(THIRTY_DAYS)));
        assert!(!tiers.iter().any(|t| t.name == "weekly_limit"));
    }

    #[test]
    fn parses_zhipu_quota_windows() {
        let data = serde_json::json!({
            "limits": [
                {"type": "TOKENS_LIMIT", "unit": 6, "percentage": 30.0, "nextResetTime": 1900600000000i64},
                {"type": "TOKENS_LIMIT", "unit": 3, "percentage": 80.0, "nextResetTime": 1900005000000i64}
            ]
        });
        let tiers = parse_zhipu_quota(&data);
        assert_eq!(tiers.len(), 2);
        let five = tiers.iter().find(|t| t.name == "five_hour").unwrap();
        assert_eq!(five.utilization, 80.0);
        assert_eq!(five.window_secs, Some(18000));
        assert!(five.resets_at.is_some());
        let weekly = tiers.iter().find(|t| t.name == "weekly_limit").unwrap();
        assert_eq!(weekly.utilization, 30.0);
        assert_eq!(weekly.window_secs, Some(604800));
        // 无 unit 时按有无重置时间兜底。
        let data2 = serde_json::json!({
            "limits": [
                {"type": "TOKENS_LIMIT", "percentage": 10.0, "nextResetTime": 1900005000000i64},
                {"type": "TOKENS_LIMIT", "percentage": 50.0, "nextResetTime": 1900600000000i64}
            ]
        });
        let t2 = parse_zhipu_quota(&data2);
        assert_eq!(t2[0].name, "five_hour");
        // 无 unit 时按重置时间升序填入（先重置者 → 5h）。
        assert_eq!(t2[0].utilization, 10.0);
        assert_eq!(t2[1].name, "weekly_limit");
        assert_eq!(t2[1].utilization, 50.0);
    }

    #[test]
    fn parses_minimax_and_zenmux() {
        let mm = serde_json::json!({
            "model_remains": [
                {"model_name": "video", "current_interval_remaining_percent": 10.0},
                {"model_name": "general", "current_interval_remaining_percent": 75.0,
                 "end_time": 1900005000000i64, "current_weekly_status": 1,
                 "current_weekly_remaining_percent": 40.0, "weekly_end_time": 1900600000000i64}
            ]
        });
        let tiers = parse_minimax_remains(&mm);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].utilization, 25.0);
        assert_eq!(tiers[1].name, "weekly_limit");
        assert_eq!(tiers[1].utilization, 60.0);
        // status=3 无周限额 → 只出 5h。
        let mm2 = serde_json::json!({
            "model_remains": [{"model_name": "general", "current_interval_remaining_percent": 90.0,
                "current_weekly_status": 3, "current_weekly_remaining_percent": 100.0}]
        });
        assert_eq!(parse_minimax_remains(&mm2).len(), 1);
        let zx = serde_json::json!({
            "success": true,
            "data": {
                "quota_5_hour": {"usage_percentage": 0.35, "resets_at": "2026-12-31T12:00:00Z"},
                "quota_7_day": {"usage_percentage": 0.10, "resets_at": "2027-01-05T00:00:00Z"}
            }
        });
        let zt = parse_zenmux_quota(&zx);
        assert_eq!(zt.len(), 2);
        assert!((zt[0].utilization - 35.0).abs() < 1e-6);
        assert!(zt[0].resets_at.is_some());
        let u = tiers_to_usage(&zt, "ZenMux 套餐配额");
        assert_eq!(u.used, Some(35.0));
        assert_eq!(u.window_secs, Some(18000));
    }
}
