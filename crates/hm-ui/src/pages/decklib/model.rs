//! 卡组库页的纯逻辑（不碰 DOM、不建信号，原生 `cargo test` 可跑）。
//!
//! 对照 TS：`appDeckLib.ts`（重载序号 / 统计缓存 / 分析缓存 / 列表形态 / 战绩三态 / 编辑草稿）、
//! `shared/deckLibReload.ts`（X-06 在途复用与序号判定）、`appMetaDecks.ts`（环境卡组筛选与文案）、
//! `appDeck.ts`（卡组库表单的错误码文案）、`shared/dom.ts` 的 `pageStickyOffsetPx` / `focusKeyOf`。
//!
//! 页面把这里的 [`LibMemory`] 放进 `thread_local`（与 TS 的模块级变量同寿命：切走再切回，列表、统计、
//! 展开 / 编辑态、表单内容都还在），视图只读、事件与异步回包才写。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use hm_contract::ipc::DeckStats;
use hm_contract::types::{
    DeckAnalysis, DeckAnalysisRarity, DeckAnalysisTypes, DeckRunes, MetaDeckVM, MetaDecksVM,
    SavedDeck,
};

use crate::i18n::Tr;
use crate::pages::{t_enum, to_fixed, tone_shape, wire_str};

/// 分析缓存上限（TS `DECK_ANALYSIS_CACHE_MAX`，R-10 有界、按插入序淘汰）。
pub(super) const ANALYSIS_CACHE_MAX: usize = 128;

/* ───────────────────────── 列表加载（X-06） ───────────────────────── */

/// 卡组库列表的加载态（TS `DeckLibLoadState`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LoadState {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

/// 重载的序号 / 在途位（TS `shared/deckLibReload.ts`）：默认复用在途请求；`force`（变更后重载）推进序号
/// 另发新请求，旧请求晚回按序号整体忽略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ReloadCtl {
    seq: u64,
    inflight: bool,
}

impl ReloadCtl {
    /// 发起一次重载：非 force 且有在途时复用（返回 `None`，不发请求）；否则推进序号、置在途。
    pub(super) fn begin(&mut self, force: bool) -> Option<u64> {
        if self.inflight && !force {
            return None;
        }
        self.seq += 1;
        self.inflight = true;
        Some(self.seq)
    }

    /// 回包所属序号是否仍是最新（`deckLibReloadIsCurrent`）。
    pub(super) fn is_current(&self, seq: u64) -> bool {
        seq == self.seq
    }

    /// 一次请求结束：只有最新序号才清在途位（被 force 顶掉的旧请求不能清新请求的在途位）；返回是否最新。
    pub(super) fn settle(&mut self, seq: u64) -> bool {
        let current = self.is_current(seq);
        if current {
            self.inflight = false;
        }
        current
    }
}

/* ───────────────────────── 战绩统计缓存（IR2-H-02 / U8） ───────────────────────── */

/// 统计缓存的键：`卡组码\0卡组名`（统计口径是「同名 ∪ 同牌表」，名字不同即另一套统计，U8）。
pub(super) fn stats_key(code: &str, name: &str) -> String {
    format!("{code}\u{0}{name}")
}

/// 每套卡组的战绩统计（TS `deckStatsByCode` / `deckStatsRevOf` / `deckStatsFailed` / `deckStatsInflight` /
/// `deckStatsStoreRev`）。
#[derive(Debug)]
pub(super) struct StatsBook {
    /// 键 → (统计, 取到时的 matchesRevision)
    entries: HashMap<String, (DeckStats, i64)>,
    /// 失败的键：同一修订内不再自动重发（「统计失败」+ 重试）
    failed: HashSet<String>,
    inflight: HashSet<String>,
    /// 上次核对时的 matchesRevision（`-1` = 还没核对过）
    store_rev: i64,
}

impl Default for StatsBook {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            failed: HashSet::new(),
            inflight: HashSet::new(),
            store_rev: -1,
        }
    }
}

/// 一套卡组统计的当前形态（`fillDeckRecord` 的三态输入）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum StatsView<'a> {
    Failed,
    /// 还没有值（在途或尚未发起）
    Loading,
    /// 有值（可能是旧修订的值：版本号变了只作废失败记忆、旧值照显，IR2-H-02）
    Ready(&'a DeckStats),
}

impl StatsBook {
    /// matchesRevision 变了只作废失败记忆，已有的数字留作旧值（IR2-H-02）；返回是否清掉了失败记忆。
    pub(super) fn sync_rev(&mut self, rev: i64) -> bool {
        if self.store_rev == rev {
            return false;
        }
        self.store_rev = rev;
        self.clear_failures()
    }

    /// 该键要不要发请求（缺失或过期、没失败过、不在途）；要发就登记在途（TS `ensureDeckStats` 的取数半边）。
    pub(super) fn claim(&mut self, key: &str, rev: i64) -> bool {
        let fresh = self.entries.get(key).is_some_and(|(_, r)| *r == rev);
        if fresh || self.failed.contains(key) || self.inflight.contains(key) {
            return false;
        }
        self.inflight.insert(key.to_owned());
        true
    }

    /// 成功回包：写入并清失败记忆；返回数字是否真变了（没变不触发重建，IR2-H-02）。
    pub(super) fn settle_ok(&mut self, key: &str, stats: DeckStats, rev: i64) -> bool {
        self.inflight.remove(key);
        self.failed.remove(key);
        let changed = self.entries.get(key).is_none_or(|(prev, _)| *prev != stats);
        self.entries.insert(key.to_owned(), (stats, rev));
        changed
    }

    /// 失败回包（信封 `ok: false` 或 IPC 拒绝）：记住失败，同一修订内不再自动重发。
    pub(super) fn settle_err(&mut self, key: &str) {
        self.inflight.remove(key);
        self.failed.insert(key.to_owned());
    }

    /// 「重试」：清掉该键的失败记忆（下一次补取重新发 IPC，TS `retryDeckStats`）。
    pub(super) fn retry(&mut self, key: &str) -> bool {
        self.failed.remove(key)
    }

    /// 清空全部失败记忆（重载开始时，TS `onStart`）；返回是否清掉了东西。
    pub(super) fn clear_failures(&mut self) -> bool {
        let had = !self.failed.is_empty();
        self.failed.clear();
        had
    }

    /// 当前形态：失败优先（同 TS `deckRecordText` / `fillDeckRecord` 的判定顺序）。
    pub(super) fn view(&self, key: &str) -> StatsView<'_> {
        if self.failed.contains(key) {
            return StatsView::Failed;
        }
        match self.entries.get(key) {
            Some((stats, _)) => StatsView::Ready(stats),
            None => StatsView::Loading,
        }
    }
}

/* ───────────────────────── 分析缓存（D1-16 / R-07 / R-10） ───────────────────────── */

