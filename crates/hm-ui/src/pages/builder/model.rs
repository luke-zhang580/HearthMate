//! 组卡器的页内底账与纯函数（原生 `cargo test` 可跑，不碰 JS）。
//!
//! 草稿、版本号、搜索来源与查询序号、结果语言及控件值
//! 统一保存在 BuilderMemory，
//! 改草稿、写提示和作废卡组码的操作
//! 收成它的方法，页面（`builder.rs`）只负责发 IPC、刷新信号、碰 DOM。
//!
//! **规则一律调 `hm_contract::deck_rules`**（加牌 / 减牌 / 份数上限 / 规则检查 / 编码拦截 / 载入建行与
//! 排序、起查门槛、标准过期判定与曲线），这里只负责提示选择与状态迁移。

use std::cmp::Ordering;
use std::sync::Arc;

use hm_contract::deck_rules::{
    add_one, cap_for, draft_from_decoded, draft_problems_for_format, draft_total, encode_gate,
    is_builder_class, old_god_limit_exceeded, remove_one, same_deck_card, search_query_ready,
    sideboard_can_add, sideboard_copy_issue, sideboard_group_issue, sideboard_kind,
    zilliax_complete, zilliax_module, AddVerdict, DraftCard, DraftProblem, SideboardIssue,
    BEATRIX_DBF, BUILDER_CLASSES, BUILDER_FORMAT_STANDARD, BUILDER_FORMAT_WILD, DECK_MAX_SIZE,
    ETC_DBF, KING_DBF, ZILLIAX_DBF, ZILLIAX_MODULES,
};
use hm_contract::ipc::{DeckSideboardCard, DecodeDeckReply, IpcErrorCode, SearchCardsReply};
use hm_contract::types::{CardDetailVM, CardLiteVM};

use crate::app::MainState;
use crate::i18n::I18n;
use crate::pages::to_fixed;

/* ───────────────────────── `#builder-msg` 三态 ───────────────────────── */

/// builder-msg 的成功、失败、警告与普通色档。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tone {
    /// 无状态类（`form-msg`），不带图标
    #[default]
    Neutral,
    Ok,
    Warn,
    Err,
}

impl Tone {
    /// 提示 class，区分成功与失败。
    pub(super) fn class(self) -> &'static str {
        match self {
            Self::Neutral => "form-msg",
            Self::Ok => "form-msg ok",
            Self::Warn => "form-msg warn",
            Self::Err => "form-msg err",
        }
    }

    /// 文字前的 16px 状态图标（`mkIcon(i-ok-f | i-warn-f | i-err-f)`）；无色档不带。
    pub(super) fn icon(self) -> Option<&'static str> {
        match self {
            Self::Neutral => None,
            Self::Ok => Some("i-ok-f"),
            Self::Warn => Some("i-warn-f"),
            Self::Err => Some("i-err-f"),
        }
    }
}

/// `#builder-msg` 的内容：空文案时整条清空（连图标）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Msg {
    pub(super) text: String,
    pub(super) tone: Tone,
}

/* ───────────────────────── 搜索结果区 ───────────────────────── */

/// `#builder-results` 的三种样子。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Results {
    /// 空（没搜过 / 不满足起查门槛 / 无结果 / 失败）
    #[default]
    Idle,
    /// 请求在途：3 条骨架行 + `aria-busy="true"`
    Loading,
    /// 已滤除没有 dbfId 的结果行。
    Rows(Arc<Vec<DraftCard>>),
}

impl Results {
    /// 结果区是否已有子节点；首次查询只在空区启动。
    pub(super) fn has_children(&self) -> bool {
        match self {
            Self::Idle => false,
            Self::Loading => true,
            Self::Rows(rows) => !rows.is_empty(),
        }
    }
}

/* ───────────────────────── IPC 入参 ───────────────────────── */

/// search-cards 查询对象，按声明顺序序列化查询与筛选键。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SearchQuery {
    pub(super) sideboard_owner: Option<i64>,
    pub(super) query: String,
    pub(super) card_class: String,
    pub(super) rarity: String,
    pub(super) card_type: String,
    pub(super) cost: String,
    pub(super) format: i64,
}

impl SearchQuery {
    pub(super) fn args(self) -> serde_json::Value {
        let mut args = serde_json::json!({"query": {
            "query": self.query, "cardClass": self.card_class, "rarity": self.rarity,
            "type": self.card_type, "cost": self.cost, "format": self.format,
        }});
        if let Some(owner) = self.sideboard_owner {
            args["query"]["sideboardOwner"] = owner.into();
        }
        args
    }
}

/// `encode-deck` 的载荷：`cards` 是 `[dbfId, count][]`（元组序列化成二元数组）。
#[derive(Debug)]
pub(super) struct EncodePayload {
    pub(super) format: i64,
    pub(super) heroes: Vec<i64>,
    pub(super) cards: Vec<(i64, i64)>,
    pub(super) sideboards: Vec<DeckSideboardCard>,
}

