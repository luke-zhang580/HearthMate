//! 集成组的凭据与 HTTP 错误说明、云统计，以及内存读取与炉石窗口行；带设置锚点的 OBS、Twitch、HTTP 和令牌行留在父模块。

use super::*;

/* ───────────────────────────── 集成组 ───────────────────────────── */

/// 密钥问题行属于哪个集成（选文案键用）。
#[derive(Debug, Clone, Copy)]
pub(super) enum SecretOwner {
    Obs,
    Twitch,
}

/// 密钥问题的文案键。键名逐个写成字面量：拼出来的键 i18n 审计认不到，会被报成未引用，误删就显示裸键。
pub(super) fn secret_issue_text(issue: SecretIssueKind, owner: SecretOwner) -> UiText {
    k(match (owner, issue) {
        (SecretOwner::Obs, SecretIssueKind::Missing) => "status.obsSecretIssue.missing",
        (SecretOwner::Obs, SecretIssueKind::BackendError) => "status.obsSecretIssue.backendError",
        (SecretOwner::Twitch, SecretIssueKind::Missing) => "status.twitchSecretIssue.missing",
        (SecretOwner::Twitch, SecretIssueKind::BackendError) => {
            "status.twitchSecretIssue.backendError"
        }
    })
}

/// 浏览器源启动失败的那句：端口被占说出端口（系统原文进悬停提示），其余复述系统原文。
pub(super) fn http_overlay_failed_line(err: &HttpOverlayErrorVM) -> Line {
    let detail = UiText::raw(err.detail.as_str());
    match (err.kind, err.port) {
        (HttpOverlayErrorKind::PortInUse, Some(port)) => Line::new(
            StatusTone::Err,
            UiText::with_vars(
                "status.httpOverlay.reason.portInUse",
                [("port", UiText::raw(port.to_string()))],
            ),
        )
        .tip((!err.detail.is_empty()).then_some(detail)),
        _ => Line::new(
            StatusTone::Err,
            UiText::with_vars("status.httpOverlay.reason.other", [("detail", detail)]),
        ),
    }
}

/// 云端数据行（`app.ts` + `ui/statusRows.ts` 的 `renderCloudStatsRow`，D-04 / IR2-G-02）：
/// 降级 info → 只有过期缓存 warn → 有时钟 ok → 拉取中 warn；关闭收起。
pub(super) fn cloud_line(input: &StatusInput<'_>) -> Option<Line> {
    if !input.flags.cloud_stats_enabled {
        return None;
    }
    let hs = input.hs;
    if input.cloud_degraded {
        return Some(Line::new(StatusTone::Info, k("status.cloudStats.degraded")));
    }
    if let (Some(stale), None) = (hs.cloud_stats_stale_at, hs.cloud_stats_fetched_at) {
        return Some(Line::new(
            StatusTone::Warn,
            UiText::with_vars("status.cloudStats.stale", [("t", local_time(stale))]),
        ));
    }
    // `cloudStatusClock`（`panel.ts`）：源自报 > 0 优先，否则本地抓取 > 0
    let clock = hs
        .cloud_stats_updated_at
        .filter(|t| *t > 0)
        .or(hs.cloud_stats_fetched_at.filter(|t| *t > 0));
    Some(match clock {
        Some(t) => Line::new(
            StatusTone::Ok,
            UiText::with_vars("status.cloudStats.on", [("t", local_time(t))]),
        ),
        None => Line::new(StatusTone::Warn, k("status.cloudStats.pending")),
    })
}

/// 侧车读到的 SceneMgr.Mode 编号 → `scene.*` 后缀（`app.ts` 的 `MEM_SCENE_NAMES`）；认不出的不上屏。
pub(super) fn mem_scene_name(scene: Option<i64>) -> Option<&'static str> {
    Some(match scene? {
        1 => "STARTUP",
        2 => "LOGIN",
        3 => "HUB",
        4 => "GAMEPLAY",
        5 => "COLLECTIONMANAGER",
        6 => "PACKOPENING",
        7 => "TOURNAMENT",
        8 => "FRIENDLY",
        10 => "DRAFT",
        13 => "ADVENTURE",
        16 => "BACON",
        _ => return None,
    })
}

pub(super) fn rank_tier_key(tier: RankTier) -> &'static str {
    match tier {
        RankTier::Bronze => "rank.bronze",
        RankTier::Silver => "rank.silver",
        RankTier::Gold => "rank.gold",
        RankTier::Platinum => "rank.platinum",
        RankTier::Diamond => "rank.diamond",
    }
}

