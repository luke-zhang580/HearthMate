use super::test_render::{render, render_with};
use super::*;
use hm_contract::types::{
    ArenaDeckFrameStat, CardsDbRelatedError, CatchupVM, DipRect, HsWindowVM, IngestIssue,
    LoopHealthVM, LostMatchesVM, NetHealthVM, PendingMatchWritesVM, RestoreNoticeVM,
    StatusPageRowVM, StatusVM,
};

fn host_err(kind: ErrKind, detail: &str) -> HostErrorVM {
    HostErrorVM {
        kind,
        detail: detail.into(),
    }
}

/// 一切正常的底（照 `src/test/fixtures/entry.ts` 的 `baseState`）：找到炉石与日志目录、炉石在跑、卡库就绪、
/// 云统计已拉到、侧车已附加、无边框窗口已跟随；悬浮层 / 云统计 / 内存读取开着、引导已完成、会话开着。
struct Fx {
    hs: HsVM,
    db: CardsDbVM,
    game: GameVM,
    flags: StatusFlags,
    cloud_degraded: bool,
    archetypes_stale: bool,
    archetypes_patch: Option<String>,
    client_config_error: Option<HostErrorVM>,
    settings: StatusPageSettings,
    session: Option<SessionRecapVM>,
}

impl Fx {
    fn healthy() -> Self {
        Fx {
            hs: HsVM {
                process_running: true,
                hs_path: Some("C:\\Hearthstone".into()),
                logs_dir: Some("C:\\Hearthstone\\Logs\\Hearthstone_2026".into()),
                app_version: Some("0.9.0".into()),
                cloud_stats_fetched_at: Some(1_758_600_000_000),
                mem_reader: Some(MemReaderVM {
                    attached: true,
                    ..MemReaderVM::default()
                }),
                hs_window: Some(HsWindowVM {
                    client: DipRect {
                        x: 0.0,
                        y: 0.0,
                        width: 1920.0,
                        height: 1080.0,
                    },
                    foreground: Some(true),
                    minimized: Some(false),
                    mode: Some(HsWindowMode::Borderless),
                    updated_at: 1_758_600_000_000,
                    ..HsWindowVM::default()
                }),
                ..HsVM::default()
            },
            db: CardsDbVM {
                status: CardsDbStatus::Ready,
                locale: "zhCN".into(),
                count: 9000,
                ..CardsDbVM::default()
            },
            game: GameVM::default(),
            flags: StatusFlags {
                overlay_enabled: true,
                cloud_stats_enabled: true,
                memory_reader_enabled: true,
                ..StatusFlags::default()
            },
            cloud_degraded: false,
            archetypes_stale: false,
            archetypes_patch: None,
            client_config_error: None,
            settings: StatusPageSettings {
                onboarding_done: true,
                show_session: true,
                ..StatusPageSettings::default()
            },
            session: None,
        }
    }

    fn input(&self) -> StatusInput<'_> {
        StatusInput {
            hs: &self.hs,
            cards_db: &self.db,
            game: &self.game,
            flags: self.flags,
            cloud_degraded: self.cloud_degraded,
            archetypes_stale: self.archetypes_stale,
            archetypes_patch: self.archetypes_patch.as_deref(),
            has_arena_match: false,
            client_config_error: self.client_config_error.as_ref(),
        }
    }

    fn vm(&self) -> StatusVM {
        crate::status::status_vm(
            &self.input(),
            &StatusPageExtras {
                settings: &self.settings,
                session: self.session.as_ref(),
            },
        )
    }

    fn page(&self) -> StatusPageVM {
        self.vm().page
    }

    fn row(&self, id: &str) -> Option<StatusPageRowVM> {
        self.page().rows.into_iter().find(|row| row.id == id)
    }

    fn text(&self, id: &str) -> String {
        render(&self.row(id).unwrap_or_else(|| panic!("{id} 应露出")).text)
    }
}

fn labels(actions: &[StatusActionVM]) -> Vec<(StatusActionKind, &str, Option<&str>)> {
    actions
        .iter()
        .map(|a| (a.kind, a.label_key.as_str(), a.anchor.as_deref()))
        .collect()
}

fn tip(row: &StatusPageRowVM) -> String {
    row.tip_raw.as_ref().map(render).unwrap_or_default()
}

/// 基态全绿：结论条 ok、复述「一切正常」、没有修复动作；四组组标题都是「正常」。
#[test]
fn healthy_base_is_all_green() {
    let fx = Fx::healthy();
    let vm = fx.vm();
    let page = vm.page;
    assert_eq!(page.hero.tone, hm_contract::types::StatusHealthKind::Ok);
    assert_eq!(render(&page.hero.lead), "status.hero.ok");
    assert!(page.hero.fixes.is_empty());
    assert!(fx.row("st-hspath").expect("恒在").actions.is_empty());
    assert_eq!(page.groups.len(), 4);
    assert!(page
        .groups
        .iter()
        .all(|g| render(&g.text) == "status.normal"));
    assert_eq!(fx.text("st-hspath"), "C:\\Hearthstone");
    assert_eq!(fx.text("st-process"), "status.running");
    assert_eq!(fx.text("st-cards"), "cards.ready|count=9000,locale=zhCN");
    assert_eq!(fx.text("st-cloud"), "status.cloudStats.on|t=T1758600000000");
    assert_eq!(fx.text("st-mem"), "status.memReader.attached");
    assert!(!page.footer_tip, "无边框窗口下页脚提示收起（IR2-G-21）");
    assert!(fx.row("st-overlay").is_none() && fx.row("st-net").is_none());
}

/// 行与健康汇总同一份判定：整页里 err / warn / unknown 的行恰好是汇总计入的行（页面顺序）。
#[test]
fn page_rows_and_health_agree() {
    let mut fx = Fx::healthy();
    fx.hs.hs_path = None;
    fx.hs.log_config_changed = Some(true);
    fx.game.local_unresolved = Some(true);
    fx.flags.obs_enabled = true;
    let vm = fx.vm();
    let page = vm.page;
    let counted: Vec<(String, StatusTone)> = page
        .rows
        .iter()
        .filter(|r| {
            matches!(
                r.tone,
                StatusTone::Err | StatusTone::Warn | StatusTone::Unknown
            )
        })
        .map(|r| (r.id.clone(), r.tone))
        .collect();
    let health: Vec<String> = vm.health.rows.iter().map(|r| r.id.clone()).collect();
    assert_eq!(
        counted.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
        health
    );
    assert_eq!(
        counted,
        vec![
            ("st-hspath".to_string(), StatusTone::Err),
            ("st-logconfig".to_string(), StatusTone::Warn),
            ("st-local-unresolved".to_string(), StatusTone::Unknown),
            ("st-obs".to_string(), StatusTone::Warn),
        ]
    );
}

/// rendererStatusRows「云端数据：stale 回落且未抓到新鲜数据时说『离线缓存』，不拿 updatedAt 冒充『更新于』」。
#[test]
fn cloud_stale_without_fresh_fetch_says_offline_cache() {
    let mut fx = Fx::healthy();
    fx.hs.cloud_stats_updated_at = Some(1_700_000_000_000);
    fx.hs.cloud_stats_fetched_at = None;
    fx.hs.cloud_stats_stale_at = Some(1_600_000_000_000);
    let row = fx.row("st-cloud").expect("云统计开着");
    assert_eq!(
        render(&row.text),
        "status.cloudStats.stale|t=T1600000000000"
    );
    assert_eq!(row.tone, StatusTone::Warn);
}

/// rendererStatusRows「云端数据：抓到新鲜数据后回到『更新于 …』，时间取数据源自报值」。
#[test]
fn cloud_fresh_fetch_uses_source_updated_at() {
    let mut fx = Fx::healthy();
    fx.hs.cloud_stats_updated_at = Some(1_700_000_000_000);
    fx.hs.cloud_stats_fetched_at = Some(1_800_000_000_000);
    fx.hs.cloud_stats_stale_at = Some(1_600_000_000_000);
    let row = fx.row("st-cloud").expect("云统计开着");
    assert_eq!(render(&row.text), "status.cloudStats.on|t=T1700000000000");
    assert_eq!(row.tone, StatusTone::Ok);
}

/// rendererStatusRows「云端数据：降级优先于其它三档（按 info），全无时间戳时是『拉取中』」；关闭整行收起。
#[test]
fn cloud_degraded_first_then_pending() {
    let mut fx = Fx::healthy();
    fx.cloud_degraded = true;
    fx.hs.cloud_stats_fetched_at = None;
    fx.hs.cloud_stats_stale_at = Some(1_600_000_000_000);
    let row = fx.row("st-cloud").expect("云统计开着");
    assert_eq!(render(&row.text), "status.cloudStats.degraded");
    assert_eq!(row.tone, StatusTone::Info);
    fx.cloud_degraded = false;
    fx.hs.cloud_stats_stale_at = None;
    let row = fx.row("st-cloud").expect("云统计开着");
    assert_eq!(render(&row.text), "status.cloudStats.pending");
    assert_eq!(row.tone, StatusTone::Warn);
    fx.flags.cloud_stats_enabled = false;
    assert!(fx.row("st-cloud").is_none());
}

/// rendererStatusRows「原型库：过期才露出该行，文案带标注补丁号」+「补丁号缺失也要露出警告，只是不写补丁号」。
#[test]
fn archetypes_row_only_when_stale_with_or_without_patch() {
    let mut fx = Fx::healthy();
    assert!(fx.row("st-archetypes").is_none(), "不过期时收起");
    fx.archetypes_stale = true;
    fx.archetypes_patch = Some("36.2".into());
    let row = fx.row("st-archetypes").expect("过期露出");
    assert_eq!(render(&row.text), "status.archetypes.stale|p=36.2");
    assert_eq!(row.tone, StatusTone::Warn);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::OpenArchetypes, "act.archetypes", None)]
    );
    for patch in [None, Some(" ".to_string())] {
        fx.archetypes_patch = patch;
        let row = fx.row("st-archetypes").expect("过期露出");
        assert_eq!(render(&row.text), "status.archetypes.staleNoPatch");
        assert_eq!(row.tone, StatusTone::Warn);
        assert_eq!(row.actions.len(), 1);
    }
}

