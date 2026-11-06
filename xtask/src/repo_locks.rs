//! 测试专用（r15-xtask-finish）：从 `src/test/*.test.ts` 迁来的 8 条与 TS 无关的仓库锁。
//!
//! 它们读的是 Rust 源码、`Cargo.toml` 与配置，只是用例当初写在 TS 里；删 `src/test` 之前必须先迁到
//! cargo 这一侧，否则就是静默丢锁（`docs/archive/rust-ts-test-ledger.md` §6.2-1）。逐条对应：
//!
//! | 用例 | 原 TS 用例 |
//! | --- | --- |
//! | `ipc_commands_declared_length_matches_entries` | toolchainConfig「IR2-A-09」（代码那一半；docs 的条数与事件清单不锁） |
//! | `counter_mode_sanitizer_has_a_single_definition` | toolchainConfig「IR2-B-02」 |
//! | `ipc_commands_stay_typed` | toolchainConfig「IR2-A-04」（Rust 那一半；`types.d.ts` 那句随 TS 删） |
//! | `workspace_allow_lints_are_on_and_inherited` | rustLintAttrs「IR-G2-04-r1：工作区开着两条 allow lint」 |
//! | `system_proxy_uses_winhttp` | proxyPacHint「IR2-D-02：宿主真的接了 WinHTTP」 |
//! | `cargo_config_has_no_rustflags` | uiSizeBudget「R12-X1：映射经环境变量传」 |
//! | `bundling_stages_the_frontend` | buildManifest「C3-21」（改锁 `tauri.conf.json` 的 `before*Command`，只认 `cargo xtask` 写法） |
//! | `cross_build_never_accepts_the_sdk_license` | installerHardening「E1-16」（改锁 xtask `cross_win.rs`；JS 版已随 de-npm 删除） |
//!
//! 另有一条新锁 `deny_toml_follows_the_license_policy`（r15 U6）：cargo-deny 的许可证白名单与 cargo-about 的
//! accepted 逐条相同、CI 的 deps-audit 作业对两份 Cargo.lock 都跑。
//!
//! 文件尾部是 A10 守卫（r15 第二轮 G）：`source_text_locks_are_allowlisted` 要求 `crates/`、`xtask/src/locks/`、
//! `xtask/tests/` 里读 `.rs` 源码断言文本的用例都按「用例 + 站点数」登记在 `xtask/source-locks.d/*.allow`、
//! 总量等于同目录 `baseline.txt`（口径见该目录的 README），以及接第一轮 L7 删掉的源码锁的三条 hm-app crate 级
//! lint（常驻计时器不补拍、热键插件调用点、主线程回调经 `guard_main`）。
//!
//! 最末是 WP-2C P0-2 的三条：hm-domain 依赖白名单（`hm_domain_dependencies_stay_on_the_allowlist`）、
//! hm-ui 依赖链里没有 hm-domain（`hm_ui_never_depends_on_hm_domain`）、hm-domain 的 clippy.toml 带齐根目录配置
//! （`hm_domain_clippy_toml_carries_the_root_config`）。只读 Cargo.toml / clippy.toml，不读 `.rs`。
//!
//! 再往后是 BLD-9 的 `test_support_feature_stays_in_dev_dependencies`：`test-support` 特性只在 dev-dependencies
//! 里打开（dead-pub-fns / mod-cycles 把它门控的条目当测试代码的前提）。同样只读 Cargo.toml。
//!
//! 新文件放在 `xtask/src/` 下而不是 `xtask/tests/`：后者是 r15-css-locks 的领地；锁只读仓库文本，不需要集成测试的形态。

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::util;

fn root() -> PathBuf {
    util::repo_root().unwrap()
}

