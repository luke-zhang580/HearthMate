//! 测试专用（r15-xtask-finish）：从 `src/test/*.test.ts` 迁来的 8 条与 TS 无关的仓库锁。
//!
//! 它们读的是 Rust 源码、`Cargo.toml`、docs 与配置，只是用例当初写在 TS 里；删 `src/test` 之前必须先迁到
//! cargo 这一侧，否则就是静默丢锁（`docs/rust/ts-test-ledger.md` §6.2-1）。逐条对应：
//!
//! | 用例 | 原 TS 用例 |
//! | --- | --- |
//! | `ipc_command_count_and_event_list_match_docs` | toolchainConfig「IR2-A-09」 |
//! | `counter_mode_sanitizer_has_a_single_definition` | toolchainConfig「IR2-B-02」 |
//! | `ipc_commands_stay_typed` | toolchainConfig「IR2-A-04」（Rust 那一半；`types.d.ts` 那句随 TS 删） |
//! | `workspace_allow_lints_are_on_and_inherited` | rustLintAttrs「IR-G2-04-r1：工作区开着两条 allow lint」 |
//! | `system_proxy_uses_winhttp` | proxyPacHint「IR2-D-02：宿主真的接了 WinHTTP」 |
//! | `cargo_config_has_no_rustflags` | uiSizeBudget「R12-X1：映射经环境变量传」 |
//! | `bundling_stages_the_frontend` | buildManifest「C3-21」（改锁 `tauri.conf.json` 的 `before*Command`，npm / xtask 两种写法都认） |
//! | `cross_build_never_accepts_the_sdk_license` | installerHardening「E1-16」（改锁 xtask `cross_win.rs`，JS 版还在时一并查） |
//!
//! 另有一条新锁 `deny_toml_follows_the_license_policy`（r15 U6）：cargo-deny 的许可证白名单与 cargo-about 的
//! accepted 逐条相同、CI 的 deps-audit 作业对两份 Cargo.lock 都跑。
//!
//! 新文件放在 `xtask/src/` 下而不是 `xtask/tests/`：后者是 r15-css-locks 的领地；锁只读仓库文本，不需要集成测试的形态。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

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

