//! `src/main/trackerMatch.ts` 的机械翻译：日志时间锚 + `MatchRecord` 组装。
//!
//! # 本波未移植的部分
//!
//! 受控重试队列（`deliverMatch` / `queueMatchWrite` / `flushPendingMatchWrites` /
//! `spillPendingMatchWrites` / `replayPendingMatchSpill` / `pendingMatchWritesVM`）
//! 依赖 `setTimeout` 与磁盘 spill（`pendingMatches.ts`），属 hm-app 的 IO 层；
//! [`super::Tracker`] 只负责组装 `MatchRecord` 并投给 `on_match`。
//!
//! # `hs/logTime` 走 W1-parser 的实现
//!
//! `logTimeOfDayMs` / `dayStartMs` / `sessionDayStartMs` / `LogDayCursor` 按规格属
//! `hm-core::log::time`（W1-parser）。本包落地时那边还没合入，先在这里实现了一份；
//! 合并 W1-tracker 时**删掉重复实现，一律改调 [`crate::log::time`]**（两份行为对拍一致：
//! 小数秒、会话目录日期、跨日游标的用例两边都留着）。
//!
//! 只有 `anchoredLogTimeMs` 留在本文件：它的折日要走**本地时区**
//! （TS `new Date(y, m, d)`），Rust 无 tz 数据，改为注入
//! （[`super::Tracker::local_offset`]，默认 UTC）；
//! [`crate::log::time::anchored_log_time_ms`] 是它的 UTC 特化版。

use crate::collate::compare_card_name;
use crate::log::time::{log_time_of_day_ms, session_day_start_ms};
use crate::types::{MatchPlayedCard, MatchRecord, SessionRecapVM, StreakResult, StreakVM};

use super::model::is_battlegrounds_type;
use super::Tracker;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天（TS `MIDNIGHT_ROLLBACK_WINDOW_MS`）。
///
/// `DAY_ROLLBACK_MS` / `FUTURE_TOLERANCE_MS` 在 [`crate::log::time`]。
const MIDNIGHT_ROLLBACK_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;

/// `sha256(sessionKey + '\0' + logTime)` 的十六进制（TS `onGameStart` 的 `matchSourceKey`）。
///
/// `sourceKey` 会写进 `matches.json` 并被冷启动追赶用来去重，必须与 TS 逐字节一致，
/// 不能换一种摘要函数——否则老用户升级后同一局会被重复记账。hm-core 不引入
/// crypto crate，故就地实现 SHA-256（[`sha256_hex`]，FIPS 180-4 测试向量锁在用例里）。
#[must_use]
pub fn match_source_key(session_key: &str, log_time: &str) -> String {
    let mut buf = Vec::with_capacity(session_key.len() + 1 + log_time.len());
    buf.extend_from_slice(session_key.as_bytes());
    buf.push(0);
    buf.extend_from_slice(log_time.as_bytes());
    sha256_hex(&buf)
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// SHA-256（FIPS 180-4），返回小写十六进制。
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    let mut w = [0u32; 64];
    for chunk in msg.chunks_exact(64) {
        for (i, slot) in w.iter_mut().enumerate().take(16) {
            let b = &chunk[i * 4..i * 4 + 4];
            *slot = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(v);
        }
    }
    let mut out = String::with_capacity(64);
    for v in h {
        out.push_str(&format!("{v:08x}"));
    }
    out
}

impl Tracker {
    /// 行内时间 → 绝对毫秒（TS `logTimestamp`，L7）。
    pub(crate) fn log_timestamp(&mut self, log_time: Option<&str>) -> Option<i64> {
        let tod = log_time_of_day_ms(log_time)?;
        if self.catchup {
            if !self.log_day_cursor.active() {
                let start = self.catchup_start_day_ms();
                self.log_day_cursor.reset(start);
            }
            if self.log_day_cursor.active() {
                let limit = if self.log_session_anchor_ts != 0 {
                    self.log_session_anchor_ts
                } else {
                    self.now_ms()
                };
                return Some(self.log_day_cursor.resolve(tod, limit));
            }
        }
        let anchor = if self.catchup {
            self.log_session_anchor_ts
        } else {
            self.now_ms()
        };
        if anchor == 0 {
            return None;
        }
        self.anchored_log_time_ms(tod, anchor)
    }

