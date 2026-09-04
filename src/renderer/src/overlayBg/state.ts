/**
 * 悬浮层战棋面板共享：宿主接口与实例、主区/随从池上次指纹、随从池 tile 懒加载器。
 */
import { makeTileLazyLoader, type TileLazyLoader } from '../shared/dom.js';
import type { CardRowOpts } from '../shared/cardRow.js';

export interface OverlayBgHost {
  soloPanel: string | null;
  bgPanel: HTMLElement | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  setActiveTileLoader(loader: TileLazyLoader | null): void;
  render(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  tEnum(prefix: string, raw?: string): string;
  api: OverlayApi;
}

export let host: OverlayBgHost;
export const lastBgFp = { bg: '', bgPool: '' };
export const bgPoolTiles = makeTileLazyLoader();

export function setHost(h: OverlayBgHost): void {
  host = h;
}
