//! Decks.log 解析：排队进入对局时游戏会打印当前使用的套牌（含卡组码），
//! 这是「自动检测当前卡组」的数据来源（构筑 / 竞技场都适用）。
//! 在收藏界面编辑卡组点「完成」时会打印 `Finished Editing Deck`，用于收藏界面的卡组同步。
//! 登录时的 `Deck Contents Received` 产出 `trigger: 'library'`（不绑定当前卡组）。

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::time::split_log_line;

/// 卡组块由哪种日志行触发：排队进对局、收藏界面编辑完成、登录时的收藏列表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeckTrigger {
    Queue,
    Edit,
    Library,
}

/// 排队类型：区分竞技场开局码与构筑 / 决斗排队。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueueKind {
    Arena,
    Duels,
    Constructed,
}

/// Decks.log 里的一个卡组块；序列化字段名为 camelCase（`deckId` / `queueKind`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckBlock {
    pub name: String,
    pub deck_id: String,
    pub code: String,
    pub trigger: DeckTrigger,
    /// 仅 `queue`：区分竞技场开局码与构筑 / 决斗排队。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_kind: Option<QueueKind>,
    pub seq: i64,
}

impl DeckBlock {
    /// 收藏同步只接受有游戏 ID、名称和大小正常的卡组码的收藏块。
    #[must_use]
    pub fn collection_id(&self) -> Option<u64> {
        if self.trigger == DeckTrigger::Queue
            || self.name.is_empty()
            || self.name.len() > 2000
            || self.code.len() > crate::deckstring::MAX_DECKSTRING_CHARS
        {
            return None;
        }
        self.deck_id.parse::<u64>().ok().filter(|&id| id != 0)
    }
}

const QUEUE_TRIGGERS: [&str; 4] = [
    "Finding Game With Deck:",
    "Starting Arena Game With Deck:",
    "Starting Game With Deck:",
    "Starting Duels Game With Deck:",
];
const EDIT_TRIGGERS: [&str; 1] = ["Finished Editing Deck:"];
const LIBRARY_TRIGGERS: [&str; 1] = ["Deck Contents Received:"];
// 留出超过游戏收藏槽位的空间，同时限制长会话中不断新建卡组时的内存用量。
const MAX_COLLECTION_DECKS: usize = 100;

static RE_DECK_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^### ?(.*)$").expect("name"));
static RE_DECK_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^# Deck ID: ([0-9]+)").expect("deck id"));
static RE_DECK_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z0-9+/=]{16,})\s*$").expect("code"));

/// Decks.log 解析器。三类卡组块不走回调，统一作为 [`DecksLogParser::handle_line`] 的返回值：
/// 一行最多产出一个卡组块，`trigger` 标明它是哪一类。
#[derive(Debug, Clone, Default)]
pub struct DecksLogParser {
    /// 最近一次排队进对局使用的卡组（跨会话保留 `seq`，供乱斗守卫）。
    pub last_queued: Option<DeckBlock>,
    /// 最近一次在收藏界面编辑保存的卡组。
    pub last_edited: Option<DeckBlock>,
    /// 登录收藏列表最近解析到的一套（不参与当前卡组绑定）。
    pub last_library: Option<DeckBlock>,
    collection_decks: Vec<DeckBlock>,
    /// 会话重建后、尚未出现新的排队事件：`last_queued` 仍保留（乱斗守卫 / seq），
    /// 但不得拿来绑定当前卡组，避免换会话短暂显示上一局卡组。
    queued_stale: bool,
    seq: i64,
    mode: Option<DeckTrigger>,
    queue_kind: Option<QueueKind>,
    cur_name: String,
    cur_deck_id: String,
}

impl DecksLogParser {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 可供自动绑定的排队卡组；会话重置后、新排队前为 `None`。
    #[must_use]
    pub fn bindable_queued(&self) -> Option<&DeckBlock> {
        if self.queued_stale {
            None
        } else {
            self.last_queued.as_ref()
        }
    }

    /// 崩溃重连合成局：对局仍是上次排队的卡组，一次性放行 stale `last_queued`。
    pub fn allow_stale_bind(&mut self) {
        self.queued_stale = false;
    }

    /// 本日志会话从收藏列表或编辑保存读到的卡组，每个游戏卡组 ID 只保留最后一份。
    #[must_use]
    pub fn collection_decks(&self) -> &[DeckBlock] {
        &self.collection_decks
    }

