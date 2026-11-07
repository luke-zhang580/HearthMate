//! Mono 运行时结构读取（unityspy 风格），1:1 对应 HmReader.cs 的 `MonoDomain` / `MonoImage` /
//! `HsData.TryBuildClass` 三段。全部泛型于 `Mem`，因此在 Linux host 上可以用合成内存跑通。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::mem::{Mem, PTR_SIZE};
use crate::offsets::MonoOffsets;

/// 只有这些类需要字段表；其余只扫名字定位，避免启动期对上万类型做字段探针把 Unity 拖死。
pub const FIELDS_WANTED: [&str; 16] = [
    "SceneMgr",
    "NetCache",
    "NetCacheMedalInfo",
    "MedalInfo",
    "NetCacheBaconRatingInfo",
    "GameState",
    "DraftDisplay",
    "DraftManager",
    "ArenaDraftManager",
    // TryReadShop：帧的 bgShop，宿主据此注入战棋商店
    "BaconBoard",
    "MinionShop",
    "TavernMinionBoard",
    "ShopBoard",
    // v1 的 TryReadHover 还会找 InputManager / InputMgr（GameState 已在列）
    "InputManager",
    // 新版 NetCache.Get() 从独立 Blizzard.T5.ServiceLocator 程序集取服务。
    "ServiceManager",
    "AssembleUIManager",
];

