/**
 * 炉石卡组码（deckstring）解码。
 * 格式：base64( 0x00, varint version, varint format, heroes[], x1 卡列表, x2 卡列表, (dbfId,count) 列表, 可选备牌区 )
 * 参考 HearthSim 社区对格式的公开描述。
 */

export interface SideboardCard {
  card: number;
  owner: number;
  count: number;
}

export interface DeckDefinition {
  format: number;
  heroes: number[];
  /** [dbfId, count] */
  cards: [number, number][];
  sideboards: SideboardCard[];
}

/**
 * 解析安全上限：真实卡组码远小于这些值（标准 30 张 / 雷纳索尔 40 张 / 单英雄），
 * 超限按畸形或恶意输入拒绝，避免超长 base64 让主进程空转、堆积超大数组。
 */
/** 解码后字节数上限（真实卡组码通常 <300 字节） */
const MAX_DECKSTRING_BYTES = 8192;
/** 在 Buffer.from 前限制 base64 文本，避免先分配超大缓冲区再检查。 */
const MAX_DECKSTRING_CHARS = Math.ceil(MAX_DECKSTRING_BYTES / 3) * 4;
/** 分享文本在 split 前限制总长。 */
const MAX_SHARE_TEXT_CHARS = 256 * 1024;
/** 英雄条目数上限（正常为 1） */
const MAX_HEROES = 4;
/** 单个卡牌列表条目数上限（构筑卡组唯一卡 ≤40） */
const MAX_LIST_ENTRIES = 120;
/** 主卡组（备牌区同限）总张数上限（含 count 求和） */
const MAX_TOTAL_CARDS = 60;
const DECKSTRING_VERSION = 1;
const MAX_VARINT = 0xffff_ffff;

class VarintReader {
  private pos = 0;
  constructor(private buf: Buffer) {}

  get eof(): boolean {
    return this.pos >= this.buf.length;
  }

  readByte(): number {
    if (this.eof) throw new Error('deckstring: unexpected end of data');
    return this.buf[this.pos++];
  }

  readVarint(): number {
    let result = 0;
    let multiplier = 1;
    for (let byteIndex = 0; byteIndex < 5; byteIndex++) {
      const b = this.readByte();
      const chunk = b & 0x7f;
      if (chunk > Math.floor((MAX_VARINT - result) / multiplier)) {
        throw new Error('deckstring: varint overflow');
      }
      result += chunk * multiplier;
      if ((b & 0x80) === 0) {
        if (byteIndex > 0 && chunk === 0) {
          throw new Error('deckstring: non-canonical varint');
        }
        return result;
      }
      multiplier *= 0x80;
    }
    throw new Error('deckstring: varint too long');
  }
}

/** 读列表条目数并校验上限，防止畸形计数导致解析循环空转 */
function readListLength(r: VarintReader, max: number = MAX_LIST_ENTRIES): number {
  const n = r.readVarint();
  if (n > max) throw new Error(`deckstring: list too long (${n})`);
  return n;
}

