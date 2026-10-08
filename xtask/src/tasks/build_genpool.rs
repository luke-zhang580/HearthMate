//! `scripts/build-genpool.mjs` 的 Rust 移植（批 0 ④，x0-xtask-b）。
//!
//! 从 HearthstoneJSON collectible 扫描可声明式编码的 Discover / 随机生成池：重写
//! `data/rules/genPool.json` 的 generated 段（prettier 排版，与 JS 版逐字节相同），并写报表
//! `build/genpool-report.json`。参数与 JS 版相同：`--cards <file>`（离线夹具）、`--dry-run`、
//! `--out <file>`、`--report <file>`、`--date YYYY-MM-DD`、`--build <gameBuild>`；不给 `--cards`
//! 时经 `curl` 联网拉取（JS 版用 fetch）。合表口径、excludeSelf 口径见 JS 版文件头。
//!
//! 本文件末尾另带 b 包七个任务共用的「JS 语义」工具模块（`json` / `jsre` / `prettier` /
//! `node` / `sha256`），以后可整体挪进 `util.rs`。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use regex::{NoExpand, Regex};

use self::json::{
    is_str, js_str, obj, stringify, to_js_string, truthy, JsObject, JsValue, OrderedMap,
};
use self::jsre::{collapse_ws, js_regex, js_trim};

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

/// JS 版 `SKIP_RE`（全部带 `i`）；命中时 skip 原因写正则源码（`re.source`），所以按 JS 写法原样保存。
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

/// 认出来源 / 职业范围之后，从子句里剥掉的上下文短语（JS 版 parseBody 第二段 replace 链，全部 `gi`）。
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

/// 残词检查前剥掉的已理解词（JS 版 `leftover` 的 replace 链，全部 `gi`；末尾 `[(),]` 另做）。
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

/// extractClauses 的泛化子句（顺序即 JS 版拼接顺序；`Get N random cards (…)` 另行优先）。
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
    let previous = read_previous(&out_path);
    let (added, removed, changed) = diff_rows(&scan.matched, &previous);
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

    if dry_run {
        println!("dry-run：未写表");
        return Ok(ExitCode::SUCCESS);
    }
    write_table(args, &root, &out_path, &source, &verified, &scan)?;
    Ok(ExitCode::SUCCESS)
}

