//! M-03 实时卡组页（对照 `src/renderer/src/appDeck.ts`；对阵分布对照 `appDeckLib.ts` 的
//! `renderDeckMatchup` + `appMatches/charts.ts` 的 `renderBarSummary`）。
//!
//! DOM 与 `src/renderer/index.html` 的 `#tab-deck` 逐元素对应：左栏卡组信息 / 空态 / 牌表，右栏导入我方 /
//! 对手卡组与本套对阵。TS 的「结构 / 数值两级指纹 + 原位 patch」在这里由 `Memo`（帧切片按值比较，
//! 无关字段变化不重建）与细粒度闭包代替。
//!
//! 与 TS 的有意差异（报告里逐条列出）：
//! - 分析 / 战绩统计缓存与卡组库页共用 [`super::analysis_cache`]（TS `appDeckLib` 的模块级 Map 同口径）；
//! - 按钮 loading 态只切 `.is-loading` 与 `disabled`，不先量宽写 `min-width`（CSP 下只能走 CSSOM，批 2 随 feedback 统一）。

use std::cell::{Cell, RefCell};
use std::thread::LocalKey;

use hm_contract::ipc::{IpcReply, IpcResult};
use hm_contract::types::{CreatedCardVM, DeckRunes, DeckSource, WlBarRowVM, WrTone};
use leptos::either::Either;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;

use super::analysis_cache::{self, PanelState, Part, StatsView};
use super::status_page::report_refused;
use super::{
    chip, db_gen_of, display_deck_name, icon, js_num, klass_tile, note, scroll_into_view, t_enum,
    tip_kv_attrs, NoteTone,
};
use crate::app::{
    use_app, MainCard as CardVM, MainDeck as DeckVM, MainDeckAnalysis as DeckAnalysis,
    MainDeckStats as DeckStats, MainState, Tab,
};
use crate::bridge;
use crate::components::card_row::{CardRow, CardRowData};
use crate::feedback::{confirm, toast, ConfirmSpec, ToastKind};
use crate::i18n::Tr;

/// 我方 / 对手导入框的 id：致命兜底的「编辑中」判定（`fatal::MAIN_EDITING_SELECTOR`）按它们找没提交的输入。
pub(crate) const IMPORT_INPUT_ID: &str = "deck-import";
pub(crate) const OPP_IMPORT_INPUT_ID: &str = "opp-deck-import";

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
    /// 分析缓存键前缀 = 卡库代次（D1-16：状态 / 语言 / 张数 / build 任一换代，旧分析自然落空；与卡组库同一口径）
    db_gen: String,
    matches_revision: i64,
    opp_deck_imported: bool,
}

