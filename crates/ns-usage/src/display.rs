//! 用量显示设置（对齐 cc-switch `src/components/usage/format.ts` 与
//! `UsageDisplaySection.tsx`）：显示币种与汇率换算、侧栏「今日」显示项、
//! 趋势图样式、请求日志列显隐、自动汇率获取。

use std::collections::BTreeMap;

/// 可选显示币种（与界面语言独立）。
pub const DISPLAY_CURRENCIES: [&str; 8] = ["USD", "CNY", "EUR", "JPY", "TWD", "TRY", "KRW", "THB"];

/// 用户没填汇率、也还没自动取到时用的起点（1 USD 折多少目标币种）。
pub fn default_exchange_rate(code: &str) -> f64 {
    match code {
        "CNY" => 6.8,
        "EUR" => 0.87,
        "JPY" => 158.0,
        "TWD" => 32.0,
        "TRY" => 48.0,
        "KRW" => 1325.0,
        "THB" => 33.5,
        _ => 1.0,
    }
}

/// 币种符号。
pub fn currency_symbol(code: &str) -> &'static str {
    match code {
        "CNY" => "¥",
        "EUR" => "€",
        "JPY" => "¥",
        "TWD" => "NT$",
        "TRY" => "₺",
        "KRW" => "₩",
        "THB" => "฿",
        _ => "$",
    }
}

/// 校验汇率是否有效（有限且 > 0）。
pub fn is_valid_rate(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

/// 规整币种（认不出回退 USD）。
pub fn resolve_currency(code: &str) -> &'static str {
    DISPLAY_CURRENCIES
        .iter()
        .copied()
        .find(|c| c.eq_ignore_ascii_case(code))
        .unwrap_or("USD")
}

/// 汇率来源（auto / manual；缺省 manual）。
pub fn resolve_rate_source(s: &str) -> &'static str {
    if s.eq_ignore_ascii_case("auto") {
        "auto"
    } else {
        "manual"
    }
}

/// 金额显示配置：币种 + 1 USD 折多少该币种。
#[derive(Debug, Clone, PartialEq)]
pub struct MoneyDisplay {
    pub currency: String,
    pub rate: f64,
}

impl Default for MoneyDisplay {
    fn default() -> Self {
        Self {
            currency: "USD".into(),
            rate: 1.0,
        }
    }
}

impl MoneyDisplay {
    /// 由设置解析（自动来源时 auto 优先、手填兜底；否则仅手填，缺省内置）。
    pub fn resolve(
        currency: &str,
        manual: &BTreeMap<String, f64>,
        auto: &BTreeMap<String, f64>,
        rate_source: &str,
    ) -> Self {
        let code = resolve_currency(currency);
        if code == "USD" {
            return Self::default();
        }
        let manual_rate = manual.get(code).copied().filter(|v| is_valid_rate(*v));
        let auto_rate = auto.get(code).copied().filter(|v| is_valid_rate(*v));
        let rate = if resolve_rate_source(rate_source) == "auto" {
            auto_rate.or(manual_rate)
        } else {
            manual_rate
        }
        .unwrap_or_else(|| default_exchange_rate(code));
        Self {
            currency: code.to_string(),
            rate,
        }
    }

    /// 固定小数位金额（`$1.23` / `¥8.36`）：换算后位数少的币种（JPY/KRW）最多两位；
    /// 四舍五入成 0 的极小金额改写两位有效数字（`¥0.0034`）。
    pub fn format(&self, usd: f64, digits: usize) -> String {
        let value = usd * self.rate;
        let symbol = currency_symbol(&self.currency);
        let shown = if self.currency == "USD" {
            digits
        } else {
            let fewer = match self.currency.as_str() {
                "JPY" | "KRW" => 2,
                _ => 0,
            };
            digits.saturating_sub(fewer).min(2)
        };
        let fixed = format!("{value:.shown$}");
        if shown < digits && value != 0.0 {
            if let Ok(parsed) = fixed.parse::<f64>() {
                if parsed == 0.0 {
                    let precise = two_sig(value);
                    return format!("{symbol}{precise}");
                }
            }
        }
        format!("{symbol}{}", group_thousands(&fixed))
    }

    /// 按大小取位数并去尾零（`$0.0081` / `$0.012` / `$1.25`）。
    pub fn compact(&self, usd: f64) -> String {
        let value = usd * self.rate;
        let prefix = currency_symbol(&self.currency);
        if value.abs() < 0.01 {
            format!("{prefix}{}", trim_float(value, 4))
        } else if value.abs() < 1.0 {
            format!("{prefix}{}", trim_float(value, 3))
        } else {
            format!("{prefix}{}", group_thousands(&format!("{value:.2}")))
        }
    }

    /// 侧栏这类窄处：100 以上不带小数（`¥280`），否则两位。
    pub fn short(&self, usd: f64) -> String {
        let value = usd * self.rate;
        let digits = if value.abs() >= 100.0 { 0 } else { 2 };
        self.format(usd, digits)
    }
}

