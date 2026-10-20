//! M-07 竞技场页（对照 `src/renderer/src/appArena.ts`）。
//!
//! DOM 与 `src/renderer/index.html` 的 `#tab-arena` + `appArena.ts` 各 `mk*` 渲染出的结构逐元素对应：
//! 胜率图例、轮次卡（头行 / 进行中的已选与模式下拉与法力曲线 / 三选一评分 / 重抽参考 / 高胜率参考 /
//! 「选牌 N 张」开关 / 牌表 / 备牌区）、「加载更早轮次」、两份空态，右栏赛季摘要 / 职业梯队 / 高胜场次。
//!
//! 已落的 r7 / r8 口径：备牌区「组卡时并入牌库」类只写一行出处说明（IR2-I-08）、模式未定时「自动（首局后
//! 确定）」占位项先插入（IR2-G-24）、逐抓格只写评分数字（IR2-E-32）、已结束轮次默认折叠（IR2-E-40）、
//! 候选 / 逐抓宝石按稀有度着色（E-19，读宿主 `rarity`）。
//!
//! 宿主口径不在前端重算：W-L 判色、已选曲线、展示张数、高胜门槛直接读类型化的宿主 VM。
//! 页内状态（轮次缓存、折叠 / 展开、显示全部）放 `thread_local`，与 TS 的模块级变量同寿命：切走再切回
//! 本页照旧（TS 的切页即强制重拉 `maybeRefetchArena(true)` 也照做）。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

use hm_contract::ipc::{ArenaRecordTone, ArenaRefCard, ArenaRunRow, ArenaRunSideboardRow};
use hm_contract::types::{
    ArenaMode, ArenaOfferCard, ArenaOfferVM, ArenaRedraftCardVM, ArenaRedraftVM, ArenaSeasonVM,
    ArenaStatContext, ArenaStatsMode, ArenaWrKind, CloudArenaClassRow, CloudArenaClassesVM, WrTone,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;

use super::{
    active_focus_key, attr_selector, badge, chip, curve_chart, fmt_plural_num, fmt_time,
    go_settings, icon, js_num, js_round, klass_tile, lang_or_default, metric, note, note_classed,
    refocus_later, scroll_to_later, t_enum, t_or, tip_kv_attrs, to_fixed, tone_shape, MetricModel,
    NoteAction, NoteTone,
};
use crate::app::{use_app, AppCtx, MainState, Tab};
use crate::bridge;
use crate::components::card_row::{CardRow, CardRowData};
use crate::components::{card_art_tile_css, card_art_tile_urls};
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;

/// 竞技场轮次行（`get-arena-runs` 的元素；TS 渲染层的 `ArenaRunVM` 就是契约 `ArenaRunRow` 的别名）。
type ArenaRunVM = ArenaRunRow;

/// 列表默认只渲染前 N 轮（与 `arenaPickScore.ARENA_LIST_LIMIT` 同口径）。
const ARENA_LIST_LIMIT: usize = 50;
/// 参考榜 ≤30 行（§5.6：只是旁证，不做无限长表）。
const REF_LIST_LIMIT: usize = 30;
/// 职业梯队每档最多 12 行。
const LADDER_LIMIT: usize = 12;

/// 宿主色阶只映射 CSS，不重新计算阈值，也不经过 JSON 转换。
fn wr_tone(tone: Option<WrTone>) -> Option<&'static str> {
    tone.map(|tone| match tone {
        WrTone::High => "wr-high",
        WrTone::Mid => "wr-mid",
        WrTone::Low => "wr-low",
    })
}

/// 旧记录没有展示张数时，沿用宿主相同的牌表行数口径。
fn display_count(run: &ArenaRunVM) -> i64 {
    run.display_count.unwrap_or(run.picks.len() as i64)
}

/* ───────────────────────── 帧切片与页内状态 ───────────────────────── */

/// 竞技场页从整帧里读的字段（按值比较，热帧里别的字段变了不重建本页）。
#[derive(Clone, Debug, Default, PartialEq)]
struct ArenaFrame {
    ready: bool,
    lang: String,
    arena_revision: i64,
    offer: Option<ArenaOfferVM>,
    redraft: Option<ArenaRedraftVM>,
    season: Option<ArenaSeasonVM>,
    ladders: Option<CloudArenaClassesVM>,
    memory_reader_enabled: bool,
    cloud_stats_enabled: bool,
    cloud_degraded: bool,
}

impl ArenaFrame {
    fn of(state: Option<&MainState>) -> Self {
        let Some(s) = state else {
            return Self {
                lang: lang_or_default(""),
                ..Self::default()
            };
        };
        Self {
            ready: true,
            lang: lang_or_default(&s.lang),
            arena_revision: s.arena_revision,
            offer: s.hs.arena_offer.clone(),
            redraft: s.hs.arena_redraft.clone(),
            season: s.hs.arena_season.clone(),
            ladders: s.cloud.as_ref().and_then(|c| c.arena_classes.clone()),
            memory_reader_enabled: s.settings.memory_reader_enabled,
            cloud_stats_enabled: s.settings.cloud_stats_enabled,
            cloud_degraded: s.cloud.as_ref().and_then(|c| c.degraded).unwrap_or(false),
        }
    }
}

/// 页内状态的底账（TS 的模块级 `arenaCache` / `arenaLoaded` / `arenaShowAll` / `expandedArenaRuns` …）。
#[derive(Clone, Debug, Default)]
struct ArenaMemory {
    runs: Arc<Vec<ArenaRunVM>>,
    loaded: bool,
    /// 最近一次拉取失败（R-06）：保留上次缓存、页面显示失败提示
    load_error: bool,
    show_all: bool,
    ref_collapsed: bool,
    expanded: HashSet<String>,
    /// 拉取序号：乱序返回的旧列表不得覆盖新列表（R-06）
    fetch_seq: u64,
}

thread_local! {
    static MEMORY: RefCell<ArenaMemory> = RefCell::new(ArenaMemory::default());
    static REFETCH_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
    /// 当前挂载的那一页的信号（NEW-hmui-b1-12）：拉取回包 / 去抖定时器到点时写**此刻**挂着的页面，不写调度时捕获
    /// 的旧页（切走又在 150 ms 内切回时，旧定时器的结果此前只写进已释放的旧信号）
    static MOUNTED: Cell<Option<ArenaStore>> = const { Cell::new(None) };
    /// 参考榜「拉取中」计时（IR2-E-39 r8）：同 TS 模块级状态，切页往返不重置
    static REF_RETRY: RefCell<RefRetryClock> = RefCell::new(RefRetryClock::default());
    /// 「拉取中」到点重画的定时器（TS `arenaRefStallTimer`，同时只挂一个）
    static REF_STALL_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
}

/// 页面信号（`Copy`，可放进视图闭包）；初值取 [`ArenaMemory`]。
#[derive(Clone, Copy)]
struct ArenaStore {
    runs: RwSignal<Arc<Vec<ArenaRunVM>>>,
    loaded: RwSignal<bool>,
    load_error: RwSignal<bool>,
    show_all: RwSignal<bool>,
    ref_collapsed: RwSignal<bool>,
    expanded: RwSignal<HashSet<String>>,
    /// 参考榜「拉取中」超时集变了就 +1（TS 把 `arenaRefStalled` 放进 renderArena 指纹：到点那一帧必须重画）
    ref_tick: RwSignal<u64>,
}

impl ArenaStore {
    fn restore() -> Self {
        let m = MEMORY.with_borrow(Clone::clone);
        Self {
            runs: RwSignal::new(m.runs),
            loaded: RwSignal::new(m.loaded),
            load_error: RwSignal::new(m.load_error),
            show_all: RwSignal::new(m.show_all),
            ref_collapsed: RwSignal::new(m.ref_collapsed),
            expanded: RwSignal::new(m.expanded),
            ref_tick: RwSignal::new(0),
        }
    }
}

/// 两份页面信号是不是同一页（按信号身份比）。
fn same_page(a: &ArenaStore, b: &ArenaStore) -> bool {
    a.runs == b.runs
}

/// 登记当前挂载页；卸载时只撤自己这一页（新页可能已经挂上）。
fn mount(st: ArenaStore) {
    MOUNTED.set(Some(st));
    on_cleanup(move || release_mount(st));
}

fn release_mount(st: ArenaStore) {
    if MOUNTED.get().is_some_and(|m| same_page(&m, &st)) {
        MOUNTED.set(None);
    }
}

/// 拉取竞技场轮次（TS `maybeRefetchArena(true)`）：序号丢弃乱序旧响应；失败保留上次缓存并标失败态。
/// 底账先写（页面可能已切走），再写**当前挂载页**的信号（页面不在时只写底账，下次进页从底账恢复）。
async fn refetch() {
    let seq = MEMORY.with_borrow_mut(|m| {
        m.fetch_seq += 1;
        m.fetch_seq
    });
    let res = bridge::call("get_arena_runs", serde_json::json!({}))
        .await
        .and_then(|v| bridge::decode_reply_with("get_arena_runs", &v, crate::tree_de::arena_runs));
    let applied = MEMORY.with_borrow_mut(|m| {
        if m.fetch_seq != seq {
            return None;
        }
        match res {
            Ok(rows) => {
                m.runs = Arc::new(rows);
                m.load_error = false;
            }
            Err(ref err) => {
                bridge::report_error("get_arena_runs", err);
                m.load_error = true;
            }
        }
        m.loaded = true;
        Some((Arc::clone(&m.runs), m.load_error))
    });
    if let (Some((runs, error)), Some(st)) = (applied, MOUNTED.get()) {
        st.runs.set(runs);
        st.load_error.set(error);
        st.loaded.set(true);
    }
}

/// 150 ms 去抖后重拉（TS `scheduleArenaRefetch`）：本页不在前台时只标「未加载」，切回时由进页重拉接上。
/// 定时器不捕获页面信号：到点按当前挂载页写（NEW-hmui-b1-12）。
fn schedule_refetch(ctx: AppCtx) {
    REFETCH_TIMER.with_borrow_mut(|t| {
        if let Some(handle) = t.take() {
            handle.clear();
        }
    });
    let handle = crate::timers::timeout(
        move || {
            REFETCH_TIMER.with_borrow_mut(|t| *t = None);
            if ctx.tab.with_untracked(|t| matches!(t, Tab::Arena)) {
                spawn_local(refetch());
            } else {
                MEMORY.with_borrow_mut(|m| m.loaded = false);
                if let Some(st) = MOUNTED.get() {
                    st.loaded.set(false);
                }
            }
        },
        Duration::from_millis(150),
    );
    if let Ok(handle) = handle {
        REFETCH_TIMER.with_borrow_mut(|t| *t = Some(handle));
    }
}

/* ───────────────────────── 纯函数：数字与文案 ───────────────────────── */

