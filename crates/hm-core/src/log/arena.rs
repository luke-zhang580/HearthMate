//! `archive/electron-ts:src/main/hs/arenaLog.ts` 的机械翻译（去掉 `node:fs` / `node:path`）。
//!
//! Arena.log 解析：轮抽开始、重抽（地下竞技场）、选英雄、选牌、
//! 以及已有牌集重放（`OnChoicesAndContents`，用于恢复进行中的轮抽）。
//!
//! 真实日志要点（据实机 Arena.log 校准）：
//! - `DraftManager.OnChoicesAndContents - Draft Deck ID: N, Hero Card = HERO_06`
//!   —— 英雄挂在同一行，随后是若干 `Draft deck contains card XXX` 行（完整牌集快照）
//! - `DraftManager.OnRedraftBegin - …`（地下竞技场败后重抽，随后的快照应整体替换牌集）
//! - `Client chooses: 名字 (CARD_ID)` 会被回显重复打印（相邻重复需去重）；
//!   英雄技能的 id 以 `bp` 结尾（如 `HERO_06bp`），既不是英雄也不是卡组牌
//! - 选英雄时 `Client chooses: 名字 (HERO_…)` 只是点开查看，选定是
//!   `DraftManager.OnChosen(): hero=HERO_…`（2026 客户端；旧客户端是 `OnHeroChosen - Hero Card =`）
//! - `SetDraftMode - IN_REWARDS / NO_ACTIVE_DRAFT` 表示本轮结束
//!
//! # 与 TS 的接口差异
//!
//! TS 的 `reset(sessionDir)` 会 `fs.statSync(Arena.log)` 取 mtime 当锚点、并整读该文件预扫
//! 跨日次数。`hm-core` 不做 IO，这两件事拆成：
//! - [`parse_hearthstone_session_dir_start_ms`]（纯字符串）
//! - [`scan_catchup_day_rollbacks`]（入参是**已读出的文本**）
//! - [`ArenaLogParser::reset_with_anchor`]（由 `hm-app` 组装 [`SessionAnchor`] 后传入）
//!
//! 墙钟同理：TS 构造函数注入 `nowMs()`，这里作为 [`ArenaLogParser::handle_line`] 的入参。

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::time::{
    day_start_ms, split_log_line, LocalOffset, DAY_ROLLBACK_MS, FUTURE_TOLERANCE_MS,
    RE_LOG_TIME_PART,
};

