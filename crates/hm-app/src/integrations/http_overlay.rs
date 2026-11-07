//! OBS 浏览器源 HTTP 覆盖页（`archive/electron-ts:src/main/httpOverlay.ts` → `axum` + `hyper`）。
//!
//! 只绑 `127.0.0.1`，两条路由：
//!
//! | 路由 | 内容 | 头 |
//! | --- | --- | --- |
//! | `GET /deck`（含 `/deck/`） | 自包含 HTML（深色透明底、金色系），内嵌 token 供页面每 2 s 轮询 | `text/html; charset=utf-8`、`no-store`、`nosniff` |
//! | `GET /deck.json` | 当前卡组 JSON | `application/json; charset=utf-8`、`no-store`、`nosniff` |
//!
//! 三道门，顺序与 TS 一致：
//!
//! 1. **Host 头校验**在路由之前（[`host_guard`]）——服务本就只绑 127.0.0.1，此检查用于挡
//!    DNS rebinding（攻击域名解析到 127.0.0.1 后从浏览器同源读本服务）。不合法直接 403，
//!    连 404 都不给（与 TS `handle()` 的第一段一致）。
//! 2. **token 校验**（[`token_matches`]）：query `?token=` 或请求头 `x-overlay-token`，
//!    **先各自 SHA-256 再常量时间比较**——长度差异也不泄露时序。不匹配 401。
//! 3. 路由；其余一律 404。
//!
//! 页面自身的 CSP 是 `default-src 'none'` 基线（内容均已转义，CSP 是纵深兜底）。
//!
//! # 与 TS 的差异（连接层超时口径）
//!
//! Node 版在 `http.Server` 上显式设了 `timeout` 15 s / `headersTimeout` 10 s /
//! `requestTimeout` 10 s / `maxConnections` 32。Rust 侧用 `hyper` 的连接构建器复现前两项
//! （[`HEADER_READ_TIMEOUT`]、[`CONNECTION_TIMEOUT`]），`maxConnections` 用一个
//! [`tokio::sync::Semaphore`] 复现（[`MAX_CONNECTIONS`]）；`requestTimeout` 在本服务里
//! 与 `headersTimeout` 同义（没有请求体），不单列。

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::{RawQuery, State},
    http::{header, HeaderMap, Request, Response, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::get,
    Router,
};
use hm_core::types::{DeckVM, HttpOverlayErrorKind, HttpOverlayErrorVM, Lang};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq as _;
use tokio::{
    net::TcpListener,
    sync::{watch, Semaphore},
    task::JoinHandle,
};
use tower::ServiceExt as _;

use super::{IntegrationError, IntegrationHost};
use crate::secrets::normalize_or_new_token;

/* ═══════════════════════════════════ 常量 ═══════════════════════════════════ */

/// 监听端口默认值（`httpOverlay.ts:66 DEFAULT_HTTP_OVERLAY_PORT`）。
pub const DEFAULT_HTTP_OVERLAY_PORT: u16 = 9666;
/// `listen` 是异步的：短暂轮询后再把失败 / URL 刷到状态页
/// （`httpOverlay.ts:68 HTTP_OVERLAY_READY_POLL_MS`）。
pub const HTTP_OVERLAY_READY_POLL_MS: u64 = 150;
/// 请求头读取超时（Node 的 `server.headersTimeout`）。
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// 单连接存活上限（Node 的 `server.timeout`）。
pub const CONNECTION_TIMEOUT: Duration = Duration::from_secs(15);
/// 并发连接上限（Node 的 `server.maxConnections`）。
pub const MAX_CONNECTIONS: usize = 32;
/// accept 持续失败（句柄耗尽等）时的退避起点与上限（毫秒）：从起点起每连败一次翻倍，到上限为止。
const ACCEPT_BACKOFF_MIN_MS: u64 = 100;
const ACCEPT_BACKOFF_MAX_MS: u64 = 1_000;
/// accept 连续失败时日志的节流窗口：首条照记，之后每个窗口最多一条摘要。
const ACCEPT_ERROR_LOG_WINDOW: Duration = Duration::from_secs(60);

/* ═════════════════════════════════ 下发 JSON ═════════════════════════════════ */

/// 覆盖页里的一张牌（`httpOverlay.ts:5 OverlayDeckCardJson`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayDeckCardJson {
    /// 卡名
    pub name: String,
    /// 剩余张数
    pub remaining: i64,
    /// 法力费用（`CardsDb` 解析）；缺省时不渲染费用宝石
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<i64>,
}

/// 备牌区分组（乐队经理 ETC / 千变机甲）（`httpOverlay.ts:13 OverlaySideboardJson`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySideboardJson {
    /// 主人卡名
    pub owner: String,
    /// 组内卡牌
    pub cards: Vec<OverlaySideboardCardJson>,
}

/// 备牌区里的一张牌。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySideboardCardJson {
    /// 卡名
    pub name: String,
    /// 张数
    pub count: i64,
}

/// 覆盖页的卡组载荷（`httpOverlay.ts:18 OverlayDeckJson`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayDeckJson {
    /// 卡组名
    pub name: String,
    /// 剩余总张数
    pub total_remaining: i64,
    /// 牌表
    pub cards: Vec<OverlayDeckCardJson>,
    /// 备牌区分组；无备牌时可缺省或空数组
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sideboards: Option<Vec<OverlaySideboardJson>>,
}

impl OverlayDeckJson {
    /// `httpOverlay.ts:31 deckToOverlayJson`。
    ///
    /// 备牌区张数取 `remaining`（TS 是 `c.remaining ?? c.initial ?? 0`，
    /// `CardVM` 在 Rust 侧两者都是非可选 `i64`，`remaining` 恒有值）。
    #[must_use]
    pub fn from_deck_vm(deck: &DeckVM) -> Self {
        Self {
            name: deck.name.clone(),
            total_remaining: deck.total_remaining,
            cards: deck
                .cards
                .iter()
                .map(|c| OverlayDeckCardJson {
                    name: c.name.clone(),
                    remaining: c.remaining,
                    cost: Some(c.cost),
                })
                .collect(),
            sideboards: Some(
                deck.sideboards
                    .iter()
                    .map(|sb| OverlaySideboardJson {
                        owner: sb.owner_name.clone(),
                        cards: sb
                            .cards
                            .iter()
                            .map(|c| OverlaySideboardCardJson {
                                name: c.name.clone(),
                                count: c.remaining,
                            })
                            .collect(),
                    })
                    .collect(),
            ),
        }
    }
}

/* ═══════════════════════════════════ 纯函数 ═══════════════════════════════════ */

/// Host 头校验：仅接受 `127.0.0.1` / `localhost` / `[::1]`（可带端口）
/// （`httpOverlay.ts:59 isAllowedHostHeader`）。
#[must_use]
pub fn is_allowed_host_header(host: Option<&str>) -> bool {
    let Some(h) = host else {
        return false;
    };
    let h = h.trim().to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    // `[::1]:9666` → `[::1]`；`localhost:9666` → `localhost`
    let name = if h.starts_with('[') {
        match h.rfind("]:") {
            Some(i) if h[i + 2..].chars().all(|c| c.is_ascii_digit()) && i + 2 < h.len() => {
                h[..=i].to_owned()
            }
            _ => h.clone(),
        }
    } else {
        match h.rfind(':') {
            Some(i) if i + 1 < h.len() && h[i + 1..].chars().all(|c| c.is_ascii_digit()) => {
                h[..i].to_owned()
            }
            _ => h.clone(),
        }
    };
    name == "127.0.0.1" || name == "localhost" || name == "[::1]"
}

/// 监听端口：非法 / 0 / 越界回退 [`DEFAULT_HTTP_OVERLAY_PORT`]
/// （`httpOverlay.ts:71 httpOverlayListenPort`）。
#[must_use]
pub fn http_overlay_listen_port(raw: i64) -> u16 {
    u16::try_from(raw)
        .ok()
        .filter(|&p| p >= 1)
        .unwrap_or(DEFAULT_HTTP_OVERLAY_PORT)
}

/// 未启用 / 启动失败 / 尚未监听时不下发 URL（token 不进广播）
/// （`httpOverlay.ts:87 httpOverlayUrlIfReady`）。
#[must_use]
pub fn http_overlay_url_if_ready(enabled: bool, failed: bool, url: Option<&str>) -> Option<String> {
    if !enabled || failed {
        return None;
    }
    url.filter(|u| !u.is_empty()).map(str::to_owned)
}

