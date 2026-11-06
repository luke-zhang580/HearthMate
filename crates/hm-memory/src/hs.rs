//! 炉石数据读取：场景 / 段位 / 战棋分 / 竞技场候选与权威牌集 / 悬停卡 / 商店 / 部落，
//! 以及对局中的拼装界面（`hs/assemble.rs`，v1 没有这一项）。
//!
//! v1 那几项与 HmReader.cs 的 `HsData` + `HsArena` 逐方法对应，字段名白名单、探针顺序、上限与
//! 诊断串格式全部照搬——Node 端拿到的每个字段都要和 v1 一模一样。

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use crate::mem::{Mem, PTR_SIZE};
use crate::mono::{self, Classes};
use crate::offsets::MonoOffsets;
use crate::protocol::{ArenaDecks, ArenaDraft, DeckSlot, DeckSlots, Rank, RankMedal};

mod assemble;

pub use assemble::{assemble_miss_kind, assemble_miss_while_shown, AssembleRead};

/// SceneMgr.Mode.DRAFT（HDT/Firestone 枚举；8 是 FRIENDLY，不能拿来判选秀）。
pub const SCENE_DRAFT: i32 = 10;
/// SceneMgr.Mode.GAMEPLAY（对局中；悬停读取的诊断只在这一场景报）。
pub const SCENE_GAMEPLAY: i32 = 4;

/// 每帧对象探针预算（A-11）：偏移错配时深度 3 × 512 字段的递归不能耗数分钟。
pub const PROBE_BUDGET_PER_CAPTURE: i32 = 6000;

const ARENA_CLASS_NAMES: [&str; 3] = ["DraftDisplay", "DraftManager", "ArenaDraftManager"];
const DRAFT_MANAGER_CLASS_NAMES: [&str; 2] = ["DraftManager", "ArenaDraftManager"];
const CARD_ID_FIELD_NAMES: [&str; 7] = [
    "m_cardId",
    "m_cardID",
    "cardId",
    "CardId",
    "<CardId>k__BackingField",
    "m_CardId",
    // EntityDef 的卡号字段（HearthMirror：`m_entityDef.m_cardIdInternal`），直认省掉逐字段探针
    "m_cardIdInternal",
];
/// 悬停卡的候选字段：鼠标悬停在前，拿起 / 拖动中的牌（`m_heldCard`，真机缺陷 #10「点选手牌」）在后。
const HOVER_FIELDS: [&str; 8] = [
    "m_mousedOverCard",
    "m_mousedOverEntity",
    "m_hoveredCard",
    "m_overCard",
    "MousedOverCard",
    "HoveredCard",
    "<MousedOverCard>k__BackingField",
    "m_heldCard",
];
/// 段位 / 战棋分字段名：自动属性的编译器后备字段（`<X>k__BackingField`）与 protobuf 生成类的 `_X`
/// 一并认（真机缺陷 #14；读卡号、竞技场候选早就这么兼容，NetCache 一直只认裸名）。
const LEAGUE_FIELDS: [&str; 4] = [
    "LeagueId",
    "League",
    "<LeagueId>k__BackingField",
    "_LeagueId",
];
const STAR_FIELDS: [&str; 4] = [
    "StarLevel",
    "Stars",
    "<StarLevel>k__BackingField",
    "_StarLevel",
];
const LEGEND_FIELDS: [&str; 3] = ["LegendRank", "<LegendRank>k__BackingField", "_LegendRank"];
const RATING_FIELDS: [&str; 5] = [
    "Rating",
    "m_rating",
    "BaconRating",
    "<Rating>k__BackingField",
    "_Rating",
];
const DUOS_RATING_FIELDS: [&str; 5] = [
    "DuosRating",
    "m_duosRating",
    "BaconDuosRating",
    "<DuosRating>k__BackingField",
    "_DuosRating",
];
/// `m_netCache` 上认得的两种存值数组：`Dictionary` 的 `_entries` / `entries`，炉石 `Map` 的 `valueSlots`。
const MAP_ARRAY_FIELDS: [&str; 3] = ["_entries", "entries", "valueSlots"];
/// `netMiss` 里最多列几个值类型 / 字段名（诊断串不宜过长）。
const NET_MISS_TYPES_MAX: usize = 12;
const NET_MISS_FIELDS_MAX: usize = 16;

