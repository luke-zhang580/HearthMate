//! 对局类型（炉石 `GameType` 枚举名，如 `GT_RANKED`）、赛制（`FormatType` 枚举名，如 `FT_STANDARD`）与判定谓词。
//!
//! 对局记录、VM 与设置里的 `gameType` / `formatType` 字段**仍是字符串**（与既有
//! `matches.json` 逐字节一致，序列化形态不变）；这里把下表各处的 `"GT_*"` / `"FT_*"` 字面量
//! 与「是不是战棋」这类判断收成一份。纯函数、无 IO：宿主经 `hm_core::game_type` 重导出，`hm-ui` 直接调。
//! 下表之外还有按 `FT_*` 字面量比较或换算的地方没并进来：`hm-data/cloud/parse.rs`（`FT_WILD`）、
//! `hm-data/matches/store.rs`（`FT_UNKNOWN`）、`hm-app/ipc/data.rs`（赛制 → 卡组码格式号）、
//! `hm-app/stores.rs` 的 `constructed_input_for_record`（卡组码格式号 → `FT_WILD` / `FT_STANDARD`）、
//! `hm-ui/pages/matches/detail.rs`（滤掉 `FT_UNKNOWN`）。
//!
//! 下表路径都相对 `crates/`、省去 `src/`。
//!
//! | 判定 | 口径 | 原先的副本 |
//! | --- | --- | --- |
//! | [`is_battlegrounds_type`](crate::game_type::is_battlegrounds_type) | `GT_BATTLEGROUNDS` 前缀（单人 / 双人 / 好友 / 未来变体） | `hm-core/{log/power,bg/session,tracker/model}.rs`、`hm-data/matches/record.rs`、`hm-ui/pages/matches/store.rs::is_bg_type`，外加 `hm-data/matches/pending.rs` / `hm-data/cloud/{orchestrate,parse}.rs` 内联 |
//! | [`is_battlegrounds_duo`](crate::game_type::is_battlegrounds_duo) | 含 `BATTLEGROUNDS_DUO` | `hm-core/bg/session.rs::bg_is_duo`、`hm-ui/pages/matches/store.rs::is_duo_type`，外加 `hm-core/tracker/{mod,constructed}.rs` 内联 |
//! | [`is_arena_type`](crate::game_type::is_arena_type) | `GT_ARENA` / `GT_UNDERGROUND_ARENA` | `hm-core/tracker/{mod,constructed}.rs`、`hm-data/{arena/runs,cloud/parse}.rs`、`hm-ui/app/mod.rs::is_arena_game_type` |
//! | [`is_mercenaries_type`](crate::game_type::is_mercenaries_type) | `GT_MERCENARIES` 前缀 | `hm-core/tracker/model.rs` |
//! | [`is_deckless_type`](crate::game_type::is_deckless_type) | 战棋全部变体 + 佣兵（不用玩家构筑卡组的模式） | 新增 |
//! | [`FormatType`](crate::game_type::FormatType) | `FT_*` 字面量 | `hm-core/tracker/secrets.rs`、`hm-data/matches/{view,pending}.rs` 内联 |

/// 代码里按名字判断过的对局类型（其余取值原样留在字符串里，不强制归类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameType {
    /// `GT_RANKED`
    Ranked,
    /// `GT_CASUAL`
    Casual,
    /// `GT_VS_FRIEND`（好友对战）
    VsFriend,
    /// `GT_VS_AI`（练习）
    VsAi,
    /// `GT_TUTORIAL`
    Tutorial,
    /// `GT_ARENA`
    Arena,
    /// `GT_UNDERGROUND_ARENA`（地下竞技场）
    UndergroundArena,
    /// `GT_TAVERNBRAWL`（乱斗）
    TavernBrawl,
    /// `GT_BATTLEGROUNDS`
    Battlegrounds,
    /// `GT_BATTLEGROUNDS_FRIENDLY`
    BattlegroundsFriendly,
    /// `GT_BATTLEGROUNDS_DUO`
    BattlegroundsDuo,
    /// `GT_BATTLEGROUNDS_DUO_FRIENDLY`
    BattlegroundsDuoFriendly,
}

