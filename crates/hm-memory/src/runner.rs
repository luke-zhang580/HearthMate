//! 附着状态机与排程事实，HmReader 侧车与 hm-app 的进程内读取线程共用。
//!
//! [`App`] 管附着 / 类表缓存 / 退避，[`SampleFacts`] 是排下一帧用的事实；侧车的主循环、命令行与
//! stdout 输出在 [`sidecar`]，宿主不写 stdout。
//!
//! v1 字段的输出与迁入前逐字节一致。之后的增量：对局中的拼装界面（帧的 `assemble` /
//! `assembleMiss`，界面开着时同样进 200 ms 热态），以及对局中缺 `AssembleUIManager` 时按 30 s
//! 退避重扫类表。

use std::rc::Rc;

use crate::mono::Classes;
use crate::offsets::{MonoOffsets, OffsetsTable};
use crate::proc::{Attached, FindOutcome};
use crate::protocol::Frame;
use crate::sched::{Backoff, DiagState};
use crate::{hs, mem, mono, offsets, pe, proc, protocol};

pub mod sidecar;

/// 类表全量重扫的最小间隔：每秒扫十万桶会把 Unity 拖死（v1 ClassCacheRescanMinMs）。
const CLASS_CACHE_RESCAN_MS: u64 = 30_000;
/// 选秀期补扫类表的退避与次数上限（A-03）。
const DRAFT_RESCAN_MS: u64 = 5_000;
const DRAFT_RESCAN_MAX: u32 = 12;

/// 附着后的每进程缓存（v1 Snapshot 的一组 static：句柄、mono 模块、根域、image、偏移方案）。
pub struct Session {
    attached: Attached,
    root_fn: u64,
    domain: u64,
    image: u64,
    used: MonoOffsets,
    candidates: Vec<MonoOffsets>,
    /// 选表结果（命中的版本前缀 / fallback），只用于 stderr 诊断
    offsets_label: String,
    assemblies: i32,
    found_asm: bool,
    classes: Option<Classes>,
    class_cache_image: u64,
    class_rescan: Backoff,
    service_manager: Option<Rc<mono::ClassInfo>>,
    service_rescan: Backoff,
    draft_rescan: Backoff,
    /// 上一次采样读到的场景：对局中缺 `AssembleUIManager` 时类表不复用（MEM-1）
    last_scene: Option<i32>,
}

impl Session {
    fn new(attached: Attached, table: &OffsetsTable) -> Self {
        let sel = table.select(attached.unity_version.as_deref());
        let used = sel.candidates.first().copied().unwrap_or_else(|| {
            // 表至少有一条（parse_table 保证），这里只是防御
            offsets::embedded_table().entries[0].offsets
        });
        Session {
            attached,
            root_fn: 0,
            domain: 0,
            image: 0,
            used,
            offsets_label: sel
                .matched_prefix
                .clone()
                .unwrap_or_else(|| format!("fallback×{}", sel.candidates.len())),
            candidates: sel.candidates,
            assemblies: 0,
            found_asm: false,
            classes: None,
            class_cache_image: 0,
            class_rescan: Backoff::new(CLASS_CACHE_RESCAN_MS, 0),
            service_manager: None,
            service_rescan: Backoff::new(CLASS_CACHE_RESCAN_MS, 0),
            draft_rescan: Backoff::new(DRAFT_RESCAN_MS, DRAFT_RESCAN_MAX),
            last_scene: None,
        }
    }

    fn has_arena_class(classes: &Classes) -> bool {
        classes.get("DraftDisplay").is_some()
            || classes.get("DraftManager").is_some()
            || classes.get("ArenaDraftManager").is_some()
    }

    fn refresh_arena_vtables(&self, classes: &Classes) {
        for name in ["DraftDisplay", "DraftManager", "ArenaDraftManager"] {
            if let Some(ci) = classes.get(name) {
                mono::ensure_vtable(&self.attached.mem, &ci, &self.used);
            }
        }
    }