/// 规则表已外置：只重写 generated 段，手写段（manual）与文件头元数据原样保留。
fn write_table(
    args: &[String],
    root: &Path,
    out_path: &Path,
    source: &str,
    verified: &str,
    scan: &Scan,
) -> crate::Result<()> {
    let existing = node::read_text(out_path)
        .ok()
        .and_then(|t| json::parse(&t).ok())
        .unwrap_or_else(|| JsValue::Object(JsObject::new()));
    if matches!(existing, JsValue::Null) {
        return Err("Cannot read properties of null (reading 'gameBuild')".into());
    }
    let mut keys: Vec<&str> = scan.matched.keys().collect();
    keys.sort_by(|a, b| node::js_cmp(a, b));
    let mut rules = JsObject::new();
    for key in keys {
        if let Some(row) = scan.matched.get(key) {
            rules.set(key, row.filter.clone());
        }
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
    // 仓库门禁跑 prettier --check，生成物必须自带仓库格式：输入是 JSON.stringify(next) 的紧凑形态
    let text = prettier::format_json(&next, false, out_path)?;
    fs::write(out_path, text)?;
    println!(
        "wrote {} rules to {}",
        scan.matched.size(),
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

/// 卡文清洗（与 build-rule-fixture.mjs 同口径）：去 `[x]`、HTML 标签、`&nbsp;`，空白折叠后 trim。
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
}

enum Parsed {
    Skip(String),
    Filter(JsObject),
}

struct Clause {
    kind: Kind,
    body: String,
}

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

/// IR-A2-01-r1：剥前缀合表前核对「同 tableId 两边同名」，返回 idCollisions 行与要按精确 id 登记的卡。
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

/// Discover 缺省排除自身；随机生成 / 本职业随机可产生自身 → excludeSelf: false
fn with_self_policy(mut filter: JsObject, kind: Kind) -> JsObject {
    if kind != Kind::Discover {
        filter.set("excludeSelf", JsValue::Bool(false));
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
        let kind = if re.test("^Discover", "i", full)? {
            Kind::Discover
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
    if kind == Kind::Random {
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
        filter.set("types", str_array(&["MINION", "SPELL", "WEAPON"]));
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
    default_type(re, &s, &mut filter)?;

    // 任何残词都说明子句没被完整理解
    let leftover = leftover_words(re, &s)?;
    if !leftover.is_empty() {
        return Ok(Parsed::Skip(format!("leftover:{leftover}")));
    }
    if filter.is_empty() {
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
    if kind == Kind::Random {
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
    } else {
        filter.set("types", str_array(&["MINION", "SPELL", "WEAPON"]));
    }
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

fn default_type(re: &Re, s: &str, filter: &mut JsObject) -> crate::Result<()> {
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
            filter.set("types", str_array(&["MINION", "SPELL", "WEAPON"]));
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
    Ok(())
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
    let mut filters = Vec::with_capacity(clauses.len());
    for clause in &clauses {
        match parse_body(cx, &clause.body, clause.kind)? {
            Parsed::Skip(reason) => {
                scan.skip(card, &reason, &text);
                return Ok(());
            }
            Parsed::Filter(filter) => filters.push(JsValue::Object(filter)),
        }
    }
    let Some(first) = filters.first() else {
        return Ok(());
    };
    if filters.len() > 1 && !filters.iter().all(|f| same_filter(f, first)) {
        scan.skip(card, "multi-pool", &text);
        return Ok(());
    }
    if is_contradictory(first) {
        scan.skip(card, "contradictory", &text);
        return Ok(());
    }
    let key = cx.rule_key(card.get("id"));
    match scan.matched.get(&key) {
        Some(prev) if !same_filter(&prev.filter, first) => {
            let a = prev.to_value();
            let b = obj(vec![
                ("id", card.get("id").cloned()),
                ("name", card.get("name").cloned()),
                ("filter", Some(first.clone())),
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
            let filter = first.clone();
            scan.add_match(key, card, filter, &text);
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
    // 两支同名（EDR_872 生命火花：法师法术 / 德鲁伊法术都判成 spell）时按单一职业区分（IR-A2-07）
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

/// IR-A2-01-r1：同一张卡（同 tableId、同名）一版解析成功、另一版 skip——规则照写，记 conflict 待人工核对。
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

/// 读旧表供 diff 报表：读不到 / 坏文件按空表处理。
fn read_previous(file: &Path) -> OrderedMap<JsValue> {
    let mut prev = OrderedMap::new();
    let Ok(text) = node::read_text(file) else {
        return prev;
    };
    let Ok(doc) = json::parse(&text) else {
        return prev;
    };
    let Some(rules) = doc.get("generated").and_then(|g| g.get("rules")) else {
        return prev;
    };
    for (id, filter) in json::entries(rules) {
        prev.insert(id, filter.clone());
    }
    prev
}

type DiffRows = (Vec<JsValue>, Vec<JsValue>, Vec<JsValue>);

fn diff_rows(matched: &OrderedMap<MatchedRow>, previous: &OrderedMap<JsValue>) -> DiffRows {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    let mut keys: Vec<&str> = matched.keys().collect();
    keys.sort_by(|a, b| node::js_cmp(a, b));
    for id in keys {
        let Some(row) = matched.get(id) else {
            continue;
        };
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
    let mut prev_keys: Vec<&str> = previous.keys().collect();
    prev_keys.sort_by(|a, b| node::js_cmp(a, b));
    for id in prev_keys {
        if !matched.contains(id) {
            removed.push(obj(vec![
                ("id", Some(js_str(id))),
                ("name", Some(js_str(id))),
            ]));
        }
    }
    (added, removed, changed)
}

/// JSON.parse / JSON.stringify 的 JS 语义实现。
///
/// 数字一律 f64（Rust 的 `str::parse::<f64>` 与 JS 一样正确舍入），对象键按 JS 属性序（数组下标式的键
/// 升序排在最前，其余按插入序），字符串转义与 JSON.stringify 逐字节一致。不用 serde_json：它默认的
/// 浮点解析不保证正确舍入，也不按 JS 规则给整数键排序。
pub(crate) mod json {
    use std::collections::HashMap;
    use std::fmt::Write as _;

    const MAX_DEPTH: usize = 4096;

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) enum JsValue {
        Null,
        Bool(bool),
        Number(f64),
        String(String),
        Array(Vec<JsValue>),
        Object(JsObject),
    }

    /// 普通对象：键序即 JS 的 OrdinaryOwnPropertyKeys 序。
    #[derive(Clone, Debug, Default, PartialEq)]
    pub(crate) struct JsObject {
        entries: Vec<(String, JsValue)>,
    }

    impl JsObject {
        pub(crate) fn new() -> Self {
            Self::default()
        }

        pub(crate) fn get(&self, key: &str) -> Option<&JsValue> {
            self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
        }

        pub(crate) fn contains(&self, key: &str) -> bool {
            self.entries.iter().any(|(k, _)| k == key)
        }

        /// `obj[key] = value`：已有的键原位改值；新键追加（数组下标式的键插进前段的升序位置）。
        pub(crate) fn set(&mut self, key: &str, value: JsValue) {
            if let Some(slot) = self.entries.iter_mut().find(|(k, _)| k == key) {
                slot.1 = value;
                return;
            }
            let at = match array_index(key) {
                Some(idx) => self
                    .entries
                    .iter()
                    .position(|(k, _)| array_index(k).is_none_or(|other| other > idx))
                    .unwrap_or(self.entries.len()),
                None => self.entries.len(),
            };
            self.entries.insert(at, (key.to_string(), value));
        }

        /// `delete obj[key]`
        pub(crate) fn remove(&mut self, key: &str) {
            self.entries.retain(|(k, _)| k != key);
        }

        pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &JsValue)> {
            self.entries.iter().map(|(k, v)| (k.as_str(), v))
        }

        pub(crate) fn len(&self) -> usize {
            self.entries.len()
        }

        pub(crate) fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }
    }

    /// 数组下标（< 2^32 - 1 的规范十进制整数串）。
    fn array_index(key: &str) -> Option<u32> {
        let bytes = key.as_bytes();
        if bytes.is_empty() || bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) {
            return None;
        }
        if bytes.len() > 1 && bytes[0] == b'0' {
            return None;
        }
        let n: u64 = key.parse().ok()?;
        if n <= 4_294_967_294 {
            u32::try_from(n).ok()
        } else {
            None
        }
    }

    impl JsValue {
        /// `value.key`（非对象一律 undefined）
        pub(crate) fn get(&self, key: &str) -> Option<&JsValue> {
            match self {
                JsValue::Object(o) => o.get(key),
                _ => None,
            }
        }

        pub(crate) fn as_str(&self) -> Option<&str> {
            match self {
                JsValue::String(s) => Some(s.as_str()),
                _ => None,
            }
        }

        pub(crate) fn as_array(&self) -> Option<&[JsValue]> {
            match self {
                JsValue::Array(items) => Some(items.as_slice()),
                _ => None,
            }
        }

        /// JS 真值
        pub(crate) fn truthy(&self) -> bool {
            match self {
                JsValue::Null => false,
                JsValue::Bool(b) => *b,
                JsValue::Number(n) => *n != 0.0 && !n.is_nan(),
                JsValue::String(s) => !s.is_empty(),
                JsValue::Array(_) | JsValue::Object(_) => true,
            }
        }
    }

    /// 可能是 undefined（`None`）的值的 JS 真值
    pub(crate) fn truthy(v: Option<&JsValue>) -> bool {
        v.is_some_and(JsValue::truthy)
    }

    /// `v === want`（want 是字符串）
    pub(crate) fn is_str(v: Option<&JsValue>, want: &str) -> bool {
        matches!(v, Some(JsValue::String(s)) if s == want)
    }

    pub(crate) fn js_str(s: &str) -> JsValue {
        JsValue::String(s.to_string())
    }

    /// 对象字面量：值为 `None`（undefined）的键与 JSON.stringify 一样不出现。
    pub(crate) fn obj(fields: Vec<(&str, Option<JsValue>)>) -> JsValue {
        let mut o = JsObject::new();
        for (k, v) in fields {
            if let Some(v) = v {
                o.set(k, v);
            }
        }
        JsValue::Object(o)
    }

    /// `Object.entries(value)`（对象按属性序；数组按下标；其它为空）
    pub(crate) fn entries(value: &JsValue) -> Vec<(String, &JsValue)> {
        match value {
            JsValue::Object(o) => o.iter().map(|(k, v)| (k.to_string(), v)).collect(),
            JsValue::Array(items) => items
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `String(value)` / 模板串 `${value}`（`None` 即 undefined）
    pub(crate) fn to_js_string(v: Option<&JsValue>) -> String {
        match v {
            None => "undefined".to_string(),
            Some(JsValue::Null) => "null".to_string(),
            Some(JsValue::Bool(b)) => b.to_string(),
            Some(JsValue::Number(n)) => number_to_string(*n),
            Some(JsValue::String(s)) => s.clone(),
            Some(JsValue::Array(items)) => items
                .iter()
                .map(|item| match item {
                    JsValue::Null => String::new(),
                    other => to_js_string(Some(other)),
                })
                .collect::<Vec<_>>()
                .join(","),
            Some(JsValue::Object(_)) => "[object Object]".to_string(),
        }
    }

    /// ECMAScript Number::toString(10)：最短往返位数，指数阈值 1e21 / 1e-7。
    pub(crate) fn number_to_string(n: f64) -> String {
        if n.is_nan() {
            return "NaN".to_string();
        }
        if n == 0.0 {
            return "0".to_string();
        }
        if n.is_infinite() {
            let word = if n > 0.0 { "Infinity" } else { "-Infinity" };
            return word.to_string();
        }
        if n < 0.0 {
            return format!("-{}", number_to_string(-n));
        }
        // `{:e}` 给出最短往返的有效数字（形如 1.2345e3 / 1e-7）
        let sci = format!("{n:e}");
        let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
        let exp: i64 = exp.parse().unwrap_or(0);
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        let k = digits.len() as i64;
        let point = exp + 1;
        if (k..=21).contains(&point) {
            format!("{digits}{}", "0".repeat((point - k) as usize))
        } else if (1..=21).contains(&point) {
            let (int, frac) = digits.split_at(point as usize);
            format!("{int}.{frac}")
        } else if (-5..=0).contains(&point) {
            format!("0.{}{digits}", "0".repeat((-point) as usize))
        } else {
            let e = point - 1;
            let sign = if e < 0 { '-' } else { '+' };
            let (first, rest) = digits.split_at(1);
            if rest.is_empty() {
                format!("{first}e{sign}{}", e.abs())
            } else {
                format!("{first}.{rest}e{sign}{}", e.abs())
            }
        }
    }

    /// JSON.stringify 的字符串引号与转义
    pub(crate) fn quote(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 2);
        quote_into(&mut out, s);
        out
    }

    fn quote_into(out: &mut String, s: &str) {
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if u32::from(c) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", u32::from(c));
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }

    /// `JSON.stringify(value, null, gap)`（gap 为空串即紧凑形态）
    pub(crate) fn stringify(value: &JsValue, gap: &str) -> String {
        let mut out = String::new();
        write_value(&mut out, value, gap, "");
        out
    }

    fn write_value(out: &mut String, value: &JsValue, gap: &str, cur: &str) {
        match value {
            JsValue::Null => out.push_str("null"),
            JsValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            JsValue::Number(n) => {
                if n.is_finite() {
                    out.push_str(&number_to_string(*n));
                } else {
                    out.push_str("null");
                }
            }
            JsValue::String(s) => quote_into(out, s),
            JsValue::Array(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                let inner = format!("{cur}{gap}");
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if !gap.is_empty() {
                        out.push('\n');
                        out.push_str(&inner);
                    }
                    write_value(out, item, gap, &inner);
                }
                if !gap.is_empty() {
                    out.push('\n');
                    out.push_str(cur);
                }
                out.push(']');
            }
            JsValue::Object(o) => {
                if o.is_empty() {
                    out.push_str("{}");
                    return;
                }
                let inner = format!("{cur}{gap}");
                out.push('{');
                for (i, (k, v)) in o.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if !gap.is_empty() {
                        out.push('\n');
                        out.push_str(&inner);
                    }
                    quote_into(out, k);
                    out.push(':');
                    if !gap.is_empty() {
                        out.push(' ');
                    }
                    write_value(out, v, gap, &inner);
                }
                if !gap.is_empty() {
                    out.push('\n');
                    out.push_str(cur);
                }
                out.push('}');
            }
        }
    }

    /// `JSON.parse(text)`（报错文字与 V8 不同，只保证接受 / 拒绝的口径一致）
    pub(crate) fn parse(text: &str) -> crate::Result<JsValue> {
        let mut p = Parser { src: text, pos: 0 };
        p.skip_ws();
        let value = p.value(0)?;
        p.skip_ws();
        if p.pos < text.len() {
            return p.fail("JSON 末尾有多余内容");
        }
        Ok(value)
    }

    struct Parser<'a> {
        src: &'a str,
        pos: usize,
    }

    impl Parser<'_> {
        fn peek(&self) -> Option<u8> {
            self.src.as_bytes().get(self.pos).copied()
        }

        fn fail<T>(&self, what: &str) -> crate::Result<T> {
            Err(format!("JSON 解析失败：{what}（字节位置 {}）", self.pos).into())
        }

        fn skip_ws(&mut self) {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.pos += 1;
            }
        }

        fn value(&mut self, depth: usize) -> crate::Result<JsValue> {
            if depth > MAX_DEPTH {
                return self.fail("嵌套过深");
            }
            match self.peek() {
                Some(b'{') => self.object(depth),
                Some(b'[') => self.array(depth),
                Some(b'"') => Ok(JsValue::String(self.string()?)),
                Some(b't') => self.literal("true", JsValue::Bool(true)),
                Some(b'f') => self.literal("false", JsValue::Bool(false)),
                Some(b'n') => self.literal("null", JsValue::Null),
                Some(b'-' | b'0'..=b'9') => self.number(),
                Some(_) => self.fail("意外的字符"),
                None => self.fail("意外的结尾"),
            }
        }

        fn literal(&mut self, word: &str, value: JsValue) -> crate::Result<JsValue> {
            if self.src[self.pos..].starts_with(word) {
                self.pos += word.len();
                Ok(value)
            } else {
                self.fail("意外的字符")
            }
        }

        fn digits(&mut self) {
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        fn number(&mut self) -> crate::Result<JsValue> {
            let start = self.pos;
            if self.peek() == Some(b'-') {
                self.pos += 1;
            }
            match self.peek() {
                Some(b'0') => self.pos += 1,
                Some(b'1'..=b'9') => self.digits(),
                _ => return self.fail("数字格式不对"),
            }
            if self.peek() == Some(b'.') {
                self.pos += 1;
                if !matches!(self.peek(), Some(b'0'..=b'9')) {
                    return self.fail("小数点后缺数字");
                }
                self.digits();
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                self.pos += 1;
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.pos += 1;
                }
                if !matches!(self.peek(), Some(b'0'..=b'9')) {
                    return self.fail("指数缺数字");
                }
                self.digits();
            }
            match self.src[start..self.pos].parse::<f64>() {
                Ok(n) => Ok(JsValue::Number(n)),
                Err(_) => self.fail("数字格式不对"),
            }
        }

        fn string(&mut self) -> crate::Result<String> {
            self.pos += 1;
            let mut out = String::new();
            loop {
                let start = self.pos;
                let bytes = self.src.as_bytes();
                while self.pos < bytes.len()
                    && bytes[self.pos] != b'"'
                    && bytes[self.pos] != b'\\'
                    && bytes[self.pos] >= 0x20
                {
                    self.pos += 1;
                }
                out.push_str(&self.src[start..self.pos]);
                match self.peek() {
                    Some(b'"') => {
                        self.pos += 1;
                        return Ok(out);
                    }
                    Some(b'\\') => self.escape(&mut out)?,
                    Some(_) => return self.fail("字符串里有未转义的控制字符"),
                    None => return self.fail("字符串没有结尾"),
                }
            }
        }

        fn hex4(&mut self) -> crate::Result<u32> {
            let Some(hex) = self.src.get(self.pos..self.pos + 4) else {
                return self.fail("\\u 后缺 4 位十六进制");
            };
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return self.fail("\\u 后缺 4 位十六进制");
            }
            let unit = u32::from_str_radix(hex, 16).unwrap_or(0xFFFD);
            self.pos += 4;
            Ok(unit)
        }

        fn escape(&mut self, out: &mut String) -> crate::Result<()> {
            self.pos += 1;
            let Some(c) = self.peek() else {
                return self.fail("转义没有结尾");
            };
            self.pos += 1;
            match c {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{8}'),
                b'f' => out.push('\u{c}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let unit = self.hex4()?;
                    if (0xD800..0xDC00).contains(&unit) && self.src[self.pos..].starts_with("\\u") {
                        let save = self.pos;
                        self.pos += 2;
                        let low = self.hex4()?;
                        if (0xDC00..0xE000).contains(&low) {
                            let code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        } else {
                            // 孤立代理项：Rust 字符串存不下，记成 U+FFFD
                            out.push('\u{FFFD}');
                            self.pos = save;
                        }
                    } else {
                        out.push(char::from_u32(unit).unwrap_or('\u{FFFD}'));
                    }
                }
                _ => return self.fail("未知的转义"),
            }
            Ok(())
        }

        fn array(&mut self, depth: usize) -> crate::Result<JsValue> {
            self.pos += 1;
            let mut items = Vec::new();
            self.skip_ws();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(JsValue::Array(items));
            }
            loop {
                self.skip_ws();
                items.push(self.value(depth + 1)?);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b']') => {
                        self.pos += 1;
                        return Ok(JsValue::Array(items));
                    }
                    _ => return self.fail("数组里缺逗号或 ]"),
                }
            }
        }

        fn object(&mut self, depth: usize) -> crate::Result<JsValue> {
            self.pos += 1;
            let mut o = JsObject::new();
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(JsValue::Object(o));
            }
            loop {
                self.skip_ws();
                if self.peek() != Some(b'"') {
                    return self.fail("对象键必须是字符串");
                }
                let key = self.string()?;
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return self.fail("对象键后缺冒号");
                }
                self.pos += 1;
                self.skip_ws();
                let value = self.value(depth + 1)?;
                o.set(&key, value);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b'}') => {
                        self.pos += 1;
                        return Ok(JsValue::Object(o));
                    }
                    _ => return self.fail("对象里缺逗号或 }"),
                }
            }
        }
    }

    /// JS `Map`（字符串键）：插入序遍历，已有的键原位改值。
    pub(crate) struct OrderedMap<V> {
        index: HashMap<String, usize>,
        entries: Vec<(String, V)>,
    }

    impl<V> Default for OrderedMap<V> {
        fn default() -> Self {
            Self {
                index: HashMap::new(),
                entries: Vec::new(),
            }
        }
    }

    impl<V> OrderedMap<V> {
        pub(crate) fn new() -> Self {
            Self::default()
        }

        pub(crate) fn get(&self, key: &str) -> Option<&V> {
            self.index.get(key).map(|&i| &self.entries[i].1)
        }

        pub(crate) fn contains(&self, key: &str) -> bool {
            self.index.contains_key(key)
        }

        pub(crate) fn insert(&mut self, key: String, value: V) {
            if let Some(&i) = self.index.get(&key) {
                self.entries[i].1 = value;
                return;
            }
            self.index.insert(key.clone(), self.entries.len());
            self.entries.push((key, value));
        }

        pub(crate) fn get_or_insert_with(&mut self, key: &str, make: impl FnOnce() -> V) -> &mut V {
            let i = match self.index.get(key) {
                Some(&i) => i,
                None => {
                    let i = self.entries.len();
                    self.index.insert(key.to_string(), i);
                    self.entries.push((key.to_string(), make()));
                    i
                }
            };
            &mut self.entries[i].1
        }

        pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
            self.entries.iter().map(|(k, v)| (k.as_str(), v))
        }

        pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
            self.entries.iter().map(|(k, _)| k.as_str())
        }

        /// JS `Map.prototype.size`
        pub(crate) fn size(&self) -> usize {
            self.entries.len()
        }
    }
}

