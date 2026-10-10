//! `scripts/i18n-audit.mjs` 的移植：i18n 使用审计。
//!   - 对拍 locales/zh-CN.json 与 en-US.json（键集与 `{占位符}` 集合）；
//!   - 扫描 src/（.ts / .html）与 crates/（.rs，含 hm-ui）中的静态引用；
//!   - 用显式登记表覆盖模板串 / enum helper / Rust `format!` 产生的动态键族（可登记值域）；
//!   - 区分生产引用、仅测试引用与真正未引用，不自动删除任何键。
//!
//! 用法：`cargo xtask i18n-audit [--json] [--check]`；`--check` 有门禁问题时退出码 1。
//!
//! JS 版用 TypeScript 编译器 API 解析 .ts；这里用 `ts_scan` 的词法扫描取同样的字面量与调用
//! （见该模块头注释）。`DYNAMIC_I18N_FAMILIES` 与 JS 版逐条相同，两边一起改。
//!
//! 去 TS 口径（r15-xtask-finish）：动态键族的证据文件改指 hm-ui / 宿主 Rust 源码（TS 文件仍列在前面，
//! 还在时两者都算），值域改读 hm-contract 的 serde 枚举（TS 常量还在时取并集并对拍）。`src/` 整棵
//! 删掉之后扫描面只剩 `crates/**/*.rs`，本任务照常可用；届时 TS 扫描段（`ts_scan`、`.ts` / `.html`
//! 分支）与 FAMILIES 里的 `.ts` 证据由 r15-de-npm 一并清掉。

mod ts_scan;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::util;
use ts_scan::{Callee, FirstArg, Kind};

/// Intl.PluralRules 的非 other 类别：fmtPlural(key, n) 会按类别查 `<key>.<类别>`。
const PLURAL_CATEGORIES: [&str; 5] = ["zero", "one", "two", "few", "many"];

/// TS 侧要识别的调用名（静态键 / 复数 / 动态前缀三类的并集）。
const CALL_NAMES: [&str; 8] = [
    "t",
    "fmt",
    "tOr",
    "fmtOr",
    "fmtPlural",
    "plural",
    "tEnum",
    "tEnumOr",
];

/// 整份文件都是测试代码、但靠 lib.rs 上的 `#[cfg(any(test, feature = "test-support"))]` 挡住生产
/// 构建的模块（IR-G1c-12②），只能显式登记。
const TEST_SUPPORT_GATED_FILES: [&str; 1] = ["crates/hm-core/src/test_support.rs"];

type DomainFn = fn(&Path) -> crate::Result<Vec<String>>;
/// 去 npm 之前的 TS 值域读法：文件不在了返回 `None`（不算错）。
type TsDomainFn = fn(&Path) -> crate::Result<Option<Vec<String>>>;

/// 动态键族登记（与 JS 版 `DYNAMIC_I18N_FAMILIES` 逐条相同）。
///
/// `sources` 是生产代码证据，任一存在即可；r15-xtask-finish 起每族都是「TS 渲染层文件在前、Rust 文件在后」
/// 的列表（Rust 以 hm-ui 为主，键在宿主 / 契约里拼的指到那里），并且 **Rust 证据至少要有一份在**——
/// 去 npm 删掉 TS 之后门禁不会因证据全失而红，Rust 证据改名 / 挪走在删 TS 之前就先红。
/// `domain` 是 Rust 真源的值域读法；`ts_domain` 是同一值域的 TS 读法，TS 文件还在时两边取并集
///（TS 序在前，与 JS 版输出相同），集合不一致另报一条门禁问题。
struct Family {
    prefix: &'static str,
    sources: &'static [&'static str],
    keys: Option<&'static [&'static str]>,
    domain: Option<DomainFn>,
    ts_domain: Option<TsDomainFn>,
}

