//! # hm-golden
//!
//! 金标对拍（**dev-only**，`publish = false`）：读 `fixtures/golden/**`，跑 hm-core / hm-data，
//! 与快照逐字段比对。初版快照由已归档的 TS 导出器产出；TS 主进程归档后它们是 **Rust 自己的
//! 回归快照**，重写走 `HM_GOLDEN_BLESS=1` + `cargo xtask golden-diff`（ROADMAP R7，
//! 见 `fixtures/golden/README.md`）。
//!
//! 规格见 `docs/rust/00-架构与阶段.md` §2.3。本 crate 只提供比对工具，
//! 断言在 `tests/*.rs` 里。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// 金标重放用的卡库：种子类 case 的内存卡库 `FixtureCardsDb`，与只给测试开的生产卡库入口。
pub mod cards_fixture;

/// Read a repository JSON input without altering its contents.
pub fn repo_json(path: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(repo_root().join(path)).expect("fixture JSON file"))
        .expect("fixture JSON")
}

/// Load the repository rule tables for a scenario.
pub fn load_rules() -> Box<hm_core::rules::RuleSet> {
    Box::new(hm_core::rules::RuleSet::load(&rules_dir()))
}

/// Stable pipe-separated rows for a JSON object. Field names, defaults and
/// expected digests belong to the caller; booleans use 0/1 for wire inventories.
pub fn json_rows(
    rows: &serde_json::Map<String, serde_json::Value>,
    fields: &[(&str, &str)],
) -> Vec<String> {
    let mut result: Vec<_> = rows
        .iter()
        .map(|(id, value)| {
            std::iter::once(id.clone())
                .chain(fields.iter().map(|(field, default)| match &value[*field] {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Bool(b) => u8::from(*b).to_string(),
                    serde_json::Value::Null => (*default).into(),
                    other => other.to_string(),
                }))
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect();
    result.sort();
    result
}

/// 金标根目录：仓库根的 `fixtures/golden`。
///
/// `CARGO_MANIFEST_DIR` 指向 `crates/hm-golden`，向上两级即仓库根。
#[must_use]
pub fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("golden")
}

/// 金标重放用的固定历史卡库快照（build 255026）：build / 卡数 / locale / SHA-256 钉在
/// `MANIFEST.cardsSnapshot`（`tests/cards_snapshot.rs::replay_snapshot_build_matches_manifest`），
/// 不随随包卡库更新；但建库时仍叠加 `hm_data` 机制补充表里该 build 的条目，补充表改了也会动金标。
#[must_use]
pub fn replay_snapshot() -> PathBuf {
    golden_root().join("cards/cards-snapshot-255026.json.gz")
}

/// 取金标根目录；**不存在就直接失败**（C3-01）。
///
/// 阶段 0（金标导出与工作区并行落地）时这里是 `golden_available() -> bool`，
/// 缺目录时各用例 `return` 成「通过」。金标入库之后那条分支只剩一个作用：目录被改名、
/// 稀疏检出或 CI 没带夹具时，十来个对拍用例在 0.01 s 内全绿、一条金标都没比。
/// 所以现在缺目录一律 panic，并把实际查找的路径打出来。
#[must_use]
#[track_caller]
pub fn require_golden() -> PathBuf {
    require_golden_at(&golden_root())
}

/// [`require_golden`] 的可注入版本（单测用它验证「缺目录必红」）。
#[must_use]
#[track_caller]
pub fn require_golden_at(root: &Path) -> PathBuf {
    assert!(
        root.is_dir(),
        "金标目录不存在：{}。fixtures/golden 随仓库入库，缺失说明检出不完整（稀疏检出 / \
         目录被改名 / CI 没带夹具）；金标缺失不能当作通过。重写金标见 fixtures/golden/README.md",
        root.display()
    );
    root.to_path_buf()
}

/// 对拍依赖的单个随包文件（如 `data/cards-snapshot-zhCN.json.gz`）；不存在就失败，口径同
/// [`require_golden_at`]。
#[track_caller]
pub fn require_file(path: &Path) {
    assert!(
        path.is_file(),
        "对拍依赖的文件不存在：{}（随仓库入库，缺失不能当作通过）",
        path.display()
    );
}

/// 单个金标文件超过这个字节数就改存 `<name>.gz`（与 `MANIFEST.json` 的 `gzipThresholdBytes` 同值）。
///
/// IR2-B-05：原先 20 MiB，两份真实战棋日志（12 MB / 10 MB）与几份 1–3 MB 的合成大回归一直以明文入库
/// （约 33 MB，gzip 后约 1.5 MB）。改为 1 MiB 并把超阈值的现有文件一次性 `gzip -9n`。唯一例外是
/// `power/real-arena-underground-2026-09-10/input.log`（1.4 MB）：CI 的 Replay 步骤与 hm-app / hm-data
/// 的端到端用例按明文路径直接复制 / 读取它，保持明文；`tests/golden.rs` 的
/// `oversize_golden_files_are_gzipped` 锁住这一口径。
pub const GZIP_THRESHOLD_BYTES: usize = 1024 * 1024;

/// case 目录里的文件是否存在（明文或 `.gz` 任一）。
#[must_use]
pub fn case_file_exists(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file() || dir.join(format!("{name}.gz")).is_file()
}

/// 读 case 目录里的文本文件：明文优先，否则读 `<name>.gz`（B3-18：真实战棋长日志超阈值后压缩存放）。
///
/// # Errors
/// 两种形态都不存在、读失败或解压失败时返回错误描述。
pub fn read_case_text(dir: &Path, name: &str) -> Result<String, String> {
    let plain = dir.join(name);
    if plain.is_file() {
        return std::fs::read_to_string(&plain)
            .map_err(|e| format!("读 {} 失败：{e}", plain.display()));
    }
    let gz = dir.join(format!("{name}.gz"));
    let bytes = std::fs::read(&gz).map_err(|e| format!("读 {} 失败：{e}", gz.display()))?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut text)
        .map_err(|e| format!("解压 {} 失败：{e}", gz.display()))?;
    Ok(text)
}

