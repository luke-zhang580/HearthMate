//! stdout 协议（v2）。
//!
//! 硬约束：v1 字段（C# 版侧车 0.5.4 的输出）的**名称、类型、语义、出现条件**一律不变，按 v1 写的
//! 外部消费方不改一行也必须能解析。
//! 新增的只有握手行的 `impl` / `offsetsSource`，与帧里可选的 `bgDuosRating`、`netMiss`、`hoverMiss`、
//! `assemble` / `assembleMiss`、`hsWindow`，老解析器会直接忽略。
//! 序列化用 serde 的结构体字段序 = v1 的拼接顺序，因此输出与 v1 在字节层面同形。

use serde::Serialize;

/// 侧车实现版本。v1（C#）停在 0.5.4；Rust 版重开 1.0.0，协议本身仍向后兼容。
pub const SIDECAR_VERSION: &str = "1.0.0";
/// 实现标识（侧车协议 §2 新增字段）。
pub const IMPL: &str = "rust";
/// mono 模块名，同时是 v1 `module` 字段的取值来源。
pub const MONO_DLL: &str = "mono-2.0-bdwgc.dll";

/// 能力清单：v1 七项 + v2 的 `hsWindow` 与 `assemble`。外部消费方据此判断是否启用侧车跟窗。
pub const CAPABILITIES: [&str; 9] = [
    "scene",
    "rank",
    "bgRating",
    "arenaDraft",
    "hoverCard",
    "bgShop",
    "bgRaces",
    "hsWindow",
    "assemble",
];

/// 一次性诊断值（与 v1 同值）；宿主与外部消费方按它识别偏移疑似失配。
pub const DIAG_OFFSETS_SUSPECT: &str = "offsets-suspect";
/// 炉石进程在，但打不开（权限被拒）：随每个未附着帧下发。
pub const DIAG_ACCESS_DENIED: &str = "access-denied";

#[derive(Serialize)]
pub struct Hello<'a> {
    pub ok: bool,
    pub hello: bool,
    #[serde(rename = "sidecarVersion")]
    pub sidecar_version: &'a str,
    #[serde(rename = "offsetsSchema")]
    pub offsets_schema: &'a str,
    pub capabilities: &'a [&'a str],
    #[serde(rename = "impl")]
    pub impl_name: &'a str,
    #[serde(rename = "offsetsSource")]
    pub offsets_source: String,
}

pub fn hello_line(offsets_schema: &str, offsets_source: String) -> String {
    let hello = Hello {
        ok: true,
        hello: true,
        sidecar_version: SIDECAR_VERSION,
        offsets_schema,
        capabilities: &CAPABILITIES,
        impl_name: IMPL,
        offsets_source,
    };
    serde_json::to_string(&hello).unwrap_or_else(|_| {
        // 握手行必须可发；退化成最小可解析形状而不是静默不发
        format!(
            "{{\"ok\":true,\"hello\":true,\"sidecarVersion\":\"{SIDECAR_VERSION}\",\"offsetsSchema\":\"{offsets_schema}\"}}"
        )
    })
}

