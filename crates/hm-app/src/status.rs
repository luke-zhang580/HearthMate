//! 主窗壳的宿主 VM（`AppState.status`，WASM 重写批 1 / 批 2；台账 `ir2/raw/C.md` §1.1 M-00 / M-01 / M-02）。
//!
//! # 健康汇总不再扫 DOM
//!
//! TS 主窗的侧栏健康胶囊、结论条与各组标题计数，都出自 `app.ts` 的 `summarizeStatusRows`：
//! `renderStatus` 先用 44 处 `setV` 把状态页每一行写成六态之一（`.kv` 上的 `ok` / `warn` / `err` /
//! `info` / `unknown` 类，或 `hidden` 整行收起），再回头扫描 `#tab-status .st-group .kv` 的类名数
//! err / warn / unknown。WASM 渲染层没有这份 DOM 可扫，于是搬到宿主：`row_states` 取每行的档位，`health_of`
//! 再按 `summarizeStatusRows` / `pickFirstErr` / `healthKind` / `pillErrText` / `groupAttentionText` 的口径汇总，
//! 由 [`status_vm`] 每帧装进 `StatusVM.health`。
//!
//! # 行级判定只有一份（WASM 批 2）
//!
//! 批 1 在这里另写了一份「只定档位」的逐行判定；批 2 起整页（文案 / 动作 / 悬停）由
//! [`crate::status_page`] 逐行对照 `renderStatus` 判定，[`status_vm`] 用**同一份**行位（`row_slots`，真实设置）
//! 既出整页又算汇总——改一处两边一起变。只有 err / warn / unknown 三档计入汇总，`ok` 与 `info` 的区分不影响结果。
//! 设置（[`StatusPageSettings`](crate::status_page::StatusPageSettings)）只改文案、动作与 `st-mem-arena`
//! 一行的显隐（专家模式才露出；该行恒 info、不计入汇总），所以汇总不随设置变。
//!
//! JS 的真值判断逐项照搬：字符串「有值且非空」、布尔「为 true」、数字「非 0」（见 `text_on` /
//! `flag_on`）。行的顺序与分组就是 `src/renderer/index.html` 里 `.st-group` 的 DOM 顺序。

use hm_core::types::{
    CardsDbVM, GameVM, HsVM, StatusGroup, StatusGroupHealthVM, StatusHealthKind, StatusHealthRowVM,
    StatusHealthVM, StatusPillVM, StatusRowKind, StatusTone, StatusVM,
};

use crate::status_page::{RowSlot, StatusPageExtras};

/// 状态页行的六态（外加整行收起）；只有 [`RowState::Err`] / [`RowState::Warn`] /
/// [`RowState::Unknown`] 计入汇总。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    /// 整行 `hidden`（不计入）
    Hidden,
    Ok,
    /// 过程提示 / 无状态说明行（不计入）
    Info,
    Warn,
    Err,
    /// 与 warn 同档计入「待处理」
    Unknown,
}

impl RowState {
    /// 露出的行按色档取态。
    fn of(tone: StatusTone) -> Self {
        match tone {
            StatusTone::Ok => RowState::Ok,
            StatusTone::Info => RowState::Info,
            StatusTone::Warn => RowState::Warn,
            StatusTone::Err => RowState::Err,
            StatusTone::Unknown => RowState::Unknown,
        }
    }
}

/// 状态页用到的设置开关（`state.settings` 里那几项；TS 读的是脱敏后的设置分片，这几项不受脱敏影响）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusFlags {
    pub overlay_enabled: bool,
    pub click_through_locked: bool,
    pub obs_enabled: bool,
    pub twitch_enabled: bool,
    pub http_overlay_enabled: bool,
    pub cloud_stats_enabled: bool,
    pub memory_reader_enabled: bool,
}

impl StatusFlags {
    /// 从设置里取（帧装配的壳层段在 `Ctx` 锁内调用，微秒级）。
    #[must_use]
    pub fn from_settings(settings: &crate::settings::SettingsStore) -> Self {
        StatusFlags {
            overlay_enabled: settings.flag("overlayEnabled"),
            click_through_locked: settings.flag("clickThroughLocked"),
            obs_enabled: settings.flag("obsEnabled"),
            twitch_enabled: settings.flag("twitchEnabled"),
            http_overlay_enabled: settings.flag("httpOverlayEnabled"),
            cloud_stats_enabled: settings.flag("cloudStatsEnabled"),
            memory_reader_enabled: settings.flag("memoryReaderEnabled"),
        }
    }
}

