//! 构筑 VM 金标对拍：`fixtures/golden/power/<case>/` → [`hm_core::tracker::Tracker`]。
//!
//! # 全集严格比对（无掩码）
//!
//! 早期规则表与战棋还是 `NoRules` / `NoBg` 空实现，依赖它们的 VM 字段
//! （`bg` / `bgPool` / `secrets.candidates` / 86 个 `*Synergy` / 54 组计数 /
//! 战棋局的 `opp`）当时从比对中剔除，掩码外 413/413。三条接缝接上之后
//! **掩码全部撤除**：`game` / `deck` / `opp` / `secrets` / `grave` / `board` /
//! `counters` / `effects` / `discover` / `bg` / `bgPool` 十一个键逐字段相等，
//! 目标 421/421。WASM 批 4（O-03）起再加第十三个键 `counterBadges`（第十二个是 `overlay`）：悬浮层计数徽章
//! （`hm_core::counters::badges`，设置口径见 [`golden_badge_settings`]），首次由 bless 写入。第十四个键 `oppPanel`
//! （WASM 批 4 O-02，对手面板，口径见 [`golden_opp_panel`]）同样首次由 bless 写入。
//!
//! 接上的是真实现，不是对拍胶水：
//!
//! | 依赖 | 本测试注入的 |
//! | --- | --- |
//! | 规则表 | [`RuleSet::load`] 读仓库 `data/rules`（`impl RulesProvider for RuleSet`） |
//! | 战棋 | [`hm_core::bg::BgOps`]（`impl BgOps for BgOps`，见 `tracker::bg_impl`） |
//! | 解析器 | [`PowerLogParser`]：`input.log` 的行现场解析成事件，不读 `events.jsonl` |
//! | Decks.log | [`DecksLogParser`]（`impl DecksSource for DecksLogParser`） |
//! | 卡组码 | [`HmDeckstring`]（`impl DeckstringCodec`，包着 `hm_core::deckstring`） |
//! | `power.reset()` | [`Tracker::with_power_reset`] 钩回同一个解析器 |
//!
//! # 两个曾经「无法复现输入」的桶都已消失
//!
//! 1. **分块归属**（曾 7 个 case）。`meta.chunks` 按**行数**切批，而早期的
//!    tracker 只能吃事件流（行 → 事件不是一对一），混批 case 还原不出切点，只好整串喂。
//!    现在按 `chunks[].lines` 切 `input.log`、逐批过解析器再喂 tracker，批次标志
//!    （`catchup` / `catchupFinal`）与导出时逐批一致——顺带把「解析器 + 追踪器」端到端接了起来。
//! 2. **输入未完整导出**（曾 1 个：`real-arena-underground-2026-09-10`）。该 case 还喂了
//!    Decks.log 与 Arena.log；金标其实一直有这两份文件，只是 `meta` 没登记、重放器没喂。
//!    导出器现在写 `meta.inputs`，本测试按它逐份喂。**Arena.log 不进 Tracker**：
//!    导出器那边它喂的是 `ArenaStore`（hm-data），与构筑 VM 无关，
//!    对应的对拍在 `tests/arena.rs`。
//!
//! # `bg` 不再有 `sim*` 字段
//!
//! 战斗模拟不移植（用户定案，见 `hm_core::bg` 模块文档）。此前 `BgVM` 带着恒缺省的 `sim*` 结果字段与恒为
//! `"unsupported"` 的 `simUnsupportedReason`，比对时两侧一起剔除、bless 时保留金标原值；
//! D-5（2026-09-23）把这些字段从契约里删掉、金标同步 bless 掉，本文件不再有任何 `sim*` 特判，
//! `bg` 与其余十个键一样整棵比对。
//!
//! # 第十二个键 `overlay`（WASM 批 4 O-00）
//!
//! 悬浮层阶段机 `AppState.overlay`（`hm_core::overlay_vm`）在生产里由帧装配叠上，另读 `hs` 与设置；
//! 金标按「`hs` 缺省 + 出厂设置 + 不在选秀」从本 case 的 `game` / `deck` / `opp` / `bg` 现算
//! （[`golden_overlay`]），锁住场景 / 本局标识 / 阶段标记 / 面板显隐 / 自动展开随对局态的走向。
//! 新增这个键时整批 bless 一次（只增子树，其余十一个键零变化）。
//!
//! # 第十五个键 `deckPanel` 与 `deck` / `opp` 的逐行口径（WASM 批 4 O-01）
//!
//! 构筑·卡组面板的宿主口径（`hm_core::deck_panel::attach_deck_panel`）在生产里由帧装配叠上，另读设置与 meta / 云统计
//! 分片；金标按「出厂设置 + 无 meta + `hs` 缺省 + 无今日会话」叠（[`golden_deck_panel_settings`]）：`deck.cards[]` 的
//! 概率 / 联动 / 灰显、`deck.linkKeys` / `oddsColumn`、牌库顶底已知牌与手牌的标签、`opp.deck[]` 的概率 / 灰显、
//! `opp.guess[].probPct`、`opp.deckKnown[]` 的标签，以及面板级的告警行与思考胶囊。新增时整批 bless 一次（只增）。
//!
//! # 第十六个键 `bgPanel`（WASM 批 5 O-05）
//!
//! 战棋面板 `AppState.bgPanel`（`hm_core::bg::panel`）在生产里由帧装配叠上，另读设置、今日会话与宿主内存里的本局置顶；
//! 金标按「出厂设置 + 没有今日会话 + 本局置顶为空」从本 case 的 `bg` / `bgPool` / `game` 现算（[`golden_bg_panel`]），
//! 锁住环境区 / 英雄行 / 候选 / 上次战斗 / 随从池派生随真实战棋局的走向；非战棋 case 为 `null`。新增这个键时整批 bless
//! 一次（只增子树，其余十五个键零变化）。
//!
//! # `HM_GOLDEN_BLESS=1`：契约加字段时重写金标
//!
//! TS 导出器归档后，金标不再是「另一份实现的产出」，而是 **Rust 自己的回归快照**。
//! 于是 `DeckVM.hand` 这类新增字段没有第二个实现可以重跑——只能把当前 Rust 产出
//! 写回 `vm.json`。开关是环境变量，不设时行为一字不变：
//!
//! ```text
//! HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm -j2   # 重写
//! node scripts/golden-diff-check.mjs deck.hand                      # 核对 diff
//! cargo test -p hm-golden --test tracker_vm -j2                     # 重写后必须全绿
//! ```
//!
//! 写回用 [`hm_golden::canonical_json_file`]（键按 UTF-16 码元序、`-0` → `0`、
//! 整数不写小数尾、末尾一个换行），与当初 TS 导出器的 `canonicalJson.ts` 逐字节同口径；
//! 否则整棵树会因为排版差异而"全变"，diff 核对也就失去意义。
//!
//! **bless 不是门禁的一部分**：它跳过比对，把结果写进工作区，由人看 `git diff`
//! 与核对脚本的结论决定收不收。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::deck_panel::{attach_deck_panel, DeckPanelSettings, MetaTables};
use hm_core::log::decks::DecksLogParser;
use hm_core::log::power::PowerLogParser;
use hm_core::log::time::LocalOffset;
use hm_core::rules::RuleSet;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{AppState, MatchRecord};
use hm_golden::cards_fixture::FixtureCardsDb;
use hm_golden::split_log;
use serde_json::{json, Value};

