# Real host highlight capture

`d63-host-input.json` is synthetic Power.log input plus a production deck-code
definition. The cards and tags use build 256589. It is not a live match or a
claim that the mixed card deck is legal. `d63-host-projection.json` was exported
by the actual parser, Engine, EngineHost, card-detail resolver and frame builder;
its targets and dynamic pools were not authored by the browser test.

The first unchanged export failed because the old expectation incorrectly
excluded EX1_259 in Deck for CATA_487. The fixed upstream selector allows Hand
and Deck. CATA_308 likewise allows Hand, Deck and Play, so an older handwritten
Board-only browser response was not a faithful host capture. The source mapping
and hashes are retained in `d63-host-provenance.json`.

## Reproduce without changing the fixture

From the repository root, choose a new output directory:

```powershell
cargo xtask d63-fixture selftest
cargo xtask d63-fixture prepare --out target/d63-host-export
$env:HM_D63_EXPORT_DIR = (Resolve-Path target/d63-host-export).Path
cargo test --locked -p hm-app --all-features --lib export_highlight_host_projection -- --ignored --nocapture
cargo xtask d63-fixture verify --out target/d63-host-export
```

(`scripts/d63-host-fixture.py` provides the same `check-inputs` / `selftest` / `prepare` / `verify` commands as a compatibility wrapper.)

Use the repository's resource gate and pinned toolchain for Cargo. The app build
also needs real staged frontend assets. `prepare` reads the tracked input and
decompresses the existing `data/cards-snapshot-enUS.json.gz`; it does not download
cards or duplicate the expanded snapshot in the source tree. It refuses to reuse
an existing output directory. `verify` records differences in `comparison.json`
and never rewrites the committed fixture. A changed rule/card input fails its
identity check and requires an explicit reviewed capture update.
The Chrome workflow runs this comparison before the suite. Its
`d63-host-comparison` artifact records the result for the candidate.

Every value and type is compared. The only allowed variations are the following
positive integer millisecond fields, whose source is the processing wall clock
(`turn_start_wall`), not a fixed timestamp in the input log:

| Exact JSON pointer | Phase |
|---|---|
| `/phases/1/frame/game/turnStartedAt` | accepted |
| `/phases/2/frame/game/turnStartedAt` | known-edges-and-discover |
| `/phases/3/frame/game/turnStartedAt` | hand-left |
| `/phases/4/frame/game/turnStartedAt` | assembled |

Other game fields, timestamps, identities, ordering and all targets/pools remain
strictly compared. `selftest` proves adjacent game changes, target changes and
invalid clock types are rejected. This is a browser input capture, not a golden
allow-list expansion or an automatic blessing mechanism.

## Registered browser coverage

Five `D63-HIGHLIGHT-*` entries follow the original 90 entries without reordering
them. The 15 cases cover 71 explicit assertions: SIDE 12, ZONES 30, EXACT-ID 7,
COEXIST 8 and LIFECYCLE 14. Each real mouse request must match the captured card
id and complete context, including entity id when present. The existing mock's
fixed-reply facility returns that capture unchanged.

SIDE, ZONES and EXACT-ID each also calibrate one explicit negative assertion by
temporarily adding a wrong DOM class, measuring the expected single failure and
restoring the class. This proves sensitivity of those three assertions only; it
is not a claim of exhaustive source-mutation testing. Missing nodes fail.

Window geometry is an explicit browser model. Mulligan cases apply the existing
score-ready presentation model while preserving actual cardId/name/position.
The dictionary is the repository's current locale companion. Pin, repaint,
Escape and folding use real UI handlers. Repaint re-emits the same captured frame
with a monotonic sequence. The lifecycle case then models an exhausted original
row and one shuffled copy of the same card. The fresh request and the following
repaint keep the shuffled row highlighted while the exhausted row stays unlit.
The ordinary dynamic pool and assembled dynamicParts
cases both retain the independent highlight block.

Two of the 17 host queries are not separate DOM cases: `accepted/stale-denied`
proves stale-context rejection in the actual host and cannot be presented as a
current UI request; `accepted/exact-derived-damage` duplicates the exact-id DOM
case exercised during mulligan. The committed input retains both host checks.

WW_003 Other covers the reviewed known local Board-minion subset only. Existing
global dynamic linkage remains separate from scoped highlight eligibility. The
initial external DOM run retained 53 local card-art HTTP 404s and no script
exceptions; this fixture does not validate a card-art service or native webview
IPC. Browser reports retain network logs and fail script errors.
