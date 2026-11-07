# HearthMate 设计画板与场景清单（SCREENS v2.0，2026-10-15）

> **依据**：[`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md)（v2.0 源码级重构版）与 `crates/hm-ui` 现行源码；v2.0 单文件交互原型没有入库（见 [`prototype/README.md`](./prototype/README.md)）。
> 所有画板均直接对应 [`crates/hm-ui/src/`](../../crates/hm-ui/src/lib.rs) 现行 Rust 组件结构，并同时支持 **风格 C（素雅宣纸 `Serene Alabaster`）** 与 **风格 E（暮云水墨 `Dusk Ink Wash`）**。

---

## 1 局内悬浮层与舞台场景（Overlay Host，`crates/hm-ui/src/overlay/`）

| 编号 | 场景名称 | 对应 Rust 源码模块 | 必含核心组件与状态验收点 |
| :--- | :--- | :--- | :--- |
| **O-01** | 我方牌库面板 (`#deck-panel`) | `overlay/deck/{mod,header,rows,hand}.rs`<br/>`overlay/hud/{hp,discover,effects,play_order,grave}.rs`<br/>`overlay/badges.rs` | 实心职业点 `.klass-dot`、`#deck-hp` 血甲/攻/法强/法力胶囊、`#deck-runes` 死骑三色符文、`#deck-sub` 优先级筹码、5 枚 `.panel-tools` 与 `.tools-pop`；`#turn-line` 回合条；移除冗余「我的手牌」分区（`SHOW_MY_HAND_SECTION = false`）；`DiscoverSection`（`order: -1`）、`DeckKnown`（`牌库已知`）、主牌库 `.row`（含 72% `.shade` 无缝卡画过渡、单张 `.cnt-single` 轻量显示、`.depleted` 耗尽态）、**牛头人 / 奇利亚斯主行悬浮或点击内联展开 `.sideboard-host > .sideboard-drawer` 备牌抽屉**、`EffectsSection`（任务/武器/地标）、`PlayOrderSection`、`GraveSection`（含 `.grave-pool-badges`）；底部 `#deck-counters`（零值计数自动折入 `+N` 溢出折叠） |
| **O-02** | 对手记牌面板 (`#opp-panel`) 与贴屏奥秘 (`#secret-cands`) | `overlay/opp/{mod,header,hand,guess,lists}.rs`<br/>`overlay/hud/{secrets,secret_cands}.rs` | 空心 2px 环 `.klass-dot`、`#opp-hp`（含 `<15` 血量告警 `▼` 与手牌/牌库/奥秘胶囊）、`#opp-sub`（原型名只在把握高时出现，不写“疑似”，ROADMAP §4 D18 第 1 项；+ `⚔ 交手记录`）；`SecretsSection`（`order: -2`，明牌 `.secret-known` + 可点击排除 `.secret-row.excluded` + 触发芯片 `.secret-trigs`）与贴屏浮窗 `#secret-cands`；`HandSection`（`order: -1`，`.row.known` / `.row.unknown` `? 身份未知` + 7 类来源标记）；`PlayedSection`；`GuessSection`（`牌库（推算）`，含费用不足半透明 `.guess-unplayable`）+ `PackageSection`（`传说组 · 本机学习`） |
| **O-03** | 起手留牌舞台 (`#mulligan-stage`) | `overlay/stage/mulligan.rs` | `1.4H × H` 居中舞台、`#mulligan-handle` 拖柄、`#mulligan-options[data-count="3|4"]`（过滤幸运币）；每格 `<section class="mulligan-card-widget [mull-offer-best]">` 含顶部 `.mulligan-card-badge.mull-adv-{keep|swap|mid|none}`（`建议留 / 建议换 / 均可`，按色阶着色；宿主没给色阶时为 `none`；整组没有统计时舞台写「暂无留牌统计 · 原因」）、`.mulligan-card-head`（`样本 X`）及 **留牌率 + 留牌胜率** 双指标行 |
| **O-04** | 等待对局 / 无卡组 / 结算态 | `overlay/deck/mod.rs` | `body[data-phase="waiting"]` 下 `#deck-panel` 渲染 `.waiting-card`（`等待对局` + 3 条 `.coach` 引导 + `打开设置`）；`body[data-phase="nodeck"]` 渲染 `未检测到卡组` + `打开卡组页`；结算态 `overlaySettling` 在 `#turn-line` 展示 `.turn-result.win/.loss`（`胜 ▲ / 负 ▼`）并保留牌库列表 |
| **O-05** | 酒馆战棋面板 (`#bg-panel`) | `overlay/bg/{mod,env,offer,heroes,combat,session,pool}.rs` | `#bg-sub`（`回合 / 酒馆 / 金币`）；`#bg-session` 今日战报；单列自适应 `.bg-env`（异常/饰品/有效部落/差一张三连 `.want`/置顶提醒 `.pinned`）；`.bg-hp-curve` 我方实线 vs 对手虚线 SVG 折线图；8 人 `.bg-hero-row` 排行榜（含 `.next-opp` 下家高亮与悬停展开 `.bg-last-board` 上次已知阵容）；可折叠 `.bg-combat-block` 上次战斗；`#bg-pool-host` 随从池种族筛选与 📌 置顶系统 |
| **O-06** | 竞技场三选一舞台 (`#arena-draft-stage`) 与独立选秀窗 (`#arena-draft-panel`) | `overlay/arena/{stage,list}.rs` | 全屏舞台 `#arena-draft-stage`：3 个 `.arena-draft-card-widget` 含 `推荐 ▲` 胶囊、样本头、**4 项固定指标（`抽到影响 / 对套牌影响 / 选取率 / 6+胜选取率`）**、**第 5 项地下竞技场传说礼包指标 `.arena-draft-package`（`整组 均 / 低 · n/3`）**，及底部 `.arena-draft-note` 与 `.arena-draft-redraft`（`可考虑替换：...`）。独立面板 `#arena-draft-panel`：主卡 + 缩进 `.row.arena-offer-package` `礼包` 子卡 + 底部 `重抽参考` 最低 5 张弱卡列表 |
| **O-07/09** | 双栏卡牌弹层 (`#card-pop`)、弧线手牌 (`#opp-hand-markers`) 与 15 项图例 | `overlay/{zoom,legend}.rs`<br/>`overlay/stage/hand_markers.rs`<br/>`components/card_zoom.rs` | `#card-pop.has-related`：左栏 `.pop-side` 生成池筛选器（GenPool Browser）与关联 Token 网格，右栏 `.pop-main` 卡图 + `.pop-pin-hint` `已固定` + `.pop-meta`；`#card-pop.text-mode`：渲染 17 项图例（5 通道 + 7 标记 + 5 形状）与 `counterTip`；`#opp-hand-markers`：Firestone 扇形弧线表 + 碰撞自动下移 `.lower` |

---

## 2 桌面主窗口工作区（Main Window Host，`crates/hm-ui/src/pages/`）

| 编号 | 页面名称 | 对应源码模块 | 必含核心组件与状态验收点 |
| :--- | :--- | :--- | :--- |
| **F-01** | 状态与概览 (`#tab-status`) | `pages/status_page.rs` | 侧栏 `#health-pill` / `.readiness`；首启五步就绪旅程 `#onboard-card`（含 `精简 / 推荐 / 全部` 三档 `helpLevel` 选择与一键回滚快照）；`.status-hero` 结论条；今日会话指标条 `.metric-strip`；四组 `.st-group`（游戏/数据/集成/系统）与 `.kv-act` 修复动作 |
| **F-02/03** | 卡组、卡组库与组卡器 (`#tab-deck` / `#tab-decklib`) | `pages/{deck,decklib,builder}.rs` | 34px `.hm-cardrow` 列表（含金/钻/异画内环与耗尽删除线）、`#deck-matchup` 职业对阵胜率条、我方/对手卡组码导入；卡组库 `.deck-analysis` 法力曲线展開；双列组卡器 `#builder-section` |
| **F-04** | 战绩与复盘 (`#tab-matches`) | `pages/matches/` | `.filter-bar` 筛选栏、4 格 `.metric-row`、月度胜平负堆叠柱图、段位折线 `.rank-spark`、四宫格 `.stats-grid`（含战棋八名次墙 `.bg-place-wall`）、可展开三列明细与回合时间轴回放控制器 |
| **F-05** | 竞技场页 (`#tab-arena`) | `pages/arena.rs` | 右侧 `.arena-season` 按 **普通竞技场（5 胜制）** 与 **地下竞技场（12 胜制）** 分列统计；职业梯队 `.arena-class-ladder`；左侧置顶进行中轮次卡与本手三选一 44px 双行推荐行 |
| **F-06** | 外观与设置 (`#tab-settings`) | `pages/settings/`<br/>`skin.rs` | 置顶「外观」组：`.skin-presets` 主题画廊（**风格 C 素雅宣纸** / **风格 E 暮云水墨** / **C+E 双态联动** / 恢复上一个）、不透明度/缩放/字号三滑杆、职业色与色盲方案、高级 JSON 折叠器、右侧 `.skin-preview` 实时迷你预览；54 项计数器按五小节折叠矩阵 |
