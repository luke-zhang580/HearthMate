//! `impl DeckstringCodec for HmDeckstring`：把卡组码编解码（W1-rules 的
//! [`crate::deckstring`]）接到追踪器的卡组绑定接缝上（W2-core 的接线之四）。
//!
//! 波次 1 的 [`super::deck::DeckstringCodec`] 只有 [`super::deck::NoDeckstring`]
//! 一个「任何码都解不开」的空实现，于是 `applyActiveDeck` 永远绑不上卡组。
//! 构筑 VM 金标当时看不出来：只有 `real-arena-underground-2026-09-10` 这一个 case
//! 喂了 Decks.log，而它恰好落在「输入未完整导出」的免检桶里。
//!
//! | [`super::deck::DeckstringCodec`] | [`crate::deckstring`] |
//! | --- | --- |
//! | `extract` | [`extract_deckstring`]（从粘贴文本里抠码，失败 `None`） |
//! | `decode` | [`decode_deckstring`]（`DeckstringError` → `Display` 文本，即 TS 的 `Error.message`） |
//!
//! 两边的结构体字段逐一同名（`heroes` / `cards` / `sideboards` / `format`），
//! 转换只是换个类型：`deckstring::DeckDefinition` 是编解码层的契约类型（带 serde，
//! 进 `deck_list_fingerprint` 的 JSON），`deck::DecodedDeck` 是 tracker 侧的入参。

use crate::deckstring::{decode_deckstring, extract_deckstring};

use super::deck::{DeckstringCodec, DecodedDeck, SideboardCard};

/// hm-core 自带的卡组码编解码（`archive/electron-ts:src/main/deckstring.ts`）。
#[derive(Debug, Default, Clone, Copy)]
pub struct HmDeckstring;

impl DeckstringCodec for HmDeckstring {
    fn extract(&self, text: &str) -> Option<String> {
        extract_deckstring(text)
    }

    fn decode(&self, code: &str) -> Result<DecodedDeck, String> {
        let def = decode_deckstring(code).map_err(|e| e.to_string())?;
        Ok(DecodedDeck {
            heroes: def.heroes,
            cards: def.cards,
            sideboards: def
                .sideboards
                .into_iter()
                .map(|s| SideboardCard {
                    card: s.card,
                    owner: s.owner,
                    count: s.count,
                })
                .collect(),
            format: def.format,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::HmDeckstring;
    use crate::tracker::deck::DeckstringCodec;

    /// 与 `crates/hm-golden/tests/deckstring.rs` 同源的一条码：接线不改语义。
    #[test]
    fn decodes_a_real_code() {
        let code = "AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfTsgftsgeEvQem4Aeo4Aer4Afg9gfm9gcDw/wGp+AH++AHAangBwMA";
        let deck = HmDeckstring.decode(code).expect("应解得开");
        assert_eq!(deck.format, 1);
        assert_eq!(deck.heroes.len(), 1);
        assert!(!deck.cards.is_empty());
        assert_eq!(
            deck.cards.iter().map(|(_, n)| *n).sum::<i64>(),
            30,
            "竞技场开局码共 30 张"
        );
    }

    /// 非法码走 `Err`，消息即 TS 的 `Error.message`（ipc 层按消息分流）。
    #[test]
    fn invalid_code_reports_the_ts_message() {
        assert_eq!(
            HmDeckstring.decode("!!!!").unwrap_err(),
            "deckstring: invalid base64"
        );
    }

    #[test]
    fn extract_finds_the_code_in_pasted_text() {
        let text = "### 我的卡组\n# 职业：法师\nAAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfTsgftsgeEvQem4Aeo4Aer4Afg9gfm9gcDw/wGp+AH++AHAangBwMA\n# 到炉石传说中使用此卡组。";
        let code = HmDeckstring.extract(text).expect("应抠得出码");
        assert!(HmDeckstring.decode(&code).is_ok());
        assert_eq!(HmDeckstring.extract("没有卡组码的一段话"), None);
    }
}
