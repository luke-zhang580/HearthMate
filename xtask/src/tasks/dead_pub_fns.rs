//! `dead-pub-fns`：生产不可达的 `pub fn` 棘轮与 `Result<_, String>` 棘轮。
//!
//! 扫 `hm-core` / `hm-data` / `hm-memory` / `hm-domain` / `hm-app` 生产代码里定义的 `pub fn` / `pub(crate) fn`
//! （含 `impl` 块里缩进的方法），统计名字在**全工作区生产代码**（`crates/` 与 `xtask/`）里另有几处出现；0 处即
//! 「生产不可达」，再按测试代码里有没有出现分成「仅测试引用」与「零引用」。口径（词法级）：
//!   - 生产代码 = 去掉注释 / 字符串、测试 cfg 条目后的源码；排除仅由 test 或约定的
//!     `test-support` feature 启用的条目；其他 feature / 生产分支不排除（`test-support` 只在 dev-dependencies
//!     里打开、不进 default，由 `repo_locks::test_support_feature_stays_in_dev_dependencies` 守住）；
//!     `tests/`、`benches/`、`*_tests.rs`、`test_support.rs`、`hm-golden` 整个 crate，以及只在 `cfg(test)` 下
//!     编译的 xtask 源码锁（`xtask/src/locks/`、`repo_locks.rs`）算测试；
//!   - `xtask/` 只当引用来源（`build-cards-snapshot` 调 `covers_build` 这类），不当定义方；
//!   - 引用 = 名字作为小写标识符出现（一行记一次）；`new` / `default` / `fmt` / `from` 跳过；不算引用的：
//!     - 定义自己的签名与函数体里（递归）；已判生产不可达的 `pub fn` 函数体里（传递不可达，反复迭代到不动点）；
//!     - 所在 crate 按 manifest 的 `hm-*` 依赖（传递闭包）够不着定义方 crate 的（hm-domain 调不到 hm-app）；
//!     - 别的文件里的裸名字 / `self.名字` / `Self::名字`，而那个文件自己也定义了同名 `fn`（任意可见性）——
//!       `engine_host.rs` 的 `self.request(…)` 调的是它自己的私有 `fn request`；带别的接收者或路径的
//!       （`loader.x()`、`a::x`）、`use` 语句里的、同名**方法**函数体里的裸调用 `x(…)`（方法不能裸调，
//!       只能是 glob 导入的自由函数）照算；
//!     - 第一个参数是 `self` 的方法：只认 `.名字(` / `.名字::<` / `路径::名字`，同名字段（`timings.request`）、
//!       变量与参数（`let request`）不算；
//!   - serde 属性里按字符串写的函数路径（`serialize_with = "…"` 等）算生产引用。
//!
//! 限制（没有类型信息，做不到精确）：
//!   - 漏报：不同类型的同名方法互相续命——`x.request(…)` 出现在够得着的 crate 里，就给每个叫 `request` 的
//!     定义各记一次；同一文件里两个同名 `pub fn` 也互相续命；普通函数的同名变量 / 字段照算引用。
//!   - 误报：文件里自己定义了 `fn x`，又裸调 / `self.x()` 调了别处的 `x`（trait 默认方法经 `self.x()` 调到
//!     别的文件里的 `pub fn` 一类）时，这次调用被记给本文件的 `x`；宏展开出的调用看不见。误判一个，它函数体里
//!     调用的 `pub fn` 也会跟着传递判成不可达——带「生产调用方都已不可达」的条目，先确认上游那个是真死代码。
//!   - 函数体按花括号配对、签名里的 `;` / `{` 按圆括号与方括号外的第一个算，`fn f() -> Foo<{ N }>` 一类
//!     签名会提前截断（只会少报）。
//!
//! 两道自检防止静默放行：扫到的定义数不超过 [`MIN_DEFS`] 时判定扫描异常；
//! [`GONE_PUB_FNS`] 中登记的名字不许重新成为生产不可达。
//! 「serde 字符串引用确实被认作生产引用」的实仓断言在单测里（`real_repo_scan_is_sane`）。
//!
//! 用法：`cargo xtask dead-pub-fns`，逐条打印；任一棘轮超上限、自检不过或有回流，退出码 1。参数一律忽略。
//! 上限常量由编排者合并后统一改，只降不升。
//!
//! 扫描范围与名字解析规则是棘轮口径的一部分；调整口径后必须重新核对实物，
//! 不得通过遗漏定义方或引用来源让测量静默变绿。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;

use super::lint_attrs::{list_rust_files, mask_cfg_test_source, mask_rust_source, masked_span_at};
use crate::util;

/// 生产不可达的 `pub fn` 上限（零引用 + 仅测试引用）。清理后实测为零，只许下调。
const DEAD_PUB_FN_MAX: usize = 0;

/// `Result<_, String>` 的棘轮上限，只许减少；错误类型迁移后需核对实仓计数。
const STRING_ERROR_RESULT_MAX: usize = 14;

/// 生产源码中硬编码卡牌 ID 唯一值棘轮上限（AR-01），只降不升；新逐卡规则一律进 `data/rules/`。
const HARDCODED_CARD_ID_MAX: usize = 584;
/// `hm-ui` 生产源码硬编码卡牌 ID 上限：纯渲染层严禁写死具体卡号，必须为 0。
const UI_HARDCODED_CARD_ID_MAX: usize = 0;

/// 扫描自检：定义方 crate 里扫到的 `pub fn` 不超过这个数就说明扫描坏了（路径 / 正则失灵时棘轮会空转变绿）。
const MIN_DEFS: usize = 500;

/// 不可达回流名单：这些名字若再次落入「零引用 / 仅测试引用」则报错。
/// 仍有生产调用的同名函数可以存在；检查目标是不可达状态。
const GONE_PUB_FNS: [&str; 11] = [
    "replay_with_report",
    "fetch_card_art_upstream",
    "list_corrupt_backups",
    "meta_stats_or_null",
    "demo_mode_enabled",
    "to_vm_map",
    "restore_user_data_files",
    "allows_host",
    "apply_bacon_subset_tag",
    "fetch_bg_leaderboard_region",
    "match_streak_from",
];

static CFG_TEST_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(concat!(
        r#"#\[<ws>*cfg<ws>*\(<ws>*(?:test|all<ws>*\(<ws>*test<ws>*(?:,[^\]]*)?\)|"#,
        r#"feature<ws>*=<ws>*"test-support"|any<ws>*\(<ws>*(?:"#,
        r#"test<ws>*,<ws>*feature<ws>*=<ws>*"test-support"|"#,
        r#"feature<ws>*=<ws>*"test-support"<ws>*,<ws>*test"#,
        r#")<ws>*,?<ws>*\))<ws>*\)<ws>*\]"#,
    ))
});
static WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"(?-u:\b)[a-z_][a-z_0-9]*(?-u:\b)"));
static SERDE_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?-u:\b)(?:serialize_with|deserialize_with|with|default|skip_serializing_if)<ws>*=<ws>*"([A-Za-z_][A-Za-z0-9_:]*)""#,
    )
});
static DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(r"^<ws>*pub(?:\(crate\))?<ws>+(?:const<ws>+)?fn<ws>+([a-z_0-9]+)")
});
/// 任意可见性的 `fn 名字`（掩码后的整份源码上找，用来定函数体范围与「本文件自己定义了同名 fn」）。
static FN_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"(?-u:\b)fn<ws>+([a-z_][a-z_0-9]*)"));
static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"(?-u:\b)Result<"));
/// 生产源码中的卡牌 ID 字符串字面量（含 `EX1_001`、`CORE_CS2_029`、`BG28_100_G`、`WORK_001e2`、`BE_EVENT_105`、`LEG_CS3_028` 等多段前缀）。
static CARD_ID_LITERAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r"^(?:CORE_|VAN_|LEG_|BG[0-9]*_|TB_|TUT_|HERO_|PROLOGUE_)?[A-Z]{2,8}[0-9]?(?:_[A-Z]{2,8}[0-9]?)?_[0-9]{2,4}[A-Za-z0-9_]*$",
    )
});

