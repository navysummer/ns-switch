//! Antigravity CLI（agy）MCP 配置适配器（`~/.gemini/config/mcp_config.json`）。
//!
//! Agy 与 Gemini CLI 共享 `~/.gemini/config` 目录（CLI/桌面/IDE 共用 MCP/Skills/插件）：
//! 顶层 `mcpServers` 对象，条目用 `command`/`args`/`env`（stdio）或 `url`/`headers`（http），
//! 停用用 `disabled: true`（**不**写 `enabled`/`type`/`serverUrl`）。仅支持 stdio 与
//! streamable HTTP（不支持 SSE）。
//!
//! 最小侵入：只增删改 `mcpServers` 下对应条目，其余键与同条目未知字段原样保留。
use std::path::Path;

use serde_json::{Map, Value};

use crate::model::{McpServer, McpTransport};

/// 读 `mcpServers` 对象为 [`McpServer`] 列表。
pub fn read_servers(doc: &Value) -> Vec<McpServer> {
    let Some(obj) = doc.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    obj.iter().map(|(name, v)| from_json(name, v)).collect()
}

fn from_json(name: &str, v: &Value) -> McpServer {
    let str_of = |k: &str| v.get(k).and_then(|x| x.as_str().map(str::to_string));
    let arr_of = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect::<Vec<_>>()
    };
    let map_of = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_object().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, x)| x.as_str().map(|s| (k, s.to_string())))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let transport = if v.get("url").is_some() || v.get("serverUrl").is_some() {
        match str_of("type").as_deref() {
            Some("sse") => McpTransport::Sse,
            _ => McpTransport::Http,
        }
    } else {
        McpTransport::Stdio
    };
    let url = str_of("url").or_else(|| str_of("serverUrl"));
    let enabled = !v.get("disabled").and_then(Value::as_bool).unwrap_or(false);
    McpServer {
        name: name.to_string(),
        transport,
        command: str_of("command"),
        args: arr_of("args"),
        env: map_of("env"),
        url,
        headers: map_of("headers"),
        enabled,
    }
}

/// 传输字段：写条目时先清掉再写入新值（保留同条目其它未知字段）。
const TRANSPORT_FIELDS: [&str; 7] = [
    "command",
    "args",
    "env",
    "url",
    "headers",
    "type",
    "serverUrl",
];

/// 把 [`McpServer`] 投影为 Agy 的 `mcpServers` 条目字段。
fn to_fields(server: &McpServer) -> Map<String, Value> {
    let mut m = Map::new();
    match server.transport {
        McpTransport::Stdio => {
            if let Some(cmd) = &server.command {
                m.insert("command".into(), Value::String(cmd.clone()));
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
    // Agy 用 disabled 表示停用（始终显式写出）。
    m.insert("disabled".into(), Value::Bool(!server.enabled));
    m
}

/// 写 `mcpServers` 到 JSON 文档（原地增删改；保留其他键与条目未知字段）。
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
        let fields = to_fields(s);
        let mut merged = servers
            .get(&s.name)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for f in TRANSPORT_FIELDS {
            merged.remove(f);
        }
        merged.remove("enabled");
        merged.remove("disabled");
        for (k, v) in fields {
            merged.insert(k, v);
        }
        let next = Value::Object(merged);
        if servers.get(&s.name) != Some(&next) {
            servers.insert(s.name.clone(), next);
            changed = true;
        }
    }
    changed
}

/// 校验文件内容是否合法（顶层对象；空文件视为无配置）。
pub fn validate_doc(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(serde_json::json!({"mcpServers": {}}));
    }
    let v: Value = serde_json_lenient::from_str(text).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("MCP 配置顶层应为对象".into());
    }
    if v.get("mcpServers").is_some_and(|x| !x.is_object()) {
        return Err("mcpServers 应为对象".into());
    }
    Ok(v)
}

/// 从磁盘读 Agy MCP 配置。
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
    fn agy_roundtrip_stdio_remote_and_disable() {
        let s = McpServer {
            name: "playwright".into(),
            transport: McpTransport::Stdio,
            command: Some("npx".into()),
            args: vec!["-y".into(), "@playwright/mcp".into()],
            ..Default::default()
        };
        let mut doc: Value =
            serde_json::from_str(r#"{ "extra": 1, "mcpServers": { "unmanaged": { "command": "keep" } } }"#)
                .unwrap();
        assert!(apply_servers(&mut doc, &[], &[s.clone()]));
        let back = read_servers(&doc);
        let p = back.iter().find(|x| x.name == "playwright").unwrap();
        assert_eq!(p.command.as_deref(), Some("npx"));
        assert!(p.enabled);
        // Agy 用 disabled:false，不写 enabled/type。
        let entry = &doc["mcpServers"]["playwright"];
        assert_eq!(entry["disabled"], Value::Bool(false));
        assert!(entry.get("enabled").is_none());
        assert!(entry.get("type").is_none());
        assert_eq!(doc["extra"], 1);
        assert_eq!(doc["mcpServers"]["unmanaged"]["command"], "keep");

        // 停用保留条目 + 保留未知字段（timeout）。
        doc["mcpServers"]["playwright"]["timeout"] = serde_json::json!(3000);
        let mut off = s.clone();
        off.enabled = false;
        assert!(apply_servers(&mut doc, &[], &[off]));
        let back = read_servers(&doc);
        let p = back.iter().find(|x| x.name == "playwright").unwrap();
        assert!(!p.enabled);
        assert_eq!(doc["mcpServers"]["playwright"]["timeout"], 3000);

        // 远程 http（写 url，不写 type/serverUrl）。
        let r = McpServer {
            name: "search".into(),
            transport: McpTransport::Http,
            url: Some("https://example.com/mcp".into()),
            headers: [("X-Test".to_string(), "1".to_string())].into_iter().collect(),
            ..Default::default()
        };
        assert!(apply_servers(&mut doc, &[], &[r]));
        let e = &doc["mcpServers"]["search"];
        assert_eq!(e["url"], "https://example.com/mcp");
        assert!(e.get("type").is_none());
        assert_eq!(e["headers"]["X-Test"], "1");
        let back = read_servers(&doc);
        let sr = back.iter().find(|x| x.name == "search").unwrap();
        assert_eq!(sr.transport, McpTransport::Http);
        // 读取时兼容旧写法（serverUrl + type:streamable-http）。
        let legacy: Value =
            serde_json::from_str(r#"{"mcpServers":{"old":{"serverUrl":"https://a/mcp","type":"streamable-http"}}}"#)
                .unwrap();
        let old = read_servers(&legacy);
        assert_eq!(old[0].transport, McpTransport::Http);
        assert_eq!(old[0].url.as_deref(), Some("https://a/mcp"));

        // 删除
        assert!(apply_servers(&mut doc, &["search".into()], &[]));
        assert!(doc["mcpServers"].get("search").is_none());
    }
}