pub fn wants_fields(name: &str) -> bool {
    FIELDS_WANTED.contains(&name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldInfo {
    pub name: String,
    pub offset: i64,
    pub is_static: bool,
    /// mono type attrs >> 16，与 v1 保留同一字段（当前只做诊断用）
    pub type_code: u8,
}

#[derive(Debug, Clone, Default)]
pub struct ClassInfo {
    pub address: u64,
    pub name: String,
    pub full_name: String,
    /// VTable 首次扫表时可能尚未初始化，用 RefCell 允许后续就地补齐（v1 TryEnsureVTable 同义）
    pub vtable: RefCell<u64>,
    pub vtable_size: RefCell<i32>,
    pub fields: Vec<FieldInfo>,
}

impl ClassInfo {
    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// 类表 + 按 MonoClass 地址缓存的「按需构建」结果（v1 `HsData._builtClasses`，A-11）。
pub struct Classes {
    pub by_name: HashMap<String, Rc<ClassInfo>>,
    built: RefCell<HashMap<u64, Rc<ClassInfo>>>,
    chain_overflow: bool,
}

const MAX_BUILT_CLASSES: usize = 4096;

impl Classes {
    pub fn new(by_name: HashMap<String, Rc<ClassInfo>>) -> Self {
        Classes {
            by_name,
            built: RefCell::new(HashMap::new()),
            chain_overflow: false,
        }
    }

    pub fn get(&self, name: &str) -> Option<Rc<ClassInfo>> {
        self.by_name.get(name).cloned()
    }

    /// 扫表时跳过过超长或成环的桶链（[`load_classes`] 自己不报，由调用方决定写 stderr 还是记日志）。
    pub fn chain_overflow(&self) -> bool {
        self.chain_overflow
    }

    /// 类表条目数（帧里的 `classCount`）。
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// 类表是否为空。语义上等于「类表扫描一无所获」，
    /// 侧车此时会按 v1 口径降级（少字段、不改 ok/attached）。
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// 按 MonoClass 地址构建字段表（含一层父类字段），只缓存有字段的结果。
    pub fn build<M: Mem>(&self, mem: &M, def: u64, off: &MonoOffsets) -> Option<Rc<ClassInfo>> {
        if def == 0 {
            return None;
        }
        if let Some(ci) = self.built.borrow().get(&def) {
            return Some(ci.clone());
        }
        let ci = Rc::new(build_class(mem, def, off)?);
        if !ci.fields.is_empty() {
            let mut cache = self.built.borrow_mut();
            if cache.len() >= MAX_BUILT_CLASSES {
                cache.clear();
            }
            cache.insert(def, ci.clone());
        }
        Some(ci)
    }

    /// v1 `TryClassOf`：先按对象类型名查白名单类表，再回退到按 MonoClass 地址构建。
    pub fn class_of<M: Mem>(&self, mem: &M, obj: u64, off: &MonoOffsets) -> Option<Rc<ClassInfo>> {
        if let Some(name) = type_name_of_object(mem, obj, off) {
            if let Some(ci) = self.by_name.get(&name) {
                return Some(ci.clone());
            }
        }
        let vtable = mem.read_ptr_nz(obj)?;
        let klass = mem.read_ptr_nz(vtable)?;
        self.build(mem, klass, off)
    }
}

/* ---------------- 根域 / 程序集 ---------------- */

/// 从 `mono_get_root_domain` 的机器码解析根域指针：`48 8B 05 disp32; C3`（rip 相对）。
pub fn root_domain<M: Mem>(mem: &M, root_domain_fn: u64) -> Option<u64> {
    let disp = mem.read_i32(root_domain_fn.wrapping_add(3))? as i64;
    let slot = root_domain_fn.wrapping_add(7).wrapping_add_signed(disp);
    mem.read_ptr_nz(slot)
}

pub struct AssemblyScan {
    pub image: u64,
    pub assembly_count: i32,
    pub found: bool,
}

/// 遍历 domain->domain_assemblies 链找指定程序集的 image。
/// 独立跳数上限 + visited（A-10）：全空节点成环也不会死循环。
pub fn find_assembly_image<M: Mem>(
    mem: &M,
    domain: u64,
    off: &MonoOffsets,
    assembly_name: &str,
) -> Option<AssemblyScan> {
    let list = mem.read_ptr(domain.wrapping_add(off.referenced_assemblies as u64))?;
    let mut visited: HashSet<u64> = HashSet::new();
    let mut hops = 0;
    let mut assembly_count = 0;
    let mut node = list;
    while node != 0 {
        hops += 1;
        if hops > 4096 || !visited.insert(node) {
            break;
        }
        let Some(assembly) = mem.read_ptr(node) else {
            break;
        };
        if assembly != 0 {
            assembly_count += 1;
            if let Some(name_ptr) = mem.read_ptr(assembly.wrapping_add(PTR_SIZE * 2)) {
                if mem.read_ascii(name_ptr).as_deref() == Some(assembly_name) {
                    if let Some(image) =
                        mem.read_ptr_nz(assembly.wrapping_add(off.assembly_image as u64))
                    {
                        return Some(AssemblyScan {
                            image,
                            assembly_count,
                            found: true,
                        });
                    }
                }
            }
        }
        let Some(next) = mem.read_ptr(node.wrapping_add(PTR_SIZE)) else {
            break;
        };
        node = next;
        if assembly_count > 512 {
            break;
        }
    }
    Some(AssemblyScan {
        image: 0,
        assembly_count,
        found: false,
    })
}

/* ---------------- class_cache 扫描 ---------------- */

const MAX_NODES_PER_BUCKET: i32 = 10000;

/// 扫 image->class_cache 哈希表，只收白名单类（含字段表）。
pub fn load_classes<M: Mem>(mem: &M, image: u64, off: &MonoOffsets) -> Classes {
    let mut by_name: HashMap<String, Rc<ClassInfo>> = HashMap::new();
    let cache_base = image.wrapping_add(off.image_class_cache as u64);
    let Some(cache_size) = mem.read_u32(cache_base.wrapping_add(off.hash_table_size as u64)) else {
        return Classes::new(by_name);
    };
    let Some(table) = mem.read_ptr(cache_base.wrapping_add(off.hash_table_table as u64)) else {
        return Classes::new(by_name);
    };
    if cache_size == 0 || cache_size > 100_000 || table == 0 {
        return Classes::new(by_name);
    }

    let mut chain_overflow = false;
    let mut seen: HashSet<u64> = HashSet::new();
    for i in 0..cache_size as u64 {
        let Some(mut def) = mem.read_ptr(table.wrapping_add(i * PTR_SIZE)) else {
            continue;
        };
        seen.clear();
        let mut hops = 0;
        while def != 0 {
            if hops >= MAX_NODES_PER_BUCKET || !seen.insert(def) {
                chain_overflow = true;
                break;
            }
            hops += 1;
            if let Some(ci) = read_class(mem, def, off) {
                let ci = Rc::new(ci);
                // 非白名单类不进字典：空 Fields 会挡住按需 build 出来的完整字段表
                if !ci.name.is_empty() {
                    by_name.entry(ci.name.clone()).or_insert_with(|| ci.clone());
                }
                if !ci.full_name.is_empty() {
                    by_name
                        .entry(ci.full_name.clone())
                        .or_insert_with(|| ci.clone());
                }
            }
            let Some(next) =
                mem.read_ptr(def.wrapping_add(off.type_definition_next_class_cache as u64))
            else {
                break;
            };
            def = next;
        }
    }
    Classes {
        chain_overflow,
        ..Classes::new(by_name)
    }
}

/// 候选 field_count / fields 偏移（不同 Unity/Mono 布局），与 v1 的两处试探数组逐值一致。
fn count_offsets(off: &MonoOffsets) -> [i64; 7] {
    [
        off.type_definition_field_count,
        0xE0,
        0xF0,
        0x100,
        0xD8,
        0xA4,
        0x94,
    ]
}

fn fields_offsets(off: &MonoOffsets) -> [i64; 6] {
    [off.type_definition_fields, 0x98, 0xA0, 0x90, 0x88, 0x60]
}

fn looks_like_field_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '<' || c == '>' || c == '`')
}

/// 字段表探针：先找一组能读出合法首字段名的 (count, fields) 偏移。
fn probe_fields<M: Mem>(mem: &M, def: u64, off: &MonoOffsets) -> Option<(i32, u64)> {
    for c_off in count_offsets(off) {
        let Some(fc) = mem.read_i32(def.wrapping_add(c_off as u64)) else {
            continue;
        };
        if fc <= 0 || fc > 512 {
            continue;
        }
        for f_off in fields_offsets(off) {
            let Some(fp) = mem.read_ptr_nz(def.wrapping_add(f_off as u64)) else {
                continue;
            };
            let Some(name_probe) = mem.read_ptr(fp.wrapping_add(PTR_SIZE)) else {
                continue;
            };
            let Some(probe) = mem.read_ascii(name_probe) else {
                continue;
            };
            if !looks_like_field_name(&probe) {
                continue;
            }
            return Some((fc, fp));
        }
    }
    None
}

fn read_fields<M: Mem>(
    mem: &M,
    first_field: u64,
    field_count: i32,
    off: &MonoOffsets,
) -> Vec<FieldInfo> {
    let mut fields = Vec::new();
    for i in 0..field_count as i64 {
        let mut field_addr = first_field.wrapping_add((i * off.type_definition_field_size) as u64);
        let type_ptr = match mem.read_ptr_nz(field_addr) {
            Some(p) => p,
            None => {
                // 也试 0x10 field size（老布局）
                field_addr = first_field.wrapping_add((i * 0x10) as u64);
                match mem.read_ptr_nz(field_addr) {
                    Some(p) => p,
                    None => break,
                }
            }
        };
        let Some(fname_ptr) = mem.read_ptr(field_addr.wrapping_add(PTR_SIZE)) else {
            break;
        };
        let Some(fname) = mem.read_ascii_nonempty(fname_ptr) else {
            continue;
        };
        let Some(foff) = mem.read_i32(field_addr.wrapping_add(PTR_SIZE * 3)) else {
            continue;
        };
        let Some(attrs) = mem.read_u32(type_ptr.wrapping_add(PTR_SIZE)) else {
            continue;
        };
        fields.push(FieldInfo {
            name: fname,
            offset: foff as i64,
            is_static: attrs & 0x10 == 0x10,
            type_code: (attrs >> 16) as u8,
        });
    }
    fields
}

/// 扫表阶段读类：只对白名单类取字段表与 VTable。
fn read_class<M: Mem>(mem: &M, def: u64, off: &MonoOffsets) -> Option<ClassInfo> {
    let name_ptr = mem.read_ptr(def.wrapping_add(off.type_definition_name as u64))?;
    let ns_ptr = mem.read_ptr(def.wrapping_add(off.type_definition_namespace as u64))?;
    let name = mem.read_ascii_nonempty(name_ptr)?;
    if !wants_fields(&name) {
        return None;
    }
    let ns = mem.read_ascii(ns_ptr).unwrap_or_default();

    let runtime_info = mem
        .read_ptr(def.wrapping_add(off.type_definition_runtime_info as u64))
        .unwrap_or(0);
    let mut vtable = 0u64;
    let mut vtable_size = 0i32;
    if runtime_info != 0 {
        vtable_size = mem
            .read_i32(def.wrapping_add(off.type_definition_vtable_size as u64))
            .unwrap_or(0);
        vtable = domain_vtable(mem, runtime_info, off).unwrap_or(0);
    }

    let (field_count, first_field) = probe_fields(mem, def, off).unwrap_or((0, 0));
    let fields = if field_count > 0 && first_field != 0 {
        read_fields(mem, first_field, field_count, off)
    } else {
        Vec::new()
    };
    let full_name = if ns.is_empty() {
        name.clone()
    } else {
        format!("{ns}.{name}")
    };
    Some(ClassInfo {
        address: def,
        name,
        full_name,
        vtable: RefCell::new(vtable),
        vtable_size: RefCell::new(vtable_size),
        fields,
    })
}

fn domain_vtable<M: Mem>(mem: &M, runtime_info: u64, off: &MonoOffsets) -> Option<u64> {
    for dv in [
        off.type_definition_runtime_info_domain_vtables,
        0x8,
        0x4,
        0x0,
    ] {
        if let Some(vt) = mem.read_ptr_nz(runtime_info.wrapping_add(dv as u64)) {
            return Some(vt);
        }
    }
    None
}

/// 按需构建（嵌套 Actor / EntityDef 等非白名单类）：同一套字段偏移试探 + 合并一层父类字段。
fn build_class<M: Mem>(mem: &M, def: u64, off: &MonoOffsets) -> Option<ClassInfo> {
    let name_ptr = mem.read_ptr(def.wrapping_add(off.type_definition_name as u64))?;
    let name = mem.read_ascii(name_ptr)?;
    let (field_count, first_field) = probe_fields(mem, def, off).unwrap_or((0, 0));
    let mut fields = if field_count > 0 && first_field != 0 {
        read_fields(mem, first_field, field_count, off)
    } else {
        Vec::new()
    };
    if let Some(parent) = mem.read_ptr_nz(def.wrapping_add(off.type_definition_parent as u64)) {
        fields.extend(build_class_shallow(mem, parent, off));
    }
    Some(ClassInfo {
        address: def,
        name,
        fields,
        ..Default::default()
    })
}

/// 父类字段只读一层，且只用表内偏移（v1 TryBuildClassShallow）。
fn build_class_shallow<M: Mem>(mem: &M, def: u64, off: &MonoOffsets) -> Vec<FieldInfo> {
    let field_count = mem
        .read_i32(def.wrapping_add(off.type_definition_field_count as u64))
        .unwrap_or(0);
    if field_count <= 0 || field_count >= 512 {
        return Vec::new();
    }
    let Some(first_field) = mem.read_ptr_nz(def.wrapping_add(off.type_definition_fields as u64))
    else {
        return Vec::new();
    };
    read_fields(mem, first_field, field_count, off)
}

/* ---------------- 实例 / 静态字段读取 ---------------- */

/// 类可能在首次扫表时尚未初始化（VTable=0）；进 DRAFT 后再读一次 runtimeInfo。
pub fn ensure_vtable<M: Mem>(mem: &M, ci: &ClassInfo, off: &MonoOffsets) -> bool {
    if ci.address == 0 {
        return false;
    }
    if *ci.vtable.borrow() != 0 {
        return true;
    }
    let Some(runtime_info) = mem.read_ptr_nz(
        ci.address
            .wrapping_add(off.type_definition_runtime_info as u64),
    ) else {
        return false;
    };
    let vtable_size = mem
        .read_i32(
            ci.address
                .wrapping_add(off.type_definition_vtable_size as u64),
        )
        .unwrap_or(0);
    match domain_vtable(mem, runtime_info, off) {
        Some(vt) => {
            *ci.vtable.borrow_mut() = vt;
            *ci.vtable_size.borrow_mut() = vtable_size;
            true
        }
        None => false,
    }
}

/// 静态字段数据区指针（unityspy：VTable + VTable 偏移 + vtableSize*ptr）。
pub fn static_data<M: Mem>(mem: &M, ci: &ClassInfo, off: &MonoOffsets) -> Option<u64> {
    if *ci.vtable.borrow() == 0 && !ensure_vtable(mem, ci, off) {
        return None;
    }
    let vtable = *ci.vtable.borrow();
    let vtable_size = (*ci.vtable_size.borrow()).max(0) as i64;
    // 兼容不同 Unity 的 MonoVTable.vtable 偏移
    for vt_off in [off.vtable, 0x48, 0x40, 0x28] {
        let addr = vtable.wrapping_add((vt_off + PTR_SIZE as i64 * vtable_size) as u64);
        if let Some(p) = mem.read_ptr_nz(addr) {
            return Some(p);
        }
    }
    None
}

/// 静态指针字段的槽位读取结果。[`read_static_ptr`] 把空指针与读失败都折成 `None`；要分开时
/// （拼装读取：读失败说明不了界面开没开）用 [`read_static_slot`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StaticSlot {
    /// 类里没有这个字段，或它不是静态字段。
    NoStaticField,
    /// runtimeInfo 读到且为 0：类在本域尚未初始化，静态字段不可能被赋过值。
    Uninitialized,
    /// 槽位读到了；0 是空引用。
    Value(u64),
    /// runtimeInfo、域 VTable 表、静态区或槽位任一读失败：对值一无所知。
    Unreadable,
}

