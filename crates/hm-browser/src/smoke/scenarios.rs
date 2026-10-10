//! 冒烟场景：构造起真实 Chromium 需要的 `window.__HM_SCENARIO__`（逐项平移 `scripts/cascade-smoke/scenarios.mjs`）。
//!
//! `state` 以 `crates/hm-core/tests/fixtures/appstate.sample.json`（契约回环测试用的「每个可选字段都有值」夹具）为底，
//! 只覆盖每条冒烟检查需要的少数字段；`i18n` 换成仓库当前的真实词典（`locales/<lang>.json`）。
//! 键序、`undefined` 键、数字都照 JS 的对象展开与 `JSON.stringify` 口径（见 [`crate::json`]），注入页面的 JSON 与 JS 版逐字相同。

use std::path::Path;

use crate::browser::{Ctx, R};
use crate::jobj;
use crate::json::{js_round, J};

/// 11 个职业（口径同 hm-core CardClass）
const CLASSES: [&str; 11] = [
    "MAGE",
    "WARRIOR",
    "ROGUE",
    "HUNTER",
    "PALADIN",
    "PRIEST",
    "SHAMAN",
    "WARLOCK",
    "DRUID",
    "DEMONHUNTER",
    "DEATHKNIGHT",
];

const MIN: i64 = 60 * 1000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;
/// `Date.UTC(2026, 8, 24, 12, 0, 0)`
const NOW: i64 = 1_790_251_200_000;
/// `Date.UTC(2026, 8, 24, 11, 50, 0)`
const OVERLAY_MATCH_STARTED_AT: i64 = 1_790_250_600_000;

pub fn load_json(repo: &Path, rel: &str) -> R<J> {
    let path = repo.join(rel);
    let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
    J::parse(&text).ctx(&format!("解析 {}", path.display()))
}

fn class(i: usize) -> &'static str {
    CLASSES[i % CLASSES.len()]
}

/// 战绩：MAGE 126 胜 34 负（≥100 胜的职业桶），其余职业各 6 胜 4 负（凑 >150 行可滚动）。
fn build_matches(now: i64) -> J {
    let mut records = Vec::new();
    let mut ts = now - 1000 * 60 * 60 * 24 * 90;
    let mut push = |my: &str, opp: &str, result: &str, i: i64| {
        ts += 1000 * 60 * (37 + (i % 11));
        records.push(jobj! {
            "ts" => ts,
            "sourceKey" => format!("smoke-{my}-{opp}-{i}"),
            "gameType" => "GT_RANKED",
            "formatType" => "FT_STANDARD",
            "myClass" => my,
            "oppClass" => opp,
            "myName" => "Player",
            "oppName" => format!("Opp{i}"),
            "result" => result,
            "turns" => 8 + (i % 6),
            "durationSec" => 300 + (i % 5) * 240,
            "deckCode" => J::Undef,
            "coinPlay" => if i % 2 == 0 { "coin" } else { "play" },
        });
    };
    for i in 0..126 {
        push("MAGE", class(i), "WON", i as i64);
    }
    for i in 0..34 {
        push("MAGE", class(i), "LOST", i as i64);
    }
    for klass in &CLASSES[1..] {
        for i in 0..6 {
            push(klass, "MAGE", "WON", i);
        }
        for i in 0..4 {
            push(klass, "MAGE", "LOST", i);
        }
    }
    J::Arr(records)
}

/// 战棋单人局：36 个英雄各 2 局（名次 1..8 轮转），再配 40 局构筑。
fn build_bg_matches(now: i64) -> J {
    let mut records = Vec::new();
    let mut ts = now - 1000 * 60 * 60 * 24 * 30;
    for i in 0..72i64 {
        ts += 1000 * 60 * (31 + (i % 7));
        let hero = format!("{:02}", (i % 36) + 1);
        let place = (i % 8) + 1;
        records.push(jobj! {
            "ts" => ts,
            "sourceKey" => format!("smoke-bg-{i}"),
            "gameType" => "GT_BATTLEGROUNDS",
            "formatType" => "FT_WILD",
            "myName" => "Player",
            "oppName" => "",
            "result" => if place <= 4 { "WON" } else { "LOST" },
            "turns" => 10 + (i % 6),
            "durationSec" => 900 + (i % 5) * 120,
            "bgPlace" => place,
            "bgHeroCardId" => format!("BG_SMOKE_HERO_{hero}"),
            "bgHeroName" => format!("Smoke Hero {hero}"),
        });
    }
    for i in 0..40usize {
        let n = i as i64;
        ts += 1000 * 60 * (37 + (n % 11));
        records.push(jobj! {
            "ts" => ts,
            "sourceKey" => format!("smoke-bg-ranked-{i}"),
            "gameType" => "GT_RANKED",
            "formatType" => "FT_STANDARD",
            "myClass" => class(i),
            "oppClass" => class(i + 3),
            "myName" => "Player",
            "oppName" => format!("Opp{i}"),
            "result" => if i % 3 == 0 { "LOST" } else { "WON" },
            "turns" => 8 + (n % 6),
            "durationSec" => 300 + (n % 5) * 240,
            "coinPlay" => if i % 2 == 0 { "coin" } else { "play" },
        });
    }
    J::Arr(records)
}