/// 常量时间比较 token：先各自 SHA-256 对齐长度，长度差异不泄露时序
/// （`httpOverlay.ts:180 safeTokenEqual`）。
#[must_use]
pub fn token_matches(provided: &str, expected: &str) -> bool {
    if expected.is_empty() || provided.is_empty() {
        return false;
    }
    let a = Sha256::digest(provided.as_bytes());
    let b = Sha256::digest(expected.as_bytes());
    a.as_slice().ct_eq(b.as_slice()).into()
}

/// 元素文本与属性值通用转义：含单引号（A-27），供单引号属性插入点也安全
/// （`httpOverlay.ts:381 escapeHtml`）。
#[must_use]
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/* ═══════════════════════════════ HTML 模板 ═══════════════════════════════ */

/// `<head>` 的静态部分：CSP、viewport、标题与整段样式（`httpOverlay.ts:225-311` 逐字搬）。
const HTML_HEAD: &str = r#"<head>
<meta charset="utf-8" />
<!-- CSP 纵深（内容均已转义，此处兜底）：default-src 'none' 基线；页面自身为内联样式/脚本
     故放行 unsafe-inline；connect-src 'self' 仅允许轮询同源 /deck.json；base-uri/form-action
     不随 default-src 回退，显式关死 -->
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>HearthMate Deck</title>
<style>
  html, body {
    margin: 0;
    padding: 0;
    background: transparent;
    color: #e8c872;
    font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
    font-size: 14px;
    line-height: 1.35;
  }
  #wrap {
    padding: 8px 10px;
    background: rgba(12, 10, 6, 0.55);
    min-width: 180px;
    max-width: 320px;
  }
  #title {
    font-size: 13px;
    font-weight: 600;
    color: #f0d78c;
    margin-bottom: 6px;
    letter-spacing: 0.02em;
    border-bottom: 1px solid rgba(232, 200, 114, 0.35);
    padding-bottom: 4px;
  }
  #meta {
    font-size: 11px;
    color: rgba(232, 200, 114, 0.75);
    margin-bottom: 6px;
  }
  #list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 1px 0;
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: #f5e6b8;
  }
  .cnt {
    flex-shrink: 0;
    color: #c9a227;
    font-variant-numeric: tabular-nums;
  }
  .gem {
    flex-shrink: 0;
    min-width: 16px;
    padding: 0 2px;
    text-align: center;
    border-radius: 3px;
    background: rgba(38, 84, 164, 0.9);
    color: #dbe9ff;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .empty { color: rgba(232, 200, 114, 0.55); font-size: 12px; }
  #sb {
    margin-top: 8px;
    padding-top: 6px;
    border-top: 1px solid rgba(232, 200, 114, 0.25);
  }
  #sb:empty { display: none; }
  .sb-owner {
    font-size: 11px;
    color: rgba(232, 200, 114, 0.8);
    margin: 4px 0 2px;
  }
</style>
</head>"#;

/// 页面脚本第 1 段：变量与转义辅助（`boot` / `TOKEN` 之前）。
const SCRIPT_HEAD: &str = r"(function () {
  var title = document.getElementById('title');
  var meta = document.getElementById('meta');
  var list = document.getElementById('list');
  var sb = document.getElementById('sb');
  var boot = ";

/// 页面脚本第 2 段：`boot` 与 `TOKEN` 之间。
const SCRIPT_BETWEEN_BOOT_TOKEN: &str = ";
  var TOKEN = ";

/// 页面脚本第 3 段：转义与单行渲染（`TOKEN` 之后，备牌区文案之前）。
const SCRIPT_AFTER_TOKEN: &str = r#";
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }
  function cardRow(c) {
    var gem = c.cost == null ? '' : '<span class="gem">' + esc(c.cost) + '</span>';
    return '<div class="row">' + gem + '<span class="name">' + esc(c.name) +
      '</span><span class="cnt">×' + esc(c.remaining) + '</span></div>';
  }
  function renderSb(d) {
    var groups = d && Array.isArray(d.sideboards) ? d.sideboards : [];
    sb.innerHTML = groups.map(function (g) {
      var rows = (Array.isArray(g.cards) ? g.cards : []).map(function (c) {
        return '<div class="row"><span class="name">' + esc(c.name) +
          '</span><span class="cnt">×' + esc(c.count) + '</span></div>';
      }).join('');
      return '<div class="sb-group"><div class="sb-owner">"#;

/// 页面脚本第 4 段：备牌区文案之后、「暂无卡组」文案之前。
const SCRIPT_AFTER_SIDEBOARD_LABEL: &str = r#"' +
        esc(g.owner) + '</div>' + rows + '</div>';
    }).join('');
  }
  function render(d) {
    if (!d || !d.name) {
      title.textContent = "#;

/// 页面脚本第 5 段：「暂无卡组」之后、「剩余 」之前。
const SCRIPT_AFTER_NO_DECK: &str = r#";
      meta.textContent = '';
      list.innerHTML = '<div class="empty">—</div>';
      sb.innerHTML = '';
      return;
    }
    title.textContent = d.name;
    meta.textContent = "#;

/// 页面脚本第 6 段：收尾（2 s 轮询）。
const SCRIPT_TAIL: &str = r#" + (d.totalRemaining || 0);
    var cards = Array.isArray(d.cards) ? d.cards : [];
    list.innerHTML = cards.length
      ? cards.map(cardRow).join('')
      : '<div class="empty">—</div>';
    renderSb(d);
  }
  function refresh() {
    fetch('/deck.json?token=' + encodeURIComponent(TOKEN))
      .then(function (r) { return r.json(); })
      .then(render)
      .catch(function () {});
  }
  render(boot);
  setInterval(refresh, 2000);
})();"#;

/// 语言相关的三条文案（`httpOverlay.ts:194-197`）。
struct DeckHtmlText {
    no_deck: &'static str,
    remaining: &'static str,
    sideboard: &'static str,
    html_lang: &'static str,
}

fn deck_html_text(lang: Lang) -> DeckHtmlText {
    match lang {
        Lang::EnUs => DeckHtmlText {
            no_deck: "No deck",
            remaining: "Remaining ",
            sideboard: "Sideboard · ",
            html_lang: "en",
        },
        Lang::ZhCn => DeckHtmlText {
            no_deck: "暂无卡组",
            remaining: "剩余 ",
            sideboard: "备牌 · ",
            html_lang: "zh-CN",
        },
    }
}

/// JSON 字符串字面量（`JSON.stringify(s)` 的等价）。失败时退回空串字面量。
fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_owned())
}

/// 生成 OBS 浏览器源用的自包含 HTML（`httpOverlay.ts:187 buildDeckHtml`）。
///
/// `token` 内嵌供页面每 2 s 轮询 `/deck.json`。无卡组时渲染空壳。
#[must_use]
pub fn build_deck_html(deck: Option<&OverlayDeckJson>, token: &str, lang: Lang) -> String {
    let empty = OverlayDeckJson::default();
    let deck = deck.unwrap_or(&empty);
    let t = deck_html_text(lang);

    // `JSON.stringify(deck).replace(/</g, '\\u003c')`：内嵌进 <script> 时不能出现 `</`
    let safe_json = serde_json::to_string(deck)
        .unwrap_or_else(|_| "{}".to_owned())
        .replace('<', "\\u003c");

    let rows = if deck.cards.is_empty() {
        r#"<div class="empty">—</div>"#.to_owned()
    } else {
        deck.cards
            .iter()
            .map(|c| {
                let gem = c.cost.map_or_else(String::new, |cost| {
                    format!(r#"<span class="gem">{}</span>"#, escape_html(&cost.to_string()))
                });
                format!(
                    r#"<div class="row">{gem}<span class="name">{}</span><span class="cnt">×{}</span></div>"#,
                    escape_html(&c.name),
                    escape_html(&c.remaining.to_string()),
                )
            })
            .collect::<String>()
    };

    let sb_html = deck
        .sideboards
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|g| {
            let cards = g
                .cards
                .iter()
                .map(|c| {
                    format!(
                        r#"<div class="row"><span class="name">{}</span><span class="cnt">×{}</span></div>"#,
                        escape_html(&c.name),
                        escape_html(&c.count.to_string()),
                    )
                })
                .collect::<String>();
            format!(
                r#"<div class="sb-group"><div class="sb-owner">{}{}</div>{cards}</div>"#,
                t.sideboard,
                escape_html(&g.owner),
            )
        })
        .collect::<String>();

    let title = if deck.name.is_empty() {
        t.no_deck.to_owned()
    } else {
        escape_html(&deck.name)
    };
    let meta = if deck.name.is_empty() {
        String::new()
    } else {
        format!("{}{}", t.remaining, deck.total_remaining)
    };

    let mut out = String::with_capacity(8192);
    out.push_str("<!DOCTYPE html>\n<html lang=\"");
    out.push_str(t.html_lang);
    out.push_str("\">\n");
    out.push_str(HTML_HEAD);
    out.push_str("\n<body>\n<div id=\"wrap\">\n  <div id=\"title\">");
    out.push_str(&title);
    out.push_str("</div>\n  <div id=\"meta\">");
    out.push_str(&meta);
    out.push_str("</div>\n  <div id=\"list\">");
    out.push_str(&rows);
    out.push_str("</div>\n  <div id=\"sb\">");
    out.push_str(&sb_html);
    out.push_str("</div>\n</div>\n<script>\n");
    out.push_str(SCRIPT_HEAD);
    out.push_str(&safe_json);
    out.push_str(SCRIPT_BETWEEN_BOOT_TOKEN);
    out.push_str(&js_string(token));
    out.push_str(SCRIPT_AFTER_TOKEN);
    out.push_str(t.sideboard);
    out.push_str(SCRIPT_AFTER_SIDEBOARD_LABEL);
    out.push_str(&js_string(t.no_deck));
    out.push_str(SCRIPT_AFTER_NO_DECK);
    out.push_str(&js_string(t.remaining));
    out.push_str(SCRIPT_TAIL);
    out.push_str("\n</script>\n</body>\n</html>");
    out
}

