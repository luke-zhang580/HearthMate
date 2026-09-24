//! 契约生成（D-1）：Rust 契约类型 → ts-rs → `src/shared/contract/*.ts`（入库，前端 import）。
//!
//! # 单源
//!
//! 渲染层与宿主之间的全部形状（`state` 帧 `AppState` 及其子 VM、设置、战绩 / 竞技场 / 卡组库记录、
//! 卡面详情）只在 Rust 里定义一次：`crates/hm-core/src/types.rs`。本测试用 ts-rs 把它们渲染成 TS，
//! 按领域拆成几份模块文件（减少并行开发时的合并冲突），外加汇总出口 `index.ts`。手写的
//! `src/shared/types.ts` 随之删除；渲染层私有的声明（宿主桥 `MainApi` / `OverlayApi`）留在
//! `src/renderer/src/types.d.ts`。
//!
//! # 门禁：没重新生成就红
//!
//! [`generated_contract_is_up_to_date`] 在内存里重新渲染一遍，与仓库里的文件逐字节比对：
//! 改了 Rust 契约却没重新生成、手改了生成物、生成目录里多出 / 缺了文件，都红。
//! 重新生成（写回工作区，随改动一起提交）：
//!
//! ```text
//! HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract
//! ```
//!
//! # 渲染口径（ts-rs 原样输出之外只做三件事）
//!
//! 1. Rust 的 `i64` 被 ts-rs 渲染成 `bigint`，契约里那些都是普通 JSON 整数，改写成 `number`；
//! 2. `IndexMap<K, V>` 被渲染成可选映射类型 `{ [key in K]?: V }`，按契约口径（与原 types.ts 一致）
//!    改写成 `Record<K, V>`；
//! 3. 每份模块文件按 ts-rs 给出的依赖补 `import type`，文件头写明生成来源。
//!
//! 可选性来自 Rust：`contract!` 宏给结构体打 `ts(optional_fields)`，`Option` 字段一律 `f?: T`；
//! 真正序列化出 `null` 的字段（`AppState.deck` 等）逐个标 `ts(optional = false)`，渲染成 `f: T | null`。
//!
//! 运行期契约测试（`app.rs` 的 `production_hs_covers_every_ts_field`、`stores.rs` 的卡库帧测试）
//! 读的也是这里的生成物（`test_support::ts_contract_fields`），不是手写 TS。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hm_core::ipc::*;
use hm_core::types::*;
use ts_rs::TS;

/// 生成物目录（相对仓库根）。
const CONTRACT_DIR: &str = "src/shared/contract";

/// 重新生成的开关。
const BLESS_ENV: &str = "HM_TS_BLESS";

/// 仓库根：`CARGO_MANIFEST_DIR` 是 `crates/hm-app`，向上两级。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("解析仓库根失败")
}

/// 一个被导出的契约类型。
struct Exported {
    /// TS 名（= Rust 类型名，见 [`type_names_match_ts_rs_idents`]）
    name: &'static str,
    /// ts-rs 的 `ident()`，用来核对 `name`
    ident: String,
    /// `type X = …;`（ts-rs 原样）
    decl: String,
    /// 直接依赖的契约类型（ts-rs 的 `dependencies()`）
    deps: Vec<String>,
}

macro_rules! exported {
    ($($t:ty),+ $(,)?) => {
        vec![$(Exported {
            name: stringify!($t),
            ident: <$t as TS>::ident(),
            decl: <$t as TS>::decl(),
            deps: <$t as TS>::dependencies().into_iter().map(|d| d.ts_name).collect(),
        }),+]
    };
}

/// 一份模块文件。
struct Module {
    file: &'static str,
    title: &'static str,
    types: Vec<Exported>,
}

