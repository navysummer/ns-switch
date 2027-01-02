//! Agent 活动统计（对齐 cc-switch `services/agent_activity.rs`）。
//!
//! 从 Claude Code 与 Codex 会话日志累计 命令 / 提交 / 构建测试 / MCP / Skill /
//! 子代理 的次数（供年度报告「手艺」屏与徽章使用）。按 tool_use 调用 id 去重，
//! 同一调用在多文件重复出现只计一次。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// 活动类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActivityKind {
    Command,
    GitCommit,
    BuildTest,
    Mcp,
    Skill,
    Subagent,
}

impl ActivityKind {
    pub fn label(self) -> &'static str {
        match self {
            ActivityKind::Command => "命令",
            ActivityKind::GitCommit => "提交",
            ActivityKind::BuildTest => "构建/测试",
            ActivityKind::Mcp => "MCP",
            ActivityKind::Skill => "Skill",
            ActivityKind::Subagent => "子代理",
        }
    }
}

/// 活动汇总。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActivitySummary {
    pub command: u64,
    pub git_commit: u64,
    pub build_test: u64,
    pub mcp: u64,
    pub skill: u64,
    pub subagent: u64,
    /// 各 MCP 服务调用次数（降序）。
    pub mcp_names: Vec<(String, u64)>,
    /// 各 Skill 调用次数（降序）。
    pub skill_names: Vec<(String, u64)>,
}

impl ActivitySummary {
    pub fn total(&self) -> u64 {
        self.command + self.git_commit + self.build_test + self.mcp + self.skill + self.subagent
    }

    pub fn count(&self, kind: ActivityKind) -> u64 {
        match kind {
            ActivityKind::Command => self.command,
            ActivityKind::GitCommit => self.git_commit,
            ActivityKind::BuildTest => self.build_test,
            ActivityKind::Mcp => self.mcp,
            ActivityKind::Skill => self.skill,
            ActivityKind::Subagent => self.subagent,
        }
    }

    fn bump(&mut self, kind: ActivityKind, name: Option<String>, names: &mut BTreeMap<String, u64>) {
        match kind {
            ActivityKind::Command => self.command += 1,
            ActivityKind::GitCommit => self.git_commit += 1,
            ActivityKind::BuildTest => self.build_test += 1,
            ActivityKind::Mcp => {
                self.mcp += 1;
                if let Some(n) = name {
                    *names.entry(n).or_insert(0) += 1;
                }
            }
            ActivityKind::Skill => {
                self.skill += 1;
                if let Some(n) = name {
                    *names.entry(n).or_insert(0) += 1;
                }
            }
            ActivityKind::Subagent => self.subagent += 1,
        }
    }
}

/// 构建/测试命令关键字（命中任一即计 BuildTest）。
const BUILD_TEST_KEYWORDS: &[&str] = &[
    "cargo build",
    "cargo test",
    "cargo check",
    "cargo clippy",
    "npm test",
    "npm run build",
    "pnpm test",
    "pnpm build",
    "yarn test",
    "yarn build",
    "pytest",
    "go test",
    "go build",
    "make ",
    "mvn ",
    "gradle ",
    "tsc ",
    "vitest",
    "jest",
];

/// 判断命令是否属于构建/测试。
pub fn is_build_test_command(cmd: &str) -> bool {
    let lower = cmd.to_lowercase();
    BUILD_TEST_KEYWORDS.iter().any(|k| lower.contains(k))
}

/// 判断命令是否包含 git 提交。
pub fn is_git_commit_command(cmd: &str) -> bool {
    cmd.to_lowercase().contains("git commit")
}

