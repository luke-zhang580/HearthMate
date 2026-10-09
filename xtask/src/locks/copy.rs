//! 共享层 / 工具类用例里的文案锁（r15-test-ledger 台账记为「待迁·css」）：`locales/*.json`、`README.md`、`NOTICE`、
//! 安装器钩子 `.nsh` 与宿主源码常量的文本断言。
//!
//! - `rendererI18nResidue`（字符图标、`.one` 变体）、`r7UiBUnits`（内部文件名、复盘命名）、`rendererR5Units`（`.one`）、
//!   `proxyPacHint`（代理提示、契约注释与 README）、`copyR7a`（重逢战绩、撤销清除）、`toolchainConfig`（README 功能声明）、
//!   `licenseNotices`（NOTICE / README）、`installerHardening`（卸载删凭据）。
//! - 改锚：TS 生成物 / TS 源码（`src/shared/counters.ts`、`src/shared/contract/settings.ts`、渲染层调用点）随批 5 删除，
//!   计数器数改读契约真源 `crates/hm-contract/src/types.rs` 的 `SPECIAL_COUNTER_IDS` 长度，调用点改扫 hm-ui 源码。
//! - 要读宿主设置行表（`settings_ui_schema()`）的几条在 `crates/hm-app/tests/settings_copy_locks.rs`。

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::{files_with_ext, locale, must, must_not, read_raw, rust_lex, text};
use crate::util::{js_re, read_text};

fn zh_en() -> (Map<String, Value>, Map<String, Value>) {
    (locale("zh-CN"), locale("en-US"))
}

/// 按码点计字数（中文一个字算一个）。
fn chars(s: &str) -> usize {
    s.chars().count()
}

/* ───────────────────────── rendererI18nResidue ───────────────────────── */

/// rendererI18nResidue「副标题 chip：图标走 <svg><use>，不再拿 ⚔ 之类字符当图标；locale 里也不留字符图标」的文案一半
/// （chip 的 `<svg><use>` 结构由 hm-ui `deck/header.rs` 的 `sub_chips_follow_deck_ts_order` 承接）。
#[test]
fn locales_carry_no_glyph_icons() {
    let (zh, en) = zh_en();
    let glyph = js_re("[⚔⚡★☆✓✔✎✋]");
    for (lang, dict) in [("zh-CN", &zh), ("en-US", &en)] {
        let bad: Vec<&String> = dict
            .iter()
            .filter(|(_, v)| v.as_str().is_some_and(|s| glyph.is_match(s)))
            .map(|(k, _)| k)
            .collect();
        assert!(bad.is_empty(), "{lang} 里还有字符图标：{bad:?}");
    }
    // 英文短版：chip 里的历史交手战绩不超过 8 个字符（「vs you 3W-2L」在 280px 面板放不下）
    let short = text(&en, "overlay.rematchShort")
        .replace("{w}", "9")
        .replace("{l}", "9");
    assert!(
        short.encode_utf16().count() <= 8,
        "overlay.rematchShort 太长：{short}"
    );
}

/// 计数恒远大于 1、或「名词s」不是复数名词的键（白名单，写明理由）。
const PLURAL_EXEMPT: [(&str, &str); 15] = [
    ("cards.ready", "卡库张数恒为上万"),
    ("builder.count", "{cap} 是 30 / 40 上限"),
    ("builder.full", "{cap} 是 30 / 40 上限"),
    ("matches.cacheFull", "本地列表上限（数千）"),
    ("overlay.bgPoolLeft", "「yours」不是复数名词（误报）"),
    (
        "status.storeIssue.corruptElements",
        "「{dropped}/{total} entries」是分数读法，名词随分母",
    ),
    ("stats.activeScope", "{n} 是活跃窗口上限常量（数千）"),
    (
        "skin.issue.hueGuard",
        "「{name} status」不是复数名词（误报）",
    ),
    (
        "arena.packageScored",
        "「{m} of {n} cards」是分数读法，名词随分母；{n} 是传说组张数（恒 ≥ 2）",
    ),
    (
        "metaDecks.stats",
        "环境卡组按 META_DECKS_MIN_GAMES（100）过滤，局数恒 ≥ 100",
    ),
    (
        "metaDecks.note",
        "环境卡组按 META_DECKS_MIN_GAMES（100）过滤，局数恒 ≥ 100",
    ),
    (
        "matrix.thinTip",
        "{min} 是样本阈值常量 MATRIX_SAMPLE_MIN（5）",
    ),
    (
        "matrix.draft.source",
        "「{source} public stats」的 stats 不是计数名词（误报）",
    ),
    (
        "matrix.draft.addedItem",
        "云端按局数取前 REFRESH_TOP_N（24）个原型，局数恒为数百以上",
    ),
    (
        "matrix.draft.skippedItem",
        "云端按局数取前 REFRESH_TOP_N（24）个原型，局数恒为数百以上",
    ),
];

