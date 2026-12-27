//! 设置写入两侧共用的判定：宿主的入口校验（hm-domain `settings_rules`）与界面的即时校验（hm-ui 设置页、悬浮层）调同一份，
//! 两边各自照校验、只合并实现。纯函数、无 IO、可编到 wasm32（同 [`crate::deck_rules`] 的例外）。

use crate::types::{OverlayAnchor, OverlayAnchorEdge};

/// 渲染层看到的密钥占位（六个 U+2022）：宿主脱敏时写它、界面保存成功后回显它；宿主收到等于它的密钥值时丢弃，
/// 不能当新密码存下（否则真密钥被占位串覆盖）。
pub const SECRET_PLACEHOLDER: &str = "••••••";

/// 悬浮层 / 独立面板窗可写的设置键前缀（几何位置与尺寸）。
pub const OVERLAY_SETTING_KEY_PREFIXES: [&str; 2] = ["overlayPos", "overlaySize"];

/// 悬浮层就地工具条、留牌切片切换和战棋随从池可写的设置键。
pub const OVERLAY_INPANEL_KEYS: [&str; 21] = [
    "overlayOpacity",
    "overlayFontScale",
    "clickThroughLocked",
    "overlayCountersLayout",
    "overlayCountersHubScale",
    "counterModes",
    "assemblePoolSort",
    "mulliganCoinFilter",
    "mulliganOppFilter",
    "mulliganDataSource",
    "constructedRank",
    "constructedTime",
    "arenaTimeSlice",
    "bgPinnedMinions",
    "bgPinnedRaces",
    "bgPinnedTiers",
    "bgPinnedMechanics",
    "bgPinsRemember",
    "bgShopHighlightGolden",
    "bgShopSuggestCards",
    "bgShopSuggestTribes",
];

/// 悬浮层 / 独立面板窗能不能写这个设置键：界面发命令前先滤、宿主收到后再滤，构成纵深。
#[must_use]
pub fn overlay_setting_allowed(key: &str) -> bool {
    OVERLAY_SETTING_KEY_PREFIXES
        .iter()
        .any(|p| key.starts_with(p))
        || OVERLAY_INPANEL_KEYS.contains(&key)
}

impl OverlayAnchor {
    /// 数值是否合法（锚边由类型保证）：`y` ∈ [0, 1]；left / right 的 `x` ∈ [0, 1]，center 的 `x` 是相对缺省落位的
    /// 偏移 ÷ 客户区高、∈ [−2, 2]。NaN 与 ±∞ 不落在任何区间里，一律非法。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let x_range = match self.h {
            OverlayAnchorEdge::Left | OverlayAnchorEdge::Right => 0.0..=1.0,
            OverlayAnchorEdge::Center => -2.0..=2.0,
        };
        x_range.contains(&self.x) && (0.0..=1.0).contains(&self.y)
    }
}

/// 炉石安装目录的形状：去掉首尾空白后为空表示自动探测；否则只收本地盘符绝对路径（`X:\` 或 `X:/` 开头），拒 UNC 与
/// device 路径（`\\server\share`、`//?/…`）、盘符相对路径（`C:foo`）和含 NUL 的串。去空白用 `str::trim`，与宿主净化
/// 安装目录时同一口径。
#[must_use]
pub fn hs_path_shape_valid(value: &str) -> bool {
    let t = value.trim();
    if t.is_empty() {
        return true;
    }
    if t.contains('\0') {
        return false;
    }
    let b = t.as_bytes();
    let sep = |c: u8| c == b'\\' || c == b'/';
    if b.len() >= 2 && sep(b[0]) && sep(b[1]) {
        return false;
    }
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && sep(b[2])
}

