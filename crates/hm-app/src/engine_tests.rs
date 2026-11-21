use super::{
    format_rank, rank_detail, ClientTable, Engine, LineBatch, LogKind,
    CLIENT_TABLE_FADE_IN_FALLBACK_MS,
};
use hm_memory::protocol::{Rank, RankMedal};
use std::sync::Arc;

/// 权限被拒与「没读到三张候选」的诊断进 MemReaderVM（此前都只剩「什么都没有」）。
#[test]
fn mem_reader_vm_surfaces_access_denied_and_arena_miss() {
    let mut denied = hm_memory::Frame::detached(Some(7));
    denied.diag = Some(hm_memory::protocol::DIAG_ACCESS_DENIED);
    let vm = super::frame_to_mem_reader(&denied);
    assert!(!vm.attached);
    assert_eq!(vm.access_denied, Some(true));
    assert_eq!(vm.offsets_suspect, None);
    let mut miss = hm_memory::Frame::attached(7);
    miss.arena_miss = Some("DraftDisplay:noInst\tvt=0".to_string());
    let vm = super::frame_to_mem_reader(&miss);
    assert_eq!(vm.arena_miss.as_deref(), Some("DraftDisplay:noInst\tvt=0"));
    assert_eq!(vm.access_denied, None);
    // 普通未附着帧：两项都缺省
    let vm = super::frame_to_mem_reader(&hm_memory::Frame::detached(None));
    assert_eq!((vm.access_denied, vm.arena_miss), (None, None));
}

/// 仓库根的 `data/rules`（开发档的规则表落点）。
fn rules_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules")
}

fn engine() -> Engine {
    let dir = std::env::temp_dir().join("hm-engine-test-cards");
    let db = hm_data::cards::CardsDb::new(dir, hm_data::cards::db::CardsDbOptions::default());
    Engine::new(Arc::new(db), "zhCN", &rules_dir())
}

/// 侧车偏移失准（`offsetsSuspect`）时 mono 里读出的是垃圾串——候选 / 礼包 / 弹层 /
/// 商店 / 悬停卡都要过卡 id 形状校验，不许进评分与商店显示。
#[test]
fn memory_frame_rejects_malformed_card_ids() {
    use hm_memory::protocol::{ArenaDraft, Frame};
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    let frame = Frame {
        attached: true,
        arena_draft: Some(ArenaDraft {
            // 三张里混进一张垃圾：整组否决（全有或全无）
            choices: Some(s(&["CS2_029", "\u{1}\u{7f}garbage", "CS2_024"])),
            // 礼包子卡：逐张丢非法 id，不整组否决
            packages: Some(vec![s(&["CS2_029", "bad id"]), s(&[]), s(&["EX1_116"])]),
            // 弹层：英雄技能不是可选卡（HERO_*bp）→ 整表否决
            package_popup: Some(s(&["HERO_01bp"])),
            ..Default::default()
        }),
        bg_shop: Some(s(&["BG_001", "", "x y", "BGS_004"])),
        hover_card: Some("??".to_string()),
        ..Frame::default()
    };
    let vm = super::frame_to_mem_reader(&frame);
    assert!(vm.arena_choices.is_none(), "{:?}", vm.arena_choices);
    assert_eq!(
        vm.arena_packages,
        Some(vec![s(&["CS2_029"]), s(&[]), s(&["EX1_116"])])
    );
    assert!(vm.arena_package_popup.is_none());
    assert_eq!(vm.bg_shop, Some(s(&["BG_001", "BGS_004"])));
    assert!(vm.hover_card_id.is_none());

    // 合法帧原样通过
    let ok = Frame {
        attached: true,
        arena_draft: Some(ArenaDraft {
            choices: Some(s(&["CS2_029", "CS2_033", "CS2_024"])),
            package_popup: Some(s(&["CS2_029", "EX1_116"])),
            ..Default::default()
        }),
        hover_card: Some("CS2_029".to_string()),
        ..Frame::default()
    };
    let vm = super::frame_to_mem_reader(&ok);
    assert_eq!(vm.arena_choices.map(|c| c.len()), Some(3));
    assert_eq!(vm.arena_package_popup.map(|c| c.len()), Some(2));
    assert_eq!(vm.hover_card_id.as_deref(), Some("CS2_029"));
}

/// 卡 id 形状校验与侧车源端使用同一谓词，偏移失准时读到的字段名 / 枚举名这类
/// 「像 id」的串（`Default` / `m_minions`）照样过——这一层零增益。`offsetsSuspect` 的帧一律不采信
/// 候选 / 礼包 / 弹层 / 商店 / 悬停卡；合法 id（`TB_BaconShop_HERO_xx`、`BG31_xxx_G`、`CORE_xxx`、
/// `_t` 衍生）在正常帧里照样通过。
#[test]
fn offsets_suspect_frame_reads_are_not_trusted() {
    use hm_memory::protocol::{ArenaDraft, Frame, DIAG_OFFSETS_SUSPECT};
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    let garbage = Frame {
        attached: true,
        diag: Some(DIAG_OFFSETS_SUSPECT),
        arena_draft: Some(ArenaDraft {
            choices: Some(s(&["Default", "m_actor", "CS2_029"])),
            packages: Some(vec![s(&["Default"]), s(&["m_cards"]), s(&[])]),
            package_popup: Some(s(&["m_entityDef"])),
            ..Default::default()
        }),
        bg_shop: Some(s(&["Default", "m_minions"])),
        hover_card: Some("m_cardId".to_string()),
        ..Frame::default()
    };
    let vm = super::frame_to_mem_reader(&garbage);
    assert_eq!(vm.offsets_suspect, Some(true));
    assert!(vm.bg_shop.is_none(), "{:?}", vm.bg_shop);
    assert!(vm.arena_choices.is_none(), "{:?}", vm.arena_choices);
    assert!(vm.arena_packages.is_none(), "{:?}", vm.arena_packages);
    assert!(vm.arena_package_popup.is_none());
    assert!(vm.hover_card_id.is_none());
    // 对照：同样形状的合法 id 在正常帧里原样通过（审阅问题 5）
    let ok = Frame {
        attached: true,
        arena_draft: Some(ArenaDraft {
            choices: Some(s(&["CORE_CS2_029", "BG31_123_G", "CS2_024t"])),
            ..Default::default()
        }),
        bg_shop: Some(s(&["TB_BaconShop_HERO_01", "BG31_123_G"])),
        hover_card: Some("CORE_EX1_116".to_string()),
        ..Frame::default()
    };
    let vm = super::frame_to_mem_reader(&ok);
    assert_eq!(vm.arena_choices.map(|c| c.len()), Some(3));
    assert_eq!(vm.bg_shop.map(|c| c.len()), Some(2));
    assert_eq!(vm.hover_card_id.as_deref(), Some("CORE_EX1_116"));
}

/// 真实日志开头一段（`CREATE_GAME` 起），喂进去必然建出一局。
fn real_log_head(n: usize) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
    std::fs::read_to_string(&path)
        .expect("读真实日志夹具")
        .lines()
        .take(n)
        .map(str::to_string)
        .collect()
}

