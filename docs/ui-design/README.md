# HearthMate 前端 UI · 设计规范与参考资料（v2.1，2026-11-07）

现行规范是 [`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md)（FINAL-SPEC v2.1，按 `crates/hm-ui` 现行源码整理），[`SCREENS.md`](./SCREENS.md) 是各场景的组件清单与验收点。产品运行态的样式与图标以 `crates/hm-ui/static/styles/`（`tokens.css` 等）和 `crates/hm-ui/static/icons.svg` 为准，皮肤预设在 `crates/hm-contract/src/skin/`。2026-11-06 批准的 v3 改版已于 2026-11-07 实施完成，长期有效的规范已合入 `UI-DESIGN-SPEC.md` 和 `SCREENS.md`（v2.1），设计说明与 v3 交互原型都已移到项目外归档。

- **定稿双核素雅主题**（已作为皮肤预设实现）：
  - **风格 C（主推浅色 · 素雅宣纸 `Serene Alabaster`）**：宣纸米白 `#F4F3EF` + 纯白卡片 `#FFFFFF` + 普鲁士蓝 `#3568D4` + 浓墨字 `#1A1917`
  - **风格 E（主推深色 · 暮云水墨 `Dusk Ink Wash`）**：徽墨暖炭 `#181A20` + 松烟墨卡片 `#20242C` + 暮云青蓝 `#73A2CC` + 亚麻暖白字 `#ECEAE4`（以 `crates/hm-contract/src/skin/presets.rs` 与 `skin/vars.rs` 为准）
  - **C + E 双态联动**：桌面主窗口用风格 C，局内全屏悬浮层自动用风格 E
- **局内悬浮层 6 大场景**（对应 `crates/hm-ui/src/overlay/`）：
  1. `O-01/02` 构筑对局双面板（`#deck-panel` + `#opp-panel`）+ 对手扇形手牌弧线标记（`#opp-hand-markers`）+ 贴屏奥秘候选浮窗（`#secret-cands`）
  2. `O-03` 起手留牌贴牌舞台（`#mulligan-stage`，先手 3 张 / 后手 4 张）
  3. `O-06` 竞技场三选一贴牌舞台（`#arena-draft-stage`，两项胜率影响 + 两项选取率 + 地下竞技场传说礼包整组评分 + 重抽提示）与独立选秀窗（`#arena-draft-panel`）
  4. `O-05` 酒馆战棋面板（`#bg-panel`，单列环境盒 `.bg-env`、血量双折线 `.bg-hp-curve`、8 人排行榜与悬停上次阵容 `.bg-last-board`、随从池置顶 `#bg-pool-host`）
  5. `O-07/09` 协同描边与动态卡图池浮窗（`#hm-pool-tooltip` / `#hm-played-pool`）+ 16 项视觉符号图例（`#legend-pop`；原 `#card-pop` 整卡大图弹层已退役）
  6. `O-04` 等待对局态（`.waiting-card`）/ 局内无卡组态（`data-phase="nodeck"`）/ 对局结算态（`.turn-result`）
- **桌面主窗口 5 大工作区**（对应 `crates/hm-ui/src/pages/`）：`F-01` 首页、`F-02/03` 卡组 / 卡组库 / 组卡器、`F-04` 战绩（对局 / 统计 / 战棋三视图）与回合时间轴复盘、`F-05` 竞技场双赛制统计、`F-06` 外观与设置（外观组置顶）

## 目录内容

| 路径 | 内容 | 状态 |
| --- | --- | --- |
| [`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md) | 最终设计规范 v2.1（2026-11-07 并入 v3 原型已落地的规范）：核心原则、风格 C / E Token 全表、悬浮层与舞台、主窗口 | 现行 |
| [`SCREENS.md`](./SCREENS.md) | 画板与场景的组件清单及验收点 | 现行 |

v3 单文件交互原型 `prototype/v3.html` 及其目录说明 `prototype/README.md` 在 v3 改版实施完成后，已于 2026-11-08 按用户第十六轮裁定移出仓库（ROADMAP §4 D28 第 5 项），存于项目外归档。2026-09 v1 原型的 12 块画板（`prototype/boards/`）、截图（`preview/`）与只为还原画板留着的 `tokens.css` / `icons.svg` 参考副本，已于 2026-11-07 按用户第十四轮裁定移出仓库（ROADMAP §4 D26），存于项目外归档。由 npm 装配脚本拼接 v1 画板生成的单文件原型 `prototype/prototype.html` 曾随 `68a29f2d` 入库，`4f624fb2` 起移出版本库、改由 `.gitignore` 忽略；装配脚本在 r15 随 `2346e9a7` 删除，`.gitignore` 里的对应条目也已随 `9a7b6306` 删除；v2.0（风格 C / E）的单文件原型没有入库。对 FINAL-SPEC v1.0 的独立评审（`ui-design-REVIEW-CRITIC-2026-09-12.md`）也在项目外归档。