/* ═════════════════════════════════ 服务 ═════════════════════════════════ */

/// 覆盖页配置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpOverlayConfig {
    /// 服务开关
    pub enabled: bool,
    /// 监听端口（仅 127.0.0.1）
    pub port: u16,
    /// 页面语言
    pub lang: Lang,
    /// 跨 start/stop 稳定的访问 token（由 [`crate::secrets`] 持久化）
    pub token: String,
}

impl HttpOverlayConfig {
    /// 从 `AppSettings` 取两个 `httpOverlay*` 键 + `lang`，token 由调用方给。
    #[must_use]
    pub fn from_settings(s: &hm_core::types::AppSettings, token: &str) -> Self {
        Self {
            enabled: s.http_overlay_enabled,
            port: http_overlay_listen_port(s.http_overlay_port),
            lang: s.lang,
            token: normalize_or_new_token(Some(token)),
        }
    }
}

/// 广播给 `AppState.hs` 的覆盖页状态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpOverlayStatus {
    /// `hs.httpOverlayReady`
    pub ready: bool,
    /// 上一次启动失败的原因（[`listen_error_vm`]）；启动成功、停机或还没启动过时为 `None`
    pub error: Option<HttpOverlayErrorVM>,
    /// 带 token 的完整地址；未就绪时 `None`。**不进广播**，只给
    /// `get-http-overlay-url` 命令与设置页（后者由渲染层 `shared/settingsMeta.ts:maskedHttpOverlayUrl` 掩码）
    pub url: Option<String>,
    /// `hs.httpOverlayTokenReset`：曾持久化但本机解不开而被重新生成（M-28）
    pub token_reset: bool,
    /// 实际绑定到的端口。配置里写 0 时由内核选一个，这里给出真实值。
    pub bound_port: Option<u16>,
}

/// 路由共享状态。
#[derive(Debug, Clone)]
struct OverlayState {
    token: Arc<std::sync::RwLock<String>>,
    /// 页面语言（IR-D-09）：`Arc<RwLock>` 热更新，同 `token`——切语言不该重启监听，
    /// 见 [`HttpOverlayIntegration::start`] 的「只有 lang 变了」分支。
    lang: Arc<std::sync::RwLock<Lang>>,
    host: Arc<dyn IntegrationHost>,
}

impl OverlayState {
    fn token(&self) -> String {
        // 只有 rotate 会写；毒化时退回空串 → 一切请求 401（fail-close）
        self.token
            .read()
            .map_or_else(|_| String::new(), |t| t.clone())
    }

    fn lang(&self) -> Lang {
        // 毒化时退回默认语言；不影响鉴权，最坏是页面语言不对
        self.lang.read().map_or_else(|_| Lang::default(), |l| *l)
    }

    fn deck(&self) -> Option<OverlayDeckJson> {
        self.host
            .deck_vm()
            .as_ref()
            .map(OverlayDeckJson::from_deck_vm)
    }
}

fn plain(status: StatusCode, body: &'static str) -> Response<Body> {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body,
    )
        .into_response()
}

/// 防 DNS rebinding：Host 必须是本机。放在路由**之前**，不合法连 404 都不给。
async fn host_guard(req: Request<Body>, next: Next) -> Response<Body> {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok());
    if is_allowed_host_header(host) {
        next.run(req).await
    } else {
        plain(StatusCode::FORBIDDEN, "forbidden")
    }
}

/// query `?token=` 或请求头 `x-overlay-token` 与持久化 token 匹配才放行
/// （`httpOverlay.ts:521 isAuthorized`）。
fn authorized(state: &OverlayState, query: Option<&str>, headers: &HeaderMap) -> bool {
    let expected = state.token();
    let from_query = query.and_then(|q| {
        form_urlencoded::parse(q.as_bytes())
            .find(|(k, _)| k == "token")
            .map(|(_, v)| v.into_owned())
    });
    let provided = match from_query {
        Some(v) => v,
        None => headers
            .get("x-overlay-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
    };
    token_matches(&provided, &expected)
}

/// 不缓存 + 不嗅探（两条路由共用）。
fn no_store(content_type: &'static str) -> [(header::HeaderName, &'static str); 3] {
    [
        (header::CONTENT_TYPE, content_type),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ]
}

