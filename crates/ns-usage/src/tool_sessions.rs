//! Qoder / ZCode / DeepSeek Harness 会话用量扫描（对照 cc-switch
//! `services/session_usage_{qoder,zcode,dsh}.rs`）。
//!
//! - **Qoder**：`~/.qoder/projects/**/*.jsonl`（国际版）与 `~/.qoder-cn/projects/**/*.jsonl`
//!   （国内版）的 Anthropic 形状 assistant 记录；`input_tokens` 含缓存读写，入库时扣除得到
//!   新输入；按 `message.id` / `requestId` / `uuid` 去重（同一请求保留最大计数）。
//! - **ZCode**：`~/.zcode/cli/db/db.sqlite` 的 `model_usage` 表（每行一次请求，过滤
//!   `status = 'running'`）；`input_tokens` 同样含缓存读写。
//! - **DSH**：`$DSH_HOME/sessions/<项目>/<会话>/session.v4.jsonl(.zstd)`，用量挂在
//!   `assistant/message` 与 `compaction/summary` 事件；`.zstd` 是多帧拼接，逐帧扫描后
//!   用 `zstd -d -c` 解压完整帧（尾帧残缺则丢弃）。

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{DailyCount, ModelStats, RequestDetail};

fn push_request(
    by_model: &mut BTreeMap<String, ModelStats>,
    details: &mut Vec<RequestDetail>,
    daily: &mut BTreeMap<String, DailyCount>,
    tool: &str,
    model: &str,
    ts_ms: u64,
    input: u64,
    output: u64,
    cache_read: u64,
) {
    let e = by_model
        .entry(model.to_string())
        .or_insert_with(|| ModelStats {
            model: model.to_string(),
            ..Default::default()
        });
    e.requests += 1;
    e.input_tokens += input;
    e.output_tokens += output;
    e.cache_read_tokens += cache_read;
    details.push(RequestDetail {
        ts_ms,
        tool: tool.to_string(),
        model: model.to_string(),
        input_tokens: input,
        output_tokens: output,
    });
    if ts_ms > 0 {
        let date = crate::session::date_str(ts_ms);
        let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
            date,
            ..Default::default()
        });
        d.requests += 1;
        d.input_tokens += input;
        d.output_tokens += output;
    }
}

fn finish(
    by_model: BTreeMap<String, ModelStats>,
    details: Vec<RequestDetail>,
    daily: BTreeMap<String, DailyCount>,
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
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

fn num(v: Option<&Value>, key: &str) -> u64 {
    v.and_then(|v| v.get(key))
        .and_then(|x| {
            x.as_u64()
                .or_else(|| x.as_i64().map(|n| n.max(0) as u64))
                .or_else(|| x.as_f64().map(|f| f.max(0.0) as u64))
        })
        .unwrap_or(0)
}

// ─────────────────────────── Qoder ───────────────────────────

/// 纯函数：解析 Qoder 会话 JSONL（Anthropic 形状，`tool` 为明细来源标记）。
pub fn parse_qoder_usage(
    text: &str,
    tool: &str,
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    // 同一请求的多个内容块/流式快照共享请求标识：保留最大计数。
    struct Pending {
        model: String,
        ts_ms: u64,
        input: u64,
        output: u64,
        cache_read: u64,
        cache_write: u64,
    }
    let mut pending: BTreeMap<String, Pending> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if record.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        if record.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(message) = record.get("message") else {
            continue;
        };
        let Some(usage) = message.get("usage").filter(|u| u.is_object()) else {
            continue;
        };
        let identity = [
            message.get("id").and_then(Value::as_str),
            record.get("requestId").and_then(Value::as_str),
            record.get("uuid").and_then(Value::as_str),
        ]
        .into_iter()
        .flatten()
        .find(|id| !id.is_empty());
        let Some(identity) = identity else {
            continue;
        };
        let Some(ts_ms) = record
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(crate::session::rfc3339_to_ms)
        else {
            continue;
        };
        let input_total = num(Some(usage), "input_tokens");
        let output = num(Some(usage), "output_tokens");
        let cache_read = num(Some(usage), "cache_read_input_tokens");
        let cache_write = num(Some(usage), "cache_creation_input_tokens");
        if input_total == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
            continue;
        }
        let custom = record
            .get("customProviderId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty());
        let raw_model = message
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let model = custom
            .and_then(|id| raw_model.strip_prefix(&format!("{id}/")))
            .unwrap_or(raw_model)
            .to_string();
        let next = Pending {
            model,
            ts_ms,
            input: input_total,
            output,
            cache_read,
            cache_write,
        };
        match pending.get_mut(identity) {
            Some(prev) => {
                prev.input = prev.input.max(next.input);
                prev.output = prev.output.max(next.output);
                prev.cache_read = prev.cache_read.max(next.cache_read);
                prev.cache_write = prev.cache_write.max(next.cache_write);
                prev.ts_ms = prev.ts_ms.min(next.ts_ms);
            }
            None => {
                order.push(identity.to_string());
                pending.insert(identity.to_string(), next);
            }
        }
    }
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for key in order {
        let Some(rec) = pending.remove(&key) else {
            continue;
        };
        let fresh = rec
            .input
            .saturating_sub(rec.cache_read)
            .saturating_sub(rec.cache_write);
        push_request(
            &mut by_model,
            &mut details,
            &mut daily,
            tool,
            &rec.model,
            rec.ts_ms,
            fresh,
            rec.output,
            rec.cache_read,
        );
    }
    finish(by_model, details, daily)
}

