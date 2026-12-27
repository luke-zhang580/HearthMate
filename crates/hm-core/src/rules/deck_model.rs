//! 卡组模型规则表（`data/rules/deckModel.json`）。
//!
//! 我方 / 对手卡组模型只认卡组码里的主牌条目，备牌区、开局拆牌和牌库整体变形等机制需额外登记：
//!
//! | 段 | 含义 | 追踪口径 |
//! | --- | --- | --- |
//! | `sideboards` | 备牌区主人 → 备牌区类型 | 见 [`SideboardKind`] |
//! | `taintOnPlay` | 打出后替换牌库里的牌或将牌送进虚空 | 按打出方标记其牌库模型。法术等待结算，能确认剩余牌全部豁免时保留模型 |
//!
//! `taintOnPlay` 的收录口径：卡文「Transform … in your deck」把牌库整体变形的牌
//! （包括 `EDR_873`、`DRG_062`、`GIL_694`、`SW_078`、`DMF_108` 和 `VAC_941`），以及把牌库送进虚空的
//! `JAIL_719`。只变形自身的（`DAL_052` / `AV_267`）不收。
//! | `consumedAtStart` | 开局效果把自己拆掉 | 过了调度即视为不在牌库（剩余归零） |
//! | `setupDeckCopyCreators` | 开局把对手牌库的复制洗进自己牌库的卡（裂魂者阿扎莉娜） | 发牌期 CREATOR / CREATOR_DBID 指向它的 `CREATED → DECK` 算进牌库 |
//! | `unreliableCreators` | CREATOR 指向它不能证明「这张牌是本局生成的」的卡 | 来源账本不把它当可信创建者（HDT CreatorChanged / Firestone 原卡回插例外） |
//! | `creatorDisplayParents` | 日志里当 CREATOR 出现的附魔 / 衍生 → 界面上显示的父卡 | 胶囊卡名、卡图按父卡取（只跳一层，不递归）；确定候选优先原始创建者；来源账本仍按原始 CREATOR 判，不走这张表 |
//!
//! `unreliableCreators` 里的找牌类（莫卓克的附魔、魔网枢纽、翡翠厚赠、巨熊之槌、异教地图的附魔、栉龙、后备预案、
//! 拉法姆人梯、快进）按 Firestone 19.3.2 `libs/game-state/src/lib/services/cards/card-tutors.ts` 的找牌表登记：
//! 它们抽到的牌带着自己的 CREATOR，但那张牌来自牌库，不是本局生成。
//!
//! `creatorDisplayParents` 的收录口径：卡号链（`Xe` / `Xt…` → `X`）+ 卡面能确认「进手牌的东西是父卡效果的一部分」
//! 才登记（Firestone 19.3.2 `services/cards/gift-creators.ts` / `card-tutors.ts` 列为创建者的附魔与衍生）；
//! 前缀巧合（黑暗之赐 `EDR_102t` 与狡诈拷问者 `EDR_102`）不收。条目指向自己的丢弃并留痕。
//!
//! 失败策略同其它规则表：文件缺失 / schema 不符 → 空表并留痕；条目结构非法（未知 `kind`、
//! `merge` 缺 `copies` 或份数越界、`dbfId` 非正）→ 丢弃该条并留痕，绝不按半条规则记账。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};
use crate::card_id::strip_set_prefix;

pub(super) const FILE: &str = "deckModel.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.deckModel/1";

/// `merge` 的份数上限：一张备牌 ×N 并入牌库，N 超过一副构筑卡组的张数只可能是笔误。
pub const MERGE_COPIES_MAX: i64 = 40;

/// 备牌区类型。未登记的主人不输出备牌区分组（剩余张数拿不准就不显示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideboardKind {
    /// 备牌区的牌 ×`copies` 在组卡时并入牌库（Commander Beatrix）：按主牌条目记账、参与抽牌概率，
    /// 按游戏口径这些复制「不在初始卡组」。
    Merge { copies: i64 },
    /// 备牌区的牌是主人这张卡的组成部分（Zilliax Deluxe 3000 的模块与外观）：不单独打出，
    /// 剩余跟随主人，主人的费用取它们的费用之和。
    Attached,
    /// 备牌区的牌不进牌库，由主人的效果取用（E.T.C.、King of the Underbelly）。
    Separate,
}

