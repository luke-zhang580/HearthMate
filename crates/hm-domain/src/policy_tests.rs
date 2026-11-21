use super::{
    click_through_should_ignore, clipboard_poll_interval_ms, display_matching, exit_request_plan,
    lost_window_rebuild_allowed, main_window_close_should_hide, next_deck_code,
    overlay_scene_flags, overlay_should_show, overlay_target_bounds, window_visibility_action,
    DisplaySig, DisplayWatch, ExitRequestInput, ExitRequestPlan, ExtraPanel, LostWindowRebuildGate,
    OverlayRectVM, OverlayShowInput, RebuildDecision, WindowVisibilityAction, EXTRA_PANELS,
    OVERLAY_HOTKEY_BINDINGS,
};
use hm_contract::types::{DipRect, HsWindowVM};

fn rect(x: f64, y: f64, width: f64, height: f64) -> DipRect {
    DipRect {
        x,
        y,
        width,
        height,
    }
}

fn mon(x: f64, y: f64, width: f64, height: f64) -> super::MonitorArea {
    super::MonitorArea {
        bounds: rect(x, y, width, height),
        work: rect(x, y, width, height - 40.0),
    }
}

/// 判据同 Windows 的 `MonitorFromRect(…NEAREST)`：重叠面积最大者；都不重叠取最近；
/// 没有显示器为 `None`。
#[test]
fn display_matching_prefers_largest_overlap_then_nearest() {
    let ms = [
        mon(0.0, 0.0, 1920.0, 1080.0),
        mon(1920.0, 0.0, 2560.0, 1440.0),
    ];
    assert_eq!(
        display_matching(&rect(100.0, 100.0, 300.0, 600.0), &ms),
        Some(0)
    );
    assert_eq!(
        display_matching(&rect(2600.0, 100.0, 300.0, 600.0), &ms),
        Some(1)
    );
    // 跨屏：主屏 20 px、副屏 280 px → 副屏
    assert_eq!(
        display_matching(&rect(1900.0, 100.0, 300.0, 600.0), &ms),
        Some(1)
    );
    // 完全在外（副屏右侧更远处）→ 最近的是副屏
    assert_eq!(
        display_matching(&rect(9000.0, 100.0, 300.0, 600.0), &ms),
        Some(1)
    );
    // 在主屏左侧外 → 主屏
    assert_eq!(
        display_matching(&rect(-900.0, 100.0, 300.0, 600.0), &ms),
        Some(0)
    );
    // 副屏拔掉：原副屏坐标只剩主屏可选
    assert_eq!(
        display_matching(&rect(2600.0, 100.0, 300.0, 600.0), &ms[..1]),
        Some(0)
    );
    assert_eq!(display_matching(&rect(0.0, 0.0, 10.0, 10.0), &[]), None);
    // 零尺寸矩形（面板宽高缺失）按点处理：落在哪块屏里就是哪块
    assert_eq!(
        display_matching(&rect(2000.0, 10.0, 0.0, 0.0), &ms),
        Some(1)
    );
}

fn base() -> OverlayShowInput {
    OverlayShowInput {
        overlay_enabled: true,
        in_game: true,
        ..OverlayShowInput::default()
    }
}

/// 回归：Rust 的 `std::env::consts::OS` 在 Windows 上是 `"windows"` 不是 `"win32"`，
/// 按 `"win32"` 比较会让 `hideWhenHsExited` 在 Windows 上成死代码。
#[test]
fn hs_exited_hides_overlay_on_the_real_windows_platform() {
    use super::{hide_overlay_when_hs_exited, Platform};
    assert!(
        hide_overlay_when_hs_exited(Platform::Windows, false),
        "Windows 上炉石退出必须隐藏悬浮层"
    );
    assert!(!hide_overlay_when_hs_exited(Platform::Windows, true));
    assert!(
        !hide_overlay_when_hs_exited(Platform::Other, false),
        "其它平台不跟进程走"
    );
    assert_eq!(
        Platform::current().is_windows(),
        std::env::consts::OS == "windows",
        "cfg!(windows) 与 consts::OS 必须同口径"
    );
}

/// 穿透轮询只吃缓存的几何——窗口未显示 / 缓存缺失时不动作，
/// 混合 DPI（1.5）与非零原点下命中换算正确。
#[test]
fn click_through_decision_uses_cached_geometry_only() {
    use super::{click_through_decision, OverlayGeom};
    let rects = [OverlayRectVM {
        x: 100.0,
        y: 50.0,
        w: 200.0,
        h: 100.0,
    }];
    let geom = OverlayGeom::from_logical(
        &DipRect {
            x: 1_000.0,
            y: 200.0,
            width: 1_280.0,
            height: 720.0,
        },
        1.5,
        true,
    );
    assert_eq!(
        (geom.x, geom.y, geom.width, geom.height),
        (1_500, 300, 1_920, 1_080)
    );
    // 光标（物理）落在矩形里：逻辑 (1000+150, 200+80) → 窗内 (150, 80)
    let inside = Some((1_150.0 * 1.5, 280.0 * 1.5));
    assert_eq!(
        click_through_decision(Some(&geom), false, false, &rects, inside),
        Some(false)
    );
    let outside = Some((1_000.0 * 1.5, 200.0 * 1.5));
    assert_eq!(
        click_through_decision(Some(&geom), false, false, &rects, outside),
        Some(true)
    );
    // 锁定：不做命中测试，恒穿透
    assert_eq!(
        click_through_decision(Some(&geom), true, false, &rects, inside),
        Some(true)
    );
    // 锁定 + 按住 Alt：照常命中测试，压在面板上即临时取消穿透
    assert_eq!(
        click_through_decision(Some(&geom), true, true, &rects, inside),
        Some(false)
    );
    assert_eq!(
        click_through_decision(Some(&geom), true, true, &rects, outside),
        Some(true)
    );
    // 未显示 / 没有缓存：这一拍什么都不做（不去问主线程）
    let hidden = OverlayGeom {
        visible: false,
        ..geom
    };
    assert_eq!(
        click_through_decision(Some(&hidden), false, false, &rects, inside),
        None
    );
    assert_eq!(
        click_through_decision(None, false, false, &rects, inside),
        None
    );
    // 逻辑外框可以从缓存还原（跟窗比对用）
    let back = geom.logical_bounds().expect("缩放合法");
    assert!((back.x - 1_000.0).abs() < 1e-9 && (back.height - 720.0).abs() < 1e-9);
}

