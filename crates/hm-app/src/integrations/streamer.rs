//! 主播模式脱敏（`src/main/streamerMode.ts` + `src/shared/streamer.ts`）。
//!
//! 纯函数，无 IO、无 tokio。只在 `streamerMode` 开启时由广播出口
//! （`buildState` / `get-matches`）对**下发副本**做选择性替换，
//! **不改动 tracker / MatchStore 的底层数据**，关掉开关原名自然恢复。
//!
//! # 与 TS 的一点形状差异
//!
//! TS 的 `maskOpponentNames<T extends MaskableState>(state, labels): T` 返回替换过的浅拷贝，
//! 靠结构类型约束只碰 `opp` 与 `bg` 两个分支。Rust 没有结构类型，逐字照搬会退化成
//! 一堆 trait 样板；这里改成对**已经是广播副本**的 [`hm_core::types::AppState`] 就地替换：
//!
//! ```text
//! TS:   const out = maskOpponentNames(state, labels);   // state 不变
//! Rust: let mut out = state.clone(); mask_opponent_names(&mut out, &labels);
//! ```
//!
//! 语义等价（调用方本来就持有一份要发出去的副本），且省掉一次全量深拷贝。
//! 「入参不被修改」这条 TS 不变式在 Rust 里由 `&mut` 的所有权规则替代：
//! 底层数据是 `&`，只有副本是 `&mut`。

use hm_core::types::{AppState, MatchRecord};

/* ═══════════════════ 遮罩显隐 / 窗口期 / 定时器（shared/streamer.ts） ═══════════════════ */

/// `inGame` / `streamerMode` 沿上的遮罩起点动作。
///
/// 对应 `src/shared/streamer.ts:StreamerMaskStartAction`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamerMaskStartAction {
    /// 记下起点（首次进局）
    Set,
    /// 重置起点（局中打开开关）
    Reset,
    /// 清掉起点（离局）
    Clear,
    /// 保持不动
    Keep,
}

/// `shared/streamer.ts:streamerMaskGameStartAction`。
///
/// 无起点则记、中途开开关则重置、离局则清。
#[must_use]
pub fn streamer_mask_game_start_action(
    in_game: bool,
    has_start: bool,
    streamer_mode_on: bool,
    last_streamer_mode_on: Option<bool>,
) -> StreamerMaskStartAction {
    if !in_game {
        return StreamerMaskStartAction::Clear;
    }
    if !has_start {
        return StreamerMaskStartAction::Set;
    }
    if streamer_mode_on && last_streamer_mode_on == Some(false) {
        return StreamerMaskStartAction::Reset;
    }
    StreamerMaskStartAction::Keep
}

/// 默认档遮罩显示时长：对局开始起约 20 秒，覆盖 VS 加载画面。
///
/// `shared/streamer.ts:STREAMER_MASK_SHOW_MS`。
pub const STREAMER_MASK_SHOW_MS: i64 = 20_000;

/// `shared/streamer.ts:streamerMaskWithinWindow`。
#[must_use]
pub fn streamer_mask_within_window(start_ts: i64, now: i64, window_ms: i64) -> bool {
    start_ts > 0 && now - start_ts < window_ms
}

/// 主窗 / 悬浮层遮罩显隐（`shared/streamer.ts:streamerMaskMainVisible`）的入参。
#[derive(Debug, Clone, Copy, Default)]
pub struct StreamerMaskMainOpts {
    /// 主播模式开关
    pub enabled: bool,
    /// 设置页预览中
    pub preview: bool,
    /// 对局中
    pub in_game: bool,
    /// 「始终遮挡」档
    pub always: bool,
    /// 处于开局窗口期内
    pub within_window: bool,
}

/// `shared/streamer.ts:streamerMaskMainVisible`。
#[must_use]
pub fn streamer_mask_main_visible(opts: StreamerMaskMainOpts) -> bool {
    opts.enabled && (opts.preview || (opts.in_game && (opts.always || opts.within_window)))
}

/// 战棋遮罩显隐（`shared/streamer.ts:streamerMaskBgVisible`）的入参。
#[derive(Debug, Clone, Copy, Default)]
pub struct StreamerMaskBgOpts {
    /// 主播模式开关
    pub enabled: bool,
    /// 设置页预览中
    pub preview: bool,
    /// 对局中
    pub in_game: bool,
    /// 有战棋面板数据
    pub has_bg: bool,
}

/// `shared/streamer.ts:streamerMaskBgVisible`。
#[must_use]
pub fn streamer_mask_bg_visible(opts: StreamerMaskBgOpts) -> bool {
    opts.enabled && (opts.preview || (opts.in_game && opts.has_bg))
}