/// rendererStatusRows「追踪线程（AR-05）：重启过才露出『已重启 N 次』」；动作是导出诊断包（IR2-G-14）。
#[test]
fn loop_restarts_row() {
    let mut fx = Fx::healthy();
    fx.hs.loop_health = Some(LoopHealthVM {
        restarts: 3,
        ..LoopHealthVM::default()
    });
    let row = fx.row("st-loops").expect("重启过");
    assert_eq!(render(&row.text), "status.loopRestarts|n=3");
    assert_eq!(row.tone, StatusTone::Warn);
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::ExportDiagnostics,
            "btn.exportDiagnostics",
            None
        )]
    );
    fx.hs.loop_health = Some(LoopHealthVM::default());
    assert!(fx.row("st-loops").is_none());
}

/// rendererStatusRows「网络行：离线快照模式按 warn 露出并带去设置；正常时收起」。
#[test]
fn net_row_slow_only_goes_to_proxy_settings() {
    let mut fx = Fx::healthy();
    assert!(fx.row("st-net").is_none());
    fx.hs.net_health = Some(NetHealthVM {
        slow: true,
        ..NetHealthVM::default()
    });
    let row = fx.row("st-net").expect("离线快照模式");
    assert_eq!(render(&row.text), "status.net.slow");
    assert_eq!(row.tone, StatusTone::Warn);
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::DeepLink,
            "act.goSettings",
            Some("set-proxy-mode")
        )]
    );
    fx.hs.net_health.as_mut().expect("network").slow_since = Some(1_600_000_000_000);
    assert_eq!(
        fx.row("st-net").expect("slow").text,
        UiText::join(
            vec![UiText::with_vars(
                "status.net.slowSince",
                [("time", local_time(1_600_000_000_000))]
            )],
            " · "
        )
    );
    fx.hs.net_health = Some(NetHealthVM::default());
    assert!(fx.row("st-net").is_none(), "slow 为假且无其它失败时收起");
}

/// rendererStatusRows「国服官网卡库不可用如实露出原因、按 warn 计；与离线快照模式同时成立时两句都写」；
/// 只有国服兜底不可用时去兜底开关（`app.ts`）。
#[test]
fn net_row_cn_fallback_and_slow() {
    let mut fx = Fx::healthy();
    fx.hs.net_health = Some(NetHealthVM {
        cn_fallback_error: Some(host_err(ErrKind::Other, "HTTP 503")),
        ..NetHealthVM::default()
    });
    let row = fx.row("st-net").expect("国服兜底不可用");
    assert_eq!(
        render(&row.text),
        "status.net.cnFallbackUnavailable|err=HTTP 503"
    );
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::DeepLink,
            "act.goSettings",
            Some("set-cn-cards-fallback")
        )]
    );
    fx.hs.net_health = Some(NetHealthVM {
        slow: true,
        cn_fallback_error: Some(host_err(ErrKind::Other, "HTTP 503")),
        ..NetHealthVM::default()
    });
    let row = fx.row("st-net").expect("两句都写");
    assert_eq!(
        render(&row.text),
        "status.net.slow · status.net.cnFallbackUnavailable|err=HTTP 503"
    );
    assert_eq!(row.actions[0].anchor.as_deref(), Some("set-proxy-mode"));
}

/// rendererStatusRows「IR2-E-35 残留（r8）：国服兜底失败的宿主英文原文不进网络行正文（换短因），原文进悬停」：
/// 短因按源头的类别取；判不出（`other`）时才按国服兜底的说法认（熔断暂停）。
#[test]
fn net_row_cn_fallback_english_becomes_short_reason() {
    let mut fx = Fx::healthy();
    let raw = "cn cards request failed: network error: error sending request for url (https://hs.blizzard.cn/action/cards/query)";
    fx.hs.net_health = Some(NetHealthVM {
        cn_fallback_error: Some(host_err(ErrKind::Net, raw)),
        ..NetHealthVM::default()
    });
    let row = fx.row("st-net").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.net.cnFallbackUnavailable|err=err.kind.net"
    );
    assert!(tip(&row).contains("network error: error sending request"));
    fx.hs.net_health = Some(NetHealthVM {
        slow: true,
        cn_fallback_error: Some(host_err(
            ErrKind::Other,
            "cn cards fallback paused after repeated failures",
        )),
        ..NetHealthVM::default()
    });
    assert_eq!(
        fx.text("st-net"),
        "status.net.slow · status.net.cnFallbackUnavailable|err=status.net.cnReason.paused"
    );
}

/// rendererStatusRows「IR2-G-02：衍生关系 / 云统计 / 更新检查联网失败合并进『网络』一行按 warn 计，宿主原文只进悬停」；
/// statusR5Dom「IR-H-07：衍生关系刷新失败并进网络一行带『重试』，结论条按 warn 且不复述英文系统串」。
#[test]
fn net_row_merges_enhancement_failures() {
    let mut fx = Fx::healthy();
    fx.db.related_error = Some(CardsDbRelatedError {
        message: "network error: error sending request for url (https://hs.blizzard.cn/)".into(),
        ..CardsDbRelatedError::default()
    });
    fx.cloud_degraded = true;
    fx.hs.update_check_error = Some(host_err(ErrKind::Timeout, "network timeout"));
    let row = fx.row("st-net").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.net.enhancementsDown|items=status.net.item.related / status.net.item.cloud / status.net.item.update"
    );
    assert_eq!(row.tone, StatusTone::Warn);
    assert_eq!(
        labels(&row.actions),
        vec![
            (StatusActionKind::RefreshCards, "act.retry", None),
            (
                StatusActionKind::DeepLink,
                "act.goSettings",
                Some("set-proxy-mode")
            ),
        ]
    );
    assert!(!render(&row.text).contains("error sending request"));
    assert!(tip(&row).contains("error sending request") && tip(&row).contains("network timeout"));
    let page = fx.page();
    assert_eq!(page.hero.tone, hm_contract::types::StatusHealthKind::Warn);
    assert!(!render(&page.hero.lead).contains("error sending request"));
    // 只有一项失败也露出
    fx.db.related_error = None;
    fx.hs.update_check_error = None;
    assert_eq!(
        fx.text("st-net"),
        "status.net.enhancementsDown|items=status.net.item.cloud"
    );
}

/// rendererStatusRows「IR2-E-09：『从备份恢复』延期 / 丢弃按 warn、失败按 err 常驻『数据』组（带打开备份目录），成功不占行」；
/// 行上的原因按源头的类别取短因，系统原文进悬停；丢弃的说明（`other`）照写。
#[test]
fn restore_row_tiers() {
    let mut fx = Fx::healthy();
    let denied = host_err(ErrKind::Perm, "拒绝访问。 (os error 5)");
    let bad_marker = host_err(ErrKind::Other, "标记版本 9 不认识");
    for (kind, error, text, tone) in [
        (
            RestoreNoticeKind::Deferred,
            &denied,
            "status.restoreNotice.deferred|n=2,error=err.kind.perm",
            StatusTone::Warn,
        ),
        (
            RestoreNoticeKind::Discarded,
            &bad_marker,
            "status.restoreNotice.discarded|n=2,error=标记版本 9 不认识",
            StatusTone::Warn,
        ),
        (
            RestoreNoticeKind::Failed,
            &denied,
            "status.restoreNotice.failed|n=2,error=err.kind.perm",
            StatusTone::Err,
        ),
    ] {
        fx.hs.restore_notice = Some(RestoreNoticeVM {
            kind,
            attempts: 2,
            error: Some(error.clone()),
            ..RestoreNoticeVM::default()
        });
        let row = fx.row("st-restore").expect("露出");
        assert_eq!(render(&row.text), text, "{kind:?}");
        assert_eq!(tip(&row), error.detail, "{kind:?}");
        assert_eq!(row.tone, tone, "{kind:?}");
        assert_eq!(row.group, StatusGroup::Data);
        assert_eq!(
            labels(&row.actions),
            vec![(StatusActionKind::OpenBackups, "act.openBackup", None)]
        );
    }
    fx.hs.restore_notice = Some(RestoreNoticeVM {
        kind: RestoreNoticeKind::Applied,
        ..RestoreNoticeVM::default()
    });
    assert!(fx.row("st-restore").is_none(), "成功只 toast，不占状态行");
}

fn ready_db() -> CardsDbVM {
    CardsDbVM {
        status: CardsDbStatus::Ready,
        locale: "zhCN".into(),
        count: 1000,
        build: Some(100),
        ..CardsDbVM::default()
    }
}

const NEXT_AT: i64 = 1_790_253_000_000;

/// `ready_db` 落后于游戏 build 101 时的「游戏 / 卡库」两段。
const BUILDS: &str = "builds=cards.buildGame|n=101 / cards.buildCards|n=100";

/// rendererCardsStatus「落后于游戏：等待数据源是 info、连不上是 warn，都给下次时刻与立即刷新」。
#[test]
fn cards_behind_game_tiers() {
    let waiting = CardsDbVM {
        game_build: Some(101),
        latest_build: Some(100),
        catchup_next_at: Some(NEXT_AT),
        ..ready_db()
    };
    let (text, tone, refresh) = cards_ready_row(&waiting);
    assert_eq!(tone, StatusTone::Info, "等待数据源不是需要用户处理的问题");
    assert_eq!(
        render(&text),
        format!("cards.behindGameWaiting|count=1000,{BUILDS}cards.nextCheck|time=C{NEXT_AT}")
    );
    assert!(refresh);
    let offline = CardsDbVM {
        game_build: Some(101),
        ..ready_db()
    };
    let (text, tone, refresh) = cards_ready_row(&offline);
    assert_eq!(tone, StatusTone::Warn, "IR2-E-18：落后且连不上是数据降级");
    assert_eq!(
        render(&text),
        format!("cards.behindGameOffline|count=1000,{BUILDS}")
    );
    assert!(refresh && !render(&text).contains("cards.nextCheck"));
    let updating = CardsDbVM {
        game_build: Some(101),
        latest_build: Some(101),
        ..ready_db()
    };
    let (text, tone, refresh) = cards_ready_row(&updating);
    assert_eq!(
        render(&text),
        format!("cards.behindGame|count=1000,{BUILDS}")
    );
    assert_eq!((tone, refresh), (StatusTone::Info, false));
    // 卡库 build 不知道：只写游戏 build，不写「/ 卡库 ?」
    let unknown_build = CardsDbVM {
        build: None,
        ..updating
    };
    assert_eq!(
        render(&cards_ready_row(&unknown_build).0),
        "cards.behindGame|count=1000,builds=cards.buildGame|n=101"
    );
}

