/**
 * 卡行 tile 背景懒加载器的「当前活动槽位」（app.ts / overlay.ts 共用）。
 *
 * 面板 build 期间把槽位指到自己的 loader，期间所有 mkRow 自动走懒加载；
 * 槽位为 null 时 mkRow 保持同步写背景（弹层等小列表）。
 * 此前各面板靠调用纪律在每个出口 set(null)，中途异常即懒加载器串台（R-08 / O-11）：
 * 现在统一经 withTileLoader 包住 build，try/finally 保证出口恢复上一份（支持嵌套）。
 * 槽位语义由 src/shared/overlay.ts makeScopedSlot 提供（有测试）。
 */
import type { TileLazyLoader } from './dom.js';
import { makeScopedSlot } from '../../../shared/overlay.js';

const slot = makeScopedSlot<TileLazyLoader>();

/** 当前面板构建期间生效的懒加载器；null = 同步写背景 */
export function activeTileLoader(): TileLazyLoader | null {
  return slot.get();
}

/** 在 loader 生效的作用域内执行 build；无论正常返回还是抛错都恢复上一份槽位 */
export function withTileLoader<T>(loader: TileLazyLoader | null, build: () => T): T {
  return slot.within(loader, build);
}
