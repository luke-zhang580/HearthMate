//! 调度记录的取数状态机（WP-4B，F1-02）与调度建议的纯函数。
//!
//! # 取数口径（输入是 Power.log 事件，只看我方）
//!
//! 起手有两种日志形态，状态机两种都认：
//!
//! | 形态 | 起手怎么到手里 | 换入的牌 |
//! | --- | --- | --- |
//! | 真实日志（`real-arena-underground-2026-09-10`） | `STEP=BEGIN_MULLIGAN` **之前**的开局发牌：`DECK→HAND`、`setupPhase` | 调度期 `DECK→HAND`（`duringMulligan`），**先于**被换掉那张的 `HAND→DECK` 出现 |
//! | 合成金标（`mulligan-*`） | 调度期 `DECK→HAND`（`duringMulligan`） | 第一张 `HAND→DECK` 之后的 `DECK→HAND` |
//!
//! 因此：开局发牌期（`setupPhase` 且非调度期）入手 = 起手；调度期入手时，若起手已在调度前发完、
//! 或已经有牌洗回牌库，就是换入，否则仍是起手（合成形态）。调度期 `HAND→DECK` = 换掉。
//!
//! - **幸运币**不进三张列表，只置 `coin`（真实日志里它在开局发牌期 `CREATED→HAND`）；
//! - 只收 `from = DECK` 的入手：重连的全量快照是 `CREATED→HAND`，不会被当成起手；
//! - `synthesizedSnapshot`（崩溃重连合成局的初始快照）整条忽略；
//! - 调度结束后的第一次我方区移动（回合抽牌 / 打出，既非开局发牌期也非调度期）即**冻结**：
//!   此后一概不收，客户端内重连重打的快照也写不进来（[`MulliganCapture::freeze`] 另由重连入口显式调）；
//! - 身份后补（`Reveal`）即使冻结后也只填空的 cardId，不改结构。
//!
//! 标志位都挂在事件上（解析器发事件那一刻的阶段），所以 localPlayer 晚到、事件先进缓冲再按原序
//! 重放时结果不变；`Mulligan { active }` 事件因此**不参与**判定（它不进缓冲，顺序会错）。
//!
//! # 调度建议
//!
//! [`mulligan_advice_for`] / [`mull_keep_advice_trusted`] 是悬浮层留牌徽章
//! （`src/shared/overlay/panel.ts` 的 `mullKeepTone` / `mullKeepAdviceTrusted`）的同口径翻译；
//! 落库时由 hm-app 按当时的 meta 逐张写进 `initial[*].advice`（[`attach_mulligan_advice`]）。

use indexmap::{IndexMap, IndexSet};

use crate::card_id::is_the_coin;
use crate::events::PowerEvent;
use crate::types::{CoinPlay, MatchMulligan, MatchMulliganCard, MulliganAdvice};

use super::Tracker;

/// [`MulliganCapture::hands`] 的结果：三张列表只含 cardId（不含幸运币）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MulliganHands {
    /// 调度前的起手，按发牌顺序
    pub initial: Vec<String>,
    /// 换掉的牌（`initial` 的子序列）
    pub replaced: Vec<String>,
    /// 调度后的手牌：留下的起手 + 换入的牌
    pub final_hand: Vec<String>,
    /// 取数期间见到了幸运币
    pub coin: bool,
}

/// 调度记录的取数状态机：挂在 [`super::session::ConstructedSession`] 上，随每局重置。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MulliganCapture {
    /// 起手：实体 → cardId（身份未揭示时为空串，等 `Reveal` 后补）
    initial: IndexMap<i64, String>,
    /// 调度期换入的牌
    drawn: IndexMap<i64, String>,
    /// 调度期洗回牌库的起手实体
    replaced: IndexSet<i64>,
    /// 起手在调度开始前就已发完（真实日志形态）
    dealt_before_mulligan: bool,
    coin: bool,
    frozen: bool,
}

