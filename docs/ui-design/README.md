# HearthMate 前端 UI · 设计规范与参考资料（v2.1，2026-11-07）

现行规范是 [`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md)（FINAL-SPEC v2.1，按 `crates/hm-ui` 现行源码整理），[`SCREENS.md`](./SCREENS.md) 是各场景的组件清单与验收点。产品运行态的样式与图标以 `src/renderer/styles/`（`tokens.css` 等）和 `src/renderer/icons.svg` 为准，皮肤预设在 `crates/hm-contract/src/skin/`。2026-11-06 批准的 v3 改版已于 2026-11-07 实施完成，长期有效的规范已合入 `UI-DESIGN-SPEC.md` 和 `SCREENS.md`（v2.1），设计说明归档为 [`archive/ui-design-PROTOTYPE-v3.md`](../archive/ui-design-PROTOTYPE-v3.md)。

- **定稿双核素雅主题**（已作为皮肤预设实现）：
  - **风格 C（主推浅色 · 素雅宣纸 `Serene Alabaster`）**：宣纸米白 `#F4F3EF` + 纯白卡片 `#FFFFFF` + 普鲁士蓝 `#3568D4` + 浓墨字 `#1A1917`
  - **风格 E（主推深色 · 暮云水墨 `Dusk Ink Wash`）**：徽墨暖炭 `#181A20` + 松烟墨卡片 `#20242C` + 暮云青蓝 `#73A2CC` + 亚麻暖白字 `#ECEAE4`（以 `crates/hm-contract/src/skin/presets.rs` 与 `skin/vars.rs` 为准）
  - **C + E 双态联动**：桌面主窗口用风格 C，局内全屏悬浮层自动用风格 E
- **局内悬浮层 6 大场景**（对应 `crates/hm-ui/src/overlay/`）：
  1. `O-01/02` 构筑对局双面板（`#deck-panel` + `#opp-panel`）+ 对手扇形手牌弧线标记（`#opp-hand-markers`）+ 贴屏奥秘候选浮窗（`#secret-cands`）
  2. `O-03` 起手留牌贴牌舞台（`#mulligan-stage`，先手 3 张 / 后手 4 张）
  3. `O-06` 竞技场三选一贴牌舞台（`#arena-draft-stage`，4 项胜率影响 + 地下竞技场传说礼包整组评分 + 重抽提示）与独立选秀窗（`#arena-draft-panel`）
  4. `O-05` 酒馆战棋面板（`#bg-panel`，单列环境盒 `.bg-env`、血量双折线 `.bg-hp-curve`、8 人排行榜与悬停上次阵容 `.bg-last-board`、随从池置顶 `#bg-pool-host`）
  5. `O-07/09` 双栏卡牌大图与生成池筛选器（`#card-pop.has-related`）+ 15 项视觉符号图例（`#card-pop.text-mode`）
  6. `O-04` 等待对局态（`.waiting-card`）/ 局内无卡组态（`data-phase="nodeck"`）/ 对局结算态（`.turn-result`）
- **桌面主窗口 5 大工作区**（对应 `crates/hm-ui/src/pages/`）：`F-01` 首页、`F-02/03` 卡组 / 卡组库 / 组卡器、`F-04` 战绩（对局 / 统计 / 战棋三视图）与回合时间轴复盘、`F-05` 竞技场双赛制统计、`F-06` 外观与设置（外观组置顶）

## 目录内容

| 路径 | 内容 | 状态 |
| --- | --- | --- |
| [`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md) | 最终设计规范 v2.1（2026-11-07 并入 v3 原型已落地的规范）：核心原则、风格 C / E Token 全表、悬浮层与舞台、主窗口 | 现行 |
| [`SCREENS.md`](./SCREENS.md) | 画板与场景的组件清单及验收点 | 现行 |
| [`tokens.css`](./tokens.css) / [`icons.svg`](./icons.svg) | 设计令牌与线性图标的参考副本 | 参考；不要删除：v1 画板（`prototype/boards/`）用到的图标符号与令牌变量只定义在这两份文件里，删了画板就无法还原 |
| [`prototype/v3.html`](./prototype/v3.html) | v3 单文件交互原型（浏览器直接打开；令牌与配色取自现行皮肤预设） | 历史参考：2026-11-07 实施完成，设计说明归档为 [`archive/ui-design-PROTOTYPE-v3.md`](../archive/ui-design-PROTOTYPE-v3.md)；裁决见 ROADMAP §4 D12 |
| [`prototype/boards/`](./prototype/boards/) | 2026-09 v1 原型的 12 块画板（HTML 片段，依赖本目录 `tokens.css`），说明见 [`prototype/README.md`](./prototype/README.md) | 历史参考 |
| [`preview/`](./preview/) | v1 画板截图（2026-09-19） | 历史参考 |

单文件交互原型 `prototype/prototype.html` 原由 npm 装配脚本拼接画板生成、从未入库，r15 去 npm 后已没有生成入口（`.gitignore` 里的对应条目也已随 `9a7b6306` 删除）；v2.0（风格 C / E）的单文件原型没有入库。对 FINAL-SPEC v1.0 的独立评审已移至 [`archive/ui-design-REVIEW-CRITIC-2026-09-12.md`](../archive/ui-design-REVIEW-CRITIC-2026-09-12.md)。