/// 模块划分与每个模块导出的类型（顺序即文件里的顺序）。
fn modules() -> Vec<Module> {
    vec![
        Module {
            file: "cards.ts",
            title: "卡牌与我方卡组：记牌器、手牌、卡组分析、卡面详情与动态关联",
            types: exported![
                CardVM,
                CreatedCardVM,
                SideboardGroupVM,
                OwnHandCardVM,
                DeckSource,
                DeckRunes,
                DeckRecord,
                DeckVM,
                DeckAnalysisTypes,
                DeckAnalysisRarity,
                DeckAnalysisSideboard,
                DeckAnalysis,
                DeckKnownSource,
                DeckPosition,
                DeckPositionNamed,
                DeckKnownCardVM,
                CardLiteVM,
                DynamicRelatedKind,
                OracleKind,
                AffectKind,
                PoolSource,
                DynamicRelatedBranchVM,
                DynamicRelatedVM,
                CardDetailVM,
                TrackedMechanic,
            ],
        },
        Module {
            file: "constructed.ts",
            title: "构筑对局：对手、奥秘、墓地、场面、计数器、持续物、发现、对局与今日会话",
            types: exported![
                OppCardVM,
                PossibleCardVM,
                OppHandOrigin,
                CardBuffVM,
                OppHandCardVM,
                OppSummonedVM,
                OppArchetypeVM,
                OppGuessCardVM,
                OppHistoryVM,
                // WP-4D（F1-06 c）：对手传说组提示
                ArenaPackageHintVM,
                OppVM,
                SecretCardVM,
                SecretVM,
                GraveKind,
                GraveCardVM,
                GravePoolCardVM,
                GravePoolBadgeVM,
                GravePoolsVM,
                GraveVM,
                BoardMinionVM,
                BoardVM,
                SpellSchoolCountVM,
                CountersVM,
                EffectKind,
                EffectVM,
                EffectsVM,
                CoinPlay,
                UnsupportedMode,
                GameVM,
                DiscoverCardVM,
                DiscoverVM,
                StreakResult,
                StreakVM,
                SessionRecapVM,
            ],
        },
        Module {
            file: "battlegrounds.ts",
            title: "酒馆战棋：英雄行、阵容、面板与随从池",
            types: exported![
                BgBoardCardVM,
                BgBoardSnapVM,
                BgDuoBoardVM,
                BgCardRefVM,
                BgDuoBoardsVM,
                BgHpCurvePointVM,
                BgOppMmrVM,
                BgTierUpVM,
                BgHeroPickVM,
                BgHeroVM,
                // WP-4C（F1-07）：饰品 / 黑暗赠礼选择
                BgOfferKind,
                BgOfferCandidateVM,
                BgOfferVM,
                BgVM,
                BgPoolMinionVM,
                BgPoolTierVM,
                BgPoolRemainingDoubt,
                BgPoolVM,
            ],
        },
        Module {
            file: "state.ts",
            title: "整帧状态 AppState 与宿主面：炉石 / 侧车 / 存档问题 / 卡库 / 云统计 / meta",
            types: exported![
                StoreKind,
                StoreIssueKind,
                SecretIssueKind,
                RestoreNoticeKind,
                RestoreNoticeVM,
                StoreIssue,
                DipRect,
                HsWindowMode,
                HsWindowVM,
                RankMedal,
                RankDetail,
                ArenaDeckFrameStat,
                MemReaderVM,
                LoopHealthVM,
                LoopHealthEntryVM,
                PendingMatchWritesVM,
                ArenaSeasonVM,
                ArenaSeasonModeVM,
                CatchupPhase,
                CatchupVM,
                // WP-4F（F1-08）：数据源网络状况
                NetHealthVM,
                // IR-E-05 / IR-E-08：日志摄入故障与热键注册失败的结构化形态
                IngestIssueKind,
                IngestIssue,
                HotkeyRegisterFailure,
                HsVM,
                CardsDbStatus,
                CardsDbSource,
                CardsDbRelatedError,
                CardsDbFirestone,
                CardsDbVM,
                MetaStatEntry,
                MetaStatSource,
                MetaStatSourceEntry,
                CloudArchetypeStat,
                CloudSource,
                CloudConstructedVM,
                CloudArenaClassRow,
                CloudArenaClassesVM,
                CloudVM,
                AppState,
            ],
        },
        Module {
            file: "settings.ts",
            title: "设置 AppSettings 与悬浮层几何 / 皮肤 / 云统计切片 / 计数器显隐等枚举",
            types: exported![
                OverlayPos,
                OverlaySize,
                // WP-3A（D-7）：悬浮层位置的锚边 + 比例
                OverlayAnchorEdge,
                OverlayAnchor,
                OverlayPixelPos,
                OverlayRatioPos,
                ExtraWinBounds,
                OverlayPixelPosKey,
                OverlayRatioPosKey,
                Lang,
                ProxyMode,
                ConstructedRankSlice,
                ConstructedTimeSlice,
                BgMmrSlice,
                BgTimeSlice,
                ArenaTimeSlice,
                SkinBase,
                SkinBgMode,
                SkinBgFit,
                SkinClassScheme,
                SkinSemanticScheme,
                UiMode,
                CounterVis,
                CounterSideModes,
                SpecialCounterId,
                AppSettings,
            ],
        },
        Module {
            file: "records.ts",
            title: "持久化记录：战绩、战绩摘要、卡组库、竞技场三选一评分与轮次",
            types: exported![
                MatchBgCombatMinion,
                MatchBgCombat,
                MatchPlayedCard,
                MatchSide,
                MatchTimelinePlay,
                // WP-4A（F1-03）：战绩里的对手原型
                MatchOppArchetype,
                // WP-4B（F1-02）：调度记录
                MulliganAdvice,
                MatchMulliganCard,
                MatchMulligan,
                // WP-4C（F1-07）
                MatchBgOfferPick,
                MatchRecord,
                MatchSummaryBucket,
                MatchSummaryFacets,
                MatchSummaryBgHero,
                MatchSummaryBg,
                MatchSummaryScope,
                // WP-4B（F1-02）：留牌统计
                MulliganCardStat,
                MulliganGroupStat,
                MulliganSummary,
                MatchSummary,
                SavedDeck,
                ArenaWrKind,
                ArenaOfferCard,
                ArenaOfferSource,
                ArenaStatsMode,
                ArenaStatContext,
                ArenaOfferVM,
                // WP-4D（F1-06 b）：重抽整副排序
                ArenaRedraftCardVM,
                ArenaRedraftVM,
                ArenaPick,
                ArenaDeckEntry,
                ArenaMode,
                ArenaRun,
            ],
        },
        Module {
            file: "ipc.ts",
            title: "IPC 返回形状（宿主自己拼的那些；返回裸契约类型的命令直接用上面各模块的类型）",
            types: exported![
                IpcResult,
                IpcApplied,
                IpcSavedPath,
                IpcOpenResult,
                MatchPageRow,
                MatchPageReply,
                SearchCardRow,
                SearchCardsReply,
                HeroDbfReply,
                // WP-4E / F1-10：回放与环境卡组（get-match-replay / get-meta-decks 的返回体）
                ReplayCardVM,
                ReplaySideVM,
                ReplayBgVM,
                ReplayTurnVM,
                MatchReplayVM,
                MetaDeckVM,
                MetaDecksVM,
            ],
        },
    ]
}

