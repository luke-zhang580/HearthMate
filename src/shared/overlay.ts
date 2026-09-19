/**
 * 悬浮层 / 主窗口共用的纯函数与常量（无 DOM、无 node/electron）的**再导出桶**。
 *
 * 实现已按用途拆进 `src/shared/overlay/`：
 *   geometry 几何与落位 · counters 机制计数器 · bg 酒馆战棋 · pop 卡牌弹层 ·
 *   fp 指纹切片 · panel 面板显示口径 · prob 抽牌概率
 * 拆分前这里是 1805 行 172 个导出的杂物间（docs/12 §1.3-1）：主进程与 36 个渲染文件
 * 都 import 它，谁也说不清一个函数该放哪。本文件保留下来只为让那 30 多处 import 不必改动，
 * 新代码请直接 import 具体模块，不要再往这里加实现。
 */
export * from './overlay/geometry.js';
export * from './overlay/counters.js';
export * from './overlay/bg.js';
export * from './overlay/pop.js';
export * from './overlay/fp.js';
export * from './overlay/panel.js';
export * from './overlay/prob.js';
/** 生成池「可能的牌」计数口径与卡面标记同源，从 cardMarkers 直接透出（历史调用方认这个出口） */
export { showPossibleCount } from './cardMarkers.js';
