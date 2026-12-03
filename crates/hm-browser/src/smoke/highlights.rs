//! Real host captures for side, zone and exact-id highlight regressions.
//! Input, export provenance and bounded presentation models live next to the fixture.
use super::{checks::Outcome, scenarios, wovl, Smoke, MOCK_JS, OVERLAY_PAGE};
use crate::browser::{Ctx, PageOpts, Tab, R};
use serde_json::{json, Value};
use std::path::Path;

const CAPTURE: &str = "crates/hm-browser/fixtures/d63-host-projection.json";
const INPUT: &str = "crates/hm-browser/fixtures/d63-host-input.json";
const PROVENANCE: &str = "crates/hm-browser/fixtures/d63-host-provenance.json";
const PROBE: &str = include_str!("../../assets/highlights-probe.js");

fn capture(repo: &Path) -> R<Value> {
    let read = |rel: &str| -> R<Value> {
        let bytes = std::fs::read(repo.join(rel)).ctx(&format!("read {rel}"))?;
        serde_json::from_slice(&bytes).ctx(&format!("parse {rel}"))
    };
    let mut value = read(CAPTURE)?;
    let source = read(INPUT)?;
    let provenance = read(PROVENANCE)?;
    let build = provenance["cards"]["build"]
        .as_i64()
        .ok_or("highlight capture provenance lacks a card build")?;
    if value["input"] != source || value["cardsBuild"].as_i64() != Some(build) {
        return Err("highlight capture input/build differs from its real host source".to_owned());
    }
    let phases = value["phases"]
        .as_array()
        .ok_or("highlight capture lacks phases")?;
    let names = [
        "mulligan",
        "accepted",
        "known-edges-and-discover",
        "hand-left",
        "assembled",
    ];
    if phases.len() != names.len() || phases.iter().zip(names).any(|(p, n)| p["phase"] != n) {
        return Err("highlight capture phases differ from the reviewed source".to_owned());
    }
    // The checked export is now ready for comparisons with numbers returned by Chromium.
    crate::json::numbers_to_f64(&mut value);
    Ok(value)
}

fn select<'a>(capture: &'a Value, case: &Case) -> R<(&'a Value, &'a Value)> {
    let phase = capture["phases"]
        .as_array()
        .and_then(|p| p.iter().find(|p| p["phase"] == case.phase))
        .ok_or_else(|| format!("missing highlight phase {}", case.phase))?;
    let matches: Vec<_> = phase["queries"]
        .as_array()
        .ok_or("missing highlight queries")?
        .iter()
        .filter(|q| q["name"] == case.query)
        .collect();
    if matches.len() != 1 {
        return Err(format!(
            "highlight query {} needs one exact match",
            case.query
        ));
    }
    Ok((&phase["frame"], matches[0]))
}

fn model_frame(frame: &Value, case: &Case, repo: &Path) -> R<Value> {
    let mut state = frame.clone();
    state["i18n"] = scenarios::load_json(repo, "locales/zh-CN.json")?;
    state["hs"]["hsWindow"] = json!({"client":{"x":0,"y":0,"width":1920,"height":1080},"monitorWork":{"x":0,"y":0,"width":1920,"height":1040},"foreground":true,"minimized":false,"mode":"borderless","dpi":96});
    if case.phase == "mulligan" {
        wovl::model_mulligan_scores_ready(&mut state)?;
    }
    Ok(state)
}

fn matches(node: &Value, spec: &str) -> bool {
    let Some((kind, id)) = spec.split_once(':') else {
        return false;
    };
    if node["cardId"] != id {
        return false;
    }
    match kind {
        "me.hand" => {
            node["side"] == "me" && node["attrs"]["cardZone"] == "hand" && node["tag"] == "section"
        }
        "me.deck.main" => node["owner"] == "#deck-panel" && node["attrs"]["deckMain"] == "1",
        "me.deck.gained" => node["owner"] == "#deck-panel" && node["attrs"]["deckGained"] == "1",
        "me.deck.top" => node["owner"] == "#deck-panel" && node["attrs"]["deckKnown"] == "top",
        "me.deck.bottom" => {
            node["owner"] == "#deck-panel" && node["attrs"]["deckKnown"] == "bottom"
        }
        "me.board" => node["owner"] == "#deck-panel" && node["zone"] == "board",
        "opp.board" => node["owner"] == "#opp-panel" && node["zone"] == "board",
        "me.spare" => node["path"]
            .as_str()
            .is_some_and(|p| p.contains(".sideboard-block") || p.contains(".sideboard-drawer")),
        "me.discover" => node["path"]
            .as_str()
            .is_some_and(|p| p.contains(".discover-block")),
        "me.grave" => node["path"]
            .as_str()
            .is_some_and(|p| p.contains(".grave-block")),
        _ => false,
    }
}

