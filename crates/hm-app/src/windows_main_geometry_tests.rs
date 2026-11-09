use super::{
    display_fingerprint, main_bounds_value, main_effective_min_inner,
    resolve_main_window_placement, MainPlacement, PhysAnchor, SavedBounds, MAIN_BOUNDS_KEY,
    MAIN_WIN_DEFAULT_HEIGHT, MAIN_WIN_DEFAULT_WIDTH, MAIN_WIN_MIN_DEGENERATE,
    MAIN_WIN_MIN_FLOOR_HEIGHT, MAIN_WIN_MIN_HEIGHT, MAIN_WIN_MIN_WIDTH,
};
use hm_contract::types::DipRect;
use hm_domain::policy::DisplaySig;
use serde_json::{json, Value};

const FRAME: (f64, f64) = (16.0, 39.0);
const SENTINEL: SavedBounds = SavedBounds {
    x: -1.0,
    y: -1.0,
    w: MAIN_WIN_DEFAULT_WIDTH,
    h: MAIN_WIN_DEFAULT_HEIGHT,
};

/// 单屏：物理 `w×h`、底部任务栏 `bar` 物理像素、缩放 `scale`。
fn screen(x: i32, w: u32, h: u32, bar: u32, scale: f64) -> DisplaySig {
    DisplaySig {
        x,
        y: 0,
        width: w,
        height: h,
        work_x: x,
        work_y: 0,
        work_width: w,
        work_height: h - bar,
        scale_bits: scale.to_bits(),
    }
}

fn inner(p: &MainPlacement) -> (f64, f64) {
    match *p {
        MainPlacement::Center { width, height, .. } | MainPlacement::At { width, height, .. } => {
            (width, height)
        }
    }
}

/// 大屏上的有效最小内尺寸：仍是 820×520。
const DESIGN_MIN: (f64, f64) = (MAIN_WIN_MIN_WIDTH, MAIN_WIN_MIN_HEIGHT);

/// 两块小屏：1080p@150%（工作区 1280×688 逻辑）与 1366×768@125%（工作区约 1093×574 逻辑）。
/// 出厂 1000×700 加标题栏都伸出工作区；夹取后外框（内尺寸 + 非客户区）落在工作区内、居中。
/// 1366×768@125% 夹出的内高约 535：旧 minHeight 600 必然伸出屏幕，新下限 520 不挡夹取。
#[test]
fn first_run_is_clamped_into_the_primary_work_area() {
    for d in [
        screen(0, 1920, 1080, 48, 1.5),
        screen(0, 1366, 768, 50, 1.25),
    ] {
        let displays = [d];
        let work = d.monitor_area().work;
        let p = resolve_main_window_placement(SENTINEL, None, None, &displays, &work, FRAME);
        assert!(matches!(p, MainPlacement::Center { .. }), "{p:?}");
        let (w, h) = inner(&p);
        assert!(
            h + FRAME.1 <= work.height + 1e-9,
            "外框高 {} 超出工作区 {}",
            h + FRAME.1,
            work.height
        );
        assert!(w + FRAME.0 <= work.width + 1e-9);
        assert!(h >= MAIN_WIN_MIN_HEIGHT, "内高 {h} 低于下限：下限该再降");
        assert!(w >= MAIN_WIN_MIN_WIDTH);
        assert_eq!(p.min(), DESIGN_MIN, "这两块屏放得下 820×520，下限不让");
    }
    // 大屏不放大：仍是出厂尺寸
    let big = [screen(0, 2560, 1440, 48, 1.0)];
    let p = resolve_main_window_placement(
        SENTINEL,
        None,
        None,
        &big,
        &big[0].monitor_area().work,
        FRAME,
    );
    assert_eq!(inner(&p), (MAIN_WIN_DEFAULT_WIDTH, MAIN_WIN_DEFAULT_HEIGHT));
}