/// 健康态的宿主面（炉石在跑、日志配置就绪、侧车已附加、无边框窗口在前台、云端数据刚拉取过）。
fn healthy_hs(base: &J, now: i64, overrides: J) -> J {
    let mr = base.at(&["hs", "memReader"]);
    jobj! {
        "appVersion" => base.at(&["hs", "appVersion"]),
        "hsPath" => "C:\\Program Files (x86)\\Hearthstone",
        "logsDir" => "C:\\Program Files (x86)\\Hearthstone\\Logs\\Hearthstone_2026_09_23_19_42_11",
        "scene" => "HUB",
        "processRunning" => true,
        "updateSourceConfigured" => false,
        "cloudStatsUpdatedAt" => now - 3 * HOUR,
        "cloudStatsFetchedAt" => now - 18 * MIN,
        "memReader" => jobj! {
            "attached" => true,
            "scene" => mr.get("scene"),
            "rankDetail" => mr.get("rankDetail"),
            "sidecarVersion" => mr.get("sidecarVersion"),
            "sidecarImpl" => mr.get("sidecarImpl"),
            "offsetsSource" => mr.get("offsetsSource"),
            "offsetsSchema" => mr.get("offsetsSchema"),
            "capabilities" => mr.get("capabilities"),
        },
        "hsWindow" => base.at(&["hs", "hsWindow"]).spread(jobj! {
            "mode" => "borderless",
            "foreground" => true,
            "minimized" => false,
        }),
        "arenaRunsTotal" => 6,
        "arenaSeason" => jobj! {
            "games" => 34,
            "wins" => 21,
            "losses" => 13,
            "avgWins" => 4.2,
            "avgScore" => 56.3,
            "highWins" => 9,
            "startTs" => now - 19 * DAY,
        },
    }
    .spread(overrides)
}

/// 竞技场职业梯队：11 个职业（playerClass 小写、wr 为百分数），按胜率降序（稳定排序）。
fn arena_ladder(seed: i64) -> J {
    let mut rows: Vec<(f64, J)> = CLASSES
        .iter()
        .enumerate()
        .map(|(i, klass)| {
            let i = i as i64;
            let games = 20_000 + ((i * 7_919 + seed * 104_729) % 80_000);
            let wr = 44.0 + (((i * 37 + seed * 11) % 120) as f64) / 10.0;
            let wins = js_round((games as f64 * wr) / 100.0);
            (
                wr,
                jobj! { "playerClass" => klass.to_lowercase(), "games" => games, "wins" => wins, "wr" => wr },
            )
        })
        .collect();
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    J::Arr(rows.into_iter().map(|(_, v)| v).collect())
}