/// 分类一次工具调用（返回 0..n 个类别；`name` 为工具名，`input` 为参数对象）。
pub fn classify_tool_use(name: &str, input: &Value) -> Vec<(ActivityKind, Option<String>)> {
    let mut out = Vec::new();
    let lower = name.to_lowercase();
    if lower == "bash" || lower == "shell" || lower == "exec_command" || lower == "local_shell_call" {
        let cmd = input
            .get("command")
            .or_else(|| input.get("cmd"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !cmd.is_empty() {
            out.push((ActivityKind::Command, None));
            if is_git_commit_command(cmd) {
                out.push((ActivityKind::GitCommit, None));
            }
            if is_build_test_command(cmd) {
                out.push((ActivityKind::BuildTest, None));
            }
        }
    } else if let Some(rest) = name.strip_prefix("mcp__") {
        let server = rest.split("__").next().unwrap_or(rest).to_string();
        out.push((ActivityKind::Mcp, Some(server)));
    } else if lower == "skill" {
        let skill = input
            .get("skill")
            .or_else(|| input.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        out.push((ActivityKind::Skill, skill));
    } else if lower == "task" || lower == "agent" || lower == "subagent" {
        out.push((ActivityKind::Subagent, None));
    }
    out
}

fn sorted_desc(map: BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

fn apply_tool_use(
    summary: &mut ActivitySummary,
    seen: &mut HashSet<String>,
    id: &str,
    fallback_key: &str,
    name: &str,
    input: &Value,
    mcp: &mut BTreeMap<String, u64>,
    skills: &mut BTreeMap<String, u64>,
) {
    let key = if id.is_empty() {
        fallback_key.to_string()
    } else {
        id.to_string()
    };
    for (kind, label) in classify_tool_use(name, input) {
        let dedup = format!("{key}:{kind:?}");
        if !seen.insert(dedup) {
            continue;
        }
        summary.bump(kind, label, if kind == ActivityKind::Mcp { mcp } else { skills });
    }
}

/// 扫描 Claude 会话日志（`~/.claude/projects/**/*.jsonl`）。
pub fn scan_claude_activity(home: &Path) -> ActivitySummary {
    let mut summary = ActivitySummary::default();
    let mut seen = HashSet::new();
    let mut mcp = BTreeMap::new();
    let mut skills = BTreeMap::new();
    let root = home.join(".claude").join("projects");
    for file in collect_jsonl(&root) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (ln, line) in text.lines().enumerate() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if v.get("type").and_then(|t| t.as_str()) != Some("assistant") {
                continue;
            }
            let Some(items) = v
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            else {
                continue;
            };
            for (i, item) in items.iter().enumerate() {
                if item.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
                    continue;
                }
                let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let id = item.get("id").and_then(|x| x.as_str()).unwrap_or("");
                let input = item.get("input").cloned().unwrap_or(Value::Null);
                let fallback = format!("{}:{ln}:{i}", file.display());
                apply_tool_use(
                    &mut summary,
                    &mut seen,
                    id,
                    &fallback,
                    name,
                    &input,
                    &mut mcp,
                    &mut skills,
                );
            }
        }
    }
    summary.mcp_names = sorted_desc(mcp);
    summary.skill_names = sorted_desc(skills);
    summary
}

/// 扫描 Codex 会话日志（`~/.codex/sessions/**/rollout-*.jsonl`）。
pub fn scan_codex_activity(home: &Path) -> ActivitySummary {
    let mut summary = ActivitySummary::default();
    let mut seen = HashSet::new();
    let mut mcp = BTreeMap::new();
    let mut skills = BTreeMap::new();
    let root = home.join(".codex").join("sessions");
    for file in collect_jsonl(&root) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (ln, line) in text.lines().enumerate() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(payload) = v.get("payload") else {
                continue;
            };
            let ptype = payload.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let (name, id, args) = match ptype {
                "function_call" => (
                    payload.get("name").and_then(|n| n.as_str()).unwrap_or(""),
                    payload.get("call_id").and_then(|x| x.as_str()).unwrap_or(""),
                    payload
                        .get("arguments")
                        .and_then(|a| a.as_str())
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .unwrap_or(Value::Null),
                ),
                "local_shell_call" => (
                    "local_shell_call",
                    payload.get("call_id").and_then(|x| x.as_str()).unwrap_or(""),
                    payload.get("action").cloned().unwrap_or(Value::Null),
                ),
                _ => continue,
            };
            let fallback = format!("{}:{ln}", file.display());
            apply_tool_use(
                &mut summary,
                &mut seen,
                id,
                &fallback,
                name,
                &args,
                &mut mcp,
                &mut skills,
            );
        }
    }
    summary.mcp_names = sorted_desc(mcp);
    summary.skill_names = sorted_desc(skills);
    summary
}

