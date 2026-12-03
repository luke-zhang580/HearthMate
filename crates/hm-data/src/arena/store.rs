//! 竞技场轮次存储。
//!
//! # 文件格式（`arena.json`）
//!
//! ```text
//! {"runs":[{"id":"…","runKey":"draft:1000000003","startTs":1789767416190,
//!           "heroCardId":"HERO_01q","picks":[{"cardId":"…","name":"…"}],
//!           "deck":[{"cardId":"…","count":1}],"deckCodes":["AAEB…"],
//!           "mode":"underground","redrafting":true,"redrafted":true,"done":true}]}
//! ```
//!
//! 写出用 `JSON.stringify({runs}, null, 1)`。读只认带 `runs` 数组的对象根，别的根形状
//! 一律按根级损坏处理（改名 `.corrupt-<ts>` 让位并记 issue，留底失败拒写）。
//!
//! 同目录另有本机「传说 → 组卡」表 `arena-packages.json`（[`super::packages`]）：
//! 由本存储持有、共用这把锁与写盘防抖，但**单独成文件**，`arena.json` 的格式不动。
//!
//! # 轮次状态机
//!
//! ```text
//!            OnBegin(runKey?)                     OnRedraftBegin
//!  ┌──────────────────────────┐            ┌────────────────────────┐
//!  │                          ▼            │                        ▼
//! (无)  ──►  进行中的 run ──►  快照批次（OnChoicesAndContents）──►  权威牌集
//!                │                                │
//!                │  Client chooses → picks        │  contains → staging
//!                │                                ▼
//!                └──►  SetDraftMode=IN_REWARDS  ──►  done
//! ```
//!
//! 几条不显然但要命的规则：
//!
//! - **快照按稳定键绑定轮次，不借用 `current()`**：延迟到达的旧快照绝不能切走活跃新轮
//!   （`staging_run_id`）。
//! - **`mode` 与 `contains` 按日志顺序一一对应**（`mode_run_ids` 队列）：
//!   连续延迟快照必须逐个消费，不能让后者覆盖前者；仅 `IN_REWARDS` 触发 `mark_done`，
//!   队列已空时重复到达的同类结束信号保持幂等（不回退误结束新轮）。
//! - **非重抽的 contains 快照走合并**（张数只升不降、不删未列出的牌）：
//!   快照往往缺套牌包复份，26 行不得把 30 张权威牌组压短。重抽快照 /
//!   侧车 slots / 完整开局码一律整表替换（错一帧下一帧即纠正）。
//! - **拒写闸门**：读盘 I/O 失败（`load_failed`）或损坏未备份（`snapshot_unprotected`）
//!   时一律不写盘——否则净化后的内存会把原始坏档或完整历史覆盖掉。
//!
//! # 写盘防抖
//!
//! 默认防抖间隔为 250 ms，存储不自带事件循环。
//! [`ArenaStoreOptions::persist_debounce_ms`] 为 0 时**立即写**；
//! 非 0 时只置脏标志，由 hm-app 在 Tauri 的事件循环里择机调用 [`ArenaStore::flush`]。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_contract::types::{
    ArenaDeckEntry, ArenaMode, ArenaOfferVM, ArenaPick, ArenaRun, ArenaRunTally,
    ArenaSideboardEntry, ArenaStatsMode, HostErrorVM, StoreIssue, StoreIssueKind, StoreKind,
    ARENA_RUN_MAX_DECK_CODES, MAX_ARENA_RUNS,
};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::Value;

use super::deck_sync::{
    deckstring_covers_deck, normalize_arena_picks, strip_merged_sideboard_copies, ArenaDeckDecode,
};
use super::packages::{arena_package_book_file, ArenaPackageBook, ArenaPackageIndex};
use crate::clock::Clock;
use crate::fs::atomic::{parent_dir, read_text_file_with_retry, StaleTempOptions};
use crate::fs::{cleanup_stale_temp_files, write_json_atomic, AtomicWriteOptions};

/// 挂起中的开局码上限：轮次还没建起来时先攒着，超出丢最旧。
const MAX_PENDING_QUEUED_CODES: usize = 16;
/// 写盘防抖缺省。
pub const DEFAULT_PERSIST_DEBOUNCE_MS: u64 = 250;
/// 单轮选牌上限。
const MAX_PICKS_PER_RUN: usize = 100;
/// The memory reader can resend the previous offer after the next one arrives.
const NEWER_OFFERS_BEFORE_REPEAT: u8 = 2;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ArenaOfferSignature(Vec<(String, Vec<String>)>);

impl ArenaOfferSignature {
    pub(super) fn new(choices: &[String], packages: &[Vec<String>]) -> Self {
        let mut options = choices
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let mut package = packages.get(index).cloned().unwrap_or_default();
                package.sort_unstable();
                (id.clone(), package)
            })
            .collect::<Vec<_>>();
        options.sort_unstable();
        Self(options)
    }

    fn includes_pick(&self, picked: &str) -> bool {
        use hm_core::card_id::strip_set_prefix;
        self.0
            .iter()
            .any(|(id, _)| strip_set_prefix(id) == strip_set_prefix(picked))
    }

    fn extends(&self, earlier: &Self) -> bool {
        self.0.len() == earlier.0.len()
            && self
                .0
                .iter()
                .zip(&earlier.0)
                .all(|((id, package), (old_id, old_package))| {
                    id == old_id && (old_package.is_empty() || package == old_package)
                })
    }
}

#[derive(Debug)]
struct RetiredArenaOffer {
    signature: ArenaOfferSignature,
    newer_offers: u8,
    confirmed: bool,
}

/// 稀有度查询：卡库未就绪时可缺省。
///
/// 只影响「传说团队预览折叠」，与磁盘格式无关（竞技场不限张数）。
pub trait RarityLookup: std::fmt::Debug + Send + Sync {
    /// 卡的稀有度（`LEGENDARY` / `EPIC` / …）；查不到返回 `None`。
    fn rarity_of(&self, card_id: &str) -> Option<String>;
}

/// 面卡 → 礼包子卡。
pub trait PackageMembers: std::fmt::Debug + Send + Sync {
    /// 该面卡带的子卡 id 列表。
    fn members_of(&self, face_card_id: &str) -> Option<Vec<String>>;
}

/// [`ArenaStore::apply_authoritative_card_ids`] / [`ArenaStore::apply_authoritative_slots`]
/// 的具名参数。
///
/// **刻意不实现 `Default`**：侧车写入不许结束重抽，其他调用也有不同的替换与建轮策略。
/// 每个调用点必须明确填写三个布尔开关、目标轮次与兜底时间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthoritativeDeckOpts<'a> {
    /// 目标轮次 id；找不到时退回当前轮次。
    pub run_id: Option<&'a str>,
    /// 兜底新建轮次时的开始时刻（只在 `create_run` 时用）。
    pub ts: Option<i64>,
    /// 写入后结束重抽（清 `redrafting`）。**只有 Arena.log 的 `finish_contains` 可以传真**：
    /// 侧车 / 开局码是权威牌集来源，但不是「重抽结束」的信号。
    pub clear_redrafting: bool,
    /// 没有进行中轮次时兜底新建。侧车每帧调用，必须传假（建幽灵轮会截胡后续 `add_pick`）。
    pub create_run: bool,
    /// 整表替换（真）或按 [`merge_arena_snapshot_counts`] 合并（假，只给非重抽 contains 快照）。
    pub replace: bool,
}

/// `set_run_mode` 的三态结果。
///
/// 调用方（IPC → 渲染层下拉）**只在 `NotFound` 时回滚显示值**。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetRunModeResult {
    /// 已写入。
    Ok,
    /// 轮次在，但值没变（UI 不必回滚下拉）。
    Unchanged,
    /// 轮次已不存在（UI 必须回滚，否则显示一个从未生效的选择）。
    NotFound,
}

/// [`ArenaStore::open`] 的可选参数。
#[derive(Debug, Clone, Default)]
pub struct ArenaStoreOptions {
    /// 0 = 立即写；非 0 = 只置脏，等 [`ArenaStore::flush`]。
    pub persist_debounce_ms: u64,
    /// 墙钟（issue 的 ts、`.corrupt-<ts>` 文件名）。
    pub clock: Clock,
    /// 稀有度查询。
    pub rarity_of: Option<Arc<dyn RarityLookup>>,
}

/// 磁盘根形状。
#[derive(Debug, Serialize)]
struct ArenaFile<'a> {
    runs: &'a [ArenaRun],
}

/// 锁外落盘的一步（形状同 `QualityFlushStep`）：[`ArenaStore::begin_flush`] 的结论。
#[derive(Debug)]
pub enum ArenaFlushStep {
    /// 轮次没有未落盘的改动
    Clean,
    /// 有脏数据却处于拒写模式（读失败 / 损坏档案没能留底）
    Blocked,
    /// 待写：锁外 [`ArenaFlushJob::write`]，结论交回 [`ArenaStore::finish_flush`]
    Write(ArenaFlushJob),
}

/// [`ArenaStore::begin_flush`] 的结果。
#[derive(Debug)]
pub struct ArenaFlushBegin {
    pub step: ArenaFlushStep,
    /// 结算缓冲（传说团队预览、牌集快照）改动了内存轮次：不论这次写没写成，展示都要失效
    pub settled: bool,
}

/// 一次 `arena.json` 落盘作业：锁内取的轮次快照 + 目标路径 + 这份快照对应的修订号。
///
/// 旧实现在 `arena` 锁内整档缩进序列化 + durable 写（500 轮约 2 MB、三次 fsync），选秀期每 250 ms
/// 一次，帧装配要取 `arena` 锁的五处全排在写盘后面。
#[derive(Debug)]
pub struct ArenaFlushJob {
    file: PathBuf,
    runs: Vec<ArenaRun>,
    rev: u64,
}

impl ArenaFlushJob {
    /// 原子写（durable：轮次数据不可再生）。**在 `arena` 锁外调**。
    ///
    /// # Errors
    ///
    /// 原子写失败。
    pub fn write(&self) -> Result<(), crate::fs::FsError> {
        write_json_atomic(
            &self.file,
            &ArenaFile { runs: &self.runs },
            Some(1),
            AtomicWriteOptions::durable(),
        )
    }

    /// 这份作业对应的修订号（交回 [`ArenaStore::finish_flush`]）。
    #[must_use]
    pub fn rev(&self) -> u64 {
        self.rev
    }
}

fn clip(text: &str, max: usize) -> String {
    crate::matches::record::clip_utf16(text, max)
}

/// 固化胜负快照里单项计数的上限：一轮竞技场最多十几局，远超它的只能是坏数据。
const ARENA_TALLY_COUNT_MAX: i64 = 1000;

/// `tally` 字段的清洗：四项都是有限非负数才收（向下取整、夹到上限），否则整项丢弃
/// （退回现算）。有才写，缺省即 `None`。
fn sanitize_arena_run_tally(raw: Option<&Value>) -> Option<ArenaRunTally> {
    let obj = raw?.as_object()?;
    let count = |key: &str| -> Option<i64> {
        let n = obj
            .get(key)?
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)?;
        Some((n.floor() as i64).min(ARENA_TALLY_COUNT_MAX))
    };
    let tally = ArenaRunTally {
        normal_wins: count("normalWins")?,
        normal_losses: count("normalLosses")?,
        underground_wins: count("undergroundWins")?,
        underground_losses: count("undergroundLosses")?,
    };
    let games =
        tally.normal_wins + tally.normal_losses + tally.underground_wins + tally.underground_losses;
    (games > 0).then_some(tally)
}

/// 单轮备牌区条目上限：四类主人各带 1–3 张，远超它的只能是坏数据。
const ARENA_SIDEBOARD_ENTRIES_MAX: usize = 30;

/// `sideboards` 字段的清洗：`ownerCardId` / `cardId` 非空、`count` 为有限正数（夹到 1–30）
/// 的条目才收，`mergeCopies` 只认 1–40；清完为空即 `None`。有才写，缺省即 `None`。
fn sanitize_arena_sideboards(raw: Option<&Value>) -> Option<Vec<ArenaSideboardEntry>> {
    let rows = raw?.as_array()?;
    let out: Vec<ArenaSideboardEntry> = rows
        .iter()
        .filter_map(|row| {
            let obj = row.as_object()?;
            let owner = obj.get("ownerCardId")?.as_str().filter(|s| !s.is_empty())?;
            let card = obj.get("cardId")?.as_str().filter(|s| !s.is_empty())?;
            let count = obj
                .get("count")?
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 1.0)?;
            let merge_copies = obj
                .get("mergeCopies")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && (1.0..=40.0).contains(n))
                .map(|n| n.floor() as i64);
            Some(ArenaSideboardEntry {
                owner_card_id: clip(owner, 128),
                card_id: clip(card, 128),
                count: (count.floor() as i64).min(30),
                merge_copies,
            })
        })
        .take(ARENA_SIDEBOARD_ENTRIES_MAX)
        .collect();
    (!out.is_empty()).then_some(out)
}