/// 点了一下悬浮层 / 独立面板（前台变成本进程的这扇窗）不算失焦，不隐藏。
#[test]
fn clicking_our_own_overlay_does_not_count_as_unfocused() {
    let o = OverlayShowInput {
        hide_when_unfocused: true,
        hs_foreground: Some(false),
        own_overlay_foreground: true,
        ..base()
    };
    assert!(overlay_should_show(&o), "前台是自家悬浮层时按炉石在前台算");
    // 前台真是别的程序：照常失焦隐藏
    let away = OverlayShowInput {
        own_overlay_foreground: false,
        ..o
    };
    assert!(!overlay_should_show(&away));
    // 最小化与设置开关的语义不变
    let minimized = OverlayShowInput {
        hs_minimized: Some(true),
        ..o
    };
    assert!(!overlay_should_show(&minimized));

    // 前台句柄比对：只认登记过的悬浮层 / 面板句柄
    use super::foreground_is_own_overlay;
    assert!(foreground_is_own_overlay(Some(0x1234), &[0x1234, 0x5678]));
    assert!(
        !foreground_is_own_overlay(Some(0x9999), &[0x1234]),
        "主窗 / 别的程序"
    );
    assert!(
        !foreground_is_own_overlay(Some(0), &[0]),
        "0 = 没有前台窗口"
    );
    assert!(!foreground_is_own_overlay(None, &[0x1234]));
}

/// `overlay_should_show` 各判定分支的逐条用例。
#[test]
fn overlay_visibility_matches_ts_cases() {
    assert!(overlay_should_show(&base()));
    // 总开关关掉：预览也救不回来
    assert!(!overlay_should_show(&OverlayShowInput {
        overlay_enabled: false,
        overlay_preview: true,
        ..base()
    }));
    // 预览压过一切（含炉石已退出）
    assert!(overlay_should_show(&OverlayShowInput {
        overlay_preview: true,
        hide_when_hs_exited: true,
        in_game: false,
        ..base()
    }));
    // 炉石退出
    assert!(!overlay_should_show(&OverlayShowInput {
        hide_when_hs_exited: true,
        ..base()
    }));
    // 既不在对局也不在 GAMEPLAY / DRAFT
    assert!(!overlay_should_show(&OverlayShowInput {
        in_game: false,
        ..base()
    }));
    assert!(overlay_should_show(&OverlayShowInput {
        in_game: false,
        scene_gameplay: true,
        ..base()
    }));
    assert!(overlay_should_show(&OverlayShowInput {
        in_game: false,
        arena_drafting: true,
        ..base()
    }));
    // 最小化一律隐藏，与 hideWhenUnfocused 无关
    assert!(!overlay_should_show(&OverlayShowInput {
        hs_minimized: Some(true),
        hide_when_unfocused: false,
        ..base()
    }));
    // 主播模式压过失焦
    assert!(overlay_should_show(&OverlayShowInput {
        streamer_mode: true,
        hide_when_unfocused: true,
        hs_foreground: Some(false),
        ..base()
    }));
    // 失焦隐藏
    assert!(!overlay_should_show(&OverlayShowInput {
        hide_when_unfocused: true,
        hs_foreground: Some(false),
        ..base()
    }));
    // fail-open：前台状态未知时不隐藏
    assert!(overlay_should_show(&OverlayShowInput {
        hide_when_unfocused: true,
        hs_foreground: None,
        ..base()
    }));
}

#[test]
fn scene_flags_respect_draft_mode() {
    assert_eq!(
        overlay_scene_flags(Some("GAMEPLAY"), false, None),
        (true, false)
    );
    assert_eq!(
        overlay_scene_flags(Some("DRAFT"), false, None),
        (false, true)
    );
    assert_eq!(overlay_scene_flags(Some("HUB"), true, None), (false, true));
    // Arena.log 已离开 DRAFTING：内存残留的三选一不再吊着悬浮层
    assert_eq!(
        overlay_scene_flags(Some("DRAFT"), true, Some("ACTIVE_DRAFT_DECK")),
        (false, false)
    );
    // 空串按「未读到」处理
    assert_eq!(
        overlay_scene_flags(Some("DRAFT"), false, Some("")),
        (false, true)
    );
    assert_eq!(
        overlay_scene_flags(Some("GAMEPLAY"), true, Some("DRAFTING")),
        (true, true)
    );
    // 地下竞技场输后重抽（REDRAFTING）也是选秀态，悬浮层照常进竞技场态
    assert_eq!(
        overlay_scene_flags(Some("DRAFT"), true, Some("REDRAFTING")),
        (false, true)
    );
}