fn collect_jsonl(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 5 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_jsonl(&path, depth + 1, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(path);
        }
    }
}

/// 扫描 Qoder 会话用量（国际版 `~/.qoder/projects` + 国内版 `~/.qoder-cn/projects`）。
pub fn scan_qoder_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for root in [
        home.join(".qoder").join("projects"),
        home.join(".qoder-cn").join("projects"),
    ] {
        let mut files = Vec::new();
        collect_jsonl(&root, 0, &mut files);
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let (s, d, dl) = parse_qoder_usage(&text, "qoder");
            for st in s {
                let e = stats.entry(st.model.clone()).or_insert_with(|| ModelStats {
                    model: st.model.clone(),
                    ..Default::default()
                });
                e.requests += st.requests;
                e.input_tokens += st.input_tokens;
                e.output_tokens += st.output_tokens;
                e.cache_read_tokens += st.cache_read_tokens;
            }
            details.extend(d);
            for d in dl {
                let e = daily.entry(d.date.clone()).or_insert_with(|| DailyCount {
                    date: d.date.clone(),
                    ..Default::default()
                });
                e.requests += d.requests;
                e.input_tokens += d.input_tokens;
                e.output_tokens += d.output_tokens;
            }
        }
    }
    finish(stats, details, daily)
}

// ─────────────────────────── ZCode ───────────────────────────

/// 纯函数：解析 ZCode `model_usage` 行（`sqlite3 -json` 输出）。
pub fn parse_zcode_usage_rows(
    rows: &[Value],
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for r in rows {
        let status = r.get("status").and_then(Value::as_str).unwrap_or("completed");
        if status == "running" {
            continue;
        }
        if let Some(id) = r.get("id").and_then(Value::as_str) {
            if !seen.insert(id.to_string()) {
                continue;
            }
        }
        let input_total = num(Some(r), "input_tokens");
        let output = num(Some(r), "output_tokens");
        let cache_read = num(Some(r), "cache_read_input_tokens");
        let cache_write = num(Some(r), "cache_creation_input_tokens");
        if input_total == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
            continue;
        }
        let model = r
            .get("model_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown");
        let ts_ms = r
            .get("started_at")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .map(|t| t as u64)
            .unwrap_or(0);
        let fresh = input_total
            .saturating_sub(cache_read)
            .saturating_sub(cache_write);
        push_request(
            &mut by_model,
            &mut details,
            &mut daily,
            "zcode",
            model,
            ts_ms,
            fresh,
            output,
            cache_read,
        );
    }
    finish(by_model, details, daily)
}

/// 扫描 ZCode 会话用量（sqlite `~/.zcode/cli/db/db.sqlite` 的 `model_usage`）。
pub fn scan_zcode_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let db = home.join(".zcode").join("cli").join("db").join("db.sqlite");
    if !db.is_file() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let sql = "select id, provider_id, model_id, coalesce(input_tokens,0) as input_tokens, \
               coalesce(output_tokens,0) as output_tokens, \
               coalesce(cache_read_input_tokens,0) as cache_read_input_tokens, \
               coalesce(cache_creation_input_tokens,0) as cache_creation_input_tokens, \
               coalesce(status,'completed') as status, started_at \
               from model_usage order by started_at";
    let Ok(out) = std::process::Command::new("sqlite3")
        .args(["-json", &db.to_string_lossy(), sql])
        .output()
    else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    if !out.status.success() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    parse_zcode_usage_rows(&v.as_array().cloned().unwrap_or_default())
}