    /// TS `anchoredLogTimeMs`（本地时区经 `local_offset` 注入）。
    fn anchored_log_time_ms(&self, tod_ms: i64, anchor_ms: i64) -> Option<i64> {
        if anchor_ms <= 0 {
            return None;
        }
        let mut candidate = self.local_offset.local_day_start_ms(anchor_ms) + tod_ms;
        if candidate > anchor_ms + MIDNIGHT_ROLLBACK_WINDOW_MS {
            candidate -= DAY_MS;
        }
        Some(candidate)
    }

    /// 追赶基准日（TS `catchupStartDayMs`）：会话首日**本地** 00:00 的 epoch。
    fn catchup_start_day_ms(&self) -> i64 {
        if !self.log_session_key.is_empty() {
            let base = self
                .log_session_key
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&self.log_session_key);
            // 目录名日期是**本地**日历日：换成本地 00:00 的 epoch，游标才能与
            // 本地时刻相加（CR-02：按 UTC 折日时 UTC+8 下偏 +8 h 后被钳成 mtime）
            let from_dir = session_day_start_ms(base);
            if from_dir != 0 {
                return self.local_offset.from_wall(from_dir);
            }
        }
        if self.log_session_anchor_ts != 0 {
            self.local_offset
                .local_day_start_ms(self.log_session_anchor_ts)
        } else {
            0
        }
    }

    /// 把已打牌表转成战绩条目（TS `playedList`）。
    #[must_use]
    pub fn played_list(&self, map: &indexmap::IndexMap<String, i64>) -> Vec<MatchPlayedCard> {
        // 每张牌只查一次卡库（T-06）：排序用的费用随条目暂存
        let mut list: Vec<(MatchPlayedCard, i64)> = map
            .iter()
            .map(|(card_id, count)| {
                let card = self.cards.get(card_id);
                (
                    MatchPlayedCard {
                        card_id: card_id.clone(),
                        name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                        count: *count,
                    },
                    card.map_or(0, |c| c.cost),
                )
            })
            .collect();
        // count 降序，同 count 按费用再按名
        list.sort_by(|a, b| {
            b.0.count
                .cmp(&a.0.count)
                .then(a.1.cmp(&b.1))
                .then_with(|| compare_card_name(&a.0.name, &b.0.name))
        });
        list.into_iter().map(|(vm, _)| vm).collect()
    }

    /// TS `buildMatchRecord`。
    #[must_use]
    pub fn build_match_record(
        &self,
        result: &str,
        turns: i64,
        recorded_at: Option<i64>,
        duration_override_sec: Option<i64>,
    ) -> MatchRecord {
        let now = self.now_ms();
        let mut rec = MatchRecord {
            ts: recorded_at.unwrap_or(now),
            source_key: self.cs.match_source_key.clone(),
            game_type: self.cs.meta.game_type.clone(),
            format_type: self.cs.meta.format_type.clone(),
            scenario_id: self.cs.meta.scenario_id,
            my_class: self.class_of_player(self.cs.my_player_id),
            opp_class: self.class_of_player(self.resolve_opp_pid(None)),
            my_name: self.cs.my_name.clone(),
            // 战棋大厅 8 人无「对手」概念（L-21）
            opp_name: if self.bg.bg_mode {
                None
            } else {
                self.cs.opp_name.clone()
            },
            result: result.to_string(),
            turns,
            deck_name: (!self.active_name.is_empty()).then(|| self.active_name.clone()),
            deck_code: self.active_code.clone(),
            duration_sec: duration_override_sec.unwrap_or_else(|| {
                if self.game_start_wall != 0 {
                    ((now - self.game_start_wall) as f64 / 1000.0).round() as i64
                } else {
                    0
                }
            }),
            my_played: Some(self.played_list(&self.cs.my_played)),
            opp_played: Some(self.played_list(&self.cs.opp_played)),
            timeline: (!self.bg.bg_mode).then(|| self.cs.play_timeline.clone()),
            coin_play: self.cs.opening_coin_play,
            ..MatchRecord::default()
        };

        if self.bg.bg_mode {
            // 战棋 TURN 每个「商店+战斗」循环推进 2
            rec.turns = (turns as f64 / 2.0).ceil() as i64;
            let my_hero = self
                .bg
                .heroes_bg
                .values()
                .find(|h| h.player_id == self.cs.my_player_id);
            if let Some(hero) = my_hero {
                if !hero.hero_card_id.is_empty() {
                    rec.bg_hero_card_id = Some(hero.hero_card_id.clone());
                    rec.bg_hero_name = Some(
                        self.cards
                            .get(&hero.hero_card_id)
                            .map_or_else(|| hero.hero_card_id.clone(), |c| c.name.clone()),
                    );
                }
                if let Some(place) = hero.place {
                    rec.bg_place = Some(place);
                    // 战棋以前四为胜
                    rec.result = if place <= 4 { "WON" } else { "LOST" }.to_string();
                }
            }
            // `bgLastCombat` 由落库点接（`bg::view::snapshot_bg_board_export`）——它要 `bgVM()`，
            // 而 `bgVM()` 是 `&mut self`，这个函数拿的是 `&self`。
        }
        rec
    }

    /// 当前对局是否战棋（组装战绩用，TS `isBattlegroundsType(meta.gameType)`）。
    #[must_use]
    pub fn match_is_bg(&self) -> bool {
        is_battlegrounds_type(self.cs.meta.game_type.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::match_source_key;
    use crate::log::time::{
        day_start_ms, log_time_of_day_ms, session_day_start_ms, LogDayCursor, DAY_ROLLBACK_MS,
    };

    #[test]
    fn parses_log_time_of_day() {
        assert_eq!(log_time_of_day_ms(Some("01:02:03")), Some(3_723_000));
        assert_eq!(log_time_of_day_ms(Some("1:02:03.5")), Some(3_723_500));
        // 炉石写 7 位 100ns：只取前 3 位
        assert_eq!(log_time_of_day_ms(Some("00:00:00.1234567")), Some(123));
        assert_eq!(log_time_of_day_ms(Some("00:00:00.05")), Some(50));
        assert_eq!(log_time_of_day_ms(Some("bad")), None);
        assert_eq!(log_time_of_day_ms(Some("1:2:3")), None);
        assert_eq!(log_time_of_day_ms(None), None);
    }

    #[test]
    fn utc_day_start_floors_to_midnight() {
        let ms = 1_789_819_200_000; // 2026-09-19T12:00:00Z（金标 nowMs）
        let start = day_start_ms(ms);
        assert_eq!(ms - start, 12 * 60 * 60 * 1000);
        assert_eq!(day_start_ms(start), start);
    }

    #[test]
    fn session_dir_date_matches_epoch_days() {
        // 1970-01-02 = 1 天
        assert_eq!(session_day_start_ms("x_1970_01_02_03"), 0);
        let d = session_day_start_ms("Hearthstone_2026_09_19_12_00_00");
        assert_eq!(d, day_start_ms(1_789_819_200_000));
        assert_eq!(session_day_start_ms("no-date-here"), 0);
    }

    #[test]
    fn cursor_advances_only_on_real_rollback() {
        let mut c = LogDayCursor::default();
        assert!(!c.active());
        c.reset(1_000_000_000);
        assert!(c.active());
        let limit = 1_000_000_000 + 10 * DAY_ROLLBACK_MS;
        let a = c.resolve(5 * DAY_ROLLBACK_MS, limit);
        // 小幅乱序不跨日，且单调水位不回退
        let b = c.resolve(5 * DAY_ROLLBACK_MS - 1000, limit);
        assert_eq!(b, a);
    }

    #[test]
    fn sha256_matches_fips_vectors() {
        assert_eq!(
            super::sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            super::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            super::sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 跨块（>55 字节触发两个 512 位块）
        assert_eq!(
            super::sha256_hex(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    #[test]
    fn source_key_is_deterministic_and_distinct() {
        let a = match_source_key("sess", "12:00:00.0");
        assert_eq!(a, match_source_key("sess", "12:00:00.0"));
        assert_ne!(a, match_source_key("sess", "12:00:00.1"));
        assert_ne!(a, match_source_key("sess2", "12:00:00.0"));
        assert_eq!(a.len(), 64);
        // 与 TS 的 `createHash('sha256').update(`${key}\0${logTime}`)` 等价
        assert_eq!(a, super::sha256_hex(b"sess\x0012:00:00.0"));
    }
}

/* ═══════════ 今日会话摘要（src/main/sessionRecap.ts） ═══════════ */

/// [`session_recap_from`] 需要的战绩行（TS 的
/// `{ ts, result, bgPlace?, bgRating? }` 结构化子集）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SessionMatchRow<'a> {
    pub ts: i64,
    pub result: &'a str,
    pub bg_place: Option<i64>,
    pub bg_rating: Option<i64>,
}

/// TS `matchStreakFrom`：从最新记录往回数同结果次数；平局打断。
fn match_streak_from(rows: &[SessionMatchRow<'_>]) -> Option<StreakVM> {
    let mut newest: Vec<&SessionMatchRow<'_>> = rows.iter().collect();
    // TS 用 `sort((a,b)=>b.ts-a.ts)`：Array.prototype.sort 是稳定排序，`sort_by_key` 同样稳定
    newest.sort_by_key(|m| std::cmp::Reverse(m.ts));
    let first = newest.first()?.result;
    let result = match first {
        "WON" => StreakResult::Won,
        "LOST" => StreakResult::Lost,
        _ => return None,
    };
    let mut count = 0;
    for m in newest {
        if m.result != first {
            break;
        }
        count += 1;
    }
    (count > 0).then_some(StreakVM { result, count })
}

/// TS `sessionRecapFrom`：今日会话摘要（本地日历日）。
///
/// `local_day_start` 与 [`Tracker::local_offset`] 同一注入口径
/// （TS 是 `new Date(now).setHours(0,0,0,0)`）。
#[must_use]
pub fn session_recap_from(
    matches: &[SessionMatchRow<'_>],
    now: i64,
    local_day_start: &dyn Fn(i64) -> i64,
) -> SessionRecapVM {
    let start_ts = local_day_start(now);
    let today: Vec<SessionMatchRow<'_>> = matches
        .iter()
        .copied()
        .filter(|m| m.ts >= start_ts)
        .collect();
    let mut wins = 0;
    let mut losses = 0;
    let mut tied = 0;
    let mut bg_sum = 0;
    let mut bg_games = 0;
    let mut bg_top1 = 0;
    let mut bg_top4 = 0;
    let mut bg_places = vec![0i64; 8];
    let mut rated: Vec<(i64, i64)> = Vec::new();
    for m in &today {
        match m.result {
            "WON" => wins += 1,
            "LOST" => losses += 1,
            "TIED" => tied += 1,
            _ => {}
        }
        if let Some(place) = m.bg_place.filter(|p| *p > 0) {
            bg_sum += place;
            bg_games += 1;
            let idx = (place.clamp(1, 8) - 1) as usize;
            bg_places[idx] += 1;
            if place == 1 {
                bg_top1 += 1;
            }
            if place <= 4 {
                bg_top4 += 1;
            }
        }
        if let Some(rating) = m.bg_rating.filter(|r| *r > 0) {
            rated.push((m.ts, rating));
        }
    }
    let streak = match_streak_from(&today);
    let bg_rating_delta = if rated.len() >= 2 {
        rated.sort_by_key(|(ts, _)| *ts);
        Some(rated[rated.len() - 1].1 - rated[0].1)
    } else {
        None
    };
    SessionRecapVM {
        wins,
        losses,
        tied,
        streak,
        bg_games,
        bg_avg_place: (bg_games > 0)
            .then(|| (bg_sum as f64 / bg_games as f64 * 10.0).round() / 10.0),
        bg_places: (bg_games > 0).then_some(bg_places),
        bg_top1: (bg_games > 0).then_some(bg_top1),
        bg_top4: (bg_games > 0).then_some(bg_top4),
        bg_rating_delta,
    }
}

impl Tracker {
    /// 今日会话摘要（TS `sessionRecapFrom(matches.list(), now)`）。
    ///
    /// 战绩来自 `hm-data::matches`（W1-stores），故由调用方把行喂进来；
    /// 时钟与本地时区走 [`Tracker`] 上的两个注入点。
    #[must_use]
    pub fn session_vm(&self, matches: &[SessionMatchRow<'_>]) -> SessionRecapVM {
        session_recap_from(matches, self.now_ms(), &|ts| {
            self.local_offset.local_day_start_ms(ts)
        })
    }

    /// 组装一条战绩（TS `buildMatchRecord(result, turns)` 的常用形）。
    #[must_use]
    pub fn match_record(&self, result: &str, turns: i64) -> MatchRecord {
        self.build_match_record(result, turns, None, None)
    }
}

#[cfg(test)]
mod session_tests {
    use super::{session_recap_from, SessionMatchRow};
    use crate::log::time::day_start_ms;
    use crate::types::StreakResult;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    #[test]
    fn recap_counts_only_today_and_derives_streak() {
        let now = 1_789_819_200_000; // 2026-09-19T12:00:00Z
        let today = day_start_ms(now);
        let rows = [
            SessionMatchRow {
                ts: today - DAY,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 1,
                result: "LOST",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 2,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 3,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 4,
                result: "TIED",
                ..SessionMatchRow::default()
            },
        ];
        let vm = session_recap_from(&rows, now, &day_start_ms);
        assert_eq!((vm.wins, vm.losses, vm.tied), (2, 1, 1), "昨天那局不计");
        // 最新一条是 TIED → 连胜链被打断
        assert!(vm.streak.is_none());
        assert_eq!(vm.bg_games, 0);
        assert!(vm.bg_places.is_none());
    }

    #[test]
    fn recap_aggregates_bg_places_and_rating_delta() {
        let now = 1_789_819_200_000;
        let today = day_start_ms(now);
        let rows = [
            SessionMatchRow {
                ts: today + 1,
                result: "WON",
                bg_place: Some(1),
                bg_rating: Some(8000),
            },
            SessionMatchRow {
                ts: today + 2,
                result: "WON",
                bg_place: Some(4),
                bg_rating: None,
            },
            SessionMatchRow {
                ts: today + 3,
                result: "LOST",
                bg_place: Some(7),
                bg_rating: Some(8120),
            },
        ];
        let vm = session_recap_from(&rows, now, &day_start_ms);
        assert_eq!(vm.bg_games, 3);
        assert_eq!(vm.bg_top1, Some(1));
        assert_eq!(vm.bg_top4, Some(2));
        assert_eq!(vm.bg_rating_delta, Some(120));
        let avg = vm.bg_avg_place.expect("有战棋局就有场均");
        assert!((avg - 4.0).abs() < 1e-9, "(1+4+7)/3 = 4.0，四舍五入到一位");
        assert_eq!(
            vm.bg_places,
            Some(vec![1, 0, 0, 1, 0, 0, 1, 0]),
            "名次墙下标 0 = 第 1 名"
        );
        let s = vm.streak.expect("最新是 LOST");
        assert_eq!((s.result, s.count), (StreakResult::Lost, 1));
    }
}
