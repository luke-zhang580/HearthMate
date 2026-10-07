//! 竞技场选秀悬浮层的展示投影（WASM 批 5 O-06，台账 `ir2/raw/C.md` §1.1）：本帧 `hs.arenaOffer` /
//! `hs.arenaRedraft` / 侧车状态 + 两项设置 → [`ArenaDraftVM`]（`AppState.arenaDraft`）。
//!
//! 契约形状在 `hm_contract::arena_draft`（`hm_core::arena_draft` 重导出），这里是唯一的判定入口
//! [`arena_draft_vm`]；宿主帧装配（`hm-app` 的 `compose_frame`）在选秀界面进行中且不在对局时每帧调一次。
//! TS 悬浮层本波照旧自己算（发布仍是 TS 悬浮层），WASM 悬浮层（批 5）读这里的结论。
//!
//! # TS → Rust 逐函数对照（`src/renderer/src/overlayConstructed/arena.ts` 除注明外）
//!
//! | TS | Rust |
//! | --- | --- |
//! | `arenaDraftMissReason`（五档原因） | `draft_miss_reason` |
//! | `arenaOfferStatsMissing`（IR-F-17） | `stats_missing` / `card_has_stats` |
//! | `arenaStatsMissReason` | `stats_miss_reason` |
//! | `renderArenaDraftMiss` 的 `refHint`（`原因 · arena.missRefHint`） | `stage_vm` 末支 |
//! | `arenaPackageScoreText` | `package_score_text` |
//! | `appendArenaPackageStat` 的数值 | `package_cell` |
//! | `arenaRedraftCandidates` + `arenaRedraftLine` | `redraft_hint` |
//! | `arenaOfferTip` | `offer_tip_parts` |
//! | `appendArenaStat` 的四格（含 `overlayMath.ts` `arenaImpactTone`） | `impact_cell` / `rate_cell` |
//! | `appendArenaCardHead` 的样本量（`shared/format.ts` `compactCount`） | `widget_vm` 的 `sample` / `compact_count` |
//! | `arenaDraftNote` | `stage_note` |
//! | `renderArenaDraftUnderCards`（`overlayMath.ts` `arenaOfferParentCards`、`withHead`） | `stage_vm` / `parent_cards` |
//! | `renderArenaRedraftStage` | `stage_vm` 的 redraft 支 |
//! | `renderArenaDraftListPanel` 的副标题 / 三支 / 行 | `list_vm` / `list_sub` / `row_vm` |
//! | `appendArenaRedraftSection` | `redraft_section` / `redraft_row` |
//! | `shared/overlay/panel.ts` `arenaOfferScoreLabel` | `score_label` |
//! | `shared/overlay/panel.ts` `arenaSynergyI18nKey` + `tOr` | `synergy_text` |
//!
//! 已在宿主的不再重复：胜率色阶（`ArenaOfferCard.wrTone`，WASM 批 1）、稀有度（`ArenaOfferCard.rarity`，IR2-E-19）、
//! 选秀判定（`arena_pick_score::{arena_draft_active, arena_draft_panel_visible}`，调用方用它决定给不给本 VM）。
//!
//! # 数字口径
//!
//! TS 用 `String(n)` / `Math.round` / `toFixed` 格式化；这里逐个对应 `js_num` / `js_round` / `js_to_fixed`
//! （`toFixed` 恰好一半时取大的那个，Rust `{:.N}` 取偶数——`52.25` 写 `52.3` 而不是 `52.2`）。宿主下发的
//! 胜率 / 影响值 / 评分都是有限数（`arena_pick_score` 只放行有限值），量级远小于 `1e21`，不涉及 JS 的指数写法。

use hm_core::arena_draft::{
    ArenaDraftListKind, ArenaDraftListVM, ArenaDraftRedraftRowVM, ArenaDraftRedraftVM,
    ArenaDraftRowVM, ArenaDraftStageKind, ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftVM,
    ArenaDraftWidgetVM, ArenaStatTone,
};
use hm_core::types::{
    ArenaOfferCard, ArenaOfferVM, ArenaRedraftCardVM, ArenaRedraftVM, ArenaStatContext,
    ArenaStatsMode, ArenaWrKind, MemReaderVM, UiText,
};

