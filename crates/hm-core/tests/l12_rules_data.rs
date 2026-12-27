//! 仓库规则数据的逐条语义锁。
//!
//! * `deckAffect.json` `playerEffects` 的附魔 → 来源卡映射与 `unique` / `mode` / `target` /
//!   `progress` 逐条固定。最初 160 行（取值 2026-11-08）的依据分三份：
//!   - 156 条（保持上游效果值的条目）与 HDT `2698623` EffectSystem 的 156 个效果类逐条核对过
//!     （显示卡、UniqueEffect、EffectDuration、EffectTarget 全部一致；HDT 的 5 个 MultipleTurns 效果
//!     `ETC_335e` / `TTN_851e` / `TTN_854e` / `TTN_908e` / `WW_341e` 本项目记 `temporary`，只在附魔在场时显示）；
//!   - `EDR_464e2`（泰兰德 → 月神引力）/ `EDR_895t`（艾维娜 → 月相演变）两条不在那次比对里：`progress` 的标签 /
//!     总数 / 倒数取自 HDT 的计数器类 `TyrandeSpellsPlayedCounter` / `AvianaElunesChosenTurnCounter`
//!     （不是 EffectSystem），并在本机 2026-11-01 / 2026-11-05 的 Power.log 核过（`rules/deck_affect.rs`
//!     登记表 `PERMANENT_PLAYER_EFFECTS` 的 src 一并写了这两份来源；口径见 `card-support-questions.md` Q17）。
//!   - `TOY_529e1`（死亡轮盘 → 死亡轮盘计数）/ `RLK_919e`（阿纳克洛斯 → 时间旅行）两条取自 HDT 2698623 的计数器类
//!     `WheelOfDeathTurnsCounter` / `AnachronosTurnCounter`：死亡轮盘只显示 `TAG_SCRIPT_DATA_NUM_1` 的数字（不写总数），
//!     阿纳克洛斯显示 `TAG_SCRIPT_DATA_NUM_2` 的「n / 2」；附魔控制者未核实，两条都 `target: both`。本机日志与夹具
//!     都没有样本，进度值的含义待真机验收（2026-11-08）。
//!
//!   改动即红：改表先改这里，并写明依据。
//! * 蓄谋诈骗犯 `VAC_333`“重放你上一张来自另一个职业的牌”——“另一”修饰的是职业，不是本牌，
//!   按 `card-support-questions.md` Q14 不排除同名：非潜行者先后打出两张诈骗犯，第二张重放的就是第一张。
//! * 卡牌类型口径：`genPool.json` 里卡文只写“牌”（card）的 69 条池不限卡牌类型（地标 / 英雄牌也是候选），
//!   锁表见 [`UNTYPED_CARD_POOLS`]；依据 `card-support-questions.md` Q8“卡牌类型口径”。

use std::path::PathBuf;

use hm_core::cards_db::CardData;
use hm_core::rules::deck_affect::{PlayerEffectMode, PlayerEffectTarget, ScriptDataTag};
use hm_core::rules::gen_pool::{GenPoolFilter, GenPoolSource};
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{card, pool_cards, prepare_pool};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

fn rules() -> RuleSet {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(
        rules.rule_data_issues().is_empty(),
        "{:?}",
        rules.rule_data_issues()
    );
    rules
}