const fn fam(prefix: &'static str, sources: &'static [&'static str]) -> Family {
    Family {
        prefix,
        sources,
        keys: None,
        domain: None,
        ts_domain: None,
    }
}

const FAMILIES: &[Family] = &[
    fam(
        "arena.synergy.",
        &[
            "src/shared/overlay/panel.ts",
            "crates/hm-ui/src/pages/arena.rs",
        ],
    ),
    Family {
        domain: Some(bg_pool_remaining_doubt_domain),
        ..fam(
            "bg.poolRemainingDoubt.",
            &[
                "src/renderer/src/overlayBg/pool.ts",
                "crates/hm-ui/src/overlay/bg/pool.rs",
            ],
        )
    },
    fam(
        "class.",
        &[
            "src/renderer/src/appBuilder.ts",
            "crates/hm-ui/src/pages/builder.rs",
        ],
    ),
    fam(
        "counter.",
        &[
            "src/renderer/src/app.ts",
            "src/renderer/src/settingsCounters.ts",
            "crates/hm-ui/src/overlay/badges.rs",
            "crates/hm-contract/src/counters_ui.rs",
        ],
    ),
    fam(
        "counterTip.",
        &[
            "src/renderer/src/overlayHud.ts",
            "crates/hm-core/src/counters/badges.rs",
        ],
    ),
    fam(
        "ft.",
        &[
            "src/renderer/src/appDeck.ts",
            "crates/hm-ui/src/pages/deck.rs",
        ],
    ),
    fam(
        "grave.pool.",
        &[
            "src/renderer/src/overlayHud.ts",
            "crates/hm-ui/src/overlay/hud/grave.rs",
        ],
    ),
    fam(
        "gt.",
        &[
            "src/renderer/src/appMatches.ts",
            "crates/hm-ui/src/pages/matches/table.rs",
        ],
    ),
    Family {
        domain: Some(marker_domain),
        ts_domain: Some(marker_ts_domain),
        ..fam(
            "marker.",
            &[
                "src/shared/cardMarkers.ts",
                "crates/hm-ui/src/overlay/opp/hand.rs",
            ],
        )
    },
    fam(
        "modal.",
        &[
            "src/renderer/src/ui/modal.ts",
            "crates/hm-ui/src/pages/settings/actions.rs",
        ],
    ),
    fam(
        "onboard.uiMode.",
        &[
            "src/renderer/src/app.ts",
            "crates/hm-ui/src/pages/onboarding.rs",
        ],
    ),
    fam(
        "overlay.unsupported.",
        &[
            "src/renderer/src/overlayConstructed/deck.ts",
            "crates/hm-core/src/deck_panel.rs",
        ],
    ),
    fam(
        "pool.",
        &[
            "src/renderer/src/overlayConstructed/opp.ts",
            "crates/hm-ui/src/overlay/opp/hand.rs",
        ],
    ),
    fam(
        "pop.pool_",
        &[
            "src/renderer/src/shared/cardPop.ts",
            "crates/hm-ui/src/components/card_zoom.rs",
        ],
    ),
    fam(
        "quality.",
        &[
            "src/renderer/src/shared/cardRow.ts",
            "crates/hm-ui/src/components/card_row.rs",
        ],
    ),
    fam(
        "race.",
        &[
            "src/renderer/src/overlayBg/pool.ts",
            "crates/hm-ui/src/pages/arena.rs",
        ],
    ),
    fam(
        "result.",
        &[
            "src/renderer/src/appMatches.ts",
            "crates/hm-ui/src/pages/matches/table.rs",
        ],
    ),
    fam(
        "scene.",
        &[
            "src/shared/overlay/panel.ts",
            "crates/hm-ui/src/overlay/deck/waiting.rs",
        ],
    ),
    fam(
        "school.",
        &[
            "src/renderer/src/overlayHud.ts",
            "crates/hm-core/src/counters/badges.rs",
        ],
    ),
    fam(
        "secretTrig.",
        &[
            "src/renderer/src/overlayHud.ts",
            "crates/hm-ui/src/overlay/hud/secrets.rs",
        ],
    ),
    fam(
        "settings.counter.",
        &[
            "src/renderer/src/app.ts",
            "src/renderer/src/settingsCounters.ts",
            "crates/hm-ui/src/pages/settings/counters.rs",
            "crates/hm-contract/src/counters_ui.rs",
        ],
    ),
    // 「正在生效的专家设置」说明按条数取复数，键经设置界面契约的 summaryKey 传到 hm-ui（rows.rs 的
    // `tr.fmt_plural(key, …)`），Rust 侧没有字面键的复数调用点，变体键登记成族（r15b NEW-ci-03）
    fam(
        "settings.expertActive.hint.",
        &[
            "src/renderer/src/appSettings.ts",
            "crates/hm-ui/src/pages/settings/rows.rs",
            "crates/hm-domain/src/settings_ui_schema.rs",
        ],
    ),
    fam(
        "settings.hsPath.reject.",
        &[
            "src/renderer/src/appSettings.ts",
            "crates/hm-ui/src/pages/settings/actions.rs",
        ],
    ),
    Family {
        domain: Some(rank_tier_domain),
        ts_domain: Some(rank_tier_ts_domain),
        ..fam(
            "rank.",
            &[
                "src/renderer/src/ui/rankText.ts",
                "crates/hm-ui/src/pages/matches/trend.rs",
            ],
        )
    },
    Family {
        keys: Some(&["skin.badExt", "skin.empty", "skin.tooBig"]),
        ..fam(
            "skin.",
            &[
                "src/renderer/src/appSettings.ts",
                "crates/hm-ui/src/pages/settings/actions.rs",
            ],
        )
    },
    Family {
        domain: Some(skin_issue_domain),
        ts_domain: Some(skin_issue_ts_domain),
        ..fam(
            "skin.issue.",
            &[
                "src/renderer/src/appSettings.ts",
                "crates/hm-ui/src/pages/settings/skin.rs",
            ],
        )
    },
    fam(
        "skin.preset.",
        &[
            "src/renderer/src/appSettings.ts",
            "crates/hm-ui/src/pages/settings/skin/gallery.rs",
        ],
    ),
    // TS 卡组库按字面量引用；hm-ui 卡组库按 `format!("slice.{value}")` 拼（r13 起 hm-ui 计入引用来源）
    fam("slice.", &["crates/hm-ui/src/pages/decklib/model.rs"]),
    fam(
        "status.catchup.",
        &[
            "src/renderer/src/app.ts",
            "crates/hm-domain/src/status_page.rs",
        ],
    ),
    fam(
        "status.store.",
        &[
            "src/renderer/src/app.ts",
            "crates/hm-domain/src/status_page.rs",
        ],
    ),
    fam(
        "tools.",
        &[
            "src/renderer/src/overlay.ts",
            "crates/hm-ui/src/overlay/tools.rs",
        ],
    ),
];

static QUOTED_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"'([^']+)'"));
static RENAME_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r#"rename<ws>*=<ws>*"([^"]+)""#));
static TS_TEST_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"\.test\.[cm]?[jt]s$"));
static CFG_TEST_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"#\[cfg\(test\)\]"));
static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"\{([A-Za-z0-9_]+)\}"));
static HTML_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"(?-u:\b)data-i18n(?:-placeholder|-aria|-tip)?="([^"]+)""#));
static RUST_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#""([a-zA-Z][a-zA-Z0-9_.-]*\.[a-zA-Z0-9_.-]+)""#));
static RUST_T_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"\.t\(<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*)""#));
static RUST_TEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"\.text\(<ws>*"([a-zA-Z][a-zA-Z0-9_-]*\.[a-zA-Z0-9_.-]+)""#));
static RUST_FORMAT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"format!\(<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*\.)\{"#));
/// `tr.fmt_plural("<key>", …)` / `i18n.format_plural("<key>", …)` / `fmt_plural_num(tr, "<key>", …)` /
/// `UiText::plural("<key>", …)`（JS 版 RUST_PLURAL_CALL_RE；`\b` 按 JS 取 ASCII）。
static RUST_PLURAL_CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?-u:\b)(?:(?:fmt_plural|format_plural|UiText::plural)\(|fmt_plural_num\(<ws>*[A-Za-z_][A-Za-z0-9_.]*<ws>*,)<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*)""#,
    )
});

fn group1<'h>(re: &Regex, text: &'h str) -> Vec<&'h str> {
    re.captures_iter(text)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
        .collect()
}

/// 从一段 TS 源码里取 `NAME = [ 'a', 'b' ] as const` 的字符串字面量（TS 值域读法的公共部分）。
/// 文件不在（去 npm 之后）返回 `None`。
fn ts_const_string_array(
    root: &Path,
    file: &str,
    name: &str,
) -> crate::Result<Option<Vec<String>>> {
    let path = root.join(file);
    if !path.exists() {
        return Ok(None);
    }
    let text = util::read_text(&path)?;
    let re = util::js_re(&format!(r"{name}<ws>*=<ws>*\[([\s\S]*?)\]"));
    let Some(body) = re.captures(&text).and_then(|c| c.get(1)) else {
        return Ok(Some(Vec::new()));
    };
    Ok(Some(
        group1(&QUOTED_RE, body.as_str())
            .into_iter()
            .map(String::from)
            .collect(),
    ))
}

/// Rust 真源的值域：`enum NAME { … }`（到行首 `}`）里各变体的 serde `rename` 值，按声明序。
fn serde_enum_renames(root: &Path, file: &str, name: &str) -> crate::Result<Vec<String>> {
    let text = util::read_text(&root.join(file))?;
    let re = util::js_re(&format!(r"enum {name} \{{([\s\S]*?)\n\}}"));
    let body = re
        .captures(&text)
        .and_then(|c| c.get(1))
        .map_or("", |m| m.as_str());
    Ok(group1(&RENAME_RE, body)
        .into_iter()
        .map(String::from)
        .collect())
}

/// rank.<tier>：hm-contract `RankTier`（线上字面量与 locales 的 `rank.<tier>` 同名）
fn rank_tier_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(root, "crates/hm-contract/src/types.rs", "RankTier")
}

/// rank.<tier> 的 TS 读法：shared/matches.RANK_TIERS
fn rank_tier_ts_domain(root: &Path) -> crate::Result<Option<Vec<String>>> {
    ts_const_string_array(root, "src/shared/matches.ts", "RANK_TIERS")
}

/// skin.issue.<code>：hm-contract `SkinIssueCode`（`SKIN_ISSUE_CODES` 是全集）
fn skin_issue_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(root, "crates/hm-contract/src/skin.rs", "SkinIssueCode")
}

