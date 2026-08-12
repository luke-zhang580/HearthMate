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
    let shift = 0;
    for (;;) {
      const b = this.readByte();
      result |= (b & 0x7f) << shift;
      if ((b & 0x80) === 0) break;
      shift += 7;
      if (shift > 35) throw new Error('deckstring: varint too long');
    }
    return result >>> 0;
  }
}

export function decodeDeckstring(code: string): DeckDefinition {
  const cleaned = code.trim();
  const buf = Buffer.from(cleaned, 'base64');
  if (buf.length < 4) throw new Error('deckstring: too short');
  const r = new VarintReader(buf);
  if (r.readByte() !== 0) throw new Error('deckstring: bad header byte');
  r.readVarint(); // version
  const format = r.readVarint();

  const heroes: number[] = [];
  const heroCount = r.readVarint();
  for (let i = 0; i < heroCount; i++) heroes.push(r.readVarint());

  const cards: [number, number][] = [];
  const n1 = r.readVarint();
  for (let i = 0; i < n1; i++) cards.push([r.readVarint(), 1]);
  const n2 = r.readVarint();
  for (let i = 0; i < n2; i++) cards.push([r.readVarint(), 2]);
  const nn = r.readVarint();
  for (let i = 0; i < nn; i++) {
    const id = r.readVarint();
    const count = r.readVarint();
    cards.push([id, count]);
  }

  // 备牌区（如"音乐会主唱"ETC、"千变机甲"Zilliax）：解析失败时不影响主卡组
  const sideboards: SideboardCard[] = [];
  try {
    if (!r.eof && r.readVarint() === 1) {
      const s1 = r.readVarint();
      for (let i = 0; i < s1; i++) sideboards.push({ card: r.readVarint(), owner: r.readVarint(), count: 1 });
      const s2 = r.readVarint();
      for (let i = 0; i < s2; i++) sideboards.push({ card: r.readVarint(), owner: r.readVarint(), count: 2 });
      const sn = r.readVarint();
      for (let i = 0; i < sn; i++) {
        const card = r.readVarint();
        const count = r.readVarint();
        const owner = r.readVarint();
        sideboards.push({ card, owner, count });
      }
    }
  } catch {
    // 忽略备牌区解析错误
  }

  return { format, heroes, cards, sideboards };
}

/** 从一段文本中提取第一个疑似卡组码的行（支持粘贴整个"分享卡组"文本） */
export function extractDeckstring(text: string): string | null {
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