fn assertion(kind: &str, node: &str, pass: bool, detail: Value) -> Value {
    json!({"kind":kind,"node":node,"pass":pass,"detail":detail})
}

fn judge(case: &Case, query: &Value, state: &Value) -> Vec<Value> {
    let mut checks = Vec::new();
    let raw = &state["calls"][0]["args"];
    let args = raw.get("payload").unwrap_or(raw);
    checks.push(assertion(
        "host-request",
        case.anchor,
        args["cardId"] == query["request"]["cardId"]
            && args["context"] == query["request"]["context"],
        args.clone(),
    ));
    let nodes = state["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (wanted, specs) in [(true, case.lit), (false, case.unlit)] {
        for spec in specs {
            let found: Vec<_> = nodes.iter().filter(|n| matches(n, spec)).cloned().collect();
            let pass = !found.is_empty() && found.iter().all(|n| n["synergy"] == wanted);
            checks.push(assertion(
                if wanted { "lit" } else { "unlit" },
                spec,
                pass,
                json!(found),
            ));
        }
    }
    checks
}

fn passed(checks: &[Value]) -> bool {
    checks.iter().all(|c| c["pass"] == true)
}

impl Smoke {
    pub(super) async fn d63_highlights(&self, group: &str) -> R<Outcome> {
        let capture = capture(&self.repo)?;
        let mut results = Vec::new();
        for case in CASES.iter().filter(|c| c.group == group) {
            results.push(self.highlight_case(&capture, case).await?);
        }
        if results.is_empty() {
            return Err(format!("unknown highlight group {group}"));
        }
        let pass = results.iter().all(|r| r["pass"] == true);
        Ok(Outcome { pass, detail: json!({"group":group,"cases":results,"source":CAPTURE,"models":["window geometry","mulligan scores only; identities preserved","current locale dictionary","lifecycle: exhausted original and shuffled copy"],"cardArt":"local image service not covered"}), expect: json!("Real host replies retain local side, actual branch zone and exact card identity; dynamic and scoped highlights remain independent") })
    }

    async fn highlight_case(&self, capture: &Value, case: &Case) -> R<Value> {
        let (frame, query) = select(capture, case)?;
        let scenario = json!({"label":"overlay","state":model_frame(frame,case,&self.repo)?,"matches":[],"archived":[],"fail":{"get_card_details":query["reply"]}});
        let tab = self
            .session
            .new_tab(&PageOpts {
                width: 1920,
                height: 1080,
                color_scheme: "dark",
                locale: Some("zh-CN".to_owned()),
                timezone: Some("Asia/Shanghai"),
                init_scripts: vec![
                    format!("window.__HM_SCENARIO__={scenario};"),
                    MOCK_JS.to_owned(),
                    PROBE.to_owned(),
                ],
                collect_logs: true,
            })
            .await?;
        let result = self.drive_highlight(&tab, case, query).await;
        self.session.close_tab(tab).await;
        result
    }

