//! DeepSeek Harness（DSH）的 MCP 适配器（`~/.dsh/profiles/<profile>/cordis.patch.yml`）。
//!
//! 对照 cc-switch `dsh_config.rs`：
//! - 文件是顶层 YAML 序列（loader patch 列表），每条 patch 要么自身是一条插件条目，要么带
//!   `insert: [条目…]`；
//! - MCP 服务器 = 条目 `name: "@deepseek-ai/dsh-mcp-client"`，配置在 `config`：
//!   `serverName` / `transport`（`stdio` | `streamable-http`）/ `command` / `args` / `env` /
//!   `url` / `headers`；
//! - 停用 = 条目带 `disabled: true`。
//!
//! 本适配器沿用统一 `McpServer` 模型：`disabled` 的条目读作 `enabled=false`；写入时对停用
//! 服务器写 `disabled: true`（不删除），启用则移除该键。

use std::path::Path;

use serde_yaml::{Mapping, Value};

use crate::model::{McpServer, McpTransport};

const PLUGIN_NAME: &str = "@deepseek-ai/dsh-mcp-client";
const ID_PREFIX: &str = "ns-switch-mcp-";

/// 解析 patch 文件文本（空文件 → 空序列）。
pub fn validate_doc(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(Value::Sequence(Vec::new()));
    }
    let doc: Value = serde_yaml::from_str(text).map_err(|e| format!("解析 YAML 失败: {e}"))?;
    match doc {
        Value::Sequence(_) => Ok(doc),
        Value::Null => Ok(Value::Sequence(Vec::new())),
        _ => Err("cordis.patch.yml 顶层应为序列".into()),
    }
}

fn key(k: &str) -> Value {
    Value::String(k.to_string())
}

fn str_field<'a>(map: &'a Mapping, name: &str) -> Option<&'a str> {
    map.get(key(name)).and_then(Value::as_str)
}

