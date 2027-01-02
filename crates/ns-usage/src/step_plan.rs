//! 阶跃 Step Plan（Stepcode）套餐用量查询（对齐 cc-switch `services/stepcode_account/quota.rs`）。
//!
//! `GET https://api.stepfun.com/step_plan/v1/usage`（国内）/
//! `GET https://api.stepfun.ai/step_plan/v1/usage`（海外），`Authorization: Bearer <key>`。

use serde_json::Value;

use crate::{QuotaTierLine, Usage};

const CN_USAGE_URL: &str = "https://api.stepfun.com/step_plan/v1/usage";
const OVERSEA_USAGE_URL: &str = "https://api.stepfun.ai/step_plan/v1/usage";

/// 根据 base_url 选择国内/海外用量端点。
pub fn step_plan_usage_url(base_url: &str) -> &'static str {
    let lower = base_url.to_ascii_lowercase();
    let host = lower
        .split("://")
        .nth(1)
        .unwrap_or(&lower)
        .split('/')
        .next()
        .unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host == "api.stepfun.ai" || host.ends_with(".stepfun.ai") {
        OVERSEA_USAGE_URL
    } else {
        CN_USAGE_URL
    }
}

/// base_url 是否指向阶跃（api.stepfun.com / api.stepfun.ai）。
pub fn is_stepfun_base_url(base_url: &str) -> bool {
    let lower = base_url.to_ascii_lowercase();
    let host = lower
        .split("://")
        .nth(1)
        .unwrap_or(&lower)
        .split('/')
        .next()
        .unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    host == "api.stepfun.com"
        || host.ends_with(".stepfun.com")
        || host == "api.stepfun.ai"
        || host.ends_with(".stepfun.ai")
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
    .filter(|n| n.is_finite() && *n >= 0.0)
}

fn percent(v: Option<&Value>) -> Option<f64> {
    v?.as_f64()
        .filter(|p| p.is_finite() && (0.0..=100.0).contains(p))
}

fn ms_to_secs(ms: i64) -> Option<i64> {
    (ms > 0).then_some(ms / 1000)
}

