//! WorkBuddy 账号的套餐与积分（只读，经 WBIPC 本地 IPC 通道）。
//!
//! 对照 cc-switch `services/workbuddy_account/quota.rs`：
//! - 发现文件 `~/.workbuddy/wbipc/endpoint.json`（`{endpoint, ticket}`）；
//! - `endpoint` 是 unix socket，按行分隔的 JSON 帧；握手是双向 HMAC-SHA256 证明；
//! - `broker/GetPipe` 拿 `wb.request` 通道，经 `http.fetch` 让 WorkBuddy 用当前登录身份
//!   POST 只读接口：`/billing/meter/get-user-resource-summary`（个人）或
//!   `/v2/billing/meter/get-enterprise-user-usage`（企业号）；套餐明细接口补到期时间。
//!
//! 规矩：不读 token/keyblob，不调用写操作/登出/续期接口，`ticket` 不进日志。
//! Windows 的命名管道端点未实现（返回失败提示）。

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::codebuddy::{
    now_ms, package_detail_requests, parse_enterprise, parse_package_expiries, parse_personal,
    ParseOutcome, WorkBuddyCreditExpiry,
};

const PROTOCOL: u32 = 1;
const PIPE: &str = "wb.request";
const METHOD: &str = "http.fetch";
const SUMMARY_PATH: &str = "/billing/meter/get-user-resource-summary";
const ENTERPRISE_USAGE_PATH: &str = "/v2/billing/meter/get-enterprise-user-usage";
const SESSION_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FRAME: usize = 1024 * 1024;
/// 缓存有效期（手动刷新除外）。
pub const QUOTA_CACHE_TTL_MS: i64 = 5 * 60 * 1000;

/// 一次查询的结果（同 cc-switch `WorkBuddyQuota`）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbuddyQuota {
    /// valid | not_running | not_signed_in | failed
    pub credential_status: String,
    pub success: bool,
    pub plan_name: Option<String>,
    pub is_paid: bool,
    pub enterprise: bool,
    pub unlimited: bool,
    pub total: f64,
    pub remaining: f64,
    pub used: f64,
    pub expiries: Option<Vec<WorkBuddyCreditExpiry>>,
    pub error: Option<String>,
    pub queried_at: Option<i64>,
}

