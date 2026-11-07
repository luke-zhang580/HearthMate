//! 从 Firestone 四份 `assemble-card-pools*.json` 生成随包快照 `data/assemble-pools.json.gz`。
//!
//! 用法：`cargo xtask-gen build-assemble-pools --online`（联网拉四份）；离线给
//! `--constructed/--arena/--brawl/--all <file>`（没给文件、又没 `--online` 的那份按用法错误退出）；
//! `--out` 改输出路径。裸调只给用法，不出网。

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::write::GzEncoder;
use flate2::Compression;
use hm_data::cards::assemble_pools::{
    is_valid_payload, ASSEMBLE_CARD_IDS, POOL_FILES, SNAPSHOT_FILE,
};
use serde_json::{json, Map, Value};

use crate::jscompat::node;

const USAGE: &str = "用法：cargo xtask-gen build-assemble-pools --online | [--constructed|--arena|--brawl|--all <file>] [--out <file.gz>]";

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let online = args.iter().any(|a| a == "--online");
    let has_file = |mode: &str| node::arg(args, &format!("--{mode}")).is_some();
    let usage_only = args.iter().any(|a| matches!(a.as_str(), "-h" | "--help"))
        || (!online && !POOL_FILES.iter().all(|(mode, _)| has_file(mode)));
    if usage_only {
        eprintln!("{USAGE}");
        return Ok(ExitCode::from(2));
    }
    let root = node::repo_root()?;
    let out = node::arg(args, "--out")
        .map_or_else(|| root.join("data").join(SNAPSHOT_FILE), PathBuf::from);
    let fetched_at = now_iso_utc();
    let mut modes = Map::new();
    for &(mode, url) in POOL_FILES {
        let flag = format!("--{mode}");
        let (bytes, last_modified) = match node::arg(args, &flag) {
            Some(path) => (fs::read(&path)?, None),
            None => fetch_with_headers(url)?,
        };
        let raw: Value = serde_json::from_slice(&bytes)?;
        if !is_valid_payload(&raw) {
            return Err(format!("{mode} 没有 13 张拼装牌里的任何一张").into());
        }
        modes.insert(
            mode.to_string(),
            mode_entry(url, &fetched_at, last_modified, &bytes, &raw)?,
        );
    }
    let doc = json!({ "version": 1, "modes": modes });
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(serde_json::to_string(&doc)?.as_bytes())?;
    fs::write(&out, gz.finish()?)?;
    println!(
        "已写入 {}：{} 张拼装牌 × 4 份",
        out.display(),
        ASSEMBLE_CARD_IDS.len()
    );
    Ok(ExitCode::SUCCESS)
}

fn mode_entry(
    url: &str,
    fetched_at: &str,
    last_modified: Option<String>,
    bytes: &[u8],
    raw: &Value,
) -> crate::Result<Value> {
    let cards = raw
        .get("cards")
        .and_then(Value::as_object)
        .ok_or("缺少 cards")?;
    let mut kept = Map::new();
    for id in ASSEMBLE_CARD_IDS {
        if let Some(entry) = cards.get(*id) {
            kept.insert((*id).to_string(), entry.clone());
        }
    }
    if kept.is_empty() {
        return Err("过滤后没有拼装牌".into());
    }
    let mut body = Map::new();
    body.insert("url".into(), json!(url));
    body.insert("fetchedAt".into(), json!(fetched_at));
    if let Some(modified) = last_modified {
        body.insert("lastModified".into(), json!(modified));
    }
    body.insert("bytes".into(), json!(bytes.len()));
    body.insert("sha256".into(), json!(node::sha256_hex(bytes)));
    for key in [
        "constructedBuildNumber",
        "arenaBuildNumber",
        "countedThrough",
    ] {
        if let Some(value) = raw.get(key) {
            body.insert(key.into(), value.clone());
        }
    }
    body.insert("cards".into(), Value::Object(kept));
    Ok(Value::Object(body))
}

fn fetch_with_headers(url: &str) -> crate::Result<(Vec<u8>, Option<String>)> {
    let dir = std::env::temp_dir();
    let tag = std::process::id();
    let hdr = dir.join(format!("hm-assemble-h-{tag}"));
    let body = dir.join(format!("hm-assemble-b-{tag}"));
    let hdr_s = hdr.to_string_lossy().into_owned();
    let body_s = body.to_string_lossy().into_owned();
    let status = Command::new("curl")
        .args(["-sSfL", "-D", &hdr_s, "-o", &body_s, url])
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("调用 curl 取 {url} 失败：{e}"))?;
    let headers = fs::read_to_string(&hdr).unwrap_or_default();
    let bytes = fs::read(&body);
    let _ = fs::remove_file(&hdr);
    let _ = fs::remove_file(&body);
    if !status.success() {
        return Err(format!("curl 取 {url} 失败（{status}）").into());
    }
    Ok((bytes?, last_modified(&headers)))
}

fn last_modified(headers: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("last-modified")
            .then(|| value.trim().to_string())
            .filter(|s| !s.is_empty())
    })
}

fn now_iso_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}