    /// 类表缓存：不缺类（见 [`class_table_reusable`]）就地补 VTable 复用；否则按 30 s 退避全量重扫。
    fn ensure_classes(&mut self, now: u64) {
        // 只定位 NetCache.Get() 实际使用的程序集；类/程序集晚加载时按既有 30s 节奏补查。
        // 缓存元数据而非服务实例，登出/重登录替换 locator 后仍读取当前服务。
        if self.service_manager.is_none() && self.service_rescan.allow(now) {
            self.service_manager = mono::find_assembly_image(
                &self.attached.mem,
                self.domain,
                &self.used,
                "Blizzard.T5.ServiceLocator",
            )
            .filter(|scan| scan.found)
            .and_then(|scan| {
                mono::load_classes(&self.attached.mem, scan.image, &self.used)
                    .get("Blizzard.T5.Services.ServiceManager")
            });
        }
        let same_image = self.class_cache_image == self.image;
        let in_gameplay = self.last_scene == Some(hs::SCENE_GAMEPLAY);
        let reusable = self.classes.as_ref().is_some_and(|c| {
            class_table_reusable(c, same_image, in_gameplay, || self.class_rescan.allow(now))
        });
        if !reusable {
            self.classes = Some(mono::load_classes(
                &self.attached.mem,
                self.image,
                &self.used,
            ));
            self.class_cache_image = self.image;
        }
        self.attach_service_manager();
        if let Some(c) = self.classes.as_ref() {
            self.refresh_arena_vtables(c);
        }
    }

    /// 选秀期读空时丢掉类表重扫（补上晚加载的 DraftDisplay）。
    fn rescan_classes(&mut self) {
        self.classes = None;
        self.class_cache_image = 0;
        self.classes = Some(mono::load_classes(
            &self.attached.mem,
            self.image,
            &self.used,
        ));
        self.class_cache_image = self.image;
        self.attach_service_manager();
        if let Some(c) = self.classes.as_ref() {
            self.refresh_arena_vtables(c);
        }
    }

    fn attach_service_manager(&mut self) {
        if let (Some(classes), Some(manager)) = (&mut self.classes, &self.service_manager) {
            if !classes.by_name.contains_key(&manager.full_name) {
                classes
                    .by_name
                    .insert(manager.full_name.clone(), manager.clone());
            }
        }
    }

    /// 已加载的类表（ensure_classes 之后必有）。
    fn classes(&self) -> Option<&Classes> {
        self.classes.as_ref()
    }
}

/// 类表能否原样复用（MEM-1）。换了 image 或还没有 `SceneMgr` 必须重扫；晚加载的类（竞技场三个类、
/// 对局中的 `AssembleUIManager`）缺失时才问 `rescan_allowed`（30 s 退避）——旧判定只要有竞技场类
/// 就永久复用，晚于首次扫表才加载的 `AssembleUIManager` 永远读不到。
fn class_table_reusable(
    classes: &Classes,
    same_image: bool,
    in_gameplay: bool,
    rescan_allowed: impl FnOnce() -> bool,
) -> bool {
    let complete = Session::has_arena_class(classes)
        && (!in_gameplay || classes.get("AssembleUIManager").is_some());
    same_image && classes.get("SceneMgr").is_some() && (complete || !rescan_allowed())
}

/// 一帧完整采样之后排下一帧的四个事实（[`crate::sched::full_interval_ms`] 的参数）。
///
/// 侧车主循环与 hm-app 的进程内读取线程共用这一份判定（MEM-7）：宿主此前另抄了一份，漏算悬停卡。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleFacts {
    pub attached: bool,
    /// 场景 / 段位 / 战棋分 / 竞技场 / 悬停卡任一读到（`offsets-suspect` 计数同一口径）
    pub has_critical: bool,
    /// 选秀、悬停、拼装界面：200 ms 热态
    pub hot: bool,
    /// 偏移疑点的锁存值（IR-D-02）
    pub suspect: bool,
}

