/**
 * 主窗格式化小函数（app.ts / 战绩 / 竞技场共用）。
 * overlay 的 tEnum 空值回退是空串，不走这里。
 */
import { currentState } from './context.js';
import { t, fmtOr, tEnumOr } from './i18n.js';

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

/** mm:ss，满小时 hh:mm:ss；分钟也补零（与 overlayCounters.formatPaddedMmSs 同口径） */
export function fmtDuration(sec: number): string {
  const n = Math.max(0, Math.floor(sec));
  const h = Math.floor(n / 3600);
  const m = Math.floor((n % 3600) / 60);
  const s = n % 60;
  if (h > 0) {
    return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  }
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

/** 竞技场/胜率色阶（与 arenaPickScore.arenaOfferWrTone 同口径）：≥56 绿 / ≥45 中性 / 其余红 */
export function wrTone(wr: number): 'wr-high' | 'wr-mid' | 'wr-low' {
  if (wr >= 56) return 'wr-high';
  if (wr < 45) return 'wr-low';
  return 'wr-mid';
}