/// 写 case 目录里的文本文件（bless 用）：已有哪种形态就沿用哪种；都没有时按
/// [`GZIP_THRESHOLD_BYTES`] 决定。gzip 头 MTIME 恒 0，同输入同输出逐字节确定。
///
/// 返回内容是否真的变了（明文逐字节比；`.gz` 比解压后的文本）。
///
/// # Errors
/// 写失败时返回错误描述。
pub fn write_case_text(dir: &Path, name: &str, text: &str) -> Result<bool, String> {
    let plain = dir.join(name);
    let gz = dir.join(format!("{name}.gz"));
    let use_gz = if plain.is_file() {
        false
    } else if gz.is_file() {
        true
    } else {
        text.len() > GZIP_THRESHOLD_BYTES
    };
    if let Ok(old) = read_case_text(dir, name) {
        if old == text {
            return Ok(false);
        }
    }
    if use_gz {
        let mut enc = flate2::GzBuilder::new()
            .mtime(0)
            .write(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut enc, text.as_bytes())
            .map_err(|e| format!("压缩 {} 失败：{e}", gz.display()))?;
        let bytes = enc
            .finish()
            .map_err(|e| format!("压缩 {} 失败：{e}", gz.display()))?;
        std::fs::write(&gz, bytes).map_err(|e| format!("写 {} 失败：{e}", gz.display()))?;
    } else {
        std::fs::write(&plain, text).map_err(|e| format!("写 {} 失败：{e}", plain.display()))?;
    }
    Ok(true)
}

/// `input.log` / `decks.log` → 行序列。口径同 LogWatcher 与导出器：
/// 按 `\n` 切、剥行尾 `\r`、丢空行。
#[must_use]
pub fn split_log(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.is_empty())
        .collect()
}