impl WorkbuddyQuota {
    fn failed(status: &str, message: impl Into<String>) -> Self {
        Self {
            credential_status: status.to_string(),
            success: false,
            plan_name: None,
            is_paid: false,
            enterprise: false,
            unlimited: false,
            total: 0.0,
            remaining: 0.0,
            used: 0.0,
            expiries: None,
            error: Some(message.into()),
            queried_at: Some(now_ms()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Discovery {
    endpoint: String,
    ticket: String,
}

#[derive(Debug, PartialEq)]
enum FetchError {
    NotRunning,
    NotSignedIn,
    Failed(String),
}

/// WBIPC 发现文件路径（`~/.workbuddy/wbipc/endpoint.json`，国际版 `~/.workbuddy-ai` 兜底）。
pub fn workbuddy_discovery_path(home: &Path) -> PathBuf {
    let primary = home.join(".workbuddy").join("wbipc").join("endpoint.json");
    if primary.is_file() {
        return primary;
    }
    let intl = home
        .join(".workbuddy-ai")
        .join("wbipc")
        .join("endpoint.json");
    if intl.is_file() {
        return intl;
    }
    primary
}

fn read_discovery(path: &Path) -> Result<Discovery, FetchError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(FetchError::NotRunning)
        }
        Err(error) => {
            return Err(FetchError::Failed(format!(
                "读不了 WBIPC 发现文件: {error}"
            )))
        }
    };
    let doc: Value = serde_json::from_slice(&bytes)
        .map_err(|_| FetchError::Failed("WBIPC 发现文件格式不对".into()))?;
    let text = |key: &str| {
        doc.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    match (text("endpoint"), text("ticket")) {
        (Some(endpoint), Some(ticket)) => Ok(Discovery { endpoint, ticket }),
        _ => Err(FetchError::NotRunning),
    }
}

/// ticket 的 sha256 前 8 字节（十六进制），握手时随 hello 发送。
pub fn ticket_id(ticket: &str) -> String {
    Sha256::digest(ticket.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 握手证明：HMAC-SHA256(ticket, 长度前缀拼接的 [域, 协议版本, 端点, 客户端 nonce, 服务端 nonce])。
pub fn proof_mac(
    ticket: &str,
    server: bool,
    endpoint: &str,
    client_nonce: &str,
    server_nonce: &str,
) -> Vec<u8> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(ticket.as_bytes()).expect("HMAC accepts any key length");
    let protocol = PROTOCOL.to_string();
    let domain = if server { "wbipc-s" } else { "wbipc-c" };
    for part in [
        domain,
        protocol.as_str(),
        endpoint,
        client_nonce,
        server_nonce,
    ] {
        mac.update(&(part.len() as u32).to_be_bytes());
        mac.update(part.as_bytes());
    }
    mac.finalize().into_bytes().to_vec()
}

/// 随机 nonce（`/dev/urandom`，失败回退时间戳混合）。
fn client_nonce() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = file.read_exact(&mut bytes);
    } else {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes = t.to_le_bytes();
    }
    URL_SAFE_NO_PAD.encode(bytes)
}

fn send(stream: &mut impl Write, frame: &Value) -> Result<(), FetchError> {
    let mut line =
        serde_json::to_vec(frame).map_err(|error| FetchError::Failed(error.to_string()))?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .and_then(|_| stream.flush())
        .map_err(|error| FetchError::Failed(format!("写 WorkBuddy 本地接口失败: {error}")))
}

fn recv(reader: &mut impl BufRead) -> Result<Value, FetchError> {
    loop {
        let mut line = Vec::new();
        let read = reader
            .read_until(b'\n', &mut line)
            .map_err(|error| FetchError::Failed(format!("读 WorkBuddy 本地接口失败: {error}")))?;
        if read == 0 {
            return Err(FetchError::Failed("WorkBuddy 本地接口断开了".into()));
        }
        if line.last() != Some(&b'\n') {
            return Err(FetchError::Failed(if line.len() > MAX_FRAME {
                "WorkBuddy 本地接口的回包太大".into()
            } else {
                "WorkBuddy 本地接口断开了".into()
            }));
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        return serde_json::from_slice(&line)
            .map_err(|_| FetchError::Failed("WorkBuddy 本地接口回了看不懂的数据".into()));
    }
}

fn response(reader: &mut impl BufRead, id: u64) -> Result<Value, FetchError> {
    loop {
        let frame = recv(reader)?;
        if frame.get("id").and_then(Value::as_u64) != Some(id) {
            continue;
        }
        if let Some(error) = frame.get("error") {
            let code = error.get("code").and_then(Value::as_str).unwrap_or("");
            return Err(match code {
                "E_NOT_CONNECTED" => FetchError::NotSignedIn,
                _ => FetchError::Failed(format!(
                    "WorkBuddy 本地接口拒绝了请求（{}）",
                    if code.is_empty() { "unknown" } else { code }
                )),
            });
        }
        return Ok(frame.get("result").cloned().unwrap_or(Value::Null));
    }
}

fn fetch_body(
    writer: &mut impl Write,
    reader: &mut impl BufRead,
    channel: &str,
    id: u64,
    path: &str,
    body: Value,
) -> Result<String, FetchError> {
    let body = serde_json::to_vec(&body).map_err(|error| FetchError::Failed(error.to_string()))?;
    send(
        writer,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": format!("{channel}/{METHOD}"),
            "mode": "call",
            "params": {
                "method": "POST",
                "path": path,
                "headers": {
                    "content-type": "application/json",
                    "accept": "application/json",
                },
                "body_b64": STANDARD.encode(body),
            },
        }),
    )?;
    let result = response(reader, id)?;
    let status = result.get("status").and_then(Value::as_u64).unwrap_or(0);
    if status == 401 || status == 403 {
        return Err(FetchError::NotSignedIn);
    }
    if !(200..300).contains(&status) {
        return Err(FetchError::Failed(format!("额度接口返回 HTTP {status}")));
    }
    result
        .get("body_b64")
        .and_then(Value::as_str)
        .and_then(|body| STANDARD.decode(body).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .ok_or_else(|| FetchError::Failed("额度接口回包为空".into()))
}

/// 一次 WBIPC 会话：握手 → GetPipe → 额度查询 → 套餐明细（个人号）。
#[cfg(unix)]
fn session(
    stream: std::os::unix::net::UnixStream,
    discovery: &Discovery,
    enterprise: bool,
    now: i64,
) -> Result<WorkbuddyQuota, FetchError> {
    let _ = stream.set_read_timeout(Some(SESSION_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SESSION_TIMEOUT));
    let mut writer = stream
        .try_clone()
        .map_err(|error| FetchError::Failed(format!("WorkBuddy 本地接口失败: {error}")))?;
    let mut reader = BufReader::new(stream);
    let endpoint = discovery.endpoint.as_str();
    let ticket = discovery.ticket.as_str();

    let nonce = client_nonce();
    send(
        &mut writer,
        &json!({
            "type": "session_hello",
            "protocol_min": PROTOCOL,
            "protocol_max": PROTOCOL,
            "client_nonce": nonce,
            "ticket_id": ticket_id(ticket),
            "client": {
                "kind": "external",
                "id": "ns-switch",
                "version": env!("CARGO_PKG_VERSION"),
            },
        }),
    )?;

    let challenge = recv(&mut reader)?;
    match challenge.get("type").and_then(Value::as_str) {
        Some("session_challenge") => {}
        Some("session_hello_error") => {
            let code = challenge
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("rejected");
            return Err(FetchError::Failed(format!(
                "WorkBuddy 本地接口拒绝了握手（{code}）"
            )));
        }
        _ => return Err(FetchError::Failed("WorkBuddy 本地接口握手异常".into())),
    }
    let server_nonce = challenge
        .get("server_nonce")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| FetchError::Failed("WorkBuddy 本地接口握手异常".into()))?
        .to_string();
    // 对面先证明自己也持有 ticket；证明不了就可能是被抢占的端点，什么都不再发。
    let server_proof = challenge
        .get("server_proof")
        .and_then(Value::as_str)
        .and_then(|proof| URL_SAFE_NO_PAD.decode(proof).ok())
        .unwrap_or_default();
    let expected = proof_mac(ticket, true, endpoint, &nonce, &server_nonce);
    if server_proof.len() != expected.len()
        || server_proof
            .iter()
            .zip(expected.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            != 0
    {
        return Err(FetchError::Failed(
            "WorkBuddy 本地接口没能证明自己，已停止".into(),
        ));
    }
    let client_proof = URL_SAFE_NO_PAD.encode(proof_mac(
        ticket, false, endpoint, &nonce, &server_nonce,
    ));
    send(
        &mut writer,
        &json!({ "type": "session_prove", "client_proof": client_proof }),
    )?;
    let ack = recv(&mut reader)?;
    if ack.get("type").and_then(Value::as_str) != Some("session_hello_ack") {
        return Err(FetchError::Failed("WorkBuddy 本地接口握手被拒绝".into()));
    }

    send(
        &mut writer,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "broker/GetPipe",
            "params": { "pipe": PIPE },
        }),
    )?;
    let pipe = response(&mut reader, 1)?;
    let channel = pipe
        .get("channel")
        .and_then(Value::as_str)
        .ok_or_else(|| FetchError::Failed("WorkBuddy 本地接口没有可用的请求通道".into()))?
        .to_string();
    let has_method = pipe
        .get("methods")
        .and_then(Value::as_array)
        .is_some_and(|methods| methods.iter().any(|method| method == METHOD));
    if !has_method {
        return Err(FetchError::NotSignedIn);
    }

    let build = |credits: crate::codebuddy::Credits| WorkbuddyQuota {
        credential_status: "valid".to_string(),
        success: true,
        plan_name: credits.plan_name,
        is_paid: credits.is_paid,
        enterprise: credits.enterprise,
        unlimited: credits.unlimited,
        total: credits.total,
        remaining: credits.remaining,
        used: credits.used,
        expiries: credits.expiries,
        error: None,
        queried_at: Some(now),
    };

    if enterprise {
        let body = fetch_body(&mut writer, &mut reader, &channel, 2, ENTERPRISE_USAGE_PATH, json!({}))?;
        return match parse_enterprise(&body, now) {
            ParseOutcome::Ok(credits) => Ok(build(credits)),
            ParseOutcome::Rejected(message) => Err(FetchError::Failed(message)),
        };
    }
    let summary = fetch_body(&mut writer, &mut reader, &channel, 2, SUMMARY_PATH, json!({}))?;
    let mut quota = match parse_personal(&summary) {
        ParseOutcome::Ok(credits) => build(credits),
        ParseOutcome::Rejected(message) => return Err(FetchError::Failed(message)),
    };
    // 套餐明细只用来补到期时间：查不到就只显示总量，不算这次失败。
    let today = crate::session::date_str(now as u64);
    let requests = package_detail_requests(&summary, &today);
    let mut bodies = Vec::new();
    for (id, (path, body)) in (3u64..).zip(requests) {
        match fetch_body(&mut writer, &mut reader, &channel, id, path, body) {
            Ok(body) => bodies.push(body),
            Err(_) => {
                bodies.clear();
                break;
            }
        }
    }
    if !bodies.is_empty() {
        quota.expiries = parse_package_expiries(&bodies, &summary, now).ok();
    }
    Ok(quota)
}

