# HearthMate 前端 UI 升级 · 设计稿与规范（v2.0，2026-10-15）

- **交互式高保真原型（单文件直开，含风格 C / E 与双态联动切换）**：[`prototype/prototype.html`](./prototype/prototype.html)
  - **定稿双核素雅主题**：
    - **风格 C（主推浅色 · 素雅宣纸 `Serene Alabaster`）**：宣纸米白 `#F4F3EF` + 纯白卡片 `#FFFFFF` + 普鲁士蓝 `#3568D4` + 浓墨字 `#1A1917`
    - **风格 E（主推深色 · 暮云水墨 `Dusk Ink Wash`）**：徽墨暖炭 `#191B1F` + 松烟墨卡片 `#22252B` + 暮云青蓝 `#73A2CC` + 亚麻暖白字 `#E7E4DC`
    - **C + E 双态联动模式**：桌面主窗口采用风格 C（素雅宣纸），局内全屏悬浮窗自动采用风格 E（暮云水墨）
  - **局内悬浮层 · 6 大源码级重构场景**（100% 对应 `crates/hm-ui/src/overlay/`）：
    1. `O-01/02` 构筑对局双面板（`#deck-panel` + `#opp-panel`）+ 对手扇形手牌弧线标记（`#opp-hand-markers`）+ 贴屏奥秘候选浮窗（`#secret-cands`）
    2. `O-03` 起手留牌贴牌舞台（`#mulligan-stage`，支持先手 3 张 / 后手 4 张切换）
    3. `O-06` 竞技场三选一贴牌舞台（`#arena-draft-stage`，含 4 项胜率影响 + 第 5 项地下竞技场传说礼包整组评分 + 重抽提示）与独立选秀窗（`#arena-draft-panel`）
    4. `O-05` 酒馆战棋面板（`#bg-panel`，含单列环境盒 `.bg-env`、血量双折线 `.bg-hp-curve`、8 人排行榜与悬停上次阵容 `.bg-last-board`、随从池置顶 `#bg-pool-host`）
    5. `O-07/09` 双栏卡牌大图与生成池筛选器（`#card-pop.has-related`）+ 17 项视觉符号图例（`#card-pop.text-mode`）
    6. `O-04` 等待对局态（`.waiting-card`）/ 局内无卡组态（`data-phase="nodeck"`）/ 对局结算态（`.turn-result`）
  - **桌面主窗口 · 5 大功能工作区**（对应 `crates/hm-ui/src/main_win/`）：
    1. `F-01` 状态与今日概览（`#tab-status`）
    2. `F-02/03` 卡组、卡组库与组卡器（`#tab-deck` + `#tab-decklib`）
    3. `F-04` 战绩与回合时间轴复盘（`#tab-matches`）
    4. `F-05` 竞技场双赛制统计与战棋名次墙（`#tab-arena`）
    5. `F-06` 外观与设置（`#tab-settings`，外观组置顶）
- [`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md)：最终设计规范 v2.0（核心原则、风格 C/E Token 全表、局内悬浮层与舞台源码级规范、桌面主窗口规范）
- [`SCREENS.md`](./SCREENS.md)：各画板与场景的组件清单及验收状态表
- [`tokens.css`](./tokens.css) / [`icons.svg`](./icons.svg)：设计令牌与 SVG 线性图标参考库（产品运行态以 `src/renderer/styles/tokens.css` 与 `src/renderer/icons.svg` 为准）