/// 大样本压缩成 1.2k / 3.4M（TS `compactCount`，U9：行内格子只有一两个字的余量）。
fn compact_count(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    let abs = n.abs();
    let short = |v: f64, unit: &str| {
        let text = to_fixed(v, 1);
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    if abs >= 1_000_000.0 {
        short(n / 1_000_000.0, "M")
    } else if abs >= 1000.0 {
        short(n / 1000.0, "k")
    } else {
        js_num(js_round(n))
    }
}

/// `fmt('cloud.wr', { n: Math.round(v) })`。
fn pct_round(tr: Tr, v: f64) -> String {
    let n = js_num(js_round(v));
    tr.fmt("cloud.wr", &[("n", n.as_str())])
}

/// `fmt('cloud.wr', { n: v.toFixed(1) })`。
fn pct_fixed1(tr: Tr, v: f64) -> String {
    let n = to_fixed(v, 1);
    tr.fmt("cloud.wr", &[("n", n.as_str())])
}

/// 对套牌影响：带符号两位小数，正 `.pos` ▲ / 负 `.neg` ▼ / 零 ●。
fn impact_stat(tr: Tr, v: f64) -> OfferStat {
    let sign = if v > 0.0 { "+" } else { "" };
    OfferStat {
        label: tr.t("arena.offerDeckImpactLabel")(),
        value: format!("{sign}{}", to_fixed(v, 2)),
        tone: if v > 0.0 {
            "pos"
        } else if v < 0.0 {
            "neg"
        } else {
            ""
        },
        shape: if v > 0.0 {
            "good"
        } else if v < 0.0 {
            "bad"
        } else {
            "neutral"
        },
        sample: None,
    }
}

/// 三选一 / 重抽的胜率口径标签：`drawn` 抽到胜率，其余入组胜率。
fn offer_wr_label(tr: Tr, kind: Option<ArenaWrKind>) -> String {
    if kind == Some(ArenaWrKind::Drawn) {
        tr.t("arena.refDrawnWr")()
    } else {
        tr.t("arena.refDeckWr")()
    }
}

/// 逐抓的胜率口径标签：`deck` 入组胜率，其余抽到胜率（TS 历史轮次段的判法与三选一相反，照抄）。
fn pick_wr_label(tr: Tr, kind: Option<ArenaWrKind>) -> String {
    if kind == Some(ArenaWrKind::Deck) {
        tr.t("arena.refDeckWr")()
    } else {
        tr.t("arena.refDrawnWr")()
    }
}

/// 协同 slug 的文案（`tOr(arenaSynergyI18nKey(slug), slug)`：`RELATED` 走 `arena.synergy.*`，其余走 `race.*`）。
fn synergy_label(tr: Tr, slug: &str) -> String {
    let prefix = if slug == "RELATED" {
        "arena.synergy"
    } else {
        "race"
    };
    tr.enum_or_empty(prefix, Some(slug))
}

fn synergy_list(tr: Tr, synergies: &[String]) -> String {
    synergies
        .iter()
        .map(|s| synergy_label(tr, s))
        .collect::<Vec<_>>()
        .join(", ")
}

/// 统计口径 chip（`arena.statsClass` / `arena.statsGlobal`）；职业表写职业名（缺译回原文，R-21）。
fn stats_class_label(tr: Tr, context: Option<&ArenaStatContext>) -> Option<String> {
    let name = match context? {
        ArenaStatContext::Global => return None,
        ArenaStatContext::Deathknight => "DEATHKNIGHT",
        ArenaStatContext::Demonhunter => "DEMONHUNTER",
        ArenaStatContext::Druid => "DRUID",
        ArenaStatContext::Hunter => "HUNTER",
        ArenaStatContext::Mage => "MAGE",
        ArenaStatContext::Paladin => "PALADIN",
        ArenaStatContext::Priest => "PRIEST",
        ArenaStatContext::Rogue => "ROGUE",
        ArenaStatContext::Shaman => "SHAMAN",
        ArenaStatContext::Warlock => "WARLOCK",
        ArenaStatContext::Warrior => "WARRIOR",
    };
    let klass = t_enum(tr, "class", Some(name));
    Some(tr.fmt("arena.statsClass", &[("klass", klass.as_str())]))
}

/* ───────────────────────── 纯函数：两行卡牌行（§5.6） ───────────────────────── */

/// 行内 mini stat（TS `mkOfferStat`）：`标签 值`，可带样本量尾注。
#[derive(Clone, Debug, PartialEq)]
struct OfferStat {
    label: String,
    value: String,
    /// `pos` / `neg` / 空
    tone: &'static str,
    /// `good` / `bad` / `neutral` / 空
    shape: &'static str,
    /// 样本量尾注：(压缩数字, 悬停「样本 n」)
    sample: Option<(String, String)>,
}

impl OfferStat {
    fn plain(label: String, value: String) -> Self {
        Self {
            label,
            value,
            tone: "",
            shape: "",
            sample: None,
        }
    }

    fn text(&self) -> String {
        format!("{} {}", self.label, self.value)
    }

    fn class(&self) -> String {
        let mut class = String::from("arena-offer-stat");
        if !self.tone.is_empty() {
            class.push(' ');
            class.push_str(self.tone);
        }
        if !self.shape.is_empty() {
            class.push_str(" shape ");
            class.push_str(self.shape);
        }
        class
    }
}

/// 样本量尾注（`sample > 0` 才画）。
fn sample_tail(tr: Tr, n: Option<i64>) -> Option<(String, String)> {
    let n = n.filter(|n| *n > 0)?;
    let text = n.to_string();
    Some((
        compact_count(n as f64),
        tr.fmt("meta.sampleN", &[("n", text.as_str())]),
    ))
}

/// 卡名后的徽章 / chip（两行行的上行）。
#[derive(Clone, Debug, PartialEq)]
enum Line1 {
    Badge {
        text: String,
        tone: &'static str,
    },
    Chip {
        text: String,
        class: &'static str,
        tip: Option<String>,
    },
    PackageMark(String),
}

/// 44px 两行行（TS `mkDeckRow` + `makeTwoLineRow`）：宝石整行高，名字 / 计数 / 徽章进上行，mini stat 进下行。
#[derive(Clone, Debug, Default, PartialEq)]
struct TwoLineRow {
    /// 宝石数字（`String(cost)`）
    cost: String,
    name: String,
    right: String,
    /// `.pct` 槽：(文字, 附加类)；`None` 不造这一格
    pct: Option<(String, String)>,
    card_id: String,
    rarity: Option<String>,
    /// 行级语义类（`arena-offer-best` / `arena-offer-low-data` / `arena-offer-package` / `arena-redraft-replace`）
    classes: Vec<&'static str>,
    /// 重抽参考行（`data-redraft-card="1"`）
    redraft: bool,
    line1: Vec<Line1>,
    stats: Vec<OfferStat>,
    /// 悬停键值表（标题 = 卡名）
    kv: Vec<(String, String)>,
}

fn display_name(name: &str, card_id: &str) -> String {
    if name.is_empty() {
        card_id.to_owned()
    } else {
        name.to_owned()
    }
}

/// 传说组整组分（WP-4D，F1-06 a）：「整组 均 55.2 · 低 51.0」，部分组员有数据时补「m/n」；普通候选为空串。
fn package_score_text(tr: Tr, p: &ArenaOfferCard) -> String {
    let Some(avg) = p.package_avg.filter(|a| a.is_finite()) else {
        return String::new();
    };
    let avg_text = to_fixed(avg, 1);
    let min_text = to_fixed(p.package_min.unwrap_or(avg), 1);
    let text = tr.fmt(
        "arena.packageScore",
        &[("avg", avg_text.as_str()), ("min", min_text.as_str())],
    );
    match (p.package_scored, p.package_size) {
        (Some(m), Some(n)) if m < n => format!("{text} · {m}/{n}"),
        _ => text,
    }
}

/// 三选一候选的一行（TS `mkArenaOfferPanel` 循环体）。
fn offer_row(tr: Tr, p: &ArenaOfferCard) -> TwoLineRow {
    let recommended = p.recommended.unwrap_or(false);
    let low_data = p.low_data.unwrap_or(false);
    let package_card = p.is_package_card.unwrap_or(false);
    let name = display_name(&p.name, &p.card_id);
    let mut classes = Vec::new();
    if recommended {
        classes.push("arena-offer-best");
    }
    if low_data {
        classes.push("arena-offer-low-data");
    }
    if package_card {
        classes.push("arena-offer-package");
    }

    let mut line1 = Vec::new();
    if recommended {
        line1.push(Line1::Badge {
            text: tr.t("arena.offerRecommended")(),
            tone: "ok",
        });
    }
    // 低样本（§4.2）：○ +「样本少」，数值不变灰
    if low_data {
        line1.push(Line1::Badge {
            text: tr.t("state.lowSample")(),
            tone: "sample",
        });
    }
    // 协同取首个，其余折成 +N（U9）
    if let Some(first) = p.synergies.as_deref().and_then(<[String]>::first) {
        let extra = p.synergies.as_ref().map_or(0, Vec::len) - 1;
        let first = synergy_label(tr, first);
        let all = synergy_list(tr, p.synergies.as_deref().unwrap_or_default());
        line1.push(Line1::Chip {
            text: if extra > 0 {
                format!("{first} +{extra}")
            } else {
                first
            },
            class: "chip arena-offer-synergy",
            tip: Some(format!("{}: {all}", tr.t("arena.synergyLabel")())),
        });
    }
    if package_card {
        line1.push(Line1::PackageMark(tr.t("arena.offerPackage")()));
    }
    let group = package_score_text(tr, p);
    if !group.is_empty() {
        line1.push(Line1::Chip {
            text: group,
            class: "chip arena-offer-group",
            tip: Some(tr.t("arena.packageTip")()),
        });
    }

    // 下行四格：入组 / 抽到胜率（带样本尾注）· 选取率 · 对套牌影响 · 6+ 胜选取率
    let mut stats = Vec::new();
    if let Some(wr) = p.wr.filter(|v| v.is_finite()) {
        stats.push(OfferStat {
            label: offer_wr_label(tr, p.wr_kind),
            value: pct_fixed1(tr, wr),
            tone: "",
            // 形状通道取宿主色阶（WrTone），不在前端比阈值
            shape: wr_tone(p.wr_tone).map_or("", tone_shape),
            sample: sample_tail(tr, p.n),
        });
    }
    if let Some(v) = p.pick_rate.filter(|v| v.is_finite()) {
        stats.push(OfferStat::plain(
            tr.t("arena.offerPickRateLabel")(),
            pct_round(tr, v),
        ));
    }
    if let Some(v) = p.deck_impact.filter(|v| v.is_finite()) {
        stats.push(impact_stat(tr, v));
    }
    if let Some(v) = p.pick_rate_high_wins.filter(|v| v.is_finite()) {
        stats.push(OfferStat::plain(
            tr.t("arena.offerPickRateHighLabel")(),
            pct_round(tr, v),
        ));
    }

    TwoLineRow {
        cost: p.cost.to_string(),
        right: p.rank_score.map_or_else(String::new, |s| {
            let n = to_fixed(s, 1);
            tr.fmt("arena.offerScore", &[("n", n.as_str())])
        }),
        pct: None,
        card_id: p.card_id.clone(),
        rarity: p.rarity.clone(),
        classes,
        redraft: false,
        line1,
        stats,
        kv: offer_kv(tr, p),
        name,
    }
}

/// 候选行的悬停键值表（原先压在 `.pct` title 里的十二段说明，§5.6 / §6.10）。
fn offer_kv(tr: Tr, p: &ArenaOfferCard) -> Vec<(String, String)> {
    let mut kv = Vec::new();
    if let Some(wr) = p.wr {
        kv.push((offer_wr_label(tr, p.wr_kind), pct_fixed1(tr, wr)));
    }
    if let Some(n) = p.n {
        kv.push((tr.t("arena.sampleLabel")(), n.to_string()));
    }
    if let Some(played) = p.played_wr {
        let value = match p.played_n {
            Some(n) => format!("{}% ({n})", js_num(js_round(played))),
            None => pct_round(tr, played),
        };
        kv.push((tr.t("arena.refPlayedWr")(), value));
    }
    if let Some(v) = p.pick_rate {
        kv.push((tr.t("arena.refPickRate")(), pct_round(tr, v)));
    }
    if let Some(v) = p.pick_rate_high_wins {
        kv.push((tr.t("arena.refPickRateHigh")(), pct_round(tr, v)));
    }
    if let Some(v) = p.pick_rate_impact {
        kv.push((tr.t("arena.pickRateImpactLabel")(), to_fixed(v, 1)));
    }
    if let Some(v) = p.deck_impact {
        kv.push((tr.t("arena.offerDeckImpactLabel")(), to_fixed(v, 1)));
    }
    if let Some(v) = p.projected_deck_score {
        kv.push((tr.t("arena.projectedLabel")(), to_fixed(v, 1)));
    }
    if let Some(v) = p.rank_score {
        kv.push((tr.t("arena.scoreLabel")(), to_fixed(v, 1)));
    }
    if let Some(v) = p.deck_adj.filter(|v| *v != 0.0 && !v.is_nan()) {
        kv.push((tr.t("arena.deckAdjLabel")(), js_num(v)));
    }
    if let Some(syn) = p.synergies.as_deref().filter(|s| !s.is_empty()) {
        kv.push((tr.t("arena.synergyLabel")(), synergy_list(tr, syn)));
    }
    if p.low_data.unwrap_or(false) {
        kv.push((tr.t("state.lowSample")(), tr.t("arena.offerLowData")()));
    }
    if let Some(v) = p.package_avg {
        kv.push((tr.t("arena.packageAvgLabel")(), to_fixed(v, 1)));
    }
    if let Some(v) = p.package_min {
        kv.push((tr.t("arena.packageMinLabel")(), to_fixed(v, 1)));
    }
    if let (Some(m), Some(n)) = (p.package_scored, p.package_size) {
        if m < n {
            let (m, n) = (m.to_string(), n.to_string());
            kv.push((
                tr.t("arena.packageCellLabel")(),
                tr.fmt(
                    "arena.packageScored",
                    &[("m", m.as_str()), ("n", n.as_str())],
                ),
            ));
        }
    }
    kv
}

/// 三选一为空时的三种空态（§5.6 / §4.2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OfferEmpty {
    /// 只读内存侧车未开：info +「去设置」
    NeedMemory,
    /// 云端环境数据关：info +「去设置」
    NeedCloud,
    /// 等待选牌：unknown
    Waiting,
}

fn offer_empty(frame: &ArenaFrame) -> OfferEmpty {
    if !frame.memory_reader_enabled {
        OfferEmpty::NeedMemory
    } else if !frame.cloud_stats_enabled {
        OfferEmpty::NeedCloud
    } else {
        OfferEmpty::Waiting
    }
}

/// 三选一标题右侧的统计口径 chip：职业表写职业，全职业表且有候选写「全职业」，否则不挂。
fn offer_context_label(tr: Tr, offer: Option<&ArenaOfferVM>) -> Option<String> {
    let offer = offer?;
    stats_class_label(tr, offer.stats_context.as_ref())
        .or_else(|| (!offer.cards.is_empty()).then(|| tr.t("arena.statsGlobal")()))
}

fn offer_context_tip(tr: Tr, offer: &ArenaOfferVM) -> String {
    offer.class_wr.map_or_else(String::new, |wr| {
        tr.fmt("arena.classBaseline", &[("wr", &pct_fixed1(tr, wr))])
    })
}

/// 重抽参考的一行（TS `mkArenaRedraftPanel` 循环体）。
fn redraft_row(tr: Tr, c: &ArenaRedraftCardVM) -> TwoLineRow {
    let replace = c.replace_count.unwrap_or(0);
    let low_data = c.low_data.unwrap_or(false);
    let mut line1 = Vec::new();
    if replace > 0 {
        let n = replace.to_string();
        line1.push(Line1::Badge {
            text: if c.count > 1 {
                tr.fmt("arena.redraftReplaceN", &[("n", n.as_str())])
            } else {
                tr.t("arena.redraftReplace")()
            },
            tone: "warn",
        });
    }
    if low_data {
        line1.push(Line1::Badge {
            text: tr.t("state.lowSample")(),
            tone: "sample",
        });
    }
    let mut stats = vec![OfferStat {
        sample: sample_tail(tr, c.n),
        ..OfferStat::plain(
            tr.t("arena.scoreLabel")(),
            c.score
                .filter(|s| s.is_finite())
                .map_or_else(|| tr.t("arena.redraftNoScore")(), |s| to_fixed(s, 1)),
        )
    }];
    if let Some(v) = c.deck_impact.filter(|v| v.is_finite()) {
        stats.push(impact_stat(tr, v));
    }
    let mut kv = Vec::new();
    if let Some(wr) = c.wr {
        kv.push((offer_wr_label(tr, c.wr_kind), pct_fixed1(tr, wr)));
    }
    if let Some(n) = c.n {
        kv.push((tr.t("arena.sampleLabel")(), n.to_string()));
    }
    if low_data {
        kv.push((tr.t("state.lowSample")(), tr.t("arena.offerLowData")()));
    }
    if replace > 0 {
        kv.push((tr.t("arena.redraftReplace")(), tr.t("arena.redraftTip")()));
    }
    TwoLineRow {
        cost: c.cost.to_string(),
        name: display_name(&c.name, &c.card_id),
        right: if c.count > 1 {
            format!("×{}", c.count)
        } else {
            String::new()
        },
        pct: None,
        card_id: c.card_id.clone(),
        rarity: None,
        classes: if replace > 0 {
            vec!["arena-redraft-replace"]
        } else {
            Vec::new()
        },
        redraft: true,
        line1,
        stats,
        kv,
    }
}

