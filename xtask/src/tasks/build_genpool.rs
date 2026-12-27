//! `build-genpool`：从 HearthstoneJSON collectible 扫描可声明式编码的 Discover / 随机生成池，重写
//! `data/rules/genPool.json` 的 generated 段（prettier 排版），并写报表 `build/genpool-report.json`。
//! 参数：`--cards <file>`（离线夹具）、`--dry-run`、`--out <file>`、`--report <file>`、`--date YYYY-MM-DD`、
//! `--build <gameBuild>`；不给 `--cards` 时经 `curl` 联网拉取。
//!
//! 来源：旧版 `scripts/build-genpool.mjs`（合表口径、excludeSelf 口径的说明见其文件头）。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use regex::{NoExpand, Regex};

use crate::jscompat::json::{
    self, is_str, js_str, obj, stringify, to_js_string, truthy, JsObject, JsValue, OrderedMap,
};
use crate::jscompat::jsre::{collapse_ws, js_regex, js_trim};
use crate::jscompat::{node, prettier};

const URL: &str = "https://api.hearthstonejson.com/v1/latest/enUS/cards.collectible.json";

const CLASSES: [(&str, &str); 13] = [
    ("druid", "DRUID"),
    ("hunter", "HUNTER"),
    ("mage", "MAGE"),
    ("paladin", "PALADIN"),
    ("priest", "PRIEST"),
    ("rogue", "ROGUE"),
    ("shaman", "SHAMAN"),
    ("warlock", "WARLOCK"),
    ("warrior", "WARRIOR"),
    ("demon hunter", "DEMONHUNTER"),
    ("demonhunter", "DEMONHUNTER"),
    ("death knight", "DEATHKNIGHT"),
    ("deathknight", "DEATHKNIGHT"),
];

const RACES: [(&str, &str); 21] = [
    ("beast", "BEAST"),
    ("beasts", "BEAST"),
    ("dragon", "DRAGON"),
    ("dragons", "DRAGON"),
    ("murloc", "MURLOC"),
    ("murlocs", "MURLOC"),
    ("mech", "MECHANICAL"),
    ("mechs", "MECHANICAL"),
    ("mechanical", "MECHANICAL"),
    ("elemental", "ELEMENTAL"),
    ("elementals", "ELEMENTAL"),
    ("demon", "DEMON"),
    ("demons", "DEMON"),
    ("pirate", "PIRATE"),
    ("pirates", "PIRATE"),
    ("totem", "TOTEM"),
    ("totems", "TOTEM"),
    ("undead", "UNDEAD"),
    ("naga", "NAGA"),
    ("quilboar", "QUILBOAR"),
    ("draenei", "DRAENEI"),
];

const MECHANICS: [(&str, &str); 26] = [
    ("taunt", "TAUNT"),
    ("deathrattle", "DEATHRATTLE"),
    ("rush", "RUSH"),
    ("divine shield", "DIVINE_SHIELD"),
    ("poisonous", "POISONOUS"),
    ("lifesteal", "LIFESTEAL"),
    ("windfury", "WINDFURY"),
    ("charge", "CHARGE"),
    ("stealth", "STEALTH"),
    ("reborn", "REBORN"),
    ("spell damage", "SPELLPOWER"),
    ("outcast", "OUTCAST"),
    ("combo", "COMBO"),
    ("secret", "SECRET"),
    ("secrets", "SECRET"),
    ("battlecry", "BATTLECRY"),
    ("frenzy", "FRENZY"),
    ("magnetic", "MAGNETIC"),
    ("elusive", "ELUSIVE"),
    ("freeze", "FREEZE"),
    ("immune", "IMMUNE"),
    ("colossal", "COLOSSAL"),
    ("titan", "TITAN"),
    ("quickdraw", "QUICKDRAW"),
    ("tradeable", "TRADEABLE"),
    ("forge", "FORGE"),
];

const SCHOOLS: [(&str, &str); 7] = [
    ("arcane", "ARCANE"),
    ("fire", "FIRE"),
    ("frost", "FROST"),
    ("nature", "NATURE"),
    ("holy", "HOLY"),
    ("shadow", "SHADOW"),
    ("fel", "FEL"),
];

const RARITIES: [(&str, &str); 4] = [
    ("legendary", "LEGENDARY"),
    ("epic", "EPIC"),
    ("rare", "RARE"),
    ("common", "COMMON"),
];

/// 跳过规则（全部带 `i`）；命中时 skip 原因写正则源码（`re.source`），所以按 JS 写法原样保存。
const SKIP_RE: [&str; 31] = [
    r"\bfrom the past\b",
    r"\bfrom the future\b",
    r"\byou(?:'ve| have) played\b",
    r"\bcopy of\b",
    r"\badapt\b",
    r"\bwith \d+\/\d+\b",
    r"\bwith \d+ attack\b",
    r"\bwith \d+ health\b",
    r"\bthat costs health\b",
    r"\bdestroyed\b",
    r"\bthat didn't start\b",
    r"\bthat did not start\b",
    r"\bleftover\b",
    r"\beach class\b",
    r"\bhighest cost\b",
    r"\blowest cost\b",
    r"\boverload",
    r"\bmana crystal",
    r"\bthis turn\b",
    r"\bif you're holding\b",
    r"\bif you have\b",
    r"\bafter you\b",
    r"\bwhenever you\b",
    r"\bfrom (?:the )?miniset\b",
    r"\bfrom (?:this|that) expansion\b",
    r"\bfrom the ka[- ]?c'?s travel agency\b",
    r"\bfrom year of\b",
    r"\bfrom the year\b",
    r"\bfrom wild\b",
    r"\bfrom standard\b",
    r"\bfrom the core\b",
];

/// 认出来源 / 职业范围之后，从子句里剥掉的上下文短语（按序替换，全部 `gi`）。
const STRIP_CONTEXT: [&str; 14] = [
    r"\bfrom your deck\b",
    r"\bin your deck\b",
    r"\bfrom your hand\b",
    r"\bin your hand\b",
    r"\bfrom your opponent's deck\b",
    r"\bin your opponent's deck\b",
    r"\bfrom your opponent's class\b",
    r"\(from your opponent's class\)",
    r"\bthat died(?: this game)?\b",
    r"\bthis game\b",
    r"\bfrom another class\b",
    r"\banother class\b",
    r"\bother class(?:es)?\b",
    r"\bdifferent class(?:es)?\b",
];

/// 残词检查前剥掉的已理解词（按序替换，全部 `gi`；末尾 `[(),]` 另做）。
const LEFTOVER: [&str; 16] = [
    r"\b(?:a|an|two|three|random|collectible)\b",
    r"\b(?:minions?|spells?|weapons?|locations?|cards?|secrets?)\b",
    r"\b\d+-Cost\b",
    r"\bcosts? \(?\d+\)? or (?:less|more)\b",
    r"\bthat\b",
    r"\bcosts? \(?\d+\)? or (?:less|more)\b",
    r"\b(?:legendary|epic|rare|common)\b",
    r"\b(?:arcane|fire|frost|nature|holy|shadow|fel)\b",
    r"\b(?:taunt|deathrattle|rush|divine shield|poisonous|lifesteal|windfury|charge|stealth|reborn|spell damage|outcast|combo|secret|battlecry|frenzy|magnetic|elusive|freeze|immune|colossal|titan|quickdraw|tradeable|forge)\b",
    r"\b(?:beast|beasts|dragon|dragons|murloc|murlocs|mech|mechs|mechanical|elemental|elementals|demon|demons|pirate|pirates|totem|totems|undead|naga|quilboar|draenei)\b",
    r"\b(?:druid|hunter|mage|paladin|priest|rogue|shaman|warlock|warrior|demon hunter|death knight)\b",
    r"\bfrom your class\b",
    r"\bfrom any class\b",
    r"\bfriendly\b",
    r"\bfrom\b",
    r"\byour\b",
];

