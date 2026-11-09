use super::{
    assemble_scoped, hot_frame_json, is_hot_skipped, splice_seq, split_state_shards, Broadcaster,
    EmitTarget, FrameAudience, ScopedField, ShardValue, StateFrame, I18N_CHANNEL, STATE_CHANNEL,
    STATE_SHARD_CHANNEL, STATE_SHARD_KEYS,
};
use serde_json::{json, Map, Value};
use std::sync::Arc;

fn state(seq: i64, turn: i64, settings: Value) -> Map<String, Value> {
    let Value::Object(m) = json!({
        "seq": seq,
        "lang": "zh-CN",
        "game": { "turn": turn },
        "settings": settings,
        "metaStats": { "a": 1 },
        "bgPool": null,
    }) else {
        unreachable!()
    };
    m
}

fn frame(seq: i64, turn: i64, settings: Value) -> StateFrame {
    StateFrame::from_state_map(&state(seq, turn, settings))
}

fn dict() -> Arc<str> {
    Arc::from(r#"{"k":"v"}"#)
}

#[test]
fn shard_keys_match_ts() {
    assert_eq!(
        STATE_SHARD_KEYS,
        [
            "settings",
            "metaStats",
            "metaStatsSources",
            "metaStatsSample",
            "cloud",
            "bgPool",
            "skin"
        ]
    );
}

#[test]
fn split_moves_only_registered_keys() {
    let (hot, shards) = split_state_shards(&state(1, 3, json!({"lang":"zh-CN"})));
    assert!(hot.contains_key("game"));
    assert!(!hot.contains_key("settings"));
    assert!(!hot.contains_key("metaStats"));
    // 缺席的分片键不会被凭空造出来
    assert!(!shards.contains_key("cloud"));
    assert_eq!(shards.len(), 3, "settings / metaStats / bgPool");
}

#[test]
fn frame_round_trips_to_the_full_state() {
    let s = state(7, 3, json!({"a":1}));
    let f = StateFrame::from_state_map(&s);
    assert_eq!(f.seq, 7);
    assert_eq!(f.lang, "zh-CN");
    assert!(!f.hot_map().contains_key("seq"));
    assert!(!f.hot_map().contains_key("settings"));
    assert_eq!(f.to_state_map(), s);
}

#[test]
fn fingerprint_ignores_seq_and_payload_carries_it() {
    let a = frame(1, 3, json!({}));
    let b = frame(999, 3, json!({}));
    assert_eq!(a.hot_key, b.hot_key, "只有 seq 不同的两帧指纹相同");
    assert_ne!(a.hot_key, frame(1, 4, json!({})).hot_key);
    // 下发载荷 = 同一串热帧 JSON 前面拼上 seq（不再二次序列化）
    let payload: Value = serde_json::from_str(&splice_seq(42, &a.hot_json)).expect("合法 JSON");
    assert_eq!(payload["seq"], json!(42));
    assert_eq!(payload["game"]["turn"], json!(3));
    assert_eq!(splice_seq(5, "{}"), r#"{"seq":5}"#);
}

/// 热帧由类型化 `AppState` 一次直出，与旧路径（`to_value` → 摘键 → `to_string`）
/// 逐字节相同——字段序、`null` 的写法、浮点与整数的形态都不变。
#[test]
fn hot_frame_json_matches_the_value_tree_path() {
    use hm_contract::types::{AppState, CardsDbVM, GameVM, HsVM};
    let mut st = AppState {
        seq: 41,
        arena_revision: 3,
        matches_revision: 9,
        lang: "zh-CN".to_string(),
        game: GameVM {
            in_game: true,
            turn: 7,
            ..GameVM::default()
        },
        hs: HsVM {
            app_version: Some("0.9.0".to_string()),
            ..HsVM::default()
        },
        cards_db: CardsDbVM {
            count: 12,
            ..CardsDbVM::default()
        },
        meta_stats_sample: true,
        ..AppState::default()
    };
    st.i18n.insert("k".to_string(), "v".to_string());
    let direct = hot_frame_json(&st).expect("直出");
    let Value::Object(mut tree) = serde_json::to_value(&st).expect("旧路径") else {
        unreachable!()
    };
    tree.retain(|k, _| !is_hot_skipped(k));
    let old = serde_json::to_string(&tree).expect("旧路径");
    assert_eq!(direct, old);
    let parsed: Value = serde_json::from_str(&direct).expect("合法 JSON");
    for key in [
        "seq",
        "i18n",
        "settings",
        "bgPool",
        "metaStatsSample",
        "cloud",
    ] {
        assert!(parsed.get(key).is_none(), "{key} 不进热帧");
    }
    assert_eq!(parsed["game"]["turn"], json!(7));
    // 非结构体一律拒绝（热帧只接受顶层结构体）
    assert!(hot_frame_json(&json!({"a": 1})).is_err());
    assert!(hot_frame_json(&3_i64).is_err());
}

/// 受众字段按 `scoped` 的顺序追加在热帧末尾；全量是各受众的并集，与全量相同的受众不列出，
/// 列出的受众按自己的版本拼（`None` = 整键不带）。
/// 测试用热帧主体：只有 `lang`（主窗投影收）。
#[derive(serde::Serialize)]
struct LangOnly {
    lang: &'static str,
}

/// 测试用热帧主体：没有顶层字段（`{}`）。
#[derive(serde::Serialize)]
struct NoFields {}

fn lang_body() -> super::HotBody {
    super::hot_frame_body(&LangOnly { lang: "zh-CN" }).expect("热帧")
}

#[test]
fn assemble_scoped_appends_fields_and_trims_per_audience() {
    let status = ScopedField {
        key: "status",
        full: Some(r#"{"health":1,"page":{"rows":[]}}"#.to_string()),
        views: vec![(FrameAudience::Overlay, Some(r#"{"health":1}"#.to_string()))],
    };
    let (full, views) = assemble_scoped(&lang_body(), std::slice::from_ref(&status));
    assert_eq!(
        full,
        r#"{"lang":"zh-CN","status":{"health":1,"page":{"rows":[]}}}"#
    );
    assert_eq!(
        views.len(),
        1,
        "主窗与全量相同：不列；主窗投影收 lang / status，也与全量相同"
    );
    assert_eq!(views[0].0, FrameAudience::Overlay);
    assert_eq!(&*views[0].1, r#"{"lang":"zh-CN","status":{"health":1}}"#);

    // 悬浮层类专属字段（主窗整键不带，批 4 OverlayVM 的挂法）：三个受众各有一份裁剪版
    let overlay_only =
        ScopedField::overlay_only("overlay", Some(r#"{"phase":"game"}"#.to_string()));
    let empty = super::hot_frame_body(&NoFields {}).expect("热帧");
    assert_eq!(empty, super::HotBody::empty());
    let (full, views) = assemble_scoped(&empty, &[status, overlay_only]);
    assert_eq!(
        full, r#"{"status":{"health":1,"page":{"rows":[]}},"overlay":{"phase":"game"}}"#,
        "空对象不补逗号"
    );
    assert_eq!(
        views
            .iter()
            .find(|(a, _)| *a == FrameAudience::MainProjection)
            .map(|(_, json)| json.to_string())
            .as_deref(),
        Some(r#"{"status":{"health":1,"page":{"rows":[]}}}"#),
        "主窗投影：status 收整份、overlay 不在键表里"
    );
    let view = |audience: FrameAudience| {
        views
            .iter()
            .find(|(a, _)| *a == audience)
            .map(|(_, json)| json.to_string())
    };
    assert_eq!(
        view(FrameAudience::Main).as_deref(),
        Some(r#"{"status":{"health":1,"page":{"rows":[]}}}"#)
    );
    assert_eq!(
        view(FrameAudience::Overlay).as_deref(),
        Some(r#"{"status":{"health":1},"overlay":{"phase":"game"}}"#)
    );
    for (_, json) in &views {
        serde_json::from_str::<Value>(json).expect("合法 JSON");
    }

    // 没有受众字段 / 本帧没有这个键：原样，没有裁剪版（热帧主体只有主窗投影收的键）
    let (same, none) = assemble_scoped(&lang_body(), &[]);
    assert_eq!(same, r#"{"lang":"zh-CN"}"#);
    assert!(none.is_empty());
    let (same, none) = assemble_scoped(&lang_body(), &[ScopedField::overlay_only("overlay", None)]);
    assert_eq!(same, r#"{"lang":"zh-CN"}"#);
    assert!(none.is_empty(), "缺席的悬浮层字段不造出裁剪版");
    assert_eq!(FrameAudience::of_label("main"), FrameAudience::Main);
    assert_eq!(FrameAudience::of_label("overlay"), FrameAudience::Overlay);
    assert_eq!(
        FrameAudience::of_label("panel-deck"),
        FrameAudience::Overlay
    );
}

/// 裁剪版挂在热帧上（拼好 seq），字典不裁剪，分片只给只收部分键的受众（主窗投影）裁；
/// `renderer-ready` 的补发同样带上。
#[test]
fn hot_frame_carries_audience_views_with_seq() {
    let mut f = frame(5, 1, json!({"a":1}));
    f.views = vec![(FrameAudience::Overlay, Arc::from(r#"{"lang":"zh-CN"}"#))];
    let mut b = Broadcaster::new();
    let out = b.flush(&f, &dict());
    let channels: Vec<_> = out.iter().map(|e| e.channel).collect();
    assert_eq!(
        channels,
        vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]
    );
    assert!(out[0].views.is_empty(), "字典不裁剪");
    let shard_views: Vec<(FrameAudience, &str)> =
        out[1].views.iter().map(|(a, j)| (*a, &**j)).collect();
    assert_eq!(
        shard_views,
        vec![(FrameAudience::MainProjection, r#"{"settings":{"a":1}}"#)],
        "分片只有主窗投影一份裁剪版（metaStats / bgPool 不收），悬浮层与没声明的主窗收全量"
    );
    assert_eq!(out[2].views.len(), 1);
    assert_eq!(&*out[2].views[0].1, r#"{"seq":5,"lang":"zh-CN"}"#);
    assert_eq!(
        out[2].payload_value()["game"]["turn"],
        json!(1),
        "全量载荷照旧"
    );
    let ready = b.on_renderer_ready("overlay", &f, &dict());
    assert_eq!(
        ready.last().map(|e| e.views.len()),
        Some(1),
        "补发的热帧同样带裁剪版"
    );
    assert!(ready[0].views.is_empty(), "补发的字典不裁剪");
    assert_eq!(ready[1].channel, STATE_SHARD_CHANNEL);
    assert_eq!(
        ready[1].views.iter().map(|(a, _)| *a).collect::<Vec<_>>(),
        vec![FrameAudience::MainProjection],
        "补发的分片同样带主窗投影那份"
    );
}

#[test]
fn broadcast_order_is_i18n_then_shard_then_state() {
    let mut b = Broadcaster::new();
    let out = b.flush(&frame(1, 1, json!({"a":1})), &dict());
    let channels: Vec<_> = out.iter().map(|e| e.channel).collect();
    assert_eq!(
        channels,
        vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]
    );
    // 载荷语义与旧实现一致：字典原样、分片按键、热帧带 seq 且不含分片
    assert_eq!(out[0].payload_value(), json!({"k":"v"}));
    assert_eq!(
        out[1].payload_value(),
        json!({ "settings": {"a":1}, "metaStats": {"a":1}, "bgPool": null })
    );
    let hot = out[2].payload_value();
    assert_eq!(hot["seq"], json!(1));
    assert_eq!(hot["game"]["turn"], json!(1));
    assert!(hot.get("settings").is_none());
}

/// 常规广播每条消息只投递一次、目标是全局——与窗口数无关。
/// 旧实现按窗口逐条定向（K 扇窗 K 条），在 tauri 里即 K² 次 eval。
#[test]
fn broadcast_is_one_global_emit_per_message() {
    let mut b = Broadcaster::new();
    let first = b.flush(&frame(1, 1, json!({"a":1})), &dict());
    assert_eq!(first.len(), 3, "字典 / 分片 / 热帧各一条");
    assert!(first.iter().all(|e| e.target == EmitTarget::All));
    let next = b.flush(&frame(2, 2, json!({"a":1})), &dict());
    assert_eq!(next.len(), 1, "只有热帧变了：一条全局热帧");
    assert_eq!(next[0].channel, STATE_CHANNEL);
    assert_eq!(next[0].target, EmitTarget::All);
}

#[test]
fn unchanged_hot_frame_is_skipped_but_shard_change_still_sends() {
    let mut b = Broadcaster::new();
    b.flush(&frame(1, 1, json!({"a":1})), &dict());
    // 同样内容、只有 seq 变：整帧跳过
    let again = b.flush(&frame(2, 1, json!({"a":1})), &dict());
    assert!(again.is_empty(), "热帧没变、分片没变就整帧跳过");
    // settings 变了：热帧仍没变，但分片必须补，且同一批里热帧也跟着发
    let shard_only = b.flush(&frame(3, 1, json!({"a":2})), &dict());
    let ch: Vec<_> = shard_only.iter().map(|e| e.channel).collect();
    assert_eq!(ch, vec![STATE_SHARD_CHANNEL, STATE_CHANNEL]);
    // 只发变了的那一片
    assert_eq!(
        shard_only[0].payload_value(),
        json!({ "settings": {"a":2} })
    );
    // 热帧真变了：一条热帧
    let hot = b.flush(&frame(4, 2, json!({"a":2})), &dict());
    assert_eq!(hot.len(), 1);
    assert_eq!(hot[0].channel, STATE_CHANNEL);
}

/// 分片按 revision 判变：同 rev 视为没变（不看内容），rev 变了才发。
#[test]
fn shards_are_compared_by_revision_not_by_value() {
    let mut b = Broadcaster::new();
    let mut f = frame(1, 1, json!({"a":1}));
    f.shards
        .push(("cloud", ShardValue::versioned(7, Arc::new(json!({"x":1})))));
    b.flush(&f, &dict());
    // 同 rev、内容不同：存储层保证同 rev ⇒ 同内容，这里刻意违反以证明不做深比较
    let mut same_rev = frame(2, 2, json!({"a":1}));
    same_rev
        .shards
        .push(("cloud", ShardValue::versioned(7, Arc::new(json!({"x":2})))));
    let out = b.flush(&same_rev, &dict());
    assert!(
        out.iter().all(|e| e.channel == STATE_CHANNEL),
        "rev 没变不发分片"
    );
    let mut bumped = frame(3, 3, json!({"a":1}));
    bumped
        .shards
        .push(("cloud", ShardValue::versioned(8, Arc::new(json!({"x":2})))));
    let out = b.flush(&bumped, &dict());
    assert_eq!(out[0].channel, STATE_SHARD_CHANNEL);
    assert_eq!(out[0].payload_value(), json!({ "cloud": {"x":2} }));
}

#[test]
fn i18n_resent_only_on_language_change() {
    let mut b = Broadcaster::new();
    let first = b.flush(&frame(1, 1, json!({"a":1})), &dict());
    assert_eq!(first[0].channel, I18N_CHANNEL);
    // 同语言：热帧变了也不再带字典
    let same = b.flush(&frame(2, 2, json!({"a":1})), &dict());
    assert!(same.iter().all(|e| e.channel != I18N_CHANNEL));

    let mut en = state(3, 2, json!({"a":1}));
    en.insert("lang".to_string(), Value::from("en-US"));
    let out = b.flush(&StateFrame::from_state_map(&en), &dict());
    assert_eq!(out[0].channel, I18N_CHANNEL);
    assert_eq!(out[0].target, EmitTarget::All);
}

#[test]
fn renderer_ready_resends_full_snapshot_to_that_window_only() {
    let mut b = Broadcaster::new();
    b.flush(&frame(1, 1, json!({"a":1})), &dict());
    // 页面刷新：同样的状态也必须整份重发，且只发给这一扇窗
    let out = b.on_renderer_ready("main", &frame(2, 1, json!({"a":1})), &dict());
    let ch: Vec<_> = out.iter().map(|e| e.channel).collect();
    assert_eq!(ch, vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]);
    assert!(out
        .iter()
        .all(|e| e.target == EmitTarget::Window("main".to_string())));
    // 分片是全量（不是增量）
    assert_eq!(
        out[1].payload_value(),
        json!({ "settings": {"a":1}, "metaStats": {"a":1}, "bgPool": null })
    );
    // 补发不该动全局水位：紧接着的一次广播仍认为热帧没变
    let after = b.flush(&frame(3, 1, json!({"a":1})), &dict());
    assert!(after.is_empty());
}

/// 补发给刷新的那扇窗之后，别的窗口仍要拿到这一帧新内容。
///
/// 旧实现在补发里把热帧水位推进到新内容：紧接着的广播判「没变」，
/// 没刷新的窗口（悬浮层）永远停在旧帧上，直到内容再变一次。
#[test]
fn renderer_ready_does_not_starve_other_windows_of_a_new_frame() {
    let mut b = Broadcaster::new();
    b.flush(&frame(1, 1, json!({"a":1})), &dict());
    // 主窗刷新时内容恰好变了（turn 1 → 2），分片也变了
    let ready = b.on_renderer_ready("main", &frame(2, 2, json!({"a":2})), &dict());
    assert!(ready.iter().any(|e| e.channel == STATE_CHANNEL));
    // 同一份新内容的下一次广播：悬浮层还没收到过 turn 2 与新分片，必须全局再发
    let next = b.flush(&frame(3, 2, json!({"a":2})), &dict());
    let ch: Vec<_> = next.iter().map(|e| e.channel).collect();
    assert_eq!(
        ch,
        vec![STATE_SHARD_CHANNEL, STATE_CHANNEL],
        "悬浮层被饿死在旧帧上"
    );
    assert!(next.iter().all(|e| e.target == EmitTarget::All));
}

/* ─────────── 订阅时声明受众（主窗投影） ─────────── */

/// 对局态 7 键都有值的一帧（`seq` / 字典 / 分片照旧不进热帧主体；`status` 由受众字段另挂，同生产装配先摘下）。
fn in_game_state() -> hm_contract::types::AppState {
    use hm_contract::types::{AppState, GameVM};
    AppState {
        seq: 9,
        lang: "zh-CN".to_string(),
        game: GameVM {
            in_game: true,
            turn: 4,
            ..GameVM::default()
        },
        secrets: Some(Default::default()),
        grave: Some(Default::default()),
        board: Some(Default::default()),
        counters: Some(Default::default()),
        effects: Some(Default::default()),
        discover: Some(Default::default()),
        bg: Some(Default::default()),
        session: Some(Default::default()),
        meta_stats_sample: true,
        ..AppState::default()
    }
}

/// 热帧主体逐字段记下的区间：每段恰好是 `"键":值`，按序用逗号拼回即整串热帧；键序与旧路径（`to_value` → 摘键）相同。
#[test]
fn hot_frame_body_records_each_top_level_field() {
    let st = in_game_state();
    let body = super::hot_frame_body(&st).expect("直出");
    assert_eq!(body.json, hot_frame_json(&st).expect("直出"));
    let Value::Object(mut tree) = serde_json::to_value(&st).expect("旧路径") else {
        unreachable!()
    };
    tree.retain(|k, _| !is_hot_skipped(k));
    let keys: Vec<&str> = body.keys().collect();
    let want: Vec<&str> = tree.keys().map(String::as_str).collect();
    assert_eq!(keys, want, "键序同旧路径");
    let mut rebuilt = String::from("{");
    for (i, (key, span)) in body.fields.iter().enumerate() {
        let text = &body.json[span.clone()];
        let value = text
            .strip_prefix(&format!("\"{key}\":"))
            .unwrap_or_else(|| panic!("{key} 段不以 \"键\": 开头：{text}"));
        assert_eq!(
            serde_json::from_str::<Value>(value).expect("值是 JSON"),
            tree[*key],
            "{key}"
        );
        if i > 0 {
            rebuilt.push(',');
        }
        rebuilt.push_str(text);
    }
    rebuilt.push('}');
    assert_eq!(rebuilt, body.json);
}

/// 主窗投影只收 `MAIN_PROJECTION_KEYS`：热帧主体按区间挑（对局态 7 键不收）、受众字段里悬浮层类的不收、`status` 收整份；
/// 收下的每个键与全量逐值相同。没声明受众的主窗这一帧与全量相同、不列裁剪版。
#[test]
fn main_projection_view_keeps_only_projection_keys() {
    let st = in_game_state();
    let body = super::hot_frame_body(&st).expect("直出");
    let status = ScopedField {
        key: "status",
        full: Some(r#"{"health":1,"page":{"rows":[]}}"#.to_string()),
        views: vec![(FrameAudience::Overlay, Some(r#"{"health":1}"#.to_string()))],
    };
    let overlay = ScopedField::overlay_only("overlay", Some(r#"{"phase":"game"}"#.to_string()));
    // 只有悬浮层类字段挂在主窗外：没声明受众的主窗也有一份（少 overlay）
    let (full, views) = assemble_scoped(&body, &[status.clone(), overlay]);
    let full: Map<String, Value> = serde_json::from_str(&full).expect("合法 JSON");
    let view = |audience: FrameAudience| -> Map<String, Value> {
        let json = views
            .iter()
            .find(|(a, _)| *a == audience)
            .map(|(_, json)| json.to_string())
            .expect("该受众有裁剪版");
        serde_json::from_str(&json).expect("合法 JSON")
    };
    let main = view(FrameAudience::Main);
    let lean = view(FrameAudience::MainProjection);
    let dropped: Vec<&str> = full
        .keys()
        .map(String::as_str)
        .filter(|k| !lean.contains_key(*k))
        .collect();
    assert_eq!(
        dropped,
        ["secrets", "grave", "board", "counters", "effects", "discover", "bg", "overlay"],
        "主窗投影少对局态 7 键与悬浮层类字段"
    );
    for (key, value) in &lean {
        assert!(
            hm_contract::ipc::MAIN_PROJECTION_KEYS.contains(&key.as_str()),
            "{key} 不在主窗投影键表里"
        );
        assert_eq!(value, &full[key], "{key} 与全量同值");
    }
    assert_eq!(lean["status"], full["status"], "status 收整份（含 page）");
    // 没声明受众的主窗：对局态 7 键照收（与改造前相同），只少悬浮层类字段
    let mut main_rest = full.clone();
    main_rest.remove("overlay");
    assert_eq!(main, main_rest);

    // 没有悬浮层类字段时：没声明的主窗与全量相同（不列），主窗投影照样有自己那份
    let (_, views) = assemble_scoped(&body, std::slice::from_ref(&status));
    let audiences: Vec<FrameAudience> = views.iter().map(|(a, _)| *a).collect();
    assert_eq!(
        audiences,
        [FrameAudience::Overlay, FrameAudience::MainProjection]
    );
}

/// 声明的受众：只有主窗声明主窗投影才换成 `MainProjection`；没声明 / `null` / 不认识的值 / 非主窗声明，一律按 label。
#[test]
fn declared_audience_only_applies_main_projection_on_the_main_window() {
    let main_projection = json!(hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN);
    assert_eq!(
        FrameAudience::of_subscription("main", Some(&main_projection)),
        FrameAudience::MainProjection
    );
    assert_eq!(
        FrameAudience::of_subscription("main", None),
        FrameAudience::Main,
        "没声明"
    );
    assert_eq!(
        FrameAudience::of_subscription("main", Some(&Value::Null)),
        FrameAudience::Main
    );
    for odd in [json!("overlay"), json!(1), json!({ "keys": ["seq"] })] {
        assert_eq!(
            FrameAudience::of_subscription("main", Some(&odd)),
            FrameAudience::Main,
            "{odd}"
        );
    }
    for label in ["overlay", "panel-deck"] {
        assert_eq!(
            FrameAudience::of_subscription(label, Some(&main_projection)),
            FrameAudience::Overlay,
            "{label} 声明主窗投影不认"
        );
    }
    assert_eq!(FrameAudience::Main.keeps(), None);
    assert_eq!(FrameAudience::Overlay.keeps(), None);
    assert_eq!(
        FrameAudience::MainProjection.keeps(),
        Some(&hm_contract::ipc::MAIN_PROJECTION_KEYS[..])
    );
}

/// 分片对主窗投影只发 settings / cloud / skin：这一批只有 metaStats 类变了时它那份是 `{}`，只有它收的分片变了时
/// 不列裁剪版；悬浮层与没声明的主窗照旧收全量。
#[test]
fn shards_are_trimmed_for_the_main_projection_only() {
    let mut b = Broadcaster::new();
    let shard_view = |out: &[super::Emit]| -> Option<String> {
        out.iter()
            .find(|e| e.channel == STATE_SHARD_CHANNEL)
            .and_then(|e| {
                e.views
                    .iter()
                    .find(|(a, _)| *a == FrameAudience::MainProjection)
                    .map(|(_, json)| json.to_string())
            })
    };
    let first = b.flush(&frame(1, 1, json!({"a":1})), &dict());
    assert_eq!(
        shard_view(&first).as_deref(),
        Some(r#"{"settings":{"a":1}}"#)
    );
    assert_eq!(
        first[1].payload_value(),
        json!({ "settings": {"a":1}, "metaStats": {"a":1}, "bgPool": null }),
        "全量照旧"
    );
    // 只有 metaStats 变了：主窗投影那份是空对象
    let mut meta_only = state(2, 1, json!({"a":1}));
    meta_only.insert("metaStats".to_string(), json!({ "b": 2 }));
    let out = b.flush(&StateFrame::from_state_map(&meta_only), &dict());
    assert_eq!(shard_view(&out).as_deref(), Some("{}"));
    assert_eq!(out[0].payload_value(), json!({ "metaStats": { "b": 2 } }));
    // 只有 settings 变了：主窗投影与全量相同，不列
    let mut settings_only = state(3, 1, json!({"a":2}));
    settings_only.insert("metaStats".to_string(), json!({ "b": 2 }));
    let out = b.flush(&StateFrame::from_state_map(&settings_only), &dict());
    assert_eq!(out[0].channel, STATE_SHARD_CHANNEL);
    assert!(out[0].views.is_empty(), "主窗投影全收：不列");
}

/* ─────────── `get-state` 按受众出快照 ─────────── */

/// 不按键裁的受众（没声明的主窗、悬浮层类）的快照就是 `to_state_map`：全量热帧。
///
/// 主窗投影只留 `MAIN_PROJECTION_KEYS`：热帧取它的裁剪版（`status` 整份，不收对局态 7 键与悬浮层类字段），分片只留
/// settings / cloud / skin，收下的键与全量逐值相同。没算裁剪版的帧按全量取，同样按键裁。
#[test]
fn state_map_for_audience_trims_only_the_main_projection() {
    let body = super::hot_frame_body(&in_game_state()).expect("直出");
    let status = ScopedField {
        key: "status",
        full: Some(r#"{"health":1,"page":{"rows":[]}}"#.to_string()),
        views: vec![(FrameAudience::Overlay, Some(r#"{"health":1}"#.to_string()))],
    };
    let overlay = ScopedField::overlay_only("overlay", Some(r#"{"phase":"game"}"#.to_string()));
    let hot = assemble_scoped(&body, &[status, overlay]);
    let shards = STATE_SHARD_KEYS
        .iter()
        .map(|key| (*key, ShardValue::by_content(json!({ "shard": key }))))
        .collect();
    let frame = StateFrame::new(9, hot, "zh-CN".to_string(), shards);

    // 没声明 / 悬浮层类：与改造前同一条路径、同一串字节
    let whole = frame.to_state_map();
    let old = serde_json::to_string(&whole).expect("序列化");
    for audience in [FrameAudience::Main, FrameAudience::Overlay] {
        assert_eq!(
            serde_json::to_string(&frame.to_state_map_for(audience)).expect("序列化"),
            old,
            "{audience:?}：全量热帧，不按 label 裁"
        );
    }
    assert_eq!(
        whole["status"]["page"],
        json!({ "rows": [] }),
        "全量带 status.page"
    );
    assert!(whole.contains_key("overlay"), "全量带悬浮层类字段");

    // 主窗投影
    let lean = frame.to_state_map_for(FrameAudience::MainProjection);
    let dropped: Vec<&str> = whole
        .keys()
        .map(String::as_str)
        .filter(|k| !lean.contains_key(*k))
        .collect();
    assert_eq!(
        dropped,
        [
            "secrets",
            "grave",
            "board",
            "counters",
            "effects",
            "discover",
            "bg",
            "overlay",
            "metaStats",
            "metaStatsSources",
            "metaStatsSample",
            "bgPool",
        ],
        "只少对局态 7 键、悬浮层类字段与 metaStats 类 / bgPool 分片"
    );
    for (key, value) in &lean {
        assert!(
            hm_contract::ipc::MAIN_PROJECTION_KEYS.contains(&key.as_str()),
            "{key} 不在主窗投影键表里"
        );
        assert_eq!(Some(value), whole.get(key), "{key} 与全量同值");
    }
    assert_eq!(lean.keys().next().map(String::as_str), Some("seq"));
    assert_eq!(lean["status"], whole["status"], "status 收整份（含 page）");

    // 没算裁剪版的帧：按全量取，同样按键裁
    let bare = StateFrame::from_state_map(&state(3, 1, json!({"a":1})));
    assert!(bare.views.is_empty());
    let mut keys: Vec<String> = bare
        .to_state_map_for(FrameAudience::MainProjection)
        .keys()
        .cloned()
        .collect();
    // seq 恒在首位；其余键的先后随 serde_json Map 的实现（preserve_order 是否经 feature 合并打开）而变，不比顺序
    assert_eq!(keys.first().map(String::as_str), Some("seq"));
    keys.sort();
    assert_eq!(keys, ["game", "lang", "seq", "settings"]);
    assert_eq!(
        bare.to_state_map_for(FrameAudience::Main),
        bare.to_state_map()
    );
}
