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

/** 每种语言一份 PluralRules（构造不便宜，按语言缓存） */
const pluralRulesByLang = new Map<string, Intl.PluralRules>();

function pluralCategory(lang: string, n: number): Intl.LDMLPluralRule {
  let rules = pluralRulesByLang.get(lang);
  if (!rules) {
    try {
      rules = new Intl.PluralRules(lang);
    } catch {
      rules = new Intl.PluralRules('en-US');
    }
    pluralRulesByLang.set(lang, rules);
  }
  return rules.select(n);
}

/**
 * 带复数的 fmt（UI-16）：按 `Intl.PluralRules(lang).select(n)` 取 `<key>.<类别>`
 * （`one` / `two` / `few` / `many` / `zero`），locale 没有这一档就退回 `<key>`（= other）。
 * 中文只有 other 一档，于是永远走 `<key>`；英文 n = 1 走 `<key>.one`（「1 card」而不是「1 cards」）。
 * `{n}` 自动注入，vars 里再给 n 会覆盖它（比如要传格式化过的字符串）。
 */
export function fmtPlural(
  key: string,
  n: number,
  vars: Record<string, string | number> = {},
): string {
  const st = currentState();
  const cat = pluralCategory(st?.lang ?? 'zh-CN', n);
  const variant = `${key}.${cat}`;
  const chosen = cat !== 'other' && st?.i18n[variant] != null ? variant : key;
  return fmt(chosen, { n, ...vars });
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

/**
 * 把一棵 DOM 里的 `data-i18n*` 标记按当前语言写回属性。
 *
 * 四种标记，覆盖面就是「切语言时必须跟着变的文字」：
 * - `data-i18n` → `textContent`（节点内不得有子元素，domI18n 测试锁住这条）；
 * - `data-i18n-placeholder` → `placeholder`；
 * - `data-i18n-aria` → `aria-label`，给纯图标按钮与无可见标签的输入框；
 * - `data-i18n-tip` → `data-tip`，喂给 ui/tip.ts 的自绘 tooltip。
 *
 * 后两者是补课：此前这类文案只能硬编码成「中文 / English」双语串塞进 HTML，
 * 切语言时不变，读屏用户两种语言各听一半。
 */
export function applyI18nAttrs(root: ParentNode = document): void {
  root.querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n!);
  });
  root
    .querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-i18n-placeholder]')
    .forEach((el) => {
      el.placeholder = t(el.dataset.i18nPlaceholder!);
    });
  root.querySelectorAll<HTMLElement>('[data-i18n-aria]').forEach((el) => {
    el.setAttribute('aria-label', t(el.dataset.i18nAria!));
  });
  root.querySelectorAll<HTMLElement>('[data-i18n-tip]').forEach((el) => {
    el.setAttribute('data-tip', t(el.dataset.i18nTip!));
  });
}