/// JS 正则（非 Unicode 模式）到 `regex` crate 语法的翻译。
///
/// 差异点逐一抹平：`\b` / `\w` / `\d` 在 JS 里只认 ASCII，`\s` 是 JS 的空白集合（含 U+FEFF、不含
/// U+0085），`.` 不匹配四种行终止符；`i` 标志不交给 Rust 的 Unicode 大小写折叠（它会让 `k` 匹配
/// 开尔文符号 U+212A、`s` 匹配 U+017F），而是把 ASCII 字母展开成 `[aA]`——与 JS 非 Unicode 模式的
/// Canonicalize 逐字一致。断言分组（lookaround）与反向引用 Rust 不支持，翻译时报错。
pub(crate) mod jsre {
    use regex::Regex;

    /// JS `\s` 的字符集合（WhiteSpace + LineTerminator），写成 Rust 字符类内部的形态
    const WS_CLASS: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

    /// JS `\s` / `String.prototype.trim` 认的空白
    pub(crate) fn is_js_space(c: char) -> bool {
        matches!(
            c,
            '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200a}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202f}'
                    | '\u{205f}'
                    | '\u{3000}'
                    | '\u{feff}'
        )
    }

    /// `String.prototype.trim`
    pub(crate) fn js_trim(s: &str) -> &str {
        s.trim_matches(is_js_space)
    }

    /// `String.prototype.trimEnd`
    pub(crate) fn js_trim_end(s: &str) -> &str {
        s.trim_end_matches(is_js_space)
    }

    /// `.replace(/\s+/g, ' ')`
    pub(crate) fn collapse_ws(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut in_ws = false;
        for c in s.chars() {
            if is_js_space(c) {
                if !in_ws {
                    out.push(' ');
                    in_ws = true;
                }
            } else {
                out.push(c);
                in_ws = false;
            }
        }
        out
    }

    /// `text.split(/\r?\n/)`
    pub(crate) fn split_crlf(s: &str) -> Vec<&str> {
        let mut parts: Vec<&str> = s.split('\n').collect();
        let last = parts.len().saturating_sub(1);
        for part in parts.iter_mut().take(last) {
            if let Some(stripped) = part.strip_suffix('\r') {
                *part = stripped;
            }
        }
        parts
    }

