//! 战棋部落 `TAG_RACE` 整型 ↔ `@firestone-hs/reference-data` 的 `Race` 枚举对拍（B-17 / CR-16；
//! r15 台账 G52 / G53）。
//!
//! 原先由 `src/test/bgTribes.test.ts` 直接 `import { Race } from '@firestone-hs/reference-data'` 对拍
//! Rust 的 [`BG_TAG_RACE_INT`]；npm 一退场，那条对拍就断了。这里改读仓库内夹具
//! `tests/fixtures/reference-data-race.json`：该包 3.0.211 版 `dist/enums/race.js` 的 `Race` 枚举原样固化，
//! 出处（包名、版本、文件、文件 sha256）写在夹具的 `source` 段。Rust 用例不再依赖 `node_modules`。
//!
//! TS 用例在删 TS 之前照旧保留（直接读 npm 包），两边并存期间口径一致：同一张 Rust 表、同一份
//! `Race` 枚举、同样的断言（「每个有整型的部落正查 / 反查都对得上」「映射表覆盖全部有整型的部落」
//! 「畸变是 126」「无整型登记表里的部落在枚举里确实没有整型」）。
//!
//! # 刷新夹具（升级 reference-data 时，手工）
//!
//! ```text
//! HM_REFDATA_RACE_JS=<解包目录>/package/dist/enums/race.js \
//!   cargo test -p hm-core --test bg_tribes_reference refresh_fixture_from_race_js
//! ```
//!
//! 再不带变量整跑一遍本文件确认。步骤与出处说明见 `tests/fixtures/README.md`。

use std::path::{Path, PathBuf};

use hm_core::bg::tribes::{BG_TAG_RACE_INT, BG_TRIBES_WITHOUT_RACE_INT, BG_TRIBE_RACES};
use serde_json::{json, Map, Value};

/// 设了它就按它指向的 `race.js` 重写夹具（见模块头）。
const REFRESH_ENV: &str = "HM_REFDATA_RACE_JS";
const PACKAGE: &str = "@firestone-hs/reference-data";
const ABOUT: &str = "@firestone-hs/reference-data 的 Race 枚举（炉石 TAG_RACE 整型 ↔ 种族名）原样固化，按包内声明序。hm-core tests/bg_tribes_reference.rs 拿它与 BG_TAG_RACE_INT 逐值对拍（B-17 / CR-16）。勿手改：升级 reference-data 时按 tests/fixtures/README.md 刷新。";

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reference-data-race.json")
}

/// 夹具整份（运行期读，刷新后不必重编）。
fn fixture() -> Value {
    let path = fixture_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} 不是 JSON：{e}", path.display()))
}

/// 夹具里的 `Race` 枚举：(名字, 整型)，按包内声明序。
fn race_table() -> Vec<(String, i64)> {
    let fx = fixture();
    let race = fx["race"].as_object().expect("夹具缺 race 对象");
    race.iter()
        .map(|(name, n)| {
            let n = n
                .as_i64()
                .unwrap_or_else(|| panic!("race.{name} 不是整数：{n}"));
            (name.clone(), n)
        })
        .collect()
}

/// TS 的 `Race[name]`。
fn race_int(table: &[(String, i64)], name: &str) -> Option<i64> {
    table.iter().find(|(k, _)| k == name).map(|(_, n)| *n)
}

/// TS 数字枚举的反查 `Race[n]`：同一整型有多个名字时后声明的覆盖先声明的（JS 赋值顺序）。
fn race_name(table: &[(String, i64)], n: i64) -> Option<&str> {
    table
        .iter()
        .rev()
        .find(|(_, v)| *v == n)
        .map(|(k, _)| k.as_str())
}