impl SampleFacts {
    fn of(frame: &Frame, suspect: bool) -> Self {
        SampleFacts {
            attached: frame.attached,
            has_critical: frame_has_critical(frame),
            hot: frame_is_hot(frame),
            suspect,
        }
    }
}

/// 关键读取是否有值：连续全空到阈值即疑偏移失配（`DiagState`），有值时完整帧放慢到 1 s。
fn frame_has_critical(frame: &Frame) -> bool {
    frame.scene.is_some()
        || frame.rank.is_some()
        || frame.bg_rating.is_some()
        || frame.arena_draft.is_some()
        || frame.hover_card.is_some()
}

/// 选秀 / 悬停 / 拼装界面需要 200 ms 周期的热态（v1 LastHot）。对局中拼装界面读失败同样算热：
/// 界面多半还开着，退到 1 s 的话 1.5 s 的拼装快照会在两次采样之间过期（APP-2）。没过可见性关口的
/// 未命中（类缺失、字段改名）不算，否则整局都是 200 ms。
fn frame_is_hot(frame: &Frame) -> bool {
    frame.scene == Some(hs::SCENE_DRAFT)
        || frame.arena_draft.is_some()
        || frame.hover_card.is_some()
        || frame.assemble.is_some()
        || (frame.scene == Some(hs::SCENE_GAMEPLAY)
            && frame
                .assemble_miss
                .as_deref()
                .is_some_and(hs::assemble_miss_while_shown))
}

/// 侧车与宿主共用的运行时：附着状态机 + 诊断。
///
/// 不派生 `Debug`：内部持有进程句柄与整张 Mono 类表，打印它没有意义也很贵。
pub struct App {
    table: OffsetsTable,
    session: Option<Session>,
    diag: DiagState,
}

impl App {
    pub fn new(table: OffsetsTable) -> Self {
        App {
            table,
            session: None,
            diag: DiagState::default(),
        }
    }

    pub fn attached_pid(&self) -> Option<u32> {
        self.session.as_ref().map(|s| s.attached.pid)
    }

    /// 偏移失配的**锁存**判定（`DiagState::suspect`）：连续空读到阈值起为真，直到任一关键读取恢复
    /// 或脱离进程才清。帧上的 `diag = offsets-suspect` 只是一次性诊断（协议 §3），进程内宿主按它
    /// 推导会只亮一帧（IR-D-02）；侧车自己的排程用的也是这一值。
    pub fn offsets_suspect(&self) -> bool {
        self.diag.suspect()
    }

    /// 刚由 [`App::capture`] 采到的 `frame` 之后排下一帧用的事实；疑点取锁存值（IR-D-02）。
    pub fn sample_facts(&self, frame: &Frame) -> SampleFacts {
        SampleFacts::of(frame, self.diag.suspect())
    }

    /// 附着诊断（宿主日志用，进程内读取没有 stderr 那一行）：`(pid, unity 版本, 选表结果)`。
    pub fn attach_info(&self) -> Option<(u32, String, String)> {
        self.session.as_ref().map(|s| {
            (
                s.attached.pid,
                s.attached
                    .unity_version
                    .clone()
                    .unwrap_or_else(|| "?".to_string()),
                s.offsets_label.clone(),
            )
        })
    }

    fn detach(&mut self) {
        self.session = None;
    }

    /// 一次完整采样（对应 v1 `Snapshot.Capture`）。
    pub fn capture(&mut self, mono_now: u64) -> Frame {
        self.capture_with_finder(mono_now, proc::find_hearthstone)
    }

