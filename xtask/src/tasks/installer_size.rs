//! `scripts/check-installer-size.mjs` 的移植：安装包体积预算（E1-11 / EN-17；IR2-H-16 按实测基线收紧）。
//!
//! 单个安装包上限 40 MiB（总闸）；`scripts/installer-size-baseline.json` 登记了某种类（`msi` / `nsis`）
//! 的实测时，该种类上限 = 实测 × (1 + headroom)（缺省 20%，向下取整），且不超过总闸。为什么是这些数，
//! 见 JS 版头注释。
//!
//! C13（含 PDB）：安装包里 hearthmate.pdb 与 hearthmate.exe 并列（release 档 strip = "none" +
//! debug = "line-tables-only"）；按行表级 PDB 约为 exe 的 1.5～2.5 倍、LZMA / CAB 约压到 1/4 估，每个安装包
//! 预计 +6～11 MB，估算依据见 JS 版头注释。总闸与基线规则不变，回填基线时以含 PDB 的实测为准。
//!
//! 用法：`cargo xtask installer-size [bundle 目录，缺省 target/release/bundle]`（相对当前工作目录）。
//! 找不到任何安装包也算失败（出包步骤悄悄没产物时不能静默放行）。体积打印按 JS `toFixed(1)` 的舍入。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

use crate::util;

/// 单个安装包的体积上限（字节）：总闸，登记了实测基线时再按基线收紧。
const INSTALLER_MAX_BYTES: u64 = 40 * 1024 * 1024;

/// 实测基线文件（相对仓库根）。
const BASELINE_FILE: &str = "scripts/installer-size-baseline.json";

/// 基线之上允许的增长比例（缺省 20%）。
const DEFAULT_HEADROOM: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Msi,
    Nsis,
}

/// 安装包文件名 → 种类；认不出返回 None。
fn installer_kind(file: &Path) -> Option<Kind> {
    let name = file.file_name()?.to_string_lossy().to_lowercase();
    if name.ends_with(".msi") {
        Some(Kind::Msi)
    } else if name.ends_with("-setup.exe") {
        Some(Kind::Nsis)
    } else {
        None
    }
}

#[derive(Debug, PartialEq)]
struct Baseline {
    msi: Option<f64>,
    nsis: Option<f64>,
    headroom: f64,
}

impl Baseline {
    fn bytes_of(&self, kind: Kind) -> Option<f64> {
        match kind {
            Kind::Msi => self.msi,
            Kind::Nsis => self.nsis,
        }
    }
}

/// `Number.isSafeInteger(v)`。
fn safe_integer(v: &Value) -> Option<f64> {
    let x = v.as_f64()?;
    (x.is_finite() && x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_991.0).then_some(x)
}

/// 解析基线 JSON（`{ "installers": { "msi": 字节, "nsis": 字节 }, "headroom"?: 0.2, "measuredAt"?: "…" }`）。
/// 形状不对返回 None（按没有基线处理，不让一份坏文件把闸放宽或卡死）。
fn parse_baseline(text: &str) -> Option<Baseline> {
    let raw: Value = serde_json::from_str(text).ok()?;
    // JS：`!installers || typeof installers !== 'object'`（数组也是 object，但取不到 msi / nsis）
    let installers = raw.get("installers")?;
    if !matches!(installers, Value::Object(_) | Value::Array(_)) {
        return None;
    }
    let mut msi = None;
    let mut nsis = None;
    for (key, slot) in [("msi", &mut msi), ("nsis", &mut nsis)] {
        let Some(bytes) = installers.as_object().and_then(|m| m.get(key)) else {
            continue;
        };
        let n = safe_integer(bytes)?;
        if n <= 0.0 {
            return None;
        }
        *slot = Some(n);
    }
    if msi.is_none() && nsis.is_none() {
        return None;
    }
    let headroom = match raw.get("headroom") {
        None | Some(Value::Null) => DEFAULT_HEADROOM,
        Some(Value::Number(n)) => n.as_f64()?,
        Some(_) => return None,
    };
    if !(0.0..=1.0).contains(&headroom) {
        return None;
    }
    Some(Baseline {
        msi,
        nsis,
        headroom,
    })
}

/// 某个安装包的上限：有该种类的基线时 = 基线 × (1 + headroom)（向下取整），且不超过总闸。
fn installer_limit(file: &Path, baseline: Option<&Baseline>) -> f64 {
    let max = INSTALLER_MAX_BYTES as f64;
    let Some(b) = baseline else {
        return max;
    };
    match installer_kind(file).and_then(|k| b.bytes_of(k)) {
        Some(base) => max.min((base * (1.0 + b.headroom)).floor()),
        None => max,
    }
}

/// bundle 目录下认作安装包的文件：`msi/*.msi` 与 `nsis/*-setup.exe`（与 release.yml 收集口径一致）。
fn list_installers(bundle_dir: &Path) -> crate::Result<Vec<(PathBuf, u64)>> {
    let mut out = Vec::new();
    for (sub, suffix) in [("msi", ".msi"), ("nsis", "-setup.exe")] {
        let dir = bundle_dir.join(sub);
        if !dir.exists() {
            continue;
        }
        for name in util::sorted_dir_names(&dir)? {
            if !name.to_lowercase().ends_with(suffix) {
                continue;
            }
            let file = dir.join(name);
            let bytes = std::fs::metadata(&file)?.len();
            out.push((file, bytes));
        }
    }
    Ok(out)
}

/// 读仓库里的基线文件；缺失 / 形状不对返回 None。
fn read_baseline() -> crate::Result<Option<Baseline>> {
    let file = util::repo_root()?.join(BASELINE_FILE);
    if !file.exists() {
        return Ok(None);
    }
    Ok(parse_baseline(&util::read_text(&file)?))
}

