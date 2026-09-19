//! 战棋 VM 对拍（W1-bg）。
//!
//! 遍历 `fixtures/golden/power/*/`，取 `vm.json` 里 `bg != null` 的 case，把
//! `events.jsonl` 逐条喂给 [`BgOps`]，再把 `bg_vm()` / `bg_pool_vm()` 的产物与金标
//! 的 `bg` / `bgPool` 逐字段比对。
//!
//! # 两处口径
//!
//! 1. **`sim*` 字段两侧一起剔除。** 本项目不移植战斗模拟（规格 §0.1），金标里由 TS 版
//!    算出的 `simResult` / `simUnsupportedReason` / `simTiers` / `simContext` /
//!    `simUnknownInputs` / `simUnsupportedTrinkets` 在 Rust 侧一律缺省，
//!    `simUnsupportedReason` 恒为 `"unsupported"`。剔除是**契约差异**，不是对拍豁免：
//!    非 `sim*` 的字段一条都不放过。这一点由 [`strip_sim_fields`] 自身的用例锁住。
//! 2. **构筑上下文自己从事件流推。** 不读 `vm.json.game`——那会让对拍变成拿答案凑输入。
//!    推导逻辑见 [`hm_golden::power::ConstructedStub`]，取舍写在那里。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use hm_core::bg::BgOps;
use hm_core::events::PowerEvent;
use hm_golden::cards::{GoldenCardsDb, GoldenCardsSeed};
use hm_golden::power::ConstructedStub;
use hm_golden::{golden_available, golden_root, json_eq_canonical};
use serde_json::Value;

/// `vm.json` 里属于战斗模拟、本版本不产出的字段前缀。
const SIM_FIELD_PREFIX: &str = "sim";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseMeta {
    cards_db: String,
    #[serde(default)]
    has_vm: bool,
}

fn power_root() -> PathBuf {
    golden_root().join("power")
}

fn read_text(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(|e| format!("读 {} 失败：{e}", file.display()))
}

/// 剔除 `sim*` 字段（对象顶层）。
fn strip_sim_fields(value: &Value) -> Value {
    let Some(obj) = value.as_object() else {
        return value.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, v) in obj {
        if k.starts_with(SIM_FIELD_PREFIX) {
            continue;
        }
        out.insert(k.clone(), v.clone());
    }
    Value::Object(out)
}

/// 随包快照 36022 张卡，41 个 case 共用一份（对应 TS 自检的 `snapshotDb` 复用）。
fn snapshot_db(repo_root: &Path) -> Result<Arc<GoldenCardsDb>, String> {
    static DB: OnceLock<Result<Arc<GoldenCardsDb>, String>> = OnceLock::new();
    DB.get_or_init(|| GoldenCardsDb::from_snapshot(repo_root, "zhCN").map(Arc::new))
        .clone()
}

fn load_db(dir: &Path, meta: &CaseMeta, repo_root: &Path) -> Result<Arc<GoldenCardsDb>, String> {
    match meta.cards_db.as_str() {
        "fake" => {
            let text = read_text(&dir.join("cards.json"))?;
            let seeds: Vec<GoldenCardsSeed> =
                serde_json::from_str(&text).map_err(|e| format!("cards.json 解析失败：{e}"))?;
            GoldenCardsDb::from_seeds(&seeds).map(Arc::new)
        }
        "snapshot" => snapshot_db(repo_root),
        other => Err(format!("未知 cardsDb 口径 {other}")),
    }
}

fn parse_events(dir: &Path) -> Result<Vec<PowerEvent>, String> {
    let text = read_text(&dir.join("events.jsonl"))?;
    let mut out = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let ev: PowerEvent = serde_json::from_str(line)
            .map_err(|e| format!("events.jsonl 第 {} 行解析失败：{e}", line_no + 1))?;
        out.push(ev);
    }
    Ok(out)
}

struct Replayed {
    bg: Value,
    bg_pool: Value,
}

fn replay(dir: &Path, meta: &CaseMeta, repo_root: &Path) -> Result<Replayed, String> {
    let db = load_db(dir, meta, repo_root)?;
    let events = parse_events(dir)?;
    let mut bg = BgOps::new();
    let mut cs = ConstructedStub::new();
    for ev in &events {
        cs.feed(&mut bg, db.as_ref(), ev);
    }
    let bg_vm = serde_json::to_value(bg.bg_vm(&cs.ctx(db.as_ref())))
        .map_err(|e| format!("bg VM 序列化失败：{e}"))?;
    let bg_pool = serde_json::to_value(bg.bg_pool_vm(&cs.ctx(db.as_ref())))
        .map_err(|e| format!("bgPool 序列化失败：{e}"))?;
    Ok(Replayed { bg: bg_vm, bg_pool })
}

/// 收集所有 `bg != null` 的 case 目录名。
fn bg_case_dirs() -> Vec<String> {
    let root = power_root();
    let mut dirs: Vec<String> = fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("读 {} 失败：{e}", root.display()))
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    dirs.retain(|dir| {
        let vm = root.join(dir).join("vm.json");
        let Ok(text) = fs::read_to_string(&vm) else {
            return false;
        };
        serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("bg").cloned())
            .is_some_and(|bg| !bg.is_null())
    });
    dirs
}