/// 重写金标的开关（`HM_GOLDEN_BLESS=1`）。
///
/// TS 导出器（`archive/electron-ts` 的 `goldenDomains.ts`，已随主进程归档）归档后金标就只剩 **Rust 的回归快照**：
/// 契约加字段时没有第二个实现可以重跑，只能把当前 Rust 产出写回去。
/// 因此 bless 是**有意为之的一次性动作**，必须人工核对 diff（见
/// `scripts/golden-diff-check.mjs`），不在 CI 里跑。
fn bless_requested() -> bool {
    matches!(
        std::env::var("HM_GOLDEN_BLESS").as_deref(),
        Ok("1" | "true")
    )
}

/// power case 数；扫描面塌了要红（§9.1：零匹配不算通过）。导出时 421，B3-18 加 6 个真实战棋 case、
/// 退役 89 + 2 个合成战棋 case（见 fixtures/golden/README.md）。
const EXPECTED_CASES: usize = 336;

/// 一个 case 的元信息（`meta.json` 里本测试用到的那些键）。
#[derive(Debug)]
struct CaseMeta {
    cards_db: String,
    now_ms: i64,
    has_vm: bool,
    chunks: Vec<Chunk>,
    /// `meta.inputs`：该 case 喂过的输入文件（缺省 = 只有 `input.log`）。
    inputs: Vec<String>,
    /// `meta.records`：同时对拍 `on_match` 投出的战绩（`records.json`，B3-18 真实战棋局）。
    records: bool,
}

#[derive(Debug, Clone, Copy)]
struct Chunk {
    lines: usize,
    catchup: bool,
    catchup_final: bool,
}