impl MulliganCapture {
    /// 喂一条事件。`my_player_id` 未解析（≤0）时什么都不做——tracker 本来也只在解析之后
    /// 才把区移动交给构筑会话（之前的进缓冲、之后按原序重放）。
    pub fn on_event(&mut self, ev: &PowerEvent, my_player_id: i64) {
        if my_player_id <= 0 {
            return;
        }
        match ev {
            PowerEvent::Zone {
                entity_id,
                card_id,
                controller,
                from,
                to,
                during_mulligan,
                setup_phase,
                synthesized_snapshot,
                ..
            } => {
                if *controller != my_player_id || self.frozen || *synthesized_snapshot == Some(true)
                {
                    return;
                }
                self.on_zone(
                    *entity_id,
                    card_id,
                    from,
                    to,
                    *during_mulligan,
                    *setup_phase,
                );
            }
            PowerEvent::Reveal {
                entity_id,
                card_id,
                controller,
                ..
            } if *controller == my_player_id => {
                self.on_reveal(*entity_id, card_id);
            }
            _ => {}
        }
    }

    fn on_zone(
        &mut self,
        entity_id: i64,
        card_id: &str,
        from: &str,
        to: &str,
        during_mulligan: bool,
        setup_phase: bool,
    ) {
        if !setup_phase && !during_mulligan {
            // 调度结束后的第一次我方区移动：此后的抽牌 / 打出与调度无关
            self.frozen = true;
            return;
        }
        if to == "HAND" {
            if is_the_coin(card_id) {
                self.coin = true;
                return;
            }
            if from != "DECK" {
                return;
            }
            if during_mulligan && (self.dealt_before_mulligan || !self.replaced.is_empty()) {
                self.drawn.insert(entity_id, card_id.to_string());
            } else {
                if !during_mulligan {
                    self.dealt_before_mulligan = true;
                }
                self.initial.insert(entity_id, card_id.to_string());
            }
        } else if from == "HAND"
            && to == "DECK"
            && during_mulligan
            && self.initial.contains_key(&entity_id)
        {
            self.replaced.insert(entity_id);
        }
    }

    /// 身份后补：只填空的 cardId；后补出来是幸运币的，从列表里拿掉并置 `coin`。
    fn on_reveal(&mut self, entity_id: i64, card_id: &str) {
        if card_id.is_empty() {
            return;
        }
        let coin = is_the_coin(card_id);
        let mut saw_coin = false;
        for map in [&mut self.initial, &mut self.drawn] {
            if !map.get(&entity_id).is_some_and(String::is_empty) {
                continue;
            }
            if coin {
                map.shift_remove(&entity_id);
                saw_coin = true;
            } else if let Some(slot) = map.get_mut(&entity_id) {
                *slot = card_id.to_string();
            }
        }
        if saw_coin {
            self.coin = true;
        }
    }

    /// 冻结：此后的区移动一概不收（客户端内重连、重连快照恢复时调）。
    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    /// 是否已冻结：调度结束后见到了第一次我方区移动，或重连入口调过 [`Self::freeze`]。
    #[must_use]
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// 起手或换入里有身份始终未知的牌：[`Self::hands`] 不列它们，列表不全。
    #[must_use]
    pub(crate) fn has_unknown_identity(&self) -> bool {
        self.initial
            .values()
            .chain(self.drawn.values())
            .any(String::is_empty)
    }

    /// 取数结果；没见到任何身份已知的起手时 `None`。身份始终未知的牌不进列表。
    #[must_use]
    pub fn hands(&self) -> Option<MulliganHands> {
        let initial: Vec<String> = self
            .initial
            .values()
            .filter(|id| !id.is_empty())
            .cloned()
            .collect();
        if initial.is_empty() {
            return None;
        }
        let replaced: Vec<String> = self
            .initial
            .iter()
            .filter(|(eid, id)| self.replaced.contains(*eid) && !id.is_empty())
            .map(|(_, id)| id.clone())
            .collect();
        let final_hand: Vec<String> = self
            .initial
            .iter()
            .filter(|(eid, id)| !self.replaced.contains(*eid) && !id.is_empty())
            .map(|(_, id)| id.clone())
            .chain(self.drawn.values().filter(|id| !id.is_empty()).cloned())
            .collect();
        Some(MulliganHands {
            initial,
            replaced,
            final_hand,
            coin: self.coin,
        })
    }
}