export function decodeDeckstring(code: string): DeckDefinition {
  if (typeof code !== 'string' || code.length > MAX_DECKSTRING_CHARS) {
    throw new Error('deckstring: too long');
  }
  const cleaned = code.trim();
  if (
    cleaned.length === 0 ||
    cleaned.length > MAX_DECKSTRING_CHARS ||
    cleaned.length % 4 === 1 ||
    !/^[A-Za-z0-9+/]+={0,2}$/.test(cleaned) ||
    (cleaned.includes('=') && cleaned.length % 4 !== 0)
  ) {
    throw new Error('deckstring: invalid base64');
  }
  const buf = Buffer.from(cleaned, 'base64');
  const canonical = buf.toString('base64').replace(/=+$/, '');
  if (canonical !== cleaned.replace(/=+$/, '')) {
    throw new Error('deckstring: invalid base64');
  }
  if (buf.length < 4) throw new Error('deckstring: too short');
  if (buf.length > MAX_DECKSTRING_BYTES) throw new Error('deckstring: too long');
  const r = new VarintReader(buf);
  if (r.readByte() !== 0) throw new Error('deckstring: bad header byte');
  const version = r.readVarint();
  if (version !== DECKSTRING_VERSION) {
    throw new Error(`deckstring: unsupported version ${version}`);
  }
  const format = r.readVarint();
  if (format <= 0) throw new Error('deckstring: invalid format');

  const heroes: number[] = [];
  const heroCount = readListLength(r, MAX_HEROES);
  if (heroCount === 0) throw new Error('deckstring: missing hero');
  for (let i = 0; i < heroCount; i++) {
    const hero = r.readVarint();
    if (hero <= 0) throw new Error('deckstring: invalid hero');
    heroes.push(hero);
  }

  const cards: [number, number][] = [];
  const cardIndex = new Map<number, number>();
  let total = 0;
  // 同 dbfId 出现在 x1 / x2 / n 多个列表时合并张数（D-12）：同一副牌的不同编码解出同一牌表
  const addCard = (dbfId: number, count: number): void => {
    if (dbfId <= 0 || count <= 0) throw new Error('deckstring: invalid card entry');
    total += count;
    if (total > MAX_TOTAL_CARDS) throw new Error('deckstring: too many cards');
    const at = cardIndex.get(dbfId);
    if (at !== undefined) cards[at][1] += count;
    else {
      cardIndex.set(dbfId, cards.length);
      cards.push([dbfId, count]);
    }
  };
  const n1 = readListLength(r);
  for (let i = 0; i < n1; i++) addCard(r.readVarint(), 1);
  const n2 = readListLength(r);
  for (let i = 0; i < n2; i++) addCard(r.readVarint(), 2);
  const nn = readListLength(r);
  for (let i = 0; i < nn; i++) {
    const id = r.readVarint();
    const count = r.readVarint();
    addCard(id, count);
  }

  // 备牌区（如"音乐会主唱"ETC、"千变机甲"Zilliax）。
  // 0 是显式“无备牌区”尾标；旧码也可能在主卡列表后直接 EOF。
  const sideboards: SideboardCard[] = [];
  if (!r.eof) {
    const sideboardVersion = r.readVarint();
    if (sideboardVersion === 1) {
      let sbTotal = 0;
      const sbIndex = new Map<string, number>();
      const addSideboard = (card: number, owner: number, count: number): void => {
        if (card <= 0 || owner <= 0 || count <= 0) {
          throw new Error('deckstring: invalid sideboard entry');
        }
        sbTotal += count;
        if (sbTotal > MAX_TOTAL_CARDS) throw new Error('deckstring: too many sideboard cards');
        const key = `${owner}:${card}`;
        const at = sbIndex.get(key);
        if (at !== undefined) sideboards[at].count += count;
        else {
          sbIndex.set(key, sideboards.length);
          sideboards.push({ card, owner, count });
        }
      };
      const s1 = readListLength(r);
      for (let i = 0; i < s1; i++) addSideboard(r.readVarint(), r.readVarint(), 1);
      const s2 = readListLength(r);
      for (let i = 0; i < s2; i++) addSideboard(r.readVarint(), r.readVarint(), 2);
      const sn = readListLength(r);
      // count>2 备牌字段序以暴雪反编译 ShareableDeck#Serialize_WriteSideBoardCards 为准：
      // (count, card, owner)。Firestone 库 encode 写此序、decode 却按 (card,count,owner) 读，
      // 自相矛盾；现实中 count>2 备牌暂不存在，无兼容包袱。
      for (let i = 0; i < sn; i++) {
        const count = r.readVarint();
        const card = r.readVarint();
        const owner = r.readVarint();
        addSideboard(card, owner, count);
      }
    } else if (sideboardVersion !== 0) {
      throw new Error(`deckstring: unsupported trailing section ${sideboardVersion}`);
    }
  }
  if (!r.eof) throw new Error('deckstring: trailing data');

  return { format, heroes, cards, sideboards };
}

class VarintWriter {
  private bytes: number[] = [];

  writeByte(n: number): void {
    this.bytes.push(n & 0xff);
  }