/// rendererI18nResidue「D1-10：英文「{计数} 名词s」都有 .one 变体，调用点一律 fmtPlural」。调用点一半改锚 hm-ui：有 `.one`
/// 变体的键不得经 `.fmt(…)` / `.format(…)` / `.format_or(…)` 直接格式化（应走 `fmt_plural` / `format_plural`）。
#[test]
fn d1_10_counted_nouns_have_one_variant() {
    let en = locale("en-US");
    // JS `/\{(\w+)\}\s+(?:\w+\s+)?([a-z]+s)\b/i`：\w 取 ASCII 口径
    let noun_after_count =
        js_re(r"(?i)\{([A-Za-z0-9_]+)\}<ws>+(?:[A-Za-z0-9_]+<ws>+)?([a-z]+s)(?-u:\b)");
    let not_noun = js_re("(?i)^(is|was|has|its|this|plus|vs|as|us)$");
    let mut need = Vec::new();
    for (k, v) in &en {
        if k.ends_with(".one") || en.contains_key(&format!("{k}.one")) {
            continue;
        }
        let Some(m) = v.as_str().and_then(|s| noun_after_count.captures(s)) else {
            continue;
        };
        if not_noun.is_match(&m[2]) || PLURAL_EXEMPT.iter().any(|(e, _)| *e == k.as_str()) {
            continue;
        }
        need.push(format!("{k}：{}", v.as_str().unwrap_or("")));
    }
    assert!(
        need.is_empty(),
        "这些键英文 n = 1 时读作「1 games」：{need:?}"
    );
    // 调用点：hm-ui 源码（代码部分，注释不算）
    let files = files_with_ext("crates/hm-ui/src", "rs");
    assert!(files.len() > 30, "只扫到 {} 个源文件", files.len());
    let plural_calls: Vec<(&str, regex::Regex)> = en
        .keys()
        .filter_map(|k| k.strip_suffix(".one"))
        .map(|key| {
            let call = js_re(&format!(
                r#"\.(?:fmt|format|format_or)\(\s*"{}""#,
                regex::escape(key)
            ));
            (key, call)
        })
        .collect();
    let root = super::root();
    let mut misuse = Vec::new();
    for path in files {
        let src = read_text(&path).unwrap_or_else(|err| panic!("{}：{err}", path.display()));
        let code = rust_lex(&src).code;
        for (key, call) in &plural_calls {
            if call.is_match(&code) {
                misuse.push(format!("{}：{key}", crate::util::rel_slash(&root, &path)));
            }
        }
    }
    assert!(
        misuse.is_empty(),
        "有 .one 变体的键仍用 fmt 格式化：{misuse:?}"
    );
}

/* ───────────────────────── r7UiBUnits ───────────────────────── */

