/**
 * 悬浮层构筑/对手/竞技场面板共享：宿主接口与实例、各面板上次内容指纹。
 */
import type { CardRowOpts } from '../shared/cardRow.js';
import { invalidateFps } from '../../../shared/overlay.js';
import type { OverlayPixelPos } from '../../../shared/types.js';

export interface OverlayConstructedHost {
  soloPanel: string | null;
  deckPanel: HTMLElement;
  oppPanel: HTMLElement;
  bgPanel: HTMLElement | null;
  arenaDraftPanel: HTMLElement | null;
  arenaDraftStage: HTMLElement | null;
  handMarksStrip: HTMLElement | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  tEnum(prefix: string, raw?: string): string;
  api: OverlayApi;
  render(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  bindOverlayFold(head: HTMLElement, key: string): void;
  overlayFoldMark(key: string): string;
  secretSection(): HTMLElement | null;
  graveSection(side: 'mine' | 'opp'): HTMLElement | null;
  effectsSection(side: 'mine' | 'opp'): HTMLElement | null;
  playOrderSection(side: 'mine' | 'opp'): HTMLElement | null;
  gameChangersSection(side: 'mine' | 'opp'): HTMLElement | null;
  discoverSection(): HTMLElement | null;
  mySecretsSection(): HTMLElement | null;
  currentHandSection(): HTMLElement | null;
  mulliganSection(): HTMLElement | null;
  fillFooterThink(foot: HTMLElement): void;
  /** §6.1 槽⑦「今日」胶囊（战棋四项进 tooltip 键值表）；关闭会话摘要时为 null */
  sessionFootPill(): HTMLElement | null;
  unknownRow(count: number): HTMLElement;
  overlayFold: Record<string, boolean>;
  graveMineCollapsed: boolean;
  graveOppCollapsed: boolean;
  metaForIds(ids: string[]): unknown;
  metaSourcesForIds(ids: string[]): unknown;
  updateTurnElapsed(): void;
  ensureTurnElapsedTimer(): void;
  positionPanel(
    panel: HTMLElement,
    pos: OverlayPixelPos,
    defX: number,
    defY: number,
  ): OverlayPixelPos | null;
}

export let ui: OverlayConstructedHost;
/** 各面板上次 DOM 重建的内容指纹；相同则跳过重建与 fitBodyZoom */
export const lastFp = { deck: '', opp: '', hand: '', arena: '' };
export type OverlayFpKey = keyof typeof lastFp;

/**
 * 早退分支（如双屏主播模式）清空某面板 DOM 后必须调用：作废对应指纹，
 * 面板重显时按内容指纹补渲染而不是残留空白（O-01）。默认全部作废。
 */
export function invalidateOverlayFps(keys?: readonly OverlayFpKey[]): OverlayFpKey[] {
  return invalidateFps(lastFp, keys);
}

export function initOverlayConstructed(h: OverlayConstructedHost): void {
  ui = h;
}
