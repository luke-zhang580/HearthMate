//! `src/main/collate.ts` 的机械翻译：仓库唯一的两种定序口径。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `compareCardName`（`new Intl.Collator(['zh-Hans-CN','zh'])`） | [`compare_card_name`] |
//! | `compareKey`（码点序） | [`compare_key`] |
//!
//! `Intl.Collator` 背后就是 ICU；Rust 侧用 `icu_collator`（ICU4X）以 `zh-Hans-CN` 取同一套
//! CLDR 定序数据。两者在随包 zhCN 卡库快照的全部 24796 个不重复卡名上逐对一致
//! （验证方式：Node 按 `Intl.Collator` 排好序后，断言该序列在 ICU4X 下单调不降）。
//!
//! **为什么不能用码点序**：金标里 165 对「费用相同、只能由卡名定序」的相邻卡中
//! 约一半在码点序下会反过来（如「法术反制」vs「寒冰护体」）——中文按拼音、
//! 码点序按 Unicode 块，两者无关。

use icu_collator::{options::CollatorOptions, Collator, CollatorBorrowed};
use std::cmp::Ordering;
use std::sync::OnceLock;

/// 进程级单例。构造 `Collator` 要解析 CLDR 数据，逐次新建会把排序变成热点。
///
/// 数据随 `compiled_data` 静态编入，构造不该失败；真失败了也不 panic
/// （规格 §5：运行期路径不 unwrap），回落码点序 —— UI 顺序会不对，但不崩。
fn collator() -> Option<&'static CollatorBorrowed<'static>> {
    static CELL: OnceLock<Option<CollatorBorrowed<'static>>> = OnceLock::new();
    CELL.get_or_init(|| {
        let prefs = icu_locale_core::locale!("zh-Hans-CN").into();
        Collator::try_new(prefs, CollatorOptions::default()).ok()
    })
    .as_ref()
}

/// 卡名统一定序器（Han 按拼音，拉丁字母按字母序）。
#[must_use]
pub fn compare_card_name(a: &str, b: &str) -> Ordering {
    match collator() {
        Some(c) => c.compare(a, b),
        None => a.cmp(b),
    }
}

/// 键序定序器：cardId / race / school 等 ASCII 键按码点序，不受系统 locale 影响。
///
/// TS：`a < b ? -1 : a > b ? 1 : 0` —— JS 的 `<` 是 UTF-16 码元序。Rust 的 `str` 比较是
/// UTF-8 字节序；两者只在 U+E000–U+FFFF 与增补平面混排时不同，键都是 ASCII，不受影响。
#[must_use]
pub fn compare_key(a: &str, b: &str) -> Ordering {
    a.cmp(b)
}

#[cfg(test)]
mod tests {
    use super::{compare_card_name, compare_key};
    use std::cmp::Ordering;

    /// 与 Node `Intl.Collator(['zh-Hans-CN','zh'])` 对齐的抽样（取自金标里码点序会排反的实例）。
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
    fn keys_follow_code_points() {
        assert_eq!(compare_key("ARCANE", "FIRE"), Ordering::Less);
        assert_eq!(compare_key("b", "C"), Ordering::Greater);
        assert_eq!(compare_key("x", "x"), Ordering::Equal);
    }
}