/// 提示 / 注记 / 建议行各段之间的分隔（TS `.join(' · ')`）。
const SEP: &str = " · ";

/// 舞台格没有值时写的字（TS `'—'`）。
const EMPTY_VALUE: &str = "—";

/// [`arena_draft_vm`] 的输入：本帧 `hs` 的三片 + 两项设置（帧装配从下发给渲染层的设置分片里读）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ArenaDraftInput<'a> {
    /// `hs.arenaOffer`
    pub offer: Option<&'a ArenaOfferVM>,
    /// `hs.arenaRedraft`
    pub redraft: Option<&'a ArenaRedraftVM>,
    /// `hs.memReader`
    pub mem_reader: Option<&'a MemReaderVM>,
    /// `settings.memoryReaderEnabled`（TS 按真值判：缺省按关）
    pub memory_reader_enabled: bool,
    /// `settings.cloudStatsEnabled !== false`（TS 只认显式的 `false`：缺省按开）
    pub cloud_stats_enabled: bool,
}

/// 本帧的竞技场选秀悬浮层展示（`AppState.arenaDraft`）。纯函数：同输入同输出、不读时钟。
///
/// 只回答「选秀界面在屏上时画什么」；给不给（选秀进行中且不在对局）由调用方按
/// `arena_pick_score::{arena_draft_active, arena_draft_panel_visible}` 判定。
#[must_use]
pub fn arena_draft_vm(input: &ArenaDraftInput<'_>) -> ArenaDraftVM {
    let redraft_hint = redraft_hint(input.redraft);
    ArenaDraftVM {
        stage: stage_vm(input, redraft_hint),
        list: list_vm(input),
    }
}

/* ───────────────────────── 舞台 ───────────────────────── */

/// 全屏舞台（TS `renderArenaDraftPanel` 的 `underCards` 分支）：三张父卡且有统计 → 评分格；三张父卡统计全缺 →
/// 原因胶囊（不带参考榜指引，那张榜吃同一份云统计）；没有三张父卡但重抽有可标的牌 → 建议行；
/// 否则 → 五档原因胶囊 + 主窗参考榜指引（F2-10）。
fn stage_vm(input: &ArenaDraftInput<'_>, redraft_hint: Option<UiText>) -> ArenaDraftStageVM {
    if let Some(offer) = input.offer {
        let parents = parent_cards(&offer.cards);
        if parents.len() == 3 {
            if stats_missing(&parents) {
                return ArenaDraftStageVM {
                    kind: ArenaDraftStageKind::Miss,
                    miss: Some(stats_miss_reason(input.cloud_stats_enabled)),
                    ..ArenaDraftStageVM::default()
                };
            }
            let with_head = parents
                .iter()
                .any(|c| c.low_data == Some(true) || c.n.is_some());
            return ArenaDraftStageVM {
                kind: ArenaDraftStageKind::Offer,
                cards: parents.iter().map(|c| widget_vm(c, with_head)).collect(),
                with_head,
                note: stage_note(offer),
                redraft: redraft_hint,
                miss: None,
            };
        }
    }
    if let Some(hint) = redraft_hint {
        return ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Redraft,
            redraft: Some(hint),
            ..ArenaDraftStageVM::default()
        };
    }
    ArenaDraftStageVM {
        kind: ArenaDraftStageKind::Miss,
        miss: Some(UiText::join(
            vec![draft_miss_reason(input), UiText::key("arena.missRefHint")],
            SEP,
        )),
        ..ArenaDraftStageVM::default()
    }
}

/// 直播三选一只取父卡（不含礼包子卡），最多 3 张（`overlayMath.ts` `arenaOfferParentCards`）。
fn parent_cards(cards: &[ArenaOfferCard]) -> Vec<&ArenaOfferCard> {
    cards
        .iter()
        .filter(|c| c.is_package_card != Some(true))
        .take(3)
        .collect()
}