    /// 编译一条按 JS 写法给出的正则（`src` 即 JS 的 `re.source`，`flags` 认 g / i / m / s）。
    pub(crate) fn js_regex(src: &str, flags: &str) -> crate::Result<Regex> {
        let pattern = translate(src, flags)?;
        Ok(Regex::new(&pattern)?)
    }

    fn translate(src: &str, flags: &str) -> crate::Result<String> {
        if flags.contains(['u', 'v', 'y']) {
            return Err(format!("不支持的正则标志：{flags}").into());
        }
        let ci = flags.contains('i');
        let dot_all = flags.contains('s');
        let chars: Vec<char> = src.chars().collect();
        let mut out = String::with_capacity(src.len() * 2);
        if flags.contains('m') {
            out.push_str("(?m)");
        }
        let mut i = 0;
        let mut in_class = false;
        while i < chars.len() {
            if in_class {
                i = class_char(&chars, i, ci, &mut out, &mut in_class)?;
                continue;
            }
            let c = chars[i];
            match c {
                '\\' => {
                    i = escape(&chars, i, &mut out)?;
                    continue;
                }
                '[' => {
                    let head: String = chars[i..].iter().take(6).collect();
                    if head == r"[\s\S]" || head == r"[\S\s]" {
                        out.push_str("(?s:.)");
                        i += 6;
                        continue;
                    }
                    out.push('[');
                    i += 1;
                    if chars.get(i) == Some(&'^') {
                        out.push('^');
                        i += 1;
                    }
                    if chars.get(i) == Some(&']') {
                        return Err(format!("不支持 JS 的空字符类：{src}").into());
                    }
                    in_class = true;
                    continue;
                }
                '(' if chars.get(i + 1) == Some(&'?') => {
                    i = group_prefix(&chars, i, &mut out)?;
                    continue;
                }
                '.' => out.push_str(if dot_all {
                    "(?s:.)"
                } else {
                    r"[^\n\r\x{2028}\x{2029}]"
                }),
                ']' => out.push_str(r"\]"),
                c if ci && c.is_ascii_alphabetic() => {
                    out.push('[');
                    out.push(c.to_ascii_lowercase());
                    out.push(c.to_ascii_uppercase());
                    out.push(']');
                }
                c => out.push(c),
            }
            i += 1;
        }
        if in_class {
            return Err(format!("字符类没有收尾：{src}").into());
        }
        Ok(out)
    }

    fn group_prefix(chars: &[char], i: usize, out: &mut String) -> crate::Result<usize> {
        match chars.get(i + 2) {
            Some(':') => {
                out.push_str("(?:");
                Ok(i + 3)
            }
            Some('<')
                if chars
                    .get(i + 3)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_') =>
            {
                let close = chars[i..]
                    .iter()
                    .position(|c| *c == '>')
                    .ok_or("命名分组缺 >")?;
                out.extend(&chars[i..=i + close]);
                Ok(i + close + 1)
            }
            _ => Err("Rust regex 不支持断言分组（lookaround）".into()),
        }
    }

    fn hex_escape(chars: &[char], i: usize, kind: char, out: &mut String) -> crate::Result<usize> {
        let len = if kind == 'u' { 4 } else { 2 };
        let digits: String = chars.iter().skip(i + 2).take(len).collect();
        if digits.chars().count() != len || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("不支持的正则转义 \\{kind}{digits}").into());
        }
        out.push_str(r"\x{");
        out.push_str(&digits);
        out.push('}');
        Ok(i + 2 + len)
    }

    fn escape(chars: &[char], i: usize, out: &mut String) -> crate::Result<usize> {
        let Some(&e) = chars.get(i + 1) else {
            return Err("正则以反斜杠结尾".into());
        };
        match e {
            'b' => out.push_str(r"(?-u:\b)"),
            'B' => out.push_str(r"(?-u:\B)"),
            'd' => out.push_str("[0-9]"),
            'D' => out.push_str("[^0-9]"),
            'w' => out.push_str("[0-9A-Za-z_]"),
            'W' => out.push_str("[^0-9A-Za-z_]"),
            's' => {
                out.push('[');
                out.push_str(WS_CLASS);
                out.push(']');
            }
            'S' => {
                out.push_str("[^");
                out.push_str(WS_CLASS);
                out.push(']');
            }
            'n' | 'r' | 't' | 'f' | 'v' => {
                out.push('\\');
                out.push(e);
            }
            'u' | 'x' => return hex_escape(chars, i, e, out),
            '<' | '>' => out.push(e),
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            _ => return Err(format!("不支持的正则转义 \\{e}").into()),
        }
        Ok(i + 2)
    }

    fn class_char(
        chars: &[char],
        i: usize,
        ci: bool,
        out: &mut String,
        in_class: &mut bool,
    ) -> crate::Result<usize> {
        let c = chars[i];
        match c {
            ']' => {
                out.push(']');
                *in_class = false;
                Ok(i + 1)
            }
            '\\' => {
                let Some(&e) = chars.get(i + 1) else {
                    return Err("正则以反斜杠结尾".into());
                };
                match e {
                    'd' => out.push_str("0-9"),
                    'w' => out.push_str("0-9A-Za-z_"),
                    's' => out.push_str(WS_CLASS),
                    'b' => out.push_str(r"\x08"),
                    'n' | 'r' | 't' | 'f' | 'v' => {
                        out.push('\\');
                        out.push(e);
                    }
                    'u' | 'x' => return hex_escape(chars, i, e, out),
                    p if p.is_ascii_punctuation() => {
                        out.push('\\');
                        out.push(p);
                    }
                    _ => return Err(format!("字符类里不支持 \\{e}").into()),
                }
                Ok(i + 2)
            }
            '[' | '&' | '~' => {
                out.push('\\');
                out.push(c);
                Ok(i + 1)
            }
            c if ci && c.is_ascii_alphabetic() => {
                let range_end = chars
                    .get(i + 2)
                    .filter(|d| chars.get(i + 1) == Some(&'-') && d.is_ascii_alphabetic());
                if let Some(&d) = range_end {
                    for (lo, hi) in [
                        (c.to_ascii_lowercase(), d.to_ascii_lowercase()),
                        (c.to_ascii_uppercase(), d.to_ascii_uppercase()),
                    ] {
                        out.push(lo);
                        out.push('-');
                        out.push(hi);
                    }
                    Ok(i + 3)
                } else {
                    out.push(c.to_ascii_lowercase());
                    out.push(c.to_ascii_uppercase());
                    Ok(i + 1)
                }
            }
            c => {
                out.push(c);
                Ok(i + 1)
            }
        }
    }
}

/// prettier 3.9.6（本机 `node_modules/prettier`）对 `.json` 文件的排版，只覆盖 JSON.stringify 产物会
/// 走到的分支。
///
/// 依据（estree 打印器 + doc 打印器源码）：json 解析器强制 `trailingComma: "none"`；对象是
/// `group(["{", indent([line, 属性…]), line, "}"])`，`objectWrap: "preserve"` 下原文 `{` 与首个键之间有
/// 换行就强制展开（所以 `JSON.stringify(x, null, 2)` 输入的对象全部展开、紧凑输入的对象能放下就一行）；
/// 属性在 JsonRoot 下恒为 never-break-after-operator 布局 `group([group(键), ":", " ", 值])`；数组是
/// `group(["[", indent([softline, 元素…]), softline, "]"])`，全是数字时用 fill，元素多于 1 个且全是
/// 「多于 1 项的对象」（或全是多于 1 项的数组）时强制展开；字符串、键照抄原文；数字只把指数的 `+`
/// 去掉。`package.json` / `package-lock.json` / `composer.json` 走 json-stringify 解析器（全部展开）。
pub(crate) mod prettier {
    use std::path::Path;

    use super::json::{self, number_to_string, quote, stringify, JsObject, JsValue};
    use super::node;

    const JSON_STRINGIFY_FILES: [&str; 3] = ["package.json", "package-lock.json", "composer.json"];

    /// 其它写法的 prettier 配置文件：遇到就报错，不猜
    const OTHER_CONFIG_FILES: [&str; 17] = [
        "package.yaml",
        ".prettierrc.yaml",
        ".prettierrc.yml",
        ".prettierrc.json5",
        ".prettierrc.js",
        ".prettierrc.ts",
        ".prettierrc.mjs",
        ".prettierrc.mts",
        ".prettierrc.cjs",
        ".prettierrc.cts",
        "prettier.config.js",
        "prettier.config.ts",
        "prettier.config.mjs",
        "prettier.config.mts",
        "prettier.config.cjs",
        "prettier.config.cts",
        ".prettierrc.toml",
    ];

    pub(crate) struct Options {
        pub(crate) print_width: usize,
        pub(crate) tab_width: usize,
        pub(crate) use_tabs: bool,
        pub(crate) eol: &'static str,
    }

    impl Default for Options {
        fn default() -> Self {
            Self {
                print_width: 80,
                tab_width: 2,
                use_tabs: false,
                eol: "\n",
            }
        }
    }

