//! 「跟随系统」代理的**纯逻辑**（IR2-D-02）：Windows 上按 WinHTTP 解析 PAC / WPAD、按请求地址取代理，
//! 仍保留注册表固定代理（`ProxyServer` + `ProxyOverride`）这条路径。
//!
//! 这里一行 IO / FFI 都没有（本 crate `deny(unsafe_code)`），全部可在 Linux 上单测：
//!
//! | 输入 | 纯函数 |
//! | --- | --- |
//! | PAC 结果串（`PROXY a:80; SOCKS b:1080; DIRECT`，或 WinHTTP 规整后的 `a:80;b:80`） | [`parse_pac_result`] → [`choose_pac_entry`] |
//! | WinHTTP `WINHTTP_PROXY_INFO` 的投影 | [`AutoProxyAnswer::choice_for`] |
//! | 固定代理串（`h:p`，或分协议的 `http=a:80;https=b:443;socks=c:1080`） | [`FixedProxyRules`] |
//! | 绕过列表（`<local>;*.corp.example;10.*;192.168.0.0/16`） | [`BypassRules`] |
//! | 本机回环 / 链路本地（恒直连） | [`is_implicit_bypass`] |
//! | 三种来源的优先级 | [`SystemProxyPlan`] |
//! | 自动来源（WPAD / PAC）失败后的退避 | [`AutoProxyBackoff`] |
//!
//! WinHTTP 调用、按「scheme + host」的结果缓存与后台解析线程在 hm-app `system_proxy`
//! （FFI 只在 `cfg(windows)`）。
//!
//! # 优先级（Windows / Chromium 口径）
//!
//! 「Internet 选项 → 局域网设置」里三项可以同时勾：
//!
//! 1. **自动检测设置（WPAD）**：DHCP → DNS `wpad` 找脚本；
//! 2. **使用自动配置脚本（PAC）**：`AutoConfigURL`；
//! 3. **为 LAN 使用代理服务器（固定代理）**：`ProxyServer`，按 `ProxyOverride` 绕过；
//! 4. 都没有 → 直连。
//!
//! 自动来源（1、2，WPAD 在前）只要有一个成功，就以脚本对**这个地址**给出的结果为准——结果是 `DIRECT`
//! 也直连，不再看固定代理；只有自动来源**全部失败**（探测不到 / 下载不了 / 脚本出错）才回落 3。
//! 这与 Chromium 一致（`ConfiguredProxyResolutionService` 初始化自动配置失败时清掉自动设置、改用手动规则；
//! WinINet 同理）。本机地址（`localhost`、回环、链路本地）不问 PAC、一律直连（Chromium 的隐式绕过规则）。
//!
//! reqwest 一次只用一个代理，没有 Chromium 那种「这一个连不上就试下一个」的故障转移：PAC 给出多项时
//! 取第一项能用的（`DIRECT` 也算一项）。

use std::net::{IpAddr, Ipv6Addr};

use url::Url;

/* ───────────────────────── 代理服务器 ───────────────────────── */

/// 代理服务器自己说的协议（reqwest 能用的四种）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyProtocol {
    /// HTTP 代理（`https://` 目标走 CONNECT 隧道）。
    Http,
    /// 到代理本身走 TLS 的 HTTP 代理（PAC `HTTPS`）。
    Https,
    /// SOCKS4（PAC `SOCKS` / `SOCKS4`、IE `socks=`）。
    Socks4,
    /// SOCKS5（PAC `SOCKS5`）。
    Socks5,
}

impl ProxyProtocol {
    /// 没写端口时的缺省端口（Chromium `ProxyServer` 口径：HTTP 80、HTTPS 443、SOCKS 1080）。
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Http => 80,
            Self::Https => 443,
            Self::Socks4 | Self::Socks5 => 1080,
        }
    }

    /// 交给 reqwest 的代理 URL 协议名。SOCKS5 写成 `socks5h`：由代理端解析域名，与 Chromium 及
    /// 手动代理的 [`super::policy::reqwest_proxy_url`] 同口径（内网 DNS 解析不了外网域名时本地解析直接失败）。
    #[must_use]
    pub const fn reqwest_scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks4 => "socks4",
            Self::Socks5 => "socks5h",
        }
    }

    /// PAC 口径的关键字（日志 / 诊断）。
    const fn pac_keyword(self) -> &'static str {
        match self {
            Self::Http => "PROXY",
            Self::Https => "HTTPS",
            Self::Socks4 => "SOCKS4",
            Self::Socks5 => "SOCKS5",
        }
    }

    /// `scheme://` 前缀 → 协议；不认识的协议 → `None`。
    fn from_url_scheme(scheme: &str) -> Option<Self> {
        match scheme.to_ascii_lowercase().as_str() {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            "socks" | "socks4" | "socks4a" => Some(Self::Socks4),
            "socks5" | "socks5h" => Some(Self::Socks5),
            _ => None,
        }
    }
}

/// 一个代理服务器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyServer {
    /// 代理协议。
    pub protocol: ProxyProtocol,
    /// 主机名（小写）；IPv6 字面量带方括号。
    pub host: String,
    /// 端口（已按协议补缺省）。
    pub port: u16,
}

impl ProxyServer {
    /// 交给 reqwest 的代理 URL（`reqwest::Proxy::custom` 回调的返回值）。
    #[must_use]
    pub fn reqwest_url(&self) -> String {
        format!(
            "{}://{}:{}",
            self.protocol.reqwest_scheme(),
            self.host,
            self.port
        )
    }
}

/// 解析一个代理服务器记号：`host`、`host:port`、`[v6]:port`、`scheme://host[:port][/]`。
///
/// `default` 是没写协议时用的协议。空主机、坏端口（非数字 / 0 / 超范围）、未知协议、主机含非法字符、
/// 未加方括号的 IPv6 → `None`。
fn parse_server_token(token: &str, default: ProxyProtocol) -> Option<ProxyServer> {
    let token = token.trim();
    let (protocol, rest) = match token.split_once("://") {
        Some((scheme, rest)) => (ProxyProtocol::from_url_scheme(scheme)?, rest),
        None => (default, token),
    };
    let (host, port) = split_host_port(rest.trim_end_matches('/'))?;
    if !valid_proxy_host(host) {
        return None;
    }
    Some(ProxyServer {
        protocol,
        host: host.to_ascii_lowercase(),
        port: port.unwrap_or_else(|| protocol.default_port()),
    })
}

/// `host[:port]` / `[v6][:port]` → `(host, port)`；主机原样（IPv6 带方括号）。
fn split_host_port(s: &str) -> Option<(&str, Option<u16>)> {
    if s.is_empty() {
        return None;
    }
    if let Some(after) = s.strip_prefix('[') {
        let close = after.find(']')?;
        let host = &s[..close + 2];
        let port = match &after[close + 1..] {
            "" => None,
            tail => Some(parse_port(tail.strip_prefix(':')?)?),
        };
        return Some((host, port));
    }
    match s.rsplit_once(':') {
        // 未加方括号的 IPv6（`::1:8080` 分不清端口）不收
        Some((host, _)) if host.contains(':') => None,
        Some((host, port)) => Some((host, Some(parse_port(port)?))),
        None => Some((s, None)),
    }
}

