//! 金标重放用的卡库（`src/main/cards.ts` 的 `CardsDb` 在对拍路径上被用到的那部分）。
//!
//! 两种来源，与 `fixtures/golden/power/<case>/meta.json` 的 `cardsDb` 一一对应：
//!
//! - `"snapshot"`：读随包 `data/cards-snapshot-zhCN.json.gz`（不联网），
//!   与导出器 `goldenPower.loadBundledSnapshot` 同一份文件；
//! - `"fake"`：重放 `cards.json` 里的种子操作序列（`loadFromArray` / `loadFirestonePack`），
//!   与导出器 `goldenPower.dbFromSeeds` 同一套语义。
//!
//! 只实现 [`CardsDb`] 里对拍真正会调到的方法；其余按「卡库没这条数据」返回空，
//! 并在方法上注明——W1-cards-cloud 的 `hm-data` 才是生产实现。

use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use flate2::read::GzDecoder;
use hm_core::cards_db::{BgCard, BgMinionPool, CardsDb};
use hm_core::collate::compare_card_name;
use hm_core::types::CardLiteVM;
use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;
use std::io::Read as _;

/// 快照 / 假卡表里的一张卡（`src/main/cards.ts` 的 `CardData` 子集）。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoldenCard {
    pub id: String,
    #[serde(default)]
    pub dbf_id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub cost: i64,
    #[serde(rename = "type", default)]
    pub card_type: Option<String>,
    #[serde(default)]
    pub races: Option<Vec<String>>,
    #[serde(default)]
    pub tech_level: Option<i64>,
    #[serde(default)]
    pub attack: Option<i64>,
    #[serde(default)]
    pub health: Option<i64>,
    #[serde(default)]
    pub bg_pool: Option<bool>,
    #[serde(default)]
    pub rarity: Option<String>,
    #[serde(default)]
    pub mechanics: Option<Vec<String>>,
}

impl GoldenCard {
    fn to_bg_card(&self) -> BgCard {
        BgCard {
            id: self.id.clone(),
            name: self.name.clone(),
            cost: self.cost,
            card_type: self.card_type.clone(),
            races: self.races.clone().unwrap_or_default(),
            tech_level: self.tech_level,
            attack: self.attack,
            health: self.health,
        }
    }

    fn to_lite(&self) -> CardLiteVM {
        CardLiteVM {
            card_id: self.id.clone(),
            name: self.name.clone(),
            cost: self.cost,
            card_type: self.card_type.clone(),
            rarity: self.rarity.clone(),
            attack: self.attack,
            health: self.health,
            mechanics: self.mechanics.clone(),
            pos: None,
        }
    }
}

/// 金标重放卡库。
#[derive(Debug, Default)]
pub struct GoldenCardsDb {
    by_id: IndexMap<String, GoldenCard>,
    by_dbf: IndexMap<i64, GoldenCard>,
    dark_gifts: IndexSet<String>,
    bg_pool: OnceLock<BgMinionPool>,
}

/// `cards.json` 里的一条种子操作。
#[derive(Debug, Clone, Deserialize)]
pub struct GoldenCardsSeed {
    pub method: String,
    pub args: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct Snapshot {
    cards: Vec<GoldenCard>,
}

/// `CORE_`/`VAN_` 复刻与基础 id 的互查键（`src/shared/cardId.ts` 的 `cardIdLookupKeys`）。
#[must_use]
pub fn card_id_lookup_keys(card_id: &str) -> Vec<String> {
    if card_id.is_empty() {
        return Vec::new();
    }
    let stripped = strip_set_prefix(card_id);
    let mut keys = vec![card_id.to_string()];
    if stripped != card_id {
        keys.push(stripped.to_string());
    }
    for prefix in ["CORE_", "VAN_"] {
        let alt = format!("{prefix}{stripped}");
        if !keys.contains(&alt) {
            keys.push(alt);
        }
    }
    keys
}

fn strip_set_prefix(card_id: &str) -> &str {
    for prefix in ["CORE_", "VAN_"] {
        if card_id.len() >= prefix.len() && card_id[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return &card_id[prefix.len()..];
        }
    }
    card_id
}

impl GoldenCardsDb {
    /// 读随包快照（`data/cards-snapshot-<locale>.json.gz`）。
    ///
    /// # Errors
    /// 文件缺失 / 不是合法 gzip JSON 时返回描述性错误。
    pub fn from_snapshot(repo_root: &Path, locale: &str) -> Result<Self, String> {
        let file = repo_root
            .join("data")
            .join(format!("cards-snapshot-{locale}.json.gz"));
        let raw = fs::read(&file).map_err(|e| format!("读 {} 失败：{e}", file.display()))?;
        let mut text = String::new();
        GzDecoder::new(&raw[..])
            .read_to_string(&mut text)
            .map_err(|e| format!("解压 {} 失败：{e}", file.display()))?;
        let snapshot: Snapshot =
            serde_json::from_str(&text).map_err(|e| format!("解析快照失败：{e}"))?;
        let mut db = Self::default();
        db.load_from_array(snapshot.cards);
        Ok(db)
    }