/// 舞台上的一张父卡（`renderArenaDraftUnderCards` 循环体 + `appendArenaCardHead` + `appendArenaPackageStat`）。
fn widget_vm(card: &ArenaOfferCard, with_head: bool) -> ArenaDraftWidgetVM {
    // 整块提示：`[p.name || p.cardId, arenaOfferTip(p)].filter(Boolean).join(' · ')`——评分说明恒有第一段（胜率口径）
    let mut tip = vec![UiText::raw(display_name(&card.name, &card.card_id))];
    tip.extend(offer_tip_parts(card));
    ArenaDraftWidgetVM {
        card_id: card.card_id.clone(),
        recommended: card.recommended == Some(true),
        low_data: card.low_data == Some(true),
        tip: UiText::join(tip, SEP),
        // 格头左：舞台穿透、tip 弹不出，样本量直接写进格子（大样本压成 2.4k）
        sample: card
            .n
            .filter(|_| with_head)
            .map(|n| sample_text(compact_count(n))),
        stats: vec![
            impact_cell("arena.offerDrawnImpactLabel", card.drawn_impact),
            impact_cell("arena.offerDeckImpactLabel", card.deck_impact),
            rate_cell("arena.offerPickRateLabel", card.pick_rate),
            rate_cell("arena.offerPickRateHighLabel", card.pick_rate_high_wins),
        ],
        package: package_cell(card),
    }
}

/// 影响值格：有限值写两位小数并按正负零上色；否则「—」+ `is-empty`。
fn impact_cell(label_key: &str, value: Option<f64>) -> ArenaDraftStatVM {
    match value.filter(|v| v.is_finite()) {
        Some(v) => ArenaDraftStatVM {
            label: UiText::key(label_key),
            value: js_to_fixed(v, 2),
            tone: Some(impact_tone(v)),
        },
        None => ArenaDraftStatVM {
            label: UiText::key(label_key),
            value: EMPTY_VALUE.to_string(),
            tone: Some(ArenaStatTone::Empty),
        },
    }
}

/// 影响值色阶：正 / 负 / 零（`overlayMath.ts` `arenaImpactTone`）。
fn impact_tone(v: f64) -> ArenaStatTone {
    if v > 0.0 {
        ArenaStatTone::ImpactPos
    } else if v < 0.0 {
        ArenaStatTone::ImpactNeg
    } else {
        ArenaStatTone::ImpactMid
    }
}

/// 选取率格：有限值写一位小数加 `%`，否则「—」；`is-empty` 只看有没有值（TS `p.pickRate == null`）。
fn rate_cell(label_key: &str, value: Option<f64>) -> ArenaDraftStatVM {
    ArenaDraftStatVM {
        label: UiText::key(label_key),
        value: value.filter(|v| v.is_finite()).map_or_else(
            || EMPTY_VALUE.to_string(),
            |v| format!("{}%", js_to_fixed(v, 1)),
        ),
        tone: value.is_none().then_some(ArenaStatTone::Empty),
    }
}

/// 舞台下方注记（`arenaDraftNote`）：统计模式 · 样本口径（`global` 写「全职业样本」，职业表写「{职业} 职业样本」）。
fn stage_note(offer: &ArenaOfferVM) -> Option<UiText> {
    let ctx = match offer.stats_context {
        Some(ArenaStatContext::Global) => Some(UiText::key("arena.statsGlobal")),
        Some(ctx) => class_stats_text(ctx),
        None => None,
    };
    join_present([offer.stats_mode.map(mode_text), ctx])
}

/* ───────────────────────── 独立竞技场窗列表 ───────────────────────── */