/// `sideboards` 段的一条（JSON 形状）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideboardRule {
    /// `merge` / `attached` / `separate`。
    pub kind: SideboardKindName,
    /// 仅 `merge`：每张备牌并入牌库的份数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<i64>,
    /// 主人的 dbfId：卡库尚未载入时按卡组码里的 dbf 直接命中。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dbf_id: Option<i64>,
    /// 竞技场为该「独立备牌区」提供的固定卡号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arena_cards: Option<Vec<String>>,
    /// 给人看的说明（卡名 + 机制出处），不参与判定。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// [`SideboardRule::kind`] 的取值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SideboardKindName {
    Merge,
    Attached,
    Separate,
}

impl SideboardRule {
    /// 条目自洽性：`merge` 必须带 1..=[`MERGE_COPIES_MAX`] 的份数，其它类型不得带份数；
    /// `dbfId` 若给出必须为正。返回判定出的类型，不自洽返回原因。
    ///
    /// # Errors
    /// 条目不自洽时返回给人看的原因（载入时记进 `rule_data_issues` 并丢弃该条）。
    pub fn resolve(&self) -> Result<SideboardKind, String> {
        if self.dbf_id.is_some_and(|d| d <= 0) {
            return Err("dbfId 必须为正".to_owned());
        }
        if self.arena_cards.as_ref().is_some_and(|cards| {
            self.kind != SideboardKindName::Separate
                || cards.is_empty()
                || cards.iter().any(|id| id.trim().is_empty())
        }) {
            return Err("arenaCards 须为 separate 备牌区的非空卡号列表".to_owned());
        }
        match (self.kind, self.copies) {
            (SideboardKindName::Merge, Some(n)) if (1..=MERGE_COPIES_MAX).contains(&n) => {
                Ok(SideboardKind::Merge { copies: n })
            }
            (SideboardKindName::Merge, Some(n)) => Err(format!(
                "merge 的 copies={n} 越界（1..={MERGE_COPIES_MAX}）"
            )),
            (SideboardKindName::Merge, None) => Err("merge 缺 copies".to_owned()),
            (_, Some(_)) => Err("只有 merge 才能写 copies".to_owned()),
            (SideboardKindName::Attached, None) => Ok(SideboardKind::Attached),
            (SideboardKindName::Separate, None) => Ok(SideboardKind::Separate),
        }
    }
}

