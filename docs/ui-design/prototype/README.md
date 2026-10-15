# HearthMate 高保真交互原型（v2.0）

- **主原型文件（直接用浏览器打开即可交互）**：[`prototype.html`](./prototype.html)
- **依据规范**：[`../UI-DESIGN-SPEC.md`](../UI-DESIGN-SPEC.md)（FINAL-SPEC v2.0，2026-10-15）
- **源码映射基线**：[`crates/hm-ui/src/overlay/`](../../../crates/hm-ui/src/overlay/mod.rs) 与 [`crates/hm-ui/src/main_win/`](../../../crates/hm-ui/src/main_win/mod.rs)

## 核心特性

1. **定稿双核素雅风格实时切换**：
   - **风格 C · 素雅宣纸 (`Serene Alabaster`)**：日间/浅色默认主题（`#F4F3EF` 宣纸米白 + `#3568D4` 普鲁士蓝 + `#1A1917` 浓墨黑字）。
   - **风格 E · 暮云水墨 (`Dusk Ink Wash`)**：夜间/深色默认主题（`#191B1F` 徽墨暖炭 + `#73A2CC` 暮云青蓝 + `#E7E4DC` 亚麻宣纸白字）。
   - **C + E 双态联动模式**：桌面主窗口采用风格 C（素雅宣纸），局内全屏悬浮窗自动采用风格 E（暮云水墨）。
2. **局内悬浮层 6 大源码级重构场景**（零外部依赖，点击顶部场景栏即可切换）：
   - `O-01/02` 构筑对局双面板（`#deck-panel` + `#opp-panel`）+ 对手手牌弧线标记（`#opp-hand-markers`）+ 贴屏奥秘浮窗（`#secret-cands`）
   - `O-03` 起手留牌舞台（`#mulligan-stage`，支持 3 张 / 4 张切换）
   - `O-06` 竞技场三选一贴牌舞台（`#arena-draft-stage`，含地下竞技场传说礼包第 5 项整组评分与战败重抽参考）+ 独立选秀面板（`#arena-draft-panel`）
   - `O-05` 酒馆战棋面板（`#bg-panel`，含血量双折线、8 人排行榜与悬停上次阵容记忆、随从池置顶）
   - `O-07/09` 卡牌大图双栏生成池筛选器（`#card-pop.has-related`）+ 17 项视觉符号图例（`#card-pop.text-mode`）
   - `O-04` 等待对局态（`.waiting-card`）/ 局内无卡组态 / 对局结算态
3. **桌面主窗口 5 大功能工作区**：
   - 状态与概览 / 卡组与组卡器 / 战绩与复盘 / 竞技场与战棋 / 外观与设置