#[test]
fn target_bounds_falls_back_when_stale_or_tiny() {
    let fallback = DipRect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    let fresh = HsWindowVM {
        client: DipRect {
            x: 10.0,
            y: 20.0,
            width: 1600.0,
            height: 900.0,
        },
        updated_at: 1000,
        ..HsWindowVM::default()
    };
    assert_eq!(
        overlay_target_bounds(Some(&fresh), &fallback, 1100).width,
        1600.0
    );
    // 过期
    assert_eq!(
        overlay_target_bounds(Some(&fresh), &fallback, 1000 + 15_000).width,
        1920.0
    );
    // 太小
    let tiny = HsWindowVM {
        client: DipRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        updated_at: 1000,
        ..HsWindowVM::default()
    };
    assert_eq!(
        overlay_target_bounds(Some(&tiny), &fallback, 1001).width,
        1920.0
    );
    assert_eq!(overlay_target_bounds(None, &fallback, 1).height, 1040.0);
}

/// 几何缓存按物理外框与跟窗目标比对。旧口径落错的位置（按悬浮层 150% 换算出的
/// (4320,0,2880,1620)）不得被判成「已相等」；设完物理几何后的缓存与目标相等，不再重复下发。
#[test]
fn overlay_geometry_cache_compares_physical_bounds() {
    use super::{overlay_placement_matches, OverlayGeom, OverlayPlacement};
    let target = OverlayPlacement::Physical {
        x: 2880,
        y: 0,
        width: 1920,
        height: 1080,
        scale: 1.0,
    };
    let misplaced = OverlayGeom::from_logical(&rect(2880.0, 0.0, 1920.0, 1080.0), 1.5, true);
    assert!(!overlay_placement_matches(&misplaced, &target));
    let placed = OverlayGeom {
        visible: true,
        scale: 1.5,
        x: 2880,
        y: 0,
        width: 1920,
        height: 1080,
    };
    assert!(overlay_placement_matches(&placed, &target));
    // 回落工作区（逻辑）：按缓存里的缩放换算后比
    let fallback = OverlayPlacement::Logical(rect(0.0, 0.0, 1280.0, 680.0));
    let at_150 = OverlayGeom::from_logical(&rect(0.0, 0.0, 1280.0, 680.0), 1.5, true);
    assert!(overlay_placement_matches(&at_150, &fallback));
    assert!(!overlay_placement_matches(&placed, &fallback));
}

#[test]
fn click_through_hit_test() {
    let rects = [
        OverlayRectVM {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 50.0,
        },
        OverlayRectVM {
            x: 200.0,
            y: 200.0,
            w: 10.0,
            h: 10.0,
        },
    ];
    assert!(!click_through_should_ignore(
        false,
        false,
        &rects,
        Some((5.0, 5.0))
    ));
    assert!(!click_through_should_ignore(
        false,
        false,
        &rects,
        Some((205.0, 205.0))
    ));
    assert!(click_through_should_ignore(
        false,
        false,
        &rects,
        Some((150.0, 5.0))
    ));
    // 右/下边界是开区间
    assert!(click_through_should_ignore(
        false,
        false,
        &rects,
        Some((100.0, 5.0))
    ));
    // 锁定态：命中也忽略
    assert!(click_through_should_ignore(
        true,
        false,
        &rects,
        Some((5.0, 5.0))
    ));
    // 没有矩形 / 读不到光标：保持穿透
    assert!(click_through_should_ignore(
        false,
        false,
        &[],
        Some((5.0, 5.0))
    ));
    assert!(click_through_should_ignore(false, false, &rects, None));
    // 未锁定时 Alt 不改变任何结论（只在锁定态有意义）
    assert!(!click_through_should_ignore(
        false,
        true,
        &rects,
        Some((5.0, 5.0))
    ));
    assert!(click_through_should_ignore(
        false,
        true,
        &rects,
        Some((150.0, 5.0))
    ));
}

/// 「下一套卡组」热键按**牌表指纹**认当前卡组，不按码文本。
///
/// 同一副牌的两种写法（组卡器编码 vs 游戏收藏复制的官方码、多 owner 备牌排序、旧码缺尾 0x00）
/// 文本不同：按文本比较认不出当前是库里第几套，回到第 1 套；渲染层早已按指纹认。
#[test]
fn next_deck_code_matches_by_deck_list_not_text() {
    use base64::Engine as _;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    // 同英雄、同三张单卡，只是卡牌的写入顺序不同
    let repo = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 11, 0, 0, 0]);
    let official = b64(&[0, 1, 1, 1, 7, 3, 11, 10, 9, 0, 0, 0]);
    let other = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 12, 0, 0, 0]);
    assert_ne!(repo, official, "夹具：同牌表、不同写法");
    let decks = vec![repo.clone(), other.clone()];
    assert_eq!(
        next_deck_code(&decks, Some(official.as_str())),
        Some(other.clone()),
        "当前是库里第 1 套的另一种写法：下一套应是第 2 套，而不是回到第 1 套"
    );
    assert_eq!(
        next_deck_code(&decks, Some(repo.as_str())),
        Some(other.clone())
    );
    assert_eq!(
        next_deck_code(&decks, Some(other.as_str())),
        Some(repo.clone())
    );
    assert_eq!(next_deck_code(&decks, Some("not a deck")), Some(repo));
    assert_eq!(next_deck_code(&[], Some(other.as_str())), None);
}