/// 卡组模型规则表（`data/rules/deckModel.json`）。
#[derive(Debug, Clone, Default)]
pub struct DeckModelTables {
    /// 备牌区主人（基础 id）→ 类型。
    sideboards: IndexMap<String, SideboardKind>,
    /// 主人 dbfId → 类型（卡库未载入时的兜底）。
    sideboards_by_dbf: IndexMap<i64, SideboardKind>,
    /// 竞技场固定备牌区（主人基础 id → 精确卡号）。
    arena_sideboards: IndexMap<String, Vec<String>>,
    /// 打出后影响打出方牌库模型的卡（基础 id → 说明）。
    taint_on_play: IndexMap<String, String>,
    /// 开局即把自己拆掉的卡（基础 id → 说明）。
    consumed_at_start: IndexMap<String, String>,
    /// 开局把对手牌库的复制洗进自己牌库的卡（基础 id → 说明）。
    setup_deck_copy_creators: IndexMap<String, String>,
    /// CREATOR 指向它不能证明「本局生成」的卡（基础 id → 说明）。
    unreliable_creators: IndexMap<String, String>,
    /// 当 CREATOR 出现的附魔 / 衍生（基础 id）→ 界面上显示的父卡 id。
    creator_display_parents: IndexMap<String, String>,
    /// Display exclusions are independent of whether the creator proves live generation.
    creator_pool_exclusions: IndexMap<String, String>,
    /// 仅作用于单一卡牌类型的手牌 Buff 来源/附魔（如 `CFM_026e` 暗藏玄机 -> `MINION`）。
    hand_buff_target_types: IndexMap<String, String>,
    silent_deck_removals: IndexSet<String>,
    /// 文件装上了（缺失 / 损坏时为 `false`：例外名单不可信，见 [`DeckModelTables::is_unreliable_creator`]）。
    loaded: bool,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl DeckModelTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let typed = loader.typed_record::<SideboardRule>(
            FILE,
            "sideboards",
            raw.and_then(|v| v.get("sideboards")),
        );
        let mut sideboards = IndexMap::new();
        let mut sideboards_by_dbf = IndexMap::new();
        let mut arena_sideboards = IndexMap::new();
        for (owner, rule) in typed {
            match rule.resolve() {
                Ok(kind) => {
                    if let Some(dbf) = rule.dbf_id {
                        sideboards_by_dbf.insert(dbf, kind);
                    }
                    let owner = strip_set_prefix(&owner).to_owned();
                    if let Some(cards) = rule.arena_cards {
                        arena_sideboards.insert(owner.clone(), cards);
                    }
                    sideboards.insert(owner, kind);
                }
                Err(reason) => loader.note(FILE, format!("条目 {owner} {reason}，已丢弃")),
            }
        }
        let normalize = |m: IndexMap<String, String>| -> IndexMap<String, String> {
            m.into_iter()
                .map(|(k, v)| (strip_set_prefix(&k).to_owned(), v))
                .collect()
        };
        // 非字符串值不再静默丢弃
        let taint_on_play = normalize(loader.string_record_noted(
            FILE,
            "taintOnPlay",
            raw.and_then(|v| v.get("taintOnPlay")),
        ));
        let consumed_at_start = normalize(loader.string_record_noted(
            FILE,
            "consumedAtStart",
            raw.and_then(|v| v.get("consumedAtStart")),
        ));
        let setup_deck_copy_creators = normalize(loader.string_record_noted(
            FILE,
            "setupDeckCopyCreators",
            raw.and_then(|v| v.get("setupDeckCopyCreators")),
        ));
        let unreliable_creators = normalize(loader.string_record_noted(
            FILE,
            "unreliableCreators",
            raw.and_then(|v| v.get("unreliableCreators")),
        ));
        // 值就是父卡 id：指向自己的条目没有意义（显示不会变），按坏数据丢弃并留痕
        let mut creator_display_parents = IndexMap::new();
        for (child, parent) in loader.string_record_noted(
            FILE,
            "creatorDisplayParents",
            raw.and_then(|v| v.get("creatorDisplayParents")),
        ) {
            let child_base = strip_set_prefix(&child).to_owned();
            if strip_set_prefix(&parent) == child_base {
                loader.note(
                    FILE,
                    format!("段 creatorDisplayParents 的条目 {child} 指向自己，已丢弃"),
                );
                continue;
            }
            creator_display_parents.insert(child_base, parent);
        }
        let creator_pool_exclusions = raw
            .and_then(|v| v.get("creatorPoolExclusions"))
            .map(|v| normalize(loader.string_record_noted(FILE, "creatorPoolExclusions", Some(v))))
            .unwrap_or_default();
        let hand_buff_target_types = raw
            .and_then(|v| v.get("handBuffTargetTypes"))
            .map(|v| normalize(loader.string_record_noted(FILE, "handBuffTargetTypes", Some(v))))
            .unwrap_or_default();
        let mut silent_deck_removals: IndexSet<String> = IndexSet::new();
        if let Some(arr) = raw
            .and_then(|v| v.get("silentDeckRemovals"))
            .and_then(serde_json::Value::as_array)
        {
            for item in arr {
                if let Some(id) = item.as_str().filter(|s| !s.is_empty()) {
                    silent_deck_removals.insert(strip_set_prefix(id).to_owned());
                } else {
                    loader.note(FILE, "段 silentDeckRemovals 含非字符串条目，已丢弃");
                }
            }
        }
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            sideboards,
            sideboards_by_dbf,
            arena_sideboards,
            taint_on_play,
            consumed_at_start,
            setup_deck_copy_creators,
            unreliable_creators,
            creator_display_parents,
            creator_pool_exclusions,
            hand_buff_target_types,
            silent_deck_removals,
            loaded: raw.is_some(),
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 备牌区主人表（基础 id → 类型）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sideboards(&self) -> &IndexMap<String, SideboardKind> {
        &self.sideboards
    }

