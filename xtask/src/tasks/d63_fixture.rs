//! `cargo xtask d63-fixture`：D63 真实宿主高亮投影夹具的输入校验、自检、准备与严格对拍。
//!
//! 取代 `scripts/d63-host-fixture.py` 的门禁职责（该脚本保留作兼容副本），从
//! `crates/hm-browser/fixtures/d63-host-provenance.json` 动态读取卡库 build 与全部输入哈希，
//! 不再写死版本号。
//!
//! 用法：
//! ```text
//!   cargo xtask d63-fixture check-inputs          # 校验入库输入、投影、卡库与全部规则表哈希
//!   cargo xtask d63-fixture selftest              # 校验输入 + 比对器正反控制自检
//!   cargo xtask d63-fixture prepare --out <目录>   # 准备新目录（input.json + 解压后的 cards-snapshot.json）
//!   cargo xtask d63-fixture verify  --out <目录>   # 对拍现导 host-projection.json，写出 comparison.json
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use flate2::read::GzDecoder;
use serde_json::{json, Value};

use crate::jscompat::node::sha256_hex;
use crate::util;

const FIXTURES_REL: &str = "crates/hm-browser/fixtures";

/// 唯一允许变化的处理时钟叶节点（JSON Pointer → phase 名）。
const CLOCKS: [(&str, &str); 4] = [
    ("/phases/1/frame/game/turnStartedAt", "accepted"),
    (
        "/phases/2/frame/game/turnStartedAt",
        "known-edges-and-discover",
    ),
    ("/phases/3/frame/game/turnStartedAt", "hand-left"),
    ("/phases/4/frame/game/turnStartedAt", "assembled"),
];

struct VerifiedInputs {
    source: Vec<u8>,
    cards: Vec<u8>,
    capture_bytes: Vec<u8>,
    capture: Value,
}

fn require(ok: bool, message: impl Into<String>) -> crate::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(message.into().into())
    }
}

fn is_clock_pointer(pointer: &str) -> bool {
    CLOCKS.iter().any(|(p, _)| *p == pointer)
}

fn gunzip(bytes: &[u8]) -> crate::Result<Vec<u8>> {
    let mut decoder = GzDecoder::new(bytes);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    Ok(out)
}

fn str_field<'a>(value: &'a Value, key: &str, ctx: &str) -> crate::Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{ctx} 缺少字符串字段 {key}").into())
}

