/**
 * i18n 工具（app.ts / overlay.ts 共用，消除双份复制）。
 *
 * 回退口径（全库统一）：
 * - t()：缺键显示键名（便于发现漏收录的 key）；
 * - tOr()/fmtOr()：缺键回退到调用点给定的英文文案（fallback 串一律用英文书写）；
 * - tEnumOr()：raw 缺失时的展示由各窗口自定（主窗 misc.unknown / 悬浮层空串），
 *   经 emptyFallback 参数传入；口径单源为 src/shared/overlay.i18nEnumValue。
 */

import { currentState } from './context.js';
import {
  i18nEnumValue,
  isArenaLiveGameType,
  overlayArtLocale,
  overlayDeckDisplayName,
} from '../../../shared/overlay.js';

export function t(key: string): string {
  return currentState()?.i18n[key] ?? key;
}

export function fmt(key: string, vars: Record<string, string | number>): string {
  let s = t(key);
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** t() 变体：locales 尚未收录该 key 时回退到给定文案（避免界面出现原始 key 名） */
export function tOr(key: string, fallback: string): string {
  return currentState()?.i18n[key] ?? fallback;
}

/** fmt() 变体：key 缺失时用回退模板做占位替换 */
export function fmtOr(
  key: string,
  fallback: string,
  vars: Record<string, string | number>,
): string {
  let s = currentState()?.i18n[key] ?? fallback;
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/**
 * 带前缀的枚举翻译（class.MAGE / gt.GT_RANKED / scene.HUB），缺译时显示原文。
 * raw 缺失时的回退由调用方窗口指定（主窗传 t('misc.unknown')，悬浮层传 ''）。
 */
export function tEnumOr(prefix: string, raw: string | undefined, emptyFallback: string): string {
  return i18nEnumValue(currentState()?.i18n, prefix, raw, emptyFallback);
}

/** 竞技场 / 地下竞技场对局类型。单源：src/shared/overlay.isArenaLiveGameType（R-14） */
export const isArenaGameType: (gt?: string) => boolean = isArenaLiveGameType;

/** 卡组名展示：竞技场/地下竞技场无名字时用模式名兜底。单源：overlayDeckDisplayName（R-14） */
export function displayDeckName(
  name: string | undefined | null,
  gameType?: string,
  emptyFallback = '',
): string {
  // isArenaGameType 为真时 gameType 必有值，两窗口的 tEnum 空值回退差异在此不生效
  const arenaFallback = isArenaGameType(gameType) ? tEnumOr('gt', gameType, '') : undefined;
  return overlayDeckDisplayName(name, arenaFallback, emptyFallback);
}

/** state.lang → 卡图 CDN 路径段。单源：src/shared/overlay.overlayArtLocale（R-14） */
export function artLocale(): string {
  return overlayArtLocale(currentState()?.lang);
}
