/**
 * 卡组「牌表指纹」：渲染层与 Rust `hm_core::deckstring::deck_list_fingerprint` 同口径（A3-07）。
 *
 * 为什么渲染层要自己算：悬浮层切换卡组时要回答「当前这套是卡组库里的哪一套」，此前按
 * **卡组码文本**比较（`d.code === state.deck.code`）。同一张牌表可以有不止一种合法编码——
 * 游戏客户端 / HearthSim 与本仓编码器在多 owner 备牌区的排序键不同（E.T.C. + 千变机甲同卡组），
 * 旧码还可能少一个尾部 `0x00`——文本一不同，就认不出组卡器存下的那一套。
 * 指纹只看「格式 + 英雄 + 主牌张数 + 备牌张数」，与码怎么排无关。
 *
 * 口径逐条对齐 Rust（`crates/hm-core/src/deckstring.rs`）：
 *   · 先从分享文本里抽码（`extract_deckstring`），抽不到退回整段 trim；
 *   · 解码的校验一条不少（base64 规范性、varint 规范性、列表 / 张数上限、尾段版本、多余字节），
 *     任何一条不过就返回 null——调用方据此退回文本比较，不会把两个坏码当成同一套；
 *   · 同 dbfId 出现在多个列表时合并张数；备牌按 (owner, card) 合并；
 *   · 产物 = `JSON.stringify([format, heroes↑, cards↑, sideboards↑(owner, card, count)])`，
 *     备牌对象键序固定 card / owner / count——与 Rust serde 输出逐字符相同
 *     （src/test/deckFingerprint.test.ts 拿 fixtures/golden/deckstring 的金标对拍）。
 *
 * 多 owner 备牌区的**编码**口径（排序键、count>2 字段序）仍待真机拿一份官方码确认，
 * 本模块不编码，只解码后比较，所以不受那条悬案影响。
 */

const MAX_DECKSTRING_BYTES = 8192;
const MAX_DECKSTRING_CHARS = Math.ceil(MAX_DECKSTRING_BYTES / 3) * 4;
const MAX_SHARE_TEXT_CHARS = 256 * 1024;
const MAX_HEROES = 4;
const MAX_LIST_ENTRIES = 120;
const MAX_TOTAL_CARDS = 60;
const DECKSTRING_VERSION = 1;
const MAX_VARINT = 0xffffffff;

export interface DeckListDefinition {
  format: number;
  heroes: number[];
  /** `[dbfId, count]` */
  cards: [number, number][];
  sideboards: { card: number; owner: number; count: number }[];
}

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

function b64Value(c: string): number {
  return B64.indexOf(c);
}

/** 去掉尾部 `=` 后的 base64 → 字节；非法字符 / 非法余数返回 null */
function b64Decode(body: string): number[] | null {
  if (body.length % 4 === 1) return null;
  const out: number[] = [];
  let acc = 0;
  let bits = 0;
  for (const c of body) {
    const v = b64Value(c);
    if (v < 0) return null;
    acc = ((acc << 6) | v) & 0xffffff;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push((acc >> bits) & 0xff);
    }
  }
  return out;
}

/** 标准 base64（带 `=`），用来拒绝非规范补位（与 Rust / TS 旧实现同一招） */
function b64Encode(bytes: readonly number[]): string {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    const b0 = bytes[i]!;
    const b1 = bytes[i + 1] ?? 0;
    const b2 = bytes[i + 2] ?? 0;
    const n = (b0 << 16) | (b1 << 8) | b2;
    out += B64[(n >> 18) & 0x3f]! + B64[(n >> 12) & 0x3f]!;
    out += i + 1 < bytes.length ? B64[(n >> 6) & 0x3f]! : '=';
    out += i + 2 < bytes.length ? B64[n & 0x3f]! : '=';
  }
  return out;
}

class Reader {
  private pos = 0;
  constructor(private readonly buf: readonly number[]) {}
  eof(): boolean {
    return this.pos >= this.buf.length;
  }
  byte(): number {
    if (this.pos >= this.buf.length) throw new Error('eof');
    return this.buf[this.pos++]!;
  }
  /** 5 字节上限、溢出检查、非规范尾字节检查（Rust `read_varint` 逐条件对应） */
  varint(): number {
    let result = 0;
    let multiplier = 1;
    for (let i = 0; i < 5; i += 1) {
      const b = this.byte();
      const chunk = b & 0x7f;
      if (chunk > Math.floor((MAX_VARINT - result) / multiplier)) throw new Error('overflow');
      result += chunk * multiplier;
      if ((b & 0x80) === 0) {
        if (i > 0 && chunk === 0) throw new Error('non-canonical');
        return result;
      }
      multiplier *= 0x80;
    }
    throw new Error('too long');
  }
  listLength(max: number): number {
    const n = this.varint();
    if (n > max) throw new Error('list too long');
    return n;
  }
}

function isBase64Shape(s: string): boolean {
  return /^[A-Za-z0-9+/]+={0,2}$/.test(s);
}

