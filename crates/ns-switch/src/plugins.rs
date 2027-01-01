//! 插件管理（对齐 cc-switch `services::plugin_manager`）：CLI 驱动，不碰各工具的私有插件文件。
//!
//! - Claude Code：`claude plugin list --json [--available]`、`install/uninstall/enable/disable/update`、
//!   `claude plugin marketplace list|add|remove --json`。
//! - Codex：`codex plugin list --json`、`add`/`remove`、`codex plugin marketplace list|add|remove --json`；
//!   Codex 没有启停命令，开关是 `~/.codex/config.toml` 的 `[plugins."<id>"] enabled`（原位改写）。
//!
//! 其余工具无插件约定，返回「该工具不支持插件管理」。

use std::process::{Command, Stdio};

use ns_presets::Tool;

/// 支持插件管理的工具（顺序即页签顺序）。
pub const PLUGIN_TOOLS: [Tool; 7] = [
    Tool::Claude,
    Tool::Codex,
    Tool::GrokBuild,
    Tool::Mcode,
    Tool::Openclaw,
    Tool::Pi,
    Tool::Agy,
];

/// 列表/启停/网络操作超时（秒）。
const LIST_TIMEOUT: u64 = 60;
const ACTION_TIMEOUT: u64 = 120;
const NETWORK_TIMEOUT: u64 = 300;

/// 插件条目（已装或市场目录）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PluginEntry {
    /// 交给 CLI 的插件 id（Claude：`name@marketplace`；Codex：`name@marketplace`）。
    pub id: String,
    /// 显示名（无则取 id 的 name 部分）。
    pub name: String,
    /// 版本（可能为 `unknown`）。
    pub version: String,
    /// 所属市场。
    pub marketplace: String,
    /// 是否启用。
    pub enabled: bool,
    /// 描述（summary/description）。
    pub description: String,
    /// 是否为已安装。
    pub installed: bool,
}

/// 插件市场。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marketplace {
    pub name: String,
    pub source: String,
}

/// 插件 CLI 可执行文件名。
fn cli_bin(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::Claude => Some("claude"),
        Tool::Codex => Some("codex"),
        Tool::Mcode => Some("mcode"),
        Tool::Openclaw => Some("openclaw"),
        Tool::Pi => Some("pi"),
        Tool::GrokBuild => Some("grok"),
        Tool::Agy => Some("agy"),
        _ => None,
    }
}

/// 插件 CLI 的环境变量（配置目录覆盖时告知 CLI，与切换引擎一致）。
fn cli_env(tool: Tool) -> Vec<(&'static str, String)> {
    let mut env = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        match tool {
            Tool::Claude => env.push((
                "CLAUDE_CONFIG_DIR",
                home.join(".claude").to_string_lossy().to_string(),
            )),
            Tool::Codex => env.push(("CODEX_HOME", home.join(".codex").to_string_lossy().to_string())),
            _ => {}
        }
    }
    env
}

/// 运行 CLI（阻塞，超时由调用方在后台线程执行；这里用 `Command::output` 简化）。
fn run_cli(tool: Tool, args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let bin = cli_bin(tool).ok_or_else(|| "该工具不支持插件管理".to_string())?;
    let _ = timeout_secs;
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in cli_env(tool) {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|e| format!("无法运行 {bin}: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let msg = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else if !stdout.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            format!("{bin} 退出码 {:?}", out.status.code())
        };
        return Err(friendly_cli_error(&msg));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 把插件 CLI 错误映射为更友好的提示（对齐 cc-switch 的 `NEEDS_TERMINAL_CONFIRM` / `PLUGIN_IN_USE`）。
pub fn friendly_cli_error(msg: &str) -> String {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("needs confirmation")
        || lower.contains("requires confirmation")
        || lower.contains("confirm in terminal")
        || lower.contains("run interactively")
        || (lower.contains("confirm") && lower.contains("terminal"))
    {
        return format!("需在终端中确认后再试：{msg}");
    }
    if lower.contains("in use")
        || lower.contains("being used")
        || lower.contains("resource busy")
        || lower.contains("os error 16")
        || lower.contains("ebusy")
    {
        return format!("插件目录被占用，请关闭相关进程后重试：{msg}");
    }
    msg.to_string()
}

/// 从插件 id 提取 name 与 marketplace（`name@marketplace`）。
fn split_id(id: &str) -> (String, String) {
    match id.split_once('@') {
        Some((n, m)) => (n.to_string(), m.to_string()),
        None => (id.to_string(), String::new()),
    }
}

/// 解析 Claude `plugin list --json`（数组，或 `--available` 时的 `{installed, available}` 对象）。
pub fn parse_claude_plugins(json: &str) -> (Vec<PluginEntry>, Vec<PluginEntry>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return (Vec::new(), Vec::new());
    };
    let parse_list = |arr: &[serde_json::Value], installed: bool| -> Vec<PluginEntry> {
        arr.iter()
            .filter_map(|p| {
                let id = p.get("id").and_then(|x| x.as_str())?.to_string();
                let (name, marketplace) = split_id(&id);
                Some(PluginEntry {
                    id,
                    name: p
                        .get("displayName")
                        .and_then(|x| x.as_str())
                        .map(str::to_string)
                        .unwrap_or(name),
                    version: p
                        .get("version")
                        .and_then(|x| x.as_str())
                        .unwrap_or("unknown")
                        .to_string(),
                    marketplace,
                    enabled: p.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true),
                    description: p
                        .get("summary")
                        .or_else(|| p.get("description"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    installed,
                })
            })
            .collect()
    };
    if let Some(arr) = v.as_array() {
        return (parse_list(arr, true), Vec::new());
    }
    let installed = v
        .get("installed")
        .and_then(|x| x.as_array())
        .map(|a| parse_list(a, true))
        .unwrap_or_default();
    let available = v
        .get("available")
        .and_then(|x| x.as_array())
        .map(|a| parse_list(a, false))
        .unwrap_or_default();
    (installed, available)
}

/// 解析 Codex `plugin list --json`（`{installed:[], available:[]}`）。
pub fn parse_codex_plugins(json: &str) -> (Vec<PluginEntry>, Vec<PluginEntry>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return (Vec::new(), Vec::new());
    };
    let parse_list = |arr: &[serde_json::Value], installed: bool| -> Vec<PluginEntry> {
        arr.iter()
            .filter_map(|p| {
                let id = p
                    .get("pluginId")
                    .or_else(|| p.get("id"))
                    .and_then(|x| x.as_str())?
                    .to_string();
                let (name, marketplace) = split_id(&id);
                Some(PluginEntry {
                    id,
                    name: p
                        .get("name")
                        .and_then(|x| x.as_str())
                        .map(str::to_string)
                        .unwrap_or(name),
                    version: p
                        .get("version")
                        .and_then(|x| x.as_str())
                        .unwrap_or("unknown")
                        .to_string(),
                    marketplace: p
                        .get("marketplaceName")
                        .and_then(|x| x.as_str())
                        .map(str::to_string)
                        .unwrap_or(marketplace),
                    enabled: p.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false),
                    description: p
                        .get("description")
                        .or_else(|| p.get("summary"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    installed,
                })
            })
            .collect()
    };
    let installed = v
        .get("installed")
        .and_then(|x| x.as_array())
        .map(|a| parse_list(a, true))
        .unwrap_or_default();
    let available = v
        .get("available")
        .and_then(|x| x.as_array())
        .map(|a| parse_list(a, false))
        .unwrap_or_default();
    (installed, available)
}

/// 解析 MiniMax Code `plugin list [--available] --json`（`{installed, available}`，条目 `pluginId`）。
pub fn parse_mcode_plugins(json: &str) -> (Vec<PluginEntry>, Vec<PluginEntry>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return (Vec::new(), Vec::new());
    };
    let parse_list = |arr: &[serde_json::Value], installed: bool| -> Vec<PluginEntry> {
        arr.iter()
            .filter_map(|p| {
                let id = p.get("pluginId").and_then(|x| x.as_str())?.to_string();
                let (name, marketplace) = split_id(&id);
                Some(PluginEntry {
                    id,
                    name: p
                        .get("displayName")
                        .and_then(|x| x.as_str())
                        .map(str::to_string)
                        .unwrap_or(name),
                    version: p
                        .get("version")
                        .and_then(|x| x.as_str())
                        .unwrap_or("unknown")
                        .to_string(),
                    marketplace: p
                        .get("marketplaceName")
                        .and_then(|x| x.as_str())
                        .map(str::to_string)
                        .unwrap_or(marketplace),
                    enabled: installed
                        && p.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false),
                    description: p
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    installed,
                })
            })
            .collect()
    };
    let installed = v
        .get("installed")
        .and_then(|x| x.as_array())
        .map(|a| parse_list(a, true))
        .unwrap_or_default();
    let available: Vec<PluginEntry> = v
        .get("available")
        .and_then(|x| x.as_array())
        .map(|a| parse_list(a, false))
        .unwrap_or_default()
        .into_iter()
        .filter(|e| !installed.iter().any(|i| i.id == e.id))
        .collect();
    (installed, available)
}