/// 每行 `附魔 来源卡 unique mode target progress`：`U` / `-` 是 unique 真假；`mode` 缺省写 `permanent`、
/// `target` 缺省写 `self`；`progress` 写 `标签:总数[:countdown]`（没有总数、原样显示值的写 `标签:-`），
/// 没有进度写 `-`。
const PLAYER_EFFECTS: &str = "AT_061e AT_061 - temporary self -
AT_086e AT_086 - temporary enemy -
AV_109e AV_109 - temporary self -
BAR_705e BAR_705 U temporary enemy -
BAR_854e BAR_854 - conditional self -
BE_008e BE_008 - temporary self -
BE_009t1e BE_009t1 - temporary self -
BE_090e1 BE_090t3 - permanent self -
BE_090e2 BE_090 U permanent self -
BE_209e2 BE_209 U permanent self -
BE_221e BE_221 - conditional self -
BE_222e BE_222 - conditional self -
BE_223e BE_223 - conditional self -
BE_250e BE_250 U permanent self -
BE_327te BE_327t1 - temporary self -
BE_337e2 BE_337 - spellSchools self -
BE_557e2 BE_557 - conditional self -
BE_565e BE_565 U permanent self -
BE_784t4e BE_784t4 - conditional self -
BE_852e BE_852 - permanent self -
BE_EVENT_100e BE_EVENT_100 U temporary self -
BE_EVENT_101e BE_EVENT_101 U temporary self -
BE_EVENT_108e BE_EVENT_108 - permanent self -
BT_416e CORE_BT_416 - conditional self -
BT_753e BT_753 - temporary enemy -
CAP_404e CAP_404 - temporary enemy -
CAP_406e CAP_406 - permanent self -
CATA_001e CORE_CATA_001 - conditional self -
CATA_180e CATA_180 - conditional self -
CATA_213e CATA_213 - permanent self -
CATA_213e2 CATA_213 - permanent self -
CATA_216e CATA_216 - permanent self -
CATA_301e CATA_301 - conditional self -
CATA_307e CATA_307 - conditional self -
CATA_458e CATA_458 - permanent self -
CATA_553e CATA_553 - permanent self -
CATA_553e2 CATA_553t - permanent self -
CATA_591e CATA_591 - permanent self -
CS3_008e CS3_008 - conditional self -
DAL_081e DAL_081 - temporary self -
DEEP_020e DEEP_020 - permanent self -
DINO_417e DINO_417 - temporary self -
DINO_421e DINO_421 - permanent self -
DMF_511e DMF_511 - temporary self -
DMF_512e DMF_512 - temporary self -
DRG_074e DRG_074 U temporary self -
DRG_401e DRG_401 - temporary both -
EDR_270e EDR_270 - conditional self -
EDR_449e EDR_449 - temporary self -
EDR_464e2 EDR_464 - conditional self TAG_SCRIPT_DATA_NUM_1:3
EDR_482e EDR_482 - conditional self -
EDR_483e EDR_483 - conditional self -
EDR_489e1 EDR_489 U conditional self -
EDR_489e2 EDR_489 U conditional self -
EDR_520e EDR_520 - temporary self -
EDR_845e1 EDR_845 U permanent self -
EDR_847e EDR_847 - conditional self -
EDR_895e EDR_895 U permanent self -
EDR_895t EDR_895 - temporary self TAG_SCRIPT_DATA_NUM_1:3:countdown
END_006e END_006 - temporary self -
END_025e END_025 - temporary self -
ETC_106e ETC_106 - conditional self -
ETC_330e1 ETC_330 - permanent self -
ETC_335e ETC_335 - temporary self -
ETC_367e ETC_367 - temporary self -
ETC_371e1 ETC_371 - permanent self -
ETC_813e ETC_813 - conditional self -
ETC_831e ETC_831 - conditional self -
EX1_128e EX1_128 U temporary self -
EX1_145o CORE_EX1_145 - temporary self -
FIR_919e FIR_919 - temporary self -
FIR_921e FIR_927 - temporary self -
FP1_030e FP1_030 - temporary enemy -
GDB_121e GDB_121 - permanent self -
GDB_122e2 GDB_122 - conditional self -
GDB_135e GDB_135 - conditional self -
GDB_138e2 GDB_138 - temporary self -
GDB_229e GDB_229 - conditional self -
GDB_232e GDB_232 - conditional self -
GDB_333e GDB_333 - conditional self -
GDB_444e GDB_444 - conditional self -
GDB_450e GDB_450 - conditional self -
GDB_455e GDB_455 - conditional self -
GDB_470e GDB_470 - temporary self -
GDB_720e GDB_720 - conditional self -
GDB_861e GDB_861 - conditional self -
GDB_873e GDB_873 - conditional self -
GDB_874e GDB_874 - conditional self -
GDB_875e GDB_875 - conditional self -
GIL_203e GIL_203 - temporary enemy -
GIL_665e GIL_665 U temporary enemy -
ICC_827e3 ICC_827 - temporary self -
JAIL_122e5 JAIL_122 - permanent self -
JAIL_430e1 JAIL_430 U permanent self -
JAIL_509e JAIL_509 - permanent self -
JAIL_719e2 JAIL_719 U permanent self -
JAIL_860e JAIL_860 U temporary self -
JAM_006e JAM_006 - temporary enemy -
JAM_026e JAM_026 - conditional self -
JAM_034e JAM_034 - temporary enemy -
MAW_014e2 MAW_014 - temporary enemy -
MAW_024e2 MAW_024 - permanent both -
MAW_024e3 MAW_024 - permanent both -
MIS_902e MIS_902 - conditional self -
NEW1_029e NEW1_029 - temporary enemy -
REV_378e REV_378 - temporary enemy -
REV_504e REV_504 - temporary self -
REV_960e REV_960 - temporary enemy -
RLK_207e RLK_207 - conditional self -
RLK_527e2 RLK_527 U temporary self -
RLK_591e RLK_591 U temporary self -
RLK_591e1 RLK_591 U temporary self -
RLK_656e RLK_656 - temporary self -
RLK_706e3 RLK_706 - permanent self -
RLK_919e RLK_919 - temporary both TAG_SCRIPT_DATA_NUM_2:2
SCH_158e SCH_158 - conditional self -
SCH_233e SCH_233 - conditional self -
SCH_237e SCH_237 - conditional self -
SCH_250e SCH_250 U temporary enemy -
SCH_270e SCH_270 - conditional self -
SCH_300e SCH_300 - conditional self -
SCH_305e2 SCH_305 - temporary self -
SCH_333e SCH_333 - conditional self -
SCH_713e SCH_713 - temporary enemy -
SC_002e SC_002 - permanent self -
SC_751e SC_751 - conditional self -
SC_755e2 SC_755 - conditional self -
SC_759e SC_759 - conditional self -
SW_462e SW_462 - temporary self -
TID_719e TID_719 - temporary enemy -
TID_744e TID_744 - temporary enemy -
TIME_005t8e TIME_005t8 - conditional self -
TIME_024e2 TIME_024 - temporary self -
TIME_446e TIME_446 - conditional self -
TIME_609t2e TIME_609t2 - permanent self -
TIME_618e TIME_618 U conditional self -
TIME_619e TIME_619t3 - permanent self -
TIME_619e2 TIME_619t4 - permanent self -
TIME_619e3 TIME_619t5 - permanent self -
TIME_716e3 TIME_716 - temporary enemy -
TIME_861e1 TIME_861 - conditional self -
TIME_EVENT_998e1 TIME_EVENT_998 U temporary self -
TLC_100t12e TLC_100t12 - conditional self -
TLC_100t22e TLC_100t22 - conditional self -
TLC_100t32e TLC_100t32 - conditional self -
TLC_110e TLC_110 - permanent self -
TLC_232e TLC_232 - temporary self -
TLC_250e TLC_250 - temporary enemy -
TLC_251e TLC_251 - conditional self -
TLC_257e1 TLC_257 - permanent self -
TLC_428e TLC_428 - conditional self -
TLC_439e2 TLC_439 - conditional enemy -
TLC_450e TLC_450 - conditional self -
TLC_513e2 TLC_513t U permanent self -
TLC_631e TLC_631t - permanent self -
TLC_823e1 TLC_823 - temporary self -
TLC_828e TLC_828 - permanent self -
TOY_383e TOY_383 - permanent self -
TOY_501e TOY_501 - conditional self -
TOY_512e1 TOY_512 - conditional self -
TOY_521e TOY_521 - temporary self -
TOY_529e1 TOY_529 - temporary both TAG_SCRIPT_DATA_NUM_1:-
TOY_800e1 TOY_800 - temporary self -
TOY_850e TOY_850 - temporary self -
TRL_302e TRL_302 - temporary self -
TRL_310e TRL_310 - temporary self -
TRL_390e2 TRL_390 - conditional self -
TTN_095e TTN_095 - conditional self -
TTN_503e TTN_503 - conditional self -
TTN_726e TTN_726 U temporary enemy -
TTN_744e1 TTN_744 - temporary enemy -
TTN_752e TTN_752 - conditional self TAG_SCRIPT_DATA_NUM_1:3:countdown
TTN_811e TTN_811 - permanent self -
TTN_830e TTN_830 - temporary self -
TTN_842t1 TTN_842 - permanent self -
TTN_850e1 TTN_850 - permanent enemy -
TTN_851e TTN_851 - temporary enemy -
TTN_854e TTN_854 - temporary self -
TTN_908e TTN_908 - temporary self -
UNG_067t1e UNG_067t1 U permanent self -
UNG_831e UNG_831 U temporary enemy -
UNG_916e UNG_916 - temporary self -
VAC_332e VAC_332 - conditional self -
VAC_409e VAC_409 - conditional self -
VAC_426e VAC_426 U permanent self -
VAC_427e VAC_427 - temporary self -
VAC_443e VAC_443 - conditional self -
VAC_508e VAC_508 - temporary self -
VAC_524e VAC_524 - temporary both -
VAC_919e VAC_919 - conditional self -
VAC_952e VAC_952 - conditional self -
WON_015e WON_015 - conditional self -
WORK_013e WORK_013 - permanent self -
WORK_022e WORK_022 - temporary self -
WORK_041e WORK_041 - conditional self -
WW_324e WW_324 - conditional self -
WW_335e WW_335 - conditional self -
WW_341e WW_341 - temporary self -
WW_356e WW_356 - temporary self -
WW_383e WW_383 - conditional self -
WW_403e WW_403 - conditional enemy -
WW_409e WW_409 - conditional self -
YOD_033e YOD_033 - temporary enemy -
YOG_082e YOG_082 - conditional self -
YOG_300e YOG_300 - conditional self -
YOG_503e1 YOG_503 - temporary enemy -
YOG_522e YOG_522 - temporary self -
YOP_001e YOP_001 - conditional self -";

