/**
 * 悬浮层战棋面板共享：宿主接口与实例、主区/随从池上次指纹、随从池 tile 懒加载器。
 */
import { makeTileLazyLoader } from '../shared/dom.js';
import type { CardRowOpts } from '../shared/cardRow.js';

export interface OverlayBgHost {
  soloPanel: string | null;
  bgPanel: HTMLElement | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  render(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  tEnum(prefix: string, raw?: string): string;
  api: OverlayApi;
}

export let host: OverlayBgHost;
/**
 * bg = 结构指纹（整建），bgValues = 数值指纹（原位 patch），bgPool = 随从池独立指纹，
 * bgSub = 头部「回合 · 酒馆 · 金币」胶囊行（D2-30 #4，每帧跑、只在文案变了时重写）
 */
export const lastBgFp = { bg: '', bgValues: '', bgPool: '', bgSub: '' };
export const bgPoolTiles = makeTileLazyLoader();

export function setHost(h: OverlayBgHost): void {
  host = h;
}
