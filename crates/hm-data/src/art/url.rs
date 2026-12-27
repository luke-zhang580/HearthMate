//! 卡图地址与磁盘缓存键的**唯一纯函数实现**。
//!
//! 宿主协议处理与渲染层共用：渲染层拿 `card-art://<key>.png`，宿主按键落盘到
//! `<userData>/cards/art`，未命中时按 [`card_art_upstream_urls_with`] 依次回源。
//!
//! # 协议路径形态
//!
//! hm-app 注册 `card-art` 自定义协议时，两个 WebView 实现给出的 URL 形态不同
//! （WebKitGTK `card-art://localhost/tile/X.png`、WebView2 `http://card-art.localhost/tile/X.png`），
//! 但**缓存键整段都在 pathname 里**。协议处理器取 `request.uri().path()` 原样传给
//! [`parse_card_art_key`] 即可，不必分平台判 host——本函数会剥掉前导 `/` 与 `.png` 后缀。
//!
//! # 键的维度
//!
//! 小图（tile）没有语言也没有品质维度，键里不带这两项——否则同一张小图会被按
//! 语言 × 品质缓存出 8 份。

use serde::{Deserialize, Serialize};

use crate::net::sources::DataSourceBases;

/// 自定义协议名。
pub const CARD_ART_SCHEME: &str = "card-art";

/// 卡图种类：列表行背景小图 / 整卡渲染图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardArtKind {
    Tile,
    #[default]
    Render,
}

/// 品质：0 普通、1 金色、2 钻石、3 异画。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardArtPremium {
    #[default]
    Plain,
    Golden,
    Diamond,
    Signature,
}

impl CardArtPremium {
    /// 数值 → 品质；非 1/2/3 一律普通。
    #[must_use]
    pub fn from_code(premium: Option<i64>) -> Self {
        match premium {
            Some(1) => Self::Golden,
            Some(2) => Self::Diamond,
            Some(3) => Self::Signature,
            _ => Self::Plain,
        }
    }

    /// 品质后缀（Firestone CDN 文件名约定）；普通无后缀。
    #[must_use]
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Golden => "_golden",
            Self::Diamond => "_diamond",
            Self::Signature => "_signature",
        }
    }
}

/// 允许的语言码（与 `CardsDb::locale_of` 同口径）。
pub const CARD_ART_LOCALES: [&str; 2] = ["zhCN", "enUS"];
/// 允许的 render 尺寸；其余一律夹到 256。
pub const CARD_ART_SIZES: [i64; 2] = [256, 512];

/// 归一化后的请求：所有派生值（键、URL、文件名）都只由它决定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedCardArt {
    pub card_id: String,
    pub kind: CardArtKind,
    pub premium: CardArtPremium,
    pub locale: &'static str,
    pub size: i64,
}

/// cardId 白名单：HearthstoneJSON id 只含大小写字母、数字与下划线，1–64 位。
fn is_valid_card_art_id(card_id: &str) -> bool {
    let len = card_id.chars().count();
    (1..=64).contains(&len)
        && card_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn locale_of(locale: Option<&str>) -> &'static str {
    if locale == Some("enUS") {
        "enUS"
    } else {
        "zhCN"
    }
}

fn size_of(size: Option<i64>) -> i64 {
    if size == Some(512) {
        512
    } else {
        256
    }
}

/// 归一化一次请求；cardId 非法返回 `None`。
#[must_use]
pub fn normalize_card_art(
    card_id: &str,
    kind: CardArtKind,
    premium: Option<i64>,
    locale: Option<&str>,
    size: Option<i64>,
) -> Option<NormalizedCardArt> {
    let card_id = card_id.trim();
    if !is_valid_card_art_id(card_id) {
        return None;
    }
    // tile 没有语言与品质维度：强制归一
    let is_tile = kind == CardArtKind::Tile;
    Some(NormalizedCardArt {
        card_id: card_id.to_string(),
        kind,
        premium: if is_tile {
            CardArtPremium::Plain
        } else {
            CardArtPremium::from_code(premium)
        },
        locale: if is_tile { "zhCN" } else { locale_of(locale) },
        size: if is_tile { 256 } else { size_of(size) },
    })
}