/// 单个段位（`ui/rankText.ts` 的 `rankText`）：`钻石 5` / `传说 #1234`；可读段位口径复用
/// w2-host-matches 的 [`hm_core::rank::rank_label`]（= TS `rankMedalParts`，IR2-C-01；WP-2C W3 从 hm-data 下沉）。
pub(super) fn rank_text(medal: &RankMedal) -> Option<UiText> {
    let label = hm_core::rank::rank_label(medal)?;
    match (label.legend, label.tier, label.n) {
        (Some(legend), _, _) => Some(UiText::join(
            vec![k("slice.legend"), UiText::raw(format!("#{legend}"))],
            " ",
        )),
        (None, Some(tier), Some(n)) => {
            Some(UiText::join(vec![k(rank_tier_key(tier)), num(n)], " "))
        }
        _ => None,
    }
}

/// 标准 / 狂野两档（`ui/rankText.ts` 的 `rankDetailText`）：`标准 钻石 5 / 狂野 传说 #1234`。
pub(super) fn rank_detail_text(detail: Option<&RankDetail>) -> Option<UiText> {
    let detail = detail?;
    let parts: Vec<UiText> = [
        ("ft.FT_STANDARD", detail.standard.as_ref()),
        ("ft.FT_WILD", detail.wild.as_ref()),
    ]
    .into_iter()
    .filter_map(|(ft, medal)| rank_text(medal?).map(|text| UiText::join(vec![k(ft), text], " ")))
    .collect();
    (!parts.is_empty()).then(|| UiText::join(parts, " / "))
}

/// 内存行里的战棋分（`ui/sessionStrip.ts` 的 `memBgRatingText`，IR-B-06）：Duo 局读 Duo 分，其余读单人分。
pub(super) fn mem_bg_rating_text(mr: &MemReaderVM, game_type: Option<&str>) -> Option<UiText> {
    if hm_contract::game_type::is_battlegrounds_duo(game_type) {
        mr.bg_duos_rating
            .map(|n| UiText::with_vars("status.memReader.bgDuosRating", [("n", num(n))]))
    } else {
        mr.bg_rating
            .map(|n| UiText::with_vars("status.memReader.bgRating", [("n", num(n))]))
    }
}

/// 内存侧车行（`app.ts`）：未读到 / 权限被拒 / 未附加 warn +「重试」；附加正常时告警短因排在段位之前，
/// 偏移可疑给「关于」。
pub(super) fn mem_line(input: &StatusInput<'_>) -> Option<Line> {
    if !input.flags.memory_reader_enabled {
        return None;
    }
    let retry = || act(StatusActionKind::RetryMemoryReader, "act.retry");
    let Some(mr) = input.hs.mem_reader.as_ref() else {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.pending")).act(retry()));
    };
    if flag_on(mr.access_denied) {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.accessDenied")).act(retry()));
    }
    if !mr.attached {
        return Some(Line::new(StatusTone::Warn, k(mem_detached_key(input.hs))).act(retry()));
    }
    Some(mem_attached_line(input.hs, mr, input.game))
}

/// 侧车未附加的说法看炉石进程（与 `#st-process` 同一份事实）：在跑 = 等它加载完，确认没在跑 = 炉石未运行；
/// 进程探测失败时不知道在不在跑，只说未附加。
pub(super) fn mem_detached_key(hs: &HsVM) -> &'static str {
    if hs.process_running {
        "status.memReader.detachedLoading"
    } else if flag_on(hs.process_detection_error) {
        "status.memReader.detached"
    } else {
        "status.memReader.detachedNoGame"
    }
}

