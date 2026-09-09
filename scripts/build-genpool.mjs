/**
 * 从 HearthstoneJSON collectible 扫描可声明式编码的 Discover / 随机生成池。
 * 无法用现有过滤器表示的卡（Choose One 双池、从牌库、另一职业、局内状态）跳过。
 *
 * 用法：
 *   node scripts/build-genpool.mjs                      # 联网拉 cards.collectible.json
 *   node scripts/build-genpool.mjs --cards <file>       # 离线夹具（C-10）
 *   node scripts/build-genpool.mjs --dry-run            # 只出报表不写表
 *   --out <file>     输出 TS（缺省 src/main/hs/genPoolGenerated.ts，按脚本位置解析，不看 cwd）
 *   --report <file>  报表 JSON（缺省 build/genpool-report.json）：skip / conflict / 与旧表的 diff
 *   --date <YYYY-MM-DD>  写入表的核对日期（缺省今天）
 *
 * excludeSelf 口径（C-06）：Discover 不会发现来源卡自身（游戏规则）→ 缺省 true；
 * 「Add / Summon / Get / Cast a random …」与「from your class」随机生成可以产生自身
 * （Menacing Nimbus 自己就是元素）→ 一律写 excludeSelf: false。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');

function arg(name) {
  const i = process.argv.indexOf(name);
  return i >= 0 ? process.argv[i + 1] : undefined;
}
const dryRun = process.argv.includes('--dry-run');
const cardsPath = arg('--cards');
const outPath = arg('--out') ?? path.join(root, 'src', 'main', 'hs', 'genPoolGenerated.ts');
const reportPath = arg('--report') ?? path.join(root, 'build', 'genpool-report.json');
const verified = arg('--date') ?? new Date().toISOString().slice(0, 10);
if (!/^\d{4}-\d{2}-\d{2}$/.test(verified)) throw new Error('--date 须为 YYYY-MM-DD');

const url = 'https://api.hearthstonejson.com/v1/latest/enUS/cards.collectible.json';
let cards;
if (cardsPath) {
  cards = JSON.parse(fs.readFileSync(cardsPath, 'utf8'));
} else {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  cards = await res.json();
}

const CLASSES = {
  druid: 'DRUID',
  hunter: 'HUNTER',
  mage: 'MAGE',
  paladin: 'PALADIN',
  priest: 'PRIEST',
  rogue: 'ROGUE',
  shaman: 'SHAMAN',
  warlock: 'WARLOCK',
  warrior: 'WARRIOR',
  'demon hunter': 'DEMONHUNTER',
  demonhunter: 'DEMONHUNTER',
  'death knight': 'DEATHKNIGHT',
  deathknight: 'DEATHKNIGHT',
};

const RACES = {
  beast: 'BEAST',
  beasts: 'BEAST',
  dragon: 'DRAGON',
  dragons: 'DRAGON',
  murloc: 'MURLOC',
  murlocs: 'MURLOC',
  mech: 'MECHANICAL',
  mechs: 'MECHANICAL',
  mechanical: 'MECHANICAL',
  elemental: 'ELEMENTAL',
  elementals: 'ELEMENTAL',
  demon: 'DEMON',
  demons: 'DEMON',
  pirate: 'PIRATE',
  pirates: 'PIRATE',
  totem: 'TOTEM',
  totems: 'TOTEM',
  undead: 'UNDEAD',
  naga: 'NAGA',
  quilboar: 'QUILBOAR',
  draenei: 'DRAENEI',
};

const MECHANICS = {
  taunt: 'TAUNT',
  deathrattle: 'DEATHRATTLE',
  rush: 'RUSH',
  'divine shield': 'DIVINE_SHIELD',
  poisonous: 'POISONOUS',
  lifesteal: 'LIFESTEAL',
  windfury: 'WINDFURY',
  charge: 'CHARGE',
  stealth: 'STEALTH',
  reborn: 'REBORN',
  'spell damage': 'SPELLPOWER',
  outcast: 'OUTCAST',
  combo: 'COMBO',
  secret: 'SECRET',
  secrets: 'SECRET',
  battlecry: 'BATTLECRY',
  frenzy: 'FRENZY',
  magnetic: 'MAGNETIC',
  elusive: 'ELUSIVE',
  freeze: 'FREEZE',
  immune: 'IMMUNE',
  colossal: 'COLOSSAL',
  titan: 'TITAN',
  quickdraw: 'QUICKDRAW',
  tradeable: 'TRADEABLE',
  forge: 'FORGE',
};

const SCHOOLS = {
  arcane: 'ARCANE',
  fire: 'FIRE',
  frost: 'FROST',
  nature: 'NATURE',
  holy: 'HOLY',
  shadow: 'SHADOW',
  fel: 'FEL',
};

const RARITIES = {
  legendary: 'LEGENDARY',
  epic: 'EPIC',
  rare: 'RARE',
  common: 'COMMON',
};

const SKIP_RE = [
  /\bfrom the past\b/i,
  /\bfrom the future\b/i,
  /\byou(?:'ve| have) played\b/i,
  /\bcopy of\b/i,
  /\badapt\b/i,
  /\bwith \d+\/\d+\b/i,
  /\bwith \d+ attack\b/i,
  /\bwith \d+ health\b/i,
  /\bthat costs health\b/i,
  /\bdestroyed\b/i,
  /\bthat didn't start\b/i,
  /\bthat did not start\b/i,
  /\bleftover\b/i,
  /\beach class\b/i,
  /\bhighest cost\b/i,
  /\blowest cost\b/i,
  /\boverload/i,
  /\bmana crystal/i,
  /\bthis turn\b/i,
  /\bif you're holding\b/i,
  /\bif you have\b/i,
  /\bafter you\b/i,
  /\bwhenever you\b/i,
  /\bfrom (?:the )?miniset\b/i,
  /\bfrom (?:this|that) expansion\b/i,
  /\bfrom the ka[- ]?c'?s travel agency\b/i,
  /\bfrom year of\b/i,
  /\bfrom the year\b/i,
  /\bfrom wild\b/i,
  /\bfrom standard\b/i,
  /\bfrom the core\b/i,
];

function clean(text) {
  return String(text || '')
    .replace(/\[x\]/gi, ' ')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function tableId(id) {
  return String(id).replace(/^(CORE_|VAN_)/i, '');
}

function extractClauses(text) {
  const clauses = [];
  const src = text;
  // 数量词（a / an / two / three / 阿拉伯数字）不影响池的成员，一律吞掉
  // 「Get N random cards (from your opponent's class)」的括号写法优先于泛化的 Get 子句，
  // 同一起点只取一条（Burgle 不能同时解析成两条不同的池而被判 multi-pool）
  const special = [...src.matchAll(/\bGet \d+ random cards? \(([^)]+)\)/gi)];
  const taken = new Set(special.map((x) => x.index));
  const simple = [
    ...special,
    ...[
      ...src.matchAll(/\bDiscover (?:a |an |two |three |\d+ )?([^.!]+)/gi),
      ...src.matchAll(/\bAdd (?:a |an |two |three |\d+ )?random ([^.!]+)/gi),
      ...src.matchAll(/\bSummon (?:a |an |two |three |\d+ )?random ([^.!]+)/gi),
      ...src.matchAll(/\bGet (?:a |an |two |three |\d+ )?random ([^.!]+)/gi),
      ...src.matchAll(/\bCast (?:a |two |three |\d+ )?random ([^.!]+)/gi),
      ...src.matchAll(/\bAdd (?:a |an |two |three |\d+ )?(\d+-Cost [^.]{2,80} from your class)/gi),
    ].filter((x) => !taken.has(x.index)),
  ];
  for (const x of simple) {
    const full = x[0];
    const body = x[1];
    const kind = /^Discover/i.test(full)
      ? 'discover'
      : /from your class/i.test(full)
        ? 'class'
        : /opponent's class/i.test(full + ' ' + body)
          ? 'random'
          : 'random';
    clauses.push({ kind, full: full.trim(), body: body.trim() });
  }
  return clauses;
}

function parseBody(body, kind) {
  let s = body
    .replace(/\bto your hand\b/gi, ' ')
    .replace(/\bto teach it\b/gi, ' ')
    .replace(/\band (?:summon|cast|give|it|they|them|add|discover)\b[\s\S]*$/i, ' ')
    .replace(/\s+/g, ' ')
    .trim();

  if (/\bbasic\b/i.test(s)) return { skip: 'basic-set' };
  if (/\bopponent/i.test(`${s} ${body}`) && !/opponent's (?:class|deck)/i.test(`${s} ${body}`)) {
    return { skip: 'opponent-other' };
  }

  for (const re of SKIP_RE) {
    if (re.test(s) || re.test(body)) return { skip: re.source };
  }

  const filter = {};
  if (/\bfrom your deck\b|\bin your deck\b/i.test(`${s} ${body}`)) filter.source = 'deck';
  else if (/\bfrom your hand\b|\bin your hand\b/i.test(`${s} ${body}`)) filter.source = 'hand';
  else if (/opponent's deck/i.test(`${s} ${body}`)) filter.source = 'oppDeck';
  else if (/opponent's class/i.test(`${s} ${body}`)) {
    filter.source = 'oppClass';
    filter.classOnly = true;
  } else if (/\bthat died\b/i.test(`${s} ${body}`)) filter.source = 'died';
  if (
    /\banother class\b|\bother class(?:es)?\b|\bfrom another class\b|\bdifferent class/i.test(
      `${s} ${body}`,
    )
  ) {
    filter.excludePlayerClass = true;
  }

  s = s
    .replace(/\bfrom your deck\b/gi, ' ')
    .replace(/\bin your deck\b/gi, ' ')
    .replace(/\bfrom your hand\b/gi, ' ')
    .replace(/\bin your hand\b/gi, ' ')
    .replace(/\bfrom your opponent's deck\b/gi, ' ')
    .replace(/\bin your opponent's deck\b/gi, ' ')
    .replace(/\bfrom your opponent's class\b/gi, ' ')
    .replace(/\(from your opponent's class\)/gi, ' ')
    .replace(/\bthat died(?: this game)?\b/gi, ' ')
    .replace(/\bthis game\b/gi, ' ')
    .replace(/\bfrom another class\b/gi, ' ')
    .replace(/\banother class\b/gi, ' ')
    .replace(/\bother class(?:es)?\b/gi, ' ')
    .replace(/\bdifferent class(?:es)?\b/gi, ' ')
    .replace(/\s+/g, ' ')
    .trim();

  if (
    /, (?:or )?(?:a |an )?/i.test(s) &&
    !/\b(?:Hunter|Mage|Druid), (?:Paladin|Priest|Rogue), or (?:Warrior|Warlock|Shaman)\b/i.test(s)
  ) {
    // 「a Beast, Secret , or weapon」按逗号切开后最后一段带着 "or "（逗号规则先吞掉了它前面的空白），
    // 一并剥掉；旧口径靠「残词 ≤2 字符不算」把这个 "or" 静默吞了
    const parts = s
      .split(/\s*,\s*|\s+or\s+/i)
      .map((p) => p.replace(/^(?:or\s+)?(?:a |an |Discover )?/i, '').trim())
      .filter(Boolean);
    if (parts.length >= 2) {
      const subs = [];
      for (const part of parts) {
        const parsed = parseBody(part, kind);
        if (parsed.skip || !parsed.filter) return { skip: 'or-list' };
        const child = { ...parsed.filter };
        delete child.source;
        delete child.excludePlayerClass;
        subs.push(child);
      }
      filter.any = subs;
      if (kind === 'random') filter.anyClass = true;
      return { filter: withSelfPolicy(filter, kind) };
    }
    return { skip: 'or-list' };
  }
  if (kind === 'random') filter.anyClass = true;
  if (kind === 'class' || /\bfrom your class\b/i.test(s)) {
    filter.classOnly = true;
    delete filter.anyClass;
    s = s.replace(/\bfrom your class\b/gi, ' ').trim();
  }
  if (/\bfrom any class\b/i.test(s)) {
    filter.anyClass = true;
    delete filter.classOnly;
    s = s.replace(/\bfrom any class\b/gi, ' ').trim();
  }

  const trio = s.match(
    /\b(Hunter|Mage|Druid), (Paladin|Priest|Rogue), or (Warrior|Warlock|Shaman) cards?\b/i,
  );
  if (trio) {
    filter.types = ['MINION', 'SPELL', 'WEAPON'];
    filter.poolClasses = [
      CLASSES[trio[1].toLowerCase()],
      CLASSES[trio[2].toLowerCase()],
      CLASSES[trio[3].toLowerCase()],
    ];
    delete filter.anyClass;
    delete filter.classOnly;
    return { filter: withSelfPolicy(filter, kind) };
  }

  const oneClass = s.match(
    /\b(Druid|Hunter|Mage|Paladin|Priest|Rogue|Shaman|Warlock|Warrior|Demon Hunter|Death Knight) (minions?|spells?|weapons?|cards?|secrets?)\b/i,
  );
  if (oneClass) {
    filter.poolClasses = [CLASSES[oneClass[1].toLowerCase()]];
    const noun = oneClass[2].toLowerCase();
    if (noun.startsWith('minion')) filter.type = 'MINION';
    else if (noun.startsWith('spell')) filter.type = 'SPELL';
    else if (noun.startsWith('weapon')) filter.types = ['WEAPON'];
    else if (noun.startsWith('secret')) {
      filter.type = 'SPELL';
      filter.mechanic = 'SECRET';
    } else filter.types = ['MINION', 'SPELL', 'WEAPON'];
    delete filter.anyClass;
    delete filter.classOnly;
    s = s.replace(oneClass[0], ' ').trim();
  }

  const costExact = s.match(/\b(\d+)-Cost\b/i);
  const costAtMost = s.match(/\b(?:that )?costs? \(?(\d+)\)? or less\b/i);
  const costAtLeast = s.match(/\b(?:that )?costs? \(?(\d+)\)? or more\b/i);
  const costEq = s.match(/\bthat costs \(?(\d+)\)?\b/i);
  if (costExact) filter.cost = Number(costExact[1]);
  else if (costAtMost) filter.maxCost = Number(costAtMost[1]);
  else if (costAtLeast) filter.minCost = Number(costAtLeast[1]);
  else if (costEq) filter.cost = Number(costEq[1]);

  if (/\bspell damage\b/i.test(s)) {
    filter.mechanic = 'SPELLPOWER';
    filter.type = 'MINION';
    s = s.replace(/\bspell damage\b/gi, ' ');
  }

  for (const [k, v] of Object.entries(RARITIES)) {
    if (new RegExp(`\\b${k}\\b`, 'i').test(s)) filter.rarity = v;
  }
  for (const [k, v] of Object.entries(SCHOOLS)) {
    if (new RegExp(`\\b${k}\\b`, 'i').test(s)) filter.spellSchool = v;
  }
  for (const [k, v] of Object.entries(MECHANICS)) {
    if (filter.mechanic) continue;
    if (new RegExp(`\\b${k}\\b`, 'i').test(s)) filter.mechanic = v;
  }
  for (const [k, v] of Object.entries(RACES)) {
    if (new RegExp(`\\b${k}\\b`, 'i').test(s)) filter.race = v;
  }

  if (/\bsecrets?\b/i.test(s) && !filter.mechanic) filter.mechanic = 'SECRET';

  if (!filter.type && !filter.types) {
    if (/\bminions?\b/i.test(s)) filter.type = 'MINION';
    else if (/\bspells?\b/i.test(s)) filter.type = 'SPELL';
    else if (/\bweapons?\b/i.test(s)) filter.types = ['WEAPON'];
    else if (/\blocations?\b/i.test(s)) filter.types = ['LOCATION'];
    else if (/\bcards?\b/i.test(s)) filter.types = ['MINION', 'SPELL', 'WEAPON'];
  }

  if (filter.mechanic === 'SECRET' && !filter.type) filter.type = 'SPELL';
  if (filter.spellSchool && !filter.type) filter.type = 'SPELL';
  if (filter.race && !filter.type) filter.type = 'MINION';

  if (filter.source === 'oppClass') {
    delete filter.anyClass;
    filter.classOnly = true;
  }
  if (filter.excludePlayerClass) delete filter.anyClass;

  const leftover = s
    .replace(/\b(?:a|an|two|three|random|collectible)\b/gi, ' ')
    .replace(/\b(?:minions?|spells?|weapons?|locations?|cards?|secrets?)\b/gi, ' ')
    .replace(/\b\d+-Cost\b/gi, ' ')
    .replace(/\bcosts? \(?\d+\)? or (?:less|more)\b/gi, ' ')
    .replace(/\bthat\b/gi, ' ')
    .replace(/\bcosts? \(?\d+\)? or (?:less|more)\b/gi, ' ')
    .replace(/\b(?:legendary|epic|rare|common)\b/gi, ' ')
    .replace(/\b(?:arcane|fire|frost|nature|holy|shadow|fel)\b/gi, ' ')
    .replace(
      /\b(?:taunt|deathrattle|rush|divine shield|poisonous|lifesteal|windfury|charge|stealth|reborn|spell damage|outcast|combo|secret|battlecry|frenzy|magnetic|elusive|freeze|immune|colossal|titan|quickdraw|tradeable|forge)\b/gi,
      ' ',
    )
    .replace(
      /\b(?:beast|beasts|dragon|dragons|murloc|murlocs|mech|mechs|mechanical|elemental|elementals|demon|demons|pirate|pirates|totem|totems|undead|naga|quilboar|draenei)\b/gi,
      ' ',
    )
    .replace(
      /\b(?:druid|hunter|mage|paladin|priest|rogue|shaman|warlock|warrior|demon hunter|death knight)\b/gi,
      ' ',
    )
    .replace(/\bfrom your class\b/gi, ' ')
    .replace(/\bfrom any class\b/gi, ' ')
    .replace(/\bfriendly\b/gi, ' ')
    .replace(/\bfrom\b/gi, ' ')
    .replace(/\byour\b/gi, ' ')
    .replace(/[(),]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();

  // 任何残词都说明子句没被完整理解（旧口径 >2 字符才跳过，会把 "of" / "1" 之类静默吞掉）
  if (leftover) return { skip: `leftover:${leftover}` };

  const keys = Object.keys(filter);
  if (keys.length === 0) return { skip: 'empty-filter' };
  return { filter: withSelfPolicy(filter, kind) };
}

/** Discover 缺省排除自身；随机生成 / 本职业随机可产生自身 → excludeSelf: false */
function withSelfPolicy(filter, kind) {
  if (kind === 'discover') return filter;
  return { ...filter, excludeSelf: false };
}

