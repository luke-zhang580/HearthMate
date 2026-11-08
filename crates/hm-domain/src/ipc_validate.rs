//! 入参校验器（`archive/electron-ts:src/main/ipcSchema.ts` 的 `parse*` 一族，逐条移植）。
//!
//! **渲染进程不可信**：类型、长度、白名单在这里收口，命令体再碰 store / 文件系统。
//! 每个函数都保留 TS 侧的「宽松归一化 vs 直接拒收」取舍——两者语义不同，
//! 归一化的缺字段落成空串或 `None`，拒收的是整条命令回 `invalid`。
//!
//! 上限常量名与 TS 同名（`MAX_IPC_*`），值逐字相同。
//!
//! 从 hm-app `src/ipc/validate.rs` 整文件搬来，调用方直接从本模块引。留在 hm-app `ipc/validate.rs` 的只有
//! 碰宿主的部分：调 `hm_data::cloud::meta_decks::normalize_meta_format` 的 `parse_meta_decks_query`
//! （hm-domain 不依赖 hm-data）与按契约类型读入参、读不进时记日志的 `parse_payload`（hm-domain 不依赖
//! tracing）。卡面外联限流器是 hm-app 的 `card_art::CardArtLimiter`，缺省窗口用本模块的
//! [`CARD_DETAILS_FETCH_WINDOW_MS`] / [`CARD_DETAILS_FETCH_MAX`]。

use hm_contract::deck_rules;
use hm_contract::ipc::{MATCH_PAGE_DEFAULT_LIMIT, MATCH_PAGE_MAX_LIMIT};
use hm_contract::match_sort::MatchSort;
use hm_contract::overlay::OverlayRectVM;
use hm_contract::skin::MAX_SKIN_JSON_BYTES;
use hm_contract::types::ArenaMode;
use hm_core::deckstring::{DeckDefinition, SideboardCard};
use serde_json::{json, Map, Value};

use crate::text::decode_file_url;

pub const MAX_IPC_FILTER_STR: usize = 100;
pub const MAX_IPC_ID: usize = 128;
pub const MAX_IPC_NAME: usize = 500;
pub const MAX_IPC_NOTE: usize = 100_000;
pub const MAX_IPC_CARD_ID: usize = 128;
/// 对局键 `matchRecordKey`：`${ts}:${gameType}:${myClass}:${oppClass}:${result}`，实测最长 101。
pub const MAX_IPC_MATCH_KEY: usize = 128;
pub const MAX_IPC_DECK_TEXT: usize = 256 * 1024;
pub const MAX_IPC_TAGS: usize = 100;
pub const MAX_IPC_TAG_LEN: usize = 100;
pub const MAX_SHARE_IMAGE_CHARS: usize = 12 * 1024 * 1024;
pub const SHARE_PNG_PREFIX: &str = "data:image/png;base64,";

/// `get-card-details` 的外联限流窗口（M10）。
pub const CARD_DETAILS_FETCH_WINDOW_MS: i64 = 10_000;
pub const CARD_DETAILS_FETCH_MAX: usize = 20;

/// 分享图上限。
const MAX_SHARE_IMAGE_SIDE: f64 = 8192.0;
const MAX_SHARE_IMAGE_PIXELS: f64 = 32_000_000.0;

/// TS `boundedString`：非字符串 → 空串；超长按**字符**截断（JS 的 `slice` 按 UTF-16
/// 码元，这里按 Unicode 标量——差别只出现在星际平面字符上，而这些上限都是防滥用的
/// 粗边界，不参与任何等值比较）。
#[must_use]
pub fn bounded_string(raw: Option<&Value>, max: usize) -> String {
    let Some(s) = raw.and_then(Value::as_str) else {
        return String::new();
    };
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

fn obj(raw: Option<&Value>) -> Option<&Map<String, Value>> {
    raw?.as_object()
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// 「含归档」开关（D4）：仅严格 `true` 才放开，`Boolean('false')===true` 不能算数。
#[must_use]
pub fn parse_include_archived(raw: Option<&Value>) -> bool {
    obj(raw).and_then(|o| o.get("includeArchived")) == Some(&Value::Bool(true))
}

/// `restore-data` 的 `opts`：旧调用缺省 preview；confirm/cancel 不接受 renderer 指定源目录。
#[must_use]
pub fn parse_restore_opts(raw: Option<&Value>) -> Option<hm_contract::ipc::RestoreDataOptions> {
    let opts = obj(raw);
    let action = match opts.and_then(|o| o.get("action")) {
        None => hm_contract::ipc::RestoreDataAction::Preview,
        Some(Value::String(value)) if value == "preview" => {
            hm_contract::ipc::RestoreDataAction::Preview
        }
        Some(Value::String(value)) if value == "confirm" => {
            hm_contract::ipc::RestoreDataAction::Confirm
        }
        Some(Value::String(value)) if value == "cancel" => {
            hm_contract::ipc::RestoreDataAction::Cancel
        }
        _ => return None,
    };
    Some(hm_contract::ipc::RestoreDataOptions {
        action,
        pre_clear: opts.and_then(|o| o.get("preClear")) == Some(&Value::Bool(true)),
    })
}

/// `backup-data` 的 `includeReplays`（审阅 A03 跟进）：备份是否带回放片段整树。缺省带；仅严格 `false` 才不带——
/// 缺参（旧调用方）/ 非布尔一律照缺省，不让一个形状不对的入参悄悄少备份一棵树。
#[must_use]
pub fn parse_backup_include_replays(raw: Option<&Value>) -> bool {
    raw != Some(&Value::Bool(false))
}

/// 悬浮层忽略鼠标：仅严格 `true` 才开启（TS `parseOverlayIgnore`）。
#[must_use]
pub fn parse_overlay_ignore(raw: Option<&Value>) -> bool {
    raw == Some(&Value::Bool(true))
}

/// `overlay-set-ignore` 的**新**入参：可交互矩形列表（契约变更，见 hm-app `crate::ipc` 头注释）。
///
/// 非数组 / 缺字段 / 非有限数一律丢弃该条；整体上限 64 条（面板最多四个 + 工具条，
/// 留足余量的同时挡住「上报一万个矩形把 60 fps 命中测试拖垮」）。
pub const MAX_OVERLAY_RECTS: usize = 64;

#[must_use]
pub fn parse_overlay_rects(raw: Option<&Value>) -> Vec<OverlayRectVM> {
    let Some(list) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|r| {
            let f = |k: &str| r.get(k)?.as_f64().filter(|v| v.is_finite());
            Some(OverlayRectVM {
                x: f("x")?,
                y: f("y")?,
                w: f("w").filter(|v| *v > 0.0)?,
                h: f("h").filter(|v| *v > 0.0)?,
            })
        })
        .take(MAX_OVERLAY_RECTS)
        .collect()
}

/* ───────────────────────────── 战绩筛选 ───────────────────────────── */

fn is_month_key(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..].iter().all(u8::is_ascii_digit)
}

/// 战绩筛选（[`parse_match_filter`] 的产物）：每项 `None` = 不筛。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchFilterQuery {
    pub game_type: Option<String>,
    pub my_class: Option<String>,
    pub result: Option<String>,
    pub opp_name: Option<String>,
    pub format_type: Option<String>,
    pub month: Option<String>,
    pub opp_class: Option<String>,
    pub note: Option<String>,
    pub coin_play: Option<String>,
    pub duration: Option<String>,
    pub rank_tier: Option<String>,
}

/// 战绩筛选字段全部归一化，**从不拒收**（非对象 → 全空筛选 = 全量）；规整后是空串的项落成 `None`。
#[must_use]
pub fn parse_match_filter(raw: Option<&Value>) -> MatchFilterQuery {
    let src = obj(raw);
    let get = |k: &str| src.and_then(|o| o.get(k));
    let text = |k: &str| non_empty(bounded_string(get(k), MAX_IPC_FILTER_STR));
    let trimmed = |k: &str| {
        non_empty(
            bounded_string(get(k), MAX_IPC_FILTER_STR)
                .trim()
                .to_string(),
        )
    };
    let pick = |k: &str, allowed: &[&str]| {
        get(k)
            .and_then(Value::as_str)
            .filter(|s| allowed.contains(s))
            .map(str::to_owned)
    };
    let month = bounded_string(get("month"), 7);
    MatchFilterQuery {
        game_type: text("gameType"),
        my_class: text("myClass"),
        result: pick("result", &["WON", "LOST", "TIED"]),
        opp_name: trimmed("oppName"),
        format_type: text("formatType"),
        month: is_month_key(&month).then_some(month),
        opp_class: text("oppClass"),
        note: trimmed("note"),
        coin_play: pick("coinPlay", &["coin", "play"]),
        duration: pick("duration", &["short", "mid", "long"]),
        rank_tier: pick(
            "rankTier",
            &[
                "bronze", "silver", "gold", "platinum", "diamond", "legend", "unknown",
            ],
        ),
    }
}

/// TS `clampPageInt`：非有限数回落 `fallback`，否则 floor 后夹进范围。
fn clamp_page_int(raw: Option<&Value>, fallback: i64, min: i64, max: i64) -> i64 {
    let Some(n) = raw.and_then(Value::as_f64).filter(|n| n.is_finite()) else {
        return fallback;
    };
    let floored = n.floor().clamp(min as f64, max as f64) as i64;
    floored.clamp(min, max)
}

