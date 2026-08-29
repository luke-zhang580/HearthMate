/**
 * 官网卡牌库 API 的单卡卡图查询（本地化普通图 / 金色图）。
 * 没有公开的按 id 单查端点，用"按名称检索 + dbfId 精确匹配"实现，带内存缓存。
 */
import { fetchJsonLimited, HEARTHMATE_USER_AGENT } from './fetchSafe';

export interface OfficialImages {
  image?: string;
  imageGold?: string;
}

/** 卡图 URL 缓存上限（按 locale:dbfId）；超出按插入序淘汰最旧 */
export const OFFICIAL_IMAGES_CACHE_MAX = 512;
export const OFFICIAL_IMAGES_MAX_RESPONSE_BYTES = 5 * 1024 * 1024;
/**
 * 负缓存（检索成功但查无此卡）有效期（P2-23b）：此前负结果冻结到进程级，
 * 卡牌改名/官网索引滞后要重启才能自愈；改为 24h 后允许重查。
 * 正缓存（查到卡图 URL）不设 TTL：官网卡图 URL 按资源哈希稳定，进程内长期有效。
 */
export const OFFICIAL_IMAGES_NEGATIVE_TTL_MS = 24 * 60 * 60 * 1000;
/** 必须与 renderer HTML 的 img-src CSP 保持同步。 */
export const OFFICIAL_IMAGE_HOSTS = [
  'd15f34w2p8l1cc.cloudfront.net',
  'art.hearthstonejson.com',
] as const;

interface CacheEntry {
  images: OfficialImages | null;
  /** 仅负缓存设置：到期后条目按未命中处理并允许重查 */
  expiresAt?: number;
}

const cache = new Map<string, CacheEntry>();

function cacheSet(key: string, entry: CacheEntry): void {
  if (cache.has(key)) cache.delete(key);
  cache.set(key, entry);
  while (cache.size > OFFICIAL_IMAGES_CACHE_MAX) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
}

/** 测试用：当前缓存条数 */
export function officialImagesCacheSize(): number {
  return cache.size;
}

/** 测试用：清空卡图缓存 */
export function clearOfficialImagesCache(): void {
  cache.clear();
}

/** 仅金色（premium=1）且有 dbfId 才去拉官网金卡图 */
export function officialGoldImageEligible(
  premium: number | undefined,
  dbfId: number | undefined,
): boolean {
  return premium === 1 && dbfId != null && dbfId > 0;
}

export function officialGoldImageShouldFetch<T extends { dbfId?: number }>(
  card: T | null | undefined,
  premium: number | undefined,
): card is T & { dbfId: number } {
  return !!card && officialGoldImageEligible(premium, card.dbfId);
}

export async function officialImages(
  dbfId: number,
  name: string,
  lang: string,
  opts?: { timeoutMs?: number; now?: () => number },
): Promise<OfficialImages | null> {
  const locale = lang.toLowerCase().startsWith('zh') ? 'zh_CN' : 'en_US';
  const key = `${locale}:${dbfId}`;
  const now = opts?.now ?? Date.now;
  const hit = cache.get(key);
  if (hit !== undefined) {
    if (hit.expiresAt !== undefined && now() >= hit.expiresAt) {
      cache.delete(key); // 负缓存 TTL 到期：允许重查（改名/官网索引滞后可自愈）
    } else {
      cacheSet(key, hit); // 刷新 LRU
      return hit.images;
    }
  }
  const timeoutMs = opts?.timeoutMs ?? 15_000;
  try {
    const url = `https://hearthstone.blizzard.com/en-us/api/cards?locale=${locale}&collectible=0,1&textFilter=${encodeURIComponent(
      name,
    )}&pageSize=100`;
    // 统一网络入口（P2-20a）：UA + 超时；不重试——传输失败不写缓存，下次调用天然重试
    const raw = await fetchJsonLimited(url, {
      maxBytes: OFFICIAL_IMAGES_MAX_RESPONSE_BYTES,
      timeoutMs,
      userAgent: HEARTHMATE_USER_AGENT,
      maxAttempts: 1,
    });
    if (!raw || typeof raw !== 'object' || Array.isArray(raw))
      throw new Error('invalid cards root');
    const cards = (raw as Record<string, unknown>).cards;
    if (
      !Array.isArray(cards) ||
      cards.length > 100 ||
      cards.some(
        (item) =>
          !item ||
          typeof item !== 'object' ||
          Array.isArray(item) ||
          typeof (item as Record<string, unknown>).id !== 'number',
      )
    ) {
      throw new Error('invalid cards schema');
    }
    const pick = (v: unknown): string | undefined => {
      const safeUrl = (candidate: unknown): string | undefined => {
        if (typeof candidate !== 'string' || !candidate || candidate.length > 4096)
          return undefined;
        try {
          const url = new URL(candidate);
          return url.protocol === 'https:' &&
            (OFFICIAL_IMAGE_HOSTS as readonly string[]).includes(url.hostname.toLowerCase())
            ? candidate
            : undefined;
        } catch {
          return undefined;
        }
      };
      const direct = safeUrl(v);
      if (direct) return direct;
      if (v && typeof v === 'object') {
        for (const candidate of Object.values(v as Record<string, unknown>).slice(0, 20)) {
          const url = safeUrl(candidate);
          if (url) return url;
        }
      }
      return undefined;
    };
    let out: OfficialImages | null = null;
    for (const item of cards) {
      const card = item as Record<string, unknown>;
      if (card.id === dbfId) {
        out = { image: pick(card.image), imageGold: pick(card.imageGold) };
        break;
      }
    }
    // 检索成功才写缓存：out 为 null 表示确定性"查无此卡"——负缓存带 TTL（见常量注释），
    // 正结果 URL 稳定不设 TTL
    cacheSet(
      key,
      out === null
        ? { images: null, expiresAt: now() + OFFICIAL_IMAGES_NEGATIVE_TTL_MS }
        : { images: out },
    );
    return out;
  } catch {
    // 传输错误（超时/HTTP 错误/断网）不写负缓存，下次调用重试，避免卡图长期空白
    return null;
  }
}