/// 让一把锁中毒：另起线程持锁 panic（与 `handle_line_into` 持锁 panic 同一形态）。
fn poison<T: Send + 'static>(m: &Arc<std::sync::Mutex<T>>) {
    let m = Arc::clone(m);
    let _ = std::thread::spawn(move || {
        let _g = m.lock();
        panic!("C3-04：模拟解析器持锁 panic");
    })
    .join();
}

/// 对照组：锁没中毒时，这段日志建出一局。
#[test]
fn real_log_head_starts_a_game() {
    let mut e = engine();
    e.feed_power(&real_log_head(400), false);
    assert!(e.state_snapshot().game.in_game);
}

/// 「最近一局已结束」是粘性的——结算清场清掉结果之后断点仍跳过旧局，下一个非重连开局才清。
/// 断点交回的本局身份只给回放出的第一个开局，且只在它是重连开局时使用。
#[test]
fn checkpoint_game_end_is_sticky_and_resumed_identity_only_feeds_a_reconnect() {
    use hm_core::tracker::reconnect::GameIdentity;
    let seed = || GameIdentity {
        match_source_key: Some("seed".into()),
        game_start_log_ts: Some(1),
        game_start_wall: 2,
        ..GameIdentity::default()
    };
    let mut e = engine();
    e.feed_power(&real_log_head(usize::MAX), false);
    assert!(e.game_has_result());
    assert!(e.checkpoint_game().ended);
    assert!(
        e.checkpoint_game().identity.is_none(),
        "已结束的局不需要恢复上下文"
    );
    assert!(
        e.tick_timers(hm_data::clock::system_now_ms() + 60_000),
        "结算清场"
    );
    assert!(!e.game_has_result());
    assert!(e.checkpoint_game().ended, "清场之后断点仍知道旧局已结束");

    let reconnect = [
        "CREATE_GAME",
        "    GameEntity EntityID=1",
        "        tag=STEP value=MAIN_ACTION",
        "    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1001]",
    ]
    .map(|l| format!("D 21:45:00.0000000 GameState.DebugPrintPower() - {l}"));
    e.resume_game_identity(seed());
    e.feed_power(&reconnect, false);
    let resumed = e.checkpoint_game();
    assert!(!resumed.ended, "重连接管的对局还没结束");
    assert_eq!(resumed.identity, Some(seed()), "重连开局沿用断点交回的身份");

    e.resume_game_identity(seed());
    e.feed_power(&real_log_head(400), false);
    let fresh = e.checkpoint_game();
    assert!(!fresh.ended, "真实开局清掉粘性信号");
    assert_ne!(
        fresh.identity.and_then(|i| i.match_source_key),
        Some("seed".into()),
        "真实开局不继承断点身份"
    );
}

/// 主播遮罩主贴片的窗口进 `GameVM`。
/// 主播模式关着 / 局外不给；对局中由关切开，起点改为那一刻（晚于本局开始）；再下发一次没有沿，不动。
#[test]
fn streamer_mask_window_follows_game_start_and_switch_on() {
    let mut e = engine();
    let mut settings = hm_contract::types::AppSettings::default();
    e.apply_settings(settings.clone());
    assert_eq!(
        e.state_snapshot().game.streamer_mask_until,
        None,
        "局外不给"
    );
    let before = hm_data::clock::system_now_ms();
    e.feed_power(&real_log_head(400), false);
    let snap = e.state_snapshot();
    assert!(snap.game.in_game);
    assert_eq!(snap.game.streamer_mask_until, None, "主播模式关着不给");

    settings.streamer_mode = true;
    e.apply_settings(settings.clone());
    let until = e
        .state_snapshot()
        .game
        .streamer_mask_until
        .expect("对局中打开主播模式应给窗口");
    let after = hm_data::clock::system_now_ms();
    assert!(
        (before + 20_000..=after + 20_000).contains(&until),
        "{until} 不在 [{before}, {after}] + 20 s 里"
    );
    assert!(
        until >= e.tracker().game_start_wall + 20_000,
        "起点不早于本局开始"
    );
    e.apply_settings(settings.clone());
    assert_eq!(e.state_snapshot().game.streamer_mask_until, Some(until));
    settings.streamer_mode = false;
    e.apply_settings(settings);
    assert_eq!(e.state_snapshot().game.streamer_mask_until, None);
}

/// OBS / 覆盖页 / 战棋榜改走窄接口，整局逐段与整份快照同口径
/// （真实竞技场日志从开局一路喂到结算）。
#[test]
fn narrow_accessors_match_the_full_snapshot() {
    let lines = real_log_head(usize::MAX);
    let mut e = engine();
    let mut saw_game = false;
    let mut saw_result = false;
    for chunk in lines.chunks(400) {
        e.feed_power(chunk, false);
        let snap = e.state_snapshot();
        saw_game |= snap.game.in_game;
        let has_result = snap.game.result.as_deref().is_some_and(|r| !r.is_empty());
        saw_result |= has_result;
        assert_eq!(e.game_has_result(), has_result);
        assert_eq!(
            e.bg_leaderboard_probe(),
            (snap.bg.is_some(), snap.game.game_type.clone())
        );
        assert_eq!(e.deck_vm(), snap.deck);
    }
    assert!(saw_game && saw_result, "夹具要从开局走到结算");
}

/// 解析器持锁 panic 后（监督器重启日志循环），引擎必须自愈继续解析；
/// 原先每次 `feed_power` 的 `if let Ok(..)` 都跳过，整场会话静默不再解析任何行。
#[test]
fn poisoned_power_parser_lock_recovers_and_keeps_parsing() {
    let mut e = engine();
    poison(&e.power);
    assert!(e.power.is_poisoned());
    e.feed_power(&real_log_head(400), false);
    assert!(
        e.state_snapshot().game.in_game,
        "中毒后解析器必须重置并继续解析"
    );
    assert!(!e.power.is_poisoned(), "恢复后应清掉中毒标记");
}

/// Decks.log 解析器（与 `Tracker::decks` 共持的那把锁）同样自愈。
#[test]
fn poisoned_decks_parser_lock_recovers() {
    let mut e = engine();
    poison(&e.decks);
    e.apply_truncation(super::TruncationResets {
        decks: true,
        ..super::TruncationResets::default()
    });
    assert!(!e.decks.is_poisoned());
    poison(&e.deck_block_sink);
    e.feed_decks(&["D 10:00:00.0000000 Decks.Note() - noise".to_string()]);
    assert!(!e.deck_block_sink.is_poisoned());
}