impl GameType {
    /// 全部已登记取值（`parse` 的查找表）。
    pub const ALL: [GameType; 12] = [
        GameType::Ranked,
        GameType::Casual,
        GameType::VsFriend,
        GameType::VsAi,
        GameType::Tutorial,
        GameType::Arena,
        GameType::UndergroundArena,
        GameType::TavernBrawl,
        GameType::Battlegrounds,
        GameType::BattlegroundsFriendly,
        GameType::BattlegroundsDuo,
        GameType::BattlegroundsDuoFriendly,
    ];

    /// 日志 / 契约里的字面量。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            GameType::Ranked => "GT_RANKED",
            GameType::Casual => "GT_CASUAL",
            GameType::VsFriend => "GT_VS_FRIEND",
            GameType::VsAi => "GT_VS_AI",
            GameType::Tutorial => "GT_TUTORIAL",
            GameType::Arena => "GT_ARENA",
            GameType::UndergroundArena => "GT_UNDERGROUND_ARENA",
            GameType::TavernBrawl => "GT_TAVERNBRAWL",
            GameType::Battlegrounds => "GT_BATTLEGROUNDS",
            GameType::BattlegroundsFriendly => "GT_BATTLEGROUNDS_FRIENDLY",
            GameType::BattlegroundsDuo => "GT_BATTLEGROUNDS_DUO",
            GameType::BattlegroundsDuoFriendly => "GT_BATTLEGROUNDS_DUO_FRIENDLY",
        }
    }

    /// 字面量 → 枚举；未登记的取值返回 `None`（区分大小写，与日志一致）。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.as_str() == raw)
    }

    /// `Option<&str>` 版的 [`Self::parse`]，便于直接喂 `record.game_type.as_deref()`。缺省与未登记的取值都回
    /// `None`，要区分缺省的先判 `Option` 再 [`Self::parse`]。
    #[must_use]
    pub fn of(game_type: Option<&str>) -> Option<Self> {
        game_type.and_then(Self::parse)
    }

    /// 该字符串是否恰为本取值。
    #[must_use]
    pub fn is(self, game_type: Option<&str>) -> bool {
        game_type == Some(self.as_str())
    }
}

/// 炉石的构筑赛制（日志 `FormatType`）。`FT_UNKNOWN` 与其余取值不登记，`parse` 得 `None`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormatType {
    /// `FT_STANDARD`
    Standard,
    /// `FT_WILD`
    Wild,
    /// `FT_CLASSIC`（经典）
    Classic,
    /// `FT_TWIST`（幻变，已退役）
    Twist,
}

impl FormatType {
    /// 全部已登记取值（`parse` 的查找表）。
    pub const ALL: [FormatType; 4] = [
        FormatType::Standard,
        FormatType::Wild,
        FormatType::Classic,
        FormatType::Twist,
    ];

    /// 日志 / 契约里的字面量。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            FormatType::Standard => "FT_STANDARD",
            FormatType::Wild => "FT_WILD",
            FormatType::Classic => "FT_CLASSIC",
            FormatType::Twist => "FT_TWIST",
        }
    }

    /// 字面量 → 枚举；未登记的取值返回 `None`（区分大小写，与日志一致）。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == raw)
    }

    /// `Option<&str>` 版的 [`Self::parse`]，便于直接喂 `record.format_type.as_deref()`。
    ///
    /// 缺省（`None`）与未登记的取值（如 `FT_UNKNOWN`）都回 `None`，分不出来；要把缺省单独处理的（例如缺省按标准、
    /// 未知赛制不算）先判 `Option` 再 [`Self::parse`]。
    #[must_use]
    pub fn of(format_type: Option<&str>) -> Option<Self> {
        format_type.and_then(Self::parse)
    }

    /// 该字符串是否恰为本取值。
    #[must_use]
    pub fn is(self, format_type: Option<&str>) -> bool {
        format_type == Some(self.as_str())
    }
}

/// 是否战棋类对局：覆盖全部战棋变体。
#[must_use]
pub fn is_battlegrounds_type(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.starts_with("GT_BATTLEGROUNDS"))
}

/// 本局是否双人战棋（Duo，含好友 Duo）。
#[must_use]
pub fn is_battlegrounds_duo(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.contains("BATTLEGROUNDS_DUO"))
}

