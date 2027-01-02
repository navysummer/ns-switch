//! Codex 统一会话历史（对齐 cc-switch `codex_history_migration.rs` 核心语义）。
//!
//! Codex 会话按 `model_provider` 分桶（rollout jsonl 的 `session_meta` 与
//! state DB 的 `threads.model_provider`）。切换供应商会让历史分裂到不同桶。
//! 开启「统一会话历史」后，切换写入固定 provider 桶 `ns-switch`；本模块负责
//! 把既有历史迁移到统一桶（先备份），并可一键从备份还原。

use std::path::{Path, PathBuf};

/// 统一桶 provider id（与 switch_engine 保持一致）。
pub const UNIFIED_PROVIDER_ID: &str = "ns-switch";

/// 迁移结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationOutcome {
    pub jsonl_files: usize,
    pub db_rows: usize,
    pub providers: Vec<String>,
}

/// Codex 配置目录（`CODEX_HOME` 优先，否则 `~/.codex`）。
pub fn codex_dir(home: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("CODEX_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    home.join(".codex")
}

/// 递归收集 `.jsonl` 文件。
fn collect_jsonl(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_jsonl(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(p);
        }
    }
}

fn sql_quote(s: &str) -> String {
    s.replace('\'', "''")
}

fn run_sqlite(db: &Path, sql: &str) -> Result<String, String> {
    let out = std::process::Command::new("sqlite3")
        .arg(db)
        .arg(sql)
        .output()
        .map_err(|e| format!("sqlite3 不可用: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn db_has_threads(db: &Path) -> bool {
    run_sqlite(
        db,
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='threads';",
    )
    .map(|s| s.trim() == "1")
    .unwrap_or(false)
}

/// 列出 Codex 目录下含 `threads` 表的 sqlite 数据库。
fn state_dbs(codex_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(codex_dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if (ext == "sqlite" || ext == "db") && p.is_file() && db_has_threads(&p) {
            out.push(p);
        }
    }
    out.sort();
    out
}

/// 统计当前各 provider 桶的线程数（用于界面展示）。
pub fn bucket_counts(home: &Path) -> Vec<(String, usize)> {
    let dir = codex_dir(home);
    let mut map: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for db in state_dbs(&dir) {
        if let Ok(s) = run_sqlite(
            &db,
            "SELECT COALESCE(model_provider,''), COUNT(*) FROM threads GROUP BY model_provider;",
        ) {
            for line in s.lines() {
                let mut it = line.splitn(2, '|');
                let name = it.next().unwrap_or("").trim().to_string();
                let count = it.next().unwrap_or("0").trim().parse::<usize>().unwrap_or(0);
                if !name.is_empty() && count > 0 {
                    *map.entry(name).or_insert(0) += count;
                }
            }
        }
    }
    map.into_iter().collect()
}

/// 扫描 rollout jsonl 中 session_meta 的 model_provider 桶集合。
fn scan_jsonl_buckets(codex_dir: &Path) -> Vec<String> {
    let mut files = Vec::new();
    collect_jsonl(&codex_dir.join("sessions"), &mut files);
    let mut set = std::collections::BTreeSet::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if v.get("type").and_then(|t| t.as_str()) != Some("session_meta") {
                continue;
            }
            if let Some(p) = v
                .get("payload")
                .and_then(|p| p.get("model_provider"))
                .and_then(|p| p.as_str())
            {
                if !p.is_empty() {
                    set.insert(p.to_string());
                }
            }
        }
    }
    set.into_iter().collect()
}

/// 原子写文本文件（同目录临时文件 + rename）。
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("tmp")
    ));
    std::fs::write(&tmp, bytes).map_err(|e| format!("写入临时文件失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换文件失败: {e}"))
}

