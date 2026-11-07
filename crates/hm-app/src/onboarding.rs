//! 首启引导的宿主 VM 与「普通 / 专家」模式补丁：本体已下沉到 [`hm_domain::onboarding`]，模式补丁拆到
//! [`hm_domain::ui_mode`]（WP-2C W3 / P3-1，外审 A1 / A2）。这里是垫片——`crate::onboarding::…` 与
//! `hm_app::onboarding::{ui_mode_show_patch, UI_MODE_SHOW_KEYS, NORMAL_MODULE_OFF, ui_mode_counter_modes, …}`
//! 路径不变。
//!
//! 留在这里的只有走真实 `SettingsStore` 落盘的引导开关用例：hm-domain 不认识 `SettingsStore`、也不许碰文件系统。

pub use hm_domain::onboarding::*;
pub use hm_domain::ui_mode::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{StatusFlags, StatusInput};
    use crate::status_page::StatusPageSettings;
    use hm_core::types::{CardsDbStatus, CardsDbVM, GameVM, HsVM, OnboardToggleVM, OnboardingVM};
    use serde_json::json;

    fn healthy_hs() -> HsVM {
        HsVM {
            hs_path: Some("C:\\Hearthstone".into()),
            logs_dir: Some("C:\\Hearthstone\\Logs".into()),
            process_running: true,
            ..HsVM::default()
        }
    }

    fn ready_db() -> CardsDbVM {
        CardsDbVM {
            status: CardsDbStatus::Ready,
            locale: "zhCN".into(),
            count: 9000,
            ..CardsDbVM::default()
        }
    }

    fn vm(
        hs: &HsVM,
        db: &CardsDbVM,
        game: &GameVM,
        flags: StatusFlags,
        s: &StatusPageSettings,
    ) -> OnboardingVM {
        onboarding_vm(
            &StatusInput {
                hs,
                cards_db: db,
                game,
                flags,
                cloud_degraded: false,
                archetypes_stale: false,
                archetypes_patch: None,
                has_arena_match: false,
                client_config_error: None,
            },
            s,
        )
    }

    /// 外审 U4：新装默认值不变（两项都开）；引导里切换写 `{ <key>: on }`，走设置写入路径后设置值变了、
    /// 引导开关随之变，只动被切换的那一项，重读盘仍是新值。
    #[test]
    fn toggling_a_privacy_switch_writes_the_setting() {
        use crate::secrets::FileStore;
        use crate::settings::{sanitize_settings_patch, SettingsStore};
        let dir = tempfile::tempdir().expect("临时目录");
        let open = || {
            SettingsStore::load(
                dir.path().join("settings.json"),
                Box::new(FileStore::in_dir(dir.path())),
                1_700_000_000_000,
            )
        };
        let (hs, db, game) = (healthy_hs(), ready_db(), GameVM::default());
        let toggles = |store: &SettingsStore| {
            vm(
                &hs,
                &db,
                &game,
                StatusFlags::from_settings(store),
                &StatusPageSettings::from_settings(store),
            )
            .toggles
        };
        let ons = |ts: &[OnboardToggleVM]| ts.iter().map(|t| t.on).collect::<Vec<_>>();
        let mut store = open();
        let fresh = toggles(&store);
        assert_eq!(
            ons(&fresh),
            [true, true],
            "新装默认值不变：内存读取与云统计都开"
        );
        let memory = fresh.first().expect("内存读取开关");
        assert_eq!(memory.patch(false), json!({ "memoryReaderEnabled": false }));
        store
            .set(&sanitize_settings_patch(&memory.patch(false)))
            .expect("写盘");
        assert!(!store.flag("memoryReaderEnabled"));
        let after = toggles(&store);
        assert_eq!(ons(&after), [false, true], "只动被切换的那一项");
        assert!(!open().flag("memoryReaderEnabled"), "已落盘");
        let cloud = after.get(1).expect("云统计开关");
        store
            .set(&sanitize_settings_patch(&cloud.patch(false)))
            .expect("写盘");
        store
            .set(&sanitize_settings_patch(&memory.patch(true)))
            .expect("写盘");
        assert_eq!(ons(&toggles(&store)), [true, false]);
        assert!(!store.flag("cloudStatsEnabled"));
    }
}
