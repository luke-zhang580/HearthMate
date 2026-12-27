//! 场面：奥秘、墓地（含机制池徽章）、随从与场面视图模型、卡牌简表，以及场上持续效果。

use super::*;

/* ═════════════════════════ 奥秘 / 墓地 / 场面 ═════════════════════════ */

contract! {
    /// Identified cards awaiting a delayed return, grouped by card ID.
    pub struct SpecialZoneCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
    }
}

contract! {
    /// Known rows and unidentified cards in a dedicated tracker section.
    pub struct SpecialZoneVM {
        pub cards: Vec<SpecialZoneCardVM>,
        pub hidden_count: i64,
        pub partial: bool,
    }
}

contract! {
    /// 奥秘候选一张。
    pub struct SecretCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub possible: bool,
        /// 会被哪些我方动作检验（hs/secrets SecretTrigger 字面量；空则省略）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub triggers: Option<Vec<String>>,
        /// 只能手动排除（不在触发表或条件日志不可知）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub manual_only: Option<bool>,
        /// 条件型：动作发生也未必触发，自动排除更保守
        #[serde(skip_serializing_if = "Option::is_none")]
        pub conditional: Option<bool>,
        /// 用户手动排除（区别于自动排除，可点击恢复）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub manual: Option<bool>,
    }
}

contract! {
    /// 奥秘助手面板。
    pub struct SecretVM {
        pub count: i64,
        pub candidates: Vec<SecretCardVM>,
        /// 身份已知的对手奥秘（我方奥秘被偷等）；不参与候选池淘汰点击。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub known: Option<Vec<CardLiteVM>>,
        /// 仍可能的候选数（「可能 x/y」的 x，y 即候选数）；候选已按「仍可能在前、已排除沉底」排好。
        /// 有未解析的格子（职业拿不准的奥秘）时缺省，界面不写数。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub possible_count: Option<i64>,
    }
}

/// `GraveCardVM.kind`：这张牌是怎么进墓地的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GraveKind {
    #[default]
    #[serde(rename = "died")]
    Died,
    #[serde(rename = "discarded")]
    Discarded,
    #[serde(rename = "milled")]
    Milled,
}

contract! {
    /// 墓地一条。
    pub struct GraveCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// 观测到的张数。本侧合计（`GraveVM.mine_total` / `opp_total`）缺省时只是下界——历史有缺口，
        /// 缺口里的阵亡 / 弃牌 / 磨牌没看到——渲染层这时不写「×N」
        pub count: i64,
        pub kind: GraveKind,
        /// 阵亡行的机制池标记（亡语 / 鱼人，按本侧机制池的牌判）；只给 died，有才写
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pool_marks: Option<Vec<crate::opp_panel::GravePoolKey>>,
    }
}

contract! {
    /// 墓地机制池里的一张牌。
    pub struct GravePoolCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
    }
}

contract! {
    /// 墓地机制池徽章（我方）：数量 + 前几张牌名供 title；cards 供专用列表。
    pub struct GravePoolBadgeVM {
        pub count: i64,
        pub names: Vec<String>,
        pub cards: Vec<GravePoolCardVM>,
    }
}

contract! {
    /// 一侧墓地的机制池统计（可复活 / 亡语 / 鱼人）。
    pub struct GravePoolsVM {
        pub resurrect: GravePoolBadgeVM,
        pub deathrattle: GravePoolBadgeVM,
        pub murloc: GravePoolBadgeVM,
        /// 区头要出的池徽章：数量 > 0 的池，按可复活 / 亡语 / 鱼人的顺序
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub badges: Option<Vec<crate::opp_panel::GravePoolKey>>,
    }
}

contract! {
    /// 墓地面板。
    pub struct GraveVM {
        pub mine: Vec<GraveCardVM>,
        pub opp: Vec<GraveCardVM>,
        /// 我方机制池统计（可复活 / 亡语 / 鱼人）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pools: Option<GravePoolsVM>,
        /// 对手墓地机制池（可复活 / 亡语 / 鱼人）；三池皆 0 时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_pools: Option<GravePoolsVM>,
        /// 我方墓地张数合计（区头「墓地 ×N」）。缺省 = 本局历史有缺口（客户端内重连 /
        /// 离场后重连 / 中途接入），合计不确定：渲染层只写「墓地」、逐行也不写张数
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mine_total: Option<i64>,
        /// 对手墓地张数合计；缺省含义同 `mine_total`
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_total: Option<i64>,
    }
}

contract! {
    /// 场上随从（入场序号 = 亡语触发顺序近似）。
    pub struct BoardMinionVM {
        /// 场上这只随从的实体编号
        pub entity_id: i64,
        /// Actual assembled text, or the offered half only; never a predicted combination.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssembleComponentVM>,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub play_index: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        /// 剩余生命 HEALTH−DAMAGE
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub taunt: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub divine_shield: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub poisonous: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub reborn: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub windfury: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stealth: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub frozen: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dormant: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub lifesteal: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub silenced: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub immune: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cant_attack: Option<bool>,
        /// 泰坦 / 古神已用技能数（泰坦 0–3，古神 0–4）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub titan_used: Option<i64>,
        /// 技能总数：只有古神写 4，缺省按泰坦的 3 显示
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub titan_max: Option<i64>,
        /// 身材「攻/血」，缺的一项留空（`/4`、`5/`）；两项都没有时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub atk_hp: Option<String>,
        /// 当前关键词 / 状态标签（实体标签覆盖之后的完整列表）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub keywords: Option<Vec<UiText>>,
    }
}