/// 缓存键 = 协议 URL 的路径部分，也是磁盘文件名的来源。
///
/// tile：`tile/<cardId>`；render：`render/<locale>/<size>/<cardId><品质后缀>`。
#[must_use]
pub fn card_art_cache_key(art: &NormalizedCardArt) -> String {
    if art.kind == CardArtKind::Tile {
        return format!("tile/{}", art.card_id);
    }
    format!(
        "render/{}/{}/{}{}",
        art.locale,
        art.size,
        art.card_id,
        art.premium.suffix()
    )
}

/// 磁盘文件名：把键里的 `/` 压平（键本身已受白名单约束）。
#[must_use]
pub fn card_art_file_name(key: &str) -> String {
    format!("{}.png", key.replace('/', "_"))
}

/// 反解协议 URL 的路径为请求；非法路径返回 `None`（协议处理器据此 400）。
#[must_use]
pub fn parse_card_art_key(pathname: &str) -> Option<NormalizedCardArt> {
    let trimmed = pathname.trim_start_matches('/');
    // 按字符边界取后缀——`get` 在下标不落在字符边界上时给 `None`（旧实现直接切片，
    // 非 ASCII 结尾的路径 panic）；拿到了说明 `cut` 就是边界，前半段同样安全
    let trimmed = match trimmed
        .len()
        .checked_sub(4)
        .and_then(|cut| trimmed.get(cut..).map(|ext| (cut, ext)))
    {
        Some((cut, ext)) if ext.eq_ignore_ascii_case(".png") => &trimmed[..cut],
        _ => trimmed,
    };
    let parts: Vec<&str> = trimmed.split('/').collect();
    match parts.as_slice() {
        ["tile", card_id] => normalize_card_art(card_id, CardArtKind::Tile, None, None, None),
        ["render", locale, size_text, file] => {
            if !CARD_ART_LOCALES.contains(locale) {
                return None;
            }
            let size: i64 = size_text.parse().ok()?;
            if !CARD_ART_SIZES.contains(&size) {
                return None;
            }
            for (code, premium) in [
                (3, CardArtPremium::Signature),
                (2, CardArtPremium::Diamond),
                (1, CardArtPremium::Golden),
            ] {
                let suffix = premium.suffix();
                if let Some(base) = file.strip_suffix(suffix) {
                    return normalize_card_art(
                        base,
                        CardArtKind::Render,
                        Some(code),
                        Some(locale),
                        Some(size),
                    );
                }
            }
            normalize_card_art(file, CardArtKind::Render, Some(0), Some(locale), Some(size))
        }
        _ => None,
    }
}

/// 战棋卡号（真机缺陷 #15）：`BG…`（含 `BGS_` / `BGDUO_` / `BG_Hero`）与 `TB_Bacon…`。
///
/// 回源只凭卡号判断（本模块不持卡库）；随包卡库里带这两种前缀的卡都是战棋卡（含沿用构筑扩展包
/// `set` 的战棋版随从），`set = BATTLEGROUNDS` 而不带前缀的只有零星几张（`EBG_` 等），不补这一档。
#[must_use]
pub fn is_battlegrounds_art_id(card_id: &str) -> bool {
    card_id.starts_with("BG") || card_id.starts_with("TB_Bacon") || card_id.starts_with("EBG_")
}

fn push_plain_tier_urls(
    urls: &mut Vec<String>,
    bases: &DataSourceBases,
    locale: &str,
    size: i64,
    card_id: &str,
) {
    urls.push(bases.art_render_url(locale, size, card_id));
    if is_battlegrounds_art_id(card_id) {
        urls.push(bases.art_bgs_render_url(locale, size, card_id));
    }
}

