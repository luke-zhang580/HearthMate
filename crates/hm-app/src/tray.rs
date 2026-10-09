//! 托盘与托盘图标（`mainShell.ts` 的托盘段 + `trayIcon.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `mainShell.createTray` / `destroyTray` / `syncTray` | [`create_tray`] / [`destroy_tray`] / [`sync_tray`] |
//! | `mainShell.syncTrayMenu`（四项菜单） | [`sync_tray_menu`] |
//! | `trayIcon.drawTrayIconBitmap` | [`draw_tray_icon_bitmap`] |
//! | `trayIcon.encodePng` / `trayIconDataUrl` | **不需要**：Tauri 的 [`tauri::image::Image`] 直接吃 RGBA，省掉 PNG 编码 |
//!
//! 图形与 `src/renderer/icons.svg` 的 `i-deck` 同一语义：一张带顶部色带的卡牌轮廓，
//! 4× 超采样后降采样，16/32 px 下边缘干净，且随包零资源文件。

use tauri::image::Image;
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager as _};

use crate::blocking::OnBlockingPool;
use crate::context::AppContext;

/// 托盘图标尺寸：Windows 托盘按 DPI 取 16/20/24/32，给 32 让系统自己缩。
pub const TRAY_ICON_SIZE: usize = 32;
/// 托盘实例 id。
pub const TRAY_ID: &str = "hearthmate";

/// 菜单项 id（点击事件按 id 分发）。
const MENU_SHOW: &str = "tray-show";
const MENU_OVERLAY: &str = "tray-overlay";
const MENU_LOCK: &str = "tray-lock";
const MENU_QUIT: &str = "tray-quit";

/// RGBA 颜色。
#[derive(Debug, Clone, Copy)]
struct Rgba {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

/// 深色底板（与 `skinBgColor` 默认值同色系），保证浅色任务栏上也看得见。
const TRAY_BG: Rgba = Rgba {
    r: 21,
    g: 21,
    b: 23,
    a: 255,
};
/// 卡面。
const TRAY_CARD: Rgba = Rgba {
    r: 232,
    g: 232,
    b: 236,
    a: 255,
};
/// 顶部色带（琥珀，取自应用强调色）。
const TRAY_BAND: Rgba = Rgba {
    r: 214,
    g: 158,
    b: 46,
    a: 255,
};

const TRAY_SUPERSAMPLE: usize = 4;

/// 超采样画布：先在 `scale` 倍分辨率上画硬边，再降采样出抗锯齿。
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Canvas {
            width,
            height,
            pixels: vec![0; width * height * 4],
        }
    }

    /// 圆角矩形（坐标为像素，半径 0 即直角）；越界部分自动裁掉。
    fn fill_round_rect(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64, color: Rgba) {
        let radius = r.clamp(0.0, (w.min(h)) / 2.0);
        let y0 = y.floor().max(0.0) as usize;
        let y1 = ((y + h).ceil().max(0.0) as usize).min(self.height);
        let x0 = x.floor().max(0.0) as usize;
        let x1 = ((x + w).ceil().max(0.0) as usize).min(self.width);
        for py in y0..y1 {
            for px in x0..x1 {
                let cx = px as f64 + 0.5;
                let cy = py as f64 + 0.5;
                if cx < x || cx > x + w || cy < y || cy > y + h {
                    continue;
                }
                if radius > 0.0 && !inside_round_rect(cx, cy, x, y, w, h, radius) {
                    continue;
                }
                let i = (py * self.width + px) * 4;
                self.pixels[i] = color.r;
                self.pixels[i + 1] = color.g;
                self.pixels[i + 2] = color.b;
                self.pixels[i + 3] = color.a;
            }
        }
    }
}

fn inside_round_rect(cx: f64, cy: f64, x: f64, y: f64, w: f64, h: f64, r: f64) -> bool {
    let nx = cx.clamp(x + r, x + w - r);
    let ny = cy.clamp(y + r, y + h - r);
    let dx = cx - nx;
    let dy = cy - ny;
    dx.mul_add(dx, dy * dy) <= r * r
}

