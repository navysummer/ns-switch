//! Skills 管理器：跨工具读取/写入统一 [`Skill`] 列表。
//!
//! 面向 UI 的一次性入口：读某工具全部技能、写回（新增/更新/删除/启停）、
//! 跨工具同步、从本地目录/GitHub 仓库安装。每次写只动自己管的技能目录。

use std::path::{Path, PathBuf};

use ns_presets::Tool;

use crate::model::{Skill, SkillPaths, SyncStrategy};
use crate::tools;

/// 读某工具全部技能。
pub fn read_tool(tool: Tool, paths: &SkillPaths) -> Result<Vec<Skill>, String> {
    tools::read_tool(tool, paths)
}

/// 写一个技能到某工具。
pub fn write_tool(
    tool: Tool,
    paths: &SkillPaths,
    skill: &Skill,
    strategy: SyncStrategy,
) -> Result<(), String> {
    match strategy {
        SyncStrategy::Copy | SyncStrategy::Auto => tools::write_tool(tool, paths, skill).map(|_| ()),
        SyncStrategy::Symlink => {
            let target = tools::skills_dir(tool, paths).join(&skill.name);
            let skill_md = target.join("SKILL.md");
            if let Some(src) = &skill.source_path {
                if src.exists() {
                    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
                    if skill_md.exists() {
                        std::fs::remove_file(&skill_md).map_err(|e| e.to_string())?;
                    }
                    std::os::unix::fs::symlink(src, &skill_md)
                        .map_err(|e| format!("符号链接 {} 失败: {e}", skill_md.display()))?;
                    return Ok(());
                }
            }
            tools::write_tool(tool, paths, skill).map(|_| ())
        }
    }
}

/// 删除某工具的一个技能（删除前先备份技能目录到 `~/.ns-switch/backups/skills/`）。
pub fn remove_tool(tool: Tool, paths: &SkillPaths, name: &str) -> Result<(), String> {
    let _ = backup_skill(tool, paths, name);
    tools::remove_tool(tool, paths, name)
}

/// 技能存储位置常量（对齐 cc-switch `SkillStorageLocation`）。
pub const LOCATION_PER_TOOL: &str = "per_tool";
pub const LOCATION_UNIFIED: &str = "unified";

/// 迁移技能存储位置（对齐 cc-switch `skillsApi.migrateStorage`）：
/// - `unified`：把各工具目录中的技能复制到统一目录 `~/.agents/skills`，再从原工具目录移除；
/// - 其他：把统一目录中的技能复制到各工具目录，再移除统一目录中的副本。
/// 返回（迁移数量，错误列表）。
pub fn migrate_storage(target: &str, paths: &SkillPaths, tools: &[Tool]) -> (usize, Vec<String>) {
    let shared = SkillPaths {
        home: paths.home.clone(),
        shared: true,
    };
    let shared_dir = tools::skills_dir(Tool::Claude, &shared);
    // Codex 的目录本身就是 `~/.agents/skills`（统一目录），迁移时跳过以免自我覆盖。
    let per_tool_tools: Vec<Tool> = tools
        .iter()
        .copied()
        .filter(|t| tools::skills_dir(*t, paths) != shared_dir)
        .collect();
    let mut migrated = 0usize;
    let mut errors: Vec<String> = Vec::new();
    if target == LOCATION_UNIFIED {
        let mut seen = std::collections::BTreeSet::new();
        for &tool in &per_tool_tools {
            let list = tools::read_tool(tool, paths).unwrap_or_default();
            for skill in list {
                if !seen.insert(skill.name.clone()) {
                    // 同名技能已在统一目录写入，删掉本工具里的重复副本即可。
                    let _ = tools::remove_tool(tool, paths, &skill.name);
                    continue;
                }
                match tools::write_tool(tool, &shared, &skill) {
                    Ok(_) => {
                        migrated += 1;
                        if let Err(e) = tools::remove_tool(tool, paths, &skill.name) {
                            errors.push(format!("{}: {}", skill.name, e));
                        }
                    }
                    Err(e) => errors.push(format!("{}: {}", skill.name, e)),
                }
            }
        }
    } else {
        let list = tools::read_tool(Tool::Claude, &shared).unwrap_or_default();
        for skill in list {
            let mut ok = true;
            for &tool in &per_tool_tools {
                if let Err(e) = tools::write_tool(tool, paths, &skill) {
                    errors.push(format!("{}: {}", skill.name, e));
                    ok = false;
                }
            }
            if ok {
                let _ = tools::remove_tool(Tool::Claude, &shared, &skill.name);
                migrated += 1;
            }
        }
    }
    (migrated, errors)
}

