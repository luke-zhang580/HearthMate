use super::super::backup::{backup_manifest_json, discover_backup_dirs, BackupManifestEntry};
use super::super::backup_verify::BACKUP_MANIFEST_FILE;
use super::*;
use hm_core::err_kind::ErrKind;

/// 生产同款的逐行判定器（`restore_checks` 组装，见 [`BodyCheckers`]）。
fn checkers() -> BodyCheckers {
    crate::restore_checks::body_checkers()
}

/// 既有换入/回滚场景走完整生产准备与确认两步。
fn stage_restore(
    names: &[&str],
    backup: &Path,
    user_data: &Path,
    checkers: &BodyCheckers,
) -> Result<Vec<String>, FsError> {
    prepare_restore(names, backup, user_data, checkers)?
        .map_or(Ok(Vec::new()), super::stage_restore)
}

fn write(dir: &Path, name: &str, text: &str) {
    fs::create_dir_all(dir).expect("mkdir");
    fs::write(dir.join(name), text).expect("write");
}

fn read(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(name)).ok()
}

const NAMES: [&str; 4] = [
    "matches.json",
    "matches.json.wal",
    "decks.json",
    "settings.json",
];

/// 给手工拼的备份目录写一份与现有内容配套的清单（`publish_backup` 同形：`files` + 逐文件 `entries`）。
fn seal(bk: &Path) {
    let files: Vec<(String, Vec<u8>)> = snapshot(bk)
        .into_iter()
        .filter(|(name, _)| name != BACKUP_MANIFEST_FILE)
        .collect();
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    let entries: Vec<BackupManifestEntry> = files
        .iter()
        .map(|(name, bytes)| BackupManifestEntry {
            name: name.clone(),
            bytes: bytes.len() as u64,
            sha256: hm_core::util::sha256_hex(bytes),
        })
        .collect();
    let text = backup_manifest_json("9.9.9", "2026-10-11T00:00:00.000Z", &names, &entries, &[])
        .expect("清单");
    write(bk, BACKUP_MANIFEST_FILE, &text);
}