/// 同一显示器布局：按上次的物理左上角复位（副屏也回副屏），伸出工作区的部分夹回来。
#[test]
fn same_layout_restores_and_clamps_saved_geometry() {
    let displays = [
        screen(0, 1920, 1080, 40, 1.0),
        screen(1920, 3840, 2160, 80, 1.5),
    ];
    let sig = display_fingerprint(&displays);
    let primary = displays[0].monitor_area().work;
    // 副屏上一扇 900×600 的窗：物理 (2400, 300)
    let saved = SavedBounds {
        x: 1600.0,
        y: 200.0,
        w: 900.0,
        h: 600.0,
    };
    let anchor = PhysAnchor { x: 2400, y: 300 };
    let p =
        resolve_main_window_placement(saved, Some(anchor), Some(&sig), &displays, &primary, FRAME);
    assert_eq!(
        p,
        MainPlacement::At {
            anchor,
            width: 900.0,
            height: 600.0,
            min: DESIGN_MIN,
        },
        "原样复位到副屏"
    );
    // 主屏底边伸出去的窗：夹回主屏工作区
    let off = SavedBounds {
        x: 200.0,
        y: 900.0,
        w: 1000.0,
        h: 700.0,
    };
    let p = resolve_main_window_placement(
        off,
        Some(PhysAnchor { x: 200, y: 900 }),
        Some(&sig),
        &displays,
        &primary,
        FRAME,
    );
    let MainPlacement::At {
        anchor,
        width,
        height,
        ..
    } = p
    else {
        panic!("同布局应复位：{p:?}");
    };
    assert_eq!((width, height), (1000.0, 700.0));
    assert_eq!(
        anchor,
        PhysAnchor {
            x: 200,
            y: 1040 - 739
        },
        "外框底边贴住工作区"
    );
}

/// 显示器布局变了（拔屏 / 换分辨率 / 改缩放）或读不到显示器：不复位，夹取后居中。
#[test]
fn layout_change_falls_back_to_center() {
    let before = [
        screen(0, 1920, 1080, 40, 1.0),
        screen(1920, 1920, 1080, 40, 1.0),
    ];
    let sig = display_fingerprint(&before);
    let after = [screen(0, 1920, 1080, 40, 1.0)];
    let saved = SavedBounds {
        x: 2000.0,
        y: 100.0,
        w: 900.0,
        h: 600.0,
    };
    let anchor = Some(PhysAnchor { x: 2000, y: 100 });
    let primary = after[0].monitor_area().work;
    let p = resolve_main_window_placement(saved, anchor, Some(&sig), &after, &primary, FRAME);
    assert_eq!(
        p,
        MainPlacement::Center {
            width: 900.0,
            height: 600.0,
            min: DESIGN_MIN,
        }
    );
    let p = resolve_main_window_placement(saved, anchor, Some(&sig), &[], &primary, FRAME);
    assert!(matches!(p, MainPlacement::Center { .. }), "读不到显示器");
    let p = resolve_main_window_placement(saved, anchor, None, &before, &primary, FRAME);
    assert!(
        matches!(p, MainPlacement::Center { .. }),
        "没有指纹（旧形状）"
    );
}

/// 指纹：同布局稳定；缩放 / 分辨率变了就变；只挪任务栏（工作区）不变。
#[test]
fn fingerprint_tracks_monitors_not_work_area() {
    let a = [screen(0, 1920, 1080, 40, 1.0)];
    assert_eq!(display_fingerprint(&a), display_fingerprint(&a));
    assert_eq!(display_fingerprint(&a).len(), 16);
    assert_eq!(
        display_fingerprint(&a),
        display_fingerprint(&[screen(0, 1920, 1080, 0, 1.0)]),
        "任务栏不进指纹"
    );
    assert_ne!(
        display_fingerprint(&a),
        display_fingerprint(&[screen(0, 1920, 1080, 40, 1.25)])
    );
    assert_ne!(
        display_fingerprint(&a),
        display_fingerprint(&[screen(0, 2560, 1440, 40, 1.0)])
    );
    assert_eq!(display_fingerprint(&[]), "");
}