fn read(rel: &str) -> String {
    util::read_text(&root().join(rel)).unwrap()
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

/// `dir` 下全部 `.rs`（相对仓库根、`/` 分隔），跳过 `target` 与点目录（构建产物里的生成源码不算仓库源码）。
fn rust_sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_dir() {
            if name != "target" && !name.starts_with('.') && name != "node_modules" {
                rust_sources(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push((
                util::rel_slash(&root(), &path),
                util::read_text(&path).unwrap(),
            ));
        }
    }
}

/// `IPC_COMMANDS: [&str; N]` 的 N。
fn declared_ipc_commands() -> usize {
    let commands = read("crates/hm-app/src/ipc/commands.rs");
    re(r"IPC_COMMANDS:\s*\[&str;\s*(\d+)\]")
        .captures(&commands)
        .unwrap()[1]
        .parse()
        .unwrap()
}

/// IR2-A-09（代码那一半）：`IPC_COMMANDS` 的声明长度与表里的条目数一致——[`declared_ipc_commands`] 的解析自检，
/// `ipc_commands_stay_typed` 拿它核对扫到的命令数。
#[test]
fn ipc_commands_declared_length_matches_entries() {
    let commands = read("crates/hm-app/src/ipc/commands.rs");
    let declared = declared_ipc_commands();
    let listed = re(r#"(?m)^\s*"[a-z_]+","#)
        .find_iter(&commands[commands.find("IPC_COMMANDS").unwrap()..])
        .count();
    assert_eq!(listed, declared, "IPC_COMMANDS 的声明长度与条目数不一致");
    assert!(declared >= 60, "只数到 {declared} 条命令，解析口径可能坏了");
}

/// IR2-B-02：「生产走 A、单测护副本 B」的副本已删，计数器模式清洗只剩 hm-core 一份（金标对拍的就是生产那份）。
#[test]
fn counter_mode_sanitizer_has_a_single_definition() {
    let mut sources = Vec::new();
    rust_sources(&root().join("crates"), &mut sources);
    assert!(sources.len() >= 150, "只扫到 {} 个 .rs", sources.len());
    let defs = |pattern: &str| -> Vec<String> {
        let r = re(pattern);
        let mut files: Vec<String> = sources
            .iter()
            .filter(|(_, src)| r.is_match(src))
            .map(|(rel, _)| rel.clone())
            .collect();
        files.sort();
        files
    };
    assert_eq!(
        defs(r"\bfn sanitize_counter_modes\b"),
        ["crates/hm-core/src/counters.rs"]
    );
    // C2-12 ② / ③ / ⑤ / ⑥：生产零调用、只被单测调用的副本
    for pattern in [
        r"\bstruct HandEnchantState\b",
        r"\bfn restore_user_data_files\b",
        r"\bfn apply_bacon_subset_tag\b",
        r"\bfn allows_host\b",
    ] {
        assert_eq!(defs(pattern), Vec::<String>::new(), "{pattern} 又出现了");
    }
    // hm-app 的设置净化调 hm-core 那份
    // WP-2C W2：设置净化规则下沉到 hm-domain settings_rules.rs（hm-app settings.rs 只剩 IO 与垫片）
    let settings = read("crates/hm-domain/src/settings_rules.rs");
    assert!(settings.contains("hm_core::counters::sanitize_counter_modes(Some(value))"));
    assert!(
        re(r"SettingKind::CounterModes => counter_modes_setting_value\(value\)")
            .is_match(&settings)
    );
}

/// 已改为具名回包类型的命令（同 TS 版 `TYPED_COMMANDS`）：不许退回 `Result<Value, ()>`（改名 / 删除命令时同步这里）。
const TYPED_COMMANDS: [&str; 75] = [
    "get_archetype_matrix",
    "get_deck_stats",
    "get_deck_stats_batch",
    "refresh_archetypes",
    // IR2-C-06（fix7-matches）：新命令直接回契约类型 IpcResult
    "deck_lib_next",
    // WASM 批 0 ①（w0-typed-a）：ipc/{data,deck,cards,replay}.rs 其余命令
    "analyze_deck",
    "backup_data",
    "clear_deck",
    "clear_matches",
    "clear_opp_deck",
    "decode_deck",
    "deck_lib_delete",
    "deck_lib_list",
    "deck_lib_save",
    "deck_lib_save_current",
    "deck_lib_update",
    "encode_deck",
    "export_diagnostics",
    "export_match_replay",
    "export_matches_csv",
    "get_arena_runs",
    "get_archive_summary",
    "get_card_details",
    "get_match_page",
    "get_match_detail",
    "get_match_replay",
    "get_match_summary",
    "get_meta_decks",
    "hero_dbf_for_class",
    "import_deck",
    "import_opp_deck",
    "import_opp_from_match",
    "refresh_cards",
    "restore_data",
    "save_share_image",
    "search_cards",
    "set_arena_mode",
    "set_match_note",
    "toggle_secret",
    // WASM 批 0 ①（w0-typed-b）：ipc/{core,bridge,renderer_log,shell}.rs 的 26 条
    "get_state",
    "renderer_ready",
    "set_lang",
    "set_setting",
    "focus_main",
    "overlay_hint_shown",
    "overlay_notify",
    "renderer_log",
    "overlay_set_ignore",
    "open_logs_dir",
    "open_backups_dir",
    "recheck_log_config",
    "pick_hs_install_dir",
    "get_about_info",
    "open_app_dir",
    "get_http_overlay_url",
    "rotate_http_overlay_token",
    "skin_evaluate_draft",
    "skin_pick_image",
    "skin_remove_image",
    "skin_export",
    "skin_import",
    "skin_preset_list",
    "skin_preset_save",
    "skin_preset_rename",
    "skin_preset_select",
    "skin_preset_delete",
    // w0-channel（WASM 批 0 ②）
    "subscribe_state_stream",
    // WASM 批 2 / 3 / 5 的新命令直接回契约类型
    "set_ui_mode",
    "restore_prev_settings",
    "get_settings_ui_schema",
    "bg_pin",
    // r15 外部审阅 U6：Twitch Device Code 授权，直接回契约类型 IpcReply<TwitchAuthReply>
    "twitch_auth",
    // 审阅 A08：状态流确认，直接回契约类型 IpcResult
    "state_stream_ack",
    // 用户 2026-10-11 裁定（备份占用上限）：直接回契约类型 IpcReply<BackupUsageReply> / IpcReply<DeleteBackupsReply>
    "get_backup_usage",
    "delete_backups",
];

/// AC-S12（A7 缓解）：hm-ui 源码里 `cmd("…")` / `call("…")` / `cmd_reply("…")` 的字面量通道名
/// （kebab 转 snake 后）都必须在 `IPC_COMMANDS` 里，拼错的通道名在编译期查不出，只会在运行时回 unknown command。
#[test]
fn hm_ui_command_literals_are_registered_ipc_commands() {
    let commands = read("crates/hm-app/src/ipc/commands.rs");
    let table = &commands[commands.find("IPC_COMMANDS").unwrap()..];
    let table = &table[..table.find("];").unwrap()];
    let registered: Vec<String> = re(r#"(?m)^\s*"([a-z_]+)","#)
        .captures_iter(table)
        .map(|c| c[1].to_string())
        .collect();
    assert!(
        registered.len() >= 60,
        "只解析出 {} 条命令",
        registered.len()
    );

    let mut sources = Vec::new();
    rust_sources(&root().join("crates/hm-ui/src"), &mut sources);
    // `bridge::cmd(` / 裸 `call(`；`.call(`（方法）与 `foo::call(` 之外的路径不算
    let literal =
        re(r#"(?:bridge::|[^.\w:])(?:cmd|call|cmd_reply)(?:::<[^>]*>)?\(\s*"([a-z0-9_-]+)""#);
    let (mut seen, mut unknown) = (0usize, Vec::new());
    for (rel, src) in &sources {
        for c in literal.captures_iter(src) {
            seen += 1;
            let name = c[1].replace('-', "_");
            if !registered.contains(&name) {
                unknown.push(format!("{rel}: {}", &c[1]));
            }
        }
    }
    assert!(seen >= 20, "只扫到 {seen} 处命令字面量，解析口径可能坏了");
    assert!(
        unknown.is_empty(),
        "hm-ui 调用了不在 IPC_COMMANDS 里的命令：{unknown:?}"
    );
}

/// IR2-A-04：命令回包类型化棘轮——`Result<Value, ()>` 只减不增，已类型化的命令不回退。
#[test]
fn ipc_commands_stay_typed() {
    let declared = declared_ipc_commands();
    let dir = root().join("crates/hm-app/src/ipc");
    let command = re(r"#\[tauri::command\]\s*pub async fn (\w+)\(([^)]*)\)\s*->\s*([^{]+?)\s*\{");
    let (mut typed, mut untyped) = (Vec::new(), Vec::new());
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort();
    for file in files {
        let src = util::read_text(&file).unwrap();
        for c in command.captures_iter(&src) {
            let ret: String = c[3].chars().filter(|ch| !ch.is_whitespace()).collect();
            if ret == "Result<Value,()>" {
                untyped.push(c[1].to_string());
            } else {
                typed.push(c[1].to_string());
            }
        }
    }
    assert_eq!(
        untyped.len() + typed.len(),
        declared,
        "扫到的命令数与 IPC_COMMANDS 不一致"
    );
    for name in TYPED_COMMANDS {
        assert!(
            typed.iter().any(|t| t == name),
            "{name} 的回包已类型化，不能退回 Result<Value, ()>"
        );
    }
    // 仍返回 `Result<Value, ()>`（手拼 JSON）的命令：WASM 批 0 ① 起全部类型化，上限归零
    assert!(
        untyped.is_empty(),
        "仍返回 Result<Value, ()> 的命令 {} 条，上限 0：新命令请直接用具名回包类型（{untyped:?}）",
        untyped.len()
    );
}

/// `toml` 里某张表（`[header]` 一行到下一个 `[` 开头的行）的非空、非注释行（同原 JS 版 rust-lint-attrs 的
/// `tomlTableLines`；JS 版已随 de-npm 删除）。
fn toml_table_lines<'a>(toml: &'a str, header: &str) -> Vec<&'a str> {
    let lines: Vec<&str> = toml.lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim() == header) else {
        return Vec::new();
    };
    lines[start + 1..]
        .iter()
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .copied()
        .collect()
}

/// `[workspace.lints.clippy]` → lint → 级别（`x = "warn"` 与 `x = { level = "warn", … }` 两种写法）。
fn workspace_clippy_lints(cargo_toml: &str) -> BTreeMap<String, String> {
    let plain = re(r#"^\s*([\w-]+)\s*=\s*"(\w+)""#);
    let table = re(r#"^\s*([\w-]+)\s*=\s*\{[^}]*\blevel\s*=\s*"(\w+)""#);
    toml_table_lines(cargo_toml, "[workspace.lints.clippy]")
        .into_iter()
        .filter_map(|line| plain.captures(line).or_else(|| table.captures(line)))
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect()
}

fn inherits_workspace_lints(crate_toml: &str) -> bool {
    let r = re(r"^\s*workspace\s*=\s*true\b");
    toml_table_lines(crate_toml, "[lints]")
        .iter()
        .any(|l| r.is_match(l))
}

/// IR-G2-04-r1：工作区开着 allow_attributes / allow_attributes_without_reason，成员 crate 全部继承；
/// hm-ui（独立工作区）的 `[workspace.lints.clippy]` 与根逐条相同（它的头注释写着「两边改动要同步」）。
#[test]
fn workspace_allow_lints_are_on_and_inherited() {
    let lints = workspace_clippy_lints(&read("Cargo.toml"));
    // 解析器自检：既有的 unwrap_used = "deny" 必须读得到，否则下面的断言可能是假绿
    assert_eq!(lints.get("unwrap_used").map(String::as_str), Some("deny"));
    for name in ["allow_attributes", "allow_attributes_without_reason"] {
        let level = lints.get(name).map(String::as_str);
        assert!(
            matches!(level, Some("warn" | "deny" | "forbid")),
            "[workspace.lints.clippy] {name} = {level:?}：删掉或改成 allow 会让 #[allow] 回流无人拦"
        );
    }
    let mut crates: Vec<String> = fs::read_dir(root().join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("Cargo.toml").is_file())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    crates.sort();
    assert!(crates.len() >= 5, "crates/ 下只找到 {crates:?}");
    for name in &crates {
        assert!(
            inherits_workspace_lints(&read(&format!("crates/{name}/Cargo.toml"))),
            "crates/{name}/Cargo.toml 缺 [lints] workspace = true"
        );
    }
    // r13-xtask ②：xtask 也是工作区成员，同样继承工作区 lint
    assert!(
        inherits_workspace_lints(&read("xtask/Cargo.toml")),
        "xtask/Cargo.toml 缺 [lints] workspace = true"
    );
    assert_eq!(
        workspace_clippy_lints(&read("crates/hm-ui/Cargo.toml")),
        lints,
        "hm-ui 的 [workspace.lints.clippy] 要与根工作区逐条相同"
    );
    // 解析口径自检：表写法与注释行
    let sample = "[workspace.lints.clippy]\n# 注释 x = \"allow\"\na = \"warn\"\nb = { level = \"deny\", priority = -1 }\n\n[profile.dev]\nc = \"forbid\"\n";
    let parsed = workspace_clippy_lints(sample);
    assert_eq!(
        parsed.into_iter().collect::<Vec<_>>(),
        [
            ("a".to_string(), "warn".to_string()),
            ("b".to_string(), "deny".to_string())
        ]
    );
    assert!(inherits_workspace_lints(
        "[package]\nname = \"x\"\n\n[lints]\nworkspace = true\n"
    ));
    assert!(!inherits_workspace_lints(
        "[lints]\n# workspace = true\n[lints.clippy]\nworkspace = true\n"
    ));
}

/// IR2-D-02：代理「跟随系统」时宿主真的接了 WinHTTP——取数客户端挂逐地址代理回调，签名含「自动检测设置」。
#[test]
fn system_proxy_uses_winhttp() {
    let winhttp = read("crates/hm-app/src/system_proxy/winhttp.rs");
    for api in [
        "WinHttpGetIEProxyConfigForCurrentUser",
        "WinHttpGetProxyForUrl",
        "fAutoLogonIfChallenged = 1",
        "GlobalFree",
    ] {
        assert!(winhttp.contains(api), "winhttp.rs 缺 {api}");
    }
    let stores = read("crates/hm-app/src/stores.rs");
    assert!(
        stores.contains("system_proxy::system_mode_proxy()"),
        "build_http_client_from 未接跟随系统代理"
    );
    assert!(
        stores.contains("|auto={auto}"),
        "系统代理签名缺「自动检测设置」"
    );
    assert!(
        read("crates/hm-app/Cargo.toml").contains("\"Win32_Networking_WinHttp\""),
        "windows-sys 缺 WinHttp 特性"
    );
    assert!(
        read("crates/hm-app/src/diagnostics.rs").contains("\"proxyRoute\""),
        "诊断包缺 proxyRoute 行"
    );
}

/// R12-X1：build-ui 的路径前缀映射经环境变量传，cargo 配置文件里不能有 rustflags（否则会被静默盖掉）。
#[test]
fn cargo_config_has_no_rustflags() {
    let uncommented: String = read(".cargo/config.toml")
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !uncommented.to_ascii_lowercase().contains("rustflags"),
        ".cargo/config.toml 写了 rustflags：build-ui 的映射会把它盖掉"
    );
    assert!(!root().join("crates/hm-ui/.cargo").exists());
}

/// C3-21：出包与开发启动前先出 hm-ui 产物、再装配 dist/tauri（hm-app 不会内嵌过期前端）；装配过期时
/// build.rs 告警。只认 `cargo xtask` 写法（r15-del-ovl-ts 把 `before*Command` 改成 cargo xtask；npm 写法随
/// de-npm 删除）。
#[test]
fn bundling_stages_the_frontend() {
    let conf: serde_json::Value =
        serde_json::from_str(&read("crates/hm-app/tauri.conf.json")).unwrap();
    let build_cmd = conf["build"]["beforeBuildCommand"].as_str().unwrap();
    let dev_cmd = conf["build"]["beforeDevCommand"]["script"]
        .as_str()
        .unwrap();
    let build_ui = re(r"^cargo xtask build-ui\b");
    let stage = re(r"^cargo xtask stage-tauri\b");
    for (which, cmd) in [
        ("beforeBuildCommand", build_cmd),
        ("beforeDevCommand", dev_cmd),
    ] {
        let parts: Vec<&str> = cmd.split("&&").map(str::trim).collect();
        let ui = parts.iter().position(|p| build_ui.is_match(p));
        let st = parts.iter().position(|p| stage.is_match(p));
        assert!(
            matches!((ui, st), (Some(u), Some(s)) if u < s),
            "{which}「{cmd}」要先出 hm-ui 产物、再装配 dist/tauri"
        );
        let dev = parts[ui.unwrap()].contains("--dev");
        assert_eq!(dev, which == "beforeDevCommand", "{which} 的 build-ui 档位");
    }
    let build_rs = read("crates/hm-app/build.rs");
    assert!(build_rs.contains("cargo:rerun-if-changed=../../dist/tauri"));
    assert!(build_rs.contains("fn warn_if_stage_is_stale"));
}

/// E1-16：交叉编译不替开发者接受微软 SDK 许可（只读 `XWIN_ACCEPT_LICENSE`，从不替设），并给出许可链接。
#[test]
fn cross_build_never_accepts_the_sdk_license() {
    const LICENSE_URL: &str = "https://go.microsoft.com/fwlink/?LinkId=2086102";
    let rust = read("xtask/src/tasks/cross_win.rs");
    for setter in [
        r#"\.env\(\s*"XWIN_ACCEPT_LICENSE""#,
        r#"\.envs\([^)]*XWIN_ACCEPT_LICENSE"#,
        r#"set_var\(\s*"XWIN_ACCEPT_LICENSE""#,
    ] {
        assert!(
            !re(setter).is_match(&rust),
            "cross_win.rs 不得替开发者设 XWIN_ACCEPT_LICENSE（{setter}）"
        );
    }
    assert!(rust.contains(LICENSE_URL), "cross_win.rs 要给出许可链接");
}

/// `name = [ "a", "b", … ]` 里的字符串（TOML 数组，可跨行；行内 `#` 注释不含引号）。
fn toml_string_array(toml: &str, name: &str) -> Vec<String> {
    let body = re(&format!(r"(?m)^{name}\s*=\s*\[([^\]]*)\]"))
        .captures(toml)
        .unwrap_or_else(|| panic!("找不到 {name} = [ … ]"))[1]
        .to_string();
    re(r#""([^"]+)""#)
        .captures_iter(&body)
        .map(|c| c[1].to_string())
        .collect()
}

/// r15 U6：cargo-deny 的许可证白名单与 cargo-about 的 accepted 逐条相同（两处一起改），范围限出货平台；
/// 外部审阅 R10 起四项全审（advisories / licenses / bans / sources，后两项只认 crates.io、通配版本红），
/// CI 的 deps-audit 作业对根工作区、hm-ui、hm-browser 三份 lock 各跑一遍，push / PR 到 feat/rust-rewrite 也跑；
/// hm-browser 跑在 linux runner 与本机 Windows 上，用自己的 `crates/hm-browser/deny.toml`：平台范围换成这两个，
/// 其余逐行同根配置；CI 钉死的 cargo-deny 版本与 deny.toml 头注释里的本地安装命令一致（BLD-11）。
#[test]
fn deny_toml_follows_the_license_policy() {
    let deny = read("deny.toml");
    let about = read("scripts/licenses/about.toml");
    let allow = toml_string_array(&deny, "allow");
    assert!(allow.len() >= 10, "{allow:?}");
    assert_eq!(allow, toml_string_array(&about, "accepted"));
    assert_eq!(
        toml_string_array(&deny, "targets"),
        ["x86_64-pc-windows-msvc", "wasm32-unknown-unknown"]
    );
    assert_eq!(
        toml_string_array(&about, "targets"),
        ["x86_64-pc-windows-msvc"],
        "about.toml 的 Windows 目标与 deny.toml 同口径"
    );
    for line in [
        "exclude-dev = true",
        "ignore = true",
        "version = 2",
        "[bans]",
        "wildcards = \"deny\"",
        "[sources]",
        "unknown-registry = \"deny\"",
        "unknown-git = \"deny\"",
    ] {
        assert!(
            deny.lines().any(|l| l.trim() == line),
            "deny.toml 缺 {line}"
        );
    }
    let workflow = read(".github/workflows/windows-verify.yml");
    // 整行比对：命令后面不许再接别的子命令 / 参数（如退回只查 advisories licenses）
    let has_line = |want: &str| workflow.lines().any(|l| l.trim() == want);
    let checks = "advisories licenses bans sources";
    assert!(has_line(&format!(
        "run: cargo deny --locked check {checks}"
    )));
    for (krate, config) in [
        ("hm-ui", "deny.toml"),
        ("hm-browser", "crates/hm-browser/deny.toml"),
    ] {
        assert!(
            has_line(&format!(
                "run: cargo deny --locked --manifest-path crates/{krate}/Cargo.toml --config {config} check {checks}"
            )),
            "deps-audit 缺 {krate}"
        );
    }
    let browser = read("crates/hm-browser/deny.toml");
    assert_eq!(
        toml_string_array(&browser, "targets"),
        ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
    );
    let policy = |toml: &str| -> Vec<String> {
        toml.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("targets ="))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        policy(&browser),
        policy(&deny),
        "crates/hm-browser/deny.toml 除 targets 外要与根 deny.toml 逐行相同（注释不计）"
    );
    // CI 装钉死版本的 cargo-deny；deny.toml 头注释里的本地安装命令与它同一版本（BLD-11）
    let pinned = re(r"tool: cargo-deny@(\d+\.\d+\.\d+)\b")
        .captures(&workflow)
        .expect("deps-audit 要用 tool: cargo-deny@<x.y.z> 钉死版本")[1]
        .to_string();
    let install = format!("cargo install cargo-deny --version {pinned} --locked");
    assert!(
        deny.contains(&install),
        "deny.toml 的本地安装命令要与 CI 同一版本：{install}"
    );
    assert!(workflow.contains("branches: ['feat/rust-rewrite', 'master']"));
}

// ── A10 守卫（r15 第二轮 G）：源码文本锁必须登记白名单 ─────────────────────────────────────────────
//
// 口径（与 `xtask/source-locks.d/README.md` 同步改）：
// - 扫描面：[`SOURCE_LOCK_ROOTS`] 下全部 `.rs`；
// - 只在「代码视图」上找：注释与字符串 / 原始串 / 字符字面量的内容先抹成空格（字节偏移不变）；
// - 读取原语：`read_to_string(`，以及 xtask 的 `read_text(`（`util::read_text`）；
// - 读文件助手：函数体调用了读取原语或别的读文件助手的 `fn`、`let 名 = |…|` 到语句末调用了它们的闭包（逐轮扩到
//   不再变）；父模块文件（同目录的 `mod.rs` / `lib.rs` / `main.rs`，或 `<目录>.rs`）看得见的读文件助手子模块里也算，
//   子模块自己的同名 `fn` 遮住它；
// - 锁站点：`include_str!` / `include_bytes!` 的实参里有以 `.rs` 结尾的字面量；读取原语的实参里有，或它所在的最内层
//   函数体里有 `.rs` / 恰为 `"rs"` 的字面量（路径变量、目录扫描）；读文件助手被以 `.rs` 字面量调用；
// - 归属用例：最内层函数是 `#[test]` / `#[…::test]` / `#[wasm_bindgen_test]` 用例 → 它；内嵌在别的函数里 → 按外层算
//   （同名的内嵌助手不串到兄弟用例）；顶层助手 → 本文件里调用它的函数逐层上溯；不在函数里（模块级
//   `const` / `static`）→ 本文件整词引用该名的函数上溯；上溯经过的顶层助手 / 常量再到子模块（逐层往下）里找调用者
//   （子模块同名的 `fn` / 常量遮住它）；都上溯不到 → 记助手 / 常量自己的名字。
// - 登记（r15b，审阅 @3ca1fbe6 实验 (a)：已登记用例里再加一处读取原来看不出）：白名单按「用例 + 站点数」登记，
//   实测站点数多于登记红、少于登记也红并提示回写；全部条目数与站点数之和恰等于总量基线
//   `xtask/source-locks.d/baseline.txt`，高了红（只降不升）、低了也红（回写），同 min-tests / mod-cycles。

/// 守卫扫描的目录（相对仓库根）：`crates/` 全部，加 xtask 的锁模块与集成测试。
const SOURCE_LOCK_ROOTS: [&str; 3] = ["crates", "xtask/src/locks", "xtask/tests"];
/// 白名单片段目录（相对仓库根）。
const SOURCE_LOCKS_DIR: &str = "xtask/source-locks.d";
/// 总量基线（相对仓库根）：全部白名单条目数与站点数之和，只降不升。
const SOURCE_LOCKS_BASELINE: &str = "xtask/source-locks.d/baseline.txt";

static FN_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\bfn\s+([A-Za-z_]\w*)"));
static TEST_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"#\[\s*(?:\w+::)*(?:test|wasm_bindgen_test)\s*[\](]"));
static INCLUDE_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\binclude_(?:str|bytes)!\s*\("));
/// 读取原语的名字（同 [`READ_PRIMITIVE_RE`]）。
const READ_PRIMITIVES: [&str; 2] = ["read_to_string", "read_text"];
static READ_PRIMITIVE_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(read_to_string|read_text)\s*\("));
static CALL_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\b([A-Za-z_]\w*)\s*\("));
static CLOSURE_LET_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\blet\s+([A-Za-z_]\w*)\s*=\s*(?:move\s*)?\|"));
static MODULE_ITEM_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(?:const|static)\s+([A-Za-z_]\w*)\s*:"));
static ALLOW_KEY_RE: LazyLock<Regex> = LazyLock::new(|| re(r"^[^\s#:/][^\s#:]*\.rs::[^\s#:]+$"));

/// Rust 源文件的「代码视图」：注释、字符串 / 原始串 / 字符字面量的内容逐字节抹成空格（换行保留，字节偏移
/// 与原文一致），正则与括号配对只在 `code` 上做；`lits` 另记全部字符串字面量（内容的字节区间与内容）。
struct CodeView {
    code: String,
    lits: Vec<(usize, usize, String)>,
}

/// 词法里要抹掉的一段：抹 `[from, to)`，`lit` 为真时这段是字符串内容，下一步从 `next` 继续。
struct Lexed {
    from: usize,
    to: usize,
    lit: bool,
    next: usize,
}

fn is_ident_byte(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80
}

fn find_bytes(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// 抹成空格（换行保留）。
fn blank(bytes: &mut [u8]) {
    for c in bytes {
        if *c != b'\n' {
            *c = b' ';
        }
    }
}

/// `//` 行注释与可嵌套的 `/* */` 块注释。
fn lex_comment(b: &[u8], i: usize) -> Option<Lexed> {
    if b[i] != b'/' {
        return None;
    }
    match b.get(i + 1) {
        Some(b'/') => {
            let end = find_bytes(b, i, b"\n").unwrap_or(b.len());
            Some(Lexed {
                from: i,
                to: end,
                lit: false,
                next: end,
            })
        }
        Some(b'*') => {
            let (mut depth, mut j) = (1_u32, i + 2);
            while j < b.len() && depth > 0 {
                if b[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if b[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            Some(Lexed {
                from: i,
                to: j,
                lit: false,
                next: j,
            })
        }
        _ => None,
    }
}

/// 原始串 `r"…"` / `r#"…"#` 及 `br` / `cr` 前缀。
fn lex_raw_string(b: &[u8], i: usize) -> Option<Lexed> {
    if i > 0 && is_ident_byte(b[i - 1]) {
        return None;
    }
    let mut j = match (b[i], b.get(i + 1)) {
        (b'b' | b'c', Some(b'r')) => i + 2,
        (b'r', _) => i + 1,
        _ => return None,
    };
    let hashes_from = j;
    while b.get(j) == Some(&b'#') {
        j += 1;
    }
    if b.get(j) != Some(&b'"') {
        return None;
    }
    let mut close = vec![b'"'];
    close.resize(1 + j - hashes_from, b'#');
    let end = find_bytes(b, j + 1, &close).unwrap_or(b.len());
    Some(Lexed {
        from: j + 1,
        to: end,
        lit: true,
        next: (end + close.len()).min(b.len()),
    })
}

/// 普通 / 字节 / C 字符串（`b` / `c` 前缀不在这里处理，下一字节的 `"` 照常进来）。
fn lex_string(b: &[u8], i: usize) -> Option<Lexed> {
    if b[i] != b'"' {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() && b[j] != b'"' {
        j += if b[j] == b'\\' { 2 } else { 1 };
    }
    let end = j.min(b.len());
    Some(Lexed {
        from: i + 1,
        to: end,
        lit: true,
        next: end + 1,
    })
}

/// 字符 / 字节字面量（`'"'`、`'{'`、`'\''`、`'中'`）；`'a` 生命周期不动，照代码看。
fn lex_char(b: &[u8], i: usize) -> Option<Lexed> {
    if b[i] != b'\'' {
        return None;
    }
    if b.get(i + 1) == Some(&b'\\') {
        let end = find_bytes(b, i + 3, b"'")?;
        return Some(Lexed {
            from: i + 1,
            to: end,
            lit: false,
            next: end + 1,
        });
    }
    let width = match *b.get(i + 1)? {
        0xf0..=0xff => 4,
        0xe0..=0xef => 3,
        0xc0..=0xdf => 2,
        _ => 1,
    };
    let end = i + 1 + width;
    (b.get(end) == Some(&b'\'')).then_some(Lexed {
        from: i + 1,
        to: end,
        lit: false,
        next: end + 1,
    })
}

impl CodeView {
    fn new(src: &str) -> Self {
        let b = src.as_bytes();
        let mut code = b.to_vec();
        let mut lits = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let lexed = lex_comment(b, i)
                .or_else(|| lex_raw_string(b, i))
                .or_else(|| lex_string(b, i))
                .or_else(|| lex_char(b, i));
            let Some(t) = lexed else {
                i += 1;
                continue;
            };
            blank(&mut code[t.from..t.to]);
            if t.lit {
                let text = String::from_utf8_lossy(&b[t.from..t.to]).into_owned();
                lits.push((t.from, t.to, text));
            }
            i = t.next;
        }
        Self {
            code: String::from_utf8(code).expect("代码视图只在字符边界上抹，仍是 UTF-8"),
            lits,
        }
    }

    /// `[from, to]` 里有以 `.rs` 结尾的字符串字面量（`bare_ext` 时恰为 `"rs"` 的也算）。
    fn has_rs_literal(&self, from: usize, to: usize, bare_ext: bool) -> bool {
        self.lits.iter().any(|(start, end, text)| {
            from <= *start && *end <= to && (text.ends_with(".rs") || (bare_ext && text == "rs"))
        })
    }
}

/// `open` 处的开括号到与之配对的闭括号（找不到时为文本末尾）。
fn match_close(b: &[u8], open: usize, opener: u8, closer: u8) -> usize {
    let mut depth = 0_usize;
    for (j, &c) in b.iter().enumerate().skip(open) {
        if c == opener {
            depth += 1;
        } else if c == closer {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return j;
            }
        }
    }
    b.len()
}

/// 从 `from` 起这条语句的末尾：深度 0 的 `;`，或把深度带到负数的闭括号（块的末尾）；都没有时为文本末尾。
fn stmt_end(b: &[u8], from: usize) -> usize {
    let mut depth = 0_i32;
    for (j, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return j;
                }
            }
            b';' if depth == 0 => return j,
            _ => {}
        }
    }
    b.len()
}

/// `pos` 之前紧挨着的记号（标识符，或单个标点）与它的起点。
fn token_before(b: &[u8], pos: usize) -> (usize, &str) {
    let mut end = pos;
    while end > 0 && b[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_ident_byte(b[start - 1]) {
        start -= 1;
    }
    if start == end {
        start = end.saturating_sub(1);
    }
    (
        start,
        std::str::from_utf8(&b[start..end]).unwrap_or_default(),
    )
}

/// `pos` 处的整词是方法 / 字段（`.名`）或定义处（`fn / const / static / let (mut) 名`），不算引用。
fn is_definition_or_member(b: &[u8], pos: usize) -> bool {
    let (start, token) = token_before(b, pos);
    match token {
        "." | "fn" | "const" | "static" | "let" => true,
        "mut" => token_before(b, start).1 == "let",
        _ => false,
    }
}

/// 调用 `(` 的实参区间：(`(` 的位置, 配对 `)` 的位置)。
fn call_args(b: &[u8], open: usize) -> (usize, usize) {
    (open, match_close(b, open, b'(', b')'))
}

fn line_of(code: &str, pos: usize) -> usize {
    code.as_bytes()[..pos]
        .iter()
        .filter(|&&c| c == b'\n')
        .count()
        + 1
}

/// 带函数体的 `fn`：名字、`fn` 关键字的位置、函数体 `{` 与配对 `}` 的位置、是否用例。
struct FnItem {
    name: String,
    at: usize,
    open: usize,
    close: usize,
    is_test: bool,
}

/// 签名之后函数体的 `{`：圆括号 / 方括号深度 0 的第一个 `{`；先遇 `;` 是无体声明。
fn body_open(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0_i32;
    for (j, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'{' if depth == 0 => return Some(j),
            b';' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// 文件里全部带体的 `fn`；用例 = 该 `fn` 到前一个 `{` / `}` / `;` 之间有测试属性（`cfg(test)` 不算）。
fn fn_items(code: &str) -> Vec<FnItem> {
    let b = code.as_bytes();
    FN_RE
        .captures_iter(code)
        .filter_map(|cap| {
            let whole = cap.get(0)?;
            let open = body_open(b, whole.end())?;
            let attrs_from = code[..whole.start()]
                .rfind(['{', '}', ';'])
                .map_or(0, |p| p + 1);
            Some(FnItem {
                name: cap[1].to_string(),
                at: whole.start(),
                open,
                close: match_close(b, open, b'{', b'}'),
                is_test: TEST_ATTR_RE.is_match(&code[attrs_from..whole.start()]),
            })
        })
        .collect()
}

/// 包住 `pos` 的最内层函数（函数体严格包含 `pos`）。
fn enclosing_fn(fns: &[FnItem], pos: usize) -> Option<usize> {
    fns.iter()
        .enumerate()
        .filter(|(_, f)| f.open < pos && pos < f.close)
        .max_by_key(|(_, f)| f.open)
        .map(|(i, _)| i)
}

/// 一个文件的代码视图与函数表，归属上溯用。
struct FileScan<'a> {
    code: &'a str,
    fns: Vec<FnItem>,
}

impl FileScan<'_> {
    /// `idx` 号函数归属的用例：用例 → 它自己；内嵌 → 按外层算；顶层助手 → 调用它的函数上溯（可能为空）。
    fn fn_owners(&self, idx: usize, seen: &mut BTreeSet<String>) -> BTreeSet<String> {
        let f = &self.fns[idx];
        if f.is_test {
            return BTreeSet::from([f.name.clone()]);
        }
        match enclosing_fn(&self.fns, f.at) {
            Some(outer) => self.fn_owners(outer, seen),
            None => self.callers(&f.name, seen),
        }
    }

    /// 本文件里整词引用 `name` 的函数（跳过 `.名`、定义处与自引用）上溯到的用例。
    fn callers(&self, name: &str, seen: &mut BTreeSet<String>) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if !seen.insert(name.to_string()) {
            return out;
        }
        let word = re(&format!(r"\b{}\b", regex::escape(name)));
        for m in word.find_iter(self.code) {
            if is_definition_or_member(self.code.as_bytes(), m.start()) {
                continue;
            }
            if let Some(g) =
                enclosing_fn(&self.fns, m.start()).filter(|&g| self.fns[g].name != name)
            {
                out.extend(self.fn_owners(g, seen));
            }
        }
        out
    }

    /// 本文件定义了 `name`（带体的 `fn`，或 `const` / `static`）：子模块里的同名定义遮住父模块那份。
    fn defines(&self, name: &str) -> bool {
        self.fns.iter().any(|f| f.name == name)
            || MODULE_ITEM_RE
                .captures_iter(self.code)
                .any(|cap| &cap[1] == name)
    }

    /// 站点 `pos` 在本文件里归属的用例、上溯时查过调用者的顶层助手 / 模块级常量名（子模块按这些名字接着找），
    /// 以及都上溯不到时记的名字（最外层函数 / 模块级常量自己）。
    fn owners_at(&self, pos: usize) -> (BTreeSet<String>, BTreeSet<String>, String) {
        let mut seen = BTreeSet::new();
        let (found, fallback) = match enclosing_fn(&self.fns, pos) {
            Some(idx) => {
                let mut top = idx;
                while let Some(outer) = enclosing_fn(&self.fns, self.fns[top].at) {
                    top = outer;
                }
                (self.fn_owners(idx, &mut seen), self.fns[top].name.clone())
            }
            None => match MODULE_ITEM_RE.captures_iter(&self.code[..pos]).last() {
                Some(cap) => (self.callers(&cap[1], &mut seen), cap[1].to_string()),
                None => (BTreeSet::new(), "<模块级>".to_string()),
            },
        };
        (found, seen, fallback)
    }
}

/// 代码视图里的一处调用：(名字的位置, 名字, `(` 的位置)。
type Call<'a> = (usize, &'a str, usize);

/// 代码视图里的调用，按位置排序；方法调用（`.名(`）与定义处（`fn 名(`）不算。
fn calls_in(code: &str) -> Vec<Call<'_>> {
    let b = code.as_bytes();
    CALL_RE
        .captures_iter(code)
        .filter_map(|cap| {
            let (call, name) = (cap.get(0)?, cap.get(1)?);
            let (_, before) = token_before(b, name.start());
            (before != "." && before != "fn").then_some((
                name.start(),
                name.as_str(),
                call.end() - 1,
            ))
        })
        .collect()
}

/// 本文件看得见的读文件助手：`inherited`（父模块看得见的，本文件同名的 `fn` 遮住的除外），加上本文件里函数体调用了
/// 读取原语或已知助手的 `fn`、`let 名 = (move)? |…|` 到语句末调用了它们的闭包，逐轮扩到不再变。
fn file_readers(scan: &FileScan, calls: &[Call], inherited: &BTreeSet<String>) -> BTreeSet<String> {
    let code = scan.code;
    let mut bodies: Vec<(&str, usize, usize)> = scan
        .fns
        .iter()
        .map(|f| (f.name.as_str(), f.open, f.close))
        .collect();
    for cap in CLOSURE_LET_RE.captures_iter(code) {
        let (Some(head), Some(name)) = (cap.get(0), cap.get(1)) else {
            continue;
        };
        bodies.push((
            name.as_str(),
            head.end(),
            stmt_end(code.as_bytes(), head.end()),
        ));
    }
    let direct: Vec<bool> = bodies
        .iter()
        .map(|&(_, from, to)| READ_PRIMITIVE_RE.is_match(&code[from..to]))
        .collect();
    let mut readers: BTreeSet<String> = inherited
        .iter()
        .filter(|name| !scan.fns.iter().any(|f| f.name == **name))
        .cloned()
        .collect();
    loop {
        let before = readers.len();
        for (&(name, from, to), &direct) in bodies.iter().zip(&direct) {
            if readers.contains(name) {
                continue;
            }
            let lo = calls.partition_point(|c| c.0 <= from);
            let hi = calls.partition_point(|c| c.0 < to);
            if direct || calls[lo..hi].iter().any(|c| readers.contains(c.1)) {
                readers.insert(name.to_string());
            }
        }
        if readers.len() == before {
            return readers;
        }
    }
}

/// 一个文件里的锁站点：(位置, 种类)；`readers` 是本文件看得见的读文件助手（[`file_readers`]）。
fn lock_sites(
    view: &CodeView,
    fns: &[FnItem],
    calls: &[Call],
    readers: &BTreeSet<String>,
) -> Vec<(usize, String)> {
    let code = view.code.as_str();
    let b = code.as_bytes();
    let mut sites = Vec::new();
    for m in INCLUDE_RE.find_iter(code) {
        let (open, close) = call_args(b, m.end() - 1);
        if view.has_rs_literal(open, close, false) {
            let kind = m.as_str().split('(').next().unwrap_or_default().trim_end();
            sites.push((m.start(), kind.to_string()));
        }
    }
    for cap in READ_PRIMITIVE_RE.captures_iter(code) {
        let (Some(call), Some(name)) = (cap.get(0), cap.get(1)) else {
            continue;
        };
        let (open, close) = call_args(b, call.end() - 1);
        if view.has_rs_literal(open, close, false) {
            sites.push((call.start(), name.as_str().to_string()));
        } else if let Some(f) = enclosing_fn(fns, call.start()) {
            if view.has_rs_literal(fns[f].open, fns[f].close, true) {
                sites.push((call.start(), format!("{}（路径经变量）", name.as_str())));
            }
        }
    }
    for &(at, name, paren) in calls {
        if READ_PRIMITIVES.contains(&name) || !readers.contains(name) {
            continue;
        }
        let (open, close) = call_args(b, paren);
        if view.has_rs_literal(open, close, false) {
            sites.push((at, format!("读文件助手 {name}")));
        }
    }
    sites
}

/// (行号, 种类) 的列表。
type LockSites = Vec<(usize, String)>;

/// `path` 的父模块文件在 `index` 里的下标：同目录的 `mod.rs` / `lib.rs` / `main.rs`，或目录同名的 `<目录>.rs`；
/// `mod.rs` 从上一层目录找，`lib.rs` / `main.rs` 是 crate 根、没有父模块。
fn parent_module(path: &str, index: &BTreeMap<&str, usize>) -> Option<usize> {
    let (dir, file) = path.rsplit_once('/')?;
    let dir = match file {
        "lib.rs" | "main.rs" => return None,
        "mod.rs" => dir.rsplit_once('/')?.0,
        _ => dir,
    };
    ["mod.rs", "lib.rs", "main.rs"]
        .iter()
        .map(|name| format!("{dir}/{name}"))
        .chain(std::iter::once(format!("{dir}.rs")))
        .find_map(|candidate| index.get(candidate.as_str()).copied())
}

/// `i` 号文件看得见的读文件助手：先算父模块的（逐层往上），再按 [`file_readers`] 并上本文件的。
fn visible_readers(
    i: usize,
    scans: &[FileScan],
    calls: &[Vec<Call>],
    parents: &[Option<usize>],
    memo: &mut [Option<BTreeSet<String>>],
) -> BTreeSet<String> {
    if let Some(known) = &memo[i] {
        return known.clone();
    }
    let inherited = parents[i].map_or_else(BTreeSet::new, |p| {
        visible_readers(p, scans, calls, parents, memo)
    });
    let known = file_readers(&scans[i], &calls[i], &inherited);
    memo[i] = Some(known.clone());
    known
}

/// `file` 的子模块（逐层往下）里调用 `names` 的用例，记成 `<子模块文件>::<用例>`：子模块经 `use super::…` 用得到
/// 父模块的私有助手 / 常量，子模块自己定义的同名项遮住父模块那份。
fn child_owners(
    file: usize,
    names: &BTreeSet<String>,
    scans: &[FileScan],
    children: &[Vec<usize>],
    paths: &[&str],
    out: &mut BTreeSet<String>,
) {
    for &child in &children[file] {
        let scan = &scans[child];
        let mut seen = BTreeSet::new();
        for name in names.iter().filter(|name| !scan.defines(name)) {
            for case in scan.callers(name, &mut seen) {
                out.insert(format!("{}::{case}", paths[child]));
            }
        }
        if !seen.is_empty() {
            child_owners(child, &seen, scans, children, paths, out);
        }
    }
}

/// 一批源文件（相对仓库根的路径, 源码）里的源码文本锁：`<文件>::<用例>` → 站点。父模块里的站点归到子模块的用例时，
/// 种类后面注明站点所在的文件。
fn source_locks_in_tree(sources: &[(String, String)]) -> BTreeMap<String, LockSites> {
    let views: Vec<CodeView> = sources.iter().map(|(_, src)| CodeView::new(src)).collect();
    let scans: Vec<FileScan> = views
        .iter()
        .map(|view| FileScan {
            code: &view.code,
            fns: fn_items(&view.code),
        })
        .collect();
    let calls: Vec<Vec<Call>> = views.iter().map(|view| calls_in(&view.code)).collect();
    let paths: Vec<&str> = sources.iter().map(|(path, _)| path.as_str()).collect();
    let index: BTreeMap<&str, usize> = paths
        .iter()
        .enumerate()
        .map(|(i, path)| (*path, i))
        .collect();
    let parents: Vec<Option<usize>> = paths
        .iter()
        .map(|path| parent_module(path, &index))
        .collect();
    let mut children = vec![Vec::new(); paths.len()];
    for (i, parent) in parents.iter().enumerate() {
        if let Some(p) = *parent {
            children[p].push(i);
        }
    }
    let mut memo = vec![None; paths.len()];
    let mut out: BTreeMap<String, LockSites> = BTreeMap::new();
    for (i, path) in paths.iter().enumerate() {
        let readers = visible_readers(i, &scans, &calls, &parents, &mut memo);
        for (pos, kind) in lock_sites(&views[i], &scans[i].fns, &calls[i], &readers) {
            let line = line_of(&views[i].code, pos);
            let (found, seen, fallback) = scans[i].owners_at(pos);
            let mut elsewhere = BTreeSet::new();
            child_owners(i, &seen, &scans, &children, &paths, &mut elsewhere);
            let mut here: Vec<String> =
                found.iter().map(|case| format!("{path}::{case}")).collect();
            if here.is_empty() && elsewhere.is_empty() {
                here.push(format!("{path}::{fallback}"));
            }
            for key in here {
                out.entry(key).or_default().push((line, kind.clone()));
            }
            for key in elsewhere {
                out.entry(key)
                    .or_default()
                    .push((line, format!("{kind}（{path}）")));
            }
        }
    }
    out
}

/// 白名单一行的写法（报错提示用）。
const ALLOW_SYNTAX: &str = "<相对仓库根的 .rs 路径>::<用例名>  <站点数>  # <理由>";

/// 白名单的一条：所在片段文件、行号、登记的站点数（该用例里源码读取站点的个数，口径同 [`source_locks_in_tree`]）。
struct AllowEntry {
    file: String,
    line: usize,
    sites: usize,
}

/// 解析白名单片段（片段文件名, 内容）：键 → 条目；格式错 / 缺站点数 / 站点数非正整数 / 缺理由 / 理由为空 /
/// 重复各记一条。
fn parse_allow_fragments(
    fragments: &[(String, String)],
    errors: &mut Vec<String>,
) -> BTreeMap<String, AllowEntry> {
    let mut entries: BTreeMap<String, AllowEntry> = BTreeMap::new();
    for (file, text) in fragments {
        for (n, line) in text.lines().enumerate() {
            let at = format!("{file}:{}", n + 1);
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((head, reason)) = line.split_once('#') else {
                errors.push(format!("  {at} 缺理由（应为 `{ALLOW_SYNTAX}`）：{line}"));
                continue;
            };
            let mut cols = head.split_whitespace();
            let key = cols.next().unwrap_or_default();
            let count = cols.next();
            if head.starts_with(char::is_whitespace)
                || !ALLOW_KEY_RE.is_match(key)
                || cols.next().is_some()
            {
                errors.push(format!("  {at} 格式错（应为 `{ALLOW_SYNTAX}`）：{line}"));
                continue;
            }
            let Some(count) = count else {
                errors.push(format!(
                    "  {at} 缺站点数（应为 `{ALLOW_SYNTAX}`，站点数按守卫口径数该用例的源码读取站点）：{key}"
                ));
                continue;
            };
            let sites = match count.parse::<usize>() {
                Ok(sites) if sites > 0 => sites,
                _ => {
                    errors.push(format!("  {at} 站点数不是正整数（{count}）：{key}"));
                    continue;
                }
            };
            if reason.trim().is_empty() {
                errors.push(format!("  {at} 理由为空：{key}"));
            } else if let Some(first) = entries.get(key) {
                errors.push(format!(
                    "  {at} 重复登记 {key}（首次见 {}:{}）",
                    first.file, first.line
                ));
            } else {
                entries.insert(
                    key.to_string(),
                    AllowEntry {
                        file: file.clone(),
                        line: n + 1,
                        sites,
                    },
                );
            }
        }
    }
    entries
}

/// 源码文本锁的总量：(条目数, 站点数)；站点数是各条目站点数之和（一处站点归属几个用例就算几次）。
type LockTotals = (usize, usize);

/// 解析总量基线 [`SOURCE_LOCKS_BASELINE`]：`entries = <条目数>`、`sites = <站点数>` 各一行（`#` 注释、空行忽略）。
/// 格式错 / 重复 / 缺行记进 `errors` 并返回 `None`。
fn parse_lock_baseline(text: &str, errors: &mut Vec<String>) -> Option<LockTotals> {
    let before = errors.len();
    let (mut entries, mut sites) = (None, None);
    for (n, line) in text.lines().enumerate() {
        let at = format!("{SOURCE_LOCKS_BASELINE}:{}", n + 1);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parsed = trimmed
            .split_once('=')
            .map(|(name, value)| (name.trim(), value.trim().parse::<usize>()));
        let (slot, name, value) = match parsed {
            Some(("entries", Ok(value))) => (&mut entries, "entries", value),
            Some(("sites", Ok(value))) => (&mut sites, "sites", value),
            _ => {
                errors.push(format!(
                    "  {at} 格式错（应为 `entries = <条目数>` 或 `sites = <站点数>`）：{line}"
                ));
                continue;
            }
        };
        if slot.replace(value).is_some() {
            errors.push(format!("  {at} 重复的 {name}"));
        }
    }
    if entries.is_none() || sites.is_none() {
        errors.push(format!(
            "  {SOURCE_LOCKS_BASELINE} 缺 `entries = …` 或 `sites = …` 行"
        ));
    }
    if errors.len() > before {
        return None;
    }
    entries.zip(sites)
}

/// 站点列表的人话：`第 N 行 <种类>`，顿号分隔。
fn describe_sites(sites: &[(usize, String)]) -> String {
    let at: Vec<String> = sites
        .iter()
        .map(|(line, kind)| format!("第 {line} 行 {kind}"))
        .collect();
    at.join("、")
}

/// A10 守卫判定：`sources`（相对仓库根的路径, 源码）里的每个源码文本锁 `<文件>::<用例>` 都在白名单片段
/// （片段文件名, 内容）的并集里、站点数与登记的恰好相等，白名单条目也都还对得上一处锁；全部条目数与站点数
/// 之和恰等于总量基线 `baseline`（[`SOURCE_LOCKS_BASELINE`] 的内容）——多了是回退，少了要回写（只降不升，
/// 同 min-tests / mod-cycles）。通过时返回实测总量。
fn check_source_locks(
    sources: &[(String, String)],
    allow_files: &[(String, String)],
    baseline: &str,
) -> Result<LockTotals, String> {
    let mut errors = Vec::new();
    let allow = parse_allow_fragments(allow_files, &mut errors);
    let baseline = parse_lock_baseline(baseline, &mut errors);
    let found = source_locks_in_tree(sources);
    let missing: Vec<String> = found
        .iter()
        .filter(|(key, _)| !allow.contains_key(*key))
        .map(|(key, sites)| format!("  {key}（{}）", describe_sites(sites)))
        .collect();
    let dangling: Vec<String> = allow
        .iter()
        .filter(|(key, _)| !found.contains_key(*key))
        .map(|(key, e)| format!("  {}:{} {key}", e.file, e.line))
        .collect();
    let (mut grew, mut shrank) = (Vec::new(), Vec::new());
    for (key, sites) in &found {
        let Some(e) = allow.get(key) else {
            continue;
        };
        let at = format!(
            "  {}:{} {key}：登记 {} 处、实测 {} 处",
            e.file,
            e.line,
            e.sites,
            sites.len()
        );
        match sites.len().cmp(&e.sites) {
            Ordering::Greater => grew.push(format!("{at}（{}）", describe_sites(sites))),
            Ordering::Less => shrank.push(format!("{at}——把登记数回写成 {}", sites.len())),
            Ordering::Equal => {}
        }
    }
    let totals: LockTotals = (found.len(), found.values().map(Vec::len).sum());
    let mut report = Vec::new();
    if !errors.is_empty() {
        report.push(format!(
            "白名单片段 / 总量基线格式问题（{SOURCE_LOCKS_DIR}/*.allow 与 {SOURCE_LOCKS_BASELINE}）：\n{}",
            errors.join("\n")
        ));
    }
    if !missing.is_empty() {
        report.push(format!(
            "{} 个用例读 .rs 源码断言文本、没登记白名单——改成行为测试，或确属安全 / 合规不变量（A10 K 类）才登记进 \
             {SOURCE_LOCKS_DIR}/<包>.allow（同时上调总量基线 {SOURCE_LOCKS_BASELINE}，提交信息写理由、由审阅确认）：\n{}",
            missing.len(),
            missing.join("\n")
        ));
    }
    if !dangling.is_empty() {
        report.push(format!(
            "{} 条白名单悬空（对应的锁已不在）——删锁时同步删白名单：\n{}",
            dangling.len(),
            dangling.join("\n")
        ));
    }
    if !grew.is_empty() {
        report.push(format!(
            "{} 个已登记用例的源码读取站点比登记的多——只降不升：新加的读取改成行为测试；确属 K 类不变量才同时上调\
             该条站点数与总量基线 {SOURCE_LOCKS_BASELINE}（提交信息写理由、由审阅确认）：\n{}",
            grew.len(),
            grew.join("\n")
        ));
    }
    if !shrank.is_empty() {
        report.push(format!(
            "{} 个已登记用例的源码读取站点比登记的少——登记数只单向下降、始终等于实测，请回写（总量基线 \
             {SOURCE_LOCKS_BASELINE} 一并下调）：\n{}",
            shrank.len(),
            shrank.join("\n")
        ));
    }
    if let Some((base_entries, base_sites)) = baseline {
        let (entries, sites) = totals;
        if entries > base_entries || sites > base_sites {
            report.push(format!(
                "源码文本锁总量超基线：实测 {entries} 条 / {sites} 处，基线 {base_entries} 条 / {base_sites} 处\
                 （{SOURCE_LOCKS_BASELINE}）——只降不升；新增条目或站点必须在同一提交上调基线，提交信息写理由、\
                 由审阅确认"
            ));
        } else if totals != (base_entries, base_sites) {
            report.push(format!(
                "源码文本锁总量低于基线：实测 {entries} 条 / {sites} 处，基线 {base_entries} 条 / {base_sites} 处\
                 ——基线只单向下降、始终等于实测，请把 {SOURCE_LOCKS_BASELINE} 回写成 entries = {entries}、\
                 sites = {sites}"
            ));
        }
    }
    if report.is_empty() {
        Ok(totals)
    } else {
        Err(report.join("\n\n"))
    }
}

/// A10 守卫（r15 第二轮 G；r15b 按站点数登记 + 总量棘轮）：[`SOURCE_LOCK_ROOTS`] 里读 `.rs` 源码断言文本的用例都登记在
/// `xtask/source-locks.d/*.allow` 的并集里、站点数对得上，白名单条目也都对得上，总量等于
/// `xtask/source-locks.d/baseline.txt`；口径与 K 类准入见该目录的 README。
#[test]
fn source_text_locks_are_allowlisted() {
    let mut sources = Vec::new();
    for dir in SOURCE_LOCK_ROOTS {
        rust_sources(&root().join(dir), &mut sources);
    }
    sources.sort();
    let fragments: Vec<(String, String)> = util::sorted_dir_names(&root().join(SOURCE_LOCKS_DIR))
        .unwrap()
        .into_iter()
        .filter(|name| name.ends_with(".allow"))
        .map(|name| {
            let rel = format!("{SOURCE_LOCKS_DIR}/{name}");
            let text = read(&rel);
            (rel, text)
        })
        .collect();
    let baseline = read(SOURCE_LOCKS_BASELINE);
    if let Err(report) = check_source_locks(&sources, &fragments, &baseline) {
        panic!("{report}");
    }
}

// ── hm-app crate 级 lint（A10 第二轮 G，接第一轮 L7 删掉 / 留给 xtask 的源码锁） ─────────────────────
//
// 按整个 crate 的 `src/` 扫生产代码，不写死文件名；「生产代码」= 代码视图再抹掉 `#[cfg(test)]` /
// `#[cfg(all(test, …))]` / `#[test]` 项，`#[cfg(test)] mod x;` 声明的文件（含 `#[path]`、其下子模块文件）与
// `#![cfg(test)]` 文件整个不算。

static TEST_GATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"#\s*\[\s*(?:cfg\s*\(\s*(?:all\s*\(\s*)?test\b|(?:\w+::)*(?:test|wasm_bindgen_test)\s*[\](])",
    )
});
static WHOLE_FILE_TEST_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"#!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]"));
static MOD_DECL_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\bmod\s+([A-Za-z_]\w*)\s*;"));
static PATH_ATTR_RE: LazyLock<Regex> = LazyLock::new(|| re(r"#\s*\[\s*path\s*="));
static INTERVAL_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(?:tokio::)?time::interval(?:_at)?\s*\("));
static LET_BINDING_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^let\s+(?:mut\s+)?([A-Za-z_]\w*)\s*(?::[^=]*)?=$"));
static UNREGISTER_ALL_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\bunregister_all\s*\("));
static GLOBAL_SHORTCUT_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\bglobal_shortcut\s*\(\s*\)"));
static PLUGIN_BACKEND_IMPL_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\bimpl\b[^{;]*\bHotkeyBackend\s+for\s+PluginBackend\b[^{;]*\{"));
/// 回调闭包体必须以 `guard_main(` 开头的注册点。
static STRICT_CALLBACK_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\.\s*(?:on_window_event|on_tray_icon_event|on_menu_event|on_shortcut)\s*\(|single_instance::init\s*\(",
    )
});
/// 回调先按事件过滤（`if` / 读参数）再进 `guard_main` 的注册点：实参里必须有 `guard_main(`。
static FILTERED_CALLBACK_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\.\s*on_page_load\s*\(|\bProcessFailedEventHandler::create\s*\("));
static GUARD_HEAD_RE: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:\w+::)*guard_main\s*\("));

/// `attr` 处的属性（及紧随其后的属性）所修饰那一项的终点（不含）：带块的项到配对 `}` 之后，声明到 `;`
/// 之后；字段 / 分支先碰到外层的闭括号就停在它前面。
fn attributed_item_end(b: &[u8], attr: usize) -> usize {
    let mut p = attr;
    while b.get(p) == Some(&b'#') {
        let Some(open) = b[p..].iter().position(|&c| c == b'[') else {
            return p;
        };
        p = match_close(b, p + open, b'[', b']') + 1;
        while p < b.len() && b[p].is_ascii_whitespace() {
            p += 1;
        }
    }
    let mut depth = 0_usize;
    for (j, &c) in b.iter().enumerate().skip(p) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => return j,
            b')' | b']' => depth -= 1,
            b'{' if depth == 0 => return (match_close(b, j, b'{', b'}') + 1).min(b.len()),
            b';' if depth == 0 => return j + 1,
            _ => {}
        }
    }
    b.len()
}

/// `mod name;` 对应的候选文件（`#[path]` 相对声明文件所在目录；否则 `lib.rs` / `main.rs` / `mod.rs` 旁边，
/// 或 `foo.rs` 的 `foo/` 目录下的 `name.rs` / `name/mod.rs`）。
fn child_module_paths(parent: &str, name: &str, path_attr: Option<&str>) -> Vec<String> {
    let (dir, file) = parent.rsplit_once('/').unwrap_or(("", parent));
    if let Some(path) = path_attr {
        return vec![format!("{dir}/{path}")];
    }
    let base = if matches!(file, "lib.rs" | "main.rs" | "mod.rs") {
        dir
    } else {
        parent.trim_end_matches(".rs")
    };
    vec![format!("{base}/{name}.rs"), format!("{base}/{name}/mod.rs")]
}

/// `mod` 声明（位置 `at`）前面属性里 `#[path = "…"]` 的值。
fn path_attr(view: &CodeView, at: usize) -> Option<String> {
    let from = view.code[..at].rfind([';', '{', '}']).map_or(0, |p| p + 1);
    let attr = PATH_ATTR_RE.find(&view.code[from..at])?;
    let value_from = from + attr.end();
    view.lits
        .iter()
        .find(|(start, _, _)| (value_from..at).contains(start))
        .map(|(_, _, text)| text.clone())
}

/// 生产代码视图（相对路径, 代码）：见本节开头的口径。
fn production_code(sources: &[(String, String)]) -> Vec<(String, String)> {
    let mut test_files = BTreeSet::new();
    // (声明文件, 候选子模块文件, 声明是否在测试门控里)
    let mut decls: Vec<(String, Vec<String>, bool)> = Vec::new();
    let mut views = Vec::new();
    for (path, src) in sources {
        let view = CodeView::new(src);
        if WHOLE_FILE_TEST_RE.is_match(&view.code) {
            test_files.insert(path.clone());
        }
        let b = view.code.as_bytes();
        let spans: Vec<(usize, usize)> = TEST_GATE_RE
            .find_iter(&view.code)
            .map(|m| (m.start(), attributed_item_end(b, m.start())))
            .collect();
        for cap in MOD_DECL_RE.captures_iter(&view.code) {
            let at = cap.get(0).map_or(0, |m| m.start());
            let gated = spans.iter().any(|(from, to)| (*from..*to).contains(&at));
            let children = child_module_paths(path, &cap[1], path_attr(&view, at).as_deref());
            decls.push((path.clone(), children, gated));
        }
        let mut code = b.to_vec();
        for (from, to) in spans {
            blank(&mut code[from..to]);
        }
        views.push((
            path.clone(),
            String::from_utf8(code).expect("只在 ASCII 边界上抹"),
        ));
    }
    loop {
        let before = test_files.len();
        for (parent, children, gated) in &decls {
            if *gated || test_files.contains(parent) {
                test_files.extend(children.iter().cloned());
            }
        }
        if test_files.len() == before {
            break;
        }
    }
    views.retain(|(path, _)| !test_files.contains(path));
    views
}

/// `crates/<crate>/src` 下全部 `.rs` 的生产代码视图。
fn crate_production_code(krate: &str) -> Vec<(String, String)> {
    let mut sources = Vec::new();
    rust_sources(&root().join(format!("crates/{krate}/src")), &mut sources);
    production_code(&sources)
}

/// 常驻计时器不补拍（接 L7 删掉的 overlay.rs `resident_intervals_set_missed_tick_behavior`）：每个
/// `tokio::time::interval(` / `interval_at(` 都绑定到变量，且紧接的下一条语句就是
/// `<变量>.set_missed_tick_behavior(…)`——默认的 Burst 在休眠唤醒 / 退避后会连补一串过期的 tick。
/// 返回 (查过的处数, 违规行)。
fn interval_violations(prod: &[(String, String)]) -> (usize, Vec<String>) {
    let mut checked = 0;
    let mut bad = Vec::new();
    for (path, code) in prod {
        let b = code.as_bytes();
        for m in INTERVAL_RE.find_iter(code) {
            checked += 1;
            let at = format!("{path}:{}", line_of(code, m.start()));
            let stmt = code[..m.start()]
                .rfind([';', '{', '}'])
                .map_or(0, |p| p + 1);
            let Some(binding) = LET_BINDING_RE.captures(code[stmt..m.start()].trim()) else {
                bad.push(format!(
                    "  {at} 计时器没绑定到变量，设不了 set_missed_tick_behavior"
                ));
                continue;
            };
            let name = &binding[1];
            let end = stmt_end(b, m.start());
            let next = code.get(end + 1..stmt_end(b, end + 1)).unwrap_or_default();
            let setter = re(&format!(
                r"^{}\s*\.\s*set_missed_tick_behavior\s*\(",
                regex::escape(name)
            ));
            if !setter.is_match(next.trim_start()) {
                bad.push(format!(
                    "  {at} `{name}` 的下一条语句不是 `{name}.set_missed_tick_behavior(…)`"
                ));
            }
        }
    }
    (checked, bad)
}

/// 热键插件调用点（接 L7 删掉的 hotkeys.rs `hotkey_plugin_calls_only_run_inside_main_thread_tasks`）：生产代码
/// 不调 `unregister_all(`（插件的 `shortcuts` 锁与主线程按键回调互等，见 hotkeys.rs 模块注释），
/// `global_shortcut()` 只出现在 `impl HotkeyBackend for PluginBackend` 里（主线程任务由它统一投递）。
/// 返回 (查过的 `global_shortcut()` 处数, 违规行)。
fn hotkey_plugin_violations(prod: &[(String, String)]) -> (usize, Vec<String>) {
    let mut checked = 0;
    let mut bad = Vec::new();
    for (path, code) in prod {
        let b = code.as_bytes();
        for m in UNREGISTER_ALL_RE.find_iter(code) {
            bad.push(format!(
                "  {path}:{} 调了 unregister_all（改按键逐个注销）",
                line_of(code, m.start())
            ));
        }
        let backends: Vec<(usize, usize)> = PLUGIN_BACKEND_IMPL_RE
            .find_iter(code)
            .map(|m| (m.end() - 1, match_close(b, m.end() - 1, b'{', b'}')))
            .collect();
        for m in GLOBAL_SHORTCUT_RE.find_iter(code) {
            checked += 1;
            if !backends
                .iter()
                .any(|&(open, close)| open < m.start() && m.start() < close)
            {
                bad.push(format!(
                    "  {path}:{} global_shortcut() 不在 impl HotkeyBackend for PluginBackend 里",
                    line_of(code, m.start())
                ));
            }
        }
    }
    (checked, bad)
}

/// 闭包实参的函数体开头（跳过参数表、`-> 类型` 与块的 `{`）。
fn closure_body_head(args: &str) -> Option<&str> {
    let params = args.find('|')?;
    let rest = &args[params + 1..];
    let mut body = rest[rest.find('|')? + 1..].trim_start();
    if body.starts_with("->") {
        body = &body[body.find('{')?..];
    }
    Some(body.strip_prefix('{').unwrap_or(body).trim_start())
}

/// 主线程回调经 `guard_main` 进入（接 L7 未处理的 tray.rs `tray_menu_toggles_run_off_the_main_thread` 与
/// hotkeys.rs `hotkey_callback_only_dispatches_off_the_main_thread` 里「回调以 guard_main 开头」那一半）：
/// `.on_window_event(` / `.on_tray_icon_event(` / `.on_menu_event(` / `.on_shortcut(` / `single_instance::init(`
/// 的闭包体以 `guard_main(`（可带路径）开头；先按事件过滤的 `.on_page_load(` /
/// `ProcessFailedEventHandler::create(` 实参里要有 `guard_main(`。返回 (查过的注册点数, 违规行)。
fn guard_main_violations(prod: &[(String, String)]) -> (usize, Vec<String>) {
    let mut checked = 0;
    let mut bad = Vec::new();
    for (path, code) in prod {
        let b = code.as_bytes();
        for (strict, m) in STRICT_CALLBACK_RE
            .find_iter(code)
            .map(|m| (true, m))
            .chain(FILTERED_CALLBACK_RE.find_iter(code).map(|m| (false, m)))
        {
            checked += 1;
            let (open, close) = call_args(b, m.end() - 1);
            let args = &code[open + 1..close.max(open + 1)];
            let ok = if strict {
                closure_body_head(args).is_some_and(|head| GUARD_HEAD_RE.is_match(head))
            } else {
                args.contains("guard_main(")
            };
            if !ok {
                let what = m.as_str().trim_start_matches('.').trim_start();
                let rule = if strict {
                    "回调体不以 guard_main( 开头"
                } else {
                    "回调里没有 guard_main("
                };
                bad.push(format!(
                    "  {path}:{} {what}… {rule}",
                    line_of(code, m.start())
                ));
            }
        }
    }
    (checked, bad)
}

#[test]
fn hm_app_intervals_skip_missed_ticks_explicitly() {
    let (checked, bad) = interval_violations(&crate_production_code("hm-app"));
    assert!(
        checked > 0,
        "hm-app 生产代码里一处 tokio::time::interval 都没扫到，口径可能坏了"
    );
    assert!(
        bad.is_empty(),
        "常驻计时器要紧接着设 set_missed_tick_behavior：\n{}",
        bad.join("\n")
    );
}

#[test]
fn hm_app_hotkey_plugin_calls_stay_in_the_plugin_backend() {
    let (checked, bad) = hotkey_plugin_violations(&crate_production_code("hm-app"));
    assert!(
        checked > 0,
        "hm-app 生产代码里一处 global_shortcut() 都没扫到，口径可能坏了"
    );
    assert!(bad.is_empty(), "热键插件调用点越界：\n{}", bad.join("\n"));
}

#[test]
fn hm_app_main_thread_callbacks_enter_through_guard_main() {
    let (checked, bad) = guard_main_violations(&crate_production_code("hm-app"));
    assert!(
        checked >= 2,
        "hm-app 生产代码里只扫到 {checked} 个主线程回调注册点，口径可能坏了"
    );
    assert!(
        bad.is_empty(),
        "主线程回调没经 guard_main 兜 panic（IR2-J-10）：\n{}",
        bad.join("\n")
    );
}

// ── 守卫与 lint 的单测（内存假文件树，不读仓库） ───────────────────────────────────────────────────

/// 假文件树：(相对仓库根的路径, 源码)。
fn fake_tree(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(path, src)| ((*path).to_string(), (*src).to_string()))
        .collect()
}

/// 守卫单测用的假源文件：注释 / 字符串 / 原始串 / 字符字面量里的假锁、模块级 `static`、顶层与内嵌助手、
/// 目录扫描、读文件助手与闭包、只读非 `.rs` 文件的用例。
const FAKE_LOCKS: &str = r##"
// include_str!("comment.rs") 注释里的不算
/* 块注释 /* 嵌套 */ include_str!("block.rs") */
const NOTE: &str = "include_str!(\"string.rs\")";
const RAW: &str = r#"include_str!("raw.rs")"#;
const QUOTE: char = '"';
static SRC: &str = include_str!("module_const.rs");

fn lifetime<'a>(s: &'a str) -> &'a str {
    let _brace = '{';
    s
}

fn top_helper() -> String {
    std::fs::read_to_string("helper.rs").unwrap()
}

fn read_src(rel: &str) -> String {
    std::fs::read_to_string(rel).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_include() {
        assert!(include_str!("direct.rs").contains('x'));
    }

    #[test]
    fn uses_module_const() {
        assert!(SRC.contains('y'));
    }

    #[test]
    fn via_top_helper() {
        assert!(top_helper().contains('z'));
    }

    #[test]
    fn nested_helper_a() {
        fn body() -> usize {
            include_bytes!("nested.rs").len()
        }
        assert!(body() > 0);
    }

    #[test]
    fn nested_helper_b() {
        fn body() -> usize {
            0
        }
        assert_eq!(body(), 0);
    }

    #[test]
    fn scans_a_directory() {
        for entry in std::fs::read_dir("src").unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "rs") {
                assert!(!std::fs::read_to_string(&path).unwrap().is_empty());
            }
        }
    }

    #[test]
    fn through_reader_fn() {
        assert!(read_src("reader.rs").contains('w'));
    }

    #[test]
    fn through_reader_closure() {
        let load = |rel: &str| std::fs::read_to_string(rel).unwrap();
        assert!(load("closure.rs").contains('v'));
    }

    #[tokio::test]
    async fn reads_json_only() {
        let _ = std::fs::read_to_string("data.json");
        let _ = include_str!("fixture.txt");
    }

    #[test]
    fn plain_behaviour() {
        assert_eq!(lifetime("a"), "a");
    }
}
"##;

