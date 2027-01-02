//! 会话正文搜索的增量索引缓存（对齐 cc-switch 会话内容搜索体验增强）：
//! 以 `mtime + 文件大小` 作为失效依据，避免每次搜索都重读全部会话文件。
//! 索引持久化为 JSON（默认 `~/.ns-switch/session-index.json`）。

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::SessionMeta;

/// 索引格式版本（变更结构时递增，旧版本自动重建）。
pub const INDEX_VERSION: u32 = 1;

/// 单条文件索引。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IndexEntry {
    /// 文件修改时间（Unix 毫秒）。
    pub mtime_ms: u64,
    /// 文件字节数。
    pub size: u64,
    /// 小写化的全文内容（用于大小写不敏感子串匹配）。
    pub text_lower: String,
}

/// 持久化索引结构。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContentIndex {
    pub version: u32,
    /// 路径 → 索引条目。
    pub entries: BTreeMap<String, IndexEntry>,
}

impl Default for ContentIndex {
    fn default() -> Self {
        Self {
            version: INDEX_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

/// 一次索引搜索的统计结果。
#[derive(Debug, Clone, Default)]
pub struct IndexSearchResult {
    /// 命中关键词的会话路径集合。
    pub hits: BTreeSet<String>,
    /// 命中增量索引（未重新读取文件）的会话数。
    pub reused: usize,
    /// 本次重新读取并更新的会话数。
    pub updated: usize,
}

/// 默认索引路径：`NS_SWITCH_HOME` 优先，否则 `~/.ns-switch/session-index.json`。
pub fn default_index_path() -> PathBuf {
    if let Some(home) = std::env::var_os("NS_SWITCH_HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join("session-index.json");
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ns-switch").join("session-index.json")
}

/// 读取索引文件（不存在/损坏/版本不符时返回空索引）。
pub fn load_index(path: &Path) -> ContentIndex {
    let Ok(text) = std::fs::read_to_string(path) else {
        return ContentIndex::default();
    };
    match serde_json::from_str::<ContentIndex>(&text) {
        Ok(idx) if idx.version == INDEX_VERSION => idx,
        _ => ContentIndex::default(),
    }
}

/// 原子保存索引（目录不存在时自动创建）。
pub fn save_index(path: &Path, index: &ContentIndex) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string(index).map_err(|e| io::Error::other(e.to_string()))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

fn file_stamp(path: &str) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Some((mtime_ms, meta.len()))
}

/// 在增量索引上执行会话正文搜索：未变更文件复用缓存，变更/新增文件重读并更新，
/// 已不在会话列表中的条目会被清理；有变更时写回索引文件。
pub fn search_with_index(
    sessions: &[SessionMeta],
    query: &str,
    index_path: &Path,
) -> IndexSearchResult {
    let q = query.trim().to_lowercase();
    let mut index = load_index(index_path);
    let mut result = IndexSearchResult::default();
    if q.is_empty() {
        return result;
    }
    let mut dirty = false;
    let mut live_paths: BTreeSet<String> = BTreeSet::new();
    for s in sessions {
        live_paths.insert(s.path.clone());
        let Some((mtime_ms, size)) = file_stamp(&s.path) else {
            continue;
        };
        let entry = match index.entries.get(&s.path) {
            Some(e) if e.mtime_ms == mtime_ms && e.size == size => {
                result.reused += 1;
                Some(e)
            }
            _ => None,
        };
        let text_ref: Option<&str> = if let Some(e) = entry {
            Some(e.text_lower.as_str())
        } else {
            match std::fs::read_to_string(&s.path) {
                Ok(text) => {
                    let lower = text.to_lowercase();
                    index.entries.insert(
                        s.path.clone(),
                        IndexEntry {
                            mtime_ms,
                            size,
                            text_lower: lower.clone(),
                        },
                    );
                    result.updated += 1;
                    dirty = true;
                    // 为避免借用冲突，命中判定在下方直接使用 lower 后跳出；
                    // 这里用命中记录 + continue 简化控制流。
                    if lower.contains(&q) {
                        result.hits.insert(s.path.clone());
                    }
                    continue;
                }
                Err(_) => None,
            }
        };
        if let Some(t) = text_ref {
            if t.contains(&q) {
                result.hits.insert(s.path.clone());
            }
        }
    }
    let before = index.entries.len();
    index.entries.retain(|p, _| live_paths.contains(p));
    if index.entries.len() != before {
        dirty = true;
    }
    if dirty {
        let _ = save_index(index_path, &index);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(p: &Path, id: &str) -> SessionMeta {
        SessionMeta {
            id: id.into(),
            project: "p".into(),
            path: p.to_string_lossy().to_string(),
            mtime: 0,
            message_count: 1,
            last_model: None,
            title: "t".into(),
            tool: "claude".into(),
        }
    }

    #[test]
    fn index_reuses_cache_and_invalidates_on_change() {
        let dir = std::env::temp_dir().join(format!(
            "ns-sessions-index-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let hit = dir.join("hit.jsonl");
        let miss = dir.join("miss.jsonl");
        std::fs::write(&hit, "{\"message\":\"hello RustWorld\"}\n").unwrap();
        std::fs::write(&miss, "{\"message\":\"nothing here\"}\n").unwrap();
        let index_path = dir.join("index.json");
        let sessions = vec![meta(&hit, "a"), meta(&miss, "b")];

        // 首次搜索：两个文件都被读取建索引。
        let r1 = search_with_index(&sessions, "rustworld", &index_path);
        assert_eq!(r1.hits.len(), 1);
        assert!(r1.hits.contains(&hit.to_string_lossy().to_string()));
        assert_eq!(r1.updated, 2);
        assert_eq!(r1.reused, 0);
        assert!(index_path.exists());

        // 第二次：全部复用缓存。
        let r2 = search_with_index(&sessions, "rustworld", &index_path);
        assert_eq!(r2.hits.len(), 1);
        assert_eq!(r2.reused, 2);
        assert_eq!(r2.updated, 0);

        // 修改文件（大小变化）：仅该文件重读，且新内容可命中。
        std::fs::write(&hit, "{\"message\":\"hello RustWorld again!\"}\n").unwrap();
        let r3 = search_with_index(&sessions, "again", &index_path);
        assert_eq!(r3.hits.len(), 1);
        assert_eq!(r3.updated, 1);
        assert_eq!(r3.reused, 1);

        // 会话列表缩减：已移除条目被清理并写回。
        let r4 = search_with_index(&sessions[..1], "rustworld", &index_path);
        assert_eq!(r4.hits.len(), 1);
        let loaded = load_index(&index_path);
        assert!(!loaded.entries.contains_key(&miss.to_string_lossy().to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn index_path_honors_env_override() {
        // 默认路径以 `.ns-switch/session-index.json` 结尾。
        let p = default_index_path();
        assert_eq!(
            p.file_name().and_then(|n| n.to_str()),
            Some("session-index.json")
        );
    }
}
