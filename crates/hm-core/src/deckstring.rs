//! 炉石卡组码（deckstring）编解码（TS: `archive/electron-ts:src/main/deckstring.ts`）。
//!
//! 格式：`base64( 0x00, varint version, varint format, heroes[], x1 卡列表, x2 卡列表,
//! (dbfId,count) 列表, 可选备牌区 )`。参考 HearthSim 社区对格式的公开描述。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `DeckDefinition` / `SideboardCard` | [`crate::deckstring::DeckDefinition`] / [`crate::deckstring::SideboardCard`] |
//! | `decodeDeckstring` | [`crate::deckstring::decode_deckstring`] |
//! | `encodeDeckstring` | [`crate::deckstring::encode_deckstring`] |
//! | `deckListFingerprint` | [`crate::deckstring::deck_list_fingerprint`] |
//! | `matchesShareDeckList` | [`crate::deckstring::matches_share_deck_list`] |
//! | `extractDeckstring` | [`crate::deckstring::extract_deckstring`] |
//! | `preferredDeckstring` | [`crate::deckstring::preferred_deckstring`] |
//! | `clipboardDeckIfChanged` | [`crate::deckstring::clipboard_deck_if_changed`] |
//! | `clipboardDeckShouldNotify` | 不移植：Rust 侧就是 `Option::is_some` |
//! | `BASIC_HERO_CARD_ID` | [`crate::deckstring::BASIC_HERO_CARD_ID`] / [`crate::deckstring::basic_hero_card_id`] |
//! | `heroDbfForClass` | [`crate::deckstring::hero_dbf_for_class`] |
//! | `playedToDeckCards` | [`crate::deckstring::played_to_deck_cards`] |
//!
//! **错误消息是契约**：ipc 层按消息文本分流，金标 `fixtures/golden/deckstring/invalid.json`
//! 逐条锁住。[`crate::deckstring::DeckstringError`] 的 `Display` 与 TS `throw new Error(...)` 的文本逐字相同。
//!
//! TS 的 `VarintWriter` 早期用 `n >>> 0` 截断（D-11 已修）；Rust 侧一律走 `u64`，
//! 天然没有 32 位截断问题，范围检查仍按 TS 的 `MAX_VARINT` 口径显式做。

use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::OnceLock;

/* ───────────────────────── 解析安全上限（照抄 TS） ───────────────────────── */

/// 解码后字节数上限（真实卡组码通常 <300 字节）。
const MAX_DECKSTRING_BYTES: usize = 8192;
/// 在 base64 解码前限制文本长度，避免先分配超大缓冲区再检查。
///
/// TS：`Math.ceil(MAX_DECKSTRING_BYTES / 3) * 4`。
const MAX_DECKSTRING_CHARS: usize = MAX_DECKSTRING_BYTES.div_ceil(3) * 4;
/// 分享文本在按行切分前限制总长。
const MAX_SHARE_TEXT_CHARS: usize = 256 * 1024;
/// 英雄条目数上限（正常为 1）。
const MAX_HEROES: u64 = 4;
/// 单个卡牌列表条目数上限（构筑卡组唯一卡 ≤40）。
const MAX_LIST_ENTRIES: u64 = 120;
/// 主卡组（备牌区同限）总张数上限（含 count 求和）。
const MAX_TOTAL_CARDS: i64 = 60;
const DECKSTRING_VERSION: u64 = 1;
const MAX_VARINT: u64 = 0xffff_ffff;

/* ───────────────────────────────── 类型 ───────────────────────────────── */

/// 备牌区条目（「音乐会主唱」ETC、「千变机甲」Zilliax）。
///
/// 字段顺序即 [`crate::deckstring::deck_list_fingerprint`] 里 `JSON.stringify` 的键序，勿调整。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideboardCard {
    pub card: i64,
    pub owner: i64,
    pub count: i64,
}

/// 解码后的卡组定义（TS `DeckDefinition`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeckDefinition {
    pub format: i64,
    pub heroes: Vec<i64>,
    /// `[dbfId, count]`
    pub cards: Vec<(i64, i64)>,
    pub sideboards: Vec<SideboardCard>,
}