/// 抽取子句用的泛化子句（顺序即拼接顺序；`Get N random cards (…)` 另行优先）。
const CLAUSES: [&str; 6] = [
    r"\bDiscover (?:a |an |two |three |\d+ )?([^.!]+)",
    r"\bAdd (?:a |an |two |three |\d+ )?random ([^.!]+)",
    r"\bSummon (?:a |an |two |three |\d+ )?random ([^.!]+)",
    r"\bGet (?:a |an |two |three |\d+ )?random ([^.!]+)",
    r"\bCast (?:a |two |three |\d+ )?random ([^.!]+)",
    r"\bAdd (?:a |an |two |three |\d+ )?(\d+-Cost [^.]{2,80} from your class)",
];

const TRIO_LIST: &str =
    r"\b(?:Hunter|Mage|Druid), (?:Paladin|Priest|Rogue), or (?:Warrior|Warlock|Shaman)\b";
const TRIO: &str =
    r"\b(Hunter|Mage|Druid), (Paladin|Priest|Rogue), or (Warrior|Warlock|Shaman) cards?\b";
const ONE_CLASS: &str = r"\b(Druid|Hunter|Mage|Paladin|Priest|Rogue|Shaman|Warlock|Warrior|Demon Hunter|Death Knight) (minions?|spells?|weapons?|cards?|secrets?)\b";

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let root = node::repo_root()?;
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let cards_path = node::arg(args, "--cards");
    let out_path = node::arg(args, "--out").map_or_else(
        || root.join("data").join("rules").join("genPool.json"),
        PathBuf::from,
    );
    let report_path = node::arg(args, "--report").map_or_else(
        || root.join("build").join("genpool-report.json"),
        PathBuf::from,
    );
    let verified = node::arg(args, "--date").unwrap_or_else(node::today_iso);
    if !is_iso_date(&verified) {
        return Err("--date 须为 YYYY-MM-DD".into());
    }

    let cards_text = match &cards_path {
        Some(p) => node::read_text(Path::new(p))?,
        None => node::fetch_text(URL)?,
    };
    let JsValue::Array(cards) = json::parse(&cards_text)? else {
        return Err("cards is not iterable（cards.collectible.json 顶层不是数组）".into());
    };
    if cards.iter().any(|c| matches!(c, JsValue::Null)) {
        return Err("Cannot read properties of null (reading 'collectible')".into());
    }

    let (cx, id_collisions) = Cx::new(&cards)?;
    let mut scan = Scan::default();
    for card in &cards {
        scan_card(&cx, card, &mut scan)?;
    }
    add_parsed_vs_skipped(&cx, &mut scan);

    let source = match &cards_path {
        Some(p) => node::basename(p),
        None => URL.to_string(),
    };
    let existing = read_existing(&out_path)?;
    let manual_ids = manual_rule_ids(&existing);
    let (rows, overridden) = split_overridden(&scan.matched, &manual_ids);
    let previous = previous_generated(&existing);
    let (added, removed, changed) = diff_rows(&rows, &previous);
    let diff = obj(vec![
        ("added", Some(count(added.len()))),
        ("removed", Some(count(removed.len()))),
        ("changed", Some(count(changed.len()))),
    ]);
    let report = obj(vec![
        ("source", Some(js_str(&source))),
        ("verified", Some(js_str(&verified))),
        ("matched", Some(count(scan.matched.size()))),
        ("skipped", Some(count(scan.skipped.len()))),
        ("conflicts", Some(count(scan.conflicts.len()))),
        ("idCollisions", Some(count(id_collisions.len()))),
        ("diff", Some(diff.clone())),
        ("overriddenByManual", Some(str_array(&overridden))),
        ("skipReasons", Some(skip_reasons(&scan.skipped))),
        ("added", Some(JsValue::Array(added))),
        ("removed", Some(JsValue::Array(removed))),
        ("changed", Some(JsValue::Array(changed))),
        ("conflictRows", Some(JsValue::Array(scan.conflicts.clone()))),
        (
            "idCollisionRows",
            Some(JsValue::Array(id_collisions.clone())),
        ),
        (
            "skippedRows",
            Some(JsValue::Array(
                scan.skipped.iter().map(SkipRow::to_value).collect(),
            )),
        ),
    ]);
    if let Some(dir) = report_path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&report_path, format!("{}\n", stringify(&report, "  ")))?;
    let summary = obj(vec![
        ("matched", Some(count(scan.matched.size()))),
        ("skipped", Some(count(scan.skipped.len()))),
        ("conflicts", Some(count(scan.conflicts.len()))),
        ("idCollisions", Some(count(id_collisions.len()))),
        ("diff", Some(diff)),
        (
            "report",
            Some(js_str(&node::relative(&root, &report_path)?)),
        ),
    ]);
    println!("{}", stringify(&summary, "  "));
    // dry-run 也要看得到：维护者按 SOP 看 diff 时得知道哪些 id 是被手写段挡掉的
    if !overridden.is_empty() {
        println!(
            "skipped {} generated rules already overridden in manual: {}",
            overridden.len(),
            overridden.join(" ")
        );
    }

    if dry_run {
        println!("dry-run：未写表");
        return Ok(ExitCode::SUCCESS);
    }
    write_table(args, &root, &out_path, &existing, &source, &verified, &rows)?;
    Ok(ExitCode::SUCCESS)
}

/// 现有规则表：手写段、`gameBuild` 与旧生成段都从这一份读。只有**文件不存在**才按空对象（第一次生成）；
/// 读不到或不是合法 JSON 一律报错停下——以前坏文件也当空表，重跑会把手写段整段写没。
fn read_existing(out_path: &Path) -> crate::Result<JsValue> {
    let text = match std::fs::read(out_path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(JsValue::Object(JsObject::new()));
        }
        Err(err) => return Err(format!("{}：{err}", out_path.display()).into()),
    };
    json::parse(&text).map_err(|err| {
        format!(
            "{} 不是合法 JSON（{err}）：现有表读不出就不生成，免得把手写段写没；修好或删掉文件再跑",
            out_path.display()
        )
        .into()
    })
}

/// 现有表手写段（`manual.rules`）的 id。
fn manual_rule_ids(existing: &JsValue) -> HashSet<String> {
    existing
        .get("manual")
        .and_then(|m| m.get("rules"))
        .map(|rules| json::entries(rules).into_iter().map(|(id, _)| id).collect())
        .unwrap_or_default()
}

/// 生成段要写的行，以及手写段已有、生成段不写的 id（两组都按 id 的 JS 字符串序排好）。
type GeneratedRows<'a> = (Vec<(&'a str, &'a MatchedRow)>, Vec<&'a str>);

/// 手写段已有的 id 不进生成段：两段同 id 时生成段那份是死条目（装表由手写段覆盖），
/// 内容还可能是旧口径，重跑生成器不能让它长回来；`rules/gen_pool.rs` 装表遇到重叠会留痕。
/// 写表（[`write_table`]）与报表 diff（[`diff_rows`]）共用这一份判定：diff 若拿全部扫描结果比，
/// 被挡掉的 id 每次都会记成 `added`，SOP 让维护者看的那份 diff 就不可信。
fn split_overridden<'a>(
    matched: &'a OrderedMap<MatchedRow>,
    manual_ids: &HashSet<String>,
) -> GeneratedRows<'a> {
    let mut keys: Vec<&str> = matched.keys().collect();
    keys.sort_by(|a, b| node::js_cmp(a, b));
    let mut rows = Vec::with_capacity(keys.len());
    let mut overridden = Vec::new();
    for key in keys {
        let Some(row) = matched.get(key) else {
            continue;
        };
        if manual_ids.contains(key) {
            overridden.push(key);
        } else {
            rows.push((key, row));
        }
    }
    (rows, overridden)
}

