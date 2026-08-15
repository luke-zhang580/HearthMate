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
  let total = 0;
  const addCard = (dbfId: number, count: number): void => {
    if (dbfId <= 0 || count <= 0) throw new Error('deckstring: invalid card entry');
    total += count;
    if (total > MAX_TOTAL_CARDS) throw new Error('deckstring: too many cards');
    cards.push([dbfId, count]);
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
      const addSideboard = (card: number, owner: number, count: number): void => {
        if (card <= 0 || owner <= 0 || count <= 0) {
          throw new Error('deckstring: invalid sideboard entry');
        }
        sbTotal += count;
        if (sbTotal > MAX_TOTAL_CARDS) throw new Error('deckstring: too many sideboard cards');
        sideboards.push({ card, owner, count });
      };
      const s1 = readListLength(r);
      for (let i = 0; i < s1; i++) addSideboard(r.readVarint(), r.readVarint(), 1);
      const s2 = readListLength(r);
      for (let i = 0; i < s2; i++) addSideboard(r.readVarint(), r.readVarint(), 2);
      const sn = readListLength(r);
      for (let i = 0; i < sn; i++) {
        const card = r.readVarint();
        const count = r.readVarint();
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

export function preferredDeckstringOrNull(text: string): string | null {
  return preferredDeckstring(text) || null;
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
  const currentNorm = currentCode ? extractDeckstring(currentCode) ?? currentCode : '';
  if (code === currentNorm) return { lastText: text };
  return { lastText: text, notify: code };
}

export function clipboardDeckShouldNotify(notify: string | undefined): notify is string {
  return !!notify;
}
