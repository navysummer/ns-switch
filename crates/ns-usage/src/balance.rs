//! 供应商账户余额查询（对齐 cc-switch `services/balance.rs`）：
//! 支持 DeepSeek、StepFun、SiliconFlow（国内/国际）、OpenRouter、Novita AI、
//! 小米 MiMo、MiniMax（按量付费）与 88API 的余额查询（curl 子进程，无 HTTP 依赖）。

use crate::Usage;

/// 余额供应商（按接口地址 host 识别）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceProvider {
    DeepSeek,
    StepFun,
    SiliconFlow,
    SiliconFlowEn,
    OpenRouter,
    NovitaAI,
    Mimo,
    MiniMax { is_cn: bool },
    /// 88API（New API 部署；携带 origin 见 [`api88_origin`]）。
    Api88,
}

impl BalanceProvider {
    /// 展示名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::DeepSeek => "DeepSeek",
            Self::StepFun => "StepFun",
            Self::SiliconFlow => "SiliconFlow",
            Self::SiliconFlowEn => "SiliconFlow (EN)",
            Self::OpenRouter => "OpenRouter",
            Self::NovitaAI => "Novita AI",
            Self::Mimo => "Xiaomi MiMo",
            Self::MiniMax { .. } => "MiniMax",
            Self::Api88 => "88API",
        }
    }
}