/// [`parse_match_page_query`] 的产物：筛选 + 分页游标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchPageQuery {
    pub filter: MatchFilterQuery,
    pub sort: MatchSort,
    pub offset: i64,
    /// `1..=MATCH_PAGE_MAX_LIMIT`。
    pub limit: i64,
    /// 向前翻页的游标（对局键）；`None` = 不翻页。
    pub before: Option<String>,
    pub since_revision: Option<u64>,
    pub base_revision: Option<u64>,
    /// 增量的起点（已加载窗口里最旧一行的对局键）。
    pub oldest_key: Option<String>,
}

/// TS `parseMatchPageQuery`：筛选 + 分页游标。
#[must_use]
pub fn parse_match_page_query(raw: Option<&Value>) -> MatchPageQuery {
    let get = |k: &str| obj(raw).and_then(|o| o.get(k));
    MatchPageQuery {
        filter: parse_match_filter(raw),
        sort: get("sort")
            .and_then(Value::as_str)
            .map(MatchSort::from_key)
            .unwrap_or_default(),
        offset: clamp_page_int(get("offset"), 0, 0, i64::MAX),
        limit: clamp_page_int(
            get("limit"),
            MATCH_PAGE_DEFAULT_LIMIT,
            1,
            MATCH_PAGE_MAX_LIMIT,
        ),
        before: non_empty(parse_match_key(get("before"))),
        since_revision: get("sinceRevision").and_then(Value::as_u64),
        base_revision: get("baseRevision").and_then(Value::as_u64),
        oldest_key: non_empty(parse_match_key(get("oldestKey"))),
    }
}

/// [`parse_csv_export_opts`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvExportOpts {
    /// `None` = 入参没带 `filter`，全量导出。
    pub filter: Option<MatchFilterQuery>,
    pub include_archived: bool,
    pub preserve_real_names: bool,
}

/// CSV 导出入参（TS `parseCsvExportOpts`）：主播模式默认脱敏，只有显式 true 才保留真名。
#[must_use]
pub fn parse_csv_export_opts(raw: Option<&Value>) -> CsvExportOpts {
    let get = |k: &str| obj(raw).and_then(|o| o.get(k));
    CsvExportOpts {
        filter: get("filter").map(|f| parse_match_filter(Some(f))),
        include_archived: get("includeArchived") == Some(&Value::Bool(true)),
        preserve_real_names: get("preserveRealNames") == Some(&Value::Bool(true)),
    }
}

/// 对局键（TS `parseMatchKey`）：`set-match-note` / `import-opp-from-match` / `export-match-replay` 共用。
#[must_use]
pub fn parse_match_key(raw: Option<&Value>) -> String {
    bounded_string(raw, MAX_IPC_MATCH_KEY).trim().to_string()
}

/// [`parse_replay_export_opts`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayExportOpts {
    /// 规整后的对局键；空串时命令体回 `notFound`。
    pub key: String,
    pub preserve_real_names: bool,
}

/// 回放导出入参 `{ key, preserveRealNames }`：不是对象时 key 为空，命令体按缺 key 拒。
#[must_use]
pub fn parse_replay_export_opts(raw: Option<&Value>) -> ReplayExportOpts {
    let get = |k: &str| obj(raw).and_then(|o| o.get(k));
    ReplayExportOpts {
        key: parse_match_key(get("key")),
        preserve_real_names: get("preserveRealNames") == Some(&Value::Bool(true)),
    }
}

/// [`parse_match_note_payload`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchNotePayload {
    pub key: String,
    pub note: String,
}

/// TS `parseMatchNotePayload`：缺 key 直接拒收。
#[must_use]
pub fn parse_match_note_payload(raw: Option<&Value>) -> Option<MatchNotePayload> {
    let o = obj(raw)?;
    let key = parse_match_key(o.get("key"));
    if key.is_empty() {
        return None;
    }
    Some(MatchNotePayload {
        key,
        note: bounded_string(o.get("note"), MAX_IPC_NOTE),
    })
}

/// [`parse_arena_mode_payload`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaModePayload {
    pub run_id: String,
    pub mode: ArenaMode,
}

/// TS `parseArenaModePayload`：`runId` 与 `mode` 缺一不可。
#[must_use]
pub fn parse_arena_mode_payload(raw: Option<&Value>) -> Option<ArenaModePayload> {
    let o = obj(raw)?;
    let run_id = bounded_string(o.get("runId"), MAX_IPC_ID);
    let mode = match o.get("mode").and_then(Value::as_str)? {
        "normal" => ArenaMode::Normal,
        "underground" => ArenaMode::Underground,
        _ => return None,
    };
    if run_id.is_empty() {
        return None;
    }
    Some(ArenaModePayload { run_id, mode })
}

/* ───────────────────────────── 卡牌 / 卡组 ───────────────────────────── */

/// 搜卡职业白名单（TS `CARD_SEARCH_CLASSES`）= 组卡器职业表 + `NEUTRAL`。职业表只有
/// [`deck_rules::BUILDER_CLASSES`] 一份（M-05，渲染层组卡器与这里共用；此前这里手抄了一份 12 项表）。
fn is_card_search_class(klass: &str) -> bool {
    klass == deck_rules::NEUTRAL_CLASS || deck_rules::is_builder_class(klass)
}

const CARD_SEARCH_RARITIES: [&str; 4] = ["COMMON", "RARE", "EPIC", "LEGENDARY"];
const CARD_SEARCH_TYPES: [&str; 4] = ["MINION", "SPELL", "WEAPON", "LOCATION"];

/// TS `CARD_SEARCH_COST`：`0`–`6` 或 `7+`。
fn is_card_cost(s: &str) -> bool {
    matches!(s, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7+")
}

/// TS `parseCardId`。
#[must_use]
pub fn parse_card_id(raw: Option<&Value>) -> String {
    bounded_string(raw, MAX_IPC_CARD_ID).trim().to_string()
}

/// Live query context is strict: malformed sides or entity IDs cannot default to Me.
#[must_use]
pub fn parse_card_query_context(
    raw: Option<&Value>,
) -> Option<hm_contract::types::CardQueryContext> {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let o = raw?.as_object()?;
    let side = match o.get("side")?.as_str()? {
        "me" => MatchSide::Me,
        "opp" => MatchSide::Opp,
        _ => return None,
    };
    let positive = |v: &Value| {
        v.as_i64()
            .filter(|n| (1..=9_007_199_254_740_991).contains(n))
    };
    let entity_id = match o.get("entityId") {
        None | Some(Value::Null) => None,
        Some(v) => Some(positive(v)?),
    };
    Some(CardQueryContext {
        side,
        entity_id,
        match_started_at: positive(o.get("matchStartedAt")?)?,
    })
}

/// 品质：1 金 / 2 钻 / 3 异画；其余视为普通（TS `parsePremium`）。
#[must_use]
pub fn parse_premium(raw: Option<&Value>) -> Option<i64> {
    raw.and_then(Value::as_i64).filter(|n| (1..=3).contains(n))
}

/// TS `parseDeckText`。
#[must_use]
pub fn parse_deck_text(raw: Option<&Value>) -> String {
    bounded_string(raw, MAX_IPC_DECK_TEXT)
}

/// TS `parseHeroClass`：接受裸串或 `{cardClass}` / `{klass}`；`NEUTRAL` 与未登记值回空串。
#[must_use]
pub fn parse_hero_class(raw: Option<&Value>) -> String {
    let src = match raw {
        Some(v) if v.is_object() => v.get("cardClass").or_else(|| v.get("klass")),
        other => other,
    };
    let klass = bounded_string(src, MAX_IPC_FILTER_STR).to_ascii_uppercase();
    // 空串与 NEUTRAL 都不是组卡器职业（deck_rules::is_builder_class 只认那 11 个英雄职业）
    if !deck_rules::is_builder_class(&klass) {
        return String::new();
    }
    klass
}

/// [`parse_deck_stats_query`] 的产物。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckStatsQuery {
    /// 空串时命令体回 `badData`。
    pub deck_code: String,
    /// `None` = 不按名称回退。
    pub deck_name: Option<String>,
}

/// TS `parseDeckStatsQuery`：裸串按 `deckCode`。
#[must_use]
pub fn parse_deck_stats_query(raw: Option<&Value>) -> DeckStatsQuery {
    let code = |v: Option<&Value>| bounded_string(v, MAX_IPC_DECK_TEXT).trim().to_string();
    if let Some(s) = raw.filter(|v| v.is_string()) {
        return DeckStatsQuery {
            deck_code: code(Some(s)),
            deck_name: None,
        };
    }
    let Some(o) = obj(raw) else {
        return DeckStatsQuery::default();
    };
    DeckStatsQuery {
        deck_code: code(o.get("deckCode")),
        deck_name: non_empty(
            bounded_string(o.get("deckName"), MAX_IPC_NAME)
                .trim()
                .to_string(),
        ),
    }
}