/// 改写 rollout jsonl 中的 provider 桶：返回改写文件数。
pub fn migrate_jsonl(
    codex_dir: &Path,
    backup_root: &Path,
    from_providers: &[String],
    unified: &str,
) -> Result<usize, String> {
    let mut files = Vec::new();
    collect_jsonl(&codex_dir.join("sessions"), &mut files);
    let mut changed = 0usize;
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let mut lines_out: Vec<String> = Vec::new();
        let mut file_changed = false;
        for line in text.lines() {
            let Ok(mut v) = serde_json::from_str::<serde_json::Value>(line) else {
                lines_out.push(line.to_string());
                continue;
            };
            let is_meta = v.get("type").and_then(|t| t.as_str()) == Some("session_meta");
            let provider = v
                .get("payload")
                .and_then(|p| p.get("model_provider"))
                .and_then(|p| p.as_str())
                .map(str::to_string);
            if is_meta {
                if let Some(p) = provider {
                    if p != unified && (from_providers.is_empty() || from_providers.contains(&p)) {
                        if let Some(payload) = v.get_mut("payload").and_then(|p| p.as_object_mut()) {
                            payload.insert(
                                "model_provider".into(),
                                serde_json::Value::String(unified.to_string()),
                            );
                            file_changed = true;
                        }
                    }
                }
            }
            lines_out.push(if file_changed {
                serde_json::to_string(&v).unwrap_or_else(|_| line.to_string())
            } else {
                line.to_string()
            });
        }
        if !file_changed {
            continue;
        }
        // 首次改写前备份原始文件（保留目录结构）。
        let rel = f.strip_prefix(codex_dir).unwrap_or(&f);
        let backup_path = backup_root.join("jsonl").join(rel);
        if !backup_path.exists() {
            if let Some(parent) = backup_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建备份目录失败: {e}"))?;
            }
            std::fs::copy(&f, &backup_path).map_err(|e| format!("备份 jsonl 失败: {e}"))?;
        }
        let mut content = lines_out.join("\n");
        if text.ends_with('\n') {
            content.push('\n');
        }
        atomic_write(&f, content.as_bytes())?;
        changed += 1;
    }
    Ok(changed)
}

/// 改写 state DB `threads.model_provider`：返回改写行数。
pub fn migrate_dbs(
    codex_dir: &Path,
    backup_root: &Path,
    from_providers: &[String],
    unified: &str,
) -> Result<usize, String> {
    let dbs = state_dbs(codex_dir);
    let mut rows = 0usize;
    for db in dbs {
        let cond = if from_providers.is_empty() {
            format!("model_provider != '' AND model_provider != '{}'", sql_quote(unified))
        } else {
            let list = from_providers
                .iter()
                .filter(|p| p.as_str() != unified)
                .map(|p| format!("'{}'", sql_quote(p)))
                .collect::<Vec<_>>()
                .join(",");
            if list.is_empty() {
                continue;
            }
            format!("model_provider IN ({list})")
        };
        let count_sql = format!("SELECT COUNT(*) FROM threads WHERE {cond};");
        let n = run_sqlite(&db, &count_sql)
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if n == 0 {
            continue;
        }
        // 备份数据库文件（首次）。
        let name = db.file_name().and_then(|n| n.to_str()).unwrap_or("state.db");
        let backup_path = backup_root.join("db").join(name);
        if !backup_path.exists() {
            if let Some(parent) = backup_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建备份目录失败: {e}"))?;
            }
            std::fs::copy(&db, &backup_path).map_err(|e| format!("备份数据库失败: {e}"))?;
        }
        let sql = format!(
            "UPDATE threads SET model_provider = '{}' WHERE {cond};",
            sql_quote(unified)
        );
        run_sqlite(&db, &sql)?;
        rows += n;
    }
    Ok(rows)
}

/// 执行迁移：把所有非统一桶的既有 Codex 会话历史迁入统一桶（先备份）。
pub fn migrate_codex_history(home: &Path, backup_root: &Path) -> Result<MigrationOutcome, String> {
    let dir = codex_dir(home);
    if !dir.exists() {
        return Err(format!("Codex 目录不存在: {}", dir.display()));
    }
    let mut providers = bucket_counts(home)
        .into_iter()
        .map(|(p, _)| p)
        .collect::<Vec<_>>();
    for p in scan_jsonl_buckets(&dir) {
        if !providers.contains(&p) {
            providers.push(p);
        }
    }
    providers.retain(|p| p != UNIFIED_PROVIDER_ID);
    let jsonl_files = migrate_jsonl(&dir, backup_root, &providers, UNIFIED_PROVIDER_ID)?;
    let db_rows = migrate_dbs(&dir, backup_root, &providers, UNIFIED_PROVIDER_ID)?;
    Ok(MigrationOutcome {
        jsonl_files,
        db_rows,
        providers,
    })
}

/// 备份根目录是否存在迁移备份。
pub fn has_backup(backup_root: &Path) -> bool {
    backup_root.join("jsonl").exists() || backup_root.join("db").exists()
}

