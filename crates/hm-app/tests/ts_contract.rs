//! 契约守卫：把 hm-core 的契约类型用 ts-rs 导出成 `types.rs.ts` 对照件，
//! 再与 `src/shared/types.ts` 中**同名接口的字段集合**逐一比对（缺字段 / 多字段都红）。
//!
//! 规格 §2.1 最后一条。前端**暂不** import 生成物——它只是给人看的对照件与本测试的产物。
//!
//! 对照件写到 `CARGO_TARGET_TMPDIR/ts_contract/types.rs.ts`（C3-14）：此前写进源码树
//! `src/shared/generated/`，一条「只读」的测试会改动工作区，并行跑 `cargo test` 时几个进程还会
//! 用非原子 `fs::write` 抢写同一个文件。现在落在目标目录里，先写临时文件再改名。
//!
//! TS 侧的扫描是手写的括号深度扫描，不引 TypeScript 编译器：`src/shared/types.ts` 里
//! 只有 `export interface`（含 `extends`）与 `export type` 两种声明，够用了。

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hm_core::types::*;
use ts_rs::TS;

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
    name: &'static str,
    decl: String,
    /// 顶层字段名（对象类型才有；枚举为空）
    fields: BTreeSet<String>,
}

/// 从 ts-rs 的 `inline()` 里取顶层字段名。
///
/// `inline()` 对结构体产出 `{ cardId: string, dbfId?: number, … }`，字段值里的引用
/// 类型是**名字**（`CardVM` / `Array<CardVM>`），不会再展开成嵌套字面量；因此只要按
/// `{}[]()<>` 的深度扫描、在深度 1 处按 `,` 切分即可。
fn top_level_fields(inline: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let inline = strip_comments(inline);
    let trimmed = inline.trim();
    if !trimmed.starts_with('{') {
        // 枚举 / 字面量联合：没有字段集合可比
        return out;
    }
    // 只按 `{} [] ()` 计深度，**不**管 `<>`：ts-rs 产出的泛型只有 `Array<T>` 这种
    // 单参形式，里面没有逗号；而把 `>` 当闭合符会被 `=>`、`A | B > C` 一类写法带崩。
    let mut depth = 0usize;
    let mut segment = String::new();
    let mut segments = Vec::new();
    for ch in trimmed.chars() {
        match ch {
            '{' | '[' | '(' => {
                depth += 1;
                if depth > 1 {
                    segment.push(ch);
                }
            }
            '}' | ']' | ')' => {
                depth = depth.saturating_sub(1);
                if depth >= 1 {
                    segment.push(ch);
                } else {
                    segments.push(std::mem::take(&mut segment));
                }
            }
            ',' if depth == 1 => segments.push(std::mem::take(&mut segment)),
            _ => segment.push(ch),
        }
    }
    segments.push(segment);
    for seg in segments {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        let Some((key, _)) = seg.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_end_matches('?').trim().trim_matches('"');
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        out.insert(key.to_string());
    }
    out
}

macro_rules! exported {
    ($($t:ty),+ $(,)?) => {
        vec![$(Exported {
            // 类型名直接用 Rust 侧的标识符：契约要求两边同名，名字对不上时
            // 下面的「TS 有这个接口、Rust 没有」会把它报出来。
            name: stringify!($t),
            decl: <$t as TS>::decl(),
            fields: top_level_fields(&<$t as TS>::inline()),
        }),+]
    };
}

