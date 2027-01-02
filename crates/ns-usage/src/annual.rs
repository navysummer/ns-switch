//! 年度用量报告 —— 对齐 cc-switch `usage/annual-report` 的核心统计与徽章。

use crate::session::{RequestDetail, civil_from_days, date_str, days_from_civil};

/// 一枚年度徽章。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnualBadge {
    pub id: &'static str,
    pub label: &'static str,
    pub desc: String,
}

/// 单月统计（1–12 月，固定 12 项）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AnnualMonthStat {
    pub month: u32,
    pub requests: u64,
    pub tokens: u64,
}

/// 年度报告。
#[derive(Debug, Clone, PartialEq)]
pub struct AnnualReport {
    pub year: i32,
    pub total_requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub active_days: usize,
    pub longest_streak: usize,
    pub used_models: usize,
    pub used_tools: usize,
    pub peak_day: Option<(String, u64)>,
    pub top_model: Option<(String, u64)>,
    pub top_tool: Option<(String, u64)>,
    pub night_requests: u64,
    pub morning_requests: u64,
    pub weekend_requests: u64,
    pub cache_read_tokens: u64,
    pub months: Vec<AnnualMonthStat>,
    pub badges: Vec<AnnualBadge>,
}

/// 从 Unix 毫秒取年份、月份、星期（0=周一）。
fn date_parts(ts_ms: u64) -> (i64, i64, i64, i64) {
    let days = (ts_ms / 1000 / 86400) as i64;
    let (y, m, d) = civil_from_days(days);
    // 1970-01-01 是周四 → 周一起始索引 3。
    let weekday = (days + 3).rem_euclid(7);
    (y, m, d, weekday)
}

/// 当前年份（UTC）。
pub fn current_year() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    civil_from_days((secs / 86400) as i64).0 as i32
}

/// 某年有哪些月份有数据（用于年份选择器：详情中出现过的年份，降序）。
pub fn available_years(details: &[RequestDetail]) -> Vec<i32> {
    let mut years: Vec<i32> = details
        .iter()
        .map(|d| date_parts(d.ts_ms).0 as i32)
        .collect();
    years.sort_unstable();
    years.dedup();
    years.reverse();
    years
}