  writeVarint(n: number): void {
    // D-11：此前 `n >>> 0` 静默截断，dbfId 4294967301 会编成等价于 5 的合法卡组码
    if (!Number.isInteger(n) || n < 0 || n > MAX_VARINT) {
      throw new Error(`deckstring: varint out of range (${n})`);
    }
    let v = n;
    for (;;) {
      const chunk = v & 0x7f;
      v >>>= 7;
      if (v) this.bytes.push(chunk | 0x80);
      else {
        this.bytes.push(chunk);
        return;
      }
    }
  }

  toBuffer(): Buffer {
    return Buffer.from(this.bytes);
  }
}

function sortIds(ids: number[]): number[] {
  return [...ids].sort((a, b) => a - b);
}

/**
 * 编码卡组码。英雄 / 1 张 / 2 张 / n 张按 dbfId 升序写出，因此同一套牌多次编码结果稳定。
 * 与 decodeDeckstring **非严格对偶**（D-34 注明）：decode 合并重复 dbfId、encode 重排顺序，
 * 故 decode(encode(d)).cards 与 d.cards 可能顺序不同、重复项已合并；牌表语义等价，
 * 比较请用 deckListFingerprint 而不是文本相等。
 */
export function encodeDeckstring(def: DeckDefinition): string {
  if (!def.heroes.length) throw new Error('deckstring: missing hero');
  if (def.heroes.length > MAX_HEROES) throw new Error('deckstring: too many heroes');
  if (def.format <= 0) throw new Error('deckstring: invalid format');
  let total = 0;
  const ones: number[] = [];
  const twos: number[] = [];
  const rest: [number, number][] = [];
  for (const [dbfId, count] of def.cards) {
    if (dbfId <= 0 || count <= 0) throw new Error('deckstring: invalid card entry');
    total += count;
    if (total > MAX_TOTAL_CARDS) throw new Error('deckstring: too many cards');
    if (count === 1) ones.push(dbfId);
    else if (count === 2) twos.push(dbfId);
    else rest.push([dbfId, count]);
  }
  const w = new VarintWriter();
  w.writeByte(0);
  w.writeVarint(DECKSTRING_VERSION);
  w.writeVarint(def.format);
  w.writeVarint(def.heroes.length);
  for (const hero of def.heroes) {
    if (hero <= 0) throw new Error('deckstring: invalid hero');
    w.writeVarint(hero);
  }
  const s1 = sortIds(ones);
  w.writeVarint(s1.length);
  for (const id of s1) w.writeVarint(id);
  const s2 = sortIds(twos);
  w.writeVarint(s2.length);
  for (const id of s2) w.writeVarint(id);
  rest.sort((a, b) => a[0] - b[0]);
  w.writeVarint(rest.length);
  for (const [id, count] of rest) {
    w.writeVarint(id);
    w.writeVarint(count);
  }
  if (def.sideboards.length) {
    let sbTotal = 0;
    const sb1: [number, number][] = [];
    const sb2: [number, number][] = [];
    const sbN: SideboardCard[] = [];
    for (const row of def.sideboards) {
      if (row.card <= 0 || row.owner <= 0 || row.count <= 0) {
        throw new Error('deckstring: invalid sideboard entry');
      }
      sbTotal += row.count;
      if (sbTotal > MAX_TOTAL_CARDS) throw new Error('deckstring: too many sideboard cards');
      if (row.count === 1) sb1.push([row.card, row.owner]);
      else if (row.count === 2) sb2.push([row.card, row.owner]);
      else sbN.push(row);
    }
    w.writeVarint(1);
    sb1.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    w.writeVarint(sb1.length);
    for (const [card, owner] of sb1) {
      w.writeVarint(card);
      w.writeVarint(owner);
    }
    sb2.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    w.writeVarint(sb2.length);
    for (const [card, owner] of sb2) {
      w.writeVarint(card);
      w.writeVarint(owner);
    }
    sbN.sort((a, b) => a.card - b.card || a.owner - b.owner);
    w.writeVarint(sbN.length);
    // 与解码同序 (count, card, owner)，依据见 decode 备牌区注释。
    for (const row of sbN) {
      w.writeVarint(row.count);
      w.writeVarint(row.card);
      w.writeVarint(row.owner);
    }
  }
  return w.toBuffer().toString('base64');
}