fn exported_types() -> Vec<Exported> {
    exported![
        // ── src/shared/types.ts 里的 74 个 export interface（含 WP-4E 的 7 个） ──
        AppSettings,
        AppState,
        ArenaOfferCard,
        ArenaOfferVM,
        ArenaSeasonModeVM,
        BgBoardCardVM,
        BgBoardSnapVM,
        BgDuoBoardVM,
        BgHeroPickVM,
        BgHeroVM,
        BgMinionTraits,
        BgPoolVM,
        BgSimResultVM,
        BgSimSampleStepVM,
        BgSimSampleVM,
        BgVM,
        BoardMinionVM,
        BoardVM,
        CardDetailVM,
        CardLiteVM,
        CardVM,
        CardsDbVM,
        CountersVM,
        CreatedCardVM,
        DeckAnalysis,
        DeckKnownCardVM,
        DeckVM,
        DipRect,
        DiscoverCardVM,
        DiscoverVM,
        DynamicRelatedVM,
        EffectVM,
        EffectsVM,
        GameVM,
        GraveCardVM,
        GravePoolBadgeVM,
        GravePoolCardVM,
        GravePoolsVM,
        GraveVM,
        HsVM,
        HsWindowVM,
        MatchBgCombat,
        MatchBgCombatMinion,
        MatchPlayedCard,
        MatchRecord,
        MatchSummary,
        MatchSummaryBucket,
        MatchTimelinePlay,
        OppCardVM,
        OppHandCardVM,
        OppSummonedVM,
        OppVM,
        OverlayPixelPos,
        OverlayPos,
        OverlayRatioPos,
        OverlaySize,
        OwnHandCardVM,
        PossibleCardVM,
        RankDetail,
        RankMedal,
        SavedDeck,
        SecretCardVM,
        SecretVM,
        SessionRecapVM,
        SideboardGroupVM,
        SimMinion,
        StoreIssue,
        // WP-4E / F1-10：回放与环境卡组（两条 IPC 的返回体）
        MatchReplayVM,
        MetaDeckVM,
        MetaDecksVM,
        ReplayBgVM,
        ReplayCardVM,
        ReplaySideVM,
        ReplayTurnVM,
        // ── 由 TS 内联对象 / 交叉类型提升而来的具名结构体（TS 侧没有同名接口） ──
        ArenaDeckEntry,
        ArenaDeckFrameStat,
        ArenaPick,
        ArenaRun,
        ArenaSeasonVM,
        BgCardRefVM,
        BgDuoBoardsVM,
        BgHpCurvePointVM,
        BgOppMmrVM,
        BgPoolMinionVM,
        BgPoolTierVM,
        BgSimContextVM,
        BgSimTiersVM,
        BgTierUpVM,
        CardBuffVM,
        CardsDbFirestone,
        CardsDbRelatedError,
        CatchupVM,
        CloudArchetypeStat,
        CloudArenaClassRow,
        CloudArenaClassesVM,
        CloudConstructedVM,
        CloudVM,
        CounterSideModes,
        DeckAnalysisRarity,
        DeckAnalysisSideboard,
        DeckAnalysisTypes,
        DeckRecord,
        DeckRunes,
        DynamicRelatedBranchVM,
        ExtraWinBounds,
        MatchSummaryBg,
        MatchSummaryBgHero,
        MatchSummaryFacets,
        MemReaderVM,
        MetaStatEntry,
        MetaStatSourceEntry,
        OppArchetypeVM,
        OppGuessCardVM,
        OppHistoryVM,
        LoopHealthEntryVM,
        LoopHealthVM,
        PendingMatchWritesVM,
        SpellSchoolCountVM,
        StreakVM,
        // ── 字面量联合 ──
        AffectKind,
        ArenaMode,
        ArenaOfferSource,
        ArenaStatContext,
        ArenaStatsMode,
        ArenaTimeSlice,
        ArenaWrKind,
        BgMmrSlice,
        BgPoolRemainingDoubt,
        BgSimEngine,
        BgSimOutcome,
        BgSimUnknownInput,
        BgSimUnsupportedReason,
        BgTimeSlice,
        CardsDbSource,
        CardsDbStatus,
        CatchupPhase,
        CloudSource,
        CoinPlay,
        ConstructedRankSlice,
        ConstructedTimeSlice,
        CounterVis,
        DamageRangeKind,
        DeckKnownSource,
        DeckPosition,
        DeckPositionNamed,
        DeckSource,
        DynamicRelatedKind,
        EffectKind,
        GraveKind,
        HsWindowMode,
        Lang,
        MatchSide,
        MatchSummaryScope,
        MetaStatSource,
        OppHandOrigin,
        OracleKind,
        OverlayPixelPosKey,
        OverlayRatioPosKey,
        PoolSource,
        ProxyMode,
        SkinBase,
        SkinBgFit,
        SkinBgMode,
        SkinClassScheme,
        SkinSemanticScheme,
        SpecialCounterId,
        StoreIssueKind,
        StoreKind,
        StreakResult,
        TrackedMechanic,
        UiMode,
        UnsupportedMode,
    ]
}