/// 夹具本身成形：出处齐全、枚举不缺不坏（防有人手改出半张表）。
#[test]
fn fixture_names_its_source_and_holds_the_whole_enum() {
    let fx = fixture();
    let src = &fx["source"];
    assert_eq!(src["package"], json!(PACKAGE));
    for key in ["version", "file", "sha256"] {
        assert!(
            src[key].as_str().is_some_and(|s| !s.is_empty()),
            "夹具 source.{key} 缺失"
        );
    }
    let table = race_table();
    assert!(
        table.len() >= 40,
        "Race 只有 {} 项，夹具不完整",
        table.len()
    );
    assert_eq!(race_int(&table, "INVALID"), Some(0));
    for (name, _) in &table {
        assert!(
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
            "种族名应是大写标识符：{name}"
        );
    }
}

/// 仓库还钉着 npm 包时（去 npm 之前），夹具版本必须与 `package.json` 钉的版本相同——升级了包却没刷新
/// 夹具，这里红。去 npm 后 `package.json` 不在（或不再列这个包），夹具就是唯一真源，本条无可比对。
#[test]
fn fixture_version_matches_the_pinned_npm_package() {
    let pkg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../package.json");
    let Ok(text) = std::fs::read_to_string(&pkg) else {
        return;
    };
    let manifest: Value = serde_json::from_str(&text).expect("package.json 不是 JSON");
    let pinned = ["dependencies", "devDependencies"]
        .iter()
        .find_map(|section| manifest[*section][PACKAGE].as_str());
    let Some(pinned) = pinned else {
        return;
    };
    assert_eq!(
        Some(pinned),
        fixture()["source"]["version"].as_str(),
        "package.json 钉的 {PACKAGE} 与夹具版本不一致：按 tests/fixtures/README.md 刷新夹具"
    );
}

/// B-17（G52，原 `bgTribes.test.ts:49`）：Rust `BG_TAG_RACE_INT` 与 reference-data `Race` 逐值一致——
/// 正查 `Race[race] == n`、反查 `Race[n] == race`；映射表覆盖全部有整型的部落。
#[test]
fn b17_tag_race_ints_match_reference_data() {
    let table = race_table();
    for (n, race) in BG_TAG_RACE_INT {
        assert_eq!(
            race_int(&table, race),
            Some(n),
            "{race} 的 Race 整型应为 {n}"
        );
        assert_eq!(race_name(&table, n), Some(race), "Race[{n}] 应为 {race}");
    }
    assert_eq!(
        BG_TAG_RACE_INT.len() + BG_TRIBES_WITHOUT_RACE_INT.len(),
        BG_TRIBE_RACES.len(),
        "映射表覆盖全部已知整型的部落"
    );
}

/// CR-16 / B3-17（G53，原 `bgTribes.test.ts:66` 的宿主那一半）：畸变进白名单，reference-data 3.0.211 起
/// `TAG_RACE` 整型 126、已补进 Rust 映射；「无整型」登记表里的部落在枚举里确实还没有整型（有了就该补进
/// `BG_TAG_RACE_INT`）。`tribesForDisplay` 的那一句属渲染层，不在这里。
#[test]
fn cr16_aberration_is_126_and_unmapped_tribes_have_no_int() {
    let table = race_table();
    assert!(
        BG_TAG_RACE_INT.contains(&(126, "ABERRATION")),
        "Rust BG_TAG_RACE_INT 应含 126 → ABERRATION"
    );
    assert!(BG_TRIBE_RACES.contains(&"ABERRATION"));
    assert_eq!(race_int(&table, "ABERRATION"), Some(126));
    for race in BG_TRIBES_WITHOUT_RACE_INT {
        assert_eq!(
            race_int(&table, race),
            None,
            "{race} 在 reference-data 里有了整型，该补进 BG_TAG_RACE_INT"
        );
    }
}

/* ─────────────── 刷新夹具：解析 tsc 编出的 race.js ─────────────── */