/// cardId 形状：首字符字母，其余字母数字下划线，长度 3..=80（v1 LooksLikeCardId）。
pub fn looks_like_card_id(s: &str) -> bool {
    if s.len() < 3 || s.len() > 80 {
        return false;
    }
    let mut chars = s.chars();
    let Some(c0) = chars.next() else { return false };
    if !c0.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 英雄技能牌（HERO_xxbp）不是可选卡，出现即判定为读错了对象（v1 同）。
fn is_hero_power_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.starts_with("hero_") && lower.contains("bp")
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct ArenaChoices {
    pub choices: Option<Vec<String>>,
    pub packages: Option<Vec<Vec<String>>>,
    pub package_popup: Option<Vec<String>>,
    /// 读空时的简短诊断（类缺失 / 无单例 / 列表尺寸 / 无 cardId），进帧里的 arenaMiss
    pub miss: Option<String>,
}

impl ArenaChoices {
    /// v1 判「读到了」的口径：恰好三张，或礼包弹层有内容。
    pub fn is_hit(&self) -> bool {
        self.choices.as_ref().is_some_and(|c| c.len() == 3)
            || self.package_popup.as_ref().is_some_and(|p| !p.is_empty())
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct DraftDecks {
    pub underground_active: Option<bool>,
    pub draft: Option<Vec<DeckSlot>>,
    pub underground_draft: Option<Vec<DeckSlot>>,
    pub underground_redraft: Option<Vec<DeckSlot>>,
    pub miss: Option<String>,
}

impl DraftDecks {
    pub fn is_hit(&self) -> bool {
        self.draft.is_some()
            || self.underground_draft.is_some()
            || self.underground_redraft.is_some()
    }
}

/// [`Reader::read_net_cache_full`] 的结果。
#[derive(Debug, Clone, Default)]
pub struct NetCacheRead {
    pub rank: Option<Rank>,
    pub bg_rating: Option<i32>,
    /// 战棋 Duo 分（`NetCacheBaconRatingInfo.DuosRating`，B3-11）
    pub bg_duos_rating: Option<i32>,
    /// 段位或战棋分没读全时停在哪一步（帧的 `netMiss`，真机缺陷 #14 的诊断）
    pub miss: Option<String>,
}

/// NetCache 遍历的累加器。
#[derive(Default)]
struct NetAcc {
    std_medal: RankMedal,
    wild_medal: RankMedal,
    bg_rating: Option<i32>,
    bg_duos_rating: Option<i32>,
    /// 命中了段位 / 战棋分类型的那个对象（读不出数时列它的字段表）
    medal_obj: Option<u64>,
    bacon_obj: Option<u64>,
    /// 见到的值类型名（去重、限量）
    types: Vec<String>,
}

/// [`Reader::read_hover_full`] 的结果：`miss` 只在读到了悬停对象却解不出卡号、或找不到输入单例 / 字段时给。
#[derive(Debug, Clone, Default)]
pub struct HoverRead {
    pub card: Option<String>,
    pub miss: Option<String>,
}

/// 诊断串用的字段名表（只取前 [`NET_MISS_FIELDS_MAX`] 个实例字段）。
fn field_names(ci: &mono::ClassInfo) -> String {
    ci.fields
        .iter()
        .filter(|f| !f.is_static)
        .take(NET_MISS_FIELDS_MAX)
        .map(|f| f.name.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

pub struct Reader<'a, M: Mem> {
    mem: &'a M,
    classes: &'a Classes,
    off: MonoOffsets,
    /// 探针预算按「一次采样」共享：选秀重扫会换一份类表、从而换一个 Reader，
    /// 预算必须跟着走，否则偏移错配时一帧能打出数倍于上限的 RPM。
    probe_budget: Rc<Cell<i32>>,
}

impl<'a, M: Mem> Reader<'a, M> {
    pub fn new(mem: &'a M, classes: &'a Classes, off: MonoOffsets) -> Self {
        Self::with_budget(
            mem,
            classes,
            off,
            Rc::new(Cell::new(PROBE_BUDGET_PER_CAPTURE)),
        )
    }

    /// 复用同一次采样的剩余预算。
    pub fn with_budget(
        mem: &'a M,
        classes: &'a Classes,
        off: MonoOffsets,
        probe_budget: Rc<Cell<i32>>,
    ) -> Self {
        Reader {
            mem,
            classes,
            off,
            probe_budget,
        }
    }

    pub fn budget(&self) -> Rc<Cell<i32>> {
        self.probe_budget.clone()
    }

    #[cfg(test)]
    pub fn reset_probe_budget(&self) {
        self.probe_budget.set(PROBE_BUDGET_PER_CAPTURE);
    }

    fn singleton(&self, class_name: &str) -> Option<u64> {
        let ci = self.classes.get(class_name)?;
        mono::read_singleton(self.mem, &ci, &self.off)
    }

    /* ---------------- 场景 / 段位 / 战棋分 ---------------- */

    /// SceneMgr.m_mode。
    pub fn read_scene(&self) -> Option<i32> {
        let ci = self.classes.get("SceneMgr")?;
        let inst = mono::read_singleton(self.mem, &ci, &self.off)?;
        for fname in ["m_mode", "mode", "<m_mode>k__BackingField"] {
            if let Some(mode) = mono::read_instance_i32(self.mem, inst, &ci, fname) {
                return Some(mode);
            }
        }
        None
    }

    /// NetCache.s_instance → m_netCache（字典）→ 找 MedalInfo / BaconRating。
    /// NetCache 里的段位与战棋分（兼容旧调用方：只要单人分）。
    pub fn read_net_cache(&self) -> (Option<Rank>, Option<i32>) {
        let read = self.read_net_cache_full();
        (read.rank, read.bg_rating)
    }

    /// NetCache 全量读取：段位、战棋单人分、战棋 Duo 分（B3-11：Duo 分是独立字段，
    /// HDT 口径 `IsBattlegroundsDuosMatch ? DuosRating : Rating`）。
    ///
    /// 真机缺陷 #14：场景照常读到、段位与战棋分一次都没读到过。读不全时把停在哪一步写进 `miss`
    /// （帧的 `netMiss`），宿主按变化记日志，下一轮真机一次定位。
    pub fn read_net_cache_full(&self) -> NetCacheRead {
        let miss = |m: String| NetCacheRead {
            miss: Some(m),
            ..NetCacheRead::default()
        };
        let Some(net_cache) = self.classes.get("NetCache") else {
            return miss("NetCache:absent".into());
        };
        let nc_inst = match mono::read_singleton(self.mem, &net_cache, &self.off) {
            Some(instance) => instance,
            None => match self.net_cache_service(&net_cache) {
                Ok(instance) => instance,
                Err(reason) => return miss(reason.into()),
            },
        };
        let Some(map_obj) = mono::read_instance_ptr_nz(self.mem, nc_inst, &net_cache, "m_netCache")
        else {
            return miss("m_netCache:null".into());
        };
        let Some(map_class) = self.map_class(map_obj) else {
            return miss("m_netCache:noClass".into());
        };
        let mut acc = NetAcc::default();
        let layout = if let Some(arr) = ["_entries", "entries"]
            .iter()
            .find_map(|f| mono::read_instance_ptr_nz(self.mem, map_obj, &map_class, f))
        {
            self.walk_dict_entries(arr, &mut acc)
        } else if let Some(arr) =
            mono::read_instance_ptr_nz(self.mem, map_obj, &map_class, "valueSlots")
        {
            self.walk_value_slots(arr, &mut acc)
        } else {
            return miss(format!(
                "m_netCache:{}:fields={}",
                map_class.name,
                field_names(&map_class)
            ));
        };

        let rank = if acc.std_medal.league.is_some()
            || acc.wild_medal.league.is_some()
            || acc.std_medal.legend.is_some()
            || acc.wild_medal.legend.is_some()
        {
            Some(Rank {
                standard: acc.std_medal,
                wild: acc.wild_medal,
            })
        } else {
            None
        };
        // 两样都读到就不报；缺一样时报布局、见到的值类型，以及命中了类型却读不出数的那个类的字段表
        let miss = (rank.is_none() || acc.bg_rating.is_none()).then(|| {
            let mut m = format!("{layout}:types={}", acc.types.join(","));
            let fields_of = |obj: Option<u64>| {
                obj.and_then(|o| self.classes.class_of(self.mem, o, &self.off))
                    .map(|ci| field_names(&ci))
            };
            if rank.is_none() {
                if let Some(f) = fields_of(acc.medal_obj) {
                    m.push_str(";medal=");
                    m.push_str(&f);
                }
            }
            if acc.bg_rating.is_none() {
                if let Some(f) = fields_of(acc.bacon_obj) {
                    m.push_str(";bacon=");
                    m.push_str(&f);
                }
            }
            m
        });
        NetCacheRead {
            rank,
            bg_rating: acc.bg_rating,
            bg_duos_rating: acc.bg_duos_rating,
            miss,
        }
    }

    /// 当前 NetCache.Get() = ServiceManager.Get<NetCache>()。这里只取这个服务，不调用游戏代码。
    /// 路径来自客户端 ServiceLocator 程序集：runtime 优先，缺 runtime 才读 dynamic；仅 Ready(4) 可用。
    fn net_cache_service(&self, net_cache: &mono::ClassInfo) -> Result<u64, &'static str> {
        let manager = self
            .classes
            .get("Blizzard.T5.Services.ServiceManager")
            .ok_or("NetCache:noInst;ServiceManager:absent")?;
        let locator = if let Some(runtime) =
            mono::read_static_ptr(self.mem, &manager, &self.off, "s_runtimeServices")
        {
            runtime
        } else {
            let dynamic = mono::read_static_ptr(self.mem, &manager, &self.off, "s_dynamicServices")
                .ok_or("ServiceManager:noLocator")?;
            let class = self
                .classes
                .class_of(self.mem, dynamic, &self.off)
                .ok_or("ServiceManager:dynamicClass")?;
            mono::read_instance_ptr_nz(self.mem, dynamic, &class, "m_serviceLocator")
                .ok_or("ServiceManager:dynamicLocator")?
        };
        let class = self
            .classes
            .class_of(self.mem, locator, &self.off)
            .ok_or("ServiceLocator:noClass")?;
        let services = mono::read_instance_ptr_nz(self.mem, locator, &class, "m_services")
            .ok_or("ServiceLocator:noServices")?;
        let class = self
            .map_class(services)
            .ok_or("ServiceLocator:dictionaryClass")?;
        let entries = mono::read_instance_ptr_nz(self.mem, services, &class, "_entries")
            .ok_or("ServiceLocator:noEntries")?;
        let capacity = self
            .net_array_len(entries)
            .ok_or("ServiceLocator:badEntries")?;
        let count = mono::read_instance_i32(self.mem, services, &class, "_count")
            .filter(|n| (0..=capacity).contains(n))
            .ok_or("ServiceLocator:badCount")?;
        // Dictionary<Type,ServiceInfo>.Entry: hashCode i32, next i32, key ptr, value ptr。
        for i in 0..count as u64 {
            if self.probe_budget.get() <= 0 {
                return Err("ServiceLocator:budget");
            }
            self.probe_budget.set(self.probe_budget.get() - 1);
            let entry = entries + PTR_SIZE * 4 + i * 0x18;
            if !self.mem.read_i32(entry).is_some_and(|hash| hash >= 0) {
                continue;
            }
            let Some(info) = self.mem.read_ptr_nz(entry + 0x10) else {
                continue;
            };
            let Some(class) = self.classes.class_of(self.mem, info, &self.off) else {
                continue;
            };
            let Some(service) =
                mono::read_instance_ptr_nz(self.mem, info, &class, "<Service>k__BackingField")
            else {
                continue;
            };
            let service_class = self
                .mem
                .read_ptr_nz(service)
                .and_then(|vt| self.mem.read_ptr_nz(vt));
            if service_class != Some(net_cache.address) {
                continue;
            }
            return if mono::read_instance_i32(self.mem, info, &class, "<State>k__BackingField")
                == Some(4)
            {
                Ok(service)
            } else {
                Err("NetCache:serviceNotReady")
            };
        }
        Err("NetCache:serviceMissing")
    }

    /// `m_netCache` 的字段表：先按对象自身类型；泛型实例的字段表扫不到时取泛型定义（同 `mono::list_contents`）。
    fn map_class(&self, map_obj: u64) -> Option<Rc<mono::ClassInfo>> {
        let has = |ci: &mono::ClassInfo| MAP_ARRAY_FIELDS.iter().any(|f| ci.field(f).is_some());
        let own = self.classes.class_of(self.mem, map_obj, &self.off);
        if own.as_deref().is_some_and(has) {
            return own;
        }
        let klass = self.mem.read_ptr_nz(self.mem.read_ptr_nz(map_obj)?)?;
        mono::generic_definition_where(self.mem, self.classes, klass, &self.off, has).or(own)
    }

    /// MonoArray 的 max_length（header 2ptr + bounds 之后），超出 0..=4096 视为读错。
    fn net_array_len(&self, arr: u64) -> Option<i32> {
        self.mem
            .read_i32(arr.wrapping_add(PTR_SIZE * 3))
            .filter(|n| (0..=4096).contains(n))
    }

    /// `Dictionary` 的 `Entry[]`：hashCode(4)+next(4)+padding + key(ptr) + value(ptr) ≈ 0x18 或 0x20，步长依次试。
    fn walk_dict_entries(&self, entries_arr: u64, acc: &mut NetAcc) -> String {
        let Some(count) = self.net_array_len(entries_arr) else {
            return "entries:badLen".into();
        };
        let data_start = entries_arr.wrapping_add(PTR_SIZE * 4);
        for stride in [0x18u64, 0x20, 0x28] {
            for i in 0..count as u64 {
                let entry = data_start.wrapping_add(i * stride);
                let Some(hash) = self.mem.read_i32(entry) else {
                    continue;
                };
                if hash < 0 {
                    continue; // 空槽
                }
                for val_off in [0x10u64, 0x18] {
                    if let Some(val) = self.mem.read_ptr_nz(entry.wrapping_add(val_off)) {
                        self.absorb_net_value(val, acc);
                    }
                }
            }
            if acc.std_medal.league.is_some()
                || acc.wild_medal.league.is_some()
                || acc.bg_rating.is_some()
            {
                break;
            }
        }
        format!("entries:n={count}")
    }

    /// 炉石自己的 `Map<K,V>`：旧 Mono `Dictionary` 布局，`keySlots` / `valueSlots` 两个平行数组
    /// （HearthMirror 读 NetCache 走的就是 `m_netCache.valueSlots`）；值是对象引用，逐个按类型名分派。
    fn walk_value_slots(&self, arr: u64, acc: &mut NetAcc) -> String {
        let Some(count) = self.net_array_len(arr) else {
            return "valueSlots:badLen".into();
        };
        let data_start = arr.wrapping_add(PTR_SIZE * 4);
        for i in 0..count as u64 {
            if let Some(val) = self.mem.read_ptr_nz(data_start.wrapping_add(i * PTR_SIZE)) {
                self.absorb_net_value(val, acc);
            }
        }
        format!("valueSlots:n={count}")
    }

    /// 按值对象的类型名分派：段位徽章 / 战棋分；类型名记进 `acc.types`（读不全时的诊断）。
    fn absorb_net_value(&self, val: u64, acc: &mut NetAcc) {
        let Some(tname) = mono::type_name_of_object(self.mem, val, &self.off) else {
            return;
        };
        if tname.is_empty() {
            return;
        }
        let lower = tname.to_ascii_lowercase();
        if lower.contains("medalinfo") && !lower.contains("bacon") {
            self.read_medal(val, &mut acc.std_medal, &mut acc.wild_medal);
            acc.medal_obj.get_or_insert(val);
        } else if lower.contains("baconrating")
            || (lower.contains("bacon") && lower.contains("rating"))
        {
            let (solo, duos) = self.read_bg_ratings(val);
            if solo.is_some() {
                acc.bg_rating = solo;
            }
            if duos.is_some() {
                acc.bg_duos_rating = duos;
            }
            acc.bacon_obj.get_or_insert(val);
        }
        // 只收类名形状的串（错步长读到的垃圾不进诊断）
        let class_like = tname.len() <= 48
            && tname
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '`' | '.'));
        if class_like && acc.types.len() < NET_MISS_TYPES_MAX && !acc.types.contains(&tname) {
            acc.types.push(tname);
        }
    }

    fn first_i32(&self, obj: u64, ci: &mono::ClassInfo, names: &[&str]) -> Option<i32> {
        names
            .iter()
            .find_map(|n| mono::read_instance_i32(self.mem, obj, ci, n))
    }

    fn read_medal(&self, medal_obj: u64, std_medal: &mut RankMedal, wild_medal: &mut RankMedal) {
        let medal_ci = self
            .classes
            .get("NetCacheMedalInfo")
            .or_else(|| self.classes.get("MedalInfo"))
            .or_else(|| {
                // 从对象自身类型构建
                let vt = self.mem.read_ptr_nz(medal_obj)?;
                let klass = self.mem.read_ptr_nz(vt)?;
                self.classes.build(self.mem, klass, &self.off)
            });
        let Some(medal_ci) = medal_ci else { return };

        // 当前客户端按 FormatType 存 MedalData，不能把 Map 自身当成单一标准段位。
        if let Some(data) = mono::read_instance_ptr_nz(self.mem, medal_obj, &medal_ci, "MedalData")
        {
            self.read_medal_data(data, std_medal, wild_medal);
        }

        // 常见字段：Standard / Wild 为嵌套对象（自动属性的后备字段 `<Standard>k__BackingField` 一并认），或扁平 StarLevel* 等
        let nested = |names: [&str; 2]| {
            names
                .iter()
                .find_map(|n| mono::read_instance_ptr_nz(self.mem, medal_obj, &medal_ci, n))
        };
        if let Some(p) = nested(["Standard", "<Standard>k__BackingField"]) {
            self.read_medal_format(p, std_medal);
        }
        if let Some(p) = nested(["Wild", "<Wild>k__BackingField"]) {
            self.read_medal_format(p, wild_medal);
        }
        // 扁平后备
        if std_medal.league.is_none() {
            if let Some(v) = self.first_i32(medal_obj, &medal_ci, &LEAGUE_FIELDS) {
                std_medal.league = Some(v);
            }
            if let Some(v) = self.first_i32(medal_obj, &medal_ci, &STAR_FIELDS) {
                std_medal.stars = Some(v);
            }
            if let Some(v) = self.first_i32(medal_obj, &medal_ci, &LEGEND_FIELDS) {
                std_medal.legend = Some(v);
            }
        }
    }

    fn read_medal_data(&self, data: u64, standard: &mut RankMedal, wild: &mut RankMedal) {
        let Some(class) = self.map_class(data) else {
            return;
        };
        let Some(keys) = mono::read_instance_ptr_nz(self.mem, data, &class, "keySlots") else {
            return;
        };
        let Some(values) = mono::read_instance_ptr_nz(self.mem, data, &class, "valueSlots") else {
            return;
        };
        let Some(count) = self.net_array_len(keys) else {
            return;
        };
        if self.net_array_len(values) != Some(count) {
            return;
        }
        for i in 0..count as u64 {
            // PegasusShared.FormatType: FT_WILD=1, FT_STANDARD=2；其它模式不混入这两栏。
            let format = self.mem.read_i32(keys + PTR_SIZE * 4 + i * 4);
            let target = match format {
                Some(1) => &mut *wild,
                Some(2) => &mut *standard,
                _ => continue,
            };
            if let Some(value) = self.mem.read_ptr_nz(values + PTR_SIZE * 4 + i * PTR_SIZE) {
                self.read_medal_format(value, target);
            }
        }
    }

    fn read_medal_format(&self, fmt_obj: u64, out: &mut RankMedal) {
        let Some(vt) = self.mem.read_ptr_nz(fmt_obj) else {
            return;
        };
        let Some(klass) = self.mem.read_ptr_nz(vt) else {
            return;
        };
        let Some(ci) = self.classes.build(self.mem, klass, &self.off) else {
            return;
        };
        if let Some(v) = self.first_i32(fmt_obj, &ci, &LEAGUE_FIELDS) {
            out.league = Some(v);
        }
        if let Some(v) = self.first_i32(fmt_obj, &ci, &STAR_FIELDS) {
            out.stars = Some(v);
        }
        if let Some(v) = self.first_i32(fmt_obj, &ci, &LEGEND_FIELDS) {
            out.legend = Some(v);
        }
    }

    /// `NetCacheBaconRatingInfo` 的单人分与 Duo 分（B3-11）。
    fn read_bg_ratings(&self, obj: u64) -> (Option<i32>, Option<i32>) {
        let Some(ci) = self.classes.get("NetCacheBaconRatingInfo").or_else(|| {
            let vt = self.mem.read_ptr_nz(obj)?;
            let klass = self.mem.read_ptr_nz(vt)?;
            self.classes.build(self.mem, klass, &self.off)
        }) else {
            return (None, None);
        };
        (
            self.first_i32(obj, &ci, &RATING_FIELDS),
            self.first_i32(obj, &ci, &DUOS_RATING_FIELDS),
        )
    }

    /// 有类表却读不出场景时的 v1 诊断串。
    pub fn scene_note(&self) -> Option<String> {
        let ci = self.classes.get("SceneMgr")?;
        Some(format!(
            "SceneMgr fields={} vtable={} vtsz={}",
            ci.fields.len(),
            if *ci.vtable.borrow() != 0 { 1 } else { 0 },
            *ci.vtable_size.borrow()
        ))
    }

    /* ---------------- 竞技场三选一 ---------------- */

    /// Firestone ArenaInfoReader.ReadCardOptions：DraftDisplay.s_instance.m_choices[i].m_cardID。
    pub fn read_arena_choices(&self) -> ArenaChoices {
        let mut out = ArenaChoices::default();
        let mut bits = String::new();
        for class_name in ARENA_CLASS_NAMES {
            let Some(ci) = self.classes.get(class_name) else {
                push_bit(&mut bits, &format!("{class_name}:absent"));
                continue;
            };
            mono::ensure_vtable(self.mem, &ci, &self.off);
            let field_count = ci.fields.len();
            let Some(inst) = mono::read_singleton(self.mem, &ci, &self.off) else {
                let statics: Vec<&str> = ci
                    .fields
                    .iter()
                    .filter(|f| f.is_static)
                    .map(|f| f.name.as_str())
                    .collect();
                push_bit(
                    &mut bits,
                    &format!(
                        "{class_name}:noInst,vt={},fields={field_count},sf={}",
                        if *ci.vtable.borrow() != 0 { 1 } else { 0 },
                        statics.join(",")
                    ),
                );
                continue;
            };
            let (choices, packages, list_size, choice_err) = self.choices_from_object(inst, &ci);
            let popup = self.read_package_popup(inst, &ci);
            if choices.is_some() {
                out.choices = choices;
                out.packages = packages;
            }
            if popup.is_some() {
                out.package_popup = popup;
            }
            if out.choices.is_some() || out.package_popup.is_some() {
                out.miss = None;
                return out;
            }
            push_bit(
                &mut bits,
                &format!(
                    "{class_name}:instOk,list={list_size},err={},fields={field_count}",
                    choice_err.as_deref().unwrap_or("none")
                ),
            );
        }
        out.miss = Some(bits);
        out
    }

    #[expect(
        clippy::type_complexity,
        reason = "四元组只在本文件两处解构，单独起结构体名不增加信息"
    )]
    fn choices_from_object(
        &self,
        obj: u64,
        ci: &mono::ClassInfo,
    ) -> (
        Option<Vec<String>>,
        Option<Vec<Vec<String>>>,
        i32,
        Option<String>,
    ) {
        let mut list_size = -1;
        let mut err = Some("noList".to_string());
        // 不含 m_chosenCards：选完后那是已选牌，不是当前三选一
        for fname in [
            "m_choices",
            "m_draftChoices",
            "m_choiceActors",
            "Choices",
            "<m_choices>k__BackingField",
        ] {
            let Some(list) = mono::read_instance_ptr_nz(self.mem, obj, ci, fname) else {
                continue;
            };
            let bundle = self.read_choice_bundle(list);
            list_size = bundle.size;
            if let Some((choices, packages)) = bundle.ok {
                return (Some(choices), Some(packages), list_size, None);
            }
            err = Some(format!(
                "{fname}:{}",
                bundle.err.as_deref().unwrap_or("fail")
            ));
        }
        // 兜底：扫所有实例字段，找形状对得上的列表
        for f in &ci.fields {
            if f.is_static {
                continue;
            }
            let Some(list) = self.mem.read_ptr_nz(obj.wrapping_add(f.offset as u64)) else {
                continue;
            };
            let bundle = self.read_choice_bundle(list);
            if let Some((choices, packages)) = bundle.ok {
                return (Some(choices), Some(packages), bundle.size, None);
            }
            if bundle.size == 3 {
                list_size = bundle.size;
                err = Some(format!(
                    "{}:{}",
                    f.name,
                    bundle.err.as_deref().unwrap_or("fail")
                ));
            }
        }
        (None, None, list_size, err)
    }

    fn read_choice_bundle(&self, list_obj: u64) -> ChoiceBundle {
        let Some(c) = mono::list_contents(self.mem, self.classes, list_obj, &self.off, 0, 16)
        else {
            return ChoiceBundle::fail(0, "badList");
        };
        if c.size != 3 {
            return ChoiceBundle::fail(c.size, &format!("size={}", c.size));
        }
        let mut ids = Vec::with_capacity(3);
        let mut pkgs: Vec<Vec<String>> = vec![Vec::new(), Vec::new(), Vec::new()];
        for i in 0..3u64 {
            let Some(item) = self.mem.read_ptr_nz(c.items.wrapping_add(i * PTR_SIZE)) else {
                return ChoiceBundle::fail(c.size, &format!("nullItem{i}"));
            };
            let Some(id) = self.card_id_from_object(item, 0, &mut HashSet::new()) else {
                let tname = mono::type_name_of_object(self.mem, item, &self.off)
                    .unwrap_or_else(|| "?".to_string());
                return ChoiceBundle::fail(c.size, &format!("noCardId{i}:{tname}"));
            };
            if is_hero_power_id(&id) {
                return ChoiceBundle::fail(c.size, "heroPower");
            }
            ids.push(id);
            if let Some(nested) = self.read_package_ids_on_choice(item) {
                pkgs[i as usize] = nested;
            }
        }
        ChoiceBundle {
            ok: Some((ids, pkgs)),
            size: c.size,
            err: None,
        }
    }

    fn read_package_ids_on_choice(&self, choice: u64) -> Option<Vec<String>> {
        let ci = self.classes.class_of(self.mem, choice, &self.off)?;
        for fname in [
            "m_packageCardIds",
            "PackageCardIds",
            "<PackageCardIds>k__BackingField",
        ] {
            let Some(list) = mono::read_instance_ptr_nz(self.mem, choice, &ci, fname) else {
                continue;
            };
            if let Some(ids) = self.read_card_id_list_flexible(list, 1, 12) {
                return Some(ids);
            }
        }
        None
    }

    /// Firestone ReadPackageCardOptions：
    /// m_packageCardsPopup.m_relatedCardsTray.m_relatedCardList.m_list[*].m_CardId。
    /// 弹层未开（按钮未 enable）则不读，避免陈旧列表。
    fn read_package_popup(
        &self,
        display: u64,
        display_ci: &mono::ClassInfo,
    ) -> Option<Vec<String>> {
        let popup =
            mono::read_instance_ptr_nz(self.mem, display, display_ci, "m_packageCardsPopup")?;
        let popup_ci = self.classes.class_of(self.mem, popup, &self.off)?;
        if let Some(btn) =
            mono::read_instance_ptr_nz(self.mem, popup, &popup_ci, "m_chooseButtonVisualController")
        {
            if let Some(btn_ci) = self.classes.class_of(self.mem, btn, &self.off) {
                if mono::read_instance_i32(self.mem, btn, &btn_ci, "m_enabledInternally") == Some(0)
                {
                    return None;
                }
            }
        }
        let mut cur = popup;
        let mut cur_ci = popup_ci;
        for fname in ["m_relatedCardsTray", "m_relatedCardList", "m_list"] {
            let next = mono::read_instance_ptr_nz(self.mem, cur, &cur_ci, fname)?;
            cur = next;
            cur_ci = self.classes.class_of(self.mem, cur, &self.off)?;
        }
        self.read_card_id_list_flexible(cur, 1, 16)
    }

    fn read_card_id_list_flexible(&self, list_obj: u64, min: i32, max: i32) -> Option<Vec<String>> {
        let c = mono::list_contents(self.mem, self.classes, list_obj, &self.off, min, max)?;
        let mut acc = Vec::with_capacity(c.size as usize);
        for i in 0..c.size as u64 {
            let item = self.mem.read_ptr_nz(c.items.wrapping_add(i * PTR_SIZE))?;
            let id = match mono::read_mono_string(self.mem, item) {
                Some(s) if looks_like_card_id(&s) => s,
                _ => self.card_id_from_object(item, 0, &mut HashSet::new())?,
            };
            if is_hero_power_id(&id) {
                return None;
            }
            acc.push(id);
        }
        Some(acc)
    }

    /* ---------------- 竞技场权威牌集 ---------------- */

    /// Firestone ArenaInfoReader.ReadArenaDeck：DraftManager → m_*DraftDeck → m_slots。
    pub fn read_draft_decks(&self) -> DraftDecks {
        let mut out = DraftDecks::default();
        let mut bits = String::new();
        for class_name in DRAFT_MANAGER_CLASS_NAMES {
            let Some(ci) = self.classes.get(class_name) else {
                push_bit(&mut bits, &format!("{class_name}:absent"));
                continue;
            };
            mono::ensure_vtable(self.mem, &ci, &self.off);
            let Some(inst) = mono::read_singleton(self.mem, &ci, &self.off) else {
                push_bit(&mut bits, &format!("{class_name}:noInst"));
                continue;
            };
            if let Some(ug) = mono::read_instance_i32(self.mem, inst, &ci, "m_undergroundActive") {
                out.underground_active = Some(ug != 0);
            }
            let draft = self.read_deck_slots(inst, &ci, "m_draftDeck");
            let ug_draft = self.read_deck_slots(inst, &ci, "m_undergroundDraftDeck");
            let ug_redraft = self.read_deck_slots(inst, &ci, "m_undergroundRedraftDeck");
            if draft.is_some() {
                out.draft = draft;
            }
            if ug_draft.is_some() {
                out.underground_draft = ug_draft;
            }
            if ug_redraft.is_some() {
                out.underground_redraft = ug_redraft;
            }
            if out.is_hit() {
                out.miss = None;
                return out;
            }
            // A-12：只读到旗标不算命中，继续尝试下一个候选类；旗标仍保留在 out 里
            push_bit(
                &mut bits,
                &format!(
                    "{class_name}:{}",
                    if out.underground_active.is_some() {
                        "flagOnly"
                    } else {
                        "noDeck"
                    }
                ),
            );
        }
        out.miss = if out.underground_active.is_some() {
            None
        } else {
            Some(bits)
        };
        out
    }

    /// 读 CollectionDeck/DraftDeck.m_slots；成功时返回 Some（可为空 vec），读失败返回 None。
    fn read_deck_slots(
        &self,
        manager: u64,
        manager_ci: &mono::ClassInfo,
        deck_field: &str,
    ) -> Option<Vec<DeckSlot>> {
        let deck = mono::read_instance_ptr_nz(self.mem, manager, manager_ci, deck_field)?;
        let deck_ci = self.classes.class_of(self.mem, deck, &self.off)?;
        let Some(slots_list) = mono::read_instance_ptr_nz(self.mem, deck, &deck_ci, "m_slots")
        else {
            return Some(Vec::new());
        };
        // 完整构筑 30 张；槽位按牌种计通常 ≤30，放宽到 40 防地下/异常
        let c = mono::list_contents(self.mem, self.classes, slots_list, &self.off, 0, 40)?;
        if c.size == 0 {
            return Some(Vec::new());
        }
        let mut acc = Vec::with_capacity(c.size as usize);
        for i in 0..c.size as u64 {
            let Some(item) = self.mem.read_ptr_nz(c.items.wrapping_add(i * PTR_SIZE)) else {
                continue;
            };
            let Some(id) = self.card_id_from_object(item, 0, &mut HashSet::new()) else {
                continue;
            };
            if is_hero_power_id(&id) {
                continue;
            }
            let mut count = 1;
            if let Some(slot_ci) = self.classes.class_of(self.mem, item, &self.off) {
                if let Some(c) = mono::read_instance_i32(self.mem, item, &slot_ci, "m_count") {
                    if c > 0 {
                        count = c.min(30);
                    }
                }
            }
            acc.push(DeckSlot { card_id: id, count });
        }
        Some(acc)
    }

    /* ---------------- 悬停卡 / 商店 / 部落 ---------------- */

    /// 悬停卡 + 读不到时的诊断（真机缺陷 #10）：没悬停（字段为空）不算未命中；输入类有实例却一个候选字段都没有、
    /// 或读到了对象却解不出卡号（记 `类.字段:对象类型`）才报。
    pub fn read_hover_full(&self) -> HoverRead {
        let mut miss: Vec<String> = Vec::new();
        let mut any_input = false;
        for class_name in ["InputManager", "GameState", "InputMgr"] {
            let Some(ci) = self.classes.get(class_name) else {
                continue;
            };
            let is_input = class_name != "GameState";
            any_input |= is_input;
            let Some(inst) = self.singleton(class_name) else {
                if is_input {
                    miss.push(format!("{class_name}:noInst"));
                }
                continue;
            };
            if is_input && !HOVER_FIELDS.iter().any(|f| ci.field(f).is_some()) {
                miss.push(format!("{class_name}:noField"));
            }
            for field in HOVER_FIELDS {
                let Some(obj) = mono::read_instance_ptr_nz(self.mem, inst, &ci, field) else {
                    continue;
                };
                if let Some(id) = self.card_id_from_object(obj, 0, &mut HashSet::new()) {
                    return HoverRead {
                        card: Some(id),
                        miss: None,
                    };
                }
                let tname = mono::type_name_of_object(self.mem, obj, &self.off).unwrap_or_default();
                miss.push(format!("{class_name}.{field}:{tname}"));
            }
        }
        if !any_input {
            miss.push("InputManager:absent".into());
        }
        HoverRead {
            card: None,
            miss: (!miss.is_empty()).then(|| miss.join(";")),
        }
    }

    pub fn read_shop(&self) -> Option<Vec<String>> {
        for class_name in ["BaconBoard", "MinionShop", "TavernMinionBoard", "ShopBoard"] {
            let Some(ci) = self.classes.get(class_name) else {
                continue;
            };
            let Some(inst) = self.singleton(class_name) else {
                continue;
            };
            for field in ["m_minions", "m_cards", "m_shopMinions", "m_board"] {
                let Some(list) = mono::read_instance_ptr_nz(self.mem, inst, &ci, field) else {
                    continue;
                };
                if let Some(ids) = self.read_card_id_list_flexible(list, 1, 7) {
                    return Some(ids);
                }
            }
        }
        None
    }

    /// GameState 上的 AvailableRaces；读不到就当没有（本局部落的唯一来源，B3-07 起日志侧无兜底，
    /// 宿主按「部落未知」不过滤随从池）。
    pub fn read_available_races(&self) -> Option<Vec<i32>> {
        let ci = self.classes.get("GameState")?;
        let inst = mono::read_singleton(self.mem, &ci, &self.off)?;
        for field in [
            "m_availableRaces",
            "AvailableRaces",
            "m_races",
            "m_validRaces",
            "<AvailableRaces>k__BackingField",
            "m_AvailableRaces",
        ] {
            let Some(list) = mono::read_instance_ptr_nz(self.mem, inst, &ci, field) else {
                continue;
            };
            if let Some(races) = mono::read_int_list(self.mem, self.classes, list, &self.off, 2, 8)
            {
                return Some(races);
            }
        }
        None
    }

    /* ---------------- cardId 探针 ---------------- */

    /// HearthMirror 经典路径：choice.m_actor.m_entityDef.m_cardId；深度 ≤3，带预算与 visited。
    fn card_id_from_object(
        &self,
        obj: u64,
        depth: i32,
        visited: &mut HashSet<u64>,
    ) -> Option<String> {
        if obj == 0 || depth > 3 {
            return None;
        }
        if !visited.insert(obj) {
            return None;
        }
        if self.probe_budget.get() <= 0 {
            return None;
        }
        self.probe_budget.set(self.probe_budget.get() - 1);
        let vt = self.mem.read_ptr(obj)?;
        let klass = self.mem.read_ptr(vt)?;
        let ci = match mono::type_name_of_object(self.mem, obj, &self.off)
            .and_then(|n| self.classes.get(&n))
        {
            Some(ci) => ci,
            None => self.classes.build(self.mem, klass, &self.off)?,
        };
        if let Some(id) = self.card_id_fields(obj, &ci) {
            return Some(id);
        }

        // 对局里的牌（`Card`）卡号在 `m_entity`（Entity → EntityBase 的卡号字段）上，`m_actor.m_entityDef`
        // 多半为空；没有这条链只能靠下面逐字段探针碰运气（预算有限，真机缺陷 #10）
        for chain in [
            &["m_actor", "m_entityDef"][..],
            &["m_entity"][..],
            &["m_entityDef"][..],
            &["m_actor"][..],
        ] {
            let mut cur = obj;
            let mut cur_ci = ci.clone();
            let mut ok = true;
            for fname in chain {
                let Some(next) = mono::read_instance_ptr_nz(self.mem, cur, &cur_ci, fname) else {
                    ok = false;
                    break;
                };
                cur = next;
                match self.classes.class_of(self.mem, cur, &self.off) {
                    Some(c) => cur_ci = c,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                if let Some(id) = self.card_id_fields(cur, &cur_ci) {
                    return Some(id);
                }
                if depth < 3 {
                    if let Some(id) = self.card_id_from_object(cur, depth + 1, visited) {
                        return Some(id);
                    }
                }
            }
        }

        for f in &ci.fields {
            if f.is_static {
                continue;
            }
            let Some(child) = self.mem.read_ptr_nz(obj.wrapping_add(f.offset as u64)) else {
                continue;
            };
            if let Some(s) = mono::read_mono_string(self.mem, child) {
                if looks_like_card_id(&s) {
                    return Some(s);
                }
            }
            if depth < 3 {
                if let Some(id) = self.card_id_from_object(child, depth + 1, visited) {
                    return Some(id);
                }
            }
        }
        None
    }

    fn card_id_fields(&self, obj: u64, ci: &mono::ClassInfo) -> Option<String> {
        if obj == 0 {
            return None;
        }
        for fname in CARD_ID_FIELD_NAMES {
            let Some(str_ptr) = mono::read_instance_ptr_nz(self.mem, obj, ci, fname) else {
                continue;
            };
            if let Some(s) = mono::read_mono_string(self.mem, str_ptr) {
                if looks_like_card_id(&s) {
                    return Some(s);
                }
            }
        }
        None
    }
}