/// 规则表已外置：只重写 generated 段（`rows`，已剔除手写段 id），手写段（manual）与文件头元数据原样保留。
fn write_table(
    args: &[String],
    root: &Path,
    out_path: &Path,
    existing: &JsValue,
    source: &str,
    verified: &str,
    rows: &[(&str, &MatchedRow)],
) -> crate::Result<()> {
    if matches!(existing, JsValue::Null) {
        return Err("Cannot read properties of null (reading 'gameBuild')".into());
    }
    let mut rules = JsObject::new();
    for (key, row) in rows {
        rules.set(key, row.filter.clone());
    }
    let game_build = match node::arg(args, "--build") {
        Some(build) => JsValue::String(build),
        None => match existing.get("gameBuild") {
            None | Some(JsValue::Null) => js_str(""),
            Some(v) => v.clone(),
        },
    };
    let manual = match existing.get("manual") {
        None | Some(JsValue::Null) => obj(vec![
            ("src", Some(js_str("HSJSON enUS cards.json"))),
            ("verified", Some(js_str(verified))),
            ("rules", Some(JsValue::Object(JsObject::new()))),
        ]),
        Some(v) => v.clone(),
    };
    let next = obj(vec![
        ("schema", Some(js_str("hearthmate.rules.genPool/1"))),
        ("gameBuild", Some(game_build)),
        ("generatedAt", Some(js_str(verified))),
        (
            "generated",
            Some(obj(vec![
                ("src", Some(js_str(source))),
                ("verified", Some(js_str(verified))),
                ("rules", Some(JsValue::Object(rules))),
            ])),
        ),
        ("manual", Some(manual)),
    ]);
    // 生成物自带仓库格式（prettier 排版）：输入是 JSON.stringify(next) 的紧凑形态
    let text = prettier::format_json(&next, false, out_path)?;
    fs::write(out_path, text)?;
    println!(
        "wrote {} rules to {}",
        rows.len(),
        node::relative(root, out_path)?
    );
    Ok(())
}

fn is_iso_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

fn count(n: usize) -> JsValue {
    JsValue::Number(n as f64)
}

fn str_array(items: &[&str]) -> JsValue {
    JsValue::Array(items.iter().copied().map(js_str).collect())
}

/// 卡文清洗（与 `build_rule_fixture.rs` 同口径）：去 `[x]`、HTML 标签、`&nbsp;`，空白折叠后 trim。
pub(crate) fn clean_card_text(text: Option<&JsValue>) -> String {
    let raw = if truthy(text) {
        to_js_string(text)
    } else {
        String::new()
    };
    let no_x = raw.replace("[x]", " ").replace("[X]", " ");
    let no_tags = strip_tags(&no_x);
    let no_nbsp = no_tags.replace("&nbsp;", " ");
    js_trim(&collapse_ws(&no_nbsp)).to_string()
}