/// 高胜率参考榜的一行（TS `mkArenaRefPanel` 循环体）：胜率在上行 `.pct`，样本 / 选取率 / 提供样本进下行。
fn ref_row(tr: Tr, p: &ArenaRefCard) -> TwoLineRow {
    let wr_label = if p.wr_kind == "drawn" {
        tr.t("arena.refDrawnWr")()
    } else {
        tr.t("arena.refDeckWr")()
    };
    let wr_text = pct_round(tr, p.wr);
    let mut kv = vec![(wr_label, wr_text.clone())];
    let mut stats = Vec::new();
    if p.n > 0.0 && p.n.is_finite() {
        kv.push((tr.t("arena.sampleLabel")(), js_num(p.n)));
        stats.push(OfferStat::plain(
            tr.t("arena.sampleLabel")(),
            compact_count(p.n),
        ));
    }
    if let Some(v) = p.pick_rate.filter(|v| v.is_finite()) {
        kv.push((tr.t("arena.refPickRate")(), pct_round(tr, v)));
        stats.push(OfferStat::plain(
            tr.t("arena.refPickRate")(),
            pct_round(tr, v),
        ));
    }
    if p.offered_n > 0.0 && p.offered_n.is_finite() {
        kv.push((tr.t("arena.offeredLabel")(), js_num(p.offered_n)));
        stats.push(OfferStat::plain(
            tr.t("arena.offeredLabel")(),
            compact_count(p.offered_n),
        ));
    }
    TwoLineRow {
        cost: js_num(p.cost),
        name: display_name(&p.name, &p.card_id),
        right: String::new(),
        pct: Some((wr_text, pct_tone_class(wr_tone(p.wr_tone)))),
        card_id: p.card_id.clone(),
        rarity: None,
        classes: Vec::new(),
        redraft: false,
        line1: Vec::new(),
        stats,
        kv,
    }
}

/* ───────────────────────── 纯函数：参考榜空态 / 副标题 ───────────────────────── */

/// 参考榜为空的原因（IR-H2-09；顺序即优先级）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefEmpty {
    /// 云统计关：info +「去设置」（IR2-E-39：只跳设置行，不替用户开联网）
    CloudOff,
    /// 云端降级：err +「重试」
    FetchFailed,
    /// 宿主给了空表 = 该职业（+中立）在当前统计里没有数据
    NoClassData,
    /// 模式未定：首局后自动确定（IR2-G-24，不是警告）
    AutoMode,
    /// 还在拉取：刚进入时不同时给「重试」，持续 20 s 仍没表才补（IR2-E-39，r8）
    Loading,
}

fn ref_empty(frame: &ArenaFrame, run: &ArenaRunVM) -> RefEmpty {
    if !frame.cloud_stats_enabled {
        RefEmpty::CloudOff
    } else if frame.cloud_degraded {
        RefEmpty::FetchFailed
    } else if run.ref_cards.is_some() {
        RefEmpty::NoClassData
    } else if run.mode.is_none() {
        RefEmpty::AutoMode
    } else {
        RefEmpty::Loading
    }
}

fn ref_empty_sub(tr: Tr, reason: RefEmpty) -> String {
    match reason {
        RefEmpty::CloudOff => tr.t("arena.refUnavailable")(),
        RefEmpty::FetchFailed => tr.t("arena.refEmpty.failedSub")(),
        RefEmpty::NoClassData => tr.t("arena.refEmpty.noDataSub")(),
        RefEmpty::AutoMode | RefEmpty::Loading => tr.t("arena.refEmpty.loadingSub")(),
    }
}

/* ───────────────────────── 纯函数：参考榜「拉取中」超时重试（IR2-E-39 r8） ───────────────────────── */

/// 参考榜落在「拉取中」持续这么久仍没表才补「重试」（TS `ARENA_REF_RETRY_AFTER_MS`）。
const REF_RETRY_AFTER_MS: f64 = 20_000.0;

/// 「拉取中」计时的底账（TS `appArena.ts` 模块级 `arenaRefLoadingSince` / `arenaRefStalled`）。
/// 只存毫秒数、不碰 DOM，时刻由调用方传入（生产 `js_sys::Date::now()`，单测直接给数）。
#[derive(Debug, Default)]
struct RefRetryClock {
    /// 轮次 id → 进入「拉取中」的时刻（ms）
    since: BTreeMap<String, f64>,
    /// 已超时、该露出「重试」的轮次
    stalled: BTreeSet<String>,
}

/// 一次判定的结果：已超时，或还差多少毫秒到点。
#[derive(Clone, Copy, Debug, PartialEq)]
enum RefStall {
    Stalled,
    Wait(f64),
}

impl RefRetryClock {
    /// TS `arenaRefLoadingStalled`：起点只记一次（副标题与正文各问一次、热帧重画都不会重置它）。
    fn observe(&mut self, run_id: &str, now: f64) -> RefStall {
        let since = *self.since.entry(run_id.to_owned()).or_insert(now);
        let left = REF_RETRY_AFTER_MS - (now - since);
        if left <= 0.0 {
            self.stalled.insert(run_id.to_owned());
            RefStall::Stalled
        } else {
            RefStall::Wait(left)
        }
    }

    /// TS `clearArenaRefLoading`：拿到表、换成别的原因（云统计关 / 降级 / 空表）或点了「重试」。
    fn clear(&mut self, run_id: &str) {
        self.since.remove(run_id);
        self.stalled.remove(run_id);
    }

    /// 到点重算（TS 定时器回调）：到点的轮次记进超时集，返回「超时集变没变」（变了才重画）与
    /// 「最近一个还没到点的轮次还差多久」（TS 只定一次；这里接着定，同时有几轮在拉取也不漏）。
    fn tick(&mut self, now: f64) -> (bool, Option<f64>) {
        let mut changed = false;
        let mut next: Option<f64> = None;
        for (id, &since) in &self.since {
            let left = REF_RETRY_AFTER_MS - (now - since);
            if left <= 0.0 {
                changed |= self.stalled.insert(id.clone());
            } else {
                next = Some(next.map_or(left, |n| n.min(left)));
            }
        }
        (changed, next)
    }
}

/// 参考榜是否「还在拉取」（TS `arenaRefEmptyReason` 的 `loading`：没有表、云统计开着、没降级），
/// 即 [`ref_empty`] 落到 `AutoMode` / `Loading` 两支。
fn ref_loading(frame: &ArenaFrame, run: &ArenaRunVM) -> bool {
    run.ref_cards.is_none() && frame.cloud_stats_enabled && !frame.cloud_degraded
}

/// 每次渲染参考榜走一步：不在「拉取中」就清掉起点（返回 `None`）；在就记起点、返回是否超时 / 还差多久。
fn ref_retry_step(
    clock: &mut RefRetryClock,
    loading: bool,
    run_id: &str,
    now: f64,
) -> Option<RefStall> {
    if !loading {
        clock.clear(run_id);
        return None;
    }
    Some(clock.observe(run_id, now))
}

/// 参考副标题的职业（宿主 `refKlass`，同 `arenaPickScore.arenaRefKlass` 口径）：职业名，全中立写 `arena.refNeutral`。
fn ref_klass_label(tr: Tr, ref_klass: Option<&str>) -> String {
    match ref_klass.filter(|k| !k.is_empty()) {
        Some(klass) => t_enum(tr, "class", Some(klass)),
        None => tr.t("arena.refNeutral")(),
    }
}

/// `.pct` 的附加类：宿主色阶 + 对应形状（`wr-mid shape neutral`）；宿主没给色阶时不上色。
fn pct_tone_class(tone: Option<&str>) -> String {
    tone.map(|t| format!("{t} shape {}", tone_shape(t)))
        .unwrap_or_default()
}

/// 参考榜折叠头的副标题：有榜时「职业 · 统计模式」，否则写空态原因。
fn ref_sub(tr: Tr, frame: &ArenaFrame, run: &ArenaRunVM) -> String {
    if !run.ref_cards.as_deref().is_some_and(|c| !c.is_empty()) {
        return ref_empty_sub(tr, ref_empty(frame, run));
    }
    let mode = if run.stats_mode == Some(ArenaStatsMode::Underground) {
        t_or(tr, "arena.mode.underground", "Underground".to_owned())
    } else {
        t_or(tr, "arena.mode.normal", "Arena".to_owned())
    };
    let klass = ref_klass_label(tr, run.ref_klass.as_deref());
    format!(
        "{} · {mode}",
        tr.fmt("arena.refSub", &[("klass", klass.as_str())])
    )
}

/* ───────────────────────── 纯函数：轮次卡 ───────────────────────── */

/// 模式下拉的一项。
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModeOption {
    value: &'static str,
    label: String,
    selected: bool,
    disabled: bool,
}

/// 模式下拉（IR2-G-24）：模式未定时「自动（首局后确定）」占位项**先**插入、预选且禁用——`<select>` 在没有
/// 选中项时插入第一个可选项会自动选中它，占位项放后面就成了两个选中项、按规范留后一个。
fn mode_options(tr: Tr, mode: Option<ArenaMode>) -> Vec<ModeOption> {
    let mut out = Vec::new();
    if mode.is_none() {
        out.push(ModeOption {
            value: "",
            label: tr.t("arena.mode.auto")(),
            selected: true,
            disabled: true,
        });
    }
    out.push(ModeOption {
        value: "normal",
        label: tr.t("arena.mode.normal")(),
        selected: mode == Some(ArenaMode::Normal),
        disabled: false,
    });
    out.push(ModeOption {
        value: "underground",
        label: tr.t("arena.mode.underground")(),
        selected: mode == Some(ArenaMode::Underground),
        disabled: false,
    });
    out
}

/// 下拉当前值（改值失败时回滚到它）。
fn mode_value(mode: Option<ArenaMode>) -> &'static str {
    match mode {
        Some(ArenaMode::Normal) => "normal",
        Some(ArenaMode::Underground) => "underground",
        None => "",
    }
}

/// 英雄名（`arenaHeroLabel`）：卡名 → 卡 id → 「英雄」。
fn hero_label(tr: Tr, run: &ArenaRunVM) -> String {
    run.hero_name
        .clone()
        .filter(|n| !n.is_empty())
        .or_else(|| run.hero_card_id.clone().filter(|id| !id.is_empty()))
        .unwrap_or_else(|| tr.t("arena.hero")())
}

/// 套分文案（`arena.runScore`）。
fn run_score_text(tr: Tr, score: f64) -> String {
    let n = to_fixed(score, 1);
    tr.fmt("arena.runScore", &[("n", n.as_str())])
}

fn record_text(tr: Tr, wins: i64, losses: i64) -> String {
    let (w, l) = (wins.to_string(), losses.to_string());
    tr.fmt("arena.record", &[("w", w.as_str()), ("l", l.as_str())])
}

/// 历史轮次每一抓（TS `renderArenaContent` 的 picks 循环）：右侧只写评分数字（IR2-E-32），「评分」二字
/// 进悬停键值表；胜率进 `.pct`（没有时给空串，列宽不抖）。
fn pick_row(tr: Tr, p: &ArenaOfferCard) -> CardRowData {
    let name = display_name(&p.name, &p.card_id);
    let (pct, pct_class) = match p.wr.filter(|v| v.is_finite()) {
        Some(wr) => (pct_round(tr, wr), pct_tone_class(wr_tone(p.wr_tone))),
        None => (String::new(), String::new()),
    };
    let mut kv = Vec::new();
    if let Some(wr) = p.wr {
        kv.push((pick_wr_label(tr, p.wr_kind), pct_round(tr, wr)));
        // 样本量：宿主的每抓评分序列化自 ArenaOfferCard，只有 n（C2-07）
        if let Some(n) = p.n.filter(|n| *n > 0) {
            kv.push((tr.t("arena.sampleLabel")(), n.to_string()));
        }
    }
    if let Some(s) = p.rank_score {
        kv.push((tr.t("arena.scoreLabel")(), to_fixed(s, 1)));
    }
    if p.wr.is_some() {
        if let Some(adj) = p.deck_adj.filter(|v| *v != 0.0 && !v.is_nan()) {
            kv.push((tr.t("arena.deckAdjLabel")(), js_num(adj)));
        }
        if let Some(syn) = p.synergies.as_deref().filter(|s| !s.is_empty()) {
            kv.push((tr.t("arena.tribeLabel")(), synergy_list(tr, syn)));
        }
    }
    CardRowData {
        cost: p.cost as i32,
        right: p.rank_score.map_or_else(String::new, |s| to_fixed(s, 1)),
        pct: Some(pct),
        pct_class,
        card_id: (!p.card_id.is_empty()).then(|| p.card_id.clone()),
        rarity: p.rarity.clone(),
        tip_title: (!kv.is_empty()).then(|| name.clone()),
        tip_kv: kv,
        name,
        ..CardRowData::default()
    }
}

