//! 配额消耗节奏（pace）计算 —— 对齐 cc-switch `src/components/quota/quotaPace.ts` 与 `QuotaPaceBadge.tsx`。
//!
//! 将「已用百分比」与「周期时间已过百分比」比较，给出宽裕/正常/偏快/极快四档，
//! 并在偏快时按平均速度推算额度用完时刻（`runs_out_at`）。

/// 消耗节奏状态：宽裕（behind）/ 正常（on_pace）/ 偏快（ahead）/ 极快（fast）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaPaceStatus {
    Behind,
    OnPace,
    Ahead,
    Fast,
}

impl QuotaPaceStatus {
    /// 中文短标签（卡片徽标）。
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Behind => "宽裕",
            Self::OnPace => "正常",
            Self::Ahead => "偏快",
            Self::Fast => "极快",
        }
    }

    /// 是否超出时间进度（偏快或极快）。
    pub fn is_over(self) -> bool {
        matches!(self, Self::Ahead | Self::Fast)
    }
}

/// 配额节奏结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuotaPace {
    pub status: QuotaPaceStatus,
    /// 进度条上时间基准线（闸刀）位置（0–100，剩余口径 = 剩余时间比例）。
    pub marker_percent: f64,
    /// 周期时间已过百分比（0–100）。
    pub elapsed_percent: f64,
    /// 已用整数百分比 − 已过时间整数百分比（>0 超出进度）。
    pub delta_percent: i32,
    /// 按周期内平均消耗速度推算的额度用完时刻（Unix 秒）；撑得到重置或未消耗时为 None。
    pub runs_out_at: Option<i64>,
}

const ON_PACE_TOLERANCE: f64 = 2.0;
const FAST_THRESHOLD: i32 = 20;

/// 计算配额消耗节奏。
///
/// - `left_percent`：剩余额度百分比（0–100）；
/// - `reset_at`：重置时间（Unix 秒）；
/// - `window_secs`：周期总时长（秒）；
/// - `now_secs`：当前时间（Unix 秒）。
///
/// 条件不满足（剩余无效、已用完、无重置/周期、已过重置点、剩余时间超过周期）时返回 `None`。
pub fn compute_quota_pace(
    left_percent: f64,
    reset_at: Option<i64>,
    window_secs: Option<i64>,
    now_secs: i64,
) -> Option<QuotaPace> {
    if !left_percent.is_finite() || left_percent <= 0.0 || left_percent > 100.0 {
        return None;
    }
    let used_rounded = (100.0 - left_percent).clamp(0.0, 100.0).round() as i32;
    if used_rounded >= 100 {
        return None;
    }
    let reset_at = reset_at?;
    let window = window_secs?;
    if window <= 0 || reset_at <= now_secs {
        return None;
    }
    let remaining = reset_at - now_secs;
    if remaining <= 0 || remaining >= window {
        return None;
    }
    let elapsed_percent = ((window - remaining) as f64 / window as f64) * 100.0;
    if !elapsed_percent.is_finite() || elapsed_percent <= 0.0 || elapsed_percent >= 100.0 {
        return None;
    }
    let elapsed_rounded = elapsed_percent.clamp(0.0, 100.0).round() as i32;
    let delta_percent = used_rounded - elapsed_rounded;
    let status = if (delta_percent as f64).abs() <= ON_PACE_TOLERANCE {
        QuotaPaceStatus::OnPace
    } else if delta_percent >= FAST_THRESHOLD {
        QuotaPaceStatus::Fast
    } else if delta_percent > 0 {
        QuotaPaceStatus::Ahead
    } else {
        QuotaPaceStatus::Behind
    };
    let elapsed_secs = window - remaining;
    let used = 100.0 - left_percent;
    let runs_out_at = if used > 0.0 {
        let exhaust_secs = (left_percent / used) * elapsed_secs as f64;
        if exhaust_secs < remaining as f64 {
            Some(now_secs + exhaust_secs as i64)
        } else {
            None
        }
    } else {
        None
    };
    Some(QuotaPace {
        status,
        marker_percent: 100.0 - elapsed_percent,
        elapsed_percent,
        delta_percent,
        runs_out_at,
    })
}

