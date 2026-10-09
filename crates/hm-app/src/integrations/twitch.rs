//! Twitch 聊天机器人（`archive/electron-ts:src/main/twitchBot.ts` → 手写最小 IRC + `tokio-rustls`）。
//!
//! 连 `irc.chat.twitch.tv:6697`（TLS），`PASS oauth:… / NICK / JOIN #channel`，
//! 回 `PING` 的 `PONG`，只认 `!deck`（含 `!卡组`）与 `!wr` 两条命令，每条 10 s 冷却。
//!
//! 为什么不用 `twitch-irc` crate，见 [`crate::integrations`] 模块头 §4；
//! 令牌过期口径见 §3。
//!
//! # 安全边界（逐条对应 TS）
//!
//! - **入站白名单**：频道 / 昵称必须满足 `^[a-z0-9_]{1,25}$`（[`normalize_irc_name`]），
//!   不满足是**拒绝**而不是修补——悄悄换身份比停机更糟；
//! - **出站剥 CR/LF**：[`sanitize_outbound_message`] 把控制字符折叠成空格并截断到
//!   [`MAX_PRIVMSG_LEN`]，[`IrcWriter::send_raw`] 再做一次「任何出站行不得携带内嵌 CR/LF」
//!   的最后防线（防注入额外 IRC 指令）；
//! - **令牌只出现在 `PASS` 行**：日志、状态广播都不带。

use std::{sync::Arc, time::Duration};

use hm_core::types::DeckVM;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{Instant, MissedTickBehavior},
};

use super::{IntegrationError, IntegrationHost};

/* ══════════════════════════════ 常量（twitchBot.ts 逐条对应） ══════════════════════════════ */

/// IRC over TLS 的主机（`twitchBot.ts:72 HOST`）。
pub const TWITCH_HOST: &str = "irc.chat.twitch.tv";
/// IRC over TLS 的端口（`twitchBot.ts:73 PORT`）。
pub const TWITCH_PORT: u16 = 6697;
/// 每条命令的冷却（`twitchBot.ts:58 COOLDOWN_MS`）。
pub const TWITCH_COOLDOWN_MS: i64 = 10_000;
/// 重连退避下限（`twitchBot.ts:60`）。
pub const TWITCH_RECONNECT_MIN_MS: u64 = 10_000;
/// 重连退避上限（`twitchBot.ts:61`）。
pub const TWITCH_RECONNECT_MAX_MS: u64 = 5 * 60_000;
/// 客户端主动 PING 周期（`twitchBot.ts:63`）：服务端约 5 min 一次，本端 3 min 保活。
pub const TWITCH_PING_INTERVAL_MS: u64 = 3 * 60_000;
/// 空闲超时（`twitchBot.ts:65`）：超过此时长没有收到任何字节即视为静默断链。
pub const TWITCH_IDLE_TIMEOUT_MS: u64 = 6 * 60_000;
/// TLS 建连超时（`twitchBot.ts:67`）。
pub const TWITCH_TLS_TIMEOUT_MS: u64 = 10_000;
/// IRC 登录超时（`twitchBot.ts:69`）：等 001 + 目标频道 JOIN。
pub const TWITCH_LOGIN_TIMEOUT_MS: u64 = 15_000;
/// 无换行的异常 IRC 流量上限，防止行缓冲无限膨胀（`twitchBot.ts:71 MAX_IRC_BUF`）。
pub const MAX_IRC_BUF: usize = 64 * 1024;
/// 单条出站 PRIVMSG 上限（`twitchBot.ts:117`）：Twitch 上限 500 字符，预留协议开销余量。
pub const MAX_PRIVMSG_LEN: usize = 400;
/// 登录失败原文截断长度（`twitchBot.ts:488`）。
pub const AUTH_FAIL_MESSAGE_MAX: usize = 200;

/* ═══════════════════════════════════ 行解析 ═══════════════════════════════════ */

/// 机器人认得的两条命令。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BotCommand {
    /// `!deck` / `!卡组`
    Deck,
    /// `!wr`
    Wr,
}

/// 单行 Twitch IRC 的解析结果（`twitchBot.ts:3 IrcParseResult`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrcLine {
    /// `PING <token>` → 回 `PONG <token>`
    Ping(String),
    /// 观众发的命令
    Command {
        /// 哪条命令
        cmd: BotCommand,
        /// 发言者昵称
        nick: String,
        /// 频道（含 `#`）
        channel: String,
    },
    /// `:tmi.twitch.tv 001 <nick> :Welcome, GLHF!` —— 鉴权成功
    Welcome,
    /// `:nick!user@host JOIN #channel` —— 入房回显
    Joined {
        /// 入房者昵称
        nick: String,
        /// 频道（含 `#`）
        channel: String,
    },
    /// 登录失败 NOTICE，带服务端原文
    AuthFail(String),
    /// 其它一概忽略
    Other,
}

/// 大小写不敏感地剥掉前缀，失败返回 `None`。
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix))
    .then(|| &s[prefix.len()..])
}

/// `twitchBot.ts:24` 的登录失败判定：服务端 NOTICE 原文里出现这几种措辞之一。
fn notice_is_auth_failure(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    m.contains("login authentication failed")
        || m.contains("login unsuccessful")
        || m.contains("improperly formatted auth")
        || m.contains("invalid nick")
}

/// 解析单行 Twitch IRC（`twitchBot.ts:12 parseIrcLine`）。
///
/// 覆盖 PING / 001 / JOIN / 登录失败 NOTICE / PRIVMSG 命令（`!deck` | `!卡组` | `!wr`）。
/// TS 用正则，这里手写扫描——分支一一对应，行为由单测对齐。
#[must_use]
pub fn parse_irc_line(line: &str) -> IrcLine {
    let raw = line.strip_suffix('\r').unwrap_or(line);
    if raw.is_empty() {
        return IrcLine::Other;
    }
    if let Some(token) = raw.strip_prefix("PING ") {
        return IrcLine::Ping(token.to_owned());
    }
    // 以下分支都要求 `:<prefix> <rest>` 形状
    let Some(rest) = raw.strip_prefix(':') else {
        return IrcLine::Other;
    };
    let Some((prefix, rem)) = rest.split_once(' ') else {
        return IrcLine::Other;
    };
    // `\S+`：前缀非空且不含空白
    if prefix.is_empty() || prefix.chars().any(char::is_whitespace) {
        return IrcLine::Other;
    }

    // :tmi.twitch.tv 001 <nick> :Welcome, GLHF!
    if rem.starts_with("001 ") {
        return IrcLine::Welcome;
    }

    // :tmi.twitch.tv NOTICE * :Login authentication failed
    if let Some(message) = strip_prefix_ci(rem, "NOTICE * :") {
        if message.is_empty() {
            return IrcLine::Other;
        }
        let message = message.trim();
        return if notice_is_auth_failure(message) {
            IrcLine::AuthFail(message.to_owned())
        } else {
            IrcLine::Other
        };
    }

    // 余下两条都带 nick!user@host 前缀
    let Some((nick, user_host)) = prefix.split_once('!') else {
        return IrcLine::Other;
    };
    if nick.is_empty() || user_host.is_empty() {
        return IrcLine::Other;
    }

    // :nick!user@host JOIN #channel
    if let Some(channel) = strip_prefix_ci(rem, "JOIN ") {
        return if channel.len() > 1
            && channel.starts_with('#')
            && !channel.chars().any(char::is_whitespace)
        {
            IrcLine::Joined {
                nick: nick.to_owned(),
                channel: channel.to_owned(),
            }
        } else {
            IrcLine::Other
        };
    }

    // :nick!user@host PRIVMSG #channel :message
    let Some(after) = strip_prefix_ci(rem, "PRIVMSG ") else {
        return IrcLine::Other;
    };
    let Some((channel, tail)) = after.split_once(' ') else {
        return IrcLine::Other;
    };
    if channel.len() < 2 || !channel.starts_with('#') {
        return IrcLine::Other;
    }
    let Some(text) = tail.strip_prefix(':') else {
        return IrcLine::Other;
    };
    if text.is_empty() {
        return IrcLine::Other;
    }
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let cmd = if lower == "!deck" || text == "!卡组" {
        BotCommand::Deck
    } else if lower == "!wr" {
        BotCommand::Wr
    } else {
        return IrcLine::Other;
    };
    IrcLine::Command {
        cmd,
        nick: nick.to_owned(),
        channel: channel.to_owned(),
    }
}