/// 独立竞技场窗的列表面板（`renderArenaDraftListPanel`）：没有候选但有重抽参考 → 只给重抽分节；没有候选 →
/// 等待卡（五档原因）；有候选 → 逐行（统计全缺时顶上一行说明），重抽中尾部再接重抽分节。
fn list_vm(input: &ArenaDraftInput<'_>) -> ArenaDraftListVM {
    let cards = input.offer.map_or(&[][..], |o| o.cards.as_slice());
    let redraft = input.redraft.filter(|r| !r.cards.is_empty());
    let sub = list_sub(input.offer);
    if cards.is_empty() {
        return match redraft {
            Some(r) => ArenaDraftListVM {
                kind: ArenaDraftListKind::Redraft,
                sub,
                redraft: Some(redraft_section(r)),
                ..ArenaDraftListVM::default()
            },
            None => ArenaDraftListVM {
                kind: ArenaDraftListKind::Waiting,
                sub,
                waiting: Some(draft_miss_reason(input)),
                ..ArenaDraftListVM::default()
            },
        };
    }
    let all: Vec<&ArenaOfferCard> = cards.iter().collect();
    ArenaDraftListVM {
        kind: ArenaDraftListKind::Offer,
        sub,
        waiting: None,
        stats_miss: stats_missing(&all).then(|| stats_miss_reason(input.cloud_stats_enabled)),
        rows: cards.iter().map(row_vm).collect(),
        redraft: redraft.map(redraft_section),
    }
}

/// 列表副标题：统计模式 · 样本口径。与舞台注记差一处——职业表之外，只要有候选就写「全职业样本」
/// （TS `offer?.cards.length ? t('arena.statsGlobal') : ''`，`statsContext` 缺省时也写），没有候选时整句为空。
fn list_sub(offer: Option<&ArenaOfferVM>) -> Option<UiText> {
    let mode = offer.and_then(|o| o.stats_mode).map(mode_text);
    let ctx = match offer.and_then(|o| o.stats_context) {
        Some(ctx) if ctx != ArenaStatContext::Global => class_stats_text(ctx),
        _ if offer.is_some_and(|o| !o.cards.is_empty()) => Some(UiText::key("arena.statsGlobal")),
        _ => None,
    };
    join_present([mode, ctx])
}

/// 列表里的一行候选（`renderArenaDraftListPanel` 循环体）。
fn row_vm(card: &ArenaOfferCard) -> ArenaDraftRowVM {
    let right = if card.recommended == Some(true) {
        Some(UiText::key("arena.offerRecommended"))
    } else {
        score_label(card.rank_score).map(|label| fmt_n("arena.offerScore", label))
    };
    ArenaDraftRowVM {
        card_id: card.card_id.clone(),
        right,
        pct: card.wr.map(wr_text),
        tip: card.wr.map(|_| UiText::join(offer_tip_parts(card), SEP)),
        package: package_score_text(card),
    }
}

/// 重抽参考分节（`appendArenaRedraftSection`）。
fn redraft_section(redraft: &ArenaRedraftVM) -> ArenaDraftRedraftVM {
    ArenaDraftRedraftVM {
        sub: fmt_n("arena.redraftSub", redraft.replace_n.to_string()),
        rows: redraft.cards.iter().map(redraft_row).collect(),
    }
}

/// 重抽参考里的一行：右侧替换建议、分数格、整行提示。
fn redraft_row(card: &ArenaRedraftCardVM) -> ArenaDraftRedraftRowVM {
    let replace = card.replace_count.unwrap_or(0);
    let right = (replace > 0).then(|| {
        if card.count > 1 {
            fmt_n("arena.redraftReplaceN", replace.to_string())
        } else {
            UiText::key("arena.redraftReplace")
        }
    });
    let pct = card.score.filter(|s| s.is_finite()).map_or_else(
        || UiText::key("arena.redraftNoScore"),
        |s| UiText::raw(js_to_fixed(s, 1)),
    );
    let mut bits = Vec::new();
    if let Some(wr) = card.wr {
        bits.push(wr_text(wr));
    }
    if let Some(n) = card.n {
        bits.push(sample_text(n.to_string()));
    }
    if card.low_data == Some(true) {
        bits.push(UiText::key("arena.offerLowData"));
    }
    if replace > 0 {
        bits.push(UiText::key("arena.redraftTip"));
    }
    ArenaDraftRedraftRowVM {
        card_id: card.card_id.clone(),
        right,
        pct,
        tip: (!bits.is_empty()).then(|| UiText::join(bits, SEP)),
    }
}

/* ───────────────────────── 原因与共用文案 ───────────────────────── */