/// 手动代理地址形状的共享测试向量：`(输入, 宿主是否接受)`，宿主与界面的即时校验各跑一遍，结论都要与这里一致。
///
/// 口径以宿主为准（hm-data `sanitize_proxy_url`）：去首尾空白后按 UTF-8 字节数限 512；没写 scheme 的补 `http://`，按
/// WHATWG URL 解析，只收 http / https / socks4 / socks5 且主机非空。所以空端口、带前导零的长端口照收，主机名里的
/// `<` 一类禁用字符、越界的 IPv4 / 不合法的 IPv6 拒收，串中的 tab 先被解析器剔掉再判。
#[must_use]
pub fn proxy_url_shape_cases() -> Vec<(String, bool)> {
    const FIXED: &[(&str, bool)] = &[
        ("http://127.0.0.1:7890", true),
        ("127.0.0.1:7890", true),
        ("localhost:7890", true),
        ("proxy.local", true),
        ("user:pass@h:3128", true),
        ("socks5://user:pass@proxy.local:1080", true),
        ("socks4://h", true),
        ("https://[::1]:8443/path", true),
        ("HTTP://Proxy", true),
        ("  http://h:3128  ", true),
        ("http://h:0", true),
        ("http://h:80", true),
        ("http://h:65535", true),
        ("http://h/path?q=1#frag", true),
        ("http://h:", true),
        ("http://h:000080", true),
        ("http://pro\txy:80", true),
        ("", false),
        ("   ", false),
        ("ftp://proxy:21", false),
        ("socks6://proxy:1080", false),
        ("socks5h://proxy:1080", false),
        ("nonsense://", false),
        ("http://proxy:65536", false),
        ("http://proxy:123456", false),
        ("http://:8080", false),
        ("::1:8080", false),
        ("http://pro xy:80", false),
        ("http://a<b", false),
        ("http://[1:2]", false),
        ("http://[zz]", false),
        ("http://1.2.3.256", false),
        ("http://h:abc", false),
    ];
    let mut cases: Vec<(String, bool)> = FIXED
        .iter()
        .map(|&(input, accepted)| (input.to_owned(), accepted))
        .collect();
    let long_host = |len: usize| format!("http://{}", "a".repeat(len));
    cases.push((long_host(505), true));
    cases.push((long_host(506), false));
    cases.push(("x".repeat(600), false));
    cases.push((format!("http://{}", "é".repeat(253)), false));
    cases
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn secret_placeholder_is_six_bullets() {
        assert_eq!(SECRET_PLACEHOLDER, "\u{2022}".repeat(6));
    }

    /// 宿主入口（只放行悬浮层可写键）与悬浮层落盘前过滤共用这一份判定；用例取原先两边各自那份判定的用例并集。
    #[test]
    fn overlay_role_writes_geometry_and_inpanel_keys_only() {
        for key in [
            "overlayPosDeck",
            "overlaySizeOpp",
            "overlayPosStreamerMaskBg",
            "overlayOpacity",
            "overlayFontScale",
            "clickThroughLocked",
            "overlayCountersLayout",
            "overlayCountersHubScale",
            "counterModes",
            "assemblePoolSort",
            "mulliganCoinFilter",
            "mulliganOppFilter",
            "mulliganDataSource",
            "bgPinnedMinions",
            "bgPinnedRaces",
            "bgPinnedTiers",
            "bgPinnedMechanics",
            "bgPinsRemember",
            "bgShopHighlightGolden",
            "bgShopSuggestCards",
            "bgShopSuggestTribes",
        ] {
            assert!(overlay_setting_allowed(key), "{key}");
        }
        for key in [
            "overlayScale",
            "overlayEnabled",
            "overlay",
            "overlayPo",
            "memoryReaderEnabled",
            "twitchOauth",
            "obsPassword",
            "hsPath",
            "showSecrets",
            "uiMode",
            "extraWindows",
            "",
        ] {
            assert!(!overlay_setting_allowed(key), "{key}");
        }
    }

    #[test]
    fn anchor_ranges_are_inclusive_and_edge_specific() {
        use OverlayAnchorEdge::{Center, Left, Right};
        let a = |h, x, y| OverlayAnchor { h, x, y };
        for good in [
            a(Right, 0.01458, 0.10185),
            a(Left, 0.05, 0.1),
            a(Center, -0.25, 0.0),
            a(Left, 0.0, 0.0),
            a(Right, 1.0, 1.0),
            a(Center, -2.0, 1.0),
            a(Center, 2.0, 0.5),
            a(Left, -0.0, -0.0),
        ] {
            assert!(good.is_valid(), "{good:?}");
        }
        for bad in [
            a(Left, 1.5, 0.1),
            a(Left, 1.2, 0.1),
            a(Right, -0.01, 0.5),
            a(Right, 0.1, -0.1),
            a(Left, 0.5, 1.01),
            a(Center, 2.5, 0.0),
            a(Center, 3.0, 0.0),
            a(Center, -2.01, 0.0),
            a(Left, f64::NAN, 0.0),
            a(Left, 0.1, f64::NAN),
            a(Right, f64::INFINITY, 0.0),
            a(Center, f64::NEG_INFINITY, 0.0),
        ] {
            assert!(!bad.is_valid(), "{bad:?}");
        }
    }

    /// 宿主设置净化与设置页即时校验共用这一份判定；用例取原先两边各自那份判定的用例并集。
    #[test]
    fn hs_path_accepts_local_drive_paths_only() {
        for good in [
            "",
            "   ",
            r"C:\Program Files (x86)\Hearthstone",
            r"C:\Games\Hearthstone",
            "D:/Games/Hearthstone",
            "d:/Hearthstone",
            "  E:\\HS  ",
            "\u{85}C:\\HS",
        ] {
            assert!(hs_path_shape_valid(good), "{good:?}");
        }
        for bad in [
            r"\\server\share\hs",
            r"\\?\C:\HS",
            "//server/share",
            "/usr/share",
            "C:foo",
            "C:",
            "relative/path",
            "1:\\HS",
            "C:\\a\0b",
        ] {
            assert!(!hs_path_shape_valid(bad), "{bad:?}");
        }
    }

    /// 向量表自身的口径：没有重复输入、两种结论都有；上限按 UTF-8 字节：超过 512 字节的一律拒收，恰好 512 字节的有
    /// 放行的，UTF-16 码元数没超、字节数超了的同样拒收。
    #[test]
    fn proxy_url_cases_pin_the_byte_limit() {
        let cases = proxy_url_shape_cases();
        let mut seen = BTreeSet::new();
        for (input, _) in &cases {
            assert!(seen.insert(input.as_str()), "重复向量 {input:?}");
        }
        assert!(cases.iter().any(|(_, ok)| *ok));
        assert!(cases.iter().any(|(_, ok)| !*ok));
        for (input, ok) in &cases {
            let t = input.trim();
            if t.is_empty() || t.len() > 512 {
                assert!(!ok, "{input:?}");
            }
        }
        assert!(cases.iter().any(|(s, ok)| *ok && s.trim().len() == 512));
        assert!(cases
            .iter()
            .any(|(s, ok)| !*ok && s.trim().len() > 512 && s.trim().encode_utf16().count() <= 512));
    }
}