fn read_meta(dir: &Path) -> CaseMeta {
    let raw = std::fs::read_to_string(dir.join("meta.json")).expect("读 meta.json");
    let v: Value = serde_json::from_str(&raw).expect("解析 meta.json");
    CaseMeta {
        cards_db: v["cardsDb"].as_str().unwrap_or("snapshot").to_string(),
        now_ms: v["nowMs"].as_i64().unwrap_or(0),
        has_vm: v["hasVm"].as_bool().unwrap_or(true),
        chunks: v["chunks"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| Chunk {
                        lines: usize::try_from(c["lines"].as_u64().unwrap_or(0)).unwrap_or(0),
                        catchup: c["catchup"].as_bool().unwrap_or(false),
                        catchup_final: c["catchupFinal"].as_bool().unwrap_or(true),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        inputs: v["inputs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["input.log".to_string()]),
        records: v["records"].as_bool().unwrap_or(false),
    }
}

/// 计数徽章金标的设置口径（`counterBadges`，WASM 批 4 O-03）：计数器模块开、模式表全 auto、未锁定穿透——
/// 锁住的是各条 Auto 口径与数值文案（Always / Never 只是覆盖层，由 `hm_core::counters::badges` 的单测锁）。
fn golden_badge_settings() -> BadgeSettings {
    BadgeSettings {
        show_counters: true,
        ..BadgeSettings::default()
    }
}

/// 卡组面板金标的设置口径（`deckPanel` 与 `deck` / `opp` 的逐行口径，WASM 批 4 O-01）：出厂值（契约
/// `AppSettings::default()`）——概率列开、抽光的牌灰显留位、今日会话与思考时间开（金标没有今日会话，胶囊恒缺省）。
fn golden_deck_panel_settings() -> DeckPanelSettings {
    let d = hm_core::types::AppSettings::default();
    DeckPanelSettings {
        draw_odds: d.overlay_draw_odds,
        show_drawn: d.overlay_show_drawn,
        show_session: d.show_session,
        show_timer: d.show_timer,
    }
}

/// 仓库内规则表，全部 case 共用一份（`RuleSet` 只读）。
fn rule_set() -> &'static Arc<RuleSet> {
    static CELL: OnceLock<Arc<RuleSet>> = OnceLock::new();
    CELL.get_or_init(|| {
        let dir = hm_golden::repo_root().join("data").join("rules");
        let rules = RuleSet::load(&dir);
        assert!(
            rules.rule_data_issues().is_empty(),
            "仓库规则表载入有问题，对拍会连带失真：{:?}",
            rules.rule_data_issues()
        );
        Arc::new(rules)
    })
}

/// zhCN 快照只建一次（36022 张；109 个 snapshot case 各建一份要几秒）。
fn snapshot_db() -> Arc<FixtureCardsDb> {
    static CELL: OnceLock<Arc<FixtureCardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        let path = hm_golden::replay_snapshot();
        let db = FixtureCardsDb::from_snapshot(&path)
            .expect("读 zhCN 快照")
            .with_rules(Arc::clone(rule_set()));
        Arc::new(db)
    })
    .clone()
}

/// 跑一个 case，返回它的 VM 快照与战绩（金标口径：UTC、墙钟 = `meta.nowMs`）。
fn run_case(dir: &Path, meta: &CaseMeta) -> Result<(Value, Vec<MatchRecord>), String> {
    run_case_with(dir, meta, LocalOffset::utc(), meta.now_ms, None)
        .map(|(vm, recs)| (vm, recs.into_iter().map(|(r, _)| r).collect()))
}

/// 战绩快照（`records.json`）：`on_match` 投出的全部战绩，按投出顺序。
fn records_value(records: &[MatchRecord]) -> Value {
    Value::Array(
        records
            .iter()
            .map(|r| serde_json::to_value(r).expect("序列化战绩"))
            .collect(),
    )
}

/// 时区变体注入的日志会话（A1-06 ②）：会话键 + `Power.log` mtime（= 追赶行的日期锚）。
///
/// 金标导出从不调 `resetSession`，`log_anchor` 恒 0：追赶批次的 ts 回落到「现在」，
/// Tracker 的追赶游标（CR-02 / A1-01 / B1-07 的换帧全在那里）在变体里整条空转。
#[derive(Debug, Clone)]
struct InjectedSession {
    key: String,
    mtime_ms: i64,
}

