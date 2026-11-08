//! 悬浮层阶段机（WASM 批 4 O-00，台账 `ir2/raw/C.md` §1.1）：本帧场景、卡组面板阶段标记、面板 / 贴屏部件
//! 显隐、场景默认展开集 → [`hm_contract::overlay::OverlayVM`]（`AppState.overlay`）。
//!
//! 契约形状在 `hm_contract::overlay`，这里全量重导出并给出唯一的判定入口 [`crate::overlay_vm::overlay_vm`]；宿主帧装配
//! （`hm-app` 的 `compose_frame`）每帧调一次。TS 渲染层本波照旧自己判定（发布仍是 TS 悬浮层），WASM
//! 悬浮层（批 4）读这里的结论。
//!
//! # TS → Rust 逐分支对照
//!
//! | TS | Rust |
//! | --- | --- |
//! | `overlay.ts` `applyDefaultBlockSets` 的场景三元式 | `overlay_scene` |
//! | `overlay.ts` `applyDefaultBlockSets` 的 `matchKey` | `overlay_match_key` |
//! | `panel.ts` `overlaySettling` | `overlay_settling` |
//! | `panel.ts` `overlayPhase`（`overlay.ts` `applyPhase` 的入参拼法） | `overlay_phase`（全屏层 / 独立卡组窗两份入参） |
//! | `panel.ts` `autoExpandKeys` | `auto_expand_keys`（含按族豁免；`prevPhase` 恒按 `''` 算，见「无帧间状态」） |
//! | `panel.ts` `mulliganOfferCards(..).length` | `mulligan_offer_len` |
//! | `panel.ts` `mulliganSectionVisible` | `mulligan_section_visible`（另加客户端牌桌门 [`crate::overlay_vm::ClientTable`]，UI-MULL-1） |
//! | `panel.ts` `oppHandMarkersShouldShow`（全屏层，`soloPanel` 恒空） | `opp_hand_markers_should_show` |
//! | `oppHandMarkers.ts` `buildMarkerChip`（门开着时的胶囊内容，O-07d） | [`hm_contract::overlay::OverlayVM::hand_markers`]（`crate::overlay_stage`） |
//! | `overlay.ts` `panelsDetached`、`arena.ts` `renderArenaDraftPanel` 的 `drafting` 早退、`bg.ts` `deckPanelHiddenForBg` / `oppPanelHiddenForBg` / `bgPanelShouldShow`、`panel.ts` `secretsFallbackToDeck`、`overlay.ts` `boardBase` | [`crate::overlay_vm::overlay_vm`] 的 `panels` / `solo` 段 |
//!
//! # 无帧间状态
//!
//! TS 的 `applyDefaultBlockSets` 带着三份帧间状态：上一帧场景、上一帧锁定态（只在两者有变时重算）与
//! 本局已自动展开集（每键一次）。宿主侧不留帧间状态——帧会被合并 / 去重，宿主记「上一帧」既不可靠也会让
//! 同内容的帧不再相等：
//!
//! - 「第一次离开等待场景时展开持续物 / 入场序」改按「本帧不在等待场景」给出（等价于 TS 的
//!   `prevPhase === ''`——渲染层每局的第一帧正是这一支）；
//! - 「已自动展开过的不再给」由渲染层按 [`hm_contract::overlay::OverlayVM::match_key`] 分局记账、按族比对
//!   （`hm_contract::overlay::overlay_fold_family`），VM 每帧给的是**本帧想要展开**的全集。
//!
//! 由此只有一处口径差（报告登记）：局中把「持续物 / 入场序」开关从关拨到开，TS 不展开（错过了离开等待
//! 那一帧），VM 口径会在下一帧展开一次——这正是审阅 #11 要的效果（开关开着、面板里却是折叠标题）。

pub use hm_contract::overlay::*;

use crate::types::{CardLiteVM, DeckVM, GameVM, HsVM, OppVM};

/// [`overlay_vm`] 读的设置开关（宿主帧装配在 `Ctx` 锁内从设置里抄好）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OverlayFlags {
    pub overlay_enabled: bool,
    pub overlay_preview: bool,
    /// 独立面板窗开着：全屏层不再画四块列表面板（TS `panelsDetached`）
    pub extra_windows: bool,
    /// `uiMode === 'expert'`
    pub expert: bool,
    pub click_through_locked: bool,
    pub show_opponent_panel: bool,
    pub show_secrets: bool,
    pub show_opp_hand_markers: bool,
    pub show_effects: bool,
    pub show_play_order: bool,
    /// TS `showBgPanel !== false`
    pub show_bg_panel: bool,
    /// 主播模式（`streamerMode`）：对手手牌标记层张数少也用收起态（第十四轮 D26）。只在宿主里用，不进 VM
    pub streamer_mode: bool,
}

/// 客户端牌桌是否已经出现（UI-MULL-1），由 LoadingScreen.log 推进：进入 GAMEPLAY 场景（`OnSceneLoaded() …
/// currMode=GAMEPLAY`）时还在加载画面，之后的 `LoadingScreen.OnFadeInComplete()` 才是牌桌淡入完成。BEGIN_MULLIGAN
/// 在开局后约 0.15 秒就写入 Power.log，比淡入早数秒（真机 10-14 那局早约 8 秒），留牌舞台要等牌桌出现再贴。
/// 写不出淡入行的客户端由宿主按超时把 [`ClientTable::Loading`] 当作淡入完成推进，本类型不读时钟。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClientTable {
    /// 还没读到场景切换（LoadingScreen 日志缺失、未开启，或换了日志会话）：不作为显隐门
    #[default]
    Unknown,
    /// 客户端在 GAMEPLAY 以外的场景
    Elsewhere,
    /// 已进入 GAMEPLAY，加载画面还没淡入
    Loading,
    /// 进入 GAMEPLAY 之后加载画面已淡入
    Ready,
}

