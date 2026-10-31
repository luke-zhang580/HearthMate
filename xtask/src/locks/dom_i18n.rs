//! `src/test/domI18n.test.ts`（宿主 HTML 的结构契约 + 文案键集合，FINAL-SPEC v1.1 §9.2）的平移，按
//! prep/r15-del-main-ts 之后的 13 条。
//!
//! 文案（`locales/*.json`）与 `icons.svg` 的断言原样平移。读 TS 宿主页 `src/renderer/overlay.html` / TS 渲染层的
//! 几条在批 5 之后改锚 hm-ui（悬浮层 DOM / 类名与 TS 1:1）：
//! - 图标：`overlay.html` 的 `<use href="#i-*">` 与 TS 源码里的 `#i-*` 字面量 → hm-ui 源码（`view!` 与字符串字面量）
//!   与两份 trunk 页；内联 sprite 与 `icons.svg` 同步那一半随 `sync-icons.mjs` 退场——hm-ui 页面不内联 sprite，
//!   `boot.rs` 运行期读 `icons.svg` 注入，改锁这一点；
//! - 第 2 档悬浮层宿主节点 → hm-ui 悬浮层组件源码；EN-17 CSP → hm-ui 两份 trunk 页的 CSP meta；
//! - 战棋种族白名单 `shared/bgTribes.ts` → 宿主真源 `crates/hm-core/src/bg/tribes.rs` 的 `BG_TRIBE_RACES`。
//!
//! 不迁的两条见 `docs/rust/ts-test-ledger.md`：`[data-i18n]` 节点无子元素（hm-ui 不按 `data-i18n` 回写 textContent，
//! 机制随 TS 退场）、`data-i18n*` 引用的键存在（hm-ui 已有 `source_gate_tests.rs` 的同口径门禁）。

use std::collections::BTreeSet;

use super::{files_with_ext, locale, read, read_raw, rust_lex, rust_sources, rust_str_list, text};
use crate::util::{js_re, read_text};

/// 文案总键数下限（IR-G2-06：「下限」而非等值；与 TS `EXPECTED_I18N_KEYS` 同值，S2 删 TS 前两处一起回填）。
const EXPECTED_I18N_KEYS: usize = 1841;

/// domI18n「zh-CN 与 en-US 键集合完全一致，且总数不低于合并后回填的下限」
#[test]
fn locale_key_sets_equal_and_above_floor() {
    let zh = locale("zh-CN");
    let en = locale("en-US");
    let missing_en: Vec<&String> = zh.keys().filter(|k| !en.contains_key(*k)).collect();
    assert!(missing_en.is_empty(), "en-US 缺键：{missing_en:?}");
    let missing_zh: Vec<&String> = en.keys().filter(|k| !zh.contains_key(*k)).collect();
    assert!(missing_zh.is_empty(), "zh-CN 缺键：{missing_zh:?}");
    // 两个键集合相等已由上面两条证明；这里只核对总数不低于下限（避免并行包各自加键时在数字上冲突）
    assert!(
        zh.len() >= EXPECTED_I18N_KEYS,
        "文案键数从 {EXPECTED_I18N_KEYS} 降到了 {}——像是漏合并或误删了一批键",
        zh.len()
    );
    // 值不得为空串 / 非字符串
    for (lang, dict) in [("zh-CN", &zh), ("en-US", &en)] {
        let bad: Vec<&String> = dict
            .iter()
            .filter(|(_, v)| v.as_str().is_none_or(str::is_empty))
            .map(|(k, _)| k)
            .collect();
        assert!(bad.is_empty(), "{lang} 有空值键：{bad:?}");
    }
}

/// domI18n「战棋种族白名单每一族都有 race.* 文案键（缺键时随从池 chip 走 tEnum 回退）」
#[test]
fn every_bg_tribe_has_race_copy() {
    // 白名单真源：宿主 hm-core（TS shared/bgTribes.ts 是它的镜像，随批 5 删除）
    let races = rust_str_list(
        &read("crates/hm-core/src/bg/tribes.rs"),
        "pub const BG_TRIBE_RACES:",
        "战棋种族白名单",
    );
    assert!(!races.is_empty(), "扫描面非空");
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        let missing: Vec<&String> = races
            .iter()
            .filter(|r| !dict.contains_key(&format!("race.{r}")))
            .collect();
        assert!(missing.is_empty(), "{lang} 缺 race.* 键：{missing:?}");
    }
    assert_eq!(text(&locale("zh-CN"), "race.ABERRATION"), "畸变");
    assert_eq!(text(&locale("en-US"), "race.ABERRATION"), "Aberration");
}

