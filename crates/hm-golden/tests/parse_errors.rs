//! B1-13：Power.log「无法识别行」计数的反向护栏——全部金标输入（含唯一的真实日志与
//! 真实格式夹具）上计数必须为 0。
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

#[test]
fn golden_power_inputs_have_no_malformed_lines() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let root = hm_golden::require_golden().join("power");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .expect("读 fixtures/golden/power")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("input.log").is_file())
        .collect();
    dirs.sort();
    // B3-18 退役 91 个合成战棋 case 后 336 个；扫描面塌了要红
    assert!(dirs.len() > 300, "金标 case 数不对：{}", dirs.len());
    let mut offenders: Vec<String> = Vec::new();
    let mut lines_total = 0usize;
    for dir in &dirs {
        let text = std::fs::read_to_string(dir.join("input.log")).expect("读 input.log");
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