#[test]
fn bg_vm_matches_golden() {
    if !golden_available() {
        eprintln!("fixtures/golden 不存在，跳过（跑 npm run dump-golden 生成）");
        return;
    }
    let repo_root = golden_root()
        .parent()
        .and_then(Path::parent)
        .expect("金标根的上两级即仓库根")
        .to_path_buf();
    let root = power_root();
    let dirs = bg_case_dirs();
    // §9.1：零匹配不算通过
    assert!(
        dirs.len() >= 100,
        "bg != null 的 case 只有 {}（导出时是 107），扫描面塌了",
        dirs.len()
    );

    let mut failures: Vec<String> = Vec::new();
    for dir in &dirs {
        let case = root.join(dir);
        let meta_text = fs::read_to_string(case.join("meta.json"))
            .unwrap_or_else(|e| panic!("{dir}: 读 meta.json 失败：{e}"));
        let meta: CaseMeta = serde_json::from_str(&meta_text)
            .unwrap_or_else(|e| panic!("{dir}: meta.json 解析失败：{e}"));
        assert!(meta.has_vm, "{dir}: bg 非空却没有 vm.json");
        let expected: Value = serde_json::from_str(
            &fs::read_to_string(case.join("vm.json"))
                .unwrap_or_else(|e| panic!("{dir}: 读 vm.json 失败：{e}")),
        )
        .unwrap_or_else(|e| panic!("{dir}: vm.json 解析失败：{e}"));

        let replayed = match replay(&case, &meta, &repo_root) {
            Ok(r) => r,
            Err(e) => {
                failures.push(format!("{dir}: 重放失败：{e}"));
                continue;
            }
        };
        let want_bg = strip_sim_fields(&expected["bg"]);
        let got_bg = strip_sim_fields(&replayed.bg);
        if !json_eq_canonical(&got_bg, &want_bg) {
            failures.push(format!("{dir}: bg 不符\n{}", first_diff(&got_bg, &want_bg)));
        }
        let want_pool = &expected["bgPool"];
        if !json_eq_canonical(&replayed.bg_pool, want_pool) {
            failures.push(format!(
                "{dir}: bgPool 不符\n{}",
                first_diff(&replayed.bg_pool, want_pool)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} / {} 个 case 不符：\n{}",
        failures.len(),
        dirs.len(),
        failures.join("\n")
    );
}

/// 本版本的 `simUnsupportedReason` 恒为 `"unsupported"`：这是契约，不能顺手被剔除口径掩盖。
#[test]
fn every_bg_case_reports_simulation_unsupported() {
    if !golden_available() {
        return;
    }
    let repo_root = golden_root()
        .parent()
        .and_then(Path::parent)
        .expect("仓库根")
        .to_path_buf();
    let root = power_root();
    let dirs = bg_case_dirs();
    assert!(!dirs.is_empty(), "扫描面为空");
    for dir in &dirs {
        let case = root.join(dir);
        let meta: CaseMeta =
            serde_json::from_str(&fs::read_to_string(case.join("meta.json")).expect("meta"))
                .expect("meta 解析");
        let replayed = replay(&case, &meta, &repo_root).expect("重放");
        assert_eq!(
            replayed
                .bg
                .get("simUnsupportedReason")
                .and_then(Value::as_str),
            Some("unsupported"),
            "{dir}: BgVM.simUnsupportedReason 必须是 unsupported"
        );
        for key in [
            "simResult",
            "simTiers",
            "simContext",
            "simUnknownInputs",
            "simUnsupportedTrinkets",
        ] {
            assert!(
                replayed.bg.get(key).is_none(),
                "{dir}: BgVM.{key} 必须缺省（战斗模拟不移植）"
            );
        }
    }
}

/// 报第一处差异；对象按键、数组按下标递归。
fn first_diff(got: &Value, want: &Value) -> String {
    fn walk(got: &Value, want: &Value, path: &str, out: &mut Vec<String>) {
        if out.len() >= 8 {
            return;
        }
        match (got, want) {
            (Value::Object(a), Value::Object(b)) => {
                let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
                keys.sort();
                keys.dedup();
                for k in keys {
                    let p = format!("{path}/{k}");
                    match (a.get(k), b.get(k)) {
                        (Some(x), Some(y)) => walk(x, y, &p, out),
                        (Some(x), None) => out.push(format!("  {p}: 多出 {x}")),
                        (None, Some(y)) => out.push(format!("  {p}: 缺少 {y}")),
                        (None, None) => {}
                    }
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                if a.len() != b.len() {
                    out.push(format!("  {path}: 长度 {} ≠ {}", a.len(), b.len()));
                }
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    walk(x, y, &format!("{path}[{i}]"), out);
                }
            }
            _ => {
                if !json_eq_canonical(got, want) {
                    out.push(format!("  {path}: {got} ≠ {want}"));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(got, want, "", &mut out);
    if out.is_empty() {
        "  （canonical 比较不等但逐字段相同——检查 json_eq_canonical）".to_string()
    } else {
        out.join("\n")
    }
}

#[cfg(test)]
mod strip_tests {
    use super::strip_sim_fields;
    use serde_json::json;

    #[test]
    fn strips_only_sim_prefixed_top_level_keys() {
        let v = json!({
            "heroes": [{ "name": "simon" }],
            "simResult": { "win": 1 },
            "simUnsupportedReason": "duo",
            "seenRaces": ["MECH"],
            "shop": [{ "cardId": "simX" }]
        });
        let stripped = strip_sim_fields(&v);
        assert_eq!(
            stripped,
            json!({
                "heroes": [{ "name": "simon" }],
                "seenRaces": ["MECH"],
                "shop": [{ "cardId": "simX" }]
            }),
            "只剔顶层 sim* 键，嵌套里以 sim 开头的值不受影响"
        );
    }
}