fn mode(word: &str) -> PlayerEffectMode {
    match word {
        "permanent" => PlayerEffectMode::Permanent,
        "spellSchools" => PlayerEffectMode::SpellSchools,
        "conditional" => PlayerEffectMode::Conditional,
        "temporary" => PlayerEffectMode::Temporary,
        other => panic!("未知 mode {other}"),
    }
}

fn target(word: &str) -> PlayerEffectTarget {
    match word {
        "self" => PlayerEffectTarget::Controller,
        "enemy" => PlayerEffectTarget::Opponent,
        "both" => PlayerEffectTarget::Both,
        other => panic!("未知 target {other}"),
    }
}

/// `标签:总数[:countdown]` → `(tag, total, countdown)`；总数写 `-` 表示没有总数（原样显示值）。
fn progress(word: &str) -> Option<(ScriptDataTag, Option<i64>, bool)> {
    if word == "-" {
        return None;
    }
    let parts: Vec<&str> = word.split(':').collect();
    let tag = match parts[0] {
        "TAG_SCRIPT_DATA_NUM_1" => ScriptDataTag::Num1,
        "TAG_SCRIPT_DATA_NUM_2" => ScriptDataTag::Num2,
        other => panic!("未知进度标签 {other}"),
    };
    let total = match parts[1] {
        "-" => None,
        n => Some(n.parse().expect("进度总数")),
    };
    Some((tag, total, parts.get(2) == Some(&"countdown")))
}

