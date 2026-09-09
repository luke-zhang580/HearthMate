/** 有界 Map 缓存（渲染层卡组分析缓存等只增不减的 Map 用；主进程可复用）。 */

/** 写入并按插入顺序淘汰最旧项，使 map.size ≤ max（max ≤ 0 视为 1） */
export function setBounded<K, V>(map: Map<K, V>, key: K, value: V, max: number): void {
  const cap = Math.max(1, Math.floor(max));
  // 重写已有键：先删再插，使其成为最新项
  if (map.has(key)) map.delete(key);
  map.set(key, value);
  while (map.size > cap) {
    const oldest = map.keys().next();
    if (oldest.done) break;
    map.delete(oldest.value);
  }
}
