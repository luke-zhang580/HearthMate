//! 数据组的行：卡库、更新、存档问题、待写战绩、常驻循环、衍生关系、追赶、日志摄入、本地玩家、恢复与原型库。

use super::*;

/* ───────────────────────────── 数据组 ───────────────────────────── */

/// `#st-cards`（`app.ts`）：就绪走 [`cards_ready_row`]，下载中 info，失败 err +「重试」，未开始 info。
pub(super) fn cards_line(db: &CardsDbVM) -> Line {
    match db.status {
        CardsDbStatus::Ready => {
            let (text, tone, refresh) = cards_ready_row(db);
            let line = Line::new(tone, text).tip(err_tip(db.error.as_ref()));
            if refresh {
                line.act(act(StatusActionKind::RefreshCards, "act.refreshNow"))
            } else {
                line
            }
        }
        CardsDbStatus::Downloading => Line::new(StatusTone::Info, cards_downloading_text(db)),
        CardsDbStatus::Error => Line::new(
            StatusTone::Err,
            cards_error_text(db.error.as_ref(), err_text),
        )
        .act(act(StatusActionKind::RefreshCards, "act.retry"))
        .tip(err_tip(db.error.as_ref())),
        CardsDbStatus::Idle => Line::new(StatusTone::Info, k("cards.idle")),
    }
}

/// 卡库加载失败的一句：宿主给了原因就接短因（`short` 选状态行 / 引导步骤的短因口径），没有原因只说失败。
pub(crate) fn cards_error_text(
    error: Option<&HostErrorVM>,
    short: fn(&HostErrorVM) -> UiText,
) -> UiText {
    match error {
        Some(err) => UiText::with_vars("cards.error", [("err", short(err))]),
        None => k("cards.errorNoDetail"),
    }
}

/// 卡库就绪时的状态行（`ui/cardsStatus.ts` 的 `cardsReadyRow`，IR-C-09 ③ / IR-E-13 / IR2-E-18）：
/// 文案、档位、要不要「立即刷新」。原因按类别写短因。落后于游戏时写「游戏 N / 卡库 M」，卡库 build
/// 不知道时只写游戏 build。
pub(super) fn cards_ready_row(db: &CardsDbVM) -> (UiText, StatusTone, bool) {
    let err = db.error.as_ref().map(err_text);
    let next = db.catchup_next_at.filter(|t| *t != 0).map(|t| {
        UiText::with_vars(
            "cards.nextCheck",
            [("time", UiText::localized(UiTextFormat::Clock, t as f64))],
        )
    });
    let with_next = |main: UiText| match next.clone() {
        Some(next) => UiText::join(vec![main, next], ""),
        None => main,
    };
    if let Some(game) = db.game_build.filter(|b| *b != 0) {
        let mut builds = vec![UiText::with_vars("cards.buildGame", [("n", num(game))])];
        if let Some(build) = db.build {
            builds.push(UiText::with_vars("cards.buildCards", [("n", num(build))]));
        }
        let builds = UiText::join(builds, " / ");
        let vars = |err: Option<UiText>| {
            let mut vars = vec![("count", num(db.count)), ("builds", builds.clone())];
            if let Some(err) = err {
                vars.push(("err", err));
            }
            vars
        };
        if let Some(err) = err {
            return (
                with_next(UiText::with_vars("cards.behindGameFailed", vars(Some(err)))),
                StatusTone::Warn,
                true,
            );
        }
        let Some(latest) = db.latest_build else {
            // 落后且连不上数据源：数据降级，至少 warn（IR2-E-18）
            return (
                with_next(UiText::with_vars("cards.behindGameOffline", vars(None))),
                StatusTone::Warn,
                true,
            );
        };
        if db.build.is_some_and(|build| latest <= build) {
            return (
                with_next(UiText::with_vars("cards.behindGameWaiting", vars(None))),
                StatusTone::Info,
                true,
            );
        }
        return (
            UiText::with_vars("cards.behindGame", vars(None)),
            StatusTone::Info,
            false,
        );
    }
    if let Some(err) = err {
        return (
            UiText::plural(
                "cards.readyWithError",
                db.count,
                [
                    ("count", num(db.count)),
                    ("locale", UiText::raw(db.locale.as_str())),
                    ("err", err),
                ],
            ),
            StatusTone::Warn,
            true,
        );
    }
    (
        UiText::with_vars(
            "cards.ready",
            [
                ("count", num(db.count)),
                ("locale", UiText::raw(db.locale.as_str())),
            ],
        ),
        StatusTone::Ok,
        false,
    )
}