/// rendererCardsStatus「上次更新失败：ready 下也把原因上屏，warn + 立即刷新」；带计数的 readyWithError 走复数。
#[test]
fn cards_ready_with_failure_reason() {
    let behind = CardsDbVM {
        game_build: Some(101),
        latest_build: Some(101),
        catchup_next_at: Some(NEXT_AT),
        error: Some(host_err(
            ErrKind::Other,
            "card table: entry count collapsed",
        )),
        ..ready_db()
    };
    let (text, tone, refresh) = cards_ready_row(&behind);
    assert_eq!(
        render(&text),
        format!(
            "cards.behindGameFailed|count=1000,{BUILDS},err=card table: entry count collapsed\
                 cards.nextCheck|time=C{NEXT_AT}"
        )
    );
    assert_eq!((tone, refresh), (StatusTone::Warn, true));
    let current = CardsDbVM {
        error: Some(host_err(ErrKind::Other, "HTTP 503")),
        ..ready_db()
    };
    let (text, tone, refresh) = cards_ready_row(&current);
    assert_eq!(
        render(&text),
        "cards.readyWithError|n=1000,count=1000,locale=zhCN,err=HTTP 503"
    );
    assert_eq!((tone, refresh), (StatusTone::Warn, true));
    // 源头判出了类别：短因按类别，不看原文
    let offline = CardsDbVM {
        error: Some(host_err(ErrKind::Net, "network error: offline")),
        ..ready_db()
    };
    assert_eq!(
        render(&cards_ready_row(&offline).0),
        "cards.readyWithError|n=1000,count=1000,locale=zhCN,err=err.kind.net"
    );
    let (text, tone, refresh) = cards_ready_row(&ready_db());
    assert_eq!(render(&text), "cards.ready|count=1000,locale=zhCN");
    assert_eq!((tone, refresh), (StatusTone::Ok, false));
}

/// 状态行上的卡库：就绪时「立即刷新」只在要刷新时给；失败给「重试」，原文进悬停（IR2-E-35）；下载中给字节进度。
#[test]
fn cards_row_actions_tip_and_download_progress() {
    let mut fx = Fx::healthy();
    // 连不上数据源：原文是本地化的 Winsock 报错，短因按源头判定的类别
    fx.db = CardsDbVM {
        status: CardsDbStatus::Error,
        error: Some(host_err(
            ErrKind::Net,
            "network error: tcp connect error: 由于目标计算机积极拒绝，无法连接。 (os error 10061)",
        )),
        ..fx.db.clone()
    };
    let row = fx.row("st-cards").expect("卡库行恒在");
    assert_eq!(render(&row.text), "cards.error|err=err.kind.net");
    assert_eq!(row.tone, StatusTone::Err);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::RefreshCards, "act.retry", None)]
    );
    assert!(tip(&row).starts_with("network error: tcp connect error"));
    // 宿主没给原因：只说加载失败，不补占位，也没有悬停
    fx.db.error = None;
    let row = fx.row("st-cards").expect("卡库行恒在");
    assert_eq!(render(&row.text), "cards.errorNoDetail");
    assert_eq!(row.tone, StatusTone::Err);
    assert!(row.tip_raw.is_none());
    fx.db = CardsDbVM {
        status: CardsDbStatus::Downloading,
        downloaded_bytes: Some(512),
        total_bytes: Some(2048),
        ..CardsDbVM::default()
    };
    let row = fx.row("st-cards").expect("卡库行恒在");
    assert_eq!(
        render(&row.text),
        "cards.downloadingProgress|received=B512,total=B2048,percent=25"
    );
    assert_eq!(row.tone, StatusTone::Info, "IR2-E-18：首次下载是过程提示");
    fx.db.total_bytes = None;
    assert_eq!(fx.text("st-cards"), "cards.downloadingBytes|received=B512");
    fx.db.downloaded_bytes = None;
    assert_eq!(fx.text("st-cards"), "cards.downloading");
}

/// statusR5Dom「拍板 D2-30 #7 + IR2-E-27：错误态复用第一条 err 行的修复动作，登记了设置行的才带『去设置』」。
#[test]
fn hero_reuses_row_fixes_and_adds_go_settings_only_when_registered() {
    // 独占全屏：该行没有自带动作、也没有可改的设置项 → 不补「去设置」
    let mut fx = Fx::healthy();
    fx.hs.hs_window.as_mut().expect("基态有窗口").mode = Some(HsWindowMode::Fullscreen);
    let page = fx.page();
    assert_eq!(page.hero.tone, hm_contract::types::StatusHealthKind::Err);
    assert!(page.hero.fixes.is_empty());
    assert!(page.footer_tip, "独占全屏时页脚提示露出");
    // 日志配置写失败：行上两个动作，没有对应设置行 → 不补「去设置」
    let mut fx = Fx::healthy();
    fx.hs.log_config_error = Some(host_err(ErrKind::Perm, "Access is denied. (os error 5)"));
    assert_eq!(
        labels(&fx.page().hero.fixes),
        vec![
            (StatusActionKind::Recheck, "act.retry", None),
            (StatusActionKind::CopyLogConfig, "act.copyConfig", None),
        ]
    );
    // 安装目录未找到：「手动指定」就是去设置页安装目录行——按目标去重，不再并排一颗同去处的「去设置」（IR2-E-16）
    let mut fx = Fx::healthy();
    fx.hs.hs_path = None;
    let page = fx.page();
    assert_eq!(
        labels(&page.hero.fixes),
        vec![(
            StatusActionKind::DeepLink,
            "act.manualPath",
            Some("set-hspath")
        )]
    );
    assert_eq!(render(&page.hero.lead), "status.hero.err");
    // 卡库失败：行上「重试」，登记了代理设置 → 补「去设置」
    let mut fx = Fx::healthy();
    fx.db.status = CardsDbStatus::Error;
    assert_eq!(
        labels(&fx.page().hero.fixes),
        vec![
            (StatusActionKind::RefreshCards, "act.retry", None),
            (
                StatusActionKind::DeepLink,
                "act.goSettings",
                Some("set-proxy-mode")
            ),
        ]
    );
}

/// statusR5Dom「IR-E-12：关掉『今日会话』写『已关闭』而不是『还没有对局记录』」。
#[test]
fn session_off_says_off() {
    let mut fx = Fx::healthy();
    fx.settings.show_session = false;
    fx.session = Some(SessionRecapVM::default());
    let session = fx.page().session;
    assert_eq!(render(&session.sub), "session.off");
    assert!(session.value.is_none());
    fx.settings.show_session = true;
    fx.session = None;
    assert_eq!(render(&fx.page().session.sub), "matches.empty.none");
}

/// statusR5Dom「IR-E-12：本地玩家未识别时结论条落 warn 并复述该行，侧栏胶囊不再『运行正常』」。
#[test]
fn local_unresolved_hero_is_warn_and_restates_the_row() {
    let mut fx = Fx::healthy();
    fx.game.local_unresolved = Some(true);
    let vm = fx.vm();
    let page = vm.page;
    assert_eq!(page.hero.tone, hm_contract::types::StatusHealthKind::Warn);
    assert_eq!(
        render(&page.hero.lead),
        "status.hero.errRow|row=status.localUnresolved,reason=overlay.localUnresolved"
    );
    assert_eq!(vm.health.pill.key, "status.health.pending");
    assert_eq!(vm.health.pill.n, Some(1));
    let row = page
        .rows
        .iter()
        .find(|r| r.id == "st-local-unresolved")
        .expect("露出");
    assert_eq!(row.tone, StatusTone::Unknown);
    assert_eq!(row.actions[0].kind, StatusActionKind::Explain);
    assert_eq!(
        row.actions[0].message_key.as_deref(),
        Some("status.localUnresolved.why")
    );
}

/// statusR5Dom「IR-H2-07：侧车行场景 / 窗口模式按 i18n 显示，偏移可疑不重复『已附加』，告警排在段位分之前」。
#[test]
fn memory_reader_row_orders_warnings_before_rating_and_tips_the_scene() {
    let mut fx = Fx::healthy();
    fx.hs.mem_reader = Some(MemReaderVM {
        attached: true,
        scene: Some(3),
        offsets_suspect: Some(true),
        arena_miss: Some("DraftDisplay:noInst".into()),
        bg_rating: Some(6123),
        ..MemReaderVM::default()
    });
    let row = fx.row("st-mem").expect("侧车开着");
    let text = render(&row.text);
    assert_eq!(
        text,
        "status.memReader.attached · status.memReader.offsetsSuspectNoSource · status.memReader.arenaMiss · status.memReader.bgRating|n=6123"
    );
    assert_eq!(text.matches("status.memReader.attached").count(), 1);
    assert!(
        !text.contains("status.memReader.scene"),
        "IR2-G-21：内存场景不再并列上屏"
    );
    let tip = tip(&row);
    assert!(
        tip.contains("status.memReader.scene|scene=scene.HUB"),
        "{tip}"
    );
    assert!(
        tip.contains("scene=3") && tip.contains("DraftDisplay:noInst"),
        "{tip}"
    );
    assert_eq!(row.tone, StatusTone::Warn);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::OpenAbout, "act.about", None)]
    );
    // 游戏窗口行：模式按 i18n 显示，原值进悬停
    let row = Fx::healthy().row("st-hswindow").expect("跟窗");
    assert_eq!(
        render(&row.text),
        "status.hsWindow.tracking|mode=status.hsWindow.mode.borderless,w=1920,h=1080"
    );
    assert_eq!(tip_of_row(&row), "mode=borderless");
    // 模式不知道（侧车报 unknown 或没报）：不写模式段，也不挂 `mode=…` 悬停
    for mode in [Some(HsWindowMode::Unknown), None] {
        let mut fx = Fx::healthy();
        fx.hs.hs_window.as_mut().expect("基态有窗口").mode = mode;
        let row = fx.row("st-hswindow").expect("跟窗");
        assert_eq!(
            render(&row.text),
            "status.hsWindow.trackingNoMode|w=1920,h=1080"
        );
        assert_eq!(row.tone, StatusTone::Ok);
        assert!(row.tip_raw.is_none(), "{mode:?}");
    }
}

