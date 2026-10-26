//! 清除已知对局的身份，不用可回拨的墙钟判定未知对局是否该丢弃。
//! 仅保存去重所需的摘要，不保留出牌、时间线、备注或玩家名原文。
//! 身份随 pending 的清除事务 / 备份换代；累计保留，不能按数量裁剪后让旧日志复活。

use std::collections::BTreeMap;

use hm_core::types::MatchRecord;
use serde::{Deserialize, Serialize};

use super::record::{collision_family_prefix, match_record_key};

/// 已清除对局的紧凑身份集合。字段私有，只有领域服务可从实际删除的记录构造。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatchupClearBoundary {
    v: u8,
    /// 旧构建只有时间边界，无法反推出已删除的来源；迁移时原样保留该限制。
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
        let legacy = self.key.starts_with("legacy:");
        if legacy && self.key == incoming.key {
            return true;
        }
        if incoming.key.starts_with("legacy:") {
            return false;
        }
        // 同一完整来源键允许日志重新锚定日期；碰撞族 / legacy 升级仍须 ±30 秒。
        if self.key != incoming.key && self.ts.abs_diff(incoming.ts) > 30_000 {
            return false;
        }
        self.result == incoming.result
            && self.turns == incoming.turns
            && self.fields[..if legacy { 6 } else { 7 }]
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
    pub(crate) fn new(legacy_through: Option<i64>) -> Self {
        Self {
            v: 1,
            legacy_through,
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
        if self
            .legacy_through
            .is_some_and(|through| record.ts <= through)
        {
            return true;
        }
        let incoming = ClearedIdentity::from_record(record);
        let family = incoming.family();
        self.matches
            .get(&family)
            .is_some_and(|rows| rows.iter().any(|r| r.matches(&incoming)))
            // legacy 升级最多检查 ±30 秒覆盖的三个桶，不扫描所有历史身份。
            || (incoming.key.starts_with("source:") && (-1..=1).any(|offset| {
                self.matches.get(&format!("legacy:{}", record.ts.div_euclid(30_000) + offset))
                    .is_some_and(|rows| rows.iter().any(|r| r.matches(&incoming)))
            }))
    }

    pub(crate) fn valid(&self) -> bool {
        self.v == 1
            && self.legacy_through.is_none_or(|n| n >= 0)
            && self.matches.iter().all(|(family, rows)| {
                !rows.is_empty()
                    && rows
                        .iter()
                        .all(|row| row.valid() && row.family() == *family)
                    && rows.windows(2).all(|pair| pair[0] < pair[1])
            })
    }
}