/// `.replace(/<[^>]+>/g, ' ')`
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        match after.find('>') {
            Some(close) if close > 0 => {
                out.push_str(&rest[..open]);
                out.push(' ');
                rest = &after[close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `String(id).replace(/^(CORE_|VAN_)/i, '')`
fn table_id(id: &str) -> &str {
    for prefix in ["CORE_", "VAN_"] {
        if id
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        {
            return &id[prefix.len()..];
        }
    }
    id
}

fn class_of(name: &str) -> JsValue {
    let lower = name.to_lowercase();
    CLASSES
        .iter()
        .find(|(k, _)| *k == lower)
        .map_or(JsValue::Null, |(_, v)| js_str(v))
}

fn group(groups: &[String], i: usize) -> &str {
    groups.get(i).map_or("", String::as_str)
}

type ReKey = (&'static str, &'static str);

/// 正则缓存：源码按 JS 写法登记（`src` + `flags`），首次用到时经 `jsre::js_regex` 翻译编译。
/// 存 `Rc<Regex>`：克隆 `Regex` 会新建一份匹配缓存池，逐卡几百次调用时代价明显。
struct Re {
    cache: RefCell<HashMap<ReKey, Rc<Regex>>>,
}

impl Re {
    fn new() -> Self {
        Self {
            cache: RefCell::new(HashMap::new()),
        }
    }

    fn get(&self, src: &'static str, flags: &'static str) -> crate::Result<Rc<Regex>> {
        if let Some(re) = self.cache.borrow().get(&(src, flags)) {
            return Ok(Rc::clone(re));
        }
        let re = Rc::new(js_regex(src, flags)?);
        self.cache.borrow_mut().insert((src, flags), Rc::clone(&re));
        Ok(re)
    }

    fn test(&self, src: &'static str, flags: &'static str, hay: &str) -> crate::Result<bool> {
        Ok(self.get(src, flags)?.is_match(hay))
    }

    /// `hay.replace(/src/g…, with)`
    fn replace_all(
        &self,
        src: &'static str,
        flags: &'static str,
        hay: &str,
        with: &str,
    ) -> crate::Result<String> {
        Ok(self
            .get(src, flags)?
            .replace_all(hay, NoExpand(with))
            .into_owned())
    }

    /// `hay.replace(/src/…, with)`（不带 g：只换第一处）
    fn replace_first(
        &self,
        src: &'static str,
        flags: &'static str,
        hay: &str,
        with: &str,
    ) -> crate::Result<String> {
        Ok(self
            .get(src, flags)?
            .replace(hay, NoExpand(with))
            .into_owned())
    }

    /// `hay.match(/src/)`：第一处匹配的各分组（没参与匹配的分组记空串）
    fn first_match(
        &self,
        src: &'static str,
        flags: &'static str,
        hay: &str,
    ) -> crate::Result<Option<Vec<String>>> {
        let re = self.get(src, flags)?;
        Ok(re.captures(hay).map(|caps| {
            caps.iter()
                .map(|m| m.map_or_else(String::new, |m| m.as_str().to_string()))
                .collect()
        }))
    }

    /// `[...hay.matchAll(/src/g)]`：每处匹配的起点与各分组
    fn all_matches(
        &self,
        src: &'static str,
        flags: &'static str,
        hay: &str,
    ) -> crate::Result<Vec<(usize, Vec<String>)>> {
        let re = self.get(src, flags)?;
        Ok(re
            .captures_iter(hay)
            .map(|caps| {
                let start = caps.get(0).map_or(0, |m| m.start());
                let groups = caps
                    .iter()
                    .map(|m| m.map_or_else(String::new, |m| m.as_str().to_string()))
                    .collect();
                (start, groups)
            })
            .collect())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Discover,
    Class,
    Random,
    RandomSummon,
    RandomCast,
}

impl Kind {
    fn is_any_class_random(self) -> bool {
        matches!(self, Self::Random | Self::RandomSummon | Self::RandomCast)
    }
}

enum Parsed {
    Skip(String),
    Filter(JsObject),
}

struct Clause {
    kind: Kind,
    body: String,
}

/// 「Discover …. Summon it / them / two copies of it」「Discover … to summon / and summon it」：
/// 发现到的随从直接上场，与随机召唤同口径。
const DISCOVER_THEN_SUMMON: [&str; 2] = [
    r"\bDiscover\b[^.!]*[.!]\s*Summon (?:it|them|two copies of it)\b",
    r"\bDiscover\b[^.!]*\b(?:to summon|and summon it)\b",
];

struct Cx {
    re: Re,
    rarities: Vec<(Regex, &'static str)>,
    schools: Vec<(Regex, &'static str)>,
    mechanics: Vec<(Regex, &'static str)>,
    races: Vec<(Regex, &'static str)>,
    colliding: HashSet<String>,
}

impl Cx {
    fn new(cards: &[JsValue]) -> crate::Result<(Self, Vec<JsValue>)> {
        let re = Re::new();
        let (rows, colliding) = id_collisions(cards, &re)?;
        let cx = Self {
            re,
            rarities: keyword_table(&RARITIES)?,
            schools: keyword_table(&SCHOOLS)?,
            mechanics: keyword_table(&MECHANICS)?,
            races: keyword_table(&RACES)?,
            colliding,
        };
        Ok((cx, rows))
    }

    /// 规则表的键：同 tableId 的几张不是同一张卡（英文名不同）时按精确 id 分开登记。
    fn rule_key(&self, id: Option<&JsValue>) -> String {
        let id = to_js_string(id);
        if self.colliding.contains(&id) {
            id
        } else {
            table_id(&id).to_string()
        }
    }
}

fn keyword_table(entries: &[(&str, &'static str)]) -> crate::Result<Vec<(Regex, &'static str)>> {
    entries
        .iter()
        .map(|(k, v)| -> crate::Result<(Regex, &'static str)> {
            Ok((js_regex(&format!(r"\b{k}\b"), "i")?, *v))
        })
        .collect()
}

/// 复刻标注（「[CORE 2024] Cheat Death」）不算改名：去掉再比。
fn norm_name(name: Option<&JsValue>, re: &Re) -> crate::Result<String> {
    let raw = if truthy(name) {
        to_js_string(name)
    } else {
        String::new()
    };
    let stripped = re.replace_first(r"^\s*\[[^\]]*\]\s*", "", &raw, "")?;
    Ok(js_trim(&stripped).to_lowercase())
}

type IdName = (Option<JsValue>, Option<JsValue>);

/// 剥前缀合表前核对「同 tableId 两边同名」，返回 idCollisions 行与要按精确 id 登记的卡。
fn id_collisions(cards: &[JsValue], re: &Re) -> crate::Result<(Vec<JsValue>, HashSet<String>)> {
    let mut by_table: OrderedMap<OrderedMap<IdName>> = OrderedMap::new();
    for card in cards {
        if !truthy(card.get("collectible")) || is_str(card.get("set"), "BATTLEGROUNDS") {
            continue;
        }
        let id = to_js_string(card.get("id"));
        let tid = table_id(&id).to_string();
        by_table
            .get_or_insert_with(&tid, OrderedMap::new)
            .insert(id, (card.get("id").cloned(), card.get("name").cloned()));
    }
    let mut rows = Vec::new();
    let mut colliding = HashSet::new();
    for (tid, by_id) in by_table.iter() {
        let mut names = HashSet::new();
        for (_, (_, name)) in by_id.iter() {
            names.insert(norm_name(name.as_ref(), re)?);
        }
        if names.len() > 1 {
            let cards: Vec<JsValue> = by_id
                .iter()
                .map(|(_, (id, name))| obj(vec![("id", id.clone()), ("name", name.clone())]))
                .collect();
            rows.push(obj(vec![
                ("tableId", Some(js_str(tid))),
                ("cards", Some(JsValue::Array(cards))),
            ]));
            for key in by_id.keys() {
                colliding.insert(key.to_string());
            }
        }
    }
    Ok((rows, colliding))
}

/// 过滤器自相矛盾（race 只对随从、spellSchool 只对法术有意义）：快照上恒空，不入表。
fn is_contradictory(f: &JsValue) -> bool {
    let JsValue::Object(o) = f else {
        return false;
    };
    if matches!(o.get("any"), Some(JsValue::Array(any)) if any.iter().any(is_contradictory)) {
        return true;
    }
    if matches!(o.get("branches"), Some(JsValue::Array(branches))
        if branches.iter().any(|b| b.get("filter").is_some_and(is_contradictory)))
    {
        return true;
    }
    if truthy(o.get("race")) && is_str(o.get("type"), "SPELL") {
        return true;
    }
    truthy(o.get("spellSchool"))
        && ["MINION", "WEAPON", "HERO"]
            .iter()
            .any(|t| is_str(o.get("type"), t))
}

fn same_filter(a: &JsValue, b: &JsValue) -> bool {
    stringify(a, "") == stringify(b, "")
}

/// 收藏池的发现、随机获得和随机召唤排除来源。已有实体与直接施放沿用各自的池口径。
fn with_self_policy(mut filter: JsObject, kind: Kind) -> JsObject {
    let existing_entities = [
        "deck",
        "oppDeck",
        "hand",
        "died",
        "played",
        "discarded",
        "cast",
    ]
    .iter()
    .any(|source| is_str(filter.get("source"), source));
    if kind == Kind::RandomCast || (kind != Kind::Discover && existing_entities) {
        filter.set("excludeSelf", JsValue::Bool(false));
    }
    if kind == Kind::Class
        || (kind == Kind::RandomSummon && truthy(filter.get("classOnly")) && !existing_entities)
    {
        filter.set("noClassFallback", JsValue::Bool(true));
    }
    filter
}

fn branch_label(filter: &JsObject) -> String {
    if is_str(filter.get("mechanic"), "SECRET") {
        return "secret".to_string();
    }
    if truthy(filter.get("race")) {
        return to_js_string(filter.get("race")).to_lowercase();
    }
    if is_str(filter.get("type"), "MINION") {
        return "minion".to_string();
    }
    if is_str(filter.get("type"), "SPELL") {
        return "spell".to_string();
    }
    if matches!(filter.get("types"), Some(JsValue::Array(t)) if t.len() == 1 && is_str(t.first(), "WEAPON"))
    {
        return "weapon".to_string();
    }
    "card".to_string()
}

fn extract_clauses(cx: &Cx, text: &str) -> crate::Result<Vec<Clause>> {
    let re = &cx.re;
    // 「Get N random cards (from your opponent's class)」的括号写法优先于泛化的 Get 子句，
    // 同一起点只取一条（Burgle 不能同时解析成两条不同的池而被判 multi-pool）
    let special = re.all_matches(r"\bGet \d+ random cards? \(([^)]+)\)", "i", text)?;
    let taken: HashSet<usize> = special.iter().map(|(start, _)| *start).collect();
    let mut found: Vec<Vec<String>> = special.into_iter().map(|(_, g)| g).collect();
    for src in CLAUSES {
        for (start, groups) in re.all_matches(src, "i", text)? {
            if !taken.contains(&start) {
                found.push(groups);
            }
        }
    }
    let mut clauses = Vec::with_capacity(found.len());
    for groups in &found {
        let full = group(groups, 0);
        let summons = re.test("^Summon", "i", full)?;
        let kind = if re.test("^Discover", "i", full)? {
            Kind::Discover
        } else if summons {
            Kind::RandomSummon
        } else if re.test("^Cast", "i", full)? {
            Kind::RandomCast
        } else if re.test("from your class", "i", full)? {
            Kind::Class
        } else {
            Kind::Random
        };
        clauses.push(Clause {
            kind,
            body: js_trim(group(groups, 1)).to_string(),
        });
    }
    Ok(clauses)
}

/// 发现结果是否直接召唤上场。
fn discovers_to_summon(cx: &Cx, text: &str) -> crate::Result<bool> {
    for src in DISCOVER_THEN_SUMMON {
        if cx.re.test(src, "i", text)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 标记直接上场的随机 / 发现随从池，由运行时应用巨型和休眠禁配（`card-support-questions.md` Q8、Q24）。
/// 只标记收藏源（没有 `source`）；牌库 / 手牌 / 墓地等对局内集合按已有实体召唤。
fn apply_summon_policy(filter: &mut JsValue) {
    let JsValue::Object(o) = filter else {
        return;
    };
    if truthy(o.get("source")) {
        return;
    }
    let minion = is_str(o.get("type"), "MINION")
        || matches!(o.get("any"), Some(JsValue::Array(subs))
            if !subs.is_empty() && subs.iter().all(|s| is_str(s.get("type"), "MINION")));
    if minion {
        o.set("randomToBoard", JsValue::Bool(true));
    }
}

fn parse_body(cx: &Cx, body: &str, kind: Kind) -> crate::Result<Parsed> {
    let re = &cx.re;
    let mut s = re.replace_all(r"\bto your hand\b", "i", body, " ")?;
    s = re.replace_all(r"\bto teach it\b", "i", &s, " ")?;
    s = re.replace_first(
        r"\band (?:summon|cast|give|it|they|them|add|discover)\b[\s\S]*$",
        "i",
        &s,
        " ",
    )?;
    s = js_trim(&collapse_ws(&s)).to_string();

    if re.test(r"\bbasic\b", "i", &s)? {
        return Ok(Parsed::Skip("basic-set".to_string()));
    }
    let both = format!("{s} {body}");
    if re.test(r"\bopponent", "i", &both)? && !re.test(r"opponent's (?:class|deck)", "i", &both)? {
        return Ok(Parsed::Skip("opponent-other".to_string()));
    }
    for src in SKIP_RE {
        if re.test(src, "i", &s)? || re.test(src, "i", body)? {
            return Ok(Parsed::Skip(src.to_string()));
        }
    }

    let mut filter = JsObject::new();
    source_scope(re, &both, &mut filter)?;
    for src in STRIP_CONTEXT {
        s = re.replace_all(src, "i", &s, " ")?;
    }
    s = js_trim(&collapse_ws(&s)).to_string();

    if s.contains(", ") && !re.test(TRIO_LIST, "i", &s)? {
        return or_list(cx, &s, kind, filter);
    }
    if kind.is_any_class_random() {
        filter.set("anyClass", JsValue::Bool(true));
    }
    if kind == Kind::Class || re.test(r"\bfrom your class\b", "i", &s)? {
        filter.set("classOnly", JsValue::Bool(true));
        filter.remove("anyClass");
        s = js_trim(&re.replace_all(r"\bfrom your class\b", "i", &s, " ")?).to_string();
    }
    if re.test(r"\bfrom any class\b", "i", &s)? {
        filter.set("anyClass", JsValue::Bool(true));
        filter.remove("classOnly");
        s = js_trim(&re.replace_all(r"\bfrom any class\b", "i", &s, " ")?).to_string();
    }
    if let Some(groups) = re.first_match(TRIO, "i", &s)? {
        // 「猎人、圣骑士或战士牌」只限职业，不限类型（见 [`default_type`]）
        filter.set(
            "poolClasses",
            JsValue::Array(vec![
                class_of(group(&groups, 1)),
                class_of(group(&groups, 2)),
                class_of(group(&groups, 3)),
            ]),
        );
        filter.remove("anyClass");
        filter.remove("classOnly");
        return Ok(Parsed::Filter(with_self_policy(filter, kind)));
    }
    one_class(re, &mut s, &mut filter)?;
    cost_filter(re, &s, &mut filter)?;
    if re.test(r"\bspell damage\b", "i", &s)? {
        filter.set("mechanic", js_str("SPELLPOWER"));
        filter.set("type", js_str("MINION"));
        s = re.replace_all(r"\bspell damage\b", "i", &s, " ")?;
    }
    keyword_filters(cx, &s, &mut filter)?;
    let plain_card = default_type(re, &s, &mut filter)?;

    // 任何残词都说明子句没被完整理解
    let leftover = leftover_words(re, &s)?;
    if !leftover.is_empty() {
        return Ok(Parsed::Skip(format!("leftover:{leftover}")));
    }
    // 「Discover a card.」理解完了就是空过滤器（本职业或中立的任意牌），不算没理解
    if filter.is_empty() && !plain_card {
        return Ok(Parsed::Skip("empty-filter".to_string()));
    }
    Ok(Parsed::Filter(with_self_policy(filter, kind)))
}

fn source_scope(re: &Re, both: &str, filter: &mut JsObject) -> crate::Result<()> {
    if re.test(r"\bfrom your deck\b|\bin your deck\b", "i", both)? {
        filter.set("source", js_str("deck"));
    } else if re.test(r"\bfrom your hand\b|\bin your hand\b", "i", both)? {
        filter.set("source", js_str("hand"));
    } else if re.test("opponent's deck", "i", both)? {
        filter.set("source", js_str("oppDeck"));
    } else if re.test("opponent's class", "i", both)? {
        filter.set("source", js_str("oppClass"));
        filter.set("classOnly", JsValue::Bool(true));
    } else if re.test(r"\bthat died\b", "i", both)? {
        filter.set("source", js_str("died"));
    }
    if re.test(
        r"\banother class\b|\bother class(?:es)?\b|\bfrom another class\b|\bdifferent class",
        "i",
        both,
    )? {
        filter.set("excludePlayerClass", JsValue::Bool(true));
    }
    Ok(())
}

/// 「a Beast, Secret , or weapon」按逗号 / or 切开，每段各自解析成子过滤器（`any`）。
fn or_list(cx: &Cx, s: &str, kind: Kind, mut filter: JsObject) -> crate::Result<Parsed> {
    let split = cx.re.get(r"\s*,\s*|\s+or\s+", "i")?;
    let prefix = cx.re.get(r"^(?:or\s+)?(?:a |an |Discover )?", "i")?;
    let parts: Vec<String> = split
        .split(s)
        .map(|p| js_trim(&prefix.replace(p, "")).to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return Ok(Parsed::Skip("or-list".to_string()));
    }
    let mut subs = Vec::with_capacity(parts.len());
    for part in &parts {
        match parse_body(cx, part, kind)? {
            Parsed::Filter(mut child) => {
                child.remove("source");
                child.remove("excludePlayerClass");
                subs.push(JsValue::Object(child));
            }
            Parsed::Skip(_) => return Ok(Parsed::Skip("or-list".to_string())),
        }
    }
    filter.set("any", JsValue::Array(subs));
    if kind.is_any_class_random() {
        filter.set("anyClass", JsValue::Bool(true));
    }
    Ok(Parsed::Filter(with_self_policy(filter, kind)))
}

fn one_class(re: &Re, s: &mut String, filter: &mut JsObject) -> crate::Result<()> {
    let Some(groups) = re.first_match(ONE_CLASS, "i", s.as_str())? else {
        return Ok(());
    };
    filter.set(
        "poolClasses",
        JsValue::Array(vec![class_of(group(&groups, 1))]),
    );
    let noun = group(&groups, 2).to_lowercase();
    if noun.starts_with("minion") {
        filter.set("type", js_str("MINION"));
    } else if noun.starts_with("spell") {
        filter.set("type", js_str("SPELL"));
    } else if noun.starts_with("weapon") {
        filter.set("types", str_array(&["WEAPON"]));
    } else if noun.starts_with("secret") {
        filter.set("type", js_str("SPELL"));
        filter.set("mechanic", js_str("SECRET"));
    }
    // 「X cards」：职业牌不限类型（见 [`default_type`]）
    filter.remove("anyClass");
    filter.remove("classOnly");
    let replaced = s.replacen(group(&groups, 0), " ", 1);
    *s = js_trim(&replaced).to_string();
    Ok(())
}

fn cost_filter(re: &Re, s: &str, filter: &mut JsObject) -> crate::Result<()> {
    let exact = re.first_match(r"\b(\d+)-Cost\b", "i", s)?;
    let at_most = re.first_match(r"\b(?:that )?costs? \(?(\d+)\)? or less\b", "i", s)?;
    let at_least = re.first_match(r"\b(?:that )?costs? \(?(\d+)\)? or more\b", "i", s)?;
    let equal = re.first_match(r"\bthat costs \(?(\d+)\)?\b", "i", s)?;
    let (key, groups) = match (exact, at_most, at_least, equal) {
        (Some(g), _, _, _) => ("cost", g),
        (None, Some(g), _, _) => ("maxCost", g),
        (None, None, Some(g), _) => ("minCost", g),
        (None, None, None, Some(g)) => ("cost", g),
        (None, None, None, None) => return Ok(()),
    };
    let n = group(&groups, 1).parse::<f64>().unwrap_or(f64::NAN);
    filter.set(key, JsValue::Number(n));
    Ok(())
}

fn keyword_filters(cx: &Cx, s: &str, filter: &mut JsObject) -> crate::Result<()> {
    for (rx, value) in &cx.rarities {
        if rx.is_match(s) {
            filter.set("rarity", js_str(value));
        }
    }
    for (rx, value) in &cx.schools {
        if rx.is_match(s) {
            filter.set("spellSchool", js_str(value));
        }
    }
    for (rx, value) in &cx.mechanics {
        if truthy(filter.get("mechanic")) {
            continue;
        }
        if rx.is_match(s) {
            filter.set("mechanic", js_str(value));
        }
    }
    for (rx, value) in &cx.races {
        if rx.is_match(s) {
            filter.set("race", js_str(value));
        }
    }
    if cx.re.test(r"\bsecrets?\b", "i", s)? && !truthy(filter.get("mechanic")) {
        filter.set("mechanic", js_str("SECRET"));
    }
    Ok(())
}

/// 子句的类型词：写明「随从 / 法术 / 武器 / 地标」的限类型；只写「牌」（card）的**不写 `types`**，返回 `true`。
///
/// 以前只写「牌」会补 `types: [MINION, SPELL, WEAPON]`，把地标 / 英雄牌排在候选外（`genPool.json` 里 68 条池）。
/// Firestone 19.3.2 的候选基池
/// 不按卡牌类型过滤，地标 / 英雄牌只要可收藏且赛制合法就在池里，只有卡模块显式写
/// `hasCorrectType` 才限类型；卡文只写「牌」的卡模块都没有这个谓词（`card-support-questions.md` Q8）。
fn default_type(re: &Re, s: &str, filter: &mut JsObject) -> crate::Result<bool> {
    let mut plain_card = false;
    if !truthy(filter.get("type")) && !truthy(filter.get("types")) {
        if re.test(r"\bminions?\b", "i", s)? {
            filter.set("type", js_str("MINION"));
        } else if re.test(r"\bspells?\b", "i", s)? {
            filter.set("type", js_str("SPELL"));
        } else if re.test(r"\bweapons?\b", "i", s)? {
            filter.set("types", str_array(&["WEAPON"]));
        } else if re.test(r"\blocations?\b", "i", s)? {
            filter.set("types", str_array(&["LOCATION"]));
        } else if re.test(r"\bcards?\b", "i", s)? {
            plain_card = true;
        }
    }
    if is_str(filter.get("mechanic"), "SECRET") && !truthy(filter.get("type")) {
        filter.set("type", js_str("SPELL"));
    }
    if truthy(filter.get("spellSchool")) && !truthy(filter.get("type")) {
        filter.set("type", js_str("SPELL"));
    }
    if truthy(filter.get("race")) && !truthy(filter.get("type")) {
        filter.set("type", js_str("MINION"));
    }
    if is_str(filter.get("source"), "oppClass") {
        filter.remove("anyClass");
        filter.set("classOnly", JsValue::Bool(true));
    }
    if truthy(filter.get("excludePlayerClass")) {
        filter.remove("anyClass");
    }
    Ok(plain_card)
}

fn leftover_words(re: &Re, s: &str) -> crate::Result<String> {
    let mut rest = s.to_string();
    for src in LEFTOVER {
        rest = re.replace_all(src, "i", &rest, " ")?;
    }
    rest = re.replace_all("[(),]", "", &rest, " ")?;
    Ok(js_trim(&collapse_ws(&rest)).to_string())
}

struct MatchedRow {
    id: Option<JsValue>,
    name: Option<JsValue>,
    filter: JsValue,
    text: String,
    set: Option<JsValue>,
}

impl MatchedRow {
    fn to_value(&self) -> JsValue {
        obj(vec![
            ("id", self.id.clone()),
            ("name", self.name.clone()),
            ("filter", Some(self.filter.clone())),
            ("text", Some(js_str(&self.text))),
            ("set", self.set.clone()),
        ])
    }
}

struct SkipRow {
    id: Option<JsValue>,
    name: Option<JsValue>,
    reason: String,
    text: String,
}

impl SkipRow {
    fn to_value(&self) -> JsValue {
        obj(vec![
            ("id", self.id.clone()),
            ("name", self.name.clone()),
            ("reason", Some(js_str(&self.reason))),
            ("text", Some(js_str(&self.text))),
        ])
    }
}

#[derive(Default)]
struct Scan {
    matched: OrderedMap<MatchedRow>,
    skipped: Vec<SkipRow>,
    conflicts: Vec<JsValue>,
}

impl Scan {
    fn skip(&mut self, card: &JsValue, reason: &str, text: &str) {
        self.skipped.push(SkipRow {
            id: card.get("id").cloned(),
            name: card.get("name").cloned(),
            reason: reason.to_string(),
            text: text.to_string(),
        });
    }

    fn add_match(&mut self, key: String, card: &JsValue, filter: JsValue, text: &str) {
        self.matched.insert(
            key,
            MatchedRow {
                id: card.get("id").cloned(),
                name: card.get("name").cloned(),
                filter,
                text: text.to_string(),
                set: card.get("set").cloned(),
            },
        );
    }
}

fn scan_card(cx: &Cx, card: &JsValue, scan: &mut Scan) -> crate::Result<()> {
    if !truthy(card.get("collectible")) || is_str(card.get("set"), "BATTLEGROUNDS") {
        return Ok(());
    }
    let re = &cx.re;
    let text = clean_card_text(card.get("text"));
    if !re.test(r"\b(Discover|random)\b", "i", &text)? && !re.test("from your class", "i", &text)? {
        return Ok(());
    }
    if re.test(r"\bchoose one\b", "i", &text)? && scan_choose_one(cx, card, &text, scan)? {
        return Ok(());
    }
    let clauses = extract_clauses(cx, &text)?;
    if clauses.is_empty() {
        if re.test(r"\bDiscover\b", "i", &text)? || re.test(r"\brandom\b", "i", &text)? {
            scan.skip(card, "no-clause", &text);
        }
        return Ok(());
    }
    let discover_summon = discovers_to_summon(cx, &text)?;
    let mut filters = Vec::with_capacity(clauses.len());
    for clause in &clauses {
        match parse_body(cx, &clause.body, clause.kind)? {
            Parsed::Skip(reason) => {
                scan.skip(card, &reason, &text);
                return Ok(());
            }
            Parsed::Filter(filter) => {
                let mut filter = JsValue::Object(filter);
                if clause.kind == Kind::RandomSummon
                    || (clause.kind == Kind::Discover && discover_summon)
                {
                    apply_summon_policy(&mut filter);
                }
                filters.push(filter);
            }
        }
    }
    let Some(first) = filters.first() else {
        return Ok(());
    };
    if filters.len() > 1 && !filters.iter().all(|f| same_filter(f, first)) {
        scan.skip(card, "multi-pool", &text);
        return Ok(());
    }
    let chosen = first.clone();
    if is_contradictory(&chosen) {
        scan.skip(card, "contradictory", &text);
        return Ok(());
    }
    let key = cx.rule_key(card.get("id"));
    match scan.matched.get(&key) {
        Some(prev) if !same_filter(&prev.filter, &chosen) => {
            let a = prev.to_value();
            let b = obj(vec![
                ("id", card.get("id").cloned()),
                ("name", card.get("name").cloned()),
                ("filter", Some(chosen)),
                ("text", Some(js_str(&text))),
            ]);
            scan.conflicts.push(obj(vec![
                ("id", Some(JsValue::String(key))),
                ("a", Some(a)),
                ("b", Some(b)),
            ]));
        }
        Some(_) => {}
        None => {
            scan.add_match(key, card, chosen, &text);
        }
    }
    Ok(())
}

/// Choose One 双池：至少两条 Discover 子句各自解析成功时记成 `{ branches }`；返回是否已处理。
fn scan_choose_one(cx: &Cx, card: &JsValue, text: &str, scan: &mut Scan) -> crate::Result<bool> {
    let ds = cx
        .re
        .all_matches(r"\bDiscover (?:a |an )?([^.!;]+)", "i", text)?;
    if ds.len() < 2 {
        return Ok(false);
    }
    let mut branches: Vec<(String, JsObject)> = Vec::new();
    for (_, groups) in &ds {
        if let Parsed::Filter(filter) = parse_body(cx, group(groups, 1), Kind::Discover)? {
            branches.push((branch_label(&filter), filter));
        }
    }
    if branches.len() < 2 {
        return Ok(false);
    }
    // 两支同名（EDR_872 生命火花：法师法术 / 德鲁伊法术都判成 spell）时按单一职业区分
    let duplicated = {
        let labels: HashSet<&str> = branches.iter().map(|(l, _)| l.as_str()).collect();
        labels.len() != branches.len()
    };
    if duplicated {
        for (label, filter) in &mut branches {
            let only = match filter.get("poolClasses") {
                Some(JsValue::Array(classes)) if classes.len() == 1 => classes.first(),
                _ => None,
            };
            if let Some(class) = only {
                *label = to_js_string(Some(class)).to_lowercase();
            }
        }
    }
    let values: Vec<JsValue> = branches
        .into_iter()
        .map(|(label, filter)| {
            obj(vec![
                ("label", Some(JsValue::String(label))),
                ("filter", Some(JsValue::Object(filter))),
            ])
        })
        .collect();
    let filter = obj(vec![("branches", Some(JsValue::Array(values)))]);
    if is_contradictory(&filter) {
        scan.skip(card, "contradictory", text);
        return Ok(true);
    }
    let key = cx.rule_key(card.get("id"));
    if !scan.matched.contains(&key) {
        scan.add_match(key, card, filter, text);
    }
    Ok(true)
}

/// 同一张卡（同 tableId、同名）一版解析成功、另一版 skip——规则照写，记 conflict 待人工核对。
fn add_parsed_vs_skipped(cx: &Cx, scan: &mut Scan) {
    let mut first_skip: OrderedMap<usize> = OrderedMap::new();
    for (i, row) in scan.skipped.iter().enumerate() {
        let key = cx.rule_key(row.id.as_ref());
        if !first_skip.contains(&key) {
            first_skip.insert(key, i);
        }
    }
    let mut extra = Vec::new();
    for (key, row) in scan.matched.iter() {
        if let Some(&i) = first_skip.get(key) {
            extra.push(obj(vec![
                ("id", Some(js_str(key))),
                ("reason", Some(js_str("parsed-vs-skipped"))),
                ("a", Some(row.to_value())),
                ("b", Some(scan.skipped[i].to_value())),
            ]));
        }
    }
    scan.conflicts.extend(extra);
}

fn skip_reasons(skipped: &[SkipRow]) -> JsValue {
    let mut counts: OrderedMap<usize> = OrderedMap::new();
    for row in skipped {
        *counts.get_or_insert_with(&row.reason, || 0) += 1;
    }
    let mut pairs: Vec<(&str, usize)> = counts.iter().map(|(k, v)| (k, *v)).collect();
    // Array.prototype.sort 稳定，按次数降序
    pairs.sort_by_key(|a| std::cmp::Reverse(a.1));
    JsValue::Array(
        pairs
            .into_iter()
            .map(|(k, n)| JsValue::Array(vec![js_str(k), count(n)]))
            .collect(),
    )
}

/// 现有表的旧生成段（`generated.rules`）供 diff 报表：没有就是空表。
fn previous_generated(existing: &JsValue) -> OrderedMap<JsValue> {
    let mut prev = OrderedMap::new();
    let Some(rules) = existing.get("generated").and_then(|g| g.get("rules")) else {
        return prev;
    };
    for (id, filter) in json::entries(rules) {
        prev.insert(id, filter.clone());
    }
    prev
}

type DiffRows = (Vec<JsValue>, Vec<JsValue>, Vec<JsValue>);

/// 新生成段（`rows`，[`split_overridden`] 已按 id 排序并剔除手写段 id）与旧生成段的 diff。
/// 旧生成段里有、这次不写的 id 记 `removed`——包括此后被手写段覆盖的那些（重跑确实会把它们从生成段删掉）。
fn diff_rows(rows: &[(&str, &MatchedRow)], previous: &OrderedMap<JsValue>) -> DiffRows {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (id, row) in rows {
        match previous.get(id) {
            None => added.push(obj(vec![
                ("id", Some(js_str(id))),
                ("name", row.name.clone()),
                ("filter", Some(row.filter.clone())),
            ])),
            Some(old) if !same_filter(old, &row.filter) => changed.push(obj(vec![
                ("id", Some(js_str(id))),
                ("name", row.name.clone()),
                ("before", Some(old.clone())),
                ("after", Some(row.filter.clone())),
            ])),
            Some(_) => {}
        }
    }
    let kept: HashSet<&str> = rows.iter().map(|(id, _)| *id).collect();
    let mut prev_keys: Vec<&str> = previous.keys().collect();
    prev_keys.sort_by(|a, b| node::js_cmp(a, b));
    for id in prev_keys {
        if !kept.contains(id) {
            removed.push(obj(vec![
                ("id", Some(js_str(id))),
                ("name", Some(js_str(id))),
            ]));
        }
    }
    (added, removed, changed)
}

#[cfg(test)]
mod tests {
    use super::{clean_card_text, table_id, Cx, Kind, Parsed};
    use crate::jscompat::json::{parse, stringify, to_js_string, JsValue};

    #[test]
    fn card_text_cleanup_matches_js() {
        let text = JsValue::String("[x]<b>Battlecry:</b> Add a&nbsp;random\n<>Beast.".into());
        assert_eq!(
            clean_card_text(Some(&text)),
            "Battlecry: Add a random <>Beast."
        );
        assert_eq!(table_id("core_EX1_001"), "EX1_001");
        assert_eq!(table_id("VAN_CS2_029"), "CS2_029");
    }

    #[test]
    fn parse_body_reads_simple_pools() {
        let (cx, _) = Cx::new(&[]).unwrap();
        let Parsed::Filter(f) = super::parse_body(&cx, "random Beast", Kind::Random).unwrap()
        else {
            panic!("应解析成功");
        };
        assert_eq!(
            stringify(&JsValue::Object(f), ""),
            r#"{"anyClass":true,"race":"BEAST","type":"MINION"}"#
        );
        let Parsed::Skip(reason) =
            super::parse_body(&cx, "copy of a minion", Kind::Discover).unwrap()
        else {
            panic!("应跳过");
        };
        assert_eq!(reason, r"\bcopy of\b");
    }

    /// 卡文只写「牌」（card）的池不写 `types`——Firestone 19.3.2 的候选基池
    /// 不按卡牌类型过滤，地标 / 英雄牌也在候选里；
    /// 写明「随从 / 法术 / 武器」的照旧限类型。光秃秃的「Discover a card.」是空过滤器（本职业或中立的任意牌），
    /// 不再当「没理解」跳过；真正什么都没认出来的子句照旧 `empty-filter`。
    #[test]
    fn plain_card_pools_do_not_narrow_types() {
        let (cx, _) = Cx::new(&[]).unwrap();
        let parsed = |body: &str, kind: Kind| match super::parse_body(&cx, body, kind).unwrap() {
            Parsed::Filter(f) => stringify(&JsValue::Object(f), ""),
            Parsed::Skip(reason) => format!("skip:{reason}"),
        };
        // 只写「牌」：职业牌 / 三职业牌 / 费用 / 机制 / 对手职业 / 其他职业 / 「发现一张牌」
        assert_eq!(
            parsed("Paladin card", Kind::Random),
            r#"{"poolClasses":["PALADIN"]}"#
        );
        assert_eq!(
            parsed("Hunter, Paladin, or Warrior card", Kind::Discover),
            r#"{"poolClasses":["HUNTER","PALADIN","WARRIOR"]}"#
        );
        assert_eq!(parsed("1-Cost card", Kind::Discover), r#"{"cost":1}"#);
        assert_eq!(
            parsed("Deathrattle card", Kind::Discover),
            r#"{"mechanic":"DEATHRATTLE"}"#
        );
        assert_eq!(
            parsed("card (from your opponent's class)", Kind::Random),
            r#"{"source":"oppClass","classOnly":true}"#
        );
        assert_eq!(
            parsed("card from another class", Kind::Random),
            r#"{"excludePlayerClass":true}"#
        );
        assert_eq!(parsed("card", Kind::Discover), "{}");
        assert_eq!(parsed("card", Kind::Random), r#"{"anyClass":true}"#);
        // 写明类型的照旧限类型
        assert_eq!(
            parsed("Paladin minion", Kind::Random),
            r#"{"poolClasses":["PALADIN"],"type":"MINION"}"#
        );
        assert_eq!(
            parsed("Hunter spell", Kind::Discover),
            r#"{"poolClasses":["HUNTER"],"type":"SPELL"}"#
        );
        assert_eq!(parsed("weapon", Kind::Discover), r#"{"types":["WEAPON"]}"#);
        assert_eq!(
            parsed("1-Cost minion", Kind::Discover),
            r#"{"cost":1,"type":"MINION"}"#
        );
        // 什么都没认出来的子句仍然跳过
        assert_eq!(parsed("collectible", Kind::Discover), "skip:empty-filter");
        // 整张卡：矮人考古学家「Discover a card. Reduce its Cost by (1).」进表，过滤器为空
        let mut scan = super::Scan::default();
        let card = parse(
            r#"{"id":"ULD_309","name":"Dwarven Archaeologist","collectible":true,"set":"ULDUM","text":"<b>Battlecry:</b> <b>Discover</b> a card. Reduce its Cost by (1)."}"#,
        )
        .unwrap();
        super::scan_card(&cx, &card, &mut scan).unwrap();
        assert_eq!(
            scan.matched
                .get("ULD_309")
                .map(|row| stringify(&row.filter, "")),
            Some("{}".to_string())
        );
        assert_eq!(scan.skipped.len(), 0, "不该再记 empty-filter");
    }

    #[test]
    fn generated_self_policy_follows_the_effect_and_collection_source() {
        let (cx, _) = Cx::new(&[]).unwrap();
        for (text, allows_self, blocks_class_fallback) in [
            (
                "Battlecry: Add a random Mage spell to your hand.",
                false,
                false,
            ),
            (
                "Deathrattle: Get a random card (from your opponent's class).",
                false,
                false,
            ),
            ("Get a random spell from your class.", false, true),
            ("Discover a Beast. Summon it.", false, false),
            ("Deathrattle: Summon a random Taunt minion.", false, false),
            ("Summon a random minion from your class.", false, true),
            ("Summon a random minion from your deck.", true, false),
            ("Cast a random spell from your class.", true, false),
            (
                "Add a random minion from your deck to your hand.",
                true,
                false,
            ),
        ] {
            let clauses = super::extract_clauses(&cx, text).unwrap();
            assert_eq!(clauses.len(), 1, "{text}");
            let clause = &clauses[0];
            let Parsed::Filter(filter) = super::parse_body(&cx, &clause.body, clause.kind).unwrap()
            else {
                panic!("expected a filter for {text}");
            };
            assert_eq!(
                filter.get("excludeSelf") == Some(&JsValue::Bool(false)),
                allows_self,
                "{text}"
            );
            assert_eq!(
                filter.get("noClassFallback") == Some(&JsValue::Bool(true)),
                blocks_class_fallback,
                "{text}"
            );
        }
    }

    /// 生成段的巨型禁配口径：`Summon … random` 与「发现后召唤」的收藏源随从池带
    /// `randomToBoard`；进手 / 进牌库的随机生成、牌库来源的召唤不带。
    #[test]
    fn summon_into_play_rules_exclude_colossal() {
        let (cx, _) = Cx::new(&[]).unwrap();
        let scanned = |id: &str, text: &str| {
            let mut scan = super::Scan::default();
            let card = crate::jscompat::json::parse(&format!(
                r#"{{"id":"{id}","name":"{id}","collectible":true,"set":"X","text":"{text}"}}"#
            ))
            .unwrap();
            super::scan_card(&cx, &card, &mut scan).unwrap();
            scan.matched
                .get(id)
                .map(|row| stringify(&row.filter, ""))
                .unwrap_or_default()
        };
        assert_eq!(
            scanned("SCH_711", "Deathrattle: Summon a random 7-Cost minion."),
            r#"{"anyClass":true,"cost":7,"type":"MINION","randomToBoard":true}"#
        );
        assert_eq!(
            scanned(
                "UNG_854",
                "Discover a minion that costs (8) or more. Summon it."
            ),
            r#"{"minCost":8,"type":"MINION","randomToBoard":true}"#
        );
        // 进手的随机生成可以出巨型（官方 28.0.2 许愿井）
        assert_eq!(
            scanned("WW_415", "Add a random 8-Cost minion to your hand."),
            r#"{"anyClass":true,"cost":8,"type":"MINION"}"#
        );
        // 牌库来源：召唤的就是牌库里的那张，不裁巨型
        assert_eq!(
            scanned("DECK", "Summon a random minion from your deck."),
            r#"{"source":"deck","anyClass":true,"type":"MINION","excludeSelf":false}"#
        );
        // 进手和上场的巨型限制不同，需要各自的分支。
        assert_eq!(
            scanned(
                "MIXED",
                "Add a random Beast to your hand. Summon a random Beast."
            ),
            ""
        );
    }

    /// 报表 diff 与写表共用「手写段已有的 id 不进生成段」的判定：被手写段覆盖的 id 不记
    /// added / changed、只进 overridden 列表；旧生成段里还留着的那条记 removed（重跑确实会把它删掉）。
    /// 现有表读不出就报错停下（以前坏 JSON 也当空表，重跑会把手写段写没）；不存在才按空表。
    #[test]
    fn read_existing_refuses_a_corrupt_table_but_accepts_a_missing_one() {
        let dir = std::env::temp_dir().join(format!("hm-genpool-h159-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("missing.json");
        let empty = super::read_existing(&missing).expect("不存在的表按空对象");
        assert!(super::manual_rule_ids(&empty).is_empty());
        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, b"{\"manual\": {\"rules\": {\"X_1\": ").unwrap();
        let err = super::read_existing(&corrupt).expect_err("坏 JSON 必须报错");
        assert!(err.to_string().contains("不是合法 JSON"), "{err}");
        let good = dir.join("good.json");
        std::fs::write(
            &good,
            br#"{"manual": {"rules": {"X_1": {"type": "SPELL"}}}}"#,
        )
        .unwrap();
        let table = super::read_existing(&good).unwrap();
        assert!(super::manual_rule_ids(&table).contains("X_1"));
        // 读错（不是 NotFound：路径是个目录）同样报错，不当空表
        let err = super::read_existing(&dir).expect_err("读错必须报错");
        assert!(!err.to_string().contains("不是合法 JSON"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_overrides_stay_out_of_the_diff() {
        let mut scan = super::Scan::default();
        let filter =
            |race: &str| parse(&format!(r#"{{"race":"{race}","type":"MINION"}}"#)).unwrap();
        for (id, race) in [
            ("AAA_001", "BEAST"),  // 手写段已有、旧生成段没有：修前每次都记 added
            ("BBB_002", "DRAGON"), // 手写段已有、旧生成段还留着旧口径：修前记 changed
            ("CCC_003", "MURLOC"), // 只在生成段、过滤器没变
            ("DDD_004", "PIRATE"), // 新规则：真正的 added
        ] {
            let card = parse(&format!(r#"{{"id":"{id}","name":"{id}","set":"X"}}"#)).unwrap();
            scan.add_match(id.to_string(), &card, filter(race), "Discover a minion.");
        }
        let existing = parse(
            r#"{"generated":{"rules":{
                "BBB_002":{"race":"DRAGON","type":"MINION","excludeSelf":false},
                "CCC_003":{"race":"MURLOC","type":"MINION"}}},
            "manual":{"rules":{
                "AAA_001":{"race":"BEAST","type":"MINION","randomToBoard":true},
                "BBB_002":{"race":"DRAGON","type":"MINION","randomToBoard":true}}}}"#,
        )
        .unwrap();
        let manual_ids = super::manual_rule_ids(&existing);
        let (rows, overridden) = super::split_overridden(&scan.matched, &manual_ids);
        assert_eq!(overridden, ["AAA_001", "BBB_002"]);
        let kept: Vec<&str> = rows.iter().map(|(id, _)| *id).collect();
        assert_eq!(kept, ["CCC_003", "DDD_004"]);
        let (added, removed, changed) =
            super::diff_rows(&rows, &super::previous_generated(&existing));
        let ids = |list: &[JsValue]| -> Vec<String> {
            list.iter().map(|r| to_js_string(r.get("id"))).collect()
        };
        assert_eq!(ids(&added), ["DDD_004"]);
        assert!(changed.is_empty(), "{changed:?}");
        assert_eq!(ids(&removed), ["BBB_002"]);
    }
}
