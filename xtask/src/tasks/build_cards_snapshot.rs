//! `build-cards-snapshot`：生成随包卡库快照 `data/cards-snapshot-<locale>.json.gz`（补丁日 SOP `docs/rust/03`
//! §3 第 1 行）。
//!
//! 裁剪与编码不在这里另写一份：直接调生产代码 `hm_data::cards::snapshot` 的
//! `map_hsjson_cards`（逐卡校验 + 裁剪）与 `encode_cards_snapshot`，再 gzip；写盘前用
//! `decode_cards_snapshot` 回读一遍，保证应用加载口径能认。离线：只读本地 HSJSON `cards.json`，不联网。
//!
//! 参数：`--input <cards.json>`（必填，HSJSON `/v1/<build>/<locale>/cards.json` 全量）、
//! `--locale zhCN|enUS`（必填）、`--build <n>`（必填，HSJSON 目录的 build 号）、
//! `--out <file>`（默认 `data/cards-snapshot-<locale>.json.gz`）、`--date YYYY-MM-DD`（默认今天，UTC）。
//! 产品快照更新不覆盖金标的历史输入：MANIFEST.cardsSnapshot 固定回放版本，
//! `hm-golden::replay_snapshot` 加载其独立副本；当前 build 由 card_support 矩阵核对。
//!
//! 机制补充事实（`crates/hm-data/data/card-mechanics.json`）是唯一事实源：快照只存 HSJSON 原样的
//! `mechanics`，补充事实由运行期按 build 叠加。新 build 先用 `--card-defs <CardDefs.xml>
//! --source <pinned URL>` 只生成补充表（`--input` 必须是同一 build 的 HSJSON，逐条核对 (id, dbfId)；
//! 可选 `--mechanics-out`；该 build 已有不同条目时拒绝覆盖，确认要换加 `--force`）；补充表没有该 build
//! 时拒绝生成快照。补充表只留本次写入的 build 与金标回放的 build：写入新 build 即丢掉上一个随包 build
//! 的条目，所以随包快照要紧跟着按新 build 重新生成。运行期不在表里的 build 逐卡比对这一段：卡记录没变的
//! 沿用，新卡与改过的卡事实未知。

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hm_data::cards::snapshot::{
    cards_snapshot_file_name, decode_cards_snapshot, encode_cards_snapshot, map_hsjson_cards,
    CardsSnapshot, CARDS_SNAPSHOT_VERSION,
};

use crate::jscompat::node;

mod mechanics;

/// 随包快照只发这两种语言（`verify-production-build` 按同一清单核对）。
const LOCALES: [&str; 2] = ["zhCN", "enUS"];

