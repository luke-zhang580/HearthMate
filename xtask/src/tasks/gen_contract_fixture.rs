//! `gen-rust-contract-fixture` 的 Rust 移植（批 0 ④，x0-xtask-b；JS 版已随 de-npm 删除）。
//!
//! 生成 hm-core 契约往返测试的 AppState 夹具 `crates/hm-core/tests/fixtures/appstate.sample.json`
//! （`JSON.stringify(state, null, 2)` 加换行，与 JS 版逐字节相同）。三段来源与 JS 版相同：
//! `settings` 沿用夹具里已有的那一段（设置默认值由 Rust `AppSettings::default()` 独占），再给像素
//! 位置补上出厂值没有的 `anchor`；`counters` 由契约类型 `CountersVM` 逐字段铺满；其余各 VM 是本文件末尾
//! `STATE_TEMPLATE` 里「每个可选字段都有值」的
//! 饱和样本——由 JS 版对象字面量逐字段转写（`cardLite` / `UI_TEXT_FULL` / `SKIN_VM_MAIN` /
//! `SKIN_VM_OVERLAY` / 展开语法已展开；转写基准是 int/r10 的 JS 版，含 status.page / onboarding、
//! overlay、counterBadges、skin、arenaDraft、oppPanel、deck 逐行口径与 deckPanel、bgPanel），`settings` / `counters` 两处是 null 占位。
//! 模板 = JS 版产出的样本把这两处置 null（编排者合并时按此重建）。契约加了字段，在模板里
//! 补上值再跑本任务。
//!
//! # 字段从哪来
//!
//! 「哪些设置键是像素位置」「`CountersVM` 有哪些字段、各是什么类型」取自 **Rust 契约源码**
//! `crates/hm-contract/src/types.rs`（[`CONTRACT_SOURCE`]），按字段的声明序。
//!
//! 用法：无参数写盘；`--check` 把同一份渲染留在内存里，与随库夹具逐字节比对（H-81）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::jscompat::json::{self, js_str, obj, JsObject, JsValue};
use crate::jscompat::node;

/// Rust 契约源码（相对仓库根）：`AppSettings` / `CountersVM` 都定义在这里。
const CONTRACT_SOURCE: &str = "crates/hm-contract/src/types.rs";

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let mut check = false;
    for a in args {
        if a == "--check" {
            check = true;
        } else {
            eprintln!("用法：cargo xtask gen-contract-fixture [--check]");
            return Ok(ExitCode::from(2));
        }
    }
    let root = node::repo_root()?;
    let out_file = fixture_file(&root);
    let Some(settings) = existing_settings(&out_file) else {
        eprintln!(
            "[gen-fixture] {} 缺少可复用的 settings 段 —— \
             设置默认值现由 Rust crates/hm-app/src/settings.rs 独占，请先从那里导出一份再重跑",
            node::relative(&root, &out_file)?
        );
        return Ok(ExitCode::from(1));
    };
    let text = render_fixture(&root, &settings)?;
    if check {
        let on_disk = fs::read(&out_file)?;
        if on_disk.as_slice() != text.as_bytes() {
            let same = on_disk
                .iter()
                .zip(text.as_bytes())
                .take_while(|(a, b)| a == b)
                .count();
            eprintln!(
                "[gen-fixture] {} 从第 {same} 字节起不是生成器输出；请跑 cargo xtask gen-contract-fixture 重写",
                node::relative(&root, &out_file)?
            );
            return Ok(ExitCode::from(1));
        }
        println!(
            "[gen-fixture] 与生成器一致 {}",
            node::relative(&root, &out_file)?
        );
        return Ok(ExitCode::SUCCESS);
    }
    fs::write(&out_file, text)?;
    println!("[gen-fixture] 已写入 {}", node::relative(&root, &out_file)?);
    Ok(ExitCode::SUCCESS)
}

fn fixture_file(root: &Path) -> PathBuf {
    root.join("crates")
        .join("hm-core")
        .join("tests")
        .join("fixtures")
        .join("appstate.sample.json")
}

fn render_fixture(root: &Path, settings: &JsValue) -> crate::Result<String> {
    let settings = with_anchors(root, settings)?;
    let counters = saturated_counters(root)?;
    let JsValue::Object(mut state) = json::parse(STATE_TEMPLATE)? else {
        return Err("STATE_TEMPLATE 顶层不是对象".into());
    };
    state.set("settings", settings);
    state.set("counters", counters);
    Ok(format!(
        "{}\n",
        json::stringify(&JsValue::Object(state), "  ")
    ))
}

/// 夹具里已有的 `settings` 段：唯一来源已是 Rust，本任务只负责把它原样带过去
fn existing_settings(out_file: &Path) -> Option<JsValue> {
    let prev = json::parse(&node::read_text(out_file).ok()?).ok()?;
    if !prev.truthy() {
        return None;
    }
    match prev.get("settings") {
        Some(v @ (JsValue::Object(_) | JsValue::Array(_))) => Some(v.clone()),
        _ => None,
    }
}

/// `{ ...value }`
fn spread(value: &JsValue) -> JsObject {
    let mut out = JsObject::new();
    for (k, v) in json::entries(value) {
        out.set(&k, v.clone());
    }
    out
}

fn has_anchor(value: &JsValue) -> bool {
    matches!(value, JsValue::Object(o) if o.contains("anchor"))
}

/// Rust 契约源码全文。
fn contract_source(root: &Path) -> crate::Result<String> {
    Ok(node::read_text(&root.join(CONTRACT_SOURCE))?)
}

