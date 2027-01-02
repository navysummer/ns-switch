//! xAI Grok 官方订阅配额查询（对齐 cc-switch `src-tauri/src/services/subscription_grok.rs`）。
//!
//! 读取 Grok CLI 的 OAuth 凭据（`~/.grok/auth.json`，`GROK_HOME` 可覆盖），调用
//! grok.com 的 gRPC-web billing 端点（`GetGrokCreditsConfig`），对响应做通用
//! protobuf 扫描，按字段路径启发式提取已用百分比与重置时间。

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::Usage;

const GROK_BILLING_ENDPOINT: &str =
    "https://grok.com/grok_api_v2.GrokBuildBilling/GetGrokCreditsConfig";
const OIDC_SCOPE_PREFIX: &str = "https://auth.x.ai::";
const LEGACY_SESSION_SCOPE: &str = "https://accounts.x.ai/sign-in";

/// Grok auth.json 路径（`~/.grok/auth.json`，`GROK_HOME` 覆盖）。
pub fn grok_auth_path() -> PathBuf {
    let dir = std::env::var_os("GROK_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".grok")
        });
    dir.join("auth.json")
}

/// 解析 Grok auth.json（顶层是 scope → 条目的 map）：优先 SuperGrok 的 OIDC 条目，
/// 回退 legacy session 条目；`key`（或 `access_token`）即 Bearer token。
pub fn parse_grok_auth_json(content: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(content).ok()?;
    let obj = v.as_object()?;
    let pick = |val: &serde_json::Value| -> Option<String> {
        val.get("key")
            .and_then(|k| k.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                val.get("access_token")
                    .and_then(|k| k.as_str())
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string)
    };
    let mut oidc: Vec<(&String, &serde_json::Value)> = obj
        .iter()
        .filter(|(k, _)| k.starts_with(OIDC_SCOPE_PREFIX))
        .collect();
    oidc.sort_by(|a, b| a.0.cmp(b.0));
    for (_, entry) in oidc {
        if let Some(t) = pick(entry) {
            return Some(t);
        }
    }
    obj.get(LEGACY_SESSION_SCOPE).and_then(pick)
}

/// 读取本机 Grok CLI 的 OAuth token。
pub fn read_grok_token() -> Option<String> {
    let text = std::fs::read_to_string(grok_auth_path()).ok()?;
    parse_grok_auth_json(&text)
}

/// 解析出的 Grok 账单快照。
#[derive(Debug, Clone, PartialEq)]
pub struct GrokQuota {
    /// 已用百分比（0-100）。
    pub used_percent: f64,
    /// 重置时间（Unix 秒）。
    pub resets_at: Option<i64>,
}

#[derive(Default)]
struct ProtoScan {
    varints: Vec<(Vec<u64>, u64)>,
    fixed32: Vec<(Vec<u64>, f32, usize)>,
}

