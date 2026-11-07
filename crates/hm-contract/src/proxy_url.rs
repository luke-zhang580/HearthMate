//! 手动代理地址（`proxyMode = manual` 时的 `proxyUrl`）能不能用：设置页的即时校验与宿主清洗（hm-data
//! `sanitize_proxy_url`）调同一份，界面判合法当且仅当宿主清洗结果非空。纯函数、无 IO、可编到 wasm32，不带 URL 解析库。
//!
//! 口径照宿主：去首尾空白后按 UTF-8 字节数限 512；`://` 之前全是 scheme 字符才算写了 scheme，没写的补 `http://`；只收
//! http / https / socks4 / socks5。其后照 WHATWG URL 的解析规则判凭据、主机与端口（宿主随后用 `Url::parse` 规范化输出，
//! 两边逐类对拍见 hm-data `net::policy` 的用例）：http / https 的主机先百分号解码，再拒禁用字符，以数字结尾的必须是合法
//! IPv4；socks 的主机只拒禁用字符，非 ASCII 照收（解析器把它百分号编码）。比 `Url::parse` 严的只有一处：http / https 的
//! 主机解出非 ASCII 或带 `xn--` 标签时不收——这两类要查 IDNA 映射表才判得准；宿主先过本函数，两边照样一致。

use crate::types::ProxyMode;

/// WHATWG 的禁用主机字符（socks 的主机只按它判；http / https 的主机另拒 `%` 与全部控制符）。
const FORBIDDEN_HOST: &[u8] = b"\0\t\n\r #/:<>?@[\\]^|";

impl ProxyMode {
    /// `manual` 模式下这个代理地址能不能用（宿主清洗结果非空）。
    ///
    /// 只按 ASCII 分隔符切分，逐字节判即可：UTF-8 多字节字符的每个字节都不小于 0x80，不会被当成分隔符或控制符。
    #[must_use]
    pub fn manual_url_valid(raw: &str) -> bool {
        let t = raw.trim().as_bytes();
        if t.is_empty() || t.len() > 512 {
            return false;
        }
        let (scheme, rest): (&[u8], &[u8]) = match t.windows(3).position(|w| w == b"://") {
            Some(i)
                if i > 0
                    && t[..i]
                        .iter()
                        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-')) =>
            {
                (&t[..i], &t[i + 3..])
            }
            _ => (b"http", t),
        };
        let special = match scheme.to_ascii_lowercase().as_slice() {
            b"http" | b"https" => true,
            b"socks4" | b"socks5" => false,
            _ => return false,
        };
        // 解析器先剥掉末尾的 C0 控制符与空格，再无视串中所有 tab / 换行
        let end = rest.iter().rposition(|&b| b > b' ').map_or(0, |i| i + 1);
        let rest: Vec<u8> = rest[..end]
            .iter()
            .copied()
            .filter(|b| !matches!(b, b'\t' | b'\n' | b'\r'))
            .collect();
        // http / https 在 `//` 之后多写的 `/`、`\` 一并跳过；socks 的 `//` 之后直接是凭据与主机
        let skip = if special {
            rest.iter()
                .take_while(|&&b| b == b'/' || b == b'\\')
                .count()
        } else {
            0
        };
        authority_valid(&rest[skip..], special)
    }
}

/// scheme 之后：凭据（最后一个 `@` 之前）不限，主机非空且合法，端口全是数字且不超过 65535（可空、可带前导零）；
/// 之后的路径 / 查询 / 片段不影响结论。
fn authority_valid(rest: &[u8], special: bool) -> bool {
    let end = rest
        .iter()
        .position(|&b| matches!(b, b'/' | b'?' | b'#') || (special && b == b'\\'))
        .unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = match authority.iter().rposition(|&b| b == b'@') {
        Some(at) => &authority[at + 1..],
        None => authority,
    };
    let (host, port) = host_port.split_at(host_end(host_port));
    // socks 的 `\` 不截断主机却截断端口，之后算路径
    let digits = port
        .get(1..)
        .unwrap_or_default()
        .split(|&b| b == b'\\')
        .next()
        .unwrap_or_default();
    let port_ok = digits
        .iter()
        .try_fold(0u32, |n, &b| {
            b.is_ascii_digit()
                .then(|| n * 10 + u32::from(b - b'0'))
                .filter(|&n| n <= 65_535)
        })
        .is_some();
    let host_ok = match host {
        [b'[', inner @ .., b']'] => ipv6_valid(inner),
        [b'[', ..] => false,
        _ if special => domain_valid(host),
        _ => !host.is_empty() && !host.iter().any(|b| FORBIDDEN_HOST.contains(b)),
    };
    host_ok && port_ok
}