/// [`status_vm`] 的输入：整帧里状态页读到的那几片。
#[derive(Debug, Clone, Copy)]
pub struct StatusInput<'a> {
    pub hs: &'a HsVM,
    pub cards_db: &'a CardsDbVM,
    pub game: &'a GameVM,
    pub flags: StatusFlags,
    /// `state.cloud?.degraded`（云统计分片原值；是否启用由 [`StatusFlags::cloud_stats_enabled`] 另判）
    pub cloud_degraded: bool,
    /// `state.cloud?.archetypesStale`
    pub archetypes_stale: bool,
    /// `state.cloud?.archetypesPatch`（原型库行复述的标注补丁号，WASM 批 2）
    pub archetypes_patch: Option<&'a str>,
    /// 活动集战绩里有竞技场局（TS 看的是战绩页已加载的那一页缓存，宿主看整个活动集——只会更早亮起）
    pub has_arena_match: bool,
}

/// 字符串字段的 JS 真值：有值且非空。
pub(crate) fn text_on(v: Option<&str>) -> bool {
    v.is_some_and(|s| !s.is_empty())
}

/// 可选布尔的 JS 真值：为 `true`。
pub(crate) fn flag_on(v: Option<bool>) -> bool {
    v == Some(true)
}

/// 安装目录被拒的原因码是否算数（`app.ts` 的 `hsPathRejectedCode`）：只在确实没找到炉石时。
pub(crate) fn hs_path_rejected(hs: &HsVM) -> bool {
    !text_on(hs.hs_path.as_deref()) && text_on(hs.hs_path_rejected.as_deref())
}

/// 行位 → 档位（收起的行是 [`RowState::Hidden`]）。
fn row_states(slots: &[RowSlot]) -> Vec<(&'static str, StatusGroup, RowState)> {
    slots
        .iter()
        .map(|slot| {
            (
                slot.id,
                slot.group,
                slot.line
                    .as_ref()
                    .map_or(RowState::Hidden, |line| RowState::of(line.tone)),
            )
        })
        .collect()
}

/// 结论条 / 侧栏胶囊复述哪条 err（`app.ts` 的 `ERR_PRIORITY`，F2-03）：安装目录 → 跟窗 → 日志配置 →
/// 存档，其余按页面顺序。
const ERR_PRIORITY: [&str; 4] = ["st-hspath", "st-hswindow", "st-logconfig", "st-store"];

/// `pickFirstErr`（`app.ts:596-602`）：`ids` 是页面顺序的 err 行 id。
pub(crate) fn pick_first_err<'a>(ids: &[&'a str]) -> Option<&'a str> {
    ERR_PRIORITY
        .iter()
        .find_map(|want| ids.iter().find(|id| **id == *want).copied())
        .or_else(|| ids.first().copied())
}

/// 四组的页面顺序（`groups` 恒按它给四项）。
const GROUP_ORDER: [StatusGroup; 4] = [
    StatusGroup::Game,
    StatusGroup::Data,
    StatusGroup::Integrations,
    StatusGroup::System,
];

