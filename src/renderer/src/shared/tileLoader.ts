/**
 * 「当前列表构建期间生效的懒加载器」作用域槽位（主窗 / 悬浮层共用；R-08 / O-11）。
 *
 * 旧实现是入口模块级变量 + 各构建器在每个出口手工 setActiveTileLoader(null)；中途异常即串台。
 * 这里改为 withTileLoader(loader, build)：进入时写槽位，try/finally 恢复上一层的值——
 * 支持嵌套（内层传 null 可在懒加载列表里插入同步写背景的小列表），异常也不会泄漏槽位。
 * mkRow / mkDeckRow 经 activeTileLoader() 读取当前值。
 *
 * 语义（含嵌套与异常恢复）由 src/shared/scopedSlot.makeScopedSlot 提供并在
 * src/main/test/rendererShared.test.ts 里被测试锁住。
 * 与 O 组 src/renderer/src/shared/tileLoader.ts 同路径同签名（合并时保留其一并去重）。
 */
import { makeScopedSlot } from '../../../shared/scopedSlot.js';
import type { TileLazyLoader } from './dom.js';

const slot = makeScopedSlot<TileLazyLoader>();

/** 当前构建作用域内生效的懒加载器；不在任何 withTileLoader 内为 null（同步写背景） */
export function activeTileLoader(): TileLazyLoader | null {
  return slot.get();
}

/**
 * 在 loader 作用域内运行 build；无论成功还是抛出，出口恢复上一层槽位值。
 * 调用方负责在重建容器前 loader.reset()（断开旧观察目标）。
 */
export function withTileLoader<T>(loader: TileLazyLoader | null, build: () => T): T {
  return slot.withValue(loader, build);
}
