//! HearthstoneJSON 原始 `cards.json` → [`CardDataWire`] 的裁剪与校验，以及内置卡库快照的编解码。
//!
//! 裁剪规则与随包快照脚本共用同一实现，避免
//! 「内置快照」与「在线刷新后的缓存」字段口径漂移。
//!
//! # 磁盘格式
//!
//! | 文件 | 内容 |
//! | --- | --- |
//! | `data/cards-snapshot-<locale>.json.gz` | gzip 后的 [`CardsSnapshot`]（`{v,locale,build,generatedAt,cards}`） |
//! | `<cacheDir>/cards-<locale>-v7.json` | 裸 `CardDataWire[]`（**没有**外层信封） |
//! | `<cacheDir>/cards-<locale>-v7.meta.json` | `{ v: 1, build?, fetchedAt, validator?: {url,locale,build,etag,lastModified,cacheHash}, bodySha256?, factsInherit?: {from,bodySha256,changed?} }` |

use super::CardDataWire;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 内置快照格式版本：裁剪字段口径变化时 +1，旧版快照直接忽略（回落在线下载）。
pub const CARDS_SNAPSHOT_VERSION: i64 = 1;

/// HearthstoneJSON 卡表 URL（运行期下载与快照脚本共用）。
#[must_use]
pub fn hsjson_cards_url(locale: &str) -> String {
    format!("https://api.hearthstonejson.com/v1/latest/{locale}/cards.json")
}

/// 指定 build 的 HearthstoneJSON 卡表 URL（运行期按目录索引给出的 build 下载）。
#[must_use]
pub fn hsjson_build_cards_url(build: i64, locale: &str) -> String {
    format!("https://api.hearthstonejson.com/v1/{build}/{locale}/cards.json")
}

/// HearthstoneJSON 当前 build 的目录索引；正文里第一个 `/v1/<数字>` 即最新 build 号。
///
/// 2026-09-24 线上核对：`/v1/latest/` 是 `tree` 生成的 HTML 目录页（约 8 KB），内容与
/// `/v1/<build>/` 目录页逐字节相同（同一 ETag），首个链接即 `/v1/<build>`；`/v1/latest`（无斜杠）是
/// 302 到相对地址 `/v1/latest/`，Location 里**没有** build 号。`/v1/` 根目录页（约 168 KB）只列
/// 190920（2023-12）以来的 86 个 build、升序（第一个是最旧的），更早的 build 目录仍在但不列，
/// 不是完整索引；也没有 JSON 形态的 build 列表。未发布的 build 目录返回 404（不进 CDN 缓存）。
pub const HSJSON_LATEST_INDEX_URL: &str = "https://api.hearthstonejson.com/v1/latest/";

/// 内置快照文件名（随包放在 `data/` 下）。
#[must_use]
pub fn cards_snapshot_file_name(locale: &str) -> String {
    format!("cards-snapshot-{locale}.json.gz")
}

/// 从 `/v1/latest/` 目录索引正文中取 build 号（线上 302 的 Location 是 `/v1/latest/`，不带 build）。
///
/// 取正文里第一处「`/v1/` + 3–12 位数字（后面不再跟数字）」。
#[must_use]
pub fn parse_hsjson_build(input: &str) -> Option<i64> {
    let bytes = input.as_bytes();
    let needle = b"/v1/";
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] != needle {
            i += 1;
            continue;
        }
        let start = i + needle.len();
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        let len = end - start;
        // 「后面不再跟数字」由「贪婪吃完全部数字」天然满足；只需长度落在 3..=12。
        if (3..=12).contains(&len) {
            if let Ok(build) = input[start..end].parse::<i64>() {
                if build > 0 {
                    return Some(build);
                }
            }
        }
        i = if end > i { end } else { i + 1 };
    }
    None
}

/// 单张原始卡的校验 + 裁剪失败原因（确定性失败，调用方不得重试）。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CardsPayloadError {
    /// 整份载荷形态不对。
    #[error("unexpected cards.json payload ({0})")]
    Payload(&'static str),
    /// 某个字段类型不对；`0` 是字段名。
    #[error("unexpected cards.json payload (invalid {0})")]
    InvalidField(String),
}