/// 备牌区（IR2-I-08，用户裁决）：不进牌库的按主人分组列卡；「组卡时并入牌库」类（带 `mergeCopies`）
/// 已按份数并进牌表，这里只写一行出处说明。返回 (分组: 标题 + 行, 出处说明)。
fn sideboard_sections(
    tr: Tr,
    entries: &[ArenaRunSideboardRow],
) -> (Vec<(String, Vec<CardRowData>)>, Vec<String>) {
    let merged = |e: &ArenaRunSideboardRow| e.merge_copies.is_some_and(|m| m != 0);
    let mut owners: Vec<&str> = Vec::new();
    for e in entries.iter().filter(|e| !merged(e)) {
        if !owners.contains(&e.owner_card_id.as_str()) {
            owners.push(&e.owner_card_id);
        }
    }
    let groups = owners
        .into_iter()
        .map(|owner| {
            let group: Vec<&ArenaRunSideboardRow> = entries
                .iter()
                .filter(|e| !merged(e) && e.owner_card_id == owner)
                .collect();
            let owner_name = group
                .first()
                .map(|e| e.owner_name.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(owner);
            let title = tr.fmt("arena.sideboard", &[("owner", owner_name)]);
            let rows = group
                .into_iter()
                .map(|e| {
                    let base = display_name(&e.name, &e.card_id);
                    CardRowData {
                        cost: e.cost as i32,
                        name: if e.count > 1 {
                            format!("{base} ×{}", e.count)
                        } else {
                            base
                        },
                        right: String::new(),
                        pct: Some(String::new()),
                        card_id: (!e.card_id.is_empty()).then(|| e.card_id.clone()),
                        ..CardRowData::default()
                    }
                })
                .collect();
            (title, rows)
        })
        .collect();
    let notes = entries
        .iter()
        .filter_map(|e| {
            let copies = e.merge_copies.filter(|m| *m != 0)?;
            let owner = display_name(&e.owner_name, &e.owner_card_id);
            let name = display_name(&e.name, &e.card_id);
            let n = (e.count * copies).to_string();
            Some(tr.fmt(
                "arena.sideboardMerge",
                &[
                    ("owner", owner.as_str()),
                    ("name", name.as_str()),
                    ("n", n.as_str()),
                ],
            ))
        })
        .collect();
    (groups, notes)
}

/* ───────────────────────── 纯函数：右栏 ───────────────────────── */

/// 赛季摘要（§5.6，D-15）：普通 / 地下分列各一行四格；旧宿主没给分列时退回合并的一行。
#[derive(Clone, Debug, PartialEq)]
enum SeasonBlocks {
    Single(Vec<MetricModel>),
    Modes(Vec<(String, Vec<MetricModel>)>),
}

/// 一行四格 `.metric.mini`：本季场次 / W-L / 场均胜 / 高胜（普通 = 满 5 胜，地下 = 10+）。
struct SeasonLine {
    games: i64,
    wins: i64,
    losses: i64,
    avg_wins: Option<f64>,
    avg_score: Option<f64>,
    high_wins: i64,
    /// `Some(true)` 普通赛制（高胜写「满胜」）；`Some(false)` 地下；`None` 合并行
    normal: Option<bool>,
}

fn season_metrics(tr: Tr, line: &SeasonLine) -> Vec<MetricModel> {
    let games = line.games.to_string();
    let perfect = line.normal == Some(true);
    let high = line.high_wins.to_string();
    vec![
        MetricModel {
            label: tr.t("arena.seasonGamesLabel")(),
            value: games,
            sub: None,
            tip: Some(tr.fmt_plural("arena.seasonGames", line.games, &[])),
        },
        MetricModel {
            label: tr.t("nav.matches")(),
            value: record_text(tr, line.wins, line.losses),
            sub: None,
            tip: None,
        },
        MetricModel {
            label: tr.t("arena.seasonAvgWinsLabel")(),
            value: line.avg_wins.map(js_num).unwrap_or_default(),
            sub: line.avg_score.map(|s| {
                let n = js_num(s);
                tr.fmt("arena.seasonAvgScore", &[("n", n.as_str())])
            }),
            tip: line
                .avg_wins
                .map(|a| fmt_plural_num(tr, "arena.seasonAvgWins", a, &[])),
        },
        MetricModel {
            label: if perfect {
                tr.t("arena.seasonPerfectLabel")()
            } else {
                tr.t("arena.seasonHighWinsLabel")()
            },
            value: if line.high_wins != 0 {
                high.clone()
            } else {
                String::new()
            },
            sub: None,
            tip: (line.high_wins != 0).then(|| {
                let key = if perfect {
                    "arena.seasonPerfect"
                } else {
                    "arena.seasonHighWins"
                };
                tr.fmt(key, &[("n", high.as_str())])
            }),
        },
    ]
}

fn season_blocks(tr: Tr, season: &ArenaSeasonVM) -> SeasonBlocks {
    let modes: Vec<(String, SeasonLine)> = [
        (
            season.normal.as_ref(),
            tr.t("arena.seasonMode.normal")(),
            true,
        ),
        (
            season.underground.as_ref(),
            tr.t("arena.seasonMode.underground")(),
            false,
        ),
    ]
    .into_iter()
    .filter_map(|(part, head, normal)| {
        let part = part.filter(|p| p.games != 0)?;
        Some((
            head,
            SeasonLine {
                games: part.games,
                wins: part.wins,
                losses: part.losses,
                avg_wins: part.avg_wins,
                avg_score: None,
                high_wins: part.high_wins,
                normal: Some(normal),
            },
        ))
    })
    .collect();
    if modes.is_empty() {
        return SeasonBlocks::Single(season_metrics(
            tr,
            &SeasonLine {
                games: season.games,
                wins: season.wins,
                losses: season.losses,
                avg_wins: season.avg_wins,
                avg_score: season.avg_score,
                high_wins: season.high_wins,
                normal: None,
            },
        ));
    }
    SeasonBlocks::Modes(
        modes
            .into_iter()
            .map(|(head, line)| (head, season_metrics(tr, &line)))
            .collect(),
    )
}

/// 职业梯队一行（§5.6）：名次 + 20px 职业 tile + 职业名 + 胜率（色阶 + 形状）+ 细条。
#[derive(Clone, Debug, PartialEq)]
struct LadderRow {
    rank: String,
    klass: String,
    name: String,
    wr_text: String,
    /// 细条长度（0–100 夹紧）
    wr: f64,
    /// 宿主色阶类名（`wr-high` / `wr-mid` / `wr-low`；没给时空串）
    tone: String,
    kv: Vec<(String, String)>,
}

fn ladder_rows(tr: Tr, rows: &[CloudArenaClassRow]) -> Vec<LadderRow> {
    rows.iter()
        .take(LADDER_LIMIT)
        .enumerate()
        .map(|(i, row)| {
            let klass = row.player_class.to_ascii_uppercase();
            let name = t_enum(tr, "class", Some(klass.as_str()));
            let wr_text = pct_fixed1(tr, row.wr);
            LadderRow {
                rank: (i + 1).to_string(),
                kv: vec![
                    (tr.t("matches.metric.winrate")(), wr_text.clone()),
                    (tr.t("matches.metric.games")(), row.games.to_string()),
                    (tr.t("matches.filter.won")(), row.wins.to_string()),
                ],
                klass,
                name,
                wr_text,
                wr: row.wr,
                tone: wr_tone(row.wr_tone).unwrap_or_default().to_owned(),
            }
        })
        .collect()
}

/// 「高胜场次」列表：入选与次序都读宿主 `highWinRank`（门槛同 `hs.arenaSeason.highWins`，胜场降序、同胜场
/// 套分降序由宿主排好）；每行「时间 · 英雄 · 战绩 · 套分」。返回 (轮次 id, 文案)。
fn high_win_rows(
    tr: Tr,
    runs: &[ArenaRunVM],
    fmt_time: &dyn Fn(i64) -> String,
) -> Vec<(String, String)> {
    let mut high: Vec<(i64, &ArenaRunVM)> = runs
        .iter()
        .filter_map(|r| r.high_win_rank.map(|rank| (rank, r)))
        .collect();
    crate::pages::sort_pairs_by_key(&mut high);
    high.into_iter()
        .map(|(_, run)| {
            let parts = [
                fmt_time(run.start_ts),
                hero_label(tr, run),
                record_text(tr, run.wins, run.losses),
                run.score.map(|s| run_score_text(tr, s)).unwrap_or_default(),
            ];
            let text = parts
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            (run.id.clone(), text)
        })
        .collect()
}

/* ───────────────────────── 视图：小件 ───────────────────────── */

/// 宝石类（`gem` + 稀有度白名单小写；§3.2）。
fn gem_class(rarity: Option<&str>) -> String {
    const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];
    match rarity.filter(|r| RARITIES.contains(r)) {
        Some(r) => format!("gem r-{}", r.to_ascii_lowercase()),
        None => "gem".to_owned(),
    }
}

fn stat_view(stat: OfferStat) -> impl IntoView {
    let class = stat.class();
    let text = stat.text();
    let tail = stat.sample.map(|(n, tip)| {
        let title = tip.clone();
        view! { <i class="arena-stat-n" data-tip=tip title=title>{n}</i> }
    });
    view! {
        <span class=class style:white-space="nowrap">
            {text}
            {tail}
        </span>
    }
}

fn line1_view(item: Line1) -> AnyView {
    match item {
        Line1::Badge { text, tone } => badge(text, tone).into_any(),
        Line1::Chip { text, class, tip } => {
            let title = tip.clone();
            view! { <span class=class data-tip=tip title=title>{text}</span> }.into_any()
        }
        Line1::PackageMark(text) => {
            view! { <span class="arena-offer-package-mark">{text}</span> }.into_any()
        }
    }
}

fn two_line_row_view(row: TwoLineRow) -> AnyView {
    let mut class = String::from("deck-row");
    for c in &row.classes {
        class.push(' ');
        class.push_str(c);
    }
    class.push_str(" hm-cardrow two-line");
    let card_id = (!row.card_id.is_empty()).then(|| row.card_id.clone());
    let tabindex = card_id.as_ref().map(|_| "0");
    let background = card_id.as_deref().map(card_art_tile_css);
    let gem = gem_class(row.rarity.as_deref());
    let (kv_json, kv_title) = tip_kv_attrs(&row.kv).unzip();
    let kv_head = kv_json.as_ref().map(|_| row.name.clone());
    let redraft = row.redraft.then_some("1");
    let (name_tip, name_title) = (row.name.clone(), row.name.clone());
    let pct = row.pct.map(|(text, extra)| {
        let class = if extra.is_empty() {
            "pct".to_owned()
        } else {
            format!("pct {extra}")
        };
        view! { <div class=class>{text}</div> }
    });
    let line1 = row.line1.into_iter().map(line1_view).collect_view();
    let line2 = (!row.stats.is_empty()).then(|| {
        let stats = row
            .stats
            .into_iter()
            .map(stat_view)
            .map(IntoAny::into_any)
            .collect_view();
        view! { <div class="arena-offer-line2">{stats}</div> }
    });
    view! {
        <div
            class=class
            data-card-id=card_id
            tabindex=tabindex
            data-redraft-card=redraft
            data-tip-kv=kv_json
            data-tip-title=kv_head
            title=kv_title
            style:background-image=background
        >
            <div class="shade"></div>
            <div class=gem>{row.cost}</div>
            <div class="arena-offer-body">
                <div class="arena-offer-line1">
                    <div class="name" data-tip=name_tip title=name_title data-tip-overflow="">
                        <span>{row.name}</span>
                    </div>
                    <div class="cnt">{row.right}</div>
                    {pct}
                    {line1}
                </div>
                {line2}
            </div>
        </div>
    }
    .into_any()
}

/// 英雄卡图 `error` 时的下一档（TS `bindImgSrcFallback` 同序）：当前 `src` 在回退链里的后一个；耗尽（或当前 `src`
/// 不在链里）为 `None`。
fn next_art_src<'a>(urls: &'a [String], current: Option<&str>) -> Option<&'a str> {
    urls.iter()
        .position(|u| current == Some(u.as_str()))
        .and_then(|i| urls.get(i + 1))
        .map(String::as_str)
}

/// 轮次头行的英雄 tile：安全占位图标常在，卡图按回退链逐档尝试，耗尽即藏起（TS `bindImgSrcFallback` 耗尽时摘掉 `<img>`，
/// 看到的同是只剩占位图标）。
///
/// `<img>` 是静态节点、回退在 `error` 回调里按当前 `src` 找下一档（w3-perf-churn）：此前图片挂在读回退档信号的
/// 闭包里，轮次列表每次原位重建都整段换新 `<img>`（tachys 0.2.18 `reactive_graph/mod.rs:77–83`），重新请求卡图且
/// 回退档归零。现在列表原位重建时 `src` 按值比较、没变不写，已回退到的档位留在节点上。
///
/// 耗尽只挂 `hidden`、不摘节点（R13-X4）：节点归 tachys 管，在它之外 `remove()` 之后，原位重建把下一轮的 `src` 写到
/// 脱离文档的节点上（经「无图」再回来连挂载点都没了），槽位一直丢图到切页重挂。换卡后新 `src` 加载成功（`load`）再摘掉
/// `hidden`；`error` 与 `load` 的处理闭包随重建换新（tachys `html/event.rs` rebuild 先摘旧监听再挂新的），按的是本轮的回退链。
fn hero_tile(card_id: Option<&str>) -> impl IntoView {
    let urls = card_id.map(card_art_tile_urls).unwrap_or_default();
    let img = urls.first().cloned().map(|src| {
        let on_error = move |ev: web_sys::ErrorEvent| {
            let img = event_target::<web_sys::Element>(&ev);
            let _set = match next_art_src(&urls, img.get_attribute("src").as_deref()) {
                Some(next) => img.set_attribute("src", next),
                None => img.set_attribute("hidden", ""),
            };
        };
        let on_load = move |ev: web_sys::Event| {
            let _shown = event_target::<web_sys::Element>(&ev).remove_attribute("hidden");
        };
        view! { <img alt="" src=src on:error=on_error on:load=on_load /> }
    });
    view! {
        <span class="arena-run-hero-tile" aria-hidden="true">
            {icon("i-arena", "ic")}
            {img}
        </span>
    }
}

/* ───────────────────────── 视图：轮次卡 ───────────────────────── */

/// 本页视图共用的句柄。
#[derive(Clone, Copy)]
struct Env {
    ctx: AppCtx,
    tr: Tr,
    st: ArenaStore,
}

fn run_head(env: Env, lang: &str, run: &ArenaRunVM, done: bool) -> impl IntoView {
    let tr = env.tr;
    let hero = hero_label(tr, run);
    let (hero_tip, hero_title) = (hero.clone(), hero.clone());
    let pill_class = match run.tone {
        Some(ArenaRecordTone::Good) => "pill ok",
        Some(ArenaRecordTone::Bad) => "pill err",
        None => "pill",
    };
    let score = run
        .score
        .map(|s| view! { <span>{format!(" {}", run_score_text(tr, s))}</span> });
    let in_progress = (!done)
        .then(|| view! { <span class="arena-run-badge">{tr.t("arena.inProgress")()}</span> });
    // 地下竞技场重抽进行中：追加醒目徽章（复用 arena-run-badge 底样式）
    let redrafting = run.redrafting.unwrap_or(false).then(|| {
        let text = t_or(tr, "arena.redrafting", "Redrafting".to_owned());
        view! { <span class="arena-run-badge redraft">{text}</span> }
    });
    view! {
        <div class="arena-run-head">
            <div class="arena-run-time">{fmt_time(lang, run.start_ts)}</div>
            <div class="arena-run-hero" data-tip=hero_tip title=hero_title>
                {hero_tile(run.hero_card_id.as_deref())}
                <span class="arena-run-hero-name">{hero}</span>
            </div>
            <div class="arena-run-record">
                <span class=pill_class>{record_text(tr, run.wins, run.losses)}</span>
                {score}
            </div>
            {in_progress}
            {redrafting}
        </div>
    }
}