/// 编解码失败原因。`Display` 文本 = TS `Error.message`，是对外契约。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeckstringError {
    #[error("deckstring: invalid base64")]
    InvalidBase64,
    #[error("deckstring: too long")]
    TooLong,
    #[error("deckstring: too short")]
    TooShort,
    #[error("deckstring: bad header byte")]
    BadHeaderByte,
    #[error("deckstring: unsupported version {0}")]
    UnsupportedVersion(u64),
    #[error("deckstring: list too long ({0})")]
    ListTooLong(u64),
    #[error("deckstring: missing hero")]
    MissingHero,
    #[error("deckstring: invalid hero")]
    InvalidHero,
    #[error("deckstring: too many heroes")]
    TooManyHeroes,
    #[error("deckstring: invalid format")]
    InvalidFormat,
    #[error("deckstring: invalid card entry")]
    InvalidCardEntry,
    #[error("deckstring: too many cards")]
    TooManyCards,
    #[error("deckstring: invalid sideboard entry")]
    InvalidSideboardEntry,
    #[error("deckstring: too many sideboard cards")]
    TooManySideboardCards,
    #[error("deckstring: unsupported trailing section {0}")]
    UnsupportedTrailingSection(u64),
    #[error("deckstring: trailing data")]
    TrailingData,
    #[error("deckstring: unexpected end of data")]
    UnexpectedEndOfData,
    #[error("deckstring: varint overflow")]
    VarintOverflow,
    #[error("deckstring: non-canonical varint")]
    NonCanonicalVarint,
    #[error("deckstring: varint too long")]
    VarintTooLong,
    #[error("deckstring: varint out of range ({0})")]
    VarintOutOfRange(i64),
}

type Result<T> = std::result::Result<T, DeckstringError>;

/* ─────────────────────────────── base64 ─────────────────────────────── */

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some(u32::from(c - b'A')),
        b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// 解码去掉尾部 `=` 后的 base64 文本；非法字符或非法余数返回 `None`。
///
/// 对应 Node `Buffer.from(s, 'base64')` 在已通过 TS 侧正则与长度校验后的行为。
fn b64_decode(body: &[u8]) -> Option<Vec<u8>> {
    if body.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() / 4 * 3 + 2);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &c in body {
        acc = (acc << 6) | b64_value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// 标准 base64（带 `=` 补位），等价于 Node `buf.toString('base64')`。
fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[(n >> 18) as usize & 0x3f] as char);
        out.push(B64_ALPHABET[(n >> 12) as usize & 0x3f] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[(n >> 6) as usize & 0x3f] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[n as usize & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// TS 的 `/^[A-Za-z0-9+/]+={0,2}$/`（手写，免得为一条常量正则拉运行期开销）。
fn is_base64_shape(s: &str) -> bool {
    let b = s.as_bytes();
    let pad = b.iter().rev().take_while(|&&c| c == b'=').count();
    if pad > 2 {
        return false;
    }
    let body = &b[..b.len() - pad];
    !body.is_empty() && body.iter().all(|&c| b64_value(c).is_some())
}

/* ──────────────────────────── varint 读写 ──────────────────────────── */

#[derive(Debug)]
struct VarintReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> VarintReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn eof(&self) -> bool {
        self.pos >= self.buf.len()
    }

    fn read_byte(&mut self) -> Result<u8> {
        let b = *self
            .buf
            .get(self.pos)
            .ok_or(DeckstringError::UnexpectedEndOfData)?;
        self.pos += 1;
        Ok(b)
    }

    /// 与 TS `readVarint` 逐条件对应：5 字节上限、溢出检查、非规范尾字节检查。
    fn read_varint(&mut self) -> Result<u64> {
        let mut result: u64 = 0;
        let mut multiplier: u64 = 1;
        for byte_index in 0..5 {
            let b = self.read_byte()?;
            let chunk = u64::from(b & 0x7f);
            if chunk > (MAX_VARINT - result) / multiplier {
                return Err(DeckstringError::VarintOverflow);
            }
            result += chunk * multiplier;
            if b & 0x80 == 0 {
                if byte_index > 0 && chunk == 0 {
                    return Err(DeckstringError::NonCanonicalVarint);
                }
                return Ok(result);
            }
            multiplier *= 0x80;
        }
        Err(DeckstringError::VarintTooLong)
    }
}

/// 读列表条目数并校验上限，防止畸形计数导致解析循环空转。
fn read_list_length(r: &mut VarintReader<'_>, max: u64) -> Result<u64> {
    let n = r.read_varint()?;
    if n > max {
        return Err(DeckstringError::ListTooLong(n));
    }
    Ok(n)
}

#[derive(Debug, Default)]
struct VarintWriter {
    bytes: Vec<u8>,
}

impl VarintWriter {
    fn write_byte(&mut self, n: u8) {
        self.bytes.push(n);
    }

    /// D-11：TS 早期 `n >>> 0` 会把 dbfId 4294967301 静默截断成 5；这里显式拒绝越界。
    fn write_varint(&mut self, n: i64) -> Result<()> {
        if n < 0 || n as u64 > MAX_VARINT {
            return Err(DeckstringError::VarintOutOfRange(n));
        }
        let mut v = n as u64;
        loop {
            let chunk = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                self.bytes.push(chunk | 0x80);
            } else {
                self.bytes.push(chunk);
                return Ok(());
            }
        }
    }
}