/// WASM 主窗的状态页与侧栏胶囊读宿主算好的 `status.page` / `status.health`：换成与本场景一致的结论条、err 行与胶囊。
/// `err_rows`：`[行 id, 组, 行名文案键, 短因原文]`，第一条是结论条复述的那条。
fn wasm_status(state: J, tone: &str, err_rows: &[[&str; 4]]) -> J {
    let status = state.get("status").clone();
    if !status.get("page").truthy() || !status.get("health").truthy() {
        return state;
    }
    let rows: Vec<J> = err_rows
        .iter()
        .map(|[id, group, _, reason]| {
            jobj! {
                "id" => *id,
                "group" => *group,
                "tone" => "err",
                "text" => jobj! { "raw" => *reason },
                "actions" => J::Arr(vec![]),
            }
        })
        .collect();
    let first = err_rows.first();
    let vars = first.map_or(J::Undef, |f| {
        jobj! { "row" => jobj! { "key" => f[2] }, "reason" => jobj! { "raw" => f[3] } }
    });
    let lead = if tone == "ok" {
        jobj! { "key" => "status.hero.ok" }
    } else if err_rows.len() > 1 {
        jobj! { "key" => "status.hero.errRows", "vars" => vars, "plural" => err_rows.len() }
    } else {
        jobj! { "key" => "status.hero.errRow", "vars" => vars }
    };
    let pill = if tone == "ok" {
        jobj! { "key" => "status.health.ok", "plural" => false }
    } else {
        jobj! { "key" => "status.health.errors", "n" => err_rows.len(), "plural" => true }
    };
    let health = status.get("health").spread(jobj! {
        "kind" => tone,
        "err" => err_rows.len(),
        "warn" => 0,
        "unknown" => 0,
        "firstErr" => first.map_or(J::Undef, |f| J::from(f[0])),
        "firstWarn" => J::Undef,
        "firstUnknown" => J::Undef,
        "pill" => pill,
    });
    let page = status.get("page").spread(jobj! {
        "rows" => J::Arr(rows),
        "hero" => jobj! {
            "tone" => tone,
            "lead" => lead,
            "fixes" => if tone == "ok" { J::Arr(vec![]) } else { status.at(&["page", "hero", "fixes"]).clone() },
        },
    });
    let new_status = status.spread(jobj! {
        "onboarding" => J::Undef,
        "health" => health,
        "page" => page,
    });
    state.spread(jobj! { "status" => new_status })
}

/// 出厂用户的健康态 AppState：引导已走完、不在对局、可选集成关闭，状态页全绿。
fn healthy_state(base: &J, state: &J, lang: &str, now: i64) -> J {
    let db = base.get("cardsDb");
    state.spread(jobj! {
        "settings" => base.get("settings").spread(jobj! {
            "lang" => lang,
            "uiMode" => "normal",
            "onboardingDone" => true,
            "onboardingStep" => 5,
            "overlayHintsSeen" => 9,
            "lastSeenVersion" => base.at(&["hs", "appVersion"]),
            "overlayEnabled" => true,
            "clickThroughLocked" => false,
            "overlayPreview" => false,
            "obsEnabled" => false,
            "twitchEnabled" => false,
            "httpOverlayEnabled" => false,
            "memoryReaderEnabled" => true,
            "cloudStatsEnabled" => true,
        }),
        "hs" => healthy_hs(base, now, J::obj()),
        "cardsDb" => jobj! {
            "status" => "ready",
            "locale" => if lang == "en-US" { "enUS" } else { "zhCN" },
            "count" => db.get("count"),
            "source" => db.get("source"),
            "build" => db.get("build"),
            "firestone" => db.get("firestone"),
        },
        "game" => jobj! { "inGame" => false, "turn" => 0, "myTurn" => false, "myThinkSec" => 0, "oppThinkSec" => 0 },
        "cloud" => base.get("cloud").spread(jobj! {
            "degraded" => false,
            "archetypesStale" => false,
            "arenaClasses" => jobj! { "underground" => arena_ladder(1), "normal" => arena_ladder(2) },
        }),
    })
}

/// 地下竞技场 / 战棋 / 天梯三类行混排，每 4 行挂一条笔记。
fn build_mixed_matches(now: i64) -> J {
    let mut records = Vec::new();
    let mut ts = now - 1000 * 60 * 60 * 24 * 7;
    for i in 0..24usize {
        let n = i as i64;
        ts += 1000 * 60 * (29 + (n % 9));
        let kind = i % 3;
        let note = if i % 4 == 1 {
            J::from(format!("smoke note {i}"))
        } else {
            J::Undef
        };
        let won = if i % 2 == 1 { "WON" } else { "LOST" };
        if kind == 0 {
            records.push(jobj! {
                "ts" => ts,
                "sourceKey" => format!("mix-bg-{i}"),
                "gameType" => "GT_BATTLEGROUNDS",
                "formatType" => "FT_WILD",
                "myName" => "Player",
                "oppName" => "",
                "result" => won,
                "turns" => 11,
                "durationSec" => 1100,
                "bgPlace" => (i % 8) + 1,
                "bgHeroCardId" => format!("BG_SMOKE_HERO_{i}"),
                "bgHeroName" => format!("Smoke Hero {i}"),
                "note" => note,
            });
        } else {
            records.push(jobj! {
                "ts" => ts,
                "sourceKey" => format!("mix-{}-{i}", if kind == 1 { "ua" } else { "rk" }),
                "gameType" => if kind == 1 { "GT_UNDERGROUND_ARENA" } else { "GT_RANKED" },
                "formatType" => "FT_STANDARD",
                "myClass" => class(i),
                "oppClass" => class(i + 4),
                "myName" => "Player",
                "oppName" => format!("Opp{i}"),
                "result" => won,
                "turns" => 9,
                "durationSec" => 480,
                "coinPlay" => if i % 2 == 1 { "coin" } else { "play" },
                "note" => note,
            });
        }
    }
    J::Arr(records)
}