/// 同 [`run_case`]，但注入本地偏移与墙钟（可选再注入日志会话），并收集 `on_match` 投出的
/// 战绩与各自的 `catchup` 旗标（时区变体用）。
fn run_case_with(
    dir: &Path,
    meta: &CaseMeta,
    tz: LocalOffset,
    now_ms: i64,
    session: Option<InjectedSession>,
) -> Result<(Value, Vec<(MatchRecord, bool)>), String> {
    let rules = rule_set();
    let cards: Box<dyn hm_core::CardsDb> = match meta.cards_db.as_str() {
        "fake" => Box::new(
            FixtureCardsDb::from_seed_file(&dir.join("cards.json"))?.with_rules(Arc::clone(rules)),
        ),
        "snapshot" => Box::new(snapshot_db()),
        other => return Err(format!("未知 cardsDb 口径 {other}")),
    };

    // 解析器归调用方（= 这里的宿主），Tracker 只在 clearAfterGame 时通知它清空。
    let parser = Arc::new(Mutex::new(PowerLogParser::new()));
    let on_reset = Arc::clone(&parser);
    let records: Arc<Mutex<Vec<(MatchRecord, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&records);
    let mut tracker = Tracker::new(cards)
        .with_now(Box::new(move || now_ms))
        .with_rules(Box::new(rules.as_ref().clone()))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_decks(Box::new(DecksLogParser::new()))
        .with_deckstring(Box::new(HmDeckstring))
        .with_power_reset(Box::new(move || {
            if let Ok(mut p) = on_reset.lock() {
                p.reset();
            }
        }));
    tracker.local_offset = tz;
    tracker.on_match = Box::new(move |rec, catchup| {
        if let Ok(mut out) = sink.lock() {
            out.push((rec, catchup));
        }
    });
    if let Some(sess) = session {
        tracker.log_anchor = Box::new(move |_| sess.mtime_ms);
        tracker.reset_session(&sess.key);
    }

    // 额外输入：顺序即 meta.inputs 的顺序（导出器按同一顺序 feed）。
    for input in &meta.inputs {
        match input.as_str() {
            // Power 在下面按批次喂
            "input.log" => {}
            "decks.log" => {
                let text = hm_golden::read_case_text(dir, "decks.log")?;
                tracker.feed_decks(split_log(&text));
            }
            // 导出器把它喂给 ArenaStore（hm-data），不经 Tracker：构筑 VM 不受影响
            "arena.log" => {}
            other => return Err(format!("meta.inputs 里有未知输入 {other}")),
        }
    }

    let input = hm_golden::read_case_text(dir, "input.log")?;
    let lines = split_log(&input);
    let chunks: Vec<Chunk> = if meta.chunks.is_empty() {
        vec![Chunk {
            lines: lines.len(),
            catchup: false,
            catchup_final: true,
        }]
    } else {
        meta.chunks.clone()
    };
    let total: usize = chunks.iter().map(|c| c.lines).sum();
    if total != lines.len() {
        return Err(format!(
            "input.log 行数 {} 与 meta.chunks 合计 {total} 不符",
            lines.len()
        ));
    }

    let mut cursor = 0usize;
    for chunk in &chunks {
        let mut events = Vec::new();
        {
            let mut p = parser.lock().map_err(|_| "解析器锁中毒".to_string())?;
            for line in &lines[cursor..cursor + chunk.lines] {
                p.handle_line_into(line, &mut events);
            }
        }
        cursor += chunk.lines;
        // 锁必须在这之前释放：feed 过程里 clearAfterGame 会回调 power.reset()。
        tracker.feed_power_events(&events, chunk.catchup, chunk.catchup_final);
    }

    // 计数徽章（WASM 批 4，O-03）读的四个 VM 先取出来：徽章与 VM 快照用同一份
    let mut frame = AppState {
        game: tracker.game_vm(),
        deck: tracker.deck_vm(),
        opp: tracker.opp_vm(),
        counters: tracker.counters_vm(),
        ..AppState::default()
    };
    // 与宿主 `attach_counter_badges` 同口径：两侧「施放结果丢失」（H-40）、历史缺口（复审 H-152：重连 / 中途接入的
    // 末帧按事件累计的徽章不出）、tracker 说「不知道」的计数（复审 H-151：`TAG_SCRIPT_DATA_NUM_*` 观测作废）
    let unknown = tracker.unknown_counters();
    let badges = counter_badges(
        &BadgeInput::from_state(&frame, &golden_badge_settings())
            .with_spell_results_lost(
                tracker.spell_results_lost(true),
                tracker.spell_results_lost(false),
            )
            .with_history_gap(tracker.history_gap())
            .with_unknown(&unknown),
    );
    // 卡组面板（WASM 批 4 O-01）：逐行口径叠进 `deck` / `opp`，面板级 VM 进第十五个键
    attach_deck_panel(
        &mut frame,
        golden_deck_panel_settings(),
        &MetaTables::default(),
    );
    let mut vm = json!({
        "game": frame.game,
        "deck": frame.deck,
        "opp": frame.opp,
        "secrets": tracker.secrets_vm(),
        "grave": tracker.grave_vm(),
        "board": tracker.board_vm(),
        "counters": frame.counters,
        "effects": tracker.effects_vm(),
        "discover": tracker.discover_vm(),
        "bg": tracker.bg_vm(),
        "bgPool": tracker.bg_pool_vm(),
        "counterBadges": badges,
        "deckPanel": frame.deck_panel,
    });
    vm["overlay"] = golden_overlay(&vm)?;
    vm["oppPanel"] = golden_opp_panel(&vm)?;
    vm["bgPanel"] = golden_bg_panel(&vm)?;
    drop(tracker);
    let records = std::mem::take(&mut *records.lock().map_err(|_| "战绩锁中毒".to_string())?);
    Ok((vm, records))
}

/// `AppState.overlay`（WASM 批 4 O-00 的悬浮层阶段机）的金标口径：宿主帧装配里它另有 `hs` 与设置两路输入，
/// 金标只锁对局态这一路——`hs` 取缺省（无场景、无三选一）、设置取出厂值（契约 `AppSettings::default()`，
/// 与 hm-app `overlay_flags_follow_factory_settings` 同口径）、不在选秀。点击穿透锁定例外，钉为关：锁定时
/// `auto_expand` 展开全部非豁免键，与对局态无关，由 hm-app 的用例覆盖。对局态（`game` / `deck` / `opp` / 有无 `bg`）
/// 从本 case 已产出的 VM 读回，与生产帧装配读同一组字段。
fn golden_overlay(vm: &Value) -> Result<Value, String> {
    use hm_core::overlay_vm::{overlay_vm, ClientTable, OverlayFlags, OverlayInput};
    use hm_core::types::{AppSettings, DeckVM, GameVM, HsVM, OppVM, UiMode};
    let game: GameVM =
        serde_json::from_value(vm["game"].clone()).map_err(|e| format!("game 读回：{e}"))?;
    let deck: Option<DeckVM> =
        serde_json::from_value(vm["deck"].clone()).map_err(|e| format!("deck 读回：{e}"))?;
    let opp: OppVM =
        serde_json::from_value(vm["opp"].clone()).map_err(|e| format!("opp 读回：{e}"))?;
    let d = AppSettings::default();
    let overlay = overlay_vm(&OverlayInput {
        game: &game,
        hs: &HsVM::default(),
        deck: deck.as_ref(),
        opp: &opp,
        has_bg: !vm["bg"].is_null(),
        arena_draft_ui: false,
        client_table: ClientTable::Unknown,
        flags: OverlayFlags {
            overlay_enabled: d.overlay_enabled,
            overlay_preview: d.overlay_preview,
            extra_windows: d.extra_windows,
            expert: d.ui_mode == UiMode::Expert,
            click_through_locked: false,
            show_opponent_panel: d.show_opponent_panel,
            show_secrets: d.show_secrets,
            show_opp_hand_markers: d.show_opp_hand_markers,
            show_effects: d.show_effects,
            show_play_order: d.show_play_order,
            show_bg_panel: d.show_bg_panel,
            streamer_mode: d.streamer_mode,
        },
    });
    serde_json::to_value(overlay).map_err(|e| format!("overlay 序列化：{e}"))
}