/// 把 chunk 拼进行缓冲并切出完整行；超长无换行时丢弃残余
/// （`twitchBot.ts:76 takeIrcLines`）。
///
/// 与 TS 的差异：TS 在 `string` 上按 UTF-16 码元计长，这里按**字节**计长。
/// 两者只影响 64 KiB 异常流量的门限判定，对正常 IRC 行没有可观察差别；
/// 改按字节是为了让解码点落在**完整的一行**上——按字符缓冲会在多字节序列被
/// TCP 分片切开时解出替换字符。
pub fn take_irc_lines(buf: &mut Vec<u8>, chunk: &[u8], max_buf: usize) -> Vec<String> {
    buf.extend_from_slice(chunk);
    let mut lines = Vec::new();
    let mut start = 0_usize;
    while let Some(pos) = buf[start..].iter().position(|&b| b == b'\n') {
        let end = start + pos;
        let line = &buf[start..end];
        if line.len() <= max_buf {
            lines.push(String::from_utf8_lossy(line).into_owned());
        }
        start = end + 1;
    }
    buf.drain(..start);
    // 残余（尚未收到换行的尾巴）超上限直接丢弃，避免缓冲无限膨胀
    if buf.len() > max_buf {
        buf.clear();
    }
    lines
}

/* ══════════════════════════════ 入站白名单与出站净化 ══════════════════════════════ */

/// JS `[\u0000-\u001f\u007f\s]` 的逐字等价集合。
///
/// 刻意**不用** [`char::is_control`] / [`char::is_whitespace`]：前者多含 C1 控制字符
/// （U+0080–U+009F），后者含 U+0085 却不含 U+FEFF，与 JS 的 `\s` 两边都对不上。
/// 剥与不剥会改变白名单结果（被剥掉的字符不会让校验失败），所以按 JS 逐字照抄。
fn is_js_control_or_space(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}')
        || matches!(
            c,
            '\u{20}' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200a}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202f}'
                    | '\u{205f}'
                    | '\u{3000}'
                    | '\u{feff}'
        )
}

/// 剥离所有 ASCII 控制字符与空白（含 CR/LF，防 IRC 指令注入）
/// （`twitchBot.ts:92 stripControlAndSpace`）。
#[must_use]
pub fn strip_control_and_space(s: &str) -> String {
    s.chars().filter(|&c| !is_js_control_or_space(c)).collect()
}

/// 频道 / 昵称白名单：仅小写字母、数字、下划线，长度 1–25
/// （`twitchBot.ts:89 IRC_NAME_RE`）。
#[must_use]
pub fn irc_name_is_valid(s: &str) -> bool {
    let n = s.chars().count();
    (1..=25).contains(&n)
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// 规范化频道 / 昵称：剥控制字符与空白、去前导 `#`、转小写；
/// 不满足白名单时返回 `None`（**拒绝而非修补**）（`twitchBot.ts:100 normalizeIrcName`）。
#[must_use]
pub fn normalize_irc_name(raw: &str) -> Option<String> {
    let s = strip_control_and_space(raw);
    let s = s.strip_prefix('#').unwrap_or(&s).to_lowercase();
    irc_name_is_valid(&s).then_some(s)
}

/// 规范化 oauth token：剥控制字符与空白，仅接受可选 `oauth:` 前缀 + 字母数字体；
/// 返回统一的 `oauth:<token>` 形式（`twitchBot.ts:109 normalizeOauthToken`）。
#[must_use]
pub fn normalize_oauth_token(raw: &str) -> Option<String> {
    let s = strip_control_and_space(raw);
    if s.is_empty() {
        return None;
    }
    let body = strip_prefix_ci(&s, "oauth:").unwrap_or(&s);
    (!body.is_empty() && body.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| format!("oauth:{body}"))
}

/// 出站消息净化：CR/LF 及其他控制字符折叠为空格，并截断到 `max_len`
/// （`twitchBot.ts:120 sanitizeOutboundMessage`）。
///
/// 截断按**字符**而非字节（TS 是 UTF-16 码元；BMP 内两者一致，中文卡名不受影响）。
#[must_use]
pub fn sanitize_outbound_message(text: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        // TS 的 [\r\n\u0000-\u001f\u007f]+ → 单个空格
        if matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}') {
            if !in_run {
                out.push(' ');
                in_run = true;
            }
        } else {
            out.push(c);
            in_run = false;
        }
    }
    let trimmed = out.trim();
    trimmed.chars().take(max_len).collect()
}

/// 机器人回复文案的占位替换：`{w}` / `{l}` 等（`twitchBot.ts:168 twitchReplyFormat`）。
///
/// 只替换 `\w+`（`[A-Za-z0-9_]`）形状的键；`vars` 里没有的键**原样保留**（与 TS 一致）。
#[must_use]
pub fn twitch_reply_format(text: &str, vars: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            // 多字节字符整段拷贝
            let ch = text[i..].chars().next().unwrap_or('\u{fffd}');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(rel) = bytes[i + 1..].iter().position(|&b| b == b'}') else {
            out.push('{');
            i += 1;
            continue;
        };
        let key = &text[i + 1..i + 1 + rel];
        let is_word =
            !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if is_word {
            if let Some((_, v)) = vars.iter().find(|(k, _)| *k == key) {
                out.push_str(v);
            } else {
                out.push('{');
                out.push_str(key);
                out.push('}');
            }
            i += rel + 2;
        } else {
            out.push('{');
            i += 1;
        }
    }
    out
}

/// 指数退避下一档（含 ±15% 抖动）（`twitchBot.ts:154 twitchNextReconnectDelay`）。
///
/// 返回 `(本次等待, 下一档基数)`。`random` 取 `[0, 1)`。
#[must_use]
pub fn twitch_next_reconnect_delay(
    current_ms: u64,
    random: f64,
    min_ms: u64,
    max_ms: u64,
) -> (u64, u64) {
    let base = current_ms.clamp(min_ms, max_ms);
    // base 上限 300_000，f64 可精确表示
    let delay_ms = (base as f64 * (0.85 + random * 0.3)).round() as u64;
    (delay_ms, (base * 2).min(max_ms))
}

/// 重连退避的状态（IR-D-10）：从未入房的连续失败按 [`twitch_next_reconnect_delay`] 翻倍、
/// 封顶 [`TWITCH_RECONNECT_MAX_MS`]；**某次 session 曾入房成功，下一次重连就回到下限**。
///
/// TS 在 `setConnected(true)` 里把 `reconnectDelayMs` 复位成 `RECONNECT_MIN_MS`；OBS 在
/// `obs_task` 连上时同样复位。移植时 Rust 只在任务开头设了一次初值、入房后从不复位——
/// 常驻数日、经历几次睡眠唤醒后，之后每次断线都要等 4–5 min 才重连。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TwitchBackoff {
    /// 下一次等待的基数（抖动前）
    base_ms: u64,
}

impl Default for TwitchBackoff {
    fn default() -> Self {
        Self {
            base_ms: TWITCH_RECONNECT_MIN_MS,
        }
    }
}

impl TwitchBackoff {
    /// 一次 session 结束后该等多久（含 ±15% 抖动），并推进下一档基数。
    ///
    /// `joined`：这次 session 曾入房（001 + 目标频道 JOIN 都到齐）。`random` 取 `[0, 1)`。
    pub fn after_session(&mut self, joined: bool, random: f64) -> u64 {
        if joined {
            self.base_ms = TWITCH_RECONNECT_MIN_MS;
        }
        let (delay, next) = twitch_next_reconnect_delay(
            self.base_ms,
            random,
            TWITCH_RECONNECT_MIN_MS,
            TWITCH_RECONNECT_MAX_MS,
        );
        self.base_ms = next;
        delay
    }
}

/// 每命令冷却判定（`twitchBot.ts:502`）：距上次回复 `< COOLDOWN_MS` 就不回。
///
/// `elapsed` 是距上次回复的时长；从未回复过为 `None`（放行）。
#[must_use]
pub fn cooldown_allows(elapsed: Option<Duration>, cooldown: Duration) -> bool {
    elapsed.is_none_or(|e| e >= cooldown)
}

/// `!deck` 只分享卡组名和卡组码（`twitchBot.ts:128 twitchDeckShare`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwitchDeckShare {
    /// 卡组名
    pub name: String,
    /// 卡组码（可空）
    pub code: Option<String>,
}

/// `DeckVM` → 只含名字与卡组码的分享体。
#[must_use]
pub fn twitch_deck_share(deck: Option<&DeckVM>) -> Option<TwitchDeckShare> {
    deck.map(|d| TwitchDeckShare {
        name: d.name.clone(),
        code: d.code.clone(),
    })
}

/// `!deck` 的回复正文（`twitchBot.ts:507-515`）。
#[must_use]
pub fn deck_reply(deck: Option<&TwitchDeckShare>, no_deck_text: &str) -> String {
    match deck {
        None => no_deck_text.to_owned(),
        Some(d) => {
            let code = d.code.as_deref().unwrap_or("").trim();
            if code.is_empty() {
                d.name.clone()
            } else {
                format!("{} | {}", d.name, code)
            }
        }
    }
}