/// 一轮已结束的 26 张选牌，含 1280 宽三列时会被截的英文长卡名。
const ARENA_PICK_NAMES: [&str; 26] = [
    "Afflicted Devastator",
    "Ominous Nightmares",
    "Sir Finley, Sea Guide",
    "Frostbitten Freebooter",
    "Mistress of Mixtures",
    "Flame Imp",
    "Sunfury Protector",
    "Reliquary of Souls",
    "Cathedral of Atonement",
    "Nightshade Tea",
    "Brann Bronzebeard",
    "Snowfury Giant",
    "Ravenous Felhunter",
    "Crystalsmith Kangor",
    "Stormpike Quartermaster",
    "Frost Nova",
    "Arcane Intellect",
    "Nerubian Egg",
    "Tomb Warden",
    "Loatheb",
    "Devouring Ectoplasm",
    "Demolisher",
    "Infested Watcher",
    "Plague Scientist",
    "Earthen Ring Farseer",
    "Dragonbane Shot",
];

fn build_arena_runs(now: i64) -> J {
    let picks: Vec<J> = ARENA_PICK_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| {
            jobj! {
                "cardId" => format!("SMOKE_PICK_{i}"),
                "name" => *name,
                "cost" => (i % 9) + 1,
                "wr" => 45 + (i % 13),
                "n" => 900 + i * 17,
                "wrKind" => "deck",
                "rankScore" => 48 + (i % 9),
            }
        })
        .collect();
    J::Arr(vec![jobj! {
        "id" => "run-smoke-1",
        "startTs" => now - 1000 * 60 * 60 * 26,
        "heroCardId" => "HERO_08",
        "heroName" => "Jaina Proudmoore",
        "picks" => J::Arr(picks),
        "done" => true,
        "mode" => "normal",
        "format" => "normal",
        "wins" => 5,
        "losses" => 3,
        "score" => 55.2,
    }])
}

/// 卡组库长短名混排。
fn build_deck_lib(now: i64) -> J {
    let names = [
        ("冰法 · 天梯上分", "MAGE"),
        (
            "Cannon Warrior (Legend #412 list, updated after patch 36.4)",
            "WARRIOR",
        ),
        ("亡语牧", "PRIEST"),
        ("奥秘骑 — 狂野实验版（别删）", "PALADIN"),
        ("Rogue", "ROGUE"),
    ];
    J::Arr(
        names
            .iter()
            .enumerate()
            .map(|(i, (name, klass))| {
                let n = i as i64;
                jobj! {
                    "id" => format!("smoke-deck-{i}"),
                    "name" => *name,
                    "code" => format!("AAECAf0EBsmoke{i}"),
                    "klass" => *klass,
                    "tags" => J::Arr(vec![]),
                    "notes" => "",
                    "createdAt" => now - (40 - n * 5) * 86_400_000,
                    "updatedAt" => now - (10 - n) * 86_400_000,
                }
            })
            .collect(),
    )
}

/* ───────────── 悬浮层场景（IR2 r7-overlay：贴屏部件与面板的几何互避） ───────────── */

/// 真实金标形态的 9 张对手手牌（下标 2 是生成、已预备、被增益的已揭示牌）。
fn golden_opp_hand() -> Vec<J> {
    let turns = [1, 3, 3, 5, 7, 9, 11, 11, 11];
    turns
        .iter()
        .enumerate()
        .map(|(i, turn)| {
            let base = jobj! { "turn" => *turn, "origin" => "drawn", "pos" => i + 1 };
            match i {
                2 => base.spread(jobj! {
                    "origin" => "created",
                    "prepared" => true,
                    "cardId" => "EX1_012",
                    "name" => "Bloodmage Thalnos",
                    "cost" => 2,
                    "buffs" => J::Arr(vec![jobj! { "cardId" => "EX1_009e", "name" => "Enrage" }]),
                    "turnsInHand" => 3,
                }),
                4 | 7 => base.spread(jobj! { "origin" => "created", "creatorCardId" => "TLC_461" }),
                6 => base.spread(jobj! {
                    "cardId" => "EX1_287",
                    "name" => "Counterspell",
                    "cost" => 3,
                    "markers" => J::Arr(vec![J::from("SECRET")]),
                }),
                _ => base,
            }
        })
        .collect()
}