/// 跟窗由悬浮层开关控制，内存读取开关不改变同一窗口状态的呈现。
#[test]
fn window_tracking_row_is_independent_of_memory_reader() {
    for memory_reader_enabled in [false, true] {
        for has_window in [false, true] {
            for overlay_enabled in [false, true] {
                let mut fx = Fx::healthy();
                fx.flags.memory_reader_enabled = memory_reader_enabled;
                fx.flags.overlay_enabled = overlay_enabled;
                if !has_window {
                    fx.hs.hs_window = None;
                }
                let row = fx.row("st-hswindow");
                if !overlay_enabled {
                    assert!(row.is_none());
                } else {
                    let row = row.expect("悬浮层开启时报告跟窗状态");
                    assert_eq!(
                        row.tone,
                        if has_window {
                            StatusTone::Ok
                        } else {
                            StatusTone::Warn
                        }
                    );
                    if !has_window {
                        assert_eq!(render(&row.text), "status.hsWindow.untracked");
                    }
                }
            }
        }
    }
}

fn tip_of_row(row: &StatusPageRowVM) -> String {
    tip(row)
}

/// 侧车行的段位按 locale 拼（D2-10，`ui/rankText.ts`）：标准 / 狂野两档，传说写名次；读不出的不写。
#[test]
fn memory_reader_rank_detail_is_localized() {
    let mut fx = Fx::healthy();
    fx.hs.mem_reader = Some(MemReaderVM {
        attached: true,
        rank_detail: Some(RankDetail {
            standard: Some(RankMedal {
                stars: Some(46),
                star_scale: Some(50),
                ..RankMedal::default()
            }),
            wild: Some(RankMedal {
                legend: Some(1234),
                ..RankMedal::default()
            }),
        }),
        ..MemReaderVM::default()
    });
    assert_eq!(
        fx.text("st-mem"),
        "status.memReader.attached · ft.FT_STANDARD rank.diamond 5 / ft.FT_WILD slice.legend #1234"
    );
}

/// statusR5Dom「IR-H2-08：手填目录被拒时状态行 / 结论条说出原因并给『重新选择』」。
#[test]
fn rejected_hs_path_says_reason_and_offers_repick() {
    let mut fx = Fx::healthy();
    fx.hs.hs_path = None;
    fx.hs.hs_path_rejected = Some("notHs".into());
    fx.settings.hs_path = "D:\\Games\\Battle.net".into();
    let want = "status.hsPathRejected.notHs|path=D:\\Games\\Battle.net";
    let vm = fx.vm();
    let page = vm.page;
    let row = page
        .rows
        .iter()
        .find(|r| r.id == "st-hspath")
        .expect("恒在");
    assert_eq!(render(&row.text), want);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::RepickHsPath, "act.repick", None)]
    );
    assert_eq!(
        render(&page.hero.lead),
        format!("status.hero.errRow|row=status.hsPath,reason={want}")
    );
    assert_ne!(vm.health.pill.key, "status.health.err");
    // 「重新选择」没有锚点：结论条照 TS 补一颗去安装目录行的「去设置」
    assert_eq!(
        labels(&page.hero.fixes),
        vec![
            (StatusActionKind::RepickHsPath, "act.repick", None),
            (
                StatusActionKind::DeepLink,
                "act.goSettings",
                Some("set-hspath")
            ),
        ]
    );
}

/// 真机验收 H-1（IR-D-07）：手填目录被拒、自动探测另找到了炉石——行上照写回落目录，但改 warn、说出被拒原因与
/// 「已改用自动探测」，给「重新选择」；结论条按待处理复述这一行（不是 err，不挂修复按钮）。改回自动探测后恢复绿勾。
#[test]
fn rejected_hs_path_with_auto_detect_fallback_warns() {
    let mut fx = Fx::healthy();
    fx.hs.hs_path_rejected = Some("missing".into());
    fx.settings.hs_path = "C:\\no-such-dir".into();
    let want = "status.hsPathFallback|path=C:\\Hearthstone,\
                    reason=status.hsPathRejected.missing|path=C:\\no-such-dir";
    let vm = fx.vm();
    let page = vm.page;
    let row = page
        .rows
        .iter()
        .find(|r| r.id == "st-hspath")
        .expect("恒在");
    assert_eq!(row.tone, StatusTone::Warn, "手填值没生效：不再绿勾");
    assert_eq!(render(&row.text), want);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::RepickHsPath, "act.repick", None)]
    );
    assert_eq!(page.hero.tone, hm_contract::types::StatusHealthKind::Warn);
    assert_eq!(
        render(&page.hero.lead),
        format!("status.hero.errRow|row=status.hsPath,reason={want}")
    );
    assert!(page.hero.fixes.is_empty());
    // 原因码是空串按没有算：照旧绿勾
    fx.hs.hs_path_rejected = Some(String::new());
    let row = fx.row("st-hspath").expect("恒在");
    assert_eq!(row.tone, StatusTone::Ok);
    assert_eq!(render(&row.text), "C:\\Hearthstone");
    assert!(row.actions.is_empty());
}

/// 首启旅程卡展开时（IR2-E-16），安装目录 / 日志配置 / 卡牌数据的错误不在结论条复述，只说「就绪 n / 5」。
#[test]
fn hero_defers_journey_rows_to_the_onboarding_card() {
    let mut fx = Fx::healthy();
    fx.hs.hs_path = None;
    fx.settings.onboarding_done = false;
    assert!(fx.row("st-hspath").expect("恒在").actions.is_empty());
    fx.hs.hs_path_rejected = Some("missing".into());
    assert!(fx.row("st-hspath").expect("恒在").actions.is_empty());
    fx.hs.hs_path_rejected = None;
    let vm = fx.vm();
    let onboarding = vm.onboarding;
    let page = vm.page;
    assert_eq!(page.hero.tone, hm_contract::types::StatusHealthKind::Err);
    assert_eq!(
        render(&page.hero.lead),
        format!("status.hero.journey|n={}", onboarding.ready)
    );
    assert!(page.hero.fixes.is_empty());
    // 旅程卡外的错误照常复述
    fx.hs.auto_launch_error = Some(host_err(ErrKind::Perm, "拒绝访问。 (os error 5)"));
    let page = fx.page();
    assert_eq!(
        render(&page.hero.lead),
        "status.hero.errRows|n=2,row=status.autoLaunch,reason=status.autoLaunchFailed|err=err.kind.perm"
    );
    assert_eq!(
        labels(&page.hero.fixes),
        vec![(
            StatusActionKind::DeepLink,
            "act.goSettings",
            Some("set-autolaunch")
        )]
    );
    // 日志配置「需重启」：引导卡展开期间状态行不挂第二枚「我已重启」（IR2-G-11）
    fx.hs.log_config_changed = Some(true);
    assert!(fx.row("st-logconfig").expect("恒在").actions.is_empty());
    fx.settings.onboarding_done = true;
    assert_eq!(fx.row("st-hspath").expect("恒在").actions.len(), 1);
    assert_eq!(
        labels(&fx.row("st-logconfig").expect("恒在").actions),
        vec![(StatusActionKind::Recheck, "act.restarted", None)]
    );
}

/// 没有 err 时复述首条 warn（IR2-E-18），多条时带总数；组标题错误与待处理分开说。
#[test]
fn pending_hero_and_group_texts() {
    let mut fx = Fx::healthy();
    fx.hs.logs_dir = None;
    fx.flags.overlay_enabled = false;
    let page = fx.page();
    assert_eq!(
        render(&page.hero.lead),
        "status.hero.warnRows|n=2,row=status.logsDir,reason=status.notFound"
    );
    assert_eq!(render(&page.groups[0].text), "status.health.pending|n=2");
    fx.hs.hs_path = None;
    assert_eq!(
        render(&fx.page().groups[0].text),
        "status.health.errors|n=1 · status.health.pending|n=2"
    );
}

/// 安装目录的 `client.config` 写不进去才露出「日志大小上限」一行（warn，计入汇总、结论条复述）：行上只说写不进去，
/// 手动改法与系统原文进悬停；没失败整行收起，原文只剩空白照样露出、悬停只有手动改法。
#[test]
fn client_config_row_shows_only_when_the_write_failed() {
    let mut fx = Fx::healthy();
    assert!(fx.row("st-clientconfig").is_none(), "没失败：收起");
    let raw = r"rename C:\HS\client.config 失败：拒绝访问。 (os error 5)";
    fx.client_config_error = Some(host_err(ErrKind::Perm, &format!(" {raw} ")));
    let row = fx.row("st-clientconfig").expect("写失败：露出");
    assert_eq!((row.group, row.tone), (StatusGroup::Game, StatusTone::Warn));
    assert_eq!(render(&row.text), "clientConfig.writeFailed");
    assert_eq!(tip(&row), format!("clientConfig.manualFix\n{raw}"));
    assert!(row.actions.is_empty());
    let vm = fx.vm();
    assert_eq!(vm.health.first_warn.as_deref(), Some("st-clientconfig"));
    assert_eq!(
        render(&vm.page.hero.lead),
        "status.hero.errRow|row=status.clientConfig,reason=clientConfig.writeFailed"
    );
    fx.client_config_error = Some(host_err(ErrKind::Other, "  "));
    let row = fx
        .row("st-clientconfig")
        .expect("原文只剩空白也是写失败：露出");
    assert_eq!(render(&row.text), "clientConfig.writeFailed");
    assert_eq!(
        tip(&row),
        "clientConfig.manualFix",
        "原文为空：悬停只有手动改法"
    );
    fx.client_config_error = None;
    assert!(fx.row("st-clientconfig").is_none());
    assert!(fx.vm().health.rows.is_empty(), "收起后回到全绿");
}

/// 开机自启行：原因按源头的类别取短因（不再一律说「系统拒绝」），系统原文进悬停；判不出类别的照写原文。
#[test]
fn autolaunch_row_reason_follows_the_kind() {
    let mut fx = Fx::healthy();
    assert!(fx.row("st-autolaunch").is_none());
    fx.hs.auto_launch_error = Some(host_err(ErrKind::Perm, "拒绝访问。 (os error 5)"));
    let row = fx.row("st-autolaunch").expect("写失败：露出");
    assert_eq!(row.tone, StatusTone::Err);
    assert_eq!(
        render(&row.text),
        "status.autoLaunchFailed|err=err.kind.perm"
    );
    assert_eq!(tip(&row), "拒绝访问。 (os error 5)");
    fx.hs.auto_launch_error = Some(host_err(ErrKind::Other, "自启路径缺失"));
    assert_eq!(
        fx.text("st-autolaunch"),
        "status.autoLaunchFailed|err=自启路径缺失"
    );
    fx.hs.auto_launch_error = Some(host_err(ErrKind::Perm, " "));
    let row = fx
        .row("st-autolaunch")
        .expect("原文只剩空白也是写失败：露出");
    assert_eq!(
        render(&row.text),
        "status.autoLaunchFailed|err=err.kind.perm"
    );
    assert!(row.tip_raw.is_none(), "原文为空不出悬停");
}