    /// 备牌区主人表（dbfId → 类型；规则表里写了 `dbfId` 的条目）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sideboards_by_dbf(&self) -> &IndexMap<i64, SideboardKind> {
        &self.sideboards_by_dbf
    }

    /// 打出后污染我方卡组模型的卡。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn taint_on_play(&self) -> &IndexMap<String, String> {
        &self.taint_on_play
    }

    /// 开局即把自己拆掉的卡。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn consumed_at_start(&self) -> &IndexMap<String, String> {
        &self.consumed_at_start
    }

    /// 备牌区主人的类型：先按卡牌 id（去系列前缀），查不到再按 dbfId。未登记返回 `None`。
    #[must_use]
    pub fn sideboard_kind(
        &self,
        owner_card_id: Option<&str>,
        owner_dbf: i64,
    ) -> Option<SideboardKind> {
        owner_card_id
            .filter(|id| !id.is_empty())
            .and_then(|id| self.sideboards.get(strip_set_prefix(id)).copied())
            .or_else(|| self.sideboards_by_dbf.get(&owner_dbf).copied())
    }

    pub(crate) fn arena_sideboard(&self, owner: &str) -> Option<&[String]> {
        self.arena_sideboards
            .get(strip_set_prefix(owner))
            .map(Vec::as_slice)
    }

    /// 我方打出这张后，卡组模型不再可信。
    #[must_use]
    pub fn taints_on_play(&self, card_id: &str) -> bool {
        self.taint_on_play.contains_key(strip_set_prefix(card_id))
    }

    /// 这张卡过了调度就不在牌库里。
    #[must_use]
    pub fn is_consumed_at_start(&self, card_id: &str) -> bool {
        self.consumed_at_start
            .contains_key(strip_set_prefix(card_id))
    }

    /// 开局把对手牌库的复制洗进自己牌库的卡。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn setup_deck_copy_creators(&self) -> &IndexMap<String, String> {
        &self.setup_deck_copy_creators
    }

    /// CREATOR 指向它不能证明「本局生成」的卡。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn unreliable_creators(&self) -> &IndexMap<String, String> {
        &self.unreliable_creators
    }

    /// CREATOR 是这张卡的发牌期 `CREATED → DECK` 实体算进牌库（开局复制对手牌库，裂魂者阿扎莉娜）。
    #[must_use]
    pub fn copies_deck_at_setup(&self, creator_card_id: &str) -> bool {
        self.setup_deck_copy_creators
            .contains_key(strip_set_prefix(creator_card_id))
    }

    /// CREATOR 指向这张卡不能证明「本局生成」（来源账本不把它当可信创建者）。表没装上（缺失 / 损坏）时一律回
    /// `true`：例外名单不知道就不把任何创建者当可信（与其它表「不知道就不出」同向）。
    #[must_use]
    pub fn is_unreliable_creator(&self, card_id: &str) -> bool {
        !self.loaded
            || self
                .unreliable_creators
                .contains_key(strip_set_prefix(card_id))
    }

    /// This creator has no reliable hover pool; it may still prove live generation.
    #[must_use]
    pub fn creator_pool_excluded(&self, card_id: &str) -> bool {
        !self.loaded
            || self
                .creator_pool_exclusions
                .contains_key(strip_set_prefix(card_id))
    }

    /// 附魔 / 衍生 → 显示父卡表（基础 id → 父卡 id）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn creator_display_parents(&self) -> &IndexMap<String, String> {
        &self.creator_display_parents
    }

    /// 日志里当 CREATOR 出现的这张附魔 / 衍生在界面上该显示成哪张父卡；没登记返回 `None`（照原 id 显示）。
    /// 只查一层：父卡自己若也登记了父卡，不再往上跳。
    #[must_use]
    pub fn creator_display_parent(&self, card_id: &str) -> Option<&str> {
        self.creator_display_parents
            .get(strip_set_prefix(card_id))
            .map(String::as_str)
    }

    /// 仅作用于单一卡牌类型的手牌 Buff 附魔/来源 → 目标卡类型（如 `"MINION"`）。
    #[must_use]
    pub fn hand_buff_target_type(&self, card_id: &str) -> Option<&str> {
        self.hand_buff_target_types
            .get(strip_set_prefix(card_id))
            .map(String::as_str)
    }

    /// 静默从牌库移除卡牌而不计入爆牌墓地的来源卡（如 `TIME_875t` 莱恩国王）。
    #[must_use]
    pub fn is_silent_deck_removal(&self, card_id: &str) -> bool {
        self.silent_deck_removals
            .contains(strip_set_prefix(card_id))
    }

    /// 规则表登记：各段各一张表，卡牌 id 的存在性与类型由规则表校验逐表核对。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        vec![
            rule_table(
                "DECK_MODEL_SIDEBOARD_OWNERS",
                &source.src,
                &source.verified,
                self.sideboards.keys().cloned(),
                Some(RuleExpect::types(&["MINION"])),
                &source.game_build,
            ),
            rule_table(
                "DECK_MODEL_ARENA_SIDEBOARD_CARDS",
                &source.src,
                &source.verified,
                self.arena_sideboards
                    .values()
                    .flatten()
                    .cloned()
                    .collect::<IndexSet<String>>(),
                Some(RuleExpect::types(&["MINION"])),
                &source.game_build,
            ),
            rule_table(
                "DECK_MODEL_TAINT_ON_PLAY",
                &source.src,
                &source.verified,
                self.taint_on_play.keys().cloned(),
                Some(RuleExpect::types(&[
                    "MINION", "SPELL", "WEAPON", "HERO", "LOCATION",
                ])),
                &source.game_build,
            ),
            rule_table(
                "DECK_MODEL_CONSUMED_AT_START",
                &source.src,
                &source.verified,
                self.consumed_at_start.keys().cloned(),
                Some(RuleExpect::types(&[
                    "MINION", "SPELL", "WEAPON", "HERO", "LOCATION",
                ])),
                &source.game_build,
            ),
            // 卡文说牌库里有复制自对手的牌
            rule_table(
                "DECK_MODEL_SETUP_DECK_COPY_CREATORS",
                &source.src,
                &source.verified,
                self.setup_deck_copy_creators.keys().cloned(),
                Some(RuleExpect {
                    text_pattern: Some("(?i)copied from your enemy".to_owned()),
                    ..RuleExpect::types(&["MINION"])
                }),
                &source.game_build,
            ),
            // 视界术（法术）、威兹班本体 / 英雄、规划狂人、进化融合怪——没有共同卡文，只锁类型
            // 找牌类另有武器（巨熊之槌）与附魔（灭世 / 异教地图玩家附加效果）
            rule_table(
                "DECK_MODEL_UNRELIABLE_CREATORS",
                &source.src,
                &source.verified,
                self.unreliable_creators.keys().cloned(),
                Some(RuleExpect::types(&[
                    "MINION",
                    "SPELL",
                    "WEAPON",
                    "HERO",
                    "ENCHANTMENT",
                    "HERO_POWER",
                    "LOCATION",
                ])),
                &source.game_build,
            ),
            rule_table(
                "DECK_MODEL_CREATOR_POOL_EXCLUSIONS",
                &source.src,
                &source.verified,
                self.creator_pool_exclusions.keys().cloned(),
                Some(RuleExpect::types(&["MINION", "SPELL", "ENCHANTMENT"])),
                &source.game_build,
            ),
            // 附魔 / 衍生与它们的显示父卡都登记：拼错任一边都会静默失效（父卡查不到就只剩原 id）
            rule_table(
                "DECK_MODEL_CREATOR_DISPLAY_PARENTS",
                &source.src,
                &source.verified,
                self.creator_display_parents
                    .iter()
                    .flat_map(|(child, parent)| [child.clone(), parent.clone()])
                    .collect::<IndexSet<String>>(),
                Some(RuleExpect::types(&[
                    "MINION",
                    "SPELL",
                    "WEAPON",
                    "LOCATION",
                    "ENCHANTMENT",
                    "HERO_POWER",
                ])),
                &source.game_build,
            ),
            rule_table(
                "DECK_MODEL_HAND_BUFF_TARGET_TYPES",
                &source.src,
                &source.verified,
                self.hand_buff_target_types.keys().cloned(),
                Some(RuleExpect::types(&["SPELL", "MINION", "ENCHANTMENT"])),
                &source.game_build,
            ),
            rule_table(
                "DECK_MODEL_SILENT_DECK_REMOVALS",
                &source.src,
                &source.verified,
                self.silent_deck_removals.iter().cloned(),
                Some(RuleExpect::types(&["SPELL", "MINION", "ENCHANTMENT"])),
                &source.game_build,
            ),
        ]
    }
}