/// `src/shared/types.ts` 里的一个 `export interface`。
#[derive(Debug, Default)]
struct TsInterface {
    extends: Vec<String>,
    own_fields: BTreeSet<String>,
}

/// 扫描 `src/shared/types.ts`，取每个 `export interface` 的**顶层**字段名与 extends 链。
fn scan_ts_interfaces(src: &str) -> std::collections::BTreeMap<String, TsInterface> {
    let mut out = std::collections::BTreeMap::new();
    let src = strip_comments(src);
    let bytes: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest: String = bytes[i..].iter().take(200).collect();
        let Some(pos) = rest.find("export interface ") else {
            // 当前窗口没有，向前推进一段（窗口有重叠，不会漏）
            i += 150.min(bytes.len() - i).max(1);
            continue;
        };
        let head_start = i + pos + "export interface ".len();
        // 头部：`Name extends A, B {`
        let mut j = head_start;
        while j < bytes.len() && bytes[j] != '{' {
            j += 1;
        }
        let head: String = bytes[head_start..j].iter().collect();
        let (name, extends) = match head.split_once(" extends ") {
            Some((n, e)) => (
                n.trim().to_string(),
                e.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            ),
            None => (head.trim().to_string(), Vec::new()),
        };
        // 体：从 `{` 到配对的 `}`
        let body_start = j + 1;
        let mut depth = 1usize;
        let mut k = body_start;
        while k < bytes.len() && depth > 0 {
            match bytes[k] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth > 0 {
                k += 1;
            }
        }
        let body: String = bytes[body_start..k].iter().collect();
        out.insert(
            name,
            TsInterface {
                extends,
                own_fields: ts_top_level_fields(&body),
            },
        );
        i = k + 1;
    }
    out
}

/// 去掉 `//` 行注释与 `/* */` 块注释（本文件里没有含 `//` 的字符串字面量）。
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// 接口体里的顶层字段名（跳过嵌套对象 / 数组 / 泛型参数里的键）。
fn ts_top_level_fields(body: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut depth = 0usize;
    let mut line = String::new();
    for ch in body.chars() {
        match ch {
            '{' | '[' | '(' | '<' => {
                depth += 1;
                line.push(ch);
            }
            '}' | ']' | ')' | '>' => {
                depth = depth.saturating_sub(1);
                line.push(ch);
            }
            ';' | '\n' if depth == 0 => {
                if let Some(name) = ts_field_name(&line) {
                    out.insert(name);
                }
                line.clear();
            }
            _ => line.push(ch),
        }
    }
    if let Some(name) = ts_field_name(&line) {
        out.insert(name);
    }
    out
}

fn ts_field_name(line: &str) -> Option<String> {
    let line = line.trim();
    let (key, _) = line.split_once(':')?;
    let key = key.trim().trim_start_matches("readonly ").trim();
    let key = key
        .trim_end_matches('?')
        .trim()
        .trim_matches('\'')
        .trim_matches('"');
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(key.to_string())
}

/// TS `extends` 在 JSON 上就是字段平铺：把父接口的字段并进来。
fn ts_all_fields(
    name: &str,
    map: &std::collections::BTreeMap<String, TsInterface>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(iface) = map.get(name) else {
        return out;
    };
    out.extend(iface.own_fields.iter().cloned());
    for parent in &iface.extends {
        out.extend(ts_all_fields(parent, map));
    }
    out
}

/// 只在 TS 里存在的编译期品牌字段（O-12）：`__unit` 永远不会被 `JSON.stringify` 写出来，
/// Rust 侧用两个互不兼容的结构体表达同一件事，因此不翻译。
fn is_ts_only_brand(field: &str) -> bool {
    field.starts_with("__")
}