/// 段位：三个键恒在，读不到即 null（v1 `HsData.TryRead` 拼的形状）。
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct RankMedal {
    pub league: Option<i32>,
    pub stars: Option<i32>,
    pub legend: Option<i32>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Rank {
    pub standard: RankMedal,
    pub wild: RankMedal,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct DeckSlot {
    #[serde(rename = "cardId")]
    pub card_id: String,
    pub count: i32,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct DeckSlots {
    pub slots: Vec<DeckSlot>,
    #[serde(rename = "deckId", skip_serializing_if = "Option::is_none")]
    pub deck_id: Option<i64>,
    #[serde(rename = "heroPowerCardId", skip_serializing_if = "Option::is_none")]
    pub hero_power_card_id: Option<String>,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct ArenaDecks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<DeckSlots>,
    #[serde(rename = "undergroundDraft", skip_serializing_if = "Option::is_none")]
    pub underground_draft: Option<DeckSlots>,
    #[serde(rename = "undergroundRedraft", skip_serializing_if = "Option::is_none")]
    pub underground_redraft: Option<DeckSlots>,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct ArenaDraft {
    /// 只在恰好 3 张时出现（v1 同）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    /// 与 choices 对齐的礼包子卡；全空时整键省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packages: Option<Vec<Vec<String>>>,
    #[serde(rename = "packagePopup", skip_serializing_if = "Option::is_none")]
    pub package_popup: Option<Vec<String>>,
    #[serde(rename = "undergroundActive", skip_serializing_if = "Option::is_none")]
    pub underground_active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decks: Option<ArenaDecks>,
}

impl ArenaDraft {
    pub fn is_empty(&self) -> bool {
        self.choices.is_none()
            && self.package_popup.is_none()
            && self.underground_active.is_none()
            && self.decks.is_none()
    }
}

/// A visible assembly choice read from the game's own UI. IDs refer to this live
/// game only; the host binds the capture to a match before passing it to core.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssembleEntity {
    pub entity_id: i32,
    pub controller: i32,
    pub card_id: String,
    pub halves: [i32; 2],
    pub target_id: i32,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssembleState {
    pub choice_id: i32,
    pub source_entity_id: i32,
    pub target: AssembleEntity,
    pub choices: Vec<AssembleEntity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_entity_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hovered: Option<AssembleHover>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssembleHover {
    pub entity_id: i32,
    /// 1 = first half, 2 = second half. Never inferred from a card's text.
    pub half: u8,
}

/// 物理像素、屏幕坐标的矩形（侧车协议 §3）。
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(rename = "workX")]
    pub work_x: i32,
    #[serde(rename = "workY")]
    pub work_y: i32,
    #[serde(rename = "workW")]
    pub work_w: i32,
    #[serde(rename = "workH")]
    pub work_h: i32,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    Windowed,
    Borderless,
    Fullscreen,
    #[default]
    Unknown,
}

/// 炉石窗口快照（侧车协议 §3）。`present=false` 时其余字段全省。
#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct HsWindow {
    pub present: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// 窗口句柄原值；线上写成 `0x` 加至少 8 位大写十六进制（如 `0x000A0B2C`）
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "hwnd_hex")]
    pub hwnd: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor: Option<MonitorRect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dpi: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimized: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<WindowMode>,
    pub ts: u64,
}

fn hwnd_hex<S: serde::Serializer>(hwnd: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
    match hwnd {
        Some(h) => s.collect_str(&format_args!("0x{h:08X}")),
        None => s.serialize_none(),
    }
}

impl HsWindow {
    pub fn absent(ts: u64) -> Self {
        HsWindow {
            present: false,
            ts,
            ..Default::default()
        }
    }

    /// 变化检测（侧车协议 §3）：只看 present/frame/client/foreground/minimized/mode，
    /// `ts` 每次都变、`hwnd`/`dpi` 只随上述几项一起变，都不参与比较。
    pub fn changed_from(&self, prev: Option<&HsWindow>) -> bool {
        let Some(p) = prev else { return true };
        self.present != p.present
            || self.frame != p.frame
            || self.client != p.client
            || self.foreground != p.foreground
            || self.minimized != p.minimized
            || self.mode != p.mode
    }
}

/// 炉石 `TAG_ZONE = 49` 中 `HAND` 区的枚举值。
pub const ZONE_HAND: i32 = 3;
/// 炉石 `TAG_ZONE = 49` 中 `SECRET` 区的枚举值。
pub const ZONE_SECRET: i32 = 7;

/// 当前悬停到的卡牌实体（仅用于进程内识别，不随帧 JSON 序列化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoverEntity {
    pub id: i32,
    pub controller: i32,
    pub zone: Option<i32>,
}

