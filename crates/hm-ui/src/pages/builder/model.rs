//! 组卡器的页内底账与纯函数（原生 `cargo test` 可跑，不碰 JS）。
//!
//! TS `appBuilder.ts` 的模块级状态（`builderCards` / `builderDraftRev` / `builderCodeRev` /
//! `builderMsgFromSearch` / `builderSearchSeq` / `builderResultsLangKey`）与下拉 / 输入框的当前值，
//! 在这里收成一份 [`BuilderMemory`]；TS 里散在各事件回调里的「改草稿 → 写提示 → 作废卡组码」序列
//! 收成它的方法，页面（`builder.rs`）只负责发 IPC、刷新信号、碰 DOM。
//!
//! **规则一律调 `hm_contract::deck_rules`**（加牌 / 减牌 / 份数上限 / 规则检查 / 编码拦截 / 载入建行与
//! 排序 / 起查门槛 / 标准过期判定 / 曲线），这里只做 TS 里本来就在 `appBuilder.ts` 的提示选择与状态迁移。

use std::cmp::Ordering;
use std::sync::Arc;

use hm_contract::deck_rules::{
    add_one, cap_for, draft_from_decoded, draft_problems_for_format, draft_total, encode_gate,
    is_builder_class, remove_one, same_deck_card, search_query_ready, sideboard_can_add,
    sideboard_copy_issue, sideboard_group_issue, sideboard_kind, zilliax_complete, zilliax_module,
    AddVerdict, DraftCard, DraftProblem, SideboardIssue, BEATRIX_DBF, BUILDER_CLASSES,
    BUILDER_FORMAT_STANDARD, BUILDER_FORMAT_WILD, DECK_MAX_SIZE, ETC_DBF, KING_DBF, ZILLIAX_DBF,
    ZILLIAX_MODULES,
};
use hm_contract::ipc::{DeckSideboardCard, DecodeDeckReply, SearchCardsReply};
use hm_contract::types::{CardDetailVM, CardLiteVM};

use crate::app::MainState;
use crate::i18n::I18n;
use crate::pages::to_fixed;

/* ───────────────────────── `#builder-msg` 三态 ───────────────────────── */

/// `#builder-msg` 的色档（TS `setBuilderMsg` 的 `'ok' | 'err' | 'warn' | ''`）。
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
    /// `msg.className`（§4.1：成功与失败永远不能长得一样）。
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
    /// 结果行（已滤掉没有 dbfId 的行，同 TS `if (!c.dbfId) continue`）
    Rows(Arc<Vec<DraftCard>>),
}

impl Results {
    /// 结果区有没有子节点（TS `results.childElementCount`，首查只在空着时跑）。
    pub(super) fn has_children(&self) -> bool {
        match self {
            Self::Idle => false,
            Self::Loading => true,
            Self::Rows(rows) => !rows.is_empty(),
        }
    }
}

/* ───────────────────────── IPC 入参（形状同 TS `IPC_ARG_NAMES`） ───────────────────────── */

/// `search-cards` 的查询对象（TS `searchCards({ query, cardClass, rarity, type, cost, format })`，键序相同）。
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

/// 组卡器的全部页内状态（TS 的模块级变量 + 各控件的当前值）。页面切走再切回照旧——与 TS 的 DOM 常驻同寿命。
#[derive(Debug)]
pub(super) struct BuilderMemory {
    /// 草稿（行序：加牌追加到末尾，载入卡组码时按「费用 → 卡名」排）
    pub(super) draft: Vec<DraftCard>,
    /// 草稿版本（TS `builderDraftRev`）：草稿 / 职业 / 格式一变就加一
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
    /// 现成卡组码对应的草稿版本（TS `builderCodeRev`，`-1` 记作 `None`）
    pub(super) code_rev: Option<u64>,
    /// `#builder-code` 的值
    pub(super) code: String,
    /// `#builder-msg`
    pub(super) msg: Msg,
    /// 当前提示是不是搜索自己写的（TS `builderMsgFromSearch`，UI-11）：只有这类会被下一次搜索清掉
    pub(super) msg_from_search: bool,
    /// `#builder-results`
    pub(super) results: Results,
    /// 当前结果是按哪个「界面语言 | 卡库语言」画的（TS `builderResultsLangKey`，IR-E-11）
    pub(super) results_lang_key: String,
    /// 搜索序号（TS `builderSearchSeq`）：乱序旧回包作废
    pub(super) search_seq: u64,
    /// 卡池首查已经跑过（TS `results.dataset.primed`，D2-21）
    pub(super) primed: bool,
    /// `#builder-hero`（首次挂载前为空串）
    pub(super) hero: String,
    /// `#builder-format`（TS `Number(value) || 2`）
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
        // 草稿与备牌的 id 小集合按升序唯一插入，与 sort_unstable + dedup 同序，不另链接整数排序。
        let mut ids = Vec::new();
        for id in self
            .draft
            .iter()
            .map(|c| c.dbf_id)
            .chain(self.sideboards.iter().map(|s| s.card))
        {
            if let Err(at) = ids.binary_search(&id) {
                ids.insert(at, id);
            }
        }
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

    /// TS `setBuilderMsg(text, tone, fromSearch)`：空文案时「来自搜索」一并清掉。
    pub(super) fn set_msg(&mut self, text: String, tone: Tone, from_search: bool) {
        self.msg_from_search = from_search && !text.is_empty();
        self.msg = Msg { text, tone };
    }

    /// TS `setBuilderMsg('')`。
    pub(super) fn clear_msg(&mut self) {
        self.set_msg(String::new(), Tone::Neutral, false);
    }

    /// TS `clearSearchMsg`：只清搜索自己写的提示（UI-11：草稿类提示不归搜索管）。
    pub(super) fn clear_search_msg(&mut self) {
        if self.msg_from_search {
            self.clear_msg();
        }
    }

    /* ── 草稿 ── */