fn two_sig(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let abs = value.abs();
    let exp = abs.log10().floor() as i32;
    let decimals = (1 - exp).max(0) as usize;
    let s = format!("{value:.decimals$}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn trim_float(value: f64, digits: usize) -> String {
    let s = format!("{value:.digits$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// 整数部分加千位分隔（换成日元、里拉后动辄七位数）。
fn group_thousands(fixed: &str) -> String {
    let (whole, frac) = match fixed.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (fixed, None),
    };
    let (sign, digits) = if let Some(rest) = whole.strip_prefix('-') {
        ("-", rest)
    } else {
        ("", whole)
    };
    let mut grouped = String::new();
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let grouped: String = grouped.chars().rev().collect();
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// 侧栏「今日」可选项（顺序即菜单和侧栏上的顺序）。
pub const SIDEBAR_TODAY_ITEMS: [&str; 4] = ["cost", "tokens", "requests", "hitRate"];

/// 侧栏那一格窄，两项已经是上下两行。
pub const SIDEBAR_TODAY_MAX_ITEMS: usize = 2;

/// 侧栏「今日」要显示的项：未设置只显示金额；空列表 = 不显示。
pub fn resolve_sidebar_today(items: Option<&[String]>) -> Vec<String> {
    let Some(list) = items else {
        return vec!["cost".to_string()];
    };
    list.iter()
        .filter(|k| SIDEBAR_TODAY_ITEMS.contains(&k.as_str()))
        .cloned()
        .collect()
}

/// 趋势图样式：未设置或认不出按柱形图。
pub fn resolve_trend_chart_type(s: &str) -> &'static str {
    if s.eq_ignore_ascii_case("area") {
        "area"
    } else {
        "bar"
    }
}

/// 请求日志列是否显示（只存用户改过的列；缺省显示）。
pub fn column_visible(overrides: &BTreeMap<String, bool>, col: &str) -> bool {
    overrides.get(col).copied().unwrap_or(true)
}

/// 自动获取的汇率多久算旧：半天（两个源都每天更新一次）。
pub const AUTO_RATE_MAX_AGE_MS: i64 = 12 * 60 * 60 * 1000;

/// 该不该去取新汇率：自动模式且没取过、或缓存已超过半天。
pub fn should_refresh_rates(source: &str, fetched_at_ms: i64, now_ms: i64) -> bool {
    if resolve_rate_source(source) != "auto" {
        return false;
    }
    fetched_at_ms <= 0 || now_ms - fetched_at_ms >= AUTO_RATE_MAX_AGE_MS
}

/// 解析 open.er-api.com/v6/latest/USD 响应（取我们支持的币种）。
pub fn parse_er_api_rates(json: &str) -> Option<BTreeMap<String, f64>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let rates = v.get("rates")?.as_object()?;
    let mut out = BTreeMap::new();
    for code in DISPLAY_CURRENCIES {
        if code == "USD" {
            continue;
        }
        if let Some(r) = rates.get(code).and_then(|x| x.as_f64()) {
            if is_valid_rate(r) {
                out.insert(code.to_string(), r);
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 解析 floatrates.com daily JSON 数组（`[{code, rate}, ...]`）。
pub fn parse_floatrates_rates(json: &str) -> Option<BTreeMap<String, f64>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let arr = v.as_array()?;
    let mut out = BTreeMap::new();
    for item in arr {
        let Some(code) = item.get("code").and_then(|c| c.as_str()) else {
            continue;
        };
        let code = code.to_ascii_uppercase();
        if !DISPLAY_CURRENCIES.contains(&code.as_str()) || code == "USD" {
            continue;
        }
        let rate = item
            .get("rate")
            .and_then(|r| r.as_f64().or_else(|| r.as_str().and_then(|s| s.parse().ok())));
        if let Some(r) = rate.filter(|r| is_valid_rate(*r)) {
            out.insert(code, r);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 自动获取汇率：主源 open.er-api.com，失败退 floatrates.com。
/// 返回（币种→汇率，来源名）。
pub fn fetch_auto_rates() -> Option<(BTreeMap<String, f64>, &'static str)> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "8",
        "https://open.er-api.com/v6/latest/USD",
    ]);
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let body = String::from_utf8_lossy(&out.stdout);
            if let Some(rates) = parse_er_api_rates(&body) {
                return Some((rates, "open.er-api.com"));
            }
        }
    }
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "8",
        "https://www.floatrates.com/daily/usd.json",
    ]);
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let body = String::from_utf8_lossy(&out.stdout);
            if let Some(rates) = parse_floatrates_rates(&body) {
                return Some((rates, "floatrates.com"));
            }
        }
    }
    None
}

