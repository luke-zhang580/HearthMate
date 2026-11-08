# HearthMate 设计画板与场景清单（SCREENS v2.1，2026-11-07）

> **依据**：[`UI-DESIGN-SPEC.md`](./UI-DESIGN-SPEC.md)（v2.1，并入 v3 原型已落地的规范）与 `crates/hm-ui` 现行源码；v2.0 单文件交互原型没有入库，v3 交互原型见 [`prototype/v3.html`](./prototype/v3.html)，设计说明已移到项目外归档（另见 [`prototype/README.md`](./prototype/README.md)）。
> 所有画板均直接对应 [`crates/hm-ui/src/`](../../crates/hm-ui/src/lib.rs) 现行 Rust 组件结构，并同时支持 **风格 C（素雅宣纸 `Serene Alabaster`）** 与 **风格 E（暮云水墨 `Dusk Ink Wash`）**。

---

## 1 局内悬浮层与舞台场景（Overlay Host，`crates/hm-ui/src/overlay/`）

| 编号 | 场景名称 | 对应 Rust 源码模块 | 必含核心组件与状态验收点 |
| :--- | :--- | :--- | :--- |
| **O-01** | 我方牌库面板 (`#deck-panel`) | `overlay/deck/{mod,header,rows,sections,known,turn,footer}.rs`<br/>`overlay/hud/{hp,discover,effects,play_order,grave}.rs`<br/>`overlay/badges.rs`<br/>`overlay/{tools,tools_pop,sub_chips}.rs` | 实心职业点 `.klass-dot`、`#deck-hp` 血甲/攻/法强/法力胶囊、`#deck-runes` 死骑三色符文、`#deck-sub` 优先级筹码、5 枚 `.panel-tools` 与 `.tools-pop`；`#turn-line` 回合条；「我的手牌」分区已删（H-97，`25380b49`）；`DiscoverSection`（`order: -1`）、牌库已知两段（`牌库顶已知` / `牌库底已知`）、主牌库 `.row`（含 72% `.shade` 无缝卡画过渡、单张 `.cnt-single` 轻量显示、`.depleted` 耗尽态、条件已满足的 `i-ok` 标记）、**牛头人 / 奇利亚斯主行悬浮或点击内联展开 `.sideboard-host > .sideboard-drawer` 备牌抽屉**、`EffectsSection`（任务/武器/地标）、`PlayOrderSection`、`GraveSection`（含 `.grave-pool-badges`）；底部 `#deck-counters`（零值计数自动折入 `+N` 溢出折叠；锁定且没按 Alt 时先藏零值、再限两行）；`.panel-footer` 两行（`牌库 N · 手牌 M` + `思考`，第二行 `今日`；整枚换行不截断）；回合读数超过 15 分钟、对局钟超过 3 小时不显示 |
| **O-02** | 对手记牌面板 (`#opp-panel`) 与贴屏奥秘 (`#secret-cands`) | `overlay/opp/{mod,header,hand,guess,lists}.rs`<br/>`overlay/hud/{secrets,secret_cands}.rs` | 空心 2px 环 `.klass-dot`、`#opp-hp`（含 `<15` 血量告警 `▼` 与手牌/牌库/奥秘胶囊）、`#opp-sub`（原型名只在把握高时出现，不写“疑似”，ROADMAP §4 D18 第 1 项；+ `⚔ 交手记录`）；`SecretsSection`（`order: -2`，明牌 `.secret-known` + 可点击排除 `.secret-row.excluded` + 触发芯片 `.secret-trigs`）与贴屏浮窗 `#secret-cands`；`HandSection`（`order: -1`，`.row.known` / 带池的 `.row.unknown`（牌背，不写文字）+ 7 类来源标记；其余身份未知的牌合成压缩行 `.row.unknown.opp-pack`：牌背 +「×N」+ 逐张胶囊；改费时宝石后与胶囊里有「−n / +n」`.cost-delta`）；`PlayedSection`；`GuessSection`（`牌库（推算）`）+ `PackageSection`（`传说组 · 本机学习`）；出厂 / 复位宽「自动」，16:9 及更宽时左侧面板缺省宽 262 |
| **O-03** | 起手留牌舞台 (`#mulligan-stage`) | `overlay/stage/mulligan.rs` | `1.4H × H` 居中舞台、`#mulligan-handle` 拖柄、`#mulligan-options[data-count="3|4"]`（过滤幸运币）；每格 `<section class="mulligan-card-widget [mull-offer-best]">` 含顶部 `.mulligan-card-badge.mull-adv-{keep|swap|mid|none}`（`建议留 / 建议换 / 均可`，按色阶着色；宿主没给色阶时为 `none`；整组没有统计时舞台写「暂无留牌统计 · 原因」，战绩页有同牌表的本机留牌统计时末尾再接「战绩页有本机留牌统计」）、`.mulligan-card-head`（`样本 X`）及 **留牌率 + 留牌胜率** 双指标行 |
| **O-04** | 等待对局 / 无卡组 / 结算态 | `overlay/deck/{mod,waiting}.rs` | `body[data-phase="waiting"]` 下 `#deck-panel` 渲染 `.waiting-card`（`等待对局` + `.coach` 里 3 条引导 + `打开设置`）；`body[data-phase="nodeck"]` 渲染 `未检测到卡组` + 一行引导 + `卡组` 按钮（跳主窗卡组页）；引导行累计展示过 3 次就不再出（计数 `overlayHintsSeen`）；结算态 `overlaySettling` 在 `#turn-line` 展示 `.turn-result.win/.loss`（`胜 ▲ / 负 ▼`）并保留牌库列表 |
| **O-05** | 酒馆战棋面板 (`#bg-panel`) | `overlay/bg/{mod,env,offer,heroes,combat,session,pool,pins}.rs` | `#bg-sub`（`回合 / 酒馆 / 金币`）；`#bg-session` 今日战报；单列自适应 `.bg-env`（异常/饰品/有效部落/差一张三连 `.want`/置顶提醒 `.pinned`）；`.bg-hp-curve` 我方实线 vs 对手虚线 SVG 折线图；8 人 `.bg-hero-row` 排行榜（含 `.next-opp` 下家高亮与悬停展开 `.bg-last-board` 上次已知阵容）；可折叠 `.bg-combat-block` 上次战斗；`#bg-pool-host` 随从池种族筛选与 📌 置顶系统 |
| **O-06** | 竞技场三选一舞台 (`#arena-draft-stage`) 与独立选秀窗 (`#arena-draft-panel`) | `overlay/arena/{stage,list}.rs` | 全屏舞台 `#arena-draft-stage`：3 个 `.arena-draft-card-widget` 含 `推荐 ▲` 胶囊、样本头、**至多 4 项指标（`抽到影响 / 对套牌影响 / 选取率 / 6+胜选取率`，没有值的格不出）**、**第 5 项地下竞技场传说礼包指标 `.arena-draft-package`（标签 `整组 均 / 低`，值如 `58.6 / 56.2`，只有部分组员有数据时补 ` · 2/3`）**，及底部 `.arena-draft-note` 与 `.arena-draft-redraft`（`重抽参考 · 可考虑替换：...`）；拖柄双击复位（与独立选秀面板共用 `overlayPosArena`，一起回缺省）。独立面板 `#arena-draft-panel`：主卡 + 缩进 `.row.arena-offer-package` `礼包内` 子卡 + 底部 `重抽参考`（整副牌按云端入组胜率从低到高排列，分数最低的至多 5 张标 `可考虑替换`，样本不够的不标） |
| **O-07/09** | 双栏卡牌弹层 (`#card-pop`)、弧线手牌 (`#opp-hand-markers`) 与 16 项图例 | `overlay/{zoom,legend}.rs`<br/>`overlay/stage/hand_markers.rs`<br/>`components/card_zoom.rs` | `#card-pop.has-related`：左栏 `.pop-side` 生成池筛选器（GenPool Browser）与关联 Token 网格，右栏 `.pop-main` 卡图 + `.pop-pin-hint` `已固定` + `.pop-meta`；`#card-pop.text-mode`：渲染 16 项图例（5 通道 + 8 标记 + 3 形状）与 `counterTip`；`#opp-hand-markers`：Firestone 扇形弧线表 + 碰撞自动下移 `.lower`，≥7 张或开着主播模式时收成紧凑态 |