/// r7UiBUnits「IR2-G-20：确认框 / 状态行 / 设置说明不再列内部文件名（.json / WAL / journal）」
#[test]
fn ir2_g_20_copy_hides_internal_file_names() {
    let (zh, en) = zh_en();
    // 状态行一律不露内部文件名
    let status_keys: Vec<&String> = zh.keys().filter(|k| k.starts_with("status.")).collect();
    assert!(
        status_keys.len() > 50,
        "只扫到 {} 个 status.* 键，扫描不作数",
        status_keys.len()
    );
    assert!(status_keys.iter().any(|k| *k == "status.net.slow"));
    let file_name = js_re(r"(?i)\.json|(?-u:\b)WAL(?-u:\b)|journal");
    let fixed = [
        "modal.clearMatches.body",
        "settings.clearMatchesHint1",
        "settings.clearMatchesHint2",
        "status.pendingMatchesDetail",
        "settings.streamer.twitchOauthHint",
        "settings.cloudStatsHint",
    ];
    for key in fixed
        .iter()
        .copied()
        .chain(status_keys.iter().map(|k| k.as_str()))
    {
        for (lang, dict) in [("zh-CN", &zh), ("en-US", &en)] {
            let v = text(dict, key);
            assert!(!v.is_empty(), "{lang} 缺 {key}");
            assert!(!file_name.is_match(v), "{lang} {key}：{v}");
        }
    }
    // 清除确认仍要说清「先备份、失败回滚」（domI18n 的既有口径）
    must(
        text(&zh, "modal.clearMatches.body"),
        "备份",
        "清除确认没说先备份",
    );
    must(
        text(&zh, "modal.clearMatches.body"),
        "回滚",
        "清除确认没说失败回滚",
    );
}

/// r7UiBUnits「IR2-E-34：「逐条显示出牌」与「场面复盘（日志重放）」命名与图标可区分」的文案一半（图标由 hm-ui 战绩页与 D2）。
#[test]
fn ir2_e_34_replay_entries_are_named_apart() {
    let (zh, en) = zh_en();
    must(text(&zh, "matches.replay"), "出牌", "matches.replay");
    must(
        text(&zh, "matches.boardReplay.open"),
        "日志",
        "matches.boardReplay.open",
    );
    must(text(&en, "matches.replay"), "(?i)play", "matches.replay");
    must(
        text(&en, "matches.boardReplay.open"),
        "(?i)log",
        "matches.boardReplay.open",
    );
}

/* ───────────────────────── rendererR5Units ───────────────────────── */

/// rendererR5Units「IR-H2-10：arena.highWinList / arena.seasonAvgWins / skin.msg.ok 补 .one，调用点走 fmtPlural」的文案一半。
#[test]
fn ir_h2_10_one_variants_present() {
    let (zh, en) = zh_en();
    for key in ["arena.highWinList", "arena.seasonAvgWins", "skin.msg.ok"] {
        let one = format!("{key}.one");
        assert!(!text(&en, &one).is_empty(), "en-US 缺 {one}");
        assert!(
            !text(&zh, &one).is_empty(),
            "zh-CN 缺 {one}（两种语言键集要一致）"
        );
    }
    must_not(
        text(&en, "arena.highWinList.one"),
        r"(?-u:\b)runs(?-u:\b)",
        "arena.highWinList.one",
    );
    must_not(
        text(&en, "arena.seasonAvgWins.one"),
        r"(?-u:\b)wins(?-u:\b)",
        "arena.seasonAvgWins.one",
    );
    must_not(
        text(&en, "skin.msg.ok.one"),
        r"(?-u:\b)tokens(?-u:\b)",
        "skin.msg.ok.one",
    );
}

/* ───────────────────────── proxyPacHint ───────────────────────── */

/// proxyPacHint「IR2-D-02 / IR2-G-20：代理行内提示 ≤60 字，写明「跟随系统」认 PAC / 自动检测并指向「手动指定」」
#[test]
fn ir2_d_02_proxy_hint_short_and_current() {
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        let hint = text(&dict, "settings.proxyHint");
        let system = text(&dict, "settings.proxyMode.system");
        let manual = text(&dict, "settings.proxyMode.manual");
        assert!(
            hint.contains("PAC"),
            "{lang}：proxyHint 要写明认 PAC：{hint}"
        );
        assert!(
            !system.is_empty() && hint.contains(system),
            "{lang}：proxyHint 要点名「{system}」"
        );
        assert!(
            !manual.is_empty() && hint.contains(manual),
            "{lang}：proxyHint 要指向「{manual}」"
        );
        must_not(
            hint,
            "不支持自动配置脚本|not supported|只认",
            &format!("{lang}：旧口径残留：{hint}"),
        );
    }
    let zh = locale("zh-CN");
    let hint = text(&zh, "settings.proxyHint");
    assert!(
        chars(hint) <= 60,
        "zh-CN proxyHint {} 字 > 60：{hint}",
        chars(hint)
    );
    assert!(hint.contains("自动检测"), "{hint}");
}