// ─────────────────────────── DSH ───────────────────────────

const ZSTD_MAGIC: u32 = 0xFD2F_B528;

/// 扫描 zstd 帧边界：返回完整帧区间与首个残缺帧偏移（对照 cc-switch
/// `session_usage_dsh.rs::scan_zstd_frames`）。
pub fn scan_zstd_frames(buffer: &[u8]) -> (Vec<(usize, usize)>, Option<usize>) {
    let mut frames = Vec::new();
    let mut offset = 0usize;
    while offset < buffer.len() {
        let start = offset;
        if buffer.len() - offset < 4 {
            return (frames, Some(start));
        }
        let magic = u32::from_le_bytes([
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ]);
        if magic != ZSTD_MAGIC {
            return (frames, Some(start));
        }
        offset += 4;
        if offset == buffer.len() {
            return (frames, Some(start));
        }
        let descriptor = buffer[offset];
        offset += 1;
        if descriptor & 0x18 != 0 {
            return (frames, Some(start));
        }
        let content_size_flag = descriptor >> 6;
        let single_segment = descriptor & 0x20 != 0;
        let checksum = descriptor & 0x04 != 0;
        let dictionary_flag = descriptor & 0x03;
        let dictionary_bytes = if dictionary_flag == 3 {
            4
        } else {
            usize::from(dictionary_flag)
        };
        let content_size_bytes = if content_size_flag == 0 {
            if single_segment {
                1
            } else {
                0
            }
        } else {
            1usize << content_size_flag
        };
        let window_descriptor_bytes = if single_segment { 0 } else { 1 };
        let remaining = window_descriptor_bytes + dictionary_bytes + content_size_bytes;
        if buffer.len() - offset < remaining {
            return (frames, Some(start));
        }
        offset += remaining;
        loop {
            if buffer.len() - offset < 3 {
                return (frames, Some(start));
            }
            let header = u32::from(buffer[offset])
                | (u32::from(buffer[offset + 1]) << 8)
                | (u32::from(buffer[offset + 2]) << 16);
            offset += 3;
            let last_block = header & 1 != 0;
            let block_type = (header >> 1) & 0x03;
            let block_size = (header >> 3) as usize;
            if block_type == 0x03 {
                return (frames, Some(start));
            }
            let payload_bytes = if block_type == 0x01 { 1 } else { block_size };
            if buffer.len() - offset < payload_bytes {
                return (frames, Some(start));
            }
            offset += payload_bytes;
            if last_block {
                break;
            }
        }
        if checksum {
            if buffer.len() - offset < 4 {
                return (frames, Some(start));
            }
            offset += 4;
        }
        frames.push((start, offset));
    }
    (frames, None)
}