/// 合并 Claude + Codex 活动统计。
pub fn scan_activity(home: &Path) -> ActivitySummary {
    let a = scan_claude_activity(home);
    let b = scan_codex_activity(home);
    let merge_names = |x: Vec<(String, u64)>, y: Vec<(String, u64)>| -> Vec<(String, u64)> {
        let mut m = BTreeMap::new();
        for (k, v) in x.into_iter().chain(y) {
            *m.entry(k).or_insert(0) += v;
        }
        sorted_desc(m)
    };
    ActivitySummary {
        command: a.command + b.command,
        git_commit: a.git_commit + b.git_commit,
        build_test: a.build_test + b.build_test,
        mcp: a.mcp + b.mcp,
        skill: a.skill + b.skill,
        subagent: a.subagent + b.subagent,
        mcp_names: merge_names(a.mcp_names, b.mcp_names),
        skill_names: merge_names(a.skill_names, b.skill_names),
    }
}

fn collect_jsonl(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                out.push(path);
            }
        }
    }
    walk(root, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_commands_and_tools() {
        let bash = |cmd: &str| {
            serde_json::json!({ "command": cmd })
        };
        let kinds = classify_tool_use("Bash", &bash("git commit -m 'x'"));
        assert!(kinds.contains(&(ActivityKind::GitCommit, None)));
        assert!(kinds.contains(&(ActivityKind::Command, None)));
        let kinds = classify_tool_use("Bash", &bash("cargo test --workspace"));
        assert!(kinds.contains(&(ActivityKind::BuildTest, None)));
        assert!(!kinds.iter().any(|(k, _)| *k == ActivityKind::GitCommit));
        assert_eq!(
            classify_tool_use("mcp__github__create_issue", &Value::Null),
            vec![(ActivityKind::Mcp, Some("github".into()))]
        );
        assert_eq!(
            classify_tool_use("Skill", &serde_json::json!({"skill":"pdf"})),
            vec![(ActivityKind::Skill, Some("pdf".into()))]
        );
        assert_eq!(
            classify_tool_use("Task", &Value::Null),
            vec![(ActivityKind::Subagent, None)]
        );
        assert!(classify_tool_use("Read", &Value::Null).is_empty());
    }

    #[test]
    fn scans_claude_logs_with_dedup() {
        let dir = std::env::temp_dir().join(format!("ns-activity-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let proj = dir.join(".claude").join("projects").join("p1");
        std::fs::create_dir_all(&proj).unwrap();
        let line = serde_json::json!({
            "type": "assistant",
            "message": {"content": [
                {"type":"tool_use","id":"u1","name":"Bash","input":{"command":"git commit -m 'a'"}},
                {"type":"tool_use","id":"u2","name":"mcp__fs__read","input":{}},
                {"type":"tool_use","id":"u3","name":"Skill","input":{"skill":"review"}}
            ]}
        });
        // 同一 tool_use 重复出现（文件重读）只计一次。
        let text = format!("{line}\n{line}\n");
        std::fs::write(proj.join("s.jsonl"), text).unwrap();
        let s = scan_claude_activity(&dir);
        assert_eq!(s.command, 1);
        assert_eq!(s.git_commit, 1);
        assert_eq!(s.mcp, 1);
        assert_eq!(s.skill, 1);
        assert_eq!(s.mcp_names, vec![("fs".to_string(), 1)]);
        assert_eq!(s.skill_names, vec![("review".to_string(), 1)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scans_codex_function_calls() {
        let dir = std::env::temp_dir().join(format!("ns-activity-codex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sess = dir.join(".codex").join("sessions").join("2026");
        std::fs::create_dir_all(&sess).unwrap();
        let line = serde_json::json!({
            "payload": {"type":"function_call","call_id":"c1","name":"shell","arguments":"{\"command\":\"cargo build\"}"}
        });
        std::fs::write(sess.join("rollout-1.jsonl"), format!("{line}\n")).unwrap();
        let s = scan_codex_activity(&dir);
        assert_eq!(s.command, 1);
        assert_eq!(s.build_test, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