/// 回源候选（按优先级）；基址取自覆盖文件（卡图镜像），缺省即内置基址。
///
/// 品质键只回源同品质的 Firestone 渲染图；普图由独立的普通键负责，避免污染品质缓存。
/// 普通整卡键仅在此返回**同语言、同尺寸**的可直接落盘整卡图（HSJSON `render` → 战棋 `bgs` → Firestone CDN 同语言整卡图）；
/// 降尺寸（`512 -> 256`）、英文整卡回退（`enUS`）、512x 原画与 `tile` 由宿主分层兜底，避免覆盖目标语言整卡缓存键。
#[must_use]
pub fn card_art_upstream_urls_with(
    art: &NormalizedCardArt,
    bases: &DataSourceBases,
) -> Vec<String> {
    // cardId 已受 `[A-Za-z0-9_]` 白名单约束，encodeURIComponent 对它是恒等映射
    if art.kind == CardArtKind::Tile {
        return vec![bases.art_tile_url(&art.card_id)];
    }
    let suffix = art.premium.suffix();
    if !suffix.is_empty() {
        let premium_file = format!("{}{suffix}.png", art.card_id);
        return vec![
            bases.premium_render_url(art.locale, 512, &premium_file),
            bases.premium_render_url(art.locale, 256, &premium_file),
        ];
    }
    let mut urls = Vec::with_capacity(3);
    push_plain_tier_urls(&mut urls, bases, art.locale, art.size, &art.card_id);
    let plain_file = format!("{}.png", art.card_id);
    urls.push(bases.premium_render_url(art.locale, art.size, &plain_file));
    urls
}

/// 普通整卡键在同语言同尺寸未命中后的**次级整卡候选**（`512 -> 256` 同语言、`zhCN -> enUS` 512/256）：
/// 每项返回自身真实的 [`NormalizedCardArt`]，宿主命中后按候选自己的键落盘，并以内存短时缓存响应原请求。
#[must_use]
pub fn card_art_secondary_render_candidates(art: &NormalizedCardArt) -> Vec<NormalizedCardArt> {
    if art.kind != CardArtKind::Render || art.premium != CardArtPremium::Plain {
        return Vec::new();
    }
    let mut out = Vec::new();
    if art.size == 512 {
        out.push(NormalizedCardArt {
            size: 256,
            ..art.clone()
        });
    }
    if art.locale != "enUS" {
        out.push(NormalizedCardArt {
            locale: "enUS",
            size: art.size,
            ..art.clone()
        });
        if art.size == 512 {
            out.push(NormalizedCardArt {
                locale: "enUS",
                size: 256,
                ..art.clone()
            });
        }
    }
    out
}

/// 整卡图回源链全部未命中后的 **512x 原画**档：`{cardArtBase}/512x/{id}.jpg`。
///
/// 覆盖所有普通品质整卡图键（解除仅限战棋的限制，新补丁构筑/竞技场/衍生卡缺整卡渲染图时同样回退高清方幅原画）；
/// 品质键与小图键仍返回 `None`，且原画只在内存短时持有、绝不按 `render` 键落盘。
#[must_use]
pub fn card_art_original_fallback_url(
    art: &NormalizedCardArt,
    bases: &DataSourceBases,
) -> Option<String> {
    (art.kind == CardArtKind::Render && art.premium == CardArtPremium::Plain)
        .then(|| bases.art_original_url(&art.card_id))
}