/// [`FAKE_LOCKS`] 里应当找到的全部用例与各自的站点数（`through_reader_closure` 两处：闭包里路径经变量的
/// `read_to_string` 与以 `.rs` 字面量调闭包）。
const FAKE_LOCK_CASES: [(&str, usize); 7] = [
    ("direct_include", 1),
    ("nested_helper_a", 1),
    ("scans_a_directory", 1),
    ("through_reader_closure", 2),
    ("through_reader_fn", 1),
    ("uses_module_const", 1),
    ("via_top_helper", 1),
];

/// [`FAKE_LOCK_CASES`] 全部登记时的总量基线：7 条 / 8 处。
const FAKE_BASELINE: &str = "# 注释行\n\nentries = 7\nsites = 8\n";

/// 把 `crates/demo/src/lib.rs` 的这些用例按给定站点数登记成一个白名单片段（带注释行与空行）。
fn demo_allow(cases: &[(&str, usize)], extra: &str) -> Vec<(String, String)> {
    let lines: Vec<String> = cases
        .iter()
        .map(|(case, sites)| format!("crates/demo/src/lib.rs::{case}  {sites}  # 假锁"))
        .collect();
    vec![(
        "xtask/source-locks.d/demo.allow".to_string(),
        format!("# 注释行\n\n{}\n{extra}", lines.join("\n")),
    )]
}