/// 进行中轮次的模式下拉：改值走 `set-arena-mode`；「轮次已不存在」回滚并提示，「值没变」保留用户选择（R-21）。
fn mode_select(env: Env, run: &ArenaRunVM) -> impl IntoView {
    let tr = env.tr;
    let run_id = run.id.clone();
    let previous = mode_value(run.mode);
    let focus_key = format!("arena:mode:{}", run.id);
    let tip = tr.t("arena.mode.choose")();
    let (title, aria) = (tip.clone(), tip.clone());
    let options = mode_options(tr, run.mode)
        .into_iter()
        .map(|o| {
            view! {
                <option value=o.value selected=o.selected disabled=o.disabled>
                    {o.label}
                </option>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    let on_change = move |ev: web_sys::Event| {
        let select = event_target::<web_sys::HtmlSelectElement>(&ev);
        let chosen = select.value();
        if chosen != "normal" && chosen != "underground" {
            return;
        }
        select.set_disabled(true);
        let payload = ArenaModeArgs {
            payload: ArenaModePayload {
                run_id: run_id.clone(),
                mode: chosen,
            },
        };
        spawn_local(async move {
            let res: Result<String, _> = bridge::cmd("set_arena_mode", &payload).await;
            match res.as_deref() {
                Ok("notfound") => {
                    select.set_value(previous);
                    // IR-E-14：此前静默回退，用户不知道为什么
                    toast(ToastKind::Err, tr.t("arena.mode.notFound")());
                }
                Ok("ok") => schedule_refetch(env.ctx),
                Ok(_) => {}
                Err(_) => {
                    select.set_value(previous);
                    toast(ToastKind::Err, tr.t("arena.mode.saveFailed")());
                }
            }
            select.set_disabled(false);
        });
    };
    view! {
        <select
            class="arena-mode-select"
            data-focus-key=focus_key
            data-tip=tip
            title=title
            aria-label=aria
            on:change=on_change
        >
            {options}
        </select>
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ArenaModePayload {
    run_id: String,
    mode: String,
}

#[derive(Debug, Serialize)]
struct ArenaModeArgs {
    payload: ArenaModePayload,
}

/// 进行中轮次：已选张数 + 模式下拉 + 法力曲线（IR2-G-24：已选只写张数，不复述下拉里的统计口径）。
fn draft_meta(env: Env, run: &ArenaRunVM) -> impl IntoView {
    let tr = env.tr;
    let n = display_count(run).to_string();
    let picked = tr.fmt("arena.picked", &[("n", n.as_str())]);
    view! {
        <div class="arena-draft-meta">
            <div class="arena-picked">{picked}</div>
            <label class="arena-mode-wrap">
                <span class="arena-mode-label">{tr.t("arena.mode.label")()}</span>
                {mode_select(env, run)}
            </label>
            {curve_chart(tr.t("arena.curveTitle")(), run.curve.as_deref().unwrap_or_default(), "arena-curve")}
        </div>
    }
}

/// 深链到设置行的 note 动作（「去设置」，IR2-E-39）。
fn go_settings_action(env: Env, row: &'static str) -> Option<NoteAction> {
    let ctx = env.ctx;
    Some((
        env.tr.t("act.goSettings")(),
        Box::new(move || go_settings(ctx, row)) as Box<dyn Fn()>,
    ))
}

/// 「重试」动作：强制重拉轮次。
fn retry_action(env: Env) -> Option<NoteAction> {
    Some((
        env.tr.t("act.retry")(),
        Box::new(move || spawn_local(refetch())) as Box<dyn Fn()>,
    ))
}

/// 「拉取中」超时后补的「重试」（IR2-E-39 r8）：先清起点再强制重拉——回包重画时从头计时，
/// 不会刚点完又挂着「重试」（TS `stalledRetry`）。
fn stalled_retry_action(env: Env, run_id: &str) -> Option<NoteAction> {
    let run_id = run_id.to_owned();
    Some((
        env.tr.t("act.retry")(),
        Box::new(move || {
            REF_RETRY.with_borrow_mut(|c| c.clear(&run_id));
            spawn_local(refetch());
        }) as Box<dyn Fn()>,
    ))
}

/// 渲染参考榜时调（TS 在 `arenaRefEmptyReason` 里调 `arenaRefLoadingStalled`）：返回本轮是否该露出超时
/// 「重试」；还没到点时挂一个到点重画的定时器。只动底账与定时器，不写信号。
fn ref_stalled(st: ArenaStore, frame: &ArenaFrame, run: &ArenaRunVM) -> bool {
    let loading = ref_loading(frame, run);
    let now = if loading { js_sys::Date::now() } else { 0.0 };
    match REF_RETRY.with_borrow_mut(|c| ref_retry_step(c, loading, &run.id, now)) {
        Some(RefStall::Stalled) => true,
        Some(RefStall::Wait(left)) => {
            arm_ref_stall_timer(st, left);
            false
        }
        None => false,
    }
}

/// 到点重画的定时器（同时只挂一个）：到点重算超时集，变了才翻 `ref_tick` 让轮次列表重画；
/// 还有没到点的轮次就接着定下一个。
fn arm_ref_stall_timer(st: ArenaStore, wait_ms: f64) {
    if REF_STALL_TIMER.with_borrow(Option::is_some) {
        return;
    }
    let handle = crate::timers::timeout(
        move || {
            REF_STALL_TIMER.with_borrow_mut(|t| *t = None);
            let (changed, next) = REF_RETRY.with_borrow_mut(|c| c.tick(js_sys::Date::now()));
            if let Some(next) = next {
                arm_ref_stall_timer(st, next);
            }
            if changed {
                st.ref_tick.update(|n| *n = n.wrapping_add(1));
            }
        },
        Duration::from_millis(wait_ms.ceil().max(1.0) as u64),
    );
    match handle {
        Ok(handle) => REF_STALL_TIMER.with_borrow_mut(|t| *t = Some(handle)),
        Err(err) => leptos::logging::warn!("[hm-ui] 参考榜超时计时失败：{err:?}"),
    }
}

/// 三选一评分面板（直播三选一优先于轮次快照，同 `arenaPickScore.arenaOfferPreferLive`）。
fn offer_panel(env: Env, frame: &ArenaFrame, run: &ArenaRunVM) -> impl IntoView {
    let tr = env.tr;
    let offer = frame.offer.as_ref().or(run.offer.as_ref());
    let context = offer_context_label(tr, offer).map(|label| {
        view! { <span title=offer.map(|o| offer_context_tip(tr, o)).unwrap_or_default()>{chip(label, "sample")}</span> }
    });
    let body = match offer.filter(|o| !o.cards.is_empty()) {
        None => match offer_empty(frame) {
            OfferEmpty::NeedMemory => {
                let name = tr.t("settings.memoryReader")();
                note(
                    NoteTone::Info,
                    tr.fmt("arena.offerNeedMemory", &[("name", name.as_str())]),
                    go_settings_action(env, "set-memory-reader"),
                )
                .into_any()
            }
            OfferEmpty::NeedCloud => note(
                NoteTone::Info,
                tr.t("arena.offerNeedCloud")(),
                go_settings_action(env, "set-cloud-stats"),
            )
            .into_any(),
            OfferEmpty::Waiting => {
                note(NoteTone::Unknown, tr.t("arena.offerWaiting")(), None).into_any()
            }
        },
        Some(o) => {
            let rows = o
                .cards
                .iter()
                .map(|p| two_line_row_view(offer_row(tr, p)))
                .collect_view();
            let need_cloud = (!o.cards.iter().any(|c| c.wr.is_some())
                && !frame.cloud_stats_enabled)
                .then(|| {
                    note(
                        NoteTone::Info,
                        tr.t("arena.offerNeedCloud")(),
                        go_settings_action(env, "set-cloud-stats"),
                    )
                });
            view! {
                <div class="deck-list arena-picks arena-offer-list">{rows}</div>
                {need_cloud}
            }
            .into_any()
        }
    };
    view! {
        <div class="arena-offer">
            <div class="arena-offer-title">{tr.t("arena.offerTitle")()} {context}</div>
            {body}
        </div>
    }
}

/// 地下竞技场重抽参考（WP-4D，F1-06 b）：宿主按云端分从低到高排好，本页照序列出。
fn redraft_panel(env: Env, redraft: &ArenaRedraftVM) -> impl IntoView {
    let tr = env.tr;
    let context = stats_class_label(tr, redraft.stats_context.as_ref())
        .unwrap_or_else(|| tr.t("arena.statsGlobal")());
    let n = redraft.replace_n.to_string();
    let rows = redraft
        .cards
        .iter()
        .map(|c| two_line_row_view(redraft_row(tr, c)))
        .collect_view();
    view! {
        <div class="arena-offer arena-redraft">
            <div class="arena-offer-title">{tr.t("arena.redraftTitle")()} {chip(context, "sample")}</div>
            {note(NoteTone::Info, tr.fmt("arena.redraftSub", &[("n", n.as_str())]), None)}
            <div class="deck-list arena-picks arena-redraft-list">{rows}</div>
        </div>
    }
}

/// 可折叠的高胜率选牌参考。
fn ref_panel(env: Env, frame: &ArenaFrame, run: &ArenaRunVM, collapsed: bool) -> impl IntoView {
    let tr = env.tr;
    let st = env.st;
    let chevron = if collapsed {
        "i-chevron-right"
    } else {
        "i-chevron-down"
    };
    let sub = ref_sub(tr, frame, run);
    let aria_expanded = if collapsed { "false" } else { "true" };
    // 「拉取中」持续 20 s 仍没表才补「重试」（IR2-E-39 r8）；拿到表 / 换成别的原因时这一步清掉起点
    let stalled_retry = if ref_stalled(st, frame, run) {
        stalled_retry_action(env, &run.id)
    } else {
        None
    };
    let body = match run.ref_cards.as_deref().filter(|c| !c.is_empty()) {
        None => match ref_empty(frame, run) {
            RefEmpty::CloudOff => note(
                NoteTone::Info,
                tr.t("arena.refEmpty.cloudOff")(),
                go_settings_action(env, "set-cloud-stats"),
            )
            .into_any(),
            RefEmpty::FetchFailed => note(
                NoteTone::Err,
                tr.t("arena.refEmpty.fetchFailed")(),
                retry_action(env),
            )
            .into_any(),
            RefEmpty::NoClassData => note(
                NoteTone::Unknown,
                tr.t("arena.refEmpty.noClassData")(),
                None,
            )
            .into_any(),
            RefEmpty::AutoMode => note(
                NoteTone::Info,
                tr.t("arena.refEmpty.autoMode")(),
                stalled_retry,
            )
            .into_any(),
            RefEmpty::Loading => note(
                NoteTone::Info,
                tr.t("arena.refEmpty.loading")(),
                stalled_retry,
            )
            .into_any(),
        },
        Some(cards) => {
            // IR2-G-24：模式未定时宿主按普通竞技场统计回落——注明口径与「首局后自动校正」
            let auto_note = run
                .mode
                .is_none()
                .then(|| note(NoteTone::Info, tr.t("arena.ref.autoModeNote")(), None));
            let rows = cards
                .iter()
                .take(REF_LIST_LIMIT)
                .map(|p| two_line_row_view(ref_row(tr, p)))
                .collect_view();
            view! {
                {auto_note}
                <div class="deck-list arena-picks arena-ref-list">{rows}</div>
            }
            .into_any()
        }
    };
    view! {
        <div class="arena-ref" class:collapsed=collapsed>
            <button
                type="button"
                class="arena-ref-head"
                data-focus-key="arena:ref"
                aria-expanded=aria_expanded
                on:click=move |_| st.ref_collapsed.update(|c| *c = !*c)
            >
                <span class="arena-ref-title">
                    {icon(chevron, "ic sm")}
                    <span>{tr.t("arena.refTitle")()}</span>
                </span>
                <span class="arena-ref-sub">{sub}</span>
            </button>
            <div class="arena-ref-body">{body}</div>
        </div>
    }
}

/// 「选牌 N 张」：进行中是普通小标题；已结束是展开 / 收起开关（IR2-E-40，带 `data-focus-key`）。
fn picks_title(env: Env, run: &ArenaRunVM, collapsible: bool, expanded: bool) -> AnyView {
    let tr = env.tr;
    let n = display_count(run).to_string();
    let text = tr.fmt("arena.picks", &[("n", n.as_str())]);
    if !collapsible {
        return view! { <div class="arena-picks-title">{text}</div> }.into_any();
    }
    let st = env.st;
    let id = run.id.clone();
    let focus_key = format!("arena:picks:{}", run.id);
    let chevron = if expanded {
        "i-chevron-down"
    } else {
        "i-chevron-right"
    };
    let aria_expanded = if expanded { "true" } else { "false" };
    let toggle = move |_| {
        st.expanded.update(|set| {
            if !set.remove(&id) {
                set.insert(id.clone());
            }
        });
    };
    view! {
        <button
            type="button"
            class="arena-picks-title arena-picks-toggle"
            data-focus-key=focus_key
            aria-expanded=aria_expanded
            on:click=toggle
        >
            {icon(chevron, "ic sm")}
            <span>{text}</span>
        </button>
    }
    .into_any()
}

/// 展开后的牌表 + 备牌区。
fn picks_body(env: Env, run: &ArenaRunVM) -> AnyView {
    let tr = env.tr;
    if run.picks.is_empty() {
        return note(NoteTone::Unknown, tr.t("arena.noPicks")(), None).into_any();
    }
    let rows = run
        .picks
        .iter()
        .map(|p| {
            let data = pick_row(tr, p);
            view! { <CardRow data=data /> }
        })
        .map(IntoAny::into_any)
        .collect_view();
    let (groups, notes) = sideboard_sections(tr, run.sideboards.as_deref().unwrap_or_default());
    let groups = groups
        .into_iter()
        .map(|(title, rows)| {
            let rows = rows
                .into_iter()
                .map(|data| view! { <CardRow data=data /> })
                .map(IntoAny::into_any)
                .collect_view();
            view! {
                <div class="arena-picks-title arena-sideboard-title">{title}</div>
                <div class="deck-list arena-picks arena-sideboard">{rows}</div>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    let notes = notes
        .into_iter()
        .map(|text| note_classed(NoteTone::Info, text, None, "arena-sideboard-merge"))
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <div class="deck-list arena-picks">{rows}</div>
        {groups}
        {notes}
    }
    .into_any()
}

fn run_card(
    env: Env,
    lang: &str,
    run: &ArenaRunVM,
    expanded: bool,
    live_frame: Option<&ArenaFrame>,
    ref_collapsed: bool,
) -> AnyView {
    let done = run.done.unwrap_or(false);
    let live = live_frame.map(|frame| {
        // 地下竞技场重抽中：整副排序 + 「可考虑替换」，挂在所属轮次上
        let redraft = frame
            .redraft
            .as_ref()
            .filter(|r| r.run_id == run.id && !r.cards.is_empty())
            .map(|r| redraft_panel(env, r));
        view! {
            {draft_meta(env, run)}
            {offer_panel(env, frame, run)}
            {redraft}
            {ref_panel(env, frame, run, ref_collapsed)}
        }
    });
    let is_expanded = !done || expanded;
    let title = picks_title(env, run, done, is_expanded);
    let body = is_expanded.then(|| picks_body(env, run));
    let in_progress = !done;
    let run_id = run.id.clone();
    view! {
        <div class="card arena-run" class:in-progress=in_progress data-run-id=run_id>
            {run_head(env, lang, run, done)}
            {live}
            {title}
            {body}
        </div>
    }
    .into_any()
}

/// 只恢复本行里被更新的控件；其它轮次更新时不重新聚焦当前控件。
fn run_focus_key(id: &str) -> Option<String> {
    let focused = web_sys::window()?.document()?.active_element()?;
    let card = focused.closest(".arena-run").ok()??;
    if card.get_attribute("data-run-id").as_deref() == Some(id) {
        active_focus_key()
    } else {
        None
    }
}

/// 轮次按 id 常驻。回包只替换真正变化的行；历史轮次不订阅当前三选一、重抽与参考榜计时。
#[component]
fn RunCard(env: Env, frame: Memo<ArenaFrame>, lang: Memo<String>, id: String) -> AnyView {
    let row_id = id.clone();
    let row = Memo::new_owning(move |previous: Option<Option<Arc<ArenaRunVM>>>| {
        let previous = previous.flatten();
        env.st.runs.with(|runs| {
            let current = runs.iter().find(|run| run.id == row_id);
            if previous.as_deref() == current {
                (previous, false)
            } else {
                (current.cloned().map(Arc::new), true)
            }
        })
    });
    let expanded_id = id.clone();
    let expanded = Memo::new(move |_| env.st.expanded.with(|ids| ids.contains(&expanded_id)));
    (move || {
        let row = row.get()?;
        let focus = run_focus_key(&id);
        let lang = lang.get();
        let expanded = expanded.get();
        let view = if row.done == Some(true) {
            REF_RETRY.with_borrow_mut(|clock| clock.clear(&id));
            run_card(env, &lang, &row, expanded, None, false)
        } else {
            env.st.ref_tick.track();
            let collapsed = env.st.ref_collapsed.get();
            frame.with(|frame| run_card(env, &lang, &row, expanded, Some(frame), collapsed))
        };
        if let Some(key) = focus {
            refocus_later(key);
        }
        Some(view)
    })
    .into_any()
}

/* ───────────────────────── 视图：右栏 ───────────────────────── */

fn season_view(tr: Tr, season: &ArenaSeasonVM) -> AnyView {
    let row = |metrics: Vec<MetricModel>| {
        let metrics = metrics
            .into_iter()
            .map(metric)
            .map(IntoAny::into_any)
            .collect_view();
        view! { <div class="arena-season metric-row">{metrics}</div> }
    };
    match season_blocks(tr, season) {
        SeasonBlocks::Single(metrics) => row(metrics).into_any(),
        SeasonBlocks::Modes(parts) => {
            let parts = parts
                .into_iter()
                .map(|(head, metrics)| {
                    view! {
                        <div class="arena-season-mode t-3">{head}</div>
                        {row(metrics)}
                    }
                })
                .map(IntoAny::into_any)
                .collect_view();
            view! { <div class="arena-season-modes">{parts}</div> }.into_any()
        }
    }
}

fn ladder_row_view(row: LadderRow) -> impl IntoView {
    let (kv_json, kv_title) = tip_kv_attrs(&row.kv).unzip();
    let tip_title = row.name.clone();
    let wr_class = format!(
        "shape {} {} arena-ladder-wr",
        tone_shape(&row.tone),
        row.tone
    );
    let fill_class = format!("bar-fill {} arena-ladder-fill", row.tone);
    let width = format!("{}%", js_num(row.wr.clamp(0.0, 100.0)));
    view! {
        <div class="row arena-ladder-row" data-tip-kv=kv_json data-tip-title=tip_title title=kv_title>
            <span class="t-3 arena-ladder-rank">{row.rank}</span>
            {klass_tile(Some(row.klass.as_str()), "md")}
            <span class="arena-ladder-name">{row.name}</span>
            <span class=wr_class>{row.wr_text}</span>
            <span class="bar-track arena-ladder-track">
                <span class=fill_class style:width=width></span>
            </span>
        </div>
    }
}

fn ladder_view(tr: Tr, ladders: &CloudArenaClassesVM) -> Option<AnyView> {
    let blocks = [
        (
            tr.t("arena.classLadderUg")(),
            ladders.underground.as_deref(),
        ),
        (tr.t("arena.classLadderNormal")(), ladders.normal.as_deref()),
    ];
    if blocks
        .iter()
        .all(|(_, rows)| rows.is_none_or(<[CloudArenaClassRow]>::is_empty))
    {
        return None;
    }
    let title = tr.t("arena.classLadder")();
    let boxes = blocks
        .into_iter()
        .filter_map(|(label, rows)| {
            let rows = rows.filter(|r| !r.is_empty())?;
            let lines = ladder_rows(tr, rows)
                .into_iter()
                .map(ladder_row_view)
                .map(IntoAny::into_any)
                .collect_view();
            Some(view! {
                <div class="arena-class-ladder">
                    <h3>{format!("{title} · {label}")}</h3>
                    {lines}
                </div>
            })
        })
        .map(IntoAny::into_any)
        .collect_view();
    Some(boxes.into_any())
}

fn high_wins_view(env: Env, lang: &str, runs: &[ArenaRunVM]) -> Option<AnyView> {
    let tr = env.tr;
    let st = env.st;
    let rows = high_win_rows(tr, runs, &|ts| fmt_time(lang, ts));
    if rows.is_empty() {
        return None;
    }
    let head = tr.fmt_plural("arena.highWinList", rows.len() as i64, &[]);
    let buttons = rows
        .into_iter()
        .map(|(id, text)| {
            let on_click = move |_| {
                // 历史轮次默认折叠（IR2-E-40）：点高胜条目顺带把那一轮的选牌展开
                let selector = attr_selector("data-run-id", &id);
                let rendered = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| {
                        d.query_selector(&format!("#arena-list {selector}"))
                            .ok()
                            .flatten()
                    })
                    .is_some();
                if !st.expanded.with_untracked(|s| s.contains(&id)) {
                    st.expanded.update(|s| {
                        s.insert(id.clone());
                    });
                }
                // 不在列表里（被 50 条上限折掉）才放开上限
                if !rendered {
                    st.show_all.set(true);
                }
                scroll_to_later(selector, "nearest");
            };
            view! {
                <button type="button" class="arena-high-win-row" on:click=on_click>
                    {text}
                </button>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    Some(
        view! {
            <div class="arena-high-wins">
                <div class="arena-season">{head}</div>
                {buttons}
            </div>
        }
        .into_any(),
    )
}

/* ───────────────────────── 页面 ───────────────────────── */

/// 图例一枚（`.chip > .shape.pre.<tone> + 文案`）。
fn legend_chip(
    tone: &'static str,
    key_text: impl Fn() -> String + Send + 'static,
) -> impl IntoView {
    view! {
        <span class="chip">
            <span class=format!("shape pre {tone}")></span>
            <span>{key_text}</span>
        </span>
    }
}

/// M-07 竞技场页（`#tab-arena`）。
#[component]
pub fn ArenaPage() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let st = ArenaStore::restore();
    mount(st);
    let env = Env { ctx, tr, st };
    let frame = Memo::new(move |_| ctx.state.with(|s| ArenaFrame::of(s.as_deref())));
    let lang = Memo::new(move |_| frame.with(|frame| frame.lang.clone()));
    let season_data = Memo::new(move |_| frame.with(|frame| frame.season.clone()));
    let ladder_data = Memo::new(move |_| frame.with(|frame| frame.ladders.clone()));
    // 「拉取中」到点定时器捕获的是上次进页的信号：重进本页先撤掉，由首次渲染按本次的信号重定（IR2-E-39 r8）
    REF_STALL_TIMER.with_borrow_mut(|t| {
        if let Some(handle) = t.take() {
            handle.clear();
        }
    });

    // 切到本页：强制重拉（TS app.ts `if (tab === 'arena') void maybeRefetchArena(true)`）
    Effect::new(move |prev: Option<bool>| {
        let active = ctx.tab.with(|t| matches!(t, Tab::Arena));
        if active && prev != Some(true) {
            spawn_local(refetch());
        }
        active
    });
    // arenaRevision 变了：150 ms 去抖后重拉（TS app.ts `if (arenaChanged) scheduleArenaRefetch()`；首帧不算变化）
    Effect::new(move |prev: Option<Option<i64>>| {
        let rev = frame.with(|f| f.ready.then_some(f.arena_revision));
        if let (Some(Some(before)), Some(now)) = (prev, rev) {
            if before != now {
                schedule_refetch(ctx);
            }
        }
        rev
    });
    // 折叠 / 展开 / 显示全部写回底账（切走再切回照旧）
    Effect::new(move |_| {
        let show_all = st.show_all.get();
        let collapsed = st.ref_collapsed.get();
        let expanded = st.expanded.get();
        MEMORY.with_borrow_mut(|m| {
            m.show_all = show_all;
            m.ref_collapsed = collapsed;
            m.expanded = expanded;
        });
    });

    let has = move || st.runs.with(|r| !r.is_empty());

    // 列表只响应可见轮次 id 的增删 / 换序；各行自己订阅数据，实时评分不再重建历史轮次。
    let run_ids = Memo::new(move |_| {
        let show_all = st.show_all.get();
        st.runs.with(|runs| {
            let limit = if show_all {
                runs.len()
            } else {
                ARENA_LIST_LIMIT
            };
            runs.iter()
                .take(limit)
                .map(|run| run.id.clone())
                .collect::<Vec<_>>()
        })
    });
    // 有缓存时失败只在列表顶上挂一行错误，不吞列表。
    let error_note = move || {
        (st.load_error.get() && st.runs.with(|runs| !runs.is_empty()))
            .then(|| note(NoteTone::Err, tr.t("arena.loadFailed")(), retry_action(env)))
    };
    let list = view! {
        {error_note}
        <For
            each=move || run_ids.get()
            key=|id: &String| id.clone()
            children=move |id| view! { <RunCard env=env frame=frame lang=lang id=id/> }.into_any()
        />
    };

    // 右栏三块只在拉取过之后出场（TS renderArena 由 isArenaLoaded 门控）
    let season = move || {
        if !st.loaded.get() {
            return None;
        }
        season_data
            .get()
            .filter(|s| s.games > 0)
            .map(|s| season_view(tr, &s))
    };
    let ladder = move || {
        if !st.loaded.get() {
            return None;
        }
        ladder_data.with(|data| data.as_ref().and_then(|l| ladder_view(tr, l)))
    };
    let high = move || {
        if !st.loaded.get() {
            return None;
        }
        let runs = st.runs.get();
        high_wins_view(env, &lang.get(), &runs)
    };

    let retry_busy = RwSignal::new(false);
    let on_retry = move |_| {
        if retry_busy.get_untracked() {
            return;
        }
        retry_busy.set(true);
        spawn_local(async move {
            refetch().await;
            if MEMORY.with_borrow(|m| m.load_error) {
                toast(ToastKind::Err, tr.t("arena.loadFailed")());
            }
            retry_busy.set(false);
        });
    };

    view! {
        <section
            id="tab-arena"
            class="tab"
            class:active=move || ctx.tab.with(|t| matches!(t, Tab::Arena))
        >
            <div class="page-head">
                <h1 data-i18n="arena.title">{tr.t("arena.title")}</h1>
                <div class="page-tools"></div>
            </div>
            <div id="arena-legend" class="arena-legend col-12" class:hidden=move || !has()>
                <span class="arena-legend-label" data-i18n="arena.wrLegend">
                    {tr.t("arena.wrLegend")}
                </span>
                {legend_chip("good", tr.t("arena.legend.high"))}
                {legend_chip("neutral", tr.t("arena.legend.mid"))}
                {legend_chip("bad", tr.t("arena.legend.low"))}
                {legend_chip("sample", tr.t("arena.legend.lowSample"))}
            </div>
            <div class="card-grid col-8" id="arena-main">
                <div id="arena-list">{list}</div>
                <button
                    type="button"
                    id="btn-arena-more"
                    class="btn ghost"
                    class:hidden=move || {
                        st.show_all.get() || st.runs.with(|r| r.len() <= ARENA_LIST_LIMIT)
                    }
                    on:click=move |_| st.show_all.set(true)
                >
                    {icon("i-chevron-down", "ic")}
                    <span data-i18n="arena.loadMoreRuns">{tr.t("arena.loadMoreRuns")}</span>
                </button>
                <div
                    id="arena-empty"
                    class="empty-state"
                    class:hidden=move || has() || st.load_error.get()
                >
                    {icon("i-arena", "ic")}
                    <div class="title" data-i18n="arena.empty">{tr.t("arena.empty")}</div>
                    <div class="desc" data-i18n="arena.emptyDesc">{tr.t("arena.emptyDesc")}</div>
                </div>
                <div
                    id="arena-empty-err"
                    class="empty-state err"
                    class:hidden=move || !st.load_error.get() || has()
                >
                    {icon("i-err-f", "ic")}
                    <div class="title" data-i18n="arena.loadFailed">{tr.t("arena.loadFailed")}</div>
                    <div class="btn-row">
                        <button
                            type="button"
                            id="btn-arena-retry"
                            class="btn secondary"
                            class:is-loading=move || retry_busy.get()
                            disabled=move || retry_busy.get()
                            on:click=on_retry
                        >
                            {icon("i-refresh", "ic")}
                            <span data-i18n="arena.retry">{tr.t("arena.retry")}</span>
                        </button>
                    </div>
                </div>
            </div>
            <aside class="card-grid is-sticky col-4" id="arena-side">
                <div id="arena-season-host">{season}</div>
                <div id="arena-class-ladder-host">{ladder}</div>
                <div id="arena-high-wins-host">{high}</div>
            </aside>
        </section>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{ArenaSeasonModeVM, ArenaStatContext};
    use serde_json::json;

    use super::*;
    use crate::i18n::I18n;

    /// NEW-hmui-b1-12：旧页卸载（晚于新页挂载）不撤新页的登记——拉取回包与去抖定时器写的是此刻挂着的那一页。
    #[test]
    fn stale_page_cleanup_keeps_the_newly_mounted_store() {
        let old = ArenaStore::restore();
        let new = ArenaStore::restore();
        assert!(!same_page(&old, &new) && same_page(&old, &old));
        MOUNTED.set(Some(old));
        MOUNTED.set(Some(new));
        release_mount(old);
        assert!(
            MOUNTED.get().is_some_and(|m| same_page(&m, &new)),
            "旧页卸载不撤新页"
        );
        release_mount(new);
        assert!(MOUNTED.get().is_none());
    }

    /// 取词句柄：只给出用例要看值的键，其余回显键名（同 TS 用例的 I18N / KEYS 代理）。
    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let mut dict: HashMap<String, String> = HashMap::new();
        dict.insert("cloud.wr".to_owned(), "{n}%".to_owned());
        dict.insert("meta.sampleN".to_owned(), "样本 {n}".to_owned());
        for (k, v) in pairs {
            dict.insert((*k).to_owned(), (*v).to_owned());
        }
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    /// 轮次行样例（按线上 JSON 读回，宿主新字段一并给出）。
    fn run(patch: serde_json::Value) -> ArenaRunVM {
        let mut v = json!({
            "id": "r1", "startTs": 0, "picks": [], "wins": 3, "losses": 1, "format": "normal",
            "curve": [0, 0, 0, 0, 0, 0, 0, 0], "displayCount": 0
        });
        if let (Some(base), Some(extra)) = (v.as_object_mut(), patch.as_object()) {
            for (k, val) in extra {
                base.insert(k.clone(), val.clone());
            }
        }
        serde_json::from_value(v).expect("轮次行样例")
    }

    /// 契约行按线上 JSON 读回（宿主新字段如 `wrTone` 一并给出，不在用例里点名宿主的枚举类型）。
    fn from_wire<T: serde::de::DeserializeOwned>(v: serde_json::Value) -> T {
        serde_json::from_value(v).expect("契约样例")
    }

    /// 同 TS 用例的 OFFER_CARD（宿主色阶 56.4 → `wr-high`）。
    fn offer_card() -> ArenaOfferCard {
        from_wire(json!({
            "cardId": "EX1_001", "name": "寒冰箭", "cost": 2, "wr": 56.4, "wrKind": "deck",
            "wrTone": "wr-high", "n": 12345, "pickRate": 62.0, "pickRateHighWins": 71.0,
            "deckImpact": 1.25, "synergies": ["beast", "spell"]
        }))
    }

    /// 同 TS 用例的 REF_CARD（宿主色阶 54 → `wr-mid`）。
    fn ref_card() -> ArenaRefCard {
        from_wire(json!({
            "cardId": "EX1_002", "name": "火球术", "cost": 4.0, "klass": "MAGE", "wr": 54.0,
            "wrTone": "wr-mid", "pickRate": 48.0, "wrKind": "deck", "n": 2400.0,
            "offeredN": 9800.0, "wrLowerBound": 52.0
        }))
    }

    fn frame(cloud: bool, degraded: bool) -> ArenaFrame {
        ArenaFrame {
            ready: true,
            lang: "zh-CN".to_owned(),
            memory_reader_enabled: true,
            cloud_stats_enabled: cloud,
            cloud_degraded: degraded,
            ..ArenaFrame::default()
        }
    }

    fn texts(stats: &[OfferStat]) -> Vec<String> {
        stats.iter().map(OfferStat::text).collect()
    }

    #[test]
    fn compact_count_matches_ts() {
        assert_eq!(compact_count(12345.0), "12.3k");
        assert_eq!(compact_count(2400.0), "2.4k");
        assert_eq!(compact_count(1000.0), "1k");
        assert_eq!(compact_count(999.0), "999");
        assert_eq!(compact_count(999.6), "1000", "不足千位时按 Math.round");
        assert_eq!(compact_count(1_500_000.0), "1.5M");
        assert_eq!(compact_count(2_000_000.0), "2M");
        assert_eq!(compact_count(f64::NAN), "");
    }

    /// rendererArena「候选行：样本量作为胜率的尾注上行内，协同以 chip 跟在卡名后（U9）」。
    #[test]
    fn offer_row_puts_sample_tail_and_synergy_chip_inline() {
        let tr = tr_with(&[]);
        let row = offer_row(tr, &offer_card());
        let stats = texts(&row.stats);
        assert_eq!(stats[0], "arena.refDeckWr 56.4%");
        assert_eq!(
            row.stats[0].sample,
            Some(("12.3k".to_owned(), "样本 12345".to_owned())),
            "样本量跟着胜率上行内"
        );
        assert_eq!(row.stats[0].class(), "arena-offer-stat shape good");
        assert!(stats.contains(&"arena.offerPickRateLabel 62%".to_owned()));
        assert!(stats.contains(&"arena.offerPickRateHighLabel 71%".to_owned()));
        let impact = row
            .stats
            .iter()
            .find(|s| s.label == "arena.offerDeckImpactLabel")
            .expect("对套牌影响");
        assert_eq!(impact.value, "+1.25");
        assert_eq!(impact.class(), "arena-offer-stat pos shape good");
        assert!(row.line1.contains(&Line1::Chip {
            text: "beast +1".to_owned(),
            class: "chip arena-offer-synergy",
            tip: Some("arena.synergyLabel: beast, spell".to_owned()),
        }));
        assert!(!row.kv.is_empty(), "tooltip 键值表不该被删掉");
        assert_eq!(row.right, "", "无评分时右侧留空");
    }

    #[test]
    fn offer_row_without_sample_or_synergy_draws_neither() {
        let tr = tr_with(&[]);
        let card = ArenaOfferCard {
            n: None,
            synergies: Some(Vec::new()),
            rank_score: Some(55.25),
            ..offer_card()
        };
        let row = offer_row(tr, &card);
        assert_eq!(row.stats[0].sample, None);
        assert!(!row.line1.iter().any(|l| matches!(
            l,
            Line1::Chip {
                class: "chip arena-offer-synergy",
                ..
            }
        )));
        assert_eq!(row.right, "arena.offerScore");
        assert!(row
            .kv
            .contains(&("arena.scoreLabel".to_owned(), "55.3".to_owned())));
    }

    /// rendererArena「传说组父卡：整组分以 chip 跟在卡名后……（F1-06 a）」。
    #[test]
    fn package_parent_gets_group_chip_and_kv() {
        let tr = tr_with(&[]);
        let parent = ArenaOfferCard {
            card_id: "LEG_B".to_owned(),
            synergies: None,
            package_avg: Some(57.0),
            package_min: Some(56.0),
            package_size: Some(3),
            package_scored: Some(2),
            ..offer_card()
        };
        let row = offer_row(tr, &parent);
        assert!(row.line1.contains(&Line1::Chip {
            text: "arena.packageScore · 2/3".to_owned(),
            class: "chip arena-offer-group",
            tip: Some("arena.packageTip".to_owned()),
        }));
        assert!(row
            .kv
            .contains(&("arena.packageAvgLabel".to_owned(), "57.0".to_owned())));
        assert!(row
            .kv
            .contains(&("arena.packageMinLabel".to_owned(), "56.0".to_owned())));
        let child = ArenaOfferCard {
            is_package_card: Some(true),
            synergies: None,
            ..offer_card()
        };
        let row = offer_row(tr, &child);
        assert!(row.classes.contains(&"arena-offer-package"));
        assert!(row
            .line1
            .contains(&Line1::PackageMark("arena.offerPackage".to_owned())));
        assert!(
            !row.line1.iter().any(|l| matches!(
                l,
                Line1::Chip {
                    class: "chip arena-offer-group",
                    ..
                }
            )),
            "子卡不挂整组分"
        );
    }

    #[test]
    fn recommended_offer_is_focus_row_with_ok_badge() {
        let tr = tr_with(&[]);
        let card = ArenaOfferCard {
            recommended: Some(true),
            low_data: Some(true),
            ..offer_card()
        };
        let row = offer_row(tr, &card);
        assert_eq!(
            row.classes,
            vec!["arena-offer-best", "arena-offer-low-data"]
        );
        assert_eq!(
            row.line1[0],
            Line1::Badge {
                text: "arena.offerRecommended".to_owned(),
                tone: "ok"
            }
        );
        assert_eq!(
            row.line1[1],
            Line1::Badge {
                text: "state.lowSample".to_owned(),
                tone: "sample"
            }
        );
    }

    /// rendererArena「参考榜：样本 / 选取率 / 提供样本改为带标签的行内 mini stat（U9）」。
    #[test]
    fn ref_row_uses_two_line_form_with_labeled_stats() {
        let tr = tr_with(&[]);
        let row = ref_row(tr, &ref_card());
        assert_eq!(
            texts(&row.stats),
            vec![
                "arena.sampleLabel 2.4k",
                "arena.refPickRate 48%",
                "arena.offeredLabel 9.8k"
            ]
        );
        assert_eq!(
            row.pct,
            Some(("54%".to_owned(), "wr-mid shape neutral".to_owned())),
            "胜率仍在第一行的 .pct 槽"
        );
        assert_eq!(row.cost, "4");
        assert_eq!(row.kv[0], ("arena.refDeckWr".to_owned(), "54%".to_owned()));
        assert!(row
            .kv
            .contains(&("arena.sampleLabel".to_owned(), "2400".to_owned())));
    }

    /// rendererArena「历史轮次每一抓：tooltip 的样本行读宿主产出的 n（C2-07）」+ IR2-E-32（只写评分数字）。
    #[test]
    fn pick_row_writes_score_number_and_sample_kv() {
        let tr = tr_with(&[]);
        let pick: ArenaOfferCard = from_wire(json!({
            "cardId": "CS2_029", "name": "火球术", "cost": 4, "wr": 55.2, "wrKind": "deck",
            "wrTone": "wr-mid", "n": 1234, "rankScore": 48.04, "rarity": "COMMON"
        }));
        let row = pick_row(tr, &pick);
        assert_eq!(row.right, "48.0", "只写评分数字，「评分」二字进悬停");
        assert_eq!(row.pct.as_deref(), Some("55%"));
        assert_eq!(row.pct_class, "wr-mid shape neutral", "色阶读宿主 wrTone");
        assert_eq!(
            row.rarity.as_deref(),
            Some("COMMON"),
            "E-19：宝石按宿主稀有度着色"
        );
        assert_eq!(row.tip_title.as_deref(), Some("火球术"));
        assert_eq!(
            row.tip_kv.first(),
            Some(&("arena.refDeckWr".to_owned(), "55%".to_owned()))
        );
        assert!(row
            .tip_kv
            .contains(&("arena.sampleLabel".to_owned(), "1234".to_owned())));
        assert!(row
            .tip_kv
            .contains(&("arena.scoreLabel".to_owned(), "48.0".to_owned())));
        let bare = pick_row(
            tr,
            &ArenaOfferCard {
                card_id: "X".to_owned(),
                cost: 1,
                ..ArenaOfferCard::default()
            },
        );
        assert_eq!(bare.name, "X", "无卡名写 cardId");
        assert_eq!(
            bare.pct.as_deref(),
            Some(""),
            "没有胜率也留 .pct 空槽，列宽不抖"
        );
        assert_eq!(bare.tip_title, None);
    }

    /// rendererArena「重抽参考：……最低的几张挂『可考虑替换』徽章（F1-06 b）」。
    #[test]
    fn redraft_rows_badge_replacements_and_mark_no_score() {
        let tr = tr_with(&[]);
        let weak = ArenaRedraftCardVM {
            card_id: "W1".to_owned(),
            name: "弱卡一".to_owned(),
            cost: 2,
            count: 2,
            score: Some(41.0),
            wr: Some(41.0),
            n: Some(5000),
            replace_count: Some(2),
            ..ArenaRedraftCardVM::default()
        };
        let row = redraft_row(tr, &weak);
        assert!(row.redraft);
        assert_eq!(row.classes, vec!["arena-redraft-replace"]);
        assert_eq!(row.right, "×2");
        assert_eq!(
            row.line1[0],
            Line1::Badge {
                text: "arena.redraftReplaceN".to_owned(),
                tone: "warn"
            }
        );
        assert!(row.kv.contains(&(
            "arena.redraftReplace".to_owned(),
            "arena.redraftTip".to_owned()
        )));
        let single = redraft_row(
            tr,
            &ArenaRedraftCardVM {
                count: 1,
                replace_count: Some(1),
                ..weak.clone()
            },
        );
        assert_eq!(
            single.line1[0],
            Line1::Badge {
                text: "arena.redraftReplace".to_owned(),
                tone: "warn"
            }
        );
        let strong = redraft_row(
            tr,
            &ArenaRedraftCardVM {
                replace_count: None,
                ..weak.clone()
            },
        );
        assert!(strong.line1.is_empty(), "没标的牌不挂徽章");
        assert!(strong.classes.is_empty());
        let no_data = redraft_row(
            tr,
            &ArenaRedraftCardVM {
                card_id: "ND".to_owned(),
                name: "无数据".to_owned(),
                cost: 1,
                count: 1,
                ..ArenaRedraftCardVM::default()
            },
        );
        assert!(
            texts(&no_data.stats)[0].contains("arena.redraftNoScore"),
            "无数据不下伪分"
        );
    }

    /// r7UiBArena「IR2-G-24：模式未定显示『自动（首局后确定）』」：占位项先插入、预选且禁用。
    #[test]
    fn mode_options_put_auto_placeholder_first() {
        let tr = tr_with(&[]);
        let auto = mode_options(tr, None);
        assert_eq!(auto.len(), 3);
        assert_eq!(
            auto[0],
            ModeOption {
                value: "",
                label: "arena.mode.auto".to_owned(),
                selected: true,
                disabled: true
            }
        );
        assert!(auto[1..].iter().all(|o| !o.selected && !o.disabled));
        assert_eq!(mode_value(None), "");
        let ug = mode_options(tr, Some(ArenaMode::Underground));
        assert_eq!(ug.len(), 2, "定了模式不再有占位项");
        assert!(ug[1].selected && !ug[0].selected);
        assert_eq!(mode_value(Some(ArenaMode::Underground)), "underground");
    }

    /// r7UiBArena「IR2-E-39」+ IR-H2-09：参考榜空态按原因分，顺序即优先级。
    #[test]
    fn ref_empty_reason_follows_priority() {
        let pending = run(json!({ "mode": "normal" }));
        assert_eq!(ref_empty(&frame(false, true), &pending), RefEmpty::CloudOff);
        assert_eq!(
            ref_empty(&frame(true, true), &pending),
            RefEmpty::FetchFailed
        );
        let empty_table = run(json!({ "mode": "normal", "refCards": [] }));
        assert_eq!(
            ref_empty(&frame(true, false), &empty_table),
            RefEmpty::NoClassData
        );
        let auto = run(json!({}));
        assert_eq!(ref_empty(&frame(true, false), &auto), RefEmpty::AutoMode);
        assert_eq!(ref_empty(&frame(true, false), &pending), RefEmpty::Loading);
        let tr = tr_with(&[]);
        assert_eq!(
            ref_sub(tr, &frame(true, false), &pending),
            "arena.refEmpty.loadingSub"
        );
    }

    /// r7UiBArena「IR2-E-39（r8）」：「拉取中」只在 AutoMode / Loading 两支，云统计关 / 降级 / 有表（含空表）都不算。
    #[test]
    fn ref_loading_is_exactly_the_two_pending_branches() {
        let pending = run(json!({ "mode": "normal" }));
        let auto = run(json!({}));
        let empty_table = run(json!({ "mode": "normal", "refCards": [] }));
        for (f, r) in [
            (frame(true, false), &pending),
            (frame(true, false), &auto),
            (frame(false, false), &pending),
            (frame(true, true), &pending),
            (frame(true, false), &empty_table),
        ] {
            let pending_branch = matches!(ref_empty(&f, r), RefEmpty::AutoMode | RefEmpty::Loading);
            assert_eq!(ref_loading(&f, r), pending_branch, "{:?}", ref_empty(&f, r));
        }
        assert!(ref_loading(&frame(true, false), &pending));
        assert!(!ref_loading(&frame(true, false), &empty_table));
    }

    /// r7UiBArena「IR2-E-39（r8）」同序：0 / 19 s 不给、21 s 给；点「重试」从头计时；拿到过表后不沿用旧起点。
    #[test]
    fn ref_retry_appears_after_twenty_seconds_and_restarts_on_click() {
        let mut clock = RefRetryClock::default();
        let id = "e39-stall";
        assert_eq!(
            ref_retry_step(&mut clock, true, id, 1_000.0),
            Some(RefStall::Wait(20_000.0)),
            "刚进入「拉取中」不给重试"
        );
        assert_eq!(
            ref_retry_step(&mut clock, true, id, 20_000.0),
            Some(RefStall::Wait(1_000.0)),
            "19 s 仍不给，起点不被重画重置"
        );
        assert_eq!(
            ref_retry_step(&mut clock, true, id, 22_000.0),
            Some(RefStall::Stalled),
            "21 s：拉取卡住、宿主又没置降级——补「重试」"
        );
        // 点「重试」：清起点，回包重画时从头计时
        clock.clear(id);
        assert_eq!(
            ref_retry_step(&mut clock, true, id, 22_500.0),
            Some(RefStall::Wait(20_000.0)),
            "点重试后没有重新计时"
        );
        // 表到了：起点清掉；之后表又没了也从头计时
        assert_eq!(ref_retry_step(&mut clock, false, id, 0.0), None);
        assert_eq!(
            ref_retry_step(&mut clock, true, id, 61_000.0),
            Some(RefStall::Wait(20_000.0)),
            "拿到过表之后仍沿用旧的超时起点"
        );
    }

    /// 到点重算：到点的轮次进超时集（只报一次变化），还没到点的给出下一次等待；几轮同时在拉取也不漏。
    #[test]
    fn ref_retry_tick_marks_due_runs_and_schedules_the_next() {
        let mut clock = RefRetryClock::default();
        assert_eq!(clock.observe("a", 0.0), RefStall::Wait(20_000.0));
        assert_eq!(clock.observe("b", 5_000.0), RefStall::Wait(20_000.0));
        assert_eq!(clock.tick(19_000.0), (false, Some(1_000.0)));
        assert_eq!(clock.tick(20_000.0), (true, Some(5_000.0)), "a 到点");
        assert_eq!(clock.observe("a", 20_000.0), RefStall::Stalled);
        assert_eq!(
            clock.tick(20_001.0),
            (false, Some(4_999.0)),
            "a 不重复报变化"
        );
        assert_eq!(clock.tick(25_000.0), (true, None), "b 到点、没有下一次");
        clock.clear("a");
        clock.clear("b");
        assert_eq!(clock.tick(90_000.0), (false, None), "清掉后不再计时");
    }

    #[test]
    fn ref_sub_names_class_and_stats_mode() {
        let tr = tr_with(&[
            ("arena.refSub", "{klass} · 云端"),
            ("class.MAGE", "法师"),
            ("arena.mode.underground", "地下竞技场"),
        ]);
        let with_cards = run(json!({
            "statsMode": "underground",
            "refKlass": "MAGE",
            "refCards": [serde_json::to_value(ref_card()).expect("参考卡")]
        }));
        assert_eq!(
            ref_sub(tr, &frame(true, false), &with_cards),
            "法师 · 云端 · 地下竞技场",
            "参考职业读宿主 refKlass"
        );
        assert_eq!(ref_klass_label(tr, None), "arena.refNeutral", "全中立");
        let normal = run(json!({
            "refKlass": "MAGE",
            "refCards": [serde_json::to_value(ref_card()).expect("参考卡")]
        }));
        assert_eq!(
            ref_sub(tr, &frame(true, false), &normal),
            "法师 · 云端 · Arena",
            "缺译回退 Arena（tOr）"
        );
    }

    #[test]
    fn offer_context_and_empty_states() {
        let tr = tr_with(&[("arena.statsClass", "按{klass}"), ("class.MAGE", "法师")]);
        let mage = ArenaOfferVM {
            stats_context: Some(ArenaStatContext::Mage),
            ..ArenaOfferVM::default()
        };
        assert_eq!(
            offer_context_label(tr, Some(&mage)).as_deref(),
            Some("按法师")
        );
        let global_empty = ArenaOfferVM {
            stats_context: Some(ArenaStatContext::Global),
            ..ArenaOfferVM::default()
        };
        assert_eq!(offer_context_label(tr, Some(&global_empty)), None);
        let global = ArenaOfferVM {
            cards: vec![offer_card()],
            ..global_empty.clone()
        };
        assert_eq!(
            offer_context_label(tr, Some(&global)).as_deref(),
            Some("arena.statsGlobal")
        );
        let mut f = frame(true, false);
        assert_eq!(offer_empty(&f), OfferEmpty::Waiting);
        f.memory_reader_enabled = false;
        assert_eq!(offer_empty(&f), OfferEmpty::NeedMemory);
        f.memory_reader_enabled = true;
        f.cloud_stats_enabled = false;
        assert_eq!(offer_empty(&f), OfferEmpty::NeedCloud);
    }

    fn sb(
        owner: &str,
        owner_name: &str,
        id: &str,
        name: &str,
        count: i64,
        merge: Option<i64>,
    ) -> ArenaRunSideboardRow {
        from_wire(json!({
            "ownerCardId": owner, "ownerName": owner_name, "cardId": id, "name": name,
            "cost": 2, "count": count, "mergeCopies": merge
        }))
    }

    /// rendererArena「IR2-I-08：并入牌库类只写一行出处说明、不重复列卡，其余备牌区按主人分组」。
    #[test]
    fn sideboards_group_separate_owners_and_note_merged_copies() {
        let tr = tr_with(&[("arena.sideboard", "备牌区 · {owner}")]);
        let entries = vec![
            sb("ETC_080", "乐队经理", "B1", "鼓手", 1, None),
            sb("ETC_080", "乐队经理", "B2", "吉他手", 1, None),
            sb("ETC_080", "乐队经理", "B3", "主唱", 2, None),
            sb("JAIL_397", "贝阿特丽克丝", "M1", "小随从", 1, Some(10)),
        ];
        let (groups, notes) = sideboard_sections(tr, &entries);
        assert_eq!(groups.len(), 1, "只有不进牌库的 E.T.C. 乐队单列一组");
        assert_eq!(groups[0].0, "备牌区 · 乐队经理");
        let names: Vec<&str> = groups[0].1.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["鼓手", "吉他手", "主唱 ×2"]);
        assert!(groups[0].1.iter().all(|r| r.pct.as_deref() == Some("")));
        assert_eq!(
            notes,
            vec!["arena.sideboardMerge".to_owned()],
            "并入类只写一行出处说明"
        );
        let named = tr_with(&[("arena.sideboardMerge", "{owner}：{name} ×{n}")]);
        let (_, notes) = sideboard_sections(named, &entries);
        assert_eq!(notes, vec!["贝阿特丽克丝：小随从 ×10".to_owned()]);
    }

    /// rendererArena「赛季摘要按普通 / 地下分列（B3-14 / D-15）」。
    #[test]
    fn season_splits_by_mode_with_perfect_label_on_normal() {
        let tr = tr_with(&[]);
        let season = ArenaSeasonVM {
            games: 5,
            wins: 20,
            losses: 11,
            high_wins: 1,
            normal: Some(ArenaSeasonModeVM {
                games: 3,
                wins: 8,
                losses: 5,
                avg_wins: Some(2.7),
                high_wins: 1,
            }),
            underground: Some(ArenaSeasonModeVM {
                games: 2,
                wins: 12,
                losses: 6,
                avg_wins: Some(6.0),
                high_wins: 1,
            }),
            ..ArenaSeasonVM::default()
        };
        let SeasonBlocks::Modes(parts) = season_blocks(tr, &season) else {
            panic!("两种赛制各一行");
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0, "arena.seasonMode.normal");
        assert_eq!(parts[1].0, "arena.seasonMode.underground");
        assert_eq!(parts[0].1[3].label, "arena.seasonPerfectLabel");
        assert_eq!(parts[1].1[3].label, "arena.seasonHighWinsLabel");
        assert_eq!(parts[0].1[2].value, "2.7");
        assert_eq!(parts[1].1[2].value, "6");
        assert_eq!(parts[0].1[1].label, "nav.matches");
        let merged = ArenaSeasonVM {
            normal: None,
            underground: None,
            high_wins: 0,
            ..season
        };
        let SeasonBlocks::Single(metrics) = season_blocks(tr, &merged) else {
            panic!("旧宿主没给分列时退回合并的一行");
        };
        assert_eq!(metrics[3].value, "", "0 高胜写「—」");
        assert_eq!(metrics[3].tip, None);
    }

    #[test]
    fn ladder_rows_round_like_to_fixed_and_cap_at_twelve() {
        let tr = tr_with(&[("class.MAGE", "法师")]);
        let rows: Vec<CloudArenaClassRow> = (0..14)
            .map(|i| {
                let class = if i == 0 {
                    "mage".to_owned()
                } else {
                    format!("C{i}")
                };
                from_wire(json!({
                    "playerClass": class, "games": 100, "wins": 55, "wr": 55.25, "wrTone": "wr-mid"
                }))
            })
            .collect();
        let out = ladder_rows(tr, &rows);
        assert_eq!(out.len(), 12);
        assert_eq!(out[0].rank, "1");
        assert_eq!(out[0].klass, "MAGE");
        assert_eq!(out[0].name, "法师");
        assert_eq!(out[0].wr_text, "55.3%", "toFixed 的恰好一半取大");
        assert_eq!(out[0].tone, "wr-mid", "色阶读宿主 wrTone");
        assert_eq!(out[0].kv.len(), 3);
    }

    #[test]
    fn high_win_rows_follow_host_rank() {
        let tr = tr_with(&[("arena.record", "{w}-{l}"), ("arena.runScore", "套分 {n}")]);
        // 列表顺序故意与名次不同：入选与次序都只看宿主 highWinRank
        let runs = vec![
            run(
                json!({ "id": "a", "wins": 5, "losses": 1, "highWinRank": 2, "startTs": 1, "heroName": "吉安娜" }),
            ),
            run(
                json!({ "id": "b", "wins": 12, "losses": 2, "highWinRank": 1, "score": 50.0, "startTs": 2 }),
            ),
            run(
                json!({ "id": "c", "wins": 12, "losses": 3, "highWinRank": 0, "score": 57.0, "startTs": 3, "heroCardId": "HERO_08" }),
            ),
            run(json!({ "id": "d", "wins": 4, "losses": 3, "startTs": 4 })),
        ];
        let rows = high_win_rows(tr, &runs, &|ts| format!("T{ts}"));
        assert_eq!(
            rows.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            vec!["c", "b", "a"],
            "未入选的不列；按宿主名次排"
        );
        assert_eq!(rows[0].1, "T3 · HERO_08 · 12-3 · 套分 57.0");
        assert_eq!(rows[1].1, "T2 · arena.hero · 12-2 · 套分 50.0");
        assert_eq!(rows[2].1, "T1 · 吉安娜 · 5-1", "无套分不留空段");
    }

    #[test]
    fn gem_class_whitelists_rarity() {
        assert_eq!(gem_class(Some("LEGENDARY")), "gem r-legendary");
        assert_eq!(
            gem_class(Some("legendary")),
            "gem",
            "只认大写白名单（同 TS RARITY_CLASS）"
        );
        assert_eq!(gem_class(None), "gem");
    }

    #[test]
    fn stats_class_label_skips_global() {
        let tr = tr_with(&[]);
        assert_eq!(stats_class_label(tr, Some(&ArenaStatContext::Global)), None);
        assert_eq!(
            stats_class_label(tr, Some(&ArenaStatContext::Deathknight)).as_deref(),
            Some("arena.statsClass")
        );
        assert_eq!(stats_class_label(tr, None), None);
    }

    /// R13-X4：英雄卡图回退链耗尽时藏起、不摘节点——节点在 tachys 之外被 `remove()` 之后，原位重建把下一轮的 `src`
    /// 写到脱离文档的节点上，槽位一直丢图到切页重挂；藏起的节点照旧归 tachys 管，换卡写进新 `src`、加载成功再露出。
    #[test]
    fn hero_art_fallback_hides_when_exhausted_instead_of_removing_the_node() {
        let urls = [
            "card-art://localhost/tile/HERO_08.png".to_owned(),
            "https://art.example/HERO_08.png".to_owned(),
        ];
        assert_eq!(
            next_art_src(&urls, Some(urls[0].as_str())),
            Some(urls[1].as_str()),
            "第一档失败换第二档"
        );
        assert_eq!(
            next_art_src(&urls, Some(urls[1].as_str())),
            None,
            "两档都失败：耗尽"
        );
        assert_eq!(next_art_src(&urls, Some("别处的 src")), None);
        assert_eq!(next_art_src(&urls, None), None);
        assert_eq!(next_art_src(&[], None), None);
    }
}