/// 卡库代次（D1-16）：状态 / 语言 / 张数 / build 任一换代，旧分析自然落空（TS `analysisKey` 的前缀）。
pub(super) fn db_gen(status: &str, locale: &str, count: i64, build: Option<i64>) -> String {
    let build = build.map(|b| b.to_string()).unwrap_or_default();
    format!("{status}:{locale}:{count}:{build}")
}

/// 分析缓存键 = 卡库代次 + 卡组码。
pub(super) fn analysis_key(card_gen: &str, code: &str) -> String {
    format!("{card_gen}|{code}")
}

/// 卡库代次 + 卡组码 → 分析（`None` = 宿主回 `null`，面板写「分析失败」）；有界，按插入序淘汰。
#[derive(Debug, Default)]
pub(super) struct AnalysisBook {
    entries: HashMap<String, Option<DeckAnalysis>>,
    order: Vec<String>,
    inflight: HashSet<String>,
}

/// 展开的分析面板该画什么。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PanelState {
    /// 分析在途：先不画面板（TS 等 `analyzeDeck` 回来才重绘）
    Pending,
    /// 没有可用分析（宿主回 `null` / IPC 拒绝 / 卡库换代后未重取）：`.note.err`「分析失败」
    Missing,
    Ready(Box<DeckAnalysis>),
}

impl AnalysisBook {
    /// 要不要发 `analyze-deck`（未缓存、不在途）；要发就登记在途。
    pub(super) fn claim(&mut self, key: &str) -> bool {
        if self.entries.contains_key(key) || self.inflight.contains(key) {
            return false;
        }
        self.inflight.insert(key.to_owned());
        true
    }

    /// 记下分析（`null` 也记，TS `rememberDeckAnalysis(code, null)`）：重写已有键先删后插，超上限丢最旧。
    pub(super) fn remember(&mut self, key: String, value: Option<DeckAnalysis>) {
        self.inflight.remove(&key);
        self.order.retain(|k| k != &key);
        self.order.push(key.clone());
        self.entries.insert(key, value);
        while self.order.len() > ANALYSIS_CACHE_MAX {
            let oldest = self.order.remove(0);
            self.entries.remove(&oldest);
        }
    }

    /// IPC 拒绝：不缓存（下次可重试，R-07），只撤在途位。
    pub(super) fn forget_inflight(&mut self, key: &str) {
        self.inflight.remove(key);
    }

    pub(super) fn panel(&self, key: &str) -> PanelState {
        match self.entries.get(key) {
            Some(Some(a)) => PanelState::Ready(Box::new(a.clone())),
            Some(None) => PanelState::Missing,
            None if self.inflight.contains(key) => PanelState::Pending,
            None => PanelState::Missing,
        }
    }
}

/* ───────────────────────── 列表行 ───────────────────────── */

/// 卡组库一行的展示数据（`SavedDeck` 的子集）；`fp` 是 `<For>` 的键：内容变了才重建这一行，
/// 别的行（含正在编辑的表单与焦点）原样保留——比 TS 的整表指纹重建更细。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DeckRow {
    pub(super) fp: String,
    pub(super) id: String,
    pub(super) name: String,
    pub(super) code: String,
    pub(super) klass: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) notes: String,
}

impl DeckRow {
    pub(super) fn of(d: &SavedDeck) -> Self {
        let klass = d.klass.clone().filter(|k| !k.is_empty());
        let fp = format!(
            "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
            d.id,
            d.name,
            d.code,
            klass.as_deref().unwrap_or(""),
            d.tags.join("\u{1}"),
            d.notes
        );
        Self {
            fp,
            id: d.id.clone(),
            name: d.name.clone(),
            code: d.code.clone(),
            klass,
            tags: d.tags.clone(),
            notes: d.notes.clone(),
        }
    }
}

/// 展示序：按加入顺序倒序（最新在前，TS `[...deckLibCache].reverse()`）。
pub(super) fn display_rows(decks: &[SavedDeck]) -> Vec<DeckRow> {
    decks.iter().rev().map(DeckRow::of).collect()
}

/// 28px 职业 tile 的 `data-klass`：大写，缺职业按中立（TS `(d.klass || 'NEUTRAL').toUpperCase()`）。
pub(super) fn klass_attr(klass: Option<&str>) -> String {
    klass
        .filter(|k| !k.is_empty())
        .unwrap_or("NEUTRAL")
        .to_uppercase()
}

/// 名称的 tip（D2-30 #2）：标签 / 备注不再单独占行，折进名称 tip（卡组名 + 「标签 · 标签」 + 备注，逐行）。
pub(super) fn name_tip(name: &str, tags: &[String], notes: &str) -> String {
    let mut lines = vec![name.to_owned()];
    if !tags.is_empty() {
        lines.push(tags.join(" · "));
    }
    if !notes.is_empty() {
        lines.push(notes.to_owned());
    }
    lines.join("\n")
}

/* ───────────────────────── 战绩三态（§5.4） ───────────────────────── */

/// 战绩格的形态。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum RecordBody {
    /// `i-warn-f` +「统计失败」+ 重试按钮
    Failed,
    /// `.skel` 骨架条
    Loading,
    /// 「暂无战绩」
    Empty,
    /// W-L 胶囊 + 胜率形状（+ 样本不足标记）；悬停键值表
    Stats {
        kv: Vec<(String, String)>,
        wl: String,
        rate_class: String,
        rate_text: String,
        sample: Option<String>,
    },
}

/// 战绩格：整格 tip（`deckRecordText`，单源一套 `decklib.*` 键）+ 形态。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RecordModel {
    pub(super) tip: String,
    pub(super) body: RecordBody,
}

/// 胜率文字的形状 + 色阶类（`shape good wr-high`）：读宿主 `DeckStats.rateTone`（r10 补缺；TS `fillDeckRecord`
/// 的 `wrShapeClass` / `wrTone`）。前端只做「色阶类名 → 形状类名」的映射（[`tone_shape`]），不比阈值；
/// 旧宿主没给时按中档（`WrTone` 的缺省值）。
pub(super) fn record_rate_class(stats: &DeckStats) -> String {
    let tone = wire_str(&stats.rate_tone.unwrap_or_default()).unwrap_or_default();
    format!("shape {} {tone}", tone_shape(&tone))
}