/// proxyPacHint「IR2-D-02：契约注释与 README 写新口径（认 PAC / WPAD），不再说「不支持自动配置脚本」或「企业策略 / PAC」」。
/// TS 生成物 `src/shared/contract/settings.ts` 随批 5 删除，契约注释只看真源 `crates/hm-contract/src/types.rs`。
#[test]
fn ir2_d_02_contract_comment_and_readme_current() {
    let rel = "crates/hm-contract/src/types.rs";
    let src = read_raw(rel);
    must_not(&src, r"企业策略 / PAC|走 Chromium 网络栈才认这些", rel);
    must_not(&src, "不支持自动配置脚本|不认 PAC", rel);
    must(
        &src,
        r"自动检测（WPAD）→\s*(?:///|\*)\s*设置脚本（PAC）→ 固定代理",
        rel,
    );
    let readme = read_raw("README.md");
    must_not(&readme, "不认 PAC", "README 旧口径");
    must(
        &readme,
        "认 PAC 自动配置脚本与「自动检测设置」",
        "README 新口径",
    );
    must(&readme, "proxyRoute", "README 缺 proxyRoute");
}

/* ───────────────────────── copyR7a ───────────────────────── */

/// `tpl.replace(/\{(\w+)\}/g, …)`：按名填变量，未给的占位符原样保留。
fn fill(tpl: &str, vars: &[(&str, &str)]) -> String {
    js_re(r"\{([A-Za-z0-9_]+)\}")
        .replace_all(tpl, |c: &regex::Captures| {
            vars.iter()
                .find(|(k, _)| *k == &c[1])
                .map_or_else(|| c[0].to_string(), |(_, v)| (*v).to_string())
        })
        .into_owned()
}

/// copyR7a「IR2-D-11：对手面板「重逢战绩」主语是我方，英文不再读作对手对你的战绩」
#[test]
fn ir2_d_11_rematch_subject_is_me() {
    let (zh, en) = zh_en();
    for (lang, dict) in [("zh-CN", &zh), ("en-US", &en)] {
        let tpl = text(dict, "overlay.rematch");
        assert!(!tpl.is_empty(), "{lang} 缺 overlay.rematch");
        must(tpl, r"\{w\}", &format!("{lang} 丢了 {{w}}"));
        must(tpl, r"\{l\}", &format!("{lang} 丢了 {{l}}"));
    }
    // 「vs you」挂在对手面板上，主语是对手：3 胜 2 负会被读成对手赢了 3 局
    must_not(
        text(&en, "overlay.rematch"),
        "(?i)vs you",
        "英文仍是 vs you",
    );
    must(
        &fill(text(&en, "overlay.rematch"), &[("w", "3"), ("l", "2")]),
        "^Your record vs this player: 3W-2L$",
        "英文重逢战绩主语",
    );
    must(
        text(&zh, "overlay.rematch"),
        "^你与其交手",
        "中文重逢战绩主语",
    );
}

/// copyR7a「IR2-G-10：清除确认说明可撤销且撤销会重启；撤销走自己的确认文案，不再与目录恢复同一句」
#[test]
fn ir2_g_10_undo_clear_has_own_copy() {
    let (zh, en) = zh_en();
    for (lang, dict, undo_restart) in [
        ("zh-CN", &zh, "撤销[^。]*重启"),
        ("en-US", &en, "(?i)undo[^.]*restart"),
    ] {
        must(
            text(dict, "modal.clearMatches.body"),
            undo_restart,
            &format!("{lang} 清除确认没说撤销会重启"),
        );
        for key in ["title", "message", "confirm"] {
            let undo = text(dict, &format!("dialog.restore.undoClear.{key}"));
            assert!(!undo.is_empty(), "{lang} 缺 dialog.restore.undoClear.{key}");
            assert_ne!(
                undo,
                text(dict, &format!("dialog.restore.{key}")),
                "{lang} 撤销与目录恢复的 {key} 同一句"
            );
        }
    }
    must(
        text(&zh, "dialog.restore.undoClear.message"),
        "撤销.*重启",
        "zh 撤销确认",
    );
    must(
        text(&en, "dialog.restore.undoClear.message"),
        "Undo.*restart",
        "en 撤销确认",
    );
    // 宿主按 preClear 选键（行为锁在 hm-app ipc::data::tests::undo_clear_restore_dialog_has_its_own_copy）
    let rs = read_raw("crates/hm-app/src/ipc/data.rs");
    assert!(
        rs.contains("\"dialog.restore.undoClear.message\""),
        "data.rs 没用撤销专用文案键"
    );
    must(
        &rs,
        r"restore_dialog_keys\(pre_clear\)",
        "restore_data 没按 preClear 选确认文案",
    );
}