/// 整卡图与 512x 原画均未命中时的末级小图回源地址（仅限普通品质整卡键）。
#[must_use]
pub fn card_art_tile_fallback_url(
    art: &NormalizedCardArt,
    bases: &DataSourceBases,
) -> Option<String> {
    (art.kind == CardArtKind::Render && art.premium == CardArtPremium::Plain)
        .then(|| bases.art_tile_url(&art.card_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 内置基址下的回源候选。
    fn card_art_upstream_urls(art: &NormalizedCardArt) -> Vec<String> {
        card_art_upstream_urls_with(art, &DataSourceBases::default())
    }

    fn render(card_id: &str, premium: i64, locale: &str, size: i64) -> NormalizedCardArt {
        normalize_card_art(
            card_id,
            CardArtKind::Render,
            Some(premium),
            Some(locale),
            Some(size),
        )
        .expect("normalize")
    }

    #[test]
    fn tile_drops_locale_and_premium_dimensions() {
        let art = normalize_card_art(
            "CS2_029",
            CardArtKind::Tile,
            Some(2),
            Some("enUS"),
            Some(512),
        )
        .expect("normalize");
        assert_eq!(art.premium, CardArtPremium::Plain);
        assert_eq!(art.locale, "zhCN");
        assert_eq!(art.size, 256);
        assert_eq!(card_art_cache_key(&art), "tile/CS2_029");
    }

    #[test]
    fn invalid_card_ids_are_rejected() {
        assert!(normalize_card_art("", CardArtKind::Tile, None, None, None).is_none());
        assert!(normalize_card_art("../etc", CardArtKind::Tile, None, None, None).is_none());
        assert!(normalize_card_art("a/b", CardArtKind::Tile, None, None, None).is_none());
        assert!(normalize_card_art(&"x".repeat(65), CardArtKind::Tile, None, None, None).is_none());
        assert!(normalize_card_art("  CS2_029  ", CardArtKind::Tile, None, None, None).is_some());
    }

    #[test]
    fn render_key_encodes_all_dimensions() {
        let art = render("CS2_029", 1, "enUS", 512);
        assert_eq!(card_art_cache_key(&art), "render/enUS/512/CS2_029_golden");
        assert_eq!(
            card_art_file_name(&card_art_cache_key(&art)),
            "render_enUS_512_CS2_029_golden.png"
        );
        let plain = render("CS2_029", 0, "zhCN", 256);
        assert_eq!(card_art_cache_key(&plain), "render/zhCN/256/CS2_029");
    }

    #[test]
    fn unknown_locale_and_size_clamp_to_defaults() {
        let art = render("X", 9, "frFR", 1024);
        assert_eq!(art.locale, "zhCN");
        assert_eq!(art.size, 256);
        assert_eq!(art.premium, CardArtPremium::Plain);
    }

    #[test]
    fn protocol_path_round_trips_with_and_without_leading_slash() {
        for art in [
            render("CS2_029", 3, "enUS", 512),
            render("CS2_029", 0, "zhCN", 256),
            normalize_card_art("CS2_029", CardArtKind::Tile, None, None, None).expect("tile"),
        ] {
            let key = card_art_cache_key(&art);
            // WebKitGTK / WebView2 两种形态下 pathname 都带前导 `/`
            assert_eq!(
                parse_card_art_key(&format!("/{key}.png")).as_ref(),
                Some(&art)
            );
            assert_eq!(
                parse_card_art_key(&format!("{key}.png")).as_ref(),
                Some(&art)
            );
            assert_eq!(
                parse_card_art_key(&key).as_ref(),
                Some(&art),
                "无 .png 后缀也认"
            );
        }
    }

    #[test]
    fn protocol_path_rejects_bad_shapes() {
        assert!(parse_card_art_key("/tile").is_none());
        assert!(parse_card_art_key("/tile/a/b.png").is_none());
        assert!(parse_card_art_key("/render/frFR/256/X.png").is_none());
        assert!(parse_card_art_key("/render/zhCN/1024/X.png").is_none());
        assert!(parse_card_art_key("/render/zhCN/256/../etc.png").is_none());
        assert!(parse_card_art_key("").is_none());
    }

    /// `.png` 后缀按字节切片，末 4 字节不在字符边界上时 panic（`tile/中文` 共 11 字节，
    /// 下标 7 落在「中」内部）。协议处理器把百分号解码后的 UTF-8 原样交进来，webview 里任何代码
    /// 请求一个非 ASCII 的卡图地址都能触发。修后按非法路径返回 `None`（协议层回 400），不 panic。
    #[test]
    fn protocol_path_with_non_ascii_tail_is_rejected_without_panicking() {
        for path in [
            "tile/中文",
            "/tile/中文",
            "tile/中",
            "中",
            "tile/x中.png",
            "/render/zhCN/256/卡牌",
            "/render/zhCN/256/CS2_029中",
        ] {
            assert!(parse_card_art_key(path).is_none(), "{path}");
        }
        // 合法 ASCII 路径不受影响；大小写不同的后缀照认
        assert!(parse_card_art_key("/tile/CS2_029.PNG").is_some());
    }

    #[test]
    fn upstream_urls_keep_premium_and_plain_keys_separate() {
        let urls = card_art_upstream_urls(&render("CS2_029", 1, "zhCN", 256));
        assert_eq!(urls.len(), 2);
        assert!(urls[0].starts_with("https://static.firestoneapp.com/cards/zhCN/512/"));
        assert!(urls[1].contains("/256/CS2_029_golden.png"));
        assert_eq!(
            card_art_upstream_urls(&render("CS2_029", 0, "zhCN", 256)),
            vec![
                "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/CS2_029.png"
                    .to_string(),
                "https://static.firestoneapp.com/cards/zhCN/256/CS2_029.png".to_string(),
            ]
        );
        let tile =
            normalize_card_art("CS2_029", CardArtKind::Tile, None, None, None).expect("tile");
        assert_eq!(
            card_art_upstream_urls(&tile),
            vec!["https://art.hearthstonejson.com/v1/tiles/CS2_029.png".to_string()]
        );
    }

    /// 真机缺陷 #15：战棋卡（`BG…` / `TB_Bacon…` / `EBG_…`）整卡图在 `render` 档之后补 `bgs` 档，再接 Firestone 同语言整卡档；
    /// 构筑卡只含 `render` + Firestone 同语言整卡档，品质键只试品质图。
    #[test]
    fn upstream_urls_append_bgs_tier_for_battlegrounds_ids() {
        assert_eq!(
            card_art_upstream_urls(&render("BG31_HERO_802pt4", 0, "zhCN", 512)),
            vec![
                "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/BG31_HERO_802pt4.png"
                    .to_string(),
                "https://art.hearthstonejson.com/v1/bgs/latest/zhCN/512x/BG31_HERO_802pt4.png"
                    .to_string(),
                "https://static.firestoneapp.com/cards/zhCN/512/BG31_HERO_802pt4.png".to_string(),
            ]
        );
        // 英雄技能 / 英雄本体 / 旧版酒馆卡号 / EBG_ 同样补档
        for id in [
            "BG31_HERO_802p",
            "BG31_HERO_802",
            "TB_BaconShop_HERO_01",
            "BGS_004",
            "EBG_Spell_001",
        ] {
            let urls = card_art_upstream_urls(&render(id, 0, "enUS", 256));
            assert_eq!(urls.len(), 3, "{id}: {urls:?}");
            assert_eq!(
                urls[1],
                format!("https://art.hearthstonejson.com/v1/bgs/latest/enUS/256x/{id}.png")
            );
        }
        // 构筑卡（含名字里碰巧有 BG 的）不含 bgs 档
        assert_eq!(
            card_art_upstream_urls(&render("CS2_029", 0, "zhCN", 512)),
            vec![
                "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/CS2_029.png"
                    .to_string(),
                "https://static.firestoneapp.com/cards/zhCN/512/CS2_029.png".to_string(),
            ]
        );
        assert!(!is_battlegrounds_art_id("SC_754"));
        assert!(!is_battlegrounds_art_id("EX1_BG"));
        assert!(!is_battlegrounds_art_id("bg31_hero_802"));
        // 小图没有 bgs 档
        let tile =
            normalize_card_art("BG31_HERO_802", CardArtKind::Tile, None, None, None).expect("tile");
        assert_eq!(
            card_art_upstream_urls(&tile),
            vec!["https://art.hearthstonejson.com/v1/tiles/BG31_HERO_802.png".to_string()]
        );
        // 品质键只试 Firestone 品质图，不混入 render / bgs 普图。
        let golden = card_art_upstream_urls(&render("BG31_HERO_802pt4", 1, "zhCN", 256));
        assert_eq!(golden.len(), 2, "{golden:?}");
        assert!(golden.iter().all(|url| url.ends_with("_golden.png")));
        // 镜像基址同样派生 bgs 档
        let bases = DataSourceBases {
            card_art: "https://art.mirror.cn/hsjson/v1".to_string(),
            ..DataSourceBases::default()
        };
        assert_eq!(
            card_art_upstream_urls_with(&render("BG31_HERO_802p", 0, "zhCN", 512), &bases)[1],
            "https://art.mirror.cn/hsjson/v1/bgs/latest/zhCN/512x/BG31_HERO_802p.png"
        );
    }

    /// 原画档（`512x/{id}.jpg`）与末级 tile 档覆盖所有普通品质整卡图键（战棋与构筑/竞技场同口径），
    /// 且不在可落盘的主回源链里；品质键与小图键没有这两档。
    #[test]
    fn original_art_fallback_covers_all_plain_render_keys_without_polluting_premium_or_tile() {
        let bases = DataSourceBases::default();
        let hero = render("BG31_HERO_802", 0, "zhCN", 512);
        assert_eq!(
            card_art_original_fallback_url(&hero, &bases).as_deref(),
            Some("https://art.hearthstonejson.com/v1/512x/BG31_HERO_802.jpg")
        );
        assert!(
            card_art_upstream_urls(&hero)
                .iter()
                .all(|u| u.ends_with(".png") && !u.contains("/512x/BG31_HERO_802.jpg")),
            "原画不进可落盘的回源链"
        );
        assert_eq!(
            card_art_original_fallback_url(&render("TB_BaconShop_HERO_01", 0, "enUS", 256), &bases)
                .as_deref(),
            Some("https://art.hearthstonejson.com/v1/512x/TB_BaconShop_HERO_01.jpg")
        );
        // 构筑/竞技场普通整卡键同样具备 512x 原画与末级 tile 回退
        let constructed = render("CS2_029", 0, "zhCN", 512);
        assert_eq!(
            card_art_original_fallback_url(&constructed, &bases).as_deref(),
            Some("https://art.hearthstonejson.com/v1/512x/CS2_029.jpg")
        );
        assert_eq!(
            card_art_tile_fallback_url(&constructed, &bases).as_deref(),
            Some("https://art.hearthstonejson.com/v1/tiles/CS2_029.png")
        );
        let secondary: Vec<_> = card_art_secondary_render_candidates(&constructed)
            .into_iter()
            .map(|c| (c.locale, c.size))
            .collect();
        assert_eq!(secondary, vec![("zhCN", 256), ("enUS", 512), ("enUS", 256)]);
        // 品质键 / 小图：没有原画档与末级 tile 档
        let golden = render("BG31_HERO_802", 1, "zhCN", 512);
        assert_eq!(card_art_original_fallback_url(&golden, &bases), None);
        assert_eq!(card_art_tile_fallback_url(&golden, &bases), None);
        assert!(card_art_secondary_render_candidates(&golden).is_empty());
        let tile =
            normalize_card_art("BG31_HERO_802", CardArtKind::Tile, None, None, None).expect("tile");
        assert_eq!(card_art_original_fallback_url(&tile, &bases), None);
        assert_eq!(card_art_tile_fallback_url(&tile, &bases), None);
        let mirror = DataSourceBases {
            card_art: "https://art.mirror.cn/hsjson/v1".to_string(),
            ..DataSourceBases::default()
        };
        assert_eq!(
            card_art_original_fallback_url(&hero, &mirror).as_deref(),
            Some("https://art.mirror.cn/hsjson/v1/512x/BG31_HERO_802.jpg")
        );
    }

    /// 镜像基址只换根地址，文件名与目录层级照旧。
    #[test]
    fn upstream_urls_follow_mirror_bases() {
        let bases = DataSourceBases {
            card_art: "https://art.mirror.cn/hsjson/v1".to_string(),
            premium_art: "https://fs.mirror.cn/cards".to_string(),
            ..DataSourceBases::default()
        };
        let tile =
            normalize_card_art("CS2_029", CardArtKind::Tile, None, None, None).expect("tile");
        assert_eq!(
            card_art_upstream_urls_with(&tile, &bases),
            vec!["https://art.mirror.cn/hsjson/v1/tiles/CS2_029.png".to_string()]
        );
        let golden = render("CS2_029", 1, "zhCN", 256);
        assert_eq!(
            card_art_upstream_urls_with(&golden, &bases),
            vec![
                "https://fs.mirror.cn/cards/zhCN/512/CS2_029_golden.png".to_string(),
                "https://fs.mirror.cn/cards/zhCN/256/CS2_029_golden.png".to_string(),
            ]
        );
        assert_eq!(
            card_art_upstream_urls_with(&render("CS2_029", 0, "zhCN", 256), &bases),
            vec![
                "https://art.mirror.cn/hsjson/v1/render/latest/zhCN/256x/CS2_029.png".to_string(),
                "https://fs.mirror.cn/cards/zhCN/256/CS2_029.png".to_string(),
            ]
        );
    }

    /// 协议 URL 中的缓存键必须能被解析回同一张图。
    #[test]
    fn protocol_url_round_trips_through_cache_key() {
        let art = render("CS2_029", 0, "zhCN", 256);
        let url = format!("{CARD_ART_SCHEME}://{}.png", card_art_cache_key(&art));
        assert_eq!(url, "card-art://render/zhCN/256/CS2_029.png");
        let path = url.trim_start_matches("card-art://");
        assert_eq!(parse_card_art_key(path), Some(art));
    }
}