/// 今日统计汇总（侧栏「今日」显示用）。
#[derive(Debug, Clone, Copy, Default)]
pub struct TodayStats {
    pub requests: u64,
    pub tokens: u64,
    pub cost_usd: f64,
    pub hit_rate: Option<f64>,
}

/// 把 token 数格式化为紧凑形式（`1.2k` / `3.4M`）。
pub fn format_tokens_compact(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_display_resolves_rate_by_source() {
        let mut manual = BTreeMap::new();
        manual.insert("CNY".to_string(), 6.5);
        let mut auto = BTreeMap::new();
        auto.insert("CNY".to_string(), 7.1);
        let m = MoneyDisplay::resolve("CNY", &manual, &auto, "manual");
        assert_eq!(m.currency, "CNY");
        assert_eq!(m.rate, 6.5);
        let a = MoneyDisplay::resolve("CNY", &manual, &auto, "auto");
        assert_eq!(a.rate, 7.1);
        // 自动无缓存回退手填
        let empty = BTreeMap::new();
        let fallback = MoneyDisplay::resolve("CNY", &manual, &empty, "auto");
        assert_eq!(fallback.rate, 6.5);
        // USD 恒为 1
        let usd = MoneyDisplay::resolve("usd", &manual, &auto, "auto");
        assert_eq!((usd.currency.as_str(), usd.rate), ("USD", 1.0));
        // 认不出的币种回退 USD
        assert_eq!(MoneyDisplay::resolve("XYZ", &manual, &auto, "auto").currency, "USD");
    }

    #[test]
    fn money_display_formats_symbols_and_grouping() {
        let usd = MoneyDisplay::default();
        assert_eq!(usd.format(1.23456, 4), "$1.2346");
        let cny = MoneyDisplay { currency: "CNY".into(), rate: 7.0 };
        assert_eq!(cny.format(1.5, 4), "¥10.50");
        // 极小金额改两位有效数字
        assert_eq!(cny.format(0.0001, 4), "¥0.0007");
        let jpy = MoneyDisplay { currency: "JPY".into(), rate: 158.0 };
        assert_eq!(jpy.format(1000.0, 4), "¥158,000.00");
        assert_eq!(cny.short(0.5), "¥3.50");
        assert_eq!(jpy.short(1.0), "¥158");
        assert_eq!(usd.compact(0.0081), "$0.0081");
        assert_eq!(usd.compact(0.0123), "$0.012");
        assert_eq!(usd.compact(1.25), "$1.25");
    }

    #[test]
    fn sidebar_today_defaults_and_empty_means_hidden() {
        assert_eq!(resolve_sidebar_today(None), vec!["cost".to_string()]);
        assert!(resolve_sidebar_today(Some(&[])).is_empty());
        assert_eq!(
            resolve_sidebar_today(Some(&[
                "requests".into(),
                "bogus".into(),
                "cost".into()
            ])),
            vec!["requests".to_string(), "cost".to_string()]
        );
    }

    #[test]
    fn column_and_chart_settings_resolve() {
        let mut cols = BTreeMap::new();
        cols.insert("tool".to_string(), false);
        assert!(!column_visible(&cols, "tool"));
        assert!(column_visible(&cols, "model"));
        assert_eq!(resolve_trend_chart_type("area"), "area");
        assert_eq!(resolve_trend_chart_type(""), "bar");
        assert_eq!(resolve_trend_chart_type("weird"), "bar");
    }

    #[test]
    fn refresh_rates_policy_and_parsers() {
        assert!(!should_refresh_rates("manual", 0, 1_000));
        assert!(should_refresh_rates("auto", 0, 1_000));
        assert!(!should_refresh_rates("auto", 10_000, 20_000));
        assert!(should_refresh_rates("auto", 10_000, 10_000 + AUTO_RATE_MAX_AGE_MS));
        let er = r#"{"result":"success","rates":{"CNY":7.12,"EUR":0.91,"JPY":150.2,"XYZ":9}}"#;
        let rates = parse_er_api_rates(er).unwrap();
        assert_eq!(rates.get("CNY"), Some(&7.12));
        assert_eq!(rates.get("JPY"), Some(&150.2));
        assert!(!rates.contains_key("XYZ"));
        let fr = r#"[{"code":"cny","rate":"6.99"},{"code":"EUR","rate":0.9},{"code":"ZZZ","rate":1}]"#;
        let rates = parse_floatrates_rates(fr).unwrap();
        assert_eq!(rates.get("CNY"), Some(&6.99));
        assert_eq!(rates.get("EUR"), Some(&0.9));
        assert!(!rates.contains_key("ZZZ"));
        assert!(parse_er_api_rates("not json").is_none());
    }

    #[test]
    fn tokens_compact_format() {
        assert_eq!(format_tokens_compact(999), "999");
        assert_eq!(format_tokens_compact(1_200), "1.2k");
        assert_eq!(format_tokens_compact(3_400_000), "3.4M");
    }
}