/// 构筑双人模式（37.0 新增 `GT_HEARTHSTONE_DUOS_RANDOMS` = 14 / `GT_HEARTHSTONE_DUOS_TEAMS` = 15）。
///
/// 解析器把数值写法统一成名字；尚未支持，只做兜底（不记战绩、告警行提示），与战棋双人（`GT_BATTLEGROUNDS_DUO*`）无关。
#[must_use]
pub fn is_constructed_duos(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.starts_with("GT_HEARTHSTONE_DUOS"))
}

/// 竞技场（含地下竞技场）。
#[must_use]
pub fn is_arena_type(game_type: Option<&str>) -> bool {
    GameType::Arena.is(game_type) || GameType::UndergroundArena.is(game_type)
}

/// 佣兵战纪（日志不可完整跟踪，见 `hm_core::tracker::model::unsupported_game_mode`）。
#[must_use]
pub fn is_mercenaries_type(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.starts_with("GT_MERCENARIES"))
}

/// 不使用玩家构筑卡组的模式：战棋全部变体、佣兵。
///
/// 这类对局排队不写 Decks.log，追踪器手上的「当前卡组」只是上一局构筑留下的，落库时
/// `deckCode` / `deckName` 必须为空；读侧（卡组战绩 / 卡组库统计）也按它排除已落库的旧记录，
/// 否则战棋「前四记 WON」会算进那副构筑卡组的胜负。
///
/// 竞技场（选牌卡组经 `Starting Arena Game With Deck` 排队）、乱斗（`drop_stale_brawl_deck`
/// 另有守卫）、练习 / 好友对战都用真实卡组，不在此列；缺 `gameType` 的旧记录判不出，也不算。
#[must_use]
pub fn is_deckless_type(game_type: Option<&str>) -> bool {
    is_battlegrounds_type(game_type) || is_mercenaries_type(game_type)
}

/// 适合按对手原型归类的对局：构筑 PvP——天梯、休闲、好友对战。
///
/// 竞技场 / 乱斗 / 练习 / 战棋里对手的牌不来自任何构筑原型：不判定、不回填、不进对阵矩阵。
/// 缺 `gameType` 的旧记录同样不算（判不出是不是构筑）。
#[must_use]
pub fn is_archetype_eligible(game_type: Option<&str>) -> bool {
    matches!(
        GameType::of(game_type),
        Some(GameType::Ranked | GameType::Casual | GameType::VsFriend)
    )
}

/// 能叫出对手原型名字的对局：上面的构筑 PvP，且是标准赛制（原型库只覆盖标准环境）。
#[must_use]
pub fn archetype_names_apply(game_type: Option<&str>, format_type: Option<&str>) -> bool {
    is_archetype_eligible(game_type) && FormatType::Standard.is(format_type)
}

#[cfg(test)]
mod tests {
    use super::{
        archetype_names_apply, is_archetype_eligible, is_arena_type, is_battlegrounds_duo,
        is_battlegrounds_type, is_deckless_type, is_mercenaries_type, FormatType, GameType,
    };

    /// 只有战棋与佣兵算「不用构筑卡组」；竞技场 / 乱斗 / 构筑 / 缺类型的旧记录都不算。
    #[test]
    fn deckless_types_are_battlegrounds_and_mercenaries_only() {
        for gt in [
            "GT_BATTLEGROUNDS",
            "GT_BATTLEGROUNDS_FRIENDLY",
            "GT_BATTLEGROUNDS_DUO",
            "GT_BATTLEGROUNDS_DUO_FRIENDLY",
            "GT_MERCENARIES_PVP",
        ] {
            assert!(is_deckless_type(Some(gt)), "{gt}");
        }
        for gt in [
            "GT_RANKED",
            "GT_CASUAL",
            "GT_VS_FRIEND",
            "GT_ARENA",
            "GT_UNDERGROUND_ARENA",
            "GT_TAVERNBRAWL",
            "GT_VS_AI",
        ] {
            assert!(!is_deckless_type(Some(gt)), "{gt} 用的是真实卡组");
        }
        assert!(
            !is_deckless_type(None),
            "缺 gameType 的旧记录判不出，不排除"
        );
    }

