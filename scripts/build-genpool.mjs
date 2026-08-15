/**
 * 从 HearthstoneJSON collectible 扫描可声明式编码的 Discover / 随机生成池。
 * 无法用现有过滤器表示的卡（Choose One 双池、从牌库、另一职业、局内状态）跳过。
 */
const url = 'https://api.hearthstonejson.com/v1/latest/enUS/cards.collectible.json';
const res = await fetch(url);
if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
const cards = await res.json();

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
  const re =
    /\b(?:Discover|Add|Summon|Get|Cast)\b[^.]{0,160}?(?:Discover (?:a |an |two |three )?|Add (?:a |an |two |three )?random |Summon (?:a |an |two |three )?random |Get (?:a |an |two |three )?random |Cast a random )([^.]{2,120})/gi;
  let m;
  const src = text;
  const simple = [
    ...src.matchAll(/\bDiscover (?:a |an |two |three )?([^.!]+)/gi),
    ...src.matchAll(/\bAdd (?:a |an |two |three )?random ([^.!]+)/gi),
    ...src.matchAll(/\bSummon (?:a |an |two |three )?random ([^.!]+)/gi),
    ...src.matchAll(/\bGet (?:a |an |two |three )?random ([^.!]+)/gi),
    ...src.matchAll(/\bCast a random ([^.!]+)/gi),
    ...src.matchAll(/\bAdd (?:a |an |two |three )?(\d+-Cost [^.]{2,80} from your class)/gi),
    ...src.matchAll(/\bGet \d+ random cards? \(([^)]+)\)/gi),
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
  if (/\banother class\b|\bother class(?:es)?\b|\bfrom another class\b|\bdifferent class/i.test(`${s} ${body}`)) {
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
    const parts = s
      .split(/\s*,\s*|\s+or\s+/i)
      .map((p) => p.replace(/^(?:a |an |Discover )/i, '').trim())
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
      return { filter };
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

  const trio =
    s.match(
      /\b(Hunter|Mage|Druid), (Paladin|Priest|Rogue), or (Warrior|Warlock|Shaman) cards?\b/i,
    );
  if (trio) {
    filter.types = ['MINION', 'SPELL', 'WEAPON'];
    filter.poolClasses = [CLASSES[trio[1].toLowerCase()], CLASSES[trio[2].toLowerCase()], CLASSES[trio[3].toLowerCase()]];
    delete filter.anyClass;
    delete filter.classOnly;
    return { filter };
  }

  const oneClass = s.match(
    /\b(Druid|Hunter|Mage|Paladin|Priest|Rogue|Shaman|Warlock|Warrior|Demon Hunter|Death Knight) (minions?|spells?|weapons?|cards?)\b/i,
  );
  if (oneClass) {
    filter.poolClasses = [CLASSES[oneClass[1].toLowerCase()]];
    const noun = oneClass[2].toLowerCase();
    if (noun.startsWith('minion')) filter.type = 'MINION';
    else if (noun.startsWith('spell')) filter.type = 'SPELL';
    else if (noun.startsWith('weapon')) filter.types = ['WEAPON'];
    else filter.types = ['MINION', 'SPELL', 'WEAPON'];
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

  if (leftover && leftover.length > 2) return { skip: `leftover:${leftover}` };

  const keys = Object.keys(filter);
  if (keys.length === 0) return { skip: 'empty-filter' };
  return { filter };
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
    if (/\bDiscover\b/i.test(text) || /\brandom\b/i.test(text)) skipped.push({ id: c.id, name: c.name, reason: 'no-clause', text });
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

console.log(JSON.stringify({
  matched: matched.size,
  skipped: skipped.length,
  conflicts: conflicts.length,
  skipReasons: Object.entries(byReason).sort((a, b) => b[1] - a[1]).slice(0, 25),
  sampleSkip: skipped.slice(0, 30),
  sampleMatch: [...matched.values()].slice(0, 20),
}, null, 2));

const fs = await import('node:fs');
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

const lines = [
  '/**',
  ' * 由 scripts/build-genpool.mjs 根据 HearthstoneJSON cards.collectible.json 生成。',
  ' * 只收录能用声明式过滤器表示的 Discover / 随机生成池。不要手改。',
  ' */',
  "import type { GenPoolFilter } from './outFinder';",
  '',
  'export const GENERATED_GENPOOL: Record<string, GenPoolFilter> = {',
];
for (const id of [...matched.keys()].sort()) {
  const row = matched.get(id);
  const comment = String(row.name).replace(/\*\//g, '');
  lines.push(`  ${id}: ${emitFilter(row.filter)}, // ${comment}`);
}
lines.push('};', '');
fs.writeFileSync('src/main/hs/genPoolGenerated.ts', lines.join('\n'));
console.log('wrote', matched.size, 'rules to src/main/hs/genPoolGenerated.ts');