    /// TS `invalidateBuilderCode`：草稿版本加一，`#builder-code` 清空。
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
        if self.has_zilliax() && !zilliax_complete(&self.sideboards) {
            problems.push(DraftProblem::SideboardIncomplete);
        }
        if self.draft.iter().any(|c| {
            matches!(c.dbf_id, ETC_DBF | KING_DBF | BEATRIX_DBF)
                && self.sideboard_issue(c.dbf_id).is_some()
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

    /// TS `applyBuilderStatus`：只在职业冲突时写一条 warn。
    pub(super) fn apply_status(&mut self, i18n: &I18n) {
        if let Some(key) = self.editing_problem() {
            self.set_msg(i18n.text(key), Tone::Warn, false);
            return;
        }
        if self.problems().contains(&DraftProblem::ClassConflict) {
            self.set_msg(i18n.text("builder.classConflict"), Tone::Warn, false);
        }
    }

    /// 点搜索结果行（TS 结果行 click）：拒绝时写 err 提示、草稿不动；加上时作废卡组码、清提示、查职业冲突。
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
            return AddVerdict::Copies;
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

    /* ── 搜索（TS `runBuilderSearch`） ── */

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

    /// 首查要不要跑（TS `primeBuilderSearch` 的 `!results.childElementCount`）。
    pub(super) fn prime_needed(&self) -> bool {
        !self.results.has_children()
    }

    /// 语言/卡库版本变化时，旧结果和在途查询都要重查。
    pub(super) fn refresh_needed(&self, lang_key: &str) -> bool {
        self.results.has_children() && self.results_lang_key != lang_key
    }

    /* ── 载入卡组码（TS `loadBuilderCode`） ── */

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

    /// `hero-dbf-for-class` 拿不到英雄时的提示（TS `heroDbfForBuilder` 的错误码）。
    pub(super) fn hero_failed(&mut self, error: &str, i18n: &I18n) {
        let key = match error {
            "no-class" => "builder.needClass",
            "cards-unavailable" => "builder.cardsUnavailable",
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

    /// 编码失败（IPC 拒绝与宿主编码失败同一提示，R-07）。
    pub(super) fn encode_failed(&mut self, i18n: &I18n) {
        self.set_msg(i18n.text("builder.encodeFail"), Tone::Err, false);
    }

    /// 复制时可直接用的现成码：只在它对应的正是当前草稿时（TS `builderCodeRev === builderDraftRev`）。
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
                    .find_map(|c| self.sideboard_issue(c.dbf_id))
                    .map_or("builder.sideboardNotFull", SideboardIssue::i18n_key)
            }
        } else if problems.contains(&DraftProblem::Incomplete) {
            "builder.incompleteSize"
        } else {
            "builder.uncheckedRules"
        };
        i18n.format(key, &[("cap", &cap_for(&self.draft).to_string())])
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

/// 职业下拉的初值（TS `fillSelect(sel, BUILDER_CLASSES, sel.value || myClass)`）：当前对局职业是组卡器职业就
/// 选它，否则落到第一项（`<select>` 没有匹配项时选中首项）。
pub(super) fn default_hero(my_class: Option<&str>) -> String {
    my_class
        .filter(|k| is_builder_class(k))
        .unwrap_or(BUILDER_CLASSES[0])
        .to_owned()
}

/// 格式下拉的值 → 格式（TS `Number(value) || 2`）。
pub(super) fn parse_format(value: &str) -> i64 {
    value
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|&n| n != 0)
        .unwrap_or(BUILDER_FORMAT_STANDARD)
}

/// 草稿栏 32px 环（r = 14，周长 2πr ≈ 88）的 `stroke-dasharray`（TS `syncBuilderRing`）。
pub(super) fn ring_dasharray(n: i64, cap: i64) -> String {
    let circ = 2.0 * std::f64::consts::PI * 14.0;
    let pct = if cap > 0 {
        (n as f64 / cap as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    format!("{} {}", to_fixed(circ * pct, 1), to_fixed(circ, 1))
}

/// 草稿齐了（`.builder-draft.is-full`，D1-15）。
pub(super) fn ring_full(n: i64, cap: i64) -> bool {
    cap > 0 && n >= cap
}

/// 稀有度白名单（TS `cardRow.ts` 的 `RARITY_CLASS`，大小写敏感）。
const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];

/// `.gem` 的 class（TS `gem${rarityClass(rarity)}`，IR2-E-19）：白名单内加 ` r-<小写>`。
pub(super) fn gem_class(rarity: Option<&str>) -> String {
    match rarity.filter(|r| RARITIES.contains(r)) {
        Some(r) => format!("gem r-{}", r.to_ascii_lowercase()),
        None => "gem".to_owned(),
    }
}

/// 草稿行 `.name` 的文本（TS `builderRowBody(row, cost, name, '×N')`：卡名与份数之间一个空格）。
pub(super) fn draft_row_text(name: &str, count: i64) -> String {
    format!("{name} ×{count}")
}

/// 「存入卡组库」的卡组名（TS `tEnum('class', klass) || t('builder.title')`）。
pub(super) fn save_name(i18n: &I18n, hero: &str) -> String {
    let name = i18n.enum_text("class", Some(hero), &i18n.text("misc.unknown"));
    if name.is_empty() {
        i18n.text("builder.title")
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::deck_rules::{draft_curve, DECK_STANDARD_SIZE};
    use hm_contract::ipc::{DeckSideboardCard, DecodedDeckCard, SearchCardRow};
    use serde_json::json;

    use super::*;

    /// 只给出用例要看值的几个键，其余回显键名（同 TS 用例的 I18N 代理：值直接用键名）。
    fn i18n(pairs: &[(&str, &str)]) -> I18n {
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        I18n::new("zh-CN".to_owned(), dict)
    }

    fn decoded(dbf_id: i64, count: i64, card_id: &str, name: &str, cost: i64) -> DecodedDeckCard {
        DecodedDeckCard {
            construction: None,
            card_type: None,
            rune_cost: None,
            deck_eligible: None,
            standard_legal: None,
            dbf_id,
            count,
            card_id: card_id.to_owned(),
            name: name.to_owned(),
            cost,
            rarity: None,
            card_class: None,
            classes: None,
        }
    }

    /// TS 用例的 `CARDS`：雪崩 3 费 ×2、寒冰箭 1 费 ×1（普通）。
    fn cards() -> Vec<DecodedDeckCard> {
        vec![
            decoded(2, 2, "EX1_002", "雪崩", 3),
            DecodedDeckCard {
                standard_legal: None,
                rarity: Some("COMMON".to_owned()),
                ..decoded(1, 1, "EX1_001", "寒冰箭", 1)
            },
        ]
    }

    fn reply_ok(cards: Vec<DecodedDeckCard>) -> DecodeDeckReply {
        DecodeDeckReply {
            ok: true,
            format: Some(2),
            cards: Some(cards),
            ..DecodeDeckReply::default()
        }
    }

    fn names(mem: &BuilderMemory) -> Vec<String> {
        mem.draft
            .iter()
            .map(|c| draft_row_text(&c.name, c.count))
            .collect()
    }

    fn hit(dbf_id: i64, card_id: &str, name: &str, cost: i64) -> SearchCardRow {
        SearchCardRow {
            standard_legal: None,
            card_id: card_id.to_owned(),
            name: name.to_owned(),
            cost,
            dbf_id: Some(dbf_id),
            ..SearchCardRow::default()
        }
    }

    fn hits(cards: Vec<SearchCardRow>, truncated: bool) -> SearchCardsReply {
        SearchCardsReply { cards, truncated }
    }

    fn card(dbf_id: i64, cost: i64, rarity: Option<&str>, klass: Option<&str>) -> DraftCard {
        DraftCard {
            construction: None,
            card_type: None,
            rune_cost: None,
            deck_eligible: None,
            standard_legal: None,
            card_id: format!("C{dbf_id}"),
            name: format!("卡{dbf_id}"),
            cost,
            dbf_id,
            count: 1,
            card_class: klass.map(str::to_owned),
            rarity: rarity.map(str::to_owned),
            classes: None,
        }
    }

    fn rows_len(mem: &BuilderMemory) -> usize {
        match &mem.results {
            Results::Rows(rows) => rows.len(),
            _ => 0,
        }
    }

    /// rendererBuilder.test.ts:113「载入卡组码：草稿按费用排序，职业与格式跟着卡组码走」
    #[test]
    fn load_sorts_by_cost_and_follows_hero_and_format() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            hero: "WARRIOR".to_owned(),
            load_code: "  AAECAf0E  ".to_owned(),
            code: "OLD".to_owned(),
            ..BuilderMemory::default()
        };
        mem.code_rev = Some(mem.draft_rev);
        assert_eq!(
            mem.begin_load(&tr).as_deref(),
            Some("AAECAf0E"),
            "入参先 trim"
        );
        let reply = DecodeDeckReply {
            format: Some(1),
            hero_class: Some("MAGE".to_owned()),
            heroes: Some(vec![637]),
            ..reply_ok(cards())
        };
        assert_eq!(
            mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b)),
            Some(0)
        );
        assert_eq!(names(&mem), ["寒冰箭 ×1", "雪崩 ×2"], "按费用升序");
        assert_eq!(mem.hero, "MAGE");
        assert_eq!(mem.format, 1);
        assert_eq!(mem.load_code, "", "载入成功后清空输入框");
        // 载入会让旧卡组码作废，否则复制按钮会把上一份码给出去
        assert_eq!(mem.code, "");
        assert_eq!(mem.reusable_code(), None);
        mem.loaded_msg(0, &tr);
        assert_eq!(mem.msg.text, "builder.loaded");
        assert_eq!(mem.msg.tone, Tone::Ok);
    }

