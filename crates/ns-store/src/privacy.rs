//! 隐私过滤器：请求转发到上游 LLM 前对 PII 与密钥脱敏（对齐 cc-switch `PrivacyFilterConfig`）。
//!
//! 三层检测（纯正则，无模型，线性时间）：
//! - 自定义规则：字面关键词与正则表达式，可自定义占位符；
//! - 密钥/凭证：常见 API Key 形态（`sk-`、`ghp_`、`AKIA`、`xox?-`、`AIza`、JWT、Bearer）；
//! - 结构化 PII：邮箱、手机号、身份证、银行卡（Luhn 校验）、IPv4（排除回环/未指定/广播）。
//!
//! 各层命中区间合并去重叠（先收集、按起点排序、优先级靠前者保留），单遍重建文本。
//! 默认只改写用户输入与系统提示，不改写工具调用参数（避免破坏协议语义）与工具结果
//! （`filter_tool_results` 可单独开启）。

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn default_true() -> bool {
    true
}

/// 自定义脱敏规则（关键词或正则）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrivacyCustomRule {
    /// 匹配内容：字面关键词或正则源码。
    #[serde(default)]
    pub pattern: String,
    /// 是否按正则解释（false = 字面关键词）。
    #[serde(default)]
    pub is_regex: bool,
    /// 替换占位符（空 = `[REDACTED]`）。
    #[serde(default)]
    pub placeholder: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// 内置规则 id（可被 `builtin_overrides` 单独启停）。
pub const BUILTIN_RULES: [(&str, &str); 6] = [
    ("email", "邮箱"),
    ("phone", "手机号"),
    ("id_card", "身份证"),
    ("bank_card", "银行卡"),
    ("ip", "IPv4"),
    ("secret", "密钥/凭证"),
];

/// 单个内置规则的覆盖项（缺省启用）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrivacyBuiltinOverride {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// 隐私过滤配置（存 `config.json` 的 `settings.privacy_filter`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrivacyFilterConfig {
    /// 总开关（默认关闭，用户需手动启用）。
    #[serde(default)]
    pub enabled: bool,
    /// 同时过滤工具结果（默认关闭；开启后模型拿不到工具结果原文）。
    #[serde(default)]
    pub filter_tool_results: bool,
    /// 自定义关键词 / 正则规则列表。
    #[serde(default)]
    pub custom_rules: Vec<PrivacyCustomRule>,
    /// 内置规则的差异化覆盖（key 为内置规则 id：email/phone/id_card/bank_card/ip/secret）。
    #[serde(default)]
    pub builtin_overrides: std::collections::BTreeMap<String, PrivacyBuiltinOverride>,
}

impl Default for PrivacyFilterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            filter_tool_results: false,
            custom_rules: Vec::new(),
            builtin_overrides: std::collections::BTreeMap::new(),
        }
    }
}

impl PrivacyFilterConfig {
    /// 某内置规则是否启用（未被覆盖或覆盖为 enabled）。
    pub fn builtin_enabled(&self, id: &str) -> bool {
        self.builtin_overrides
            .get(id)
            .map(|o| o.enabled)
            .unwrap_or(true)
    }

    /// 设置某内置规则的启停。
    pub fn set_builtin_enabled(&mut self, id: &str, enabled: bool) {
        self.builtin_overrides.insert(
            id.to_string(),
            PrivacyBuiltinOverride { enabled },
        );
    }

