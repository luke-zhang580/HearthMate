/**
 * 衍生卡关系数据：来自炉石官网卡牌库的内部 API（hearthstone.blizzard.com/en-us/api/cards），
 * 该数据源与 develop.battle.net 官方 Game Data API 同构，包含：
 * - childIds：母卡 → 衍生卡（如 动物伙伴 → 迅猛豹/雷欧克/米沙）
 * - parentId：衍生卡 → 母卡
 * 均以 dbfId 表示。项目内置一份快照（data/related-cards.json），
 * 应用内点击"刷新卡牌数据"或运行 `npm run fetch-related` 可更新。
 */

export interface RelatedData {
  /** dbfId -> 衍生卡 dbfId 列表 */
  children: Record<string, number[]>;
  /** dbfId -> 母卡 dbfId */
  parents: Record<string, number>;
}

export function emptyRelatedData(): RelatedData {
  return { children: {}, parents: {} };
}

const API = 'https://hearthstone.blizzard.com/en-us/api/cards';
const PAGE_SIZE = 500;

export async function fetchRelatedFromBlizzard(
  onProgress?: (page: number, pageCount: number) => void,
): Promise<RelatedData> {
  const data = emptyRelatedData();
  let page = 1;
  let pageCount = 1;
  do {
    const url = `${API}?locale=en_US&collectible=0,1&pageSize=${PAGE_SIZE}&page=${page}`;
    const res = await fetch(url, { headers: { 'User-Agent': 'Mozilla/5.0 HearthMate' } });
    if (!res.ok) throw new Error(`HTTP ${res.status} (page ${page})`);
    const json = (await res.json()) as {
      pageCount?: number;
      cards?: { id: number; childIds?: number[]; parentId?: number }[];
    };
    pageCount = json.pageCount ?? 1;
    for (const c of json.cards ?? []) {
      if (Array.isArray(c.childIds) && c.childIds.length > 0) {
        data.children[String(c.id)] = c.childIds;
      }
      if (typeof c.parentId === 'number' && c.parentId > 0) {
        data.parents[String(c.id)] = c.parentId;
      }
    }
    onProgress?.(page, pageCount);
    page++;
  } while (page <= pageCount);
  return data;
}
