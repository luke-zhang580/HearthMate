//! 构筑对手面板 / 奥秘 / 墓地 / 持续物 / 场面标记的宿主口径（WASM 批 4 O-02，台账 `ir2/raw/C.md` §1.1）。
//!
//! 契约形状在 `hm_contract::opp_panel`（这里全量重导出），判定分两处落地：
//!
//! - **对局态 VM 上的语义字段**：tracker 组装 `OppVM` / `SecretVM` / `GraveVM` / `BoardVM` / `EffectsVM` 时调这里的
//!   `decorate_*` / [`sort_secret_candidates`]，与 VM 同一份快照、进 `tracker_vm` 金标；
//! - **对手面板 VM**（[`opp_panel_vm`] → `AppState.oppPanel`）与原型云端胜率（[`cloud_wr_of`] → `OppArchetypeVM.cloudWr`）：
//!   要读设置 / 云统计分片 / 预览开关与主播脱敏之后的名字，由宿主帧装配（`hm-app` 的 `compose_frame`）在锁外叠上。
//!
//! TS 渲染层本波照旧自己算（发布仍是 TS 悬浮层），WASM 悬浮层（批 4 页面包）读这里的结论。
//!
//! # TS → Rust 逐项对照
//!
//! | TS | Rust |
//! | --- | --- |
//! | `shared/overlay/panel.ts` `oppHandSource` / `oppHandKnown` / `oppHandAged`（`OPP_HAND_AGED_TURNS`）/ `oppHandTurnLabel`（`gameRound`） | [`decorate_opp_hand`] |
//! | `panel.ts` `sortSecretCandidates` / `secretPossibleCount` | [`sort_secret_candidates`] / [`secret_possible_count`] |
//! | `panel.ts` `graveTotalCount` / `GRAVE_POOL_KEYS` / `gravePoolBadgeVisible`、`overlayHud.ts` `graveSection` 的阵亡行池标记（`gravePoolCardIds`） | [`decorate_grave`] |
//! | `panel.ts` `boardKeywordMarks` / `boardAtkHp` | [`decorate_board_minion`] |
//! | `shared/overlay/counters.ts` `weaponAtkDurability`、`overlayHud.ts` `effectsSection` 的武器行文案（含只有耐久时的 `overlay.weaponDurability`）与任务达成判定 | [`decorate_effect`] |
//! | `shared/lookup.ts` `lookupArchetypeStat` / `lookupOppArchetypeStat` | [`cloud_wr_of`] |
//! | `overlayConstructed/opp.ts` `renderOppPanel` 的头部 chip 与副标题提示、`overlayMath.ts` `cloudSliceLabel` / `cloudFormatLabel` | [`opp_panel_vm`] 的 `chips` / `subTip` |
//! | `opp.ts` `oppHandCountText`、`buildOppHandSection` 的调度标签 | `handCount` / `mulligan` |
//! | `opp.ts` `buildOppBody` 的区块显隐（`gravePanelVisible` / `oppDeckGuessVisible`）与 `inferred` | `sections` / `guessInferred` |
//! | `overlayHud.ts` `secretSection` / `demoSecrets`（`secretsUseDemo`）、`overlayBoard.ts` `renderSecretCandidates` 的显示门与标题行 | `secrets` |
//! | `opp.ts` `buildOppBody` 的「推算不可靠」告警、`oppIngestAlerts`（r14） | `alerts` / `ingestAlerts` |
//! | `opp.ts` `buildOppBody` 牌库推测分节的 `sepTip`（r14） | `guessTip` |
//!
//! 逐行的文字拼装（卡名、`×N`、`#N`、图标、键值表提示的行序）留给渲染层：它们读的都是这里给好的语义字段。

pub use hm_contract::opp_panel::*;

use serde_json::Value;

use crate::deck_panel::{sort_alerts, IngestAlertFlags, PanelAlertVM};
use crate::game_turn::game_round;
use crate::game_type::is_arena_type;
use crate::jsfmt::js_to_fixed;
use crate::types::{
    BoardMinionVM, CloudArchetypeStat, EffectKind, EffectVM, GameVM, GraveCardVM, GraveKind,
    GravePoolBadgeVM, GravePoolsVM, GraveVM, OppArchetypeVM, OppHandCardVM, OppHandOrigin, OppVM,
    SecretCardVM, SecretVM, StatusTone, UiText,
};

/* ─────────────────────────── 对手手牌（OppHandCardVM） ─────────────────────────── */

/// 久持角标的门槛（TS `OPP_HAND_AGED_TURNS`）：单位是游戏回合（`turnsInHand` 在宿主就是游戏回合，与「回合 N」同一把尺子）。
/// 多半是打不出的高费牌、或在等某个条件；2 会把正常留牌全标上，6 基本等不到。
const OPP_HAND_AGED_TURNS: i64 = 4;

/// TS `oppHandSource`：偷来的优先，其余照 `origin`。
fn opp_hand_source(origin: OppHandOrigin, stolen: bool) -> OppHandSource {
    if stolen {
        return OppHandSource::Stolen;
    }
    match origin {
        OppHandOrigin::Start => OppHandSource::Start,
        OppHandOrigin::Drawn => OppHandSource::Drawn,
        OppHandOrigin::Created => OppHandSource::Created,
    }
}

/// TS `oppHandKnown`：cardId 与卡名都有才算已知——只有 id 没名字说明卡库里查不到（新版本 / 裁剪快照），
/// 当未知牌画比显示一个空卡名诚实。
fn opp_hand_known(card_id: Option<&str>, name: Option<&str>) -> bool {
    card_id.is_some_and(|id| !id.is_empty()) && name.is_some_and(|n| !n.is_empty())
}

/// TS `oppHandAged`：缺省（刚入手 / 无 tag）按 0 计。
fn opp_hand_aged(turns_in_hand: Option<i64>) -> bool {
    turns_in_hand.unwrap_or(0) >= OPP_HAND_AGED_TURNS
}

/// TS `oppHandTurnLabel`：起手牌不写回合；其余把 TURN tag（半回合）折成游戏回合——漏了这一步就是真机报过的
/// 「回合 5 / 在手 10 回合」两套单位同屏。偷来的起手牌不算「起手」（它是对面某个回合从我这儿拿走的）。
fn opp_hand_turn_label(source: OppHandSource, turn: i64) -> OppHandTurnLabelVM {
    if source == OppHandSource::Start {
        return OppHandTurnLabelVM::default();
    }
    OppHandTurnLabelVM {
        kind: OppHandTurnKind::Turn,
        round: Some(game_round(turn)),
    }
}

/// 对手手牌逐张补上宿主口径的四个语义字段（`sourceKind` / `known` / `aged` / `turnLabel`）。tracker 组装
/// `OppVM.hand` 时调一次；只读本张牌已有的字段，不读时钟。
pub fn decorate_opp_hand(hand: &mut [OppHandCardVM]) {
    for card in hand {
        let source = opp_hand_source(card.origin, card.stolen == Some(true));
        card.source_kind = Some(source);
        card.known = opp_hand_known(card.card_id.as_deref(), card.name.as_deref()).then_some(true);
        card.aged = opp_hand_aged(card.turns_in_hand).then_some(true);
        card.turn_label = Some(opp_hand_turn_label(source, card.turn));
    }
}

/* ─────────────────────────── 奥秘（SecretVM） ─────────────────────────── */

/// TS `sortSecretCandidates`：仍可能的在前（保持池内原序）、已排除沉底。稳定排序，排两次结果不变——TS 渲染层
/// 照旧再排一遍也不会换序。
///
/// 已排除的不从列表里删：「排除了什么」和「还剩什么」一样有用；沉底是因为浮窗一屏放不下十几张候选，
/// 已排除的留在中间等于让人绕过一堆删除线去找还剩谁。
pub fn sort_secret_candidates(candidates: &mut [SecretCardVM]) {
    candidates.sort_by_key(|c| !c.possible);
}

/// TS `secretPossibleCount` 的 `possible`（`total` 就是候选数）。
#[must_use]
pub fn secret_possible_count(candidates: &[SecretCardVM]) -> i64 {
    len_i64(candidates.iter().filter(|c| c.possible).count())
}

/* ─────────────────────────── 墓地（GraveVM） ─────────────────────────── */

/// 机制池的固定顺序（TS `GRAVE_POOL_KEYS`）：区头徽章按它排。
const GRAVE_POOL_KEYS: [GravePoolKey; 3] = [
    GravePoolKey::Resurrect,
    GravePoolKey::Deathrattle,
    GravePoolKey::Murloc,
];

/// 阵亡行上挂的池标记（TS `graveSection`：可复活池 = 全部阵亡随从，逐行再标没有信息，只标亡语与鱼人）。
const GRAVE_ROW_MARK_KEYS: [GravePoolKey; 2] = [GravePoolKey::Deathrattle, GravePoolKey::Murloc];

fn pool_badge(pools: &GravePoolsVM, key: GravePoolKey) -> &GravePoolBadgeVM {
    match key {
        GravePoolKey::Resurrect => &pools.resurrect,
        GravePoolKey::Deathrattle => &pools.deathrattle,
        GravePoolKey::Murloc => &pools.murloc,
    }
}

/// TS `graveTotalCount`：区头「墓地 ×N」的 N。
fn grave_total_count(cards: &[GraveCardVM]) -> i64 {
    cards.iter().map(|c| c.count).sum()
}

/// 区头要出的池徽章（TS `gravePoolBadgeVisible`：数量 > 0 才出）。
fn grave_pool_badges(pools: &GravePoolsVM) -> Vec<GravePoolKey> {
    GRAVE_POOL_KEYS
        .into_iter()
        .filter(|key| pool_badge(pools, *key).count > 0)
        .collect()
}