/// statusHostIssuesDom「IR-E-05 + IR2-G-21：侧车行不上屏裸场景号；内存场景与日志场景不一致时按译名进悬停」。
#[test]
fn memory_scene_goes_to_tip_only_when_it_differs() {
    let mut fx = Fx::healthy();
    fx.hs.mem_reader = Some(MemReaderVM {
        attached: true,
        scene: Some(2),
        ..MemReaderVM::default()
    });
    let named = "status.memReader.scene|scene=scene.LOGIN";
    let row = fx.row("st-mem").expect("侧车开着");
    assert!(render(&row.text).starts_with("status.memReader.attached"));
    assert!(!render(&row.text).contains(named));
    assert!(tip(&row).contains(named) && tip(&row).contains("scene=2"));
    fx.hs.scene = Some("LOGIN".into());
    let row = fx.row("st-mem").expect("侧车开着");
    assert!(!tip(&row).contains(named), "一致时悬停不再复述场景");
    assert!(tip(&row).contains("scene=2"));
    fx.hs.mem_reader = Some(MemReaderVM {
        attached: true,
        scene: Some(99),
        ..MemReaderVM::default()
    });
    let row = fx.row("st-mem").expect("侧车开着");
    assert!(!render(&row.text).contains("99"));
    assert_eq!(tip(&row), "scene=99");
    // 场景行：字典里没有 `scene.<raw>` 时回退「场景 {raw}」
    fx.hs.scene = Some("WEIRD".into());
    let scene = fx.row("st-scene").expect("有场景");
    assert_eq!(render(&scene.text), "scene.WEIRD");
    assert_eq!(
        render_with(&scene.text, &["scene.WEIRD"]),
        "scene.unknown|raw=WEIRD"
    );
    // 没有场景：不出这一行
    fx.hs.scene = None;
    assert!(fx.row("st-scene").is_none());
    fx.hs.scene = Some(String::new());
    assert!(fx.row("st-scene").is_none());
}

/// statusHostIssuesDom「IR-E-05：日志摄入按结构化问题逐条本地化」：各条以 `list.sepClause` 连接，诊断串进悬停。
#[test]
fn ingest_issues_are_localized_one_by_one() {
    let mut fx = Fx::healthy();
    fx.hs.log_ingest_issues = Some(vec![
        IngestIssue {
            kind: IngestIssueKind::ReadFailing,
            n: 3,
            file: "Power.log".into(),
            detail: Some("os error 32".into()),
        },
        IngestIssue {
            kind: IngestIssueKind::ArenaDropped,
            n: 7,
            file: "Arena.log".into(),
            detail: None,
        },
    ]);
    fx.hs.log_ingest_error = Some(
        "Power.log: os error 32 ×3, incremental read failing; Arena.log: event backlog full, dropped 7 oldest events"
            .into(),
    );
    let row = fx.row("st-ingest").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.logIngestError|err=status.ingest.readFailing|n=3,file=Power.loglist.sepClausestatus.ingest.arenaDropped|n=7,file=Arena.log"
    );
    assert!(!render(&row.text).contains("incremental read failing"));
    assert!(tip(&row).contains("os error 32"));
    assert_eq!(row.tone, StatusTone::Err);
    fx.hs.log_ingest_issues = None;
    assert_eq!(
        fx.text("st-ingest"),
        "status.logIngestError|err=status.ingest.unknown"
    );
    fx.hs.log_ingest_error = None;
    assert!(fx.row("st-ingest").is_none(), "问题消失后行收起");
}

/// C10c：Power.log 在对局中被截断，状态页按局数说一句事实。
#[test]
fn truncated_mid_game_is_stated_with_the_game_count() {
    let mut fx = Fx::healthy();
    let issue = |n| IngestIssue {
        kind: IngestIssueKind::TruncatedMidGame,
        n,
        file: "Power.log".into(),
        detail: None,
    };
    fx.hs.log_ingest_issues = Some(vec![issue(1)]);
    fx.hs.log_ingest_error = Some("Power.log: truncated mid-game ×1, game not recorded".into());
    let row = fx.row("st-ingest").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.logIngestError|err=status.ingest.truncatedMidGame|n=1,file=Power.log"
    );
    assert_eq!(row.tone, StatusTone::Err);
    let text = ingest_issue_text(&issue(2));
    assert_eq!(
        render(&text),
        "status.ingest.truncatedMidGame|n=2,file=Power.log"
    );
}

/// statusHostIssuesDom「IR-E-08：状态页报全部失败并深链到第一个失败的行」+「IR2-J-12：本应用内重复的另说」。
#[test]
fn hotkey_row_lists_all_failures_and_links_the_first() {
    let mut fx = Fx::healthy();
    fx.hs.hotkey_register_failures = Some(vec![
        HotkeyRegisterFailure {
            key: "hotkeyToggleLock".into(),
            accel: "Ctrl+L".into(),
            ..HotkeyRegisterFailure::default()
        },
        HotkeyRegisterFailure {
            key: "hotkeyNextDeck".into(),
            accel: "Ctrl+N".into(),
            ..HotkeyRegisterFailure::default()
        },
    ]);
    let row = fx.row("st-hotkey").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.hotkeyRegisterFailed|accel=Ctrl+Llist.sepCtrl+N"
    );
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::DeepLink,
            "act.goSettings",
            Some("set-hotkey-lock")
        )]
    );
    fx.hs.hotkey_register_failures = Some(vec![
        HotkeyRegisterFailure {
            key: "hotkeyToggleLock".into(),
            accel: "Ctrl+L".into(),
            ..HotkeyRegisterFailure::default()
        },
        HotkeyRegisterFailure {
            key: "hotkeyPanelOpp".into(),
            accel: "Alt+H".into(),
            reason: Some(HotkeyFailureReason::Duplicate),
            conflicts_with: Some("hotkeyToggleOverlay".into()),
        },
    ]);
    assert_eq!(
        fx.text("st-hotkey"),
        "status.hotkeyRegisterFailed|accel=Ctrl+Llist.sepClausestatus.hotkeyDuplicate|accel=Alt+H"
    );
    fx.hs.hotkey_register_failures = Some(Vec::new());
    assert!(fx.row("st-hotkey").is_none(), "清单为空时行收起");
    fx.hs.hotkey_register_failures = None;
    assert!(fx.row("st-hotkey").is_none());
}

fn session(wins: i64, losses: i64, bg_games: i64) -> SessionRecapVM {
    SessionRecapVM {
        wins,
        losses,
        bg_games,
        ..SessionRecapVM::default()
    }
}

fn metric_values(s: &StatusSessionVM) -> Vec<Option<String>> {
    s.metrics.iter().map(|m| m.value.clone()).collect()
}

/// rendererSessionStrip「D2-09：首格只写 W-L 大数，副行『n games today』，战棋四项不再拼进首格」。
#[test]
fn session_strip_wl_sub_and_bg_metrics() {
    let s = SessionRecapVM {
        bg_avg_place: Some(3.7),
        bg_top1: Some(1),
        bg_top4: Some(2),
        bg_rating_delta: Some(86),
        ..session(5, 3, 3)
    };
    let vm = session_vm(Some(&s), None, true);
    assert_eq!(vm.value.as_ref().map(render).as_deref(), Some("5-3"));
    assert_eq!(
        render(&vm.sub),
        "session.gamesToday|n=8 · session.bgGamesExtra|n=3"
    );
    assert_eq!(vm.bucket, Some(SessionBgBucket::Solo));
    assert_eq!(
        metric_values(&vm),
        vec![Some("3.7".into()), Some("67%".into()), Some("33%".into())]
    );
    assert_eq!(vm.metrics[1].label_key, "session.metric.bgTop4");
    let vm = session_vm(Some(&session(1, 0, 0)), None, true);
    assert_eq!(render(&vm.sub), "session.gamesToday|n=1");
    assert!(
        vm.bucket.is_none() && vm.metrics.is_empty(),
        "IR2-G-21：没打战棋三格收起"
    );
    assert!(session_vm(None, None, true).value.is_none());
    let tied = SessionRecapVM {
        tied: 1,
        ..session(2, 1, 0)
    };
    assert_eq!(
        session_vm(Some(&tied), None, true)
            .value
            .as_ref()
            .map(render)
            .as_deref(),
        Some("matches.recordWithTies|n=1,w=2,l=1")
    );
}

/// rendererSessionStrip「IR-H2-04：当天只打了战棋——首格 W-L 走空态，副行写『今日战棋 n 局』，三格照常」；
/// 只打 Duo 时看 Duo 桶（IR-B-06）；一局没打仍是 0-0。
#[test]
fn session_strip_bg_only_and_duo_bucket() {
    let s = SessionRecapVM {
        bg_avg_place: Some(3.3),
        bg_top1: Some(1),
        bg_top4: Some(2),
        ..session(0, 0, 3)
    };
    let vm = session_vm(Some(&s), None, true);
    assert!(vm.value.is_none());
    assert_eq!(render(&vm.sub), "session.bgOnlyToday|n=3");
    assert_eq!(
        metric_values(&vm),
        vec![Some("3.3".into()), Some("67%".into()), Some("33%".into())]
    );
    let duo = SessionRecapVM {
        bg_duo_games: Some(2),
        bg_duo_avg_place: Some(2.5),
        bg_duo_top1: Some(0),
        bg_duo_top2: Some(1),
        ..session(0, 0, 0)
    };
    let vm = session_vm(Some(&duo), None, true);
    assert_eq!(render(&vm.sub), "session.bgOnlyToday|n=2");
    assert_eq!(vm.bucket, Some(SessionBgBucket::Duo));
    assert_eq!(vm.metrics[1].value.as_deref(), Some("50%"), "Duo 前二率");
    assert_eq!(vm.metrics[1].label_key, "session.metric.duoTop2");
    // 两桶都有：当前是 Duo 局看 Duo 桶，否则看单人桶
    let both = SessionRecapVM {
        bg_duo_games: Some(2),
        ..session(0, 0, 3)
    };
    assert_eq!(
        session_vm(Some(&both), Some("GT_BATTLEGROUNDS_DUO"), true).bucket,
        Some(SessionBgBucket::Duo)
    );
    assert_eq!(
        session_vm(Some(&both), Some("GT_BATTLEGROUNDS"), true).bucket,
        Some(SessionBgBucket::Solo)
    );
    let vm = session_vm(Some(&session(0, 0, 0)), None, true);
    assert_eq!(vm.value.as_ref().map(render).as_deref(), Some("0-0"));
    assert_eq!(render(&vm.sub), "session.gamesToday|n=0");
}