fn mib(bytes: f64) -> String {
    format!("{} MiB", util::js_to_fixed(bytes / 1024.0 / 1024.0, 1))
}

fn basename(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn report_line(file: &Path, bytes: u64, baseline: Option<&Baseline>) -> String {
    let size = bytes as f64;
    let base = installer_kind(file).and_then(|k| baseline.and_then(|b| b.bytes_of(k)));
    let delta = match base {
        Some(base) => format!(
            "，较基线 {}{}（{}%）",
            if size >= base { '+' } else { '-' },
            mib((size - base).abs()),
            util::js_to_fixed((size - base) / base * 100.0, 1)
        ),
        None => String::new(),
    };
    format!(
        "[installer-size] {}：{}（{bytes} 字节；上限 {}{delta}）",
        basename(file),
        mib(size),
        mib(installer_limit(file, baseline))
    )
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let bundle_dir =
        util::resolve_path(args.first().map_or("target/release/bundle", String::as_str))?;
    let installers = list_installers(&bundle_dir)?;
    if installers.is_empty() {
        eprintln!(
            "[installer-size] {} 下没有 msi / nsis 安装包",
            bundle_dir.display()
        );
        return Ok(ExitCode::FAILURE);
    }
    let baseline = read_baseline()?;
    if baseline.is_none() {
        println!(
            "[installer-size] 未登记实测基线（{BASELINE_FILE}）：按总闸 {}；首批出包后把下面的字节数回填进基线即可收紧到「实测 + 20%」",
            mib(INSTALLER_MAX_BYTES as f64)
        );
    }
    for (file, bytes) in &installers {
        println!("{}", report_line(file, *bytes, baseline.as_ref()));
    }
    let over: Vec<String> = installers
        .iter()
        .filter(|(file, bytes)| *bytes as f64 > installer_limit(file, baseline.as_ref()))
        .map(|(file, bytes)| format!("{} {}", basename(file), mib(*bytes as f64)))
        .collect();
    if !over.is_empty() {
        eprintln!("[installer-size] 超出体积预算：{}", over.join("，"));
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: f64 = 1024.0 * 1024.0;

    /// r13-xtask ③：体积总闸、基线文件、默认余量与 JS 版同值（一边改了另一边没改即红）。
    #[test]
    fn constants_match_js() {
        use crate::js_consts;
        let js = js_consts::script("check-installer-size.mjs");
        assert_eq!(
            js_consts::integer(&js, "INSTALLER_MAX_BYTES"),
            INSTALLER_MAX_BYTES
        );
        assert_eq!(js_consts::string(&js, "BASELINE_FILE"), BASELINE_FILE);
        assert!(
            (js_consts::float(&js, "DEFAULT_HEADROOM") - DEFAULT_HEADROOM).abs() < f64::EPSILON
        );
    }

    /// 平移 `src/test/installerHardening.test.ts`「IR2-H-16 按实测基线收紧」。
    #[test]
    fn baseline_tightens_limit() {
        let baseline = parse_baseline(&format!(
            "{{\"installers\":{{\"nsis\":{},\"msi\":{}}},\"measuredAt\":\"2026-09-25\"}}",
            10.0 * MIB,
            12.0 * MIB
        ))
        .expect("合法基线");
        assert!((baseline.headroom - 0.2).abs() < f64::EPSILON);
        let limit = |name: &str| installer_limit(Path::new(name), Some(&baseline));
        assert!((limit("HearthMate_0.9.0_x64-setup.exe") - 12.0 * MIB).abs() < 0.5);
        assert!((limit("HearthMate_0.9.0_x64_zh-CN.msi") - (12.0 * MIB * 1.2).floor()).abs() < 0.5);
        assert!((limit("other.zip") - INSTALLER_MAX_BYTES as f64).abs() < 0.5);
        let big = parse_baseline(&format!("{{\"installers\":{{\"nsis\":{}}}}}", 39.0 * MIB));
        let big_limit = installer_limit(Path::new("x-setup.exe"), big.as_ref());
        assert!((big_limit - INSTALLER_MAX_BYTES as f64).abs() < 0.5);
        assert!(
            (installer_limit(Path::new("x-setup.exe"), None) - INSTALLER_MAX_BYTES as f64).abs()
                < 0.5
        );
        for bad in [
            "{not json",
            "{}",
            "{\"installers\":{}}",
            "{\"installers\":{\"nsis\":-1}}",
            "{\"installers\":{\"nsis\":1.5}}",
            "{\"installers\":{\"nsis\":10},\"headroom\":3}",
        ] {
            assert_eq!(parse_baseline(bad), None, "{bad}");
        }
    }

    #[test]
    fn kinds_and_report_text() {
        assert_eq!(installer_kind(Path::new("a/B.MSI")), Some(Kind::Msi));
        assert_eq!(installer_kind(Path::new("x-Setup.exe")), Some(Kind::Nsis));
        assert_eq!(installer_kind(Path::new("x.zip")), None);
        assert_eq!(mib(INSTALLER_MAX_BYTES as f64), "40.0 MiB");
        let baseline = Baseline {
            msi: None,
            nsis: Some(10.0 * MIB),
            headroom: 0.2,
        };
        let line = report_line(
            Path::new("nsis/a-setup.exe"),
            11 * 1024 * 1024,
            Some(&baseline),
        );
        assert_eq!(
            line,
            "[installer-size] a-setup.exe：11.0 MiB（11534336 字节；上限 12.0 MiB，较基线 +1.0 MiB（10.0%））"
        );
    }
}