/// 一条轮次记录的清洗。`None` = 整条丢弃。
///
/// `startTs` 恒写：缺失、`null` 或不是有限数都整条丢弃（走元素级损坏）。
fn sanitize_arena_run(raw: &Value) -> Option<ArenaRun> {
    let v = raw.as_object()?;
    let id = v.get("id")?.as_str().filter(|s| !s.is_empty())?;
    let start_ts = v.get("startTs")?.as_f64().filter(|n| n.is_finite())? as i64;
    let picks: Vec<ArenaPick> = v
        .get("picks")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|pick| {
                    let obj = pick.as_object()?;
                    let card_id = obj.get("cardId")?.as_str()?;
                    let name = obj.get("name")?.as_str()?;
                    Some(ArenaPick {
                        card_id: clip(card_id, 128),
                        name: clip(name, 500),
                    })
                })
                .take(100)
                .collect()
        })
        .unwrap_or_default();
    let deck: Option<Vec<ArenaDeckEntry>> = v.get("deck").and_then(Value::as_array).map(|rows| {
        rows.iter()
            .filter_map(|card| {
                let obj = card.as_object()?;
                let card_id = obj.get("cardId")?.as_str()?;
                let count = obj.get("count")?.as_f64().filter(|n| n.is_finite())?;
                Some(ArenaDeckEntry {
                    card_id: clip(card_id, 128),
                    count: count.floor().clamp(0.0, 100.0) as i64,
                })
            })
            .take(200)
            .filter(|card| card.count > 0)
            .collect()
    });
    let run_key_aliases = v
        .get("runKeyAliases")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|k| k.as_str().filter(|s| !s.is_empty()))
                .take(20)
                .map(|k| clip(k, 256))
                .collect::<Vec<_>>()
        });
    let deck_codes = v
        .get("deckCodes")
        .and_then(Value::as_array)
        .and_then(|rows| {
            let codes: Vec<String> = rows
                .iter()
                .filter_map(|c| c.as_str().filter(|s| !s.is_empty()))
                .map(|c| clip(c, 2048))
                .collect();
            let tail = codes.len().saturating_sub(ARENA_RUN_MAX_DECK_CODES);
            let codes = codes[tail..].to_vec();
            (!codes.is_empty()).then_some(codes)
        });
    Some(ArenaRun {
        id: clip(id, 128),
        run_key: v
            .get("runKey")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|k| clip(k, 256)),
        run_key_aliases,
        start_ts,
        hero_card_id: v
            .get("heroCardId")
            .and_then(Value::as_str)
            .map(|h| clip(h, 128)),
        hero_power_card_id: v
            .get("heroPowerCardId")
            .and_then(Value::as_str)
            .filter(|id| crate::arena_pick_score::is_arena_hero_power_id(id))
            .map(|id| clip(id, 128)),
        picks,
        deck,
        redrafting: (v.get("redrafting") == Some(&Value::Bool(true))).then_some(true),
        redrafted: (v.get("redrafted") == Some(&Value::Bool(true))).then_some(true),
        deck_codes,
        mode: match v.get("mode").and_then(Value::as_str) {
            Some("normal") => Some(ArenaMode::Normal),
            Some("underground") => Some(ArenaMode::Underground),
            _ => None,
        },
        done: (v.get("done") == Some(&Value::Bool(true))).then_some(true),
        tally: sanitize_arena_run_tally(v.get("tally")),
        sideboards: sanitize_arena_sideboards(v.get("sideboards")),
    })
}

/// 快照张数合并。
///
/// 重抽才整表替换。非重抽：空 contains / 缺套牌包复份**不得**把更完整的权威牌组改短。
#[must_use]
pub fn merge_arena_snapshot_counts(
    incoming: &IndexMap<String, i64>,
    existing: Option<&[ArenaDeckEntry]>,
    replace: bool,
) -> IndexMap<String, i64> {
    if replace {
        return incoming.clone();
    }
    let mut prev: IndexMap<String, i64> = IndexMap::new();
    for row in existing.unwrap_or_default() {
        if row.card_id.is_empty() {
            continue;
        }
        prev.insert(row.card_id.clone(), row.count.max(0));
    }
    if incoming.is_empty() {
        return prev;
    }
    if prev.is_empty() {
        return incoming.clone();
    }
    let mut out = prev;
    for (id, n) in incoming {
        let cur = out.get(id).copied().unwrap_or(0);
        out.insert(id.clone(), (*n).max(cur));
    }
    out
}

/// 竞技场轮抽记录（`arena.json`）。
#[derive(Debug)]
pub struct ArenaStore {
    file: PathBuf,
    runs: Vec<ArenaRun>,
    /// `OnChoicesAndContents` 快照暂存；`None` = 没有批次，`Some(vec![])` = 权威空快照。
    staging: Option<Vec<String>>,
    /// 当前快照明确绑定的 run；**不能借用 `current()`**，延迟旧快照不得切走活跃新轮。
    staging_run_id: Option<String>,
    /// 当前快照批次的日志时间；`finish_contains` 兜底新建 run 时作 `startTs`。
    staging_ts: Option<i64>,
    /// Run confirmed by the snapshot accompanying the ready-up screen.
    ready_run_id: Option<String>,
    /// Stable identity and already committed prefix while the same keyed snapshot is open.
    /// Persistence can run between two Contains lines or before the ready signal.
    pending_ready_snapshot: Option<(String, Vec<String>)>,
    /// Decks.log 开局码已解出、但对应 `draft:id` 轮次尚未出现。
    pending_queued_slots: IndexMap<String, Vec<ArenaDeckEntry>>,
    /// 与 `pending_queued_slots` 同一条开局码解出的备牌区，随主牌区一起落到轮次上。
    pending_queued_sideboards: IndexMap<String, Vec<ArenaSideboardEntry>>,
    /// 轮次尚未出现时挂起的开局码：deckId → 卡组码。
    pending_queued_codes: IndexMap<String, String>,
    /// 解码不完整（卡库未就绪 / 缺 dbf）而挂起的开局码：deckId → 卡组码；
    /// 卡库就绪 / 刷新 / 切语言时重投。
    undecoded_queued_codes: IndexMap<String, String>,
    /// 已提交快照等待 mode 按日志顺序消费的 run；同一 run 的重复快照只排一次。
    mode_run_ids: Vec<String>,
    /// 记录最近一次结束边沿信号（用于队列已空时同类结束信号如 `IN_REWARDS` 重复到达的幂等去重）。
    last_mode_signal: Option<String>,
    dirty: bool,
    /// 轮次内容修订号：每次标脏递增。锁外落盘写的是哪一版由它认（写盘期间又来的改动
    /// 不能被「写成功」一并清掉脏标记）
    rev: u64,
    load_failed: bool,
    snapshot_unprotected: bool,
    issue_list: Vec<StoreIssue>,
    persist_warned: bool,
    persist_debounce_ms: u64,
    clock: Clock,
    rarity_of: Option<Arc<dyn RarityLookup>>,
    package_members_of: Option<Arc<dyn PackageMembers>>,
    /// 本轮最近一次见到的「传说组候选 → 子卡」（真机缺陷 #13）：`(轮次 id, 面卡 → 子卡)`。
    /// 传说组那一步的结算要等到下一张普通选牌，那时内存帧早已换成普通候选，当拍映射查不到面卡。
    recent_packages: Option<(String, IndexMap<String, Vec<String>>)>,
    /// 传说团队预览缓冲：连续不同传说的 `Client chooses` 先不落盘，
    /// 直到出现非传说选牌 / 快照 / 结束时，只提交最后确认的那一队。
    legendary_browse: Vec<ArenaPick>,
    /// 冷启动追赶期（`catchup = true` 的事件）：登记读不到稀有度的轮次，卡库就绪后补折叠。
    catching_up: bool,
    /// 已记过的选牌事件：run id → {(cardId, 日志时刻)}（仅进程内）。
    ///
    /// 同一条 `Client chooses` 在本进程里再读到一遍（会话日志里没有 `OnBegin` 可清空）只记一次；
    /// 张数上限删掉之后，防重复靠它而不是靠「最多 2 张」。
    pick_events: IndexMap<String, IndexSet<(String, i64)>>,
    rarity_blind_run_ids: IndexSet<String>,
    /// `Arena.log SetDraftMode`；仅进程内，不落盘。
    draft_mode: Option<String>,
    /// 本进程最近一次内存读到的三选一评分；选秀中途短暂读空时回放，不落盘。
    live_offer: Option<ArenaOfferVM>,
    live_offer_mode: Option<ArenaMode>,
    live_offer_signature: Option<ArenaOfferSignature>,
    retired_offers: Vec<RetiredArenaOffer>,
    live_offer_consumed: bool,
    live_offer_epoch: u64,
    /// 本机「传说 → 组卡」表：`arena-packages.json`，与 `arena.json` 分开落盘。
    packages: ArenaPackageBook,
    id_seq: u64,
}

impl ArenaStore {
    /// 打开（或首次创建）竞技场存储。构造过程永不失败，问题记进 [`ArenaStore::issues`]。
    #[must_use]
    pub fn open(file: &Path, opts: ArenaStoreOptions) -> Self {
        let mut store = Self {
            file: file.to_path_buf(),
            runs: Vec::new(),
            staging: None,
            staging_run_id: None,
            staging_ts: None,
            pending_queued_slots: IndexMap::new(),
            pending_queued_sideboards: IndexMap::new(),
            pending_queued_codes: IndexMap::new(),
            undecoded_queued_codes: IndexMap::new(),
            mode_run_ids: Vec::new(),
            ready_run_id: None,
            pending_ready_snapshot: None,
            last_mode_signal: None,
            dirty: false,
            rev: 0,
            load_failed: false,
            snapshot_unprotected: false,
            issue_list: Vec::new(),
            persist_warned: false,
            persist_debounce_ms: opts.persist_debounce_ms,
            clock: opts.clock,
            rarity_of: opts.rarity_of,
            package_members_of: None,
            recent_packages: None,
            legendary_browse: Vec::new(),
            catching_up: false,
            pick_events: IndexMap::new(),
            rarity_blind_run_ids: IndexSet::new(),
            draft_mode: None,
            live_offer: None,
            live_offer_mode: None,
            live_offer_signature: None,
            retired_offers: Vec::new(),
            live_offer_consumed: false,
            live_offer_epoch: 0,
            packages: ArenaPackageBook::open(
                &arena_package_book_file(file),
                opts.clock,
                opts.persist_debounce_ms,
            ),
            id_seq: 0,
        };
        // 与 MatchStore 同口径：清掉上次崩溃遗留的原子写临时文件
        let base = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let _ = cleanup_stale_temp_files(
            &parent_dir(file),
            &StaleTempOptions {
                base_name: Some(&base),
                ..StaleTempOptions::default()
            },
        );
        store.load_from_disk();
        // 卡库未就绪时记下的传说团队预览可能还是多张：有稀有度表时立即折叠
        if store.rarity_of.is_some() {
            store.normalize_all_picks();
        }
        store
    }

    /* ─────────────────────────── 读盘 ─────────────────────────── */

    fn load_from_disk(&mut self) {
        if !self.file.exists() {
            return;
        }
        let read = match read_text_file_with_retry(&self.file) {
            Ok(read) => read,
            Err(error) => {
                // 瞬时 / 持续 I/O 故障不等于 JSON 损坏；不得改名合法存档。
                self.load_failed = true;
                self.note_issue(
                    StoreIssueKind::ReadError,
                    None,
                    None,
                    None,
                    None,
                    Some(hm_core::err_kind::io_error(&error)),
                );
                return;
            }
        };
        let Ok(raw) = serde_json::from_str::<Value>(&read.text) else {
            self.runs = Vec::new();
            self.on_root_corrupt();
            return;
        };
        let Some(Value::Array(candidates)) = raw.get("runs") else {
            self.on_root_corrupt();
            return;
        };
        let backed_up = self.adopt_sanitized_runs(candidates);
        if read.lossy && !backed_up {
            // 含非法 UTF-8 → 有损读，原始字节复制留底；留底失败则本次拒写
            let backup = self.copy_corrupt();
            if backup.is_none() {
                self.snapshot_unprotected = true;
            }
            let name = backup.as_deref().map(base_name);
            self.note_issue(
                StoreIssueKind::Corrupt,
                name,
                None,
                None,
                Some(crate::fs::INVALID_UTF8_DETAIL.to_string()),
                None,
            );
        }
    }

    /// 清洗后采纳。
    ///
    /// **备份先行**：复制成功才允许用净化结果重写原文件；复制失败时磁盘上没有第二份副本，
    /// 本次启动一律拒写——否则构造函数末尾的 `normalize_all_picks`
    /// 或第一次 `add_pick` 就会把丢条后的 runs 原子写回，被丢掉的轮次再也找不回来。
    ///
    /// 超上限的滚动裁剪只是容量策略，**不是损坏**。
    ///
    /// 返回是否已尝试复制留底（有损读的留底据此避免重复复制）。
    fn adopt_sanitized_runs(&mut self, candidates: &[Value]) -> bool {
        let sane: Vec<ArenaRun> = candidates.iter().filter_map(sanitize_arena_run).collect();
        let dropped = candidates.len() - sane.len();
        self.runs = if sane.len() > MAX_ARENA_RUNS {
            sane[sane.len() - MAX_ARENA_RUNS..].to_vec()
        } else {
            sane
        };
        if self.runs.len() == candidates.len() {
            return false;
        }
        let backup = self.copy_corrupt();
        match &backup {
            Some(_) => {
                // 原文件仍在（原子写失败不破坏目标）；内存继续使用通过校验的项目，
                // 下次启动会再做一遍同样的修复（失败要留痕）
                if let Err(error) = write_json_atomic(
                    &self.file,
                    &ArenaFile { runs: &self.runs },
                    Some(1),
                    AtomicWriteOptions::durable(),
                ) {
                    tracing::warn!("[arena] 坏档修复重写失败（下次启动再试）：{error}");
                }
            }
            None => self.snapshot_unprotected = true,
        }
        if dropped > 0 {
            let name = backup.as_deref().map(base_name);
            self.note_issue(
                StoreIssueKind::Corrupt,
                name,
                Some(dropped as i64),
                Some(candidates.len() as i64),
                None,
                None,
            );
        }
        true
    }

    /// 根级损坏（形状不认识 / JSON 解析失败）：先改名备份让位，备份失败即进入拒写模式。
    fn on_root_corrupt(&mut self) {
        let backup = crate::fs::backup_corrupt(&self.file, &self.clock);
        if backup.is_none() {
            self.snapshot_unprotected = true;
        }
        let name = backup.as_deref().map(base_name);
        self.note_issue(StoreIssueKind::Corrupt, name, None, None, None, None);
    }

    /// 部分记录损坏 / 有损读时先复制备份；原文件保留到净化后的原子写成功。
    ///
    /// 走共用的 [`crate::fs::copy_corrupt`]——最新一份 `.corrupt-*` 与当前文件字节相同
    /// 就复用。旧的私有实现每次启动都新复制一份、只留 5 份：`arena.json` 被 ANSI 编辑器
    /// 存过、之后不再打竞技场（文件不重写）时，连开 6 次就把更早那份内容不同的坏档备份修剪掉。
    fn copy_corrupt(&self) -> Option<PathBuf> {
        crate::fs::copy_corrupt(&self.file, &self.clock)
    }

    fn note_issue(
        &mut self,
        kind: StoreIssueKind,
        backup: Option<String>,
        dropped: Option<i64>,
        total: Option<i64>,
        detail: Option<String>,
        error: Option<HostErrorVM>,
    ) {
        self.issue_list.retain(|item| item.kind != kind);
        self.issue_list.push(StoreIssue {
            store: StoreKind::Arena,
            kind,
            ts: self.clock.now_ms(),
            backup,
            dropped,
            total,
            detail,
            error,
        });
    }

    fn clear_issue(&mut self, kind: StoreIssueKind) {
        self.issue_list.retain(|item| item.kind != kind);
    }

    /// 本次启动以来的存档问题；含「传说 → 组卡」表的。
    #[must_use]
    pub fn issues(&self) -> Vec<StoreIssue> {
        let mut out = self.issue_list.clone();
        out.extend(self.packages.issues());
        out
    }

    /* ─────────────────────────── 读接口 ─────────────────────────── */