/// TS `type ArenaEvent` 的判别联合（`type` 为判别键，变体字段逐一对应）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ArenaEvent {
    Begin {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    RedraftBegin {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    Hero {
        hero_card_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    Pick {
        card_id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    ContainsBegin {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        related_run_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    Contains {
        card_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    Mode {
        mode: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
}

impl ArenaEvent {
    fn kind(&self) -> &'static str {
        match self {
            ArenaEvent::Begin { .. } => "begin",
            ArenaEvent::RedraftBegin { .. } => "redraftBegin",
            ArenaEvent::Hero { .. } => "hero",
            ArenaEvent::Pick { .. } => "pick",
            ArenaEvent::ContainsBegin { .. } => "containsBegin",
            ArenaEvent::Contains { .. } => "contains",
            ArenaEvent::Mode { .. } => "mode",
        }
    }

    fn with_ts(mut self, ts: Option<i64>) -> Self {
        if let Some(value) = ts {
            let slot = match &mut self {
                ArenaEvent::Begin { ts, .. }
                | ArenaEvent::RedraftBegin { ts }
                | ArenaEvent::Hero { ts, .. }
                | ArenaEvent::Pick { ts, .. }
                | ArenaEvent::ContainsBegin { ts, .. }
                | ArenaEvent::Contains { ts, .. }
                | ArenaEvent::Mode { ts, .. } => ts,
            };
            *slot = Some(value);
        }
        self
    }

    fn snapshot_flag(&self) -> bool {
        matches!(
            self,
            ArenaEvent::Hero {
                snapshot: Some(true),
                ..
            }
        )
    }
}

/// `OnChoicesAndContents` 没有结束行；静默窗内其它事件要先提交快照。
pub const ARENA_CONTAINS_SETTLE_MS: i64 = 1500;

/// 静默窗内某事件是否应先把 contains 快照提交掉。
#[must_use]
pub fn arena_should_flush_contains_on_event(ev: &ArenaEvent, timer_active: bool) -> bool {
    if !timer_active {
        return false;
    }
    let kind = ev.kind();
    if kind == "contains" || kind == "containsBegin" || kind == "mode" {
        return false;
    }
    if kind == "hero" && ev.snapshot_flag() {
        return false;
    }
    true
}

/// `SetDraftMode IN_REWARDS / NO_ACTIVE_DRAFT` 表示本轮结束。
#[must_use]
pub fn arena_draft_mode_ends_run(mode: &str) -> bool {
    mode == "IN_REWARDS" || mode == "NO_ACTIVE_DRAFT"
}

/// 选秀态 / 三选一评分的共用谓词：`SetDraftMode=DRAFTING`，以及地下竞技场输后重抽的
/// `REDRAFTING`（B3-12：35.2 真实日志先打它再打 `Client chooses`，重抽的 5 抓也要评分）。
/// `ACTIVE_DRAFT_DECK`（做好准备）/ `IN_REWARDS` / `NO_ACTIVE_DRAFT` 等一律隐藏；
/// mode 未知时不禁（等 Arena.log 或侧车候选）。
///
/// 生产门禁四处共用它：`ArenaStore::set_draft_mode`、`resolve_arena_live_offer`、
/// `policy::overlay_scene_flags`、渲染层 `arenaDraftModeAllowsOffer`（`src/shared/arena.ts`）。
/// `hm_data::arena_pick_score::arena_draft_active` 也调它（与 `overlay_scene_flags` 第二项同义，IR2-B-09）：
/// WASM 批 4 O-00 起它进了生产——帧装配的悬浮层阶段机（`AppState.overlay` 的选秀舞台 / 列表面板）按本帧
/// `hs.arenaOffer` 用它判选秀。改选秀门禁要两处一起改（窗口级 `overlay_scene_flags` / 面板级 `arena_draft_active`）。
#[must_use]
pub fn arena_offer_ui_drafting(mode: Option<&str>) -> bool {
    match mode {
        None | Some("") => true,
        Some(m) => m == "DRAFTING" || m == ARENA_REDRAFTING_MODE,
    }
}

/// 地下竞技场输后重抽的 `SetDraftMode` 值（B3-12）。
pub const ARENA_REDRAFTING_MODE: &str = "REDRAFTING";

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// 行内时间比上一行回退超过该阈值才视为跨日，避免秒级乱序误加一天。
const CATCHUP_DAY_ROLLBACK_MS: i64 = DAY_ROLLBACK_MS;
/// catchup 前向推进不得把事件推到「现在」之后超过该容差（时钟偏差 / 秒级乱序留余量，L-10）。
const CATCHUP_FUTURE_TOLERANCE_MS: i64 = FUTURE_TOLERANCE_MS;
/// `Client chooses` 回显窗口：真实日志把同一选择连打两行（毫秒级间隔）；
/// 同名同 id 且相隔不超过该窗口才算回显，之后再选同一张牌是合法的新一轮选择（L-09）。
const CLIENT_CHOOSE_ECHO_WINDOW_MS: i64 = 2000;
/// catchup 日期对齐的预扫上限（与 `tail::MAX_WHOLE_CATCHUP_BYTES` 同口径）。
pub const MAX_CATCHUP_ALIGN_BYTES: u64 = 8 * 1024 * 1024;
/// 锚点刚过午夜时的回卷窗口。
const MIDNIGHT_ROLLBACK_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pat).expect(concat!("regex ", stringify!($name))));
    };
}

// `Client chooses: 名字 (CARD_ID)` —— 名字可能含中文 / 空格。
re!(
    RE_CLIENT_CHOOSE,
    r"^Client chooses:\s*(.+?)\s*\((\S+)\)\s*$"
);
re!(RE_HERO_CARD, r"(?i)Hero Card\s*=\s*(\S+)");
// 2026 客户端的英雄选定行：`DraftManager.OnChosen(): hero=HERO_09aa`（真机缺陷 #11 附带核查）。
re!(RE_HERO_CHOSEN, r"DraftManager\.OnChosen\(\):\s*hero=(\S+)");
re!(RE_CONTAINS, r"(?i)^Draft deck contains card\s+(\S+)\s*$");
// contains 行可能带 `DraftManager.OnChoicesAndContents - ` 前缀（真实日志形态）。
re!(RE_CONTAINS_ANY, r"(?i)Draft deck contains card\s+(\S+)\s*$");
re!(RE_DRAFT_MODE, r"^SetDraftMode\s*-\s*(\S+)");
// `OnBegin` / `OnChoicesAndContents` 中稳定的服务端 draft deck id。
re!(
    RE_DRAFT_DECK_ID,
    r"(?i)(?:Draft Deck ID|draft deck with ID)\s*[:=]?\s*([A-Za-z0-9_-]+)"
);
// 会话目录名中的日期（`Hearthstone_YYYY_MM_DD_HH_MM_SS`），锚点兜底。
re!(
    RE_SESSION_DIR_DATE,
    r"(20[0-9]{2})[_-]([0-9]{2})[_-]([0-9]{2})"
);
// 完整会话起始：`Hearthstone_YYYY_MM_DD_HH_MM_SS`。
re!(
    RE_SESSION_DIR_START,
    r"Hearthstone_(20[0-9]{2})_([0-9]{2})_([0-9]{2})_([0-9]{2})_([0-9]{2})_([0-9]{2})"
);
// 英雄技能 id（`HERO_06bp` / `HERO_03bp2` 之类）：不是英雄也不是卡组牌。
re!(RE_HERO_POWER_ID, r"(?i)^HERO_.*bp[0-9]*$");

/// `path.basename(path.normalize(dir))`：末段目录名（同时吃 `/` 与 `\`）。
fn basename(dir: &str) -> &str {
    let trimmed = dir.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(i) => &trimmed[i + 1..],
        None => trimmed,
    }
}