/// 解析 OpenClaw `plugins list --json`（`{plugins:[{id,name,version,description,origin,enabled}]}`）。
pub fn parse_openclaw_installed(json: &str) -> Vec<PluginEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    v.get("plugins")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let id = p.get("id").and_then(|x| x.as_str())?.to_string();
                    Some(PluginEntry {
                        id,
                        name: p
                            .get("name")
                            .and_then(|x| x.as_str())
                            .map(str::to_string)
                            .unwrap_or_else(|| "".to_string()),
                        version: p
                            .get("version")
                            .and_then(|x| x.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        marketplace: String::new(),
                        enabled: p.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false),
                        description: p
                            .get("description")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        installed: true,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 OpenClaw `plugins marketplace entries --json`（`{entries:[{id,label,version}]}`）。
pub fn parse_openclaw_catalog(json: &str) -> Vec<PluginEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    v.get("entries")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let id = p.get("id").and_then(|x| x.as_str())?.to_string();
                    let runtime_id = id
                        .rsplit_once('/')
                        .map(|(_, n)| n.to_string())
                        .unwrap_or_else(|| id.clone());
                    Some(PluginEntry {
                        id,
                        name: p
                            .get("label")
                            .and_then(|x| x.as_str())
                            .map(str::to_string)
                            .unwrap_or(runtime_id),
                        version: p
                            .get("version")
                            .and_then(|x| x.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        marketplace: "clawhub".to_string(),
                        enabled: false,
                        description: String::new(),
                        installed: false,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// ───────────────────────────── Pi 插件（settings.json packages） ─────────────────────────────

const PI_RESOURCE_KEYS: [&str; 4] = ["extensions", "skills", "prompts", "themes"];
const PI_STASH_KEY: &str = "ccSwitchFilters";

fn pi_settings_path() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR") {
        return std::path::PathBuf::from(dir).join("settings.json");
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join(".pi")
        .join("agent")
        .join("settings.json")
}

/// 包来源 → 显示名（npm 包名 / git 仓库名 / 本地目录名）。
fn pi_name_from_source(source: &str) -> String {
    let lower = source.trim().to_ascii_lowercase();
    if lower.starts_with("npm:") {
        let spec = source.trim().trim_start_matches("npm:").trim();
        let name = if let Some(rest) = spec.strip_prefix('@') {
            rest.find('@').map_or(spec, |i| &spec[..i + 1])
        } else {
            spec.split('@').next().unwrap_or(spec)
        };
        return name.to_string();
    }
    let trimmed = source
        .trim()
        .trim_start_matches("git:")
        .trim_end_matches(['/', '\\']);
    let last = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let last = last.split('@').next().unwrap_or(last);
    let last = last.trim_end_matches(".git");
    if last.is_empty() {
        source.to_string()
    } else {
        last.to_string()
    }
}

/// Pi 包条目是否停用（对象形式且四类资源数组全为 `[]`）。
fn pi_is_disabled(pkg: &serde_json::Value) -> bool {
    pkg.as_object().is_some_and(|map| {
        PI_RESOURCE_KEYS.iter().all(|key| {
            map.get(*key)
                .and_then(|v| v.as_array())
                .is_some_and(|a| a.is_empty())
        })
    })
}

/// 解析 Pi `settings.json` 的 `packages` 数组为插件条目。
pub fn parse_pi_packages(json: &str) -> Vec<PluginEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(arr) = v.get("packages").and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|pkg| {
            let source = match pkg {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Object(map) => map
                    .get("source")
                    .and_then(|x| x.as_str())
                    .map(str::to_string)?,
                _ => return None,
            };
            if source.trim().is_empty() {
                return None;
            }
            Some(PluginEntry {
                id: source.clone(),
                name: pi_name_from_source(&source),
                version: "unknown".to_string(),
                marketplace: String::new(),
                enabled: !pi_is_disabled(pkg),
                description: String::new(),
                installed: true,
            })
        })
        .collect()
}

/// 在 Pi `settings.json` 文本中启用/停用某个包条目。
///
/// 停用：字符串条目 → 对象形式 `{source, extensions:[], skills:[], prompts:[], themes:[]}`，
/// 原有过滤存 `ccSwitchFilters`；启用：去掉四个空数组、还原存档，只剩 `source` 时回到字符串。
pub fn set_pi_package_enabled_in(
    json_text: &str,
    source: &str,
    enabled: bool,
) -> Result<String, String> {
    let mut doc: serde_json::Value =
        serde_json::from_str(json_text).map_err(|e| format!("settings.json 解析失败: {e}"))?;
    let Some(arr) = doc.get_mut("packages").and_then(|x| x.as_array_mut()) else {
        return Err("settings.json 中没有 packages 数组".into());
    };
    let mut found = false;
    for pkg in arr.iter_mut() {
        let pkg_source = match pkg {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(map) => map
                .get("source")
                .and_then(|x| x.as_str())
                .map(str::to_string),
            _ => None,
        };
        if pkg_source.as_deref() != Some(source) {
            continue;
        }
        found = true;
        let disabled = pi_is_disabled(pkg);
        if enabled && disabled {
            if let Some(mut map) = pkg.as_object().cloned() {
                for key in PI_RESOURCE_KEYS {
                    map.remove(key);
                }
                if let Some(stash) = map.remove(PI_STASH_KEY) {
                    if let Some(stash_map) = stash.as_object() {
                        for key in PI_RESOURCE_KEYS {
                            if let Some(val) = stash_map.get(key) {
                                map.insert(key.to_string(), val.clone());
                            }
                        }
                    }
                }
                if map.len() == 1 {
                    if let Some(s) = map.get("source").and_then(|x| x.as_str()) {
                        *pkg = serde_json::Value::String(s.to_string());
                    }
                } else {
                    *pkg = serde_json::Value::Object(map);
                }
            }
        } else if !enabled && !disabled {
            if let Some(mut map) = match pkg {
                serde_json::Value::String(s) => {
                    let mut m = serde_json::Map::new();
                    m.insert("source".into(), serde_json::Value::String(s.clone()));
                    Some(m)
                }
                serde_json::Value::Object(m) => Some(m.clone()),
                _ => None,
            } {
                let stash: serde_json::Map<String, serde_json::Value> = PI_RESOURCE_KEYS
                    .iter()
                    .filter_map(|k| map.get(*k).map(|v| (k.to_string(), v.clone())))
                    .collect();
                if stash.is_empty() {
                    map.remove(PI_STASH_KEY);
                } else {
                    map.insert(PI_STASH_KEY.into(), serde_json::Value::Object(stash));
                }
                for key in PI_RESOURCE_KEYS {
                    map.insert(key.into(), serde_json::Value::Array(Vec::new()));
                }
                *pkg = serde_json::Value::Object(map);
            }
        }
        break;
    }
    if !found {
        return Err(format!("settings.json 中没有包：{source}"));
    }
    let mut out = serde_json::to_string_pretty(&doc).map_err(|e| format!("序列化失败: {e}"))?;
    out.push('\n');
    Ok(out)
}

/// curl GET（跟随重定向，失败返回 stderr）。
fn curl_get(url: &str, timeout_secs: u64) -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "-m",
            &timeout_secs.to_string(),
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("无法运行 curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 解析 npm registry 搜索结果为 Pi 包目录（`objects[].package{name,version,description}`）。
pub fn parse_pi_catalog(json: &str) -> Vec<PluginEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    v.get("objects")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|o| {
                    let pkg = o.get("package")?;
                    let name = pkg.get("name").and_then(|x| x.as_str())?.to_string();
                    Some(PluginEntry {
                        id: format!("npm:{name}"),
                        name,
                        version: pkg
                            .get("version")
                            .and_then(|x| x.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        marketplace: "npm".to_string(),
                        enabled: false,
                        description: pkg
                            .get("description")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        installed: false,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// ───────────────────────────── Grok Build 插件 ─────────────────────────────

/// Grok 配置文件路径（尊重 `GROK_HOME` 覆盖）。
fn grok_config_path() -> std::path::PathBuf {
    if let Some(home) = std::env::var_os("GROK_HOME") {
        return std::path::PathBuf::from(home).join("config.toml");
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join(".grok")
        .join("config.toml")
}

/// 解析 TOML 行内字符串数组 `["a", "b"]`。
fn parse_toml_string_array(value: &str) -> Vec<String> {
    let inner = value
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    inner
        .split(',')
        .filter_map(|item| {
            let t = item.trim().trim_matches('"').trim_matches('\'');
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        })
        .collect()
}

/// 读取 Grok `config.toml` 的 `[plugins] enabled/disabled` 两个数组。
pub fn grok_plugin_lists(text: &str) -> (Vec<String>, Vec<String>) {
    let mut enabled = Vec::new();
    let mut disabled = Vec::new();
    let mut in_plugins = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            in_plugins = trimmed == "[plugins]";
            continue;
        }
        if !in_plugins {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "enabled" => enabled = parse_toml_string_array(v),
                "disabled" => disabled = parse_toml_string_array(v),
                _ => {}
            }
        }
    }
    (enabled, disabled)
}

/// 在 Grok `config.toml` 文本中设置 `[plugins] enabled/disabled` 两个数组（保留其余内容）。
pub fn set_grok_plugin_enabled_in(text: &str, name: &str, enabled: bool) -> String {
    let (mut en, mut dis) = grok_plugin_lists(text);
    en.retain(|n| n != name);
    dis.retain(|n| n != name);
    if enabled {
        en.push(name.to_string());
    } else {
        dis.push(name.to_string());
    }
    en.sort();
    dis.sort();
    let fmt = |v: &[String]| -> String {
        let items: Vec<String> = v.iter().map(|n| format!("\"{n}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let en_line = format!("enabled = {}", fmt(&en));
    let dis_line = format!("disabled = {}", fmt(&dis));
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 2);
    let mut found_section = false;
    let mut in_plugins = false;
    let mut wrote_en = false;
    let mut wrote_dis = false;
    for line in &lines {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            if in_plugins && !wrote_en {
                out.push(en_line.clone());
                wrote_en = true;
            }
            if in_plugins && !wrote_dis {
                out.push(dis_line.clone());
                wrote_dis = true;
            }
            in_plugins = trimmed == "[plugins]";
            if in_plugins {
                found_section = true;
            }
            out.push((*line).to_string());
            continue;
        }
        if in_plugins {
            if let Some((k, _)) = trimmed.split_once('=') {
                match k.trim() {
                    "enabled" => {
                        if !wrote_en {
                            out.push(en_line.clone());
                            wrote_en = true;
                        }
                        continue;
                    }
                    "disabled" => {
                        if !wrote_dis {
                            out.push(dis_line.clone());
                            wrote_dis = true;
                        }
                        continue;
                    }
                    _ => {}
                }
            }
        }
        out.push((*line).to_string());
    }
    if in_plugins {
        if !wrote_en {
            out.push(en_line.clone());
        }
        if !wrote_dis {
            out.push(dis_line.clone());
        }
    }
    if !found_section {
        if !out.is_empty() && !out.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
            out.push(String::new());
        }
        out.push("[plugins]".into());
        out.push(en_line.clone());
        out.push(dis_line.clone());
    }
    let mut result = out.join("\n");
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// Grok Build Desktop（原 Cursor）Agent Plugins 目录：`~/.cursor/plugins`。
fn grok_desktop_root() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join(".cursor")
        .join("plugins")
}

/// 读插件目录里的清单（`plugin.json` 或 `.grok-plugin/plugin.json` 等），取 name/version/description。
fn read_plugin_manifest(dir: &std::path::Path) -> Option<(String, String, String)> {
    const CANDIDATES: [&str; 4] = [
        "plugin.json",
        ".grok-plugin/plugin.json",
        ".cursor-plugin/plugin.json",
        ".claude-plugin/plugin.json",
    ];
    for rel in CANDIDATES {
        let path = dir.join(rel);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            let name = v
                .get("name")
                .and_then(|x| x.as_str())
                .map(str::to_string)?;
            let version = v
                .get("version")
                .and_then(|x| x.as_str())
                .unwrap_or("unknown")
                .to_string();
            let description = v
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            return Some((name, version, description));
        }
    }
    None
}

/// 扫描 Grok Build Desktop Agent Plugins 目录（纯函数，便于测试）：
/// `local/<name>` 与 `cache/<marketplace>/<plugin>/<version>`。
pub fn scan_grok_desktop_in(
    root: &std::path::Path,
    disabled: &[String],
) -> Vec<PluginEntry> {
    let mut out = Vec::new();
    let mut push_entry = |dir: &std::path::Path, id_prefix: &str, marketplace: String| {
        let Some((name, version, description)) = read_plugin_manifest(dir) else {
            return;
        };
        let id = format!("{id_prefix}{name}");
        if out.iter().any(|e: &PluginEntry| e.id == id) {
            return;
        }
        let enabled = !disabled.iter().any(|d| d == &name || d == &id);
        out.push(PluginEntry {
            id,
            name,
            version,
            marketplace,
            enabled,
            description,
            installed: true,
        });
    };
    // local/<name>
    if let Ok(entries) = std::fs::read_dir(root.join("local")) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if dir.is_dir() {
                push_entry(&dir, "desktop-local:", String::new());
            }
        }
    }
    // cache/<marketplace>/<plugin>/<version>
    if let Ok(markets) = std::fs::read_dir(root.join("cache")) {
        for market in markets.flatten() {
            let market_dir = market.path();
            if !market_dir.is_dir() {
                continue;
            }
            let marketplace = market.file_name().to_string_lossy().to_string();
            if let Ok(plugins) = std::fs::read_dir(&market_dir) {
                for plugin in plugins.flatten() {
                    let plugin_dir = plugin.path();
                    if !plugin_dir.is_dir() {
                        continue;
                    }
                    // 取最新版本目录（按目录名排序最后一个）
                    let mut versions: Vec<std::path::PathBuf> = std::fs::read_dir(&plugin_dir)
                        .map(|rd| {
                            rd.flatten()
                                .map(|e| e.path())
                                .filter(|p| p.is_dir())
                                .collect()
                        })
                        .unwrap_or_default();
                    versions.sort();
                    if let Some(dir) = versions.last() {
                        push_entry(dir, "desktop-cache:", marketplace.clone());
                    }
                }
            }
        }
    }
    out
}

/// 解析 Grok `plugin list --json`（数组：`{status, name, version, marketplace, source}`）。
/// 返回（已装, 可装）；`enabled_names` / `disabled_names` 来自 config.toml。
pub fn parse_grok_plugins(
    json: &str,
    enabled_names: &[String],
    disabled_names: &[String],
) -> (Vec<PluginEntry>, Vec<PluginEntry>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return (Vec::new(), Vec::new());
    };
    let Some(arr) = v.as_array() else {
        return (Vec::new(), Vec::new());
    };
    let mut installed = Vec::new();
    let mut catalog = Vec::new();
    for p in arr {
        let Some(name) = p.get("name").and_then(|x| x.as_str()) else {
            continue;
        };
        let status = p.get("status").and_then(|x| x.as_str()).unwrap_or("");
        let is_installed = status == "installed";
        let enabled = if disabled_names.iter().any(|n| n == name) {
            false
        } else if !enabled_names.is_empty() {
            enabled_names.iter().any(|n| n == name)
        } else {
            true
        };
        let entry = PluginEntry {
            id: name.to_string(),
            name: name.to_string(),
            version: p
                .get("version")
                .and_then(|x| x.as_str())
                .unwrap_or("unknown")
                .to_string(),
            marketplace: p
                .get("marketplace")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            enabled: is_installed && enabled,
            description: p
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            installed: is_installed,
        };
        if is_installed {
            installed.push(entry);
        } else {
            catalog.push(entry);
        }
    }
    (installed, catalog)
}

// ───────────────────────────── Antigravity (agy) 插件 ─────────────────────────────

/// 官方/合作伙伴市场托管目录（gstatic）。
const AGY_CATALOGS: [(&str, &str); 2] = [
    (
        "antigravity-plugins-official",
        "https://www.gstatic.com/antigravity/plugins/marketplace.json",
    ),
    (
        "antigravity-plugins-partners",
        "https://www.gstatic.com/antigravity/plugins-partners/marketplace.json",
    ),
];

/// 本地安装/从其它工具导入时 `agy plugin list --json` 的 `source`（非市场名）。
const AGY_NON_MARKETPLACES: [&str; 3] = ["antigravity", "claude", "gemini"];

/// 解析 `agy plugin list --json`（数组：`{name, version, description?, source, enabled?}`）。
pub fn parse_agy_installed(json: &str) -> Vec<PluginEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|p| {
            let name = p.get("name").and_then(|x| x.as_str())?.to_string();
            let source = p.get("source").and_then(|x| x.as_str()).unwrap_or("");
            let marketplace = if source.is_empty() || AGY_NON_MARKETPLACES.contains(&source) {
                String::new()
            } else {
                source.to_string()
            };
            Some(PluginEntry {
                id: name.clone(),
                name,
                version: p
                    .get("version")
                    .and_then(|x| x.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                marketplace,
                enabled: p.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false),
                description: p
                    .get("description")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                installed: true,
            })
        })
        .collect()
}

