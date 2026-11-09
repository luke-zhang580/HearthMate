//! 冒烟场景：构造起真实 Chromium 需要的 `window.__HM_SCENARIO__`（逐项平移 `scripts/cascade-smoke/scenarios.mjs`）。
//!
//! `state` 以 `crates/hm-core/tests/fixtures/appstate.sample.json`（契约回环测试用的「每个可选字段都有值」夹具）为底，
//! 只覆盖每条冒烟检查需要的少数字段；`i18n` 换成仓库当前的真实词典（`locales/<lang>.json`）。悬浮层场景（`ovl-*`）
//! 例外：以 hm-ui 回放夹具（宿主导出的整帧）为底，见「悬浮层场景」一节。
//! 键序、`undefined` 键、数字都照 JS 的对象展开与 `JSON.stringify` 口径（见 [`crate::json`]），注入页面的 JSON 与 JS 版逐字相同。

use std::path::Path;

use crate::browser::{Ctx, R};
use crate::jobj;
use crate::json::{self, js_round, JsExt};
use serde_json::Value;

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

pub fn load_json(repo: &Path, rel: &str) -> R<Value> {
    let path = repo.join(rel);
    let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
    json::parse(&text).ctx(&format!("解析 {}", path.display()))
}

fn class(i: usize) -> &'static str {
    CLASSES[i % CLASSES.len()]
}

/// 战绩：MAGE 126 胜 34 负（≥100 胜的职业桶），其余职业各 6 胜 4 负（凑 >150 行可滚动）。
///
/// 来源键按全局序号 `seq` 编（审阅 A11）：胜、负两个循环的 `i` 都从 0 起，旧写法 `smoke-{my}-{opp}-{i}` 让 260 条只剩
/// 186 个不同键（真实存储按来源键去重，界面的展开 / 回放状态又按键索引，一次点击会连带另一行）。`i` 仍只决定 ts / 回合 /
/// 时长 / 对手名 / 先后手，所以首键仍是 `smoke-MAGE-MAGE-0`，时间戳与统计分布不变。
fn build_matches(now: i64) -> Value {
    let mut records = Vec::new();
    let mut ts = now - 1000 * 60 * 60 * 24 * 90;
    let mut seq = 0_usize;
    let mut push = |my: &str, opp: &str, result: &str, i: i64| {
        ts += 1000 * 60 * (37 + (i % 11));
        let key = format!("smoke-{my}-{opp}-{seq}");
        seq += 1;
        records.push(jobj! {
            "ts" => ts,
            "sourceKey" => key,
            "gameType" => "GT_RANKED",
            "formatType" => "FT_STANDARD",
            "myClass" => my,
            "oppClass" => opp,
            "myName" => "Player",
            "oppName" => format!("Opp{i}"),
            "result" => result,
            "turns" => 8 + (i % 6),
            "durationSec" => 300 + (i % 5) * 240,
            "deckCode" => json::undef(),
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
    Value::Array(records)
}

/// 战棋单人局：36 个英雄各 2 局（名次 1..8 轮转），再配 40 局构筑。
fn build_bg_matches(now: i64) -> Value {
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
    Value::Array(records)
}

/// 健康态的宿主面（炉石在跑、日志配置就绪、侧车已附加、无边框窗口在前台、云端数据刚拉取过）。
fn healthy_hs(base: &Value, now: i64, overrides: Value) -> Value {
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
            "scene" => mr.prop("scene"),
            "rankDetail" => mr.prop("rankDetail"),
        },
        "hsWindow" => base.at(&["hs", "hsWindow"]).spread(jobj! {
            "mode" => "borderless",
            "foreground" => true,
            "minimized" => false,
        }),
        "arenaRunsTotal" => 6,
        "arenaSeason" => jobj! {
            "startTs" => now - 19 * DAY,
            "normal" => jobj! {
                "games" => 20,
                "wins" => 12,
                "losses" => 8,
                "avgWins" => 3.0,
                "highWins" => 1,
            },
            "underground" => jobj! {
                "games" => 14,
                "wins" => 9,
                "losses" => 5,
                "avgWins" => 4.5,
                "highWins" => 1,
            },
        },
    }
    .spread(overrides)
}

/// 宿主 `hm_core::match_stats::wr_tone`：胜率色阶 ≥56 高 / ≥45 中 / 其余低（线上字面量就是渲染层的类名）。
fn wr_tone(wr: f64) -> &'static str {
    if wr >= 56.0 {
        "wr-high"
    } else if wr >= 45.0 {
        "wr-mid"
    } else {
        "wr-low"
    }
}

/// 竞技场职业梯队：11 个职业（playerClass 小写、wr 为百分数、wrTone 照宿主口径），按胜率降序（稳定排序）。
fn arena_ladder(seed: i64) -> Value {
    let mut rows: Vec<(f64, Value)> = CLASSES
        .iter()
        .enumerate()
        .map(|(i, klass)| {
            let i = i as i64;
            let games = 20_000 + ((i * 7_919 + seed * 104_729) % 80_000);
            let wr = 44.0 + (((i * 37 + seed * 11) % 120) as f64) / 10.0;
            let wins = js_round((games as f64 * wr) / 100.0);
            (
                wr,
                jobj! {
                    "playerClass" => klass.to_lowercase(),
                    "games" => games,
                    "wins" => wins,
                    "wr" => wr,
                    "wrTone" => wr_tone(wr),
                },
            )
        })
        .collect();
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Value::Array(rows.into_iter().map(|(_, v)| v).collect())
}