fn string_map(map: &Mapping, field: &str) -> std::collections::BTreeMap<String, String> {
    map.get(key(field))
        .and_then(Value::as_mapping)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let k = k.as_str()?;
                    let v = v.as_str()?;
                    Some((k.to_string(), v.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn args_of(map: &Mapping) -> Vec<String> {
    map.get(key("args"))
        .and_then(Value::as_sequence)
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// 条目是否为本适配器管理的 MCP 插件条目。
fn is_mcp_entry(entry: &Value) -> bool {
    entry
        .as_mapping()
        .and_then(|m| str_field(m, "name"))
        .is_some_and(|name| name == PLUGIN_NAME)
}

/// 遍历所有插件条目（顶层自身条目 + `insert` 序列里的条目）。
fn entries(doc: &Value) -> Vec<&Mapping> {
    let mut out = Vec::new();
    let Some(seq) = doc.as_sequence() else {
        return out;
    };
    for patch in seq {
        let Some(map) = patch.as_mapping() else {
            continue;
        };
        out.push(map);
        if let Some(inserted) = map.get(key("insert")).and_then(Value::as_sequence) {
            for entry in inserted {
                if let Some(m) = entry.as_mapping() {
                    out.push(m);
                }
            }
        }
    }
    out
}

fn from_entry(map: &Mapping) -> Option<McpServer> {
    if !is_mcp_entry(&Value::Mapping(map.clone())) {
        return None;
    }
    let config = map.get(key("config")).and_then(Value::as_mapping)?;
    let name = str_field(config, "serverName")?.to_string();
    let url = str_field(config, "url").map(str::to_string);
    let transport = match str_field(config, "transport") {
        Some("streamable-http") | Some("http") | Some("sse") => McpTransport::Http,
        _ if url.is_some() => McpTransport::Http,
        _ => McpTransport::Stdio,
    };
    let enabled = map
        .get(key("disabled"))
        .and_then(Value::as_bool)
        .map(|d| !d)
        .unwrap_or(true);
    Some(McpServer {
        name,
        transport,
        command: str_field(config, "command").map(str::to_string),
        args: args_of(config),
        env: string_map(config, "env"),
        url,
        headers: string_map(config, "headers"),
        enabled,
    })
}

/// 读取所有 MCP 服务器。
pub fn read_servers(doc: &Value) -> Vec<McpServer> {
    entries(doc).into_iter().filter_map(from_entry).collect()
}

/// 用统一模型改写既有 `config` 映射：只覆盖已知字段，保留用户自定义字段（如 `timeout`）。
fn merge_config(config: &mut Mapping, server: &McpServer) {
    for field in [
        "command",
        "args",
        "env",
        "cwd",
        "url",
        "headers",
        "transport",
        "serverName",
    ] {
        config.remove(key(field));
    }
    let fresh = build_entry(PLUGIN_NAME, server);
    if let Some(new_config) = fresh
        .get("config")
        .and_then(Value::as_mapping)
        .cloned()
    {
        for (k, v) in new_config {
            config.insert(k, v);
        }
    }
}

/// 构造一个插件条目。
fn build_entry(id: &str, server: &McpServer) -> Value {
    let mut config = Mapping::new();
    config.insert(key("serverName"), Value::String(server.name.clone()));
    let transport = match server.transport {
        McpTransport::Http => "streamable-http",
        _ => "stdio",
    };
    config.insert(key("transport"), Value::String(transport.to_string()));
    if let Some(command) = &server.command {
        config.insert(key("command"), Value::String(command.clone()));
    }
    if !server.args.is_empty() {
        config.insert(
            key("args"),
            Value::Sequence(
                server
                    .args
                    .iter()
                    .map(|a| Value::String(a.clone()))
                    .collect(),
            ),
        );
    }
    if !server.env.is_empty() {
        let mut env = Mapping::new();
        for (k, v) in &server.env {
            env.insert(Value::String(k.clone()), Value::String(v.clone()));
        }
        config.insert(key("env"), Value::Mapping(env));
    }
    if let Some(url) = &server.url {
        config.insert(key("url"), Value::String(url.clone()));
    }
    if !server.headers.is_empty() {
        let mut headers = Mapping::new();
        for (k, v) in &server.headers {
            headers.insert(Value::String(k.clone()), Value::String(v.clone()));
        }
        config.insert(key("headers"), Value::Mapping(headers));
    }
    let mut entry = Mapping::new();
    entry.insert(key("id"), Value::String(id.to_string()));
    entry.insert(key("name"), Value::String(PLUGIN_NAME.to_string()));
    entry.insert(key("config"), Value::Mapping(config));
    if !server.enabled {
        entry.insert(key("disabled"), Value::Bool(true));
    }
    Value::Mapping(entry)
}

fn plugin_id_for(server: &McpServer) -> String {
    format!("{ID_PREFIX}{}", server.name)
}

/// 就地增删改（保留非 MCP 条目与条目内未知字段）。返回是否有改动。
pub fn apply_servers(doc: &mut Value, remove: &[String], upserts: &[McpServer]) -> bool {
    if doc.as_sequence().is_none() {
        *doc = Value::Sequence(Vec::new());
    }
    let mut changed = false;

    // 删除
    if let Some(seq) = doc.as_sequence_mut() {
        for name in remove {
            let mut removed_here = false;
            for patch in seq.iter_mut() {
                let Some(map) = patch.as_mapping_mut() else {
                    continue;
                };
                // 顶层自身条目
                let self_name = map
                    .get(key("config"))
                    .and_then(Value::as_mapping)
                    .and_then(|c| str_field(c, "serverName"))
                    .map(str::to_string);
                let self_is_mcp = str_field(map, "name") == Some(PLUGIN_NAME);
                if self_is_mcp && self_name.as_deref() == Some(name.as_str()) {
                    *patch = Value::Null;
                    removed_here = true;
                    continue;
                }
                // insert 序列内的条目
                if let Some(inserted) = map.get_mut(key("insert")).and_then(Value::as_sequence_mut)
                {
                    let before = inserted.len();
                    inserted.retain(|entry| {
                        let is_match = is_mcp_entry(entry)
                            && entry
                                .get("config")
                                .and_then(Value::as_mapping)
                                .and_then(|c| str_field(c, "serverName"))
                                .is_some_and(|n| n == name.as_str());
                        !is_match
                    });
                    if inserted.len() != before {
                        removed_here = true;
                    }
                }
            }
            if removed_here {
                changed = true;
            }
        }
        // 清理被删除的顶层条目，并移除空的 insert 序列 patch。
        seq.retain(|patch| {
            if patch.is_null() {
                return false;
            }
            if let Some(map) = patch.as_mapping() {
                if let Some(inserted) = map.get(key("insert")).and_then(Value::as_sequence) {
                    if inserted.is_empty() && map.len() == 1 {
                        return false;
                    }
                }
            }
            true
        });
    }

    // 新增/更新
    for server in upserts {
        let mut updated = false;
        if let Some(seq) = doc.as_sequence_mut() {
            for patch in seq.iter_mut() {
                let Some(map) = patch.as_mapping_mut() else {
                    continue;
                };
                // 顶层自身条目
                let self_match = str_field(map, "name") == Some(PLUGIN_NAME)
                    && map
                        .get(key("config"))
                        .and_then(Value::as_mapping)
                        .and_then(|c| str_field(c, "serverName"))
                        .is_some_and(|n| n == server.name);
                if self_match {
                    let id = map
                        .get(key("id"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| plugin_id_for(server));
                    // 保留条目内未知字段：在原映射上改写 config 与 disabled。
                    let _ = &id;
                    if !map.get(key("config")).is_some_and(Value::is_mapping) {
                        map.insert(key("config"), Value::Mapping(Mapping::new()));
                    }
                    if let Some(config) = map.get_mut(key("config")).and_then(Value::as_mapping_mut)
                    {
                        merge_config(config, server);
                    }
                    if server.enabled {
                        map.remove(key("disabled"));
                    } else {
                        map.insert(key("disabled"), Value::Bool(true));
                    }
                    updated = true;
                    break;
                }
                if let Some(inserted) = map.get_mut(key("insert")).and_then(Value::as_sequence_mut)
                {
                    for entry in inserted.iter_mut() {
                        let matches = is_mcp_entry(entry)
                            && entry
                                .get("config")
                                .and_then(Value::as_mapping)
                                .and_then(|c| str_field(c, "serverName"))
                                .is_some_and(|n| n == server.name);
                        if matches {
                            let id = entry
                                .get("id")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .unwrap_or_else(|| plugin_id_for(server));
                            let _ = &id;
                            if let Some(old) = entry.as_mapping_mut() {
                                if !old.get(key("config")).is_some_and(Value::is_mapping) {
                                    old.insert(key("config"), Value::Mapping(Mapping::new()));
                                }
                                if let Some(config) =
                                    old.get_mut(key("config")).and_then(Value::as_mapping_mut)
                                {
                                    merge_config(config, server);
                                }
                                if server.enabled {
                                    old.remove(key("disabled"));
                                } else {
                                    old.insert(key("disabled"), Value::Bool(true));
                                }
                            }
                            updated = true;
                            break;
                        }
                    }
                    if updated {
                        break;
                    }
                }
            }
        }
        if !updated {
            let entry = build_entry(&plugin_id_for(server), server);
            if let Some(seq) = doc.as_sequence_mut() {
                seq.push(entry);
            }
            changed = true;
        }
    }
    changed || !upserts.is_empty()
}

/// 读取指定 patch 文件的服务器列表。
pub fn load(path: &Path) -> Result<Vec<McpServer>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取 {} 失败: {e}", path.display())),
    };
    let doc = validate_doc(&text)?;
    Ok(read_servers(&doc))
}

/// 写回 patch 文件（先读既有文档再应用；文件不存在时新建序列）。
pub fn apply_to_path(path: &Path, remove: &[String], upserts: &[McpServer]) -> Result<bool, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("读取 {} 失败: {e}", path.display())),
    };
    let mut doc = validate_doc(&text)?;
    let changed = apply_servers(&mut doc, remove, upserts);
    if !changed {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let out = serde_yaml::to_string(&doc).map_err(|e| e.to_string())?;
    std::fs::write(path, out).map_err(|e| format!("写 {} 失败: {e}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(name: &str) -> McpServer {
        McpServer {
            name: name.to_string(),
            transport: McpTransport::Stdio,
            command: Some("npx".into()),
            args: vec!["-y".into(), "@foo/mcp".into()],
            env: [("TOKEN".to_string(), "abc".to_string())]
                .into_iter()
                .collect(),
            url: None,
            headers: Default::default(),
            enabled: true,
        }
    }

    #[test]
    fn roundtrip_stdio_remote_and_disable() {
        let mut doc = validate_doc("[]").unwrap();
        let remote = McpServer {
            name: "web".into(),
            transport: McpTransport::Http,
            command: None,
            args: vec![],
            env: Default::default(),
            url: Some("https://mcp.example.com/mcp".into()),
            headers: [("Authorization".to_string(), "Bearer x".to_string())]
                .into_iter()
                .collect(),
            enabled: false,
        };
        assert!(apply_servers(&mut doc, &[], &[stdio("fs"), remote.clone()]));
        let text = serde_yaml::to_string(&doc).unwrap();
        assert!(text.contains("@deepseek-ai/dsh-mcp-client"));
        assert!(text.contains("streamable-http"));
        assert!(text.contains("disabled: true"));

        let servers = read_servers(&validate_doc(&text).unwrap());
        assert_eq!(servers.len(), 2);
        let fs = servers.iter().find(|s| s.name == "fs").unwrap();
        assert_eq!(fs.command.as_deref(), Some("npx"));
        assert_eq!(fs.args, vec!["-y", "@foo/mcp"]);
        assert_eq!(fs.env.get("TOKEN").map(String::as_str), Some("abc"));
        let web = servers.iter().find(|s| s.name == "web").unwrap();
        assert_eq!(web.transport, McpTransport::Http);
        assert_eq!(web.url.as_deref(), Some("https://mcp.example.com/mcp"));
        assert!(!web.enabled);

        // 更新启用 + 删除
        let mut enabled = remote;
        enabled.enabled = true;
        assert!(apply_servers(&mut doc, &["fs".into()], &[enabled]));
        let servers = read_servers(&doc);
        assert_eq!(servers.len(), 1);
        assert!(servers[0].enabled);
        assert!(doc.as_sequence().unwrap()[0].get("disabled").is_none());
    }

    #[test]
    fn reads_and_updates_insert_entries_preserving_unknown_fields() {
        let text = r#"
- id: boot
  name: "@deepseek-ai/dsh-app-boot"
- insert:
    - id: keep-me
      name: "@deepseek-ai/dsh-mcp-client"
      priority: 7
      config:
        serverName: existing
        transport: stdio
        command: node
        args: [server.js]
        timeout: 30000
"#;
        let mut doc = validate_doc(text).unwrap();
        let servers = read_servers(&doc);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "existing");
        assert_eq!(servers[0].command.as_deref(), Some("node"));

        // 更新保留 id / priority / timeout
        assert!(apply_servers(&mut doc, &[], &[stdio("existing")]));
        let out = serde_yaml::to_string(&doc).unwrap();
        assert!(out.contains("id: keep-me"));
        assert!(out.contains("priority: 7"));
        assert!(out.contains("timeout: 30000"));
        assert!(out.contains("dsh-app-boot"));
        // 删除 insert 里的条目后保留 boot patch
        assert!(apply_servers(&mut doc, &["existing".into()], &[]));
        let servers = read_servers(&doc);
        assert!(servers.is_empty());
        assert!(doc.as_sequence().unwrap().len() >= 1);
    }
}