/// `race.js`（tsc 编出的数字枚举）→ (名字, 整型)，按声明序。只认
/// `Race[Race["NAME"] = N] = "NAME";` 一种行形（行尾 `\r\n` / `\n` 都行）；行形认不出、两处名字不一致、
/// 整型不是整数，一律 panic——宁可刷新失败，不写半张表。
fn parse_race_js(src: &str) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    for line in src.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Race[Race[\"") else {
            continue;
        };
        let (name, rest) = rest
            .split_once("\"] = ")
            .unwrap_or_else(|| panic!("认不出的 Race 枚举行：{line}"));
        let (value, rest) = rest
            .split_once("] = \"")
            .unwrap_or_else(|| panic!("认不出的 Race 枚举行：{line}"));
        let tail = rest
            .strip_suffix("\";")
            .unwrap_or_else(|| panic!("认不出的 Race 枚举行：{line}"));
        assert_eq!(name, tail, "枚举行两处名字不一致：{line}");
        let value: i64 = value
            .parse()
            .unwrap_or_else(|e| panic!("整型认不出（{e}）：{line}"));
        out.push((name.to_string(), value));
    }
    assert!(!out.is_empty(), "race.js 里一条 Race 枚举行都没认出来");
    out
}

/// 夹具全文（与仓库里这份同一排版：两格缩进、`source` 在前、`race` 按声明序，末尾换行）。
fn render_fixture(version: &str, sha256: &str, table: &[(String, i64)]) -> String {
    let mut race = Map::new();
    for (name, n) in table {
        race.insert(name.clone(), json!(n));
    }
    let doc = json!({
        "about": ABOUT,
        "source": {
            "package": PACKAGE,
            "version": version,
            "file": "dist/enums/race.js",
            "sha256": sha256,
        },
        "race": race,
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&doc).expect("夹具可序列化")
    )
}

/// 不设 [`REFRESH_ENV`] 时只跑解析器与排版自测（3.0.211 原文节选，CRLF 行尾照原样）；设了就按它指向的
/// `race.js` 重写夹具：版本取同包 `package.json`（`race.js` 往上三级），另记文件 sha256。
#[test]
fn refresh_fixture_from_race_js() {
    let sample = "\"use strict\";\r\nvar Race;\r\n(function (Race) {\r\n    \
                  Race[Race[\"INVALID\"] = 0] = \"INVALID\";\r\n    \
                  Race[Race[\"NAGA\"] = 92] = \"NAGA\";\r\n    \
                  Race[Race[\"ABERRATION\"] = 126] = \"ABERRATION\";\r\n\
                  })(Race = exports.Race || (exports.Race = {}));\r\n";
    let parsed = parse_race_js(sample);
    assert_eq!(
        parsed,
        vec![
            ("INVALID".to_string(), 0),
            ("NAGA".to_string(), 92),
            ("ABERRATION".to_string(), 126),
        ]
    );
    // 仓库里这份夹具就是按 render_fixture 的排版写的：用它自己的内容重渲染应逐字节不变
    let fx = fixture();
    let current = std::fs::read_to_string(fixture_path()).expect("读夹具");
    assert_eq!(
        render_fixture(
            fx["source"]["version"].as_str().expect("version"),
            fx["source"]["sha256"].as_str().expect("sha256"),
            &race_table(),
        ),
        current,
        "夹具排版与刷新器不一致（手改过？）"
    );

    let Some(race_js) = std::env::var_os(REFRESH_ENV).map(PathBuf::from) else {
        return;
    };
    let bytes =
        std::fs::read(&race_js).unwrap_or_else(|e| panic!("读 {} 失败：{e}", race_js.display()));
    let table = parse_race_js(&String::from_utf8_lossy(&bytes));
    let manifest_path = race_js
        .ancestors()
        .nth(3)
        .map(|dir| dir.join("package.json"))
        .unwrap_or_else(|| panic!("{} 上面没有包目录", race_js.display()));
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(&manifest_path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", manifest_path.display())),
    )
    .expect("包的 package.json 不是 JSON");
    assert_eq!(
        manifest["name"],
        json!(PACKAGE),
        "{} 不是 {PACKAGE} 的包",
        manifest_path.display()
    );
    let version = manifest["version"]
        .as_str()
        .expect("包的 package.json 缺 version");
    let text = render_fixture(version, &hm_core::util::sha256_hex(&bytes), &table);
    std::fs::write(fixture_path(), text).expect("写夹具");
    println!(
        "已按 {PACKAGE} {version} 刷新 {}（{} 项）",
        fixture_path().display(),
        table.len()
    );
}