impl ClientTable {
    /// 场景切换（`LoadingScreen.OnSceneLoaded()` 的 `currMode`）之后的状态。
    #[must_use]
    pub fn from_scene(scene: &str) -> Self {
        if scene == "GAMEPLAY" {
            Self::Loading
        } else {
            Self::Elsewhere
        }
    }

    /// `LoadingScreen.OnFadeInComplete()`：只有进入 GAMEPLAY 之后的那一次算牌桌就绪；其它场景的淡入不改状态。
    #[must_use]
    pub fn on_fade_in_complete(self) -> Self {
        match self {
            Self::Loading | Self::Ready => Self::Ready,
            other => other,
        }
    }
}

/// [`overlay_vm`] 的输入：本帧已叠好的几片 + 三项宿主事实 + 设置开关。
#[derive(Debug, Clone, Copy)]
pub struct OverlayInput<'a> {
    pub game: &'a GameVM,
    pub hs: &'a HsVM,
    pub deck: Option<&'a DeckVM>,
    pub opp: &'a OppVM,
    /// 本帧有战棋 VM（TS `!!state.bg`）
    pub has_bg: bool,
    /// 竞技场选秀界面进行中且不在对局（TS `renderArenaDraftPanel` 的 `drafting`；宿主用
    /// `hm_data::arena_pick_score::{arena_draft_active, arena_draft_panel_visible}` 按 `hs` 算好传入）
    pub arena_draft_ui: bool,
    /// 客户端牌桌是否已出现（[`ClientTable`]；宿主按 LoadingScreen.log 推进后传入）
    pub client_table: ClientTable,
    pub flags: OverlayFlags,
}

/// 本帧的悬浮层阶段机（`AppState.overlay`）。纯函数：同输入同输出、不读时钟。
#[must_use]
pub fn overlay_vm(i: &OverlayInput<'_>) -> OverlayVM {
    let f = i.flags;
    let game = i.game;
    let in_game = game.in_game;
    let scene = overlay_scene(game);
    let settling = overlay_settling(in_game, game.result.as_deref(), i.hs.scene.as_deref());
    // `overlay.ts` `applyPhase` 的入参拼法；`previewable` 随窗口变，分两份给
    let phase_of = |previewable: bool| {
        overlay_phase(&PhaseInput {
            previewable,
            drafting: i.hs.arena_offer.is_some(),
            in_game,
            settling,
            no_deck: i.deck.is_none_or(|d| d.cards.is_empty()),
            bg_game: i.has_bg,
        })
    };

    // 全屏层（`renderOverlayFrame`）：选秀期由 `renderArenaDraftPanel` 收起三块列表面板，面板在独立窗时
    // `hideDetachedPanels` 收起；其余按各面板 render 函数开头的显隐分支
    let skip_panels = i.arena_draft_ui || f.extra_windows;
    let bg_wanted = i.has_bg && f.show_bg_panel;
    let mulligan_hand = i
        .deck
        .and_then(|d| d.mulligan_hand.as_deref())
        .unwrap_or_default();
    let panels = OverlayPanelsVM {
        deck: !skip_panels && !i.has_bg,
        opp: !skip_panels && !i.has_bg && f.show_opponent_panel,
        bg: !skip_panels && bg_wanted,
        arena_stage: i.arena_draft_ui,
        secret_cands: !f.expert
            && !i.arena_draft_ui
            && f.overlay_enabled
            && in_game
            && f.show_secrets,
        mulligan_stage: mulligan_section_visible(
            in_game,
            game.during_mulligan,
            mulligan_offer_len(mulligan_hand),
            game.turn,
            i.client_table,
        ),
        opp_hand_markers: opp_hand_markers_should_show(&HandMarkersInput {
            overlay_enabled: f.overlay_enabled,
            show_opp_hand_markers: f.show_opp_hand_markers,
            in_game,
            battlegrounds: crate::game_type::is_battlegrounds_type(game.game_type.as_deref()),
            hand_len: i.opp.hand.len(),
        }),
        secrets_in_deck: f.expert && f.show_secrets && !f.show_opponent_panel,
    };
    // 独立面板窗（`?panel=`）：卡组窗恒按可预览算阶段；战棋窗看 bgPanelShouldShow；竞技场窗看选秀
    let solo = OverlaySoloVM {
        deck_phase: phase_of(true),
        bg: bg_wanted,
        arena: i.arena_draft_ui,
    };

    // 场景默认展开集：已展开集按跨局重置后的初值（备牌一族豁免），键集是固定折叠键全集——
    // 「每键一次」的帧间记账在渲染层（模块头「无帧间状态」）
    let exempt = OVERLAY_FOLD_AUTO_EXEMPT.map(OverlayFoldKey::as_str);
    let keys = OVERLAY_FOLD_KEYS.map(OverlayFoldKey::as_str);
    let auto_expand = auto_expand_keys(&AutoExpandInput {
        scene,
        expert: f.expert,
        locked: f.click_through_locked,
        show_effects: f.show_effects,
        show_play_order: f.show_play_order,
        auto_expanded: &exempt,
        keys: &keys,
    })
    .into_iter()
    .filter_map(OverlayFoldKey::from_key)
    .collect();
    // 对手手牌标记层的胶囊内容（O-07d，`crate::overlay_stage`）：门开着才给；留牌舞台的评分要读 meta，
    // 不在本帧对局态里，由宿主帧装配另叠（`mulligan` 这里恒空）
    let hand_markers = panels
        .opp_hand_markers
        .then(|| crate::overlay_stage::opp_hand_markers_vm(&i.opp.hand, f.streamer_mode));

    OverlayVM {
        scene,
        match_key: overlay_match_key(game),
        settling,
        phase: phase_of(f.overlay_preview),
        panels,
        solo,
        auto_expand,
        mulligan: None,
        hand_markers,
    }
}

/// 本帧场景（`overlay.ts` `applyDefaultBlockSets`：`!inGame ? 'wait' : turn <= 1 ? 'mull' : myTurn ? 'mine' : 'opp'`）。
fn overlay_scene(game: &GameVM) -> OverlayScene {
    if !game.in_game {
        OverlayScene::Wait
    } else if game.turn <= 1 {
        OverlayScene::Mull
    } else if game.my_turn {
        OverlayScene::Mine
    } else {
        OverlayScene::Opp
    }
}