/// `!wr` 里「今日胜负」与战棋段之间的分隔：与 `!deck` 的「卡组名 | 卡组码」同一个，不分语言。
const WR_SEGMENT_SEP: &str = " | ";

/// `!wr` 的回复正文（IR-H2-04，用户拍板 2026-09-24）。
///
/// 胜负只数非战棋（战棋「前四记 WON」不算胜，[`hm_data::matches::record::today_record_from`]）；
/// 战棋按名次单独说：
///
/// - 当天**只打了战棋**：「今日战棋 n 局 · 均名次 x · 前四 y%」，Duo 用前二
///   （「今日 Duo n 局 · 均名次 x · 前二 y%」；两种都打了，Duo 段用 ` | ` 接在单人后面）；
/// - **混打**：胜负照旧（`twitch.reply.record`），战棋段用 ` | ` 接在后面；
/// - **一局没打**：保持 `twitch.reply.record` 的空态（「Today: 0W-0L」）。
///
/// 英文局数走 `.one` 变体（「1 game」），中文两条同文。
#[must_use]
pub fn wr_reply(host: &dyn IntegrationHost) -> String {
    let rec = host.winrate_summary();
    // (键, 英文回退)：[今日开头?][Duo?][一局?]
    let template = |today: bool, duo: bool, one: bool| -> (&'static str, &'static str) {
        match (today, duo, one) {
            (true, false, false) => (
                "twitch.reply.bgToday",
                "Today BG: {n} games · avg place {avg} · Top 4 {rate}%",
            ),
            (true, false, true) => (
                "twitch.reply.bgToday.one",
                "Today BG: {n} game · avg place {avg} · Top 4 {rate}%",
            ),
            (true, true, false) => (
                "twitch.reply.duoToday",
                "Today Duo: {n} games · avg place {avg} · Top 2 {rate}%",
            ),
            (true, true, true) => (
                "twitch.reply.duoToday.one",
                "Today Duo: {n} game · avg place {avg} · Top 2 {rate}%",
            ),
            (false, false, false) => (
                "twitch.reply.bg",
                "BG: {n} games · avg place {avg} · Top 4 {rate}%",
            ),
            (false, false, true) => (
                "twitch.reply.bg.one",
                "BG: {n} game · avg place {avg} · Top 4 {rate}%",
            ),
            (false, true, false) => (
                "twitch.reply.duo",
                "Duo: {n} games · avg place {avg} · Top 2 {rate}%",
            ),
            (false, true, true) => (
                "twitch.reply.duo.one",
                "Duo: {n} game · avg place {avg} · Top 2 {rate}%",
            ),
        }
    };
    let mut parts: Vec<String> = Vec::new();
    let played_other = rec.games > 0 || rec.w + rec.l > 0;
    if played_other || (rec.bg.games == 0 && rec.bg_duo.games == 0) {
        parts.push(twitch_reply_format(
            &host.text("twitch.reply.record", "Today: {w}W-{l}L"),
            &[("w", rec.w.to_string()), ("l", rec.l.to_string())],
        ));
    }
    for (duo, bucket) in [(false, rec.bg), (true, rec.bg_duo)] {
        let (Some(avg), Some(rate)) = (bucket.avg_place_text(), bucket.top_rate()) else {
            continue;
        };
        // 前面没有胜负那一段时，由第一段战棋开头说「今日」
        let (key, fallback) = template(parts.is_empty(), duo, bucket.games == 1);
        parts.push(twitch_reply_format(
            &host.text(key, fallback),
            &[
                ("n", bucket.games.to_string()),
                ("avg", avg),
                ("rate", rate.to_string()),
            ],
        ));
    }
    parts.join(WR_SEGMENT_SEP)
}

/* ═════════════════════════════════ 配置与状态 ═════════════════════════════════ */

/// `twitchBot.ts:135 twitchBotSyncArgs` 的产物。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TwitchConfig {
    /// 机器人开关
    pub enabled: bool,
    /// 频道名（不含 `#`）
    pub channel: String,
    /// OAuth token（内存明文）
    pub oauth: String,
    /// 登录名；空则回退频道名
    pub nick: String,
}

impl TwitchConfig {
    /// 从 `AppSettings` 取四个 twitch* 键。
    #[must_use]
    pub fn from_settings(s: &hm_core::types::AppSettings) -> Self {
        Self {
            enabled: s.twitch_enabled,
            channel: s.twitch_channel.clone(),
            oauth: s.twitch_oauth.clone(),
            nick: s.twitch_nick.clone(),
        }
    }
}

/// 白名单校验后的可用配置。
#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedConfig {
    channel: String,
    oauth: String,
    nick: String,
}

/// `twitchBot.ts:232 sync` 的校验段：任一项不合法即整体拒绝。
///
/// `nick` 显式给了但非法 → 视为配置错误整体停机，而不是悄悄换身份。
fn normalize_config(cfg: &TwitchConfig) -> Option<NormalizedConfig> {
    let channel = normalize_irc_name(&cfg.channel)?;
    let oauth = normalize_oauth_token(&cfg.oauth)?;
    let nick = if cfg.nick.trim().is_empty() {
        channel.clone()
    } else {
        normalize_irc_name(&cfg.nick)?
    };
    Some(NormalizedConfig {
        channel,
        oauth,
        nick,
    })
}

/// 广播给 `AppState.hs` 的 Twitch 状态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TwitchStatus {
    /// `hs.twitchConnected`：001 + 目标频道 JOIN 都到齐才算
    pub connected: bool,
    /// `hs.twitchAuthError`：登录失败的服务端原文（截断 200 字符）。
    /// i18n `status.twitchAuthFailed`；换凭据后清空。
    pub auth_error: Option<String>,
}

/* ═════════════════════════════════ 运行期 ═════════════════════════════════ */

#[derive(Debug)]
enum TwitchCmd {
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionExit {
    Shutdown,
    Disconnected,
    /// 登录失败：停止重连，等设置变更
    AuthFailed,
}

#[derive(Debug)]
struct Running {
    cfg: NormalizedConfig,
    cmd: mpsc::UnboundedSender<TwitchCmd>,
    status: watch::Receiver<TwitchStatus>,
    task: JoinHandle<()>,
}

/// Twitch 聊天机器人集成（`twitchBot.ts:TwitchBot` + `mainIntegrations.ts:syncTwitchBot`）。
#[derive(Debug, Default)]
pub struct TwitchIntegration {
    running: Option<Running>,
}

impl TwitchIntegration {
    /// 按设置启用 / 停用（TS `sync()`）。
    ///
    /// # Errors
    ///
    /// 频道 / 昵称 / 令牌没过白名单时返回 [`IntegrationError::TwitchBadConfig`] 并保持停机。
    ///
    /// 任意线程都可调用：任务经 [`super::runtime_handle`] 投递（A2-01）。
    pub fn start(
        &mut self,
        cfg: &TwitchConfig,
        host: &Arc<dyn IntegrationHost>,
    ) -> Result<(), IntegrationError> {
        if !cfg.enabled {
            self.stop();
            return Ok(());
        }
        let Some(norm) = normalize_config(cfg) else {
            if !cfg.channel.trim().is_empty() || !cfg.oauth.trim().is_empty() {
                tracing::warn!("Twitch channel/oauth/nick 未通过白名单校验，机器人保持停机");
            }
            self.stop();
            return Err(IntegrationError::TwitchBadConfig);
        };
        if self
            .running
            .as_ref()
            .is_some_and(|r| r.cfg == norm && !r.task.is_finished())
        {
            return Ok(()); // 配置未变且已在跑
        }
        self.stop();

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (status_tx, status_rx) = watch::channel(TwitchStatus::default());
        // 状态变化转进帧（C1-01）
        super::spawn_status_forwarder(status_rx.clone(), host);
        let task = super::runtime_handle().spawn(twitch_task(
            norm.clone(),
            Arc::clone(host),
            status_tx,
            cmd_rx,
        ));
        self.running = Some(Running {
            cfg: norm,
            cmd: cmd_tx,
            status: status_rx,
            task,
        });
        Ok(())
    }

    /// 停机（不阻塞等待任务收尾）。
    pub fn stop(&mut self) {
        if let Some(r) = self.running.take() {
            let _ = r.cmd.send(TwitchCmd::Shutdown);
        }
    }