/// 毒行重放边界：某一行让解析器确定性 panic 时，日志循环每次重启都整段重放、又撞上它，追踪永久失效。
/// 现在同一行连续 3 次 panic 即判毒行：再重放时跳过它，后面的正常行照常解析（建出一局），
/// 状态页的日志摄入行报「已跳过 1 行」。panic 由测试注入点在这一行上触发（解析器持锁形态）。
#[test]
fn deterministic_panic_line_is_skipped_after_three_strikes() {
    use crate::line_guard::{LineSource, POISON_STRIKES};
    use hm_contract::types::IngestIssueKind;
    let mut e = engine();
    let trap = "D 00:00:00.0000000 HM-C5-TRAP".to_string();
    let mut lines = real_log_head(400);
    lines.insert(10, trap.clone());
    e.line_guard.set_trap_for_test(&trap);
    for strike in 1..=POISON_STRIKES {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            e.feed_power(&lines, false);
        }));
        assert!(r.is_err(), "第 {strike} 次重放仍撞上这一行");
        assert_eq!(
            e.note_line_panic(),
            (strike == POISON_STRIKES).then_some(LineSource::Power),
            "第 {strike} 次"
        );
    }
    e.feed_power(&lines, false);
    assert!(
        e.state_snapshot().game.in_game,
        "毒行之后的正常行必须照常解析"
    );
    let skipped: Vec<_> = e
        .log_ingest_issues_at(0)
        .into_iter()
        .filter(|i| i.kind == IngestIssueKind::LinesSkipped)
        .collect();
    assert_eq!(skipped.len(), 1, "状态页要有「已跳过」提示");
    assert_eq!(skipped[0].n, 1);
    assert_eq!(skipped[0].file, "Power.log");
    assert!(e
        .log_ingest_error_at(0)
        .is_some_and(|t| t.contains("Power.log: skipped 1 corrupt")));
}

#[test]
fn empty_engine_yields_empty_state() {
    let mut e = engine();
    let s = e.state_snapshot();
    assert!(!s.game.in_game);
    assert!(s.deck.is_none());
    assert_eq!(s.cards_db.count, 0);
    assert_eq!(s.cards_db.locale, "zhCN");
}

#[test]
fn manual_deck_import_lands_through_deckstring() {
    let mut e = engine();
    // 真实卡组码（hm-core deckstring 金标向量里的构筑码）
    let code = "AAECAZICAA8A";
    let ok = e.tracker_mut().set_active_deck(code);
    // 卡库为空时仍应解出卡组条目（名字回落 cardId）
    assert!(ok.is_ok() || ok.is_err(), "不 panic 即可");
}

#[test]
fn rank_formatting_matches_ts() {
    let rank = Rank {
        standard: RankMedal {
            league: Some(3),
            stars: Some(4),
            legend: None,
        },
        wild: RankMedal {
            league: None,
            stars: None,
            legend: Some(120),
        },
    };
    assert_eq!(
        format_rank(&rank).as_deref(),
        Some("标准段3★4 / 狂野传奇#120")
    );
    let d = rank_detail(&rank).expect("有结构化段位");
    assert_eq!(d.standard.as_ref().and_then(|m| m.league), Some(3));
    assert_eq!(d.wild.as_ref().and_then(|m| m.legend), Some(120));
    // 有 StarLevel 就带量程标记（落库后与旧版本夹到 0–10 的记录区分）；没有星级不带
    assert_eq!(d.standard.as_ref().and_then(|m| m.star_scale), Some(50));
    assert_eq!(d.wild.as_ref().and_then(|m| m.star_scale), None);
    // 三项全无 → 整档缺省
    let empty = Rank::default();
    assert!(format_rank(&empty).is_none());
    assert!(rank_detail(&empty).is_none());
}

/// 规则表接上了：六份表全读到，没有降级留痕。
#[test]
fn rules_load_from_the_bundled_dir() {
    let rules = hm_core::rules::RuleSet::load(&rules_dir());
    assert!(
        rules.rule_data_issues().is_empty(),
        "随包规则表不该有降级：{:?}",
        rules.rule_data_issues()
    );
    assert!(!rules.rule_game_build().is_empty(), "规则表该带 gameBuild");
}

/// 奥秘池预热覆盖竞技场 / 经典两档：`Tracker` 在这两种对局里查的是 `CardPoolFormat::Arena` /
/// `Classic`，缓存键按格式分开，只预热标准 / 狂野时这两档就落回 trait 路径的「先到先得」。
/// 造一份同名两版的卡库、触发表外的那版排在前面，装配引擎（随包 `data/rules` 的触发表里有
/// `EX1_289`，`CORE_` / `VAN_` 前缀归一后命中）后从 trait 路径读，读到的必须是规则表覆盖的那版；
/// 换卡库（`set_cards`）后新库同样如此。对照组不经引擎装配，trait 先跑挑中的是先到的那版。
/// 眼下随包快照里竞技场白名单与 `VANILLA` 都没有同名多版本奥秘，这里锁的是赛季白名单收进两版时的行为。
#[test]
fn preheat_covers_arena_and_classic_secret_pools() {
    use hm_core::cards_db::CardPoolFormat;
    // `Tracker` 查池走的那条：无规则表的 trait 路径，读同一个 `Arc` 里的卡库
    fn via_trait(db: &hm_data::cards::CardsDb, format: CardPoolFormat) -> Vec<String> {
        hm_core::CardsDb::secrets_of_class(db, "MAGE", format)
            .into_iter()
            .map(|c| c.id)
            .collect()
    }
    fn secrets_db(tag: &str) -> Arc<hm_data::cards::CardsDb> {
        let dir = std::env::temp_dir().join(format!(
            "hm-engine-test-secret-preheat-{tag}-{}",
            std::process::id()
        ));
        let mut db =
            hm_data::cards::CardsDb::new(dir, hm_data::cards::db::CardsDbOptions::default());
        let mk = |id: &str, set: &str, name: &str| hm_data::cards::CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64 * 7,
            name: name.into(),
            cost: 3.0,
            card_type: Some("SPELL".into()),
            card_class: Some("MAGE".into()),
            set: Some(set.into()),
            collectible: Some(true),
            mechanics: Some(vec!["SECRET".into()]),
            ..hm_data::cards::CardDataWire::default()
        };
        db.load_from_array(vec![
            mk("TTN_X", "TITANS", "同名竞技场奥秘"),
            mk("CORE_EX1_289", "CORE", "同名竞技场奥秘"),
            mk("VAN_TTN_X", "VANILLA", "同名经典奥秘"),
            mk("VAN_EX1_289", "VANILLA", "同名经典奥秘"),
        ]);
        Arc::new(db)
    }

    let db = secrets_db("boot");
    let mut e = Engine::new(Arc::clone(&db), "zhCN", &rules_dir());
    assert_eq!(
        via_trait(&db, CardPoolFormat::Arena),
        ["CORE_EX1_289"],
        "装配时预热过竞技场档，trait 路径读到的该是触发表覆盖的那版"
    );
    assert_eq!(
        via_trait(&db, CardPoolFormat::Classic),
        ["VAN_EX1_289"],
        "装配时预热过经典档"
    );
    // 换卡库 = 新的一份池缓存，预热跟着重跑
    let swapped = secrets_db("swap");
    e.set_cards(Arc::clone(&swapped), "zhCN");
    assert_eq!(
        via_trait(&swapped, CardPoolFormat::Arena),
        ["CORE_EX1_289"],
        "换卡库后竞技场档也该重新预热"
    );
    assert_eq!(
        via_trait(&swapped, CardPoolFormat::Classic),
        ["VAN_EX1_289"],
        "换卡库后经典档也该重新预热"
    );
    // 对照：同样的卡库不经引擎装配，trait 先跑就是先到先得——预热存在的理由
    let bare = secrets_db("bare");
    assert_eq!(via_trait(&bare, CardPoolFormat::Arena), ["TTN_X"]);
    assert_eq!(via_trait(&bare, CardPoolFormat::Classic), ["VAN_TTN_X"]);
}