/// 本局标识（`overlay.ts` `applyDefaultBlockSets`：`${matchStartedAt ?? 0}|${inGame ? 1 : 0}`）。
fn overlay_match_key(game: &GameVM) -> String {
    format!(
        "{}|{}",
        game.match_started_at.unwrap_or(0),
        u8::from(game.in_game)
    )
}

/// 结算画面（`panel.ts` `overlaySettling`，§6.13 结算态 / IR-F-04-r1）：对局已结束（`inGame=false`、胜负已写好），
/// 炉石还停在 GAMEPLAY。这段时间不是局间等待——卡组面板要留着这一局的牌表与结果行；回到主界面才进等待态。
/// `result` 按 JS 真值判（空串不算）。
fn overlay_settling(in_game: bool, result: Option<&str>, scene: Option<&str>) -> bool {
    !in_game && result.is_some_and(|r| !r.is_empty()) && scene == Some("GAMEPLAY")
}

/// [`overlay_phase`] 的入参（TS `overlayPhase` 的对象参数去掉恒真的 `deckHosted`：只给全屏层与独立卡组窗算）。
#[derive(Debug, Clone, Copy, Default)]
struct PhaseInput {
    /// 预览开着或本窗口是独立面板窗
    previewable: bool,
    /// `!!hs.arenaOffer`（竞技场选秀：局外但舞台 / 列表要显示）
    drafting: bool,
    in_game: bool,
    settling: bool,
    /// `!deck?.cards.length`
    no_deck: bool,
    /// `!!state.bg`
    bg_game: bool,
}

/// 卡组面板阶段标记（`panel.ts` `overlayPhase`，§6.13）：只在预览或独立卡组窗里设；竞技场选秀、结算画面
/// （IR-F-04-r1）都不设（只承载 opp / bg / arena 的独立窗在契约里没有阶段字段）；局外 = waiting，局内无卡组 =
/// nodeck（战棋局不进：卡组面板整块隐藏，「未检测到卡组」不是战棋的事）。
fn overlay_phase(o: &PhaseInput) -> Option<OverlayPhase> {
    if !o.previewable || o.drafting || o.settling {
        return None;
    }
    if !o.in_game {
        return Some(OverlayPhase::Waiting);
    }
    (o.no_deck && !o.bg_game).then_some(OverlayPhase::NoDeck)
}

/// [`auto_expand_keys`] 的入参（TS `AutoExpandInput` 去掉 `prevPhase`：宿主不留帧间状态，恒按 `''` 算）。
#[derive(Debug, Clone, Copy)]
struct AutoExpandInput<'a> {
    scene: OverlayScene,
    expert: bool,
    locked: bool,
    show_effects: bool,
    show_play_order: bool,
    /// 本局已自动展开过的键（含被豁免的族基键 `spare`）
    auto_expanded: &'a [&'a str],
    /// 当前存在的全部折叠键（含按组动态追加的 `spare:<ownerCardId>`）
    keys: &'a [&'a str],
}

/// 本帧应当自动展开哪些折叠键（`panel.ts` `autoExpandKeys`，§6.4）：
///
/// - 只增不减：返回的键一律置为展开，永远不返回「该折起」的键；
/// - 每键本局一次：已在 `auto_expanded` 里的（或其族在里面的）不再返回；
/// - 专家档与锁定穿透档都按 more 档渲染：本局还没自动展开过的键一次性展开；
/// - 普通模式：不在等待场景时给开着的持续物 / 入场序（TS「第一次离开等待」那一支，见模块头）；对方回合额外给
///   奥秘助手。
fn auto_expand_keys<'a>(input: &AutoExpandInput<'a>) -> Vec<&'a str> {
    let fresh = |keys: &[&'a str]| -> Vec<&'a str> {
        keys.iter()
            .copied()
            .filter(|&k| {
                !input.auto_expanded.contains(&k)
                    && !input.auto_expanded.contains(&overlay_fold_family(k))
            })
            .collect()
    };
    if input.expert || input.locked {
        return fresh(input.keys);
    }
    let mut out: Vec<&'a str> = Vec::new();
    if input.scene != OverlayScene::Wait {
        if input.show_effects {
            out.extend([
                OverlayFoldKey::FxMine.as_str(),
                OverlayFoldKey::FxOpp.as_str(),
            ]);
        }
        if input.show_play_order {
            out.extend([
                OverlayFoldKey::PoMine.as_str(),
                OverlayFoldKey::PoOpp.as_str(),
            ]);
        }
    }
    // 普通模式的助手区块（调度 / 抽牌概率 / 关键牌）根本不进面板，没有什么可自动展开；对方回合额外展开一次奥秘助手
    if input.scene == OverlayScene::Opp {
        out.push(OverlayFoldKey::Secrets.as_str());
    }
    fresh(&out)
}

/// 贴牌舞台的调度候选张数（`panel.ts` `mulliganOfferCards(hand).length`）：去掉幸运币（后手币不在换牌区），
/// 3 张或 4 张即可出，多的截到 4，不足 3 张不出。
fn mulligan_offer_len(hand: &[CardLiteVM]) -> usize {
    let n = hand
        .iter()
        .filter(|c| !crate::card_id::is_the_coin(&c.card_id))
        .count();
    match n {
        4.. => 4,
        3 => 3,
        _ => 0,
    }
}

/// 留牌贴牌舞台（`panel.ts` `mulliganSectionVisible`）：BEGIN_MULLIGAN 之后贴、已离开换牌（含重连的
/// `Some(false)`）必收；尚未收到 STEP 事件时仍按 `turn ≤ 1` 的调度手牌窗口贴，避免画面上有牌、层上空白。
/// 牌桌还没出现（[`ClientTable::Loading`] / [`ClientTable::Elsewhere`]）时一律不贴；没有场景信息
/// （[`ClientTable::Unknown`]）时不拦。
fn mulligan_section_visible(
    in_game: bool,
    during_mulligan: Option<bool>,
    offer_len: usize,
    turn: i64,
    table: ClientTable,
) -> bool {
    if !in_game || offer_len == 0 || !matches!(table, ClientTable::Unknown | ClientTable::Ready) {
        return false;
    }
    during_mulligan.unwrap_or(turn <= 1)
}