/// 「模块是主人一部分」类（[`SideboardKind::Attached`]，Zilliax Deluxe 3000）主人的真实费用：
/// 备牌区各卡费用之和（外观款 0 费不影响）。`parts` 是该主人名下的 `(dbfId, 张数)`，`cost_of` 按 dbfId
/// 查卡库费用、查不到按 0；和为 0（没有模块 / 模块都查不到）返回 `None`，调用方回落卡库里本体的费用。
///
/// 卡组 VM（卡组页 / 悬浮层，`Tracker` 的 `attached_owner_cost`）与组卡器载入卡组码（hm-app `decode-deck`）
/// 共用这一份口径，避免以卡库原费用 0 排序，导致同一套牌的 Zilliax 位置不一致。
#[must_use]
pub fn attached_owner_cost<I, F>(parts: I, cost_of: F) -> Option<i64>
where
    I: IntoIterator<Item = (i64, i64)>,
    F: Fn(i64) -> Option<i64>,
{
    let sum: i64 = parts
        .into_iter()
        .map(|(dbf, n)| cost_of(dbf).map_or(0, |c| c.max(0).saturating_mul(n)))
        .sum();
    (sum > 0).then_some(sum)
}

/// 从一份 `deckModel.json` 文本直接装表（测试与嵌入式场景用）。
#[must_use]
pub fn from_value(value: &Value) -> DeckModelTables {
    let mut texts = IndexMap::new();
    texts.insert(FILE.to_owned(), value.to_string());
    let mut loader = RuleLoader::from_texts(texts);
    DeckModelTables::load(&mut loader)
}

