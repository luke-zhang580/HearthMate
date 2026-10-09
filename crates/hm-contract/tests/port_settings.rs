//! 批 3 末删 TS 前的单测平移（r13 w3-test-port）：设置页相关 TS 用例里**属于逻辑**、既有 Rust 用例还没逐条覆盖、
//! 又能在契约层（`hm_contract`）直接表达的断言。逐条映射见 `impl/r13/reports/w3-test-port.md`。
//!
//! - uiMode.test「模式判定一律写 !== expert —— 缺 state 时必须安全地落到普通」的数据面（Rust 里是枚举，缺省即普通）；
//! - uiMode.test 三条删除锁（helpLevel / 关键牌 / 记牌器统计区块）：扫描面从 `src/shared` + `src/renderer/src` 换成
//!   WASM 主窗（`crates/hm-ui`）与契约层源码，两份 locale、主窗样式表、图标 sprite 照扫；
//! - settingsR5Dom「IR-H-09：取色器回显实际生效底色」与 rendererSettingsRows「D2-01：点浅色后取色器回显新底色」：hm-ui
//!   的 `pages::settings::rows::bg_echo` 是私有函数，这里按它的组成链（`derive_simple` → `resolve_color`）断言；
//! - rendererSettingsRows「D1-09：英文界面下外观组的回退原因行与高级层校验消息是英文」的数据面（hm-ui
//!   `pages::settings::skin::resolve_live` 同链，私有）。

use std::path::{Path, PathBuf};

use hm_contract::skin::{
    base_switch_patch, derive_simple, preset_bg_color, resolve_color, skin_to_css_vars,
    validate_skin_str, SkinHost, SkinIssue, SkinIssueCode, SkinSettings, SkinTone,
};
use hm_contract::types::{AppSettings, SkinBase, SkinBgMode, SkinClassScheme, UiMode};
use serde_json::{json, Map, Value};

/* ───────────────────────── 公共工具 ───────────────────────── */

/// 仓库根（`crates/hm-contract` 向上两级）。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 读一份 locale（键 → 文案）。
fn locale(lang: &str) -> Map<String, Value> {
    let path = repo_root().join(format!("locales/{lang}.json"));
    let text = std::fs::read_to_string(&path).expect("读 locales");
    serde_json::from_str(&text).expect("locales 是 JSON 对象")
}

/// `skin.issue.<code>` 的模板。
fn template(dict: &Map<String, Value>, code: SkinIssueCode) -> &str {
    let key = format!("skin.issue.{}", code.as_str());
    dict.get(&key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("缺 {key}"))
}

/// TS `/[一-鿿]/`。
fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// 目录下（递归）指定扩展名的全部文件。
fn collect_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("读目录") {
        let path = entry.expect("目录项").path();
        if path.is_dir() {
            collect_files(&path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext) {
            out.push(path);
        }
    }
}

/// 纯色背景的皮肤设置（其余出厂）。
fn color_skin(preset: &str, base: SkinBase, bg: &str) -> SkinSettings {
    SkinSettings {
        skin_preset: preset.to_string(),
        skin_base: base,
        skin_bg_mode: SkinBgMode::Color,
        skin_bg_color: bg.to_string(),
        ..SkinSettings::default()
    }
}

/// hm-ui `rows::bg_echo`（私有）的组成链：简单层派生出的底色按派生后的基底取值；纯色模式下与存盘值不同即「让位」
/// （TS `syncEffectiveBgColorUi`）。返回（取色器回显的底色, hex 旁是否标注「跟随基底」）。
fn bg_echo(s: &SkinSettings, prefers_light: bool) -> (String, bool) {
    let skin = derive_simple(s, prefers_light);
    let effective = resolve_color(&skin.surface.base_color, skin.base, &s.skin_bg_color);
    let yielded =
        s.skin_bg_mode == SkinBgMode::Color && !effective.eq_ignore_ascii_case(&s.skin_bg_color);
    (effective, yielded)
}

/* ───────────────────────── uiMode.test ───────────────────────── */

