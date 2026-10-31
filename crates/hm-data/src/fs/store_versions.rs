//! 旁路格式版本文件 `store-versions.json`（D-2 / AR-17）：持久化存储的「带版本的向前迁移」。
//!
//! # 为什么是旁路文件
//!
//! 战绩 / 竞技场 / 卡组库的正文与已归档的 Electron 版逐字节兼容（R2），而且 `matches.json`、
//! `decks.json` 是**裸数组**——没有地方塞版本号，硬塞就是新格式、旧构建读不懂。ROADMAP §6
//! 「持久化变更采用带版本的向前迁移，旧数据先备份」因此一直无从落实。D-2 定下的做法是把版本
//! 记在 userData 里另一份小文件上：
//!
//! ```json
//! {
//!   "matches": 1,
//!   "arena": 1,
//!   "decklib": 1
//! }
//! ```
//!
//! # 口径
//!
//! - **缺文件 / 缺键 = v1**：v1 就是当前与历史的格式，老用户升级零迁移（R2）；值不是 ≥1 的
//!   整数时同样按 v1 处理（版本文件只描述格式，正文才是权威）。
//! - **记录版本低于当前**：逐步向前迁移。每一步之前把该存储的全部文件**复制**成
//!   `<文件>.pre-v<目标版本>-<epoch 毫秒>`（「旧数据先备份」），步骤成功才前进；任一步失败即停——
//!   版本记到最后一个成功的步，下次启动从那里续。迁移步骤因此必须能识别已迁过的正文（幂等），
//!   版本文件损坏时会按 v1 重跑。
//! - **记录版本高于当前**（更新的构建写过、又回退到本构建）：不迁移、不降版本号，照常按本构建的
//!   格式读（各存储对未知字段本就宽容），结论里标 [`StoreVersionStatus::Future`]。
//! - **不认识的键**（更新的构建新增的存储）原样保留。
//! - **读失败**（文件在但读不动）：本次不迁移、不写版本文件，照旧启动；**损坏**：改名成
//!   `.corrupt-<ts>` 后按「全部 v1」处理并重写。
//!
//! 调用时机：启动时换入待恢复的备份（[`super::restore::apply_pending_restore`]）之后、任何存储
//! 打开之前（`hm-app::app::boot`）。备份包带着这份文件（[`super::backup::BACKUP_USER_DATA_FILES`]）；
//! 恢复一份**不带**它的旧备份时，换入会把现存的版本文件一并挪走（`restore::displaced_for`），
//! 恢复出来的正文按 v1 对待——不然旧正文会顶着新版本号被跳过迁移。
//!
//! 截至 2026-09-23 三个存储都还是 v1、没有任何迁移步骤；框架与「缺文件即 v1」的兼容口径先落地，
//! 第一次改持久化形状时在 [`VERSIONED_STORES`] 里把 `current` 加一并追加一步即可。

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::atomic::{write_json_atomic, AtomicWriteOptions};
use super::safe_json::{copy_exclusive, read_json_object_safe};
use crate::clock::Clock;

/// 版本文件名（相对 userData）。
pub const STORE_VERSIONS_FILE: &str = "store-versions.json";

/// 缺文件 / 缺键时的版本：历史格式即 v1。
pub const LEGACY_STORE_VERSION: u32 = 1;

/// 一步迁移：把该存储的正文从 `v(n)` 改写成 `v(n+1)`（参数是 userData 目录）。
///
/// 失败返回原因；迁移框架据此停在上一个版本。
pub type MigrationStep = fn(&Path) -> Result<(), String>;

/// 一个带版本的存储。
#[derive(Debug, Clone, Copy)]
pub struct StoreSpec {
    /// 版本文件里的键。
    pub key: &'static str,
    /// 该存储在 userData 里的全部文件（迁移前逐个复制备份；缺文件跳过）。
    pub files: &'static [&'static str],
    /// 本构建读写的版本。
    pub current: u32,
    /// `steps[i]` 把 `v(i+1)` 迁到 `v(i+2)`；长度应为 `current - 1`，缺步按失败处理。
    pub steps: &'static [MigrationStep],
}

/// 本构建管理的存储（AR-17：战绩 / 竞技场 / 卡组库）。
///
/// 品质档案 `quality.json` 正文自带 `version` 字段，设置 `settings.json` 自带 `settingsVersion`，
/// 都不走这里。
pub const VERSIONED_STORES: &[StoreSpec] = &[
    StoreSpec {
        key: "matches",
        files: &[
            "matches.json",
            "matches.json.wal",
            "matches.archive.jsonl",
            "pending-matches.json",
        ],
        current: 1,
        steps: &[],
    },
    StoreSpec {
        key: "arena",
        files: &["arena.json"],
        current: 1,
        steps: &[],
    },
    StoreSpec {
        key: "decklib",
        files: &["decks.json", "decks.json.wal"],
        current: 1,
        steps: &[],
    },
];

