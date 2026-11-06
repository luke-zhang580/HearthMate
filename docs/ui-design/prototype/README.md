# HearthMate 原型

本目录有两套原型：

- **`v3.html`（2026-11-06 批准，待实施）**：单文件交互原型，浏览器直接打开，无外部依赖；8 屏（首页、卡组、卡组库、战绩、竞技场、设置、悬浮层对局 / 留牌），主窗有浅色 / 深色两态，令牌与配色取自现行皮肤预设。设计说明见 [`../PROTOTYPE-v3.md`](../PROTOTYPE-v3.md)。
- **`boards/*.html`（2026-09，v1）**：12 块画板。每块是一个 `<section class="screen">` HTML 片段，依赖 [`../tokens.css`](../tokens.css) 的设计令牌，不能单独打开渲染；截图见 [`../preview/`](../preview/)。

注意事项：

- 单文件原型 `prototype.html` 原由 npm 装配脚本拼接画板生成，路径已被 `.gitignore` 忽略；r15 去 npm 后没有生成入口，新原型不要用这个文件名。
- v2.0（风格 C / E 双核素雅主题）的单文件原型没有入库。现行设计以 [`../UI-DESIGN-SPEC.md`](../UI-DESIGN-SPEC.md)（FINAL-SPEC v2.0）和 [`crates/hm-ui/src/`](../../../crates/hm-ui/src/lib.rs) 源码为准。
- `boards/` 被 `xtask/src/locks/tokens.rs` 扫描（被删的 CSS 变量不得复现），不要删除或改名，新原型也不要放进这个目录。`v3.html` 不在扫描范围内。
- 不要新增独立的 `.js` / `.ts` / `.mjs` / `package*.json` 文件：`cargo xtask de-npm-check` 按扩展名统计，HTML 内联脚本不计入。

v1 画板清单：

| 画板 | 内容 |
| --- | --- |
| `C01-components.html` | 组件规范 · 卡牌行 / 五通道 / token |
| `F01-status.html` | F-01 状态页（主窗） |
| `F02-deck.html` | 卡组页 |
| `F03-decklib.html` | 卡组库 + 组卡器 |
| `F04-matches.html` | F-04 战绩页（主窗） |
| `F05-arena.html` | F-05 竞技场页（主窗） |
| `F06-settings.html` | 设置页（外观组展开） |
| `F08-feedback.html` | F-07 + F-08 反馈组件与首启选择卡 |
| `O01-ovl-deck.html` | 悬浮层 · 我的卡组面板 / 对手面板 |
| `O03-ovl-states.html` | 悬浮层 · 调度助手 / 等待 · 结算 / 图例 |
| `O05-ovl-bg.html` | 战棋面板 · 三选一舞台 · 手牌弧形条 |
| `O07-pop-skin.html` | 卡牌弹层 / tooltip 与皮肤系统 |