fn read_varint(bytes: &[u8], mut i: usize) -> Option<(u64, usize)> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    loop {
        let b = *bytes.get(i)?;
        i += 1;
        result |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some((result, i));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

fn scan_protobuf(
    bytes: &[u8],
    depth: usize,
    path: &[u64],
    next_order: &mut usize,
    scan: &mut ProtoScan,
) {
    let mut index = 0usize;
    while index < bytes.len() {
        let field_start = index;
        let Some((tag, after_tag)) = read_varint(bytes, index) else {
            return;
        };
        index = after_tag;
        let field_number = tag >> 3;
        let wire_type = tag & 0x07;
        if field_number == 0 {
            index = field_start + 1;
            continue;
        }
        let mut field_path = path.to_vec();
        field_path.push(field_number);
        match wire_type {
            0 => {
                let Some((value, after)) = read_varint(bytes, index) else {
                    return;
                };
                scan.varints.push((field_path, value));
                index = after;
            }
            1 => {
                if index + 8 > bytes.len() {
                    return;
                }
                index += 8;
            }
            2 => {
                let Some((len, after_len)) = read_varint(bytes, index) else {
                    return;
                };
                let length = len as usize;
                index = after_len;
                if index + length > bytes.len() {
                    return;
                }
                let end = index + length;
                if depth < 4 {
                    scan_protobuf(
                        &bytes[index..end],
                        depth + 1,
                        &field_path,
                        next_order,
                        scan,
                    );
                }
                index = end;
            }
            5 => {
                if index + 4 > bytes.len() {
                    return;
                }
                let bits = u32::from_le_bytes([
                    bytes[index],
                    bytes[index + 1],
                    bytes[index + 2],
                    bytes[index + 3],
                ]);
                scan.fixed32
                    .push((field_path, f32::from_bits(bits), *next_order));
                *next_order += 1;
                index += 4;
            }
            _ => index = field_start + 1,
        }
    }
}

/// 拆出 gRPC-web data 帧（flags 高位 0x80 的 trailer 帧跳过）。
pub fn grpc_web_data_frames(data: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut index = 0;
    while index < data.len() {
        if index + 5 > data.len() {
            return Vec::new();
        }
        let flags = data[index];
        let length = u32::from_be_bytes([
            data[index + 1],
            data[index + 2],
            data[index + 3],
            data[index + 4],
        ]) as usize;
        let start = index + 5;
        let end = start + length;
        if end > data.len() {
            return Vec::new();
        }
        if flags & 0x80 == 0 {
            frames.push(&data[start..end]);
        }
        index = end;
    }
    frames
}

fn looks_like_protobuf_payload(data: &[u8]) -> bool {
    match data.first() {
        Some(&first) => {
            let field_number = first >> 3;
            let wire_type = first & 0x07;
            field_number > 0 && matches!(wire_type, 0 | 1 | 2 | 5)
        }
        None => false,
    }
}

/// 从 trailer 帧（flags & 0x80）解析 `grpc-status` / `grpc-message` 等字段。
pub fn grpc_web_trailer_fields(data: &[u8]) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    let mut index = 0;
    while index + 5 <= data.len() {
        let flags = data[index];
        let length = u32::from_be_bytes([
            data[index + 1],
            data[index + 2],
            data[index + 3],
            data[index + 4],
        ]) as usize;
        let start = index + 5;
        let end = start + length;
        if end > data.len() {
            break;
        }
        if flags & 0x80 != 0 {
            if let Ok(text) = std::str::from_utf8(&data[start..end]) {
                for line in text.lines().filter(|l| !l.is_empty()) {
                    if let Some((key, value)) = line.split_once(':') {
                        fields.insert(key.trim().to_lowercase(), percent_decode(value.trim()));
                    }
                }
            }
        }
        index = end;
    }
    fields
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 从响应体提取已用百分比与重置时间。
///
/// 启发式：
/// - 百分比：wire-type 5 (float) 中路径末段为 1、值域 [0,100] 的字段，取路径最浅、出现最早者；
/// - 重置时间：varint 落在合理 Unix 秒区间且晚于当前时刻，优先路径 `[1,5,1]`，否则取最近的未来时间；
/// - 零用量特判：proto3 省略 0 值 percent 时，若存在重置时间与用量周期标记（`[1,6,*]` 或
///   `[1,8,1]` = 1/2），按 0% 处理。
pub fn parse_billing_payload(data: &[u8], now_secs: i64) -> Result<GrokQuota, String> {
    let mut payloads = grpc_web_data_frames(data);
    if payloads.is_empty() && looks_like_protobuf_payload(data) {
        payloads = vec![data];
    }
    if payloads.is_empty() {
        return Err("Grok billing response contained no protobuf payload".to_string());
    }
    let mut scan = ProtoScan::default();
    for payload in payloads {
        let mut order = 0usize;
        scan_protobuf(payload, 0, &[], &mut order, &mut scan);
    }
    let parsed_percent = scan
        .fixed32
        .iter()
        .filter(|(path, value, _)| {
            path.last() == Some(&1) && value.is_finite() && *value >= 0.0 && *value <= 100.0
        })
        .min_by_key(|(path, _, order)| (path.len(), *order))
        .map(|(_, value, _)| f64::from(*value));
    let reset_candidates: Vec<(&[u64], i64)> = scan
        .varints
        .iter()
        .filter(|(_, value)| (1_700_000_000..=2_100_000_000).contains(value))
        .map(|(path, value)| (path.as_slice(), *value as i64))
        .filter(|(_, ts)| *ts > now_secs)
        .collect();
    let reset = reset_candidates
        .iter()
        .filter(|(path, _)| *path == [1, 5, 1])
        .map(|(_, ts)| *ts)
        .min()
        .or_else(|| reset_candidates.iter().map(|(_, ts)| *ts).min());
    let has_usage_period = scan.varints.iter().any(|(path, value)| {
        path.starts_with(&[1, 6]) || (path.as_slice() == [1, 8, 1] && (*value == 1 || *value == 2))
    });
    let no_usage_yet =
        parsed_percent.is_none() && scan.fixed32.is_empty() && reset.is_some() && has_usage_period;
    let used_percent = match parsed_percent.or(if no_usage_yet { Some(0.0) } else { None }) {
        Some(p) => p,
        None => return Err("Could not locate usage percent in Grok billing response".to_string()),
    };
    Ok(GrokQuota {
        used_percent,
        resets_at: reset,
    })
}

/// gRPC 状态错误转可读提示（认证失败给出重新登录提示）。
pub fn grpc_status_message(status: i64, message: &str) -> String {
    if status == 16
        || (status == 7
            && (message.to_lowercase().contains("unauthenticated")
                || message.to_lowercase().contains("bad-credentials")
                || message.to_lowercase().contains("invalid")
                || message.to_lowercase().contains("expired")))
    {
        format!("Grok 凭据无效或已过期，请重新执行 `grok login`（grpc-status {status}: {message}）")
    } else {
        format!("Grok 配额查询失败（grpc-status {status}: {message}）")
    }
}

/// 查询 Grok 官方订阅配额（POST 空 gRPC-web 帧）。
pub fn query_grok_quota(token: &str) -> Result<GrokQuota, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "ns-grok-quota-{}-{stamp}",
        std::process::id()
    ));
    let req_path = base.with_extension("req");
    let hdr_path = base.with_extension("hdr");
    let body_path = base.with_extension("body");
    // gRPC-web 空消息帧：flags=0 + 4 字节长度 0。
    if std::fs::write(&req_path, [0u8; 5]).is_err() {
        return Err("无法写入临时请求文件".into());
    }
    let auth = format!("Authorization: Bearer {token}");
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "12",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/grpc-web+proto",
            "-H",
            "X-Grpc-Web: 1",
            "-H",
            &auth,
            "-H",
            "Origin: https://grok.com",
            "-H",
            "Referer: https://grok.com/",
            "-D",
        ])
        .arg(&hdr_path)
        .arg("-o")
        .arg(&body_path)
        .arg("--data-binary")
        .arg(format!("@{}", req_path.display()))
        .arg(GROK_BILLING_ENDPOINT)
        .output();
    let result = match out {
        Ok(o) if o.status.success() => {
            let headers = std::fs::read_to_string(&hdr_path).unwrap_or_default();
            let mut status: i64 = 0;
            let mut message = String::new();
            for line in headers.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_lowercase();
                    if key == "grpc-status" {
                        status = v.trim().parse().unwrap_or(0);
                    } else if key == "grpc-message" {
                        message = percent_decode(v.trim());
                    }
                }
            }
            let body = std::fs::read(&body_path).unwrap_or_default();
            if status == 0 {
                // trailers-only 响应时状态可能在 body trailer 帧里。
                let trailer = grpc_web_trailer_fields(&body);
                if let Some(s) = trailer.get("grpc-status") {
                    status = s.trim().parse().unwrap_or(0);
                }
                if let Some(m) = trailer.get("grpc-message") {
                    if message.is_empty() {
                        message = m.clone();
                    }
                }
            }
            if status != 0 {
                Err(grpc_status_message(status, &message))
            } else {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                parse_billing_payload(&body, now)
            }
        }
        Ok(o) => Err(format!(
            "curl 失败: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("无法执行 curl: {e}")),
    };
    let _ = std::fs::remove_file(&req_path);
    let _ = std::fs::remove_file(&hdr_path);
    let _ = std::fs::remove_file(&body_path);
    result
}