#[test]
fn code_view_blanks_comments_and_literals_in_place() {
    let src = r##"let a = '"'; // x"y
let b = r#"t"#; /* /* z */ " */ let c = '{'; let d: &'static str = "q\"";"##;
    let view = CodeView::new(src);
    assert_eq!(view.code.len(), src.len());
    assert_eq!(view.code.lines().count(), 2);
    assert!(view.code.starts_with("let a = ' ';"), "{}", view.code);
    assert!(view.code.contains("let c = ' ';"), "{}", view.code);
    assert!(view.code.contains("&'static str"), "{}", view.code);
    for gone in ["x", "y", "t\"", "z", "q"] {
        assert!(!view.code.contains(gone), "{gone} 没抹掉：{}", view.code);
    }
    let texts: Vec<&str> = view.lits.iter().map(|(_, _, text)| text.as_str()).collect();
    assert_eq!(texts, ["t", r#"q\""#]);
}

/// 只有 `crates/demo/src/lib.rs` 一个文件时扫到的锁，键只留用例名。
fn demo_locks(src: &str) -> BTreeMap<String, LockSites> {
    source_locks_in_tree(&fake_tree(&[("crates/demo/src/lib.rs", src)]))
        .into_iter()
        .map(|(key, sites)| {
            let case = key.strip_prefix("crates/demo/src/lib.rs::").unwrap_or(&key);
            (case.to_string(), sites)
        })
        .collect()
}

#[test]
fn source_lock_scan_finds_sites_and_their_owning_cases() {
    let locks = demo_locks(FAKE_LOCKS);
    let cases: Vec<(&str, usize)> = locks
        .iter()
        .map(|(case, sites)| (case.as_str(), sites.len()))
        .collect();
    assert_eq!(cases, FAKE_LOCK_CASES, "{locks:?}");
    assert_eq!(
        locks["uses_module_const"],
        [(7, "include_str!".to_string())]
    );
    assert_eq!(
        locks["via_top_helper"],
        [(15, "read_to_string".to_string())]
    );
    assert_eq!(locks["direct_include"], [(28, "include_str!".to_string())]);
    assert!(
        locks["through_reader_fn"][0].1.contains("read_src"),
        "{locks:?}"
    );
    assert!(
        locks["through_reader_closure"]
            .iter()
            .any(|(_, kind)| kind.contains("load")),
        "{locks:?}"
    );
}

/// 假父模块 `xtask/src/locks/mod.rs`：经 xtask 的 `read_text` 逐层包出来的读文件助手、扫目录的助手、
/// 读源码取值的助手。
const FAKE_PARENT: &str = r#"
use crate::util::read_text;

fn read_raw(rel: &str) -> String {
    read_text(&root().join(rel)).unwrap()
}

fn read(rel: &str) -> String {
    read_raw(rel)
}

fn sources(dir: &str) -> String {
    files_with_ext(dir, "rs").iter().map(|p| read_text(p).unwrap()).collect()
}

fn sheet_names() -> Vec<String> {
    list(&read("crates/c/src/overlay.rs"))
}

mod child;
"#;

/// 假子模块 `xtask/src/locks/child.rs`：经 `use super::…` 用父模块的助手；另有本文件的包装、扫目录与只读
/// CSS / JSON 的用例。
const FAKE_CHILD: &str = r#"
use super::{read, sheet_names, sources};
use crate::util::read_text;

fn read_local(rel: &str) -> String {
    super::read(rel)
}

#[test]
fn reads_through_parent_reader() {
    assert!(read("crates/a/src/x.rs").contains('x'));
    assert!(read("styles/a.css").contains('x'));
}

#[test]
fn scans_through_parent_helper() {
    assert!(sources("crates/a/src").contains('y'));
    assert!(sources("crates/b/src").contains('y'));
}

#[test]
fn uses_a_parent_helper_that_reads_source() {
    assert!(!sheet_names().is_empty());
}

#[test]
fn through_local_wrapper() {
    assert!(read_local("crates/a/src/y.rs").contains('z'));
}

#[test]
fn scans_a_directory_with_read_text() {
    for path in files_with_ext("crates/a/src", "rs") {
        assert!(!read_text(&path).unwrap().is_empty());
    }
}

#[test]
fn reads_css_and_json_only() {
    for rel in [OVERLAY, "locales/zh-CN.json"] {
        assert!(!read(rel).is_empty());
    }
}

mod shadowed;
"#;

/// 假孙模块 `xtask/src/locks/child/shadowed.rs`：自己的 `read` 遮住祖先的读文件助手；隔两层调祖先的
/// 扫目录助手。
const FAKE_GRANDCHILD: &str = r#"
fn read(rel: &str) -> String {
    rel.to_string()
}

#[test]
fn own_read_shadows_the_parent_reader() {
    assert_eq!(read("x.rs"), "x.rs");
}

#[test]
fn grandchild_reaches_the_grandparent_helper() {
    assert!(super::super::sources("crates/c/src").contains('w'));
}
"#;

#[test]
fn source_lock_scan_follows_parent_module_helpers() {
    let locks = source_locks_in_tree(&fake_tree(&[
        ("xtask/src/locks/mod.rs", FAKE_PARENT),
        ("xtask/src/locks/child.rs", FAKE_CHILD),
        ("xtask/src/locks/child/shadowed.rs", FAKE_GRANDCHILD),
    ]));
    let parent = "（xtask/src/locks/mod.rs）";
    let expected: BTreeMap<String, LockSites> = [
        (
            "child.rs::reads_through_parent_reader",
            11,
            "读文件助手 read".to_string(),
        ),
        (
            "child.rs::scans_a_directory_with_read_text",
            34,
            "read_text（路径经变量）".to_string(),
        ),
        (
            "child.rs::scans_through_parent_helper",
            13,
            format!("read_text（路径经变量）{parent}"),
        ),
        (
            "child.rs::through_local_wrapper",
            28,
            "读文件助手 read_local".to_string(),
        ),
        (
            "child.rs::uses_a_parent_helper_that_reads_source",
            17,
            format!("读文件助手 read{parent}"),
        ),
        (
            "child/shadowed.rs::grandchild_reaches_the_grandparent_helper",
            13,
            format!("read_text（路径经变量）{parent}"),
        ),
    ]
    .into_iter()
    .map(|(key, line, kind)| (format!("xtask/src/locks/{key}"), vec![(line, kind)]))
    .collect();
    assert_eq!(locks, expected);
}

#[test]
fn source_lock_guard_reports_unlisted_and_dangling_entries() {
    let tree = fake_tree(&[
        ("crates/demo/src/lib.rs", FAKE_LOCKS),
        (
            "crates/demo/src/plain.rs",
            "pub fn f() -> &'static str {\n    \"x.rs\"\n}\n",
        ),
    ]);
    assert_eq!(
        check_source_locks(&tree, &demo_allow(&FAKE_LOCK_CASES, ""), FAKE_BASELINE),
        Ok((7, 8))
    );

    let err = check_source_locks(&tree, &demo_allow(&FAKE_LOCK_CASES[1..], ""), FAKE_BASELINE)
        .unwrap_err();
    assert!(
        err.contains("1 个用例读 .rs 源码断言文本、没登记白名单"),
        "{err}"
    );
    assert!(
        err.contains("  crates/demo/src/lib.rs::direct_include（第 28 行 include_str!）"),
        "{err}"
    );
    assert!(!err.contains("悬空"), "{err}");

    let mut allow = demo_allow(&FAKE_LOCK_CASES, "");
    allow.push((
        "xtask/source-locks.d/other.allow".to_string(),
        "crates/demo/src/lib.rs::gone  1  # 锁早删了\n".to_string(),
    ));
    let err = check_source_locks(&tree, &allow, FAKE_BASELINE).unwrap_err();
    assert!(err.contains("1 条白名单悬空"), "{err}");
    assert!(
        err.contains("  xtask/source-locks.d/other.allow:1 crates/demo/src/lib.rs::gone"),
        "{err}"
    );
    assert!(!err.contains("没登记"), "{err}");
}

#[test]
fn source_lock_guard_rejects_malformed_allow_entries() {
    let tree = fake_tree(&[("crates/demo/src/lib.rs", FAKE_LOCKS)]);
    // 第 1–2 行是注释与空行，登记的 4 条占第 3–6 行，下面几行从第 7 行起
    let extra = "crates/demo/src/lib.rs::direct_include  1\n\
                 crates/demo/src/lib.rs::uses_module_const  1  #   \n\
                 /abs/path.rs::case  1  # 绝对路径\n\
                 crates/demo/src/lib.rs::via_top_helper  1  # 第一次\n\
                 crates/demo/src/lib.rs::via_top_helper  1  # 第二次\n\
                 crates/demo/src/lib.rs::plain_behaviour  # 没写站点数\n\
                 crates/demo/src/lib.rs::plain_behaviour  0  # 零处\n\
                 crates/demo/src/lib.rs::plain_behaviour  1 2  # 多一列\n";
    let err = check_source_locks(
        &tree,
        &demo_allow(&FAKE_LOCK_CASES[1..5], extra),
        "entries = 7\nsites = x\n",
    )
    .unwrap_err();
    for needle in [
        "xtask/source-locks.d/demo.allow:7 缺理由",
        "xtask/source-locks.d/demo.allow:8 理由为空：crates/demo/src/lib.rs::uses_module_const",
        "xtask/source-locks.d/demo.allow:9 格式错",
        "xtask/source-locks.d/demo.allow:11 重复登记 crates/demo/src/lib.rs::via_top_helper（首次见 xtask/source-locks.d/demo.allow:10）",
        "xtask/source-locks.d/demo.allow:12 缺站点数",
        "xtask/source-locks.d/demo.allow:13 站点数不是正整数（0）：crates/demo/src/lib.rs::plain_behaviour",
        "xtask/source-locks.d/demo.allow:14 格式错",
        "xtask/source-locks.d/baseline.txt:2 格式错",
        "xtask/source-locks.d/baseline.txt 缺 `entries = …` 或 `sites = …` 行",
        "2 个用例读 .rs 源码断言文本",
    ] {
        assert!(err.contains(needle), "缺「{needle}」：\n{err}");
    }
}

/// [`FAKE_LOCKS`] 的 `direct_include` 里再加一处 `include_str!("app.rs")`（第 29 行；审阅方 @3ca1fbe6 实验 (a)
/// 的写法：在已登记的用例里多读一个源文件）。
fn fake_locks_with_extra_site() -> String {
    let anchor = "assert!(include_str!(\"direct.rs\").contains('x'));";
    assert!(FAKE_LOCKS.contains(anchor));
    FAKE_LOCKS.replace(
        anchor,
        &format!("{anchor}\n        assert!(include_str!(\"app.rs\").contains('x'));"),
    )
}

#[test]
fn source_lock_guard_rejects_extra_sites_in_a_listed_case() {
    let src = fake_locks_with_extra_site();
    let tree = fake_tree(&[("crates/demo/src/lib.rs", src.as_str())]);
    // 总量基线已按 9 处给足，只看逐条登记数这一道
    let raised = "entries = 7\nsites = 9\n";
    let err = check_source_locks(&tree, &demo_allow(&FAKE_LOCK_CASES, ""), raised).unwrap_err();
    for needle in [
        "1 个已登记用例的源码读取站点比登记的多——只降不升",
        "  xtask/source-locks.d/demo.allow:3 crates/demo/src/lib.rs::direct_include：登记 1 处、实测 2 处\
         （第 28 行 include_str!、第 29 行 include_str!）",
    ] {
        assert!(err.contains(needle), "缺「{needle}」：\n{err}");
    }
    for absent in ["没登记", "悬空", "比登记的少", "总量超基线", "总量低于基线"]
    {
        assert!(!err.contains(absent), "不该有「{absent}」：\n{err}");
    }
    // 只上调总量基线不够；登记数与基线一起上调才绿
    let mut cases = FAKE_LOCK_CASES;
    cases[0].1 = 2;
    assert_eq!(
        check_source_locks(&tree, &demo_allow(&cases, ""), raised),
        Ok((7, 9))
    );
}

#[test]
fn source_lock_guard_wants_fewer_sites_written_back() {
    let tree = fake_tree(&[("crates/demo/src/lib.rs", FAKE_LOCKS)]);
    // through_reader_closure（片段第 6 行）实测 2 处，登记成 3 处；总量基线也跟着多写了 1 处
    let mut cases = FAKE_LOCK_CASES;
    cases[3].1 = 3;
    let err =
        check_source_locks(&tree, &demo_allow(&cases, ""), "entries = 7\nsites = 9\n").unwrap_err();
    for needle in [
        "1 个已登记用例的源码读取站点比登记的少——登记数只单向下降、始终等于实测，请回写",
        "  xtask/source-locks.d/demo.allow:6 crates/demo/src/lib.rs::through_reader_closure：登记 3 处、实测 2 处\
         ——把登记数回写成 2",
        "源码文本锁总量低于基线：实测 7 条 / 8 处，基线 7 条 / 9 处",
        "请把 xtask/source-locks.d/baseline.txt 回写成 entries = 7、sites = 8",
    ] {
        assert!(err.contains(needle), "缺「{needle}」：\n{err}");
    }
    for absent in ["没登记", "悬空", "比登记的多", "总量超基线"] {
        assert!(!err.contains(absent), "不该有「{absent}」：\n{err}");
    }
}

#[test]
fn source_lock_guard_holds_the_total_baseline() {
    let tree = fake_tree(&[("crates/demo/src/lib.rs", FAKE_LOCKS)]);
    let allow = demo_allow(&FAKE_LOCK_CASES, "");
    // 逐条都对得上，但条目与站点总量超了基线（新增登记没上调基线）：红
    let err = check_source_locks(&tree, &allow, "entries = 6\nsites = 7\n").unwrap_err();
    assert!(
        err.contains(
            "源码文本锁总量超基线：实测 7 条 / 8 处，基线 6 条 / 7 处\
             （xtask/source-locks.d/baseline.txt）——只降不升"
        ),
        "{err}"
    );
    for absent in ["没登记", "悬空", "比登记的", "格式"] {
        assert!(!err.contains(absent), "不该有「{absent}」：\n{err}");
    }
    // 条目数没超、站点总数超了也红；一升一降仍算超
    for baseline in ["entries = 7\nsites = 7\n", "entries = 8\nsites = 7\n"] {
        let err = check_source_locks(&tree, &allow, baseline).unwrap_err();
        assert!(
            err.contains("源码文本锁总量超基线：实测 7 条 / 8 处"),
            "{err}"
        );
    }
    // 基线写高了：红，并提示回写
    let err = check_source_locks(&tree, &allow, "entries = 8\nsites = 8\n").unwrap_err();
    assert!(
        err.contains("总量低于基线") && err.contains("回写成 entries = 7、sites = 8"),
        "{err}"
    );
    // 基线自身的格式：重复、缺行
    let err = check_source_locks(&tree, &allow, "entries = 7\nentries = 7\n").unwrap_err();
    for needle in [
        "xtask/source-locks.d/baseline.txt:2 重复的 entries",
        "xtask/source-locks.d/baseline.txt 缺 `entries = …` 或 `sites = …` 行",
    ] {
        assert!(err.contains(needle), "缺「{needle}」：\n{err}");
    }
}

#[test]
fn production_code_drops_test_items_and_test_only_files() {
    let lib = "pub fn live() {}\n\
               #[cfg(test)]\nmod wiring_tests;\n\
               #[cfg(test)]\n#[path = \"demo_lock_tests.rs\"]\nmod lock_tests;\n\
               mod gated;\nmod engine;\n\
               #[cfg(all(test, windows))]\nmod tests {\n    fn gone_a() {}\n}\n\
               #[test]\nfn gone_b() {}\n\
               pub struct S {\n    #[cfg(test)]\n    probe: u8,\n}\n\
               pub fn after() {}\n";
    let prod = production_code(&fake_tree(&[
        ("crates/demo/src/lib.rs", lib),
        (
            "crates/demo/src/wiring_tests.rs",
            "mod deeper;\nfn gone_c() {}\n",
        ),
        ("crates/demo/src/wiring_tests/deeper.rs", "fn gone_d() {}\n"),
        ("crates/demo/src/demo_lock_tests.rs", "fn gone_e() {}\n"),
        (
            "crates/demo/src/gated.rs",
            "#![cfg(test)]\nfn gone_f() {}\n",
        ),
        (
            "crates/demo/src/engine.rs",
            "pub fn tick() {}\n#[cfg(test)]\nmod tests;\n",
        ),
        ("crates/demo/src/engine/tests.rs", "fn gone_g() {}\n"),
    ]));
    let paths: Vec<&str> = prod.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        ["crates/demo/src/lib.rs", "crates/demo/src/engine.rs"]
    );
    let code = &prod[0].1;
    for kept in ["pub fn live()", "pub struct S {", "pub fn after()"] {
        assert!(code.contains(kept), "{kept}：\n{code}");
    }
    for gone in ["gone_a", "gone_b", "probe"] {
        assert!(!code.contains(gone), "{gone}：\n{code}");
    }
}

/// 只有 `crates/demo/src/lib.rs` 一个文件的生产代码视图。
fn demo_production(src: &str) -> Vec<(String, String)> {
    production_code(&fake_tree(&[("crates/demo/src/lib.rs", src)]))
}

#[test]
fn interval_lint_wants_the_setter_as_the_next_statement() {
    let good = "fn f() {\n    let mut t =\n        tokio::time::interval(d);\n    // 注释不算语句\n    \
                t.set_missed_tick_behavior(Skip);\n    let mut p = time::interval_at(s, d);\n    \
                p.set_missed_tick_behavior(Delay);\n}\n\
                #[cfg(test)]\nmod tests {\n    fn t() {\n        let _x = tokio::time::interval(d);\n    }\n}\n";
    assert_eq!(interval_violations(&demo_production(good)), (2, Vec::new()));
    let forgot = "fn f() {\n    let mut t = tokio::time::interval(d);\n    loop {}\n}\n";
    let other = "fn f() {\n    let mut a = tokio::time::interval(d);\n    b.set_missed_tick_behavior(Skip);\n}\n";
    let unbound = "fn f() {\n    spawn(tokio::time::interval(d));\n}\n";
    for (src, needle) in [
        (forgot, "lib.rs:2 `t` 的下一条语句"),
        (other, "lib.rs:2 `a` 的下一条语句"),
        (unbound, "lib.rs:2 计时器没绑定到变量"),
    ] {
        let (checked, bad) = interval_violations(&demo_production(src));
        assert_eq!((checked, bad.len()), (1, 1), "{src}\n{bad:?}");
        assert!(bad[0].contains(needle), "{bad:?}");
    }
}

#[test]
fn hotkey_plugin_lint_confines_the_plugin_to_its_backend() {
    let good = "impl HotkeyBackend for PluginBackend {\n    fn unregister(&self, s: S) {\n        \
                self.app.global_shortcut().unregister(s);\n    }\n}\n\
                #[cfg(test)]\nmod tests {\n    fn t(app: &App) {\n        app.global_shortcut().unregister_all();\n    }\n}\n";
    assert_eq!(
        hotkey_plugin_violations(&demo_production(good)),
        (1, Vec::new())
    );
    let bad = "fn reset(app: &App) {\n    app.global_shortcut().unregister_all();\n}\n";
    let (checked, found) = hotkey_plugin_violations(&demo_production(bad));
    assert_eq!((checked, found.len()), (1, 2), "{found:?}");
    assert!(
        found
            .iter()
            .any(|l| l.contains("lib.rs:2 调了 unregister_all")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|l| l.contains("lib.rs:2 global_shortcut() 不在")),
        "{found:?}"
    );
}

#[test]
fn guard_main_lint_checks_main_thread_callbacks() {
    let good = "fn wire(win: W, b: B) {\n    win.on_window_event(move |event| {\n        // 注释\n        \
                crate::supervise::guard_main(\"窗口\", || on(event));\n    });\n    \
                b.on_menu_event(|app, e| supervise::guard_main(\"菜单\", || menu(app, e)));\n    \
                b.on_page_load(|w, p| {\n        if p.started() {\n            guard_main(\"页面\", || load(w));\n        }\n    });\n}\n";
    assert_eq!(
        guard_main_violations(&demo_production(good)),
        (3, Vec::new())
    );
    let bad = "fn wire(win: W, b: B) {\n    win.on_window_event(move |event| {\n        log(&event);\n        \
               guard_main(\"迟了\", || on(event));\n    });\n    b.on_page_load(|w, p| load(w, p));\n}\n";
    let (checked, found) = guard_main_violations(&demo_production(bad));
    assert_eq!((checked, found.len()), (2, 2), "{found:?}");
    assert!(
        found[0].contains("lib.rs:2 on_window_event(… 回调体不以 guard_main( 开头"),
        "{found:?}"
    );
    assert!(
        found[1].contains("lib.rs:6 on_page_load(… 回调里没有 guard_main("),
        "{found:?}"
    );
}

// ── WP-2C P0-2：hm-domain 的纯度边界与 hm-ui 的体积边界（只读 Cargo.toml / clippy.toml，不读 `.rs`，不算源码锁）──

/// 一份 Cargo.toml 里各依赖表的依赖名：表头（`dependencies`、`dev-dependencies`、`build-dependencies`、
/// `target.'cfg(…)'.dependencies`）→ 依赖名。`[dependencies.x]` 子表写法记在 `dependencies` 下；
/// 改名依赖（`x = { package = "y", … }`）按真实包名 `y` 记，换个别名绕不过白名单。行尾 `#` 注释先去掉。
fn dependency_tables(cargo_toml: &str) -> BTreeMap<String, BTreeSet<String>> {
    let table = re(r"^\[((?:target\..+\.)?(?:dev-|build-)?dependencies)\]$");
    let sub_table = re(r"^\[((?:target\..+\.)?(?:dev-|build-)?dependencies)\.([\w-]+)\]$");
    let key = re(r"^([\w-]+)\s*(?:\.\s*workspace\s*)?=");
    let package = re(r#"\bpackage\s*=\s*"([\w-]+)""#);
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for raw in cargo_toml.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            current = None;
            if let Some(c) = table.captures(line) {
                current = Some(c[1].to_string());
            } else if let Some(c) = sub_table.captures(line) {
                out.entry(c[1].to_string())
                    .or_default()
                    .insert(c[2].to_string());
            }
            continue;
        }
        let Some(header) = &current else { continue };
        if let Some(c) = key.captures(line) {
            let name = package
                .captures(line)
                .map_or_else(|| c[1].to_string(), |p| p[1].to_string());
            out.entry(header.clone()).or_default().insert(name);
        }
    }
    out
}