contract! {
    /// 场上随从入场序。
    pub struct BoardVM {
        pub mine: Vec<BoardMinionVM>,
        pub opp: Vec<BoardMinionVM>,
    }
}

contract! {
    /// 最小卡牌形状（弹层 / 列表通用）。
    pub struct CardLiteVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// Observed mana cost retained by a hand transformation. The art shows the printed cost.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub retained_cost: Option<i64>,
        /// Cost set by the generation effect for this specific result.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_cost: Option<i64>,
        /// Amount deducted from this recipient's card by the generation effect.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_discount: Option<i64>,
        /// 发现效果赋予该生成随从的属性值增益。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generation_stat_bonus: Option<[i64; 2]>,
        /// 压轴生成时记录的固定增益（先于后续手牌增益）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub finale_bonus: Option<[i64; 2]>,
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
        /// 调度展示牌 ZONE_POSITION；贴牌舞台按此对齐，缺省则按费用排
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        /// 抽牌池中剩余张数（仅 >1 时写出）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub copies: Option<i64>,
        /// 单卡命中率或拼装出现/选用率（万分比 0–10000，前端纯整型格式化）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub odds_bp: Option<u16>,
    }
}

/* ═════════════════════════ 场上持续物 ═════════════════════════ */

/// `EffectVM.kind`：武器 / 任务 / 地标 / 持续法术，以及已识别的永久、条件、临时玩家效果。
///
/// 玩家效果以公开附魔仍在场为准，打出来源卡本身不算生效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EffectKind {
    #[default]
    #[serde(rename = "weapon")]
    Weapon,
    /// 进入 SECRET 区的任务；进度与目标恒写出。
    #[serde(rename = "quest")]
    Quest,
    #[serde(rename = "location")]
    Location,
    /// 永久玩家效果；可叠加的同源效果的份数见 `stacks`。
    #[serde(rename = "permanent")]
    Permanent,
    /// 生效到触发条件用掉为止的玩家效果；按法术学派计份的（如 `BE_337`）在 `keywords` 里逐学派列份数。
    #[serde(rename = "conditional")]
    Conditional,
    /// 限时玩家效果；不推算剩余回合。
    #[serde(rename = "temporary")]
    Temporary,
    /// 留在 SECRET 区的持续法术原牌（`OBJECTIVE` 机制）；只转发日志报告的进度，不判定达成。
    #[serde(rename = "objective")]
    Objective,
}

contract! {
    /// 场上持续物的一行。武器 / 任务 / 地标 / 持续法术逐实体一行；同类别、同来源卡的玩家效果合并成一行，
    /// 按作用方归入 [`EffectsVM`] 的 `mine` / `opp`，双方都受影响时两侧各一行。
    pub struct EffectVM {
        /// Exact live entity; absent for aggregate rows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub entity_id: Option<i64>,
        /// Actual assembled text, or the offered half only; never a predicted combination.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssembleComponentVM>,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub kind: EffectKind,
        /// 同一玩家效果的生效份数；仅可叠加且多于一份时写出，不代表数值倍率。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stacks: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub progress: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub total: Option<i64>,
        /// 武器：当前耐久 = durability - damage
        #[serde(skip_serializing_if = "Option::is_none")]
        pub durability: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub damage: Option<i64>,
        /// 武器当前攻击
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        /// 地标：剩余冷却回合
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cooldown: Option<i64>,
        /// 地标：剩余使用次数（TAG_SCRIPT_DATA_NUM_1，>0 才有）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub uses: Option<i64>,
        /// 武器行右端的文案（剩余耐久 = 耐久 − 已受伤害，不低于 0）：有攻击时原样
        /// `攻/剩余耐久`（缺耐久只写攻）；只有耐久时 `overlay.weaponDurability{n}`（「耐久 {n}」）。非武器缺省
        /// 文案由 `UiText` 携带，只有耐久时的单位也由该文案提供。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub atk_durability: Option<UiText>,
        /// 任务已达成（进度 ≥ 目标且目标 > 0）；只写 true
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub done: Option<bool>,
        /// 致命倒计时警示（如死亡轮盘剩余 ≤ 2 回合）；只写 true
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub danger: Option<bool>,
        /// 实体当前的关键词与状态标签，只取日志明确给出的标签值。按法术学派计份的条件效果（如 `BE_337`）
        /// 改放逐学派的剩余份数（`overlay.schoolCharges`，未知学派排最后），不给总份数。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub keywords: Option<Vec<UiText>>,
    }
}

contract! {
    /// 场上持续物面板。
    pub struct EffectsVM {
        pub mine: Vec<EffectVM>,
        pub opp: Vec<EffectVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub void_mine: Option<SpecialZoneVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub void_opp: Option<SpecialZoneVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub godfrey_mine: Option<SpecialZoneVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub godfrey_opp: Option<SpecialZoneVM>,
    }
}
