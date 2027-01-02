//! MCP 服务器连通性测试（对齐 cc-switch `services/mcp_connectivity.rs` 核心能力）：
//! 对单个 MCP 服务器发起一次短生命周期握手（initialize → tools/list），
//! 返回已连接（含协议版本与工具数）/ 需要鉴权 / 失败原因。

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::model::{McpServer, McpTransport};

/// 连通性测试结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectivityStatus {
    /// 握手成功。
    Connected {
        protocol: String,
        /// `tools/list` 返回的工具数（未查到为 None）。
        tools: Option<usize>,
    },
    /// 端点可达但要求鉴权（HTTP 401/403）。
    AuthRequired,
    /// 失败及原因。
    Failed(String),
}

impl ConnectivityStatus {
    /// 中文状态标签（用于界面 pill）。
    pub fn label(&self) -> String {
        match self {
            Self::Connected { protocol, tools } => match tools {
                Some(n) => format!("已连接 · {protocol} · {n} 个工具"),
                None => format!("已连接 · {protocol}"),
            },
            Self::AuthRequired => "需要鉴权（401/403）".into(),
            Self::Failed(msg) => format!("失败：{msg}"),
        }
    }

    /// 是否连接成功。
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }
}

fn init_request() -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "ns-switch", "version": env!("CARGO_PKG_VERSION") }
        }
    })
    .to_string()
}

fn initialized_notification() -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    })
    .to_string()
}

fn tools_list_request() -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    })
    .to_string()
}

/// 从 JSON-RPC 响应提取 `result` / `error`。
fn rpc_parts(v: &serde_json::Value) -> (Option<&serde_json::Value>, Option<String>) {
    let result = v.get("result");
    let err = v
        .get("error")
        .and_then(|e| e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str()))
        .map(str::to_string);
    (result, err)
}

/// 解析 initialize 结果里的协议版本。
fn parse_init_protocol(result: &serde_json::Value) -> String {
    result
        .get("protocolVersion")
        .and_then(|p| p.as_str())
        .unwrap_or("未知协议")
        .to_string()
}

/// 解析 tools/list 结果的工具数。
fn parse_tools_count(result: &serde_json::Value) -> Option<usize> {
    result
        .get("tools")
        .and_then(|t| t.as_array())
        .map(|a| a.len())
}

/// stdio 传输：启动子进程，按行发送 JSON-RPC 并读取响应。
fn test_stdio(server: &McpServer, timeout: Duration) -> ConnectivityStatus {
    let Some(cmd) = server.command.as_deref().filter(|c| !c.trim().is_empty()) else {
        return ConnectivityStatus::Failed("缺少启动命令".into());
    };
    let mut command = Command::new(cmd);
    command
        .args(&server.args)
        .envs(&server.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return ConnectivityStatus::Failed(format!("无法启动进程: {e}")),
    };
    let status = {
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let Some(stdout) = stdout else {
            let _ = child.kill();
            return ConnectivityStatus::Failed("无法读取子进程输出".into());
        };
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(l) => {
                        if tx.send(l).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        if let Some(mut stdin) = stdin {
            let _ = writeln!(stdin, "{}", init_request());
            let _ = stdin.flush();
            let _ = writeln!(stdin, "{}", initialized_notification());
            let _ = writeln!(stdin, "{}", tools_list_request());
            let _ = stdin.flush();
            // 保持 stdin 打开直到收到响应或超时。
            let deadline = Instant::now() + timeout;
            let mut protocol: Option<String> = None;
            let mut tools: Option<usize> = None;
            let mut last_err: Option<String> = None;
            let status = loop {
                let now = Instant::now();
                if now >= deadline {
                    break if let Some(p) = protocol {
                        ConnectivityStatus::Connected {
                            protocol: p,
                            tools,
                        }
                    } else {
                        ConnectivityStatus::Failed(
                            last_err.unwrap_or_else(|| "超时（未收到 initialize 响应）".into()),
                        )
                    };
                }
                match rx.recv_timeout(deadline - now) {
                    Ok(line) => {
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                            continue;
                        };
                        let id = v.get("id").and_then(|i| i.as_i64());
                        let (result, err) = rpc_parts(&v);
                        match id {
                            Some(1) => {
                                if let Some(e) = err {
                                    last_err = Some(format!("initialize 失败: {e}"));
                                    break ConnectivityStatus::Failed(
                                        last_err.clone().unwrap_or_default(),
                                    );
                                }
                                if let Some(r) = result {
                                    protocol = Some(parse_init_protocol(r));
                                }
                            }
                            Some(2) => {
                                if err.is_none() {
                                    tools = result.and_then(parse_tools_count);
                                }
                                if let Some(p) = protocol {
                                    break ConnectivityStatus::Connected {
                                        protocol: p,
                                        tools,
                                    };
                                }
                            }
                            _ => {}
                        }
                    }
                    Err(_) => {
                        break if let Some(p) = protocol {
                            ConnectivityStatus::Connected {
                                protocol: p,
                                tools,
                            }
                        } else {
                            ConnectivityStatus::Failed(
                                last_err
                                    .unwrap_or_else(|| "超时（未收到 initialize 响应）".into()),
                            )
                        };
                    }
                }
            };
            let _ = stdin.flush();
            drop(stdin);
            status
        } else {
            ConnectivityStatus::Failed("无法写入子进程输入".into())
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    status
}

struct HttpReply {
    code: u16,
    body: String,
    session_id: Option<String>,
}

fn tmp_file(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "ns-mcp-conn-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

/// curl POST JSON-RPC，返回状态码/响应体/`mcp-session-id` 头。
fn http_post(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
    session_id: Option<&str>,
    body: &str,
    timeout: Duration,
) -> Result<HttpReply, String> {
    let hdr_file = tmp_file("hdr");
    let body_file = tmp_file("body");
    let secs = timeout.as_secs().max(1).to_string();
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "-m",
        &secs,
        "-o",
        &body_file.to_string_lossy(),
        "-D",
        &hdr_file.to_string_lossy(),
        "-w",
        "%{http_code}",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
        "-H",
        "Accept: application/json, text/event-stream",
    ]);
    for (k, v) in headers {
        cmd.args(["-H", &format!("{k}: {v}")]);
    }
    if let Some(sid) = session_id {
        cmd.args(["-H", &format!("Mcp-Session-Id: {sid}")]);
    }
    cmd.args(["--data-binary", body, url]);
    let out = cmd.output().map_err(|e| format!("执行 curl 失败: {e}"))?;
    let code = String::from_utf8_lossy(&out.stdout).trim().parse::<u16>().unwrap_or(0);
    let body_text = std::fs::read_to_string(&body_file).unwrap_or_default();
    let hdr_text = std::fs::read_to_string(&hdr_file).unwrap_or_default();
    let _ = std::fs::remove_file(&hdr_file);
    let _ = std::fs::remove_file(&body_file);
    if !out.status.success() && code == 0 {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(stderr.trim().to_string());
    }
    let session_id = hdr_text.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        lower
            .strip_prefix("mcp-session-id:")
            .map(|_| line.split_once(':').map(|(_, v)| v.trim().to_string()))
            .flatten()
    });
    Ok(HttpReply {
        code,
        body: body_text,
        session_id,
    })
}