    /// 全部轮次（按操作顺序；统计窗口请先用 `super::runs::sort_arena_runs_chronologically`）。
    #[must_use]
    pub fn list(&self) -> &[ArenaRun] {
        &self.runs
    }

    /// 当前未完成的 run（最后一个 `done != true` 的）。
    #[must_use]
    pub fn current(&self) -> Option<&ArenaRun> {
        self.current_index().map(|index| &self.runs[index])
    }

    fn current_index(&self) -> Option<usize> {
        if self.draft_mode.as_deref() == Some("ACTIVE_DRAFT_DECK") {
            if let Some(id) = self.ready_run_id.as_deref() {
                return self
                    .runs
                    .iter()
                    .position(|run| run.id == id && run.done != Some(true));
            }
        }
        self.runs.iter().rposition(|r| r.done != Some(true))
    }

    /// `Arena.log SetDraftMode` 的最近值（仅进程内）。
    #[must_use]
    pub fn draft_mode(&self) -> Option<&str> {
        self.draft_mode.as_deref()
    }

    /// 写入 `SetDraftMode`：离开选秀态（DRAFTING / REDRAFTING 之外）时
    /// 清掉直播三选一（地下竞技场重抽期不清）。
    pub fn set_draft_mode(&mut self, mode: Option<&str>) {
        self.draft_mode = mode.filter(|m| !m.is_empty()).map(str::to_string);
        if mode != Some("ACTIVE_DRAFT_DECK") {
            self.ready_run_id = None;
            self.pending_ready_snapshot = None;
        }
        if !super::events::arena_offer_ui_drafting(mode) {
            self.reset_live_offer();
        }
    }

    /// 带稳定键的牌表快照紧接就绪信号即确认该轮仍在进行中（例如普通 / 地下竞技场切换时
    /// `begin_run` 曾把旧轮标记为 `done`，切回旧轮后需恢复活跃状态）。
    pub(super) fn mark_ready(&mut self) {
        self.finish_contains();
        let Some((id, cards)) = self.pending_ready_snapshot.take() else {
            return;
        };
        if cards.is_empty() {
            return;
        }
        let Some(run) = self
            .runs
            .iter_mut()
            .find(|run| run.id == id && run.run_key.is_some())
        else {
            return;
        };
        self.ready_run_id = Some(id);
        if run.done == Some(true) {
            run.done = None;
            self.persist();
        }
    }

    /// 本进程最近一次内存读到的三选一评分。
    #[must_use]
    pub fn live_offer(&self) -> Option<&ArenaOfferVM> {
        self.live_offer.as_ref()
    }

    pub(super) fn live_offer_epoch(&self) -> u64 {
        self.live_offer_epoch
    }

    /// 赛制变化时，两种模式的候选、选牌回显和短暂漏读回放各自重新开始。
    pub(super) fn select_live_offer_mode(
        &mut self,
        selected: Option<ArenaMode>,
    ) -> Option<ArenaMode> {
        if let Some(mode) = selected.filter(|mode| self.live_offer_mode != Some(*mode)) {
            let previous = self.live_offer_mode.or_else(|| {
                let cached_mode = self.live_offer.as_ref().and_then(|offer| offer.stats_mode);
                cached_mode
                    .map(|mode| match mode {
                        ArenaStatsMode::Normal => ArenaMode::Normal,
                        ArenaStatsMode::Underground => ArenaMode::Underground,
                    })
                    .or_else(|| self.current().and_then(|run| run.mode))
            });
            if previous.is_some_and(|previous| previous != mode) {
                self.reset_live_offer();
            } else {
                // 第一条赛制证据会使并行评分过期，仍保留同一轮已被选掉的候选记录。
                self.live_offer_epoch = self.live_offer_epoch.wrapping_add(1);
            }
            self.live_offer_mode = Some(mode);
        }
        self.live_offer_mode
    }

    pub(super) fn is_stale_offer(&self, signature: &ArenaOfferSignature) -> bool {
        if signature.0.is_empty() {
            return self.live_offer_consumed;
        }
        self.retired_offers
            .iter()
            .any(|left| left.signature.extends(signature) || signature.extends(&left.signature))
            || self
                .live_offer_signature
                .as_ref()
                .is_some_and(|current| current != signature && current.extends(signature))
    }

    /// 更新内存候选。漏读时保留当前屏幕的标识。
    pub(super) fn set_live_offer(
        &mut self,
        signature: ArenaOfferSignature,
        offer: Option<ArenaOfferVM>,
    ) {
        if offer.is_some() && !signature.0.is_empty() {
            if self.live_offer_signature.as_ref() != Some(&signature) {
                if self
                    .live_offer_signature
                    .as_ref()
                    .is_none_or(|previous| !signature.extends(previous))
                {
                    if let Some(previous) = self.live_offer_signature.take() {
                        self.retired_offers.push(RetiredArenaOffer {
                            signature: previous,
                            newer_offers: 0,
                            confirmed: false,
                        });
                    }
                    for left in &mut self.retired_offers {
                        left.newer_offers += 1;
                    }
                    self.retired_offers
                        .retain(|left| left.newer_offers < NEWER_OFFERS_BEFORE_REPEAT);
                }
                self.live_offer_signature = Some(signature);
                self.live_offer_epoch = self.live_offer_epoch.wrapping_add(1);
            }
            self.live_offer_consumed = false;
        }
        self.live_offer = offer;
    }

    fn reset_live_offer(&mut self) {
        self.live_offer = None;
        self.live_offer_mode = None;
        self.live_offer_signature = None;
        self.retired_offers.clear();
        self.live_offer_consumed = false;
        self.live_offer_epoch = self.live_offer_epoch.wrapping_add(1);
    }

    fn consume_live_offer(&mut self, picked: &str) {
        if let Some(previous) = self
            .retired_offers
            .iter_mut()
            .find(|left| !left.confirmed && left.signature.includes_pick(picked))
        {
            previous.confirmed = true;
            self.live_offer_epoch = self.live_offer_epoch.wrapping_add(1);
        } else if self
            .live_offer_signature
            .as_ref()
            .is_some_and(|current| current.includes_pick(picked))
        {
            if let Some(signature) = self.live_offer_signature.take() {
                self.retired_offers.push(RetiredArenaOffer {
                    signature,
                    newer_offers: 0,
                    confirmed: true,
                });
            }
            self.live_offer = None;
            self.live_offer_consumed = true;
            self.live_offer_epoch = self.live_offer_epoch.wrapping_add(1);
        }
    }

    /// 把一帧内存三选一 + 礼包子卡记进本机「传说 → 组卡」表。
    ///
    /// 返回表是否有变化；落盘跟随本存储的防抖（防抖 0 即写，否则等 [`ArenaStore::flush`]）。
    pub fn learn_packages(
        &mut self,
        choices: &[String],
        packages: &[Vec<String>],
        season_start: i64,
    ) -> bool {
        self.packages.learn(choices, packages, season_start)
    }

    /// 「传说 → 组卡」表的查表索引（状态帧每拍取一次，`Arc` 克隆）。
    #[must_use]
    pub fn package_index(&self) -> Arc<ArenaPackageIndex> {
        self.packages.index()
    }

    /// 时间窗包含 `match_ts` 的轮次；早于首轮返回 `None`。
    #[must_use]
    pub fn run_for_match_ts(&self, match_ts: i64) -> Option<&ArenaRun> {
        let ordered = super::runs::sort_arena_runs_chronologically(&self.runs);
        ordered
            .into_iter()
            .rev()
            .find(|r| r.start_ts <= match_ts)
            .and_then(|r| self.runs.iter().find(|x| x.id == r.id))
    }

    /* ─────────────────────────── 状态机 ─────────────────────────── */

    fn note_run_activity(&mut self) {
        self.last_mode_signal = None;
        self.pending_ready_snapshot = None;
    }

    /// `startTs` 优先日志事件时间——W/L 窗口按对局日志时间过滤，
    /// 两者必须同钟，否则冷启动 catchup 快放历史日志时轮次窗口整体错位、W/L 绑错轮。
    fn run_start_ts(&self, ts: Option<i64>) -> i64 {
        ts.filter(|n| *n > 0).unwrap_or_else(|| self.clock.now_ms())
    }

    fn new_id(&mut self) -> String {
        self.id_seq += 1;
        // 用时钟 + 进程内序号生成轮次 id，
        // 同样只是本地存档主键（金标会按时间序归一为 run-N）。
        format!("{:x}{:04x}", self.clock.now_ms(), self.id_seq)
    }

    /// 新建 run 的内部原语；调用方负责处理旧 run 和持久化。
    fn append_run(&mut self, run_key: Option<&str>, start_ts: Option<i64>) -> String {
        let key = run_key.map(str::trim).filter(|k| !k.is_empty());
        let run = ArenaRun {
            id: self.new_id(),
            run_key: key.map(str::to_string),
            start_ts: self.run_start_ts(start_ts),
            picks: Vec::new(),
            ..ArenaRun::default()
        };
        let id = run.id.clone();
        self.runs.push(run);
        if self.runs.len() > MAX_ARENA_RUNS {
            self.runs.drain(..self.runs.len() - MAX_ARENA_RUNS);
        }
        id
    }

    pub(super) fn has_run_key(run: &ArenaRun, key: &str) -> bool {
        run.run_key.as_deref() == Some(key)
            || run
                .run_key_aliases
                .as_ref()
                .is_some_and(|a| a.iter().any(|k| k == key))
    }

    fn find_by_key(&self, key: &str) -> Option<usize> {
        self.runs.iter().rposition(|r| Self::has_run_key(r, key))
    }

    /// 开始新一轮。
    ///
    /// 传了稳定 `run_key` 则对已有轮次 upsert；不传保持旧 API 语义：
    /// 总是开始新轮并结束此前未完成轮次。
    ///
    /// `reset_picks`：catchup 整文件重放时清空 picks / deck / redrafting / redrafted，
    /// 避免多次启动把同一选择叠成传说多份。
    pub fn begin_run(
        &mut self,
        run_key: Option<&str>,
        ts: Option<i64>,
        reset_picks: bool,
    ) -> String {
        self.note_run_activity();
        self.commit_legendary_browse();
        self.finish_contains();
        let key = run_key.map(str::trim).filter(|k| !k.is_empty());
        if let Some(key) = key {
            if let Some(found) = self.find_by_key(key) {
                if reset_picks || self.current_index() != Some(found) {
                    self.reset_live_offer();
                }
                let id = self.runs[found].id.clone();
                let mut changed = false;
                for (i, other) in self.runs.iter_mut().enumerate() {
                    if i != found && other.done != Some(true) {
                        other.done = Some(true);
                        changed = true;
                    }
                }
                // 重放期间让后续 hero/pick/contains 仍落到同一 run；结算 mode 会恢复 done。
                if self.runs[found].done == Some(true) {
                    self.runs[found].done = None;
                    changed = true;
                }
                if reset_picks {
                    // 整文件从 OnBegin 重放：本轮的选牌事件从头记
                    let run_id = self.runs[found].id.clone();
                    self.pick_events.shift_remove(&run_id);
                    let run = &mut self.runs[found];
                    if !run.picks.is_empty()
                        || run.deck.is_some()
                        || run.redrafting.is_some()
                        || run.redrafted.is_some()
                        || run.sideboards.is_some()
                    {
                        run.picks = Vec::new();
                        run.deck = None;
                        run.redrafting = None;
                        run.redrafted = None;
                        run.sideboards = None;
                        changed = true;
                    }
                }
                if found != self.runs.len() - 1 {
                    let run = self.runs.remove(found);
                    self.runs.push(run);
                    changed = true;
                }
                if changed {
                    self.persist();
                }
                self.flush_pending_queued_decks();
                return id;
            }
        }
        if let Some(cur) = self.current_index() {
            self.runs[cur].done = Some(true);
        }
        self.reset_live_offer();
        let id = self.append_run(key, ts);
        self.persist();
        self.flush_pending_queued_decks();
        id
    }

    /// 当前 run 结束（仅由 `arena_draft_mode_ends_run` 为真的结束信号如 `IN_REWARDS` 触发；队列已空时重复信号幂等）。
    pub fn mark_done(&mut self, mode: Option<&str>) {
        self.pending_ready_snapshot = None;
        self.commit_legendary_browse();
        // 先提交当前快照，mode_run_ids 才能反映本信号到达时真正可消费的队列。
        self.finish_contains();
        if let Some(mode) = mode {
            // 相邻轮的同类信号在队列仍有项时必须继续消费；队列已空则是同轮重复，
            // 不得回退 current() 误结束一个尚无快照的新 run。
            if self.last_mode_signal.as_deref() == Some(mode) && self.mode_run_ids.is_empty() {
                return;
            }
            self.last_mode_signal = Some(mode.to_string());
        } else {
            self.last_mode_signal = None;
        }
        // mode 与 contains 按日志顺序对应；连续延迟快照必须逐个消费，不能让后者覆盖前者。
        let pending_run_id = if self.mode_run_ids.is_empty() {
            None
        } else {
            Some(self.mode_run_ids.remove(0))
        };
        let index = match pending_run_id {
            Some(id) => self.runs.iter().position(|item| item.id == id),
            None => self.current_index(),
        };
        let Some(index) = index else { return };
        self.runs[index].done = Some(true);
        self.persist();
    }

    /// 写英雄。`within_contains` = 来自快照头行。
    pub fn set_hero(&mut self, hero_card_id: &str, within_contains: bool, ts: Option<i64>) {
        if !within_contains {
            self.note_run_activity();
            self.finish_contains();
        } else {
            self.last_mode_signal = None;
        }
        let index = if within_contains {
            match self
                .staging_run_id
                .as_ref()
                .or_else(|| self.pending_ready_snapshot.as_ref().map(|(id, _)| id))
            {
                Some(id) => self.runs.iter().position(|item| &item.id == id),
                None => self.current_index(),
            }
        } else {
            self.current_index()
        };
        let index = match index {
            Some(i) => i,
            None => {
                let id = self.begin_run(None, ts, false);
                match self.runs.iter().position(|r| r.id == id) {
                    Some(i) => i,
                    None => return,
                }
            }
        };
        if self.runs[index].hero_card_id.as_deref() == Some(hero_card_id) {
            return;
        }
        if !within_contains {
            self.consume_live_offer(hero_card_id);
        }
        self.runs[index].hero_card_id = Some(hero_card_id.to_string());
        self.persist();
    }

    fn is_legendary(&self, card_id: &str) -> bool {
        self.rarity_of
            .as_ref()
            .and_then(|r| r.rarity_of(card_id))
            .is_some_and(|r| r.to_uppercase() == "LEGENDARY")
    }