/// 行内时间 → 日内毫秒（无日期）；不可解析返回 -1（TS 的 `timeOfDayMs`）。
fn time_of_day_ms(time_part: Option<&str>) -> i64 {
    super::time::log_time_of_day_ms(time_part).unwrap_or(-1)
}

/// 从会话目录名解析炉石启动时刻（**墙钟帧**：本地年月日时分秒按 UTC 读出，
/// 与行内时刻同帧；换 epoch 走 [`LocalOffset::from_wall`]）。
///
/// 完整 `Hearthstone_YYYY_MM_DD_HH_MM_SS` 优先；只有日期时取当天 00:00
/// （不作正午：正午当下一天 00:xx 会被误判成回退 +24h）。解析失败返回 0。
#[must_use]
pub fn parse_hearthstone_session_dir_start_ms(session_dir: &str) -> i64 {
    let base = basename(session_dir);
    if let Some(full) = RE_SESSION_DIR_START.captures(base) {
        let year: i64 = full[1].parse().unwrap_or(0);
        let month: i64 = full[2].parse().unwrap_or(0);
        let day: i64 = full[3].parse().unwrap_or(0);
        let hour: i64 = full[4].parse().unwrap_or(0);
        let minute: i64 = full[5].parse().unwrap_or(0);
        let second: i64 = full[6].parse().unwrap_or(0);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return 0;
        }
        if hour > 23 || minute > 59 || second > 59 {
            return 0;
        }
        return super::time::civil_day_start_ms(year, month, day)
            + ((hour * 60 + minute) * 60 + second) * 1000;
    }
    let Some(date) = RE_SESSION_DIR_DATE.captures(base) else {
        return 0;
    };
    let year: i64 = date[1].parse().unwrap_or(0);
    let month: i64 = date[2].parse().unwrap_or(0);
    let day: i64 = date[3].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return 0;
    }
    super::time::civil_day_start_ms(year, month, day)
}

/// [`scan_catchup_day_rollbacks`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatchupScan {
    pub first_tod_ms: i64,
    pub rollbacks: i64,
}

/// 预扫 Arena.log 全文，数出「日内时刻回退 > 1h」的次数（判据与逐行前向推进完全相同），
/// 并带回首个带时间的行的日内毫秒供一致性校验。没有带时间的行返回 `None`。
///
/// 序列头是会话启动时刻（与 `catchup_last_tod_ms` 的初值同源），
/// 因此计数覆盖「会话启动 → 首行」那一次比较。
#[must_use]
pub fn scan_catchup_day_rollbacks(text: &str, session_start_tod_ms: i64) -> Option<CatchupScan> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut prev = session_start_tod_ms;
    let mut first_tod_ms = -1;
    let mut rollbacks = 0;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        let tod = time_of_day_ms(split_log_line(line).map(|(t, _)| t));
        if tod < 0 {
            continue;
        }
        if first_tod_ms < 0 {
            first_tod_ms = tod;
        }
        if prev >= 0 && prev - tod > CATCHUP_DAY_ROLLBACK_MS {
            rollbacks += 1;
        }
        prev = tod;
    }
    if first_tod_ms < 0 {
        return None;
    }
    Some(CatchupScan {
        first_tod_ms,
        rollbacks,
    })
}

/// `hm-app` 读完盘后交给 [`ArenaLogParser::reset_with_anchor`] 的一束锚点。
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionAnchor {
    /// 会话目录名解析出的启动时刻（[`parse_hearthstone_session_dir_start_ms`]）。
    pub session_start_ms: i64,
    /// `Arena.log` 的 mtime；读不到传 0。
    pub session_anchor_ms: i64,
    /// 全文预扫结果（[`scan_catchup_day_rollbacks`]）；读不到 / 超上限传 `None`。
    pub scan: Option<CatchupScan>,
}

#[derive(Debug, Clone, Copy)]
struct CatchupAlign {
    first_tod_ms: i64,
    base_day_ms: i64,
}