#[cfg(not(unix))]
fn session(
    _stream: (),
    _discovery: &Discovery,
    _enterprise: bool,
    _now: i64,
) -> Result<WorkbuddyQuota, FetchError> {
    Err(FetchError::Failed(
        "Windows 的 WBIPC 命名管道端点暂未支持".into(),
    ))
}

#[cfg(unix)]
fn fetch_summary(discovery: &Path, enterprise: bool) -> Result<WorkbuddyQuota, FetchError> {
    let discovery = read_discovery(discovery)?;
    if !Path::new(&discovery.endpoint).is_absolute() {
        return Err(FetchError::Failed("WBIPC 端点不是绝对路径".into()));
    }
    let stream = std::os::unix::net::UnixStream::connect(&discovery.endpoint).map_err(|error| {
        match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                FetchError::NotRunning
            }
            _ => FetchError::Failed(format!("连不上 WorkBuddy 本地接口: {error}")),
        }
    })?;
    session(stream, &discovery, enterprise, now_ms())
}

#[cfg(not(unix))]
fn fetch_summary(discovery: &Path, _enterprise: bool) -> Result<WorkbuddyQuota, FetchError> {
    let _ = read_discovery(discovery)?;
    Err(FetchError::Failed(
        "Windows 的 WBIPC 命名管道端点暂未支持".into(),
    ))
}