/// 端口：纯数字、1..=65535。
fn parse_port(s: &str) -> Option<u16> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u16>().ok().filter(|port| *port != 0)
}

/// 代理主机名只收域名字符（字母数字 `-` `.` `_`）或带方括号的 IPv6 字面量。
fn valid_proxy_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().is_ok();
    }
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

/* ───────────────────────── PAC 结果串 ───────────────────────── */

/// PAC 结果串里的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacEntry {
    /// `DIRECT`。
    Direct,
    /// 一个代理；`only_for` 是 WinHTTP `<scheme>=` 前缀限定的请求协议（`http` / `https`），`None` = 不限。
    Proxy {
        /// 代理服务器。
        server: ProxyServer,
        /// 只对这个请求协议生效。
        only_for: Option<String>,
    },
    /// 认不出的一项（原文），挑代理时跳过。
    Invalid(String),
}

/// 解析 PAC `FindProxyForURL` 的结果串，按原顺序给出每一项。
///
/// 两种写法都认：
/// - PAC 原文：`PROXY a:80; HTTPS b:443; SOCKS c:1080; SOCKS5 d:1080; DIRECT`（关键字不分大小写，
///   `;` 分项、空白随意；Firefox 扩展的 `HTTP` 同 `PROXY`；`SOCKS` = SOCKS4）；
/// - WinHTTP 规整后的 `WINHTTP_PROXY_INFO.lpszProxy`：`a:80;b:80` 或空白分隔，单项可带
///   `<scheme>=` 与 `<scheme>://` 前缀（MSDN：`([<scheme>=][<scheme>"://"]<server>[":"<port>])`；
///   实际上 WinHTTP 会剥掉非 HTTP 项、遇到 `DIRECT` 截断，见 Chromium `ProxyResolverWinHttp`）。
///
/// 关键字后缺主机、端口非法、协议不认识的项记成 [`PacEntry::Invalid`]，不会让整串作废。
#[must_use]
pub fn parse_pac_result(raw: &str) -> Vec<PacEntry> {
    let mut out = Vec::new();
    for segment in raw.split(';') {
        let mut words = segment.split_whitespace().peekable();
        while let Some(word) = words.next() {
            let protocol = match word.to_ascii_uppercase().as_str() {
                "DIRECT" => {
                    out.push(PacEntry::Direct);
                    continue;
                }
                "PROXY" | "HTTP" => Some(ProxyProtocol::Http),
                "HTTPS" => Some(ProxyProtocol::Https),
                "SOCKS" | "SOCKS4" => Some(ProxyProtocol::Socks4),
                "SOCKS5" => Some(ProxyProtocol::Socks5),
                _ => None,
            };
            let entry = match protocol {
                // 关键字写法：后面必须紧跟一个不带协议前缀的 `host[:port]`
                Some(protocol) => match words.next() {
                    Some(target) => keyword_entry(word, target, protocol),
                    None => PacEntry::Invalid(word.to_string()),
                },
                // 不认识的关键字（纯字母、同一项里后面还跟着参数，如 `FOO x:1`）：PAC 的非法项，
                // 连同参数一起跳过——不能把「FOO」当成一台叫 foo 的代理
                None if looks_like_keyword(word) && words.peek().is_some() => {
                    let arg = words.next().unwrap_or_default();
                    PacEntry::Invalid(format!("{word} {arg}"))
                }
                None => bare_entry(word),
            };
            out.push(entry);
        }
    }
    out
}

/// 纯字母的记号：PAC 关键字的样子（WinHTTP 规整后的代理项带端口，不会是纯字母）。
fn looks_like_keyword(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_alphabetic())
}

/// `PROXY host:port` 这类关键字项。
fn keyword_entry(keyword: &str, target: &str, protocol: ProxyProtocol) -> PacEntry {
    let server = if target.contains("://") || target.contains('=') {
        None
    } else {
        parse_server_token(target, protocol)
    };
    match server {
        Some(server) => PacEntry::Proxy {
            server,
            only_for: None,
        },
        None => PacEntry::Invalid(format!("{keyword} {target}")),
    }
}

/// WinHTTP 规整后的裸项：`[<scheme>=][<scheme>://]<server>[:<port>]`。
fn bare_entry(word: &str) -> PacEntry {
    let (only_for, token, default) = match word.split_once('=') {
        Some((scheme, rest)) => {
            let scheme = scheme.to_ascii_lowercase();
            if scheme == "http" || scheme == "https" {
                (Some(scheme), rest, ProxyProtocol::Http)
            } else if scheme == "socks" {
                (None, rest, ProxyProtocol::Socks4)
            } else {
                // `ftp=` 等：reqwest 不发这种请求
                return PacEntry::Invalid(word.to_string());
            }
        }
        None => (None, word, ProxyProtocol::Http),
    };
    match parse_server_token(token, default) {
        Some(server) => PacEntry::Proxy { server, only_for },
        None => PacEntry::Invalid(word.to_string()),
    }
}

/// 这一次请求怎么走。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyChoice {
    /// 直连。
    Direct,
    /// 经这个代理。
    Proxy(ProxyServer),
}

impl ProxyChoice {
    /// 交给 reqwest 的代理 URL；直连为 `None`。
    #[must_use]
    pub fn reqwest_url(&self) -> Option<String> {
        match self {
            Self::Direct => None,
            Self::Proxy(server) => Some(server.reqwest_url()),
        }
    }

    /// 日志 / 诊断用的 PAC 口径写法：`DIRECT`、`PROXY h:80`、`SOCKS5 h:1080`。
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Direct => "DIRECT".to_string(),
            Self::Proxy(server) => format!(
                "{} {}:{}",
                server.protocol.pac_keyword(),
                server.host,
                server.port
            ),
        }
    }
}

/// 按请求协议从 PAC 结果里挑第一项能用的：`DIRECT` → 直连；代理项（`only_for` 不符的跳过）→ 该代理；
/// 非法项跳过。一项都挑不出（空串 / 全非法）→ 直连（Chromium：PAC 结果全部解析失败按 `DIRECT`）。
#[must_use]
pub fn choose_pac_entry(entries: &[PacEntry], url_scheme: &str) -> ProxyChoice {
    for entry in entries {
        match entry {
            PacEntry::Direct => return ProxyChoice::Direct,
            PacEntry::Proxy { server, only_for } => {
                if only_for
                    .as_deref()
                    .is_none_or(|scheme| scheme.eq_ignore_ascii_case(url_scheme))
                {
                    return ProxyChoice::Proxy(server.clone());
                }
            }
            PacEntry::Invalid(_) => {}
        }
    }
    ProxyChoice::Direct
}

/* ───────────────────────── 固定代理（ProxyServer） ───────────────────────── */