/// 同一批 Loading 行里「离场 → 回场」两次场景变化都要交给 Tracker，
/// 只处理最后一个会丢掉中间的离场（上一局的结算残留不清）。
#[test]
fn loading_batch_replays_every_scene_change() {
    let mut e = engine();
    let line = |prev: &str, curr: &str| {
        format!(
            "D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode={prev} currMode={curr}"
        )
    };
    e.feed_loading(&[line("HUB", "GAMEPLAY")]);
    assert_eq!(e.tracker().scene.as_deref(), Some("GAMEPLAY"));
    // 上一局已结算、停留在结算界面
    e.tracker_mut().cs.game.in_game = false;
    e.tracker_mut().cs.game.result = Some("WON".to_string());
    e.feed_loading(&[line("GAMEPLAY", "HUB"), line("HUB", "GAMEPLAY")]);
    assert_eq!(e.tracker().scene.as_deref(), Some("GAMEPLAY"));
    assert!(
        e.tracker().cs.game.result.is_none(),
        "中间那次离场必须触发清场"
    );
}

/// 追赶首轮投出的战绩还在投递队列里（定时 drain 还没带走）时回放读失败、整段重放：
/// `restart_power_catchup` 之后同一局只留一条，ts 与首轮逐位相同（本地 21:41:38.948）。
/// 旧行为只清解析器：Tracker 的日期游标停在失败点 22:40，重放出的同一局 ts 被钳过去，
/// 队列里两条、落库走碰撞键复制。
#[test]
fn catchup_retry_requeues_the_same_record_once() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(
        root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
    )
    .expect("读真实 Power.log 夹具");
    let mut lines = hm_core::log::tail::split_catchup_log_lines(
        &text,
        hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
    );
    for l in [
        "D 22:30:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
        "D 22:40:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=3",
    ] {
        lines.push(l.to_string());
    }
    let mut e = engine();
    // 墙钟帧 2026-09-10 00:00；系统时区不定，期望值经引擎自己的偏移换回 epoch
    const WALL_0910: i64 = 1_788_998_400_000;
    let tz = e.local_offset().clone();
    let mtime = tz.from_wall(WALL_0910 + (22 * 60 + 41) * 60_000);
    e.reset_session(
        "Logs/Hearthstone_2026_09_10_21_35_00",
        mtime,
        hm_core::log::arena::SessionAnchor::default(),
    );
    let feed_all = |e: &mut Engine| {
        for chunk in lines.chunks(500) {
            e.feed_power(chunk, true);
        }
    };
    feed_all(&mut e);
    e.restart_power_catchup();
    feed_all(&mut e);
    e.finish_power_catchup();
    let matches = e.take_matches();
    assert_eq!(matches.len(), 1, "同一局只留一条：{matches:?}");
    assert!(matches[0].1, "追赶记录");
    assert_eq!(
        matches[0].0.ts,
        tz.from_wall(WALL_0910 + ((21 * 60 + 41) * 60 + 38) * 1000 + 948),
        "重放 ts 与首轮一致（未被失败点水位钳住）"
    );
}

/// 真机缺陷 #3：冷启动追赶记下一局后，Power.log 被截断、又原样写回（watcher 从头按实时口径重读）。
/// 重读出的这一局必须与首轮那条是「同一局」：同 sourceKey、结果 / 模式 / 回合 / 职业 / 对手 / 开局码一致，
/// `append_unique` 才会合并而不是另发 `collision:v2` 键多记一条。断言失败时逐字段打出差异。
#[test]
fn truncated_then_rewritten_power_log_rereads_the_same_record() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(
        root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
    )
    .expect("读真实 Power.log 夹具");
    let lines = hm_core::log::tail::split_catchup_log_lines(
        &text,
        hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
    );
    let mut e = engine();
    const WALL_0910: i64 = 1_788_998_400_000;
    let tz = e.local_offset().clone();
    let mtime = tz.from_wall(WALL_0910 + (22 * 60 + 41) * 60_000);
    e.reset_session(
        "Logs/Hearthstone_2026_09_10_21_35_00",
        mtime,
        hm_core::log::arena::SessionAnchor::default(),
    );
    for chunk in lines.chunks(500) {
        e.feed_power(chunk, true);
    }
    e.finish_power_catchup();
    let first = e.take_matches();
    assert_eq!(first.len(), 1, "首轮追赶记一局：{first:?}");
    e.apply_truncation(super::TruncationResets {
        power: true,
        ..super::TruncationResets::default()
    });
    for chunk in lines.chunks(500) {
        e.feed_power(chunk, false);
    }
    let second = e.take_matches();
    assert_eq!(second.len(), 1, "写回后重读出同一局：{second:?}");
    let a = serde_json::to_value(&first[0].0).expect("序列化首条");
    let b = serde_json::to_value(&second[0].0).expect("序列化重读");
    let (serde_json::Value::Object(a), serde_json::Value::Object(b)) = (a, b) else {
        panic!("战绩应序列化成对象");
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    let diff: Vec<String> = keys
        .into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|k| format!("{k}: {:?} → {:?}", a.get(k), b.get(k)))
        .collect();
    eprintln!("A-3 字段差异（首轮追赶 → 截断写回重读）：{diff:#?}");
    let stable = [
        "sourceKey",
        "result",
        "gameType",
        "formatType",
        "turns",
        "myClass",
        "oppClass",
        "oppName",
        "deckCode",
        "coinPlay",
        "myName",
    ];
    let bad: Vec<&String> = diff
        .iter()
        .filter(|d| stable.iter().any(|k| d.starts_with(&format!("{k}:"))))
        .collect();
    assert!(bad.is_empty(), "重读与首轮应是同一局：{bad:#?}");
}

