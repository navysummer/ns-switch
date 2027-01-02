//! 会话日志扫描：从工具本地会话文件统计按模型请求/token。
//!
//! Claude Code 会话在 `~/.claude/projects/<proj>/<session>.jsonl`，每行一个 JSON 事件；
//! assistant 消息含 `model` 与 `usage{input_tokens, output_tokens, cache_read_input_tokens}`。

use std::collections::BTreeMap;
use std::path::Path;

/// 按模型的会话统计。
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ModelStats {
    pub model: String,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    /// 估算花费（USD；价格未知时 `None`）。
    pub cost_usd: Option<f64>,
}

/// 扫描 Claude Code 会话目录，统计按模型。
/// `limit` = 最多扫描的会话文件（按 mtime 最新；0 = 全部）。
pub fn scan_claude_sessions(home: &Path, limit: usize) -> Vec<ModelStats> {
    let projects = home.join(".claude").join("projects");
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return Vec::new();
    };
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(sub) = std::fs::read_dir(&dir) else {
            continue;
        };
        for f in sub.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                files.push(p);
            }
        }
    }
    // 按 mtime 最新优先，取前 limit 个。
    files.sort_by_key(|p| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .map(|t| t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
            .unwrap_or(0)
    });
    files.reverse();
    if limit > 0 && files.len() > limit {
        files.truncate(limit);
    }
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    for file in files {
        scan_claude_file(&file, &mut stats);
    }
    stats
        .into_values()
        .map(|mut s| {
            s.cost_usd = crate::pricing::cost(
                &s.model,
                s.input_tokens,
                s.output_tokens,
                s.cache_read_tokens,
            );
            s
        })
        .collect()
}
/// 单日请求统计（用于趋势图/热力图）。
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct DailyCount {
    /// 日期 YYYY-MM-DD。
    pub date: String,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// 单条请求明细。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RequestDetail {
    pub ts_ms: u64,
    /// 来源工具（claude / codex / gemini）。
    pub tool: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// 扫描 Claude Code 会话，返回按日统计（`days` = 最近 N 天；0 = 全部）。
pub fn scan_claude_daily(home: &Path, days: usize) -> Vec<DailyCount> {
    let mut details = Vec::new();
    collect_claude_details(home, &mut details);
    let mut by_date: BTreeMap<String, DailyCount> = BTreeMap::new();
    for d in &details {
        let date = date_str(d.ts_ms);
        let e = by_date.entry(date.clone()).or_insert_with(|| DailyCount {
            date,
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += d.input_tokens;
        e.output_tokens += d.output_tokens;
    }
    let mut out: Vec<DailyCount> = by_date.into_values().collect();
    if days > 0 && out.len() > days {
        out = out.split_off(out.len() - days);
    }
    out
}

/// 扫描 Claude Code 会话，返回请求明细（新→旧）。
pub fn scan_claude_details(home: &Path) -> Vec<RequestDetail> {
    let mut details = Vec::new();
    collect_claude_details(home, &mut details);
    details.sort_by_key(|d| std::cmp::Reverse(d.ts_ms));
    details
}

fn collect_claude_details(home: &Path, out: &mut Vec<RequestDetail>) {
    let projects = home.join(".claude").join("projects");
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(sub) = std::fs::read_dir(&dir) else {
            continue;
        };
        for f in sub.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                collect_claude_file(&p, out);
            }
        }
    }
}

fn collect_claude_file(path: &Path, out: &mut Vec<RequestDetail>) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(msg) = v.get("message").and_then(|m| m.as_object()) else {
            continue;
        };
        if msg.get("role").and_then(|r| r.as_str()) != Some("assistant") {
            continue;
        }
        let Some(model) = msg.get("model").and_then(|m| m.as_str()) else {
            continue;
        };
        let ts_ms = v
            .get("timestamp")
            .and_then(|t| t.as_str())
            .and_then(parse_iso_ms)
            .unwrap_or(0);
        let num = |k: &str| -> u64 {
            msg.get("usage")
                .and_then(|u| u.get(k))
                .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
                .unwrap_or(0)
        };
        out.push(RequestDetail {
            ts_ms,
            tool: "claude".into(),
            model: model.to_string(),
            input_tokens: num("input_tokens"),
            output_tokens: num("output_tokens"),
        });
    }
}

/// 解析 ISO 8601 时间戳为 Unix 毫秒。
fn parse_iso_ms(s: &str) -> Option<u64> {
    // 期望 "2026-11-08T10:30:00.123Z"。
    let t = s.strip_suffix('Z').unwrap_or(s);
    let mut it = t.split(['T', '-', ':', '.']);
    let y: i64 = it.next()?.parse().ok()?;
    let mo: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    let h: i64 = it.next().unwrap_or("0").parse().ok()?;
    let mi: i64 = it.next().unwrap_or("0").parse().ok()?;
    let se: i64 = it.next().unwrap_or("0").parse().ok()?;
    let ms: i64 = it.next().unwrap_or("0").parse().ok()?;
    let days = days_from_civil(y, mo, d);
    let secs = days * 86400 + h * 3600 + mi * 60 + se;
    Some((secs as u64) * 1000 + ms as u64)
}

/// 日期（Unix 毫秒）→ "YYYY-MM-DD"。
/// 时间戳 → `YYYY-MM-DD HH:MM:SS`（UTC，导出 CSV 用）。
pub fn datetime_str(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) as i64;
    let days = secs.div_euclid(86400);
    let tod = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let (h, mi, se) = (tod / 3600, (tod % 3600) / 60, tod % 60);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{se:02}")
}

fn csv_field(v: &str) -> String {
    if v.contains(',') || v.contains('"') || v.contains('\n') {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// 请求明细 → CSV 文本（表头：时间,工具,模型,输入token,输出token）。
/// 对齐 cc-switch 用量导出（CSV 形态，按当前筛选结果导出）。
pub fn details_to_csv(details: &[RequestDetail]) -> String {
    let mut out = String::from("时间,工具,模型,输入token,输出token\n");
    for d in details {
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            datetime_str(d.ts_ms),
            csv_field(&d.tool),
            csv_field(&d.model),
            d.input_tokens,
            d.output_tokens
        ));
    }
    out
}

pub fn date_str(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) as i64;
    let days = secs.div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}


fn scan_claude_file(path: &Path, stats: &mut BTreeMap<String, ModelStats>) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(msg) = v.get("message").and_then(|m| m.as_object()) else {
            continue;
        };
        if msg.get("role").and_then(|r| r.as_str()) != Some("assistant") {
            continue;
        }
        let Some(model) = msg.get("model").and_then(|m| m.as_str()) else {
            continue;
        };
        let Some(usage) = msg.get("usage").and_then(|u| u.as_object()) else {
            continue;
        };
        let num = |k: &str| -> u64 {
            usage
                .get(k)
                .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
                .unwrap_or(0)
        };
        let s = stats.entry(model.to_string()).or_insert_with(|| ModelStats {
            model: model.to_string(),
            ..Default::default()
        });
        s.requests += 1;
        s.input_tokens += num("input_tokens");
        s.output_tokens += num("output_tokens");
        s.cache_read_tokens += num("cache_read_input_tokens");
    }
}

/// 扫描 Codex 会话目录（`~/.codex/sessions/**/rollout-*.jsonl`），统计按模型。
/// `limit` = 最多扫描的会话文件（按 mtime 最新；0 = 全部）。
pub fn scan_codex_sessions(home: &Path, limit: usize) -> Vec<ModelStats> {
    let mut details = Vec::new();
    collect_codex_details(home, &mut details);
    if limit > 0 && details.len() > limit {
        // 保留最新 `limit` 条（明细已按时间排序由调用方处理；此处按 ts 截断）。
        details.sort_by_key(|d| std::cmp::Reverse(d.ts_ms));
        details.truncate(limit);
    }
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    for d in details {
        let e = stats.entry(d.model.clone()).or_insert(ModelStats {
            model: d.model.clone(),
            requests: 0,
            input_tokens: 0,
            output_tokens: 0,
            cache_read_tokens: 0,
            cost_usd: None,
        });
        e.requests += 1;
        e.input_tokens += d.input_tokens;
        e.output_tokens += d.output_tokens;
    }
    stats
        .into_values()
        .map(|mut s| {
            s.cost_usd = crate::pricing::cost(
                &s.model,
                s.input_tokens,
                s.output_tokens,
                s.cache_read_tokens,
            );
            s
        })
        .collect()
}

