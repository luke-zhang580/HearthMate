//! 客户端卡表未表达的选秀限制。下次更新卡表时对照官方名单重新核定。
//! https://hearthstone.blizzard.com/en-us/news/24323167/3722-patch-notes
//! https://us.forums.blizzard.com/en/hearthstone/t/bans-what-and-where/151289

fn verified(build: Option<i64>) -> bool {
    matches!(build, Some(260_263 | 260_747))
}

// 锋线铁裔禁用，其余 35 张从所有职业的选秀中移除。只降权的 VAC_514、BE_285 仍可选。
const REMOVED: [&str; 36] = [
    "BE_996",
    "VAC_958",
    "WW_003",
    "WW_376",
    "TIME_048",
    "WORK_040",
    "TIME_049",
    "EX1_162",
    "NEW1_023",
    "WW_398",
    "WW_900",
    "VAC_938",
    "TTN_732",
    "EX1_082",
    "TTN_734",
    "GVG_103",
    "TIME_101",
    "EX1_507",
    "END_035",
    "VAC_441",
    "TTN_924",
    "VAC_439",
    "TIME_050",
    "LOOT_137",
    "WON_351",
    "TIME_054",
    "TIME_061",
    "EX1_043",
    "TIME_055",
    "TIME_EVENT_997",
    "END_017",
    "TIME_103",
    "TIME_024",
    "WW_359",
    "WW_440",
    "TIME_063",
];

pub(super) fn draft_excludes(build: Option<i64>, base: &str, class: Option<&str>) -> bool {
    if !verified(build) {
        return false;
    }
    // 蹩脚海盗的历史选秀统计沿用 CFM_325，当前核心印次为 CORE_WON_351。
    if base == "CFM_325" || REMOVED.contains(&base) {
        return true;
    }
    let Some(class) = class else {
        return false;
    };
    match base {
        "WW_025" | "WW_397" | "WW_428" | "TTN_479" | "VAC_442" | "DEEP_034" => {
            !matches!(class, "mage" | "shaman")
        }
        "WW_435" | "WW_351" | "LOE_039" => class != "hunter",
        "YOG_514" => !matches!(class, "rogue" | "shaman" | "warlock"),
        "KAR_062" => !matches!(class, "druid" | "priest"),
        "TLC_EVENT_400" => !matches!(class, "deathknight" | "hunter"),
        "TTN_723" => !matches!(class, "hunter" | "rogue"),
        "TIME_064" => !matches!(class, "deathknight" | "hunter" | "shaman"),
        // 公告仅称非武器职业，按本季各职业独立选牌样本复核。
        "CS3_022" | "GIL_534" => matches!(class, "druid" | "mage" | "priest" | "warlock"),
        _ => false,
    }
}