/// 把 `word` 作为完整标识符替换（前后都不是标识符字符）。
fn replace_word(src: &str, word: &str, with: &str) -> String {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(pos) = rest.find(word) {
        let before = rest[..pos].chars().next_back();
        let after = rest[pos + word.len()..].chars().next();
        out.push_str(&rest[..pos]);
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            out.push_str(word);
        } else {
            out.push_str(with);
        }
        rest = &rest[pos + word.len()..];
    }
    out.push_str(rest);
    out
}

/// `{ [key in K]?: V }` → `Record<K, V>`（可嵌套；V 里的括号按深度配对）。
fn rewrite_mapped_types(src: &str) -> String {
    const OPEN: &str = "{ [key in ";
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(pos) = rest.find(OPEN) {
        out.push_str(&rest[..pos]);
        let after_open = &rest[pos + OPEN.len()..];
        let Some(key_end) = after_open.find("]?: ") else {
            out.push_str(OPEN);
            rest = after_open;
            continue;
        };
        let key = &after_open[..key_end];
        let value_src = &after_open[key_end + "]?: ".len()..];
        let mut depth = 0usize;
        let mut end = None;
        for (i, ch) in value_src.char_indices() {
            match ch {
                '{' | '[' | '(' | '<' => depth += 1,
                '}' if depth == 0 => {
                    end = Some(i);
                    break;
                }
                '}' | ']' | ')' | '>' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let Some(end) = end else {
            out.push_str(OPEN);
            rest = after_open;
            continue;
        };
        let value = rewrite_mapped_types(value_src[..end].trim());
        let _ = write!(out, "Record<{key}, {value}>");
        rest = &value_src[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 一条 ts-rs 声明的最终渲染。
fn render_decl(decl: &str) -> String {
    rewrite_mapped_types(&replace_word(decl, "bigint", "number"))
}

/// 渲染结果里出现的标识符（去掉块注释与字符串字面量）。
///
/// `ts(type = "…")` 整型覆写的类型没有 ts-rs 依赖信息（如 `MatchPageRow` 引用 `MatchRecord`），
/// import 按名字补；普通类型的 ts-rs 依赖本来就都出现在文本里，两者取并集。
fn referenced_names(decl: &str) -> BTreeSet<String> {
    let mut code = String::with_capacity(decl.len());
    let mut rest = decl;
    while let Some(start) = rest.find("/*") {
        code.push_str(&rest[..start]);
        rest = match rest[start..].find("*/") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    code.push_str(rest);
    let mut out = BTreeSet::new();
    let mut ident = String::new();
    let mut quote: Option<char> = None;
    let flush = |ident: &mut String, out: &mut BTreeSet<String>| {
        if ident.chars().next().is_some_and(|c| !c.is_ascii_digit()) {
            out.insert(std::mem::take(ident));
        }
        ident.clear();
    };
    for ch in code.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            flush(&mut ident, &mut out);
            quote = Some(ch);
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            ident.push(ch);
        } else {
            flush(&mut ident, &mut out);
        }
    }
    flush(&mut ident, &mut out);
    out
}

const HEADER: &str = "// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。\n\
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。\n";

/// 类型名 → 所在模块文件。
fn owners(mods: &[Module]) -> BTreeMap<String, &'static str> {
    let mut map = BTreeMap::new();
    for m in mods {
        for e in &m.types {
            let prev = map.insert(e.name.to_string(), m.file);
            assert!(prev.is_none(), "{} 在两个模块里导出", e.name);
        }
    }
    map
}

fn render_module(m: &Module, owner: &BTreeMap<String, &'static str>) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    let _ = writeln!(out, "// {}", m.title);
    out.push('\n');
    let mut imports: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for e in &m.types {
        let mut names: BTreeSet<String> = e.deps.iter().cloned().collect();
        names.extend(referenced_names(&render_decl(&e.decl)));
        for dep in names {
            if dep == e.name {
                continue;
            }
            let Some(file) = owner.get(&dep) else {
                // 缺导出由 every_dependency_is_exported 报；不认识的标识符（关键字 / 字段名）直接跳过
                continue;
            };
            if *file != m.file {
                imports.entry(*file).or_default().insert(dep);
            }
        }
    }
    if !imports.is_empty() {
        for (file, names) in &imports {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let _ = writeln!(
                out,
                "import type {{ {} }} from './{}.js';",
                names.join(", "),
                file.trim_end_matches(".ts")
            );
        }
        out.push('\n');
    }
    let body: Vec<String> = m
        .types
        .iter()
        .map(|e| format!("export {}", render_decl(&e.decl)))
        .collect();
    out.push_str(&body.join("\n\n"));
    out.push('\n');
    out
}

fn render_index(mods: &[Module]) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push_str("// 汇总出口：渲染层与 src/shared 一律从这里 import 契约类型。\n\n");
    let mut files: Vec<&str> = mods.iter().map(|m| m.file).collect();
    files.sort_unstable();
    for file in files {
        let _ = writeln!(
            out,
            "export type * from './{}.js';",
            file.trim_end_matches(".ts")
        );
    }
    out
}

/// C1-11：渲染层复刻的展示口径函数（`src/shared/matches.ts` / `cardId.ts` / `arena.ts`）的对拍向量。
///
/// 口径源是 Rust（`hm_data::matches::record`、`hm_core::card_id`、`hm_core::game_type`、
/// `hm_data::arena::season`）：这里用 Rust 实现把一组输入算成期望值，生成到
/// `src/shared/contract/vectors.ts`（运行期常量，不进 `index.ts` 的类型出口）；
/// `src/test/contractVectors.test.ts` 用同一组输入跑 TS 复刻逐条比对。任一侧改口径、另一侧没跟，
/// 不是这里的门禁红（Rust 变了没重新生成），就是那边的 TS 用例红（TS 变了）——此前两边只靠
/// 「TS 注释写着单源、Rust 注释写着照抄 TS」维持一致，没有任何测试把它们连起来。
fn render_vectors() -> String {
    use hm_core::card_id::{card_id_lookup_keys, is_the_coin, strip_set_prefix};
    use hm_core::game_type::is_battlegrounds_type;
    use hm_data::arena::season::{arena_high_wins_threshold, arena_run_format};
    use hm_data::clock::LocalTz;
    use hm_data::matches::record::{
        match_duration_bucket, match_month_key, match_opp_name_hits, match_rate_from_wl,
        match_wl_of,
    };
    use serde_json::{json, Value};

    let rate: Vec<Value> = [
        (0, 0),
        (3, 1),
        (1, 2),
        (2, 1),
        (1, 1),
        (5, 3),
        (1, 6),
        (7, 2),
        (2, 5),
    ]
    .into_iter()
    .map(|(w, l)| json!([w, l, match_rate_from_wl(w, l)]))
    .collect();
    let wl_inputs: [&[&str]; 4] = [
        &[],
        &["WON", "LOST", "TIED", "WON"],
        &["LOST", "LOST", "WON"],
        &["WON", "UNKNOWN"],
    ];
    let wl: Vec<Value> = wl_inputs
        .iter()
        .map(|results| {
            let o = match_wl_of(results);
            json!({
                "results": results,
                "out": {
                    "w": o.w,
                    "l": o.l,
                    "tied": o.tied,
                    "decided": o.decided,
                    "total": o.total,
                    "rate": o.rate,
                },
            })
        })
        .collect();
    let duration: Vec<Value> = [0, 299, 300, 900, 901, 3600]
        .into_iter()
        .map(|sec| json!([sec, match_duration_bucket(sec)]))
        .collect();
    // 各月 15 日 12:00 UTC：任何时区下都落在同一个自然月（TS 用本地时区算）
    let month: Vec<Value> = [
        945_259_200_000_i64,
        1_700_049_600_000,
        1_705_320_000_000,
        1_789_473_600_000,
    ]
    .into_iter()
    .map(|ts| json!([ts, match_month_key(ts, LocalTz::Fixed(0))]))
    .collect();
    let opp: Vec<Value> = [
        (Some("Foo#1234"), "foo"),
        (Some("Foo#1234"), "1234"),
        (Some("Foo#1234"), "bar"),
        (Some("Foo#1234"), "  FOO#12  "),
        (None, "x"),
        (None, ""),
        (Some("Bar"), "   "),
    ]
    .into_iter()
    .map(|(name, q)| json!([name, q, match_opp_name_hits(name, q)]))
    .collect();
    let bg: Vec<Value> = [
        Some("GT_BATTLEGROUNDS"),
        Some("GT_BATTLEGROUNDS_DUO_FRIENDLY"),
        Some("GT_RANKED"),
        Some(""),
        None,
    ]
    .into_iter()
    .map(|gt| json!([gt, is_battlegrounds_type(gt)]))
    .collect();
    let ids = [
        "CORE_CS2_029",
        "VAN_EX1_001",
        "core_EX1_002",
        "CS2_029",
        "CORE",
        "",
    ];
    let strip: Vec<Value> = ids
        .into_iter()
        .map(|id| json!([id, strip_set_prefix(id)]))
        .collect();
    let lookup: Vec<Value> = ids
        .into_iter()
        .map(|id| json!([id, card_id_lookup_keys(id)]))
        .collect();
    let coin: Vec<Value> = [
        "GAME_005",
        "CORE_GAME_005",
        "REV_COIN2",
        "TLC_COIN1",
        "JAIL_EVENT_COIN",
        "GAME_005e",
        "CS2_029",
        "",
    ]
    .into_iter()
    .map(|id| json!([id, is_the_coin(id)]))
    .collect();
    let format: Vec<Value> = [
        (None, 3, 1),
        (None, 5, 2),
        (None, 6, 0),
        (None, 2, 3),
        (Some(ArenaMode::Normal), 7, 0),
        (Some(ArenaMode::Underground), 1, 1),
    ]
    .into_iter()
    .map(|(mode, wins, losses)| json!([mode, wins, losses, arena_run_format(mode, wins, losses)]))
    .collect();
    let threshold: Vec<Value> = [ArenaMode::Normal, ArenaMode::Underground]
        .into_iter()
        .map(|mode| json!([mode, arena_high_wins_threshold(mode)]))
        .collect();
    let vectors = json!({
        "matchRateFromWl": rate,
        "matchWlOf": wl,
        "matchDurationBucket": duration,
        "matchMonthKey": month,
        "matchOppNameHits": opp,
        "isBattlegroundsType": bg,
        "stripSetPrefix": strip,
        "cardIdLookupKeys": lookup,
        "isTheCoin": coin,
        "arenaRunFormat": format,
        "arenaHighWinsThreshold": threshold,
    });
    let mut out = String::new();
    out.push_str(HEADER);
    out.push_str(
        "// 展示口径对拍向量（C1-11）：Rust 实现算出的期望值；src/test/contractVectors.test.ts 用同一组输入跑 TS 复刻逐条比对。\n\n",
    );
    let _ = writeln!(
        out,
        "export const CONTRACT_VECTORS = {};",
        serde_json::to_string_pretty(&vectors).expect("序列化对拍向量")
    );
    out
}

/// 全部生成物：文件名 → 内容。
fn render_all() -> BTreeMap<String, String> {
    let mods = modules();
    let owner = owners(&mods);
    let mut files = BTreeMap::new();
    for m in &mods {
        files.insert(m.file.to_string(), render_module(m, &owner));
    }
    files.insert("index.ts".to_string(), render_index(&mods));
    files.insert("vectors.ts".to_string(), render_vectors());
    files
}

fn bless_requested() -> bool {
    matches!(std::env::var(BLESS_ENV).as_deref(), Ok("1" | "true"))
}

/// 生成物目录里现有的 `.ts` 文件名。
fn existing_files(dir: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return BTreeSet::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| n.ends_with(".ts"))
        .collect()
}

/// 门禁：仓库里的生成物必须等于从 Rust 类型重新渲染的结果（`HM_TS_BLESS=1` 时改为写回）。
#[test]
fn generated_contract_is_up_to_date() {
    let dir = repo_root().join(CONTRACT_DIR);
    let files = render_all();
    if bless_requested() {
        std::fs::create_dir_all(&dir).expect("创建生成物目录失败");
        for (name, content) in &files {
            std::fs::write(dir.join(name), content).expect("写生成物失败");
        }
        for stale in existing_files(&dir) {
            if !files.contains_key(&stale) {
                std::fs::remove_file(dir.join(&stale)).expect("删除过期生成物失败");
            }
        }
        return;
    }
    let mut problems = Vec::new();
    for (name, want) in &files {
        match std::fs::read_to_string(dir.join(name)) {
            // .gitattributes 已统一 LF；仍按 LF 比，免得 CRLF 检出误报
            Ok(have) if have.replace("\r\n", "\n") == *want => {}
            Ok(_) => problems.push(format!("{name}：与 Rust 类型重新渲染的结果不一致")),
            Err(e) => problems.push(format!("{name}：读不到（{e}）")),
        }
    }
    for extra in existing_files(&dir) {
        if !files.contains_key(&extra) {
            problems.push(format!("{extra}：不是生成物（生成目录里只许有生成的文件）"));
        }
    }
    assert!(
        problems.is_empty(),
        "{CONTRACT_DIR} 过期（{} 处）：\n{}\n改了 Rust 契约类型后执行 `{BLESS_ENV}=1 cargo test -p hm-app --test ts_contract` 重新生成并提交",
        problems.len(),
        problems.join("\n")
    );
}

/// 每个被引用的契约类型都得有人导出——否则生成物里是悬空的名字，前端编译才发现。
#[test]
fn every_dependency_is_exported() {
    let mods = modules();
    let owner = owners(&mods);
    let mut missing = BTreeSet::new();
    for m in &mods {
        for e in &m.types {
            for dep in &e.deps {
                if !owner.contains_key(dep) {
                    missing.insert(format!("{dep}（被 {} 引用）", e.name));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "这些类型被引用了却没在 modules() 里导出：\n{}",
        missing.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// 模块表里的名字就是 ts-rs 的名字（没有 `ts(rename)` 之类的偏差）。
#[test]
fn type_names_match_ts_rs_idents() {
    for m in modules() {
        for e in &m.types {
            assert_eq!(e.name, e.ident, "{} 的 ts-rs 名不同", e.name);
            assert!(
                e.decl.starts_with(&format!("type {} ", e.name)),
                "{} 的声明形状异常：{}",
                e.name,
                e.decl
            );
        }
    }
}

/// 渲染口径：`i64` 不得以 `bigint` 出现；映射类型全部改写成 `Record`。
#[test]
fn rendered_contract_has_no_bigint_or_optional_maps() {
    for (name, content) in render_all() {
        let code: String = content
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                !(t.starts_with("//") || t.starts_with('*') || t.starts_with("/*"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            replace_word(&code, "bigint", "\u{0}"),
            code,
            "{name} 里还有 bigint"
        );
        assert!(!code.contains("[key in "), "{name} 里还有未改写的映射类型");
    }
}

/// 可空字段按 Rust 的序列化口径出 `T | null`（D-1 之前手写 types.ts 的口径，一处不少）。
#[test]
fn nullable_fields_render_as_null_unions() {
    let files = render_all();
    let state = &files["state.ts"];
    for field in [
        "deck: DeckVM | null",
        "secrets: SecretVM | null",
        "grave: GraveVM | null",
        "board: BoardVM | null",
        "counters: CountersVM | null",
        "effects: EffectsVM | null",
        "discover: DiscoverVM | null",
        "session: SessionRecapVM | null",
        "bg: BgVM | null",
        "bgPool: BgPoolVM | null",
        "metaStats: Record<string, MetaStatEntry> | null",
        "metaStatsSources: Record<string, MetaStatSourceEntry> | null",
        "cloud: CloudVM | null",
    ] {
        assert!(state.contains(field), "state.ts 缺 `{field}`");
    }
    let cards = &files["cards.ts"];
    assert!(cards.contains("card: CardLiteVM | null"));
    assert!(cards.contains("dynamic?: DynamicRelatedVM | null"));
    // 品牌字段（O-12）随整型覆写带过去
    let settings = &files["settings.ts"];
    assert!(settings.contains("readonly __unit?: 'px'"));
    assert!(settings.contains("readonly __unit?: 'ratio'"));
    assert!(settings.contains("counterModes: Record<SpecialCounterId, CounterSideModes>"));
}

/// 手写 TS 不得再声明契约类型（「types.ts 只留渲染层私有类型」的落地口径：types.ts 已删，
/// 私有声明在 `src/renderer/src/types.d.ts`；那里不许再出现与生成物同名的 interface / type）。
#[test]
fn hand_written_ts_does_not_redeclare_contract_types() {
    let root = repo_root();
    assert!(
        !root.join("src/shared/types.ts").exists(),
        "src/shared/types.ts 已随 D-1 删除：契约类型从 src/shared/contract 生成"
    );
    let owner = owners(&modules());
    let private = std::fs::read_to_string(root.join("src/renderer/src/types.d.ts"))
        .expect("读 src/renderer/src/types.d.ts 失败");
    for line in private.lines() {
        let t = line.trim_start();
        for prefix in ["interface ", "type "] {
            let Some(rest) = t.strip_prefix(prefix) else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let aliased = rest.contains("import('../../shared/contract/index.js')");
            assert!(
                !owner.contains_key(&name) || aliased,
                "types.d.ts 手写了契约类型 {name}（应改为 import 生成物）：{line}"
            );
        }
    }
}

#[test]
fn render_helpers() {
    let names = referenced_names(
        "type A = { \n/**\n * 见 `CardVM`\n */\nb: B | \"CardVM\", c: Array<C1>, d: 'X' };",
    );
    assert!(names.contains("B") && names.contains("C1") && names.contains("A"));
    assert!(
        !names.contains("CardVM"),
        "注释与字符串里的名字不算引用：{names:?}"
    );
    assert!(!names.contains("X"));
    assert_eq!(
        replace_word("a: bigint, bigints: x", "bigint", "number"),
        "a: number, bigints: x"
    );
    assert_eq!(
        rewrite_mapped_types("m: { [key in string]?: Array<{ a: number, }> }, n: number"),
        "m: Record<string, Array<{ a: number, }>>, n: number"
    );
    assert_eq!(
        rewrite_mapped_types("{ [key in string]?: { [key in K]?: V } } | null"),
        "Record<string, Record<K, V>> | null"
    );
}
