// 全部应用命令名（snake_case）——**唯一一份清单**（AR-13）。
//
// 这个文件不是模块：`build.rs`（ACL 清单 `AppManifest::commands`）与 `ipc/mod.rs`
// 各自 `include!` 它，两边因此不可能漂移。加一条命令只改这里 + `IPC_CHANNEL_POLICY`
// （`ipc::tests::command_list_matches_policy` 锁死两者顺序 / 内容一致）。
//
// 写成常量而不是从 `IPC_CHANNEL_POLICY` 算：`AppManifest::commands` 要
// `&'static [&'static str]`，而 `String` 算不出 `'static`；build 脚本也拿不到库里的表。
// 这里只能用普通注释：`include!` 进来的是条目，内层文档注释（`//!`）会编译失败。

/// 全部应用命令名（snake_case），顺序照抄 `archive/electron-ts:src/main/ipcSchema.ts` 的
/// `IPC_CHANNEL_POLICY`。
pub const IPC_COMMANDS: [&str; 75] = [
    "get_state",
    "renderer_ready",
    "set_lang",
    "set_setting",
    "import_deck",
    "clear_deck",
    "import_opp_deck",
    "clear_opp_deck",
    "refresh_cards",
    "get_match_page",
    "get_match_detail",
    "get_match_summary",
    "get_archive_summary",
    "get_arena_runs",
    "set_arena_mode",
    "set_match_note",
    "deck_lib_list",
    "analyze_deck",
    "deck_lib_save",
    "deck_lib_update",
    "deck_lib_delete",
    "deck_lib_save_current",
    "overlay_set_ignore",
    "open_logs_dir",
    "open_backups_dir",
    "recheck_log_config",
    "get_card_details",
    "toggle_secret",
    "get_http_overlay_url",
    "rotate_http_overlay_token",
    "export_matches_csv",
    "backup_data",
    "export_diagnostics",
    "restore_data",
    "clear_matches",
    "save_share_image",
    "encode_deck",
    "decode_deck",
    "import_opp_from_match",
    "export_match_replay",
    "search_cards",
    "hero_dbf_for_class",
    "get_deck_stats",
    "get_deck_stats_batch",
    "skin_evaluate_draft",
    "skin_pick_image",
    "skin_remove_image",
    "skin_export",
    "skin_import",
    "skin_preset_list",
    "skin_preset_save",
    "skin_preset_rename",
    "skin_preset_delete",
    "skin_preset_select",
    "focus_main",
    "overlay_hint_shown",
    "overlay_notify",
    "renderer_log",
    "pick_hs_install_dir",
    "get_about_info",
    "open_app_dir",
    // WP-4A（PR-02 / PR-01）
    "get_archetype_matrix",
    "refresh_archetypes",
    // WP-4E / F1-10：战绩回放（本机片段重放）与环境卡组（云统计开关下）
    "get_match_replay",
    "get_meta_decks",
    // IR2-C-06：「下一套卡组」唯一实现（热键与悬浮层工具条共用）
    "deck_lib_next",
    // WASM 批 0 ②（w0-channel）：状态流改走每窗 Channel 的订阅命令
    "subscribe_state_stream",
    // WASM 批 2（w2-host-status，M-02）：普通 / 专家模式的宿主原子写
    "set_ui_mode",
    // WASM 批 3（w3-host-counters，M-08 ③）：「恢复上一个 / 恢复上次设置」的宿主原子写
    "restore_prev_settings",
    // WASM 批 3（w3-host-schema，M-08）：设置页宿主元数据（行 / 控件 / 依赖规则 / 普通模式排布）
    "get_settings_ui_schema",
    // WASM 批 5（w5-host-bg，O-05）：战棋随从 / 种族置顶与「记住置顶」的宿主写入（本局置顶在宿主内存）
    "bg_pin",
    // r15 外部审阅 U6：Twitch Device Code 授权（连接 / 查进度 / 打开授权页 / 取消 / 断开），只限主窗
    "twitch_auth",
    // 审阅 A08（r16 缓解）：状态流的消费者确认（累计已应用条数 + 心跳），宿主据此限在途、停写与整份重发
    "state_stream_ack",
    // 用户 2026-10-11 裁定：备份占用上限——查占用与包清单、删用户勾选的备份包（超限弹窗用），只限主窗
    "get_backup_usage",
    "delete_backups",
];