function branchLabel(filter) {
  if (filter.mechanic === 'SECRET') return 'secret';
  if (filter.race) return String(filter.race).toLowerCase();
  if (filter.type === 'MINION') return 'minion';
  if (filter.type === 'SPELL') return 'spell';
  if (filter.types?.length === 1 && filter.types[0] === 'WEAPON') return 'weapon';
  return 'card';
}

function sameFilter(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

const matched = new Map();
const skipped = [];
const conflicts = [];

for (const c of cards) {
  if (!c.collectible || c.set === 'BATTLEGROUNDS') continue;
  const text = clean(c.text);
  if (!/\b(Discover|random)\b/i.test(text) && !/from your class/i.test(text)) continue;
  if (/\bchoose one\b/i.test(text)) {
    const ds = [...text.matchAll(/\bDiscover (?:a |an )?([^.!;]+)/gi)];
    if (ds.length >= 2) {
      const branches = [];
      for (const d of ds) {
        const p = parseBody(d[1], 'discover');
        if (p.filter) branches.push({ label: branchLabel(p.filter), filter: p.filter });
      }
      if (branches.length >= 2) {
        const id = tableId(c.id);
        if (!matched.has(id)) {
          matched.set(id, { id: c.id, name: c.name, filter: { branches }, text, set: c.set });
        }
        continue;
      }
    }
  }
  const clauses = extractClauses(text);
  if (clauses.length === 0) {
    if (/\bDiscover\b/i.test(text) || /\brandom\b/i.test(text))
      skipped.push({ id: c.id, name: c.name, reason: 'no-clause', text });
    continue;
  }
  const parsed = clauses.map((cl) => ({ ...cl, ...parseBody(cl.body, cl.kind) }));
  if (parsed.some((p) => p.skip)) {
    skipped.push({ id: c.id, name: c.name, reason: parsed.find((p) => p.skip).skip, text });
    continue;
  }
  const filters = parsed.map((p) => p.filter);
  if (filters.length > 1 && !filters.every((f) => sameFilter(f, filters[0]))) {
    skipped.push({ id: c.id, name: c.name, reason: 'multi-pool', text });
    continue;
  }
  const id = tableId(c.id);
  const prev = matched.get(id);
  if (prev && !sameFilter(prev.filter, filters[0])) {
    conflicts.push({ id, a: prev, b: { id: c.id, name: c.name, filter: filters[0], text } });
    continue;
  }
  if (!prev) matched.set(id, { id: c.id, name: c.name, filter: filters[0], text, set: c.set });
}

const byReason = {};
for (const s of skipped) byReason[s.reason] = (byReason[s.reason] || 0) + 1;

function emitFilter(filter) {
  const parts = [];
  for (const [k, v] of Object.entries(filter)) {
    if (k === 'any' && Array.isArray(v)) {
      parts.push(`any: [${v.map((sub) => emitFilter(sub)).join(', ')}]`);
    } else if (k === 'branches' && Array.isArray(v)) {
      parts.push(
        `branches: [${v
          .map((b) => `{ label: ${JSON.stringify(b.label)}, filter: ${emitFilter(b.filter)} }`)
          .join(', ')}]`,
      );
    } else {
      parts.push(`${k}: ${JSON.stringify(v)}`);
    }
  }
  return `{ ${parts.join(', ')} }`;
}

/**
 * 读旧表供 diff 报表：整块对象求值（写盘要过 prettier，长条目会折成多行，
 * 按行匹配会把 19 条折行的旧规则误报成「新增」）。解析失败按空表处理。
 */
function readPrevious(file) {
  const prev = new Map();
  if (!fs.existsSync(file)) return prev;
  const src = fs.readFileSync(file, 'utf8');
  const start = src.indexOf('= {', src.indexOf('GENERATED_GENPOOL: Record'));
  const end = src.lastIndexOf('};');
  if (start < 0 || end < start) return prev;
  let filters;
  try {
    // 行尾 // 注释（卡名）在求值前剥掉；表里没有字符串会含 //
    const body = src
      .slice(start + 2, end + 1)
      .replace(/\/\/[^\n]*/g, '')
      .trim();
    filters = new Function(`return ${body};`)();
  } catch {
    return prev; // 手改坏了就不做 diff，照常全量写盘
  }
  // 卡名注释挂在条目的收尾行（单行条目就是那一行）
  const names = new Map();
  let current = null;
  for (const line of src.slice(start, end).split('\n')) {
    const open = /^ {2}([A-Za-z0-9_]+): \{/.exec(line);
    if (open) current = open[1];
    const named = /\}, \/\/ (.*)$/.exec(line);
    if (named && current) {
      names.set(current, named[1]);
      current = null;
    }
  }
  for (const [id, filter] of Object.entries(filters)) {
    prev.set(id, { filter, name: names.get(id) ?? id });
  }
  return prev;
}

const previous = readPrevious(outPath);
const added = [];
const removed = [];
const changed = [];
for (const id of [...matched.keys()].sort()) {
  const row = matched.get(id);
  const old = previous.get(id);
  if (!old) added.push({ id, name: row.name, filter: row.filter });
  else if (!sameFilter(old.filter, row.filter)) {
    changed.push({ id, name: row.name, before: old.filter, after: row.filter });
  }
}
for (const id of [...previous.keys()].sort()) {
  if (!matched.has(id)) removed.push({ id, name: previous.get(id).name });
}

const report = {
  source: cardsPath ? path.basename(cardsPath) : url,
  verified,
  matched: matched.size,
  skipped: skipped.length,
  conflicts: conflicts.length,
  diff: { added: added.length, removed: removed.length, changed: changed.length },
  skipReasons: Object.entries(byReason).sort((a, b) => b[1] - a[1]),
  added,
  removed,
  changed,
  conflictRows: conflicts,
  skippedRows: skipped,
};
fs.mkdirSync(path.dirname(reportPath), { recursive: true });
fs.writeFileSync(reportPath, JSON.stringify(report, null, 2) + '\n');
console.log(
  JSON.stringify(
    {
      matched: matched.size,
      skipped: skipped.length,
      conflicts: conflicts.length,
      diff: report.diff,
      report: path.relative(root, reportPath),
    },
    null,
    2,
  ),
);

if (dryRun) {
  console.log('dry-run：未写表');
} else {
  const lines = [
    '/**',
    ' * 由 scripts/build-genpool.mjs 根据 HearthstoneJSON cards.collectible.json 生成。',
    ' * 只收录能用声明式过滤器表示的 Discover / 随机生成池。不要手改。',
    ` * 来源：${report.source}；核对日期：${verified}（--date 可指定）。`,
    ' */',
    "import type { GenPoolFilter } from './outFinder';",
    '',
    `export const GENERATED_GENPOOL_VERIFIED = '${verified}';`,
    '',
    'export const GENERATED_GENPOOL: Record<string, GenPoolFilter> = {',
  ];
  for (const id of [...matched.keys()].sort()) {
    const row = matched.get(id);
    const comment = String(row.name).replace(/\*\//g, '');
    lines.push(`  ${id}: ${emitFilter(row.filter)}, // ${comment}`);
  }
  lines.push('};', '');
  // 仓库门禁跑 prettier --check，生成物必须自带仓库格式（否则每次重生成都要手动补跑）
  const prettier = await import('prettier');
  const cfg = (await prettier.resolveConfig(outPath)) ?? {};
  const text = await prettier.format(lines.join('\n'), { ...cfg, filepath: outPath });
  fs.writeFileSync(outPath, text);
  console.log('wrote', matched.size, 'rules to', path.relative(root, outPath));
}