/// 单个存储的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreVersionStatus {
    /// 已是本构建的版本（含「缺文件即 v1」）。
    Current {
        /// 当前版本。
        version: u32,
    },
    /// 已向前迁移。
    Migrated {
        /// 迁移前的版本。
        from: u32,
        /// 迁移后的版本（= 本构建的版本）。
        to: u32,
        /// 迁移前复制出的备份文件。
        backups: Vec<PathBuf>,
    },
    /// 记录版本高于本构建：不迁移、不降版本号。
    Future {
        /// 版本文件里记的版本。
        recorded: u32,
        /// 本构建读写的版本。
        supported: u32,
    },
    /// 迁移中途失败：版本停在 `reached`，下次启动从那里续。
    Failed {
        /// 迁移前的版本。
        from: u32,
        /// 最后一个成功的版本。
        reached: u32,
        /// 失败原因。
        error: String,
    },
}

impl StoreVersionStatus {
    /// 这一轮之后版本文件里该记的版本。
    #[must_use]
    pub fn recorded(&self) -> u32 {
        match self {
            Self::Current { version } => *version,
            Self::Migrated { to, .. } => *to,
            Self::Future { recorded, .. } => *recorded,
            Self::Failed { reached, .. } => *reached,
        }
    }
}

/// [`migrate_user_data`] 的结论。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoreVersionReport {
    /// 逐存储的结论（顺序同 [`VERSIONED_STORES`]）。
    pub stores: Vec<(&'static str, StoreVersionStatus)>,
    /// 版本文件读不动：本次什么都没做（不迁移、不写）。
    pub read_error: Option<String>,
    /// 版本文件损坏，已改名备份到这里，本次按「全部 v1」处理。
    pub corrupt_backup: Option<PathBuf>,
    /// 本次重写了版本文件。
    pub written: bool,
    /// 重写版本文件失败（迁移结果不受影响，下次启动会按旧版本再核对一次）。
    pub write_error: Option<String>,
}

/// 版本文件里某个存储记的版本；缺键 / 非法值按 [`LEGACY_STORE_VERSION`]。
#[must_use]
pub fn recorded_version(map: &Map<String, Value>, key: &str) -> u32 {
    map.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v >= LEGACY_STORE_VERSION)
        .unwrap_or(LEGACY_STORE_VERSION)
}

/// 启动时核对并迁移本构建管理的全部存储（[`VERSIONED_STORES`]）。
#[must_use]
pub fn migrate_user_data(user_data: &Path, clock: &Clock) -> StoreVersionReport {
    migrate_with(user_data, VERSIONED_STORES, clock)
}

/// [`migrate_user_data`] 的可注入版本（测试用自定义的存储表与迁移步骤）。
#[must_use]
pub fn migrate_with(user_data: &Path, specs: &[StoreSpec], clock: &Clock) -> StoreVersionReport {
    let file = user_data.join(STORE_VERSIONS_FILE);
    let existed = file.exists();
    let read = read_json_object_safe(&file, clock);
    let mut report = StoreVersionReport::default();
    if let Some(e) = read.read_error {
        report.read_error = Some(e.to_string());
        return report;
    }
    if let Some(info) = read.corrupt {
        match info.backup {
            Some(backup) => report.corrupt_backup = Some(backup),
            None => {
                report.read_error = Some(format!("{STORE_VERSIONS_FILE} 损坏且留不下备份"));
                return report;
            }
        }
    }
    let original = read.value;
    let mut map = original.clone();
    for spec in specs {
        let recorded = recorded_version(&map, spec.key);
        let status = if recorded > spec.current {
            StoreVersionStatus::Future {
                recorded,
                supported: spec.current,
            }
        } else if recorded == spec.current {
            StoreVersionStatus::Current { version: recorded }
        } else {
            migrate_store(user_data, spec, recorded, clock)
        };
        map.insert(spec.key.to_string(), Value::from(status.recorded()));
        report.stores.push((spec.key, status));
    }
    if !existed || map != original {
        match write_json_atomic(
            &file,
            &Value::Object(map),
            Some(2),
            AtomicWriteOptions::durable(),
        ) {
            Ok(()) => report.written = true,
            Err(e) => report.write_error = Some(e.to_string()),
        }
    }
    report
}