/// TS `class ArenaLogParser`。`onEvent` 回调改为 [`ArenaLogParser::handle_line`] 的返回值。
#[derive(Debug, Clone, Default)]
pub struct ArenaLogParser {
    /// `OnChoicesAndContents` 之后进入「牌集重放」模式，解析 contains 行。
    replaying: bool,
    /// `OnBegin` 后首个快照头可证明两个服务端 ID 属于同一轮；消费一次后清空。
    pending_begin_run_key: Option<String>,
    /// 上一条 `Client chooses` 原始内容（日志会相邻回显重复，需去重）。
    last_choose: String,
    /// 上一条（非回显的）`Client chooses` 的日内毫秒；-1 = 无时间前缀。
    last_choose_tod_ms: i64,
    /// 选英雄时最后一次「查看」的英雄（`Client chooses: … (HERO_…)` 只是点开看信息，不算选定）。
    /// 等 `OnChosen` / `OnHeroChosen` 定案；两者都没打就在第一张选牌前按它补一次英雄（旧日志口径）。
    pending_hero: Option<String>,
    /// catchup 重放的日期锚（Arena.log mtime / 目录名日期）；0 = 不可用。
    session_anchor_ms: i64,
    /// 会话目录名解析出的启动时刻；>0 时 catchup 走多日前向推进。
    session_start_ms: i64,
    /// 前向推进的当日 00:00；0 = 尚未初始化。
    catchup_cursor_day_ms: i64,
    /// 上一行（或会话启动）的日内毫秒；-1 = 尚无参照。
    catchup_last_tod_ms: i64,
    /// P2-13：待生效的 catchup 日期对齐。首个带时间的 catchup 行到达时校验后生效。
    catchup_align: Option<CatchupAlign>,
    /// 单调防御（仅限 catchup 前向推进）：多日 catchup 折叠错误不得让事件回退。
    last_ts: i64,
    /// 单调防御（仅限实时行）：与 catchup 的钳制互不影响。
    live_last_ts: i64,
    /// 当前行解析出的绝对时间；`handle_line` 每行重算。
    current_line_ts: Option<i64>,
    /// 最近一次 `handle_line` 的 catchup 标志（供 store `beginRun` 重置 picks）。
    current_catchup: bool,
    /// 本地 UTC 偏移（CR-01）：会话目录名与行内时刻是本地墙钟，mtime / now 是 epoch。
    /// 不随 [`ArenaLogParser::reset_with_anchor`] 清除。
    tz: LocalOffset,
}

impl ArenaLogParser {
    #[must_use]
    pub fn new() -> Self {
        Self {
            last_choose_tod_ms: -1,
            catchup_last_tod_ms: -1,
            ..Default::default()
        }
    }

    /// 注入本地偏移（与 Tracker 的 `local_offset` 同源）；缺省 UTC。
    #[must_use]
    pub fn with_local_offset(mut self, tz: LocalOffset) -> Self {
        self.tz = tz;
        self
    }

    /// 会话重建（无锚点：实时口径，锚到传入的墙钟）。
    pub fn reset(&mut self) {
        self.reset_with_anchor(None);
    }

    /// 会话重建；传入锚点可为 catchup 重放建立日期锚。
    pub fn reset_with_anchor(&mut self, anchor: Option<SessionAnchor>) {
        self.replaying = false;
        self.pending_begin_run_key = None;
        self.last_choose.clear();
        self.last_choose_tod_ms = -1;
        self.pending_hero = None;
        self.last_ts = 0;
        self.live_last_ts = 0;
        self.current_line_ts = None;
        self.session_anchor_ms = 0;
        self.session_start_ms = 0;
        self.catchup_cursor_day_ms = 0;
        self.catchup_last_tod_ms = -1;
        self.catchup_align = None;
        let Some(anchor) = anchor else { return };
        self.session_start_ms = anchor.session_start_ms;
        self.init_catchup_cursor_from_session_start();
        self.session_anchor_ms = anchor.session_anchor_ms;
        if anchor.session_anchor_ms > 0 {
            self.prepare_catchup_alignment(anchor.scan);
        }
    }

    /// P2-13：把 catchup 前向推进的日期游标对齐到「文件最后一行 = Arena.log mtime」。
    ///
    /// 前向推进只在「日内时刻回退 >1h」时 +24h，两行真实相差 ≥24h 而时刻不回退
    /// （第一天 11:00 抽牌、第三天 12:00 再抽）时游标停在旧日期，整批事件被定早一天以上——
    /// 竞技场轮次的 begin/pick 时间戳因此错位。与 `tail::unfolded_anchored_log_times` 同口径：
    /// 以文件尾锚死最后一行。先整文件数一遍回退次数 R，起始日设成 `anchorDay - R` 天。
    ///
    /// 只在预扫序列与实际喂入一致时生效，且只把起始日**往后**挪。
    fn prepare_catchup_alignment(&mut self, scan: Option<CatchupScan>) {
        self.catchup_align = None;
        if self.session_start_ms == 0
            || self.catchup_cursor_day_ms == 0
            || self.session_anchor_ms == 0
        {
            return;
        }
        let Some(scan) = scan else { return };
        // 游标在墙钟帧（目录名 = 本地时间），mtime 先换进同一帧再折日（CR-01）
        let anchor_day_ms = day_start_ms(self.tz.to_wall(self.session_anchor_ms));
        let base_day_ms = anchor_day_ms - scan.rollbacks * DAY_MS;
        if base_day_ms <= self.catchup_cursor_day_ms {
            return;
        }
        self.catchup_align = Some(CatchupAlign {
            first_tod_ms: scan.first_tod_ms,
            base_day_ms,
        });
    }

