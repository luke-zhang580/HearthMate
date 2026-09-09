/**
 * 主窗格式化小函数（app.ts / 战绩 / 竞技场共用）。
 * overlay 的 tEnum 空值回退是空串，不走这里。
 */
import { currentState } from './context.js';
import { t, tEnumOr } from './i18n.js';
import { formatPaddedMmSs } from '../../../shared/overlay.js';
import { arenaOfferWrTone } from '../../../shared/arena.js';

/** 与 overlayCounters.i18nEnumValue 同口径（缺 raw 回退 misc.unknown） */
export function tEnum(prefix: string, raw?: string): string {
  return tEnumOr(prefix, raw, t('misc.unknown'));
}

/** 短时间：月/日 时:分（选项与 overlayCounters.FMT_TIME_OPTS 同口径） */
export function fmtTime(ts: number): string {
  return new Date(ts).toLocaleString(currentState()?.lang ?? 'zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

/** mm:ss，满小时 hh:mm:ss；分钟也补零。单源：src/shared/overlay.formatPaddedMmSs（R-14） */
export const fmtDuration: (sec: number) => string = formatPaddedMmSs;

/** 竞技场/胜率色阶：≥56 绿 / ≥45 中性 / 其余红。单源：src/shared/arena.arenaOfferWrTone（R-14） */
export const wrTone: (wr: number) => 'wr-high' | 'wr-mid' | 'wr-low' = arenaOfferWrTone;