#[cfg(test)]
mod tests {

    /// `deckModel.json` 没装上（缺失 / 损坏）时例外名单不知道，所有创建者都按不可信；装上后只有表内的不可信。
    #[test]
    fn unreliable_creator_defaults_to_true_when_the_table_is_missing() {
        let mut missing_loader = RuleLoader::from_texts(indexmap::IndexMap::new());
        let missing = super::DeckModelTables::load(&mut missing_loader);
        assert!(missing.is_unreliable_creator("CS2_053"));
        assert!(
            missing.is_unreliable_creator("EX1_339"),
            "表没装上：不知道就不信"
        );
        let (loaded, _) = load_with_issues(&json!({
            "schema": super::SCHEMA,
            "gameBuild": "256589",
            "src": "t",
            "verified": "2026-11-08",
            "unreliableCreators": {"CS2_053": "Far Sight"}
        }));
        assert!(loaded.is_unreliable_creator("CORE_CS2_053"));
        assert!(
            !loaded.is_unreliable_creator("EX1_339"),
            "装上了：只有表内的不可信"
        );
    }
    use super::{from_value, SideboardKind};
    use crate::rules::data::RuleLoader;
    use serde_json::json;

    fn load_with_issues(value: &serde_json::Value) -> (super::DeckModelTables, Vec<String>) {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(super::FILE.to_owned(), value.to_string());
        let mut loader = RuleLoader::from_texts(texts);
        let t = super::DeckModelTables::load(&mut loader);
        (t, loader.issues().iter().map(ToString::to_string).collect())
    }

    #[test]
    fn kinds_resolve_by_id_then_dbf() {
        let t = from_value(&json!({
            "schema": super::SCHEMA,
            "sideboards": {
                "JAIL_397": { "kind": "merge", "copies": 10, "dbfId": 126621 },
                "TOY_330": { "kind": "attached", "dbfId": 102983 },
                "ETC_080": { "kind": "separate" }
            },
            "taintOnPlay": { "EDR_873": "x" },
            "consumedAtStart": { "CATA_EVENT_110": "x" }
        }));
        assert_eq!(
            t.sideboard_kind(Some("JAIL_397"), 0),
            Some(SideboardKind::Merge { copies: 10 })
        );
        assert_eq!(
            t.sideboard_kind(Some("CORE_JAIL_397"), 0),
            Some(SideboardKind::Merge { copies: 10 }),
            "按去系列前缀的基础 id 命中"
        );
        assert_eq!(
            t.sideboard_kind(None, 102983),
            Some(SideboardKind::Attached)
        );
        assert_eq!(
            t.sideboard_kind(Some("ETC_080"), 0),
            Some(SideboardKind::Separate)
        );
        assert_eq!(t.sideboard_kind(Some("NOPE"), 1), None);
        assert!(t.taints_on_play("EDR_873"));
        assert!(!t.taints_on_play("EDR_874"));
        assert!(t.is_consumed_at_start("CATA_EVENT_110"));
    }