/// domI18n「破坏性动作只确认一遍：清除战绩没有原生对话框的文案键」
#[test]
fn clear_matches_confirms_once() {
    // 确认只在 modal 里做（UI 规范 §4.3），原生框那组键随之删除；键一旦回来，就说明某一侧又加回了第二道确认框
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        let revived: Vec<&String> = dict
            .keys()
            .filter(|k| k.starts_with("dialog.clearMatches."))
            .collect();
        assert!(
            revived.is_empty(),
            "{lang} 又出现了原生确认框的文案键：{revived:?}"
        );
        assert!(
            !text(&dict, "modal.clearMatches.body").is_empty(),
            "{lang} 缺 modal.clearMatches.body"
        );
    }
    // 备份与回滚口径从原生框的 detail 搬进了 modal 正文，不能只剩一句「将删除全部对局记录」
    assert!(js_re("备份|回滚").is_match(text(&locale("zh-CN"), "modal.clearMatches.body")));
    assert!(js_re(r"(?i)back(ed)? up|rolls back")
        .is_match(text(&locale("en-US"), "modal.clearMatches.body")));
}

/// domI18n「IR-E-20：英文界面「普通模式」不再借用与「悬浮层展示档位 / 标准赛制」相同的 Standard」
#[test]
fn ir_e_20_normal_mode_not_named_standard() {
    let en = locale("en-US");
    let normal = text(&en, "onboard.uiMode.normal");
    assert_ne!(normal, "Standard");
    assert_ne!(normal, text(&en, "settings.overlayDensity.standard"));
    assert_ne!(normal, text(&en, "ft.FT_STANDARD"));
}

/// domI18n「UI 升级新增的文案分组都在（每组抽查，防整组漏收）」
#[test]
fn ui_upgrade_copy_groups_present() {
    let zh = locale("zh-CN");
    let en = locale("en-US");
    // §10 新增文案表里每个前缀各抽一个代表键
    for key in [
        "onboard.title",
        "onboard.step.hsPath",
        "onboard.uiMode.normal",
        "status.hero.ok",
        "status.health.ok",
        "status.readiness",
        "act.restarted",
        "act.goSettings",
        "tools.adjust",
        "tools.lockedToast",
        "legend.title",
        "skin.preset.slate.name",
        "toast.imported",
        "modal.confirm",
        "modal.cancel",
        "modal.hotkeyClear.title",
        "modal.hotkeyClear.bodyFor",
        "skin.baseAuto",
        "waiting.title",
        "matches.filterMore",
        "matches.clearFilters",
        "deck.matchupTitle",
        "arena.loadMoreRuns",
        "overlay.secretHint",
        "state.lowSample",
        "settings.group.appearance",
        "settings.hotkeyCapture",
    ] {
        assert!(!text(&zh, key).is_empty(), "zh-CN 缺 {key}");
        assert!(!text(&en, key).is_empty(), "en-US 缺 {key}");
    }
    // 九个内置预设的名字与描述都要成对（§7.3）
    for id in [
        "slate",
        "ink",
        "charcoalGold",
        "deepSea",
        "ivory",
        "highContrast",
        "colorblind",
        "streamer",
        "photo",
    ] {
        assert!(
            !text(&zh, &format!("skin.preset.{id}.name")).is_empty(),
            "zh-CN 缺 skin.preset.{id}.name"
        );
        assert!(
            !text(&zh, &format!("skin.preset.{id}.desc")).is_empty(),
            "zh-CN 缺 skin.preset.{id}.desc"
        );
    }
}

