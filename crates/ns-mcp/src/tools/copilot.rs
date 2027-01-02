//! GitHub Copilot CLI 的 MCP 适配器（`~/.copilot/mcp-config.json` 的 `mcpServers`）。
//!
//! 对照 cc-switch `mcp/copilot.rs`：
//! - stdio 写作 `"type": "local"`（`command` / `args` / `env`）；
//! - 远程写作 `"type": "http"` 或 `"sse"`（`url` / `headers`）；
//! - 每项都带 `tools` 过滤，默认 `["*"]`。
//!
//! 停用在 Copilot 里是 `settings.json` 的 `disabledMcpServers`，本适配器沿用统一模型：
//! 停用不写条目（由上层过滤）。

use std::path::Path;

use serde_json::{Map, Value};

use crate::model::{McpServer, McpTransport};

fn map_of(v: &Value, key: &str) -> std::collections::BTreeMap<String, String> {
    v.get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn from_json(name: &str, v: &Value) -> McpServer {
    let str_of = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let transport = match str_of("type").as_deref() {
        Some("http") | Some("sse") | Some("ws") => McpTransport::Http,
        _ => McpTransport::Stdio,
    };
    let args = v
        .get("args")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    McpServer {
        name: name.to_string(),
        transport,
        command: str_of("command"),
        args,
        env: map_of(v, "env"),
        url: str_of("url"),
        headers: map_of(v, "headers"),
        enabled: true,
    }
}

pub fn read_servers(doc: &Value) -> Vec<McpServer> {
    let Some(obj) = doc.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    obj.iter().map(|(name, v)| from_json(name, v)).collect()
}

pub fn to_json(server: &McpServer) -> Value {
    let mut m = Map::new();
    match server.transport {
        McpTransport::Stdio => {
            m.insert("type".into(), Value::String("local".into()));
            if let Some(c) = &server.command {
                m.insert("command".into(), Value::String(c.clone()));
            }
            if !server.args.is_empty() {
                m.insert(
                    "args".into(),
                    Value::Array(server.args.iter().map(|a| Value::String(a.clone())).collect()),
                );
            }
            if !server.env.is_empty() {
                m.insert(
                    "env".into(),
                    Value::Object(
                        server
                            .env
                            .iter()
                            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                            .collect(),
                    ),
                );
            }
        }
        McpTransport::Http | McpTransport::Sse | McpTransport::Ws => {
            let ty = if server.transport == McpTransport::Sse {
                "sse"
            } else {
                "http"
            };
            m.insert("type".into(), Value::String(ty.into()));
            if let Some(url) = &server.url {
                m.insert("url".into(), Value::String(url.clone()));
            }
            if !server.headers.is_empty() {
                m.insert(
                    "headers".into(),
                    Value::Object(
                        server
                            .headers
                            .iter()
                            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                            .collect(),
                    ),
                );
            }
        }
    }
    m.insert("tools".into(), serde_json::json!(["*"]));
    Value::Object(m)
}

pub fn apply_servers(doc: &mut Value, remove_names: &[String], upserts: &[McpServer]) -> bool {
    let root = doc.as_object_mut().expect("root object");
    if !root.get("mcpServers").is_some_and(|v| v.is_object()) {
        root.insert("mcpServers".into(), Value::Object(Map::new()));
    }
    let servers = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .expect("mcpServers object");
    let mut changed = false;
    for name in remove_names {
        if servers.remove(name).is_some() {
            changed = true;
        }
    }
    for s in upserts {
        let mut v = to_json(s);
        // 保留用户原有条目里的 `tools` 过滤与其它自定义字段。
        if let Some(old) = servers.get(&s.name).and_then(Value::as_object) {
            for (k, old_v) in old {
                if k != "type" && k != "command" && k != "args" && k != "env" && k != "url" && k != "headers" {
                    v.as_object_mut().unwrap().entry(k.clone()).or_insert(old_v.clone());
                }
            }
        }
        if servers.get(&s.name) != Some(&v) {
            servers.insert(s.name.clone(), v);
            changed = true;
        }
    }
    changed
}

pub fn validate_doc(text: &str) -> Result<Value, String> {
    let v: Value = serde_json_lenient::from_str(text).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("Copilot MCP 配置顶层应为对象".into());
    }
    Ok(v)
}

pub fn load(path: &Path) -> Result<Vec<McpServer>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取 {} 失败: {e}", path.display())),
    };
    let doc = validate_doc(&text)?;
    Ok(read_servers(&doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_local_and_http() {
        let servers = vec![
            McpServer {
                name: "docs".into(),
                transport: McpTransport::Stdio,
                command: Some("npx".into()),
                args: vec!["-y".into(), "@docs/mcp".into()],
                env: [("K".into(), "V".into())].into(),
                ..Default::default()
            },
            McpServer {
                name: "remote".into(),
                transport: McpTransport::Http,
                url: Some("https://x/mcp".into()),
                ..Default::default()
            },
        ];
        let mut doc = serde_json::json!({ "keep": 1 });
        assert!(apply_servers(&mut doc, &[], &servers));
        let back = read_servers(&doc);
        assert_eq!(back.len(), 2);
        let docs = back.iter().find(|s| s.name == "docs").unwrap();
        assert_eq!(docs.command.as_deref(), Some("npx"));
        assert_eq!(docs.args, vec!["-y".to_string(), "@docs/mcp".to_string()]);
        let raw = doc["mcpServers"]["docs"].clone();
        assert_eq!(raw["type"], "local");
        assert_eq!(raw["tools"], serde_json::json!(["*"]));
        let remote = back.iter().find(|s| s.name == "remote").unwrap();
        assert_eq!(remote.url.as_deref(), Some("https://x/mcp"));
        assert!(apply_servers(&mut doc, &["docs".into()], &[]));
        assert_eq!(read_servers(&doc).len(), 1);
        assert_eq!(doc.get("keep"), Some(&serde_json::json!(1)));
    }
}