/// 读静态指针字段的槽位，区分空指针与读失败（见 [`StaticSlot`]）。
pub(crate) fn read_static_slot<M: Mem>(
    mem: &M,
    ci: &ClassInfo,
    off: &MonoOffsets,
    field: &str,
) -> StaticSlot {
    let Some(f) = ci.field(field).filter(|f| f.is_static) else {
        return StaticSlot::NoStaticField;
    };
    let Some(data) = static_data(mem, ci, off) else {
        if *ci.vtable.borrow() != 0 {
            // VTable 已知却定位不到静态区
            return StaticSlot::Unreadable;
        }
        // `ensure_vtable` 用 read_ptr_nz 读 runtimeInfo，0 与读失败不分；再读一次：只有读到 0 才是
        // 类尚未初始化，读不到、或非零却解析不出域 VTable 表都算读失败
        return match mem.read_ptr(
            ci.address
                .wrapping_add(off.type_definition_runtime_info as u64),
        ) {
            Some(0) => StaticSlot::Uninitialized,
            _ => StaticSlot::Unreadable,
        };
    };
    match mem.read_ptr(data.wrapping_add(f.offset as u64)) {
        Some(p) => StaticSlot::Value(p),
        None => StaticSlot::Unreadable,
    }
}

/// 非零的静态指针字段；空指针与读失败都回 `None`（要区分用 `read_static_slot`）。
pub fn read_static_ptr<M: Mem>(
    mem: &M,
    ci: &ClassInfo,
    off: &MonoOffsets,
    field: &str,
) -> Option<u64> {
    match read_static_slot(mem, ci, off, field) {
        StaticSlot::Value(p) if p != 0 => Some(p),
        _ => None,
    }
}

pub fn read_instance_i32<M: Mem>(mem: &M, obj: u64, ci: &ClassInfo, field: &str) -> Option<i32> {
    let f = ci.field(field)?;
    if f.is_static || obj == 0 {
        return None;
    }
    mem.read_i32(obj.wrapping_add(f.offset as u64))
}

pub fn read_instance_ptr<M: Mem>(mem: &M, obj: u64, ci: &ClassInfo, field: &str) -> Option<u64> {
    let f = ci.field(field)?;
    if f.is_static || obj == 0 {
        return None;
    }
    mem.read_ptr(obj.wrapping_add(f.offset as u64))
}

pub fn read_instance_ptr_nz<M: Mem>(mem: &M, obj: u64, ci: &ClassInfo, field: &str) -> Option<u64> {
    match read_instance_ptr(mem, obj, ci, field) {
        Some(p) if p != 0 => Some(p),
        _ => None,
    }
}