/// 定义方：这五个 crate 的生产 `pub fn`。hm-domain：从 hm-app 下沉的 `pub fn` 不登记就静默漏数。
/// hm-app：它是 `[lib]` + 薄 `main.rs`，模块全是 `pub mod`，rustc 不对 `pub` 条目报死代码。
const DEF_CRATES: [&str; 5] = ["hm-core", "hm-data", "hm-memory", "hm-domain", "hm-app"];
/// 不计引用的通用方法名。
const SKIP_NAMES: [&str; 4] = ["new", "default", "fmt", "from"];
/// 字符串错误棘轮统计的 crate。hm-domain：hm-app 的
/// `Result<_, String>` 随模块下沉搬过去时仍计数，不会从棘轮里静默消失；新 crate 起步计 0，上限不变。
const STRING_ERROR_CRATES: [&str; 4] = ["hm-core", "hm-data", "hm-app", "hm-domain"];

fn is_def_crate(name: &str) -> bool {
    DEF_CRATES.contains(&name)
}

fn is_skip_name(name: &str) -> bool {
    SKIP_NAMES.contains(&name)
}

fn is_string_error_crate(name: &str) -> bool {
    STRING_ERROR_CRATES.contains(&name)
}

/// 不在根工作区里的 crate（根 Cargo.toml `exclude`）：既不定义也不引用生产 `pub fn`。
fn is_outside_workspace(rel: &str) -> bool {
    rel.starts_with("crates/hm-ui/") || rel.starts_with("crates/hm-browser/")
}