/// `scale` 倍画布 → 目标尺寸（盒式降采样，等价 `scale²` 次超采样）。
fn downsample(src: &Canvas, size: usize, scale: usize) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    let n = (scale * scale) as f64;
    for y in 0..size {
        for x in 0..size {
            let (mut r, mut g, mut b, mut a) = (0f64, 0f64, 0f64, 0f64);
            for sy in 0..scale {
                for sx in 0..scale {
                    let i = ((y * scale + sy) * src.width + (x * scale + sx)) * 4;
                    let alpha = f64::from(src.pixels[i + 3]);
                    // 预乘后再平均，否则透明像素的黑色会把边缘拖脏
                    r += f64::from(src.pixels[i]) * alpha;
                    g += f64::from(src.pixels[i + 1]) * alpha;
                    b += f64::from(src.pixels[i + 2]) * alpha;
                    a += alpha;
                }
            }
            let o = (y * size + x) * 4;
            let de = |v: f64| if a > 0.0 { (v / a).round() as u8 } else { 0 };
            out[o] = de(r);
            out[o + 1] = de(g);
            out[o + 2] = de(b);
            out[o + 3] = (a / n).round() as u8;
        }
    }
    out
}

/// 画一张 `size × size` 的托盘图标位图（RGBA，TS `drawTrayIconBitmap`）。
#[must_use]
pub fn draw_tray_icon_bitmap(size: usize, scale: usize) -> Vec<u8> {
    let s = size * scale;
    let mut c = Canvas::new(s, s);
    let u = s as f64 / 16.0; // 以 16 格为设计栅格
                             // 底板：圆角方块，四周留 0.5 格透明边，避免贴着任务栏边缘
    c.fill_round_rect(0.5 * u, 0.5 * u, 15.0 * u, 15.0 * u, 3.5 * u, TRAY_BG);
    // 卡面
    c.fill_round_rect(4.0 * u, 3.0 * u, 8.0 * u, 10.0 * u, 1.5 * u, TRAY_CARD);
    // 顶部色带（卡牌费用条）
    c.fill_round_rect(4.0 * u, 3.0 * u, 8.0 * u, 3.0 * u, 1.5 * u, TRAY_BAND);
    c.fill_round_rect(4.0 * u, 4.5 * u, 8.0 * u, 1.5 * u, 0.0, TRAY_BAND);
    // 卡面上的两条文本线，16 px 下也还看得出是「牌」
    c.fill_round_rect(5.5 * u, 7.5 * u, 5.0 * u, 1.0 * u, 0.5 * u, TRAY_BG);
    c.fill_round_rect(5.5 * u, 9.5 * u, 3.5 * u, 1.0 * u, 0.5 * u, TRAY_BG);
    downsample(&c, size, scale)
}

/// 托盘图标（Tauri 的 `Image` 直接吃 RGBA，不必编码成 PNG）。
#[must_use]
pub fn tray_icon_image() -> Image<'static> {
    let rgba = draw_tray_icon_bitmap(TRAY_ICON_SIZE, TRAY_SUPERSAMPLE);
    let side = u32::try_from(TRAY_ICON_SIZE).unwrap_or(32);
    Image::new_owned(rgba, side, side)
}

/// 建托盘（TS `createTray`）。已存在时是空操作。
///
/// # Errors
///
/// 没有状态栏宿主的桌面环境会让托盘建不出来。**这不是致命错误**：降级为「没有托盘」，
/// 关窗照常退出（[`crate::policy::main_window_close_should_hide`] 的 `tray_present` 前提）。
pub fn create_tray(app: &AppHandle) -> Result<(), String> {
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(tray_icon_image())
        .tooltip("HearthMate")
        .on_tray_icon_event(move |_tray: &TrayIcon, event| {
            crate::supervise::guard_main("托盘图标事件", || {
                // 双击托盘 = 显示主窗口（与 Electron 的 'double-click' 同）
                if let TrayIconEvent::DoubleClick { .. } = event {
                    crate::windows::show_main_window(&handle);
                }
            });
        })
        .build(app)
        .map_err(|e| e.to_string())?;
    let _ = tray;
    if let Some(ctx) = app.try_state::<AppContext>() {
        ctx.with(|c| c.tray_present = true);
    }
    sync_tray_menu(app);
    Ok(())
}

/// 拆托盘（TS `destroyTray`）。
pub fn destroy_tray(app: &AppHandle) {
    if app.remove_tray_by_id(TRAY_ID).is_some() {
        if let Some(ctx) = app.try_state::<AppContext>() {
            ctx.with(|c| c.tray_present = false);
        }
    }
}