    fn init_catchup_cursor_from_session_start(&mut self) {
        if self.session_start_ms == 0 {
            self.catchup_cursor_day_ms = 0;
            self.catchup_last_tod_ms = -1;
            return;
        }
        self.catchup_cursor_day_ms = day_start_ms(self.session_start_ms);
        self.catchup_last_tod_ms = self.session_start_ms - self.catchup_cursor_day_ms;
    }

    /// 行内时间 → 绝对 ms（epoch；口径见文件头注释）；不可得返回 `None`。
    ///
    /// 内部一律在**墙钟帧**里算（CR-01）：会话目录名与行内时刻是本地时间，
    /// `now` / mtime 先 [`LocalOffset::to_wall`]，单调水位也存墙钟帧，出口再换回 epoch。
    fn resolve_line_ts(&mut self, time_part: Option<&str>, catchup: bool, now: i64) -> Option<i64> {
        let wall = self.resolve_line_wall(time_part, catchup, self.tz.anchor_to_wall(now))?;
        Some(self.tz.from_wall(wall))
    }

    /// [`ArenaLogParser::resolve_line_ts`] 的墙钟帧内核（`now` 已换帧）。
    fn resolve_line_wall(
        &mut self,
        time_part: Option<&str>,
        catchup: bool,
        now: i64,
    ) -> Option<i64> {
        RE_LOG_TIME_PART.captures(time_part.unwrap_or(""))?;
        let tod = super::time::log_time_of_day_ms(time_part)?;

        if catchup && self.session_start_ms != 0 && self.catchup_cursor_day_ms != 0 {
            // P2-13：首个带时间的 catchup 行到达时把起始日对齐到 mtime 锚（校验预扫序列一致）
            if let Some(align) = self.catchup_align.take() {
                if align.first_tod_ms == tod && align.base_day_ms > self.catchup_cursor_day_ms {
                    self.catchup_cursor_day_ms = align.base_day_ms;
                }
            }
            // 行内时间比上一行（首行则比会话启动时刻）显著回退 → 跨日，可累计多日；
            // 但推进后若落到「现在」之后（超容差）说明回退是误判，拒绝推进
            if self.catchup_last_tod_ms >= 0
                && self.catchup_last_tod_ms - tod > CATCHUP_DAY_ROLLBACK_MS
            {
                let advanced = self.catchup_cursor_day_ms + DAY_MS;
                if advanced + tod <= now + CATCHUP_FUTURE_TOLERANCE_MS {
                    self.catchup_cursor_day_ms = advanced;
                }
            }
            self.catchup_last_tod_ms = tod;
            let mut candidate = self.catchup_cursor_day_ms + tod;
            if candidate > now + CATCHUP_FUTURE_TOLERANCE_MS {
                candidate = now;
            }
            // 钳制只限本次 catchup 内（last_ts 随 reset 清零），实时行另有 live_last_ts
            if candidate < self.last_ts {
                candidate = self.last_ts;
            }
            self.last_ts = candidate;
            return Some(candidate);
        }

        // 实时行必须锚到当前墙钟（会话可跨日）；catchup 且目录名失败才用 mtime 单次午夜回卷
        let anchor = if catchup {
            self.tz.anchor_to_wall(self.session_anchor_ms)
        } else {
            now
        };
        if anchor == 0 {
            return None;
        }
        let mut candidate = day_start_ms(anchor) + tod;
        // 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天（跨午夜回卷）
        if candidate > anchor + MIDNIGHT_ROLLBACK_WINDOW_MS {
            candidate -= DAY_MS;
        }
        // 单调防御：文件内行序即时间序；折叠错误不得让事件回退，否则 W/L 窗口串轮。
        if catchup {
            if candidate < self.last_ts {
                candidate = self.last_ts;
            }
            self.last_ts = candidate;
        } else {
            if candidate < self.live_last_ts {
                candidate = self.live_last_ts;
            }
            self.live_last_ts = candidate;
        }
        Some(candidate)
    }

