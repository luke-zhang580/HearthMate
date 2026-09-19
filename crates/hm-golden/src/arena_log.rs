//! **只够跑金标的** `Arena.log` 行解析（dev-only）。
//!
//! # 为什么这份代码在 hm-golden 而不是 hm-data
//!
//! `Arena.log` 的正式解析器属 **W1-parser**（`hm_core::log::arena::ArenaLogParser`），
//! 与本包（W1-stores）并行开发。`fixtures/golden/arena/<case>/` 的期望值是
//! 「Arena.log 行 → ArenaStore 轮次表」的端到端结果，没有解析器就没法对拍。
//!
//! 任务书给了两条路（等波次 2 / 自己写一份最小解析），这里选后者，并把它**限制在
//! hm-golden**：`hm_data::arena` 一行解析代码都没有，波次 2 用真解析器替换这份时，
//! 删掉本文件、把 `tests/arena.rs` 的 `parse_arena_log` 换成
//! `hm_core::log::arena::ArenaLogParser` 即可，store 侧不动。
//!
//! # 覆盖范围（够这五个 case，不多也不少）
//!
//! | 支持 | 不支持（金标用不到） |
//! | --- | --- |
//! | `D HH:MM:SS.fffffff` 前缀与**实时**时间锚（跨午夜回卷 + 单调防御） | catchup 的会话目录日期锚 / 多日前向推进 / 预扫对齐 |
//! | `Client chooses:` 含 2 秒回显去重 | — |
//! | `OnBegin` / `OnChoicesAndContents`（头行与 contains 行）/ `OnHeroChosen` / `OnRedraftBegin` / `SetDraftMode` | — |
//! | `Draft Deck ID` → `draft:<id>` 稳定键、英雄技能 id（`HERO_xxbp`）过滤 | — |
//!
//! 时间锚用的是 `TZ=UTC`（金标导出器 `goldenClock.useGoldenTimezone` 钉死的口径），
//! 因此这里直接按 UTC 日历算。

use hm_data::arena::ArenaEvent;
use hm_data::clock::{civil_from_ms, ms_from_civil, CivilTime};

/// `Client chooses` 回显窗口（TS `CLIENT_CHOOSE_ECHO_WINDOW_MS`）：
/// 真实日志把同一选择连打两行（毫秒级间隔）。
const CLIENT_CHOOSE_ECHO_WINDOW_MS: i64 = 2000;
const DAY_MS: i64 = 86_400_000;

/// 最小 Arena.log 解析器（实时口径）。
#[derive(Debug)]
pub struct MiniArenaLogParser {
    now_ms: i64,
    replaying: bool,
    pending_begin_run_key: Option<String>,
    last_choose: String,
    last_choose_tod_ms: i64,
    live_last_ts: i64,
    events: Vec<ArenaEvent>,
}

/// `^[DIWE] ([\d:.]+)\s+(.*)$` 的手写版（不引 regex 依赖）。
fn split_log_line(raw: &str) -> Option<(&str, &str)> {
    let mut chars = raw.char_indices();
    let (_, level) = chars.next()?;
    if !matches!(level, 'D' | 'I' | 'W' | 'E') {
        return None;
    }
    let (_, space) = chars.next()?;
    if space != ' ' {
        return None;
    }
    let rest = &raw[2..];
    let time_len = rest
        .find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.'))
        .unwrap_or(rest.len());
    if time_len == 0 {
        return None;
    }
    let (time, tail) = rest.split_at(time_len);
    // `\s+` 至少一个空白
    let trimmed = tail.trim_start();
    if trimmed.len() == tail.len() && !tail.is_empty() {
        return None;
    }
    Some((time, trimmed))
}

