//! 对手：对手牌库与可能的牌、手牌（来源、增益）、召唤物、已知牌库位置、原型猜测、历史与对手视图模型。

use super::*;

/* ═════════════════════════ 对手 ═════════════════════════ */

contract! {
    /// 对手已打出的一张牌（聚合计数）；反制 / 爆牌 / 弃牌 / 变形 / 偷取亦附行内状态标签。
    pub struct OppCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        /// 品质：1 金色 / 2 钻石 / 3 异画（无则普通）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub premium: Option<i64>,
        /// 非正常打出的去向标签（反制 / 爆牌 / 弃牌 / 变形 / 偷取）；普通打出缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tag: Option<crate::deck_panel::MyOtherTag>,
        /// 变形目标卡名（仅 `tag == Transformed`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub into_name: Option<String>,
        /// 变形目标卡号（仅 `tag == Transformed`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub into_card_id: Option<String>,
    }
}

contract! {
    /// 未知生成牌的一个可能身份。
    pub struct PossibleCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub attack: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mechanics: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_cost: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_discount: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_stat_bonus: Option<[i64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub finale_bonus: Option<[i64; 2]>,
    }
}

/// `OppHandCardVM.origin`：这张手牌是怎么来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OppHandOrigin {
    #[default]
    #[serde(rename = "start")]
    Start,
    #[serde(rename = "drawn")]
    Drawn,
    #[serde(rename = "created")]
    Created,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IcebeltDrawHint {
    PairContainsNonMinion,
    NonMinion,
}

/// 对手手牌中 `generationCost` 的语义分类（宿主按变形/创建效果判定，避免前端硬编码卡号）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OppHandCostKind {
    PreTransform,
    CostTransform,
}