impl EncodePayload {
    /// 复用桥的 JSON 树入口，避免为备牌数组和外层参数再生成专用序列化器。
    pub(super) fn args(&self) -> serde_json::Value {
        use serde_json::{Map, Value};
        let mut payload = Map::new();
        payload.insert("format".into(), self.format.into());
        payload.insert(
            "heroes".into(),
            Value::Array(self.heroes.iter().copied().map(Value::from).collect()),
        );
        payload.insert(
            "cards".into(),
            Value::Array(
                self.cards
                    .iter()
                    .map(|&(id, count)| Value::Array(vec![id.into(), count.into()]))
                    .collect(),
            ),
        );
        if !self.sideboards.is_empty() {
            payload.insert(
                "sideboards".into(),
                Value::Array(
                    self.sideboards
                        .iter()
                        .map(|s| {
                            let mut row = Map::new();
                            row.insert("card".into(), s.card.into());
                            row.insert("owner".into(), s.owner.into());
                            row.insert("count".into(), s.count.into());
                            Value::Object(row)
                        })
                        .collect(),
                ),
            );
        }
        let mut args = Map::new();
        args.insert("payload".into(), Value::Object(payload));
        Value::Object(args)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Operation {
    seq: u64,
    rev: u64,
}

/// 首个 await 前捕获的完整草稿，后续查询、编码、命名和反馈只使用这一份。
#[derive(Debug)]
pub(super) struct EncodeRequest {
    pub(super) operation: Operation,
    pub(super) hero: String,
    pub(super) name: String,
    pub(super) payload: EncodePayload,
    pub(super) problems: Vec<DraftProblem>,
}

/* ───────────────────────── 页内底账 ───────────────────────── */

/// 千变机甲候选的卡面缓存；候选资格来自明确规则，related 只提供卡名与当前数值。
#[derive(Debug, Default)]
pub(super) struct ModuleCatalog {
    pub(super) cards: Vec<CardLiteVM>,
    pub(super) loading: bool,
    pub(super) failed: bool,
    source: String,
    seq: u64,
}

/// 全部页内状态，切走再切回保留。
#[derive(Debug)]
pub(super) struct BuilderMemory {
    /// 草稿（行序：加牌追加到末尾，载入卡组码时按「费用 → 卡名」排）
    pub(super) draft: Vec<DraftCard>,
    /// 草稿版本：草稿 / 职业 / 格式一变就加一
    pub(super) draft_rev: u64,
    op_seq: u64,
    pub(super) heroes: Vec<i64>,
    pub(super) sideboards: Vec<DeckSideboardCard>,
    pub(super) sideboard_details: Vec<DraftCard>,
    pub(super) editing_sideboard: Option<i64>,
    pub(super) modules: ModuleCatalog,
    facts_source: String,
    facts_seq: u64,
    pub(super) facts_loading: bool,
    pub(super) facts_failed: bool,
    loaded_hero: String,
    loaded_format: i64,
    pub(super) read_only: bool,
    /// 已编码卡组码对应的草稿版本，None 表示没有可复用版本。
    pub(super) code_rev: Option<u64>,
    /// `#builder-code` 的值
    pub(super) code: String,
    /// `#builder-msg`
    pub(super) msg: Msg,
    /// 当前提示是不是搜索自己写的：只有这类会被下一次搜索清掉
    pub(super) msg_from_search: bool,
    /// `#builder-results`
    pub(super) results: Results,
    /// 当前结果是按哪个「界面语言 | 卡库语言」画的
    pub(super) results_lang_key: String,
    /// 搜索序号：乱序旧回包作废
    pub(super) search_seq: u64,
    /// 卡池首查已经跑过
    pub(super) primed: bool,
    /// `#builder-hero`（首次挂载前为空串）
    pub(super) hero: String,
    /// builder-format 使用 Number(value) || 2 的数值转换语义。
    pub(super) format: i64,
    /// `#builder-type`
    pub(super) card_type: String,
    /// `#builder-rarity`
    pub(super) rarity: String,
    /// `#builder-cost`
    pub(super) cost: String,
    /// `#builder-search` 的原文（未 trim）
    pub(super) query: String,
    /// `#builder-load-code` 的原文（未 trim）
    pub(super) load_code: String,
}

impl Default for BuilderMemory {
    fn default() -> Self {
        Self {
            draft: Vec::new(),
            draft_rev: 0,
            op_seq: 0,
            heroes: Vec::new(),
            sideboards: Vec::new(),
            sideboard_details: Vec::new(),
            editing_sideboard: None,
            modules: ModuleCatalog::default(),
            facts_source: String::new(),
            facts_seq: 0,
            facts_loading: false,
            facts_failed: false,
            loaded_hero: String::new(),
            loaded_format: BUILDER_FORMAT_STANDARD,
            read_only: false,
            code_rev: None,
            code: String::new(),
            msg: Msg::default(),
            msg_from_search: false,
            results: Results::Idle,
            results_lang_key: String::new(),
            search_seq: 0,
            primed: false,
            hero: String::new(),
            format: BUILDER_FORMAT_STANDARD,
            card_type: String::new(),
            rarity: String::new(),
            cost: String::new(),
            query: String::new(),
            load_code: String::new(),
        }
    }
}

impl BuilderMemory {
    pub(super) fn adopt_facts(&mut self, source: String) {
        self.facts_seq = self.facts_seq.wrapping_add(1);
        self.facts_source = source;
        self.facts_loading = false;
        self.facts_failed = false;
    }

    /// 卡库换版只刷新卡面/规则事实，保留用户份数、备牌分组与已生成的码。
    pub(super) fn begin_facts(&mut self, source: String, retry: bool) -> Option<(u64, Vec<i64>)> {
        if self.facts_source == source && (!retry || self.facts_loading) {
            return None;
        }
        let first_source = self.facts_source.is_empty();
        self.adopt_facts(source);
        if first_source || self.draft.is_empty() {
            return None;
        }
        let mut ids: Vec<i64> = self
            .draft
            .iter()
            .map(|c| c.dbf_id)
            .chain(self.sideboards.iter().map(|s| s.card))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        for card in self
            .draft
            .iter_mut()
            .chain(self.sideboard_details.iter_mut())
        {
            card.construction = None;
            card.rune_cost = None;
            card.deck_eligible = None;
            card.standard_legal = None;
        }
        self.facts_loading = true;
        Some((self.facts_seq, ids))
    }

    pub(super) fn complete_facts(&mut self, seq: u64, reply: Option<SearchCardsReply>) -> bool {
        if seq != self.facts_seq {
            return false;
        }
        self.facts_loading = false;
        let Some(reply) = reply else {
            self.facts_failed = true;
            return true;
        };
        let cards: Vec<_> = reply
            .cards
            .iter()
            .filter_map(DraftCard::from_search_row)
            .collect();
        for current in &mut self.draft {
            if let Some(card) = cards.iter().find(|c| c.dbf_id == current.dbf_id) {
                let count = current.count;
                *current = card.clone();
                current.count = count;
            }
        }
        for card in cards
            .into_iter()
            .filter(|c| self.sideboards.iter().any(|s| s.card == c.dbf_id))
        {
            if let Some(current) = self
                .sideboard_details
                .iter_mut()
                .find(|c| c.dbf_id == card.dbf_id)
            {
                *current = card;
            } else {
                self.sideboard_details.push(card);
            }
        }
        self.refresh_module_cost();
        true
    }

    pub(super) fn begin_operation(&mut self) -> Operation {
        self.op_seq = self.op_seq.wrapping_add(1);
        self.operation()
    }

    pub(super) fn operation(&self) -> Operation {
        Operation {
            seq: self.op_seq,
            rev: self.draft_rev,
        }
    }

    pub(super) fn is_current(&self, op: Operation) -> bool {
        self.operation() == op
    }

    pub(super) fn begin_encode(&mut self, i18n: &I18n) -> Option<EncodeRequest> {
        let operation = self.begin_operation();
        let problems = self.encode_gate_check(i18n)?;
        Some(EncodeRequest {
            operation,
            hero: self.hero.clone(),
            name: save_name(i18n, &self.hero),
            payload: EncodePayload {
                format: self.format,
                heroes: if self.hero == self.loaded_hero {
                    self.heroes.clone()
                } else {
                    Vec::new()
                },
                cards: self.encode_cards().1,
                sideboards: self.sideboards.clone(),
            },
            problems,
        })
    }

    pub(super) fn editing_problem(&self) -> Option<&'static str> {
        if self.read_only {
            Some("builder.readOnlyFormat")
        } else if self.sideboards.iter().any(|s| {
            !self
                .draft
                .iter()
                .any(|c| c.dbf_id == s.owner && c.count > 0)
                || (s.owner != ZILLIAX_DBF
                    && self
                        .draft
                        .iter()
                        .find(|c| c.dbf_id == s.owner)
                        .is_none_or(|c| sideboard_kind(c).is_none())
                    && (self.hero != self.loaded_hero || self.format != self.loaded_format))
        }) {
            Some("builder.sideboardConflict")
        } else {
            None
        }
    }

    /* ── 提示条 ── */

    /// 写提示；文案为空时同时清除搜索来源标记。
    pub(super) fn set_msg(&mut self, text: String, tone: Tone, from_search: bool) {
        self.msg_from_search = from_search && !text.is_empty();
        self.msg = Msg { text, tone };
    }

    /// 清空提示及其来源标记。
    pub(super) fn clear_msg(&mut self) {
        self.set_msg(String::new(), Tone::Neutral, false);
    }

    /// 只清搜索自己写的提示，保留草稿类提示。
    pub(super) fn clear_search_msg(&mut self) {
        if self.msg_from_search {
            self.clear_msg();
        }
    }

    /* ── 草稿 ── */

    /// 增加草稿版本并清空已编码卡组码。
    pub(super) fn invalidate_code(&mut self) {
        self.draft_rev = self.draft_rev.wrapping_add(1);
        self.code.clear();
    }

    /// 草稿总张数。
    pub(super) fn total(&self) -> i64 {
        draft_total(&self.draft)
    }

    /// 草稿问题（职业取 `#builder-hero`）。
    pub(super) fn problems(&self) -> Vec<DraftProblem> {
        let mut problems = draft_problems_for_format(&self.draft, &self.hero, self.format);
        if self.read_only {
            problems.retain(|&problem| problem != DraftProblem::OldGodLimit);
        } else if matches!(self.format, BUILDER_FORMAT_STANDARD | BUILDER_FORMAT_WILD)
            && !problems.contains(&DraftProblem::OldGodLimit)
            && old_god_limit_exceeded(&self.draft, &self.sideboards)
        {
            problems.push(DraftProblem::OldGodLimit);
        }
        if self.has_zilliax() && !zilliax_complete(&self.sideboards) {
            problems.push(DraftProblem::SideboardIncomplete);
        }
        if self.draft.iter().any(|c| {
            matches!(c.dbf_id, ETC_DBF | KING_DBF | BEATRIX_DBF)
                && self
                    .sideboard_issue(c.dbf_id)
                    .is_some_and(|issue| issue != SideboardIssue::OldGodLimit)
        }) {
            problems.push(DraftProblem::SideboardIncomplete);
        }
        problems
    }

    pub(super) fn sideboard_issue(&self, owner: i64) -> Option<SideboardIssue> {
        sideboard_group_issue(
            &self.draft,
            &self.sideboards,
            &self.sideboard_details,
            owner,
            &self.hero,
            self.format,
        )
        .filter(|&issue| !self.read_only || issue != SideboardIssue::OldGodLimit)
    }

    pub(super) fn sideboard_add_issue(
        &self,
        owner: i64,
        card: &DraftCard,
    ) -> Option<SideboardIssue> {
        sideboard_can_add(
            &self.draft,
            &self.sideboards,
            &self.sideboard_details,
            owner,
            card,
            &self.hero,
            self.format,
        )
        .err()
    }

    pub(super) fn add_sideboard_card(
        &mut self,
        owner: i64,
        card: &DraftCard,
        move_main: bool,
        i18n: &I18n,
    ) -> bool {
        if self.read_only {
            return false;
        }
        if let Some(issue) = self.sideboard_add_issue(owner, card) {
            if issue != SideboardIssue::MoveMain || !move_main {
                self.set_msg(i18n.text(issue.i18n_key()), Tone::Warn, false);
                return false;
            }
            self.draft.retain(|c| !same_deck_card(c, card));
        }
        if let Some(row) = self
            .sideboards
            .iter_mut()
            .find(|r| r.owner == owner && r.card == card.dbf_id)
        {
            row.count += 1;
        } else {
            self.sideboards.push(DeckSideboardCard {
                card: card.dbf_id,
                owner,
                count: 1,
            });
        }
        if let Some(row) = self
            .sideboard_details
            .iter_mut()
            .find(|r| r.dbf_id == card.dbf_id)
        {
            *row = card.clone();
        } else {
            self.sideboard_details.push(card.clone());
        }
        self.invalidate_code();
        self.clear_msg();
        true
    }

    pub(super) fn remove_sideboard_one(&mut self, owner: i64, card: i64) -> bool {
        if self.read_only {
            return false;
        }
        let Some(row) = self
            .sideboards
            .iter_mut()
            .find(|r| r.owner == owner && r.card == card)
        else {
            return false;
        };
        row.count -= 1;
        self.sideboards.retain(|r| r.count > 0);
        self.invalidate_code();
        self.clear_msg();
        true
    }

    pub(super) fn select_sideboard(&mut self, owner: Option<i64>) {
        self.editing_sideboard = owner;
        self.search_seq = self.search_seq.wrapping_add(1);
        self.results = Results::Idle;
        self.query.clear();
        self.card_type.clear();
        self.cost.clear();
        self.rarity.clear();
        self.clear_msg();
    }

    pub(super) fn has_zilliax(&self) -> bool {
        self.draft
            .iter()
            .any(|c| c.dbf_id == ZILLIAX_DBF && c.count > 0)
    }

    pub(super) fn begin_modules(&mut self, source: String, retry: bool) -> Option<u64> {
        if !self.has_zilliax()
            || (!retry
                && self.modules.source == source
                && (self.modules.loading || self.modules.failed || !self.modules.cards.is_empty()))
        {
            return None;
        }
        self.modules.seq = self.modules.seq.wrapping_add(1);
        self.modules.source = source;
        self.modules.loading = true;
        self.modules.failed = false;
        self.modules.cards.clear();
        Some(self.modules.seq)
    }

    pub(super) fn complete_modules(&mut self, seq: u64, detail: Option<CardDetailVM>) -> bool {
        if seq != self.modules.seq {
            return false;
        }
        self.modules.loading = false;
        let related = detail.map_or_else(Vec::new, |d| d.related);
        self.modules.cards = ZILLIAX_MODULES
            .iter()
            .filter_map(|module| {
                related
                    .iter()
                    .find(|c| c.card_id == module.card_id)
                    .cloned()
            })
            .collect();
        self.modules.failed = self.modules.cards.len() != ZILLIAX_MODULES.len();
        self.refresh_module_cost();
        true
    }

    pub(super) fn module_card(&self, dbf: i64) -> Option<&CardLiteVM> {
        let module = zilliax_module(dbf)?;
        self.modules
            .cards
            .iter()
            .find(|c| c.card_id == module.card_id)
    }

    /// 按实际已选模块汇总；未选齐时也可预览，不把未知卡面当零身材。
    pub(super) fn module_stats(&self) -> Option<(i64, i64, i64)> {
        self.sideboards
            .iter()
            .filter(|s| s.owner == ZILLIAX_DBF)
            .try_fold((0_i64, 0_i64, 0_i64), |(cost, atk, hp), s| {
                let c = self.module_card(s.card)?;
                Some((
                    cost + c.cost * s.count,
                    atk + c.attack? * s.count,
                    hp + c.health? * s.count,
                ))
            })
    }

    fn refresh_module_cost(&mut self) {
        if let Some((cost, _, _)) = self.module_stats() {
            for card in self.draft.iter_mut().filter(|c| c.dbf_id == ZILLIAX_DBF) {
                card.cost = cost;
            }
        }
    }

    pub(super) fn toggle_module(&mut self, dbf: i64) -> bool {
        if self.read_only || !self.has_zilliax() {
            return false;
        }
        let Some(module) = zilliax_module(dbf) else {
            return false;
        };
        let selected = self
            .sideboards
            .iter()
            .any(|s| s.owner == ZILLIAX_DBF && s.card == dbf);
        if selected {
            self.sideboards
                .retain(|s| s.owner != ZILLIAX_DBF || s.card != dbf);
        } else {
            if self.module_card(dbf).is_none() {
                return false;
            }
            if !module.cosmetic
                && self
                    .sideboards
                    .iter()
                    .filter(|s| {
                        s.owner == ZILLIAX_DBF
                            && zilliax_module(s.card).is_some_and(|m| !m.cosmetic)
                    })
                    .count()
                    >= 2
            {
                return false;
            }
            if module.cosmetic {
                self.sideboards.retain(|s| {
                    s.owner != ZILLIAX_DBF || !zilliax_module(s.card).is_some_and(|m| m.cosmetic)
                });
            }
            self.sideboards.push(DeckSideboardCard {
                card: dbf,
                owner: ZILLIAX_DBF,
                count: 1,
            });
        }
        self.refresh_module_cost();
        self.invalidate_code();
        self.clear_msg();
        true
    }

    pub(super) fn remove_sideboard(&mut self, owner: i64, card: Option<i64>) -> bool {
        if self.read_only {
            return false;
        }
        let before = self.sideboards.len();
        self.sideboards
            .retain(|s| s.owner != owner || card.is_some_and(|id| id != s.card));
        if self.sideboards.len() == before {
            return false;
        }
        self.refresh_module_cost();
        self.invalidate_code();
        self.clear_msg();
        true
    }

    /// 仅职业冲突时写警告提示。
    pub(super) fn apply_status(&mut self, i18n: &I18n) {
        if let Some(key) = self.editing_problem() {
            self.set_msg(i18n.text(key), Tone::Warn, false);
            return;
        }
        if self.problems().contains(&DraftProblem::ClassConflict) {
            self.set_msg(i18n.text("builder.classConflict"), Tone::Warn, false);
        }
    }

    /// 点击搜索行：拒绝时写错误且不改草稿；添加后作废卡组码、清提示并检查职业冲突。
    pub(super) fn add_card(&mut self, card: &DraftCard, i18n: &I18n) -> AddVerdict {
        if self.read_only {
            self.apply_status(i18n);
            return AddVerdict::Full;
        }
        if let Some(issue) = sideboard_copy_issue(
            &self.draft,
            &self.sideboards,
            &self.sideboard_details,
            card,
            None,
        ) {
            self.set_msg(i18n.text(issue.i18n_key()), Tone::Err, false);
            return if issue == SideboardIssue::OldGodLimit {
                AddVerdict::OldGodLimit
            } else {
                AddVerdict::Copies
            };
        }
        let verdict = add_one(&mut self.draft, card);
        match verdict.i18n_key() {
            // `builder.full` 带 {cap}；`builder.copiesCap` 没有占位，填了也不变
            Some(key) => self.set_msg(
                i18n.format(key, &[("cap", DECK_MAX_SIZE.to_string().as_str())]),
                Tone::Err,
                false,
            ),
            None => {
                self.invalidate_code();
                self.clear_msg();
                self.apply_status(i18n);
            }
        }
        verdict
    }

    /// 草稿行「−」：减一张（减到 0 删行）并作废卡组码及旧反馈；草稿里没有这张时什么都不动。
    pub(super) fn remove_card(&mut self, dbf_id: i64) -> bool {
        if self.read_only {
            return false;
        }
        let removed = remove_one(&mut self.draft, dbf_id);
        if removed {
            if self.editing_sideboard == Some(dbf_id)
                && !self.draft.iter().any(|c| c.dbf_id == dbf_id)
            {
                self.select_sideboard(None);
            }
            self.invalidate_code();
            self.clear_msg();
        }
        removed
    }

    /// 「清空草稿」。
    pub(super) fn clear_draft(&mut self, i18n: &I18n) {
        self.adopt_facts(self.facts_source.clone());
        self.draft.clear();
        self.heroes.clear();
        self.sideboards.clear();
        self.sideboard_details.clear();
        self.editing_sideboard = None;
        self.loaded_hero.clear();
        self.read_only = false;
        if ![BUILDER_FORMAT_STANDARD, BUILDER_FORMAT_WILD].contains(&self.format) {
            self.format = BUILDER_FORMAT_STANDARD;
        }
        self.invalidate_code();
        self.set_msg(i18n.text("builder.cleared"), Tone::Ok, false);
    }

    /* ── 搜索 ── */

    /// 搜索开跑：序号先加一（不满足门槛时也加，在途的旧回包随之作废）。不满足起查门槛时清空结果区、
    /// 撤掉搜索提示并返回 `None`；否则铺骨架、撤掉上一轮的搜索提示、记下语言键，返回序号与查询。
    pub(super) fn begin_search(&mut self, lang_key: String) -> Option<(u64, SearchQuery)> {
        self.search_seq = self.search_seq.wrapping_add(1);
        let query = self.query.trim().to_owned();
        if !search_query_ready(&query, &self.hero) {
            self.results = Results::Idle;
            self.clear_search_msg();
            return None;
        }
        self.results = Results::Loading;
        self.clear_search_msg();
        self.results_lang_key = lang_key;
        Some((
            self.search_seq,
            SearchQuery {
                sideboard_owner: self.editing_sideboard,
                query,
                card_class: self.hero.clone(),
                rarity: self.rarity.clone(),
                card_type: self.card_type.clone(),
                cost: self.cost.clone(),
                format: self.format,
            },
        ))
    }

    /// 搜索回包（`None` = IPC 失败）。序号过期返回 `false`、什么都不动——乱序旧回包不得清掉新查询的提示。
    pub(super) fn finish_search(
        &mut self,
        seq: u64,
        reply: Option<SearchCardsReply>,
        i18n: &I18n,
    ) -> bool {
        if seq != self.search_seq {
            return false;
        }
        let Some(reply) = reply else {
            self.results = Results::Idle;
            self.set_msg(i18n.text("builder.searchFailed"), Tone::Err, true);
            return true;
        };
        self.clear_search_msg();
        if reply.cards.is_empty() {
            self.results = Results::Idle;
            self.set_msg(i18n.text("builder.searchEmpty"), Tone::Neutral, true);
            return true;
        }
        // 截断与否由宿主说了算（`truncated`），不按条数猜
        if reply.truncated {
            self.set_msg(i18n.text("builder.searchTruncated"), Tone::Warn, true);
        }
        let rows: Vec<DraftCard> = reply
            .cards
            .iter()
            .filter_map(DraftCard::from_search_row)
            .collect();
        self.results = Results::Rows(Arc::new(rows));
        true
    }

    /// 结果区没有子节点时才触发首次查询。
    pub(super) fn prime_needed(&self) -> bool {
        !self.results.has_children()
    }

    /// 语言/卡库版本变化时，旧结果和在途查询都要重查。
    pub(super) fn refresh_needed(&self, lang_key: &str) -> bool {
        self.results.has_children() && self.results_lang_key != lang_key
    }

    /* ── 载入卡组码 ── */

    /// 载入前：取 trim 后的输入；空输入写 err 提示并返回 `None`（不发 IPC）。
    pub(super) fn begin_load(&mut self, i18n: &I18n) -> Option<String> {
        let text = self.load_code.trim().to_owned();
        if text.is_empty() {
            self.set_msg(i18n.text("builder.loadEmpty"), Tone::Err, false);
            return None;
        }
        Some(text)
    }

    /// 回包与原始输入同属一次载入；在途时编辑输入框不会改变可复制的原码。
    pub(super) fn complete_load(
        &mut self,
        op: Operation,
        input: &str,
        reply: Option<DecodeDeckReply>,
        i18n: &I18n,
        name_cmp: impl FnMut(&str, &str) -> Ordering,
    ) -> Option<i64> {
        if !self.is_current(op) {
            return None;
        }
        let result = self.apply_decoded(reply, i18n, name_cmp)?;
        if self.read_only {
            self.code = input.to_owned();
        }
        Some(result)
    }

    /// `decode-deck` 回包（`None` = IPC 失败）→ 新草稿：失败写 err 提示、既有草稿不动，返回 `None`；成功时
    /// 职业只在是组卡器职业时才改、格式原样保留，草稿按 `deck_rules::draft_from_decoded`
    /// 建行排序，作废卡组码、清空输入框，返回备牌总张数（结果提示在随后的搜索跑完再写，见 [`Self::loaded_msg`]）。
    pub(super) fn apply_decoded(
        &mut self,
        reply: Option<DecodeDeckReply>,
        i18n: &I18n,
        name_cmp: impl FnMut(&str, &str) -> Ordering,
    ) -> Option<i64> {
        let decoded = reply.filter(|r| r.ok).and_then(|r| {
            let cards = r.cards?;
            Some((
                cards,
                r.hero_class,
                r.format,
                r.sideboards,
                r.heroes,
                r.sideboard_cards,
            ))
        });
        let Some((cards, hero_class, format, sideboards, heroes, sideboard_cards)) = decoded else {
            self.set_msg(i18n.text("builder.loadFail"), Tone::Err, false);
            return None;
        };
        if let Some(klass) = hero_class.as_ref().filter(|k| is_builder_class(k)) {
            self.hero = klass.clone();
        }
        if let Some(format) = format {
            self.format = format;
        }
        self.draft = draft_from_decoded(&cards, name_cmp);
        self.invalidate_code();
        self.heroes = heroes.unwrap_or_default();
        self.sideboards = sideboards.unwrap_or_default();
        self.sideboard_details = sideboard_cards
            .unwrap_or_default()
            .iter()
            .map(DraftCard::from_decoded)
            .collect();
        self.editing_sideboard = None;
        self.refresh_module_cost();
        self.loaded_hero = self.hero.clone();
        self.loaded_format = self.format;
        self.read_only = ![BUILDER_FORMAT_WILD, BUILDER_FORMAT_STANDARD].contains(&self.format)
            || self.heroes.len() > 1
            || hero_class.as_deref().is_some_and(|k| !is_builder_class(k));
        if self.read_only {
            self.code = self.load_code.trim().to_owned();
            self.code_rev = Some(self.draft_rev);
        }
        self.load_code.clear();
        Some(self.sideboards.iter().map(|row| row.count).sum())
    }

    /// 载入完成：备牌已保留；支持的主人可编辑，不支持的格式明确只读。
    pub(super) fn loaded_msg(&mut self, sideboards: i64, i18n: &I18n) {
        if self.read_only {
            self.apply_status(i18n);
            return;
        }
        let n = self.total();
        if sideboards > 0 {
            let side = sideboards.to_string();
            self.set_msg(
                i18n.format_plural("builder.loadedWithSideboard", n, &[("side", side.as_str())]),
                Tone::Warn,
                false,
            );
        } else {
            self.set_msg(
                i18n.format_plural("builder.loaded", n, &[]),
                Tone::Ok,
                false,
            );
        }
    }

    /* ── 编码 / 保存 / 复制 ── */

    /// 编码前本地拦截（`deck_rules::encode_gate`）：拦下时写 err 提示返回 `None`，放行时返回草稿问题
    /// （编码成功后据此选「已生成」还是「已生成草稿码」）。
    pub(super) fn encode_gate_check(&mut self, i18n: &I18n) -> Option<Vec<DraftProblem>> {
        if let Some(key) = self.editing_problem() {
            self.set_msg(i18n.text(key), Tone::Warn, false);
            return None;
        }
        let problems = self.problems();
        if let Some(gate) = encode_gate(&problems) {
            // 只有 `builder.tooMany` 带 {cap}
            self.set_msg(
                i18n.format(
                    gate.i18n_key(),
                    &[("cap", DECK_MAX_SIZE.to_string().as_str())],
                ),
                Tone::Err,
                false,
            );
            return None;
        }
        Some(problems)
    }

    /// hero-dbf-for-class 没有可用英雄时的提示。
    pub(super) fn hero_failed(&mut self, error: &str, i18n: &I18n) {
        const NO_CLASS: &str = IpcErrorCode::NoClass.as_str();
        const CARDS_UNAVAILABLE: &str = IpcErrorCode::CardsUnavailable.as_str();
        let key = match error {
            NO_CLASS => "builder.needClass",
            CARDS_UNAVAILABLE => "builder.cardsUnavailable",
            _ => "builder.heroMissing",
        };
        self.set_msg(i18n.text(key), Tone::Err, false);
    }

    /// `encode-deck` 的牌表 `[dbfId, count][]` 与取牌时的草稿版本。
    pub(super) fn encode_cards(&self) -> (u64, Vec<(i64, i64)>) {
        let cards = self.draft.iter().map(|c| (c.dbf_id, c.count)).collect();
        (self.draft_rev, cards)
    }

    /// 编码成功：写 `#builder-code`、记下它对应的草稿版本；合法卡组 ok「已生成」，否则 warn「已生成草稿码」。
    pub(super) fn encoded(&mut self, code: String, rev: u64, legal: bool, i18n: &I18n) {
        if rev != self.draft_rev {
            return;
        }
        self.code = code;
        self.code_rev = Some(rev);
        if legal {
            self.set_msg(i18n.text("builder.encoded"), Tone::Ok, false);
        } else {
            self.validation_msg("builder.encodedDraft", i18n);
        }
    }

    /// 编码失败（IPC 拒绝与宿主编码失败同一提示）。
    pub(super) fn encode_failed(&mut self, i18n: &I18n) {
        self.set_msg(i18n.text("builder.encodeFail"), Tone::Err, false);
    }

    /// 只复用版本与当前草稿一致的已编码卡组码。
    pub(super) fn reusable_code(&self) -> Option<String> {
        (self.code_rev == Some(self.draft_rev) && !self.code.is_empty()).then(|| self.code.clone())
    }

    /// 存入卡组库的结果提示。
    pub(super) fn saved(&mut self, ok: bool, i18n: &I18n) {
        if ok {
            self.validation_msg("builder.saved", i18n);
        } else {
            self.set_msg(i18n.text("builder.saveFail"), Tone::Err, false);
        }
    }

    /// 复制卡组码的结果提示（与设置页复制同一组文案）。
    pub(super) fn copied(&mut self, ok: bool, i18n: &I18n) {
        if ok {
            self.validation_msg("settings.httpOverlay.copied", i18n);
        } else {
            self.set_msg(
                i18n.text("settings.httpOverlay.copyFailed"),
                Tone::Err,
                false,
            );
        }
    }

    fn validation_msg(&mut self, result: &str, i18n: &I18n) {
        self.set_msg(
            format!("{} {}", i18n.text(result), self.validation_hint(i18n)),
            Tone::Warn,
            false,
        );
    }

    /// 始终展示已知违规的具体原因；可编码草稿仍保留尚未验证的规则提示。
    pub(super) fn validation_hint(&self, i18n: &I18n) -> String {
        let problems = self.problems();
        let key = if let Some(key) = self.editing_problem() {
            key
        } else if problems.contains(&DraftProblem::NotCollectible) {
            "builder.notCollectible"
        } else if problems.contains(&DraftProblem::ClassConflict) {
            "builder.classConflict"
        } else if problems.contains(&DraftProblem::FormatConflict) {
            "builder.formatConflict"
        } else if problems.contains(&DraftProblem::CopiesExceeded) {
            "builder.copiesCap"
        } else if problems.contains(&DraftProblem::RuneConflict) {
            "builder.runeConflict"
        } else if problems.contains(&DraftProblem::SideboardIncomplete) {
            if self.has_zilliax() && !zilliax_complete(&self.sideboards) {
                "builder.sideboardIncomplete"
            } else {
                self.draft
                    .iter()
                    .filter(|c| matches!(c.dbf_id, ETC_DBF | KING_DBF | BEATRIX_DBF))
                    .filter_map(|c| self.sideboard_issue(c.dbf_id))
                    .find(|&issue| issue != SideboardIssue::OldGodLimit)
                    .map_or("builder.sideboardNotFull", SideboardIssue::i18n_key)
            }
        } else if problems.contains(&DraftProblem::Incomplete) {
            "builder.incompleteSize"
        } else if problems.contains(&DraftProblem::OldGodLimit) {
            return i18n.text("builder.oldGodLimit").to_owned();
        } else {
            "builder.uncheckedRules"
        };
        let hint = i18n.format(key, &[("cap", &cap_for(&self.draft).to_string())]);
        if problems.contains(&DraftProblem::OldGodLimit) {
            format!("{hint} {}", i18n.text("builder.oldGodLimit"))
        } else {
            hint
        }
    }
}

/* ───────────────────────── 小件纯函数 ───────────────────────── */

/// 搜索与草稿事实共用 `界面语言|卡库语言|快照版本`。
pub(super) fn lang_key(state: Option<&MainState>) -> String {
    match state {
        Some(s) => format!("{}|{}|{}", s.lang, s.cards_db.locale, s.cards_db.revision),
        None => "||0".to_owned(),
    }
}

/// 职业下拉初值：当前对局职业在组卡器白名单内时使用，
/// 选它，否则落到第一项（`<select>` 没有匹配项时选中首项）。
pub(super) fn default_hero(my_class: Option<&str>) -> String {
    my_class
        .filter(|k| is_builder_class(k))
        .unwrap_or(BUILDER_CLASSES[0])
        .to_owned()
}

/// 格式下拉转换保留 Number(value) || 2 的数值与假值规则。
pub(super) fn parse_format(value: &str) -> i64 {
    value
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|&n| n != 0)
        .unwrap_or(BUILDER_FORMAT_STANDARD)
}