/// 快照帧。字段顺序 = HmReader.cs `Snapshot.Capture` 的拼接顺序。
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    pub ok: bool,
    pub attached: bool,
    /// 恒在；未找到进程时为 null（v1 同）
    pub pid: Option<u32>,
    /// 恒在；未附着时为 null（v1 同）
    pub module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assemblies: Option<i32>,
    #[serde(rename = "assemblyCSharp", skip_serializing_if = "Option::is_none")]
    pub assembly_csharp: Option<bool>,
    #[serde(rename = "classCount", skip_serializing_if = "Option::is_none")]
    pub class_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<Rank>,
    #[serde(rename = "bgRating", skip_serializing_if = "Option::is_none")]
    pub bg_rating: Option<i32>,
    /// 战棋 Duo 分（与单人分是两个字段）
    #[serde(rename = "bgDuosRating", skip_serializing_if = "Option::is_none")]
    pub bg_duos_rating: Option<i32>,
    /// 段位 / 战棋分没读全时 NetCache 停在哪一步（诊断串，真机缺陷 #14；读全了不出现）
    #[serde(rename = "netMiss", skip_serializing_if = "Option::is_none")]
    pub net_miss: Option<String>,
    #[serde(rename = "arenaMiss", skip_serializing_if = "Option::is_none")]
    pub arena_miss: Option<String>,
    #[serde(rename = "arenaDraft", skip_serializing_if = "Option::is_none")]
    pub arena_draft: Option<ArenaDraft>,
    #[serde(rename = "hoverCard", skip_serializing_if = "Option::is_none")]
    pub hover_card: Option<String>,
    /// In-process host input for binding this hover to a live entity.
    #[serde(skip)]
    pub hover_entity: Option<HoverEntity>,
    /// 对局中读不到悬停卡的结构性原因（输入单例 / 字段缺失、对象解不出卡号；没悬停不算），真机缺陷 #10
    #[serde(rename = "hoverMiss", skip_serializing_if = "Option::is_none")]
    pub hover_miss: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assemble: Option<AssembleState>,
    #[serde(rename = "assembleMiss", skip_serializing_if = "Option::is_none")]
    pub assemble_miss: Option<String>,
    #[serde(rename = "bgShop", skip_serializing_if = "Option::is_none")]
    pub bg_shop: Option<Vec<String>>,
    #[serde(rename = "bgRaces", skip_serializing_if = "Option::is_none")]
    pub bg_races: Option<Vec<i32>>,
    /// v1 诊断：有类表却读不出场景时附一行字段统计
    #[serde(rename = "l3note", skip_serializing_if = "Option::is_none")]
    pub l3note: Option<String>,
    /// v2 新增
    #[serde(rename = "hsWindow", skip_serializing_if = "Option::is_none")]
    pub hs_window: Option<HsWindow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diag: Option<&'static str>,
}

impl Default for Frame {
    fn default() -> Self {
        Frame {
            ok: true,
            attached: false,
            pid: None,
            module: None,
            assemblies: None,
            assembly_csharp: None,
            class_count: None,
            scene: None,
            rank: None,
            bg_rating: None,
            bg_duos_rating: None,
            net_miss: None,
            arena_miss: None,
            arena_draft: None,
            hover_card: None,
            hover_entity: None,
            hover_miss: None,
            assemble: None,
            assemble_miss: None,
            bg_shop: None,
            bg_races: None,
            l3note: None,
            hs_window: None,
            diag: None,
        }
    }
}

impl Frame {
    pub fn detached(pid: Option<u32>) -> Self {
        Frame {
            pid,
            ..Default::default()
        }
    }

    pub fn attached(pid: u32) -> Self {
        Frame {
            attached: true,
            pid: Some(pid),
            module: Some(format!("{MONO_DLL} found")),
            ..Default::default()
        }
    }

    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|e| err_line(&e.to_string()))
    }
}