/* ───────────────────────── toolchainConfig ───────────────────────── */

/// toolchainConfig「IR2-D-06 / D-07 / D-09：README 与设置提示的功能声明跟实现同口径（计数器数、跟窗不依赖内存读取、
/// 独立窗不贴奥秘）」。计数器数改读契约真源 `SPECIAL_COUNTER_IDS` 的长度（TS `src/shared/counters.ts` 是它的镜像）。
#[test]
fn ir2_d_06_d_07_d_09_readme_claims_match_impl() {
    let readme = read_raw("README.md");
    let types = read_raw("crates/hm-contract/src/types.rs");
    let n: usize = js_re(r"pub const SPECIAL_COUNTER_IDS: \[SpecialCounterId; ([0-9]+)\]")
        .captures(&types)
        .map(|c| c[1].parse().expect("计数器数"))
        .expect("契约缺 SPECIAL_COUNTER_IDS");
    assert!(n >= 50, "SPECIAL_COUNTER_IDS 只解析出 {n} 项");
    must(
        &readme,
        &format!(r"\*\*机制计数器\*\*（{n} 项；"),
        "README 中文计数器数与实现不一致",
    );
    must(
        &readme,
        &format!(r"(?-u:\b){n} mechanic counters(?-u:\b)"),
        "README 英文计数器数与实现不一致",
    );
    must_not(
        &readme,
        "top-deck 概率徽章|法力曲线迷你图|draw odds and mana curve",
        "README 仍宣称已删的费用段徽章 / 法力曲线",
    );
    // D-06：跟窗 / 失焦隐藏走 Win32 窗口 API，与内存读取开关无关（D-19）
    must_not(
        &readme,
        "失焦隐藏随之失效|宿主据此实现真跟窗|memory-reader window rect drives",
        "README 仍说跟窗依赖内存读取",
    );
    // D-09：独立面板窗只在专家模式可开，专家模式不画贴屏奥秘浮窗
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        let hint = text(&dict, "settings.extraWindowsHint");
        assert!(!hint.is_empty(), "{lang} 缺 settings.extraWindowsHint");
        must_not(
            hint,
            "奥秘提示|secret hints stay",
            &format!("{lang}：{hint}"),
        );
    }
    must_not(
        &readme,
        "对手手牌标记与奥秘提示照常贴在游戏上",
        "README 仍说奥秘提示照常贴在游戏上",
    );
}

/* ───────────────────────── licenseNotices ───────────────────────── */

/// licenseNotices「E1-13 / E1-14（D-11）：NOTICE 写明暴雪版权、无关联，Firestone 数据未获授权、仅供个人使用」
#[test]
fn e1_13_e1_14_notice_states_rights_and_sources() {
    // 按空白归一后再找：NOTICE 是按 90 列手工折行的纯文本，短语可能跨行
    let notice = js_re(r"\s+")
        .replace_all(&read_raw("NOTICE"), " ")
        .into_owned();
    for needle in [
        "与暴雪娱乐（Blizzard Entertainment, Inc.）没有任何",
        "© Blizzard Entertainment, Inc.",
        "未获 Zero to Heroes 授权，仅供个人使用",
        "not licensed by Zero to Heroes and is for personal use only",
        "not affiliated with, endorsed or",
        "data/firestone-pack.json",
        "static.zerotoheroes.com",
        "hsreplay-test-data",
        "CC0-1.0",
        "Blizzard Developer API",
    ] {
        assert!(notice.contains(needle), "NOTICE 缺「{needle}」");
    }
}