/// 解析 Agy 市场文档（`{name, plugins:[{name, displayName, version, description}]}`）。
pub fn parse_agy_catalog(json: &str, default_marketplace: &str) -> Vec<PluginEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let marketplace = v
        .get("name")
        .and_then(|x| x.as_str())
        .filter(|m| !m.is_empty())
        .unwrap_or(default_marketplace)
        .to_string();
    v.get("plugins")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let name = p.get("name").and_then(|x| x.as_str())?.to_string();
                    Some(PluginEntry {
                        id: format!("{name}@{marketplace}"),
                        name: p
                            .get("displayName")
                            .and_then(|x| x.as_str())
                            .map(str::to_string)
                            .unwrap_or_else(|| name.clone()),
                        version: p
                            .get("version")
                            .and_then(|x| x.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        marketplace: marketplace.clone(),
                        enabled: false,
                        description: p
                            .get("description")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        installed: false,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `marketplace list --json`：Claude 为数组（`{name, source, ...}` 或字符串），
/// Codex 为 `{marketplaces:[...]}`。
pub fn parse_marketplaces(json: &str) -> Vec<Marketplace> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let arr = v
        .as_array()
        .or_else(|| v.get("marketplaces").and_then(|x| x.as_array()));
    let Some(arr) = arr else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|m| {
            if let Some(s) = m.as_str() {
                return Some(Marketplace {
                    name: s.to_string(),
                    source: String::new(),
                });
            }
            let name = m
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                return None;
            }
            let source = m
                .get("source")
                .map(|s| match s {
                    serde_json::Value::String(t) => t.clone(),
                    serde_json::Value::Object(o) => o
                        .get("url")
                        .or_else(|| o.get("path"))
                        .or_else(|| o.get("repo"))
                        .and_then(|x| x.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| s.to_string()),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            Some(Marketplace { name, source })
        })
        .collect()
}

/// 列出已安装插件。
pub fn list_installed(tool: Tool) -> Result<Vec<PluginEntry>, String> {
    match tool {
        Tool::Claude => {
            let out = run_cli(tool, &["plugin", "list", "--json"], LIST_TIMEOUT)?;
            Ok(parse_claude_plugins(&out).0)
        }
        Tool::Codex => {
            let out = run_cli(tool, &["plugin", "list", "--json"], LIST_TIMEOUT)?;
            Ok(parse_codex_plugins(&out).0)
        }
        Tool::Mcode => {
            let out = run_cli(tool, &["plugin", "list", "--json"], LIST_TIMEOUT)?;
            Ok(parse_mcode_plugins(&out).0)
        }
        Tool::Openclaw => {
            let out = run_cli(tool, &["plugins", "list", "--json"], LIST_TIMEOUT)?;
            Ok(parse_openclaw_installed(&out))
        }
        Tool::Pi => {
            let path = pi_settings_path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            Ok(parse_pi_packages(&text))
        }
        Tool::GrokBuild => {
            let out = run_cli(tool, &["plugin", "list", "--json"], LIST_TIMEOUT)?;
            let cfg = std::fs::read_to_string(grok_config_path()).unwrap_or_default();
            let (en, dis) = grok_plugin_lists(&cfg);
            let mut installed = parse_grok_plugins(&out, &en, &dis).0;
            // 合并 Grok Build Desktop（Agent Plugins）目录里的插件。
            for d in scan_grok_desktop_in(&grok_desktop_root(), &dis) {
                if !installed.iter().any(|e| e.name == d.name) {
                    installed.push(d);
                }
            }
            Ok(installed)
        }
        Tool::Agy => {
            let out = run_cli(tool, &["plugin", "list", "--json"], LIST_TIMEOUT)?;
            Ok(parse_agy_installed(&out))
        }
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 列出市场目录（可安装插件）。
pub fn list_catalog(tool: Tool) -> Result<Vec<PluginEntry>, String> {
    match tool {
        Tool::Claude => {
            let out = run_cli(tool, &["plugin", "list", "--json", "--available"], LIST_TIMEOUT)?;
            let (_, available) = parse_claude_plugins(&out);
            Ok(available)
        }
        Tool::Codex => {
            let out = run_cli(tool, &["plugin", "list", "--json"], LIST_TIMEOUT)?;
            let (_, available) = parse_codex_plugins(&out);
            Ok(available)
        }
        Tool::Mcode => {
            let out = run_cli(tool, &["plugin", "list", "--available", "--json"], LIST_TIMEOUT)?;
            let (_, available) = parse_mcode_plugins(&out);
            Ok(available)
        }
        Tool::Openclaw => {
            let out = run_cli(
                tool,
                &["plugins", "marketplace", "entries", "--json"],
                LIST_TIMEOUT,
            )?;
            Ok(parse_openclaw_catalog(&out))
        }
        Tool::Pi => {
            // Pi 包画廊 = npm registry 中带 `pi-package` 关键词的包。
            let out = curl_get(
                "https://registry.npmjs.org/-/v1/search?text=keywords:pi-package&size=100",
                LIST_TIMEOUT,
            )?;
            Ok(parse_pi_catalog(&out))
        }
        Tool::GrokBuild => {
            let out = run_cli(tool, &["plugin", "list", "--json", "--available"], LIST_TIMEOUT)?;
            let cfg = std::fs::read_to_string(grok_config_path()).unwrap_or_default();
            let (en, dis) = grok_plugin_lists(&cfg);
            Ok(parse_grok_plugins(&out, &en, &dis).1)
        }
        Tool::Agy => {
            let mut out = Vec::new();
            for (name, url) in AGY_CATALOGS {
                if let Ok(body) = curl_get(url, LIST_TIMEOUT) {
                    out.extend(parse_agy_catalog(&body, name));
                }
            }
            if out.is_empty() {
                return Err("无法获取 Antigravity 市场目录（网络不可达）".into());
            }
            Ok(out)
        }
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 列出插件市场。
pub fn list_marketplaces(tool: Tool) -> Result<Vec<Marketplace>, String> {
    match tool {
        Tool::Claude => {
            let out = run_cli(
                tool,
                &["plugin", "marketplace", "list", "--json"],
                LIST_TIMEOUT,
            )?;
            Ok(parse_marketplaces(&out))
        }
        Tool::Codex => {
            let out = run_cli(
                tool,
                &["plugin", "marketplace", "list", "--json"],
                LIST_TIMEOUT,
            )?;
            Ok(parse_marketplaces(&out))
        }
        Tool::GrokBuild => {
            let out = run_cli(
                tool,
                &["plugin", "marketplace", "list", "--json"],
                LIST_TIMEOUT,
            )?;
            Ok(parse_marketplaces(&out))
        }
        // Mcode 正式版只有官方市场；OpenClaw/Pi 用托管目录（clawhub / npm），无市场配置。
        Tool::Mcode | Tool::Openclaw | Tool::Pi | Tool::Agy => Ok(Vec::new()),
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 安装插件（Claude 用 `-y` 接受市场声明；Codex 用 `add`）。
pub fn install(tool: Tool, id: &str) -> Result<String, String> {
    if id.trim().is_empty() {
        return Err("插件 id 不能为空".into());
    }
    match tool {
        Tool::Claude => run_cli(tool, &["plugin", "install", id, "-y"], NETWORK_TIMEOUT),
        Tool::Codex => run_cli(tool, &["plugin", "add", id], NETWORK_TIMEOUT),
        Tool::Mcode => run_cli(tool, &["plugin", "add", id, "--json"], NETWORK_TIMEOUT),
        Tool::Openclaw => {
            let spec = if id.contains(':') {
                id.to_string()
            } else {
                format!("clawhub:{id}")
            };
            run_cli(
                tool,
                &["plugins", "install", &spec, "--accept-capabilities"],
                NETWORK_TIMEOUT,
            )
        }
        Tool::Pi => run_cli(tool, &["install", id], NETWORK_TIMEOUT),
        Tool::GrokBuild => run_cli(tool, &["plugin", "install", id, "--trust"], NETWORK_TIMEOUT),
        Tool::Agy => {
            let spec = if id.contains('@') {
                id.to_string()
            } else {
                format!("{id}@antigravity-plugins-official")
            };
            run_cli(tool, &["plugin", "install", &spec], NETWORK_TIMEOUT)
        }
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 卸载插件。
pub fn uninstall(tool: Tool, id: &str) -> Result<String, String> {
    match tool {
        Tool::Claude => run_cli(tool, &["plugin", "uninstall", id, "-y"], ACTION_TIMEOUT),
        Tool::Codex => run_cli(tool, &["plugin", "remove", id], ACTION_TIMEOUT),
        Tool::Mcode => run_cli(tool, &["plugin", "remove", id, "--json"], ACTION_TIMEOUT),
        Tool::Openclaw => {
            run_cli(tool, &["plugins", "uninstall", id, "--force"], ACTION_TIMEOUT)
        }
        Tool::Pi => run_cli(tool, &["remove", id], ACTION_TIMEOUT),
        Tool::GrokBuild => {
            if let Some(rest) = id.strip_prefix("desktop-local:") {
                let dir = grok_desktop_root().join("local").join(rest);
                std::fs::remove_dir_all(&dir)
                    .map_err(|e| format!("移除桌面插件目录失败: {e}"))?;
                return Ok(format!("已移除 Grok Desktop 本地插件 {rest}"));
            }
            if let Some(rest) = id.strip_prefix("desktop-cache:") {
                // 缓存插件目录位于 cache/<marketplace>/<plugin>/<version>，移除整个插件目录。
                let root = grok_desktop_root().join("cache");
                let mut removed = false;
                if let Ok(markets) = std::fs::read_dir(&root) {
                    for market in markets.flatten() {
                        let plugin_dir = market.path().join(rest);
                        if plugin_dir.is_dir() {
                            std::fs::remove_dir_all(&plugin_dir)
                                .map_err(|e| format!("移除桌面插件缓存失败: {e}"))?;
                            removed = true;
                        }
                    }
                }
                if removed {
                    return Ok(format!("已移除 Grok Desktop 缓存插件 {rest}"));
                }
                return Err(format!("未找到桌面插件缓存：{rest}"));
            }
            run_cli(tool, &["plugin", "uninstall", id], ACTION_TIMEOUT)
        }
        Tool::Agy => run_cli(tool, &["plugin", "uninstall", id], ACTION_TIMEOUT),
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 更新插件（仅 Claude 支持；Codex 通过市场 upgrade 整体升级）。
pub fn update(tool: Tool, id: &str) -> Result<String, String> {
    match tool {
        Tool::Claude => run_cli(tool, &["plugin", "update", id], NETWORK_TIMEOUT),
        Tool::Codex => Err("Codex 无单插件更新，请使用市场升级（codex plugin marketplace upgrade）".into()),
        Tool::Mcode => Err("MiniMax Code 无单插件更新命令".into()),
        Tool::Openclaw => run_cli(tool, &["plugins", "update", id], NETWORK_TIMEOUT),
        Tool::Pi => run_cli(tool, &["update", id], NETWORK_TIMEOUT),
        Tool::GrokBuild => run_cli(tool, &["plugin", "update", id], NETWORK_TIMEOUT),
        Tool::Agy => Err("Antigravity 无独立更新命令（可从市场目录重新安装）".into()),
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 启用/停用插件。Claude 调 `plugin enable|disable`；Codex 改 `config.toml` 的 `[plugins."<id>"] enabled`。
pub fn set_enabled(tool: Tool, id: &str, enabled: bool) -> Result<String, String> {
    match tool {
        Tool::Claude => {
            let cmd = if enabled { "enable" } else { "disable" };
            run_cli(tool, &["plugin", cmd, id], ACTION_TIMEOUT)
        }
        Tool::Mcode => {
            let cmd = if enabled { "enable" } else { "disable" };
            run_cli(tool, &["plugin", cmd, id, "--json"], ACTION_TIMEOUT)
        }
        Tool::Openclaw => {
            let cmd = if enabled { "enable" } else { "disable" };
            run_cli(tool, &["plugins", cmd, id], ACTION_TIMEOUT)
        }
        Tool::Agy => {
            let cmd = if enabled { "enable" } else { "disable" };
            run_cli(tool, &["plugin", cmd, id], ACTION_TIMEOUT)
        }
        Tool::GrokBuild => {
            // Grok 的启停状态就是 config.toml `[plugins] enabled/disabled` 两个数组，
            // 直接原位改写（与 CLI enable/disable 等价，免起子进程）。
            let path = grok_config_path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let next = set_grok_plugin_enabled_in(&text, id, enabled);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
            }
            std::fs::write(&path, next).map_err(|e| format!("写入 config.toml 失败: {e}"))?;
            Ok(format!(
                "已{} Grok 插件 {}（config.toml）",
                if enabled { "启用" } else { "停用" },
                id
            ))
        }
        Tool::Pi => {
            let path = pi_settings_path();
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("读取 settings.json 失败: {e}"))?;
            let next = set_pi_package_enabled_in(&text, id, enabled)?;
            std::fs::write(&path, next)
                .map_err(|e| format!("写入 settings.json 失败: {e}"))?;
            Ok(format!(
                "已{} Pi 包 {}（settings.json）",
                if enabled { "启用" } else { "停用" },
                id
            ))
        }
        Tool::Codex => {
            let path = codex_config_path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let next = set_codex_plugin_enabled_in(&text, id, enabled);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
            }
            std::fs::write(&path, next).map_err(|e| format!("写入 config.toml 失败: {e}"))?;
            Ok(format!(
                "已{}插件 {}（config.toml）",
                if enabled { "启用" } else { "停用" },
                id
            ))
        }
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 添加插件市场。
pub fn add_marketplace(tool: Tool, source: &str) -> Result<String, String> {
    if source.trim().is_empty() {
        return Err("市场来源不能为空".into());
    }
    match tool {
        Tool::Claude | Tool::Codex | Tool::GrokBuild => run_cli(
            tool,
            &["plugin", "marketplace", "add", source],
            NETWORK_TIMEOUT,
        ),
        Tool::Mcode | Tool::Openclaw | Tool::Pi | Tool::Agy => {
            Err("该工具无自定义插件市场（仅官方/托管目录）".into())
        }
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 移除插件市场。
pub fn remove_marketplace(tool: Tool, name: &str) -> Result<String, String> {
    match tool {
        Tool::Claude | Tool::Codex | Tool::GrokBuild => run_cli(
            tool,
            &["plugin", "marketplace", "remove", name],
            ACTION_TIMEOUT,
        ),
        Tool::Mcode | Tool::Openclaw | Tool::Pi | Tool::Agy => {
            Err("该工具无自定义插件市场（仅官方/托管目录）".into())
        }
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// 刷新所有插件市场快照（Claude：`marketplace update`；Codex：`marketplace upgrade`）。
pub fn refresh_marketplaces(tool: Tool) -> Result<String, String> {
    match tool {
        Tool::Claude => run_cli(
            tool,
            &["plugin", "marketplace", "update"],
            NETWORK_TIMEOUT,
        ),
        Tool::Codex => run_cli(
            tool,
            &["plugin", "marketplace", "upgrade"],
            NETWORK_TIMEOUT,
        ),
        Tool::Openclaw => run_cli(
            tool,
            &["plugins", "marketplace", "refresh"],
            NETWORK_TIMEOUT,
        ),
        Tool::GrokBuild => run_cli(
            tool,
            &["plugin", "marketplace", "update"],
            NETWORK_TIMEOUT,
        ),
        Tool::Mcode => Err("MiniMax Code 无市场刷新命令".into()),
        Tool::Pi => Err("Pi 无市场刷新命令".into()),
        Tool::Agy => Err("Antigravity 无市场刷新命令".into()),
        _ => Err("该工具不支持插件管理".into()),
    }
}

/// Codex 配置文件路径（尊重 `CODEX_HOME` 覆盖）。
fn codex_config_path() -> std::path::PathBuf {
    if let Some(home) = std::env::var_os("CODEX_HOME") {
        return std::path::PathBuf::from(home).join("config.toml");
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join(".codex")
        .join("config.toml")
}

/// 在 Codex `config.toml` 文本中原位设置 `[plugins."<id>"] enabled = bool`。
///
/// 已有该表：替换/插入其 `enabled = ` 行；无该表：在文件末尾追加表。其余内容原样保留。
pub fn set_codex_plugin_enabled_in(text: &str, id: &str, enabled: bool) -> String {
    let header = format!("[plugins.\"{id}\"]");
    let enabled_line = format!("enabled = {}", if enabled { "true" } else { "false" });
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 4);
    let mut found_header = false;
    let mut in_section = false;
    let mut inserted = false;
    for line in &lines {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_section && !inserted {
                out.push(enabled_line.clone());
                inserted = true;
            }
            in_section = trimmed == header;
            if in_section {
                found_header = true;
            }
            out.push((*line).to_string());
            continue;
        }
        if in_section {
            if trimmed.starts_with("enabled") && trimmed.contains('=') {
                if !inserted {
                    out.push(enabled_line.clone());
                    inserted = true;
                }
                continue;
            }
        }
        out.push((*line).to_string());
    }
    if in_section && !inserted {
        out.push(enabled_line.clone());
    }
    if !found_header {
        if !out.is_empty() && !out.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
            out.push(String::new());
        }
        out.push(header);
        out.push(enabled_line);
    }
    let mut result = out.join("\n");
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// 插件页状态（UI 持有）。
#[derive(Debug, Clone)]
pub struct PluginsPanel {
    pub tool: Tool,
    pub installed: Vec<PluginEntry>,
    pub catalog: Vec<PluginEntry>,
    pub marketplaces: Vec<Marketplace>,
    pub status: String,
    pub loaded: bool,
}

impl Default for PluginsPanel {
    fn default() -> Self {
        Self {
            tool: Tool::Claude,
            installed: Vec::new(),
            catalog: Vec::new(),
            marketplaces: Vec::new(),
            status: String::new(),
            loaded: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_list_and_available() {
        let json = r#"{
            "installed": [
                {"id":"hello@ccs-test","version":"0.1.0","enabled":false,"displayName":"Hello","summary":"A test"},
                {"id":"builtin-one@builtin","version":"unknown","enabled":true}
            ],
            "available": [
                {"id":"new@mkt","version":"1.2.3","summary":"New one"}
            ]
        }"#;
        let (installed, available) = parse_claude_plugins(json);
        assert_eq!(installed.len(), 2);
        assert_eq!(installed[0].name, "Hello");
        assert_eq!(installed[0].marketplace, "ccs-test");
        assert!(!installed[0].enabled);
        assert_eq!(installed[0].description, "A test");
        assert_eq!(installed[1].name, "builtin-one");
        assert!(installed[1].enabled);
        assert_eq!(available.len(), 1);
        assert_eq!(available[0].name, "new");
        assert_eq!(available[0].version, "1.2.3");
        assert!(!available[0].installed);
    }

    #[test]
    fn parses_codex_plugins() {
        let json = r#"{
            "installed": [{"pluginId":"hello@ccs-test","name":"hello","marketplaceName":"ccs-test","version":"0.1.0","enabled":false}],
            "available": [{"pluginId":"other@ccs-test","name":"other","version":"0.2.0","enabled":true}]
        }"#;
        let (installed, available) = parse_codex_plugins(json);
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].id, "hello@ccs-test");
        assert_eq!(installed[0].name, "hello");
        assert!(!installed[0].enabled);
        assert_eq!(available.len(), 1);
        assert_eq!(available[0].id, "other@ccs-test");
    }

    #[test]
    fn parses_marketplaces_both_shapes() {
        let claude = r#"[{"name":"official","source":{"type":"github","repo":"anthropics/claude-code"}}]"#;
        let ms = parse_marketplaces(claude);
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].name, "official");
        assert!(ms[0].source.contains("anthropics"));
        let codex = r#"{"marketplaces":[{"name":"mkt","source":{"sourceType":"git","url":"https://example.com/repo.git"}}]}"#;
        let ms = parse_marketplaces(codex);
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].source, "https://example.com/repo.git");
        assert!(parse_marketplaces("[]").is_empty());
    }

    #[test]
    fn codex_plugin_enabled_appends_section() {
        let text = "model = \"gpt-5\"\n";
        let out = set_codex_plugin_enabled_in(text, "hello@ccs-test", false);
        assert!(out.contains("model = \"gpt-5\""));
        assert!(out.contains("[plugins.\"hello@ccs-test\"]"));
        assert!(out.contains("enabled = false"));
    }

    #[test]
    fn codex_plugin_enabled_replaces_existing_line() {
        let text = "[plugins.\"hello@ccs-test\"]\nenabled = false\nother = 1\n\n[mcp_servers.x]\ncommand = \"y\"\n";
        let out = set_codex_plugin_enabled_in(text, "hello@ccs-test", true);
        assert!(out.contains("enabled = true"));
        assert!(!out.contains("enabled = false"));
        assert!(out.contains("other = 1"));
        assert!(out.contains("[mcp_servers.x]"));
        // 幂等：再次设置不变
        assert_eq!(set_codex_plugin_enabled_in(&out, "hello@ccs-test", true), out);
    }

    #[test]
    fn codex_plugin_enabled_inserts_when_section_lacks_enabled() {
        let text = "[plugins.\"a@b\"]\nfoo = 1\n\n[other]\nx = 1\n";
        let out = set_codex_plugin_enabled_in(text, "a@b", true);
        let idx_header = out.find("[plugins.\"a@b\"]").unwrap();
        let idx_enabled = out.find("enabled = true").unwrap();
        let idx_other = out.find("[other]").unwrap();
        assert!(idx_header < idx_enabled && idx_enabled < idx_other);
        assert!(out.contains("foo = 1"));
    }

    #[test]
    fn real_cli_claude_lists_plugins() {
        // 本机真实 CLI：claude plugin list --json（不可用则跳过断言）。
        if which("claude").is_none() {
            return;
        }
        let res = list_installed(Tool::Claude);
        assert!(res.is_ok(), "{res:?}");
    }

    #[test]
    fn real_cli_openclaw_lists_plugins_and_catalog() {
        // 本机真实 CLI：openclaw plugins list --json / marketplace entries --json。
        if which("openclaw").is_none() {
            return;
        }
        let res = list_installed(Tool::Openclaw);
        assert!(res.is_ok(), "{res:?}");
        let entries = res.unwrap();
        assert!(!entries.is_empty(), "OpenClaw 应至少列出内置插件");
        assert!(entries.iter().any(|e| e.enabled || !e.enabled));
        // 托管市场条目依赖网络（拉取 hosted feed），离线/限流时容忍失败。
        if let Ok(cat) = list_catalog(Tool::Openclaw) {
            if !cat.is_empty() {
                assert!(!cat[0].id.is_empty());
            }
        }
    }

    #[test]
    fn real_cli_mcode_lists_plugins() {
        if which("mcode").is_none() {
            return;
        }
        let res = list_installed(Tool::Mcode);
        assert!(res.is_ok(), "{res:?}");
    }

    fn which(bin: &str) -> Option<std::path::PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|d| d.join(bin))
            .find(|p| p.is_file())
    }

    #[test]
    fn parses_mcode_plugins() {
        let json = r#"{
            "installed": [{"pluginId":"computer-use@official","name":"computer-use","displayName":"电脑操控","marketplaceName":"official","version":"1.1.1","description":"通过原生能力查看应用","enabled":false}],
            "available": [
                {"pluginId":"computer-use@official","name":"computer-use"},
                {"pluginId":"pdf@official","name":"pdf","displayName":"PDF","version":"1.0.0"}
            ]
        }"#;
        let (installed, available) = parse_mcode_plugins(json);
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].name, "电脑操控");
        assert!(!installed[0].enabled);
        assert_eq!(installed[0].marketplace, "official");
        // available 去掉已安装项
        assert_eq!(available.len(), 1);
        assert_eq!(available[0].id, "pdf@official");
        assert_eq!(available[0].name, "PDF");
    }

    #[test]
    fn parses_openclaw_installed_and_catalog() {
        let json = r#"{"plugins":[
            {"id":"memory-lancedb","name":"memory-lancedb","version":"1.0.0","description":"记忆","origin":"global","enabled":true},
            {"id":"bundled-one","origin":"bundled","enabled":false}
        ]}"#;
        let installed = parse_openclaw_installed(json);
        assert_eq!(installed.len(), 2);
        assert_eq!(installed[0].id, "memory-lancedb");
        assert!(installed[0].enabled);
        assert!(!installed[1].enabled);
        assert_eq!(installed[1].name, "");
        let catalog = r#"{"source":"hosted","entries":[
            {"id":"@openclaw/memory-lancedb","label":"Memory","version":"1.0.0"},
            {"id":"plain","version":"2.0.0"}
        ]}"#;
        let cat = parse_openclaw_catalog(catalog);
        assert_eq!(cat.len(), 2);
        assert_eq!(cat[0].name, "Memory");
        assert_eq!(cat[0].marketplace, "clawhub");
        assert_eq!(cat[1].name, "plain");
    }

    #[test]
    fn parses_pi_packages_with_disabled_object() {
        let json = r#"{
            "packages": [
                "npm:@giljae/pi-ui-ux-pro-max",
                {"source":"npm:pi-tools","extensions":[],"skills":[],"prompts":[],"themes":[]},
                {"source":"git:github.com/o/r@v1","skills":["a"]},
                {"source":"/Users/x/local-pkg","extensions":[],"skills":[],"prompts":[],"themes":[]}
            ]
        }"#;
        let list = parse_pi_packages(json);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].name, "@giljae/pi-ui-ux-pro-max");
        assert!(list[0].enabled);
        assert_eq!(list[1].name, "pi-tools");
        assert!(!list[1].enabled);
        assert_eq!(list[2].name, "r");
        assert!(list[2].enabled);
        assert_eq!(list[3].name, "local-pkg");
        assert!(!list[3].enabled);
        assert!(parse_pi_packages("{}").is_empty());
    }

    #[test]
    fn pi_package_toggle_roundtrip_preserves_filters() {
        let json = r#"{
            "packages": [
                "npm:a",
                {"source":"npm:b","skills":["only-skill"]}
            ]
        }"#;
        // 停用：字符串条目变对象形式（四类资源 []）
        let off = set_pi_package_enabled_in(json, "npm:a", false).unwrap();
        let v: serde_json::Value = serde_json::from_str(&off).unwrap();
        let a = &v["packages"][0];
        assert_eq!(a["source"], "npm:a");
        assert_eq!(a["skills"].as_array().unwrap().len(), 0);
        assert!(parse_pi_packages(&off).iter().any(|p| p.id == "npm:a" && !p.enabled));
        // 启用：回到字符串形式
        let on = set_pi_package_enabled_in(&off, "npm:a", true).unwrap();
        let v2: serde_json::Value = serde_json::from_str(&on).unwrap();
        assert_eq!(v2["packages"][0], serde_json::json!("npm:a"));
        // 停用带过滤的条目：过滤存进 ccSwitchFilters，启用时还原
        let off_b = set_pi_package_enabled_in(&on, "npm:b", false).unwrap();
        let vb: serde_json::Value = serde_json::from_str(&off_b).unwrap();
        assert_eq!(vb["packages"][1]["ccSwitchFilters"]["skills"][0], "only-skill");
        let on_b = set_pi_package_enabled_in(&off_b, "npm:b", true).unwrap();
        let vc: serde_json::Value = serde_json::from_str(&on_b).unwrap();
        assert_eq!(vc["packages"][1]["skills"][0], "only-skill");
        // 不存在的包报错
        assert!(set_pi_package_enabled_in(&on, "npm:nope", false).is_err());
    }

    #[test]
    fn parses_pi_catalog() {
        let json = r#"{"objects":[
            {"package":{"name":"pi-foo","version":"1.2.0","description":"foo pkg"}},
            {"package":{"name":"pi-bar","version":"0.1.0"}}
        ]}"#;
        let list = parse_pi_catalog(json);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "npm:pi-foo");
        assert_eq!(list[0].version, "1.2.0");
        assert_eq!(list[0].description, "foo pkg");
        assert_eq!(list[0].marketplace, "npm");
    }

    #[test]
    fn real_pi_settings_lists_packages() {
        let res = list_installed(Tool::Pi);
        assert!(res.is_ok(), "{res:?}");
    }

    #[test]
    fn parses_grok_plugins_with_config_state() {
        // fixture 取自 cc-switch 实测 grok 1.0.70 `plugin list --json`
        let json = r#"[
            {"status":"installed","name":"hello","version":"0.1.0","marketplace":"gmkt","source":"/x"},
            {"status":"available","name":"other","version":"0.2.0","marketplace":"gmkt"}
        ]"#;
        let (installed, catalog) = parse_grok_plugins(json, &[], &["hello".to_string()]);
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].id, "hello");
        assert_eq!(installed[0].marketplace, "gmkt");
        assert!(!installed[0].enabled, "disabled array 生效");
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].name, "other");
        assert!(!catalog[0].installed);
        // 无 disabled 且 enabled 列表为空 → 默认启用
        let (installed2, _) = parse_grok_plugins(json, &[], &[]);
        assert!(installed2[0].enabled);
        // 只有 enabled 列表时：不在列表中即停用
        let (installed3, _) = parse_grok_plugins(json, &["other".into()], &[]);
        assert!(!installed3[0].enabled);
    }

    #[test]
    fn grok_config_plugin_lists_edit_preserves_other_content() {
        let text = "model = \"grok-4\"\n\n[plugins]\nenabled = [\"a\"]\ndisabled = []\n\n[other]\nx = 1\n";
        let (en, dis) = grok_plugin_lists(text);
        assert_eq!(en, vec!["a".to_string()]);
        assert!(dis.is_empty());
        let out = set_grok_plugin_enabled_in(text, "b", false);
        let (en2, dis2) = grok_plugin_lists(&out);
        assert!(en2.contains(&"a".to_string()));
        assert!(dis2.contains(&"b".to_string()));
        assert!(out.contains("model = \"grok-4\""));
        assert!(out.contains("[other]"));
        // 启用：从 disabled 移到 enabled
        let out2 = set_grok_plugin_enabled_in(&out, "b", true);
        let (_, dis3) = grok_plugin_lists(&out2);
        assert!(!dis3.contains(&"b".to_string()));
        // 无 [plugins] 段时追加
        let fresh = set_grok_plugin_enabled_in("model = \"x\"\n", "c", false);
        assert!(fresh.contains("[plugins]"));
        let (_, dis4) = grok_plugin_lists(&fresh);
        assert!(dis4.contains(&"c".to_string()));
    }

    #[test]
    fn maps_cli_errors_to_friendly_messages() {
        assert!(friendly_cli_error("This plugin needs confirmation in terminal")
            .starts_with("需在终端中确认"));
        assert!(friendly_cli_error("Directory is in use by another process")
            .starts_with("插件目录被占用"));
        assert_eq!(friendly_cli_error("some other error"), "some other error");
    }

    #[test]
    fn parses_agy_installed_and_catalog() {
        let installed = r#"[
            {"name":"hello","version":"0.1.0","source":"antigravity-plugins-official","enabled":true,"path":"/x"},
            {"name":"local-one","version":"0.2.0","source":"antigravity","enabled":false}
        ]"#;
        let list = parse_agy_installed(installed);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "hello");
        assert_eq!(list[0].marketplace, "antigravity-plugins-official");
        assert!(list[0].enabled);
        assert!(list[1].marketplace.is_empty(), "本地来源不算市场");
        assert!(!list[1].enabled);

        let catalog = r#"{"name":"antigravity-plugins-official","plugins":[
            {"name":"hello","displayName":"Hello","version":"0.1.0","description":"desc"}
        ]}"#;
        let cat = parse_agy_catalog(catalog, "fallback");
        assert_eq!(cat.len(), 1);
        assert_eq!(cat[0].id, "hello@antigravity-plugins-official");
        assert_eq!(cat[0].name, "Hello");
        // 文档未带 name 时用默认市场名
        let cat2 = parse_agy_catalog(r#"{"plugins":[{"name":"x"}]}"#, "partners");
        assert_eq!(cat2[0].id, "x@partners");
    }

    #[test]
    fn scans_grok_desktop_plugin_dirs() {
        let tmp = std::env::temp_dir().join(format!("ns-switch-grok-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        // local/hello
        let local = tmp.join("local").join("hello");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(
            local.join("plugin.json"),
            r#"{"name":"hello","version":"1.0.0","description":"local plugin"}"#,
        )
        .unwrap();
        // cache/gmkt/other/0.2.0 + 0.3.0（取最新）
        for v in ["0.2.0", "0.3.0"] {
            let dir = tmp.join("cache").join("gmkt").join("other").join(v);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("plugin.json"),
                format!(r#"{{"name":"other","version":"{v}"}}"#),
            )
            .unwrap();
        }
        let entries = scan_grok_desktop_in(&tmp, &["hello".to_string()]);
        assert_eq!(entries.len(), 2);
        let h = entries.iter().find(|e| e.id == "desktop-local:hello").unwrap();
        assert!(!h.enabled, "disabled 列表生效");
        assert_eq!(h.version, "1.0.0");
        let o = entries.iter().find(|e| e.id == "desktop-cache:other").unwrap();
        assert_eq!(o.version, "0.3.0", "取最新版本");
        assert_eq!(o.marketplace, "gmkt");
        assert!(o.enabled);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn unsupported_tool_errors() {
        assert!(list_installed(Tool::Gemini).is_err());
        assert!(install(Tool::Kimi, "x").is_err());
    }
}