/// 一次生成的结果（打印与单测共用）。
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Built {
    pub(crate) cards: usize,
    pub(crate) collectible: usize,
    pub(crate) build: i64,
    pub(crate) gz_bytes: usize,
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let (Some(input), Some(locale), Some(build)) = (
        node::arg(args, "--input"),
        node::arg(args, "--locale"),
        node::arg(args, "--build"),
    ) else {
        eprintln!(
            "用法：cargo xtask-gen build-cards-snapshot --input <HSJSON cards.json> --locale zhCN|enUS --build <n> [--out <file.json.gz>] [--date YYYY-MM-DD]"
        );
        eprintln!(
            "补充表：cargo xtask-gen build-cards-snapshot --input <同 build 的 HSJSON cards.json> --locale enUS --build <n> --card-defs <CardDefs.xml> --source <pinned URL> [--mechanics-out <file>] [--force]"
        );
        return Ok(ExitCode::from(2));
    };
    if !LOCALES.contains(&locale.as_str()) {
        eprintln!("--locale 只接受 {}，收到 {locale}", LOCALES.join(" / "));
        return Ok(ExitCode::from(2));
    }
    let Some(build) = build.parse::<i64>().ok().filter(|b| *b > 0) else {
        eprintln!("--build 须为正整数（HSJSON 目录的 build 号），收到 {build}");
        return Ok(ExitCode::from(2));
    };
    let out = match node::arg(args, "--out") {
        Some(p) => PathBuf::from(p),
        None => node::repo_root()?
            .join("data")
            .join(cards_snapshot_file_name(&locale)),
    };
    let date = node::arg(args, "--date").unwrap_or_else(node::today_iso);
    let text = fs::read_to_string(&input).map_err(|e| format!("{input}: {e}"))?;
    if let Some(xml) = node::arg(args, "--card-defs") {
        let source =
            node::arg(args, "--source").ok_or("--card-defs requires --source <pinned URL>")?;
        let facts_out = node::arg(args, "--mechanics-out").map_or_else(
            || node::repo_root().map(|r| r.join("crates/hm-data/data/card-mechanics.json")),
            |p| Ok(PathBuf::from(p)),
        )?;
        let force = args.iter().any(|a| a == "--force");
        mechanics::write(
            &fs::read_to_string(xml)?,
            &text,
            build,
            &source,
            &facts_out,
            force,
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    let built = build_snapshot(&text, &locale, build, &date, &out)?;
    println!(
        "已写出 {}：locale {locale}，build {}，{} 张卡（可收集 {}），gzip {} 字节",
        out.display(),
        built.build,
        built.cards,
        built.collectible,
        built.gz_bytes
    );
    Ok(ExitCode::SUCCESS)
}

/// HSJSON `cards.json` 正文 → 裁剪 → 编码 → 回读校验 → gzip 写到 `out`。
///
/// 不叠补充事实（运行期按 build 叠加）；但补充表必须已有这个 build，否则随包快照在运行期没有事实可叠。
pub(crate) fn build_snapshot(
    cards_json: &str,
    locale: &str,
    build: i64,
    generated_at: &str,
    out: &Path,
) -> crate::Result<Built> {
    let value: serde_json::Value = serde_json::from_str(cards_json)?;
    let cards = map_hsjson_cards(&value)?;
    if !hm_data::cards::mechanics::covers_build(build) {
        return Err(format!(
            "card-mechanics.json 没有 build {build} 的补充事实：先用 --card-defs 为这个 build 生成"
        )
        .into());
    }
    let collectible = cards.iter().filter(|c| c.collectible == Some(true)).count();
    let snapshot = CardsSnapshot {
        v: CARDS_SNAPSHOT_VERSION,
        locale: locale.to_string(),
        build,
        generated_at: generated_at.to_string(),
        cards,
    };
    let encoded = encode_cards_snapshot(&snapshot)?;
    // 应用加载走 decode_cards_snapshot：回读不过（版本 / 结构）就不写盘
    let decoded = decode_cards_snapshot(&encoded)
        .ok_or("编码后的快照回读失败（decode_cards_snapshot 拒绝）")?;
    if decoded.cards.len() != snapshot.cards.len() || decoded.build != build {
        return Err(format!(
            "快照回读不一致：{} 张 / build {}，应为 {} 张 / build {build}",
            decoded.cards.len(),
            decoded.build,
            snapshot.cards.len()
        )
        .into());
    }
    // GzBuilder 默认 mtime = 0：同输入同字节，便于审 diff
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    enc.write_all(encoded.as_bytes())?;
    let gz = enc.finish()?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    fs::write(out, &gz).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(Built {
        cards: snapshot.cards.len(),
        collectible,
        build,
        gz_bytes: gz.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_data::cards::mechanics::{SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS};
    use std::io::Read as _;

    /// 离线：三张小样本（含一张 BE 可收集卡与一张衍生卡）→ 写 gz → 解压 + decode 回来张数 / build / 语言一致。
    #[test]
    fn build_snapshot_round_trips_offline() {
        let sample = r#"[
          {"id":"BE_153","dbfId":128200,"name":"阳炎清算","cost":4,"type":"SPELL","set":"BE","cardClass":"PALADIN","rarity":"RARE","collectible":true},
          {"id":"BE_153t","dbfId":128201,"name":"最终清算","cost":0,"type":"SPELL","set":"BE","cardClass":"PALADIN"},
          {"id":"CS2_029","dbfId":315,"name":"火球术","cost":4,"type":"SPELL","set":"LEGACY","cardClass":"MAGE","rarity":"FREE","collectible":true,"mechanics":["SPELLPOWER"]}
        ]"#;
        let dir = std::env::temp_dir().join(format!("hm-xtask-snapshot-{}", std::process::id()));
        let out = dir.join("cards-snapshot-zhCN.json.gz");
        let built = build_snapshot(sample, "zhCN", 255_026, "2026-10-14", &out).expect("生成");
        assert_eq!(built.cards, 3);
        assert_eq!(built.collectible, 2);
        assert_eq!(built.build, 255_026);
        let gz = fs::read(&out).expect("读回");
        assert_eq!(gz.len(), built.gz_bytes);
        let mut text = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut text)
            .expect("gunzip");
        let snap = decode_cards_snapshot(&text).expect("应用口径能解码");
        assert_eq!(snap.cards.len(), 3);
        assert_eq!(snap.build, 255_026);
        assert_eq!(snap.locale, "zhCN");
        assert_eq!(snap.generated_at, "2026-10-14");
        assert!(snap
            .cards
            .iter()
            .any(|c| c.id == "BE_153t" && c.set.as_deref() == Some("BE")));
        // 同输入同字节（gzip 头 mtime 固定为 0）
        let out2 = dir.join("again.json.gz");
        build_snapshot(sample, "zhCN", 255_026, "2026-10-14", &out2).expect("再生成");
        assert_eq!(fs::read(&out2).expect("读回"), gz);
        let _ = fs::remove_dir_all(&dir);
    }

    /// 坏载荷（缺 dbfId）整份拒绝、不写盘。
    #[test]
    fn build_snapshot_rejects_invalid_card() {
        let dir =
            std::env::temp_dir().join(format!("hm-xtask-snapshot-bad-{}", std::process::id()));
        let out = dir.join("bad.json.gz");
        let err = build_snapshot(
            r#"[{"id":"X_1","name":"x"}]"#,
            "enUS",
            1,
            "2026-10-14",
            &out,
        )
        .expect_err("缺 dbfId 应拒绝");
        assert!(err.to_string().contains("invalid card identity"), "{err}");
        assert!(!out.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// 快照只存 HSJSON 原样的 `mechanics`，补充事实（TIME_211 的 FABLED）不编进快照——单一事实源在补充表。
    #[test]
    fn build_snapshot_keeps_hsjson_mechanics_only() {
        let sample = r#"[
          {"id":"TIME_211","dbfId":119928,"name":"Fabled","cost":5,"type":"MINION","set":"TIME_TRAVEL","collectible":true},
          {"id":"CS2_029","dbfId":315,"name":"Fireball","cost":4,"type":"SPELL","set":"LEGACY","collectible":true,"mechanics":["SPELLPOWER"]}
        ]"#;
        let dir =
            std::env::temp_dir().join(format!("hm-xtask-snapshot-facts-{}", std::process::id()));
        let out = dir.join("cards-snapshot-enUS.json.gz");
        build_snapshot(
            sample,
            "enUS",
            hm_data::cards::db::PAST_SETS_BUILD,
            "2026-11-06",
            &out,
        )
        .expect("生成");
        let mut text = String::new();
        flate2::read::GzDecoder::new(&fs::read(&out).expect("读回")[..])
            .read_to_string(&mut text)
            .expect("gunzip");
        let snap = decode_cards_snapshot(&text).expect("解码");
        let mechanics = |id: &str| {
            snap.cards
                .iter()
                .find(|c| c.id == id)
                .and_then(|c| c.mechanics.clone())
        };
        assert_eq!(mechanics("TIME_211"), None);
        assert_eq!(mechanics("CS2_029"), Some(vec!["SPELLPOWER".to_owned()]));
        let _ = fs::remove_dir_all(&dir);
    }

    /// 补充表没有这个 build 时不生成快照（运行期没有事实可叠）。
    #[test]
    fn build_snapshot_rejects_a_build_without_facts() {
        let dir =
            std::env::temp_dir().join(format!("hm-xtask-snapshot-nofacts-{}", std::process::id()));
        let out = dir.join("cards-snapshot-enUS.json.gz");
        let err = build_snapshot(
            r#"[{"id":"CS2_029","dbfId":315,"name":"Fireball","cost":4}]"#,
            "enUS",
            999_999,
            "2026-11-06",
            &out,
        )
        .expect_err("没有补充事实的 build");
        assert!(err.to_string().contains("999999"), "{err}");
        assert!(!out.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// 补充标签里 HSJSON 自己的 `mechanics` 也会列出的几个（256589：COMBO 161 张、CORRUPT 36 张、IMMUNE 8 张）。
    /// 其余补充标签 HSJSON 从不列出，只能由补充表在运行期叠加；新 build 的 HSJSON 开始列出哪个，就加到这里。
    const HSJSON_ALSO_LISTS: [&str; 3] = ["COMBO", "CORRUPT", "IMMUNE"];

    /// 随包快照必须就是现行生成器的产物。重生成要同 build 的 HSJSON 原件，它不入库，门禁里只能核结构：
    /// 解压后的正文按生成器的编码重写一遍逐字节不变；`mechanics` 只有 HSJSON 原样的机制，只由补充表提供的
    /// 事实一条都不能烤进快照。
    #[test]
    fn bundled_snapshots_match_the_generator() {
        let supplement_only = |tag: &str| {
            SUPPLEMENT_TAGS
                .into_iter()
                .chain(SUPPLEMENT_ACTIONS)
                .any(|t| t == tag)
                && !HSJSON_ALSO_LISTS.contains(&tag)
        };
        let regenerate = "用 build-cards-snapshot 按快照的 build 重新生成";
        let data = node::repo_root().unwrap().join("data");
        for locale in LOCALES {
            let gz = fs::read(data.join(cards_snapshot_file_name(locale))).unwrap();
            let mut text = String::new();
            flate2::read::GzDecoder::new(&gz[..])
                .read_to_string(&mut text)
                .unwrap();
            let snap = decode_cards_snapshot(&text).expect("应用口径能解码");
            assert_eq!(snap.locale, locale);
            let encoded = encode_cards_snapshot(&snap).unwrap();
            let same = encoded
                .bytes()
                .zip(text.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            assert!(
                encoded == text,
                "{locale}：正文从第 {same} 字节起不是生成器的编码；{regenerate}"
            );
            let baked: Vec<String> = snap
                .cards
                .iter()
                .filter_map(|c| {
                    let facts: Vec<&str> = c
                        .mechanics
                        .iter()
                        .flatten()
                        .map(String::as_str)
                        .filter(|&m| supplement_only(m))
                        .collect();
                    (!facts.is_empty()).then(|| format!("{} {}", c.id, facts.join("+")))
                })
                .collect();
            assert!(
                baked.is_empty(),
                "{locale}：{} 张牌的 mechanics 烤进了只由补充表提供的事实（如 {}）；{regenerate}",
                baked.len(),
                baked[..baked.len().min(5)].join("、")
            );
        }
    }
}