/// `playerEffects` 逐条等于锁表，锁表也不多不少。
#[test]
fn player_effects_match_the_locked_table() {
    let rules = rules();
    let table = rules.deck_affect();
    let mut seen = Vec::new();
    let mut problems = Vec::new();
    for row in PLAYER_EFFECTS.lines() {
        let f: Vec<&str> = row.split_whitespace().collect();
        let [id, card_id, unique, mode_word, target_word, progress_word] = f[..] else {
            panic!("锁表行格式不对：{row}");
        };
        seen.push(id.to_owned());
        let Some(rule) = table.player_effect_of(id) else {
            problems.push(format!("{id}：表里没有"));
            continue;
        };
        let got = (
            rule.card_id.as_str(),
            rule.unique,
            rule.mode,
            rule.target,
            rule.progress
                .as_ref()
                .map(|p| (p.tag, p.total, p.countdown)),
        );
        let want = (
            card_id,
            unique == "U",
            mode(mode_word),
            target(target_word),
            progress(progress_word),
        );
        if got != want {
            problems.push(format!("{id}：表里 {got:?} ≠ 锁表 {want:?}"));
        }
    }
    // 三种可叠加恩泽沿用 Firestone 的玩家附魔到抉择项映射；时间穿越在其玩家附魔在场期间属于临时效果。
    assert_eq!(seen.len(), 208, "锁表行数");
    let (ok, bad) = rules.rule_tables_checked();
    assert!(bad.is_empty(), "{bad:?}");
    let registered = ok
        .iter()
        .find(|t| t.name == "PERMANENT_PLAYER_EFFECTS")
        .map(|t| t.ids.clone())
        .expect("PERMANENT_PLAYER_EFFECTS 表");
    let unlocked: Vec<&String> = registered.iter().filter(|id| !seen.contains(*id)).collect();
    assert!(
        unlocked.is_empty(),
        "playerEffects 新增了没进锁表的条目（核对 HDT EffectSystem 后补进 PLAYER_EFFECTS）：{unlocked:?}"
    );
    assert!(
        problems.is_empty(),
        "playerEffects 与锁表不一致：\n{}",
        problems.join("\n")
    );
}