contract! {
    /// ATTACHED 附魔（对手手牌上的 buff）。`OppHandCardVM.buffs` 的内联对象。
    pub struct CardBuffVM {
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// 对手手牌一张。
    pub struct OppHandCardVM {
        /// Actual assembled text, or the offered half only; never a predicted combination.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssembleComponentVM>,
        /// 对局内实体编号，区分同名 / 未知手牌；位置变化时仍保持不变。
        pub entity_id: i64,
        pub turn: i64,
        pub origin: OppHandOrigin,
        /// 根据开局发牌过程确认是系统给后手的幸运币，而非普通效果生成。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opening_coin: Option<bool>,
        /// On-demand relations for a known hand card or its public creator.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub live_creator_pool: Option<bool>,
        /// Public effect that transformed this hidden card. Its creator is recorded separately.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub shifting_source_card_id: Option<String>,
        /// Public class and active faction hero when the current form was rolled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub transform_class: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub transform_faction_hero: Option<String>,
        /// Public trigger sequence of a hand/deck copy; refresh even if the hero stayed the same.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mirror_roll: Option<i64>,
        /// A generated or drawn Coin identified by a public tag or card ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub coin: Option<bool>,
        /// A public card type even when the card's identity is still hidden.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub known_card_type: Option<String>,
        /// Printed rarity guaranteed by the confirmed effect that produced this hidden card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub known_rarity: Option<String>,
        /// Information about the two cards drawn by one Icebelt Magi battlecry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub icebelt_draw: Option<IcebeltDrawHint>,
        /// 洞见之子这一次发现公开触发的符文种类，鲜血 1、冰霜 2、邪恶 4。不能推出符文数量。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub scion_runes: Option<u8>,
        /// 美味奶酪将召唤的随从费用。法术本身的费用仍由 cost 表示。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cheese_summon_cost: Option<i64>,
        /// This generated card pays with health during the current turn.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub health_payment: Option<bool>,
        /// This card is temporary and will be discarded at the end of its holder's turn.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub temporary: Option<bool>,
        /// 献祭（Immolate）燃烧剩余回合数（1..=3），无该附魔时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub immolate_turns: Option<i64>,
        /// 手牌相对印刷身材的攻/血变化量 `[Δatk, Δhp]`（全 0 或无法判定时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stat_change: Option<[i64; 2]>,
        /// 实际手牌左右位置（ZONE_POSITION，1 起）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cost: Option<i64>,
        /// Cost at generation, established by the confirmed effect for this hand entity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_cost: Option<i64>,
        /// Printed mana cost required by the Discover effect, before it reprices the result.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub discovered_printed_cost: Option<i64>,
        /// 隐藏手牌产物的印刷法力值，不受后续改费影响。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generated_printed_cost: Option<i64>,
        /// Minimum discovery cost inferred when Ivory Knight healed its hero to full health.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub minimum_discovered_cost: Option<i64>,
        /// Printed cost of the spell before Ascent replaced it, independent of its actual hand cost.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub previous_printed_cost: Option<i64>,
        /// 已确认手牌变形当前隐藏形态的印刷法力值。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub transformed_printed_cost: Option<i64>,
        /// Attack and health set by the confirmed creation effect, before later modifiers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_stats: Option<[i64; 2]>,
        /// Attack/health (attack/durability for a weapon) granted by the confirmed source.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_stat_bonus: Option<[i64; 2]>,
        /// 生成该牌的创建者卡牌 id（来自日志 CREATOR）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_name: Option<String>,
        /// 公开效果抽到或取回此牌的来源；与 CREATOR 独立。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawer_card_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawer_name: Option<String>,
        /// 已在手中的**游戏回合**数（双方各走一次 = 1 回合；不是 TURN 半回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turns_in_hand: Option<i64>,
        /// 锻造完成
        #[serde(skip_serializing_if = "Option::is_none")]
        pub forged: Option<bool>,
        /// 从我方偷到对手手牌
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stolen: Option<bool>,
        /// 创建者 RELATED / token 池：未知生成牌的可能身份
        #[serde(skip_serializing_if = "Option::is_none")]
        pub possible_cards: Option<Vec<PossibleCardVM>>,
        /// 噩梦礼品（DARK_GIFTS）池或本身是礼品
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gift: Option<bool>,
        /// 已揭示手牌的机制标记（嘲讽/亡语等）；文案键见 shared/cardMarkers MARKER_I18N
        #[serde(skip_serializing_if = "Option::is_none")]
        pub markers: Option<Vec<TrackedMechanic>>,
        /// ATTACHED 附魔（对手手牌上的 buff）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub buffs: Option<Vec<CardBuffVM>>,
        /// Publicly selected Dark Gifts, independent of subsequent enchantment visibility.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub selected_dark_gifts: Option<Vec<CardLiteVM>>,
        /// Other publicly revealed options from the choice that produced this hand card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unchosen_options: Option<Vec<CardLiteVM>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub choice_source_name: Option<String>,
        /// Firestone 具名生成池（CONCOCTIONS / 动物伙伴等）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool_key: Option<String>,
        /// 对手把这张手牌「预备」过。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub prepared: Option<bool>,
        /// 公开预备动作给出的减费量，独立于其他费用修正与最终费用。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prepare_discount: Option<i64>,
        /// 纯净圣母 `BE_036` 给这张手牌的累计费用修正：负数是减了几费；0 或没有时缺省。
        /// 只记我们从 POWER 块里算出来的那部分，不是实体当前费用（对手手牌费用日志不给）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cost_delta: Option<i64>,
        // ── 宿主口径，
        //    tracker 组装时填 ──
        /// 来源四分类：从我方偷走的优先于 origin
        pub source_kind: crate::opp_panel::OppHandSource,
        /// 身份已知：cardId 与卡名都有（卡库查不到名字的按未知画）；只写 true
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub known: Option<bool>,
        /// 久持：已在手满 4 个游戏回合；只写 true
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub aged: Option<bool>,
        /// 入手回合标签：起手牌写「起手」，其余给游戏回合（TURN 半回合已折算）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub turn_label: Option<crate::opp_panel::OppHandTurnLabelVM>,
        /// 变形隐藏手牌的宿主具名文案键（如剧毒/法伤/潜行变形随从）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hidden_name_key: Option<String>,
        /// 创建者实际为变形效果（提示文案改为「变形 / 由 X 变形」）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub creator_transformed: Option<bool>,
        /// 生成费用在变形效果下的语义分类。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cost_kind: Option<OppHandCostKind>,
        /// 通过探底抽入手牌。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dredged: Option<bool>,
        /// 有序入手或序列标签（如探底/抽取序列）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sequence_info: Option<String>,
    }
}

impl OppHandCardVM {
    pub fn pool_anchor_id(&self) -> Option<&str> {
        self.card_id
            .as_deref()
            .or(self.shifting_source_card_id.as_deref())
            .or(self.creator_card_id.as_deref())
    }

    /// A hidden card can have a public COST tag before its identity is revealed.
    /// Ignore incomplete identities: their cost may be a catalog fallback.
    pub fn visible_cost(&self) -> Option<i64> {
        if self.known == Some(true) || self.card_id.is_none() {
            self.cost
        } else {
            None
        }
    }
}

contract! {
    /// 非从手牌打出的公开衍生牌，分别计入场和在场变形次数。
    pub struct OppSummonedVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub transformed_count: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        /// 创建者卡牌 id（有 CREATOR 时）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_card_id: Option<String>,
        /// 创建者卡名（如「由 兽群呼唤 生成」），拿不到时为空
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_name: Option<String>,
        /// 创建者可能生成的牌（不只标「衍生物」）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub possible_cards: Option<Vec<PossibleCardVM>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gift: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub markers: Option<Vec<TrackedMechanic>>,
    }
}

