/** 名称→统计表查找：精确、全小写、连字符 slug 三级回退（主进程 archetypes 与渲染层共用）。 */

/** 原型名查找：精确 → 小写 → 空白改连字符；不反向猜 slug */
export function lookupArchetypeStat<T>(
  name: string,
  map: Record<string, T> | undefined | null,
): T | undefined {
  if (!name || !map) return undefined;
  if (map[name]) return map[name];
  const lower = name.toLowerCase();
  if (map[lower]) return map[lower];
  return map[lower.replace(/\s+/g, '-')];
}