    /// 脱敏文本，返回（脱敏后文本，替换次数）。
    pub fn redact_text(&self, text: &str) -> (String, usize) {
        if text.is_empty() {
            return (String::new(), 0);
        }
        let mut spans: Vec<Span> = Vec::new();
        let mut order = 0usize;
        // 1. 自定义规则（最高优先级）
        for rule in &self.custom_rules {
            if !rule.enabled || rule.pattern.is_empty() {
                continue;
            }
            let placeholder = if rule.placeholder.trim().is_empty() {
                "[REDACTED]".to_string()
            } else {
                rule.placeholder.clone()
            };
            if rule.is_regex {
                if let Ok(re) = Regex::new(&rule.pattern) {
                    for m in re.find_iter(text) {
                        if m.end() > m.start() {
                            spans.push(Span {
                                start: m.start(),
                                end: m.end(),
                                order,
                                repl: placeholder.clone(),
                            });
                        }
                    }
                }
            } else {
                for (start, _) in text.match_indices(rule.pattern.as_str()) {
                    spans.push(Span {
                        start,
                        end: start + rule.pattern.len(),
                        order,
                        repl: placeholder.clone(),
                    });
                }
            }
            order += 1;
        }
        // 2. 密钥 / 凭证
        if self.builtin_enabled("secret") {
        for re in SECRET_PATTERNS.iter() {
            for m in re.find_iter(text) {
                spans.push(Span {
                    start: m.start(),
                    end: m.end(),
                    order,
                    repl: "[SECRET]".to_string(),
                });
            }
            order += 1;
        }
        }
        // 3. 结构化 PII
        if self.builtin_enabled("email") {
            for m in EMAIL_RE.find_iter(text) {
                spans.push(Span {
                    start: m.start(),
                    end: m.end(),
                    order,
                    repl: "[EMAIL]".to_string(),
                });
            }
        }
        order += 1;
        if self.builtin_enabled("phone") {
            for m in PHONE_RE.find_iter(text) {
                if has_digit_boundary(text, m.start(), m.end()) {
                    spans.push(Span {
                        start: m.start(),
                        end: m.end(),
                        order,
                        repl: "[PHONE]".to_string(),
                    });
                }
            }
        }
        order += 1;
        if self.builtin_enabled("id_card") {
            for m in ID_CARD_RE.find_iter(text) {
                if has_digit_boundary(text, m.start(), m.end()) {
                    spans.push(Span {
                        start: m.start(),
                        end: m.end(),
                        order,
                        repl: "[ID]".to_string(),
                    });
                }
            }
        }
        order += 1;
        if self.builtin_enabled("ip") {
            for m in IPV4_RE.find_iter(text) {
                let s = m.as_str();
                if !s.starts_with("127.") && s != "0.0.0.0" && s != "255.255.255.255" {
                    spans.push(Span {
                        start: m.start(),
                        end: m.end(),
                        order,
                        repl: "[IP]".to_string(),
                    });
                }
            }
        }
        order += 1;
        if self.builtin_enabled("bank_card") {
            for m in BANK_CARD_RE.find_iter(text) {
                if luhn_valid(m.as_str()) {
                    spans.push(Span {
                        start: m.start(),
                        end: m.end(),
                        order,
                        repl: "[BANK_CARD]".to_string(),
                    });
                }
            }
        }
        let _ = order;

        if spans.is_empty() {
            return (text.to_string(), 0);
        }
        spans.sort_by_key(|s| (s.start, s.order));
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0usize;
        let mut count = 0usize;
        for span in spans {
            if span.start < cursor {
                continue; // 与已选区间重叠：优先级低者丢弃
            }
            out.push_str(&text[cursor..span.start]);
            out.push_str(&span.repl);
            cursor = span.end;
            count += 1;
        }
        out.push_str(&text[cursor..]);
        (out, count)
    }

    /// 判断是否有可用自定义规则（UI 摘要用）。
    pub fn has_custom_rules(&self) -> bool {
        self.custom_rules
            .iter()
            .any(|r| r.enabled && !r.pattern.trim().is_empty())
    }
}

struct Span {
    start: usize,
    end: usize,
    order: usize,
    repl: String,
}

/// 命中前后不是数字（避免把长数字串中的片段当手机号/身份证）。
fn has_digit_boundary(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(|c| c.is_ascii_digit()) && !after.is_some_and(|c| c.is_ascii_digit())
}

fn luhn_valid(digits: &str) -> bool {
    let nums: Vec<u32> = digits.chars().filter_map(|c| c.to_digit(10)).collect();
    if nums.len() < 13 {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for d in nums.iter().rev() {
        let mut v = *d;
        if double {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        double = !double;
    }
    sum % 10 == 0
}

static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").expect("email regex")
});
static PHONE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"1[3-9][0-9]{9}").expect("phone regex"));
static ID_CARD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[1-9][0-9]{16}[0-9Xx]").expect("id regex"));
static IPV4_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\.){3}(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)")
        .expect("ipv4 regex")
});
static BANK_CARD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[0-9]{13,19}").expect("bank card regex"));

