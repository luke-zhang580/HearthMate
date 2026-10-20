//! 战绩分页与渲染缓存共用的顺序；内部由后向前展示，游标绑定同一修订。

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchSort {
    #[default]
    Newest,
    Oldest,
    Longest,
    Shortest,
    MostTurns,
    FewestTurns,
}

#[derive(Debug)]
pub struct MatchSortKey<'a> {
    pub ts: i64,
    pub duration: i64,
    pub turns: i64,
    pub key: &'a str,
}

impl MatchSort {
    pub const ALL: [Self; 6] = [
        Self::Newest,
        Self::Oldest,
        Self::Longest,
        Self::Shortest,
        Self::MostTurns,
        Self::FewestTurns,
    ];

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.as_str() == key)
            .unwrap_or_default()
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Oldest => "oldest",
            Self::Longest => "longest",
            Self::Shortest => "shortest",
            Self::MostTurns => "mostTurns",
            Self::FewestTurns => "fewestTurns",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::Newest
    }

    /// 最高展示优先级排在末尾。未知时长在两种时长排序中都最后显示。
    pub fn compare(self, a: MatchSortKey<'_>, b: MatchSortKey<'_>) -> Ordering {
        let order = match self {
            Self::Newest => a.ts.cmp(&b.ts),
            Self::Oldest => b.ts.cmp(&a.ts),
            Self::Longest | Self::Shortest => {
                (a.duration > 0).cmp(&(b.duration > 0)).then_with(|| {
                    if self == Self::Longest {
                        a.duration.cmp(&b.duration)
                    } else {
                        b.duration.cmp(&a.duration)
                    }
                })
            }
            Self::MostTurns => a.turns.cmp(&b.turns),
            Self::FewestTurns => b.turns.cmp(&a.turns),
        };
        order
            .then_with(|| a.ts.cmp(&b.ts))
            .then_with(|| a.key.cmp(b.key))
    }
}