/// licenseNotices「F2-18 / C3-17：README 不再承诺战棋战斗模拟，且指向 NOTICE 与用户指南」
#[test]
fn f2_18_c3_17_readme_promises_no_combat_sim() {
    let readme = read_raw("README.md");
    must_not(
        &readme,
        "(?i)battle simulator powered",
        "README 仍承诺战斗模拟器",
    );
    must_not(&readme, r"(?i)win/tie/loss odds", "README 仍承诺胜平负概率");
    must_not(&readme, "查看一局样本", "README 仍有「查看一局样本」");
    // 模拟不提供这件事要明说（中英各一处）
    must(
        &readme,
        "不提供战棋战斗模拟",
        "README 中文没说不提供战斗模拟",
    );
    must(
        &readme,
        "(?i)combat simulation is not provided",
        "README 英文没说不提供战斗模拟",
    );
    assert!(
        readme.contains("NOTICE"),
        "README 应指向 NOTICE（数据来源与授权状态）"
    );
    must(&readme, "## 用户指南", "README 缺用户指南");
}

/* ───────────────────────── installerHardening ───────────────────────── */

/// installerHardening「IR-D-24：勾「删除应用程序数据」时一并删凭据管理器里的 HearthMate 凭据（OBS 密码 / Twitch 令牌 /
/// 覆盖页 token）」
#[test]
fn ir_d_24_uninstall_deletes_credentials() {
    let conf: Value =
        serde_json::from_str(&read_raw("crates/hm-app/tauri.conf.json")).expect("tauri.conf.json");
    let hooks = conf
        .pointer("/bundle/windows/nsis/installerHooks")
        .and_then(Value::as_str)
        .expect("缺 bundle.windows.nsis.installerHooks");
    let nsh = read_raw(&format!("crates/hm-app/{hooks}"));
    let body = js_re(r"!macro NSIS_HOOK_POSTUNINSTALL\n([\s\S]*?)!macroend")
        .captures(&nsh)
        .map_or(String::new(), |c| c[1].to_string());
    // 只在勾选且不是 /UPDATE 升级时删（与删 %APPDATA%\HearthMate 同一个条件块）
    let guarded = js_re(
        r"\$\{If\} \$DeleteAppDataCheckboxState = 1\n\s*\$\{AndIf\} \$UpdateMode <> 1\n([\s\S]*?)\$\{EndIf\}",
    )
    .captures(&body)
    .map_or(String::new(), |c| c[1].to_string());
    assert!(
        !guarded.is_empty(),
        "找不到「勾选删除数据且非升级」的条件块"
    );
    // 目标名与宿主的写入端同源：keyring 3（windows-native）的 Target Name = `<键>.<服务名>`
    let secrets = read_raw("crates/hm-app/src/integrations/secrets.rs");
    let service = js_re(r#"pub const KEYRING_SERVICE: &str = "([^"]+)";"#)
        .captures(&secrets)
        .map(|c| c[1].to_string())
        .expect("读不到 KEYRING_SERVICE");
    let list = js_re(r"pub const ALL_SECRET_KEYS: &\[&str\] = &\[([^\]]*)\];")
        .captures(&secrets)
        .map_or(String::new(), |c| c[1].to_string());
    let keys: Vec<String> = list
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|name| {
            js_re(&format!(
                r#"pub const {}: &str = "([^"]+)";"#,
                regex::escape(name)
            ))
            .captures(&secrets)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| panic!("读不到 {name}"))
        })
        .collect();
    assert_eq!(
        keys.len(),
        4,
        "ALL_SECRET_KEYS 应为四个密钥（含 U6 的 twitchRefresh）"
    );
    for key in &keys {
        assert!(
            guarded.contains(&format!(
                "System::Call 'advapi32::CredDeleteW(w \"{key}.{service}\", i 1, i 0)'"
            )),
            "卸载钩子没删凭据 {key}.{service}"
        );
    }
}

#[test]
fn fill_keeps_unknown_placeholders() {
    assert_eq!(fill("{w}-{l} {x}", &[("w", "3"), ("l", "2")]), "3-2 {x}");
    let set: BTreeSet<&str> = PLURAL_EXEMPT.iter().map(|(k, _)| *k).collect();
    assert_eq!(set.len(), PLURAL_EXEMPT.len(), "白名单有重复键");
}