pub(super) fn mem_attached_line(hs: &HsVM, mr: &MemReaderVM, game: &GameVM) -> Line {
    let suspect = flag_on(mr.offsets_suspect);
    let miss = mr.arena_miss.as_deref().filter(|m| !m.is_empty());
    let mut bits = vec![k("status.memReader.attached")];
    if suspect {
        bits.push(k(if hs.update_source_configured {
            "status.memReader.offsetsSuspect"
        } else {
            "status.memReader.offsetsSuspectNoSource"
        }));
    }
    if miss.is_some() {
        bits.push(k("status.memReader.arenaMiss"));
    }
    if let Some(rank) = rank_detail_text(mr.rank_detail.as_ref()) {
        bits.push(rank);
    }
    if let Some(rating) = mem_bg_rating_text(mr, game.game_type.as_deref()) {
        bits.push(rating);
    }
    let tone = if suspect || miss.is_some() {
        StatusTone::Warn
    } else {
        StatusTone::Ok
    };
    let mut line = Line::new(tone, UiText::join(bits, " · "));
    if suspect {
        line = line.act(act(StatusActionKind::OpenAbout, "act.about"));
    }
    // 悬停：与日志不一致的内存场景（按译名）/ 场景编号 / 选秀诊断串
    let mut diag = Vec::new();
    if let Some(name) =
        mem_scene_name(mr.scene).filter(|name| *name != hs.scene.as_deref().unwrap_or(""))
    {
        diag.push(UiText::with_vars(
            "status.memReader.scene",
            [("scene", scene_label(name))],
        ));
    }
    if let Some(scene) = mr.scene {
        diag.push(UiText::raw(format!("scene={scene}")));
    }
    if let Some(miss) = miss {
        diag.push(UiText::raw(miss));
    }
    line.tip((!diag.is_empty()).then(|| UiText::join(diag, "\n")))
}

/// 窗口模式 → （文案键, 悬停里的线上原值）（`app.ts` 的 `hsWindowModeKey`）；模式不知道时 `None`。
pub(super) fn hs_window_mode(mode: Option<HsWindowMode>) -> Option<(&'static str, &'static str)> {
    match mode? {
        HsWindowMode::Windowed => Some(("status.hsWindow.mode.windowed", "windowed")),
        HsWindowMode::Borderless => Some(("status.hsWindow.mode.borderless", "borderless")),
        HsWindowMode::Fullscreen => Some(("status.hsWindow.mode.fullscreen", "fullscreen")),
        HsWindowMode::Unknown => None,
    }
}

/// 跟窗行（`app.ts`，M2 / O4 / IR-H2-07）。
pub(super) fn hs_window_line(input: &StatusInput<'_>) -> Option<Line> {
    let f = input.flags;
    let win = input.hs.hs_window.as_ref();
    if !f.overlay_enabled {
        return None;
    }
    let Some(win) = win else {
        return Some(Line::new(StatusTone::Warn, k("status.hsWindow.untracked")));
    };
    if win.mode == Some(HsWindowMode::Fullscreen) {
        return Some(Line::new(StatusTone::Err, k("status.hsWindow.fullscreen")));
    }
    if flag_on(win.minimized) {
        return Some(Line::new(StatusTone::Warn, k("status.hsWindow.minimized")));
    }
    if win.foreground == Some(false) {
        return Some(Line::new(StatusTone::Warn, k("status.hsWindow.background")));
    }
    let w = UiText::raw(win.client.width.to_string());
    let h = UiText::raw(win.client.height.to_string());
    Some(match hs_window_mode(win.mode) {
        Some((key, name)) => Line::new(
            StatusTone::Ok,
            UiText::with_vars(
                "status.hsWindow.tracking",
                [("mode", k(key)), ("w", w), ("h", h)],
            ),
        )
        .tip(Some(UiText::raw(format!("mode={name}")))),
        None => Line::new(
            StatusTone::Ok,
            UiText::with_vars("status.hsWindow.trackingNoMode", [("w", w), ("h", h)]),
        ),
    })
}

/// 侧车牌集帧计数（`app.ts` + `arenaDeckFrameStatsText`，IR2-G-21）：只在专家模式、
/// 侧车开着且有数据时露出；帧数降序（稳定）、`键×帧数` 以 ` · ` 连接，info。
pub(super) fn mem_arena_line(input: &StatusInput<'_>, s: &StatusPageSettings) -> Option<Line> {
    if !(input.flags.memory_reader_enabled && s.ui_mode == UiMode::Expert) {
        return None;
    }
    let stats = input
        .hs
        .mem_reader
        .as_ref()?
        .arena_deck_frame_stats
        .as_ref()?;
    let mut entries: Vec<(&String, i64)> = stats.iter().map(|(key, v)| (key, v.frames)).collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    let text = entries
        .iter()
        .map(|(key, frames)| format!("{key}×{frames}"))
        .collect::<Vec<_>>()
        .join(" · ");
    (!text.is_empty()).then(|| Line::new(StatusTone::Info, UiText::raw(text)))
}
