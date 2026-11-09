//! 清除已知对局的身份，不用可回拨的墙钟判定未知对局是否该丢弃。
//! 仅保存去重所需的摘要，不保留出牌、时间线、备注或玩家名原文。
//! 身份随 pending 的清除事务 / 备份换代；累计保留，不能按数量裁剪后让旧日志复活。

use std::collections::BTreeMap;

use hm_contract::types::MatchRecord;
use serde::{Deserialize, Serialize};

use super::record::{collision_family_prefix, match_record_key};

/// 已清除对局的紧凑身份集合。字段私有，只有领域服务可从实际删除的记录构造。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatchupClearBoundary {
    v: u8,
    /// 旧构建从时间边界迁来的下限。本构建恒写 `null`、只收 `null`：旧构建写的非负下限由读取方整份留底后
    /// 按空队列重建（[`Self::written_by_older_build`]），其余非 null 值判非法，读取方拒写并保留原件。
    legacy_through: Option<i64>,
    matches: BTreeMap<String, Vec<ClearedIdentity>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearedIdentity {
    key: String,
    ts: i64,
    result: String,
    turns: i64,
    /// 与 same_stable_source_match 相同的可选字段；SHA-256 避免保留玩家名 / 卡组码原文。
    fields: [Option<String>; 7],
}

impl ClearedIdentity {
    fn from_record(record: &MatchRecord) -> Self {
        Self {
            key: match_record_key(record),
            ts: record.ts,
            result: record.result.clone(),
            turns: record.turns,
            fields: [
                &record.game_type,
                &record.format_type,
                &record.my_class,
                &record.opp_class,
                &record.opp_name,
                &record.deck_code,
                &record.bg_hero_card_id,
            ]
            .map(|field| {
                field
                    .as_ref()
                    .map(|s| hm_core::util::sha256_hex(s.as_bytes()))
            }),
        }
    }

    fn family(&self) -> String {
        let Some(source) = self.key.strip_prefix("source:") else {
            return format!("legacy:{}", self.ts.div_euclid(30_000));
        };
        // 碰撞键已失去原始来源，但保留了同一族的摘要前缀。
        if let Some(rest) = source.strip_prefix("collision:v2:") {
            if let Some((root, fingerprint)) = rest.split_once(':') {
                if is_hash(root, 16) && is_hash(fingerprint, 64) {
                    return format!("collision:v2:{root}:");
                }
            }
        }
        collision_family_prefix(source)
    }

    fn matches(&self, incoming: &Self) -> bool {
        // 没有来源键的身份只认同一个 `legacy:` 键：时刻相近、字段相容不足以把别的记录认作已清除。
        if self.key.starts_with("legacy:") || incoming.key.starts_with("legacy:") {
            return self.key == incoming.key;
        }
        // 同一完整来源键允许日志重新锚定日期；碰撞族仍须 ±30 秒。
        if self.key != incoming.key && self.ts.abs_diff(incoming.ts) > 30_000 {
            return false;
        }
        self.result == incoming.result
            && self.turns == incoming.turns
            && self
                .fields
                .iter()
                .zip(&incoming.fields)
                .all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                })
    }

    fn valid(&self) -> bool {
        let key_ok = self.key.strip_prefix("legacy:").map_or_else(
            || {
                self.key
                    .strip_prefix("source:")
                    .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= 128)
            },
            |hash| is_hash(hash, 64),
        );
        key_ok
            && self.turns >= 0
            && matches!(self.result.as_str(), "WON" | "LOST" | "TIED")
            && self.fields.iter().flatten().all(|s| is_hash(s, 64))
    }
}

fn is_hash(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl CatchupClearBoundary {
    pub(crate) fn new() -> Self {
        Self {
            v: 1,
            legacy_through: None,
            matches: BTreeMap::new(),
        }
    }

    pub(crate) fn remember(&mut self, record: &MatchRecord) {
        let identity = ClearedIdentity::from_record(record);
        let family = self.matches.entry(identity.family()).or_default();
        if let Err(index) = family.binary_search(&identity) {
            family.insert(index, identity);
        }
    }

    pub(crate) fn contains(&self, record: &MatchRecord) -> bool {
        let incoming = ClearedIdentity::from_record(record);
        self.matches
            .get(&incoming.family())
            .is_some_and(|rows| rows.iter().any(|r| r.matches(&incoming)))
    }

    pub(crate) fn valid(&self) -> bool {
        self.legacy_through.is_none() && self.identities_valid()
    }

    /// 旧构建写的集合：身份本身合法，只是带着本构建不再认的时间下限（旧构建只认 `null` 或非负数）。
    pub(crate) fn written_by_older_build(&self) -> bool {
        self.legacy_through.is_some_and(|through| through >= 0) && self.identities_valid()
    }

    fn identities_valid(&self) -> bool {
        self.v == 1
            && self.matches.iter().all(|(family, rows)| {
                !rows.is_empty()
                    && rows
                        .iter()
                        .all(|row| row.valid() && row.family() == *family)
                    && rows.windows(2).all(|pair| pair[0] < pair[1])
            })
    }
}
