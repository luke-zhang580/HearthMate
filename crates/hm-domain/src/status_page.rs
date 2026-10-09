//! 状态页整页的宿主 VM（`StatusVM.page`）：每行文案 / 色档 / 显隐 / 修复动作、结论条、会话条。
//!
//! 将从 hm-app `src/status_page.rs` 整文件 `git mv` 过来（W3 / P3-1）：`from_settings(&SettingsStore)` 改为泛型
//! `S: SettingsView`（trait 定义在本 crate，hm-app 为 `SettingsStore` 实现）；`hm_data::rank_label` 先下沉 hm-core。