    async fn drive_highlight(&self, tab: &Tab, case: &Case, query: &Value) -> R<Value> {
        tab.goto(&format!("{}/{OVERLAY_PAGE}", self.origin)).await?;
        tab.wait_for(
            "!!document.querySelector('#deck-panel [data-deck-main=\"1\"]')",
            15000,
        )
        .await?;
        tab.eval("window.__hmD63.unfold()").await?;
        let anchor = json!(case.anchor);
        tab.wait_for(
            &format!("!!document.querySelector(window.__hmD63.locate({anchor}))"),
            10000,
        )
        .await?;
        tab.settle(250).await?;
        tab.eval(&format!(
            r#"(() => {{
                const hs = window.__HM_MOCK__.getState().hs;
                window.__HM_MOCK__.patchState({{hs:{{...hs, memReader:{{...hs.memReader, hoverCardId:{}, hoverContext:{}}}}}}});
                return true;
            }})()"#,
            query["request"]["cardId"], query["request"]["context"]
        )).await?;
        tab.wait_for("window.__hmD63.detailsCalls().length>0", 2500)
            .await?;
        tab.settle(350).await?;
        let state = tab.eval("window.__hmD63.state()").await?;
        let mut checks = judge(case, query, &state);
        let mut calibration = Value::Null;
        if let Some(spec) = case.calibration {
            let corrupt = tab
                .eval(&format!("window.__hmD63.corrupt({})", json!(spec)))
                .await?;
            let failed: Vec<_> = judge(case, query, &corrupt)
                .into_iter()
                .filter(|c| c["pass"] != true)
                .collect();
            let restored = tab.eval("window.__hmD63.state()").await?;
            let caught = failed.len() == 1
                && failed[0]["kind"] == "unlit"
                && failed[0]["node"] == spec
                && passed(&judge(case, query, &restored));
            calibration = json!({"target":spec,"pass":caught,"observedFailures":failed,"scope":"deliberate single DOM class mutation calibrates this explicit negative assertion only; no production-source mutation"});
        }
        if case.lifecycle {
            checks.extend(highlight_lifecycle(tab).await?);
        }
        let logs = tab.logs();
        let errors: Vec<_> = logs
            .iter()
            .filter(|s| {
                s.starts_with("[pageerror]")
                    || (s.starts_with("[console.error]") && !s.contains("Failed to load resource"))
            })
            .cloned()
            .collect();
        let pass = passed(&checks)
            && (calibration.is_null() || calibration["pass"] == true)
            && errors.is_empty();
        Ok(
            json!({"phase":case.phase,"query":case.query,"pass":pass,"checks":checks,"calibration":calibration,"snapshot":state,"hostRequest":query["request"],"logs":logs,"errors":errors}),
        )
    }
}

async fn highlight_lifecycle(tab: &Tab) -> R<Vec<Value>> {
    const MAIN: &str = "me.deck.main:EX1_572";
    const GAINED: &str = "me.deck.gained:EX1_572";
    tab.eval(
        r#"(() => {
            const deck = structuredClone(window.__HM_MOCK__.getState().deck);
            const card = deck.cards.find(c => c.cardId === 'EX1_572');
            deck.totalRemaining = deck.totalRemaining - card.remaining + 1;
            card.remaining = 0;
            card.depleted = true;
            delete card.drawOdds;
            deck.createdCards.push({cardId: card.cardId, name: card.name, cost: card.cost, count: 1});
            window.__HM_MOCK__.patchState({deck});
            return true;
        })()"#
    ).await?;
    tab.wait_for(
        &format!("document.querySelector(window.__hmD63.locate('{GAINED}'))?.classList.contains('synergy')"),
        2500,
    ).await?;
    let repaint = tab.eval("window.__hmD63.snapshot()").await?;
    let pass = repaint.as_array().is_some_and(|nodes| {
        nodes
            .iter()
            .any(|n| matches(n, MAIN) && n["synergy"] == false)
            && nodes
                .iter()
                .any(|n| matches(n, GAINED) && n["synergy"] == true)
    });
    let mut checks = vec![assertion("repaint", GAINED, pass, repaint)];
    tab.eval(r#"(() => {
        const hs = window.__HM_MOCK__.getState().hs;
        window.__HM_MOCK__.patchState({hs:{...hs, memReader:{...hs.memReader, hoverCardId:null, hoverContext:null}}});
        return true;
    })()"#).await?;
    tab.wait_for("!document.querySelector('.synergy, .synergy-src')", 2500)
        .await?;
    checks.push(assertion("clear", "client hover ended", true, Value::Null));
    Ok(checks)
}