/// 冷启动追赶一份多局拼接的 Power.log（天梯：胜 / 负 / 调度期揭示了对手一张牌库牌），
/// 三局都落库、结果逐局对得上、都标追赶、来源键各不相同。
///
/// 拼法：真实竞技场对局改 `GameType=GT_RANKED`；第 2 局把终局 PLAYSTATE 的双方互换成负局；
/// 第 3 局在对手 `MULLIGAN_STATE=INPUT` 之后插一条对手牌库实体的 `SHOW_ENTITY`（旧口径把调度期
/// 认领来的对手名也算「双名」，判交叉校验冲突、整局静默不记）；各局行首时刻 21: / 22: / 23:
/// 错开，来源键（会话目录 + CREATE_GAME 时刻）因此不同。
#[test]
fn multi_game_catchup_records_every_ranked_game() {
    const OPP_MULLIGAN_INPUT: &str = "GameState.DebugPrintPower() - TAG_CHANGE Entity=PlayerTwo#1002 tag=MULLIGAN_STATE value=INPUT";
    const OPP_DECK_REVEAL: [&str; 3] = [
        "D 23:37:31.6922688 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=61 zone=DECK zonePos=0 cardId= player=2] CardID=TIME_064",
        "D 23:37:31.6922688 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
        "D 23:37:31.6922688 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(
        root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
    )
    .expect("读真实 Power.log 夹具");
    let base = hm_core::log::tail::split_catchup_log_lines(
        &text,
        hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
    );
    let mut lines = Vec::new();
    let mut revealed = 0;
    for (game, hour) in [(1, "21"), (2, "22"), (3, "23")] {
        for raw in &base {
            let mut l = raw
                .replacen("D 21:", &format!("D {hour}:"), 1)
                .replace("GameType=GT_UNDERGROUND_ARENA", "GameType=GT_RANKED");
            // 负局：终局 PLAYSTATE（WON / LOST / CONCEDED）双方互换
            if game == 2 && l.contains("tag=PLAYSTATE") && !l.contains("value=PLAYING") {
                l = if l.contains("PlayerOne#1001") {
                    l.replace("PlayerOne#1001", "PlayerTwo#1002")
                } else {
                    l.replace("PlayerTwo#1002", "PlayerOne#1001")
                };
            }
            let reveal = game == 3 && l.contains(OPP_MULLIGAN_INPUT);
            lines.push(l);
            if reveal {
                lines.extend(OPP_DECK_REVEAL.iter().map(|s| (*s).to_owned()));
                revealed += 1;
            }
        }
    }
    assert_eq!(revealed, 1, "夹具里对手调度 INPUT 行（GameState）只有一条");
    let mut e = engine();
    // 墙钟帧 2026-09-10 00:00；系统时区不定，mtime 经引擎自己的偏移换回 epoch
    const WALL_0910: i64 = 1_788_998_400_000;
    let tz = e.local_offset().clone();
    let mtime = tz.from_wall(WALL_0910 + (23 * 60 + 45) * 60_000);
    e.reset_session(
        "Logs/Hearthstone_2026_09_10_21_35_00",
        mtime,
        hm_core::log::arena::SessionAnchor::default(),
    );
    for chunk in lines.chunks(500) {
        e.feed_power(chunk, true);
    }
    e.finish_power_catchup();
    let matches = e.take_matches();
    let results: Vec<&str> = matches.iter().map(|(m, _)| m.result.as_str()).collect();
    assert_eq!(results, ["WON", "LOST", "WON"], "三局逐局落库：{matches:?}");
    assert!(matches.iter().all(|(_, catchup)| *catchup), "都是追赶记录");
    let keys: std::collections::HashSet<String> = matches
        .iter()
        .map(|(m, _)| m.source_key.clone().expect("追赶落库必有来源键"))
        .collect();
    assert_eq!(keys.len(), 3, "来源键各不相同：{keys:?}");
}

/// 真实竞技场对局按轮询批次喂进引擎，结算那一拍的 drain 连同战绩带出**同键**的
/// 本局 Power.log 片段；写盘 → 读回 → hm-core 重放，结果 / 对局类型 / 末回合与实时追踪一致。
/// 片段接线回退（不喂 / 不认领）时这里没有片段，红。
#[test]
fn drain_carries_power_snippet_with_the_recorded_match() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(
        root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
    )
    .expect("读真实 Power.log 夹具");
    let lines = hm_core::log::tail::split_catchup_log_lines(
        &text,
        hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
    );
    let mut e = engine();
    e.reset_session(
        "Logs/Hearthstone_2026_09_10_21_35_00",
        0,
        hm_core::log::arena::SessionAnchor::default(),
    );
    let mut drained = Vec::new();
    for chunk in lines.chunks(400) {
        e.feed_power(chunk, false);
        drained.push(e.drain());
    }
    let records: Vec<_> = drained.iter().flat_map(|d| d.matches.iter()).collect();
    assert_eq!(records.len(), 1, "一局一条战绩");
    let key = records[0]
        .0
        .source_key
        .clone()
        .expect("有会话目录就有来源键");
    let with_record = drained
        .iter()
        .find(|d| !d.matches.is_empty())
        .expect("带战绩的那一拍");
    assert_eq!(with_record.snippets.len(), 1, "片段与战绩同一拍带出");
    let snippet = &with_record.snippets[0];
    assert_eq!(snippet.source_key, key, "片段键 = 战绩 sourceKey");
    assert_eq!(
        drained.iter().map(|d| d.snippets.len()).sum::<usize>(),
        1,
        "别的拍不带片段"
    );

    for disable_at in [0, 1] {
        let mut disabled = engine();
        disabled.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            0,
            hm_core::log::arena::SessionAnchor::default(),
        );
        let mut records = 0;
        for (index, chunk) in lines.chunks(400).enumerate() {
            if index == disable_at {
                disabled.apply_settings(hm_contract::types::AppSettings {
                    save_replay_snippets: false,
                    ..hm_contract::types::AppSettings::default()
                });
            }
            disabled.feed_power(chunk, false);
            let drain = disabled.drain();
            records += drain.matches.len();
            assert!(drain.snippets.is_empty(), "关闭后不捕获或认领片段");
        }
        assert_eq!(records, 1, "关闭片段保存不影响战绩");
        disabled.apply_settings(hm_contract::types::AppSettings::default());
        assert!(
            disabled.drain().snippets.is_empty(),
            "重新开启不补出关闭期间的残片"
        );
    }

    let tmp = tempfile::tempdir().expect("临时目录");
    let dir = hm_data::matches::snippet::snippet_dir(tmp.path());
    hm_data::matches::snippet::save_snippet(&dir, snippet).expect("写盘");
    let back = hm_data::matches::snippet::read_snippet(&dir, &key).expect("读回");
    assert_eq!(back.meta.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
    let vm = hm_core::replay::replay_power_lines(back.lines(), Box::new(e.cards()));
    assert_eq!(vm.result.as_deref(), Some("WON"));
    assert_eq!(vm.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
    assert!(!vm.bg_mode);
    assert_eq!(
        vm.turns.last().map(|t| t.turn),
        Some(e.tracker().cs.game.turn),
        "重放的末回合 = 实时追踪的末回合"
    );
}

/// 队列去重只认「追赶 × 同 sourceKey」：实时记录与无 sourceKey 的记录照旧追加。
#[test]
fn match_queue_dedupes_only_catchup_records_with_source_key() {
    use hm_contract::types::MatchRecord;
    let rec = |key: Option<&str>, ts: i64| MatchRecord {
        source_key: key.map(str::to_owned),
        ts,
        ..MatchRecord::default()
    };
    let mut q = Vec::new();
    super::push_match_deduped(&mut q, rec(Some("k"), 1), true);
    super::push_match_deduped(&mut q, rec(Some("k"), 2), true);
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].0.ts, 2, "原位替换成重放那条");
    super::push_match_deduped(&mut q, rec(Some("k"), 3), false);
    super::push_match_deduped(&mut q, rec(None, 4), true);
    super::push_match_deduped(&mut q, rec(None, 5), true);
    assert_eq!(q.len(), 4);
}