/// 从 JSON 或 SSE 响应体中取出第一条 JSON-RPC 对象。
fn extract_rpc_json(body: &str) -> Option<serde_json::Value> {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        return Some(v);
    }
    for line in body.lines() {
        let line = line.trim();
        if let Some(data) = line.strip_prefix("data:") {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(data.trim()) {
                return Some(v);
            }
        }
    }
    None
}

/// HTTP / SSE 传输：POST initialize（+ tools/list 若拿到会话）。
fn test_http(server: &McpServer, timeout: Duration) -> ConnectivityStatus {
    let Some(url) = server.url.as_deref().filter(|u| !u.trim().is_empty()) else {
        return ConnectivityStatus::Failed("缺少端点 URL".into());
    };
    let init = match http_post(url, &server.headers, None, &init_request(), timeout) {
        Ok(r) => r,
        Err(e) => return ConnectivityStatus::Failed(format!("请求失败: {e}")),
    };
    match init.code {
        401 | 403 => return ConnectivityStatus::AuthRequired,
        c if !(200..300).contains(&c) => {
            let brief: String = init.body.chars().take(120).collect();
            return ConnectivityStatus::Failed(format!("HTTP {c} {brief}"));
        }
        _ => {}
    }
    let Some(v) = extract_rpc_json(&init.body) else {
        return ConnectivityStatus::Failed("响应不是合法 JSON-RPC".into());
    };
    let (result, err) = rpc_parts(&v);
    if let Some(e) = err {
        return ConnectivityStatus::Failed(format!("initialize 失败: {e}"));
    }
    let Some(result) = result else {
        return ConnectivityStatus::Failed("initialize 响应缺少 result".into());
    };
    let protocol = parse_init_protocol(result);
    let mut tools = None;
    if let Ok(r) = http_post(
        url,
        &server.headers,
        init.session_id.as_deref(),
        &tools_list_request(),
        timeout,
    ) {
        if (200..300).contains(&r.code) {
            if let Some(v) = extract_rpc_json(&r.body) {
                let (result, err) = rpc_parts(&v);
                if err.is_none() {
                    tools = result.and_then(parse_tools_count);
                }
            }
        }
    }
    ConnectivityStatus::Connected { protocol, tools }
}

