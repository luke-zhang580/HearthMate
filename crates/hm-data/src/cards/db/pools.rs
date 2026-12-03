//! 卡池：衍生 / 发现卡池与成员判定、职业奥秘、战棋随从按星级、池缓存与暗影之礼一类特殊池。

use super::*;

/// `secrets_of_class` / `collectible_pool` 缓存条数上限。
pub(super) const POOL_CACHE_MAX: usize = 64;

/// 普通随机生成不出的机制（只约束普通生成；`ids` 池与指名该机制的池照常）：泰坦（官方 TITANS FAQ、26.0.4）、
/// 古神（Black Empire 开发者答疑）、奇闻 Fabled 及其附带的 Fabled+（ClayByte 确认，见
/// `card-support-questions.md` Q4）、任务（官方 2019-11-01 文章“与任务一样……不能被随机效果生成”），以及带
/// CardDefs 标签 `DONT_PICK_FROM_SUBSETS` 的牌（按标志排除；日志出现由随机生成产生的反例就改回候选，
/// 见 `card-support-questions.md` Q25）。夹具库（hm-golden `cards_fixture`）引用同一份。
pub const GENERATION_RESTRICTED_MECHANICS: [&str; 6] = [
    "TITAN",
    "OLD_GOD",
    "FABLED",
    "FABLED_PLUS",
    "QUEST",
    "DONT_PICK_FROM_SUBSETS",
];

/// [`GENERATION_RESTRICTED_MECHANICS`] 的豁免：池点名了这个机制本身；标志 `DONT_PICK_FROM_SUBSETS` 遇到点名任何机制的池
/// 都不排除（`card-support-questions.md` Q25：点名具体卡牌或机制的池不受影响）。夹具库引用同一份。
#[must_use]
pub fn generation_restriction_waived(tag: &str, named_mechanic: Option<&str>) -> bool {
    named_mechanic == Some(tag) || (tag == "DONT_PICK_FROM_SUBSETS" && named_mechanic.is_some())
}

/// 有一手说明不能被随机生成、又没有对应机制的单卡（`card-support-questions.md` Q25）：星空投影球、舞动全场
/// （暴雪社区经理 2024-03-22 在 X 上确认），克苏恩，破碎之劫与快刀乱斩（开发者说明，经 wiki 转引）。
/// 奇利亚斯豪华版3000型、破碎的巨龙之魂和下水道之王也在名单里，不能由具名机制池绕过其禁配。
/// 玛瑟里顿与黑暗之主的规则由直接上场的候选池应用，依据见 Q24。
/// 按剥前缀后的 id 比较。点名卡号的池保留自己的规则，夹具库（hm-golden `cards_fixture`）引用同一份。
pub const GENERATION_RESTRICTED_IDS: [&str; 7] = [
    "TOY_378",
    "ETC_079",
    "DMF_254",
    "JAIL_500",
    "TOY_330",
    "CATA_EVENT_110",
    "JAIL_831",
];

/// 竞技场与地下竞技场普通生成的额外禁配，基于 Firestone 19.3.2 的 `BAN_LIST_ARENA`。
/// 围攻城门经死亡脚步和虚空经文的地下竞技场实录核实，按普通法术候选处理。
/// 按剥前缀后的卡号比较，夹具库引用同一份名单。
pub const ARENA_GENERATION_RESTRICTED_IDS: [&str; 13] = [
    "FIR_907", "FIR_959", "GDB_145", "TLC_463", "EDR_846", "DINO_415", "DINO_401", "EDR_471",
    "CATA_465", "CAP_106", "END_001", "END_003", "END_000",
];

/// 不进生成 / 发现池与奥秘池的系列：英雄皮肤，以及旧核心影子版本——卡面停在旧数值（如灵魂掠夺者 6 费、
/// 集体诉讼律师缺德莱尼），狂野池按卡名去重时会留下影子版本、丢掉现行卡面。`VANILLA` 另按格式判（经典只出它，
/// 其余格式都不出）。夹具库（hm-golden `cards_fixture`）引用同一份。
pub const UNGENERATABLE_SETS: [&str; 2] = ["HERO_SKINS", "CORE_HIDDEN"];