/// 只读查询 WorkBuddy 当前登录账号的套餐与积分（需 WorkBuddy 正在运行）。
pub fn query_workbuddy_quota(home: &Path, enterprise: bool) -> WorkbuddyQuota {
    let discovery = workbuddy_discovery_path(home);
    match fetch_summary(&discovery, enterprise) {
        Ok(quota) => quota,
        Err(FetchError::NotRunning) => WorkbuddyQuota::failed(
            "not_running",
            "WorkBuddy 未在运行（额度只能经它本地的 WBIPC 通道查询）",
        ),
        Err(FetchError::NotSignedIn) => {
            WorkbuddyQuota::failed("not_signed_in", "WorkBuddy 当前未登录")
        }
        Err(FetchError::Failed(message)) => WorkbuddyQuota::failed("failed", message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_id_is_sha256_prefix() {
        let id = ticket_id("hello");
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(id, ticket_id("hello"));
    }

    #[test]
    fn proof_mac_is_domain_separated() {
        let client = proof_mac("ticket", false, "/tmp/sock", "cn", "sn");
        let server = proof_mac("ticket", true, "/tmp/sock", "cn", "sn");
        assert_ne!(client, server);
        assert_eq!(client.len(), 32);
        // 换端点/换 nonce 都会变。
        assert_ne!(client, proof_mac("ticket", false, "/tmp/other", "cn", "sn"));
        assert_ne!(client, proof_mac("ticket", false, "/tmp/sock", "cn", "sn2"));
    }

    #[test]
    fn reads_discovery_and_reports_not_running() {
        let dir = std::env::temp_dir().join(format!("wbipc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("endpoint.json");
        assert!(matches!(read_discovery(&path), Err(FetchError::NotRunning)));
        std::fs::write(&path, r#"{"endpoint":"/tmp/wbipc.sock","ticket":"abc"}"#).unwrap();
        let d = read_discovery(&path).unwrap();
        assert_eq!(d.endpoint, "/tmp/wbipc.sock");
        assert_eq!(d.ticket, "abc");
        std::fs::write(&path, r#"{"endpoint":""}"#).unwrap();
        assert!(matches!(read_discovery(&path), Err(FetchError::NotRunning)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_endpoint_reports_not_running() {
        let dir = std::env::temp_dir().join(format!("wbipc-none-{}", std::process::id()));
        let quota = query_workbuddy_quota(&dir, false);
        assert!(!quota.success);
        assert_eq!(quota.credential_status, "not_running");
        assert!(quota.error.is_some());
    }
}