    /// Attached 主人的费用 = 模块费用 × 张数之和（外观 0 费、查不到的按 0、负费用按 0）；
    /// 和为 0 时回落（`None`）。卡组 VM 与组卡器共用这一份。
    #[test]
    fn attached_owner_cost_sums_module_costs() {
        let cost_of = |dbf: i64| match dbf {
            1 => Some(2),
            2 => Some(3),
            3 => Some(0),
            4 => Some(-1),
            _ => None,
        };
        assert_eq!(
            super::attached_owner_cost([(1, 1), (2, 1), (3, 1)], cost_of),
            Some(5),
            "两块模块 2 + 3，外观 0 不计"
        );
        assert_eq!(super::attached_owner_cost([(1, 2)], cost_of), Some(4));
        assert_eq!(
            super::attached_owner_cost([(3, 1), (4, 1), (99, 1)], cost_of),
            None,
            "外观 / 负费用 / 查不到都按 0，和为 0 回落卡库费用"
        );
        assert_eq!(
            super::attached_owner_cost(std::iter::empty::<(i64, i64)>(), cost_of),
            None
        );
    }

    /// 开局复制对手牌库的卡与不可信的创建者各自一段，按去系列前缀的基础 id 命中；
    /// 非字符串说明的条目丢弃并留痕；两段各登记一张表。
    #[test]
    fn setup_copy_and_unreliable_creators_load_from_their_sections() {
        let (t, issues) = load_with_issues(&json!({
            "schema": super::SCHEMA,
            "src": "t",
            "verified": "2026-11-07",
            "setupDeckCopyCreators": { "JAIL_430": "x", "BAD_1": 1 },
            "unreliableCreators": { "CS2_053": "x", "BOT_914h": "x", "BAD_2": null }
        }));
        assert!(t.copies_deck_at_setup("JAIL_430"));
        assert!(t.copies_deck_at_setup("CORE_JAIL_430"), "按去系列前缀命中");
        assert!(!t.copies_deck_at_setup("BAD_1"), "非法条目不进表");
        assert!(!t.copies_deck_at_setup("CS2_053"), "两段互不串");
        assert!(t.is_unreliable_creator("CORE_CS2_053"));
        assert!(t.is_unreliable_creator("BOT_914h"));
        assert!(!t.is_unreliable_creator("BAD_2"));
        assert!(!t.is_unreliable_creator("JAIL_430"));
        assert_eq!(t.setup_deck_copy_creators().len(), 1);
        assert_eq!(t.unreliable_creators().len(), 2);
        assert_eq!(issues.len(), 2, "{issues:?}");
        let names: Vec<String> = t
            .rule_tables()
            .into_iter()
            .map(|r| r.expect("登记合法").name)
            .collect();
        assert!(names.contains(&"DECK_MODEL_SETUP_DECK_COPY_CREATORS".to_owned()));
        assert!(names.contains(&"DECK_MODEL_UNRELIABLE_CREATORS".to_owned()));
    }