    /// 喂一行，返回该行产生的事件。`now_ms` 是墙钟（TS 构造函数注入的 `nowMs()`）。
    pub fn handle_line(&mut self, raw: &str, catchup: bool, now_ms: i64) -> Vec<ArenaEvent> {
        let mut out = Vec::new();
        self.current_catchup = catchup;
        // BOM 容错（解码出口已统一剥除，这里兜底）
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let parts = split_log_line(raw);
        let body = parts.map_or(raw, |(_, rest)| rest);
        let t = body.trim().to_owned();
        if t.is_empty() {
            return out;
        }
        self.current_line_ts = self.resolve_line_ts(parts.map(|(time, _)| time), catchup, now_ms);
        let ts = self.current_line_ts;

        if let Some(m) = RE_CLIENT_CHOOSE.captures(&t) {
            // 回显判定用行内时间：同名同 id 且与上一条真实选择相隔 ≤ 回显窗口才是回显；
            // 无时间前缀的行退回「相邻同 key 吞一次」的旧口径。
            let key = format!("{}|{}", &m[1], &m[2]);
            let tod = time_of_day_ms(parts.map(|(time, _)| time));
            if key == self.last_choose {
                if tod < 0 || self.last_choose_tod_ms < 0 {
                    self.last_choose.clear();
                    return out;
                }
                let gap = tod - self.last_choose_tod_ms;
                let wrapped = if gap < 0 { gap + DAY_MS } else { gap };
                if wrapped <= CLIENT_CHOOSE_ECHO_WINDOW_MS {
                    return out;
                }
            }
            let name = m[1].trim().to_owned();
            let card_id = m[2].trim().to_owned();
            self.last_choose = key;
            self.last_choose_tod_ms = tod;
            self.replaying = false;
            if is_hero_power_id(&card_id) {
                return out; // 英雄技能选择，忽略
            }
            if card_id.starts_with("HERO_") {
                // 只是查看：不改轮次英雄，等选定行
                self.pending_hero = Some(card_id);
            } else {
                if let Some(hero) = self.pending_hero.take() {
                    out.push(
                        ArenaEvent::Hero {
                            hero_card_id: hero,
                            snapshot: None,
                            ts: None,
                        }
                        .with_ts(ts),
                    );
                }
                out.push(
                    ArenaEvent::Pick {
                        card_id,
                        name,
                        ts: None,
                    }
                    .with_ts(ts),
                );
            }
            return out;
        }
        // 任何非 chooses 行都会打断回显序列
        self.last_choose.clear();

        // 重抽开始：`OnRedraftBegin`，以及 `OnBeginRedraft` 这类同样以 `OnBegin` 开头的写法。
        // 后者必须先在这里截住——下面的 Begin 分支按 `contains("DraftManager.OnBegin")` 判新一轮，
        // 放它过去就会把一次重抽拆成两轮（IR-B-04：旧金标正是这么固化的）
        if t.contains("DraftManager.OnRedraftBegin")
            || (t.contains("DraftManager.OnBegin") && t.contains("Redraft"))
        {
            self.replaying = false;
            out.push(ArenaEvent::RedraftBegin { ts: None }.with_ts(ts));
            return out;
        }

        if t.contains("DraftManager.OnBegin") {
            self.replaying = false;
            self.pending_hero = None;
            let run_key = draft_run_key(&t);
            self.pending_begin_run_key = run_key.clone();
            out.push(ArenaEvent::Begin { run_key, ts: None }.with_ts(ts));
            return out;
        }

        if t.contains("DraftManager.OnChoicesAndContents") {
            // 快照的每一行都带同一前缀：可能是「Deck ID + Hero」头行，也可能是 contains 行
            if let Some(cm) = RE_CONTAINS_ANY.captures(&t) {
                if !self.replaying {
                    out.push(
                        ArenaEvent::ContainsBegin {
                            run_key: None,
                            related_run_key: None,
                            ts: None,
                        }
                        .with_ts(ts),
                    );
                    self.replaying = true;
                }
                out.push(
                    ArenaEvent::Contains {
                        card_id: cm[1].trim().to_owned(),
                        ts: None,
                    }
                    .with_ts(ts),
                );
                return out;
            }
            // 头行必须先按稳定 key 选中轮次，再写英雄，避免延迟快照串改当前轮。
            let run_key = draft_run_key(&t);
            let related_run_key = match (&run_key, &self.pending_begin_run_key) {
                (Some(rk), Some(pending)) if rk != pending => Some(pending.clone()),
                _ => None,
            };
            out.push(
                ArenaEvent::ContainsBegin {
                    run_key,
                    related_run_key,
                    ts: None,
                }
                .with_ts(ts),
            );
            self.pending_begin_run_key = None;
            if let Some(hm) = RE_HERO_CARD.captures(&t) {
                let hero = hm[1].to_owned();
                if !is_hero_power_id(&hero) {
                    out.push(
                        ArenaEvent::Hero {
                            hero_card_id: hero,
                            snapshot: Some(true),
                            ts: None,
                        }
                        .with_ts(ts),
                    );
                }
            }
            self.replaying = true;
            return out;
        }

        if let Some(hm) = RE_HERO_CHOSEN.captures(&t) {
            self.pending_hero = None;
            let hero = hm[1].to_owned();
            if !is_hero_power_id(&hero) {
                out.push(
                    ArenaEvent::Hero {
                        hero_card_id: hero,
                        snapshot: None,
                        ts: None,
                    }
                    .with_ts(ts),
                );
            }
            return out;
        }

        if t.contains("DraftManager.OnHeroChosen") || (!self.replaying && RE_HERO_CARD.is_match(&t))
        {
            self.pending_hero = None;
            if let Some(hm) = RE_HERO_CARD.captures(&t) {
                let hero = hm[1].to_owned();
                if !is_hero_power_id(&hero) {
                    out.push(
                        ArenaEvent::Hero {
                            hero_card_id: hero,
                            snapshot: None,
                            ts: None,
                        }
                        .with_ts(ts),
                    );
                }
            }
            return out;
        }

        if let Some(m) = RE_DRAFT_MODE.captures(&t) {
            let mode = m[1].to_owned();
            self.replaying = false;
            if arena_draft_mode_ends_run(&mode) {
                self.pending_begin_run_key = None;
            }
            out.push(ArenaEvent::Mode { mode, ts: None }.with_ts(ts));
            return out;
        }

        if self.replaying {
            if let Some(m) = RE_CONTAINS.captures(&t) {
                out.push(
                    ArenaEvent::Contains {
                        card_id: m[1].trim().to_owned(),
                        ts: None,
                    }
                    .with_ts(ts),
                );
            }
        }
        // 无法识别的行忽略
        out
    }
}

