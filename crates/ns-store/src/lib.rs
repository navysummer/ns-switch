//! ns-store — `~/.ns-switch/config.json` SSOT 读写。
//!
//! 所有状态以 config.json 为准（SSOT 模式，不写供应商副本文件）。
//! 原子写：临时文件 + rename；启动时校验并回退损坏文件。

mod privacy;
mod store;
mod sync_crypto;
mod sync_protocol;

pub use privacy::*;
pub use store::*;
pub use sync_crypto::*;
pub use sync_protocol::*;
