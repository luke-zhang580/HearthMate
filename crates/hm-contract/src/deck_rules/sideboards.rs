//! 千变机甲的构筑模块白名单与完整性；只影响游戏规则提示，不阻断草稿编码。

use super::{
    card_class_conflicts, is_black_empire_old_god, known_rarity, main_old_gods, max_copies,
    DraftCard, BUILDER_FORMAT_STANDARD,
};
use crate::ipc::DeckSideboardCard;

pub const ETC_DBF: i64 = 90749;
pub const KING_DBF: i64 = 125998;
pub const BEATRIX_DBF: i64 = 126621;

/// 只开放有明确官方元数据语义的四种主人。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideboardKind {
    Etc,
    Zilliax,
    King,
    Beatrix,
}

#[must_use]
pub fn sideboard_kind(owner: &DraftCard) -> Option<SideboardKind> {
    let rule = owner.construction.as_ref()?.sideboard.as_ref()?;
    let (kind, max, subset, ignores, exclusive) = match owner.dbf_id {
        ETC_DBF => (SideboardKind::Etc, 3, None, false, false),
        ZILLIAX_DBF => (
            SideboardKind::Zilliax,
            3,
            Some("zilliax-modules"),
            false,
            false,
        ),
        KING_DBF => (
            SideboardKind::King,
            3,
            Some("non-hunter-beast"),
            true,
            false,
        ),
        BEATRIX_DBF => (
            SideboardKind::Beatrix,
            1,
            Some("2-cost-minions"),
            false,
            true,
        ),
        _ => return None,
    };
    (rule.max_sideboard_cards == max
        && rule.sideboard_subset.as_deref() == subset
        && rule.sideboard_ignores_class == ignores
        && rule.sideboard_cards_count_as_max == exclusive)
        .then_some(kind)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideboardIssue {
    Unknown,
    Candidate,
    Format,
    Class,
    Banned,
    Full,
    Copies,
    OldGodLimit,
    Exclusive,
    MoveMain,
    Runes,
    Incomplete,
}

impl SideboardIssue {
    #[must_use]
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Unknown => "builder.sideboardUnknown",
            Self::Candidate => "builder.sideboardCandidate",
            Self::Format => "builder.formatConflict",
            Self::Class => "builder.classConflict",
            Self::Banned => "builder.sideboardBanned",
            Self::Full => "builder.sideboardFull",
            Self::Copies => "builder.copiesCap",
            Self::OldGodLimit => "builder.oldGodLimit",
            Self::Exclusive | Self::MoveMain => "builder.sideboardExclusive",
            Self::Runes => "builder.runeConflict",
            Self::Incomplete => "builder.sideboardNotFull",
        }
    }
}

/// 官方组卡器按双方 `[id] + copyOfCardId` 的交集识别重印，不把 cardId 前缀当规则。
#[must_use]
pub fn same_deck_card(a: &DraftCard, b: &DraftCard) -> bool {
    if a.dbf_id == b.dbf_id {
        return true;
    }
    let a_ids = a
        .construction
        .as_ref()
        .map(|c| c.copy_of_card_ids.as_slice())
        .unwrap_or(&[]);
    let b_ids = b
        .construction
        .as_ref()
        .map(|c| c.copy_of_card_ids.as_slice())
        .unwrap_or(&[]);
    a_ids.contains(&b.dbf_id)
        || b_ids.contains(&a.dbf_id)
        || a_ids.iter().any(|id| b_ids.contains(id))
}

fn side_card<'a>(row: &DeckSideboardCard, details: &'a [DraftCard]) -> Option<&'a DraftCard> {
    details.iter().find(|c| c.dbf_id == row.card)
}

fn band_old_gods<'a>(
    main: &[DraftCard],
    rows: &'a [DeckSideboardCard],
) -> impl Iterator<Item = i64> + 'a {
    let has_band = main
        .iter()
        .any(|card| card.dbf_id == ETC_DBF && card.count > 0);
    rows.iter()
        .filter(move |row| {
            has_band && row.owner == ETC_DBF && row.count > 0 && is_black_empire_old_god(row.card)
        })
        .map(|row| row.card)
}

/// 构筑张数上限对主牌库与乐队经理精英牛头人酋长的备牌区合并生效；单卡同名份数另行校验。
#[must_use]
pub fn old_god_limit_exceeded(main: &[DraftCard], rows: &[DeckSideboardCard]) -> bool {
    let mut gods = main_old_gods(main).chain(band_old_gods(main, rows));
    gods.next().is_some_and(|first| gods.any(|id| id != first))
}

