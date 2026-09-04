/**
 * 悬浮层构筑/对手/竞技场面板共享：宿主接口与实例、各面板上次内容指纹。
 */
import type { TileLazyLoader } from '../shared/dom.js';
import type { CardRowOpts } from '../shared/cardRow.js';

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
  setActiveTileLoader(loader: TileLazyLoader | null): void;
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
    pos: { x: number; y: number },
    defX: number,
    defY: number,
  ): { x: number; y: number } | null;
}

export let ui: OverlayConstructedHost;
export const lastFp = { deck: '', opp: '', hand: '', arena: '' };

export function initOverlayConstructed(h: OverlayConstructedHost): void {
  ui = h;
}
