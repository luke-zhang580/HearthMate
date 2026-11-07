//! 金标对拍用的内存卡库（**仅测试**）。
//!
//! 正式实现是 `hm_data::cards`；这里只把 `archive/electron-ts:src/main/cards.ts` 里
//! 被 tracker / 战棋用到的那一面照搬，好让 `vm.json` 能在没有 hm-data 的情况下重放。
//!
//! 已**统一成这一份**：原战棋包的 `cards.rs`（`GoldenCardsDb`，只实现
//! 战棋三项、构筑面留空）与本文件功能重叠，已删除；`tests/tracker_vm.rs`、
//! 生产 Tracker 的金标重放使用 [`FixtureCardsDb`]。
//!
//! 两种来源，对应 `fixtures/golden/power/<case>/meta.json` 的 `cardsDb`：
//!
//! | `meta.cardsDb` | 来源 | 构造 |
//! | --- | --- | --- |
//! | `"fake"` | 同目录 `cards.json`（**可重放的种子操作序列**） | [`FixtureCardsDb::from_seed_file`] |
//! | `"snapshot"` | 固定历史 `fixtures/golden/cards/cards-snapshot-255026.json.gz` | [`FixtureCardsDb::from_snapshot`] |
//!
//! 种子操作只有两种（导出器录的就是这两个注入点）：
//! `loadFromArray(cards[])` 与 `loadFirestonePack({ related, groups, … })`。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use hm_core::card_id::{card_id_lookup_keys, strip_set_prefix};
use hm_core::cards_db::{
    BgCard, BgMinionPool, CardData, CardPoolFormat, CardsDb, MechanicFacts, RelatedGroups, RuneCost,
};
use hm_core::collate::compare_card_name;
use hm_core::rules::gen_pool::{card_matches_gen_pool, gen_pool_card_of, GenPoolFilter};
use hm_core::rules::RuleSet;
// 标准 / 竞技场白名单、不可生成系列与普通生成限制都直接引用 `hm_data` 的常量（原先手抄一份
// `STANDARD_SETS`，两份之间没有同步测试，SOP §3 第 2 行缺口；2026-10 起只维护 `hm_data` 一处）。
use hm_data::cards::db::{
    generation_restriction_waived, ARENA_GENERATION_RESTRICTED_IDS, ARENA_SETS_37_0,
    GENERATION_RESTRICTED_IDS, GENERATION_RESTRICTED_MECHANICS, PAST_SETS_256589, PAST_SETS_BUILD,
    STANDARD_SETS, UNGENERATABLE_SETS,
};
use indexmap::IndexMap;

/// 系列裁剪：先排除不可生成系列（[`UNGENERATABLE_SETS`]，RPL-3），再按格式（口径同
/// `hm_data::cards::db::CardsDb::format_allows` + `VANILLA` 规则，B2-05）：
/// 经典只出 `VANILLA`，其余格式都不出；标准按 [`STANDARD_SETS`]；竞技场按
/// `hm_data` 的赛季白名单回落值 [`ARENA_SETS_37_0`]（夹具库没有派生来源）。
fn fixture_format_allows(
    format: CardPoolFormat,
    set: &str,
    is_standard_set: impl Fn(&str) -> bool,
) -> bool {
    if UNGENERATABLE_SETS.contains(&set)
        || (set == "VANILLA") != (format == CardPoolFormat::Classic)
    {
        return false;
    }
    match format {
        CardPoolFormat::Standard => is_standard_set(set),
        CardPoolFormat::Arena => !set.is_empty() && ARENA_SETS_37_0.contains(&set),
        CardPoolFormat::Wild | CardPoolFormat::Classic => true,
        CardPoolFormat::None => false,
    }
}

use hm_core::rules::hand_pools::SPECIAL_HAND_POOLS;

/// `archive/electron-ts:src/main/cards.ts:1489 RELATED_PARENTS_MAX`。
const RELATED_PARENTS_MAX: usize = 8;