fn is_safe_positive_int(v: &Value) -> bool {
    v.as_f64()
        .is_some_and(|n| n > 0.0 && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0)
}

fn as_string_array(v: &Value) -> Option<Vec<String>> {
    let arr = v.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(item.as_str()?.to_string());
    }
    Some(out)
}

fn is_valid_rune_cost(v: &Value) -> bool {
    let Some(obj) = v.as_object() else {
        return false;
    };
    ["blood", "frost", "unholy"].iter().all(|key| {
        obj.get(*key)
            .is_none_or(|n| n.as_f64().is_some_and(f64::is_finite))
    })
}

/// 磁盘缓存 schema 深校验，防止异型数组 / 嵌套字段进入业务逻辑。
#[must_use]
pub fn is_valid_card_data(v: &Value) -> bool {
    let Some(o) = v.as_object() else {
        return false;
    };
    let id_ok = o
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    let dbf_ok = o.get("dbfId").is_some_and(is_safe_positive_int);
    let name_ok = o
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    let cost_ok = o
        .get("cost")
        .and_then(Value::as_f64)
        .is_some_and(f64::is_finite);
    if !(id_ok && dbf_ok && name_ok && cost_ok) {
        return false;
    }
    for key in ["type", "rarity", "cardClass", "set", "spellSchool"] {
        if o.get(key).is_some_and(|x| !x.is_null()) && !o[key].is_string() {
            return false;
        }
    }
    for key in ["mechanics", "races", "classes"] {
        if let Some(value) = o.get(key) {
            if as_string_array(value).is_none() {
                return false;
            }
        }
    }
    for key in ["collectible", "bgPool", "elite"] {
        if o.get(key).is_some_and(|x| !x.is_boolean()) {
            return false;
        }
    }
    for key in ["techLevel", "attack", "health", "durability"] {
        if let Some(value) = o.get(key) {
            if !value.as_f64().is_some_and(f64::is_finite) {
                return false;
            }
        }
    }
    if let Some(rc) = o.get("runeCost") {
        if !is_valid_rune_cost(rc) {
            return false;
        }
    }
    true
}

/// 整份卡表 schema 校验：非空数组且逐条合法。
#[must_use]
pub fn is_valid_cards_array(v: &Value) -> bool {
    v.as_array()
        .is_some_and(|a| !a.is_empty() && a.iter().all(is_valid_card_data))
}

fn require_string_field(
    o: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<(), CardsPayloadError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(_)) => Ok(()),
        Some(_) => Err(CardsPayloadError::InvalidField(key.to_string())),
    }
}

fn require_finite_field(
    o: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<(), CardsPayloadError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(v) if v.as_f64().is_some_and(f64::is_finite) => Ok(()),
        Some(_) => Err(CardsPayloadError::InvalidField(key.to_string())),
    }
}