/// case 的 `meta.json`（解析失败返回 `Value::Null`）。
#[must_use]
pub fn case_meta(dir: &Path) -> serde_json::Value {
    std::fs::read_to_string(dir.join("meta.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// case 是否带逐事件金标（`events.jsonl[.gz]`）。
///
/// 真实战棋整局日志（B3-18）的事件流有数十万条，逐事件快照每次 bless 都要整份改写，
/// 这类 case 在 `meta.hasEvents = false` 里声明只对拍 VM / 战绩。
#[must_use]
pub fn case_has_events(dir: &Path) -> bool {
    case_meta(dir)["hasEvents"].as_bool().unwrap_or(true)
}

/// case 的 Power 事件流：按 `meta.chunks` 把 `input.log[.gz]` 切回当初 `Tracker.feedPower` 的批次，
/// 逐行喂生产 `PowerLogParser`（解析器没有批尾钩子，未完的 CREATE_GAME 头部自然跨批保留）。
///
/// `events.jsonl` 是这条重放的逐事件快照（`tests/power_events.rs` 对拍）。区移动的块上下文只在进程内
/// 流转、不进快照，所以喂 tracker 的对拍都从这里取事件，不读 `events.jsonl`。
///
/// 重放口径与导出器（`archive/electron-ts:src/main/tools/goldenPower.ts` 的 `replayPower`）一致：
/// `catchup` / `catchupFinal` 两个标志 TS 侧并不传给解析器（`tracker.ts:259` 的 `feedPower` 只用它们控制
/// tracker 自己的广播节流）；唯一回流到解析器的是批末的 `finishPowerCatchup()`——它在「已离开对局场景
/// **或**重放出的对局已结束」时调用 `clearAfterGame('gameEnded')` → `power.reset()`。金标重放只喂 Power 行，
/// `tracker.scene` 恒为 undefined，判据退化成「本批结束时对局已结束」，这里用解析器自己的事件流
/// （gameStart / gameOver）复现。当前没有一例在 catchup 批末已结算完毕，这条分支不会触发；保留它是为了
/// 导出器换了批次切分也照样对得上（判据同 `tracker.ts:288`）。
///
/// # Errors
/// `meta.chunks` 缺失或与 `input.log` 行数不符、文件缺失、解压失败时返回错误描述。
pub fn case_events(dir: &Path) -> Result<Vec<hm_core::events::PowerEvent>, String> {
    use hm_core::events::PowerEvent;
    let meta = case_meta(dir);
    let chunks = meta["chunks"]
        .as_array()
        .ok_or_else(|| format!("{} 的 meta.json 缺 chunks", dir.display()))?
        .iter()
        .map(|c| {
            let lines = c["lines"].as_u64().and_then(|n| usize::try_from(n).ok())?;
            let catchup_final = c["catchup"].as_bool().unwrap_or(false)
                && c["catchupFinal"].as_bool().unwrap_or(true);
            Some((lines, catchup_final))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("{} 的 meta.chunks 有一批缺 lines", dir.display()))?;
    let text = read_case_text(dir, "input.log")?;
    let lines = split_log(&text);
    let total: usize = chunks.iter().map(|(n, _)| n).sum();
    if total != lines.len() {
        return Err(format!(
            "{}：input.log 行数 {} 与 meta.chunks 合计 {total} 不符",
            dir.display(),
            lines.len()
        ));
    }

    let mut parser = hm_core::log::power::PowerLogParser::new();
    let mut events = Vec::new();
    // Tracker 侧 `cs.game` 的两个可观测位：本批结束时是否还在对局、是否已有结果。
    let mut in_game = false;
    let mut has_result = false;
    let mut cursor = 0usize;
    for (n, catchup_final) in chunks {
        let before = events.len();
        for line in &lines[cursor..cursor + n] {
            parser.handle_line_into(line, &mut events);
        }
        cursor += n;
        for ev in &events[before..] {
            match ev {
                PowerEvent::GameStart { .. } => {
                    in_game = true;
                    has_result = false;
                }
                PowerEvent::GameOver { .. } => {
                    in_game = false;
                    has_result = true;
                }
                _ => {}
            }
        }
        if catchup_final && !in_game && has_result {
            parser.reset();
            has_result = false;
        }
    }
    Ok(events)
}

/// canonical JSON 比较：`1` 与 `1.0` 视为相等，浮点允许 `abs < 1e-9` 的末位差。
///
/// 规格 §2.3：「允许的差异只有浮点末位」。
#[must_use]
pub fn json_eq_canonical(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-9,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq_canonical(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq_canonical(v, w)))
        }
        _ => a == b,
    }
}

/// 仓库根目录（[`hm_contract::repo_root!`]）。
#[must_use]
pub fn repo_root() -> PathBuf {
    hm_contract::repo_root!()
}

/// 外置规则表目录：仓库根的 `data/rules`（`RuleSet::load` 的入参）。
#[must_use]
pub fn rules_dir() -> PathBuf {
    repo_root().join("data").join("rules")
}

/// 仓库规则表（[`rules_dir`]），载入后断言没有数据问题：规则表坏了所有对拍都会连带失真，先在这里红。
///
/// # Panics
/// `RuleSet::rule_data_issues` 非空时 panic（测试语义）。
#[must_use]
pub fn checked_rules() -> hm_core::rules::RuleSet {
    let set = hm_core::rules::RuleSet::load(&rules_dir());
    assert!(
        set.rule_data_issues().is_empty(),
        "规则表载入有问题：{:?}",
        set.rule_data_issues()
    );
    set
}

/// [`checked_rules`] 的进程内共享份：`RuleSet` 只读，全部 case 共用、只载一次。
#[must_use]
pub fn shared_rules() -> &'static Arc<hm_core::rules::RuleSet> {
    static CELL: OnceLock<Arc<hm_core::rules::RuleSet>> = OnceLock::new();
    CELL.get_or_init(|| Arc::new(checked_rules()))
}