/// serde `rename_all = "camelCase"` 的换算（与 serde_derive `RenameRule::CamelCase` 同一算法：先按 `_`
/// 切词转 PascalCase，再把首字母改小写；`r#` 原始标识符先去前缀）。
fn camel_case(field: &str) -> String {
    let field = field.strip_prefix("r#").unwrap_or(field);
    let mut pascal = String::with_capacity(field.len());
    let mut capitalize = true;
    for ch in field.chars() {
        if ch == '_' {
            capitalize = true;
        } else if capitalize {
            pascal.push(ch.to_ascii_uppercase());
            capitalize = false;
        } else {
            pascal.push(ch);
        }
    }
    let mut chars = pascal.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_lowercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Rust 契约结构体 `pub struct <name> { … }` 的字段：`(线上名, Rust 类型)`，按声明序。
///
/// 只认契约宏（`contract!` / `contract_custom_default!`，都带 `rename_all = "camelCase"`）里的写法：
/// 字段一行 `pub snake_name: Type,`，`#[serde(…)]` 属性一行一条、注释整行。线上名按 camelCase 换算，紧挨着的
/// `#[serde(rename = "…")]` 覆盖它；`#[serde(skip)]` 的字段不上线、跳过；
/// `skip_serializing_if` / `default` / `*with` 不影响字段集合，照常收。`flatten`、`alias`、单向的
/// `skip_serializing` / `skip_deserializing`、其它认不出的 serde 字段属性、serde 以外的属性与认不出的行一律报错——字段集合
/// 不再是「一行一个、平铺、线上名可推」时，宁可失败也不铺出错的样本。
fn rust_struct_fields(src: &str, name: &str) -> crate::Result<Vec<(String, String)>> {
    let head = format!("pub struct {name} {{");
    let Some(start) = src.find(&head) else {
        return Err(format!("{CONTRACT_SOURCE} 里找不到 pub struct {name}").into());
    };
    let mut out = Vec::new();
    let mut rename: Option<String> = None;
    let mut skip = false;
    for raw in src[start + head.len()..].lines() {
        let line = raw.trim();
        if line == "}" {
            return Ok(out);
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(args) = line
            .strip_prefix("#[serde(")
            .and_then(|rest| rest.strip_suffix(")]"))
        {
            for arg in args.split(',').map(str::trim) {
                if arg == "skip" {
                    skip = true;
                } else if let Some(wire) = arg
                    .strip_prefix("rename = \"")
                    .and_then(|rest| rest.strip_suffix('"'))
                {
                    rename = Some(wire.to_string());
                } else if ![
                    "skip_serializing_if",
                    "default",
                    "with",
                    "serialize_with",
                    "deserialize_with",
                ]
                .iter()
                .any(|ok| arg.starts_with(ok))
                {
                    return Err(format!("{name} 里认不出的 serde 字段属性（{arg}）：{line}").into());
                }
            }
            continue;
        }
        let Some((field, ty)) = line
            .strip_prefix("pub ")
            .and_then(|decl| decl.split_once(": "))
        else {
            return Err(format!("{name} 里认不出的行：{line}").into());
        };
        let Some(ty) = ty.strip_suffix(',') else {
            return Err(format!("{name}.{field} 的类型不在一行内：{line}").into());
        };
        let wire = rename.take().unwrap_or_else(|| camel_case(field));
        if !std::mem::take(&mut skip) {
            out.push((wire, ty.trim().to_string()));
        }
    }
    Err(format!("pub struct {name} 没有收尾的 }}").into())
}

/// 像素位置设置（`OverlayPixelPos`）的可选 `anchor`：出厂值没有它，饱和样本补一个（已有的不动）。
/// 键从 Rust 契约 `AppSettings` 里按类型取（必填的 `OverlayPixelPos` 字段）——主播遮罩两项是
/// `OverlayRatioPos`，没有 anchor。
fn with_anchors(root: &Path, settings: &JsValue) -> crate::Result<JsValue> {
    let pixel_keys = pixel_pos_keys(&contract_source(root)?)?;
    let mut out = spread(settings);
    for key in &pixel_keys {
        let anchored = match out.get(key) {
            Some(value @ (JsValue::Object(_) | JsValue::Array(_))) if !has_anchor(value) => {
                let mut next = spread(value);
                next.set(
                    "anchor",
                    obj(vec![
                        ("h", Some(js_str("right"))),
                        ("x", Some(JsValue::Number(0.05))),
                        ("y", Some(JsValue::Number(0.125))),
                    ]),
                );
                next
            }
            _ => continue,
        };
        out.set(key, JsValue::Object(anchored));
    }
    Ok(JsValue::Object(out))
}

/// `AppSettings` 里必填的 `OverlayPixelPos` 字段（线上名，声明序）；可选的 `Option<OverlayPixelPos>` 不在其列。
fn pixel_pos_keys(src: &str) -> crate::Result<Vec<String>> {
    let keys: Vec<String> = rust_struct_fields(src, "AppSettings")?
        .into_iter()
        .filter(|(_, ty)| ty == "OverlayPixelPos")
        .map(|(wire, _)| wire)
        .collect();
    if keys.is_empty() {
        return Err("契约 AppSettings 里找不到 OverlayPixelPos 字段".into());
    }
    Ok(keys)
}

/// 把契约 `CountersVM` 的字段按声明序铺满（`Option<T>` 按 `T` 铺：饱和样本里可选字段也要有值）。
/// 数值依次给 1、2、3…，布尔按同一个计数取奇偶，字符串数组给两个部落、法术学派数组给两条。
fn saturated_counters_from(src: &str) -> crate::Result<JsValue> {
    let mut out = JsObject::new();
    let mut n: u64 = 1;
    for (name, ty) in rust_struct_fields(src, "CountersVM")? {
        let inner = ty
            .strip_prefix("Option<")
            .and_then(|t| t.strip_suffix('>'))
            .unwrap_or(ty.as_str());
        match inner {
            "i64" | "i32" | "u32" | "u64" | "f64" => {
                out.set(&name, JsValue::Number(n as f64));
                n += 1;
            }
            "bool" => {
                out.set(&name, JsValue::Bool(n.is_multiple_of(2)));
                n += 1;
            }
            "Vec<String>" => out.set(
                &name,
                JsValue::Array(vec![js_str("MURLOC"), js_str("BEAST")]),
            ),
            "Vec<SpellSchoolCountVM>" => out.set(&name, spell_schools()),
            _ => return Err(format!("CountersVM.{name} 的类型没见过：{ty}").into()),
        }
    }
    Ok(JsValue::Object(out))
}

fn saturated_counters(root: &Path) -> crate::Result<JsValue> {
    saturated_counters_from(&contract_source(root)?)
}

fn spell_schools() -> JsValue {
    JsValue::Array(vec![
        obj(vec![
            ("school", Some(js_str("FIRE"))),
            ("count", Some(JsValue::Number(2.0))),
        ]),
        obj(vec![
            ("school", Some(js_str("FROST"))),
            ("count", Some(JsValue::Number(1.0))),
        ]),
    ])
}

/// JS 版 `state` 对象字面量的逐字段转写（`settings` / `counters` 为占位）。
const STATE_TEMPLATE: &str = r##"{
  "seq": 17,
  "arenaRevision": 3,
  "matchesRevision": 42,
  "lang": "zh-CN",
  "i18n": {
    "status.title": "状态",
    "deck.title": "我的卡组"
  },
  "settings": null,
  "hs": {
    "appVersion": "0.9.0",
    "hsPath": "C:/Hearthstone",
    "logsDir": "C:/Hearthstone/Logs",
    "scene": "GAMEPLAY",
    "processRunning": true,
    "processDetectionError": false,
    "logConfigChanged": true,
    "logConfigError": {
      "kind": "perm",
      "detail": "Access is denied. (os error 5)"
    },
    "logsSilent": true,
    "hsPathRejected": "notHs",
    "logIngestError": "catchup budget exceeded",
    "logIngestIssues": [
      {
        "kind": "read-failing",
        "n": 3,
        "file": "Power.log",
        "detail": "os error 32"
      }
    ],
    "loopHealth": {
      "restarts": 1,
      "loops": [
        {
          "name": "StoreFlush",
          "lastTickAt": 1758268800200,
          "restarts": 1
        },
        {
          "name": "DrainPersister",
          "restarts": 0
        }
      ]
    },
    "updateAvailable": "v1.2.3",
    "updateCheckError": {
      "kind": "timeout",
      "detail": "request timed out"
    },
    "updateSourceConfigured": true,
    "hotkeyRegisterFailures": [
      {
        "key": "hotkeyToggleOverlay",
        "accel": "Alt+H"
      },
      {
        "key": "hotkeyNextDeck",
        "accel": "Alt+H",
        "reason": "duplicate",
        "conflictsWith": "hotkeyToggleOverlay"
      }
    ],
    "autoLaunchError": {
      "kind": "perm",
      "detail": "Access is denied. (os error 5)"
    },
    "pendingMatchWrites": {
      "retrying": 2,
      "failed": 1,
      "spillError": {
        "kind": "disk",
        "detail": "There is not enough space on the disk. (os error 112)"
      }
    },
    "lostMatches": {
      "count": 1,
      "lastAt": 1700000000000
    },
    "storeIssues": [
      {
        "store": "matches",
        "kind": "corrupt",
        "ts": 1758268800123,
        "backup": "matches.corrupt-1.json",
        "dropped": 3,
        "total": 10,
        "detail": "bad json"
      },
      {
        "store": "arena",
        "kind": "read-error",
        "ts": 1758268800124,
        "detail": "wal",
        "error": {
          "kind": "busy",
          "detail": "The process cannot access the file because it is being used by another process. (os error 32)"
        }
      }
    ],
    "restoreNotice": {
      "kind": "deferred",
      "files": 3,
      "attempts": 1,
      "error": {
        "kind": "busy",
        "detail": "The process cannot access the file because it is being used by another process. (os error 32)"
      },
      "ts": 1758268800125
    },
    "obsConnected": true,
    "obsForeignRecording": false,
    "obsAuthError": "bad password",
    "obsSecretIssue": "missing",
    "extraDeckWindowReady": true,
    "twitchConnected": false,
    "twitchAuthError": "login failed",
    "twitchSecretIssue": "backend-error",
    "obsRemoteBlocked": true,
    "httpOverlayReady": true,
    "httpOverlayError": {
      "kind": "portInUse",
      "port": 9666,
      "detail": "address in use"
    },
    "httpOverlayTokenReset": false,
    "cloudStatsUpdatedAt": 1758268800000,
    "cloudStatsFetchedAt": 1758268800100,
    "cloudStatsStaleAt": 1758268000000,
    "memReader": {
      "attached": true,
      "scene": 1,
      "rank": "D5",
      "bgRating": 8123,
      "bgDuosRating": 7456,
      "arenaChoices": [
        "CS2_029",
        "CS2_032",
        "EX1_050"
      ],
      "arenaPackages": [
        [
          "CS2_029",
          "CS2_032"
        ]
      ],
      "arenaPackagePopup": [
        "EX1_050"
      ],
      "offsetsSuspect": false,
      "hoverCardId": "CS2_029",
      "bgShop": [
        "BG_CS2_029"
      ],
      "rankDetail": {
        "standard": {
          "league": 4,
          "stars": 3,
          "legend": 120,
          "starScale": 50
        },
        "wild": {
          "league": 5,
          "stars": 2,
          "legend": 999,
          "starScale": 50
        }
      },
      "bgRaces": [
        "MURLOC",
        "BEAST"
      ],
      "arenaDeckFrameStats": {
        "run:none:5": {
          "frames": 12,
          "firstTs": 1,
          "lastTs": 99
        }
      },
      "accessDenied": false,
      "arenaMiss": "no-draft-scene"
    },
    "hsWindow": {
      "client": {
        "x": 0,
        "y": 0,
        "width": 2560,
        "height": 1440
      },
      "monitorWork": {
        "x": 0,
        "y": 0,
        "width": 2560,
        "height": 1392
      },
      "foreground": true,
      "minimized": false,
      "mode": "borderless",
      "dpi": 144,
      "updatedAt": 1758268800123
    },
    "arenaRunsTotal": 87,
    "arenaSeason": {
      "startTs": 1756000000000,
      "normal": {
        "games": 7,
        "wins": 18,
        "losses": 6,
        "avgWins": 5.25,
        "highWins": 6
      },
      "underground": {
        "games": 5,
        "wins": 12,
        "losses": 3,
        "avgWins": 6.5,
        "highWins": 4
      }
    },
    "arenaOffer": {
      "cards": [
        {
          "cardId": "CS2_029",
          "name": "火球术",
          "cost": 4,
          "wr": 56.5,
          "wrKind": "deck",
          "wrTone": "wr-high",
          "n": 1200,
          "pickRate": 41.2,
          "pickRateHighWins": 48.1,
          "pickRateImpact": 6.9,
          "offeredN": 3000,
          "wrLowerBound": 54.1,
          "playedWr": 57.2,
          "playedN": 900,
          "deckImpact": 2.5,
          "drawnImpact": 1.75,
          "projectedDeckScore": 53.4,
          "deckAdj": -0.5,
          "rankScore": 88.25,
          "recommended": true,
          "synergies": [
            "spell"
          ],
          "lowData": false,
          "isPackageCard": true,
          "packageOf": "EX1_050",
          "packageAvg": 58.5,
          "packageMin": 51.25,
          "packageSize": 3,
          "packageScored": 2,
          "rarity": "LEGENDARY"
        }
      ],
      "source": "memory",
      "statsMode": "underground",
      "statsContext": "mage",
      "classWr": 51.5
    },
    "arenaDraftMode": "Underground",
    "cardSetsDegraded": true,
    "catchup": {
      "phase": "replay",
      "bytesDone": 1024,
      "bytesTotal": 65536
    },
    "arenaRedraft": {
      "runId": "run-17",
      "cards": [
        {
          "cardId": "CS2_029",
          "name": "火球术",
          "cost": 4,
          "count": 1,
          "score": 61.5,
          "wr": 56.5,
          "wrKind": "drawn",
          "n": 800,
          "deckImpact": 1.5,
          "lowData": false,
          "replaceCount": 1
        }
      ],
      "replaceN": 5,
      "statsMode": "underground",
      "statsContext": "mage"
    },
    "netHealth": {
      "slow": true,
      "slowSince": 1758268700000,
      "cnFallbackError": {
        "kind": "other",
        "detail": "cn cards request failed: HTTP 503"
      }
    }
  },
  "cardsDb": {
    "revision": 1,
    "status": "ready",
    "locale": "zhCN",
    "count": 5123,
    "error": {
      "kind": "net",
      "detail": "network error: offline"
    },
    "relatedError": {
      "message": "page failed",
      "page": 3,
      "attempts": 2
    },
    "firestone": {
      "version": "14.2.1",
      "related": 812
    },
    "source": "cache",
    "build": 231234,
    "downloadedBytes": 1048576,
    "totalBytes": 4194304,
    "gameBuild": 231300,
    "latestBuild": 231234,
    "catchupNextAt": 1758270600000
  },
  "deck": {
    "name": "奥秘法",
    "source": "auto",
    "code": "AAECAf0E",
    "totalRemaining": 26,
    "handSize": 4,
    "cards": [
      {
        "cardId": "CS2_029",
        "dbfId": 315,
        "name": "火球术",
        "cost": 4,
        "rarity": "COMMON",
        "initial": 2,
        "remaining": 1,
        "premium": 1,
        "drawOdds": {
          "pct": "3.8%",
          "within": [
            {
              "draws": 2,
              "pct": "7.7%"
            },
            {
              "draws": 3,
              "pct": "11.5%"
            }
          ]
        },
        "meta": {
          "line": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "note": "cloud",
          "sampleN": 1200
        },
        "linked": true,
        "hidden": true,
        "depleted": true,
        "conditionMet": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "createdCards": [
      {
        "cardId": "CS2_032",
        "name": "暴风雪",
        "cost": 6,
        "count": 1
      }
    ],
    "unknownCount": 1,
    "sideboards": [
      {
        "ownerCardId": "ETC_080",
        "ownerName": "乐队经理",
        "cards": [
          {
            "cardId": "CS2_029",
            "dbfId": 315,
            "name": "火球术",
            "cost": 4,
            "rarity": "COMMON",
            "initial": 1,
            "remaining": 1,
            "premium": 2,
            "drawOdds": {
              "pct": "3.8%",
              "within": [
                {
                  "draws": 2,
                  "pct": "7.7%"
                },
                {
                  "draws": 3,
                  "pct": "11.5%"
                }
              ]
            },
            "meta": {
              "line": {
                "key": "status.health.errors",
                "vars": {
                  "n": {
                    "num": 2.5
                  }
                },
                "plural": 3,
                "fallback": {
                  "raw": "fallback"
                },
                "raw": "raw",
                "parts": [
                  {
                    "key": "misc.other"
                  }
                ],
                "sepKey": "list.sep",
                "sep": " · ",
                "format": "clock",
                "num": 1.5
              },
              "note": "cloud",
              "sampleN": 1200
            },
            "linked": true,
            "hidden": true,
            "depleted": true,
            "conditionMet": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            }
          }
        ]
      }
    ],
    "mulliganHand": [
      {
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2
      }
    ],
    "hand": [
      {
        "entityId": 90,
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 2,
        "pos": 3,
        "turn": 2,
        "baseCost": 4,
        "gained": true,
        "creatorCardId": "EX1_050",
        "creatorName": "兽群呼唤",
        "turnsInHand": 1,
        "forged": true,
        "stolen": true,
        "sourceKind": "stolen",
        "costDelta": "down",
        "turnLabel": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "assemble": {
          "en": [
            "Combo:",
            "Draw a card."
          ],
          "zh": [
            "连击：",
            "抽一张牌。"
          ]
        },
        "keywords": [
          {
            "key": "overlay.oppHandAged",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        ]
      }
    ],
    "runes": {
      "blood": 1,
      "frost": 2,
      "unholy": 0
    },
    "record": {
      "w": 7,
      "l": 3,
      "rate": 70,
      "rateTone": "wr-high"
    },
    "topKnown": [
      {
        "cardId": "CS2_032",
        "name": "暴风雪",
        "cost": 6,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2,
        "source": "dredge",
        "position": "top",
        "sourceText": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "positionText": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "bottomKnown": [
      {
        "cardId": "EX1_050",
        "name": "狡诈的盗贼",
        "cost": 2,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2,
        "source": "joust",
        "position": 3,
        "sourceText": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "positionText": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "modelTainted": true,
    "linkKeys": [
      "CS2_029"
    ],
    "oddsColumn": true,
    "metaNotes": {
      "sample": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "cloud": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "cloudUnsliced": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      }
    },
    "libDeckId": "18f0a1b2c3d000000000001"
  },
  "opp": {
    "klass": "MAGE",
    "name": "Foo#1234",
    "handSize": 5,
    "deckCount": 22,
    "played": [
      {
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "count": 2,
        "premium": 3
      }
    ],
    "summoned": [
      {
        "cardId": "CS2_boar",
        "name": "野猪",
        "cost": 1,
        "count": 3,
        "creatorCardId": "EX1_050",
        "creatorName": "兽群呼唤",
        "possibleCards": [
          {
            "cardId": "CS2_boar",
            "name": "野猪",
            "cost": 1
          }
        ],
        "gift": true,
        "markers": [
          "TAUNT"
        ]
      }
    ],
    "hand": [
      {
        "turn": 3,
        "entityId": 42,
        "openingCoin": false,
        "origin": "drawn",
        "pos": 2,
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "creatorCardId": "EX1_050",
        "creatorName": "兽群呼唤",
        "turnsInHand": 2,
        "drawerCardId": "TOY_376",
        "drawerName": "Watercolor Artist",
        "forged": true,
        "stolen": false,
        "possibleCards": [
          {
            "cardId": "CS2_029",
            "name": "火球术",
            "cost": 4
          }
        ],
        "gift": true,
        "markers": [
          "SECRET",
          "COMBO"
        ],
        "buffs": [
          {
            "cardId": "ENCH_1",
            "name": "增益"
          }
        ],
        "poolKey": "CONCOCTIONS",
        "prepared": true,
        "costDelta": -3,
        "sourceKind": "drawn",
        "known": true,
        "aged": true,
        "turnLabel": {
          "kind": "turn",
          "round": 2
        },
        "assemble": {
          "en": [
            "Combo:",
            "Draw a card."
          ],
          "zh": [
            "连击：",
            "抽一张牌。"
          ]
        }
      }
    ],
    "mulliganCount": 3,
    "deck": [
      {
        "cardId": "CS2_029",
        "dbfId": 315,
        "name": "火球术",
        "cost": 4,
        "rarity": "COMMON",
        "initial": 2,
        "remaining": 2,
        "premium": 0,
        "drawOdds": {
          "pct": "3.8%",
          "within": [
            {
              "draws": 2,
              "pct": "7.7%"
            },
            {
              "draws": 3,
              "pct": "11.5%"
            }
          ]
        },
        "meta": {
          "line": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "note": "cloud",
          "sampleN": 1200
        },
        "linked": true,
        "hidden": true,
        "depleted": true,
        "conditionMet": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "deckImported": true,
    "deckModelReliable": false,
    "archetype": {
      "name": "奥秘法",
      "matchedCount": 12,
      "historyGames": 9,
      "cloudKey": "secret-mage",
      "cloudWr": {
        "wr": 53.5,
        "n": 12000
      }
    },
    "guess": [
      {
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2,
        "seen": true,
        "prob": 0.62,
        "core": true,
        "probPct": "62.0%",
        "fabled": true
      }
    ],
    "history": {
      "wins": 2,
      "losses": 1
    },
    "deckKnown": [
      {
        "cardId": "CS2_032",
        "name": "暴风雪",
        "cost": 6,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2,
        "source": "reveal",
        "position": "bottom",
        "sourceText": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "positionText": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "arenaPackageHints": [
      {
        "face": {
          "cardId": "EX1_050",
          "name": "狡诈的盗贼",
          "cost": 2,
          "type": "MINION",
          "rarity": "RARE",
          "attack": 3,
          "health": 4,
          "mechanics": [
            "TAUNT",
            "DEATHRATTLE"
          ],
          "pos": 2
        },
        "played": [
          {
            "cardId": "CS2_029",
            "name": "火球术",
            "cost": 4,
            "type": "MINION",
            "rarity": "RARE",
            "attack": 3,
            "health": 4,
            "mechanics": [
              "TAUNT",
              "DEATHRATTLE"
            ],
            "pos": 2
          }
        ],
        "rest": [
          {
            "cardId": "CS2_032",
            "name": "暴风雪",
            "cost": 6,
            "type": "MINION",
            "rarity": "RARE",
            "attack": 3,
            "health": 4,
            "mechanics": [
              "TAUNT",
              "DEATHRATTLE"
            ],
            "pos": 2
          }
        ]
      }
    ],
    "oddsColumn": true
  },
  "game": {
    "inGame": true,
    "isArena": false,
    "turn": 7,
    "myTurn": true,
    "gameType": "GT_RANKED",
    "formatType": "FT_STANDARD",
    "myClass": "MAGE",
    "result": "WON",
    "turnStartedAt": 1758268800000,
    "myThinkSec": 12.5,
    "oppThinkSec": 9.25,
    "coinPlay": "coin",
    "duringMulligan": false,
    "pendingOverflow": false,
    "localUnresolved": false,
    "unsupportedMode": "mercenaries",
    "myHeroHp": 24,
    "myHeroMaxHp": 40,
    "myHeroArmor": 3,
    "oppHeroHp": 18,
    "oppHeroMaxHp": 30,
    "oppHeroArmor": 0,
    "myMana": 5,
    "oppMana": 2,
    "myManaMax": 7,
    "oppManaMax": 7,
    "myHeroAtk": 2,
    "oppHeroAtk": 0,
    "mySpellPower": 1,
    "oppSpellPower": 0,
    "mySpellPowerDouble": 2,
    "oppSpellPowerDouble": 4,
    "matchStartedAt": 1758268000000,
    "playTimelineTruncated": true,
    "streamerMaskUntil": 1758268020000,
    "myHeroKeywords": [
      {
        "key": "overlay.oppHandAged",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      }
    ],
    "oppHeroKeywords": [
      {
        "key": "overlay.oppHandAged",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      }
    ]
  },
  "secrets": {
    "count": 2,
    "candidates": [
      {
        "cardId": "EX1_287",
        "name": "法术反制",
        "cost": 3,
        "possible": true,
        "triggers": [
          "spell"
        ],
        "manualOnly": false,
        "conditional": true,
        "manual": false
      }
    ],
    "known": [
      {
        "cardId": "EX1_287",
        "name": "法术反制",
        "cost": 3,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2
      }
    ],
    "possibleCount": 1
  },
  "grave": {
    "mine": [
      {
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "count": 1,
        "kind": "died",
        "poolMarks": [
          "deathrattle"
        ]
      }
    ],
    "opp": [
      {
        "cardId": "CS2_032",
        "name": "暴风雪",
        "cost": 6,
        "count": 2,
        "kind": "discarded",
        "poolMarks": [
          "murloc"
        ]
      }
    ],
    "pools": {
      "resurrect": {
        "count": 3,
        "names": [
          "A",
          "B"
        ],
        "cards": [
          {
            "cardId": "CS2_029",
            "name": "火球术",
            "cost": 4,
            "count": 1
          }
        ]
      },
      "deathrattle": {
        "count": 1,
        "names": [
          "C"
        ],
        "cards": [
          {
            "cardId": "EX1_012",
            "name": "血法师萨尔诺斯",
            "cost": 2,
            "count": 1
          }
        ]
      },
      "murloc": {
        "count": 1,
        "names": [
          "D"
        ],
        "cards": [
          {
            "cardId": "CS2_168",
            "name": "鱼人袭击者",
            "cost": 1,
            "count": 1
          }
        ]
      },
      "badges": [
        "resurrect",
        "deathrattle",
        "murloc"
      ]
    },
    "oppPools": {
      "resurrect": {
        "count": 1,
        "names": [
          "E"
        ],
        "cards": [
          {
            "cardId": "CS2_032",
            "name": "暴风雪",
            "cost": 6,
            "count": 1
          }
        ]
      },
      "deathrattle": {
        "count": 1,
        "names": [
          "F"
        ],
        "cards": [
          {
            "cardId": "FP1_007",
            "name": "蛛魔之卵",
            "cost": 2,
            "count": 1
          }
        ]
      },
      "murloc": {
        "count": 1,
        "names": [
          "G"
        ],
        "cards": [
          {
            "cardId": "EX1_506",
            "name": "鱼人猎潮者",
            "cost": 2,
            "count": 1
          }
        ]
      },
      "badges": [
        "resurrect",
        "murloc"
      ]
    },
    "mineTotal": 1,
    "oppTotal": 2
  },
  "board": {
    "mine": [
      {
        "entityId": 90,
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "playIndex": 1,
        "atk": 3,
        "health": 4,
        "taunt": true,
        "divineShield": false,
        "poisonous": true,
        "reborn": false,
        "windfury": true,
        "stealth": false,
        "frozen": true,
        "dormant": false,
        "lifesteal": true,
        "silenced": false,
        "immune": true,
        "cantAttack": false,
        "titanUsed": 2,
        "titanMax": 4,
        "marks": [
          "taunt",
          "poison",
          "windfury",
          "frozen",
          "lifesteal",
          "immune"
        ],
        "atkHp": "3/4",
        "assemble": {
          "en": [
            "Combo:",
            "Draw a card."
          ],
          "zh": [
            "连击：",
            "抽一张牌。"
          ]
        },
        "keywords": [
          {
            "key": "overlay.oppHandAged",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        ]
      }
    ],
    "opp": [
      {
        "entityId": 91,
        "cardId": "CS2_032",
        "name": "暴风雪",
        "cost": 6,
        "playIndex": 2
      },
      {
        "cardId": "EX1_012",
        "name": "血法师萨尔诺斯",
        "cost": 2,
        "playIndex": 3,
        "atk": 1,
        "health": 1,
        "taunt": false,
        "divineShield": true,
        "poisonous": false,
        "reborn": true,
        "windfury": false,
        "stealth": true,
        "frozen": false,
        "dormant": true,
        "lifesteal": false,
        "silenced": true,
        "immune": false,
        "cantAttack": true,
        "titanUsed": 0,
        "titanMax": 3,
        "marks": [
          "shield",
          "reborn",
          "stealth",
          "dormant",
          "silence",
          "cantAttack"
        ],
        "atkHp": "1/1",
        "assemble": {
          "en": [
            "Combo:",
            "Draw a card."
          ],
          "zh": [
            "连击：",
            "抽一张牌。"
          ]
        },
        "keywords": [
          {
            "key": "overlay.oppHandAged",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        ]
      }
    ]
  },
  "counters": null,
  "effects": {
    "mine": [
      {
        "entityId": 90,
        "cardId": "CS2_112",
        "name": "灰烬使者",
        "cost": 5,
        "kind": "weapon",
        "stacks": 2,
        "progress": 1,
        "total": 3,
        "durability": 5,
        "damage": 2,
        "atk": 5,
        "cooldown": 1,
        "uses": 2,
        "atkDurability": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "done": true,
        "assemble": {
          "en": [
            "Combo:",
            "Draw a card."
          ],
          "zh": [
            "连击：",
            "抽一张牌。"
          ]
        },
        "keywords": [
          {
            "key": "overlay.oppHandAged",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        ]
      }
    ],
    "opp": [
      {
        "entityId": 91,
        "cardId": "CS2_113",
        "name": "任务",
        "cost": 1,
        "kind": "quest"
      },
      {
        "cardId": "CS2_114",
        "name": "武器",
        "cost": 3,
        "kind": "weapon",
        "stacks": 3,
        "progress": 2,
        "total": 4,
        "durability": 1,
        "damage": 3,
        "atk": 3,
        "cooldown": 0,
        "uses": 1,
        "atkDurability": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "done": true,
        "assemble": {
          "en": [
            "Combo:",
            "Draw a card."
          ],
          "zh": [
            "连击：",
            "抽一张牌。"
          ]
        },
        "keywords": [
          {
            "key": "overlay.oppHandAged",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        ]
      }
    ]
  },
  "discover": {
    "sourceName": "发现源",
    "cards": [
      {
        "entityId": 90,
        "cardId": "CS2_029",
        "name": "火球术",
        "cost": 4,
        "inArenaPool": true,
        "wr": 55.5,
        "wrN": 900,
        "assembleHalf": 1,
        "assembleSelected": true,
        "assembleHovered": true,
        "assemble": {
          "en": [
            "Combo:",
            ""
          ],
          "zh": [
            "连击：",
            ""
          ]
        }
      }
    ]
  },
  "session": {
    "wins": 4,
    "losses": 2,
    "tied": 1,
    "streak": {
      "result": "WON",
      "count": 3
    },
    "bgGames": 2,
    "bgAvgPlace": 3.5,
    "bgPlaces": [
      1,
      0,
      1
    ],
    "bgTop1": 1,
    "bgTop4": 2,
    "bgRatingDelta": -25,
    "bgDuoGames": 3,
    "bgDuoAvgPlace": 2.25,
    "bgDuoTop1": 1,
    "bgDuoTop2": 2,
    "bgDuoRatingDelta": 40,
    "bgDuoPlaces": [
      1,
      1,
      0,
      1
    ]
  },
  "bg": {
    "deityAtk": 8,
    "deityHealth": 12,
    "heroes": [
      {
        "heroCardId": "TB_BaconShop_HERO_01",
        "name": "英雄",
        "health": 30,
        "armor": 5,
        "techLevel": 4,
        "place": 2,
        "isMine": true,
        "isNextOpponent": false,
        "isLastCombatOpponent": true,
        "lastBoard": [
          {
            "cardId": "BG_CS2_029",
            "name": "随从",
            "cost": 3,
            "atk": 5,
            "health": 6
          }
        ],
        "boards": [
          {
            "turn": 5,
            "cards": [
              {
                "cardId": "BG_CS2_029",
                "name": "随从",
                "cost": 3,
                "atk": 5,
                "health": 6
              }
            ]
          }
        ],
        "trinkets": [
          {
            "cardId": "TRK_1",
            "name": "饰品"
          }
        ],
        "tierUps": [
          {
            "tier": 3,
            "turn": 6
          }
        ],
        "avgPlace": 4.25,
        "top4Pct": 52.5,
        "top1Pct": 13.5,
        "cloudN": 12000,
        "isTeammate": false
      }
    ],
    "myCombatBoard": {
      "turn": 6,
      "cards": [
        {
          "cardId": "BG_CS2_029",
          "name": "随从",
          "cost": 3,
          "atk": 5,
          "health": 6
        }
      ]
    },
    "duoBoards": {
      "myTeammate": {
        "heroCardId": "H1",
        "heroName": "队友",
        "board": {
          "turn": 6,
          "cards": [
            {
              "cardId": "BG_CS2_029",
              "name": "随从",
              "cost": 3,
              "atk": 5,
              "health": 6
            }
          ]
        }
      },
      "oppTeammate": {
        "heroCardId": "H3",
        "heroName": "对手队友",
        "board": {
          "turn": 6,
          "cards": [
            {
              "cardId": "BG_CS2_030",
              "name": "随从乙",
              "cost": 2,
              "atk": 2,
              "health": 3
            }
          ]
        }
      }
    },
    "anomaly": {
      "cardId": "ANOM_1",
      "name": "异常"
    },
    "myTrinkets": [
      {
        "cardId": "TRK_1",
        "name": "饰品"
      }
    ],
    "seenRaces": [
      "MURLOC"
    ],
    "availableRaces": [
      "MURLOC",
      "BEAST"
    ],
    "triplesNear": [
      {
        "cardId": "BG_CS2_029",
        "name": "随从"
      }
    ],
    "gold": 7,
    "goldNext": 8,
    "bloodGemAtk": 2,
    "bloodGemHealth": 2,
    "hpCurve": [
      {
        "turn": 1,
        "mine": 40,
        "opp": 38
      },
      {
        "turn": 2,
        "mine": 36
      }
    ],
    "shop": [
      {
        "cardId": "BG_CS2_029",
        "name": "随从",
        "cost": 3,
        "type": "MINION",
        "rarity": "RARE",
        "attack": 3,
        "health": 4,
        "mechanics": [
          "TAUNT",
          "DEATHRATTLE"
        ],
        "pos": 2
      }
    ],
    "oppMmr": [
      {
        "name": "Foo",
        "rating": 9000,
        "rank": 12
      }
    ],
    "heroPicks": [
      {
        "heroCardId": "H2",
        "name": "候选",
        "avgPlace": 4.1,
        "top4Pct": 55.5,
        "top1Pct": 14.25,
        "cloudN": 999
      }
    ],
    "offer": {
      "kind": "darkGift",
      "candidates": [
        {
          "cardId": "BG25_040",
          "name": "候选",
          "statId": "BG36_MidGameEffect_000t13",
          "giftName": "礼品",
          "cloudAvgPlace": 3.77,
          "cloudPickPct": 33.6,
          "cloudN": 37860,
          "myOffered": 4,
          "myPicked": 2,
          "myAvgPlace": 3.5
        }
      ]
    },
    "isDuo": true
  },
  "bgPool": {
    "tiers": [
      {
        "tier": 1,
        "minions": [
          {
            "cardId": "BG_CS2_029",
            "name": "随从",
            "races": [
              "MURLOC"
            ],
            "seen": 3,
            "remaining": 15
          }
        ]
      }
    ]
  },
  "metaStats": {
    "CS2_029": {
      "wr": 55.5,
      "mullKeep": 61.25,
      "mullWr": 58.5,
      "wrN": 1200,
      "mullKeepN": 800,
      "mullWrN": 700,
      "wrReliable": true,
      "mullKeepReliable": false,
      "mullWrReliable": true,
      "wrSliced": true,
      "mullKeepSliced": false,
      "mullWrSliced": true
    }
  },
  "metaStatsSources": {
    "CS2_029": {
      "wr": "cloud",
      "mullKeep": "local",
      "mullWr": "sample"
    }
  },
  "metaStatsSample": false,
  "status": {
    "health": {
      "kind": "err",
      "err": 1,
      "warn": 1,
      "unknown": 1,
      "rows": [
        {
          "id": "st-hspath",
          "group": "game",
          "kind": "err"
        }
      ],
      "groups": [
        {
          "group": "game",
          "err": 1,
          "pending": 1
        }
      ],
      "firstErr": "st-hspath",
      "firstWarn": "st-cards",
      "firstUnknown": "st-mem",
      "pill": {
        "key": "status.health.pending",
        "n": 1,
        "plural": false
      }
    },
    "arenaContext": true,
    "page": {
      "rows": [
        {
          "id": "st-hspath",
          "group": "game",
          "tone": "err",
          "text": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "tipRaw": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "actions": [
            {
              "kind": "deepLink",
              "labelKey": "act.manualPath",
              "anchor": "set-hspath",
              "messageKey": "status.localUnresolved.why"
            }
          ]
        }
      ],
      "groups": [
        {
          "group": "game",
          "text": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      ],
      "hero": {
        "tone": "err",
        "lead": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "fixes": [
          {
            "kind": "recheck",
            "labelKey": "act.retry",
            "anchor": "st-hspath",
            "messageKey": "status.localUnresolved.why"
          }
        ]
      },
      "session": {
        "value": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "sub": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "bucket": "solo",
        "metrics": [
          {
            "metric": "bgAvg",
            "labelKey": "session.metric.bgAvg",
            "value": "3"
          }
        ]
      },
      "preview": {
        "labelKey": "btn.overlayPreview.off",
        "on": false
      },
      "footerTip": true,
      "restoreToast": {
        "id": 1,
        "tone": "info",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "sticky": false
      }
    },
    "onboarding": {
      "active": true,
      "steps": [
        {
          "done": false,
          "err": true,
          "loading": false,
          "text": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "action": {
            "kind": "repickHsPath",
            "labelKey": "onboard.act.manualPath",
            "anchor": "set-hspath",
            "messageKey": "status.localUnresolved.why"
          }
        }
      ],
      "ready": 1,
      "allDone": false,
      "uiModePick": "normal",
      "previewMarkDue": false,
      "previewStepValue": 0,
      "toggles": [
        {
          "key": "memoryReaderEnabled",
          "id": "onboard-memory-reader",
          "labelKey": "onboard.privacy.memory",
          "hintKey": "onboard.privacy.memoryHint",
          "on": true
        }
      ]
    }
  },
  "cloud": {
    "degraded": true,
    "archetypesStale": true,
    "archetypesPatch": "36.2",
    "archetypes": {
      "奥秘法": {
        "wr": 53.5,
        "n": 12000
      }
    },
    "constructed": {
      "source": "Firestone",
      "format": "standard",
      "rank": "legend-diamond",
      "time": "last-patch",
      "updatedAt": 1758268800000,
      "fetchedAt": 1758268800100,
      "aggregate": false,
      "archetypeId": 17,
      "archetypeName": "奥秘法",
      "matchedCards": 22,
      "coinPlay": "play",
      "opponentClass": "mage"
    },
    "arenaClasses": {
      "underground": [
        {
          "playerClass": "mage",
          "games": 120,
          "wins": 480,
          "wr": 55.5,
          "wrTone": "wr-mid"
        }
      ],
      "normal": [
        {
          "playerClass": "rogue",
          "games": 90,
          "wins": 300,
          "wr": 51.25,
          "wrTone": "wr-mid"
        }
      ]
    }
  },
  "overlay": {
    "scene": "opp",
    "matchKey": "1758268800000|1",
    "settling": false,
    "phase": "nodeck",
    "panels": {
      "deck": true,
      "opp": true,
      "bg": false,
      "arenaStage": false,
      "secretCands": true,
      "mulliganStage": false,
      "oppHandMarkers": true,
      "secretsInDeck": false
    },
    "solo": {
      "deckPhase": "waiting",
      "bg": false,
      "arena": false
    },
    "autoExpand": [
      "fxMine",
      "fxOpp",
      "secrets"
    ],
    "mulligan": {
      "cards": [
        {
          "cardId": "CS2_029",
          "name": "火球术",
          "pos": 1,
          "keepPct": 61.5,
          "keepWr": 52.25,
          "tone": "keep",
          "advice": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "keepText": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "wrText": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "sample": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "tip": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      ],
      "withHead": true,
      "miss": {
        "key": "deck.matchupSample",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      }
    },
    "handMarkers": {
      "compact": false,
      "chips": [
        {
          "turn": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "badge": "stolen",
          "prepared": true,
          "cost": 4,
          "name": "暴风城勇…",
          "buffs": 2,
          "aged": true,
          "round": 2
        }
      ]
    }
  },
  "counterBadges": [
    {
      "id": "fatigue",
      "side": "mine",
      "tone": "resource",
      "label": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "text": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "tip": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "visible": true,
      "danger": true,
      "zero": true
    }
  ],
  "skin": {
    "main": {
      "cssVars": {
        "--hm-base": "#151517",
        "--hm-accent": "#3b8de0"
      },
      "base": "dark",
      "tileTone": "dark",
      "classScheme": "wow",
      "semanticScheme": "default",
      "panelAlpha": 0.9
    },
    "overlay": {
      "cssVars": {
        "--hm-surface-rgb": "15 16 22",
        "--hm-panel-image": "none"
      },
      "base": "dark",
      "tileTone": "light",
      "classScheme": "frame",
      "semanticScheme": "deuteranopia",
      "panelAlpha": 0.94
    },
    "autoLight": {
      "main": {
        "cssVars": {
          "--hm-base": "#151517",
          "--hm-accent": "#3b8de0"
        },
        "base": "dark",
        "tileTone": "dark",
        "classScheme": "wow",
        "semanticScheme": "default",
        "panelAlpha": 0.9
      },
      "overlay": {
        "cssVars": {
          "--hm-surface-rgb": "15 16 22",
          "--hm-panel-image": "none"
        },
        "base": "dark",
        "tileTone": "light",
        "classScheme": "frame",
        "semanticScheme": "deuteranopia",
        "panelAlpha": 0.94
      }
    }
  },
  "arenaDraft": {
    "stage": {
      "kind": "offer",
      "cards": [
        {
          "cardId": "CS2_029",
          "recommended": true,
          "tip": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "sample": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "stats": [
            {
              "label": {
                "key": "status.health.errors",
                "vars": {
                  "n": {
                    "num": 2.5
                  }
                },
                "plural": 3,
                "fallback": {
                  "raw": "fallback"
                },
                "raw": "raw",
                "parts": [
                  {
                    "key": "misc.other"
                  }
                ],
                "sepKey": "list.sep",
                "sep": " · ",
                "format": "clock",
                "num": 1.5
              },
              "value": "1.20",
              "tone": "impact-pos"
            }
          ],
          "package": "52.3 / 47.0 · 2/3"
        }
      ],
      "withHead": true,
      "note": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "redraft": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "miss": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      }
    },
    "list": {
      "kind": "offer",
      "sub": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "waiting": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "statsMiss": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "rows": [
        {
          "cardId": "CS2_029",
          "right": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "pct": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "tip": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "package": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      ],
      "redraft": {
        "sub": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "rows": [
          {
            "cardId": "CS2_033",
            "right": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            },
            "pct": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            },
            "tip": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            }
          }
        ]
      }
    }
  },
  "oppPanel": {
    "chips": [
      {
        "kind": "archetype",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "prio": 1
      }
    ],
    "subTip": {
      "key": "status.health.errors",
      "vars": {
        "n": {
          "num": 2.5
        }
      },
      "plural": 3,
      "fallback": {
        "raw": "fallback"
      },
      "raw": "raw",
      "parts": [
        {
          "key": "misc.other"
        }
      ],
      "sepKey": "list.sep",
      "sep": " · ",
      "format": "clock",
      "num": 1.5
    },
    "handCount": {
      "key": "status.health.errors",
      "vars": {
        "n": {
          "num": 2.5
        }
      },
      "plural": 3,
      "fallback": {
        "raw": "fallback"
      },
      "raw": "raw",
      "parts": [
        {
          "key": "misc.other"
        }
      ],
      "sepKey": "list.sep",
      "sep": " · ",
      "format": "clock",
      "num": 1.5
    },
    "mulligan": {
      "key": "status.health.errors",
      "vars": {
        "n": {
          "num": 2.5
        }
      },
      "plural": 3,
      "fallback": {
        "raw": "fallback"
      },
      "raw": "raw",
      "parts": [
        {
          "key": "misc.other"
        }
      ],
      "sepKey": "list.sep",
      "sep": " · ",
      "format": "clock",
      "num": 1.5
    },
    "sections": {
      "secrets": true,
      "grave": true,
      "effects": false,
      "playOrder": true,
      "guess": true
    },
    "guessInferred": true,
    "secrets": {
      "title": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "possible": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "demo": false,
      "floatReady": true
    },
    "alerts": [
      {
        "tone": "unknown",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "ingestAlerts": [
      {
        "tone": "err",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "guessTip": [
      {
        "key": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "value": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ]
  },
  "deckPanel": {
    "alerts": [
      {
        "tone": "unknown",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "session": {
      "face": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "rows": [
        {
          "labelKey": "session.bgAvg",
          "labelTemplate": true,
          "value": "3.3"
        }
      ]
    },
    "think": {
      "key": "status.health.errors",
      "vars": {
        "n": {
          "num": 2.5
        }
      },
      "plural": 3,
      "fallback": {
        "raw": "fallback"
      },
      "raw": "raw",
      "parts": [
        {
          "key": "misc.other"
        }
      ],
      "sepKey": "list.sep",
      "sep": " · ",
      "format": "clock",
      "num": 1.5
    },
    "turnNo": {
      "key": "status.health.errors",
      "vars": {
        "n": {
          "num": 2.5
        }
      },
      "plural": 3,
      "fallback": {
        "raw": "fallback"
      },
      "raw": "raw",
      "parts": [
        {
          "key": "misc.other"
        }
      ],
      "sepKey": "list.sep",
      "sep": " · ",
      "format": "clock",
      "num": 1.5
    }
  },
  "bgPanel": {
    "alerts": [
      {
        "tone": "err",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "sub": [
      {
        "kind": "turn",
        "text": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "prio": 1
      }
    ],
    "goldTip": {
      "key": "status.health.errors",
      "vars": {
        "n": {
          "num": 2.5
        }
      },
      "plural": 3,
      "fallback": {
        "raw": "fallback"
      },
      "raw": "raw",
      "parts": [
        {
          "key": "misc.other"
        }
      ],
      "sepKey": "list.sep",
      "sep": " · ",
      "format": "clock",
      "num": 1.5
    },
    "env": {
      "tribes": {
        "label": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "tip": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "approx": true,
        "races": [
          {
            "race": "MURLOC",
            "text": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            },
            "pinned": true
          }
        ]
      },
      "shop": [
        {
          "cardId": "BG_MURLOC",
          "name": "鱼人",
          "want": true,
          "pin": "race",
          "tip": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      ],
      "oppMmr": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      }
    },
    "hpCurve": {
      "minePoints": "0,2 100,5.6",
      "oppPoints": "0,2 100,9.2",
      "mineLegend": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "oppLegend": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "tip": {
        "title": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        },
        "rows": [
          {
            "key": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            },
            "value": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            }
          }
        ]
      }
    },
    "heroPicks": [
      {
        "heroCardId": "TB_BaconShop_HERO_01",
        "name": "英雄",
        "stat": {
          "key": "status.health.errors",
          "vars": {
            "n": {
              "num": 2.5
            }
          },
          "plural": 3,
          "fallback": {
            "raw": "fallback"
          },
          "raw": "raw",
          "parts": [
            {
              "key": "misc.other"
            }
          ],
          "sepKey": "list.sep",
          "sep": " · ",
          "format": "clock",
          "num": 1.5
        }
      }
    ],
    "offer": {
      "kind": "darkGift",
      "title": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "hint": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "rows": [
        {
          "cardId": "BG_A",
          "label": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "cloud": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "mine": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      ]
    },
    "heroes": [
      {
        "heroCardId": "TB_BaconShop_HERO_01",
        "place": {
          "tone": "top4",
          "tip": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        },
        "hpText": "10+3",
        "hpLow": true,
        "tier": {
          "lastUpRound": 6,
          "tip": {
            "title": {
              "key": "status.health.errors",
              "vars": {
                "n": {
                  "num": 2.5
                }
              },
              "plural": 3,
              "fallback": {
                "raw": "fallback"
              },
              "raw": "raw",
              "parts": [
                {
                  "key": "misc.other"
                }
              ],
              "sepKey": "list.sep",
              "sep": " · ",
              "format": "clock",
              "num": 1.5
            },
            "rows": [
              {
                "key": {
                  "key": "status.health.errors",
                  "vars": {
                    "n": {
                      "num": 2.5
                    }
                  },
                  "plural": 3,
                  "fallback": {
                    "raw": "fallback"
                  },
                  "raw": "raw",
                  "parts": [
                    {
                      "key": "misc.other"
                    }
                  ],
                  "sepKey": "list.sep",
                  "sep": " · ",
                  "format": "clock",
                  "num": 1.5
                },
                "value": {
                  "key": "status.health.errors",
                  "vars": {
                    "n": {
                      "num": 2.5
                    }
                  },
                  "plural": 3,
                  "fallback": {
                    "raw": "fallback"
                  },
                  "raw": "raw",
                  "parts": [
                    {
                      "key": "misc.other"
                    }
                  ],
                  "sepKey": "list.sep",
                  "sep": " · ",
                  "format": "clock",
                  "num": 1.5
                }
              }
            ]
          }
        },
        "cloud": {
          "text": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "tip": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        },
        "trinkets": "甲 · 乙",
        "board": {
          "latest": 1,
          "recent": [
            {
              "index": 1,
              "label": {
                "key": "status.health.errors",
                "vars": {
                  "n": {
                    "num": 2.5
                  }
                },
                "plural": 3,
                "fallback": {
                  "raw": "fallback"
                },
                "raw": "raw",
                "parts": [
                  {
                    "key": "misc.other"
                  }
                ],
                "sepKey": "list.sep",
                "sep": " · ",
                "format": "clock",
                "num": 1.5
              }
            }
          ],
          "encounters": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      }
    ],
    "lastCombat": {
      "oppBoard": {
        "turn": 9,
        "cards": [
          {
            "cardId": "BG_O",
            "name": "随从",
            "cost": 2,
            "atk": 3,
            "health": 4
          }
        ]
      },
      "columns": [
        {
          "side": "oppTeammate",
          "title": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          }
        }
      ]
    },
    "session": {
      "bucket": "duo",
      "text": {
        "key": "status.health.errors",
        "vars": {
          "n": {
            "num": 2.5
          }
        },
        "plural": 3,
        "fallback": {
          "raw": "fallback"
        },
        "raw": "raw",
        "parts": [
          {
            "key": "misc.other"
          }
        ],
        "sepKey": "list.sep",
        "sep": " · ",
        "format": "clock",
        "num": 1.5
      },
      "metrics": [
        {
          "labelKey": "session.duoAvg",
          "labelTemplate": true,
          "value": "2.3"
        }
      ],
      "places": "1×1 · 4×1"
    },
    "pins": {
      "minions": [
        "BG_MECH"
      ],
      "races": [
        "MURLOC"
      ],
      "remember": true
    },
    "pool": {
      "races": [
        {
          "race": "MECHANICAL",
          "text": {
            "key": "status.health.errors",
            "vars": {
              "n": {
                "num": 2.5
              }
            },
            "plural": 3,
            "fallback": {
              "raw": "fallback"
            },
            "raw": "raw",
            "parts": [
              {
                "key": "misc.other"
              }
            ],
            "sepKey": "list.sep",
            "sep": " · ",
            "format": "clock",
            "num": 1.5
          },
          "pinned": false
        }
      ],
      "pinned": [
        {
          "tier": 1,
          "cardId": "BG_MECH"
        }
      ],
      "pinnedRows": [
        "BG_MECH",
        "BG_MURLOC"
      ],
      "pinnedMinions": [
        "BG_MECH"
      ]
    }
  }
}"##;

#[cfg(test)]
mod tests {
    use super::{
        camel_case, contract_source, pixel_pos_keys, rust_struct_fields, saturated_counters_from,
        with_anchors, STATE_TEMPLATE,
    };
    use crate::jscompat::json::{self, stringify, JsValue};
    use crate::jscompat::node;

    #[test]
    fn template_round_trips_through_js_stringify() {
        let state = json::parse(STATE_TEMPLATE).unwrap();
        assert_eq!(stringify(&state, "  "), STATE_TEMPLATE);
        assert_eq!(state.get("settings"), Some(&JsValue::Null));
        assert_eq!(state.get("counters"), Some(&JsValue::Null));
    }

    /// 与 serde_derive 的 `RenameRule::CamelCase` 同口径（契约宏的 `rename_all = "camelCase"`）。
    #[test]
    fn camel_case_follows_serde_rename_all() {
        assert_eq!(camel_case("my_fatigue"), "myFatigue");
        assert_eq!(
            camel_case("overlay_pos_opp_hand_markers"),
            "overlayPosOppHandMarkers"
        );
        assert_eq!(camel_case("lang"), "lang");
        assert_eq!(camel_case("r#type"), "type");
        assert_eq!(camel_case("my_2d_view"), "my2dView");
        assert_eq!(camel_case("_leading"), "leading");
    }

    /// 契约宏写法：注释整行跳过，`rename` 覆盖线上名，`skip` 的字段不收，按声明序。
    #[test]
    fn struct_fields_follow_contract_macro_layout() {
        let src = "contract! {\n    /// 文档里有 { 花括号 }\n    pub struct Demo {\n        \
                   /// 字段文档\n        pub my_count: i64,\n        \
                   #[serde(skip_serializing_if = \"Option::is_none\")]\n        \
                   pub opp_flag: Option<bool>,\n        // 普通注释\n\n        \
                   #[serde(skip)]\n        pub internal: String,\n        \
                   #[serde(rename = \"wire\")]\n        pub renamed_field: Vec<String>,\n        \
                   pub last_one: Option<i64>,\n    }\n}\n\npub struct Other {\n    pub x: i64,\n}\n";
        let got = rust_struct_fields(src, "Demo").unwrap();
        let want: Vec<(String, String)> = [
            ("myCount", "i64"),
            ("oppFlag", "Option<bool>"),
            ("wire", "Vec<String>"),
            ("lastOne", "Option<i64>"),
        ]
        .iter()
        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
        .collect();
        assert_eq!(got, want);
        assert_eq!(
            rust_struct_fields(src, "Other").unwrap(),
            vec![("x".to_string(), "i64".to_string())]
        );
        assert!(rust_struct_fields(src, "Missing").is_err());
    }

    /// 字段集合不是「一行一个平铺字段」时宁可报错，不铺出错的样本。
    #[test]
    fn struct_fields_refuse_flatten_and_wrapped_lines() {
        let flat =
            "pub struct F {\n    pub a: i64,\n    #[serde(flatten)]\n    pub rest: Extra,\n}\n";
        assert!(rust_struct_fields(flat, "F").is_err());
        let wrapped =
            "pub struct W {\n    pub m: IndexMap<\n        String,\n        i64,\n    >,\n}\n";
        assert!(rust_struct_fields(wrapped, "W").is_err());
        let unclosed = "pub struct U {\n    pub a: i64,\n";
        assert!(rust_struct_fields(unclosed, "U").is_err());
        // 别名 / 单向跳过：线上字段集合推不准，报错
        for attr in ["alias = \"old\"", "skip_serializing", "skip_deserializing"] {
            let src = format!("pub struct A {{\n    #[serde({attr})]\n    pub a: i64,\n}}\n");
            assert!(rust_struct_fields(&src, "A").is_err(), "{attr} 应报错");
        }
        // serde 以外的属性：认不出它改不改线上形状，报错
        let other_attr = "pub struct C {\n    #[doc(hidden)]\n    pub a: i64,\n}\n";
        assert!(rust_struct_fields(other_attr, "C").is_err());
        // 不影响字段集合的属性照常收
        let fine =
            "pub struct B {\n    #[serde(default, skip_serializing_if = \"Vec::is_empty\")]\n    \
                    pub list: Vec<String>,\n}\n";
        assert_eq!(
            rust_struct_fields(fine, "B").unwrap(),
            vec![("list".to_string(), "Vec<String>".to_string())]
        );
        let src = "pub struct CountersVM {\n    pub my_mystery: Option<Mystery>,\n}\n";
        assert!(saturated_counters_from(src).is_err(), "没见过的类型要报错");
    }

    /// 真契约源码：像素位置键是那 6 个；按 Rust 契约铺出的 `counters` 与仓库夹具里的 `counters` 段逐字节相同；
    /// 夹具的 `settings` 段已经补齐了 anchor（再过一遍 `with_anchors` 不变）。契约加了计数器字段却没重新生成夹具，
    /// 这里红。
    #[test]
    fn real_contract_matches_the_committed_fixture() {
        let root = node::repo_root().unwrap();
        let src = contract_source(&root).unwrap();
        assert_eq!(
            pixel_pos_keys(&src).unwrap(),
            [
                "overlayPosDeck",
                "overlayPosOpp",
                "overlayPosBg",
                "overlayPosArena",
                "overlayPosMulligan",
                "overlayPosOppHandMarkers",
            ]
        );
        let fixture = json::parse(
            &node::read_text(
                &root
                    .join("crates")
                    .join("hm-core")
                    .join("tests")
                    .join("fixtures")
                    .join("appstate.sample.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let counters = saturated_counters_from(&src).unwrap();
        assert!(
            json::entries(&counters).len() >= 200,
            "CountersVM 字段读少了"
        );
        assert_eq!(
            stringify(&counters, "  "),
            stringify(fixture.get("counters").unwrap(), "  ")
        );
        let settings = fixture.get("settings").unwrap();
        assert_eq!(
            stringify(&with_anchors(&root, settings).unwrap(), "  "),
            stringify(settings, "  ")
        );
    }

    /// 夹具整份必须是生成器输出（H-81）。上面那条只对 `settings` / `counters`；手改其它 VM
    /// 过去查不出来。
    #[test]
    fn committed_fixture_matches_the_generator() {
        let root = node::repo_root().unwrap();
        let out = super::fixture_file(&root);
        let settings = super::existing_settings(&out).expect("夹具有 settings 段");
        let rendered = super::render_fixture(&root, &settings).unwrap();
        let on_disk = std::fs::read(&out).unwrap();
        let same = on_disk
            .iter()
            .zip(rendered.as_bytes())
            .take_while(|(a, b)| a == b)
            .count();
        assert!(
            on_disk == rendered.as_bytes(),
            "夹具从第 {same} 字节起不是生成器输出；请跑 cargo xtask gen-contract-fixture"
        );
    }
}