/// 托盘菜单：显示主窗口 / 悬浮层开关 / 锁定穿透 / 退出（TS `syncTrayMenu`）。
///
/// 两个勾选项要跟设置走，所以每次相关设置变化都要**整表重建**（菜单是不可变模板）。
pub fn sync_tray_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let (show, overlay, lock, quit, overlay_on, locked) = ctx.with(|c| {
        (
            c.i18n.t("tray.show", "显示主窗口").to_string(),
            c.i18n.t("tray.overlay", "悬浮层").to_string(),
            c.i18n
                .t("tray.lockClickThrough", "锁定鼠标穿透")
                .to_string(),
            c.i18n.t("tray.quit", "退出").to_string(),
            c.settings.flag("overlayEnabled"),
            c.settings.click_through_locked(),
        )
    });
    let build = || -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
        let show_item = MenuItemBuilder::with_id(MENU_SHOW, show).build(app)?;
        let overlay_item = CheckMenuItemBuilder::with_id(MENU_OVERLAY, overlay)
            .checked(overlay_on)
            .build(app)?;
        let lock_item = CheckMenuItemBuilder::with_id(MENU_LOCK, lock)
            .checked(locked)
            .build(app)?;
        let quit_item = MenuItemBuilder::with_id(MENU_QUIT, quit).build(app)?;
        MenuBuilder::new(app)
            .item(&show_item)
            .item(&PredefinedMenuItem::separator(app)?)
            .item(&overlay_item)
            .item(&lock_item)
            .item(&PredefinedMenuItem::separator(app)?)
            .item(&quit_item)
            .build()
    };
    match build() {
        Ok(menu) => {
            if let Err(e) = tray.set_menu(Some(menu)) {
                tracing::warn!("[tray] 菜单下发失败：{e}");
            }
        }
        Err(e) => tracing::warn!("[tray] 菜单构建失败：{e}"),
    }
}

/// 托盘菜单点击分发（在 `app::run` 里挂到 `on_menu_event`，外层经 `guard_main` 兜 panic）。
///
/// 这里在事件循环主线程上（IR2-J-11）：两个开关要写 settings.json（有待同步密钥时还写凭据管理器）、
/// 取 `settings_io` 落盘闸，只投递到阻塞池（[`off_main`]）；主线程上等锁 / 等盘期间所有窗口都停摆。
pub fn on_menu_event(app: &AppHandle, id: &str) {
    match id {
        MENU_SHOW => crate::windows::show_main_window(app),
        MENU_OVERLAY => off_main(app, toggle_overlay_enabled),
        MENU_LOCK => off_main(app, toggle_click_through_lock),
        MENU_QUIT => {
            if let Some(ctx) = app.try_state::<AppContext>() {
                ctx.with(|c| c.is_quitting = true);
            }
            // 清理交给 ExitRequested（app::on_exit_requested）：OBS 在录时先等它收尾（CR-52）
            app.exit(0);
        }
        _ => {}
    }
}

/// 把托盘动作挪出事件循环主线程（IR2-J-11）：读改写与落盘在阻塞池里，panic 只废掉这一次动作。
/// 两个开关要 [`OnBlockingPool`] 作入参，主线程上直接调编译不过。
fn off_main(app: &AppHandle, action: fn(&AppHandle, OnBlockingPool)) {
    let handle = app.clone();
    crate::blocking::spawn(move |pool| action(&handle, pool));
}

/// 托盘的两个勾选开关（托盘项与热键共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayToggle {
    /// 悬浮层总开关（`overlayEnabled`）。
    Overlay,
    /// 锁定鼠标穿透（`clickThroughLocked`，O5）。
    ClickThroughLock,
}

impl TrayToggle {
    const fn setting_key(self) -> &'static str {
        match self {
            TrayToggle::Overlay => "overlayEnabled",
            TrayToggle::ClickThroughLock => "clickThroughLocked",
        }
    }

    const fn failure_text(self) -> &'static str {
        match self {
            TrayToggle::Overlay => "切换悬浮层失败",
            TrayToggle::ClickThroughLock => "切换锁定失败",
        }
    }
}

/// 托盘开关一次翻转的执行面（A10：替掉钉两个开关 `Err` 分支的源码锁）。生产接 [`TauriTrayToggle`]，
/// 测试接记录型替身（可注入写设置失败）。
pub(crate) trait TrayToggleEffects {
    /// 读、取反、改内存一次持锁（A2-10，[`AppContext::toggle_setting_flag`]）。`Ok(None)` = 此刻已有
    /// 更晚到达的写生效，不切换；`Err` = 设置落盘失败（内存已回滚）。
    fn toggle_flag(&self, key: &str) -> Result<Option<bool>, crate::settings::SettingsError>;
    /// 锁定开关翻转后立即把穿透态下发到悬浮层。
    fn apply_click_through(&self, locked: bool);
    /// 按实际设置重建托盘菜单（[`sync_tray_menu`]）。
    fn sync_menu(&self);
    /// 广播一帧。
    fn broadcast(&self);
}