/// 批量查询按输入保序；不丢弃坏行，避免回包与调用方的卡组错位。
#[must_use]
pub fn parse_deck_stats_batch_query(
    raw: Option<&Value>,
) -> Option<Vec<hm_contract::ipc::DeckStatsBatchQuery>> {
    raw?.as_array()?
        .iter()
        .map(|row| {
            let row = row.as_object()?;
            let code = bounded_string(row.get("deckCode"), MAX_IPC_DECK_TEXT);
            let name = bounded_string(row.get("deckName"), MAX_IPC_NAME);
            let code = code.trim();
            let name = name.trim();
            (!code.is_empty()).then(|| hm_contract::ipc::DeckStatsBatchQuery {
                deck_code: code.to_string(),
                deck_name: (!name.is_empty()).then(|| name.to_string()),
            })
        })
        .collect()
}

/// [`parse_card_search`] 的产物；四个筛选项 `None` = 不限。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardSearchQuery {
    pub query: String,
    pub card_class: Option<String>,
    pub rarity: Option<String>,
    pub card_type: Option<String>,
    pub cost: Option<String>,
    /// 只认 `1` / `2`，其余为 `0`。
    pub format: i64,
    pub sideboard_owner: Option<i64>,
    /// 升序去重、条数封顶；出现时按它取卡、不按关键词搜。
    pub dbf_ids: Option<Vec<i64>>,
}

/// TS `parseCardSearch`：裸串按 `query`；六个字段全部归一化，从不拒收。
#[must_use]
pub fn parse_card_search(raw: Option<&Value>) -> CardSearchQuery {
    if let Some(s) = raw.filter(|v| v.is_string()) {
        return CardSearchQuery {
            query: bounded_string(Some(s), 80).trim().to_string(),
            ..CardSearchQuery::default()
        };
    }
    let Some(o) = obj(raw) else {
        return CardSearchQuery::default();
    };
    let upper = |k: &str, max: usize| bounded_string(o.get(k), max).to_ascii_uppercase();
    let card_class = upper("cardClass", MAX_IPC_FILTER_STR);
    let rarity = upper("rarity", 20);
    let ty = upper("type", 20);
    let cost = bounded_string(o.get("cost"), 8);
    let format = o
        .get("format")
        .and_then(Value::as_i64)
        .filter(|f| matches!(f, 1 | 2))
        .unwrap_or(0);
    CardSearchQuery {
        query: bounded_string(o.get("query"), 80).trim().to_string(),
        card_class: is_card_search_class(&card_class).then_some(card_class),
        rarity: CARD_SEARCH_RARITIES
            .contains(&rarity.as_str())
            .then_some(rarity),
        card_type: CARD_SEARCH_TYPES.contains(&ty.as_str()).then_some(ty),
        cost: is_card_cost(&cost).then_some(cost),
        format,
        sideboard_owner: positive_int(o.get("sideboardOwner")),
        // 已打开草稿随卡库版本批量重取事实，沿用搜索行契约；不是候选池查询。
        dbf_ids: o.get("dbfIds").and_then(Value::as_array).map(|ids| {
            let mut ids: Vec<i64> = ids.iter().filter_map(|v| positive_int(Some(v))).collect();
            ids.sort_unstable();
            ids.dedup();
            ids.truncate(deck_rules::ENCODE_MAX_KINDS * 2);
            ids
        }),
    }
}

fn positive_int(v: Option<&Value>) -> Option<i64> {
    let n = v?.as_f64()?;
    if !n.is_finite() || n.fract() != 0.0 || n <= 0.0 {
        return None;
    }
    Some(n as i64)
}

/// TS `parseEncodeDeck`：任何一处不合法就整条拒收（卡组码不容半份），合法时即编码器的入参。
///
/// 卡种 / 单种张数上限取 [`deck_rules::ENCODE_MAX_KINDS`] / [`deck_rules::ENCODE_MAX_COPIES`]：组卡器编码前的
/// 本地预检（`deck_rules::encode_problem`）用的是同一对常量（M-05 单源）。备牌区条目上限与卡种上限同值
/// （TS 两处都写 120），共用同一常量。
#[must_use]
pub fn parse_encode_deck(raw: Option<&Value>) -> Option<DeckDefinition> {
    let o = obj(raw)?;
    let format = o.get("format").and_then(Value::as_f64)?;
    if !format.is_finite() || format < 1.0 {
        return None;
    }
    let heroes_raw = o.get("heroes")?.as_array()?;
    if heroes_raw.is_empty() || heroes_raw.len() > 4 {
        return None;
    }
    let mut heroes = Vec::with_capacity(heroes_raw.len());
    for h in heroes_raw {
        heroes.push(positive_int(Some(h))?);
    }
    let cards_raw = o.get("cards")?.as_array()?;
    if cards_raw.len() > deck_rules::ENCODE_MAX_KINDS {
        return None;
    }
    let mut cards = Vec::with_capacity(cards_raw.len());
    for row in cards_raw {
        let pair = row.as_array().filter(|p| p.len() >= 2)?;
        let id = positive_int(pair.first())?;
        let count = positive_int(pair.get(1)).filter(|c| *c <= deck_rules::ENCODE_MAX_COPIES)?;
        cards.push((id, count));
    }
    let mut sideboards = Vec::new();
    if let Some(sb) = o.get("sideboards") {
        let list = sb
            .as_array()
            .filter(|l| l.len() <= deck_rules::ENCODE_MAX_KINDS)?;
        for row in list {
            let r = row.as_object()?;
            sideboards.push(SideboardCard {
                card: positive_int(r.get("card"))?,
                owner: positive_int(r.get("owner"))?,
                count: positive_int(r.get("count"))?,
            });
        }
    }
    Some(DeckDefinition {
        // 截断取整；不足 1 的上面已拒，截不出 0
        format: format as i64,
        heroes,
        cards,
        sideboards,
    })
}

fn parse_tags(raw: Option<&Value>) -> Vec<String> {
    let Some(list) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter(|v| v.is_string())
        .take(MAX_IPC_TAGS)
        .map(|v| bounded_string(Some(v), MAX_IPC_TAG_LEN))
        .collect()
}

/// [`parse_deck_lib_save`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckLibSavePayload {
    /// 已 trim；空串时命令体补默认名。
    pub name: String,
    /// 非空、不 trim：命令体再从中抽卡组码。
    pub code: String,
    pub tags: Vec<String>,
    pub notes: String,
}

/// TS `parseDeckLibSave`：没有 `code` 就拒收。
#[must_use]
pub fn parse_deck_lib_save(raw: Option<&Value>) -> Option<DeckLibSavePayload> {
    let o = obj(raw)?;
    let code = bounded_string(o.get("code"), MAX_IPC_DECK_TEXT);
    if code.is_empty() {
        return None;
    }
    Some(DeckLibSavePayload {
        name: bounded_string(o.get("name"), MAX_IPC_NAME)
            .trim()
            .to_string(),
        code,
        tags: parse_tags(o.get("tags")),
        notes: bounded_string(o.get("notes"), MAX_IPC_NOTE),
    })
}

/// [`parse_deck_lib_update`] 的产物：可改的五个字段 `None` = 不改。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckLibUpdatePayload {
    pub id: String,
    pub name: Option<String>,
    pub code: Option<String>,
    pub klass: Option<String>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
}

/// TS `parseDeckLibUpdate`：patch 里只认登记过的五个字段，且**只在出现且类型对时**取用
/// （缺省 ≠ 空串：缺省是「不改」，空串是「改成空」）。
#[must_use]
pub fn parse_deck_lib_update(raw: Option<&Value>) -> Option<DeckLibUpdatePayload> {
    let o = obj(raw)?;
    let id = bounded_string(o.get("id"), MAX_IPC_ID);
    if id.is_empty() {
        return None;
    }
    let patch = o.get("patch").and_then(Value::as_object);
    let field = |key: &str| patch?.get(key);
    let text = |key: &str, max: usize| {
        field(key)
            .filter(|v| v.is_string())
            .map(|v| bounded_string(Some(v), max))
    };
    Some(DeckLibUpdatePayload {
        id,
        name: text("name", MAX_IPC_NAME),
        code: text("code", MAX_IPC_DECK_TEXT),
        klass: text("klass", MAX_IPC_FILTER_STR),
        tags: field("tags")
            .filter(|v| v.is_array())
            .map(|v| parse_tags(Some(v))),
        notes: text("notes", MAX_IPC_NOTE),
    })
}

/* ───────────────────────────── 分享图 / 皮肤 ───────────────────────────── */

/// TS `parseShareImageDataUrl`：必须是 PNG dataURL 且不超上限。
#[must_use]
pub fn parse_share_image_data_url(raw: Option<&Value>) -> Option<String> {
    let s = bounded_string(raw, MAX_SHARE_IMAGE_CHARS + 1);
    if !s.starts_with(SHARE_PNG_PREFIX) || s.chars().count() > MAX_SHARE_IMAGE_CHARS {
        return None;
    }
    Some(s)
}

/// TS `shareImageSizeOk`。
#[must_use]
pub fn share_image_size_ok(width: f64, height: f64) -> bool {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return false;
    }
    width <= MAX_SHARE_IMAGE_SIDE
        && height <= MAX_SHARE_IMAGE_SIDE
        && width * height <= MAX_SHARE_IMAGE_PIXELS
}

/// ISO 日期前 10 位；非法则无日期后缀（TS `sharePngDefaultName`）。
#[must_use]
pub fn share_png_default_name(iso: &str) -> String {
    let day: String = iso.chars().take(10).collect();
    let b = day.as_bytes();
    let ok = b.len() == 10
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..].iter().all(u8::is_ascii_digit);
    if ok {
        format!("hearthmate-share-{day}.png")
    } else {
        "hearthmate-share.png".to_string()
    }
}