/// 这张牌在不在本侧某个机制池里（TS `gravePoolCardIds(pool).has(cardId)`；池没有牌表时恒假）。
fn in_pool(pools: Option<&GravePoolsVM>, key: GravePoolKey, card_id: &str) -> bool {
    pools
        .and_then(|p| pool_badge(p, key).cards.as_deref())
        .is_some_and(|cards| cards.iter().any(|c| c.card_id == card_id))
}

/// 阵亡行的池标记：只给 `died`（弃掉 / 爆牌的牌不在任何机制池里）。
fn mark_died_rows(cards: &mut [GraveCardVM], pools: Option<&GravePoolsVM>) {
    for card in cards {
        if card.kind != GraveKind::Died {
            continue;
        }
        let marks: Vec<GravePoolKey> = GRAVE_ROW_MARK_KEYS
            .into_iter()
            .filter(|key| in_pool(pools, *key, &card.card_id))
            .collect();
        card.pool_marks = (!marks.is_empty()).then_some(marks);
    }
}

/// 墓地两侧补上宿主口径：张数合计、区头徽章（按池序、只出数量 > 0 的）、阵亡行池标记（我方读 `pools`，对手读
/// `oppPools`——对手墓地的可复活 / 亡语 / 鱼人与我方一样是要当场算的牌）。tracker 组装 `GraveVM` 时调一次。
pub fn decorate_grave(vm: &mut GraveVM) {
    vm.mine_total = Some(grave_total_count(&vm.mine));
    vm.opp_total = Some(grave_total_count(&vm.opp));
    mark_died_rows(&mut vm.mine, vm.pools.as_ref());
    mark_died_rows(&mut vm.opp, vm.opp_pools.as_ref());
    for pools in [vm.pools.as_mut(), vm.opp_pools.as_mut()]
        .into_iter()
        .flatten()
    {
        pools.badges = Some(grave_pool_badges(pools));
    }
}

/* ─────────────────────────── 场面（BoardMinionVM） ─────────────────────────── */

/// TS `boardKeywordMarks`：行右侧可见的关键词短标，顺序固定（完整列表仍可放提示里）。
fn board_keyword_marks(m: &BoardMinionVM) -> Vec<BoardKeywordMark> {
    [
        (m.taunt, BoardKeywordMark::Taunt),
        (m.divine_shield, BoardKeywordMark::Shield),
        (m.poisonous, BoardKeywordMark::Poison),
        (m.reborn, BoardKeywordMark::Reborn),
        (m.windfury, BoardKeywordMark::Windfury),
        (m.stealth, BoardKeywordMark::Stealth),
        (m.frozen, BoardKeywordMark::Frozen),
        (m.dormant, BoardKeywordMark::Dormant),
        (m.lifesteal, BoardKeywordMark::Lifesteal),
        (m.silenced, BoardKeywordMark::Silence),
        (m.immune, BoardKeywordMark::Immune),
        (m.cant_attack, BoardKeywordMark::CantAttack),
    ]
    .into_iter()
    .filter_map(|(flag, mark)| (flag == Some(true)).then_some(mark))
    .collect()
}

/// TS `boardAtkHp`：两项都没有时不写；缺一项写 `?`。
fn board_atk_hp(atk: Option<i64>, health: Option<i64>) -> Option<String> {
    match (atk, health) {
        (None, None) => None,
        (None, Some(hp)) => Some(format!("?/{hp}")),
        (Some(atk), None) => Some(format!("{atk}/?")),
        (Some(atk), Some(hp)) => Some(format!("{atk}/{hp}")),
    }
}

/// 场上随从补上宿主口径的关键词短标与身材文字。tracker 组装 `BoardVM` 时逐只调一次。
pub fn decorate_board_minion(minion: &mut BoardMinionVM) {
    let marks = board_keyword_marks(minion);
    minion.marks = (!marks.is_empty()).then_some(marks);
    minion.atk_hp = board_atk_hp(minion.atk, minion.health);
}

/* ─────────────────────────── 持续物（EffectVM） ─────────────────────────── */

/// TS `weaponAtkDurability`：剩余耐久 = 耐久 − 已受伤害（伤害负数按 0、结果不低于 0）；只有一项时只写那一项。
fn weapon_atk_durability(
    atk: Option<i64>,
    durability: Option<i64>,
    damage: Option<i64>,
) -> Option<String> {
    let left = durability.map(|d| d.saturating_sub(damage.unwrap_or(0).max(0)).max(0));
    match (atk, left) {
        (None, None) => None,
        (None, Some(left)) => Some(left.to_string()),
        (Some(atk), None) => Some(atk.to_string()),
        (Some(atk), Some(left)) => Some(format!("{atk}/{left}")),
    }
}

/// TS `effectsSection` 武器行的右端文案：只有耐久（无攻击）时套带单位的 `overlay.weaponDurability{n}`，其余原样写
/// [`weapon_atk_durability`] 的结果（`攻/剩余耐久` 或只有攻击）；两项都没有时不写。
fn weapon_text(atk: Option<i64>, durability: Option<i64>, damage: Option<i64>) -> Option<UiText> {
    let text = weapon_atk_durability(atk, durability, damage)?;
    Some(if atk.is_none() {
        UiText::with_vars("overlay.weaponDurability", [("n", UiText::raw(text))])
    } else {
        UiText::raw(text)
    })
}

/// 持续物补上宿主口径：武器行右端的文案（[`weapon_text`]）、任务是否已达成（进度数字本身读不出「已经成了」，渲染层
/// 据此上 ok 色与 `i-ok-f` 形状）。tracker 组装 `EffectsVM` 时逐条调一次。
pub fn decorate_effect(effect: &mut EffectVM) {
    effect.atk_durability = if effect.kind == EffectKind::Weapon {
        weapon_text(effect.atk, effect.durability, effect.damage)
    } else {
        None
    };
    let total = effect.total.unwrap_or(0);
    effect.done =
        (effect.kind == EffectKind::Quest && total > 0 && effect.progress.unwrap_or(0) >= total)
            .then_some(true);
}

/* ─────────────────────────── 原型 → 云端环境胜率 ─────────────────────────── */

/// JS 正则 `\s`：`char::is_whitespace`（Unicode White_Space）去掉 U+0085、补上 U+FEFF。
fn js_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// TS `lookupArchetypeStat` 的三级回退：精确 → 全小写 → 小写后每段空白改一个连字符；不反向猜 slug。
/// 键存在就算命中（值是什么由调用方判），与 TS `Object.hasOwn` 同口径（`0` / 空值不穿透到下一级）。
fn lookup_archetype_entry<'m>(
    name: &str,
    map: &'m serde_json::Map<String, Value>,
) -> Option<&'m Value> {
    if name.is_empty() {
        return None;
    }
    if let Some(hit) = map.get(name) {
        return Some(hit);
    }
    let lower = name.to_lowercase();
    if let Some(hit) = map.get(&lower) {
        return Some(hit);
    }
    let mut slug = String::with_capacity(lower.len());
    let mut in_space = false;
    for c in lower.chars() {
        if js_space(c) {
            if !in_space {
                slug.push('-');
            }
            in_space = true;
        } else {
            slug.push(c);
            in_space = false;
        }
    }
    map.get(&slug)
}

/// 云端表里的一条（`CloudArchetypeStat` 的 JSON 形态）；形状不对按查不到。
fn stat_of(entry: &Value) -> Option<CloudArchetypeStat> {
    Some(CloudArchetypeStat {
        wr: entry.get("wr")?.as_f64()?,
        n: entry.get("n")?.as_i64()?,
    })
}

/// 对手原型 → 云端环境胜率（TS `lookupOppArchetypeStat`，IR-G3-01）：`cloud` 是云统计分片（`AppState.cloud` 的 JSON
/// 形态，关着时是 `null`）。云端表以 Firestone 原型 slug 为键：宿主给了 `cloudKey` 就只按键查（稳定口径；查不到即云端
/// 没有这个原型，不再拿显示名去猜——中文显示名按名字永远查不到 slug）；没有键时退回按名字的三级回退。
#[must_use]
pub fn cloud_wr_of(archetype: &OppArchetypeVM, cloud: &Value) -> Option<CloudArchetypeStat> {
    let map = cloud.get("archetypes")?.as_object()?;
    let entry = match archetype.cloud_key.as_deref().filter(|k| !k.is_empty()) {
        Some(key) => map.get(key),
        None => lookup_archetype_entry(&archetype.name, map),
    }?;
    stat_of(entry)
}

/* ─────────────────────────── 对手面板 VM ─────────────────────────── */

/// [`opp_panel_vm`] 读的设置开关（宿主读下发给渲染层的那份脱敏设置分片——都不是密钥）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OppPanelFlags {
    /// `uiMode === 'expert'`
    pub expert: bool,
    pub show_secrets: bool,
    pub show_grave: bool,
    pub show_effects: bool,
    pub show_play_order: bool,
    pub show_opp_deck_guess: bool,
    pub overlay_preview: bool,
}

impl OppPanelFlags {
    /// 从设置的 JSON 形态取；缺键 / 类型不符按 `false`（`uiMode` 缺省按普通模式）。
    #[must_use]
    pub fn from_settings_json(settings: &Value) -> Self {
        let flag = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(false);
        OppPanelFlags {
            expert: settings.get("uiMode").and_then(Value::as_str) == Some("expert"),
            show_secrets: flag("showSecrets"),
            show_grave: flag("showGrave"),
            show_effects: flag("showEffects"),
            show_play_order: flag("showPlayOrder"),
            show_opp_deck_guess: flag("showOppDeckGuess"),
            overlay_preview: flag("overlayPreview"),
        }
    }
}