/**
 * 卡组「牌表指纹」：同英雄、同格式、同主牌/备牌张数视为同一套（忽略码文本差异）。
 * 解不出码时返回 undefined，调用方回退原始 deckCode。
 */
export function deckListFingerprint(code: string | undefined | null): string | undefined {
  if (!code || typeof code !== 'string') return undefined;
  const extracted = extractDeckstring(code) ?? code.trim();
  try {
    const d = decodeDeckstring(extracted);
    const heroes = [...d.heroes].sort((a, b) => a - b);
    const cards = [...d.cards].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    const sideboards = [...d.sideboards].sort(
      (a, b) => a.owner - b.owner || a.card - b.card || a.count - b.count,
    );
    return JSON.stringify([d.format, heroes, cards, sideboards]);
  } catch {
    return undefined;
  }
}

export function matchesShareDeckList(a: string | undefined, b: string | undefined): boolean {
  if (!a || !b) return false;
  if (a === b) return true;
  const fa = deckListFingerprint(a);
  const fb = deckListFingerprint(b);
  return !!fa && fa === fb;
}

/** 从一段文本中提取第一个疑似卡组码的行（支持粘贴整个"分享卡组"文本） */
export function extractDeckstring(text: string): string | null {
  if (typeof text !== 'string' || text.length > MAX_SHARE_TEXT_CHARS) return null;
  for (const line of text.split(/\r?\n/)) {
    const t = line.trim();
    if (!t || t.startsWith('#')) continue;
    if (/^[A-Za-z0-9+/=]{16,}$/.test(t)) {
      try {
        decodeDeckstring(t);
        return t;
      } catch {
        /* 继续找下一行 */
      }
    }
  }
  return null;
}

/** 分享文本优先抽出卡组码；没有合法码则回退整段 trim */
export function preferredDeckstring(text: string): string {
  return extractDeckstring(text) ?? text.trim();
}

/**
 * 剪贴板轮询：文本未变则跳过；抽出卡组码且与当前卡组不同才通知。
 * lastText 始终更新，避免同一段无效文本反复解码。
 */
export function clipboardDeckIfChanged(
  text: string,
  lastText: string,
  currentCode: string | undefined,
): { lastText: string; notify?: string } {
  if (text === lastText) return { lastText };
  const code = extractDeckstring(text);
  if (!code) return { lastText: text };
  const currentNorm = currentCode ? (extractDeckstring(currentCode) ?? currentCode) : '';
  if (code === currentNorm) return { lastText: text };
  return { lastText: text, notify: code };
}

export function clipboardDeckShouldNotify(notify: string | undefined): notify is string {
  return !!notify;
}

/** 基础英雄 cardId（职业 → HERO_NN），供战绩导入对手卡组等编码路径使用 */
export const BASIC_HERO_CARD_ID: Record<string, string> = {
  WARRIOR: 'HERO_01',
  SHAMAN: 'HERO_02',
  ROGUE: 'HERO_03',
  PALADIN: 'HERO_04',
  HUNTER: 'HERO_05',
  DRUID: 'HERO_06',
  WARLOCK: 'HERO_07',
  MAGE: 'HERO_08',
  PRIEST: 'HERO_09',
  DEMONHUNTER: 'HERO_10',
  DEATHKNIGHT: 'HERO_11',
};

export function heroDbfForClass(
  klass: string | undefined,
  lookup: (cardId: string) => { dbfId?: number } | undefined,
): number | undefined {
  if (!klass) return undefined;
  const id = BASIC_HERO_CARD_ID[klass.toUpperCase()];
  return id ? lookup(id)?.dbfId : undefined;
}

/** 把战绩已打出牌转成组卡条目（张数夹到 1–2，便于编码卡组码） */
export function playedToDeckCards(
  played: readonly { cardId: string; count: number }[],
  lookup: (cardId: string) => { dbfId?: number } | undefined,
): [number, number][] {
  const out: [number, number][] = [];
  for (const p of played) {
    const dbf = lookup(p.cardId)?.dbfId;
    if (!dbf) continue;
    out.push([dbf, Math.max(1, Math.min(2, p.count))]);
  }
  return out;
}