---

## 2 桌面主窗口工作区（Main Window Host，`crates/hm-ui/src/pages/`）

| 编号 | 页面名称 | 对应源码模块 | 必含核心组件与状态验收点 |
| :--- | :--- | :--- | :--- |
| **F-01** | 首页 (`#tab-status`，导航「首页」) | `pages/status_page.rs`<br/>`pages/status_page/home.rs`<br/>`pages/status_page/sidebar.rs`<br/>`pages/onboarding.rs` | 侧栏 `#health-pill`（只在异常时出现；首启未完成时让位给 `.readiness`）与底部悬浮层小卡；首启五步就绪旅程 `#onboard-card`（含 `精简 / 推荐 / 全部` 三档 `helpLevel` 选择与一键回滚快照）；页头日期 +「预览悬浮层」；`.status-hero` 结论条（只在警告 / 出错时出现，只放修复动作）；当前卡组 + 今日战绩、上一局 + 快捷操作、今日会话回顾；「系统状态」四组 `.st-group`（游戏/数据/集成/系统，正常时收起、异常时展开）与 `.kv-act` 修复动作 |
| **F-02/03** | 卡组、卡组库与组卡器 (`#tab-deck` / `#tab-decklib`) | `pages/{deck,decklib,builder}.rs` | 34px `.hm-cardrow` 列表（含金/钻/异画内环与耗尽删除线）、`#deck-matchup` 职业对阵胜率条、我方 / 对手卡组码导入抽屉 `details.import-drawer`（标题即开关，有未提交文字时进页展开）；卡组库 `#decklib-nav` 三个真分页签（我的卡组 / 组卡器 / 环境卡组，一次一个）、行内胜率条 `.wr-bar` 与迷你费用曲线 `.mini-curve`、`.deck-analysis` 法力曲线展开；双列组卡器 `#builder-section` |
| **F-04** | 战绩与复盘 (`#tab-matches`) | `pages/matches/` | 页头 `#matches-views` 三个视图（对局 / 统计 / 战棋，一次一个）、共用的 `.filter-bar` 筛选栏（不吸顶）；对局：4 格 `.metric-row` + 明细表（表头吸顶，一次 50 行）、可展开三列明细与回合时间轴回放控制器；统计：月度胜平负堆叠柱图、段位折线 `.rank-spark`、四宫格 `.stats-grid`、原型对阵、留牌、归档；战棋：八名次墙 `.bg-place-wall` 等战棋统计 |
| **F-05** | 竞技场页 (`#tab-arena`) | `pages/arena.rs` | 右侧 `.arena-season` 按 **普通竞技场（5 胜制）** 与 **地下竞技场（12 胜制）** 分列统计；职业梯队 `.arena-class-ladder`；左侧置顶进行中轮次卡与本手三选一 44px 双行推荐行 |
| **F-06** | 外观与设置 (`#tab-settings`) | `pages/settings/`<br/>`skin.rs` | 置顶「外观」组：「推荐主题」`.skin-featured-block`（**C+E 双态联动** 横跨两列 / **风格 C 素雅宣纸** / **风格 E 暮云水墨**，标题行右侧「恢复上一个」文字按钮），其余预设折叠在 `details.skin-more-presets`；不透明度/缩放/字号三滑杆、职业色与色盲方案、高级 JSON 折叠器、右侧 `.skin-preview` 实时迷你预览；分组导航「已改 n」；每行说明只占一行，悬停 / 聚焦 / 搜索命中时展开；计数器按五小节折叠矩阵（每个特殊计数器一行，我方 / 对手各一个三态下拉） |