/// 构筑云统计的切片（`CloudVM.constructed` 的四项）：副标题提示里「Firestone · 标准 · 传说–钻石 · 本补丁」那一行的变量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CloudSlice<'a> {
    pub source: &'a str,
    pub format: &'a str,
    pub rank: &'a str,
    pub time: &'a str,
}

/// 对象里一个字符串字段；缺 / 不是字符串按空串（TS 把空值写成 `''`）。
fn str_field<'v>(obj: &'v serde_json::Map<String, Value>, key: &str) -> &'v str {
    obj.get(key).and_then(Value::as_str).unwrap_or("")
}

impl<'a> CloudSlice<'a> {
    /// 从云统计分片（`AppState.cloud` 的 JSON 形态）取；没有 `constructed`（云统计关着 / 还没拉到）时 `None`。
    #[must_use]
    pub fn from_cloud_json(cloud: &'a Value) -> Option<Self> {
        let c = cloud.get("constructed")?.as_object()?;
        Some(CloudSlice {
            source: str_field(c, "source"),
            format: str_field(c, "format"),
            rank: str_field(c, "rank"),
            time: str_field(c, "time"),
        })
    }
}

/// [`opp_panel_vm`] 的输入：本帧已叠好（历史交手 / 云端胜率 / 主播脱敏之后）的几片 + 构筑云统计切片 + 设置开关。
#[derive(Debug, Clone, Copy)]
pub struct OppPanelInput<'a> {
    pub opp: &'a OppVM,
    pub secrets: Option<&'a SecretVM>,
    pub game: &'a GameVM,
    /// 构筑云统计切片（[`CloudSlice::from_cloud_json`]）；只在原型查到云端胜率时用
    pub slice: Option<CloudSlice<'a>>,
    pub flags: OppPanelFlags,
    /// 「整局视图可能不可信」三条告警的判定输入（`IngestAlertFlags::of(game, hs)`，与卡组面板 / 战棋面板告警行同一份；r14）
    pub ingest: IngestAlertFlags,
}

/// 本帧的对手面板（`AppState.oppPanel`）。纯函数：同输入同输出、不读时钟。
#[must_use]
pub fn opp_panel_vm(input: &OppPanelInput<'_>) -> OppPanelVM {
    let opp = input.opp;
    let (chips, sub_tip) = header(opp, input.slice);
    let (hand_count, mulligan) = hand_head(opp);
    let has_guess = opp.guess.as_ref().is_some_and(|g| !g.is_empty());
    let flags = input.flags;
    let sections = OppPanelSectionsVM {
        // 普通模式只回答「对手打出过什么」：奥秘候选搬去贴屏浮窗
        secrets: flags.expert && flags.show_secrets,
        // TS `gravePanelVisible`：墓地不是专家专属，普通模式（含「简洁」档）必显
        grave: !flags.expert || flags.show_grave,
        effects: flags.show_effects,
        play_order: flags.show_play_order,
        // TS `oppDeckGuessVisible`
        guess: flags.show_opp_deck_guess && (opp.deck_imported || has_guess),
    };
    // WP-4A / F1-09：宿主给了逐张概率 = 这一段是推测，不让百分比冒充确定结论
    let guess_inferred = !opp.deck_imported
        && opp
            .guess
            .as_ref()
            .is_some_and(|g| g.iter().any(|c| c.prob.is_some()));
    OppPanelVM {
        chips,
        sub_tip,
        hand_count,
        mulligan,
        alerts: opp_alerts(opp, sections.guess),
        ingest_alerts: ingest_alerts(input.ingest),
        // TS 只在推测段显示时建这枚分节标题
        guess_tip: if sections.guess {
            guess_tip(opp, guess_inferred)
        } else {
            None
        },
        sections,
        guess_inferred,
        secrets: secrets_section(input),
    }
}

/// 对手面板自己的告警（TS `opp.ts` `buildOppBody` 657–660）：牌库推测段显示时，导入了对手卡组但模型不可信 →
/// 「推算不可靠」（unknown；不再在列表里占一行 `.placeholder`，合并进告警行）。
fn opp_alerts(opp: &OppVM, guess_shown: bool) -> Option<Vec<PanelAlertVM>> {
    (guess_shown && opp.deck_imported && !opp.deck_model_reliable).then(|| {
        vec![PanelAlertVM {
            tone: StatusTone::Unknown,
            text: UiText::key("overlay.oppDeckGuessUnreliable"),
        }]
    })
}

/// 对手面板要带的整局告警（TS `opp.ts` `oppIngestAlerts` 124–134 → `ingestAlertKeys`；排序同 `renderAlertLine` 的
/// `ALERT_RANK`）。「接不接」（独立对手窗 / 卡组面板被热键收起）是窗口里的会话状态，留给渲染层；这里恒按本帧事实给。
fn ingest_alerts(ingest: IngestAlertFlags) -> Option<Vec<PanelAlertVM>> {
    let mut alerts = ingest.alerts();
    sort_alerts(&mut alerts);
    (!alerts.is_empty()).then_some(alerts)
}