/// 当前数据：战绩快照 + WAL + 设置；备份：战绩快照（无 WAL）+ 卡组库，带配套清单。
fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let bk = root.path().join("backup");
    write(&ud, "matches.json", "old-matches");
    write(&ud, "matches.json.wal", "old-wal");
    write(&ud, "settings.json", "old-settings");
    write(&bk, "matches.json", r#"["new-matches"]"#);
    write(&bk, "decks.json", r#"["new-decks"]"#);
    seal(&bk);
    (root, ud, bk)
}

/// 换入了战绩就删重判记录（换回来的记录下次启动按现行口径重判）；没动战绩的恢复留着它。
#[test]
fn applying_restored_matches_clears_the_rejudge_marker() {
    let (root, ud, bk) = fixture();
    write(&ud, ARCHETYPE_REJUDGE_MARKER_FILE, "{}");
    let only_settings = root.path().join("settings-only");
    write(&only_settings, "settings.json", "{}");
    seal(&only_settings);
    stage_restore(&NAMES, &only_settings, &ud, &checkers()).expect("暂存");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert!(
        ud.join(ARCHETYPE_REJUDGE_MARKER_FILE).is_file(),
        "没换战绩：不重判"
    );

    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    assert!(
        ud.join(ARCHETYPE_REJUDGE_MARKER_FILE).is_file(),
        "暂存不动它"
    );
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert!(!ud.join(ARCHETYPE_REJUDGE_MARKER_FILE).exists());
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
}

/// 暂存阶段一个字节都不动 userData（运行中的 store 回写不会盖掉恢复结果）。
#[test]
fn staging_leaves_user_data_untouched() {
    let (_root, ud, bk) = fixture();
    let prepared = prepare_restore(&NAMES, &bk, &ud, &checkers())
        .expect("校验")
        .expect("有内容");
    assert!(!ud.join(RESTORE_MARKER_FILE).exists(), "预览不排期");
    assert_eq!(
        apply_pending_restore(&ud).expect("预览时重启"),
        RestoreOutcome::Nothing
    );
    let preview = prepared.preview();
    assert_eq!(preview.displaced, ["matches.json.wal"]);
    assert!(preview.entries[0].replaces_current);
    assert!(!preview.entries[1].replaces_current);
    // 预览后源包被删除/修改，确认仍使用准备时核验过的副本。
    write(&bk, "matches.json", "{changed source");
    fs::remove_file(bk.join("decks.json")).expect("移走来源");
    let staged = super::stage_restore(prepared).expect("确认");
    assert_eq!(staged, vec!["matches.json", "decks.json"]);
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
    assert_eq!(read(&ud, "matches.json.wal").as_deref(), Some("old-wal"));
    assert!(read(&ud, "decks.json").is_none());
    assert!(ud.join(RESTORE_MARKER_FILE).is_file(), "要留标记");
    assert_eq!(
        read(&ud.join(RESTORE_STAGING_DIR), "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    let marker = fs::read(ud.join(RESTORE_MARKER_FILE)).expect("已排期标记");
    write(&bk, "matches.json", "[]");
    seal(&bk);
    let prepared = prepare_restore(&NAMES, &bk, &ud, &checkers())
        .expect("新预览")
        .expect("有内容");
    assert!(prepared.preview().replaces_scheduled_restore);
    prepared.cancel().expect("取消新预览");
    assert_eq!(
        fs::read(ud.join(RESTORE_MARKER_FILE)).expect("旧标记仍在"),
        marker
    );
    assert_eq!(
        read(&ud.join(RESTORE_STAGING_DIR), "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    write(&bk, "matches.json", "{broken");
    assert!(prepare_restore(&NAMES, &bk, &ud, &checkers()).is_err());
    assert_eq!(
        fs::read(ud.join(RESTORE_MARKER_FILE)).expect("预览失败也保留旧标记"),
        marker
    );
    assert!(!ud.join(RESTORE_PREVIEW_DIR).exists());
    // 替换已确认计划时，准备新槽或提交 marker 失败都保留旧 marker 与旧副本。
    write(&bk, "matches.json", "[]");
    fs::write(ud.join(RESTORE_STAGING_NEXT_DIR), "blocked").expect("占住新槽");
    let prepared = prepare_restore(&NAMES, &bk, &ud, &checkers())
        .expect("预览")
        .expect("有内容");
    assert!(super::stage_restore(prepared).is_err());
    assert_eq!(
        fs::read(ud.join(RESTORE_MARKER_FILE)).expect("旧计划"),
        marker
    );
    fs::remove_file(ud.join(RESTORE_STAGING_NEXT_DIR)).expect("解除占用");
    let prepared = prepare_restore(&NAMES, &bk, &ud, &checkers())
        .expect("预览")
        .expect("有内容");
    assert!(stage_restore_with(prepared, |root, _| Err(FsError::io(
        "write",
        &marker_path(root),
        std::io::Error::new(std::io::ErrorKind::PermissionDenied, "marker write failed")
    )))
    .is_err());
    assert_eq!(
        fs::read(ud.join(RESTORE_MARKER_FILE)).expect("提交失败仍保留旧计划"),
        marker
    );
    assert_eq!(
        read(&ud.join(RESTORE_STAGING_DIR), "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    let prepared = prepare_restore(&NAMES, &bk, &ud, &checkers())
        .expect("预览")
        .expect("有内容");
    super::stage_restore(prepared).expect("原子替换计划");
    assert!(
        !ud.join(RESTORE_STAGING_DIR).exists(),
        "新 marker 提交后才清旧槽"
    );
    assert!(matches!(
        apply_pending_restore(&ud).expect("新槽换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("[]"));
}

/// 没有清单的目录（空目录也一样）不是备份包，走校验失败；空 userData 发布的备份（`files` / `entries`
/// 都是空数组）照常通过校验，只是没有可恢复的内容：不留标记、不留暂存。
#[test]
fn empty_backup_stages_nothing() {
    let (root, ud, _bk) = fixture();
    let empty = root.path().join("empty");
    fs::create_dir_all(&empty).expect("mkdir");
    assert!(matches!(
        stage_restore(&NAMES, &empty, &ud, &checkers()),
        Err(FsError::BackupInvalid(BackupDefect::Manifest { .. }))
    ));
    let blank = root.path().join("blank");
    fs::create_dir_all(&blank).expect("mkdir");
    let (pkg, copied) = publish_backup(
        &backups_dir(&blank),
        &blank,
        "9.9.9",
        "2026-10-11T00:00:00.000Z",
        1,
        "",
        &[],
        |staging| backup_copy_user_data_files(&NAMES, &blank, staging),
    )
    .expect("空 userData 的备份");
    assert!(copied.is_empty());
    assert!(stage_restore(&NAMES, &pkg, &ud, &checkers())
        .expect("暂存")
        .is_empty());
    assert!(!ud.join(RESTORE_MARKER_FILE).exists());
    assert!(!ud.join(RESTORE_STAGING_DIR).exists());
}

/// 下次启动换入：新文件就位、旧 WAL 挪走、原文件发布成 `-pre-restore` 备份包，
/// 标记与暂存清掉。
#[test]
fn apply_swaps_in_and_keeps_previous() {
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    let out = apply_pending_restore(&ud).expect("换入");
    let RestoreOutcome::Applied {
        files,
        displaced,
        previous_dir,
    } = out
    else {
        panic!("应已换入：{out:?}");
    };
    assert_eq!(files, vec!["matches.json", "decks.json"]);
    assert_eq!(displaced, vec!["matches.json.wal"]);
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    assert_eq!(read(&ud, "decks.json").as_deref(), Some(r#"["new-decks"]"#));
    assert!(
        read(&ud, "matches.json.wal").is_none(),
        "旧 WAL 不得叠进恢复后的快照"
    );
    assert_eq!(read(&ud, "settings.json").as_deref(), Some("old-settings"));
    assert_eq!(previous_dir.parent(), Some(backups_dir(&ud).as_path()));
    assert!(
        previous_dir
            .to_string_lossy()
            .ends_with(PRE_RESTORE_BACKUP_SUFFIX),
        "{}",
        previous_dir.display()
    );
    assert_eq!(
        read(&previous_dir, "matches.json").as_deref(),
        Some("old-matches")
    );
    assert_eq!(
        read(&previous_dir, "matches.json.wal").as_deref(),
        Some("old-wal")
    );
    assert!(previous_dir.join("manifest.json").is_file(), "标准备份包");
    assert!(!ud.join(RESTORE_PREVIOUS_DIR).exists());
    assert!(!ud.join(RESTORE_MARKER_FILE).exists());
    assert!(!ud.join(RESTORE_STAGING_DIR).exists());
    assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
    // 再启动一次：什么也不做
    assert_eq!(
        apply_pending_restore(&ud).expect("二次"),
        RestoreOutcome::Nothing
    );
}

/// 换入中途失败：撤销到恢复前；标记保留到下次启动再试，回滚目录清掉。
#[test]
fn failed_swap_rolls_back_to_the_original() {
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    // 让第二个文件的暂存副本凭空消失 → 改名失败
    fs::remove_file(ud.join(RESTORE_STAGING_DIR).join("decks.json")).expect("删暂存");
    assert!(
        matches!(
            apply_pending_restore(&ud).expect("撤销成功"),
            RestoreOutcome::Deferred { .. }
        ),
        "换入应失败并延期"
    );
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some("old-matches"),
        "已换入的要撤回"
    );
    assert_eq!(read(&ud, "matches.json.wal").as_deref(), Some("old-wal"));
    assert!(read(&ud, "decks.json").is_none());
    assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
}

/// 上次换入被杀在半路（第一个文件已换、标记停在 swapping）：先撤销再从头换，结果与一次成功相同。
#[test]
fn interrupted_swap_resumes_cleanly() {
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    let rb = ud.join(RESTORE_ROLLBACK_DIR);
    fs::create_dir_all(&rb).expect("mkdir");
    fs::rename(ud.join("matches.json"), rb.join("matches.json")).expect("挪原件");
    fs::rename(
        ud.join(RESTORE_STAGING_DIR).join("matches.json"),
        ud.join("matches.json"),
    )
    .expect("换入第一个");
    let marker: RestoreMarker =
        serde_json::from_slice(&fs::read(ud.join(RESTORE_MARKER_FILE)).expect("读标记"))
            .expect("解析标记");
    write_marker(
        &ud,
        &RestoreMarker {
            verified_wal_only: false,
            phase: RestorePhase::Swapping,
            ..marker
        },
    )
    .expect("改阶段");
    let RestoreOutcome::Applied {
        previous_dir: prev, ..
    } = apply_pending_restore(&ud).expect("续换")
    else {
        panic!("应已换入");
    };
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    assert_eq!(read(&ud, "decks.json").as_deref(), Some(r#"["new-decks"]"#));
    assert!(read(&ud, "matches.json.wal").is_none());
    assert_eq!(read(&prev, "matches.json").as_deref(), Some("old-matches"));
}

/// 换入时某个文件被瞬时占用（杀软扫描 / 索引器）——旧实现撤销后连标记带暂存
/// 一起丢掉，用户看到「即将重启以完成恢复」却还是旧数据。现在撤销后**保留**暂存与标记（记下次数与
/// 原因），下次启动再试；故障消失即换入成功。
#[cfg(unix)]
#[test]
fn transient_swap_failure_keeps_staging_and_retries_next_start() {
    use std::os::unix::fs::PermissionsExt;
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    let staging = ud.join(RESTORE_STAGING_DIR);
    // 暂存目录只读：从里面改名出去必失败（EACCES，可重试的那一类）
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o500)).expect("chmod");
    if fs::rename(staging.join("decks.json"), staging.join("probe")).is_ok() {
        fs::rename(staging.join("probe"), staging.join("decks.json")).expect("还原");
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).expect("chmod");
        return; // root：权限挡不住改名
    }
    let out = apply_pending_restore(&ud);
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).expect("chmod");
    let RestoreOutcome::Deferred { attempts, error } = out.expect("撤销成功不算 Err") else {
        panic!("应当延到下次启动再试");
    };
    assert_eq!(attempts, 1);
    assert!(!error.detail.is_empty());
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some("old-matches"),
        "已撤销"
    );
    assert!(ud.join(RESTORE_MARKER_FILE).is_file(), "标记保留");
    assert_eq!(
        read(&staging, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#),
        "暂存保留"
    );
    // 下次启动：故障已消失
    assert!(matches!(
        apply_pending_restore(&ud).expect("重试"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    assert_eq!(read(&ud, "decks.json").as_deref(), Some(r#"["new-decks"]"#));
}

/// 换入延期那次会话照常在旧数据上读写；下次换入成功时，被替换 / 挪走的现存文件
/// （含延期会话新写的战绩）发布成标准备份包，「从备份恢复」列得出，下一次恢复也不会删掉。
/// 旧实现只挪进 `.restore-previous`（只留一代，下次恢复先删），也不写标准备份包。
#[test]
fn deferred_session_data_is_published_as_a_pre_restore_backup() {
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    let staging = ud.join(RESTORE_STAGING_DIR);
    // 瞬时故障：第二个文件的暂存副本暂时不在 → 换入失败并延期
    fs::rename(staging.join("decks.json"), ud.join("decks.json.aside")).expect("挪开");
    assert!(matches!(
        apply_pending_restore(&ud).expect("撤销成功"),
        RestoreOutcome::Deferred { .. }
    ));
    // 延期那次会话照常落盘
    write(&ud, "matches.json", "session-matches");
    write(&ud, "matches.json.wal", "session-wal");
    fs::rename(ud.join("decks.json.aside"), staging.join("decks.json")).expect("故障消失");
    let RestoreOutcome::Applied { previous_dir, .. } = apply_pending_restore(&ud).expect("重试")
    else {
        panic!("应已换入");
    };
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    let pkg = discover_backup_dirs(&ud)
        .into_iter()
        .find(|dir| read(dir, "matches.json").as_deref() == Some("session-matches"))
        .expect("延期会话的战绩进了「从备份恢复」列得出的备份包");
    assert_eq!(previous_dir, pkg);
    assert_eq!(
        read(&pkg, "matches.json.wal").as_deref(),
        Some("session-wal")
    );
    assert!(pkg.join("manifest.json").is_file());
    // 再做一次恢复：这份包不会被删
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("再暂存");
    assert!(matches!(
        apply_pending_restore(&ud).expect("再换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(
        read(&pkg, "matches.json").as_deref(),
        Some("session-matches")
    );
}

/// 上次落包失败留下的 `.restore-previous`（只留一代）在被下一次恢复替换前先落成备份包。
#[test]
fn stale_restore_previous_is_published_before_it_is_replaced() {
    let (_root, ud, bk) = fixture();
    write(
        &ud.join(RESTORE_PREVIOUS_DIR),
        "matches.json",
        "stale-previous",
    );
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert!(!ud.join(RESTORE_PREVIOUS_DIR).exists());
    assert!(
        discover_backup_dirs(&ud)
            .iter()
            .any(|dir| read(dir, "matches.json").as_deref() == Some("stale-previous")),
        "旧的 .restore-previous 落成了备份包"
    );
}

/// 目录链接：Unix 符号链接，Windows junction（不需要提权）。
#[cfg(any(windows, unix))]
fn dir_link(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("symlink");
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("mklink");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn package_with(ud: &Path, name: &str, text: &str) -> Vec<PathBuf> {
    discover_backup_dirs(ud)
        .into_iter()
        .filter(|dir| read(dir, name).as_deref() == Some(text))
        .collect()
}

/// 上一次没安置完的 `.restore-rollback`（原 `matches.json` + 指向外部的链接）与含链接的
/// `.restore-previous`，换入后原文件都还能在备份包里找到。以前链接让落包失败，回滚目录随后被无条件删除。
#[cfg(any(windows, unix))]
#[test]
fn stale_rollback_and_previous_with_links_are_published_not_deleted() {
    let (root, ud, bk) = fixture();
    let outside = root.path().join("outside");
    write(&outside, "private.png", "elsewhere");
    for (dir, text) in [
        (RESTORE_ROLLBACK_DIR, "rollback-matches"),
        (RESTORE_PREVIOUS_DIR, "previous-matches"),
    ] {
        write(&ud.join(dir), "matches.json", text);
        fs::create_dir_all(ud.join(dir).join("skins")).expect("mkdir");
        dir_link(&outside, &ud.join(dir).join("skins").join("external"));
    }
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    for text in ["rollback-matches", "previous-matches", "old-matches"] {
        assert_eq!(package_with(&ud, "matches.json", text).len(), 1, "{text}");
    }
    assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
    assert!(!ud.join(RESTORE_PREVIOUS_DIR).exists());
    assert_eq!(read(&outside, "private.png").as_deref(), Some("elsewhere"));
}

/// 上一次的回滚目录落不成包时不删，改名成 `.restore-rollback-<ms>` 留底，换入照常进行；
/// 这次替换下来的原文件落包也失败，退回 `.restore-previous`。
#[test]
fn stale_rollback_is_set_aside_when_it_cannot_be_published() {
    let (_root, ud, bk) = fixture();
    write(
        &ud.join(RESTORE_ROLLBACK_DIR),
        "matches.json",
        "rollback-matches",
    );
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    // backups 被同名文件占住：落包必失败
    fs::write(backups_dir(&ud), b"not a directory").expect("占位");
    let RestoreOutcome::Applied { previous_dir, .. } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    let aside: Vec<PathBuf> = fs::read_dir(&ud)
        .expect("读目录")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(".restore-rollback-"))
        })
        .collect();
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(
        read(&aside[0], "matches.json").as_deref(),
        Some("rollback-matches")
    );
    assert_eq!(previous_dir, ud.join(RESTORE_PREVIOUS_DIR));
    assert_eq!(
        read(&previous_dir, "matches.json").as_deref(),
        Some("old-matches")
    );
}

/// 已落包的回滚目录删不掉时留下待删标记、换入延期；下次启动只删不再落包，
/// 同一批原文件只有一份备份包（以前删除失败被吞，下次恢复再发布一份重复的包）。
#[cfg(windows)]
#[test]
fn undeletable_published_rollback_is_retried_without_a_duplicate_package() {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_SHARE_READ: u32 = 1;
    let (_root, ud, bk) = fixture();
    let rollback = ud.join(RESTORE_ROLLBACK_DIR);
    write(&rollback, "matches.json", "rollback-matches");
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    // 只放行读：能复制进备份包，删不掉
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(rollback.join("matches.json"))
        .expect("占住文件");
    let RestoreOutcome::Deferred { attempts, .. } = apply_pending_restore(&ud).expect("延期")
    else {
        panic!("回滚目录腾不出来时应延期");
    };
    assert_eq!(attempts, 1);
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
    assert!(published_tag(&rollback).is_file(), "留下待删标记");
    assert_eq!(
        package_with(&ud, "matches.json", "rollback-matches").len(),
        1
    );
    drop(held);
    assert!(matches!(
        apply_pending_restore(&ud).expect("重试"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    assert_eq!(
        package_with(&ud, "matches.json", "rollback-matches").len(),
        1,
        "不再重复落包"
    );
    assert!(!published_tag(&rollback).exists());
    assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
}

/// 只差删除的目录在没有待换入恢复的启动里也会被清掉。
#[test]
fn published_tag_is_cleaned_up_on_a_plain_start() {
    let (_root, ud, _bk) = fixture();
    let rollback = ud.join(RESTORE_ROLLBACK_DIR);
    write(&rollback, "matches.json", "already-published");
    fs::write(published_tag(&rollback), b"").expect("标记");
    assert_eq!(
        apply_pending_restore(&ud).expect("启动"),
        RestoreOutcome::Nothing
    );
    assert!(!rollback.exists());
    assert!(!published_tag(&rollback).exists());
    assert!(
        package_with(&ud, "matches.json", "already-published").is_empty(),
        "已落过包的不再落包"
    );
}

/// 备份包整树带着 `skins`（皮肤底图 / 命名预设），恢复以前只换入白名单文件——
/// 设置回来了、它指向的底图没回来。现在 `skins` 整树同样暂存、换入，旧树进 pre-restore 包。
#[test]
fn skins_tree_is_staged_and_swapped_in() {
    let (_root, ud, bk) = fixture();
    write(&bk, "settings.json", r#"{"v":"new-settings"}"#);
    write(&bk.join("skins").join("a"), "bg.png", "new-bg");
    seal(&bk);
    write(&ud.join("skins").join("a"), "bg.png", "old-bg");
    write(&ud.join("skins"), "index.json", "old-index");
    let staged = stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    assert!(staged.iter().any(|n| n == "skins"), "{staged:?}");
    assert_eq!(
        read(&ud.join("skins").join("a"), "bg.png").as_deref(),
        Some("old-bg"),
        "暂存不动 userData"
    );
    let RestoreOutcome::Applied { previous_dir, .. } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert_eq!(
        read(&ud.join("skins").join("a"), "bg.png").as_deref(),
        Some("new-bg")
    );
    assert!(
        read(&ud.join("skins"), "index.json").is_none(),
        "整树换入，旧树的文件不残留"
    );
    assert_eq!(
        read(&ud, "settings.json").as_deref(),
        Some(r#"{"v":"new-settings"}"#)
    );
    assert_eq!(
        read(&previous_dir.join("skins").join("a"), "bg.png").as_deref(),
        Some("old-bg"),
        "旧皮肤进 pre-restore 包"
    );
    assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
}

/// 整树换入失败与文件同样撤销到恢复前。
#[test]
fn failed_tree_swap_rolls_back() {
    let (_root, ud, bk) = fixture();
    write(&bk.join("skins").join("a"), "bg.png", "new-bg");
    seal(&bk);
    write(&ud.join("skins").join("a"), "bg.png", "old-bg");
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    // 暂存的整树凭空消失 → 换入这一步失败
    fs::remove_dir_all(ud.join(RESTORE_STAGING_DIR).join("skins")).expect("删暂存树");
    assert!(matches!(
        apply_pending_restore(&ud).expect("撤销成功"),
        RestoreOutcome::Deferred { .. }
    ));
    assert_eq!(
        read(&ud.join("skins").join("a"), "bg.png").as_deref(),
        Some("old-bg")
    );
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
    assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
}

/// 标记只认 v2：`v` 不是 2、或缺 `displaced` 的标记走现有的丢弃路径——标记与暂存清掉，userData 不动。
#[test]
fn marker_other_than_v2_is_discarded() {
    for case in ["v1", "no-displaced"] {
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
        let path = ud.join(RESTORE_MARKER_FILE);
        let mut marker: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("读标记")).expect("标记");
        if case == "v1" {
            marker["v"] = serde_json::json!(1);
        } else {
            marker.as_object_mut().expect("对象").remove("displaced");
        }
        fs::write(&path, marker.to_string()).expect("改标记");
        assert!(
            matches!(
                apply_pending_restore(&ud).expect("丢弃"),
                RestoreOutcome::Discarded(_)
            ),
            "{case}"
        );
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
        assert_eq!(read(&ud, "matches.json.wal").as_deref(), Some("old-wal"));
        assert!(!path.exists(), "{case}");
        assert!(!ud.join(RESTORE_STAGING_DIR).exists(), "{case}");
    }
}

/// 同一份暂存连续失败到上限才放弃（丢弃标记与暂存，userData 保持原样）。
#[test]
fn swap_gives_up_after_max_attempts() {
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    // 暂存副本凭空消失：每次都失败（永久故障）
    fs::remove_file(ud.join(RESTORE_STAGING_DIR).join("decks.json")).expect("删暂存");
    for n in 1..RESTORE_MAX_ATTEMPTS {
        assert!(
            matches!(
                apply_pending_restore(&ud).expect("撤销成功"),
                RestoreOutcome::Deferred { attempts, .. } if attempts == n
            ),
            "第 {n} 次失败应延期"
        );
    }
    let gave_up = apply_pending_restore(&ud).expect("撤销成功");
    assert!(
        matches!(&gave_up, RestoreOutcome::GaveUp { error } if error.kind == ErrKind::Missing),
        "暂存副本不见了是「文件不存在」：{gave_up:?}"
    );
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
    assert!(!ud.join(RESTORE_MARKER_FILE).exists(), "放弃后丢弃标记");
    assert!(!ud.join(RESTORE_STAGING_DIR).exists());
    assert_eq!(
        apply_pending_restore(&ud).expect("三次"),
        RestoreOutcome::Nothing
    );
}

/// 从只读介质拷来的备份带着只读属性，换入后这个存储就永久写不进。
/// 换入后清掉只读（Unix 上补回属主写位）。
#[cfg(unix)]
#[test]
fn swapped_in_files_are_writable() {
    use std::os::unix::fs::PermissionsExt;
    let (_root, ud, bk) = fixture();
    fs::set_permissions(bk.join("matches.json"), fs::Permissions::from_mode(0o444)).expect("chmod");
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    apply_pending_restore(&ud).expect("换入");
    let mode = fs::metadata(ud.join("matches.json"))
        .expect("stat")
        .permissions()
        .mode();
    assert_ne!(mode & 0o200, 0, "换入后属主可写（mode {mode:o}）");
}

/// 清空中断、还原没做完（journal 停在 mutating）时「从备份恢复」——换入战绩快照要把
/// journal 与它的 `.clear-restore-*` 副本一并挪走。旧实现两者都不在换入清单里，开档时按 journal
/// 回滚，用清空前的副本（m-1）覆盖刚换入的备份（m-9）。
#[test]
fn restore_displaces_an_interrupted_clear_journal() {
    use crate::matches::{MatchStore, MatchStoreOptions};
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let bk = root.path().join("backup");
    let records = |key: &str| {
        serde_json::to_string(&serde_json::json!([{
            "ts": 1_700_000_000_000_i64,
            "sourceKey": key,
            "result": "WON",
            "turns": 8,
            "durationSec": 300,
            "gameType": "GT_RANKED",
            "formatType": "FT_STANDARD",
        }]))
        .expect("序列化")
    };
    write(&bk, "matches.json", &records("m-9"));
    write(&ud, "matches.json", "[]");
    write(&ud, "matches.json.clear-restore-1", &records("m-1"));
    let copy = ud.join("matches.json.clear-restore-1");
    write(
        &ud,
        MATCH_CLEAR_JOURNAL_FILE,
        &serde_json::json!({ "v": 1, "phase": "mutating", "snapshotBackup": copy }).to_string(),
    );
    seal(&bk);
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    let RestoreOutcome::Applied {
        displaced,
        previous_dir,
        ..
    } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(
        displaced.iter().any(|d| d == MATCH_CLEAR_JOURNAL_FILE),
        "journal 要挪走：{displaced:?}"
    );
    assert!(!ud.join(MATCH_CLEAR_JOURNAL_FILE).exists());
    assert!(!copy.exists(), "恢复副本随 journal 挪走，不留孤儿");
    assert!(
        previous_dir.join(MATCH_CLEAR_JOURNAL_FILE).is_file(),
        "挪走的留在 pre-restore 包：{}",
        previous_dir.display()
    );
    let store = MatchStore::open(&ud.join("matches.json"), MatchStoreOptions::default());
    let keys: Vec<Option<String>> = store
        .records()
        .iter()
        .map(|r| r.source_key.clone())
        .collect();
    assert_eq!(keys, vec![Some("m-9".to_string())], "开档后是所选备份");
}

/// 只恢复设置、不动战绩时，清空 journal 属于现存战绩，原样留着（下次开档照常回滚）。
#[test]
fn restore_without_matches_keeps_the_clear_journal() {
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let bk = root.path().join("backup");
    write(&bk, "settings.json", r#"{"v":"new-settings"}"#);
    seal(&bk);
    write(
        &ud,
        MATCH_CLEAR_JOURNAL_FILE,
        r#"{"v":1,"phase":"mutating"}"#,
    );
    write(&ud, "matches.json.clear-restore-1", "[]");
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert!(ud.join(MATCH_CLEAR_JOURNAL_FILE).is_file());
    assert!(ud.join("matches.json.clear-restore-1").is_file());
}

/// 用真实的「备份」发布（带整树）出的包恢复到全新的空用户目录（换机 / 重装）：
/// 战绩快照与回放片段都回来。
#[test]
fn backup_with_replays_restores_into_an_empty_user_data() {
    let root = tempfile::tempdir().expect("临时目录");
    let src = root.path().join("old-machine");
    write(&src, "matches.json", r#"["src-matches"]"#);
    write(&src.join("replays"), "a.log.gz", "gz-a");
    let (pkg, copied) = publish_backup(
        &backups_dir(&src),
        &src,
        "9.9.9",
        "2026-10-11T00:00:00.000Z",
        1,
        "",
        &BACKUP_USER_DATA_TREES,
        |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &src, staging),
    )
    .expect("备份");
    assert!(copied.iter().any(|n| n == "replays/a.log.gz"), "{copied:?}");
    let ud = root.path().join("new-machine");
    fs::create_dir_all(&ud).expect("mkdir");
    let staged = stage_restore(&BACKUP_USER_DATA_FILES, &pkg, &ud, &checkers()).expect("暂存");
    assert!(staged.iter().any(|n| n == "replays"), "{staged:?}");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["src-matches"]"#)
    );
    assert_eq!(
        read(&ud.join("replays"), "a.log.gz").as_deref(),
        Some("gz-a"),
        "回放片段随战绩回来"
    );
}

/// 备份带回放时整树换入，现存片段进 `-pre-restore` 包。
#[test]
fn replays_tree_is_swapped_in_and_the_old_one_kept_in_pre_restore() {
    let (_root, ud, bk) = fixture();
    write(&bk.join("replays"), "a.log.gz", "gz-a");
    seal(&bk);
    write(&ud.join("replays"), "b.log.gz", "gz-b");
    stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    let RestoreOutcome::Applied {
        files,
        previous_dir,
        ..
    } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(files.iter().any(|f| f == "replays"), "{files:?}");
    assert_eq!(
        read(&ud.join("replays"), "a.log.gz").as_deref(),
        Some("gz-a")
    );
    assert!(
        read(&ud.join("replays"), "b.log.gz").is_none(),
        "整树换入，旧片段不残留"
    );
    assert_eq!(
        read(&previous_dir.join("replays"), "b.log.gz").as_deref(),
        Some("gz-b"),
        "旧片段进 pre-restore 包"
    );
}

/// 备份里有 `replays/` 但为空（备份那一刻确实没有回放）——发布时包里建出空目录，
/// 恢复时换入空目录，现存片段进 `-pre-restore` 包；与「备份里没有这个目录」（不带回放的备份，保留现存）区分。
#[test]
fn empty_replays_dir_in_backup_swaps_in_an_empty_tree() {
    let root = tempfile::tempdir().expect("临时目录");
    let src = root.path().join("src");
    write(&src, "matches.json", r#"["src-matches"]"#);
    fs::create_dir_all(src.join("replays")).expect("空回放目录");
    let (pkg, copied) = publish_backup(
        &backups_dir(&src),
        &src,
        "9.9.9",
        "2026-10-11T00:00:00.000Z",
        1,
        "",
        &BACKUP_USER_DATA_TREES,
        |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &src, staging),
    )
    .expect("备份");
    assert!(
        !copied.iter().any(|n| n.starts_with("replays")),
        "{copied:?}"
    );
    assert!(pkg.join("replays").is_dir(), "包里建出空目录");
    let ud = root.path().join("userData");
    write(&ud, "matches.json", "old-matches");
    write(&ud.join("replays"), "b.log.gz", "gz-b");
    let staged = stage_restore(&BACKUP_USER_DATA_FILES, &pkg, &ud, &checkers()).expect("暂存");
    assert!(staged.iter().any(|n| n == "replays"), "{staged:?}");
    let RestoreOutcome::Applied { previous_dir, .. } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(ud.join("replays").is_dir());
    assert!(
        fs::read_dir(ud.join("replays"))
            .expect("读目录")
            .next()
            .is_none(),
        "换入的是空目录"
    );
    assert_eq!(
        read(&previous_dir.join("replays"), "b.log.gz").as_deref(),
        Some("gz-b"),
        "现存片段进 pre-restore 包"
    );
}

/// 不带回放的备份（没有 `replays/`）恢复后现存回放目录原样保留。
#[test]
fn restoring_a_backup_without_replays_keeps_current_replays() {
    let (_root, ud, bk) = fixture();
    write(&ud.join("replays"), "b.log.gz", "gz-b");
    stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    let RestoreOutcome::Applied { files, .. } = apply_pending_restore(&ud).expect("换入") else {
        panic!("应已换入");
    };
    assert!(!files.iter().any(|f| f == "replays"), "{files:?}");
    assert_eq!(
        read(&ud, "matches.json").as_deref(),
        Some(r#"["new-matches"]"#)
    );
    assert_eq!(
        read(&ud.join("replays"), "b.log.gz").as_deref(),
        Some("gz-b")
    );
}

const OLD_PENDING: &str = r#"{"v":1,"pending":[{"tag":"old"}],"failed":[]}"#;

/// 备份有战绩快照、没有待重投队列——现存队列是恢复前那一代的待写记录，
/// 挪进回滚目录并随 `-pre-restore` 包留底；换入后启动重投读到的是空队列。
#[test]
fn restoring_matches_without_pending_displaces_the_current_pending_spill() {
    use crate::matches::pending::{PendingMatchSpill, PENDING_MATCHES_FILE};
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let bk = root.path().join("backup");
    write(&ud, "matches.json", "old-matches");
    write(&ud, PENDING_MATCHES_FILE, OLD_PENDING);
    write(&bk, "matches.json", r#"["new-matches"]"#);
    seal(&bk);
    stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    assert_eq!(
        read(&ud, PENDING_MATCHES_FILE).as_deref(),
        Some(OLD_PENDING),
        "暂存阶段不动 userData"
    );
    let RestoreOutcome::Applied {
        displaced,
        previous_dir,
        ..
    } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(
        displaced.iter().any(|d| d == PENDING_MATCHES_FILE),
        "现存待重投队列要挪走：{displaced:?}"
    );
    assert!(!ud.join(PENDING_MATCHES_FILE).exists());
    let spill = PendingMatchSpill::new(
        &ud.join(PENDING_MATCHES_FILE),
        crate::clock::Clock::Fixed(1),
    )
    .read();
    assert!(
        spill.pending.is_empty() && spill.failed.is_empty() && spill.error.is_none(),
        "启动重投读到空队列：{spill:?}"
    );
    assert!(
        previous_dir
            .to_string_lossy()
            .ends_with(PRE_RESTORE_BACKUP_SUFFIX),
        "{}",
        previous_dir.display()
    );
    assert_eq!(
        read(&previous_dir, PENDING_MATCHES_FILE).as_deref(),
        Some(OLD_PENDING),
        "原队列随恢复前备份包留底"
    );
    assert_eq!(
        read(&previous_dir, "matches.json").as_deref(),
        Some("old-matches")
    );
}

/// 备份里带着待重投队列时照常换入备份那份（现存的随 `-pre-restore` 包留底）。
#[test]
fn restoring_matches_with_pending_swaps_in_the_backup_spill() {
    use crate::matches::pending::PENDING_MATCHES_FILE;
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let bk = root.path().join("backup");
    write(&ud, "matches.json", "old-matches");
    write(&ud, PENDING_MATCHES_FILE, OLD_PENDING);
    write(&bk, "matches.json", r#"["new-matches"]"#);
    let record =
        crate::matches::sanitize_match_record(&json!({"ts":1,"result":"WON"})).expect("合法记录");
    let new_pending = json!({"v":1,"pending":[{"record":record}],"failed":[]}).to_string();
    write(&bk, PENDING_MATCHES_FILE, &new_pending);
    seal(&bk);
    stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    let RestoreOutcome::Applied {
        files,
        displaced,
        previous_dir,
    } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(files.iter().any(|f| f == PENDING_MATCHES_FILE), "{files:?}");
    assert!(
        !displaced.iter().any(|d| d == PENDING_MATCHES_FILE),
        "换入的不算挪走：{displaced:?}"
    );
    assert_eq!(
        read(&ud, PENDING_MATCHES_FILE).as_deref(),
        Some(new_pending.as_str())
    );
    assert_eq!(
        read(&previous_dir, PENDING_MATCHES_FILE).as_deref(),
        Some(OLD_PENDING)
    );
}

/// 备份里没有战绩快照（只恢复设置）时，待重投队列属于现存战绩，原样留着。
#[test]
fn restoring_without_matches_keeps_the_pending_spill() {
    use crate::matches::pending::PENDING_MATCHES_FILE;
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let bk = root.path().join("backup");
    write(&ud, "matches.json", "old-matches");
    write(&ud, PENDING_MATCHES_FILE, OLD_PENDING);
    write(&bk, "settings.json", r#"{"new":"settings"}"#);
    seal(&bk);
    stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    let RestoreOutcome::Applied { displaced, .. } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(displaced.is_empty(), "{displaced:?}");
    assert_eq!(
        read(&ud, PENDING_MATCHES_FILE).as_deref(),
        Some(OLD_PENDING)
    );
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
}

/// 标记损坏：丢弃，不动 userData。
#[test]
fn corrupt_marker_is_discarded() {
    let (_root, ud, bk) = fixture();
    stage_restore(&NAMES, &bk, &ud, &checkers()).expect("暂存");
    fs::write(ud.join(RESTORE_MARKER_FILE), "{not json").expect("写坏");
    assert!(matches!(
        apply_pending_restore(&ud).expect("丢弃"),
        RestoreOutcome::Discarded(_)
    ));
    assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
    assert!(!ud.join(RESTORE_STAGING_DIR).exists());
}

/* ───────────── 恢复前校验（backup_verify） ───────────── */

use super::super::backup::BACKUP_MANIFEST_FORMAT;
use super::super::backup_verify::{verify_staged_backup, BackupDefect};
use serde_json::json;

/// 递归列出目录下全部文件（相对路径 + 字节），用来断言「一个字节都不动」。
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).expect("相对").to_string_lossy();
                out.push((rel.replace('\\', "/"), fs::read(&path).expect("读")));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// 用真实 `publish_backup` 把 `src` 发布成带清单的标准备份包。
fn published(root: &Path, src: &Path) -> PathBuf {
    let (dir, _) = publish_backup(
        &root.join("pkgs"),
        src,
        "9.9.9",
        "2026-10-11T00:00:00.000Z",
        1,
        "",
        super::super::backup::backup_trees(true),
        |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, src, staging),
    )
    .expect("发布");
    dir
}

/// 当前数据合法（`matches.json` 为 `[]`），另有旧 `.restore-previous` 与一个恢复前备份包；
/// 备份源 `src` 全部合法（卡组库 WAL 带一行半行，读取器容忍）。
fn a01_fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let src = root.path().join("src");
    write(&ud, "matches.json", "[]");
    write(&ud, "settings.json", r#"{"lang":"zh-CN"}"#);
    write(
        &ud.join(RESTORE_PREVIOUS_DIR),
        "matches.json",
        r#"["prev"]"#,
    );
    write(
        &backups_dir(&ud).join("hearthmate-backup-2026-01-01T00-00-00-000Z-pre-restore"),
        "matches.json",
        r#"["pre"]"#,
    );
    write(&src, "matches.json", r#"[{"ts":1}]"#);
    write(&src, "decks.json", "[]");
    write(
        &src,
        "decks.json.wal",
        "{\"op\":\"remove\",\"id\":\"d1\"}\n{\"op\":\"rem",
    );
    write(&src, "arena.json", r#"{"runs":[]}"#);
    write(&src.join("skins").join("a"), "bg.png", "png-bytes");
    (root, ud, src)
}

/// 拒绝：返回校验错误，userData（含 `.restore-previous`、恢复前备份包）一个字节都不动，
/// 不留标记、不留暂存，下次启动也没有可换入的东西。
fn assert_rejected(bk: &Path, ud: &Path) -> BackupDefect {
    let before = snapshot(ud);
    let err = stage_restore(&BACKUP_USER_DATA_FILES, bk, ud, &checkers()).expect_err("应拒绝");
    let FsError::BackupInvalid(defect) = err else {
        panic!("应是校验失败而不是 IO：{err:?}");
    };
    assert_eq!(snapshot(ud), before, "userData 一个字节都不动");
    assert!(!ud.join(RESTORE_MARKER_FILE).exists(), "不留标记");
    assert!(!ud.join(RESTORE_STAGING_DIR).exists(), "不留暂存");
    assert!(!ud.join(RESTORE_PREVIEW_DIR).exists(), "不留失败预览");
    assert_eq!(
        apply_pending_restore(ud).expect("换入"),
        RestoreOutcome::Nothing
    );
    assert_eq!(read(ud, "matches.json").as_deref(), Some("[]"));
    defect
}

/// 正常备份（真实 `publish_backup` 产出）：校验通过、暂存并换入。
#[test]
fn a01_published_backup_is_verified_and_applied() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers())
        .expect("校验")
        .expect("有内容");
    let preview = prepared.preview();
    assert_eq!(
        preview.skipped_lines,
        [RestoreSkippedLines {
            file: "decks.json.wal".into(),
            lines: 1
        }]
    );
    assert_eq!(
        preview.created_at.as_deref(),
        Some("2026-10-11T00:00:00.000Z")
    );
    assert!(preview.app_version.is_some());
    let staged = super::stage_restore(prepared).expect("确认");
    assert!(staged.contains(&"decks.json.wal".to_string()), "{staged:?}");
    assert!(staged.contains(&"skins".to_string()), "{staged:?}");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(read(&ud, "matches.json").as_deref(), Some(r#"[{"ts":1}]"#));
}

/// 复现：当前 `matches.json` 合法，备份里同名文件是 `{broken json`、清单长度与摘要也不符 → 拒绝。
#[test]
fn a01_broken_json_with_stale_manifest_is_rejected() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    write(&bk, "matches.json", "{broken json");
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Mismatch { file, .. } if file == "matches.json"),
        "{defect:?}"
    );
}

/// 截断 JSON，清单与之配套（发布时就是坏的）→ 正文校验拒绝。
#[test]
fn a01_truncated_json_is_rejected() {
    let (root, ud, src) = a01_fixture();
    write(&src, "matches.json", r#"[{"ts":1"#);
    let bk = published(root.path(), &src);
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Body { file, .. } if file == "matches.json"),
        "{defect:?}"
    );
}

/// 只有时间边界、取值又不是旧构建会写的非负整数：恢复前拒绝，备份原件不动。
#[test]
fn a01_pending_clear_time_metadata_is_rejected_before_restore() {
    for boundary in [json!(null), json!("100"), json!(-1), json!(1.5)] {
        let (root, ud, src) = a01_fixture();
        write(
            &src,
            "pending-matches.json",
            &json!({
                "v":1, "pending":[], "failed":[], "catchupClearedThrough":boundary
            })
            .to_string(),
        );
        let backup = published(root.path(), &src);
        let source_before = snapshot(&backup);
        let defect = assert_rejected(&backup, &ud);
        assert!(
            matches!(defect, BackupDefect::Body { file, .. } if file == "pending-matches.json")
        );
        assert_eq!(snapshot(&backup), source_before, "不得修改备份原件");
    }
}

/// 身份集合非法（不是对象、版本不认识、`legacyThrough` 为负、空身份族、多出的键）：恢复前拒绝，备份原件不动。
#[test]
fn a01_pending_clear_identity_metadata_is_rejected_before_restore() {
    for boundary in [
        json!(null),
        json!([]),
        json!({"v":2,"legacyThrough":null,"matches":{}}),
        json!({"v":1,"legacyThrough":-1,"matches":{}}),
        json!({"v":1,"legacyThrough":null,"matches":{"legacy:0":[]}}),
        json!({"v":1,"legacyThrough":null,"matches":{},"futureRule":true}),
    ] {
        let (root, ud, src) = a01_fixture();
        write(
            &src,
            "pending-matches.json",
            &json!({
                "v":1, "pending":[], "failed":[], "catchupClearedMatches":boundary
            })
            .to_string(),
        );
        let backup = published(root.path(), &src);
        let source_before = snapshot(&backup);
        let defect = assert_rejected(&backup, &ud);
        assert!(
            matches!(defect, BackupDefect::Body { file, .. } if file == "pending-matches.json")
        );
        assert_eq!(snapshot(&backup), source_before, "不得修改备份原件");
    }
}

#[test]
fn a01_pending_metadata_failure_keeps_an_already_staged_restore() {
    let (root, ud, src) = a01_fixture();
    let good = published(root.path(), &src);
    let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &good, &ud, &checkers())
        .expect("合法预览")
        .expect("有内容");
    super::stage_restore(prepared).expect("已确认的恢复");
    let before = snapshot(&ud);
    write(
        &src,
        "pending-matches.json",
        r#"{"pending":[],"catchupClearedMatches":{"v":999}}"#,
    );
    let bad = published(&root.path().join("second"), &src);
    let error = prepare_restore(&BACKUP_USER_DATA_FILES, &bad, &ud, &checkers())
        .expect_err("新预览必须拒绝");
    assert!(
        matches!(error, FsError::BackupInvalid(BackupDefect::Body { file, .. }) if file == "pending-matches.json")
    );
    assert_eq!(
        snapshot(&ud),
        before,
        "失败预览不能撤销已确认计划或覆盖当前数据"
    );
    assert!(!ud.join(RESTORE_PREVIEW_DIR).exists());
    assert!(matches!(
        apply_pending_restore(&ud).expect("原计划仍可换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(read(&ud, "matches.json").as_deref(), Some(r#"[{"ts":1}]"#));
    assert!(
        !ud.join("pending-matches.json").exists(),
        "坏预览不得混入原计划"
    );
}

#[test]
fn a01_pending_current_metadata_roundtrip() {
    let mut boundary = crate::matches::CatchupClearBoundary::new();
    boundary.remember(
        &crate::matches::sanitize_match_record(&json!({
            "sourceKey":"restore-clear", "ts":-1, "result":"WON"
        }))
        .expect("合法旧时间记录"),
    );
    for body in [
        json!({"pending":[]}),
        json!({"failed":[],"pending":null}),
        json!({"v":1,"pending":[],"failed":[],"catchupClearedThrough":100,"catchupClearedMatches":boundary}),
        json!({"v":1,"pending":[],"failed":[],"catchupClearedMatches":boundary,"futureRoot":{"preserve":true}}),
    ] {
        let (root, ud, src) = a01_fixture();
        let original = body.to_string();
        write(&src, "pending-matches.json", &original);
        let backup = published(root.path(), &src);
        let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &backup, &ud, &checkers())
            .expect("预览")
            .expect("有内容");
        super::stage_restore(prepared).expect("确认");
        assert!(matches!(
            apply_pending_restore(&ud).expect("换入"),
            RestoreOutcome::Applied { .. }
        ));
        assert_eq!(
            read(&ud, "pending-matches.json").as_deref(),
            Some(original.as_str()),
            "已校验字节原样换入"
        );
        let mut spill = crate::matches::pending::PendingMatchSpill::new(
            &ud.join("pending-matches.json"),
            crate::clock::Clock::System,
        );
        assert!(spill.read().error.is_none());
        assert!(!spill.write_blocked(), "恢复成功后的读取器不能立即拒写");
    }
}

/// 旧构建写的清除元数据（只有时间边界 / 身份集合带 `legacyThrough`）不拦整包：校验放行、原样换入；
/// 启动读取器整份留底后按空队列重建，之后照常写盘。
#[test]
fn a01_pending_older_build_metadata_is_restored_then_set_aside() {
    let mut identities = crate::matches::CatchupClearBoundary::new();
    identities.remember(
        &crate::matches::sanitize_match_record(&json!({
            "sourceKey":"cleared-before-upgrade", "ts":1, "result":"WON"
        }))
        .expect("合法记录"),
    );
    let mut identities = serde_json::to_value(identities).expect("身份集合");
    identities["legacyThrough"] = json!(1_600_000_000_000_i64);
    let record = crate::matches::sanitize_match_record(&json!({
        "sourceKey":"queued-before-upgrade", "ts":7, "result":"WON"
    }))
    .expect("合法待重投记录");
    let queued = json!([{
        "record": record,
        "context": {"catchup": true},
        "attempts": 2
    }]);
    let time_only = json!({
        "v":1, "pending":queued, "failed":[], "catchupClearedThrough":1_700_000_000_000_i64
    });
    let mut with_identities = time_only.clone();
    with_identities["catchupClearedMatches"] = identities;
    for (body, only_pending, copy_fails) in [
        (time_only.clone(), false, false),
        (with_identities, true, false),
        (time_only, false, true),
    ] {
        let (root, ud, mut src) = a01_fixture();
        if only_pending {
            src = root.path().join("only-pending");
        }
        let original = body.to_string();
        write(&src, "pending-matches.json", &original);
        let backup = published(root.path(), &src);
        let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &backup, &ud, &checkers())
            .expect("旧队列文件不拦整包")
            .expect("有内容");
        assert_eq!(prepared.preview().legacy_pending_set_aside, Some(true));
        assert!(prepared
            .preview()
            .entries
            .iter()
            .any(|entry| entry.name == "pending-matches.json"));
        super::stage_restore(prepared).expect("确认");
        // 旧版本写下的恢复标记只登记实际换入的文件。
        let marker: serde_json::Value =
            serde_json::from_str(&read(&ud, super::RESTORE_MARKER_FILE).expect("已确认的恢复标记"))
                .expect("有效标记");
        assert!(marker.get("legacyPendingSetAside").is_none());
        let RestoreOutcome::Applied { files, .. } = apply_pending_restore(&ud).expect("换入")
        else {
            panic!("应换入旧文件供留底");
        };
        assert!(files.iter().any(|file| file == "pending-matches.json"));
        assert_eq!(files.len() == 1, only_pending);
        assert_eq!(
            read(&ud, "matches.json").as_deref(),
            Some(if only_pending { "[]" } else { r#"[{"ts":1}]"# })
        );
        assert_eq!(
            read(&ud, "pending-matches.json").as_deref(),
            Some(original.as_str()),
            "已校验字节原样换入"
        );
        let backup = ud.join("pending-matches.json.corrupt-42");
        if copy_fails {
            fs::create_dir(&backup).expect("占用留底路径");
        }
        let mut spill = crate::matches::pending::PendingMatchSpill::new(
            &ud.join("pending-matches.json"),
            crate::clock::Clock::Fixed(42),
        );
        let restored = spill.read();
        assert_eq!(spill.write_blocked(), copy_fails);
        assert!(restored.error.is_some());
        if copy_fails {
            assert_eq!(restored.pending.len(), 1, "留底失败时保留内存队列");
            assert!(spill.write(&[], &[]).is_some(), "留底失败时拒绝覆盖");
            assert_eq!(
                read(&ud, "pending-matches.json").as_deref(),
                Some(original.as_str())
            );
        } else {
            assert!(restored.pending.is_empty(), "队列条目只在留底里");
            assert_eq!(fs::read_to_string(&backup).expect("留底"), original);
            assert!(spill.write(&[], &[]).is_none());
            assert_eq!(
                read(&ud, "pending-matches.json").as_deref(),
                Some(r#"{"v":1,"pending":[],"failed":[]}"#)
            );
        }
    }
}

/// 字节数相同、sha256 不符（白名单文件与整树文件都核）→ 拒绝。
#[test]
fn a01_digest_mismatch_is_rejected() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    write(&bk, "decks.json", "{}");
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Mismatch { file, .. } if file == "decks.json"),
        "{defect:?}"
    );
    write(&bk, "decks.json", "[]");
    write(&bk.join("skins").join("a"), "bg.png", "PNG-BYTES");
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Mismatch { file, .. } if file == "skins/a/bg.png"),
        "{defect:?}"
    );
}

/// 清单列出、备份里缺失 → 拒绝。
#[test]
fn a01_listed_but_missing_file_is_rejected() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    fs::remove_file(bk.join("decks.json")).expect("删");
    let defect = assert_rejected(&bk, &ud);
    assert_eq!(
        defect,
        BackupDefect::Missing {
            file: "decks.json".to_string()
        }
    );
}

/// 清单 `format` 不是 2（含旧的 1）/ 缺失 → 拒绝。
#[test]
fn a01_unknown_manifest_format_is_rejected() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    let path = bk.join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("读清单")).expect("清单是 JSON");
    for format in [1, BACKUP_MANIFEST_FORMAT + 1] {
        manifest["format"] = serde_json::json!(format);
        fs::write(&path, manifest.to_string()).expect("写");
        let defect = assert_rejected(&bk, &ud);
        assert!(
            matches!(defect, BackupDefect::Manifest { .. }),
            "format {format}：{defect:?}"
        );
    }
    manifest.as_object_mut().expect("对象").remove("format");
    fs::write(&path, manifest.to_string()).expect("写");
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(defect, BackupDefect::Manifest { .. }),
        "{defect:?}"
    );
}

/// 清单的 `entries` 缺失或不是数组 → 拒绝（正文合法也一样，不再退回「只做正文校验」）。
#[test]
fn a01_manifest_entries_must_be_an_array() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    let original = manifest_of(&bk);
    for entries in [None, Some(json!(null)), Some(json!({}))] {
        let mut manifest = original.clone();
        match entries {
            None => {
                manifest.as_object_mut().expect("对象").remove("entries");
            }
            Some(value) => manifest["entries"] = value,
        }
        set_manifest(&bk, &manifest);
        let defect = assert_rejected(&bk, &ud);
        assert!(
            matches!(defect, BackupDefect::Manifest { .. }),
            "{manifest}：{defect:?}"
        );
    }
}

/// 没有 `manifest.json` 的目录（旧备份 / 手拷的目录）→ 拒绝，正文合法也一样。
#[test]
fn a01_backup_without_manifest_is_rejected() {
    let (_root, ud, src) = a01_fixture();
    assert!(!src.join(BACKUP_MANIFEST_FILE).exists());
    let defect = assert_rejected(&src, &ud);
    assert!(
        matches!(defect, BackupDefect::Manifest { .. }),
        "{defect:?}"
    );
}

/// 顶层类型与读取器不符（战绩快照应是数组）→ 正文校验拒绝。
#[test]
fn a01_wrong_json_root_is_rejected() {
    let (root, ud, src) = a01_fixture();
    write(&src, "matches.json", "{}");
    let bk = published(root.path(), &src);
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Body { file, .. } if file == "matches.json"),
        "顶层应是数组：{defect:?}"
    );
}

/// WAL 有字节却没有一行合法记录 → 拒绝（不能当空数据恢复成功）。
#[test]
fn a01_wal_without_any_valid_record_is_rejected() {
    let (root, ud, src) = a01_fixture();
    write(&src, "decks.json.wal", "garbage\n{\"op\":\"rem");
    let bk = published(root.path(), &src);
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Body { file, .. } if file == "decks.json.wal"),
        "{defect:?}"
    );
}

/// 战绩快照 / WAL / 归档与卡组库里的记录带本构建不认识的键：校验通过、预览不报坏行，换入后两个存储
/// 照常读入（键丢掉）、可写，压缩写出的战绩快照不再有这些键。
#[test]
fn a01_records_with_unknown_keys_pass_verification_and_stay_usable() {
    use crate::decklib::DeckLibrary;
    use crate::matches::{MatchStore, MatchStoreOptions};
    let (root, ud, src) = a01_fixture();
    write(
        &src,
        "matches.json",
        r#"[{"ts":1,"sourceKey":"m-1","result":"WON","myHero":"HERO_01","futureField":{"x":1}}]"#,
    );
    let wal_line = r#"{"op":"append","futureOpField":1,"rec":{"ts":2,"sourceKey":"m-2","result":"LOST","futureField":2}}"#;
    write(&src, "matches.json.wal", &format!("\n{wal_line}\n"));
    write(
        &src,
        "matches.archive.jsonl",
        "{\"ts\":0,\"sourceKey\":\"m-0\",\"result\":\"TIED\",\"futureField\":3}\n",
    );
    write(
        &src,
        "decks.json",
        r#"[{"id":"a","name":"n","code":"AAEB","futureField":{"x":1}}]"#,
    );
    write(
        &src,
        "decks.json.wal",
        "\n{\"op\":\"put\",\"deck\":{\"id\":\"b\",\"name\":\"m\",\"code\":\"AAEC\",\"futureField\":2}}\n",
    );
    let bk = published(root.path(), &src);
    let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers())
        .expect("校验通过")
        .expect("有内容");
    let preview = prepared.preview();
    assert!(
        preview.skipped_lines.is_empty(),
        "{:?}",
        preview.skipped_lines
    );
    super::stage_restore(prepared).expect("确认");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));

    let clock = crate::clock::Clock::Fixed(1_700_000_000_000);
    let decks = DeckLibrary::open(&ud.join("decks.json"), clock);
    assert_eq!(decks.len(), 2);
    let mut store = MatchStore::open(
        &ud.join("matches.json"),
        MatchStoreOptions {
            clock,
            ..MatchStoreOptions::default()
        },
    );
    assert!(store.issues().is_empty(), "{:?}", store.issues());
    assert_eq!(store.len(), 2);
    assert_eq!(store.archived_count(), 1);
    assert_eq!(store.records()[0].my_hero.as_deref(), Some("HERO_01"));
    assert!(store.set_note("source:m-1", "恢复后改备注").expect("可写"));
    store
        .append_unique(&serde_json::json!({ "ts": 3, "sourceKey": "m-3", "result": "WON" }))
        .expect("可写");
    drop(store);
    let wal = read(&ud, "matches.json.wal").expect("WAL");
    let written: Vec<&str> = wal
        .lines()
        .filter(|l| !l.trim().is_empty() && *l != wal_line)
        .collect();
    assert_eq!(written.len(), 2, "{wal}");
    for line in written {
        assert!(!line.contains("future"), "{line}");
    }
}

/// 读 / 写备份包的 `manifest.json`（测试里改清单用）。
fn manifest_of(bk: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(bk.join("manifest.json")).expect("读清单"))
        .expect("清单是 JSON")
}

fn set_manifest(bk: &Path, manifest: &serde_json::Value) {
    fs::write(bk.join("manifest.json"), manifest.to_string()).expect("写清单");
}

/// 复核缺口 1：合法备份包（真实 `publish_backup`，带回放）里混进一个清单未列的回放文件 → 拒绝
/// （反向清单检查覆盖整树文件），userData 不变、无标记。
#[test]
fn a01_unlisted_tree_file_in_published_backup_is_rejected() {
    let (root, ud, src) = a01_fixture();
    write(&src.join("replays"), "a.log.gz", "gz-a");
    let bk = published(root.path(), &src);
    write(&bk.join("replays"), "x.log.gz", "gz-x");
    let defect = assert_rejected(&bk, &ud);
    assert!(
        matches!(&defect, BackupDefect::Mismatch { file, .. } if file == "replays/x.log.gz"),
        "{defect:?}"
    );
}

/// 复核缺口 2：有摘要的清单漏了某个文件的 `entries` 条目（`files` 仍列着、正文合法）→ 拒绝；
/// 白名单 JSON（`settings.json`）与整树文件（`replays/a.log.gz`）一样。
#[test]
fn a01_staged_file_without_manifest_entry_is_rejected() {
    let (root, ud, src) = a01_fixture();
    write(&src, "settings.json", r#"{"lang":"en-US"}"#);
    write(&src.join("replays"), "a.log.gz", "gz-a");
    let bk = published(root.path(), &src);
    let original = manifest_of(&bk);
    for dropped in ["settings.json", "replays/a.log.gz"] {
        let mut manifest = original.clone();
        let entries = manifest["entries"].as_array_mut().expect("entries 是数组");
        let before = entries.len();
        entries.retain(|e| e["name"].as_str() != Some(dropped));
        assert_eq!(entries.len() + 1, before, "删掉 {dropped} 的条目");
        assert!(!entries.is_empty(), "其余条目还在：仍走有摘要路径");
        assert!(
            manifest["files"]
                .as_array()
                .expect("files 是数组")
                .iter()
                .any(|f| f.as_str() == Some(dropped)),
            "files 仍列着 {dropped}"
        );
        set_manifest(&bk, &manifest);
        let defect = assert_rejected(&bk, &ud);
        assert!(
            matches!(&defect, BackupDefect::Mismatch { file, .. } if file == dropped),
            "{dropped}：{defect:?}"
        );
    }
}

/// 空 `entries` 只出现在空 userData 的备份里：这时 `files` 与暂存也必须为空。`files` 还列着文件，或包里
/// 有会被换入的文件（白名单 / 整树）却一条摘要都没有 → 拒绝。
#[test]
fn a01_empty_entries_must_come_with_nothing_to_restore() {
    let (root, ud, src) = a01_fixture();
    write(&src.join("replays"), "a.log.gz", "gz-a");
    let bk = published(root.path(), &src);
    let original = manifest_of(&bk);
    for files in [original["files"].clone(), json!([])] {
        let mut manifest = original.clone();
        manifest["entries"] = json!([]);
        manifest["files"] = files;
        set_manifest(&bk, &manifest);
        let defect = assert_rejected(&bk, &ud);
        assert!(
            matches!(defect, BackupDefect::Manifest { .. }),
            "{manifest}：{defect:?}"
        );
    }
}

/// 清单里的 `skippedLinks`（发布时跳过的链接）是当前格式的可选键：照常通过、照常换入。
#[test]
fn a01_manifest_with_skipped_links_is_accepted() {
    let (root, ud, src) = a01_fixture();
    let bk = published(root.path(), &src);
    let mut manifest = manifest_of(&bk);
    manifest["skippedLinks"] = json!(["replays/external"]);
    set_manifest(&bk, &manifest);
    stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(read(&ud, "matches.json").as_deref(), Some(r#"[{"ts":1}]"#));
}

/// 旧版明文覆盖页 token 文件不在白名单里：备份不带它；旧包里带着（清单也列着）时恢复既不暂存、
/// 也不换入。
#[test]
fn overlay_token_file_is_neither_backed_up_nor_restored() {
    const TOKEN_FILE: &str = "http-overlay.token";
    let (root, ud, src) = a01_fixture();
    write(&src, TOKEN_FILE, "plaintext-token");
    let bk = published(root.path(), &src);
    assert!(!bk.join(TOKEN_FILE).exists(), "备份不带明文 token");
    write(&bk, TOKEN_FILE, "plaintext-token");
    seal(&bk);
    assert!(manifest_of(&bk)["files"]
        .as_array()
        .expect("files 是数组")
        .iter()
        .any(|f| f.as_str() == Some(TOKEN_FILE)));
    let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers())
        .expect("校验")
        .expect("有内容");
    assert!(
        prepared
            .preview()
            .entries
            .iter()
            .all(|entry| entry.name != TOKEN_FILE),
        "{:?}",
        prepared.preview().entries
    );
    super::stage_restore(prepared).expect("确认");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert!(!ud.join(TOKEN_FILE).exists());
}

/// 旧构建写的 `store-versions.json` 不在白名单里：备份不带它；旧包里带着（清单也列着，版本号再大也一样）时
/// 恢复不核对、不暂存、不换入；userData 里现存的那份也不挪走，原样留着。
#[test]
fn store_versions_file_is_neither_backed_up_nor_restored() {
    const VERSIONS_FILE: &str = "store-versions.json";
    let (root, ud, src) = a01_fixture();
    write(&src, VERSIONS_FILE, r#"{"matches":1}"#);
    let bk = published(root.path(), &src);
    assert!(!bk.join(VERSIONS_FILE).exists(), "备份不带版本文件");
    write(&bk, VERSIONS_FILE, r#"{"matches":99}"#);
    seal(&bk);
    assert!(manifest_of(&bk)["files"]
        .as_array()
        .expect("files 是数组")
        .iter()
        .any(|f| f.as_str() == Some(VERSIONS_FILE)));
    write(&ud, VERSIONS_FILE, r#"{"matches":1}"#);
    let prepared = prepare_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers())
        .expect("校验")
        .expect("有内容");
    let preview = prepared.preview();
    assert!(
        preview
            .entries
            .iter()
            .all(|entry| entry.name != VERSIONS_FILE),
        "{:?}",
        preview.entries
    );
    assert!(
        preview.displaced.iter().all(|name| name != VERSIONS_FILE),
        "{:?}",
        preview.displaced
    );
    super::stage_restore(prepared).expect("确认");
    let RestoreOutcome::Applied { displaced, .. } = apply_pending_restore(&ud).expect("换入")
    else {
        panic!("应已换入");
    };
    assert!(
        displaced.iter().all(|name| name != VERSIONS_FILE),
        "{displaced:?}"
    );
    assert_eq!(
        read(&ud, VERSIONS_FILE).as_deref(),
        Some(r#"{"matches":1}"#)
    );
}

/// 启动时补扫：备份目录下不属于本进程、已超龄的暂存目录 `.hearthmate-backup-<pid>-<ms>.tmp`，
/// 以及两处的删除残留 `.hm-deleting-*`；本进程的与未超龄的暂存目录不动。
#[test]
fn startup_sweeps_stale_backup_staging_and_tombs() {
    use super::super::backup::backup_staging_dir;
    let (_root, ud, _bk) = fixture();
    let parent = backups_dir(&ud);
    let stale = backup_staging_dir(&parent, u32::MAX, 1);
    let own = backup_staging_dir(&parent, std::process::id(), 1);
    let fresh = backup_staging_dir(&parent, u32::MAX, crate::clock::system_now_ms());
    let tombs = [
        parent.join(".hm-deleting-hearthmate-backup-x-1"),
        ud.join(".hm-deleting-.restore-staging-1"),
    ];
    for dir in [&stale, &own, &fresh].into_iter().chain(&tombs) {
        write(dir, "matches.json", "[]");
    }
    assert_eq!(
        apply_pending_restore(&ud).expect("启动"),
        RestoreOutcome::Nothing
    );
    assert!(!stale.exists(), "超龄的他进程暂存目录已补删");
    for tomb in &tombs {
        assert!(!tomb.exists(), "{}", tomb.display());
    }
    assert!(own.exists() && fresh.exists());
}

/// 没有待换入标记时（启动只在这种情况下扫），超龄的暂存槽与预览目录是残留，补删且不留
/// `.hm-deleting-*`；未超龄的不动。
#[test]
fn stale_staging_slots_and_preview_are_swept() {
    let (_root, ud, _bk) = fixture();
    let dirs = [
        ud.join(RESTORE_PREVIEW_DIR),
        ud.join(RESTORE_STAGING_DIR),
        ud.join(RESTORE_STAGING_NEXT_DIR),
    ];
    for dir in &dirs {
        write(dir, "matches.json", "[]");
    }
    let now = crate::clock::system_now_ms();
    sweep_stale_restore_dirs(&ud, now);
    assert!(dirs.iter().all(|dir| dir.exists()), "未超龄的不动");
    sweep_stale_restore_dirs(&ud, now + 2 * STALE_TEMP_MAX_AGE_MS);
    assert!(dirs.iter().all(|dir| !dir.exists()), "超龄的补删");
    assert!(fs::read_dir(&ud)
        .expect("读目录")
        .flatten()
        .all(|e| !e.file_name().to_string_lossy().starts_with(".hm-deleting-")));
}

/// 回归：带回放的真实备份（`publish_backup` 给每个白名单 / 整树文件都写摘要）→ 全部核过摘要、通过并换入。
#[test]
fn a01_published_backup_with_replays_is_verified_and_applied() {
    let (root, ud, src) = a01_fixture();
    write(&src.join("replays"), "a.log.gz", "gz-a");
    let bk = published(root.path(), &src);
    let files: Vec<String> = ["matches.json", "decks.json", "decks.json.wal", "arena.json"]
        .map(str::to_string)
        .to_vec();
    let trees: Vec<String> = ["replays/a.log.gz", "skins/a/bg.png"]
        .map(str::to_string)
        .to_vec();
    let verdict = verify_staged_backup(
        &bk,
        &bk,
        &BACKUP_USER_DATA_FILES,
        &files,
        &trees,
        &checkers(),
    )
    .expect("真实备份通过");
    assert_eq!(verdict.digests_checked, files.len() + trees.len());
    let staged = stage_restore(&BACKUP_USER_DATA_FILES, &bk, &ud, &checkers()).expect("暂存");
    assert!(staged.contains(&"replays".to_string()), "{staged:?}");
    assert!(staged.contains(&"skins".to_string()), "{staged:?}");
    assert!(matches!(
        apply_pending_restore(&ud).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert_eq!(read(&ud, "matches.json").as_deref(), Some(r#"[{"ts":1}]"#));
    assert_eq!(
        read(&ud.join("replays"), "a.log.gz").as_deref(),
        Some("gz-a")
    );
}