/// 落盘形状过设置净化层（与生产同一条路径）：物理左上角与指纹都留下，坏指纹被丢掉。
#[test]
fn main_bounds_survive_settings_sanitizer() {
    let b = SavedBounds {
        x: 10.0,
        y: 20.0,
        w: 900.0,
        h: 600.0,
    };
    let anchor = PhysAnchor { x: 15, y: 30 };
    let value = main_bounds_value(b, anchor, "00ff00ff00ff00ff");
    let stored = crate::settings::sanitize_settings_patch(&json!({ MAIN_BOUNDS_KEY: value }));
    let stored = stored.get(MAIN_BOUNDS_KEY);
    assert_eq!(SavedBounds::from_value(stored), b);
    assert_eq!(PhysAnchor::from_value(stored), Some(anchor));
    assert_eq!(
        stored.and_then(|v| v.get("sig")).and_then(Value::as_str),
        Some("00ff00ff00ff00ff")
    );
    let bad = crate::settings::sanitize_settings_patch(
        &json!({ MAIN_BOUNDS_KEY: { "x": 1, "y": 2, "w": 3, "h": 4, "sig": "<script>" } }),
    );
    assert!(bad[MAIN_BOUNDS_KEY].get("sig").is_none(), "{bad:?}");
}

/// 外框（内尺寸 + 非客户区）的宽高不超过工作区，内尺寸不低于有效下限 `min`。
fn assert_fits(p: &MainPlacement, work: &DipRect, min: (f64, f64)) {
    let (w, h) = inner(p);
    assert!(
        w + FRAME.0 <= work.width + 1e-9,
        "外框宽 {} 超出工作区 {}：{p:?}",
        w + FRAME.0,
        work.width
    );
    assert!(
        h + FRAME.1 <= work.height + 1e-9,
        "外框高 {} 超出工作区 {}：{p:?}",
        h + FRAME.1,
        work.height
    );
    assert!(
        w >= min.0 && h >= min.1,
        "内尺寸 {w}×{h} 低于有效下限 {min:?}"
    );
}

/// 小屏高 DPI / 竖屏副屏上 820×520 加外框放不进工作区——有效最小内尺寸按工作区往下让，
/// 「最小内尺寸 + 外框」与夹取后的外框都在工作区内、内尺寸不低于带出的 `min`；放得下的屏上 `min` 仍是
/// 820×520。任务栏按 48 逻辑像素（物理 48 × 缩放）。
#[test]
fn effective_min_follows_the_work_area() {
    let cases = [
        // 1366×768@150%：工作区约 910.7×464
        (screen(0, 1366, 768, 72, 1.5), (820.0, 425.0)),
        // 1366×768@200%：工作区 683×336
        (screen(0, 1366, 768, 96, 2.0), (667.0, 297.0)),
        // 竖屏 1080×1920@150%：工作区 720×1232
        (screen(0, 1080, 1920, 72, 1.5), (704.0, MAIN_WIN_MIN_HEIGHT)),
        // 1280×800@100%：工作区 1280×752，放得下
        (screen(0, 1280, 800, 48, 1.0), DESIGN_MIN),
        // 1920×1080@200%：工作区 960×492
        (screen(0, 1920, 1080, 96, 2.0), (MAIN_WIN_MIN_WIDTH, 453.0)),
        // 大屏
        (screen(0, 2560, 1440, 48, 1.0), DESIGN_MIN),
    ];
    for (d, want) in cases {
        let work = d.monitor_area().work;
        let min = main_effective_min_inner(&work, FRAME);
        assert_eq!(min, want, "{d:?}");
        assert!(
            min.0 + FRAME.0 <= work.width && min.1 + FRAME.1 <= work.height,
            "最小外框伸出工作区（系统会把窗顶出去）：{d:?}"
        );
        assert!(min.0 <= MAIN_WIN_MIN_WIDTH && min.1 <= MAIN_WIN_MIN_HEIGHT);
        for saved in [
            SENTINEL,
            SavedBounds {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 200.0,
            },
        ] {
            let p = resolve_main_window_placement(saved, None, None, &[d], &work, FRAME);
            assert_eq!(p.min(), min, "带出的下限就是该屏的有效下限：{d:?}");
            assert_fits(&p, &work, min);
        }
    }
}

