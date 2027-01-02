//! 应用页工具探测（对齐 cc-switch `components/apps/useToolManagement` 的安装/版本探测语义）：
//! 探测每个受管工具的安装路径与版本，供「应用」页展示已安装 / 未安装分组。

use ns_presets::Tool;

/// 单个工具的探测结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolProbe {
    /// 可执行文件路径（或桌面应用路径）。
    pub path: String,
    /// 版本字符串（探测不到为 `None`）。
    pub version: Option<String>,
}

/// 工具的运行时类型标签（对齐 cc-switch `curl` / `CLI` 徽标）。
pub fn runtime_kind(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude
        | Tool::ClaudeDesktop
        | Tool::Codex
        | Tool::Gemini
        | Tool::GrokBuild
        | Tool::Mcode
        | Tool::Kimi
        | Tool::Agy
        | Tool::Omp
        | Tool::Stepcode
        | Tool::Copilot
        | Tool::Workbuddy
        | Tool::Codebuddy
        | Tool::Zcode
        | Tool::Qoder
        | Tool::Dsh => "curl",
        Tool::Opencode | Tool::Openclaw | Tool::Hermes | Tool::Pi => "CLI",
    }
}

/// 工具的 CLI 可执行名（桌面版为 `None`）。
pub fn tool_bin(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::ClaudeDesktop => None,
        Tool::Claude => Some("claude"),
        Tool::Codex => Some("codex"),
        Tool::Gemini => Some("gemini"),
        Tool::GrokBuild => Some("grok"),
        Tool::Opencode => Some("opencode"),
        Tool::Openclaw => Some("openclaw"),
        Tool::Hermes => Some("hermes"),
        Tool::Pi => Some("pi"),
        Tool::Mcode => Some("mcode"),
        Tool::Kimi => Some("kimi"),
        Tool::Agy => Some("agy"),
        Tool::Omp => Some("omp"),
        Tool::Stepcode => Some("stepcode"),
        Tool::Copilot => Some("copilot"),
        Tool::Workbuddy => Some("workbuddy"),
        Tool::Codebuddy => Some("codebuddy"),
        Tool::Zcode => Some("zcode"),
        Tool::Qoder => Some("qoder"),
        Tool::Dsh => Some("dsh"),
    }
}

/// 工具的安装/升级命令（未知工具回退通用说明）。
pub fn install_command(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => "npm install -g @anthropic-ai/claude-code",
        Tool::Codex => "npm install -g @openai/codex",
        Tool::Gemini => "npm install -g @google/gemini-cli",
        Tool::GrokBuild => "curl -fsSL https://x.ai/cli/install.sh | bash",
        Tool::Opencode => "npm install -g opencode-ai",
        Tool::Openclaw => "npm install -g openclaw",
        Tool::Pi => "npm install -g @mariozechner/pi-coding-agent",
        Tool::Agy => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        Tool::ClaudeDesktop => "从 https://claude.ai/download 下载安装 Claude Desktop",
        Tool::Copilot => "npm install -g @github/copilot",
        Tool::Hermes
        | Tool::Mcode
        | Tool::Kimi
        | Tool::Omp
        | Tool::Stepcode
        | Tool::Workbuddy
        | Tool::Codebuddy
        | Tool::Zcode
        | Tool::Qoder
        | Tool::Dsh => {
            "请参考官方文档安装（安装后刷新应用页）"
        }
    }
}

/// 从 `--version` 输出提取版本号（取第一个形如 `x.y` / `x.y.z` 的 token）。
pub fn parse_version_line(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let t = token.trim_start_matches('v').trim_matches(|c: char| {
            !(c.is_ascii_alphanumeric() || c == '.' || c == '-')
        });
        let mut parts = t.split('.');
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else {
            continue;
        };
        if a.chars().all(|c| c.is_ascii_digit())
            && !a.is_empty()
            && b.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return Some(t.to_string());
        }
    }
    None
}

/// 运行 `<bin> --version` 并带超时（避免慢 CLI 阻塞应用页探测）。
fn run_version_with_timeout(path: &str, timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = std::process::Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    let out_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stdout.read_to_string(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf);
        buf
    });
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }
    let out = out_handle.join().unwrap_or_default();
    let err = err_handle.join().unwrap_or_default();
    if out.trim().is_empty() {
        Some(err)
    } else {
        Some(out)
    }
}

/// 在当前 PATH 与登录 shell 环境中查找可执行文件（应用从 Finder/精简 PATH 启动时也能找到
/// nvm/volta 等装进用户 profile 的 CLI）。
fn find_bin(bin: &str) -> Option<String> {
    let command = format!("command -v {bin} 2>/dev/null");
    let mut attempts: Vec<(&str, Vec<&str>)> = vec![
        ("sh", vec!["-c", command.as_str()]),
        ("sh", vec!["-lc", command.as_str()]),
    ];
    #[cfg(target_os = "macos")]
    attempts.push(("zsh", vec!["-lic", command.as_str()]));
    for (shell, args) in attempts {
        let found = std::process::Command::new(shell)
            .args(&args)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(path) = found {
            return Some(path);
        }
    }
    None
}

/// 探测单个工具（PATH 查找 + `--version`；桌面版检查 `/Applications/Claude.app`）。
pub fn probe_tool(tool: Tool) -> Option<ToolProbe> {
    if tool == Tool::ClaudeDesktop {
        let app = std::path::Path::new("/Applications/Claude.app");
        if !app.exists() {
            return None;
        }
        let version = std::process::Command::new("defaults")
            .args([
                "read",
                "/Applications/Claude.app/Contents/Info.plist",
                "CFBundleShortVersionString",
            ])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());
        return Some(ToolProbe {
            path: app.display().to_string(),
            version,
        });
    }
    let bin = tool_bin(tool)?;
    let path = find_bin(bin)?;
    let version = run_version_with_timeout(&path, std::time::Duration::from_millis(4000))
        .and_then(|out| parse_version_line(&out));
    Some(ToolProbe { path, version })
}

/// 探测全部工具（并行探测，按 `Tool::ALL` 顺序返回）。
pub fn probe_all() -> Vec<(Tool, Option<ToolProbe>)> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = Tool::ALL
            .iter()
            .map(|&t| scope.spawn(move || (t, probe_tool(t))))
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_version_tokens() {
        assert_eq!(parse_version_line("2.1.322 (Claude Code)"), Some("2.1.322".into()));
        assert_eq!(parse_version_line("codex-cli v0.167.0\n"), Some("0.167.0".into()));
        assert_eq!(parse_version_line("gemini 0.67.0-rc.1"), Some("0.67.0-rc.1".into()));
        assert_eq!(parse_version_line("no version here"), None);
        assert_eq!(parse_version_line(""), None);
    }

    #[test]
    fn runtime_kinds_and_bins_cover_all_tools() {
        for t in Tool::ALL {
            assert!(!runtime_kind(t).is_empty());
            if t != Tool::ClaudeDesktop {
                assert!(tool_bin(t).is_some(), "{t:?} missing bin");
            }
            assert!(!install_command(t).is_empty());
        }
        assert_eq!(tool_bin(Tool::Claude), Some("claude"));
        assert_eq!(tool_bin(Tool::ClaudeDesktop), None);
        assert_eq!(runtime_kind(Tool::Opencode), "CLI");
        assert_eq!(runtime_kind(Tool::Claude), "curl");
    }
}