/// skin.issue.<code> 的 TS 读法：shared/skin.SKIN_ISSUE_CODES
fn skin_issue_ts_domain(root: &Path) -> crate::Result<Option<Vec<String>>> {
    ts_const_string_array(root, "src/shared/skin.ts", "SKIN_ISSUE_CODES")
}

/// marker.<mechanic>：hm-contract `TrackedMechanic`（IR-G1c-12；`TRACKED_MECHANICS` 与它同序同集）
fn marker_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(root, "crates/hm-contract/src/types.rs", "TrackedMechanic")
}

/// marker.<mechanic> 的 TS 读法：shared/cardMarkers.TRACKED_MECHANICS
fn marker_ts_domain(root: &Path) -> crate::Result<Option<Vec<String>>> {
    ts_const_string_array(root, "src/shared/cardMarkers.ts", "TRACKED_MECHANICS")
}

/// bg.poolRemainingDoubt.<v>：hm-contract 里 `enum BgPoolRemainingDoubt` 的 serde rename 值域。
fn bg_pool_remaining_doubt_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(
        root,
        "crates/hm-contract/src/types.rs",
        "BgPoolRemainingDoubt",
    )
}

/// TS 值域（还在时）与 Rust 值域取并集：TS 序在前（与 JS 版逐值相同），Rust 独有的追加在后。
/// 两边集合不一致时第二项给出门禁问题。
fn merge_domains(
    prefix: &str,
    ts: Option<Vec<String>>,
    rust: Vec<String>,
) -> (Vec<String>, Option<String>) {
    let Some(ts) = ts else {
        return (rust, None);
    };
    let only_ts: Vec<&str> = ts
        .iter()
        .filter(|v| !rust.contains(v))
        .map(String::as_str)
        .collect();
    let only_rust: Vec<String> = rust.iter().filter(|v| !ts.contains(v)).cloned().collect();
    let drift = (!only_ts.is_empty() || !only_rust.is_empty()).then(|| {
        format!(
            "{prefix}: 值域 TS 与 Rust 不一致（只在 TS：{}；只在 Rust：{}）",
            only_ts.join(", "),
            only_rust.join(", ")
        )
    });
    let mut merged = ts;
    merged.extend(only_rust);
    (merged, drift)
}

/// 整份文件都算测试代码的路径（相对仓库根，`/` 分隔）。
fn is_test_file(rel: &str) -> bool {
    rel.starts_with("test/")
        || rel.starts_with("tests/")
        || rel.contains("/test/")
        || rel.contains("/tests/")
        || TS_TEST_RE.is_match(rel)
        || rel.starts_with("crates/hm-golden/")
        || TEST_SUPPORT_GATED_FILES.contains(&rel)
        || rel.ends_with("_tests.rs")
}