/// 注册表 / IE 设置里的固定代理（`ProxyServer`）。
///
/// 两种写法（Chromium `ProxyConfig::ProxyRules::ParseFromString` 口径）：
/// - 不含 `=`：一个代理管全部协议，如 `127.0.0.1:7890`、`socks5://10.0.0.1:1080`；
/// - 分协议：`http=a:80;https=b:443;ftp=c:21;socks=d:1080`。`https=` 指「https 目标用哪个代理」，代理本身
///   仍按 HTTP 说话（CONNECT）；`socks=` 缺省按 SOCKS4（IE 的 SOCKS 只有 v4），且是 http / https 都没写时的兜底。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixedProxyRules {
    single: Option<ProxyServer>,
    http: Option<ProxyServer>,
    https: Option<ProxyServer>,
    socks: Option<ProxyServer>,
}

impl FixedProxyRules {
    /// 解析 `ProxyServer` 串；解析不了的项丢掉（整串都不行就是空规则 = 不用固定代理）。
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let raw = raw.trim();
        let mut rules = Self::default();
        if raw.is_empty() {
            return rules;
        }
        if !raw.contains('=') {
            rules.single = raw
                .split([';', ' ', '\t'])
                .filter(|token| !token.trim().is_empty())
                .find_map(|token| parse_server_token(token, ProxyProtocol::Http));
            return rules;
        }
        for part in raw.split(';') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let default = if key == "socks" {
                ProxyProtocol::Socks4
            } else {
                ProxyProtocol::Http
            };
            let slot = match key.as_str() {
                "http" => &mut rules.http,
                "https" => &mut rules.https,
                "socks" => &mut rules.socks,
                _ => continue,
            };
            if slot.is_none() {
                *slot = parse_server_token(value, default);
            }
        }
        rules
    }

    /// 一个固定代理都没有。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.single.is_none() && self.http.is_none() && self.https.is_none() && self.socks.is_none()
    }

    /// 这个协议的请求用哪个固定代理：单一代理管全部；分协议时按 `http=` / `https=`，没写就用 `socks=`；
    /// 都没有 → `None`（直连）。
    #[must_use]
    pub fn for_scheme(&self, url_scheme: &str) -> Option<&ProxyServer> {
        if let Some(single) = &self.single {
            return Some(single);
        }
        let specific = if url_scheme.eq_ignore_ascii_case("http") {
            self.http.as_ref()
        } else if url_scheme.eq_ignore_ascii_case("https") {
            self.https.as_ref()
        } else {
            None
        };
        specific.or(self.socks.as_ref())
    }

    /// 日志 / 诊断摘要：`http://h:p`，或 `http=…,https=…,socks=…`；空规则为空串。
    #[must_use]
    pub fn summary(&self) -> String {
        if let Some(single) = &self.single {
            return single.reqwest_url();
        }
        [
            ("http", &self.http),
            ("https", &self.https),
            ("socks", &self.socks),
        ]
        .iter()
        .filter_map(|(name, server)| {
            server
                .as_ref()
                .map(|server| format!("{name}={}", server.reqwest_url()))
        })
        .collect::<Vec<_>>()
        .join(",")
    }
}

/* ───────────────────────── 绕过列表（ProxyOverride） ───────────────────────── */

/// 固定代理的绕过列表（`ProxyOverride` / `WINHTTP_PROXY_INFO.lpszProxyBypass`）。
///
/// 规则（WinINet / Chromium `ProxyBypassRules` 缺省口径）：
/// - `;`、`,`、空白分项，不分大小写；
/// - `<local>`：不含点的主机名（不含 IP 字面量）；`<-loopback>` 等其它 `<…>` 忽略——本机地址恒直连，
///   见 [`is_implicit_bypass`]；
/// - 通配 `*`（任意串，含点）/ `?`（一个字符）；不带通配的只精确匹配（`example.com` 不含 `www.example.com`）；
///   开头的 `.` 等同 `*.`；
/// - 可带 `scheme://` 前缀与 `:port` 后缀（只对该协议 / 端口生效），`10.*` 这类 IP 前缀按通配匹配；
/// - CIDR：`192.168.0.0/16`、`fd00::/8`。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BypassRules {
    local: bool,
    rules: Vec<BypassRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BypassRule {
    Host {
        scheme: Option<String>,
        pattern: String,
        port: Option<u16>,
    },
    Cidr {
        net: IpAddr,
        prefix: u8,
    },
}

impl BypassRules {
    /// 解析绕过列表；认不出的项丢掉。
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let mut out = Self::default();
        for item in raw
            .split([';', ',', ' ', '\t', '\r', '\n'])
            .filter(|item| !item.is_empty())
        {
            let item = item.to_ascii_lowercase();
            if item == "<local>" {
                out.local = true;
                continue;
            }
            if item.starts_with('<') {
                continue;
            }
            if let Some(rule) = parse_bypass_rule(&item) {
                out.rules.push(rule);
            }
        }
        out
    }

    /// 一条规则都没有。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.local && self.rules.is_empty()
    }

    /// 这个请求目标是否绕过代理。`host` 可带 IPv6 方括号；`port` 缺省时按协议缺省端口比。
    #[must_use]
    pub fn matches(&self, url_scheme: &str, host: &str, port: Option<u16>) -> bool {
        let host = normalize_host(host);
        let ip = host.parse::<IpAddr>().ok();
        if self.local && ip.is_none() && !host.contains('.') {
            return true;
        }
        let effective_port = port.or_else(|| default_port_for_url_scheme(url_scheme));
        self.rules.iter().any(|rule| match rule {
            BypassRule::Host {
                scheme,
                pattern,
                port: rule_port,
            } => {
                scheme
                    .as_deref()
                    .is_none_or(|s| s.eq_ignore_ascii_case(url_scheme))
                    && rule_port.is_none_or(|p| Some(p) == effective_port)
                    && glob_match(pattern, &host)
            }
            BypassRule::Cidr { net, prefix } => ip.is_some_and(|ip| ip_in_net(ip, *net, *prefix)),
        })
    }
}

/// 一条（已小写的）绕过规则。
fn parse_bypass_rule(item: &str) -> Option<BypassRule> {
    let (scheme, rest) = match item.split_once("://") {
        Some((scheme, rest)) => (Some(scheme.to_string()), rest),
        None => (None, item),
    };
    if let Some((addr, len)) = rest.split_once('/') {
        let addr = addr.trim_start_matches('[').trim_end_matches(']');
        let net = addr.parse::<IpAddr>().ok()?;
        let prefix = len.parse::<u8>().ok()?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        return (prefix <= max).then_some(BypassRule::Cidr { net, prefix });
    }
    let (host, port) = if rest.starts_with('[') {
        split_host_port(rest)?
    } else {
        match rest.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => (host, Some(parse_port(port)?)),
            // 没有端口，或是不带方括号的 IPv6 通配（`fe80::*`）
            _ => (rest, None),
        }
    };
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    let pattern = match host.strip_prefix('.') {
        Some(suffix) => format!("*.{suffix}"),
        None => host.to_string(),
    };
    if pattern.is_empty() {
        return None;
    }
    Some(BypassRule::Host {
        scheme,
        pattern,
        port,
    })
}