/// 主机到方括号外的第一个 `:` 为止。
fn host_end(host_port: &[u8]) -> usize {
    let mut in_brackets = false;
    for (i, &b) in host_port.iter().enumerate() {
        match b {
            b'[' => in_brackets = true,
            b']' => in_brackets = false,
            b':' if !in_brackets => return i,
            _ => {}
        }
    }
    host_port.len()
}

/// http / https 的主机：百分号解码后只收可见 ASCII 且不含禁用域名字符；任一标签以 `xn--` 开头不收；以数字结尾的必须是
/// 合法 IPv4。
fn domain_valid(host: &[u8]) -> bool {
    let hex = |i: usize| host.get(i).and_then(|&b| char::from(b).to_digit(16));
    let mut domain = Vec::with_capacity(host.len());
    let mut i = 0;
    while i < host.len() {
        match (host[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                domain.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, _, _) => {
                domain.push(b);
                i += 1;
            }
        }
    }
    !domain.is_empty()
        && domain
            .iter()
            .all(|b| b.is_ascii_graphic() && *b != b'%' && !FORBIDDEN_HOST.contains(b))
        && !domain.split(|&b| b == b'.').any(|label| {
            label
                .get(..4)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"xn--"))
        })
        && (!ends_in_number(&domain) || ipv4_valid(&domain))
}

/// WHATWG「以数字结尾」：最后一段（末尾一个空段跳过）是纯数字，或能按 IPv4 数字读出。
fn ends_in_number(domain: &[u8]) -> bool {
    let mut parts = domain.rsplit(|&b| b == b'.');
    let last = match parts.next() {
        Some([]) => parts.next(),
        last => last,
    };
    last.is_some_and(|last| {
        (!last.is_empty() && last.iter().all(u8::is_ascii_digit)) || ipv4_number(last).is_some()
    })
}

/// WHATWG IPv4 数字：`0x` / `0X` 开头按十六进制（可以只有前缀），其余以 `0` 开头且不止一位按八进制，否则十进制；
/// 写法不对为 `None`，超出 u32 的值饱和读出。
fn ipv4_number(s: &[u8]) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let (digits, radix) = match s {
        [b'0', b'x' | b'X', rest @ ..] => (rest, 16),
        [b'0', rest @ ..] if !rest.is_empty() => (rest, 8),
        _ => (s, 10),
    };
    digits.iter().try_fold(0u64, |n, &b| {
        char::from(b).to_digit(radix).map(|d| {
            n.saturating_mul(u64::from(radix))
                .saturating_add(u64::from(d))
        })
    })
}

/// WHATWG IPv4：末尾一个 `.` 不算，至多 4 段；前几段不超过 255，最后一段填满余下的字节。
fn ipv4_valid(domain: &[u8]) -> bool {
    let domain = domain.strip_suffix(b".").unwrap_or(domain);
    let count = domain.split(|&b| b == b'.').count();
    count <= 4
        && domain.split(|&b| b == b'.').enumerate().all(|(i, part)| {
            let limit = if i + 1 < count {
                256
            } else {
                1u64 << (8 * (5 - count))
            };
            ipv4_number(part).is_some_and(|n| n < limit)
        })
}

/// WHATWG IPv6（方括号内）：至多 8 组、每组至多 4 位十六进制，`::` 至多一处且至少顶一组；末尾可嵌点分 IPv4（占两组）。
fn ipv6_valid(b: &[u8]) -> bool {
    if b.len() < 2 {
        return false;
    }
    let (mut i, mut pieces, mut compressed) = (0, 0, false);
    if b[0] == b':' {
        if b[1] != b':' {
            return false;
        }
        (i, pieces, compressed) = (2, 1, true);
    }
    while i < b.len() {
        if pieces == 8 {
            return false;
        }
        if b[i] == b':' {
            if compressed {
                return false;
            }
            (i, pieces, compressed) = (i + 1, pieces + 1, true);
            continue;
        }
        let start = i;
        while i < b.len() && i - start < 4 && b[i].is_ascii_hexdigit() {
            i += 1;
        }
        match b.get(i) {
            Some(b'.') => {
                return i > start
                    && pieces <= 6
                    && ipv4_in_ipv6(&b[start..])
                    && (compressed || pieces == 6);
            }
            Some(b':') if i + 1 < b.len() => i += 1,
            Some(_) => return false,
            None => {}
        }
        pieces += 1;
    }
    compressed || pieces == 8
}