/// `#[cfg(test)]` 之后的条目终点：第一个 `{` 的配对 `}`，或深度 0 的 `;`。
fn skip_cfg_item(b: &[u8], from: usize) -> usize {
    let mut depth = 0i64;
    let mut j = from;
    while j < b.len() {
        match b[j] {
            b';' if depth == 0 => break,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    j
}

/// Rust 源码去注释（r15b NEW-ci-02）：最小词法，按「代码 / 行注释 / 块注释 / 字符串」走一遍；此前的两条
/// 正则会把 `///` 文档注释里的 `/*`（如 hm-domain onboarding.rs 的「cloud/*」）当成块注释开头，一直吞到
/// 后面的 `*/`。规则与 JS 版 `stripRustComments` 逐条相同：
/// - 代码里的 `//`（含 `///`、`//!`）起行注释，删到行尾、换行保留；行注释里的 `/*` 不起块注释；
/// - 代码里的 `/*` 起块注释，按 Rust 语义可嵌套，整段换成一个空格；
/// - `"…"`（含 `b"…"`）按 `\` 转义走到配对引号；raw 串 `r"…"` / `r#"…"#` / `br#"…"#`（`r` 前不是标识符
///   字符，或是独立的 `b`）走到同样个数的 `#`；串里的 `//`、`/*` 原样保留；
/// - `'"'`、`'\''` 这类字符字面量原样保留，不开字符串；其余 `'`（生命周期 `'a`、标签）只当普通字符。
///
/// 分隔符都是 ASCII，按字节判断不会切到多字节字符中间；只有注释会打断原样拷贝的片段。
fn strip_rust_comments(text: &str) -> String {
    let b = text.as_bytes();
    let n = b.len();
    let at = |k: usize| b.get(k).copied();
    let ident = |k: Option<usize>| {
        k.and_then(|k| b.get(k))
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    };
    let mut out = String::with_capacity(n);
    let mut kept = 0;
    let mut i = 0;
    while i < n {
        match (b[i], at(i + 1)) {
            (b'/', Some(b'/')) => {
                out.push_str(&text[kept..i]);
                i = text[i..].find('\n').map_or(n, |k| i + k);
                kept = i;
            }
            (b'/', Some(b'*')) => {
                out.push_str(&text[kept..i]);
                let mut depth = 1u32;
                i += 2;
                while i < n && depth > 0 {
                    match (b[i], at(i + 1)) {
                        (b'/', Some(b'*')) => {
                            depth += 1;
                            i += 2;
                        }
                        (b'*', Some(b'/')) => {
                            depth -= 1;
                            i += 2;
                        }
                        _ => i += 1,
                    }
                }
                out.push(' ');
                kept = i;
            }
            (b'"', _) => {
                let mut j = i + 1;
                while j < n && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                i = (j + 1).min(n);
            }
            (b'r', _)
                if !ident(i.checked_sub(1))
                    || (i >= 1 && b[i - 1] == b'b' && !ident(i.checked_sub(2))) =>
            {
                let mut j = i + 1;
                while at(j) == Some(b'#') {
                    j += 1;
                }
                if at(j) == Some(b'"') {
                    let close = format!("\"{}", "#".repeat(j - i - 1));
                    i = text[j + 1..]
                        .find(&close)
                        .map_or(n, |k| j + 1 + k + close.len());
                } else {
                    i += 1;
                }
            }
            (b'\'', next) => {
                let stop = match next {
                    Some(b'\\') => b
                        .get(i + 3..)
                        .and_then(|rest| rest.iter().position(|&c| c == b'\''))
                        .map(|k| i + 3 + k + 1),
                    Some(b'\'') | None => None,
                    Some(_) => {
                        let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                        (at(i + 1 + width) == Some(b'\'')).then_some(i + 2 + width)
                    }
                };
                i = stop.unwrap_or(i + 1);
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[kept.min(n)..]);
    out
}

/// Rust 源码里只保留生产部分（C2-18）：去掉注释（`strip_rust_comments`），去掉 `#[cfg(test)]` 标注的条目。
fn rust_production_text(text: &str) -> String {
    let no_comments = strip_rust_comments(text);
    let src: &str = &no_comments;
    let mut out = String::new();
    let mut i = 0;
    while i < src.len() {
        let Some(m) = CFG_TEST_RE.find_at(src, i) else {
            break;
        };
        out.push_str(&src[i..m.start()]);
        i = skip_cfg_item(src.as_bytes(), m.end()) + 1;
    }
    if i < src.len() {
        out.push_str(&src[i..]);
    }
    out
}

/// Rust 的复数调用（hm-ui 的 `tr.fmt_plural`、`I18n` 字典的 `.format_plural`、辅助函数
/// `fmt_plural_num(tr, "<key>", …)` 与 hm-app / hm-core / hm-contract 的 `UiText::plural`）键是字面量时的键
/// （r15-ext-i18n-plural；format_plural / fmt_plural_num 是 r15b NEW-ci-03 补的）；键是变量的不算——调用点改成
/// 每个分支各写字面键，经契约数据传键的登记进 FAMILIES。调用点按 `<key>.<类别>` 隐式引用复数变体键，与 TS 的
/// fmtPlural 同口径；生产代码里的这些键也核对缺键。
fn rust_plural_call_keys(text: &str) -> Vec<&str> {
    group1(&RUST_PLURAL_CALL_RE, text)
}

fn placeholder_names(v: &Value) -> String {
    let text = util::js_value_string(v);
    let mut names: Vec<&str> = group1(&PLACEHOLDER_RE, &text);
    names.sort_by(|a, b| util::cmp_utf16(a, b));
    names.join(",")
}

/// 占位符对拍（C2-18）：同一键两种语言的 `{name}` 集合必须一致。
fn placeholder_mismatches(zh: &Map<String, Value>, en: &Map<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    for key in util::js_object_keys(zh) {
        let (Some(z), Some(e)) = (zh.get(key), en.get(key)) else {
            continue;
        };
        let (a, b) = (placeholder_names(z), placeholder_names(e));
        if a != b {
            out.push(format!("{key}：zh {{{a}}} ≠ en {{{b}}}"));
        }
    }
    out
}

fn strip_plural(s: &str) -> &str {
    for cat in PLURAL_CATEGORIES {
        if let Some(base) = s.strip_suffix(cat).and_then(|r| r.strip_suffix('.')) {
            return base;
        }
    }
    s
}

/// 值域对拍（C2-18）：domain 里的值都要有键；族里的键（去掉复数后缀）都要在 domain 里。
fn family_domain_problems(prefix: &str, domain: &[String], keys: &[String]) -> Vec<String> {
    if domain.is_empty() {
        return vec![format!("{prefix}: 值域读不出来（登记的 domain 读法失效）")];
    }
    let mut problems = Vec::new();
    let key_set: HashSet<&str> = keys.iter().map(String::as_str).collect();
    for value in domain {
        if !key_set.contains(format!("{prefix}{value}").as_str()) {
            problems.push(format!("{prefix}: 值域里的 {value} 没有文案键"));
        }
    }
    let allowed: HashSet<&str> = domain.iter().map(String::as_str).collect();
    for key in keys {
        let base = strip_plural(key.get(prefix.len()..).unwrap_or(""));
        if !allowed.contains(base) {
            problems.push(format!("{prefix}: {key} 不在值域里（孤儿）"));
        }
    }
    problems
}

/// 递归列文件（跳过 node_modules / generated 目录，跟随符号链接；目录项按字节序）。
fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) -> crate::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for name in util::sorted_dir_names(dir)? {
        let full = dir.join(&name);
        if std::fs::metadata(&full)?.is_dir() {
            if name != "node_modules" && name != "generated" {
                walk(&full, exts, out)?;
            }
        } else if exts.iter().any(|ext| name.ends_with(*ext)) {
            out.push(full);
        }
    }
    Ok(())
}

/// 扫描过程中累积的引用。
struct Scan<'a> {
    locale_keys: &'a HashSet<String>,
    zh_keys: &'a [String],
    uses: HashMap<String, HashSet<String>>,
    missing_static: Vec<(String, String)>,
    dynamic: Vec<(String, String)>,
}

impl Scan<'_> {
    fn add_use(&mut self, key: &str, file: &str) {
        self.uses
            .entry(key.to_string())
            .or_default()
            .insert(file.to_string());
    }

    fn has_zh_prefix(&self, prefix: &str) -> bool {
        self.zh_keys.iter().any(|k| k.starts_with(prefix))
    }

    fn scan_ts(&mut self, rel: &str, text: &str) {
        let toks = ts_scan::tokenize(text);
        for t in &toks {
            if matches!(t.kind, Kind::Str | Kind::Template) && self.locale_keys.contains(&t.text) {
                self.add_use(&t.text, rel);
            }
        }
        for call in ts_scan::find_calls(&toks, &CALL_NAMES) {
            if let FirstArg::Literal(key) = &call.first {
                self.ts_literal_call(rel, &call.name, call.callee, key);
            }
            // 空前缀（`t(`${x}`)`）在 JS 里是假值，不算候选
            let prefix = dynamic_prefix(&call.name, &call.first)
                .filter(|p| !p.is_empty() && self.has_zh_prefix(p));
            if let Some(prefix) = prefix {
                self.dynamic.push((rel.to_string(), prefix));
            }
        }
    }

    /// 第一个实参是字面量的调用：复数变体键的隐式引用（fmtPlural / plural）与缺键核对（静态调用）。
    fn ts_literal_call(&mut self, rel: &str, name: &str, callee: Callee, key: &str) {
        if matches!(name, "fmtPlural" | "plural") {
            for cat in PLURAL_CATEGORIES {
                let variant = format!("{key}.{cat}");
                if self.locale_keys.contains(&variant) {
                    self.add_use(&variant, rel);
                }
            }
        }
        let static_name = matches!(name, "t" | "fmt" | "tOr" | "fmtOr" | "fmtPlural" | "plural");
        if static_name
            && callee != Callee::Member
            && key.contains('.')
            && !is_test_file(rel)
            && !self.locale_keys.contains(key)
        {
            self.missing_static.push((rel.to_string(), key.to_string()));
        }
    }

    fn scan_html(&mut self, rel: &str, text: &str) {
        for key in group1(&HTML_KEY_RE, text) {
            if self.locale_keys.contains(key) {
                self.add_use(key, rel);
            } else {
                self.missing_static.push((rel.to_string(), key.to_string()));
            }
        }
    }

    fn scan_rust(&mut self, rel: &str, text: &str) {
        let prod = rust_production_text(text);
        let test = is_test_file(rel);
        for key in group1(&RUST_KEY_RE, text) {
            if !self.locale_keys.contains(key) {
                continue;
            }
            // 生产引用只数去掉注释与 #[cfg(test)] 之后还在的；其余记作测试引用
            let in_prod = !test && prod.contains(&format!("\"{key}\""));
            let file = if in_prod {
                rel.to_string()
            } else {
                format!("crates/test/{rel}")
            };
            self.add_use(key, &file);
        }
        // fmt_plural / UiText::plural 的复数变体键（`<key>.one` 等）由调用点隐式引用；调用在去掉注释与
        // #[cfg(test)] 之后还在的算生产引用，其余记作测试引用
        let prod_plural_keys = rust_plural_call_keys(&prod);
        let prod_plural: HashSet<&str> = prod_plural_keys.iter().copied().collect();
        for key in rust_plural_call_keys(text) {
            let in_prod = !test && prod_plural.contains(key);
            for cat in PLURAL_CATEGORIES {
                let variant = format!("{key}.{cat}");
                if self.locale_keys.contains(&variant) {
                    let file = if in_prod {
                        rel.to_string()
                    } else {
                        format!("crates/test/{rel}")
                    };
                    self.add_use(&variant, &file);
                }
            }
        }
        // 复数调用的字面键也核对缺键（r15b NEW-ci-03）；与 TS 静态调用同口径，只核对带点的。按出现顺序走，
        // 重复项由 dedup_pairs 去掉（与 JS 版遍历 Set 的顺序相同）
        if !test {
            for key in prod_plural_keys {
                if key.contains('.') && !self.locale_keys.contains(key) {
                    self.missing_static.push((rel.to_string(), key.to_string()));
                }
            }
        }
        // integrations 的 host.text("…") 也取文案；设置取值同名方法的键不带点，只核对带点的
        for re in [&*RUST_T_RE, &*RUST_TEXT_RE] {
            for key in group1(re, &prod) {
                if !test && !self.locale_keys.contains(key) {
                    self.missing_static.push((rel.to_string(), key.to_string()));
                }
            }
        }
        for prefix in group1(&RUST_FORMAT_RE, text) {
            if self.has_zh_prefix(prefix) {
                self.dynamic.push((rel.to_string(), prefix.to_string()));
            }
        }
    }
}