/// 独立面板窗按对局模式分窗显隐——构筑局只出卡组 / 对手两扇，战棋局只出战棋那扇，
/// 选秀期只出竞技场那扇；全屏层不该显示时一扇都不出。
///
/// 旧口径四扇窗与全屏层同一个 `show`：构筑局里战棋 / 竞技场两扇只剩实心底色，无边框、无拖动区，
/// 默认叠在主屏中央压着游戏画面、拖不走也关不掉；战棋局里卡组窗提示「粘贴卡组码」。
#[test]
fn extra_panels_follow_the_game_mode() {
    use super::{extra_panel_should_show, ExtraPanelShowInput};
    let input = |battlegrounds: bool, arena_drafting: bool| ExtraPanelShowInput {
        overlay_show: true,
        battlegrounds,
        arena_drafting,
        trackers_in_background: false,
    };
    let visible = |i: ExtraPanelShowInput| -> Vec<&'static str> {
        EXTRA_PANELS
            .iter()
            .filter(|p| extra_panel_should_show(**p, &i))
            .map(|p| p.label())
            .collect()
    };
    assert_eq!(
        visible(input(false, false)),
        vec!["panel-deck", "panel-opp"],
        "构筑局只出卡组 / 对手两扇"
    );
    assert_eq!(
        visible(input(true, false)),
        vec!["panel-bg"],
        "战棋局只出战棋那扇"
    );
    assert_eq!(
        visible(input(false, true)),
        vec!["panel-arena"],
        "选秀期只出竞技场那扇"
    );
    assert_eq!(
        visible(input(true, true)),
        vec!["panel-arena"],
        "选秀优先：上一局是战棋也不出战棋窗"
    );
    assert!(
        visible(ExtraPanelShowInput {
            overlay_show: false,
            ..input(false, false)
        })
        .is_empty(),
        "全屏层不该显示时一扇都不出"
    );
    assert!(
        visible(ExtraPanelShowInput {
            trackers_in_background: true,
            ..input(false, false)
        })
        .is_empty(),
        "炉石后台时收起卡组与对手独立窗"
    );
    assert_eq!(
        visible(ExtraPanelShowInput {
            trackers_in_background: true,
            ..input(true, false)
        }),
        vec!["panel-bg"],
        "炉石后台只收起构筑追踪器，不影响战棋独立窗"
    );
}

/// 锁定态按住 Alt 的临时交互状态机。
///
/// 一段完整的按键序列（锁定 → 指针在面板上 → 按下 Alt → 前端又报一次 ignore=true →
/// 松开 Alt），逐拍核对期望值与「临时交互态」的进出，外加两条旁路：未锁定时 Alt 无意义、
/// Alt 按住但指针不在面板上不算进入。
#[test]
fn locked_alt_peek_state_machine() {
    use super::{alt_peek_active, overlay_ignore_from_request};
    let rects = [OverlayRectVM {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 100.0,
    }];
    let on_panel = Some((10.0, 10.0));
    let off_panel = Some((500.0, 10.0));

    // 一拍 = (锁定, Alt, 光标) → (期望 ignore, 是否临时交互态)
    let tick = |locked: bool, alt: bool, cursor: Option<(f64, f64)>| {
        let ignore = click_through_should_ignore(locked, alt, &rects, cursor);
        (ignore, alt_peek_active(locked, alt, ignore))
    };
    // 锁定、没按 Alt：恒穿透，不在临时态
    assert_eq!(tick(true, false, on_panel), (true, false));
    // 按下 Alt、指针压在面板上：临时取消穿透，进入临时态
    assert_eq!(tick(true, true, on_panel), (false, true));
    // 临时态期间前端按旧语义又报 ignore=true：不理会，保持当前值（不闪）
    assert!(!overlay_ignore_from_request(true, true, true, false));
    // Alt 仍按着、指针移出面板：恢复穿透，退出临时态
    assert_eq!(tick(true, true, off_panel), (true, false));
    // 松开 Alt：恢复穿透，退出临时态
    assert_eq!(tick(true, false, on_panel), (true, false));
    // 读不到光标（fail-open）：即使按着 Alt 也保持穿透
    assert_eq!(tick(true, true, None), (true, false));
    // 未锁定：Alt 不产生临时态，命中测试照常
    assert_eq!(tick(false, true, on_panel), (false, false));
    assert_eq!(tick(false, false, off_panel), (true, false));

    // 前端请求的三种落法
    assert!(
        !overlay_ignore_from_request(false, false, false, true),
        "未锁定照请求"
    );
    assert!(overlay_ignore_from_request(false, false, true, false));
    assert!(
        overlay_ignore_from_request(true, false, false, false),
        "锁定且不在临时态：恒穿透"
    );
    assert!(
        overlay_ignore_from_request(true, true, true, true),
        "临时态：保持当前值"
    );
}

#[test]
fn visibility_action_only_on_change() {
    assert_eq!(
        window_visibility_action(true, false),
        WindowVisibilityAction::Show
    );
    assert_eq!(
        window_visibility_action(false, true),
        WindowVisibilityAction::Hide
    );
    assert_eq!(
        window_visibility_action(true, true),
        WindowVisibilityAction::None
    );
    assert_eq!(
        window_visibility_action(false, false),
        WindowVisibilityAction::None
    );
}

/// 显示器布局变化探测（轮询比对）。
#[test]
fn display_watch_detects_add_remove_and_scale() {
    let sig = |x: i32, scale: f64| DisplaySig {
        x,
        y: 0,
        width: 1920,
        height: 1080,
        work_x: x,
        work_y: 0,
        work_width: 1920,
        work_height: 1040,
        scale_bits: scale.to_bits(),
    };
    let mut watch = DisplayWatch::default();
    assert!(!watch.observe(vec![sig(0, 1.0)]), "第一次只记基线");
    assert!(!watch.observe(vec![sig(0, 1.0)]));
    assert!(watch.observe(vec![sig(0, 1.0), sig(1920, 1.0)]), "插上副屏");
    assert!(
        !watch.observe(vec![sig(1920, 1.0), sig(0, 1.0)]),
        "顺序无关"
    );
    assert!(!watch.observe(Vec::new()), "读不到不算变化");
    assert!(
        watch.observe(vec![sig(0, 1.0)]),
        "拔掉副屏（空采样没覆盖基线）"
    );
    assert!(watch.observe(vec![sig(0, 1.5)]), "缩放变化");
}