/// [`opp_hand_markers_should_show`] 的入参（TS `oppHandMarkersShouldShow` 去掉恒空的 `soloPanel`）。
#[derive(Debug, Clone, Copy)]
struct HandMarkersInput {
    overlay_enabled: bool,
    show_opp_hand_markers: bool,
    in_game: bool,
    battlegrounds: bool,
    hand_len: usize,
}

/// 对手手牌标记层（`panel.ts` `oppHandMarkersShouldShow`）：五个条件缺一不可；独立面板窗永远不出
/// （本函数只给全屏层用）。普通 / 专家两档都出（ROADMAP U2「对手手牌是对局事实类」）。
fn opp_hand_markers_should_show(o: &HandMarkersInput) -> bool {
    o.overlay_enabled && o.show_opp_hand_markers && o.in_game && !o.battlegrounds && o.hand_len > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ArenaOfferVM, CardVM, OppHandCardVM};

    /* ───────── 平移 TS `overlayCounters.test.ts`：autoExpandKeys（WP-4b #10 / #11） ───────── */

    const FOLD_KEYS: [&str; 6] = ["secrets", "fxMine", "fxOpp", "poMine", "poOpp", "spare"];
    /// 跨局重置后调用方预先登记的族（备牌只由用户说了算）
    const RESET_EXPANDED: [&str; 1] = ["spare"];

    fn expand_input<'a>(
        scene: OverlayScene,
        auto_expanded: &'a [&'a str],
        keys: &'a [&'a str],
    ) -> AutoExpandInput<'a> {
        AutoExpandInput {
            scene,
            expert: true,
            locked: false,
            show_effects: true,
            show_play_order: true,
            auto_expanded,
            keys,
        }
    }

    /// 「autoExpandKeys：专家 / 锁定态只展开『本局还没自动展开过』的键」
    #[test]
    fn auto_expand_expert_and_locked_only_fresh_keys() {
        let base = expand_input(OverlayScene::Mull, &RESET_EXPANDED, &FOLD_KEYS);
        // 首次：除备牌外全部展开
        assert_eq!(
            auto_expand_keys(&base),
            ["secrets", "fxMine", "fxOpp", "poMine", "poOpp"]
        );
        // 调用方登记之后再换场景：一个都不再返回——用户手动折起的区块不会被回合切换重新打开
        let registered = ["spare", "secrets", "fxMine", "fxOpp", "poMine", "poOpp"];
        let after = AutoExpandInput {
            auto_expanded: &registered,
            ..base
        };
        assert!(auto_expand_keys(&AutoExpandInput {
            scene: OverlayScene::Opp,
            ..after
        })
        .is_empty());
        assert!(auto_expand_keys(&AutoExpandInput {
            scene: OverlayScene::Mine,
            ..after
        })
        .is_empty());
        // 锁定穿透档与专家档同一条路径
        assert_eq!(
            auto_expand_keys(&AutoExpandInput {
                expert: false,
                locked: true,
                ..base
            }),
            ["secrets", "fxMine", "fxOpp", "poMine", "poOpp"]
        );
    }

    /// 「autoExpandKeys：备牌一族永不自动展开（含按组的动态键）」
    #[test]
    fn auto_expand_never_reopens_spare_family() {
        let keys = [
            "secrets",
            "fxMine",
            "fxOpp",
            "poMine",
            "poOpp",
            "spare",
            "spare:ETC_080",
            "spare:MODULE_1",
        ];
        let out = auto_expand_keys(&expand_input(OverlayScene::Mull, &RESET_EXPANDED, &keys));
        assert!(
            !out.iter().any(|k| overlay_fold_family(k) == "spare"),
            "备牌折起后不得被场景切换重新展开：{out:?}"
        );
    }

    /// 「autoExpandKeys：普通模式进入对局时把开着的持续物 / 入场序各展开一次」
    #[test]
    fn auto_expand_normal_mode_on_leaving_wait() {
        let common = AutoExpandInput {
            expert: false,
            ..expand_input(OverlayScene::Mull, &RESET_EXPANDED, &FOLD_KEYS)
        };
        // 进入调度：两个开关都开着，四个键一次性展开
        assert_eq!(
            auto_expand_keys(&common),
            ["fxMine", "fxOpp", "poMine", "poOpp"]
        );
        // 等待场景什么都不给
        assert!(auto_expand_keys(&AutoExpandInput {
            scene: OverlayScene::Wait,
            ..common
        })
        .is_empty());
        // 开关关着就不展开：自动展开不得替用户打开他关掉的模块
        assert!(auto_expand_keys(&AutoExpandInput {
            show_effects: false,
            show_play_order: false,
            ..common
        })
        .is_empty());
        // 渲染层登记过之后，局中回合切换不再重复展开
        let registered = ["spare", "fxMine", "fxOpp", "poMine", "poOpp"];
        let mid_game = AutoExpandInput {
            auto_expanded: &registered,
            ..common
        };
        assert!(auto_expand_keys(&AutoExpandInput {
            scene: OverlayScene::Mine,
            ..mid_game
        })
        .is_empty());
        // 对方回合额外展开奥秘助手一次
        assert_eq!(
            auto_expand_keys(&AutoExpandInput {
                scene: OverlayScene::Opp,
                ..mid_game
            }),
            ["secrets"]
        );
        // 已经自动展开过就不再返回（手动折起的奥秘不会被下一个对方回合掰开）
        let with_secrets = ["spare", "fxMine", "fxOpp", "poMine", "poOpp", "secrets"];
        assert!(auto_expand_keys(&AutoExpandInput {
            scene: OverlayScene::Opp,
            auto_expanded: &with_secrets,
            ..common
        })
        .is_empty());
    }

    /* ───────── 平移 TS `overlayCounters.test.ts`：mulliganSectionVisible / mulliganOfferCards ───────── */

    #[test]
    fn mulligan_section_visibility() {
        for table in [ClientTable::Unknown, ClientTable::Ready] {
            assert!(!mulligan_section_visible(true, Some(true), 0, 0, table));
            assert!(mulligan_section_visible(true, Some(true), 3, 0, table));
            assert!(!mulligan_section_visible(true, Some(false), 3, 0, table));
            assert!(mulligan_section_visible(true, None, 3, 0, table));
            assert!(!mulligan_section_visible(true, None, 3, 2, table));
            // 局外一律不贴
            assert!(!mulligan_section_visible(false, Some(true), 4, 0, table));
        }
        // 牌桌还没出现：调度中也不贴
        for table in [ClientTable::Loading, ClientTable::Elsewhere] {
            assert!(!mulligan_section_visible(true, Some(true), 3, 0, table));
            assert!(!mulligan_section_visible(true, None, 3, 0, table));
        }
    }

    /// UI-MULL-1：LoadingScreen.log 的场景切换与淡入推进牌桌状态（顺序取自真机日志
    /// `docs/acceptance/wave-b-2026-10-14/hs/LoadingScreen.log.redacted.log` 49–211 行）。
    #[test]
    fn client_table_follows_loading_screen() {
        let mut t = ClientTable::default();
        assert_eq!(t, ClientTable::Unknown);
        assert_eq!(
            t.on_fade_in_complete(),
            ClientTable::Unknown,
            "没有场景时淡入不算数"
        );
        t = ClientTable::from_scene("TOURNAMENT");
        assert_eq!(
            t.on_fade_in_complete(),
            ClientTable::Elsewhere,
            "别的场景淡入不算牌桌"
        );
        t = ClientTable::from_scene("GAMEPLAY");
        assert_eq!(t, ClientTable::Loading);
        t = t.on_fade_in_complete();
        assert_eq!(t, ClientTable::Ready);
        assert_eq!(t.on_fade_in_complete(), ClientTable::Ready);
        // 结算回到选牌界面：离开 GAMEPLAY，之后那次淡入属于新场景
        t = ClientTable::from_scene("TOURNAMENT").on_fade_in_complete();
        assert_eq!(t, ClientTable::Elsewhere);
        // 下一局重新进 GAMEPLAY：又要等淡入
        assert_eq!(ClientTable::from_scene("GAMEPLAY"), ClientTable::Loading);
    }

    /// UI-MULL-1：BEGIN_MULLIGAN 已到但牌桌未淡入不贴、淡入后贴、离开调度收起；重连（`Some(false)`）在牌桌就绪后
    /// 也不贴。
    #[test]
    fn mulligan_stage_waits_for_the_table_fade_in() {
        let mut f = Frame::new();
        f.game = game(true, 0, false);
        f.game.during_mulligan = Some(true);
        f.deck = Some(DeckVM {
            mulligan_hand: Some(vec![lite("A1"), lite("B2"), lite("C3")]),
            ..deck_of(12)
        });
        f.client_table = ClientTable::from_scene("GAMEPLAY");
        assert!(!f.vm().panels.mulligan_stage, "加载画面还没淡入");
        f.client_table = f.client_table.on_fade_in_complete();
        assert!(f.vm().panels.mulligan_stage, "淡入后贴");
        f.game.during_mulligan = Some(false);
        f.game.turn = 2;
        assert!(!f.vm().panels.mulligan_stage, "离开调度收起");
        // 重连：调度早已结束（during_mulligan = Some(false)），牌桌就绪也不贴
        f.game.turn = 1;
        assert!(!f.vm().panels.mulligan_stage);
        // 没有 LoadingScreen 信息：按原门（BEGIN_MULLIGAN 即贴）
        f.client_table = ClientTable::Unknown;
        f.game.during_mulligan = Some(true);
        assert!(f.vm().panels.mulligan_stage);
    }

    fn lite(card_id: &str) -> CardLiteVM {
        CardLiteVM {
            card_id: card_id.to_string(),
            ..CardLiteVM::default()
        }
    }

    /// 幸运币不算候选；3 张或 4 张即可出、多的截到 4、不足 3 张不出（TS 断言：`[币, 甲, 乙]` → 不足 3 张）。
    #[test]
    fn mulligan_offer_len_drops_coin_and_clamps() {
        assert_eq!(
            mulligan_offer_len(&[lite("GAME_005"), lite("A1"), lite("B2")]),
            0
        );
        assert_eq!(mulligan_offer_len(&[lite("A1"), lite("B2"), lite("C3")]), 3);
        assert_eq!(
            mulligan_offer_len(&[lite("GAME_005"), lite("A1"), lite("B2"), lite("C3")]),
            3
        );
        assert_eq!(
            mulligan_offer_len(&[lite("A1"), lite("B2"), lite("C3"), lite("D4"), lite("E5")]),
            4
        );
        assert_eq!(mulligan_offer_len(&[]), 0);
    }

    /* ───────── 平移 TS `overlayOppHandMarkersDom.test.ts`：oppHandMarkersShouldShow ───────── */

    /// 「五个条件缺一不可」（独立面板窗那一条由调用面保证：本函数只给全屏层用）
    #[test]
    fn opp_hand_markers_need_all_five_conditions() {
        let base = HandMarkersInput {
            overlay_enabled: true,
            show_opp_hand_markers: true,
            in_game: true,
            battlegrounds: false,
            hand_len: 4,
        };
        assert!(opp_hand_markers_should_show(&base));
        for off in [
            HandMarkersInput {
                overlay_enabled: false,
                ..base
            },
            HandMarkersInput {
                show_opp_hand_markers: false,
                ..base
            },
            HandMarkersInput {
                in_game: false,
                ..base
            },
            HandMarkersInput {
                battlegrounds: true,
                ..base
            },
            HandMarkersInput {
                hand_len: 0,
                ..base
            },
        ] {
            assert!(!opp_hand_markers_should_show(&off), "{off:?}");
        }
    }

    /* ───────── 场景 / 本局标识 / 结算 / 阶段 ───────── */

    fn game(in_game: bool, turn: i64, my_turn: bool) -> GameVM {
        GameVM {
            in_game,
            turn,
            my_turn,
            ..GameVM::default()
        }
    }

    #[test]
    fn scene_follows_in_game_turn_and_side() {
        assert_eq!(overlay_scene(&game(false, 9, true)), OverlayScene::Wait);
        assert_eq!(overlay_scene(&game(true, 0, false)), OverlayScene::Mull);
        assert_eq!(overlay_scene(&game(true, 1, true)), OverlayScene::Mull);
        assert_eq!(overlay_scene(&game(true, 2, true)), OverlayScene::Mine);
        assert_eq!(overlay_scene(&game(true, 3, false)), OverlayScene::Opp);
    }

    #[test]
    fn match_key_is_started_at_and_in_game() {
        let mut g = game(true, 3, true);
        g.match_started_at = Some(1_758_600_000_000);
        assert_eq!(overlay_match_key(&g), "1758600000000|1");
        g.in_game = false;
        assert_eq!(overlay_match_key(&g), "1758600000000|0");
        assert_eq!(overlay_match_key(&GameVM::default()), "0|0");
    }

    /// IR-F-04-r1：结算画面 = 局外 + 胜负已出 + 炉石仍在 GAMEPLAY；回到主界面 / 对局中 / 无结果都不是。
    #[test]
    fn settling_needs_result_and_gameplay_scene() {
        assert!(overlay_settling(false, Some("WON"), Some("GAMEPLAY")));
        assert!(overlay_settling(false, Some("LOST"), Some("GAMEPLAY")));
        assert!(!overlay_settling(false, Some("LOST"), Some("HUB")));
        assert!(!overlay_settling(true, Some("WON"), Some("GAMEPLAY")));
        assert!(!overlay_settling(false, None, Some("GAMEPLAY")));
        assert!(!overlay_settling(false, Some(""), Some("GAMEPLAY")));
        assert!(!overlay_settling(false, Some("WON"), None));
    }

    /// `overlayPhase` 每条早退分支各一例。
    #[test]
    fn phase_branches() {
        let waiting = PhaseInput {
            previewable: true,
            ..PhaseInput::default()
        };
        assert_eq!(overlay_phase(&waiting), Some(OverlayPhase::Waiting));
        for off in [
            PhaseInput {
                previewable: false,
                ..waiting
            },
            PhaseInput {
                drafting: true,
                ..waiting
            },
            PhaseInput {
                settling: true,
                ..waiting
            },
        ] {
            assert_eq!(overlay_phase(&off), None, "{off:?}");
        }
        let in_game = PhaseInput {
            in_game: true,
            ..waiting
        };
        assert_eq!(overlay_phase(&in_game), None, "局内有卡组不挂标记");
        let no_deck = PhaseInput {
            no_deck: true,
            ..in_game
        };
        assert_eq!(overlay_phase(&no_deck), Some(OverlayPhase::NoDeck));
        assert_eq!(
            overlay_phase(&PhaseInput {
                bg_game: true,
                ..no_deck
            }),
            None,
            "战棋局不进 nodeck"
        );
    }

    /* ───────── 整个 VM：平移悬浮层 DOM 用例里的阶段 / 面板断言 ───────── */

    fn deck_of(n: usize) -> DeckVM {
        DeckVM {
            name: "冰法".to_string(),
            cards: (0..n)
                .map(|k| CardVM {
                    card_id: format!("CS2_{k:03}"),
                    initial: 2,
                    remaining: 2,
                    ..CardVM::default()
                })
                .collect(),
            ..DeckVM::default()
        }
    }

    fn defaults() -> OverlayFlags {
        OverlayFlags {
            overlay_enabled: true,
            show_opponent_panel: true,
            show_secrets: true,
            show_opp_hand_markers: true,
            show_bg_panel: true,
            ..OverlayFlags::default()
        }
    }

    /// 一帧的输入（各片按需改）。
    struct Frame {
        game: GameVM,
        hs: HsVM,
        deck: Option<DeckVM>,
        opp: OppVM,
        has_bg: bool,
        arena_draft_ui: bool,
        client_table: ClientTable,
        flags: OverlayFlags,
    }

    impl Frame {
        fn new() -> Self {
            Frame {
                game: GameVM::default(),
                hs: HsVM {
                    process_running: true,
                    ..HsVM::default()
                },
                deck: Some(deck_of(12)),
                opp: OppVM::default(),
                has_bg: false,
                arena_draft_ui: false,
                client_table: ClientTable::default(),
                flags: defaults(),
            }
        }

        fn vm(&self) -> OverlayVM {
            overlay_vm(&OverlayInput {
                game: &self.game,
                hs: &self.hs,
                deck: self.deck.as_ref(),
                opp: &self.opp,
                has_bg: self.has_bg,
                arena_draft_ui: self.arena_draft_ui,
                client_table: self.client_table,
                flags: self.flags,
            })
        }
    }

    /// `overlayWaitingDom`「预览悬浮层：等待卡……」的阶段序列：预览开 → waiting；预览关 → 不挂；
    /// 局内无卡组 → nodeck；局内有卡组 → 不挂。
    #[test]
    fn preview_layer_phase_sequence() {
        let mut f = Frame::new();
        f.flags.overlay_preview = true;
        f.hs.scene = Some("COLLECTIONMANAGER".to_string());
        assert_eq!(f.vm().phase, Some(OverlayPhase::Waiting));
        f.flags.overlay_preview = false;
        assert_eq!(f.vm().phase, None);
        f.flags.overlay_preview = true;
        assert_eq!(f.vm().phase, Some(OverlayPhase::Waiting));
        f.deck = None;
        f.game = game(true, 2, true);
        assert_eq!(f.vm().phase, Some(OverlayPhase::NoDeck));
        f.deck = Some(deck_of(12));
        f.game = game(true, 3, true);
        assert_eq!(f.vm().phase, None);
        // 竞技场三选一挂着（局外）：舞台 / 列表要显示，不挂等待标记
        f.game = GameVM::default();
        f.hs.arena_offer = Some(ArenaOfferVM::default());
        assert_eq!(f.vm().phase, None);
        assert_eq!(f.vm().solo.deck_phase, None);
    }

    /// `overlaySoloWaitingDom`：独立卡组窗（预览关、面板在独立窗、炉石没开）照样进 waiting；全屏层预览关不挂。
    #[test]
    fn solo_deck_window_waits_without_preview() {
        let mut f = Frame::new();
        f.flags.extra_windows = true;
        f.hs.process_running = false;
        let vm = f.vm();
        assert_eq!(vm.solo.deck_phase, Some(OverlayPhase::Waiting));
        assert_eq!(vm.phase, None);
    }

    /// `overlaySoloSettleDom`（IR-F-04-r1）：独立卡组窗对局中不挂标记；结算画面（局外、胜负已出、仍在 GAMEPLAY）
    /// 不挂、`settling` 为真；回到主界面才进 waiting。
    #[test]
    fn solo_deck_window_keeps_result_while_settling() {
        let mut f = Frame::new();
        f.flags.extra_windows = true;
        f.hs.scene = Some("GAMEPLAY".to_string());
        f.game = game(true, 9, true);
        f.game.match_started_at = Some(1_758_600_000_000);
        let vm = f.vm();
        assert_eq!(vm.solo.deck_phase, None, "对局中不该有阶段标记");
        assert!(!vm.settling);

        for result in ["WON", "LOST"] {
            f.game.in_game = false;
            f.game.result = Some(result.to_string());
            let vm = f.vm();
            assert!(vm.settling, "{result}");
            assert_eq!(vm.solo.deck_phase, None, "结算期不该挂任何阶段标记");
            assert_eq!(vm.scene, OverlayScene::Wait);
            assert_eq!(vm.match_key, "1758600000000|0");
        }

        f.hs.scene = Some("HUB".to_string());
        let vm = f.vm();
        assert!(!vm.settling);
        assert_eq!(
            vm.solo.deck_phase,
            Some(OverlayPhase::Waiting),
            "回到主界面没进等待态"
        );
    }

    /// `overlayPanelsIrDom` IR-F-04：构筑局预览、卡组未识别 → nodeck，对手面板照常；战棋局不进 nodeck，
    /// 卡组 / 对手面板收起（`deckPanelHiddenForBg` / `oppPanelHiddenForBg`）、战棋面板出（`bgPanelShouldShow`）。
    #[test]
    fn nodeck_is_constructed_only_and_bg_hides_constructed_panels() {
        let mut f = Frame::new();
        f.flags.overlay_preview = true;
        f.deck = None;
        f.game = game(true, 3, true);
        f.game.game_type = Some("GT_RANKED".to_string());
        let vm = f.vm();
        assert_eq!(vm.phase, Some(OverlayPhase::NoDeck));
        assert!(vm.panels.deck && vm.panels.opp && !vm.panels.bg);

        f.has_bg = true;
        f.game.game_type = Some("GT_BATTLEGROUNDS".to_string());
        let vm = f.vm();
        assert_ne!(vm.phase, Some(OverlayPhase::NoDeck), "战棋局进了 nodeck");
        assert!(!vm.panels.deck, "IR-F-20：战棋局全屏层藏卡组面板");
        assert!(!vm.panels.opp, "IR-F-20：战棋局全屏层藏对手面板");
        assert!(vm.panels.bg);
        assert!(vm.solo.bg);
        // showBgPanel 关掉：全屏层与独立战棋窗都不出（`bgPanelShouldShow(true, false)`）
        f.flags.show_bg_panel = false;
        let vm = f.vm();
        assert!(!vm.panels.bg && !vm.solo.bg);
    }

    /// 选秀期（`renderArenaDraftPanel` 早退）收起三块列表面板、出三选一舞台；面板在独立窗（`panelsDetached`）
    /// 时全屏层同样收起三块列表面板，但贴屏部件（留牌舞台 / 手牌标记）照画。
    #[test]
    fn drafting_and_detached_hide_list_panels_only() {
        let mut f = Frame::new();
        f.arena_draft_ui = true;
        let vm = f.vm();
        assert!(!vm.panels.deck && !vm.panels.opp && !vm.panels.bg);
        assert!(vm.panels.arena_stage && vm.solo.arena);
        assert!(!vm.panels.secret_cands);

        let mut f = Frame::new();
        f.flags.extra_windows = true;
        f.game = game(true, 0, false);
        f.game.during_mulligan = Some(true);
        f.deck = Some(DeckVM {
            mulligan_hand: Some(vec![lite("A1"), lite("B2"), lite("C3"), lite("GAME_005")]),
            ..deck_of(12)
        });
        f.opp.hand = vec![OppHandCardVM::default(); 4];
        let vm = f.vm();
        assert!(!vm.panels.deck && !vm.panels.opp && !vm.panels.bg);
        assert!(!vm.panels.arena_stage);
        assert!(vm.panels.mulligan_stage, "面板在独立窗时留牌舞台照画");
        assert!(vm.panels.opp_hand_markers, "面板在独立窗时手牌标记照画");
        assert!(vm.panels.secret_cands, "普通模式对局中出奥秘浮窗的门");
    }

    /// 对手面板跟 showOpponentPanel；奥秘助手退到卡组面板只在专家模式（`secretsFallbackToDeck(true, false)`）；
    /// 贴屏奥秘浮窗只在普通模式（`boardBase` 看 `normal`）。
    #[test]
    fn opponent_panel_switch_and_secret_placement() {
        let mut f = Frame::new();
        f.game = game(true, 4, false);
        f.flags.show_opponent_panel = false;
        let vm = f.vm();
        assert!(vm.panels.deck && !vm.panels.opp);
        assert!(!vm.panels.secrets_in_deck, "普通模式奥秘助手不进卡组面板");
        assert!(vm.panels.secret_cands);

        f.flags.expert = true;
        let vm = f.vm();
        assert!(vm.panels.secrets_in_deck);
        assert!(!vm.panels.secret_cands, "专家模式不出贴屏奥秘浮窗");
        f.flags.show_secrets = false;
        assert!(!f.vm().panels.secrets_in_deck);
    }

    /// 场景默认展开集（VM 口径）：普通模式等待场景什么都不展开；进局后按开关给持续物 / 入场序，对方回合加奥秘；
    /// 专家 / 锁定档给五个固定键；备牌一族永不出现。
    #[test]
    fn vm_auto_expand_by_scene_and_mode() {
        use OverlayFoldKey as K;
        let mut f = Frame::new();
        f.flags.show_effects = true;
        f.flags.show_play_order = true;
        assert!(f.vm().auto_expand.is_empty(), "等待场景不展开");
        f.game = game(true, 1, false);
        assert_eq!(
            f.vm().auto_expand,
            [K::FxMine, K::FxOpp, K::PoMine, K::PoOpp]
        );
        f.game = game(true, 5, false);
        assert_eq!(
            f.vm().auto_expand,
            [K::FxMine, K::FxOpp, K::PoMine, K::PoOpp, K::Secrets]
        );
        f.flags.show_effects = false;
        f.flags.show_play_order = false;
        assert_eq!(f.vm().auto_expand, [K::Secrets]);

        let all = [K::Secrets, K::FxMine, K::FxOpp, K::PoMine, K::PoOpp];
        f.flags.click_through_locked = true;
        assert_eq!(f.vm().auto_expand, all, "锁定穿透档按 more 档");
        f.flags.click_through_locked = false;
        f.flags.expert = true;
        f.game = GameVM::default();
        assert_eq!(
            f.vm().auto_expand,
            all,
            "专家档等待场景也全展开（跨局重置后）"
        );
        assert!(!f
            .vm()
            .auto_expand
            .iter()
            .any(|k| OVERLAY_FOLD_AUTO_EXEMPT.contains(k)));
    }

    /// 同输入同输出：VM 不读时钟、不带帧间状态（热帧去重依赖它）。
    #[test]
    fn vm_is_a_pure_function_of_the_frame() {
        let mut f = Frame::new();
        f.game = game(true, 6, true);
        f.game.match_started_at = Some(42);
        assert_eq!(f.vm(), f.vm());
        assert_eq!(f.vm().match_key, "42|1");
        assert_eq!(f.vm().scene, OverlayScene::Mine);
    }

    /// O-07d：标记层的胶囊内容跟着 `panels.oppHandMarkers` 的门走（门关着不给），逐张与 `opp.hand` 同下标；
    /// 留牌舞台的评分要读 meta，VM 里恒空（宿主帧装配另叠）。
    #[test]
    fn hand_markers_follow_the_layer_gate() {
        let mut f = Frame::new();
        f.game = game(true, 4, false);
        f.game.game_type = Some("GT_RANKED".to_string());
        f.opp.hand = vec![
            // tracker 组装手牌时已标好 `known`（`game_view::decorate_opp_hand`），胶囊只读它
            OppHandCardVM {
                turn: 5,
                origin: crate::types::OppHandOrigin::Drawn,
                card_id: Some("CS2_029".to_string()),
                name: Some("火球术".to_string()),
                cost: Some(4),
                known: Some(true),
                ..OppHandCardVM::default()
            },
            OppHandCardVM::default(),
        ];
        let vm = f.vm();
        assert!(vm.panels.opp_hand_markers);
        let markers = vm.hand_markers.expect("门开着应给胶囊");
        assert!(!markers.compact);
        assert_eq!(markers.chips.len(), 2);
        assert_eq!(markers.chips[0].name.as_deref(), Some("火球术"));
        assert_eq!(markers.chips[0].cost, Some(4));
        assert_eq!(vm.mulligan, None, "留牌评分不在 VM 里算");

        f.flags.show_opp_hand_markers = false;
        assert_eq!(f.vm().hand_markers, None);
        f.flags.show_opp_hand_markers = true;
        f.game.game_type = Some("GT_BATTLEGROUNDS".to_string());
        assert_eq!(f.vm().hand_markers, None, "战棋没有对手手牌扇形");
        f.game.game_type = Some("GT_RANKED".to_string());
        f.opp.hand.clear();
        assert_eq!(f.vm().hand_markers, None);
    }

    /// 第十四轮 D26：主播模式只把标记层换成收起态（3 张也收），VM 其余部分与关着时相同。
    #[test]
    fn streamer_mode_only_collapses_hand_markers() {
        let mut f = Frame::new();
        f.game = game(true, 4, false);
        f.game.game_type = Some("GT_RANKED".to_string());
        f.opp.hand = vec![
            // tracker 组装手牌时已标好 `known`（`game_view::decorate_opp_hand`），胶囊只读它
            OppHandCardVM {
                turn: 5,
                origin: crate::types::OppHandOrigin::Drawn,
                card_id: Some("CS2_029".to_string()),
                name: Some("火球术".to_string()),
                cost: Some(4),
                known: Some(true),
                ..OppHandCardVM::default()
            },
            OppHandCardVM::default(),
            OppHandCardVM::default(),
        ];
        let off = f.vm();
        f.flags.streamer_mode = true;
        let on = f.vm();
        assert!(!off.hand_markers.clone().expect("门开着应给胶囊").compact);
        let collapsed = on.hand_markers.clone().expect("门开着应给胶囊");
        assert!(collapsed.compact, "3 张也收起");
        assert_eq!(collapsed.chips.len(), 3);
        assert_eq!(
            (collapsed.chips[0].name.as_deref(), collapsed.chips[0].cost),
            (None, Some(4))
        );
        assert_eq!(
            OverlayVM {
                hand_markers: None,
                ..on
            },
            OverlayVM {
                hand_markers: None,
                ..off
            },
            "标记层以外的阶段 / 显隐 / 展开不变"
        );
    }
}