impl DeckFrame {
    fn of(state: Option<&MainState>) -> Self {
        let Some(s) = state else {
            return Self::default();
        };
        Self {
            ready: true,
            deck: s.deck.clone(),
            game_type: s.game.game_type.clone(),
            is_arena: s.game.is_arena.unwrap_or(false),
            my_class: s.game.my_class.clone(),
            format_type: s.game.format_type.clone(),
            in_match: s.game.in_game || s.game.result.as_deref().is_some_and(|r| !r.is_empty()),
            db_gen: db_gen_of(&s.cards_db),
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
        self.code()
            .map(|code| analysis_cache::analysis_key(&self.db_gen, code))
    }

    fn manual_deck(&self) -> bool {
        self.deck
            .as_ref()
            .is_some_and(|d| d.source == DeckSource::Manual)
    }
}

/* ───────────────────────── 分析 / 战绩统计缓存（与卡组库共用） ───────────────────────── */

/// 已缓存且成功的分析（TS `hasDeckAnalysis(code) && peekDeckAnalysis(code)`）。
fn cached_analysis(frame: &DeckFrame) -> Option<DeckAnalysis> {
    let key = frame.analysis_key()?;
    match analysis_cache::with_cache(|c| c.analysis.panel(&key)) {
        PanelState::Ready(a) => Some(*a),
        PanelState::Pending | PanelState::Missing => None,
    }
}

/// 当前可显示的统计与失败标记（在途时返回旧值；TS `ensureDeckStats` 的读半边）。
fn cached_stats(deck: &DeckVM) -> (Option<DeckStats>, bool) {
    let Some(code) = deck.code.as_deref().filter(|c| !c.is_empty()) else {
        return (None, false);
    };
    let key = analysis_cache::stats_key(code, &deck.name);
    analysis_cache::with_cache(|c| match c.stats.view(&key) {
        StatsView::Ready(s) => (Some(s.clone()), false),
        StatsView::Failed => (None, true),
        StatsView::Loading => (None, false),
    })
}

#[derive(Debug, Serialize)]
struct TextArgs {
    text: String,
}

/// 分析缓存未命中时发一次 `analyze-deck`，回包到了经 [`analysis_cache::touch`] 补渲染（TS
/// `renderDeckContentInner` 开头）；被拒也记成 `null`（TS `rememberDeckAnalysis(code, null)`）。
fn start_analysis(frame: Memo<DeckFrame>) {
    Effect::new(move |_| {
        let Some((key, code)) = frame.with(|f| f.analysis_key().zip(f.code().map(str::to_owned)))
        else {
            return;
        };
        if analysis_cache::with_cache_mut(|c| c.analysis.claim(&key)) {
            spawn_local(async move {
                analysis_cache::fetch_analysis(key, code, true).await;
            });
        }
    });
}

/// 本套对阵的统计按需补取（TS `ensureDeckStats` 的取数半边）：缺失或 matchesRevision 过期时发一次
/// `get-deck-stats`；回包数字没变不触发重建（IR2-H-02）。在途时修订前进由回包就地追平（A05）：本 effect 只订阅
/// 帧，统计回包不会让它重跑。组件体内调一次（挂载登记随本页卸载撤销）。
fn start_stats(frame: Memo<DeckFrame>) {
    analysis_cache::hold_stats();
    Effect::new(move |_| {
        let Some((code, name, rev)) = frame.with(|f| {
            let deck = f.deck.as_ref()?;
            let code = deck.code.clone().filter(|c| !c.is_empty())?;
            Some((code, deck.name.clone(), f.matches_revision))
        }) else {
            return;
        };
        analysis_cache::ensure_stats(rev, [(code.as_str(), name.as_str())]);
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
            shape: r.rate_tone.map_or("neutral", WrTone::shape_class),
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
    /// 身份未知的牌（`buildUnknownRow`）：背面朝上，只写「×N」
    Unknown(i64),
}

/// 牌表的结构键（TS `deckPanelStructureSlice` / `deckPanelValueSlice` 的分界）：行的种类、卡牌 id 与卡名、分隔文案，
/// 不含剩余张数（`×N` / 抽光是数值）。键只决定「整块换新还是原位改」：同键时原位重建照样把任何差异改对，
/// 所以费用 / 稀有度这类同 id 内的变化不进键也不会画错，只是多记几条变更。
fn list_key(items: &[ListItem]) -> String {
    let mut key = String::new();
    for item in items {
        match item {
            ListItem::Row { data, main } => {
                key.push(if *main { 'm' } else { 'r' });
                key.push_str(data.card_id.as_deref().unwrap_or_default());
                key.push('\u{1f}');
                key.push_str(&data.name);
            }
            ListItem::Sep(text) => {
                key.push('s');
                key.push_str(text);
            }
            ListItem::Unknown(_) => key.push('u'),
        }
        key.push('\u{1e}');
    }
    key
}

/// 牌表两级重建（TS `renderDeck` 的结构 / 数值两级指纹，P2-15b）选哪一支：结构键没变留在原支（原位重建，静态行只改
/// 剩余张数与抽光 class），变了换到另一支。`last` = 上次的结构键与所在支。
fn list_branch(last: &mut (String, bool), items: &[ListItem]) -> bool {
    let key = list_key(items);
    if last.0 != key {
        last.0 = key;
        last.1 = !last.1;
    }
    last.1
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

/// 对阵分布的一行（`appendBarRow`）。
#[derive(Clone, Debug, PartialEq)]
struct BarRow {
    /// 大写职业键（`_` 未知职业不挂 tile）
    klass: Option<String>,
    label: String,
    /// 胜率百分比整数（宿主 `rate`，平局不进分母、无决出局为 0）
    rate: i64,
    /// 宿主色阶（`rateTone`）
    tone: WrTone,
    text: String,
    kv: Vec<(String, String)>,
}

/// 横条榜（`renderBarSummary`）：读宿主 `DeckStats.byOppRows`——行序（按局数降序、同数保持宿主顺序）、胜率、
/// 色阶都已算好；样本少照常显示。职业未记录的那组（`_`）叫「其他」。
fn bar_rows(tr: Tr, rows: &[WlBarRowVM]) -> Vec<BarRow> {
    rows.iter()
        .map(|b| {
            let unknown = b.key == "_";
            let label = if unknown {
                tr.t("misc.other")()
            } else {
                t_enum(tr, "class", Some(b.key.as_str()))
            };
            let (w, l, r) = (b.w.to_string(), b.l.to_string(), b.rate.to_string());
            let text = tr.fmt(
                "matches.barLine",
                &[("w", w.as_str()), ("l", l.as_str()), ("rate", r.as_str())],
            );
            let kv = vec![
                (tr.t("matches.filter.won")(), w),
                (tr.t("matches.filter.lost")(), l),
                (tr.t("matches.metric.winrate")(), format!("{r}%")),
            ];
            BarRow {
                klass: (!unknown).then(|| b.key.to_ascii_uppercase()),
                label,
                rate: b.rate,
                tone: b.rate_tone,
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
    // 宿主的展示行与 `byOpp` 逐桶一一对应：没有行即「还没有对局」（TS `Object.keys(stats.byOpp).length === 0`）
    let rows = stats.by_opp_rows.as_deref().unwrap_or_default();
    if rows.is_empty() {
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
        rows: bar_rows(tr, rows),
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
                .map(IntoAny::into_any)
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

fn list_item_view(item: ListItem) -> AnyView {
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
        // 身份未知的牌按背面朝上画：宝石是牌背纹、不写字，只留「×N」；无 cardId，不带悬停
        ListItem::Unknown(count) => view! {
            <div class="deck-row unknown hm-cardrow">
                <div class="shade"></div>
                <div class="gem r-unknown"></div>
                <div class="name"></div>
                <div class="cnt">{format!("×{count}")}</div>
            </div>
        }
        .into_any(),
    }
}

fn bar_row_view(row: BarRow) -> impl IntoView {
    let (kv_json, kv_title) = tip_kv_attrs(&row.kv).unzip();
    let tone = row.tone.as_str();
    let fill_class = format!("bar-fill {tone}");
    let text_class = format!("bar-text shape {} {tone}", row.tone.shape_class());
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

thread_local! {
    /// 我方导入表单的提示 `#import-msg`（TS 的 DOM 节点常驻、内容跨页保留）：放在页外的底账里，剪贴板横幅在别的页
    /// 导入时也写这里，回到卡组页照样看得到（IR2-G-08 三入口同一套反馈；NEW-hmui-b1-09）。不挂页面 Owner。
    static IMPORT_MSG: ArcRwSignal<Option<(bool, String)>> = ArcRwSignal::new(None);
    /// 两张导入表单未提交的文字与对手表单的提示（r13 §6.2 用户裁定：TS 隐藏页签保留 DOM，切页回来原样在；hm-ui 切页
    /// 整页重挂）：同 `IMPORT_MSG` 放页外底账、不挂页面 Owner。提交成功清空文字（[`clear_draft`]）或用户删光即清掉。
    static IMPORT_TEXT: ArcRwSignal<String> = ArcRwSignal::new(String::new());
    static OPP_TEXT: ArcRwSignal<String> = ArcRwSignal::new(String::new());
    static OPP_MSG: ArcRwSignal<Option<(bool, String)>> = ArcRwSignal::new(None);
    /// 两个导入抽屉的开合，同为页外底账：切页回来照旧，用户收起就收起。
    static IMPORT_OPEN: Cell<bool> = const { Cell::new(false) };
    static OPP_OPEN: Cell<bool> = const { Cell::new(false) };
    /// 牌表两级重建的底账（[`list_branch`]）：上次的结构指纹与所在支。切走再切回时首次渲染随便落在哪一支都对。
    static LIST_BRANCH: RefCell<(String, bool)> = const { RefCell::new((String::new(), false)) };
}

/// 写卡组页 `#import-msg`（壳的剪贴板横幅导入用：TS `app.ts` 的 `#clipboard-import` 也写这个槽）。
pub(crate) fn show_import_msg(ok: bool, text: String) {
    IMPORT_MSG.with(|msg| msg.set(Some((ok, text))));
}

/// 写卡组页 `#opp-import-msg` 的页外底账（r13 §6.2 起对手提示也跨页保留）：对手表单的导入 / 清除回包同我方
/// （NEW-r11-hmui-02）不写页面的 `form.msg` 句柄——回包在切页后才到时那份句柄已随页面 Owner 释放，写它是空操作。
fn show_opp_msg(ok: bool, text: String) {
    OPP_MSG.with(|msg| msg.set(Some((ok, text))));
}

/// 表单一行：导入 / 清除两颗按钮的共用状态。
#[derive(Clone, Copy)]
struct ImportForm {
    text: RwSignal<String>,
    busy: RwSignal<bool>,
    msg: RwSignal<Option<(bool, String)>>,
}

/// 提交成功清空表单文字：直接清底账（回包可能在切页之后才到，那时本页的句柄已随页面销毁）。
fn clear_draft(draft: &'static LocalKey<ArcRwSignal<String>>) {
    draft.with(|text| text.set(String::new()));
}

/// 导入抽屉进页时展不展开：上次开着，或还有没提交的文字（文字留着就得看得见）。
fn drawer_open(open: &'static LocalKey<Cell<bool>>, form: ImportForm) -> bool {
    open.with(Cell::get) || form.text.with_untracked(|t| !t.trim().is_empty())
}

/// 抽屉开合（`toggle`）记进页外底账。
fn remember_drawer(open: &'static LocalKey<Cell<bool>>, ev: &web_sys::Event) {
    let now = event_target::<web_sys::HtmlDetailsElement>(ev).open();
    open.with(|o| o.set(now));
}

impl ImportForm {
    /// 文字与提示接页外底账（切页不丢，r13 §6.2）；`busy` 按页。
    fn kept(text: &ArcRwSignal<String>, msg: &ArcRwSignal<Option<(bool, String)>>) -> Self {
        Self {
            text: RwSignal::from(text.clone()),
            busy: RwSignal::new(false),
            msg: RwSignal::from(msg.clone()),
        }
    }

    /// 我方表单（`#deck-import` / `#import-msg`；提示另由剪贴板横幅导入写）。
    fn mine() -> Self {
        IMPORT_TEXT.with(|text| IMPORT_MSG.with(|msg| Self::kept(text, msg)))
    }

    /// 对手表单（`#opp-deck-import` / `#opp-import-msg`）。
    fn opp() -> Self {
        OPP_TEXT.with(|text| OPP_MSG.with(|msg| Self::kept(text, msg)))
    }

    fn can_submit(self) -> bool {
        !self.busy.get() && !self.text.with(|t| t.trim().is_empty())
    }
}

/// 导入为当前卡组（卡组页导入框、壳的剪贴板横幅与卡组库「使用」共用，同一套反馈）：成败都 toast（成功文案
/// 与卡组库「使用」同一个键），失败返回原因文案（宿主原因码按 [`import_err_text`] 分），桥失败先落宿主日志。行内提示
/// 由调用方写：卡组页与剪贴板横幅走 [`import_as_current`]，卡组库写自己的 `#decklib-msg`。
pub(crate) async fn import_deck(tr: Tr, text: String) -> Result<(), String> {
    let res: Result<IpcResult, _> = bridge::cmd("import-deck", &TextArgs { text }).await;
    let failure = match res {
        Ok(r) if r.ok => {
            toast(ToastKind::Ok, tr.t("decklib.used")());
            return Ok(());
        }
        Ok(r) => import_err_text(tr, r.error.as_deref()),
        Err(err) => {
            bridge::report_error("import-deck", &err);
            tr.t("deck.import.err")()
        }
    };
    toast(ToastKind::Err, failure.clone());
    Err(failure)
}

/// 卡组页导入框与壳的剪贴板横幅：[`import_deck`]，成败再写卡组页 `#import-msg` 的页外底账（[`show_import_msg`]）。
pub(crate) async fn import_as_current(tr: Tr, text: String) -> Result<(), String> {
    let res = import_deck(tr, text).await;
    match &res {
        Ok(()) => show_import_msg(true, tr.t("deck.import.ok")()),
        Err(failure) => show_import_msg(false, failure.clone()),
    }
    res
}

/// 「导入」我方卡组（`#btn-import`）。结果写页外底账（[`show_import_msg`]），不写页面的 `form.msg` 句柄：回包在切页后
/// 才到时页面 Owner 已释放，写句柄是空操作，回到卡组页就看不到这次的结果（NEW-r11-hmui-02）。
fn import_mine(tr: Tr, form: ImportForm) {
    let text = form.text.get_untracked();
    if text.trim().is_empty() || form.busy.get_untracked() {
        return;
    }
    form.busy.set(true);
    spawn_local(async move {
        if import_as_current(tr, text).await.is_ok() {
            clear_draft(&IMPORT_TEXT);
        }
        form.busy.set(false);
    });
}

/// 「导入」对手卡组（`#btn-import-opp`）。结果同样写页外底账（[`show_opp_msg`]）。
fn import_opp(tr: Tr, form: ImportForm) {
    let text = form.text.get_untracked();
    if text.trim().is_empty() || form.busy.get_untracked() {
        return;
    }
    form.busy.set(true);
    spawn_local(async move {
        let res: Result<IpcResult, _> = bridge::cmd("import-opp-deck", &TextArgs { text }).await;
        match res {
            Ok(r) if r.ok => {
                show_opp_msg(true, tr.t("oppdeck.ok")());
                toast(ToastKind::Ok, tr.t("toast.imported")());
                clear_draft(&OPP_TEXT);
            }
            res => {
                if let Err(err) = res {
                    bridge::report_error("import-opp-deck", &err);
                }
                show_opp_msg(false, tr.t("oppdeck.err")());
                toast(ToastKind::Err, tr.t("oppdeck.err")());
            }
        }
        form.busy.set(false);
    });
}

/// 清除命令回包（`IpcReply<()>`）的结论：数据 `null` 才算清掉；失败信封（越权 `forbidden`）原样交回给调用方落日志；
/// 回包解不开时为 `Err(None)`（解码失败已按命令名上报）。
fn clear_reply(name: &str, reply: &serde_json::Value) -> Result<(), Option<IpcResult>> {
    match bridge::decode_ipc_reply::<()>(name, reply) {
        Ok(IpcReply::Data(())) => Ok(()),
        Ok(IpcReply::Failed(refused)) => Err(Some(refused)),
        Err(_) => Err(None),
    }
}

/// 发一条清除命令：失败信封与桥失败都先落宿主日志。
async fn clear_deck_cmd(name: &str) -> bool {
    let refused = match bridge::call(name, serde_json::Value::Null).await {
        Ok(reply) => match clear_reply(name, &reply) {
            Ok(()) => return true,
            Err(refused) => refused,
        },
        Err(err) => {
            bridge::report_error(name, &err);
            None
        }
    };
    if let Some(refused) = refused {
        report_refused(name, refused.error.as_deref());
    }
    false
}

/// 「清除手动卡组」（`#btn-clear-manual`）：确认后清；失败文案不再说「无法识别卡组码」（IR-E-15），同样写页外底账。
fn clear_mine(tr: Tr) {
    spawn_local(async move {
        if !confirm(clear_deck_spec(tr)).await {
            return;
        }
        if clear_deck_cmd("clear-deck").await {
            toast(ToastKind::Ok, tr.t("toast.cleared")());
        } else {
            show_import_msg(false, tr.t("deck.clear.err")());
            toast(ToastKind::Err, tr.t("deck.clear.err")());
        }
    });
}

/// 「清除对手卡组」（`#btn-clear-opp`）：失败提示同样写页外底账（[`show_opp_msg`]）。
fn clear_opp(tr: Tr) {
    spawn_local(async move {
        if !confirm(clear_opp_spec(tr)).await {
            return;
        }
        if clear_deck_cmd("clear-opp-deck").await {
            toast(ToastKind::Ok, tr.t("toast.cleared")());
        } else {
            show_opp_msg(false, tr.t("oppdeck.err")());
            toast(ToastKind::Err, tr.t("oppdeck.err")());
        }
    });
}

/// M-03 实时卡组页（`#tab-deck`）。
#[component]
pub fn DeckPage() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let frame = Memo::new(move |_| ctx.state.with(|s| DeckFrame::of(s.as_deref())));
    // 两张表单的文字与提示都接页外底账（切页不丢，r13 §6.2；我方提示剪贴板横幅导入也写）
    let mine = ImportForm::mine();
    let opp = ImportForm::opp();
    let import_ref = NodeRef::<leptos::html::Textarea>::new();

    start_analysis(frame);
    start_stats(frame);

    let empty = move || frame.with(DeckFrame::empty);

    // 卡组信息行：`<b>` 卡组名 + `.deck-meta-rest` chip 序列；无卡组写「deck.none」；首帧前留空
    let meta = move || {
        analysis_cache::track(Part::Analysis);
        frame.with(|f| {
            if !f.ready {
                return "".into_any();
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

    // 牌表（`#deck-cards` 整个元素）：行是静态视图（`CardRow` 不挂闭包）。两级重建同 TS `renderDeck`——
    // - 只有剩余张数变了：留在同一支原位重建，tachys 按值比较，只改 `×N` 文本与抽光 class（悬停锚点天然保持）；
    // - 结构变了（换卡组 / 行集合或顺序变了）：换到另一支，tachys 跨分支 rebuild 在脱离文档时建好整个新列表再换下旧的
    //   （tachys 0.2.18 `src/view/either.rs:38–49`），只记 2 条 childList；原位逐行改写要几十上百条。
    // 订阅字典：行内的品质名 / 关联标记 / 分隔文案随字典换新（组件体不跟踪信号，见 `CardRow`）。
    let cards = move || {
        let _dict = tr.tracked();
        let items = frame.with(|f| {
            f.deck
                .as_ref()
                .map(|deck| deck_list_items(tr, deck))
                .unwrap_or_default()
        });
        let left = LIST_BRANCH.with_borrow_mut(|b| list_branch(b, &items));
        let rows = items.into_iter().map(list_item_view).collect_view();
        let list = view! { <div id="deck-cards" class="deck-list">{rows}</div> };
        if left {
            Either::Left(list)
        } else {
            Either::Right(list)
        }
    };

    let matchup = Memo::new(move |_| {
        analysis_cache::track(Part::Stats);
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
            let rows = rows
                .into_iter()
                .map(bar_row_view)
                .map(IntoAny::into_any)
                .collect_view();
            view! {
                {rows}
                {note(NoteTone::Info, scope, None)}
            }
            .into_any()
        }
    };

    // 空态主动作：展开导入抽屉、滚过去并聚焦 textarea（§5.3）
    let focus_import = move |_| {
        if let Some(ta) = import_ref.get_untracked() {
            let target = ta.closest(".card").ok().flatten();
            if let Some(drawer) = &target {
                let _ = drawer.set_attribute("open", "");
            }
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
                    {cards}
                </div>
            </div>
            <aside class="card-grid is-sticky col-5">
                <details
                    class="card import-drawer"
                    open=drawer_open(&IMPORT_OPEN, mine)
                    on:toggle=move |ev| remember_drawer(&IMPORT_OPEN, &ev)
                >
                    <summary>
                        {icon("i-chevron-right", "ic sm chev")}
                        <h2 data-i18n="deck.import.title">{tr.t("deck.import.title")}</h2>
                    </summary>
                    <label>
                        <span data-i18n="deck.import.label">{tr.t("deck.import.label")}</span>
                        <textarea
                            id=IMPORT_INPUT_ID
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
                            on:click=move |_| clear_mine(tr)
                        >
                            {icon("i-trash", "ic")}
                            <span data-i18n="btn.clearManual">{tr.t("btn.clearManual")}</span>
                        </button>
                    </div>
                    {form_msg("import-msg", mine.msg)}
                </details>
                <details
                    class="card import-drawer"
                    open=drawer_open(&OPP_OPEN, opp)
                    on:toggle=move |ev| remember_drawer(&OPP_OPEN, &ev)
                >
                    <summary>
                        {icon("i-chevron-right", "ic sm chev")}
                        <h2 data-i18n="oppdeck.title">{tr.t("oppdeck.title")}</h2>
                    </summary>
                    <label>
                        <span data-i18n="oppdeck.label">{tr.t("oppdeck.label")}</span>
                        <textarea
                            id=OPP_IMPORT_INPUT_ID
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
                            on:click=move |_| clear_opp(tr)
                        >
                            {icon("i-trash", "ic")}
                            <span data-i18n="btn.clearOpp">{tr.t("btn.clearOpp")}</span>
                        </button>
                    </div>
                    {form_msg("opp-import-msg", opp.msg)}
                </details>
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
    .into_any()
}

#[cfg(test)]
mod tests {
    use crate::app::MainSideboard as SideboardGroupVM;
    use hm_contract::types::DeckRecord;

    use super::*;
    use crate::test_support::tr_with;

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
        let mut state = MainState::default();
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

    /// 分析键与卡组库同一口径（共用缓存才命中）：卡库状态按线上字面量写，不是 `Debug`（D1-16，TS `analysisKey`）。
    #[test]
    fn analysis_key_uses_the_shared_card_db_generation() {
        let mut state = MainState::default();
        state.cards_db.status = hm_contract::types::CardsDbStatus::Ready;
        state.cards_db.locale = "zhCN".to_owned();
        state.cards_db.count = 36022;
        state.cards_db.build = Some(7);
        state.deck = Some(DeckVM {
            code: Some("AAE".to_owned()),
            ..DeckVM::default()
        });
        let f = DeckFrame::of(Some(&state));
        assert_eq!(
            f.analysis_key().as_deref(),
            Some("ready:zhCN:36022:7:0|AAE")
        );
        assert_eq!(
            f.analysis_key(),
            Some(analysis_cache::analysis_key(
                &analysis_cache::db_gen("ready", "zhCN", 36022, Some(7), 0),
                "AAE"
            ))
        );
        state.cards_db.revision = 1;
        assert_ne!(f.analysis_key(), DeckFrame::of(Some(&state)).analysis_key());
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

    /// 宿主的一行展示（按线上 JSON 造，契约加可选字段时不必跟着改）。
    fn host_row(key: &str, w: i64, l: i64, total: i64, rate: i64, tone: &str) -> WlBarRowVM {
        serde_json::from_value(serde_json::json!({
            "key": key, "w": w, "l": l, "tied": total - w - l, "total": total, "rate": rate,
            "rateTone": tone
        }))
        .expect("WlBarRowVM 样例")
    }

    /// NEW-hmui-b1-08：本套对阵读宿主 `byOppRows`——行序 / 胜率 / 色阶照宿主，前端只取词；样本少不挂额外行。
    #[test]
    fn bar_rows_follow_host_rows() {
        let tr = tr_with(&[
            ("class.MAGE", "法师"),
            ("misc.other", "其他"),
            ("matches.barLine", "{w}-{l} {rate}%"),
        ]);
        let rows = bar_rows(
            tr,
            &[
                host_row("PRIEST", 1, 7, 300, 13, "wr-low"),
                host_row("mage", 5, 3, 250, 63, "wr-high"),
                host_row("_", 1, 1, 2, 50, "wr-mid"),
            ],
        );
        assert_eq!(
            rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            vec!["PRIEST", "mage", "其他"],
            "行序照宿主；缺译回原文；职业未记录的那组叫「其他」"
        );
        assert_eq!((rows[0].rate, rows[0].tone.as_str()), (13, "wr-low"));
        assert_eq!(rows[1].klass.as_deref(), Some("MAGE"));
        assert_eq!(rows[1].text, "5-3 63%");
        assert_eq!(rows[1].tone.as_str(), "wr-high");
        assert_eq!(rows[2].klass, None, "未知职业不挂 tile");
        assert_eq!(rows[2].kv.len(), 3, "样本少也只写胜 / 负 / 胜率");
    }

    fn stats(by_name_count: i64) -> DeckStats {
        let mut s: DeckStats = serde_json::from_value(serde_json::json!({
            "scope": "active", "activeLimit": 2000, "listKey": "k", "w": 1, "l": 0, "tied": 0,
            "total": 1, "rate": 100, "byOpp": { "MAGE": { "w": 1, "l": 0, "tied": 0, "total": 1 } },
            "byNameCount": 0,
            "byOppRows": [{ "key": "MAGE", "w": 1, "l": 0, "tied": 0, "total": 1, "rate": 100,
                "rateTone": "wr-high" }]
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
        empty.by_opp_rows = Some(Vec::new());
        assert_eq!(
            matchup_model(tr, Some(&deck), Some(&empty), false),
            Matchup::Empty
        );
    }

    /// w3-perf-churn：牌表两级重建——只有剩余张数变了留在原支（原位改数值），行集合 / 顺序 / 静态展示位变了换支（整块换新）。
    #[test]
    fn list_branch_flips_only_when_structure_changes() {
        let tr = tr_with(&[]);
        let deck = |cards: Vec<CardVM>| DeckVM {
            cards,
            ..DeckVM::default()
        };
        let mut last = (String::new(), false);
        let first = list_branch(
            &mut last,
            &deck_list_items(tr, &deck(vec![card("A", 1, 2, 2)])),
        );
        assert!(first, "首个非空牌表换一次支");
        let drawn = deck_list_items(tr, &deck(vec![card("A", 1, 2, 0)]));
        assert_eq!(
            list_branch(&mut last, &drawn),
            first,
            "只少了剩余张数：原位"
        );
        let more = deck_list_items(tr, &deck(vec![card("A", 1, 2, 0), card("B", 2, 1, 1)]));
        assert_ne!(list_branch(&mut last, &more), first, "多了一行：换支");
        let mut renamed = deck(vec![card("A", 1, 2, 0), card("B", 2, 1, 1)]);
        renamed.cards[1].name = "改名".to_owned();
        let flipped = list_branch(&mut last, &deck_list_items(tr, &renamed));
        assert_eq!(flipped, first, "卡名属结构：再换一次支");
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

    /// 清除命令回 `IpcReply<()>`：`null` 才算清掉；越权的失败信封不能当成功提示「已清除」。
    #[test]
    fn clear_reply_treats_the_failure_envelope_as_failure() {
        let forbidden = serde_json::json!({ "ok": false, "error": "forbidden" });
        assert_eq!(
            clear_reply("clear-deck", &forbidden),
            Err(Some(IpcResult::failure("forbidden")))
        );
        assert_eq!(clear_reply("clear-deck", &serde_json::Value::Null), Ok(()));
    }

    /// NEW-r11-hmui-02：卡组页自己的导入回包在切页后才到——页面那份 arena 句柄已随页面 Owner 释放，写它是空操作；
    /// 结果写页外底账（`import_mine` / `clear_mine` 改调 [`show_import_msg`]），回到卡组页新包的句柄照样读得到。
    #[test]
    fn import_result_arriving_after_leaving_the_page_reaches_the_ledger() {
        IMPORT_MSG.with(|m| m.set(None));
        let page = Owner::new();
        let stale = page.with(|| RwSignal::from(IMPORT_MSG.with(Clone::clone)));
        page.cleanup();
        stale.set(Some((true, "旧写法".to_owned())));
        assert_eq!(
            IMPORT_MSG.with(|m| m.get_untracked()),
            None,
            "写已释放的页面句柄进不了底账（缺陷本身）"
        );

        show_import_msg(true, "导入成功".to_owned());
        let back = Owner::new();
        let again = back.with(|| RwSignal::from(IMPORT_MSG.with(Clone::clone)));
        assert_eq!(
            again.get_untracked(),
            Some((true, "导入成功".to_owned())),
            "回到卡组页看得到切页期间到的结果"
        );
        back.cleanup();
        IMPORT_MSG.with(|m| m.set(None));
    }

    /// 导入抽屉进页时：上次开着、或还有没提交的文字就展开，否则收起；只有空白不算草稿；两个抽屉各看各的。
    #[test]
    fn import_drawer_opens_for_drafts_or_last_state() {
        let reset = || {
            IMPORT_TEXT.with(|t| t.set(String::new()));
            OPP_TEXT.with(|t| t.set(String::new()));
            IMPORT_OPEN.with(|o| o.set(false));
            OPP_OPEN.with(|o| o.set(false));
        };
        reset();
        let page = Owner::new();
        page.with(|| {
            let (mine, opp) = (ImportForm::mine(), ImportForm::opp());
            assert!(!drawer_open(&IMPORT_OPEN, mine), "默认收起");
            mine.text.set("  ".to_owned());
            assert!(!drawer_open(&IMPORT_OPEN, mine), "只有空白不算草稿");
            mine.text.set("AAECAZ8F".to_owned());
            assert!(drawer_open(&IMPORT_OPEN, mine), "有草稿就展开");
            assert!(!drawer_open(&OPP_OPEN, opp), "两个抽屉各看各的");
            OPP_OPEN.with(|o| o.set(true));
            assert!(drawer_open(&OPP_OPEN, opp), "上次开着就开着");
        });
        page.cleanup();
        reset();
    }

    /// r13 §6.2 用户裁定：两张导入表单未提交的文字与对手表单的提示切页不丢（TS 隐藏页签保留 DOM）；提交成功清空文字即
    /// 清掉底账，两张表单各记各的；`busy` 按页。页面 Owner 销毁 = 切走（页内句柄随之销毁，底账留着）。
    #[test]
    fn import_drafts_survive_leaving_the_page() {
        let page = Owner::new();
        page.with(|| {
            let (mine, opp) = (ImportForm::mine(), ImportForm::opp());
            mine.text.set("AAECAZ8F 我方".to_owned());
            mine.busy.set(true);
            opp.text.set("AAECAZ8F 对手".to_owned());
            opp.msg.set(Some((false, "无法识别".to_owned())));
        });
        page.cleanup();

        let back = Owner::new();
        back.with(|| {
            let (mine, opp) = (ImportForm::mine(), ImportForm::opp());
            assert_eq!(
                mine.text.get_untracked(),
                "AAECAZ8F 我方",
                "我方草稿切回来还在"
            );
            assert!(!mine.busy.get_untracked(), "busy 按页、不跨页");
            assert_eq!(
                opp.text.get_untracked(),
                "AAECAZ8F 对手",
                "对手草稿切回来还在"
            );
            assert_eq!(
                opp.msg.get_untracked(),
                Some((false, "无法识别".to_owned())),
                "对手侧提示切回来还在"
            );
        });
        back.cleanup();

        // 提交成功（import_mine 的回包，可能在切页之后才到）
        clear_draft(&IMPORT_TEXT);
        let again = Owner::new();
        again.with(|| {
            assert_eq!(
                ImportForm::mine().text.get_untracked(),
                "",
                "提交成功即清掉底账"
            );
            assert_eq!(
                ImportForm::opp().text.get_untracked(),
                "AAECAZ8F 对手",
                "两张表单各记各的"
            );
        });
        again.cleanup();

        // A10：原「DeckPage 接底账 / 提交函数写 show_*_msg」的源码锁改为底账往返——回包在切页之后才到时只写页外底账，
        // 重挂的页面读得到（提交函数的异步接线原生跑不到，见 a10-cleanup.md L2）
        show_import_msg(true, "已导入".to_owned());
        show_opp_msg(false, "对手失败".to_owned());
        let last = Owner::new();
        last.with(|| {
            assert_eq!(
                ImportForm::mine().msg.get_untracked(),
                Some((true, "已导入".to_owned())),
                "我方结果写页外底账"
            );
            assert_eq!(
                ImportForm::opp().msg.get_untracked(),
                Some((false, "对手失败".to_owned())),
                "对手结果写页外底账"
            );
        });
        last.cleanup();
    }
}