/// 重写金标的开关：`HM_GOLDEN_BLESS=1`（或 `true`）。
///
/// 金标是 Rust 自己的回归快照，契约加字段 / 口径变动时没有第二个实现可以重跑，只能把当前产出写回；
/// bless 因此是有意为之的一次性动作，由人核对 diff（`cargo xtask golden-diff`），不在 CI 里跑。
/// 不设时各对拍的行为一字不变。
#[must_use]
pub fn bless_requested() -> bool {
    matches!(
        std::env::var("HM_GOLDEN_BLESS").as_deref(),
        Ok("1" | "true")
    )
}

/// `fixtures/golden/power/<case>` 目录；金标目录缺失直接失败（[`require_golden`]）。
#[must_use]
#[track_caller]
pub fn power_case_dir(case: &str) -> PathBuf {
    require_golden().join("power").join(case)
}

/// JSON 对象的字符串字段；缺省或不是字符串时为空串。
#[must_use]
pub fn as_str(v: &serde_json::Value, key: &str) -> String {
    v.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// 存储层 `issues()` 的金标形状（初版导出器的 `normalizeIssues`）：剥掉墙钟 `ts`，`backup` 归一为
/// `hasBackup: true`。序列化不出对象的条目记作空对象。
#[must_use]
pub fn normalize_issues<T: serde::Serialize>(issues: &[T]) -> serde_json::Value {
    serde_json::Value::Array(
        issues
            .iter()
            .map(|issue| {
                let mut obj = serde_json::to_value(issue)
                    .ok()
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default();
                obj.remove("ts");
                if obj.remove("backup").is_some() {
                    obj.insert("hasBackup".into(), serde_json::Value::Bool(true));
                }
                serde_json::Value::Object(obj)
            })
            .collect(),
    )
}

/// canonical JSON 文本，与 `archive/electron-ts:src/main/tools/canonicalJson.ts` **逐字节**同口径。
///
/// 金标文件当初由 TS 导出器写出，重写（bless）时必须还原同一份序列化规则，
/// 否则整棵树都会因为排版差异而"变动"，diff 核对也就失去意义：
///
/// 1. 对象键按 **UTF-16 码元序**升序（JS `Array.prototype.sort` 的默认序），
///    与 `serde_json` 的插入序 / Rust 的 `str` 序都不是一回事；
/// 2. `-0` 写作 `0`；非有限数写 `null`；
/// 3. 整数值不写小数尾（JS `String(50.0) === "50"`）；
/// 4. 无任何多余空白。
#[must_use]
pub fn canonical_json(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

/// 落盘用：canonical JSON + 末尾换行（POSIX 文本文件口径，同 `canonicalJsonFile`）。
#[must_use]
pub fn canonical_json_file(value: &serde_json::Value) -> String {
    let mut text = canonical_json(value);
    text.push('\n');
    text
}

/// JS `String(n)`：整数不带小数尾，`-0` 归一为 `0`，非有限数写 `null`。
fn write_number(n: &serde_json::Number, out: &mut String) {
    if let Some(i) = n.as_i64() {
        out.push_str(&i.to_string());
        return;
    }
    if let Some(u) = n.as_u64() {
        out.push_str(&u.to_string());
        return;
    }
    let Some(f) = n.as_f64() else {
        out.push_str("null");
        return;
    };
    if !f.is_finite() {
        out.push_str("null");
        return;
    }
    // 2^53：超过这个量级 JS 的 String(n) 也开始用指数写法，VM 里不会出现
    if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
        let i = f as i64;
        out.push_str(&i.to_string());
        return;
    }
    out.push_str(&f.to_string());
}

fn write_canonical(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(n, out),
        // 字符串转义口径与 JSON.stringify 一致，交给 serde_json
        Value::String(s) => out.push_str(&Value::String(s.clone()).to_string()),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by_key(|k| k.encode_utf16().collect::<Vec<u16>>());
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                write_canonical(&map[k.as_str()], out);
            }
            out.push('}');
        }
    }
}

