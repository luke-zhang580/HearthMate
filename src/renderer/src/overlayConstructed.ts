/**
 * 悬浮层构筑 / 对手 / 竞技场选秀面板入口（barrel）。
 * 分节在 ./overlayConstructed/：state（宿主 + 指纹）、deck、opp、arena。
 */
export {
  initOverlayConstructed,
  invalidateOverlayFps,
  type OverlayConstructedHost,
  type OverlayFpKey,
} from './overlayConstructed/state.js';
export { renderDeckPanel, patchDeckPanelValues } from './overlayConstructed/deck.js';
export { renderOppPanel } from './overlayConstructed/opp.js';
export { renderArenaDraftPanel } from './overlayConstructed/arena.js';
export { renderMulliganStage, mulliganAvoidRects } from './overlayConstructed/mulligan.js';
export { renderOppHandMarkers, hideOppHandMarkers } from './overlayConstructed/oppHandMarkers.js';