static SECRET_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // 通用 API Key（OpenAI / Anthropic / Stripe 等 sk- 前缀）
        r"sk-[A-Za-z0-9_\-]{20,}",
        // GitHub
        r"ghp_[A-Za-z0-9]{20,}",
        r"gho_[A-Za-z0-9]{20,}",
        r"ghu_[A-Za-z0-9]{20,}",
        r"ghs_[A-Za-z0-9]{20,}",
        r"ghr_[A-Za-z0-9]{20,}",
        r"github_pat_[A-Za-z0-9_]{20,}",
        // AWS
        r"(?:A3T[A-Z0-9]|AKIA|AGPA|AIDA|AROA|AIPA|ANPA|ANVA|ASIA)[A-Z0-9]{16}",
        r"(?i)aws_secret_access_key\s*[=:]\s*[A-Za-z0-9/+=]{40}",
        r"(?i)aws_session_token\s*[=:]\s*[A-Za-z0-9/+=]{100,}",
        // GitLab / Slack / Stripe / Twilio / SendGrid / Mailgun
        r"glpat-[A-Za-z0-9_\-]{20,}",
        r"xox[baprs]-[A-Za-z0-9\-]{10,}",
        r"https://hooks\.slack\.com/services/T[A-Z0-9]+/B[A-Z0-9]+/[A-Za-z0-9]+",
        r"sk_live_[A-Za-z0-9]{24,}",
        r"rk_live_[A-Za-z0-9]{24,}",
        r"\bSK[0-9a-fA-F]{32}\b",
        r"SG\.[A-Za-z0-9_\-]{22}\.[A-Za-z0-9_\-]{43}",
        r"key-[0-9a-zA-Z]{32}",
        // Google / Firebase / Azure / npm / PyPI
        r"AIza[0-9A-Za-z_\-]{30,}",
        r"(?i)AccountKey=[A-Za-z0-9+/=]{40,}",
        r"npm_[A-Za-z0-9]{36}",
        r"pypi-AgEIcHlwaS5vcmc[A-Za-z0-9_\-]{50,}",
        // JWT
        r"eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
        // Bearer / Basic 认证头
        r"(?i)bearer\s+[A-Za-z0-9._\-]{16,}",
        r"(?i)authorization:\s*basic\s+[A-Za-z0-9+/=]{16,}",
        // 私钥块（PEM）
        r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
        // 带口令的数据库连接串
        r"(?i)(?:postgres|postgresql|mysql|mongodb(?:\+srv)?|redis|amqp)://[^:\s/]+:[^@\s]+@[^\s]+",
    ]
    .iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

/// 校验自定义规则（非空 + 正则合法）。
pub fn validate_custom_rule(rule: &PrivacyCustomRule) -> Result<(), String> {
    if rule.pattern.trim().is_empty() {
        return Err("匹配内容不能为空".into());
    }
    if rule.is_regex {
        Regex::new(&rule.pattern).map_err(|e| format!("正则非法：{e}"))?;
    }
    Ok(())
}

/// 对 JSON 请求体脱敏（Anthropic Messages / OpenAI Chat / OpenAI Responses / Gemini）。
/// 返回替换次数。只改写用户输入、系统提示与（可选）工具结果；不改工具调用参数。
pub fn redact_request_body(body: &mut Value, cfg: &PrivacyFilterConfig) -> usize {
    if !cfg.enabled {
        return 0;
    }
    let mut count = 0usize;
    // Anthropic / OpenAI Chat: messages[]
    if let Some(msgs) = body.get_mut("messages").and_then(Value::as_array_mut) {
        for msg in msgs.iter_mut() {
            let role = msg
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let is_tool_result_msg = role == "tool" || role == "function" || role == "tool_result";
            if let Some(content) = msg.get_mut("content") {
                count += redact_content(content, cfg, is_tool_result_msg);
            }
        }
    }
    // 系统提示（Anthropic 顶层 system：字符串或块数组）
    if let Some(sys) = body.get_mut("system") {
        count += redact_content(sys, cfg, false);
    }
    // OpenAI Responses: input[]
    if let Some(items) = body.get_mut("input").and_then(Value::as_array_mut) {
        for item in items.iter_mut() {
            if let Some(content) = item.get_mut("content") {
                count += redact_content(content, cfg, false);
            }
        }
    }
    // Gemini: contents[].parts[].text
    if let Some(contents) = body.get_mut("contents").and_then(Value::as_array_mut) {
        for c in contents.iter_mut() {
            if let Some(parts) = c.get_mut("parts").and_then(Value::as_array_mut) {
                for p in parts.iter_mut() {
                    if let Some(text) = p.get("text").and_then(Value::as_str) {
                        let (redacted, n) = cfg.redact_text(text);
                        if n > 0 {
                            if let Some(slot) = p.get_mut("text") {
                                *slot = Value::String(redacted);
                            }
                            count += n;
                        }
                    }
                }
            }
        }
    }
    count
}

