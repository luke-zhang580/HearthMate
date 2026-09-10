/**
 * 从本机 Overwolf Firestone 扩展解包 RELATED_CARDS / DARK_GIFTS / 公开端点。
 * GitHub 上的 firestone 仓库滞后，不以 clone 为准。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

export const FIRESTONE_EXT_ID = 'lnknbakkpommmjjdnelmfbjjdbocfpnpbkijjnob';

const CARD_ID_VALUE = /^[A-Za-z][A-Za-z0-9_]{1,80}$/;
const MAX_RELATED_SOURCES = 20_000;
const MAX_RELATED_PER_SOURCE = 200;
const MAX_GROUP_CARDS = 400;

export interface FirestoneInstall {
  version: string;
  dir: string;
  relatedJs: string;
  mainJs?: string;
}

export interface FirestonePackEndpoints {
  discoveryPool?: string;
  arenaCards?: string;
  arenaDraft?: string;
  arenaClasses?: string;
  bgHero?: string;
  patches?: string;
}

export interface FirestonePack {
  version: string;
  extractedAt: number;
  related: Record<string, string[]>;
  groups: Record<string, string[]>;
  endpoints?: FirestonePackEndpoints;
}

export function compareFirestoneVersion(a: string, b: string): number {
  const as = a.split('.').map((n) => Number.parseInt(n, 10) || 0);
  const bs = b.split('.').map((n) => Number.parseInt(n, 10) || 0);
  const n = Math.max(as.length, bs.length);
  for (let i = 0; i < n; i++) {
    const d = (as[i] ?? 0) - (bs[i] ?? 0);
    if (d) return d;
  }
  return 0;
}

export function firestoneExtensionsRoot(
  localAppData = process.env.LOCALAPPDATA,
): string | undefined {
  if (!localAppData) return undefined;
  return path.join(localAppData, 'Overwolf', 'Extensions', FIRESTONE_EXT_ID);
}

/** 同前缀多份 chunk 时取 mtime 最新者（D-32：此前按文件大小取「最新」）；同 mtime 再按大小 */
function newestJs(dir: string, prefix: string): string | undefined {
  if (!fs.existsSync(dir)) return undefined;
  const hits = fs
    .readdirSync(dir)
    .filter((name) => name.startsWith(prefix) && name.endsWith('.js'))
    .map((name) => {
      const file = path.join(dir, name);
      const stat = fs.statSync(file);
      return { file, mtimeMs: stat.mtimeMs, size: stat.size };
    });
  hits.sort((a, b) => b.mtimeMs - a.mtimeMs || b.size - a.size);
  return hits[0]?.file;
}

export function findLocalFirestone(
  localAppData = process.env.LOCALAPPDATA,
): FirestoneInstall | undefined {
  const root = firestoneExtensionsRoot(localAppData);
  if (!root || !fs.existsSync(root)) return undefined;
  const versions: string[] = [];
  for (const name of fs.readdirSync(root)) {
    if (!/^\d+(?:\.\d+)*$/.test(name)) continue;
    if (fs.statSync(path.join(root, name)).isDirectory()) versions.push(name);
  }
  versions.sort(compareFirestoneVersion);
  const version = versions[versions.length - 1];
  if (!version) return undefined;
  const dir = path.join(root, version);
  const filesDir = path.join(dir, 'Files');
  const relatedJs = newestJs(filesDir, '64.');
  if (!relatedJs) return undefined;
  return {
    version,
    dir,
    relatedJs,
    mainJs: newestJs(filesDir, 'main.'),
  };
}

