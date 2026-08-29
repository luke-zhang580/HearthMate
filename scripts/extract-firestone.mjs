/**
 * 独立解包入口：不经 tsc，直接读本机 Firestone webpack 写出 data/firestone-pack.json。
 * 解析口径与 src/main/firestoneExtract.ts 对齐。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

const FIRESTONE_EXT_ID = 'lnknbakkpommmjjdnelmfbjjdbocfpnpbkijjnob';
const CARD_ID_VALUE = /^[A-Za-z][A-Za-z0-9_]{1,80}$/;
const MAX_RELATED_SOURCES = 20_000;
const MAX_RELATED_PER_SOURCE = 200;
const MAX_GROUP_CARDS = 400;

function compareVersion(a, b) {
  const as = a.split('.').map((n) => Number.parseInt(n, 10) || 0);
  const bs = b.split('.').map((n) => Number.parseInt(n, 10) || 0);
  const n = Math.max(as.length, bs.length);
  for (let i = 0; i < n; i++) {
    const d = (as[i] ?? 0) - (bs[i] ?? 0);
    if (d) return d;
  }
  return 0;
}

function newestJs(dir, prefix) {
  if (!fs.existsSync(dir)) return undefined;
  const hits = fs
    .readdirSync(dir)
    .filter((name) => name.startsWith(prefix) && name.endsWith('.js'))
    .map((name) => path.join(dir, name));
  hits.sort((a, b) => fs.statSync(b).size - fs.statSync(a).size);
  return hits[0];
}

function findInstall() {
  const local = process.env.LOCALAPPDATA;
  if (!local) return undefined;
  const root = path.join(local, 'Overwolf', 'Extensions', FIRESTONE_EXT_ID);
  if (!fs.existsSync(root)) return undefined;
  const versions = fs
    .readdirSync(root)
    .filter(
      (name) => /^\d+(?:\.\d+)*$/.test(name) && fs.statSync(path.join(root, name)).isDirectory(),
    );
  versions.sort(compareVersion);
  const version = versions[versions.length - 1];
  if (!version) return undefined;
  const dir = path.join(root, version);
  const filesDir = path.join(dir, 'Files');
  const relatedJs = newestJs(filesDir, '64.');
  if (!relatedJs) return undefined;
  return { version, relatedJs, mainJs: newestJs(filesDir, 'main.') };
}

function matchingBracket(src, openIdx, openCh, closeCh) {
  let depth = 0;
  for (let i = openIdx; i < src.length; i++) {
    const ch = src[i];
    if (ch === openCh) depth++;
    else if (ch === closeCh) {
      depth--;
      if (depth === 0) return i;
    } else if (ch === '"' || ch === "'" || ch === '`') {
      const q = ch;
      i++;
      while (i < src.length && src[i] !== q) {
        if (src[i] === '\\') i++;
        i++;
      }
    }
  }
  return -1;
}

function parseCardIds(src) {
  const out = new Map();
  const re = /CardIds\["([^"]+)"\]\s*=\s*"([^"]+)"/g;
  for (const m of src.matchAll(re)) {
    if (CARD_ID_VALUE.test(m[2])) out.set(m[1], m[2]);
  }
  return out;
}

function cardIdRefRe() {
  return /(?:[\w$]+)\.CardIds\.([A-Za-z0-9_]+)/g;
}

function parseListBody(body, cardIds, named) {
  if (/\bfunction\b|=>/.test(body)) return undefined;
  const out = [];
  const seen = new Set();
  const add = (id) => {
    if (!id || seen.has(id) || !CARD_ID_VALUE.test(id)) return;
    seen.add(id);
    out.push(id);
  };
  for (const m of body.matchAll(/\.\.\.([A-Z][A-Z0-9_]*)/g)) {
    for (const id of named.get(m[1]) ?? []) add(id);
  }
  for (const m of body.matchAll(cardIdRefRe())) add(cardIds.get(m[1]));
  const identOnly = body.trim();
  if (/^[A-Z][A-Z0-9_]*$/.test(identOnly)) {
    for (const id of named.get(identOnly) ?? []) add(id);
  }
  return out;
}

function parseNamedCardLists(src, cardIds) {
  const raw = new Map();
  const declRe = /(?:const\s+|exports\.)([A-Z][A-Z0-9_]*)\s*=\s*\[/g;
  for (const m of src.matchAll(declRe)) {
    const open = src.indexOf('[', (m.index ?? 0) + m[0].length - 1);
    if (open < 0) continue;
    const close = matchingBracket(src, open, '[', ']');
    if (close < 0) continue;
    raw.set(m[1], src.slice(open + 1, close));
  }
  const named = new Map();
  for (let pass = 0; pass < 8; pass++) {
    let progress = false;
    for (const [name, body] of raw) {
      const resolved = parseListBody(body, cardIds, named);
      if (!resolved) continue;
      const prev = named.get(name);
      if (!prev || prev.length < resolved.length) {
        named.set(name, resolved.slice(0, MAX_GROUP_CARDS));
        progress = true;
      }
    }
    if (!progress) break;
  }
  return named;
}

function parseRelatedObject(src, exportName, cardIds, named) {
  const needle = `exports.${exportName} = {`;
  const start = src.indexOf(needle);
  if (start < 0) return {};
  const brace = src.indexOf('{', start);
  const end = matchingBracket(src, brace, '{', '}');
  if (end < 0) return {};
  const body = src.slice(brace + 1, end);
  const out = {};
  const keyRe = /\[(?:[\w$]+)\.CardIds\.([A-Za-z0-9_]+)\]\s*:/g;
  for (const m of body.matchAll(keyRe)) {
    const sourceId = cardIds.get(m[1]);
    if (!sourceId) continue;
    let i = (m.index ?? 0) + m[0].length;
    while (i < body.length && /\s/.test(body[i])) i++;
    let ids;
    if (body[i] === '[') {
      const close = matchingBracket(body, i, '[', ']');
      if (close < 0) continue;
      ids = parseListBody(body.slice(i + 1, close), cardIds, named);
    } else {
      const ident = /^([A-Z][A-Z0-9_]*)/.exec(body.slice(i));
      if (ident) ids = named.get(ident[1])?.slice();
    }
    if (!ids?.length) continue;
    const prev = out[sourceId] ?? [];
    const seen = new Set(prev);
    const merged = [...prev];
    for (const id of ids) {
      if (id === sourceId || seen.has(id)) continue;
      seen.add(id);
      merged.push(id);
      if (merged.length >= MAX_RELATED_PER_SOURCE) break;
    }
    if (merged.length) out[sourceId] = merged;
    if (Object.keys(out).length >= MAX_RELATED_SOURCES) break;
  }
  return out;
}

function mergeRelated(...maps) {
  const out = {};
  for (const map of maps) {
    for (const [src, ids] of Object.entries(map)) {
      const prev = out[src] ?? [];
      const seen = new Set(prev);
      const merged = [...prev];
      for (const id of ids) {
        if (id === src || seen.has(id)) continue;
        seen.add(id);
        merged.push(id);
        if (merged.length >= MAX_RELATED_PER_SOURCE) break;
      }
      if (merged.length) out[src] = merged;
    }
  }
  return out;
}

function firstHttps(src, re) {
  const m = src.match(re);
  return m?.[0]?.replace(/[`'"]/g, '');
}

function extractEndpoints(src) {
  const endpoints = {};
  const discovery = firstHttps(
    src,
    /https:\/\/static\.zerotoheroes\.com\/api\/arena\/stats\/discover\/[^\s'"`]+/,
  );
  if (discovery) endpoints.discoveryPool = discovery;
  const cards = firstHttps(
    src,
    /https:\/\/static\.zerotoheroes\.com\/api\/arena\/stats\/cards\/[^\s'"`]+/,
  );
  if (cards) endpoints.arenaCards = cards;
  const draft = firstHttps(
    src,
    /https:\/\/static\.zerotoheroes\.com\/api\/arena\/stats\/draft\/[^\s'"`]+/,
  );
  if (draft) endpoints.arenaDraft = draft;
  const classes = firstHttps(
    src,
    /https:\/\/static\.zerotoheroes\.com\/api\/arena\/stats\/classes\/[^\s'"`]+/,
  );
  if (classes) endpoints.arenaClasses = classes;
  const bg = firstHttps(
    src,
    /https:\/\/static\.zerotoheroes\.com\/api\/bgs\/hero-stats\/%mmr-folder%[^\s'"`]*/,
  );
  if (bg) endpoints.bgHero = bg;
  const patches = firstHttps(
    src,
    /https:\/\/static\.zerotoheroes\.com\/hearthstone\/data\/patches\.json/,
  );
  if (patches) endpoints.patches = patches;
  return endpoints;
}

const install = findInstall();
if (!install) {
  console.error('local Firestone Overwolf extension not found');
  process.exit(1);
}
console.log(`extracting Firestone ${install.version}`);
const relatedJs = fs.readFileSync(install.relatedJs, 'utf8');
const cardIds = parseCardIds(relatedJs);
const named = parseNamedCardLists(relatedJs, cardIds);
const related = mergeRelated(
  parseRelatedObject(relatedJs, 'BG_RELATED_CARDS', cardIds, named),
  parseRelatedObject(relatedJs, 'JAIL_RELATED_CARDS', cardIds, named),
  parseRelatedObject(relatedJs, 'RELATED_CARDS_DATA', cardIds, named),
);
const pack = {
  version: install.version,
  extractedAt: Date.now(),
  related,
  groups: Object.fromEntries(named),
};
if (install.mainJs) {
  pack.endpoints = extractEndpoints(fs.readFileSync(install.mainJs, 'utf8'));
}
const out = path.join(process.cwd(), 'data', 'firestone-pack.json');
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, JSON.stringify(pack));
console.log(
  `done: ${Object.keys(pack.related).length} related, ${named.size} groups, DARK_GIFTS=${named.get('DARK_GIFTS')?.length ?? 0} -> ${out}`,
);
