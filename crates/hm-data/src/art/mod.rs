//! 卡图缓存（`card-art:` 协议的磁盘侧）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `src/shared/cardArt.ts` | [`url`] |
//! | `archive/electron-ts:src/main/cardArtCache.ts` | [`cache`] |

pub mod cache;
pub mod url;

pub use cache::CardArtCache;
pub use url::{
    card_art_cache_key, card_art_upstream_urls_with, normalize_card_art, parse_card_art_key,
    NormalizedCardArt,
};