    /// 当前状态。
    #[must_use]
    pub fn status(&self) -> TwitchStatus {
        self.running
            .as_ref()
            .map_or_else(TwitchStatus::default, |r| r.status.borrow().clone())
    }
}

/// rustls 客户端配置：webpki 根证书 + ring 提供者。
///
/// 显式指定 provider 而不是走进程默认：进程默认在「一个都没装」或「装了两个」时会
/// panic，而运行期路径不允许 panic（规格 §2.4）。
fn tls_client_config() -> Result<Arc<tokio_rustls::rustls::ClientConfig>, IntegrationError> {
    use tokio_rustls::rustls::{crypto::ring, ClientConfig, RootCertStore};

    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let cfg = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| IntegrationError::TwitchTls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// 出站写入器：所有出站行的唯一出口，最后防线在这里。
#[derive(Debug)]
struct IrcWriter<W> {
    inner: W,
}

impl<W: tokio::io::AsyncWrite + Unpin> IrcWriter<W> {
    /// 任何出站行不得携带内嵌 CR/LF（`twitchBot.ts:537`）。
    async fn send_raw(&mut self, line: &str) -> std::io::Result<()> {
        let cleaned: String = line.chars().filter(|&c| c != '\r' && c != '\n').collect();
        self.inner
            .write_all(format!("{cleaned}\r\n").as_bytes())
            .await
    }

    /// 出站 PRIVMSG：先净化再发（`twitchBot.ts:527 privmsg`）。
    async fn privmsg(&mut self, channel: &str, text: &str) -> std::io::Result<()> {
        let msg = sanitize_outbound_message(text, MAX_PRIVMSG_LEN);
        if msg.is_empty() {
            return Ok(());
        }
        self.send_raw(&format!("PRIVMSG #{channel} :{msg}")).await
    }
}

/// Twitch 任务主体：连接 → session → 退避重连；登录失败则停在原地等停机。
async fn twitch_task(
    cfg: NormalizedConfig,
    host: Arc<dyn IntegrationHost>,
    status: watch::Sender<TwitchStatus>,
    mut cmd: mpsc::UnboundedReceiver<TwitchCmd>,
) {
    let tls = match tls_client_config() {
        Ok(t) => t,
        Err(e) => {
            tracing::error!(error = %e, "Twitch TLS 配置失败，机器人不启动");
            return;
        }
    };
    let mut backoff = TwitchBackoff::default();
    loop {
        // IR-D-10：本次 session 是否曾入房——入过房，下一次重连回到最小退避
        let mut joined = false;
        let exit = run_session(&cfg, &host, &status, &mut cmd, &tls, &mut joined).await;
        status.send_modify(|s| s.connected = false);
        match exit {
            SessionExit::Shutdown => return,
            SessionExit::AuthFailed => {
                // 登录失败重连只会再次失败（还可能触发 Twitch 限流），等设置变更由 start() 重启
                let _ = cmd.recv().await;
                return;
            }
            SessionExit::Disconnected => {}
        }
        let delay = backoff.after_session(joined, rand::random::<f64>());
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(delay)) => {}
            _ = cmd.recv() => return,
        }
    }
}

/// 一次完整的连接 + 登录 + 服务循环。
///
/// `connected` 是出参：001 + 目标频道 JOIN 到齐时置真，session 结束后调用方据此判断
/// 「这次曾入房」（IR-D-10：入过房的下一次重连回到最小退避）。
async fn run_session(
    cfg: &NormalizedConfig,
    host: &Arc<dyn IntegrationHost>,
    status: &watch::Sender<TwitchStatus>,
    cmd: &mut mpsc::UnboundedReceiver<TwitchCmd>,
    tls: &Arc<tokio_rustls::rustls::ClientConfig>,
    connected: &mut bool,
) -> SessionExit {
    use tokio_rustls::{rustls::pki_types::ServerName, TlsConnector};

    // TLS 建连超时：半连接时放弃并走重连
    let connect = async {
        let tcp = TcpStream::connect((TWITCH_HOST, TWITCH_PORT)).await?;
        tcp.set_nodelay(true)?;
        let name = ServerName::try_from(TWITCH_HOST)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        TlsConnector::from(Arc::clone(tls)).connect(name, tcp).await
    };
    let stream =
        match tokio::time::timeout(Duration::from_millis(TWITCH_TLS_TIMEOUT_MS), connect).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "Twitch TLS 连接失败");
                return SessionExit::Disconnected;
            }
            Err(_) => {
                tracing::warn!("Twitch TLS 连接超时");
                return SessionExit::Disconnected;
            }
        };

    let (mut reader, writer) = tokio::io::split(stream);
    let mut writer = IrcWriter { inner: writer };

    // oauth 已由 normalize_oauth_token 统一为 oauth:xxx 形式
    for line in [
        format!("PASS {}", cfg.oauth),
        format!("NICK {}", cfg.nick),
        format!("JOIN #{}", cfg.channel),
    ] {
        if let Err(e) = writer.send_raw(&line).await {
            tracing::warn!(error = %e, "Twitch 握手写入失败");
            return SessionExit::Disconnected;
        }
    }

    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut authenticated = false;
    *connected = false;
    let mut last_deck: Option<Instant> = None;
    let mut last_wr: Option<Instant> = None;

    let login_deadline = Instant::now() + Duration::from_millis(TWITCH_LOGIN_TIMEOUT_MS);
    let mut idle_deadline = Instant::now() + Duration::from_millis(TWITCH_IDLE_TIMEOUT_MS);
    let mut ping = tokio::time::interval_at(
        Instant::now() + Duration::from_millis(TWITCH_PING_INTERVAL_MS),
        Duration::from_millis(TWITCH_PING_INTERVAL_MS),
    );
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = cmd.recv() => return SessionExit::Shutdown,
            () = tokio::time::sleep_until(login_deadline), if !*connected => {
                tracing::warn!("Twitch 登录超时（等不到 001 / JOIN）");
                return SessionExit::Disconnected;
            }
            () = tokio::time::sleep_until(idle_deadline) => {
                tracing::warn!("Twitch 空闲超时，判定静默断链");
                return SessionExit::Disconnected;
            }
            _ = ping.tick() => {
                if writer.send_raw("PING :hearthmate").await.is_err() {
                    return SessionExit::Disconnected;
                }
            }
            read = reader.read(&mut chunk) => {
                let n = match read {
                    Ok(0) => {
                        tracing::warn!("Twitch 连接被对端关闭");
                        return SessionExit::Disconnected;
                    }
                    Ok(n) => n,
                    Err(e) => {
                        tracing::warn!(error = %e, "Twitch 读取失败");
                        return SessionExit::Disconnected;
                    }
                };
                // 每收到一个字节就重置空闲计时（A-16）
                idle_deadline = Instant::now() + Duration::from_millis(TWITCH_IDLE_TIMEOUT_MS);
                for line in take_irc_lines(&mut buf, &chunk[..n], MAX_IRC_BUF) {
                    match handle_line(
                        &line, cfg, host, status, &mut writer,
                        &mut authenticated, &mut *connected, &mut last_deck, &mut last_wr,
                    ).await {
                        Ok(()) => {}
                        Err(exit) => return exit,
                    }
                }
            }
        }
    }
}

