//! B1-13：Power.log「无法识别行」计数的反向护栏——全部金标输入（含真实日志与
//! 真实格式夹具，明文 `input.log` 与压缩存放的 `input.log.gz` 都扫，IR-A-06）上计数必须为 0。
//!
//! 计数口径是「已知结构前缀命中、正则失配」（`PowerLogParser::note_malformed`）：
//! 客户端改版微调行格式时它才该涨；正常日志里一旦误报，状态页与悬浮层就会长期挂着
//! 「日志摄入异常」，比不报更糟。

use hm_core::log::power::PowerLogParser;

/// 故意写坏的夹具（TS 时代「坏行不抛异常、不打断后续行」用例）：不参与「计数为 0」，
/// 改为断言计数恰好等于其中的结构前缀坏行数，同时充当计数器的正向对照。
/// 7 行：无 value 的 TAG_CHANGE / tag=，坏 SHOW_ENTITY / FULL_ENTITY / TRANSFORMING_ENTITY /
/// HIDE_ENTITY，缺字段的 BLOCK_START（「not a log line at all」没有已知前缀，不计）。
const DELIBERATELY_MALFORMED: &[(&str, u64)] = &[("powerLog-259de9f5bf17", 7)];

/// `power/` 下全部 `meta.source` 以 `real` 开头的 case（`real` / `real-converted`）中，
/// 不在 `scanned` 里的那些（按目录名）。
fn real_cases_not_scanned(root: &std::path::Path, scanned: &[std::path::PathBuf]) -> Vec<String> {
    let mut out = Vec::new();
    let mut total_real = 0usize;
    for entry in std::fs::read_dir(root)
        .expect("读 fixtures/golden/power")
        .filter_map(Result::ok)
    {
        let dir = entry.path();
        let source = hm_golden::case_meta(&dir)["source"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !source.starts_with("real") {
            continue;
        }
        total_real += 1;
        if !scanned.contains(&dir) {
            out.push(
                dir.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
            );
        }
    }
    // 真实 case 的判定本身也不能塌成空集（meta 字段改名时这条护栏会静默失效）
    assert!(total_real >= 6, "真实日志 case 只找到 {total_real} 个");
    out.sort();
    out
}

#[test]
fn golden_power_inputs_have_no_malformed_lines() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let root = hm_golden::require_golden().join("power");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .expect("读 fixtures/golden/power")
        .filter_map(Result::ok)
        .map(|e| e.path())
        // 明文或 `.gz` 都算（IR-A-06：唯一的真实整局 real-bg-139963 只有 input.log.gz）
        .filter(|p| hm_golden::case_file_exists(p, "input.log"))
        .collect();
    dirs.sort();
    // B3-18 退役 91 个合成战棋 case 后 336 个；扫描面塌了要红
    assert!(dirs.len() > 300, "金标 case 数不对：{}", dirs.len());
    // IR-A-06：总数下限挡不住单份缺席——真实日志（`meta.source` 以 real 开头，含压缩存放的
    // real-bg-139963 整局）一份都不许漏扫
    let missing_real = real_cases_not_scanned(&root, &dirs);
    assert!(
        missing_real.is_empty(),
        "这些真实日志 case 没进扫描面：{missing_real:?}"
    );
    let mut offenders: Vec<String> = Vec::new();
    let mut lines_total = 0usize;
    for dir in &dirs {
        let text = hm_golden::read_case_text(dir, "input.log")
            .unwrap_or_else(|e| panic!("读 {} 的 input.log：{e}", dir.display()));
        let mut parser = PowerLogParser::new();
        let mut last_bad: Option<String> = None;
        for line in text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .filter(|l| !l.is_empty())
        {
            let before = parser.malformed_lines_total();
            let _ = parser.handle_line(line);
            lines_total += 1;
            if parser.malformed_lines_total() > before && last_bad.is_none() {
                last_bad = Some(line.chars().take(160).collect());
            }
        }
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if let Some(&(_, want)) = DELIBERATELY_MALFORMED.iter().find(|(n, _)| *n == name) {
            if parser.malformed_lines_total() != want {
                offenders.push(format!(
                    "{name}: 故意写坏的夹具应计 {want} 行，实计 {}",
                    parser.malformed_lines_total()
                ));
            }
            continue;
        }
        if let Some(bad) = last_bad {
            offenders.push(format!(
                "{name}: {} 行（首条 {bad}）",
                parser.malformed_lines_total()
            ));
        }
    }
    println!("{} 个 case / {lines_total} 行", dirs.len());
    assert!(
        offenders.is_empty(),
        "正常日志被计成无法识别行：\n{}",
        offenders.join("\n")
    );
}