/// 键按剥前缀登记：真实附魔 `CORE_CATA_001e` / `VAN_NEW1_029e` 查得到，键本身不是死条目。
#[test]
fn player_effect_lookup_strips_the_set_prefix() {
    let rules = rules();
    let table = rules.deck_affect();
    let tichondrius = table
        .player_effect_of("CORE_CATA_001e")
        .expect("CORE_CATA_001e 经剥前缀命中 CATA_001e");
    assert_eq!(tichondrius.card_id, "CORE_CATA_001");
    assert_eq!(tichondrius.mode, PlayerEffectMode::Conditional);
    let leeroy = table
        .player_effect_of("VAN_NEW1_029e")
        .expect("VAN_NEW1_029e 经剥前缀命中 NEW1_029e");
    assert_eq!(leeroy.target, PlayerEffectTarget::Opponent);
    assert!(
        table.player_effect_of("CATA_001").is_none(),
        "来源卡不是附魔键"
    );
}

/// 卡文只写“牌”（card）、以前被生成器补成 `types: [MINION, SPELL, WEAPON]` 的 69 条——生成段 46 条
/// （“随机 / 发现一张 X 牌”）加手写段 23 条牌库来源（`source: deck` / `oppDeck`，含纠缠宿命 `TIME_432` 的两个
/// 牌库分支）。Firestone 19.3.2 的候选基池
/// 不按卡牌类型过滤，只有卡模块显式 `hasCorrectType` 才限类型，这 69 张的模块都
/// 没有；牌库来源的池就是真实牌库内容。秘制配料 `JAIL_201` / `JAIL_201b` 更早已按同一口径放开，一并锁住。
///
/// 纠缠宿命 `TIME_432` 的两个 `branches` 分支（我方 / 对手牌库）：Firestone 19.3.2
/// `libs/game-state/src/lib/services/cards/intertwined-fate.ts` 用 `knownDeckCardIds` 原样列双方牌库、没有类型谓词。
/// 两支都是不附加卡牌条件的裸牌库池——每支自己带 `unknownCount`，身份隐藏的牌按支计成背面牌，
/// 所以这种形状可以登记（见 `hm-core` 的 `rules::tests::gen_pool_branches_keep_a_displayable_shape`）。
const UNTYPED_CARD_POOLS: &str = "AT_061 AT_118 BAR_081 BE_264 BOT_084 CATA_591 CFM_321 CFM_605 CFM_649 CFM_852
DAL_736 DRG_231 DS1_184 ETC_077 EX1_182 EX1_339 FIR_927 GDB_129 GDB_846 GIL_696 GIL_827 ICC_207 JAIL_328 JAIL_734
JAIL_875 KAR_069 LOE_006 LOE_023 LOE_029 MIS_708 NX2_025 NX2_044 OG_072 OG_330 OG_335 REV_901 REV_947 RLK_210
RLK_845 SW_045 SW_433 TIME_432 TIME_701 TLC_451 TLC_460 TLC_515 TOY_006 TOY_054 TOY_851 TRL_096 TRL_527 ULD_188
ULD_231 ULD_309 UNG_032 UNG_856 UNG_922 WON_023 WON_056 WON_096 WON_130 WON_317 WON_331 WON_332 WORK_070 WW_379
WW_411 YOD_025 YOP_001 JAIL_201 JAIL_201b";