/// 卡库下载在途（`ui/cardsStatus.ts` 的 `cardsDownloadingText`）：真实字节 + 可算时的百分比。
pub(crate) fn cards_downloading_text(db: &CardsDbVM) -> UiText {
    let Some(received) = db.downloaded_bytes else {
        return k("cards.downloading");
    };
    let received_text = UiText::localized(UiTextFormat::Bytes, received as f64);
    match db.total_bytes.filter(|t| *t > 0) {
        None => UiText::with_vars("cards.downloadingBytes", [("received", received_text)]),
        Some(total) => {
            let percent = ((received as f64 / total as f64) * 100.0)
                .floor()
                .clamp(0.0, 100.0);
            UiText::with_vars(
                "cards.downloadingProgress",
                [
                    ("received", received_text),
                    (
                        "total",
                        UiText::localized(UiTextFormat::Bytes, total as f64),
                    ),
                    ("percent", UiText::raw(percent.to_string())),
                ],
            )
        }
    }
}

/// `#st-update`（`app.ts`）：有新版本才露出，info。
pub(super) fn update_line(hs: &HsVM) -> Option<Line> {
    hs.update_available
        .as_deref()
        .filter(|v| !v.is_empty())
        .map(|v| {
            Line::new(
                StatusTone::Info,
                UiText::with_vars("status.updateAvailable", [("v", UiText::raw(v))]),
            )
        })
}

/// `#st-store`（`app.ts`）：各条按 `list.sepClause` 连起来，err +「打开备份目录」；原文进悬停。
pub(super) fn store_line(hs: &HsVM) -> Option<Line> {
    let issues = hs.store_issues.as_deref().filter(|v| !v.is_empty())?;
    let details: Vec<String> = issues.iter().filter_map(store_issue_tip).collect();
    let joined = details.join("\n");
    let mut line = Line::new(
        StatusTone::Err,
        UiText::join_key(
            issues.iter().map(store_issue_text).collect(),
            "list.sepClause",
        ),
    );
    if issues.iter().any(|issue| issue.store != StoreKind::Config) {
        line = line.act(act(StatusActionKind::OpenBackups, "act.openBackup"));
    }
    // 配置文件就在用户数据目录，没有备份可看
    if issues.iter().any(|issue| issue.store == StoreKind::Config) {
        line = line.act(act(StatusActionKind::OpenDataDir, "act.openDataDir"));
    }
    Some(line.tip(tip_of(Some(joined.as_str()))))
}

/// `StoreKind` 的线上字面量（`status.store.<store>` 的后缀）。
pub(super) fn store_kind_name(store: StoreKind) -> &'static str {
    match store {
        StoreKind::Matches => "matches",
        StoreKind::Decks => "decks",
        StoreKind::Quality => "quality",
        StoreKind::Arena => "arena",
        StoreKind::Settings => "settings",
        StoreKind::Restore => "restore",
        StoreKind::Config => "config",
    }
}

/// 一条存档问题的悬停原文：「位置 / 标记: 系统原文」，缺哪半写哪半。
pub(super) fn store_issue_tip(issue: &StoreIssue) -> Option<String> {
    let detail = issue.detail.as_deref().filter(|d| !d.is_empty());
    let error = issue
        .error
        .as_ref()
        .map(|e| e.detail.as_str())
        .filter(|d| !d.is_empty());
    match (detail, error) {
        (Some(detail), Some(error)) => Some(format!("{detail}: {error}")),
        (one, other) => one.or(other).map(str::to_string),
    }
}