/// `AppState.oppPanel`（WASM 批 4 O-02 的对手面板）的金标口径：宿主帧装配里它另有设置、云统计分片与主播脱敏三路
/// 输入，金标只锁对局态这一路——设置取出厂值（契约 `AppSettings::default()`：普通模式、预览关、showGrave / showSecrets /
/// showOppDeckGuess 开、showEffects / showPlayOrder 关），云统计关（没有云端胜率与切片行），不脱敏。对局态（`game` /
/// `opp` / `secrets`）从本 case 已产出的 VM 读回，与生产帧装配读同一组字段。
fn golden_opp_panel(vm: &Value) -> Result<Value, String> {
    use hm_core::deck_panel::IngestAlertFlags;
    use hm_core::opp_panel::{opp_panel_vm, OppPanelFlags, OppPanelInput};
    use hm_core::types::{AppSettings, GameVM, HsVM, OppVM, SecretVM, UiMode};
    let game: GameVM =
        serde_json::from_value(vm["game"].clone()).map_err(|e| format!("game 读回：{e}"))?;
    let opp: OppVM =
        serde_json::from_value(vm["opp"].clone()).map_err(|e| format!("opp 读回：{e}"))?;
    let secrets: Option<SecretVM> =
        serde_json::from_value(vm["secrets"].clone()).map_err(|e| format!("secrets 读回：{e}"))?;
    let d = AppSettings::default();
    let panel = opp_panel_vm(&OppPanelInput {
        opp: &opp,
        secrets: secrets.as_ref(),
        game: &game,
        slice: None,
        flags: OppPanelFlags {
            expert: d.ui_mode == UiMode::Expert,
            show_secrets: d.show_secrets,
            show_grave: d.show_grave,
            show_effects: d.show_effects,
            show_play_order: d.show_play_order,
            show_opp_deck_guess: d.show_opp_deck_guess,
            overlay_preview: d.overlay_preview,
        },
        // r14 整局告警（`ingestAlerts`）：与卡组面板 / 战棋面板同口径读 `game` 与缺省 `hs`（金标不带 `hs`）
        ingest: IngestAlertFlags::of(&game, &HsVM::default()),
    });
    serde_json::to_value(panel).map_err(|e| format!("oppPanel 序列化：{e}"))
}

/// `AppState.bgPanel`（WASM 批 5 O-05 的战棋面板）的金标口径：宿主帧装配里它另读设置、今日会话与宿主内存里的本局置顶，
/// 金标只锁对局态这一路——设置取出厂值（契约 `AppSettings::default()` 序列化成设置分片的形状）、今日会话缺省、本局置顶为空；
/// `bg` / `bgPool` / `game` 从本 case 已产出的 VM 读回，与生产帧装配读同一组字段。非战棋 case（`bg` 为 null）为 null。
fn golden_bg_panel(vm: &Value) -> Result<Value, String> {
    use hm_core::bg::panel::{bg_panel_vm, BgPanelInput, BgPanelSettings, BgPins};
    use hm_core::deck_panel::IngestAlertFlags;
    use hm_core::types::{AppSettings, BgPoolVM, BgVM, GameVM, HsVM};
    let bg: Option<BgVM> =
        serde_json::from_value(vm["bg"].clone()).map_err(|e| format!("bg 读回：{e}"))?;
    let Some(bg) = bg else {
        return Ok(Value::Null);
    };
    let pool: Option<BgPoolVM> =
        serde_json::from_value(vm["bgPool"].clone()).map_err(|e| format!("bgPool 读回：{e}"))?;
    let game: GameVM =
        serde_json::from_value(vm["game"].clone()).map_err(|e| format!("game 读回：{e}"))?;
    let factory =
        serde_json::to_value(AppSettings::default()).map_err(|e| format!("出厂设置序列化：{e}"))?;
    let settings = BgPanelSettings::from_settings_json(&factory);
    let panel = bg_panel_vm(&BgPanelInput {
        bg: &bg,
        pool: pool.as_ref(),
        session: None,
        turn: game.turn,
        game_type: game.game_type.as_deref(),
        session_pins: &BgPins::default(),
        settings: &settings,
        // 告警行（IR-F-07）：与卡组面板同口径读 `game` 与缺省 `hs`（金标不带 `hs`，同 `golden_deck_panel_settings` 的约定）
        ingest: IngestAlertFlags::of(&game, &HsVM::default()),
    });
    serde_json::to_value(panel).map_err(|e| format!("bgPanel 序列化：{e}"))
}