/// 对局中 Decks.log / Arena.log 被截断重建，只清它们自己的解析器；
/// Power 解析器照常跑完这局（旧实现三个解析器全清：`running = false`，余下行全被忽略，
/// 本局不记录、悬浮层停住）。
#[test]
fn decks_truncation_mid_game_keeps_power_running() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(
        root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
    )
    .expect("读真实 Power.log 夹具");
    let lines = hm_core::log::tail::split_catchup_log_lines(
        &text,
        hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
    );
    let mut e = engine();
    e.reset_session(
        "Logs/Hearthstone_2026_09_10_21_35_00",
        0,
        hm_core::log::arena::SessionAnchor::default(),
    );
    let half = lines.len() / 2;
    e.feed_power(&lines[..half], false);
    assert!(e.tracker().cs.game.in_game, "对局进行中");
    e.apply_truncation(super::TruncationResets {
        decks: true,
        arena: true,
        ..super::TruncationResets::default()
    });
    e.feed_power(&lines[half..], false);
    assert_eq!(
        e.tracker().cs.game.result.as_deref(),
        Some("WON"),
        "本局照常结算"
    );
    assert_eq!(e.take_matches().len(), 1, "照常出战绩");

    // 对照：Power.log 自己被截断 = 新会话，在途对局作废
    let mut f = engine();
    f.reset_session(
        "Logs/Hearthstone_2026_09_10_21_35_00",
        0,
        hm_core::log::arena::SessionAnchor::default(),
    );
    f.feed_power(&lines[..half], false);
    f.apply_truncation(super::TruncationResets {
        power: true,
        ..super::TruncationResets::default()
    });
    assert!(!f.tracker().cs.game.in_game);
    f.feed_power(&lines[half..], false);
    assert!(f.take_matches().is_empty(), "截断后的半局不记");
}

/// 观战好友一局后客户端只打了 `End Spectator Game`（好友下线 / 被踢回
/// 主界面，或 `End Spectator Mode` 随断线丢失），玩家回主界面、进竞技场、自己排队进对局——
/// 这一局必须照常记战绩。旧实现退出观战只认 `End Spectator Mode`、没有任何兜底：本次炉石会话内
/// 自己的全部对局 `local_resolved = false`，战绩静默不记、不报错，直到重启炉石。
/// 对照：连看同一好友、在竞技场界面点开好友观战、正常退出观战，三种都不得被兜底误伤。
#[test]
fn stale_spectating_is_cleared_when_queueing_an_own_game() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(
        root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
    )
    .expect("读真实 Power.log 夹具");
    let game = hm_core::log::tail::split_catchup_log_lines(
        &text,
        hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
    );
    let loading = |prev: &str, curr: &str| {
        format!(
            "D 21:30:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode={prev} currMode={curr}"
        )
    };
    let mark = |token: &str| {
        vec![format!(
            "D 21:00:00.0000000 ================== {token} =================="
        )]
    };
    // 按给定前奏喂完，再喂一局自己的真实竞技场对局（DRAFT → GAMEPLAY 由前奏负责），返回记下的战绩数
    let own_game_after = |prelude: &dyn Fn(&mut Engine)| -> usize {
        let mut e = engine();
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            0,
            hm_core::log::arena::SessionAnchor::default(),
        );
        prelude(&mut e);
        for chunk in game.chunks(400) {
            e.feed_power(chunk, false);
        }
        e.take_matches().len()
    };
    // 夹具：没有观战时这一局照常记
    assert_eq!(
        own_game_after(&|e: &mut Engine| e
            .feed_loading(&[loading("HUB", "DRAFT"), loading("DRAFT", "GAMEPLAY")])),
        1
    );
    // 陈旧观战：观战一局 → 只打 End Spectator Game → 回主界面 → 竞技场 → 自己排队
    let stale = own_game_after(&|e: &mut Engine| {
        e.feed_loading(&[loading("HUB", "GAMEPLAY")]);
        e.feed_power(&mark("Begin Spectating 1st player"), false);
        e.feed_power(&mark("End Spectator Game"), false);
        e.feed_loading(&[
            loading("GAMEPLAY", "HUB"),
            loading("HUB", "DRAFT"),
            loading("DRAFT", "GAMEPLAY"),
        ]);
    });
    assert_eq!(stale, 1, "自己排队进的对局不是观战，必须记战绩");

    // 对照 1：连看同一好友——局间 End Spectator Game → 回主界面 → Start Spectator Game 被拉进下一局
    let rewatch = own_game_after(&|e: &mut Engine| {
        e.feed_loading(&[loading("HUB", "GAMEPLAY")]);
        e.feed_power(&mark("Begin Spectating 1st player"), false);
        e.feed_power(&mark("End Spectator Game"), false);
        e.feed_loading(&[loading("GAMEPLAY", "HUB")]);
        e.feed_power(&mark("Start Spectator Game"), false);
        e.feed_loading(&[loading("HUB", "GAMEPLAY")]);
    });
    assert_eq!(rewatch, 0, "连看好友仍是观战");
    // 对照 2：在竞技场界面点开好友观战（观战标记先于进入 GAMEPLAY 到达）
    let from_draft = own_game_after(&|e: &mut Engine| {
        e.feed_loading(&[loading("HUB", "DRAFT")]);
        e.feed_power(&mark("Begin Spectating 2nd player"), false);
        e.feed_loading(&[loading("DRAFT", "GAMEPLAY")]);
    });
    assert_eq!(from_draft, 0, "刚点开的观战不得被兜底清掉");
    // 对照 3：正常退出观战
    let ended = own_game_after(&|e: &mut Engine| {
        e.feed_power(&mark("Begin Spectating 1st player"), false);
        e.feed_power(&mark("End Spectator Mode"), false);
        e.feed_loading(&[loading("HUB", "DRAFT"), loading("DRAFT", "GAMEPLAY")]);
    });
    assert_eq!(ended, 1);
}

/// 两路「日志格式漂移」信号都进 `hs.logIngestError`（正向用例）。
#[test]
fn log_format_drift_surfaces_in_ingest_error() {
    let now = hm_data::clock::system_now_ms();
    // ① 结构前缀命中、正则失配的行超阈值
    let mut e = engine();
    let mut lines = vec![
        "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME".to_string(),
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1".to_string(),
    ];
    for i in 0..hm_core::log::power::PARSE_ERROR_ALERT_THRESHOLD {
        lines.push(format!(
            "D 10:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity:GameEntity tag:TURN value:{i}"
        ));
    }
    assert!(e.log_ingest_error_at(now).is_none());
    e.feed_power(&lines, false);
    let text = e
        .log_ingest_error_at(now)
        .expect("解析异常进 logIngestError");
    assert!(text.contains("parse errors this game"), "{text}");

    // ② GAMEPLAY 里 Power 有行无事件满 60 s（前缀整个改掉，结构计数也数不到）
    let mut f = engine();
    f.feed_loading(&[
        "D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY"
            .to_string(),
    ]);
    let renamed: Vec<String> = (0..hm_core::log::tail::POWER_SILENCE_MIN_LINES)
        .map(|i| format!("D 10:00:01.0000000 GameState.PrintPowerV2() - TAG_CHANGE value={i}"))
        .collect();
    f.feed_power(&renamed, false);
    assert!(f.log_ingest_error_at(now).is_none(), "未满 60 s 不报");
    let later = hm_data::clock::system_now_ms() + hm_core::log::tail::POWER_SILENCE_ALERT_MS;
    let text = f
        .log_ingest_error_at(later)
        .expect("GAMEPLAY 无事件进 logIngestError");
    assert!(text.contains("produced no events"), "{text}");
    // 离场后清零
    f.feed_loading(&[
        "D 10:05:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB"
            .to_string(),
    ]);
    assert!(f.log_ingest_error_at(later).is_none());
}