/// WP-2C P0-2（方案 §2.3 第 3 条）：hm-domain 的非 dev 依赖只许这 6 个——tokio / tauri / reqwest / hm-data /
/// hm-memory 进不来，它就碰不到异步运行时、窗口、网络与数据层 IO；`std::fs` / `std::net` / `std::thread`
/// 另由 `crates/hm-domain/clippy.toml` 拦。A10 起 crates/ 下不许新增源码文本锁，所以不扫 hm-domain 的 `.rs`。
#[test]
fn hm_domain_dependencies_stay_on_the_allowlist() {
    const ALLOWED: [&str; 6] = [
        "hm-contract",
        "hm-core",
        "serde",
        "serde_json",
        "indexmap",
        "regex",
    ];
    let tables = dependency_tables(&read("crates/hm-domain/Cargo.toml"));
    // 解析器自检：两个工作区 crate 必须读得到，否则下面的断言可能是假绿
    let deps = tables.get("dependencies").cloned().unwrap_or_default();
    for name in ["hm-contract", "hm-core"] {
        assert!(
            deps.contains(name),
            "[dependencies] 没读到 {name}：{deps:?}"
        );
    }
    for (table, names) in &tables {
        if table.ends_with("dev-dependencies") {
            continue;
        }
        let extra: Vec<&String> = names
            .iter()
            .filter(|n| !ALLOWED.contains(&n.as_str()))
            .collect();
        assert!(
            extra.is_empty(),
            "crates/hm-domain/Cargo.toml [{table}] 有白名单外的依赖 {extra:?}（只许 {ALLOWED:?}；\
             要 IO / 线程 / 窗口的逻辑留在 hm-app）"
        );
    }
    // 解析口径自检：`.workspace` 写法、行尾注释、改名依赖、子表、target 表、dev 表
    let sample = "[package]\nname = \"x\"\n\n[dependencies]\nserde.workspace = true # tokio = \"1\"\n\
                  net = { package = \"reqwest\", version = \"0.13\" }\n\n[dependencies.tauri]\nversion = \"2\"\n\n\
                  [target.'cfg(windows)'.dependencies]\ntokio = \"1\"\n\n[dev-dependencies]\nhm-data = { path = \"../hm-data\" }\n";
    let parsed: Vec<(String, Vec<String>)> = dependency_tables(sample)
        .into_iter()
        .map(|(t, n)| (t, n.into_iter().collect()))
        .collect();
    let owned = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        parsed,
        [
            (
                "dependencies".to_string(),
                owned(&["reqwest", "serde", "tauri"])
            ),
            ("dev-dependencies".to_string(), owned(&["hm-data"])),
            (
                "target.'cfg(windows)'.dependencies".to_string(),
                owned(&["tokio"])
            ),
        ]
    );
}