    /// 记一次选牌。
    ///
    /// 同一选牌事件（同卡 + 同日志时刻）重放只记一次；没有时刻的不去重。
    pub fn add_pick(&mut self, card_id: &str, name: &str, ts: Option<i64>) {
        self.note_run_activity();
        self.finish_contains();
        let safe_card_id = clip(card_id, 128);
        if safe_card_id.is_empty() {
            return;
        }
        let event = ts.filter(|t| *t > 0).map(|t| (safe_card_id.clone(), t));
        if let (Some(ev), Some(idx)) = (event.as_ref(), self.current_index()) {
            if self
                .pick_events
                .get(&self.runs[idx].id)
                .is_some_and(|seen| seen.contains(ev))
            {
                return;
            }
        }
        self.add_pick_unique(safe_card_id, name, ts);
        // 记在实际收下这张牌的轮次上（可能是刚兜底新建的那一轮）
        if let (Some(ev), Some(idx)) = (event, self.current_index()) {
            let id = self.runs[idx].id.clone();
            self.pick_events.entry(id).or_default().insert(ev);
        }
    }

    /// [`Self::add_pick`] 去重之后的本体（传说团队预览缓冲 / 直接落盘）。
    fn add_pick_unique(&mut self, safe_card_id: String, name: &str, ts: Option<i64>) {
        // 卡库未就绪时无法识别传说：直接落盘，待卡库就绪后的折叠（set_rarity_of）纠正
        if self.rarity_of.is_some() && self.is_legendary(&safe_card_id) {
            if self.current_index().is_none() {
                self.begin_run(None, ts, false);
            }
            self.legendary_browse.push(ArenaPick {
                card_id: safe_card_id,
                name: clip(name, 500),
            });
            if self.legendary_browse.len() > 40 {
                let drop = self.legendary_browse.len() - 40;
                self.legendary_browse.drain(..drop);
            }
            return;
        }
        self.commit_legendary_browse();
        if self.current_index().is_none() {
            self.begin_run(None, ts, false);
        }
        self.push_pick_raw(&safe_card_id, name, None);
    }

    /// 直接写入当前 run（已过团队预览判断）。不按稀有度卡张数。
    fn push_pick_raw(&mut self, card_id: &str, name: &str, ts: Option<i64>) {
        // 不用 begin_run：避免再次 commit_legendary_browse 打断正在结算的缓冲
        let index = match self.current_index() {
            Some(i) => i,
            None => {
                let id = self.append_run(None, ts);
                self.persist();
                match self.runs.iter().position(|r| r.id == id) {
                    Some(i) => i,
                    None => return,
                }
            }
        };
        let safe_card_id = clip(card_id, 128);
        if safe_card_id.is_empty() || self.runs[index].picks.len() >= MAX_PICKS_PER_RUN {
            return;
        }
        self.consume_live_offer(&safe_card_id);
        // 冷启动追赶可能赶在卡库就绪之前，读不到稀有度：记下该轮，set_rarity_of 后补做折叠
        if self.catching_up
            && self
                .rarity_of
                .as_ref()
                .is_none_or(|r| r.rarity_of(&safe_card_id).is_none())
        {
            let id = self.runs[index].id.clone();
            self.rarity_blind_run_ids.insert(id);
        }
        self.runs[index].picks.push(ArenaPick {
            card_id: safe_card_id,
            name: clip(name, 500),
        });
        self.persist();
    }

    /// 把缓冲中的传说团队预览结算为「最后确认的那一队」。
    ///
    /// 「最后确认」= 缓冲里最后一次 `Client chooses`：点开查看也会打这一行，确认按钮选的就是正在查看的那一组
    /// （真机 `BE_227 → TIME_435 → BE_227` 只记 `BE_227`）。
    ///
    /// 真机缺陷 #13：本轮还没有选牌（传说组那一步）时，子卡依次取当拍映射 → 本轮最近一次见到的传说组候选 →
    /// 本机「传说 → 组卡」表；只看过同一组（一次或多次）也按面卡 + 子卡结算。轮次中段的连续传说都是实际选牌，
    /// 逐张保留，也不再按面卡展开团队。
    pub fn commit_legendary_browse(&mut self) {
        if self.legendary_browse.is_empty() {
            return;
        }
        let buffered = std::mem::take(&mut self.legendary_browse);
        let unique: IndexSet<&str> = buffered.iter().map(|p| p.card_id.as_str()).collect();
        let first_step = self
            .current_index()
            .is_none_or(|i| self.runs[i].picks.is_empty());
        let step_members = buffered
            .last()
            .filter(|_| first_step)
            .and_then(|face| self.legendary_step_members(&face.card_id));
        if first_step && (unique.len() >= 2 || step_members.is_some()) {
            let Some(face) = buffered.last().cloned() else {
                return;
            };
            self.push_pick_raw(&face.card_id, &face.name, None);
            let members = step_members
                .or_else(|| {
                    self.package_members_of
                        .as_ref()
                        .and_then(|p| p.members_of(&face.card_id))
                })
                .unwrap_or_default();
            // 每轮至多一次：传说组结算结果（下一轮真机据此判定子卡是否展开）
            tracing::info!(
                "[arena] 传说组结算：面卡 {} · 子卡 {} 张 · 预览 {} 次",
                face.card_id,
                members.len(),
                buffered.len()
            );
            for id in members {
                if id.is_empty() || id == face.card_id {
                    continue;
                }
                self.push_pick_raw(&id, "", None);
            }
            return;
        }
        for p in buffered {
            self.push_pick_raw(&p.card_id, &p.name, None);
        }
    }

    /// 重抽开始：当前 run 置位 `redrafting`（快照替换牌集时自动清除），
    /// 并永久标记 `redrafted`（供开局码重抽守卫使用，只在 `reset_picks` 重放时删掉）。
    pub fn begin_redraft(&mut self, ts: Option<i64>) {
        self.note_run_activity();
        self.commit_legendary_browse();
        self.finish_contains();
        let index = match self.current_index() {
            Some(i) => i,
            None => {
                let id = self.begin_run(None, ts, false);
                match self.runs.iter().position(|r| r.id == id) {
                    Some(i) => i,
                    None => return,
                }
            }
        };
        self.runs[index].mode = Some(ArenaMode::Underground);
        self.runs[index].redrafted = Some(true);
        if self.runs[index].redrafting == Some(true) {
            self.persist();
            return;
        }
        self.reset_live_offer();
        self.runs[index].redrafting = Some(true);
        self.persist();
    }

    /// 对局 `gameType` 回写轮次模式。
    ///
    /// 给了 `match_ts` 时按时间窗定位轮次（与 W/L 归档同口径），
    /// 冷启动 catchup 重放历史对局也能回写；早于首轮的对局不落任何轮。
    pub fn set_current_mode(&mut self, mode: ArenaMode, match_ts: Option<i64>) -> bool {
        let index = match match_ts {
            Some(ts) => {
                let id = self.run_for_match_ts(ts).map(|r| r.id.clone());
                id.and_then(|id| self.runs.iter().position(|r| r.id == id))
            }
            None => self.current_index(),
        };
        let Some(index) = index else { return false };
        if self.runs[index].mode == Some(mode) {
            return false;
        }
        self.runs[index].mode = Some(mode);
        self.persist();
        true
    }

    pub(super) fn set_current_hero_power(&mut self, card_id: &str) -> bool {
        let Some(index) = self.current_index() else {
            return false;
        };
        let power = &mut self.runs[index].hero_power_card_id;
        if power.as_deref() == Some(card_id) {
            return false;
        }
        *power = Some(card_id.to_owned());
        self.persist();
        true
    }

    /// UI 显式选择轮次模式；以 run id 定位，避免异步点击误改后来新建的轮次。
    pub fn set_run_mode(&mut self, run_id: &str, mode: ArenaMode) -> SetRunModeResult {
        let Some(index) = self.runs.iter().position(|item| item.id == run_id) else {
            return SetRunModeResult::NotFound;
        };
        if self.runs[index].mode == Some(mode) {
            return SetRunModeResult::Unchanged;
        }
        self.runs[index].mode = Some(mode);
        self.persist();
        SetRunModeResult::Ok
    }

    /// 写入一轮的胜负固化快照（由 hm-app 在竞技场对局落库后按活动集现算的结果调用，
    /// 「只增不减」的判定在 [`crate::arena::runs::arena_run_tally_update`]）。
    ///
    /// 以 run id 定位；找不到或没变化返回 `false`（不置脏）。
    pub fn set_run_tally(&mut self, run_id: &str, tally: ArenaRunTally) -> bool {
        let Some(index) = self.runs.iter().position(|item| item.id == run_id) else {
            return false;
        };
        if self.runs[index].tally.as_ref() == Some(&tally) {
            return false;
        }
        self.runs[index].tally = Some(tally);
        self.persist();
        true
    }

    /// 清掉全部轮次的胜负固化快照（「清除全部战绩」成功之后调）；返回清掉的轮数。
    ///
    /// 用户裁决：清除全部战绩时竞技场轮次的胜负一并清零——活动集已空，取数回到现算即 0-0。
    /// 撤销清除时一并恢复：清除前的标准备份包带着 `arena.json`（`hm_data::fs::backup::PRE_CLEAR_BACKUP_FILES`），
    /// 撤销换回的就是清除前的快照。
    pub fn clear_run_tallies(&mut self) -> usize {
        let mut cleared = 0;
        for run in &mut self.runs {
            if run.tally.take().is_some() {
                cleared += 1;
            }
        }
        if cleared > 0 {
            self.persist();
        }
        cleared
    }

    /* ─────────────────────── 牌集快照（contains） ─────────────────────── */

    /// 开始一批牌集快照。
    ///
    /// 新批次会显式提交上一批；`run_key` 供调用方把仅有快照的恢复日志绑定到稳定轮次。
    pub fn begin_contains(
        &mut self,
        run_key: Option<&str>,
        related_run_key: Option<&str>,
        ts: Option<i64>,
    ) {
        self.note_run_activity();
        self.commit_legendary_browse();
        self.finish_contains();
        self.staging_ts = ts;
        let key = run_key.map(str::trim).filter(|k| !k.is_empty());
        if let Some(key) = key {
            if let Some(keyed) = self.find_by_key(key) {
                // 先记住目标 id：下面可能删掉一个匿名 run，下标会前移
                let keyed_id = self.runs[keyed].id.clone();
                let cur = self.current_index();
                // 只有快照头、没有 OnBegin 的恢复日志会先由 hero 事件建一个匿名 run。
                // 若稳定键已存在，把这个瞬时匿名 run 合回原轮次，避免重放留下空重复轮次。
                if let Some(cur) = cur {
                    let mergeable = cur != keyed
                        && self.runs[cur].run_key.is_none()
                        && self.runs[cur].deck.is_none()
                        && self.runs[cur].redrafting.is_none();
                    if mergeable {
                        let hero = self.runs[cur].hero_card_id.clone();
                        let picks = std::mem::take(&mut self.runs[cur].picks);
                        if let Some(hero) = hero {
                            self.runs[keyed].hero_card_id = Some(hero);
                        }
                        if !picks.is_empty() {
                            self.runs[keyed].picks.extend(picks);
                        }
                        self.runs.remove(cur);
                    }
                }
                self.staging_run_id = Some(keyed_id);
            } else {
                let cur = self.current_index();
                let related = related_run_key
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .and_then(|k| self.find_by_key(k));
                if let Some(related) = related {
                    if !Self::has_run_key(&self.runs[related], key) {
                        let aliases = self.runs[related]
                            .run_key_aliases
                            .get_or_insert_with(Vec::new);
                        aliases.push(key.to_string());
                        self.persist();
                    }
                    self.staging_run_id = Some(self.runs[related].id.clone());
                } else if let Some(cur) = cur {
                    if self.runs[cur].run_key.is_none() {
                        self.runs[cur].run_key = Some(key.to_string());
                        self.staging_run_id = Some(self.runs[cur].id.clone());
                        self.persist();
                    } else if !Self::has_run_key(&self.runs[cur], key) {
                        // 无同轮关联证据的新 key 必须新建轮次，不能污染当前 run 的 alias。
                        self.staging_run_id = Some(self.begin_run(Some(key), ts, false));
                    }
                } else {
                    self.staging_run_id = Some(self.begin_run(Some(key), ts, false));
                }
            }
        }
        if self.staging_run_id.is_none() {
            self.staging_run_id = self.current().map(|r| r.id.clone());
        }
        self.pending_ready_snapshot = key
            .and_then(|_| self.staging_run_id.clone())
            .map(|id| (id, Vec::new()));
        self.staging = Some(Vec::new());
        self.flush_pending_queued_decks();
    }

    /// 追加快照中的一张牌。
    pub fn add_contains(&mut self, card_id: &str) {
        if self.staging.is_none() {
            if let Some((id, prefix)) = &mut self.pending_ready_snapshot {
                self.staging_run_id = Some(id.clone());
                self.staging = Some(std::mem::take(prefix));
            }
        }
        let staging = self.staging.get_or_insert_with(Vec::new);
        let safe = clip(card_id, 128);
        if !safe.is_empty() && staging.len() < 100 {
            staging.push(safe);
        }
    }

    /// 显式结束当前 contains 批次并写入权威牌集。
    ///
    /// 重抽：整表替换（空批次会清空旧 deck/picks），并结束 `redrafting`。
    /// 非重抽：按 [`merge_arena_snapshot_counts`] 合并——空快照保留旧牌组；
    /// 非空则张数只升不降、不删未列出的牌。**合并语义只在这条路径使用**。
    pub fn finish_contains(&mut self) {
        let Some(ids) = self.staging.take() else {
            return;
        };
        let staging_ts = self.staging_ts.take();
        let run_index = self
            .staging_run_id
            .clone()
            .and_then(|id| self.runs.iter().position(|item| item.id == id));
        if let Some(index) = run_index {
            let id = self.runs[index].id.clone();
            if !self.mode_run_ids.contains(&id) {
                self.mode_run_ids.push(id);
            }
        }
        self.staging_run_id = None;
        // 日志快照是权威来源：没有可绑定的轮次时兜底新建（内存侧车路径不建轮）。
        // 空快照没有牌可写，不建：建了只是一个没落盘的空轮次，列表里多一轮、重启后又没了。
        let target = run_index.or_else(|| self.current_index());
        let replace = target.is_some_and(|i| self.runs[i].redrafting == Some(true));
        let run_id = run_index.map(|i| self.runs[i].id.clone());
        self.apply_authoritative_card_ids(
            &ids,
            AuthoritativeDeckOpts {
                run_id: run_id.as_deref(),
                ts: staging_ts,
                clear_redrafting: true,
                create_run: !ids.is_empty(),
                replace,
            },
        );
        self.flush_pending_queued_decks();
        if let Some((_, prefix)) = &mut self.pending_ready_snapshot {
            *prefix = ids;
        }
    }

