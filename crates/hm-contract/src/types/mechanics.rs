//! 卡牌机制标记：`TrackedMechanic` 的变体表（宏在父模块）与按同一值域的字符串解码。

use super::*;

/* ═════════════════════════ 卡牌机制标记 ═════════════════════════ */

// xtask i18n-audit 按源码文本从下面逐行的 serde rename 读 `marker.*` 文案键的值域，调用处保持这种写法。
tracked_mechanics! {
    /// 手牌与衍生牌的机制；值域覆盖当前构筑关键词，内部动画 / 触发标签不属于显示机制。
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
    pub enum TrackedMechanic {
        #[serde(rename = "TAUNT")]
        Taunt,
        #[serde(rename = "DEATHRATTLE")]
        Deathrattle,
        #[serde(rename = "DIVINE_SHIELD")]
        DivineShield,
        #[serde(rename = "POISONOUS")]
        Poisonous,
        #[serde(rename = "LIFESTEAL")]
        Lifesteal,
        #[serde(rename = "RUSH")]
        Rush,
        #[serde(rename = "CHARGE")]
        Charge,
        #[serde(rename = "STEALTH")]
        Stealth,
        #[serde(rename = "SECRET")]
        Secret,
        #[serde(rename = "REBORN")]
        Reborn,
        #[serde(rename = "WINDFURY")]
        Windfury,
        #[serde(rename = "DISCOVER")]
        Discover,
        #[serde(rename = "OVERLOAD")]
        Overload,
        #[serde(rename = "COMBO")]
        Combo,
        #[serde(rename = "OUTCAST")]
        Outcast,
        #[serde(rename = "FORGE")]
        Forge,
        #[serde(rename = "TRADEABLE")]
        Tradeable,
        #[serde(rename = "TITAN")]
        Titan,
        #[serde(rename = "BATTLECRY")]
        Battlecry,
        #[serde(rename = "CHOOSE_ONE")]
        ChooseOne,
        #[serde(rename = "INSPIRE")]
        Inspire,
        #[serde(rename = "OVERHEAL")]
        Overheal,
        #[serde(rename = "SPELLPOWER")]
        SpellDamage,
        #[serde(rename = "CANT_ATTACK")]
        CantAttack,
        #[serde(rename = "HONORABLE_KILL")]
        HonorableKill,
        #[serde(rename = "FRENZY")]
        Frenzy,
        #[serde(rename = "ELUSIVE")]
        Elusive,
        #[serde(rename = "MAGNETIC")]
        Magnetic,
        #[serde(rename = "ECHO")]
        Echo,
        #[serde(rename = "FREEZE")]
        Freeze,
        #[serde(rename = "COLOSSAL")]
        Colossal,
        #[serde(rename = "ENRAGED")]
        Enrage,
        #[serde(rename = "START_OF_GAME_KEYWORD")]
        StartOfGame,
        #[serde(rename = "INFUSE")]
        Infuse,
        #[serde(rename = "TWINSPELL")]
        Twinspell,
        #[serde(rename = "EXCAVATE")]
        Excavate,
        #[serde(rename = "QUICKDRAW")]
        Quickdraw,
        #[serde(rename = "CORRUPT")]
        Corrupt,
        #[serde(rename = "CORRUPTED_CARD")]
        Corrupted,
        #[serde(rename = "SIDE_QUEST")]
        SideQuest,
        #[serde(rename = "QUEST")]
        Quest,
        #[serde(rename = "SILENCE")]
        Silence,
        #[serde(rename = "STARSHIP_PIECE")]
        StarshipPiece,
        #[serde(rename = "SPELLBURST")]
        Spellburst,
        #[serde(rename = "GIGANTIFY")]
        Gigantify,
        #[serde(rename = "MINIATURIZE")]
        Miniaturize,
        #[serde(rename = "MANATHIRST")]
        Manathirst,
        #[serde(rename = "DREDGE")]
        Dredge,
        #[serde(rename = "OVERKILL")]
        Overkill,
        #[serde(rename = "MEGA_WINDFURY")]
        MegaWindfury,
        #[serde(rename = "REWIND")]
        Rewind,
        #[serde(rename = "KINDRED")]
        Kindred,
        #[serde(rename = "HERALD")]
        Herald,
        #[serde(rename = "FINALE")]
        Finale,
        #[serde(rename = "QUESTLINE")]
        Questline,
        #[serde(rename = "FABLED")]
        Fabled,
        #[serde(rename = "FABLED_PLUS")]
        FabledPlus,
        #[serde(rename = "PREPARE")]
        Prepare,
        #[serde(rename = "TOURIST")]
        Tourist,
        #[serde(rename = "SHATTER")]
        Shatter,
        #[serde(rename = "CASTS_WHEN_DRAWN")]
        WhenDrawn,
        #[serde(rename = "DORMANT")]
        Dormant,
        #[serde(rename = "IMMUNE")]
        Immune,
        #[serde(rename = "IMMUNE_WHILE_ATTACKING")]
        ImmuneWhileAttacking,
        #[serde(rename = "ADAPT")]
        Adapt,
        #[serde(rename = "RECRUIT")]
        Recruit,
        #[serde(rename = "IMBUE")]
        Imbue,
        #[serde(rename = "ASSEMBLE")]
        Assemble,
        #[serde(rename = "INVOKE")]
        Invoke,
    }
}

// 同一份值域用于字符串解码，避免为每个枚举分支生成重复的 WASM 错误路径。
impl<'de> Deserialize<'de> for TrackedMechanic {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MechanicVisitor;
        impl serde::de::Visitor<'_> for MechanicVisitor {
            type Value = TrackedMechanic;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a supported card mechanic")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                TRACKED_MECHANICS
                    .into_iter()
                    .find(|m| m.as_str() == value)
                    .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Str(value), &self))
            }
        }
        deserializer.deserialize_str(MechanicVisitor)
    }
}