/// `DeckKnownCardVM.source`：知道这张牌在牌库里的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DeckKnownSource {
    #[default]
    #[serde(rename = "reveal")]
    Reveal,
    #[serde(rename = "joust")]
    Joust,
    #[serde(rename = "copied")]
    Copied,
    #[serde(rename = "shuffledByMe")]
    ShuffledByMe,
    #[serde(rename = "dredge")]
    Dredge,
    #[serde(rename = "placedByEffect")]
    PlacedByEffect,
}

/// `DeckKnownCardVM.position`：线上取 `top` / `bottom` 字符串或数值，用 untagged 枚举表达。
///
/// 反序列化顺序有意义：先试字面量，再退回数字——`serde(untagged)` 按变体声明序尝试。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DeckPosition {
    /// `'top'` / `'bottom'`：效果显式指定了牌库顶 / 底
    Named(DeckPositionNamed),
    /// 日志里的原始序号
    Index(i64),
}

/// [`DeckPosition`] 的字面量分支。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeckPositionNamed {
    #[serde(rename = "top")]
    Top,
    #[serde(rename = "bottom")]
    Bottom,
}

contract! {
    /// 牌库中身份已知的一张牌。
    ///
    /// 已知位置的牌；`CardLiteVM` 字段在此平铺。
    pub struct DeckKnownCardVM {
        /// Identity of this publicly known deck copy, when supplied by the tracker.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub entity_id: Option<i64>,
        // ── 以下 8 个字段来自 CardLiteVM（序列化为同层字段） ──
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attack: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mechanics: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        // ── DeckKnownCardVM 自己的字段 ──
        /// 效果仅揭示复制牌类型时的本地化说明文案。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name_text: Option<UiText>,
        pub source: DeckKnownSource,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub position: Option<DeckPosition>,
        /// 已知来源文案：`overlay.deckKnown.<source>`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_text: Option<UiText>,
        /// 牌库位置文案：牌库顶 / 牌库底 / 第 N 张；位置不可知时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub position_text: Option<UiText>,
    }
}

contract! {
    /// 本地原型匹配结果（`OppVM.archetype` 的内联对象）。
    pub struct OppArchetypeVM {
        pub name: String,
        pub matched_count: i64,
        /// 逐张推测用到的本机历史局数；0 局（只按原型核心牌先验）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub history_games: Option<i64>,
        /// 云端胜率表（`CloudVM.archetypes`）的键：Firestone 原型名 slug。
        /// 渲染层按它查环境胜率，不拿本地化显示名去查；云端没有对应时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_key: Option<String>,
        /// 云端环境胜率：有 cloudKey 只按键查，没有才按名字三级回退（宿主帧装配叠上）；云统计关着 / 查不到时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_wr: Option<CloudArchetypeStat>,
    }
}