/// WP-2C P0-2（方案 §2.3 第 6 条、§5「体积」）：hm-ui（WASM 渲染层）不得依赖 hm-domain，宿主业务规则不进 wasm 包。
/// 顺着 hm-ui 的工作区内依赖（`crates/<名>/Cargo.toml` 存在的那些）逐层往下找，间接依赖也算；
/// hm-ui 自己的 dev 依赖也查，下游 crate 的 dev 依赖不参与 hm-ui 的构建，不跟。
#[test]
fn hm_ui_never_depends_on_hm_domain() {
    let crates_dir = root().join("crates");
    let mut seen = BTreeSet::new();
    let mut pending = vec!["hm-ui".to_string()];
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let manifest = util::read_text(&crates_dir.join(&name).join("Cargo.toml")).unwrap();
        for (table, names) in dependency_tables(&manifest) {
            if name != "hm-ui" && table.ends_with("dev-dependencies") {
                continue;
            }
            pending.extend(
                names
                    .into_iter()
                    .filter(|n| crates_dir.join(n).join("Cargo.toml").is_file()),
            );
        }
    }
    // 自检：hm-ui 经 hm-contract 取契约类型，走不到它说明解析失灵、下面那条是假绿
    assert!(seen.contains("hm-contract"), "从 hm-ui 只走到 {seen:?}");
    assert!(
        !seen.contains("hm-domain"),
        "hm-ui 的依赖链里出现了 hm-domain：{seen:?}（宿主业务规则不得进 wasm 包）"
    );
}