/// 战绩格（TS `fillDeckRecord` + `deckRecordText`）。
pub(super) fn record_model(tr: Tr, view: StatsView<'_>) -> RecordModel {
    let stats = match view {
        StatsView::Failed => {
            return RecordModel {
                tip: tr.get("decklib.recordFailed"),
                body: RecordBody::Failed,
            };
        }
        StatsView::Loading => {
            return RecordModel {
                tip: tr.get("decklib.recordLoading"),
                body: RecordBody::Loading,
            };
        }
        StatsView::Ready(stats) => stats,
    };
    if stats.total == 0 {
        return RecordModel {
            tip: tr.get("decklib.noRecord"),
            body: RecordBody::Empty,
        };
    }
    let (w, l, rate) = (
        stats.w.to_string(),
        stats.l.to_string(),
        stats.rate.to_string(),
    );
    let tip = tr.fmt(
        "decklib.record",
        &[
            ("w", w.as_str()),
            ("l", l.as_str()),
            ("rate", rate.as_str()),
        ],
    );
    let kv = vec![
        (tr.get("matches.filter.won"), w.clone()),
        (tr.get("matches.filter.lost"), l.clone()),
        (tr.get("matches.metric.winrate"), format!("{rate}%")),
    ];
    // 样本不足（§3.6 <200，宿主 `DeckStats.lowSample`）：○ +「样本 n」，数值不变灰
    let sample = stats.low_sample.unwrap_or(false).then(|| {
        let total = stats.total.to_string();
        tr.fmt("state.sampleN", &[("n", total.as_str())])
    });
    RecordModel {
        tip,
        body: RecordBody::Stats {
            kv,
            wl: tr.fmt("arena.record", &[("w", w.as_str()), ("l", l.as_str())]),
            rate_class: record_rate_class(stats),
            rate_text: tr.fmt("cloud.wr", &[("n", rate.as_str())]),
            sample,
        },
    }
}

/* ───────────────────────── 分析面板文案 ───────────────────────── */

/// 类型分布一行文字（进指标卡副行；数量为 0 的类型不写，TS `typeBreakdown`）。
pub(super) fn type_breakdown(tr: Tr, types: &DeckAnalysisTypes) -> String {
    [
        ("analysis.minion", types.minion),
        ("analysis.spell", types.spell),
        ("analysis.weapon", types.weapon),
        ("analysis.location", types.location),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(key, n)| format!("{} {n}", tr.get(key)))
    .collect::<Vec<_>>()
    .join(" · ")
}

/// 稀有度指标卡的副行：「普通 n · 稀有 n · 史诗 n」。
pub(super) fn rarity_sub(tr: Tr, rarity: &DeckAnalysisRarity) -> String {
    [
        ("analysis.rarity.common", rarity.common),
        ("analysis.rarity.rare", rarity.rare),
        ("analysis.rarity.epic", rarity.epic),
    ]
    .into_iter()
    .map(|(key, n)| format!("{} {n}", tr.get(key)))
    .collect::<Vec<_>>()
    .join(" · ")
}

/// DK 符文 chip 组的数据：`(系类名, 文案)` 逐枚 + 整组 tip。
pub(super) type RuneChips = (Vec<(&'static str, String)>, String);

/// DK 符文 chip 组（`mkRuneChips`）；没有符文需求返回 `None`。
pub(super) fn rune_chips(tr: Tr, runes: &DeckRunes) -> Option<RuneChips> {
    if runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0 {
        return None;
    }
    let items = [
        ("blood", tr.get("rune.blood"), runes.blood),
        ("frost", tr.get("rune.frost"), runes.frost),
        ("unholy", tr.get("rune.unholy"), runes.unholy),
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

/* ───────────────────────── 编辑草稿 ───────────────────────── */

/// 卡组库编辑草稿（TS `deckEditDraft`）：重建时回填未保存的名称 / 标签 / 备注。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EditDraft {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) tags: String,
    pub(super) notes: String,
}

/// 编辑表单的三个输入框。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DraftField {
    Name,
    Tags,
    Notes,
}

impl EditDraft {
    /// 表单当前值：同一卡组有草稿用草稿，否则用卡组原值（标签以 `, ` 连接）。
    pub(super) fn current(draft: Option<&EditDraft>, row: &DeckRow) -> Self {
        match draft {
            Some(d) if d.id == row.id => d.clone(),
            _ => Self {
                id: row.id.clone(),
                name: row.name.clone(),
                tags: row.tags.join(", "),
                notes: row.notes.clone(),
            },
        }
    }

    /// 一个输入框改了（TS `saveDraft`：输入即记草稿）。
    pub(super) fn with(mut self, field: DraftField, value: String) -> Self {
        match field {
            DraftField::Name => self.name = value,
            DraftField::Tags => self.tags = value,
            DraftField::Notes => self.notes = value,
        }
        self
    }

    /// 保存的 patch：名称去空白后为空时保留原名；标签按中英文逗号拆开、去空白、丢空项；备注原样。
    pub(super) fn patch(&self, fallback_name: &str) -> (String, Vec<String>, String) {
        let name = self.name.trim();
        let name = if name.is_empty() { fallback_name } else { name };
        (name.to_owned(), parse_tags(&self.tags), self.notes.clone())
    }
}

/// 标签输入 → 标签表（TS `split(/[,，]/).map(trim).filter(Boolean)`）。
pub(super) fn parse_tags(raw: &str) -> Vec<String> {
    raw.split([',', '，'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/* ───────────────────────── 反馈文案键 ───────────────────────── */

/// 「保存」卡组码失败（`#btn-decklib-add`）：抽不出卡组码 `badcode` 单独说。
pub(super) fn add_err_key(error: Option<&str>) -> &'static str {
    if error == Some("badcode") {
        "decklib.err.badcode"
    } else {
        "decklib.err"
    }
}

/// 「保存当前卡组」失败：当前没有卡组 `nodeck` 单独说。
pub(super) fn save_current_err_key(error: Option<&str>) -> &'static str {
    if error == Some("nodeck") {
        "decklib.err.nodeck"
    } else {
        "decklib.err"
    }
}

/// 「使用」（导入为当前卡组）失败：引擎未装上 `unavailable` 单独说（IR-E-15，TS `deckImportErrText`）。
pub(super) fn import_err_key(error: Option<&str>) -> &'static str {
    if error == Some("unavailable") {
        "deck.import.unavailable"
    } else {
        "deck.import.err"
    }
}

/* ───────────────────────── 环境卡组（WP-4E / PR-09） ───────────────────────── */

/// 环境卡组的格式（`standard` / `wild`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MetaFormat {
    #[default]
    Standard,
    Wild,
}

impl MetaFormat {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Wild => "wild",
        }
    }

    /// `<select>` 的值 → 格式（只认 `wild`，其余按标准，同 TS）。
    pub(super) fn of_value(value: &str) -> Self {
        if value == "wild" {
            Self::Wild
        } else {
            Self::Standard
        }
    }
}

/// 环境卡组区的阶段（TS `MetaDecksState`；失败原因码 TS 也不显示，这里不存）。
#[derive(Clone, Debug, Default)]
pub(super) enum MetaPhase {
    #[default]
    Idle,
    Loading,
    Ready(Arc<MetaDecksVM>),
    Failed,
}

/// 环境卡组区的页内状态（TS 模块级 `state` / `format` / `klassFilter`）。
#[derive(Clone, Debug, Default)]
pub(super) struct MetaMemory {
    pub(super) phase: MetaPhase,
    pub(super) format: MetaFormat,
    /// 职业筛选（空串 = 全部）
    pub(super) klass: String,
}