/// `storeIssueText`（`app.ts`）：`{detail}` 优先按 `error` 的类别取短因，没有 `error` 时才按 `detail` 原文兜底。
pub(super) fn store_issue_text(issue: &StoreIssue) -> UiText {
    let detail = issue.detail.as_deref().unwrap_or("");
    let reason = issue
        .error
        .as_ref()
        .map_or_else(|| user_err(detail), err_text);
    let mut vars = vec![
        (
            "store",
            k(&format!("status.store.{}", store_kind_name(issue.store))),
        ),
        ("backup", UiText::raw(issue.backup.as_deref().unwrap_or(""))),
        ("dropped", num(issue.dropped.unwrap_or(0))),
        ("total", num(issue.total.unwrap_or(0))),
        ("detail", reason),
    ];
    // IR-C-06：用户可编辑的配置文件不是 UTF-8——已有损读入，不是拒写
    if let Some(file) = detail.strip_prefix("invalid-utf8:") {
        vars.push(("file", UiText::raw(js_trim(file))));
        return UiText::with_vars("status.storeIssue.invalidUtf8", vars);
    }
    // 用户可编辑的配置文件不是合法 JSON——已改用随包数据；解析报错是英文，只进悬停，不当 `{detail}`
    if let Some(rest) = detail.strip_prefix("invalid-json:") {
        let file = rest.split_once(": ").map_or(rest, |(file, _)| file);
        vars.retain(|(name, _)| *name != "detail");
        vars.push(("file", UiText::raw(js_trim(file))));
        return UiText::with_vars("status.storeIssue.invalidJson", vars);
    }
    let key = match issue.kind {
        StoreIssueKind::Corrupt if !text_on(issue.backup.as_deref()) => {
            "status.storeIssue.corruptNoBackup"
        }
        StoreIssueKind::Corrupt if issue.dropped.is_some() => "status.storeIssue.corruptElements",
        StoreIssueKind::Corrupt => "status.storeIssue.corrupt",
        // B4-01：归档读失败不拒写，只是「含归档」的视图暂缺归档记录
        StoreIssueKind::ReadError if detail == "archive" => "status.storeIssue.archiveReadError",
        // 配置文件读不了时已改用随包数据或缺省值，应用本来也不写这些文件，不能说成拒写
        StoreIssueKind::ReadError if issue.store == StoreKind::Config => {
            "status.storeIssue.configReadError"
        }
        StoreIssueKind::ReadError => "status.storeIssue.readError",
        StoreIssueKind::ArchiveFailed => "status.storeIssue.archiveFailed",
        StoreIssueKind::PersistFailed if issue.store == StoreKind::Restore => {
            "status.storeIssue.restoreFailed"
        }
        StoreIssueKind::PersistFailed => "status.storeIssue.persistFailed",
    };
    UiText::with_vars(key, vars)
}

/// `#st-pending-matches`（`app.ts`，T-02）：有挂起才露出；永久失败 / spill 异常 err，其余 warn。
///
/// C8：本次运行有对局没能保存（`hs.lostMatches`）时同一行也露出（err），句末接「本次运行有 N 局没能保存」；
/// 只有这一句（重试队列空着，丢在投递 panic 上）时动作是导出诊断包（详情在日志里），同追踪线程行。
pub(super) fn pending_matches_line(hs: &HsVM) -> Option<Line> {
    let lost_at = hs
        .lost_matches
        .as_ref()
        .filter(|l| l.count > 0 && l.last_at > 0)
        .map(|l| {
            UiText::with_vars(
                "status.lostMatchesLastAt",
                [("time", local_time(l.last_at))],
            )
        });
    let lost = hs
        .lost_matches
        .as_ref()
        .filter(|l| l.count > 0)
        .map(|l| UiText::plural("status.lostMatches", l.count, no_vars()));
    let Some(p) = hs.pending_match_writes.as_ref() else {
        return lost.map(|text| {
            Line::new(StatusTone::Err, text)
                .act(diagnostics_act())
                .tip(lost_at)
        });
    };
    let detail = UiText::with_vars(
        "status.pendingMatchesDetail",
        [("retrying", num(p.retrying)), ("failed", num(p.failed))],
    );
    let spill = p.spill_error.as_ref();
    let mut parts = vec![detail];
    if let Some(err) = spill {
        parts.push(UiText::with_vars(
            "status.pendingMatchesSpillError",
            [("err", err_text(err))],
        ));
    }
    let tone = if p.failed != 0 || spill.is_some() || lost.is_some() {
        StatusTone::Err
    } else {
        StatusTone::Warn
    };
    parts.extend(lost);
    let text = if parts.len() == 1 {
        parts.remove(0)
    } else {
        UiText::join(parts, "; ")
    };
    Some(
        Line::new(tone, text)
            .act(act(StatusActionKind::OpenDataDir, "act.openDataDir"))
            .tip(match (err_tip(spill), lost_at) {
                (Some(spill), Some(last)) => Some(UiText::join(vec![spill, last], "; ")),
                (spill, last) => spill.or(last),
            }),
    )
}