/// 托盘开关的可测主体。写设置失败时也重建菜单（U9）：勾选项点下去时系统已自行翻转勾选态，
/// 设置没写成（内存已回滚）就按实际值扳回来。
pub(crate) fn tray_toggle_steps(toggle: TrayToggle, fx: &impl TrayToggleEffects) {
    let on = match fx.toggle_flag(toggle.setting_key()) {
        Ok(Some(on)) => on,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!("[tray] {}：{e}", toggle.failure_text());
            fx.sync_menu();
            return;
        }
    };
    if toggle == TrayToggle::ClickThroughLock {
        fx.apply_click_through(on);
    }
    fx.sync_menu();
    fx.broadcast();
}

/// 生产的 [`TrayToggleEffects`]（阻塞池线程上）。
struct TauriTrayToggle<'a> {
    app: &'a AppHandle,
    ctx: &'a AppContext,
}

impl TrayToggleEffects for TauriTrayToggle<'_> {
    fn toggle_flag(&self, key: &str) -> Result<Option<bool>, crate::settings::SettingsError> {
        self.ctx.toggle_setting_flag(key)
    }

    fn apply_click_through(&self, locked: bool) {
        // 与 set-setting 同口径：先把 ignoring 置成与目标相反，apply 才会真的下发
        self.ctx.with(|c| {
            c.overlay_ignoring = crate::policy::overlay_ignoring_force_refresh_seed(locked);
        });
        crate::overlay::apply_overlay_ignore(self.app, true);
    }

    fn sync_menu(&self) {
        sync_tray_menu(self.app);
    }

    fn broadcast(&self) {
        crate::app::broadcast(self.app);
    }
}

/// 悬浮层总开关（托盘项与热键 `hotkeyToggleOverlay` 共用；两处都在阻塞池里调，IR2-J-11）。
///
/// 读、取反、改内存是一次持锁（A2-10，[`AppContext::toggle_setting_flag`]；写盘在 `Ctx` 锁外，C1-06）：旧实现读与写分两次进 `Ctx`，
/// 中间插进一条同键的 `set-setting` 就会被这里的旧值取反覆盖。主线程上**不取** `settings_serial`。
pub fn toggle_overlay_enabled(app: &AppHandle, _pool: OnBlockingPool) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    tray_toggle_steps(
        TrayToggle::Overlay,
        &TauriTrayToggle {
            app,
            ctx: ctx.inner(),
        },
    );
}

/// 锁定 / 解锁鼠标穿透（O5）：**权威动作在主进程**，改设置后立即应用到悬浮层。
///
/// 读改写同 [`toggle_overlay_enabled`]（A2-10）。
pub fn toggle_click_through_lock(app: &AppHandle, _pool: OnBlockingPool) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    tray_toggle_steps(
        TrayToggle::ClickThroughLock,
        &TauriTrayToggle {
            app,
            ctx: ctx.inner(),
        },
    );
}