#[test]
fn export_and_compare_with_types_ts() {
    let root = repo_root();
    let exports = exported_types();

    // ── 1. 写出导出物 ──
    let mut file = String::new();
    file.push_str(
        "/* eslint-disable */\n\
         /**\n\
         \x20* 由 `cargo test -p hm-app --test ts_contract` 从 crates/hm-core/src/types.rs 自动生成。\n\
         \x20* 不要手改；前端**暂不** import 本文件，它是 Rust ↔ TS 契约的对照件。\n\
         \x20* 契约本体仍是 src/shared/types.ts（规格 §2.1）。\n\
         \x20*\n\
         \x20* 两处已知的渲染差异（不影响字段集合比对，本文件只是对照件）：\n\
         \x20*  1. Rust 的 i64 被 ts-rs 渲染成 bigint，这里统一改写回 number；\n\
         \x20*  2. 所有 Option 字段都按 `f?: T` 导出，因此 AppState / CardDetailVM 里\n\
         \x20*     TS 写作 `X | null` 的那几项在这里显示为可选。\n\
         \x20*/\n\n",
    );
    for e in &exports {
        // ts-rs 把 i64/u64 渲染成 `bigint`，而契约里那些是普通 JSON 整数（TS 侧写
        // `number`）。这里只做这一处文字替换，让对照件读起来与 types.ts 同构。
        let _ = writeln!(file, "export {}\n", e.decl.replace("bigint", "number"));
    }
    // 对照件落在目标目录（C3-14）：不改源码树；临时文件 + rename，并行测试进程不会读到半份
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ts_contract");
    std::fs::create_dir_all(&out_dir).expect("创建对照件目录失败");
    let tmp = out_dir.join(format!("types.rs.ts.{}.tmp", std::process::id()));
    std::fs::write(&tmp, &file).expect("写导出物失败");
    std::fs::rename(&tmp, out_dir.join("types.rs.ts")).expect("改名导出物失败");

    // ── 2. 扫描 TS 契约 ──
    let ts_src = std::fs::read_to_string(root.join("src").join("shared").join("types.ts"))
        .expect("读 src/shared/types.ts 失败");
    let ifaces = scan_ts_interfaces(&ts_src);
    assert!(
        ifaces.len() >= 60,
        "只扫到 {} 个 interface，扫描器大概率坏了",
        ifaces.len()
    );

    // ── 3. 逐名比对 ──
    let mut problems: Vec<String> = Vec::new();
    let exported_names: BTreeSet<&str> = exports.iter().map(|e| e.name).collect();

    for name in ifaces.keys() {
        if !exported_names.contains(name.as_str()) {
            problems.push(format!(
                "{name}: src/shared/types.ts 有这个接口，hm-core::types 没有对应类型"
            ));
        }
    }

    for e in &exports {
        let Some(_) = ifaces.get(e.name) else {
            continue;
        };
        let ts_fields: BTreeSet<String> = ts_all_fields(e.name, &ifaces)
            .into_iter()
            .filter(|f| !is_ts_only_brand(f))
            .collect();
        if ts_fields.is_empty() {
            continue;
        }
        for f in ts_fields.difference(&e.fields) {
            problems.push(format!("{}.{f}: TS 有、Rust 缺", e.name));
        }
        for f in e.fields.difference(&ts_fields) {
            problems.push(format!("{}.{f}: Rust 有、TS 没有", e.name));
        }
    }

    assert!(
        problems.is_empty(),
        "契约字段集合不一致（{} 处）：\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// 扫描器自检：TS 侧的 `extends` 必须被正确展开，否则上面那条比对会假绿。
#[test]
fn ts_scanner_resolves_extends() {
    let root = repo_root();
    let ts_src = std::fs::read_to_string(root.join("src").join("shared").join("types.ts"))
        .expect("读 types.ts 失败");
    let ifaces = scan_ts_interfaces(&ts_src);

    // DeckKnownCardVM extends CardLiteVM
    let fields = ts_all_fields("DeckKnownCardVM", &ifaces);
    assert!(fields.contains("source"), "自有字段");
    assert!(
        fields.contains("cardId"),
        "父接口 CardLiteVM 的字段必须并进来"
    );
    assert!(fields.contains("mechanics"));

    // MatchSummary extends MatchSummaryBucket
    let fields = ts_all_fields("MatchSummary", &ifaces);
    assert!(fields.contains("total") && fields.contains("byClass"));

    // 嵌套对象字面量里的键不得被当成顶层字段
    let fields = ts_all_fields("DeckVM", &ifaces);
    assert!(fields.contains("runes"));
    assert!(
        !fields.contains("blood"),
        "runes 内部的 blood 不是 DeckVM 的顶层字段"
    );
    assert!(
        !fields.contains("w"),
        "record 内部的 w 不是 DeckVM 的顶层字段"
    );
}