/// 生成某年的年度报告。
pub fn build_annual_report(
    year: i32,
    details: &[RequestDetail],
    cache_read_tokens: u64,
) -> AnnualReport {
    use std::collections::{BTreeMap, BTreeSet};
    let mut months: Vec<AnnualMonthStat> = (1..=12)
        .map(|m| AnnualMonthStat {
            month: m,
            ..Default::default()
        })
        .collect();
    let mut active_days: BTreeSet<String> = BTreeSet::new();
    let mut day_requests: BTreeMap<String, u64> = BTreeMap::new();
    let mut model_requests: BTreeMap<String, u64> = BTreeMap::new();
    let mut tool_requests: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_requests = 0u64;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut night = 0u64;
    let mut morning = 0u64;
    let mut weekend = 0u64;

    for d in details {
        let (y, m, _, weekday) = date_parts(d.ts_ms);
        if y as i32 != year {
            continue;
        }
        let tokens = d.input_tokens + d.output_tokens;
        total_requests += 1;
        input_tokens += d.input_tokens;
        output_tokens += d.output_tokens;
        if (1..=12).contains(&m) {
            let idx = (m - 1) as usize;
            months[idx].requests += 1;
            months[idx].tokens += tokens;
        }
        let date = date_str(d.ts_ms);
        active_days.insert(date.clone());
        *day_requests.entry(date).or_default() += 1;
        *model_requests.entry(d.model.clone()).or_default() += 1;
        *tool_requests.entry(d.tool.clone()).or_default() += 1;
        let hour = (d.ts_ms / 1000 / 3600) % 24;
        if hour < 5 {
            night += 1;
        } else if (5..9).contains(&hour) {
            morning += 1;
        }
        if weekday >= 5 {
            weekend += 1;
        }
    }

    // 最长连续活跃天数。
    let mut longest_streak = 0usize;
    let mut cur_streak = 0usize;
    let mut prev_day: Option<i64> = None;
    for date in &active_days {
        let mut it = date.split('-');
        let y: i64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let mo: i64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
        let da: i64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
        let day = days_from_civil(y, mo, da);
        cur_streak = match prev_day {
            Some(p) if day == p + 1 => cur_streak + 1,
            _ => 1,
        };
        longest_streak = longest_streak.max(cur_streak);
        prev_day = Some(day);
    }

    let peak_day = day_requests
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(k, v)| (k.clone(), *v));
    let top_model = model_requests
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(k, v)| (k.clone(), *v));
    let top_tool = tool_requests
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(k, v)| (k.clone(), *v));
    let total_tokens = input_tokens + output_tokens;
    let used_models = model_requests.len();
    let used_tools = tool_requests.len();

    let mut badges = Vec::new();
    let push = |badges: &mut Vec<AnnualBadge>, id: &'static str, label: &'static str, desc: String| {
        badges.push(AnnualBadge { id, label, desc });
    };
    if total_tokens >= 10_000_000 {
        push(
            &mut badges,
            "token_whale",
            "Token 巨鲸",
            format!("全年消耗 {} 万 Token", total_tokens / 10_000),
        );
    }
    if active_days.len() >= 200 {
        push(
            &mut badges,
            "active_days",
            "常驻用户",
            format!("全年活跃 {} 天", active_days.len()),
        );
    }
    if longest_streak >= 7 {
        push(
            &mut badges,
            "daily_streak",
            "连击达人",
            format!("最长连续活跃 {longest_streak} 天"),
        );
    }
    if used_models >= 8 {
        push(
            &mut badges,
            "model_sommelier",
            "模型品鉴家",
            format!("用过 {used_models} 个不同模型"),
        );
    } else if used_models >= 3 {
        push(
            &mut badges,
            "model_taster",
            "模型尝鲜者",
            format!("用过 {used_models} 个不同模型"),
        );
    }
    if used_tools >= 3 {
        push(
            &mut badges,
            "tool_hopper",
            "多工具玩家",
            format!("同时使用 {used_tools} 个工具"),
        );
    }
    if total_requests >= 10 && night * 100 / total_requests >= 20 {
        push(
            &mut badges,
            "night_owl",
            "夜猫子",
            format!("夜间请求占比 {}%", night * 100 / total_requests),
        );
    }
    if total_requests >= 10 && morning * 100 / total_requests >= 20 {
        push(
            &mut badges,
            "early_bird",
            "早起鸟",
            format!("清晨请求占比 {}%", morning * 100 / total_requests),
        );
    }
    let cache_denom = input_tokens + cache_read_tokens;
    if cache_denom > 0 && cache_read_tokens * 100 / cache_denom >= 50 {
        push(
            &mut badges,
            "cache_master",
            "缓存大师",
            format!("缓存命中率 {}%", cache_read_tokens * 100 / cache_denom),
        );
    }
    if let Some((date, n)) = &peak_day {
        push(
            &mut badges,
            "peak_day",
            "峰值之日",
            format!("{date} 单日 {n} 次请求"),
        );
    }

    AnnualReport {
        year,
        total_requests,
        input_tokens,
        output_tokens,
        total_tokens,
        active_days: active_days.len(),
        longest_streak,
        used_models,
        used_tools,
        peak_day,
        top_model,
        top_tool,
        night_requests: night,
        morning_requests: morning,
        weekend_requests: weekend,
        cache_read_tokens,
        months,
        badges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(ts_ms: u64, tool: &str, model: &str, input: u64, output: u64) -> RequestDetail {
        RequestDetail {
            ts_ms,
            tool: tool.into(),
            model: model.into(),
            input_tokens: input,
            output_tokens: output,
        }
    }

    fn ts(y: i64, m: i64, d: i64, hour: i64) -> u64 {
        (days_from_civil(y, m, d) * 86400 + hour * 3600) as u64 * 1000
    }

    #[test]
    fn builds_annual_report_with_badges() {
        let mut details = Vec::new();
        // 2027-01-01 连续 7 天（含周末），夜间 2 次，多模型多工具。
        for day in 1..=7 {
            details.push(detail(ts(2027, 1, day, 2), "claude", "m1", 1_000, 500));
            details.push(detail(ts(2027, 1, day, 10), "codex", "m2", 1_000, 500));
            details.push(detail(ts(2027, 1, day, 14), "gemini", "m3", 1_000, 500));
        }
        // 其他年份的数据不计入。
        details.push(detail(ts(2026, 12, 31, 12), "claude", "m1", 9_999, 9_999));
        let report = build_annual_report(2027, &details, 30_000);
        assert_eq!(report.year, 2027);
        assert_eq!(report.total_requests, 21);
        assert_eq!(report.active_days, 7);
        assert_eq!(report.longest_streak, 7);
        assert_eq!(report.used_models, 3);
        assert_eq!(report.used_tools, 3);
        assert_eq!(report.input_tokens, 21_000);
        assert_eq!(report.output_tokens, 10_500);
        assert_eq!(report.total_tokens, 31_500);
        assert_eq!(report.night_requests, 7);
        assert_eq!(report.months[0].requests, 21);
        assert_eq!(report.months[1].requests, 0);
        assert_eq!(report.top_tool.as_ref().map(|t| t.0.as_str()), Some("claude"));
        assert_eq!(report.top_model.as_ref().map(|t| t.0.as_str()), Some("m1"));
        assert_eq!(report.peak_day.as_ref().map(|t| t.1), Some(3));
        // 徽章：连击达人 / 模型尝鲜者 / 多工具玩家 / 缓存大师 / 峰值之日 / 夜猫子（7/21=33%）。
        let ids: Vec<&str> = report.badges.iter().map(|b| b.id).collect();
        assert!(ids.contains(&"daily_streak"), "{ids:?}");
        assert!(ids.contains(&"model_taster"), "{ids:?}");
        assert!(ids.contains(&"tool_hopper"), "{ids:?}");
        assert!(ids.contains(&"cache_master"), "{ids:?}");
        assert!(ids.contains(&"peak_day"), "{ids:?}");
        assert!(ids.contains(&"night_owl"), "{ids:?}");
        assert!(!ids.contains(&"token_whale"));
        // 年份列表降序去重。
        assert_eq!(available_years(&details), vec![2027, 2026]);
        // 空数据年份。
        let empty = build_annual_report(2030, &details, 0);
        assert_eq!(empty.total_requests, 0);
        assert!(empty.badges.is_empty());
        assert_eq!(empty.months.len(), 12);
    }
}