/// MonoString：obj+0x10 = 长度（字符数），obj+0x14 起为 UTF-16LE。长度上限同 v1（128）。
pub fn read_mono_string<M: Mem>(mem: &M, obj: u64) -> Option<String> {
    if obj == 0 {
        return None;
    }
    let len = mem.read_i32(obj.wrapping_add(0x10))?;
    if len <= 0 || len > 128 {
        return None;
    }
    let bytes = mem.read_bytes(obj.wrapping_add(0x14), len as usize * 2)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    // 与 v1 的 Encoding.Unicode.GetString 同口径：畸形代理对替换成 U+FFFD，而不是整串判失败
    let s = String::from_utf16_lossy(&units);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn type_name_of_object<M: Mem>(mem: &M, obj: u64, off: &MonoOffsets) -> Option<String> {
    if obj == 0 {
        return None;
    }
    let vtable = mem.read_ptr_nz(obj)?;
    let klass = mem.read_ptr_nz(vtable)?;
    let name_ptr = mem.read_ptr(klass.wrapping_add(off.type_definition_name as u64))?;
    mem.read_ascii(name_ptr)
}

/// 单例字段名兼容；再回退到名称含 instance 的静态引用字段（v1 TryReadSingleton）。
pub fn read_singleton<M: Mem>(mem: &M, ci: &ClassInfo, off: &MonoOffsets) -> Option<u64> {
    for fname in [
        "s_instance",
        "sInstance",
        "<s_instance>k__BackingField",
        "m_instance",
    ] {
        if let Some(inst) = read_static_ptr(mem, ci, off, fname) {
            return Some(inst);
        }
    }
    for f in &ci.fields {
        if !f.is_static || !f.name.to_ascii_lowercase().contains("instance") {
            continue;
        }
        if let Some(inst) = read_static_ptr(mem, ci, off, &f.name) {
            return Some(inst);
        }
    }
    None
}

/* ---------------- List`1 / 数组 ---------------- */

pub struct ListContents {
    /// 元素区首地址（MonoArray 数据区）
    pub items: u64,
    pub size: i32,
}

/// 读 `List<T>` 的 (_items, _size)。先按字段表解析，失败再用硬编码 Mono x64 布局回退。
pub fn list_contents<M: Mem>(
    mem: &M,
    classes: &Classes,
    list_obj: u64,
    off: &MonoOffsets,
    min_size: i32,
    max_size: i32,
) -> Option<ListContents> {
    if list_obj == 0 {
        return None;
    }
    // 1) 常规：按 List`1 字段名解析（非泛型膨胀类时常有效）
    if let Some(vtable) = mem.read_ptr_nz(list_obj) {
        if let Some(klass) = mem.read_ptr_nz(vtable) {
            if let Some(list_ci) = classes.build(mem, klass, off) {
                if let Some(c) =
                    list_contents_from_class(mem, list_obj, &list_ci, min_size, max_size)
                {
                    return Some(c);
                }
            }
            // 泛型实例：字段在 generic_class -> container_class 上
            if let Some(def_ci) = resolve_generic_definition(mem, classes, klass, off) {
                if let Some(c) =
                    list_contents_from_class(mem, list_obj, &def_ci, min_size, max_size)
                {
                    return Some(c);
                }
            }
        }
    }

    // 2) 硬编码 Mono x64 List`1 布局回退：obj+0x10=_items, +0x18=_size
    //    （Firestone/HearthMirror 同布局；泛型 MonoClass 字段表经常扫不到）
    for (items_off, size_off) in [(0x10u64, 0x18u64), (0x08, 0x10), (0x18, 0x20)] {
        let Some(sz) = mem.read_i32(list_obj.wrapping_add(size_off)) else {
            continue;
        };
        if sz < min_size || sz > max_size {
            continue;
        }
        let Some(arr) = mem.read_ptr_nz(list_obj.wrapping_add(items_off)) else {
            continue;
        };
        let Some(count) = mem.read_i32(arr.wrapping_add(PTR_SIZE * 3)) else {
            continue;
        };
        if count < sz {
            continue;
        }
        return Some(ListContents {
            items: arr.wrapping_add(PTR_SIZE * 4),
            size: sz,
        });
    }
    None
}

fn list_contents_from_class<M: Mem>(
    mem: &M,
    list_obj: u64,
    list_ci: &ClassInfo,
    min_size: i32,
    max_size: i32,
) -> Option<ListContents> {
    let mut size = None;
    for size_name in ["_size", "m_size", "size"] {
        if let Some(n) = read_instance_i32(mem, list_obj, list_ci, size_name) {
            if n >= min_size && n <= max_size {
                size = Some(n);
                break;
            }
        }
    }
    let size = size?;
    for items_name in ["_items", "m_items", "items"] {
        let Some(arr) = read_instance_ptr_nz(mem, list_obj, list_ci, items_name) else {
            continue;
        };
        let Some(count) = mem.read_i32(arr.wrapping_add(PTR_SIZE * 3)) else {
            continue;
        };
        if count < size {
            continue;
        }
        return Some(ListContents {
            items: arr.wrapping_add(PTR_SIZE * 4),
            size,
        });
    }
    None
}

/// Mono 泛型实例：klass->generic_class->container_class 上才有真正的字段表。
fn resolve_generic_definition<M: Mem>(
    mem: &M,
    classes: &Classes,
    klass: u64,
    off: &MonoOffsets,
) -> Option<Rc<ClassInfo>> {
    generic_definition_where(mem, classes, klass, off, |ci| {
        let has_size = ci
            .fields
            .iter()
            .any(|f| f.name == "_size" || f.name == "m_size");
        let has_items = ci
            .fields
            .iter()
            .any(|f| f.name == "_items" || f.name == "m_items");
        has_size && has_items
    })
}

/// 同上，按调用方给的字段谓词认泛型定义（`List` 认 `_size`/`_items`，字典认 `_entries`/`valueSlots`，真机缺陷 #14）。
pub fn generic_definition_where<M: Mem>(
    mem: &M,
    classes: &Classes,
    klass: u64,
    off: &MonoOffsets,
    accept: impl Fn(&ClassInfo) -> bool,
) -> Option<Rc<ClassInfo>> {
    for g_off in [0xF0u64, 0xE8, 0x100, 0xD8] {
        let Some(generic_class) = mem.read_ptr_nz(klass.wrapping_add(g_off)) else {
            continue;
        };
        for c_off in [0x0u64, 0x8] {
            let Some(container) = mem.read_ptr_nz(generic_class.wrapping_add(c_off)) else {
                continue;
            };
            if container == klass {
                continue;
            }
            let Some(ci) = classes.build(mem, container, off) else {
                continue;
            };
            if accept(&ci) {
                return Some(ci);
            }
        }
    }
    None
}

/// `List<int>` / `List<enum>`：元素 4 字节；偶尔装箱成对象再读首字段（v1 TryReadIntList）。
pub fn read_int_list<M: Mem>(
    mem: &M,
    classes: &Classes,
    list_obj: u64,
    off: &MonoOffsets,
    min_size: i32,
    max_size: i32,
) -> Option<Vec<i32>> {
    let c = list_contents(mem, classes, list_obj, off, min_size, max_size)?;
    let mut acc = Vec::with_capacity(c.size as usize);
    for i in 0..c.size as u64 {
        if let Some(n) = mem.read_i32(c.items.wrapping_add(i * 4)) {
            if n > 0 && n < 256 {
                acc.push(n);
                continue;
            }
        }
        let Some(boxed) = mem.read_ptr_nz(c.items.wrapping_add(i * PTR_SIZE)) else {
            continue;
        };
        if let Some(n) = mem.read_i32(boxed.wrapping_add(PTR_SIZE * 2)) {
            if n > 0 && n < 256 {
                acc.push(n);
            }
        }
    }
    if (acc.len() as i32) < min_size {
        return None;
    }
    Some(acc)
}

#[cfg(test)]
impl Classes {
    pub fn empty() -> Self {
        Classes::new(HashMap::new())
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixture {
    //! 合成 Mono 对象图，供 host 上的 mono / hs 用例使用。
    use super::*;
    use crate::mem::FakeMem;

    pub const OFF: MonoOffsets = MonoOffsets {
        assembly_image: 0x60,
        referenced_assemblies: 0xa0,
        image_class_cache: 0x4d0,
        hash_table_size: 0x18,
        hash_table_table: 0x20,
        type_definition_field_size: 0x20,
        type_definition_parent: 0x30,
        type_definition_name: 0x48,
        type_definition_namespace: 0x50,
        type_definition_vtable_size: 0x5c,
        type_definition_fields: 0x98,
        type_definition_runtime_info: 0xd0,
        type_definition_field_count: 0x100,
        type_definition_next_class_cache: 0x108,
        type_definition_runtime_info_domain_vtables: 0x8,
        vtable: 0x48,
    };

    pub struct Heap {
        pub mem: FakeMem,
        next: u64,
    }

    pub struct FieldSpec {
        pub name: &'static str,
        pub offset: i64,
        pub is_static: bool,
    }

    /// Replaces a byte range on repeated reads of one address. Callers supply
    /// the mutation and keep scene-specific consistency assertions themselves.
    pub struct Changing<'a> {
        pub mem: &'a FakeMem,
        pub address: u64,
        pub offset: usize,
        pub replacement: Vec<u8>,
        pub seen: std::cell::Cell<bool>,
    }

    impl<'a> Changing<'a> {
        pub fn new(mem: &'a FakeMem, address: u64, offset: usize, replacement: &[u8]) -> Self {
            Self {
                mem,
                address,
                offset,
                replacement: replacement.to_vec(),
                seen: Default::default(),
            }
        }
    }

    impl Mem for Changing<'_> {
        fn read_into(&self, at: u64, bytes: &mut [u8]) -> bool {
            let ok = self.mem.read_into(at, bytes);
            if ok && at == self.address && self.seen.replace(true) {
                let Some(out) = bytes.get_mut(self.offset..self.offset + self.replacement.len())
                else {
                    return false;
                };
                out.copy_from_slice(&self.replacement);
            }
            ok
        }
    }

    /// 命中 `address` 的读取一律失败，其余照走底下的 `FakeMem`。`FakeMem` 写过的区间只能读回、
    /// 不能撤销，「槽位读不到」的用例靠它构造。
    pub struct Unreadable<'a> {
        pub mem: &'a FakeMem,
        pub address: u64,
    }

    impl Mem for Unreadable<'_> {
        fn read_into(&self, at: u64, bytes: &mut [u8]) -> bool {
            let hit = self.address >= at && self.address - at < bytes.len() as u64;
            !hit && self.mem.read_into(at, bytes)
        }
    }

    impl Default for Heap {
        fn default() -> Self {
            Heap::new()
        }
    }

    /// 构造有名称/类型的字段布局；后缀 * 为静态字段，? 为布尔字段。
    pub fn node(h: &mut Heap, row: &'static str, values: &[u64]) -> u64 {
        let bool_fields: Vec<_> = row
            .split_whitespace()
            .skip(1)
            .map(|f| f.ends_with('?'))
            .collect();
        let mut row = row.split_whitespace();
        let name = row.next().expect("fixture class name");
        let fields: Vec<_> = row
            .enumerate()
            .map(|(i, f)| FieldSpec {
                name: f.trim_end_matches(['*', '?']),
                offset: 16 + i as i64 * 8,
                is_static: f.ends_with('*'),
            })
            .collect();
        let (class, vt, statics) = h.class(name, &fields);
        let table = h
            .mem
            .read_ptr(class + OFF.type_definition_fields as u64)
            .expect("fixture field table");
        for (i, _) in fields.iter().enumerate() {
            if bool_fields[i] {
                let ty = h
                    .mem
                    .read_ptr(table + i as u64 * 32)
                    .expect("fixture field type");
                h.mem.put_i32(ty + 8, 0x20006);
            }
        }
        let obj = h.object(vt, 128);
        h.mem.put_u64(statics + 16, obj);
        for (f, v) in fields.iter().zip(values) {
            h.mem.put_u64(obj + f.offset as u64, *v);
        }
        obj
    }

    impl Heap {
        pub fn classes(&self, objects: &[(&str, u64)]) -> super::Classes {
            let mut classes = super::Classes::new(Default::default());
            for &(name, object) in objects {
                let class = classes
                    .class_of(&self.mem, object, &OFF)
                    .expect("fixture class");
                classes.by_name.insert(name.into(), class);
            }
            classes
        }

        pub fn new() -> Self {
            Heap {
                mem: FakeMem::new(),
                next: 0x10_0000,
            }
        }

        /// 分配一块清零内存并返回地址（16 字节对齐，够宽以便随后打补丁）。
        pub fn alloc(&mut self, size: usize) -> u64 {
            let addr = self.next;
            self.next += ((size as u64 + 0xff) / 0x10) * 0x10 + 0x100;
            self.mem.put(addr, &vec![0u8; size.max(0x40)]);
            addr
        }

        /// Mono Dictionary<int, int>；返回 (字典, entries 数组) 供调用方修改原始内存。
        pub fn int_dictionary(&mut self, entries: &[(i32, i32)]) -> (u64, u64) {
            let arr = self.alloc(32 + entries.len() * 16);
            self.mem.put_i32(arr + 24, entries.len() as i32);
            self.mem.put(
                arr + 32,
                &entries
                    .iter()
                    .flat_map(|&(key, value)| [0, 0, key, value])
                    .flat_map(i32::to_le_bytes)
                    .collect::<Vec<_>>(),
            );
            let dict = node(
                self,
                "Dictionary _count _freeCount _version _entries",
                &[entries.len() as u64, 0, 0, arr],
            );
            (dict, arr)
        }

        pub fn cstr(&mut self, s: &str) -> u64 {
            let addr = self.alloc(s.len() + 1);
            self.mem.put_cstr(addr, s);
            addr
        }

        /// MonoString：len @ +0x10，UTF-16 @ +0x14。
        pub fn mono_string(&mut self, s: &str) -> u64 {
            let units: Vec<u16> = s.encode_utf16().collect();
            let addr = self.alloc(0x14 + units.len() * 2 + 8);
            self.mem.put_i32(addr + 0x10, units.len() as i32);
            let mut bytes = Vec::with_capacity(units.len() * 2);
            for u in units {
                bytes.extend_from_slice(&u.to_le_bytes());
            }
            self.mem.put(addr + 0x14, &bytes);
            addr
        }

        /// 造一个 MonoClass（含字段表、可选静态数据区），返回 (klass, vtable, static_data)。
        pub fn class(&mut self, name: &str, fields: &[FieldSpec]) -> (u64, u64, u64) {
            let klass = self.alloc(0x200);
            let name_ptr = self.cstr(name);
            let ns_ptr = self.cstr("");
            self.mem
                .put_u64(klass + OFF.type_definition_name as u64, name_ptr);
            self.mem
                .put_u64(klass + OFF.type_definition_namespace as u64, ns_ptr);
            self.mem.put_i32(
                klass + OFF.type_definition_field_count as u64,
                fields.len() as i32,
            );

            let field_table = self.alloc(fields.len().max(1) * 0x20 + 0x20);
            self.mem
                .put_u64(klass + OFF.type_definition_fields as u64, field_table);
            for (i, f) in fields.iter().enumerate() {
                let entry = field_table + (i as u64) * 0x20;
                // MonoClassField: [0] type, [8] name, [0x18] offset
                let type_ptr = self.alloc(0x20);
                let attrs: u32 = if f.is_static { 0x10 } else { 0x06 };
                self.mem.put(type_ptr + PTR_SIZE, &attrs.to_le_bytes());
                let fname = self.cstr(f.name);
                self.mem.put_u64(entry, type_ptr);
                self.mem.put_u64(entry + PTR_SIZE, fname);
                self.mem.put_i32(entry + PTR_SIZE * 3, f.offset as i32);
            }

            // runtime_info -> domain_vtables -> vtable；静态数据区挂在 vtable + VTable + vtsize*8
            let runtime_info = self.alloc(0x40);
            let vtable = self.alloc(0x200);
            let static_data = self.alloc(0x200);
            self.mem.put_u64(
                klass + OFF.type_definition_runtime_info as u64,
                runtime_info,
            );
            self.mem
                .put_i32(klass + OFF.type_definition_vtable_size as u64, 0);
            self.mem.put_u64(
                runtime_info + OFF.type_definition_runtime_info_domain_vtables as u64,
                vtable,
            );
            self.mem.put_u64(vtable + OFF.vtable as u64, static_data);
            // vtable[0] = klass，供 type_name_of_object / class_of 反查
            self.mem.put_u64(vtable, klass);
            (klass, vtable, static_data)
        }

        /// 造一个对象（首字段为 vtable 指针）。
        pub fn object(&mut self, vtable: u64, size: usize) -> u64 {
            let obj = self.alloc(size.max(0x40));
            self.mem.put_u64(obj, vtable);
            obj
        }

        /// 造 List<T>：硬编码布局 obj+0x10=_items、+0x18=_size；数组 count @ arr+0x18、数据 @ arr+0x20。
        pub fn list(&mut self, items: &[u64]) -> u64 {
            let arr = self.alloc(0x20 + items.len() * 8 + 0x10);
            self.mem.put_i32(arr + PTR_SIZE * 3, items.len() as i32);
            for (i, v) in items.iter().enumerate() {
                self.mem.put_u64(arr + PTR_SIZE * 4 + (i as u64) * 8, *v);
            }
            let list = self.alloc(0x40);
            self.mem.put_u64(list + 0x10, arr);
            self.mem.put_i32(list + 0x18, items.len() as i32);
            list
        }

        /// 造 List<int>：元素按 4 字节写。
        pub fn int_list(&mut self, values: &[i32]) -> u64 {
            let arr = self.alloc(0x20 + values.len() * 4 + 0x10);
            self.mem.put_i32(arr + PTR_SIZE * 3, values.len() as i32);
            for (i, v) in values.iter().enumerate() {
                self.mem.put_i32(arr + PTR_SIZE * 4 + (i as u64) * 4, *v);
            }
            let list = self.alloc(0x40);
            self.mem.put_u64(list + 0x10, arr);
            self.mem.put_i32(list + 0x18, values.len() as i32);
            list
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{FieldSpec, Heap, Unreadable, OFF};
    use super::*;
    use crate::mem::FakeMem;

    #[test]
    fn root_domain_decodes_rip_relative_mov() {
        // 48 8B 05 <disp32> C3：有效地址 = fn + 7 + disp
        let mut mem = FakeMem::new();
        let fn_addr = 0x1_0000_0000u64;
        let mut code = vec![0x48, 0x8b, 0x05];
        let disp: i32 = 0x2000;
        code.extend_from_slice(&disp.to_le_bytes());
        code.push(0xc3);
        mem.put(fn_addr, &code);
        let slot = fn_addr + 7 + disp as u64;
        mem.put_u64(slot, 0xdead_0000);
        assert_eq!(root_domain(&mem, fn_addr), Some(0xdead_0000));

        // 负 disp（数据在代码前面）同样要算对
        let mut mem2 = FakeMem::new();
        let mut code2 = vec![0x48, 0x8b, 0x05];
        let neg: i32 = -0x1000;
        code2.extend_from_slice(&neg.to_le_bytes());
        code2.push(0xc3);
        mem2.put(fn_addr, &code2);
        mem2.put_u64(fn_addr + 7 - 0x1000, 0xbeef);
        assert_eq!(root_domain(&mem2, fn_addr), Some(0xbeef));

        // 槽位为空 / 读不到都必须失败而不是返回 0
        let mut mem3 = FakeMem::new();
        mem3.put(fn_addr, &code);
        mem3.put_u64(slot, 0);
        assert_eq!(root_domain(&mem3, fn_addr), None);
        assert_eq!(root_domain(&FakeMem::new(), fn_addr), None);
    }

    /// IR-D-26：目标进程里读出的指针值做地址运算必须回绕（`wrapping_add`）。字段值为 -1
    /// （`u64::MAX`，或两个相邻 i32 的 -1）时，裸 `+` 在 dev / test 档溢出 panic，监督器随即
    /// 重建 reader、重新附着扫类表，反复发生；修后读失败即返回 `None`。
    #[test]
    fn garbage_pointers_at_the_top_of_the_address_space_do_not_panic() {
        let mem = FakeMem::new();
        let classes = Classes::empty();
        for p in [u64::MAX, u64::MAX - 8, u64::MAX - 0x13] {
            assert_eq!(read_mono_string(&mem, p), None, "{p:#x}");
            assert!(
                list_contents(&mem, &classes, p, &OFF, 1, 7).is_none(),
                "{p:#x}"
            );
            assert_eq!(read_int_list(&mem, &classes, p, &OFF, 1, 7), None, "{p:#x}");
        }
        assert_eq!(root_domain(&mem, u64::MAX - 2), None);
        // List 对象本身正常、`_items` 指向地址空间顶端（数组头 + 3 个指针即溢出）
        let mut h = Heap::new();
        let list = h.alloc(0x40);
        h.mem.put_u64(list + 0x10, u64::MAX - 8);
        h.mem.put_i32(list + 0x18, 3);
        assert!(list_contents(&h.mem, &classes, list, &OFF, 1, 7).is_none());
        assert_eq!(read_int_list(&h.mem, &classes, list, &OFF, 1, 7), None);
    }

    #[test]
    fn mono_string_round_trip() {
        let mut h = Heap::new();
        let s = h.mono_string("CS2_029");
        assert_eq!(read_mono_string(&h.mem, s).as_deref(), Some("CS2_029"));
        let cn = h.mono_string("炉石传说");
        assert_eq!(read_mono_string(&h.mem, cn).as_deref(), Some("炉石传说"));
        assert_eq!(read_mono_string(&h.mem, 0), None);
        // 长度越界（>128）判失败，避免把野指针当字符串读出几 KB
        let bogus = h.alloc(0x40);
        h.mem.put_i32(bogus + 0x10, 9999);
        assert_eq!(read_mono_string(&h.mem, bogus), None);
    }

    #[test]
    fn class_fields_statics_and_instances() {
        let mut h = Heap::new();
        let (klass, vtable, static_data) = h.class(
            "SceneMgr",
            &[
                FieldSpec {
                    name: "s_instance",
                    offset: 0x0,
                    is_static: true,
                },
                FieldSpec {
                    name: "m_mode",
                    offset: 0x20,
                    is_static: false,
                },
                FieldSpec {
                    name: "m_instance",
                    offset: 0x28,
                    is_static: false,
                },
            ],
        );
        let inst = h.object(vtable, 0x40);
        h.mem.put_u64(static_data, inst);
        h.mem.put_i32(inst + 0x20, 10);

        let classes = Classes::empty();
        let ci = classes.build(&h.mem, klass, &OFF).expect("build class");
        assert_eq!(ci.name, "SceneMgr");
        assert_eq!(ci.fields.len(), 3);
        assert!(ci.field("s_instance").expect("static field").is_static);
        assert!(!ci.field("m_mode").expect("instance field").is_static);
        // build 的类没有 vtable（v1 同），静态读取要走扫表得到的 ClassInfo
        let scanned = read_class(&h.mem, klass, &OFF).expect("scan class");
        assert_eq!(read_singleton(&h.mem, &scanned, &OFF), Some(inst));
        // 实例字段的 offset 恰好落在静态区的非零槽位，也不能冒充单例。
        h.mem.put_u64(static_data + 0x28, inst);
        assert_eq!(read_static_ptr(&h.mem, &scanned, &OFF, "m_instance"), None);
        h.mem.put_u64(static_data, 0);
        assert_eq!(read_singleton(&h.mem, &scanned, &OFF), None);
        assert_eq!(
            read_instance_i32(&h.mem, inst, &scanned, "m_mode"),
            Some(10)
        );
        assert_eq!(read_instance_i32(&h.mem, inst, &scanned, "nope"), None);
        // 静态字段不能当实例字段读（v1 明确拒绝）
        assert_eq!(
            read_instance_ptr(&h.mem, inst, &scanned, "s_instance"),
            None
        );
        assert_eq!(
            type_name_of_object(&h.mem, inst, &OFF).as_deref(),
            Some("SceneMgr")
        );
        assert_eq!(
            classes.class_of(&h.mem, inst, &OFF).map(|c| c.name.clone()),
            Some("SceneMgr".into())
        );
    }

    /// 静态指针槽位：空指针、读失败、类未初始化、非静态字段四种结果分开报；`read_static_ptr`
    /// 仍把非零以外的一律折成 `None`（B3-3：拼装读取不能把读失败当成界面已关）。
    #[test]
    fn static_slot_tells_a_null_pointer_from_a_failed_read() {
        let mut h = Heap::new();
        let (klass, vtable, static_data) = h.class(
            "AssembleUIManager",
            &[
                FieldSpec {
                    name: "m_instance",
                    offset: 0x10,
                    is_static: true,
                },
                FieldSpec {
                    name: "m_mode",
                    offset: 0x20,
                    is_static: false,
                },
            ],
        );
        let inst = h.object(vtable, 0x40);
        let slot = static_data + 0x10;
        h.mem.put_u64(slot, inst);
        let scanned = read_class(&h.mem, klass, &OFF).expect("scan class");
        let read = |mem: &FakeMem, field: &str| read_static_slot(mem, &scanned, &OFF, field);
        assert_eq!(read(&h.mem, "m_instance"), StaticSlot::Value(inst));
        assert_eq!(read(&h.mem, "m_mode"), StaticSlot::NoStaticField);
        assert_eq!(read(&h.mem, "nope"), StaticSlot::NoStaticField);
        assert_eq!(
            read_static_ptr(&h.mem, &scanned, &OFF, "m_instance"),
            Some(inst)
        );

        h.mem.put_u64(slot, 0);
        assert_eq!(read(&h.mem, "m_instance"), StaticSlot::Value(0));
        assert_eq!(read_static_ptr(&h.mem, &scanned, &OFF, "m_instance"), None);

        // 槽位本身读不到，或 VTable 已知却定位不到静态区：都是读失败，不是空指针
        let no_slot = Unreadable {
            mem: &h.mem,
            address: slot,
        };
        assert_eq!(
            read_static_slot(&no_slot, &scanned, &OFF, "m_instance"),
            StaticSlot::Unreadable
        );
        assert_eq!(
            read_static_ptr(&no_slot, &scanned, &OFF, "m_instance"),
            None
        );
        let no_statics = Unreadable {
            mem: &h.mem,
            address: vtable + OFF.vtable as u64,
        };
        assert_eq!(
            read_static_slot(&no_statics, &scanned, &OFF, "m_instance"),
            StaticSlot::Unreadable
        );

        // runtimeInfo 读到且为 0 = 类在本域尚未初始化：没有静态区，也没有值
        let runtime_info_slot = klass + OFF.type_definition_runtime_info as u64;
        h.mem.put_u64(runtime_info_slot, 0);
        let fresh = read_class(&h.mem, klass, &OFF).expect("scan class");
        assert_eq!(*fresh.vtable.borrow(), 0);
        assert_eq!(
            read_static_slot(&h.mem, &fresh, &OFF, "m_instance"),
            StaticSlot::Uninitialized
        );
        assert_eq!(read_static_ptr(&h.mem, &fresh, &OFF, "m_instance"), None);

        // VTable 还没有、runtimeInfo 槽位又读不到：`ensure_vtable` 的 read_ptr_nz 分不出 0 与读失败，
        // 这里不能当成未初始化
        let no_runtime_info = Unreadable {
            mem: &h.mem,
            address: runtime_info_slot,
        };
        assert_eq!(
            read_static_slot(&no_runtime_info, &fresh, &OFF, "m_instance"),
            StaticSlot::Unreadable
        );
        // runtimeInfo 非零却解析不出域 VTable 表：同样是读失败
        let dangling = h.alloc(0x40);
        h.mem.put_u64(runtime_info_slot, dangling);
        assert_eq!(*fresh.vtable.borrow(), 0);
        assert_eq!(
            read_static_slot(&h.mem, &fresh, &OFF, "m_instance"),
            StaticSlot::Unreadable
        );
    }

    #[test]
    fn load_classes_walks_buckets_and_survives_cycles() {
        let mut h = Heap::new();
        let (scene_klass, ..) = h.class(
            "SceneMgr",
            &[FieldSpec {
                name: "m_mode",
                offset: 0x20,
                is_static: false,
            }],
        );
        let (net_klass, ..) = h.class(
            "NetCache",
            &[FieldSpec {
                name: "s_instance",
                offset: 0x0,
                is_static: true,
            }],
        );
        let (other_klass, ..) = h.class(
            "SomeRandomClass",
            &[FieldSpec {
                name: "x",
                offset: 0x8,
                is_static: false,
            }],
        );
        // bucket0: SceneMgr -> NetCache
        h.mem.put_u64(
            scene_klass + OFF.type_definition_next_class_cache as u64,
            net_klass,
        );

        let table = h.alloc(0x40);
        h.mem.put_u64(table, scene_klass);
        h.mem.put_u64(table + 8, other_klass);
        let image = h.alloc(0x600);
        h.mem.put_i32(
            image + (OFF.image_class_cache + OFF.hash_table_size) as u64,
            2,
        );
        h.mem.put_u64(
            image + (OFF.image_class_cache + OFF.hash_table_table) as u64,
            table,
        );
        assert!(
            !load_classes(&h.mem, image, &OFF).chain_overflow(),
            "链正常走到头不算溢出"
        );

        // NetCache 再指回自己：自环必须中断而不是死循环
        h.mem.put_u64(
            net_klass + OFF.type_definition_next_class_cache as u64,
            net_klass,
        );
        let classes = load_classes(&h.mem, image, &OFF);
        assert!(classes.get("SceneMgr").is_some());
        assert!(classes.get("NetCache").is_some());
        // 非白名单类不进表（v1 WantFields 过滤）
        assert!(classes.get("SomeRandomClass").is_none());
        assert_eq!(classes.len(), 2);
        assert!(classes.chain_overflow(), "跳过了桶要让调用方知道");
    }

    #[test]
    fn load_classes_rejects_absurd_cache_sizes() {
        let mut h = Heap::new();
        let image = h.alloc(0x600);
        h.mem.put_i32(
            image + (OFF.image_class_cache + OFF.hash_table_size) as u64,
            0,
        );
        assert!(load_classes(&h.mem, image, &OFF).is_empty());
        h.mem.put_i32(
            image + (OFF.image_class_cache + OFF.hash_table_size) as u64,
            200_000,
        );
        assert!(load_classes(&h.mem, image, &OFF).is_empty());
    }

    #[test]
    fn list_contents_uses_hardcoded_layout_fallback() {
        let mut h = Heap::new();
        let a = h.mono_string("CS2_029");
        let b = h.mono_string("EX1_116");
        let list = h.list(&[a, b]);
        let classes = Classes::empty();
        let c = list_contents(&h.mem, &classes, list, &OFF, 1, 16).expect("list");
        assert_eq!(c.size, 2);
        assert_eq!(h.mem.read_ptr(c.items), Some(a));
        assert_eq!(h.mem.read_ptr(c.items + 8), Some(b));
        // 尺寸不在 [min,max] 内直接判失败（v1 同），避免把随机指针当列表
        assert!(list_contents(&h.mem, &classes, list, &OFF, 3, 16).is_none());
        assert!(list_contents(&h.mem, &classes, 0, &OFF, 0, 16).is_none());
    }

    #[test]
    fn read_int_list_filters_out_of_range_values() {
        let mut h = Heap::new();
        let list = h.int_list(&[20, 14, 999, 15]);
        let classes = Classes::empty();
        let got = read_int_list(&h.mem, &classes, list, &OFF, 2, 8).expect("races");
        assert_eq!(got, vec![20, 14, 15]);
    }

    #[test]
    fn find_assembly_image_walks_the_chain() {
        let mut h = Heap::new();
        let domain = h.alloc(0x200);
        let other_name = h.cstr("UnityEngine");
        let wanted_name = h.cstr("Assembly-CSharp");
        let image = h.alloc(0x600);
        let asm_other = h.alloc(0x100);
        h.mem.put_u64(asm_other + PTR_SIZE * 2, other_name);
        let asm_wanted = h.alloc(0x100);
        h.mem.put_u64(asm_wanted + PTR_SIZE * 2, wanted_name);
        h.mem.put_u64(asm_wanted + OFF.assembly_image as u64, image);
        let node2 = h.alloc(0x20);
        h.mem.put_u64(node2, asm_wanted);
        let node1 = h.alloc(0x20);
        h.mem.put_u64(node1, asm_other);
        h.mem.put_u64(node1 + PTR_SIZE, node2);
        h.mem
            .put_u64(domain + OFF.referenced_assemblies as u64, node1);

        let scan = find_assembly_image(&h.mem, domain, &OFF, "Assembly-CSharp").expect("scan");
        assert!(scan.found);
        assert_eq!(scan.image, image);
        assert_eq!(scan.assembly_count, 2);

        let miss = find_assembly_image(&h.mem, domain, &OFF, "Nope").expect("scan");
        assert!(!miss.found);
        assert_eq!(miss.assembly_count, 2);
    }

    #[test]
    fn find_assembly_image_breaks_on_cycles() {
        let mut h = Heap::new();
        let domain = h.alloc(0x200);
        let name = h.cstr("UnityEngine");
        let asm = h.alloc(0x100);
        h.mem.put_u64(asm + PTR_SIZE * 2, name);
        let node = h.alloc(0x20);
        h.mem.put_u64(node, asm);
        h.mem.put_u64(node + PTR_SIZE, node); // 自环
        h.mem
            .put_u64(domain + OFF.referenced_assemblies as u64, node);
        let scan = find_assembly_image(&h.mem, domain, &OFF, "Assembly-CSharp").expect("scan");
        assert!(!scan.found);
        assert_eq!(scan.assembly_count, 1);
    }
}
