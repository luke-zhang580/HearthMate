# HearthMate 原型

本目录只有 v3 单文件交互原型：

- **`v3.html`（2026-11-06 批准，2026-11-07 实施完成）**：浏览器直接打开，无外部依赖；8 屏（首页、卡组、卡组库、战绩、竞技场、设置、悬浮层对局 / 留牌），主窗有浅色 / 深色两态，令牌与配色取自现行皮肤预设。设计说明（`ui-design-PROTOTYPE-v3.md`）已移到项目外归档，裁决见 [ROADMAP](../../ROADMAP.md) §4 D12。

注意事项：

- 2026-09 的 v1 原型（`boards/*.html` 12 块画板、`../preview/` 截图，以及只为还原画板留着的 `../tokens.css` / `../icons.svg`）已于 2026-11-07 按用户第十四轮裁定移出仓库（ROADMAP §4 D26），存于项目外归档；git 历史里也能取回。
- 单文件原型 `prototype.html` 原由 npm 装配脚本拼接画板生成、从未入库；r15 去 npm 后没有生成入口，`.gitignore` 里的对应条目也已随 `9a7b6306` 删除。
- v2.0（风格 C / E 双核素雅主题）的单文件原型没有入库。现行设计以 [`../UI-DESIGN-SPEC.md`](../UI-DESIGN-SPEC.md)（FINAL-SPEC v2.1）和 [`crates/hm-ui/src/`](../../../crates/hm-ui/src/lib.rs) 源码为准。
- 不要新增独立的 `.js` / `.ts` / `.mjs` / `package*.json` 文件：`cargo xtask de-npm-check` 按扩展名统计，HTML 内联脚本不计入。