/// 过滤器本身及其 `any` 子池 / `branches` 分支里任何一处写了 `type` 或 `types`，都记一条。
fn typed_leaves(filter: &GenPoolFilter, path: &str, out: &mut Vec<String>) {
    if filter.card_type.is_some() || filter.types.is_some() {
        out.push(format!(
            "{path} type={:?} types={:?}",
            filter.card_type, filter.types
        ));
    }
    for (i, sub) in filter.any.iter().flatten().enumerate() {
        typed_leaves(sub, &format!("{path}.any[{i}]"), out);
    }
    for branch in filter.branches.iter().flatten() {
        typed_leaves(
            &branch.filter,
            &format!("{path}.branches[{}]", branch.label),
            out,
        );
    }
}

/// 这 69 条（加 `JAIL_201` / `JAIL_201b`）从顶层到 `any` / `branches` 都既没有 `type` 也没有 `types`；
/// 卡文写明类型的照旧限类型（子弹上膛 `AT_061` 的“猎人牌”不限，`AT_007` 的“随机法术”仍是 `type: SPELL`）。
#[test]
fn plain_card_pools_do_not_narrow_the_card_type() {
    let rules = rules();
    let mut problems = Vec::new();
    let mut seen = 0;
    for id in UNTYPED_CARD_POOLS.split_whitespace() {
        seen += 1;
        let Some(filter) = rules.gen_pool_of(id) else {
            problems.push(format!("{id}：表里没有"));
            continue;
        };
        let mut typed = Vec::new();
        typed_leaves(filter, id, &mut typed);
        if !typed.is_empty() {
            problems.push(format!("仍限类型：{}", typed.join("；")));
        }
    }
    assert_eq!(seen, 71, "锁表条数");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // 纠缠宿命的两支都是裸牌库池：除来源与「不剔自己」外没有别的条件
    let fates = rules.gen_pool_of("TIME_432").expect("TIME_432");
    let branches = fates.branches.as_deref().expect("两支");
    assert_eq!(branches.len(), 2);
    for (branch, source) in branches
        .iter()
        .zip([GenPoolSource::Deck, GenPoolSource::OppDeck])
    {
        assert_eq!(branch.filter.source, Some(source), "{}", branch.label);
        assert_eq!(
            GenPoolFilter {
                source: None,
                exclude_self: None,
                ..branch.filter.clone()
            },
            GenPoolFilter::default(),
            "{}",
            branch.label
        );
    }
    // 写明类型的不受影响：黑市摊贩 `LOE_023` 的“1 费牌”只按费用，`AT_007` 的“随机法术”仍限类型
    let peddler = rules.gen_pool_of("LOE_023").expect("LOE_023");
    assert_eq!(peddler.cost, Some(1));
    let spell_pool = rules.gen_pool_of("AT_007").expect("AT_007");
    assert_eq!(spell_pool.card_type.as_deref(), Some("SPELL"));
}

fn with_class(mut c: CardData, class: &str) -> CardData {
    c.card_class = Some(class.into());
    c
}

/// 潜行者以外的职业先后打出两张蓄谋诈骗犯，第二张重放的是第一张（同名不排除）；
/// 潜行者自己打出时，诈骗犯按职业排除，重放的是更早的火球术。
#[test]
fn vac_333_replays_an_earlier_conman_for_a_non_rogue() {
    let ids = |t: &Tracker| -> Option<Vec<String>> {
        pool_cards(t, "VAC_333").map(|cards| cards.into_iter().map(|c| c.card_id).collect())
    };
    let db = MapCardsDb::from_cards([
        with_class(card("VAC_333", 333, "MINION"), "ROGUE"),
        with_class(card("CS2_029", 315, "SPELL"), "MAGE"),
    ]);
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(rules()));
    // 我方先打火球术，再打一张诈骗犯；手里的下一张诈骗犯要重放谁？
    prepare_pool(&mut t, "P1", "CS2_029 VAC_333", None);
    // 潜行者：诈骗犯是本职业牌，不算“另一个职业”（桩卡库不认英雄卡，职业直接登记）
    t.cs.hero_classes.insert(1, "ROGUE".into());
    assert_eq!(ids(&t), Some(vec!["CS2_029".to_owned()]));
    // 法师拿到的诈骗犯：火球术是本职业牌，上一张来自另一个职业的就是先前那张诈骗犯
    t.cs.hero_classes.insert(1, "MAGE".into());
    assert_eq!(ids(&t), Some(vec!["VAC_333".to_owned()]));
}
