//! MCP 管理器：跨工具读取/写入统一 [`McpServer`] 列表。
//!
//! 面向 UI 的一次性入口：读某工具全部 MCP 服务器、写回（新增/更新/删除/
//! 启停）、跨工具同步。每个写操作只动自己管的 `mcpServers`/`mcp_servers`
//! 键，其余配置与注释原样保留。

use std::path::{Path, PathBuf};

use ns_presets::Tool;
use serde_json::Value;

use crate::model::McpServer;
use crate::tools::{agy, claude, codex, copilot, gemini, grok, hermes, kimi, minimax, omp, opencode, openclaw, pi, McpPaths};

/// 一次读某工具 MCP 服务器（用户作用域）。未知工具返回空。
pub fn read_tool(tool: Tool, paths: &McpPaths) -> Result<Vec<McpServer>, String> {
    match tool {
        Tool::Claude | Tool::ClaudeDesktop => claude::load(&paths.claude_user_json(), None),
        Tool::Codex => codex::load(&paths.codex_config()),
        Tool::Gemini => {
            let (servers, _en) = gemini::load(&paths.gemini_settings())?;
            Ok(servers)
        }
        Tool::Opencode => opencode::load(&paths.opencode_config()),
        Tool::GrokBuild => grok::load(&paths.grok_config()),
        Tool::Kimi => kimi::load(&paths.kimi_config()),
        Tool::Openclaw => openclaw::load(&paths.openclaw_config()),
        Tool::Hermes => hermes::load(&paths.hermes_config()),
        Tool::Pi => pi::load(&paths.pi_mcp()),
        Tool::Mcode => minimax::load(&paths.minimax_mcp()),
        Tool::Omp => omp::load(&paths.omp_mcp()),
        Tool::Agy => agy::load(&paths.agy_mcp()),
        Tool::Stepcode => codex::load(&paths.stepcode_config()),
        Tool::Codebuddy => claude::load(&paths.codebuddy_mcp(), None),
        Tool::Workbuddy => claude::load(&paths.workbuddy_mcp(), None),
        Tool::Copilot => copilot::load(&paths.copilot_mcp()),
        Tool::Zcode => minimax::load(&paths.zcode_mcp()),
        Tool::Qoder => claude::load(&paths.qoder_mcp(), None),
        // Dsh 的 MCP 条目在 `cordis.patch.yml` 的嵌套 `insert` 序列里，暂未支持读写。
        Tool::Dsh => Ok(Vec::new()),
    }
}

/// 发现本机其他 MCP 工具里存在、但当前工具尚未纳管的服务器。
///
/// 返回 `(server, 发现它的工具列表)`（同名服务器合并工具列表）。
/// 跨工具 MCP 矩阵：服务器名 → 各工具是否已配置（按 `tools` 顺序的布尔列）。
/// 用于 MCP 页「跨工具矩阵」视图（对齐 cc-switch `AppMatrix`）。
/// 项目级 MCP 配置来源（工具、相对路径、格式、键名）。
const PROJECT_MCP_SOURCES: &[(Tool, &str, &str, &str)] = &[
    (Tool::Claude, ".mcp.json", "json", "mcpServers"),
    (Tool::Codex, ".codex/config.toml", "toml", "mcp_servers"),
    (Tool::Gemini, ".gemini/settings.json", "json", "mcpServers"),
    (Tool::Opencode, "opencode.json", "json", "mcp"),
    (Tool::GrokBuild, ".grok/config.toml", "toml", "mcp_servers"),
    (Tool::Kimi, ".kimi-code/config.toml", "toml", "mcp_servers"),
    (Tool::Openclaw, ".openclaw/openclaw.json", "json", "mcpServers"),
    (Tool::Hermes, ".hermes/config.yaml", "yaml", "mcp_servers"),
    (Tool::Pi, ".pi/mcp.json", "json", "mcpServers"),
    (Tool::Mcode, ".minimax/mcp.json", "json", "mcpServers"),
    (Tool::Omp, ".omp/mcp.json", "json", "mcpServers"),
];