/// 单张原始卡的校验 + 裁剪。
///
/// # Errors
/// 结构异常返回 [`CardsPayloadError`]（确定性失败，调用方不重试）。
pub fn map_hsjson_card(value: &Value) -> Result<CardDataWire, CardsPayloadError> {
    let Some(c) = value.as_object() else {
        return Err(CardsPayloadError::Payload("invalid card"));
    };
    let id = c
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(CardsPayloadError::Payload("invalid card identity"))?;
    let dbf_id = c
        .get("dbfId")
        .filter(|v| is_safe_positive_int(v))
        .and_then(Value::as_i64)
        .ok_or(CardsPayloadError::Payload("invalid card identity"))?;
    if c.get("name")
        .is_some_and(|v| !v.is_null() && !v.is_string())
    {
        return Err(CardsPayloadError::Payload("invalid card identity"));
    }
    if let Some(cost) = c.get("cost") {
        if !cost.is_null() && !cost.as_f64().is_some_and(f64::is_finite) {
            return Err(CardsPayloadError::Payload("invalid card identity"));
        }
    }
    for key in ["type", "rarity", "cardClass", "set", "spellSchool", "race"] {
        require_string_field(c, key)?;
    }
    for key in ["mechanics", "races", "classes"] {
        if let Some(v) = c.get(key) {
            if !v.is_null() && as_string_array(v).is_none() {
                return Err(CardsPayloadError::InvalidField(key.to_string()));
            }
        }
    }
    if c.get("collectible")
        .is_some_and(|v| !v.is_null() && !v.is_boolean())
    {
        return Err(CardsPayloadError::Payload("invalid collectible"));
    }
    require_finite_field(c, "techLevel")?;
    if c.get("isBattlegroundsPoolMinion")
        .is_some_and(|v| !v.is_null() && !v.is_boolean())
    {
        return Err(CardsPayloadError::Payload(
            "invalid battlegrounds pool flag",
        ));
    }
    if let Some(rc) = c.get("runeCost") {
        if !rc.is_null() && !is_valid_rune_cost(rc) {
            return Err(CardsPayloadError::Payload("invalid runeCost"));
        }
    }
    require_finite_field(c, "attack")?;
    require_finite_field(c, "health")?;
    require_finite_field(c, "durability")?;

    let races_raw = c.get("races").and_then(as_string_array);
    let race_single = c.get("race").and_then(Value::as_str);
    let races = match (races_raw, race_single) {
        (Some(list), _) if !list.is_empty() => Some(list),
        (_, Some(one)) => Some(vec![one.to_string()]),
        _ => None,
    };

    let mut mapped = CardDataWire {
        id: id.to_string(),
        dbf_id,
        name: c
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string(),
        cost: c.get("cost").and_then(Value::as_f64).unwrap_or(0.0),
        card_type: c.get("type").and_then(Value::as_str).map(str::to_owned),
        rarity: c.get("rarity").and_then(Value::as_str).map(str::to_owned),
        // 有稀有度的牌看稀有度就够了，只给没有稀有度、带传说边框的衍生牌留标记（`card-support-questions.md` Q21）
        elite: (c.get("rarity").is_none_or(Value::is_null)
            && c.get("elite").and_then(Value::as_bool) == Some(true))
        .then_some(true),
        card_class: c
            .get("cardClass")
            .and_then(Value::as_str)
            .map(str::to_owned),
        classes: c.get("classes").and_then(as_string_array),
        set: c.get("set").and_then(Value::as_str).map(str::to_owned),
        // 恒写出布尔（缺省 false），不是可选
        collectible: Some(
            c.get("collectible")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
        mechanics: c.get("mechanics").and_then(as_string_array),
        spell_school: c
            .get("spellSchool")
            .and_then(Value::as_str)
            .map(str::to_owned),
        ..CardDataWire::default()
    };
    if let Some(rc) = c.get("runeCost").and_then(Value::as_object) {
        // 三个分量一律补 0
        mapped.rune_cost = Some(super::RuneCostWire {
            blood: Some(rc.get("blood").and_then(Value::as_f64).unwrap_or(0.0)),
            frost: Some(rc.get("frost").and_then(Value::as_f64).unwrap_or(0.0)),
            unholy: Some(rc.get("unholy").and_then(Value::as_f64).unwrap_or(0.0)),
        });
    }
    if let Some(tl) = c.get("techLevel").and_then(Value::as_f64) {
        mapped.tech_level = Some(tl);
    }
    mapped.races = races;
    if let Some(flag) = c.get("isBattlegroundsPoolMinion") {
        if !flag.is_null() {
            mapped.bg_pool = Some(flag.as_bool().unwrap_or(false));
        }
    }
    if mapped.bg_pool == Some(true) {
        mapped.bg_referenced_tags = c.get("referencedTags").and_then(as_string_array);
    }
    if let Some(a) = c.get("attack").and_then(Value::as_f64) {
        mapped.attack = Some(a);
    }
    if let Some(h) = c.get("health").and_then(Value::as_f64) {
        mapped.health = Some(h);
    }
    if let Some(d) = c.get("durability").and_then(Value::as_f64) {
        mapped.durability = Some(d);
    }
    Ok(mapped)
}

/// 整份 `cards.json` → `CardDataWire[]`。
///
/// # Errors
/// 非数组 / 超过 10 万条 / 任一卡裁剪失败 / 裁剪产物二次校验不过。
pub fn map_hsjson_cards(json: &Value) -> Result<Vec<CardDataWire>, CardsPayloadError> {
    let arr = json
        .as_array()
        .ok_or(CardsPayloadError::Payload("not an array"))?;
    if arr.len() > 100_000 {
        return Err(CardsPayloadError::Payload("too many cards"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(map_hsjson_card(item)?);
    }
    let check = serde_json::to_value(&out)
        .map_err(|_| CardsPayloadError::Payload("invalid mapped cards"))?;
    if !is_valid_cards_array(&check) {
        return Err(CardsPayloadError::Payload("invalid mapped cards"));
    }
    Ok(out)
}

/// 内置快照载荷（`data/cards-snapshot-<locale>.json.gz` 解压后的 JSON）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardsSnapshot {
    pub v: i64,
    pub locale: String,
    /// 生成该快照时 HearthstoneJSON 的 build 号；快照过期判定的初始基线。
    pub build: i64,
    /// 生成日期（`YYYY-MM-DD`），只用于人工排查。
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    pub cards: Vec<CardDataWire>,
}

/// 编码内置快照（`encodeCardsSnapshot`）。
///
/// # Errors
/// 序列化失败（实际上只可能是 OOM）。
pub fn encode_cards_snapshot(snapshot: &CardsSnapshot) -> Result<String, serde_json::Error> {
    serde_json::to_string(snapshot)
}

/// 解析内置快照；版本不符、结构非法一律返回 `None`（调用方回落在线下载）。
#[must_use]
pub fn decode_cards_snapshot(text: &str) -> Option<CardsSnapshot> {
    // 与用户缓存同口径直接解码；启动时不再构造并克隆整份卡表的 Value 树。
    let snapshot: CardsSnapshot = serde_json::from_str(text).ok()?;
    (snapshot.v == CARDS_SNAPSHOT_VERSION
        && !snapshot.locale.is_empty()
        && (1..=9_007_199_254_740_991).contains(&snapshot.build)
        && super::valid_wire_cards(&snapshot.cards))
    .then_some(snapshot)
}

/// 线上响应夹具：测试里当作 HearthstoneJSON 的返回，测试本身不联网。
#[cfg(test)]
pub(crate) mod hsjson_fixture {
    /// `GET https://api.hearthstonejson.com/v1/latest/` 2026-09-24 05:53 UTC 实抓正文的摘录
    /// （`200`、`text/html`、8300 字节、`last-modified: Tue, 15 Sep 2026 17:50:09 GMT`、
    /// `cache-control: public, max-age=60, stale-while-revalidate=1800`；与 `/v1/251952/` 目录页同一 ETag）。
    /// 只删了样式块与中间的文件行、缩进的制表符换成空格，链接原样。
    pub(crate) const LATEST_INDEX_251952: &str = r#"<!DOCTYPE html>
<html>
<head>
 <meta http-equiv="Content-Type" content="text/html; charset=UTF-8">
 <meta name="Author" content="Made by 'tree'">
 <meta name="GENERATOR" content="$Version: $ tree v1.7.0 (c) 1996 - 2014 by Steve Baker, Thomas Moore, Francesc Rocher, Florian Sesser, Kyosuke Tokoro $">
 <title>HearthstoneJSON</title>
 <!-- （样式块略） -->
</head>
<body>
    <h1>HearthstoneJSON</h1><p>
    <a href="/v1/251952">/v1/251952</a><br>
    ├── <a href="/v1/251952/all/">all</a><br>
    │   ├── <a href="/v1/251952/all/cards.collectible.json">cards.collectible.json</a><br>
    │   ├── <a href="/v1/251952/all/cards.json">cards.json</a><br>
    │   └── <a href="/v1/251952/all/mercenaries.json">mercenaries.json</a><br>
    ├── <a href="/v1/251952/BountyDefs.xml">BountyDefs.xml</a><br>
    <!-- （CardDefs.*.xml 与其它语言目录略） -->
    ├── <a href="/v1/251952/zhCN/">zhCN</a><br>
    │   ├── <a href="/v1/251952/zhCN/cards.collectible.json">cards.collectible.json</a><br>
    │   ├── <a href="/v1/251952/zhCN/cards.json">cards.json</a><br>
    │   └── <a href="/v1/251952/zhCN/mercenaries.json">mercenaries.json</a><br>
    └── <a href="/v1/251952/zhTW/">zhTW</a><br>
    &nbsp;&nbsp;&nbsp; ├── <a href="/v1/251952/zhTW/cards.collectible.json">cards.collectible.json</a><br>
    &nbsp;&nbsp;&nbsp; ├── <a href="/v1/251952/zhTW/cards.json">cards.json</a><br>
    &nbsp;&nbsp;&nbsp; └── <a href="/v1/251952/zhTW/mercenaries.json">mercenaries.json</a><br>
    <br><br>
    </p>
    <p>

15 directories, 63 files
    <br><br>
    </p>
    <hr>
    <p class="VERSION">
         tree v1.7.0 © 1996 - 2014 by Steve Baker and Thomas Moore <br>
         HTML output hacked and copyleft © 1998 by Francesc Rocher <br>
         JSON output hacked and copyleft © 2014 by Florian Sesser <br>
         Charsets / OS/2 support © 2001 by Kyosuke Tokoro
    </p>
</body>
</html>
"#;

    /// 同一份目录页换成另一个 build（build 号在正文里只以 `/v1/<build>` 出现）。
    pub(crate) fn latest_index(build: i64) -> String {
        LATEST_INDEX_251952.replace("251952", &build.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn build_number_is_first_v1_path_segment() {
        assert_eq!(
            parse_hsjson_build("<a href=\"/v1/251952/\">"),
            Some(251_952)
        );
        assert_eq!(
            parse_hsjson_build("https://api.hearthstonejson.com/v1/240100/zhCN/cards.json"),
            Some(240_100)
        );
        assert_eq!(parse_hsjson_build("/v1/12/"), None, "少于 3 位不认");
        assert_eq!(parse_hsjson_build("no build here"), None);
    }

    /// 锁住线上目录页的真实形态（2026-09-24 实抓摘录）——首个链接 `/v1/251952`
    /// 不带斜杠；`/v1/latest`（无斜杠）302 的 Location 是 `/v1/latest/`，里面没有 build 号。
    #[test]
    fn real_latest_index_yields_its_build() {
        assert_eq!(
            parse_hsjson_build(hsjson_fixture::LATEST_INDEX_251952),
            Some(251_952)
        );
        assert_eq!(
            parse_hsjson_build(&hsjson_fixture::latest_index(260_001)),
            Some(260_001)
        );
        assert_eq!(parse_hsjson_build("/v1/latest/"), None);
    }

    #[test]
    fn urls_match_ts() {
        assert_eq!(
            hsjson_cards_url("zhCN"),
            "https://api.hearthstonejson.com/v1/latest/zhCN/cards.json"
        );
        assert_eq!(
            cards_snapshot_file_name("enUS"),
            "cards-snapshot-enUS.json.gz"
        );
    }

    #[test]
    fn map_hsjson_card_trims_to_carddata() {
        let raw = json!({
            "id": "EDR_100",
            "dbfId": 123,
            "name": "测试",
            "cost": 3,
            "type": "MINION",
            "cardClass": "MAGE",
            "set": "CORE",
            "collectible": true,
            "race": "DRAGON",
            "attack": 2,
            "health": 4,
            "techLevel": 5,
            "isBattlegroundsPoolMinion": true,
            "runeCost": { "blood": 2 },
            "flavor": "丢弃的字段"
        });
        let card = map_hsjson_card(&raw).expect("map");
        assert_eq!(card.id, "EDR_100");
        assert_eq!(
            card.races.as_deref(),
            Some(["DRAGON".to_string()].as_slice())
        );
        assert_eq!(card.bg_pool, Some(true));
        let rc = card.rune_cost.expect("runeCost");
        assert_eq!(
            (rc.blood, rc.frost, rc.unholy),
            (Some(2.0), Some(0.0), Some(0.0))
        );
        // 未裁剪的字段不得混进来
        let value = serde_json::to_value(&card).expect("to_value");
        assert!(value.get("flavor").is_none());
    }

    /// `card-support-questions.md` Q21：传说边框只给没有稀有度的牌留下，写出时只有 `"elite": true`。
    #[test]
    fn map_hsjson_card_keeps_elite_only_without_rarity() {
        let elite = |raw: Value| map_hsjson_card(&raw).expect("map").elite;
        assert_eq!(
            elite(json!({ "id": "TIME_020t2", "dbfId": 1, "elite": true })),
            Some(true)
        );
        assert_eq!(
            elite(json!({ "id": "T_1", "dbfId": 2, "elite": true, "rarity": null })),
            Some(true)
        );
        assert_eq!(
            elite(json!({ "id": "L_1", "dbfId": 3, "elite": true, "rarity": "LEGENDARY" })),
            None,
            "有稀有度时看稀有度"
        );
        assert_eq!(
            elite(json!({ "id": "E_1", "dbfId": 4, "elite": true, "rarity": "EPIC" })),
            None
        );
        assert_eq!(
            elite(json!({ "id": "N_1", "dbfId": 5, "elite": false })),
            None
        );
        assert_eq!(elite(json!({ "id": "N_2", "dbfId": 6 })), None);
        let card = map_hsjson_card(&json!({ "id": "TIME_020t2", "dbfId": 1, "elite": true }))
            .expect("map");
        let value = serde_json::to_value(&card).expect("to_value");
        assert_eq!(value.get("elite"), Some(&json!(true)));
        assert!(card.to_core().elite);
        let plain = serde_json::to_value(
            map_hsjson_card(&json!({ "id": "N_2", "dbfId": 6 })).expect("map"),
        )
        .expect("to_value");
        assert!(plain.get("elite").is_none(), "没有标记时不写这个键");
    }

    #[test]
    fn map_hsjson_card_defaults_name_and_cost() {
        let card = map_hsjson_card(&json!({ "id": "X_1", "dbfId": 7 })).expect("map");
        assert_eq!(card.name, "X_1");
        assert_eq!(card.cost, 0.0);
        assert_eq!(card.collectible, Some(false));
    }

    #[test]
    fn map_hsjson_cards_rejects_bad_shapes() {
        assert_eq!(
            map_hsjson_cards(&json!({})).unwrap_err(),
            CardsPayloadError::Payload("not an array")
        );
        assert!(map_hsjson_cards(&json!([{ "id": "", "dbfId": 1 }])).is_err());
        assert!(map_hsjson_cards(&json!([{ "id": "A", "dbfId": 1, "mechanics": [1] }])).is_err());
    }

    #[test]
    fn snapshot_round_trip_rejects_wrong_version() {
        let snapshot = CardsSnapshot {
            v: CARDS_SNAPSHOT_VERSION,
            locale: "zhCN".into(),
            build: 251_952,
            generated_at: "2026-09-19".into(),
            cards: vec![CardDataWire {
                id: "A".into(),
                dbf_id: 1,
                name: "甲".into(),
                cost: 1.0,
                ..CardDataWire::default()
            }],
        };
        let text = encode_cards_snapshot(&snapshot).expect("encode");
        assert_eq!(decode_cards_snapshot(&text).as_ref(), Some(&snapshot));
        let bumped = text.replace("\"v\":1", "\"v\":2");
        assert!(decode_cards_snapshot(&bumped).is_none());
        assert!(decode_cards_snapshot("not json").is_none());
        for (from, to) in [
            ("\"locale\":\"zhCN\"", "\"locale\":\"\""),
            ("\"build\":251952", "\"build\":9007199254740992"),
            ("\"generatedAt\":\"2026-09-19\"", "\"generatedAt\":null"),
            ("\"id\":\"A\"", "\"id\":\"\""),
            ("\"dbfId\":1", "\"dbfId\":0"),
            ("\"cost\":1", "\"cost\":\"1\""),
            ("\"cost\":1", "\"cost\":1,\"mechanics\":\"TAUNT\""),
        ] {
            assert!(
                decode_cards_snapshot(&text.replace(from, to)).is_none(),
                "{to}"
            );
        }
        // 与既有用户缓存一致：可选字段 null 表示未提供，必填身份仍严格校验。
        let optional_nulls = text.replace(
            "\"cost\":1",
            "\"cost\":1,\"mechanics\":null,\"collectible\":null,\"attack\":null,\"runeCost\":null",
        );
        assert_eq!(
            decode_cards_snapshot(&optional_nulls).as_ref(),
            Some(&snapshot)
        );
    }
}