/// 从 URL 提取小写 host（去端口/凭据/尾点）。
fn host_of(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let rest = trimmed.split_once("://").map(|(_, r)| r).unwrap_or(trimmed);
    let authority = rest.split('/').next()?;
    let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let host = host_port.split(':').next()?;
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// host 是否等于或属于给定域名（按标签边界匹配，避免伪造后缀）。
fn host_matches(host: &str, domains: &[&str]) -> bool {
    domains
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// 88API 的 origin（仅 HTTPS 的 `88api.ai` / `88api.net` 及其子域名）。
pub fn api88_origin(base_url: &str) -> Option<String> {
    let trimmed = base_url.trim();
    let rest = trimmed.strip_prefix("https://")?;
    let authority = rest.split('/').next()?;
    let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, Some(p)),
        _ => (host_port, None),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if !host_matches(&host, &["88api.ai", "88api.net"]) {
        return None;
    }
    Some(match port {
        Some(p) => format!("https://{host}:{p}"),
        None => format!("https://{host}"),
    })
}

/// 按接口地址识别余额供应商。
pub fn detect_balance_provider(base_url: &str) -> Option<BalanceProvider> {
    let host = host_of(base_url)?;
    if host_matches(&host, &["api.deepseek.com"]) {
        Some(BalanceProvider::DeepSeek)
    } else if host_matches(&host, &["api.stepfun.ai", "api.stepfun.com"]) {
        Some(BalanceProvider::StepFun)
    } else if host_matches(&host, &["api.siliconflow.cn"]) {
        Some(BalanceProvider::SiliconFlow)
    } else if host_matches(&host, &["api.siliconflow.com"]) {
        Some(BalanceProvider::SiliconFlowEn)
    } else if host_matches(&host, &["openrouter.ai"]) {
        Some(BalanceProvider::OpenRouter)
    } else if host_matches(&host, &["api.novita.ai"]) {
        Some(BalanceProvider::NovitaAI)
    } else if host_matches(&host, &["api.xiaomimimo.com"]) {
        Some(BalanceProvider::Mimo)
    } else if host_matches(&host, &["api.minimaxi.com", "api.minimax.cn"]) {
        Some(BalanceProvider::MiniMax { is_cn: true })
    } else if host_matches(&host, &["api.minimax.io"]) {
        Some(BalanceProvider::MiniMax { is_cn: false })
    } else if api88_origin(base_url).is_some() {
        Some(BalanceProvider::Api88)
    } else {
        None
    }
}

/// 解析 JSON 字段为 f64（兼容数字与字符串）。
fn parse_f64_field(obj: &serde_json::Value, field: &str) -> Option<f64> {
    let v = obj.get(field)?;
    let n = match v {
        serde_json::Value::Number(n) => n.as_f64()?,
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// curl GET JSON：返回 `(http_code, body)`；传输失败返回 Err。
fn curl_get(url: &str, api_key: &str) -> Result<(u16, String), String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sS", "-m", "15", "-w", "\n%{http_code}", "-H", "Accept: application/json"]);
    if !api_key.trim().is_empty() {
        cmd.args(["-H", &format!("Authorization: Bearer {}", api_key.trim())]);
    }
    cmd.arg(url);
    let out = cmd.output().map_err(|e| format!("执行 curl 失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!(
            "请求失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let (body, code) = match stdout.rsplit_once('\n') {
        Some((b, c)) => (b.to_string(), c.trim().parse::<u16>().unwrap_or(0)),
        None => (stdout.to_string(), 0),
    };
    Ok((code, body))
}

fn require_ok(code: u16, body: &str, provider: &str) -> Result<serde_json::Value, String> {
    match code {
        401 | 403 => return Err(format!("{provider} 鉴权失败 (HTTP {code})")),
        c if !(200..300).contains(&c) => {
            let brief: String = body.chars().take(120).collect();
            return Err(format!("{provider} 查询失败 (HTTP {c}): {brief}"));
        }
        _ => {}
    }
    serde_json::from_str::<serde_json::Value>(body)
        .map_err(|e| format!("{provider} 响应解析失败: {e}"))
}

fn balance_usage(
    provider: &str,
    source: &str,
    remaining: Option<f64>,
    total: Option<f64>,
    used: Option<f64>,
    currency: &str,
) -> Usage {
    Usage {
        total,
        used,
        remaining,
        reset_at: None,
        unit: "余额".into(),
        currency: Some(currency.to_string()),
        source: format!("{provider} · {source}"),
        window_secs: None,
    }
}

/// 多个币种钱包时选择主钱包：优先有余额的，否则第一个。
fn pick_wallet(rows: Vec<(Option<f64>, Option<f64>, Option<f64>, String)>) -> Option<(Option<f64>, Option<f64>, Option<f64>, String)> {
    if rows.is_empty() {
        return None;
    }
    let idx = rows
        .iter()
        .position(|(rem, _, _, _)| rem.unwrap_or(0.0) > 0.0)
        .unwrap_or(0);
    rows.into_iter().nth(idx)
}

/// 解析 DeepSeek 余额响应。
pub fn parse_deepseek_balance(v: &serde_json::Value) -> Result<Usage, String> {
    let infos = v
        .get("balance_infos")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "DeepSeek 响应缺少 balance_infos".to_string())?;
    let rows: Vec<(Option<f64>, Option<f64>, Option<f64>, String)> = infos
        .iter()
        .map(|info| {
            let cur = info
                .get("currency")
                .and_then(|c| c.as_str())
                .unwrap_or("CNY")
                .to_string();
            (parse_f64_field(info, "total_balance"), None, None, cur)
        })
        .collect();
    let (rem, total, used, cur) = pick_wallet(rows).ok_or_else(|| "DeepSeek 无余额信息".to_string())?;
    Ok(balance_usage("DeepSeek", "余额查询", rem, total, used, &cur))
}

/// 解析 StepFun 余额响应。
pub fn parse_stepfun_balance(v: &serde_json::Value) -> Result<Usage, String> {
    let balance = parse_f64_field(v, "balance")
        .ok_or_else(|| "StepFun 响应缺少 balance".to_string())?;
    Ok(balance_usage("StepFun", "余额查询", Some(balance), None, None, "CNY"))
}

/// 解析 SiliconFlow 余额响应。
pub fn parse_siliconflow_balance(v: &serde_json::Value, is_cn: bool) -> Result<Usage, String> {
    let data = v
        .get("data")
        .ok_or_else(|| "SiliconFlow 响应缺少 data".to_string())?;
    let total = parse_f64_field(data, "totalBalance")
        .ok_or_else(|| "SiliconFlow 响应缺少 totalBalance".to_string())?;
    let unit = if is_cn { "CNY" } else { "USD" };
    let label = if is_cn { "SiliconFlow" } else { "SiliconFlow (EN)" };
    Ok(balance_usage(label, "余额查询", Some(total), None, None, unit))
}

/// 解析 OpenRouter `/credits` 余额响应。
pub fn parse_openrouter_credits(v: &serde_json::Value) -> Result<Usage, String> {
    let data = v.get("data").unwrap_or(v);
    let total = parse_f64_field(data, "total_credits")
        .ok_or_else(|| "OpenRouter 响应缺少 total_credits".to_string())?;
    let used = parse_f64_field(data, "total_usage")
        .ok_or_else(|| "OpenRouter 响应缺少 total_usage".to_string())?;
    let remaining = total - used;
    if !remaining.is_finite() {
        return Err("OpenRouter 余额非法".into());
    }
    Ok(balance_usage(
        "OpenRouter",
        "余额查询",
        Some(remaining),
        Some(total),
        Some(used),
        "USD",
    ))
}

/// 解析 OpenRouter `/key` 响应（非管理员 Key 的回落接口）。
pub fn parse_openrouter_key(v: &serde_json::Value) -> Result<Usage, String> {
    let data = v
        .get("data")
        .filter(|d| d.is_object())
        .or_else(|| v.is_object().then_some(v))
        .ok_or_else(|| "OpenRouter /key 响应缺少 data".to_string())?;
    let usage = parse_f64_field(data, "usage")
        .ok_or_else(|| "OpenRouter /key 响应缺少 usage".to_string())?;
    let limit = data.get("limit").filter(|l| !l.is_null());
    let total = match limit {
        Some(_) => Some(
            parse_f64_field(data, "limit")
                .ok_or_else(|| "OpenRouter /key 响应 limit 非法".to_string())?,
        ),
        None => None,
    };
    let remaining = match data.get("limit_remaining").filter(|l| !l.is_null()) {
        Some(_) => Some(
            parse_f64_field(data, "limit_remaining")
                .ok_or_else(|| "OpenRouter /key 响应 limit_remaining 非法".to_string())?,
        ),
        None => None,
    };
    if total.is_some() != remaining.is_some() {
        return Err("OpenRouter /key 响应 limit 字段不一致".into());
    }
    let used = match (total, remaining) {
        (Some(t), Some(r)) => Some(t - r),
        _ => Some(usage),
    };
    Ok(balance_usage(
        "OpenRouter",
        "Key 限额",
        remaining,
        total,
        used,
        "USD",
    ))
}

/// 解析 Novita AI 余额响应。
pub fn parse_novita_balance(v: &serde_json::Value) -> Result<Usage, String> {
    let available = parse_f64_field(v, "availableBalance")
        .ok_or_else(|| "Novita 响应缺少 availableBalance".to_string())?;
    Ok(balance_usage(
        "Novita AI",
        "余额查询",
        Some(available),
        None,
        None,
        "USD",
    ))
}

/// 解析小米 MiMo 余额响应（可用余额 = total_available - frozen_balance）。
pub fn parse_mimo_balance(v: &serde_json::Value) -> Result<Usage, String> {
    let infos = v
        .get("balance_infos")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "MiMo 响应缺少 balance_infos".to_string())?;
    let rows: Vec<(Option<f64>, Option<f64>, Option<f64>, String)> = infos
        .iter()
        .filter_map(|info| {
            let total = parse_f64_field(info, "total_available")?;
            let frozen = parse_f64_field(info, "frozen_balance").unwrap_or(0.0);
            let cur = info
                .get("currency")
                .and_then(|c| c.as_str())
                .unwrap_or("CNY")
                .to_string();
            Some((Some(total - frozen), None, None, cur))
        })
        .collect();
    let (rem, total, used, cur) = pick_wallet(rows).ok_or_else(|| "MiMo 响应格式不符".to_string())?;
    Ok(balance_usage("Xiaomi MiMo", "余额查询", rem, total, used, &cur))
}

/// 解析 MiniMax 按量付费余额响应。
pub fn parse_minimax_balance(v: &serde_json::Value, is_cn: bool) -> Result<Usage, String> {
    let available = parse_f64_field(v, "available_amount")
        .ok_or_else(|| "MiniMax 响应缺少 available_amount".to_string())?;
    let cur = v
        .get("currency")
        .and_then(|c| c.as_str())
        .unwrap_or(if is_cn { "CNY" } else { "USD" });
    Ok(balance_usage(
        "MiniMax",
        "余额查询",
        Some(available),
        None,
        None,
        cur,
    ))
}

/// 88API 额度单位：500000 = ¥1。
const API88_QUOTA_PER_CNY: f64 = 500000.0;

/// 解析 88API 余额响应（优先账户钱包 user_quota，其次 Key 自身额度）。
pub fn parse_88api_balance(v: &serde_json::Value) -> Result<Usage, String> {
    let ok = v.get("code").and_then(|c| c.as_bool()) == Some(true);
    let data = v
        .get("data")
        .filter(|d| ok && d.is_object())
        .ok_or_else(|| {
            let msg = v
                .get("message")
                .and_then(|m| m.as_str())
                .filter(|m| !m.is_empty())
                .unwrap_or("88API 响应无效");
            msg.to_string()
        })?;
    let amount = |obj: &serde_json::Value, field: &str| {
        parse_f64_field(obj, field)
            .map(|v| v / API88_QUOTA_PER_CNY)
            .filter(|v| v.is_finite())
    };
    if let Some(wallet) = data.get("user_quota").filter(|w| w.is_object()) {
        let remaining = amount(wallet, "total_available")
            .ok_or_else(|| "88API 钱包余额无效".to_string())?;
        return Ok(balance_usage(
            "88API",
            "账户钱包",
            Some(remaining),
            None,
            None,
            "CNY",
        ));
    }
    if data.get("unlimited_quota").and_then(|u| u.as_bool()) == Some(false) {
        return Ok(balance_usage(
            "88API",
            "Key 额度",
            amount(data, "total_available"),
            amount(data, "total_granted"),
            amount(data, "total_used"),
            "CNY",
        ));
    }
    Err("88API 未返回可查询额度（Key 为无限额度且未开启钱包查询）".into())
}

/// 查询供应商余额（按 base_url 自动识别供应商，curl 子进程）。
pub fn query_balance(base_url: &str, api_key: &str) -> Result<Usage, String> {
    let provider = detect_balance_provider(base_url)
        .ok_or_else(|| format!("该地址不支持余额查询：{base_url}"))?;
    if api_key.trim().is_empty() {
        return Err("缺少 API 密钥".into());
    }
    match provider {
        BalanceProvider::DeepSeek => {
            let (code, body) = curl_get("https://api.deepseek.com/user/balance", api_key)?;
            let v = require_ok(code, &body, "DeepSeek")?;
            parse_deepseek_balance(&v)
        }
        BalanceProvider::StepFun => {
            let (code, body) = curl_get("https://api.stepfun.com/v1/accounts", api_key)?;
            let v = require_ok(code, &body, "StepFun")?;
            parse_stepfun_balance(&v)
        }
        BalanceProvider::SiliconFlow | BalanceProvider::SiliconFlowEn => {
            let is_cn = provider == BalanceProvider::SiliconFlow;
            let domain = if is_cn {
                "api.siliconflow.cn"
            } else {
                "api.siliconflow.com"
            };
            let (code, body) = curl_get(&format!("https://{domain}/v1/user/info"), api_key)?;
            let v = require_ok(code, &body, "SiliconFlow")?;
            parse_siliconflow_balance(&v, is_cn)
        }
        BalanceProvider::OpenRouter => {
            let (code, body) = curl_get("https://openrouter.ai/api/v1/credits", api_key)?;
            if code == 403 {
                let (code2, body2) = curl_get("https://openrouter.ai/api/v1/key", api_key)?;
                let v = require_ok(code2, &body2, "OpenRouter")?;
                return parse_openrouter_key(&v);
            }
            let v = require_ok(code, &body, "OpenRouter")?;
            parse_openrouter_credits(&v)
        }
        BalanceProvider::NovitaAI => {
            let (code, body) = curl_get("https://api.novita.ai/v3/user/balance", api_key)?;
            let v = require_ok(code, &body, "Novita AI")?;
            parse_novita_balance(&v)
        }
        BalanceProvider::Mimo => {
            let (code, body) =
                curl_get("https://api.xiaomimimo.com/v1/platform/balance", api_key)?;
            let v = require_ok(code, &body, "Xiaomi MiMo")?;
            parse_mimo_balance(&v)
        }
        BalanceProvider::MiniMax { is_cn } => {
            let host = if is_cn {
                "https://api.minimax.cn"
            } else {
                "https://api.minimax.io"
            };
            let (code, body) = curl_get(&format!("{host}/v1/admin/balance"), api_key)?;
            let v = require_ok(code, &body, "MiniMax")?;
            parse_minimax_balance(&v, is_cn)
        }
        BalanceProvider::Api88 => {
            let origin = api88_origin(base_url)
                .ok_or_else(|| "88API origin 无效".to_string())?;
            let (code, body) = curl_get(&format!("{origin}/api/usage/token/"), api_key)?;
            let v = require_ok(code, &body, "88API")?;
            parse_88api_balance(&v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_balance_providers_by_host() {
        assert_eq!(
            detect_balance_provider("https://api.deepseek.com/v1/chat/completions"),
            Some(BalanceProvider::DeepSeek)
        );
        assert_eq!(
            detect_balance_provider("https://api.stepfun.com/v1"),
            Some(BalanceProvider::StepFun)
        );
        assert_eq!(
            detect_balance_provider("https://api.siliconflow.cn/v1"),
            Some(BalanceProvider::SiliconFlow)
        );
        assert_eq!(
            detect_balance_provider("https://api.siliconflow.com/v1"),
            Some(BalanceProvider::SiliconFlowEn)
        );
        assert_eq!(
            detect_balance_provider("https://openrouter.ai/api/v1"),
            Some(BalanceProvider::OpenRouter)
        );
        assert_eq!(
            detect_balance_provider("https://api.novita.ai/v3/openai"),
            Some(BalanceProvider::NovitaAI)
        );
        assert_eq!(
            detect_balance_provider("https://api.xiaomimimo.com/v1"),
            Some(BalanceProvider::Mimo)
        );
        assert_eq!(
            detect_balance_provider("https://api.minimax.io/v1"),
            Some(BalanceProvider::MiniMax { is_cn: false })
        );
        assert_eq!(
            detect_balance_provider("https://api.minimax.cn/v1"),
            Some(BalanceProvider::MiniMax { is_cn: true })
        );
        assert_eq!(
            detect_balance_provider("https://88api.ai/v1"),
            Some(BalanceProvider::Api88)
        );
        assert_eq!(detect_balance_provider("https://88api.ai.evil.com/v1"), None);
        assert_eq!(detect_balance_provider("http://88api.ai/v1"), None);
        assert_eq!(detect_balance_provider("https://api.anthropic.com"), None);
    }

    #[test]
    fn parses_balance_payloads() {
        let ds = serde_json::json!({
            "is_available": true,
            "balance_infos": [
                {"currency": "CNY", "total_balance": "0.00"},
                {"currency": "USD", "total_balance": "12.34"}
            ]
        });
        let u = parse_deepseek_balance(&ds).unwrap();
        assert_eq!(u.remaining, Some(12.34));
        assert_eq!(u.currency.as_deref(), Some("USD"));

        let sf = serde_json::json!({"code": 20000, "data": {"totalBalance": "8.5"}});
        let u = parse_siliconflow_balance(&sf, true).unwrap();
        assert_eq!(u.remaining, Some(8.5));
        assert_eq!(u.currency.as_deref(), Some("CNY"));

        let or_credits = serde_json::json!({"data": {"total_credits": 10.0, "total_usage": 3.5}});
        let u = parse_openrouter_credits(&or_credits).unwrap();
        assert_eq!(u.remaining, Some(6.5));
        assert_eq!(u.total, Some(10.0));
        assert_eq!(u.used, Some(3.5));

        let or_key = serde_json::json!({"data": {"usage": 1.0, "limit": 5.0, "limit_remaining": 4.0}});
        let u = parse_openrouter_key(&or_key).unwrap();
        assert_eq!(u.remaining, Some(4.0));
        assert_eq!(u.total, Some(5.0));
        assert_eq!(u.used, Some(1.0));

        let mimo = serde_json::json!({
            "balance_infos": [{"currency": "CNY", "total_available": "10.00", "frozen_balance": "2.50"}]
        });
        let u = parse_mimo_balance(&mimo).unwrap();
        assert_eq!(u.remaining, Some(7.5));

        let mm = serde_json::json!({"available_amount": "-1.20", "currency": "USD"});
        let u = parse_minimax_balance(&mm, false).unwrap();
        assert_eq!(u.remaining, Some(-1.2));
        assert_eq!(u.currency.as_deref(), Some("USD"));

        let api88 = serde_json::json!({
            "code": true,
            "data": {"unlimited_quota": true, "user_quota": {"total_available": 2500000}}
        });
        let u = parse_88api_balance(&api88).unwrap();
        assert_eq!(u.remaining, Some(5.0));
        assert_eq!(u.currency.as_deref(), Some("CNY"));

        let api88_key = serde_json::json!({
            "code": true,
            "data": {"unlimited_quota": false, "total_available": 500000, "total_granted": 1000000, "total_used": 500000}
        });
        let u = parse_88api_balance(&api88_key).unwrap();
        assert_eq!(u.remaining, Some(1.0));
        assert_eq!(u.total, Some(2.0));
        assert_eq!(u.used, Some(1.0));

        let bad = serde_json::json!({"code": false, "message": "invalid token"});
        assert!(parse_88api_balance(&bad).unwrap_err().contains("invalid token"));
    }
}