/// NEW-r10-panels-02（r13）：会话条三格的 `labelKey` 是不带占位的完整标签——「键 + 值」行统一形状里 `labelTemplate`
/// 缺省（= 直接 `t(labelKey)`）的那一类（悬浮层两处短句行给 `true`，见 hm-core `deck_panel` / `bg::panel` 的同名守卫）；
/// 两种语言、两个桶都锁住，免得哪天换成 `session.bgAvg` 一类短句而 hm-ui 照旧直接取词。
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "夹具读仓库 locales/*.json 核对标签键无占位（只在测试里，生产代码不碰文件系统）"
)]
fn session_metric_labels_are_plain_keys() {
    let s = SessionRecapVM {
        bg_avg_place: Some(3.5),
        bg_top1: Some(0),
        bg_top4: Some(1),
        bg_duo_games: Some(2),
        bg_duo_avg_place: Some(2.0),
        bg_duo_top1: Some(1),
        bg_duo_top2: Some(1),
        ..session(0, 0, 2)
    };
    let keys: Vec<String> = [SessionBgBucket::Solo, SessionBgBucket::Duo]
        .into_iter()
        .flat_map(|bucket| session_metrics(&s, bucket))
        .map(|m| m.label_key)
        .collect();
    assert_eq!(keys.len(), 6, "两桶各三格");
    for lang in ["zh-CN", "en-US"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../locales")
            .join(format!("{lang}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
        let dict: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&text).expect("字典是扁平的 JSON 对象");
        for key in &keys {
            let raw = dict
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_else(|| panic!("{lang} 缺键 {key}"));
            assert!(!raw.contains('{'), "{lang} {key}：标签带占位（{raw}）");
        }
    }
}

/// MB 数走 JS `toFixed(1)` 口径（`hm_contract::jsfmt::js_to_fixed`，逐值用例在 hm-contract `jsfmt::tests`）：
/// 精确展开后恰好一半取大（Rust `{:.1}` 取偶）。
#[test]
fn mb_text_rounds_like_to_fixed() {
    // 追赶进度的 MB：1.25 MB 恰好一半
    assert_eq!(mb_text(1_310_720), "1.3");
    assert_eq!(mb_text(-5), "0.0");
    assert_eq!(mb_text(3 * 1024 * 1024 + 734_003), "3.7");
}

/// 源头判出了类别就按类别写短因，原文是哪种语言的报错都不看；判不出的（`other`）按原文兜底。
#[test]
fn host_error_short_reason_follows_the_kind() {
    let r = |kind: ErrKind, detail: &str| render(&err_text(&host_err(kind, detail)));
    assert_eq!(
        r(
            ErrKind::Busy,
            "Der Prozess kann nicht auf die Datei zugreifen, da sie von einem anderen Prozess \
                 verwendet wird. (os error 32)"
        ),
        "err.kind.busy"
    );
    assert_eq!(r(ErrKind::Perm, "拒绝访问。 (os error 5)"), "err.kind.perm");
    assert_eq!(r(ErrKind::Disk, "no storage space"), "err.kind.disk");
    assert_eq!(r(ErrKind::Timeout, "request timed out"), "err.kind.timeout");
    assert_eq!(r(ErrKind::Net, "network error: offline"), "err.kind.net");
    assert_eq!(
        r(ErrKind::Missing, "系统找不到指定的路径。 (os error 3)"),
        "err.kind.missing"
    );
    assert_eq!(r(ErrKind::Other, "  HTTP 503  "), "HTTP 503");
    assert_eq!(
        r(ErrKind::Other, "write D:\\data\\settings.json 失败：boom"),
        "err.kind.other"
    );
    let toast = |kind: ErrKind, detail: &str| render(&err_toast_text(&host_err(kind, detail)));
    assert_eq!(
        toast(ErrKind::Perm, "拒绝访问。 (os error 5)"),
        "err.kind.perm"
    );
    assert_eq!(
        toast(ErrKind::Other, "write D:\\data\\settings.json 失败：boom"),
        "err.kind.otherToast"
    );
}

/// 只有原文时的兜底：先认 Windows 系统错误码（报错是哪种语言都行），再认 Rust 在 Windows 上的说法；认不出但像
/// 系统错误串（带错误码 / Windows 路径）的换「发生系统错误」，其余原样。
#[test]
fn user_err_short_reasons() {
    let r = |raw: &str| render(&user_err(raw));
    assert_eq!(
        r("write C:\\Users\\x\\AppData\\Local\\Blizzard\\Hearthstone\\log.config 失败：拒绝访问。 (os error 5)"),
        "err.kind.perm"
    );
    assert_eq!(
        r(
            "rename matches.json 失败：Der Prozess kann nicht auf die Datei zugreifen, da sie von \
               einem anderen Prozess verwendet wird. (os error 32)"
        ),
        "err.kind.busy"
    );
    assert_eq!(
        r("Il n'y a pas assez d'espace sur le disque. (os error 112)"),
        "err.kind.disk"
    );
    assert_eq!(r("系统找不到指定的路径。 (os error 3)"), "err.kind.missing");
    // 错误码被截掉时认 Windows 的报错原文
    assert_eq!(
        r(
            "write C:\\Users\\x\\matches.json 失败：The process cannot access the file because it \
               is being used by another process"
        ),
        "err.kind.busy"
    );
    assert_eq!(r("磁盘空间不足"), "err.kind.disk");
    // `io::ErrorKind` 的描述、reqwest 的网络错误
    assert_eq!(r("permission denied"), "err.kind.perm");
    assert_eq!(
        r("network error: error sending request for url (https://api.hearthstonejson.com/v1/latest/)"),
        "err.kind.net"
    );
    assert_eq!(
        r("error sending request for url: operation timed out"),
        "err.kind.timeout",
        "超时排在网络之前"
    );
    // 认不出：带错误码或 Windows 路径的换「发生系统错误」，其余原样
    assert_eq!(
        r("由于目标计算机积极拒绝，无法连接。 (os error 10061)"),
        "err.kind.other"
    );
    assert_eq!(r("weird failure at D:\\data\\x"), "err.kind.other");
    assert_eq!(r("  HTTP 503  "), "HTTP 503");
    assert_eq!(r("宿主已本地化的原因"), "宿主已本地化的原因");
    assert_eq!(r("   "), "");
    // Node 的 errno 名与文案 Rust 不会产出，不再当短因认
    assert_eq!(r("EBUSY: resource is locked"), "EBUSY: resource is locked");
    assert_eq!(r("ENOENT"), "ENOENT");
}

/// 宿主错误原文去首尾空白按 JS `trim`（TS `raw.trim()`）：U+FEFF 照剥；U+0085 不是 JS 空白，留在短因与悬停原文里，
/// 只有它的串也算有值。
#[test]
fn raw_error_text_trims_like_js() {
    let r = |raw: &str| render(&user_err(raw));
    assert_eq!(
        r("\u{feff} 宿主已本地化的原因 \u{3000}"),
        "宿主已本地化的原因"
    );
    assert_eq!(
        r("\u{85}宿主已本地化的原因\u{85}"),
        "\u{85}宿主已本地化的原因\u{85}"
    );
    assert_eq!(tip_of(Some("\u{85}")), Some(UiText::raw("\u{85}")));
}

/// U12：`user_err_toast` 只把兜底的「（悬停查看详情）」换成 toast 口径的 `err.kind.otherToast`，短因 / 原样分支同 `user_err`。
#[test]
fn user_err_toast_swaps_only_the_generic_fallback() {
    let r = |raw: &str| render(&user_err_toast(raw));
    assert_eq!(r("weird failure at D:\\data\\x"), "err.kind.otherToast");
    assert_eq!(
        r("由于目标计算机积极拒绝，无法连接。 (os error 10061)"),
        "err.kind.otherToast"
    );
    for raw in [
        "network error: error sending request for url (https://api.hearthstonejson.com/v1/latest/)",
        "rename matches.json 失败：另一个程序正在使用此文件，进程无法访问。 (os error 32)",
        "  HTTP 503  ",
        "宿主已本地化的原因",
        "   ",
    ] {
        assert_eq!(r(raw), render(&user_err(raw)), "{raw}");
    }
}

/// `ui/errText.ts` 的 `cnFallbackErrText`。
#[test]
fn cn_fallback_err_variants() {
    let r = |raw: &str| render(&cn_fallback_err(raw));
    assert_eq!(
        r("cn cards fallback paused after repeated failures"),
        "status.net.cnReason.paused"
    );
    assert_eq!(r("cn cards api returned code 5"), "status.net.cnReason.api");
    assert_eq!(
        r("unexpected cn cards payload: missing list"),
        "status.net.cnReason.payload"
    );
    assert_eq!(
        r("cn cards request failed: operation timed out"),
        "err.kind.timeout"
    );
    assert_eq!(r("cn cards request failed: HTTP 503"), "HTTP 503");
    assert_eq!(
        r("cn cards request failed: something odd"),
        "err.kind.other"
    );
    assert_eq!(r("国服接口说了中文"), "国服接口说了中文");
}

/// `storeIssueText`（`app.ts`）的分支：损坏无备份 / 元素级损坏 / 归档读失败 / 非 UTF-8 / 不是合法 JSON / 配置文件读不了 /
/// 恢复失败；存档行 err，数据类问题挂「打开备份目录」、配置文件类挂「打开数据目录」，两类都有时两个都挂，原文进悬停。
#[test]
fn store_issue_texts() {
    let issue = |store: StoreKind, kind: StoreIssueKind| StoreIssue {
        store,
        kind,
        ..StoreIssue::default()
    };
    let t = |i: &StoreIssue| render(&store_issue_text(i));
    assert!(t(&issue(StoreKind::Matches, StoreIssueKind::Corrupt))
        .starts_with("status.storeIssue.corruptNoBackup|store=status.store.matches,backup=,dropped=0,total=0,detail="));
    let elements = StoreIssue {
        backup: Some("matches.json.bak".into()),
        dropped: Some(3),
        total: Some(10),
        ..issue(StoreKind::Matches, StoreIssueKind::Corrupt)
    };
    assert_eq!(
        t(&elements),
        "status.storeIssue.corruptElements|store=status.store.matches,backup=matches.json.bak,dropped=3,total=10,detail="
    );
    let archive = StoreIssue {
        detail: Some("archive".into()),
        error: Some(host_err(
            ErrKind::Busy,
            "另一个程序正在使用此文件，进程无法访问。 (os error 32)",
        )),
        ..issue(StoreKind::Matches, StoreIssueKind::ReadError)
    };
    assert!(t(&archive).starts_with("status.storeIssue.archiveReadError|"));
    assert!(
        t(&archive).ends_with(",detail=err.kind.busy"),
        "{}",
        t(&archive)
    );
    assert_eq!(
        store_issue_tip(&archive).as_deref(),
        Some("archive: 另一个程序正在使用此文件，进程无法访问。 (os error 32)")
    );
    let utf8 = StoreIssue {
        detail: Some("invalid-utf8: archetypes.json".into()),
        ..issue(StoreKind::Config, StoreIssueKind::ReadError)
    };
    assert!(t(&utf8).starts_with("status.storeIssue.invalidUtf8|store=status.store.config,"));
    assert!(t(&utf8).ends_with(",file=archetypes.json"));
    let json = StoreIssue {
        detail: Some(
            "invalid-json: meta-stats.json: EOF while parsing a list at line 1 column 10".into(),
        ),
        ..issue(StoreKind::Config, StoreIssueKind::Corrupt)
    };
    assert!(t(&json).starts_with("status.storeIssue.invalidJson|store=status.store.config,"));
    assert!(t(&json).ends_with(",file=meta-stats.json"), "{}", t(&json));
    let config = StoreIssue {
        detail: Some("meta-stats.json".into()),
        error: Some(host_err(ErrKind::Perm, "拒绝访问。 (os error 5)")),
        ..issue(StoreKind::Config, StoreIssueKind::ReadError)
    };
    assert!(t(&config).starts_with("status.storeIssue.configReadError|store=status.store.config,"));
    assert!(
        t(&config).contains("detail=err.kind.perm"),
        "{}",
        t(&config)
    );
    assert!(t(&issue(StoreKind::Restore, StoreIssueKind::PersistFailed))
        .starts_with("status.storeIssue.restoreFailed|"));
    assert!(t(&issue(StoreKind::Decks, StoreIssueKind::PersistFailed))
        .starts_with("status.storeIssue.persistFailed|"));
    let mut fx = Fx::healthy();
    let disk_full = "write C:\\Users\\x\\AppData\\Roaming\\HearthMate\\matches.json 失败：\
                         There is not enough space on the disk. (os error 112)";
    fx.hs.store_issues = Some(vec![
        StoreIssue {
            error: Some(host_err(ErrKind::Disk, disk_full)),
            ..issue(StoreKind::Matches, StoreIssueKind::PersistFailed)
        },
        issue(StoreKind::Arena, StoreIssueKind::ArchiveFailed),
    ]);
    let row = fx.row("st-store").expect("露出");
    assert_eq!(row.tone, StatusTone::Err);
    assert!(render(&row.text)
        .contains("detail=err.kind.disklist.sepClausestatus.storeIssue.archiveFailed"));
    assert_eq!(tip(&row), disk_full);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::OpenBackups, "act.openBackup", None)]
    );
    fx.hs.store_issues = Some(vec![json.clone()]);
    let row = fx.row("st-store").expect("露出");
    assert!(!render(&row.text).contains("EOF"), "解析报错只进悬停");
    assert_eq!(tip(&row), json.detail.as_deref().unwrap_or_default());
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::OpenDataDir, "act.openDataDir", None)],
        "配置文件就在用户数据目录，没有备份可看"
    );
    fx.hs.store_issues = Some(vec![
        issue(StoreKind::Arena, StoreIssueKind::ArchiveFailed),
        json.clone(),
    ]);
    let row = fx.row("st-store").expect("露出");
    assert_eq!(
        labels(&row.actions),
        vec![
            (StatusActionKind::OpenBackups, "act.openBackup", None),
            (StatusActionKind::OpenDataDir, "act.openDataDir", None),
        ]
    );
}