/// WebSocket 传输：发起 HTTP Upgrade 握手（curl 同时支持 ws:// 与 wss://）。
fn test_ws(server: &McpServer, timeout: Duration) -> ConnectivityStatus {
    let Some(url) = server.url.as_deref().filter(|u| !u.trim().is_empty()) else {
        return ConnectivityStatus::Failed("缺少端点 URL".into());
    };
    let secs = timeout.as_secs().max(1).to_string();
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "-m",
        &secs,
        "-o",
        "/dev/null",
        "-w",
        "%{http_code}",
        "--http1.1",
        "-H",
        "Connection: Upgrade",
        "-H",
        "Upgrade: websocket",
        "-H",
        "Sec-WebSocket-Version: 13",
        "-H",
        "Sec-WebSocket-Key: bnMtc3dpdGNoLWNvbm5lY3Q=",
    ]);
    for (k, v) in &server.headers {
        cmd.args(["-H", &format!("{k}: {v}")]);
    }
    cmd.arg(url);
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return ConnectivityStatus::Failed(format!("执行 curl 失败: {e}")),
    };
    let code = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u16>()
        .unwrap_or(0);
    match code {
        101 => ConnectivityStatus::Connected {
            protocol: "WebSocket".into(),
            tools: None,
        },
        401 | 403 => ConnectivityStatus::AuthRequired,
        0 => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            ConnectivityStatus::Failed(format!("连接失败: {}", stderr.trim()))
        }
        c => ConnectivityStatus::Failed(format!("握手失败：HTTP {c}")),
    }
}

/// 测试 MCP 服务器连通性（默认超时 8 秒）。
pub fn test_server(server: &McpServer) -> ConnectivityStatus {
    test_server_with_timeout(server, Duration::from_secs(8))
}

/// 带超时的连通性测试（便于测试与慢启动场景）。
pub fn test_server_with_timeout(server: &McpServer, timeout: Duration) -> ConnectivityStatus {
    match server.transport {
        McpTransport::Stdio => test_stdio(server, timeout),
        McpTransport::Http | McpTransport::Sse => test_http(server, timeout),
        McpTransport::Ws => test_ws(server, timeout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parses_rpc_and_status_labels() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26","capabilities":{}}}"#,
        )
        .unwrap();
        let (result, err) = rpc_parts(&v);
        assert!(err.is_none());
        assert_eq!(parse_init_protocol(result.unwrap()), "2025-03-26");

        let v2: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"a"},{"name":"b"}]}}"#,
        )
        .unwrap();
        assert_eq!(parse_tools_count(rpc_parts(&v2).0.unwrap()), Some(2));

        let err_v: serde_json::Value =
            serde_json::from_str(r#"{"jsonrpc":"2.0","id":1,"error":{"message":"bad"}}"#).unwrap();
        assert_eq!(rpc_parts(&err_v).1.as_deref(), Some("bad"));

        assert!(ConnectivityStatus::Connected {
            protocol: "2024-11-05".into(),
            tools: Some(3)
        }
        .is_ok());
        assert!(ConnectivityStatus::AuthRequired.label().contains("鉴权"));
        assert!(ConnectivityStatus::Failed("x".into()).label().contains("失败"));
    }

    #[test]
    fn extracts_rpc_json_from_sse_and_plain() {
        let plain = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"v"}}"#;
        assert!(extract_rpc_json(plain).is_some());
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n";
        let v = extract_rpc_json(sse).unwrap();
        assert_eq!(v.get("id").and_then(|i| i.as_i64()), Some(1));
        assert!(extract_rpc_json("not json").is_none());
    }

    #[test]
    fn missing_command_and_url_fail_clearly() {
        let stdio = McpServer {
            name: "t".into(),
            transport: McpTransport::Stdio,
            ..Default::default()
        };
        assert!(matches!(test_server(&stdio), ConnectivityStatus::Failed(_)));
        let http = McpServer {
            name: "t".into(),
            transport: McpTransport::Http,
            ..Default::default()
        };
        assert!(matches!(test_server(&http), ConnectivityStatus::Failed(_)));
    }

    #[test]
    fn stdio_handshake_with_fake_server() {
        // 需要 python3 作为伪 MCP 服务器（缺失则跳过）。
        if Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "ns-mcp-conn-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake_mcp.py");
        std::fs::write(
            &script,
            r#"import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    if "id" not in msg:
        continue
    if msg.get("method") == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":"2024-11-05","capabilities":{},"serverInfo":{"name":"fake","version":"1"}}}), flush=True)
    elif msg.get("method") == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"tools":[{"name":"a"},{"name":"b"}]}}), flush=True)
"#,
        )
        .unwrap();
        let server = McpServer {
            name: "fake".into(),
            transport: McpTransport::Stdio,
            command: Some("python3".into()),
            args: vec![script.to_string_lossy().to_string()],
            env: BTreeMap::new(),
            ..Default::default()
        };
        let status = test_server_with_timeout(&server, Duration::from_secs(5));
        assert_eq!(
            status,
            ConnectivityStatus::Connected {
                protocol: "2024-11-05".into(),
                tools: Some(2)
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nonexistent_command_fails() {
        let server = McpServer {
            name: "bad".into(),
            transport: McpTransport::Stdio,
            command: Some("ns-switch-nonexistent-binary-xyz".into()),
            ..Default::default()
        };
        match test_server_with_timeout(&server, Duration::from_secs(2)) {
            ConnectivityStatus::Failed(msg) => assert!(msg.contains("无法启动进程"), "{msg}"),
            other => panic!("期望失败，得到 {other:?}"),
        }
    }
}
