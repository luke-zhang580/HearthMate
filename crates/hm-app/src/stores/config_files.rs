//! 用户可编辑的本地文件：配置文件读盘问题（读不了 / 不是合法 JSON / 有损读）、本地 meta 文件、
//! 卡库工作库的初值（随包与用户目录的衍生关系择优）与用户侧衍生关系缓存路径。

use super::*;

/// 用户可编辑配置文件在、却读不了（无权限、是目录、I/O 错误）时挂的存档问题：`detail` = 文件名，`error` 是读失败本身。
///
/// 这一次照常改用随包数据或缺省值；不挂的话与「没有这个文件」分不开，用户的覆盖文件静默失效。
pub(super) fn unreadable_config_issue(file_name: &str, error: &std::io::Error) -> StoreIssue {
    StoreIssue {
        store: hm_contract::types::StoreKind::Config,
        kind: hm_contract::types::StoreIssueKind::ReadError,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(file_name.to_string()),
        error: Some(hm_core::err_kind::io_error(error)),
    }
}

/// 用户可编辑配置文件读到了却不是合法 JSON（手改写坏）时挂的存档问题：
/// `detail` = `invalid-json: <文件名>: <解析错误原文>`。
///
/// 这一次照常改用随包数据或缺省值；界面按前缀换成本地化的一句，解析错误原文（英文、带行列）只进悬停。
pub(super) fn invalid_json_config_issue(file_name: &str, parse_error: &str) -> StoreIssue {
    StoreIssue {
        store: hm_contract::types::StoreKind::Config,
        kind: hm_contract::types::StoreIssueKind::Corrupt,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(format!(
            "{}: {file_name}: {parse_error}",
            hm_data::data_files::INVALID_JSON_DETAIL
        )),
        error: None,
    }
}

/// 用户可编辑配置文件不是 UTF-8 时挂的存档问题：`detail` = `invalid-utf8: <文件名>`。
///
/// 旧实现只写一行 warn：记事本另存 ANSI 的 `archetypes.json` 按 U+FFFD 替换后照常生效，
/// 原型名显示成「��」，状态页的存档问题一栏却是空的。
pub(super) fn lossy_config_issue(file_name: &str) -> StoreIssue {
    StoreIssue {
        store: hm_contract::types::StoreKind::Config,
        kind: hm_contract::types::StoreIssueKind::Corrupt,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(format!("{}: {file_name}", hm_data::fs::INVALID_UTF8_DETAIL)),
        error: None,
    }
}

/// 用户侧衍生关系缓存：`<userData>/cards/related-cards.json`（TS `relatedCardsJsonPaths(..)[0]`，
/// 也是 `refresh-related` 的落盘处，R2）。
pub(crate) fn user_related_file(paths: &StorePaths) -> PathBuf {
    paths.cards_cache.join(hm_data::data_files::RELATED_FILE)
}

/// 从本次启动读取的数据源配置与参考包建立工作库；发布快照直接从它复制。
pub(super) fn new_cards_db(
    paths: &StorePaths,
    sources: &DataSourceBases,
    pack: &hm_data::cards::firestone::FirestonePack,
) -> CardsDb {
    let mut cards = CardsDb::new(
        paths.cards_cache.clone(),
        CardsDbOptions {
            bundled_dir: Some(paths.bundled_data.clone()),
            // 卡表 / build 目录走覆盖文件里的镜像
            sources: sources.clone(),
            ..CardsDbOptions::default()
        },
    );
    // 全部合法候选按 mtime 择优：旧用户缓存不会永久遮蔽新版内置快照
    let related = hm_data::data_files::related_candidates(&paths.cards_cache, &paths.bundled_data);
    if let Some(data) = hm_data::cards::db::pick_newest_related(&related, Clock::System.now_ms()) {
        cards.set_related(data);
    }
    cards.load_firestone_pack(Some(pack));
    cards
}

/// 本地 meta 文件名（用户目录与随包数据目录同名）。
pub(super) const META_STATS_FILE: &str = "meta-stats.json";

/// 本地 meta 的用户文件与随包模板（[`hm_data::data_files::user_then_bundled`]），连同两份的文件签名。
pub(super) fn local_meta_files(
    paths: &StorePaths,
) -> (hm_data::data_files::UserThenBundled, String) {
    let files = hm_data::data_files::user_then_bundled(
        &paths.user_data,
        &paths.bundled_data,
        META_STATS_FILE,
    );
    let signature = hm_data::data_files::sources_signature(
        &paths.user_data,
        &paths.bundled_data,
        META_STATS_FILE,
    );
    (files, signature)
}

impl Stores {
    /// 重载本地 meta（用户目录优先、内置模板兜底）并抬版本号。
    ///
    /// TS `reloadLocalMetaStats`：云统计关闭、`refresh-cards`、`metaDemoMode` 改动三处调用。
    ///
    /// 已合并的云端条目在重载后重新套上（`constructed_loaded` 仍为 true，不会重拉）；
    /// 要退回纯本地先调 `MetaStatsDb::clear_external`。
    pub fn reload_local_meta(&self) {
        let (files, signature) = local_meta_files(&self.paths);
        self.issue_board.lock().note_config_read(
            META_STATS_FILE,
            files.user_lossy,
            files.user_invalid.as_deref(),
            files.user_error.as_ref(),
        );
        let sources: Vec<MetaStatsSource> = files
            .rows
            .into_iter()
            .map(|(label, json)| MetaStatsSource { label, json })
            .collect();
        self.cloud.replace_local_meta(&sources, &signature);
    }

    /// `metaDemoMode` 切换（`SideEffect::SyncMetaDemoMode`）；真变化才抬版本号。
    pub fn set_meta_demo_mode(&self, on: bool) -> bool {
        self.cloud.set_meta_demo_mode(on)
    }
}