/// `#st-loops`（`ui/statusRows.ts` 的 `renderLoopHealthRow`，AR-05；动作 `app.ts`）。
pub(super) fn loops_line(hs: &HsVM) -> Option<Line> {
    let restarts = hs.loop_health.as_ref().map_or(0, |l| l.restarts);
    (restarts > 0).then(|| {
        Line::new(
            StatusTone::Warn,
            UiText::plural("status.loopRestarts", restarts, no_vars()),
        )
        .act(diagnostics_act())
    })
}

/// 衍生关系失败的诊断串（`app.ts`）：原文 + 有页码时的尾注。
pub(super) fn related_error_text(e: &CardsDbRelatedError) -> UiText {
    match e.page {
        Some(page) => UiText::join(
            vec![
                UiText::raw(e.message.as_str()),
                UiText::with_vars(
                    "cards.relatedErrorExtra",
                    [
                        ("page", num(page)),
                        ("attempts", num(e.attempts.unwrap_or(1))),
                    ],
                ),
            ],
            "",
        ),
        None => UiText::raw(e.message.as_str()),
    }
}

/// 冷启动追赶进度：过程提示，info。总量未知（`bytes_total <= 0`）时只写阶段，不写 MB 与百分比。
pub(super) fn catchup_line(hs: &HsVM) -> Option<Line> {
    let c = hs.catchup.as_ref()?;
    let phase = k(match c.phase {
        CatchupPhase::Scan => "status.catchup.scan",
        CatchupPhase::Replay => "status.catchup.replay",
    });
    let total = c.bytes_total;
    if total <= 0 {
        return Some(Line::new(
            StatusTone::Info,
            UiText::with_vars("status.catchup.preparing", [("phase", phase)]),
        ));
    }
    let pct = ((c.bytes_done as f64 / total as f64) * 100.0)
        .floor()
        .min(100.0);
    Some(Line::new(
        StatusTone::Info,
        UiText::with_vars(
            "status.catchup.progress",
            [
                ("phase", phase),
                ("done", UiText::raw(mb_text(c.bytes_done))),
                ("total", UiText::raw(mb_text(total))),
                ("pct", UiText::raw(pct.to_string())),
            ],
        ),
    ))
}

/// 一条日志摄入故障（`ui/hostIssues.ts` 的 `ingestIssueText`）：七句都带计数，走复数。
/// 每个分支都以字面键调 `UiText::plural`：i18n 审计按调用点认 `<键>.one` 等复数变体（r15b NEW-ci-03）。
pub(super) fn ingest_issue_text(issue: &IngestIssue) -> UiText {
    let n = issue.n;
    let file = [("file", UiText::raw(issue.file.as_str()))];
    match issue.kind {
        IngestIssueKind::CatchupSkipped => UiText::plural("status.ingest.catchupSkipped", n, file),
        IngestIssueKind::ReadFailing => UiText::plural("status.ingest.readFailing", n, file),
        IngestIssueKind::ParseErrors => UiText::plural("status.ingest.parseErrors", n, file),
        IngestIssueKind::PowerSilent => UiText::plural("status.ingest.powerSilent", n, file),
        IngestIssueKind::ArenaDropped => UiText::plural("status.ingest.arenaDropped", n, file),
        IngestIssueKind::LinesSkipped => UiText::plural("status.ingest.linesSkipped", n, file),
        IngestIssueKind::TruncatedMidGame => {
            UiText::plural("status.ingest.truncatedMidGame", n, file)
        }
    }
}