/// `t` / `fmt` / `tOr` / `fmtOr` 的模板头，或 `tEnum` / `tEnumOr` 的字面量 + `.`。
fn dynamic_prefix(name: &str, first: &FirstArg) -> Option<String> {
    match (name, first) {
        ("t" | "fmt" | "tOr" | "fmtOr", FirstArg::Template(head)) => Some(head.clone()),
        ("tEnum" | "tEnumOr", FirstArg::Literal(text)) => Some(format!("{text}.")),
        _ => None,
    }
}

struct FamilyReport {
    prefix: &'static str,
    source: Value,
    keys: Vec<String>,
}

struct Report {
    total_keys: usize,
    placeholder_mismatch: Vec<String>,
    only_zh: Vec<String>,
    only_en: Vec<String>,
    missing_static: Vec<(String, String)>,
    unregistered_dynamic: Vec<(String, String)>,
    invalid_families: Vec<String>,
    families: Vec<FamilyReport>,
    used_production: Vec<(String, Vec<String>)>,
    test_only: Vec<(String, Vec<String>)>,
    unused: Vec<String>,
}

fn read_locale(root: &Path, rel: &str) -> crate::Result<Map<String, Value>> {
    let text = util::read_text(&root.join(rel))?;
    match serde_json::from_str::<Value>(&text).map_err(|e| format!("{rel}：{e}"))? {
        Value::Object(map) => Ok(map),
        _ => Err(format!("{rel} 不是 JSON 对象").into()),
    }
}

fn sorted_keys(map: &Map<String, Value>) -> Vec<String> {
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort_by(|a, b| util::cmp_utf16(a, b));
    keys
}

/// 同一 `(文件, 值)` 只留第一次出现。
fn dedup_pairs(items: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|item| seen.insert(item.clone()))
        .collect()
}

fn source_files(root: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    walk(&root.join("src"), &[".ts", ".html"], &mut files)?;
    let mut rust = Vec::new();
    walk(&root.join("crates"), &[".rs"], &mut rust)?;
    // hm-ui 自 r13 主窗切到 WASM 起是出货代码，算引用来源（R7-X3 时它还是不进构建的 PoC，曾整目录排除）
    files.extend(rust);
    Ok(files)
}

/// 族证据里的 Rust 文件（不是 TS 的那几份）。
fn rust_sources(family: &Family) -> impl Iterator<Item = &'static str> {
    family
        .sources
        .iter()
        .copied()
        .filter(|s| !s.ends_with(".ts"))
}

fn family_reports(
    root: &Path,
    zh_keys: &[String],
    locale_keys: &HashSet<String>,
    invalid: &mut Vec<String>,
) -> crate::Result<Vec<FamilyReport>> {
    let mut reports = Vec::new();
    for family in FAMILIES {
        let keys: Vec<String> = zh_keys
            .iter()
            .filter(|k| k.starts_with(family.prefix))
            .filter(|k| family.keys.is_none_or(|allow| allow.contains(&k.as_str())))
            .cloned()
            .collect();
        if !family.sources.iter().any(|s| root.join(s).exists()) {
            invalid.push(format!(
                "{}: source 都不存在 {}",
                family.prefix,
                family.sources.join(" / ")
            ));
        } else if !rust_sources(family).any(|s| root.join(s).exists()) {
            invalid.push(format!(
                "{}: Rust 证据都不存在 {}",
                family.prefix,
                rust_sources(family).collect::<Vec<_>>().join(" / ")
            ));
        }
        if keys.is_empty() {
            invalid.push(format!("{}: locales 中没有匹配键", family.prefix));
        }
        let missing: Vec<&str> = family
            .keys
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|k| !locale_keys.contains(*k))
            .collect();
        if !missing.is_empty() {
            invalid.push(format!(
                "{}: 登记键不存在 {}",
                family.prefix,
                missing.join(", ")
            ));
        }
        if let Some(domain) = family.domain {
            let ts = match family.ts_domain {
                Some(read) => read(root)?,
                None => None,
            };
            let (values, drift) = merge_domains(family.prefix, ts, domain(root)?);
            invalid.extend(drift);
            // 子族（skin.issue. 挂在 skin. 之下）的键不算父族的
            invalid.extend(family_domain_problems(family.prefix, &values, &keys));
        }
        reports.push(FamilyReport {
            prefix: family.prefix,
            source: json!(family.sources),
            keys,
        });
    }
    Ok(reports)
}

/// 生产静态 / 仅测试 / 未引用三分（动态族里的键不参与）。
type UseSplit = (
    Vec<(String, Vec<String>)>,
    Vec<(String, Vec<String>)>,
    Vec<String>,
);

fn split_uses(
    zh_keys: &[String],
    dynamic_keys: &HashSet<&str>,
    uses: &HashMap<String, HashSet<String>>,
) -> UseSplit {
    let (mut used, mut test_only, mut unused) = (Vec::new(), Vec::new(), Vec::new());
    for key in zh_keys {
        if dynamic_keys.contains(key.as_str()) {
            continue;
        }
        let mut files: Vec<String> = uses
            .get(key)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        files.sort_by(|a, b| util::cmp_utf16(a, b));
        let production: Vec<String> = files.iter().filter(|f| !is_test_file(f)).cloned().collect();
        if !production.is_empty() {
            used.push((key.clone(), production));
        } else if !files.is_empty() {
            test_only.push((key.clone(), files));
        } else {
            unused.push(key.clone());
        }
    }
    (used, test_only, unused)
}