/// 解压 DSH 会话 `.zstd`（多帧拼接，丢弃残缺尾帧）。无 `zstd` 命令时返回 `None`。
pub fn decode_dsh_zstd(bytes: &[u8]) -> Option<Vec<u8>> {
    let (frames, _) = scan_zstd_frames(bytes);
    if frames.is_empty() {
        return None;
    }
    let mut joined = Vec::new();
    for (start, end) in &frames {
        joined.extend_from_slice(&bytes[*start..*end]);
    }
    let mut child = std::process::Command::new("zstd")
        .args(["-d", "-c", "-q"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.as_mut()?.write_all(&joined).ok()?;
    drop(child.stdin.take());
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(out.stdout)
}

/// 纯函数：解析 DSH 会话 JSONL 文本（`assistant/message` + `compaction/summary`）。
pub fn parse_dsh_usage(
    text: &str,
    tool: &str,
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        let data = event.get("data");
        let ts_ms = event
            .get("time")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .map(|t| t as u64)
            .unwrap_or(0);
        let (dedup_id, provider, model, usage) = match kind {
            "assistant/message" => {
                let message = data.and_then(|d| d.get("message"));
                let id = message.and_then(|m| m.get("id")).and_then(Value::as_str);
                let source = message.and_then(|m| m.get("source"));
                let provider = source.and_then(|s| s.get("provider")).and_then(Value::as_str);
                let model = source.and_then(|s| s.get("model")).and_then(Value::as_str);
                (
                    id.map(|s| format!("msg:{s}")),
                    provider,
                    model,
                    data.and_then(|d| d.get("usage")),
                )
            }
            "compaction/summary" => {
                let id = data.and_then(|d| d.get("compactionId")).and_then(Value::as_str);
                let provider = data.and_then(|d| d.get("provider")).and_then(Value::as_str);
                let model = data.and_then(|d| d.get("model")).and_then(Value::as_str);
                (
                    id.map(|s| format!("compact:{s}")),
                    provider,
                    model,
                    data.and_then(|d| d.get("usage")),
                )
            }
            _ => continue,
        };
        let Some(usage) = usage.filter(|u| u.is_object()) else {
            continue;
        };
        if let Some(id) = dedup_id {
            if !seen.insert(id) {
                continue;
            }
        }
        let _ = provider;
        let input = num(Some(usage), "inputTokens");
        let output = num(Some(usage), "outputTokens");
        let cache_read = num(Some(usage), "cacheReadTokens");
        let cache_write = num(Some(usage), "cacheWriteTokens");
        if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
            continue;
        }
        let model = model.filter(|s| !s.is_empty()).unwrap_or("unknown");
        push_request(
            &mut by_model,
            &mut details,
            &mut daily,
            tool,
            model,
            ts_ms,
            input,
            output,
            cache_read,
        );
    }
    finish(by_model, details, daily)
}