/// 候选池准入；当前牌组的份数、符文与容量由下方统一检查。
pub fn sideboard_candidate(
    owner: &DraftCard,
    card: &DraftCard,
    hero: &str,
    format: i64,
) -> Result<(), SideboardIssue> {
    let kind = sideboard_kind(owner).ok_or(SideboardIssue::Unknown)?;
    if kind == SideboardKind::Zilliax {
        return zilliax_module(card.dbf_id)
            .map(|_| ())
            .ok_or(SideboardIssue::Candidate);
    }
    let facts = card.construction.as_ref().ok_or(SideboardIssue::Unknown)?;
    if facts.banned_from_sideboard {
        return Err(SideboardIssue::Banned);
    }
    if card.deck_eligible != Some(true) {
        return Err(SideboardIssue::Candidate);
    }
    if card.has_format_conflict(format) {
        return Err(SideboardIssue::Format);
    }
    if format == BUILDER_FORMAT_STANDARD && card.standard_legal.is_none() {
        return Err(SideboardIssue::Unknown);
    }
    let want_hero = hero.trim().to_uppercase();
    if kind != SideboardKind::King
        && !want_hero.is_empty()
        && card_class_conflicts(card, &want_hero)
    {
        return Err(SideboardIssue::Class);
    }
    if kind == SideboardKind::Beatrix
        && (card.cost != 2 || card.card_type.as_deref() != Some("MINION"))
    {
        return Err(SideboardIssue::Candidate);
    }
    if kind == SideboardKind::King
        && (card.card_type.as_deref() != Some("MINION")
            || !facts.primary_beast
            || card.card_class.as_deref() == Some("HUNTER")
            || card
                .classes
                .as_ref()
                .is_some_and(|v| v.iter().any(|c| c == "HUNTER")))
    {
        return Err(SideboardIssue::Candidate);
    }
    Ok(())
}

pub fn sideboard_copy_issue(
    main: &[DraftCard],
    rows: &[DeckSideboardCard],
    details: &[DraftCard],
    card: &DraftCard,
    adding_owner: Option<i64>,
) -> Option<SideboardIssue> {
    let main_count: i64 = main
        .iter()
        .filter(|c| c.count > 0 && same_deck_card(c, card))
        .fold(0_i64, |total, c| total.saturating_add(c.count));
    let matches_row = |r: &DeckSideboardCard| {
        r.card == card.dbf_id
            || card
                .construction
                .as_ref()
                .is_some_and(|c| c.copy_of_card_ids.contains(&r.card))
            || side_card(r, details).is_some_and(|c| same_deck_card(c, card))
    };
    let side_count: i64 = rows
        .iter()
        .filter(|r| r.count > 0 && matches_row(r))
        .fold(0_i64, |total, r| total.saturating_add(r.count));
    let exclusive = rows
        .iter()
        .any(|r| r.count > 0 && r.owner == BEATRIX_DBF && matches_row(r));
    if exclusive {
        return Some(SideboardIssue::Exclusive);
    }
    if adding_owner == Some(BEATRIX_DBF) {
        if side_count > 0 {
            return Some(SideboardIssue::Exclusive);
        }
        if main_count > 0 {
            return Some(SideboardIssue::MoveMain);
        }
    } else if main_count.saturating_add(side_count)
        >= max_copies(known_rarity(card.dbf_id, card.rarity.as_deref()))
    {
        return Some(SideboardIssue::Copies);
    }
    if is_black_empire_old_god(card.dbf_id)
        && adding_owner.is_none_or(|owner| owner == ETC_DBF)
        && (band_old_gods(main, rows).any(|id| id != card.dbf_id)
            || (adding_owner == Some(ETC_DBF) && main_old_gods(main).any(|id| id != card.dbf_id)))
    {
        return Some(SideboardIssue::OldGodLimit);
    }
    None
}

pub fn sideboard_can_add(
    main: &[DraftCard],
    rows: &[DeckSideboardCard],
    details: &[DraftCard],
    owner_id: i64,
    card: &DraftCard,
    hero: &str,
    format: i64,
) -> Result<(), SideboardIssue> {
    let owner = main
        .iter()
        .find(|c| c.dbf_id == owner_id)
        .ok_or(SideboardIssue::Unknown)?;
    sideboard_candidate(owner, card, hero, format)?;
    let cap = owner
        .construction
        .as_ref()
        .and_then(|c| c.sideboard.as_ref())
        .map_or(0, |r| r.max_sideboard_cards);
    if rows
        .iter()
        .filter(|r| r.owner == owner_id && r.count > 0)
        .fold(0_i64, |total, r| total.saturating_add(r.count))
        >= cap
    {
        return Err(SideboardIssue::Full);
    }
    if hero.trim().eq_ignore_ascii_case("DEATHKNIGHT") {
        let mut all = main.to_vec();
        all.extend(
            rows.iter()
                .filter(|r| r.count > 0)
                .filter_map(|r| side_card(r, details))
                .cloned(),
        );
        all.push(card.clone());
        let runes = super::draft_runes(&all);
        if runes
            .blood
            .saturating_add(runes.frost)
            .saturating_add(runes.unholy)
            > 3
        {
            return Err(SideboardIssue::Runes);
        }
    }
    sideboard_copy_issue(main, rows, details, card, Some(owner_id)).map_or(Ok(()), Err)
}