/* ──────────────────────────────── 解码 ──────────────────────────────── */

/// 分享渠道可能插入不可见的 Unicode 格式控制字符；只去掉 Cf，保留其余非法字符的报错。
fn strip_format_characters(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    static FORMAT_CHARACTERS: OnceLock<regex::Regex> = OnceLock::new();
    FORMAT_CHARACTERS
        .get_or_init(|| regex::Regex::new(r"\p{Cf}").expect("Unicode format category"))
        .replace_all(text, "")
}

/// 解码卡组码。去掉格式控制字符并 `trim`，再校验 base64 和逐段读 varint。
///
/// # Errors
/// 见 [`DeckstringError`]；每个变体对应 TS 的一条 `throw`。
pub fn decode_deckstring(code: &str) -> Result<DeckDefinition> {
    // TS 用 UTF-16 code unit 数做长度判定，这里照做（纯 ASCII 码两者相同）。
    if code.encode_utf16().count() > MAX_DECKSTRING_CHARS {
        return Err(DeckstringError::TooLong);
    }
    let code = strip_format_characters(code);
    let cleaned = code.trim();
    let cleaned_len = cleaned.encode_utf16().count();
    if cleaned_len == 0
        || cleaned_len > MAX_DECKSTRING_CHARS
        || cleaned_len % 4 == 1
        || !is_base64_shape(cleaned)
        || (cleaned.contains('=') && !cleaned_len.is_multiple_of(4))
    {
        return Err(DeckstringError::InvalidBase64);
    }
    let body = cleaned.trim_end_matches('=');
    let buf = b64_decode(body.as_bytes()).ok_or(DeckstringError::InvalidBase64)?;
    // TS 把 buf 重新编码回 base64 再与原文（去尾 `=`）比对，借此拒绝非规范补位。
    let canonical = b64_encode(&buf);
    if canonical.trim_end_matches('=') != body {
        return Err(DeckstringError::InvalidBase64);
    }
    if buf.len() < 4 {
        return Err(DeckstringError::TooShort);
    }
    if buf.len() > MAX_DECKSTRING_BYTES {
        return Err(DeckstringError::TooLong);
    }

    let mut r = VarintReader::new(&buf);
    if r.read_byte()? != 0 {
        return Err(DeckstringError::BadHeaderByte);
    }
    let version = r.read_varint()?;
    if version != DECKSTRING_VERSION {
        return Err(DeckstringError::UnsupportedVersion(version));
    }
    let format = to_i64(r.read_varint()?);
    if format <= 0 {
        return Err(DeckstringError::InvalidFormat);
    }

    let hero_count = read_list_length(&mut r, MAX_HEROES)?;
    if hero_count == 0 {
        return Err(DeckstringError::MissingHero);
    }
    let mut heroes = Vec::with_capacity(hero_count as usize);
    for _ in 0..hero_count {
        let hero = to_i64(r.read_varint()?);
        if hero <= 0 {
            return Err(DeckstringError::InvalidHero);
        }
        heroes.push(hero);
    }

    let mut acc = CardAcc::default();
    let n1 = read_list_length(&mut r, MAX_LIST_ENTRIES)?;
    for _ in 0..n1 {
        acc.add(to_i64(r.read_varint()?), 1)?;
    }
    let n2 = read_list_length(&mut r, MAX_LIST_ENTRIES)?;
    for _ in 0..n2 {
        acc.add(to_i64(r.read_varint()?), 2)?;
    }
    let nn = read_list_length(&mut r, MAX_LIST_ENTRIES)?;
    for _ in 0..nn {
        let id = to_i64(r.read_varint()?);
        let count = to_i64(r.read_varint()?);
        acc.add(id, count)?;
    }

    // 备牌区。`0` 是显式「无备牌区」尾标；旧码也可能在主卡列表后直接 EOF。
    let mut sideboards: Vec<SideboardCard> = Vec::new();
    if !r.eof() {
        let sideboard_version = r.read_varint()?;
        if sideboard_version == 1 {
            let mut sb = SideboardAcc::default();
            let s1 = read_list_length(&mut r, MAX_LIST_ENTRIES)?;
            for _ in 0..s1 {
                // 参数求值顺序与 TS 的从左到右一致：先 card 后 owner。
                let card = to_i64(r.read_varint()?);
                let owner = to_i64(r.read_varint()?);
                sb.add(card, owner, 1)?;
            }
            let s2 = read_list_length(&mut r, MAX_LIST_ENTRIES)?;
            for _ in 0..s2 {
                let card = to_i64(r.read_varint()?);
                let owner = to_i64(r.read_varint()?);
                sb.add(card, owner, 2)?;
            }
            let sn = read_list_length(&mut r, MAX_LIST_ENTRIES)?;
            // count>2 备牌字段序以暴雪反编译 ShareableDeck#Serialize_WriteSideBoardCards
            // 为准：(count, card, owner)。Firestone 库 encode 写此序、decode 却按
            // (card,count,owner) 读，自相矛盾；现实中 count>2 备牌暂不存在，无兼容包袱。
            for _ in 0..sn {
                let count = to_i64(r.read_varint()?);
                let card = to_i64(r.read_varint()?);
                let owner = to_i64(r.read_varint()?);
                sb.add(card, owner, count)?;
            }
            sideboards = sb.rows;
        } else if sideboard_version != 0 {
            return Err(DeckstringError::UnsupportedTrailingSection(
                sideboard_version,
            ));
        }
    }
    if !r.eof() {
        return Err(DeckstringError::TrailingData);
    }

    Ok(DeckDefinition {
        format,
        heroes,
        cards: acc.rows,
        sideboards,
    })
}