    /// rendererBuilder.test.ts:142 的结构部分：同费卡按注入的卡名比较器排（ICU 期望顺序在 hm-core / 真机）
    #[test]
    fn load_uses_the_injected_name_order_for_equal_cost() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory::default();
        let same_cost = vec![
            decoded(5, 1, "X_005", "b", 3),
            decoded(1, 1, "X_001", "c", 3),
            decoded(2, 1, "X_002", "a", 3),
        ];
        mem.apply_decoded(Some(reply_ok(same_cost)), &tr, |a, b| b.cmp(a));
        assert_eq!(names(&mem), ["c ×1", "b ×1", "a ×1"], "反序比较器 → 反序");
    }

    /// rendererBuilder.test.ts:169「载入卡组码：卡库没明细时按 dbfId 降级建行，而不是整个拒绝」
    #[test]
    fn load_falls_back_to_dbf_rows() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory::default();
        let reply = reply_ok(vec![decoded(12345, 2, "", "", 0)]);
        assert_eq!(
            mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b)),
            Some(0)
        );
        assert_eq!(names(&mem), ["#12345 ×2"]);
        assert_eq!(mem.draft[0].card_id, "12345");
    }

    #[test]
    fn load_with_sideboard_counts_copies_not_entries() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory::default();
        let reply = DecodeDeckReply {
            sideboards: Some(vec![
                DeckSideboardCard {
                    card: 9,
                    owner: 1,
                    count: 2,
                },
                DeckSideboardCard {
                    card: 10,
                    owner: 1,
                    count: 1,
                },
            ]),
            ..reply_ok(cards())
        };
        let side = mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b));
        assert_eq!(side, Some(3));
        assert_eq!(mem.sideboards.len(), 2);
        assert_eq!(mem.total(), 3);
    }

    #[test]
    fn load_with_sideboard_reports_preservation_without_claiming_editability() {
        for (lang, dictionary) in [
            ("zh-CN", include_str!("../../../../../locales/zh-CN.json")),
            ("en-US", include_str!("../../../../../locales/en-US.json")),
        ] {
            let tr = I18n::new(lang.into(), serde_json::from_str(dictionary).unwrap());
            for known in [false, true] {
                for main_count in [1, 3] {
                    let mut owner =
                        decoded(if known { ETC_DBF } else { 1 }, 1, "OWNER", "Owner", 4);
                    if known {
                        owner.construction = Some(hm_contract::ipc::DeckConstructionCard {
                            sideboard: Some(hm_contract::ipc::SideboardRule {
                                max_sideboard_cards: 3,
                                ..Default::default()
                            }),
                            ..Default::default()
                        });
                    }
                    let sides = vec![DeckSideboardCard {
                        card: 9,
                        owner: owner.dbf_id,
                        count: 1,
                    }];
                    let mut main = vec![owner];
                    if main_count == 3 {
                        main.push(decoded(2, 2, "OTHER", "Other", 1));
                    }
                    let reply = DecodeDeckReply {
                        sideboards: Some(sides.clone()),
                        ..reply_ok(main)
                    };
                    let mut mem = BuilderMemory::default();
                    let side = mem
                        .apply_decoded(Some(reply.clone()), &tr, str::cmp)
                        .unwrap();
                    mem.loaded_msg(side, &tr);
                    let expected = if lang == "zh-CN" {
                        format!("已载入 {main_count} 张主牌，保留 1 张备牌。")
                    } else if main_count == 1 {
                        "Loaded 1 main-deck card; preserved sideboard cards: 1.".into()
                    } else {
                        "Loaded 3 main-deck cards; preserved sideboard cards: 1.".into()
                    };
                    assert_eq!(mem.msg.text, expected, "{lang}, known owner: {known}");
                    assert_eq!(mem.sideboards, sides);
                    assert_eq!(
                        sideboard_kind(
                            mem.draft
                                .iter()
                                .find(|c| c.dbf_id == sides[0].owner)
                                .unwrap()
                        )
                        .is_some(),
                        known
                    );

                    let side = mem
                        .apply_decoded(
                            Some(DecodeDeckReply {
                                format: Some(4),
                                ..reply
                            }),
                            &tr,
                            str::cmp,
                        )
                        .unwrap();
                    mem.loaded_msg(side, &tr);
                    assert!(mem.read_only);
                    assert_eq!(mem.msg.text, tr.text("builder.readOnlyFormat"));
                    assert_eq!(mem.sideboards, sides);
                }
            }
        }
    }

    /// rendererBuilder.test.ts:209「载入卡组码：空输入与解码失败都给错误提示，且不动既有草稿」
    #[test]
    fn load_empty_input_and_decode_failure_keep_the_draft() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory::default();
        mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
        assert_eq!(mem.draft.len(), 2);

        mem.load_code = "   ".to_owned();
        assert_eq!(mem.begin_load(&tr), None, "空输入不发 IPC");
        assert_eq!(mem.msg.text, "builder.loadEmpty");
        assert_eq!(mem.msg.tone, Tone::Err);
        assert_eq!(mem.draft.len(), 2, "既有草稿不得被清掉");

        let failed = DecodeDeckReply {
            ok: false,
            error: Some("deckstring: invalid base64".to_owned()),
            ..DecodeDeckReply::default()
        };
        assert_eq!(mem.apply_decoded(Some(failed), &tr, |a, b| a.cmp(b)), None);
        assert_eq!(mem.msg.text, "builder.loadFail");
        assert_eq!(mem.draft.len(), 2);

        // ok 但没有牌表、IPC 本身失败：同一提示
        let no_cards = DecodeDeckReply {
            ok: true,
            ..DecodeDeckReply::default()
        };
        assert_eq!(
            mem.apply_decoded(Some(no_cards), &tr, |a, b| a.cmp(b)),
            None
        );
        assert_eq!(mem.apply_decoded(None, &tr, |a, b| a.cmp(b)), None);
        assert_eq!(mem.msg.text, "builder.loadFail");
        assert_eq!(mem.draft.len(), 2);
    }

    /// 载入时职业只认组卡器职业；格式 0 / 缺省不动，经典等落到标准
    #[test]
    fn load_hero_and_format_guards() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            hero: "PRIEST".to_owned(),
            format: 1,
            ..BuilderMemory::default()
        };
        let reply = DecodeDeckReply {
            hero_class: Some("NEUTRAL".to_owned()),
            format: Some(0),
            ..reply_ok(cards())
        };
        mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b));
        assert_eq!(mem.hero, "PRIEST", "NEUTRAL 不是组卡器职业");
        assert_eq!(mem.format, 0, "未知格式原样保留");
        let reply = DecodeDeckReply {
            format: Some(3),
            ..reply_ok(cards())
        };
        mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b));
        assert_eq!(mem.format, 3);
        assert!(mem.read_only);
    }

    /// rendererBuilder.test.ts:248「组卡器搜索：在途出骨架 + aria-busy；新回包先清掉上一次的「无结果 / 已截断」；
    /// 乱序旧回包作废」的状态部分
    #[test]
    fn search_lifecycle_messages_and_stale_replies() {
        fn fire(mem: &mut BuilderMemory, q: &str) -> u64 {
            mem.query = q.to_owned();
            mem.begin_search("zh-CN|zhCN".to_owned())
                .map(|(seq, _)| seq)
                .expect("两个字即可起查")
        }
        let tr = i18n(&[]);
        let mut mem = BuilderMemory::default();

        // ① 在途骨架；回包为空 → 「无结果」
        let seq = fire(&mut mem, "火球");
        assert_eq!(mem.results, Results::Loading);
        assert!(mem.results.has_children(), "骨架行算子节点");
        assert!(mem.finish_search(seq, Some(hits(vec![], false)), &tr));
        assert_eq!(mem.results, Results::Idle);
        assert_eq!(mem.msg.text, "builder.searchEmpty");
        assert_eq!(mem.msg.tone, Tone::Neutral);

        // ② 有结果：过时的「无结果」必须清掉
        let seq = fire(&mut mem, "寒冰");
        mem.finish_search(
            seq,
            Some(hits(vec![hit(1, "CS2_024", "寒冰箭", 2)], false)),
            &tr,
        );
        assert_eq!(mem.msg.text, "", "上一轮的「无结果」残留了");
        assert_eq!(rows_len(&mem), 1);

        // ③ 宿主标了 truncated → 截断提示；再搜一次没截断 → 清掉；条数多但没截断 → 不提示
        let many: Vec<SearchCardRow> = (1..=80)
            .map(|i| hit(i, &format!("C{i}"), &format!("卡{i}"), 1))
            .collect();
        let seq = fire(&mut mem, "随从");
        mem.finish_search(seq, Some(hits(many[..3].to_vec(), true)), &tr);
        assert_eq!(mem.msg.text, "builder.searchTruncated", "只认 truncated");
        assert_eq!(mem.msg.tone, Tone::Warn);
        let seq = fire(&mut mem, "随从甲");
        mem.finish_search(seq, Some(hits(vec![hit(9, "X", "甲", 1)], false)), &tr);
        assert_eq!(mem.msg.text, "", "过时的「已截断」残留了");
        let seq = fire(&mut mem, "随从乙");
        mem.finish_search(seq, Some(hits(many, false)), &tr);
        assert_eq!(mem.msg.text, "", "没截断却提示了「已截断」");

        // ④ 乱序：先发的 A 后回包，不得覆盖 B 的结果与提示
        let a = fire(&mut mem, "甲甲");
        let b = fire(&mut mem, "乙乙");
        assert!(mem.finish_search(b, Some(hits(vec![hit(2, "B", "乙", 1)], false)), &tr));
        assert!(!mem.finish_search(a, Some(hits(vec![], false)), &tr));
        assert_eq!(rows_len(&mem), 1);
        assert_eq!(mem.msg.text, "", "乱序旧回包写进了「无结果」");

        // ⑤ 新搜索一开跑就撤掉上一轮的搜索提示
        let seq = fire(&mut mem, "随从");
        mem.finish_search(seq, Some(hits(vec![], false)), &tr);
        assert_eq!(mem.msg.text, "builder.searchEmpty");
        fire(&mut mem, "随从丙");
        assert_eq!(mem.results, Results::Loading);
        assert_eq!(mem.msg.text, "", "在途期间还挂着上一轮的「无结果」");

        // 失败：清空结果、err 提示（算搜索提示）
        let seq = fire(&mut mem, "失败");
        mem.finish_search(seq, None, &tr);
        assert_eq!(mem.results, Results::Idle);
        assert_eq!(mem.msg.text, "builder.searchFailed");
        assert_eq!(mem.msg.tone, Tone::Err);
        assert!(mem.msg_from_search);
    }

    /// rendererBuilder.test.ts:391「组卡器搜索：草稿类提示（如载入结果）不归搜索管，有结果的搜索回包不清它」
    #[test]
    fn draft_messages_survive_searches() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            hero: "MAGE".to_owned(),
            ..BuilderMemory::default()
        };
        mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
        mem.loaded_msg(0, &tr);
        let before = mem.msg.clone();
        mem.query = "寒冰".to_owned();
        let (seq, _) = mem.begin_search(String::new()).expect("已选职业");
        assert_eq!(mem.msg, before, "开跑时清了不归搜索管的提示");
        mem.finish_search(seq, Some(hits(vec![hit(1, "A", "甲", 1)], false)), &tr);
        assert_eq!(rows_len(&mem), 1);
        assert_eq!(mem.msg, before, "搜索回包清了不归它管的提示");
    }

    /// 起查门槛（`deck_rules::search_query_ready`）与 `search-cards` 入参形状
    #[test]
    fn search_gate_and_query_shape() {
        let mut mem = BuilderMemory {
            query: " 火 ".to_owned(),
            results: Results::Loading,
            ..BuilderMemory::default()
        };
        let before = mem.search_seq;
        assert_eq!(
            mem.begin_search(String::new()),
            None,
            "一个字且没选职业不起查"
        );
        assert_eq!(mem.results, Results::Idle, "不起查时清空结果区");
        assert_eq!(mem.search_seq, before + 1, "序号照样加一，在途旧回包作废");

        mem.hero = "MAGE".to_owned();
        mem.query = "  ".to_owned();
        mem.card_type = "SPELL".to_owned();
        mem.cost = "7+".to_owned();
        let (_, query) = mem
            .begin_search("en-US|enUS".to_owned())
            .expect("已选职业即可起查");
        assert_eq!(mem.results_lang_key, "en-US|enUS");
        assert_eq!(
            query.args(),
            json!({ "query": {
                "query": "", "cardClass": "MAGE", "rarity": "", "type": "SPELL", "cost": "7+", "format": 2
            } })
        );
    }

    /// 结果行过滤没有 dbfId 的行；首查 / 切语言重查的判定
    #[test]
    fn rows_skip_missing_dbf_and_prime_refresh_rules() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            hero: "MAGE".to_owned(),
            ..BuilderMemory::default()
        };
        assert!(mem.prime_needed(), "空结果区要首查");
        let (seq, _) = mem.begin_search("zh-CN|zhCN".to_owned()).expect("已选职业");
        assert!(!mem.prime_needed(), "骨架在 → 不首查");
        assert!(!mem.refresh_needed("zh-CN|zhCN"));
        assert!(
            mem.refresh_needed("zh-CN|zhCN|2"),
            "在途查询也随新卡库重新发起"
        );
        let no_dbf = SearchCardRow {
            standard_legal: None,
            dbf_id: None,
            ..hit(0, "N", "无", 1)
        };
        let zero = hit(0, "Z", "零", 1);
        mem.finish_search(seq, Some(hits(vec![no_dbf, zero], false)), &tr);
        assert_eq!(rows_len(&mem), 0, "没有 dbfId 的行不画");
        assert_eq!(mem.msg.text, "", "宿主给了行就不是「无结果」");
        assert!(
            !mem.refresh_needed("en-US|enUS"),
            "没有结果行时切语言不重查"
        );

        let (seq, _) = mem.begin_search("zh-CN|zhCN".to_owned()).expect("已选职业");
        mem.finish_search(seq, Some(hits(vec![hit(1, "A", "甲", 1)], false)), &tr);
        assert!(!mem.refresh_needed("zh-CN|zhCN"));
        assert!(mem.refresh_needed("en-US|zhCN"), "界面语言变了");
        assert!(mem.refresh_needed("zh-CN|enUS"), "卡库语言变了");
    }

    /// 结果行点击：份数上限 / 40 张硬上限给 err 提示、草稿不动；职业冲突 warn（rendererShared.test.ts:149 的流程版）
    #[test]
    fn add_card_messages_and_class_conflict() {
        let tr = i18n(&[("builder.full", "卡组已满（{cap} 张）")]);
        let mut mem = BuilderMemory {
            hero: "MAGE".to_owned(),
            code: "OLD".to_owned(),
            ..BuilderMemory::default()
        };
        mem.set_msg("旧提示".to_owned(), Tone::Ok, false);
        let legend = card(10, 5, Some("LEGENDARY"), Some("MAGE"));
        assert_eq!(mem.add_card(&legend, &tr), AddVerdict::Ok);
        assert_eq!(mem.code, "", "加牌作废卡组码");
        assert_eq!(mem.msg, Msg::default(), "加上后清提示");
        assert_eq!(mem.add_card(&legend, &tr), AddVerdict::Copies);
        assert_eq!(mem.msg.text, "builder.copiesCap");
        assert_eq!(mem.msg.tone, Tone::Err);
        assert_eq!(mem.total(), 1, "拒绝时草稿不动");

        let rogue = card(11, 2, Some("RARE"), Some("ROGUE"));
        assert_eq!(mem.add_card(&rogue, &tr), AddVerdict::Ok);
        assert_eq!(mem.msg.text, "builder.classConflict");
        assert_eq!(mem.msg.tone, Tone::Warn);

        let mut full = BuilderMemory::default();
        for i in 0..20 {
            full.add_card(&card(100 + i, 1, None, None), &tr);
            full.add_card(&card(100 + i, 1, None, None), &tr);
        }
        assert_eq!(full.total(), 40);
        assert_eq!(
            full.add_card(&card(999, 1, None, None), &tr),
            AddVerdict::Full
        );
        assert_eq!(full.msg.text, "卡组已满（40 张）");
        assert_eq!(full.total(), 40);
        assert_eq!(draft_curve(&full.draft)[1], 40, "曲线按份数计");
    }

    /// rendererBuilder.test.ts:427「D1-07」的数据部分：减一张、减到 0 删行；清空草稿
    #[test]
    fn remove_and_clear_follow_the_builder_flow() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory::default();
        mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
        let rev = mem.draft_rev;
        assert!(mem.remove_card(2));
        assert_eq!(names(&mem), ["寒冰箭 ×1", "雪崩 ×1"]);
        assert!(mem.draft_rev > rev, "减牌作废卡组码");
        assert!(mem.remove_card(2));
        assert_eq!(names(&mem), ["寒冰箭 ×1"]);
        let rev = mem.draft_rev;
        assert!(!mem.remove_card(2), "没有这张时不动");
        assert_eq!(mem.draft_rev, rev);
        mem.clear_draft(&tr);
        assert!(mem.draft.is_empty());
        assert_eq!(mem.msg.text, "builder.cleared");
        assert_eq!(mem.msg.tone, Tone::Ok);
    }

    #[test]
    fn remove_card_clears_results_for_the_previous_draft() {
        let tr = i18n(&[]);
        for result in ["loaded", "encoded", "saved", "copied"] {
            for copies in [1, 2] {
                let mut mem = BuilderMemory::default();
                mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
                mem.draft
                    .iter_mut()
                    .find(|c| c.dbf_id == 2)
                    .expect("雪崩")
                    .count = copies;
                mem.encoded("AAEC".to_owned(), mem.draft_rev, false, &tr);
                match result {
                    "loaded" => mem.loaded_msg(0, &tr),
                    "saved" => mem.saved(true, &tr),
                    "copied" => mem.copied(true, &tr),
                    _ => {}
                }
                let msg = mem.msg.clone();
                let rev = mem.draft_rev;
                assert!(!msg.text.is_empty());
                assert!(!mem.remove_card(999), "不存在的卡牌不改变反馈");
                mem.read_only = true;
                assert!(!mem.remove_card(2), "只读草稿不改变反馈");
                assert_eq!(mem.msg, msg);
                assert_eq!(mem.draft_rev, rev);
                assert_eq!(mem.reusable_code().as_deref(), Some("AAEC"));
                mem.read_only = false;

                assert!(mem.remove_card(2));
                mem.apply_status(&tr);
                assert_eq!(mem.total(), copies, "另有一张寒冰箭未改动");
                assert!(mem.code.is_empty());
                assert_eq!(mem.reusable_code(), None);
                assert_eq!(mem.msg, Msg::default(), "{result}, copies={copies}");
                assert!(!mem.msg_from_search);
                mem.encoded("LATE".to_owned(), rev, false, &tr);
                assert!(mem.code.is_empty());
                assert_eq!(mem.msg, Msg::default(), "旧编码回包不能恢复反馈");
            }
        }
    }

    #[test]
    fn remove_card_refreshes_class_conflict_feedback() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            hero: "MAGE".to_owned(),
            ..BuilderMemory::default()
        };
        let rogue = card(11, 2, Some("RARE"), Some("ROGUE"));
        mem.add_card(&rogue, &tr);
        mem.add_card(&rogue, &tr);
        assert_eq!(mem.msg.text, "builder.classConflict");
        assert!(mem.remove_card(11));
        mem.apply_status(&tr);
        assert_eq!(
            mem.msg.text, "builder.classConflict",
            "仍有冲突卡时保留当前警告"
        );
        assert_eq!(mem.msg.tone, Tone::Warn);
        assert!(mem.remove_card(11));
        mem.apply_status(&tr);
        assert_eq!(mem.msg, Msg::default(), "最后一张冲突卡移除后撤销警告");
    }

    /// 编码拦截提示（`deck_rules::encode_gate`；TS `appBuilder.ts:559-573`）
    #[test]
    fn encode_gate_messages() {
        let tr = i18n(&[("builder.tooMany", "卡牌过多：最多 {cap} 张")]);
        let mut mem = BuilderMemory::default();
        assert_eq!(mem.encode_gate_check(&tr), None);
        assert_eq!(mem.msg.text, "builder.needClass", "没选职业优先");
        mem.hero = "MAGE".to_owned();
        assert_eq!(mem.encode_gate_check(&tr), None);
        assert_eq!(mem.msg.text, "builder.needCards");
        mem.draft = vec![DraftCard {
            standard_legal: None,
            count: 41,
            ..card(1, 1, None, None)
        }];
        assert_eq!(mem.encode_gate_check(&tr), None);
        assert_eq!(mem.msg.text, "builder.encodeFail", "份数非法");
        mem.draft = (0..21)
            .map(|i| DraftCard {
                standard_legal: None,
                count: 2,
                ..card(i + 1, 1, None, None)
            })
            .collect();
        assert_eq!(mem.encode_gate_check(&tr), None);
        assert_eq!(mem.msg.text, "卡牌过多：最多 40 张");
        mem.draft.truncate(5);
        let problems = mem.encode_gate_check(&tr).expect("10 张能编码");
        assert!(problems.contains(&DraftProblem::Incomplete));
        assert!(mem.total() < DECK_STANDARD_SIZE);
    }

    /// 编码成功 / 失败、英雄缺失提示、现成码复用（TS `encode()` / `copyBuilderCode`）
    #[test]
    fn encode_results_and_code_reuse() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            hero: "MAGE".to_owned(),
            ..BuilderMemory::default()
        };
        mem.add_card(&card(7, 1, None, None), &tr);
        let (rev, cards) = mem.encode_cards();
        assert_eq!(cards, [(7, 1)]);
        mem.encoded("AAEC".to_owned(), rev, false, &tr);
        assert_eq!(mem.msg.text, "builder.encodedDraft builder.incompleteSize");
        assert_eq!(mem.msg.tone, Tone::Warn);
        assert_eq!(mem.reusable_code().as_deref(), Some("AAEC"));
        mem.encoded("AAED".to_owned(), rev, true, &tr);
        assert_eq!(mem.msg.text, "builder.encoded");
        assert_eq!(mem.msg.tone, Tone::Ok);

        // 编码在途时草稿变了：回包的码不算当前草稿的现成码
        mem.add_card(&card(8, 1, None, None), &tr);
        mem.encoded("STALE".to_owned(), rev, true, &tr);
        assert_eq!(mem.reusable_code(), None);
        mem.invalidate_code();
        assert_eq!(mem.code, "");

        for (error, key) in [
            ("no-class", "builder.needClass"),
            ("cards-unavailable", "builder.cardsUnavailable"),
            ("hero-missing", "builder.heroMissing"),
            ("forbidden", "builder.heroMissing"),
        ] {
            mem.hero_failed(error, &tr);
            assert_eq!(mem.msg.text, key, "{error}");
        }
        mem.encode_failed(&tr);
        assert_eq!(mem.msg.text, "builder.encodeFail");
        mem.saved(true, &tr);
        assert_eq!(
            (mem.msg.text.as_str(), mem.msg.tone),
            ("builder.saved builder.incompleteSize", Tone::Warn)
        );
        mem.saved(false, &tr);
        assert_eq!(
            (mem.msg.text.as_str(), mem.msg.tone),
            ("builder.saveFail", Tone::Err)
        );
        mem.copied(true, &tr);
        assert_eq!(
            mem.msg.text,
            "settings.httpOverlay.copied builder.incompleteSize"
        );
        mem.copied(false, &tr);
        assert_eq!(mem.msg.text, "settings.httpOverlay.copyFailed");
        assert_eq!(mem.msg.tone, Tone::Err);
    }

    /// 提示条三态：空文案时连「来自搜索」一起清
    #[test]
    fn msg_tones_and_search_flag() {
        let mut mem = BuilderMemory::default();
        mem.set_msg(String::new(), Tone::Err, true);
        assert!(!mem.msg_from_search, "空文案不算搜索提示");
        mem.set_msg("x".to_owned(), Tone::Warn, true);
        assert!(mem.msg_from_search);
        mem.clear_search_msg();
        assert_eq!(mem.msg, Msg::default());
        assert_eq!(Tone::Neutral.class(), "form-msg");
        assert_eq!(Tone::Warn.class(), "form-msg warn");
        assert_eq!(Tone::Neutral.icon(), None);
        assert_eq!(Tone::Ok.icon(), Some("i-ok-f"));
        assert_eq!(Tone::Err.icon(), Some("i-err-f"));
    }

    /// IPC 入参形状（与 TS `ipcArgs` 打包结果逐键相同）
    #[test]
    fn ipc_args_match_ts_shapes() {
        let encode = EncodePayload {
            format: 2,
            heroes: vec![7],
            cards: vec![(1, 2), (3, 1)],
            sideboards: Vec::new(),
        };
        assert_eq!(
            encode.args(),
            json!({ "payload": { "format": 2, "heroes": [7], "cards": [[1, 2], [3, 1]] } })
        );
    }

    /// 环 / 宝石 / 行文本 / 语言键 / 职业初值 / 格式解析 / 卡组名
    #[test]
    fn small_helpers_match_ts() {
        assert_eq!(ring_dasharray(0, 30), "0.0 88.0", "首屏空环也写 dasharray");
        assert_eq!(ring_dasharray(15, 30), "44.0 88.0");
        assert_eq!(ring_dasharray(45, 40), "88.0 88.0", "夹到 1");
        assert_eq!(ring_dasharray(3, 0), "0.0 88.0");
        assert!(ring_full(30, 30));
        assert!(!ring_full(29, 30));
        assert!(!ring_full(0, 0));

        assert_eq!(gem_class(Some("LEGENDARY")), "gem r-legendary");
        assert_eq!(gem_class(Some("COMMON")), "gem r-common");
        assert_eq!(gem_class(Some("legendary")), "gem", "白名单大小写敏感");
        assert_eq!(gem_class(Some("WEIRD")), "gem");
        assert_eq!(gem_class(None), "gem");

        assert_eq!(draft_row_text("寒冰箭", 2), "寒冰箭 ×2");

        assert_eq!(lang_key(None), "||0");
        let mut state = MainState {
            lang: "en-US".to_owned(),
            ..MainState::default()
        };
        state.cards_db.locale = "zhCN".to_owned();
        assert_eq!(lang_key(Some(&state)), "en-US|zhCN|0");
        state.cards_db.revision = 4;
        assert_eq!(lang_key(Some(&state)), "en-US|zhCN|4");

        assert_eq!(default_hero(Some("MAGE")), "MAGE");
        assert_eq!(default_hero(Some("NEUTRAL")), "WARRIOR");
        assert_eq!(default_hero(None), "WARRIOR");

        assert_eq!(parse_format("1"), 1);
        assert_eq!(parse_format("2"), 2);
        assert_eq!(parse_format(""), 2);
        assert_eq!(parse_format("0"), 2);

        let tr = i18n(&[("class.MAGE", "法师"), ("misc.unknown", "未知")]);
        assert_eq!(save_name(&tr, "MAGE"), "法师");
        assert_eq!(save_name(&tr, "DEMONHUNTER"), "DEMONHUNTER", "缺译写原文");
        assert_eq!(save_name(&tr, ""), "未知");
        let blank = i18n(&[("misc.unknown", ""), ("builder.title", "组卡")]);
        assert_eq!(save_name(&blank, ""), "组卡");
    }

    #[test]
    fn facts_refresh_ids_match_sorted_unique_main_and_sideboards() {
        let cases = [
            vec![],
            vec![7],
            vec![7, 7, 7],
            vec![9, 1, 5, 1, 9],
            vec![0, -1, 0, 1, -1],
            vec![i64::MAX, 6, i64::MIN, i64::MAX, i64::MIN],
            (-32..=32).collect(),
            (-32..=32).rev().collect(),
            [9, 1, 5, 1, 9].into_iter().cycle().take(120).collect(),
        ];
        for main in &cases {
            for side in &cases {
                let mut mem = BuilderMemory {
                    draft: main.iter().map(|&id| card(id, 2, None, None)).collect(),
                    sideboards: side
                        .iter()
                        .enumerate()
                        .map(|(i, &id)| DeckSideboardCard {
                            card: id,
                            owner: i as i64 + 100,
                            count: 2,
                        })
                        .collect(),
                    ..BuilderMemory::default()
                };
                mem.adopt_facts("old".into());
                let mut expected: Vec<i64> = main.iter().chain(side).copied().collect();
                expected.sort_unstable();
                expected.dedup();
                let result = mem.begin_facts("new".into(), false);
                if main.is_empty() {
                    assert!(result.is_none(), "空草稿不发补事实请求，即使仍有备牌");
                    assert!(!mem.facts_loading);
                } else {
                    assert_eq!(result, Some((2, expected)), "main={main:?}, side={side:?}");
                    assert!(mem.facts_loading);
                }
                assert_eq!(mem.facts_seq, 2);
                assert_eq!(mem.facts_source, "new");
                assert!(!mem.facts_failed);
            }
        }
    }

    #[test]
    fn facts_refresh_keeps_payload_and_code_and_invalidates_only_rules() {
        let mut main = card(9, 3, Some("RARE"), Some("MAGE"));
        main.count = 2;
        let detail = card(5, 2, Some("COMMON"), Some("NEUTRAL"));
        let mut mem = BuilderMemory {
            draft: vec![main, card(1, 1, None, Some("MAGE"))],
            draft_rev: 41,
            code_rev: Some(41),
            code: "SAVED-CODE".into(),
            heroes: vec![637],
            sideboards: vec![DeckSideboardCard {
                card: 5,
                owner: 9,
                count: 2,
            }],
            sideboard_details: vec![detail],
            editing_sideboard: Some(9),
            hero: "MAGE".into(),
            format: BUILDER_FORMAT_WILD,
            ..BuilderMemory::default()
        };
        for c in mem.draft.iter_mut().chain(mem.sideboard_details.iter_mut()) {
            c.construction = Some(Default::default());
            c.rune_cost = Some(Default::default());
            c.deck_eligible = Some(false);
            c.standard_legal = Some(true);
        }
        let mut expected_main = mem.draft.clone();
        let mut expected_details = mem.sideboard_details.clone();
        let expected_sides = mem.sideboards.clone();

        // 首次确认来源不发请求，也不抹掉现有事实。
        assert!(mem.begin_facts("first".into(), false).is_none());
        assert_eq!(mem.draft, expected_main);
        assert_eq!(mem.sideboard_details, expected_details);
        assert_eq!(mem.facts_seq, 1);
        assert!(!mem.facts_loading);

        mem.facts_failed = true;
        assert_eq!(
            mem.begin_facts("next".into(), false),
            Some((2, vec![1, 5, 9]))
        );
        for c in expected_main.iter_mut().chain(expected_details.iter_mut()) {
            c.construction = None;
            c.rune_cost = None;
            c.deck_eligible = None;
            c.standard_legal = None;
        }
        assert_eq!(
            mem.draft, expected_main,
            "卡面、行序、份数保留，仅规则事实失效"
        );
        assert_eq!(mem.sideboard_details, expected_details);
        assert_eq!(mem.sideboards, expected_sides, "备牌主人与份数不变");
        assert_eq!(mem.heroes, [637]);
        assert_eq!(mem.editing_sideboard, Some(9));
        assert_eq!(mem.hero, "MAGE");
        assert_eq!(mem.format, BUILDER_FORMAT_WILD);
        assert_eq!(mem.draft_rev, 41);
        assert_eq!(mem.code_rev, Some(41));
        assert_eq!(mem.code, "SAVED-CODE");
        assert!(mem.facts_loading);
        assert!(!mem.facts_failed);

        // 同源不重复；在途显式重试也不叠发。失败后允许同源重试，序号仍递增。
        assert!(mem.begin_facts("next".into(), false).is_none());
        assert!(mem.begin_facts("next".into(), true).is_none());
        assert_eq!(mem.facts_seq, 2);
        mem.facts_loading = false;
        mem.facts_failed = true;
        assert!(mem.begin_facts("next".into(), false).is_none());
        assert_eq!(mem.facts_seq, 2);
        assert!(mem.facts_failed);
        assert_eq!(
            mem.begin_facts("next".into(), true),
            Some((3, vec![1, 5, 9]))
        );
        assert!(mem.facts_loading);
        assert!(!mem.facts_failed);
        assert_eq!(mem.code, "SAVED-CODE");
    }

    #[test]
    fn requests_capture_sideboards_heroes_and_invalidate_on_edits_or_new_actions() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            load_code: "ORIGINAL".into(),
            ..BuilderMemory::default()
        };
        let sideboards = vec![DeckSideboardCard {
            card: 9,
            owner: 1,
            count: 2,
        }];
        mem.apply_decoded(
            Some(DecodeDeckReply {
                heroes: Some(vec![637]),
                hero_class: Some("MAGE".into()),
                sideboards: Some(sideboards.clone()),
                ..reply_ok(cards())
            }),
            &tr,
            str::cmp,
        );
        let request = mem.begin_encode(&tr).unwrap();
        assert_eq!(request.payload.heroes, [637]);
        assert_eq!(request.payload.sideboards, sideboards);
        assert_eq!(request.payload.format, 2);
        assert!(mem.is_current(request.operation));
        mem.begin_operation();
        assert!(!mem.is_current(request.operation));
        let request = mem.begin_encode(&tr).unwrap();
        mem.remove_card(1);
        assert!(!mem.is_current(request.operation));
        assert_eq!(mem.editing_problem(), Some("builder.sideboardConflict"));
        assert!(mem.begin_encode(&tr).is_none());
        assert_eq!(mem.sideboards, sideboards, "不能静默丢弃备牌");
        mem.clear_draft(&tr);
        assert!(mem.sideboards.is_empty() && mem.heroes.is_empty());

        assert_module_request_lifecycle(&mut mem);
        assert_sideboard_facts_refresh(&mut mem);
    }

    fn assert_module_request_lifecycle(mem: &mut BuilderMemory) {
        let tr = i18n(&[]);
        // 同一草稿链路：编辑模块使在途编码失效，完成 2+1 后费用/曲线和编码载荷一致。
        mem.hero = "MAGE".into();
        mem.add_card(
            &card(ZILLIAX_DBF, 0, Some("LEGENDARY"), Some("NEUTRAL")),
            &tr,
        );
        assert!(mem.problems().contains(&DraftProblem::SideboardIncomplete));
        let related = ZILLIAX_MODULES
            .iter()
            .map(|m| CardLiteVM {
                card_id: m.card_id.into(),
                name: m.card_id.into(),
                cost: if m.cosmetic { 0 } else { 2 },
                attack: Some(if m.cosmetic { 0 } else { 3 }),
                health: Some(if m.cosmetic { 0 } else { 4 }),
                ..CardLiteVM::default()
            })
            .collect::<Vec<_>>();
        let detail = CardDetailVM {
            related,
            ..CardDetailVM::default()
        };
        let seq = mem.begin_modules("en|1".into(), false).unwrap();
        assert!(mem.complete_modules(seq, Some(detail.clone())));
        let request = mem.begin_encode(&tr).unwrap();
        assert!(mem.toggle_module(104944));
        assert!(!mem.is_current(request.operation));
        assert!(mem.toggle_module(104945));
        assert!(!mem.toggle_module(104946), "两个功能位已占满");
        assert!(mem.toggle_module(110440));
        assert!(zilliax_complete(&mem.sideboards));
        assert_eq!(mem.module_stats(), Some((4, 6, 8)));
        assert_eq!(mem.draft[0].cost, 4);
        assert_eq!(draft_curve(&mem.draft)[4], 1);
        assert!(mem.toggle_module(110441), "外观单选替换");
        assert_eq!(mem.sideboards.len(), 3);
        let request = mem.begin_encode(&tr).unwrap();
        assert_eq!(request.payload.sideboards, mem.sideboards);
        let encoded_rows = mem.sideboards.clone();
        let mut owner = decoded(ZILLIAX_DBF, 1, "TOY_330", "Zilliax", 4);
        owner.rarity = Some("LEGENDARY".into());
        mem.apply_decoded(
            Some(DecodeDeckReply {
                ok: true,
                format: Some(1),
                heroes: Some(vec![637]),
                hero_class: Some("MAGE".into()),
                cards: Some(vec![owner]),
                sideboards: Some(encoded_rows.clone()),
                ..DecodeDeckReply::default()
            }),
            &tr,
            str::cmp,
        );
        assert_eq!(mem.sideboards, encoded_rows);
        assert!(zilliax_complete(&mem.sideboards));
        assert_eq!(mem.module_stats(), Some((4, 6, 8)));
        let old = mem.begin_modules("en|2".into(), false).unwrap();
        let current = mem.begin_modules("zh|3".into(), false).unwrap();
        assert!(
            !mem.complete_modules(old, Some(detail.clone())),
            "旧卡库回包不覆盖新语言"
        );
        assert!(mem.complete_modules(current, Some(detail)));
        assert!(mem.remove_sideboard(ZILLIAX_DBF, None));
        assert!(mem.remove_card(ZILLIAX_DBF));
        assert!(mem.sideboards.is_empty() && mem.draft.is_empty());
    }

    fn assert_sideboard_facts_refresh(mem: &mut BuilderMemory) {
        let tr = i18n(&[]);
        // 比阿特丽斯明确确认后移除主牌中的同名份数，不把“10份”写成十张备牌。
        let mut owner = card(BEATRIX_DBF, 5, Some("LEGENDARY"), Some("NEUTRAL"));
        owner.construction = Some(hm_contract::ipc::DeckConstructionCard {
            sideboard: Some(hm_contract::ipc::SideboardRule {
                max_sideboard_cards: 1,
                sideboard_subset: Some("2-cost-minions".into()),
                sideboard_cards_count_as_max: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        let mut minion = card(42, 2, None, Some("NEUTRAL"));
        minion.construction = Some(Default::default());
        minion.card_type = Some("MINION".into());
        minion.deck_eligible = Some(true);
        minion.standard_legal = Some(true);
        mem.add_card(&owner, &tr);
        mem.add_card(&minion, &tr);
        mem.add_card(&minion, &tr);
        assert!(!mem.add_sideboard_card(BEATRIX_DBF, &minion, false, &tr));
        assert_eq!(mem.total(), 3);
        assert!(mem.add_sideboard_card(BEATRIX_DBF, &minion, true, &tr));
        assert_eq!(mem.total(), 1);
        assert_eq!(mem.sideboard_issue(BEATRIX_DBF), None);
        assert_eq!(mem.sideboards[0].count, 1);
        assert_eq!(mem.add_card(&minion, &tr), AddVerdict::Copies);

        mem.adopt_facts("en|1".into());
        let payload = mem.begin_encode(&tr).unwrap().payload;
        mem.code = "SAVED".into();
        let (old, _) = mem.begin_facts("en|2".into(), false).unwrap();
        assert_eq!(
            mem.sideboard_issue(BEATRIX_DBF),
            Some(SideboardIssue::Unknown)
        );
        let (latest, ids) = mem.begin_facts("en|3".into(), false).unwrap();
        assert_eq!(ids, vec![42, BEATRIX_DBF]);
        assert!(!mem.complete_facts(old, Some(hits(Vec::new(), false))));
        assert!(mem.complete_facts(latest, None));
        assert!(mem.facts_failed);
        let (retry, _) = mem.begin_facts("en|3".into(), true).unwrap();
        let facts = [&owner, &minion].map(|c| SearchCardRow {
            construction: c.construction.clone(),
            card_type: c.card_type.clone(),
            deck_eligible: c.deck_eligible,
            standard_legal: c.standard_legal,
            card_class: c.card_class.clone(),
            rarity: c.rarity.clone(),
            ..hit(c.dbf_id, &c.card_id, &c.name, c.cost)
        });
        assert!(mem.complete_facts(retry, Some(hits(facts.into(), false))));
        assert!(!mem.facts_failed && !mem.facts_loading);
        assert_eq!(mem.sideboard_issue(BEATRIX_DBF), None);
        assert_eq!(mem.sideboards, payload.sideboards);
        assert_eq!(mem.code, "SAVED", "更新事实不改草稿载荷/现成码");
        assert!(mem.begin_facts("en|3".into(), false).is_none());
    }

    #[test]
    fn unsupported_format_is_read_only_and_original_code_can_be_copied() {
        let tr = i18n(&[]);
        let mut mem = BuilderMemory {
            load_code: "ORIGINAL".into(),
            ..BuilderMemory::default()
        };
        let op = mem.begin_operation();
        mem.load_code = "NEW INPUT WHILE WAITING".into();
        mem.complete_load(
            op,
            "ORIGINAL",
            Some(DecodeDeckReply {
                format: Some(4),
                ..reply_ok(cards())
            }),
            &tr,
            str::cmp,
        );
        assert!(mem
            .complete_load(op, "STALE", Some(reply_ok(cards())), &tr, str::cmp)
            .is_none());
        let before = mem.draft.clone();
        assert_eq!(mem.format, 4);
        assert!(mem.read_only);
        assert_eq!(mem.reusable_code().as_deref(), Some("ORIGINAL"));
        assert!(mem.begin_encode(&tr).is_none());
        assert!(!mem.remove_card(1));
        mem.add_card(&card(88, 1, None, None), &tr);
        assert_eq!(mem.draft, before);
        mem.clear_draft(&tr);
        assert!(!mem.read_only);
        assert_eq!(mem.format, 2);
    }
}