/// WASM 主窗的状态页与侧栏胶囊读宿主算好的 `status.page` / `status.health`：换成与本场景一致的结论条、err 行与胶囊。
/// `err_rows`：`[行 id, 组, 行名文案键, 短因原文]`，第一条是结论条复述的那条。
fn wasm_status(state: Value, tone: &str, err_rows: &[[&str; 4]]) -> Value {
    let status = state.prop("status").clone();
    if !status.prop("page").truthy() || !status.prop("health").truthy() {
        return state;
    }
    let rows: Vec<Value> = err_rows
        .iter()
        .map(|[id, group, _, reason]| {
            jobj! {
                "id" => *id,
                "group" => *group,
                "tone" => "err",
                "text" => jobj! { "raw" => *reason },
                "actions" => Value::Array(vec![]),
            }
        })
        .collect();
    let first = err_rows.first();
    let vars = first.map_or(json::undef(), |f| {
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
    let health = status.prop("health").spread(jobj! {
        "kind" => tone,
        "err" => err_rows.len(),
        "warn" => 0,
        "unknown" => 0,
        "firstErr" => first.map_or(json::undef(), |f| json::js(f[0])),
        "firstWarn" => json::undef(),
        "firstUnknown" => json::undef(),
        "pill" => pill,
    });
    let page = status.prop("page").spread(jobj! {
        "rows" => Value::Array(rows),
        "hero" => jobj! {
            "tone" => tone,
            "lead" => lead,
            "fixes" => if tone == "ok" { Value::Array(vec![]) } else { status.at(&["page", "hero", "fixes"]).clone() },
        },
    });
    // 这些场景不出引导卡：步骤留空，`active` 照宿主口径取自设置的 `onboardingDone`
    let onboarding = jobj! {
        "active" => !state.at(&["settings", "onboardingDone"]).truthy(),
        "steps" => Value::Array(vec![]),
        "ready" => 0,
        "allDone" => false,
        "previewMarkDue" => false,
        "previewStepValue" => 0,
        "toggles" => Value::Array(vec![]),
    };
    let new_status = status.spread(jobj! {
        "onboarding" => onboarding,
        "health" => health,
        "page" => page,
    });
    state.spread(jobj! { "status" => new_status })
}

/// 出厂用户的健康态 AppState：引导已走完、不在对局、可选集成关闭，状态页全绿。
fn healthy_state(base: &Value, state: &Value, lang: &str, now: i64) -> Value {
    let db = base.prop("cardsDb");
    state.spread(jobj! {
        "settings" => base.prop("settings").spread(jobj! {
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
        "hs" => healthy_hs(base, now, jobj! {}),
        "cardsDb" => jobj! {
            "status" => "ready",
            "locale" => if lang == "en-US" { "enUS" } else { "zhCN" },
            "count" => db.prop("count"),
            "source" => db.prop("source"),
            "build" => db.prop("build"),
            "firestone" => db.prop("firestone"),
        },
        "game" => jobj! { "inGame" => false, "turn" => 0, "myTurn" => false, "myThinkSec" => 0, "oppThinkSec" => 0 },
        "cloud" => base.prop("cloud").spread(jobj! {
            "degraded" => false,
            "archetypesStale" => false,
            "arenaClasses" => jobj! { "underground" => arena_ladder(1), "normal" => arena_ladder(2) },
        }),
    })
}

/// 地下竞技场 / 战棋 / 天梯三类行混排，每 4 行挂一条笔记。
fn build_mixed_matches(now: i64) -> Value {
    let mut records = Vec::new();
    let mut ts = now - 1000 * 60 * 60 * 24 * 7;
    for i in 0..24usize {
        let n = i as i64;
        ts += 1000 * 60 * (29 + (n % 9));
        let kind = i % 3;
        let note = if i % 4 == 1 {
            json::js(format!("smoke note {i}"))
        } else {
            json::undef()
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
    Value::Array(records)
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

fn build_arena_runs(now: i64) -> Value {
    let picks: Vec<Value> = ARENA_PICK_NAMES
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
    // 宿主 `hm_data::arena::view`：法力曲线按牌表逐张分 0–7+ 八档，展示张数就是牌表行数
    let mut curve = [0_i64; 8];
    for p in &picks {
        curve[hm_contract::deck_rules::mana_curve_bucket(p.prop("cost").num())] += 1;
    }
    let display_count = picks.len();
    Value::Array(vec![jobj! {
        "id" => "run-smoke-1",
        "startTs" => now - 1000 * 60 * 60 * 26,
        "heroCardId" => "HERO_08",
        "heroName" => "Jaina Proudmoore",
        "picks" => Value::Array(picks),
        "curve" => Value::Array(curve.into_iter().map(json::js).collect()),
        "displayCount" => display_count,
        "done" => true,
        "mode" => "normal",
        "format" => "normal",
        "wins" => 5,
        "losses" => 3,
        "score" => 55.2,
    }])
}

/// 竞态回归（审阅 A04 / A06）R2 成功回包里的文字战报（[`super::wmain`] 据此认出页面停在 R2 的结果上）。
pub(super) const RACE_REPLAY_REPORT: &str = "smoke-replay-R2-success";

/// 竞态回归（审阅 A04 / A06）：单条带来源键、无笔记的天梯战绩——缩到一行，展开 / 笔记 / 回放只对应这一行，排除多行
/// 夹具键冲突的干扰（同审阅实验）。来源键是回放按钮的前提（detail.rs 只给带来源键的战绩挂）。
fn build_race_match(now: i64) -> Value {
    Value::Array(vec![jobj! {
        "ts" => now - 2 * HOUR,
        "sourceKey" => "smoke-race-0",
        "gameType" => "GT_RANKED",
        "formatType" => "FT_STANDARD",
        "myClass" => "MAGE",
        "oppClass" => "WARRIOR",
        "myName" => "Player",
        "oppName" => "Opp0",
        "result" => "WON",
        "turns" => 9,
        "durationSec" => 480,
        "coinPlay" => "coin",
    }])
}

/// 两套卡组的批量统计回包，用于检查修订追平只发一次批量 IPC。
fn deck_stats_reply(list_key: &str, w: i64, l: i64, rate: i64) -> Value {
    let stats = jobj! {
            "scope" => "active",
            "activeLimit" => 2000,
            "listKey" => list_key,
            "w" => w,
            "l" => l,
            "tied" => 0,
            "total" => w + l,
            "rate" => rate,
            "rateTone" => wr_tone(rate as f64),
            "byOpp" => jobj! {},
            "byNameCount" => 0,
    };
    jobj! { "ok" => true, "stats" => Value::Array(vec![stats.clone(), stats]) }
}

/// 卡组库长短名混排。
fn build_deck_lib(now: i64) -> Value {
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
    Value::Array(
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
                    "tags" => Value::Array(vec![]),
                    "notes" => "",
                    "createdAt" => now - (40 - n * 5) * 86_400_000,
                    "updatedAt" => now - (10 - n) * 86_400_000,
                }
            })
            .collect(),
    )
}

/* ───────────── 悬浮层场景（IR2 r7-overlay：贴屏部件与面板的几何互避） ───────────── */
//
// 底稿：hm-ui 回放夹具 `crates/hm-ui/fixtures/overlay-replay.ndjson` 按顶层键累积到某一帧的整帧
//（[`super::wovl::replay_frame`]）——宿主导出、契约完整，`overlay` / `deckPanel` / `oppPanel` / `counterBadges` / `skin`
// 这些宿主 VM 都是宿主按同一帧算好的。场景只覆上自己特有的内容，被覆盖的原始字段连同由它们派生的宿主 VM 一起照宿主口径改
//（对手手牌 → `overlay.handMarkers`、奥秘 → `oppPanel.secrets`、炉石回主界面 → `overlay.settling` / `solo.deckPhase`、
// 独立面板窗 → `overlay.panels`）。r15b-3 前这几条开的是 TS 悬浮层页（不校验契约），那时手搭的状态缺了二十多个契约字段，
// WASM 悬浮层整帧拒收（`missing field deckKnown`），页面全空。
//
// 夹具是一局地下竞技场（`GT_UNDERGROUND_ARENA`）：「构筑态」指非战棋的对局悬浮层（TS `overlayConstructed/`，宿主
// `opp_hand_markers_should_show` 只排除战棋），竞技场局同属此类，不改对局类型（改了要连带重算卡组头、奥秘标题等宿主 VM）。
//
// 三条场景按原语义选真实回放帧：留牌4槽；竞技场第11回合对手9张手牌；竞技场胜利结算。
// 不依赖帧序号或抽样数量，找不到原场景前提即失败。
//
// 语言混搭（有意保留，不是漏改）：冒烟用例按 en-US 起页（[`super::checks`] 的 `OvlCase` 恒为 `en-US`），
// [`overlay_scenario`] 只改 `lang` / `settings.lang` 与词典；夹具是中文客户端录的，卡名（`deck.cards[].name`
// 及宿主据此算好的 `deckPanel` 等 VM）仍是中文，`cardsDb.locale` 仍为 `zhCN`。这只影响卡名的渲染宽度（CJK 字形比英文宽、
// 长名更容易被省略号截断），界面文案、布局口径都是英文的；几何互避判据按实测矩形，不依赖卡名语言。对手手牌是
// 未知牌（只有回合 / 来源，没有卡名），不受影响。

/// 留牌期：`game.duringMulligan`、4格留牌槽（`overlay.mulligan`）、对手 3 张起手胶囊。
const OVL_MULLIGAN_FRAME: super::wovl::ReplayFrame = super::wovl::ReplayFrame::Mulligan;
/// 对局中：第 11 回合对手回合，对手 9 张手牌（夹具这一帧的入手回合与金标手牌同为 1 / 3 / 3 / 5 / 7 / 9 / 11 / 11 / 11）。
const OVL_CONSTRUCTED_FRAME: super::wovl::ReplayFrame = super::wovl::ReplayFrame::Constructed;
/// 对局刚结束（`inGame=false`、`result=WON`，炉石仍在 GAMEPLAY 结算画面）；场景再把炉石切回主界面。
const OVL_WAITING_FRAME: super::wovl::ReplayFrame = super::wovl::ReplayFrame::Waiting;

/// 明确的浏览器测试模型：9张对手手牌（下标 2 是生成、已预备、被增益的已揭示牌）。宿主口径的四个语义字段见 [`decorate_opp_hand`]。
fn golden_opp_hand() -> Vec<Value> {
    let turns = [1, 3, 3, 5, 7, 9, 11, 11, 11];
    turns
        .iter()
        .enumerate()
        .map(|(i, turn)| {
            // Fixed identities for this synthetic browser model, not source-log entity IDs.
            let base = jobj! { "entityId" => 60_001 + i, "turn" => *turn, "origin" => "drawn", "pos" => i + 1 };
            match i {
                2 => base.spread(jobj! {
                    "origin" => "created",
                    "prepared" => true,
                    "cardId" => "EX1_012",
                    "name" => "Bloodmage Thalnos",
                    "cost" => 2,
                    "buffs" => Value::Array(vec![jobj! { "cardId" => "EX1_009e", "name" => "Enrage" }]),
                    "turnsInHand" => 3,
                }),
                4 | 7 => base.spread(jobj! { "origin" => "created", "creatorCardId" => "TLC_461" }),
                6 => base.spread(jobj! {
                    "cardId" => "EX1_287",
                    "name" => "Counterspell",
                    "cost" => 3,
                    "markers" => Value::Array(vec![json::js("SECRET")]),
                }),
                _ => base,
            }
        })
        .collect()
}

/// 整数字段（缺省按 `or`；宿主 `Option<i64>::unwrap_or`）。
fn int_or(v: &Value, or: i64) -> i64 {
    let n = v.num();
    if n.is_finite() {
        n as i64
    } else {
        or
    }
}

/// 宿主 `hm_core::tracker::game_round`：TURN tag 是半回合，折成游戏回合。
fn game_round(turn: i64) -> i64 {
    if turn <= 0 {
        0
    } else {
        (turn + 1) / 2
    }
}

/// 宿主 `oppHandKnown`：cardId 与卡名都非空才算身份已知。
fn opp_hand_known(c: &Value) -> bool {
    let non_empty = |k: &str| c.prop(k).as_str().is_some_and(|s| !s.is_empty());
    non_empty("cardId") && non_empty("name")
}

/// 宿主 `hm_core::opp_panel::decorate_opp_hand`：逐张补 `sourceKind` / `known` / `aged` / `turnLabel`。
fn decorate_opp_hand(hand: Vec<Value>) -> Vec<Value> {
    hand.into_iter()
        .map(|mut c| {
            let source = if c.prop("stolen").truthy() {
                "stolen".to_owned()
            } else {
                c.prop("origin").js_string()
            };
            let label = if source == "start" {
                jobj! { "kind" => "start" }
            } else {
                jobj! { "kind" => "turn", "round" => game_round(int_or(c.prop("turn"), 0)) }
            };
            let known = opp_hand_known(&c);
            let aged = int_or(c.prop("turnsInHand"), 0) >= 4;
            c.set("sourceKind", source);
            if known {
                c.set("known", true);
            }
            if aged {
                c.set("aged", true);
            }
            c.set("turnLabel", label);
            c
        })
        .collect()
}

/// 宿主 `hm_core::overlay_stage::opp_hand_markers_vm` 的**拥挤态**（≥7 张）：已知牌只留回合与宝石、未知牌只留回合与
/// 来源角标；卡名 / 预备 / 增益宿主一律不给（只用于金标 9 张，非拥挤态的卡名缩写不在这里平移）。
fn crowded_hand_markers(hand: &[Value]) -> Value {
    assert!(hand.len() >= 7, "只平移拥挤态（≥7 张）");
    let chips = hand
        .iter()
        .map(|c| {
            let start = c.prop("origin").as_str() == Some("start");
            let turn = int_or(c.prop("turn"), 0);
            let round = (!start && turn > 0).then(|| game_round(turn));
            let mut chip = jobj! {
                "turn" => round.map_or_else(
                    || jobj! { "key" => "overlay.oppHandMarkMull" },
                    |n| jobj! {
                        "key" => "overlay.oppHandMarkTurn",
                        "vars" => jobj! { "n" => jobj! { "raw" => n.to_string() } },
                    },
                ),
            };
            let known = opp_hand_known(c);
            // 来源角标优先级：偷取 > 锻造 > 礼品 > 生成（拥挤态的已知牌不出）
            let badge = ["stolen", "forged", "gift"]
                .into_iter()
                .find(|k| c.prop(k).truthy())
                .or_else(|| (c.prop("origin").as_str() == Some("created")).then_some("created"));
            if let (Some(b), false) = (badge, known) {
                chip.set("badge", b);
            }
            if known {
                chip.set("cost", int_or(c.prop("cost"), 0));
            }
            if int_or(c.prop("turnsInHand"), 0) >= 4 {
                chip.set("aged", true);
            }
            if let Some(n) = round {
                chip.set("round", n);
            }
            chip
        })
        .collect();
    jobj! { "compact" => true, "chips" => Value::Array(chips) }
}

fn overlay_secrets() -> Value {
    let cand = |id: &str, name: &str, trigger: &str| {
        jobj! {
            "cardId" => id,
            "name" => name,
            "cost" => 3,
            "possible" => true,
            "triggers" => Value::Array(vec![json::js(trigger)]),
        }
    };
    // 宿主 `tracker::secrets`：没有已确认的奥秘时 `known` 缺省（不写空数组）；三张候选全部可能、格子已解析 → `possibleCount` 3
    jobj! {
        "count" => 1,
        "possibleCount" => 3,
        "candidates" => Value::Array(vec![
            cand("EX1_287", "Counterspell", "SPELL_PLAYED"),
            cand("EX1_294", "Mirror Entity", "MINION_PLAYED"),
            cand("EX1_289", "Ice Barrier", "ATTACK"),
        ]),
    }
}

/// 宿主 `hm_core::opp_panel::secrets_section`（非演示）：标题「奥秘 ×n」（竞技场局加口径注）、「可能 x/y」、贴屏浮窗门
///（场上仍有未破的奥秘且有已确认或候选的牌）。
/// 「可能 x」读宿主给的 `possibleCount`（任一格子未解析时宿主不给，这里也不出药丸），不按候选表重算。
fn opp_secrets_vm(secrets: &Value, game_type: &Value) -> Value {
    let count = int_or(secrets.prop("count"), 0);
    let cands = secrets.prop("candidates").items();
    let possible_count = secrets.prop("possibleCount").num();
    let mut title = vec![
        jobj! { "key" => "overlay.secrets" },
        jobj! { "raw" => format!(" ×{count}") },
    ];
    if matches!(
        game_type.as_str(),
        Some("GT_ARENA" | "GT_UNDERGROUND_ARENA")
    ) {
        title.push(jobj! { "raw" => " " });
        title.push(jobj! { "key" => "overlay.secretsArenaNote" });
    }
    let mut vm = jobj! { "title" => jobj! { "parts" => Value::Array(title), "sep" => "" } };
    if !cands.is_empty() && possible_count.is_finite() {
        vm.set(
            "possible",
            jobj! {
                "key" => "overlay.secretsPossible",
                "vars" => jobj! {
                    "x" => jobj! { "raw" => (possible_count as i64).to_string() },
                    "y" => jobj! { "raw" => cands.len().to_string() },
                },
            },
        );
    }
    let known = secrets.prop("known").items();
    vm.set("demo", false);
    vm.set(
        "floatReady",
        count > 0 && (!known.is_empty() || !cands.is_empty()),
    );
    vm
}

/// ovl-constructed：对手手牌换成金标 9 张、对手亮出 1 个奥秘（3 张候选），连带重算宿主的标记层与奥秘区块 VM。
/// 这一帧还带两个字段：纯净圣母的费用修正落在已知牌（下标 2）与压缩行里的未知牌（下标 4），卡组第一张还在
/// 牌库里的牌带「条件已满足」原因。
fn overlay_constructed(st: &mut Value) {
    let mut hand = decorate_opp_hand(golden_opp_hand());
    for (i, delta) in [(2, -4), (4, -5)] {
        if let Some(card) = hand.get_mut(i) {
            card.set("costDelta", delta);
        }
    }
    if let Value::Array(cards) = st.prop_mut("deck").prop_mut("cards") {
        if let Some(card) = cards.iter_mut().find(|c| c.prop("remaining").num() > 0.0) {
            card.set("conditionMet", jobj! { "raw" => "本局打出过同名" });
        }
    }
    let markers = crowded_hand_markers(&hand);
    let opp = st
        .prop("opp")
        .spread(jobj! { "handSize" => hand.len(), "hand" => Value::Array(hand) });
    st.set("opp", opp);
    st.prop_mut("overlay").set("handMarkers", markers);
    let secrets = overlay_secrets();
    let vm = opp_secrets_vm(&secrets, st.at(&["game", "gameType"]));
    st.prop_mut("oppPanel").set("secrets", vm);
    st.set("secrets", secrets);
}

/// ovl-waiting：炉石回到主界面（HUB）。宿主 `overlay_vm`：结算态只认 GAMEPLAY → `settling=false`；全屏层预览关着不挂阶段，
/// 卡组独立窗恒按可预览算 → `solo.deckPhase = waiting`（夹具第 52 帧已是 `scene=wait`、各贴屏部件的门都关着）。
fn overlay_back_to_hub(st: &mut Value) {
    st.prop_mut("hs").set("scene", "HUB");
    let overlay = st.prop_mut("overlay");
    overlay.set("settling", false);
    overlay.prop_mut("solo").set("deckPhase", "waiting");
}

/// 设置开着独立面板窗（`extraWindows`）：宿主 `overlay_vm` 的 `skip_panels`——全屏层不画卡组 / 对手 / 战棋三块面板；
/// 卡组独立窗已就绪。
fn overlay_panels_detached(st: &mut Value) {
    let panels = st.prop_mut("overlay").prop_mut("panels");
    for key in ["deck", "opp", "bg"] {
        panels.set(key, false);
    }
    st.prop_mut("hs").set("extraDeckWindowReady", true);
}

fn wrap(label: &str, state: Value) -> Value {
    jobj! { "label" => label, "state" => state, "matches" => Value::Array(vec![]), "archived" => Value::Array(vec![]) }
}

/// 悬浮层场景：ovl-constructed | ovl-mulligan | ovl-mulligan-actual | ovl-waiting。
/// ovl-mulligan 显式补 synthetic 四格评分；actual 保留真实 miss 与原始评分。
/// `settings` 覆盖回放帧里的宿主设置。
fn overlay_scenario(
    name: &str,
    repo: &Path,
    lang: &str,
    i18n: Value,
    settings: &Value,
) -> R<Value> {
    let frame = match name {
        "ovl-mulligan" | "ovl-mulligan-actual" => OVL_MULLIGAN_FRAME,
        "ovl-constructed" => OVL_CONSTRUCTED_FRAME,
        "ovl-waiting" => OVL_WAITING_FRAME,
        other => return Err(format!("unknown scenario: {other}")),
    };
    let mut st = super::wovl::replay_frame(repo, frame)?;
    match name {
        "ovl-mulligan" => super::wovl::model_mulligan_scores_ready(&mut st)?,
        "ovl-constructed" => overlay_constructed(&mut st),
        "ovl-waiting" => overlay_back_to_hub(&mut st),
        _ => {}
    }
    st.set("lang", lang);
    st.set("i18n", i18n);
    // 退役键 `overlayEngine`（r15c 删）r15d 已从夹具里摘掉，这里不再兜底；单测 `overlay_scenarios_are_whole_host_frames`
    // 锁住它不再出现
    let merged = st
        .prop("settings")
        .spread(jobj! { "lang" => lang })
        .spread(settings.clone());
    st.set("settings", merged);
    if st.at(&["settings", "extraWindows"]).truthy() {
        overlay_panels_detached(&mut st);
    }
    let mut sc = wrap("overlay", st);
    if name == "ovl-mulligan" {
        sc.set("h160Model", "synthetic-mulligan-scores-ready");
    }
    Ok(sc)
}

/// 全屏悬浮层窗口跟炉石客户区（宿主跟窗）：把 `hs.hsWindow` 的客户区 / 工作区 / DPI 写成本次视口（设备缩放 1）。
/// hm-ui 只看 `hsWindow` 有无（`OvlHsWindow` 是空结构，决定对手手牌标记层拖柄的文案），面板落位、校准层、标记层几何
/// 都按页面视口（`innerWidth` / `innerHeight`）算——这里只为帧语义与视口自洽。独立面板窗（`?panel=`）不调：那时
/// `hsWindow` 仍是炉石窗口，不是面板窗。
pub fn follow_viewport(sc: &mut Value, width: i64, height: i64) {
    let win = sc.prop_mut("state").prop_mut("hs").prop_mut("hsWindow");
    if win.as_obj().is_none() {
        return;
    }
    win.set(
        "client",
        jobj! { "x" => 0, "y" => 0, "width" => width, "height" => height },
    );
    win.set(
        "monitorWork",
        jobj! { "x" => 0, "y" => 0, "width" => width, "height" => height - 40 },
    );
    win.set("dpi", 96);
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
/// | twitch-unconfigured | twitch-configured（r15d d-twitch，A10-W-31）
/// | matches-note-race | decklib-stats-race | matches-replay-race（审阅 A04 ~ A06 竞态回归，AUDIT-A04 ~ 06）
/// | skin-save-preset（wp17 真机疑点 W-U3）
/// | status-ok-events（替身不给 Channel，状态流回落事件）
/// | ovl-constructed | ovl-mulligan | ovl-mulligan-actual | ovl-waiting（悬浮层）。`settings` 只作用于悬浮层场景。
pub fn scenario(name: &str, repo: &Path, lang: &str, settings: &Value) -> R<Value> {
    let i18n = load_json(repo, locale_file(lang))?;
    if name.starts_with("ovl-") {
        return overlay_scenario(name, repo, lang, i18n, settings);
    }
    let base = load_json(repo, "crates/hm-core/tests/fixtures/appstate.sample.json")?;
    let now = NOW;
    let state = base.spread(jobj! { "lang" => lang, "i18n" => i18n, "seq" => 1 });
    let expert = |state: &Value| {
        let settings = state
            .prop("settings")
            .spread(jobj! { "uiMode" => "expert" });
        state.spread(jobj! { "settings" => settings })
    };
    let sc = match name {
        "modal" => wrap("main", state),
        // Hold only the initial normal get_state reply so probes can observe Tr::boot.
        // No reply override: release resumes the ordinary main-window state.
        "home-boot-held" => {
            let mut sc = wrap("main", state);
            sc.set(
                "script",
                jobj! { "get_state" => Value::Array(vec![jobj! { "hold" => true }]) },
            );
            sc
        }
        "logconfig-error" => {
            let long_err = "Configuration failed: Access is denied. (os error 5) · C:\\Users\\Alice\\AppData\\Local\\Blizzard\\Hearthstone\\log.config · 2 errors in the last 5 minutes · retrying with backoff";
            let hs = state.prop("hs").spread(jobj! {
                "logConfigError" => jobj! { "kind" => "perm", "detail" => long_err },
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
            let mut sc = jobj! { "label" => "main", "state" => state, "matches" => build_matches(now), "archived" => Value::Array(vec![]) };
            if name == "matches-export" {
                sc.set(
                    "exportPath",
                    "C:\\Users\\Alice\\Documents\\HearthMate\\exports\\matches-underground-arena-and-battlegrounds-duo-20260924-full.csv",
                );
            }
            sc
        }
        "matches-bg" | "matches-bg-top1" => {
            let mut matches = build_bg_matches(now);
            // 名次墙全落一档：战棋局一律第 1 名，满格柱要完整放进墙里
            if name == "matches-bg-top1" {
                if let Value::Array(records) = &mut matches {
                    for r in records
                        .iter_mut()
                        .filter(|r| r.prop("gameType").as_str() == Some("GT_BATTLEGROUNDS"))
                    {
                        r.set("bgPlace", 1);
                        r.set("result", "WON");
                    }
                }
            }
            jobj! { "label" => "main", "state" => state, "matches" => matches, "archived" => Value::Array(vec![]) }
        }
        "status-ok" => wrap(
            "main",
            wasm_status(healthy_state(&base, &state, lang, now), "ok", &[]),
        ),
        // 同 status-ok，但替身不给 core.Channel：hm-ui 回落 state / state-shard / i18n 三个事件
        "status-ok-events" => {
            let mut sc = wrap(
                "main",
                wasm_status(healthy_state(&base, &state, lang, now), "ok", &[]),
            );
            sc.set("noChannel", true);
            sc
        }
        "onboarding" => {
            let st = wasm_status(healthy_state(&base, &state, lang, now), "ok", &[]);
            let settings = st
                .prop("settings")
                .spread(jobj! { "onboardingDone" => false, "onboardingStep" => 2 });
            let steps = (0..5)
                .map(|i| {
                    jobj! {
                        "done" => i < 2,
                        "err" => false,
                        "loading" => false,
                        "text" => jobj! { "raw" => format!("第 {} 步", i + 1) },
                    }
                })
                .collect();
            let onboarding = st.at(&["status", "onboarding"]).spread(jobj! {
                "active" => true,
                "steps" => Value::Array(steps),
                "ready" => 2,
            });
            let status = st
                .prop("status")
                .spread(jobj! { "onboarding" => onboarding });
            wrap(
                "main",
                st.spread(jobj! { "settings" => settings, "status" => status }),
            )
        }
        "status-err-many" => {
            let healthy = healthy_state(&base, &state, lang, now);
            let hs = healthy_hs(
                &base,
                now,
                jobj! {
                    "logConfigChanged" => true,
                    "processDetectionError" => true,
                    "hotkeyRegisterFailures" => Value::Array(vec![jobj! {
                        "key" => "hotkeyToggleOverlay",
                        "accel" => "Control+Shift+Alt+F12",
                    }]),
                    "autoLaunchError" => jobj! { "kind" => "perm", "detail" => "registry write denied" },
                    "pendingMatchWrites" => jobj! {
                        "retrying" => 2,
                        "failed" => 1,
                        "spillError" => jobj! { "kind" => "perm", "detail" => "Access is denied. (os error 5)" },
                    },
                    "storeIssues" => Value::Array(vec![
                        jobj! {
                            "store" => "matches",
                            "kind" => "corrupt",
                            "ts" => now - HOUR,
                            "backup" => "matches.json.corrupt-1789819200000",
                            "dropped" => 3,
                            "total" => 1204,
                        },
                        jobj! {
                            "store" => "decks",
                            "kind" => "persist-failed",
                            "ts" => now - HOUR,
                            "error" => jobj! { "kind" => "disk", "detail" => "disk full" },
                        },
                    ]),
                    "loopHealth" => jobj! {
                        "restarts" => 3,
                        "loops" => Value::Array(vec![
                            jobj! { "name" => "watcher", "restarts" => 2, "lastTickAt" => now - 5000 },
                            jobj! { "name" => "memory", "restarts" => 1 },
                        ]),
                    },
                    "updateAvailable" => "v0.9.3",
                    "updateSourceConfigured" => true,
                },
            );
            let cloud = healthy
                .prop("cloud")
                .spread(jobj! { "archetypesStale" => true, "archetypesPatch" => "36.2" });
            let game = healthy
                .prop("game")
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
                    ["st-pending-matches", "data", "status.pendingMatches", "Access is denied. (os error 5)"],
                    ["st-hotkey", "system", "status.hotkey", "Control+Shift+Alt+F12"],
                    ["st-autolaunch", "system", "status.autoLaunch", "registry write denied"],
                ],
            );
            wrap("main", st)
        }
        "arena-ladder" => {
            let healthy = healthy_state(&base, &state, lang, now);
            let mut sc = wrap("main", expert(&healthy));
            sc.set("arenaRuns", Value::Array(vec![]));
            sc
        }
        "settings-expert" => wrap("main", expert(&state)),
        "matches-fail" => {
            let mut sc = wrap("main", state);
            sc.set("fail", jobj! { "get_match_page" => "reject" });
            sc
        }
        "matches-mixed" => {
            jobj! { "label" => "main", "state" => state, "matches" => build_mixed_matches(now), "archived" => Value::Array(vec![]) }
        }
        "arena-runs" => {
            let mut sc = wrap("main", expert(&state));
            sc.set("arenaRuns", build_arena_runs(now));
            sc
        }
        "decklib-long" => {
            let mut sc = wrap("main", expert(&state));
            sc.set("deckLib", build_deck_lib(now));
            // 组卡器搜卡回包（替身 `search_cards`）：量结果行的皮肤
            sc.set(
                "searchCards",
                Value::Array(vec![
                    jobj! { "runeCost" => jobj! { "blood" => 0, "frost" => 0, "unholy" => 0 }, "deckEligible" => true, "type" => "SPELL", "cardId" => "CS2_029", "name" => "火球术", "cost" => 4, "rarity" => "FREE", "cardClass" => "MAGE", "dbfId" => 315 },
                    jobj! { "runeCost" => jobj! { "blood" => 0, "frost" => 0, "unholy" => 0 }, "deckEligible" => true, "type" => "SPELL", "cardId" => "CS2_032", "name" => "烈焰风暴", "cost" => 7, "rarity" => "FREE", "cardClass" => "MAGE", "dbfId" => 877 },
                    jobj! { "runeCost" => jobj! { "blood" => 0, "frost" => 0, "unholy" => 0 }, "deckEligible" => true, "type" => "SPELL", "cardId" => "EX1_279", "name" => "炎爆术", "cost" => 10, "rarity" => "EPIC", "cardClass" => "MAGE", "dbfId" => 1087 },
                ]),
            );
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
                .prop("settings")
                .spread(jobj! { "uiMode" => "expert", "skinBgMode" => "image" });
            let mut sc = wrap("main", state.spread(jobj! { "settings" => settings }));
            let fail = if name == "skin-refusals" {
                jobj! {
                    "skin_preset_list" => jobj! { "ok" => false, "error" => "mock-list-refused" },
                    "skin_pick_image" => jobj! { "ok" => false, "error" => "badData" },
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
                .prop("settings")
                .spread(jobj! { "uiMode" => "expert", "skinAccent" => accent });
            let skin = state.prop("skin");
            let vars = skin
                .at(&["main", "cssVars"])
                .spread(jobj! { "--hm-accent" => accent });
            let main = skin.prop("main").spread(jobj! { "cssVars" => vars });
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
            let settings = state.prop("settings").spread(jobj! {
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
                    "skin_preset_list" => jobj! { "schemaVersion" => 1, "presets" => Value::Array(vec![user_preset]), "ok" => true },
                    "skin_preset_delete" => jobj! { "ok" => false, "error" => "mock-delete-refused" },
                    "skin_import" => jobj! { "ok" => false, "error" => "mock-import-refused" },
                    "skin_export" => jobj! { "ok" => false, "error" => "mock-export-refused" },
                    "skin_remove_image" => jobj! { "ok" => false, "error" => "mock-remove-refused" },
                },
            );
            sc
        }
        // 专家模式（主播组的 Twitch 行只在专家模式铺）；替身的 `twitch_auth` 按
        // `SC.twitchClientId` 回 `clientIdConfigured`，缺省同出货包（没配应用 ID）
        "twitch-unconfigured" => wrap("main", expert(&state)),
        // 专家模式设置页外观组「另存为预设」（取名框键盘还焦点 + 超长名截断）；`skin_preset_save` /
        // `skin_preset_select` 走替身的用户槽（存成后重拉列表并选中，不落错误 toast）
        "skin-save-preset" => wrap("main", expert(&state)),
        "twitch-configured" => {
            let mut sc = wrap("main", expert(&state));
            sc.set("twitchClientId", true);
            sc
        }
        // 审阅 A04 ~ A06 竞态回归（见 [`super::wmain`] 的 AUDIT-A04 起）：夹具缩到单条战绩 / 单套卡组，回包由替身的
        // 按调用排队脚本（`script`）控制先后——hold 的那次调用压到用例 `__HM_RELEASE__(cmd, n)` 才回
        "matches-note-race" => {
            let mut sc = jobj! { "label" => "main", "state" => state, "matches" => build_race_match(now), "archived" => Value::Array(vec![]) };
            // 第 0 次（笔记 A）宿主回 false = 保存失败；第 1 次（笔记 B）回 true = 成功。两次都压住，由用例控制放行（界面同键串行，B 在 A 回包后才发）
            sc.set(
                "script",
                jobj! { "set_match_note" => Value::Array(vec![
                    jobj! { "hold" => true, "reply" => false },
                    jobj! { "hold" => true, "reply" => true },
                ]) },
            );
            sc
        }
        "matches-replay-race" => {
            let mut sc = jobj! { "label" => "main", "state" => state, "matches" => build_race_match(now), "archived" => Value::Array(vec![]) };
            // 第 0 次打开（R1）回 io 失败，第 1 次打开（R2）回带战报的成功；两次都压住，由用例决定先回 R2
            let ok = jobj! {
                "ok" => true,
                "error" => Value::Null,
                "replay" => jobj! {
                    "bgMode" => false,
                    "turns" => Value::Array(vec![]),
                    "lines" => 1,
                    "report" => Value::Array(vec![json::js(RACE_REPLAY_REPORT)]),
                },
            };
            sc.set(
                "script",
                jobj! { "get_match_replay" => Value::Array(vec![
                    jobj! { "hold" => true, "reply" => jobj! { "ok" => false, "error" => "io" } },
                    jobj! { "hold" => true, "reply" => ok },
                ]) },
            );
            sc
        }
        "decklib-stats-race" => {
            // 样例帧的 matchesRevision 是 42：第 0 次统计（修订 42）压住、放行时回空统计；之后（修订 43 的补取）回 7-3
            let mut sc = wrap("main", expert(&state));
            sc.set(
                "deckLib",
                Value::Array(build_deck_lib(now).items()[..2].to_vec()),
            );
            sc.set(
                "script",
                jobj! { "get_deck_stats_batch" => Value::Array(vec![
                    jobj! { "hold" => true, "reply" => deck_stats_reply("smoke-rev42", 0, 0, 0) },
                    jobj! { "reply" => deck_stats_reply("smoke-rev43", 7, 3, 70) },
                ]) },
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
        let wrs: Vec<f64> = ladder.items().iter().map(|r| r.prop("wr").num()).collect();
        assert_eq!(wrs.len(), 11);
        assert!(wrs.windows(2).all(|w| w[0] >= w[1]));
        assert!(ladder
            .items()
            .iter()
            .all(|r| r.prop("wins").num().fract() == 0.0));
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

    /// 替身 `recKey` 的口径（`tauri-mock.js`）：有来源键记 `source:<key>`，否则 `ts:<ts>`。
    fn record_keys(matches: &Value) -> Vec<String> {
        matches
            .items()
            .iter()
            .map(|m| match m.prop("sourceKey").as_str() {
                Some(k) if !k.is_empty() => format!("source:{k}"),
                _ => format!("ts:{}", m.prop("ts").js_string()),
            })
            .collect()
    }

    fn deck_ids(decks: &Value) -> Vec<String> {
        decks
            .items()
            .iter()
            .map(|d| d.prop("id").js_string())
            .collect()
    }

    fn assert_unique(what: &str, keys: &[String]) {
        let mut seen = std::collections::HashSet::new();
        let dup: Vec<&str> = keys
            .iter()
            .map(String::as_str)
            .filter(|k| !seen.insert(*k))
            .collect();
        assert!(dup.is_empty(), "{what}：{} 个重复键 {dup:?}", dup.len());
    }

    /// 审阅 A11：正向夹具的来源键 / 卡组 id 全局唯一（真实存储按来源键去重）。修键不许带动条数、时间序与胜负分布。
    #[test]
    fn fixture_source_keys_and_deck_ids_are_unique() {
        let m = build_matches(NOW);
        assert_unique("build_matches", &record_keys(&m));
        assert_eq!(m.len(), 260);
        let won = m
            .items()
            .iter()
            .filter(|r| r.prop("result").as_str() == Some("WON"))
            .count();
        let others = CLASSES.len() - 1;
        assert_eq!((won, m.len() - won), (126 + others * 6, 34 + others * 4));
        let ts: Vec<f64> = m.items().iter().map(|r| r.prop("ts").num()).collect();
        assert!(ts.windows(2).all(|w| w[0] < w[1]), "ts 须严格递增");
        assert_eq!(
            m.idx(259).prop("sourceKey").as_str(),
            Some("smoke-DEATHKNIGHT-MAGE-259")
        );
        assert_unique("build_bg_matches", &record_keys(&build_bg_matches(NOW)));
        assert_unique(
            "build_mixed_matches",
            &record_keys(&build_mixed_matches(NOW)),
        );
        assert_unique("build_deck_lib", &deck_ids(&build_deck_lib(NOW)));
        assert_unique("build_race_match", &record_keys(&build_race_match(NOW)));
    }

    /// 带战绩 / 卡组库的主窗场景整体也不许有重复键（替身 `get_match_page` 遇重复 recordKey 会抛错，这里在单测里先拦）。
    #[test]
    fn main_scenarios_have_unique_record_keys() {
        for name in [
            "matches-table",
            "matches-export",
            "matches-bg",
            "matches-mixed",
            "decklib-long",
            "matches-note-race",
            "matches-replay-race",
            "decklib-stats-race",
        ] {
            let sc = scenario(name, &repo(), "zh-CN", &jobj! {}).unwrap();
            let mut keys = record_keys(sc.prop("matches"));
            keys.extend(record_keys(sc.prop("archived")));
            assert_unique(name, &keys);
            assert_unique(name, &deck_ids(sc.prop("deckLib")));
        }
    }

    /// 审阅 A04 ~ A06 竞态场景：单条战绩 / 单套卡组，回包脚本的先后约定与 [`super::super::wmain`] 的用例一致。
    #[test]
    fn race_scenarios_script_the_out_of_order_replies() {
        let repo = repo();
        let note = scenario("matches-note-race", &repo, "zh-CN", &jobj! {}).unwrap();
        assert_eq!(note.prop("matches").len(), 1);
        let steps = note.at(&["script", "set_match_note"]).items();
        assert_eq!(steps.len(), 2);
        assert!(steps.iter().all(|s| s.prop("hold").truthy()));
        assert_eq!(steps[0].prop("reply"), &Value::Bool(false));
        assert_eq!(steps[1].prop("reply"), &Value::Bool(true));

        let replay = scenario("matches-replay-race", &repo, "zh-CN", &jobj! {}).unwrap();
        assert_eq!(replay.prop("matches").len(), 1);
        let steps = replay.at(&["script", "get_match_replay"]).items();
        assert_eq!(steps.len(), 2);
        assert!(steps.iter().all(|s| s.prop("hold").truthy()));
        assert_eq!(steps[0].at(&["reply", "error"]).as_str(), Some("io"));
        assert_eq!(
            steps[1].at(&["reply", "replay", "report"]).idx(0).as_str(),
            Some(RACE_REPLAY_REPORT)
        );

        let stats = scenario("decklib-stats-race", &repo, "zh-CN", &jobj! {}).unwrap();
        assert_eq!(stats.prop("deckLib").len(), 2);
        assert_eq!(stats.at(&["state", "matchesRevision"]).num(), 42.0);
        let steps = stats.at(&["script", "get_deck_stats_batch"]).items();
        assert_eq!(steps.len(), 2);
        assert!(steps[0].prop("hold").truthy() && !steps[1].prop("hold").truthy());
        assert_eq!(steps[0].at(&["reply", "stats"]).len(), 2);
        assert_eq!(
            steps[0].at(&["reply", "stats"]).idx(0).prop("total").num(),
            0.0
        );
        assert_eq!(
            steps[1].at(&["reply", "stats"]).idx(0).prop("total").num(),
            10.0
        );
    }

    fn repo() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// 金标 9 张按宿主拥挤态出胶囊：入手回合折成游戏回合；已知牌（下标 2 / 6）只留宝石、不出来源角标；未知的生成牌
    ///（下标 4 / 7）出 created 角标；预备 / 增益 / 卡名一律不给。
    #[test]
    fn golden_hand_markers_follow_host_crowded_rules() {
        let hand = decorate_opp_hand(golden_opp_hand());
        assert_eq!(hand[2].prop("sourceKind").as_str(), Some("created"));
        assert!(hand[2].prop("known").truthy());
        assert!(hand[0].prop("known").is_undef());
        assert_eq!(hand[8].at(&["turnLabel", "round"]).num(), 6.0);
        let vm = crowded_hand_markers(&hand);
        assert!(vm.prop("compact").truthy());
        let chips = vm.prop("chips").items();
        assert_eq!(chips.len(), 9);
        let rounds: Vec<f64> = chips.iter().map(|c| c.prop("round").num()).collect();
        assert_eq!(rounds, [1.0, 2.0, 2.0, 3.0, 4.0, 5.0, 6.0, 6.0, 6.0]);
        assert_eq!(
            chips[2].to_compact(),
            r#"{"turn":{"key":"overlay.oppHandMarkTurn","vars":{"n":{"raw":"2"}}},"cost":2,"round":2}"#
        );
        assert_eq!(chips[4].prop("badge").as_str(), Some("created"));
        assert_eq!(chips[6].prop("cost").num(), 3.0);
        assert!(chips[0].prop("badge").is_undef() && chips[0].prop("cost").is_undef());
    }

    /// 回落事件的场景与 status-ok 是同一份帧，只多替身开关 `noChannel: true`。
    #[test]
    fn events_scenario_is_status_ok_without_channel() {
        let ok = scenario("status-ok", &repo(), "zh-CN", &jobj! {}).unwrap();
        let events = scenario("status-ok-events", &repo(), "zh-CN", &jobj! {}).unwrap();
        assert!(!ok.prop("noChannel").truthy());
        assert!(events.prop("noChannel").truthy());
        assert_eq!(
            ok.prop("state").to_compact(),
            events.prop("state").to_compact()
        );
        assert_eq!(ok.prop("label").as_str(), events.prop("label").as_str());
    }

    /// 三个悬浮层场景都带齐 WASM 悬浮层按契约必读的宿主 VM 与子字段（缺一个整帧拒收），且语义与场景一致。
    #[test]
    fn overlay_scenarios_are_whole_host_frames() {
        for name in ["ovl-constructed", "ovl-mulligan", "ovl-waiting"] {
            let sc = overlay_scenario(name, &repo(), "en-US", jobj! {}, &jobj! {})
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let st = sc.prop("state");
            for key in ["deckPanel", "oppPanel", "overlay", "counterBadges", "skin"] {
                assert!(st.prop(key).truthy(), "{name}: 缺 {key}");
            }
            // game.turnStartedAt 是 Option（hm-contract types.rs），对局结束后的帧（ovl-waiting）宿主不下发，不在必读之列
            let paths: [&[&str]; 6] = [
                &["opp", "deckKnown"],
                &["opp", "klass"],
                &["hs", "hsWindow", "client", "width"],
                &["cardsDb", "status"],
                &["game", "myTurn"],
                &["deck", "oddsColumn"],
            ];
            for path in paths {
                assert!(!st.at(path).is_undef(), "{name}: 缺 {}", path.join("."));
            }
            assert_eq!(st.prop("lang").as_str(), Some("en-US"));
            assert_eq!(st.at(&["settings", "lang"]).as_str(), Some("en-US"));
            assert!(st.at(&["settings", "overlayEngine"]).is_undef());
        }
        // 退役键整份夹具都不该再出现（r15d 摘掉）。
        let replay =
            std::fs::read_to_string(repo().join("crates/hm-ui/fixtures/overlay-replay.ndjson"))
                .expect("读回放夹具");
        assert!(
            !replay.contains("\"overlayEngine\""),
            "回放夹具仍带退役键 overlayEngine"
        );
        let st = overlay_scenario("ovl-constructed", &repo(), "en-US", jobj! {}, &jobj! {})
            .unwrap_or_else(|e| panic!("{e}"));
        let st = st.prop("state");
        assert_eq!(st.at(&["overlay", "handMarkers", "chips"]).len(), 9);
        assert_eq!(st.at(&["opp", "hand"]).len(), 9);
        let ids: Vec<f64> = st
            .at(&["opp", "hand"])
            .items()
            .iter()
            .map(|card| card.prop("entityId").num())
            .collect();
        assert_eq!(ids, (60_001..=60_009).map(f64::from).collect::<Vec<_>>());
        assert!(st.at(&["overlay", "panels", "secretCands"]).truthy());
        assert!(st.at(&["oppPanel", "secrets", "floatReady"]).truthy());
        assert_eq!(st.at(&["secrets", "count"]).num(), 1.0);
        let st = overlay_scenario("ovl-mulligan", &repo(), "en-US", jobj! {}, &jobj! {})
            .unwrap_or_else(|e| panic!("{e}"));
        let st = st.prop("state");
        assert!(st.at(&["overlay", "panels", "mulliganStage"]).truthy());
        assert_eq!(st.at(&["overlay", "mulligan", "cards"]).len(), 4);
        assert!(st.at(&["game", "duringMulligan"]).truthy());
        let st = overlay_scenario("ovl-waiting", &repo(), "en-US", jobj! {}, &jobj! {})
            .unwrap_or_else(|e| panic!("{e}"));
        let st = st.prop("state");
        assert_eq!(st.at(&["hs", "scene"]).as_str(), Some("HUB"));
        assert!(!st.at(&["game", "inGame"]).truthy());
        assert!(!st.at(&["overlay", "settling"]).truthy());
        assert_eq!(
            st.at(&["overlay", "solo", "deckPhase"]).as_str(),
            Some("waiting")
        );
    }

    /// 设置开着独立窗：全屏层三块面板收起、卡组独立窗就绪；全屏层视口跟进 `hsWindow`。
    #[test]
    fn detached_panels_and_viewport_follow_the_host() {
        let detached = jobj! { "extraWindows" => true };
        let mut sc = overlay_scenario("ovl-mulligan", &repo(), "en-US", jobj! {}, &detached)
            .unwrap_or_else(|e| panic!("{e}"));
        let st = sc.prop("state");
        assert!(!st.at(&["overlay", "panels", "deck"]).truthy());
        assert!(!st.at(&["overlay", "panels", "opp"]).truthy());
        assert!(st.at(&["hs", "extraDeckWindowReady"]).truthy());
        follow_viewport(&mut sc, 1366, 768);
        let win = sc.at(&["state", "hs", "hsWindow"]);
        assert_eq!(win.at(&["client", "width"]).num(), 1366.0);
        assert_eq!(win.at(&["client", "height"]).num(), 768.0);
    }

    /// 两个 Twitch 场景都是专家模式；只有「已配置」场景告诉替身按配了应用 ID 回。
    #[test]
    fn twitch_scenarios_differ_only_in_the_client_id_flag() {
        for (name, configured) in [("twitch-unconfigured", false), ("twitch-configured", true)] {
            let sc = scenario(name, &repo(), "zh-CN", &jobj! {})
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(
                sc.at(&["state", "settings", "uiMode"]).as_str(),
                Some("expert"),
                "{name}"
            );
            assert_eq!(sc.prop("twitchClientId").truthy(), configured, "{name}");
        }
        let mock = include_str!("../../assets/tauri-mock.js");
        assert!(
            mock.contains("clientIdConfigured: SC.twitchClientId === true"),
            "替身的 twitch_auth 要按场景回 clientIdConfigured"
        );
    }

    /// 「另存为预设」场景是专家模式、不预置失败；替身对存 / 选用户预设有成功回包（否则存成后落错误 toast）。
    #[test]
    fn skin_save_preset_scenario_is_expert_and_mock_saves() {
        let sc = scenario("skin-save-preset", &repo(), "zh-CN", &jobj! {})
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            sc.at(&["state", "settings", "uiMode"]).as_str(),
            Some("expert")
        );
        assert!(sc.prop("fail").is_nullish());
        let mock = include_str!("../../assets/tauri-mock.js");
        for handler in ["skin_preset_save: ", "skin_preset_select: "] {
            assert!(mock.contains(handler), "替身缺 {handler}处理函数");
        }
    }

    #[test]
    fn opp_hand_spreads_keep_first_position() {
        let hand = golden_opp_hand();
        assert_eq!(
            hand[4].to_compact(),
            r#"{"entityId":60005,"turn":7,"origin":"created","pos":5,"creatorCardId":"TLC_461"}"#
        );
    }
}