/// 健康汇总（`summarizeStatusRows` + `pickFirstErr` + `healthKind` + 侧栏胶囊文案）：`states` 是页面顺序的行档位。
fn health_of(hs: &HsVM, states: &[(&'static str, StatusGroup, RowState)]) -> StatusHealthVM {
    let rows: Vec<StatusHealthRowVM> = states
        .iter()
        .filter_map(|&(id, group, state)| {
            let kind = match state {
                RowState::Err => StatusRowKind::Err,
                RowState::Warn => StatusRowKind::Warn,
                RowState::Unknown => StatusRowKind::Unknown,
                RowState::Hidden | RowState::Ok | RowState::Info => return None,
            };
            Some(StatusHealthRowVM {
                id: id.to_string(),
                group,
                kind,
            })
        })
        .collect();
    let count = |kind: StatusRowKind| -> i64 {
        rows.iter().filter(|r| r.kind == kind).fold(0, |n, _| n + 1)
    };
    let (err, warn, unknown) = (
        count(StatusRowKind::Err),
        count(StatusRowKind::Warn),
        count(StatusRowKind::Unknown),
    );
    let first_of = |kind: StatusRowKind| rows.iter().find(|r| r.kind == kind).map(|r| r.id.clone());
    let err_ids: Vec<&str> = rows
        .iter()
        .filter(|r| r.kind == StatusRowKind::Err)
        .map(|r| r.id.as_str())
        .collect();
    let first_err = pick_first_err(&err_ids).map(str::to_string);
    let groups = GROUP_ORDER
        .iter()
        .map(|&group| {
            let (e, p) = rows
                .iter()
                .filter(|r| r.group == group)
                .fold((0, 0), |(e, p), r| match r.kind {
                    StatusRowKind::Err => (e + 1, p),
                    StatusRowKind::Warn | StatusRowKind::Unknown => (e, p + 1),
                });
            StatusGroupHealthVM {
                group,
                err: e,
                pending: p,
            }
        })
        .collect();
    let pill = if err > 0 {
        // 安装目录报错说「未找到炉石」（它自带去向），手填目录被拒 / 其余只报错误条数（F2-03 / IR-H2-08）
        if first_err.as_deref() == Some("st-hspath") && !hs_path_rejected(hs) {
            pill_text("status.health.err", None, false)
        } else {
            pill_text("status.health.errors", Some(err), true)
        }
    } else if warn + unknown > 0 {
        pill_text("status.health.pending", Some(warn + unknown), false)
    } else {
        pill_text("status.health.ok", None, false)
    };
    StatusHealthVM {
        kind: if err > 0 {
            StatusHealthKind::Err
        } else if warn + unknown > 0 {
            StatusHealthKind::Warn
        } else {
            StatusHealthKind::Ok
        },
        err,
        warn,
        unknown,
        first_err,
        first_warn: first_of(StatusRowKind::Warn),
        first_unknown: first_of(StatusRowKind::Unknown),
        rows,
        groups,
        pill,
    }
}

fn pill_text(key: &str, n: Option<i64>, plural: bool) -> StatusPillVM {
    StatusPillVM {
        key: key.to_string(),
        n,
        plural,
    }
}

/// 竞技场上下文（`app.ts` 的 `hasArenaContext`）：全量轮次数 → 本赛季轮次数 → 三选一评分 /
/// SetDraftMode → 侧车候选 → 当前是竞技场局 → 活动集战绩里有竞技场局，任一即真。
#[must_use]
pub fn arena_context(input: &StatusInput<'_>) -> bool {
    let hs = input.hs;
    hs.arena_runs_total.is_some_and(|n| n > 0)
        || hs.arena_season.as_ref().is_some_and(|s| s.games > 0)
        || hs.arena_offer.is_some()
        || text_on(hs.arena_draft_mode.as_deref())
        || hs
            .mem_reader
            .as_ref()
            .and_then(|m| m.arena_choices.as_ref())
            .is_some_and(|c| !c.is_empty())
        || hm_core::game_type::is_arena_type(input.game.game_type.as_deref())
        || input.has_arena_match
}

/// `AppState.status`（每帧装配时调用；输入全是整帧里已有的字段，纯计算、不取锁）：健康汇总 + 竞技场上下文
///（批 1）+ 状态页整页与首启引导（批 2）。行级判定只算一次，汇总与整页共用。
#[must_use]
pub fn status_vm(input: &StatusInput<'_>, extras: &StatusPageExtras<'_>) -> StatusVM {
    let slots = crate::status_page::row_slots(input, extras.settings);
    let health = health_of(input.hs, &row_states(&slots));
    let onboarding = crate::onboarding::onboarding_vm(input, extras.settings);
    let page = crate::status_page::status_page_vm(
        input,
        extras,
        slots,
        &health,
        onboarding.active,
        onboarding.ready,
    );
    StatusVM {
        health,
        arena_context: arena_context(input),
        page: Some(page),
        onboarding: Some(onboarding),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status_page::StatusPageSettings;
    use hm_core::types::{
        ArenaDeckFrameStat, ArenaSeasonVM, CardsDbRelatedError, CardsDbStatus,
        HotkeyRegisterFailure, HsWindowMode, HsWindowVM, IngestIssue, LoopHealthVM, MemReaderVM,
        NetHealthVM, PendingMatchWritesVM, RestoreNoticeKind, RestoreNoticeVM, SecretIssueKind,
        StoreIssue,
    };

    /// 一切正常的底：找到炉石与日志目录、炉石在跑、卡库就绪、悬浮层开着没锁、四个可选集成全关。
    fn healthy() -> (HsVM, CardsDbVM, GameVM, StatusFlags) {
        let hs = HsVM {
            hs_path: Some("C:\\Hearthstone".into()),
            logs_dir: Some("C:\\Hearthstone\\Logs".into()),
            process_running: true,
            ..HsVM::default()
        };
        let db = CardsDbVM {
            status: CardsDbStatus::Ready,
            count: 9000,
            ..CardsDbVM::default()
        };
        let flags = StatusFlags {
            overlay_enabled: true,
            ..StatusFlags::default()
        };
        (hs, db, GameVM::default(), flags)
    }

    fn input<'a>(
        hs: &'a HsVM,
        db: &'a CardsDbVM,
        game: &'a GameVM,
        flags: StatusFlags,
    ) -> StatusInput<'a> {
        StatusInput {
            hs,
            cards_db: db,
            game,
            flags,
            cloud_degraded: false,
            archetypes_stale: false,
            archetypes_patch: None,
            has_arena_match: false,
        }
    }

    /// 全部状态行的档位（页面顺序，27 行），缺省设置——批 1 的逐行用例只看档位；`st-mem-arena` 在缺省（普通模式）下
    /// 恒收起，它恒 info、不计入汇总，所以汇总与按真实设置算的 [`status_vm`] 一致（NEW-w2-status-02：此前是两个无生产
    /// 调用方的 `pub fn`）。
    fn status_rows(input: &StatusInput<'_>) -> Vec<(&'static str, StatusGroup, RowState)> {
        row_states(&crate::status_page::row_slots(
            input,
            &StatusPageSettings::default(),
        ))
    }

    /// 缺省设置下的健康汇总。
    fn status_health(input: &StatusInput<'_>) -> StatusHealthVM {
        health_of(input.hs, &status_rows(input))
    }

    fn ids(h: &StatusHealthVM) -> Vec<(&str, StatusRowKind)> {
        h.rows.iter().map(|r| (r.id.as_str(), r.kind)).collect()
    }

    /// 全绿：胶囊「一切正常」、四组计数恒四项且为 0。
    #[test]
    fn healthy_frame_is_ok() {
        let (hs, db, game, flags) = healthy();
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(h.kind, StatusHealthKind::Ok);
        assert!(h.rows.is_empty(), "{:?}", ids(&h));
        assert_eq!((h.err, h.warn, h.unknown), (0, 0, 0));
        assert_eq!(h.pill, pill_text("status.health.ok", None, false));
        assert_eq!(
            h.groups.iter().map(|g| g.group).collect::<Vec<_>>(),
            GROUP_ORDER.to_vec()
        );
        assert!(h.groups.iter().all(|g| g.err == 0 && g.pending == 0));
        assert!(h.first_err.is_none() && h.first_warn.is_none() && h.first_unknown.is_none());
    }

    /// 缺省帧（什么都没探到）：安装目录 err、日志目录 warn，进程不在跑只是 info；
    /// 胶囊按「未找到炉石」说（F2-03），复述行是安装目录。
    #[test]
    fn nothing_found_says_hs_not_found() {
        let hs = HsVM::default();
        let db = CardsDbVM::default();
        let game = GameVM::default();
        let flags = StatusFlags {
            overlay_enabled: true,
            ..StatusFlags::default()
        };
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-hspath", StatusRowKind::Err),
                ("st-logsdir", StatusRowKind::Warn),
            ]
        );
        assert_eq!(h.kind, StatusHealthKind::Err);
        assert_eq!(h.first_err.as_deref(), Some("st-hspath"));
        assert_eq!(h.first_warn.as_deref(), Some("st-logsdir"));
        assert_eq!(h.pill, pill_text("status.health.err", None, false));
        assert_eq!(
            (h.groups[0].err, h.groups[0].pending),
            (1, 1),
            "游戏组 1 错 1 待处理"
        );
    }

    /// 手填目录被拒（IR-H2-08）：胶囊不再叫人「去指定安装目录」，改报错误条数（走复数）。
    #[test]
    fn rejected_hs_path_pill_counts_errors() {
        let (mut hs, db, game, flags) = healthy();
        hs.hs_path = None;
        hs.hs_path_rejected = Some("notHs".into());
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(h.first_err.as_deref(), Some("st-hspath"));
        assert_eq!(h.pill, pill_text("status.health.errors", Some(1), true));
    }

    /// ERR_PRIORITY（F2-03）：独占全屏排在页面更靠前的存档 / 热键之前；不在优先表里的按页面顺序。
    #[test]
    fn first_err_follows_err_priority_then_page_order() {
        let (mut hs, db, game, mut flags) = healthy();
        flags.memory_reader_enabled = true;
        hs.mem_reader = Some(MemReaderVM {
            attached: true,
            ..MemReaderVM::default()
        });
        hs.hs_window = Some(HsWindowVM {
            mode: Some(HsWindowMode::Fullscreen),
            ..HsWindowVM::default()
        });
        hs.auto_launch_error = Some("denied".into());
        hs.store_issues = Some(vec![StoreIssue::default()]);
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-store", StatusRowKind::Err),
                ("st-hswindow", StatusRowKind::Err),
                ("st-autolaunch", StatusRowKind::Err),
            ],
            "页面顺序：数据组存档 → 集成组跟窗 → 系统组自启"
        );
        assert_eq!(
            h.first_err.as_deref(),
            Some("st-hswindow"),
            "跟窗优先于存档"
        );
        assert_eq!(h.pill, pill_text("status.health.errors", Some(3), true));
        // 优先表里一条都没有：按页面顺序取第一条
        hs.hs_window = None;
        hs.store_issues = None;
        hs.hotkey_register_error = Some("Alt+H".into());
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-hswindow", StatusRowKind::Warn),
                ("st-hotkey", StatusRowKind::Err),
                ("st-autolaunch", StatusRowKind::Err),
            ],
            "侧车开着却没上报窗口 → 跟窗 warn；旧宿主只给 hotkeyRegisterError 也算热键失败"
        );
        assert_eq!(h.first_err.as_deref(), Some("st-hotkey"));
    }

    /// unknown 与 warn 同档（IR-E-12）：只有「本地玩家未识别」时结论条 / 胶囊不能仍全绿；
    /// 胶囊按 `status.health.pending` 报 warn + unknown 的合计（不走复数）。
    #[test]
    fn unknown_counts_as_pending() {
        let (hs, db, mut game, flags) = healthy();
        game.local_unresolved = Some(true);
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![("st-local-unresolved", StatusRowKind::Unknown)]
        );
        assert_eq!(h.kind, StatusHealthKind::Warn);
        assert_eq!(h.first_unknown.as_deref(), Some("st-local-unresolved"));
        assert_eq!(h.pill, pill_text("status.health.pending", Some(1), false));
        let data = h
            .groups
            .iter()
            .find(|g| g.group == StatusGroup::Data)
            .expect("数据组");
        assert_eq!((data.err, data.pending), (0, 1));
    }

    /// IR2-E-18 / IR2-G-02：进行中类（卡库首次下载、日志追赶、后台更新 / 等待数据源）记 info 不计入；
    /// 数据降级（落后且连不上 / 更新失败）至少 warn；联网增强失败合成一行 warn，云统计降级本行只写 info。
    #[test]
    fn progress_rows_are_info_and_degradations_are_warn() {
        let (mut hs, mut db, game, mut flags) = healthy();
        hs.catchup = Some(hm_core::types::CatchupVM::default());
        db.status = CardsDbStatus::Downloading;
        let h = status_health(&input(&hs, &db, &game, flags));
        assert!(h.rows.is_empty(), "首次下载 / 追赶都是 info：{:?}", ids(&h));
        // 卡库就绪但落后于游戏：数据源还没发布这个 build → info；连不上数据源 → warn；更新失败 → warn
        db.status = CardsDbStatus::Ready;
        db.game_build = Some(200);
        db.build = Some(190);
        db.latest_build = Some(190);
        assert!(status_health(&input(&hs, &db, &game, flags))
            .rows
            .is_empty());
        db.latest_build = Some(200);
        assert!(
            status_health(&input(&hs, &db, &game, flags))
                .rows
                .is_empty(),
            "后台正要更新"
        );
        db.latest_build = None;
        assert_eq!(
            ids(&status_health(&input(&hs, &db, &game, flags))),
            vec![("st-cards", StatusRowKind::Warn)]
        );
        db.latest_build = Some(200);
        db.error = Some("gate".into());
        assert_eq!(
            ids(&status_health(&input(&hs, &db, &game, flags))),
            vec![("st-cards", StatusRowKind::Warn)]
        );
        // 不落后但上次刷新失败 → warn；首次下载失败 → err
        db.game_build = None;
        assert_eq!(
            ids(&status_health(&input(&hs, &db, &game, flags))),
            vec![("st-cards", StatusRowKind::Warn)]
        );
        db.status = CardsDbStatus::Error;
        assert_eq!(
            ids(&status_health(&input(&hs, &db, &game, flags))),
            vec![("st-cards", StatusRowKind::Err)]
        );
        // 云统计降级：云统计行 info，失败并进网络行按 warn 计一次
        db = CardsDbVM {
            status: CardsDbStatus::Ready,
            ..CardsDbVM::default()
        };
        flags.cloud_stats_enabled = true;
        hs.cloud_stats_fetched_at = Some(1);
        let mut inp = input(&hs, &db, &game, flags);
        inp.cloud_degraded = true;
        assert_eq!(
            ids(&status_health(&inp)),
            vec![("st-net", StatusRowKind::Warn)]
        );
        // 衍生关系失败 / 更新检查失败 / 国服兜底 / 离线快照都并进同一行
        let mut db2 = db.clone();
        db2.related_error = Some(CardsDbRelatedError {
            message: "timeout".into(),
            ..CardsDbRelatedError::default()
        });
        let h = status_health(&input(&hs, &db2, &game, flags));
        assert_eq!(ids(&h), vec![("st-net", StatusRowKind::Warn)]);
        hs.net_health = Some(NetHealthVM {
            slow: true,
            ..NetHealthVM::default()
        });
        hs.update_check_error = Some("dns".into());
        let h = status_health(&input(&hs, &db2, &game, flags));
        assert_eq!(h.warn, 1, "合成一行：{:?}", ids(&h));
    }

    /// 云统计行四档（`renderCloudStatsRow`）：只有过期缓存 warn；有时钟 ok；拉取中 warn；关闭收起。
    #[test]
    fn cloud_row_tiers() {
        let (mut hs, db, game, mut flags) = healthy();
        let row = |hs: &HsVM, flags: StatusFlags| {
            status_rows(&input(hs, &db, &game, flags))
                .into_iter()
                .find(|(id, _, _)| *id == "st-cloud")
                .map(|(_, _, s)| s)
                .expect("有云统计行")
        };
        assert_eq!(row(&hs, flags), RowState::Hidden);
        flags.cloud_stats_enabled = true;
        assert_eq!(row(&hs, flags), RowState::Warn, "拉取中");
        hs.cloud_stats_updated_at = Some(1_700_000_000_000);
        assert_eq!(row(&hs, flags), RowState::Ok);
        hs.cloud_stats_updated_at = None;
        hs.cloud_stats_stale_at = Some(1_700_000_000_000);
        assert_eq!(row(&hs, flags), RowState::Warn, "只有过期缓存");
        hs.cloud_stats_fetched_at = Some(1_700_000_100_000);
        assert_eq!(row(&hs, flags), RowState::Ok, "本轮抓到过新鲜数据");
    }

    /// 集成与系统行：关闭即收起；OBS / Twitch 的 err / warn / ok 分支；浏览器源启动失败 err。
    #[test]
    fn integrations_and_system_rows() {
        let (mut hs, db, game, mut flags) = healthy();
        flags.obs_enabled = true;
        flags.twitch_enabled = true;
        flags.http_overlay_enabled = true;
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-obs", StatusRowKind::Warn),
                ("st-twitch", StatusRowKind::Warn),
                ("st-http-overlay", StatusRowKind::Err),
            ],
            "都没连上 / 浏览器源没就绪"
        );
        hs.obs_connected = Some(true);
        hs.twitch_connected = Some(true);
        hs.http_overlay_ready = Some(true);
        assert!(status_health(&input(&hs, &db, &game, flags))
            .rows
            .is_empty());
        hs.obs_foreign_recording = Some(true);
        hs.twitch_secret_issue = Some(SecretIssueKind::Missing);
        hs.http_overlay_token_reset = Some(true);
        hs.hotkey_register_failures = Some(vec![HotkeyRegisterFailure::default()]);
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-obs", StatusRowKind::Warn),
                ("st-twitch", StatusRowKind::Err),
                ("st-http-token", StatusRowKind::Err),
                ("st-hotkey", StatusRowKind::Err),
            ]
        );
        hs.obs_remote_blocked = Some(true);
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(h.rows[0].kind, StatusRowKind::Err, "地址被拒优先于外部录像");
        let integrations = &h.groups[2];
        assert_eq!((integrations.err, integrations.pending), (3, 0));
    }

    /// 数据组其余行：落库队列 warn / 永久失败 err、常驻循环重启 warn、摄入故障 err、
    /// 恢复延期 warn / 失败 err（成功只 toast 不占行）、原型库过期 warn、更新可用 info。
    #[test]
    fn data_group_rows() {
        let (mut hs, db, game, flags) = healthy();
        hs.update_available = Some("v9.9.9".into());
        hs.pending_match_writes = Some(PendingMatchWritesVM {
            retrying: 2,
            ..PendingMatchWritesVM::default()
        });
        hs.loop_health = Some(LoopHealthVM {
            restarts: 1,
            ..LoopHealthVM::default()
        });
        hs.log_ingest_issues = Some(vec![IngestIssue::default()]);
        hs.restore_notice = Some(RestoreNoticeVM {
            kind: RestoreNoticeKind::Deferred,
            ..RestoreNoticeVM::default()
        });
        let mut inp = input(&hs, &db, &game, flags);
        inp.archetypes_stale = true;
        assert_eq!(
            ids(&status_health(&inp)),
            vec![
                ("st-pending-matches", StatusRowKind::Warn),
                ("st-loops", StatusRowKind::Warn),
                ("st-ingest", StatusRowKind::Err),
                ("st-restore", StatusRowKind::Warn),
                ("st-archetypes", StatusRowKind::Warn),
            ]
        );
        hs.pending_match_writes = Some(PendingMatchWritesVM {
            failed: 1,
            ..PendingMatchWritesVM::default()
        });
        hs.restore_notice = Some(RestoreNoticeVM {
            kind: RestoreNoticeKind::Applied,
            ..RestoreNoticeVM::default()
        });
        hs.log_ingest_issues = None;
        hs.log_ingest_error = Some("watcher degraded".into());
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-pending-matches", StatusRowKind::Err),
                ("st-loops", StatusRowKind::Warn),
                ("st-ingest", StatusRowKind::Err),
            ]
        );
        assert_eq!(h.first_err.as_deref(), Some("st-pending-matches"));
    }

    /// 悬浮层开关行（F2-02）与日志配置行（F2-01）：关掉 warn、锁定 info；写失败 err、需重启 warn。
    #[test]
    fn overlay_switch_and_log_config_rows() {
        let (mut hs, db, game, mut flags) = healthy();
        flags.overlay_enabled = false;
        hs.log_config_changed = Some(true);
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(
            ids(&h),
            vec![
                ("st-logconfig", StatusRowKind::Warn),
                ("st-overlay", StatusRowKind::Warn),
            ]
        );
        assert_eq!(h.pill, pill_text("status.health.pending", Some(2), false));
        flags.overlay_enabled = true;
        flags.click_through_locked = true;
        hs.log_config_error = Some("EPERM".into());
        let h = status_health(&input(&hs, &db, &game, flags));
        assert_eq!(ids(&h), vec![("st-logconfig", StatusRowKind::Err)]);
        assert_eq!(h.first_err.as_deref(), Some("st-logconfig"));
        // 进程探测失败且没在跑 → err；在跑时探测失败不算
        hs.log_config_error = None;
        hs.log_config_changed = None;
        hs.process_running = false;
        hs.process_detection_error = Some(true);
        assert_eq!(
            ids(&status_health(&input(&hs, &db, &game, flags))),
            vec![("st-process", StatusRowKind::Err)]
        );
    }

    /// NEW-w2-status-02：设置只改 `st-mem-arena` 一行的显隐（专家模式才露出），该行恒 info——[`status_vm`] 按真实设置
    /// 出的整页多了这一行，健康汇总却与缺省设置下的一致。
    #[test]
    fn health_ignores_page_settings_even_when_mem_arena_shows() {
        let (mut hs, db, game, mut flags) = healthy();
        flags.memory_reader_enabled = true;
        hs.mem_reader = Some(MemReaderVM {
            attached: true,
            arena_deck_frame_stats: Some(
                [(
                    "run/nonEmpty/scene10".to_string(),
                    ArenaDeckFrameStat {
                        frames: 120,
                        ..ArenaDeckFrameStat::default()
                    },
                )]
                .into_iter()
                .collect(),
            ),
            ..MemReaderVM::default()
        });
        let inp = input(&hs, &db, &game, flags);
        let expert = StatusPageSettings {
            ui_mode: hm_core::types::UiMode::Expert,
            ..StatusPageSettings::default()
        };
        let vm = status_vm(
            &inp,
            &StatusPageExtras {
                settings: &expert,
                session: None,
            },
        );
        let page = vm.page.as_ref().expect("整页");
        let arena = page
            .rows
            .iter()
            .find(|r| r.id == "st-mem-arena")
            .expect("专家模式露出");
        assert_eq!(arena.tone, StatusTone::Info);
        assert!(
            status_rows(&inp)
                .iter()
                .any(|&(id, _, s)| id == "st-mem-arena" && s == RowState::Hidden),
            "缺省（普通模式）收起"
        );
        assert_eq!(vm.health, status_health(&inp));
    }

    /// 侧车行：未读到 / 出错 / 权限被拒 / 未附加 / 偏移可疑 / 选秀漏读都是 warn（IR2-G-02：可选增强不算错误）；
    /// 关着收起；附加正常 ok。
    #[test]
    fn memory_reader_row_is_at_most_warn() {
        let (mut hs, db, game, mut flags) = healthy();
        let row = |hs: &HsVM, flags: StatusFlags| {
            status_rows(&input(hs, &db, &game, flags))
                .into_iter()
                .find(|(id, _, _)| *id == "st-mem")
                .map(|(_, _, s)| s)
                .expect("有侧车行")
        };
        assert_eq!(row(&hs, flags), RowState::Hidden, "关着收起");
        flags.memory_reader_enabled = true;
        assert_eq!(row(&hs, flags), RowState::Warn, "侧车没上报");
        hs.mem_reader = Some(MemReaderVM {
            attached: true,
            ..MemReaderVM::default()
        });
        assert_eq!(row(&hs, flags), RowState::Ok);
        for broken in [
            MemReaderVM {
                attached: true,
                error: Some("sidecar error".into()),
                ..MemReaderVM::default()
            },
            MemReaderVM {
                attached: true,
                access_denied: Some(true),
                ..MemReaderVM::default()
            },
            MemReaderVM::default(),
            MemReaderVM {
                attached: true,
                offsets_suspect: Some(true),
                ..MemReaderVM::default()
            },
            MemReaderVM {
                attached: true,
                arena_miss: Some("no choices".into()),
                ..MemReaderVM::default()
            },
        ] {
            hs.mem_reader = Some(broken);
            assert_eq!(row(&hs, flags), RowState::Warn, "{:?}", hs.mem_reader);
        }
    }

    /// `hasArenaContext` 的每一路信号都能单独点亮；什么都没有时为假。
    #[test]
    fn arena_context_signals() {
        let (hs, db, game, flags) = healthy();
        assert!(!arena_context(&input(&hs, &db, &game, flags)));
        let lit = |hs: HsVM, game: GameVM, has_match: bool| {
            let mut inp = input(&hs, &db, &game, flags);
            inp.has_arena_match = has_match;
            arena_context(&inp)
        };
        assert!(lit(
            HsVM {
                arena_runs_total: Some(3),
                ..hs.clone()
            },
            game.clone(),
            false
        ));
        assert!(lit(
            HsVM {
                arena_season: Some(ArenaSeasonVM {
                    games: 1,
                    ..ArenaSeasonVM::default()
                }),
                ..hs.clone()
            },
            game.clone(),
            false
        ));
        assert!(lit(
            HsVM {
                arena_draft_mode: Some("DRAFTING".into()),
                ..hs.clone()
            },
            game.clone(),
            false
        ));
        assert!(lit(
            HsVM {
                mem_reader: Some(MemReaderVM {
                    arena_choices: Some(vec!["A".into(), "B".into(), "C".into()]),
                    ..MemReaderVM::default()
                }),
                ..hs.clone()
            },
            game.clone(),
            false
        ));
        assert!(lit(
            hs.clone(),
            GameVM {
                game_type: Some("GT_UNDERGROUND_ARENA".into()),
                ..GameVM::default()
            },
            false
        ));
        assert!(lit(hs.clone(), game.clone(), true));
        assert!(!lit(
            HsVM {
                arena_runs_total: Some(0),
                arena_draft_mode: Some(String::new()),
                ..hs.clone()
            },
            GameVM {
                game_type: Some("GT_RANKED".into()),
                ..GameVM::default()
            },
            false
        ));
    }
}