    /// 仓库根 `.prettierrc`（`printWidth: 100`、`endOfLine: "auto"`，其余缺省）的内联值（r15-xtask-finish，
    /// 规约风险 6）：去 npm 删掉 `.prettierrc` 之后，genpool / rule-fixture 生成物的排版不变，金标不出 diff。
    /// 查找时一路向上到**仓库根**为止：仓库根上也没有配置文件，就用这份（不再继续往仓库外找，免得捡到
    /// 检出目录之外的配置）。`.prettierrc` 还在时仍照 prettier 的查找顺序读它（与 JS 版同口径），单测锁
    /// 「它 = 这份内联值」，只改一边即红。
    pub(crate) const REPO_OPTIONS: Options = Options {
        print_width: 100,
        tab_width: 2,
        use_tabs: false,
        eol: "\n",
    };

    /// `prettier.format(JSON.stringify(value[, null, 2]), { ...resolveConfig(file), filepath: file })`。
    /// `expanded` 为 true 表示输入是带缩进的 JSON.stringify（对象全部按原文保持展开）。
    pub(crate) fn format_json(
        value: &JsValue,
        expanded: bool,
        file: &Path,
    ) -> crate::Result<String> {
        let opts = resolve_options(file)?;
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if JSON_STRINGIFY_FILES.contains(&name.as_str()) {
            let unit = if opts.use_tabs {
                "\t".to_string()
            } else {
                " ".repeat(opts.tab_width)
            };
            let text = format!("{}\n", stringify(value, &unit));
            return Ok(text.replace('\n', opts.eol));
        }
        if !name.ends_with(".json") {
            return Err(
                format!("Rust 版 prettier 排版只支持 .json 文件：{}", file.display()).into(),
            );
        }
        Ok(render(value, expanded, &opts))
    }

    /// 按 prettier 的配置查找顺序，从文件所在目录逐级向上找第一份配置（只认 JSON 写法）；到仓库根
    /// （同时有 `Cargo.toml` 与 `xtask/Cargo.toml`）还没找到就用 [`REPO_OPTIONS`]。
    pub(crate) fn resolve_options(file: &Path) -> crate::Result<Options> {
        let mut opts = Options::default();
        let abs = node::resolve(file)?;
        let mut dir = abs.parent();
        while let Some(d) = dir {
            if let Some(cfg) = read_config(d)? {
                apply(&mut opts, &cfg)?;
                return Ok(opts);
            }
            if d.join("Cargo.toml").is_file() && d.join("xtask").join("Cargo.toml").is_file() {
                return Ok(REPO_OPTIONS);
            }
            dir = d.parent();
        }
        Ok(opts)
    }

    fn read_config(dir: &Path) -> crate::Result<Option<JsValue>> {
        let pkg = dir.join("package.json");
        if pkg.is_file() {
            if let Ok(doc) = json::parse(&node::read_text(&pkg)?) {
                if let Some(cfg) = doc.get("prettier") {
                    return Ok(Some(cfg.clone()));
                }
            }
        }
        for name in [".prettierrc", ".prettierrc.json"] {
            let path = dir.join(name);
            if path.is_file() {
                return match json::parse(&node::read_text(&path)?) {
                    Ok(cfg) => Ok(Some(cfg)),
                    Err(e) => Err(format!(
                        "{}：Rust 版只认 JSON 写法的 prettier 配置（{e}）",
                        path.display()
                    )
                    .into()),
                };
            }
        }
        for name in OTHER_CONFIG_FILES {
            let path = dir.join(name);
            if path.is_file() {
                return Err(
                    format!("{}：Rust 版不支持这种 prettier 配置文件", path.display()).into(),
                );
            }
        }
        Ok(None)
    }

    fn apply(opts: &mut Options, cfg: &JsValue) -> crate::Result<()> {
        let JsValue::Object(cfg) = cfg else {
            return Err("prettier 配置不是对象（Rust 版不支持共享配置名）".into());
        };
        if let Some(JsValue::Number(n)) = cfg.get("printWidth") {
            opts.print_width = *n as usize;
        }
        if let Some(JsValue::Number(n)) = cfg.get("tabWidth") {
            opts.tab_width = *n as usize;
        }
        if let Some(JsValue::Bool(b)) = cfg.get("useTabs") {
            opts.use_tabs = *b;
        }
        if let Some(JsValue::String(eol)) = cfg.get("endOfLine") {
            // auto：按输入猜，JSON.stringify 的产物里没有 \r，恒为 lf
            opts.eol = match eol.as_str() {
                "crlf" => "\r\n",
                "cr" => "\r",
                _ => "\n",
            };
        }
        Ok(())
    }

    /// 排版主体：值 → doc → 文本（末尾带换行）。
    pub(crate) fn render(value: &JsValue, expanded: bool, opts: &Options) -> String {
        let doc = Doc::Concat(vec![value_doc(value, expanded), Doc::Line(LineKind::Hard)]);
        print_doc(&doc, opts)
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum LineKind {
        Soft,
        Normal,
        Hard,
    }

    enum Doc {
        Text(String),
        Concat(Vec<Doc>),
        /// 内容与是否已断开（shouldBreak，或 propagateBreaks 从子组 / 硬换行传上来的）
        Group(Box<Doc>, bool),
        Indent(Box<Doc>),
        Line(LineKind),
        Fill(Vec<Doc>),
    }

    fn text(s: &str) -> Doc {
        Doc::Text(s.to_string())
    }

    /// propagateBreaks：子组断开或含硬换行，父组也断开
    fn breaks(doc: &Doc) -> bool {
        match doc {
            Doc::Text(_) => false,
            Doc::Group(_, brk) => *brk,
            Doc::Concat(parts) | Doc::Fill(parts) => parts.iter().any(breaks),
            Doc::Indent(inner) => breaks(inner),
            Doc::Line(kind) => *kind == LineKind::Hard,
        }
    }

    fn group(parts: Vec<Doc>, should_break: bool) -> Doc {
        let contents = Doc::Concat(parts);
        let brk = should_break || breaks(&contents);
        Doc::Group(Box::new(contents), brk)
    }

    fn value_doc(value: &JsValue, expanded: bool) -> Doc {
        match value {
            JsValue::Null => text("null"),
            JsValue::Bool(b) => text(if *b { "true" } else { "false" }),
            JsValue::Number(n) => number_doc(*n),
            JsValue::String(s) => Doc::Text(quote(s)),
            JsValue::Array(items) => array_doc(items, expanded),
            JsValue::Object(o) => object_doc(o, expanded),
        }
    }

    /// JSON.stringify 写出的数字；负数在 babel 里是一元负号 + 数字字面量
    fn number_doc(n: f64) -> Doc {
        if !n.is_finite() {
            return text("null");
        }
        let raw = number_to_string(n);
        match raw.strip_prefix('-') {
            Some(abs) => Doc::Concat(vec![text("-"), Doc::Text(print_number(abs))]),
            None => Doc::Text(print_number(&raw)),
        }
    }

    /// prettier 的 printNumber 作用在 JS 数字串上只剩一处差别：指数的 `+` 去掉（1e+21 → 1e21）
    fn print_number(raw: &str) -> String {
        raw.replacen("e+", "e", 1)
    }

    fn object_doc(o: &JsObject, expanded: bool) -> Doc {
        if o.is_empty() {
            return text("{}");
        }
        let mut inner = vec![Doc::Line(LineKind::Normal)];
        for (i, (key, value)) in o.iter().enumerate() {
            if i > 0 {
                inner.push(text(","));
                inner.push(Doc::Line(LineKind::Normal));
            }
            inner.push(group(
                vec![
                    group(vec![Doc::Text(quote(key))], false),
                    text(":"),
                    text(" "),
                    value_doc(value, expanded),
                ],
                false,
            ));
        }
        group(
            vec![
                text("{"),
                Doc::Indent(Box::new(Doc::Concat(inner))),
                Doc::Line(LineKind::Normal),
                text("}"),
            ],
            expanded,
        )
    }

    fn array_doc(items: &[JsValue], expanded: bool) -> Doc {
        if items.is_empty() {
            return text("[]");
        }
        let all_objects = items
            .iter()
            .all(|v| matches!(v, JsValue::Object(o) if o.len() > 1));
        let all_arrays = items
            .iter()
            .all(|v| matches!(v, JsValue::Array(a) if a.len() > 1));
        let should_break = items.len() > 1 && (all_objects || all_arrays);
        let numbers = items
            .iter()
            .all(|v| matches!(v, JsValue::Number(n) if n.is_finite()));
        let mut parts = Vec::with_capacity(items.len() * 2);
        for (i, item) in items.iter().enumerate() {
            let last = i + 1 == items.len();
            if numbers {
                let mut cell = vec![value_doc(item, expanded)];
                if !last {
                    cell.push(text(","));
                }
                parts.push(Doc::Concat(cell));
                if !last {
                    parts.push(Doc::Line(LineKind::Normal));
                }
            } else {
                if i > 0 {
                    parts.push(Doc::Concat(vec![text(","), Doc::Line(LineKind::Normal)]));
                }
                parts.push(group(vec![value_doc(item, expanded)], false));
            }
        }
        let body = if numbers {
            Doc::Fill(parts)
        } else {
            Doc::Concat(parts)
        };
        group(
            vec![
                text("["),
                Doc::Indent(Box::new(Doc::Concat(vec![Doc::Line(LineKind::Soft), body]))),
                Doc::Line(LineKind::Soft),
                text("]"),
            ],
            should_break,
        )
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        Break,
        Flat,
    }

    #[derive(Clone, Copy)]
    enum Item<'a> {
        Doc(&'a Doc),
        /// fill 从第 n 段起的剩余部分（DOC_FILL_PRINTED_LENGTH）
        Fill(&'a [Doc], usize),
    }

    #[derive(Clone, Copy)]
    struct Cmd<'a> {
        indent: usize,
        mode: Mode,
        item: Item<'a>,
    }

    fn cmd_at(parts: &[Doc], idx: usize, indent: usize, mode: Mode) -> Cmd<'_> {
        Cmd {
            indent,
            mode,
            item: Item::Doc(&parts[idx]),
        }
    }