/// 读一份金标 JSON；读不到 / 解析失败直接 panic（测试期望文件在仓库里）。
///
/// # Panics
/// 文件不存在或不是合法 JSON 时 panic —— 金标缺失属于夹具问题，不该静默跳过。
#[must_use]
pub fn read_golden(rel: &str) -> serde_json::Value {
    let path = golden_root().join(rel);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("读金标 {} 失败：{err}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("金标 {} 不是合法 JSON：{err}", path.display()))
}

/// 断言两份 canonical JSON 相等；不等时打印首个差异路径与两侧取值。
///
/// # Panics
/// 不相等时 panic（测试语义）。
pub fn assert_json_eq(label: &str, got: &serde_json::Value, want: &serde_json::Value) {
    if json_eq_canonical(got, want) {
        return;
    }
    let mut path = String::new();
    let (a, b) = first_diff_pair(got, want, &mut path);
    panic!("{label} 与金标不符\n  差异路径: {path}\n  Rust : {a}\n  金标 : {b}");
}

/// 逐层下钻找到第一处不等的子树，`path` 累积 JSON 指针式路径（`assert_json_eq` 内部用；对外的路径报告见 [`first_diff`]）。
fn first_diff_pair(
    a: &serde_json::Value,
    b: &serde_json::Value,
    path: &mut String,
) -> (String, String) {
    use serde_json::Value;
    match (a, b) {
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (xa, yb)) in x.iter().zip(y).enumerate() {
                if !json_eq_canonical(xa, yb) {
                    path.push_str(&format!("[{i}]"));
                    return first_diff_pair(xa, yb, path);
                }
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) if json_eq_canonical(v, w) => {}
                    Some(w) => {
                        path.push_str(&format!(".{k}"));
                        return first_diff_pair(v, w, path);
                    }
                    None => {
                        path.push_str(&format!(".{k}"));
                        return (v.to_string(), "<缺失>".to_owned());
                    }
                }
            }
            for k in y.keys() {
                if !x.contains_key(k) {
                    path.push_str(&format!(".{k}"));
                    return ("<缺失>".to_owned(), y[k].to_string());
                }
            }
        }
        _ => {}
    }
    (truncate(&a.to_string()), truncate(&b.to_string()))
}

fn truncate(s: &str) -> String {
    if s.chars().count() <= 400 {
        return s.to_owned();
    }
    s.chars().take(400).collect::<String>() + "…"
}