fn load_and_verify_inputs(root: &Path) -> crate::Result<VerifiedInputs> {
    let fixtures = root.join(FIXTURES_REL);
    let metadata_bytes = fs::read(fixtures.join("d63-host-provenance.json"))?;
    let metadata: Value = serde_json::from_slice(&metadata_bytes)?;

    let source = fs::read(fixtures.join("d63-host-input.json"))?;
    let capture_bytes = fs::read(fixtures.join("d63-host-projection.json"))?;

    require(
        sha256_hex(&source) == str_field(&metadata, "input_sha256", "provenance")?,
        "tracked input SHA differs",
    )?;
    require(
        sha256_hex(&capture_bytes) == str_field(&metadata, "projection_sha256", "provenance")?,
        "tracked capture SHA differs",
    )?;

    let cards_meta = metadata.get("cards").ok_or("provenance 缺少 cards 字段")?;
    let cards_path = str_field(cards_meta, "path", "provenance.cards")?;
    let packed = fs::read(root.join(cards_path))?;
    require(
        sha256_hex(&packed) == str_field(cards_meta, "gzip_sha256", "provenance.cards")?,
        "bundled card gzip SHA differs",
    )?;
    let cards = gunzip(&packed)?;
    require(
        sha256_hex(&cards) == str_field(cards_meta, "json_sha256", "provenance.cards")?,
        "unpacked card SHA differs",
    )?;
    let cards_json: Value = serde_json::from_slice(&cards)?;
    let expected_build = cards_meta
        .get("build")
        .and_then(Value::as_i64)
        .ok_or("provenance.cards 缺少整数 build 字段")?;
    let actual_build = cards_json
        .get("build")
        .and_then(Value::as_i64)
        .ok_or("cards snapshot 缺少整数 build 字段")?;
    require(actual_build == expected_build, "card build differs")?;

    let rule_inputs = metadata
        .get("rule_inputs")
        .and_then(Value::as_object)
        .ok_or("provenance 缺少 rule_inputs 对象")?;
    verify_rule_inputs_set(&root.join("data/rules"), rule_inputs)?;
    for (rel, expected_val) in rule_inputs {
        let expected = expected_val
            .as_str()
            .ok_or_else(|| format!("provenance.rule_inputs[{rel}] 不是字符串"))?;
        let actual_bytes =
            fs::read(root.join(rel)).map_err(|err| format!("读取规则输入 {rel} 失败：{err}"))?;
        require(
            sha256_hex(&actual_bytes) == expected,
            format!("rule input differs: {rel}"),
        )?;
    }

    let tags = metadata
        .get("derived_tags")
        .ok_or("provenance 缺少 derived_tags 字段")?;
    let tags_path = str_field(tags, "path", "provenance.derived_tags")?;
    let tags_bytes = fs::read(root.join(tags_path))?;
    require(
        sha256_hex(&tags_bytes) == str_field(tags, "sha256", "provenance.derived_tags")?,
        "derived tags differ",
    )?;

    let variations = metadata
        .get("clock_variations")
        .and_then(Value::as_array)
        .ok_or("provenance 缺少 clock_variations 数组")?;
    verify_clock_variations(variations)?;

    let capture: Value = serde_json::from_slice(&capture_bytes)?;
    let source_json: Value = serde_json::from_slice(&source)?;
    require(
        capture.get("input") == Some(&source_json),
        "capture is not from tracked input",
    )?;

    Ok(VerifiedInputs {
        source,
        cards,
        capture_bytes,
        capture,
    })
}

/// 核对 `provenance.rule_inputs` 的键集合与磁盘 `data/rules/*.json` 完全一致（防新增规则文件漏入夹具校验）。
fn verify_rule_inputs_set(
    rules_dir: &Path,
    rule_inputs: &serde_json::Map<String, Value>,
) -> crate::Result<()> {
    let mut disk = BTreeSet::new();
    for entry in fs::read_dir(rules_dir)
        .map_err(|err| format!("读取规则目录 {} 失败：{err}", rules_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "json") {
            let name = entry.file_name().to_string_lossy().into_owned();
            disk.insert(format!("data/rules/{name}"));
        }
    }
    let tracked: BTreeSet<String> = rule_inputs.keys().cloned().collect();
    if tracked != disk {
        let missing: Vec<&str> = disk.difference(&tracked).map(String::as_str).collect();
        let extra: Vec<&str> = tracked.difference(&disk).map(String::as_str).collect();
        return Err(format!(
            "rule_inputs set differs from data/rules/*.json (missing: {missing:?}, extra: {extra:?})"
        )
        .into());
    }
    Ok(())
}

/// 核对 `provenance.clock_variations` 无重复项且与 `CLOCKS` 精确一致。
fn verify_clock_variations(variations: &[Value]) -> crate::Result<()> {
    let mut got_clocks = BTreeMap::new();
    for item in variations {
        let ptr = str_field(item, "pointer", "provenance.clock_variations")?;
        let phase = str_field(item, "phase", "provenance.clock_variations")?;
        if got_clocks
            .insert(ptr.to_string(), phase.to_string())
            .is_some()
        {
            return Err(format!("duplicate processing-clock exception pointer: {ptr}").into());
        }
    }
    let want_clocks: BTreeMap<String, String> = CLOCKS
        .iter()
        .map(|(p, ph)| ((*p).to_string(), (*ph).to_string()))
        .collect();
    require(
        variations.len() == CLOCKS.len() && got_clocks == want_clocks,
        "processing-clock exception set differs",
    )
}

fn same_number_kind(a: &serde_json::Number, b: &serde_json::Number) -> bool {
    let a_int = a.is_i64() || a.is_u64();
    let b_int = b.is_i64() || b.is_u64();
    a_int == b_int
}