/// uiMode.test「模式判定一律写 !== expert —— 缺 state 时必须安全地落到普通」：Rust 侧 `uiMode` 是枚举，缺省（含出厂）
/// 即普通，线上恒带这个键（hm-ui 设置页按 `uiMode != "expert"` 判普通形态时不会读到缺值）；没有第三档。
#[test]
fn ui_mode_falls_back_to_normal_and_is_always_on_the_wire() {
    assert_eq!(UiMode::default(), UiMode::Normal, "缺值必须落到普通");
    let defaults = AppSettings::default();
    assert_eq!(defaults.ui_mode, UiMode::Normal, "出厂是普通模式");
    let wire = serde_json::to_value(&defaults).expect("序列化");
    assert_eq!(wire["uiMode"], json!("normal"), "帧里的设置恒带 uiMode");
    assert_eq!(
        serde_json::from_value::<UiMode>(json!("expert")).expect("读"),
        UiMode::Expert
    );
    assert_eq!(
        serde_json::from_value::<UiMode>(json!("normal")).expect("读"),
        UiMode::Normal
    );
    assert!(
        serde_json::from_value::<UiMode>(json!("all")).is_err(),
        "没有名不副实的第三档"
    );
}

/// A10 白名单：K2 crate 级 lint：扫 hm-ui / hm-contract 全部源码、样式表与 locale，已删功能（helpLevel / 关键牌 / 抽牌统计）不得回流。
///
/// uiMode.test「helpLevel 已彻底删除」「关键牌（gameChangers）已彻底移除」「抽牌概率只回来『每行下一抽 %』」三条删除锁，
/// 外加关键牌退场时一起删掉的三枚图标。TS 扫 `src/shared` + `src/renderer/src`；批 3 起主窗渲染层是 hm-ui，扫描面换成
/// hm-ui 源码与两张页面骨架、契约层源码（悬浮层数据面在这里），两份 locale 与 hm-ui 原样拷用的样式表照扫。
#[test]
fn retired_features_stay_retired() {
    let root = repo_root();
    let mut files = Vec::new();
    for dir in ["crates/hm-ui/src", "crates/hm-contract/src"] {
        collect_files(&root.join(dir), "rs", &mut files);
    }
    assert!(
        files.len() > 80,
        "只收集到 {} 个源文件，扫描不作数",
        files.len()
    );
    let sources = files.len();
    collect_files(&root.join("src/renderer/styles"), "css", &mut files);
    assert!(files.len() >= sources + 5, "样式表没扫到，扫描不作数");
    for rel in [
        "crates/hm-ui/index.html",
        "crates/hm-ui/overlay.html",
        "locales/zh-CN.json",
        "locales/en-US.json",
    ] {
        files.push(root.join(rel));
    }
    // 小写比较（TS 的 /…/i）：helpLevel / gameChanger / gc-strip / gc-card / drawStats / draw-stats / drawBucket /
    // COST_BUCKETS / manaCurveMini / mana-curve / oppHoldChance
    let banned = [
        "helplevel",
        "gamechanger",
        "gc-strip",
        "gc-card",
        "drawstats",
        "draw-stats",
        "drawbucket",
        "cost_buckets",
        "manacurvemini",
        "mana-curve",
        "oppholdchance",
    ];
    let mut hits = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file)
            .expect("读文件")
            .to_lowercase();
        for word in banned {
            if text.contains(word) {
                hits.push(format!("{}：{word}", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "仍引用已删的功能（留半截比没有更糟）：\n{}",
        hits.join("\n")
    );
    // 三枚只为五分类加的图标随关键牌退场（hm-ui 启动时注入同一份 sprite）
    let sprite =
        std::fs::read_to_string(root.join("src/renderer/icons.svg")).expect("读 icons.svg");
    assert!(sprite.len() > 200, "icons.svg 内容异常，扫描不作数");
    for icon in ["i-quest", "i-titan", "i-target"] {
        assert!(
            !sprite.contains(&format!("id=\"{icon}\"")),
            "icons.svg 仍有 {icon}"
        );
    }
}

/* ───────────────────────── settingsR5Dom / rendererSettingsRows：取色器回显 ───────────────────────── */

/// settingsR5Dom「IR-H-09：浅色基底让位时『纯色』取色器回显实际生效底色，hex 旁标注跟随基底」+ rendererSettingsRows
/// 「D2-01：外观『基底』点浅色时，出厂深色背景色连同基底一起写，取色器回显跟着换」。
#[test]
fn colour_picker_echoes_the_effective_background() {
    // 浅色基底 + 出厂深色底 #151517：底色让位，回显该预设在浅色下的底色，并标注「跟随基底」
    let (effective, yielded) = bg_echo(&color_skin("slate", SkinBase::Light, "#151517"), false);
    assert!(
        effective.eq_ignore_ascii_case(&preset_bg_color("slate", SkinTone::Light)),
        "取色器应回显生效底色，实际 {effective}"
    );
    assert!(
        !effective.eq_ignore_ascii_case("#151517"),
        "取色器仍回显 #151517"
    );
    assert!(yielded, "hex 旁应标注跟随基底");
    // 跟随系统 + 系统浅色：同一口径
    let (auto_light, yielded) = bg_echo(&color_skin("slate", SkinBase::Auto, "#151517"), true);
    assert_eq!(auto_light, effective);
    assert!(yielded);
    // 与基底同向（不让位）照旧回显存盘值，不标注
    assert_eq!(
        bg_echo(&color_skin("slate", SkinBase::Dark, "#151517"), false),
        ("#151517".to_string(), false)
    );
    // D2-01：点「浅色」的补丁连同底色一起写；按补丁落盘后取色器回显新底色（不再是让位态）
    let before = color_skin("slate", SkinBase::Dark, "#151517");
    let patch = base_switch_patch(&before, SkinBase::Light, false);
    assert_eq!(patch.skin_base, SkinBase::Light);
    assert_eq!(
        patch.skin_bg_color.as_deref(),
        Some("#f2f2f5"),
        "只写 skinBase 时背景色还是出厂深色（09-15 原症状）"
    );
    let after = SkinSettings {
        skin_base: patch.skin_base,
        skin_bg_color: patch.skin_bg_color.unwrap_or_default(),
        ..before
    };
    assert_eq!(bg_echo(&after, false), ("#f2f2f5".to_string(), false));
}

/* ───────────────────────── rendererSettingsRows：D1-09 英文原因行 ───────────────────────── */

/// rendererSettingsRows「D1-09：英文界面下外观组的回退原因行与高级层校验消息是英文（按 skin.issue.* 翻译）」：
/// 炭金预设 + 琥珀区强调色的原因行（高级层校验 + 令牌表守卫，同 hm-ui `skin::resolve_live`）里有 warnAmber，每条在
/// en-US 下的模板都没有中文、warnAmber 的写着 amber；高级层坏 JSON 报 jsonParse，英文模板以「JSON parse error: 」开头。
#[test]
fn english_skin_notes_are_english() {
    let en = locale("en-US");
    let s = SkinSettings {
        skin_preset: "charcoal-gold".to_string(),
        skin_base: SkinBase::Dark,
        skin_bg_mode: SkinBgMode::Color,
        skin_bg_color: "#1a1614".to_string(),
        skin_accent: "#e0a13a".to_string(),
        skin_class_scheme: SkinClassScheme::Frame,
        ..SkinSettings::default()
    };
    let simple = derive_simple(&s, false);
    let checked = validate_skin_str(&s.skin_advanced_json, &simple);
    let ok = checked.ok;
    let mut notes: Vec<SkinIssue> = checked.errors;
    let mut warnings = checked.warnings;
    let skin = if ok { checked.skin } else { simple.clone() };
    let _vars = skin_to_css_vars(&skin, SkinHost::Main, Some(&mut warnings));
    notes.extend(warnings);
    assert!(!notes.is_empty(), "炭金预设应产出至少一条回退原因");
    assert!(
        notes.iter().any(|n| n.code == SkinIssueCode::WarnAmber),
        "琥珀区强调色应产出 warnAmber：{notes:?}"
    );
    for note in &notes {
        let tpl = template(&en, note.code);
        assert!(!has_cjk(tpl), "英文界面出现中文：{tpl}");
    }
    assert!(
        template(&en, SkinIssueCode::WarnAmber)
            .to_lowercase()
            .contains("amber"),
        "英文 warnAmber 没写 amber"
    );
    let bad = validate_skin_str("{bad", &simple);
    assert!(!bad.ok);
    let parse = bad
        .errors
        .iter()
        .find(|e| e.code == SkinIssueCode::JsonParse)
        .expect("坏 JSON 报 jsonParse");
    assert!(parse.param("why").is_some(), "解析原文走 why 参数");
    assert!(
        template(&en, SkinIssueCode::JsonParse).starts_with("JSON parse error: "),
        "英文高级层校验消息不是 JSON parse error: 开头"
    );
}