fn smoke_card_id(i: usize) -> String {
    format!("SMOKE_{i:03}")
}

/// n 张的构筑卡组 VM（卡图 404 时行照常排版）。
fn smoke_deck(n: usize, extra: J) -> J {
    let cards: Vec<J> = (0..n)
        .map(|i| {
            jobj! {
                "cardId" => smoke_card_id(i),
                "name" => format!("Smoke Card {}", i + 1),
                "cost" => i % 8,
                "remaining" => 1,
                "initial" => 1,
                "rarity" => "COMMON",
            }
        })
        .collect();
    jobj! {
        "name" => "Smoke Deck",
        "code" => "AAA",
        "source" => "manual",
        "unknownCount" => 0,
        "sideboards" => J::Arr(vec![]),
        "createdCards" => J::Arr(vec![]),
        "cards" => J::Arr(cards),
        "totalRemaining" => n,
        "handSize" => 0,
        "hand" => J::Arr(vec![]),
        "topKnown" => J::Arr(vec![]),
        "bottomKnown" => J::Arr(vec![]),
    }
    .spread(extra)
}

fn overlay_base(repo: &Path, lang: &str, i18n: J, settings: &J) -> R<J> {
    let defaults = load_json(
        repo,
        "crates/hm-app/tests/fixtures/ts-default-settings.json",
    )?;
    Ok(jobj! {
        "seq" => 1,
        "arenaRevision" => 0,
        "matchesRevision" => 0,
        "lang" => lang,
        "i18n" => i18n,
        "settings" => defaults.spread(jobj! { "lang" => lang }).spread(settings.clone()),
        "hs" => jobj! {
            "processRunning" => true,
            "scene" => "GAMEPLAY",
            "updateSourceConfigured" => false,
            "hsWindow" => jobj! { "client" => J::obj(), "updatedAt" => 1 },
        },
        "cardsDb" => J::obj(),
        "deck" => J::Null,
        "opp" => jobj! {
            "handSize" => 0,
            "deckCount" => 30,
            "played" => J::Arr(vec![]),
            "summoned" => J::Arr(vec![]),
            "hand" => J::Arr(vec![]),
            "deck" => J::Arr(vec![]),
            "mulliganCount" => 0,
            "deckImported" => false,
            "deckModelReliable" => false,
        },
        "game" => jobj! { "inGame" => false },
        "secrets" => J::Null,
        "grave" => J::Null,
        "board" => J::Null,
        "counters" => J::Null,
        "effects" => J::Null,
        "discover" => J::Null,
        "session" => J::Null,
        "bg" => J::Null,
        "bgPool" => J::Null,
        "metaStats" => J::Null,
        "metaStatsSources" => J::Null,
        "metaStatsSample" => false,
        "cloud" => J::Null,
    })
}

fn overlay_game() -> J {
    jobj! {
        "inGame" => true,
        "turn" => 7,
        "myTurn" => true,
        "myThinkSec" => 0,
        "oppThinkSec" => 0,
        "gameType" => "GT_RANKED",
        "formatType" => "FT_STANDARD",
        "matchStartedAt" => OVERLAY_MATCH_STARTED_AT,
    }
}

fn overlay_secrets() -> J {
    let cand = |id: &str, name: &str, trigger: &str| {
        jobj! {
            "cardId" => id,
            "name" => name,
            "cost" => 3,
            "possible" => true,
            "triggers" => J::Arr(vec![J::from(trigger)]),
        }
    };
    jobj! {
        "count" => 1,
        "known" => J::Arr(vec![]),
        "candidates" => J::Arr(vec![
            cand("EX1_287", "Counterspell", "SPELL_PLAYED"),
            cand("EX1_294", "Mirror Entity", "MINION_PLAYED"),
            cand("EX1_289", "Ice Barrier", "ATTACK"),
        ]),
    }
}