struct ChoiceBundle {
    ok: Option<(Vec<String>, Vec<Vec<String>>)>,
    size: i32,
    err: Option<String>,
}

impl ChoiceBundle {
    fn fail(size: i32, err: &str) -> Self {
        ChoiceBundle {
            ok: None,
            size,
            err: Some(err.to_string()),
        }
    }
}

fn push_bit(bits: &mut String, s: &str) {
    if !bits.is_empty() {
        bits.push('|');
    }
    bits.push_str(s);
}

/// 组装帧里的 `arenaDraft` 对象；全空时返回 None（v1 只在有内容时才写这一段）。
pub fn build_arena_draft(choices: &ArenaChoices, decks: &DraftDecks) -> Option<ArenaDraft> {
    let got_choices = choices.is_hit();
    let got_decks = decks.is_hit();
    if !got_choices && !got_decks && decks.underground_active.is_none() {
        return None;
    }
    let mut out = ArenaDraft::default();
    if let Some(c) = choices.choices.as_ref().filter(|c| c.len() == 3) {
        out.choices = Some(c.clone());
        // 礼包全空时整键省略（v1 HasAnyPackage）
        if let Some(p) = choices
            .packages
            .as_ref()
            .filter(|p| p.iter().any(|x| !x.is_empty()))
        {
            out.packages = Some(p.clone());
        }
    }
    if let Some(p) = choices.package_popup.as_ref().filter(|p| !p.is_empty()) {
        out.package_popup = Some(p.clone());
    }
    out.underground_active = decks.underground_active;
    if got_decks {
        out.decks = Some(ArenaDecks {
            draft: decks.draft.clone().map(|slots| DeckSlots { slots }),
            underground_draft: decks
                .underground_draft
                .clone()
                .map(|slots| DeckSlots { slots }),
            underground_redraft: decks
                .underground_redraft
                .clone()
                .map(|slots| DeckSlots { slots }),
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mono::fixture::{FieldSpec, Heap, OFF};

    /// 造一份含指定类的 class_cache，并跑真正的 load_classes（连扫表路径一起测）。
    struct Game {
        heap: Heap,
        klasses: Vec<u64>,
    }

    impl Game {
        fn new() -> Self {
            Game {
                heap: Heap::new(),
                klasses: Vec::new(),
            }
        }

        /// 注册一个带 s_instance 静态字段的单例类，返回 (实例地址, vtable)。
        fn singleton_class(
            &mut self,
            name: &'static str,
            mut fields: Vec<FieldSpec>,
        ) -> (u64, u64) {
            fields.insert(
                0,
                FieldSpec {
                    name: "s_instance",
                    offset: 0x0,
                    is_static: true,
                },
            );
            let (klass, vtable, static_data) = self.heap.class(name, &fields);
            let inst = self.heap.object(vtable, 0x200);
            self.heap.mem.put_u64(static_data, inst);
            self.klasses.push(klass);
            (inst, vtable)
        }

        fn plain_class(&mut self, name: &'static str, fields: Vec<FieldSpec>) -> (u64, u64) {
            let (klass, vtable, _) = self.heap.class(name, &fields);
            (klass, vtable)
        }

        fn classes(&mut self) -> Classes {
            let table = self.heap.alloc(0x40 + self.klasses.len() * 8);
            for (i, k) in self.klasses.iter().enumerate() {
                self.heap.mem.put_u64(table + (i as u64) * 8, *k);
            }
            let image = self.heap.alloc(0x600);
            self.heap.mem.put_i32(
                image + (OFF.image_class_cache + OFF.hash_table_size) as u64,
                self.klasses.len() as i32,
            );
            self.heap.mem.put_u64(
                image + (OFF.image_class_cache + OFF.hash_table_table) as u64,
                table,
            );
            mono::load_classes(&self.heap.mem, image, &OFF)
        }
    }

    #[test]
    fn card_id_shape_matches_v1() {
        assert!(looks_like_card_id("CS2_029"));
        assert!(looks_like_card_id("BG20_100"));
        assert!(!looks_like_card_id("!!"));
        assert!(!looks_like_card_id("12_ABC"));
        assert!(!looks_like_card_id("ab"));
        assert!(!looks_like_card_id(&"A".repeat(81)));
        assert!(!looks_like_card_id("CS2-029"));
        assert!(is_hero_power_id("HERO_01bp"));
        assert!(!is_hero_power_id("HERO_01"));
    }

    #[test]
    fn reads_scene_from_scene_mgr() {
        let mut g = Game::new();
        let (inst, _) = g.singleton_class(
            "SceneMgr",
            vec![FieldSpec {
                name: "m_mode",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_i32(inst + 0x20, SCENE_DRAFT);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(r.read_scene(), Some(SCENE_DRAFT));
        assert!(r
            .scene_note()
            .expect("note")
            .starts_with("SceneMgr fields="));
    }

    #[test]
    fn reads_rank_and_bg_rating_from_net_cache() {
        let mut g = Game::new();
        let (nc_inst, _) = g.singleton_class(
            "NetCache",
            vec![FieldSpec {
                name: "m_netCache",
                offset: 0x20,
                is_static: false,
            }],
        );
        // 段位对象：NetCacheMedalInfo{Standard,Wild} → MedalFormat{LeagueId,StarLevel,LegendRank}
        let (_, fmt_vt) = g.plain_class(
            "MedalFormat",
            vec![
                FieldSpec {
                    name: "LeagueId",
                    offset: 0x10,
                    is_static: false,
                },
                FieldSpec {
                    name: "StarLevel",
                    offset: 0x14,
                    is_static: false,
                },
                FieldSpec {
                    name: "LegendRank",
                    offset: 0x18,
                    is_static: false,
                },
            ],
        );
        let std_fmt = g.heap.object(fmt_vt, 0x40);
        g.heap.mem.put_i32(std_fmt + 0x10, 5);
        g.heap.mem.put_i32(std_fmt + 0x14, 2);
        g.heap.mem.put_i32(std_fmt + 0x18, 0);
        let wild_fmt = g.heap.object(fmt_vt, 0x40);
        g.heap.mem.put_i32(wild_fmt + 0x10, 0);
        g.heap.mem.put_i32(wild_fmt + 0x14, 0);
        g.heap.mem.put_i32(wild_fmt + 0x18, 120);
        let (_, medal_vt) = g.plain_class(
            "NetCacheMedalInfo",
            vec![
                FieldSpec {
                    name: "Standard",
                    offset: 0x10,
                    is_static: false,
                },
                FieldSpec {
                    name: "Wild",
                    offset: 0x18,
                    is_static: false,
                },
            ],
        );
        let medal = g.heap.object(medal_vt, 0x40);
        g.heap.mem.put_u64(medal + 0x10, std_fmt);
        g.heap.mem.put_u64(medal + 0x18, wild_fmt);

        let (_, bacon_vt) = g.plain_class(
            "NetCacheBaconRatingInfo",
            vec![
                FieldSpec {
                    name: "Rating",
                    offset: 0x10,
                    is_static: false,
                },
                // B3-11：Duo 分是独立字段
                FieldSpec {
                    name: "DuosRating",
                    offset: 0x14,
                    is_static: false,
                },
            ],
        );
        let bacon = g.heap.object(bacon_vt, 0x40);
        g.heap.mem.put_i32(bacon + 0x10, 4500);
        g.heap.mem.put_i32(bacon + 0x14, 3900);

        // 字典：entries 数组，stride 0x18，value @ +0x10
        let entries = g.heap.alloc(0x40 + 2 * 0x18);
        g.heap.mem.put_i32(entries + PTR_SIZE * 3, 2);
        let data = entries + PTR_SIZE * 4;
        g.heap.mem.put_i32(data, 1);
        g.heap.mem.put_u64(data + 0x10, medal);
        g.heap.mem.put_i32(data + 0x18, 1);
        g.heap.mem.put_u64(data + 0x18 + 0x10, bacon);
        let (_, map_vt) = g.plain_class(
            "Dictionary`2",
            vec![FieldSpec {
                name: "_entries",
                offset: 0x18,
                is_static: false,
            }],
        );
        let map = g.heap.object(map_vt, 0x40);
        g.heap.mem.put_u64(map + 0x18, entries);
        g.heap.mem.put_u64(nc_inst + 0x20, map);

        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let (rank, bg) = r.read_net_cache();
        let rank = rank.expect("rank");
        assert_eq!(rank.standard.league, Some(5));
        assert_eq!(rank.standard.stars, Some(2));
        assert_eq!(rank.wild.legend, Some(120));
        assert_eq!(bg, Some(4500));
        let full = r.read_net_cache_full();
        assert_eq!(full.bg_rating, Some(4500));
        assert_eq!(full.bg_duos_rating, Some(3900), "Duo 分另读 DuosRating");
    }

    /// 造一个带 m_cardId 的卡对象。
    fn card_object(g: &mut Game, vt: u64, card_id: &str) -> u64 {
        let obj = g.heap.object(vt, 0x40);
        let s = g.heap.mono_string(card_id);
        g.heap.mem.put_u64(obj + 0x10, s);
        obj
    }

    #[test]
    fn reads_arena_choices_packages_and_decks() {
        let mut g = Game::new();
        let (_, choice_vt) = g.plain_class(
            "DraftChoice",
            vec![
                FieldSpec {
                    name: "m_cardId",
                    offset: 0x10,
                    is_static: false,
                },
                FieldSpec {
                    name: "m_packageCardIds",
                    offset: 0x18,
                    is_static: false,
                },
            ],
        );
        let c1 = card_object(&mut g, choice_vt, "CS2_029");
        let c2 = card_object(&mut g, choice_vt, "EX1_116");
        let c3 = card_object(&mut g, choice_vt, "NEW1_019");
        // 第一张带礼包子卡（MonoString 列表）
        let pkg_id = g.heap.mono_string("CS2_024");
        let pkg_list = g.heap.list(&[pkg_id]);
        g.heap.mem.put_u64(c1 + 0x18, pkg_list);
        let choices_list = g.heap.list(&[c1, c2, c3]);

        let (display_inst, _) = g.singleton_class(
            "DraftDisplay",
            vec![FieldSpec {
                name: "m_choices",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(display_inst + 0x20, choices_list);

        // DraftManager：旗标 + m_draftDeck.m_slots
        let (_, slot_vt) = g.plain_class(
            "DeckSlot",
            vec![
                FieldSpec {
                    name: "m_cardId",
                    offset: 0x10,
                    is_static: false,
                },
                FieldSpec {
                    name: "m_count",
                    offset: 0x18,
                    is_static: false,
                },
            ],
        );
        let s1 = card_object(&mut g, slot_vt, "CS2_029");
        g.heap.mem.put_i32(s1 + 0x18, 2);
        let s2 = card_object(&mut g, slot_vt, "EX1_116");
        g.heap.mem.put_i32(s2 + 0x18, 1);
        let slots_list = g.heap.list(&[s1, s2]);
        let (_, deck_vt) = g.plain_class(
            "DraftDeck",
            vec![FieldSpec {
                name: "m_slots",
                offset: 0x10,
                is_static: false,
            }],
        );
        let deck = g.heap.object(deck_vt, 0x40);
        g.heap.mem.put_u64(deck + 0x10, slots_list);
        let (mgr_inst, _) = g.singleton_class(
            "DraftManager",
            vec![
                FieldSpec {
                    name: "m_undergroundActive",
                    offset: 0x20,
                    is_static: false,
                },
                FieldSpec {
                    name: "m_draftDeck",
                    offset: 0x28,
                    is_static: false,
                },
            ],
        );
        g.heap.mem.put_i32(mgr_inst + 0x20, 1);
        g.heap.mem.put_u64(mgr_inst + 0x28, deck);

        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let choices = r.read_arena_choices();
        assert!(choices.is_hit(), "miss={:?}", choices.miss);
        assert_eq!(
            choices.choices.as_deref(),
            Some(&["CS2_029".to_string(), "EX1_116".into(), "NEW1_019".into()][..])
        );
        assert_eq!(
            choices.packages.as_ref().expect("packages"),
            &vec![vec!["CS2_024".to_string()], vec![], vec![]]
        );

        let decks = r.read_draft_decks();
        assert_eq!(decks.underground_active, Some(true));
        let draft = decks.draft.as_ref().expect("draft slots");
        assert_eq!(draft.len(), 2);
        assert_eq!(draft[0].card_id, "CS2_029");
        assert_eq!(draft[0].count, 2);
        // 未读到的 deck 保持 None，Node 端才不会用空集覆盖 ArenaStore
        assert!(decks.underground_draft.is_none());

        let arena = build_arena_draft(&choices, &decks).expect("arenaDraft");
        assert_eq!(arena.underground_active, Some(true));
        assert!(arena.packages.is_some());
        let decks_json = arena.decks.as_ref().expect("decks");
        assert!(decks_json.draft.is_some());
        assert!(decks_json.underground_redraft.is_none());
    }

    /// IR-D-04 的前提：选秀一开始 `DraftManager.m_draftDeck` 就在，`m_slots` 还是空表时牌集这一路也算
    /// 「读到了」（`Some(vec![])`、`is_hit()` 为真）——`arenaMiss` 因此不能以「牌集也读不到」为前提。
    #[test]
    fn empty_draft_deck_still_counts_as_read() {
        let mut g = Game::new();
        let (_, deck_vt) = g.plain_class(
            "DraftDeck",
            vec![FieldSpec {
                name: "m_slots",
                offset: 0x10,
                is_static: false,
            }],
        );
        let deck = g.heap.object(deck_vt, 0x40);
        let empty = g.heap.list(&[]);
        g.heap.mem.put_u64(deck + 0x10, empty);
        let (mgr_inst, _) = g.singleton_class(
            "DraftManager",
            vec![FieldSpec {
                name: "m_draftDeck",
                offset: 0x28,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(mgr_inst + 0x28, deck);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let decks = r.read_draft_decks();
        assert_eq!(decks.draft.as_ref().map(Vec::len), Some(0));
        assert!(decks.is_hit(), "空牌集也算读到");
        // DraftDisplay 没加载：候选读不到
        let choices = r.read_arena_choices();
        assert!(!choices.is_hit());
        assert!(
            choices
                .miss
                .as_deref()
                .is_some_and(|m| m.contains("DraftDisplay:absent")),
            "{:?}",
            choices.miss
        );
    }

    #[test]
    fn arena_miss_reports_absent_classes() {
        let mut g = Game::new();
        g.singleton_class(
            "SceneMgr",
            vec![FieldSpec {
                name: "m_mode",
                offset: 0x20,
                is_static: false,
            }],
        );
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let choices = r.read_arena_choices();
        assert!(!choices.is_hit());
        assert_eq!(
            choices.miss.as_deref(),
            Some("DraftDisplay:absent|DraftManager:absent|ArenaDraftManager:absent")
        );
        let decks = r.read_draft_decks();
        assert_eq!(
            decks.miss.as_deref(),
            Some("DraftManager:absent|ArenaDraftManager:absent")
        );
        assert!(build_arena_draft(&choices, &decks).is_none());
    }

    #[test]
    fn reads_hover_shop_and_races() {
        let mut g = Game::new();
        let (_, card_vt) = g.plain_class(
            "Card",
            vec![FieldSpec {
                name: "m_cardId",
                offset: 0x10,
                is_static: false,
            }],
        );
        let hovered = card_object(&mut g, card_vt, "CS2_029");
        let (input_inst, _) = g.singleton_class(
            "InputManager",
            vec![FieldSpec {
                name: "m_mousedOverCard",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(input_inst + 0x20, hovered);

        let m1 = card_object(&mut g, card_vt, "BGS_123");
        let m2 = card_object(&mut g, card_vt, "BG20_100");
        let shop_list = g.heap.list(&[m1, m2]);
        let (bacon_inst, _) = g.singleton_class(
            "BaconBoard",
            vec![FieldSpec {
                name: "m_minions",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(bacon_inst + 0x20, shop_list);

        let races = g.heap.int_list(&[20, 14, 15]);
        let (gs_inst, _) = g.singleton_class(
            "GameState",
            vec![FieldSpec {
                name: "m_availableRaces",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(gs_inst + 0x20, races);

        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(r.read_hover_full().card.as_deref(), Some("CS2_029"));
        assert_eq!(
            r.read_shop().as_deref(),
            Some(&["BGS_123".to_string(), "BG20_100".into()][..])
        );
        assert_eq!(r.read_available_races(), Some(vec![20, 14, 15]));
    }

    /// IR-D-26：`card_id_from_object` 把每个非静态字段都当指针读；字段值为 -1（`u64::MAX`）时
    /// `read_mono_string` 里的裸 `obj + 0x10` 在 dev / test 档溢出 panic（`cargo tauri dev` 下内存线程
    /// 反复重启、`loopHealth` 飙升）。商店列表的 `_items` 为 -1 时 `list_contents` 同理。
    /// 修后跳过垃圾字段、照常从下一个字段读出卡 id；垃圾列表读不出即 `None`。
    #[test]
    fn garbage_field_values_do_not_panic_the_reader() {
        let mut g = Game::new();
        let (_, card_vt) = g.plain_class(
            "Card",
            vec![
                FieldSpec {
                    name: "m_cardId",
                    offset: 0x10,
                    is_static: false,
                },
                FieldSpec {
                    name: "m_other",
                    offset: 0x18,
                    is_static: false,
                },
            ],
        );
        let hovered = g.heap.object(card_vt, 0x40);
        g.heap.mem.put_u64(hovered + 0x10, u64::MAX);
        let good = g.heap.mono_string("CS2_029");
        g.heap.mem.put_u64(hovered + 0x18, good);
        let (input_inst, _) = g.singleton_class(
            "InputManager",
            vec![FieldSpec {
                name: "m_mousedOverCard",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(input_inst + 0x20, hovered);

        // 商店：List 对象无 vtable（走硬编码布局回退），`_items` 指向地址空间顶端
        let shop_list = g.heap.alloc(0x40);
        g.heap.mem.put_u64(shop_list + 0x10, u64::MAX - 8);
        g.heap.mem.put_i32(shop_list + 0x18, 3);
        let (bacon_inst, _) = g.singleton_class(
            "BaconBoard",
            vec![FieldSpec {
                name: "m_minions",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(bacon_inst + 0x20, shop_list);

        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(r.read_hover_full().card.as_deref(), Some("CS2_029"));
        assert_eq!(r.read_shop(), None);
    }

    #[test]
    fn probe_budget_is_shared_across_readers_of_one_capture() {
        // 选秀重扫会换一份类表、从而换一个 Reader；预算必须跟着走，
        // 否则一次采样能打出数倍于 6000 的 RPM（A-11 要挡的正是这个）。
        let mut g = Game::new();
        let (_, vt) = g.plain_class(
            "Chain",
            vec![FieldSpec {
                name: "m_next",
                offset: 0x10,
                is_static: false,
            }],
        );
        let a = g.heap.object(vt, 0x40);
        let b = g.heap.object(vt, 0x40);
        g.heap.mem.put_u64(a + 0x10, b);
        let classes = g.classes();
        let first = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(first.card_id_from_object(a, 0, &mut HashSet::new()), None);
        let spent = PROBE_BUDGET_PER_CAPTURE - first.probe_budget.get();
        assert!(spent > 0, "第一遍应消耗预算");
        let second = Reader::with_budget(&g.heap.mem, &classes, OFF, first.budget());
        assert_eq!(second.probe_budget.get(), PROBE_BUDGET_PER_CAPTURE - spent);
        assert_eq!(second.card_id_from_object(a, 0, &mut HashSet::new()), None);
        assert!(
            first.probe_budget.get() < PROBE_BUDGET_PER_CAPTURE - spent,
            "两个 Reader 共用同一份预算"
        );
    }

    #[test]
    fn card_id_probe_budget_is_bounded() {
        let mut g = Game::new();
        // 自引用对象图：没有 visited + 预算就会无限递归
        let (_, vt) = g.plain_class(
            "Looper",
            vec![FieldSpec {
                name: "m_self",
                offset: 0x10,
                is_static: false,
            }],
        );
        let obj = g.heap.object(vt, 0x40);
        g.heap.mem.put_u64(obj + 0x10, obj);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(r.card_id_from_object(obj, 0, &mut HashSet::new()), None);
        r.reset_probe_budget();
        assert_eq!(r.probe_budget.get(), PROBE_BUDGET_PER_CAPTURE);
    }

    fn field(name: &'static str, offset: i64) -> FieldSpec {
        FieldSpec {
            name,
            offset,
            is_static: false,
        }
    }

    /// 造一个 `object[]`（MonoArray：长度 @ +0x18，元素 @ +0x20 起）。
    fn object_array(g: &mut Game, items: &[u64]) -> u64 {
        let arr = g.heap.alloc(0x40 + items.len() * 8);
        g.heap.mem.put_i32(arr + PTR_SIZE * 3, items.len() as i32);
        for (i, it) in items.iter().enumerate() {
            g.heap
                .mem
                .put_u64(arr + PTR_SIZE * 4 + i as u64 * PTR_SIZE, *it);
        }
        arr
    }

    /// NetCache 单例 + `m_netCache` 指向一个 `Map`2{valueSlots}`，值数组给定。
    fn net_cache_with_value_slots(g: &mut Game, values: &[u64]) {
        let (nc_inst, _) = g.singleton_class("NetCache", vec![field("m_netCache", 0x20)]);
        let slots = object_array(g, values);
        let (_, map_vt) = g.plain_class("Map`2", vec![field("valueSlots", 0x28)]);
        let map = g.heap.object(map_vt, 0x40);
        g.heap.mem.put_u64(map + 0x28, slots);
        g.heap.mem.put_u64(nc_inst + 0x20, map);
    }

    /// 当前客户端的 ServiceManager → NetCache → Map，以及 MedalData 的标准/狂野键值配对。
    /// 旧版 singleton + Standard/Wild 形状由 reads_rank_and_bg_rating_from_net_cache 保留覆盖。
    #[test]
    fn reads_rank_and_ratings_from_map_value_slots_with_backing_fields() {
        let mut g = Game::new();
        let (_, fmt_vt) = g.plain_class(
            "MedalInfoData",
            vec![
                field("<LeagueId>k__BackingField", 0x10),
                field("<StarLevel>k__BackingField", 0x14),
                field("_LegendRank", 0x18),
            ],
        );
        let std_fmt = g.heap.object(fmt_vt, 0x40);
        g.heap.mem.put_i32(std_fmt + 0x10, 5);
        g.heap.mem.put_i32(std_fmt + 0x14, 32);
        let wild_fmt = g.heap.object(fmt_vt, 0x40);
        g.heap.mem.put_i32(wild_fmt + 0x10, 5);
        g.heap.mem.put_i32(wild_fmt + 0x14, 51);
        g.heap.mem.put_i32(wild_fmt + 0x18, 120);
        let (_, medal_vt) = g.plain_class("NetCacheMedalInfo", vec![field("MedalData", 0x10)]);
        let medal = g.heap.object(medal_vt, 0x40);
        let (_, formats_vt) = g.plain_class(
            "Map`2",
            vec![field("keySlots", 0x20), field("valueSlots", 0x28)],
        );
        let formats = g.heap.object(formats_vt, 0x40);
        // 顺序刻意与标准/狂野输出相反；未知模式和删除后空槽不得覆盖结果。
        let keys = g.heap.alloc(0x40);
        g.heap.mem.put_i32(keys + 0x18, 4);
        for (i, key) in [1, 2, 4, 0].iter().enumerate() {
            g.heap.mem.put_i32(keys + 0x20 + i as u64 * 4, *key);
        }
        let values = object_array(&mut g, &[wild_fmt, std_fmt, wild_fmt, 0]);
        g.heap.mem.put_u64(formats + 0x20, keys);
        g.heap.mem.put_u64(formats + 0x28, values);
        g.heap.mem.put_u64(medal + 0x10, formats);
        let (_, bacon_vt) = g.plain_class(
            "NetCacheBaconRatingInfo",
            vec![
                field("<Rating>k__BackingField", 0x10),
                field("<DuosRating>k__BackingField", 0x14),
            ],
        );
        let bacon = g.heap.object(bacon_vt, 0x40);
        g.heap.mem.put_i32(bacon + 0x10, 6400);
        g.heap.mem.put_i32(bacon + 0x14, 5100);
        let (nc_class, nc_vt) = g.plain_class("NetCache", vec![field("m_netCache", 0x20)]);
        g.klasses.push(nc_class);
        let nc = g.heap.object(nc_vt, 0x40);
        let slots = object_array(&mut g, &[medal, 0, bacon]);
        let (_, map_vt) = g.plain_class("Map`2", vec![field("valueSlots", 0x28)]);
        let map = g.heap.object(map_vt, 0x40);
        g.heap.mem.put_u64(map + 0x28, slots);
        g.heap.mem.put_u64(nc + 0x20, map);

        let (_, info_vt) = g.plain_class(
            "ServiceInfo",
            vec![
                field("<Service>k__BackingField", 0x10),
                field("<State>k__BackingField", 0x18),
            ],
        );
        let info = g.heap.object(info_vt, 0x40);
        g.heap.mem.put_u64(info + 0x10, nc);
        g.heap.mem.put_i32(info + 0x18, 4);
        let entries = g.heap.alloc(0x20 + 2 * 0x18);
        g.heap.mem.put_i32(entries + 0x18, 2);
        g.heap.mem.put_i32(entries + 0x20, -1);
        g.heap.mem.put_u64(entries + 0x30, info); // 已删除槽仍有旧指针，也必须跳过。
        g.heap.mem.put_i32(entries + 0x38, 1);
        g.heap.mem.put_u64(entries + 0x48, info);
        let (_, dict_vt) = g.plain_class(
            "Dictionary`2",
            vec![field("_entries", 0x10), field("_count", 0x18)],
        );
        let dict = g.heap.object(dict_vt, 0x40);
        g.heap.mem.put_u64(dict + 0x10, entries);
        g.heap.mem.put_i32(dict + 0x18, 2);
        let (_, locator_vt) = g.plain_class("ServiceLocator", vec![field("m_services", 0x10)]);
        let locator = g.heap.object(locator_vt, 0x40);
        g.heap.mem.put_u64(locator + 0x10, dict);
        let (_, dynamic_vt) = g.plain_class(
            "DynamicServiceLocator",
            vec![field("m_serviceLocator", 0x10)],
        );
        let dynamic = g.heap.object(dynamic_vt, 0x40);
        g.heap.mem.put_u64(dynamic + 0x10, locator);
        let (manager, _, statics) = g.heap.class(
            "ServiceManager",
            &[
                FieldSpec {
                    name: "s_runtimeServices",
                    offset: 0,
                    is_static: true,
                },
                FieldSpec {
                    name: "s_dynamicServices",
                    offset: 8,
                    is_static: true,
                },
            ],
        );
        let namespace = g.heap.cstr("Blizzard.T5.Services");
        g.heap
            .mem
            .put_u64(manager + OFF.type_definition_namespace as u64, namespace);
        g.heap.mem.put_u64(statics, locator);
        g.heap.mem.put_u64(statics + 8, dynamic);
        g.klasses.push(manager);

        let classes = g.classes();
        let read =
            |mem: &crate::mem::FakeMem| Reader::new(mem, &classes, OFF).read_net_cache_full();
        let full = read(&g.heap.mem);
        let rank = full.rank.expect("valueSlots 布局也要读出段位");
        assert_eq!(rank.standard.league, Some(5));
        assert_eq!(rank.standard.stars, Some(32));
        assert_eq!(rank.wild.stars, Some(51));
        assert_eq!(rank.wild.legend, Some(120));
        assert_eq!(full.bg_rating, Some(6400));
        assert_eq!(full.bg_duos_rating, Some(5100));
        assert_eq!(full.miss, None, "两样都读到不报诊断");
        g.heap.mem.put_i32(info + 0x18, 3);
        assert_eq!(
            read(&g.heap.mem).miss.as_deref(),
            Some("NetCache:serviceNotReady")
        );
        g.heap.mem.put_i32(info + 0x18, 4);
        g.heap.mem.put_i32(entries + 0x38, -1);
        assert_eq!(
            read(&g.heap.mem).miss.as_deref(),
            Some("NetCache:serviceMissing")
        );
        g.heap.mem.put_i32(entries + 0x38, 1);
        g.heap.mem.put_u64(statics, 0);
        assert_eq!(
            read(&g.heap.mem).bg_rating,
            Some(6400),
            "缺 runtime 时按游戏实际路径读 dynamic"
        );
        // runtime 存在却尚无服务时不能越过它，偷偷取 dynamic 的已就绪服务。
        let empty_dict = g.heap.object(dict_vt, 0x40);
        g.heap.mem.put_u64(empty_dict + 0x10, entries);
        let empty_locator = g.heap.object(locator_vt, 0x40);
        g.heap.mem.put_u64(empty_locator + 0x10, empty_dict);
        g.heap.mem.put_u64(statics, empty_locator);
        assert_eq!(
            read(&g.heap.mem).miss.as_deref(),
            Some("NetCache:serviceMissing")
        );
    }

    /// 真机缺陷 #14 的诊断：`netMiss` 说出停在哪一步——类 / 单例缺失、字典布局认不出（列字段表）、
    /// 值里见到了哪些类型、命中了段位类型却读不出数（列该类字段表）。
    #[test]
    fn net_miss_names_where_the_net_cache_read_stopped() {
        // 类表里没有 NetCache
        let mut g = Game::new();
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(
            r.read_net_cache_full().miss.as_deref(),
            Some("NetCache:absent")
        );

        // 字典布局认不出：列出字典类的字段表
        let mut g = Game::new();
        let (nc_inst, _) = g.singleton_class("NetCache", vec![field("m_netCache", 0x20)]);
        let (_, map_vt) = g.plain_class("Map`2", vec![field("m_slots", 0x10)]);
        let map = g.heap.object(map_vt, 0x40);
        g.heap.mem.put_u64(nc_inst + 0x20, map);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let read = r.read_net_cache_full();
        assert!(read.rank.is_none() && read.bg_rating.is_none());
        assert_eq!(
            read.miss.as_deref(),
            Some("m_netCache:Map`2:fields=m_slots")
        );

        // 值里只有别的类型 + 一个字段名对不上的段位对象
        let mut g = Game::new();
        let (_, other_vt) = g.plain_class("NetCacheGamesPlayed", vec![field("GamesStarted", 0x10)]);
        let other = g.heap.object(other_vt, 0x40);
        let (_, medal_vt) = g.plain_class(
            "NetCacheMedalInfo",
            vec![field("<MedalData>k__BackingField", 0x10)],
        );
        let medal = g.heap.object(medal_vt, 0x40);
        net_cache_with_value_slots(&mut g, &[other, medal]);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let read = r.read_net_cache_full();
        assert!(read.rank.is_none());
        assert_eq!(
            read.miss.as_deref(),
            Some(
                "valueSlots:n=2:types=NetCacheGamesPlayed,NetCacheMedalInfo;medal=<MedalData>k__BackingField"
            )
        );
    }

    /// 真机缺陷 #10：点选 / 拖起的手牌在 `m_heldCard`；对局里的 `Card` 卡号挂在 `m_entity` 上。
    #[test]
    fn hover_falls_back_to_the_held_card_through_its_entity() {
        let mut g = Game::new();
        let (_, entity_vt) = g.plain_class("Entity", vec![field("m_cardId", 0x10)]);
        let entity = card_object(&mut g, entity_vt, "CORE_EX1_116");
        let (_, card_vt) = g.plain_class("Card", vec![field("m_entity", 0x18)]);
        let card = g.heap.object(card_vt, 0x40);
        g.heap.mem.put_u64(card + 0x18, entity);
        let (input_inst, _) = g.singleton_class(
            "InputManager",
            vec![field("m_mousedOverCard", 0x20), field("m_heldCard", 0x28)],
        );
        g.heap.mem.put_u64(input_inst + 0x28, card);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let read = r.read_hover_full();
        assert_eq!(read.card.as_deref(), Some("CORE_EX1_116"));
        assert_eq!(read.miss, None);
    }

    /// 真机缺陷 #10 的诊断：没悬停（字段为空）不报；输入类没有任何候选字段、或对象解不出卡号才报。
    #[test]
    fn hover_miss_reports_structural_gaps_only() {
        // 有字段、没悬停：不报
        let mut g = Game::new();
        let _ = g.singleton_class("InputManager", vec![field("m_mousedOverCard", 0x20)]);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(r.read_hover_full().miss, None);

        // 候选字段一个都没有（改名）
        let mut g = Game::new();
        let _ = g.singleton_class("InputManager", vec![field("m_somethingElse", 0x20)]);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(
            r.read_hover_full().miss.as_deref(),
            Some("InputManager:noField")
        );

        // 读到了对象却解不出卡号：记对象类型
        let mut g = Game::new();
        let (_, widget_vt) = g.plain_class("Widget", vec![field("m_count", 0x10)]);
        let widget = g.heap.object(widget_vt, 0x40);
        let (input_inst, _) =
            g.singleton_class("InputManager", vec![field("m_mousedOverCard", 0x20)]);
        g.heap.mem.put_u64(input_inst + 0x20, widget);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        let read = r.read_hover_full();
        assert_eq!(read.card, None);
        assert_eq!(
            read.miss.as_deref(),
            Some("InputManager.m_mousedOverCard:Widget")
        );

        // 类表里没有任何输入类
        let mut g = Game::new();
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(
            r.read_hover_full().miss.as_deref(),
            Some("InputManager:absent")
        );
    }
}