/// `shared/streamer.ts:streamerMaskTimerDelay`：到窗口期结束还差多久重算显隐。
///
/// `pad` 是两端各留的余量（TS 默认 250 ms），返回值下限也是 `pad`。
#[must_use]
pub fn streamer_mask_timer_delay(start_ts: i64, now: i64, window_ms: i64, pad: i64) -> i64 {
    (start_ts + window_ms - now + pad).max(pad)
}

/* ═══════════════════════════ 对手名脱敏（streamerMode.ts） ═══════════════════════════ */

/// `streamerMode.ts:streamerShouldMaskState`。
#[must_use]
pub fn streamer_should_mask_state(enabled: bool) -> bool {
    enabled
}

/// BattleTag 形态（如 `Player#1234`）才视为玩家名。
///
/// 战棋面板 `heroes[].name` 正常是英雄卡名（不含 `#`），保留即符合规格的
/// 「直接用英雄名」档；将来若混入真实玩家名（日志携带 BattleTag）则兜底替换。
///
/// TS 是 `/#\d+/.test(name)`——**不锚定**，`#` 后面跟数字即可，中间位置也算。
#[must_use]
pub fn looks_like_battle_tag(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes
        .iter()
        .enumerate()
        .any(|(i, &b)| b == b'#' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
}

/// 展示用昵称：剥掉 `#数字`（TS `name.split('#')[0]`）。
#[must_use]
pub fn battle_tag_nick(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}

/// i18n 模板 `对手 {n}` → `对手 2`（TS `template.split('{n}').join(String(n))`，替换**全部**占位）。
#[must_use]
pub fn format_mask_opponent_n(template: &str, n: i64) -> String {
    template.replace("{n}", &n.to_string())
}

/// 脱敏文案。由调用方从 i18n 解析后传入，保持脱敏函数本身纯净。
///
/// 对应 TS 的 `MaskLabels`。
#[derive(Debug, Clone, Default)]
pub struct MaskLabels {
    /// 构筑对手名替换文案（如「对手」）
    pub opponent: String,
    /// 战棋玩家序号模板，如 `对手 {n}`；为 `None` 时回退 [`MaskLabels::opponent`]
    pub opponent_n: Option<String>,
    /// 我自己的名字（BattleTag）：战棋玩家名脱敏时保留
    pub my_name: Option<String>,
}

/// `streamerMode.ts` 的 `shouldMaskBgName`：BattleTag 形态且不是我自己。
fn should_mask_bg_name(name: &str, my_name: Option<&str>) -> bool {
    if name.is_empty() || !looks_like_battle_tag(name) {
        return false;
    }
    my_name.is_none_or(|mine| name != mine)
}

/// 广播 `state` 出口脱敏（`streamerMode.ts:maskOpponentNames`）。
///
/// - 构筑对手名 `opp.name`（悬浮层 / 主窗对手面板副标题的来源）→ [`MaskLabels::opponent`]；
/// - 战棋 `bg.heroes[].name`：保留「我」的名字与英雄卡名，其余 BattleTag 形态的玩家名
///   依次替换为「对手 N」；
/// - 战棋 `bg.heroes[].playerName`（战网名）与 `bg.oppMmr`（官方榜 MMR）整体剥掉。
///
/// 与 TS 的一条行为差异：TS 在「全是英雄卡名且没有 `playerName` / `oppMmr`」时**原样返回
/// 同一个 `bg` 对象引用**（`assert.equal(out.bg, state.bg)`）以省一次拷贝。Rust 是就地
/// 修改，不存在「拷不拷贝」的可观察差别，因此该分支只表现为「什么都不改」。
pub fn mask_opponent_names(state: &mut AppState, labels: &MaskLabels) {
    if state.opp.name.is_some() {
        state.opp.name = Some(labels.opponent.clone());
    }
    let my_name = labels.my_name.as_deref();
    let Some(bg) = state.bg.as_mut() else {
        return;
    };
    if bg.heroes.is_empty() {
        return;
    }
    // TS 的进入条件：有 oppMmr，或任一英雄带 playerName / 需要脱敏的 BattleTag 名
    let needs_mask = bg.opp_mmr.as_ref().is_some_and(|m| !m.is_empty())
        || bg
            .heroes
            .iter()
            .any(|h| h.player_name.is_some() || should_mask_bg_name(&h.name, my_name));
    if !needs_mask {
        return;
    }
    let mut n = 0_i64;
    for hero in &mut bg.heroes {
        let mask_name = should_mask_bg_name(&hero.name, my_name);
        if !mask_name && hero.player_name.is_none() {
            continue;
        }
        hero.player_name = None;
        if mask_name {
            n += 1;
            hero.name = labels.opponent_n.as_deref().map_or_else(
                || labels.opponent.clone(),
                |tpl| format_mask_opponent_n(tpl, n),
            );
        }
    }
    bg.opp_mmr = None;
}

/// 战绩列表出口脱敏（`streamerMode.ts:maskMatchOpponentNames`）。
///
/// 每条记录的 `oppName` → `label`；`myName` 与其余字段（含战棋英雄名 `bgHeroName`，
/// 那是卡名不是玩家名）保持不变。缺 `oppName` 的旧记录不动。
pub fn mask_match_opponent_names(list: &mut [MatchRecord], label: &str) {
    for m in list.iter_mut() {
        if m.opp_name.is_some() {
            m.opp_name = Some(label.to_owned());
        }
    }
}

/// `streamerMode.ts:visibleMatchRecords`：关主播模式时原样返回。
pub fn visible_match_records(
    records: &mut [MatchRecord],
    streamer_mode: bool,
    opponent_label: &str,
) {
    if streamer_mode {
        mask_match_opponent_names(records, opponent_label);
    }
}

/// CSV / 回放导出隐私契约：仅主播模式且未显式保留时脱敏。
pub fn export_match_records(
    records: &mut [MatchRecord],
    streamer_mode: bool,
    preserve_real_names: bool,
    opponent_label: &str,
) {
    visible_match_records(
        records,
        streamer_mode && !preserve_real_names,
        opponent_label,
    );
}

#[cfg(test)]
mod tests {
    use hm_core::types::{AppState, BgHeroVM, BgOppMmrVM, BgVM, MatchRecord};

    use super::{
        battle_tag_nick, export_match_records, format_mask_opponent_n, looks_like_battle_tag,
        mask_match_opponent_names, mask_opponent_names, streamer_mask_bg_visible,
        streamer_mask_game_start_action, streamer_mask_main_visible, streamer_mask_timer_delay,
        streamer_mask_within_window, streamer_should_mask_state, visible_match_records, MaskLabels,
        StreamerMaskBgOpts, StreamerMaskMainOpts, StreamerMaskStartAction, STREAMER_MASK_SHOW_MS,
    };

    fn labels() -> MaskLabels {
        MaskLabels {
            opponent: "对手".to_owned(),
            opponent_n: Some("对手 {n}".to_owned()),
            my_name: None,
        }
    }

    fn hero(name: &str) -> BgHeroVM {
        BgHeroVM {
            name: name.to_owned(),
            ..BgHeroVM::default()
        }
    }

    /// `streamerMode.test.ts:25` —— 构筑对手名替换为脱敏文案，底层数据不动。
    #[test]
    fn masks_constructed_opponent_name() {
        let mut source = AppState::default();
        source.opp.name = Some("Rival#31337".to_owned());
        source.opp.hand_size = 4;

        let mut out = source.clone();
        mask_opponent_names(&mut out, &labels());
        assert_eq!(out.opp.name.as_deref(), Some("对手"));
        // 其余字段原样保留
        assert_eq!(out.opp.hand_size, 4);
        // 底层数据（只读借用的那份）不被修改
        assert_eq!(source.opp.name.as_deref(), Some("Rival#31337"));
        assert!(out.bg.is_none());
        assert!(streamer_should_mask_state(true));
        assert!(!streamer_should_mask_state(false));
    }

    /// `streamerMode.test.ts:41` —— 对手名缺省时不动 opp 分支。
    #[test]
    fn leaves_absent_opponent_name_alone() {
        let mut out = AppState::default();
        mask_opponent_names(&mut out, &labels());
        assert_eq!(out.opp.name, None);
    }

    /// `streamerMode.test.ts:47` —— 战棋多玩家 BattleTag 依次脱敏，保留自己与英雄卡名。
    #[test]
    fn masks_bg_battle_tags_in_order() {
        let mut out = AppState {
            bg: Some(BgVM {
                heroes: vec![
                    hero("Me#1001"),      // 我自己：保留
                    hero("Sniper#2002"),  // 对手玩家名：→ 对手 1
                    hero("拉格纳罗斯"),   // 英雄卡名：保留
                    hero("Stalker#3003"), // 对手玩家名：→ 对手 2
                ],
                ..BgVM::default()
            }),
            ..AppState::default()
        };
        let source = out.clone();
        let mut l = labels();
        l.my_name = Some("Me#1001".to_owned());
        mask_opponent_names(&mut out, &l);
        let names: Vec<&str> = out
            .bg
            .as_ref()
            .map(|b| b.heroes.iter().map(|h| h.name.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(names, ["Me#1001", "对手 1", "拉格纳罗斯", "对手 2"]);
        // 底层数据不被修改
        let src_names: Vec<&str> = source
            .bg
            .as_ref()
            .map(|b| b.heroes.iter().map(|h| h.name.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(
            src_names,
            ["Me#1001", "Sniper#2002", "拉格纳罗斯", "Stalker#3003"]
        );
    }

    /// `streamerMode.test.ts:71` —— 战网名与官方榜 MMR 在主播模式剥掉。
    #[test]
    fn strips_player_names_and_opp_mmr() {
        let mut out = AppState {
            bg: Some(BgVM {
                heroes: vec![
                    BgHeroVM {
                        player_name: Some("Me#1001".to_owned()),
                        ..hero("尤格-萨隆")
                    },
                    BgHeroVM {
                        player_name: Some("Sniper#2002".to_owned()),
                        ..hero("拉格纳罗斯")
                    },
                ],
                opp_mmr: Some(vec![BgOppMmrVM {
                    name: "Sniper#2002".to_owned(),
                    rating: 9000,
                    rank: Some(12),
                    approx: None,
                }]),
                ..BgVM::default()
            }),
            ..AppState::default()
        };
        let source = out.clone();
        let mut l = labels();
        l.my_name = Some("Me#1001".to_owned());
        mask_opponent_names(&mut out, &l);
        let bg = out.bg.as_ref().expect("bg 分支存在");
        assert_eq!(bg.heroes[0].player_name, None);
        assert_eq!(bg.heroes[1].player_name, None);
        assert_eq!(bg.opp_mmr, None);
        // 英雄卡名不是 BattleTag，名字保留
        assert_eq!(bg.heroes[1].name, "拉格纳罗斯");
        let src_bg = source.bg.as_ref().expect("底层 bg");
        assert_eq!(src_bg.heroes[1].player_name.as_deref(), Some("Sniper#2002"));
        assert_eq!(src_bg.opp_mmr.as_ref().map(|m| m[0].rating), Some(9000));
    }

    /// `streamerMode.test.ts:90` —— 全部为英雄卡名时 bg 分支什么都不改。
    #[test]
    fn leaves_pure_hero_names_untouched() {
        let mut out = AppState {
            bg: Some(BgVM {
                heroes: vec![hero("尤格-萨隆"), hero("阿莱克丝塔萨")],
                ..BgVM::default()
            }),
            ..AppState::default()
        };
        let before = out.clone();
        mask_opponent_names(&mut out, &labels());
        assert_eq!(out.bg, before.bg);
    }

    /// 无 `opponentN` 模板时回退到 `opponent`（TS `labels.opponentN ? … : labels.opponent`）。
    #[test]
    fn falls_back_to_plain_opponent_label() {
        let mut out = AppState {
            bg: Some(BgVM {
                heroes: vec![hero("A#1"), hero("B#2")],
                ..BgVM::default()
            }),
            ..AppState::default()
        };
        mask_opponent_names(
            &mut out,
            &MaskLabels {
                opponent: "对手".to_owned(),
                opponent_n: None,
                my_name: None,
            },
        );
        let names: Vec<&str> = out
            .bg
            .as_ref()
            .map(|b| b.heroes.iter().map(|h| h.name.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(names, ["对手", "对手"]);
    }

    /// `streamerMode.test.ts:99` —— 每条 `oppName` 脱敏，`myName` 与其余字段保留。
    #[test]
    fn masks_match_records() {
        let rec = |ts: i64, opp: Option<&str>| MatchRecord {
            ts,
            opp_name: opp.map(str::to_owned),
            my_name: Some("Me#1001".to_owned()),
            ..MatchRecord::default()
        };
        let mut list = vec![
            rec(1, Some("Foe#1234")),
            rec(2, None), // 旧记录可能缺 oppName
            rec(3, Some("Foe2#5678")),
        ];
        let source = list.clone();
        mask_match_opponent_names(&mut list, "对手");
        assert_eq!(list[0].opp_name.as_deref(), Some("对手"));
        assert_eq!(list[0].my_name.as_deref(), Some("Me#1001"));
        assert_eq!(list[1].opp_name, None);
        assert_eq!(list[2].opp_name.as_deref(), Some("对手"));
        assert_eq!(source[0].opp_name.as_deref(), Some("Foe#1234"));
    }

    /// `streamerMode.test.ts:115` —— 关主播模式原样返回。
    #[test]
    fn visible_match_records_respects_switch() {
        let mut off = vec![MatchRecord {
            opp_name: Some("Foe#1".to_owned()),
            ..MatchRecord::default()
        }];
        visible_match_records(&mut off, false, "对手");
        assert_eq!(off[0].opp_name.as_deref(), Some("Foe#1"));

        let mut on = off.clone();
        visible_match_records(&mut on, true, "对手");
        assert_eq!(on[0].opp_name.as_deref(), Some("对手"));
    }

    #[test]
    fn exports_mask_by_default_and_preserve_only_when_explicit() {
        let source = MatchRecord {
            opp_name: Some("Foe#1".to_owned()),
            ..MatchRecord::default()
        };
        let mut masked = vec![source.clone()];
        export_match_records(&mut masked, true, false, "对手");
        assert_eq!(masked[0].opp_name.as_deref(), Some("对手"));

        let mut explicit = vec![source.clone()];
        export_match_records(&mut explicit, true, true, "对手");
        assert_eq!(explicit[0].opp_name.as_deref(), Some("Foe#1"));

        let mut normal = vec![source];
        export_match_records(&mut normal, false, false, "对手");
        assert_eq!(normal[0].opp_name.as_deref(), Some("Foe#1"));
    }

    /// `streamerMode.test.ts:121` —— BattleTag 形态识别与昵称截取。
    #[test]
    fn battle_tag_shape() {
        assert!(looks_like_battle_tag("Player#1234"));
        assert!(looks_like_battle_tag("玩家#5678"));
        assert!(!looks_like_battle_tag("拉格纳罗斯"));
        assert!(!looks_like_battle_tag("The Innkeeper"));
        // `#` 后不是数字不算（与 TS 的 /#\d+/ 一致）
        assert!(!looks_like_battle_tag("tag#"));
        assert!(!looks_like_battle_tag("#abc"));
        assert_eq!(battle_tag_nick("Player#1234"), "Player");
        assert_eq!(battle_tag_nick("拉格纳罗斯"), "拉格纳罗斯");
    }

    /// `streamerMode.test.ts:130` —— 占位替换、窗口期、显隐、定时器口径。
    #[test]
    fn mask_window_and_visibility() {
        assert_eq!(format_mask_opponent_n("对手 {n}", 2), "对手 2");
        assert_eq!(format_mask_opponent_n("Opp {n} ({n})", 3), "Opp 3 (3)");
        assert_eq!(STREAMER_MASK_SHOW_MS, 20_000);

        assert_eq!(
            streamer_mask_game_start_action(false, true, true, Some(true)),
            StreamerMaskStartAction::Clear
        );
        assert_eq!(
            streamer_mask_game_start_action(true, false, false, None),
            StreamerMaskStartAction::Set
        );
        assert_eq!(
            streamer_mask_game_start_action(true, true, true, Some(false)),
            StreamerMaskStartAction::Reset
        );
        assert_eq!(
            streamer_mask_game_start_action(true, true, true, Some(true)),
            StreamerMaskStartAction::Keep
        );

        assert!(streamer_mask_within_window(
            1000,
            20_999,
            STREAMER_MASK_SHOW_MS
        ));
        assert!(!streamer_mask_within_window(
            1000,
            21_000,
            STREAMER_MASK_SHOW_MS
        ));
        assert!(!streamer_mask_within_window(0, 1000, STREAMER_MASK_SHOW_MS));

        assert!(streamer_mask_main_visible(StreamerMaskMainOpts {
            enabled: true,
            preview: true,
            ..StreamerMaskMainOpts::default()
        }));
        assert!(!streamer_mask_main_visible(StreamerMaskMainOpts {
            enabled: true,
            in_game: true,
            ..StreamerMaskMainOpts::default()
        }));
        assert!(streamer_mask_main_visible(StreamerMaskMainOpts {
            enabled: true,
            in_game: true,
            always: true,
            ..StreamerMaskMainOpts::default()
        }));

        assert!(streamer_mask_bg_visible(StreamerMaskBgOpts {
            enabled: true,
            in_game: true,
            has_bg: true,
            preview: false,
        }));
        assert!(!streamer_mask_bg_visible(StreamerMaskBgOpts {
            enabled: true,
            in_game: true,
            has_bg: false,
            preview: false,
        }));

        assert_eq!(
            streamer_mask_timer_delay(1000, 20_800, STREAMER_MASK_SHOW_MS, 250),
            450
        );
        assert_eq!(
            streamer_mask_timer_delay(1000, 21_000, STREAMER_MASK_SHOW_MS, 250),
            250
        );
    }
}