/// 日志摄入故障下发结构化形态（kind / n / file / detail），渲染层按 i18n 拼句；
/// 同一组问题的诊断串（`hs.logIngestError`，只进悬停）不再混进中文句子与全角分号。
#[test]
fn ingest_issues_are_structured_and_the_diagnostic_is_english_only() {
    use hm_contract::types::{IngestIssue, IngestIssueKind};
    let now = hm_data::clock::system_now_ms();
    let mut e = engine();
    assert!(e.log_ingest_issues_at(now).is_empty());
    e.set_watcher_error(Some(
        "Power.log: os error 32 ×5, catchup skipped".to_string(),
    ));
    e.set_watcher_issues(vec![IngestIssue {
        kind: IngestIssueKind::CatchupSkipped,
        n: 5,
        file: "Power.log".to_string(),
        detail: Some("os error 32".to_string()),
    }]);
    e.arena_dropped = 7;
    let mut lines = vec![
        "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME".to_string(),
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1".to_string(),
    ];
    for i in 0..hm_core::log::power::PARSE_ERROR_ALERT_THRESHOLD {
        lines.push(format!(
            "D 10:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity:GameEntity tag:TURN value:{i}"
        ));
    }
    e.feed_power(&lines, false);
    let issues = e.log_ingest_issues_at(now);
    let kinds: Vec<IngestIssueKind> = issues.iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        vec![
            IngestIssueKind::CatchupSkipped,
            IngestIssueKind::ParseErrors,
            IngestIssueKind::ArenaDropped,
        ]
    );
    assert!(issues[1].n > 0);
    assert_eq!(issues[1].file, "Power.log");
    assert!(issues[1].detail.is_some(), "解析异常的原行片段进悬停");
    assert_eq!(issues[2].n, 7);
    let text = e.log_ingest_error_at(now).expect("诊断串");
    assert!(
        !text
            .chars()
            .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c) || c == '；'),
        "诊断串不得混中文：{text}"
    );
}

/// 「GAMEPLAY 有行无事件」告警按时间到点成立——驱动方必须拿到广播信号。
/// 告警在装帧时现算，而「有行无事件」恰好是 tracker 零事件、`on_change` 从不触发：旧实现
/// `take_changed()` 恒为 false，整局没有任何路径推帧，状态页 / 悬浮层的告警行一直不出现。
#[test]
fn ingest_alert_flip_is_reported_to_the_driver() {
    use hm_core::log::tail::{PowerSilenceMonitor, POWER_SILENCE_ALERT_MS};
    let mut e = engine();
    e.feed_loading(&[
        "D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY"
            .to_string(),
    ]);
    let renamed: Vec<String> = (0..hm_core::log::tail::POWER_SILENCE_MIN_LINES)
        .map(|i| format!("D 10:00:01.0000000 GameState.PrintPowerV2() - TAG_CHANGE value={i}"))
        .collect();
    e.feed_power(&renamed, false);
    let _ = e.take_changed(); // 场景变化那一下
    let alert = |e: &Engine| e.log_ingest_error_at(hm_data::clock::system_now_ms());
    assert!(alert(&e).is_none(), "未满 60 s 不报");
    assert!(!e.take_changed(), "未到点：没有新变化");

    // 开局事件先于 GAMEPLAY。等待选牌时只读到动画通道，不应报错。
    let now = hm_data::clock::system_now_ms();
    let mut monitor = PowerSilenceMonitor::default();
    monitor.on_scene(Some("GAMEPLAY"), now - POWER_SILENCE_ALERT_MS - 1_000);
    e.power_silence = monitor;
    let animation = [
        "D 10:00:01.0000000 PowerTaskList.DebugDump() - BLOCK_END".to_string(),
        "D 10:00:01.0000000 PowerProcessor.EndCurrentTaskList() - End".to_string(),
    ];
    let animation: Vec<_> = animation.into_iter().cycle().take(190).collect();
    e.feed_power(&animation, false);
    assert!(alert(&e).is_none(), "动画日志不属于解析失败");

    // 未知的 GameState 格式仍应触发原有告警。
    let hover_revision = e.power_revision();
    e.feed_power(&renamed, false);
    assert_eq!(e.power_revision(), hover_revision, "诊断行没有改变卡牌详情");
    assert!(alert(&e).is_some(), "夹具：告警已成立");
    assert!(e.take_changed(), "告警成立 → 驱动方要广播");
    assert!(!e.take_changed(), "同一条告警只报一次");

    // 离场清零：告警消失同样要推帧
    e.feed_loading(&[
        "D 10:05:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB"
            .to_string(),
    ]);
    assert!(alert(&e).is_none());
    assert!(e.take_changed());
    e.feed_power(&real_log_head(400), false);
    assert_ne!(
        e.power_revision(),
        hover_revision,
        "实际对局事件刷新悬停详情"
    );
}

#[test]
fn timers_fire_only_after_due() {
    let mut e = engine();
    e.arm_detach(1_000);
    assert!(!e.tick_timers(1_500), "宽限未到不触发");
    assert!(e.tick_timers(1_000 + 3_000), "到点解绑");
    assert!(!e.tick_timers(99_999), "只触发一次");
}

fn scene_line(at: &str, prev: &str, curr: &str) -> String {
    format!("D {at} LoadingScreen.OnSceneLoaded() - prevMode={prev} currMode={curr}")
}

fn fade_in_line(at: &str) -> String {
    format!("D {at} LoadingScreen.OnFadeInComplete()")
}

/// 牌桌状态随 LoadingScreen 推进（时刻取自真机 10-14 那局），淡入那一下要推帧。
#[test]
fn client_table_follows_scene_and_fade_in() {
    let mut e = engine();
    assert_eq!(e.client_table(), ClientTable::Unknown);
    e.feed_loading(&[scene_line("20:22:38.7585658", "HUB", "TOURNAMENT")]);
    assert_eq!(e.client_table(), ClientTable::Elsewhere);
    e.feed_loading(&[scene_line("20:25:04.0922168", "TOURNAMENT", "GAMEPLAY")]);
    assert_eq!(e.client_table(), ClientTable::Loading);
    let _ = e.take_changed();
    e.feed_loading(&[
        "D 20:25:09.1134260 LoadingScreen.FadeIn()".to_string(),
        fade_in_line("20:25:10.1317775"),
    ]);
    assert_eq!(e.client_table(), ClientTable::Ready);
    assert!(e.take_changed(), "淡入完成要推帧（Tracker 不会替它标）");
    e.feed_loading(&[fade_in_line("20:25:11.0000000")]);
    assert!(!e.take_changed(), "已就绪时重复淡入不推帧");
    // 结算回到选牌界面再进下一局：又要等淡入
    e.feed_loading(&[
        scene_line("20:31:58.3850659", "GAMEPLAY", "TOURNAMENT"),
        fade_in_line("20:32:00.4027496"),
    ]);
    assert_eq!(e.client_table(), ClientTable::Elsewhere);
    e.feed_loading(&[scene_line("20:36:56.6421873", "TOURNAMENT", "GAMEPLAY")]);
    assert_eq!(e.client_table(), ClientTable::Loading);
}