/// 选秀期没有可用候选时的原因（F2-10，`arenaDraftMissReason`）：按可操作性排——没开内存读取 → 权限被拒 →
/// 偏移可能失配 → 读不到候选 → 仍在等待。
fn draft_miss_reason(input: &ArenaDraftInput<'_>) -> UiText {
    let mr = input.mem_reader;
    let key = if !input.memory_reader_enabled {
        "overlay.arenaDraftNeedMemory"
    } else if mr.is_some_and(|m| m.access_denied == Some(true)) {
        "arena.missAccessDenied"
    } else if mr.is_some_and(|m| m.offsets_suspect == Some(true)) {
        "arena.missOffsets"
    } else if mr.is_some_and(|m| m.arena_miss.as_deref().is_some_and(|s| !s.is_empty())) {
        "arena.missNoCandidates"
    } else {
        "arena.offerWaiting"
    };
    UiText::key(key)
}

/// 统计全缺的原因（`arenaStatsMissReason`）：云统计关着 → 指向开关；开着 → 没拉到 / 本池无样本。
fn stats_miss_reason(cloud_stats_enabled: bool) -> UiText {
    UiText::key(if cloud_stats_enabled {
        "arena.statsMissNoData"
    } else {
        "arena.offerNeedCloud"
    })
}

/// 候选的统计是不是全缺（IR-F-17，`arenaOfferStatsMissing`）：一张都没有任何一项统计。空列表不算全缺。
fn stats_missing(cards: &[&ArenaOfferCard]) -> bool {
    !cards.is_empty() && cards.iter().all(|c| !card_has_stats(c))
}

/// 舞台四格、列表胜率 / 评分、整组分，任一项是有限数即「有统计」。
fn card_has_stats(card: &ArenaOfferCard) -> bool {
    [
        card.drawn_impact,
        card.deck_impact,
        card.pick_rate,
        card.pick_rate_high_wins,
        card.wr,
        card.rank_score,
        card.package_avg,
    ]
    .into_iter()
    .any(|v| v.is_some_and(f64::is_finite))
}

/// 评分说明（`arenaOfferTip`）的各段，按 TS 的顺序；空段不出（TS `.filter(Boolean)`）。
fn offer_tip_parts(card: &ArenaOfferCard) -> Vec<UiText> {
    let mut parts = vec![UiText::key(if card.wr_kind == Some(ArenaWrKind::Drawn) {
        "arena.refDrawnWr"
    } else {
        "arena.refDeckWr"
    })];
    if let Some(wr) = card.wr {
        parts.push(wr_text(wr));
    }
    if let Some(n) = card.n {
        parts.push(sample_text(n.to_string()));
    }
    if let Some(played) = card.played_wr {
        // `${t('arena.refPlayedWr')} ${Math.round(playedWr)}%${playedN != null ? ` (${playedN})` : ''}`
        let pct = js_num(js_round(played));
        let tail = match card.played_n {
            Some(played_n) => format!(" {pct}% ({played_n})"),
            None => format!(" {pct}%"),
        };
        parts.push(UiText::join(
            vec![UiText::key("arena.refPlayedWr"), UiText::raw(tail)],
            "",
        ));
    }
    if let Some(v) = card.pick_rate_impact {
        parts.push(fmt_n("arena.offerPickRateImpact", js_to_fixed(v, 1)));
    }
    if let Some(v) = card.projected_deck_score {
        parts.push(fmt_n("arena.offerProjected", js_to_fixed(v, 1)));
    }
    if let Some(label) = score_label(card.rank_score) {
        parts.push(fmt_n("arena.offerScore", label));
    }
    // TS `p.deckAdj ? …`：0 与 NaN 不出
    if let Some(adj) = card.deck_adj.filter(|a| *a != 0.0 && !a.is_nan()) {
        parts.push(fmt_n("arena.offerDeckAdj", js_num(adj)));
    }
    if let Some(synergies) = card.synergies.as_ref().filter(|s| !s.is_empty()) {
        let names = synergies.iter().map(|s| synergy_text(s.as_str())).collect();
        parts.push(UiText::with_vars(
            "arena.offerSynergy",
            [("n", UiText::join(names, ", "))],
        ));
    }
    if card.low_data == Some(true) {
        parts.push(UiText::key("arena.offerLowDeckSampleTip"));
    }
    if let Some(package) = package_score_text(card) {
        parts.push(package);
    }
    parts
}

