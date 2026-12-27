//! 本地静态服务（冒烟与测量共用）。
//!
//! 服务已构建的产物目录：URL 路径与目录下的文件路径逐段相同（不做任何改写），`/` 给主窗页 `index.html`；
//! `.wasm` 按 `application/wasm` 发（否则胶水 JS 的 `instantiateStreaming` 失败、退回整包读入并打一条 console 警告）。
//! 越出根目录 → 403，读不到（含目录）→ 404 `not found: <rel>`。皮肤草稿的两个替身端点复用 `hm_contract::skin::draft`：
//! `/__mock/skin-catalog` 回内置皮肤目录；`POST /__mock/skin-evaluate` 按 `content-length`（≤ 512 KiB，缺省或超限即断开）
//! 读 JSON 正文求值，解析失败回 400。HTTP/1.1 keep-alive；只有这个 POST 读请求体，其余请求一律按 GET 处理（HEAD 不发正文）。

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::browser::{Ctx, R};

pub struct Server {
    pub origin: String,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Conf {
    root: PathBuf,
    art_dir: Option<PathBuf>,
    /// measure 版服务带 `cache-control: no-store`
    no_store: bool,
}

/// 冒烟与测量共用的 MIME 表。
fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// 起服务：`port = 0` 取随机端口，只听 127.0.0.1（冒烟与测量默认不挂本机卡图缓存，保持全平台确定性）。
pub async fn start(root: &Path, port: u16, no_store: bool) -> R<Server> {
    start_with_art(root, port, no_store, None).await
}

/// 起服务并按需挂载本机 `cards/art` 缓存目录（供 `probe` / `serve` 渲染真实卡图截图）。
pub async fn start_with_art(
    root: &Path,
    port: u16,
    no_store: bool,
    art_dir: Option<PathBuf>,
) -> R<Server> {
    let root = std::fs::canonicalize(root).ctx(&format!("产物目录 {}", root.display()))?;
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .ctx("监听端口")?;
    let addr = listener.local_addr().ctx("取监听地址")?;
    let conf = Arc::new(Conf {
        root,
        art_dir,
        no_store,
    });
    let task = tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let conf = Arc::clone(&conf);
            tokio::spawn(async move {
                let _ = serve_conn(sock, &conf).await;
            });
        }
    });
    Ok(Server {
        origin: format!("http://127.0.0.1:{}", addr.port()),
        task,
    })
}

async fn serve_conn(mut sock: TcpStream, conf: &Conf) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    loop {
        // 读满一个请求头
        let head_end = loop {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            let mut chunk = [0u8; 4096];
            let n = sock.read(&mut chunk).await?;
            if n == 0 {
                return Ok(());
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > 64 * 1024 {
                return Ok(());
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        buf.drain(..head_end);
        let mut parts = head.lines().next().unwrap_or_default().split(' ');
        let method = parts.next().unwrap_or_default().to_owned();
        let target = parts.next().unwrap_or("/").to_owned();
        let close = head
            .lines()
            .any(|l| l.to_ascii_lowercase().replace(' ', "") == "connection:close");
        let (status, ctype, body) = if method == "POST" && target == "/__mock/skin-evaluate" {
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok());
            // 完整设置、两份高级 JSON 与恢复快照均装在既有 IPC 载荷界限内。
            let Some(length) = length.filter(|n| *n <= 512 * 1024) else {
                return Ok(());
            };
            while buf.len() < length {
                let mut chunk = [0u8; 4096];
                let n = sock.read(&mut chunk).await?;
                if n == 0 {
                    return Ok(());
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let input = serde_json::from_slice::<hm_contract::ipc::SkinDraftInput>(&buf[..length]);
            buf.drain(..length);
            match input {
                Ok(input) => json_response(&hm_contract::skin::draft::evaluate(input)),
                Err(_) => (
                    400,
                    Some("application/json"),
                    b"{\"ok\":false,\"error\":\"invalid\"}".to_vec(),
                ),
            }
        } else {
            respond(conf, &target).await
        };
        let reason = match status {
            200 => "OK",
            400 => "Bad Request",
            403 => "Forbidden",
            _ => "Not Found",
        };
        let mut out = format!("HTTP/1.1 {status} {reason}\r\n");
        if let Some(ct) = ctype {
            out.push_str(&format!("content-type: {ct}\r\n"));
        }
        if conf.no_store && status == 200 {
            out.push_str("cache-control: no-store\r\n");
        }
        out.push_str(&format!(
            "content-length: {}\r\nconnection: {}\r\n\r\n",
            body.len(),
            if close { "close" } else { "keep-alive" }
        ));
        sock.write_all(out.as_bytes()).await?;
        if method != "HEAD" {
            sock.write_all(&body).await?;
        }
        if close {
            return Ok(());
        }
    }
}

async fn respond(conf: &Conf, target: &str) -> (u16, Option<&'static str>, Vec<u8>) {
    if target == "/__mock/skin-catalog" {
        return json_response(&serde_json::json!({
            "builtins": hm_contract::skin::draft::catalog(),
            "defaultThumb": hm_contract::skin::draft::default_thumb(),
        }));
    }
    let Some(rel) = request_rel(target) else {
        return (400, Some("text/plain"), b"bad request".to_vec());
    };
    if let (Some(sub), Some(art_dir)) = (rel.strip_prefix("__proto/card-art/"), &conf.art_dir) {
        if let Some(resp) = serve_cached_art(art_dir, sub).await {
            return resp;
        }
    }
    let rel_or_index = if rel.is_empty() {
        "index.html"
    } else {
        rel.as_str()
    };
    let Some(file) = join_inside(&conf.root, rel_or_index) else {
        return (403, None, Vec::new());
    };
    match tokio::fs::read(&file).await {
        Ok(data) => (200, Some(mime(&file)), data),
        Err(_) => (
            404,
            Some("text/plain"),
            format!("not found: {rel}").into_bytes(),
        ),
    }
}

fn json_response(value: &impl serde::Serialize) -> (u16, Option<&'static str>, Vec<u8>) {
    (
        200,
        Some("application/json"),
        serde_json::to_vec(value).expect("finite skin DTO"),
    )
}

async fn serve_cached_art(
    art_dir: &Path,
    sub: &str,
) -> Option<(u16, Option<&'static str>, Vec<u8>)> {
    if sub.is_empty()
        || sub.contains("..")
        || !sub.ends_with(".png")
        || !sub
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b'.'))
    {
        return None;
    }
    let flat = sub.replace('/', "_");
    let mut candidates = vec![art_dir.join(&flat)];
    if flat.contains("_256_") {
        candidates.push(art_dir.join(flat.replacen("_256_", "_512_", 1)));
    } else if flat.contains("_512_") {
        candidates.push(art_dir.join(flat.replacen("_512_", "_256_", 1)));
    }
    if flat.starts_with("render_zhCN_") {
        let en = flat.replacen("render_zhCN_", "render_enUS_", 1);
        candidates.push(art_dir.join(&en));
        if en.contains("_512_") {
            candidates.push(art_dir.join(en.replacen("_512_", "_256_", 1)));
        } else if en.contains("_256_") {
            candidates.push(art_dir.join(en.replacen("_256_", "_512_", 1)));
        }
    }
    let is_premium = ["_golden.png", "_diamond.png", "_signature.png"]
        .iter()
        .any(|sfx| flat.ends_with(sfx));
    if !is_premium {
        if let Some(rest) = flat
            .strip_prefix("render_zhCN_512_")
            .or_else(|| flat.strip_prefix("render_zhCN_256_"))
            .or_else(|| flat.strip_prefix("render_enUS_512_"))
            .or_else(|| flat.strip_prefix("render_enUS_256_"))
        {
            candidates.push(art_dir.join(format!("tile_{rest}")));
        }
    }
    for path in candidates {
        if let Ok(data) = tokio::fs::read(&path).await {
            let ct = if data.starts_with(&[0xff, 0xd8, 0xff]) {
                "image/jpeg"
            } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
                "image/png"
            } else {
                mime(&path)
            };
            return Some((200, Some(ct), data));
        }
    }
    None
}