/// 池缓存键里的格式段。
pub(super) fn pool_format_key(format: CardPoolFormat) -> &'static str {
    match format {
        CardPoolFormat::Standard => "standard",
        CardPoolFormat::Wild => "wild",
        CardPoolFormat::Arena => "arena",
        CardPoolFormat::None => "none",
        CardPoolFormat::Classic => "classic",
    }
}

/// 生成池与奥秘池使用的版本资格。冰封王座临时核心版在部分旧卡库中已撤下系列，
/// 但仍与可收藏原版一起出现，个别费用也没有同步。按卡号查询历史出牌仍使用该版本。
#[must_use]
pub fn generatable_printing<'a>(
    card: &CardData,
    lookup: impl FnOnce(&str) -> Option<&'a CardData>,
) -> bool {
    if let Some(set) = card.set.as_deref().filter(|s| !s.is_empty()) {
        return !UNGENERATABLE_SETS.contains(&set);
    }
    if let Some(original) = card
        .id
        .strip_prefix("CORE_")
        .filter(|id| id.starts_with("ICC_"))
    {
        return !lookup(original).is_some_and(|c| {
            c.collectible && c.set.as_deref() == Some("ICECROWN") && c.name == card.name
        });
    }
    true
}

/// 一张卡在某个生成池里的成员资格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Membership {
    In,
    Out,
    Unknown,
}

impl CardsDb {
    pub(super) fn clear_pool_caches(&self) {
        lock(&self.secret_pool).clear();
        lock(&self.gen_pool_cache).clear();
        *lock(&self.bg_minions_cache) = None;
    }

    /// 某职业当前所有可收藏奥秘（奥秘助手候选池），按卡名去重；标准模式排除已退环境系列，
    /// 不可生成系列（[`UNGENERATABLE_SETS`]）与生成池同口径排除。
    ///
    /// `known_secret` 判断指定卡号是否被 `hm_core::rules` 的触发规则表覆盖：
    /// 同名多版本时优先保留触发规则表覆盖的版本。传 `|_| false` 即退化为「先到先得」。
    pub fn secrets_of_class_with(
        &self,
        klass: &str,
        format: CardPoolFormat,
        known_secret: impl Fn(&str) -> bool,
    ) -> Vec<CardData> {
        let cache_key = format!("{klass}|{}", pool_format_key(format));
        if let Some(hit) = self.cached_pool(&self.secret_pool, &cache_key) {
            return hit;
        }
        if format == CardPoolFormat::None {
            return Vec::new();
        }
        let mut by_name: IndexMap<String, usize> = IndexMap::new();
        for (idx, c) in self.index.cards.iter().enumerate() {
            if !c.collectible
                || c.card_type.as_deref() != Some("SPELL")
                || c.card_class.as_deref() != Some(klass)
                || !c.has_mechanic("SECRET")
            {
                continue;
            }
            if !generatable_printing(c, |id| self.get(id)) {
                continue; // 英雄皮肤与旧核心影子版本不进池
            }
            if !self.format_allows(format, c.set.as_deref()) {
                continue;
            }
            match by_name.get(&c.name).copied() {
                None => {
                    by_name.insert(c.name.clone(), idx);
                }
                Some(prev) => {
                    let prev_known = known_secret(&self.index.cards[prev].id);
                    let cur_known = known_secret(&c.id);
                    if cur_known && !prev_known {
                        by_name.insert(c.name.clone(), idx);
                    }
                }
            }
        }
        self.finish_pool(&self.secret_pool, cache_key, by_name)
    }

    /// [`CardsDb::secrets_of_class_with`] 接 `hm_core::rules`：同名多版本时优先保留
    /// **触发规则表覆盖到**的那一版。
    ///
    /// trait 的 `secrets_of_class` 拿不到 [`RuleSet`]（规则表在 hm-app 侧加载），
    /// 需要加权的调用方走这一条；两条路共用同一份 `secret_pool` 缓存，缓存键相同，
    /// 因此**先调哪一条，哪一条的结果就被缓存**——hm-app 在卡库就绪后统一走本方法。
    #[must_use]
    pub fn secrets_of_class_ruled(
        &self,
        klass: &str,
        format: CardPoolFormat,
        rules: &RuleSet,
    ) -> Vec<CardData> {
        let secrets = rules.secrets();
        self.secrets_of_class_with(klass, format, |id| {
            secrets
                .triggers()
                .contains_key(&secrets.normalize_secret_id(id))
        })
    }

