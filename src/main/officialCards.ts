/**
 * 官网卡牌库 API 的单卡卡图查询（本地化普通图 / 金色图）。
 * 没有公开的按 id 单查端点，用"按名称检索 + dbfId 精确匹配"实现，带内存缓存。
 */

export interface OfficialImages {
  image?: string;
  imageGold?: string;
}

const cache = new Map<string, OfficialImages | null>();

export async function officialImages(dbfId: number, name: string, lang: string): Promise<OfficialImages | null> {
  const locale = lang.toLowerCase().startsWith('zh') ? 'zh_CN' : 'en_US';
  const key = `${locale}:${dbfId}`;
  const hit = cache.get(key);
  if (hit !== undefined) return hit;
  try {
    const url = `https://hearthstone.blizzard.com/en-us/api/cards?locale=${locale}&collectible=0,1&textFilter=${encodeURIComponent(
      name,
    )}&pageSize=100`;
    const res = await fetch(url, { headers: { 'User-Agent': 'Mozilla/5.0 HearthMate' } });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const json = (await res.json()) as {
      cards?: { id: number; image?: unknown; imageGold?: unknown }[];
    };
    const pick = (v: unknown): string | undefined => {
      if (typeof v === 'string' && v) return v;
      if (v && typeof v === 'object') {
        const first = Object.values(v as Record<string, string>).find((s) => !!s);
        return first || undefined;
      }
      return undefined;
    };
    let out: OfficialImages | null = null;
    for (const c of json.cards ?? []) {
      if (c.id === dbfId) {
        out = { image: pick(c.image), imageGold: pick(c.imageGold) };
        break;
      }
    }
    cache.set(key, out);
    return out;
  } catch {
    cache.set(key, null);
    return null;
  }
}