    /// getStringWidth：ASCII 走长度；其余按 East Asian Wide / Fullwidth 记 2，控制字符、组合附加符、
    /// 变体选择符记 0（emoji 序列按码点逐个计，prettier 先整体按 emoji 正则记 2——JSON 生成物里不会有）。
    fn str_width(s: &str) -> usize {
        if s.bytes().all(|b| (0x20..=0x7f).contains(&b)) {
            return s.len();
        }
        s.chars().map(char_width).sum()
    }

    fn char_width(c: char) -> usize {
        let cp = u32::from(c);
        if cp <= 31
            || (127..=159).contains(&cp)
            || (768..=879).contains(&cp)
            || (65024..=65039).contains(&cp)
        {
            return 0;
        }
        let fullwidth =
            cp == 12288 || (65281..=65376).contains(&cp) || (65504..=65510).contains(&cp);
        if fullwidth
            || WIDE
                .as_chunks::<2>()
                .0
                .iter()
                .any(|r| (r[0]..=r[1]).contains(&cp))
        {
            2
        } else {
            1
        }
    }

    fn indent_text(levels: usize, opts: &Options) -> String {
        if opts.use_tabs {
            "\t".repeat(levels)
        } else {
            " ".repeat(levels * opts.tab_width)
        }
    }

    fn print_doc(root: &Doc, opts: &Options) -> String {
        let width = opts.print_width as isize;
        let mut out = String::new();
        let mut pos: isize = 0;
        let mut remeasure = false;
        let mut cmds = vec![Cmd {
            indent: 0,
            mode: Mode::Break,
            item: Item::Doc(root),
        }];
        while let Some(cmd) = cmds.pop() {
            let doc = match cmd.item {
                Item::Fill(parts, offset) => {
                    push_fill(parts, offset, cmd, &mut cmds, width - pos);
                    continue;
                }
                Item::Doc(doc) => doc,
            };
            match doc {
                Doc::Text(s) => {
                    out.push_str(s);
                    pos += str_width(s) as isize;
                }
                Doc::Concat(parts) => {
                    for part in parts.iter().rev() {
                        cmds.push(Cmd {
                            item: Item::Doc(part),
                            ..cmd
                        });
                    }
                }
                Doc::Indent(inner) => cmds.push(Cmd {
                    indent: cmd.indent + 1,
                    mode: cmd.mode,
                    item: Item::Doc(inner),
                }),
                Doc::Group(contents, brk) => {
                    let next = if cmd.mode == Mode::Flat && !remeasure {
                        Cmd {
                            indent: cmd.indent,
                            mode: if *brk { Mode::Break } else { Mode::Flat },
                            item: Item::Doc(contents),
                        }
                    } else {
                        remeasure = false;
                        let flat = Cmd {
                            indent: cmd.indent,
                            mode: Mode::Flat,
                            item: Item::Doc(contents),
                        };
                        if !*brk && fits(&[flat], &cmds, width - pos, false) {
                            flat
                        } else {
                            Cmd {
                                mode: Mode::Break,
                                ..flat
                            }
                        }
                    };
                    cmds.push(next);
                }
                Doc::Fill(parts) => push_fill(parts, 0, cmd, &mut cmds, width - pos),
                Doc::Line(kind) => {
                    if cmd.mode == Mode::Flat && *kind != LineKind::Hard {
                        if *kind == LineKind::Normal {
                            out.push(' ');
                            pos += 1;
                        }
                    } else {
                        if cmd.mode == Mode::Flat {
                            remeasure = true;
                        }
                        let kept = out.trim_end_matches([' ', '\t']).len();
                        out.truncate(kept);
                        out.push_str(opts.eol);
                        out.push_str(&indent_text(cmd.indent, opts));
                        pos = (cmd.indent * opts.tab_width) as isize;
                    }
                }
            }
        }
        out
    }