/// 小写、去 IPv6 方括号、去 FQDN 结尾的点。
fn normalize_host(host: &str) -> String {
    let host = host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn default_port_for_url_scheme(url_scheme: &str) -> Option<u16> {
    if url_scheme.eq_ignore_ascii_case("http") {
        Some(80)
    } else if url_scheme.eq_ignore_ascii_case("https") {
        Some(443)
    } else {
        None
    }
}

/// `*` / `?` 通配匹配（两边都已小写）。
fn glob_match(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0_usize, 0_usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((star_pi, star_ti)) = star {
            pi = star_pi + 1;
            ti = star_ti + 1;
            star = Some((star_pi, star_ti + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|b| *b == b'*')
}

fn ip_in_net(ip: IpAddr, net: IpAddr, prefix: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(ip), IpAddr::V4(net)) => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(prefix))
            };
            (u32::from(ip) & mask) == (u32::from(net) & mask)
        }
        (IpAddr::V6(ip), IpAddr::V6(net)) => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(prefix))
            };
            (u128::from(ip) & mask) == (u128::from(net) & mask)
        }
        _ => false,
    }
}

/// 本机地址恒直连、不问 PAC（Chromium 隐式绕过规则）：`localhost` 与 `*.localhost`、IPv4 回环
/// `127.0.0.0/8` 与链路本地 `169.254.0.0/16`、IPv6 `::1` 与 `fe80::/10`（含 IPv4 映射形式）。
#[must_use]
pub fn is_implicit_bypass(host: &str) -> bool {
    let host = normalize_host(host);
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_loopback() || v4.is_link_local(),
        Ok(IpAddr::V6(v6)) => {
            v6.is_loopback()
                || v6.is_unicast_link_local()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_link_local())
        }
        Err(_) => false,
    }
}

/* ───────────────────────── 请求目标 / WinHTTP 答复 ───────────────────────── */

/// 请求目标：`reqwest::Proxy::custom` 回调拿到的 `scheme://host[:port]`（reqwest 只给这三段，不带路径）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyTarget {
    /// 小写协议（`http` / `https`）。
    pub scheme: String,
    /// 小写主机；IPv6 带方括号（`url::Url::host_str` 口径）。
    pub host: String,
    /// 显式端口。
    pub port: Option<u16>,
}

impl ProxyTarget {
    /// 小写化构造。
    #[must_use]
    pub fn new(scheme: &str, host: &str, port: Option<u16>) -> Self {
        Self {
            scheme: scheme.to_ascii_lowercase(),
            host: host.to_ascii_lowercase(),
            port,
        }
    }

    /// 结果缓存键：`scheme://host[:port]`。
    #[must_use]
    pub fn cache_key(&self) -> String {
        match self.port {
            Some(port) => format!("{}://{}:{port}", self.scheme, self.host),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }

    /// 交给 `WinHttpGetProxyForUrl` 的地址：`scheme://host[:port]/`。
    #[must_use]
    pub fn query_url(&self) -> String {
        format!("{}/", self.cache_key())
    }
}

/// `WinHttpGetProxyForUrl` 的答复（`WINHTTP_PROXY_INFO` 的纯数据投影）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutoProxyAnswer {
    /// `dwAccessType == WINHTTP_ACCESS_TYPE_NO_PROXY`：脚本对这个地址给的第一项就是 `DIRECT`。
    pub direct: bool,
    /// `lpszProxy`：代理列表（WinHTTP 规整过的 `a:80;b:80`，见 [`parse_pac_result`]）。
    pub proxy: Option<String>,
    /// `lpszProxyBypass`：绕过列表（PAC 路径一般为空）。
    pub bypass: Option<String>,
}

impl AutoProxyAnswer {
    /// 这个答复对 `target` 意味着什么：直连标志 → 直连；命中答复自带的绕过表 → 直连；否则按
    /// [`choose_pac_entry`] 取代理列表的第一项能用的（没有代理串 = 直连）。
    #[must_use]
    pub fn choice_for(&self, target: &ProxyTarget) -> ProxyChoice {
        let bypassed = self.bypass.as_deref().is_some_and(|bypass| {
            BypassRules::parse(bypass).matches(&target.scheme, &target.host, target.port)
        });
        if self.direct || bypassed {
            return ProxyChoice::Direct;
        }
        choose_pac_entry(
            &parse_pac_result(self.proxy.as_deref().unwrap_or("")),
            &target.scheme,
        )
    }
}

/* ───────────────────────── 来源与优先级 ───────────────────────── */

/// 当前用户的 IE / WinINet 代理设置（`WinHttpGetIEProxyConfigForCurrentUser` 的纯数据投影）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IeProxyConfig {
    /// 「自动检测设置」（WPAD）。
    pub auto_detect: bool,
    /// 「使用设置脚本」的地址（`AutoConfigURL`）。
    pub auto_config_url: Option<String>,
    /// 「使用代理服务器」的 `ProxyServer` 串（没勾时 WinHTTP 给空）。
    pub proxy: Option<String>,
    /// `ProxyOverride`（绕过列表）。
    pub proxy_bypass: Option<String>,
}

/// 自动来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoProxySource {
    /// 自动检测（WPAD：DHCP → DNS `wpad`）。
    Wpad,
    /// 设置脚本（PAC 地址）。
    Pac(String),
}

/// 「跟随系统」这一次由谁决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemProxyRoute {
    /// 自动检测到的脚本（WPAD）。
    Wpad,
    /// 设置脚本（PAC 地址）。
    Pac,
    /// 固定代理规则（含命中绕过表而直连）。
    Fixed,
    /// 没有任何可用来源 → 直连。
    Direct,
}

impl SystemProxyRoute {
    /// 诊断口径的短名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wpad => "wpad",
            Self::Pac => "pac",
            Self::Fixed => "fixed",
            Self::Direct => "direct",
        }
    }
}

/// 「跟随系统」的解析计划：从 IE 设置得出，按 [模块头](self) 的优先级用。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemProxyPlan {
    /// 勾了「自动检测设置」。
    pub auto_detect: bool,
    /// 设置脚本地址。
    pub pac_url: Option<String>,
    /// 固定代理。
    pub fixed: FixedProxyRules,
    /// 固定代理的绕过列表。
    pub bypass: BypassRules,
}