/// 扫描 Codex 会话，返回按日统计（`days` = 最近 N 天；0 = 全部）。
pub fn scan_codex_daily(home: &Path, days: usize) -> Vec<DailyCount> {
    let mut details = Vec::new();
    collect_codex_details(home, &mut details);
    let mut by_date: BTreeMap<String, DailyCount> = BTreeMap::new();
    for d in &details {
        let date = date_str(d.ts_ms);
        let e = by_date.entry(date.clone()).or_insert_with(|| DailyCount {
            date,
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += d.input_tokens;
        e.output_tokens += d.output_tokens;
    }
    let mut out: Vec<DailyCount> = by_date.into_values().collect();
    if days > 0 && out.len() > days {
        out = out.split_off(out.len() - days);
    }
    out
}

/// 扫描 Codex 会话，返回请求明细（新→旧）。
pub fn scan_codex_details(home: &Path) -> Vec<RequestDetail> {
    let mut details = Vec::new();
    collect_codex_details(home, &mut details);
    details.sort_by_key(|d| std::cmp::Reverse(d.ts_ms));
    details
}

/// 递归收集 Codex rollout 的请求明细（assistant message 含 usage）。
fn collect_codex_details(home: &Path, out: &mut Vec<RequestDetail>) {
    let sessions = home.join(".codex").join("sessions");
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    collect_jsonl_files(&sessions, &mut files);
    for file in files {
        collect_codex_file(&file, out);
    }
}

fn collect_codex_file(path: &Path, out: &mut Vec<RequestDetail>) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    // 先提取会话级 model（world_state.collaboration_mode.model；Codex 每请求无 model 字段）。
    let mut session_model: Option<String> = None;
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) == Some("world_state") {
            if let Some(m) = v
                .get("payload")
                .and_then(|p| p.get("state"))
                .and_then(|s| s.get("collaboration_mode"))
                .and_then(|c| c.get("model"))
                .and_then(|m| m.as_str())
            {
                session_model = Some(m.to_string());
            }
        }
    }
    let Some(model) = session_model else {
        return;
    };
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) != Some("token_usage_record") {
            continue;
        }
        let Some(usage) = v
            .get("payload")
            .and_then(|p| p.get("usage"))
            .and_then(|u| u.as_object())
        else {
            continue;
        };
        let ts_ms = v
            .get("timestamp")
            .and_then(|t| t.as_str())
            .and_then(parse_iso_ms)
            .unwrap_or(0);
        let num = |k: &str| -> u64 {
            usage
                .get(k)
                .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
                .unwrap_or(0)
        };
        let input = num("input_tokens");
        let output = num("output_tokens");
        if input == 0 && output == 0 {
            continue;
        }
        out.push(RequestDetail {
            ts_ms,
            tool: "codex".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
    }
}

/// 递归收集目录下所有 `.jsonl` 文件。
fn collect_jsonl_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_jsonl_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(p);
        }
    }
}


/// 扫描 Gemini CLI 会话日志（`~/.gemini/tmp/<project>/chats/session-*.jsonl`），
/// 统计 `type == "gemini"` 记录的 tokens + model。
/// `limit` = 最多扫描的会话文件（按 mtime 最新；0 = 全部）。
// ==================== OpenClaw 会话用量 ====================
//
// `openclaw sessions --json --limit N` 返回每个会话的累计 token：
// `{sessions:[{sessionId, updatedAt, model, inputTokens, outputTokens}]}`。
// CLI 只有会话级累计值（无逐请求明细），因此每会话计 1 次请求。