/// IPv6 末尾嵌的 IPv4：恰好 4 段十进制，每段不带前导零、不超过 255。
fn ipv4_in_ipv6(b: &[u8]) -> bool {
    let mut parts = 0;
    for part in b.split(|&c| c == b'.') {
        let ok = !part.is_empty()
            && part.len() <= 3
            && part.iter().all(u8::is_ascii_digit)
            && (part.len() == 1 || part[0] != b'0')
            && part.iter().fold(0u16, |n, &c| n * 10 + u16::from(c - b'0')) <= 255;
        if !ok {
            return false;
        }
        parts += 1;
    }
    parts == 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_guard::proxy_url_shape_cases;

    fn valid(raw: &str) -> bool {
        ProxyMode::manual_url_valid(raw)
    }

    /// 设置页原有的用例照旧成立。
    #[test]
    fn proxy_url_shape() {
        assert!(valid("http://127.0.0.1:7890"));
        assert!(valid("127.0.0.1:7890"));
        assert!(valid("socks5://user:pass@proxy.local:1080"));
        assert!(valid("https://[::1]:8443/path"));
        assert!(valid("HTTP://Proxy"));
        assert!(!valid(""));
        assert!(!valid("ftp://proxy:21"));
        assert!(!valid("socks6://proxy:1080"));
        assert!(!valid("http://proxy:65536"));
        assert!(!valid("http://proxy:123456"));
        assert!(!valid("http://:8080"));
        assert!(!valid("http://pro xy:80"));
        assert!(!valid(&format!("http://{}", "a".repeat(520))));
    }

    /// 共享向量（期望值按宿主实测）逐条一致；300 个汉字的主机按字节超限。
    #[test]
    fn proxy_url_follows_the_host_vectors() {
        for (input, accepted) in proxy_url_shape_cases() {
            assert_eq!(valid(&input), accepted, "{input:?}");
        }
        assert!(!valid(&"汉".repeat(300)));
        assert!(valid(&format!("socks5://{}", "汉".repeat(167))));
        assert!(!valid(&format!("socks5://{}", "汉".repeat(168))));
    }

    /// 主机的几类边界：IPv4 的进制与段数、IPv6 的压缩与嵌入、百分号解码、socks 不认 IPv4 也不解码。
    #[test]
    fn hosts_follow_the_url_standard() {
        for ok in [
            "http://0x7f.1",
            "http://0x",
            "http://00",
            "http://1.2.3",
            "http://4294967295",
            "http://1.2.3.4.",
            "http://1..",
            "http://a..b",
            "http://.",
            "http://%41",
            "http://[::]",
            "http://[1:2:3:4:5:6:7::]",
            "http://[::1:2:3:4:5:6:7]",
            "http://[::ffff:1.2.3.4]",
            "http:///h",
            "/h",
            "http://h:80\\x",
            "socks5://1.2.3.256",
            "socks5://例子:1080",
            "socks5://%zz",
            "socks5://h:80\\x",
        ] {
            assert!(valid(ok), "{ok:?}");
        }
        for bad in [
            "http://08",
            "http://a.1",
            "http://4294967296",
            "http://1.2.3.4.5",
            "http://1.256.3",
            "http://%zz",
            "http://a%2Fb",
            "http://例子",
            "http://%E4%BE%8B",
            "http://xn--fsq",
            "http://a.XN--abc",
            "http://[1::2::3]",
            "http://[1:2:3:4:5:6:7:8:9]",
            "http://[::ffff:01.2.3.4]",
            "http://[::ffff:1.2.3]",
            "http://[::1",
            "http://[::1]x",
            "http://h@",
            "socks5://h\\x",
            "socks5:///h",
            "socks5://a b",
        ] {
            assert!(!valid(bad), "{bad:?}");
        }
    }
}