impl Tracker {
    /// 本局我方调度记录（写进 `MatchRecord.mulligan`）；战棋、没见到起手时 `None`。
    ///
    /// 后手取两处证据之一：取数期间见到了幸运币，或先后手判定（`opening_coin_play`）为后手——
    /// 老版本客户端的幸运币在调度结束后才发，那时状态机已冻结。
    #[must_use]
    pub fn mulligan_record(&self) -> Option<MatchMulligan> {
        if self.bg.bg_mode {
            return None;
        }
        let hands = self.cs.mulligan_capture.hands()?;
        let card = |id: &String| MatchMulliganCard {
            card_id: id.clone(),
            name: self
                .cards
                .get(id)
                .map_or_else(|| id.clone(), |c| c.name.clone()),
            advice: None,
        };
        Some(MatchMulligan {
            initial: hands.initial.iter().map(card).collect(),
            replaced: hands.replaced.iter().map(card).collect(),
            final_hand: hands.final_hand.iter().map(card).collect(),
            coin: hands.coin || self.cs.opening_coin_play == Some(CoinPlay::Coin),
        })
    }
}

/* ───────────────────────── 调度建议（悬浮层留牌徽章同口径） ───────────────────────── */

/// 留牌率 → 建议（TS `mullKeepTone`）：≥55 留、≤45 换、其余中性。
#[must_use]
pub fn mulligan_advice_of_keep(keep: f64) -> MulliganAdvice {
    if keep >= 55.0 {
        MulliganAdvice::Keep
    } else if keep <= 45.0 {
        MulliganAdvice::Swap
    } else {
        MulliganAdvice::Mid
    }
}

/// 留牌数据能不能当建议（TS `mullKeepAdviceTrusted`）：演示样本 / 跨原型聚合 / 未标可靠 /
/// 无样本数 / 从非切片顶层补回的，都不当可信建议。
#[must_use]
pub fn mull_keep_advice_trusted(
    sample: bool,
    cloud_aggregate: bool,
    reliable: Option<bool>,
    n: Option<f64>,
    sliced: Option<bool>,
) -> bool {
    // TS `!!opts.n`：0 与 NaN 都是假
    let has_n = n.is_some_and(|n| n != 0.0 && !n.is_nan());
    !sample && !cloud_aggregate && reliable == Some(true) && has_n && sliced != Some(false)
}

/// [`mulligan_advice_for`] 的一张牌的输入（取自 meta 的留牌字段与来源）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MulliganAdviceInput {
    /// 留牌率 0–100
    pub keep: Option<f64>,
    /// 留牌率样本量
    pub keep_n: Option<f64>,
    pub reliable: Option<bool>,
    pub sliced: Option<bool>,
    /// 该卡的留牌率来自云端（跨原型聚合只对云端数据有意义）
    pub from_cloud: bool,
    /// 整份 meta 是内置演示样本
    pub sample: bool,
    /// 当前云端构筑选的是跨原型聚合（没有匹配到原型）
    pub cloud_aggregate: bool,
}

/// 一张起手牌的调度建议：数据可信才给（悬浮层徽章在不可信时挂 ○、不给建议，同口径）。
#[must_use]
pub fn mulligan_advice_for(input: &MulliganAdviceInput) -> Option<MulliganAdvice> {
    let keep = input.keep?;
    let trusted = mull_keep_advice_trusted(
        input.sample,
        input.from_cloud && input.cloud_aggregate,
        input.reliable,
        input.keep_n,
        input.sliced,
    );
    trusted.then(|| mulligan_advice_of_keep(keep))
}