fn draft_run_key(line: &str) -> Option<String> {
    RE_DRAFT_DECK_ID
        .captures(line)
        .map(|c| format!("draft:{}", &c[1]))
}

fn is_hero_power_id(card_id: &str) -> bool {
    RE_HERO_POWER_ID.is_match(card_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 以下三条随 TD-02 从 hm-data 的镜像枚举并入（`Hero.snapshot` 改为 `Option<bool>` 口径）。
    #[test]
    fn mode_end_signals() {
        assert!(arena_draft_mode_ends_run("IN_REWARDS"));
        assert!(arena_draft_mode_ends_run("NO_ACTIVE_DRAFT"));
        assert!(!arena_draft_mode_ends_run("DRAFTING"));
        assert!(!arena_draft_mode_ends_run("ACTIVE_DRAFT_DECK"));
    }

    #[test]
    fn offer_ui_only_while_drafting_but_unknown_is_permissive() {
        assert!(arena_offer_ui_drafting(None));
        assert!(arena_offer_ui_drafting(Some("")));
        assert!(arena_offer_ui_drafting(Some("DRAFTING")));
        assert!(!arena_offer_ui_drafting(Some("ACTIVE_DRAFT_DECK")));
        assert!(!arena_offer_ui_drafting(Some("IN_REWARDS")));
        // B3-12：地下竞技场输后重抽
        assert!(arena_offer_ui_drafting(Some("REDRAFTING")));
    }

    #[test]
    fn snapshot_hero_does_not_flush_the_batch() {
        let hero = |snapshot| ArenaEvent::Hero {
            hero_card_id: "HERO_01".into(),
            snapshot,
            ts: None,
        };
        assert!(!arena_should_flush_contains_on_event(
            &hero(Some(true)),
            true
        ));
        assert!(arena_should_flush_contains_on_event(
            &hero(Some(false)),
            true
        ));
        assert!(arena_should_flush_contains_on_event(&hero(None), true));
        assert!(
            !arena_should_flush_contains_on_event(&hero(None), false),
            "没有在跑的批次就无所谓提交"
        );
        let contains = ArenaEvent::Contains {
            card_id: "X".into(),
            ts: None,
        };
        assert!(!arena_should_flush_contains_on_event(&contains, true));
    }

    #[test]
    fn session_dir_start_parses_full_and_date_only() {
        assert_eq!(
            parse_hearthstone_session_dir_start_ms("Logs/Hearthstone_2026_09_17_20_00_00"),
            1_789_603_200_000 + 20 * 3600 * 1000
        );
        assert_eq!(
            parse_hearthstone_session_dir_start_ms(r"C:\Logs\Hearthstone_2026-09-17"),
            1_789_603_200_000
        );
        assert_eq!(
            parse_hearthstone_session_dir_start_ms("Hearthstone_no_date"),
            0
        );
        // 越界月 / 日按 TS 的守卫拒绝
        assert_eq!(
            parse_hearthstone_session_dir_start_ms("Hearthstone_2026_13_01"),
            0
        );
    }

    #[test]
    fn pick_and_hero_and_echo_dedup() {
        let mut p = ArenaLogParser::new();
        p.reset();
        let now = 1_789_819_200_000;
        let ev = p.handle_line("D 10:00:00.0 Client chooses: 火球术 (CS2_029)", false, now);
        assert!(matches!(ev.first(), Some(ArenaEvent::Pick { .. })));
        // 回显：同 key、2s 窗口内 → 吞掉
        let ev = p.handle_line("D 10:00:00.5 Client chooses: 火球术 (CS2_029)", false, now);
        assert!(ev.is_empty());
        // 英雄技能忽略
        let ev = p.handle_line("D 10:00:02.0 Client chooses: 技能 (HERO_06bp)", false, now);
        assert!(ev.is_empty());
        let ev = p.handle_line(
            "D 10:00:03.0 DraftManager.OnHeroChosen - Hero Card = HERO_06",
            false,
            now,
        );
        assert!(matches!(ev.first(), Some(ArenaEvent::Hero { .. })));
    }

    /// 真机缺陷 #11 附带核查（2026-10-14 `draft:9536685330`）：选英雄时的 `Client chooses` 只是查看，
    /// 轮次英雄只取 `OnChosen(): hero=`；没有选定行的旧日志在第一张选牌前按最后一次查看补一次。
    #[test]
    fn hero_previews_wait_for_on_chosen() {
        let now = 1_789_819_200_000;
        let heroes = |ev: &[ArenaEvent]| -> Vec<String> {
            ev.iter()
                .filter_map(|e| match e {
                    ArenaEvent::Hero { hero_card_id, .. } => Some(hero_card_id.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut p = ArenaLogParser::new();
        p.reset();
        let mut seen = Vec::new();
        for line in [
            "D 20:54:45.0479343 DraftManager.OnBegin - Got new draft deck with ID: 9536685330",
            "D 20:54:53.4843561 Client chooses: 勇士泰兰德 (HERO_09aa)",
            "D 20:54:55.3358714 Client chooses: 冬天爷爷麦格尼 (HERO_01q)",
            "D 21:01:29.1911934 Client chooses: 芬利与梅森 (HERO_04bs)",
        ] {
            seen.extend(heroes(&p.handle_line(line, false, now)));
        }
        assert!(seen.is_empty(), "查看不改轮次英雄");
        let ev = p.handle_line(
            "D 21:02:07.6491760 DraftManager.OnChosen(): hero=HERO_09aa",
            false,
            now,
        );
        assert_eq!(heroes(&ev), vec!["HERO_09aa"]);
        let ev = p.handle_line(
            "D 21:03:43.2786130 Client chooses: 黑暗帝国之刃 (BE_227)",
            false,
            now,
        );
        assert!(heroes(&ev).is_empty(), "已选定，不再补");
        assert!(matches!(ev.first(), Some(ArenaEvent::Pick { .. })));

        // 旧日志没有选定行：第一张选牌前按最后一次查看补英雄
        let mut p = ArenaLogParser::new();
        p.reset();
        let _ = p.handle_line("D 10:00:00.0 DraftManager.OnBegin()", false, now);
        let _ = p.handle_line("D 10:00:01.0 Client chooses: 甲 (HERO_08)", false, now);
        let _ = p.handle_line("D 10:00:02.0 Client chooses: 乙 (HERO_02)", false, now);
        let ev = p.handle_line("D 10:00:05.0 Client chooses: 火球术 (CS2_029)", false, now);
        assert_eq!(heroes(&ev), vec!["HERO_02"]);
        assert!(matches!(ev.get(1), Some(ArenaEvent::Pick { .. })));
    }

    #[test]
    fn contains_snapshot_emits_begin_then_cards() {
        let mut p = ArenaLogParser::new();
        p.reset();
        let now = 1_789_819_200_000;
        let ev = p.handle_line(
            "D 10:00:00.0 DraftManager.OnChoicesAndContents - Draft Deck ID: 42, Hero Card = HERO_06",
            false,
            now,
        );
        assert_eq!(ev.len(), 2);
        assert!(
            matches!(&ev[0], ArenaEvent::ContainsBegin { run_key: Some(k), .. } if k == "draft:42")
        );
        assert!(ev[1].snapshot_flag());
        let ev = p.handle_line(
            "D 10:00:00.0 DraftManager.OnChoicesAndContents - Draft deck contains card CS2_029",
            false,
            now,
        );
        assert_eq!(ev.len(), 1);
        assert!(matches!(&ev[0], ArenaEvent::Contains { card_id, .. } if card_id == "CS2_029"));
    }

    /// IR-B-04：含 `Redraft` 的 DraftManager 事件一律是重抽开始，不得落进 Begin 分支开新一轮；
    /// 普通 `OnBegin` 照旧是新一轮。
    #[test]
    fn redraft_lines_never_open_a_new_run() {
        let mut p = ArenaLogParser::new();
        p.reset();
        let now = 1_789_819_200_000;
        for line in [
            "D 10:00:00.0 DraftManager.OnBeginRedraft()",
            "D 10:00:01.0 DraftManager.OnRedraftBegin - Draft Deck ID: 42",
        ] {
            let ev = p.handle_line(line, false, now);
            assert_eq!(ev.len(), 1, "{line}");
            assert!(
                matches!(ev[0], ArenaEvent::RedraftBegin { .. }),
                "{line} 应是重抽开始：{ev:?}"
            );
        }
        let ev = p.handle_line(
            "D 10:00:02.0 DraftManager.OnBegin - Draft Deck ID: 42",
            false,
            now,
        );
        assert!(
            matches!(&ev[0], ArenaEvent::Begin { run_key: Some(k), .. } if k == "draft:42"),
            "{ev:?}"
        );
    }

    #[test]
    fn rollback_scan_counts_day_flips() {
        let text = "D 09:00:00.0 a\r\nD 08:00:00.0 b\r\nD 07:00:00.0 c\r\n";
        let scan = scan_catchup_day_rollbacks(text, 8 * 3600 * 1000).expect("应有带时间的行");
        assert_eq!(scan.first_tod_ms, 9 * 3600 * 1000);
        assert_eq!(scan.rollbacks, 0); // 每步回退 1h，不超过 >1h 阈值
    }
}