fn wrap(label: &str, state: J) -> J {
    jobj! { "label" => label, "state" => state, "matches" => J::Arr(vec![]), "archived" => J::Arr(vec![]) }
}

/// 悬浮层场景：ovl-constructed | ovl-mulligan | ovl-waiting；`settings` 覆盖出厂设置。
fn overlay_scenario(name: &str, repo: &Path, lang: &str, i18n: J, settings: &J) -> R<J> {
    let mut st = overlay_base(repo, lang, i18n, settings)?;
    if name == "ovl-waiting" {
        st.get_mut("hs").set("scene", "HUB");
        return Ok(wrap("overlay", st));
    }
    st.set("game", overlay_game());
    st.set("deck", smoke_deck(30, J::obj()));
    let opp = st.get("opp").spread(jobj! {
        "klass" => "MAGE",
        "handSize" => 9,
        "deckCount" => 17,
        "hand" => J::Arr(golden_opp_hand()),
    });
    st.set("opp", opp);
    st.set("secrets", overlay_secrets());
    if name == "ovl-mulligan" {
        let game = st
            .get("game")
            .spread(jobj! { "turn" => 1, "myTurn" => false, "duringMulligan" => true });
        st.set("game", game);
        let mut hand = golden_opp_hand();
        hand.truncate(3);
        let opp = st
            .get("opp")
            .spread(jobj! { "handSize" => 3, "hand" => J::Arr(hand) });
        st.set("opp", opp);
        st.set("secrets", J::Null);
        let mulligan: Vec<J> = (0..4usize)
            .map(|i| {
                jobj! {
                    "cardId" => smoke_card_id(i),
                    "name" => format!("Smoke Card {}", i + 1),
                    "cost" => i,
                    "pos" => i + 1,
                }
            })
            .collect();
        st.set(
            "deck",
            smoke_deck(30, jobj! { "mulliganHand" => J::Arr(mulligan) }),
        );
    }
    Ok(wrap("overlay", st))
}

fn locale_file(lang: &str) -> &'static str {
    if lang == "en-US" {
        "locales/en-US.json"
    } else {
        "locales/zh-CN.json"
    }
}