/// 扫描 DSH 会话用量（`$DSH_HOME/sessions/*/*/session.v4.jsonl[.zstd]`）。
pub fn scan_dsh_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let root = std::env::var_os("DSH_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".dsh"))
        .join("sessions");
    if !root.is_dir() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut files = Vec::new();
    collect_dsh_logs(&root, 0, &mut files);
    let mut stats: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    for file in files {
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        let text = if file.extension().and_then(|e| e.to_str()) == Some("zstd") {
            let Some(decoded) = decode_dsh_zstd(&bytes) else {
                continue;
            };
            String::from_utf8_lossy(&decoded).into_owned()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let (s, d, dl) = parse_dsh_usage(&text, "dsh");
        for st in s {
            let e = stats.entry(st.model.clone()).or_insert_with(|| ModelStats {
                model: st.model.clone(),
                ..Default::default()
            });
            e.requests += st.requests;
            e.input_tokens += st.input_tokens;
            e.output_tokens += st.output_tokens;
            e.cache_read_tokens += st.cache_read_tokens;
        }
        details.extend(d);
        for d in dl {
            let e = daily.entry(d.date.clone()).or_insert_with(|| DailyCount {
                date: d.date.clone(),
                ..Default::default()
            });
            e.requests += d.requests;
            e.input_tokens += d.input_tokens;
            e.output_tokens += d.output_tokens;
        }
    }
    finish(stats, details, daily)
}

fn collect_dsh_logs(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dsh_logs(&path, depth + 1, out);
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with("session.v4.jsonl") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_qoder_usage_and_dedups_blocks() {
        let text = [
            r#"{"type":"assistant","timestamp":"2026-05-01T10:00:00Z","message":{"id":"m1","model":"qwen3-coder","usage":{"input_tokens":1000,"output_tokens":100,"cache_read_input_tokens":800,"cache_creation_input_tokens":50}}}"#,
            // 同一 message.id 的第二个内容块：保留较大计数，不重复计入。
            r#"{"type":"assistant","timestamp":"2026-05-01T10:00:00Z","message":{"id":"m1","model":"qwen3-coder","usage":{"input_tokens":1200,"output_tokens":120,"cache_read_input_tokens":900,"cache_creation_input_tokens":50}}}"#,
            // 自定义供应商前缀被剥离。
            r#"{"type":"assistant","customProviderId":"cp1","timestamp":"2026-05-01T11:00:00Z","message":{"id":"m2","model":"cp1/glm-5","usage":{"input_tokens":500,"output_tokens":50}}}"#,
            // 错误消息与无用量记录被跳过。
            r#"{"type":"assistant","isApiErrorMessage":true,"timestamp":"2026-05-01T12:00:00Z","message":{"id":"m3","usage":{"input_tokens":10,"output_tokens":1}}}"#,
            r#"{"type":"user","timestamp":"2026-05-01T12:00:00Z","message":{"role":"user"}}"#,
        ]
        .join("\n");
        let (stats, details, daily) = parse_qoder_usage(&text, "qoder");
        assert_eq!(details.len(), 2);
        let qwen = stats.iter().find(|s| s.model == "qwen3-coder").expect("qwen");
        assert_eq!(qwen.requests, 1);
        assert_eq!(qwen.input_tokens, 1200 - 900 - 50);
        assert_eq!(qwen.output_tokens, 120);
        assert_eq!(qwen.cache_read_tokens, 900);
        assert!(stats.iter().any(|s| s.model == "glm-5"));
        assert_eq!(daily.len(), 1);
        assert_eq!(daily[0].requests, 2);
    }

    #[test]
    fn parses_zcode_usage_rows_skips_running() {
        let rows: Vec<Value> = serde_json::from_str(
            r#"[
              {"id":"r1","model_id":"z-model","input_tokens":2000,"output_tokens":300,"cache_read_input_tokens":1500,"cache_creation_input_tokens":100,"status":"completed","started_at":1777600000000},
              {"id":"r2","model_id":"z-model","input_tokens":10,"output_tokens":1,"status":"running","started_at":1777600001000},
              {"id":"r1","model_id":"z-model","input_tokens":2000,"output_tokens":300,"cache_read_input_tokens":1500,"cache_creation_input_tokens":100,"status":"completed","started_at":1777600000000}
            ]"#,
        )
        .unwrap();
        let (stats, details, _daily) = parse_zcode_usage_rows(&rows);
        assert_eq!(details.len(), 1);
        assert_eq!(stats[0].input_tokens, 2000 - 1500 - 100);
        assert_eq!(stats[0].output_tokens, 300);
        assert_eq!(stats[0].cache_read_tokens, 1500);
    }

    #[test]
    fn parses_dsh_usage_assistant_and_compaction() {
        let text = [
            r#"{"type":"request/header","time":1777600000000,"data":{"header":{"config":{"provider":"deepseek-account","model":"deepseek-flash","reasoningEffort":"high"}}}}"#,
            r#"{"type":"assistant/message","time":1777600001000,"data":{"message":{"id":"m1","source":{"kind":"model","provider":"deepseek-account","model":"deepseek-flash"}},"usage":{"inputTokens":1895,"outputTokens":561,"cacheReadTokens":8704,"cacheWriteTokens":10}}}"#,
            r#"{"type":"compaction/summary","time":1777600002000,"data":{"compactionId":"c1","provider":"deepseek-account","model":"deepseek-flash","usage":{"inputTokens":100,"outputTokens":20,"cacheReadTokens":0}}}"#,
            // 重复事件被去重。
            r#"{"type":"assistant/message","time":1777600001000,"data":{"message":{"id":"m1","source":{"model":"deepseek-flash"}},"usage":{"inputTokens":1895,"outputTokens":561,"cacheReadTokens":8704}}}"#,
        ]
        .join("\n");
        let (stats, details, daily) = parse_dsh_usage(&text, "dsh");
        assert_eq!(details.len(), 2);
        let flash = stats.iter().find(|s| s.model == "deepseek-flash").expect("flash");
        assert_eq!(flash.requests, 2);
        assert_eq!(flash.input_tokens, 1895 + 100);
        assert_eq!(flash.output_tokens, 561 + 20);
        assert_eq!(flash.cache_read_tokens, 8704);
        assert_eq!(daily.len(), 1);
    }

    #[test]
    fn scans_zstd_frames_and_ignores_partial_tail() {
        // 两个完整的极小 zstd 帧（magic + descriptor + 单块）+ 一个残缺帧。
        let frame = [0x28u8, 0xB5, 0x2F, 0xFD, 0x20, 0x00, 0x01, 0x00, 0x00];
        let mut buf = Vec::new();
        buf.extend_from_slice(&frame);
        buf.extend_from_slice(&frame);
        buf.extend_from_slice(&[0x28, 0xB5, 0x2F]);
        let (frames, partial) = scan_zstd_frames(&buf);
        assert_eq!(frames.len(), 2);
        assert_eq!(partial, Some(frame.len() * 2));
        let (empty, partial2) = scan_zstd_frames(&[]);
        assert!(empty.is_empty());
        assert_eq!(partial2, None);
    }
}