    pub(super) fn end_log_session(&mut self) {
        self.finish_contains();
        self.set_draft_mode(None);
        // Unknown mode accepts offers on startup, but a previous session's offer is stale.
        self.reset_live_offer();
        self.mode_run_ids.clear();
        self.last_mode_signal = None;
    }

    /// 用权威 cardId 列表写入 run 的 `deck`，并按数量对齐 `picks`。
    /// 返回是否写入。
    ///
    /// 开关见 [`AuthoritativeDeckOpts`]：`replace` 整表替换，错一帧下一帧即纠正，
    /// 只有 `finish_contains` 的非重抽快照走合并；`create_run = false` 时不新建轮次——
    /// 侧车每帧调用，无进行中轮次时建幽灵轮会截胡后续 `add_pick`。
    pub fn apply_authoritative_card_ids(
        &mut self,
        ids: &[String],
        opts: AuthoritativeDeckOpts<'_>,
    ) -> bool {
        let AuthoritativeDeckOpts {
            run_id,
            ts,
            clear_redrafting,
            create_run,
            replace,
        } = opts;
        let mut index = run_id.and_then(|id| self.runs.iter().position(|r| r.id == id));
        if index.is_none() {
            index = self.current_index();
        }
        let index = match index {
            Some(i) => i,
            None => {
                if !create_run {
                    return false;
                }
                let id = self.append_run(None, ts);
                match self.runs.iter().position(|r| r.id == id) {
                    Some(i) => i,
                    None => return false,
                }
            }
        };
        let mut incoming: IndexMap<String, i64> = IndexMap::new();
        for id in ids
            .iter()
            .map(|id| clip(id, 128))
            .filter(|id| !id.is_empty())
            .take(100)
        {
            *incoming.entry(id).or_insert(0) += 1;
        }
        // 轮次存并入前的主牌区。侧车 / 重抽快照的牌表带不带贝阿特丽克丝组卡并入的复制
        // 还待真机确认——带着的先剥掉，两种口径的同一副牌写进来是同一份，不来回翻
        if let Some(sideboards) = self.runs[index]
            .sideboards
            .as_deref()
            .filter(|s| s.iter().any(|e| e.merge_copies.is_some()))
        {
            let rows: Vec<ArenaDeckEntry> = incoming
                .iter()
                .map(|(card_id, count)| ArenaDeckEntry {
                    card_id: card_id.clone(),
                    count: *count,
                })
                .collect();
            incoming = strip_merged_sideboard_copies(&rows, sideboards)
                .into_iter()
                .map(|row| (row.card_id, row.count))
                .collect();
        }
        let counts =
            merge_arena_snapshot_counts(&incoming, self.runs[index].deck.as_deref(), replace);
        let next_deck: Vec<ArenaDeckEntry> = counts
            .iter()
            .map(|(card_id, count)| ArenaDeckEntry {
                card_id: card_id.clone(),
                count: *count,
            })
            .collect();
        let fingerprint = |deck: &[ArenaDeckEntry]| {
            deck.iter()
                .map(|d| format!("{}x{}", d.card_id, d.count))
                .collect::<Vec<_>>()
                .join("|")
        };
        let prev_fp = fingerprint(self.runs[index].deck.as_deref().unwrap_or_default());
        let next_fp = fingerprint(&next_deck);
        // 快照是权威牌集：按数量裁掉不在牌集中的 picks，再把缺失的补到尾部。
        let mut budget = counts.clone();
        let mut next_picks: Vec<ArenaPick> = Vec::new();
        for pick in &self.runs[index].picks {
            let left = budget.get(&pick.card_id).copied().unwrap_or(0);
            if left <= 0 {
                continue;
            }
            budget.insert(pick.card_id.clone(), left - 1);
            next_picks.push(pick.clone());
        }
        for (card_id, left) in &budget {
            let mut i = 0;
            while i < *left && next_picks.len() < MAX_PICKS_PER_RUN {
                next_picks.push(ArenaPick {
                    card_id: card_id.clone(),
                    name: String::new(),
                });
                i += 1;
            }
        }
        let picks_same = next_picks.len() == self.runs[index].picks.len()
            && next_picks
                .iter()
                .zip(&self.runs[index].picks)
                .all(|(a, b)| a.card_id == b.card_id);
        let cleared_redraft = clear_redrafting && self.runs[index].redrafting == Some(true);
        if prev_fp == next_fp && picks_same && !cleared_redraft {
            return false;
        }
        self.runs[index].deck = Some(next_deck);
        self.runs[index].picks = next_picks;
        if cleared_redraft {
            self.runs[index].redrafting = None;
        }
        self.persist();
        true
    }

    /// 按 Firestone slots（cardId × count）写入权威牌集。
    ///
    /// 这条路径从不兜底建轮（`opts.create_run` 被忽略，按假处理）。
    pub fn apply_authoritative_slots(
        &mut self,
        slots: &[ArenaDeckEntry],
        opts: AuthoritativeDeckOpts<'_>,
    ) -> bool {
        let mut ids: Vec<String> = Vec::new();
        for s in slots {
            let id = clip(&s.card_id, 128);
            if id.is_empty() {
                continue;
            }
            let n = s.count.clamp(0, 30);
            let mut i = 0;
            while i < n && ids.len() < 100 {
                ids.push(id.clone());
                i += 1;
            }
        }
        self.apply_authoritative_card_ids(
            &ids,
            AuthoritativeDeckOpts {
                ts: None,
                create_run: false,
                ..opts
            },
        )
    }

    /* ─────────────────────── Decks.log 开局码 ─────────────────────── */

    /// 记下某个 Draft Deck ID 排队时用的开局卡组码。
    ///
    /// **只存码，不解牌**——因此卡库未就绪时也能用。
    pub fn note_queued_arena_deck_code(&mut self, deck_id: &str, code: &str) -> bool {
        let id = deck_id.trim();
        let deck_code = code.trim();
        if id.is_empty() || deck_code.is_empty() {
            return false;
        }
        self.pending_queued_codes
            .insert(id.to_string(), deck_code.to_string());
        if self.pending_queued_codes.len() > MAX_PENDING_QUEUED_CODES {
            self.pending_queued_codes.shift_remove_index(0);
        }
        self.flush_pending_queued_codes()
    }

    /// 把挂起的开局码落到对应轮次；同一码不重复追加，超过上限丢最旧。
    fn flush_pending_queued_codes(&mut self) -> bool {
        if self.pending_queued_codes.is_empty() {
            return false;
        }
        let mut any = false;
        let snapshot: Vec<(String, String)> = self
            .pending_queued_codes
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (deck_id, code) in snapshot {
            let key = format!("draft:{deck_id}");
            let Some(index) = self.find_by_key(&key) else {
                continue;
            };
            self.pending_queued_codes.shift_remove(&deck_id);
            let codes = self.runs[index].deck_codes.get_or_insert_with(Vec::new);
            if codes.contains(&code) {
                continue;
            }
            codes.push(code);
            if codes.len() > ARENA_RUN_MAX_DECK_CODES {
                let drop = codes.len() - ARENA_RUN_MAX_DECK_CODES;
                codes.drain(..drop);
            }
            any = true;
        }
        if any {
            self.persist();
        }
        any
    }

    /// 竞技场开局码 → 轮次：先记码（不依赖卡库），
    /// 解码完整就整表替换（[`Self::apply_queued_arena_deck`]），不完整挂起等重投。
    ///
    /// 解码在调用方做（[`super::deck_sync::decode_arena_deckstring`]，要读卡库）：
    /// 卡库读锁不在本存储的锁里取。
    pub fn bind_decoded_arena_deck(
        &mut self,
        deck_id: &str,
        code: &str,
        decoded: &ArenaDeckDecode,
    ) -> bool {
        let id = deck_id.trim();
        let deck_code = code.trim();
        if id.is_empty() || deck_code.is_empty() {
            return false;
        }
        let noted = self.note_queued_arena_deck_code(id, deck_code);
        if !decoded.complete {
            if !self.undecoded_queued_codes.contains_key(id)
                && self.undecoded_queued_codes.len() >= MAX_PENDING_QUEUED_CODES
            {
                self.undecoded_queued_codes.shift_remove_index(0);
            }
            self.undecoded_queued_codes
                .insert(id.to_string(), deck_code.to_string());
            return noted;
        }
        self.undecoded_queued_codes.shift_remove(id);
        // 备牌区随同一条开局码挂起，主牌区落到轮次上时一起写
        if decoded.slots.is_empty() {
            self.pending_queued_sideboards.shift_remove(id);
        } else {
            self.pending_queued_sideboards
                .insert(id.to_string(), decoded.sideboards.clone());
        }
        self.apply_queued_arena_deck(id, &decoded.slots) || noted
    }