contract! {
    /// 原型核心卡猜测：卡牌明细字段与 `seen` 标记平铺在同一对象中。
    pub struct OppGuessCardVM {
        // ── CardLiteVM ──
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attack: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mechanics: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        // ── `& { seen: boolean }` ──
        pub seen: bool,
        /// 已公开的原始牌库成员所确定的 Fabled 组合；仍未见的同组成员。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub fabled: Option<bool>,
        // ── 逐张推测 ──
        /// 推测概率 0–1（原型核心牌先验 + 本机历史该原型对手的出现频率；**推测**，不是确定结论）。
        /// 已见的牌不给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prob: Option<f64>,
        /// 原型核心牌（否则是本机历史学到的常见牌）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub core: Option<bool>,
        /// 推测概率的上屏文案（与 `CardVM.drawOdds` 同一份一位小数百分比）：未见、有 `prob`、
        /// 且这一段是推测（未导入卡组、至少一张给了 `prob`）时给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prob_pct: Option<String>,
    }
}

contract! {
    /// 竞技场对手推测传说卡牌包内的单张牌（对齐 Firestone `19.5.14` `inferArenaLegendaryBucketMaybes`）。
    pub struct ArenaLegendaryBucketCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        /// 已在牌库外现身（打出 / 手牌 / 墓地 / 战场 / 奥秘等），不再在牌库中时为 `true`（置灰压暗）。
        #[serde(default)]
        pub known_not_in_deck: bool,
    }
}

contract! {
    /// 竞技场 / 地下竞技场对手推测的单个传说卡牌包（`OppVM.arenaLegendaryBuckets`）。
    pub struct ArenaLegendaryBucketVM {
        /// 稳定分组键：`{legendaryCardId}|{sortedCardIds}`，用作折叠状态与列表 key。
        pub id: String,
        pub legendary_card_id: String,
        pub legendary_name: String,
        /// 按包内顺序排列（传说主卡在前，随后为同包配牌）。
        pub cards: Vec<ArenaLegendaryBucketCardVM>,
    }
}

contract! {
    /// 与该对手的历史交手战绩（`OppVM.history` 的内联对象）。
    pub struct OppHistoryVM {
        pub wins: i64,
        pub losses: i64,
    }
}

contract! {
    /// 对手面板。
    pub struct OppVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        pub hand_size: i64,
        pub deck_count: i64,
        pub played: Vec<OppCardVM>,
        /// 衍生/召唤进场的牌及公开变形结果。
        pub summoned: Vec<OppSummonedVM>,
        pub hand: Vec<OppHandCardVM>,
        pub mulligan_count: i64,
        /// 导入的对手卡组剩余推算；未导入时为空数组
        pub deck: Vec<CardVM>,
        pub deck_imported: bool,
        /// 未知身份离库挂账为零时，remaining/deckCount 才可解释为下一抽概率。
        pub deck_model_reliable: bool,
        /// 本地原型匹配结果（疑似套路）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetype: Option<OppArchetypeVM>,
        /// 未导入对手卡组时：命中原型的核心卡（已见/未见）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub guess: Option<Vec<OppGuessCardVM>>,
        /// 与该对手历史交手战绩（精确 BattleTag）；0-0 时不填
        #[serde(skip_serializing_if = "Option::is_none")]
        pub history: Option<OppHistoryVM>,
        /// 对手牌库中身份已知的牌：揭示 / 斗蛐蛐 / 复制 / 我方洗入。
        pub deck_known: Vec<DeckKnownCardVM>,
        /// 竞技场对局：对手打出了本机「传说 → 组卡」表里某组的牌时，列出同组其余的牌。
        /// 由 hm-app 按本机表叠加（同 `history`）；非竞技场 / 没有命中时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_package_hints: Option<Vec<ArenaPackageHintVM>>,
        /// 竞技场 / 地下竞技场：依据对手已暴露原始牌库牌与云端传说组统计反推的传说卡牌包。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub arena_legendary_buckets: Option<Vec<ArenaLegendaryBucketVM>>,
        /// 导入卡组行的概率列开着（同 `DeckVM.oddsColumn`）：概率设置开着且对手卡组模型可信（可信即已导入）。只写 `Some(true)`，由帧装配叠
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub odds_column: Option<bool>,
    }
}