/// IR2-A-09：docs/rust 的命令数 = IPC_COMMANDS 长度，事件清单 = 宿主实际发射的全部通道。
#[test]
fn ipc_command_count_and_event_list_match_docs() {
    let commands = read("crates/hm-app/src/ipc/commands.rs");
    let declared = declared_ipc_commands();
    let listed = re(r#"(?m)^\s*"[a-z_]+","#)
        .find_iter(&commands[commands.find("IPC_COMMANDS").unwrap()..])
        .count();
    assert_eq!(listed, declared, "IPC_COMMANDS 的声明长度与条目数不一致");
    assert!(declared >= 60, "只数到 {declared} 条命令，解析口径可能坏了");

    // docs/rust/02 §2：标题条数 = 表格各模块条数之和 = IPC_COMMANDS 长度
    let assembly = read("docs/rust/02-装配现状与出包.md");
    let title: usize = re(r"(?m)^## 2\. (\d+) 条命令的落地状态$")
        .captures(&assembly)
        .expect("docs/rust/02 缺「## 2. N 条命令的落地状态」")[1]
        .parse()
        .unwrap();
    assert_eq!(title, declared);
    let section = &assembly[assembly.find("## 2. ").unwrap()..assembly.find("## 3. ").unwrap()];
    let rows: Vec<usize> = re(r"(?m)^\| `ipc/[a-z_]+\.rs`\s*\|\s*(\d+) \|")
        .captures_iter(section)
        .map(|c| c[1].parse().unwrap())
        .collect();
    assert!(rows.len() >= 9, "§2 表格只解析出 {} 行", rows.len());
    assert_eq!(
        rows.iter().sum::<usize>(),
        declared,
        "docs/rust/02 §2 表格各模块条数之和应等于 IPC_COMMANDS 长度"
    );
    assert!(section.contains(&format!("合计 {declared} 条")));

    // docs/rust/00 §2.2：主进程 → 渲染层事件清单覆盖宿主实际发射的每个通道（通道名带数字：`i18n`）
    let mut sources = Vec::new();
    rust_sources(&root().join("crates/hm-app/src"), &mut sources);
    let channel_const = re(r#"pub const \w+_CHANNEL: &str = "([a-z0-9-]+)";"#);
    let emit = re(r#"emit_to_window\([^;]*?"([a-z0-9-]+)""#);
    let mut emitted = std::collections::BTreeSet::new();
    for (_, src) in &sources {
        for c in channel_const
            .captures_iter(src)
            .chain(emit.captures_iter(src))
        {
            emitted.insert(c[1].to_string());
        }
    }
    assert!(
        emitted.contains("overlay-peek") && emitted.len() >= 8,
        "{emitted:?}"
    );
    let arch = read("docs/rust/00-架构与阶段.md");
    let events_line = arch
        .lines()
        .find(|l| l.starts_with("- 主进程→渲染层事件："))
        .unwrap_or("");
    for ch in &emitted {
        assert!(
            events_line.contains(&format!("`{ch}`")),
            "docs/rust/00 §2.2 缺事件 {ch}"
        );
    }
    assert!(events_line.contains(&format!("共 {} 条", emitted.len())));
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
    let settings = read("crates/hm-app/src/settings.rs");
    assert!(settings.contains("hm_core::counters::sanitize_counter_modes(Some(value))"));
    assert!(
        re(r"SettingKind::CounterModes => counter_modes_setting_value\(value\)")
            .is_match(&settings)
    );
}

/// 已改为具名回包类型的命令（同 TS 版 `TYPED_COMMANDS`）：不许退回 `Result<Value, ()>`（改名 / 删除命令时同步这里）。
const TYPED_COMMANDS: [&str; 69] = [
    "get_archetype_matrix",
    "get_deck_stats",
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

/// `toml` 里某张表（`[header]` 一行到下一个 `[` 开头的行）的非空、非注释行（同 rust-lint-attrs.mjs 的 tomlTableLines）。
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
/// build.rs 告警。npm 与 xtask 两种写法都认（r15-del-ovl-ts 把 `before*Command` 改成 cargo xtask）。
#[test]
fn bundling_stages_the_frontend() {
    let conf: serde_json::Value =
        serde_json::from_str(&read("crates/hm-app/tauri.conf.json")).unwrap();
    let build_cmd = conf["build"]["beforeBuildCommand"].as_str().unwrap();
    let dev_cmd = conf["build"]["beforeDevCommand"]["script"]
        .as_str()
        .unwrap();
    let build_ui = re(r"^(?:npm run build:ui|cargo xtask build-ui)\b");
    let stage = re(r"^(?:npm run stage:tauri|cargo xtask stage-tauri)\b");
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
    // JS 版还在（去 npm 之前）时同样查一遍（原 TS 用例的口径）
    let js = root().join("scripts/cross-build-windows.mjs");
    if js.is_file() {
        let text = util::read_text(&js).unwrap();
        assert!(!re(r#"XWIN_ACCEPT_LICENSE\s*:\s*['"]"#).is_match(&text));
        assert!(!re(r"env\.XWIN_ACCEPT_LICENSE\s*=[^=]").is_match(&text));
        assert!(text.contains(LICENSE_URL));
    }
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

/// r15 U6：cargo-deny 的许可证白名单与 cargo-about 的 accepted 逐条相同（两处一起改），范围限出货平台、
/// 只审 advisories + licenses；CI 的 deps-audit 作业对根工作区与 hm-ui 各跑一遍。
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
    for line in ["exclude-dev = true", "ignore = true", "version = 2"] {
        assert!(
            deny.lines().any(|l| l.trim() == line),
            "deny.toml 缺 {line}"
        );
    }
    let workflow = read(".github/workflows/windows-verify.yml");
    assert!(workflow.contains("run: cargo deny --locked check advisories licenses"));
    assert!(workflow.contains(
        "run: cargo deny --locked --manifest-path crates/hm-ui/Cargo.toml check --config deny.toml advisories licenses"
    ));
    assert!(workflow.contains("tool: cargo-deny"));
}