/// domI18n「页头与侧栏同名（§10 末段：nav 与 *.title 值统一）」
#[test]
fn page_titles_match_nav_labels() {
    for lang in ["zh-CN", "en-US"] {
        let d = locale(lang);
        for (nav, title) in [
            ("nav.status", "status.title"),
            ("nav.deck", "deck.title"),
            ("nav.matches", "matches.title"),
            ("nav.arena", "arena.title"),
            ("nav.settings", "settings.title"),
        ] {
            assert_eq!(d.get(title), d.get(nav), "{lang}：{title} 应与 {nav} 同值");
        }
    }
}

/* ───────────────────────── 图标 sprite ───────────────────────── */

const ICONS: &str = "src/renderer/icons.svg";

/// sprite 里全部 `<symbol id="i-*">`（按出现顺序，含重复）。
fn symbol_ids(svg: &str) -> Vec<String> {
    js_re(r#"<symbol\s+id="(i-[a-z0-9-]+)""#)
        .captures_iter(svg)
        .map(|c| c[1].to_string())
        .collect()
}

/// domI18n「icons.svg：symbol id 唯一，且覆盖规范 §2.4 的 68 枚清单」
#[test]
fn icons_svg_symbols_unique_and_cover_spec_list() {
    let ids = symbol_ids(&read_raw(ICONS));
    assert!(
        ids.len() >= 68,
        "sprite 只有 {} 枚 symbol，低于规范 §2.4 的 68 枚",
        ids.len()
    );
    let set: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    assert_eq!(set.len(), ids.len(), "symbol id 有重复");
    // §2.4 清单里每组抽查（导航 6 / 状态 7 / 动作 / 工具 / 炉石语义 / 其他）
    for id in [
        "i-status",
        "i-deck",
        "i-library",
        "i-matches",
        "i-arena",
        "i-settings",
        "i-ok-f",
        "i-warn-f",
        "i-err-f",
        "i-info-f",
        "i-sample-f",
        "i-unknown",
        "i-loading",
        "i-play",
        "i-refresh",
        "i-folder",
        "i-download",
        "i-trash",
        "i-search",
        "i-close",
        "i-chevron-down",
        "i-eye",
        "i-eye-off",
        "i-pin",
        "i-lock",
        "i-drag",
        "i-resize",
        "i-reset",
        "i-filter",
        "i-more",
        "i-sliders",
        "i-layers",
        "i-sparkle",
        "i-gift",
        "i-forge",
        "i-steal",
        "i-buff",
        "i-link",
        "i-star-f",
        "i-diamond-f",
        "i-brush-f",
        "i-sword",
        "i-shield",
        "i-spell",
        "i-mana",
        "i-heart-f",
        "i-timer",
        "i-question",
        "i-note",
        "i-arrow-right-f",
        "i-tier",
        "i-undo",
        "i-opacity",
        "i-text-size",
        "i-scale",
        "i-minion",
        "i-face",
    ] {
        assert!(set.contains(id), "icons.svg 缺 §2.4 清单里的 {id}");
    }
}

/// hm-ui 两份 trunk 页（相对仓库根）。
const HM_UI_PAGES: [&str; 2] = ["crates/hm-ui/index.html", "crates/hm-ui/overlay.html"];

/// domI18n「宿主 HTML 引用的每个 #i-* 都能解析到 symbol；sprite 与 icons.svg 同步」。改锚 hm-ui：`view!` 里的
/// `<use href="#i-*">` 都能解析；sprite 不再内联副本（无从漂移），由 `boot.rs` 运行期读 `icons.svg` 注入。
#[test]
fn host_use_refs_resolve_and_sprite_comes_from_icons_svg() {
    let ids: BTreeSet<String> = symbol_ids(&read_raw(ICONS)).into_iter().collect();
    for rel in HM_UI_PAGES {
        assert!(
            !read_raw(rel).contains("<!-- icons:start"),
            "{rel} 又内联了一份 sprite（会与 icons.svg 漂移；hm-ui 由 boot.rs 运行期注入）"
        );
    }
    assert!(
        js_re(r#"fetch_text\("\./icons\.svg""#).is_match(&read("crates/hm-ui/src/boot.rs")),
        "boot.rs 不再从 icons.svg 注入 sprite"
    );
    let use_ref = js_re(r##"<use\s+href="#(i-[a-z0-9-]+)""##);
    let mut texts: Vec<String> = HM_UI_PAGES.into_iter().map(read_raw).collect();
    texts.push(rust_lex(&rust_sources("crates/hm-ui/src")).code);
    let used: Vec<String> = texts
        .iter()
        .flat_map(|t| use_ref.captures_iter(t).map(|c| c[1].to_string()))
        .collect();
    let missing: BTreeSet<&String> = used.iter().filter(|id| !ids.contains(*id)).collect();
    assert!(missing.is_empty(), "hm-ui 引用了不存在的图标：{missing:?}");
    assert!(
        used.len() > 20,
        "渲染层一共只引用了 {} 处图标，扫描不作数",
        used.len()
    );
}

/// domI18n「渲染层 TS 里写死的 #i-* 也都存在（<use href> 与 setAttribute 两种写法）」。改锚 hm-ui：只在代码里的
/// 字符串字面量中找（注释里的写法示例不算），两种写法 `"#i-x"` 与传给图标助手的裸 id `"i-x"`。
#[test]
fn renderer_icon_literals_exist() {
    let ids: BTreeSet<String> = symbol_ids(&read_raw(ICONS)).into_iter().collect();
    let files = files_with_ext("crates/hm-ui/src", "rs");
    assert!(
        files.len() > 20,
        "只收集到 {} 个渲染层源码文件，扫描不作数",
        files.len()
    );
    let literal = js_re("['\"`]#?(i-[a-z0-9-]+)['\"`]");
    let root = super::root();
    let mut missing = Vec::new();
    let mut scanned = 0;
    for path in files {
        let src = read_text(&path).unwrap_or_else(|err| panic!("{}：{err}", path.display()));
        let code = rust_lex(&src).code;
        for c in literal.captures_iter(&code) {
            scanned += 1;
            if !ids.contains(&c[1]) {
                missing.push(format!(
                    "{}: #{}",
                    crate::util::rel_slash(&root, &path),
                    &c[1]
                ));
            }
        }
    }
    // 零匹配守卫：注释剥离写坏了会把整份源码吃掉，扫描随之静默全绿
    assert!(
        scanned > 20,
        "渲染层里只扫到 {scanned} 处 i-* 图标字面量，扫描不作数"
    );
    assert!(
        missing.is_empty(),
        "渲染层引用了不存在的图标：\n{}",
        missing.join("\n")
    );
}

/* ───────────────────────── 第 2 档新节点存在 ───────────────────────── */

/// domI18n「第 2 档新增的悬浮层宿主节点都在（TS 侧全部按「缺节点就跳过」降级，少一个就是静默失效；主窗节点 r15 起
/// 归 hm-ui）」。改锚 hm-ui 悬浮层组件源码（批 5 之后的唯一宿主）。
#[test]
fn tier_2_overlay_host_nodes_present() {
    let overlay = rust_sources("crates/hm-ui/src/overlay");
    for cls in [
        "panel-title-row",
        "panel-sub-row",
        "panel-tools",
        "tools-pop",
        "alert-line",
        "waiting-card",
        "counter-more",
        "resize-grip",
        "klass-dot",
    ] {
        assert!(overlay.contains(cls), "hm-ui 悬浮层缺 .{cls}");
    }
}

/// domI18n「EN-17：宿主 HTML 的 CSP 不再放行 file:（Tauri 下皮肤底图经 convertFileSrc 走 asset 协议）」。改锚 hm-ui
/// 两份 trunk 页（装配后与 tauri.conf.json 的 CSP 逐字相同由 stage-tauri 锁住）。
#[test]
fn en_17_host_csp_has_no_file_scheme() {
    let meta = js_re(r#"content="([^"]*img-src[^"]*)""#);
    let img_src = js_re("img-src([^;]*)");
    let file = js_re(r"(^|[\s;])file:");
    for rel in HM_UI_PAGES {
        let html = read_raw(rel);
        let csp = meta
            .captures(&html)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| panic!("{rel} 缺 CSP meta"));
        let img = img_src
            .captures(&csp)
            .map_or(String::new(), |c| c[1].to_string());
        assert!(img.contains("data:"), "{rel} 的 img-src 丢了 data:");
        // file:// 在 Tauri 页面源下本就被 webview 按跨源拦截，留着只是多开一个口子
        assert!(!file.is_match(&csp), "{rel} 的 CSP 不该再放行 file:");
    }
}
