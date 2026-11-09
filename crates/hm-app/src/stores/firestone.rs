//! 本机 Firestone 参考包：从用户缓存与随包快照按版本和提取时间择优。
//! 安装目录刷新成功后立即换入卡库；包内云端点在下一次启动构造云服务时读取。

use super::*;

/// 从用户缓存与随包候选中按版本、同版本提取时间择优；全部无效时用空包。
/// 卡库与启动时云端点装配共用这一包。
pub(super) fn firestone_pack(paths: &StorePaths) -> hm_data::cards::firestone::FirestonePack {
    hm_data::cards::firestone::pick_best_firestone_pack(
        &hm_data::data_files::firestone_pack_candidates(&paths.cards_cache, &paths.bundled_data),
    )
}

/// 本机 Firestone 包刷新结论。诊断文本包含版本或已检查路径，可直接写启动日志。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirestoneRefreshOutcome {
    Updated {
        version: String,
        related_sources: usize,
        groups: usize,
    },
    Skipped(String),
    Failed(String),
}

impl FirestoneRefreshOutcome {
    #[must_use]
    pub fn updated(&self) -> bool {
        matches!(self, Self::Updated { .. })
    }
}

impl Stores {
    /// 从当前 Windows 用户的 Overwolf 扩展目录刷新 Firestone 包。
    ///
    /// 发现与 JS 解包先在临时值上完成；结构校验、劣化闸门、原子写全部通过后，才同时
    /// 替换工作卡库和只读快照。云端点与 Electron 一致：写进包，下一次启动重建云服务。
    pub fn refresh_firestone_pack_from_install(&self) -> FirestoneRefreshOutcome {
        match hm_data::cards::firestone::find_local_firestone() {
            Ok(install) => self.apply_firestone_install(&install),
            Err(error) => FirestoneRefreshOutcome::Skipped(error.to_string()),
        }
    }

    /// 平台无关的候选根入口，供合成安装目录测试。
    #[cfg(test)]
    pub fn refresh_firestone_pack_from_roots(&self, roots: &[PathBuf]) -> FirestoneRefreshOutcome {
        match hm_data::cards::firestone::discover_firestone_in_roots(roots) {
            Ok(install) => self.apply_firestone_install(&install),
            Err(error) => FirestoneRefreshOutcome::Skipped(error.to_string()),
        }
    }

    pub(super) fn apply_firestone_install(
        &self,
        install: &hm_data::cards::firestone::FirestoneInstall,
    ) -> FirestoneRefreshOutcome {
        use hm_data::cards::firestone::{
            compare_firestone_version, extract_firestone_pack_from_install, is_valid_firestone_pack,
        };
        use hm_data::fs::{write_json_atomic, AtomicWriteOptions};

        let current = firestone_pack(&self.paths);
        if !compare_firestone_version(&install.version, &current.version).is_gt() {
            return FirestoneRefreshOutcome::Skipped(format!(
                "local Firestone {} is not newer than active pack {}",
                install.version, current.version
            ));
        }
        let extracted = match extract_firestone_pack_from_install(install) {
            Ok(pack) => pack,
            Err(error) => return FirestoneRefreshOutcome::Failed(error.to_string()),
        };
        let value = match serde_json::to_value(&extracted) {
            Ok(value) => value,
            Err(error) => {
                return FirestoneRefreshOutcome::Failed(format!(
                    "Firestone pack serialization failed: {error}"
                ))
            }
        };
        if !is_valid_firestone_pack(&value) {
            return FirestoneRefreshOutcome::Failed(format!(
                "Firestone pack {} failed structural validation",
                extracted.version
            ));
        }
        let next_count = hm_data::cards::db::firestone_pack_entry_count(Some(&extracted));
        let current_count = hm_data::cards::db::firestone_pack_entry_count(Some(&current));
        if let Some(reason) = hm_data::cards::db::snapshot_regression(
            "firestone pack",
            next_count,
            current_count,
            hm_data::cards::db::SNAPSHOT_MIN_RATIO,
        ) {
            return FirestoneRefreshOutcome::Failed(format!(
                "{reason} (local version {})",
                install.version
            ));
        }

        let destination = self
            .paths
            .cards_cache
            .join(hm_data::data_files::FIRESTONE_PACK_FILE);
        if let Err(error) = write_json_atomic(
            &destination,
            &extracted,
            None,
            AtomicWriteOptions::durable(),
        ) {
            return FirestoneRefreshOutcome::Failed(format!(
                "persist {} failed: {error}",
                destination.display()
            ));
        }

        self.cards.apply_firestone_pack(&extracted);
        self.refresh_cards_snapshot();
        FirestoneRefreshOutcome::Updated {
            version: extracted.version,
            related_sources: extracted.related.len(),
            groups: extracted.groups.len(),
        }
    }
}
