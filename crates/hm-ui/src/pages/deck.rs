//! M-03 实时卡组页（对照 `src/renderer/src/appDeck.ts`；对阵分布对照 `appDeckLib.ts` 的
//! `renderDeckMatchup` + `appMatches/charts.ts` 的 `renderBarSummary`）。
//!
//! DOM 与 `src/renderer/index.html` 的 `#tab-deck` 逐元素对应：左栏卡组信息 / 空态 / 牌表，右栏导入我方 /
//! 对手卡组与本套对阵。TS 的「结构 / 数值两级指纹 + 原位 patch」在这里由 `Memo`（帧切片按值比较，
//! 无关字段变化不重建）与细粒度闭包代替。
//!
//! 与 TS 的有意差异（报告里逐条列出）：
//! - 分析 / 战绩统计缓存是页内 `thread_local`（TS 是 `appDeckLib` 的模块级 Map，卡组库页共用；卡组库批 2 才迁移）；
//! - 按钮 loading 态只切 `.is-loading` 与 `disabled`，不先量宽写 `min-width`（CSP 下只能走 CSSOM，批 2 随 feedback 统一）。

use std::cell::RefCell;
use std::collections::HashMap;

use hm_contract::ipc::{DeckStats, DeckStatsReply, IpcReply, IpcResult};
use hm_contract::types::{
    AppState, CardVM, CreatedCardVM, DeckAnalysis, DeckRunes, DeckSource, DeckVM,
    MatchSummaryBucket,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::de::IgnoredAny;
use serde::Serialize;

use super::{
    chip, icon, js_num, js_round, klass_tile, note, scroll_into_view, t_enum, tip_kv_attrs,
    tone_shape, wire, wire_str, wr_shape, wr_tone, NoArgs, NoteTone,
};
use crate::app::{use_app, Tab};
use crate::bridge;
use crate::components::card_row::{CardRow, CardRowData};
use crate::feedback::{confirm, toast, ConfirmSpec, ToastKind};
use crate::i18n::Tr;

/* ───────────────────────── 帧切片 ───────────────────────── */

/// 卡组页从整帧里读的字段（按值比较：热帧里别的字段变了不重建本页）。
#[derive(Clone, Debug, Default, PartialEq)]
struct DeckFrame {
    /// 首帧已到（此前保持 index.html 的静态初值：`#deck-meta` 写「—」）
    ready: bool,
    deck: Option<DeckVM>,
    game_type: Option<String>,
    /// 当前是竞技场局（宿主 `GameVM.isArena`，w1-host @ `3d880077`）：卡组名为空时回退到模式名
    is_arena: bool,
    my_class: Option<String>,
    format_type: Option<String>,
    /// `deckMetaInMatch(inGame, !!result)`：对局中或结算画面
    in_match: bool,
    /// 分析缓存键前缀 = 卡库代次（D1-16：状态 / 语言 / 张数 / build 任一换代，旧分析自然落空）
    db_gen: String,
    matches_revision: i64,
    opp_deck_imported: bool,
}

impl DeckFrame {
    fn of(state: Option<&AppState>) -> Self {
        let Some(s) = state else {
            return Self::default();
        };
        let db = &s.cards_db;
        Self {
            ready: true,
            deck: s.deck.clone(),
            game_type: s.game.game_type.clone(),
            is_arena: wire(&s.game.is_arena).as_bool().unwrap_or(false),
            my_class: s.game.my_class.clone(),
            format_type: s.game.format_type.clone(),
            in_match: s.game.in_game || s.game.result.as_deref().is_some_and(|r| !r.is_empty()),
            db_gen: format!(
                "{:?}:{}:{}:{}",
                db.status,
                db.locale,
                db.count,
                db.build.map(|b| b.to_string()).unwrap_or_default()
            ),
            matches_revision: s.matches_revision,
            opp_deck_imported: s.opp.deck_imported,
        }
    }

    /// 无卡组的空态（首帧到了且 `deck` 为 null）。
    fn empty(&self) -> bool {
        self.ready && self.deck.is_none()
    }

    fn code(&self) -> Option<&str> {
        self.deck
            .as_ref()?
            .code
            .as_deref()
            .filter(|c| !c.is_empty())
    }

    fn analysis_key(&self) -> Option<String> {
        self.code().map(|code| format!("{}|{code}", self.db_gen))
    }

    fn manual_deck(&self) -> bool {
        self.deck
            .as_ref()
            .is_some_and(|d| d.source == DeckSource::Manual)
    }
}

/* ───────────────────────── 分析 / 战绩统计缓存 ───────────────────────── */

/// 分析缓存上限（TS `DECK_ANALYSIS_CACHE_MAX`）。
const ANALYSIS_CACHE_MAX: usize = 128;

#[derive(Debug)]
struct DeckCaches {
    /// 卡库代次 + 卡组码 → 分析（`None` = 分析失败 / 解不出，同 TS `rememberDeckAnalysis(code, null)`）
    analysis: HashMap<String, Option<DeckAnalysis>>,
    /// 插入序（有界淘汰）
    analysis_order: Vec<String>,
    analysis_inflight: Vec<String>,
    /// `卡组码\0卡组名` → (统计, 取到时的 matchesRevision)
    stats: HashMap<String, (DeckStats, i64)>,
    /// 统计失败的键 → 失败时的 matchesRevision；同一修订内不再自动重发
    stats_failed: HashMap<String, i64>,
    stats_inflight: Vec<String>,
    /// 上次核对时的 matchesRevision（变了只作废失败记忆，旧值照常显示，IR2-H-02）
    stats_store_rev: i64,
}

impl Default for DeckCaches {
    fn default() -> Self {
        Self {
            analysis: HashMap::new(),
            analysis_order: Vec::new(),
            analysis_inflight: Vec::new(),
            stats: HashMap::new(),
            stats_failed: HashMap::new(),
            stats_inflight: Vec::new(),
            stats_store_rev: -1,
        }
    }
}

thread_local! {
    static CACHES: RefCell<DeckCaches> = RefCell::new(DeckCaches::default());
}

/// `setBounded`：重写已有键先删后插（成为最新），超上限按插入序丢最旧。
fn remember_bounded<V>(
    map: &mut HashMap<String, V>,
    order: &mut Vec<String>,
    key: String,
    value: V,
    cap: usize,
) {
    let cap = cap.max(1);
    order.retain(|k| k != &key);
    order.push(key.clone());
    map.insert(key, value);
    while order.len() > cap {
        let oldest = order.remove(0);
        map.remove(&oldest);
    }
}

/// 已缓存且成功的分析（TS `hasDeckAnalysis(code) && peekDeckAnalysis(code)`）。
fn cached_analysis(frame: &DeckFrame) -> Option<DeckAnalysis> {
    let key = frame.analysis_key()?;
    CACHES.with_borrow(|c| c.analysis.get(&key).cloned().flatten())
}

fn stats_key(code: &str, name: &str) -> String {
    format!("{code}\u{0}{name}")
}

/// 当前可显示的统计与失败标记（在途时返回旧值；TS `ensureDeckStats` 的读半边）。
fn cached_stats(deck: &DeckVM) -> (Option<DeckStats>, bool) {
    let Some(code) = deck.code.as_deref().filter(|c| !c.is_empty()) else {
        return (None, false);
    };
    let key = stats_key(code, &deck.name);
    CACHES.with_borrow(|c| {
        (
            c.stats.get(&key).map(|(s, _)| s.clone()),
            c.stats_failed.contains_key(&key),
        )
    })
}

#[derive(Debug, Serialize)]
struct CodeArgs {
    code: String,
}

#[derive(Debug, Serialize)]
struct TextArgs {
    text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeckStatsQuery {
    deck_code: String,
    deck_name: String,
}

#[derive(Debug, Serialize)]
struct DeckStatsArgs {
    payload: DeckStatsQuery,
}

/// 分析缓存未命中时发一次 `analyze-deck`，回包到了按版本号补渲染（TS `renderDeckContentInner` 开头）。
fn start_analysis(frame: Memo<DeckFrame>, analysis_rev: RwSignal<u64>) {
    Effect::new(move |_| {
        let Some((key, code)) = frame.with(|f| f.analysis_key().zip(f.code().map(str::to_owned)))
        else {
            return;
        };
        let start = CACHES.with_borrow_mut(|c| {
            if c.analysis.contains_key(&key) || c.analysis_inflight.contains(&key) {
                return false;
            }
            c.analysis_inflight.push(key.clone());
            true
        });
        if !start {
            return;
        }
        spawn_local(async move {
            let res: Result<Option<DeckAnalysis>, _> =
                bridge::cmd("analyze_deck", &CodeArgs { code }).await;
            let value = res.ok().flatten();
            CACHES.with_borrow_mut(|c| {
                c.analysis_inflight.retain(|k| k != &key);
                let DeckCaches {
                    analysis,
                    analysis_order,
                    ..
                } = c;
                remember_bounded(analysis, analysis_order, key, value, ANALYSIS_CACHE_MAX);
            });
            analysis_rev.update(|n| *n += 1);
        });
    });
}

/// 本套对阵的统计按需补取（TS `ensureDeckStats` 的取数半边）：缺失或 matchesRevision 过期时发一次
/// `get-deck-stats`；回包数字没变不触发重建（IR2-H-02）。
fn start_stats(frame: Memo<DeckFrame>, stats_rev: RwSignal<u64>) {
    Effect::new(move |_| {
        let Some((code, name, rev)) = frame.with(|f| {
            let deck = f.deck.as_ref()?;
            let code = deck.code.clone().filter(|c| !c.is_empty())?;
            Some((code, deck.name.clone(), f.matches_revision))
        }) else {
            return;
        };
        let key = stats_key(&code, &name);
        let (start, cleared) = CACHES.with_borrow_mut(|c| {
            let mut cleared = false;
            if c.stats_store_rev != rev {
                cleared = !c.stats_failed.is_empty();
                c.stats_failed.clear();
                c.stats_store_rev = rev;
            }
            let fresh = c.stats.get(&key).is_some_and(|(_, r)| *r == rev);
            if fresh || c.stats_failed.contains_key(&key) || c.stats_inflight.contains(&key) {
                return (false, cleared);
            }
            c.stats_inflight.push(key.clone());
            (true, cleared)
        });
        if cleared {
            stats_rev.update(|n| *n += 1);
        }
        if !start {
            return;
        }
        spawn_local(async move {
            let args = DeckStatsArgs {
                payload: DeckStatsQuery {
                    deck_code: code,
                    deck_name: name,
                },
            };
            let res: Result<IpcReply<DeckStatsReply>, _> =
                bridge::cmd("get_deck_stats", &args).await;
            let changed = CACHES.with_borrow_mut(|c| {
                c.stats_inflight.retain(|k| k != &key);
                match res {
                    Ok(IpcReply::Data(reply)) => {
                        c.stats_failed.remove(&key);
                        let prev = c.stats.insert(key.clone(), (reply.stats.clone(), rev));
                        prev.map(|(s, _)| s).as_ref() != Some(&reply.stats)
                    }
                    _ => {
                        c.stats_failed.insert(key.clone(), rev);
                        true
                    }
                }
            });
            if changed {
                stats_rev.update(|n| *n += 1);
            }
        });
    });
}

/* ───────────────────────── 纯函数：元信息行 ───────────────────────── */

/// `DeckVM.source` 三态文案（P3：`none` 不能说成「自动检测」）。
fn source_label(tr: Tr, source: DeckSource) -> String {
    match source {
        DeckSource::Manual => tr.t("deck.source.manual")(),
        DeckSource::Auto => tr.t("deck.source.auto")(),
        DeckSource::None => tr.t("deck.source.none")(),
    }
}

/// 卡组初始总张数（`deckInitialTotal`）。
fn initial_total(cards: &[CardVM]) -> i64 {
    cards.iter().map(|c| c.initial).sum()
}

/// 卡组名展示（`displayDeckName`）：有字用原名；竞技场局（宿主 `isArena`）无名时用模式名 `gt.<gameType>`
/// （缺译回原文）；否则「我的卡组」。
fn display_deck_name(tr: Tr, name: &str, game_type: Option<&str>, is_arena: bool) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let arena = is_arena
        .then(|| tr.enum_or_empty("gt", game_type))
        .filter(|label| !label.is_empty());
    arena.unwrap_or_else(|| tr.t("overlay.myDeck")())
}

/// DK 三系符文 chip（`mkRuneChips`）：`(系类名, 文案)` 逐枚 + 整组悬停说明；无符文需求返回 `None`。
fn rune_chips(tr: Tr, runes: &DeckRunes) -> Option<(Vec<(&'static str, String)>, String)> {
    if runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0 {
        return None;
    }
    let items = [
        ("blood", tr.t("rune.blood")(), runes.blood),
        ("frost", tr.t("rune.frost")(), runes.frost),
        ("unholy", tr.t("rune.unholy")(), runes.unholy),
    ];
    let mut chips = Vec::new();
    for (cls, label, n) in &items {
        for _ in 0..(*n).max(0) {
            chips.push((*cls, label.clone()));
        }
    }
    let tip = items
        .iter()
        .filter(|(_, _, n)| *n > 0)
        .map(|(_, label, n)| format!("{label} {n}"))
        .collect::<Vec<_>>()
        .join(" · ");
    Some((chips, tip))
}

/// `.deck-meta-rest` 里的一项（`fillDeckMetaRest` 的序列）。
#[derive(Clone, Debug, PartialEq)]
enum MetaItem {
    /// `.chip [extra]`；`klass` 有值时前置 16px 职业 tile
    Chip {
        text: String,
        extra: &'static str,
        klass: Option<String>,
    },
    /// 尘成本：`i-sparkle` + 数字，悬停「尘」
    Dust { text: String, tip: String },
    /// DK 符文 `.rune-chip` 组
    Runes {
        chips: Vec<(&'static str, String)>,
        tip: String,
    },
    /// 本机战绩：W-L 胶囊 + 胜率形状
    Record {
        wl: String,
        shape: &'static str,
        rate: String,
        tip: String,
    },
}

fn plain_chip(text: String) -> MetaItem {
    MetaItem::Chip {
        text,
        extra: "",
        klass: None,
    }
}

/// 元信息 chip 序列（`fillDeckMetaRest`）：来源 / 职业 / 格式 / 张数或剩余 + 手牌 / 尘 / 符文 / 战绩。
fn deck_meta_items(
    tr: Tr,
    frame: &DeckFrame,
    deck: &DeckVM,
    analysis: Option<&DeckAnalysis>,
) -> Vec<MetaItem> {
    let mut items = vec![MetaItem::Chip {
        text: source_label(tr, deck.source),
        extra: if deck.source == DeckSource::None {
            "unknown"
        } else {
            ""
        },
        klass: None,
    }];
    if let Some(klass) = frame.my_class.as_deref().filter(|k| !k.is_empty()) {
        items.push(MetaItem::Chip {
            text: t_enum(tr, "class", Some(klass)),
            extra: "",
            klass: Some(klass.to_owned()),
        });
    }
    if let Some(ft) = frame.format_type.as_deref().filter(|f| !f.is_empty()) {
        items.push(plain_chip(t_enum(tr, "ft", Some(ft))));
    }
    if frame.in_match {
        items.push(plain_chip(tr.fmt_plural(
            "deck.remaining",
            deck.total_remaining,
            &[],
        )));
        let hand = deck.hand_size.to_string();
        items.push(plain_chip(tr.fmt("deck.hand", &[("n", hand.as_str())])));
    } else {
        items.push(plain_chip(tr.fmt_plural(
            "deck.cards",
            initial_total(&deck.cards),
            &[],
        )));
    }
    if let Some(a) = analysis {
        items.push(MetaItem::Dust {
            text: a.dust.to_string(),
            tip: tr.t("analysis.dust")(),
        });
        if let Some((chips, tip)) = rune_chips(tr, &a.runes) {
            items.push(MetaItem::Runes { chips, tip });
        }
    }
    if let Some(r) = &deck.record {
        let (w, l, rate) = (r.w.to_string(), r.l.to_string(), js_num(r.rate));
        items.push(MetaItem::Record {
            wl: tr.fmt("arena.record", &[("w", w.as_str()), ("l", l.as_str())]),
            // 形状通道读宿主色阶 `DeckRecord.rateTone`（w1-host @ `3d880077`），不在前端比阈值
            shape: wire_str(&r.rate_tone).map_or("neutral", |t| tone_shape(&t)),
            rate: tr.fmt("cloud.wr", &[("n", rate.as_str())]),
            tip: tr.fmt(
                "decklib.record",
                &[
                    ("w", w.as_str()),
                    ("l", l.as_str()),
                    ("rate", rate.as_str()),
                ],
            ),
        });
    }
    items
}

/// 元信息行的读屏整句（`deckMetaRestText(deck).trim()`，挂在 `.deck-meta-rest` 的 aria-label）。
fn deck_meta_aria(
    tr: Tr,
    frame: &DeckFrame,
    deck: &DeckVM,
    analysis: Option<&DeckAnalysis>,
) -> String {
    let mut parts = vec![source_label(tr, deck.source)];
    if frame.in_match {
        parts.push(tr.fmt_plural("deck.remaining", deck.total_remaining, &[]));
        let hand = deck.hand_size.to_string();
        parts.push(tr.fmt("deck.hand", &[("n", hand.as_str())]));
    } else {
        parts.push(tr.fmt_plural("deck.cards", initial_total(&deck.cards), &[]));
    }
    if let Some(a) = analysis {
        parts.push(format!("{} {}", tr.t("analysis.dust")(), a.dust));
        let runes = &a.runes;
        if runes.blood > 0 || runes.frost > 0 || runes.unholy > 0 {
            let mut bits = Vec::new();
            if runes.blood > 0 {
                bits.push(format!("{}{}", tr.t("rune.blood")(), runes.blood));
            }
            if runes.frost > 0 {
                bits.push(format!("{}{}", tr.t("rune.frost")(), runes.frost));
            }
            if runes.unholy > 0 {
                bits.push(format!("{}{}", tr.t("rune.unholy")(), runes.unholy));
            }
            parts.push(bits.join(" "));
        }
    }
    if let Some(r) = &deck.record {
        let (w, l, rate) = (r.w.to_string(), r.l.to_string(), js_num(r.rate));
        parts.push(tr.fmt(
            "decklib.record",
            &[
                ("w", w.as_str()),
                ("l", l.as_str()),
                ("rate", rate.as_str()),
            ],
        ));
    }
    parts.join(" · ")
}

/* ───────────────────────── 纯函数：牌表 ───────────────────────── */

/// 品质白名单（`premiumTier`）：仅 1/2/3 有效。
fn premium_tier(premium: Option<i64>) -> u8 {
    match premium {
        Some(1) => 1,
        Some(2) => 2,
        Some(3) => 3,
        _ => 0,
    }
}

fn card_id_opt(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_owned())
}

/// `#deck-cards` 里的一项。
#[derive(Clone, Debug, PartialEq)]
enum ListItem {
    /// 卡牌行；`main` = 主列表行（`data-deck-main="1"`，区别于备牌 / 衍生行）
    Row { data: Box<CardRowData>, main: bool },
    /// 备牌 / 获得洗入分隔（`.deck-sep.sep`）
    Sep(String),
    /// 「未知牌 ×N」行（`buildUnknownRow`）
    Unknown(i64),
}

fn main_row(c: &CardVM) -> CardRowData {
    CardRowData {
        cost: c.cost as i32,
        name: c.name.clone(),
        right: format!("×{}", c.remaining),
        card_id: card_id_opt(&c.card_id),
        rarity: c.rarity.clone(),
        depleted: c.remaining == 0,
        premium: premium_tier(c.premium),
        ..CardRowData::default()
    }
}

fn sideboard_row(c: &CardVM) -> CardRowData {
    CardRowData {
        cost: c.cost as i32,
        name: c.name.clone(),
        right: format!("×{}", c.remaining),
        card_id: card_id_opt(&c.card_id),
        rarity: c.rarity.clone(),
        ..CardRowData::default()
    }
}

fn created_row(c: &CreatedCardVM) -> CardRowData {
    CardRowData {
        cost: c.cost as i32,
        name: c.name.clone(),
        right: format!("×{}", c.count),
        card_id: card_id_opt(&c.card_id),
        ..CardRowData::default()
    }
}

/// 牌表序列（`renderDeckContentInner` 的列表段）：主列表 → 各备牌区（分隔 + 行）→ 衍生 / 未知（分隔 + 行）。
fn deck_list_items(tr: Tr, deck: &DeckVM) -> Vec<ListItem> {
    let mut items: Vec<ListItem> = deck
        .cards
        .iter()
        .map(|c| ListItem::Row {
            data: Box::new(main_row(c)),
            main: true,
        })
        .collect();
    for g in &deck.sideboards {
        items.push(ListItem::Sep(format!(
            "{} · {}",
            g.owner_name,
            tr.t("deck.sideboard")()
        )));
        items.extend(g.cards.iter().map(|c| ListItem::Row {
            data: Box::new(sideboard_row(c)),
            main: false,
        }));
    }
    if !deck.created_cards.is_empty() || deck.unknown_count > 0 {
        items.push(ListItem::Sep(tr.t("overlay.created")()));
        items.extend(deck.created_cards.iter().map(|c| ListItem::Row {
            data: Box::new(created_row(c)),
            main: false,
        }));
        if deck.unknown_count > 0 {
            items.push(ListItem::Unknown(deck.unknown_count));
        }
    }
    items
}

/* ───────────────────────── 纯函数：本套对阵 ───────────────────────── */

/// 样本不足阈值（`appMatches/ui.ts` 的 `SAMPLE_MIN`）。
const SAMPLE_MIN: i64 = 200;

/// 对阵分布的一行（`appendBarRow`）。
#[derive(Clone, Debug, PartialEq)]
struct BarRow {
    /// 大写职业键（`_` 未知职业不挂 tile）
    klass: Option<String>,
    label: String,
    /// 胜率百分比整数（`round(w / (w + l) × 100)`，无决出局为 0）
    rate: i64,
    text: String,
    kv: Vec<(String, String)>,
}

/// 桶直出的横条榜（`renderBarSummary`，按局数降序、同数保持宿主顺序）。
fn bar_rows<'a>(
    tr: Tr,
    groups: impl Iterator<Item = (&'a String, &'a MatchSummaryBucket)>,
) -> Vec<BarRow> {
    let mut entries: Vec<(&String, &MatchSummaryBucket)> = groups.collect();
    entries.sort_by_key(|a| std::cmp::Reverse(a.1.total));
    entries
        .into_iter()
        .map(|(key, bucket)| {
            let decided = bucket.w + bucket.l;
            let rate = if decided > 0 {
                js_round(bucket.w as f64 / decided as f64 * 100.0) as i64
            } else {
                0
            };
            let unknown = key == "_";
            let label = if unknown {
                tr.t("misc.unknown")()
            } else {
                t_enum(tr, "class", Some(key.as_str()))
            };
            let (w, l, r) = (bucket.w.to_string(), bucket.l.to_string(), rate.to_string());
            let text = tr.fmt(
                "matches.barLine",
                &[("w", w.as_str()), ("l", l.as_str()), ("rate", r.as_str())],
            );
            let mut kv = vec![
                (tr.t("matches.filter.won")(), w.clone()),
                (tr.t("matches.filter.lost")(), l.clone()),
                (tr.t("matches.metric.winrate")(), format!("{rate}%")),
            ];
            if bucket.total > 0 && bucket.total < SAMPLE_MIN {
                let n = bucket.total.to_string();
                kv.push((
                    tr.t("state.lowSample")(),
                    tr.fmt("state.sampleN", &[("n", n.as_str())]),
                ));
            }
            BarRow {
                klass: (!unknown).then(|| key.to_ascii_uppercase()),
                label,
                rate,
                text,
                kv,
            }
        })
        .collect()
}

/// 本套对阵卡片内容（`renderDeckMatchup`）。
#[derive(Clone, Debug, PartialEq)]
enum Matchup {
    /// 什么都不画（无卡组 / 统计在途 / 统计失败——失败的出口在卡组库行上）
    Nothing,
    /// 空态 `.note.info`「还没有对局」
    Empty,
    Bars {
        rows: Vec<BarRow>,
        /// 标题右侧样本数槽 `#deck-matchup-sample`
        sample: String,
        /// 末尾口径说明（活动集上限）
        scope: String,
    },
}

fn matchup_model(
    tr: Tr,
    deck: Option<&DeckVM>,
    stats: Option<&DeckStats>,
    failed: bool,
) -> Matchup {
    let Some(deck) = deck else {
        return Matchup::Nothing;
    };
    if deck.code.as_deref().is_none_or(str::is_empty) {
        return Matchup::Empty;
    }
    let Some(stats) = stats.filter(|_| !failed) else {
        return Matchup::Nothing;
    };
    if stats.by_opp.is_empty() {
        return Matchup::Empty;
    }
    let sample = if stats.by_name_count > 0 {
        let k = stats.by_name_count.to_string();
        tr.fmt_plural(
            "deck.matchupSampleByName",
            stats.total,
            &[("k", k.as_str())],
        )
    } else {
        tr.fmt_plural("deck.matchupSample", stats.total, &[])
    };
    let limit = stats.active_limit.to_string();
    Matchup::Bars {
        rows: bar_rows(tr, stats.by_opp.iter()),
        sample,
        scope: tr.fmt("stats.activeScope", &[("n", limit.as_str())]),
    }
}

/// 导入失败文案按宿主原因码分（`deckImportErrText`，IR-E-15）。
fn import_err_text(tr: Tr, error: Option<&str>) -> String {
    if error == Some("unavailable") {
        tr.t("deck.import.unavailable")()
    } else {
        tr.t("deck.import.err")()
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

fn meta_item_view(item: MetaItem) -> AnyView {
    match item {
        MetaItem::Chip {
            text,
            extra,
            klass: Some(klass),
        } => {
            let class = if extra.is_empty() {
                "chip".to_owned()
            } else {
                format!("chip {extra}")
            };
            view! {
                <span class=class>
                    {klass_tile(Some(klass.as_str()), "sm")}
                    {text}
                </span>
            }
            .into_any()
        }
        MetaItem::Chip {
            text,
            extra,
            klass: None,
        } => chip(text, extra).into_any(),
        MetaItem::Dust { text, tip } => view! {
            <span class="chip" data-tip=tip.clone() title=tip>
                {icon("i-sparkle", "ic xs")}
                {text}
            </span>
        }
        .into_any(),
        MetaItem::Runes { chips, tip } => {
            let chips = chips
                .into_iter()
                .map(|(cls, label)| {
                    view! { <span class=format!("rune-chip {cls}")>{label}</span> }
                })
                .collect_view();
            view! {
                <span class="deck-analysis-runes" data-tip=tip.clone() title=tip>
                    {chips}
                </span>
            }
            .into_any()
        }
        MetaItem::Record {
            wl,
            shape,
            rate,
            tip,
        } => view! {
            <span class="pill" data-tip=tip.clone() title=tip>
                {wl}
                <span class=format!("shape {shape}")>{rate}</span>
            </span>
        }
        .into_any(),
    }
}

fn list_item_view(tr: Tr, item: ListItem) -> AnyView {
    match item {
        ListItem::Row { data, main: true } => {
            let data = *data;
            // 主列表行标记（TS 原位 patch 的定位点；CardRow 没有这个通道，经组件属性透传到行根）
            view! { <CardRow data=data attr:data-deck-main="1" /> }.into_any()
        }
        ListItem::Row { data, main: false } => {
            let data = *data;
            view! { <CardRow data=data /> }.into_any()
        }
        ListItem::Sep(text) => view! { <div class="deck-sep sep">{text}</div> }.into_any(),
        // 未知牌宝石写「?」（§3.2 gem-unknown）；无 cardId，不带悬停
        ListItem::Unknown(count) => view! {
            <div class="deck-row unknown hm-cardrow">
                <div class="shade"></div>
                <div class="gem r-unknown">"?"</div>
                <div class="name">
                    <span>{tr.t("deck.unknown")}</span>
                </div>
                <div class="cnt">{format!("×{count}")}</div>
            </div>
        }
        .into_any(),
    }
}

fn bar_row_view(row: BarRow) -> impl IntoView {
    let (kv_json, kv_title) = tip_kv_attrs(&row.kv).unzip();
    let fill_class = format!("bar-fill {}", wr_tone(row.rate as f64));
    let text_class = format!(
        "bar-text shape {} {}",
        wr_shape(row.rate as f64),
        wr_tone(row.rate as f64)
    );
    let width = format!("{}%", row.rate);
    let tile = row.klass.as_deref().map(|k| klass_tile(Some(k), "sm"));
    let tip_title = row.label.clone();
    let klass = row.klass.clone();
    view! {
        <div class="bar-row" data-tip-kv=kv_json data-tip-title=tip_title title=kv_title>
            <div class="bar-label" data-klass=klass>
                {tile}
                <span>{row.label}</span>
            </div>
            <div class="bar-track">
                <div class=fill_class style:width=width></div>
            </div>
            <div class=text_class>{row.text}</div>
        </div>
    }
}

/// 表单提示（`#import-msg` / `#opp-import-msg`，§4.1：成功与失败不能长得一样）。
fn form_msg(id: &'static str, msg: RwSignal<Option<(bool, String)>>) -> impl IntoView {
    let class = move || {
        msg.with(|m| match m {
            Some((true, _)) => "form-msg ok",
            Some((false, _)) => "form-msg err",
            None => "form-msg",
        })
    };
    let body = move || {
        msg.get().map(|(ok, text)| {
            view! {
                {icon(if ok { "i-ok-f" } else { "i-err-f" }, "ic")}
                <span>{text}</span>
            }
        })
    };
    view! { <span id=id class=class>{body}</span> }
}

/// 破坏性动作的二次确认（`confirmByKey(id)`：danger，确认键取 `modal.<id>.confirm`）。
fn clear_deck_spec(tr: Tr) -> ConfirmSpec {
    ConfirmSpec {
        title: tr.t("modal.clearDeck.title")(),
        body: tr.t("modal.clearDeck.body")(),
        confirm_label: tr.t("modal.clearDeck.confirm")(),
        danger: true,
    }
}

fn clear_opp_spec(tr: Tr) -> ConfirmSpec {
    ConfirmSpec {
        title: tr.t("modal.clearOppDeck.title")(),
        body: tr.t("modal.clearOppDeck.body")(),
        confirm_label: tr.t("modal.clearOppDeck.confirm")(),
        danger: true,
    }
}

/// 表单一行：导入 / 清除两颗按钮的共用状态。
#[derive(Clone, Copy)]
struct ImportForm {
    text: RwSignal<String>,
    busy: RwSignal<bool>,
    msg: RwSignal<Option<(bool, String)>>,
}

impl ImportForm {
    fn new() -> Self {
        Self {
            text: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            msg: RwSignal::new(None),
        }
    }

    fn can_submit(self) -> bool {
        !self.busy.get() && !self.text.with(|t| t.trim().is_empty())
    }
}

/// 「导入」我方卡组（`#btn-import`）。
fn import_mine(tr: Tr, form: ImportForm) {
    let text = form.text.get_untracked();
    if text.trim().is_empty() || form.busy.get_untracked() {
        return;
    }
    form.busy.set(true);
    spawn_local(async move {
        let res: Result<IpcResult, _> = bridge::cmd("import_deck", &TextArgs { text }).await;
        match res {
            Ok(r) if r.ok => {
                form.msg.set(Some((true, tr.t("deck.import.ok")())));
                // 成功文案与卡组库「使用」、剪贴板横幅同一个键（IR2-G-08）
                toast(ToastKind::Ok, tr.t("decklib.used")());
                form.text.set(String::new());
            }
            Ok(r) => {
                let err = import_err_text(tr, r.error.as_deref());
                form.msg.set(Some((false, err.clone())));
                toast(ToastKind::Err, err);
            }
            Err(_) => {
                form.msg.set(Some((false, tr.t("deck.import.err")())));
                toast(ToastKind::Err, tr.t("deck.import.err")());
            }
        }
        form.busy.set(false);
    });
}

/// 「导入」对手卡组（`#btn-import-opp`）。
fn import_opp(tr: Tr, form: ImportForm) {
    let text = form.text.get_untracked();
    if text.trim().is_empty() || form.busy.get_untracked() {
        return;
    }
    form.busy.set(true);
    spawn_local(async move {
        let res: Result<IpcResult, _> = bridge::cmd("import_opp_deck", &TextArgs { text }).await;
        match res {
            Ok(r) if r.ok => {
                form.msg.set(Some((true, tr.t("oppdeck.ok")())));
                toast(ToastKind::Ok, tr.t("toast.imported")());
                form.text.set(String::new());
            }
            _ => {
                form.msg.set(Some((false, tr.t("oppdeck.err")())));
                toast(ToastKind::Err, tr.t("oppdeck.err")());
            }
        }
        form.busy.set(false);
    });
}

/// 「清除手动卡组」（`#btn-clear-manual`）：确认后清；失败文案不再说「无法识别卡组码」（IR-E-15）。
fn clear_mine(tr: Tr, form: ImportForm) {
    spawn_local(async move {
        if !confirm(clear_deck_spec(tr)).await {
            return;
        }
        let res: Result<IgnoredAny, _> = bridge::cmd("clear_deck", &NoArgs {}).await;
        match res {
            Ok(_) => toast(ToastKind::Ok, tr.t("toast.cleared")()),
            Err(_) => {
                form.msg.set(Some((false, tr.t("deck.clear.err")())));
                toast(ToastKind::Err, tr.t("deck.clear.err")());
            }
        }
    });
}

/// 「清除对手卡组」（`#btn-clear-opp`）。
fn clear_opp(tr: Tr, form: ImportForm) {
    spawn_local(async move {
        if !confirm(clear_opp_spec(tr)).await {
            return;
        }
        let res: Result<IgnoredAny, _> = bridge::cmd("clear_opp_deck", &NoArgs {}).await;
        match res {
            Ok(_) => toast(ToastKind::Ok, tr.t("toast.cleared")()),
            Err(_) => {
                form.msg.set(Some((false, tr.t("oppdeck.err")())));
                toast(ToastKind::Err, tr.t("oppdeck.err")());
            }
        }
    });
}

/// M-03 实时卡组页（`#tab-deck`）。
#[component]
pub fn DeckPage() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let frame = Memo::new(move |_| ctx.state.with(|s| DeckFrame::of(s.as_deref())));
    let analysis_rev = RwSignal::new(0_u64);
    let stats_rev = RwSignal::new(0_u64);
    let mine = ImportForm::new();
    let opp = ImportForm::new();
    let import_ref = NodeRef::<leptos::html::Textarea>::new();

    start_analysis(frame, analysis_rev);
    start_stats(frame, stats_rev);

    let empty = move || frame.with(DeckFrame::empty);

    // 卡组信息行：`<b>` 卡组名 + `.deck-meta-rest` chip 序列；无卡组写「deck.none」；首帧前保持「—」
    let meta = move || {
        analysis_rev.track();
        frame.with(|f| {
            if !f.ready {
                return "—".into_any();
            }
            let Some(deck) = &f.deck else {
                return tr.t("deck.none")().into_any();
            };
            let analysis = cached_analysis(f);
            let name = display_deck_name(tr, &deck.name, f.game_type.as_deref(), f.is_arena);
            let aria = deck_meta_aria(tr, f, deck, analysis.as_ref());
            let items = deck_meta_items(tr, f, deck, analysis.as_ref())
                .into_iter()
                .map(meta_item_view)
                .collect_view();
            // view! 先求值子节点、后求值属性：属性用的值单独克隆，不能与子节点共用一个被 move 的变量
            let (tip, title) = (name.clone(), name.clone());
            view! {
                <b data-tip=tip title=title>{name}</b>
                <span class="deck-meta-rest" aria-label=aria>{items}</span>
            }
            .into_any()
        })
    };

    let cards = move || {
        frame
            .with(|f| {
                f.deck
                    .as_ref()
                    .map(|deck| deck_list_items(tr, deck))
                    .unwrap_or_default()
            })
            .into_iter()
            .map(|item| list_item_view(tr, item))
            .collect_view()
    };

    let matchup = Memo::new(move |_| {
        stats_rev.track();
        frame.with(|f| {
            let deck = f.deck.as_ref();
            let (stats, failed) = deck.map(cached_stats).unwrap_or((None, false));
            matchup_model(tr, deck, stats.as_ref(), failed)
        })
    });
    let matchup_sample = move || {
        matchup.with(|m| match m {
            Matchup::Bars { sample, .. } => sample.clone(),
            _ => String::new(),
        })
    };
    let matchup_body = move || match matchup.get() {
        Matchup::Nothing => ().into_any(),
        Matchup::Empty => note(NoteTone::Info, tr.t("deck.matchupEmpty")(), None).into_any(),
        Matchup::Bars { rows, scope, .. } => {
            let rows = rows.into_iter().map(bar_row_view).collect_view();
            view! {
                {rows}
                {note(NoteTone::Info, scope, None)}
            }
            .into_any()
        }
    };

    // 空态主动作：滚到导入卡并聚焦 textarea（§5.3）
    let focus_import = move |_| {
        if let Some(ta) = import_ref.get_untracked() {
            let target = ta.closest(".card").ok().flatten();
            match target {
                Some(card) => scroll_into_view(&card, "center"),
                None => scroll_into_view(&ta, "center"),
            }
            let _ = ta.focus();
        }
    };

    view! {
        <section
            id="tab-deck"
            class="tab"
            class:active=move || ctx.tab.with(|t| matches!(t, Tab::Deck))
        >
            <div class="page-head">
                <h1 data-i18n="deck.title">{tr.t("deck.title")}</h1>
                <div class="page-tools"></div>
            </div>
            <div class="card-grid col-7">
                <div class="card" id="deck-info" class:hidden=empty>
                    <div id="deck-meta" class:is-empty=empty>{meta}</div>
                </div>
                <div id="deck-empty" class="empty-state" class:hidden=move || !empty()>
                    {icon("i-deck", "ic")}
                    <div class="title" data-i18n="deck.empty.title">{tr.t("deck.empty.title")}</div>
                    <div class="desc" data-i18n="deck.empty.desc">{tr.t("deck.empty.desc")}</div>
                    <div class="btn-row">
                        <button
                            type="button"
                            id="btn-deck-paste"
                            class="btn primary"
                            on:click=focus_import
                        >
                            {icon("i-download", "ic")}
                            <span data-i18n="deck.empty.paste">{tr.t("deck.empty.paste")}</span>
                        </button>
                    </div>
                </div>
                <div class="card" id="deck-cards-card" class:hidden=empty>
                    <div id="deck-cards" class="deck-list">{cards}</div>
                </div>
            </div>
            <aside class="card-grid is-sticky col-5">
                <div class="card">
                    <h2 data-i18n="deck.import.title">{tr.t("deck.import.title")}</h2>
                    <label>
                        <span data-i18n="deck.import.label">{tr.t("deck.import.label")}</span>
                        <textarea
                            id="deck-import"
                            rows="3"
                            data-i18n-placeholder="deck.import.placeholder"
                            placeholder=tr.t("deck.import.placeholder")
                            node_ref=import_ref
                            prop:value=move || mine.text.get()
                            on:input=move |ev| mine.text.set(event_target_value(&ev))
                        ></textarea>
                    </label>
                    <div class="btn-row">
                        <button
                            type="button"
                            id="btn-import"
                            class="btn primary"
                            class:is-loading=move || mine.busy.get()
                            disabled=move || !mine.can_submit()
                            on:click=move |_| import_mine(tr, mine)
                        >
                            {icon("i-download", "ic")}
                            <span data-i18n="btn.import">{tr.t("btn.import")}</span>
                        </button>
                        // IR-E-16：只有手动粘贴的卡组才有可清的
                        <button
                            type="button"
                            id="btn-clear-manual"
                            class="btn"
                            disabled=move || !frame.with(DeckFrame::manual_deck)
                            on:click=move |_| clear_mine(tr, mine)
                        >
                            {icon("i-trash", "ic")}
                            <span data-i18n="btn.clearManual">{tr.t("btn.clearManual")}</span>
                        </button>
                    </div>
                    {form_msg("import-msg", mine.msg)}
                </div>
                <div class="card">
                    <h2 data-i18n="oppdeck.title">{tr.t("oppdeck.title")}</h2>
                    <label>
                        <span data-i18n="oppdeck.label">{tr.t("oppdeck.label")}</span>
                        <textarea
                            id="opp-deck-import"
                            rows="3"
                            data-i18n-placeholder="oppdeck.placeholder"
                            placeholder=tr.t("oppdeck.placeholder")
                            prop:value=move || opp.text.get()
                            on:input=move |ev| opp.text.set(event_target_value(&ev))
                        ></textarea>
                    </label>
                    <div class="btn-row">
                        <button
                            type="button"
                            id="btn-import-opp"
                            class="btn primary"
                            class:is-loading=move || opp.busy.get()
                            disabled=move || !opp.can_submit()
                            on:click=move |_| import_opp(tr, opp)
                        >
                            {icon("i-download", "ic")}
                            <span data-i18n="btn.importOpp">{tr.t("btn.importOpp")}</span>
                        </button>
                        // IR2-E-15：没导入过对手卡组时无可清
                        <button
                            type="button"
                            id="btn-clear-opp"
                            class="btn"
                            disabled=move || !frame.with(|f| f.opp_deck_imported)
                            on:click=move |_| clear_opp(tr, opp)
                        >
                            {icon("i-trash", "ic")}
                            <span data-i18n="btn.clearOpp">{tr.t("btn.clearOpp")}</span>
                        </button>
                    </div>
                    {form_msg("opp-import-msg", opp.msg)}
                </div>
                <div class="card" id="deck-matchup-card" class:hidden=empty>
                    <h2>
                        <span data-i18n="deck.matchupTitle">{tr.t("deck.matchupTitle")}</span>
                        <span class="t-meta t-3" id="deck-matchup-sample">{matchup_sample}</span>
                    </h2>
                    <div id="deck-matchup" class="bar-stats">{matchup_body}</div>
                </div>
            </aside>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{DeckRecord, SideboardGroupVM};

    use super::*;
    use crate::i18n::I18n;

    /// 取词句柄：只给出用例要看值的几个键，其余回显键名（同 TS 用例的 KEYS 代理）。
    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn card(id: &str, cost: i64, initial: i64, remaining: i64) -> CardVM {
        CardVM {
            card_id: id.to_owned(),
            name: format!("卡{id}"),
            cost,
            initial,
            remaining,
            ..CardVM::default()
        }
    }

    fn frame_with(deck: DeckVM, in_match: bool) -> DeckFrame {
        DeckFrame {
            ready: true,
            deck: Some(deck),
            in_match,
            my_class: Some("MAGE".to_owned()),
            format_type: Some("FT_STANDARD".to_owned()),
            ..DeckFrame::default()
        }
    }

    #[test]
    fn frame_marks_match_and_empty_states() {
        assert!(!DeckFrame::of(None).ready);
        assert!(!DeckFrame::of(None).empty(), "首帧前不进空态");
        let mut state = AppState::default();
        assert!(DeckFrame::of(Some(&state)).empty());
        state.game.result = Some("WON".to_owned());
        state.deck = Some(DeckVM {
            code: Some("AAE".to_owned()),
            source: DeckSource::Manual,
            ..DeckVM::default()
        });
        let f = DeckFrame::of(Some(&state));
        assert!(f.in_match, "结算画面按对局中显示剩余与手牌");
        assert!(f.manual_deck());
        assert_eq!(f.code(), Some("AAE"));
        assert!(f.analysis_key().is_some_and(|k| k.ends_with("|AAE")));
    }

    #[test]
    fn remember_bounded_evicts_oldest_and_refreshes_rewrites() {
        let mut map = HashMap::new();
        let mut order = Vec::new();
        for k in ["a", "b", "c"] {
            remember_bounded(&mut map, &mut order, k.to_owned(), 1, 2);
        }
        assert_eq!(order, vec!["b".to_owned(), "c".to_owned()]);
        assert!(!map.contains_key("a"));
        remember_bounded(&mut map, &mut order, "b".to_owned(), 2, 2);
        remember_bounded(&mut map, &mut order, "d".to_owned(), 3, 2);
        assert_eq!(
            order,
            vec!["b".to_owned(), "d".to_owned()],
            "重写过的 b 成为最新"
        );
        assert_eq!(map.get("b"), Some(&2));
    }

    #[test]
    fn display_name_falls_back_to_arena_mode_then_my_deck() {
        let tr = tr_with(&[("gt.GT_ARENA", "竞技场"), ("overlay.myDeck", "我的卡组")]);
        assert_eq!(display_deck_name(tr, "  快攻  ", None, false), "快攻");
        assert_eq!(
            display_deck_name(tr, "", Some("GT_ARENA"), true),
            "竞技场",
            "竞技场局判定读宿主 isArena"
        );
        assert_eq!(
            display_deck_name(tr, "", Some("GT_UNDERGROUND_ARENA"), true),
            "GT_UNDERGROUND_ARENA",
            "缺译回原文"
        );
        assert_eq!(
            display_deck_name(tr, " ", Some("GT_RANKED"), false),
            "我的卡组"
        );
        assert_eq!(
            display_deck_name(tr, "", None, true),
            "我的卡组",
            "没有模式名时退回「我的卡组」"
        );
    }

    #[test]
    fn meta_items_follow_fill_deck_meta_rest_order() {
        let tr = tr_with(&[
            ("class.MAGE", "法师"),
            ("deck.cards", "{n} 张"),
            ("deck.remaining", "剩 {n}"),
            ("deck.hand", "手牌 {n}"),
            ("arena.record", "{w}-{l}"),
            ("cloud.wr", "{n}%"),
        ]);
        let deck = DeckVM {
            source: DeckSource::None,
            cards: vec![card("A", 1, 2, 1), card("B", 3, 1, 0)],
            total_remaining: 1,
            hand_size: 4,
            // 按线上 JSON 读回（宿主色阶 `rateTone` 一并给出，不在用例里点名宿主的枚举类型）
            record: Some(
                serde_json::from_value::<DeckRecord>(serde_json::json!({
                    "w": 3, "l": 1, "rate": 75.0, "rateTone": "wr-high"
                }))
                .expect("战绩样例"),
            ),
            ..DeckVM::default()
        };
        let out = deck_meta_items(tr, &frame_with(deck.clone(), false), &deck, None);
        assert_eq!(
            out[0],
            MetaItem::Chip {
                text: "deck.source.none".to_owned(),
                extra: "unknown",
                klass: None
            },
            "none 来源挂 unknown 态"
        );
        assert_eq!(
            out[1],
            MetaItem::Chip {
                text: "法师".to_owned(),
                extra: "",
                klass: Some("MAGE".to_owned())
            }
        );
        assert_eq!(
            out[2],
            plain_chip("FT_STANDARD".to_owned()),
            "格式缺译回原文"
        );
        assert_eq!(out[3], plain_chip("3 张".to_owned()), "非对局写初始总张数");
        assert!(matches!(
            &out[4],
            MetaItem::Record { wl, shape: "good", rate, .. } if wl == "3-1" && rate == "75%"
        ));
        let live = deck_meta_items(tr, &frame_with(deck.clone(), true), &deck, None);
        assert_eq!(live[3], plain_chip("剩 1".to_owned()));
        assert_eq!(live[4], plain_chip("手牌 4".to_owned()));
    }

    #[test]
    fn meta_aria_is_one_sentence_with_dust_and_runes() {
        let tr = tr_with(&[
            ("deck.source.manual", "手动"),
            ("deck.cards", "{n} 张"),
            ("analysis.dust", "尘"),
            ("rune.blood", "血"),
            ("rune.frost", "冰"),
        ]);
        let deck = DeckVM {
            source: DeckSource::Manual,
            cards: vec![card("A", 1, 30, 30)],
            ..DeckVM::default()
        };
        let analysis = DeckAnalysis {
            dust: 1200,
            runes: DeckRunes {
                blood: 2,
                frost: 1,
                unholy: 0,
            },
            ..DeckAnalysis::default()
        };
        let f = frame_with(deck.clone(), false);
        assert_eq!(
            deck_meta_aria(tr, &f, &deck, Some(&analysis)),
            "手动 · 30 张 · 尘 1200 · 血2 冰1"
        );
        let items = deck_meta_items(tr, &f, &deck, Some(&analysis));
        assert!(items.contains(&MetaItem::Dust {
            text: "1200".to_owned(),
            tip: "尘".to_owned()
        }));
        let runes = items.iter().find_map(|i| match i {
            MetaItem::Runes { chips, tip } => Some((chips.clone(), tip.clone())),
            _ => None,
        });
        let (chips, tip) = runes.expect("有符文需求时挂符文组");
        assert_eq!(
            chips,
            vec![
                ("blood", "血".to_owned()),
                ("blood", "血".to_owned()),
                ("frost", "冰".to_owned())
            ]
        );
        assert_eq!(tip, "血 2 · 冰 1");
    }

    #[test]
    fn list_items_put_sideboards_then_created_then_unknown() {
        let tr = tr_with(&[("deck.sideboard", "备牌区"), ("overlay.created", "衍生")]);
        let deck = DeckVM {
            cards: vec![card("A", 1, 2, 0)],
            sideboards: vec![SideboardGroupVM {
                owner_card_id: "ETC_080".to_owned(),
                owner_name: "乐队经理".to_owned(),
                cards: vec![card("B1", 2, 1, 1)],
            }],
            created_cards: vec![CreatedCardVM {
                card_id: "C".to_owned(),
                name: "幸运币".to_owned(),
                cost: 0,
                count: 2,
            }],
            unknown_count: 3,
            ..DeckVM::default()
        };
        let items = deck_list_items(tr, &deck);
        assert_eq!(items.len(), 6);
        match &items[0] {
            ListItem::Row { data, main: true } => {
                assert_eq!(data.right, "×0");
                assert!(data.depleted, "抽光压暗");
                assert_eq!(data.card_id.as_deref(), Some("A"));
            }
            other => panic!("第一项应是主列表行：{other:?}"),
        }
        assert_eq!(items[1], ListItem::Sep("乐队经理 · 备牌区".to_owned()));
        assert!(matches!(&items[2], ListItem::Row { main: false, data } if !data.depleted));
        assert_eq!(items[3], ListItem::Sep("衍生".to_owned()));
        assert!(matches!(&items[4], ListItem::Row { data, .. } if data.right == "×2"));
        assert_eq!(items[5], ListItem::Unknown(3));
    }

    #[test]
    fn premium_and_card_id_whitelists() {
        assert_eq!(premium_tier(Some(2)), 2);
        assert_eq!(premium_tier(Some(4)), 0);
        assert_eq!(premium_tier(None), 0);
        let row = main_row(&CardVM {
            premium: Some(3),
            ..card("", 1, 1, 1)
        });
        assert_eq!(row.premium, 3);
        assert_eq!(row.card_id, None, "空 cardId 不挂卡图 / 悬停");
    }

    fn bucket(w: i64, l: i64, total: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied: total - w - l,
            total,
        }
    }

    #[test]
    fn bar_rows_sort_by_games_and_round_rate_like_js() {
        let tr = tr_with(&[
            ("class.MAGE", "法师"),
            ("misc.unknown", "未知"),
            ("matches.barLine", "{w}-{l} {rate}%"),
            ("state.sampleN", "样本 {n}"),
        ]);
        let mut groups: Vec<(String, MatchSummaryBucket)> = vec![
            ("_".to_owned(), bucket(1, 1, 2)),
            ("mage".to_owned(), bucket(5, 3, 250)),
            ("ROGUE".to_owned(), bucket(0, 0, 2)),
        ];
        groups.push(("PRIEST".to_owned(), bucket(1, 7, 300)));
        let rows = bar_rows(tr, groups.iter().map(|(k, v)| (k, v)));
        assert_eq!(
            rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            vec!["PRIEST", "mage", "未知", "ROGUE"],
            "按局数降序；同数保持宿主顺序；缺译回原文"
        );
        assert_eq!(rows[0].rate, 13, "1/8 = 12.5 → Math.round 进位");
        assert_eq!(rows[1].klass.as_deref(), Some("MAGE"));
        assert_eq!(rows[1].rate, 63);
        assert_eq!(rows[1].text, "5-3 63%");
        assert_eq!(rows[2].klass, None, "未知职业不挂 tile");
        assert_eq!(rows[3].rate, 0, "无决出局为 0");
        assert_eq!(rows[1].kv.len(), 3, "样本够时不挂低样本行");
        assert_eq!(
            rows[2].kv.last(),
            Some(&("state.lowSample".to_owned(), "样本 2".to_owned()))
        );
    }

    fn stats(by_name_count: i64) -> DeckStats {
        let mut s: DeckStats = serde_json::from_value(serde_json::json!({
            "scope": "active", "activeLimit": 2000, "listKey": "k", "w": 1, "l": 0, "tied": 0,
            "total": 1, "rate": 100, "byOpp": { "MAGE": { "w": 1, "l": 0, "tied": 0, "total": 1 } },
            "byNameCount": 0
        }))
        .expect("DeckStats 样例");
        s.by_name_count = by_name_count;
        s
    }

    #[test]
    fn matchup_model_covers_empty_pending_and_bars() {
        let tr = tr_with(&[
            ("deck.matchupSample", "样本 {n} 局"),
            ("deck.matchupSampleByName", "样本 {n} 局（{k}）"),
            ("stats.activeScope", "最近 {n} 局"),
        ]);
        assert_eq!(matchup_model(tr, None, None, false), Matchup::Nothing);
        let no_code = DeckVM::default();
        assert_eq!(
            matchup_model(tr, Some(&no_code), None, false),
            Matchup::Empty
        );
        let deck = DeckVM {
            code: Some("AAE".to_owned()),
            ..DeckVM::default()
        };
        assert_eq!(
            matchup_model(tr, Some(&deck), None, false),
            Matchup::Nothing,
            "在途不抢先说没有数据"
        );
        assert_eq!(
            matchup_model(tr, Some(&deck), Some(&stats(0)), true),
            Matchup::Nothing,
            "失败的出口在卡组库行上"
        );
        match matchup_model(tr, Some(&deck), Some(&stats(2)), false) {
            Matchup::Bars {
                rows,
                sample,
                scope,
            } => {
                assert_eq!(rows.len(), 1);
                assert_eq!(sample, "样本 1 局（2）");
                assert_eq!(scope, "最近 2000 局");
            }
            other => panic!("应画横条：{other:?}"),
        }
        let mut empty = stats(0);
        empty.by_opp.clear();
        assert_eq!(
            matchup_model(tr, Some(&deck), Some(&empty), false),
            Matchup::Empty
        );
    }

    #[test]
    fn import_error_text_distinguishes_unavailable() {
        let tr = tr_with(&[]);
        assert_eq!(
            import_err_text(tr, Some("unavailable")),
            "deck.import.unavailable"
        );
        assert_eq!(import_err_text(tr, Some("badcode")), "deck.import.err");
        assert_eq!(import_err_text(tr, None), "deck.import.err");
    }
}