    /// printDocToString 的 fill 分支：前两段放得下就平铺，只有第一段放得下就在其后换行。
    fn push_fill<'a>(
        parts: &'a [Doc],
        offset: usize,
        cmd: Cmd<'a>,
        cmds: &mut Vec<Cmd<'a>>,
        rem: isize,
    ) {
        let len = parts.len().saturating_sub(offset);
        if len == 0 {
            return;
        }
        let content_flat = cmd_at(parts, offset, cmd.indent, Mode::Flat);
        let content_break = cmd_at(parts, offset, cmd.indent, Mode::Break);
        let content_fits = fits(&[content_flat], &[], rem, true);
        if len == 1 {
            cmds.push(if content_fits {
                content_flat
            } else {
                content_break
            });
            return;
        }
        let ws_flat = cmd_at(parts, offset + 1, cmd.indent, Mode::Flat);
        let ws_break = cmd_at(parts, offset + 1, cmd.indent, Mode::Break);
        if len == 2 {
            if content_fits {
                cmds.push(ws_flat);
                cmds.push(content_flat);
            } else {
                cmds.push(ws_break);
                cmds.push(content_break);
            }
            return;
        }
        let second_flat = cmd_at(parts, offset + 2, cmd.indent, Mode::Flat);
        let both_fit = fits(&[content_flat, ws_flat, second_flat], &[], rem, true);
        cmds.push(Cmd {
            indent: cmd.indent,
            mode: cmd.mode,
            item: Item::Fill(parts, offset + 2),
        });
        if both_fit {
            cmds.push(ws_flat);
            cmds.push(content_flat);
        } else if content_fits {
            cmds.push(ws_break);
            cmds.push(content_flat);
        } else {
            cmds.push(ws_break);
            cmds.push(content_break);
        }
    }

    /// prettier 的 fits：先量 `next`，量完再接着量主栈里接下来要打的命令，遇到断开模式的换行即放得下。
    fn fits<'a>(next: &[Cmd<'a>], rest: &[Cmd<'a>], mut width: isize, must_be_flat: bool) -> bool {
        let mut rest_idx = rest.len();
        let mut pending_space = false;
        let mut stack: Vec<(Mode, Item<'a>)> =
            next.iter().rev().map(|c| (c.mode, c.item)).collect();
        while width >= 0 {
            let Some((mode, item)) = stack.pop() else {
                if rest_idx == 0 {
                    return true;
                }
                rest_idx -= 1;
                stack.push((rest[rest_idx].mode, rest[rest_idx].item));
                continue;
            };
            let doc = match item {
                Item::Fill(parts, offset) => {
                    for part in parts[offset..].iter().rev() {
                        stack.push((mode, Item::Doc(part)));
                    }
                    continue;
                }
                Item::Doc(doc) => doc,
            };
            match doc {
                Doc::Text(s) => {
                    if !s.is_empty() {
                        if pending_space {
                            width -= 1;
                            pending_space = false;
                        }
                        width -= str_width(s) as isize;
                    }
                }
                Doc::Concat(parts) | Doc::Fill(parts) => {
                    for part in parts.iter().rev() {
                        stack.push((mode, Item::Doc(part)));
                    }
                }
                Doc::Indent(inner) => stack.push((mode, Item::Doc(inner))),
                Doc::Group(contents, brk) => {
                    if must_be_flat && *brk {
                        return false;
                    }
                    let group_mode = if *brk { Mode::Break } else { mode };
                    stack.push((group_mode, Item::Doc(contents)));
                }
                Doc::Line(kind) => {
                    if mode == Mode::Break || *kind == LineKind::Hard {
                        return true;
                    }
                    if *kind == LineKind::Normal {
                        pending_space = true;
                    }
                }
            }
        }
        false
    }

    /// prettier 内置的 East Asian Wide 区间表（get-east-asian-width；两两一组为闭区间，Fullwidth 另判）
    const WIDE: [u32; 244] = [
        0x1100, 0x115F, 0x231A, 0x231B, 0x2329, 0x232A, 0x23E9, 0x23EC, 0x23F0, 0x23F0, 0x23F3,
        0x23F3, 0x25FD, 0x25FE, 0x2614, 0x2615, 0x2630, 0x2637, 0x2648, 0x2653, 0x267F, 0x267F,
        0x268A, 0x268F, 0x2693, 0x2693, 0x26A1, 0x26A1, 0x26AA, 0x26AB, 0x26BD, 0x26BE, 0x26C4,
        0x26C5, 0x26CE, 0x26CE, 0x26D4, 0x26D4, 0x26EA, 0x26EA, 0x26F2, 0x26F3, 0x26F5, 0x26F5,
        0x26FA, 0x26FA, 0x26FD, 0x26FD, 0x2705, 0x2705, 0x270A, 0x270B, 0x2728, 0x2728, 0x274C,
        0x274C, 0x274E, 0x274E, 0x2753, 0x2755, 0x2757, 0x2757, 0x2795, 0x2797, 0x27B0, 0x27B0,
        0x27BF, 0x27BF, 0x2B1B, 0x2B1C, 0x2B50, 0x2B50, 0x2B55, 0x2B55, 0x2E80, 0x2E99, 0x2E9B,
        0x2EF3, 0x2F00, 0x2FD5, 0x2FF0, 0x2FFF, 0x3001, 0x303E, 0x3041, 0x3096, 0x3099, 0x30FF,
        0x3105, 0x312F, 0x3131, 0x318E, 0x3190, 0x31E5, 0x31EF, 0x321E, 0x3220, 0x3247, 0x3250,
        0xA48C, 0xA490, 0xA4C6, 0xA960, 0xA97C, 0xAC00, 0xD7A3, 0xF900, 0xFAFF, 0xFE10, 0xFE19,
        0xFE30, 0xFE52, 0xFE54, 0xFE66, 0xFE68, 0xFE6B, 0x16FE0, 0x16FE4, 0x16FF0, 0x16FF6,
        0x17000, 0x18CD5, 0x18CFF, 0x18D1E, 0x18D80, 0x18DF2, 0x1AFF0, 0x1AFF3, 0x1AFF5, 0x1AFFB,
        0x1AFFD, 0x1AFFE, 0x1B000, 0x1B122, 0x1B132, 0x1B132, 0x1B150, 0x1B152, 0x1B155, 0x1B155,
        0x1B164, 0x1B167, 0x1B170, 0x1B2FB, 0x1D300, 0x1D356, 0x1D360, 0x1D376, 0x1F004, 0x1F004,
        0x1F0CF, 0x1F0CF, 0x1F18E, 0x1F18E, 0x1F191, 0x1F19A, 0x1F200, 0x1F202, 0x1F210, 0x1F23B,
        0x1F240, 0x1F248, 0x1F250, 0x1F251, 0x1F260, 0x1F265, 0x1F300, 0x1F320, 0x1F32D, 0x1F335,
        0x1F337, 0x1F37C, 0x1F37E, 0x1F393, 0x1F3A0, 0x1F3CA, 0x1F3CF, 0x1F3D3, 0x1F3E0, 0x1F3F0,
        0x1F3F4, 0x1F3F4, 0x1F3F8, 0x1F43E, 0x1F440, 0x1F440, 0x1F442, 0x1F4FC, 0x1F4FF, 0x1F53D,
        0x1F54B, 0x1F54E, 0x1F550, 0x1F567, 0x1F57A, 0x1F57A, 0x1F595, 0x1F596, 0x1F5A4, 0x1F5A4,
        0x1F5FB, 0x1F64F, 0x1F680, 0x1F6C5, 0x1F6CC, 0x1F6CC, 0x1F6D0, 0x1F6D2, 0x1F6D5, 0x1F6D8,
        0x1F6DC, 0x1F6DF, 0x1F6EB, 0x1F6EC, 0x1F6F4, 0x1F6FC, 0x1F7E0, 0x1F7EB, 0x1F7F0, 0x1F7F0,
        0x1F90C, 0x1F93A, 0x1F93C, 0x1F945, 0x1F947, 0x1F9FF, 0x1FA70, 0x1FA7C, 0x1FA80, 0x1FA8A,
        0x1FA8E, 0x1FAC6, 0x1FAC8, 0x1FAC8, 0x1FACD, 0x1FADC, 0x1FADF, 0x1FAEA, 0x1FAEF, 0x1FAF8,
        0x20000, 0x2FFFD, 0x30000, 0x3FFFD,
    ];
}

/// Node 的路径 / 文件 / 进程小工具（语义照 `node:path` / `node:fs`）。
pub(crate) mod node {
    use std::cmp::Ordering;
    use std::io;
    use std::path::{Component, Path, PathBuf, MAIN_SEPARATOR_STR};
    use std::process::{Command, Stdio};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// 仓库根：运行期从 `CARGO_MANIFEST_DIR` 或当前目录向上找（同 [`crate::util::repo_root`]，r13-xtask ①）。
    pub(crate) fn repo_root() -> crate::Result<PathBuf> {
        crate::util::repo_root()
    }