    /// 附魔 / 衍生 → 显示父卡：缺段按空表（不留痕，由计数锁兜）；非字符串值与指向自己的条目丢弃并留痕；
    /// 链只跳一层；键按剥前缀命中；键与父卡一起登记成一张表。
    #[test]
    fn creator_display_parents_load_one_hop_only() {
        let (missing, issues) = load_with_issues(&json!({
            "schema": super::SCHEMA,
            "src": "t",
            "verified": "2026-11-08",
            "unreliableCreators": { "CS2_053": "x" }
        }));
        assert!(missing.creator_display_parents().is_empty(), "缺段按空表");
        assert_eq!(missing.creator_display_parent("FIR_919e"), None);
        assert!(issues.is_empty(), "{issues:?}");

        let (t, issues) = load_with_issues(&json!({
            "schema": super::SCHEMA,
            "src": "t",
            "verified": "2026-11-08",
            "creatorDisplayParents": {
                "FIR_919e": "FIR_919",
                "CORE_END_025e": "END_025",
                "BAD_NUM": 7,
                "BAD_EMPTY": "",
                "SELF_e": "CORE_SELF_e",
                "A": "B",
                "B": "C"
            }
        }));
        assert_eq!(
            t.creator_display_parents().len(),
            4,
            "{:?}",
            t.creator_display_parents()
        );
        assert_eq!(t.creator_display_parent("FIR_919e"), Some("FIR_919"));
        assert_eq!(
            t.creator_display_parent("CORE_FIR_919e"),
            Some("FIR_919"),
            "查询按剥前缀命中"
        );
        assert_eq!(
            t.creator_display_parent("END_025e"),
            Some("END_025"),
            "键按剥前缀登记"
        );
        assert_eq!(
            t.creator_display_parent("BAD_NUM"),
            None,
            "非字符串值不进表"
        );
        assert_eq!(t.creator_display_parent("BAD_EMPTY"), None, "空串不是卡号");
        assert_eq!(t.creator_display_parent("SELF_e"), None, "指向自己的丢弃");
        assert_eq!(
            t.creator_display_parent("A"),
            Some("B"),
            "链只跳一层：A → B，不到 C"
        );
        assert_eq!(t.creator_display_parent("B"), Some("C"));
        assert_eq!(t.creator_display_parent("C"), None);
        assert_eq!(t.creator_display_parent("FIR_919"), None, "父卡自己不是键");
        assert_eq!(issues.len(), 3, "{issues:?}");
        assert!(
            issues
                .iter()
                .any(|i| i.contains("SELF_e") && i.contains("指向自己")),
            "{issues:?}"
        );
        let table = t
            .rule_tables()
            .into_iter()
            .map(|r| r.expect("登记合法"))
            .find(|r| r.name == "DECK_MODEL_CREATOR_DISPLAY_PARENTS")
            .expect("登记一张表");
        assert_eq!(
            table.ids,
            ["FIR_919e", "FIR_919", "END_025e", "END_025", "A", "B", "C"],
            "键与父卡都登记、去重保序"
        );
    }

    #[test]
    fn creator_pool_exclusions_are_independent_and_reject_bad_entries() {
        let (loaded, issues) = load_with_issues(&json!({
            "schema": super::SCHEMA,
            "src": "reviewed creator display policy",
            "verified": "2026-11-08",
            "unreliableCreators": {"CS2_053": "draw source"},
            "creatorPoolExclusions": {"CORE_OG_073": "hidden own deck copy", "TLC_247": "unobserved kill attribution", "BAD_NUMBER": 5, "BAD_NULL": null, "BAD_EMPTY": ""}
        }));
        assert!(loaded.creator_pool_excluded("OG_073"));
        assert!(loaded.creator_pool_excluded("CORE_OG_073"));
        assert!(loaded.creator_pool_excluded("TLC_247"));
        assert!(!loaded.is_unreliable_creator("OG_073"));
        assert!(loaded.is_unreliable_creator("CS2_053"));
        assert!(!loaded.creator_pool_excluded("CS2_053"));
        assert!(!loaded.creator_pool_excluded("BAD_NUMBER"));
        assert!(!loaded.creator_pool_excluded("BAD_NULL"));
        assert!(!loaded.creator_pool_excluded("BAD_EMPTY"));
        assert_eq!(issues.len(), 3, "{issues:?}");
        let (missing_section, _) = load_with_issues(
            &json!({"schema": super::SCHEMA, "src": "t", "verified": "2026-11-08"}),
        );
        assert!(
            !missing_section.creator_pool_excluded("OG_073"),
            "Optional absent display section is empty"
        );
        let missing_file =
            super::DeckModelTables::load(&mut RuleLoader::from_texts(indexmap::IndexMap::new()));
        assert!(
            missing_file.creator_pool_excluded("OG_073"),
            "Unverified rules do not produce creator pools"
        );
    }

    #[test]
    fn malformed_entries_are_dropped_with_issues() {
        let (t, issues) = load_with_issues(&json!({
            "schema": super::SCHEMA,
            "verified": "2026-11-08",
            "sideboards": {
                "A": { "kind": "merge" },
                "B": { "kind": "merge", "copies": 0 },
                "C": { "kind": "attached", "copies": 2 },
                "D": { "kind": "exploded" },
                "E": { "kind": "separate", "dbfId": -1 },
                "F": { "kind": "separate", "extra": 1 },
                "G": { "kind": "merge", "copies": 2 }
            }
        }));
        assert_eq!(t.sideboards().keys().collect::<Vec<_>>(), ["G"]);
        assert_eq!(issues.len(), 6, "{issues:?}");
        assert!(
            issues
                .iter()
                .all(|i| i.starts_with("deckModel.json: 条目 ")),
            "{issues:?}"
        );
    }
}