fn redact_content(content: &mut Value, cfg: &PrivacyFilterConfig, is_tool_result: bool) -> usize {
    let mut count = 0usize;
    match content {
        Value::String(text) => {
            if is_tool_result && !cfg.filter_tool_results {
                return 0;
            }
            let (redacted, n) = cfg.redact_text(text);
            if n > 0 {
                *text = redacted;
            }
            count += n;
        }
        Value::Array(blocks) => {
            for block in blocks.iter_mut() {
                match block {
                    Value::String(text) => {
                        if !is_tool_result || cfg.filter_tool_results {
                            let (redacted, n) = cfg.redact_text(text);
                            if n > 0 {
                                *text = redacted;
                            }
                            count += n;
                        }
                    }
                    Value::Object(map) => {
                        let btype = map
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        match btype.as_str() {
                            "text" | "input_text" | "output_text" => {
                                if let Some(text) = map.get("text").and_then(Value::as_str) {
                                    let (redacted, n) = cfg.redact_text(text);
                                    if n > 0 {
                                        map.insert("text".into(), Value::String(redacted));
                                        count += n;
                                    }
                                }
                            }
                            "tool_result" => {
                                if cfg.filter_tool_results {
                                    if let Some(inner) = map.get_mut("content") {
                                        count += redact_content(inner, cfg, false);
                                    }
                                }
                            }
                            // tool_use / image / thinking 等：不动（避免破坏协议语义）
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_email_phone_and_ip() {
        let cfg = PrivacyFilterConfig::default();
        let (out, n) = cfg.redact_text("联系 alice@example.com 或 13812345678，服务器 10.0.0.5，回环 127.0.0.1 不动");
        assert!(n >= 3, "n={n}");
        assert!(out.contains("[EMAIL]"));
        assert!(out.contains("[PHONE]"));
        assert!(out.contains("[IP]"));
        assert!(out.contains("127.0.0.1"));
        assert!(!out.contains("alice@example.com"));
        assert!(!out.contains("13812345678"));
    }

    #[test]
    fn redacts_secrets() {
        let cfg = PrivacyFilterConfig::default();
        let key = format!("sk-{}", "a".repeat(32));
        let (out, n) = cfg.redact_text(&format!("my key is {key} ok"));
        assert_eq!(n, 1);
        assert!(out.contains("[SECRET]"));
        assert!(!out.contains(&key));
    }

    #[test]
    fn redacts_extra_secret_families() {
        let cfg = PrivacyFilterConfig::default();
        // 拼接构造，避免源码中出现完整密钥字面量（GitHub push protection）。
        let stripe = format!("sk_{}_{}", "live", "abcdefghijklmnopqrstuvwx");
        let samples = [
            ("AKIAIOSFODNN7EXAMPLE", "[SECRET]"),
            ("aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "[SECRET]"),
            ("glpat-abcdefghij1234567890", "[SECRET]"),
            (stripe.as_str(), "[SECRET]"),
            ("SG.abcdefghijklmnopqrstuv.abcdefghijklmnopqrstuvwxyz0123456789abcdefg", "[SECRET]"),
            ("npm_abcdefghijklmnopqrstuvwxyz0123456789", "[SECRET]"),
            ("postgres://user:hunter2@db.example.com:5432/app", "[SECRET]"),
            ("-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END RSA PRIVATE KEY-----", "[SECRET]"),
            ("Authorization: Basic dXNlcjpwYXNzd29yZA==", "[SECRET]"),
            ("AIzaSyA1234567890abcdefghijklmnopqrstu", "[SECRET]"),
        ];
        for (sample, expected) in samples {
            let (out, n) = cfg.redact_text(sample);
            assert!(n >= 1, "未命中：{sample} → {out}");
            assert!(out.contains(expected), "未替换：{sample} → {out}");
        }
    }

    #[test]
    fn custom_literal_and_regex_rules() {
        let cfg = PrivacyFilterConfig {
            enabled: true,
            filter_tool_results: false,
            builtin_overrides: Default::default(),
            custom_rules: vec![
                PrivacyCustomRule {
                    pattern: "Project-X".into(),
                    is_regex: false,
                    placeholder: "[PROJECT]".into(),
                    enabled: true,
                },
                PrivacyCustomRule {
                    pattern: r"EMP-\d{4}".into(),
                    is_regex: true,
                    placeholder: "[EMP]".into(),
                    enabled: true,
                },
                PrivacyCustomRule {
                    pattern: "disabled-keyword".into(),
                    is_regex: false,
                    placeholder: "[X]".into(),
                    enabled: false,
                },
            ],
        };
        let (out, n) = cfg.redact_text("Project-X owner EMP-1234 disabled-keyword");
        assert_eq!(n, 2);
        assert!(out.contains("[PROJECT]"));
        assert!(out.contains("[EMP]"));
        assert!(out.contains("disabled-keyword"));
    }

    #[test]
    fn redact_request_body_skips_tool_use_and_tool_results_by_default() {
        let cfg = PrivacyFilterConfig {
            enabled: true,
            filter_tool_results: false,
            custom_rules: vec![],
            builtin_overrides: Default::default(),
        };
        let mut body = serde_json::json!({
            "system": "owner alice@example.com",
            "messages": [
                {"role": "user", "content": "mail bob@example.com"},
                {"role": "assistant", "content": [
                    {"type": "text", "text": "contact carol@example.com"},
                    {"type": "tool_use", "id": "t1", "name": "edit", "input": {"text": "dave@example.com"}}
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "t1", "content": "eve@example.com"}
                ]}
            ]
        });
        let n = redact_request_body(&mut body, &cfg);
        assert_eq!(n, 3, "system + user + assistant text");
        let s = body.to_string();
        assert!(s.contains("[EMAIL]"));
        assert!(s.contains("dave@example.com"), "tool_use input untouched");
        assert!(s.contains("eve@example.com"), "tool_result untouched by default");

        // 打开工具结果过滤后，tool_result 也被脱敏
        let cfg2 = PrivacyFilterConfig {
            filter_tool_results: true,
            ..cfg.clone()
        };
        let mut body2 = body.clone();
        let _ = redact_request_body(&mut body2, &cfg2);
        assert!(body2.to_string().contains("[EMAIL]"));
        // 原 body 的 tool_result 仍未被改（clone 隔离）
        assert!(body.to_string().contains("eve@example.com"));
    }

    #[test]
    fn disabled_config_is_noop() {
        let cfg = PrivacyFilterConfig::default();
        let mut body = serde_json::json!({"messages": [{"role": "user", "content": "a@b.com"}]});
        assert_eq!(redact_request_body(&mut body, &cfg), 0);
        assert!(body.to_string().contains("a@b.com"));
    }

    #[test]
    fn builtin_overrides_disable_categories() {
        let mut cfg = PrivacyFilterConfig::default();
        cfg.set_builtin_enabled("email", false);
        let (out, n) = cfg.redact_text("a@b.com 13812345678");
        assert_eq!(n, 1, "only phone redacted: {out}");
        assert!(out.contains("a@b.com"));
        assert!(out.contains("[PHONE]"));
        // 关闭全部内置规则 → 无命中
        for (id, _) in BUILTIN_RULES {
            cfg.set_builtin_enabled(id, false);
        }
        let (out, n) = cfg.redact_text("a@b.com 13812345678 4111111111111111 sk-aaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(n, 0, "{out}");
        assert!(cfg.builtin_enabled("email") == false);
    }

    #[test]
    fn luhn_validation() {
        assert!(luhn_valid("4111111111111111"));
        assert!(!luhn_valid("4111111111111112"));
        assert!(!luhn_valid("12345"));
    }
}