/// 按职业筛（空串 = 全部，TS `filterMetaDecks`）。
pub(super) fn filter_meta_decks<'a>(decks: &'a [MetaDeckVM], klass: &str) -> Vec<&'a MetaDeckVM> {
    decks
        .iter()
        .filter(|d| klass.is_empty() || d.klass == klass)
        .collect()
}

/// 卡组名：上游原型名（英文短名）；缺省时用职业名（TS `metaDeckName`）。
pub(super) fn meta_deck_name(tr: Tr, deck: &MetaDeckVM) -> String {
    if deck.archetype_name.is_empty() {
        t_enum(tr, "class", Some(deck.klass.as_str()))
    } else {
        deck.archetype_name.clone()
    }
}

/// 列表行名称：「职业 · 卡组名」。
pub(super) fn meta_row_name(tr: Tr, deck: &MetaDeckVM) -> String {
    format!(
        "{} · {}",
        t_enum(tr, "class", Some(deck.klass.as_str())),
        meta_deck_name(tr, deck)
    )
}

/// 段位 / 时间窗切片的展示名（与设置页同一组 `slice.*` 键；不认识的原样）。
pub(super) fn slice_label(tr: Tr, value: &str) -> String {
    match value {
        "legend-diamond" | "legend" | "last-patch" | "past-seven" | "past-three" => {
            tr.get(&format!("slice.{value}"))
        }
        other => other.to_owned(),
    }
}

/// 场次 · 胜率（胜率 `toFixed(1)`）。
pub(super) fn meta_deck_stats_text(tr: Tr, deck: &MetaDeckVM) -> String {
    let games = deck.games.to_string();
    let wr = to_fixed(deck.winrate, 1);
    tr.fmt(
        "metaDecks.stats",
        &[("games", games.as_str()), ("wr", wr.as_str())],
    )
}

/// 导入卡组库时写进备注的来源说明（D-11：如实标注来源与授权状态；按导入时的界面语言固化）。
pub(super) fn meta_deck_import_note(tr: Tr, deck: &MetaDeckVM, data: &MetaDecksVM) -> String {
    let games = deck.games.to_string();
    let wr = to_fixed(deck.winrate, 1);
    let rank = slice_label(tr, &data.rank);
    let window = slice_label(tr, &data.time);
    tr.fmt(
        "metaDecks.note",
        &[
            ("rank", rank.as_str()),
            ("window", window.as_str()),
            ("games", games.as_str()),
            ("wr", wr.as_str()),
        ],
    )
}

/// 职业下拉的选项：去重后按字典序（TS `[...new Set(decks.map(d => d.klass))].sort()`）。
pub(super) fn meta_class_options(decks: &[MetaDeckVM]) -> Vec<String> {
    let mut classes: Vec<String> = Vec::new();
    for d in decks {
        if !classes.contains(&d.klass) {
            classes.push(d.klass.clone());
        }
    }
    classes.sort();
    classes
}

/// 职业下拉当前显示的值：筛选值不在选项里时显示「全部」（TS `classes.includes(klassFilter) ? klassFilter : ''`；
/// 筛选值本身不改，与 TS 相同）。
pub(super) fn meta_class_selected(options: &[String], klass: &str) -> String {
    if options.iter().any(|k| k.as_str() == klass) {
        klass.to_owned()
    } else {
        String::new()
    }
}

/// 数据行：「数据更新于 {time}（段位 · 时间窗）」，过期缓存再补「已过期」一段（` · ` 连接）。
pub(super) fn meta_updated_line(tr: Tr, time: &str, data: &MetaDecksVM) -> String {
    let rank = slice_label(tr, &data.rank);
    let window = slice_label(tr, &data.time);
    let mut parts = vec![tr.fmt(
        "metaDecks.updated",
        &[
            ("time", time),
            ("rank", rank.as_str()),
            ("window", window.as_str()),
        ],
    )];
    if data.stale {
        parts.push(tr.get("metaDecks.stale"));
    }
    parts.join(" · ")
}

/* ───────────────────────── 页面底账 ───────────────────────── */

/// `#decklib-msg` 的一条提示（§4.1：成功与失败永远不能长得一样——图标 + 色 + 文案三件套）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FormMsg {
    pub(super) ok: bool,
    pub(super) text: String,
}

/// 卡组库页的底账（TS `appDeckLib.ts` / `appMetaDecks.ts` 的模块级变量 + 卡组库表单的 DOM 值）。
#[derive(Debug, Default)]
pub(super) struct LibMemory {
    pub(super) decks: Arc<Vec<SavedDeck>>,
    pub(super) load: LoadState,
    pub(super) reload: ReloadCtl,
    pub(super) stats: StatsBook,
    pub(super) analysis: AnalysisBook,
    /// 已展开分析面板的卡组 id
    pub(super) expanded: HashSet<String>,
    /// 正在编辑的卡组 id
    pub(super) editing: Option<String>,
    pub(super) draft: Option<EditDraft>,
    pub(super) msg: Option<FormMsg>,
    /// 「新增卡组」表单里的名称 / 卡组码（TS 是 DOM 里的值，切页不丢）
    pub(super) add_name: String,
    pub(super) add_code: String,
    pub(super) meta: MetaMemory,
}

impl LibMemory {
    /// 首次加载（缓存还空）：出 3 条骨架行、不闪空态（§5.4）。
    pub(super) fn skeleton(&self) -> bool {
        self.load == LoadState::Loading && self.decks.is_empty()
    }

    /// 发起重载（`runDeckLibReload` 的 `onStart`）：复用在途时返回 `None`；否则清失败记忆、置 loading。
    pub(super) fn begin_reload(&mut self, force: bool) -> Option<u64> {
        let seq = self.reload.begin(force)?;
        self.stats.clear_failures();
        self.load = LoadState::Loading;
        Some(seq)
    }

    /// 重载结束（`onList` / `onError`，只认最新序号）；返回是否要报「加载失败」。
    pub(super) fn finish_reload(&mut self, seq: u64, list: Option<Vec<SavedDeck>>) -> bool {
        if !self.reload.settle(seq) {
            return false;
        }
        match list {
            Some(list) => {
                self.decks = Arc::new(list);
                self.load = LoadState::Ready;
                false
            }
            None => {
                self.load = LoadState::Error;
                true
            }
        }
    }

    /// 编辑按钮（TS `btnEdit` click）：同一套再点收起；收起时保留草稿，切到别的卡组编辑时丢掉旧草稿。
    pub(super) fn toggle_edit(&mut self, id: &str) {
        let collapsing = self.editing.as_deref() == Some(id);
        self.editing = if collapsing {
            None
        } else {
            Some(id.to_owned())
        };
        if !collapsing && self.draft.as_ref().is_some_and(|d| d.id != id) {
            self.draft = None;
        }
    }