/// 内存卡库。
#[derive(Debug, Default)]
pub struct FixtureCardsDb {
    build: Option<i64>,
    by_id: IndexMap<String, CardData>,
    by_dbf: HashMap<i64, String>,
    /// `archive/electron-ts:src/main/cards.ts:841 tokenByBase`：id 里每个小写 `t` 的切分前缀 → 以它开头的非附魔卡。
    token_by_base: HashMap<String, Vec<String>>,
    /// Firestone `related`：源卡各别名键 → 衍生 id 列表。
    firestone_related: HashMap<String, Vec<String>>,
    /// Firestone 反向：衍生卡各别名键 → 母卡 id 列表。
    firestone_parents: HashMap<String, Vec<String>>,
    firestone_groups: HashMap<String, Vec<String>>,
    dark_gifts: std::collections::HashSet<String>,
    /// `bg_minions_by_tier` 的缓存：TS 同名方法带缓存，`BgOps::bg_pool_vm` 按
    /// `Map` 身份判缓存命中，Rust 侧对应 `Arc::ptr_eq`，因此必须每次返回同一个 `Arc`。
    bg_pool: OnceLock<BgMinionPool>,
    /// 规则表（可选）。只有一个用处：`secrets_of_class` 同名多版本时，
    /// 优先保留**触发表覆盖到**的那一版（TS `SECRET_TRIGGERS[normalizeSecretId(id)]`，
    /// 正式实现是 `hm_data::cards::db::CardsDb::secrets_of_class_ruled`）。
    /// 不设时退化成「保留先到的一张」，等同于空规则表。
    rules: Option<Arc<RuleSet>>,
}

impl FixtureCardsDb {
    /// 注入规则表（见 [`FixtureCardsDb::rules`] 的注释：只影响 `secrets_of_class`
    /// 的同名去重取舍，对应 `hm_data` 的 `secrets_of_class_ruled`）。
    #[must_use]
    pub fn with_rules(mut self, rules: Arc<RuleSet>) -> Self {
        self.rules = Some(rules);
        self
    }

    /// TS `SECRET_TRIGGERS[normalizeSecretId(id)] !== undefined`。
    fn known_secret(&self, card_id: &str) -> bool {
        self.rules.as_ref().is_some_and(|r| {
            let secrets = r.secrets();
            secrets
                .triggers()
                .contains_key(&secrets.normalize_secret_id(card_id))
        })
    }

    /// 从 `cards.json` 的种子操作序列重放（`meta.cardsDb == "fake"`）。
    pub fn from_seed_file(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let ops: Vec<serde_json::Value> =
            serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut db = Self::default();
        for op in ops {
            let method = op
                .get("method")
                .and_then(|m| m.as_str())
                .unwrap_or_default();
            let args = op.get("args").and_then(|a| a.as_array());
            match method {
                "loadFromArray" => {
                    let Some(list) = args.and_then(|a| a.first()).and_then(|v| v.as_array()) else {
                        continue;
                    };
                    let cards: Vec<CardData> = list.iter().map(card_from_json).collect();
                    db.load_from_array(&cards);
                }
                "loadFirestonePack" => {
                    let Some(pack) = args.and_then(|a| a.first()) else {
                        continue;
                    };
                    db.load_firestone_pack(pack);
                }
                other => return Err(format!("{}: 未知种子操作 {other}", path.display())),
            }
        }
        Ok(db)
    }