/// 按 `trayResident` 建 / 拆托盘（TS `syncTray`；r15 U3 起与「关窗最小化」`minimizeToTray` 分开，
/// 后者只管关窗行为，依赖常驻托盘）。
///
/// # Errors
///
/// 托盘建不出来时返回错误串；调用方已降级（`tray_present` 保持 false）。
pub fn sync_tray(app: &AppHandle) -> Result<(), String> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    if ctx.with(|c| c.settings.flag("trayResident")) {
        let r = create_tray(app);
        if r.is_err() {
            // 没有托盘宿主：关窗照常退出，不做成「窗口没了、托盘也没有」的僵尸进程（M-02）
            ctx.with(|c| c.tray_present = false);
        } else {
            sync_tray_menu(app);
        }
        return r;
    }
    destroy_tray(app);
    let smoke = ctx.smoke();
    if let Some(w) = crate::windows::main_window(app) {
        let visible = w.is_visible().unwrap_or(false);
        if crate::policy::tray_disabled_should_reveal_main(true, visible, smoke) {
            let _ = w.show();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{
        draw_tray_icon_bitmap, tray_toggle_steps, TrayToggle, TRAY_BAND, TRAY_BG, TRAY_CARD,
        TRAY_ICON_SIZE,
    };

    /// 记录型 [`super::TrayToggleEffects`]：`result` 是注入的写设置结论。
    struct ToggleRecorder {
        result: Result<Option<bool>, String>,
        steps: RefCell<Vec<String>>,
    }

    impl ToggleRecorder {
        fn new(result: Result<Option<bool>, String>) -> Self {
            ToggleRecorder {
                result,
                steps: RefCell::new(Vec::new()),
            }
        }

        fn run(self, toggle: TrayToggle) -> Vec<String> {
            tray_toggle_steps(toggle, &self);
            self.steps.into_inner()
        }
    }

    impl super::TrayToggleEffects for ToggleRecorder {
        fn toggle_flag(&self, key: &str) -> Result<Option<bool>, crate::settings::SettingsError> {
            self.steps.borrow_mut().push(format!("toggle {key}"));
            self.result
                .clone()
                .map_err(crate::settings::SettingsError::Write)
        }

        fn apply_click_through(&self, locked: bool) {
            self.steps.borrow_mut().push(format!("apply {locked}"));
        }

        fn sync_menu(&self) {
            self.steps.borrow_mut().push("menu".to_string());
        }

        fn broadcast(&self) {
            self.steps.borrow_mut().push("broadcast".to_string());
        }
    }

    /// U9：两个开关写设置失败时也要重建菜单——勾选项点击时系统已自行翻转勾选态，不重建菜单就和
    /// （已回滚的）设置对不上；失败时不下发穿透、不广播。A10：经效果替身注入失败，替掉钉 `Err` 分支的源码锁。
    #[test]
    fn tray_toggle_failures_resync_the_menu() {
        let failed = || Err("磁盘满".to_string());
        assert_eq!(
            ToggleRecorder::new(failed()).run(TrayToggle::Overlay),
            ["toggle overlayEnabled", "menu"]
        );
        assert_eq!(
            ToggleRecorder::new(failed()).run(TrayToggle::ClickThroughLock),
            ["toggle clickThroughLocked", "menu"]
        );
        // 成功：锁定开关先下发穿透再重建菜单、广播；悬浮层开关不碰穿透
        assert_eq!(
            ToggleRecorder::new(Ok(Some(true))).run(TrayToggle::ClickThroughLock),
            [
                "toggle clickThroughLocked",
                "apply true",
                "menu",
                "broadcast"
            ]
        );
        assert_eq!(
            ToggleRecorder::new(Ok(Some(false))).run(TrayToggle::Overlay),
            ["toggle overlayEnabled", "menu", "broadcast"]
        );
        // 更晚到达的写已生效（不切换）：什么也不做
        assert_eq!(
            ToggleRecorder::new(Ok(None)).run(TrayToggle::ClickThroughLock),
            ["toggle clickThroughLocked"]
        );
    }

    #[test]
    fn bitmap_has_expected_size_and_is_not_blank() {
        let px = draw_tray_icon_bitmap(TRAY_ICON_SIZE, 4);
        assert_eq!(px.len(), TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4);
        assert!(px.chunks(4).any(|p| p[3] > 0), "整张透明 = 没画出东西");
        // 角上应当是透明的（圆角 + 0.5 格留白）
        assert_eq!(px[3], 0, "左上角不透明，圆角没生效");
    }

    #[test]
    fn center_pixels_are_card_colored() {
        let size = 32usize;
        let px = draw_tray_icon_bitmap(size, 4);
        let at = |x: usize, y: usize| {
            let i = (y * size + x) * 4;
            (px[i], px[i + 1], px[i + 2], px[i + 3])
        };
        // 卡面下部空白处（设计栅格 8/12 格 → 32 px 下 16/24）。
        // 刻意避开 9.5~10.5 格的第二条文本线——那里本来就是底板色。
        let (r, g, b, a) = at(16, 24);
        assert_eq!(a, 255);
        assert!(
            u32::from(r) + u32::from(g) + u32::from(b) > 500,
            "卡面应当是浅色，实得 ({r},{g},{b})"
        );
        // 顶部色带（3~6 格 → 8 px 附近）应当偏暖
        let (br, _bg, bb, ba) = at(16, 8);
        assert_eq!(ba, 255);
        assert!(br > bb, "色带应当偏暖（R > B），实得 R={br} B={bb}");
    }

    #[test]
    fn small_sizes_still_render() {
        for size in [16usize, 20, 24, 32] {
            let px = draw_tray_icon_bitmap(size, 4);
            assert_eq!(px.len(), size * size * 4);
            assert!(px.chunks(4).any(|p| p[3] > 0), "{size} px 画空了");
        }
    }

    #[test]
    fn palette_is_the_documented_one() {
        assert_eq!((TRAY_BG.r, TRAY_BG.g, TRAY_BG.b), (21, 21, 23));
        assert_eq!((TRAY_CARD.r, TRAY_CARD.g, TRAY_CARD.b), (232, 232, 236));
        assert_eq!((TRAY_BAND.r, TRAY_BAND.g, TRAY_BAND.b), (214, 158, 46));
    }
}