fn escape_pointer(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// 递归对比两棵 JSON 树，按值和类型（含整数 vs 浮点）返回全部 JSON Pointer 差异。
fn differences(left: &Value, right: &Value, pointer: &str) -> Vec<Value> {
    let mut out = Vec::new();
    match (left, right) {
        (Value::Null, Value::Null) => {}
        (Value::Bool(a), Value::Bool(b)) => {
            if a != b {
                out.push(json!({ "pointer": pointer, "expected": left, "actual": right }));
            }
        }
        (Value::Number(a), Value::Number(b)) => {
            if !same_number_kind(a, b) || a != b {
                out.push(json!({ "pointer": pointer, "expected": left, "actual": right }));
            }
        }
        (Value::String(a), Value::String(b)) => {
            if a != b {
                out.push(json!({ "pointer": pointer, "expected": left, "actual": right }));
            }
        }
        (Value::Object(lmap), Value::Object(rmap)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            for k in lmap.keys() {
                keys.insert(k.as_str());
            }
            for k in rmap.keys() {
                keys.insert(k.as_str());
            }
            for key in keys {
                let child = format!("{pointer}/{}", escape_pointer(key));
                match (lmap.get(key), rmap.get(key)) {
                    (None, Some(_)) => out.push(json!({ "pointer": child, "missing": "expected" })),
                    (Some(_), None) => out.push(json!({ "pointer": child, "missing": "actual" })),
                    (Some(lv), Some(rv)) => out.extend(differences(lv, rv, &child)),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(la), Value::Array(ra)) => {
            if la.len() != ra.len() {
                out.push(json!({
                    "pointer": pointer,
                    "expected_length": la.len(),
                    "actual_length": ra.len()
                }));
            }
            for (index, (a, b)) in la.iter().zip(ra.iter()).enumerate() {
                let child = format!("{pointer}/{index}");
                out.extend(differences(a, b, &child));
            }
        }
        _ => {
            out.push(json!({ "pointer": pointer, "expected": left, "actual": right }));
        }
    }
    out
}

fn phase_index_of(pointer: &str) -> crate::Result<usize> {
    pointer
        .split('/')
        .nth(2)
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(|| format!("非法时钟指针：{pointer}").into())
}

fn check_clock_node(doc: &Value, index: usize, phase: &str, pointer: &str) -> crate::Result<()> {
    let row = doc
        .get("phases")
        .and_then(Value::as_array)
        .and_then(|arr| arr.get(index))
        .ok_or_else(|| format!("缺少 phases[{index}]：{pointer}"))?;
    let row_phase = row.get("phase").and_then(Value::as_str);
    require(
        row_phase == Some(phase),
        format!("clock exception phase mismatch: {pointer}"),
    )?;
    let value = row
        .get("frame")
        .and_then(|f| f.get("game"))
        .and_then(|g| g.get("turnStartedAt"));
    let ok = value.and_then(Value::as_i64).is_some_and(|ms| ms > 0);
    require(
        ok,
        format!("clock must be positive integer milliseconds: {pointer}"),
    )?;
    Ok(())
}

/// 严格对比预期与实际投影，返回 `(非时钟意外差异, 时钟差异)`。
fn compare(expected: &Value, actual: &Value) -> crate::Result<(Vec<Value>, Vec<Value>)> {
    for (pointer, phase) in CLOCKS {
        let index = phase_index_of(pointer)?;
        check_clock_node(expected, index, phase, pointer)?;
        check_clock_node(actual, index, phase, pointer)?;
    }
    let delta = differences(expected, actual, "");
    let mut bad = Vec::new();
    let mut clocks = Vec::new();
    for entry in delta {
        let ptr = entry
            .get("pointer")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if is_clock_pointer(ptr) {
            clocks.push(entry);
        } else {
            bad.push(entry);
        }
    }
    Ok((bad, clocks))
}

fn phase_turn_started_mut(doc: &mut Value, index: usize) -> crate::Result<&mut Value> {
    doc.get_mut("phases")
        .and_then(Value::as_array_mut)
        .and_then(|arr| arr.get_mut(index))
        .and_then(|row| row.get_mut("frame"))
        .and_then(|f| f.get_mut("game"))
        .and_then(|g| g.get_mut("turnStartedAt"))
        .ok_or_else(|| format!("缺少 phases[{index}].frame.game.turnStartedAt").into())
}

fn selftest(capture: &Value) -> crate::Result<()> {
    // 1. 正对照：仅改动 4 个登记时钟节点应全部归入 clocks，意外差异为 0
    let mut altered = capture.clone();
    for (pointer, _) in CLOCKS {
        let idx = phase_index_of(pointer)?;
        let slot = phase_turn_started_mut(&mut altered, idx)?;
        let v = slot.as_i64().ok_or("turnStartedAt 不是整数")?;
        *slot = json!(v + 1);
    }
    let (bad, clocks) = compare(capture, &altered)?;
    require(
        bad.is_empty() && clocks.len() == CLOCKS.len(),
        "exact clock positive control",
    )?;

    // 2. 反对照：相邻 game.turn 变动不得被忽略
    let turn_slot = altered
        .get_mut("phases")
        .and_then(Value::as_array_mut)
        .and_then(|arr| arr.get_mut(1))
        .and_then(|row| row.get_mut("frame"))
        .and_then(|f| f.get_mut("game"))
        .and_then(|g| g.get_mut("turn"))
        .ok_or("缺少 phases[1].frame.game.turn")?;
    let turn_v = turn_slot.as_i64().ok_or("turn 不是整数")?;
    *turn_slot = json!(turn_v + 1);
    let (bad, _) = compare(capture, &altered)?;
    require(
        bad.len() == 1
            && bad[0].get("pointer").and_then(Value::as_str) == Some("/phases/1/frame/game/turn"),
        "game sibling must not be ignored",
    )?;

    // 3. 反对照：highlight target zone 改动必须报错
    let mut altered = capture.clone();
    let zone_slot = altered
        .get_mut("phases")
        .and_then(Value::as_array_mut)
        .and_then(|arr| arr.get_mut(0))
        .and_then(|row| row.get_mut("queries"))
        .and_then(Value::as_array_mut)
        .and_then(|qs| qs.get_mut(0))
        .and_then(|q| q.get_mut("reply"))
        .and_then(|r| r.get_mut("highlight"))
        .and_then(|h| h.get_mut("targets"))
        .and_then(Value::as_array_mut)
        .and_then(|ts| ts.get_mut(0))
        .and_then(|t| t.get_mut("zone"))
        .ok_or("缺少 phases[0].queries[0].reply.highlight.targets[0].zone")?;
    *zone_slot = json!("board");
    let (bad, _) = compare(capture, &altered)?;
    require(
        bad.len() == 1
            && bad[0]
                .get("pointer")
                .and_then(Value::as_str)
                .is_some_and(|p| p.ends_with("/zone")),
        "target mutation must fail",
    )?;

    // 4. 反对照：布尔值不得冒充正整数毫秒时间戳
    let mut altered = capture.clone();
    *phase_turn_started_mut(&mut altered, 1)? = json!(true);
    if compare(capture, &altered).is_ok() {
        return Err("boolean is not a clock integer".into());
    }
    Ok(())
}

const USAGE: &str = "\
用法：cargo xtask d63-fixture <模式> [选项]

模式：
  check-inputs          校验入库输入、投影、卡库与全部 data/rules/*.json 哈希
  selftest              校验输入 + 比对器正反控制自检
  prepare --out <目录>   准备新输出目录（input.json + 解压后的 cards-snapshot.json）
  verify  --out <目录>   对拍现导 host-projection.json 并写出 comparison.json

选项：
  --out <目录> / --out=<目录>  指定 prepare / verify 输出目录
  -h, --help                  显示本帮助信息";

enum Mode {
    Help,
    CheckInputs,
    Selftest,
    Prepare(PathBuf),
    Verify(PathBuf),
}

fn parse_args(args: &[String]) -> Result<Mode, String> {
    let Some(mode) = args.first().map(String::as_str) else {
        return Err(USAGE.to_string());
    };
    if matches!(mode, "-h" | "--help") {
        return Ok(Mode::Help);
    }
    let mut out: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Mode::Help),
            "--out" => {
                i += 1;
                let Some(path) = args.get(i).filter(|p| !p.is_empty()) else {
                    return Err("--out 缺少目录参数".to_string());
                };
                out = Some(PathBuf::from(path));
            }
            _ => {
                if let Some(path) = arg.strip_prefix("--out=") {
                    if path.is_empty() {
                        return Err("--out 缺少目录参数".to_string());
                    }
                    out = Some(PathBuf::from(path));
                } else {
                    return Err(format!("未知参数：{arg}"));
                }
            }
        }
        i += 1;
    }
    match mode {
        "check-inputs" => {
            if out.is_some() {
                return Err("check-inputs 不接受 --out 参数".to_string());
            }
            Ok(Mode::CheckInputs)
        }
        "selftest" => {
            if out.is_some() {
                return Err("selftest 不接受 --out 参数".to_string());
            }
            Ok(Mode::Selftest)
        }
        "prepare" => out
            .map(Mode::Prepare)
            .ok_or_else(|| "prepare 需要 --out <目录>".to_string()),
        "verify" => out
            .map(Mode::Verify)
            .ok_or_else(|| "verify 需要 --out <目录>".to_string()),
        other => Err(format!("未知模式：{other}")),
    }
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let mode = match parse_args(args) {
        Ok(m) => m,
        Err(msg) => {
            eprintln!("[xtask d63-fixture] {msg}");
            return Ok(ExitCode::from(2));
        }
    };
    if matches!(mode, Mode::Help) {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let root = util::repo_root()?;
    let verified = load_and_verify_inputs(&root)?;
    match mode {
        Mode::Help => unreachable!(),
        Mode::CheckInputs => {
            println!("Tracked host fixture, card build, rule and tag identities match.");
        }
        Mode::Selftest => {
            selftest(&verified.capture)?;
            println!(
                "Exact clock exceptions accepted; adjacent game, target and invalid clock changes rejected."
            );
        }
        Mode::Prepare(out_arg) => {
            let out = util::resolve_path(&out_arg.to_string_lossy())?;
            require(!out.exists(), "prepare requires a new output directory")?;
            fs::create_dir_all(&out)?;
            fs::write(out.join("input.json"), &verified.source)?;
            fs::write(out.join("cards-snapshot.json"), &verified.cards)?;
            println!(
                "Prepared {}; run the ignored exporter with HM_D63_EXPORT_DIR set to this path.",
                out.display()
            );
        }
        Mode::Verify(out_arg) => {
            let out = util::resolve_path(&out_arg.to_string_lossy())?;
            require(
                fs::read(out.join("input.json"))? == verified.source,
                "actual export input bytes differ",
            )?;
            require(
                fs::read(out.join("cards-snapshot.json"))? == verified.cards,
                "actual export card bytes differ",
            )?;
            let actual_path = out.join("host-projection.json");
            let actual_bytes = fs::read(&actual_path)?;
            let actual: Value = serde_json::from_slice(&actual_bytes)?;
            let (bad, clocks) = compare(&verified.capture, &actual)?;
            let receipt = json!({
                "pass": bad.is_empty(),
                "input_sha256": sha256_hex(&verified.source),
                "actual_projection_sha256": sha256_hex(&actual_bytes),
                "committed_projection_sha256": sha256_hex(&verified.capture_bytes),
                "clock_differences": clocks,
                "unexpected_differences": bad,
                "scope": "all values and types compared; only four enumerated positive integer wall-clock leaves may vary; fixture never rewritten",
            });
            let mut pretty = serde_json::to_string_pretty(&receipt)?;
            pretty.push('\n');
            fs::write(out.join("comparison.json"), pretty.as_bytes())?;
            require(
                bad.is_empty(),
                "unexpected actual host differences; see comparison.json",
            )?;
            println!(
                "{}",
                json!({
                    "pass": true,
                    "clock_differences": clocks.len(),
                    "unexpected_differences": 0
                })
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_doc() -> Value {
        json!({
            "phases": [
                {
                    "phase": "mulligan",
                    "queries": [{ "reply": { "highlight": { "targets": [{ "zone": "hand" }] } } }]
                },
                { "phase": "accepted", "frame": { "game": { "turn": 1, "turnStartedAt": 1000 } } },
                { "phase": "known-edges-and-discover", "frame": { "game": { "turn": 2, "turnStartedAt": 2000 } } },
                { "phase": "hand-left", "frame": { "game": { "turn": 3, "turnStartedAt": 3000 } } },
                { "phase": "assembled", "frame": { "game": { "turn": 4, "turnStartedAt": 4000 } } }
            ]
        })
    }

    #[test]
    fn selftest_controls_pass_on_synthetic_capture() {
        selftest(&sample_doc()).expect("合成夹具应通过全部正反控制");
    }

    #[test]
    fn differences_detects_type_number_kind_and_array_len() {
        let a = json!({ "n": 1, "arr": [1, 2], "a/b": true });
        let b = json!({ "n": 1.0, "arr": [1], "a/b": false, "extra": null });
        let diffs = differences(&a, &b, "");
        let pointers: Vec<&str> = diffs
            .iter()
            .filter_map(|d| d.get("pointer").and_then(Value::as_str))
            .collect();
        assert_eq!(pointers, ["/a~1b", "/arr", "/extra", "/n"]);
    }

    #[test]
    fn parse_args_validates_modes_and_flags() {
        assert!(parse_args(&[]).is_err());
        assert!(matches!(parse_args(&["--help".into()]), Ok(Mode::Help)));
        assert!(matches!(parse_args(&["-h".into()]), Ok(Mode::Help)));
        assert!(matches!(
            parse_args(&["prepare".into(), "--help".into()]),
            Ok(Mode::Help)
        ));
        assert!(matches!(
            parse_args(&["check-inputs".into()]),
            Ok(Mode::CheckInputs)
        ));
        assert!(parse_args(&["check-inputs".into(), "--out=tmp".into()]).is_err());
        assert!(matches!(
            parse_args(&["selftest".into()]),
            Ok(Mode::Selftest)
        ));
        assert!(parse_args(&["prepare".into()]).is_err());
        assert!(parse_args(&["prepare".into(), "--out=".into()]).is_err());
        assert!(matches!(
            parse_args(&["prepare".into(), "--out=tmp".into()]),
            Ok(Mode::Prepare(ref p)) if p == Path::new("tmp")
        ));
        assert!(matches!(
            parse_args(&["verify".into(), "--out".into(), "tmp".into()]),
            Ok(Mode::Verify(ref p)) if p == Path::new("tmp")
        ));
    }

    #[test]
    fn verify_clock_variations_rejects_duplicates() {
        let mut items: Vec<Value> = CLOCKS
            .iter()
            .map(|(ptr, phase)| json!({ "pointer": ptr, "phase": phase }))
            .collect();
        verify_clock_variations(&items).expect("精确 4 项应通过");
        items.push(json!({ "pointer": CLOCKS[0].0, "phase": CLOCKS[0].1 }));
        let err = verify_clock_variations(&items)
            .expect_err("重复时钟指针必须报错")
            .to_string();
        assert!(err.contains("duplicate"), "实际错误：{err}");
    }

    #[test]
    fn verify_rule_inputs_set_rejects_untracked_rule_files() -> crate::Result<()> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("hm-d63-rules-{}-{nonce:x}", std::process::id()));
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("a.json"), b"{}")?;
        fs::write(dir.join("b.json"), b"{}")?;
        fs::write(dir.join("notes.txt"), b"ignore")?;

        let mut map = serde_json::Map::new();
        map.insert("data/rules/a.json".into(), json!("sha-a"));
        let err = verify_rule_inputs_set(&dir, &map)
            .expect_err("漏登磁盘规则文件必须报错")
            .to_string();
        assert!(err.contains("data/rules/b.json"), "实际错误：{err}");

        map.insert("data/rules/b.json".into(), json!("sha-b"));
        verify_rule_inputs_set(&dir, &map).expect("完整集合应通过");

        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