/// 短时长格式（如 `40m`、`1h20m`）。
pub fn duration_short(secs: i64) -> String {
    if secs < 0 {
        return "0m".into();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{m}m")
    }
}

/// 徽标文案：极快/偏快且预计用完 >= 1 分钟时显示「约 X 用完」，否则状态词。
pub fn pace_badge_text(pace: &QuotaPace, now_secs: i64, show_run_out: bool) -> String {
    if show_run_out && pace.status.is_over() {
        if let Some(at) = pace.runs_out_at {
            let left = at - now_secs;
            if left >= 60 {
                return format!("约 {} 用完", duration_short(left));
            }
        }
    }
    pace.status.label_zh().to_string()
}

/// 推断周期时长（秒）：用于未显式提供 `window_secs` 的供应商。
/// - 名称含 coding plan / token plan → 5 小时；
/// - Gemini 官方配额 → 1 天；
/// - 其他 → 未知。
pub fn infer_window_secs(provider_name: &str) -> Option<i64> {
    let n = provider_name.to_lowercase();
    if n.contains("coding plan") || n.contains("coding-plan") || n.contains("token plan") || n.contains("token-plan") {
        return Some(5 * 3600);
    }
    if n.contains("gemini") {
        return Some(86400);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pace_behind_and_on_pace() {
        // 5 小时窗口，已过 2 小时（40%），已用 20% → 宽裕。
        let now = 1_000_000;
        let reset = now + 3 * 3600;
        let p = compute_quota_pace(80.0, Some(reset), Some(5 * 3600), now).unwrap();
        assert_eq!(p.status, QuotaPaceStatus::Behind);
        assert!(p.delta_percent < 0);
        assert!(p.runs_out_at.is_none());
        assert_eq!(p.marker_percent.round(), 60.0);
        // 已用 40% → 正常（±2%）。
        let p = compute_quota_pace(60.0, Some(reset), Some(5 * 3600), now).unwrap();
        assert_eq!(p.status, QuotaPaceStatus::OnPace);
    }

    #[test]
    fn pace_ahead_and_fast_with_runout() {
        let now = 1_000_000;
        let reset = now + 3 * 3600;
        // 已过 40%，已用 50% → 偏快（delta 10）。
        let p = compute_quota_pace(50.0, Some(reset), Some(5 * 3600), now).unwrap();
        assert_eq!(p.status, QuotaPaceStatus::Ahead);
        assert!(p.runs_out_at.is_some());
        // 已过 40%，已用 80% → 极快（delta 40）。
        let p = compute_quota_pace(20.0, Some(reset), Some(5 * 3600), now).unwrap();
        assert_eq!(p.status, QuotaPaceStatus::Fast);
        assert!(p.runs_out_at.unwrap() > now);
        let text = pace_badge_text(&p, now, true);
        assert!(text.starts_with("约 "), "{text}");
    }

    #[test]
    fn pace_returns_none_when_not_applicable() {
        let now = 1_000_000;
        // 无重置时间 / 无周期 / 已过重置 / 剩余时间超过周期 / 已用完。
        assert!(compute_quota_pace(50.0, None, Some(18000), now).is_none());
        assert!(compute_quota_pace(50.0, Some(now + 100), None, now).is_none());
        assert!(compute_quota_pace(50.0, Some(now - 10), Some(18000), now).is_none());
        assert!(compute_quota_pace(50.0, Some(now + 20000), Some(18000), now).is_none());
        assert!(compute_quota_pace(0.0, Some(now + 100), Some(18000), now).is_none());
    }

    #[test]
    fn infer_window_and_duration() {
        assert_eq!(infer_window_secs("火山 Coding Plan"), Some(18000));
        assert_eq!(infer_window_secs("Gemini 官方"), Some(86400));
        assert_eq!(infer_window_secs("88API"), None);
        assert_eq!(duration_short(3 * 3600 + 20 * 60), "3h20m");
        assert_eq!(duration_short(40 * 60), "40m");
    }
}