/// `xtask/` 下全部 `.rs`（跳过 `target` 与点目录）：只当引用来源。
fn list_xtask_rust_files(root: &Path) -> crate::Result<Vec<String>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> crate::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                if name != "target" && !name.starts_with('.') {
                    walk(root, &entry.path(), out)?;
                }
            } else if file_type.is_file() && name.ends_with(".rs") {
                out.push(util::rel_slash(root, &entry.path()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, &root.join("xtask"), &mut out)?;
    out.sort();
    Ok(out)
}

/// 只在 `cfg(test)` 下编译的 xtask 模块（`xtask/src/main.rs` 里的 `#[cfg(test)] mod locks;` / `mod repo_locks;`）：
/// 目录前缀或文件路径。
const XTASK_TEST_MODULES: [&str; 2] = ["xtask/src/locks/", "xtask/src/repo_locks.rs"];

/// 整份文件都算测试的路径（相对仓库根，`/` 分隔）。
pub(crate) fn is_test_file(rel: &str) -> bool {
    rel.contains("/tests/")
        || rel.ends_with("_tests.rs")
        || rel.contains("/benches/")
        || rel.ends_with("test_support.rs")
        || rel.starts_with("crates/hm-golden/")
        || XTASK_TEST_MODULES.iter().any(|m| rel.starts_with(m))
}

fn line_at(text: &str, idx: usize) -> usize {
    text.as_bytes()[..idx.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

/// `#[cfg(test)]` 条目的终点（字节下标）：带花括号的到配对的 `}`；不带的到圆括号外的第一个
/// `;` 或 `,`；结构体最后一项没有逗号时到所在块的 `}`（不含）。
fn cfg_item_end(b: &[u8], from: usize) -> usize {
    let mut j = from;
    let mut depth = 0i64;
    let mut parens = 0i64;
    let mut started = false;
    while j < b.len() {
        match b[j] {
            b'{' => {
                depth += 1;
                started = true;
            }
            b'}' => {
                if !started {
                    break;
                }
                depth -= 1;
                if depth == 0 {
                    j += 1;
                    break;
                }
            }
            b'(' | b'[' if !started => parens += 1,
            b')' | b']' if !started => parens -= 1,
            b';' | b',' if !started && parens == 0 => {
                j += 1;
                break;
            }
            _ => {}
        }
        j += 1;
    }
    j
}

/// 逐行标出测试 cfg 条目。接收原源码，以免普通掩码丢失 feature 名后误判生产 feature。
pub(crate) fn cfg_test_line_mask(src: &str) -> Vec<bool> {
    let masked = mask_cfg_test_source(src);
    let mut mask = vec![false; masked.split('\n').count()];
    for m in CFG_TEST_RE.find_iter(&masked) {
        let end = cfg_item_end(masked.as_bytes(), m.end());
        let first = line_at(&masked, m.start());
        let last = line_at(&masked, end);
        for slot in mask.iter_mut().take(last + 1).skip(first) {
            *slot = true;
        }
    }
    mask
}

/// serde 属性里按字符串写的函数路径 → 末段函数名（`serialize_with = "crate::cards::f"` → `f`）。
fn serde_string_refs(line: &str) -> Vec<&str> {
    SERDE_REF_RE
        .captures_iter(line)
        .filter_map(|c| c.get(1))
        .filter_map(|m| m.as_str().split("::").last())
        .collect()
}

/// 掩码源码里 `fn` 名字之后（字节下标）起函数体的终点：圆括号 / 方括号外的第一个 `{` 到配对的 `}`；
/// 先遇到 `;`（没有函数体的声明）就停在那儿。
fn fn_body_end(b: &[u8], from: usize) -> usize {
    let mut nest = 0i64;
    let mut j = from;
    while j < b.len() {
        match b[j] {
            b'(' | b'[' => nest += 1,
            b')' | b']' => nest -= 1,
            b';' if nest == 0 => return j,
            b'{' if nest == 0 => return cfg_item_end(b, j),
            _ => {}
        }
        j += 1;
    }
    j
}

/// 各行起点的字节下标（配合 [`line_index`] 二分查行号，免得每个 `fn` 都从头数换行）。
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

/// 字节下标所在的行（0 起）。
fn line_index(starts: &[usize], idx: usize) -> usize {
    starts.partition_point(|&s| s <= idx).saturating_sub(1)
}

struct Def {
    name: String,
    file: String,
    /// [`Counts::files`] 里的下标。
    file_id: usize,
    krate: String,
    /// 第一个参数是 `self`（`&self` / `self: &Arc<Self>` 等）：只能以 `.名字(` / `路径::名字` 调用。
    method: bool,
    line: usize,
    /// 函数体最后一行（1 起；没有函数体就是定义行）。
    end: usize,
    /// 后续不动点迭代才判为不可达的函数：生产里的调用方都已是生产不可达的 `pub fn`。
    transitive: bool,
}

/// 一行生产代码对某个名字的引用（一行记一次，下面四个标记按这一行的各处出现取并）。
///
/// 「强」= 带别的接收者或路径（`x.name`、`a::name`，`self.` / `Self::` 除外）：本文件自己有同名 `fn` 也照算；
/// 「弱」= 裸名字、`self.name`、`Self::name`：本文件自己有同名 `fn` 时记给本文件的。
/// 「调用形」= `.name(` / `.name::<` 或任何 `路径::name`（含当函数指针传的 `Self::name`）。
#[derive(Clone, Copy, Default)]
struct Ref {
    file: usize,
    line: usize,
    strong: bool,
    weak: bool,
    strong_call: bool,
    weak_call: bool,
    /// 有一处是裸调用 `name(`：在本文件同名**方法**的函数体里时只可能是别处的自由函数（方法不能裸调）。
    bare_call: bool,
    /// 只靠 serde 字符串引用记上的（同一行另有同名标识符的不算）。
    serde: bool,
}

/// 行范围 `(首行, 末行)`，1 起、含两端。
type Span = (usize, usize);

#[derive(Default)]
struct Counts {
    files: Vec<String>,
    /// 与 `files` 同下标：所属 crate（`crates/<名>/…` 的目录名；`xtask/…` 记 `xtask`）。
    file_crates: Vec<String>,
    prod: HashMap<String, Vec<Ref>>,
    test: HashMap<String, usize>,
    /// 名字 → 文件下标 → 该文件生产代码里同名 `fn`（任意可见性）的 `(行范围, 是方法)`。
    local_fns: HashMap<String, HashMap<usize, Vec<(Span, bool)>>>,
    /// crate → 它能引用到的 crate（自己 + manifest 里 `hm-*` 依赖的传递闭包）。`None` 或查不到 = 不过滤。
    reach: Option<HashMap<String, HashSet<String>>>,
}

impl Counts {
    /// 第 `file` 个文件所属的 crate 能不能引用到 `krate` 里的条目。
    fn can_reach(&self, file: usize, krate: &str) -> bool {
        let from = self.file_crates.get(file).map_or("", String::as_str);
        self.reach
            .as_ref()
            .and_then(|r| r.get(from))
            .is_none_or(|set| set.contains(krate))
    }
}

/// 文件所属的 crate：`crates/<名>/…` 取目录名，其余（`xtask/…`）取第一段。
fn crate_of(rel: &str) -> &str {
    let mut parts = rel.split('/');
    match parts.next() {
        Some("crates") => parts.next().unwrap_or(""),
        first => first.unwrap_or(""),
    }
}

/// manifest 里出现的 `hm-*` 依赖名（`hm-x = …`、`hm-x.workspace = true`、`[….dependencies.hm-x]`；
/// dev-dependencies 也算——多算只会少报）。
fn manifest_deps(toml: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let key = match line.strip_prefix('[') {
            Some(header) => header
                .trim_end_matches(']')
                .rsplit_once("dependencies.")
                .map_or("", |(_, name)| name),
            None => line,
        };
        let name: String = key
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let rest = key[name.len()..].trim_start();
        let is_key = line.starts_with('[') || rest.starts_with('=') || rest.starts_with('.');
        if name.starts_with("hm-") && is_key {
            out.insert(name);
        }
    }
    out
}

/// 各 crate 能引用到的 crate（依赖的传递闭包，含自己）。manifest 读不到的 crate 不登记（不过滤）。
fn crate_reach(root: &Path, crates: &HashSet<String>) -> HashMap<String, HashSet<String>> {
    let direct: HashMap<&str, HashSet<String>> = crates
        .iter()
        .filter_map(|c| {
            let manifest = if c == "xtask" {
                root.join("xtask/Cargo.toml")
            } else {
                root.join("crates").join(c).join("Cargo.toml")
            };
            let toml = std::fs::read_to_string(manifest).ok()?;
            Some((c.as_str(), manifest_deps(&toml)))
        })
        .collect();
    let mut reach = HashMap::new();
    for &c in direct.keys() {
        let mut seen: HashSet<String> = HashSet::from([c.to_string()]);
        let mut stack = vec![c.to_string()];
        while let Some(cur) = stack.pop() {
            for dep in direct.get(cur.as_str()).into_iter().flatten() {
                if seen.insert(dep.clone()) {
                    stack.push(dep.clone());
                }
            }
        }
        reach.insert(c.to_string(), seen);
    }
    reach
}

/// `p` 以独立的单词 `word` 结尾（`self.` 前面不是 `myself` 这种）。
fn ends_with_word(p: &str, word: &str) -> bool {
    p.strip_suffix(word).is_some_and(|head| {
        !head
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// 一处出现的 `(强, 调用形)`（含义见 [`Ref`]）。
fn classify_occurrence(before: &str, after: &str) -> (bool, bool) {
    if let Some(p) = before.strip_suffix("::") {
        (!ends_with_word(p, "Self"), true)
    } else if let Some(p) = before.strip_suffix('.') {
        let call = after.starts_with('(') || after.starts_with("::");
        (!ends_with_word(p, "self"), call)
    } else {
        (false, false)
    }
}

static USE_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"^<ws>*(?:pub(?:\([a-z:<ws>]+\))?<ws>+)?use<ws>"));
static SELF_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(r"^<ws>*(?:&<ws>*(?:'[a-z_0-9]+<ws>+)?)?(?:mut<ws>+)?self(?:$|[^A-Za-z0-9_])")
});

/// 掩码源码里 `fn` 名字之后（字节下标）的第一个参数是不是 `self`：跳过泛型参数表（`->` 不算闭合），
/// 取 `(` 之后到第一个 `,` / `)` 的那段。
fn has_self_receiver(text: &str, from: usize) -> bool {
    let b = text.as_bytes();
    let mut j = from;
    let mut angle = 0i64;
    while j < b.len() {
        match b[j] {
            b'-' if b.get(j + 1) == Some(&b'>') => j += 1,
            b'<' => angle += 1,
            b'>' => angle -= 1,
            b'(' if angle == 0 => break,
            b'{' | b';' if angle == 0 => return false,
            _ => {}
        }
        j += 1;
    }
    let rest = text.get(j + 1..).unwrap_or("");
    let first = rest.split([',', ')']).next().unwrap_or("");
    SELF_PARAM_RE.is_match(first)
}

fn scan_file(rel: &str, src: &str, counts: &mut Counts, defs: &mut Vec<Def>) {
    let masked = mask_rust_source(src);
    let mask = cfg_test_line_mask(src);
    let test_file = is_test_file(rel);
    let is_test_line = |i: usize| test_file || mask.get(i).copied().unwrap_or(false);
    let raw_lines: Vec<&str> = src.split('\n').collect();
    let crate_name = crate_of(rel);
    let file = counts.files.len();
    counts.files.push(rel.to_string());
    counts.file_crates.push(crate_name.to_string());
    let starts = line_starts(&masked);
    // (名字, 定义行) → (函数体末行, 第一个参数是 self)
    let mut fns: HashMap<(&str, usize), (usize, bool)> = HashMap::new();
    for c in FN_RE.captures_iter(&masked) {
        let (Some(all), Some(name)) = (c.get(0), c.get(1)) else {
            continue;
        };
        let line = line_index(&starts, all.start());
        if is_test_line(line) {
            continue;
        }
        let end = line_index(&starts, fn_body_end(masked.as_bytes(), name.end())) + 1;
        let method = has_self_receiver(&masked, name.end());
        fns.insert((name.as_str(), line + 1), (end, method));
        counts
            .local_fns
            .entry(name.as_str().to_string())
            .or_default()
            .entry(file)
            .or_default()
            .push(((line + 1, end), method));
    }
    let mut in_use = false;
    for (i, line) in masked.split('\n').enumerate() {
        if is_test_line(i) {
            let words: HashSet<&str> = WORD_RE.find_iter(line).map(|m| m.as_str()).collect();
            for w in words {
                *counts.test.entry(w.to_string()).or_default() += 1;
            }
            continue;
        }
        // `use` 语句（可跨行）里的名字是路径导入：`use m::{x, y};` 的 `x` 前面没有 `::` 也算强引用
        in_use |= USE_RE.is_match(line);
        let mut words: HashMap<&str, Ref> = HashMap::new();
        for m in WORD_RE.find_iter(line) {
            let (before, after) = (&line[..m.start()], &line[m.end()..]);
            let (strong, call) = if in_use {
                (true, true)
            } else {
                classify_occurrence(before, after)
            };
            let r = words.entry(m.as_str()).or_default();
            if strong {
                r.strong = true;
                r.strong_call |= call;
            } else {
                r.weak = true;
                r.weak_call |= call;
                r.bare_call |=
                    !before.ends_with('.') && !before.ends_with("::") && after.starts_with('(');
            }
        }
        if line.contains(';') {
            in_use = false;
        }
        for name in serde_string_refs(raw_lines.get(i).copied().unwrap_or("")) {
            words.entry(name).or_insert(Ref {
                strong: true,
                strong_call: true,
                serde: true,
                ..Ref::default()
            });
        }
        for (w, r) in words {
            counts.prod.entry(w.to_string()).or_default().push(Ref {
                file,
                line: i + 1,
                ..r
            });
        }
        if !is_def_crate(crate_name) {
            continue;
        }
        if let Some(name) = DEF_RE.captures(line).and_then(|c| c.get(1)) {
            let name = name.as_str();
            let (end, method) = fns.get(&(name, i + 1)).copied().unwrap_or((i + 1, false));
            defs.push(Def {
                name: name.to_string(),
                file: rel.to_string(),
                file_id: file,
                krate: crate_name.to_string(),
                method,
                line: i + 1,
                end,
                transitive: false,
            });
        }
    }
}

fn in_spans(spans: Option<&Vec<Span>>, line: usize) -> bool {
    spans.is_some_and(|s| {
        s.iter()
            .any(|&(first, last)| (first..=last).contains(&line))
    })
}

/// `d` 在生产代码里有没有一处算数的引用（口径见头注释）。`dead_bodies`：文件下标 → 已判生产不可达的
/// `pub fn` 的行范围；`with_serde = false` 时不算 serde 字符串引用。
fn has_live_ref(
    counts: &Counts,
    d: &Def,
    dead_bodies: &HashMap<usize, Vec<Span>>,
    with_serde: bool,
) -> bool {
    let Some(refs) = counts.prod.get(&d.name) else {
        return false;
    };
    let locals = counts.local_fns.get(&d.name);
    refs.iter().any(|r| {
        let (strong, weak) = if d.method {
            (r.strong_call, r.weak_call)
        } else {
            (r.strong, r.weak)
        };
        if !(strong || weak) || (r.serde && !with_serde) || !counts.can_reach(r.file, &d.krate) {
            return false;
        }
        if r.file == d.file_id {
            if (d.line..=d.end).contains(&r.line) {
                return false;
            }
        } else if !strong {
            if let Some(spans) = locals.and_then(|m| m.get(&r.file)) {
                let free_fn_call_in_method = r.bare_call
                    && spans
                        .iter()
                        .any(|&((first, last), method)| method && r.line > first && r.line <= last);
                if !free_fn_call_in_method {
                    return false;
                }
            }
        }
        !in_spans(dead_bodies.get(&r.file), r.line)
    })
}

struct DeadScan {
    dead: Vec<Def>,
    test_only: Vec<Def>,
    defs: usize,
    /// 只靠 serde 字符串引用（`serialize_with = "…"` 等）才可达的定义：去掉这类引用它们就会落进生产不可达。
    serde_only: Vec<Def>,
}

fn scan_dead_pub_fns(root: &Path) -> crate::Result<DeadScan> {
    let mut counts = Counts::default();
    let mut defs = Vec::new();
    for rel in list_rust_files(root)?
        .into_iter()
        .chain(list_xtask_rust_files(root)?)
    {
        // hm-ui / hm-browser（根工作区 exclude）里的同名标识符不算本工作区的生产引用
        if is_outside_workspace(&rel) {
            continue;
        }
        let src = util::read_text(&root.join(&rel))?;
        scan_file(&rel, &src, &mut counts, &mut defs);
    }
    let crates: HashSet<String> = counts.file_crates.iter().cloned().collect();
    counts.reach = Some(crate_reach(root, &crates));
    Ok(tally(&counts, defs))
}

/// 按引用把定义分成零引用 / 仅测试引用（另记只靠 serde 字符串引用才可达的）。生产不可达的函数体里的
/// 引用不算，判出新的就再扫一轮，直到不动点。
fn tally(counts: &Counts, defs: Vec<Def>) -> DeadScan {
    let total = defs.len();
    let mut defs: Vec<Def> = defs
        .into_iter()
        .filter(|d| !is_skip_name(&d.name))
        .collect();
    let mut unreachable = vec![false; defs.len()];
    let mut dead_bodies: HashMap<usize, Vec<Span>> = HashMap::new();
    let mut round = 0;
    loop {
        let newly: Vec<usize> = (0..defs.len())
            .filter(|&i| !unreachable[i] && !has_live_ref(counts, &defs[i], &dead_bodies, true))
            .collect();
        if newly.is_empty() {
            break;
        }
        for i in newly {
            unreachable[i] = true;
            defs[i].transitive = round > 0;
            dead_bodies
                .entry(defs[i].file_id)
                .or_default()
                .push((defs[i].line, defs[i].end));
        }
        round += 1;
    }
    let mut dead = Vec::new();
    let mut test_only = Vec::new();
    let mut serde_only = Vec::new();
    for (d, unreachable) in defs.into_iter().zip(unreachable) {
        if !unreachable {
            if !has_live_ref(counts, &d, &dead_bodies, false) {
                serde_only.push(d);
            }
            continue;
        }
        if counts.test.get(&d.name).copied().unwrap_or(0) > 0 {
            test_only.push(d);
        } else {
            dead.push(d);
        }
    }
    DeadScan {
        dead,
        test_only,
        defs: total,
        serde_only,
    }
}

/// 回流：[`GONE_PUB_FNS`] 里的名字又出现在零引用 / 仅测试引用里。
fn reflowed(scan: &DeadScan) -> Vec<&Def> {
    scan.dead
        .iter()
        .chain(&scan.test_only)
        .filter(|d| GONE_PUB_FNS.contains(&d.name.as_str()))
        .collect()
}

/// 从 `start`（`Result<` 之后）起，泛型参数在本行闭合且最后一个顶层参数恰为 `String`。
fn last_param_is_string(line: &str, start: usize) -> bool {
    let b = line.as_bytes();
    let mut depth = 0i64;
    let mut from = start;
    let mut params: Vec<&str> = Vec::new();
    let mut k = start;
    while k < b.len() {
        let ch = b[k];
        if ch == b'-' && b.get(k + 1) == Some(&b'>') {
            k += 2;
            continue;
        }
        match ch {
            b'<' | b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'>' => {
                if depth == 0 {
                    params.push(&line[from..k]);
                    return params.len() >= 2
                        && params.last().is_some_and(|p| util::js_trim(p) == "String");
                }
                depth -= 1;
            }
            b',' if depth == 0 => {
                params.push(&line[from..k]);
                from = k + 1;
            }
            _ => {}
        }
        k += 1;
    }
    false
}

/// 一行（已掩码）里 `Result<…>` 的最后一个顶层泛型参数恰为 `String` 的次数；`<` 没在本行闭合的不算。
fn string_error_results_in(line: &str) -> usize {
    RESULT_RE
        .find_iter(line)
        .filter(|m| last_param_is_string(line, m.end()))
        .count()
}

/// 扫 `hm-core` / `hm-data` / `hm-app` / `hm-domain` 生产代码里的 `Result<_, String>`：`(文件, 行号)`，同一行两处记两条。
fn scan_string_error_results(root: &Path) -> crate::Result<Vec<(String, usize)>> {
    let mut out = Vec::new();
    for rel in list_rust_files(root)? {
        let crate_name = rel.split('/').nth(1).unwrap_or("");
        if !is_string_error_crate(crate_name) || is_test_file(&rel) {
            continue;
        }
        let src = util::read_text(&root.join(&rel))?;
        let masked = mask_rust_source(&src);
        let mask = cfg_test_line_mask(&src);
        for (i, line) in masked.split('\n').enumerate() {
            if mask.get(i).copied().unwrap_or(false) {
                continue;
            }
            let n = string_error_results_in(line);
            out.extend(std::iter::repeat_n((rel.clone(), i + 1), n));
        }
    }
    Ok(out)
}

/// 从单份 Rust 源码的非测试字符串字面量中提取命中的卡牌 ID（注释与 `#[cfg(test)]` 均跳过）。
fn hardcoded_card_ids_in(src: &str) -> BTreeSet<String> {
    let mask = cfg_test_line_mask(src);
    let chars: Vec<char> = src.chars().collect();
    let mut ids = BTreeSet::new();
    let mut i = 0;
    let mut line = 0usize;
    while i < chars.len() {
        if let Some((from, to)) = masked_span_at(&chars, i) {
            if chars[from] == '"'
                && to >= from + 2
                && chars[to - 1] == '"'
                && !mask.get(line).copied().unwrap_or(false)
            {
                let inner: String = chars[from + 1..to - 1].iter().collect();
                if CARD_ID_LITERAL_RE.is_match(&inner) {
                    ids.insert(inner);
                }
            }
            line += chars[from..to].iter().filter(|&&c| c == '\n').count();
            i = to.max(i + 1);
        } else {
            if chars[i] == '\n' {
                line += 1;
            }
            i += 1;
        }
    }
    ids
}

/// 扫生产 crate 非测试源码里的硬编码卡牌 ID 唯一值集合（AR-01 棘轮，含 `hm-contract`）与 `hm-ui` 独立零容忍集合。
fn scan_hardcoded_card_ids(root: &Path) -> crate::Result<(BTreeSet<String>, BTreeSet<String>)> {
    let mut ids = BTreeSet::new();
    let mut ui_ids = BTreeSet::new();
    for rel in list_rust_files(root)? {
        if is_test_file(&rel) {
            continue;
        }
        let crate_name = rel.split('/').nth(1).unwrap_or("");
        if crate_name == "hm-ui" {
            let src = util::read_text(&root.join(&rel))?;
            ui_ids.extend(hardcoded_card_ids_in(&src));
        } else if is_def_crate(crate_name) || crate_name == "hm-contract" {
            let src = util::read_text(&root.join(&rel))?;
            ids.extend(hardcoded_card_ids_in(&src));
        }
    }
    Ok((ids, ui_ids))
}

pub fn run(_args: &[String]) -> crate::Result<ExitCode> {
    let root = util::repo_root()?;
    let scan = scan_dead_pub_fns(&root)?;
    let mut failed = false;
    let via = |d: &Def| {
        if d.transitive {
            "（生产调用方都已不可达）"
        } else {
            ""
        }
    };
    for d in &scan.dead {
        println!("零引用     {}:{} {}{}", d.file, d.line, d.name, via(d));
    }
    for d in &scan.test_only {
        println!("仅测试引用 {}:{} {}{}", d.file, d.line, d.name, via(d));
    }
    let total = scan.dead.len() + scan.test_only.len();
    println!(
        "dead-pub-fns：{} 个 pub fn，生产不可达 {total}（零引用 {}、仅测试 {}），上限 {DEAD_PUB_FN_MAX}",
        scan.defs,
        scan.dead.len(),
        scan.test_only.len()
    );
    println!(
        "dead-pub-fns：serde 字符串引用（serialize_with = \"…\" 等）救回 {} 个",
        scan.serde_only.len()
    );
    if total > DEAD_PUB_FN_MAX {
        eprintln!("dead-pub-fns：超过上限——删掉或接上新增的生产不可达 pub fn");
        failed = true;
    }
    if scan.defs <= MIN_DEFS {
        eprintln!(
            "dead-pub-fns：只扫到 {} 个 pub fn（自检下限 {MIN_DEFS}），扫描不作数——查 list_rust_files / DEF_RE",
            scan.defs
        );
        failed = true;
    }
    for d in reflowed(&scan) {
        eprintln!(
            "dead-pub-fns：回流 {}:{} {}——IR2-B-09 删掉 / 改接生产入口的 pub fn 又成了生产不可达",
            d.file, d.line, d.name
        );
        failed = true;
    }
    let string_errors = scan_string_error_results(&root)?;
    for (file, line) in &string_errors {
        println!("Result<_, String> {file}:{line}");
    }
    println!(
        "string-error-results：{} 处，上限 {STRING_ERROR_RESULT_MAX}（IR2-B-04）",
        string_errors.len()
    );
    if string_errors.len() > STRING_ERROR_RESULT_MAX {
        eprintln!("string-error-results：超过上限——新代码请用错误枚举");
        failed = true;
    }
    let (card_ids, ui_card_ids) = scan_hardcoded_card_ids(&root)?;
    println!(
        "hardcoded-card-ids：{} 个唯一卡号，上限 {HARDCODED_CARD_ID_MAX}；hm-ui {} 个，上限 {UI_HARDCODED_CARD_ID_MAX}（AR-01）",
        card_ids.len(),
        ui_card_ids.len(),
    );
    if card_ids.len() > HARDCODED_CARD_ID_MAX {
        eprintln!(
            "hardcoded-card-ids：超过上限——新增逐卡规则请迁入 data/rules/，勿硬编码到生产 Rust"
        );
        failed = true;
    }
    if ui_card_ids.len() > UI_HARDCODED_CARD_ID_MAX {
        eprintln!(
            "hm-ui hardcoded-card-ids：纯渲染层检出硬编码卡号 {ui_card_ids:?}，请下沉至宿主规则契约"
        );
        failed = true;
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 不在根工作区里的 crate（hm-ui）按前缀排除，工作区内的 crate 照常扫描。
    #[test]
    fn hm_ui_is_outside_workspace() {
        assert!(is_outside_workspace("crates/hm-ui/src/main.rs"));
        assert!(!is_outside_workspace("crates/hm-core/src/lib.rs"));
    }

    /// cfg(test) 条目逐行标成测试代码。
    #[test]
    fn cfg_test_items_are_masked_line_by_line() {
        let src = [
            "pub fn live() {}",
            "#[cfg(test)]",
            "use super::x;",
            "fn after_use() {}",
            "#[cfg(all(test, windows))]",
            "mod tests {",
            "    fn t() { if x { y(); } }",
            "}",
            "fn tail() {}",
        ]
        .join("\n");
        assert_eq!(
            cfg_test_line_mask(&src),
            [false, true, true, false, true, true, true, true, false]
        );
        let fields = [
            "struct S {",
            "    a: u8,",
            "    #[cfg(test)]",
            "    flag: bool,",
            "    b: u8,",
            "    #[cfg(test)]",
            "    last: [u8; 2]",
            "}",
            "pub fn live2(x: S) -> S { S { a: 1, #[cfg(test)] flag: false, b: f(1, 2) } }",
            "#[cfg(test)]",
            "const T: [u8; 2] = [1, 2];",
            "fn tail2() {}",
        ]
        .join("\n");
        assert_eq!(
            cfg_test_line_mask(&fields),
            [false, false, true, true, false, true, true, true, true, true, true, false]
        );
        for (attr, test_only) in [
            (r#"#[cfg(any(test, feature = "test-support"))]"#, true),
            ("#[cfg(any(\nfeature = \"test-support\", test,\n))]", true),
            (r#"#[cfg(feature = "test-support")]"#, true),
            ("#[cfg(all(test, windows))]", true),
            (r#"#[cfg(any(test, feature = "production"))]"#, false),
            (
                r#"#[cfg(any(test, feature = "test-support", windows))]"#,
                false,
            ),
            ("#[cfg(any(test, windows))]", false),
            ("#[cfg(not(test))]", false),
            ("#[cfg(all(testing, windows))]", false),
            (r#"// #[cfg(any(test, feature = "test-support"))]"#, false),
            (
                r##"const S: &str = r#"#[cfg(any(test, feature = "test-support"))]"#;"##,
                false,
            ),
        ] {
            let src = format!("// 中文 😀\n{attr}\npub fn fixture() {{}}\npub fn live() {{}}");
            let mask = cfg_test_line_mask(&src);
            assert!(!mask[0] && !mask[mask.len() - 1], "{attr}");
            assert_eq!(mask[mask.len() - 2], test_only, "{attr}");
            let mut defs = Vec::new();
            scan_file(
                "crates/hm-memory/src/fixture.rs",
                &src,
                &mut Counts::default(),
                &mut defs,
            );
            assert_eq!(
                defs.iter().any(|d| d.name == "fixture"),
                !test_only,
                "{attr}"
            );
            assert!(defs.iter().any(|d| d.name == "live"), "{attr}");
        }
        assert!(is_test_file("crates/hm-app/tests/settings_copy_locks.rs"));
        assert!(is_test_file("crates/hm-app/src/app_drain_tests.rs"));
        assert!(is_test_file("crates/hm-core/src/test_support.rs"));
        assert!(is_test_file("crates/hm-golden/src/lib.rs"));
        assert!(!is_test_file("crates/hm-core/src/replay.rs"));
    }

    /// Result<_, String> 按行计数的纯函数断言。
    #[test]
    fn string_error_results_per_line() {
        assert_eq!(
            string_error_results_in("pub fn f() -> Result<(), String> {"),
            1
        );
        assert_eq!(
            string_error_results_in("fn g(r: Result<(Vec<u8>, Option<i64>), String>) {}"),
            1
        );
        assert_eq!(
            string_error_results_in("let x: Option<Result<a::B, String>> = None;"),
            1
        );
        assert_eq!(
            string_error_results_in("fn h() -> Result<BTreeMap<String, String>, Error> {"),
            0
        );
        assert_eq!(
            string_error_results_in("type F = fn(&Path) -> Result<(), String>;"),
            1
        );
        assert_eq!(
            string_error_results_in("fn k() -> Result<String, MyError> {"),
            0
        );
        assert_eq!(string_error_results_in("type R = io::Result<String>;"), 0);
    }

    #[test]
    fn serde_refs_take_last_path_segment() {
        assert_eq!(
            serde_string_refs(r#"#[serde(serialize_with = "crate::cards::f", default = "g")]"#),
            ["f", "g"]
        );
        assert!(serde_string_refs(r#"#[serde(xwith = "f")]"#).is_empty());
    }

    fn scan_sources(files: &[(&str, &str)]) -> DeadScan {
        scan_sources_with(files, None)
    }

    fn scan_sources_with(
        files: &[(&str, &str)],
        reach: Option<HashMap<String, HashSet<String>>>,
    ) -> DeadScan {
        let mut counts = Counts {
            reach,
            ..Counts::default()
        };
        let mut defs = Vec::new();
        for (rel, src) in files {
            scan_file(rel, src, &mut counts, &mut defs);
        }
        tally(&counts, defs)
    }

    fn names(defs: &[Def]) -> Vec<&str> {
        defs.iter().map(|d| d.name.as_str()).collect()
    }

    /// 不可达回流检查：名单里的名字重新成为生产不可达（仅测试 / 零引用）即回流；
    /// 有生产调用的同名函数照常放行，不在名单里的生产不可达只进棘轮计数、不算回流。
    #[test]
    fn gone_pub_fns_must_not_become_unreachable_again() {
        let distinct: HashSet<&str> = GONE_PUB_FNS.into_iter().collect();
        assert_eq!(distinct.len(), 11);
        let scan = scan_sources(&[
            (
                "crates/hm-data/src/net/http_client.rs",
                "pub fn allows_host(h: &str) -> bool { true }\n\
                 pub(crate) fn fresh_helper() {}\n\
                 pub fn to_vm_map() {}\n",
            ),
            (
                "crates/hm-app/src/stores.rs",
                "fn wire() { hm_data::to_vm_map(); }\n",
            ),
            (
                "crates/hm-data/tests/net.rs",
                "fn t() { allows_host(\"x\"); }\n",
            ),
        ]);
        assert_eq!(names(&scan.test_only), ["allows_host"]);
        assert_eq!(names(&scan.dead), ["fresh_helper"]);
        let back: Vec<&str> = reflowed(&scan).iter().map(|d| d.name.as_str()).collect();
        assert_eq!(back, ["allows_host"]);

        // 零引用的也算回流
        let scan = scan_sources(&[(
            "crates/hm-core/src/bg/tribes.rs",
            "pub fn apply_bacon_subset_tag() {}\n",
        )]);
        assert_eq!(reflowed(&scan).len(), 1);
        // 定义方之外（hm-contract、xtask）的同名定义不进清单，自然也不回流
        let scan = scan_sources(&[
            (
                "crates/hm-contract/src/data.rs",
                "pub fn restore_user_data_files() {}\n",
            ),
            (
                "xtask/src/tasks/restore.rs",
                "pub fn restore_user_data_files() {}\n",
            ),
        ]);
        assert!(reflowed(&scan).is_empty());
        assert_eq!(scan.defs, 0);
    }

    /// xtask 里的调用算生产引用（`build-cards-snapshot` 调 `covers_build`），但 xtask 自己的
    /// `pub fn` 不进清单；xtask 的测试模块照旧算测试。
    #[test]
    fn xtask_is_a_reference_source_only() {
        let scan = scan_sources(&[
            (
                "crates/hm-data/src/cards/mechanics.rs",
                "pub fn covers_build(build: i64) -> bool { build > 0 }\n\
                 pub fn only_xtask_tests() {}\n\
                 #[cfg(test)]\n\
                 mod tests { fn t() { covers_build(1); } }\n",
            ),
            (
                "xtask/src/tasks/build_cards_snapshot.rs",
                "pub fn run() { if !hm_data::cards::mechanics::covers_build(1) {} }\n\
                 pub fn unused_xtask_helper() {}\n\
                 #[cfg(test)]\n\
                 mod tests { fn t() { only_xtask_tests(); } }\n",
            ),
        ]);
        assert_eq!(scan.defs, 2);
        assert_eq!(names(&scan.test_only), ["only_xtask_tests"]);
        assert!(scan.dead.is_empty());
    }

    /// 只在 `cfg(test)` 下编译的 xtask 源码锁（`locks/`、`repo_locks.rs`）算测试文件：只被它们调用的 `pub fn` 是
    /// 「仅测试引用」；xtask 的生产模块照旧算引用来源。
    #[test]
    fn xtask_source_locks_are_test_files() {
        for f in [
            "xtask/src/locks/mod.rs",
            "xtask/src/locks/tokens.rs",
            "xtask/src/repo_locks.rs",
        ] {
            assert!(is_test_file(f), "{f}");
        }
        for f in [
            "xtask/src/main.rs",
            "xtask/src/util.rs",
            "xtask/src/tasks/dead_pub_fns.rs",
        ] {
            assert!(!is_test_file(f), "{f}");
        }
        let scan = scan_sources(&[
            (
                "crates/hm-data/src/cards/mechanics.rs",
                "pub fn covers_build(build: i64) -> bool { build > 0 }\n\
                 pub fn only_locks() {}\n",
            ),
            (
                "xtask/src/tasks/build_cards_snapshot.rs",
                "pub fn run() { if !hm_data::cards::mechanics::covers_build(1) {} }\n",
            ),
            (
                "xtask/src/locks/copy.rs",
                "fn lock() { hm_data::cards::mechanics::only_locks(); }\n",
            ),
            (
                "xtask/src/repo_locks.rs",
                "fn lock() { hm_data::cards::mechanics::only_locks(); }\n",
            ),
        ]);
        assert_eq!(names(&scan.test_only), ["only_locks"]);
        assert!(scan.dead.is_empty());
    }

    /// [`XTASK_TEST_MODULES`] 与 `xtask/src/main.rs` 里 `#[cfg(test)]` 声明的模块一一对应：新加只在测试里编译的模块
    /// 不登记，它里面的调用就会被当成生产引用。
    #[test]
    fn xtask_test_modules_match_main_rs() {
        let root = util::repo_root().unwrap();
        let main = util::read_text(&root.join("xtask/src/main.rs")).unwrap();
        let mut cfg_test = false;
        let mut test_modules = Vec::new();
        for line in main.lines().map(str::trim) {
            if line == "#[cfg(test)]" {
                cfg_test = true;
                continue;
            }
            if let Some(name) = line.strip_prefix("mod ").and_then(|r| r.strip_suffix(';')) {
                let file = format!("xtask/src/{name}.rs");
                let file = if root.join(&file).is_file() {
                    file
                } else {
                    format!("xtask/src/{name}/mod.rs")
                };
                assert_eq!(is_test_file(&file), cfg_test, "{file}");
                if cfg_test {
                    test_modules.push(name.to_string());
                }
            }
            if !line.starts_with("#[") {
                cfg_test = false;
            }
        }
        assert_eq!(test_modules, ["locks", "repo_locks"]);
    }

    /// hm-app 的方法也是定义方（`ArtFetchPool::request` 只剩 `#[cfg(test)]` 的
    /// `Stores::request_card_art` 调它）。不给它续命的：别的文件调自己同名私有 `fn` 的 `self.request(…)`、
    /// 同名字段 `t.request` 与变量、够不着 hm-app 的 hm-domain 里的 `g.request(…)`。只被生产不可达的
    /// `pub fn` 调用的传递判成不可达；带别的接收者 / 路径的调用（`self.inner.snapshot()`、
    /// `Gate::inner_snapshot(g)`）照算引用。
    #[test]
    fn hm_app_methods_and_shadowed_names() {
        let files = [
            (
                "crates/hm-app/src/stores.rs",
                "impl Stores {\n\
                 \x20   #[cfg(test)]\n\
                 \x20   pub fn request_card_art(self: &Arc<Self>, art: Art) -> bool {\n\
                 \x20       self.art_fetch.request(self, art)\n\
                 \x20   }\n\
                 \x20   pub fn warm(&self, art: Art) -> bool {\n\
                 \x20       self.art_fetch.prefetch(art)\n\
                 \x20   }\n\
                 \x20   pub fn snapshot(&self) -> Snap {\n\
                 \x20       self.inner.snapshot()\n\
                 \x20   }\n\
                 \x20   fn wire(&self) { self.snapshot(); }\n\
                 }\n",
            ),
            (
                "crates/hm-app/src/card_art.rs",
                "impl ArtFetchPool {\n\
                 \x20   pub fn request<S: ArtSink + 'static>(\n\
                 \x20       &self,\n\
                 \x20       art: Art,\n\
                 \x20   ) -> bool {\n\
                 \x20       self.request(art)\n\
                 \x20   }\n\
                 \x20   pub fn prefetch(&self, art: Art) -> bool { true }\n\
                 }\n",
            ),
            (
                "crates/hm-app/src/integrations/obs.rs",
                "struct Timings { request: Duration }\n\
                 fn run(t: &Timings, request: Request) { sleep(t.request); request.uri(); }\n",
            ),
            (
                "crates/hm-app/src/engine_host.rs",
                "impl Host {\n\
                 \x20   async fn request(&self, c: Command) -> Option<Reply> { None }\n\
                 \x20   async fn stop(&self) { let _ = self.request(Command::Stop).await; }\n\
                 }\n\
                 fn inner_snapshot() {}\n\
                 fn wire(g: &Gate) { Gate::inner_snapshot(g); inner_snapshot(); }\n",
            ),
            (
                "crates/hm-domain/src/policy.rs",
                "impl Gate {\n\
                 \x20   pub fn request(&mut self, now: i64) -> u8 { 0 }\n\
                 \x20   pub fn inner_snapshot(&self) {}\n\
                 }\n\
                 fn plan(g: &mut Gate) { g.request(1); }\n",
            ),
            (
                "crates/hm-app/src/inner.rs",
                "impl Inner {\n\
                 \x20   pub fn snapshot(&self) -> Snap { Snap }\n\
                 }\n",
            ),
            (
                "crates/hm-app/tests/art.rs",
                "fn t(p: &ArtFetchPool) { p.request(art()); p.prefetch(art()); }\n",
            ),
        ];
        let reach = HashMap::from([
            (
                "hm-app".to_string(),
                HashSet::from(["hm-app".to_string(), "hm-domain".to_string()]),
            ),
            (
                "hm-domain".to_string(),
                HashSet::from(["hm-domain".to_string()]),
            ),
        ]);
        let scan = scan_sources_with(&files, Some(reach));
        // request_card_art 在 #[cfg(test)] 里，不是定义；Gate::request（同文件的 plan 调用）、两个 snapshot
        // （wire 调 Stores::snapshot，它再转发 Inner::snapshot）、Gate::inner_snapshot 都可达
        assert_eq!(scan.defs, 7);
        assert_eq!(names(&scan.dead), ["warm"]);
        assert_eq!(names(&scan.test_only), ["request", "prefetch"]);
        assert!(scan.test_only[0].file.ends_with("card_art.rs"));
        assert!(!scan.test_only[0].transitive && scan.test_only[1].transitive);
        // 不知道 crate 依赖时 hm-domain 的 g.request(1) 也算，ArtFetchPool::request 就被续上了
        let scan = scan_sources(&files);
        assert_eq!(names(&scan.test_only), ["prefetch"]);
    }

    /// 同名包装里的真调用不被「本文件自己定义了同名 fn」吞掉：跨行 `use` 分组导入的名字、同名方法体里
    /// 对 glob 导入的自由函数的裸调用都算；同名自由函数体里的裸调用是递归，不算。
    #[test]
    fn same_name_wrappers_keep_imports_and_glob_calls() {
        let scan = scan_sources(&[
            (
                "crates/hm-data/src/fs/restore.rs",
                "pub fn apply_pending_restore(p: &Path) {}\n",
            ),
            (
                "crates/hm-data/src/matches/pending.rs",
                "pub fn revive_parked_matches(q: &mut Vec<u8>) {}\npub fn shadowed_only() {}\n",
            ),
            (
                "crates/hm-app/src/app.rs",
                "fn apply_pending_restore(p: &Path) {\n\
                 \x20   use hm_data::fs::restore::{\n\
                 \x20       apply_pending_restore, RestoreOutcome,\n\
                 \x20   };\n\
                 \x20   apply_pending_restore(p);\n\
                 }\n\
                 fn shadowed_only() { shadowed_only(); }\n",
            ),
            (
                "crates/hm-data/src/matches/service.rs",
                "use super::pending::*;\n\
                 impl Service {\n\
                 \x20   fn revive_parked_matches(&self) {\n\
                 \x20       let _ = revive_parked_matches(&mut self.q);\n\
                 \x20   }\n\
                 }\n",
            ),
        ]);
        assert_eq!(scan.defs, 3);
        assert_eq!(names(&scan.dead), ["shadowed_only"]);
        assert!(scan.test_only.is_empty());
    }

    #[test]
    fn manifest_deps_and_crate_of() {
        let toml = "[package]\nname = \"hm-app\"\n\
                    [dependencies]\nhm-core = { path = \"../hm-core\" } # hm-fake = 1\n\
                    hm-data.workspace = true\nserde = \"1\"\n\
                    [target.'cfg(windows)'.dependencies.hm-memory]\npath = \"../hm-memory\"\n\
                    [features]\ntest-support = [\"hm-core/test-support\"]\n";
        let mut deps: Vec<String> = manifest_deps(toml).into_iter().collect();
        deps.sort();
        assert_eq!(deps, ["hm-core", "hm-data", "hm-memory"]);
        assert_eq!(crate_of("crates/hm-app/src/lib.rs"), "hm-app");
        assert_eq!(crate_of("xtask/src/main.rs"), "xtask");
    }

    /// serde 属性里按字符串写的路径算生产引用并单独记账；`#[cfg(test)]` 里的不算。
    #[test]
    fn serde_string_refs_keep_defs_reachable() {
        let src = [
            "struct C {",
            "    #[serde(",
            "        skip_serializing_if = \"Option::is_none\",",
            "        serialize_with = \"serialize_opt_f64_compact\"",
            "    )]",
            "    a: Option<f64>,",
            "    #[serde(default = \"crate::cards::dflt\")] b: u8, c: dflt_marker,",
            "}",
            "pub(crate) fn serialize_opt_f64_compact() {}",
            "pub(crate) fn dflt() -> u8 { 0 }",
            "pub(crate) fn dflt_marker() {}",
            "pub(crate) fn plain_dead() {}",
            "#[cfg(test)]",
            "mod tests {",
            "    #[derive(Serialize)]",
            "    struct T(#[serde(serialize_with = \"test_only_ser\")] u8);",
            "}",
            "pub(crate) fn test_only_ser() {}",
        ]
        .join("\n");
        let scan = scan_sources(&[("crates/hm-data/src/cards/mod.rs", &src)]);
        assert_eq!(
            names(&scan.serde_only),
            ["serialize_opt_f64_compact", "dflt"]
        );
        // dflt_marker 同一行另有标识符引用：可达但不靠 serde；测试模块里的 serde 引用不救 test_only_ser
        assert_eq!(names(&scan.dead), ["plain_dead", "test_only_ser"]);
        assert!(scan.test_only.is_empty());
    }

    /// 两条实仓断言：扫描自检（`defs > 500`）与 serde 字符串引用被认作生产引用；
    /// 顺带锁住实仓没有回流（run 里同样会红）。
    #[test]
    fn real_repo_scan_is_sane() {
        let root = util::repo_root().unwrap();
        let scan = scan_dead_pub_fns(&root).unwrap();
        assert!(
            scan.defs > MIN_DEFS,
            "只扫到 {} 个 pub fn，扫描不作数",
            scan.defs
        );
        let serde = names(&scan.serde_only);
        assert!(
            serde.contains(&"serialize_opt_f64_compact"),
            "crates/hm-data/src/cards/mod.rs 的 serialize_with = \"serialize_opt_f64_compact\" 应把它算作生产引用，\
             实得只靠 serde 引用可达的：{serde:?}"
        );
        let unreachable: Vec<&str> = names(&scan.dead)
            .into_iter()
            .chain(names(&scan.test_only))
            .collect();
        assert!(!unreachable.contains(&"serialize_opt_f64_compact"));
        // 唯一的生产调用在 xtask/src/tasks/build_cards_snapshot.rs
        assert!(!unreachable.contains(&"covers_build"));
        let back: Vec<String> = reflowed(&scan)
            .iter()
            .map(|d| format!("{}:{} {}", d.file, d.line, d.name))
            .collect();
        assert!(back.is_empty(), "回流：{back:?}");
    }

    #[test]
    fn hardcoded_card_ids_skips_comments_and_cfg_test() {
        let src = [
            "// \"EX1_001\" 注释里的不算",
            "const A: &str = \"CORE_CS2_029\";",
            "const B: &str = \"WORK_001e2\";",
            "const C: &str = \"BE_EVENT_105\";",
            "const D: &str = \"LEG_CS3_028\";",
            "const NOT_ID: &str = \"UTF_8\";",
            "#[cfg(test)]",
            "mod tests {",
            "    const T: &str = \"BG28_100_G\";",
            "}",
        ]
        .join("\n");
        let got: Vec<String> = hardcoded_card_ids_in(&src).into_iter().collect();
        assert_eq!(
            got,
            ["BE_EVENT_105", "CORE_CS2_029", "LEG_CS3_028", "WORK_001e2"]
        );
    }
}