/// 全集比对：十六个键逐字段相等（`overlay` 见 [`golden_overlay`]，`oppPanel` 见 [`golden_opp_panel`]，`deckPanel` 见
/// [`golden_deck_panel_settings`]，`bgPanel` 见 [`golden_bg_panel`]），返回第一处不符。
fn compare(expected: &Value, actual: &Value) -> Option<String> {
    [
        "game",
        "deck",
        "opp",
        "secrets",
        "grave",
        "board",
        "counters",
        "effects",
        "discover",
        "bg",
        "bgPool",
        "overlay",
        "counterBadges",
        "oppPanel",
        "deckPanel",
        "bgPanel",
    ]
    .into_iter()
    .find_map(|k| first_diff(&expected[k], &actual[k], k))
}

fn brief(v: &Value) -> String {
    let s = v.to_string();
    match s.char_indices().nth(160) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

/// 第一处不符的路径与两边的值。
fn first_diff(expected: &Value, actual: &Value, path: &str) -> Option<String> {
    if hm_golden::json_eq_canonical(expected, actual) {
        return None;
    }
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            let keys: BTreeSet<&String> = e.keys().chain(a.keys()).collect();
            for k in keys {
                let (ev, av) = (
                    e.get(k).unwrap_or(&Value::Null),
                    a.get(k).unwrap_or(&Value::Null),
                );
                if let Some(p) = first_diff(ev, av, &format!("{path}.{k}")) {
                    return Some(p);
                }
            }
            Some(format!("{path}: 键集合不同"))
        }
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                return Some(format!(
                    "{path}: 长度 expected={} actual={}",
                    e.len(),
                    a.len()
                ));
            }
            for (i, (ev, av)) in e.iter().zip(a).enumerate() {
                if let Some(p) = first_diff(ev, av, &format!("{path}[{i}]")) {
                    return Some(p);
                }
            }
            None
        }
        _ => Some(format!(
            "{path}: expected={} actual={}",
            brief(expected),
            brief(actual)
        )),
    }
}

