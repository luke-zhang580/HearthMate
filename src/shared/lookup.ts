/** 名称→统计表查找：精确、全小写、连字符 slug 三级回退（主进程 archetypes 与渲染层共用）。 */

function own<T>(map: Record<string, T>, key: string): T | undefined {
  // Object.hasOwn：0 / '' 等假值不穿透，原型链键（constructor / __proto__）不命中（D-30）
  return Object.hasOwn(map, key) ? map[key] : undefined;
}

/** 原型名查找：精确 → 小写 → 空白改连字符；不反向猜 slug */
export function lookupArchetypeStat<T>(
  name: string,
  map: Record<string, T> | undefined | null,
): T | undefined {
  if (!name || !map) return undefined;
  const exact = own(map, name);
  if (exact !== undefined) return exact;
  const lower = name.toLowerCase();
  const lowered = own(map, lower);
  if (lowered !== undefined) return lowered;
  return own(map, lower.replace(/\s+/g, '-'));
}