/// 从备份还原 jsonl 与 state DB：返回还原文件数。
pub fn restore_codex_history(codex_dir: &Path, backup_root: &Path) -> Result<usize, String> {
    let mut restored = 0usize;
    let jroot = backup_root.join("jsonl");
    if jroot.exists() {
        let mut files = Vec::new();
        collect_jsonl(&jroot, &mut files);
        for f in files {
            let rel = f.strip_prefix(&jroot).map_err(|e| e.to_string())?;
            let target = codex_dir.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
            }
            std::fs::copy(&f, &target).map_err(|e| format!("还原 jsonl 失败: {e}"))?;
            restored += 1;
        }
    }
    let droot = backup_root.join("db");
    if let Ok(rd) = std::fs::read_dir(&droot) {
        for entry in rd.flatten() {
            let f = entry.path();
            if !f.is_file() {
                continue;
            }
            let name = match f.file_name() {
                Some(n) => n,
                None => continue,
            };
            let target = codex_dir.join(name);
            // 清理可能存在的 WAL/SHM，避免旧日志覆盖还原内容。
            let _ = std::fs::remove_file(codex_dir.join(format!(
                "{}-wal",
                name.to_string_lossy()
            )));
            let _ = std::fs::remove_file(codex_dir.join(format!(
                "{}-shm",
                name.to_string_lossy()
            )));
            std::fs::copy(&f, &target).map_err(|e| format!("还原数据库失败: {e}"))?;
            restored += 1;
        }
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_home(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ns-codex-history-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn migrate_jsonl_and_restore_roundtrip() {
        let home = tmp_home("jsonl");
        let codex = codex_dir(&home);
        let sess = codex.join("sessions").join("2026").join("01");
        std::fs::create_dir_all(&sess).unwrap();
        let f = sess.join("rollout-1.jsonl");
        let original = concat!(
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"t1\",\"model_provider\":\"openai\",\"cwd\":\"/x\"}}\n",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\"}}\n",
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"t2\",\"model_provider\":\"other\"}}\n"
        );
        std::fs::write(&f, original).unwrap();
        let backup = home.join("backup");
        let out = migrate_codex_history(&home, &backup).unwrap();
        assert_eq!(out.jsonl_files, 1);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("\"model_provider\":\"ns-switch\""), "{text}");
        assert!(!text.contains("\"model_provider\":\"openai\""), "{text}");
        // 保留其他行内容
        assert!(text.contains("\"role\":\"user\""), "{text}");
        assert!(text.contains("\"cwd\":\"/x\""), "{text}");
        assert!(has_backup(&backup));
        // 再迁移一次幂等
        let out2 = migrate_codex_history(&home, &backup).unwrap();
        assert_eq!(out2.jsonl_files, 0);
        // 还原回原始内容
        let n = restore_codex_history(&codex, &backup).unwrap();
        assert_eq!(n, 1);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), original);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn migrate_state_db_and_restore() {
        if std::process::Command::new("sqlite3").arg("--version").output().is_err() {
            return;
        }
        let home = tmp_home("db");
        let codex = codex_dir(&home);
        std::fs::create_dir_all(&codex).unwrap();
        let db = codex.join("state_5.sqlite");
        let init = "CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT);\
            INSERT INTO threads VALUES ('t1','openai'),('t2','openai'),('t3','custom'),('t4','ns-switch');";
        run_sqlite(&db, init).unwrap();
        let before = bucket_counts(&home);
        assert!(before.iter().any(|(p, n)| p == "openai" && *n == 2));
        let backup = home.join("backup");
        let out = migrate_codex_history(&home, &backup).unwrap();
        assert_eq!(out.db_rows, 3, "openai 2 行 + custom 1 行");
        let after = bucket_counts(&home);
        assert!(after.iter().any(|(p, n)| p == "ns-switch" && *n == 4), "{after:?}");
        assert!(!after.iter().any(|(p, _)| p == "openai"));
        // 还原后恢复原分布
        let n = restore_codex_history(&codex, &backup).unwrap();
        assert_eq!(n, 1);
        let restored = bucket_counts(&home);
        assert!(restored.iter().any(|(p, n)| p == "openai" && *n == 2), "{restored:?}");
        let _ = std::fs::remove_dir_all(&home);
    }
}