/// 战绩落库队列（T-02）：重试中 warn；永久失败 / spill 异常 err，spill 原因换短因、原文进悬停；动作打开数据目录。
#[test]
fn pending_matches_row() {
    let mut fx = Fx::healthy();
    fx.hs.pending_match_writes = Some(PendingMatchWritesVM {
        retrying: 2,
        ..PendingMatchWritesVM::default()
    });
    let row = fx.row("st-pending-matches").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.pendingMatchesDetail|retrying=2,failed=0"
    );
    assert_eq!(row.tone, StatusTone::Warn);
    let full = "write C:\\Users\\x\\AppData\\Roaming\\HearthMate\\pending-matches.json 失败：\
                    Auf dem Datenträger ist nicht genügend Speicherplatz vorhanden. (os error 112)";
    fx.hs.pending_match_writes = Some(PendingMatchWritesVM {
        retrying: 0,
        failed: 1,
        spill_error: Some(host_err(ErrKind::Disk, full)),
    });
    let row = fx.row("st-pending-matches").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.pendingMatchesDetail|retrying=0,failed=1; status.pendingMatchesSpillError|err=err.kind.disk"
    );
    assert_eq!(row.tone, StatusTone::Err);
    assert_eq!(tip(&row), full);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::OpenDataDir, "act.openDataDir", None)]
    );
}

/// C8：本次运行有对局没能保存——重试队列空着时同一行单独露出（err、复数句、动作导出诊断包）；与挂起 / 失败
/// 并存时句末接上、动作仍是打开数据目录；计数 0 当作没丢。
#[test]
fn pending_matches_row_reports_lost_matches() {
    let mut fx = Fx::healthy();
    fx.hs.lost_matches = Some(LostMatchesVM {
        count: 2,
        last_at: 1_700_000_000_000,
    });
    let row = fx.row("st-pending-matches").expect("丢了局就露出");
    assert_eq!(render(&row.text), "status.lostMatches|n=2");
    assert_eq!(row.tone, StatusTone::Err);
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::ExportDiagnostics,
            "btn.exportDiagnostics",
            None
        )]
    );

    fx.hs.lost_matches = Some(LostMatchesVM {
        count: 1,
        last_at: 1_700_000_000_000,
    });
    fx.hs.pending_match_writes = Some(PendingMatchWritesVM {
        retrying: 1,
        ..PendingMatchWritesVM::default()
    });
    let row = fx.row("st-pending-matches").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.pendingMatchesDetail|retrying=1,failed=0; status.lostMatches|n=1"
    );
    assert_eq!(
        row.tone,
        StatusTone::Err,
        "只是重试中本该 warn，丢了局升 err"
    );
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::OpenDataDir, "act.openDataDir", None)]
    );

    fx.hs.pending_match_writes = None;
    fx.hs.lost_matches = Some(LostMatchesVM::default());
    assert!(fx.row("st-pending-matches").is_none(), "计数 0 当作没丢");
}

/// 冷启动追赶：info，阶段 / MB / 百分比。
#[test]
fn catchup_row_progress() {
    let mut fx = Fx::healthy();
    fx.hs.catchup = Some(CatchupVM {
        phase: CatchupPhase::Replay,
        bytes_done: 1_310_720,
        bytes_total: 5_242_880,
    });
    let row = fx.row("st-catchup").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.catchup.progress|phase=status.catchup.replay,done=1.3,total=5.0,pct=25"
    );
    assert_eq!(row.tone, StatusTone::Info);
}

/// 冷启动追赶总量未知（`bytes_total <= 0`）：只写阶段，不写 MB 与百分比。
#[test]
fn catchup_row_without_total_shows_phase_only() {
    let mut fx = Fx::healthy();
    for (phase, key, total) in [
        (CatchupPhase::Scan, "status.catchup.scan", 0),
        (CatchupPhase::Replay, "status.catchup.replay", -1),
    ] {
        fx.hs.catchup = Some(CatchupVM {
            phase,
            bytes_done: 1_310_720,
            bytes_total: total,
        });
        let row = fx.row("st-catchup").expect("露出");
        assert_eq!(
            render(&row.text),
            format!("status.catchup.preparing|phase={key}")
        );
        assert_eq!(row.tone, StatusTone::Info);
    }
}

/// 冷启动追赶总量已知：哪怕只有 1 字节也照原句写数字与百分比（已做超过总量时封顶 100）。
#[test]
fn catchup_row_with_total_keeps_progress_sentence() {
    let mut fx = Fx::healthy();
    fx.hs.catchup = Some(CatchupVM {
        phase: CatchupPhase::Scan,
        bytes_done: 0,
        bytes_total: 1,
    });
    let row = fx.row("st-catchup").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.catchup.progress|phase=status.catchup.scan,done=0.0,total=0.0,pct=0"
    );
    fx.hs.catchup = Some(CatchupVM {
        phase: CatchupPhase::Replay,
        bytes_done: 6_291_456,
        bytes_total: 5_242_880,
    });
    let row = fx.row("st-catchup").expect("露出");
    assert_eq!(
        render(&row.text),
        "status.catchup.progress|phase=status.catchup.replay,done=6.0,total=5.0,pct=100"
    );
}