    fn capture_with_finder(&mut self, mono_now: u64, find: impl FnOnce() -> FindOutcome) -> Frame {
        // A-08：附着后按 pid 缓存进程句柄与 mono 模块，不再每帧枚举进程 / 枚举全部模块
        let alive = self
            .session
            .as_ref()
            .is_some_and(|s| proc::process_alive(&s.attached.mem));
        if !alive {
            self.detach();
            match find() {
                FindOutcome::Attached(a) => {
                    let s = Session::new(*a, &self.table);
                    // 附着时把选表结果留在 stderr：Node 端会保留 stderr 尾部，真机排查偏移问题要用
                    eprintln!(
                        "HmReader: attached pid={} unity={} offsets={}",
                        s.attached.pid,
                        s.attached.unity_version.as_deref().unwrap_or("?"),
                        s.offsets_label
                    );
                    self.session = Some(s);
                }
                FindOutcome::ProcessOnly(pid) => {
                    // 未连接：不属于偏移问题，复位诊断（下次连接重新观察）
                    self.diag.reset();
                    return Frame::detached(Some(pid));
                }
                FindOutcome::Denied(pid) => {
                    // 权限被拒：同样是未附着，但要让宿主说出原因（F2-10）
                    self.diag.reset();
                    let mut frame = Frame::detached(Some(pid));
                    frame.diag = Some(protocol::DIAG_ACCESS_DENIED);
                    return frame;
                }
                FindOutcome::NotRunning => {
                    self.diag.reset();
                    return Frame::detached(None);
                }
            }
        }

        let pid = self.attached_pid().unwrap_or(0);
        let mut frame = Frame::attached(pid);

        // 以下每一步失败都按 v1 原样降级：只少字段，不改 ok/attached 语义
        if self.resolve_runtime() {
            let (assemblies, found_asm, image) = {
                let s = self.session.as_ref().expect("session");
                (s.assemblies, s.found_asm, s.image)
            };
            frame.assemblies = Some(assemblies);
            frame.assembly_csharp = Some(found_asm);
            if found_asm && image != 0 {
                self.read_game_data(&mut frame, mono_now);
            }
        } else {
            frame.assemblies = Some(0);
            frame.assembly_csharp = Some(false);
        }

        if self.diag.note(frame_has_critical(&frame)) {
            frame.diag = Some(protocol::DIAG_OFFSETS_SUSPECT);
        }
        frame
    }

    /// 解析根域函数 / 根域 / Assembly-CSharp image（按进程只解析一次）。
    fn resolve_runtime(&mut self) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        if s.root_fn == 0 {
            match pe::find_export(
                &s.attached.mem,
                s.attached.mono.base,
                s.attached.mono.size,
                "mono_get_root_domain",
            ) {
                Some(fnptr) => s.root_fn = fnptr,
                None => return false,
            }
        }
        if s.domain == 0 {
            match mono::root_domain(&s.attached.mem, s.root_fn) {
                Some(d) => s.domain = d,
                None => return false,
            }
        }
        if !s.found_asm {
            // 版本探测命中时只有一套候选；否则按表序依次试（v1：先 2021/2022 再 2019/2020）
            for off in s.candidates.clone() {
                let Some(scan) =
                    mono::find_assembly_image(&s.attached.mem, s.domain, &off, "Assembly-CSharp")
                else {
                    continue;
                };
                s.assemblies = scan.assembly_count;
                if scan.found {
                    s.image = scan.image;
                    s.found_asm = true;
                    s.used = off;
                    break;
                }
            }
        }
        true
    }

    /// 场景 / 段位 / 战棋分 / 竞技场 / 悬停 / 拼装 / 商店 / 部落。
    fn read_game_data(&mut self, frame: &mut Frame, mono_now: u64) {
        {
            let Some(s) = self.session.as_mut() else {
                return;
            };
            s.ensure_classes(mono_now);
        }
        let off = match self.session.as_ref() {
            Some(s) => s.used,
            None => return,
        };

        // 第一遍：场景 / 段位 / 战棋分 + 竞技场候选与牌集
        let (mut choices, mut decks, in_draft, budget) = {
            let Some(s) = self.session.as_ref() else {
                return;
            };
            let Some(classes) = s.classes() else {
                return;
            };
            frame.class_count = Some(classes.len());
            let reader = hs::Reader::new(&s.attached.mem, classes, off);
            frame.scene = reader.read_scene();
            let net = reader.read_net_cache_full();
            frame.rank = net.rank;
            frame.bg_rating = net.bg_rating;
            frame.bg_duos_rating = net.bg_duos_rating;
            frame.net_miss = net.miss;
            let in_draft = frame.scene == Some(hs::SCENE_DRAFT);
            (
                reader.read_arena_choices(),
                reader.read_draft_decks(),
                in_draft,
                reader.budget(),
            )
        };

        // 选秀中读空时重扫类表（补上晚加载的 DraftDisplay）——A-03：独立退避 ≥5 s、每次附着 ≤12 次
        let rescan = {
            let Some(s) = self.session.as_mut() else {
                return;
            };
            s.last_scene = frame.scene;
            if choices.is_hit() || decks.is_hit() {
                s.draft_rescan.clear_count();
            }
            let need = (!choices.is_hit() || !decks.is_hit()) && in_draft;
            need && s.draft_rescan.allow(mono_now)
        };
        if rescan {
            if let Some(s) = self.session.as_mut() {
                s.rescan_classes();
            }
            let Some(s) = self.session.as_ref() else {
                return;
            };
            let Some(classes) = s.classes() else {
                return;
            };
            let reader = hs::Reader::with_budget(&s.attached.mem, classes, off, budget.clone());
            if !choices.is_hit() {
                choices = reader.read_arena_choices();
            }
            if !decks.is_hit() {
                decks = reader.read_draft_decks();
            }
        }

        // 第二遍：竞技场落帧 + 悬停 / 拼装 / 商店 / 部落（复用同一份类表）
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let Some(classes) = s.classes() else {
            return;
        };
        let reader = hs::Reader::with_budget(&s.attached.mem, classes, off, budget);
        finish_game_data(frame, &reader, &choices, &decks, in_draft);
    }
}