    /// 从 zhCN 快照文件建库，并叠加 `hm_data` 机制补充表里该 build 的条目。金标
    /// `meta.cardsDb == "snapshot"` 用固定历史快照（[`crate::replay_snapshot`]），对拍也读随包快照。
    pub fn from_snapshot(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut gz = flate2::read::GzDecoder::new(&bytes[..]);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut gz, &mut text)
            .map_err(|e| format!("{}: gunzip {e}", path.display()))?;
        let snap: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let list = snap
            .get("cards")
            .and_then(|c| c.as_array())
            .ok_or_else(|| format!("{}: 缺 cards 数组", path.display()))?;
        let mut wire: Vec<hm_data::cards::CardDataWire> =
            serde_json::from_value(serde_json::Value::Array(list.clone()))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        hm_data::cards::mechanics::supplement(
            &mut wire,
            snap.get("build").and_then(serde_json::Value::as_i64),
        );
        let cards: Vec<CardData> = wire.into_iter().map(CardData::from).collect();
        let mut db = Self::default();
        db.load_from_array(&cards);
        db.build = snap.get("build").and_then(serde_json::Value::as_i64);
        Ok(db)
    }

    /// TS `CardsDb.loadFromArray` + `index()`（整表替换）。
    fn load_from_array(&mut self, cards: &[CardData]) {
        self.by_id.clear();
        self.by_dbf.clear();
        for c in cards {
            self.by_id.insert(c.id.clone(), c.clone());
            if c.dbf_id != 0 {
                self.by_dbf.insert(c.dbf_id, c.id.clone());
            }
        }
        self.build_token_index();
    }

    /// TS `buildTokenIndex`（`TOKEN_SUFFIX_RE = /^[0-9a-z]{0,4}$/`）。
    fn build_token_index(&mut self) {
        self.token_by_base.clear();
        let entries: Vec<(String, Option<String>)> = self
            .by_id
            .values()
            .filter(|c| c.card_type.as_deref() != Some("ENCHANTMENT"))
            .map(|c| (c.id.clone(), c.card_type.clone()))
            .collect();
        for (id, _) in entries {
            for (i, b) in id.bytes().enumerate() {
                if b != b't' {
                    continue;
                }
                // 只有 't' 之后是短小写/数字尾巴才是 token 命名（D-31）
                let suffix = &id[i + 1..];
                if suffix.len() > 4
                    || !suffix
                        .bytes()
                        .all(|x| x.is_ascii_digit() || x.is_ascii_lowercase())
                {
                    continue;
                }
                let base = id[..i].to_string();
                if !base.is_empty() {
                    self.token_by_base
                        .entry(base.clone())
                        .or_default()
                        .push(id.clone());
                }
                let stripped = strip_set_prefix(&base).to_string();
                if stripped != base && !stripped.is_empty() {
                    self.token_by_base
                        .entry(stripped)
                        .or_default()
                        .push(id.clone());
                }
            }
        }
    }

    /// TS `loadFirestonePack`。
    fn load_firestone_pack(&mut self, pack: &serde_json::Value) {
        self.firestone_related.clear();
        self.firestone_parents.clear();
        self.dark_gifts.clear();
        self.firestone_groups.clear();
        let related = pack.get("related").and_then(|v| v.as_object());
        // `pack.related` 为空时 TS 整体回落空包
        let Some(related) = related.filter(|r| !r.is_empty()) else {
            return;
        };
        if let Some(groups) = pack.get("groups").and_then(|v| v.as_object()) {
            for (name, ids) in groups {
                self.firestone_groups.insert(name.clone(), string_list(ids));
            }
        }
        for (src, ids) in related {
            let ids = string_list(ids);
            if ids.is_empty() {
                continue;
            }
            for key in card_id_lookup_keys(src) {
                self.firestone_related
                    .entry(key)
                    .or_insert_with(|| ids.clone());
            }
            for id in &ids {
                for child_key in card_id_lookup_keys(id) {
                    let parents = self.firestone_parents.entry(child_key).or_default();
                    if !parents.contains(src) {
                        parents.push(src.clone());
                    }
                }
            }
        }
        for id in self
            .firestone_groups
            .get("DARK_GIFTS")
            .cloned()
            .unwrap_or_default()
        {
            for key in card_id_lookup_keys(&id) {
                self.dark_gifts.insert(key);
            }
        }
    }

    /// TS `firestoneRelatedIds`。
    fn firestone_related_ids(&self, card_id: &str) -> Vec<String> {
        if card_id.is_empty() {
            return Vec::new();
        }
        for key in card_id_lookup_keys(card_id) {
            if let Some(ids) = self.firestone_related.get(&key) {
                if !ids.is_empty() {
                    return ids.clone();
                }
            }
        }
        Vec::new()
    }

    /// TS `poolMatchesGroup`。
    fn pool_matches_group(ids: &[&str], group: &std::collections::HashSet<String>) -> bool {
        if ids.is_empty() || group.is_empty() {
            return false;
        }
        ids.iter().all(|id| {
            card_id_lookup_keys(id)
                .iter()
                .any(|key| group.contains(key) || group.contains(strip_set_prefix(key)))
        })
    }

    /// 卡表条目数（测试断言用）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// 卡表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// 用 **hm-data 的生产卡库**读同一份随包快照（`meta.cardsDb == "snapshot"` 的另一条路）。