impl SystemProxyPlan {
    /// 从 IE 设置得出计划（空白的脚本地址当没有）。
    #[must_use]
    pub fn from_ie(config: &IeProxyConfig) -> Self {
        Self {
            auto_detect: config.auto_detect,
            pac_url: config
                .auto_config_url
                .as_deref()
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_string),
            fixed: FixedProxyRules::parse(config.proxy.as_deref().unwrap_or("")),
            bypass: BypassRules::parse(config.proxy_bypass.as_deref().unwrap_or("")),
        }
    }

    /// 有自动来源（WPAD 或 PAC）。
    #[must_use]
    pub fn has_auto(&self) -> bool {
        self.auto_detect || self.pac_url.is_some()
    }

    /// 自动来源的尝试顺序：WPAD 在前、PAC 地址在后（WinHTTP 两个标志同给时也是这个顺序）。
    #[must_use]
    pub fn auto_sources(&self) -> Vec<AutoProxySource> {
        let mut out = Vec::new();
        if self.auto_detect {
            out.push(AutoProxySource::Wpad);
        }
        if let Some(url) = &self.pac_url {
            out.push(AutoProxySource::Pac(url.clone()));
        }
        out
    }

    /// 不问自动来源时（没有 / 全部失败 / 都在退避）的去向：有固定代理 → 命中绕过表直连、否则按协议取
    /// 固定代理（该协议没配也直连）；没有固定代理 → 直连。
    #[must_use]
    pub fn fallback(&self, target: &ProxyTarget) -> (SystemProxyRoute, ProxyChoice) {
        if self.fixed.is_empty() {
            return (SystemProxyRoute::Direct, ProxyChoice::Direct);
        }
        if self
            .bypass
            .matches(&target.scheme, &target.host, target.port)
        {
            return (SystemProxyRoute::Fixed, ProxyChoice::Direct);
        }
        match self.fixed.for_scheme(&target.scheme) {
            Some(server) => (SystemProxyRoute::Fixed, ProxyChoice::Proxy(server.clone())),
            None => (SystemProxyRoute::Fixed, ProxyChoice::Direct),
        }
    }

    /// 日志 / 诊断摘要：`wpad+pac(http://pac.corp/proxy.pac)+fixed(http://10.0.0.1:8080)`，一项都没有为
    /// `direct`。PAC 地址经 [`redact_pac_url`]。
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.auto_detect {
            parts.push("wpad".to_string());
        }
        if let Some(url) = &self.pac_url {
            parts.push(format!("pac({})", redact_pac_url(url)));
        }
        if !self.fixed.is_empty() {
            parts.push(format!("fixed({})", self.fixed.summary()));
        }
        if parts.is_empty() {
            "direct".to_string()
        } else {
            parts.join("+")
        }
    }
}

/// 日志 / 诊断里的 PAC 地址：去掉账号口令、查询串与片段（有的 PAC 地址带令牌）。解析不了记 `<invalid>`。
#[must_use]
pub fn redact_pac_url(raw: &str) -> String {
    match Url::parse(raw.trim()) {
        Ok(mut url) => {
            // 没有主机的地址（file:）设不了用户名，忽略即可——它本来也没有
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        }
        Err(_) => "<invalid>".to_string(),
    }
}

/// reqwest 系统代理匹配器先认的代理环境变量（hyper-util `Matcher::from_system`）。
pub const PROXY_ENV_VARS: [&str; 6] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];

/// 进程环境里设了代理变量（[`PROXY_ENV_VARS`] 任一非空）。这时「跟随系统」沿用 reqwest 的环境变量口径、
/// 不走 WinHTTP——与改造前一致（`NO_PROXY` 单独设不算）。`get` 注入读环境变量的函数，便于单测。
#[must_use]
pub fn env_proxy_configured(get: impl Fn(&str) -> Option<String>) -> bool {
    PROXY_ENV_VARS
        .iter()
        .any(|name| get(name).is_some_and(|value| !value.trim().is_empty()))
}

/* ───────────────────────── 失败退避 ───────────────────────── */

/// 自动来源第一次失败后的重试间隔（之后翻倍）。
pub const AUTO_PROXY_RETRY_BASE_MS: i64 = 30_000;
/// 重试间隔上限。
pub const AUTO_PROXY_RETRY_MAX_MS: i64 = 15 * 60_000;

/// 连续失败 `failures` 次后的重试间隔：30 s → 60 s → 2 min → … 封顶 15 min。
#[must_use]
pub fn auto_proxy_retry_delay_ms(failures: u32) -> i64 {
    let delay = crate::backoff::doubling_ms(
        AUTO_PROXY_RETRY_BASE_MS.unsigned_abs(),
        failures,
        AUTO_PROXY_RETRY_MAX_MS.unsigned_abs(),
    );
    i64::try_from(delay).unwrap_or(AUTO_PROXY_RETRY_MAX_MS)
}

/// 一个自动来源（WPAD 或 PAC）的失败退避：退避期内不再调 WinHTTP，直接按回落口径走。
/// 时刻用调用方的单调毫秒（hm-app 以解析器创建时刻为零点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AutoProxyBackoff {
    /// 连续失败次数（成功清零）。
    pub failures: u32,
    /// 这一时刻之前不再尝试。
    pub retry_at_ms: i64,
    /// 最近一次失败的 WinHTTP 错误码。
    pub last_error: Option<u32>,
}

impl AutoProxyBackoff {
    /// 此刻是否还在退避期内。
    #[must_use]
    pub fn blocked(&self, now_ms: i64) -> bool {
        self.failures > 0 && now_ms < self.retry_at_ms
    }

    /// 记一次失败，返回这次的退避时长（毫秒）。
    pub fn record_failure(&mut self, now_ms: i64, code: u32) -> i64 {
        self.failures = self.failures.saturating_add(1);
        let delay = auto_proxy_retry_delay_ms(self.failures);
        self.retry_at_ms = now_ms.saturating_add(delay);
        self.last_error = Some(code);
        delay
    }

    /// 记一次成功：清零。
    pub fn record_success(&mut self) {
        *self = Self::default();
    }
}

/* ───────────────────────── WinHTTP 错误码 ───────────────────────── */

/// `ERROR_WINHTTP_TIMEOUT`。以下数值与 windows-sys 同名常量一致（hm-app `system_proxy::winhttp` 的 Windows 单测逐个核对）。
pub const WINHTTP_ERROR_TIMEOUT: u32 = 12002;
/// `ERROR_WINHTTP_INVALID_URL`。
pub const WINHTTP_ERROR_INVALID_URL: u32 = 12005;
/// `ERROR_WINHTTP_UNRECOGNIZED_SCHEME`。
pub const WINHTTP_ERROR_UNRECOGNIZED_SCHEME: u32 = 12006;
/// `ERROR_WINHTTP_LOGIN_FAILURE`。
pub const WINHTTP_ERROR_LOGIN_FAILURE: u32 = 12015;
/// `ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT`。
pub const WINHTTP_ERROR_BAD_AUTO_PROXY_SCRIPT: u32 = 12166;
/// `ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT`。
pub const WINHTTP_ERROR_UNABLE_TO_DOWNLOAD_SCRIPT: u32 = 12167;
/// `ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR`。
pub const WINHTTP_ERROR_AUTO_PROXY_SERVICE_ERROR: u32 = 12178;
/// `ERROR_WINHTTP_AUTODETECTION_FAILED`。
pub const WINHTTP_ERROR_AUTODETECTION_FAILED: u32 = 12180;