/// 请求目标 → 去掉前导 `/` 的相对路径（同 `decodeURIComponent(new URL(u, base).pathname)`：先归并 `.` / `..` 段再解码）。
fn request_rel(target: &str) -> Option<String> {
    let path = target.split(['?', '#']).next().unwrap_or("/");
    let mut segs: Vec<&str> = Vec::new();
    for seg in path.split('/').skip(1) {
        match seg {
            "." | "%2e" | "%2E" => {}
            ".." | "%2e%2e" | "%2E%2E" | ".%2e" | "%2e." => {
                segs.pop();
            }
            s => segs.push(s),
        }
    }
    // 末段是 `.` / `..` 时 URL 规范化后留一个空段（目录），这里不特别处理
    let joined = segs.join("/");
    let decoded = hm_contract::jsfmt::percent_decode(&joined)?;
    Some(decoded.trim_start_matches('/').to_owned())
}

/// `path.join(root, rel)` 并确认仍在 root 下（越界 → None）。
fn join_inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    out.starts_with(root).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn request_paths_normalize_like_url_then_decode() {
        assert_eq!(
            request_rel("/index.html?page=overlay").as_deref(),
            Some("index.html")
        );
        assert_eq!(request_rel("/").as_deref(), Some(""));
        assert_eq!(
            request_rel("/renderer/js/../index.html").as_deref(),
            Some("renderer/index.html")
        );
        assert_eq!(request_rel("/a%20b.js").as_deref(), Some("a b.js"));
        assert_eq!(
            request_rel("/../../etc/passwd").as_deref(),
            Some("etc/passwd")
        );
        assert_eq!(request_rel("/bad%zz"), None);
        // 同 `decodeURIComponent`：带符号的 `%+F` 不是两位十六进制，整条拒收
        assert_eq!(request_rel("/a%+Fb.js"), None);
        // 同一静态服务的真实草稿端点复用宿主求值；不靠 JS 重写皮肤引擎。
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let server = start(root, 0, false).await.expect("server");
        let input = hm_contract::ipc::SkinDraftInput {
            settings: hm_contract::skin::SkinSettings::default(),
            overlay_opacity: 0.4,
            prefers_light: false,
        };
        let body = serde_json::to_vec(&input).expect("input");
        let mut stream = TcpStream::connect(server.origin.trim_start_matches("http://"))
            .await
            .expect("connect");
        let header = format!("POST /__mock/skin-evaluate HTTP/1.1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        stream.write_all(header.as_bytes()).await.expect("header");
        stream.write_all(&body).await.expect("body");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.expect("response");
        let split = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("HTTP head")
            + 4;
        let reply: hm_contract::ipc::SkinDraftReply =
            serde_json::from_slice(&response[split..]).expect("draft DTO");
        assert!(reply.valid);
        assert_eq!(reply.overlay.panel_alpha, Some(0.4));
        assert_eq!(
            reply.main,
            hm_contract::skin::skin_frame_vm(&input.settings, 0.4).main
        );
    }

    #[test]
    fn join_stays_inside_root() {
        let root = Path::new("/srv/dist");
        assert_eq!(
            join_inside(root, "a/b.js"),
            Some(PathBuf::from("/srv/dist/a/b.js"))
        );
        assert_eq!(join_inside(root, "a/../../x"), None);
    }
}