async fn deck_json_handler(
    State(state): State<OverlayState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response<Body> {
    if !authorized(&state, query.as_deref(), &headers) {
        return plain(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let deck = state.deck().unwrap_or_default();
    let body = serde_json::to_string(&deck).unwrap_or_else(|_| "{}".to_owned());
    // 不设 Access-Control-Allow-Origin：页面与接口同源，无需跨域放行
    (
        StatusCode::OK,
        no_store("application/json; charset=utf-8"),
        body,
    )
        .into_response()
}

async fn deck_html_handler(
    State(state): State<OverlayState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response<Body> {
    if !authorized(&state, query.as_deref(), &headers) {
        return plain(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let deck = state.deck();
    let html = build_deck_html(deck.as_ref(), &state.token(), state.lang());
    (StatusCode::OK, no_store("text/html; charset=utf-8"), html).into_response()
}

async fn not_found() -> Response<Body> {
    plain(StatusCode::NOT_FOUND, "not found")
}

/// 组装路由（含 Host 守卫）。单测直接对它 `oneshot`，不必真的监听端口。
fn build_router(state: OverlayState) -> Router {
    Router::new()
        .route("/deck", get(deck_html_handler))
        .route("/deck/", get(deck_html_handler))
        .route("/deck.json", get(deck_json_handler))
        .fallback(not_found)
        .with_state(state)
        .layer(middleware::from_fn(host_guard))
}

#[derive(Debug)]
struct Running {
    /// 用户**请求**的配置（含可能为 0 的端口）；幂等判断按它比，
    /// 否则「端口 0 → 内核选了 54321」会让每次 sync 都重启服务。
    cfg: HttpOverlayConfig,
    /// 实际绑定到的端口
    bound_port: u16,
    token: Arc<std::sync::RwLock<String>>,
    /// 与 [`OverlayState::lang`] 共享，切语言时原地热更新（IR-D-09）
    lang: Arc<std::sync::RwLock<Lang>>,
    shutdown: watch::Sender<bool>,
    status: watch::Sender<HttpOverlayStatus>,
    task: JoinHandle<()>,
}

/// OBS 浏览器源 HTTP 覆盖页集成
/// （`httpOverlay.ts:HttpOverlayServer` + `mainIntegrations.ts:syncHttpOverlay`）。
#[derive(Debug, Default)]
pub struct HttpOverlayIntegration {
    running: Option<Running>,
    idle: HttpOverlayStatus,
}

impl HttpOverlayIntegration {
    /// 按设置启用 / 停用。
    ///
    /// 监听是**同步**完成的（`TcpListener::bind` 之后才返回），所以 TS 那套
    /// 「listen 异步 + 150 ms 轮询兜底」（`HTTP_OVERLAY_READY_POLL_MS`）在 Rust 侧
    /// 不需要：`start()` 返回时 `status().ready` 已是终值。
    ///
    /// # Errors
    ///
    /// 端口被占用等监听失败返回 [`IntegrationError::HttpOverlayListen`]，同时把错误原文记进 `error`。
    ///
    /// 任意线程都可调用（A2-01）：监听套接字在 [`super::runtime_handle`] 的上下文里注册进
    /// reactor，服务任务投递到同一个运行时——启动第二阶段在事件循环主线程（无 Tokio 上下文）
    /// 上调用也不 panic，且「返回时 `ready` 已是终值」的口径不变。
    pub fn start(
        &mut self,
        cfg: &HttpOverlayConfig,
        host: &Arc<dyn IntegrationHost>,
    ) -> Result<(), IntegrationError> {
        if !cfg.enabled {
            self.stop();
            return Ok(());
        }
        if let Some(r) = self.running.as_mut() {
            if !r.task.is_finished() {
                if &r.cfg == cfg {
                    return Ok(());
                }
                // IR-D-09：只有 lang 变了——原地热更新共享状态，不重启监听。旧实现拿整个
                // cfg 比较，切语言也走「stop() 再在同一端口上重新 bind()」，而 stop() 只发
                // 关闭信号、不等旧的 serve 任务真正退出释放端口，紧跟着的 bind() 会跟旧监听
                // 抢同一个端口（Windows 不设 SO_REUSEADDR，Linux 上旧监听存活时同样 EADDRINUSE）。
                //
                // 端口「没变」有两种：请求值与上次相同；或上次请求 0（内核选端口）、这次请求的
                // 正是已绑定的那个（设置页把界面显示的实际端口填回去）。后者监听就在那个端口上，
                // 重启只会跟自己抢端口；原地接受并把请求值记成新的，下次走上面的幂等快路径。
                let same_port = r.cfg.port == cfg.port || cfg.port == r.bound_port;
                let same_endpoint =
                    r.cfg.enabled == cfg.enabled && same_port && r.cfg.token == cfg.token;
                if same_endpoint {
                    if let Ok(mut slot) = r.lang.write() {
                        *slot = cfg.lang;
                    }
                    r.cfg.lang = cfg.lang;
                    r.cfg.port = cfg.port;
                    return Ok(());
                }
            }
        }
        // IR-D-11：提示位取「当前」状态（在跑时在运行实例的 status 里，`idle` 那份已被清成默认）
        let token_reset = self.status().token_reset;
        self.stop();

        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, cfg.port));
        let listener = match std::net::TcpListener::bind(addr) {
            Ok(l) => l,
            Err(source) => return self.listen_failed(cfg.port, token_reset, source),
        };
        if let Err(source) = listener.set_nonblocking(true) {
            return self.listen_failed(cfg.port, token_reset, source);
        }
        // 配置里写 0 时由内核选端口；URL 必须给真实值，否则 OBS 浏览器源填的地址是错的
        let bound_port = listener.local_addr().map_or(cfg.port, |a| a.port());
        // `from_std` 要把套接字注册进当前上下文的 reactor：显式进入服务任务所在的运行时，
        // 调用线程没有 Tokio 上下文（事件循环主线程）也照样成立
        let rt = super::runtime_handle();
        let registered = {
            let _enter = rt.enter();
            TcpListener::from_std(listener)
        };
        let listener = match registered {
            Ok(l) => l,
            Err(source) => return self.listen_failed(cfg.port, token_reset, source),
        };

        let token = Arc::new(std::sync::RwLock::new(cfg.token.clone()));
        let lang = Arc::new(std::sync::RwLock::new(cfg.lang));
        let state = OverlayState {
            token: Arc::clone(&token),
            lang: Arc::clone(&lang),
            host: Arc::clone(host),
        };
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (status_tx, _status_rx) = watch::channel(HttpOverlayStatus {
            ready: true,
            error: None,
            url: Some(deck_url(bound_port, &cfg.token)),
            token_reset,
            bound_port: Some(bound_port),
        });
        // token 轮换 / 重生成提示随 `send_modify` 变化，转进帧（C1-01）
        super::spawn_status_forwarder(status_tx.subscribe(), host);
        let task = rt.spawn(serve(listener, build_router(state), shutdown_rx));
        self.idle = HttpOverlayStatus::default();
        self.running = Some(Running {
            cfg: cfg.clone(),
            bound_port,
            token,
            lang,
            shutdown: shutdown_tx,
            status: status_tx,
            task,
        });
        Ok(())
    }

    /// 绑定 / 注册监听失败：分类后的原因记进 `idle`（状态页据此显示「启动失败：原因」，与「启动中」区分），
    /// 「旧地址已失效」提示位照旧保留。
    fn listen_failed(
        &mut self,
        port: u16,
        token_reset: bool,
        source: std::io::Error,
    ) -> Result<(), IntegrationError> {
        let error = listen_error_vm(port, &source);
        let err = IntegrationError::HttpOverlayListen { port, source };
        tracing::warn!(error = %err, "HTTP 覆盖页监听失败");
        self.idle = HttpOverlayStatus {
            error: Some(error),
            token_reset,
            ..HttpOverlayStatus::default()
        };
        Err(err)
    }

    /// 停机（关监听、停止接受新连接）。「旧地址已失效」提示位跨停机保留（IR-D-11）。
    pub fn stop(&mut self) {
        // 在跑时提示位在运行实例的 status 里（`start` 成功后 `idle` 被清成默认）
        let token_reset = self.status().token_reset;
        if let Some(r) = self.running.take() {
            let _ = r.shutdown.send(true);
        }
        self.idle = HttpOverlayStatus {
            token_reset,
            ..HttpOverlayStatus::default()
        };
    }

    /// 轮换 token：旧地址立即失效，新地址可用（`httpOverlay.ts:421 rotateToken`）。
    ///
    /// 返回新 token（调用方负责落盘，见 [`crate::secrets`]）。
    ///
    /// # Errors
    ///
    /// 未启动时返回 [`IntegrationError::NotStarted`]。
    pub fn rotate_token(&mut self, next: Option<&str>) -> Result<String, IntegrationError> {
        let Some(r) = self.running.as_mut() else {
            return Err(IntegrationError::NotStarted);
        };
        let token = normalize_or_new_token(next);
        match r.token.write() {
            Ok(mut slot) => slot.clone_from(&token),
            Err(e) => {
                return Err(IntegrationError::Secret {
                    op: "rotate",
                    detail: e.to_string(),
                })
            }
        }
        r.cfg.token.clone_from(&token);
        let url = deck_url(r.bound_port, &token);
        r.status.send_modify(|s| s.url = Some(url));
        Ok(token)
    }

    /// 标记「曾持久化的 token 在本机解不开、已重新生成」（M-28）。
    pub fn set_token_reset(&mut self, reset: bool) {
        self.idle.token_reset = reset;
        if let Some(r) = self.running.as_ref() {
            r.status.send_modify(|s| s.token_reset = reset);
        }
    }

    /// 当前状态。
    #[must_use]
    pub fn status(&self) -> HttpOverlayStatus {
        self.running
            .as_ref()
            .map_or_else(|| self.idle.clone(), |r| r.status.borrow().clone())
    }
}

/// `http://127.0.0.1:<port>/deck?token=<token>`（`httpOverlay.ts:477`）。
#[must_use]
pub fn deck_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/deck?token={token}")
}

/// Windows 的 WSAEADDRINUSE。
const WSAEADDRINUSE: i32 = 10048;

/// 监听失败 → `hs.httpOverlayError`：端口被占单列（带端口），其余归 `other`；两种都带系统原文。
fn listen_error_vm(port: u16, source: &std::io::Error) -> HttpOverlayErrorVM {
    let in_use = source.kind() == std::io::ErrorKind::AddrInUse
        || source.raw_os_error() == Some(WSAEADDRINUSE);
    HttpOverlayErrorVM {
        kind: if in_use {
            HttpOverlayErrorKind::PortInUse
        } else {
            HttpOverlayErrorKind::Other
        },
        port: in_use.then_some(port),
        detail: source.to_string(),
    }
}

/// accept 失败后等多久再接：对端在握手途中断开这类连接级错误只影响那一条，立即重试（`None`）并把连败次数清零；
/// 其他错误（句柄耗尽等）多半会持续，立即重试就是空转，按连败次数从 [`ACCEPT_BACKOFF_MIN_MS`] 起翻倍退避到
/// [`ACCEPT_BACKOFF_MAX_MS`]。`failures` 是此前的连败次数（接成功过就清零）。
fn accept_backoff(kind: std::io::ErrorKind, failures: &mut u32) -> Option<Duration> {
    use std::io::ErrorKind;
    if matches!(
        kind,
        ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::ConnectionRefused
    ) {
        *failures = 0;
        return None;
    }
    *failures = failures.saturating_add(1);
    Some(Duration::from_millis(hm_data::backoff::doubling_ms(
        ACCEPT_BACKOFF_MIN_MS,
        *failures,
        ACCEPT_BACKOFF_MAX_MS,
    )))
}

/// 这一次 accept 失败要不要落日志（[`AcceptErrorLog::note_error`]）。
#[derive(Debug, PartialEq, Eq)]
enum AcceptLog {
    /// 本轮连续失败的第一条：照原样记。
    First,
    /// 距上次落日志满一个窗口：记一条摘要，带本轮累计次数与上次落日志以来的次数（含这一次）。
    Summary { total: u64, since_last: u64 },
    /// 窗口内：不记。
    Quiet,
}

/// accept 连续失败的日志节流（APP-9）：持续出错（句柄耗尽等）时退避循环每秒失败一次，逐条记会刷屏。
/// 首条照记，之后每 [`ACCEPT_ERROR_LOG_WINDOW`] 最多一条摘要；接成功一次后从头算。
#[derive(Debug, Default)]
struct AcceptErrorLog {
    /// 本轮最近一次落日志的时刻；`None` = 本轮还没失败过。
    last_logged: Option<Instant>,
    total: u64,
    /// 上次落日志之后被压下的次数。
    suppressed: u64,
}

impl AcceptErrorLog {
    fn note_error(&mut self, now: Instant) -> AcceptLog {
        self.total += 1;
        match self.last_logged {
            Some(at) if now.saturating_duration_since(at) < ACCEPT_ERROR_LOG_WINDOW => {
                self.suppressed += 1;
                AcceptLog::Quiet
            }
            Some(_) => {
                let since_last = self.suppressed + 1;
                self.suppressed = 0;
                self.last_logged = Some(now);
                AcceptLog::Summary {
                    total: self.total,
                    since_last,
                }
            }
            None => {
                self.last_logged = Some(now);
                AcceptLog::First
            }
        }
    }

    /// 接成功：清零。本轮有被压下没记的失败时返回本轮累计次数，供记一条恢复日志。
    fn note_ok(&mut self) -> Option<u64> {
        let unlogged = (self.suppressed > 0).then_some(self.total);
        *self = Self::default();
        unlogged
    }
}

/// 接受循环：每连接一条 hyper HTTP/1 连接，带头部读取超时与并发上限。
async fn serve(listener: TcpListener, router: Router, mut shutdown: watch::Receiver<bool>) {
    let limit = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut accept_failures = 0;
    let mut errors = AcceptErrorLog::default();
    loop {
        let accepted = tokio::select! {
            r = listener.accept() => r,
            _ = shutdown.changed() => return,
        };
        let (stream, _peer) = match accepted {
            Ok(v) => {
                accept_failures = 0;
                if let Some(total) = errors.note_ok() {
                    tracing::info!(total, "HTTP 覆盖页 accept 恢复");
                }
                v
            }
            Err(e) => {
                match errors.note_error(Instant::now()) {
                    AcceptLog::First => tracing::warn!(error = %e, "HTTP 覆盖页 accept 失败"),
                    AcceptLog::Summary { total, since_last } => tracing::warn!(
                        error = %e,
                        total,
                        since_last,
                        "HTTP 覆盖页 accept 持续失败（摘要）"
                    ),
                    AcceptLog::Quiet => {}
                }
                if let Some(wait) = accept_backoff(e.kind(), &mut accept_failures) {
                    tokio::select! {
                        () = tokio::time::sleep(wait) => {}
                        _ = shutdown.changed() => return,
                    }
                }
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
            // 超出 maxConnections：直接丢弃连接（Node 的 maxConnections 同样是拒绝）
            drop(stream);
            continue;
        };
        let router = router.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let svc = hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                router.clone().oneshot(req.map(Body::new))
            });
            let mut builder = hyper::server::conn::http1::Builder::new();
            builder.timer(hyper_util::rt::TokioTimer::new());
            builder.header_read_timeout(HEADER_READ_TIMEOUT);
            let conn = builder.serve_connection(hyper_util::rt::TokioIo::new(stream), svc);
            if let Err(e) = tokio::time::timeout(CONNECTION_TIMEOUT, conn).await {
                tracing::debug!(error = %e, "HTTP 覆盖页连接超时关闭");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use hm_core::types::{HttpOverlayErrorKind, HttpOverlayErrorVM, Lang};
    use tower::ServiceExt as _;

    use super::super::{test_host::StubHost, IntegrationError, IntegrationHost};
    use super::{
        accept_backoff, build_deck_html, build_router, deck_url, escape_html,
        http_overlay_listen_port, http_overlay_url_if_ready, is_allowed_host_header,
        listen_error_vm, token_matches, AcceptErrorLog, AcceptLog, HttpOverlayConfig,
        HttpOverlayIntegration, HttpOverlayStatus, Ipv4Addr, OverlayDeckCardJson, OverlayDeckJson,
        OverlaySideboardCardJson, OverlaySideboardJson, OverlayState, DEFAULT_HTTP_OVERLAY_PORT,
        HTTP_OVERLAY_READY_POLL_MS,
    };
    use crate::secrets::{new_token, normalize_or_new_token};
    use hm_domain::text::{http_overlay_token_needs_persist, token_is_well_formed};

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn state(has_deck: bool) -> OverlayState {
        let host: Arc<dyn IntegrationHost> = if has_deck {
            Arc::new(StubHost::with_deck())
        } else {
            Arc::new(StubHost::default())
        };
        OverlayState {
            token: Arc::new(std::sync::RwLock::new(TOKEN.to_owned())),
            lang: Arc::new(std::sync::RwLock::new(Lang::ZhCn)),
            host,
        }
    }

    async fn call(
        uri: &str,
        host_header: &str,
        token_header: Option<&str>,
    ) -> (StatusCode, String) {
        let mut req = Request::builder().uri(uri).header("host", host_header);
        if let Some(t) = token_header {
            req = req.header("x-overlay-token", t);
        }
        let res = build_router(state(true))
            .oneshot(req.body(Body::empty()).expect("构造请求"))
            .await
            .expect("路由不会出错");
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("读取响应体");
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// `httpOverlay.test.ts:118` —— `/deck.json` 带 token 可读，含费用与备牌区。
    #[tokio::test]
    async fn deck_json_route() {
        let (status, body) =
            call(&format!("/deck.json?token={TOKEN}"), "127.0.0.1:9666", None).await;
        assert_eq!(status, StatusCode::OK);
        let data: OverlayDeckJson = serde_json::from_str(&body).expect("JSON");
        assert_eq!(data.name, "测试卡组");
        assert_eq!(data.total_remaining, 28);
        assert_eq!(data.cards.len(), 2);
        assert_eq!(data.cards[0].name, "火球术");
        assert_eq!(data.cards[0].remaining, 2);
        assert_eq!(data.cards[0].cost, Some(4));
        let sb = data.sideboards.expect("备牌区");
        assert_eq!(sb.len(), 1);
        assert_eq!(sb[0].owner, "乐队经理精英牛头人酋长");
        assert_eq!(
            sb[0].cards[0],
            OverlaySideboardCardJson {
                name: "乐队成员甲".to_owned(),
                count: 1,
            }
        );
    }

    /// SEC-3：accept 的连接级错误立即重试；其他错误（句柄耗尽等）从 100 ms 翻倍退避到 1 s，接成功一次后从头算。
    #[test]
    fn accept_errors_back_off_unless_connection_level() {
        use std::io::ErrorKind;
        use std::time::Duration;
        for kind in [
            ErrorKind::ConnectionAborted,
            ErrorKind::ConnectionReset,
            ErrorKind::ConnectionRefused,
        ] {
            let mut failures = 0;
            assert_eq!(accept_backoff(kind, &mut failures), None, "{kind:?}");
            let mut failures = 5;
            assert_eq!(accept_backoff(kind, &mut failures), None, "{kind:?}");
            assert_eq!(failures, 0, "连接级错误把连败次数清零：{kind:?}");
        }
        for kind in [
            ErrorKind::Other,
            ErrorKind::OutOfMemory,
            ErrorKind::PermissionDenied,
        ] {
            let mut failures = 0;
            let waits: Vec<_> = (0..6)
                .map(|_| accept_backoff(kind, &mut failures))
                .collect();
            let want = [100, 200, 400, 800, 1000, 1000].map(|ms| Some(Duration::from_millis(ms)));
            assert_eq!(waits, want, "{kind:?}");
        }
    }

    /// 收拢到 `hm_data::backoff` 之前按「上一次等待」翻倍的写法（照原样抄在这里）与按连败次数算的结果逐步一致：
    /// 一串夹着连接级错误与接成功的 accept 结果，两边每一步给出的等待都相同。
    #[test]
    fn accept_backoff_agrees_with_the_former_formula() {
        use std::io::ErrorKind::{
            self, ConnectionAborted, ConnectionReset, Other, OutOfMemory, PermissionDenied,
        };
        use std::time::Duration;
        let former = |kind: ErrorKind, previous: Option<Duration>| {
            if matches!(
                kind,
                ConnectionAborted | ConnectionReset | ErrorKind::ConnectionRefused
            ) {
                return None;
            }
            Some(previous.map_or(Duration::from_millis(100), |d| {
                d.saturating_mul(2).min(Duration::from_secs(1))
            }))
        };
        // `None` 是接成功一次
        let mut steps = vec![Some(Other); 8];
        steps.push(Some(ConnectionReset));
        steps.extend([Some(Other); 3]);
        steps.push(None);
        steps.extend([Some(OutOfMemory); 2]);
        steps.push(Some(ConnectionAborted));
        steps.push(None);
        steps.extend([Some(PermissionDenied); 7]);
        let (mut previous, mut failures) = (None, 0);
        for (i, step) in steps.into_iter().enumerate() {
            match step {
                None => (previous, failures) = (None, 0),
                Some(kind) => {
                    previous = former(kind, previous);
                    assert_eq!(
                        accept_backoff(kind, &mut failures),
                        previous,
                        "第 {i} 步 {kind:?}"
                    );
                }
            }
        }
    }

    /// APP-9：accept 持续失败时首条照记，之后满 60 s 才记一条摘要（带本轮累计与窗口内次数），窗口内不记。
    #[test]
    fn accept_error_log_is_throttled_per_window() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let at = |secs: u64| t0 + Duration::from_secs(secs);
        let mut log = AcceptErrorLog::default();
        assert_eq!(log.note_error(at(0)), AcceptLog::First);
        for s in 1..60 {
            assert_eq!(log.note_error(at(s)), AcceptLog::Quiet, "第 {s} 秒");
        }
        assert_eq!(
            log.note_error(at(60)),
            AcceptLog::Summary {
                total: 61,
                since_last: 60
            }
        );
        assert_eq!(log.note_error(at(61)), AcceptLog::Quiet);
        assert_eq!(log.note_error(at(119)), AcceptLog::Quiet);
        assert_eq!(
            log.note_error(at(120)),
            AcceptLog::Summary {
                total: 64,
                since_last: 3
            }
        );
    }

    /// APP-9：接成功一次后节流从头算——下一次失败又是首条；有被压下的失败时返回本轮累计次数供记恢复日志。
    #[test]
    fn accept_error_log_resets_after_success() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut log = AcceptErrorLog::default();
        assert_eq!(log.note_ok(), None, "没失败过");
        assert_eq!(log.note_error(t0), AcceptLog::First);
        assert_eq!(log.note_ok(), None, "唯一的失败已记过");
        assert_eq!(log.note_error(t0), AcceptLog::First, "成功后重新计");
        assert_eq!(
            log.note_error(t0 + Duration::from_secs(1)),
            AcceptLog::Quiet
        );
        assert_eq!(log.note_ok(), Some(2), "有压下的失败");
        assert_eq!(
            log.note_error(t0 + Duration::from_secs(2)),
            AcceptLog::First,
            "窗口没满，但成功过就重新计"
        );
    }

    /// 同一条路由也接受 `x-overlay-token` 请求头。
    #[tokio::test]
    async fn token_via_header() {
        let (status, _) = call("/deck.json", "127.0.0.1:9666", Some(TOKEN)).await;
        assert_eq!(status, StatusCode::OK);
    }

    /// `httpOverlay.test.ts:170` —— `/deck` 返回自包含 HTML。
    #[tokio::test]
    async fn deck_html_route() {
        let (status, html) = call(&format!("/deck?token={TOKEN}"), "localhost:9666", None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(html.contains("火球术"));
        assert!(html.contains("deck.json"));
        assert!(html.contains("transparent"));
        // 费用宝石与卡名相邻
        assert!(html.contains(r#"<span class="gem">4</span><span class="name">火球术</span>"#));
        assert!(html.contains(r#"<span class="gem">1</span><span class="name">冰枪术</span>"#));
        // 备牌区分组
        assert!(html.contains("备牌 · 乐队经理精英牛头人酋长"));
        assert!(html.contains("乐队成员甲"));
        assert!(html.contains("乐队成员乙"));
        // token 内嵌供页面轮询
        assert!(html.contains(TOKEN));
        // `/deck/` 同样可用
        let (status, _) = call(&format!("/deck/?token={TOKEN}"), "127.0.0.1", None).await;
        assert_eq!(status, StatusCode::OK);
    }

    /// `httpOverlay.test.ts:302` —— 无 token / 错 token → 401；伪造 Host → 403。
    #[tokio::test]
    async fn auth_and_host_guards() {
        let (status, body) = call("/deck.json", "127.0.0.1:9666", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, "unauthorized");

        let (status, _) = call("/deck.json?token=deadbeef", "127.0.0.1:9666", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _) = call("/deck", "127.0.0.1:9666", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Host 校验在路由之前：伪造 Host 连带 token 也只给 403
        let (status, body) = call(&format!("/deck.json?token={TOKEN}"), "evil.example", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body, "forbidden");

        // 未知路径 404（Host 合法时）
        let (status, body) = call("/nope", "127.0.0.1:9666", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body, "not found");

        // 未知路径 + 伪造 Host → 仍是 403（守卫在路由之前）
        let (status, _) = call("/nope", "evil.example", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    /// 两条路由的响应头：不缓存 + 不嗅探 + 不开 CORS。
    #[tokio::test]
    async fn response_headers() {
        let res = build_router(state(true))
            .oneshot(
                Request::builder()
                    .uri(format!("/deck.json?token={TOKEN}"))
                    .header("host", "127.0.0.1:9666")
                    .body(Body::empty())
                    .expect("构造请求"),
            )
            .await
            .expect("路由");
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("application/json; charset=utf-8")
        );
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            res.headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert!(res.headers().get("access-control-allow-origin").is_none());
    }

    /// 无卡组时下发空壳而不是 500。
    #[tokio::test]
    async fn empty_deck_is_served() {
        let res = build_router(state(false))
            .oneshot(
                Request::builder()
                    .uri(format!("/deck.json?token={TOKEN}"))
                    .header("host", "127.0.0.1")
                    .body(Body::empty())
                    .expect("构造请求"),
            )
            .await
            .expect("路由");
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("体");
        let data: OverlayDeckJson = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(data, OverlayDeckJson::default());
    }

    /// token 比较必须是「先哈希再常量时间比」：长度不同也不能短路。
    #[test]
    fn token_comparison_is_constant_time() {
        assert!(token_matches(TOKEN, TOKEN));
        assert!(!token_matches("", TOKEN));
        assert!(!token_matches(TOKEN, ""));
        assert!(!token_matches("short", TOKEN));
        assert!(!token_matches(&"f".repeat(64), TOKEN));
        // 只差一位
        let mut near = TOKEN.to_owned();
        near.replace_range(31..32, "e");
        assert!(!token_matches(&near, TOKEN));
        // 大小写敏感（存的是小写形态）
        assert!(!token_matches(&TOKEN.to_uppercase(), TOKEN));
    }

    #[test]
    fn token_shape_and_generation() {
        assert!(token_is_well_formed(TOKEN));
        assert!(!token_is_well_formed("abc"));
        assert!(!token_is_well_formed(&"g".repeat(32)));
        assert_eq!(normalize_or_new_token(Some(TOKEN)), TOKEN);
        // 大写合法形状转小写沿用
        assert_eq!(normalize_or_new_token(Some(&TOKEN.to_uppercase())), TOKEN);
        // 非法形状重新生成
        let fresh = normalize_or_new_token(Some("nope"));
        assert!(token_is_well_formed(&fresh));
        assert_ne!(new_token(), new_token(), "两次随机不应相同");
    }

    /// `httpOverlay.test.ts:329` —— 仅本机 Host。
    #[test]
    fn host_header_whitelist() {
        assert!(is_allowed_host_header(Some("127.0.0.1:9666")));
        assert!(is_allowed_host_header(Some("127.0.0.1")));
        assert!(is_allowed_host_header(Some("localhost:9666")));
        assert!(is_allowed_host_header(Some("LOCALHOST")));
        assert!(is_allowed_host_header(Some("[::1]:9666")));
        assert!(is_allowed_host_header(Some("[::1]")));
        assert!(!is_allowed_host_header(Some("evil.example")));
        assert!(!is_allowed_host_header(Some("192.168.1.4:9666")));
        assert!(!is_allowed_host_header(None));
        assert!(!is_allowed_host_header(Some("")));
        // 127.0.0.1.evil.example 这种后缀伪装不能过
        assert!(!is_allowed_host_header(Some("127.0.0.1.evil.example")));
    }

    /// `httpOverlay.test.ts:340` —— 端口非法与越界回退 9666。
    #[test]
    fn listen_port_fallback() {
        assert_eq!(http_overlay_listen_port(8080), 8080);
        assert_eq!(http_overlay_listen_port(9666), 9666);
        assert_eq!(http_overlay_listen_port(0), DEFAULT_HTTP_OVERLAY_PORT);
        assert_eq!(http_overlay_listen_port(70_000), DEFAULT_HTTP_OVERLAY_PORT);
        assert_eq!(http_overlay_listen_port(-1), DEFAULT_HTTP_OVERLAY_PORT);
        assert_eq!(http_overlay_listen_port(1), 1);
        assert_eq!(http_overlay_listen_port(65_535), 65_535);
    }

    /// `httpOverlay.test.ts:349-384` —— 落盘 / 就绪 / URL 下发口径。
    #[test]
    fn readiness_predicates() {
        assert!(!http_overlay_token_needs_persist(false, "a", "b"));
        assert!(!http_overlay_token_needs_persist(true, "same", "same"));
        assert!(http_overlay_token_needs_persist(true, "", "new"));
        assert!(http_overlay_token_needs_persist(true, "old", "new"));

        assert_eq!(
            http_overlay_url_if_ready(false, false, Some("http://127.0.0.1:9666")),
            None
        );
        assert_eq!(
            http_overlay_url_if_ready(true, true, Some("http://127.0.0.1:9666")),
            None
        );
        assert_eq!(http_overlay_url_if_ready(true, false, None), None);
        assert_eq!(
            http_overlay_url_if_ready(true, false, Some("http://127.0.0.1:9666")).as_deref(),
            Some("http://127.0.0.1:9666")
        );

        assert_eq!(HTTP_OVERLAY_READY_POLL_MS, 150);
    }

    /// `httpOverlay.test.ts:229` —— 旧形态数据（无 cost / 无 sideboards）兼容渲染。
    #[test]
    fn legacy_shape_renders() {
        let deck = OverlayDeckJson {
            name: "旧卡组".to_owned(),
            total_remaining: 1,
            cards: vec![OverlayDeckCardJson {
                name: "某张牌".to_owned(),
                remaining: 1,
                cost: None,
            }],
            sideboards: None,
        };
        let html = build_deck_html(Some(&deck), TOKEN, Lang::ZhCn);
        assert!(html.contains(r#"<div class="row"><span class="name">某张牌</span>"#));
        assert!(html.contains(r#"<div id="sb"></div>"#));
    }

    /// `httpOverlay.test.ts:240` —— 卡名 / 备牌名转义。
    #[test]
    fn html_escaping() {
        assert_eq!(
            escape_html(r#"<img src=x onerror="a">&'"#),
            "&lt;img src=x onerror=&quot;a&quot;&gt;&amp;&#39;"
        );
        let deck = OverlayDeckJson {
            name: "<b>组</b>".to_owned(),
            total_remaining: 1,
            cards: vec![OverlayDeckCardJson {
                name: "<img src=x>".to_owned(),
                remaining: 1,
                cost: Some(0),
            }],
            sideboards: Some(vec![OverlaySideboardJson {
                owner: "<script>".to_owned(),
                cards: vec![OverlaySideboardCardJson {
                    name: "<b>粗</b>".to_owned(),
                    count: 1,
                }],
            }]),
        };
        let evil = build_deck_html(Some(&deck), TOKEN, Lang::ZhCn);
        assert!(!evil.contains("<img src=x"), "卡名必须转义");
        assert!(evil.contains("&lt;img src=x&gt;"));
        assert!(evil.contains("备牌 · &lt;script&gt;"));
        assert!(!evil.contains("<b>粗</b>"), "备牌卡名必须转义");
        assert!(evil.contains("&lt;b&gt;粗&lt;/b&gt;"));
        // 内嵌 JSON 里的 `<` 也要变成 <，免得 `</script>` 提前闭合
        assert!(!evil.contains("var boot = {\"name\":\"<"));
        assert!(evil.contains("\\u003c"));
    }

    /// `httpOverlay.test.ts:258` —— CSP meta。
    #[test]
    fn csp_meta() {
        let html = build_deck_html(None, TOKEN, Lang::ZhCn);
        assert!(html.contains(r#"<meta http-equiv="Content-Security-Policy""#));
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("script-src 'unsafe-inline'"));
        assert!(html.contains("style-src 'unsafe-inline'"));
        assert!(html.contains("connect-src 'self'"));
        assert!(html.contains("base-uri 'none'"));
        assert!(html.contains("form-action 'none'"));
        assert!(!html.contains("img-src http"));
        // 空卡组渲染占位
        assert!(html.contains("暂无卡组"));
        assert!(html.contains(r#"<div class="empty">—</div>"#));
    }

    /// 英文档文案。
    #[test]
    fn english_locale() {
        let deck = OverlayDeckJson {
            name: "My Deck".to_owned(),
            total_remaining: 30,
            cards: vec![],
            sideboards: None,
        };
        let html = build_deck_html(Some(&deck), TOKEN, Lang::EnUs);
        assert!(html.contains(r#"<html lang="en">"#));
        assert!(html.contains("Remaining 30"));
        assert!(html.contains("Sideboard · "));
        assert!(html.contains("\"No deck\""));
    }

    /// 端到端：真起一个监听（端口 0 由内核选），用裸 TCP 发一条 HTTP/1.1 请求。
    ///
    /// `oneshot` 只验路由；这条验的是 hyper 接线本身（accept 循环、header 超时构建器、
    /// `Incoming` → `axum::body::Body` 的转换），以及 `status()` 报的是**真实**端口。
    #[tokio::test]
    async fn end_to_end_over_real_socket() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let mut svc = HttpOverlayIntegration::default();
        let cfg = HttpOverlayConfig {
            enabled: true,
            port: 0, // 让内核选，避免与并行跑的其它测试抢 9666
            lang: Lang::ZhCn,
            token: TOKEN.to_owned(),
        };
        svc.start(&cfg, &host).expect("监听");
        let st = svc.status();
        assert!(st.ready && st.error.is_none());
        let port = st.bound_port.expect("真实端口");
        assert_ne!(port, 0);
        assert_eq!(st.url.as_deref(), Some(deck_url(port, TOKEN).as_str()));

        let get = |path: String, host_hdr: &'static str| async move {
            let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .expect("连接");
            let req =
                format!("GET {path} HTTP/1.1\r\nHost: {host_hdr}\r\nConnection: close\r\n\r\n");
            sock.write_all(req.as_bytes()).await.expect("发请求");
            let mut buf = Vec::new();
            sock.read_to_end(&mut buf).await.expect("读响应");
            String::from_utf8_lossy(&buf).into_owned()
        };

        let ok = get(format!("/deck.json?token={TOKEN}"), "127.0.0.1").await;
        assert!(ok.starts_with("HTTP/1.1 200 OK"), "实际：{ok}");
        assert!(ok.contains("测试卡组"));
        assert!(ok.contains("no-store"));

        let unauthorized = get("/deck.json".to_owned(), "127.0.0.1").await;
        assert!(unauthorized.starts_with("HTTP/1.1 401"));

        let forbidden = get(format!("/deck?token={TOKEN}"), "evil.example").await;
        assert!(forbidden.starts_with("HTTP/1.1 403"));

        // 轮换后旧 token 立即失效、新 token 可用（`httpOverlay.test.ts:213`）
        let next = svc.rotate_token(None).expect("轮换");
        assert_ne!(next, TOKEN);
        let stale = get(format!("/deck.json?token={TOKEN}"), "127.0.0.1").await;
        assert!(stale.starts_with("HTTP/1.1 401"), "旧地址必须立刻失效");
        let fresh = get(format!("/deck.json?token={next}"), "127.0.0.1").await;
        assert!(fresh.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(
            svc.status().url.as_deref(),
            Some(deck_url(port, &next).as_str())
        );

        svc.stop();
        assert_eq!(svc.status(), HttpOverlayStatus::default());
    }

    /// 关掉开关 → 不监听；端口被占用 → `error` 记下错误原文且报错；腾出端口重启后错误清掉。
    #[tokio::test]
    async fn disabled_and_port_conflict() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut svc = HttpOverlayIntegration::default();
        svc.start(
            &HttpOverlayConfig {
                enabled: false,
                port: 0,
                lang: Lang::ZhCn,
                token: TOKEN.to_owned(),
            },
            &host,
        )
        .expect("关掉开关不算错");
        assert_eq!(svc.status(), HttpOverlayStatus::default());
        assert!(matches!(
            svc.rotate_token(None),
            Err(IntegrationError::NotStarted)
        ));

        // 先占住一个端口，再让集成去抢同一个
        let squatter = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("占位");
        let busy = squatter.local_addr().expect("端口").port();
        let cfg = HttpOverlayConfig {
            enabled: true,
            port: busy,
            lang: Lang::ZhCn,
            token: TOKEN.to_owned(),
        };
        let err = svc.start(&cfg, &host).expect_err("端口被占用");
        assert!(matches!(
            err,
            IntegrationError::HttpOverlayListen { port, .. } if port == busy
        ));
        let st = svc.status();
        assert!(!st.ready && st.url.is_none());
        let IntegrationError::HttpOverlayListen { source, .. } = &err else {
            unreachable!()
        };
        assert_eq!(
            st.error,
            Some(HttpOverlayErrorVM {
                kind: HttpOverlayErrorKind::PortInUse,
                port: Some(busy),
                detail: source.to_string(),
            }),
            "端口被占单列、带端口与系统原文"
        );

        // 端口腾出来后重启成功：错误清掉；停机后也不留错误（与「启动失败」区分）
        drop(squatter);
        svc.start(&cfg, &host).expect("端口已腾出");
        let st = svc.status();
        assert!(st.ready && st.error.is_none());
        svc.stop();
        assert_eq!(svc.status().error, None);
    }

    /// 监听失败分类：`AddrInUse` 与 Windows 原始码 10048 都算端口被占（带端口）；其余归 `other`、不带端口；
    /// 两种都带系统原文。
    #[test]
    fn listen_errors_split_port_in_use_from_other() {
        use std::io::{Error, ErrorKind};
        let by_kind = listen_error_vm(9666, &Error::new(ErrorKind::AddrInUse, "in use"));
        assert_eq!(
            by_kind,
            HttpOverlayErrorVM {
                kind: HttpOverlayErrorKind::PortInUse,
                port: Some(9666),
                detail: "in use".to_owned(),
            }
        );
        let raw = listen_error_vm(9666, &Error::from_raw_os_error(10048));
        assert_eq!(
            (raw.kind, raw.port),
            (HttpOverlayErrorKind::PortInUse, Some(9666))
        );
        let denied = listen_error_vm(80, &Error::new(ErrorKind::PermissionDenied, "denied"));
        assert_eq!(
            denied,
            HttpOverlayErrorVM {
                kind: HttpOverlayErrorKind::Other,
                port: None,
                detail: "denied".to_owned(),
            }
        );
    }

    /// 同一份配置重复 `start` 不重启服务（TS `configure` 的 `changed` 判断）。
    #[tokio::test]
    async fn start_is_idempotent() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut svc = HttpOverlayIntegration::default();
        let cfg = HttpOverlayConfig {
            enabled: true,
            port: 0,
            lang: Lang::ZhCn,
            token: TOKEN.to_owned(),
        };
        svc.start(&cfg, &host).expect("第一次");
        let first = svc.status().bound_port.expect("端口");
        svc.start(&cfg, &host).expect("第二次");
        assert_eq!(
            svc.status().bound_port,
            Some(first),
            "配置没变不该重新绑定端口"
        );
        svc.stop();
    }

    /// IR-D-09：切语言不该重启监听。旧实现里 `start()` 拿新旧 `cfg` 整体比较，`lang` 参与
    /// 比较，改了语言就走「先 `stop()` 再在同一个端口上重新 `bind()`」的分支；`stop()`
    /// 只发关闭信号、不等旧的 `serve` 任务真正退出并释放监听套接字。本测试是单线程
    /// `current_thread` 运行时且循环体里没有任何 `.await`：旧的 `serve` 任务永远得不到
    /// 一次调度机会去让出端口，紧跟着的 `bind()` 必然撞见「端口被自己占着」
    /// （Windows 不设 `SO_REUSEADDR`，Linux 上旧监听存活时同样 `EADDRINUSE`）。
    ///
    /// 首次按端口 0 启动、再把实际端口填回 `cfg`：「请求 0 → 请求已绑定的那个端口」也是
    /// 同一个端点，不能当成换端口去重绑（集成门禁 r4 第 0 次循环即撞 `EADDRINUSE`）。
    #[tokio::test]
    async fn switching_lang_does_not_restart_the_listener() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut svc = HttpOverlayIntegration::default();
        let mut cfg = HttpOverlayConfig {
            enabled: true,
            port: 0,
            lang: Lang::ZhCn,
            token: TOKEN.to_owned(),
        };
        svc.start(&cfg, &host).expect("第一次 start");
        let port = svc.status().bound_port.expect("已绑定端口");
        cfg.port = port;
        for i in 0..20 {
            cfg.lang = if i % 2 == 0 { Lang::EnUs } else { Lang::ZhCn };
            svc.start(&cfg, &host)
                .unwrap_or_else(|e| panic!("第 {i} 次切语言应当成功，实际：{e}"));
            let st = svc.status();
            assert!(st.ready, "第 {i} 次切语言后应处于就绪态");
            assert_eq!(st.bound_port, Some(port), "第 {i} 次切语言不该换端口");
        }
        svc.stop();
    }

    /// IR-D-11：「旧地址已失效」提示位跨停机、跨换端口重启保留。旧实现 `start` 成功后把 `idle`
    /// 清成默认，之后的 `stop` / 换端口 `start` 又从 `idle` 取值——启动前置的提示位一停就丢。
    #[tokio::test]
    async fn token_reset_survives_stop_and_restart() {
        let free_port = || {
            std::net::TcpListener::bind(("127.0.0.1", 0))
                .and_then(|l| l.local_addr())
                .map(|a| a.port())
                .expect("取空闲端口")
        };
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut svc = HttpOverlayIntegration::default();
        // 与旧 `host::sync` 同序：先置提示位、再启动
        svc.set_token_reset(true);
        let mut cfg = HttpOverlayConfig {
            enabled: true,
            port: free_port(),
            lang: Lang::ZhCn,
            token: TOKEN.to_owned(),
        };
        svc.start(&cfg, &host).expect("启动");
        assert!(svc.status().token_reset, "启动后带着提示位");
        // 换端口：旧实例停掉、新端口重绑
        cfg.port = free_port();
        svc.start(&cfg, &host).expect("换端口");
        assert!(svc.status().token_reset, "换端口重启不丢提示位");
        svc.stop();
        assert!(svc.status().token_reset, "停机不丢提示位");
        // 换一个端口再开：stop() 只发关闭信号、不等旧监听释放端口（见 IR-D-09 的用例说明）
        cfg.port = free_port();
        svc.start(&cfg, &host).expect("再启动");
        assert!(svc.status().token_reset, "关了再开也还在");
        svc.stop();
    }

    #[test]
    fn url_shape() {
        assert_eq!(
            deck_url(9666, TOKEN),
            format!("http://127.0.0.1:9666/deck?token={TOKEN}")
        );
    }
}