    /// 生成 / 发现池：可收藏、可生成系列（[`UNGENERATABLE_SETS`]
    /// 之外，经典只出 VANILLA、其余格式不出）、格式合法、符合 [`GenPoolFilter`]；按卡名去重，标准模式同名优先保留
    /// CORE 系列。普通生成排除泰坦、古神、奇闻（Fabled 与 Fabled+）、任务（[`GENERATION_RESTRICTED_MECHANICS`]）、
    /// 几张点名的单卡（[`GENERATION_RESTRICTED_IDS`]）与三符文牌，竞技场另排除 [`ARENA_GENERATION_RESTRICTED_IDS`]；
    /// 明确的机制池和 `ids` 保留自身规则。
    /// 只列确定在池里的卡：补充事实未知的卡，在不在池里取决于那些事实时不列（个数见
    /// [`hm_core::CardsDb::collectible_pool_unknown`]）。
    #[must_use]
    pub fn collectible_pool_filtered(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let entry = self.generation_pool(filter, format, klass, false);
        self.cards_of(&entry.ids)
    }

    pub(super) fn cards_of(&self, ids: &[String]) -> Vec<CardData> {
        ids.iter().filter_map(|id| self.get(id).cloned()).collect()
    }

    /// 缓存键由过滤器序列化结果、职业、过去系列开关与赛制组成。
    /// 这个键不进磁盘也不进 IPC。
    /// 过滤器序列化失败时退化成 `#unkeyed`，
    /// 只影响缓存命中率不影响结果。
    pub(super) fn generation_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
        past: bool,
    ) -> GenPoolEntry {
        // 给固定的占位键会让不同筛选条件共用一份缓存
        let key = format!(
            "{}|{}|{past}|{}",
            serde_json::to_string(filter)
                .expect("生成池筛选条件是派生 Serialize 的结构体，没有非字符串键"),
            klass.unwrap_or(""),
            pool_format_key(format)
        );
        if let Some(hit) = lock(&self.gen_pool_cache).get(&key).cloned() {
            return hit;
        }
        if format == CardPoolFormat::None {
            return GenPoolEntry::default();
        }
        let explicit = filter.ids.as_deref().is_some_and(|ids| !ids.is_empty());
        // “来自过去”不出当前标准里有同名可收藏牌的旧版本。
        let standard_names: IndexSet<&str> = if past {
            self.index
                .cards
                .iter()
                .filter(|c| {
                    c.collectible && self.format_allows(CardPoolFormat::Standard, c.set.as_deref())
                })
                .map(|c| c.name.as_str())
                .collect()
        } else {
            IndexSet::new()
        };
        let mut by_name: IndexMap<String, usize> = IndexMap::new();
        let mut unsure: IndexSet<String> = IndexSet::new();
        for (idx, c) in self.index.cards.iter().enumerate() {
            if !c.collectible
                || !generatable_printing(c, |id| self.get(id))
                || !self.format_allows(format, c.set.as_deref())
            {
                continue;
            }
            if past
                && (!c
                    .set
                    .as_deref()
                    .is_some_and(|s| PAST_SETS_258741.contains(&s))
                    || standard_names.contains(c.name.as_str()))
            {
                continue;
            }
            if format == CardPoolFormat::Arena
                && !explicit
                && ARENA_GENERATION_RESTRICTED_IDS.contains(&strip_set_prefix(&c.id))
            {
                continue;
            }
            match self.generation_membership(idx, c, filter, klass, explicit) {
                Membership::Out => {}
                Membership::Unknown => {
                    unsure.insert(c.name.clone());
                }
                Membership::In => match by_name.get(&c.name).copied() {
                    None => {
                        by_name.insert(c.name.clone(), idx);
                    }
                    Some(prev) => {
                        if c.set.as_deref() == Some("CORE")
                            && self.index.cards[prev].set.as_deref() != Some("CORE")
                        {
                            by_name.insert(c.name.clone(), idx);
                        }
                    }
                },
            }
        }
        let mut members: Vec<&CardData> = by_name
            .values()
            .map(|idx| &self.index.cards[*idx])
            .collect();
        members.sort_by(|a, b| compare_by_cost_then_name(a, b));
        let entry = GenPoolEntry {
            ids: members.iter().map(|c| c.id.clone()).collect(),
            unknown: unsure
                .iter()
                .filter(|name| !by_name.contains_key(*name))
                .count(),
        };
        let mut cache = lock(&self.gen_pool_cache);
        if cache.len() >= POOL_CACHE_MAX {
            cache.shift_remove_index(0);
        }
        cache.insert(key, entry.clone());
        entry
    }

    /// 补充事实已知的卡按卡面判定；未知的卡逐一假设它还带某个补充标签（或都不带），结论随假设变就拿不准。
    /// 过滤条件每一支至多要求一个机制、排除一个机制，逐个标签假设足以覆盖。
    pub(super) fn generation_membership(
        &self,
        idx: usize,
        c: &CardData,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        explicit: bool,
    ) -> Membership {
        // 普通生成的限制只约束普通随机生成，不修改基础收藏池、组牌查询或对局内复制来源。
        let admits = |card: &GenPoolCard| {
            (explicit
                || (GENERATION_RESTRICTED_MECHANICS.into_iter().all(|tag| {
                    !card
                        .mechanics
                        .as_deref()
                        .unwrap_or_default()
                        .iter()
                        .any(|m| m == tag)
                        || generation_restriction_waived(tag, filter.mechanic.as_deref())
                }) && !GENERATION_RESTRICTED_IDS.contains(&strip_set_prefix(&c.id))
                    && c.rune_cost.is_none_or(|r| {
                        r.blood.saturating_add(r.frost).saturating_add(r.unholy) < 3
                    })))
                && card_matches_gen_pool(card, filter, klass)
        };
        let card = gen_pool_card_of(c);
        let known = admits(&card);
        if self.index.facts.get(idx) != Some(&MechanicFacts::Unknown) {
            return if known {
                Membership::In
            } else {
                Membership::Out
            };
        }
        let flips = SUPPLEMENT_TAGS
            .into_iter()
            .chain(SUPPLEMENT_ACTIONS)
            .filter(|tag| !c.has_mechanic(tag))
            .any(|tag| {
                let mut variant = card.clone();
                variant
                    .mechanics
                    .get_or_insert_with(Vec::new)
                    .push(tag.to_owned());
                admits(&variant) != known
            });
        match (known, flips) {
            (_, true) => Membership::Unknown,
            (true, false) => Membership::In,
            (false, false) => Membership::Out,
        }
    }

    pub(super) fn format_allows(&self, format: CardPoolFormat, set: Option<&str>) -> bool {
        hm_core::cards_db::format_allows(
            format,
            set,
            |s| self.is_standard_set_opt(Some(s)),
            |s| self.is_arena_set_opt(Some(s)),
        )
    }

    pub(super) fn cached_pool(
        &self,
        cache: &Mutex<IndexMap<String, Vec<String>>>,
        key: &str,
    ) -> Option<Vec<CardData>> {
        let ids = lock(cache).get(key).cloned()?;
        Some(ids.iter().filter_map(|id| self.get(id).cloned()).collect())
    }

    pub(super) fn finish_pool(
        &self,
        cache: &Mutex<IndexMap<String, Vec<String>>>,
        key: String,
        by_name: IndexMap<String, usize>,
    ) -> Vec<CardData> {
        let mut out: Vec<CardData> = by_name
            .values()
            .map(|idx| self.index.cards[*idx].clone())
            .collect();
        out.sort_by(compare_by_cost_then_name);
        let mut map = lock(cache);
        // 小型有界缓存：超过上限按插入序淘汰最旧
        if map.len() >= POOL_CACHE_MAX {
            map.shift_remove_index(0);
        }
        map.insert(key, out.iter().map(|c| c.id.clone()).collect());
        out
    }

    /// 是否噩梦礼品（`DARK_GIFTS`）。
    #[must_use]
    pub fn is_dark_gift_id(&self, card_id: &str) -> bool {
        if card_id.is_empty() {
            return false;
        }
        card_id_lookup_keys(card_id)
            .iter()
            .any(|key| self.dark_gifts.contains(key))
    }

    /// 这组牌属于哪个 Firestone 具名池。
    #[must_use]
    pub fn special_pool_key_of(&self, ids: &[&str]) -> Option<String> {
        firestone::special_pool_key_of(ids, &self.firestone_groups)
    }
}
