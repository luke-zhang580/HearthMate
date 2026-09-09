/**
 * 增量渲染基建（app.ts / overlay.ts 共用）：
 * - contentFp：内容指纹（JSON 序列化），相同则跳过 DOM 重建；
 * - makeRenderScheduler：IPC 突发 state 合并到下一帧一次 render，始终读最新 state。
 */

import { contentFingerprint } from '../../../shared/overlay.js';

/**
 * 内容指纹。单源：src/shared/overlay.contentFingerprint（序列化失败返回 undefined；R-14）。
 * 失败哨兵由调用方指定：
 * - 悬浮层用稳定哨兵 'fp:err'（默认），避免该面板每帧 dirty 空转；
 * - 主窗传易变哨兵（Date.now），宁可多渲染一次。
 */
export function contentFp(slice: unknown, errSentinel: () => string = () => 'fp:err'): string {
  return contentFingerprint(slice) ?? errSentinel();
}

/** 主窗各标签页用的易变哨兵版本：序列化失败时永不命中上次指纹，宁可多渲染一次。 */
export function contentFpVolatile(slice: unknown): string {
  return contentFp(slice, () => `err:${Date.now()}`);
}

/**
 * rAF 合并渲染工厂：
 * - render()：立即渲染，并取消未执行的合并帧（与两入口原实现一致，直调优先于合并帧）；
 * - scheduleRender()：合并到下一帧一次 render。
 */
export function makeRenderScheduler(doRender: () => void): {
  render: () => void;
  scheduleRender: () => void;
} {
  let raf = 0;
  const render = (): void => {
    if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
    doRender();
  };
  const scheduleRender = (): void => {
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      render();
    });
  };
  return { render, scheduleRender };
}
