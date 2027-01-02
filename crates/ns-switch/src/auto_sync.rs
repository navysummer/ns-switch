//! 事件驱动的后台自动同步（对齐 cc-switch `services/auto_sync.rs`）。
//!
//! 本地配置变更后调用 `note_change`：递增代数并启动 1 秒防抖，若期间没有新
//! 变更且云同步已启用，则上传当前配置（WebDAV / S3）。进程内只保留一个
//! 待执行任务（新变更重置计时）。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use ns_store::Store;

/// 防抖窗口（毫秒，对齐 cc-switch `AUTO_SYNC_DEBOUNCE_MS = 1000`）。
pub const DEBOUNCE_MS: u64 = 1000;

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// 纯函数：判断某代变更是否应执行同步（未被更新一代取代）。
pub fn should_flush(flushed_generation: u64, current_generation: u64) -> bool {
    flushed_generation == current_generation
}

/// 记录一次配置变更，触发防抖后的自动同步。
///
/// 未启用云同步（`sync.enabled == false` 或 URL 为空）时直接跳过。
pub fn note_change(store: Arc<RwLock<Store>>) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(DEBOUNCE_MS));
        if !should_flush(generation, GENERATION.load(Ordering::SeqCst)) {
            return; // 已被更新一代取代，由新一代任务执行
        }
        let enabled = store
            .read()
            .map(|s| {
                let cfg = &s.config().settings.sync;
                cfg.enabled && !cfg.url.is_empty()
            })
            .unwrap_or(false);
        if !enabled {
            return;
        }
        if let Ok(s) = store.read() {
            let _ = s.sync_push();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flush_only_when_generation_is_latest() {
        assert!(should_flush(3, 3));
        assert!(!should_flush(3, 4));
    }
}