/// 已有分组校验与添加使用同一准入和份数口径；导入不合法组仍可编辑/保存为草稿。
pub fn sideboard_group_issue(
    main: &[DraftCard],
    rows: &[DeckSideboardCard],
    details: &[DraftCard],
    owner_id: i64,
    hero: &str,
    format: i64,
) -> Option<SideboardIssue> {
    let owner = main.iter().find(|c| c.dbf_id == owner_id)?;
    let kind = match sideboard_kind(owner) {
        Some(kind) => kind,
        None => return Some(SideboardIssue::Unknown),
    };
    if kind == SideboardKind::Zilliax {
        return (!zilliax_complete(rows)).then_some(SideboardIssue::Incomplete);
    }
    let mut old_god_conflict = false;
    for row in rows.iter().filter(|r| r.owner == owner_id) {
        if row.count <= 0 {
            return Some(SideboardIssue::Copies);
        }
        let Some(card) = side_card(row, details) else {
            return Some(SideboardIssue::Unknown);
        };
        if let Err(issue) = sideboard_candidate(owner, card, hero, format) {
            return Some(issue);
        }
        let mut remaining = rows.to_vec();
        let at = remaining
            .iter()
            .position(|r| r.owner == owner_id && r.card == row.card && r.count > 0)?;
        remaining[at].count -= 1;
        remaining.retain(|r| r.count > 0);
        match sideboard_copy_issue(main, &remaining, details, card, Some(owner_id)) {
            Some(SideboardIssue::OldGodLimit) => old_god_conflict = true,
            Some(issue) => return Some(issue),
            None => {}
        }
    }
    if hero.trim().eq_ignore_ascii_case("DEATHKNIGHT") {
        let mut all = main.to_vec();
        all.extend(
            rows.iter()
                .filter(|r| r.count > 0)
                .filter_map(|r| side_card(r, details))
                .cloned(),
        );
        let runes = super::draft_runes(&all);
        if runes
            .blood
            .saturating_add(runes.frost)
            .saturating_add(runes.unholy)
            > 3
        {
            return Some(SideboardIssue::Runes);
        }
    }
    let count: i64 = rows
        .iter()
        .filter(|r| r.owner == owner_id && r.count > 0)
        .fold(0_i64, |total, r| total.saturating_add(r.count));
    let cap = owner
        .construction
        .as_ref()?
        .sideboard
        .as_ref()?
        .max_sideboard_cards;
    if count > cap {
        Some(SideboardIssue::Full)
    } else if count < cap {
        Some(SideboardIssue::Incomplete)
    } else {
        old_god_conflict.then_some(SideboardIssue::OldGodLimit)
    }
}

/// 奇利亚斯豪华版 3000 型的主牌 dbfId。
pub const ZILLIAX_DBF: i64 = 102983;
pub const ZILLIAX_CARD_ID: &str = "TOY_330";

/// 官方 `zilliaxMod=true` 卡牌响应中的功能或外观模块。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZilliaxModule {
    pub dbf_id: i64,
    pub card_id: &'static str,
    pub cosmetic: bool,
}

/// 模块仅接受这份官方白名单；关联卡中还有其他衍生物，不能全部作为可选模块。
pub const ZILLIAX_MODULES: [ZilliaxModule; 16] = [
    ZilliaxModule {
        dbf_id: 104944,
        card_id: "TOY_330t92",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104945,
        card_id: "TOY_330t93",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104946,
        card_id: "TOY_330t94",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104947,
        card_id: "TOY_330t95",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104948,
        card_id: "TOY_330t96",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104949,
        card_id: "TOY_330t97",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104950,
        card_id: "TOY_330t98",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 104951,
        card_id: "TOY_330t99",
        cosmetic: false,
    },
    ZilliaxModule {
        dbf_id: 110440,
        card_id: "TOY_330t5",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 110441,
        card_id: "TOY_330t6",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 110442,
        card_id: "TOY_330t7",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 110443,
        card_id: "TOY_330t8",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 110444,
        card_id: "TOY_330t9",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 110445,
        card_id: "TOY_330t10",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 110446,
        card_id: "TOY_330t11",
        cosmetic: true,
    },
    ZilliaxModule {
        dbf_id: 112530,
        card_id: "TOY_330t12",
        cosmetic: true,
    },
];

/// 查找可选模块；未知 dbfId 不作为合法模块。
#[must_use]
pub fn zilliax_module(dbf: i64) -> Option<&'static ZilliaxModule> {
    ZILLIAX_MODULES.iter().find(|module| module.dbf_id == dbf)
}

/// 两个不同功能模块加一个外观模块，每种一份；其他主牌的备牌区不影响此判定。
#[must_use]
pub fn zilliax_complete(sideboards: &[DeckSideboardCard]) -> bool {
    let mut seen = 0_u16;
    let mut functional = 0;
    let mut cosmetic = 0;
    for row in sideboards.iter().filter(|row| row.owner == ZILLIAX_DBF) {
        if row.count != 1 {
            return false;
        }
        let Some((index, module)) = ZILLIAX_MODULES
            .iter()
            .enumerate()
            .find(|(_, module)| module.dbf_id == row.card)
        else {
            return false;
        };
        let bit = 1_u16 << index;
        if seen & bit != 0 {
            return false;
        }
        seen |= bit;
        if module.cosmetic {
            cosmetic += 1;
        } else {
            functional += 1;
        }
    }
    functional == 2 && cosmetic == 1
}