/// WP-2C P0-2：clippy 只认离 crate 最近的那份 clippy.toml、不与上层合并。hm-domain 自带一份（纯度守卫），
/// 它必须逐项带上根目录 clippy.toml 的配置——否则根目录改 msrv / 复杂度阈值时 hm-domain 悄悄停在旧值；
/// 同时确认禁用项真的在（`std::fs` / `std::net` / `std::thread` 各抽查几个）。
#[test]
fn hm_domain_clippy_toml_carries_the_root_config() {
    let kv = re(r"^([\w-]+)\s*=\s*(.+?)\s*$");
    let entries = |text: &str| -> BTreeMap<String, String> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| kv.captures(l))
            .map(|c| (c[1].to_string(), c[2].to_string()))
            .collect()
    };
    let root_cfg = entries(&read("clippy.toml"));
    // 解析器自检：根目录那份至少有 msrv 与复杂度阈值
    for key in ["msrv", "cognitive-complexity-threshold"] {
        assert!(
            root_cfg.contains_key(key),
            "根目录 clippy.toml 没读到 {key}：{root_cfg:?}"
        );
    }
    let domain_text = read("crates/hm-domain/clippy.toml");
    let domain_cfg = entries(&domain_text);
    for (key, value) in &root_cfg {
        assert_eq!(
            domain_cfg.get(key),
            Some(value),
            "crates/hm-domain/clippy.toml 的 {key} 与根目录不同（根目录 = {value}）"
        );
    }
    for path in [
        "std::fs::read_to_string",
        "std::fs::write",
        "std::fs::File",
        "std::path::Path::exists",
        "std::net::TcpStream",
        "std::thread::spawn",
        "std::thread::Builder",
    ] {
        assert!(
            domain_text.contains(&format!("path = \"{path}\"")),
            "crates/hm-domain/clippy.toml 没禁 {path}"
        );
    }
}