/// 纯函数：解析 `openclaw sessions --json` 输出为（模型统计、请求明细、每日统计）。
pub fn parse_openclaw_usage(json: &str) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let Some(arr) = v.get("sessions").and_then(|s| s.as_array()) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for s in arr {
        if s.get("archived").and_then(|a| a.as_bool()).unwrap_or(false) {
            continue;
        }
        let input = s.get("inputTokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let output = s.get("outputTokens").and_then(|x| x.as_u64()).unwrap_or(0);
        if input == 0 && output == 0 {
            continue;
        }
        let model = s
            .get("model")
            .and_then(|x| x.as_str())
            .filter(|m| !m.is_empty())
            .unwrap_or("openclaw-unknown")
            .to_string();
        let ts_ms = s
            .get("updatedAt")
            .and_then(|x| x.as_i64())
            .map(|ms| ms.max(0) as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        details.push(RequestDetail {
            ts_ms,
            tool: "openclaw".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let d = daily.entry(date_str(ts_ms)).or_insert_with(|| DailyCount {
                date: date_str(ts_ms),
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 调 `openclaw sessions --json` 取原始输出（CLI 不可用返回 None）。
fn openclaw_sessions_json(limit: usize) -> Option<String> {
    let limit_arg = if limit == 0 {
        "all".to_string()
    } else {
        limit.to_string()
    };
    let out = std::process::Command::new("openclaw")
        .args(["sessions", "--json", "--limit", &limit_arg])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 扫描 OpenClaw 会话用量（按模型统计）。
pub fn scan_openclaw_sessions(_home: &Path, limit: usize) -> Vec<ModelStats> {
    openclaw_sessions_json(limit)
        .map(|j| parse_openclaw_usage(&j).0)
        .unwrap_or_default()
}

/// 扫描 OpenClaw 请求明细（每会话一条）。
pub fn scan_openclaw_details(_home: &Path) -> Vec<RequestDetail> {
    openclaw_sessions_json(0)
        .map(|j| parse_openclaw_usage(&j).1)
        .unwrap_or_default()
}

/// 扫描 OpenClaw 每日统计（`days` = 最近 N 天；0 = 全部）。
pub fn scan_openclaw_daily(_home: &Path, days: usize) -> Vec<DailyCount> {
    let Some(j) = openclaw_sessions_json(0) else {
        return Vec::new();
    };
    let mut daily = parse_openclaw_usage(&j).2;
    if days > 0 {
        let cutoff = date_str(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
                .saturating_sub(days as u64 * 86_400_000),
        );
        daily.retain(|d| d.date >= cutoff);
    }
    daily
}

pub fn scan_gemini_sessions(home: &Path, limit: usize) -> Vec<ModelStats> {
    let chats = home.join(".gemini").join("tmp");
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    collect_jsonl_files(&chats, &mut files);
    // 只取 `chats/session-*.jsonl` 会话转录。
    files.retain(|p| {
        p.parent()
            .and_then(|d| d.file_name())
            .map(|n| n == "chats")
            .unwrap_or(false)
            && p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("session-"))
                .unwrap_or(false)
    });
    files.sort_by_key(|p| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .map(|t| t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
            .unwrap_or(0)
    });
    files.reverse();
    if limit > 0 && files.len() > limit {
        files.truncate(limit);
    }
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    for file in files {
        scan_gemini_file(&file, &mut stats);
    }
    stats
        .into_values()
        .map(|mut s| {
            s.cost_usd = crate::pricing::cost(
                &s.model,
                s.input_tokens,
                s.output_tokens,
                s.cache_read_tokens,
            );
            s
        })
        .collect()
}

/// 扫描 Gemini CLI 会话日志，返回按日统计（`days` = 最近 N 天；0 = 全部）。
///
/// Gemini 记录无独立时间戳，用会话文件 mtime 归日（近似，趋势图/热力图用）。
pub fn scan_gemini_daily(home: &Path, days: usize) -> Vec<DailyCount> {
    let mut details = Vec::new();
    collect_gemini_details(home, &mut details);
    let mut by_date: BTreeMap<String, DailyCount> = BTreeMap::new();
    for d in &details {
        let date = date_str(d.ts_ms);
        let e = by_date.entry(date.clone()).or_insert_with(|| DailyCount {
            date,
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += d.input_tokens;
        e.output_tokens += d.output_tokens;
    }
    let mut out: Vec<DailyCount> = by_date.into_values().collect();
    if days > 0 && out.len() > days {
        out = out.split_off(out.len() - days);
    }
    out
}

/// 扫描 Gemini CLI 会话日志，返回请求明细（新→旧；0 = 全部）。
pub fn scan_gemini_details(home: &Path) -> Vec<RequestDetail> {
    let mut details = Vec::new();
    collect_gemini_details(home, &mut details);
    details.sort_by_key(|d| std::cmp::Reverse(d.ts_ms));
    details
}

/// 收集 Gemini 会话请求明细（每条 `type=="gemini"` 记录 = 一次请求）。
fn collect_gemini_details(home: &Path, out: &mut Vec<RequestDetail>) {
    let chats = home.join(".gemini").join("tmp");
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    collect_jsonl_files(&chats, &mut files);
    files.retain(|p| {
        p.parent()
            .and_then(|d| d.file_name())
            .map(|n| n == "chats")
            .unwrap_or(false)
            && p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("session-"))
                .unwrap_or(false)
    });
    for file in files {
        let mtime_ms = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .map(|t| {
                t.duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let Ok(content) = std::fs::read_to_string(&file) else {
            continue;
        };
        for line in content.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if v.get("type").and_then(|t| t.as_str()) != Some("gemini") {
                continue;
            }
            let Some(tokens) = v.get("tokens").and_then(|t| t.as_object()) else {
                continue;
            };
            let num = |k: &str| -> u64 {
                tokens
                    .get(k)
                    .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
                    .unwrap_or(0)
            };
            if num("input") == 0 && num("output") == 0 {
                continue;
            }
            let model = v
                .get("model")
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "unknown".to_string());
            out.push(RequestDetail {
                ts_ms: mtime_ms,
                tool: "gemini".into(),
                model,
                input_tokens: num("input"),
                output_tokens: num("output"),
            });
        }
    }
}

/// 解析单个 Gemini 会话 jsonl：`type == "gemini"` 记录含 `tokens` 与 `model`。
fn scan_gemini_file(path: &Path, stats: &mut BTreeMap<String, ModelStats>) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) != Some("gemini") {
            continue;
        }
        let model = v
            .get("model")
            .and_then(|m| m.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let Some(tokens) = v.get("tokens").and_then(|t| t.as_object()) else {
            continue;
        };
        let num = |k: &str| -> u64 {
            tokens
                .get(k)
                .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
                .unwrap_or(0)
        };
        let s = stats.entry(model.clone()).or_insert_with(|| ModelStats {
            model,
            ..Default::default()
        });
        s.requests += 1;
        s.input_tokens += num("input");
        s.output_tokens += num("output");
        s.cache_read_tokens += num("cached");
    }
}


// ==================== Pi / Omp 会话用量（jsonl） ====================
//
// Pi（`~/.pi/agent/sessions/<enc-cwd>/*.jsonl`）与 Oh My Pi（`~/.omp/agent/sessions/**`）
// 每条 `type=="message"` 记录里，assistant 消息含 `model` 与
// `usage{input,output,cacheRead,cacheWrite,reasoning,totalTokens}`。

/// 解析 Pi 风格 jsonl 文本，按 `tool` 标签累计（stats/details/daily）。
fn parse_pi_flavor(text: &str, tool: &str) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|x| x.as_str()) != Some("message") {
            continue;
        }
        let Some(m) = v.get("message") else { continue };
        if m.get("role").and_then(|x| x.as_str()) != Some("assistant") {
            continue;
        }
        let Some(usage) = m.get("usage") else { continue };
        let input = usage.get("input").and_then(|x| x.as_u64()).unwrap_or(0);
        let output = usage.get("output").and_then(|x| x.as_u64()).unwrap_or(0);
        let cache_read = usage.get("cacheRead").and_then(|x| x.as_u64()).unwrap_or(0);
        if input == 0 && output == 0 && cache_read == 0 {
            continue;
        }
        let model = m
            .get("model")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let ts_ms = m.get("timestamp").and_then(|x| x.as_u64()).unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache_read;
        details.push(RequestDetail {
            ts_ms,
            tool: tool.to_string(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 Pi 风格会话目录（Pi / Omp / Step Code 共用 JSONL 格式）。
fn scan_pi_flavor_root(
    root: &Path,
    tool: &str,
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut files = Vec::new();
    collect_jsonl_files(root, &mut files);
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        let (s, d, dl) = parse_pi_flavor(&text, tool);
        for st in s {
            let e = stats.entry(st.model.clone()).or_insert_with(|| ModelStats {
                model: st.model.clone(),
                ..Default::default()
            });
            e.requests += st.requests;
            e.input_tokens += st.input_tokens;
            e.output_tokens += st.output_tokens;
            e.cache_read_tokens += st.cache_read_tokens;
            e.cost_usd = crate::pricing::cost(
                &e.model,
                e.input_tokens,
                e.output_tokens,
                e.cache_read_tokens,
            );
        }
        details.extend(d);
        for x in dl {
            let e = daily.entry(x.date.clone()).or_insert_with(|| DailyCount {
                date: x.date.clone(),
                ..Default::default()
            });
            e.requests += x.requests;
            e.input_tokens += x.input_tokens;
            e.output_tokens += x.output_tokens;
        }
    }
    (stats.into_values().collect(), details, daily.into_values().collect())
}

/// 扫描 Pi 会话目录（`~/.pi/agent/sessions`）。
pub fn scan_pi_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    scan_pi_flavor_root(&home.join(".pi").join("agent").join("sessions"), "pi")
}

/// 扫描 Oh My Pi 会话目录（`~/.omp/agent/sessions`）。
pub fn scan_omp_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    scan_pi_flavor_root(&home.join(".omp").join("agent").join("sessions"), "omp")
}

/// 扫描 Step Code 会话目录（`~/.stepcode/agent/sessions`，Pi 会话 JSONL 格式）。
pub fn scan_stepcode_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    scan_pi_flavor_root(
        &home.join(".stepcode").join("agent").join("sessions"),
        "stepcode",
    )
}

// ==================== OpenCode 会话用量（sqlite） ====================
//
// `~/.local/share/opencode/opencode.db` 的 `session_message`（type='assistant'）：
// `data` JSON 含 `model.id`、`time.created`、`tokens{input,output,reasoning,cache{read,write}}`。

/// 纯函数：解析 `session_message.data` JSON 行（每行一个 assistant 消息）为用量。
pub fn parse_opencode_usage(rows: &[String]) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for raw in rows {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else { continue };
        let model = v
            .pointer("/model/id")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let tokens = v.get("tokens");
        let input = tokens.and_then(|t| t.get("input")).and_then(|x| x.as_u64()).unwrap_or(0);
        let output = tokens.and_then(|t| t.get("output")).and_then(|x| x.as_u64()).unwrap_or(0);
        let cache_read = tokens
            .and_then(|t| t.pointer("/cache/read"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        if input == 0 && output == 0 && cache_read == 0 {
            continue;
        }
        let ts_ms = v
            .pointer("/time/created")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache_read;
        details.push(RequestDetail {
            ts_ms,
            tool: "opencode".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 OpenCode 会话用量（sqlite `session_message`）。
pub fn scan_opencode_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let db = home.join(".local/share/opencode/opencode.db");
    if !db.is_file() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let sql = "select data from session_message where type = 'assistant' order by time_created";
    let Ok(out) = std::process::Command::new("sqlite3")
        .args(["-json", &db.to_string_lossy(), sql])
        .output()
    else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    if !out.status.success() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let rows: Vec<String> = v
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("data").and_then(|x| x.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();
    parse_opencode_usage(&rows)
}

// ==================== Kimi Code 会话用量（wire.jsonl，尽力解析） ====================
//
// `~/.kimi-code/sessions/<workspace>/<session>/agents/<agent>/wire.jsonl`：
// 记录 `usage.record`（含 `model` 与 `usage`）或 `context.append_loop_event` 的
// `step.end` 事件（含 `usage`）。usage 字段：input/output/cacheRead/cacheWrite。

/// 纯函数：解析 Kimi wire.jsonl 文本。
pub fn parse_kimi_usage(text: &str) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let mut last_model = "unknown".to_string();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
            if !m.is_empty() {
                last_model = m.to_string();
            }
        }
        let (model, usage) = if ty == "usage.record" {
            let m = v
                .get("model")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&last_model)
                .to_string();
            let Some(u) = v.get("usage") else { continue };
            (m, u.clone())
        } else if ty == "context.append_loop_event"
            && v.pointer("/event/type").and_then(|x| x.as_str()) == Some("step.end")
        {
            let Some(u) = v.pointer("/event/usage") else { continue };
            (last_model.clone(), u.clone())
        } else {
            continue;
        };
        let input = usage
            .get("input")
            .or_else(|| usage.get("inputTokens"))
            .or_else(|| usage.get("input_tokens"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let output = usage
            .get("output")
            .or_else(|| usage.get("outputTokens"))
            .or_else(|| usage.get("output_tokens"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_read = usage
            .get("cacheRead")
            .or_else(|| usage.get("cache_read"))
            .or_else(|| usage.get("cache_read_input_tokens"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        if input == 0 && output == 0 && cache_read == 0 {
            continue;
        }
        let ts_ms = v
            .get("time")
            .and_then(|x| x.as_i64())
            .map(|ms| ms.max(0) as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache_read;
        details.push(RequestDetail {
            ts_ms,
            tool: "kimi".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 Kimi Code 会话（`~/.kimi-code/sessions/**/wire.jsonl`）。
pub fn scan_kimi_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let root = home.join(".kimi-code").join("sessions");
    let mut files = Vec::new();
    collect_wire_files(&root, &mut files);
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        let (s, d, dl) = parse_kimi_usage(&text);
        for st in s {
            let e = stats.entry(st.model.clone()).or_insert_with(|| ModelStats {
                model: st.model.clone(),
                ..Default::default()
            });
            e.requests += st.requests;
            e.input_tokens += st.input_tokens;
            e.output_tokens += st.output_tokens;
            e.cache_read_tokens += st.cache_read_tokens;
            e.cost_usd = crate::pricing::cost(
                &e.model,
                e.input_tokens,
                e.output_tokens,
                e.cache_read_tokens,
            );
        }
        details.extend(d);
        for x in dl {
            let e = daily.entry(x.date.clone()).or_insert_with(|| DailyCount {
                date: x.date.clone(),
                ..Default::default()
            });
            e.requests += x.requests;
            e.input_tokens += x.input_tokens;
            e.output_tokens += x.output_tokens;
        }
    }
    (stats.into_values().collect(), details, daily.into_values().collect())
}

fn collect_wire_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_wire_files(&p, out);
        } else if p.file_name().and_then(|n| n.to_str()) == Some("wire.jsonl") {
            out.push(p);
        }
    }
}

// ==================== Mcode 会话用量（sqlite，尽力解析） ====================
//
// `~/.minimax/v2/sqlite/runtime-state.sqlite` 的 `local_runtime_token_usage`：
// 列 `model, ts, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, cost_usd`。

/// 纯函数：解析 `local_runtime_token_usage` 查询结果行。
pub fn parse_mcode_usage(rows: &[serde_json::Value]) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for r in rows {
        let input = r.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let output = r.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let cache_read = r
            .get("cache_read_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        if input == 0 && output == 0 && cache_read == 0 {
            continue;
        }
        let model = r
            .get("model")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let ts_ms = r
            .get("ts")
            .and_then(|x| x.as_i64())
            .map(|v| v.max(0) as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache_read;
        details.push(RequestDetail {
            ts_ms,
            tool: "mcode".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 Mcode 会话用量（sqlite `local_runtime_token_usage`）。
pub fn scan_mcode_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let db = home.join(".minimax/v2/sqlite/runtime-state.sqlite");
    if !db.is_file() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let sql = "select model, ts, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens from local_runtime_token_usage order by ts";
    let Ok(out) = std::process::Command::new("sqlite3")
        .args(["-json", &db.to_string_lossy(), sql])
        .output()
    else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    if !out.status.success() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let rows = v.as_array().cloned().unwrap_or_default();
    parse_mcode_usage(&rows)
}

#[cfg(test)]
mod more_usage_tests {
    use super::*;

    #[test]
    fn scan_stepcode_usage_reads_pi_flavor_sessions() {
        let home = std::env::temp_dir().join(format!(
            "ns-usage-stepcode-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let dir = home.join(".stepcode").join("agent").join("sessions").join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let line = r#"{"type":"message","message":{"role":"assistant","provider":"step","model":"step-3.5-flash","timestamp":1793279825000,"usage":{"input":300,"output":120,"cacheRead":2048,"cacheWrite":64,"totalTokens":2532}}}"#;
        std::fs::write(dir.join("s1.jsonl"), format!("{line}\n")).unwrap();
        let (stats, details, daily) = scan_stepcode_usage(&home);
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].model, "step-3.5-flash");
        assert_eq!(stats[0].input_tokens, 300);
        assert_eq!(stats[0].output_tokens, 120);
        assert_eq!(stats[0].cache_read_tokens, 2048);
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].tool, "stepcode");
        assert_eq!(daily.len(), 1);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn parses_pi_flavor_usage() {
        let jsonl = r#"{"type":"session","id":"s1"}
{"type":"message","message":{"role":"user","content":"hi"}}
{"type":"message","message":{"role":"assistant","model":"gpt-5","timestamp":1798636009691,"usage":{"input":3988,"output":115,"cacheRead":10}}}
{"type":"message","message":{"role":"assistant","model":"gpt-5","timestamp":1798636019691,"usage":{"input":100,"output":20,"cacheRead":0}}}
{"type":"message","message":{"role":"assistant","model":"gpt-5","usage":{"input":0,"output":0,"cacheRead":0}}}
"#;
        let (stats, details, daily) = parse_pi_flavor(jsonl, "pi");
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].requests, 2);
        assert_eq!(stats[0].input_tokens, 4088);
        assert_eq!(stats[0].output_tokens, 135);
        assert_eq!(stats[0].cache_read_tokens, 10);
        assert_eq!(details.len(), 2);
        assert_eq!(details[0].tool, "pi");
        assert_eq!(daily.len(), 1);
        assert_eq!(daily[0].requests, 2);
    }

    #[test]
    fn parses_opencode_usage_rows() {
        let rows = vec![
            r#"{"model":{"id":"deepseek-v4.1-flash-free"},"time":{"created":1798426304711},"tokens":{"input":7946,"output":51,"cache":{"read":2560}}}"#.to_string(),
            r#"{"model":{"id":"deepseek-v4.1-flash-free"},"time":{"created":1798426404711},"tokens":{"input":10,"output":5,"cache":{"read":0}}}"#.to_string(),
            r#"{"model":{"id":"x"},"tokens":{"input":0,"output":0}}"#.to_string(),
        ];
        let (stats, details, daily) = parse_opencode_usage(&rows);
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].requests, 2);
        assert_eq!(stats[0].input_tokens, 7956);
        assert_eq!(stats[0].output_tokens, 56);
        assert_eq!(stats[0].cache_read_tokens, 2560);
        assert_eq!(details[0].tool, "opencode");
        assert_eq!(daily.len(), 1);
    }

    #[test]
    fn parses_kimi_wire_usage() {
        let jsonl = r#"{"type":"usage.record","model":"kimi-k2","time":1798000000000,"usage":{"input":1000,"output":50,"cacheRead":200}}
{"type":"context.append_loop_event","event":{"type":"step.end","usage":{"inputTokens":500,"outputTokens":25}},"time":1798000100000}
{"type":"agent.switched"}
"#;
        let (stats, details, daily) = parse_kimi_usage(jsonl);
        assert_eq!(stats.len(), 1, "{stats:?}");
        assert_eq!(stats[0].requests, 2);
        assert_eq!(stats[0].input_tokens, 1500);
        assert_eq!(stats[0].output_tokens, 75);
        assert_eq!(stats[0].cache_read_tokens, 200);
        assert_eq!(details.len(), 2);
        assert_eq!(daily.len(), 1);
    }

    #[test]
    fn parses_mcode_usage_rows() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"model":"m1","ts":1798000000000,"input_tokens":100,"output_tokens":10,"cache_read_tokens":5,"cache_write_tokens":0},
                {"model":"m1","ts":1798000001000,"input_tokens":0,"output_tokens":0,"cache_read_tokens":0,"cache_write_tokens":0}]"#,
        )
        .unwrap();
        let (stats, details, daily) = parse_mcode_usage(&rows);
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].requests, 1);
        assert_eq!(stats[0].input_tokens, 100);
        assert_eq!(details[0].tool, "mcode");
        assert_eq!(daily.len(), 1);
    }

    #[test]
    fn real_pi_and_opencode_usage_scan() {
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let (stats, details, _) = scan_pi_usage(&home);
        // 本机存在 Pi 会话（有 usage 时应解析出模型；否则为空）。
        if home.join(".pi/agent/sessions").is_dir() {
            assert!(details.is_empty() || !stats.is_empty());
        }
        let (os, od, _) = scan_opencode_usage(&home);
        if home.join(".local/share/opencode/opencode.db").is_file() {
            assert!(od.is_empty() || !os.is_empty());
        }
    }
}


// ==================== Grok Build 会话用量（尽力解析） ====================
//
// 2.0：`~/.grok/agent-host{,-daemon}/sessions/<uuid>/usage.json` 的 `turns[]`；
// 1.x：`~/.grok/{sessions,archived_sessions}/<enc-cwd>/<session-id>/updates.jsonl`
// 中 `sessionUpdate == "turn_completed"` 事件含 usage。

fn grok_usage_tokens(u: &serde_json::Value) -> (u64, u64, u64) {
    let get = |keys: &[&str]| -> u64 {
        for k in keys {
            if let Some(v) = u.get(*k).and_then(|x| x.as_u64()) {
                return v;
            }
        }
        0
    };
    let input = get(&["input", "inputTokens", "input_tokens", "promptTokens", "prompt_tokens"]);
    let output = get(&["output", "outputTokens", "output_tokens", "completionTokens", "completion_tokens"]);
    let cache = get(&["cacheRead", "cache_read", "cacheReadTokens", "cache_read_tokens", "cachedInputTokens"]);
    (input, output, cache)
}

/// 纯函数：解析 Grok usage.json（turns[]）文本。
pub fn parse_grok_usage_json(text: &str) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let default_model = v
        .get("model")
        .and_then(|x| x.as_str())
        .unwrap_or("grok")
        .to_string();
    let turns = v.get("turns").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    for t in &turns {
        let model = t
            .get("model")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_model)
            .to_string();
        let Some(u) = t.get("usage").or_else(|| t.get("tokens")) else { continue };
        let (input, output, cache) = grok_usage_tokens(u);
        if input == 0 && output == 0 && cache == 0 {
            continue;
        }
        let ts_ms = t
            .get("endedAt")
            .or_else(|| t.get("timestamp"))
            .and_then(|x| x.as_i64())
            .map(|v| v.max(0) as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache;
        details.push(RequestDetail {
            ts_ms,
            tool: "grokbuild".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 纯函数：解析 Grok updates.jsonl（turn_completed 事件）文本。
pub fn parse_grok_usage_jsonl(text: &str) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let kind = v
            .get("sessionUpdate")
            .or_else(|| v.get("type"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        if kind != "turn_completed" && kind != "usage" {
            continue;
        }
        let Some(u) = v
            .get("usage")
            .or_else(|| v.pointer("/event/usage"))
            .or_else(|| v.get("tokens"))
        else {
            continue;
        };
        let (input, output, cache) = grok_usage_tokens(u);
        if input == 0 && output == 0 && cache == 0 {
            continue;
        }
        let model = v
            .get("model")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("grok")
            .to_string();
        let ts_ms = v
            .get("timestamp")
            .or_else(|| v.get("time"))
            .and_then(|x| x.as_i64())
            .map(|v| v.max(0) as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache;
        details.push(RequestDetail {
            ts_ms,
            tool: "grokbuild".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 Grok Build 会话用量（usage.json + updates.jsonl）。
pub fn scan_grokbuild_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let root = home.join(".grok");
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let mut merge = |s: Vec<ModelStats>, d: Vec<RequestDetail>, dl: Vec<DailyCount>| {
        for st in s {
            let e = stats.entry(st.model.clone()).or_insert_with(|| ModelStats {
                model: st.model.clone(),
                ..Default::default()
            });
            e.requests += st.requests;
            e.input_tokens += st.input_tokens;
            e.output_tokens += st.output_tokens;
            e.cache_read_tokens += st.cache_read_tokens;
            e.cost_usd = crate::pricing::cost(
                &e.model,
                e.input_tokens,
                e.output_tokens,
                e.cache_read_tokens,
            );
        }
        details.extend(d);
        for x in dl {
            let e = daily.entry(x.date.clone()).or_insert_with(|| DailyCount {
                date: x.date.clone(),
                ..Default::default()
            });
            e.requests += x.requests;
            e.input_tokens += x.input_tokens;
            e.output_tokens += x.output_tokens;
        }
    };
    // usage.json（agent-host / agent-host-daemon）
    for host in ["agent-host", "agent-host-daemon"] {
        let dir = root.join(host).join("sessions");
        let mut files = Vec::new();
        collect_named_files(&dir, "usage.json", &mut files);
        for f in files {
            if let Ok(text) = std::fs::read_to_string(&f) {
                let (s, d, dl) = parse_grok_usage_json(&text);
                merge(s, d, dl);
            }
        }
    }
    // updates.jsonl（sessions / archived_sessions）
    for sess in ["sessions", "archived_sessions"] {
        let dir = root.join(sess);
        let mut files = Vec::new();
        collect_named_files(&dir, "updates.jsonl", &mut files);
        for f in files {
            if let Ok(text) = std::fs::read_to_string(&f) {
                let (s, d, dl) = parse_grok_usage_jsonl(&text);
                merge(s, d, dl);
            }
        }
    }
    (stats.into_values().collect(), details, daily.into_values().collect())
}

fn collect_named_files(dir: &Path, name: &str, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_named_files(&p, name, out);
        } else if p.file_name().and_then(|n| n.to_str()) == Some(name) {
            out.push(p);
        }
    }
}

// ==================== Hermes 会话用量（sqlite，token_count 汇总） ====================
//
// `~/.hermes/state.db`：`messages.token_count`（单条消息 token 数，无输入/输出拆分）+
// `sessions.model`。仅按会话汇总为输入 token（输出未知记 0）。

/// 纯函数：解析 Hermes 会话 token 汇总行（`{session_id, model, tokens}`）。
pub fn parse_hermes_usage(rows: &[serde_json::Value]) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for r in rows {
        let tokens = r.get("tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        if tokens == 0 {
            continue;
        }
        let model = r
            .get("model")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let ts_ms = r
            .get("ts_ms")
            .and_then(|x| x.as_i64())
            .map(|v| v.max(0) as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += tokens;
        details.push(RequestDetail {
            ts_ms,
            tool: "hermes".into(),
            model: model.clone(),
            input_tokens: tokens,
            output_tokens: 0,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += tokens;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 Hermes 会话用量（`~/.hermes/state.db`）。
pub fn scan_hermes_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let db = home.join(".hermes").join("state.db");
    if !db.is_file() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let sql = "select m.session_id as session_id, s.model as model, sum(m.token_count) as tokens, cast(max(m.timestamp) * 1000 as integer) as ts_ms from messages m left join sessions s on s.id = m.session_id where m.token_count is not null group by m.session_id, s.model";
    let Ok(out) = std::process::Command::new("sqlite3")
        .args(["-json", &db.to_string_lossy(), sql])
        .output()
    else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    if !out.status.success() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let rows = v.as_array().cloned().unwrap_or_default();
    parse_hermes_usage(&rows)
}

#[cfg(test)]
mod more_usage_tests2 {
    use super::*;

    #[test]
    fn parses_grok_usage_json_and_jsonl() {
        let json = r#"{"model":"grok-code","turns":[
            {"model":"grok-code","endedAt":1798000000000,"usage":{"inputTokens":1000,"outputTokens":50,"cacheReadTokens":100}},
            {"model":"grok-code","endedAt":1798000100000,"usage":{"inputTokens":10,"outputTokens":5}}
        ]}"#;
        let (s, d, dl) = parse_grok_usage_json(json);
        assert_eq!(s[0].requests, 2);
        assert_eq!(s[0].input_tokens, 1010);
        assert_eq!(s[0].cache_read_tokens, 100);
        assert_eq!(d.len(), 2);
        assert_eq!(dl.len(), 1);
        let jsonl = r#"{"sessionUpdate":"turn_completed","model":"grok-code","timestamp":1798000200000,"usage":{"input":500,"output":20}}
{"sessionUpdate":"other","usage":{"input":999,"output":1}}
"#;
        let (s2, d2, _) = parse_grok_usage_jsonl(jsonl);
        assert_eq!(s2[0].requests, 1);
        assert_eq!(s2[0].input_tokens, 500);
        assert_eq!(d2.len(), 1);
        assert_eq!(d2[0].tool, "grokbuild");
    }

    #[test]
    fn parses_hermes_usage_rows() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"session_id":"s1","model":"deepseek","tokens":300,"ts_ms":1798000000000},
                {"session_id":"s2","model":"deepseek","tokens":100,"ts_ms":1798000000000},
                {"session_id":"s3","model":"deepseek","tokens":0,"ts_ms":0}]"#,
        )
        .unwrap();
        let (s, d, dl) = parse_hermes_usage(&rows);
        assert_eq!(s[0].requests, 2);
        assert_eq!(s[0].input_tokens, 400);
        assert_eq!(d[0].tool, "hermes");
        assert_eq!(dl[0].requests, 2);
    }

    #[test]
    fn real_hermes_usage_scan() {
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let (s, d, _) = scan_hermes_usage(&home);
        // 本机 Hermes 库存在时不应 panic（无 token_count 时为空）。
        if home.join(".hermes/state.db").is_file() {
            assert!(d.is_empty() || !s.is_empty());
        }
    }
}


// ==================== Agy（Antigravity CLI）会话用量（尽力解析） ====================
//
// `~/.gemini/{antigravity-cli,antigravity}/brain/<id>/.system_generated/logs/transcript_full.jsonl`：
// 每行记录含 `step_index`/`type`（PLANNER_RESPONSE 等）与
// `input_tokens`/`output_tokens`/`cache_read_tokens`/`cache_write_tokens`。

/// RFC3339 时间串 → Unix 毫秒（`YYYY-MM-DDTHH:MM:SS(.fff)?(Z|±HH:MM)`）。
pub fn rfc3339_to_ms(s: &str) -> Option<u64> {
    let s = s.trim();
    let (date_time, offset_secs) = if let Some(rest) = s.strip_suffix('Z') {
        (rest, 0i64)
    } else if let Some(pos) = s.rfind(['+', '-']) {
        let tz = &s[pos..];
        let sign = if tz.starts_with('-') { -1 } else { 1 };
        let mut parts = tz[1..].split(':');
        let hh: i64 = parts.next()?.parse().ok()?;
        let mm: i64 = parts.next().unwrap_or("0").parse().ok()?;
        (&s[..pos], sign * (hh * 3600 + mm * 60))
    } else {
        (s, 0)
    };
    let (date, time) = date_time.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    let time = time.split('.').next()?;
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next()?.parse().ok()?;
    let second: i64 = t.next()?.parse().ok()?;
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_secs;
    Some((secs.max(0) as u64) * 1000)
}

/// 纯函数：解析 agy transcript 文本为用量（同 step_index 取最后一条带 token 的记录）。
pub fn parse_agy_usage(text: &str) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_step: BTreeMap<u64, serde_json::Value> = BTreeMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let idx = v.get("step_index").and_then(|x| x.as_u64()).unwrap_or(0);
        // 仅保留带 token 的记录（后写的覆盖先写的草稿）。
        let has_tokens = ["input_tokens", "output_tokens", "cache_read_tokens"]
            .iter()
            .any(|k| v.get(*k).and_then(|x| x.as_u64()).unwrap_or(0) > 0);
        if has_tokens {
            by_step.insert(idx, v);
        }
    }
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for (_, v) in by_step {
        let input = v.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let output = v.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let cache = v.get("cache_read_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let model = v
            .get("model")
            .or_else(|| v.get("model_name"))
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("agy")
            .to_string();
        // agy 的 `created_at` 是 RFC3339 字符串（如 `2027-01-01T16:26:58Z`）；也兼容毫秒数字。
        let ts_ms = v
            .get("created_at")
            .or_else(|| v.get("timestamp"))
            .and_then(|x| {
                x.as_i64()
                    .map(|n| n.max(0) as u64)
                    .or_else(|| x.as_str().and_then(rfc3339_to_ms))
            })
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += input;
        e.output_tokens += output;
        e.cache_read_tokens += cache;
        details.push(RequestDetail {
            ts_ms,
            tool: "agy".into(),
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
        });
        if ts_ms > 0 {
            let date = date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += input;
            d.output_tokens += output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 Agy 会话用量（brain/*/.system_generated/logs/transcript_full.jsonl）。
pub fn scan_agy_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let roots = [
        home.join(".gemini").join("antigravity-cli").join("brain"),
        home.join(".gemini").join("antigravity").join("brain"),
    ];
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for root in roots {
        let mut files = Vec::new();
        collect_named_files(&root, "transcript_full.jsonl", &mut files);
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let (s, d, dl) = parse_agy_usage(&text);
            for st in s {
                let e = stats.entry(st.model.clone()).or_insert_with(|| ModelStats {
                    model: st.model.clone(),
                    ..Default::default()
                });
                e.requests += st.requests;
                e.input_tokens += st.input_tokens;
                e.output_tokens += st.output_tokens;
                e.cache_read_tokens += st.cache_read_tokens;
                e.cost_usd = crate::pricing::cost(
                    &e.model,
                    e.input_tokens,
                    e.output_tokens,
                    e.cache_read_tokens,
                );
            }
            details.extend(d);
            for x in dl {
                let e = daily.entry(x.date.clone()).or_insert_with(|| DailyCount {
                    date: x.date.clone(),
                    ..Default::default()
                });
                e.requests += x.requests;
                e.input_tokens += x.input_tokens;
                e.output_tokens += x.output_tokens;
            }
        }
    }
    (stats.into_values().collect(), details, daily.into_values().collect())
}

#[cfg(test)]
mod agy_usage_tests {
    use super::*;

    #[test]
    fn parses_agy_transcript_usage() {
        let text = r#"{"step_index":0,"type":"USER_INPUT","content":"hi"}
{"step_index":1,"type":"PLANNER_RESPONSE","content":"draft","input_tokens":10,"output_tokens":2}
{"step_index":1,"type":"PLANNER_RESPONSE","content":"done","model":"gemini-3.8-flash-high","input_tokens":100,"output_tokens":12,"cache_read_tokens":20,"created_at":"2027-01-01T16:26:58Z"}
{"step_index":2,"type":"CHECKPOINT","content":"x"}
"#;
        let (stats, details, daily) = parse_agy_usage(text);
        assert_eq!(stats.len(), 1, "同 step_index 取最后一条带 token 记录");
        assert_eq!(stats[0].model, "gemini-3.8-flash-high");
        assert_eq!(stats[0].requests, 1);
        assert_eq!(stats[0].input_tokens, 100);
        assert_eq!(stats[0].output_tokens, 12);
        assert_eq!(stats[0].cache_read_tokens, 20);
        assert_eq!(details[0].tool, "agy");
        // created_at（RFC3339）解析出时间戳 → 生成每日统计
        assert_eq!(details[0].ts_ms, 1_798_820_818_000);
        assert_eq!(daily.len(), 1);
        assert_eq!(daily[0].date, "2027-01-01");
    }

    #[test]
    fn real_agy_usage_scan_no_panic() {
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let (stats, details, daily) = scan_agy_usage(&home);
        // 本机存在 agy 会话时解析出模型/token/每日统计。
        if home.join(".gemini/antigravity-cli/brain").is_dir() {
            if !details.is_empty() {
                assert!(!stats.is_empty());
                assert_eq!(details[0].tool, "agy");
                assert!(stats.iter().any(|s| s.input_tokens > 0));
                assert!(!daily.is_empty(), "有 created_at 时应生成每日统计");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_openclaw_usage_sessions() {
        let json = r#"{
            "sessions": [
                {"sessionId":"a","updatedAt":1798815299075,"model":"sensenova-6.8-flash-lite","inputTokens":9535,"outputTokens":232},
                {"sessionId":"b","updatedAt":1798815399075,"model":"sensenova-6.8-flash-lite","inputTokens":100,"outputTokens":20},
                {"sessionId":"c","updatedAt":1798815399075,"model":"gpt-5","inputTokens":0,"outputTokens":0},
                {"sessionId":"d","archived":true,"updatedAt":1798815399075,"model":"gpt-5","inputTokens":50,"outputTokens":5}
            ]
        }"#;
        let (stats, details, daily) = parse_openclaw_usage(json);
        assert_eq!(stats.len(), 1, "零 token 与归档会话应跳过");
        assert_eq!(stats[0].model, "sensenova-6.8-flash-lite");
        assert_eq!(stats[0].requests, 2);
        assert_eq!(stats[0].input_tokens, 9635);
        assert_eq!(stats[0].output_tokens, 252);
        assert_eq!(details.len(), 2);
        assert_eq!(details[0].tool, "openclaw");
        assert_eq!(details[0].ts_ms, 1798815299075);
        assert_eq!(daily.len(), 1);
        assert_eq!(daily[0].requests, 2);
        assert!(daily[0].date.starts_with("2027-"));
    }

    #[test]
    fn openclaw_usage_empty_or_invalid_is_empty() {
        assert!(parse_openclaw_usage("{}").0.is_empty());
        assert!(parse_openclaw_usage("not json").0.is_empty());
    }

    use super::*;

    #[test]
    fn stats_accumulate_per_model() {
        let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
        let dir = std::env::temp_dir().join("ns-usage-test");
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("s.jsonl");
        std::fs::write(
            &f,
            r#"{"message":{"role":"assistant","model":"m1","usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":5}}}
{"message":{"role":"assistant","model":"m1","usage":{"input_tokens":5,"output_tokens":7,"cache_read_input_tokens":0}}}
{"message":{"role":"assistant","model":"m2","usage":{"input_tokens":100,"output_tokens":1,"cache_read_input_tokens":0}}}
{"message":{"role":"user","content":"hi"}}
"#,
        )
        .unwrap();
        scan_claude_file(&f, &mut stats);
        let m1 = stats.get("m1").unwrap();
        assert_eq!(m1.requests, 2);
        assert_eq!(m1.input_tokens, 15);
        assert_eq!(m1.output_tokens, 27);
        assert_eq!(m1.cache_read_tokens, 5);
        let m2 = stats.get("m2").unwrap();
        assert_eq!(m2.requests, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stats_accumulate_codex_per_model() {
        let dir = std::env::temp_dir().join("ns-usage-codex-test");
        let sdir = dir.join(".codex").join("sessions").join("2026").join("10");
        std::fs::create_dir_all(&sdir).unwrap();
        let f = sdir.join("rollout-test.jsonl");
        std::fs::write(
            &f,
            r#"{"type":"world_state","payload":{"state":{"collaboration_mode":{"model":"ccs-sensenova/sensenova-6.8-flash-lite"}}}}
{"type":"token_usage_record","timestamp":"2026-10-27T07:58:11.191Z","payload":{"usage":{"input_tokens":100,"output_tokens":50}}}
{"type":"token_usage_record","timestamp":"2026-10-27T07:59:11.191Z","payload":{"usage":{"input_tokens":20,"output_tokens":10}}}
"#,
        )
        .unwrap();
        let stats = scan_codex_sessions(&dir, 0);
        assert_eq!(stats.len(), 1);
        let m1 = &stats[0];
        assert_eq!(m1.model, "ccs-sensenova/sensenova-6.8-flash-lite");
        assert_eq!(m1.requests, 2);
        assert_eq!(m1.input_tokens, 120);
        assert_eq!(m1.output_tokens, 60);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn stats_accumulate_gemini_per_model() {
        let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
        let dir = std::env::temp_dir().join("ns-usage-gemini-test");
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("session-2026-05-03T15-01-test.jsonl");
        std::fs::write(
            &f,
            r#"{"sessionId":"s1","projectHash":"h1","kind":"main"}
{"type":"user","content":[{"text":"hi"}]}
{"type":"gemini","model":"gemini-3-flash-preview","tokens":{"input":11410,"output":105,"cached":0,"thoughts":65,"tool":0,"total":11580}}
{"type":"gemini","model":"gemini-3-flash-preview","tokens":{"input":500,"output":50,"cached":10,"thoughts":0,"tool":0,"total":560}}
{"type":"gemini","model":"gemini-2.5-pro","tokens":{"input":1000,"output":200,"cached":100,"thoughts":0,"tool":0,"total":1300}}
"#,
        )
        .unwrap();
        scan_gemini_file(&f, &mut stats);
        let m1 = stats.get("gemini-3-flash-preview").unwrap();
        assert_eq!(m1.requests, 2);
        assert_eq!(m1.input_tokens, 11910);
        assert_eq!(m1.output_tokens, 155);
        assert_eq!(m1.cache_read_tokens, 10);
        let m2 = stats.get("gemini-2.5-pro").unwrap();
        assert_eq!(m2.requests, 1);
        assert_eq!(m2.input_tokens, 1000);
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn gemini_daily_and_details_collect() {
        let dir = std::env::temp_dir().join("ns-usage-gemini-dd-test");
        let chats = dir.join(".gemini").join("tmp").join("proj").join("chats");
        let _ = std::fs::create_dir_all(&chats);
        let f = chats.join("session-2026-05-03T15-01-test.jsonl");
        std::fs::write(
            &f,
            r#"{"type":"user","content":[{"text":"hi"}]}
{"type":"gemini","model":"gemini-3-flash-preview","tokens":{"input":11410,"output":105,"cached":0,"thoughts":65,"tool":0,"total":11580}}
{"type":"gemini","model":"gemini-3-flash-preview","tokens":{"input":500,"output":50,"cached":10,"thoughts":0,"tool":0,"total":560}}
{"type":"gemini","model":"gemini-2.5-pro","tokens":{"input":1000,"output":200,"cached":100,"thoughts":0,"tool":0,"total":1300}}
"#,
        )
        .unwrap();
        let daily = scan_gemini_daily(&dir, 0);
        assert_eq!(daily.len(), 1);
        assert_eq!(daily[0].requests, 3);
        assert_eq!(daily[0].input_tokens, 12910);
        assert_eq!(daily[0].output_tokens, 355);
        let details = scan_gemini_details(&dir);
        assert_eq!(details.len(), 3);
        // 两条 flash 一条 pro；明细按 mtime 同文件，顺序保留新→旧。
        assert!(details.iter().any(|d| d.model == "gemini-2.5-pro"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}




#[cfg(test)]
mod tool_tag_tests {
    use super::*;

    #[test]
    fn request_detail_tags_source_tool() {
        // Claude 扫描：创建临时 .claude/projects/<p>/<f>.jsonl。
        let dir = std::env::temp_dir().join("ns-usage-tooltag-test");
        let proj = dir.join(".claude").join("projects").join("p");
        let _ = std::fs::create_dir_all(&proj);
        let f = proj.join("s.jsonl");
        std::fs::write(
            &f,
            r#"{"timestamp":"2026-05-03T15:00:00Z","message":{"role":"assistant","model":"claude-sonnet-4-5","usage":{"input_tokens":10,"output_tokens":5}}}
"#,
        )
        .unwrap();
        let claude = scan_claude_details(&dir);
        assert_eq!(claude.len(), 1);
        assert_eq!(claude[0].tool, "claude");

        // Gemini 扫描：临时 .gemini/tmp/**/chats。
        let chats = dir.join(".gemini").join("tmp").join("p").join("chats");
        let _ = std::fs::create_dir_all(&chats);
        let g = chats.join("session-a.jsonl");
        std::fs::write(
            &g,
            r#"{"type":"gemini","model":"gemini-3-flash-preview","tokens":{"input":1,"output":1}}
"#,
        )
        .unwrap();
        let gem = scan_gemini_details(&dir);
        assert_eq!(gem.len(), 1);
        assert_eq!(gem[0].tool, "gemini");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 扫描 GitHub Copilot CLI 会话用量（对齐 cc-switch `services/session_usage_copilot.rs`）。
///
/// 读取 `~/.copilot/session-state/**/*.jsonl` 的 `session.usage_record` 事件：
/// - 模型归属：`session.start`/`session.resume` 的 `data.selectedModel`，
///   `session.model_change` 的 `data.newModel`（后续记录沿用）；
/// - `data.usage.inputTokens` 含缓存读：fresh input 优先取
///   `copilotUsage.tokenDetails.input`，否则 `inputTokens - cacheReadTokens - cacheWriteTokens`；
/// - 缓存读取 `cacheReadTokens`，输出取 `outputTokens`（缺失时回退 tokenDetails）。
pub fn scan_copilot_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let root = home.join(".copilot").join("session-state");
    let mut files = Vec::new();
    collect_jsonl_files(&root, &mut files);
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let mut selected_model: Option<String> = None;
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let etype = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let data = v.get("data");
            match etype {
                "session.start" | "session.resume" => {
                    if let Some(m) = data
                        .and_then(|d| d.get("selectedModel"))
                        .and_then(|m| m.as_str())
                    {
                        selected_model = Some(m.to_string());
                    }
                }
                "session.model_change" => {
                    if let Some(m) = data
                        .and_then(|d| d.get("newModel"))
                        .and_then(|m| m.as_str())
                    {
                        selected_model = Some(m.to_string());
                    }
                }
                "session.usage_record" => {
                    let Some(usage) = data.and_then(|d| d.get("usage")) else {
                        continue;
                    };
                    let model = usage
                        .get("model")
                        .and_then(|m| m.as_str())
                        .filter(|m| !m.is_empty())
                        .map(|m| m.to_string())
                        .or_else(|| selected_model.clone())
                        .unwrap_or_else(|| "unknown".to_string());
                    let num = |k: &str| usage.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                    let input_total = num("inputTokens");
                    let output = num("outputTokens");
                    let cache_read = num("cacheReadTokens");
                    let cache_write = num("cacheWriteTokens");
                    let details_obj = usage.pointer("/copilotUsage/tokenDetails");
                    let fresh_input = details_obj
                        .and_then(|d| d.get("input"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or_else(|| {
                            input_total.saturating_sub(cache_read).saturating_sub(cache_write)
                        });
                    let output = if output > 0 {
                        output
                    } else {
                        details_obj
                            .and_then(|d| d.get("output"))
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0)
                    };
                    if fresh_input == 0 && output == 0 && cache_read == 0 {
                        continue;
                    }
                    let ts_ms = v
                        .get("timestamp")
                        .and_then(|t| t.as_str())
                        .and_then(rfc3339_to_ms)
                        .unwrap_or(0);
                    let e = stats.entry(model.clone()).or_insert_with(|| ModelStats {
                        model: model.clone(),
                        ..Default::default()
                    });
                    e.requests += 1;
                    e.input_tokens += fresh_input;
                    e.output_tokens += output;
                    e.cache_read_tokens += cache_read;
                    e.cost_usd = crate::pricing::cost(
                        &e.model,
                        e.input_tokens,
                        e.output_tokens,
                        e.cache_read_tokens,
                    );
                    details.push(RequestDetail {
                        ts_ms,
                        tool: "copilot".to_string(),
                        model: model.clone(),
                        input_tokens: fresh_input,
                        output_tokens: output,
                    });
                    if ts_ms > 0 {
                        let date = date_str(ts_ms);
                        let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                            date,
                            ..Default::default()
                        });
                        d.requests += 1;
                        d.input_tokens += fresh_input;
                        d.output_tokens += output;
                    }
                }
                _ => {}
            }
        }
    }
    (stats.into_values().collect(), details, daily.into_values().collect())
}

#[cfg(test)]
mod csv_tests {
    use super::*;

    #[test]
    fn csv_export_has_header_and_escapes() {
        let details = vec![
            RequestDetail {
                ts_ms: 1_700_000_000_000,
                tool: "claude".into(),
                model: "claude-sonnet-4-5".into(),
                input_tokens: 100,
                output_tokens: 20,
            },
            RequestDetail {
                ts_ms: 1_700_000_060_000,
                tool: "codex".into(),
                model: "gpt-5,mini".into(),
                input_tokens: 5,
                output_tokens: 7,
            },
        ];
        let csv = details_to_csv(&details);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "时间,工具,模型,输入token,输出token");
        assert!(lines[1].contains("2023-11-14"));
        assert!(lines[1].contains(",claude,claude-sonnet-4-5,100,20"));
        // 含逗号的模型名被引号包裹
        assert!(lines[2].contains("\"gpt-5,mini\""));
        assert!(csv.ends_with('\n'));
    }
    #[test]
    fn scan_copilot_usage_counts_token_details_and_model_switch() {
        let dir = std::env::temp_dir().join(format!("ns-copilot-usage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ss = dir.join(".copilot").join("session-state").join("s1");
        std::fs::create_dir_all(&ss).unwrap();
        let lines = [
            serde_json::json!({"type":"session.start","data":{"selectedModel":"gpt-5"}}),
            serde_json::json!({"type":"session.usage_record","timestamp":"2026-10-10T09:08:03Z",
                "data":{"usage":{"model":"gpt-5","inputTokens":120,"outputTokens":30,"cacheReadTokens":20,"cacheWriteTokens":0}}}),
            serde_json::json!({"type":"session.model_change","data":{"newModel":"claude-sonnet"}}),
            serde_json::json!({"type":"session.usage_record","timestamp":"2026-10-11T09:08:03Z",
                "data":{"usage":{"model":"","inputTokens":50,"outputTokens":10,"cacheReadTokens":0,"cacheWriteTokens":0}}}),
        ];
        let text: String = lines.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
        std::fs::write(ss.join("events.jsonl"), text).unwrap();
        let (stats, details, daily) = scan_copilot_usage(&dir);
        assert_eq!(details.len(), 2);
        let gpt = stats.iter().find(|s| s.model == "gpt-5").unwrap();
        assert_eq!(gpt.requests, 1);
        assert_eq!(gpt.input_tokens, 100, "inputTokens 应减去缓存读");
        assert_eq!(gpt.output_tokens, 30);
        assert_eq!(gpt.cache_read_tokens, 20);
        let second = stats.iter().find(|s| s.model == "claude-sonnet").unwrap();
        assert_eq!(second.requests, 1);
        assert_eq!(second.input_tokens, 50);
        assert_eq!(daily.len(), 2);
        assert!(details.iter().all(|d| d.tool == "copilot"));
        let _ = std::fs::remove_dir_all(&dir);
    }

}
