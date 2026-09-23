/** 悬浮层 / 独立面板窗入口（overlay.html 的唯一脚本）：取宿主桥 → 建窗 → 启动。编排逻辑全在 overlay.ts（D1-14）。 */
import { initOverlayBridge } from './shared/bridge.js';
import { createOverlay } from './overlay.js';

void createOverlay(initOverlayBridge()).start();