/// `ExitRequested` 的三种去向。
#[test]
fn exit_request_plan_covers_tray_obs_and_restart() {
    let base = ExitRequestInput {
        all_windows_closed: true,
        has_tray: true,
        is_quitting: false,
        obs_running: false,
        obs_settled: false,
        can_prevent: true,
    };
    assert_eq!(exit_request_plan(base), ExitRequestPlan::StayAliveForTray);
    assert_eq!(
        exit_request_plan(ExitRequestInput {
            is_quitting: true,
            ..base
        }),
        ExitRequestPlan::Shutdown,
        "退出中不驻留"
    );
    assert_eq!(
        exit_request_plan(ExitRequestInput {
            has_tray: false,
            ..base
        }),
        ExitRequestPlan::Shutdown,
        "没有托盘：窗口全关就退出"
    );
    assert_eq!(
        exit_request_plan(ExitRequestInput {
            all_windows_closed: false,
            ..base
        }),
        ExitRequestPlan::Shutdown,
        "显式 exit（托盘「退出」）不因托盘驻留"
    );
    let obs = ExitRequestInput {
        all_windows_closed: false,
        obs_running: true,
        ..base
    };
    assert_eq!(exit_request_plan(obs), ExitRequestPlan::SettleObsThenExit);
    assert_eq!(
        exit_request_plan(ExitRequestInput {
            obs_settled: true,
            ..obs
        }),
        ExitRequestPlan::Shutdown,
        "收尾完第二次退出请求直接放行"
    );
    assert_eq!(
        exit_request_plan(ExitRequestInput {
            can_prevent: false,
            ..obs
        }),
        ExitRequestPlan::Shutdown,
        "restart 拦不住"
    );
}

#[test]
fn close_to_tray_requires_tray() {
    assert!(main_window_close_should_hide(false, true, true));
    assert!(
        !main_window_close_should_hide(false, true, false),
        "托盘缺失必须真关"
    );
    assert!(!main_window_close_should_hide(true, true, true));
}

#[test]
fn clipboard_interval_drops_when_hidden_and_hs_gone() {
    assert_eq!(clipboard_poll_interval_ms(true, false), 8000);
    assert_eq!(clipboard_poll_interval_ms(true, true), 2000);
    assert_eq!(clipboard_poll_interval_ms(false, false), 2000);
}

#[test]
fn next_deck_wraps_and_handles_unknown_current() {
    let decks = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    assert_eq!(next_deck_code(&decks, Some("a")).as_deref(), Some("b"));
    assert_eq!(next_deck_code(&decks, Some("c")).as_deref(), Some("a"));
    assert_eq!(next_deck_code(&decks, Some("zz")).as_deref(), Some("a"));
    assert_eq!(next_deck_code(&decks, None).as_deref(), Some("a"));
    assert_eq!(next_deck_code(&decks, Some("")).as_deref(), Some("a"));
    assert_eq!(next_deck_code(&[], Some("a")), None);
}

/// 卡组库里同一牌表存了多份时，「下一套」前进到真正的下一套，不在两份之间原地打转。
///
/// 审阅复现的两组输入：`[a, b, c]` 里 a、b 同牌表不同写法（游戏收藏码 vs 组卡器码），当前 = b——
/// 旧实现单遍按「文本或指纹相同」取首个，在 a 处命中 → 下一套 = b → 导入 b 无变化，永远到不了 c；
/// `[x, x, c]` 两份文本完全相同（连点两次「保存当前卡组」），当前 = x——旧实现在第一份命中 → 下一套 =
/// 第二份 → 同码导入无变化。两组都应得 c。热键（`hotkeys::switch_to_next_deck`）与工具条
///（`deck-lib-next`）都走这一个函数，渲染层不再有自己的一份。
#[test]
fn next_deck_code_skips_copies_of_the_current_deck_list() {
    use base64::Engine as _;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    // a / b：同英雄、同三张单卡，卡牌写入顺序不同（同牌表、不同文本）；c / d：各差一张
    let a = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 11, 0, 0, 0]);
    let b = b64(&[0, 1, 1, 1, 7, 3, 11, 10, 9, 0, 0, 0]);
    let c = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 12, 0, 0, 0]);
    let d = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 13, 0, 0, 0]);
    assert_ne!(a, b, "夹具：同牌表、不同写法");
    assert!(hm_core::deckstring::matches_share_deck_list(
        Some(a.as_str()),
        Some(b.as_str())
    ));
    assert!(!hm_core::deckstring::matches_share_deck_list(
        Some(a.as_str()),
        Some(c.as_str())
    ));

    // ① 同牌表不同写法：当前 = b（库里第 2 份）→ c
    let lib = vec![a.clone(), b.clone(), c.clone()];
    assert_eq!(next_deck_code(&lib, Some(b.as_str())), Some(c.clone()));
    // 当前 = a（第 1 份）同样跳过 b → c；从 c 回绕到 a（同牌表的两份只算一套）
    assert_eq!(next_deck_code(&lib, Some(a.as_str())), Some(c.clone()));
    assert_eq!(next_deck_code(&lib, Some(c.as_str())), Some(a.clone()));

    // ② 同码两份：当前 = x → c
    let x = a.clone();
    let lib = vec![x.clone(), x.clone(), c.clone()];
    assert_eq!(next_deck_code(&lib, Some(x.as_str())), Some(c.clone()));
    // 两份在尾部时回绕跳过：[c, x, x]，当前 = x → c
    let lib = vec![c.clone(), x.clone(), x.clone()];
    assert_eq!(next_deck_code(&lib, Some(x.as_str())), Some(c.clone()));

    // 多套里夹着副本：[a, c, b, d]，当前 = b（a 的另一种写法）→ 下一套 d；当前 = d → 回绕到 a
    let lib = vec![a.clone(), c.clone(), b.clone(), d.clone()];
    assert_eq!(next_deck_code(&lib, Some(b.as_str())), Some(d.clone()));
    assert_eq!(next_deck_code(&lib, Some(d.as_str())), Some(a.clone()));
    assert_eq!(next_deck_code(&lib, Some(c.as_str())), Some(b.clone()));

    // 库里只有当前这一套（或它的几份）：没有可换的，不假装换成功
    assert_eq!(
        next_deck_code(std::slice::from_ref(&a), Some(a.as_str())),
        None
    );
    assert_eq!(
        next_deck_code(&[a.clone(), b.clone()], Some(b.as_str())),
        None
    );
    // 当前不在库里：库里第一套（哪怕库里全是同一牌表的副本）
    assert_eq!(
        next_deck_code(&[a.clone(), b.clone()], Some(c.as_str())),
        Some(a.clone())
    );
}