///
/// [`FixtureCardsDb`] 只照搬了 tracker / 战棋用得到的那一面；`hm_data::cards::CardsDb`
/// 是完整实现（磁盘缓存、build 探测、系列派生、Firestone 解包…）。两者喂同一份
/// `data/cards-snapshot-zhCN.json.gz` 之后，在 `hm_core::CardsDb` 这个面上必须逐条一致
/// —— `tests/cards_db_parity.rs` 就是这条口径锁：夹具若被简化过头，那条测试先红。
///
/// `cache_dir` 给一个空目录即可：生产库构造时会去读 `card-sets-v1.json`，读不到就回落
/// 内置 `STANDARD_SETS`，夹具直接引用同一常量。
///
/// 直接注入快照用的是 hm-data 只给测试开的入口，所以只在本 crate 的 `test-support` 特性下编（集成测试经自依赖打开）。
///
/// # Errors
/// 快照文件读不到、gunzip 失败、或 `decodeCardsSnapshot` 拒绝（版本不符 / 结构不合法）。
#[cfg(feature = "test-support")]
pub fn production_snapshot_db(
    snapshot_path: &Path,
    cache_dir: &Path,
) -> Result<hm_data::cards::CardsDb, String> {
    let snap = read_snapshot(snapshot_path)?;
    let mut db = hm_data::cards::db::CardsDb::new(
        cache_dir.to_path_buf(),
        hm_data::cards::db::CardsDbOptions::default(),
    );
    let mut cards = snap.cards;
    hm_data::cards::mechanics::supplement(&mut cards, Some(snap.build));
    db.load_from_array_with_build(cards, Some(snap.build));
    Ok(db)
}

/// 随包 zhCN 快照（`data/cards-snapshot-zhCN.json.gz`）建的生产卡库，进程内只建一次，
/// 各用例拿到的是同一份 `Arc`。缓存目录取一个不存在的临时路径（只读，回落内置系列白名单）。
///
/// # Panics
/// 随包快照缺失或解码失败时 panic（随仓库入库，缺失不能当作通过）。
#[cfg(feature = "test-support")]
#[must_use]
pub fn bundled_production_db() -> SharedProdDb {
    static CELL: OnceLock<Arc<hm_data::cards::CardsDb>> = OnceLock::new();
    let db = CELL.get_or_init(|| {
        let snapshot = crate::repo_root().join("data/cards-snapshot-zhCN.json.gz");
        crate::require_file(&snapshot);
        let cache = std::env::temp_dir().join(format!("hm-golden-db-{}", std::process::id()));
        Arc::new(
            production_snapshot_db(&snapshot, &cache)
                .unwrap_or_else(|e| panic!("生产卡库读随包快照失败：{e}")),
        )
    });
    SharedProdDb(Arc::clone(db))
}

/// 生产卡库的 `Arc` 包装：`Tracker` 要 `Box<dyn CardsDb>`，一份卡库在多个用例间共享。
/// 一律按 trait 路径转发（`hm_data` 的同名固有方法签名不同）。
#[derive(Debug, Clone)]
pub struct SharedProdDb(pub Arc<hm_data::cards::CardsDb>);