    /// 只有构筑 PvP 进原型统计。
    #[test]
    fn archetype_eligibility_is_constructed_pvp_only() {
        for gt in ["GT_RANKED", "GT_CASUAL", "GT_VS_FRIEND"] {
            assert!(is_archetype_eligible(Some(gt)), "{gt}");
        }
        for gt in [
            "GT_ARENA",
            "GT_UNDERGROUND_ARENA",
            "GT_TAVERNBRAWL",
            "GT_VS_AI",
            "GT_BATTLEGROUNDS",
            "GT_BATTLEGROUNDS_DUO",
            "GT_MERCENARIES_PVP",
        ] {
            assert!(!is_archetype_eligible(Some(gt)), "{gt}");
        }
        assert!(!is_archetype_eligible(None), "缺 gameType 的旧记录不判");
    }

    #[test]
    fn archetype_names_need_standard_constructed_pvp() {
        assert!(archetype_names_apply(
            Some("GT_RANKED"),
            Some("FT_STANDARD")
        ));
        assert!(archetype_names_apply(
            Some("GT_VS_FRIEND"),
            Some("FT_STANDARD")
        ));
        for ft in [Some("FT_WILD"), Some("FT_CLASSIC"), Some("FT_TWIST"), None] {
            assert!(!archetype_names_apply(Some("GT_RANKED"), ft), "{ft:?}");
        }
        assert!(!archetype_names_apply(
            Some("GT_ARENA"),
            Some("FT_STANDARD")
        ));
        assert!(!archetype_names_apply(None, Some("FT_STANDARD")));
    }

    #[test]
    fn literals_round_trip() {
        for g in GameType::ALL {
            assert_eq!(GameType::parse(g.as_str()), Some(g));
            assert!(g.is(Some(g.as_str())));
        }
        assert_eq!(GameType::parse("gt_ranked"), None, "区分大小写");
        assert_eq!(GameType::of(None), None);
        assert_eq!(GameType::of(Some("GT_MERCENARIES_PVP")), None);
    }

    #[test]
    fn format_literals_round_trip() {
        for f in FormatType::ALL {
            assert_eq!(FormatType::parse(f.as_str()), Some(f));
            assert!(f.is(Some(f.as_str())));
        }
        assert_eq!(FormatType::parse("ft_standard"), None, "区分大小写");
        assert_eq!(FormatType::parse("FT_UNKNOWN"), None);
        assert_eq!(FormatType::of(None), None);
        assert!(!FormatType::Standard.is(None));
        assert!(!FormatType::Wild.is(Some("FT_STANDARD")));
    }

    #[test]
    fn predicates_keep_prefix_semantics() {
        assert!(is_battlegrounds_type(Some("GT_BATTLEGROUNDS_DUO_FRIENDLY")));
        assert!(is_battlegrounds_type(Some("GT_BATTLEGROUNDS_FUTURE")));
        assert!(!is_battlegrounds_type(Some("GT_RANKED")));
        assert!(!is_battlegrounds_type(None));
        assert!(is_battlegrounds_duo(Some("GT_BATTLEGROUNDS_DUO")));
        assert!(is_battlegrounds_duo(Some("GT_BATTLEGROUNDS_DUO_FRIENDLY")));
        assert!(!is_battlegrounds_duo(Some("GT_BATTLEGROUNDS")));
        assert!(super::is_constructed_duos(Some(
            "GT_HEARTHSTONE_DUOS_TEAMS"
        )));
        assert!(!super::is_constructed_duos(Some("GT_BATTLEGROUNDS_DUO")));
        assert!(!is_battlegrounds_type(Some("GT_HEARTHSTONE_DUOS_RANDOMS")));
        assert!(is_arena_type(Some("GT_ARENA")));
        assert!(is_arena_type(Some("GT_UNDERGROUND_ARENA")));
        assert!(!is_arena_type(Some("GT_ARENA_AI")));
        assert!(!is_arena_type(None));
        assert!(is_mercenaries_type(Some("GT_MERCENARIES_PVP")));
        assert!(!is_mercenaries_type(Some("GT_RANKED")));
    }
}