/// TS `MATCHES_CSV_DEFAULT_NAME`。
pub const MATCHES_CSV_DEFAULT_NAME: &str = "hearthmate-matches.csv";

/// [`parse_skin_export_payload`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinExportPayload {
    /// 默认文件名（可为空）。
    pub name: String,
    pub json: String,
}

/// 皮肤导出（TS `parseSkinExportPayload`）：JSON 必须可解析且顶层是对象，不超过 [`MAX_SKIN_JSON_BYTES`]。
#[must_use]
pub fn parse_skin_export_payload(raw: Option<&Value>) -> Option<SkinExportPayload> {
    let o = obj(raw)?;
    let name = bounded_string(o.get("name"), 48);
    let text = o.get("json")?.as_str()?;
    if text.is_empty() || text.len() > MAX_SKIN_JSON_BYTES {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    if !parsed.is_object() {
        return None;
    }
    Some(SkinExportPayload {
        name,
        json: text.to_string(),
    })
}

fn user_skin_id(value: Option<&Value>) -> Option<&str> {
    let id = value?.as_str()?;
    let mut chars = id.chars();
    let first = chars.next()?;
    (id.len() <= 48
        && first.is_ascii_lowercase()
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
    .then_some(id)
}

#[must_use]
pub fn parse_user_skin_id(raw: Option<&Value>) -> Option<String> {
    user_skin_id(raw).map(str::to_string)
}

/// [`parse_user_skin_save_payload`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSkinSavePayload {
    /// 覆盖已有槽位时的 id；`None` = 新建。
    pub id: Option<String>,
    pub name: String,
    pub json: String,
    /// 空串 = 不带底图。
    pub image: String,
}

#[must_use]
pub fn parse_user_skin_save_payload(raw: Option<&Value>) -> Option<UserSkinSavePayload> {
    let o = obj(raw)?;
    let name = o.get("name")?.as_str()?.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return None;
    }
    let json = parse_skin_export_payload(raw)?.json;
    let id = match o.get("id") {
        None => None,
        Some(v) => Some(user_skin_id(Some(v))?.to_string()),
    };
    let image = match o.get("image") {
        None | Some(Value::Null) => "",
        Some(v) => v.as_str().filter(|s| user_skin_image_ok(s))?,
    };
    Some(UserSkinSavePayload {
        id,
        name: name.to_string(),
        json,
        image: image.to_string(),
    })
}

/// `skin-preset-save` 的 `image`（E1-08）：空串、内置 `asset:` 底图，或本机绝对路径形状的
/// `file://`（[`decode_file_url`] 的形状关：拒 UNC / 设备路径 / `..`）。
/// 其余（别的协议、裸路径）在边界就拒。来源目录与体积的约束在 hm-app 的 `skin_presets::save` 里。
fn user_skin_image_ok(image: &str) -> bool {
    image.is_empty()
        || (image.len() <= 4096
            && (image.starts_with("asset:") || decode_file_url(image).is_some()))
}

/// [`parse_user_skin_rename_payload`] 的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSkinRenamePayload {
    pub id: String,
    pub name: String,
}

#[must_use]
pub fn parse_user_skin_rename_payload(raw: Option<&Value>) -> Option<UserSkinRenamePayload> {
    let o = obj(raw)?;
    let id = user_skin_id(o.get("id"))?;
    let name = o.get("name")?.as_str()?.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return None;
    }
    Some(UserSkinRenamePayload {
        id: id.to_string(),
        name: name.to_string(),
    })
}

/* ───────────────────────────── 悬浮层桥 ───────────────────────────── */

/// 主窗可跳转的页签（与 `index.html` 的 `section#tab-*` 同集合）。
const MAIN_TABS: [&str; 6] = ["status", "deck", "decklib", "matches", "arena", "settings"];

/// 锚点 id 形态：`/^[A-Za-z][\w-]{0,63}$/`。
fn is_anchor_id(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 || !b[0].is_ascii_alphabetic() {
        return false;
    }
    b[1..]
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}

/// 悬浮层「更多设置…」深链（TS `parseFocusMainTarget`）：只收页签 + id，不收选择器。
#[must_use]
pub fn parse_focus_main_target(raw: Option<&Value>) -> Option<Value> {
    let tab = raw?
        .get("tab")?
        .as_str()
        .filter(|t| MAIN_TABS.contains(t))?;
    let anchor = raw
        .and_then(|v| v.get("anchor"))
        .and_then(Value::as_str)
        .filter(|a| is_anchor_id(a));
    Some(match anchor {
        Some(a) => json!({ "tab": tab, "anchor": a }),
        None => json!({ "tab": tab }),
    })
}

const OVERLAY_NOTICE_KINDS: [&str; 4] = ["ok", "warn", "err", "info"];

/// i18n 键形态：`/^[a-z][\w.]{0,63}$/i`。
fn is_i18n_key(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 || !b[0].is_ascii_alphabetic() {
        return false;
    }
    b[1..]
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
}

/// 悬浮层给主窗的次要提示（TS `parseOverlayNotice`）：只传状态与 i18n 键，不传自由文本。
#[must_use]
pub fn parse_overlay_notice(raw: Option<&Value>) -> Option<Value> {
    let kind = raw?
        .get("kind")?
        .as_str()
        .filter(|k| OVERLAY_NOTICE_KINDS.contains(k))?;
    let key = raw?.get("key")?.as_str().filter(|k| is_i18n_key(k))?;
    Some(json!({ "kind": kind, "key": key }))
}

#[cfg(test)]
mod tests {
    use super::{
        bounded_string, parse_arena_mode_payload, parse_backup_include_replays, parse_card_id,
        parse_card_query_context, parse_card_search, parse_csv_export_opts, parse_deck_lib_save,
        parse_deck_lib_update, parse_deck_stats_query, parse_deck_text, parse_encode_deck,
        parse_focus_main_target, parse_hero_class, parse_include_archived, parse_match_filter,
        parse_match_key, parse_match_note_payload, parse_match_page_query, parse_overlay_ignore,
        parse_overlay_notice, parse_overlay_rects, parse_premium, parse_replay_export_opts,
        parse_share_image_data_url, parse_skin_export_payload, share_image_size_ok,
        share_png_default_name, MatchFilterQuery, ReplayExportOpts, MAX_OVERLAY_RECTS,
        SHARE_PNG_PREFIX,
    };
    use serde_json::json;

    /// E1-08：`skin-preset-save` 的 `image` 只收空串、内置 `asset:`、本机绝对路径形状的 `file://`；
    /// UNC（`file:////host/…`、`file://host/…`）与别的协议在边界就拒掉（旧实现只要是字符串就收）。
    #[test]
    fn user_skin_save_image_accepts_only_local_file_urls() {
        use super::parse_user_skin_save_payload as parse;
        let with = |image: serde_json::Value| {
            parse(Some(&json!({"name": "A", "json": "{}", "image": image})))
        };
        for ok in [
            json!(""),
            json!("asset:wood.png"),
            json!("file:///C:/Users/u/AppData/Roaming/HearthMate/skins/current/bg-1.png"),
        ] {
            assert!(with(ok.clone()).is_some(), "{ok}");
        }
        #[cfg(not(windows))]
        assert!(with(json!(
            "file:///home/u/.config/HearthMate/skins/current/bg-1.png"
        ))
        .is_some());
        assert_eq!(
            with(json!("asset:wood.png")).expect("ok").image,
            "asset:wood.png"
        );
        for bad in [
            json!("file:////attacker/share/x.png"),
            json!("file://attacker/share/x.png"),
            // 少一个斜杠：盘符落在主机位
            json!("file://C:/Users/u/AppData/Roaming/HearthMate/skins/current/bg-1.png"),
            json!("file:///%2F%2Fattacker/share/x.png"),
            json!("file:///%5C%5Cattacker/share/x.png"),
            json!("file:///C:/x/../../Windows/x.png"),
            json!("http://example.com/x.png"),
            json!("C:/Users/x.png"),
            json!(5),
        ] {
            assert!(with(bad.clone()).is_none(), "{bad}");
        }
        // 缺省仍按空串（不带 image 的旧调用）
        assert_eq!(
            parse(Some(&json!({"name": "A", "json": "{}"})))
                .expect("ok")
                .image,
            ""
        );
    }

    #[test]
    fn bounded_string_truncates_and_defaults() {
        assert_eq!(bounded_string(Some(&json!("abcdef")), 3), "abc");
        assert_eq!(bounded_string(Some(&json!(5)), 3), "");
        assert_eq!(bounded_string(None, 3), "");
        // 多字节不被切碎
        assert_eq!(bounded_string(Some(&json!("中文测试")), 2), "中文");
    }

    #[test]
    fn strict_true_only_flags() {
        assert!(parse_overlay_ignore(Some(&json!(true))));
        assert!(!parse_overlay_ignore(Some(&json!("false"))));
        assert!(!parse_overlay_ignore(Some(&json!(1))));
        assert!(!parse_overlay_ignore(None));
        assert!(parse_include_archived(Some(
            &json!({"includeArchived": true})
        )));
        assert!(!parse_include_archived(Some(
            &json!({"includeArchived": "true"})
        )));
        assert!(!parse_include_archived(Some(&json!([]))));
    }