// ── BLD-9：`test-support` 特性只在测试构建里打开（只读 Cargo.toml，不读 `.rs`，不算源码锁）─────────────────
//
// dead-pub-fns 与 mod-cycles 的 `cfg_test_line_mask` 把 `#[cfg(feature = "test-support")]` 门控的条目当测试代码。
// 这个口径成立的前提：该特性只在 dev-dependencies 里打开，不进 default、不被别的特性转开；根工作区 resolver ≥ 2
// （resolver 1 会把 dev-dependencies 打开的特性并进普通构建）。

/// Cargo.toml 里提到 `test-support` 的每一行：`(表头, 所属顶层键, 行号)`。表头取方括号里的原文（`[[test]]`
/// 记作 `test`）；跨行的数组 / 内联表归到起头那一行的键；行尾 `#` 注释先去掉。
fn test_support_mentions(cargo_toml: &str) -> Vec<(String, String, usize)> {
    let header = re(r"^\[\[?\s*([^\[\]]+?)\s*\]\]?$");
    let key = re(r#"^"?([\w.-]+)"?\s*="#);
    let mut out = Vec::new();
    let (mut table, mut current, mut depth) = (String::new(), String::new(), 0_i64);
    for (i, raw) in cargo_toml.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if depth == 0 {
            if let Some(c) = header.captures(line) {
                table = c[1].to_string();
                current.clear();
                continue;
            }
            if let Some(c) = key.captures(line) {
                current = c[1].to_string();
            }
        }
        depth += line.matches(['[', '{']).count() as i64 - line.matches([']', '}']).count() as i64;
        if line.contains("test-support") {
            out.push((table.clone(), current.clone(), i + 1));
        }
    }
    out
}

/// 一处 `test-support` 越界的原因，放行时为 None。dev-dependencies（含 target 限定表与子表写法）里打开、本包
/// `[features]` 里的定义（`test-support = [...]`，可再转开依赖的同名特性）放行；`[features]` 里别的特性（含
/// default）、普通 / 构建 / `[workspace.dependencies]` 依赖表里打开都算越界；其余表（`[package]`、`[[test]]` 的
/// required-features 等）不打开特性，不管。
fn test_support_violation(table: &str, key: &str) -> Option<&'static str> {
    if table == "features" {
        return match key {
            "test-support" => None,
            "default" => Some("进了 default，生产构建默认带上"),
            _ => Some("被别的特性转开，打开那个特性的构建也带上"),
        };
    }
    let deps = re(r"(?:^|\.)(?:(dev|build)-)?dependencies(?:\.[\w-]+)?$").captures(table)?;
    match deps.get(1).map(|m| m.as_str()) {
        Some("dev") => None,
        _ => Some("在非 dev 依赖表里打开，生产构建也带上"),
    }
}

/// BLD-9：`test-support` 只在 dev-dependencies（含 target 限定表）里打开、只在本包 `[features]` 里定义，
/// 根工作区 resolver ≥ 2。扫根目录、xtask 与 `crates/*` 的全部 Cargo.toml（含独立工作区 hm-ui / hm-browser）。
#[test]
fn test_support_feature_stays_in_dev_dependencies() {
    let resolver: u32 = re(r#"(?m)^resolver\s*=\s*"(\d+)""#)
        .captures(&read("Cargo.toml"))
        .expect("根 Cargo.toml 的 [workspace] 缺 resolver")[1]
        .parse()
        .unwrap();
    assert!(
        resolver >= 2,
        "根工作区 resolver = {resolver}：resolver 1 会把 dev-dependencies 打开的特性并进生产构建"
    );
    let mut manifests = vec!["Cargo.toml".to_string(), "xtask/Cargo.toml".to_string()];
    let mut members: Vec<String> = fs::read_dir(root().join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("Cargo.toml").is_file())
        .map(|p| {
            format!(
                "crates/{}/Cargo.toml",
                p.file_name().unwrap().to_string_lossy()
            )
        })
        .collect();
    members.sort();
    manifests.extend(members);
    let (mut allowed, mut bad) = (Vec::new(), Vec::new());
    for rel in &manifests {
        for (table, key, line) in test_support_mentions(&read(rel)) {
            match test_support_violation(&table, &key) {
                Some(why) => bad.push(format!("{rel}:{line} [{table}] {key}：{why}")),
                None => allowed.push((rel.clone(), table, key)),
            }
        }
    }
    // 解析器自检：hm-core 的特性定义与 hm-golden 的 dev 依赖必须认得出，否则下面那条可能是假绿
    for (rel, table, key) in [
        ("crates/hm-core/Cargo.toml", "features", "test-support"),
        ("crates/hm-golden/Cargo.toml", "dev-dependencies", "hm-core"),
    ] {
        assert!(
            allowed
                .iter()
                .any(|(r, t, k)| r == rel && t == table && k == key),
            "没认出 {rel} [{table}] {key}：{allowed:?}"
        );
    }
    assert!(
        bad.is_empty(),
        "test-support 只许在 dev-dependencies（含 target 限定表）里打开、在本包 [features] 里定义：\n{}",
        bad.join("\n")
    );

    // 解析口径自检：跨行数组与内联表、子表、target 表、workspace 依赖、[[test]] 的 required-features、注释与说明文字
    let sample = "[package]\nname = \"x\"\ndescription = \"test-support 只是说明\"\n\n\
                  [features]\ndefault = [\n  \"test-support\",\n]\ntest-support = [\"hm-core/test-support\"]\n\
                  fixtures = [\"test-support\"]\n\n\
                  [dependencies]\nhm-core = { path = \"../hm-core\", features = [\"test-support\"] } # 注释\n\n\
                  [dependencies.hm-data]\npath = \"../hm-data\"\nfeatures = [\"test-support\"]\n\n\
                  [target.'cfg(windows)'.dev-dependencies]\nhm-memory = { path = \"../hm-memory\", features = [\n  \
                  \"test-support\",\n] }\n\n\
                  [workspace.dependencies]\nhm-x = { path = \"x\", features = [\"test-support\"] }\n\n\
                  [[test]]\nname = \"t\"\nrequired-features = [\"test-support\"]\n\n\
                  [dev-dependencies]\n# hm-core = { features = [\"test-support\"] }\n\
                  hm-y = { path = \"y\", features = [\"test-support\"] }\n";
    let verdicts: Vec<(String, String, bool)> = test_support_mentions(sample)
        .into_iter()
        .map(|(table, key, _)| {
            let violated = test_support_violation(&table, &key).is_some();
            (table, key, violated)
        })
        .collect();
    let expected = [
        ("package", "description", false),
        ("features", "default", true),
        ("features", "test-support", false),
        ("features", "fixtures", true),
        ("dependencies", "hm-core", true),
        ("dependencies.hm-data", "features", true),
        ("target.'cfg(windows)'.dev-dependencies", "hm-memory", false),
        ("workspace.dependencies", "hm-x", true),
        ("test", "required-features", false),
        ("dev-dependencies", "hm-y", false),
    ]
    .map(|(t, k, v)| (t.to_string(), k.to_string(), v));
    assert_eq!(verdicts, expected);
}