    /// 还没解全的开局码，供重投使用。
    #[must_use]
    pub fn undecoded_queued_codes(&self) -> Vec<(String, String)> {
        self.undecoded_queued_codes
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// 已解出的开局码牌集。
    pub fn apply_queued_arena_deck(&mut self, deck_id: &str, slots: &[ArenaDeckEntry]) -> bool {
        let id = deck_id.trim();
        if id.is_empty() || slots.is_empty() {
            return false;
        }
        self.pending_queued_slots
            .insert(id.to_string(), slots.to_vec());
        self.flush_pending_queued_decks()
    }

    /// 把已解出的开局码牌集整表落到 `draft:<Deck ID>` 轮次。
    ///
    /// - `redrafting` 期间保持挂起，等重抽快照落地后再冲刷；
    /// - **重抽守卫**：轮次重抽过且已有牌组时，开局码必须按张数覆盖当前牌组
    ///   （只允许补复份 / 补全）；否则是重抽前的陈旧开局码，直接丢弃，
    ///   不得把换掉的牌加回来。
    pub fn flush_pending_queued_decks(&mut self) -> bool {
        // 开局码与牌集来自同一条 Decks.log 记录，冲刷时机一致
        let codes_written = self.flush_pending_queued_codes();
        if self.pending_queued_slots.is_empty() {
            return codes_written;
        }
        let mut any = false;
        let snapshot: Vec<(String, Vec<ArenaDeckEntry>)> = self
            .pending_queued_slots
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (deck_id, slots) in snapshot {
            let key = format!("draft:{deck_id}");
            let Some(index) = self.find_by_key(&key) else {
                continue;
            };
            if self.runs[index].redrafting == Some(true) {
                continue;
            }
            self.pending_queued_slots.shift_remove(&deck_id);
            let sideboards = self.pending_queued_sideboards.shift_remove(&deck_id);
            let run = &self.runs[index];
            // 守卫按并入前的主牌区比对——开局码的 `slots` 只有主牌区，轮次牌集若带着
            // 贝阿特丽克丝组卡并入的复制（侧车 / 重抽快照口径待真机，或备牌区尚未知时写进来的）
            // 先剥掉，否则重抽后的新码会因「少 10 张并入牌」被误判成陈旧码丢掉
            let merge_ctx: &[ArenaSideboardEntry] = run
                .sideboards
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(sideboards.as_deref())
                .unwrap_or_default();
            let existing_main =
                strip_merged_sideboard_copies(run.deck.as_deref().unwrap_or_default(), merge_ctx);
            let stale = run.redrafted == Some(true)
                && run.deck.as_ref().is_some_and(|d| !d.is_empty())
                && !deckstring_covers_deck(&slots, Some(existing_main.as_slice()));
            if stale {
                continue;
            }
            // 只有带着解码结果来的（bind_decoded_arena_deck）才改备牌区；
            // 直接投主牌区的旧入口（apply_queued_arena_deck）不碰它
            if let Some(sideboards) = sideboards {
                let next = (!sideboards.is_empty()).then_some(sideboards);
                if self.runs[index].sideboards != next {
                    self.runs[index].sideboards = next;
                    self.persist();
                    any = true;
                }
            }
            let run = &self.runs[index];
            let run_id = run.id.clone();
            let opts = AuthoritativeDeckOpts {
                run_id: Some(&run_id),
                ts: None,
                clear_redrafting: false,
                create_run: false,
                replace: true,
            };
            if self.apply_authoritative_slots(&slots, opts) {
                any = true;
            }
        }
        any || codes_written
    }

    /* ─────────────────────── 稀有度 / 追赶 ─────────────────────── */

    /// 卡库就绪后注入 / 更新稀有度查询，并裁剪已有选牌。
    pub fn set_rarity_of(&mut self, rarity_of: Option<Arc<dyn RarityLookup>>) -> bool {
        self.rarity_of = rarity_of;
        if self.rarity_of.is_none() {
            return false;
        }
        // 先补做追赶期缺失的团队预览折叠，再走常规规范化
        let renormalized = self.renormalize_rarity_blind_runs();
        self.normalize_all_picks() || renormalized
    }

    /// 内存侧车礼包表：面卡 id → 子卡 id 列表。
    pub fn set_package_members_of(&mut self, lookup: Option<Arc<dyn PackageMembers>>) {
        self.package_members_of = lookup;
    }

    /// 记下本轮最近一次见到的传说组候选（真机缺陷 #13）：恰好三张候选 + 三组礼包、且至少一组有子卡的帧才算。
    /// 记在当前轮次名下，换轮自动失效；没有轮次时不记。
    pub fn note_recent_packages(&mut self, choices: &[String], packages: &[Vec<String>]) {
        if choices.len() != 3 || packages.len() != 3 || packages.iter().all(Vec::is_empty) {
            return;
        }
        let Some(index) = self.current_index() else {
            return;
        };
        let map = choices
            .iter()
            .zip(packages)
            .filter(|(_, members)| !members.is_empty())
            .map(|(face, members)| (face.clone(), members.clone()))
            .collect();
        self.recent_packages = Some((self.runs[index].id.clone(), map));
    }

    /// 传说组那一步的面卡 → 子卡：当拍映射 → 本轮最近一次见到的候选 → 本机「传说 → 组卡」表；都没有 `None`。
    fn legendary_step_members(&self, face: &str) -> Option<Vec<String>> {
        let run_id = self.current_index().map(|i| self.runs[i].id.as_str());
        self.package_members_of
            .as_ref()
            .and_then(|p| p.members_of(face))
            .filter(|m| !m.is_empty())
            .or_else(|| {
                self.recent_packages
                    .as_ref()
                    .filter(|(id, _)| Some(id.as_str()) == run_id)
                    .and_then(|(_, map)| map.get(face).cloned())
            })
            .or_else(|| {
                self.packages
                    .index()
                    .members_of(face)
                    .map(<[String]>::to_vec)
            })
            .filter(|m| !m.is_empty())
    }

    /// 冷启动追赶期读不到稀有度的轮次：卡库就绪后按同口径补折叠。
    fn renormalize_rarity_blind_runs(&mut self) -> bool {
        let Some(rarity) = self.rarity_of.clone() else {
            return false;
        };
        if self.rarity_blind_run_ids.is_empty() {
            return false;
        }
        let mut changed = false;
        for run in &mut self.runs {
            if !self.rarity_blind_run_ids.contains(&run.id) {
                continue;
            }
            let next = normalize_arena_picks(&run.picks, rarity.as_ref(), None, true);
            if next.len() != run.picks.len()
                || next
                    .iter()
                    .zip(&run.picks)
                    .any(|(a, b)| a.card_id != b.card_id)
            {
                run.picks = next;
                changed = true;
            }
        }
        self.rarity_blind_run_ids.clear();
        if changed {
            self.persist();
        }
        changed
    }

    /// 对全部 run 折叠传说团队预览；不限制张数。
    /// 有改动则落盘并返回 true。
    pub fn normalize_all_picks(&mut self) -> bool {
        let Some(rarity) = self.rarity_of.clone() else {
            return false;
        };
        self.commit_legendary_browse();
        let mut changed = false;
        for run in &mut self.runs {
            let next = normalize_arena_picks(&run.picks, rarity.as_ref(), None, false);
            if next.len() != run.picks.len()
                || next
                    .iter()
                    .zip(&run.picks)
                    .any(|(a, b)| a.card_id != b.card_id)
            {
                run.picks = next;
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
        changed
    }

    /// 标记接下来的事件是否来自冷启动追赶（`catchup = true`）。
    ///
    /// 追赶期可能赶在卡库就绪之前：读不到稀有度的选牌要登记，卡库就绪后
    /// [`ArenaStore::set_rarity_of`] 按同口径补做传说团队预览折叠。调用方处理完这批事件要置回 `false`。
    pub fn set_catching_up(&mut self, catching_up: bool) {
        self.catching_up = catching_up;
    }

    /* ─────────────────────── 清理 / 落盘 ─────────────────────── */

    /// 立即同步写盘并结算所有缓冲；「传说 → 组卡」表一并落盘。
    pub fn flush(&mut self) -> bool {
        self.commit_legendary_browse();
        self.finish_contains();
        let runs_ok = if self.dirty { self.write_now() } else { true };
        let packages_ok = self.packages.flush();
        runs_ok && packages_ok
    }

    /// 「传说 → 组卡」表锁内取快照，与轮次共用宿主的竞技场落盘闸。
    pub fn begin_flush_packages(&self) -> super::packages::ArenaPackageFlushStep {
        self.packages.begin_flush()
    }

    pub fn finish_flush_packages(
        &mut self,
        revision: u64,
        result: Result<(), crate::fs::FsError>,
    ) -> bool {
        self.packages.finish_flush(revision, result)
    }

    /// 是否有未落盘的改动（含「传说 → 组卡」表）。
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty || self.packages.is_dirty()
    }

    /// 是否处于拒写模式（读盘失败 / 损坏档案没能留底）：此时 [`ArenaStore::flush`] 返回
    /// `false` 是在保护盘上原文件，不是写失败（备份前冲刷据此区分）。
    #[must_use]
    pub fn write_blocked(&self) -> bool {
        self.load_failed || self.snapshot_unprotected
    }

    fn persist(&mut self) {
        self.dirty = true;
        self.rev = self.rev.wrapping_add(1);
        if self.persist_debounce_ms == 0 {
            self.write_now();
        }
        // 非 0：只置脏，由 hm-app 在事件循环里择机 flush（见模块文档）
    }

    fn write_now(&mut self) -> bool {
        // 未成功加载原存档、或损坏档案没能留下备份时，禁止以空 / 部分内存覆盖它；
        // 留待下次启动恢复，用户也还能从原文件 / .corrupt-<ts> 里捞回历史轮次。
        if self.load_failed || self.snapshot_unprotected {
            return false;
        }
        let result = write_json_atomic(
            &self.file,
            &ArenaFile { runs: &self.runs },
            Some(1),
            AtomicWriteOptions::durable(),
        );
        let rev = self.rev;
        self.finish_flush(rev, result)
    }

    /// 锁内那一半：结算缓冲（传说团队预览、牌集快照），轮次有脏数据就取一份快照作
    /// 落盘作业。写盘本身在调用方的 `arena` 锁外（[`ArenaFlushJob::write`]），结论交回
    /// [`ArenaStore::finish_flush`]。「传说 → 组卡」表另走 [`ArenaStore::begin_flush_packages`]。
    ///
    /// 快照是整份克隆（500 轮量级是一次内存拷贝，远小于缩进序列化 + 三次 fsync）。
    pub fn begin_flush(&mut self) -> ArenaFlushBegin {
        let before = self.rev;
        self.commit_legendary_browse();
        self.finish_contains();
        let settled = self.rev != before;
        let step = if !self.dirty {
            ArenaFlushStep::Clean
        } else if self.load_failed || self.snapshot_unprotected {
            ArenaFlushStep::Blocked
        } else {
            ArenaFlushStep::Write(ArenaFlushJob {
                file: self.file.clone(),
                runs: self.runs.clone(),
                rev: self.rev,
            })
        };
        ArenaFlushBegin { step, settled }
    }

    /// 锁内记账：`rev` 是作业写的那一版。成功时只有「写的就是当前这一版」才清脏标记
    /// （锁外写盘期间又来的改动留给下一次）；失败记 issue（首次 warn）。返回这次写成了没有。
    pub fn finish_flush(&mut self, rev: u64, result: Result<(), crate::fs::FsError>) -> bool {
        match result {
            Ok(()) => {
                if self.rev == rev {
                    self.dirty = false;
                }
                self.clear_issue(StoreIssueKind::PersistFailed);
                self.persist_warned = false;
                true
            }
            Err(error) => {
                let text = error.to_string();
                self.dirty = true;
                self.note_issue(
                    StoreIssueKind::PersistFailed,
                    None,
                    None,
                    None,
                    None,
                    Some(error.host_error()),
                );
                if !self.persist_warned {
                    self.persist_warned = true;
                    tracing::warn!("[arena] persist failed: {text}");
                }
                false
            }
        }
    }
}

impl Drop for ArenaStore {
    /// 析构时尽力把缓冲落盘。
    fn drop(&mut self) {
        self.flush();
    }
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opts() -> ArenaStoreOptions {
        ArenaStoreOptions {
            persist_debounce_ms: 0,
            clock: Clock::Fixed(1_789_819_200_000),
            rarity_of: None,
        }
    }

    /// `SetDraftMode - REDRAFTING` 不清直播三选一（重抽的 5 抓照样评分），
    /// 其它非选秀 mode（做好准备 / 奖励 / 无选秀）照旧清掉。
    #[test]
    fn redrafting_mode_keeps_the_live_offer() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.set_live_offer(
            ArenaOfferSignature::default(),
            Some(ArenaOfferVM::default()),
        );
        store.set_draft_mode(Some("REDRAFTING"));
        assert!(store.live_offer().is_some(), "重抽期不得清掉三选一");
        store.set_draft_mode(Some("ACTIVE_DRAFT_DECK"));
        assert!(store.live_offer().is_none());
    }

    /// `SetDraftMode - REDRAFTING` 同时是重抽开始的冗余信号——客户端不打
    /// `OnRedraftBegin` 时，重抽快照仍要整表替换（`redrafting` 置位）。
    #[test]
    fn redrafting_mode_begins_a_redraft() {
        use crate::arena::events::ArenaEvent;
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        crate::arena::wiring::apply_arena_event(
            &mut store,
            &ArenaEvent::Mode {
                mode: "REDRAFTING".into(),
                ts: Some(200),
            },
            false,
        );
        let run = store.current().expect("轮次");
        assert_eq!(run.redrafting, Some(true));
        assert_eq!(run.redrafted, Some(true));
        assert_eq!(run.mode, Some(ArenaMode::Underground));
        assert_eq!(store.draft_mode(), Some("REDRAFTING"));
    }

    /// `LEG_*` 传说，其余普通。
    #[derive(Debug)]
    struct Rarity;
    impl RarityLookup for Rarity {
        fn rarity_of(&self, card_id: &str) -> Option<String> {
            Some(
                if card_id.starts_with("LEG_") {
                    "LEGENDARY"
                } else {
                    "COMMON"
                }
                .to_string(),
            )
        }
    }

    /// 现行竞技场**不限张数**（真实夹具牌组里有 CAP_105×3）。旧实现按构筑规则
    /// 卡「传说 1、其余 2」：权威牌组到达之前第三张被吞，`clamp_all_picks` 还把历史裁回 2 张。
    #[test]
    fn arena_picks_are_not_capped_by_rarity() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(
            &dir.path().join("arena.json"),
            ArenaStoreOptions {
                rarity_of: Some(Arc::new(Rarity)),
                ..opts()
            },
        );
        store.begin_run(Some("draft:1"), Some(100), false);
        for (i, id) in [
            "CAP_105", "CAP_105", "CAP_105", "LEG_X", "COM_A", "LEG_X", "LEG_Y", "COM_B",
        ]
        .into_iter()
        .enumerate()
        {
            store.add_pick(id, "", Some(200 + i as i64 * 1000));
        }
        store.commit_legendary_browse();
        let ids: Vec<&str> = store
            .current()
            .expect("轮次")
            .picks
            .iter()
            .map(|p| p.card_id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["CAP_105", "CAP_105", "CAP_105", "LEG_X", "COM_A", "LEG_X", "LEG_Y", "COM_B",],
            "同名复份与轮次中段连续不同传说都照记，不当作开局团队预览"
        );
        assert!(!store.normalize_all_picks(), "规范化不再按张数裁剪");
        assert_eq!(store.current().expect("轮次").picks.len(), 8);
    }