impl CardsDb for SharedProdDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        CardsDb::get(&*self.0, card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        CardsDb::get_by_alias(&*self.0, card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        CardsDb::get_by_dbf(&*self.0, dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        CardsDb::related_groups_of(&*self.0, card_id)
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        CardsDb::secrets_of_class(&*self.0, class, format)
    }
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        CardsDb::collectible_pool(&*self.0, filter, format, klass)
    }
    fn collectible_pool_unknown(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> usize {
        CardsDb::collectible_pool_unknown(&*self.0, filter, format, klass)
    }
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        CardsDb::past_pool(&*self.0, filter, klass)
    }
    fn assemble_card_pool(
        &self,
        card_id: &str,
        mode: hm_core::cards_db::AssembleMode,
        class: Option<&str>,
    ) -> Option<hm_core::cards_db::AssembleCardPool> {
        CardsDb::assemble_card_pool(&*self.0, card_id, mode, class)
    }
    /// 必须转发：默认实现把卡库里有的牌一律当作审阅过，会把继承不到事实的新卡当成已知。
    fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
        CardsDb::mechanic_facts(&*self.0, card_id)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        CardsDb::class_of(&*self.0, card_id)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        CardsDb::is_dark_gift(&*self.0, card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        CardsDb::pool_looks_like_dark_gifts(&*self.0, ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        CardsDb::special_pool_key(&*self.0, ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        CardsDb::is_standard_set(&*self.0, set)
    }
    /// 必须转发：随从池的 `Arc` 身份就是 `BgOps::bg_pool_vm` 的缓存判定依据。
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        CardsDb::bg_minions_by_tier(&*self.0)
    }
}

/// Read a bounded snapshot for tests without adding or changing card facts.
pub fn read_snapshot(
    snapshot_path: &Path,
) -> Result<hm_data::cards::snapshot::CardsSnapshot, String> {
    let gz =
        std::fs::read(snapshot_path).map_err(|e| format!("{}: {e}", snapshot_path.display()))?;
    let plain = hm_data::net::http_client::gunzip_limited(&gz, 64 * 1024 * 1024)
        .map_err(|e| format!("{}: gunzip {e}", snapshot_path.display()))?;
    let text = String::from_utf8(plain)
        .map_err(|e| format!("{}: 不是合法 UTF-8：{e}", snapshot_path.display()))?;
    hm_data::cards::snapshot::decode_cards_snapshot(&text)
        .ok_or_else(|| format!("{}: decode_cards_snapshot 拒绝", snapshot_path.display()))
}

/// Prepare ordinary disk cache files; loading and assertions remain with the test.
/// The meta records the body's SHA-256: only then is `build` the facts version (CDB-4).
pub fn prepare_cards_cache(
    dir: &Path,
    locale: &str,
    cards: &[hm_data::cards::CardDataWire],
    build: i64,
) -> Result<hm_data::cards::CardsDb, String> {
    let bytes = serde_json::to_vec(cards).map_err(|e| e.to_string())?;
    let sha = hm_core::util::sha256_hex(&bytes);
    std::fs::write(dir.join(format!("cards-{locale}-v7.json")), bytes)
        .map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join(format!("cards-{locale}-v7.meta.json")),
        format!(r#"{{"v":1,"build":{build},"bodySha256":"{sha}"}}"#),
    )
    .map_err(|e| e.to_string())?;
    Ok(hm_data::cards::CardsDb::new(dir, Default::default()))
}

/// 共享只读卡库：`Tracker` 要 `Box<dyn CardsDb>`，而 zhCN 快照有 36022 张卡，
/// 109 个 snapshot case 各建一份要几秒。建一次、按 `Arc` 分发。
#[derive(Debug, Clone)]
pub struct SharedCardsDb(pub Arc<FixtureCardsDb>);

impl CardsDb for SharedCardsDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.0.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.0.get_by_alias(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.0.get_by_dbf(dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        self.0.related_groups_of(card_id)
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        self.0.secrets_of_class(class, format)
    }
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        self.0.collectible_pool(filter, format, klass)
    }
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        self.0.past_pool(filter, klass)
    }
    fn assemble_card_pool(
        &self,
        card_id: &str,
        mode: hm_core::cards_db::AssembleMode,
        class: Option<&str>,
    ) -> Option<hm_core::cards_db::AssembleCardPool> {
        self.0.assemble_card_pool(card_id, mode, class)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.0.class_of(card_id)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.0.is_dark_gift(card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        self.0.pool_looks_like_dark_gifts(ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        self.0.special_pool_key(ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        self.0.is_standard_set(set)
    }
    /// 必须转发而不是走默认实现：随从池的 `Arc` 身份就是缓存判定依据。
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        self.0.bg_minions_by_tier()
    }
}

fn string_list(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn str_field(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}

fn i64_field(v: &serde_json::Value, key: &str) -> Option<i64> {
    v.get(key).and_then(serde_json::Value::as_i64)
}

/// HSJSON 卡面 JSON → [`CardData`]（字段名与 `archive/electron-ts:src/main/cards.ts` 的 `CardData` 一致）。
fn card_from_json(v: &serde_json::Value) -> CardData {
    CardData {
        id: str_field(v, "id").unwrap_or_default(),
        dbf_id: i64_field(v, "dbfId").unwrap_or(0),
        name: str_field(v, "name").unwrap_or_default(),
        cost: i64_field(v, "cost").unwrap_or(0),
        card_type: str_field(v, "type"),
        rarity: str_field(v, "rarity"),
        elite: v
            .get("elite")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        card_class: str_field(v, "cardClass"),
        classes: v.get("classes").map(string_list),
        set: str_field(v, "set"),
        collectible: v
            .get("collectible")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        mechanics: v.get("mechanics").map(string_list),
        spell_school: str_field(v, "spellSchool"),
        rune_cost: v.get("runeCost").map(|rc| RuneCost {
            blood: i64_field(rc, "blood").unwrap_or(0),
            frost: i64_field(rc, "frost").unwrap_or(0),
            unholy: i64_field(rc, "unholy").unwrap_or(0),
        }),
        tech_level: i64_field(v, "techLevel"),
        races: v.get("races").map(string_list),
        attack: i64_field(v, "attack"),
        health: i64_field(v, "health"),
        bg_pool: v
            .get("bgPool")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
    }
}

impl FixtureCardsDb {
    fn generation_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
        past: bool,
    ) -> Vec<CardData> {
        if format == CardPoolFormat::None {
            return Vec::new();
        }
        // 与生产库同口径：过去池不出当前标准里有同名可收藏牌的旧版本（`card-support-questions.md` Q26）
        let standard_names: std::collections::HashSet<&str> = if past {
            self.by_id
                .values()
                .filter(|c| c.collectible && self.is_standard_set(c.set.as_deref().unwrap_or("")))
                .map(|c| c.name.as_str())
                .collect()
        } else {
            std::collections::HashSet::new()
        };
        let mut by_name: IndexMap<String, CardData> = IndexMap::new();
        for c in self.by_id.values() {
            if !c.collectible
                || (past
                    && (!c
                        .set
                        .as_deref()
                        .is_some_and(|s| PAST_SETS_256589.contains(&s))
                        || standard_names.contains(c.name.as_str())))
                || !fixture_format_allows(format, c.set.as_deref().unwrap_or(""), |s| {
                    self.is_standard_set(s)
                })
            {
                continue;
            }
            if !card_matches_gen_pool(&gen_pool_card_of(c), filter, klass) {
                continue;
            }
            if filter.ids.as_deref().is_none_or(|ids| ids.is_empty()) {
                let restricted = GENERATION_RESTRICTED_MECHANICS.into_iter().any(|tag| {
                    c.has_mechanic(tag)
                        && !generation_restriction_waived(tag, filter.mechanic.as_deref())
                }) || GENERATION_RESTRICTED_IDS.contains(&strip_set_prefix(&c.id))
                    || (format == CardPoolFormat::Arena
                        && ARENA_GENERATION_RESTRICTED_IDS.contains(&strip_set_prefix(&c.id)));
                let three_runes = c
                    .rune_cost
                    .as_ref()
                    .is_some_and(|r| r.blood.saturating_add(r.frost).saturating_add(r.unholy) >= 3);
                if restricted || three_runes {
                    continue;
                }
            }
            match by_name.get(&c.name) {
                None => {
                    by_name.insert(c.name.clone(), c.clone());
                }
                Some(prev) => {
                    if c.set.as_deref() == Some("CORE") && prev.set.as_deref() != Some("CORE") {
                        by_name.insert(c.name.clone(), c.clone());
                    }
                }
            }
        }
        let mut out: Vec<CardData> = by_name.into_values().collect();
        out.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        out
    }
}

impl CardsDb for FixtureCardsDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.by_id.get(card_id)
    }

    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        if card_id.is_empty() {
            return None;
        }
        card_id_lookup_keys(card_id)
            .into_iter()
            .find_map(|key| self.by_id.get(&key))
    }

    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.by_dbf.get(&dbf_id).and_then(|id| self.by_id.get(id))
    }

    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        let base = self.get_by_alias(card_id);
        // ── 母卡（TS relatedParentsOf）：官方 related 数据在金标里恒空，
        //    剩补充表（与生产库同序，排在 Firestone 前）和 Firestone 反向索引。
        let mut parents_by_name: IndexMap<String, CardData> = IndexMap::new();
        if let Some(base) = base.filter(|b| b.dbf_id != 0) {
            for dbf in hm_data::cards::related_supplement::parents_of(base.dbf_id) {
                let Some(c) = self.get_by_dbf(*dbf) else {
                    continue;
                };
                if c.id != card_id
                    && c.card_type.as_deref() != Some("ENCHANTMENT")
                    && !parents_by_name.contains_key(&c.name)
                {
                    parents_by_name.insert(c.name.clone(), c.clone());
                }
            }
        }
        {
            let mut seen: Vec<String> = Vec::new();
            for key in card_id_lookup_keys(card_id) {
                for parent_id in self
                    .firestone_parents
                    .get(&key)
                    .cloned()
                    .unwrap_or_default()
                {
                    if !seen.contains(&parent_id) {
                        seen.push(parent_id);
                    }
                }
            }
            for parent_id in seen {
                let Some(c) = self.get_by_alias(&parent_id) else {
                    continue;
                };
                if c.id != card_id
                    && c.card_type.as_deref() != Some("ENCHANTMENT")
                    && !parents_by_name.contains_key(&c.name)
                {
                    parents_by_name.insert(c.name.clone(), c.clone());
                }
                if parents_by_name.len() >= RELATED_PARENTS_MAX {
                    break;
                }
            }
        }
        // ── 衍生物（TS relatedTokensOf）
        let mut out: IndexMap<String, CardData> = IndexMap::new();
        let mut add = |c: Option<&CardData>, keep_self: bool, keep_ench: bool| {
            let Some(c) = c else { return };
            if !keep_self && c.id == card_id {
                return;
            }
            if !keep_ench && c.card_type.as_deref() == Some("ENCHANTMENT") {
                return;
            }
            out.insert(c.id.clone(), c.clone());
        };
        if let Some(base) = base.filter(|b| b.dbf_id != 0) {
            for dbf in hm_data::cards::related_supplement::children_of(base.dbf_id) {
                add(self.get_by_dbf(*dbf), false, false);
            }
        }
        for id in self.firestone_related_ids(card_id) {
            add(self.get_by_alias(&id), false, false);
        }
        // token 命名约定兜底
        let stripped = strip_set_prefix(card_id);
        let keys: Vec<&str> = if stripped == card_id {
            vec![card_id]
        } else {
            vec![card_id, stripped]
        };
        for key in keys {
            for id in self.token_by_base.get(key).cloned().unwrap_or_default() {
                add(self.by_id.get(&id), false, true);
            }
        }
        let by_cost_then_name = |a: &CardData, b: &CardData| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        };
        let mut parents: Vec<CardData> = parents_by_name.into_values().collect();
        parents.sort_by(by_cost_then_name);
        let parent_ids: Vec<String> = parents.iter().map(|c| c.id.clone()).collect();
        let mut tokens: Vec<CardData> = out
            .into_values()
            .filter(|c| !parent_ids.contains(&c.id))
            .collect();
        tokens.sort_by(by_cost_then_name);
        RelatedGroups { parents, tokens }
    }

    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        if format == CardPoolFormat::None {
            return Vec::new();
        }
        let mut by_name: IndexMap<String, CardData> = IndexMap::new();
        for c in self.by_id.values() {
            if !c.collectible
                || c.card_type.as_deref() != Some("SPELL")
                || c.card_class.as_deref() != Some(class)
                || !c.has_mechanic("SECRET")
            {
                continue;
            }
            if !fixture_format_allows(format, c.set.as_deref().unwrap_or(""), |s| {
                self.is_standard_set(s)
            }) {
                continue;
            }
            // 同名多版本：TS 用 SECRET_TRIGGERS 决定保留哪版（`curKnown && !prevKnown`
            // 才换）。未注入规则表时两边都 false，退化成「保留先到的一张」。
            match by_name.get(&c.name) {
                None => {
                    by_name.insert(c.name.clone(), c.clone());
                }
                Some(prev) => {
                    if self.known_secret(&c.id) && !self.known_secret(&prev.id) {
                        by_name.insert(c.name.clone(), c.clone());
                    }
                }
            }
        }
        let mut out: Vec<CardData> = by_name.into_values().collect();
        out.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        out
    }

    /// TS `collectiblePool(filter, format, klass?)`。
    ///
    /// 口径与 `hm_data::cards::db::CardsDb::collectible_pool_filtered` 同：
    /// 可收藏、系列可生成且格式合法（[`fixture_format_allows`]）、`card_matches_gen_pool` 命中；
    /// 普通生成（没有 `ids`）再排除 [`GENERATION_RESTRICTED_MECHANICS`]（泰坦 / 古神 / 奇闻
    /// `FABLED` 与 `FABLED_PLUS`，POOL-5）与三符文牌，过滤器明确指定的同名机制豁免；按卡名去重，
    /// 同名多版本优先保留 `CORE`；按（费用，卡名）排序。**不带缓存**——
    /// 夹具库每个 case 新建一份，缓存只会让「同一实例先后查不同过滤器」的用例更难读。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        self.generation_pool(filter, format, klass, false)
    }

    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        (self.build == Some(PAST_SETS_BUILD))
            .then(|| self.generation_pool(filter, CardPoolFormat::Wild, klass, true))
    }

    fn class_of(&self, card_id: &str) -> Option<String> {
        self.get_by_alias(card_id)
            .and_then(|c| c.card_class.clone())
    }

    fn is_dark_gift(&self, card_id: &str) -> bool {
        if card_id.is_empty() {
            return false;
        }
        card_id_lookup_keys(card_id)
            .iter()
            .any(|key| self.dark_gifts.contains(key))
    }

    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        if self.dark_gifts.is_empty() || ids.is_empty() {
            return false;
        }
        // TS `darkGiftPoolHit`：命中数 ≥ min(3, ids.length)
        let hits = ids.iter().filter(|id| self.is_dark_gift(id)).count();
        hits >= 3.min(ids.len())
    }

    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        if ids.is_empty() || self.firestone_groups.is_empty() {
            return None;
        }
        for pool in SPECIAL_HAND_POOLS {
            let name = pool.as_str();
            let set: std::collections::HashSet<String> = self
                .firestone_groups
                .get(name)
                .map(|list| list.iter().flat_map(|id| card_id_lookup_keys(id)).collect())
                .unwrap_or_default();
            if Self::pool_matches_group(ids, &set) {
                return Some(name.to_string());
            }
        }
        None
    }

    fn is_standard_set(&self, set: &str) -> bool {
        !set.is_empty() && STANDARD_SETS.contains(&set)
    }

    /// TS `bgMinionsByTier`：只取 `bgPool` 为真且 `techLevel` 有值的随从，按等级分组，
    /// 组内 `cost → 卡名`。卡名序走 [`compare_card_name`]（ICU4X zh 拼音），
    /// 与 TS 的 `Intl.Collator(['zh-Hans-CN','zh'])` 逐条一致。
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        if let Some(cached) = self.bg_pool.get() {
            return Arc::clone(cached);
        }
        let mut buckets: IndexMap<i64, Vec<BgCard>> = IndexMap::new();
        for card in self.by_id.values() {
            if !card.bg_pool {
                continue;
            }
            let Some(tier) = card.tech_level else {
                continue;
            };
            buckets.entry(tier).or_default().push(card.to_bg_card());
        }
        for cards in buckets.values_mut() {
            cards.sort_by(|a, b| {
                a.cost
                    .cmp(&b.cost)
                    .then(compare_card_name(&a.name, &b.name))
            });
        }
        let pool = Arc::new(buckets);
        // 竞态下另一个线程可能先填好；两份内容相同，用已存的那份即可。
        let _ = self.bg_pool.set(Arc::clone(&pool));
        self.bg_pool.get().map_or(pool, Arc::clone)
    }
}