/// 集成行：OBS 动作按成因、Twitch 登录失败复述原文、浏览器源 token 重生成去设置。
#[test]
fn integration_rows_texts_and_actions() {
    let mut fx = Fx::healthy();
    fx.flags.obs_enabled = true;
    fx.flags.twitch_enabled = true;
    fx.flags.http_overlay_enabled = true;
    let row = fx.row("st-obs").expect("OBS 开着");
    assert_eq!(render(&row.text), "status.obsDisconnected");
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::DeepLink,
            "act.checkObsAddress",
            Some("set-obs-url")
        )]
    );
    fx.hs.obs_secret_issue = Some(SecretIssueKind::Missing);
    let row = fx.row("st-obs").expect("OBS 开着");
    assert_eq!(render(&row.text), "status.obsSecretIssue.missing");
    assert_eq!(row.tone, StatusTone::Err);
    assert_eq!(row.actions[0].label_key, "act.fillPassword");
    fx.hs.obs_secret_issue = None;
    fx.hs.obs_remote_blocked = Some(true);
    let row = fx.row("st-obs").expect("OBS 开着");
    assert_eq!(render(&row.text), "status.obsRemoteBlocked");
    assert_eq!(
        row.actions[0].anchor.as_deref(),
        Some("set-obs-allow-remote")
    );
    fx.hs.twitch_auth_error = Some("Login authentication failed".into());
    let row = fx.row("st-twitch").expect("Twitch 开着");
    assert_eq!(
        render(&row.text),
        "status.twitchAuthFailed|msg=Login authentication failed"
    );
    assert_eq!(row.actions[0].anchor.as_deref(), Some("set-twitch-oauth"));
    fx.hs.http_overlay_ready = Some(true);
    fx.hs.http_overlay_token_reset = Some(true);
    let row = fx.row("st-http-token").expect("露出");
    assert_eq!(row.actions[0].anchor.as_deref(), Some("set-http-overlay"));
    // 结论条：OBS 地址被拒那条行动作就是「去设置」，不再补第二颗
    let page = fx.page();
    assert!(
        page.hero
            .fixes
            .iter()
            .filter(|a| a.label_key == "act.goSettings")
            .count()
            <= 1
    );
}

/// 浏览器源行只在开关开着时露出，分三态：已就绪给空文案（渲染层拉到地址前收起）；未就绪、宿主没给失败原因是
/// 「启动中」（info：不计入汇总、没有动作）；带原因是启动失败（err，动作去端口那一行）——端口被占说出端口、
/// 系统原文进悬停提示，其余复述系统原文。
#[test]
fn http_overlay_row_starting_failed_running() {
    let mut fx = Fx::healthy();
    fx.hs.http_overlay_ready = Some(false);
    fx.hs.http_overlay_error = Some(HttpOverlayErrorVM {
        kind: HttpOverlayErrorKind::PortInUse,
        port: Some(9666),
        detail: "address in use".into(),
    });
    assert!(fx.row("st-http-overlay").is_none(), "开关关着不出这一行");

    fx.flags.http_overlay_enabled = true;
    let row = fx.row("st-http-overlay").expect("浏览器源开着");
    assert_eq!(
        (render(&row.text).as_str(), row.tone),
        (
            "status.httpOverlay.reason.portInUse|port=9666",
            StatusTone::Err
        )
    );
    assert_eq!(tip(&row), "address in use");
    assert_eq!(
        labels(&row.actions),
        vec![(
            StatusActionKind::DeepLink,
            "act.goSettings",
            Some("set-http-overlay-port")
        )]
    );
    let health = fx.vm().health;
    assert_eq!(
        health
            .rows
            .iter()
            .map(|r| (r.id.as_str(), r.kind))
            .collect::<Vec<_>>(),
        vec![("st-http-overlay", StatusRowKind::Err)]
    );

    fx.hs.http_overlay_error = None;
    let row = fx.row("st-http-overlay").expect("浏览器源开着");
    assert_eq!(
        (render(&row.text).as_str(), row.tone),
        ("status.httpOverlay.starting", StatusTone::Info)
    );
    assert!(row.actions.is_empty(), "启动中不给「去设置」");
    assert!(fx.vm().health.rows.is_empty(), "启动中不计入汇总");

    fx.hs.http_overlay_error = Some(HttpOverlayErrorVM {
        kind: HttpOverlayErrorKind::Other,
        port: None,
        detail: "拒绝访问".into(),
    });
    let row = fx.row("st-http-overlay").expect("浏览器源开着");
    assert_eq!(
        (render(&row.text).as_str(), row.tone),
        (
            "status.httpOverlay.reason.other|detail=拒绝访问",
            StatusTone::Err
        )
    );
    assert!(row.tip_raw.is_none(), "原文已在句子里");

    fx.hs.http_overlay_error = None;
    fx.hs.http_overlay_ready = Some(true);
    let row = fx.row("st-http-overlay").expect("浏览器源开着");
    assert_eq!(
        (&row.text, row.tone),
        (&UiText::default(), StatusTone::Info)
    );
    assert!(row.actions.is_empty());
}

/// 悬浮层开关 / 锁定行（F2-02）与预览按钮（IR2-G-12）。
#[test]
fn overlay_switch_row_and_preview_button() {
    let mut fx = Fx::healthy();
    assert!(fx.row("st-overlay").is_none());
    assert_eq!(fx.page().preview.label_key, "btn.overlayPreview.off");
    fx.settings.overlay_preview = true;
    let preview = fx.page().preview;
    assert_eq!(
        (preview.label_key.as_str(), preview.on),
        ("btn.overlayPreview.on", true)
    );
    fx.flags.overlay_enabled = false;
    let page = fx.page();
    assert_eq!(page.preview.label_key, "btn.overlayPreview.enable");
    assert!(!page.preview.on);
    let row = fx.row("st-overlay").expect("关掉露出");
    assert_eq!(
        (render(&row.text).as_str(), row.tone),
        ("status.overlay.off", StatusTone::Warn)
    );
    assert_eq!(row.actions[0].kind, StatusActionKind::EnableOverlay);
    fx.flags.overlay_enabled = true;
    fx.flags.click_through_locked = true;
    let row = fx.row("st-overlay").expect("锁定露出");
    assert_eq!(
        (render(&row.text).as_str(), row.tone),
        ("status.overlay.locked", StatusTone::Info)
    );
    assert_eq!(row.actions[0].kind, StatusActionKind::UnlockOverlay);
}

/// 「从备份恢复」toast（B4-08 / IR2-E-09）：成功 ok、延期常驻 warn（原因换短因）、失败 err。
#[test]
fn restore_toast_variants() {
    let mut fx = Fx::healthy();
    fx.hs.restore_notice = Some(RestoreNoticeVM {
        kind: RestoreNoticeKind::Applied,
        files: 3,
        ts: 42,
        ..RestoreNoticeVM::default()
    });
    let toast = fx.page().restore_toast.expect("有结论就弹");
    assert_eq!(toast.id, 42);
    assert_eq!((toast.tone, toast.sticky), (StatusTone::Ok, false));
    assert_eq!(
        render(&toast.text),
        "status.restoreNotice.applied|n=3,error="
    );
    fx.hs.restore_notice = Some(RestoreNoticeVM {
        kind: RestoreNoticeKind::Deferred,
        attempts: 2,
        error: Some(host_err(
            ErrKind::Busy,
            "rename C:\\Users\\x\\AppData\\Roaming\\HearthMate\\matches.json 失败：\
                 另一个程序正在使用此文件，进程无法访问。 (os error 32)",
        )),
        ts: 43,
        ..RestoreNoticeVM::default()
    });
    let toast = fx.page().restore_toast.expect("有结论就弹");
    assert_eq!((toast.tone, toast.sticky), (StatusTone::Warn, true));
    assert_eq!(
        render(&toast.text),
        "status.restoreNotice.deferred|n=2,error=err.kind.busy"
    );
    fx.hs.restore_notice = None;
    assert!(fx.page().restore_toast.is_none());
}

/// 侧车牌集帧计数（IR2-G-21）：只在专家模式露出，帧数降序（稳定），info。
#[test]
fn memory_arena_frames_only_in_expert_mode() {
    let mut fx = Fx::healthy();
    let stat = |frames: i64| ArenaDeckFrameStat {
        frames,
        ..ArenaDeckFrameStat::default()
    };
    fx.hs.mem_reader = Some(MemReaderVM {
        attached: true,
        arena_deck_frame_stats: Some(
            [
                ("noRun/empty/scene3".to_string(), stat(30)),
                ("run/nonEmpty/scene10".to_string(), stat(120)),
                ("run/empty/scene10".to_string(), stat(30)),
            ]
            .into_iter()
            .collect(),
        ),
        ..MemReaderVM::default()
    });
    assert!(fx.row("st-mem-arena").is_none(), "普通模式不上屏");
    fx.settings.ui_mode = UiMode::Expert;
    let row = fx.row("st-mem-arena").expect("专家模式露出");
    assert_eq!(
        render(&row.text),
        "run/nonEmpty/scene10×120 · noRun/empty/scene3×30 · run/empty/scene10×30"
    );
    assert_eq!(row.tone, StatusTone::Info);
}

/// 页脚提示（IR2-G-21）：确认是独占全屏才露出；有边框 / 无边框窗口、模式不知道、没有窗口时都收起。
#[test]
fn footer_tip_follows_window_mode() {
    let mut fx = Fx::healthy();
    assert!(!fx.page().footer_tip);
    fx.hs.hs_window.as_mut().expect("基态有窗口").mode = Some(HsWindowMode::Windowed);
    assert!(!fx.page().footer_tip);
    fx.hs.hs_window.as_mut().expect("基态有窗口").mode = Some(HsWindowMode::Unknown);
    assert!(!fx.page().footer_tip);
    fx.hs.hs_window.as_mut().expect("基态有窗口").mode = None;
    assert!(!fx.page().footer_tip);
    fx.hs.hs_window.as_mut().expect("基态有窗口").mode = Some(HsWindowMode::Fullscreen);
    assert!(fx.page().footer_tip);
    fx.hs.hs_window = None;
    assert!(!fx.page().footer_tip);
}

/// 侧车未附加：按炉石进程是否在跑分开说（与进程行同一份事实）；进程探测失败、不知道在不在跑时只说未附加。
#[test]
fn detached_reader_says_whether_hearthstone_runs() {
    let mut fx = Fx::healthy();
    fx.hs.mem_reader = Some(MemReaderVM::default());
    let row = fx.row("st-mem").expect("侧车开着");
    assert_eq!(render(&row.text), "status.memReader.detachedLoading");
    assert_eq!(row.tone, StatusTone::Warn);
    assert_eq!(
        labels(&row.actions),
        vec![(StatusActionKind::RetryMemoryReader, "act.retry", None)]
    );
    fx.hs.process_running = false;
    assert_eq!(fx.text("st-process"), "status.notRunning");
    assert_eq!(fx.text("st-mem"), "status.memReader.detachedNoGame");
    fx.hs.process_detection_error = Some(true);
    assert_eq!(fx.text("st-process"), "status.processError");
    assert_eq!(fx.text("st-mem"), "status.memReader.detached");
}
