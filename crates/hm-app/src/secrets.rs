//! 密钥存储（WP-2C 预声明的空模块，L1 存储）：OBS / Twitch / HTTP 覆盖页等凭据的读写。
//!
//! 将由 `src/integrations/secrets.rs` 整文件 `git mv` 过来（W2 / P2-3，切法 B8），`integrations/mod.rs` 留 `pub use`，
//! 断开 settings → integrations 的边；`xtask/src/locks/copy.rs` 的读取路径同步改。