/// 自动代理常见 WinHTTP 错误码的说明（日志 / 诊断用）。
#[must_use]
pub fn winhttp_error_label(code: u32) -> &'static str {
    match code {
        WINHTTP_ERROR_TIMEOUT => "超时",
        WINHTTP_ERROR_INVALID_URL => "地址无效",
        WINHTTP_ERROR_UNRECOGNIZED_SCHEME => "脚本地址的协议不支持",
        WINHTTP_ERROR_LOGIN_FAILURE => "下载脚本需要登录且凭据被拒",
        WINHTTP_ERROR_BAD_AUTO_PROXY_SCRIPT => "脚本执行出错",
        WINHTTP_ERROR_UNABLE_TO_DOWNLOAD_SCRIPT => "脚本下载失败",
        WINHTTP_ERROR_AUTO_PROXY_SERVICE_ERROR => "系统自动代理服务出错",
        WINHTTP_ERROR_AUTODETECTION_FAILED => "自动检测没有找到脚本",
        _ => "其他错误",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(protocol: ProxyProtocol, host: &str, port: u16) -> ProxyServer {
        ProxyServer {
            protocol,
            host: host.to_string(),
            port,
        }
    }

    fn proxy(protocol: ProxyProtocol, host: &str, port: u16) -> PacEntry {
        PacEntry::Proxy {
            server: server(protocol, host, port),
            only_for: None,
        }
    }

    fn target(url: &str) -> ProxyTarget {
        let url = Url::parse(url).expect("测试地址");
        ProxyTarget::new(url.scheme(), url.host_str().unwrap_or(""), url.port())
    }

    #[test]
    fn pac_result_keeps_order_and_every_kind() {
        assert_eq!(
            parse_pac_result(
                "PROXY a.corp:8080; HTTPS b.corp:8443; SOCKS c:1080; SOCKS5 d:1081; DIRECT"
            ),
            vec![
                proxy(ProxyProtocol::Http, "a.corp", 8080),
                proxy(ProxyProtocol::Https, "b.corp", 8443),
                proxy(ProxyProtocol::Socks4, "c", 1080),
                proxy(ProxyProtocol::Socks5, "d", 1081),
                PacEntry::Direct,
            ]
        );
    }

    #[test]
    fn pac_keywords_ignore_case_and_whitespace() {
        assert_eq!(
            parse_pac_result("  proxy   A.Corp:80 ;;\tdirect ;  Socks4 c ; http h:3128 "),
            vec![
                proxy(ProxyProtocol::Http, "a.corp", 80),
                PacEntry::Direct,
                proxy(ProxyProtocol::Socks4, "c", 1080),
                proxy(ProxyProtocol::Http, "h", 3128),
            ],
            "关键字不分大小写、空白与空项随意、缺端口按协议补缺省"
        );
        assert_eq!(
            parse_pac_result("HTTPS secure"),
            vec![proxy(ProxyProtocol::Https, "secure", 443)]
        );
        assert!(parse_pac_result("").is_empty());
        assert!(parse_pac_result(" ; ;").is_empty());
    }

    #[test]
    fn winhttp_normalized_lists_are_bare_http_proxies() {
        // WinHTTP 实际给的形状（Chromium ProxyResolverWinHttp 的注释）
        assert_eq!(
            parse_pac_result("foopy1:80;foopy2:80"),
            vec![
                proxy(ProxyProtocol::Http, "foopy1", 80),
                proxy(ProxyProtocol::Http, "foopy2", 80),
            ]
        );
        assert_eq!(
            parse_pac_result("foopy1:80 foopy2:81"),
            vec![
                proxy(ProxyProtocol::Http, "foopy1", 80),
                proxy(ProxyProtocol::Http, "foopy2", 81),
            ],
            "MSDN：分号或空白分隔"
        );
        assert_eq!(
            parse_pac_result("http=h1:80;https=https://h2:443;socks=s:1080;[::1]:3128"),
            vec![
                PacEntry::Proxy {
                    server: server(ProxyProtocol::Http, "h1", 80),
                    only_for: Some("http".to_string()),
                },
                PacEntry::Proxy {
                    server: server(ProxyProtocol::Https, "h2", 443),
                    only_for: Some("https".to_string()),
                },
                proxy(ProxyProtocol::Socks4, "s", 1080),
                proxy(ProxyProtocol::Http, "[::1]", 3128),
            ]
        );
    }

    #[test]
    fn invalid_pac_items_are_kept_as_invalid_without_voiding_the_rest() {
        let entries = parse_pac_result(
            "PROXY; PROXY bad host:80; PROXY h:0; PROXY h:99999; PROXY http://h:80; FOO x:1; ftp=f:21; ::1:80; PROXY ok:8080",
        );
        assert_eq!(
            entries.last(),
            Some(&proxy(ProxyProtocol::Http, "ok", 8080))
        );
        let invalid = entries
            .iter()
            .filter(|e| matches!(e, PacEntry::Invalid(_)))
            .count();
        // `PROXY bad host:80` 拆成「PROXY bad」（合法）+「host:80」（裸项，合法），其余都非法
        assert_eq!(
            entries.first(),
            Some(&PacEntry::Invalid("PROXY".to_string())),
            "关键字后缺主机"
        );
        assert!(invalid >= 7, "{entries:?}");
        assert!(
            entries.contains(&PacEntry::Invalid("FOO x:1".to_string())),
            "不认识的关键字连同参数跳过，不当成叫 foo 的代理"
        );
        assert!(entries.contains(&PacEntry::Invalid("PROXY h:0".to_string())));
        assert!(entries.contains(&PacEntry::Invalid("PROXY h:99999".to_string())));
        assert!(entries.contains(&PacEntry::Invalid("PROXY http://h:80".to_string())));
        assert!(entries.contains(&PacEntry::Invalid("ftp=f:21".to_string())));
        assert!(entries.contains(&PacEntry::Invalid("::1:80".to_string())));
    }

    #[test]
    fn choosing_takes_the_first_usable_entry() {
        let pick = |raw: &str, scheme: &str| choose_pac_entry(&parse_pac_result(raw), scheme);
        assert_eq!(
            pick("PROXY a:80; DIRECT", "https"),
            ProxyChoice::Proxy(server(ProxyProtocol::Http, "a", 80))
        );
        assert_eq!(pick("DIRECT; PROXY a:80", "https"), ProxyChoice::Direct);
        assert_eq!(
            pick("PROXY bad_:x; SOCKS5 s:1080", "http"),
            ProxyChoice::Proxy(server(ProxyProtocol::Socks5, "s", 1080)),
            "非法项跳过"
        );
        assert_eq!(pick("", "http"), ProxyChoice::Direct, "空结果按直连");
        assert_eq!(
            pick("garbage::; ;", "http"),
            ProxyChoice::Direct,
            "全非法按直连"
        );
        assert_eq!(
            pick("http=h1:80;https=h2:443", "https"),
            ProxyChoice::Proxy(server(ProxyProtocol::Http, "h2", 443)),
            "<scheme>= 限定只对该协议生效"
        );
        assert_eq!(pick("http=h1:80", "https"), ProxyChoice::Direct);
    }

    #[test]
    fn reqwest_urls_and_labels() {
        let socks5 = ProxyChoice::Proxy(server(ProxyProtocol::Socks5, "s", 1080));
        assert_eq!(socks5.reqwest_url().as_deref(), Some("socks5h://s:1080"));
        assert_eq!(socks5.label(), "SOCKS5 s:1080");
        let socks4 = ProxyChoice::Proxy(server(ProxyProtocol::Socks4, "s", 1080));
        assert_eq!(socks4.reqwest_url().as_deref(), Some("socks4://s:1080"));
        let https = ProxyChoice::Proxy(server(ProxyProtocol::Https, "h", 443));
        assert_eq!(https.reqwest_url().as_deref(), Some("https://h:443"));
        let v6 = ProxyChoice::Proxy(server(ProxyProtocol::Http, "[::1]", 3128));
        assert_eq!(v6.reqwest_url().as_deref(), Some("http://[::1]:3128"));
        assert_eq!(v6.label(), "PROXY [::1]:3128");
        assert_eq!(ProxyChoice::Direct.reqwest_url(), None);
        assert_eq!(ProxyChoice::Direct.label(), "DIRECT");
    }

    #[test]
    fn fixed_proxy_single_and_per_scheme() {
        let single = FixedProxyRules::parse("127.0.0.1:7890");
        assert_eq!(
            single.for_scheme("https"),
            Some(&server(ProxyProtocol::Http, "127.0.0.1", 7890))
        );
        assert_eq!(single.for_scheme("http"), single.for_scheme("https"));
        assert_eq!(single.summary(), "http://127.0.0.1:7890");
        assert_eq!(
            FixedProxyRules::parse("socks5://10.0.0.1").for_scheme("http"),
            Some(&server(ProxyProtocol::Socks5, "10.0.0.1", 1080))
        );

        let split = FixedProxyRules::parse("http=a:80;https=b:8443;ftp=c:21");
        assert_eq!(
            split.for_scheme("http"),
            Some(&server(ProxyProtocol::Http, "a", 80))
        );
        assert_eq!(
            split.for_scheme("HTTPS"),
            Some(&server(ProxyProtocol::Http, "b", 8443)),
            "https= 的代理本身仍说 HTTP（CONNECT）"
        );
        assert_eq!(split.summary(), "http=http://a:80,https=http://b:8443");

        let only_http = FixedProxyRules::parse("http=a:80");
        assert_eq!(only_http.for_scheme("https"), None, "没写 https= 就直连");
        let socks_fallback = FixedProxyRules::parse("http=a:80;socks=s:1080");
        assert_eq!(
            socks_fallback.for_scheme("https"),
            Some(&server(ProxyProtocol::Socks4, "s", 1080)),
            "socks= 兜底，缺省 SOCKS4"
        );

        assert!(FixedProxyRules::parse("").is_empty());
        assert!(FixedProxyRules::parse("  ").is_empty());
        assert!(FixedProxyRules::parse("host:notaport").is_empty());
        assert!(FixedProxyRules::parse("ftp=c:21").is_empty());
        assert_eq!(FixedProxyRules::parse("").summary(), "");
    }

    #[test]
    fn bypass_local_wildcards_ports_and_cidr() {
        let rules = BypassRules::parse(
            "<local>;*.corp.example;10.*; .internal ;exact.example;http://plain.example;*:8080;192.168.0.0/16;[fd00::1];<-loopback>",
        );
        assert!(rules.matches("https", "intranet", None), "<local>：不含点");
        assert!(
            !rules.matches("https", "::1", None),
            "<local> 不含 IP 字面量"
        );
        assert!(rules.matches("https", "a.corp.example", None));
        assert!(
            rules.matches("https", "A.B.CORP.EXAMPLE", None),
            "不分大小写、* 可跨点"
        );
        assert!(
            !rules.matches("https", "corp.example", None),
            "*.x 不含 x 本身"
        );
        assert!(rules.matches("https", "10.1.2.3", None), "IP 前缀按通配");
        assert!(
            rules.matches("https", "db.internal", None),
            "开头的点等同 *."
        );
        assert!(rules.matches("https", "exact.example", None));
        assert!(
            !rules.matches("https", "www.exact.example", None),
            "不带通配只精确匹配"
        );
        assert!(rules.matches("http", "plain.example", None));
        assert!(
            !rules.matches("https", "plain.example", None),
            "带协议前缀只对该协议"
        );
        assert!(rules.matches("https", "any.example", Some(8080)));
        assert!(
            !rules.matches("https", "any.example", None),
            "端口规则按缺省 443 比"
        );
        assert!(rules.matches("https", "192.168.40.2", None), "CIDR");
        assert!(!rules.matches("https", "192.169.0.1", None));
        assert!(
            rules.matches("https", "[fd00::1]", None),
            "IPv6 字面量去方括号"
        );
        assert!(!rules.matches("https", "api.hearthstonejson.com", None));

        assert!(BypassRules::parse("").is_empty());
        assert!(BypassRules::parse("<-loopback>").is_empty());
        assert!(!BypassRules::parse("<local>").is_empty());
        let v6 = BypassRules::parse("fd00::/8, 0.0.0.0/0");
        assert!(v6.matches("https", "[fd12::3]", None));
        assert!(v6.matches("https", "8.8.8.8", None), "/0 全部命中");
        assert!(
            BypassRules::parse("1.2.3.4/33").is_empty(),
            "前缀超长整项丢掉"
        );
    }

    #[test]
    fn glob_handles_backtracking() {
        assert!(glob_match("*.b.*", "a.b.c"));
        assert!(glob_match("a*b*c", "aXXbYYbZc"));
        assert!(glob_match("h?st", "host"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("a*b", "a.c"));
        assert!(!glob_match("", "a"));
    }

    #[test]
    fn implicit_bypass_covers_loopback_and_link_local() {
        for host in [
            "localhost",
            "LOCALHOST.",
            "obs.localhost",
            "127.0.0.1",
            "127.8.9.10",
            "169.254.1.1",
            "[::1]",
            "::1",
            "[fe80::1]",
            "[::ffff:127.0.0.1]",
        ] {
            assert!(is_implicit_bypass(host), "{host}");
        }
        for host in [
            "10.0.0.1",
            "api.hearthstonejson.com",
            "[2001:db8::1]",
            "localhost.example",
        ] {
            assert!(!is_implicit_bypass(host), "{host}");
        }
    }

    #[test]
    fn plan_priority_follows_windows_and_chromium() {
        let plan = SystemProxyPlan::from_ie(&IeProxyConfig {
            auto_detect: true,
            auto_config_url: Some(" http://pac.corp/proxy.pac?token=secret ".to_string()),
            proxy: Some("http=10.0.0.1:8080;https=10.0.0.1:8443".to_string()),
            proxy_bypass: Some("<local>;*.corp".to_string()),
        });
        assert!(plan.has_auto());
        assert_eq!(
            plan.auto_sources(),
            vec![
                AutoProxySource::Wpad,
                AutoProxySource::Pac("http://pac.corp/proxy.pac?token=secret".to_string()),
            ],
            "WPAD 在前、PAC 在后"
        );
        // 自动来源都不可用时的回落：固定代理（过绕过表）
        assert_eq!(
            plan.fallback(&target("https://api.hearthstonejson.com/")),
            (
                SystemProxyRoute::Fixed,
                ProxyChoice::Proxy(server(ProxyProtocol::Http, "10.0.0.1", 8443))
            )
        );
        assert_eq!(
            plan.fallback(&target("https://wiki.corp/")),
            (SystemProxyRoute::Fixed, ProxyChoice::Direct),
            "命中绕过表"
        );
        assert_eq!(
            plan.summary(),
            "wpad+pac(http://pac.corp/proxy.pac)+fixed(http=http://10.0.0.1:8080,https=http://10.0.0.1:8443)",
            "PAC 地址去掉查询串"
        );

        let pac_only = SystemProxyPlan::from_ie(&IeProxyConfig {
            auto_config_url: Some("http://pac/x.pac".to_string()),
            ..IeProxyConfig::default()
        });
        assert_eq!(
            pac_only.auto_sources(),
            vec![AutoProxySource::Pac("http://pac/x.pac".to_string())]
        );
        assert_eq!(
            pac_only.fallback(&target("https://a.example/")),
            (SystemProxyRoute::Direct, ProxyChoice::Direct),
            "PAC 不可用又没有固定代理 → 直连"
        );

        let empty = SystemProxyPlan::from_ie(&IeProxyConfig {
            auto_config_url: Some("   ".to_string()),
            ..IeProxyConfig::default()
        });
        assert!(!empty.has_auto(), "空白脚本地址当没有");
        assert_eq!(empty.summary(), "direct");

        let fixed_only = SystemProxyPlan::from_ie(&IeProxyConfig {
            proxy: Some("127.0.0.1:7890".to_string()),
            proxy_bypass: Some("localhost;127.*;10.*;<local>".to_string()),
            ..IeProxyConfig::default()
        });
        assert!(!fixed_only.has_auto());
        assert_eq!(
            fixed_only.fallback(&target("https://static.firestoneapp.com/cards")),
            (
                SystemProxyRoute::Fixed,
                ProxyChoice::Proxy(server(ProxyProtocol::Http, "127.0.0.1", 7890))
            ),
            "Clash / v2rayN 的典型写法"
        );
        assert_eq!(fixed_only.summary(), "fixed(http://127.0.0.1:7890)");
    }

    #[test]
    fn auto_answers_map_to_choices() {
        let t = target("https://api.hearthstonejson.com/v1/latest/");
        assert_eq!(
            AutoProxyAnswer {
                direct: true,
                proxy: Some("ignored:80".to_string()),
                bypass: None,
            }
            .choice_for(&t),
            ProxyChoice::Direct,
            "NO_PROXY 访问类型 = 脚本第一项 DIRECT"
        );
        assert_eq!(
            AutoProxyAnswer {
                direct: false,
                proxy: Some("p1:3128;p2:3128".to_string()),
                bypass: None,
            }
            .choice_for(&t),
            ProxyChoice::Proxy(server(ProxyProtocol::Http, "p1", 3128))
        );
        assert_eq!(
            AutoProxyAnswer {
                direct: false,
                proxy: Some("p1:3128".to_string()),
                bypass: Some("*.hearthstonejson.com".to_string()),
            }
            .choice_for(&t),
            ProxyChoice::Direct,
            "答复自带的绕过表"
        );
        assert_eq!(
            AutoProxyAnswer::default().choice_for(&t),
            ProxyChoice::Direct,
            "没有代理串 = 直连"
        );
    }

    #[test]
    fn targets_key_by_scheme_host_and_port() {
        let t = ProxyTarget::new("HTTPS", "API.Example.com", None);
        assert_eq!(t.cache_key(), "https://api.example.com");
        assert_eq!(t.query_url(), "https://api.example.com/");
        assert_eq!(
            ProxyTarget::new("http", "[::1]", Some(8080)).cache_key(),
            "http://[::1]:8080"
        );
    }

    #[test]
    fn pac_urls_are_redacted_for_logs() {
        assert_eq!(
            redact_pac_url("http://user:pw@pac.corp:8080/p.pac?t=secret#frag"),
            "http://pac.corp:8080/p.pac"
        );
        assert_eq!(redact_pac_url("not a url"), "<invalid>");
    }

    #[test]
    fn env_proxies_take_precedence_only_when_non_empty() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| (*v).to_string())
            }
        };
        assert!(env_proxy_configured(env(&[("https_proxy", "http://h:1")])));
        assert!(env_proxy_configured(env(&[("ALL_PROXY", "socks5://h:1")])));
        assert!(!env_proxy_configured(env(&[("HTTP_PROXY", "  ")])));
        assert!(!env_proxy_configured(env(&[("NO_PROXY", "localhost")])));
        assert!(!env_proxy_configured(env(&[])));
    }

    /// 收拢到 `crate::backoff` 之前的公式（照原样抄在这里）逐次对拍：它把幂次夹在 10、共用实现夹在 20，
    /// 两者等价，因为 15 分钟的上限在第 6 次失败就到了。
    #[test]
    fn retry_delay_agrees_with_the_former_formula() {
        let former = |failures: u32| {
            let shift = failures.saturating_sub(1).min(10);
            AUTO_PROXY_RETRY_BASE_MS
                .saturating_mul(1_i64 << shift)
                .min(AUTO_PROXY_RETRY_MAX_MS)
        };
        for failures in (0..=70).chain([u32::MAX]) {
            assert_eq!(
                auto_proxy_retry_delay_ms(failures),
                former(failures),
                "failures={failures}"
            );
        }
    }

    #[test]
    fn backoff_doubles_caps_and_resets() {
        assert_eq!(auto_proxy_retry_delay_ms(1), 30_000);
        assert_eq!(auto_proxy_retry_delay_ms(2), 60_000);
        assert_eq!(auto_proxy_retry_delay_ms(3), 120_000);
        assert_eq!(auto_proxy_retry_delay_ms(50), AUTO_PROXY_RETRY_MAX_MS);
        let mut b = AutoProxyBackoff::default();
        assert!(!b.blocked(0));
        assert_eq!(
            b.record_failure(1_000, WINHTTP_ERROR_UNABLE_TO_DOWNLOAD_SCRIPT),
            30_000
        );
        assert!(b.blocked(30_999));
        assert!(!b.blocked(31_000));
        assert_eq!(b.last_error, Some(12167));
        assert_eq!(
            b.record_failure(31_000, WINHTTP_ERROR_AUTODETECTION_FAILED),
            60_000
        );
        assert!(b.blocked(90_999));
        b.record_success();
        assert_eq!(b, AutoProxyBackoff::default());
        assert!(!b.blocked(91_000));
    }

    #[test]
    fn winhttp_error_labels() {
        assert_eq!(winhttp_error_label(12180), "自动检测没有找到脚本");
        assert_eq!(winhttp_error_label(12167), "脚本下载失败");
        assert_eq!(winhttp_error_label(1), "其他错误");
    }
}