/// 场景名：modal | logconfig-error | matches-table | matches-bg | matches-export | status-ok | status-err-many
/// | arena-ladder | settings-expert | matches-fail | matches-mixed | arena-runs | decklib-long
/// | settings-normal | skin-write-fail | skin-refusals | skin-pick-cancel（A10 W-main）
/// | schema-fail | skin-write-fail-custom | skin-refusals-more（R15b1-X2，A10-W-11 起）
/// | ovl-constructed | ovl-mulligan | ovl-waiting（悬浮层）。`settings` 只作用于悬浮层场景。
pub fn scenario(name: &str, repo: &Path, lang: &str, settings: &J) -> R<J> {
    let i18n = load_json(repo, locale_file(lang))?;
    if name.starts_with("ovl-") {
        return overlay_scenario(name, repo, lang, i18n, settings);
    }
    let base = load_json(repo, "crates/hm-core/tests/fixtures/appstate.sample.json")?;
    let now = NOW;
    let state = base.spread(jobj! { "lang" => lang, "i18n" => i18n, "seq" => 1 });
    let expert = |state: &J| {
        let settings = state.get("settings").spread(jobj! { "uiMode" => "expert" });
        state.spread(jobj! { "settings" => settings })
    };
    let sc = match name {
        "modal" => wrap("main", state),
        "logconfig-error" => {
            let long_err = "Configuration failed: EPERM: operation not permitted, open 'C:\\Users\\Alice\\AppData\\Local\\Blizzard\\Hearthstone\\log.config' · 2 errors in the last 5 minutes · retrying with backoff";
            let hs = state.get("hs").spread(jobj! {
                "logConfigError" => long_err,
                "logConfigChanged" => false,
                "processRunning" => false,
            });
            let st = wasm_status(
                state.spread(jobj! { "hs" => hs }),
                "err",
                &[["st-logconfig", "game", "status.logConfig", long_err]],
            );
            wrap("main", st)
        }
        "matches-table" | "matches-export" => {
            let mut sc = jobj! { "label" => "main", "state" => state, "matches" => build_matches(now), "archived" => J::Arr(vec![]) };
            if name == "matches-export" {
                sc.set(
                    "exportPath",
                    "C:\\Users\\Alice\\Documents\\HearthMate\\exports\\matches-underground-arena-and-battlegrounds-duo-20260924-full.csv",
                );
            }
            sc
        }
        "matches-bg" => {
            jobj! { "label" => "main", "state" => state, "matches" => build_bg_matches(now), "archived" => J::Arr(vec![]) }
        }
        "status-ok" => wrap(
            "main",
            wasm_status(healthy_state(&base, &state, lang, now), "ok", &[]),
        ),
        "status-err-many" => {
            let healthy = healthy_state(&base, &state, lang, now);
            let hs = healthy_hs(
                &base,
                now,
                jobj! {
                    "logConfigChanged" => true,
                    "processDetectionError" => true,
                    "hotkeyRegisterError" => "Control+Shift+Alt+F12",
                    "autoLaunchError" => "registry write denied",
                    "pendingMatchWrites" => jobj! { "retrying" => 2, "failed" => 1, "spillError" => "EACCES: permission denied" },
                    "storeIssues" => J::Arr(vec![
                        jobj! {
                            "store" => "matches",
                            "kind" => "corrupt",
                            "ts" => now - HOUR,
                            "backup" => "matches.json.corrupt-1789819200000",
                            "dropped" => 3,
                            "total" => 1204,
                        },
                        jobj! { "store" => "decks", "kind" => "persist-failed", "ts" => now - HOUR, "detail" => "disk full" },
                    ]),
                    "loopHealth" => jobj! {
                        "restarts" => 3,
                        "loops" => J::Arr(vec![
                            jobj! { "name" => "watcher", "restarts" => 2, "lastTickAt" => now - 5000 },
                            jobj! { "name" => "memory", "restarts" => 1 },
                        ]),
                    },
                    "updateAvailable" => "v0.9.3",
                    "updateSourceConfigured" => true,
                },
            );
            let cloud = healthy
                .get("cloud")
                .spread(jobj! { "archetypesStale" => true, "archetypesPatch" => "36.2" });
            let game = healthy
                .get("game")
                .spread(jobj! { "localUnresolved" => true });
            let st = healthy.spread(jobj! { "hs" => hs, "cloud" => cloud, "game" => game });
            let st = wasm_status(
                st,
                "err",
                &[
                    [
                        "st-store",
                        "data",
                        "status.storeIssue",
                        "matches: corrupt, 3 / 1204 dropped (backup matches.json.corrupt-1789819200000) · decks: persist-failed (disk full)",
                    ],
                    ["st-process", "game", "status.process", "process detection failed"],
                    ["st-pending-matches", "data", "status.pendingMatches", "EACCES: permission denied"],
                    ["st-hotkey", "system", "status.hotkey", "Control+Shift+Alt+F12"],
                    ["st-autolaunch", "system", "status.autoLaunch", "registry write denied"],
                ],
            );
            wrap("main", st)
        }
        "arena-ladder" => {
            let healthy = healthy_state(&base, &state, lang, now);
            let mut sc = wrap("main", expert(&healthy));
            sc.set("arenaRuns", J::Arr(vec![]));
            sc
        }
        "settings-expert" => wrap("main", expert(&state)),
        "matches-fail" => {
            let mut sc = wrap("main", state);
            sc.set("fail", jobj! { "get_match_page" => "reject" });
            sc
        }
        "matches-mixed" => {
            jobj! { "label" => "main", "state" => state, "matches" => build_mixed_matches(now), "archived" => J::Arr(vec![]) }
        }
        "arena-runs" => {
            let mut sc = wrap("main", expert(&state));
            sc.set("arenaRuns", build_arena_runs(now));
            sc
        }
        "decklib-long" => {
            let mut sc = wrap("main", expert(&state));
            sc.set("deckLib", build_deck_lib(now));
            sc
        }
        // A10 W-main（见 [`super::wmain`]）：样例帧本身就是普通模式
        "settings-normal" => wrap("main", state),
        "skin-write-fail" => {
            let mut sc = wrap("main", expert(&state));
            sc.set(
                "fail",
                jobj! { "set_setting" => jobj! { "ok" => false, "error" => "mock-refused" } },
            );
            sc
        }
        "skin-refusals" | "skin-pick-cancel" => {
            // 取图按钮依赖 skinBgMode=image，否则禁用
            let settings = state
                .get("settings")
                .spread(jobj! { "uiMode" => "expert", "skinBgMode" => "image" });
            let mut sc = wrap("main", state.spread(jobj! { "settings" => settings }));
            let fail = if name == "skin-refusals" {
                jobj! {
                    "skin_preset_list" => jobj! { "ok" => false, "error" => "mock-list-refused" },
                    "skin_pick_image" => jobj! { "ok" => false, "error" => "baddata" },
                }
            } else {
                jobj! { "skin_pick_image" => jobj! { "ok" => false, "error" => "cancel" } }
            };
            sc.set("fail", fail);
            sc
        }
        // R15b1-X2（见 [`super::wmain`] 的 A10-W-11 起）：设置页元数据拉取失败；W-11 在页内撤掉 fail 模拟宿主恢复
        "schema-fail" => {
            let mut sc = wrap("main", state);
            sc.set(
                "fail",
                jobj! { "get_settings_ui_schema" => jobj! { "ok" => false, "error" => "mock-schema-refused" } },
            );
            sc
        }
        "skin-write-fail-custom" => {
            // 外观不在出厂值（强调色洋红），「全部重置外观」的预览才看得出变化；帧里宿主那一套 VM 同步换成洋红
            let accent = "#d94f9a";
            let settings = state
                .get("settings")
                .spread(jobj! { "uiMode" => "expert", "skinAccent" => accent });
            let skin = state.get("skin");
            let vars = skin
                .at(&["main", "cssVars"])
                .spread(jobj! { "--hm-accent" => accent });
            let main = skin.get("main").spread(jobj! { "cssVars" => vars });
            let skin = skin.spread(jobj! { "main" => main });
            let mut sc = wrap(
                "main",
                state.spread(jobj! { "settings" => settings, "skin" => skin }),
            );
            sc.set(
                "fail",
                jobj! { "set_setting" => jobj! { "ok" => false, "error" => "mock-refused" } },
            );
            sc
        }
        "skin-refusals-more" => {
            // 移除底图要 skinBgMode=image 且已有底图；删除预设要列表里有一个用户槽（fail 回成功信封当固定回包）
            let settings = state.get("settings").spread(jobj! {
                "uiMode" => "expert",
                "skinBgMode" => "image",
                "skinBgImage" => "C:\\Users\\player\\Pictures\\hm-smoke-bg.png",
            });
            let mut sc = wrap("main", state.spread(jobj! { "settings" => settings }));
            let user_preset = jobj! {
                "id" => "smoke-user-1",
                "name" => "Smoke preset",
                "createdAt" => now - HOUR,
                "updatedAt" => now - HOUR,
            };
            sc.set(
                "fail",
                jobj! {
                    "skin_preset_list" => jobj! { "schemaVersion" => 1, "presets" => J::Arr(vec![user_preset]), "ok" => true },
                    "skin_preset_delete" => jobj! { "ok" => false, "error" => "mock-delete-refused" },
                    "skin_import" => jobj! { "ok" => false, "error" => "mock-import-refused" },
                    "skin_export" => jobj! { "ok" => false, "error" => "mock-export-refused" },
                    "skin_remove_image" => jobj! { "ok" => false, "error" => "mock-remove-refused" },
                },
            );
            sc
        }
        other => return Err(format!("unknown scenario: {other}")),
    };
    Ok(sc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_is_sorted_by_wr_desc_with_integer_wins() {
        let ladder = arena_ladder(2);
        let wrs: Vec<f64> = ladder.items().iter().map(|r| r.get("wr").num()).collect();
        assert_eq!(wrs.len(), 11);
        assert!(wrs.windows(2).all(|w| w[0] >= w[1]));
        assert!(ladder
            .items()
            .iter()
            .all(|r| r.get("wins").num().fract() == 0.0));
    }

    #[test]
    fn match_records_follow_the_js_shape() {
        let m = build_matches(NOW);
        assert_eq!(m.len(), 126 + 34 + 10 * 10);
        // deckCode 是 undefined：序列化时不出现
        let first = m.idx(0).to_compact();
        assert!(
            first.starts_with(r#"{"ts":1782477420000,"sourceKey":"smoke-MAGE-MAGE-0""#),
            "{first}"
        );
        assert!(!first.contains("deckCode"));
        assert!(
            first.ends_with(r#""durationSec":300,"coinPlay":"coin"}"#),
            "{first}"
        );
    }

    #[test]
    fn opp_hand_spreads_keep_first_position() {
        let hand = golden_opp_hand();
        assert_eq!(
            hand[4].to_compact(),
            r#"{"turn":7,"origin":"created","pos":5,"creatorCardId":"TLC_461"}"#
        );
    }
}