fn text_of(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[derive(Default)]
struct BucketAgg {
    total: f64,
    rem: f64,
    count: usize,
    single_pct: Option<f64>,
    reset_ms: Option<i64>,
}

impl BucketAgg {
    fn push(&mut self, b: &serde_json::Map<String, Value>) {
        let (Some(t), Some(r)) = (num(b.get("total")), num(b.get("remaining"))) else {
            return;
        };
        self.count += 1;
        self.total += t;
        self.rem += r;
        self.single_pct = (self.count == 1)
            .then(|| percent(b.get("used_percent")))
            .flatten();
        self.reset_ms = b
            .get("resets_at_ms")
            .and_then(Value::as_i64)
            .or(self.reset_ms);
    }

    fn used_pct(&self) -> Option<f64> {
        if self.count == 1 {
            if let Some(p) = self.single_pct {
                return Some(p);
            }
        }
        (self.total > 0.0).then(|| ((self.total - self.rem).max(0.0) / self.total * 100.0).clamp(0.0, 100.0))
    }
}

/// 解析 `/step_plan/v1/usage` 响应为 `Usage`。
pub fn parse_step_plan_usage(body: &Value) -> Result<Usage, String> {
    let root = body.as_object().ok_or_else(|| "响应不是 JSON 对象".to_string())?;
    if let Some(v) = root.get("schema_version").and_then(Value::as_i64) {
        if v != 1 {
            return Err(format!("不支持的 schema_version: {v}"));
        }
    }
    let plan = root
        .get("plan")
        .and_then(Value::as_object)
        .ok_or_else(|| "缺少 plan".to_string())?;
    let quota = root
        .get("quota")
        .and_then(Value::as_object)
        .ok_or_else(|| "缺少 quota".to_string())?;
    let family = plan
        .get("family")
        .and_then(Value::as_str)
        .ok_or_else(|| "缺少 plan.family".to_string())?;
    let plan_name = text_of(plan.get("name")).or_else(|| {
        (family != "none").then(|| "Step Plan".to_string())
    });
    let source_prefix = match plan_name {
        Some(n) => format!("Step Plan · {n}"),
        None => "Step Plan".to_string(),
    };
    let sub_exp_ms = plan
        .get("subscription")
        .and_then(|s| s.get("expires_at_ms"))
        .and_then(Value::as_i64);
    let reason = text_of(quota.get("reason"));

    match family {
        "coding" => {
            let wins = quota
                .get("windows")
                .and_then(Value::as_array)
                .ok_or_else(|| "缺少 quota.windows".to_string())?;
            let mut tiers: Vec<QuotaTierLine> = Vec::new();
            for (id, name, window_secs) in [
                ("five_hour", "5h", Some(5 * 3600i64)),
                ("weekly", "周", Some(7 * 86400i64)),
            ] {
                if let Some(w) = wins
                    .iter()
                    .filter_map(Value::as_object)
                    .find(|w| w.get("id").and_then(Value::as_str) == Some(id))
                {
                    if !w.get("limited").and_then(Value::as_bool).unwrap_or(false) {
                        continue;
                    }
                    let Some(pct) = percent(w.get("used_percent")) else {
                        continue;
                    };
                    tiers.push(QuotaTierLine {
                        name: name.to_string(),
                        utilization: pct,
                        resets_at: w.get("resets_at_ms").and_then(Value::as_i64).and_then(ms_to_secs),
                        window_secs,
                    });
                }
            }
            if tiers.is_empty() {
                return Err(reason.unwrap_or_else(|| "套餐未返回可用额度窗口".into()));
            }
            Ok(ns_usage_from_tiers(&tiers, &source_prefix))
        }
        "token" => {
            let (mut sub, mut topup) = (BucketAgg::default(), BucketAgg::default());
            for b in quota
                .get("credit_buckets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object)
            {
                match b.get("type").and_then(Value::as_str) {
                    Some("subscription") => sub.push(b),
                    Some("topup") => topup.push(b),
                    _ => {}
                }
            }
            let primary = if sub.count > 0 {
                Some(&sub)
            } else if topup.count > 0 {
                Some(&topup)
            } else {
                None
            };
            let Some(agg) = primary else {
                return Err(reason.unwrap_or_else(|| "无可用积分桶".into()));
            };
            let reset_at = agg.reset_ms.or(sub_exp_ms).and_then(ms_to_secs);
            let pct = agg.used_pct().unwrap_or(0.0);
            let mut source = format!("{source_prefix} · 积分");
            if topup.count > 0 && sub.count > 0 && topup.total > 0.0 {
                let topup_pct = topup.used_pct().unwrap_or(0.0);
                source.push_str(&format!("（加量包 {topup_pct:.0}%）"));
            }
            Ok(Usage {
                used: Some((agg.total - agg.rem).max(0.0)),
                remaining: Some(agg.rem.max(0.0)),
                total: Some(agg.total),
                reset_at,
                unit: "credits".into(),
                currency: None,
                source,
                window_secs: None,
                // 保留百分比给调用方在必要时展示
                ..Usage::default()
            }
            .with_percent(pct))
        }
        "none" => Err(reason.unwrap_or_else(|| "无生效的 Step Plan 订阅".into())),
        other => Err(format!("不支持的套餐类型: {other}")),
    }
}

/// `Usage` 没有单独的百分比字段，这里把百分比塞入 `used`/`remaining`/`total`（%）的辅助构造。
impl Usage {
    fn with_percent(self, pct: f64) -> Usage {
        Usage {
            used: Some(pct),
            remaining: Some((100.0 - pct).max(0.0)),
            total: Some(100.0),
            unit: "%".into(),
            ..self
        }
    }
}

fn ns_usage_from_tiers(tiers: &[QuotaTierLine], source: &str) -> Usage {
    let top = tiers
        .iter()
        .max_by(|a, b| {
            a.utilization
                .partial_cmp(&b.utilization)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("tiers 非空");
    let util = top.utilization.clamp(0.0, 100.0);
    let label = if tiers.len() > 1 {
        format!("{source} · {}", top.name)
    } else {
        source.to_string()
    };
    Usage {
        total: Some(100.0),
        used: Some(util),
        remaining: Some((100.0 - util).max(0.0)),
        reset_at: top.resets_at,
        unit: "%".into(),
        currency: None,
        source: label,
        window_secs: top.window_secs,
    }
}

/// 查询 Step Plan 用量（curl GET）。
pub fn query_step_plan_usage(base_url: &str, api_key: &str) -> Result<Usage, String> {
    let url = step_plan_usage_url(base_url);
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "-m",
            "12",
            "-w",
            "\n%{http_code}",
            "-H",
            &format!("Authorization: Bearer {}", api_key.trim()),
            "-H",
            "Accept: application/json",
            url,
        ])
        .output()
        .map_err(|e| format!("执行 curl 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (body, code) = stdout.rsplit_once('\n').unwrap_or((&stdout, ""));
    let code = code.trim().parse::<u16>().unwrap_or(0);
    match code {
        200..=299 => {}
        401 => return Err("鉴权失败（HTTP 401），请检查 Step Plan 密钥".into()),
        403 => return Err("个人套餐用量不支持该凭据范围（HTTP 403）".into()),
        404 => return Err("该平台暂未提供用量接口（HTTP 404）".into()),
        429 => return Err("查询过于频繁（HTTP 429），请稍后再试".into()),
        c => {
            let snippet: String = body.trim().chars().take(160).collect();
            return Err(format!("API 错误（HTTP {c}）：{snippet}"));
        }
    }
    let v: Value = serde_json::from_str(body).map_err(|e| format!("解析响应失败: {e}"))?;
    parse_step_plan_usage(&v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolves_cn_and_oversea_urls() {
        assert_eq!(
            step_plan_usage_url("https://api.stepfun.com/v1"),
            CN_USAGE_URL
        );
        assert_eq!(
            step_plan_usage_url("https://api.stepfun.ai/step_plan/v1"),
            OVERSEA_USAGE_URL
        );
        assert_eq!(step_plan_usage_url("step_plan"), CN_USAGE_URL);
        assert!(is_stepfun_base_url("https://api.stepfun.com/v1"));
        assert!(is_stepfun_base_url("api.stepfun.ai/v1"));
        assert!(!is_stepfun_base_url("https://api.openai.com/v1"));
        assert!(!is_stepfun_base_url("https://stepfun.com.evil.example/v1"));
    }

    #[test]
    fn parses_coding_family_windows() {
        let body = json!({
            "schema_version": 1,
            "plan": {"state": "known", "family": "coding", "name": "Step Plan Pro",
                "subscription": {"id": "1", "expires_at_ms": 1738368000000_i64}},
            "quota": {"windows": [
                {"id": "five_hour", "limited": true, "used_percent": 42.0, "resets_at_ms": 1735700000000_i64},
                {"id": "weekly", "limited": true, "used_percent": 80.0, "resets_at_ms": 1736000000000_i64}
            ]}
        });
        let u = parse_step_plan_usage(&body).unwrap();
        assert_eq!(u.used, Some(80.0));
        assert_eq!(u.remaining, Some(20.0));
        assert_eq!(u.unit, "%");
        assert!(u.source.contains("Step Plan Pro"));
        assert!(u.source.contains("周"));
        assert!(u.reset_at.is_some());
        assert_eq!(u.window_secs, Some(7 * 86400));
    }

    #[test]
    fn parses_token_family_credits_with_topup_note() {
        let body = json!({
            "schema_version": 1,
            "plan": {"state": "known", "family": "token", "name": "Step Plan Credits"},
            "quota": {"credit_buckets": [
                {"type": "subscription", "total": "1000", "remaining": "250"},
                {"type": "topup", "total": "500", "remaining": "400"}
            ]}
        });
        let u = parse_step_plan_usage(&body).unwrap();
        // 订阅桶 75% 已用
        assert_eq!(u.used, Some(75.0));
        assert_eq!(u.remaining, Some(25.0));
        assert_eq!(u.unit, "%");
        assert!(u.source.contains("积分"));
        assert!(u.source.contains("加量包 20%"), "{}", u.source);
    }

    #[test]
    fn rejects_none_family_and_unsupported_schema() {
        let none = json!({
            "schema_version": 1,
            "plan": {"family": "none"},
            "quota": {"reason": "No active subscription"}
        });
        let err = parse_step_plan_usage(&none).unwrap_err();
        assert!(err.contains("No active subscription"));
        let bad = json!({"schema_version": 2, "plan": {}, "quota": {}});
        assert!(parse_step_plan_usage(&bad).unwrap_err().contains("schema_version"));
        let other = json!({"plan": {"family": "weird"}, "quota": {}});
        assert!(parse_step_plan_usage(&other).unwrap_err().contains("weird"));
    }
}