function parseCardIds(src: string): Map<string, string> {
  const out = new Map<string, string>();
  const re = /CardIds\["([^"]+)"\]\s*=\s*"([^"]+)"/g;
  for (const m of src.matchAll(re)) {
    const name = m[1];
    const id = m[2];
    if (!name || !id || !CARD_ID_VALUE.test(id)) continue;
    out.set(name, id);
  }
  return out;
}

function matchingBracket(src: string, openIdx: number, openCh: string, closeCh: string): number {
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

function cardIdRefRe(): RegExp {
  return /(?:[\w$]+)\.CardIds\.([A-Za-z0-9_]+)/g;
}

function parseListBody(
  body: string,
  cardIds: Map<string, string>,
  named: Map<string, string[]>,
): string[] | undefined {
  if (/\bfunction\b|=>/.test(body)) return undefined;
  const out: string[] = [];
  const seen = new Set<string>();
  const add = (id: string | undefined) => {
    if (!id || seen.has(id) || !CARD_ID_VALUE.test(id)) return;
    seen.add(id);
    out.push(id);
  };
  const spreadRe = /\.\.\.([A-Z][A-Z0-9_]*)/g;
  for (const m of body.matchAll(spreadRe)) {
    const group = named.get(m[1] ?? '');
    if (!group) continue;
    for (const id of group) add(id);
  }
  for (const m of body.matchAll(cardIdRefRe())) add(cardIds.get(m[1] ?? ''));
  const identOnly = body.trim();
  if (/^[A-Z][A-Z0-9_]*$/.test(identOnly)) {
    const group = named.get(identOnly);
    if (group) for (const id of group) add(id);
  }
  return out;
}

const NAMED_LIST_PASSES = 8;

function collectNamedListBodies(src: string): Map<string, string> {
  const raw = new Map<string, string>();
  const declRe = /(?:const\s+|exports\.)([A-Z][A-Z0-9_]*)\s*=\s*\[/g;
  for (const m of src.matchAll(declRe)) {
    const name = m[1];
    const open = m.index ?? 0;
    const bracket = src.indexOf('[', open + m[0].length - 1);
    if (!name || bracket < 0) continue;
    const close = matchingBracket(src, bracket, '[', ']');
    if (close < 0) continue;
    raw.set(name, src.slice(bracket + 1, close));
  }
  return raw;
}

/** 一轮具名组解析；返回本轮是否有新进展（有则需再跑一轮解析嵌套 spread） */
function resolveNamedListsPass(
  raw: Map<string, string>,
  cardIds: Map<string, string>,
  named: Map<string, string[]>,
): boolean {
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
  return progress;
}

function parseNamedCardLists(src: string, cardIds: Map<string, string>): Map<string, string[]> {
  const raw = collectNamedListBodies(src);
  const named = new Map<string, string[]>();
  for (let pass = 0; pass < NAMED_LIST_PASSES; pass++) {
    if (!resolveNamedListsPass(raw, cardIds, named)) break;
  }
  return named;
}

function parseRelatedObject(
  src: string,
  exportName: string,
  cardIds: Map<string, string>,
  named: Map<string, string[]>,
): Record<string, string[]> {
  const needle = `exports.${exportName} = {`;
  const start = src.indexOf(needle);
  if (start < 0) return {};
  const brace = src.indexOf('{', start);
  const end = matchingBracket(src, brace, '{', '}');
  if (end < 0) return {};
  const body = src.slice(brace + 1, end);
  const out: Record<string, string[]> = {};
  const keyRe = /\[(?:[\w$]+)\.CardIds\.([A-Za-z0-9_]+)\]\s*:/g;
  for (const m of body.matchAll(keyRe)) {
    const keyName = m[1];
    const sourceId = keyName ? cardIds.get(keyName) : undefined;
    if (!sourceId) continue;
    const after = (m.index ?? 0) + m[0].length;
    let i = after;
    while (i < body.length && /\s/.test(body[i] ?? '')) i++;
    const ch = body[i];
    let ids: string[] | undefined;
    if (ch === '[') {
      const close = matchingBracket(body, i, '[', ']');
      if (close < 0) continue;
      ids = parseListBody(body.slice(i + 1, close), cardIds, named);
    } else {
      const ident = /^([A-Z][A-Z0-9_]*)/.exec(body.slice(i));
      if (ident?.[1]) ids = named.get(ident[1])?.slice();
    }
    if (!ids || ids.length === 0) continue;
    const prev = out[sourceId] ?? [];
    const merged = [...prev];
    const seen = new Set(prev);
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

function mergeRelated(...maps: Record<string, string[]>[]): Record<string, string[]> {
  const out: Record<string, string[]> = {};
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

function firstHttps(src: string, re: RegExp): string | undefined {
  const m = src.match(re);
  if (!m?.[0]) return undefined;
  return m[0].replace(/[`'"]/g, '');
}

export function extractEndpointsFromMain(src: string): FirestonePackEndpoints {
  const endpoints: FirestonePackEndpoints = {};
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

export function extractFirestonePackFromSource(
  relatedJs: string,
  opts?: { version?: string; mainJs?: string; now?: number },
): FirestonePack {
  const cardIds = parseCardIds(relatedJs);
  const groups = Object.fromEntries(parseNamedCardLists(relatedJs, cardIds));
  const named = new Map(Object.entries(groups));
  const related = mergeRelated(
    parseRelatedObject(relatedJs, 'BG_RELATED_CARDS', cardIds, named),
    parseRelatedObject(relatedJs, 'JAIL_RELATED_CARDS', cardIds, named),
    parseRelatedObject(relatedJs, 'RELATED_CARDS_DATA', cardIds, named),
  );
  const pack: FirestonePack = {
    version: opts?.version ?? '0',
    extractedAt: opts?.now ?? Date.now(),
    related,
    groups,
  };
  if (opts?.mainJs) {
    const endpoints = extractEndpointsFromMain(opts.mainJs);
    if (Object.keys(endpoints).length) pack.endpoints = endpoints;
  }
  return pack;
}

export function extractFirestonePackFromInstall(install: FirestoneInstall): FirestonePack {
  const relatedJs = fs.readFileSync(install.relatedJs, 'utf8');
  let mainJs: string | undefined;
  if (install.mainJs && fs.existsSync(install.mainJs)) {
    mainJs = fs.readFileSync(install.mainJs, 'utf8');
  }
  return extractFirestonePackFromSource(relatedJs, {
    version: install.version,
    mainJs,
  });
}

/** 让出事件循环一拍（setImmediate），避免多 MB 全文正则连续占用主线程 */
function yieldToLoop(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}

/**
 * 分块异步解包（D-06 内部实现）：每个解析阶段（CardIds 表、具名组每一轮、三张 related 表、
 * 端点抓取）之间让出事件循环，供协调层在窗口创建后后台执行。结果与同步版本完全一致；
 * 同步 extractFirestonePackFromSource 保留给测试与 CLI。
 */
export async function extractFirestonePackFromSourceAsync(
  relatedJs: string,
  opts?: { version?: string; mainJs?: string; now?: number; yieldFn?: () => Promise<void> },
): Promise<FirestonePack> {
  const yieldFn = opts?.yieldFn ?? yieldToLoop;
  const cardIds = parseCardIds(relatedJs);
  await yieldFn();
  const raw = collectNamedListBodies(relatedJs);
  const named = new Map<string, string[]>();
  for (let pass = 0; pass < NAMED_LIST_PASSES; pass++) {
    if (!resolveNamedListsPass(raw, cardIds, named)) break;
    await yieldFn();
  }
  const groups = Object.fromEntries(named);
  const tables: Record<string, string[]>[] = [];
  for (const exportName of ['BG_RELATED_CARDS', 'JAIL_RELATED_CARDS', 'RELATED_CARDS_DATA']) {
    tables.push(parseRelatedObject(relatedJs, exportName, cardIds, named));
    await yieldFn();
  }
  const pack: FirestonePack = {
    version: opts?.version ?? '0',
    extractedAt: opts?.now ?? Date.now(),
    related: mergeRelated(...tables),
    groups,
  };
  if (opts?.mainJs) {
    const endpoints = extractEndpointsFromMain(opts.mainJs);
    if (Object.keys(endpoints).length) pack.endpoints = endpoints;
  }
  return pack;
}

/** 异步读盘 + 分块解包；协调层（bootStores）应在 whenReady 之后调用此版本 */
export async function extractFirestonePackFromInstallAsync(
  install: FirestoneInstall,
): Promise<FirestonePack> {
  const relatedJs = await fs.promises.readFile(install.relatedJs, 'utf8');
  let mainJs: string | undefined;
  if (install.mainJs) {
    try {
      mainJs = await fs.promises.readFile(install.mainJs, 'utf8');
    } catch {
      mainJs = undefined;
    }
  }
  return extractFirestonePackFromSourceAsync(relatedJs, { version: install.version, mainJs });
}

export function extractLocalFirestonePack(
  localAppData = process.env.LOCALAPPDATA,
): FirestonePack | undefined {
  const install = findLocalFirestone(localAppData);
  if (!install) return undefined;
  return extractFirestonePackFromInstall(install);
}