    /// 真机缺陷 #13：传说组那一步（本轮尚无选牌）的子卡退回本轮最近一次见到的候选、再退回本机表；
    /// 只看过一组也展开；别的轮次记下的候选不串用；轮次中段的传说不走退路。
    #[test]
    fn legendary_step_falls_back_to_recent_offer_then_local_book() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(
            &dir.path().join("arena.json"),
            ArenaStoreOptions {
                rarity_of: Some(Arc::new(Rarity)),
                ..opts()
            },
        );
        let choices: Vec<String> = vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()];
        let ids = |store: &ArenaStore| -> Vec<String> {
            store
                .current()
                .expect("轮次")
                .picks
                .iter()
                .map(|p| p.card_id.clone())
                .collect()
        };
        // ① 本轮见过的候选：只看过 LEG_B 一次就确认，结算时当拍映射已清空
        store.begin_run(Some("draft:1"), Some(100), false);
        store.note_recent_packages(
            &choices,
            &[vec!["A_9".into()], vec!["B_1".into(), "B_2".into()], vec![]],
        );
        store.add_pick("LEG_B", "", Some(1_000));
        store.add_pick("COM_X", "", Some(2_000));
        assert_eq!(ids(&store), vec!["LEG_B", "B_1", "B_2", "COM_X"]);

        // ② 换轮：上一轮记下的候选不串用（本机表里没有 LEG_B 的组 → 只记面卡）
        assert!(store.learn_packages(
            &choices,
            &[vec!["A_1".into(), "A_2".into()], vec![], vec![]],
            0
        ));
        store.begin_run(Some("draft:2"), Some(10_000), false);
        store.add_pick("LEG_B", "", Some(11_000));
        store.add_pick("COM_Y", "", Some(12_000));
        assert_eq!(ids(&store), vec!["LEG_B", "COM_Y"]);

        // ③ 又一轮：没见到候选帧（例如中途重启），退回本机表；看过 LEG_B 再确认 LEG_A
        store.begin_run(Some("draft:3"), Some(20_000), false);
        store.add_pick("LEG_B", "", Some(21_000));
        store.add_pick("LEG_A", "", Some(22_000));
        store.add_pick("COM_Z", "", Some(23_000));
        assert_eq!(ids(&store), vec!["LEG_A", "A_1", "A_2", "COM_Z"]);

        // ④ 轮次中段再选到同一张面卡：不走退路，照普通牌记
        store.add_pick("LEG_A", "", Some(24_000));
        store.add_pick("COM_W", "", Some(25_000));
        assert_eq!(
            ids(&store),
            vec!["LEG_A", "A_1", "A_2", "COM_Z", "LEG_A", "COM_W"]
        );
    }

    /// 防重放重复改按事件去重——同一条 `Client chooses`（同卡、同日志时刻）重放两次只记一次，
    /// 不再靠张数上限兜底。
    #[test]
    fn replayed_pick_events_are_deduplicated_by_event() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        let feed = |store: &mut ArenaStore| {
            store.add_pick("CAP_105", "", Some(1_000));
            store.add_pick("CAP_105", "", Some(2_000));
            store.add_pick("CAP_105", "", Some(3_000));
        };
        feed(&mut store);
        feed(&mut store);
        assert_eq!(store.current().expect("轮次").picks.len(), 3, "重放不叠");
        // 整文件 catchup 从 OnBegin 重放（reset_picks）：清空后照样重新记
        store.begin_run(Some("draft:1"), Some(100), true);
        feed(&mut store);
        assert_eq!(store.current().expect("轮次").picks.len(), 3);
        // 没有时间戳的选牌不参与去重
        store.add_pick("CAP_106", "", None);
        store.add_pick("CAP_106", "", None);
        assert_eq!(store.current().expect("轮次").picks.len(), 5);
    }

    /// 根是裸数组（不是 `{ runs }`）按根级损坏处理：改名 `.corrupt-<ts>` 让位、记 Corrupt，
    /// 按空档案继续运行且可以落盘；改名留底失败时拒写，原文件一字不动。
    #[test]
    fn bare_array_root_is_root_corruption() {
        let body = json!([{ "id": "a", "startTs": 1, "picks": [] }]).to_string();
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        std::fs::write(&file, &body).expect("写");
        let mut store = ArenaStore::open(&file, opts());
        assert!(
            store.list().is_empty(),
            "裸数组里的轮次不得被当成合法数据读进来"
        );
        let issues = store.issues();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].kind, StoreIssueKind::Corrupt);
        assert_eq!(
            issues[0].backup.as_deref(),
            Some("arena.json.corrupt-1789819200000")
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("arena.json.corrupt-1789819200000"))
                .expect("留底"),
            body
        );
        assert!(!store.write_blocked(), "已改名留底即可写");
        store.begin_run(Some("draft:1"), Some(5), false);
        assert!(
            std::fs::read_to_string(&file)
                .expect("新档")
                .contains("\"runs\""),
            "新写出的是 {{ runs }} 根"
        );

        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        std::fs::write(&file, &body).expect("写");
        std::fs::create_dir(dir.path().join("arena.json.corrupt-1789819200000")).expect("占位");
        let mut store = ArenaStore::open(&file, opts());
        assert!(store.write_blocked(), "没能留底必须拒写");
        assert_eq!(store.issues()[0].kind, StoreIssueKind::Corrupt);
        store.begin_run(Some("draft:1"), Some(5), false);
        assert!(!store.flush());
        assert_eq!(
            std::fs::read_to_string(&file).expect("读回"),
            body,
            "原文件必须原样保留"
        );
    }

    /// `startTs` 恒写：缺失或为 `null` 的轮次整条丢弃，走元素级损坏——先复制留底，
    /// 再用剩下的轮次重写，并记 Corrupt（丢了几条 / 共几条）。
    #[test]
    fn run_without_start_ts_is_dropped_as_element_corruption() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let body = json!({ "runs": [
            { "id": "a", "startTs": 1, "picks": [] },
            { "id": "missing", "picks": [{ "cardId": "CS2_029", "name": "火球术" }] },
            { "id": "null", "startTs": null, "picks": [] },
        ] })
        .to_string();
        std::fs::write(&file, &body).expect("写");
        let store = ArenaStore::open(&file, opts());
        let ids: Vec<&str> = store.list().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a"]);
        let issue = &store.issues()[0];
        assert_eq!(issue.kind, StoreIssueKind::Corrupt);
        assert_eq!((issue.dropped, issue.total), (Some(2), Some(3)));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("arena.json.corrupt-1789819200000"))
                .expect("留底"),
            body
        );
        let rewritten = std::fs::read_to_string(&file).expect("重写");
        assert!(
            !rewritten.contains("missing") && !rewritten.contains("\"null\""),
            "{rewritten}"
        );
        assert!(!store.write_blocked());
    }

    /// 轮次胜负固化快照是可选字段——没有它照读（`None`，取数走现算）；
    /// 写入后落盘读回一致；坏形状（负数 / 非数 / 缺项 / 全 0）整项丢弃，轮次本身保留。
    #[test]
    fn run_tally_is_optional_and_round_trips() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        std::fs::write(
            &file,
            json!({ "runs": [
                { "id": "old", "startTs": 1, "picks": [] },
                { "id": "neg", "startTs": 2, "picks": [],
                  "tally": { "normalWins": -1, "normalLosses": 0, "undergroundWins": 0, "undergroundLosses": 0 } },
                { "id": "partial", "startTs": 3, "picks": [], "tally": { "normalWins": 2 } },
                { "id": "zero", "startTs": 4, "picks": [],
                  "tally": { "normalWins": 0, "normalLosses": 0, "undergroundWins": 0, "undergroundLosses": 0 } },
                { "id": "text", "startTs": 5, "picks": [], "tally": "3-1" },
            ] })
            .to_string(),
        )
        .expect("写");
        let mut store = ArenaStore::open(&file, opts());
        assert_eq!(store.list().len(), 5, "坏快照不牵连轮次本身");
        assert!(store.list().iter().all(|r| r.tally.is_none()));
        let tally = ArenaRunTally {
            normal_wins: 3,
            normal_losses: 2,
            underground_wins: 0,
            underground_losses: 0,
        };
        assert!(store.set_run_tally("old", tally.clone()));
        assert!(!store.set_run_tally("old", tally.clone()), "没变不置脏");
        assert!(!store.set_run_tally("missing", tally.clone()), "找不到轮次");
        store.flush();
        let text = std::fs::read_to_string(&file).expect("读回");
        assert!(
            text.contains("\"normalWins\": 3"),
            "盘上按 camelCase 写出快照：{text}"
        );
        let reopened = ArenaStore::open(&file, opts());
        let old = reopened
            .list()
            .iter()
            .find(|r| r.id == "old")
            .expect("轮次");
        assert_eq!(old.tally.as_ref(), Some(&tally));
        assert!(reopened
            .list()
            .iter()
            .filter(|r| r.id != "old")
            .all(|r| r.tally.is_none()));
    }

    /// 「清除全部战绩」时各轮的胜负固化快照一并清零——`clear_run_tallies`
    /// 清掉每一轮的 `tally`（轮次本身、选牌、模式原样），落盘读回也没有；没有快照可清时不置脏。
    #[test]
    fn clear_run_tallies_drops_every_snapshot_and_persists() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let mut store = ArenaStore::open(&file, opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        store.add_pick("CS2_029", "火球术", Some(110));
        store.begin_run(Some("draft:2"), Some(200), false);
        let ids: Vec<String> = store.list().iter().map(|r| r.id.clone()).collect();
        assert_eq!(ids.len(), 2);
        for (i, id) in ids.iter().enumerate() {
            let tally = ArenaRunTally {
                normal_wins: 3 + i as i64,
                normal_losses: 1,
                underground_wins: 0,
                underground_losses: 0,
            };
            assert!(store.set_run_tally(id, tally));
        }
        store.flush();
        let on_disk = || std::fs::read_to_string(&file).expect("读盘");
        assert!(on_disk().contains("normalWins"), "前提：快照已落盘");
        assert_eq!(store.clear_run_tallies(), 2);
        assert!(store.list().iter().all(|r| r.tally.is_none()));
        // opts() 是立即写：清零当场落盘
        assert!(
            !on_disk().contains("normalWins"),
            "清零要落盘：{}",
            on_disk()
        );
        assert_eq!(store.clear_run_tallies(), 0, "没有快照可清");
        store.flush();
        let reopened = ArenaStore::open(&file, opts());
        assert_eq!(reopened.list().len(), 2, "轮次本身保留");
        assert!(reopened.list().iter().all(|r| r.tally.is_none()));
        assert_eq!(
            reopened
                .list()
                .iter()
                .find(|r| r.id == ids[0])
                .map(|r| r.picks.len()),
            Some(1),
            "选牌不受影响"
        );
    }

    #[test]
    fn element_corruption_backs_up_before_rewriting() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        std::fs::write(
            &file,
            json!({ "runs": [{ "id": "a", "startTs": 1, "picks": [] }, { "nope": 1 }, null] })
                .to_string(),
        )
        .expect("写");
        let store = ArenaStore::open(&file, opts());
        assert_eq!(store.list().len(), 1);
        let issue = &store.issues()[0];
        assert_eq!(issue.kind, StoreIssueKind::Corrupt);
        assert_eq!(issue.dropped, Some(2));
        assert_eq!(issue.total, Some(3));
        assert!(issue.backup.is_some(), "必须先复制备份再重写");
        assert!(dir.path().join("arena.json.corrupt-1789819200000").exists());
    }

    #[test]
    fn invalid_utf8_is_read_lossily_and_backed_up() {
        // 共用读函数改有损解码后，竞技场存档同样不因非法 UTF-8 整会话拒写
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let mut body = br#"{"runs":[{"id":"a","startTs":1,"picks":[],"note":""#.to_vec();
        body.extend_from_slice(&[0xc9, 0xe8]);
        body.extend_from_slice(br#""}]}"#);
        std::fs::write(&file, &body).expect("写");
        let store = ArenaStore::open(&file, opts());
        assert!(!store.snapshot_unprotected);
        assert_eq!(store.list().len(), 1);
        let issue = &store.issues()[0];
        assert_eq!(issue.kind, StoreIssueKind::Corrupt);
        assert_eq!(
            issue.detail.as_deref(),
            Some(crate::fs::INVALID_UTF8_DETAIL)
        );
        assert_eq!(
            std::fs::read(dir.path().join("arena.json.corrupt-1789819200000")).expect("留底"),
            body
        );
    }

    /// 有损读的 `arena.json` 之后不再重写（不打竞技场）时，连开多次只留一份
    /// 同内容备份，更早那份内容不同的备份不被挤掉——旧的私有 `copy_corrupt` 每次新复制一份、只留 5 份。
    #[test]
    fn repeated_lossy_opens_reuse_identical_backup() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let older = dir.path().join("arena.json.corrupt-1600000000000");
        std::fs::write(&older, br#"{"runs":[],"only":"copy"}"#).expect("写旧备份");
        let mut body = br#"{"runs":[],"note":""#.to_vec();
        body.extend_from_slice(&[0xd5, 0xc5]); // GBK
        body.extend_from_slice(br#""}"#);
        std::fs::write(&file, &body).expect("写");
        for i in 0..6_i64 {
            let store = ArenaStore::open(
                &file,
                ArenaStoreOptions {
                    clock: Clock::Fixed(1_700_000_000_000 + i * 60_000),
                    ..opts()
                },
            );
            assert!(!store.write_blocked(), "已留底即可写");
        }
        assert!(older.exists(), "更早的、内容不同的备份不得被挤掉");
        let copies: Vec<String> = std::fs::read_dir(dir.path())
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("arena.json.corrupt-"))
            .collect();
        assert_eq!(copies.len(), 2, "同内容只留一份 + 旧的那份：{copies:?}");
    }

    #[test]
    fn root_corruption_refuses_writes_when_backup_fails() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        std::fs::write(&file, b"{ not json").expect("写");
        // 先占住备份名，让改名备份失败（EEXIST 之外的路径由 rename 覆盖，这里用目录占位）
        std::fs::create_dir(dir.path().join("arena.json.corrupt-1789819200000")).expect("占位");
        let mut store = ArenaStore::open(&file, opts());
        assert!(store.snapshot_unprotected, "没备份成功必须拒写");
        store.begin_run(None, Some(5), false);
        assert!(!store.write_now(), "拒写模式下不得落盘");
        assert_eq!(
            std::fs::read_to_string(&file).expect("读回"),
            "{ not json",
            "原始坏档必须原样保留"
        );
    }

    #[test]
    fn ready_snapshot_identity_survives_persistence_but_not_a_new_context() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        let older = store.begin_run(Some("draft:older"), Some(100), false);
        let newer = store.begin_run(Some("draft:newer"), Some(200), false);
        for (key, has_card, session_change, expected) in [
            (None, true, false, &newer),
            (Some("draft:older"), false, false, &newer),
            (Some("draft:older"), true, true, &newer),
            (Some("draft:older"), true, false, &older),
        ] {
            store.set_draft_mode(Some("NO_ACTIVE_DRAFT"));
            store.begin_contains(key, None, Some(300));
            if has_card {
                store.add_contains("CS2_029");
            }
            let _ = store.begin_flush();
            if has_card && !session_change && key.is_some() {
                store.add_contains("CS2_029");
                let _ = store.begin_flush();
            }
            if session_change {
                store.live_offer = Some(ArenaOfferVM::default());
                store.end_log_session();
                assert!(store.live_offer().is_none());
            }
            store.set_draft_mode(Some("ACTIVE_DRAFT_DECK"));
            store.mark_ready();
            assert_eq!(store.current().map(|r| &r.id), Some(expected));
        }
        assert_eq!(store.current().unwrap().deck.as_ref().unwrap()[0].count, 2);
        let other = store.list().iter().find(|run| run.id == newer).unwrap();
        assert_eq!(other.deck.as_ref().unwrap()[0].count, 1);
    }

    #[test]
    fn begin_run_upserts_by_stable_key_and_ends_others() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        let a = store.begin_run(Some("draft:1"), Some(100), false);
        let b = store.begin_run(Some("draft:2"), Some(200), false);
        assert_ne!(a, b);
        assert_eq!(store.list()[0].done, Some(true), "开新轮结束旧轮");
        // 同键再来一次：复用原轮次并把它挪到尾部、清掉 done
        let again = store.begin_run(Some("draft:1"), Some(300), false);
        assert_eq!(again, a);
        assert_eq!(store.list().len(), 2);
        assert_eq!(store.current().map(|r| r.id.clone()), Some(a));
        assert_eq!(
            store.list()[0].start_ts,
            200,
            "已有轮次的 startTs 不被改写（不改历史）"
        );
    }

    #[test]
    fn contains_merge_never_shortens_an_authoritative_deck() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        // 侧车整表写入 30 张里的两种
        store.apply_authoritative_slots(
            &[
                ArenaDeckEntry {
                    card_id: "A".into(),
                    count: 2,
                },
                ArenaDeckEntry {
                    card_id: "B".into(),
                    count: 1,
                },
            ],
            AuthoritativeDeckOpts {
                run_id: None,
                ts: None,
                clear_redrafting: false,
                create_run: false,
                replace: true,
            },
        );
        // contains 快照只报了 A×1（缺复份）：不得把 A 压回 1，也不得删掉 B
        store.begin_contains(None, None, Some(200));
        store.add_contains("A");
        store.finish_contains();
        let deck = store
            .current()
            .and_then(|r| r.deck.clone())
            .expect("有牌集");
        assert_eq!(deck.len(), 2);
        assert_eq!(deck[0].count, 2, "张数只升不降");
        assert!(deck.iter().any(|d| d.card_id == "B"), "未列出的牌不得删");
    }

    /// 只有 contains 头、没有牌的空快照，且没有可绑定的轮次：不兜底建轮；有牌的快照照旧建轮并落盘。
    #[test]
    fn empty_snapshot_without_a_run_creates_nothing() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("arena.json");
        let mut store = ArenaStore::open(&path, opts());
        store.begin_contains(None, None, Some(200));
        store.finish_contains();
        assert!(store.list().is_empty(), "空快照不建轮");
        store.begin_contains(None, None, Some(300));
        store.add_contains("A");
        store.finish_contains();
        assert_eq!(store.list().len(), 1, "有牌的快照照旧兜底建轮");
        assert!(store.flush());
        let reopened = ArenaStore::open(&path, opts());
        assert_eq!(reopened.list().len(), 1, "兜底建的轮次随牌集落盘");
    }

    #[test]
    fn redraft_snapshot_replaces_the_whole_deck() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        store.apply_authoritative_slots(
            &[ArenaDeckEntry {
                card_id: "A".into(),
                count: 2,
            }],
            AuthoritativeDeckOpts {
                run_id: None,
                ts: None,
                clear_redrafting: false,
                create_run: false,
                replace: true,
            },
        );
        store.begin_redraft(Some(150));
        assert_eq!(store.current().and_then(|r| r.redrafting), Some(true));
        store.begin_contains(None, None, Some(200));
        store.add_contains("C");
        store.finish_contains();
        let run = store.current().expect("有轮次");
        assert_eq!(run.deck.as_ref().map(Vec::len), Some(1));
        assert_eq!(
            run.deck
                .as_ref()
                .and_then(|d| d.first())
                .map(|d| d.card_id.clone()),
            Some("C".to_string())
        );
        assert_eq!(run.redrafting, None, "快照落地即清 redrafting");
        assert_eq!(run.redrafted, Some(true), "redrafted 是永久标记");
        assert_eq!(run.mode, Some(ArenaMode::Underground));
    }

    #[test]
    fn stale_deckstring_after_redraft_is_discarded() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        store.begin_redraft(Some(150));
        store.begin_contains(None, None, Some(200));
        store.add_contains("NEW");
        store.finish_contains();
        // 重抽前的陈旧开局码没有 NEW：必须丢弃
        store.apply_queued_arena_deck(
            "1",
            &[ArenaDeckEntry {
                card_id: "OLD".into(),
                count: 1,
            }],
        );
        let deck = store
            .current()
            .and_then(|r| r.deck.clone())
            .expect("有牌集");
        assert_eq!(deck.len(), 1);
        assert_eq!(deck[0].card_id, "NEW");
        // 能覆盖当前牌组的完整开局码则允许写入
        store.apply_queued_arena_deck(
            "1",
            &[
                ArenaDeckEntry {
                    card_id: "NEW".into(),
                    count: 1,
                },
                ArenaDeckEntry {
                    card_id: "EXTRA".into(),
                    count: 1,
                },
            ],
        );
        let deck = store
            .current()
            .and_then(|r| r.deck.clone())
            .expect("有牌集");
        assert_eq!(deck.len(), 2);
    }

    /// 备牌区的「组卡时并入牌库」类（贝阿特丽克丝 ×10）——侧车 / 重抽快照的牌表
    /// 含不含这些复制还待真机确认（⏳），两种口径都要不误报：
    /// - 权威牌集写入先归一到并入前的主牌区（含口径的同一副牌写进来不改动轮次、不来回翻）；
    /// - 重抽守卫按归一后的主牌区与开局码比（轮次牌集即便带着并入复制，重抽后的新码也不被误判成陈旧码），
    ///   真陈旧的码（缺重抽换进来的牌）照样丢弃。
    #[test]
    fn merged_sideboard_copies_read_the_same_under_both_readings() {
        let beatrix = ArenaSideboardEntry {
            owner_card_id: "JAIL_397".into(),
            card_id: "MINI".into(),
            count: 1,
            merge_copies: Some(10),
        };
        let e = |id: &str, count: i64| ArenaDeckEntry {
            card_id: id.into(),
            count,
        };
        let decoded = |slots: Vec<ArenaDeckEntry>| {
            let total: i64 = slots.iter().map(|s| s.count).sum();
            ArenaDeckDecode {
                slots,
                total_cards: total,
                mapped_cards: total,
                missing_dbfs: Vec::new(),
                complete: true,
                sideboards: vec![beatrix.clone()],
            }
        };
        let deck_of = |store: &ArenaStore| store.current().and_then(|r| r.deck.clone());
        let ids = |cards: &[(&str, usize)]| -> Vec<String> {
            cards
                .iter()
                .flat_map(|(id, n)| std::iter::repeat_n((*id).to_string(), *n))
                .collect()
        };
        fn sidecar(run_id: &str) -> AuthoritativeDeckOpts<'_> {
            AuthoritativeDeckOpts {
                run_id: Some(run_id),
                ts: None,
                clear_redrafting: false,
                create_run: false,
                replace: true,
            }
        }
        for with_merged in [false, true] {
            let dir = tempfile::tempdir().expect("临时目录");
            let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
            store.begin_run(Some("draft:1"), Some(100), false);
            // 首局开局码：主牌区 + 备牌区
            store.bind_decoded_arena_deck(
                "1",
                "CODE1",
                &decoded(vec![e("JAIL_397", 1), e("OLD", 1)]),
            );
            let run_id = store.current().map(|r| r.id.clone()).expect("轮次");
            assert_eq!(deck_of(&store), Some(vec![e("JAIL_397", 1), e("OLD", 1)]));
            // 侧车给出同一副牌（含 / 不含并入复制）：归一后相同，不改动
            let same: &[(&str, usize)] = if with_merged {
                &[("JAIL_397", 1), ("OLD", 1), ("MINI", 10)]
            } else {
                &[("JAIL_397", 1), ("OLD", 1)]
            };
            assert!(
                !store.apply_authoritative_card_ids(&ids(same), sidecar(&run_id)),
                "同一副牌（含并入复制 = {with_merged}）不算变化"
            );
            assert_eq!(deck_of(&store), Some(vec![e("JAIL_397", 1), e("OLD", 1)]));
            // 重抽：OLD 换成 NEW，重抽快照按其中一种口径给出
            store.begin_redraft(Some(150));
            store.begin_contains(None, None, Some(200));
            let redrafted: &[(&str, usize)] = if with_merged {
                &[("JAIL_397", 1), ("NEW", 1), ("MINI", 10)]
            } else {
                &[("JAIL_397", 1), ("NEW", 1)]
            };
            for id in ids(redrafted) {
                store.add_contains(&id);
            }
            store.finish_contains();
            assert_eq!(
                deck_of(&store),
                Some(vec![e("JAIL_397", 1), e("NEW", 1)]),
                "轮次存并入前的主牌区（含并入复制 = {with_merged}）"
            );
            // 备牌区还不知道时写进来的牌集可能带着并入复制：守卫也要归一后再比
            if with_merged {
                let index = store.current_index().expect("轮次");
                store.runs[index].deck = Some(vec![e("JAIL_397", 1), e("NEW", 1), e("MINI", 10)]);
            }
            // 重抽前的陈旧开局码（有 OLD 没 NEW）：丢弃
            store.bind_decoded_arena_deck(
                "1",
                "CODE1",
                &decoded(vec![e("JAIL_397", 1), e("OLD", 1)]),
            );
            assert!(
                deck_of(&store)
                    .unwrap_or_default()
                    .iter()
                    .all(|d| d.card_id != "OLD"),
                "陈旧开局码不得把换掉的牌加回来（含并入复制 = {with_merged}）"
            );
            // 重抽后的新开局码（主牌区覆盖当前牌组）：写入
            store.bind_decoded_arena_deck(
                "1",
                "CODE2",
                &decoded(vec![e("JAIL_397", 1), e("NEW", 1), e("EXTRA", 1)]),
            );
            assert_eq!(
                deck_of(&store),
                Some(vec![e("JAIL_397", 1), e("NEW", 1), e("EXTRA", 1)]),
                "重抽后的新码不被误判成陈旧码（含并入复制 = {with_merged}）"
            );
        }
    }

    #[test]
    fn queued_codes_wait_for_their_run() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        assert!(
            !store.note_queued_arena_deck_code("1", "AAEB"),
            "轮次还没出现时先挂起"
        );
        store.begin_run(Some("draft:1"), Some(100), false);
        assert_eq!(
            store.current().and_then(|r| r.deck_codes.clone()),
            Some(vec!["AAEB".to_string()]),
            "beginRun 后应冲刷"
        );
        // 同码不重复追加
        store.note_queued_arena_deck_code("1", "AAEB");
        assert_eq!(
            store
                .current()
                .and_then(|r| r.deck_codes.as_ref().map(Vec::len)),
            Some(1)
        );
    }

    /// 完整开局码的备牌区随主牌区一起落到 `draft:<id>` 轮次上（轮次后出现也一样），
    /// 落盘读回一致；备牌区不进主牌区 `deck`。
    #[test]
    fn decoded_sideboards_land_on_the_run_and_round_trip() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let mut store = ArenaStore::open(&file, opts());
        let sideboard = |card: &str, copies: Option<i64>| ArenaSideboardEntry {
            owner_card_id: copies.map_or("ETC_080", |_| "JAIL_397").to_string(),
            card_id: card.to_string(),
            count: 1,
            merge_copies: copies,
        };
        let decoded = ArenaDeckDecode {
            slots: vec![
                ArenaDeckEntry {
                    card_id: "ETC_080".into(),
                    count: 1,
                },
                ArenaDeckEntry {
                    card_id: "JAIL_397".into(),
                    count: 1,
                },
            ],
            total_cards: 2,
            mapped_cards: 2,
            missing_dbfs: Vec::new(),
            complete: true,
            sideboards: vec![
                sideboard("B1", None),
                sideboard("B2", None),
                sideboard("M1", Some(10)),
            ],
        };
        // 开局码先到、轮次后出现：挂起，begin_run 时一起冲刷
        store.bind_decoded_arena_deck("7", "AAEC", &decoded);
        assert!(store.list().is_empty());
        store.begin_run(Some("draft:7"), Some(100), false);
        let run = store.current().expect("轮次").clone();
        assert_eq!(
            run.deck.as_ref().map(Vec::len),
            Some(2),
            "主牌区只有两张主人"
        );
        assert_eq!(run.sideboards.as_ref().map(Vec::len), Some(3));
        store.flush();
        let reopened = ArenaStore::open(&file, opts());
        let back = reopened.current().expect("读回").sideboards.clone();
        assert_eq!(back, run.sideboards, "备牌区落盘读回一致（含并入份数）");
        // 整文件重放（reset_picks）清掉旧备牌区，等开局码重新落
        let mut store = reopened;
        store.begin_run(Some("draft:7"), Some(100), true);
        assert!(store.current().expect("轮次").sideboards.is_none());
    }

    #[test]
    fn adjacent_end_signals_consume_one_run() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        store.begin_run(Some("draft:2"), Some(200), false);
        // 两份快照按日志顺序排进 mode 队列
        store.begin_contains(Some("draft:1"), None, Some(150));
        store.add_contains("A");
        store.finish_contains();
        store.begin_contains(Some("draft:2"), None, Some(250));
        store.add_contains("B");
        store.finish_contains();
        let run1 = store.list()[1].id.clone();
        store.mark_done(Some("IN_REWARDS"));
        assert_eq!(
            store
                .list()
                .iter()
                .find(|r| r.id == run1)
                .and_then(|r| r.done),
            None,
            "第一条结束信号只消费队首那一轮"
        );
        // 第二条 IN_REWARDS 消费队里的下一轮
        store.mark_done(Some("IN_REWARDS"));
        assert_eq!(
            store
                .list()
                .iter()
                .find(|r| r.id == run1)
                .and_then(|r| r.done),
            Some(true)
        );
        // 新轮次尚无快照时，若旧轮次的延迟快照被 IN_REWARDS 消费完，
        // 紧随其后的重复 IN_REWARDS（队列已空）必须幂等，不得回退误结束新轮次。
        let run2 = store.begin_run(Some("draft:3"), Some(300), false);
        store.begin_contains(Some("draft:2"), None, Some(310));
        store.add_contains("B");
        store.finish_contains();
        store.mark_done(Some("IN_REWARDS"));
        store.mark_done(Some("IN_REWARDS"));
        assert_eq!(
            store
                .list()
                .iter()
                .find(|r| r.id == run2)
                .and_then(|r| r.done),
            None,
            "队列已空时重复 IN_REWARDS 不得误结束当前活跃新轮次"
        );
    }

    /// 「传说 → 组卡」表单独成文件，学到之后 `arena.json` 字节不动；
    /// 防抖非 0 时表的改动计入 `is_dirty`、随 `flush` 落盘；重开读得回来。
    #[test]
    fn package_book_lives_next_to_arena_json_without_touching_it() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let original =
            r#"{"runs":[{"id":"r1","startTs":1,"picks":[{"cardId":"CS2_029","name":"火球术"}]}]}"#;
        std::fs::write(&file, original).expect("写档");
        let mut store = ArenaStore::open(
            &file,
            ArenaStoreOptions {
                persist_debounce_ms: 250,
                ..opts()
            },
        );
        assert_eq!(store.list().len(), 1);
        assert!(store.package_index().is_empty(), "缺表文件 = 空表");
        assert!(!store.is_dirty());
        let choices: Vec<String> = vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()];
        let packages = vec![vec!["A_1".to_string(), "A_2".to_string()], vec![], vec![]];
        assert!(store.learn_packages(&choices, &packages, 0));
        assert!(
            store.is_dirty(),
            "表的改动计入 is_dirty，写盘循环才会冲刷它"
        );
        assert!(
            !store.learn_packages(&choices, &packages, 0),
            "同一帧重读不算变化"
        );
        assert!(store.flush());
        assert!(!store.is_dirty());
        assert_eq!(
            std::fs::read_to_string(&file).expect("读"),
            original,
            "arena.json 不因学表重写"
        );
        assert!(dir.path().join("arena-packages.json").exists());
        assert!(store.issues().is_empty());
        drop(store);
        let reopened = ArenaStore::open(&file, opts());
        assert_eq!(
            reopened.package_index().members_of("LEG_A"),
            Some(&["A_1".to_string(), "A_2".to_string()][..])
        );
        assert_eq!(reopened.list().len(), 1);
    }

    /// 表文件坏了只影响表本身——`arena.json` 照常读写，问题并进 `issues()`。
    #[test]
    fn corrupt_package_book_is_reported_through_arena_issues() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        std::fs::write(dir.path().join("arena-packages.json"), "[1,2").expect("写坏表");
        let mut store = ArenaStore::open(&file, opts());
        let issues = store.issues();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].kind, StoreIssueKind::Corrupt);
        assert_eq!(issues[0].store, StoreKind::Arena);
        store.begin_run(Some("draft:1"), Some(100), false);
        assert!(file.exists(), "arena.json 照常落盘");
    }

    /// 锁外落盘（`begin_flush` → 锁外 `write` → `finish_flush`）：写盘期间又来的改动
    /// 不会被「写成功」一并清掉脏标记，下一次再写。
    #[test]
    fn out_of_lock_flush_keeps_changes_made_while_writing() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let mut store = ArenaStore::open(
            &file,
            ArenaStoreOptions {
                persist_debounce_ms: 250,
                ..opts()
            },
        );
        store.begin_run(Some("draft:1"), Some(1), false);
        store.add_pick("AAA_1", "AAA_1", None);
        let ArenaFlushStep::Write(job) = store.begin_flush().step else {
            panic!("有脏数据就要出落盘作业");
        };
        // 「锁外」写盘期间又选了一张
        store.add_pick("BBB_2", "BBB_2", None);
        let written = job.write();
        assert!(store.finish_flush(job.rev(), written));
        assert!(store.is_dirty(), "写盘期间的新选牌还没落盘");
        let text = std::fs::read_to_string(&file).expect("读回");
        assert!(text.contains("AAA_1") && !text.contains("BBB_2"), "{text}");
        assert!(store.flush());
        assert!(!store.is_dirty());
        assert!(matches!(store.begin_flush().step, ArenaFlushStep::Clean));
        let text = std::fs::read_to_string(&file).expect("读回");
        assert!(text.contains("BBB_2"), "{text}");
    }
}
