// Windows 发布档不挂控制台窗口；debug 档保留，侧车 / tracing 的 stderr 才看得见。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hm_app::run();
}