/// varint 值域是 `0..=0xffff_ffff`，恒可无损装进 `i64`。
fn to_i64(v: u64) -> i64 {
    v as i64
}

/// 同 dbfId 出现在 x1 / x2 / n 多个列表时合并张数（D-12）：
/// 同一副牌的不同编码解出同一牌表。
#[derive(Debug, Default)]
struct CardAcc {
    rows: Vec<(i64, i64)>,
    index: indexmap::IndexMap<i64, usize>,
    total: i64,
}

impl CardAcc {
    fn add(&mut self, dbf_id: i64, count: i64) -> Result<()> {
        if dbf_id <= 0 || count <= 0 {
            return Err(DeckstringError::InvalidCardEntry);
        }
        self.total = self.total.saturating_add(count);
        if self.total > MAX_TOTAL_CARDS {
            return Err(DeckstringError::TooManyCards);
        }
        match self.index.get(&dbf_id) {
            Some(&at) => self.rows[at].1 += count,
            None => {
                self.index.insert(dbf_id, self.rows.len());
                self.rows.push((dbf_id, count));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct SideboardAcc {
    rows: Vec<SideboardCard>,
    index: indexmap::IndexMap<(i64, i64), usize>,
    total: i64,
}

impl SideboardAcc {
    fn add(&mut self, card: i64, owner: i64, count: i64) -> Result<()> {
        if card <= 0 || owner <= 0 || count <= 0 {
            return Err(DeckstringError::InvalidSideboardEntry);
        }
        self.total = self.total.saturating_add(count);
        if self.total > MAX_TOTAL_CARDS {
            return Err(DeckstringError::TooManySideboardCards);
        }
        match self.index.get(&(owner, card)) {
            Some(&at) => self.rows[at].count += count,
            None => {
                self.index.insert((owner, card), self.rows.len());
                self.rows.push(SideboardCard { card, owner, count });
            }
        }
        Ok(())
    }
}

/* ──────────────────────────────── 编码 ──────────────────────────────── */

/// 编码卡组码。英雄 / 1 张 / 2 张 / n 张按 dbfId 升序写出，因此同一套牌多次编码结果稳定。
///
/// 与 [`decode_deckstring`] **非严格对偶**（D-34）：decode 合并重复 dbfId、encode 重排顺序，
/// 故 `decode(encode(d)).cards` 与 `d.cards` 可能顺序不同、重复项已合并；牌表语义等价，
/// 比较请用 [`deck_list_fingerprint`] 而不是文本相等。
///
/// # Errors
/// 见 [`DeckstringError`]。
pub fn encode_deckstring(def: &DeckDefinition) -> Result<String> {
    if def.heroes.is_empty() {
        return Err(DeckstringError::MissingHero);
    }
    if def.heroes.len() as u64 > MAX_HEROES {
        return Err(DeckstringError::TooManyHeroes);
    }
    if def.format <= 0 {
        return Err(DeckstringError::InvalidFormat);
    }
    let mut total: i64 = 0;
    let mut ones: Vec<i64> = Vec::new();
    let mut twos: Vec<i64> = Vec::new();
    let mut rest: Vec<(i64, i64)> = Vec::new();
    for &(dbf_id, count) in &def.cards {
        if dbf_id <= 0 || count <= 0 {
            return Err(DeckstringError::InvalidCardEntry);
        }
        total = total.saturating_add(count);
        if total > MAX_TOTAL_CARDS {
            return Err(DeckstringError::TooManyCards);
        }
        match count {
            1 => ones.push(dbf_id),
            2 => twos.push(dbf_id),
            _ => rest.push((dbf_id, count)),
        }
    }
    let mut w = VarintWriter::default();
    w.write_byte(0);
    w.write_varint(to_i64(DECKSTRING_VERSION))?;
    w.write_varint(def.format)?;
    w.write_varint(def.heroes.len() as i64)?;
    for &hero in &def.heroes {
        if hero <= 0 {
            return Err(DeckstringError::InvalidHero);
        }
        w.write_varint(hero)?;
    }
    ones.sort_unstable();
    w.write_varint(ones.len() as i64)?;
    for id in ones {
        w.write_varint(id)?;
    }
    twos.sort_unstable();
    w.write_varint(twos.len() as i64)?;
    for id in twos {
        w.write_varint(id)?;
    }
    rest.sort_by_key(|&(id, _)| id);
    w.write_varint(rest.len() as i64)?;
    for (id, count) in rest {
        w.write_varint(id)?;
        w.write_varint(count)?;
    }
    // CR-36：备牌区标志。游戏官方码没有备牌区时也写 varint(0) 收尾；以前省掉这个字节，
    // 编出的码与官方码文本不同，按文本比较的地方会误判「不同卡组」。解码两种形态都认。
    if def.sideboards.is_empty() {
        w.write_varint(0)?;
    } else {
        let mut sb_total: i64 = 0;
        let mut sb1: Vec<(i64, i64)> = Vec::new();
        let mut sb2: Vec<(i64, i64)> = Vec::new();
        let mut sb_n: Vec<SideboardCard> = Vec::new();
        for row in &def.sideboards {
            if row.card <= 0 || row.owner <= 0 || row.count <= 0 {
                return Err(DeckstringError::InvalidSideboardEntry);
            }
            sb_total = sb_total.saturating_add(row.count);
            if sb_total > MAX_TOTAL_CARDS {
                return Err(DeckstringError::TooManySideboardCards);
            }
            match row.count {
                1 => sb1.push((row.card, row.owner)),
                2 => sb2.push((row.card, row.owner)),
                _ => sb_n.push(*row),
            }
        }
        w.write_varint(1)?;
        sb1.sort_unstable();
        w.write_varint(sb1.len() as i64)?;
        for (card, owner) in sb1 {
            w.write_varint(card)?;
            w.write_varint(owner)?;
        }
        sb2.sort_unstable();
        w.write_varint(sb2.len() as i64)?;
        for (card, owner) in sb2 {
            w.write_varint(card)?;
            w.write_varint(owner)?;
        }
        sb_n.sort_by_key(|r| (r.card, r.owner));
        w.write_varint(sb_n.len() as i64)?;
        // 与解码同序 (count, card, owner)，依据见 decode 备牌区注释。
        for row in sb_n {
            w.write_varint(row.count)?;
            w.write_varint(row.card)?;
            w.write_varint(row.owner)?;
        }
    }
    Ok(b64_encode(&w.bytes))
}

/* ───────────────────────── 指纹 / 文本抽取 ───────────────────────── */

/// 卡组「牌表指纹」：同英雄、同格式、同主牌 / 备牌张数视为同一套（忽略码文本差异）。
///
/// 解不出码时返回 `None`，调用方回退原始 `deckCode`。
///
/// 产物与 TS `JSON.stringify([format, heroes, cards, sideboards])` 逐字符相同
///（备牌区对象键序固定为 `card` / `owner` / `count`）。
#[must_use]
pub fn deck_list_fingerprint(code: Option<&str>) -> Option<String> {
    let code = code?;
    if code.is_empty() {
        return None;
    }
    let extracted = extract_deckstring(code).unwrap_or_else(|| code.trim().to_owned());
    let d = decode_deckstring(&extracted).ok()?;
    let mut heroes = d.heroes;
    heroes.sort_unstable();
    let mut cards = d.cards;
    cards.sort_unstable();
    let mut sideboards = d.sideboards;
    sideboards.sort_by_key(|r| (r.owner, r.card, r.count));
    Some(
        serde_json::to_string(&(d.format, heroes, cards, sideboards))
            .expect("牌表指纹只有整数字段"),
    )
}

/// 两串分享文本是否指向同一牌表。
#[must_use]
pub fn matches_share_deck_list(a: Option<&str>, b: Option<&str>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let fa = deck_list_fingerprint(Some(a));
    fa.is_some() && fa == deck_list_fingerprint(Some(b))
}

/// 从一段文本中提取第一个疑似卡组码的行（支持粘贴整个「分享卡组」文本）。
#[must_use]
pub fn extract_deckstring(text: &str) -> Option<String> {
    if text.encode_utf16().count() > MAX_SHARE_TEXT_CHARS {
        return None;
    }
    for line in text.split('\n') {
        let line = strip_format_characters(line);
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        // TS 的 /^[A-Za-z0-9+/=]{16,}$/
        if t.len() >= 16
            && t.bytes()
                .all(|c| c == b'=' || c == b'+' || c == b'/' || c.is_ascii_alphanumeric())
            && decode_deckstring(t).is_ok()
        {
            return Some(t.to_owned());
        }
    }
    None
}

/// 分享文本优先抽出卡组码；没有合法码则回退整段 `trim`。
#[must_use]
pub fn preferred_deckstring(text: &str) -> String {
    extract_deckstring(text).unwrap_or_else(|| text.trim().to_owned())
}

/// [`clipboard_deck_if_changed`] 的结果：`last_text` 始终更新，`notify` 有值才通知。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardDeck {
    pub last_text: String,
    pub notify: Option<String>,
}

/// 剪贴板轮询：文本未变则跳过；抽出卡组码且与当前卡组不同才通知。
///
/// 「不同」按牌表指纹比（IR-G-04，[`matches_share_deck_list`]）：同一副牌的另一种写法
/// （游戏收藏复制的官方码、旧码缺尾 0x00、备牌排序不同）不算新卡组，不弹横幅。
/// `last_text` 始终更新，避免同一段无效文本反复解码。
#[must_use]
pub fn clipboard_deck_if_changed(
    text: &str,
    last_text: &str,
    current_code: Option<&str>,
) -> ClipboardDeck {
    if text == last_text {
        return ClipboardDeck {
            last_text: last_text.to_owned(),
            notify: None,
        };
    }
    let Some(code) = extract_deckstring(text) else {
        return ClipboardDeck {
            last_text: text.to_owned(),
            notify: None,
        };
    };
    let current_norm = current_code
        .filter(|c| !c.is_empty())
        .map(|c| extract_deckstring(c).unwrap_or_else(|| c.to_owned()))
        .unwrap_or_default();
    if code == current_norm
        || matches_share_deck_list(Some(code.as_str()), Some(current_norm.as_str()))
    {
        return ClipboardDeck {
            last_text: text.to_owned(),
            notify: None,
        };
    }
    ClipboardDeck {
        last_text: text.to_owned(),
        notify: Some(code),
    }
}

/* ─────────────────────────── 英雄与战绩辅助 ─────────────────────────── */

/// 基础英雄 cardId（职业 → `HERO_NN`），供战绩导入对手卡组等编码路径使用；反方向（`HERO_NN` → 职业）也只查这一张，
/// 如竞技场英雄卡在卡库未就绪时的职业兜底（hm-data `arena_hero_card_class`）。
///
/// 顺序与 TS 对象字面量一致。
pub const BASIC_HERO_CARD_ID: [(&str, &str); 11] = [
    ("WARRIOR", "HERO_01"),
    ("SHAMAN", "HERO_02"),
    ("ROGUE", "HERO_03"),
    ("PALADIN", "HERO_04"),
    ("HUNTER", "HERO_05"),
    ("DRUID", "HERO_06"),
    ("WARLOCK", "HERO_07"),
    ("MAGE", "HERO_08"),
    ("PRIEST", "HERO_09"),
    ("DEMONHUNTER", "HERO_10"),
    ("DEATHKNIGHT", "HERO_11"),
];

/// 按职业名（大写）查基础英雄 cardId。
#[must_use]
pub fn basic_hero_card_id(klass: &str) -> Option<&'static str> {
    BASIC_HERO_CARD_ID
        .iter()
        .find(|(k, _)| *k == klass)
        .map(|(_, v)| *v)
}

/// 职业 → 基础英雄 dbfId；`lookup` 由卡库提供（TS 里是 `(cardId) => { dbfId? }`）。
///
/// `dbfId` 为 0 视同缺失（照抄 TS 的 `if (!dbf)` 假值判定）。
pub fn hero_dbf_for_class(
    klass: Option<&str>,
    lookup: impl Fn(&str) -> Option<i64>,
) -> Option<i64> {
    let klass = klass?;
    if klass.is_empty() {
        return None;
    }
    let id = basic_hero_card_id(&klass.to_uppercase())?;
    lookup(id).filter(|&d| d != 0)
}

/// 把战绩已打出牌转成组卡条目（张数夹到 1–2，便于编码卡组码）。
pub fn played_to_deck_cards<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    lookup: impl Fn(&str) -> Option<i64>,
) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for (card_id, count) in played {
        let Some(dbf) = lookup(card_id).filter(|&d| d != 0) else {
            continue;
        };
        out.push((dbf, count.clamp(1, 2)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        b64_encode, deck_list_fingerprint, decode_deckstring, encode_deckstring,
        extract_deckstring, DeckDefinition, DeckstringError, SideboardCard,
    };

    const SAMPLE: &str =
        "AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==";

    #[test]
    fn encoder_writes_empty_sideboard_flag_like_the_game() {
        // CR-36：游戏官方码无备牌区时也以 varint(0) 收尾；缺了它按文本比较会误判「不同卡组」
        let d = decode_deckstring(SAMPLE).expect("样例码应能解出");
        assert_eq!(encode_deckstring(&d).expect("编码"), SAMPLE);
        // 没有尾字节的旧码照样能解（R2：老用户存档里的码）
        let legacy = encode_deckstring(&d).expect("编码");
        let mut bytes = super::b64_decode(legacy.trim_end_matches('=').as_bytes()).expect("base64");
        assert_eq!(bytes.pop(), Some(0), "末字节是备牌区标志 0");
        let trimmed = b64_encode(&bytes);
        assert_eq!(decode_deckstring(&trimmed).expect("旧码可解"), d);
    }

    #[test]
    fn decodes_real_code() {
        let d = decode_deckstring(SAMPLE).expect("样例码应能解出");
        assert_eq!(d.format, 1);
        assert_eq!(d.heroes, vec![671]);
        assert_eq!(d.cards.len(), 16);
        assert!(d.sideboards.is_empty());
    }

    #[test]
    fn rejects_by_contract_message() {
        assert_eq!(
            decode_deckstring("hello world!!").unwrap_err().to_string(),
            "deckstring: invalid base64"
        );
        assert_eq!(
            decode_deckstring(&b64_encode(&[0x00])).unwrap_err(),
            DeckstringError::TooShort
        );
        assert_eq!(
            decode_deckstring(&b64_encode(&[0x00, 2, 1, 1, 7, 0, 0, 0]))
                .unwrap_err()
                .to_string(),
            "deckstring: unsupported version 2"
        );
        assert_eq!(
            decode_deckstring(&b64_encode(&[0x00, 1, 1, 5, 1, 1, 1, 1, 1, 0, 0, 0]))
                .unwrap_err()
                .to_string(),
            "deckstring: list too long (5)"
        );
    }

    #[test]
    fn fingerprint_matches_ts_json_shape() {
        let code = b64_encode(&[0x00, 1, 1, 1, 7, 1, 9, 0, 0, 1, 1, 10, 9, 0, 0]);
        assert_eq!(
            deck_list_fingerprint(Some(&code)).as_deref(),
            Some(r#"[1,[7],[[9,1]],[{"card":10,"owner":9,"count":1}]]"#)
        );
    }

    #[test]
    fn encode_sorts_and_round_trips() {
        let def = DeckDefinition {
            format: 2,
            heroes: vec![7],
            cards: vec![(30, 2), (10, 1), (20, 3)],
            sideboards: vec![SideboardCard {
                card: 5,
                owner: 10,
                count: 1,
            }],
        };
        let code = encode_deckstring(&def).expect("应能编码");
        let back = decode_deckstring(&code).expect("应能解回");
        assert_eq!(back.format, 2);
        assert_eq!(back.cards, vec![(10, 1), (30, 2), (20, 3)]);
        assert_eq!(back.sideboards, def.sideboards);
    }

    /// IR-G-04（A3-07 的兄弟路径）：剪贴板里是当前卡组的另一种写法（游戏收藏复制的官方码、
    /// 旧码缺尾 0x00、备牌排序不同）时不弹「剪贴板卡组」横幅——按牌表指纹比，不按码文本。
    #[test]
    fn clipboard_ignores_the_same_list_written_differently() {
        let repo = b64_encode(&[0, 1, 1, 1, 7, 3, 9, 10, 11, 0, 0, 0]);
        let official = b64_encode(&[0, 1, 1, 1, 7, 3, 11, 10, 9, 0, 0, 0]);
        assert_ne!(repo, official, "夹具：同牌表、不同写法");
        let r = super::clipboard_deck_if_changed(&official, "", Some(repo.as_str()));
        assert_eq!(r.notify, None, "同一副牌的另一种写法不该弹横幅");
        assert_eq!(r.last_text, official);
        // 真换了一套照常通知
        let other = b64_encode(&[0, 1, 1, 1, 7, 3, 9, 10, 12, 0, 0, 0]);
        assert_eq!(
            super::clipboard_deck_if_changed(&other, &official, Some(repo.as_str())).notify,
            Some(other.clone())
        );
    }

    #[test]
    fn extracts_code_from_share_text() {
        let text = format!("### 学徒圣骑士\n# 职业: 圣骑士\n#\n{SAMPLE}\n#\n");
        assert_eq!(extract_deckstring(&text).as_deref(), Some(SAMPLE));
        assert_eq!(extract_deckstring("no deck here"), None);
    }

    /// 真实 Decks.log 里的一条竞技场开局码（`tracker_smoke` 用同一条）：狂野格式、单英雄、共 30 张。
    #[test]
    fn decodes_the_arena_opening_code() {
        let code = "AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfTsgftsgeEvQem4Aeo4Aer4Afg9gfm9gcDw/wGp+AH++AHAangBwMA";
        let d = decode_deckstring(code).expect("竞技场码应能解出");
        assert_eq!(d.format, 1);
        assert_eq!(d.heroes.len(), 1);
        assert_eq!(d.cards.iter().map(|(_, n)| *n).sum::<i64>(), 30);
    }

    /// 基础英雄表与组卡器职业表（`deck_rules::BUILDER_CLASSES`，M-05 单源）同集同序：职业下拉里的每一项
    /// 都有基础英雄 cardId，编码时 `hero-dbf-for-class` 不会因为表里缺职业而回 `heroMissing`。
    #[test]
    fn basic_hero_table_follows_builder_classes() {
        let classes: Vec<&str> = super::BASIC_HERO_CARD_ID.iter().map(|(k, _)| *k).collect();
        assert_eq!(classes, hm_contract::deck_rules::BUILDER_CLASSES);
        for klass in hm_contract::deck_rules::BUILDER_CLASSES {
            assert!(super::basic_hero_card_id(klass).is_some(), "{klass}");
        }
    }
}
