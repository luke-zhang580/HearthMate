/**
 * 金标导出的确定性时钟与时区（P0-B）。
 *
 * Tracker 的若干 VM 字段派生自墙钟（`turnStartedAt`、`matchStartedAt`、思考时长），
 * 而 `hs/logTime` 的日期折叠走的是**本地时区**的自然日。两者叠加的后果是：
 * 同一份合成日志在不同时刻、不同时区跑出来的 vm.json 不同——金标就不可比对了。
 *
 * 因此导出与自检一律：
 *   1. 把进程时区钉到 UTC（Node 在给 `process.env.TZ` 赋值后会重建时区缓存）；
 *   2. 把 `tracker.now` 换成返回 GOLDEN_NOW_MS 的常量时钟。
 * Rust 侧对拍时用同一个常量与 UTC 即可复现。
 */

/** 金标时区：所有自然日折叠按 UTC 算 */
export const GOLDEN_TZ = 'UTC';

/**
 * 金标墙钟：2026-09-19T12:00:00Z。
 * 选 12:00 是为了让夹具缺省的 `10:00:00.0000000` 行落在「同一自然日、且早于现在」，
 * 从而稳定走 gameVM 的 `matchStartedAt = 日志时刻` 分支而不是墙钟兜底分支。
 */
export const GOLDEN_NOW_MS = Date.UTC(2026, 8, 19, 12, 0, 0);

/** 常量时钟；赋给 `tracker.now` */
export function goldenNow(): number {
  return GOLDEN_NOW_MS;
}

/**
 * 把本进程钉到 UTC。必须在任何日期计算之前调用。
 * @returns 生效与否（个别平台上 TZ 重设可能无效，此时调用方应报错而不是产出不可比对的金标）
 */
export function useGoldenTimezone(): boolean {
  process.env.TZ = GOLDEN_TZ;
  return new Date(GOLDEN_NOW_MS).getTimezoneOffset() === 0;
}
