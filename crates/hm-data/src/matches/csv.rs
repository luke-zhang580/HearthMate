//! 战绩 CSV 导出（TS：`archive/electron-ts:src/main/stats.ts` 的 `CSV_HEADERS` / `csvEscape` /
//! `matchesToCsv` / `formatLocalIso`）。
//!
//! # 字节级格式
//!
//! ```text
//! EF BB BF                      UTF-8 BOM（Excel 认它才不把中文当乱码）
//! time,gameType,…,note\n        表头（18 列，顺序见 CSV_HEADERS）
//! 2026-01-15T12:00:00+00:00,…\n 每条一行，行尾 \n（不是 \r\n）
//! ```
//!
//! 两处刻意的行为：
//!
//! - **时间是本地 ISO 8601 带偏移**（`formatLocalIso`），与按月分组的本地日历口径一致；
//! - **公式注入防护**：以 `= + - @`（含前置空白 / 控制符）开头的字段前加一个单引号，
//!   强制电子表格按文本解释，然后整体加引号。
//!
//! 是否含归档由调用方决定（规格 D4）：`MatchStore::export_snapshot(include_archived)`。

use hm_core::types::MatchRecord;

use crate::clock::{civil_from_ms, LocalTz};

/// CSV 列头（TS `CSV_HEADERS`），顺序即列序。
pub const CSV_HEADERS: [&str; 18] = [
    "time",
    "gameType",
    "formatType",
    "myClass",
    "oppClass",
    "oppName",
    "result",
    "turns",
    "durationSec",
    "deckName",
    "deckCode",
    "coinPlay",
    // 战棋名次 / MMR、构筑段位与用户笔记：此前只存不导，导出件里整段缺失
    "bgPlace",
    "bgRating",
    "rankLeague",
    "rankStars",
    "rankLegend",
    "note",
];

/// 本地时区 ISO 8601（带偏移），与按月分组的本地日历口径一致（TS `formatLocalIso`，规格 D-33）。
#[must_use]
pub fn format_local_iso(ts: i64, tz: LocalTz) -> String {
    let offset = tz.offset_minutes(ts);
    let c = civil_from_ms(ts, offset);
    let sign = if offset >= 0 { '+' } else { '-' };
    let abs = offset.abs();
    format!(
        "{}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        c.year,
        c.month,
        c.day,
        c.hour,
        c.minute,
        c.second,
        abs / 60,
        abs % 60
    )
}

/// 字段是否会被电子表格当公式（TS `/^[\u0000- ]*[=+\-@]/`）。
fn looks_like_formula(v: &str) -> bool {
    let rest = v.trim_start_matches(|c: char| (c as u32) <= 0x20);
    matches!(rest.chars().next(), Some('=' | '+' | '-' | '@'))
}

/// CSV 字段转义（TS `csvEscape`）。
#[must_use]
pub fn csv_escape(v: &str) -> String {
    let formula = looks_like_formula(v);
    let safe = if formula {
        format!("'{v}")
    } else {
        v.to_string()
    };
    if formula || safe.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

fn num_cell(v: Option<i64>) -> String {
    v.map_or_else(String::new, |n| n.to_string())
}

/// CSV 的列与 [`super::filter::matches_filter`] 用到的字段；身份键须由调用方在投影前计算。
/// 仅作导出中间值，不回写存储，也不能据此重新计算旧记录的身份。
pub(super) fn project_csv_record(record: MatchRecord) -> MatchRecord {
    MatchRecord {
        ts: record.ts,
        game_type: record.game_type,
        format_type: record.format_type,
        my_class: record.my_class,
        opp_class: record.opp_class,
        opp_name: record.opp_name,
        result: record.result,
        turns: record.turns,
        duration_sec: record.duration_sec,
        deck_name: record.deck_name,
        deck_code: record.deck_code,
        coin_play: record.coin_play,
        bg_place: record.bg_place,
        bg_rating: record.bg_rating,
        rank: record.rank,
        note: record.note,
        ..MatchRecord::default()
    }
}

/// 将战绩导出为 UTF-8 CSV（带 BOM），便于 Excel 打开（TS `matchesToCsv`）。
#[must_use]
pub fn matches_to_csv(records: &[MatchRecord], tz: LocalTz) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(records.len() + 1);
    lines.push(CSV_HEADERS.join(","));
    for m in records {
        let row = [
            format_local_iso(m.ts, tz),
            m.game_type.clone().unwrap_or_default(),
            m.format_type.clone().unwrap_or_default(),
            m.my_class.clone().unwrap_or_default(),
            m.opp_class.clone().unwrap_or_default(),
            m.opp_name.clone().unwrap_or_default(),
            m.result.clone(),
            m.turns.to_string(),
            m.duration_sec.to_string(),
            m.deck_name.clone().unwrap_or_default(),
            m.deck_code.clone().unwrap_or_default(),
            m.coin_play
                .map(|c| match c {
                    hm_core::types::CoinPlay::Coin => "coin",
                    hm_core::types::CoinPlay::Play => "play",
                })
                .unwrap_or_default()
                .to_string(),
            num_cell(m.bg_place),
            num_cell(m.bg_rating),
            num_cell(m.rank.as_ref().and_then(|r| r.league)),
            num_cell(m.rank.as_ref().and_then(|r| r.stars)),
            num_cell(m.rank.as_ref().and_then(|r| r.legend)),
            m.note.clone().unwrap_or_default(),
        ];
        lines.push(
            row.iter()
                .map(|c| csv_escape(c))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    format!("\u{feff}{}\n", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::RankMedal;

    #[test]
    fn local_iso_carries_offset() {
        let ts = 1_768_478_400_000; // 2026-01-15T12:00:00Z
        assert_eq!(
            format_local_iso(ts, LocalTz::Fixed(0)),
            "2026-01-15T12:00:00+00:00"
        );
        assert_eq!(
            format_local_iso(ts, LocalTz::Fixed(480)),
            "2026-01-15T20:00:00+08:00"
        );
        assert_eq!(
            format_local_iso(ts, LocalTz::Fixed(-330)),
            "2026-01-15T06:30:00-05:30"
        );
    }

    #[test]
    fn formula_prefixes_are_neutralized() {
        assert_eq!(csv_escape("=1+1"), "\"'=1+1\"");
        assert_eq!(csv_escape("  @cmd"), "\"'  @cmd\"");
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    #[test]
    fn csv_has_bom_header_and_all_columns() {
        let rec = MatchRecord {
            ts: 1_768_478_400_000,
            result: "WON".to_string(),
            turns: 8,
            duration_sec: 300,
            note: Some("好局".to_string()),
            rank: Some(RankMedal {
                league: Some(5),
                stars: Some(2),
                legend: None,
                star_scale: None,
            }),
            ..MatchRecord::default()
        };
        let csv = matches_to_csv(&[rec], LocalTz::Fixed(0));
        assert!(csv.starts_with('\u{feff}'));
        let lines: Vec<&str> = csv.trim_end_matches('\n').split('\n').collect();
        assert_eq!(
            lines[0].trim_start_matches('\u{feff}'),
            CSV_HEADERS.join(",")
        );
        assert_eq!(lines[1].split(',').count(), CSV_HEADERS.len());
        assert!(lines[1].ends_with(",好局"));
        assert!(csv.ends_with('\n'));
    }
}
