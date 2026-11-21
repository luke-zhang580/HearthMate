//! Fabled 卡组组合：这些成员共同加入起始牌库，不包括效果产生的后续衍生物。
//! 主源 HDT `CardIds.FabledGroups`（34.0，后续补丁保持同组）：
//! <https://github.com/HearthSim/Hearthstone-Deck-Tracker/commit/aac637aee04285c9deaa6dcf4f677050c032534e>
//! ID 对照随包 HSJSON 卡库；Broxigar 只带 First Portal，不能推测后续 Portal。

pub const FABLED_GROUPS: &[&[&str]] = &[
    &["TIME_619", "TIME_619t", "TIME_619t2"],  // Talanji
    &["TIME_020", "TIME_020t1", "TIME_020t2"], // Broxigar
    &["TIME_211", "TIME_211t1", "TIME_211t2"], // Azshara: the two locations
    &["TIME_609", "TIME_609t1", "TIME_609t2"], // Windrunners
    &["TIME_852", "TIME_852t1", "TIME_852t3"], // Sindragosa
    &["TIME_009", "TIME_009t1", "TIME_009t2"], // Gelbin
    &["TIME_890", "TIME_890t", "TIME_890t2"],  // Medivh
    &["TIME_875", "TIME_875t", "TIME_875t1"],  // Garona
    &["TIME_209", "TIME_209t", "TIME_209t2"],  // Muradin
    &[
        "TIME_005",
        "TIME_005t1",
        "TIME_005t2",
        "TIME_005t3",
        "TIME_005t4",
        "TIME_005t5",
        "TIME_005t6",
        "TIME_005t7",
        "TIME_005t8",
        "TIME_005t9",
    ], // Rafaam
    &["TIME_850", "TIME_850t", "TIME_850t1"],  // Blood Fighters
];

pub(crate) fn murozond_bundles() -> impl Iterator<Item = &'static [&'static str]> {
    // Firestone 19.3.2 excludes Garona and Broxigar from Murozond's battlecry.
    FABLED_GROUPS
        .iter()
        .copied()
        .filter(|group| !matches!(group[0], "TIME_875" | "TIME_020"))
}