/// Grok 配额快照 → `Usage`。
pub fn grok_quota_to_usage(q: &GrokQuota, source: &str) -> Usage {
    let used = q.used_percent.clamp(0.0, 100.0);
    Usage {
        total: Some(100.0),
        used: Some(used),
        remaining: Some((100.0 - used).max(0.0)),
        reset_at: q.resets_at,
        unit: "%".into(),
        currency: None,
        source: source.to_string(),
        window_secs: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
        out
    }
    fn tag(field: u64, wire: u64) -> Vec<u8> {
        varint((field << 3) | wire)
    }
    fn len_field(field: u64, payload: &[u8]) -> Vec<u8> {
        let mut out = tag(field, 2);
        out.extend(varint(payload.len() as u64));
        out.extend_from_slice(payload);
        out
    }
    fn varint_field(field: u64, value: u64) -> Vec<u8> {
        let mut out = tag(field, 0);
        out.extend(varint(value));
        out
    }
    fn fixed32_field(field: u64, value: f32) -> Vec<u8> {
        let mut out = tag(field, 5);
        out.extend_from_slice(&value.to_bits().to_le_bytes());
        out
    }
    fn frame(flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![flags];
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parses_grok_auth_prefers_oidc_then_legacy() {
        let json = r#"{
            "https://accounts.x.ai/sign-in": {"key": "legacy-tok"},
            "https://auth.x.ai::client-2": {"key": "oidc-b"},
            "https://auth.x.ai::client-1": {"key": "oidc-a"}
        }"#;
        assert_eq!(parse_grok_auth_json(json).as_deref(), Some("oidc-a"));
        let legacy = r#"{"https://accounts.x.ai/sign-in": {"key": "legacy-tok"}}"#;
        assert_eq!(parse_grok_auth_json(legacy).as_deref(), Some("legacy-tok"));
        let access = r#"{"https://auth.x.ai::c": {"access_token": "at"}}"#;
        assert_eq!(parse_grok_auth_json(access).as_deref(), Some("at"));
        assert!(parse_grok_auth_json("{}").is_none());
        assert!(parse_grok_auth_json("not json").is_none());
    }

    #[test]
    fn parses_billing_frames_percent_and_reset() {
        let now = 1_800_000_000i64;
        let reset_ts = (now + 3600) as u64;
        // 内层：field1 fixed32 42.0；field5 → field1 varint reset_ts
        let mut inner = fixed32_field(1, 42.0);
        inner.extend(len_field(5, &varint_field(1, reset_ts)));
        let outer = len_field(1, &inner);
        let mut body = frame(0, &outer);
        body.extend(frame(0x80, b"grpc-status:0\r\n"));
        let q = parse_billing_payload(&body, now).unwrap();
        assert!((q.used_percent - 42.0).abs() < 0.01);
        assert_eq!(q.resets_at, Some(reset_ts as i64));
    }

    #[test]
    fn parses_billing_zero_usage_and_bare_protobuf() {
        let now = 1_800_000_000i64;
        let reset_ts = (now + 7200) as u64;
        let mut inner = len_field(5, &varint_field(1, reset_ts));
        inner.extend(len_field(8, &varint_field(1, 1))); // 用量周期标记 [1,8,1]=1
        let bare = len_field(1, &inner);
        let q = parse_billing_payload(&bare, now).unwrap();
        assert_eq!(q.used_percent, 0.0);
        assert_eq!(q.resets_at, Some(reset_ts as i64));
        // 无任何用量信息 → 错误
        let empty = frame(0, &[]);
        assert!(parse_billing_payload(&empty, now).is_err());
    }

    #[test]
    fn trailer_fields_and_auth_error_messages() {
        let mut body = frame(0x80, b"grpc-status:16\r\ngrpc-message:token%20expired\r\n");
        body.extend(frame(0x80, b"grpc-status:7\r\ngrpc-message:unauthenticated\r\n"));
        let fields = grpc_web_trailer_fields(&body);
        assert_eq!(fields.get("grpc-status").map(String::as_str), Some("7"));
        assert_eq!(
            fields.get("grpc-message").map(String::as_str),
            Some("unauthenticated")
        );
        assert!(grpc_status_message(16, "").contains("grok login"));
        assert!(grpc_status_message(7, "unauthenticated").contains("grok login"));
        assert!(grpc_status_message(13, "internal").contains("grpc-status 13"));
        let u = grok_quota_to_usage(
            &GrokQuota {
                used_percent: 30.0,
                resets_at: Some(1_800_000_000),
            },
            "Grok 订阅配额（OAuth）",
        );
        assert_eq!(u.total, Some(100.0));
        assert_eq!(u.remaining, Some(70.0));
        assert_eq!(u.unit, "%");
    }
}