    /// JS 版 `arg(name)`：`process.argv[process.argv.indexOf(name) + 1]`
    pub(crate) fn arg(args: &[String], name: &str) -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        args.get(i + 1).cloned()
    }

    /// `fs.readFileSync(path, 'utf8')`（坏字节换成 U+FFFD，与 Node 一致）
    pub(crate) fn read_text(path: &Path) -> io::Result<String> {
        Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
    }

    /// `path.normalize`（纯词法，不碰文件系统）
    pub(crate) fn normalize(path: &Path) -> PathBuf {
        let mut out = PathBuf::new();
        for comp in path.components() {
            match comp {
                Component::CurDir => {}
                Component::ParentDir => {
                    let popped = matches!(out.components().next_back(), Some(Component::Normal(_)))
                        && out.pop();
                    if !popped && !out.has_root() {
                        out.push("..");
                    }
                }
                other => out.push(other.as_os_str()),
            }
        }
        if out.as_os_str().is_empty() {
            out.push(".");
        }
        out
    }

    /// `path.resolve(path)`
    pub(crate) fn resolve(path: &Path) -> io::Result<PathBuf> {
        if path.is_absolute() {
            Ok(normalize(path))
        } else {
            Ok(normalize(&std::env::current_dir()?.join(path)))
        }
    }

    /// `path.relative(from, to)`
    pub(crate) fn relative(from: &Path, to: &Path) -> io::Result<String> {
        let from = resolve(from)?;
        let to = resolve(to)?;
        let a: Vec<Component> = from.components().collect();
        let b: Vec<Component> = to.components().collect();
        let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        if common == 0 {
            return Ok(to.display().to_string());
        }
        let mut parts = vec!["..".to_string(); a.len() - common];
        for comp in &b[common..] {
            parts.push(comp.as_os_str().to_string_lossy().into_owned());
        }
        Ok(parts.join(MAIN_SEPARATOR_STR))
    }

    const SEPARATORS: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };

    /// `path.basename(path)`
    pub(crate) fn basename(path: &str) -> String {
        let trimmed = path.trim_end_matches(SEPARATORS);
        match trimmed.rfind(SEPARATORS) {
            Some(i) => trimmed[i + 1..].to_string(),
            None => trimmed.to_string(),
        }
    }

    /// `fs.readdirSync(dir)`：libuv 在 Unix 上按 strcmp 排序，Windows 上保持文件系统顺序
    pub(crate) fn readdir(dir: &Path) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        if cfg!(unix) {
            names.sort();
        }
        Ok(names)
    }

    /// JS 字符串比较（`<` / 默认 `sort()`）：按 UTF-16 码元
    pub(crate) fn js_cmp(a: &str, b: &str) -> Ordering {
        a.encode_utf16().cmp(b.encode_utf16())
    }

    /// `new Date().toISOString().slice(0, 10)`（UTC 日期）
    pub(crate) fn today_iso() -> String {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let days = i64::try_from(secs / 86_400).unwrap_or(0);
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// 1970-01-01 起的天数 → 公历年月日（Howard Hinnant 的 civil_from_days）
    fn civil_from_days(days: i64) -> (i64, i64, i64) {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        (y, m, d)
    }

    /// 联网取文本（JS 版用 fetch；这里调 curl，Windows 10 起系统自带）
    pub(crate) fn fetch_text(url: &str) -> crate::Result<String> {
        let out = Command::new("curl")
            .args(["-sSfL", url])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("调用 curl 取 {url} 失败：{e}"))?;
        if !out.status.success() {
            return Err(format!(
                "curl 取 {url} 失败（{}）：{}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            )
            .into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// SHA-256（FIPS 180-4），供 `createHash('sha256')` 的几处移植用；不为它新增依赖。
pub(crate) mod sha256 {
    use std::fmt::Write as _;

    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    const INIT: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    pub(crate) struct Sha256 {
        state: [u32; 8],
        buf: [u8; 64],
        buf_len: usize,
        total: u64,
    }

    impl Default for Sha256 {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Sha256 {
        pub(crate) fn new() -> Self {
            Self {
                state: INIT,
                buf: [0; 64],
                buf_len: 0,
                total: 0,
            }
        }

        pub(crate) fn update(&mut self, mut data: &[u8]) {
            self.total = self.total.wrapping_add(data.len() as u64);
            if self.buf_len > 0 {
                let take = (64 - self.buf_len).min(data.len());
                self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
                self.buf_len += take;
                data = &data[take..];
                if self.buf_len < 64 {
                    return;
                }
                let block = self.buf;
                compress(&mut self.state, &block);
                self.buf_len = 0;
            }
            let (blocks, rest) = data.as_chunks::<64>();
            for block in blocks {
                compress(&mut self.state, block);
            }
            self.buf[..rest.len()].copy_from_slice(rest);
            self.buf_len = rest.len();
        }

        /// 收尾并给出小写十六进制摘要（`digest('hex')`）
        pub(crate) fn finish_hex(mut self) -> String {
            let bit_len = self.total.wrapping_mul(8);
            let zeros = if self.buf_len <= 55 {
                55 - self.buf_len
            } else {
                119 - self.buf_len
            };
            let mut tail = vec![0x80_u8];
            tail.resize(1 + zeros, 0);
            tail.extend_from_slice(&bit_len.to_be_bytes());
            self.update(&tail);
            let mut hex = String::with_capacity(64);
            for word in self.state {
                let _ = write!(hex, "{word:08x}");
            }
            hex
        }
    }

    /// 一次性摘要
    pub(crate) fn hex(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        h.finish_hex()
    }

    fn compress(state: &mut [u32; 8], block: &[u8]) {
        let mut w = [0_u32; 64];
        for (slot, word) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (k, wi) in K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k)
                .wrapping_add(*wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::json::{self, number_to_string, stringify, JsValue};
    use super::jsre::{js_regex, split_crlf};
    use super::prettier::{render, Options};
    use super::{clean_card_text, sha256, table_id, Cx, Kind, Parsed};

    fn opts(width: usize) -> Options {
        Options {
            print_width: width,
            ..Options::default()
        }
    }

    /// r15-xtask-finish（规约风险 6）：仓库 `.prettierrc` 还在时它与内联值逐项相同；删掉之后（仓库根
    /// 上没有任何配置）生成物照内联值排版。
    #[test]
    fn repo_prettier_options_are_inlined() {
        use super::prettier::{resolve_options, REPO_OPTIONS};
        let same = |o: &Options| {
            (o.print_width, o.tab_width, o.use_tabs, o.eol)
                == (
                    REPO_OPTIONS.print_width,
                    REPO_OPTIONS.tab_width,
                    REPO_OPTIONS.use_tabs,
                    REPO_OPTIONS.eol,
                )
        };
        let root = crate::util::repo_root().unwrap();
        // 仓库实物：genPool 的落点按现有配置解析，结果等于内联值
        assert!(same(
            &resolve_options(&root.join("data/rules/genPool.json")).unwrap()
        ));
        // 一个没有 .prettierrc 的「仓库」：到仓库根即用内联值，不再往外找
        let dir = std::env::temp_dir().join(format!("hm-xtask-prettier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("xtask")).unwrap();
        std::fs::create_dir_all(dir.join("data/rules")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(dir.join("xtask/Cargo.toml"), "[package]\n").unwrap();
        let bare = resolve_options(&dir.join("data/rules/genPool.json")).unwrap();
        assert!(same(&bare), "仓库根没有配置时用内联值");
        // 子目录里的配置照 prettier 口径优先
        std::fs::write(dir.join("data/.prettierrc"), "{\"printWidth\": 60}").unwrap();
        let nested = resolve_options(&dir.join("data/rules/genPool.json")).unwrap();
        assert_eq!(nested.print_width, 60);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn number_to_string_matches_js() {
        assert_eq!(number_to_string(0.0), "0");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(7.0), "7");
        assert_eq!(number_to_string(0.62), "0.62");
        assert_eq!(number_to_string(0.05), "0.05");
        assert_eq!(number_to_string(-25.0), "-25");
        assert_eq!(number_to_string(1_758_268_800_200.0), "1758268800200");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1.5e-7), "1.5e-7");
        assert_eq!(number_to_string(1e-6), "0.000001");
        assert_eq!(
            number_to_string(123_456_789_012_345_680_000.0),
            "123456789012345680000"
        );
    }

    #[test]
    fn parse_and_stringify_follow_js() {
        let v = json::parse(r#"{"b":1,"2":true,"a":[1.0,"x\u00e9\n"],"1":null,"b":2}"#).unwrap();
        assert_eq!(
            stringify(&v, ""),
            r#"{"1":null,"2":true,"b":2,"a":[1,"xé\n"]}"#
        );
        assert_eq!(
            stringify(&v, "  "),
            "{\n  \"1\": null,\n  \"2\": true,\n  \"b\": 2,\n  \"a\": [\n    1,\n    \"xé\\n\"\n  ]\n}"
        );
        assert!(json::parse("[1,]").is_err());
        assert!(json::parse("{\"a\":1} x").is_err());
        assert_eq!(
            json::parse("\"\\ud83d\\ude00\"").unwrap(),
            JsValue::String("😀".into())
        );
    }

    #[test]
    fn prettier_collapses_compact_input_when_it_fits() {
        let v = json::parse(r#"{"a":1,"b":[1,2,3],"c":{"d":"x"},"e":[]}"#).unwrap();
        assert_eq!(
            render(&v, false, &opts(100)),
            "{ \"a\": 1, \"b\": [1, 2, 3], \"c\": { \"d\": \"x\" }, \"e\": [] }\n"
        );
    }

    #[test]
    fn prettier_breaks_arrays_of_multi_key_objects() {
        let v = json::parse(r#"[{"a":1,"b":2},{"a":3,"b":4}]"#).unwrap();
        assert_eq!(
            render(&v, false, &opts(100)),
            "[\n  { \"a\": 1, \"b\": 2 },\n  { \"a\": 3, \"b\": 4 }\n]\n"
        );
        let single = json::parse(r#"[{"a":1},{"a":3}]"#).unwrap();
        assert_eq!(
            render(&single, false, &opts(100)),
            "[{ \"a\": 1 }, { \"a\": 3 }]\n"
        );
    }

    #[test]
    fn prettier_keeps_objects_expanded_for_indented_input() {
        let v = json::parse(r#"{"a":["X","Y"],"b":{}}"#).unwrap();
        assert_eq!(
            render(&v, true, &opts(100)),
            "{\n  \"a\": [\"X\", \"Y\"],\n  \"b\": {}\n}\n"
        );
    }

    #[test]
    fn prettier_breaks_long_groups_outside_in() {
        let v = json::parse(r#"{"key":["aaaaaaaa","bbbbbbbb","cccccccc"]}"#).unwrap();
        assert_eq!(
            render(&v, false, &opts(30)),
            "{\n  \"key\": [\n    \"aaaaaaaa\",\n    \"bbbbbbbb\",\n    \"cccccccc\"\n  ]\n}\n"
        );
        let nums = json::parse("[1000,2000,3000,4000,5000]").unwrap();
        assert_eq!(
            render(&nums, false, &opts(14)),
            "[\n  1000, 2000,\n  3000, 4000,\n  5000\n]\n"
        );
    }

    #[test]
    fn js_regex_uses_ascii_semantics() {
        let re = js_regex(r"\bfrom the ka[- ]?c'?s travel agency\b", "i").unwrap();
        assert!(re.is_match("Discover a card From The Ka-C's Travel Agency."));
        let kelvin = js_regex("k", "i").unwrap();
        assert!(kelvin.is_match("K"));
        assert!(!kelvin.is_match("\u{212A}"));
        // JS 的 \b 只认 ASCII 单词字符：a 与 é 之间算边界（Unicode \b 不算）
        let word = js_regex(r"a\b", "").unwrap();
        assert!(word.is_match("aé"));
        let ws = js_regex(r"^\s+$", "").unwrap();
        assert!(ws.is_match("\u{feff}\u{a0}"));
        assert!(!ws.is_match("\u{85}"));
        assert!(js_regex(r"(?=x)", "").is_err());
        assert_eq!(split_crlf("a\r\nb\nc\r"), ["a", "b", "c\r"]);
    }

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
            r#"{"anyClass":true,"race":"BEAST","type":"MINION","excludeSelf":false}"#
        );
        let Parsed::Skip(reason) =
            super::parse_body(&cx, "copy of a minion", Kind::Discover).unwrap()
        else {
            panic!("应跳过");
        };
        assert_eq!(reason, r"\bcopy of\b");
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256::hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256::hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            sha256::hex(long),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let mut h = sha256::Sha256::new();
        for chunk in long.chunks(7) {
            h.update(chunk);
        }
        assert_eq!(h.finish_hex(), sha256::hex(long));
    }
}