/// 技能备份条目（卸载/更新前自动留存，可从备份恢复）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillBackup {
    pub id: String,
    pub name: String,
    pub created_at: u64,
}

fn backup_root() -> PathBuf {
    if let Some(h) = std::env::var_os("NS_SWITCH_HOME") {
        return PathBuf::from(h).join("backups").join("skills");
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".ns-switch").join("backups").join("skills"))
        .unwrap_or_else(|| PathBuf::from(".ns-switch/backups/skills"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let rd = std::fs::read_dir(src).map_err(|e| e.to_string())?;
    for entry in rd.flatten() {
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else {
            std::fs::copy(&p, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// 备份某工具的一个技能目录（不存在则返回 None）。
pub fn backup_skill(tool: Tool, paths: &SkillPaths, name: &str) -> Result<Option<SkillBackup>, String> {
    let src = tools::skills_dir(tool, paths).join(name);
    if !src.exists() {
        return Ok(None);
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let root = backup_root();
    let mut id = format!("{name}-{ts}");
    let mut n = 1;
    while root.join(&id).exists() {
        id = format!("{name}-{ts}-{n}");
        n += 1;
    }
    let dir = root.join(&id);
    copy_dir_recursive(&src, &dir)?;
    let meta = serde_json::json!({ "name": name, "created_at": ts });
    let _ = std::fs::write(dir.join("meta.json"), serde_json::to_string(&meta).unwrap_or_default());
    Ok(Some(SkillBackup {
        id,
        name: name.to_string(),
        created_at: ts,
    }))
}

/// 列出技能备份（新 → 旧）。
pub fn list_skill_backups() -> Vec<SkillBackup> {
    let root = backup_root();
    let Ok(rd) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let id = dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let meta = std::fs::read_to_string(dir.join("meta.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        let name = meta
            .as_ref()
            .and_then(|m| m.get("name"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| id.split('-').next().unwrap_or(&id).to_string());
        let created_at = meta
            .as_ref()
            .and_then(|m| m.get("created_at"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        out.push(SkillBackup {
            id,
            name,
            created_at,
        });
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    out
}

/// 从备份恢复技能到目标工具。
pub fn restore_skill_backup(
    id: &str,
    paths: &SkillPaths,
    targets: &[Tool],
) -> Result<String, String> {
    if id.contains('/') || id.contains("..") {
        return Err("非法备份 id".into());
    }
    let dir = backup_root().join(id);
    let skill = tools::parse_skill_dir(&dir)
        .ok_or_else(|| format!("备份中缺少有效 SKILL.md: {id}"))?;
    let mut ok = 0;
    for &tool in targets {
        tools::write_tool(tool, paths, &skill)?;
        ok += 1;
    }
    Ok(format!("已恢复技能 {} 到 {} 个工具", skill.name, ok))
}

/// 删除技能备份。
pub fn delete_skill_backup(id: &str) -> Result<(), String> {
    if id.contains('/') || id.contains("..") {
        return Err("非法备份 id".into());
    }
    let dir = backup_root().join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 同步一个技能到一组工具。
pub fn sync_to(
    skill: &Skill,
    source: Tool,
    targets: &[Tool],
    paths: &SkillPaths,
    strategy: SyncStrategy,
) -> Result<Vec<String>, String> {
    let mut applied = Vec::new();
    for &tool in targets {
        if tool == source {
            continue;
        }
        write_tool(tool, paths, skill, strategy)?;
        applied.push(tool.id_str().to_string());
    }
    Ok(applied)
}

/// 从本地目录安装一个技能（`<dir>/SKILL.md` 或 `<dir>/<name>.md`）。
pub fn install_from_dir(
    dir: &Path,
    paths: &SkillPaths,
    targets: &[Tool],
    repo_url: Option<&str>,
) -> Result<String, String> {
    let skill_md = dir.join("SKILL.md");
    let file = if skill_md.exists() {
        skill_md
    } else {
        // 允许直接选一个 .md。
        let mut cands: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|e| {
                e.flatten()
                    .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("md"))
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default();
        cands.retain(|p| p.file_name().and_then(|s| s.to_str()) != Some("SKILL.md"));
        if cands.len() != 1 {
            return Err("目录需含一个 SKILL.md（或唯一 .md 文件）".into());
        }
        cands.pop().unwrap()
    };
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let (meta, body) = split_meta(&text);
    let name = meta
        .get("name")
        .cloned()
        .unwrap_or_else(|| {
            file.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        });
    if name.is_empty() {
        return Err("技能缺少 name".into());
    }
    let skill = Skill {
        name,
        description: meta.get("description").cloned().unwrap_or_default(),
        allowed_tools: Vec::new(),
        body,
        source_path: Some(file.clone()),
        repo_url: repo_url.map(|s| s.to_string()),
        enabled: true,
    };
    for &tool in targets {
        write_tool(tool, paths, &skill, SyncStrategy::Auto)?;
    }
    Ok(skill.name)
}

/// 从 GitHub 仓库安装（`https://github.com/<owner>/<repo>`，取 `skills/<name>`）。
pub fn install_from_github(
    repo_url: &str,
    name: &str,
    paths: &SkillPaths,
    targets: &[Tool],
) -> Result<String, String> {
    // 依赖 git 二进制拉取；暂用浅克隆到临时目录。
    let slug = repo_url
        .trim_end_matches('/')
        .rsplit('/')
        .take(2)
        .collect::<Vec<_>>()
        .iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join("-");
    let tmp = std::env::temp_dir().join(format!("ns-skills-git-{slug}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let store = crate::tokens::RepoTokenStore::default_store();
    let token = crate::tokens::token_for_url(&store, repo_url).unwrap_or_default();
    let clone_url = crate::tokens::authed_url(repo_url, &token);
    let status = std::process::Command::new("git")
        .args(["clone", "--depth", "1"])
        .arg(&clone_url)
        .arg(&tmp)
        .status()
        .map_err(|e| format!("git 不可用: {e}"))?;
    if !status.success() {
        return Err(format!("git clone 失败（{repo_url}）"));
    }
    // 定位技能源目录：优先 `<repo>/skills/<name>`；name 为空时扫描
    // `skills/` 下的子目录（每个含 SKILL.md），装第一个找到的。
    let skills_dir = tmp.join("skills");
    let src = if !name.is_empty() {
        Some(skills_dir.join(name))
    } else {
        find_skill_dir(&skills_dir)
    };
    let installed = if src.is_some() {
        install_from_dir(src.as_deref().unwrap_or(&tmp), paths, targets, Some(repo_url))?
    } else {
        // 仓库根直接是技能文件。
        install_from_dir(&tmp, paths, targets, Some(repo_url))?
    };
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(installed)
}

/// 仓库中发现的可安装技能。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSkill {
    pub name: String,
    pub description: String,
    pub repo_url: String,
}

/// 克隆仓库（支持分支候选：配置分支 → main → master；token 用于私有仓库）。
fn clone_repo(
    repo_url: &str,
    branch: &str,
    token: &str,
) -> Result<PathBuf, String> {
    let token = if token.trim().is_empty() {
        let store = crate::tokens::RepoTokenStore::default_store();
        crate::tokens::token_for_url(&store, repo_url).unwrap_or_default()
    } else {
        token.to_string()
    };
    let url = crate::tokens::authed_url(repo_url, &token);
    let mut branches: Vec<String> = Vec::new();
    let b = branch.trim();
    if !b.is_empty() && b != "HEAD" {
        branches.push(b.to_string());
    }
    branches.push("main".into());
    branches.push("master".into());
    let slug = repo_url
        .trim_end_matches('/')
        .rsplit('/')
        .take(2)
        .collect::<Vec<_>>()
        .join("-");
    let tmp = std::env::temp_dir().join(format!(
        "ns-skills-repo-{slug}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    for br in &branches {
        let _ = std::fs::remove_dir_all(&tmp);
        let status = std::process::Command::new("git")
            .args(["clone", "--depth", "1", "--branch", br])
            .arg(&url)
            .arg(&tmp)
            .output()
            .map_err(|e| format!("git 不可用: {e}"))?;
        if status.status.success() {
            return Ok(tmp);
        }
    }
    Err(format!("git clone 失败（{repo_url}）"))
}

/// 列出仓库 `skills/*/SKILL.md` 中可安装的技能（name/description）。
pub fn list_repo_skills(repo_url: &str, branch: &str, token: &str) -> Result<Vec<RepoSkill>, String> {
    let tmp = clone_repo(repo_url, branch, token)?;
    let mut out = Vec::new();
    let skills_dir = tmp.join("skills");
    if skills_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&skills_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                let md = p.join("SKILL.md");
                if !p.is_dir() || !md.exists() {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&md) else {
                    continue;
                };
                let (meta, _) = split_meta(&text);
                let dir_name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let name = meta
                    .get("name")
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .unwrap_or(dir_name);
                out.push(RepoSkill {
                    name,
                    description: meta.get("description").cloned().unwrap_or_default(),
                    repo_url: repo_url.to_string(),
                });
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    Ok(out)
}

/// 从仓库安装指定技能（`<repo>/skills/<name>`，分支候选与 token 支持）。
pub fn install_from_repo(
    repo_url: &str,
    name: &str,
    branch: &str,
    token: &str,
    paths: &SkillPaths,
    targets: &[Tool],
) -> Result<String, String> {
    let tmp = clone_repo(repo_url, branch, token)?;
    let skills_dir = tmp.join("skills");
    let src = if name.is_empty() {
        find_skill_dir(&skills_dir).unwrap_or_else(|| tmp.clone())
    } else {
        let candidate = skills_dir.join(name);
        if candidate.join("SKILL.md").exists() {
            candidate
        } else {
            // 按 SKILL.md 的 name 字段匹配目录。
            let mut found = None;
            if let Ok(rd) = std::fs::read_dir(&skills_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    let md = p.join("SKILL.md");
                    if !md.exists() {
                        continue;
                    }
                    if let Ok(text) = std::fs::read_to_string(&md) {
                        let (meta, _) = split_meta(&text);
                        if meta.get("name").map(|s| s.as_str()) == Some(name) {
                            found = Some(p);
                            break;
                        }
                    }
                }
            }
            found.ok_or_else(|| format!("仓库中未找到技能 {name}"))?
        }
    };
    let installed = install_from_dir(&src, paths, targets, Some(repo_url))?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(installed)
}

/// 在 `<dir>/skills/` 下查找第一个含 `SKILL.md` 的子目录（或目录本身）。
fn find_skill_dir(dir: &Path) -> Option<PathBuf> {
    if dir.join("SKILL.md").exists() {
        return Some(dir.to_path_buf());
    }
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("SKILL.md").exists() {
            return Some(p);
        }
    }
    None
}

/// 简易前端元数据解析（与 tools 保持一致，避免循环依赖）。
fn split_meta(text: &str) -> (std::collections::BTreeMap<String, String>, String) {
    let trimmed = text.trim_start_matches('\u{feff}');
    let body_start = trimmed.find("---\n").map(|i| i + 4).unwrap_or(0);
    let body_end = if body_start > 0 {
        trimmed[body_start..].find("\n---").map(|i| body_start + i)
    } else {
        None
    };
    if body_start == 0 || body_end.is_none() {
        return (std::collections::BTreeMap::new(), trimmed.to_string());
    }
    let meta_text = &trimmed[4..body_end.unwrap()];
    let body = trimmed[body_end.unwrap() + 5..].to_string();
    let mut meta = std::collections::BTreeMap::new();
    for line in meta_text.lines() {
        let line = line.trim();
        if let Some((k, v)) = line.split_once(':') {
            meta.insert(
                k.trim().to_string(),
                v.trim().trim_matches('"').trim_matches('\'').to_string(),
            );
        }
    }
    (meta, body)
}
/// 检查所有 GitHub 来源技能是否有更新。
///
/// 对每个 `repo_url` 非空的技能浅克隆最新仓库到临时目录，解析对应
/// `SKILL.md`（`<repo>/skills/<name>`），与当前 `body`/`description` 对比；
/// 不同则视为有更新。返回有更新的技能名列表。
pub fn check_for_updates(skills: &[Skill]) -> Result<Vec<String>, String> {
    let mut updated = Vec::new();
    for skill in skills {
        let Some(repo) = &skill.repo_url else {
            continue;
        };
        let slug = repo
            .trim_end_matches('/')
            .rsplit('/')
            .take(2)
            .collect::<Vec<_>>()
            .iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("-");
        let tmp = std::env::temp_dir().join(format!("ns-skills-upd-{slug}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = crate::tokens::RepoTokenStore::default_store();
        let token = crate::tokens::token_for_url(&store, repo).unwrap_or_default();
        let clone_url = crate::tokens::authed_url(repo, &token);
        let status = std::process::Command::new("git")
            .args(["clone", "--depth", "1"])
            .arg(&clone_url)
            .arg(&tmp)
            .status()
            .map_err(|e| format!("git 不可用: {e}"))?;
        if !status.success() {
            let _ = std::fs::remove_dir_all(&tmp);
            continue;
        }
        // 定位最新源文件：`<repo>/skills/<name>/SKILL.md` 或根。
        let latest = tmp
            .join("skills")
            .join(&skill.name)
            .join("SKILL.md");
        let latest = if latest.exists() {
            latest
        } else {
            let root = tmp.join("SKILL.md");
            if root.exists() {
                root
            } else {
                let _ = std::fs::remove_dir_all(&tmp);
                continue;
            }
        };
        if let Ok(text) = std::fs::read_to_string(&latest) {
            let (meta, body) = split_meta(&text);
            let desc = meta.get("description").cloned().unwrap_or_default();
            if body != skill.body || desc != skill.description {
                updated.push(skill.name.clone());
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Skill;
    // (PathBuf 未直接使用；路径经 SkillPaths 解析。)
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static DIR_SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_paths() -> SkillPaths {
        let base = std::env::temp_dir().join(format!(
            "ns-skills-test-{}-{}",
            std::process::id(),
            DIR_SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&base);
        unsafe {
            std::env::set_var("CLAUDE_CONFIG_DIR", base.join("claude"));
            std::env::set_var("CODEX_HOME", base.join("codex"));
            std::env::set_var("GEMINI_CLI_HOME", base.clone());
        }
        SkillPaths { home: base, shared: false }
    }

    #[test]
    fn read_write_remove_sync() {
        let _guard = TEST_LOCK.lock().unwrap();
        let paths = temp_paths();
        // 初始为空。
        for tool in [Tool::Claude, Tool::Codex, Tool::Gemini] {
            assert!(read_tool(tool, &paths).unwrap().is_empty());
        }
        let skill = Skill {
            name: "code-review".into(),
            description: "审查代码".into(),
            body: "# 步骤\n\n1. 检查\n".into(),
            ..Default::default()
        };
        // 写入 Claude，读回验证。
        write_tool(Tool::Claude, &paths, &skill, SyncStrategy::Copy).unwrap();
        let got = read_tool(Tool::Claude, &paths).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "code-review");
        assert!(got[0].body.contains("1. 检查"));
        // 同步到 Codex + Gemini。
        let applied = sync_to(&skill, Tool::Claude, &[Tool::Codex, Tool::Gemini], &paths, SyncStrategy::Copy).unwrap();
        assert_eq!(applied.len(), 2);
        assert_eq!(read_tool(Tool::Codex, &paths).unwrap().len(), 1);
        assert_eq!(read_tool(Tool::Gemini, &paths).unwrap().len(), 1);
        // 删除。
        remove_tool(Tool::Codex, &paths, "code-review").unwrap();
        assert!(read_tool(Tool::Codex, &paths).unwrap().is_empty());
    }

    #[test]
    fn install_from_dir_roundtrip() {
        let _guard = TEST_LOCK.lock().unwrap();
        let paths = temp_paths();
        let src = std::env::temp_dir().join(format!("ns-skill-src-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("SKILL.md"),
            "---\nname: git-helper\ndescription: git 辅助\n---\n# 用法\n",
        )
        .unwrap();
        let name = install_from_dir(&src, &paths, &[Tool::Claude, Tool::Gemini], None).unwrap();
        assert_eq!(name, "git-helper");
        let claude = read_tool(Tool::Claude, &paths).unwrap();
        assert!(claude.iter().any(|s| s.name == "git-helper"));
        let _ = std::fs::remove_dir_all(&src);
    }

    #[test]
    fn check_for_updates_detects_change() {
        let _guard = TEST_LOCK.lock().unwrap();
        let repo = std::env::temp_dir().join(format!("ns-skill-repo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(repo.join("skills/demo")).unwrap();
        std::fs::write(
            repo.join("skills/demo/SKILL.md"),
            "---\nname: demo\ndescription: v1\n---\n# v1\n",
        )
        .unwrap();
        // 初始化本地 git 仓库（供 clone 用）。
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status();
        if init.map(|s| !s.success()).unwrap_or(true) {
            return; // git 不可用则跳过（不失败）。
        }
        let _ = std::process::Command::new("git")
            .args(["add", "."])
            .current_dir(&repo)
            .status();
        let _ = std::process::Command::new("git")
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"])
            .current_dir(&repo)
            .status();
        let url = format!("file://{}", repo.display());
        let paths = temp_paths();
        let name = install_from_dir(
            &repo.join("skills/demo"),
            &paths,
            &[Tool::Claude],
            Some(&url),
        )
        .unwrap();
        assert_eq!(name, "demo");
        let skills = read_tool(Tool::Claude, &paths).unwrap();
        assert_eq!(skills[0].repo_url.as_deref(), Some(url.as_str()));
        // 无更新：内容一致。
        assert!(check_for_updates(&skills).unwrap().is_empty());
        // 有更新：改描述后 clone 检出不一致。
        std::fs::write(
            repo.join("skills/demo/SKILL.md"),
            "---\nname: demo\ndescription: v2\n---\n# v2\n",
        )
        .unwrap();
        let _ = std::process::Command::new("git")
            .args(["add", "."])
            .current_dir(&repo)
            .status();
        let _ = std::process::Command::new("git")
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "v2"])
            .current_dir(&repo)
            .status();
        assert!(check_for_updates(&skills).unwrap().contains(&"demo".to_string()));
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn list_repo_skills_and_install_from_repo() {
        let _guard = TEST_LOCK.lock().unwrap();
        let repo = std::env::temp_dir().join(format!("ns-skill-repo-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(repo.join("skills/alpha")).unwrap();
        std::fs::create_dir_all(repo.join("skills/beta")).unwrap();
        std::fs::write(
            repo.join("skills/alpha/SKILL.md"),
            "---\nname: alpha\ndescription: first skill\n---\n# alpha\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("skills/beta/SKILL.md"),
            "---\nname: beta\ndescription: second skill\n---\n# beta\n",
        )
        .unwrap();
        if std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .map(|s| !s.success())
            .unwrap_or(true)
        {
            return; // git 不可用跳过
        }
        let _ = std::process::Command::new("git")
            .args(["add", "."])
            .current_dir(&repo)
            .status();
        let _ = std::process::Command::new("git")
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"])
            .current_dir(&repo)
            .status();
        let url = format!("file://{}", repo.display());
        let found = list_repo_skills(&url, "", "").unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].name, "alpha");
        assert_eq!(found[0].description, "first skill");
        assert_eq!(found[1].name, "beta");
        // 安装指定技能（按 meta name 匹配目录）。
        let paths = temp_paths();
        let name = install_from_repo(&url, "beta", "", "", &paths, &[Tool::Claude]).unwrap();
        assert_eq!(name, "beta");
        let skills = read_tool(Tool::Claude, &paths).unwrap();
        assert!(skills.iter().any(|s| s.name == "beta" && s.repo_url.as_deref() == Some(url.as_str())));
        // 不存在的技能报错。
        assert!(install_from_repo(&url, "nope", "", "", &paths, &[Tool::Claude]).is_err());
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn skill_backup_and_restore_roundtrip() {
        let _guard = TEST_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!("ns-skill-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        unsafe {
            std::env::set_var("NS_SWITCH_HOME", &base);
        }
        let paths = temp_paths();
        let skill = Skill {
            name: "demo".into(),
            description: "d".into(),
            body: "hello".into(),
            enabled: true,
            ..Default::default()
        };
        tools::write_tool(Tool::Claude, &paths, &skill).unwrap();
        // 删除前自动备份。
        remove_tool(Tool::Claude, &paths, "demo").unwrap();
        assert!(read_tool(Tool::Claude, &paths).unwrap().is_empty());
        let backups = list_skill_backups();
        assert_eq!(backups.len(), 1, "{backups:?}");
        assert_eq!(backups[0].name, "demo");
        // 从备份恢复到 Gemini。
        let msg = restore_skill_backup(&backups[0].id, &paths, &[Tool::Gemini]).unwrap();
        assert!(msg.contains("demo"));
        let g = read_tool(Tool::Gemini, &paths).unwrap();
        assert_eq!(g[0].name, "demo");
        assert_eq!(g[0].body.trim(), "hello");
        // 删除备份。
        delete_skill_backup(&backups[0].id).unwrap();
        assert!(list_skill_backups().is_empty());
        // 非法 id 拒绝。
        assert!(restore_skill_backup("../x", &paths, &[Tool::Gemini]).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn migrate_storage_roundtrip_between_per_tool_and_unified() {
        let _guard = TEST_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!("ns-skill-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        unsafe {
            std::env::set_var("NS_SWITCH_HOME", &base);
        }
        let paths = temp_paths();
        let tools = [Tool::Claude, Tool::Codex, Tool::Gemini];
        let skill = Skill {
            name: "mig".into(),
            description: "d".into(),
            body: "body".into(),
            enabled: true,
            ..Default::default()
        };
        tools::write_tool(Tool::Claude, &paths, &skill).unwrap();
        tools::write_tool(Tool::Gemini, &paths, &skill).unwrap();
        // 迁移到统一目录：两个工具里的同名技能只迁一次，原目录清空。
        let (n, errs) = migrate_storage(LOCATION_UNIFIED, &paths, &tools);
        assert_eq!(n, 1, "{errs:?}");
        assert!(errs.is_empty(), "{errs:?}");
        let shared = SkillPaths { home: paths.home.clone(), shared: true };
        assert_eq!(tools::read_tool(Tool::Claude, &shared).unwrap().len(), 1);
        assert!(tools::read_tool(Tool::Claude, &paths).unwrap().is_empty());
        assert!(tools::read_tool(Tool::Gemini, &paths).unwrap().is_empty());
        // 迁回各工具目录：三个工具各有一份，统一目录清空。
        let (n, errs) = migrate_storage(LOCATION_PER_TOOL, &paths, &tools);
        assert_eq!(n, 1, "{errs:?}");
        for t in [Tool::Claude, Tool::Gemini] {
            assert_eq!(tools::read_tool(t, &paths).unwrap().len(), 1, "{t:?}");
        }
        assert!(tools::read_tool(Tool::Claude, &shared).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
