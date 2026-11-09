//! 定序器。
//!
//! 仓库只有两种定序口径：
//! - 卡名：[`crate::collate::compare_card_name`]，`zh-Hans-CN` 整理（汉字按拼音）；
//! - 键（cardId / race / school）：[`crate::collate::compare_key`]，码点序，不随 locale 漂移。
//!
//! 卡名序进入 VM（战棋随从池、英雄行、商店、三连提示、墓地、场上持续物等），
//! 因此是契约的一部分；更换定序规则会改变金标中的列表顺序。
//!
//! 实现使用 ICU4X 的 `zh-Hans-CN` 默认整理。`CollatorBorrowed<'static>` 借用编译进
//! 二进制的静态数据，`Send + Sync`，经 `OnceLock` 全局复用；初始化失败时退到码点序。

use core::cmp::Ordering;
use std::sync::OnceLock;

use icu_collator::{options::CollatorOptions, CollatorBorrowed, CollatorPreferences};

static CARD_NAME_COLLATOR: OnceLock<Option<CollatorBorrowed<'static>>> = OnceLock::new();

fn card_name_collator() -> Option<&'static CollatorBorrowed<'static>> {
    CARD_NAME_COLLATOR
        .get_or_init(|| {
            let prefs: CollatorPreferences = icu_locale_core::locale!("zh-Hans-CN").into();
            // 运行期不 unwrap：数据缺失（自定义 data provider 裁剪过）时退到码点序，
            // 顺序会退化但不至于整个进程挂掉。
            CollatorBorrowed::try_new(prefs, CollatorOptions::default()).ok()
        })
        .as_ref()
}

/// 卡名定序：汉字按拼音，拉丁字母仍是字母序。
#[must_use]
pub fn compare_card_name(a: &str, b: &str) -> Ordering {
    match card_name_collator() {
        Some(collator) => collator.compare(a, b),
        None => compare_key(a, b),
    }
}

/// 键定序：按 Unicode 码点，不受系统 locale 影响。
///
/// `str` 的默认序就是码点序；本仓库的键（cardId / race / spellSchool）全是 ASCII。
#[must_use]
pub fn compare_key(a: &str, b: &str) -> Ordering {
    a.cmp(b)
}

#[cfg(test)]
mod tests {
    use super::{compare_card_name, compare_key};
    use core::cmp::Ordering;

    /// 拼音序：「拔」(bá) < 「爆」(bào) < 「催」(cuī)，而码点序是「催」< 「拔」< 「爆」。
    /// 取自 `fixtures/golden/power/battlegrounds-*/vm.json` 的 `bgPool.tiers[0]`。
    #[test]
    fn card_names_sort_by_pinyin_not_codepoint() {
        let mut names = vec!["催眠机器人", "爆裂飓风", "拔线机"];
        names.sort_by(|a, b| compare_card_name(a, b));
        assert_eq!(names, vec!["拔线机", "爆裂飓风", "催眠机器人"]);

        let mut by_codepoint = vec!["催眠机器人", "爆裂飓风", "拔线机"];
        by_codepoint.sort_by(|a, b| compare_key(a, b));
        assert_ne!(
            by_codepoint, names,
            "码点序与拼音序必须不同，否则这条用例没意义"
        );
    }

    /// 金标 tier-1 的前九名逐条锁住。
    #[test]
    fn golden_pool_tier1_prefix_order() {
        let want = [
            "拔线机",
            "爆裂飓风",
            "催眠机器人",
            "夺金健将",
            "厄运先知",
            "愤怒编织者",
            "腐皮豺狼人",
            "复活的骑兵",
            "过路旅客",
        ];
        let mut got = want;
        got.sort_by(|a, b| compare_key(a, b)); // 先打散成码点序
        got.sort_by(|a, b| compare_card_name(a, b));
        assert_eq!(got, want);
    }

    #[test]
    fn keys_sort_by_code_point() {
        assert_eq!(compare_key("BEAST", "MURLOC"), Ordering::Less);
        assert_eq!(compare_key("MURLOC", "MURLOC"), Ordering::Equal);
        assert_eq!(compare_key("NAGA", "MECH"), Ordering::Greater);
    }

    /// 取自构筑 VM 金标里「码点序会排反」的抽样：拼音序与码点序相反的几对，逐对锁住。
    #[test]
    fn card_names_follow_pinyin_not_code_points() {
        for (a, b) in [
            ("法术反制", "寒冰护体"),
            ("黑暗的龙骑士", "火炮长"),
            ("钩手拖曳", "抛石鱼人"),
            ("牛头人战士", "亡灵随从"),
            ("亡灵随从", "Stonehill Defender"),
            ("背刺", "UNK_1"),
            ("魔网枢纽", "私藏魔杖"),
        ] {
            assert_eq!(compare_card_name(a, b), Ordering::Less, "{a} 应排在 {b} 前");
            assert_eq!(compare_card_name(b, a), Ordering::Greater);
        }
        assert_eq!(compare_card_name("同名", "同名"), Ordering::Equal);
        // 拉丁字母走字母序而非码点序：'b' < 'C'
        assert_eq!(compare_card_name("banana", "Cherry"), Ordering::Less);
    }

    #[test]
    fn keys_follow_code_points_for_ascii_keys() {
        assert_eq!(compare_key("ARCANE", "FIRE"), Ordering::Less);
        assert_eq!(compare_key("b", "C"), Ordering::Greater);
        assert_eq!(compare_key("x", "x"), Ordering::Equal);
    }

    /// 组卡器草稿排序（`deck_rules::sort_draft`，费用 → 卡名）注入本模块的卡名比较器后，
    /// 同费段与卡组页 / 悬浮层的 Rust VM 行同序；hm-ui 注入 `Intl.Collator(['zh-Hans-CN','zh'])` 应得同一结果。
    #[test]
    fn builder_draft_sort_follows_card_name_collation() {
        use hm_contract::deck_rules::{sort_draft, DraftCard};
        let card = |name: &str, cost: i64| DraftCard {
            name: name.to_string(),
            cost,
            ..DraftCard::default()
        };
        let names =
            |cards: &[DraftCard]| -> Vec<String> { cards.iter().map(|c| c.name.clone()).collect() };
        let mut same_cost = [
            card("Stonehill Defender", 3),
            card("催眠机器人", 3),
            card("爆裂飓风", 3),
            card("亡灵随从", 3),
            card("拔线机", 3),
        ];
        let original = same_cost.clone();
        sort_draft(&mut same_cost, compare_card_name);
        assert_eq!(
            names(&same_cost),
            [
                "拔线机",
                "爆裂飓风",
                "催眠机器人",
                "亡灵随从",
                "Stonehill Defender"
            ]
        );
        // 费用仍是第一键：1 费拉丁名排在 2 费汉字名前
        let mut mixed = [
            card("厄运先知", 2),
            card("Zap", 1),
            card("夺金健将", 2),
            card("愤怒编织者", 2),
        ];
        sort_draft(&mut mixed, compare_card_name);
        assert_eq!(names(&mixed), ["Zap", "夺金健将", "厄运先知", "愤怒编织者"]);
        // 反证：码点序排出来不同，这组输入确实能区分两种口径
        let mut by_code_point = original;
        sort_draft(&mut by_code_point, compare_key);
        assert_ne!(names(&by_code_point), names(&same_cost));
    }
}