    /// 审阅 A03 跟进：`includeReplays` 缺省带回放，只有严格 `false` 不带。
    #[test]
    fn backup_include_replays_defaults_to_true() {
        assert!(parse_backup_include_replays(None));
        assert!(parse_backup_include_replays(Some(&json!(true))));
        assert!(parse_backup_include_replays(Some(&json!(null))));
        assert!(parse_backup_include_replays(Some(&json!("false"))));
        assert!(parse_backup_include_replays(Some(&json!(0))));
        assert!(!parse_backup_include_replays(Some(&json!(false))));
    }

    #[test]
    fn overlay_rects_drop_bad_entries_and_cap_count() {
        let rects = parse_overlay_rects(Some(&json!([
            {"x": 1, "y": 2, "w": 3, "h": 4},
            {"x": 1, "y": 2, "w": 0, "h": 4},
            {"x": 1, "y": 2, "w": 3},
            "nope"
        ])));
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].w, 3.0);
        let many: Vec<_> = (0..200)
            .map(|i| json!({"x": i, "y": 0, "w": 1, "h": 1}))
            .collect();
        assert_eq!(
            parse_overlay_rects(Some(&json!(many))).len(),
            MAX_OVERLAY_RECTS
        );
        assert!(parse_overlay_rects(None).is_empty());
        assert!(parse_overlay_rects(Some(&json!({}))).is_empty());
    }

    #[test]
    fn match_filter_normalizes_never_rejects() {
        let f = parse_match_filter(Some(&json!({
            "result": "WON", "month": "2026-09", "oppName": "  Bob  ",
            "coinPlay": "coin", "duration": "bogus", "gameType": "x".repeat(200), "rankTier": "diamond"
        })));
        assert_eq!(f.result.as_deref(), Some("WON"));
        assert_eq!(f.month.as_deref(), Some("2026-09"));
        assert_eq!(f.opp_name.as_deref(), Some("Bob"));
        assert_eq!(f.coin_play.as_deref(), Some("coin"));
        assert_eq!(f.duration, None);
        assert_eq!(f.rank_tier.as_deref(), Some("diamond"));
        assert_eq!(
            parse_match_filter(Some(&json!({"rankTier": "bogus"}))).rank_tier,
            None
        );
        assert_eq!(f.game_type.expect("字符串").len(), 100);
        // 非对象 → 全空
        assert_eq!(parse_match_filter(None), MatchFilterQuery::default());
        assert_eq!(
            parse_match_filter(Some(&json!([]))),
            MatchFilterQuery::default()
        );
        // 非法月份丢弃
        assert_eq!(
            parse_match_filter(Some(&json!({"month": "2026-9"}))).month,
            None
        );
    }

    #[test]
    fn page_query_clamps_offset_and_limit() {
        let q = parse_match_page_query(Some(&json!({"offset": -5, "limit": 99999})));
        assert_eq!(q.offset, 0);
        assert_eq!(q.limit, 1000);
        let d = parse_match_page_query(None);
        assert_eq!(d.offset, 0);
        assert_eq!(d.limit, 500);
        assert_eq!(d.before, None);
        // 非有限数回落缺省
        assert_eq!(
            parse_match_page_query(Some(&json!({"limit": "x"}))).limit,
            500
        );
        assert_eq!(
            parse_match_page_query(Some(&json!({"offset": 12.7}))).offset,
            12
        );
    }

    /// 分页游标与排序：`before` / `oldestKey` 按对局键规整、空即不带；修订号只认非负整数；未知排序回落最新。
    #[test]
    fn page_query_carries_cursor_sort_and_revisions() {
        use hm_contract::match_sort::MatchSort;
        let parse = |raw: serde_json::Value| {
            let q = parse_match_page_query(Some(&raw));
            (
                q.sort,
                q.before,
                q.oldest_key,
                q.since_revision,
                q.base_revision,
            )
        };
        assert_eq!(
            parse(json!({})),
            (MatchSort::Newest, None, None, None, None)
        );
        assert_eq!(
            parse(json!({
                "sort": "oldest", "before": " source:a ", "oldestKey": " source:b ",
                "sinceRevision": 7, "baseRevision": 9
            })),
            (
                MatchSort::Oldest,
                Some("source:a".to_owned()),
                Some("source:b".to_owned()),
                Some(7),
                Some(9)
            )
        );
        assert_eq!(
            parse(json!({
                "sort": "bogus", "before": 5, "oldestKey": "  ",
                "sinceRevision": -1, "baseRevision": 1.5
            })),
            (MatchSort::Newest, None, None, None, None)
        );
        assert_eq!(
            parse(json!({ "sort": "fewestTurns" })).0,
            MatchSort::FewestTurns
        );
        assert_eq!(
            parse_match_page_query(Some(&json!({ "limit": 0, "result": "WON" })))
                .filter
                .result
                .as_deref(),
            Some("WON")
        );
        assert_eq!(
            parse_match_page_query(Some(&json!({ "limit": 0 }))).limit,
            1
        );
    }

    /// CSV 导出：`filter` 出现即按筛选归一（`null` 也算出现，得全空筛选）；两个开关只认严格 `true`。
    #[test]
    fn csv_opts_normalize_filter_and_flags() {
        let parse = |raw: serde_json::Value| {
            let o = parse_csv_export_opts(Some(&raw));
            (
                o.filter.map(|f| f.result.unwrap_or_default()),
                o.include_archived,
                o.preserve_real_names,
            )
        };
        assert_eq!(
            parse(json!({ "filter": { "result": "WON" }, "includeArchived": true })),
            (Some("WON".to_owned()), true, false)
        );
        assert_eq!(
            parse(json!({ "filter": null })),
            (Some(String::new()), false, false)
        );
        assert_eq!(
            parse(json!({ "includeArchived": "true", "preserveRealNames": 1 })),
            (None, false, false)
        );
        assert_eq!(parse(json!("x")), (None, false, false));
    }

    #[test]
    fn csv_opts_omit_filter_when_absent() {
        let a = parse_csv_export_opts(None);
        assert!(a.filter.is_none(), "省略 filter = 全量导出");
        assert!(!a.include_archived);
        assert!(!a.preserve_real_names);
        let b = parse_csv_export_opts(Some(
            &json!({"filter": {}, "includeArchived": true, "preserveRealNames": true}),
        ));
        assert!(b.filter.is_some());
        assert!(b.include_archived);
        assert!(b.preserve_real_names);
    }

    /// 回放导出入参只认 `{ key, preserveRealNames }`：标量入参得空 key，命令体按缺 key 拒。
    #[test]
    fn replay_export_opts_take_only_the_object_form() {
        let opts = |key: &str, preserve_real_names| ReplayExportOpts {
            key: key.to_owned(),
            preserve_real_names,
        };
        assert_eq!(
            parse_replay_export_opts(Some(&json!({"key": " k ", "preserveRealNames": true}))),
            opts("k", true)
        );
        for raw in [Some(json!(" k ")), None] {
            assert_eq!(
                parse_replay_export_opts(raw.as_ref()),
                opts("", false),
                "{raw:?}"
            );
        }
        assert_eq!(
            parse_replay_export_opts(Some(&json!({"key": 5, "preserveRealNames": "true"}))),
            opts("", false)
        );
    }

    /// 备注正文按字符截到上限、非字符串当空串；只有对局键缺失（或全空白）才整条拒收。
    #[test]
    fn match_note_payload_bounds_note() {
        let parse = |raw: serde_json::Value| {
            parse_match_note_payload(Some(&raw)).map(|p| (p.key, p.note.chars().count()))
        };
        assert_eq!(parse(json!({ "key": "k" })), Some(("k".to_owned(), 0)));
        assert_eq!(
            parse(json!({ "key": "k", "note": 5 })),
            Some(("k".to_owned(), 0))
        );
        assert_eq!(
            parse(json!({ "key": "k", "note": "字".repeat(super::MAX_IPC_NOTE + 1) })),
            Some(("k".to_owned(), super::MAX_IPC_NOTE))
        );
        assert_eq!(parse(json!({ "key": "  ", "note": "x" })), None);
        assert_eq!(parse(json!(["k"])), None);
    }

    /// 竞技场模式两档都映射到契约枚举；`runId` 按字符截到上限、不 trim。
    #[test]
    fn arena_mode_payload_maps_both_modes() {
        use hm_contract::types::ArenaMode;
        let parse = |raw: serde_json::Value| {
            parse_arena_mode_payload(Some(&raw)).map(|p| (p.run_id, p.mode))
        };
        assert_eq!(
            parse(json!({ "runId": "r", "mode": "normal" })),
            Some(("r".to_owned(), ArenaMode::Normal))
        );
        assert_eq!(
            parse(json!({ "runId": " r ", "mode": "underground" })),
            Some((" r ".to_owned(), ArenaMode::Underground))
        );
        assert_eq!(
            parse(json!({ "runId": "x".repeat(200), "mode": "normal" })).map(|p| p.0.len()),
            Some(super::MAX_IPC_ID)
        );
        assert_eq!(parse(json!({ "runId": 7, "mode": "normal" })), None);
        assert_eq!(parse(json!({ "runId": "r", "mode": "Normal" })), None);
    }

    #[test]
    fn match_note_and_arena_mode_reject_missing_fields() {
        assert!(parse_match_note_payload(Some(&json!({"note": "x"}))).is_none());
        let n = parse_match_note_payload(Some(&json!({"key": " k ", "note": "hi"}))).expect("合法");
        assert_eq!(n.key, "k");
        assert_eq!(n.note, "hi");
        assert!(parse_arena_mode_payload(Some(&json!({"runId": "r"}))).is_none());
        assert!(parse_arena_mode_payload(Some(&json!({"mode": "normal"}))).is_none());
        assert!(parse_arena_mode_payload(Some(&json!({"runId": "r", "mode": "x"}))).is_none());
        assert_eq!(
            parse_arena_mode_payload(Some(&json!({"runId": "r", "mode": "underground"})))
                .expect("合法")
                .mode,
            hm_contract::types::ArenaMode::Underground
        );
        assert_eq!(parse_match_key(Some(&json!("  a  "))), "a");
    }

    #[test]
    fn card_ids_and_premium() {
        assert_eq!(parse_card_id(Some(&json!("  EX1_001  "))), "EX1_001");
        assert_eq!(parse_card_id(Some(&json!(7))), "");
        assert_eq!(parse_premium(Some(&json!(2))), Some(2));
        assert_eq!(parse_premium(Some(&json!(4))), None);
        assert_eq!(parse_premium(Some(&json!("1"))), None);
        assert_eq!(parse_deck_text(Some(&json!("AAECAQ=="))), "AAECAQ==");
    }

    /// APP-4：对局查询上下文按契约严格解析。阵营只认 `MatchSide` 序列化出的小写 `me` / `opp`；实体与开局时刻
    /// 只认 1..=2^53−1 的整数。任一字段不合格整条作废——不回落成我方，也不丢掉实体变成更宽的查询。
    #[test]
    fn card_query_context_is_strict() {
        use hm_contract::types::{CardQueryContext, MatchSide};
        const MAX_SAFE: i64 = 9_007_199_254_740_991;
        let parse = |v: &serde_json::Value| parse_card_query_context(Some(v));
        let want = |side, entity_id, match_started_at| {
            Some(CardQueryContext {
                side,
                entity_id,
                match_started_at,
            })
        };
        for side in [MatchSide::Me, MatchSide::Opp] {
            let sent = want(side, Some(42), 1_700_000_000_000);
            let wire = serde_json::to_value(&sent).expect("序列化");
            assert_eq!(parse(&wire), sent, "渲染层按契约发出的形状原样可读");
        }

        for side in [
            json!("Me"),
            json!("ME"),
            json!("OPP"),
            json!(" me"),
            json!(""),
            json!(1),
            json!(true),
            json!(null),
            json!(["me"]),
        ] {
            let raw = json!({ "side": side, "matchStartedAt": 5 });
            assert_eq!(parse(&raw), None, "{raw}");
        }
        assert_eq!(parse(&json!({ "matchStartedAt": 5 })), None, "缺阵营");

        assert_eq!(
            parse(&json!({ "side": "opp", "matchStartedAt": 5 })),
            want(MatchSide::Opp, None, 5),
            "缺实体 = 不限实体"
        );
        assert_eq!(
            parse(&json!({ "side": "opp", "entityId": null, "matchStartedAt": 5 })),
            want(MatchSide::Opp, None, 5)
        );
        for entity in [1, MAX_SAFE] {
            let raw = json!({ "side": "me", "entityId": entity, "matchStartedAt": 5 });
            assert_eq!(parse(&raw), want(MatchSide::Me, Some(entity), 5), "{raw}");
        }
        for entity in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!(2.0),
            json!("7"),
            json!(MAX_SAFE + 1),
            json!(u64::MAX),
            json!(true),
            json!({}),
        ] {
            let raw = json!({ "side": "me", "entityId": entity, "matchStartedAt": 5 });
            assert_eq!(parse(&raw), None, "{raw}");
        }

        assert_eq!(
            parse(&json!({ "side": "me", "matchStartedAt": MAX_SAFE })),
            want(MatchSide::Me, None, MAX_SAFE)
        );
        for started in [
            json!(null),
            json!(0),
            json!(-5),
            json!(1.5),
            json!("5"),
            json!(MAX_SAFE + 1),
        ] {
            let raw = json!({ "side": "me", "matchStartedAt": started });
            assert_eq!(parse(&raw), None, "{raw}");
        }
        assert_eq!(
            parse(&json!({ "side": "me", "entityId": 3 })),
            None,
            "缺 matchStartedAt"
        );

        for raw in [
            json!(null),
            json!("me"),
            json!(5),
            json!([{ "side": "me", "matchStartedAt": 5 }]),
        ] {
            assert_eq!(parse(&raw), None, "非对象：{raw}");
        }
        assert_eq!(parse_card_query_context(None), None);
    }

    #[test]
    fn hero_class_whitelist_excludes_neutral() {
        assert_eq!(parse_hero_class(Some(&json!("mage"))), "MAGE");
        assert_eq!(
            parse_hero_class(Some(&json!({"cardClass": "rogue"}))),
            "ROGUE"
        );
        assert_eq!(parse_hero_class(Some(&json!({"klass": "druid"}))), "DRUID");
        assert_eq!(parse_hero_class(Some(&json!("NEUTRAL"))), "");
        assert_eq!(parse_hero_class(Some(&json!("SHAMAN_INJECT"))), "");
        assert_eq!(parse_hero_class(None), "");
    }

    #[test]
    fn card_search_accepts_bare_string_and_filters() {
        let s = parse_card_search(Some(&json!("  火球  ")));
        assert_eq!(s.query, "火球");
        assert_eq!(s.format, 0);
        let o = parse_card_search(Some(&json!({
            "query": "a", "cardClass": "mage", "rarity": "epic",
            "type": "spell", "cost": "7+", "format": 2
        })));
        assert_eq!(o.card_class.as_deref(), Some("MAGE"));
        assert_eq!(o.rarity.as_deref(), Some("EPIC"));
        assert_eq!(o.card_type.as_deref(), Some("SPELL"));
        assert_eq!(o.cost.as_deref(), Some("7+"));
        assert_eq!(o.format, 2);
        let bad = parse_card_search(Some(&json!({"cost": "8", "format": 5, "rarity": "FREE"})));
        assert_eq!(bad.cost, None);
        assert_eq!(bad.format, 0);
        assert_eq!(bad.rarity, None);
        let ids = parse_card_search(Some(
            &json!({"dbfIds":[2,1,2,0,"3",1.5],"sideboardOwner":90749}),
        ));
        assert_eq!(ids.dbf_ids, Some(vec![1, 2]));
        assert_eq!(ids.sideboard_owner, Some(90749));
    }

    /// 搜卡：关键词按字符截到 80；备牌主人只认正整数；`dbfIds` 只在是数组时出现、条数封顶；格式只认整数 1 / 2。
    #[test]
    fn card_search_bounds_and_drops_bad_values() {
        let parse = |raw: serde_json::Value| {
            let q = parse_card_search(Some(&raw));
            (
                q.query.chars().count(),
                q.format,
                q.sideboard_owner,
                q.dbf_ids.as_ref().map(Vec::len),
            )
        };
        assert_eq!(parse(json!({})), (0, 0, None, None));
        assert_eq!(
            parse(json!({ "query": "火".repeat(100), "format": 1 })),
            (80, 1, None, None)
        );
        for owner in [json!(0), json!(-3), json!(1.5), json!("5"), json!(null)] {
            assert_eq!(
                parse(json!({ "sideboardOwner": owner.clone() })).2,
                None,
                "{owner}"
            );
        }
        assert_eq!(parse(json!({ "sideboardOwner": 2.0 })).2, Some(2));
        assert_eq!(parse(json!({ "format": 2.0 })).1, 0);
        assert_eq!(parse(json!({ "dbfIds": "1,2" })).3, None);
        let many: Vec<i64> = (1..=500).collect();
        assert_eq!(
            parse(json!({ "dbfIds": many })).3,
            Some(hm_contract::deck_rules::ENCODE_MAX_KINDS * 2)
        );
        let q = |raw: serde_json::Value| parse_card_search(Some(&raw));
        assert_eq!(
            q(json!({ "type": "location" })).card_type.as_deref(),
            Some("LOCATION")
        );
        assert_eq!(q(json!({ "type": "hero" })).card_type, None);
        assert_eq!(q(json!({ "rarity": 3 })).rarity, None);
        assert_eq!(q(json!({ "cost": "0" })).cost.as_deref(), Some("0"));
        assert_eq!(q(json!({ "cardClass": "" })).card_class, None);
    }

    #[test]
    fn deck_stats_query_accepts_bare_code() {
        assert_eq!(
            parse_deck_stats_query(Some(&json!(" AAECAQ== "))).deck_code,
            "AAECAQ=="
        );
        let q = parse_deck_stats_query(Some(&json!({"deckCode": " c ", "deckName": " n "})));
        assert_eq!(q.deck_code, "c");
        assert_eq!(q.deck_name.as_deref(), Some("n"));
        assert_eq!(parse_deck_stats_query(None).deck_code, "");
        let batch = super::parse_deck_stats_batch_query(Some(&json!([
            {"deckCode": " a ", "deckName": " n "}, {"deckCode": "b"}
        ])))
        .expect("批量查询");
        assert_eq!(batch[0].deck_code, "a");
        assert_eq!(batch[0].deck_name.as_deref(), Some("n"));
        assert_eq!(batch[1].deck_code, "b");
        assert_eq!(batch[1].deck_name, None);
        assert_eq!(
            super::parse_deck_stats_batch_query(Some(&json!([]))),
            Some(vec![])
        );
        assert!(
            super::parse_deck_stats_batch_query(Some(&json!([
                {"deckCode": "a"}, {"deckCode": " "}
            ])))
            .is_none(),
            "不能丢弃坏行导致索引错位"
        );
    }

    /// 单条卡组战绩查询只归一不拒收：码与名 trim，名字按字符截到上限，空名 = 不按名回退。
    #[test]
    fn deck_stats_query_trims_and_bounds() {
        let parse = |raw: serde_json::Value| {
            let q = parse_deck_stats_query(Some(&raw));
            (q.deck_code, q.deck_name)
        };
        assert_eq!(parse(json!(" c ")), ("c".to_owned(), None));
        assert_eq!(
            parse(json!({"deckCode": " c ", "deckName": " n "})),
            ("c".to_owned(), Some("n".to_owned()))
        );
        assert_eq!(
            parse(json!({"deckCode": 5, "deckName": "  "})),
            (String::new(), None)
        );
        assert_eq!(parse(json!(7)), (String::new(), None));
        assert_eq!(
            parse(json!({"deckCode": "c", "deckName": "名".repeat(super::MAX_IPC_NAME + 1)}))
                .1
                .map(|n| n.chars().count()),
            Some(super::MAX_IPC_NAME)
        );
    }

    #[test]
    fn encode_deck_rejects_any_bad_entry() {
        use hm_core::deckstring::{DeckDefinition, SideboardCard};
        let def = |format, sideboards| DeckDefinition {
            format,
            heroes: vec![7],
            cards: vec![(1, 2), (3, 1)],
            sideboards,
        };
        assert_eq!(
            parse_encode_deck(Some(&json!({
                "format": 2, "heroes": [7], "cards": [[1, 2], [3, 1]],
                "sideboards": [{"card": 5, "owner": 3, "count": 1}]
            }))),
            Some(def(
                2,
                vec![SideboardCard {
                    card: 5,
                    owner: 3,
                    count: 1
                }]
            ))
        );
        // format 截断取整；整值浮点照收；牌行多出的元素不看
        assert_eq!(
            parse_encode_deck(Some(&json!({
                "format": 1.9, "heroes": [7.0], "cards": [[1, 2, 9], [3.0, 1]]
            }))),
            Some(def(1, Vec::new()))
        );
        // 逐条非法输入
        assert!(parse_encode_deck(Some(&json!({"heroes": [7], "cards": []}))).is_none());
        assert!(
            parse_encode_deck(Some(&json!({"format": 0, "heroes": [7], "cards": []}))).is_none()
        );
        // 截断后是 0 的也是载荷不对（回 `badData`），不留给编码器去拒
        assert!(
            parse_encode_deck(Some(&json!({"format": 0.5, "heroes": [7], "cards": []}))).is_none()
        );
        assert!(
            parse_encode_deck(Some(&json!({"format": 2, "heroes": [], "cards": []}))).is_none()
        );
        assert!(parse_encode_deck(Some(
            &json!({"format": 2, "heroes": [1,2,3,4,5], "cards": []})
        ))
        .is_none());
        assert!(
            parse_encode_deck(Some(&json!({"format": 2, "heroes": [0], "cards": []}))).is_none()
        );
        assert!(
            parse_encode_deck(Some(&json!({"format": 2, "heroes": [1], "cards": [[1]]}))).is_none()
        );
        assert!(parse_encode_deck(Some(
            &json!({"format": 2, "heroes": [1], "cards": [[1, 41]]})
        ))
        .is_none());
        assert!(parse_encode_deck(Some(
            &json!({"format": 2, "heroes": [1], "cards": [[1.5, 1]]})
        ))
        .is_none());
        assert!(parse_encode_deck(Some(&json!({
            "format": 2, "heroes": [1], "cards": [], "sideboards": [{"card": 1, "owner": 0, "count": 1}]
        })))
        .is_none());
        // 好条目里混一条坏的：整条拒收，不滤掉坏条目照编
        for bad in [
            json!({"format": 2, "heroes": [1, 0], "cards": []}),
            json!({"format": 2, "heroes": [1], "cards": [[1, 2], [3]]}),
            json!({"format": 2, "heroes": [1], "cards": [[1, 2], "x"]}),
            json!({"format": 2, "heroes": [1], "cards": [], "sideboards": null}),
            json!({"format": 2, "heroes": [1], "cards": [], "sideboards": [
                {"card": 1, "owner": 2, "count": 1}, {"card": 1, "owner": 2}
            ]}),
            json!({"format": 2, "heroes": [1], "cards": [], "sideboards": [
                {"card": 1, "owner": 2, "count": 1}, 5
            ]}),
        ] {
            assert_eq!(parse_encode_deck(Some(&bad)), None, "{bad}");
        }
        // sideboards 省略时为空（与 TS 同）
        assert_eq!(
            parse_encode_deck(Some(&json!({"format": 1, "heroes": [1], "cards": []})))
                .expect("合法")
                .sideboards,
            Vec::new()
        );
    }

    /// M-05：职业白名单与卡组码上限只有 `deck_rules` 一份——组卡器下拉的 11 个职业在搜卡与英雄查询里都认，
    /// `NEUTRAL` 只在搜卡里认；卡种 120 / 单种 40 的边界与组卡器编码前的本地预检同值。
    #[test]
    fn class_whitelist_and_encode_limits_follow_deck_rules() {
        use hm_contract::deck_rules::{BUILDER_CLASSES, ENCODE_MAX_COPIES, ENCODE_MAX_KINDS};
        for klass in BUILDER_CLASSES {
            assert_eq!(
                parse_hero_class(Some(&json!(klass.to_ascii_lowercase()))),
                klass
            );
            assert_eq!(
                parse_card_search(Some(&json!({ "cardClass": klass })))
                    .card_class
                    .as_deref(),
                Some(klass)
            );
        }
        assert_eq!(
            parse_card_search(Some(&json!({ "cardClass": "neutral" })))
                .card_class
                .as_deref(),
            Some("NEUTRAL")
        );
        assert_eq!(parse_hero_class(Some(&json!("NEUTRAL"))), "");
        let deck = |kinds: usize, copies: i64| {
            let cards: Vec<serde_json::Value> = (1..=kinds).map(|i| json!([i, copies])).collect();
            parse_encode_deck(Some(&json!({ "format": 2, "heroes": [7], "cards": cards })))
        };
        assert!(deck(ENCODE_MAX_KINDS, 1).is_some());
        assert!(deck(ENCODE_MAX_KINDS + 1, 1).is_none());
        assert!(deck(1, ENCODE_MAX_COPIES).is_some());
        assert!(deck(1, ENCODE_MAX_COPIES + 1).is_none());
    }

    /// 存卡组：`code` 按上限截断、不 trim，空即拒收；`name` 先截后 trim；非字符串的 `name` / `notes` 当空串，
    /// `tags` 只收字符串项（非数组当空表）。
    #[test]
    fn deck_lib_save_normalizes_fields() {
        let parse = |raw: serde_json::Value| {
            parse_deck_lib_save(Some(&raw)).map(|s| (s.name, s.code, s.tags, s.notes))
        };
        let owned = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        for bad in [
            json!({"name": "n"}),
            json!({"code": ""}),
            json!({"code": 5}),
            json!("AAEC"),
        ] {
            assert_eq!(parse(bad.clone()), None, "{bad}");
        }
        assert_eq!(
            parse(json!({"code": "AAEC", "name": " n ", "tags": ["a", 1, "b"], "notes": "x"})),
            Some((
                "n".to_owned(),
                "AAEC".to_owned(),
                owned(&["a", "b"]),
                "x".to_owned()
            ))
        );
        assert_eq!(
            parse(json!({"code": " AAEC ", "name": 5, "tags": "a", "notes": 7})),
            Some((
                String::new(),
                " AAEC ".to_owned(),
                Vec::new(),
                String::new()
            ))
        );
        let long = parse(json!({
            "code": "c".repeat(super::MAX_IPC_DECK_TEXT + 1),
            "name": format!(" {}", "名".repeat(super::MAX_IPC_NAME)),
            "tags": (0..=super::MAX_IPC_TAGS)
                .map(|i| json!(format!("{i}{}", "t".repeat(super::MAX_IPC_TAG_LEN))))
                .collect::<Vec<_>>(),
            "notes": "x".repeat(super::MAX_IPC_NOTE + 1),
        }))
        .expect("合法");
        assert_eq!(
            long.0.chars().count(),
            super::MAX_IPC_NAME - 1,
            "先截后 trim"
        );
        assert_eq!(long.1.len(), super::MAX_IPC_DECK_TEXT);
        assert_eq!(long.2.len(), super::MAX_IPC_TAGS);
        assert!(long
            .2
            .iter()
            .all(|t| t.chars().count() == super::MAX_IPC_TAG_LEN));
        assert_eq!(long.3.len(), super::MAX_IPC_NOTE);
    }

    /// 改卡组：`id` 截断不 trim、空即拒收；五个字段只在类型对时出现（缺省 = 不改，空串 / 空表 = 改成空），
    /// 文本不 trim；`patch` 不是对象时什么都不改。
    #[test]
    fn deck_lib_update_keeps_only_well_typed_fields() {
        type Fields = (
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<Vec<String>>,
            Option<String>,
        );
        let parse = |raw: serde_json::Value| -> Option<Fields> {
            parse_deck_lib_update(Some(&raw))
                .map(|u| (u.id, u.name, u.code, u.klass, u.tags, u.notes))
        };
        let unchanged = |id: &str| -> Fields { (id.to_owned(), None, None, None, None, None) };
        for bad in [
            json!({"patch": {"name": "n"}}),
            json!({"id": "", "patch": {"name": "n"}}),
            json!({"id": 5}),
            json!("1"),
        ] {
            assert_eq!(parse(bad.clone()), None, "{bad}");
        }
        assert_eq!(parse(json!({"id": "1"})), Some(unchanged("1")));
        assert_eq!(
            parse(json!({"id": " 1 ", "patch": "x"})),
            Some(unchanged(" 1 "))
        );
        assert_eq!(
            parse(json!({"id": "1", "patch": {
                "name": " n ", "evil": 1, "tags": ["t", 2], "code": 5, "klass": "MAGE", "notes": ""
            }})),
            Some((
                "1".to_owned(),
                Some(" n ".to_owned()),
                None,
                Some("MAGE".to_owned()),
                Some(vec!["t".to_owned()]),
                Some(String::new()),
            ))
        );
        assert_eq!(
            parse(json!({"id": "1", "patch": {"code": "AAEC", "tags": [], "notes": 3}})),
            Some((
                "1".to_owned(),
                None,
                Some("AAEC".to_owned()),
                None,
                Some(Vec::new()),
                None,
            ))
        );
        assert_eq!(
            parse(json!({"id": "1", "patch": {"tags": "t", "klass": null}})),
            Some(unchanged("1"))
        );
        let long = parse(json!({
            "id": "i".repeat(super::MAX_IPC_ID + 1),
            "patch": {
                "name": "n".repeat(super::MAX_IPC_NAME + 1),
                "code": "c".repeat(super::MAX_IPC_DECK_TEXT + 1),
                "klass": "k".repeat(super::MAX_IPC_FILTER_STR + 1),
                "notes": "x".repeat(super::MAX_IPC_NOTE + 1),
            },
        }))
        .expect("合法");
        assert_eq!(
            (
                long.0.len(),
                long.1.map(|s| s.len()),
                long.2.map(|s| s.len()),
                long.3.map(|s| s.len()),
                long.5.map(|s| s.len()),
            ),
            (
                super::MAX_IPC_ID,
                Some(super::MAX_IPC_NAME),
                Some(super::MAX_IPC_DECK_TEXT),
                Some(super::MAX_IPC_FILTER_STR),
                Some(super::MAX_IPC_NOTE),
            )
        );
    }

    #[test]
    fn share_image_guards() {
        assert!(parse_share_image_data_url(Some(&json!("data:image/jpeg;base64,x"))).is_none());
        assert_eq!(
            parse_share_image_data_url(Some(&json!(format!("{SHARE_PNG_PREFIX}AAA"))))
                .expect("合法"),
            format!("{SHARE_PNG_PREFIX}AAA")
        );
        assert!(share_image_size_ok(1920.0, 1080.0));
        assert!(!share_image_size_ok(0.0, 100.0));
        assert!(!share_image_size_ok(9000.0, 10.0));
        assert!(!share_image_size_ok(8000.0, 8000.0), "像素总数超限");
        assert!(!share_image_size_ok(f64::NAN, 10.0));
        assert_eq!(
            share_png_default_name("2026-09-19T00:00:00.000Z"),
            "hearthmate-share-2026-09-19.png"
        );
        assert_eq!(share_png_default_name("bogus"), "hearthmate-share.png");
    }

    #[test]
    fn skin_export_requires_object_json() {
        assert!(parse_skin_export_payload(Some(&json!({"json": "[1]"}))).is_none());
        assert!(parse_skin_export_payload(Some(&json!({"json": "{"}))).is_none());
        assert!(parse_skin_export_payload(Some(&json!({"json": ""}))).is_none());
        let p = parse_skin_export_payload(Some(&json!({"name": "n", "json": "{\"a\":1}"})))
            .expect("合法");
        assert_eq!(p.name, "n");
        assert_eq!(p.json, "{\"a\":1}");
        // 名字缺省是空串，不拒收
        assert_eq!(
            parse_skin_export_payload(Some(&json!({"json": "{}"})))
                .expect("合法")
                .name,
            ""
        );
    }

    /// 皮肤导出：名字按字符截到 48；JSON 体积按 UTF-8 字节卡，恰好等于上限的仍收。
    #[test]
    fn skin_export_bounds_name_and_json_bytes() {
        let parse = |raw: serde_json::Value| {
            parse_skin_export_payload(Some(&raw)).map(|p| (p.name, p.json.len()))
        };
        let max = super::MAX_SKIN_JSON_BYTES;
        assert_eq!(max, 64 * 1024);
        let body = |bytes: usize| format!("{{\"a\":\"{}\"}}", "x".repeat(bytes - 8));
        assert_eq!(
            parse(json!({ "name": "n", "json": body(max) })),
            Some(("n".to_owned(), max))
        );
        assert_eq!(parse(json!({ "json": body(max + 1) })), None);
        assert_eq!(
            parse(json!({ "name": "名".repeat(60), "json": "{}" })).map(|p| p.0.chars().count()),
            Some(48)
        );
        assert_eq!(
            parse(json!({ "name": 5, "json": "{}" })),
            Some((String::new(), 2))
        );
    }

    /// 存预设：名字 trim 后 1–64 字、不含控制字符；`id` 出现就必须合法（`null` 也拒）；JSON 同导出的闸。
    #[test]
    fn user_skin_save_checks_name_id_and_json() {
        use super::parse_user_skin_save_payload as parse_raw;
        let parse =
            |raw: serde_json::Value| parse_raw(Some(&raw)).map(|p| (p.id, p.name, p.json, p.image));
        assert_eq!(
            parse(json!({ "name": " A ", "json": "{\"x\":1}" })),
            Some((None, "A".to_owned(), "{\"x\":1}".to_owned(), String::new()))
        );
        assert_eq!(
            parse(json!({ "id": "my-skin-2", "name": "A", "json": "{}", "image": null })),
            Some((
                Some("my-skin-2".to_owned()),
                "A".to_owned(),
                "{}".to_owned(),
                String::new()
            ))
        );
        assert_eq!(
            parse(json!({ "name": "名".repeat(64), "json": "{}" })).map(|p| p.1.chars().count()),
            Some(64)
        );
        for bad in [
            json!({ "name": "A", "json": "[]" }),
            json!({ "name": "A" }),
            json!({ "name": "  ", "json": "{}" }),
            json!({ "name": "x".repeat(65), "json": "{}" }),
            json!({ "name": "a\u{7}b", "json": "{}" }),
            json!({ "name": 5, "json": "{}" }),
            json!({ "json": "{}" }),
            json!({ "id": null, "name": "A", "json": "{}" }),
            json!({ "id": "Bad", "name": "A", "json": "{}" }),
            json!({ "id": "-a", "name": "A", "json": "{}" }),
            json!({ "id": "a".repeat(49), "name": "A", "json": "{}" }),
        ] {
            assert_eq!(parse(bad.clone()), None, "{bad}");
        }
    }

    /// 重命名预设：`id` 同存预设的形状，名字同存预设的闸。
    #[test]
    fn user_skin_rename_checks_id_and_name() {
        let parse = |raw: serde_json::Value| {
            super::parse_user_skin_rename_payload(Some(&raw)).map(|p| (p.id, p.name))
        };
        assert_eq!(
            parse(json!({ "id": "a1", "name": " B " })),
            Some(("a1".to_owned(), "B".to_owned()))
        );
        for bad in [
            json!({ "id": "a1" }),
            json!({ "id": "a1", "name": "\t" }),
            json!({ "id": "a1", "name": "x".repeat(65) }),
            json!({ "id": "a1", "name": "a\u{1b}b" }),
            json!({ "id": "A1", "name": "B" }),
            json!({ "name": "B" }),
            json!("a1"),
        ] {
            assert_eq!(parse(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn focus_main_and_notice_are_narrow() {
        assert!(parse_focus_main_target(Some(&json!({"tab": "nope"}))).is_none());
        assert_eq!(
            parse_focus_main_target(Some(&json!({"tab": "settings", "anchor": "set-opacity"})))
                .expect("合法"),
            json!({"tab": "settings", "anchor": "set-opacity"})
        );
        // 选择器形态的 anchor 被丢掉，但 tab 仍然生效
        assert_eq!(
            parse_focus_main_target(Some(&json!({"tab": "deck", "anchor": "#a .b"})))
                .expect("合法"),
            json!({"tab": "deck"})
        );
        assert!(parse_overlay_notice(Some(&json!({"kind": "boom", "key": "a"}))).is_none());
        assert!(parse_overlay_notice(Some(&json!({"kind": "ok", "key": "<script>"}))).is_none());
        assert_eq!(
            parse_overlay_notice(Some(&json!({"kind": "warn", "key": "overlay.locked"})))
                .expect("合法"),
            json!({"kind": "warn", "key": "overlay.locked"})
        );
    }
}