#[test]
fn panel_metadata_is_stable() {
    assert_eq!(EXTRA_PANELS.len(), 4);
    assert_eq!(ExtraPanel::Bg.label(), "panel-bg");
    assert_eq!(ExtraPanel::Bg.search(), "panel=bg");
    assert_eq!(ExtraPanel::Bg.bounds_setting_key(), "extraWinBgBounds");
    assert_eq!(ExtraPanel::Arena.offset_x(), 340.0);
}

/// 六个热键设置键各自推给悬浮层的 `overlay-hotkey` 载荷，逐字面量断言：动作 kebab-case，只有
/// `toggle-panel` 带小写面板名，其余省略 `panel`。
#[test]
fn hotkey_bindings_cover_six_settings() {
    let wire: Vec<(&str, String)> = OVERLAY_HOTKEY_BINDINGS
        .iter()
        .map(|(key, hotkey)| {
            let json = serde_json::to_string(&hotkey.payload()).expect("序列化");
            (*key, json)
        })
        .collect();
    assert_eq!(
        wire,
        [
            ("hotkeyToggleLock", r#"{"action":"toggle-lock"}"#),
            (
                "hotkeyPanelDeck",
                r#"{"action":"toggle-panel","panel":"deck"}"#
            ),
            (
                "hotkeyPanelOpp",
                r#"{"action":"toggle-panel","panel":"opp"}"#
            ),
            ("hotkeyPanelBg", r#"{"action":"toggle-panel","panel":"bg"}"#),
            (
                "hotkeyPanelArena",
                r#"{"action":"toggle-panel","panel":"arena"}"#
            ),
            ("hotkeyNextDeck", r#"{"action":"next-deck"}"#),
        ]
        .map(|(key, json)| (key, json.to_string()))
    );
}

#[test]
fn rebuild_gate_debounces_then_suppresses() {
    let mut gate = LostWindowRebuildGate::new(400);
    assert_eq!(gate.request(1_000), RebuildDecision::Schedule(400));
    assert_eq!(gate.request(1_010), RebuildDecision::AlreadyPending);
    gate.fire();
    for i in 1..5 {
        assert_eq!(gate.request(1_100 + i), RebuildDecision::Schedule(400));
        gate.fire();
    }
    // 第 6 次在同一时间窗内：拒绝
    assert_eq!(gate.request(1_200), RebuildDecision::Suppressed);
    // 跨过统计窗口后预算重置
    assert_eq!(gate.request(1_000 + 60_001), RebuildDecision::Schedule(400));
    gate.cancel_pending();
    assert!(!gate.pending());
}

/// 闸门真正接进补建路径——首建不吃防抖；丢失后 400 ms 防抖、60 s 内至多 5 次；
/// 同一阵里丢的几个面板合成一次补建；主动销毁 / 用户关闭 / 退出 / 不该显示时写明理由不补建。
#[test]
fn window_recovery_debounces_budgets_and_explains_skips() {
    use super::{
        LostWindow, RecoveryPlan, WindowRecovery, SKIP_NOT_WANTED, SKIP_OWNED, SKIP_QUITTING,
        SKIP_STORM, SKIP_USER,
    };
    let mut r = WindowRecovery::new();
    // 冷启动第一扇悬浮层：立即建
    assert_eq!(
        r.on_lost(LostWindow::Overlay, false, true, 1_000),
        RecoveryPlan::CreateNow
    );
    r.note_created(LostWindow::Overlay);
    // 之后丢了：防抖补建，150 ms 一拍的「该显示却没有窗口」不会每拍建一次
    assert_eq!(
        r.on_lost(LostWindow::Overlay, false, true, 2_000),
        RecoveryPlan::Schedule(400)
    );
    assert_eq!(
        r.on_lost(LostWindow::Overlay, false, true, 2_150),
        RecoveryPlan::AlreadyPending
    );
    r.fire_overlay();
    for i in 1..5 {
        assert_eq!(
            r.on_lost(LostWindow::Overlay, false, true, 2_000 + i * 1_000),
            RecoveryPlan::Schedule(400)
        );
        r.fire_overlay();
    }
    // WebView2 反复崩溃：60 s 内第 6 次拒绝，日志只打一次
    assert_eq!(
        r.on_lost(LostWindow::Overlay, false, true, 9_000),
        RecoveryPlan::Skip(SKIP_STORM)
    );
    assert!(r.should_log_storm());
    assert!(!r.should_log_storm());
    // 跨过统计窗口后预算恢复
    assert_eq!(
        r.on_lost(LostWindow::Overlay, false, true, 2_000 + 60_001),
        RecoveryPlan::Schedule(400)
    );

    // 面板：同一阵里丢的两扇合成一次补建
    let deck = LostWindow::Panel(ExtraPanel::Deck);
    let opp = LostWindow::Panel(ExtraPanel::Opp);
    assert_eq!(
        r.on_lost(deck, false, true, 5_000),
        RecoveryPlan::Schedule(400)
    );
    assert_eq!(
        r.on_lost(opp, false, true, 5_010),
        RecoveryPlan::AlreadyPending
    );
    assert_eq!(r.fire_panels(), vec![ExtraPanel::Deck, ExtraPanel::Opp]);
    assert!(r.fire_panels().is_empty(), "交出去就清空");

    // 不补建的四种理由
    assert_eq!(
        r.on_lost(deck, true, true, 6_000),
        RecoveryPlan::Skip(SKIP_QUITTING)
    );
    assert_eq!(
        r.on_lost(deck, false, false, 6_000),
        RecoveryPlan::Skip(SKIP_NOT_WANTED)
    );
    r.note_owned_close(deck);
    assert_eq!(
        r.on_lost(deck, false, true, 6_000),
        RecoveryPlan::Skip(SKIP_OWNED)
    );
    r.note_created(deck);
    r.note_user_close(opp);
    assert_eq!(
        r.on_lost(opp, false, true, 6_000),
        RecoveryPlan::Skip(SKIP_USER)
    );
    // 重新建出来之后标记清掉，再丢照常补建
    r.note_created(opp);
    assert!(matches!(
        r.on_lost(opp, false, true, 70_000),
        RecoveryPlan::Schedule(_)
    ));
}

#[test]
fn rebuild_is_refused_for_intentional_closes() {
    assert!(lost_window_rebuild_allowed(false, false, false, true));
    assert!(!lost_window_rebuild_allowed(true, false, false, true));
    assert!(!lost_window_rebuild_allowed(false, true, false, true));
    assert!(!lost_window_rebuild_allowed(false, false, true, true));
    assert!(!lost_window_rebuild_allowed(false, false, false, false));
}

/// 伪造 `ProcessFailed` 事件——主窗走 reload（防抖、60 s 内至多 5 次，超限停手且只告警
/// 一次，过了时间窗再恢复），悬浮层 / 面板走销毁重建，退出中与自愈子进程不动；初次未响应先停写状态流。
#[test]
fn render_process_failures_reload_main_rebuild_overlays_and_stop_on_storm() {
    use super::{
        process_failed_kind as k, render_failure_plan, LostWindow, RenderFailurePlan as P,
        RenderProcessFailure, WindowRecovery, SKIP_QUITTING, SKIP_SELF_HEALING,
        SKIP_UNKNOWN_WINDOW,
    };
    let crash = RenderProcessFailure {
        kind: k::RENDER_PROCESS_EXITED,
        reason: Some(3),
        exit_code: Some(-1_073_741_819),
    };
    let mut rec = WindowRecovery::new();
    let plan =
        |label: &str,
         f: &RenderProcessFailure,
         quitting: bool,
         now: i64,
         rec: &mut WindowRecovery| { render_failure_plan(label, f, quitting, rec, now) };
    assert_eq!(
        plan("overlay", &crash, false, 1_000, &mut rec),
        P::Rebuild(LostWindow::Overlay)
    );
    assert_eq!(
        plan("panel-deck", &crash, false, 1_000, &mut rec),
        P::Rebuild(LostWindow::Panel(ExtraPanel::Deck))
    );
    assert_eq!(
        plan("devtools", &crash, false, 1_000, &mut rec),
        P::Skip(SKIP_UNKNOWN_WINDOW)
    );
    // 主窗：第一次排 reload，未到点前再报只算同一次
    assert_eq!(
        plan("main", &crash, false, 1_000, &mut rec),
        P::ReloadMain(400)
    );
    assert_eq!(
        plan("main", &crash, false, 1_100, &mut rec),
        P::AlreadyPending
    );
    rec.fire_main_reload();
    // 60 s 内共 5 次 reload
    for i in 0..4 {
        assert_eq!(
            plan("main", &crash, false, 2_000 + i, &mut rec),
            P::ReloadMain(400),
            "第 {} 次",
            i + 2
        );
        rec.fire_main_reload();
    }
    // 第 6 次：风暴，停手并告警一次
    assert_eq!(
        plan("main", &crash, false, 3_000, &mut rec),
        P::Storm { announce: true }
    );
    assert_eq!(
        plan("main", &crash, false, 3_500, &mut rec),
        P::Storm { announce: false },
        "同一轮风暴只告警一次"
    );
    // 时间窗过去：恢复 reload
    assert_eq!(
        plan("main", &crash, false, 70_000, &mut rec),
        P::ReloadMain(400)
    );
    // 浏览器进程退出（整个环境没了）不走 reload / 补建，见 browser_process_exit_restarts_app_once_with_cooldown
    // 不恢复的几种
    for (kind, why) in [
        (k::GPU_PROCESS_EXITED, SKIP_SELF_HEALING),
        (k::UTILITY_PROCESS_EXITED, SKIP_SELF_HEALING),
        (k::FRAME_RENDER_PROCESS_EXITED, SKIP_SELF_HEALING),
        (-1, SKIP_SELF_HEALING),
    ] {
        let f = RenderProcessFailure { kind, ..crash };
        assert_eq!(
            plan("overlay", &f, false, 80_000, &mut rec),
            P::Skip(why),
            "kind={kind}"
        );
    }
    assert_eq!(
        plan("overlay", &crash, true, 80_000, &mut rec),
        P::Skip(SKIP_QUITTING),
        "退出中不补建"
    );
    // 初次未响应先停写状态流，不占主窗 reload 配额；持续无心跳的后续恢复由宿主计时器发起。
    rec.fire_main_reload(); // 70 s 那次 reload 到点
    let hung = RenderProcessFailure {
        kind: k::RENDER_PROCESS_UNRESPONSIVE,
        reason: Some(1),
        exit_code: None,
    };
    for label in ["main", "overlay", "panel-opp", "panel-deck"] {
        assert_eq!(
            plan(label, &hung, false, 90_000, &mut rec),
            P::StallStream,
            "label={label}"
        );
    }
    assert_eq!(
        plan("devtools", &hung, false, 90_000, &mut rec),
        P::Skip(SKIP_UNKNOWN_WINDOW)
    );
    assert_eq!(
        plan("main", &hung, true, 90_000, &mut rec),
        P::Skip(SKIP_QUITTING),
        "退出中不停写"
    );
    assert_eq!(
        plan("main", &crash, false, 90_000, &mut rec),
        P::ReloadMain(400),
        "未响应没有排 reload"
    );
    assert_eq!(crash.kind_name(), "render-process-exited");
    assert_eq!(crash.reason_name(), "crashed");
    assert_eq!(RenderProcessFailure::default().kind_name(), "unreadable");
}

/// 真机缺陷 #1：浏览器进程退出后环境已失效，reload 必然失败（`0x8007139F`）——不论哪扇窗先报，
/// 都只要求一次整应用重启，其余 webview 的同一事件不重复；不认识的窗口与退出中不动。上一个进程因此重启后
/// 60 s 内又退出 → 不再重启、只告警一次；过了冷却期照常重启。
#[test]
fn browser_process_exit_restarts_app_once_with_cooldown() {
    use super::{
        process_failed_kind as k, render_failure_plan, RenderFailurePlan as P,
        RenderProcessFailure, WindowRecovery, BROWSER_RESTART_COOLDOWN_MS, SKIP_QUITTING,
        SKIP_UNKNOWN_WINDOW,
    };
    let browser = RenderProcessFailure {
        kind: k::BROWSER_PROCESS_EXITED,
        reason: Some(0),
        exit_code: Some(-1),
    };
    let t0 = 1_700_000_000_000;
    let mut rec = WindowRecovery::new();
    assert_eq!(
        render_failure_plan("devtools", &browser, false, &mut rec, t0),
        P::Skip(SKIP_UNKNOWN_WINDOW)
    );
    assert_eq!(
        render_failure_plan("main", &browser, true, &mut rec, t0),
        P::Skip(SKIP_QUITTING)
    );
    // 悬浮层先报也一样：整应用重启一次，主窗 / 面板随后的同一事件不再重复
    assert_eq!(
        render_failure_plan("overlay", &browser, false, &mut rec, t0),
        P::RestartApp
    );
    for label in ["main", "panel-deck", "overlay"] {
        assert_eq!(
            render_failure_plan(label, &browser, false, &mut rec, t0 + 5),
            P::AlreadyPending,
            "label={label}"
        );
    }

    // 重启出来的进程：冷却期内又退出 → 不再重启，告警只一次
    let mut child = WindowRecovery::new();
    child.set_prior_browser_restart(Some(t0));
    let soon = t0 + BROWSER_RESTART_COOLDOWN_MS - 1;
    assert_eq!(
        render_failure_plan("main", &browser, false, &mut child, soon),
        P::Storm { announce: true }
    );
    assert_eq!(
        render_failure_plan("panel-opp", &browser, false, &mut child, soon),
        P::Storm { announce: false }
    );
    // 过了冷却期（或时钟回拨到标记之前）：照常重启
    let mut later = WindowRecovery::new();
    later.set_prior_browser_restart(Some(t0));
    assert_eq!(
        render_failure_plan(
            "main",
            &browser,
            false,
            &mut later,
            t0 + BROWSER_RESTART_COOLDOWN_MS
        ),
        P::RestartApp
    );
    let mut skewed = WindowRecovery::new();
    skewed.set_prior_browser_restart(Some(t0));
    assert_eq!(
        render_failure_plan("main", &browser, false, &mut skewed, t0 - 1),
        P::RestartApp
    );
    // 浏览器进程退出不占主窗 reload 的配额：随后的渲染进程崩溃照常 reload
    let crash = RenderProcessFailure {
        kind: k::RENDER_PROCESS_EXITED,
        ..browser
    };
    assert_eq!(
        render_failure_plan("main", &crash, false, &mut skewed, t0),
        P::ReloadMain(400)
    );
}

/// 战绩没存上的系统通知——主窗看得见不发；看不见时首条照发，之后 10 分钟内不再发，满 10 分钟再发。
#[test]
fn lost_match_notice_is_hidden_only_and_throttled() {
    use super::{lost_match_notice_due, LOST_MATCH_NOTICE_THROTTLE_MS};
    let t0 = 1_700_000_000_000;
    assert!(
        !lost_match_notice_due(true, None, t0),
        "主窗看得见：toast 已提示"
    );
    assert!(lost_match_notice_due(false, None, t0), "本次运行第一条");
    assert!(!lost_match_notice_due(false, Some(t0), t0 + 60_000));
    assert!(!lost_match_notice_due(
        false,
        Some(t0),
        t0 + LOST_MATCH_NOTICE_THROTTLE_MS - 1
    ));
    assert!(lost_match_notice_due(
        false,
        Some(t0),
        t0 + LOST_MATCH_NOTICE_THROTTLE_MS
    ));
    assert!(!lost_match_notice_due(
        true,
        Some(t0),
        t0 + LOST_MATCH_NOTICE_THROTTLE_MS
    ));
}