/** 解码卡组码；任何一条校验不过返回 null（不抛） */
export function decodeDeckList(code: string): DeckListDefinition | null {
  if (code.length > MAX_DECKSTRING_CHARS) return null;
  const cleaned = code.trim();
  const len = cleaned.length;
  if (
    len === 0 ||
    len > MAX_DECKSTRING_CHARS ||
    len % 4 === 1 ||
    !isBase64Shape(cleaned) ||
    (cleaned.includes('=') && len % 4 !== 0)
  ) {
    return null;
  }
  const body = cleaned.replace(/=+$/, '');
  const buf = b64Decode(body);
  if (!buf || b64Encode(buf).replace(/=+$/, '') !== body) return null;
  if (buf.length < 4 || buf.length > MAX_DECKSTRING_BYTES) return null;
  try {
    const r = new Reader(buf);
    if (r.byte() !== 0) return null;
    if (r.varint() !== DECKSTRING_VERSION) return null;
    const format = r.varint();
    if (format <= 0) return null;
    const heroCount = r.listLength(MAX_HEROES);
    if (heroCount === 0) return null;
    const heroes: number[] = [];
    for (let i = 0; i < heroCount; i += 1) {
      const hero = r.varint();
      if (hero <= 0) return null;
      heroes.push(hero);
    }

    const cards: [number, number][] = [];
    const cardAt = new Map<number, number>();
    let total = 0;
    const addCard = (id: number, count: number): void => {
      if (id <= 0 || count <= 0) throw new Error('card');
      total += count;
      if (total > MAX_TOTAL_CARDS) throw new Error('too many');
      const at = cardAt.get(id);
      if (at === undefined) {
        cardAt.set(id, cards.length);
        cards.push([id, count]);
      } else {
        cards[at]![1] += count;
      }
    };
    for (let i = r.listLength(MAX_LIST_ENTRIES); i > 0; i -= 1) addCard(r.varint(), 1);
    for (let i = r.listLength(MAX_LIST_ENTRIES); i > 0; i -= 1) addCard(r.varint(), 2);
    for (let i = r.listLength(MAX_LIST_ENTRIES); i > 0; i -= 1) {
      const id = r.varint();
      addCard(id, r.varint());
    }

    const sideboards: DeckListDefinition['sideboards'] = [];
    if (!r.eof()) {
      const sideboardVersion = r.varint();
      if (sideboardVersion === 1) {
        const sbAt = new Map<string, number>();
        let sbTotal = 0;
        const addSb = (card: number, owner: number, count: number): void => {
          if (card <= 0 || owner <= 0 || count <= 0) throw new Error('sideboard');
          sbTotal += count;
          if (sbTotal > MAX_TOTAL_CARDS) throw new Error('too many sideboard');
          const key = `${owner}:${card}`;
          const at = sbAt.get(key);
          if (at === undefined) {
            sbAt.set(key, sideboards.length);
            sideboards.push({ card, owner, count });
          } else {
            sideboards[at]!.count += count;
          }
        };
        for (let i = r.listLength(MAX_LIST_ENTRIES); i > 0; i -= 1) {
          const card = r.varint();
          addSb(card, r.varint(), 1);
        }
        for (let i = r.listLength(MAX_LIST_ENTRIES); i > 0; i -= 1) {
          const card = r.varint();
          addSb(card, r.varint(), 2);
        }
        // count>2 备牌字段序 (count, card, owner)：与 Rust 解码同序（依据见 deckstring.rs）
        for (let i = r.listLength(MAX_LIST_ENTRIES); i > 0; i -= 1) {
          const count = r.varint();
          const card = r.varint();
          addSb(card, r.varint(), count);
        }
      } else if (sideboardVersion !== 0) {
        return null;
      }
    }
    if (!r.eof()) return null;
    return { format, heroes, cards, sideboards };
  } catch {
    return null;
  }
}

/** 从一段文本里抽出第一个疑似卡组码的行（支持粘贴整个「分享卡组」文本） */
export function extractDeckCode(text: string): string | null {
  if (text.length > MAX_SHARE_TEXT_CHARS) return null;
  for (const line of text.split('\n')) {
    const t = line.replace(/\r$/, '').trim();
    if (!t || t.startsWith('#')) continue;
    if (/^[A-Za-z0-9+/=]{16,}$/.test(t) && decodeDeckList(t)) return t;
  }
  return null;
}

/** 牌表指纹；解不出码返回 null（调用方回退文本比较） */
export function deckListFingerprint(code: string | null | undefined): string | null {
  if (!code) return null;
  const d = decodeDeckList(extractDeckCode(code) ?? code.trim());
  if (!d) return null;
  const heroes = [...d.heroes].sort((a, b) => a - b);
  const cards = [...d.cards].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const sideboards = [...d.sideboards]
    .sort((a, b) => a.owner - b.owner || a.card - b.card || a.count - b.count)
    .map((s) => ({ card: s.card, owner: s.owner, count: s.count }));
  return JSON.stringify([d.format, heroes, cards, sideboards]);
}

/** 指纹记忆：卡组库每次切换都要对整库算一遍，码文本 → 指纹缓存起来 */
const memo = new Map<string, string | null>();
const MEMO_MAX = 256;

function fingerprintMemo(code: string): string | null {
  if (memo.has(code)) return memo.get(code)!;
  const fp = deckListFingerprint(code);
  if (memo.size >= MEMO_MAX) memo.delete(memo.keys().next().value!);
  memo.set(code, fp);
  return fp;
}

/**
 * 两段卡组码是否指向同一张牌表（Rust `matches_share_deck_list` 同口径）：
 * 文本相同直接算；否则两边都解得出且指纹相同才算。
 */
export function sameDeckList(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  if (a === b) return true;
  const fa = fingerprintMemo(a);
  return fa !== null && fa === fingerprintMemo(b);
}