/// 协同标签（`arenaSynergyI18nKey` + `tOr`）：`RELATED` 有专门的键，其余种族走 `race.*`，缺键写原 slug。
fn synergy_text(slug: &str) -> UiText {
    let key = if slug == "RELATED" {
        "arena.synergy.RELATED".to_string()
    } else {
        format!("race.{slug}")
    };
    UiText::key(key).or_missing(UiText::raw(slug))
}

/// 整组分的两个数与「部分组员有数据」的 `m/n`（`arenaPackageScoreText` / `appendArenaPackageStat` 共用）；
/// 没有整组分（普通三选一 / 子卡）时 `None`。
fn package_numbers(card: &ArenaOfferCard) -> Option<(String, String, Option<String>)> {
    let avg = card.package_avg.filter(|v| v.is_finite())?;
    let min = card.package_min.unwrap_or(avg);
    let partial = match (card.package_scored, card.package_size) {
        (Some(scored), Some(size)) if scored < size => Some(format!("{scored}/{size}")),
        _ => None,
    };
    Some((js_to_fixed(avg, 1), js_to_fixed(min, 1), partial))
}

/// 列表行尾 / 提示末段的整组分：「整组 均 55.2 · 低 51.0」，部分组员有数据时补「 · 3/4」。
fn package_score_text(card: &ArenaOfferCard) -> Option<UiText> {
    let (avg, min, partial) = package_numbers(card)?;
    let text = UiText::with_vars(
        "arena.packageScore",
        [("avg", UiText::raw(avg)), ("min", UiText::raw(min))],
    );
    Some(match partial {
        Some(partial) => UiText::join(vec![text, UiText::raw(partial)], SEP),
        None => text,
    })
}

/// 舞台整组分格的数值：`52.3 / 47.0`，部分组员有数据时补 ` · 2/3`。
fn package_cell(card: &ArenaOfferCard) -> Option<String> {
    let (avg, min, partial) = package_numbers(card)?;
    Some(match partial {
        Some(partial) => format!("{avg} / {min}{SEP}{partial}"),
        None => format!("{avg} / {min}"),
    })
}

/// 重抽建议行（`arenaRedraftCandidates` + `arenaRedraftLine`）：标了「可考虑替换」的牌按分从低到高，
/// 一张两份只标一份时写「×1」；没有可标的牌时 `None`。
fn redraft_hint(redraft: Option<&ArenaRedraftVM>) -> Option<UiText> {
    let names: Vec<String> = redraft?
        .cards
        .iter()
        .filter_map(|c| {
            let replace = c.replace_count.filter(|n| *n > 0)?;
            let name = display_name(&c.name, &c.card_id);
            Some(if c.count > 1 {
                format!("{name} ×{replace}")
            } else {
                name
            })
        })
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(UiText::with_vars(
        "arena.redraftHint",
        [("names", UiText::raw(names.join(SEP)))],
    ))
}

/// 统计模式标签（`arena.mode.normal` / `arena.mode.underground`）。
fn mode_text(mode: ArenaStatsMode) -> UiText {
    UiText::key(match mode {
        ArenaStatsMode::Normal => "arena.mode.normal",
        ArenaStatsMode::Underground => "arena.mode.underground",
    })
}

/// 职业分表的样本口径：「{职业} 职业样本」（职业名 `class.<大写>`）；`global` 不在这里写。
fn class_stats_text(ctx: ArenaStatContext) -> Option<UiText> {
    let class_key = match ctx {
        ArenaStatContext::Global => return None,
        ArenaStatContext::Deathknight => "class.DEATHKNIGHT",
        ArenaStatContext::Demonhunter => "class.DEMONHUNTER",
        ArenaStatContext::Druid => "class.DRUID",
        ArenaStatContext::Hunter => "class.HUNTER",
        ArenaStatContext::Mage => "class.MAGE",
        ArenaStatContext::Paladin => "class.PALADIN",
        ArenaStatContext::Priest => "class.PRIEST",
        ArenaStatContext::Rogue => "class.ROGUE",
        ArenaStatContext::Shaman => "class.SHAMAN",
        ArenaStatContext::Warlock => "class.WARLOCK",
        ArenaStatContext::Warrior => "class.WARRIOR",
    };
    Some(UiText::with_vars(
        "arena.statsClass",
        [("klass", UiText::key(class_key))],
    ))
}