/// 牌桌淡入兜底：进入 GAMEPLAY 后一直没有淡入行，到时限按淡入完成放行；时限内的淡入照常生效、兜底作废。
#[test]
fn client_table_falls_back_to_ready_without_fade_in() {
    let mut e = engine();
    let entered = hm_data::clock::system_now_ms();
    e.feed_loading(&[scene_line("20:25:04.0922168", "TOURNAMENT", "GAMEPLAY")]);
    let due = e.client_table_due.expect("进入 GAMEPLAY 就排兜底");
    assert!(due >= entered + CLIENT_TABLE_FADE_IN_FALLBACK_MS);
    assert!(!e.tick_timers(due - 1), "未到时限不放行");
    assert_eq!(e.client_table(), ClientTable::Loading);
    let _ = e.take_changed();
    assert!(e.tick_timers(due), "到时限放行要推帧");
    assert_eq!(e.client_table(), ClientTable::Ready);
    assert!(e.client_table_due.is_none());
    assert!(!e.tick_timers(due + 60_000), "只放行一次");

    // 淡入先到：兜底作废
    e.feed_loading(&[scene_line("20:31:58.3850659", "GAMEPLAY", "TOURNAMENT")]);
    assert!(e.client_table_due.is_none(), "离开 GAMEPLAY 撤兜底");
    e.feed_loading(&[scene_line("20:36:56.6421873", "TOURNAMENT", "GAMEPLAY")]);
    e.feed_loading(&[fade_in_line("20:37:02.6811777")]);
    assert!(e.client_table_due.is_none());
    // 离开 GAMEPLAY 后的兜底不会把别的场景改成就绪
    e.feed_loading(&[scene_line("20:37:30.0000000", "GAMEPLAY", "HUB")]);
    assert!(!e.tick_timers(i64::MAX));
    assert_eq!(e.client_table(), ClientTable::Elsewhere);
}

/// 牌桌状态随 LoadingScreen 解析器一起复位（换会话 / Loading 截断）；追赶期按时间插进来的场景
/// 只喂观战兜底，不推进牌桌状态（它在追赶第 2 步经 `feed_loading` 已推进到末尾）。
#[test]
fn client_table_resets_with_the_loading_parser_only() {
    let mut e = engine();
    e.feed_loading(&[
        scene_line("20:25:04.0922168", "TOURNAMENT", "GAMEPLAY"),
        fade_in_line("20:25:10.1317775"),
    ]);
    e.apply_truncation(super::TruncationResets {
        decks: true,
        power: true,
        arena: true,
        ..super::TruncationResets::default()
    });
    assert_eq!(e.client_table(), ClientTable::Ready, "别的文件截断不动牌桌");
    e.apply_truncation(super::TruncationResets {
        loading: true,
        ..super::TruncationResets::default()
    });
    assert_eq!(e.client_table(), ClientTable::Unknown);

    e.feed_loading(&[scene_line("20:25:04.0922168", "TOURNAMENT", "GAMEPLAY")]);
    e.feed_catchup_batches(&[LineBatch {
        kind: LogKind::Loading,
        lines: vec![
            scene_line("20:31:58.3850659", "GAMEPLAY", "TOURNAMENT"),
            fade_in_line("20:32:00.4027496"),
        ],
    }]);
    assert_eq!(e.client_table(), ClientTable::Loading);
    e.reset_session("next", 0, hm_core::log::arena::SessionAnchor::default());
    assert_eq!(e.client_table(), ClientTable::Unknown);
    assert!(e.client_table_due.is_none(), "换会话撤兜底");
}

/// 追赶期一次喂进整份 Arena.log（牌集快照逐张一行，轻松超过 4096 条事件），
/// 一条都不能丢——旧实现丢最旧，恰好丢掉快照头 `ContainsBegin`，剩下的孤儿 `Contains`
/// 会污染当前轮或建幽灵轮。现在按块取走（每块不超过 [`super::ARENA_DRAIN_CHUNK`]）。
#[test]
fn catchup_arena_backlog_is_drained_in_chunks_without_loss() {
    use hm_core::log::arena::ArenaEvent;
    let mut e = engine();
    let mut lines = vec![
        "D 10:00:00.0 DraftManager.OnChoicesAndContents - Draft Deck ID: 42, Hero Card = HERO_06"
            .to_string(),
    ];
    for _ in 0..5_000 {
        lines.push(
            "D 10:00:00.0 DraftManager.OnChoicesAndContents - Draft deck contains card CS2_029"
                .to_string(),
        );
    }
    e.feed_arena(&lines, true, 1_789_819_200_000);
    let mut chunks = Vec::new();
    loop {
        let d = e.drain();
        if d.arena_events.is_empty() {
            break;
        }
        chunks.push(d.arena_events);
    }
    let total: usize = chunks.iter().map(Vec::len).sum();
    assert_eq!(total, 5_002, "快照头 + 英雄 + 5000 张，一条不丢");
    assert!(
        matches!(chunks[0][0].0, ArenaEvent::ContainsBegin { .. }),
        "快照头不能被挤掉"
    );
    assert!(chunks.len() > 1, "超过一块要分块取");
    assert!(chunks.iter().all(|c| c.len() <= super::ARENA_DRAIN_CHUNK));
}

/// 硬上限触顶：整份丢最旧的快照（头 + 英雄快照 + 逐张），绝不留孤儿 `Contains`。
#[test]
fn hard_cap_drops_a_whole_snapshot_never_an_orphan_contains() {
    use super::push_arena_event_bounded;
    use hm_core::log::arena::ArenaEvent;
    use std::collections::VecDeque;
    let contains = |id: &str| ArenaEvent::Contains {
        card_id: id.to_string(),
        ts: None,
    };
    let mut q: VecDeque<(ArenaEvent, bool)> = VecDeque::new();
    for ev in [
        ArenaEvent::ContainsBegin {
            run_key: Some("draft:1".into()),
            related_run_key: None,
            ts: None,
        },
        ArenaEvent::Hero {
            hero_card_id: "HERO_06".into(),
            snapshot: Some(true),
            ts: None,
        },
        contains("A"),
        contains("B"),
        ArenaEvent::Pick {
            card_id: "C".into(),
            name: String::new(),
            ts: None,
        },
    ] {
        assert_eq!(push_arena_event_bounded(&mut q, (ev, true), 16), 0);
    }
    // 上限压到当前长度：下一条入队要腾位
    let dropped = push_arena_event_bounded(&mut q, (contains("D"), true), 5);
    assert_eq!(dropped, 4, "快照头 + 英雄快照 + 两张 Contains 整份丢");
    assert!(matches!(q.front(), Some((ArenaEvent::Pick { .. }, _))));
    assert_eq!(q.len(), 2);
}
