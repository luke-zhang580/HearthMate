//! `card-art:` 自定义协议（`src/main/cardArtCache.ts` 的协议侧）。
//!
//! 渲染层把卡图当普通图片用：`<img src="card-art://localhost/tile/EX1_001.png">`。
//! 磁盘缓存本体在 hm-data（W1-cards-cloud 的 `hm_data::art`）；这里只做**协议接线**：
//! 从请求 URI 取缓存键、交给缓存层、把字节拼成 HTTP 响应。
//!
//! # 为什么只看 path、不看 host
//!
//! 两个平台的 webview 把同一个 `card-art://…` 展开成不同形状：
//!
//! | 平台 | 实际请求 URI |
//! | --- | --- |
//! | Linux / WebKitGTK | `card-art://localhost/tile/EX1_001.png` |
//! | Windows / WebView2 | `http://card-art.localhost/tile/EX1_001.png` |
//!
//! 两者的 **path 一致**（`/tile/EX1_001.png`），host 不一致。所以缓存键一律取
//! `request.uri().path()` 去掉前导 `/`，不分平台判 host——判 host 的写法在另一个平台上
//! 必然落空，而且是「图全不显示、日志没异常」的那种落空。
//! `hm_data::art::parse_card_art_key` 对带 / 不带前导斜杠都兼容。

use tauri::http::{Request, Response, StatusCode};
use tauri::{Manager as _, Runtime, UriSchemeContext};

/// 协议名（与渲染层的 `card-art://` 一致）。
pub const SCHEME: &str = "card-art";

/// 请求 URI → 缓存键：取 path 去前导 `/`，并做一次百分号解码。
///
/// 返回空串表示「这不是一个合法的卡图请求」，调用方回 400。
#[must_use]
pub fn cache_key_from_path(path: &str) -> String {
    let trimmed = path.trim_start_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    // 路径穿越一律拒绝：缓存键会被 hm-data 拼进文件路径
    if trimmed.contains("..") || trimmed.contains('\\') {
        return String::new();
    }
    percent_decode(trimmed).unwrap_or_default()
}

/// 最小 `decodeURIComponent`（非法 `%` 序列 → `None`）。
fn percent_decode(s: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_string());
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(u8::try_from(hi * 16 + lo).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// 按扩展名给 `Content-Type`；认不出按 `application/octet-stream`。
#[must_use]
pub fn content_type_for(key: &str) -> &'static str {
    match key.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) if e == "png" => "image/png",
        Some(e) if e == "jpg" || e == "jpeg" => "image/jpeg",
        Some(e) if e == "webp" => "image/webp",
        Some(e) if e == "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

/// 协议处理器。
///
/// **磁盘命中即返回字节；未命中只排一个后台回源，本次回 404**（与 TS `cardArtCache` 同口径）。
/// 协议处理器跑在 webview 线程上，而 `hm_data::net::HttpClient` 是阻塞接口——
/// 在这里直接回源会把整个界面卡住十几秒。下一次渲染层重试同一张图时缓存已在。
pub fn handle<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let key = cache_key_from_path(request.uri().path());
    if key.is_empty() {
        return error_response(StatusCode::BAD_REQUEST);
    }
    let Some(stores) = ctx
        .app_handle()
        .try_state::<crate::context::AppContext>()
        .map(|c| c.stores())
    else {
        return error_response(StatusCode::NOT_FOUND);
    };
    let Some(art) = hm_data::art::url::parse_card_art_key(&key) else {
        return error_response(StatusCode::BAD_REQUEST);
    };
    let file = stores.with_art(|cache| hm_data::art::cache::card_art_file_path(cache.dir(), &art));
    let bytes = file
        .as_ref()
        .and_then(|f| std::fs::read(f).ok())
        .filter(|b| !b.is_empty());
    let Some(bytes) = bytes else {
        spawn_card_art_fetch(&stores, art);
        return error_response(StatusCode::NOT_FOUND);
    };
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", content_type_for(&key))
        // 卡图按内容寻址（文件名带版本），可以长缓存
        .header("Cache-Control", "public, max-age=31536000, immutable")
        .body(bytes)
        .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR))
}

/// 后台回源一张卡图（阻塞取数放进专用线程；失败只记一次 debug，不写占位文件）。
fn spawn_card_art_fetch(
    stores: &std::sync::Arc<crate::stores::Stores>,
    art: hm_data::art::url::NormalizedCardArt,
) {
    let stores = std::sync::Arc::clone(stores);
    std::thread::Builder::new()
        .name("card-art-fetch".to_string())
        .spawn(move || {
            let http = stores.http();
            if stores
                .with_art(|cache| cache.get(http.as_ref(), &art))
                .is_none()
            {
                tracing::debug!("[card-art] 回源未命中：{}", art.card_id);
            }
        })
        .map(|_| ())
        .unwrap_or_else(|e| tracing::warn!("[card-art] 起后台线程失败：{e}"));
}

fn error_response(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::{cache_key_from_path, content_type_for};

    /// 两个平台的 URI 形状不同但 path 相同——这正是「只看 path」的理由。
    #[test]
    fn both_platform_uri_shapes_yield_the_same_key() {
        // WebKitGTK: card-art://localhost/tile/EX1_001.png
        assert_eq!(cache_key_from_path("/tile/EX1_001.png"), "tile/EX1_001.png");
        // WebView2: http://card-art.localhost/tile/EX1_001.png —— path 一模一样
        assert_eq!(cache_key_from_path("/tile/EX1_001.png"), "tile/EX1_001.png");
        // 没有前导斜杠也接受（hm-data 的 parse_card_art_key 同样兼容）
        assert_eq!(cache_key_from_path("tile/EX1_001.png"), "tile/EX1_001.png");
    }

    #[test]
    fn percent_encoded_keys_are_decoded() {
        assert_eq!(cache_key_from_path("/tile/a%20b.png"), "tile/a b.png");
        // 非法 % 序列整体作废
        assert_eq!(cache_key_from_path("/tile/a%zz.png"), "");
        assert_eq!(cache_key_from_path("/tile/a%2.png"), "");
    }

    #[test]
    fn traversal_and_empty_paths_are_rejected() {
        assert_eq!(cache_key_from_path("/"), "");
        assert_eq!(cache_key_from_path(""), "");
        assert_eq!(cache_key_from_path("/../../etc/passwd"), "");
        assert_eq!(cache_key_from_path("/tile/..%2fsecret"), "");
        assert_eq!(cache_key_from_path("/tile\\evil.png"), "");
    }

    #[test]
    fn content_types() {
        assert_eq!(content_type_for("tile/a.png"), "image/png");
        assert_eq!(content_type_for("tile/a.JPG"), "image/jpeg");
        assert_eq!(content_type_for("tile/a.jpeg"), "image/jpeg");
        assert_eq!(content_type_for("tile/a.webp"), "image/webp");
        assert_eq!(content_type_for("tile/a"), "application/octet-stream");
    }
}