/// `^(\d{1,2}):(\d{2}):(\d{2})(?:\.(\d+))?$` → 日内毫秒；不可解析返回 `None`。
fn time_of_day_ms(time_part: &str) -> Option<i64> {
    let (hms, frac) = match time_part.split_once('.') {
        Some((hms, frac)) => (hms, Some(frac)),
        None => (time_part, None),
    };
    let mut parts = hms.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m_text = parts.next()?;
    let s_text = parts.next()?;
    if parts.next().is_some() || m_text.len() != 2 || s_text.len() != 2 {
        return None;
    }
    let m: i64 = m_text.parse().ok()?;
    let s: i64 = s_text.parse().ok()?;
    // Number(`0.${frac}`) * 1000，再 Math.floor
    let millis = match frac {
        None => 0,
        Some(frac) if frac.chars().all(|c| c.is_ascii_digit()) && !frac.is_empty() => {
            let value: f64 = format!("0.{frac}").parse().ok()?;
            (value * 1000.0).floor() as i64
        }
        Some(_) => return None,
    };
    Some(((h * 60 + m) * 60 + s) * 1000 + millis)
}

/// `Hero Card\s*=\s*(\S+)`（大小写不敏感，出现在行内任意位置）。
fn hero_card_of(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("hero card")?;
    let rest = &text[at + "hero card".len()..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=')?;
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// `(?:Draft Deck ID|draft deck with ID)\s*[:=]?\s*([A-Za-z0-9_-]+)`（大小写不敏感）。
fn draft_run_key(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let (at, len) = match lower.find("draft deck id") {
        Some(at) => (at, "draft deck id".len()),
        None => (
            lower.find("draft deck with id")?,
            "draft deck with id".len(),
        ),
    };
    let rest = &text[at + len..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix([':', '=']).unwrap_or(rest);
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(rest.len());
    (end > 0).then(|| format!("draft:{}", &rest[..end]))
}

/// `Draft deck contains card\s+(\S+)\s*$`（大小写不敏感）；`anchored` 时还要求行首。
fn contains_card_of(text: &str, anchored: bool) -> Option<&str> {
    const NEEDLE: &str = "draft deck contains card";
    let lower = text.to_ascii_lowercase();
    let at = lower.find(NEEDLE)?;
    if anchored && at != 0 {
        return None;
    }
    let rest = &text[at + NEEDLE.len()..];
    let trimmed = rest.trim_start();
    if trimmed.len() == rest.len() {
        return None; // `\s+` 至少一个空白
    }
    let id = trimmed.trim_end();
    (!id.is_empty() && !id.contains(char::is_whitespace)).then_some(id)
}

/// `^SetDraftMode\s*-\s*(\S+)`。
fn draft_mode_of(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("SetDraftMode")?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('-')?;
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// `^Client chooses:\s*(.+?)\s*\((\S+)\)\s*$` → (名字, cardId)。
fn client_choose_of(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("Client chooses:")?;
    let rest = rest.trim_end();
    let body = rest.strip_suffix(')')?;
    let open = body.rfind('(')?;
    let id = &body[open + 1..];
    if id.is_empty() || id.contains(char::is_whitespace) {
        return None;
    }
    let name = body[..open].trim();
    (!name.is_empty()).then_some((name, id))
}

/// 英雄技能 id（`HERO_06bp` / `HERO_03bp2`）：既不是英雄也不是卡组牌。
fn is_hero_power_id(card_id: &str) -> bool {
    let lower = card_id.to_ascii_lowercase();
    if !lower.starts_with("hero_") {
        return false;
    }
    let trimmed = lower.trim_end_matches(|c: char| c.is_ascii_digit());
    trimmed.ends_with("bp")
}

impl MiniArenaLogParser {
    /// `now_ms` 是实时行的时间锚（金标钉 `GOLDEN_NOW_MS`）。
    #[must_use]
    pub fn new(now_ms: i64) -> Self {
        Self {
            now_ms,
            replaying: false,
            pending_begin_run_key: None,
            last_choose: String::new(),
            last_choose_tod_ms: -1,
            live_last_ts: 0,
            events: Vec::new(),
        }
    }

    /// 喂一整份日志，返回事件序列。
    #[must_use]
    pub fn parse(now_ms: i64, lines: &[&str]) -> Vec<ArenaEvent> {
        let mut parser = Self::new(now_ms);
        for line in lines {
            parser.handle_line(line);
        }
        parser.events
    }

    /// 行内时间 → 绝对 ms（实时口径）：锚当前墙钟的本地日历日。
    ///
    /// 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天（跨午夜回卷）；
    /// 再加单调防御——文件内行序即时间序，折叠错误不得让事件回退。
    fn resolve_line_ts(&mut self, time_part: &str) -> Option<i64> {
        let tod = time_of_day_ms(time_part)?;
        let anchor = self.now_ms;
        let base = civil_from_ms(anchor, 0);
        let midnight = ms_from_civil(
            &CivilTime {
                hour: 0,
                minute: 0,
                second: 0,
                millis: 0,
                ..base
            },
            0,
        );
        let mut candidate = midnight + tod;
        if candidate > anchor + 6 * 3_600_000 {
            candidate -= DAY_MS;
        }
        if candidate < self.live_last_ts {
            candidate = self.live_last_ts;
        }
        self.live_last_ts = candidate;
        Some(candidate)
    }

    fn handle_line(&mut self, raw: &str) {
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let (time_part, body) = match split_log_line(raw) {
            Some((time, body)) => (Some(time), body),
            None => (None, raw),
        };
        let text = body.trim();
        if text.is_empty() {
            return;
        }
        let ts = time_part.and_then(|t| self.resolve_line_ts(t));

        if let Some((name, card_id)) = client_choose_of(text) {
            // 回显判定用行内时间：同名同 id 且与上一条真实选择相隔 ≤ 回显窗口才是回显。
            let key = format!("{name}|{card_id}");
            let tod = time_part.and_then(time_of_day_ms).unwrap_or(-1);
            if key == self.last_choose {
                if tod < 0 || self.last_choose_tod_ms < 0 {
                    self.last_choose = String::new();
                    return;
                }
                let gap = tod - self.last_choose_tod_ms;
                let wrapped = if gap < 0 { gap + DAY_MS } else { gap };
                if wrapped <= CLIENT_CHOOSE_ECHO_WINDOW_MS {
                    return;
                }
            }
            self.last_choose = key;
            self.last_choose_tod_ms = tod;
            self.replaying = false;
            if is_hero_power_id(card_id) {
                return; // 英雄技能选择，忽略
            }
            if card_id.starts_with("HERO_") {
                self.events.push(ArenaEvent::Hero {
                    hero_card_id: card_id.to_string(),
                    snapshot: false,
                    ts,
                });
            } else {
                self.events.push(ArenaEvent::Pick {
                    card_id: card_id.to_string(),
                    name: name.to_string(),
                    ts,
                });
            }
            return;
        }
        // 任何非 chooses 行都会打断回显序列
        self.last_choose = String::new();

        if text.contains("DraftManager.OnRedraftBegin") {
            self.replaying = false;
            self.events.push(ArenaEvent::RedraftBegin { ts });
            return;
        }
        if text.contains("DraftManager.OnBegin") {
            self.replaying = false;
            let run_key = draft_run_key(text);
            self.pending_begin_run_key = run_key.clone();
            self.events.push(ArenaEvent::Begin { run_key, ts });
            return;
        }
        if text.contains("DraftManager.OnChoicesAndContents") {
            // 快照的每一行都带同一前缀：可能是「Deck ID + Hero」头行，也可能是 contains 行
            if let Some(card_id) = contains_card_of(text, false) {
                if !self.replaying {
                    self.events.push(ArenaEvent::ContainsBegin {
                        run_key: None,
                        related_run_key: None,
                        ts,
                    });
                    self.replaying = true;
                }
                self.events.push(ArenaEvent::Contains {
                    card_id: card_id.to_string(),
                    ts,
                });
                return;
            }
            // 头行必须先按稳定 key 选中轮次，再写英雄，避免延迟快照串改当前轮。
            let run_key = draft_run_key(text);
            let related_run_key = match (&run_key, &self.pending_begin_run_key) {
                (Some(key), Some(pending)) if key != pending => Some(pending.clone()),
                _ => None,
            };
            self.events.push(ArenaEvent::ContainsBegin {
                run_key,
                related_run_key,
                ts,
            });
            self.pending_begin_run_key = None;
            if let Some(hero) = hero_card_of(text).filter(|h| !is_hero_power_id(h)) {
                self.events.push(ArenaEvent::Hero {
                    hero_card_id: hero.to_string(),
                    snapshot: true,
                    ts,
                });
            }
            self.replaying = true;
            return;
        }
        if text.contains("DraftManager.OnHeroChosen")
            || (!self.replaying && hero_card_of(text).is_some())
        {
            if let Some(hero) = hero_card_of(text).filter(|h| !is_hero_power_id(h)) {
                self.events.push(ArenaEvent::Hero {
                    hero_card_id: hero.to_string(),
                    snapshot: false,
                    ts,
                });
            }
            return;
        }
        if let Some(mode) = draft_mode_of(text) {
            self.replaying = false;
            let mode = mode.to_string();
            if hm_data::arena::arena_draft_mode_ends_run(&mode) {
                self.pending_begin_run_key = None;
            }
            self.events.push(ArenaEvent::Mode { mode, ts });
            return;
        }
        if self.replaying {
            if let Some(card_id) = contains_card_of(text, true) {
                self.events.push(ArenaEvent::Contains {
                    card_id: card_id.to_string(),
                    ts,
                });
            }
        }
        // 无法识别的行忽略
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_prefix_and_time() {
        let (time, body) = split_log_line("D 12:34:56.0000000 hello world").expect("可解析");
        assert_eq!(time, "12:34:56.0000000");
        assert_eq!(body, "hello world");
        assert!(split_log_line("no prefix").is_none());
    }

    #[test]
    fn fractional_seconds_floor_to_millis() {
        assert_eq!(time_of_day_ms("21:36:56.1903081"), Some(77_816_190));
        assert_eq!(time_of_day_ms("00:00:00"), Some(0));
        assert_eq!(time_of_day_ms("nope"), None);
    }

    #[test]
    fn hero_power_ids_are_rejected() {
        assert!(is_hero_power_id("HERO_06bp"));
        assert!(is_hero_power_id("HERO_03bp2"));
        assert!(!is_hero_power_id("HERO_01q"));
        assert!(!is_hero_power_id("CS2_029"));
    }

    #[test]
    fn client_chooses_parses_localized_names() {
        assert_eq!(
            client_choose_of("Client chooses: 火球术 (CS2_029)"),
            Some(("火球术", "CS2_029"))
        );
        assert_eq!(client_choose_of("Client chooses: (X)"), None);
    }

    #[test]
    fn deck_id_and_contains_shapes() {
        assert_eq!(
            draft_run_key("DraftManager.OnChoicesAndContents - Draft Deck ID: 1000000003, Hero Card = HERO_01q"),
            Some("draft:1000000003".to_string())
        );
        assert_eq!(
            contains_card_of(
                "DraftManager.OnChoicesAndContents - Draft deck contains card CAP_106",
                false
            ),
            Some("CAP_106")
        );
        assert_eq!(
            contains_card_of("Draft deck contains card CAP_106", true),
            Some("CAP_106")
        );
        assert_eq!(
            draft_mode_of("SetDraftMode - IN_REWARDS"),
            Some("IN_REWARDS")
        );
        assert_eq!(
            draft_mode_of("DraftManager.OnDraftModeChanged() - mode=X"),
            None
        );
    }

    #[test]
    fn midnight_rollback_pushes_late_lines_to_yesterday() {
        // 锚 = 2026-09-19T12:00:00Z；23:50 的行属于前一天
        let now = 1_789_819_200_000;
        let events = MiniArenaLogParser::parse(now, &["D 23:50:00.0000000 DraftManager.OnBegin()"]);
        match &events[0] {
            ArenaEvent::Begin { ts, .. } => assert_eq!(*ts, Some(1_789_775_400_000)),
            other => panic!("应是 begin 事件：{other:?}"),
        }
    }

    #[test]
    fn echo_within_two_seconds_is_swallowed() {
        let now = 1_789_819_200_000;
        let events = MiniArenaLogParser::parse(
            now,
            &[
                "D 12:34:56.0000000 Client chooses: 火球术 (CS2_029)",
                "D 12:34:56.0010000 Client chooses: 火球术 (CS2_029)",
                "D 12:35:56.0000000 Client chooses: 火球术 (CS2_029)",
            ],
        );
        assert_eq!(events.len(), 2, "回显吞一条，一分钟后再选同一张牌是新选择");
    }
}