fn analyze(root: &Path) -> crate::Result<Report> {
    let zh = read_locale(root, "locales/zh-CN.json")?;
    let en = read_locale(root, "locales/en-US.json")?;
    let zh_keys = sorted_keys(&zh);
    let en_keys = sorted_keys(&en);
    let locale_keys: HashSet<String> = zh_keys.iter().chain(&en_keys).cloned().collect();
    let mut scan = Scan {
        locale_keys: &locale_keys,
        zh_keys: &zh_keys,
        uses: HashMap::new(),
        missing_static: Vec::new(),
        dynamic: Vec::new(),
    };
    for file in source_files(root)? {
        let rel = util::rel_slash(root, &file);
        let text = util::read_text(&file)?;
        if rel.ends_with(".ts") {
            scan.scan_ts(&rel, &text);
        } else if rel.ends_with(".html") {
            scan.scan_html(&rel, &text);
        } else {
            scan.scan_rust(&rel, &text);
        }
    }
    let mut invalid_families = Vec::new();
    let families = family_reports(root, &zh_keys, &locale_keys, &mut invalid_families)?;
    let dynamic_keys: HashSet<&str> = families
        .iter()
        .flat_map(|f| f.keys.iter().map(String::as_str))
        .collect();
    let unregistered: Vec<(String, String)> = scan
        .dynamic
        .into_iter()
        .filter(|(_, prefix)| !FAMILIES.iter().any(|f| prefix.starts_with(f.prefix)))
        .collect();
    let (used_production, test_only, unused) = split_uses(&zh_keys, &dynamic_keys, &scan.uses);
    Ok(Report {
        total_keys: zh_keys.len(),
        placeholder_mismatch: placeholder_mismatches(&zh, &en),
        only_zh: zh_keys
            .iter()
            .filter(|k| !en.contains_key(k.as_str()))
            .cloned()
            .collect(),
        only_en: en_keys
            .iter()
            .filter(|k| !zh.contains_key(k.as_str()))
            .cloned()
            .collect(),
        missing_static: dedup_pairs(scan.missing_static),
        unregistered_dynamic: dedup_pairs(unregistered),
        invalid_families,
        families,
        used_production,
        test_only,
        unused,
    })
}

/// 门禁问题（`--check` 有任一条即退出码 1；JS 版 `gateProblems` 同序同措辞）。r15b NEW-ci-04 起「生产与
/// 测试都不引用的键」也算：这条锁此前只在 npm 用例 IR2-D-15，去 npm 后由本任务（pre-push 与 CI 都跑
/// `i18n-audit --check`）接住。
fn gate_problems(r: &Report) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(r.only_zh.iter().map(|k| format!("en-US 缺键 {k}")));
    out.extend(r.only_en.iter().map(|k| format!("zh-CN 缺键 {k}")));
    out.extend(
        r.missing_static
            .iter()
            .map(|(file, key)| format!("{file} 引用了缺失键 {key}")),
    );
    out.extend(r.unregistered_dynamic.iter().map(|(file, prefix)| {
        format!("{file} 的动态前缀 {prefix} 未在 DYNAMIC_I18N_FAMILIES 登记")
    }));
    out.extend(r.invalid_families.iter().cloned());
    out.extend(
        r.placeholder_mismatch
            .iter()
            .map(|item| format!("占位符不一致 {item}")),
    );
    out.extend(r.unused.iter().map(|k| format!("未引用键 {k}")));
    out
}