fn json_keys(text: &str, key: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    v.get(key)
        .and_then(|s| s.as_object())
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

fn toml_keys(text: &str, key: &str) -> Vec<String> {
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return Vec::new();
    };
    doc.get(key)
        .and_then(|i| i.as_table())
        .map(|t| t.iter().map(|(k, _)| k.to_string()).collect())
        .unwrap_or_default()
}

fn yaml_keys(text: &str, key: &str) -> Vec<String> {
    let Ok(v) = serde_yaml::from_str::<serde_yaml::Value>(text) else {
        return Vec::new();
    };
    v.get(key)
        .and_then(|m| m.as_mapping())
        .map(|m| {
            m.keys()
                .filter_map(|k| k.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// 扫描某项目目录内各工具的**项目级** MCP 配置，返回
/// `(工具, 配置文件路径, 服务器名列表)`（仅返回文件存在且解析成功的来源）。
pub fn scan_project_mcp(dir: &std::path::Path) -> Vec<(Tool, std::path::PathBuf, Vec<String>)> {
    let mut out = Vec::new();
    for (tool, rel, fmt, key) in PROJECT_MCP_SOURCES {
        let path = dir.join(rel);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut names = match *fmt {
            "json" => json_keys(&text, key),
            "toml" => toml_keys(&text, key),
            "yaml" => yaml_keys(&text, key),
            _ => Vec::new(),
        };
        names.sort();
        out.push((*tool, path, names));
    }
    out
}

pub fn matrix(tools: &[Tool], paths: &McpPaths) -> Vec<(String, Vec<bool>)> {
    let mut names: Vec<String> = Vec::new();
    let mut per_tool: Vec<Vec<String>> = Vec::new();
    for &tool in tools {
        let list = read_tool(tool, paths)
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.name)
            .collect::<Vec<_>>();
        for n in &list {
            if !names.iter().any(|x| x == n) {
                names.push(n.clone());
            }
        }
        per_tool.push(list);
    }
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let row = per_tool
                .iter()
                .map(|list| list.iter().any(|x| x == &n))
                .collect();
            (n, row)
        })
        .collect()
}

pub fn discover_unmanaged(
    current: Tool,
    paths: &McpPaths,
) -> Vec<(McpServer, Vec<Tool>)> {
    let existing: std::collections::BTreeSet<String> = read_tool(current, paths)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.name)
        .collect();
    let mut found: std::collections::BTreeMap<String, (McpServer, Vec<Tool>)> =
        std::collections::BTreeMap::new();
    for tool in ns_presets::Tool::ALL.iter().copied() {
        if tool == current {
            continue;
        }
        let Ok(servers) = read_tool(tool, paths) else {
            continue;
        };
        for s in servers {
            if existing.contains(&s.name) {
                continue;
            }
            found
                .entry(s.name.clone())
                .and_modify(|(_, tools)| {
                    if !tools.contains(&tool) {
                        tools.push(tool);
                    }
                })
                .or_insert_with(|| (s, vec![tool]));
        }
    }
    found.into_values().collect()
}