/// 有的几段以 ` · ` 连接；一段都没有时 `None`（TS `bits.filter(Boolean)` 后为空）。
fn join_present<const N: usize>(bits: [Option<UiText>; N]) -> Option<UiText> {
    let bits: Vec<UiText> = bits.into_iter().flatten().collect();
    (!bits.is_empty()).then(|| UiText::join(bits, SEP))
}

/// `p.name || p.cardId`。
fn display_name(name: &str, card_id: &str) -> String {
    if name.is_empty() { card_id } else { name }.to_string()
}

/// `fmt(key, { n })`，`n` 是宿主已格式化好的数字串。
fn fmt_n(key: &str, n: String) -> UiText {
    UiText::with_vars(key, [("n", UiText::raw(n))])
}

/// `fmt('cloud.wr', { n: Math.round(wr) })`。
fn wr_text(wr: f64) -> UiText {
    fmt_n("cloud.wr", js_num(js_round(wr)))
}

/// `fmt('meta.sampleN', { n })`。
fn sample_text(n: String) -> UiText {
    fmt_n("meta.sampleN", n)
}

/// 评分标签（`arenaOfferScoreLabel`）：有限的 `rankScore` 写一位小数。
fn score_label(rank_score: Option<f64>) -> Option<String> {
    rank_score
        .filter(|s| s.is_finite())
        .map(|s| js_to_fixed(s, 1))
}

/* ───────────────────────── JS 数字口径 ───────────────────────── */

/// 大样本压缩成 1.2k / 3.4M（`shared/format.ts` `compactCount`）；不足 1000 原样写整数。
fn compact_count(n: i64) -> String {
    let x = n as f64;
    let short = |v: f64, unit: &str| {
        let text = js_to_fixed(v, 1);
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    if x.abs() >= 1_000_000.0 {
        short(x / 1_000_000.0, "M")
    } else if x.abs() >= 1000.0 {
        short(x / 1000.0, "k")
    } else {
        n.to_string()
    }
}

/// JS `String(n)`：整数不带 `.0`、小数取最短往返表示（Rust `f64` 的 `Display` 同口径，量级 < 1e21 时）；
/// `-0` 写 `0`，非有限值照 JS 写 `NaN` / `Infinity`。
fn js_num(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    format!("{x}")
}

/// JS `Math.round`：恰好一半时朝 +∞（`Math.round(-2.5) === -2`；Rust `round` 是远离 0）。
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// JS `Number.prototype.toFixed(digits)`（`digits` ≤ 20）。
///
/// 与 Rust `format!("{:.N}")` 只差在**恰好一半**：两者都按二进制值的精确十进制展开取最近，平局时 JS 取绝对值
/// 更大的那个（`(0.25).toFixed(1) === "0.3"`），Rust 取偶数（`"0.2"`）。平局只在 `|x|·10^d` 精确等于 `k + 0.5`
/// 时出现——乘法用 `mul_add` 验证无舍入，避免把 `0.35`（实为 0.34999…）这类「乘出来恰好 .5」的值误判为平局。
/// 口径同 `hm-ui` 的 `pages::to_fixed`。
fn js_to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() {
        return js_num(x);
    }
    let abs = x.abs();
    let scale = 10_f64.powi(i32::try_from(digits).unwrap_or(0));
    let scaled = abs * scale;
    let exact = abs.mul_add(scale, -scaled) == 0.0;
    let body = if exact && (scaled - scaled.floor()) == 0.5 {
        format!("{:.*}", digits, (scaled.floor() + 1.0) / scale)
    } else {
        format!("{abs:.digits$}")
    };
    // JS 对负数先取绝对值再补 `-`；舍入后为 0 的负数也保留符号（`(-0.04).toFixed(1) === "-0.0"`），只有 `-0` 本身写 `0.0`
    if x < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}
