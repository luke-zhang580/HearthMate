/**
 * 主进程与渲染层共用的纯函数（无 node / electron / DOM 依赖）。
 * 本目录以 ESM 单独编译到 dist/shared（测试树为 .test-dist/shared）：渲染层原生
 * import；CommonJS 的主进程经 Node ≥22.12 的 require(esm) 同步加载。
 */

/** 法力费用分桶：0-1 → 0，2..6 → 1..5，7+ → 6 */
export function costBucketIndex(cost: number): number {
  const c = Math.max(0, Math.floor(cost));
  if (c <= 1) return 0;
  if (c >= 7) return 6;
  return c - 1;
}

/** overlay 回合计时：满小时用 h:mm:ss，否则 m:ss（分钟不补零） */
export function formatMmSs(totalSec: number): string {
  const sec = Math.max(0, Math.floor(totalSec));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
  return `${m}:${s.toString().padStart(2, '0')}`;
}
