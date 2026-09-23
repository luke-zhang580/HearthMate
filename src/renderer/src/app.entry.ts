/** 主窗入口（index.html 的唯一脚本）：取宿主桥 → 建主窗 → 启动。编排逻辑全在 app.ts（D1-14）。 */
import { initMainBridge } from './shared/bridge.js';
import { createMainApp } from './app.js';

void createMainApp(initMainBridge()).start();
