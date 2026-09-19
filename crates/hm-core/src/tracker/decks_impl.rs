//! `impl DecksSource for DecksLogParser`：把 Decks.log 解析器（W1-parser）接到
//! 追踪器的卡组来源接缝上（W2-core 的接线之三）。
//!
//! # 逐项对照
//!
//! | [`DecksSource`] | [`DecksLogParser`] | 说明 |
//! | --- | --- | --- |
//! | `bindable_queued` | [`DecksLogParser::bindable_queued`] | 会话重置后、新排队前恒 `None`（`queued_stale`） |
//! | `last_edited` | `DecksLogParser::last_edited` 字段 | 收藏界面「完成」保存的那套 |
//! | `allow_stale_bind` | [`DecksLogParser::allow_stale_bind`] | 崩溃重连合成局一次性放行 |
//! | `reset` | [`DecksLogParser::reset`] | 换日志会话 |
//! | `handle_line` | [`DecksLogParser::handle_line`] | 产出 `queue` / `edit` 块时返回 `true`（= TS 的 `onQueued` / `onEdited` → `syncDeck`）；`library` 块返回 `false` |
//!
//! # `deck_id` 的空串口径
//!
//! [`DeckBlock::deck_id`] 是 `String`，没有 `# Deck ID:` 行时为空串；
//! [`DeckCandidate::deck_id`] 是 `Option<String>`。TS 侧的读点是
//! `trackerDeck.ts:169` 的 `auto?.deckId ? \`id:${auto.deckId}\` : \`code:${code}\``——
//! 空串在 JS 里是 falsy，与 `undefined` 同分支，所以这里把空串归一成 `None`。

use crate::log::decks::{DeckBlock, DeckTrigger, DecksLogParser};

use super::{DeckCandidate, DecksSource};

/// 这一块要不要触发 `syncDeck`（TS：`decks.onQueued` / `onEdited` 接 `syncDeck`，
/// `onLibrary` 不接）。
///
/// [`DecksSource::handle_line`] 只返回布尔，宿主若还要留下 [`DeckBlock`] 本身
/// （hm-app 的竞技场开局码绑定就要），就没法直通 trait 实现；把这一句判定单列出来，
/// 两条路共用同一份口径。
#[must_use]
pub fn block_triggers_sync(block: &DeckBlock) -> bool {
    matches!(block.trigger, DeckTrigger::Queue | DeckTrigger::Edit)
}

fn candidate_of(block: &DeckBlock) -> DeckCandidate {
    DeckCandidate {
        code: block.code.clone(),
        name: block.name.clone(),
        seq: block.seq,
        deck_id: (!block.deck_id.is_empty()).then(|| block.deck_id.clone()),
    }
}

impl DecksSource for DecksLogParser {
    fn bindable_queued(&self) -> Option<DeckCandidate> {
        DecksLogParser::bindable_queued(self).map(candidate_of)
    }

    fn last_edited(&self) -> Option<DeckCandidate> {
        self.last_edited.as_ref().map(candidate_of)
    }

    fn allow_stale_bind(&mut self) {
        DecksLogParser::allow_stale_bind(self);
    }

    fn reset(&mut self) {
        DecksLogParser::reset(self);
    }

    fn handle_line(&mut self, raw: &str) -> bool {
        // TS：`decks.onQueued = syncDeck; decks.onEdited = syncDeck;`——onLibrary 不接。
        DecksLogParser::handle_line(self, raw).is_some_and(|b| block_triggers_sync(&b))
    }
}

#[cfg(test)]
mod tests {
    use crate::log::decks::DecksLogParser;
    use crate::tracker::{DecksSource, NoDecks};

    /// 登录收藏列表（`library`）不触发 syncDeck，排队（`queue`）触发。
    #[test]
    fn only_queue_and_edit_lines_ask_for_a_sync() {
        let mut p = DecksLogParser::new();
        let library = [
            "I 21:35:10.4 Deck Contents Received:",
            "I 21:35:10.4 ### 自定义 牧师",
            "I 21:35:10.4 # Deck ID: 1000000001",
            "I 21:35:10.4 AAEBAZHxBgzRwQLXzgP70QPd9gOH9wOitgS43ATF5AT9xAXX0gadrQfn2AcA",
        ];
        for l in library {
            assert!(
                !DecksSource::handle_line(&mut p, l),
                "library 块不触发 syncDeck：{l}"
            );
        }
        // library 不进 bindableQueued
        assert!(DecksSource::bindable_queued(&p).is_none());

        let queued = [
            "I 21:37:19.3 Starting Arena Game With Deck:",
            "I 21:37:19.3 ### ",
            "I 21:37:19.3 # Deck ID: 1000000003",
            "I 21:37:19.3 AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfA",
        ];
        let fired: Vec<bool> = queued
            .iter()
            .map(|l| DecksSource::handle_line(&mut p, l))
            .collect();
        assert_eq!(fired, vec![false, false, false, true], "只有卡组码那行成块");
        let c = DecksSource::bindable_queued(&p).expect("排队块应可绑定");
        assert_eq!(c.deck_id.as_deref(), Some("1000000003"));
        assert!(c.name.is_empty(), "`### ` 后面没名字 → 空串（TS 同）");

        // 会话重置：stale 直到下次排队；allow_stale_bind 一次性放行
        DecksSource::reset(&mut p);
        assert!(DecksSource::bindable_queued(&p).is_none());
        DecksSource::allow_stale_bind(&mut p);
        assert!(DecksSource::bindable_queued(&p).is_some());
    }

    /// 缺省实现：没接 Decks.log 的宿主喂行也不出错、不触发。
    #[test]
    fn no_decks_never_fires() {
        let mut n = NoDecks;
        assert!(!DecksSource::handle_line(
            &mut n,
            "I 21:37:19.3 Starting Arena Game With Deck:"
        ));
    }

    /// 没有 `# Deck ID:` 行时 `deck_id` 归一成 `None`（TS 的空串 falsy）。
    #[test]
    fn missing_deck_id_becomes_none() {
        let mut p = DecksLogParser::new();
        for l in [
            "I 1:0:0.0 Finished Editing Deck:",
            "I 1:0:0.0 ### 我的卡组",
            "I 1:0:0.0 AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfA",
        ] {
            DecksSource::handle_line(&mut p, l);
        }
        let c = DecksSource::last_edited(&p).expect("编辑块");
        assert_eq!(c.deck_id, None);
        assert_eq!(c.name, "我的卡组");
    }
}