struct Case {
    group: &'static str,
    phase: &'static str,
    query: &'static str,
    anchor: &'static str,
    lit: &'static [&'static str],
    unlit: &'static [&'static str],

    lifecycle: bool,
    calibration: Option<&'static str>,
}
const CASES: &[Case] = &[
    Case {
        group: "ZONES",
        phase: "mulligan",
        query: "dragon-hand-deck",
        anchor: "me.deck.main:CATA_111",
        lit: &["me.hand:EX1_572", "me.deck.main:EX1_572"],
        unlit: &["me.hand:EX1_259", "me.spare:EX1_572"],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "EXACT-ID",
        phase: "mulligan",
        query: "exact-derived-damage",
        anchor: "me.deck.main:CATA_487",
        lit: &["me.hand:EX1_259", "me.deck.main:EX1_259"],
        unlit: &["me.hand:VAN_EX1_259"],

        lifecycle: false,
        calibration: Some("me.hand:VAN_EX1_259"),
    },
    Case {
        group: "ZONES",
        phase: "mulligan",
        query: "truth-seeker-branch-regions",
        anchor: "me.deck.main:JAIL_329",
        lit: &["me.hand:AT_039", "me.deck.main:AT_039"],
        unlit: &[],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "EXACT-ID",
        phase: "mulligan",
        query: "exact-id-positive-control",
        anchor: "me.deck.main:EX1_608",
        lit: &["me.hand:VAN_EX1_259", "me.hand:EX1_259"],
        unlit: &[],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "LIFECYCLE",
        phase: "accepted",
        query: "dragon-hand-deck",
        anchor: "me.deck.main:CATA_111",
        lit: &["me.deck.main:EX1_572"],
        unlit: &["me.board:EX1_572", "opp.board:EX1_572", "me.spare:EX1_572"],

        lifecycle: true,
        calibration: None,
    },
    Case {
        group: "SIDE",
        phase: "accepted",
        query: "legend-board",
        anchor: "me.deck.main:CATA_308",
        lit: &["me.board:EX1_572", "me.deck.main:EX1_572"],
        unlit: &["opp.board:EX1_572", "me.spare:EX1_572"],

        lifecycle: false,
        calibration: Some("opp.board:EX1_572"),
    },
    Case {
        group: "ZONES",
        phase: "accepted",
        query: "truth-seeker-branch-regions",
        anchor: "me.deck.main:JAIL_329",
        lit: &["me.deck.main:AT_039", "me.board:CS2_088"],
        unlit: &["me.board:AT_039", "opp.board:AT_039"],

        lifecycle: false,
        calibration: Some("me.board:AT_039"),
    },
    Case {
        group: "SIDE",
        phase: "accepted",
        query: "board-positive-control",
        anchor: "me.deck.main:JAIL_029",
        lit: &["me.board:AT_039"],
        unlit: &["opp.board:AT_039"],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "SIDE",
        phase: "accepted",
        query: "other-known-board",
        anchor: "me.deck.main:WW_003",
        lit: &["me.board:EX1_572"],
        unlit: &["opp.board:EX1_572", "me.spare:EX1_572"],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "COEXIST",
        phase: "accepted",
        query: "dynamic-and-highlight",
        anchor: "me.deck.main:TLC_817t",
        lit: &["me.deck.main:CS2_004"],
        unlit: &["opp.board:EX1_572"],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "LIFECYCLE",
        phase: "accepted",
        query: "opponent-denied",
        anchor: "opp.board:CATA_111",
        lit: &[],
        unlit: &["me.board:EX1_572", "me.deck.main:EX1_572"],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "ZONES",
        phase: "known-edges-and-discover",
        query: "all-minions-edges-and-exclusions",
        anchor: "me.deck.main:JAIL_387",
        lit: &[
            "me.deck.bottom:JAIL_399t1",
            "me.deck.gained:JAIL_399t1",
            "me.deck.top:CATA_111",
        ],
        unlit: &[
            "me.discover:EX1_572",
            "me.spare:EX1_572",
            "me.grave:EX1_001",
        ],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "ZONES",
        phase: "known-edges-and-discover",
        query: "dragon-top-and-exclusions",
        anchor: "me.deck.main:CATA_111",
        lit: &["me.deck.top:CATA_111", "me.deck.main:EX1_572"],
        unlit: &[
            "me.discover:EX1_572",
            "me.spare:EX1_572",
            "me.board:EX1_572",
        ],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "ZONES",
        phase: "hand-left",
        query: "hand-target-removed",
        anchor: "me.deck.main:CATA_111",
        lit: &["me.deck.main:EX1_572"],
        unlit: &["me.grave:EX1_572", "me.board:EX1_572"],

        lifecycle: false,
        calibration: None,
    },
    Case {
        group: "COEXIST",
        phase: "assembled",
        query: "assembled-dynamic-parts-and-highlight",
        anchor: "me.board:CATA_487",
        lit: &["me.deck.main:EX1_259"],
        unlit: &[],

        lifecycle: false,
        calibration: None,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn registered_groups_preserve_all_reviewed_assertions() {
        let expected = [
            ("SIDE", 12),
            ("ZONES", 30),
            ("EXACT-ID", 7),
            ("COEXIST", 5),
            ("LIFECYCLE", 10),
        ];
        assert_eq!(CASES.len(), 15);
        for (group, count) in expected {
            let actual: usize = CASES
                .iter()
                .filter(|c| c.group == group)
                .map(|c| 1 + c.lit.len() + c.unlit.len() + 2 * usize::from(c.lifecycle))
                .sum();
            assert_eq!(actual, count, "{group}");
        }
    }

    #[test]
    fn captured_queries_are_unique_and_entities_are_exact() {
        let capture = capture(&repo()).expect("real host capture");
        for case in CASES {
            select(&capture, case).expect("exact phase and query");
        }
        let opponent = CASES
            .iter()
            .find(|c| c.query == "opponent-denied")
            .expect("opponent case");
        let (_, q) = select(&capture, opponent).expect("opponent capture");
        assert_eq!(q["request"]["context"]["entityId"].as_f64(), Some(73.0));
        assert!(
            q["reply"].get("highlight").is_none_or(|h| {
                h["scopedOnly"] == true
                    && h["cards"].as_array().is_some_and(Vec::is_empty)
                    && h["targets"].as_array().is_some_and(Vec::is_empty)
            }),
            "opponent-denied must have no highlight targets: {}",
            q["reply"]
        );
        let assembled = CASES
            .iter()
            .find(|c| c.phase == "assembled")
            .expect("parts case");
        let (_, q) = select(&capture, assembled).expect("assembled capture");
        assert_eq!(q["request"]["context"]["entityId"].as_f64(), Some(100.0));
        let part = &q["reply"]["dynamicParts"][0];
        assert_eq!(part["source"]["cardId"], "DINO_434");
        let candidates = part["dynamic"]["cards"].as_array().expect("minion pool");
        assert_eq!(candidates.len(), 321);
        assert!(candidates.iter().all(|card| card["cardId"] != "DINO_434"));
        assert_eq!(
            q["reply"]["highlight"]["targets"].as_array().map(Vec::len),
            Some(3)
        );
        let mut duplicate = capture.clone();
        let query = duplicate["phases"][0]["queries"][0].clone();
        duplicate["phases"][0]["queries"]
            .as_array_mut()
            .expect("queries")
            .push(query);
        assert!(select(&duplicate, &CASES[0]).is_err());
    }

    #[test]
    fn negative_oracle_rejects_each_real_scope_failure_and_missing_node() {
        let capture = capture(&repo()).expect("real host capture");
        for case in CASES.iter().filter(|c| c.calibration.is_some()) {
            let (_, query) = select(&capture, case).expect("query");
            let spec = case.calibration.expect("calibration");
            let (kind, id) = spec.split_once(':').expect("locator");
            let mut node = json!({"cardId":id,"synergy":false,"owner":"#deck-panel","side":"me","zone":"board","tag":"div","attrs":{}});
            if kind == "opp.board" {
                node["owner"] = json!("#opp-panel");
                node["side"] = json!("opp");
            }
            if kind == "me.hand" {
                node["tag"] = json!("section");
                node["zone"] = json!("hand");
                node["attrs"]["cardZone"] = json!("hand");
            }
            assert!(matches(&node, spec));
            let mut state = json!({"calls":[{"args":query["request"]}],"nodes":[node],"pop":{}});
            let baseline = judge(case, query, &state);
            assert!(baseline
                .iter()
                .any(|c| c["node"] == spec && c["pass"] == true));
            state["nodes"][0]["synergy"] = json!(true);
            assert!(judge(case, query, &state)
                .iter()
                .any(|c| c["node"] == spec && c["pass"] == false));
            state["nodes"] = json!([]);
            assert!(judge(case, query, &state)
                .iter()
                .any(|c| c["node"] == spec && c["pass"] == false));
        }
    }

    #[test]
    fn presentation_model_keeps_all_real_card_identities() {
        let capture = capture(&repo()).expect("real host capture");
        let case = &CASES[0];
        let (frame, _) = select(&capture, case).expect("mulligan");
        let modeled = model_frame(frame, case, &repo()).expect("presentation model");
        for key in ["deck", "opp", "game", "board", "grave", "discover"] {
            assert_eq!(frame[key], modeled[key], "{key}");
        }
        let ids = |v: &Value| {
            v["overlay"]["mulligan"]["cards"]
                .as_array()
                .expect("cards")
                .iter()
                .map(|c| (c["cardId"].clone(), c["name"].clone(), c["pos"].clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(frame), ids(&modeled));
        assert!(frame["overlay"]["mulligan"]["miss"].is_object());
    }
}