/// 竞技场一副牌的张数。
const DRAFT_DECK_SIZE: i32 = 30;

/// 当前模式的牌集已选满 30 张（选完了，三选一候选本来就不在）：按 `m_undergroundActive` 看对应
/// 模式读到的牌集，旗标未知时取读到的最大一副（IR-D-04）。宁可在地下重抽期少报一次，也不在
/// 牌集已满时误报「读不到候选」。
fn draft_deck_complete(decks: &hs::DraftDecks) -> bool {
    let total = |d: &Option<Vec<protocol::DeckSlot>>| -> Option<i32> {
        d.as_ref()
            .map(|slots| slots.iter().map(|s| s.count.max(0)).sum())
    };
    let normal = total(&decks.draft);
    let underground = total(&decks.underground_draft).max(total(&decks.underground_redraft));
    let active = match decks.underground_active {
        Some(true) => underground,
        Some(false) => normal,
        None => normal.max(underground),
    };
    active.is_some_and(|n| n >= DRAFT_DECK_SIZE)
}

/// 竞技场落帧 + 悬停 / 拼装 / 商店 / 部落 + 场景诊断（v1 那几项与 v1 Capture 后半段同序）。
fn finish_game_data<M: mem::Mem>(
    frame: &mut Frame,
    reader: &hs::Reader<'_, M>,
    choices: &hs::ArenaChoices,
    decks: &hs::DraftDecks,
    in_draft: bool,
) {
    // IR-D-04：只看候选。选秀一开始 `DraftManager.m_draftDeck` 就在（`m_slots` 为空也算读到），
    // 旧条件「候选与牌集都读不到」让这一支基本不可达；牌集选满 30 张时候选本来就没有，不报
    if in_draft && !choices.is_hit() && !draft_deck_complete(decks) {
        // 诊断串：类缺失 / 无单例 / 列表尺寸，真机对照字段用；牌集一侧的缺失只作附加诊断
        let mut miss = choices.miss.clone().unwrap_or_default();
        if miss.is_empty() {
            // 候选列表读到了但不是三张（也没有礼包弹层）
            miss = format!(
                "choices:len={}",
                choices.choices.as_ref().map_or(0, Vec::len)
            );
        }
        if let Some(d) = decks.miss.as_ref().filter(|d| !d.is_empty()) {
            miss = format!("{miss};{d}");
        }
        frame.arena_miss = Some(miss);
    }
    frame.arena_draft = hs::build_arena_draft(choices, decks);
    let hover = reader.read_hover_full();
    if let Some(card) = hover.card {
        frame.hover_card = Some(card);
    } else if frame.scene == Some(hs::SCENE_GAMEPLAY) {
        // 只在对局中报：别的场景没有输入单例是常态（真机缺陷 #10）
        frame.hover_miss = hover.miss;
    }
    if frame.scene == Some(hs::SCENE_GAMEPLAY) {
        // 只有 `assembleMiss` = 没读成，不等于界面已关：宿主据此不撤销上一份拼装快照
        let assemble = reader.read_assemble_full();
        frame.assemble = assemble.state;
        frame.assemble_miss = assemble.miss.map(str::to_owned);
    }
    if let Some(shop) = reader.read_shop().filter(|s| !s.is_empty()) {
        frame.bg_shop = Some(shop);
    }
    if let Some(races) = reader.read_available_races().filter(|r| !r.is_empty()) {
        frame.bg_races = Some(races);
    }
    if frame.scene.is_none() {
        frame.l3note = reader.scene_note();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_capture_matches_v1_line() {
        // 明确输入未运行，避免测试依赖开发机上是否正在运行炉石。
        let mut app = App::new(offsets::embedded_table());
        for i in 0..(crate::sched::CRITICAL_NULL_THRESHOLD as u64 + 2) {
            let f = app.capture_with_finder(i * 2000, || FindOutcome::NotRunning);
            assert_eq!(
                f.to_line(),
                "{\"ok\":true,\"attached\":false,\"pid\":null,\"module\":null}"
            );
            assert!(f.diag.is_none(), "未附着不该报 offsets-suspect");
            assert_eq!(
                app.sample_facts(&f),
                SampleFacts {
                    attached: false,
                    has_critical: false,
                    hot: false,
                    suspect: false,
                }
            );
        }
        assert!(app.attached_pid().is_none());
    }

    /// IR-D-04（F2-10）：选秀中读不到三张候选、牌集还没选满 30 张 → 必须产出 `arenaMiss`。
    /// 选秀一开始 `DraftManager.m_draftDeck` 就在，`m_slots` 为空也按「读到了牌集」算
    /// （`hs::tests::empty_draft_deck_still_counts_as_read`）；旧实现要求牌集也读不到才报，
    /// 「读不到候选」这一支基本不可达，舞台一直显示「等待候选」、状态页是绿色。
    #[test]
    fn arena_miss_surfaces_while_the_draft_deck_is_incomplete() {
        let mem = mem::FakeMem::new();
        let classes = Classes::empty();
        let reader = hs::Reader::new(&mem, &classes, mono::fixture::OFF);
        let choices = hs::ArenaChoices {
            miss: Some("DraftDisplay:absent".to_string()),
            ..hs::ArenaChoices::default()
        };
        let run = |decks: &hs::DraftDecks, in_draft: bool| {
            let mut frame = Frame::attached(1);
            frame.scene = Some(if in_draft { hs::SCENE_DRAFT } else { 2 });
            finish_game_data(&mut frame, &reader, &choices, decks, in_draft);
            frame.arena_miss
        };
        let deck = |count: i32| hs::DraftDecks {
            draft: Some(if count == 0 {
                Vec::new()
            } else {
                vec![protocol::DeckSlot {
                    card_id: "CS2_029".to_string(),
                    count,
                }]
            }),
            ..hs::DraftDecks::default()
        };
        // 刚开始选秀：牌集在、还是空的
        assert_eq!(
            run(&deck(0), true).as_deref(),
            Some("DraftDisplay:absent"),
            "牌集读得到不能掩盖候选读不到"
        );
        // 选到一半
        assert_eq!(run(&deck(12), true).as_deref(), Some("DraftDisplay:absent"));
        // 选满 30 张：候选本来就没有了，不是读取失败
        assert_eq!(run(&deck(30), true), None);
        // 不在选秀场景：不报
        assert_eq!(run(&deck(0), false), None);
        // 候选读到了：不报
        let hit = hs::ArenaChoices {
            choices: Some(vec!["CS2_029".into(), "EX1_116".into(), "NEW1_019".into()]),
            ..hs::ArenaChoices::default()
        };
        let mut frame = Frame::attached(1);
        frame.scene = Some(hs::SCENE_DRAFT);
        finish_game_data(&mut frame, &reader, &hit, &deck(3), true);
        assert_eq!(frame.arena_miss, None);
    }

    /// IR-D-02：`offsets_suspect()` 是锁存值——一次性诊断发过之后空读仍为真，读到关键数据或
    /// 脱离进程才清。
    #[test]
    fn offsets_suspect_is_latched_until_critical_data_or_detach() {
        let threshold = crate::sched::CRITICAL_NULL_THRESHOLD;
        let mut app = App::new(offsets::embedded_table());
        assert!(!app.offsets_suspect());
        for _ in 0..threshold {
            let _ = app.diag.note(false);
        }
        assert!(app.offsets_suspect(), "空读到阈值起疑");
        for _ in 0..5 {
            let _ = app.diag.note(false);
        }
        assert!(app.offsets_suspect(), "一次性诊断发过之后仍锁存");
        let _ = app.diag.note(true);
        assert!(!app.offsets_suspect(), "读到关键数据即清");
        for _ in 0..threshold {
            let _ = app.diag.note(false);
        }
        assert!(app.offsets_suspect());
        let frame = app.capture_with_finder(0, || FindOutcome::NotRunning);
        assert!(!frame.attached);
        assert!(!app.offsets_suspect(), "脱离进程即清");
    }

    /// MEM-7 / APP-2：排程事实只有这一份。悬停卡算关键数据；拼装界面开着、或对局中过了可见性关口
    /// 却没读成，都留在 200 ms 热态（否则 1.5 s 的拼装快照会在两次采样之间过期）。
    #[test]
    fn sample_facts_follow_draft_hover_and_assembly() {
        let app = App::new(offsets::embedded_table());
        let facts = |edit: &dyn Fn(&mut Frame)| {
            let mut f = Frame::attached(1);
            edit(&mut f);
            app.sample_facts(&f)
        };
        let interval = |f: SampleFacts| {
            crate::sched::full_interval_ms(f.attached, f.has_critical, f.hot, f.suspect)
        };
        let idle = facts(&|_| {});
        assert!(!idle.hot && !idle.has_critical && idle.attached);
        assert!(facts(&|f| f.scene = Some(hs::SCENE_DRAFT)).hot);
        let hover = facts(&|f| f.hover_card = Some("CS2_029".into()));
        assert!(hover.hot && hover.has_critical, "悬停卡同时是关键数据");
        // 8 是 FRIENDLY，不是选秀，不得进 200 ms 热态
        assert!(!facts(&|f| f.scene = Some(8)).hot);

        let in_game = |miss: Option<&'static str>| {
            facts(&|f| {
                f.scene = Some(hs::SCENE_GAMEPLAY);
                f.assemble_miss = miss.map(str::to_owned);
            })
        };
        assert_eq!(interval(in_game(None)), crate::sched::CRITICAL_MS);
        for miss in [
            "assemble:changed",
            "assemble:choicesChanged",
            "assemble:budget",
        ] {
            assert_eq!(
                interval(in_game(Some(miss))),
                crate::sched::HOT_MS,
                "只有 {miss} 的帧"
            );
        }
        for miss in [
            "assemble:class",
            "assemble:instanceField",
            "assemble:visibility",
        ] {
            assert_eq!(
                interval(in_game(Some(miss))),
                crate::sched::CRITICAL_MS,
                "{miss} 是读取器的结构问题，不是界面开着"
            );
        }
        let shown = facts(&|f| {
            f.scene = Some(hs::SCENE_GAMEPLAY);
            f.assemble = Some(protocol::AssembleState {
                choice_id: 7,
                source_entity_id: 70,
                target: protocol::AssembleEntity {
                    entity_id: 70,
                    controller: 1,
                    card_id: "TIME_037".into(),
                    halves: [0, 0],
                    target_id: 0,
                },
                choices: Vec::new(),
                selected_entity_id: None,
                hovered: None,
            });
            f.assemble_miss = Some("assemble:hover:state".into());
        });
        assert_eq!(interval(shown), crate::sched::HOT_MS);
        let outside = facts(&|f| {
            f.scene = Some(3);
            f.assemble_miss = Some("assemble:changed".into());
        });
        assert!(!outside.hot, "对局外不读拼装");
    }

    /// 真机缺陷 #10：`hoverMiss` 只在对局场景报——别的场景没有输入单例是常态，报了只是噪声。
    /// 拼装界面同样只在对局中读；类表里没有 `AssembleUIManager` 是读取器的问题，报 `assembleMiss`。
    #[test]
    fn hover_and_assembly_misses_are_reported_only_in_gameplay() {
        let mem = mem::FakeMem::new();
        let classes = Classes::empty();
        let reader = hs::Reader::new(&mem, &classes, mono::fixture::OFF);
        let run = |scene: i32| {
            let mut frame = Frame::attached(1);
            frame.scene = Some(scene);
            finish_game_data(
                &mut frame,
                &reader,
                &hs::ArenaChoices::default(),
                &hs::DraftDecks::default(),
                false,
            );
            frame
        };
        let gameplay = run(hs::SCENE_GAMEPLAY);
        assert_eq!(gameplay.hover_miss.as_deref(), Some("InputManager:absent"));
        assert_eq!(gameplay.assemble, None);
        assert_eq!(gameplay.assemble_miss.as_deref(), Some("assemble:class"));
        let hub = run(3);
        assert_eq!(hub.hover_miss, None, "主界面不报");
        assert_eq!(hub.assemble_miss, None);
    }

    /// MEM-1：晚于首次扫表才加载的类缺失时，类表不再被永久复用；缺不缺类由纯函数判定，
    /// 30 s 退避只在缺类时才被问到（不缺类时不消耗它的计时）。
    #[test]
    fn class_table_reuse_waits_for_late_classes() {
        let table = |names: &[&str]| {
            Classes::new(
                names
                    .iter()
                    .map(|n| ((*n).to_string(), Rc::new(mono::ClassInfo::default())))
                    .collect(),
            )
        };
        let asked = std::cell::Cell::new(0);
        let reuse = |classes: &Classes, same_image: bool, in_gameplay: bool, allow: bool| {
            class_table_reusable(classes, same_image, in_gameplay, || {
                asked.set(asked.get() + 1);
                allow
            })
        };
        let complete = table(&["SceneMgr", "DraftManager", "AssembleUIManager"]);
        let no_assemble = table(&["SceneMgr", "DraftManager"]);
        let no_arena = table(&["SceneMgr", "AssembleUIManager"]);
        assert!(reuse(&complete, true, true, true));
        assert!(reuse(&no_assemble, true, false, true), "对局外不需要拼装类");
        assert_eq!(asked.get(), 0, "不缺类不问退避");
        assert!(
            !reuse(&no_assemble, true, true, true),
            "对局中缺拼装类：退避允许就重扫"
        );
        assert!(reuse(&no_assemble, true, true, false), "退避期内照旧复用");
        assert!(!reuse(&no_arena, true, false, true));
        assert!(reuse(&no_arena, true, false, false));
        assert_eq!(asked.get(), 4);
        assert!(!reuse(&complete, false, true, false), "换了 image 必须重扫");
        assert!(
            !reuse(&table(&["DraftManager"]), true, false, false),
            "没有 SceneMgr 必须重扫"
        );
    }
}
