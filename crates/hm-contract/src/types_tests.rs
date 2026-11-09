use super::*;

/// 语言标签：`zh` 开头（不分大小写）是中文，其余非空标签按英文，空串取出厂语言；四种写法逐个对上。
#[test]
fn lang_from_tag_and_codes() {
    for (tag, want) in [
        ("zh-CN", Lang::ZhCn),
        ("ZH_cn.UTF-8", Lang::ZhCn),
        ("zh-Hant-TW", Lang::ZhCn),
        ("zhCN", Lang::ZhCn),
        ("", Lang::ZhCn),
        ("en-US", Lang::EnUs),
        ("en", Lang::EnUs),
        ("enUS", Lang::EnUs),
        ("fr-FR", Lang::EnUs),
        ("z", Lang::EnUs),
        ("中文", Lang::EnUs),
    ] {
        assert_eq!(Lang::from_tag(tag), want, "{tag:?}");
    }
    assert_eq!(Lang::default(), Lang::ZhCn);
    for (lang, codes) in [
        (Lang::ZhCn, ["zh-CN", "zhCN", "zh_CN", "zh"]),
        (Lang::EnUs, ["en-US", "enUS", "en_US", "en"]),
    ] {
        assert_eq!(
            [
                lang.tag(),
                lang.card_locale(),
                lang.official_locale(),
                lang.short()
            ],
            codes
        );
        assert_eq!(serde_json::to_value(lang).expect("序列化"), lang.tag());
        assert_eq!(Lang::from_tag(lang.tag()), lang);
        assert_eq!(Lang::from_tag(lang.card_locale()), lang);
    }
}

/// 职业分表的职业码就是线上小写名的大写；全职业表没有职业码。
#[test]
fn arena_stat_context_class_code() {
    use ArenaStatContext as C;
    assert_eq!(C::Global.class_code(), None);
    for ctx in [
        C::Deathknight,
        C::Demonhunter,
        C::Druid,
        C::Hunter,
        C::Mage,
        C::Paladin,
        C::Priest,
        C::Rogue,
        C::Shaman,
        C::Warlock,
        C::Warrior,
    ] {
        let wire = serde_json::to_value(ctx).expect("序列化");
        let wire = wire.as_str().expect("线上是字符串");
        assert_eq!(ctx.class_code(), Some(wire.to_ascii_uppercase().as_str()));
    }
}
#[test]
fn replay_entity_ids_are_required_but_zero_remains_representable() {
    fn check<T: serde::Serialize + serde::de::DeserializeOwned + Default>() {
        let value = serde_json::to_value(T::default()).expect("serialize default");
        assert_eq!(value["entityId"], 0);
        let mut missing = value.clone();
        missing.as_object_mut().unwrap().remove("entityId");
        assert!(serde_json::from_value::<T>(missing).is_err());
        let mut null = value.clone();
        null["entityId"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<T>(null).is_err());
        assert!(serde_json::from_value::<T>(value).is_ok());
    }
    check::<OppHandCardVM>();
    check::<BoardMinionVM>();
    check::<DiscoverCardVM>();
}