    /// 重放 `cards.json` 的种子操作序列（对应 TS `dbFromSeeds`）。
    ///
    /// # Errors
    /// 出现未知方法名时返回错误——静默忽略会让对拍红得莫名其妙。
    pub fn from_seeds(seeds: &[GoldenCardsSeed]) -> Result<Self, String> {
        let mut db = Self::default();
        for seed in seeds {
            match seed.method.as_str() {
                "loadFromArray" => {
                    let arg = seed.args.first().ok_or("loadFromArray 缺参数")?;
                    let cards: Vec<GoldenCard> = serde_json::from_value(arg.clone())
                        .map_err(|e| format!("loadFromArray 参数不是卡表：{e}"))?;
                    db.load_from_array(cards);
                }
                "loadFirestonePack" => {
                    let arg = seed
                        .args
                        .first()
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    db.load_firestone_pack(&arg);
                }
                other => return Err(format!("未知卡库种子方法 {other}")),
            }
        }
        Ok(db)
    }

    /// 对应 TS `CardsDb.loadFromArray`：**整表替换**（`index()` 先 clear 再灌）。
    pub fn load_from_array(&mut self, cards: Vec<GoldenCard>) {
        self.by_id.clear();
        self.by_dbf.clear();
        self.bg_pool = OnceLock::new();
        for card in cards {
            if card.dbf_id != 0 {
                self.by_dbf.insert(card.dbf_id, card.clone());
            }
            self.by_id.insert(card.id.clone(), card);
        }
    }

    /// 对应 TS `CardsDb.loadFirestonePack` 里与战棋相关的那一段：`groups.DARK_GIFTS`。
    ///
    /// 衍生关系（`related` / `firestoneParents`）是构筑侧的，对拍战棋用不到。
    pub fn load_firestone_pack(&mut self, pack: &serde_json::Value) {
        self.dark_gifts.clear();
        let Some(ids) = pack
            .get("groups")
            .and_then(|g| g.get("DARK_GIFTS"))
            .and_then(serde_json::Value::as_array)
        else {
            return;
        };
        for id in ids.iter().filter_map(serde_json::Value::as_str) {
            for key in card_id_lookup_keys(id) {
                self.dark_gifts.insert(key);
            }
        }
    }

    fn get(&self, card_id: &str) -> Option<&GoldenCard> {
        self.by_id.get(card_id)
    }

    fn get_alias(&self, card_id: &str) -> Option<&GoldenCard> {
        card_id_lookup_keys(card_id)
            .into_iter()
            .find_map(|key| self.by_id.get(&key))
    }
}

impl CardsDb for GoldenCardsDb {
    fn get_by_alias(&self, card_id: &str) -> Option<CardLiteVM> {
        self.get_alias(card_id).map(GoldenCard::to_lite)
    }

    fn get_by_dbf(&self, dbf_id: i64) -> Option<CardLiteVM> {
        self.by_dbf.get(&dbf_id).map(GoldenCard::to_lite)
    }

    /// 构筑侧（衍生关系）；战棋对拍不用，留空实现。
    fn related_groups_of(&self, _card_id: &str) -> Vec<Vec<String>> {
        Vec::new()
    }

    /// 构筑侧（奥秘池）；战棋对拍不用。
    fn secrets_of_class(&self, _class: &str) -> Vec<String> {
        Vec::new()
    }

    /// 构筑侧（可收集卡池）；战棋对拍不用。
    fn collectible_pool(&self, _format: Option<i64>) -> Vec<String> {
        Vec::new()
    }

    fn class_of(&self, _card_id: &str) -> Option<String> {
        None
    }

    fn is_dark_gift(&self, card_id: &str) -> bool {
        if card_id.is_empty() || self.dark_gifts.is_empty() {
            return false;
        }
        card_id_lookup_keys(card_id)
            .iter()
            .any(|key| self.dark_gifts.contains(key))
    }

    /// 构筑侧（Firestone 具名生成池）；战棋对拍不用。
    fn special_pool_key(&self, _card_id: &str) -> Option<String> {
        None
    }

    /// 构筑侧（标准系列表）；战棋对拍不用。
    fn is_standard_set(&self, _set: &str) -> bool {
        false
    }

    fn name_of(&self, card_id: &str) -> Option<String> {
        self.get_alias(card_id).map(|c| c.name.clone())
    }

    fn bg_card(&self, card_id: &str) -> Option<BgCard> {
        self.get(card_id).map(GoldenCard::to_bg_card)
    }

    fn bg_card_by_alias(&self, card_id: &str) -> Option<BgCard> {
        self.get_alias(card_id).map(GoldenCard::to_bg_card)
    }

    /// 对应 TS `bgMinionsByTier`：只取 `bgPool` 为真且 `techLevel` 有值的随从，
    /// 按等级分组，组内 `cost → 卡名`。卡名序走 [`compare_card_name`]（ICU4X zh 拼音），
    /// 与 TS 的 `Intl.Collator(['zh-Hans-CN','zh'])` 逐条一致。
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        if let Some(cached) = self.bg_pool.get() {
            return Arc::clone(cached);
        }
        let mut buckets: IndexMap<i64, Vec<BgCard>> = IndexMap::new();
        for card in self.by_id.values() {
            if card.bg_pool != Some(true) {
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