/// 牌库推测分节标题的键值提示（TS `opp.ts` `buildOppBody` 606–627 的 `sepTip`）：原型置信度
/// （`Math.round(confidence × 100)`，有才给）；「推测」时再给依据（本机样本局数 > 0 写复数句，否则「核心牌先验」）。
fn guess_tip(opp: &OppVM, inferred: bool) -> Option<Vec<OppKvRowVM>> {
    let archetype = opp.archetype.as_ref();
    let mut rows = Vec::new();
    if let Some(confidence) = archetype.and_then(|a| a.confidence) {
        let n = js_round(confidence * 100.0) as i64;
        rows.push(OppKvRowVM {
            key: UiText::key("overlay.oppDeckGuess"),
            value: UiText::with_vars(
                "overlay.archetypeConfidence",
                [("n", UiText::raw(n.to_string()))],
            ),
        });
    }
    if inferred {
        let games = archetype.and_then(|a| a.history_games).unwrap_or(0);
        let no_vars: [(&'static str, UiText); 0] = [];
        rows.push(OppKvRowVM {
            key: UiText::key("overlay.guessInferred"),
            value: if games > 0 {
                UiText::plural("overlay.guessBasis", games, no_vars)
            } else {
                UiText::key("overlay.guessBasisCore")
            },
        });
    }
    (!rows.is_empty()).then_some(rows)
}

/// JS `Math.round`：恰好一半时朝 +∞（Rust `round` 是远离 0）。
fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

fn chip(kind: OppSubChipKind, text: UiText, prio: i64) -> OppSubChipVM {
    OppSubChipVM { kind, text, prio }
}

/// 悬浮层 `tEnum('class', klass)`（`overlay/panel.ts` `i18nEnumValue`）：键 `class.<KLASS>`，缺键回退原文。
fn class_text(klass: &str) -> UiText {
    UiText::key(format!("class.{klass}")).or_missing(UiText::raw(klass))
}

/// BattleTag 的昵称段（`#` 之前）。
fn battle_tag_nick(name: &str) -> &str {
    name.split('#').next().unwrap_or_default()
}

/// 疑似套路的标签：`fmtOr('overlay.archetypeCount', '{label} ({n})', …)`，label 在存疑时换「（存疑）」那一句——
/// 并列第一的猜测不能冒充结论。
fn archetype_label(archetype: &OppArchetypeVM) -> UiText {
    let name = || [("name", UiText::raw(archetype.name.clone()))];
    let label = if archetype.ambiguous == Some(true) {
        UiText::with_vars("overlay.archetypeAmbiguous", name())
    } else {
        UiText::with_vars("overlay.archetype", name())
    };
    let n = archetype.matched_count.to_string();
    let fallback = UiText::join(vec![label.clone(), UiText::raw(format!(" ({n})"))], "");
    UiText::with_vars(
        "overlay.archetypeCount",
        [("label", label), ("n", UiText::raw(n))],
    )
    .or_missing(fallback)
}

/// 云统计切片值（段位 / 时间窗）→ 文案键（TS `overlayMath.ts` `CLOUD_SLICE_I18N`）；表里没有的原样回显。
const CLOUD_SLICE_I18N: [(&str, &str); 15] = [
    ("legend-diamond", "slice.legend-diamond"),
    ("legend", "slice.legend"),
    ("diamond", "rank.diamond"),
    ("platinum", "rank.platinum"),
    ("gold", "rank.gold"),
    ("silver", "rank.silver"),
    ("bronze", "rank.bronze"),
    ("last-patch", "slice.last-patch"),
    ("past-seven", "slice.past-seven"),
    ("past-three", "slice.past-three"),
    ("current-season", "slice.current-season"),
    ("past-3", "slice.past-3"),
    ("past-7", "slice.past-7"),
    ("past-20", "slice.past-20"),
    ("mmr-100", "slice.mmr-100"),
];

/// 构筑格式 slug → 与主窗同一组 `ft.*` 文案（TS `CLOUD_FORMAT_I18N`）。
const CLOUD_FORMAT_I18N: [(&str, &str); 4] = [
    ("standard", "ft.FT_STANDARD"),
    ("wild", "ft.FT_WILD"),
    ("classic", "ft.FT_CLASSIC"),
    ("twist", "ft.FT_TWIST"),
];

/// TS `cloudSliceLabel` / `cloudFormatLabel`：空值写空串；表里有的走文案键（缺键回退原文），没有的原样。
fn table_label(table: &[(&str, &str)], value: &str) -> UiText {
    if value.is_empty() {
        return UiText::raw("");
    }
    match table.iter().find(|(slug, _)| *slug == value) {
        Some((_, key)) => UiText::key(*key).or_missing(UiText::raw(value)),
        None => UiText::raw(value),
    }
}

/// 头部副标题：chip（§6.7 行 2：职业 / 昵称 / 疑似套路 / 历史交手；放不下时先删推断类，职业 / 昵称是对局事实，
/// 留到最后——D2-04）与完整提示（各段 ` · ` 连接，存疑说明、云端环境胜率与切片各占一行）。
fn header(opp: &OppVM, slice: Option<CloudSlice<'_>>) -> (Vec<OppSubChipVM>, Option<UiText>) {
    let mut chips = Vec::new();
    let mut parts = Vec::new();
    if let Some(klass) = opp.klass.as_deref().filter(|k| !k.is_empty()) {
        let text = class_text(klass);
        chips.push(chip(OppSubChipKind::Klass, text.clone(), 4));
        parts.push(text);
    }
    if let Some(nick) = opp
        .name
        .as_deref()
        .map(battle_tag_nick)
        .filter(|n| !n.is_empty())
    {
        chips.push(chip(OppSubChipKind::Name, UiText::raw(nick), 3));
        parts.push(UiText::raw(nick));
    }
    let archetype = opp.archetype.as_ref();
    if let Some(a) = archetype {
        let label = archetype_label(a);
        parts.push(label.clone());
        chips.push(chip(OppSubChipKind::Archetype, label, 1));
    }
    if let Some(history) = &opp.history {
        let wl = || {
            [
                ("w", UiText::raw(history.wins.to_string())),
                ("l", UiText::raw(history.losses.to_string())),
            ]
        };
        // 完整句进提示；chip 里是短版（英文全句在 280px 面板的副标题里放不下，UI-16）
        parts.push(UiText::with_vars("overlay.rematch", wl()));
        chips.push(chip(
            OppSubChipKind::History,
            UiText::with_vars("overlay.rematchShort", wl()),
            2,
        ));
    }

    let mut lines = Vec::new();
    if !parts.is_empty() {
        lines.push(UiText::join(parts, " · "));
    }
    if archetype.is_some_and(|a| a.ambiguous == Some(true)) {
        lines.push(UiText::key("overlay.archetypeAmbiguousTip"));
    }
    if let Some(stat) = archetype.and_then(|a| a.cloud_wr.as_ref()) {
        lines.push(UiText::with_vars(
            "cloud.archetypeWrSample",
            [
                ("wr", UiText::raw(js_to_fixed(stat.wr, 1))),
                ("n", UiText::raw(stat.n.to_string())),
            ],
        ));
        if let Some(s) = slice {
            lines.push(UiText::with_vars(
                "cloud.slice",
                [
                    ("source", UiText::raw(s.source)),
                    ("format", table_label(&CLOUD_FORMAT_I18N, s.format)),
                    ("rank", table_label(&CLOUD_SLICE_I18N, s.rank)),
                    ("time", table_label(&CLOUD_SLICE_I18N, s.time)),
                ],
            ));
        }
    }
    let tip = (!lines.is_empty()).then(|| UiText::join(lines, "\n"));
    (chips, tip)
}

/// 对手手牌分区标题上的两样（只在有手牌行时出——空手牌整段不出，不留空标题）：
/// - 「已知 M / N」（IR2-F-19）：总数以 `handSize` 为准，逐张列表漏了牌（重连、日志缺口）才写；一致时不写，
///   手牌总数只在头部胶囊写一次；
/// - 「调度换 N 张」：真换过才出，0 张不占位。
fn hand_head(opp: &OppVM) -> (Option<UiText>, Option<UiText>) {
    if opp.hand.is_empty() {
        return (None, None);
    }
    let known = len_i64(opp.hand.len());
    let total = opp.hand_size.max(known);
    let count = (known < total).then(|| {
        UiText::with_vars(
            "overlay.oppHandKnownOf",
            [
                ("m", UiText::raw(known.to_string())),
                ("n", UiText::raw(total.to_string())),
            ],
        )
    });
    let mulligan = (opp.mulligan_count > 0).then(|| {
        UiText::with_vars(
            "overlay.oppHandMulligan",
            [("n", UiText::raw(opp.mulligan_count.to_string()))],
        )
    });
    (count, mulligan)
}

/// 奥秘助手区块（TS `secretSection` + `renderSecretCandidates` 的显示门）。
///
/// - 演示数据（TS `secretsUseDemo`）：不在对局、开了预览、又没有真实奥秘——标题加「(预览示例)」；
/// - 竞技场局：候选按本赛季竞技场池收（B2-05），标题加「(竞技场池)」说明口径与天梯不同（IR-F-11）；
/// - 「可能 x/y」：候选非空才出；
/// - 贴屏浮窗门：对手场上仍有未破的奥秘（为 0 说明候选池只是残留）、且有已确认或候选的牌。
fn secrets_section(input: &OppPanelInput<'_>) -> Option<OppSecretsVM> {
    let demo = !input.game.in_game && input.flags.overlay_preview && input.secrets.is_none();
    let (count, possible, total) = if demo {
        (
            DEMO_SECRET_COUNT,
            len_i64(DEMO_SECRETS.iter().filter(|d| d.possible).count()),
            len_i64(DEMO_SECRETS.len()),
        )
    } else {
        let live = input.secrets?;
        (
            live.count,
            secret_possible_count(&live.candidates),
            len_i64(live.candidates.len()),
        )
    };
    let mut title = vec![
        UiText::key("overlay.secrets"),
        UiText::raw(format!(" ×{count}")),
    ];
    let note = if demo {
        Some("overlay.secretsDemoNote")
    } else if is_arena_type(input.game.game_type.as_deref()) {
        Some("overlay.secretsArenaNote")
    } else {
        None
    };
    if let Some(note) = note {
        title.push(UiText::raw(" "));
        title.push(UiText::key(note));
    }
    let float_ready = !demo
        && input.secrets.is_some_and(|s| {
            s.count > 0
                && (s.known.as_ref().is_some_and(|k| !k.is_empty()) || !s.candidates.is_empty())
        });
    Some(OppSecretsVM {
        title: UiText::join(title, ""),
        possible: (total > 0).then(|| {
            UiText::with_vars(
                "overlay.secretsPossible",
                [
                    ("x", UiText::raw(possible.to_string())),
                    ("y", UiText::raw(total.to_string())),
                ],
            )
        }),
        demo,
        float_ready,
    })
}

fn len_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CardLiteVM, GravePoolCardVM, OppGuessCardVM, OppHistoryVM};
    use serde_json::json;

    fn raw(s: &str) -> UiText {
        UiText::raw(s)
    }

    fn hand_card(turn: i64, origin: OppHandOrigin) -> OppHandCardVM {
        OppHandCardVM {
            turn,
            origin,
            ..OppHandCardVM::default()
        }
    }

    /* ── 对手手牌：overlayCounters.test.ts「oppHandSource / oppHandAged / oppHandTurnLabel / oppHandKnown」逐条平移 ── */

    #[test]
    fn opp_hand_source_prefers_stolen() {
        assert_eq!(
            opp_hand_source(OppHandOrigin::Start, false),
            OppHandSource::Start
        );
        assert_eq!(
            opp_hand_source(OppHandOrigin::Drawn, false),
            OppHandSource::Drawn
        );
        assert_eq!(
            opp_hand_source(OppHandOrigin::Created, false),
            OppHandSource::Created
        );
        // 从我方偷走的牌 origin 记的是 created，但「这张牌本来是我的」更有用，必须压过 created
        assert_eq!(
            opp_hand_source(OppHandOrigin::Created, true),
            OppHandSource::Stolen
        );
        assert_eq!(
            opp_hand_source(OppHandOrigin::Drawn, true),
            OppHandSource::Stolen
        );
    }

    #[test]
    fn opp_hand_aged_needs_four_game_rounds() {
        assert!(!opp_hand_aged(None));
        assert!(!opp_hand_aged(Some(0)));
        assert!(!opp_hand_aged(Some(3)));
        assert!(opp_hand_aged(Some(4)));
        assert!(opp_hand_aged(Some(9)));
        assert_eq!(OPP_HAND_AGED_TURNS, 4);
    }

    #[test]
    fn opp_hand_turn_label_folds_half_turns() {
        let label =
            |origin, turn, stolen| opp_hand_turn_label(opp_hand_source(origin, stolen), turn);
        assert_eq!(
            label(OppHandOrigin::Start, 0, false),
            OppHandTurnLabelVM::default()
        );
        // 真机报过「回合 5 / 在手 10 回合」：TURN tag 是半回合
        let turn = |round| OppHandTurnLabelVM {
            kind: OppHandTurnKind::Turn,
            round: Some(round),
        };
        assert_eq!(label(OppHandOrigin::Drawn, 5, false), turn(3));
        assert_eq!(label(OppHandOrigin::Created, 8, false), turn(4));
        // 偷来的起手牌不再算「起手」
        assert_eq!(label(OppHandOrigin::Start, 6, true), turn(3));
    }

    #[test]
    fn opp_hand_known_needs_id_and_name() {
        assert!(opp_hand_known(Some("EX1_277"), Some("奥术飞弹")));
        assert!(!opp_hand_known(Some("EX1_277"), None));
        assert!(!opp_hand_known(None, Some("奥术飞弹")));
        assert!(!opp_hand_known(None, None));
        assert!(!opp_hand_known(Some(""), Some("奥术飞弹")));
    }

    /// overlayOppDom「对手手牌逐张」①③ 的宿主口径：起手写起手、抽到 / 生成写游戏回合；久持只看 turnsInHand；
    /// 已知 / 久持只写 true。
    #[test]
    fn decorate_opp_hand_fills_the_four_fields() {
        let mut hand = vec![
            OppHandCardVM {
                card_id: Some("A".into()),
                name: Some("火球术".into()),
                ..hand_card(0, OppHandOrigin::Start)
            },
            OppHandCardVM {
                card_id: Some("B".into()),
                name: Some("奥术飞弹".into()),
                turns_in_hand: Some(5),
                ..hand_card(5, OppHandOrigin::Drawn)
            },
            OppHandCardVM {
                turns_in_hand: Some(3),
                stolen: Some(true),
                ..hand_card(7, OppHandOrigin::Created)
            },
        ];
        decorate_opp_hand(&mut hand);
        let got: Vec<_> = hand
            .iter()
            .map(|c| (c.source_kind, c.known, c.aged, c.turn_label.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    Some(OppHandSource::Start),
                    Some(true),
                    None,
                    Some(OppHandTurnLabelVM::default())
                ),
                (
                    Some(OppHandSource::Drawn),
                    Some(true),
                    Some(true),
                    Some(OppHandTurnLabelVM {
                        kind: OppHandTurnKind::Turn,
                        round: Some(3)
                    })
                ),
                (
                    Some(OppHandSource::Stolen),
                    None,
                    None,
                    Some(OppHandTurnLabelVM {
                        kind: OppHandTurnKind::Turn,
                        round: Some(4)
                    })
                ),
            ]
        );
        let wire = serde_json::to_value(&hand[0]).expect("序列化");
        assert_eq!(wire["sourceKind"], "start");
        assert_eq!(wire["turnLabel"], json!({ "kind": "start" }));
        assert!(wire.get("aged").is_none(), "久持只写 true：{wire}");
    }

    /* ── 奥秘：overlayCounters.test.ts「奥秘候选排序 / 计数」 ── */

    fn cand(id: &str, possible: bool) -> SecretCardVM {
        SecretCardVM {
            card_id: id.into(),
            possible,
            ..SecretCardVM::default()
        }
    }

    #[test]
    fn secret_candidates_sort_possible_first_and_count() {
        let mut list = vec![
            cand("a", false),
            cand("b", true),
            cand("c", false),
            cand("d", true),
        ];
        sort_secret_candidates(&mut list);
        let ids: Vec<&str> = list.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, ["b", "d", "a", "c"], "可能在前且保持原序，已排除沉底");
        assert_eq!(secret_possible_count(&list), 2);
        // 稳定：再排一遍不换序（TS 渲染层照旧再排）
        let before = list.clone();
        sort_secret_candidates(&mut list);
        assert_eq!(list, before);
    }

    /* ── 墓地：overlayCounters.test.ts（graveTotalCount / GRAVE_POOL_KEYS / gravePoolBadgeVisible）+ graveSection 行内标记 ── */

    fn grave(id: &str, count: i64, kind: GraveKind) -> GraveCardVM {
        GraveCardVM {
            card_id: id.into(),
            name: id.into(),
            count,
            kind,
            ..GraveCardVM::default()
        }
    }

    fn badge(count: i64, ids: &[&str]) -> GravePoolBadgeVM {
        GravePoolBadgeVM {
            count,
            names: ids.iter().map(|s| (*s).to_string()).collect(),
            cards: Some(
                ids.iter()
                    .map(|id| GravePoolCardVM {
                        card_id: (*id).to_string(),
                        name: (*id).to_string(),
                        cost: 1,
                        count: 1,
                    })
                    .collect(),
            ),
        }
    }

    #[test]
    fn grave_totals_badges_and_died_row_marks() {
        let mut vm = GraveVM {
            mine: vec![
                grave("DR", 2, GraveKind::Died),
                grave("MURLOC_DR", 1, GraveKind::Died),
                grave("PLAIN", 1, GraveKind::Died),
                // 弃掉的牌即便同 id 也不挂池标记（机制池只收阵亡随从）
                grave("DR", 1, GraveKind::Discarded),
            ],
            opp: vec![
                grave("OPP_M", 3, GraveKind::Died),
                grave("X", 2, GraveKind::Milled),
            ],
            pools: Some(GravePoolsVM {
                resurrect: badge(4, &["DR", "MURLOC_DR", "PLAIN"]),
                deathrattle: badge(3, &["DR", "MURLOC_DR"]),
                murloc: badge(1, &["MURLOC_DR"]),
                badges: None,
            }),
            opp_pools: Some(GravePoolsVM {
                resurrect: badge(3, &["OPP_M"]),
                deathrattle: badge(0, &[]),
                murloc: badge(3, &["OPP_M"]),
                badges: None,
            }),
            ..GraveVM::default()
        };
        decorate_grave(&mut vm);
        assert_eq!(vm.mine_total, Some(5));
        assert_eq!(vm.opp_total, Some(5));
        let marks: Vec<_> = vm.mine.iter().map(|c| c.pool_marks.clone()).collect();
        assert_eq!(
            marks,
            vec![
                Some(vec![GravePoolKey::Deathrattle]),
                Some(vec![GravePoolKey::Deathrattle, GravePoolKey::Murloc]),
                None,
                None,
            ]
        );
        assert_eq!(
            vm.opp[0].pool_marks,
            Some(vec![GravePoolKey::Murloc]),
            "对手读 oppPools"
        );
        assert_eq!(vm.opp[1].pool_marks, None);
        assert_eq!(
            vm.pools.as_ref().and_then(|p| p.badges.clone()),
            Some(vec![
                GravePoolKey::Resurrect,
                GravePoolKey::Deathrattle,
                GravePoolKey::Murloc
            ])
        );
        // gravePoolBadgeVisible(0) === false：数量 0 的池不出徽章
        assert_eq!(
            vm.opp_pools.as_ref().and_then(|p| p.badges.clone()),
            Some(vec![GravePoolKey::Resurrect, GravePoolKey::Murloc])
        );
    }

    /// 该侧没有机制池（三池皆 0 时宿主缺省）：合计照给，行上不挂标记。
    #[test]
    fn grave_without_pools_still_totals() {
        let mut vm = GraveVM {
            opp: vec![
                grave("A", 2, GraveKind::Died),
                grave("B", 3, GraveKind::Died),
            ],
            ..GraveVM::default()
        };
        decorate_grave(&mut vm);
        assert_eq!(vm.mine_total, Some(0));
        assert_eq!(vm.opp_total, Some(5));
        assert!(vm.opp.iter().all(|c| c.pool_marks.is_none()));
    }

    /* ── 场面：overlayCounters.test.ts「boardKeywordMarks / boardAtkHp」 ── */

    #[test]
    fn board_keyword_marks_and_atk_hp() {
        let mut m = BoardMinionVM {
            taunt: Some(true),
            silenced: Some(true),
            divine_shield: Some(false),
            atk: Some(2),
            health: Some(3),
            ..BoardMinionVM::default()
        };
        decorate_board_minion(&mut m);
        assert_eq!(
            m.marks,
            Some(vec![BoardKeywordMark::Taunt, BoardKeywordMark::Silence])
        );
        assert_eq!(m.atk_hp.as_deref(), Some("2/3"));
        assert_eq!(board_atk_hp(None, Some(4)).as_deref(), Some("?/4"));
        assert_eq!(board_atk_hp(Some(5), None).as_deref(), Some("5/?"));
        assert_eq!(board_atk_hp(None, None), None);
        // 十二种全开：顺序即 TS 的 push 顺序
        let mut all = BoardMinionVM {
            taunt: Some(true),
            divine_shield: Some(true),
            poisonous: Some(true),
            reborn: Some(true),
            windfury: Some(true),
            stealth: Some(true),
            frozen: Some(true),
            dormant: Some(true),
            lifesteal: Some(true),
            silenced: Some(true),
            immune: Some(true),
            cant_attack: Some(true),
            ..BoardMinionVM::default()
        };
        decorate_board_minion(&mut all);
        let wire = serde_json::to_value(&all.marks).expect("序列化");
        assert_eq!(
            wire,
            json!([
                "taunt",
                "shield",
                "poison",
                "reborn",
                "windfury",
                "stealth",
                "frozen",
                "dormant",
                "lifesteal",
                "silence",
                "immune",
                "cantAttack"
            ])
        );
        assert_eq!(all.atk_hp, None);
        let mut bare = BoardMinionVM::default();
        decorate_board_minion(&mut bare);
        assert_eq!(bare.marks, None, "没有关键词不写空表");
    }

    /* ── 持续物：overlayCounters.test.ts「weaponAtkDurability」+ effectsSection 的任务达成 ── */

    #[test]
    fn weapon_text_and_quest_done() {
        assert_eq!(
            weapon_atk_durability(Some(3), Some(2), Some(1)).as_deref(),
            Some("3/1")
        );
        assert_eq!(
            weapon_atk_durability(None, Some(2), Some(0)).as_deref(),
            Some("2")
        );
        assert_eq!(
            weapon_atk_durability(Some(4), None, None).as_deref(),
            Some("4")
        );
        assert_eq!(weapon_atk_durability(None, None, Some(1)), None);
        // 伤害超过耐久按 0；负伤害按 0
        assert_eq!(
            weapon_atk_durability(Some(2), Some(2), Some(5)).as_deref(),
            Some("2/0")
        );
        assert_eq!(
            weapon_atk_durability(Some(2), Some(2), Some(-3)).as_deref(),
            Some("2/2")
        );

        let effect = |kind, progress, total| EffectVM {
            kind,
            progress,
            total,
            atk: Some(3),
            durability: Some(2),
            damage: Some(1),
            ..EffectVM::default()
        };
        let mut weapon = effect(EffectKind::Weapon, None, None);
        decorate_effect(&mut weapon);
        assert_eq!(weapon.atk_durability, Some(UiText::raw("3/1")));
        assert_eq!(weapon.done, None);
        // NEW-r10-panels-01：只有耐久（无攻击）时 TS 写带单位的「耐久 {n}」，不是裸数字
        let mut dur_only = EffectVM {
            kind: EffectKind::Weapon,
            durability: Some(2),
            damage: Some(0),
            ..EffectVM::default()
        };
        decorate_effect(&mut dur_only);
        assert_eq!(
            dur_only.atk_durability,
            Some(UiText::with_vars(
                "overlay.weaponDurability",
                [("n", UiText::raw("2"))]
            ))
        );
        assert_eq!(
            serde_json::to_value(&dur_only.atk_durability).expect("序列化"),
            serde_json::json!({ "key": "overlay.weaponDurability", "vars": { "n": { "raw": "2" } } })
        );
        // 只有攻击：原样写攻击；两项都没有：不写
        assert_eq!(
            weapon_text(Some(4), None, None),
            Some(UiText::raw("4")),
            "只有攻击不套耐久文案"
        );
        assert_eq!(weapon_text(None, None, Some(1)), None);
        // 只有耐久且伤害超过耐久：n 按 0
        assert_eq!(
            weapon_text(None, Some(2), Some(5)),
            Some(UiText::with_vars(
                "overlay.weaponDurability",
                [("n", UiText::raw("0"))]
            ))
        );
        let mut done = effect(EffectKind::Quest, Some(3), Some(3));
        decorate_effect(&mut done);
        assert_eq!(done.done, Some(true));
        assert_eq!(done.atk_durability, None, "只有武器写攻/耐久");
        let mut pending = effect(EffectKind::Quest, Some(2), Some(3));
        decorate_effect(&mut pending);
        assert_eq!(pending.done, None);
        // 目标为 0（日志还没给）不算达成
        let mut zero = effect(EffectKind::Quest, Some(0), Some(0));
        decorate_effect(&mut zero);
        assert_eq!(zero.done, None);
        let mut location = effect(EffectKind::Location, None, None);
        decorate_effect(&mut location);
        assert_eq!((location.atk_durability, location.done), (None, None));
    }

    /* ── 原型 → 云端胜率：sharedModules.test.ts「IR-G3-02 / IR-G3-01」逐条平移 ── */

    fn stat(wr: f64, n: i64) -> CloudArchetypeStat {
        CloudArchetypeStat { wr, n }
    }

    fn arch(name: &str, cloud_key: Option<&str>) -> OppArchetypeVM {
        OppArchetypeVM {
            name: name.into(),
            matched_count: 3,
            cloud_key: cloud_key.map(str::to_owned),
            ..OppArchetypeVM::default()
        }
    }

    #[test]
    fn archetype_lookup_falls_back_three_levels() {
        let cloud = json!({ "archetypes": {
            "Aggro Druid": { "wr": 1.0, "n": 1 },
            "big-shaman": { "wr": 2.0, "n": 2 },
            "zero": { "wr": 0.0, "n": 0 },
        }});
        let by_name = |name: &str| cloud_wr_of(&arch(name, None), &cloud);
        assert_eq!(by_name("Aggro Druid"), Some(stat(1.0, 1)));
        assert_eq!(by_name("BIG-SHAMAN"), Some(stat(2.0, 2)), "小写");
        assert_eq!(by_name("Big Shaman"), Some(stat(2.0, 2)), "空白改连字符");
        assert_eq!(
            by_name("Big \u{3000}\t Shaman"),
            Some(stat(2.0, 2)),
            "一段空白只换一个连字符"
        );
        assert_eq!(by_name("zero"), Some(stat(0.0, 0)), "0 不当「没有」");
        assert_eq!(by_name("big_shaman"), None, "不反向猜 slug");
        assert_eq!(by_name("constructor"), None);
        assert_eq!(by_name("__proto__"), None);
        assert_eq!(by_name(""), None);
        assert_eq!(
            cloud_wr_of(&arch("Aggro Druid", None), &Value::Null),
            None,
            "云统计关着"
        );
        assert_eq!(cloud_wr_of(&arch("Aggro Druid", None), &json!({})), None);
    }

    #[test]
    fn cloud_key_is_the_only_lookup_when_given() {
        let cloud = json!({ "archetypes": { "treant-druid": { "wr": 55.0, "n": 1000 } } });
        assert_eq!(
            cloud_wr_of(&arch("攻击德（树人德）", Some("treant-druid")), &cloud),
            Some(stat(55.0, 1000))
        );
        assert_eq!(
            cloud_wr_of(&arch("Treant Druid", Some("other")), &cloud),
            None
        );
        assert_eq!(
            cloud_wr_of(&arch("Treant Druid", None), &cloud),
            Some(stat(55.0, 1000)),
            "旧数据没有键时退回按名字"
        );
        // 形状不对的条目按查不到（不冒充 0）
        let broken = json!({ "archetypes": { "x": { "wr": "55" } } });
        assert_eq!(cloud_wr_of(&arch("x", None), &broken), None);
    }

    /* ── 头部：overlayOppDom (2) 存疑套路 / overlayOppArchetypeCloudDom 云端胜率 ── */

    fn input<'a>(opp: &'a OppVM, game: &'a GameVM, flags: OppPanelFlags) -> OppPanelInput<'a> {
        OppPanelInput {
            opp,
            secrets: None,
            game,
            slice: None,
            flags,
            ingest: IngestAlertFlags::default(),
        }
    }

    #[test]
    fn header_chips_follow_dom_order_and_prio() {
        let opp = OppVM {
            klass: Some("MAGE".into()),
            name: Some("Foo#1234".into()),
            archetype: Some(OppArchetypeVM {
                ambiguous: Some(true),
                ..arch("奇迹贼", None)
            }),
            history: Some(OppHistoryVM { wins: 3, losses: 2 }),
            ..OppVM::default()
        };
        let game = GameVM::default();
        let vm = opp_panel_vm(&input(&opp, &game, OppPanelFlags::default()));
        let kinds: Vec<(OppSubChipKind, i64)> = vm.chips.iter().map(|c| (c.kind, c.prio)).collect();
        assert_eq!(
            kinds,
            [
                (OppSubChipKind::Klass, 4),
                (OppSubChipKind::Name, 3),
                (OppSubChipKind::Archetype, 1),
                (OppSubChipKind::History, 2),
            ]
        );
        assert_eq!(
            vm.chips[0].text,
            UiText::key("class.MAGE").or_missing(raw("MAGE"))
        );
        assert_eq!(vm.chips[1].text, raw("Foo"), "昵称只取 BattleTag 的 # 之前");
        let ambiguous = UiText::with_vars("overlay.archetypeAmbiguous", [("name", raw("奇迹贼"))]);
        let label = UiText::with_vars(
            "overlay.archetypeCount",
            [("label", ambiguous.clone()), ("n", raw("3"))],
        )
        .or_missing(UiText::join(vec![ambiguous, raw(" (3)")], ""));
        assert_eq!(vm.chips[2].text, label);
        let wl = || [("w", raw("3")), ("l", raw("2"))];
        assert_eq!(
            vm.chips[3].text,
            UiText::with_vars("overlay.rematchShort", wl())
        );
        // 完整提示：首行各段 ` · ` 连接（历史交手写全句），存疑说明另起一行；云统计没开不写胜率
        let tip = vm.sub_tip.expect("有提示");
        assert_eq!(
            tip,
            UiText::join(
                vec![
                    UiText::join(
                        vec![
                            UiText::key("class.MAGE").or_missing(raw("MAGE")),
                            raw("Foo"),
                            label,
                            UiText::with_vars("overlay.rematch", wl()),
                        ],
                        " · "
                    ),
                    UiText::key("overlay.archetypeAmbiguousTip"),
                ],
                "\n"
            )
        );
    }

    #[test]
    fn header_tip_carries_cloud_winrate_and_slice() {
        let opp = OppVM {
            archetype: Some(OppArchetypeVM {
                cloud_wr: Some(stat(55.0, 1000)),
                ..arch("攻击德（树人德）", Some("treant-druid"))
            }),
            ..OppVM::default()
        };
        let game = GameVM::default();
        let cloud = json!({ "constructed": {
            "source": "Firestone", "format": "standard", "rank": "legend-diamond", "time": "past-20x",
        }});
        let vm = opp_panel_vm(&OppPanelInput {
            slice: CloudSlice::from_cloud_json(&cloud),
            ..input(&opp, &game, OppPanelFlags::default())
        });
        let tip = vm.sub_tip.expect("有提示");
        let lines = tip.parts.expect("分行");
        assert_eq!(lines.len(), 3, "原型名 / 环境胜率 / 切片");
        assert_eq!(
            lines[1],
            UiText::with_vars(
                "cloud.archetypeWrSample",
                [("wr", raw("55.0")), ("n", raw("1000"))]
            )
        );
        assert_eq!(
            lines[2],
            UiText::with_vars(
                "cloud.slice",
                [
                    ("source", raw("Firestone")),
                    (
                        "format",
                        UiText::key("ft.FT_STANDARD").or_missing(raw("standard"))
                    ),
                    (
                        "rank",
                        UiText::key("slice.legend-diamond").or_missing(raw("legend-diamond"))
                    ),
                    // 表里没有的值原样回显
                    ("time", raw("past-20x")),
                ]
            )
        );
        // 没有构筑切片时只写胜率行；查不到胜率时连切片也不写
        let no_slice = opp_panel_vm(&input(&opp, &game, OppPanelFlags::default()));
        assert_eq!(
            no_slice.sub_tip.and_then(|t| t.parts).map(|p| p.len()),
            Some(2)
        );
        let plain = OppVM {
            archetype: Some(arch("攻击德", None)),
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&OppPanelInput {
            slice: CloudSlice::from_cloud_json(&cloud),
            ..input(&plain, &game, OppPanelFlags::default())
        });
        assert_eq!(vm.sub_tip.and_then(|t| t.parts).map(|p| p.len()), Some(1));
        // 空对手：没有 chip、没有提示
        let empty = opp_panel_vm(&input(&OppVM::default(), &game, OppPanelFlags::default()));
        assert!(empty.chips.is_empty());
        assert_eq!(empty.sub_tip, None);
        assert_eq!(CloudSlice::from_cloud_json(&Value::Null), None);
    }

    /* ── 手牌分区：overlayOppDom ④⑤⑦（调度换牌数 / 空手牌不出 / 已知 M-N） ── */

    #[test]
    fn hand_count_and_mulligan_only_with_hand_rows() {
        let game = GameVM::default();
        let opp = OppVM {
            hand_size: 3,
            mulligan_count: 2,
            hand: vec![hand_card(1, OppHandOrigin::Drawn)],
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&input(&opp, &game, OppPanelFlags::default()));
        assert_eq!(
            vm.hand_count,
            Some(UiText::with_vars(
                "overlay.oppHandKnownOf",
                [("m", raw("1")), ("n", raw("3"))]
            ))
        );
        assert_eq!(
            vm.mulligan,
            Some(UiText::with_vars(
                "overlay.oppHandMulligan",
                [("n", raw("2"))]
            ))
        );
        // 逐张与总数一致：不写计数（总数只在头部胶囊写一次）；没换牌不占位
        let even = OppVM {
            hand_size: 1,
            hand: vec![hand_card(1, OppHandOrigin::Drawn)],
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&input(&even, &game, OppPanelFlags::default()));
        assert_eq!((vm.hand_count, vm.mulligan), (None, None));
        // 没有手牌行：整段不出，计数与调度标签都缺省
        let empty = OppVM {
            hand_size: 4,
            mulligan_count: 1,
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&input(&empty, &game, OppPanelFlags::default()));
        assert_eq!((vm.hand_count, vm.mulligan), (None, None));
    }

    /* ── 区块显隐：overlayCounters.test.ts（gravePanelVisible / oppDeckGuessVisible）+ buildOppBody ── */

    #[test]
    fn sections_follow_mode_and_switches() {
        let game = GameVM::default();
        let guess = |prob: Option<f64>| {
            Some(vec![OppGuessCardVM {
                card_id: "G".into(),
                prob,
                ..OppGuessCardVM::default()
            }])
        };
        let all_on = OppPanelFlags {
            show_secrets: true,
            show_grave: false,
            show_effects: true,
            show_play_order: true,
            show_opp_deck_guess: true,
            ..OppPanelFlags::default()
        };
        let opp = OppVM {
            guess: guess(Some(0.4)),
            ..OppVM::default()
        };
        let normal = opp_panel_vm(&input(&opp, &game, all_on)).sections;
        assert_eq!(
            normal,
            OppPanelSectionsVM {
                secrets: false,
                grave: true,
                effects: true,
                play_order: true,
                guess: true,
            },
            "普通模式：奥秘助手不进面板，墓地关开关也显示"
        );
        let expert = opp_panel_vm(&input(
            &opp,
            &game,
            OppPanelFlags {
                expert: true,
                ..all_on
            },
        ))
        .sections;
        assert!(expert.secrets);
        assert!(!expert.grave, "专家模式才认 showGrave");
        let expert_grave = OppPanelFlags {
            expert: true,
            show_grave: true,
            ..all_on
        };
        assert!(
            opp_panel_vm(&input(&opp, &game, expert_grave))
                .sections
                .grave
        );
        // oppDeckGuessVisible(true, false) === false：既没导入也没推测行
        let bare = OppVM::default();
        assert!(!opp_panel_vm(&input(&bare, &game, all_on)).sections.guess);
        let imported = OppVM {
            deck_imported: true,
            ..OppVM::default()
        };
        assert!(
            opp_panel_vm(&input(&imported, &game, all_on))
                .sections
                .guess
        );
        let off = OppPanelFlags {
            show_opp_deck_guess: false,
            ..all_on
        };
        assert!(!opp_panel_vm(&input(&imported, &game, off)).sections.guess);
        // 推测标签：未导入且宿主给了逐张概率
        assert!(opp_panel_vm(&input(&opp, &game, all_on)).guess_inferred);
        let core_only = OppVM {
            guess: guess(None),
            ..OppVM::default()
        };
        assert!(!opp_panel_vm(&input(&core_only, &game, all_on)).guess_inferred);
        let imported_with_prob = OppVM {
            deck_imported: true,
            guess: guess(Some(0.4)),
            ..OppVM::default()
        };
        assert!(!opp_panel_vm(&input(&imported_with_prob, &game, all_on)).guess_inferred);
    }

    /* ── r14 告警行：opp.ts `buildOppBody` 657–660（推算不可靠）+ 124–134 `oppIngestAlerts`（整局告警） ── */

    /// 「推算不可靠」：推测段显示（`oppDeckGuessVisible`）、导入了对手卡组、模型不可信三者同时才有；色档 unknown。
    /// 平移 `overlayOppDom` 的 opp.ts 末尾分支（hm-ui 过渡读法 `guess::unreliable_alert` 同式）。
    #[test]
    fn unreliable_guess_alert_needs_shown_imported_and_unreliable() {
        let game = GameVM::default();
        let guess_on = OppPanelFlags {
            show_opp_deck_guess: true,
            ..OppPanelFlags::default()
        };
        let imported = OppVM {
            deck_imported: true,
            deck_model_reliable: false,
            ..OppVM::default()
        };
        assert_eq!(
            opp_panel_vm(&input(&imported, &game, guess_on)).alerts,
            Some(vec![PanelAlertVM {
                tone: StatusTone::Unknown,
                text: UiText::key("overlay.oppDeckGuessUnreliable"),
            }])
        );
        // 模型可信：不报
        let reliable = OppVM {
            deck_model_reliable: true,
            ..imported.clone()
        };
        assert_eq!(
            opp_panel_vm(&input(&reliable, &game, guess_on)).alerts,
            None
        );
        // 推测段关着（showOppDeckGuess 关）：段不出、告警也不出（TS 在段内 push）
        assert_eq!(
            opp_panel_vm(&input(&imported, &game, OppPanelFlags::default())).alerts,
            None
        );
        // 没导入：推测行的「不可靠」不是这一条
        let guessing = OppVM {
            guess: Some(vec![OppGuessCardVM::default()]),
            ..OppVM::default()
        };
        assert_eq!(
            opp_panel_vm(&input(&guessing, &game, guess_on)).alerts,
            None
        );
    }

    /// 整局告警：`ingestAlertKeys` 出处序（本地玩家未解析 err → 追赶丢事件 warn → 日志摄入异常 err）按
    /// `ALERT_RANK` 稳定排好（err 两条保持出处序在前、warn 在后），与 `DeckPanelVM.alerts` 里那三条逐字相同；
    /// 一条都没有时缺省。平移 `overlayR5Dom` IR-F-07-r1 / `overlaySoloEntryDom` IR-F-07 的告警内容
    /// （接不接归渲染层）。
    #[test]
    fn ingest_alerts_are_ranked_and_match_the_deck_panel_three() {
        let game = GameVM::default();
        let opp = OppVM::default();
        let all = IngestAlertFlags {
            local_unresolved: true,
            pending_overflow: true,
            log_ingest: true,
        };
        let vm = opp_panel_vm(&OppPanelInput {
            ingest: all,
            ..input(&opp, &game, OppPanelFlags::default())
        });
        let got: Vec<(StatusTone, Option<String>)> = vm
            .ingest_alerts
            .expect("三条都在")
            .into_iter()
            .map(|a| (a.tone, a.text.key))
            .collect();
        assert_eq!(
            got,
            [
                (StatusTone::Err, Some("overlay.localUnresolved".to_string())),
                (StatusTone::Err, Some("overlay.logIngest".to_string())),
                (
                    StatusTone::Warn,
                    Some("overlay.pendingOverflow".to_string())
                ),
            ]
        );
        // 只有追赶丢事件一条
        let vm = opp_panel_vm(&OppPanelInput {
            ingest: IngestAlertFlags {
                pending_overflow: true,
                ..IngestAlertFlags::default()
            },
            ..input(&opp, &game, OppPanelFlags::default())
        });
        assert_eq!(vm.ingest_alerts.map(|a| a.len()), Some(1), "单条也照给");
        // 没有告警：缺省（不是空表）
        assert_eq!(
            opp_panel_vm(&input(&opp, &game, OppPanelFlags::default())).ingest_alerts,
            None
        );
        // 判定输入与卡组面板同一份：`of(game, hs)` 读 game.localUnresolved / inGame + pendingOverflow / hs.logIngestError
        let live = GameVM {
            in_game: true,
            local_unresolved: Some(true),
            pending_overflow: Some(true),
            ..GameVM::default()
        };
        let hs = crate::types::HsVM {
            log_ingest_error: Some("boom".to_string()),
            ..crate::types::HsVM::default()
        };
        assert_eq!(IngestAlertFlags::of(&live, &hs), all);
    }

    /* ── r14 推测分节提示：opp.ts `buildOppBody` 606–627 的 `sepTip` ── */

    /// 置信度行：`Math.round(confidence × 100)`（0.825 → 83，JS 平局朝 +∞）；「推测」行：本机样本局数 > 0 写
    /// `fmtPlural('overlay.guessBasis', games)`，否则 `overlay.guessBasisCore`；两行都没有、或推测段不显示时缺省。
    /// 平移 `overlayOppGuessDom` ①（hm-ui 过渡读法 `guess::guess_sep_tip` 同式）。
    #[test]
    fn guess_tip_rows_follow_confidence_and_basis() {
        let game = GameVM::default();
        let guess_on = OppPanelFlags {
            show_opp_deck_guess: true,
            ..OppPanelFlags::default()
        };
        let guess = |prob: Option<f64>| {
            Some(vec![OppGuessCardVM {
                card_id: "G".into(),
                prob,
                ..OppGuessCardVM::default()
            }])
        };
        let archetype = |confidence: Option<f64>, games: Option<i64>| OppArchetypeVM {
            confidence,
            history_games: games,
            ..arch("奥秘法", None)
        };
        let inferred = |a: OppArchetypeVM| OppVM {
            archetype: Some(a),
            guess: guess(Some(0.4)),
            ..OppVM::default()
        };
        let conf_row = |n: &str| OppKvRowVM {
            key: UiText::key("overlay.oppDeckGuess"),
            value: UiText::with_vars("overlay.archetypeConfidence", [("n", raw(n))]),
        };
        let no_vars: [(&'static str, UiText); 0] = [];
        let basis_row = |value: UiText| OppKvRowVM {
            key: UiText::key("overlay.guessInferred"),
            value,
        };

        let opp = inferred(archetype(Some(0.825), Some(9)));
        let vm = opp_panel_vm(&input(&opp, &game, guess_on));
        assert!(vm.guess_inferred);
        assert_eq!(
            vm.guess_tip,
            Some(vec![
                conf_row("83"),
                basis_row(UiText::plural("overlay.guessBasis", 9, no_vars)),
            ])
        );
        // 没有本机样本局：核心牌先验
        let opp = inferred(archetype(Some(0.5), None));
        assert_eq!(
            opp_panel_vm(&input(&opp, &game, guess_on)).guess_tip,
            Some(vec![
                conf_row("50"),
                basis_row(UiText::key("overlay.guessBasisCore")),
            ])
        );
        // 旧口径（只给核心牌、没有概率）：不是推测，只剩置信度行
        let legacy = OppVM {
            archetype: Some(archetype(Some(0.3), Some(4))),
            guess: guess(None),
            ..OppVM::default()
        };
        assert_eq!(
            opp_panel_vm(&input(&legacy, &game, guess_on)).guess_tip,
            Some(vec![conf_row("30")])
        );
        // 没有置信度也不是推测：两行都没有 → 缺省
        let bare = OppVM {
            archetype: Some(archetype(None, Some(4))),
            guess: guess(None),
            ..OppVM::default()
        };
        assert_eq!(opp_panel_vm(&input(&bare, &game, guess_on)).guess_tip, None);
        // 推测段不显示：不给
        let opp = inferred(archetype(Some(0.825), Some(9)));
        assert_eq!(
            opp_panel_vm(&input(&opp, &game, OppPanelFlags::default())).guess_tip,
            None
        );
        assert_eq!(js_round(82.5), 83.0);
        assert_eq!(js_round(-0.5), 0.0);
    }

    /* ── 奥秘助手：overlayCounters.test.ts「secretsUseDemo」+ secretSection 标题 + overlayBoard 浮窗门 ── */

    #[test]
    fn secrets_demo_only_out_of_game_with_preview() {
        let preview = OppPanelFlags {
            overlay_preview: true,
            ..OppPanelFlags::default()
        };
        let opp = OppVM::default();
        let out_of_game = GameVM::default();
        let sec = opp_panel_vm(&input(&opp, &out_of_game, preview))
            .secrets
            .expect("局外 + 预览 = 演示数据");
        assert!(sec.demo);
        assert!(!sec.float_ready, "演示数据不进贴屏浮窗");
        assert_eq!(
            sec.title,
            UiText::join(
                vec![
                    UiText::key("overlay.secrets"),
                    raw(" ×1"),
                    raw(" "),
                    UiText::key("overlay.secretsDemoNote"),
                ],
                ""
            )
        );
        assert_eq!(
            sec.possible,
            Some(UiText::with_vars(
                "overlay.secretsPossible",
                [("x", raw("2")), ("y", raw("3"))]
            ))
        );
        // secretsUseDemo(true, true, false) === false：对局中不演示
        let in_game = GameVM {
            in_game: true,
            ..GameVM::default()
        };
        assert_eq!(opp_panel_vm(&input(&opp, &in_game, preview)).secrets, None);
        // 没开预览也不演示
        assert_eq!(
            opp_panel_vm(&input(&opp, &out_of_game, OppPanelFlags::default())).secrets,
            None
        );
    }

    #[test]
    fn live_secrets_title_count_and_float_gate() {
        let opp = OppVM::default();
        let arena = GameVM {
            in_game: true,
            game_type: Some("GT_UNDERGROUND_ARENA".into()),
            ..GameVM::default()
        };
        let live = SecretVM {
            count: 2,
            candidates: vec![cand("b", true), cand("a", false)],
            ..SecretVM::default()
        };
        let preview = OppPanelFlags {
            overlay_preview: true,
            ..OppPanelFlags::default()
        };
        let vm = opp_panel_vm(&OppPanelInput {
            secrets: Some(&live),
            ..input(&opp, &arena, preview)
        });
        let sec = vm.secrets.expect("有真实奥秘");
        assert!(!sec.demo, "有真实奥秘时不演示");
        assert!(sec.float_ready);
        assert_eq!(
            sec.title,
            UiText::join(
                vec![
                    UiText::key("overlay.secrets"),
                    raw(" ×2"),
                    raw(" "),
                    UiText::key("overlay.secretsArenaNote"),
                ],
                ""
            ),
            "竞技场局标题注明候选口径"
        );
        assert_eq!(
            sec.possible,
            Some(UiText::with_vars(
                "overlay.secretsPossible",
                [("x", raw("1")), ("y", raw("2"))]
            ))
        );
        // 天梯局不加小注；候选为空（只有已确认的）不写「可能 0/0」，浮窗照样有内容
        let ranked = GameVM {
            in_game: true,
            game_type: Some("GT_RANKED".into()),
            ..GameVM::default()
        };
        let known_only = SecretVM {
            count: 1,
            candidates: Vec::new(),
            known: Some(vec![CardLiteVM {
                card_id: "K".into(),
                ..CardLiteVM::default()
            }]),
            ..SecretVM::default()
        };
        let sec = opp_panel_vm(&OppPanelInput {
            secrets: Some(&known_only),
            ..input(&opp, &ranked, OppPanelFlags::default())
        })
        .secrets
        .expect("有真实奥秘");
        assert_eq!(
            sec.title,
            UiText::join(vec![UiText::key("overlay.secrets"), raw(" ×1")], "")
        );
        assert_eq!(sec.possible, None);
        assert!(sec.float_ready);
        // 在场奥秘数为 0：候选池只是残留，浮窗不出
        let stale = SecretVM {
            count: 0,
            candidates: vec![cand("b", true)],
            ..SecretVM::default()
        };
        let sec = opp_panel_vm(&OppPanelInput {
            secrets: Some(&stale),
            ..input(&opp, &ranked, OppPanelFlags::default())
        })
        .secrets
        .expect("有奥秘 VM");
        assert!(!sec.float_ready);
    }

    #[test]
    fn flags_from_settings_json() {
        let flags = OppPanelFlags::from_settings_json(&json!({
            "uiMode": "expert",
            "showSecrets": true,
            "showGrave": false,
            "showEffects": true,
            "showPlayOrder": true,
            "showOppDeckGuess": true,
            "overlayPreview": true,
        }));
        assert_eq!(
            flags,
            OppPanelFlags {
                expert: true,
                show_secrets: true,
                show_grave: false,
                show_effects: true,
                show_play_order: true,
                show_opp_deck_guess: true,
                overlay_preview: true,
            }
        );
        // 缺键按关、缺 uiMode 按普通模式
        assert_eq!(
            OppPanelFlags::from_settings_json(&json!({})),
            OppPanelFlags::default()
        );
        assert!(!OppPanelFlags::from_settings_json(&json!({ "uiMode": "normal" })).expert);
    }

    /// 整枚 VM 的线上形状：可选字段缺省不写出、区块显隐与推测标签恒写。
    #[test]
    fn panel_wire_shape() {
        let game = GameVM::default();
        let vm = opp_panel_vm(&input(&OppVM::default(), &game, OppPanelFlags::default()));
        let v = serde_json::to_value(&vm).expect("序列化");
        assert_eq!(
            v,
            json!({
                "chips": [],
                "sections": {
                    "secrets": false,
                    "grave": true,
                    "effects": false,
                    "playOrder": false,
                    "guess": false,
                },
                "guessInferred": false,
            })
        );
        let back: OppPanelVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, vm);
    }
}