/// 对某工具应用一次写：删除 `remove`、写入/更新 `upserts`。
///
/// 返回是否发生任何变更（用于避免无谓写盘）。写前会先读现有内容，
/// 保持「最小侵入」。
pub fn write_tool(
    tool: Tool,
    paths: &McpPaths,
    remove: &[String],
    upserts: &[McpServer],
) -> Result<bool, String> {
    match tool {
        Tool::Claude | Tool::ClaudeDesktop => {
            let path = paths.claude_user_json();
            let mut doc = read_json_or_empty(&path)?;
            let changed = claude::apply_servers(&mut doc, None, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Codex => {
            let path = paths.codex_config();
            let mut doc = read_toml_or_empty(&path)?;
            let changed = codex::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_toml(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Gemini => {
            let path = paths.gemini_settings();
            let mut doc = read_json_or_empty(&path)?;
            let en_path = gemini::enablement_path(&path);
            let mut en = gemini::load_enablement(&en_path);
            let changed = gemini::apply_servers(&mut doc, &mut en, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
                gemini::write_enablement(&en_path, &en)?;
            }
            Ok(changed)
        }
        Tool::Opencode => {
            let path = paths.opencode_config();
            let mut doc = read_json_or_empty(&path)?;
            let changed = opencode::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::GrokBuild => {
            let path = paths.grok_config();
            let mut doc = read_toml_or_empty(&path)?;
            let changed = grok::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_toml(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Kimi => {
            let path = paths.kimi_config();
            let mut doc = read_toml_or_empty(&path)?;
            let changed = kimi::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_toml(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Openclaw => {
            let path = paths.openclaw_config();
            let mut doc = read_json_or_empty(&path)?;
            let changed = openclaw::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Hermes => {
            let path = paths.hermes_config();
            let mut doc = read_yaml_or_empty(&path)?;
            let changed = hermes::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_yaml(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Pi => {
            let path = paths.pi_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = pi::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Mcode => {
            let path = paths.minimax_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = minimax::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Omp => {
            let path = paths.omp_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = omp::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Agy => {
            let path = paths.agy_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = agy::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Stepcode => {
            let path = paths.stepcode_config();
            let mut doc = read_toml_or_empty(&path)?;
            let changed = codex::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_toml(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Codebuddy => {
            let path = paths.codebuddy_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = claude::apply_servers(&mut doc, None, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Workbuddy => {
            let path = paths.workbuddy_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = claude::apply_servers(&mut doc, None, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Copilot => {
            let path = paths.copilot_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = copilot::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Zcode => {
            let path = paths.zcode_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = minimax::apply_servers(&mut doc, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Qoder => {
            let path = paths.qoder_mcp();
            let mut doc = read_json_or_empty(&path)?;
            let changed = claude::apply_servers(&mut doc, None, remove, upserts);
            if changed {
                write_json(&path, &doc)?;
            }
            Ok(changed)
        }
        Tool::Dsh => Err("DeepSeek Harness 的 MCP 条目格式（cordis.patch.yml 嵌套 insert）暂未支持".into()),
    }
}

/// 读取 JSON 文件（不存在视为空对象）。
pub fn read_json_or_empty(path: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => claude::validate_doc(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::json!({})),
        Err(e) => Err(format!("读取 {} 失败: {e}", path.display())),
    }
}

/// 写 JSON 文件（2 空格缩进 + 尾换行；与各工具默认风格一致）。
pub fn write_json(path: &Path, doc: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| format!("写 {} 失败: {e}", path.display()))
}

/// 读取 TOML 文件（不存在视为空文档）。
pub fn read_toml_or_empty(path: &Path) -> Result<toml_edit::DocumentMut, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => text.parse().map_err(|e| format!("解析 {} 失败: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(toml_edit::DocumentMut::new())
        }
        Err(e) => Err(format!("读取 {} 失败: {e}", path.display())),
    }
}

/// 写 TOML 文件（保留格式）。
pub fn write_toml(path: &Path, doc: &toml_edit::DocumentMut) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, doc.to_string())
        .map_err(|e| format!("写 {} 失败: {e}", path.display()))
}

/// 读取 YAML 文件（不存在视为空映射）。
pub fn read_yaml_or_empty(path: &Path) -> Result<serde_yaml::Value, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => hermes::validate_doc(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(serde_yaml::Value::Mapping(serde_yaml::Mapping::new()))
        }
        Err(e) => Err(format!("读取 {} 失败: {e}", path.display())),
    }
}

/// 写 YAML 文件。
pub fn write_yaml(path: &Path, doc: &serde_yaml::Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_yaml::to_string(doc).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("写 {} 失败: {e}", path.display()))
}

/// 把某工具的服务器同步到另一组工具（跨工具同步）。
///
/// `targets`：目标工具集（不含 `source`）。写入前读每个目标现有列表，
/// 合并 `server`（同名覆盖、其余保留），再写回。
pub fn sync_server(
    server: &McpServer,
    source: Tool,
    targets: &[Tool],
    paths: &McpPaths,
) -> Result<Vec<String>, String> {
    let mut applied = Vec::new();
    for &tool in targets {
        if tool == source {
            continue;
        }
        let existing = read_tool(tool, paths)?;
        let mut upserts = Vec::new();
        let mut replaced = false;
        for e in existing {
            if e.name == server.name {
                upserts.push(server.clone());
                replaced = true;
            } else {
                upserts.push(e);
            }
        }
        if !replaced {
            upserts.push(server.clone());
        }
        write_tool(tool, paths, &[], &upserts)?;
        applied.push(tool.id_str().to_string());
    }
    Ok(applied)
}

/// 把某工具的全部服务器复制到另一组工具（一次性导入）。
pub fn import_tool(
    source: Tool,
    targets: &[Tool],
    paths: &McpPaths,
) -> Result<Vec<String>, String> {
    let servers = read_tool(source, paths)?;
    let mut applied = Vec::new();
    for &tool in targets {
        if tool == source {
            continue;
        }
        // 合并：目标已有同名则被源覆盖，其余保留。
        let existing = read_tool(tool, paths)?;
        let mut merged: Vec<McpServer> = existing
            .iter()
            .filter(|e| !servers.iter().any(|s| s.name == e.name))
            .cloned()
            .collect();
        merged.extend(servers.iter().cloned());
        write_tool(tool, paths, &[], &merged)?;
        applied.push(tool.id_str().to_string());
    }
    Ok(applied)
}

/// 项目级 Claude `.mcp.json` 的绝对路径提示（供 UI 展示作用域）。
pub fn claude_project_scope(project: &Path) -> PathBuf {
    project.join(".mcp.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{McpServer, McpTransport};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static DIR_SEQ: AtomicU32 = AtomicU32::new(0);
    /// 每个测试独立的临时 HOME（进程级唯一），避免跨测试污染。
    fn temp_paths() -> (McpPaths, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "ns-mcp-test-{}-{}",
            std::process::id(),
            DIR_SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("claude")).unwrap();
        std::fs::create_dir_all(base.join("codex")).unwrap();
        std::fs::create_dir_all(base.join("gemini")).unwrap();
        unsafe {
            std::env::set_var("CLAUDE_CONFIG_DIR", base.join("claude"));
            std::env::set_var("CODEX_HOME", base.join("codex"));
            std::env::set_var("GEMINI_CLI_HOME", base.join("gemini"));
        }
        (
            McpPaths {
                home: base.clone(),
            },
            base,
        )
    }

    fn server(name: &str, cmd: &str) -> McpServer {
        McpServer {
            name: name.into(),
            transport: McpTransport::Stdio,
            command: Some(cmd.into()),
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn discover_unmanaged_lists_servers_from_other_tools() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (paths, _base) = temp_paths();
        // Claude 已有 a；Codex 有 b、shared；Gemini 有 shared。
        write_tool(Tool::Claude, &paths, &[], &[server("a", "npx")]).unwrap();
        write_tool(
            Tool::Codex,
            &paths,
            &[],
            &[server("b", "uvx"), server("shared", "node")],
        )
        .unwrap();
        write_tool(Tool::Gemini, &paths, &[], &[server("shared", "node")]).unwrap();
        let found = discover_unmanaged(Tool::Claude, &paths);
        let names: Vec<&str> = found.iter().map(|(s, _)| s.name.as_str()).collect();
        assert!(names.contains(&"b"), "{names:?}");
        assert!(names.contains(&"shared"), "{names:?}");
        assert!(!names.contains(&"a"), "已存在的应排除");
        // shared 合并来源工具（Codex + Gemini）。
        let (_, tools) = found.iter().find(|(s, _)| s.name == "shared").unwrap();
        assert!(tools.contains(&Tool::Codex) && tools.contains(&Tool::Gemini));
        // 当前工具已是 Codex 时，Claude 的 a 也被发现。
        let found_codex = discover_unmanaged(Tool::Codex, &paths);
        assert!(found_codex.iter().any(|(s, _)| s.name == "a"));
    }

    #[test]
    fn read_write_delete_across_tools() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (paths, _base) = temp_paths();
        // 初始为空。
        for tool in [Tool::Claude, Tool::Codex, Tool::Gemini] {
            assert!(read_tool(tool, &paths).unwrap().is_empty());
        }
        // 写一个 stdio 服务器到每个工具。
        let s = server("github", "npx");
        for tool in [Tool::Claude, Tool::Codex, Tool::Gemini] {
            assert!(write_tool(tool, &paths, &[], &[s.clone()]).unwrap());
            let got = read_tool(tool, &paths).unwrap();
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].name, "github");
            assert_eq!(got[0].command.as_deref(), Some("npx"));
        }
        // 再次写同一服务器：无变化（幂等）。
        assert!(!write_tool(Tool::Claude, &paths, &[], &[s.clone()]).unwrap());
        // 删除。
        assert!(write_tool(Tool::Codex, &paths, &["github".into()], &[]).unwrap());
        assert!(read_tool(Tool::Codex, &paths).unwrap().is_empty());
    }

    #[test]
    fn sync_and_import() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (paths, _base) = temp_paths();
        let s = server("docs", "uvx");
        // 从 Claude 同步到 Codex + Gemini。
        write_tool(Tool::Claude, &paths, &[], &[s.clone()]).unwrap();
        let applied = sync_server(&s, Tool::Claude, &[Tool::Codex, Tool::Gemini], &paths).unwrap();
        assert_eq!(applied.len(), 2);
        assert_eq!(read_tool(Tool::Codex, &paths).unwrap().len(), 1);
        assert_eq!(read_tool(Tool::Gemini, &paths).unwrap().len(), 1);
        // 从 Codex 导入到 Claude（Codex 现有一个，导入不应清掉 Claude 已有的）。
        let s2 = server("codex-only", "npx");
        write_tool(Tool::Codex, &paths, &[], &[s2.clone()]).unwrap();
        import_tool(Tool::Codex, &[Tool::Claude], &paths).unwrap();
        let claude = read_tool(Tool::Claude, &paths).unwrap();
        assert!(claude.iter().any(|x| x.name == "docs"));
        assert!(claude.iter().any(|x| x.name == "codex-only"));
    }

    #[test]
    fn matrix_marks_presence_per_tool() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (paths, base) = temp_paths();
        let srv = server("alpha", "npx");
        write_tool(Tool::Claude, &paths, &[], &[srv.clone()]).unwrap();
        write_tool(Tool::Gemini, &paths, &[], &[srv]).unwrap();
        let tools = [Tool::Claude, Tool::Codex, Tool::Gemini];
        let m = matrix(&tools, &paths);
        assert_eq!(m.len(), 1, "{m:?}");
        assert_eq!(m[0].0, "alpha");
        assert_eq!(m[0].1, vec![true, false, true]);
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[test]
fn scan_project_mcp_finds_multiple_tools() {
    let dir = std::env::temp_dir().join(format!(
        "ns-mcp-project-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(dir.join(".codex")).unwrap();
    std::fs::create_dir_all(dir.join(".gemini")).unwrap();
    std::fs::create_dir_all(dir.join(".hermes")).unwrap();
    std::fs::write(dir.join(".mcp.json"), r#"{"mcpServers":{"a":{},"b":{}}}"#).unwrap();
    std::fs::write(
        dir.join(".codex/config.toml"),
        "[mcp_servers.zeta]\ncommand = \"npx\"\n[mcp_servers.alpha]\ncommand = \"npx\"\n",
    )
    .unwrap();
    std::fs::write(dir.join(".gemini/settings.json"), r#"{"mcpServers":{"g1":{}}}"#).unwrap();
    std::fs::write(dir.join(".hermes/config.yaml"), "mcp_servers:\n  h1:\n    command: x\n").unwrap();
    let found = scan_project_mcp(&dir);
    let claude = found.iter().find(|(t, _, _)| *t == Tool::Claude).unwrap();
    assert_eq!(claude.2, vec!["a", "b"]);
    let codex = found.iter().find(|(t, _, _)| *t == Tool::Codex).unwrap();
    assert_eq!(codex.2, vec!["alpha", "zeta"]);
    let gemini = found.iter().find(|(t, _, _)| *t == Tool::Gemini).unwrap();
    assert_eq!(gemini.2, vec!["g1"]);
    let hermes = found.iter().find(|(t, _, _)| *t == Tool::Hermes).unwrap();
    assert_eq!(hermes.2, vec!["h1"]);
    assert!(!found.iter().any(|(t, _, _)| *t == Tool::Kimi));
    let _ = std::fs::remove_dir_all(&dir);
}