/// 复位到竖屏副屏时按**副屏**的工作区算下限（不按主屏），外框夹进副屏工作区。
#[test]
fn restore_onto_a_portrait_secondary_uses_that_screens_min() {
    let displays = [
        screen(0, 2560, 1440, 48, 1.0),
        screen(2560, 1080, 1920, 72, 1.5),
    ];
    let sig = display_fingerprint(&displays);
    let primary = displays[0].monitor_area().work;
    let saved = SavedBounds {
        x: 1733.0,
        y: 66.0,
        w: MAIN_WIN_DEFAULT_WIDTH,
        h: MAIN_WIN_DEFAULT_HEIGHT,
    };
    let p = resolve_main_window_placement(
        saved,
        Some(PhysAnchor { x: 2600, y: 100 }),
        Some(&sig),
        &displays,
        &primary,
        FRAME,
    );
    let MainPlacement::At { anchor, .. } = p else {
        panic!("同布局应复位到竖屏副屏：{p:?}");
    };
    let work = displays[1].monitor_area().work;
    assert_eq!(p.min(), (704.0, MAIN_WIN_MIN_HEIGHT), "按竖屏副屏的工作区");
    assert_fits(&p, &work, p.min());
    let (w, h) = inner(&p);
    let (x, y) = (f64::from(anchor.x) / 1.5, f64::from(anchor.y) / 1.5);
    assert!(x >= work.x - 1e-6 && x + w + FRAME.0 <= work.x + work.width + 1e-6);
    assert!(y >= work.y - 1e-6 && y + h + FRAME.1 <= work.y + work.height + 1e-6);
}

/// 工作区连设计下限 480×280 都放不下时以实际可用客户区为准（外框永不越出工作区）；
/// 小数工作区向下取整；扣掉外框后不足 1 的退化读数给安全的小正值。
#[test]
fn tiny_work_area_caps_min_at_the_available_client_area() {
    let work = DipRect {
        x: 0.0,
        y: 0.0,
        width: 600.0,
        height: 300.0,
    };
    let min = main_effective_min_inner(&work, FRAME);
    assert_eq!(min, (584.0, 261.0));
    assert!(
        min.1 < MAIN_WIN_MIN_FLOOR_HEIGHT,
        "设计下限 280 让位给可用客户区"
    );
    let p = resolve_main_window_placement(SENTINEL, None, None, &[], &work, FRAME);
    assert_eq!(p.min(), min);
    assert_fits(&p, &work, min);

    let odd = DipRect {
        width: 700.7,
        height: 400.4,
        ..work
    };
    assert_eq!(main_effective_min_inner(&odd, FRAME), (684.0, 361.0));

    let tiny = DipRect {
        width: 10.0,
        height: 20.0,
        ..work
    };
    assert_eq!(
        main_effective_min_inner(&tiny, FRAME),
        (MAIN_WIN_MIN_DEGENERATE, MAIN_WIN_MIN_DEGENERATE)
    );
    let nan = DipRect {
        width: f64::NAN,
        ..work
    };
    assert_eq!(
        main_effective_min_inner(&nan, FRAME),
        (MAIN_WIN_MIN_DEGENERATE, 261.0)
    );
}

/// 常量与 `tauri.conf.json` 的主窗声明一致（出厂尺寸与下限只在两处写）。
#[test]
fn main_window_constants_match_tauri_conf() {
    let conf: Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
    let w = &conf["app"]["windows"][0];
    assert_eq!(w["label"], "main");
    assert_eq!(w["width"].as_f64(), Some(MAIN_WIN_DEFAULT_WIDTH));
    assert_eq!(w["height"].as_f64(), Some(MAIN_WIN_DEFAULT_HEIGHT));
    assert_eq!(w["minWidth"].as_f64(), Some(MAIN_WIN_MIN_WIDTH));
    assert_eq!(w["minHeight"].as_f64(), Some(MAIN_WIN_MIN_HEIGHT));
}