/// 处理一行；返回 `Err(exit)` 表示本次 session 该结束。
#[expect(
    clippy::too_many_arguments,
    reason = "session 的局部状态逐个显式传入，好过把它们裹成一个只用一次的结构体"
)]
async fn handle_line<W: tokio::io::AsyncWrite + Unpin>(
    line: &str,
    cfg: &NormalizedConfig,
    host: &Arc<dyn IntegrationHost>,
    status: &watch::Sender<TwitchStatus>,
    writer: &mut IrcWriter<W>,
    authenticated: &mut bool,
    connected: &mut bool,
    last_deck: &mut Option<Instant>,
    last_wr: &mut Option<Instant>,
) -> Result<(), SessionExit> {
    match parse_irc_line(line) {
        IrcLine::Ping(token) => {
            if writer.send_raw(&format!("PONG {token}")).await.is_err() {
                return Err(SessionExit::Disconnected);
            }
        }
        IrcLine::Welcome => {
            // 001 只表示鉴权成功；必须等目标频道 JOIN 回显才宣告可用
            *authenticated = true;
            status.send_modify(|s| s.auth_error = None);
        }
        IrcLine::Joined { nick, channel } => {
            if *authenticated
                && nick.to_lowercase() == cfg.nick
                && channel.to_lowercase() == format!("#{}", cfg.channel)
            {
                *connected = true;
                status.send_modify(|s| s.connected = true);
                tracing::info!(channel = %cfg.channel, "Twitch 机器人已入房");
            }
        }
        IrcLine::AuthFail(message) => {
            let message: String = message.chars().take(AUTH_FAIL_MESSAGE_MAX).collect();
            tracing::warn!(%message, "Twitch 登录失败，停止重连");
            *authenticated = false;
            *connected = false;
            // 状态未变（本就未连接）也要广播一次，让 authError 透出到状态页
            status.send_modify(|s| {
                s.connected = false;
                s.auth_error = Some(message);
            });
            return Err(SessionExit::AuthFailed);
        }
        IrcLine::Command { cmd, .. } => {
            if !*connected {
                return Ok(());
            }
            let now = Instant::now();
            let slot = match cmd {
                BotCommand::Deck => &mut *last_deck,
                BotCommand::Wr => &mut *last_wr,
            };
            let cooldown =
                Duration::from_millis(u64::try_from(TWITCH_COOLDOWN_MS).unwrap_or(10_000));
            if !cooldown_allows(slot.map(|last| now.duration_since(last)), cooldown) {
                return Ok(());
            }
            *slot = Some(now);
            let reply = match cmd {
                BotCommand::Deck => {
                    let deck = twitch_deck_share(host.deck_vm().as_ref());
                    deck_reply(
                        deck.as_ref(),
                        &host.text("twitch.reply.noDeck", "No deck right now"),
                    )
                }
                // IR-H2-04：只打战棋 / 混打时另说战棋名次
                BotCommand::Wr => wr_reply(&**host),
            };
            if writer.privmsg(&cfg.channel, &reply).await.is_err() {
                return Err(SessionExit::Disconnected);
            }
        }
        IrcLine::Other => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hm_core::types::AppSettings;
    use tokio::{sync::watch, time::Instant};

    use super::super::{test_host::StubHost, IntegrationError, IntegrationHost};
    use super::{
        cooldown_allows, deck_reply, handle_line, irc_name_is_valid, normalize_config,
        normalize_irc_name, normalize_oauth_token, parse_irc_line, sanitize_outbound_message,
        strip_control_and_space, take_irc_lines, twitch_deck_share, twitch_next_reconnect_delay,
        twitch_reply_format, BotCommand, IrcLine, IrcWriter, NormalizedConfig, SessionExit,
        TwitchBackoff, TwitchConfig, TwitchDeckShare, TwitchIntegration, TwitchStatus, MAX_IRC_BUF,
        MAX_PRIVMSG_LEN, TWITCH_COOLDOWN_MS, TWITCH_IDLE_TIMEOUT_MS, TWITCH_LOGIN_TIMEOUT_MS,
        TWITCH_PING_INTERVAL_MS, TWITCH_RECONNECT_MAX_MS, TWITCH_RECONNECT_MIN_MS,
        TWITCH_TLS_TIMEOUT_MS,
    };

    /// `twitchBot.test.ts:90` —— PING → ping token。
    #[test]
    fn parses_ping() {
        assert_eq!(
            parse_irc_line("PING :tmi.twitch.tv"),
            IrcLine::Ping(":tmi.twitch.tv".to_owned())
        );
        // 行尾 CR 先剥掉
        assert_eq!(
            parse_irc_line("PING :tmi.twitch.tv\r"),
            IrcLine::Ping(":tmi.twitch.tv".to_owned())
        );
    }

    /// `twitchBot.test.ts:97` —— PRIVMSG `!deck` / `!卡组` / `!wr`。
    #[test]
    fn parses_commands() {
        let deck = parse_irc_line(":alice!alice@alice.tmi.twitch.tv PRIVMSG #mychan :!deck");
        assert_eq!(
            deck,
            IrcLine::Command {
                cmd: BotCommand::Deck,
                nick: "alice".to_owned(),
                channel: "#mychan".to_owned(),
            }
        );
        // 中文别名
        assert!(matches!(
            parse_irc_line(":a!a@a PRIVMSG #c :!卡组"),
            IrcLine::Command {
                cmd: BotCommand::Deck,
                ..
            }
        ));
        // 大小写不敏感 + 两侧空白
        assert!(matches!(
            parse_irc_line(":a!a@a PRIVMSG #c :  !DECK  "),
            IrcLine::Command {
                cmd: BotCommand::Deck,
                ..
            }
        ));
        assert!(matches!(
            parse_irc_line(":a!a@a PRIVMSG #c :!wr"),
            IrcLine::Command {
                cmd: BotCommand::Wr,
                ..
            }
        ));
        // 其它闲聊
        assert_eq!(parse_irc_line(":a!a@a PRIVMSG #c :hello"), IrcLine::Other);
        // `!deck` 只认整条消息，不认前缀
        assert_eq!(
            parse_irc_line(":a!a@a PRIVMSG #c :!deck please"),
            IrcLine::Other
        );
    }

    /// 001 / JOIN / NOTICE 三条控制消息。
    #[test]
    fn parses_control_lines() {
        assert_eq!(
            parse_irc_line(":tmi.twitch.tv 001 mynick :Welcome, GLHF!"),
            IrcLine::Welcome
        );
        assert_eq!(
            parse_irc_line(":mynick!mynick@mynick.tmi.twitch.tv JOIN #mychannel"),
            IrcLine::Joined {
                nick: "mynick".to_owned(),
                channel: "#mychannel".to_owned(),
            }
        );
        assert_eq!(
            parse_irc_line(":tmi.twitch.tv NOTICE * :Login authentication failed"),
            IrcLine::AuthFail("Login authentication failed".to_owned())
        );
        assert_eq!(
            parse_irc_line(":tmi.twitch.tv NOTICE * :Login unsuccessful"),
            IrcLine::AuthFail("Login unsuccessful".to_owned())
        );
        assert_eq!(
            parse_irc_line(":tmi.twitch.tv NOTICE * :Improperly formatted auth"),
            IrcLine::AuthFail("Improperly formatted auth".to_owned())
        );
        assert_eq!(
            parse_irc_line(":tmi.twitch.tv NOTICE * :Invalid NICK"),
            IrcLine::AuthFail("Invalid NICK".to_owned())
        );
        // 与登录无关的 NOTICE 不当失败
        assert_eq!(
            parse_irc_line(":tmi.twitch.tv NOTICE * :This room is now in slow mode."),
            IrcLine::Other
        );
        // 畸形行
        assert_eq!(parse_irc_line(""), IrcLine::Other);
        assert_eq!(parse_irc_line("garbage"), IrcLine::Other);
        assert_eq!(parse_irc_line(": 001 x"), IrcLine::Other);
    }

    /// `twitchBot.ts:76` —— 行缓冲切分与 64 KiB 上限。
    #[test]
    fn line_buffering() {
        let mut buf = Vec::new();
        let lines = take_irc_lines(&mut buf, b"PING :a\r\nPING :b\r\nPAR", MAX_IRC_BUF);
        assert_eq!(lines, ["PING :a\r", "PING :b\r"]);
        assert_eq!(buf, b"PAR");
        let lines = take_irc_lines(&mut buf, b"T\r\n", MAX_IRC_BUF);
        assert_eq!(lines, ["PART\r"]);
        assert!(buf.is_empty());

        // 超长完整行被丢弃，不进 lines
        let mut buf = Vec::new();
        let long = format!("{}\n", "x".repeat(20));
        assert!(take_irc_lines(&mut buf, long.as_bytes(), 8).is_empty());
        assert!(buf.is_empty());

        // 超长残余（没有换行）直接清空，避免无限膨胀
        let mut buf = Vec::new();
        assert!(take_irc_lines(&mut buf, &[b'x'; 32], 8).is_empty());
        assert!(buf.is_empty());

        // 多字节字符被 TCP 分片切开：按字节缓冲，合行后仍解出完整字符
        let mut buf = Vec::new();
        let zh = "!卡组".as_bytes();
        assert!(take_irc_lines(&mut buf, &zh[..2], MAX_IRC_BUF).is_empty());
        let lines = take_irc_lines(
            &mut buf,
            &[&zh[2..], b"\n".as_slice()].concat(),
            MAX_IRC_BUF,
        );
        assert_eq!(lines, ["!卡组"]);
    }

    /// `twitchBot.ts:100` —— 入站白名单：拒绝而非修补。
    #[test]
    fn irc_name_whitelist() {
        assert_eq!(
            normalize_irc_name("MyChannel"),
            Some("mychannel".to_owned())
        );
        assert_eq!(
            normalize_irc_name("#mychannel"),
            Some("mychannel".to_owned())
        );
        assert_eq!(
            normalize_irc_name("  my_chan1 \r\n"),
            Some("my_chan1".to_owned())
        );
        // 非法字符 → 拒绝
        assert_eq!(normalize_irc_name("my-chan"), None);
        assert_eq!(normalize_irc_name("my.chan"), None);
        assert_eq!(normalize_irc_name("频道"), None);
        assert_eq!(normalize_irc_name(""), None);
        assert_eq!(normalize_irc_name("   "), None);
        // 长度上限 25
        assert_eq!(normalize_irc_name(&"a".repeat(25)), Some("a".repeat(25)));
        assert_eq!(normalize_irc_name(&"a".repeat(26)), None);
        // 注入尝试：TS 是「先剥控制字符再校验」，所以 CR/LF 被吃掉后两段会**粘成一个名字**
        // 并通过白名单（`chan\r\nQUIT` → `chanquit`）。这不是漏洞——出站永远不会带上
        // CR/LF（[`sanitize_outbound_message`] + [`IrcWriter::send_raw`] 两道），
        // 只是名字被改写。已用 node 对拍 TS 的 `normalizeIrcName`，此处按原口径固定。
        assert_eq!(
            normalize_irc_name("chan\r\nQUIT"),
            Some("chanquit".to_owned())
        );
        // 真正会被拒的是剥完仍含非法字符的情况
        assert_eq!(normalize_irc_name("chan\r\nQUIT #evil"), None);
        assert!(irc_name_is_valid("a_1"));
        assert!(!irc_name_is_valid("A"));
    }

    /// JS `[\u0000-\u001f\u007f\s]` 的逐字等价（含 BOM，不含 U+0085）。
    #[test]
    fn control_and_space_stripping_matches_js() {
        assert_eq!(strip_control_and_space("a\tb c\u{a0}d\u{feff}e"), "abcde");
        assert_eq!(strip_control_and_space("a\u{3000}b"), "ab");
        // U+0085（NEL）不在 JS \s 里，必须保留 —— 保留才能让白名单如期拒掉它
        assert_eq!(strip_control_and_space("a\u{85}b"), "a\u{85}b");
        assert_eq!(normalize_irc_name("chan\u{85}"), None);
    }

    /// `twitchBot.ts:109` —— oauth 归一。
    #[test]
    fn oauth_normalization() {
        assert_eq!(
            normalize_oauth_token("abc123"),
            Some("oauth:abc123".to_owned())
        );
        assert_eq!(
            normalize_oauth_token("oauth:abc123"),
            Some("oauth:abc123".to_owned())
        );
        assert_eq!(
            normalize_oauth_token("OAUTH:AbC123"),
            Some("oauth:AbC123".to_owned())
        );
        assert_eq!(
            normalize_oauth_token(" oauth:abc123 \n"),
            Some("oauth:abc123".to_owned())
        );
        assert_eq!(normalize_oauth_token(""), None);
        assert_eq!(normalize_oauth_token("oauth:"), None);
        assert_eq!(normalize_oauth_token("abc-123"), None);
        assert_eq!(normalize_oauth_token("oauth:oauth:abc"), None);
        // 无冒号时整体当令牌体（与 TS 的 `(?:oauth:)?` 可选组一致）
        assert_eq!(
            normalize_oauth_token("oauthabc"),
            Some("oauth:oauthabc".to_owned())
        );
    }

    /// `twitchBot.ts:120` —— 出站净化：控制字符折叠成一个空格并截断。
    #[test]
    fn outbound_sanitization() {
        assert_eq!(
            sanitize_outbound_message("hello\r\nPRIVMSG #evil :pwned", MAX_PRIVMSG_LEN),
            "hello PRIVMSG #evil :pwned"
        );
        assert_eq!(
            sanitize_outbound_message("  spaced  ", MAX_PRIVMSG_LEN),
            "spaced"
        );
        assert_eq!(sanitize_outbound_message("\r\n\r\n", MAX_PRIVMSG_LEN), "");
        assert_eq!(
            sanitize_outbound_message(&"x".repeat(500), MAX_PRIVMSG_LEN).len(),
            400
        );
        // 中文按字符截断，不会把多字节序列切成半个
        let zh = "卡".repeat(500);
        let cut = sanitize_outbound_message(&zh, MAX_PRIVMSG_LEN);
        assert_eq!(cut.chars().count(), 400);
    }

    /// 出站最后防线：内嵌 CR/LF 一律剥掉，行尾只有一组 CRLF。
    #[tokio::test]
    async fn send_raw_strips_embedded_newlines() {
        let mut w = IrcWriter { inner: Vec::new() };
        w.send_raw("PRIVMSG #c :ok\r\nJOIN #evil")
            .await
            .expect("写入内存缓冲");
        assert_eq!(
            String::from_utf8(w.inner).expect("utf8"),
            "PRIVMSG #c :okJOIN #evil\r\n"
        );
    }

    /// PRIVMSG 出站：净化 + 空串不发。
    #[tokio::test]
    async fn privmsg_sanitizes_and_skips_empty() {
        let mut w = IrcWriter { inner: Vec::new() };
        w.privmsg("mychannel", "今日战绩：3胜 1负")
            .await
            .expect("写入");
        w.privmsg("mychannel", "\r\n").await.expect("写入");
        assert_eq!(
            String::from_utf8(w.inner).expect("utf8"),
            "PRIVMSG #mychannel :今日战绩：3胜 1负\r\n"
        );
    }

    /// `twitchBot.test.ts:219` —— 回复文案占位替换。
    #[test]
    fn reply_formatting() {
        assert_eq!(
            twitch_reply_format(
                "Today: {w}W-{l}L",
                &[("w", "3".to_owned()), ("l", "1".to_owned())]
            ),
            "Today: 3W-1L"
        );
        // 缺的键原样保留
        assert_eq!(
            twitch_reply_format("{x} {y}", &[("x", "a".to_owned())]),
            "a {y}"
        );
        // 中文模板
        assert_eq!(
            twitch_reply_format(
                "今日战绩：{w}胜 {l}负",
                &[("w", "3".to_owned()), ("l", "1".to_owned())]
            ),
            "今日战绩：3胜 1负"
        );
        // 非 \w 形状的花括号原样保留
        assert_eq!(twitch_reply_format("{a-b} {}", &[]), "{a-b} {}");
        assert_eq!(twitch_reply_format("{unclosed", &[]), "{unclosed");
    }

    /// `twitchBot.test.ts:156` —— 重连退避 10 s → 5 min。
    #[test]
    fn reconnect_backoff() {
        assert_eq!(TWITCH_RECONNECT_MIN_MS, 10_000);
        assert_eq!(TWITCH_RECONNECT_MAX_MS, 5 * 60_000);
        assert_eq!(
            twitch_next_reconnect_delay(
                10_000,
                0.5,
                TWITCH_RECONNECT_MIN_MS,
                TWITCH_RECONNECT_MAX_MS
            ),
            (10_000, 20_000)
        );
        assert_eq!(
            twitch_next_reconnect_delay(
                20_000,
                0.0,
                TWITCH_RECONNECT_MIN_MS,
                TWITCH_RECONNECT_MAX_MS
            ),
            (17_000, 40_000)
        );
        assert_eq!(
            twitch_next_reconnect_delay(
                1_000_000,
                1.0,
                TWITCH_RECONNECT_MIN_MS,
                TWITCH_RECONNECT_MAX_MS
            ),
            (345_000, 300_000)
        );
    }

    /// IR-D-10：入房成功后的下一次重连回到最小退避（TS `setConnected(true)` 复位）；从未入房的
    /// 连续失败仍然翻倍、封顶 5 min。旧实现入房后从不复位：常驻数日后每次断线都等 4–5 min。
    #[test]
    fn backoff_resets_after_a_joined_session() {
        let within_min = |delay: u64| {
            let min = TWITCH_RECONNECT_MIN_MS as f64;
            (min * 0.85..=min * 1.15).contains(&(delay as f64))
        };
        // 连续 6 次「入房成功后断线」：每次等待都落在 10 s ±15%
        let mut backoff = TwitchBackoff::default();
        for (round, random) in [0.0, 0.99, 0.5, 0.2, 0.8, 0.999].into_iter().enumerate() {
            let delay = backoff.after_session(true, random);
            assert!(within_min(delay), "第 {round} 次入房后断线等了 {delay} ms");
        }
        // 从未入房的连续失败：翻倍并封顶（抖动取中值，等待 = 基数）
        let mut backoff = TwitchBackoff::default();
        let waits: Vec<u64> = (0..8).map(|_| backoff.after_session(false, 0.5)).collect();
        assert_eq!(
            waits,
            vec![10_000, 20_000, 40_000, 80_000, 160_000, 300_000, 300_000, 300_000]
        );
        // 退到封顶之后一次入房成功：下一次又回到 10 s
        assert!(within_min(backoff.after_session(true, 0.5)));
        assert_eq!(
            backoff.after_session(false, 0.5),
            20_000,
            "之后的失败从下限重新翻倍"
        );
    }

    /// `twitchBot.ts:502` —— 每命令 10 s 冷却。
    #[test]
    fn per_command_cooldown() {
        assert_eq!(TWITCH_COOLDOWN_MS, 10_000);
        use std::time::Duration;
        let cd = Duration::from_millis(u64::try_from(TWITCH_COOLDOWN_MS).expect("正数"));
        assert!(cooldown_allows(None, cd));
        assert!(!cooldown_allows(Some(Duration::from_millis(9_999)), cd));
        assert!(cooldown_allows(Some(Duration::from_millis(10_000)), cd));
        assert!(cooldown_allows(Some(Duration::from_millis(10_001)), cd));
    }

    /// `twitchBot.ts:128 / 507` —— `!deck` 只透出卡组名与卡组码。
    #[test]
    fn deck_share_and_reply() {
        assert_eq!(twitch_deck_share(None), None);
        let deck = super::super::test_host::fixture_deck();
        let share = twitch_deck_share(Some(&deck)).expect("有卡组");
        assert_eq!(
            share,
            TwitchDeckShare {
                name: "测试卡组".to_owned(),
                code: Some("AAECAQcGkAI=".to_owned()),
            }
        );
        assert_eq!(
            deck_reply(Some(&share), "暂无卡组"),
            "测试卡组 | AAECAQcGkAI="
        );
        // 无卡组码时只发名字
        let no_code = TwitchDeckShare {
            name: "测试卡组".to_owned(),
            code: None,
        };
        assert_eq!(deck_reply(Some(&no_code), "暂无卡组"), "测试卡组");
        let blank_code = TwitchDeckShare {
            name: "测试卡组".to_owned(),
            code: Some("   ".to_owned()),
        };
        assert_eq!(deck_reply(Some(&blank_code), "暂无卡组"), "测试卡组");
        assert_eq!(deck_reply(None, "暂无卡组"), "暂无卡组");
    }

    /// `twitchBot.ts:232` —— 配置校验：任一项不合法整体拒绝；nick 空则回退频道名。
    #[test]
    fn config_normalization() {
        let base = TwitchConfig {
            enabled: true,
            channel: "MyChannel".to_owned(),
            oauth: "oauth:abc123".to_owned(),
            nick: String::new(),
        };
        let n = normalize_config(&base).expect("合法配置");
        assert_eq!(n.channel, "mychannel");
        assert_eq!(n.nick, "mychannel", "nick 空时回退频道名");
        assert_eq!(n.oauth, "oauth:abc123");

        let with_nick = TwitchConfig {
            nick: "MyBot".to_owned(),
            ..base.clone()
        };
        assert_eq!(normalize_config(&with_nick).expect("合法").nick, "mybot");

        // nick 显式给了但非法 → 整体拒绝（不悄悄换身份）
        assert!(normalize_config(&TwitchConfig {
            nick: "my-bot".to_owned(),
            ..base.clone()
        })
        .is_none());
        assert!(normalize_config(&TwitchConfig {
            channel: "my chan!".to_owned(),
            ..base.clone()
        })
        .is_none());
        // oauth 里的空白同样是「先剥再校验」：`bad token` → `oauth:badtoken`（与 TS 一致）
        assert_eq!(
            normalize_config(&TwitchConfig {
                oauth: "bad token".to_owned(),
                ..base.clone()
            })
            .expect("剥空白后合法")
            .oauth,
            "oauth:badtoken"
        );
        // 剥完仍含非字母数字才拒
        assert!(normalize_config(&TwitchConfig {
            oauth: "bad-token".to_owned(),
            ..base
        })
        .is_none());
    }

    #[test]
    fn config_from_settings_matches_ts() {
        let mut s = AppSettings::default();
        assert_eq!(TwitchConfig::from_settings(&s), TwitchConfig::default());
        s.twitch_enabled = true;
        s.twitch_channel = "chan".to_owned();
        s.twitch_oauth = "oauth:tok".to_owned();
        s.twitch_nick = "bot".to_owned();
        let cfg = TwitchConfig::from_settings(&s);
        assert!(cfg.enabled);
        assert_eq!(cfg.channel, "chan");
        assert_eq!(cfg.oauth, "oauth:tok");
        assert_eq!(cfg.nick, "bot");
    }

    /// 生命周期：关掉开关不算错；白名单不过 → `TwitchBadConfig` 且保持停机。
    #[tokio::test]
    async fn lifecycle_guards() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let mut bot = TwitchIntegration::default();

        bot.start(&TwitchConfig::default(), &host)
            .expect("关掉开关不算错");
        assert_eq!(bot.status(), TwitchStatus::default());

        let err = bot
            .start(
                &TwitchConfig {
                    enabled: true,
                    channel: "my chan!".to_owned(),
                    oauth: "oauth:abc".to_owned(),
                    nick: String::new(),
                },
                &host,
            )
            .expect_err("频道非法");
        assert!(matches!(err, IntegrationError::TwitchBadConfig));
        assert_eq!(bot.status(), TwitchStatus::default(), "配置错时必须停机");

        // 凭据齐全时任务起得来（本机没网也只是进退避，不应 panic / 不应报错）
        bot.start(
            &TwitchConfig {
                enabled: true,
                channel: "mychannel".to_owned(),
                oauth: "oauth:abc123token".to_owned(),
                nick: "mynick".to_owned(),
            },
            &host,
        )
        .expect("起任务");
        assert!(!bot.status().connected, "没走完 001 + JOIN 不算已连接");
        bot.stop();
        bot.stop();
        assert_eq!(bot.status(), TwitchStatus::default());
    }

    /// 读真 locales 的宿主（与 `AppHost::text` 同一个 `I18n::t`），战绩由测试给定。
    #[derive(Debug)]
    struct LocalesHost {
        i18n: crate::context::I18n,
        rec: super::super::WinrateSummary,
    }

    impl LocalesHost {
        fn new(lang: &str, rec: super::super::WinrateSummary) -> Self {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
            let i18n = crate::context::I18n::read(&dir, lang);
            assert_eq!(i18n.lang(), lang, "夹具：语言");
            Self { i18n, rec }
        }
    }

    impl IntegrationHost for LocalesHost {
        fn deck_vm(&self) -> Option<hm_core::types::DeckVM> {
            None
        }
        fn winrate_summary(&self) -> super::super::WinrateSummary {
            self.rec
        }
        fn in_game(&self) -> bool {
            false
        }
        fn game_has_result(&self) -> bool {
            false
        }
        fn hs_process_running(&self) -> bool {
            true
        }
        fn awaiting_fresh_game_state(&self) -> bool {
            false
        }
        fn text(&self, key: &str, fallback: &str) -> String {
            self.i18n.t(key, fallback).to_owned()
        }
    }

    fn bg_bucket(games: i64, place_sum: i64, top: i64) -> hm_data::matches::record::TodayBgRecord {
        hm_data::matches::record::TodayBgRecord {
            games,
            place_sum,
            top,
        }
    }

    /// 只打了单人战棋：3 局、名次和 10（均 3.3）、前四 2 局（67%）。
    fn bg_only_summary() -> super::super::WinrateSummary {
        super::super::WinrateSummary {
            bg: bg_bucket(3, 10, 2),
            ..super::super::WinrateSummary::default()
        }
    }

    /// IR-H2-04（用户拍板 2026-09-24）：`!wr` 在只打战棋 / 混打时回战棋名次指标，两种语言都走 locales。
    /// 只打战棋 →「今日战棋 n 局 · 均名次 x · 前四 y%」（Duo 前二）；混打 → 胜负照旧只算非战棋、
    /// 后面 ` | ` 接战棋段；一局没打 → 保持「0胜 0负」空态。旧实现三种情况都只回胜负
    /// （只打战棋的一天回「0胜 0负」）。
    #[test]
    fn wr_reply_speaks_battlegrounds_places() {
        use super::super::WinrateSummary;
        use super::wr_reply;
        let reply = |lang: &str, rec: WinrateSummary| wr_reply(&LocalesHost::new(lang, rec));
        let duo_only = WinrateSummary {
            bg_duo: bg_bucket(2, 5, 1),
            ..WinrateSummary::default()
        };
        let both = WinrateSummary {
            bg: bg_bucket(3, 10, 2),
            bg_duo: bg_bucket(1, 2, 1),
            ..WinrateSummary::default()
        };
        let mixed = WinrateSummary {
            w: 3,
            l: 1,
            games: 4,
            bg: bg_bucket(1, 4, 1),
            ..WinrateSummary::default()
        };
        // 混打但非战棋只有平局：胜负段照样在（打过非战棋），不说「今日战棋」
        let tied_and_duo = WinrateSummary {
            games: 1,
            bg_duo: bg_bucket(2, 3, 2),
            ..WinrateSummary::default()
        };
        let cases: [(&str, WinrateSummary, &str); 12] = [
            // ① 只打了战棋
            (
                "zh-CN",
                bg_only_summary(),
                "今日战棋 3 局 · 均名次 3.3 · 前四 67%",
            ),
            (
                "en-US",
                bg_only_summary(),
                "Today BG: 3 games · avg place 3.3 · Top 4 67%",
            ),
            (
                "zh-CN",
                duo_only,
                "今日 Duo 2 局 · 均名次 2.5 · 前二 50%",
            ),
            (
                "en-US",
                duo_only,
                "Today Duo: 2 games · avg place 2.5 · Top 2 50%",
            ),
            (
                "zh-CN",
                both,
                "今日战棋 3 局 · 均名次 3.3 · 前四 67% | Duo 1 局 · 均名次 2.0 · 前二 100%",
            ),
            (
                "en-US",
                both,
                "Today BG: 3 games · avg place 3.3 · Top 4 67% | Duo: 1 game · avg place 2.0 · Top 2 100%",
            ),
            // ② 混打
            (
                "zh-CN",
                mixed,
                "今日战绩：3胜 1负 | 战棋 1 局 · 均名次 4.0 · 前四 100%",
            ),
            (
                "en-US",
                mixed,
                "Today: 3W-1L | BG: 1 game · avg place 4.0 · Top 4 100%",
            ),
            (
                "zh-CN",
                tied_and_duo,
                "今日战绩：0胜 0负 | Duo 2 局 · 均名次 1.5 · 前二 100%",
            ),
            (
                "en-US",
                tied_and_duo,
                "Today: 0W-0L | Duo: 2 games · avg place 1.5 · Top 2 100%",
            ),
            // ③ 一局没打：空态不变
            ("zh-CN", WinrateSummary::default(), "今日战绩：0胜 0负"),
            ("en-US", WinrateSummary::default(), "Today: 0W-0L"),
        ];
        for (lang, rec, want) in cases {
            assert_eq!(reply(lang, rec), want, "{lang} {rec:?}");
        }
        // 只打了一局战棋：英文单数
        let one = WinrateSummary {
            bg: bg_bucket(1, 1, 1),
            ..WinrateSummary::default()
        };
        assert_eq!(
            reply("en-US", one),
            "Today BG: 1 game · avg place 1.0 · Top 4 100%"
        );
        assert_eq!(
            reply("zh-CN", one),
            "今日战棋 1 局 · 均名次 1.0 · 前四 100%"
        );
        // 纯非战棋：与旧回复逐字相同
        let plain = WinrateSummary {
            w: 2,
            l: 5,
            games: 7,
            ..WinrateSummary::default()
        };
        assert_eq!(reply("zh-CN", plain), "今日战绩：2胜 5负");
        assert_eq!(reply("en-US", plain), "Today: 2W-5L");
    }

    /// 命令分发：`!deck` / `!wr` 的回复内容、i18n 回退与 10 s 冷却，
    /// 直接驱动 [`handle_line`]，不需要真的连 Twitch。
    #[tokio::test]
    async fn command_dispatch_and_cooldown() {
        /// 带 locales 的宿主：`twitchBot.test.ts:217` 的 `dict` 等价物。
        #[derive(Debug)]
        struct Localized(StubHost);
        impl IntegrationHost for Localized {
            fn deck_vm(&self) -> Option<hm_core::types::DeckVM> {
                self.0.deck_vm()
            }
            fn winrate_summary(&self) -> super::super::WinrateSummary {
                self.0.winrate_summary()
            }
            fn in_game(&self) -> bool {
                self.0.in_game()
            }
            fn game_has_result(&self) -> bool {
                self.0.game_has_result()
            }
            fn hs_process_running(&self) -> bool {
                self.0.hs_process_running()
            }
            fn awaiting_fresh_game_state(&self) -> bool {
                self.0.awaiting_fresh_game_state()
            }
            fn text(&self, key: &str, fallback: &str) -> String {
                match key {
                    "twitch.reply.noDeck" => "暂无卡组".to_owned(),
                    "twitch.reply.record" => "今日战绩：{w}胜 {l}负".to_owned(),
                    _ => fallback.to_owned(),
                }
            }
        }

        /// session 的局部状态，避免每次调用抄一遍九个参数。
        struct Session {
            cfg: NormalizedConfig,
            host: Arc<dyn IntegrationHost>,
            status: watch::Sender<TwitchStatus>,
            writer: IrcWriter<Vec<u8>>,
            authed: bool,
            connected: bool,
            last_deck: Option<Instant>,
            last_wr: Option<Instant>,
        }

        impl Session {
            async fn feed(&mut self, line: &str) -> Result<(), SessionExit> {
                handle_line(
                    line,
                    &self.cfg,
                    &self.host,
                    &self.status,
                    &mut self.writer,
                    &mut self.authed,
                    &mut self.connected,
                    &mut self.last_deck,
                    &mut self.last_wr,
                )
                .await
            }

            fn drain(&mut self) -> String {
                let out = String::from_utf8_lossy(&self.writer.inner).into_owned();
                self.writer.inner.clear();
                out
            }
        }

        let (status, _rx) = watch::channel(TwitchStatus::default());
        let mut s = Session {
            cfg: NormalizedConfig {
                channel: "mychannel".to_owned(),
                oauth: "oauth:abc123token".to_owned(),
                nick: "mynick".to_owned(),
            },
            host: Arc::new(Localized(StubHost::with_deck())),
            status,
            writer: IrcWriter { inner: Vec::new() },
            authed: false,
            connected: false,
            last_deck: None,
            last_wr: None,
        };

        // 001 / JOIN 之前不许说话
        s.feed(":v!v@v PRIVMSG #mychannel :!deck")
            .await
            .expect("未连接时静默忽略");
        assert!(s.drain().is_empty(), "001/JOIN 之前不许说话");

        s.feed(":tmi.twitch.tv 001 mynick :Welcome, GLHF!")
            .await
            .expect("001");
        assert!(!s.connected, "只有 001 还不算可用");
        s.feed(":mynick!mynick@mynick.tmi.twitch.tv JOIN #mychannel")
            .await
            .expect("JOIN");
        assert!(s.connected);
        assert!(s.status.borrow().connected);

        // 别人的 JOIN 不能让我们误判已入房
        s.connected = false;
        s.feed(":someone!x@x JOIN #mychannel").await.expect("他人");
        assert!(!s.connected);
        s.feed(":mynick!mynick@mynick.tmi.twitch.tv JOIN #other")
            .await
            .expect("别的频道");
        assert!(!s.connected);
        s.feed(":mynick!mynick@mynick.tmi.twitch.tv JOIN #mychannel")
            .await
            .expect("目标频道");
        assert!(s.connected);
        s.drain();

        // PING → PONG（原样回 token）
        s.feed("PING :tmi.twitch.tv").await.expect("pong");
        assert_eq!(s.drain(), "PONG :tmi.twitch.tv\r\n");

        // !deck → 卡组名 | 卡组码；!wr → locales 文案
        s.feed(":v!v@v PRIVMSG #mychannel :!deck")
            .await
            .expect("deck");
        s.feed(":v!v@v PRIVMSG #mychannel :!wr").await.expect("wr");
        let out = s.drain();
        assert!(
            out.contains("PRIVMSG #mychannel :测试卡组 | AAECAQcGkAI=\r\n"),
            "实际：{out}"
        );
        assert!(
            out.contains("PRIVMSG #mychannel :今日战绩：3胜 1负\r\n"),
            "实际：{out}"
        );

        // 10 s 冷却内再问一次不回
        s.feed(":v!v@v PRIVMSG #mychannel :!deck")
            .await
            .expect("冷却");
        assert!(s.drain().is_empty(), "每命令 10 s 冷却");

        // IR-H2-04 接线：只打了战棋的一天，`!wr` 经 `wr_reply` 回战棋名次（不再是「0胜 0负」）
        s.host = Arc::new(LocalesHost::new("zh-CN", bg_only_summary()));
        s.last_wr = None;
        s.feed(":v!v@v PRIVMSG #mychannel :!wr").await.expect("wr");
        let out = s.drain();
        assert!(
            out.contains("PRIVMSG #mychannel :今日战棋 3 局 · 均名次 3.3 · 前四 67%\r\n"),
            "实际：{out}"
        );

        // 登录失败：原文透出并结束 session
        let exit = s
            .feed(":tmi.twitch.tv NOTICE * :Login authentication failed")
            .await
            .expect_err("登录失败必须结束 session");
        assert_eq!(exit, SessionExit::AuthFailed);
        let st = s.status.borrow().clone();
        assert!(!st.connected);
        assert_eq!(
            st.auth_error.as_deref(),
            Some("Login authentication failed")
        );
    }

    /// 常量口径守卫（`twitchBot.test.ts` 的 `assert.equal(TWITCH_*, …)`）。
    #[test]
    fn constants_match_ts() {
        assert_eq!(TWITCH_TLS_TIMEOUT_MS, 10_000);
        assert_eq!(TWITCH_LOGIN_TIMEOUT_MS, 15_000);
        assert_eq!(TWITCH_PING_INTERVAL_MS, 3 * 60_000);
        assert_eq!(TWITCH_IDLE_TIMEOUT_MS, 6 * 60_000);
        assert_eq!(MAX_IRC_BUF, 64 * 1024);
        assert_eq!(MAX_PRIVMSG_LEN, 400);
    }
}