/// 把逐张建议写进 `initial[*].advice`（`advice_of` 收 cardId；返回 `None` 的清掉旧值）。
///
/// 只写起手：建议是对「这张起手留不留」的判断，换入的牌没有可比的决策。
pub fn attach_mulligan_advice(
    mulligan: &mut MatchMulligan,
    mut advice_of: impl FnMut(&str) -> Option<MulliganAdvice>,
) {
    for card in &mut mulligan.initial {
        card.advice = advice_of(&card.card_id);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        attach_mulligan_advice, mull_keep_advice_trusted, mulligan_advice_for,
        mulligan_advice_of_keep, MulliganAdviceInput, MulliganCapture, MulliganHands,
    };
    use crate::events::PowerEvent;
    use crate::types::{MatchMulligan, MatchMulliganCard, MulliganAdvice};

    const ME: i64 = 1;
    const OPP: i64 = 2;

    /// 我方区移动；`setup` / `mull` 是事件上的开局发牌期 / 调度期标志。
    fn zone(
        eid: i64,
        card: &str,
        ctrl: i64,
        from: &str,
        to: &str,
        setup: bool,
        mull: bool,
    ) -> PowerEvent {
        PowerEvent::Zone {
            entity_id: eid,
            card_id: card.into(),
            controller: ctrl,
            from: from.into(),
            to: to.into(),
            during_mulligan: mull,
            being_played: false,
            setup_phase: setup,
            premium: 0,
            creator_card_id: None,
            creator_dbf_id: None,
            from_controller: None,
            secret_triggered: None,
            dormant: None,
            deathrattle: None,
            reborn: None,
            card_type: None,
            identity_changed: None,
            synthesized_snapshot: None,
            secret_triggered_in_play: None,
            block_ctx: None,
        }
    }

    fn reveal(eid: i64, card: &str, ctrl: i64) -> PowerEvent {
        PowerEvent::Reveal {
            entity_id: eid,
            card_id: card.into(),
            controller: ctrl,
            zone: "HAND".into(),
            premium: 0,
            identity_changed: None,
            creator_dbf_id: None,
            creator_card_id: None,
        }
    }

    fn run(events: &[PowerEvent]) -> MulliganCapture {
        let mut cap = MulliganCapture::default();
        for ev in events {
            cap.on_event(ev, ME);
        }
        cap
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    /// 真实日志形态（`real-arena-underground-2026-09-10` 的顺序）：开局发牌期发起手 + 幸运币，
    /// 调度期先换入、后洗回。
    #[test]
    fn real_log_shape_deals_before_mulligan_and_draws_before_returning() {
        let cap = run(&[
            zone(22, "CAP_105", ME, "DECK", "HAND", true, false),
            zone(34, "TLC_606", ME, "DECK", "HAND", true, false),
            zone(24, "CAP_103", ME, "DECK", "HAND", true, false),
            zone(7, "TIME_715", ME, "DECK", "HAND", true, false),
            zone(70, "REV_COIN2", ME, "CREATED", "HAND", true, false),
            // 对手的起手与调度不影响
            zone(61, "", OPP, "DECK", "HAND", true, false),
            zone(10, "CATA_111", ME, "DECK", "HAND", false, true),
            zone(34, "TLC_606", ME, "HAND", "DECK", false, true),
            zone(25, "TLC_600", ME, "DECK", "HAND", false, true),
            zone(7, "TIME_715", ME, "HAND", "DECK", false, true),
            zone(53, "", OPP, "DECK", "HAND", false, true),
            zone(61, "", OPP, "HAND", "DECK", false, true),
            // 第 2 回合的正常抽牌：冻结
            zone(33, "EDR_454", ME, "DECK", "HAND", false, false),
        ]);
        assert!(cap.is_frozen());
        assert_eq!(
            cap.hands(),
            Some(MulliganHands {
                initial: ids(&["CAP_105", "TLC_606", "CAP_103", "TIME_715"]),
                replaced: ids(&["TLC_606", "TIME_715"]),
                final_hand: ids(&["CAP_105", "CAP_103", "CATA_111", "TLC_600"]),
                coin: true,
            })
        );
    }

    /// 合成金标形态（`mulligan-3ec2b7d3412e`）：起手在调度期发，洗回之后的入手才是换入。
    #[test]
    fn synthetic_shape_deals_during_mulligan() {
        let cap = run(&[
            zone(20, "", ME, "CREATED", "DECK", true, false),
            zone(20, "A1", ME, "DECK", "HAND", false, true),
            zone(21, "B2", ME, "DECK", "HAND", false, true),
            zone(22, "C3", ME, "DECK", "HAND", false, true),
            zone(20, "A1", ME, "HAND", "DECK", false, true),
            zone(23, "D4", ME, "DECK", "HAND", false, true),
        ]);
        let hands = cap.hands().expect("有起手");
        assert_eq!(hands.initial, ids(&["A1", "B2", "C3"]));
        assert_eq!(hands.replaced, ids(&["A1"]));
        assert_eq!(hands.final_hand, ids(&["B2", "C3", "D4"]));
        assert!(!hands.coin);
    }

    /// 全换（`mulligan-e8bd1ed4f00a`）：合成夹具里被换走的 A1 又被抽回，照样记成换入。
    #[test]
    fn full_swap_keeps_all_three_as_replaced() {
        let cap = run(&[
            zone(20, "A1", ME, "DECK", "HAND", false, true),
            zone(21, "B2", ME, "DECK", "HAND", false, true),
            zone(22, "C3", ME, "DECK", "HAND", false, true),
            zone(20, "A1", ME, "HAND", "DECK", false, true),
            zone(21, "B2", ME, "HAND", "DECK", false, true),
            zone(22, "C3", ME, "HAND", "DECK", false, true),
            zone(23, "D4", ME, "DECK", "HAND", false, true),
            zone(24, "E5", ME, "DECK", "HAND", false, true),
            zone(20, "A1", ME, "DECK", "HAND", false, true),
        ]);
        let hands = cap.hands().expect("有起手");
        assert_eq!(hands.replaced, ids(&["A1", "B2", "C3"]));
        assert_eq!(hands.final_hand, ids(&["D4", "E5", "A1"]));
    }

    /// 先入手后揭示（`mulligan-e74a100d165a`）：cardId 后补；揭示出来是幸运币的拿掉并置后手。
    #[test]
    fn reveal_backfills_unknown_ids_and_detects_coin() {
        let cap = run(&[
            zone(20, "", ME, "DECK", "HAND", false, true),
            zone(21, "B2", ME, "DECK", "HAND", false, true),
            zone(22, "", ME, "DECK", "HAND", false, true),
            reveal(21, "B2", ME),
            reveal(20, "A1", ME),
            reveal(22, "GAME_005", ME),
        ]);
        let hands = cap.hands().expect("有起手");
        assert_eq!(hands.initial, ids(&["A1", "B2"]));
        assert!(hands.coin, "揭示成幸运币的那张改记后手");
    }

    /// 冻结之后：正常抽牌、重连快照（`CREATED→HAND`）、再来一次调度期入手都不收；揭示仍可后补。
    #[test]
    fn frozen_capture_ignores_later_moves_but_backfills_ids() {
        let mut cap = run(&[
            zone(20, "A1", ME, "DECK", "HAND", true, false),
            zone(21, "", ME, "DECK", "HAND", true, false),
            zone(30, "X9", ME, "DECK", "HAND", false, false),
        ]);
        assert!(cap.is_frozen());
        for ev in [
            zone(31, "Y8", ME, "DECK", "HAND", true, false),
            zone(20, "A1", ME, "HAND", "DECK", false, true),
            reveal(21, "B2", ME),
        ] {
            cap.on_event(&ev, ME);
        }
        let hands = cap.hands().expect("有起手");
        assert_eq!(hands.initial, ids(&["A1", "B2"]));
        assert!(hands.replaced.is_empty());
        assert_eq!(hands.final_hand, ids(&["A1", "B2"]));
    }

    /// 重连快照：`CREATED→HAND` 不是起手；合成局初始快照整条忽略；显式冻结后不再收。
    #[test]
    fn reconnect_snapshots_are_not_opening_hands() {
        let mut cap = run(&[zone(40, "A1", ME, "CREATED", "HAND", true, false)]);
        assert_eq!(cap.hands(), None);
        let mut synth = zone(41, "B2", ME, "DECK", "HAND", true, false);
        if let PowerEvent::Zone {
            synthesized_snapshot,
            ..
        } = &mut synth
        {
            *synthesized_snapshot = Some(true);
        }
        cap.on_event(&synth, ME);
        assert_eq!(cap.hands(), None, "合成快照不算起手");
        cap.freeze();
        cap.on_event(&zone(42, "C3", ME, "DECK", "HAND", true, false), ME);
        assert_eq!(cap.hands(), None);
    }

    #[test]
    fn unresolved_local_player_and_opponent_moves_are_ignored() {
        let mut cap = MulliganCapture::default();
        cap.on_event(&zone(20, "A1", ME, "DECK", "HAND", true, false), 0);
        assert_eq!(cap.hands(), None, "localPlayer 未解析不收");
        cap.on_event(&zone(21, "B2", OPP, "DECK", "HAND", true, false), ME);
        cap.on_event(&zone(21, "B2", OPP, "DECK", "HAND", false, false), ME);
        assert_eq!(cap.hands(), None);
        assert!(!cap.is_frozen(), "对手的区移动不冻结我方取数");
    }

    #[test]
    fn keep_tone_matches_overlay_thresholds() {
        assert_eq!(mulligan_advice_of_keep(55.0), MulliganAdvice::Keep);
        assert_eq!(mulligan_advice_of_keep(54.9), MulliganAdvice::Mid);
        assert_eq!(mulligan_advice_of_keep(45.1), MulliganAdvice::Mid);
        assert_eq!(mulligan_advice_of_keep(45.0), MulliganAdvice::Swap);
    }

    #[test]
    fn advice_needs_trusted_data() {
        let base = MulliganAdviceInput {
            keep: Some(70.0),
            keep_n: Some(1200.0),
            reliable: Some(true),
            sliced: None,
            from_cloud: true,
            sample: false,
            cloud_aggregate: false,
        };
        assert_eq!(mulligan_advice_for(&base), Some(MulliganAdvice::Keep));
        let swap = MulliganAdviceInput {
            keep: Some(30.0),
            ..base
        };
        assert_eq!(mulligan_advice_for(&swap), Some(MulliganAdvice::Swap));
        for bad in [
            MulliganAdviceInput { keep: None, ..base },
            MulliganAdviceInput {
                sample: true,
                ..base
            },
            MulliganAdviceInput {
                cloud_aggregate: true,
                ..base
            },
            MulliganAdviceInput {
                reliable: None,
                ..base
            },
            MulliganAdviceInput {
                keep_n: Some(0.0),
                ..base
            },
            MulliganAdviceInput {
                sliced: Some(false),
                ..base
            },
        ] {
            assert_eq!(mulligan_advice_for(&bad), None, "{bad:?}");
        }
        // 跨原型聚合只对云端数据降级：本地数据照给
        let local = MulliganAdviceInput {
            from_cloud: false,
            cloud_aggregate: true,
            ..base
        };
        assert_eq!(mulligan_advice_for(&local), Some(MulliganAdvice::Keep));
        assert!(!mull_keep_advice_trusted(
            false,
            false,
            Some(true),
            Some(f64::NAN),
            None
        ));
    }

    #[test]
    fn advice_is_written_to_the_opening_hand_only() {
        let card = |id: &str| MatchMulliganCard {
            card_id: id.into(),
            name: id.into(),
            advice: Some(MulliganAdvice::Mid),
        };
        let mut m = MatchMulligan {
            initial: vec![card("A"), card("B")],
            replaced: vec![card("B")],
            final_hand: vec![card("A"), card("C")],
            coin: false,
        };
        attach_mulligan_advice(&mut m, |id| (id == "A").then_some(MulliganAdvice::Keep));
        assert_eq!(m.initial[0].advice, Some(MulliganAdvice::Keep));
        assert_eq!(m.initial[1].advice, None, "没有建议的清掉旧值");
        assert_eq!(
            m.replaced[0].advice,
            Some(MulliganAdvice::Mid),
            "只写 initial"
        );
        assert_eq!(m.final_hand[1].advice, Some(MulliganAdvice::Mid));
    }
}