fn render_report(r: &Report) -> String {
    let dynamic_count = r
        .families
        .iter()
        .flat_map(|f| f.keys.iter())
        .collect::<HashSet<_>>()
        .len();
    let problems = gate_problems(r);
    let family_list = r
        .families
        .iter()
        .map(|f| format!("{}({})", f.prefix, f.keys.len()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut lines = vec![
        format!(
            "i18n 键 {}：生产静态 {} / 动态族 {dynamic_count} / 仅测试 {} / 未引用 {}",
            r.total_keys,
            r.used_production.len(),
            r.test_only.len(),
            r.unused.len()
        ),
        format!("动态键族 {}：{family_list}", r.families.len()),
        format!("门禁问题 {}", problems.len()),
    ];
    lines.extend(problems.iter().map(|p| format!("  ✖ {p}")));
    if !r.test_only.is_empty() {
        let items: Vec<String> = r.test_only.iter().map(|(k, _)| format!("  {k}")).collect();
        lines.push(format!("\n仅测试引用：\n{}", items.join("\n")));
    }
    if !r.unused.is_empty() {
        let items: Vec<String> = r.unused.iter().map(|k| format!("  {k}")).collect();
        lines.push(format!("\n真正未引用：\n{}", items.join("\n")));
    }
    lines.join("\n")
}

/// `--json`：与 JS 版 `JSON.stringify(report, null, 2)` 同字段、同顺序。
fn report_json(r: &Report) -> Value {
    let key_files = |items: &[(String, Vec<String>)]| -> Vec<Value> {
        items
            .iter()
            .map(|(key, files)| json!({ "key": key, "files": files }))
            .collect()
    };
    json!({
        "totalKeys": r.total_keys,
        "placeholderMismatch": r.placeholder_mismatch,
        "localeMismatch": { "onlyZh": r.only_zh, "onlyEn": r.only_en },
        "missingStatic": r.missing_static.iter().map(|(file, key)| json!({ "file": file, "key": key })).collect::<Vec<_>>(),
        "unregisteredDynamic": r.unregistered_dynamic.iter().map(|(file, prefix)| json!({ "file": file, "prefix": prefix })).collect::<Vec<_>>(),
        "invalidFamilies": r.invalid_families,
        "families": r.families.iter().map(|f| json!({ "prefix": f.prefix, "source": f.source, "keys": f.keys })).collect::<Vec<_>>(),
        "usedProduction": key_files(&r.used_production),
        "testOnly": key_files(&r.test_only),
        "unused": r.unused,
    })
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let json_mode = args.iter().any(|a| a == "--json");
    let check = args.iter().any(|a| a == "--check");
    let report = analyze(&util::repo_root()?)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&report_json(&report))?);
    } else {
        println!("{}", render_report(&report));
    }
    if check && !gate_problems(&report).is_empty() {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// r13-xtask ③：复数类别、显式登记的测试文件、动态键族登记表与 JS 版逐条相同（前缀、证据文件列表、
    /// 收窄的键、是否有值域读法；值域读法本身各有用例）。
    #[test]
    fn constants_match_js() {
        use crate::js_consts;
        let js = js_consts::script("i18n-audit.mjs");
        assert_eq!(
            js_consts::string_list(&js, "PLURAL_CATEGORIES"),
            PLURAL_CATEGORIES
        );
        assert_eq!(
            js_consts::string_list(&js, "TEST_SUPPORT_GATED_FILES"),
            TEST_SUPPORT_GATED_FILES
        );
        let objects = js_consts::object_list(&js, "DYNAMIC_I18N_FAMILIES");
        assert_eq!(objects.len(), FAMILIES.len(), "族的条数");
        for (object, fam) in objects.iter().zip(FAMILIES) {
            let prefix = js_consts::field_string(object, "prefix");
            assert_eq!(prefix.as_deref(), Some(fam.prefix), "{object}");
            // r15-xtask-finish：每族的证据都写成列表（TS 在前、Rust 在后）
            assert_eq!(
                js_consts::field_list(object, "source").as_deref(),
                Some(
                    fam.sources
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect::<Vec<_>>()
                        .as_slice()
                ),
                "{} 的 source",
                fam.prefix
            );
            assert_eq!(
                js_consts::field_list(object, "keys"),
                fam.keys
                    .map(|keys| keys.iter().map(|k| (*k).to_string()).collect::<Vec<_>>()),
                "{} 的 keys",
                fam.prefix
            );
            assert_eq!(
                object.contains("domain:"),
                fam.domain.is_some(),
                "{} 的 domain",
                fam.prefix
            );
        }
    }

    /// 平移 `src/test/i18nAudit.test.ts` ①：Rust 的注释与 #[cfg(test)] 条目从生产文本里剥掉。
    #[test]
    fn rust_production_text_strips_comments_and_cfg_test() {
        let src = [
            "fn live() { host.t(\"status.live\"); } // 注释里的 \"status.comment\"",
            "/* 块注释 \"status.block\" */",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { assert_eq!(x.t(\"status.testonly\"), 1); { nested(); } }",
            "}",
            "fn after() { host.t(\"status.after\"); let url = \"http://x\"; }",
        ]
        .join("\n");
        let prod = rust_production_text(&src);
        assert!(prod.contains("\"status.live\""));
        assert!(prod.contains("\"status.after\""));
        assert!(prod.contains("\"http://x\""), "字符串里的 // 不是注释");
        for gone in ["status.comment", "status.block", "status.testonly"] {
            assert!(!prod.contains(gone), "{gone} 不该留在生产文本里");
        }
    }

    /// r15b NEW-ci-02（与 `src/test/i18nAudit.test.ts` 同名用例同输入）：行注释 / 字符串 / 字符字面量里的
    /// `/*` 不开块注释，块注释可嵌套，raw 串原样保留，生命周期不开字符字面量。
    #[test]
    fn rust_comment_lexer_ignores_block_openers_in_line_comments_and_strings() {
        let src = [
            "/// 同步到 cloud/* 的数据（文档注释里的 /*）",
            "fn toggles() { host.t(\"onboard.privacy.cloud\"); }",
            "//! 模块注释 /* 也不算",
            "fn glob() { let g = \"**/*.rs\"; host.t(\"status.glob\"); }",
            "fn quote() { let q = '\"'; let e = '\\''; host.t(\"status.quote\"); }",
            "fn raw() { let r = r#\"say \"/*\" here\"#; host.t(\"status.raw\"); }",
            "fn life<'a>(x: &'a str) -> &'a str { host.t(\"status.life\"); x }",
            "/* 外层 /* 内层 \"status.inner\" */ 仍在注释 \"status.outer\" */",
            "fn tail() { host.t(\"status.tail\"); } // 行尾 */",
            "*/ fn after() { host.t(\"status.end\"); }",
        ]
        .join("\n");
        let prod = rust_production_text(&src);
        for kept in [
            "onboard.privacy.cloud",
            "status.glob",
            "status.quote",
            "status.raw",
            "status.life",
            "status.tail",
            "status.end",
        ] {
            assert!(
                prod.contains(&format!("\"{kept}\"")),
                "{kept} 应留在生产文本里"
            );
        }
        assert!(prod.contains("\"**/*.rs\""), "字符串里的 /* 原样保留");
        assert!(prod.contains("r#\"say \"/*\" here\"#"), "raw 串原样保留");
        for gone in [
            "cloud/*",
            "模块注释",
            "status.inner",
            "status.outer",
            "行尾",
        ] {
            assert!(!prod.contains(gone), "{gone} 不该留在生产文本里");
        }
        // 多字节字符紧挨着分隔符也不会切坏 UTF-8；字符字面量里的非 BMP 字符按一个字符算
        assert_eq!(strip_rust_comments("“x”/*注*/'😀'é//尾"), "“x” '😀'é");
    }

    /// r15-ext-i18n-plural（平移 `src/test/i18nAudit.test.ts` 同名用例）：Rust 的
    /// `tr.fmt_plural("…")` / `UiText::plural("…")` / `.format_plural("…")` 取第一个实参的字面键（实参换行也算），
    /// `fmt_plural_num(<句柄>, "…")` 取第二个（r15b NEW-ci-03）；键是变量、名字只是后缀相同（`my_fmt_plural`）、
    /// 局部 `plural(…)`、`fmt_plural_num` 的定义都不算。
    #[test]
    fn rust_plural_calls_pick_literal_first_arg() {
        let src = [
            "let a = tr.fmt_plural(\"deck.cards\", n, &[]);",
            "let b = tr.fmt_plural(",
            "    \"settings.streamer.twitchConnectWaiting\",",
            "    minutes_left(d, now_ms),",
            "    &vars,",
            ");",
            "let c = hm_contract::UiText::plural(\"status.loopRestarts\", r, no_vars());",
            "let d = tr.fmt_plural(key, n, &[]);",
            "let e = fmt_plural_num(tr, \"x.num\", 1.0, &[]);",
            "let f = plural(\"x.local\", 1);",
            "let g = my_fmt_plural(\"x.prefixed\", 1);",
            "let h = dict.format_plural(\"x.dict\", n, &[]);",
            "let i = fmt_plural_num(env.app.tr, \"x.path\", 2.5, &[]);",
            "fn fmt_plural_num(tr: Tr, key: &str, n: f64) {}",
            "let j = my_format_plural(\"x.mine\", 1);",
        ]
        .join("\n");
        assert_eq!(
            rust_plural_call_keys(&src),
            [
                "deck.cards",
                "settings.streamer.twitchConnectWaiting",
                "status.loopRestarts",
                "x.num",
                "x.dict",
                "x.path",
            ]
        );
    }

    /// r15-ext-i18n-plural：Rust 复数调用隐式引用 `<key>.<类别>`；`#[cfg(test)]` 里的调用只算测试引用。
    #[test]
    fn rust_plural_calls_reference_variant_keys() {
        let zh_keys: Vec<String> = ["a.n", "a.n.one", "b.n", "b.n.one", "c.n", "c.n.few"]
            .iter()
            .map(|k| (*k).to_string())
            .collect();
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = Scan {
            locale_keys: &locale_keys,
            zh_keys: &zh_keys,
            uses: HashMap::new(),
            missing_static: Vec::new(),
            dynamic: Vec::new(),
        };
        let src = [
            "fn live() { tr.fmt_plural(\"a.n\", 1, &[]); UiText::plural(\"c.n\", 2, v); }",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { tr.fmt_plural(\"b.n\", 1, &[]); }",
            "}",
        ]
        .join("\n");
        scan.scan_rust("crates/hm-ui/src/x.rs", &src);
        let files = |key: &str| -> Vec<String> {
            let mut v: Vec<String> = scan
                .uses
                .get(key)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default();
            v.sort();
            v
        };
        assert_eq!(files("a.n.one"), ["crates/hm-ui/src/x.rs"]);
        assert_eq!(files("c.n.few"), ["crates/hm-ui/src/x.rs"]);
        assert_eq!(files("b.n.one"), ["crates/test/crates/hm-ui/src/x.rs"]);
    }

    /// r15b NEW-ci-03：生产代码里复数调用的字面键不在 locales 里要报缺键（此前打错键门禁仍是绿的）；
    /// `#[cfg(test)]` 条目、`*_tests.rs` 与不带点的键不报，同键只报一次。
    #[test]
    fn rust_plural_call_keys_are_checked_for_missing() {
        let zh_keys: Vec<String> = ["a.n", "a.n.one"]
            .iter()
            .map(|k| (*k).to_string())
            .collect();
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = Scan {
            locale_keys: &locale_keys,
            zh_keys: &zh_keys,
            uses: HashMap::new(),
            missing_static: Vec::new(),
            dynamic: Vec::new(),
        };
        let src = [
            "fn live() { tr.fmt_plural(\"a.n\", 1, &[]); d.format_plural(\"a.typo\", 2, &[]); }",
            "fn more() { UiText::plural(\"b.gone\", 1, v); tr.fmt_plural(\"nodot\", 1, &[]); }",
            "fn again() { UiText::plural(\"b.gone\", 2, v); }",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { tr.fmt_plural(\"c.testonly\", 1, &[]); }",
            "}",
        ]
        .join("\n");
        scan.scan_rust("crates/hm-ui/src/x.rs", &src);
        scan.scan_rust("crates/hm-ui/src/x_tests.rs", &src);
        let file = "crates/hm-ui/src/x.rs".to_string();
        assert_eq!(
            dedup_pairs(scan.missing_static),
            [
                (file.clone(), "a.typo".to_string()),
                (file, "b.gone".to_string())
            ]
        );
    }

    /// r15b NEW-ci-04（接替 npm 用例 IR2-D-15）：生产与测试都不引用的键进门禁，排在其余问题之后。
    #[test]
    fn unused_keys_are_gate_problems() {
        let report = Report {
            total_keys: 3,
            placeholder_mismatch: Vec::new(),
            only_zh: vec!["a.zhOnly".to_string()],
            only_en: Vec::new(),
            missing_static: Vec::new(),
            unregistered_dynamic: Vec::new(),
            invalid_families: Vec::new(),
            families: Vec::new(),
            used_production: vec![("a.used".to_string(), vec!["crates/x.rs".to_string()])],
            test_only: Vec::new(),
            unused: vec!["a.orphan".to_string()],
        };
        assert_eq!(
            gate_problems(&report),
            ["en-US 缺键 a.zhOnly", "未引用键 a.orphan"]
        );
        let text = render_report(&report);
        assert!(text.contains("门禁问题 2"), "{text}");
        assert!(text.contains("  ✖ 未引用键 a.orphan"), "{text}");
    }

    /// ⑥：两种语言同键的占位符集合对拍。
    #[test]
    fn placeholder_sets_are_compared() {
        let zh: Value = serde_json::from_str(r#"{"a":"{n} 张","b":"{w}-{l}","c":"无"}"#).unwrap();
        let en: Value =
            serde_json::from_str(r#"{"a":"{n} cards","b":"{w} wins","c":"none"}"#).unwrap();
        assert_eq!(
            placeholder_mismatches(zh.as_object().unwrap(), en.as_object().unwrap()),
            ["b：zh {l,w} ≠ en {w}"]
        );
    }

    /// ④：值域对拍——漏译与孤儿都报，复数变体按基键算。
    #[test]
    fn family_domain_checks() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            family_domain_problems(
                "skin.issue.",
                &s(&["a", "b"]),
                &s(&["skin.issue.a", "skin.issue.a.one", "skin.issue.z"])
            ),
            [
                "skin.issue.: 值域里的 b 没有文案键",
                "skin.issue.: skin.issue.z 不在值域里（孤儿）"
            ]
        );
        assert_eq!(
            family_domain_problems("rank.", &[], &[]),
            ["rank.: 值域读不出来（登记的 domain 读法失效）"]
        );
    }

    /// IR-G1c-12：`_tests.rs` 与登记的 test-support 文件算测试文件，生产文件不误伤。
    #[test]
    fn test_file_rules() {
        for f in [
            "crates/hm-app/src/stores_lock_tests.rs",
            "crates/hm-app/src/wiring_tests.rs",
            "crates/hm-data/src/matches/store_archetype_tests.rs",
            "crates/hm-core/src/test_support.rs",
            "src/test/i18nAudit.test.ts",
            "crates/test/crates/hm-app/src/x.rs",
        ] {
            assert!(is_test_file(f), "{f}");
        }
        assert!(!is_test_file("crates/hm-app/src/stores.rs"));
        assert!(!is_test_file("crates/hm-core/src/markers.rs"));
    }

    /// r15-xtask-finish：每族都有至少一份 Rust 证据（hm-ui 为主），删 TS 之后门禁不会因证据全失而红。
    #[test]
    fn every_family_has_rust_evidence_on_disk() {
        let root = util::repo_root().unwrap();
        for family in FAMILIES {
            let rust: Vec<&str> = rust_sources(family).collect();
            assert!(!rust.is_empty(), "{} 没有 Rust 证据", family.prefix);
            assert!(
                rust.iter().any(|s| root.join(s).is_file()),
                "{} 的 Rust 证据都不在：{}",
                family.prefix,
                rust.join(" / ")
            );
            // 列表里 TS 在前、Rust 在后（删 TS 时整段裁掉前缀即可）
            let first_rust = family.sources.iter().position(|s| !s.ends_with(".ts"));
            assert!(
                family.sources[first_rust.unwrap()..]
                    .iter()
                    .all(|s| !s.ends_with(".ts")),
                "{} 的证据顺序",
                family.prefix
            );
        }
    }

    /// r15-xtask-finish：值域改读 hm-contract 的 serde 枚举（不依赖 TS），TS 还在时与它取并集并对拍。
    #[test]
    fn domains_read_rust_enums_and_merge_with_ts() {
        let root = util::repo_root().unwrap();
        assert_eq!(
            rank_tier_domain(&root).unwrap(),
            ["bronze", "silver", "gold", "platinum", "diamond"]
        );
        assert_eq!(skin_issue_domain(&root).unwrap().len(), 19);
        let markers = marker_domain(&root).unwrap();
        assert_eq!(markers.len(), 18);
        assert_eq!(markers.first().map(String::as_str), Some("TAUNT"));
        assert_eq!(bg_pool_remaining_doubt_domain(&root).unwrap(), ["duo"]);
        // TS 文件还在时与 Rust 同序同集（仓库实物）
        for (ts, rust) in [
            (rank_tier_ts_domain(&root), rank_tier_domain(&root)),
            (skin_issue_ts_domain(&root), skin_issue_domain(&root)),
            (marker_ts_domain(&root), marker_domain(&root)),
        ] {
            if let Some(ts) = ts.unwrap() {
                assert_eq!(ts, rust.unwrap());
            }
        }
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(merge_domains("x.", None, s(&["a"])), (s(&["a"]), None));
        assert_eq!(
            merge_domains("x.", Some(s(&["b", "a"])), s(&["a", "b"])),
            (s(&["b", "a"]), None)
        );
        assert_eq!(
            merge_domains("x.", Some(s(&["a", "t"])), s(&["a", "r"])),
            (
                s(&["a", "t", "r"]),
                Some("x.: 值域 TS 与 Rust 不一致（只在 TS：t；只在 Rust：r）".to_string())
            )
        );
        // TS 文件不在：读法返回 None，不算错
        assert_eq!(
            ts_const_string_array(&root, "src/shared/__gone__.ts", "X").unwrap(),
            None
        );
    }

    #[test]
    fn dynamic_prefixes() {
        assert_eq!(
            dynamic_prefix("t", &FirstArg::Template("gt.".into())).as_deref(),
            Some("gt.")
        );
        assert_eq!(
            dynamic_prefix("tEnum", &FirstArg::Literal("class".into())).as_deref(),
            Some("class.")
        );
        assert_eq!(
            dynamic_prefix("plural", &FirstArg::Template("x.".into())),
            None
        );
        assert_eq!(strip_plural("a.b.one"), "a.b");
        assert_eq!(strip_plural("a.bone"), "a.bone");
    }
}