    /// 删除成功后清理该卡组的编辑态 / 草稿 / 展开态。
    pub(super) fn forget_deck(&mut self, id: &str) {
        if self.editing.as_deref() == Some(id) {
            self.editing = None;
        }
        if self.draft.as_ref().is_some_and(|d| d.id == id) {
            self.draft = None;
        }
        self.expanded.remove(id);
    }
}

/* ───────────────────────── DOM 口径的纯半边 ───────────────────────── */

/// JS `Number.parseFloat`：跳过前导空白，取最长的数字前缀（`"56px"` → 56）；没有数字为 `None`（NaN）。
pub(super) fn parse_float_prefix(s: &str) -> Option<f64> {
    let t = s.trim_start();
    let bytes = t.as_bytes();
    let digits_from = |mut i: usize| {
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let int_end = digits_from(end);
    let mut has_digits = int_end > end;
    end = int_end;
    if bytes.get(end) == Some(&b'.') {
        let frac_end = digits_from(end + 1);
        if frac_end > end + 1 || has_digits {
            has_digits = true;
            end = frac_end;
        }
    }
    if !has_digits {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exp_end = digits_from(end + 1 + sign);
        if exp_end > end + 1 + sign {
            end = exp_end;
        }
    }
    t.get(..end)?.parse().ok()
}

/// 页头吸顶时锚点滚动的避让量（TS `pageStickyOffsetPx`，IR-E2-10）：取不到页 / 页头为 72；页头不 sticky
/// （≤640 宽）只留 16px；否则页头高 + 栅格间距（两个 CSS 变量，读不到 / 为 0 时 56 / 16）。
pub(super) fn sticky_offset_px(position: Option<&str>, head_h: &str, gap: &str) -> f64 {
    let Some(position) = position else {
        return 72.0;
    };
    if position != "sticky" {
        return 16.0;
    }
    let or = |raw: &str, fallback: f64| {
        parse_float_prefix(raw)
            .filter(|v| *v != 0.0)
            .unwrap_or(fallback)
    };
    or(head_h, 56.0) + or(gap, 16.0)
}

/// 焦点身份（TS `focusKeyOf`）：`data-focus-return` 优先（菜单项收起后回到「更多」），其次 `data-focus-key`；
/// 空串按缺省。
pub(super) fn focus_key_of(
    focus_return: Option<String>,
    focus_key: Option<String>,
) -> Option<String> {
    focus_return
        .filter(|k| !k.is_empty())
        .or_else(|| focus_key.filter(|k| !k.is_empty()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::WrTone;

    use super::*;
    use crate::i18n::I18n;

    /// 取词句柄：只给用例要看值的几个模板，其余回显键名（同 TS 用例的 I18N 代理）。
    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    /// `rendererDeckLib.test.ts` 的 I18N：只给三个模板真值。
    fn record_tr() -> Tr {
        tr_with(&[
            ("arena.record", "{w}-{l}"),
            ("cloud.wr", "{n}%"),
            ("state.sampleN", "样本 {n}"),
        ])
    }

    fn stats(w: i64, l: i64, rate: i64) -> DeckStats {
        DeckStats {
            scope: "active".to_owned(),
            active_limit: 2000,
            list_key: "k".to_owned(),
            w,
            l,
            tied: 0,
            total: w + l,
            rate,
            by_opp: Default::default(),
            by_name_count: 0,
            by_opp_rows: None,
            rate_tone: None,
            low_sample: None,
        }
    }

    /// 宿主口径的战绩（r10：色阶与样本标记由宿主 `DeckStats.rateTone` / `lowSample` 给，这里按宿主会给的值写死）。
    fn host_stats(w: i64, l: i64, rate: i64, tone: WrTone, low_sample: bool) -> DeckStats {
        DeckStats {
            rate_tone: Some(tone),
            low_sample: Some(low_sample),
            ..stats(w, l, rate)
        }
    }

    fn saved(id: &str, name: &str, klass: Option<&str>) -> SavedDeck {
        SavedDeck {
            id: id.to_owned(),
            name: name.to_owned(),
            code: format!("CODE-{id}"),
            klass: klass.map(str::to_owned),
            ..SavedDeck::default()
        }
    }

    fn draft(id: &str, name: &str) -> EditDraft {
        EditDraft {
            id: id.to_owned(),
            name: name.to_owned(),
            tags: String::new(),
            notes: String::new(),
        }
    }

    #[test]
    fn reload_reuses_inflight_and_force_supersedes_old_reply() {
        // X-06（rendererShared.test.ts）：默认复用在途；force 推进序号，旧请求晚回被忽略
        let mut ctl = ReloadCtl::default();
        let first = ctl.begin(false).expect("首次发起");
        assert_eq!(ctl.begin(false), None, "非 force 复用在途");
        let second = ctl.begin(true).expect("force 另发");
        assert_ne!(first, second);
        assert!(!ctl.is_current(first));
        assert!(ctl.is_current(second));
        assert!(!ctl.settle(first), "旧请求晚回：不是最新");
        assert_eq!(ctl.begin(false), None, "旧请求不能清掉新请求的在途位");
        assert!(ctl.settle(second));
        assert!(ctl.begin(false).is_some(), "最新请求结束后可再发");
    }

    #[test]
    fn memory_reload_applies_only_the_latest_reply() {
        let mut m = LibMemory::default();
        assert!(!m.skeleton(), "未加载（idle）不出骨架");
        let old = m.begin_reload(false).expect("发起");
        assert!(m.skeleton(), "首次加载缓存为空：骨架");
        let new = m.begin_reload(true).expect("force");
        assert!(!m.finish_reload(old, None), "旧请求失败被忽略，不报错");
        assert_eq!(m.load, LoadState::Loading);
        assert!(!m.finish_reload(new, Some(vec![saved("d1", "快攻猎", Some("HUNTER"))])));
        assert_eq!(m.load, LoadState::Ready);
        assert_eq!(m.decks.len(), 1);
        let again = m.begin_reload(true).expect("再拉");
        assert!(!m.skeleton(), "有缓存时重载不回骨架");
        assert!(m.finish_reload(again, None), "最新请求失败要报");
        assert_eq!(m.load, LoadState::Error);
        assert_eq!(m.decks.len(), 1, "失败保留旧列表");
    }

    #[test]
    fn begin_reload_clears_stats_failures() {
        let mut m = LibMemory::default();
        let key = stats_key("AAE", "快攻猎");
        m.stats.sync_rev(1);
        assert!(m.stats.claim(&key, 1));
        m.stats.settle_err(&key);
        assert_eq!(m.stats.view(&key), StatsView::Failed);
        assert!(m.begin_reload(false).is_some());
        assert_eq!(m.stats.view(&key), StatsView::Loading, "重载开始清失败记忆");
    }

    #[test]
    fn stats_key_carries_name_u8() {
        assert_eq!(stats_key("AAECAR8=", "快攻猎"), "AAECAR8=\u{0}快攻猎");
        assert_ne!(
            stats_key("A", "x"),
            stats_key("A", "y"),
            "名字不同即另一套统计"
        );
    }

    #[test]
    fn stats_failure_is_remembered_within_a_revision() {
        // rendererDeckLib：单套卡组的统计失败会被记住，同一修订内不再空转重发；重试清掉失败记忆
        let mut book = StatsBook::default();
        let key = stats_key("AAECAR8=", "快攻猎");
        assert!(!book.sync_rev(1));
        assert!(book.claim(&key, 1), "首次缺失：发");
        assert!(!book.claim(&key, 1), "在途：不重复发");
        book.settle_err(&key);
        assert_eq!(book.view(&key), StatsView::Failed);
        assert!(!book.claim(&key, 1), "失败已记住：同一修订内不再发");
        assert!(book.retry(&key));
        assert_eq!(book.view(&key), StatsView::Loading);
        assert!(book.claim(&key, 1), "重试后重新发");
    }

    #[test]
    fn stats_revision_change_keeps_old_values_and_rebuilds_only_on_change() {
        // IR2-H-02：版本号变了照显旧值、逐套重取；回包数字没变不触发重建，变了才重建一次
        let mut book = StatsBook::default();
        let keys = ["a", "b", "c"].map(|n| stats_key("CODE", n));
        book.sync_rev(1);
        for key in &keys {
            assert!(book.claim(key, 1));
            assert!(book.settle_ok(key, stats(5, 1, 50), 1), "首次有值：变了");
        }
        for key in &keys {
            assert!(!book.claim(key, 1), "同一修订内不重复发");
        }
        assert!(!book.sync_rev(2), "没有失败记忆可清：版本号变化本身不重建");
        for key in &keys {
            assert!(
                matches!(book.view(key), StatsView::Ready(s) if s.w == 5),
                "重取期间照显旧值，不回骨架"
            );
            assert!(book.claim(key, 2), "过期：逐套重取");
        }
        assert!(!book.settle_ok(&keys[0], stats(5, 1, 50), 2), "数字没变");
        assert!(!book.settle_ok(&keys[1], stats(5, 1, 50), 2));
        assert!(book.settle_ok(&keys[2], stats(6, 1, 50), 2), "数字变了");
        for key in &keys {
            assert!(!book.claim(key, 2), "同一修订内不重复发");
        }
    }

    #[test]
    fn stats_revision_change_forgets_failures() {
        let mut book = StatsBook::default();
        let key = stats_key("C", "n");
        book.sync_rev(1);
        assert!(book.claim(&key, 1));
        book.settle_err(&key);
        assert!(book.sync_rev(2), "清掉了失败记忆");
        assert!(book.claim(&key, 2), "新修订重新发");
        assert!(book.settle_ok(&key, stats(1, 0, 100), 2));
        assert!(matches!(book.view(&key), StatsView::Ready(_)));
    }

    #[test]
    fn record_model_three_states() {
        // rendererDeckLib：战绩三态——在途 .skel / 失败 + 重试 / 有数 W-L 胶囊（样本 <200 叠标记）
        let tr = record_tr();
        let loading = record_model(tr, StatsView::Loading);
        assert_eq!(loading.body, RecordBody::Loading);
        assert_eq!(loading.tip, "decklib.recordLoading");
        let failed = record_model(tr, StatsView::Failed);
        assert_eq!(failed.body, RecordBody::Failed);
        assert_eq!(failed.tip, "decklib.recordFailed");
        let none = stats(0, 0, 0);
        let empty = record_model(tr, StatsView::Ready(&none));
        assert_eq!(empty.body, RecordBody::Empty);
        assert_eq!(empty.tip, "decklib.noRecord");

        let s = host_stats(7, 3, 70, WrTone::High, true);
        let m = record_model(tr, StatsView::Ready(&s));
        assert_eq!(m.tip, "decklib.record", "模板回显键名（缺模板）");
        let RecordBody::Stats {
            kv,
            wl,
            rate_class,
            rate_text,
            sample,
        } = m.body
        else {
            panic!("有数应当是胶囊");
        };
        assert_eq!(wl, "7-3");
        assert_eq!(rate_text, "70%");
        assert_eq!(rate_class, "shape good wr-high");
        assert_eq!(sample.as_deref(), Some("样本 10"), "样本 <200 叠标记");
        assert_eq!(
            kv,
            vec![
                ("matches.filter.won".to_owned(), "7".to_owned()),
                ("matches.filter.lost".to_owned(), "3".to_owned()),
                ("matches.metric.winrate".to_owned(), "70%".to_owned()),
            ]
        );
    }

    #[test]
    fn record_model_large_sample_has_no_marker_and_rate_class_thresholds() {
        let tr = record_tr();
        let s = host_stats(150, 150, 50, WrTone::Mid, false);
        let m = record_model(tr, StatsView::Ready(&s));
        assert!(matches!(m.body, RecordBody::Stats { sample: None, .. }));
        // 色阶读宿主（宿主按 56 / 45 判：56 高、45 中、44 低），形状类与之一一对应
        let class = |tone| record_rate_class(&host_stats(1, 0, 0, tone, true));
        assert_eq!(class(WrTone::High), "shape good wr-high");
        assert_eq!(class(WrTone::Mid), "shape neutral wr-mid");
        assert_eq!(class(WrTone::Low), "shape bad wr-low");
        assert_eq!(
            record_rate_class(&stats(1, 0, 100)),
            "shape neutral wr-mid",
            "旧宿主没给色阶：按中档"
        );
    }

    #[test]
    fn analysis_key_changes_with_card_db_generation_d1_16() {
        // D1-16：卡库未就绪时的分析不跨卡库代次命中
        let cold = analysis_key(&db_gen("downloading", "zhCN", 0, None), "AAE");
        let ready = analysis_key(&db_gen("ready", "zhCN", 36022, None), "AAE");
        assert_eq!(cold, "downloading:zhCN:0:|AAE");
        assert_ne!(cold, ready);
        assert_eq!(db_gen("ready", "enUS", 1, Some(2)), "ready:enUS:1:2");

        let mut book = AnalysisBook::default();
        assert!(book.claim(&cold));
        assert_eq!(book.panel(&cold), PanelState::Pending);
        book.remember(cold.clone(), None);
        assert_eq!(
            book.panel(&cold),
            PanelState::Missing,
            "宿主回 null：分析失败"
        );
        assert!(!book.claim(&cold), "同一代次内照常命中，不重发");
        assert_eq!(
            book.panel(&ready),
            PanelState::Missing,
            "换代后旧结果不命中"
        );
        assert!(book.claim(&ready), "换代后重新分析");
    }

    #[test]
    fn analysis_rejection_is_not_cached_r07() {
        let mut book = AnalysisBook::default();
        assert!(book.claim("k"));
        book.forget_inflight("k");
        assert_eq!(book.panel("k"), PanelState::Missing);
        assert!(book.claim("k"), "IPC 拒绝不缓存：下次可重试");
    }

    #[test]
    fn analysis_cache_is_bounded_and_rewrite_refreshes() {
        let mut book = AnalysisBook::default();
        for i in 0..ANALYSIS_CACHE_MAX {
            book.remember(format!("k{i}"), Some(DeckAnalysis::default()));
        }
        book.remember("k0".to_owned(), Some(DeckAnalysis::default()));
        book.remember("new".to_owned(), None);
        assert!(
            book.entries.contains_key("k0"),
            "重写过的 k0 成为最新，不被淘汰"
        );
        assert!(!book.entries.contains_key("k1"), "最旧的 k1 被淘汰");
        assert_eq!(book.entries.len(), ANALYSIS_CACHE_MAX);
        assert!(matches!(book.panel("k0"), PanelState::Ready(_)));
    }

    #[test]
    fn rows_are_newest_first_with_uppercase_klass() {
        // rendererDeckLib：列表按加入顺序倒序；职业 tile 取 data-klass 大写，缺职业按中立
        let decks = [
            saved("d1", "快攻猎", Some("HUNTER")),
            saved("d2", "奇迹贼", Some("rogue")),
            saved("d3", "无职业", None),
        ];
        let rows = display_rows(&decks);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["无职业", "奇迹贼", "快攻猎"]);
        let klasses: Vec<String> = rows
            .iter()
            .map(|r| klass_attr(r.klass.as_deref()))
            .collect();
        assert_eq!(klasses, ["NEUTRAL", "ROGUE", "HUNTER"]);
        assert_eq!(klass_attr(Some("")), "NEUTRAL");
    }

    #[test]
    fn row_key_changes_only_when_content_changes() {
        let a = DeckRow::of(&saved("d1", "快攻猎", Some("HUNTER")));
        let same = DeckRow::of(&saved("d1", "快攻猎", Some("HUNTER")));
        assert_eq!(a.fp, same.fp, "内容没变：同一键（不重建）");
        let renamed = DeckRow::of(&saved("d1", "慢速猎", Some("HUNTER")));
        assert_ne!(a.fp, renamed.fp);
        let tagged = SavedDeck {
            tags: vec!["天梯".to_owned()],
            ..saved("d1", "快攻猎", Some("HUNTER"))
        };
        assert_ne!(a.fp, DeckRow::of(&tagged).fp);
    }

    #[test]
    fn name_tip_folds_tags_and_notes_d2_30() {
        // D2-30 #2：标签 / 备注折进名称 tip
        let tags = ["天梯".to_owned(), "标准".to_owned()];
        assert_eq!(
            name_tip("快攻猎", &tags, "后手留寒冰箭"),
            "快攻猎\n天梯 · 标准\n后手留寒冰箭"
        );
        assert_eq!(name_tip("快攻猎", &[], ""), "快攻猎");
        assert_eq!(name_tip("快攻猎", &[], "备注"), "快攻猎\n备注");
    }

    #[test]
    fn tags_split_on_both_commas_and_drop_blanks() {
        assert_eq!(parse_tags("天梯, 标准，控制 ,, "), ["天梯", "标准", "控制"]);
        assert!(parse_tags("").is_empty());
    }

    #[test]
    fn edit_draft_round_trip_and_patch() {
        let row = DeckRow::of(&SavedDeck {
            id: "d1".to_owned(),
            name: "快攻猎".to_owned(),
            tags: vec!["天梯".to_owned(), "标准".to_owned()],
            notes: "n".to_owned(),
            ..SavedDeck::default()
        });
        let init = EditDraft::current(None, &row);
        assert_eq!(init.tags, "天梯, 标准");
        let edited = init.with(DraftField::Name, "  ".to_owned());
        assert_eq!(
            EditDraft::current(Some(&edited), &row),
            edited,
            "同一卡组的草稿回填"
        );
        let other = draft("d2", "别的");
        assert_eq!(
            EditDraft::current(Some(&other), &row).name,
            "快攻猎",
            "别的卡组的草稿不回填"
        );
        let (name, tags, notes) = edited
            .with(DraftField::Tags, "a，b".to_owned())
            .with(DraftField::Notes, "x".to_owned())
            .patch(&row.name);
        assert_eq!(name, "快攻猎", "名称清空时保留原名");
        assert_eq!(tags, ["a", "b"]);
        assert_eq!(notes, "x");
    }

    #[test]
    fn toggle_edit_keeps_draft_on_collapse_and_drops_foreign_draft() {
        let mut m = LibMemory {
            draft: Some(draft("d1", "x")),
            ..LibMemory::default()
        };
        m.toggle_edit("d1");
        assert_eq!(m.editing.as_deref(), Some("d1"));
        m.toggle_edit("d1");
        assert_eq!(m.editing, None);
        assert!(m.draft.is_some(), "收起时保留草稿");
        m.toggle_edit("d2");
        assert_eq!(m.editing.as_deref(), Some("d2"));
        assert!(m.draft.is_none(), "切到别的卡组编辑时丢掉旧草稿");
    }

    #[test]
    fn forget_deck_clears_its_edit_state() {
        let mut m = LibMemory {
            editing: Some("d1".to_owned()),
            draft: Some(draft("d1", "")),
            expanded: HashSet::from(["d1".to_owned(), "d2".to_owned()]),
            ..LibMemory::default()
        };
        m.forget_deck("d1");
        assert_eq!(m.editing, None);
        assert!(m.draft.is_none());
        assert!(!m.expanded.contains("d1"));
        assert!(m.expanded.contains("d2"));
    }

    #[test]
    fn error_keys_follow_host_codes() {
        assert_eq!(add_err_key(Some("badcode")), "decklib.err.badcode");
        assert_eq!(add_err_key(Some("limit")), "decklib.err");
        assert_eq!(save_current_err_key(Some("nodeck")), "decklib.err.nodeck");
        assert_eq!(save_current_err_key(None), "decklib.err");
        assert_eq!(
            import_err_key(Some("unavailable")),
            "deck.import.unavailable"
        );
        assert_eq!(import_err_key(Some("x")), "deck.import.err");
    }

    #[test]
    fn analysis_texts_match_ts_helpers() {
        let tr = tr_with(&[
            ("analysis.minion", "随从"),
            ("analysis.spell", "法术"),
            ("analysis.weapon", "武器"),
            ("rune.blood", "鲜血"),
            ("rune.frost", "冰霜"),
        ]);
        let types = DeckAnalysisTypes {
            minion: 14,
            spell: 12,
            weapon: 2,
            location: 0,
        };
        assert_eq!(type_breakdown(tr, &types), "随从 14 · 法术 12 · 武器 2");
        assert_eq!(type_breakdown(tr, &DeckAnalysisTypes::default()), "");
        let rarity = DeckAnalysisRarity {
            common: 10,
            rare: 10,
            epic: 4,
            legendary: 4,
        };
        assert_eq!(
            rarity_sub(tr, &rarity),
            "analysis.rarity.common 10 · analysis.rarity.rare 10 · analysis.rarity.epic 4"
        );
        assert_eq!(rune_chips(tr, &DeckRunes::default()), None);
        let (chips, tip) = rune_chips(
            tr,
            &DeckRunes {
                blood: 2,
                frost: 1,
                unholy: 0,
            },
        )
        .expect("有符文");
        assert_eq!(
            chips,
            vec![
                ("blood", "鲜血".to_owned()),
                ("blood", "鲜血".to_owned()),
                ("frost", "冰霜".to_owned()),
            ]
        );
        assert_eq!(tip, "鲜血 2 · 冰霜 1");
    }

    /// `rendererMetaDecks.test.ts` 的模板与样例。
    fn meta_tr() -> Tr {
        tr_with(&[
            (
                "metaDecks.note",
                "来源：Firestone（{rank} · {window}），{games} 场，胜率 {wr}%；未获授权、仅供个人使用",
            ),
            ("metaDecks.stats", "{games} 场 · 胜率 {wr}%"),
            ("metaDecks.updated", "数据更新于 {time}（{rank} · {window}）"),
            ("slice.legend-diamond", "传说–钻石"),
            ("slice.last-patch", "本补丁"),
            ("class.WARRIOR", "战士"),
            ("class.DRUID", "德鲁伊"),
        ])
    }

    fn meta_data() -> MetaDecksVM {
        MetaDecksVM {
            decks: vec![
                MetaDeckVM {
                    deck_code: "AAECAQcAAA==".to_owned(),
                    klass: "WARRIOR".to_owned(),
                    archetype_id: 984,
                    archetype_name: "dragon-warrior".to_owned(),
                    winrate: 59.56,
                    games: 17123,
                },
                MetaDeckVM {
                    deck_code: "AAECAZICAAA=".to_owned(),
                    klass: "DRUID".to_owned(),
                    archetype_id: 42204,
                    archetype_name: String::new(),
                    winrate: 58.01,
                    games: 14817,
                },
            ],
            format: "standard".to_owned(),
            rank: "legend-diamond".to_owned(),
            time: "last-patch".to_owned(),
            updated_at: Some(1_789_819_200_000),
            fetched_at: 1_789_819_200_000,
            stale: false,
            source: "firestone".to_owned(),
        }
    }

    #[test]
    fn meta_filter_and_names() {
        let tr = meta_tr();
        let data = meta_data();
        assert_eq!(filter_meta_decks(&data.decks, "").len(), 2);
        assert_eq!(filter_meta_decks(&data.decks, "WARRIOR").len(), 1);
        assert!(filter_meta_decks(&data.decks, "MAGE").is_empty());
        assert_eq!(meta_row_name(tr, &data.decks[0]), "战士 · dragon-warrior");
        assert_eq!(
            meta_row_name(tr, &data.decks[1]),
            "德鲁伊 · 德鲁伊",
            "原型名缺省时用职业名"
        );
        assert_eq!(meta_deck_name(tr, &data.decks[1]), "德鲁伊");
        assert_eq!(
            meta_deck_stats_text(tr, &data.decks[0]),
            "17123 场 · 胜率 59.6%"
        );
    }

    #[test]
    fn meta_import_note_states_source_d11() {
        let tr = meta_tr();
        let data = meta_data();
        assert_eq!(
            meta_deck_import_note(tr, &data.decks[1], &data),
            "来源：Firestone（传说–钻石 · 本补丁），14817 场，胜率 58.0%；未获授权、仅供个人使用"
        );
        assert!(meta_deck_import_note(tr, &data.decks[0], &data).contains("17123 场，胜率 59.6%"));
    }

    #[test]
    fn meta_class_options_and_selection() {
        let data = meta_data();
        let options = meta_class_options(&data.decks);
        assert_eq!(options, ["DRUID", "WARRIOR"]);
        assert_eq!(meta_class_selected(&options, "DRUID"), "DRUID");
        assert_eq!(
            meta_class_selected(&options, "MAGE"),
            "",
            "不在选项里显示「全部」"
        );
    }

    #[test]
    fn meta_updated_line_and_slices() {
        let tr = meta_tr();
        let mut data = meta_data();
        assert_eq!(
            meta_updated_line(tr, "9/19 08:00", &data),
            "数据更新于 9/19 08:00（传说–钻石 · 本补丁）"
        );
        data.stale = true;
        assert!(meta_updated_line(tr, "t", &data).ends_with(" · metaDecks.stale"));
        assert_eq!(slice_label(tr, "odd-value"), "odd-value", "不认识的原样");
        assert_eq!(MetaFormat::of_value("wild"), MetaFormat::Wild);
        assert_eq!(MetaFormat::of_value("x"), MetaFormat::Standard);
        assert_eq!(MetaFormat::Wild.as_str(), "wild");
    }

    #[test]
    fn parse_float_prefix_matches_js_parse_float() {
        assert_eq!(parse_float_prefix("56px"), Some(56.0));
        assert_eq!(parse_float_prefix("  16"), Some(16.0));
        assert_eq!(parse_float_prefix("72.5px"), Some(72.5));
        assert_eq!(parse_float_prefix(".5em"), Some(0.5));
        assert_eq!(parse_float_prefix("-4"), Some(-4.0));
        assert_eq!(parse_float_prefix("1e2px"), Some(100.0));
        assert_eq!(parse_float_prefix("3e"), Some(3.0));
        assert_eq!(parse_float_prefix(""), None);
        assert_eq!(parse_float_prefix("px"), None);
        assert_eq!(parse_float_prefix("-"), None);
    }

    #[test]
    fn sticky_offset_follows_page_head_position_ir_e2_10() {
        // rendererDeckLib #decklib-nav：页头 sticky 避让 56+16=72；页头 relative（≤640 宽）只留 16
        assert_eq!(sticky_offset_px(Some("sticky"), "", ""), 72.0);
        assert_eq!(sticky_offset_px(Some("relative"), "56px", "16px"), 16.0);
        assert_eq!(sticky_offset_px(Some("sticky"), "60px", " 8px"), 68.0);
        assert_eq!(sticky_offset_px(Some("sticky"), "0", "0"), 72.0, "0 按缺省");
        assert_eq!(sticky_offset_px(None, "", ""), 72.0, "取不到页头");
    }

    #[test]
    fn focus_key_prefers_return_key() {
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(
            focus_key_of(s("decklib:more:d1"), s("x")),
            s("decklib:more:d1")
        );
        assert_eq!(
            focus_key_of(s(""), s("decklib:use:d1")),
            s("decklib:use:d1")
        );
        assert_eq!(focus_key_of(None, None), None);
    }
}