/// 日志摄入行（`app.ts` + `ui/hostIssues.ts` 的 `ingestText` / `ingestTip`，IR-E-05）。
pub(super) fn ingest_line(hs: &HsVM) -> Option<Line> {
    let issues = hs.log_ingest_issues.as_deref().unwrap_or(&[]);
    let raw = hs.log_ingest_error.as_deref().unwrap_or("");
    let err = if !issues.is_empty() {
        UiText::join_key(
            issues.iter().map(ingest_issue_text).collect(),
            "list.sepClause",
        )
    } else if !raw.is_empty() {
        k("status.ingest.unknown")
    } else {
        return None;
    };
    // 悬停：宿主诊断串 + 各条 detail（已含在诊断串里的不重复）
    let mut tips = Vec::new();
    if !raw.is_empty() {
        tips.push(UiText::raw(raw));
    }
    for detail in issues
        .iter()
        .filter_map(|issue| issue.detail.as_deref())
        .filter(|d| !d.is_empty() && !raw.contains(d))
    {
        tips.push(UiText::raw(detail));
    }
    Some(
        Line::new(
            StatusTone::Err,
            UiText::with_vars("status.logIngestError", [("err", err)]),
        )
        .act(diagnostics_act())
        .tip((!tips.is_empty()).then(|| UiText::join(tips, "\n"))),
    )
}

/// 本地玩家未识别（`app.ts`，L-23）：unknown +「了解原因」。
pub(super) fn local_unresolved_line(game: &GameVM) -> Option<Line> {
    flag_on(game.local_unresolved).then(|| {
        Line::new(StatusTone::Unknown, k("overlay.localUnresolved")).act(StatusActionVM {
            kind: StatusActionKind::Explain,
            label_key: "act.why".to_string(),
            anchor: None,
            message_key: Some("status.localUnresolved.why".to_string()),
        })
    })
}

/// 「从备份恢复」结论行（`ui/statusRows.ts` 的 `renderRestoreRow`，IR2-E-09；动作 `app.ts`）：
/// 延期 / 丢弃 warn、失败 err；成功只 toast 不占行。行上的 `{error}` 按类别取短因，原文进悬停。
pub(super) fn restore_line(hs: &HsVM) -> Option<Line> {
    let notice = hs
        .restore_notice
        .as_ref()
        .filter(|n| n.kind != RestoreNoticeKind::Applied)?;
    let error = notice.error.as_ref();
    let vars = [
        ("n", num(notice.attempts)),
        ("error", error.map_or_else(|| UiText::raw(""), err_text)),
    ];
    let (key, tone) = match notice.kind {
        RestoreNoticeKind::Failed => ("status.restoreNotice.failed", StatusTone::Err),
        RestoreNoticeKind::Deferred => ("status.restoreNotice.deferred", StatusTone::Warn),
        RestoreNoticeKind::Discarded | RestoreNoticeKind::Applied => {
            ("status.restoreNotice.discarded", StatusTone::Warn)
        }
    };
    Some(
        Line::new(tone, UiText::with_vars(key, vars))
            .act(act(StatusActionKind::OpenBackups, "act.openBackup"))
            .tip(err_tip(error)),
    )
}

/// 原型库行（`ui/statusRows.ts` 的 `renderArchetypesRow`，D12；动作 `app.ts`）：过期才露出，
/// 补丁号不知道时不写补丁号那半句。
pub(super) fn archetypes_line(input: &StatusInput<'_>) -> Option<Line> {
    input.archetypes_stale.then(|| {
        let patch = input
            .archetypes_patch
            .map(js_trim)
            .filter(|p| !p.is_empty());
        let text = match patch {
            Some(patch) => {
                UiText::with_vars("status.archetypes.stale", [("p", UiText::raw(patch))])
            }
            None => k("status.archetypes.staleNoPatch"),
        };
        Line::new(StatusTone::Warn, text)
            .act(act(StatusActionKind::OpenArchetypes, "act.archetypes"))
    })
}