fn case_dirs() -> Vec<PathBuf> {
    let dir = hm_golden::golden_root().join("power");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("读 fixtures/golden/power")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

#[test]
fn tracker_vm_matches_golden() {
    let _ = hm_golden::require_golden();
    let dirs = case_dirs();
    assert!(
        dirs.len() >= EXPECTED_CASES,
        "power case 只有 {}（导出时是 {EXPECTED_CASES}），扫描面塌了",
        dirs.len()
    );

    let bless = bless_requested();
    // 失败时可把实际值导出到忽略目录逐路径审阅；仍按原金标判失败，且不改金标。
    let actuals_dir = std::env::var_os("HM_GOLDEN_ACTUALS_DIR").map(PathBuf::from);
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut rewritten: Vec<String> = Vec::new();
    let mut failures: Vec<(String, String)> = Vec::new();
    let mut errors: Vec<(String, String)> = Vec::new();

    for dir in dirs {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let meta = read_meta(&dir);
        if !meta.has_vm {
            continue;
        }
        total += 1;
        let vm_path = dir.join("vm.json");
        // bless 允许新 case 还没有 vm.json（B3-18 引入真实日志 case 时由本测试首写）
        let raw = match std::fs::read_to_string(&vm_path) {
            Ok(s) => s,
            Err(_) if bless => String::new(),
            Err(e) => {
                errors.push((name, format!("读 vm.json: {e}")));
                continue;
            }
        };
        let expected: Value = if raw.is_empty() && bless {
            Value::Null
        } else {
            match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(e) => {
                    errors.push((name, format!("读 vm.json: {e}")));
                    continue;
                }
            }
        };
        let (actual, records) = match run_case(&dir, &meta) {
            Ok(v) => v,
            Err(e) => {
                errors.push((name, e));
                continue;
            }
        };
        let records_path = dir.join("records.json");
        if bless {
            let text = hm_golden::canonical_json_file(&actual);
            let mut changed = false;
            if text != raw {
                if let Err(e) = std::fs::write(&vm_path, &text) {
                    errors.push((name, format!("写 vm.json: {e}")));
                    continue;
                }
                changed = true;
            }
            if meta.records {
                let rec_text = hm_golden::canonical_json_file(&records_value(&records));
                if std::fs::read_to_string(&records_path).ok().as_deref() != Some(rec_text.as_str())
                {
                    if let Err(e) = std::fs::write(&records_path, &rec_text) {
                        errors.push((name, format!("写 records.json: {e}")));
                        continue;
                    }
                    changed = true;
                }
            }
            if changed {
                rewritten.push(name);
            }
            passed += 1;
            continue;
        }
        let mut mismatch = compare(&expected, &actual);
        if mismatch.is_none() && meta.records {
            let want: Value = std::fs::read_to_string(&records_path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(Value::Null);
            mismatch = first_diff(&want, &records_value(&records), "records");
        }
        match mismatch {
            None => passed += 1,
            Some(path) => {
                if let Some(root) = &actuals_dir {
                    let dest = root.join(&name);
                    std::fs::create_dir_all(&dest).expect("创建金标差异诊断目录");
                    std::fs::write(
                        dest.join("vm.json"),
                        hm_golden::canonical_json_file(&actual),
                    )
                    .expect("导出实际 VM");
                    if meta.records {
                        std::fs::write(
                            dest.join("records.json"),
                            hm_golden::canonical_json_file(&records_value(&records)),
                        )
                        .expect("导出实际战绩");
                    }
                }
                failures.push((name, path));
            }
        }
    }

    if bless {
        println!("── HM_GOLDEN_BLESS=1：金标已被重写，不是一次对拍 ──");
        println!(
            "重放 {total} 个 case，改写 {} 份 vm.json：",
            rewritten.len()
        );
        for name in &rewritten {
            println!("  {name}");
        }
        println!("下一步：cargo xtask golden-diff 核对 diff 只落在预期路径上");
    }
    println!("── 构筑 VM 金标对拍（全集，无掩码）──");
    println!(
        "通过 {passed}/{total}（{:.2}%）",
        if total == 0 {
            0.0
        } else {
            passed as f64 * 100.0 / total as f64
        }
    );
    if !errors.is_empty() {
        println!("重放出错 {} 个：", errors.len());
        for (name, e) in errors.iter().take(20) {
            println!("  {name}: {e}");
        }
    }
    if !failures.is_empty() {
        println!("不符 {} 个：", failures.len());
        for (name, path) in failures.iter().take(40) {
            println!("  {name}: {path}");
        }
    }
    assert!(errors.is_empty(), "有 case 重放出错，见上表");
    assert!(
        failures.is_empty(),
        "全集必须 100% 通过，当前 {passed}/{total}"
    );
    assert_eq!(total, EXPECTED_CASES, "有 vm 的 case 数与导出时不符");
}

/// EN-13b 时区变体：注入的本地偏移（UTC+8，分钟）。
const TZ_OFFSET_MIN: i32 = 480;
const TZ_OFFSET_MS: i64 = TZ_OFFSET_MIN as i64 * 60_000;

/// 时区变体里必须由**追赶批次**投出行内时间战绩的 case（A1-06 ②：走到 Tracker 的追赶游标）。
const TZ_REQUIRED_CATCHUP_CASES: &[&str] = &["logTime-d946bb89f4c9"];

/// 时区变体必须覆盖到的 case（各自至少投出一条 ts 来自行内时间的战绩）：
/// 真实竞技场长日志（11507 行，地下竞技场）、真实格式 Power.log、LogWatcher 分批喂入、
/// 带 catchup 批次的追赶口径。其余投出战绩的 case（导出时 37 个）同样逐条断言。
const TZ_REQUIRED_CASES: &[&str] = &[
    "real-arena-underground-2026-09-10",
    "powerLogRealFormat-eff5e32342eb",
    "logWatcher-43cf6517189b",
    "powerLog-964f6ac82ecd",
];

/// IR2-H-08：Tracker 端到端基准（`#[ignore]`，手动或 `.github/workflows/bench.yml` 跑）：真实竞技场日志
/// 从解析、Tracker 结算到 11 个 VM 组装的整段耗时。`power_events` 的解析基准只量解析器；追赶与版本号
/// 跳变后的首帧，耗时主要在 Tracker 与 VM 组装。只打印每轮毫秒与每行微秒；release 下先设 2 s 的宽门槛，
/// 跑出实测后按「实测 × 2」收紧（与解析基准同口径）。
#[test]
#[ignore = "基准：cargo test -p hm-golden --release --test tracker_vm -- --ignored tracker_end_to_end_benchmark --nocapture"]
fn tracker_end_to_end_benchmark() {
    let dir = hm_golden::require_golden()
        .join("power")
        .join("real-arena-underground-2026-09-10");
    let meta = read_meta(&dir);
    // 预热：规则表 / 快照卡库 / 正则的一次性初始化不计入
    run_case(&dir, &meta).expect("预热重放");
    let rounds: u32 = 3;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        run_case(&dir, &meta).expect("重放");
    }
    let per = started.elapsed() / rounds;
    let text = hm_golden::read_case_text(&dir, "input.log").expect("读 input.log");
    let lines = split_log(&text).len();
    println!(
        "Tracker 端到端（解析 + 结算 + 11 个 VM）：{lines} 行，每轮 {:.2} ms（{:.2} µs/行，{}）",
        per.as_secs_f64() * 1000.0,
        per.as_secs_f64() * 1e6 / lines as f64,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    if !cfg!(debug_assertions) {
        assert!(
            per.as_millis() < 2_000,
            "release 下 Tracker 端到端 {lines} 行每轮 {per:?}，超过 2 s 门槛"
        );
    }
}

/// EN-13b：同一份 `input.log` 在 UTC+8 下重放，战绩 `ts` 必须恰好早 8 h，其余字段逐字相等。
///
/// 口径是「**同一墙钟时刻**」：UTC+8 这一轮的墙钟取 `nowMs − 8h`，于是两轮的本地墙钟
/// 读数完全相同（行内 `HH:MM:SS` 是本地时刻），折日 / 跨午夜回卷 / 单调钳制走的是
/// 同一条分支，差别只剩「墙钟帧 → epoch」的出口换算。若偏移在某处被漏乘、按 UTC 折日
/// （CR-01 / CR-02 那一族），差值就不再是恰好 8 h。时长（`durationSec`）与 `sourceKey`
/// 取自行内时刻与墙钟差，必须一字不变。
#[test]
fn tracker_tz_variant_shifts_match_ts_by_offset() {
    let _ = hm_golden::require_golden();
    let mut covered: Vec<String> = Vec::new();
    let mut log_ts: Vec<String> = Vec::new();
    let mut catchup_ts: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for dir in case_dirs() {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let meta = read_meta(&dir);
        if !meta.has_vm {
            continue;
        }
        // 两轮注入同一个日志会话（墙钟读数相同）：会话目录名 = 墙钟前一天 00:00，
        // mtime = 本轮「现在」。追赶批次因此走 Tracker 的追赶游标而不是回落到「现在」（A1-06 ②）
        let session = |now: i64| InjectedSession {
            key: format!("Logs/{}", session_dir_name(meta.now_ms - DAY_MS)),
            mtime_ms: now,
        };
        let (_, utc) = run_case_with(
            &dir,
            &meta,
            LocalOffset::utc(),
            meta.now_ms,
            Some(session(meta.now_ms)),
        )
        .unwrap_or_else(|e| panic!("{name} UTC 重放出错：{e}"));
        if utc.is_empty() {
            continue;
        }
        let tz_now = meta.now_ms - TZ_OFFSET_MS;
        let (_, tz) = run_case_with(
            &dir,
            &meta,
            LocalOffset::fixed(TZ_OFFSET_MIN),
            tz_now,
            Some(session(tz_now)),
        )
        .unwrap_or_else(|e| panic!("{name} UTC+8 重放出错：{e}"));
        covered.push(name.clone());
        if utc.len() != tz.len() {
            failures.push(format!("{name}: 战绩条数 {} != {}", utc.len(), tz.len()));
            continue;
        }
        for (i, ((a, a_catchup), (b, _))) in utc.iter().zip(&tz).enumerate() {
            if a.ts != meta.now_ms && !log_ts.contains(&name) {
                log_ts.push(name.clone());
            }
            if *a_catchup && a.ts != meta.now_ms && !catchup_ts.contains(&name) {
                catchup_ts.push(name.clone());
            }
            if b.ts != a.ts - TZ_OFFSET_MS {
                failures.push(format!(
                    "{name}#{i}: ts 差 {} ms，应为 -{TZ_OFFSET_MS}",
                    b.ts - a.ts
                ));
                continue;
            }
            let mut b = b.clone();
            b.ts = a.ts;
            let (ja, jb) = (
                serde_json::to_value(a).expect("序列化战绩"),
                serde_json::to_value(&b).expect("序列化战绩"),
            );
            if let Some(path) = first_diff(&ja, &jb, "") {
                failures.push(format!("{name}#{i}: ts 之外的字段不等 {path}"));
            }
        }
    }
    println!(
        "── EN-13b 时区变体（UTC+8）：{} 个 case 投出战绩，{} 个的 ts 来自行内时间，其中 {} 个出自追赶批次 ──",
        covered.len(),
        log_ts.len(),
        catchup_ts.len()
    );
    for name in &covered {
        let tag = if catchup_ts.contains(name) {
            "追赶"
        } else if log_ts.contains(name) {
            "行内"
        } else {
            "墙钟"
        };
        println!("  [{tag}] {name}");
    }
    assert!(
        failures.is_empty(),
        "时区变体不符：\n{}",
        failures.join("\n")
    );
    for want in TZ_REQUIRED_CASES {
        assert!(
            log_ts.iter().any(|c| c == want),
            "{want} 必须在时区变体里投出 ts 来自行内时间的战绩（扫描面塌了）"
        );
    }
    assert!(
        log_ts.len() >= 3,
        "行内时间派生战绩的 case 只有 {}",
        log_ts.len()
    );
    // A1-06 ②：追赶游标必须真的被走到（战绩出自追赶批次、ts 来自行内时间）
    for want in TZ_REQUIRED_CATCHUP_CASES {
        assert!(
            catchup_ts.iter().any(|c| c == want),
            "{want} 必须在时区变体里由追赶批次投出 ts 来自行内时间的战绩（追赶路径空转）"
        );
    }
}

/// 一天的毫秒数。
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// `ms`（按 UTC 读，即墙钟读数）当天 00:00 的会话目录名 `Hearthstone_YYYY_MM_DD_00_00_00`。
fn session_dir_name(ms: i64) -> String {
    let (y, m, d) = hm_core::util::civil_from_days(ms.div_euclid(DAY_MS));
    format!("Hearthstone_{y:04}_{m:02}_{d:02}_00_00_00")
}

#[cfg(test)]
mod unit {
    use super::split_log;

    #[test]
    fn split_log_matches_log_watcher() {
        assert_eq!(split_log("a\r\nb\r\n"), vec!["a", "b"]);
        assert_eq!(split_log("a\n\nb"), vec!["a", "b"]);
        assert!(split_log("").is_empty());
    }
}