/// 错误行：`{"ok":false,"err":"..."}`，外部消费方据此置错误并按未附着处理。
pub fn err_line(msg: &str) -> String {
    #[derive(Serialize)]
    struct Err<'a> {
        ok: bool,
        err: &'a str,
    }
    let msg = if msg.is_empty() { "unknown" } else { msg };
    serde_json::to_string(&Err {
        ok: false,
        err: msg,
    })
    .unwrap_or_else(|_| "{\"ok\":false,\"err\":\"unknown\"}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 关键读取的判定只有排程事实那一份（`offsets-suspect` 计数同一口径）。
    fn has_critical(f: &Frame) -> bool {
        crate::runner::App::new(crate::offsets::embedded_table())
            .sample_facts(f)
            .has_critical
    }

    /// 协议向量照 v1 解析器认的形状写死，确保输出能被按 v1 写的外部解析器吃下。
    #[test]
    fn hello_line_matches_v1_shape() {
        let line = hello_line("unity2019-22/v2", "embedded".to_string());
        assert_eq!(
            line,
            "{\"ok\":true,\"hello\":true,\"sidecarVersion\":\"1.0.0\",\"offsetsSchema\":\"unity2019-22/v2\",\"capabilities\":[\"scene\",\"rank\",\"bgRating\",\"arenaDraft\",\"hoverCard\",\"bgShop\",\"bgRaces\",\"hsWindow\",\"assemble\"],\"impl\":\"rust\",\"offsetsSource\":\"embedded\"}"
        );
        // 旧版宿主 parseSidecarHandshake 的限制：
        // 每个 capability ≤32 字符、最多 16 项；独立侧车 exe 的握手行仍按此口径
        assert!(CAPABILITIES.len() <= 16);
        assert!(CAPABILITIES.iter().all(|c| !c.is_empty() && c.len() <= 32));
        // 同上（sidecarHandshakeCompatible）：offsetsSchema 以 unity2019-22/ 开头
        assert!(crate::offsets::EMBEDDED_SCHEMA.starts_with("unity2019-22/"));
        assert!(SIDECAR_VERSION.len() <= 64);
    }

    #[test]
    fn detached_frame_matches_v1() {
        assert_eq!(
            Frame::detached(None).to_line(),
            "{\"ok\":true,\"attached\":false,\"pid\":null,\"module\":null}"
        );
        assert_eq!(
            Frame::detached(Some(4242)).to_line(),
            "{\"ok\":true,\"attached\":false,\"pid\":4242,\"module\":null}"
        );
    }

    #[test]
    fn rich_attached_frame_matches_v1() {
        let mut f = Frame::attached(1);
        f.assemblies = Some(42);
        f.assembly_csharp = Some(true);
        f.class_count = Some(12);
        f.scene = Some(2);
        f.rank = Some(Rank {
            standard: RankMedal {
                league: Some(5),
                stars: Some(3),
                legend: Some(0),
            },
            wild: RankMedal::default(),
        });
        f.bg_rating = Some(4000);
        assert_eq!(
            f.to_line(),
            "{\"ok\":true,\"attached\":true,\"pid\":1,\"module\":\"mono-2.0-bdwgc.dll found\",\"assemblies\":42,\"assemblyCSharp\":true,\"classCount\":12,\"scene\":2,\"rank\":{\"standard\":{\"league\":5,\"stars\":3,\"legend\":0},\"wild\":{\"league\":null,\"stars\":null,\"legend\":null}},\"bgRating\":4000}"
        );
        assert!(has_critical(&f));
    }

    #[test]
    fn arena_draft_frame_matches_v1() {
        let mut f = Frame::attached(7);
        f.arena_draft = Some(ArenaDraft {
            choices: Some(vec!["CS2_029".into(), "EX1_116".into(), "NEW1_019".into()]),
            packages: Some(vec![vec!["CS2_024".into()], vec![], vec![]]),
            package_popup: Some(vec!["EX1_294".into()]),
            underground_active: Some(true),
            decks: Some(ArenaDecks {
                draft: Some(DeckSlots {
                    slots: vec![DeckSlot {
                        card_id: "CS2_029".into(),
                        count: 2,
                    }],
                    ..DeckSlots::default()
                }),
                underground_draft: Some(DeckSlots::default()),
                underground_redraft: None,
            }),
        });
        let line = f.to_line();
        assert!(line.contains("\"arenaDraft\":{\"choices\":[\"CS2_029\",\"EX1_116\",\"NEW1_019\"]"));
        assert!(line.contains("\"packages\":[[\"CS2_024\"],[],[]]"));
        assert!(line.contains("\"packagePopup\":[\"EX1_294\"]"));
        assert!(line.contains("\"undergroundActive\":true"));
        assert!(line.contains("\"decks\":{\"draft\":{\"slots\":[{\"cardId\":\"CS2_029\",\"count\":2}]},\"undergroundDraft\":{\"slots\":[]}}"));
        // 未读到的 deck 整键省略，外部消费方才不会拿空数组覆盖权威牌集
        assert!(!line.contains("undergroundRedraft"));
        assert!(has_critical(&f));
    }

    #[test]
    fn hover_shop_races_and_diag_match_v1() {
        let mut f = Frame::attached(9);
        f.hover_card = Some("CS2_029".into());
        f.bg_shop = Some(vec!["BGS_123".into(), "BG20_100".into()]);
        f.bg_races = Some(vec![20, 14]);
        f.diag = Some(DIAG_OFFSETS_SUSPECT);
        let line = f.to_line();
        assert!(line.contains("\"hoverCard\":\"CS2_029\""));
        assert!(line.contains("\"bgShop\":[\"BGS_123\",\"BG20_100\"]"));
        assert!(line.contains("\"bgRaces\":[20,14]"));
        // diag 永远在行尾，与 v1 的 FinishAttached 追加顺序一致
        assert!(line.ends_with("\"diag\":\"offsets-suspect\"}"));
    }

    /// 拼装结构的键全是 camelCase、可选键缺省不占位；在帧里排在 `hoverMiss` 之后、`bgShop` 之前，
    /// 悬停链路断了时 `assembleMiss` 与 `assemble` 同帧出现。
    #[test]
    fn assemble_frame_is_camel_case() {
        let entity = |entity_id, halves| AssembleEntity {
            entity_id,
            controller: 1,
            card_id: "TIME_037".into(),
            halves,
            target_id: 70,
        };
        let mut state = AssembleState {
            choice_id: 7,
            source_entity_id: 70,
            target: AssembleEntity {
                target_id: 0,
                ..entity(70, [0, 0])
            },
            choices: vec![entity(91, [0, 1]), entity(92, [1, 0])],
            selected_entity_id: Some(92),
            hovered: Some(AssembleHover {
                entity_id: 91,
                half: 1,
            }),
        };
        let mut f = Frame::attached(1);
        f.hover_miss = Some("InputManager:absent".into());
        f.assemble = Some(state.clone());
        f.assemble_miss = Some("assemble:hover:state".into());
        f.bg_shop = Some(vec!["BGS_123".into()]);
        let line = f.to_line();
        assert!(
            line.contains(concat!(
                r#""hoverMiss":"InputManager:absent","assemble":{"choiceId":7,"sourceEntityId":70,"#,
                r#""target":{"entityId":70,"controller":1,"cardId":"TIME_037","halves":[0,0],"targetId":0},"#,
                r#""choices":[{"entityId":91,"controller":1,"cardId":"TIME_037","halves":[0,1],"targetId":70},"#,
                r#"{"entityId":92,"controller":1,"cardId":"TIME_037","halves":[1,0],"targetId":70}],"#,
                r#""selectedEntityId":92,"hovered":{"entityId":91,"half":1}},"#,
                r#""assembleMiss":"assemble:hover:state","bgShop":["BGS_123"]"#,
            )),
            "{line}"
        );
        state.selected_entity_id = None;
        state.hovered = None;
        let bare = serde_json::to_string(&state).expect("serialize");
        assert!(
            !bare.contains("selectedEntityId") && !bare.contains("hovered"),
            "{bare}"
        );
        let mut miss_only = Frame::attached(1);
        miss_only.assemble_miss = Some("assemble:changed".into());
        assert!(miss_only.to_line().ends_with(
            r#""module":"mono-2.0-bdwgc.dll found","assembleMiss":"assemble:changed"}"#
        ));
    }

    #[test]
    fn err_line_matches_v1() {
        assert_eq!(err_line("boom"), "{\"ok\":false,\"err\":\"boom\"}");
        assert_eq!(err_line(""), "{\"ok\":false,\"err\":\"unknown\"}");
        // 内存里读出的串可能含控制字符 / 引号，必须转义而不是拆帧
        assert_eq!(
            err_line("a\"b\\c\nd\u{1}"),
            "{\"ok\":false,\"err\":\"a\\\"b\\\\c\\nd\\u0001\"}"
        );
    }

    #[test]
    fn frame_lines_never_contain_newlines() {
        let mut f = Frame::attached(1);
        f.hover_card = Some("bad\nid\"x".into());
        f.arena_miss = Some("DraftDisplay:noInst\tvt=0".into());
        let line = f.to_line();
        assert!(!line.contains('\n'));
        assert!(line.contains("\\n"));
        assert!(line.contains("\\t"));
    }

    #[test]
    fn hs_window_matches_protocol_section3() {
        let w = HsWindow {
            present: true,
            pid: Some(12345),
            hwnd: Some(0xA0B2C),
            frame: Some(Rect {
                x: 0,
                y: 0,
                w: 2560,
                h: 1440,
            }),
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 2560,
                h: 1440,
            }),
            monitor: Some(MonitorRect {
                x: 0,
                y: 0,
                w: 2560,
                h: 1440,
                work_x: 0,
                work_y: 0,
                work_w: 2560,
                work_h: 1392,
            }),
            dpi: Some(144),
            foreground: Some(true),
            minimized: Some(false),
            mode: Some(WindowMode::Borderless),
            ts: 1_758_268_800_123,
        };
        let mut f = Frame::attached(12345);
        f.hs_window = Some(w);
        let line = f.to_line();
        assert!(line.contains("\"hsWindow\":{\"present\":true,\"pid\":12345,\"hwnd\":\"0x000A0B2C\",\"frame\":{\"x\":0,\"y\":0,\"w\":2560,\"h\":1440},\"client\":{\"x\":0,\"y\":0,\"w\":2560,\"h\":1440},\"monitor\":{\"x\":0,\"y\":0,\"w\":2560,\"h\":1440,\"workX\":0,\"workY\":0,\"workW\":2560,\"workH\":1392},\"dpi\":144,\"foreground\":true,\"minimized\":false,\"mode\":\"borderless\",\"ts\":1758268800123}"));
        // present=false 时其余字段省略
        assert_eq!(
            serde_json::to_string(&HsWindow::absent(7)).unwrap(),
            "{\"present\":false,\"ts\":7}"
        );
    }

    #[test]
    fn hs_window_change_detection_ignores_timestamp() {
        let base = HsWindow {
            present: true,
            pid: Some(1),
            hwnd: Some(0x1),
            frame: Some(Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            }),
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            }),
            monitor: None,
            dpi: Some(96),
            foreground: Some(true),
            minimized: Some(false),
            mode: Some(WindowMode::Windowed),
            ts: 1,
        };
        let mut same = base.clone();
        same.ts = 999;
        assert!(!same.changed_from(Some(&base)));
        assert!(base.changed_from(None));
        let mut moved = base.clone();
        moved.frame = Some(Rect {
            x: 10,
            y: 0,
            w: 100,
            h: 100,
        });
        assert!(moved.changed_from(Some(&base)));
        let mut blurred = base.clone();
        blurred.foreground = Some(false);
        assert!(blurred.changed_from(Some(&base)));
        let mut mode = base.clone();
        mode.mode = Some(WindowMode::Fullscreen);
        assert!(mode.changed_from(Some(&base)));
        assert!(HsWindow::absent(3).changed_from(Some(&base)));
    }

    #[test]
    fn rect_from_ltrb() {
        assert_eq!(
            Rect::from_ltrb(10, 20, 110, 220),
            Rect {
                x: 10,
                y: 20,
                w: 100,
                h: 200
            }
        );
        // 负坐标（副屏在主屏左侧）必须原样保留
        assert_eq!(
            Rect::from_ltrb(-1920, -100, 0, 980),
            Rect {
                x: -1920,
                y: -100,
                w: 1920,
                h: 1080
            }
        );
    }
}