/// 第一处不相等的位置（JSON Pointer 风格路径 + 两侧取值），用于金标失败时的可读报告。
///
/// 判等口径与 [`json_eq_canonical`] 完全相同，因此「`json_eq_canonical` 为假」
/// 必定能在这里找到一条路径。
#[must_use]
pub fn first_diff(actual: &serde_json::Value, expected: &serde_json::Value) -> Option<String> {
    fn walk(path: &str, a: &serde_json::Value, b: &serde_json::Value) -> Option<String> {
        use serde_json::Value;
        match (a, b) {
            (Value::Array(x), Value::Array(y)) => {
                if x.len() != y.len() {
                    return Some(format!("{path}: 数组长度 {} != {}", x.len(), y.len()));
                }
                for (i, (xi, yi)) in x.iter().zip(y).enumerate() {
                    if let Some(found) = walk(&format!("{path}/{i}"), xi, yi) {
                        return Some(found);
                    }
                }
                None
            }
            (Value::Object(x), Value::Object(y)) => {
                for (k, v) in x {
                    match y.get(k) {
                        None => return Some(format!("{path}/{k}: 多出字段（期望里没有）")),
                        Some(w) => {
                            if let Some(found) = walk(&format!("{path}/{k}"), v, w) {
                                return Some(found);
                            }
                        }
                    }
                }
                for k in y.keys() {
                    if !x.contains_key(k) {
                        return Some(format!("{path}/{k}: 缺字段"));
                    }
                }
                None
            }
            _ if json_eq_canonical(a, b) => None,
            _ => Some(format!("{path}: 实际 {a} != 期望 {b}")),
        }
    }
    walk("", actual, expected)
}

#[cfg(test)]
mod tests {
    use super::json_eq_canonical;
    use serde_json::json;

    #[test]
    fn integer_and_float_forms_compare_equal() {
        assert!(json_eq_canonical(&json!(1), &json!(1.0)));
        assert!(json_eq_canonical(
            &json!({ "a": [1, 2.0] }),
            &json!({ "a": [1.0, 2] })
        ));
        assert!(!json_eq_canonical(&json!(1), &json!(2)));
        assert!(!json_eq_canonical(
            &json!({ "a": 1 }),
            &json!({ "a": 1, "b": 2 })
        ));
    }

    #[test]
    fn negative_zero_matches_zero() {
        assert!(json_eq_canonical(&json!(-0.0), &json!(0)));
    }

    #[test]
    fn canonical_json_sorts_keys_and_drops_whitespace() {
        // 插入序是 b → a → A，输出必须按 UTF-16 码元序（大写在小写前）
        let v = json!({ "b": 1, "a": [1, 2], "A": null });
        assert_eq!(super::canonical_json(&v), r#"{"A":null,"a":[1,2],"b":1}"#);
    }

    #[test]
    fn canonical_json_writes_numbers_like_js() {
        assert_eq!(super::canonical_json(&json!(-0.0)), "0");
        assert_eq!(super::canonical_json(&json!(50.0)), "50");
        assert_eq!(super::canonical_json(&json!(0.7)), "0.7");
        assert_eq!(
            super::canonical_json(&json!(1_789_812_000_000_i64)),
            "1789812000000"
        );
    }

    #[test]
    fn canonical_json_file_ends_with_one_newline() {
        assert_eq!(super::canonical_json_file(&json!({})), "{}\n");
    }

    /// C3-01：金标目录缺失必须红，不能像阶段 0 那样 `return` 成通过。
    #[test]
    #[should_panic(expected = "金标目录不存在")]
    fn missing_golden_dir_fails_instead_of_skipping() {
        let missing = std::env::temp_dir().join("hm-golden-c3-01-definitely-missing");
        let _ = std::fs::remove_dir_all(&missing);
        let _ = super::require_golden_at(&missing);
    }

    #[test]
    #[should_panic(expected = "对拍依赖的文件不存在")]
    fn missing_bundled_file_fails_instead_of_skipping() {
        super::require_file(&std::env::temp_dir().join("hm-golden-c3-01-missing.json.gz"));
    }

    #[test]
    fn repo_golden_dir_is_present() {
        assert!(super::require_golden().join("power").is_dir());
    }
}
