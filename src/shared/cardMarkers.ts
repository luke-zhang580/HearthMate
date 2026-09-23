/**
 * 机制标记（对手手牌 / 衍生物芯片）的单源：主进程裁剪、渲染层取文案都从这里取。
 * 纯数据与纯函数，无 Node / DOM 依赖。
 */
import type { TrackedMechanic } from './contract/index.js';

export const TRACKED_MECHANICS = [
  'TAUNT',
  'DEATHRATTLE',
  'DIVINE_SHIELD',
  'POISONOUS',
  'LIFESTEAL',
  'RUSH',
  'CHARGE',
  'STEALTH',
  'SECRET',
  'REBORN',
  'WINDFURY',
  'DISCOVER',
  'OVERLOAD',
  'COMBO',
  'OUTCAST',
  'FORGE',
  'TRADEABLE',
  'TITAN',
] as const satisfies readonly TrackedMechanic[];

/** 定义在 Rust（`hm_core::types::TrackedMechanic`，C1-11 / D-1 单源），这里 re-export。 */
export type { TrackedMechanic };

/** 编译期对拍：Rust 枚举里有、`TRACKED_MECHANICS` 漏掉的机制会让这一行编不过（C1-11）。 */
export const TRACKED_MECHANICS_COMPLETE: [
  Exclude<TrackedMechanic, (typeof TRACKED_MECHANICS)[number]>,
] extends [never]
  ? true
  : never = true;

/** 标记 → i18n 键；渲染层应用它而不是手拼 `marker.${m}`。 */
export const MARKER_I18N: Readonly<Record<TrackedMechanic, `marker.${TrackedMechanic}`>> = {
  TAUNT: 'marker.TAUNT',
  DEATHRATTLE: 'marker.DEATHRATTLE',
  DIVINE_SHIELD: 'marker.DIVINE_SHIELD',
  POISONOUS: 'marker.POISONOUS',
  LIFESTEAL: 'marker.LIFESTEAL',
  RUSH: 'marker.RUSH',
  CHARGE: 'marker.CHARGE',
  STEALTH: 'marker.STEALTH',
  SECRET: 'marker.SECRET',
  REBORN: 'marker.REBORN',
  WINDFURY: 'marker.WINDFURY',
  DISCOVER: 'marker.DISCOVER',
  OVERLOAD: 'marker.OVERLOAD',
  COMBO: 'marker.COMBO',
  OUTCAST: 'marker.OUTCAST',
  FORGE: 'marker.FORGE',
  TRADEABLE: 'marker.TRADEABLE',
  TITAN: 'marker.TITAN',
};

/** 身份已知时行上不写「可能 N」，悬停仍可用 possibleJson。 */
export function showPossibleCount(knownCardId: string | undefined, poolLen: number): boolean {
  return !knownCardId && poolLen > 0;
}