/// 把一个存储从 `from` 逐步迁到 `spec.current`；每步之前先备份。
fn migrate_store(
    user_data: &Path,
    spec: &StoreSpec,
    from: u32,
    clock: &Clock,
) -> StoreVersionStatus {
    let mut version = from;
    let mut backups = Vec::new();
    while version < spec.current {
        let target = version + 1;
        let step = usize::try_from(version - LEGACY_STORE_VERSION)
            .ok()
            .and_then(|i| spec.steps.get(i).copied());
        let Some(step) = step else {
            return StoreVersionStatus::Failed {
                from,
                reached: version,
                error: format!("{} 缺少 v{version} → v{target} 的迁移步骤", spec.key),
            };
        };
        match backup_store_files(user_data, spec.files, target, clock) {
            Ok(mut made) => backups.append(&mut made),
            Err(error) => {
                return StoreVersionStatus::Failed {
                    from,
                    reached: version,
                    error,
                }
            }
        }
        if let Err(error) = step(user_data) {
            return StoreVersionStatus::Failed {
                from,
                reached: version,
                error,
            };
        }
        version = target;
    }
    StoreVersionStatus::Migrated {
        from,
        to: version,
        backups,
    }
}

/// 迁移到 `target` 之前复制备份：`<文件>.pre-v<target>-<epoch 毫秒>`；缺文件跳过。
fn backup_store_files(
    user_data: &Path,
    files: &[&str],
    target: u32,
    clock: &Clock,
) -> Result<Vec<PathBuf>, String> {
    let ts = clock.now_ms();
    let mut out = Vec::new();
    for name in files {
        let src = user_data.join(name);
        if !src.is_file() {
            continue;
        }
        let dest = user_data.join(format!("{name}.pre-v{target}-{ts}"));
        copy_exclusive(&src, &dest).map_err(|e| format!("迁移前备份 {name} 失败：{e}"))?;
        out.push(dest);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_758_600_000_000;

    fn clock() -> Clock {
        Clock::Fixed(NOW)
    }

    fn read_versions(ud: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(ud.join(STORE_VERSIONS_FILE)).expect("读"))
            .expect("json")
    }

    /// R2：老用户的 userData 没有版本文件——三个存储一律 v1、正文一个字节不动，并补写版本文件。
    #[test]
    fn missing_file_means_every_store_is_legacy_v1() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        fs::write(ud.join("matches.json"), "[\n {\"ts\": 1}\n]").expect("写");
        fs::write(ud.join("decks.json"), "[]").expect("写");
        let report = migrate_user_data(ud, &clock());
        assert!(report.read_error.is_none() && report.write_error.is_none());
        assert_eq!(
            report.stores,
            vec![
                ("matches", StoreVersionStatus::Current { version: 1 }),
                ("arena", StoreVersionStatus::Current { version: 1 }),
                ("decklib", StoreVersionStatus::Current { version: 1 }),
            ]
        );
        assert!(report.written, "缺文件要补写");
        assert_eq!(
            read_versions(ud),
            json!({ "matches": 1, "arena": 1, "decklib": 1 })
        );
        assert_eq!(
            fs::read_to_string(ud.join("matches.json")).expect("读"),
            "[\n {\"ts\": 1}\n]",
            "v1 不迁移，正文不动"
        );
        // 第二次启动：内容没变就不重写
        let again = migrate_user_data(ud, &clock());
        assert!(!again.written);
    }

    /// 更新的构建写过更高的版本、又回退到本构建：不迁移、不降版本号；不认识的键原样保留。
    #[test]
    fn future_versions_and_unknown_keys_are_kept() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        fs::write(
            ud.join(STORE_VERSIONS_FILE),
            json!({ "matches": 3, "arena": 1, "brandNewStore": 7 }).to_string(),
        )
        .expect("写");
        let report = migrate_user_data(ud, &clock());
        assert_eq!(
            report.stores[0],
            (
                "matches",
                StoreVersionStatus::Future {
                    recorded: 3,
                    supported: 1
                }
            )
        );
        let v = read_versions(ud);
        assert_eq!(v["matches"], json!(3), "不降版本号");
        assert_eq!(v["brandNewStore"], json!(7), "不认识的键原样保留");
        assert_eq!(v["decklib"], json!(1), "缺键补 v1");
    }

    /// 损坏的版本文件：改名备份，按「全部 v1」重写；非法值同样按 v1。
    #[test]
    fn corrupt_file_is_backed_up_and_treated_as_legacy() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        fs::write(ud.join(STORE_VERSIONS_FILE), "{not json").expect("写坏");
        let report = migrate_user_data(ud, &clock());
        let backup = report.corrupt_backup.clone().expect("应已备份");
        assert_eq!(
            fs::read_to_string(&backup).expect("读备份"),
            "{not json",
            "原文件留底"
        );
        assert!(report.written);
        assert_eq!(read_versions(ud)["arena"], json!(1));

        let mut map = Map::new();
        map.insert("matches".into(), json!("2"));
        map.insert("arena".into(), json!(0));
        map.insert("decklib".into(), json!(1.5));
        for key in ["matches", "arena", "decklib", "missing"] {
            assert_eq!(recorded_version(&map, key), LEGACY_STORE_VERSION, "{key}");
        }
    }

    fn step_v1_to_v2(ud: &Path) -> Result<(), String> {
        let text = fs::read_to_string(ud.join("toy.json")).map_err(|e| e.to_string())?;
        fs::write(ud.join("toy.json"), format!("v2:{text}")).map_err(|e| e.to_string())
    }

    fn step_v2_to_v3(ud: &Path) -> Result<(), String> {
        let text = fs::read_to_string(ud.join("toy.json")).map_err(|e| e.to_string())?;
        fs::write(ud.join("toy.json"), format!("v3:{text}")).map_err(|e| e.to_string())
    }

    fn step_fails(_ud: &Path) -> Result<(), String> {
        Err("故意失败".to_string())
    }

    const TOY_STEPS: &[MigrationStep] = &[step_v1_to_v2, step_v2_to_v3];

    /// ROADMAP §6：按版本逐步向前迁移，每一步之前先备份，全部成功才把版本写回。
    #[test]
    fn forward_migration_runs_each_step_after_a_backup() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        fs::write(ud.join("toy.json"), "old").expect("写");
        let specs = [StoreSpec {
            key: "toy",
            files: &["toy.json", "toy.json.wal"],
            current: 3,
            steps: TOY_STEPS,
        }];
        let report = migrate_with(ud, &specs, &clock());
        let (key, status) = &report.stores[0];
        assert_eq!(*key, "toy");
        let StoreVersionStatus::Migrated { from, to, backups } = status else {
            panic!("应已迁移：{status:?}");
        };
        assert_eq!((*from, *to), (1, 3));
        assert_eq!(
            backups,
            &vec![
                ud.join(format!("toy.json.pre-v2-{NOW}")),
                ud.join(format!("toy.json.pre-v3-{NOW}")),
            ],
            "每步一份备份；缺的 WAL 跳过"
        );
        assert_eq!(fs::read_to_string(&backups[0]).expect("读"), "old");
        assert_eq!(fs::read_to_string(&backups[1]).expect("读"), "v2:old");
        assert_eq!(
            fs::read_to_string(ud.join("toy.json")).expect("读"),
            "v3:v2:old"
        );
        assert_eq!(read_versions(ud)["toy"], json!(3));
        // 再启动：已是当前版本，什么都不做
        let again = migrate_with(ud, &specs, &clock());
        assert_eq!(
            again.stores[0].1,
            StoreVersionStatus::Current { version: 3 }
        );
    }

    /// 迁移中途失败：版本停在最后一个成功的步，下次启动从那里续；缺步同样按失败处理。
    #[test]
    fn failed_step_stops_at_the_last_good_version() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        fs::write(ud.join("toy.json"), "old").expect("写");
        const HALF: &[MigrationStep] = &[step_v1_to_v2, step_fails];
        let specs = [StoreSpec {
            key: "toy",
            files: &["toy.json"],
            current: 3,
            steps: HALF,
        }];
        let report = migrate_with(ud, &specs, &clock());
        assert!(matches!(
            &report.stores[0].1,
            StoreVersionStatus::Failed { from: 1, reached: 2, error } if error == "故意失败"
        ));
        assert_eq!(read_versions(ud)["toy"], json!(2), "记到最后一个成功的步");
        assert_eq!(
            fs::read_to_string(ud.join("toy.json")).expect("读"),
            "v2:old"
        );

        let missing = [StoreSpec {
            key: "toy",
            files: &["toy.json"],
            current: 4,
            steps: TOY_STEPS,
        }];
        let report = migrate_with(ud, &missing, &Clock::Fixed(NOW + 1));
        assert!(matches!(
            &report.stores[0].1,
            StoreVersionStatus::Failed {
                from: 2,
                reached: 3,
                ..
            }
        ));
        assert_eq!(read_versions(ud)["toy"], json!(3));
    }

    /// 读不动（这里用同名目录模拟）：不迁移、不写，照旧启动。
    #[test]
    fn unreadable_file_changes_nothing() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        fs::create_dir_all(ud.join(STORE_VERSIONS_FILE)).expect("占位目录");
        let report = migrate_user_data(ud, &clock());
        assert!(report.read_error.is_some());
        assert!(report.stores.is_empty() && !report.written);
        assert!(ud.join(STORE_VERSIONS_FILE).is_dir(), "原样不动");
    }
}