/// 草稿栏 32px 环（r = 14，周长 2πr ≈ 88）的 `stroke-dasharray`。
pub(super) fn ring_dasharray(n: i64, cap: i64) -> String {
    let circ = 2.0 * std::f64::consts::PI * 14.0;
    let pct = if cap > 0 {
        (n as f64 / cap as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    format!("{} {}", to_fixed(circ * pct, 1), to_fixed(circ, 1))
}

/// 草稿齐了（`.builder-draft.is-full`）。
pub(super) fn ring_full(n: i64, cap: i64) -> bool {
    cap > 0 && n >= cap
}

/// 稀有度白名单，区分大小写。
const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];

/// gem 类：白名单值追加 r-小写稀有度。
pub(super) fn gem_class(rarity: Option<&str>) -> String {
    match rarity.filter(|r| RARITIES.contains(r)) {
        Some(r) => format!("gem r-{}", r.to_ascii_lowercase()),
        None => "gem".to_owned(),
    }
}

/// 草稿行名称：卡名与 ×份数之间保留一个空格。
pub(super) fn draft_row_text(name: &str, count: i64) -> String {
    format!("{name} ×{count}")
}

/// 存入卡组库的名称：优先职业译名，缺失时用组卡器标题。
pub(super) fn save_name(i18n: &I18n, hero: &str) -> String {
    let name = i18n.enum_text("class", Some(hero), "");
    if name.is_empty() {
        i18n.text("builder.title")
    } else {
        name
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