    /// 喂一行；解析出完整卡组块时返回它（同时已写入 `last_*`）。
    pub fn handle_line(&mut self, raw: &str) -> Option<DeckBlock> {
        // BOM 容错（解码出口已统一剥除，这里兜底；行首锚定的子正则否则失配）
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let body = split_log_line(raw).map_or(raw, |(_, rest)| rest);
        let t = body.trim();
        if t.is_empty() {
            return None;
        }

        if let Some(mode) = mode_of(t) {
            self.mode = Some(mode);
            self.cur_name.clear();
            self.cur_deck_id.clear();
            self.queue_kind = if mode == DeckTrigger::Queue {
                Some(if t.contains("Starting Arena Game With Deck:") {
                    QueueKind::Arena
                } else if t.contains("Starting Duels Game With Deck:") {
                    QueueKind::Duels
                } else {
                    QueueKind::Constructed
                })
            } else {
                None
            };
            return None;
        }
        let mode = self.mode?;

        if let Some(caps) = RE_DECK_NAME.captures(t) {
            self.cur_name = caps[1].trim().to_owned();
            return None;
        }
        if let Some(caps) = RE_DECK_ID.captures(t) {
            self.cur_deck_id = caps[1].to_owned();
            return None;
        }
        if t.starts_with('#') {
            return None; // 卡牌列表注释行
        }

        if let Some(caps) = RE_DECK_CODE.captures(t) {
            self.seq += 1;
            let block = DeckBlock {
                name: std::mem::take(&mut self.cur_name),
                deck_id: std::mem::take(&mut self.cur_deck_id),
                code: caps[1].to_owned(),
                trigger: mode,
                queue_kind: if mode == DeckTrigger::Queue {
                    Some(self.queue_kind.unwrap_or(QueueKind::Constructed))
                } else {
                    None
                },
                seq: self.seq,
            };
            match mode {
                DeckTrigger::Library => self.last_library = Some(block.clone()),
                DeckTrigger::Queue => {
                    self.queued_stale = false;
                    self.last_queued = Some(block.clone());
                }
                DeckTrigger::Edit => self.last_edited = Some(block.clone()),
            }
            if block.collection_id().is_some() {
                if let Some(index) = self
                    .collection_decks
                    .iter()
                    .position(|deck| deck.deck_id == block.deck_id)
                {
                    self.collection_decks.remove(index);
                } else if self.collection_decks.len() == MAX_COLLECTION_DECKS {
                    self.collection_decks.remove(0);
                }
                self.collection_decks.push(block.clone());
            }
            // 同一个列表里可能连续多套卡组，保持 mode，重置块内字段
            return Some(block);
        }

        // 其他内容：认为块结束
        self.mode = None;
        None
    }

    pub fn reset(&mut self) {
        self.mode = None;
        self.queue_kind = None;
        self.cur_name.clear();
        self.cur_deck_id.clear();
        self.last_edited = None;
        self.last_library = None;
        self.collection_decks.clear();
        self.queued_stale = true;
    }
}

fn mode_of(t: &str) -> Option<DeckTrigger> {
    if QUEUE_TRIGGERS.iter().any(|s| t.contains(s)) {
        return Some(DeckTrigger::Queue);
    }
    if EDIT_TRIGGERS.iter().any(|s| t.contains(s)) {
        return Some(DeckTrigger::Edit);
    }
    if LIBRARY_TRIGGERS.iter().any(|s| t.contains(s)) {
        return Some(DeckTrigger::Library);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{DeckTrigger, DecksLogParser, QueueKind};

    #[test]
    fn parses_queue_block() {
        let mut p = DecksLogParser::new();
        let lines = [
            "D 10:00:00.0 Deck Contents Received: 0",
            "D 10:00:01.0 Starting Arena Game With Deck:",
            "D 10:00:01.0 ### 我的竞技场",
            "D 10:00:01.0 # Deck ID: 4242",
            "D 10:00:01.0 # 2x (1) 火球术",
            "D 10:00:01.0 AAEBAf0EBIAIxQ+dogSBqgQNhwSSBaMKtwqICfsMpBHJFf8Vgxb0HJ4fnB8A",
        ];
        let mut got = None;
        for l in lines {
            if let Some(b) = p.handle_line(l) {
                got = Some(b);
            }
        }
        let b = got.expect("应解析出卡组块");
        assert_eq!(b.trigger, DeckTrigger::Queue);
        assert_eq!(b.queue_kind, Some(QueueKind::Arena));
        assert_eq!(b.name, "我的竞技场");
        assert_eq!(b.deck_id, "4242");
        assert_eq!(b.seq, 1);
        assert!(p.bindable_queued().is_some());
        p.reset();
        assert!(p.bindable_queued().is_none());
        p.allow_stale_bind();
        assert!(p.bindable_queued().is_some());
    }
}
