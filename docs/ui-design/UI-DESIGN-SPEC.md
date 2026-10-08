# HearthMate 前端 UI 升级 · 最终设计规范（FINAL-SPEC v1.1，2026-09-12；v1.0 经 CRITIC.md 修订，见附录 A）

> 本文是四个设计方向（A 静默玻璃 31.5 / B 克制的酒馆 27.5 / D 有导向的编辑式 26 / C 战术 HUD 25.5）经四位评审（局内可读性 / 美学 / 可落地性 / 引导与皮肤）打分后，由设计总监以 A 为骨架综合而成的**唯一交付规范**：既是给用户的设计文档，也是画设计稿与写 CSS / TS 的唯一依据。冲突裁决顺序：**局内可读性 > 可落地性 > 引导完备 > 美学**。
>
> 事实基线（本次已在源码复核）：主窗 token 在 `src/renderer/styles/main.css:1-24`（`--bg / --surface / --accent / --green / --red / --orange / --radius 12 / --radius-sm 8 …`）；悬浮层 token 在 `src/renderer/styles/overlay.css:6-45`（`--hm-accent / --hm-green … --hm-glass: rgba(15,16,22,max(var(--panel-alpha,.86),.4))`，职业色 `.panel[data-klass]` 11 条 WoW 色）；`overlay.css` 含 38 处 px 字号、17 处 text-shadow；renderer 有 **94 处** `.title =` 写入；`OVERLAY_SETTING_KEY_PREFIXES = ['overlayPos','overlaySize']`（settingsSchema.ts:304）；`SettingKind` 只有 lang / bool / num / str / posPx / posRatio / size / bounds / counterModes / version；`overlayOpacity` 范围 0.4–1、`overlayScale` 0.7–1.6、`overlayFontScale` 0.85–1.3；BrowserWindow `backgroundColor: '#131120'`（mainWindows.ts:380/596）；CSP `img-src` 已含 `data:` 不含 `file:`；测试锁 `renderShellFixes.test.ts` 锁定 `#builder-results .card-row` 六条字面声明、`.matches-filters input[type='search']` 三条、`body.solo-panel .panel` 三条、`html, body { color-scheme: dark }`、`.bg-place-wall{height:60px}`、`.panel-title{min-width:0}`、`.hand-chip.derived/.forged/.buffed` 无 box-shadow、`.arena-draft-stage` 无 transform / pointer-events:none；`overlayShouldShow` 在 `!inGame && !sceneGameplay && !arenaDrafting` 时返回 false（overlayPolicy.ts:46-58）；locale 932 键，`counterTip` 54 条。
>
> **2026-09-23 核对（C3-18）**：上面的「事实基线」是 2026-09-12 Electron 时代的快照（`mainWindows.ts` / `settingsSchema.ts` 等已随主进程归档）。正文里有一批类名、id 与令牌在源码中已被移除、改名或从未按此名落地——正文**不就地改名**，逐条对照见文末「附录 B」，冲突时以源码与附录 B 为准。
>
> 示例数据全部取自 `canvas/MOCK-DATA.md`（冰法 · 标准 vs 猎人 Rexxar#3124，回合 6，火球术 10.5%，战绩 56.3% 131/233，战棋 回合 9 伊利丹领先，竞技场 已选 12/30）。

---

## 0 决策摘要

### 0.1 采纳表（来源标注：A/B/C/D = 方向；局内 / 美学 / 落地 / 引导 = 评审）

| # | 决策 | 来源 | 一句理由 |
|---|---|---|---|
| 1 | 骨架用 A：一套 `--hm-*` token、两个宿主共用 `tokens.css`；面积色一律 `rgba(var(--hm-surface-rgb)/α)` | A + 美学 + 落地 | 「不透明度」与「换肤」变成同一机制，主窗与悬浮层天然同家族 |
| 2 | **不改旧名、只改值、补新 token**：`--surface / --accent / --radius-sm …` 保留并由 `--hm-*` 派生 ——「永久保留」口径已于 2026-09-19 按用户裁决收窄为「**只保留仍被 `var()` 引用的**」，零引用的别名一律清除（被删名单见 §2.1「文件与加载」） | B / C / D + 落地 | `renderShellFixes.test.ts` 锁定 `var(--surface)`、`var(--radius-sm)`、`var(--accent)`、`var(--surface-hover)` 字面声明；A 的全量改名会撞锁并引入 `--radius-sm→--hm-radius-md` 错位 |
| 3 | `--hm-glass: rgba(var(--hm-surface-rgb)/max(var(--panel-alpha,.86),.4))`，下限保持**字面 .4** | C + 落地 | §5.2 硬约束由 CSS 自证，不交给可注入变量 |
| 4 | 行底 `rgba(var(--hm-row-rgb)/calc(.55 + .45*var(--panel-alpha,.86)))` | D + 局内 | 行透明度随面板联动，终结「拉到 0.4 只有缝隙透出」 |
| 5 | 状态色用 B 的降饱和值：ok `#6fb07a` / warn `#d9a441` / err `#d05a4e` / sample `#9a8fb0`；强调色单一蓝 `#3b8de0`（比 `#0a84ff` 降饱和、比 A `#2f8cff` 略沉） | B + 美学 | 去 Apple 系统色的「通用 Electron 工具感」；蓝与 warn 色相差 171°，不撞 |
| 6 | 计数器 `--tone` 默认 neutral，仅值有语义时上色 | C + 局内 + 美学 | 部落橙线会被扫成警告、卡牌紫线会被扫成样本不足 |
| 7 | 数据语义形状恒定 ▲ ▼ ● ? ○ + 三套色盲方案 | C + 局内 + 美学 | 0.4 alpha 与红绿色盲下唯一可靠的第二通道 |
| 8 | 职业色保留 56px 渐变色带 + 2px 顶线 + PRIEST/ROGUE 36%/32% 补救 + 职业点 1px 黑描边 | A + 美学 + 局内 | 简报 §3 点名的辨识资产；否决 C 的 `--klass-soft: transparent` |
| 9 | 面板身份：我方实心圆 / 对手空心圆（形状通道），不做左缘竖线 | B（形状）+ 美学（否决竖线） | 0.2 秒判断「这是谁的面板」，且不违反「无左侧色条」 |
| 10 | 区块层级取 A：告警合并 1 行 → 阶段区块互斥 ≤1 → 主列表 → C 级折叠；四场景默认展开集取 C 原文，改为「只增不减」 | A + C + 局内 | 主列表最迟第 3 块可见；避免每回合列表跳动 |
| 11 | 行规范 A/C 融合：`gem 24 | name .92em/500 | marks ≤2 单色 | cnt 完整「×2」.885em/600 | pct .885em/700 白`；行内焦点 ≤3；徽章占 pct 槽 | A + C + D + 局内 | 概率是扫视核心，必须是 700 白（0.4 alpha 叠木质棋盘时 text-2 只剩 3.5:1） |
| 12 | 语义编码 5 通道按位置分通道（C）：① 左缘 2px 线 = 关系 ② 宝石内环 = 品质 ③ 宝石底 = 费用变化 ④ 整行淡化 = 不可用 ⑤ 1px 外框 = 焦点；来源标记进 marks | C + A | 每个通道固定位置、值域 ≤3，色相相同也不会互相误读 |
| 13 | 战棋结果：6px 三色比例条 + 三大数 1.55em/700，常显 | C + 局内 | 战斗前最需要的一眼，否决 D 的「进更多栏」 |
| 14 | 三选一：卡名 + 样本量写进格子、低样本 chip「样本少」、舞台统计条固定深底 `rgba(12,12,16,.82)` | A + B | 舞台叠在卡图上，不随皮肤 |
| 15 | tooltip：A 的验收规则（可见面上先有最短表达）+ 悬浮层用 B 的 `#card-pop` 文字模式承接非卡牌锚点 + 主窗一个 `#hm-tip`（三模板）；锁定态用 D 的「自动按 more 档渲染」+ 主窗静态图例；title 迁移按实测 94 处、增量（同时写 `data-tip`，title 留给 solo 与测试） | A + B + D + 落地 | 不新增 pointer-events / z-index 层；不被 `.panel` 的 `contain:paint` 裁切 |
| 16 | 工具条收成 4 枚 20px ghost、默认 opacity .35 | D + 美学 | 280px 面板上 8 枚过密 |
| 17 | 悬浮层写键放行：`OVERLAY_INPANEL_KEYS = ['overlayOpacity','overlayFontScale','clickThroughLocked']` 显式枚举（`overlayScale` 以特性开关可议），保留退化路径 IPC `focusMain('settings', anchorId)` | C + 落地 | 最小安全面；否决 A 的 12 键与 D 的前缀式 |
| 18 | 等待态只做渲染层 `body[data-phase="waiting"]` + `.waiting-card`，仅预览与 solo 可见；砍掉 B 的 ready-chip 与 8s 结算延时 | A + 落地 | 非预览时窗口本就被 `overlayShouldShow` 隐藏，改主进程显隐策略会触 `overlayPolicy.test` |
| 19 | 血量 <15 变 err；留 / 换 / 中三态带字；0.7 缩放下 `font-size: max(<em>, calc(9px / var(--overlay-scale,1)))` 兜底 | C + B + 局内 | 四案在 0.7 下 pct/cnt/标签均 7.0–8.05px，低于 9px |
| 20 | 主窗：A 的逐页 IA + D 的五步就绪旅程（`prevSettingsSnapshot` 可回滚、「恢复上次设置」固定在设置「系统」组）+ D 四通道反馈 + C 六态 + N14 分派表 + 指标卡 32/700 数字对 11/400 标签 | A + D + C + 引导 + 美学 | 引导最完整、状态最系统、指标最「高级」 |
| 21 | 状态页四组 + `.st-group:not(:has(.kv:not(.hidden)))` 自动隐藏 + 每行 `.kv-act` 修复动作 | A + D + 引导 | 零 TS 成本分组；降级引导落到每一行 |
| 22 | 设置页新增「外观」组置顶；`#set-opacity / #set-scale / #set-font-scale` **DOM 移入**外观组（不复制 data-setting）；`#set-extra-windows` 留在悬浮层组；外观组内 168×104 主题卡片画廊 | A + B/C（移入）+ D（画廊）+ 引导 + 落地 | 简报要求简单层含不透明度 / 缩放；重复 data-setting 会让 `flashSettingFailed` 只命中第一个 |
| 23 | 皮肤：A 的 schema + `validateSkin` 规则集 + B 的颜色值白名单 + C 的 `semanticScheme` 枚举（v1 语义层只接受 scheme 不接受 hex）+ D 的同色相 L±20 兜底 + warn；设置键扁平 + 新 `SettingKind` color / enum / path / json | A + B + C + D + 落地 + 引导 | 校验器复杂度最低、防注入、`assertDataSettingsKnown` 不抛错 |
| 24 | 底图：主进程复制到 `userData/skins/current/bg.<ext>` 再 `file://` + `onerror` 回退；同时铺主窗 `body::before` 与悬浮层 `.panel::before`；CSP 只在 `img-src` 加 `file:` | A + 落地 + 引导 | 皮肤同时作用于主窗与悬浮层（简报 §7）；`style-src` 无需改 |
| 25 | 预设 9 个内置 + 用户槽：石板（默认）/ 炭墨 / 炭金 / 深海 / 象牙（浅）/ 高对比 / 色盲安全 / 主播干净 / 底图示例 | A + D + MOCK-DATA | 名称与示例数据一致；含色盲与主播场景 |
| 26 | 浅色皮肤局内规则：alphaFloor .55（JS 钳制 `--panel-alpha`，CSS 仍字面 .4）、gem 数字白 + 4 向 1px 深描边、舞台固定深底、`--hm-tile-text-bg rgba(0,0,0,.55)` 底衬 | B + A + 引导 | 浅底上白字黑影不成立 |
| 27 | 落地：A 的三档 + M1–M5 + 回退开关 + 测试锁处理；title 迁移按 94 处重估、68 枚图标与 ~220 条新文案计入里程碑 | A + 落地 | 唯一可执行的工单式路径 |

### 0.2 否决表

| # | 被否决项 | 来源 | 否决理由 | 合规替代（见对应章节） |
|---|---|---|---|---|
| 1 | `--*` → `--hm-*` 全量改名 + 别名过渡 | A | 撞 `.card-row` 字面锁；`--radius-sm→--hm-radius-md` 错位 | §2.1：在用的旧名保留、值由 `--hm-*` 派生；零引用的别名清除（2026-09-19 裁决） |
| 2 | `--hm-glass-min` / `--hm-alpha-floor` 变量化下限 | A / B | §5.2 下限失去 CSS 自证 | §2.1：字面 .4；浅色 .55 由 JS 钳 `--panel-alpha` |
| 3 | 悬浮层白名单 12 键（含 show*） / 前缀式 5 键 | A / D | 安全面过大 | §6.1：3 键显式枚举 + IPC 退化 |
| 4 | 计数器 tone 五色顶线 | A | 状态色被当品类色 | §6.6：默认 neutral |
| 5 | 8 枚工具条 | A | 280px 过密 | §6.1：4 枚 |
| 6 | `.pop-pin-hint` 「已固定 · Ctrl 或点击取消」11 字胶囊 | A / B / D | §9 徽章 ≤4 字 | §6.10：胶囊「已固定」+ i-pin，说明句进 `.pop-meta` |
| 7 | `.klass-tile` 内职业首字 | A | 像头像占位符，显廉价 | §3.1：纯色 tile + 12px 职业图标（无图标则纯色） |
| 8 | 行底 2px `.row-bar`（宽 = pct） | C | 每行一条彩条最吵；实为 TS 档并进指纹路径 | §11 开放项：v2 特性开关 `overlay.rowBar` |
| 9 | 左缘 2px 关系线用 good / sample 上色（绿色四重含义） | C | 同一行绿色四义 | §6.5：左缘线只用 accent；生成 / 获得走 marks |
| 10 | `warn = sample` 别名、`info = accent` 六态压四色 | C | 回合预算警告段变「样本不足」色 | §4.1：六态六色（info 与 accent 同值但独立 token） |
| 11 | `--klass-soft` 默认 transparent、职业色只 2px/6px | C | 删掉简报点名资产 | §3.1：色带保留 |
| 12 | 底部 28px hover 说明条 `.panel-explain` | C | hover 改变面板高度，与 `fitBodiesZoom` 固定高冲突 | §6.10：`#card-pop` 文字模式 |
| 13 | 按回合自动折叠 / 展开（抽牌概率我方开、对方折） | C | 主列表每回合跳 1–2 行 | §6.4：只增不减 |
| 14 | `.ready-chip` 6s / 结算态 8s | B | 需改主进程显隐策略，触 `overlayPolicy.test` | §6.13：预览 + solo 的 `.waiting-card` |
| 15 | 面板左缘 3px 双方竖线 + linked 左 2px 黄铜线 + `--info = --side-opp` | B | 左色条套路；信息色撞对手色 | §6.2：实 / 空圆 + 文字 |
| 16 | 黄铜 `#c9a25a` / 琥珀 `#d9a441` 作默认强调 | B / D | 与 warn 同色区 | §2.1：默认蓝；炭金预设用琥珀强调时 warn 自动改橙 `#e08a3c` |
| 17 | `.cnt` 的「≤N」用 warn 字 | B | 不确定上界被读成警告 | §6.3：「≤N」用 text-2 + unknown「?」 |
| 18 | 行底固定 `.92` / `.05` | B / C | 不随 alpha 联动 / 0.4 时行底消失 | §2.1：D 联动公式 |
| 19 | 嵌套设置对象 `skin:{}` / `onboarding:{}` + `data-setting=skin.*` | D | `assertDataSettingsKnown` 扁平校验会在启动期抛错 | §7.5：扁平键 |
| 20 | `.hm-tip` 渲染在 `.panel` 内 | D | `contain:paint + overflow:hidden` 裁切 | §6.10 |
| 21 | 弧形 chip hover 放大 1.15 | D | 覆写被锁定的 `transform: translateX(-50%) scale(var(--arc-scale,1))` | §6.9：hover 只加 1px accent 外环 |
| 22 | `.panel-quick` 三根原生 range 滑杆 | D | 全屏窗 `focusable:false` 不能放输入框 | §6.1：点击循环分段档 |
| 23 | lean 档把手牌 / 奥秘 / 概率 / 战棋结果收进 hover「更多栏」 | D | 扫视换成 hover；战棋结果藏起 | §6.4：折叠只作用于 C 级辅助区块 |
| 24 | 发现助手「5 秒后进更多栏」 | D | 发现选择常超 5 秒 | §6.4：发现期间常显 |
| 25 | 每卡 `.blurb` + `.page-blurb` + 卡片阴影 + toast 左 3px 色条 | D | 导览页 AI 味；左色条套路 | §5 / §8：只留页级 `.note` 且可关；卡片无阴影；toast 只换图标色 |
| 26 | 战棋 IO textarea「展开时」在全屏层渲染 | D | 违反 focusable:false | §6.11：仅 solo 渲染 |
| 27 | 品质图标作为 name 的 `::before` 前置 | D | 名字起点右移 12px 打断纵向对齐 | §6.3：图标在名字右侧 marks 槽 |
| 28 | `Sumana / Georgia` 字体 | 现状 | CSP 下不存在，回退意外 | §2.2：系统栈 700 |
| 29 | 「×2」写作「2」+ 0.7em 小 × | A | 0.7 缩放下只剩裸数字 | §6.3：完整「×2」 |
| 30 | `waiting` 触发条件含 `firstRunHints` | A | 非预览时窗口不可见，死分支 | §6.13：`overlayPreview || solo` |
| 31 | `CSP style-src` 加 `file:` | B | `setProperty` 走 inline，无需 | §7.5 |
| 32 | 自动取色（nativeImage）与「强调色跟随图片」 | B | 整套新主进程功能，未计费 | §11 开放项 |
| 33 | 美学评审「明确拒绝左缘 2px 关系线」 | 美学 | 裁决顺序 局内 > 美学：关系线是 0.4 alpha 下唯一不占行内焦点的关联通道 | 0.1 #12 / §6.5 通道 ①：左缘线保留，**只用 accent 单色**（已确认奥秘 ok 线为唯一例外） |

---

## 1 设计原则（5 条，可裁决）

1. **先过 27px 行，再谈其他。** 任何视觉决定先在 280×27px 的卡牌行上验证「0.5 秒能否读懂」，通过的编码原样搬到主窗，不反向（C）。一行最多 3 个焦点：费用宝石、卡名、右侧数值（D）；marks 是低权重单色图标，不算焦点；徽章占 pct 槽，永不并列。裁决：新增行内元素若让焦点超过 3，删掉或进 tooltip。
2. **一色制 + 六态 + 五形。** 全产品只有一个强调色 `--hm-accent`（可交互 / 当前 / 关联）；六个状态（ok / warn / err / info / sample / unknown）各有固定的图标 + 色 + 文案模式；数据语义永远带形状 ▲ ▼ ● ? ○（C）。状态色只表示状态，不表示品类；职业色是唯一允许大面积出现的「游戏色」，只出现在色带、职业点、职业 tile 三处（A）。裁决：想加第二种强调色的需求，先降级为字重或图标。
3. **不改名、不改结构、皮肤可变。** token 旧名永久保留；改视觉 = 改 CSS + 在既有节点内加包裹层 / 兄弟节点；所有 id、`data-setting`、`data-i18n`、`.row` / `.hand-chip.*` 语义类、穿透白名单、测试锁定的字面声明原样保留（A + B）。带 `data-i18n` 的节点内不放子元素，图标永远是兄弟 `<svg>`；**凡要加图标的 `<button>`（现状 `data-i18n` 直接挂在 `<button>` 上的 `#btn-*`、`#fatal-banner-dismiss`、`#clipboard-*`），`data-i18n` 从 `<button>` 移到内层 `<span>`，id / class 不动**（§2.4「按钮结构」）。裁决：任何需要改 id 或删功能的方案退回。
4. **可见面先有最短表达，tooltip 只是「更多」。** 不可 hover 的信息（锁定穿透、舞台、0.5 秒扫视）必须先在可见面上有图标 / 数字 / ≤4 字徽章；tooltip、弹层、图例只承接「更多」（A）。这是全部 94 处 title 迁移的验收标准。裁决：只存在于 tooltip 的信息视为缺失。
5. **克制的禁止清单（评审可一票否决）。** 木纹 / 皮革 / 羊皮纸 / 石纹贴图；金色花纹、角饰、双线框；文字或金属渐变；衬线 / 展示字体；饱和度 >60% 的大面积色块；emoji 或 Unicode 字符当图标；卡片左侧色条；面积 >120px 的线性渐变（24px 宝石、56px 职业色带、tile shade、**滑杆已填段的硬边双色 gradient** 例外）；任何 blur>0 且非黑色的发光（**唯一例外：`#card-pop .pop-art` 的品质 `drop-shadow` 光晕**，§3.3）；同一页第二种强调色；hover 放大 >1.02；弹性曲线；连续发光（B + A）。

## 2 视觉系统

### 2.1 token 全表

**文件与加载**：新建 `src/renderer/styles/tokens.css`，`index.html` 与 `overlay.html` 都在各自 css 之前引入。文件分三段：A 段 `--hm-*` 原语（深色默认值）；B 段 `html[data-base="light"]` 浅色覆盖（只覆盖本表标「浅」列有值的 token）；C 段旧名派生（`--surface: var(--hm-surface-1)` 等）。`main.css` 与 `overlay.css` 的 `:root` 块删除本地值，改为引用 tokens.css（仍在用的同名声明保留以便测试 grep，值改为 `var(--hm-*)`）。

**旧名别名清除（2026-09-19 用户裁决，取代落地评审的「旧名是一等公民，永久保留，不排期删除」）**：全仓逐名 grep `var(--名)` 之后，零引用的自定义属性一律删声明；新代码只用 A–C 段令牌名，不得再往回加别名。C 段留下的 12 个（`--bg-2 / --surface / --surface-hover / --border / --text / --text-dim / --text-faint / --muted / --accent / --green / --radius / --radius-sm`）都仍有引用，随引用一起走——最后一处引用改完就删（2026-09-22：`--red` 的最后一处引用 `td.loss` 改走 `--hm-err-text`，已删）。**2026-09-23（D1-15）**：main.css 里这 12 个加 `--border-strong` 的最后 101 处引用全部改成 `--hm-*`，C 段与 main.css `:root` 别名块整体删除；`renderShellFixes.test.ts` 的 `.card-row` 字面锁同步改为 `--hm-*` 名。tokens.test 锁「渲染层零残留」。

被删 30 个（实测口径，`src/renderer/styles/*.css` 五份全扫）：

| 组 | 名单 |
|---|---|
| 主窗旧名（tokens.css C 段 + main.css `:root`） | `--bg`、`--bg-sidebar`、`--bg-input`、`--surface-solid`、`--surface-active`、`--font`、`--accent-hover`、`--orange`、`--danger`、`--shadow`、`--ease` |
| 悬浮层旧名（tokens.css C 段 + overlay.css `:root`） | `--hm-label`、`--hm-secondary`、`--hm-tertiary`、`--hm-hairline`、`--hm-divider`、`--hm-fill`、`--hm-fill-hover`、`--hm-green`、`--hm-orange`、`--hm-yellow`、`--hm-red`、`--hm-purple`、`--hm-teal`、`--hm-pink`、`--hm-radius`、`--hm-shadow`、`--hm-inset`、`--hm-ease` |
| 组件局部（非旧名） | `--tone`（色点已废，值色走 `--tone-text`） |
| 间距阶 | `--hm-sp-1` … `--hm-sp-7`（产品 CSS 从未 `var()` 引用，唯一引用方是 C01 画板的间距阶示意条；本轮把示意条改成字面宽度，`src/renderer/styles/tokens.css` 与本目录的参考副本一并删除） |

`--surface-active`、`--hm-fill`、`--hm-fill-hover`、`--hm-pink` 只在宿主 `:root` 的镜像里有声明，tokens.css C 段本来就没有；`--tone` 不是旧名，是 `.counter-badge` 的局部默认值。清除后 `src/renderer/styles/` 的 149 个自定义属性**零个**没有 `var()` 引用。

下面 §2.1.1–2.1.4 各表的「旧名映射」列自此只作历史出处，列出的名字不再等于「现在声明着」——以本节名单为准。

**面积色两条铁律**：① 凡「必须随 `--panel-alpha` 变透明」或「必须带皮肤基底色相」的面（面板底、行底、chip、弹层、舞台、solo 底、遮罩以外）一律写 `rgba(var(--hm-surface-rgb) / α)` 或 `rgba(var(--hm-row-rgb) / …)`；② 薄叠加层（hover / active / 卡片浮起 / 骨架 / 滚动条 / 网格 / 空轨道）用白或黑 alpha（`rgba(255,255,255,.045)` 等），它们不承载基底色相；**但必须经令牌写**（深色白 alpha、浅色黑 alpha 各一份），组件里直接写白 alpha 在浅色主题下会整片消失（2026-09-22 UI-09 补 `--hm-scroll-thumb / --hm-skel / --hm-grid / --hm-track`）——这解决了 A 内部「`--hm-surface-1` 与 surface-rgb 原则矛盾」（落地评审弱项）。

#### 2.1.1 基底与表面

| token | 深色值 | 浅色值 | 用途 | 旧名映射（值由此派生） |
|---|---|---|---|---|
| `--hm-base` | `#151517` | `#f2f2f5` | 主窗内容区底、solo 窗底 | `--bg` |
| `--hm-base-sidebar` | `#111113` | `#e9e9ee` | 侧栏底 | `--bg-sidebar` |
| `--hm-base-elevated` | `#1c1c1f` | `#ffffff` | sticky 页头、modal、select option、菜单 | `--surface-solid`（原 `#2c2c2e`）、`--bg-2`（原未定义） |
| `--hm-surface-rgb` | `21 21 23`（主窗）/ `15 16 22`（overlay.css 覆盖）| `246 246 249` / 悬浮层 `244 244 248` | 一切面积色的 RGB 源 | 新 |
| `--hm-row-rgb` | `35 36 43` | `232 232 238` | 悬浮层行底 RGB 源（替换 `#23242b`） | 新 |
| `--hm-shade-rgb` | `= --hm-surface-rgb` | 同 | 卡图 tile 左→右 shade | 新 |
| `--hm-surface-1` | `rgba(255,255,255,.045)` | `rgba(0,0,0,.035)` | 主窗卡片、工具条底（薄叠加） | `--surface`（原 .05） |
| `--hm-surface-hover` | `rgba(255,255,255,.08)` | `rgba(0,0,0,.06)` | hover 底 | `--surface-hover` |
| `--hm-surface-active` | `rgba(255,255,255,.12)` | `rgba(0,0,0,.09)` | active / 选中导航 | 新 |
| `--hm-surface-3` | `rgba(0,0,0,.28)` | `rgba(0,0,0,.05)` | 输入框凹底、分段控件轨道 | `--bg-input`（原未定义） |
| `--hm-glass` | `rgba(var(--hm-surface-rgb) / max(var(--panel-alpha,.86), .4))` | 同式（浅色 alpha 由 JS 钳 ≥.55） | 悬浮层 `.panel` 底 | `--hm-glass`（同名，值改） |
| `--hm-glass-top` | `rgba(255,255,255,.05)` | `rgba(255,255,255,.6)` | 面板顶部 1px 高光 | 同名 |
| `--hm-glass-blur` | `14px` | 同 | backdrop-filter | 新 |
| `--hm-glass-saturate` | `1.25` | `1` | backdrop saturate | 新 |
| `--hm-row-bg` | `rgba(var(--hm-row-rgb) / calc(.55 + .45 * var(--panel-alpha,.86)))` | 同式 | `.row` / `.pop-rel-row` / `.bg-hero-row` 底（D 联动公式） | 新 |
| `--hm-row-bg-hover` | `rgba(var(--hm-row-rgb) / calc(.7 + .3 * var(--panel-alpha,.86)))` | 同式 | 行 hover | 新 |
| `--hm-chip-bg` | `rgba(var(--hm-surface-rgb) / .8)` | 同 | 手牌 chip、计数徽章、cnt 胶囊、hud 胶囊 | 新 |
| `--hm-pop-bg` | `rgba(var(--hm-surface-rgb) / .96)` | 同 | `#card-pop`、`#hm-tip`、`.tools-pop`（不吃 `--panel-alpha`） | 新 |
| `--hm-stage-bg` | `rgba(12,12,16,.82)` | **同（不随浅色变）** | 三选一舞台统计格底（B：叠在卡图上固定深底） | 新（替换 `rgba(8,10,16)`） |
| `--hm-mask-bg` | `#1a1c22` | 同 | 主播遮罩（alpha 恒 1，任何层不可改） | 新（替换木纹） |
| `--hm-panel-image / -size / -position / -mask / -blur` | `none / cover / center / .55 / 6px` | 同 | 皮肤底图层（§7.6） | 新 |
| `--hm-tile-text-bg` | `transparent` | `rgba(0,0,0,.55)` | 浅色皮肤下卡图 tile 上文字的底衬 | 新 |

#### 2.1.2 线与文字

| token | 深色值 | 浅色值 | 用途 | 旧名映射 |
|---|---|---|---|---|
| `--hm-line` | `rgba(255,255,255,.08)` | `rgba(0,0,0,.09)` | 默认 1px 线 | `--border`、`--hm-hairline`（原 .1）、`--hm-divider` |
| `--hm-line-strong` | `rgba(255,255,255,.14)` | `rgba(0,0,0,.16)` | 分组线、表头线、弹层边 | 新 |
| `--hm-scroll-thumb` | `rgba(255,255,255,.22)` | `rgba(0,0,0,.22)` | 滚动条滑块（主窗静止态 `color-mix` 64%、悬浮层 hover 混 15% `--hm-text`） | 新（2026-09-22 UI-09：原写死白 alpha，浅色下消失） |
| `--hm-skel` | `rgba(255,255,255,.06)` | `rgba(0,0,0,.07)` | 骨架屏占位、「计算中」灰条 | 新（UI-09） |
| `--hm-grid` | `rgba(255,255,255,.06)` | `rgba(0,0,0,.07)` | 图表网格线 | 新（UI-09） |
| `--hm-track` | `rgba(255,255,255,.08)` | `rgba(0,0,0,.08)` | 进度 / 胜率条 / 柱图 / 生命曲线的空轨道 | 新（UI-09） |
| `--hm-line-focus` | `var(--hm-accent)` | 同 | focus-visible outline | 新 |
| `--hm-text` | `#f2f2f4`（16.3:1 于 base） | `#1c1c1e`（15.2:1） | 一级文字 | `--text`、`--hm-label` |
| `--hm-text-2` | `rgba(242,242,244,.64)`（实效 `#a2a2a4`，7.2:1） | `rgba(28,28,30,.74)`（base 上 6.8:1；2026-09-23 D1-08 随三级上调，保持二级深于三级） | 二级文字、标签 | `--text-dim`、`--hm-secondary` |
| `--hm-text-3` | `rgba(242,242,244,.5)`（实效 `#848486`，4.9:1——11px 标注 / 版本号 / 指标标签 / 表头都用它，需满足 AA 4.5:1） | `rgba(28,28,30,.66)`（base 5.2 · 侧栏 5.05 · 卡片 5.05 · 输入框 4.98:1；.62 叠在卡片 / 侧栏 / 输入框上只有 4.41–4.47，D1-08） | 三级文字、占位、非活动图标 | `--text-faint`、`--hm-tertiary`、`--muted`（原未定义） |
| `--hm-text-on-accent` | `#ffffff` | `#ffffff` | primary 按钮字 | 新 |
| `--hm-text-on-tile` | `#ffffff` | `#ffffff` | 卡图 tile 上的名字 | 新 |
| `--hm-text-shadow` | `0 1px 1px rgba(0,0,0,.85), 0 0 2px rgba(0,0,0,.6)`（C 双层） | `none` | tile 上文字、gem 数字 | 新（替换 17 处字面 text-shadow） |
| `--hm-gem-text-shadow` | `= --hm-text-shadow` | `0 1px 0 #3a3a3c, 0 -1px 0 #3a3a3c, 1px 0 0 #3a3a3c, -1px 0 0 #3a3a3c`（B 四向描边） | gem 数字（浅色下仍白字） | 新 |
| `--hm-font` | 系统栈（§2.2） | 同 | 全部文字 | `--font`、`--hm-font` |
| `--hm-font-num` | `'SF Pro Display','Segoe UI Variable Display',var(--hm-font)` | 同 | ≥24px 指标数字（C） | 新 |

#### 2.1.3 强调与状态（每色派生 `-soft` 14% 底 / `-line` 45% 边 / `-text` 提亮字）

| token | 深色值（对比度 vs `#151517`） | 浅色值（vs `#f2f2f5`） | 用途 | 旧名映射 |
|---|---|---|---|---|
| `--hm-accent` | `#3b8de0`（5.3:1） | `#2468c4`（4.9:1） | 可交互 / 当前 / 关联；回合预算条 normal 段（**不再作 primary 按钮底**：白字压在上面只有 3.46:1） | `--accent`、`--hm-accent` |
| `--hm-accent-hover` | `#5aa0e8`（6.6:1） | `#1f5cb0` | 链接 hover | `--accent-hover` |
| `--hm-accent-fill` | `#2a72c8`（白字 4.84:1） | `#2468c4`（白字 5.45:1） | primary 按钮底（压 `--hm-text-on-accent`）。表中字面值是 tokens.css 的静态兜底（皮肤回退开关关闭时生效）；皮肤注入时一律由 `skinToCssVars` 从生效 accent 同色相往深推到白字 ≥4.5:1（默认 `#3b8de0` → `#2277d1`，4.54:1），hover / active 再各深 4% / 8% | 新（2026-09-22 UI-08） |
| `--hm-accent-fill-hover` / `-active` | `#2668b7`（5.61:1）/ `#235fa6`（6.44:1） | `#1f5cb0`（6.53:1）/ `#1a4f99`（8.01:1） | primary hover / active：只往深走，任何一档白字都不低于 fill | 新 |
| `--hm-accent-soft` | `color-mix(in srgb, var(--hm-accent) 14%, transparent)` | 同式 | 选中底、B 级区块底 2% | 新 |
| `--hm-accent-line` | `color-mix(in srgb, var(--hm-accent) 45%, transparent)` | 同式 | 关联 / hover 1px inset | 新 |
| `--hm-accent-text` | `#8fbfef`（9.4:1） | `#1a4f99`（压 accent-soft 叠输入框 5.4:1；`#1f5cb0` 仅 4.38，D1-08） | 深底上强调文字、`.foot-pill.deck` | 新（替换 `#8cc4ff / #9cc7ff / #7ab8ff`） |
| `--hm-ok` | `#6fb07a`（7.1:1） | `#2e7a40`（4.7:1） | 成功状态；= 语义 good | `--green`、`--hm-green` |
| `--hm-ok-text` | `#8fcf98`（10.0:1） | `#256535`（压 ok-soft 叠卡片 / 侧栏 / 输入框 ≥4.7:1；D1-08） | 深底上 ok 文字 | 新 |
| `--hm-warn` | `#d9a441`（8.1:1） | `#93601a`（4.8:1） | 需要处理；回合 ≥55s 段 | `--orange`、`--hm-orange`、`--hm-yellow`（原 `#ffd60a` 废） |
| `--hm-warn-text` | `#e6bb62`（10.1:1） | `#7d5214`（同上 ≥4.59:1） | 深底上 warn 文字 | 新 |
| `--hm-err` | `#d05a4e`（4.6:1；悬浮层行底 `#23242b` 上 3.87:1） | `#b5453a`（4.9:1） | 错误；= 语义 bad；rope 段；**作文字一律用 `--hm-err-text`** | `--red`、`--hm-red`、`--danger`（原未定义） |
| `--hm-err-text` | `#e88579`（7.0:1） | `#9c3a30`（同上 ≥4.58:1） | 深底上 err 文字 | 新 |
| `--hm-info` | `var(--hm-accent)` | 同 | 信息提示（独立 token，不与 accent 混用于语义） | 新 |
| `--hm-sample` | `#9a8fb0`（6.0:1） | `#6f6390`（4.9:1） | 示例 / 样本不足 / 估算 / 疑似 | `--hm-purple`（原 `#bf5af2`） |
| `--hm-sample-text` | `#b9b0d0`（8.8:1） | `#5e5380`（同上 ≥4.71:1） | 深底上 sample 文字 | 新 |
| `--hm-unknown` | `#8a93a8`（5.9:1） | `#646b78`（4.8:1） | 未知 / 不可靠（永远配 1px dashed + 「?」） | 新 |
| `--hm-unknown-text` | `color-mix(--hm-unknown 78%, #fff)` | `#545a66`（压 unknown-soft 叠卡片 / 侧栏 / 输入框 ≥4.71:1；D1-08） | unknown 徽章 / chip 文字 | 新 |
| `--hm-mark` | `#cfd8ff`（13.0:1） | `#3a3f52` | marks 槽单色图标 | 新 |
| `--hm-tone-resource` | `#64d2ff` | `#1f7fa8` | 仅计数器「资源」类值有语义时（默认不用） | `--hm-teal` |
| `--hm-wr-high / -mid / -low` | `var(--hm-ok) / var(--hm-text-2) / var(--hm-err)` | 同 | 胜率三档（主窗与悬浮层统一，mid 不再黄） | 新 |
| `--hm-tie` | `#8e8e93` | `#6b6b70` | 平局 | 新 |

**hue 守卫**（实测最小角距：accent 与 warn 171°；warn 与 err 34°、与 sample 139°；accent 与 ok 80°、err 155°、sample 50°）。**定义**：两色「过近」= 色相差 <30°，且不满足「色相差 ≥15° 且 HLS 明度差 ≥.3」的明度豁免。**守卫对象**：accent 对 {ok, warn, err, sample} 四项（按当前 `semanticScheme` 的实际值算）。**处理**：与 warn 过近（金 / 琥珀区，如「炭金」`#e0a13a`）→ 注入器把 `--hm-warn` 自动改为橙 `#e08a3c`（`-text #f0a866`）；与 ok / err / sample 过近 → **不改状态色**，accent 吸附到最近的预校验色点（§7.1 六色点）并显示回退原因行「强调色与状态色过近，已改用 X」（C）。`--hm-q-diamond` **不纳入守卫**：默认 accent `#3b8de0` 本身与钻石 `#7fd0ff` 只差 8°（都是蓝），二者靠位置通道分离（钻石只出现在宝石 2px 内环与 marks 图标；accent 只在左缘线 / 外框 / 按钮底），并要求明度差 ≥.15（默认 .55 vs .75）。

#### 2.1.4 圆角、阴影、动效、层级

| token | 值 | 用途 | 旧名映射 |
|---|---|---|---|
| `--hm-radius-xs` | `4px` | chip、徽章、状态方块、进度条、手牌 chip | 新（无旧名） |
| `--hm-radius-sm` | `6px` | 按钮、输入、select、宝石外框、tile 缩略、战棋 chip | `--hm-radius-sm`（同名同值 6） |
| `--hm-radius-md` | `8px` | 卡牌行、列表行、toast、tooltip、`.tools-pop`、弹层 | `--radius-sm`（**保持 8px 不变**）、`--hm-radius`（8） |
| `--hm-radius-lg` | `12px` | 主窗卡片、modal | `--radius`（12） |
| `--hm-radius-panel` | `14px` | 悬浮层面板 | `--hm-radius-panel` |
| `--hm-radius-pill` | `999px` | ×N、W-L、连胜、foot-pill、hud-pill | 新 |
| `--hm-shadow-1` | `0 1px 2px rgba(0,0,0,.24)` | 开关 knob、滑杆 thumb | 新 |
| `--hm-shadow-2` | `0 8px 24px rgba(0,0,0,.28)` | toast、菜单、悬浮面板 | `--shadow`、`--hm-shadow` |
| `--hm-shadow-pop` | `0 12px 32px rgba(0,0,0,.45)` | `#card-pop`、`#hm-tip`、modal | 新 |
| `--hm-shadow-chip` | `0 1px 1px rgba(0,0,0,.35)` | 弧形 chip | 新 |
| `--hm-inset-top` | `inset 0 1px 0 rgba(255,255,255,.06)` | 面板顶部内高光 | `--hm-inset` |
| `--hm-motion-fast / -base / -enter` | `120ms / 160ms / 150ms` | hover 过渡 / 显隐 / 面板进入 | `--ease`（160ms ease）、`--hm-ease`（150ms） |
| `--z-arena-stage / --z-streamer-mask / --z-card-pop / --z-tip / --z-fatal` | `40 / 30 / 50 / 60 / 1100` | 压层（`.panel` 为 auto） | 后两者新；前三者同名 |
| `--overlay-scale` | 由 overlay.ts 注入 `= overlayScale` | 字号兜底公式分母 | 新 |
| `--body-zoom / --panel-alpha / --arc-scale / --arena-draft-font-scale` | JS 注入，不变 | 尺寸 / 透明度 / 弧形 / 舞台 | 同名 |

**职业色派生**：`--klass`（缺省 `#7f8fa6`）、`--klass-soft: color-mix(in srgb, var(--klass) var(--klass-soft-pct, 22%), transparent)`、`--klass-line: color-mix(in srgb, var(--klass) 55%, transparent)`；`.panel[data-klass='PRIEST'] { --klass-soft-pct: 36% }`、`ROGUE 32%`（A）。

**炉石语义 token**（`--hm-sem-*`、`--hm-gem-*`、`--hm-q-*`、`--hm-cost-*`、`--hm-rune-*`）见 §3。

### 2.2 字体阶

**字体栈**（CSP 禁外部字体，删除 `Sumana / Georgia`）：`--hm-font: -apple-system, 'SF Pro Text', 'Segoe UI Variable Text', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei UI', sans-serif`；全局 `font-variant-numeric: tabular-nums`。字重只用 400 / 500 / 600 / 700 四档：**700 只给数字（费用宝石、×N 之外的数量值、概率、计数器值、手牌 / 弧形 chip 回合数、指标大数）与结果字（胜 / 负 / 平）**；标题、标签、卡名最高 600（A，按 §6.6 / §6.7 / §3.7 实际用法收口）。

**主窗（px / 行高 / 字重）**

| 级别 | 规格 | 用途 |
|---|---|---|
| 主指标 | 32 / 36 / 700，`--hm-font-num`，字距 -0.02em | 战绩胜率、状态页今日会话首格（C：32/700 对 11/400） |
| 次指标 | 20 / 24 / 600 tabular | `.metric.mini`（战棋 / 赛季 / 组卡器计数） |
| h1 | 20 / 26 / 600，字距 -0.02em | 页头 |
| h2 | 15 / 20 / 600 | 卡片标题、卡组名（卡组页 17/600 例外） |
| 列表标题 | 14 / 18 / 600 | `.decklib-name`、`.match-deck-name`、`.arena-run-hero`、空态标题 |
| h3 | 13 / 18 / 600，字距 +0.02em | 卡内二级、设置小节 |
| 正文 | 13 / 19 / 400 | 默认 |
| 控件 | 13 / — / 500 | 按钮、label、select |
| 次要 | 12 / 16 / 400 | hint、note、副行 |
| 标注 | 11 / 14 / 500，字距 +0.02em | 表头、chip、版本号、指标标签（表头不做大写） |
| 表格数字 | 13 / — / 500 tabular 右对齐 | `.num` |

**悬浮层（相对 `.panel` 根 13px × `overlayFontScale`，全部 em，禁止 px 字号——修 38 处）**

| 元素 | em（= 该类 `--fs`）/ 字重 | 13px 下 px | 0.7 缩放下 px（未兜底） | 兜底后 |
|---|---|---|---|---|
| 面板标题 `#deck-title` | 1.0 / 600 | 13 | 9.1 | — |
| 副标题 chip `.sub-chip` | .81 / 500 | 10.5 | 7.4 | 9 |
| `.sep`（B/C 级标题） | .81 / 600，+.02em | 10.5 | 7.4 | 9 |
| 行卡名 `.name` | .92 / 500 | 12 | 8.4 | 9 |
| 宝石数字 `.gem` | .96 / 700 | 12.5 | 8.7 | 9 |
| `.cnt`（×N） | .885 / 600 | 11.5 | 8.05 | 9 |
| `.pct` | .885 / 700 白 | 11.5 | 8.05 | 9 |
| 计数器 label / val | .77 / 500，.885 / 700 | 10 / 11.5 | 7.0 / 8.05 | 9 / 9 |
| 回合行 / 时钟 | .885 / 500，时钟 tabular 600 | 11.5 | 8.05 | 9 |
| 底栏胶囊 | .81 / 600 | 10.5 | 7.4 | 9 |
| 弹层标题 / 正文 | .885 / 600，.846 / 400 | 11.5 / 11 | — | — |
| 战棋三大数 | 1.55 / 700 | 20 | 14 | — |
| 战棋英雄名 / hp | .92 / 500，.885 tabular | 12 / 11.5 | 8.4 / 8.05 | 9 |
| 舞台格 label / value | 1.05vh / 500，1.55vh / 700（保留 vh 体系） | — | — | — |
| DK 符文字母 `.rune-chip` | .846 / 700 | 11 | 7.7 | 9 |
| 战棋结果小标签 `.bg-bignum small`（胜 平 负） | .77 / 500 | 10 | 7.0 | 9 |
| 主播遮罩文字 `#streamer-mask` | .846 / 600 | 11 | — | — |

**兜底公式**（局内评审，写在 `.pct / .cnt / .name / .gem / .sep / .sub-chip / .counter-label / .counter-val / .turn-no / .foot-pill / .bg-hero-row .name / .rune-chip / .bg-bignum small`；各类只声明自己的 `--fs`，取上表「em」列的值，**不得把 `.885em` 写死到所有类**）：

```css
/* 每个类各自声明 --fs（上表 em 列），公式一处复用 */
.name  { --fs: .92em;  font-size: max(var(--fs), calc(9px / var(--overlay-scale, 1))); }
.pct   { --fs: .885em; font-size: max(var(--fs), calc(9px / var(--overlay-scale, 1))); }
.sep   { --fs: .81em;  font-size: max(var(--fs), calc(9px / var(--overlay-scale, 1))); }
/* … 其余类同式，只换 --fs */
```

overlay.ts 在写 `--panel-alpha` 的同一处注入 `--overlay-scale = overlayScale`（transform 缩放前的补偿：0.7 缩放时公式给出 12.86px，渲染后恰 9px）。行高：行内 1.2、段落 1.45。

### 2.3 圆角 / 边框 / 间距 / 阴影

- **圆角**：五档 4 / 6 / 8 / 12 / 14 + 胶囊 999（§2.1.4）。悬浮层散落的 12 / 10 / 4 / 3 / 2px / 0.7vh 全部归档：战棋 chip 4、弹层 8、舞台 stat 格 6、`.tools-pop` 8、手牌 chip 4、弧形 chip 圆。
- **边框**：一律 1px；颜色只用 `--hm-line / --hm-line-strong / --hm-accent-line / 状态 -line`；2px 只给：职业顶线、宝石品质内环、左缘关系线、focus outline；禁止 2px 装饰框。行选中 / 关联 / hover 用 `box-shadow: inset 0 0 0 1px …` 而不是 border（不改布局）。focus-visible：`outline: 2px solid var(--hm-accent); outline-offset: 2px`。
- **间距**：4pt 基准 4 / 8 / 12 / 16 / 24 / 32 / 48，**一律写字面值**，不设令牌（原 `--hm-sp-1..7` 零引用，2026-09-19 按用户裁决删除；C01 画板的间距阶示意条也改成字面宽度）。主窗：内容区 padding 24 28（820 宽 16 20）；`.tab` max-width 1240 居中，12 列 grid 列距 16；≥1100 两列 7/5 或 8/4，<1100 单列（`@container` 于 `#content`）；卡片 padding 16 18、卡片间距 16、卡内区块间 12；分组标题上 24 下 8；表格单元 8 10；表单 label 与控件 6；按钮组 gap 8；指标卡 min-width 160 gap 12。悬浮层（全部 `calc(N × var(--body-zoom,1))`）：面板内边距 8；header 44（标题行 24 + 副标题行 18）；工具条 22 绝对定位于副标题行右端不占高（副标题行右侧预留 92）；`#turn-line` 24；告警行 22；`.sep` 20；`.row` 27 gap 2；区块间 6；计数器条 padding 6 8、徽章 18 gap 4；底栏 26。
- **阴影**：卡片默认无阴影（只有 1px 线）；只有悬浮元素（`.tools-pop`、toast、`#card-pop`、`#hm-tip`、modal、菜单、悬浮面板）有阴影（A + 美学）。层次靠线和面，不靠投影。

### 2.4 图标规范与清单

**规范**：内联 SVG sprite `src/renderer/icons.svg`，构建脚本（或手写）把 `<svg hidden><symbol id="i-*" viewBox="0 0 20 20">…</symbol></svg>` 插入 `index.html` 与 `overlay.html` body 顶部；不引任何 CDN。20×20 视框，1.5px 描边，`stroke=currentColor fill=none`，round cap / round join；实心变体（状态点）`fill=currentColor` 后缀 `-f`；12px 下仍可辨。用法 `<svg class="ic" aria-hidden="true"><use href="#i-lock"/></svg>`，永远作为 `[data-i18n]` 节点的兄弟；**按钮结构（硬规则）**：INVENTORY 证实 `#btn-refresh-cards / #btn-open-logs / #btn-import / #btn-clear-manual / #btn-import-opp / #btn-clear-opp / #btn-decklib-add / #btn-decklib-save-current / #btn-builder-* / #btn-export-csv / #btn-backup / #btn-share-image / #btn-clear-matches / #btn-http-overlay-copy / #btn-http-overlay-rotate / #fatal-banner-dismiss / #clipboard-import / #clipboard-dismiss` 的 `data-i18n` 挂在 `<button>` 本体上，`applyI18n` 的 `textContent` 会抹掉子元素——因此**凡要加图标的按钮，`data-i18n` 从 `<button>` 移到内层 `<span>`**：`<button id="btn-import" class="btn primary"><svg class="ic" aria-hidden="true"><use href="#i-download"/></svg><span data-i18n="btn.import">导入</span></button>`（id / class / 键名不动）；无 `data-i18n` 但由 render 写文案的 `#btn-preview` 同构（`<span>` 承接文案）。所有对 `#btn-*` 写 `textContent` 的 TS（`flashStatusButton`、`flashElementText`、`#btn-preview` 文案切换、`matches.importOppDeck` 成功态、`#btn-http-overlay-copy` 「已复制」）改为写 `btn.querySelector('span') ?? btn`；第 2 档 `dom-i18n.test`「`[data-i18n]` 无子元素」覆盖全部按钮；`.ic { width:16px; height:16px; flex:none; vertical-align:-3px }`，`.ic.lg` 20、`.ic.sm` 14、`.ic.xs` 12。

**清单（68 枚 = 导航 6 + 状态 7 + 动作 25 + 工具 5 + 炉石 14 + 其他 11）**

| 组 | 图标 |
|---|---|
| 导航 6 | `i-status`（脉冲心电线）`i-deck`（叠卡）`i-library`（书架）`i-matches`（柱图）`i-arena`（三叉标）`i-settings`（滑杆） |
| 状态 7 | `i-ok-f`（圆勾）`i-warn-f`（三角叹号）`i-err-f`（圆叉）`i-info-f`（圆 i）`i-sample-f`（空心虚线圆）`i-unknown`（虚线圆 + ?）`i-loading`（3/4 圆弧，旋转） |
| 动作 25 | `i-play i-refresh i-folder i-copy i-download i-upload i-share i-trash i-edit i-plus i-minus i-search i-close i-chevron-down i-chevron-up i-chevron-right i-chevron-left i-external i-eye i-eye-off i-pin i-lock i-unlock i-drag`（⠿ 六点）`i-resize`（L 角）；`i-chevron-up` 可由 `-down` 旋转 180° 复用同一 symbol |
| 工具 5 | `i-reset`（环形箭头）`i-filter` `i-more`（三点）`i-sliders`（调整）`i-layers`（区块） |
| 炉石语义 14 | `i-sparkle`（生成 / 获得，替代 ✦ 第一义）`i-gift` `i-forge`（锤）`i-steal`（手）`i-buff`（上箭头）`i-link`（关联链）`i-star-f`（金卡）`i-diamond-f`（钻石）`i-brush-f`（异画，替代 ✦ 第二义）`i-sword`（攻击，替代 ⚔）`i-shield`（护甲）`i-spell`（法伤）`i-mana`（水滴）`i-heart-f`（生命） |
| 其他 11 | `i-timer` `i-question`（图例 / 帮助）`i-note`（笔记，替代 ✎）`i-arrow-right-f`（下个对手，替代 ▶）`i-tier`（酒馆等级旗，替代 ⭐）`i-undo`（手动奥秘 ↺）`i-opacity` `i-text-size` `i-scale` `i-minion` `i-face`（打脸） |

**数据语义形状**（不是图标，是 CSS 生成的 8px 字形 / 三角）：`▲`（good）`▼`（bad）`●`（neutral）`?`（unknown）`○`（sample）—— 用 `::after` 的 `content` 与 `border` 画，随语义 token 上色，永不单独出现在没有数字 / 文字的地方。

**替换规则**：由 CSS 生成或 JS 写入的字符图标（▸▾▶⭐⚔✎✦★◆⠿↺）第一档先用 `mask-image: url(data:image/svg+xml;…)` 在 `::before` 上替换（不改 TS）；JS 写 `textContent` 的（`.bg-tier` 星、`.chip-label '✦N'`、collapseChevron）第三档改为插入 `<svg>`。

### 2.5 动效

只做三类，其余为零：① 状态过渡 `120ms ease`（hover 底色、边框、文字色）；② 显隐 `160ms ease-out`（toast 进出 = 右侧 8px 滑入 + 淡入、tooltip 淡入 + 4px 上移、折叠区 `grid-template-rows 0fr→1fr`）；③ 面板进入 `150ms`（`hm-fade-in`，只在 JS 真正由隐到显时加 `.just-shown`，取消 `:not(.hidden)` 绑定——C，需 1 行 JS）。进度条只用 `transform: scaleX` 线性（回合预算条每秒 1 步 `transition 900ms linear`）；`i-loading` 匀速 900ms；骨架不闪烁；rope 段闪 6 次为 opacity .7↔1（不位移）；指标数字不做滚动计数。禁止：大面积渐变动画、hover 放大 >1.02、弹性曲线、连续发光。`@media (prefers-reduced-motion: reduce)` 下 transition / animation 全部 0ms（含 `hm-fade-in` 与 rope 闪烁）。悬浮层动画只允许 transform / opacity，不得触发布局；删除 `.row` 的死 transition。

## 3 炉石语义层

语义层是独立 token 组 `--hm-sem-* / --hm-gem-* / --hm-q-* / --hm-cost-* / --hm-rune-*`，**默认不随皮肤变；简单层无法触碰；v1 高级层只接受 `semantic.classScheme` 与 `semantic.semanticScheme` 两个枚举，不接受任何 hex**（C + 落地评审；A 的 `semantic.unlock` + 逐键 3:1 校验留到 v2）。

### 3.1 职业色（两表，`skinClassScheme = 'wow' | 'frame'`，默认 `wow`，主窗与悬浮层同一张表）

| 职业 | wow（现值，默认） | frame（卡框色） | 浅色基底自动深化（wow 表） |
|---|---|---|---|
| MAGE | `#69ccf0` | `#4f8fd6` | `#2f8fc4` |
| HUNTER | `#abd473` | `#3f8f45` | `#5e9a2f` |
| PALADIN | `#f58cba` | `#e2b53a` | `#d66b9d` |
| WARRIOR | `#c79c6e` | `#c23b34` | 不变 |
| DRUID | `#ff7d0a` | `#9c6b3d` | 不变 |
| PRIEST | `#d8d8d8` | `#cfd6dc` | `#8f99a6` |
| ROGUE | `#fff569` | `#7b7f8a` | `#b8a52e` |
| SHAMAN | `#3f8fe6` | `#4d5fc2` | 不变 |
| WARLOCK | `#9482c9` | `#8a5aa8` | 不变 |
| DEMONHUNTER | `#a330c9` | `#4d9a3a` | 不变 |
| DEATHKNIGHT | `#c41f3b` | `#5a8fb3` | 不变 |
| NEUTRAL / 缺省 | `#7f8fa6` | `#8e8e93` | 不变 |

**补救**（A）：`PRIEST --klass-soft-pct 36%`、`ROGUE 32%`；职业点加 `box-shadow: 0 0 0 1px rgba(0,0,0,.45)`。
**出现位置只有三处**：① 悬浮层面板顶部 2px `--klass-line` 线 + 56px `--klass-soft` 渐变色带（现状保留）；② 面板标题职业点 8px（我方实心 / 对手空心 2px 环，§6.2）；③ 主窗 `.klass-tile`（24 / 20 / 16 三档，radius 6，底 `--klass-soft`，1px `--klass-line`，内放 12px 职业图标；**无职业图标资源时为纯色 tile，不放首字**——美学评审）。`.decklib-klass-bar`（class 名保留、CSS 改形）、战绩表职业列、卡组页职业 chip、竞技场梯队、对阵条 `.bar-label::before` 都走 `.klass-tile`。不得用于按钮、大段文字、图表。

### 3.2 稀有度宝石（只上色费用宝石，克制取值，定义一次 `.gem.r-*` 于 tokens.css）

| token | 上 → 下 | 备注 |
|---|---|---|
| `--hm-gem-free / -common` | `#8a9099 → #5d636c` | 免费与普通同色 |
| `--hm-gem-rare` | `#4a8ee8 → #2b64c4` | |
| `--hm-gem-epic` | `#9a5bc9 → #6b3a94` | |
| `--hm-gem-legendary` | `#e0a13a → #a86e14` | 不整行金框；宝石右上角 6px `i-star-f #f0c348`（常开；`overlayRarityMarks` 开关未落地，2026-09-23 C2-17 从规范删去） |
| `--hm-gem-unknown` | `#48484a → #3a3a3c` | 数字为「?」，配 1px dashed 外环 |

宝石数字 `#fff` + `--hm-gem-text-shadow`；右侧 `inset -1px 0 0 rgba(0,0,0,.35)`。稀有度不出现在行边框 / 名字色。示例：冰法卡组里「血法师萨尔诺斯 2」「大法师安东尼达斯 7」「拉格纳罗斯 8」「阿莱克丝塔萨 9」金渐变 + 小星；「炎爆术 10」「寒冰屏障 3」紫渐变；「法术反制 3」「碧蓝幼龙 5」「暴风雪 6」「法力浮龙 1」蓝渐变。

### 3.3 品质三色（保留既定母题）

`--hm-q-gold #f0c348`（金卡 `i-star-f`，11.0:1）/ `--hm-q-diamond #7fd0ff`（钻石 `i-diamond-f`，10.7:1）/ `--hm-q-signature #ff8fb8`（异画 `i-brush-f`，8.6:1）。统一表现：宝石 2px 内圈同色（`box-shadow: inset 0 0 0 2px`）+ marks 槽 14px 图标同色（在名字**右侧**，不前置——否决 D）。不再用整行内描边与内光；`.pop-art.pq-1/2/3` 光晕改 `drop-shadow(0 0 8px color-mix(in srgb, var(--hm-q-*) 45%, transparent))`。异画 `i-brush-f` 与生成 `i-sparkle` 彻底分离。示例：巫师学徒 = 金内圈 + 金星；萨尔诺斯 = 钻内圈 + 钻石；安东尼达斯 = 粉内圈 + 画笔。

### 3.4 费用变化

`--hm-cost-down #7ee2a0`（11.5:1）宝石 2px 外环变绿 + 宝石内下角 6px ▼；`--hm-cost-up #ff8a80`（8.0:1）外环变红 + 上角 ▲。手牌 chip 同色同形。宝石底与数字色都不换（否决 C 的「宝石底 = 费用变化」大面积绿；2026-09-22 UI-08 又否掉「数字换色」：`#ff8a80` 压在传说宝石金渐变上只有 1.01:1——通道 ③ 的载体改为**外环 + 角标**，外环走 `outline` + `outline-offset:-2px`，与品质内圈的 `box-shadow` 叠加不冲突）。

### 3.5 留 / 换 / 中（全屏留牌舞台，三态带字）

换牌期 `#mulligan-stage` 叠在游戏展示牌上方：keep `--hm-ok-text`「建议留」；swap `--hm-err-text`「建议换」；mid `--hm-text-2`「均可」；无数据 / 不可信 `--hm-unknown`「无统计」。阈值与 `mullKeepTone` 同口径：≥55 留 / ≤45 换 / 其余中。普通模式与专家模式都显示；样本量与切片来源进 tooltip，不造假切片标签。卡组面板不再挂 B 级 `mull-block`。

### 3.6 胜 / 负 / 平与胜率阈值

胜 `--hm-ok` 700「胜」/ 负 `--hm-err-text` 700「负」/ 平 `--hm-tie`「平」——永远带字（B）。胜率三档 `wrTone(rate)`：≥56 `--hm-wr-high` ▲ / 45–56 `--hm-wr-mid`（灰，主窗与悬浮层统一，不再黄）● / <45 `--hm-wr-low` ▼；样本 <200 叠 ○ + 「样本 n」（C）。战棋名次 1–4 ok、5–8 err、第 1 名加 `i-star-f`；场均名次 ≤3.5 ok / ≥5 err（C）。示例：战绩页 56.3% ▲；对阵 vs 猎人 48% ●（41 场）；vs 战士 62% ▲。

### 3.7 DK 符文

`--hm-rune-blood #d32f2f / -frost #3b8de0 / -unholy #1e9e5a`（不随 accent 变；frost 与 accent 同值但独立 token）。`.rune-chip` 14px radius 4 底 `color-mix(rune 22%)` 1px `rune 55%`，内符文字母 `.846em/700`（13px 下 11px；悬浮层禁 px 字号，纳入 §2.2 兜底公式）。

### 3.8 形状恒定与三套色盲方案

**形状**（C）：good ▲ / bad ▼ / neutral ● / unknown ? / sample ○。任何用 `--hm-ok / --hm-err / --hm-sample / --hm-unknown` 表达数据语义的地方（胜率、留换、费用变化、名次、战棋结果、三选一影响值、计数器有语义的值）都必须带形状或文字，形状是主通道、颜色是副通道。

**方案**（`skinSemanticScheme`，替换 `--hm-ok / --hm-err / --hm-sample` 三色及其 `-text` 派生；warn / info / accent 不换，例外注明）：

| 方案 | good（= ok） | bad（= err） | sample | 备注 |
|---|---|---|---|---|
| default | `#6fb07a` | `#d05a4e` | `#9a8fb0` | 本规范默认 |
| deuteranopia（红绿） | `#3a8dde`（5.3:1） | `#e07b1d`（6.1:1） | `#a394c9`（6.6:1，紫灰，与 tritanopia 同值；原 `#c9b52e` 与本方案 warn `#f0d24a` 仅 3°，废弃） | bad 橙与 warn 琥珀色相仅差 10° → 本方案下 `--hm-warn` 自动改 `#f0d24a`（12.2:1；与 bad 色相 20° 但明度 .62 vs .50，靠明度 + 形状区分，按 §2.1.3 守卫定义属豁免边缘，方案内明示）；good 蓝与 accent 蓝色相同，但二者**位置通道不同**（accent 只在左缘线 / 外框 / 按钮底；good 只在数字 / 胶囊字 / 宝石角标），且 good 恒带 ▲ |
| tritanopia（蓝黄） | `#2fa88f`（6.2:1） | `#e0457a`（4.6:1） | `#a394c9`（6.6:1，C 原 `#d9a441` 与 warn 撞色故改） | warn 不变（与 bad 色相差 60°） |
| high-contrast | `#5cf08a`（12.4:1） | `#ff6b6b`（6.6:1） | `#ffd166`（12.7:1） | warn 例外：`--hm-warn #ffa62b`。**只换这四色**；表面 `#000 / #1a1a1a`、`--hm-line .3`、文字 `#fff`、`--hm-text-2 .8`、玻璃 alpha ≥.7 属于「高对比」**预设**（§7.3），不属于本方案——用户单独选本方案时表面不变 |

`-soft` / `-line` 按同一公式派生（14% / 45%）。方案切换时主窗与悬浮层同步。

### 3.9 皮肤不可覆盖规则（写进 `validateSkin` 硬拒绝清单）

任何层不可覆盖：主播遮罩 `--hm-mask-bg` alpha 恒 1；`#card-pop` `pointer-events:none`；`--hm-glass` 下限 .4；回合预算条三段（normal accent / ≥55s warn / ≥75s err）的**语义分配**；gem 数字色（白）；wr 与 keep/swap 阈值。简单层不可触碰：本节全部 token。v1 高级层可改：只有 `classScheme`、`semanticScheme` 两个枚举（改错值忽略 + warn）。v2 开放项：`semantic.unlock:true` 后逐键 hex + 3:1 对比校验（A）。

---

## 4 状态与反馈系统

### 4.1 六态定义（C 六态 + A 的固定「图标 + 色 + 文案模式」）

| 态 | 图标 | 色 token | 文案模式 | 典型用法 |
|---|---|---|---|---|
| ok | `i-ok-f` | `--hm-ok`（文字用 `-text`） | 「已 X」/ 结论句 | 状态行、toast 成功、保存点 |
| warn | `i-warn-f` | `--hm-warn` | 「原因 · 下一步」 | 需重启、待落库、OBS 断开、缓存过期 |
| err | `i-err-f` | `--hm-err` | 「失败原因 · 下一步」 | 未找到炉石、云端异常、存档损坏、日志丢事件 |
| info | `i-info-f` | `--hm-info` | 说明句 | 云端来源、统计模式、战绩范围、剪贴板横幅 |
| sample | `i-sample-f`（○） | `--hm-sample` | 「示例」/「估算 · n」/「疑似 · n」 | 示例数据、样本不足、聚合估算、低样本选牌 |
| unknown | `i-unknown`（虚线 + ?） | `--hm-unknown` | 「不可靠 · 原因」 | 概率不可靠、本地玩家未识别、不支持模拟、未知牌、侧车未读到 |

「degraded」不再是颜色，而是 warn / info / unknown 的**文案模式**「原因 → 下一步」+ 行为约束（隐藏伪数据 / 给深链）。成功与失败永远不能长得一样：`#builder-msg`、`.bg-sim-detail`、`.match-note-hint` 三处补 `ok / err` 类（A）。行只在 warn / err / unknown 时给文字上色（`-text` 版）；ok 行图标绿但文字不变色，避免满屏绿。

### 4.2 N14 降级态分派表（C 分派 + B 行为 + D 五类）

| 降级态 | 六态 | 载体 | 文案（zh） | 行为 |
|---|---|---|---|---|
| 示例数据（预览奥秘 / 调度 / metaStatsSample） | sample | 区块标题右 `.chip.sample`「示例」 | 「示例」 | 数值正常显示 |
| 样本不足（云端 <200 / 三选一 low-data） | sample | ○ 叠在数值旁 + `.chip.sample`「样本少」 | 「样本 n」 | **数值不变灰、不降透明**（D） |
| 聚合估算（跨切片） | sample | 标题旁 chip | 「估算 · n」 | 同上 |
| 疑似原型 | sample | `#opp-sub` chip | 「疑似 · 野兽猎 78%」 | 置信度 tabular |
| 云端异常 / 拉取失败 | err | `.note.err` 一行（悬浮层 22px 告警行合并） | 「云端数据暂不可用 · 显示本地统计」 | 隐藏云端数值，显示本地 |
| 过期缓存 | warn | `.note.warn` | 「云端数据为 3 天前缓存 · 点击刷新」 | 数值显示 + 时间 |
| 日志丢事件 | err | 状态页 `#st-ingest-row` + 悬浮层告警行 | 「日志缺失 n 条事件 · 本局计数可能偏差」 | 计数器值加 ? |
| 存档损坏 | err | 状态页 `#st-store-row` + banner | 「战绩存档损坏 · 已切换到备份」 | `.kv-act`「打开备份目录」 |
| 本地玩家未识别 | unknown | 悬浮层告警行 + `#st-local-unresolved-row` | 「未识别本地玩家 · 面板可能错位」 | `.kv-act`「了解原因」 |
| 概率不可靠（drawOddsUnreliable） | unknown | 卡组页 `.note.unknown` + 悬浮层 pct 变 `--hm-unknown` + 「≤」 | 「抽牌概率不可靠 · 卡组与手牌不一致」 | pct 占位保留 34px |
| 不支持模拟（战棋） | unknown | 结果条变虚线 + ? + 6 字原因 | 「不支持 · 双人模式」 | 不显示伪胜率 |
| 未知牌 / 对手牌库推算不可靠 | unknown | 行尾「≤N」`--hm-text-2` + sep 前 ? | 「推算 ×12 · 已见 4」 | — |
| 侧车未读到（内存侧车开但无数据） | unknown | 竞技场 / 战棋空态；全屏选秀舞台出一枚原因胶囊 `.arena-draft-miss`（不再整片隐藏） | 按原因分说：「无权读取炉石进程」（`memReader.accessDenied`：炉石 / 战网以管理员运行或安全软件拦截）/「偏移可能已随补丁失配」/「没拿到三张候选」（`memReader.arenaMiss`，诊断串进状态页悬停）· 配「主窗「竞技场」页有高胜率选牌参考」 | `.kv-act`「重试」（F2-10） |
| 侧车未开 / 云统计关 | info | dim 空态 + 深链 | 「需要开启内存侧车才能显示三选一」 | 按钮「去开启」→ `#set-memory-reader` 1.2s 高亮 |
| 需重启炉石（logConfig.changed） | warn | 状态页行 + 引导第 2 步 | 「已写入 · 炉石启动早于写入，需要重启炉石才开始记录」 | `.kv-act`「我已重启」触发当场重探；主进程按**炉石进程创建时间 vs 写入时间**判定，检测到新进程后自动变 ok，文件已合规不算数（F2-01） |
| 炉石在跑却无对局日志（logsSilent） | warn | 状态页日志配置行 + 引导第 2 步 | 「炉石在运行但没有输出对局日志：请完全退出炉石后重新打开」 | 炉石启动满 60 s、最新会话目录无 Power.log 与 LoadingScreen.log 才报（F2-01） |
| log.config 写入失败 | err | 状态页日志配置行 + 引导第 2 步 | 「配置失败：{原因}」 | `.kv-act`「重试」「复制配置」（剪贴板放入所需配置并提示粘贴路径，F2-01） |
| 待落库（pending matches） | warn | `#st-pending-matches-row` | 「3 场对局待写入 · 稍后自动重试」 | — |
| OBS 断开 / 认证失败 | warn | `#st-obs-row` | 「OBS 未连接 · 检查密码」 | `.kv-act`「去填密码」→ `#set-obs-password` |
| 云端来源 / 统计模式 / 范围 | info | `.note.info` / 图例 chip | 「基于最近 2000 条活动集」 | — |
| 版本更新可用 | info | `#st-update-row` + 侧栏胶囊 + 顶部 banner（首启一次，可永久关） | 「v0.9.1 新增 3 项 · 查看」 | 跳设置「本版本新增」过滤 |

### 4.3 四通道规格（D 四通道 + A 尺寸 + B/C 细节）

- **Toast**（`#toast-host`，`#content` 右下 fixed 16px；TS `ui/toast.ts` 提供 `toast(kind, text, {action, sticky})`）：320 宽、min 44 高、radius 8、底 `--hm-base-elevated`、1px `--hm-line-strong`、`--hm-shadow-2`；左 20px 状态图标（只换图标色，**无左色条**——B/美学）、文字 13、可选 action 文字按钮 `--hm-accent-text`；ok / info 4s、warn 6s、**err 常驻带 `i-close`**（C/D）；进入 160ms 右侧 8px 滑入；hover 暂停；最多叠 3 条；`aria-live=polite`（err `assertive`）。用于：导入 / 保存 / 导出 / 备份 / 分享 / 清除 / 复制成功与失败、加载更早失败、设置写失败、锁定穿透提示。替换 `flashStatusButton / flashElementText` 的按钮文字替换（按钮文字不再变，只进 loading 态；flash 保留为无 toast 宿主时的降级，**降级路径写的是 `btn.querySelector('span') ?? btn` 而非 `button.textContent`，以免抹掉兄弟 `<svg>`**——§2.4 按钮结构）。
- **Inline**（`.form-msg / .note / .setting-error-msg`）：16px 图标 + 12px 文字；ok 绿 / err 红 / warn 琥珀 / info 蓝 / sample 紫灰 / unknown 灰虚线；`.note` 上边距 8；`.form-msg` 紧贴控件下方 4px；成功与失败视觉必不同。表单校验：`input.is-invalid` 1px `--hm-err` + 下方 `.form-msg.err`，替代 `reportValidity` 气泡。
- **Banner**（`#banner-stack` 包住 `#fatal-banner / #clipboard-banner` + 新更新横幅）：高 44、padding 0 16、左 20px 图标、文字 13、右按钮组、底 `-soft` 色 + 下 1px `-line`；fatal err 常驻、clipboard info（导入成功后横幅自身变 ok 态 1.6s 再收起——B）、update info 可永久关；关闭 ghost `i-close`。`fatal.ts` 无 DOM 时的内联样式兜底保留（颜色改 token 同值）。
- **Modal**（`<dialog class="hm-modal">`，TS `ui/modal.ts`）：420 宽、radius 12、底 `--hm-base-elevated`、1px `--hm-line-strong`、`--hm-shadow-pop`、`::backdrop rgba(0,0,0,.5)`；标题 15/600 + 正文 13 `--hm-text-2` + 按钮行右对齐（取消 secondary **默认聚焦**——B；确认 primary 或 danger）；Esc / 点遮罩关闭、焦点陷阱、返回焦点。替换 `confirm() / showMessageBox` 的五处：清除卡组、清除对手卡组、重置布局、清除战绩、轮换令牌。
- **状态点**：`.dot` 8px 实心（ok / warn / err / info）、sample 空心、unknown 虚线；`.ic` 16px 状态图标。用于状态页行、侧栏健康胶囊、设置行保存点（`settings.saving` 孤儿键启用：写入中 `i-loading` / 成功 `i-ok-f` 1.2s 淡出 / 失败 `i-err-f` 常驻 + hint）、集成连接状态。
- **按钮 loading**：`.btn.is-loading` 前置 `i-loading` 旋转、disabled、保持宽度、文字不变。
- **深链高亮**（D）：任何「去设置 / 去开启」跳转后目标行 1.2s `--hm-accent-soft` 底渐隐。

---

## 5 主窗口

### 5.1 外壳与导航

- `#app` flex 不变。`#sidebar` 196px（820–999 宽仍 196，不折图标栏——中英文标签不裁切，B/D 的 64px 图标栏否决），底 `--hm-base-sidebar`，右 1px `--hm-line`。
- `#logo`：`.logo-gem` 22×22 radius 6、底 `--hm-accent-soft` + 1px `--hm-accent-line`、内 `i-deck` 14px accent（去 `#64d2ff→#0a84ff` 渐变与阴影）；`app.title` 13/600。
- `<nav>` 六个 `.nav-btn[data-tab]`：高 34、padding 0 12、radius 6、gap 2；结构 `<button class="nav-btn" data-tab="status"><svg class="ic"><use href="#i-status"/></svg><span data-i18n="nav.status">状态</span></button>`。默认 `--hm-text-2` + 图标 `--hm-text-3`；hover 底 `--hm-surface-hover` 文字 `--hm-text`；active（`aria-current=page`）底 `--hm-surface-active`、文字 `--hm-text`、图标 accent（无左色条）；focus-visible 2px accent outline。命名统一：nav 与页头同名 状态 / 卡组 / 卡组库 / 战绩 / 竞技场 / 设置（改 `status.title` 等键的值，不改键）。
- 侧栏中部 `#health-pill`（加节点，只读，由状态页 render 同步）：24px 高胶囊、11/500：`i-ok-f`「运行正常」/ `i-warn-f`「2 项待处理」/ `i-err-f`「未找到炉石」（仅安装目录报错时；其余 err 为「n 项错误」，与结论条同一条 err 行口径，F2-03）；旅程未完成时替换为 `.readiness`「就绪 3 / 5」+ 4px 进度条 accent（D）；点击跳状态页。任何后台故障行出现时胶囊变 warn（B）。
- `#sidebar-footer`：`#version` 11 `--hm-text-3` tabular 左 + 右侧 `#btn-lang-quick`（加节点，触发 `#set-lang` 同一 `api.setLang`）；有更新时版本号旁 `i-info-f` 点。`#version` 是按钮（外观归零、悬停下划线），点击打开「关于」说明框（`#hm-info`，F2-14）：版本 + 构建提交号与日期（build.rs 注入）、数据目录 / 应用日志目录（「打开」走 `open-app-dir` 白名单）、版本与更新（配置了 `updateRepo` 才显示发行页地址与「检查更新」→ 深链 `#set-updates`；未配置如实写「本构建未配置发行来源」，D3）、数据来源与授权状态（HearthstoneJSON / CC0；Firestone 数据与端点「未获授权、仅供个人使用」；原型库；金标；暴雪版权，D-11，与 README / NOTICE 同口径）、反馈（导出诊断包）。状态页「偏移可能不匹配，等待适配」「原型库待更新」两行行尾给「关于 / 新版本」动作。
- `#content`：`overflow:auto`；顶部 `#banner-stack`；每页 `.page-head`（sticky top 0，z 5，高 56，底 `--hm-base-elevated` + `backdrop-filter blur(14px)`——主窗唯一的玻璃，下 1px `--hm-line`，内含 h1 + 右侧 `.page-tools`）；820 宽时 sticky 关闭。
- Electron `BrowserWindow.backgroundColor` 改 `#151517`（现 `#131120`）消首屏闪色；首屏前从 `localStorage` 读上次 skin token 先写 `documentElement.style`（C，防换肤闪色）。状态页 `.k` 空串不写默认中文（英文用户会先闪中文再被 `applyI18n` 覆盖），HTML 内放 `.skel` 48×12 占位条，`applyI18n` 写入后 CSS `.k:not(:empty) .skel { display:none }`；`.v` 的「—」改 `.skel` 60×12。
- 托盘、全局热键、任务栏闪烁、DevTools、加载失败对话框、CSP meta 均为主进程能力，不改；CSP `img-src` 追加 `file:`（`data:` 已存在）。

### 5.2 状态页（`#tab-status`）

**布局**：单列 max 900。自上而下：① 就绪旅程卡 `#onboard-card`（条件显示）② 健康总览 `.status-hero` ③ 四组 `.st-group` ④ 今日会话指标条 `.metric-strip` ⑤ 提示 `.note`。层级：结论 > 需要动作的行 > 正常行。

**就绪旅程（D 五步，A 的卡体）**：`#onboard-card`（加节点 + TS）标题 15/600「五步开始」+ 右上 ghost「不再显示」。五行 40px，各行 = 20px 序号圆（未完成 1px `--hm-line-strong` 空心 / 完成 `--hm-ok` 实心 + `i-ok-f` / 出错 `--hm-err`——B）+ 标题 13/500 + 状态短语 12 `--hm-text-2` + 右侧动作按钮，完成态由现有 state 推导：
1. 找到炉石安装目录：`hsPath ok` → 勾；否则「手动指定」→ 深链 `#set-hspath`。
2. 写入日志配置：`logConfig.ok` → 勾；`changed` → warn「日志配置已写入 · 炉石需要重启才开始记录」+ 「我已重启」按钮触发重检；检测到进程重启后自动变绿（B；F2-01 起按炉石进程创建时间客观判定，「我已重启」不再自证）；炉石在跑却无对局日志 → 不勾并提示；写入失败 → err +「重试」。
3. 卡牌库：`cards.ready` → 勾；下载中 `i-loading` + 进度「12,431 / 12,431」。
4. 预览悬浮层：按钮「预览」= `#btn-preview`；预览态下悬浮层显示 `.waiting-card` 教练行；用户关闭预览即勾（或曾 inGame）。
5. 你想要多少信息：`.seg` 三段「精简 / 推荐 / 全部」（默认推荐），各段下一句 12px 说明（精简「只留卡组列表与回合」/ 推荐「常用区块与计数器」/ 全部「所有区块常显」）。选择即写入：精简 = `showEffects / showPlayOrder / showDiscover = false`、`counterModes` 全 auto、`showCounters = true`（**不动 `showSession`**：它同时控制主窗状态页今日会话摘要，关掉会让 §5.2 `.metric-strip` 首格变「—」）；推荐 = 当前 `defaultSettings`；全部 = `show* = true`、auto 类计数器改 always。写入前把被改动的键存 `prevSettingsSnapshot`（json ≤16KB）；`helpLevel` 记录档位。**只在 `onboardingDone=false` 首次显示时改写既有设置**；老用户升级时 `settingsMigrate` 设 `onboardingDone=true`、`helpLevel='all'` 不改现状（D）。
卡片底部固定一条 `.note.info`（`#onboard-memory-note`）：内存读取默认开启，说明其用途（竞技场三选一 / 段位与战棋分 / 悬停高亮）与暴雪 EULA 数据挖掘条款风险，带「去设置」深链 `#set-memory-reader`（D-19 / F2-07）。
五步全绿 → 400ms 后卡片折叠为 32px 行「已就绪 · 重看引导」；`onboardingDone=true`；侧栏进度消失。回滚入口唯一：设置 →「系统」组「引导」小节：「重新显示引导」「恢复上次设置」（读 `prevSettingsSnapshot`，空时 disabled）。

**健康总览 `.status-hero`**（加节点）：一行 = 28px 状态图标 + 结论文案 + 右侧按钮行；**放不下时按钮行整体折到第二行（靠右），结论文案按真实宽度换行、最多两行后省略**（2026-09-24 IR2-E-01 修复，FIX-r5f `fe390354`：此前 `.lead` 用 `flex:1 1 0` 令假想宽度恒为 0，按钮行永远占满第一行，最小尺寸下结论只剩一两个字、出厂尺寸英文错误文案被截断且不可见；D2-30 #7 之后按钮行固定 3 主动作 +「更多」，更需要结论文案能真正换行）。结论由 render 汇总：err 存在 → 复述**第一条 err 行**（优先级：安装目录 → 游戏窗口（独占全屏）→ 日志配置 → 存档，其余按页面顺序）：是安装目录时用「未找到炉石 · 请在设置中指定安装目录」（自带去向）；其余写「{行名}：{短因}」，**多条时错误计数前置「共 n 项错误 · 」**（IR2-E-01 一并改：计数在句尾时被截断的是省略号前那段而不是计数本身，原文「多条时追加『· 共 n 项错误』」的口径已废）；warn →「有 n 项需要处理」；全 ok →「一切正常 · 等待对局」。按钮：`#btn-preview`（primary `i-play`；on 态 secondary + `i-eye-off`「关闭预览」+ `aria-pressed`）、`#btn-refresh-cards`（`i-refresh`，失败 toast err，不再闪文字）、`#btn-open-logs`（`i-folder`）；D2-30 #7 起右三按钮 + 「更多」菜单、err 态固定加「去设置」，详见 REVIEW/独立审阅台账。

**四组**（加 `<section class="st-group" data-group>` 包裹，id 不动）：
- 游戏：`#st-hspath #st-logsdir #st-process #st-scene #st-logconfig #st-overlay-row` + 底部 `status.tip` 改 `.note.info`。
- 数据：`#st-cards #st-related-row #st-update-row #st-store-row #st-pending-matches-row #st-catchup-row #st-ingest-row #st-local-unresolved-row`（`#st-catchup-row`：冷启动追赶历史日志时的 info 行「正在追赶历史日志：扫描 / 回放 x / y MB（n%）」，空闲隐藏，C2-08）。
- 集成：`#st-obs-row #st-twitch-row #st-http-overlay-row #st-http-token-row #st-cloud-row #st-mem-row #st-mem-arena-row`。
- 系统：`#st-hotkey-row #st-autolaunch-row`。
CSS `.st-group:not(:has(.kv:not(.hidden))) { display:none }`（集成组未启用任何集成时整组消失）。组标题 h2 13/600 `--hm-text-2` + 右侧计数 chip「2 项注意」；无异常时右侧 11px `--hm-text-3`「正常」。
每行 `.kv` 36px：左 20px 状态图标（CSS `.kv:has(.v.ok)::before` mask，第三档 `setV` 追加 `<svg>`）、`.k` 13 `--hm-text-2` 固定 120、`.v` 13 单行省略（title 保留兜底 + `data-tip` 全文）、右侧 `.kv-act`（D：ghost 28px 修复动作：`logConfig.changed`→「我已重启」；`notFound`→「手动指定」；`obsAuthFailed`→「去填密码」；`hotkey` 注册失败→「去设置」；`store` 损坏→「打开备份目录」；`local-unresolved`→「了解原因」）。
**今日会话**：`#st-session` 文本仍写入（契约），CSS 把 `#st-session-row` 放进 `.metric-strip` 首格：32/700「2-1」（MOCK 当日 6 行样本）+ 11/400「今日」；第二、三格「战棋场均 3.6」「前四率 68%」（`.metric.mini`）；无会话「—」+「今天还没有对局」。

### 5.3 卡组页（`#tab-deck`）

- 布局 ≥1100：两列 7/5，左 `#deck-info + #deck-cards`；右 sticky：导入我方卡组码卡、对手卡组码卡、本套对阵 `#deck-matchup`。<1100 单列：deck-info → 列表 → 对阵 → 导入 → 对手导入。
- `#deck-meta`：`b` 卡组名 17/600 单行省略（`data-tip` 全名）——示例「冰法 · 标准」；`span.deck-meta-rest` 第一档 12 `--hm-text-2`，第三档 `appDeck.ts:84-128` 输出 `.chip` 序列：来源「自动识别」、`.klass-tile` 24 + 「法师」、「标准」、「30 张」、「剩余 19」、「手牌 5」、「尘 n」、DK `.rune-chip`×3、本机战绩 W-L 胶囊；`p.hint` 概率不可靠 → `.note.unknown`。
- `#deck-cards`：`.deck-row` 用 `.hm-cardrow` 34px 规范（gem 28×34 数字 13/700、name 13/500、marks、cnt 20 高「×2」、pct 40px 11/700 tabular）；备牌 / 获得洗入 `.deck-sep` → `.sep` 20px 11/600 `--hm-text-2` + 上 1px 线；`.unknown` 宝石「?」；`depleted` opacity .5 + 删除线（法力浮龙）；示例第一行「镜像 1 ×1 · marks `i-sparkle`」。空态 `.empty-state`：`i-deck` 32 + 「尚未检测到卡组」+ 说明 + 主动作「粘贴卡组码」（滚到导入卡并聚焦 textarea）。
- `#deck-matchup`：`.bar-row` 72px | 1fr | auto 保留；`.bar-label` 前 `.klass-tile` 16（`renderBarStats` 写 `data-klass`，TS 小改）；轨 6px radius 4 底 `--hm-track`；fill `--hm-wr-*`；text 11 tabular；标题「本套对阵」h2 + 右「样本 n 场」。示例：vs 猎人 48% ●（41）、vs 战士 62% ▲（37）、vs 法师 55% ●（33）。
- 导入卡：h2「导入卡组码」+ `textarea#deck-import`（min-height 72、12px、placeholder 保留）+ `#btn-import`（primary `i-download`）/ `#btn-clear-manual`（secondary `i-trash`，无卡组 disabled）+ `#import-msg`（`.form-msg`）。对手卡同构（`#opp-deck-import / #btn-import-opp / #btn-clear-opp / #opp-import-msg`），`#btn-clear-opp` 无对手卡组时 disabled。导入成功：`#import-msg` ok + toast「已导入为当前卡组」。

### 5.4 卡组库与组卡器（`#tab-decklib`）

- 页头下 `.seg` 分段导航（我的卡组 / 新增卡组 / 组卡器；锚点滚动 + 高亮当前区）；≥1100 两列 8/4：左 `#decklib-list`（含 `#decklib-empty`）；右 sticky 新增表单卡；组卡器整宽 `section#builder-section`。
- 新增表单：`#decklib-name`、`#decklib-code`、`#btn-decklib-add`（primary）/ `#btn-decklib-save-current`（secondary）/ `#decklib-msg`（`.form-msg`）/ `#btn-decklib-retry`（ghost，失败时显示）。加载态：`deckLibState='loading'` 且 cache 空 → 3 条 `.skel-row`（TS 小改）。
- 条目 `.decklib-item` 56px（1px 线，radius 8，无阴影）：左 `.decklib-klass-bar` → `.klass-tile` 28；中 `.decklib-name` 14/600 + 第二行 `.decklib-klass · .decklib-record`（W-L 胶囊 + 胜率 wrTone）· `.decklib-tag` chips（≤3 + 「+N」）· `.decklib-notes` 12 `--hm-text-3` 省略；右：`decklib.use` 主按钮「使用」+ 4 个 28px ghost 图标按钮（复制 / 分析 / 编辑 / 删除红字，各带 `data-tip`）——第一档横排；第三档折进 `i-more` 菜单（原按钮 hidden 保留在 DOM，菜单项代理 click）。战绩三态：`.skel` 48×12 / `i-warn-f`「统计失败」+ 重试 / 「暂无战绩」。
- 分析面板 `.deck-analysis`（grid 0fr→1fr 160ms）：四块 `.metric.mini`（尘 / 类型 / 稀有度 / 符文）+ 法力曲线 `mkCurveChart`（柱 8 列高 56、accent .7、最高柱 1.0、柱顶数字 10、底轴 1px `--hm-line-strong`、x 标签 0…7+ 11 `--hm-text-3`）；`.decklib-edit-form` 三 input + 保存 / 取消就地替换。
- 组卡器：`.toolbar` 40 高底 `--hm-surface-1` radius 8：`#builder-hero`（select 前缀 `.klass-tile`）/ `#builder-format / -type / -rarity / -cost` 各 120 + `#builder-search`（`i-search` 前缀，flex 1 min 180）；`#builder-results` 的 `button.card-row` 用 `.hm-cardrow` 34px、2 列（≥1100）——**CSS 必须保留字面声明** `appearance:none; background: var(--surface); color: var(--text); border: 1px solid var(--border); border-radius: var(--radius-sm); font: inherit;` 与 `:hover { background: var(--surface-hover) }`、`:focus-visible { outline: 2px solid var(--accent) }`（测试锁；值通过 token 派生改变）；点击加入草稿 120ms `--hm-accent-soft` 闪。草稿栏 sticky：`#builder-meta` 计数 20/600（次指标阶）+ 32px 环形 SVG（stroke 3 accent）+ 小曲线高 40；`#builder-list` 30px 行（gem + name ×count + 「−」24 ghost）；`#btn-builder-encode`（primary）/ `-save` / `-copy` / `-clear`（ghost 红字）；`#builder-msg` 三态（TS 加 ok/err 类）；`#builder-code` readonly 12 底 `--hm-surface-3` + 复制图标按钮。空 / 截断 / 无结果 `.note`。
- `#decklib-empty`：`.empty-state` `i-library` + 「卡组库为空」+「新增卡组」「保存当前卡组」。

### 5.5 战绩页（`#tab-matches`）

- 页头 `.page-tools`：`#btn-export-csv / #btn-backup / #btn-share-image` secondary 图标按钮；`#matches-io-msg` toast + 行内双写。`#matches-scope` → `.note.info`「基于最近 2000 条活动集」（「更早记录在归档」`data-tip`；`matches.exportScope` 文案进导出按钮的 `data-tip`——引导评审点名）。
- **筛选条 `.filter-bar`**：一行 40 常显 `#match-filter-mode / -class / -oppclass / -result` + `#btn-filter-more`（加节点，「更多筛选 · 2」显示已激活数）展开第二行 `#match-filter-format / -month / -coinplay / -duration / -opp / -note`；右端「清除筛选」ghost（TS：十个控件置空 + `bumpMatchFilters`）。select 32；label 浮动前缀 11 `--hm-text-3`（`for` 关系保留）。**`.matches-filters input[type='search']` 规则必须保留字面 `width: auto; height: auto; margin-bottom: 0;`**（测试锁）。加载态：`bumpMatchFilters` 期间表格区 `.is-loading` 5 行骨架。
- **指标卡 `.metric-row`**（4 格，加节点；数据源不变）：① 胜率 `#winrate`（第三档拆 32/700「56.3%」▲ + 副行 12「131-100（2 平）」）② 场次「233」+ 副行「最近 2000 条」③ 连胜 `#matches-streak`（「4 连胜」ok 胶囊 + `i-ok-f`）④ 战棋场均名次「3.6」（有 bg 时；否则「—」，`charts.ts:90` 的 `display:none` 改空值态）。指标卡规格：标签 11/400 `--hm-text-3` 上、值 32/700 `--hm-font-num` tabular、副行 12 `--hm-text-2`（C）。
- **趋势卡**：h2「趋势」+ 图例（胜 ok / 平 `--hm-tie` / 负 err 三个 8px 方块 + 文字，与实际色一致）；`.trend-col` 柱宽 18 gap 6 radius 2 堆叠（胜 / 平 / 负）、底轴 1px `--hm-line-strong`、三条 `--hm-grid` 网格 + 左 0 / 中值 / max 11 `--hm-text-3`（纵轴是场次：中值写 `round(max/2)` 并按其真实比例定位，不写「50%」；max 太小、中值与两端重合时省掉——2026-09-22 UI-12）；`.trend-label` 月 MM，跨年首月加「'26」；hover `data-tip`「2026-08 · 47 场 · 59%」。示例六柱：04 31/52%、05 42/55%、06 38/58%、07 44/54%、08 47/59%、09 31/58%。段位折线 `#matches-rank-chart`：`svg.rank-spark` 高 56、`preserveAspectRatio="none"` 铺满卡宽，polyline 2px accent（`vector-effect: non-scaling-stroke`，拉伸不变粗）+ area 12%，末点 4px 圆 + 「钻石 5」11px 改为 HTML 按百分比叠在 `.rank-spark-wrap` 上（非等比缩放下 svg 里的圆和字会变形——2026-09-22 UI-13），极值标注。
- **四宫格 `.stats-grid`**（≥1100 四列，否则两列）：每卡 h2 13/600 + `.bar-stats` 24px 行（label 72 带 `.klass-tile` 16、track 6、text 11 tabular 右 64）；示例「按我方职业」：法师 61% ▲（75）、猎人 52% ●（44）、术士 49% ●（38）、牧师 58% ▲（31）、德鲁伊 55% ●（22）、其他 50% ●（23）。战棋卡：`.bg-stat` ×4 `.metric.mini`（场均 3.6 / 前四 68% / 第一 19% / 32 场）+ 名次墙 `.bg-place-wall`（**保留 `height: 60px` 与 `.col i { flex-shrink: 0 }` 字面**，测试锁；1–4 ok 5–8 err）+ 英雄表 `.table`（首列 20px 圆头像 tile）。
- **对局表 `.table`**：行 36 hover `--hm-surface-hover`；`tr.match-row` 保持 `tabindex=0` + `aria-expanded`、Enter / 空格展开，**不挂 `role=button`**（会把整行从表格语义里摘掉，读屏读不到列头——2026-09-22 UI-17）；趋势柱图与段位折线各给 `role=img` + `aria-label` 文字替代（逐月一句 / 点数 + 最近段位）；结果列 700 胜 ok / 负 err / 平 `--hm-text-3` / 战棋「#2」；`.match-note-mark` ✎ → `i-note` 14 `--hm-text-3`；`#matches-cap` 移到表卡 header 右 11；`#btn-matches-more` 整宽 ghost「加载更早记录」+ loading；`#matches-click-hint` 表头右 11；`#matches-empty` `.empty-state`（有筛选：`i-filter`「没有符合筛选条件的对局」+「清除筛选」；无记录：`i-matches`「还没有对局记录」+「开一局后自动出现」——说明体）。示例 6 行见 MOCK-DATA（09-12 14:32 排名 法师 vs 猎人 Rexxar#3124 胜 9 回合 07:12 先手 `i-note`…）。
- **明细行**：底 `--hm-surface-1` radius 8 padding 16；≥1100 三列（我打出的牌 | 对手打出的牌 | 笔记）；顶 `.match-deck-name` 14/600 + `.match-format-line` chips + `.btn-row`（导入对手已用牌 secondary，成功态加 `i-ok-f`）；时间轴 `.match-timeline-turn` sticky 11/600、`.match-timeline-play` 24px（`.side` 胶囊「我方」accent-soft / 「对手」`--hm-surface-hover` + `.name`），`.current` 1px accent inset，`.dim` .45。
- **回放**：secondary 28px 组（逐步 / 上一步 / 下一步 / 自动）+ 进度 11「3 / 18」；自动播放时按钮 `aria-pressed`。
- **笔记**：textarea 100 + `.match-note-hint` 三态（`i-loading` 保存中 / `i-ok-f` 已保存 / `i-err-f` 失败 `role=alert`）。
- **分享图 `share.ts`**：canvas 调色板从 `getComputedStyle` 读 `--hm-base / --hm-text / --hm-text-2 / --hm-accent / --hm-ok / --hm-err`，字体栈读 `--hm-font`（不在 TS 里另写）；逻辑尺寸 900×500、画布 ×2 出图（`SHARE_SCALE`，1x 在高分屏发糊）；布局：左上「HearthMate」20/600、日期范围 12、总场次 / 胜率两大数 40/600、分职业横条（胜率三档与 `wrTone` 同口径：≥56 ok / 45–56 **text-2** / <45 err，中档不用 accent）、月度柱，1px 线分格，无渐变（2026-09-22 UI-20）。

### 5.6 竞技场页（`#tab-arena`）

- 页头 h1 + `#arena-legend` 改图例 chip 组（▲ ≥56 / ● 45–56 / ▼ <45 / ○ 样本少）。≥1100 两列 8/4：左轮次列表（进行中置顶 sticky）；右 sticky：`.arena-season` 4 格 `.metric.mini`（本季场次 / W-L / 场均胜 / 高胜），**按赛制分列**（D-15，2026-09-23）：普通竞技场（5 胜 2 负）与地下竞技场（12 胜 3 负）各一行，行前 `.arena-season-mode` 小标题；「高胜」格普通为「满胜套数」（满 5 胜）、地下为「10+ 胜套数」，场均胜场各算各的（旧宿主不给分列时退回合并一行）→ `.arena-class-ladder`（h3「职业梯队 · 普通」，行 28：名次 11 `--hm-text-3`、`.klass-tile` 20、职业名、胜率 12 wrTone + 形状 + 100px 细条）→ `.arena-high-wins`（`button.arena-high-win-row` 32px）。
- 进行中轮次卡：`.arena-run-badge`「进行中」info 胶囊；`.arena-picked` 30 格进度条（示例 12/30，accent）+ `.arena-mode-select`（未选 warn 边 + `i-warn-f`「请选择本轮模式」）；`.arena-curve` 小曲线（1:2 2:3 3:3 4:2 5:1 6:1 7+:0）；`.arena-offer`：标题「本手三选一」+ chip「样本 · 云端数据」；三张候选 `.hm-cardrow` 44px 两行：上行 gem + 名 + 推荐胶囊（`.arena-offer-best` 1px `--hm-ok-line` inset，「推荐」ok 胶囊占 pct 槽）；下行四个 mini stat 11 tabular「入组 58.2% ▲ / 选取率 71% / 抽到 +0.12 ▲ / 6+胜 41%」正 ok-text 负 err-text；低样本 `.arena-offer-low-data` → ○ + chip「样本少」，**数值不变灰**。示例：火球术 58.2% · 71%（推荐）；水元素 55.9% · 44%；狗头人地卜师 52.1% · 30% ○ 样本少。三种空态 `.note` 各带深链按钮（需内存侧车「去开启」/ 需云端数据「去开启」/ 等待选牌）。`.arena-ref` 头 `i-chevron-right/down` + 列表 `.hm-cardrow` 34 ≤30 行。
- 已完成轮次卡 `.arena-run`：header 44：32px 英雄头像圆 tile + `.arena-run-hero` 14/600 + `.arena-run-time` 11；右 W-L 胶囊按赛制判色（D-15：普通满 5 胜 ok / 已结束且 ≤1 胜 err；地下 ≥7 胜 ok / 已结束且 ≤3 胜 err；赛制取宿主给的轮次 `format`，缺省时按模式、再按战绩推断——超过 5 胜或 2 负只可能是 12 胜赛制）+ 套分 11；`.arena-run-badge.redraft` warn「重抽中」；`.arena-picks-title` 11/600 + 2 列 `.hm-cardrow` 34（`.cnt`「评分 n」、`.pct` wrTone + 形状），`.pct` 的 12 段 title → `data-tip` 键值表。示例：牧师 7-3 · 09-10。
- 轮次 >50 时列表底部整宽 ghost「加载更早轮次」（`arena.loadMoreRuns`，`arena.showMore` 键保留为别名；与战绩页 `#btn-matches-more` 同构 + loading 态）。
- `#arena-empty`：`.empty-state`（`i-arena`「还没有竞技场轮抽记录」+「开始选秀后自动记录」）；loadFailed → `.empty-state.err` + 「重试」。

### 5.7 设置页（`#tab-settings`）

**布局**：两列——左 sticky `.settings-nav` 168px（外观 / 悬浮层 / 模块 / 计数器 / 系统 / 主播工具 / 数据 + 底部「高级」开关）+ 右内容 max 720。顶部 sticky 页头含 `#settings-search`（宽 280，`i-search` 前缀，`data-keywords` 别名，Esc 清除；搜索时只显示命中行并高亮）+ 「本版本新增」chip 过滤（C/D，行带 `data-new-in="0.9.1"`）。`details.settings-fold` 五组保留为 section 锚点（summary 改组标题 15/600，默认全展开）；新增「外观」组（`settings.group.appearance`）置顶；「计数器」拆为独立锚点（DOM 仍在 modules 组内亦可）。每行 44px 上下 1px 线：label ≤12 字 13 + hint ≤40 字 12 `--hm-text-3`（把 7 处括号说明拆出）；开关 / 输入（240）/ 滑杆（160 + 值 42）在右；依赖子项缩进 16 并置灰。

**分组归属（只移动 DOM，id / data-setting 不变）**

| 组 | 成员 |
|---|---|
| 外观（新） | 主题画廊 → `#set-skin-base` → `#set-skin-bg-mode` / `#set-skin-bg-color` / `#btn-skin-bg-pick` / `#set-skin-bg-mask` / `#set-skin-bg-blur` / `#set-skin-bg-fit` → `#set-skin-accent` + 6 色点 → **`#set-opacity` / `#set-scale` / `#set-font-scale`（连同 `-v` 数值节点从悬浮层组 DOM 移入，不复制）** → `#set-skin-class-scheme` → `#set-skin-semantic-scheme` → 高级 JSON `#set-skin-json` 折叠 → 「全部重置外观」「另存为预设」；右侧 sticky `.skin-preview` 240×140 |
| 悬浮层 | `#set-overlay`、**`#set-extra-windows`**（留在此组——引导评审）、`#set-showopp`、`#set-clickthrough`、`#set-hotkey`（捕获框）、`#set-notify-turn`、`#set-turn-sound`、`#set-turn-volume`、`#btn-reset-overlay`（从数据组移入）；组尾静态「图例与说明」折叠面板（收录 `overlay.secretHint / turnBudgetTip / turnRope / matchClock` 与 54 条 `counterTip`——锁定态兜底） |
| 模块 | 14 个 show*：卡组面板小节 `#set-show-counters / -grave / -timer / -effects / -playorder / -discover / -session / -handmarks`；对手与战棋小节 `#set-show-secrets / -opphand / -oppdeckguess / -bg / -bgsim` |
| 计数器 | `fieldset.counter-modes-wrap`：54 行按 tone 五小节（回合 / 对局 / 资源 / 部落 / 卡牌）可折叠，默认只展开「已改动 n 项」（D）；每行 36：label 13 + `i-question`（`data-tip` = counterTip）+ 两个 select 88（我方 / 对手，`aria-label` 保留；对手不可用「—」disabled）；`#counter-modes-search` 常驻；表头 sticky；select（`.seg-like` 着色未落地，2026-09-23 D1-15 删死样式） |
| 系统 | `#set-lang`、`#set-autodetect`、`#set-hspath`（右侧「浏览…」`#btn-hspath-browse` 走目录选择，主进程校验：选中 exe 取父目录、选成上一级自动落到 Hearthstone 子目录；失败原因就地显示：形状「仅支持本地盘符绝对路径」/ 目录不存在 / 不是炉石目录，主进程随帧下发 `hs.hsPathRejected`——F2-05）、`#set-tray`、`#set-autolaunch`、`#set-clipboard`、`#set-updates`（+`#set-updates-nosource`）、`#set-cloud-stats` + `#set-constructed-rank / -constructed-time / -bg-time / -arena-time`（子项 `.dep-cloud`；`settings.bgMmrHint` 作 `#set-bg-time` 的 hint、`settings.arenaTimeSliceHint` 作 `#set-arena-time` 的 hint）、`#set-memory-reader`（「实验」sample 徽章；说明写清用途与暴雪 EULA 数据挖掘条款风险，不再写「需 .NET 编译 sidecar」；普通模式平铺行里也有它，与云统计并列——D-19 / F2-07）；小节「引导」：「重新显示引导」「恢复上次设置」「信息量：精简 / 推荐 / 全部」`.seg`（与首启第 5 步同源；**设置页里每次切换都改写 show* / counterModes，且每次改写前先把被改动键刷新进 `prevSettingsSnapshot`**——§5.2 的「只在首次」限制只针对首启卡片） |
| 主播工具 | `#set-streamer-mode`、`#set-streamer-mask-always`（`.dep-streamer`）、OBS：`#set-obs-enabled` 主开关 + `#set-obs-url / -password / -allow-remote`（`.dep-obs`）、Twitch：`#set-twitch` + `-channel / -nick / -oauth`（`.dep-twitch`）、浏览器源：`#set-http-overlay` + `-port / -url` + `#btn-http-overlay-copy` + `#btn-http-overlay-rotate`（danger + modal，`.dep-http`）；`settings.streamerModeHint` 126 字拆 3 条 hint |
| 数据 | `#set-record-friendly`（+`-label / -hint`）、`#btn-clear-matches`（`.btn.danger` + modal）+ `#clear-matches-msg`、`settings.clearMatchesHint` 218 字拆「备份与恢复说明」折叠（3 行 + 「查看恢复说明」）；`settings.hint` 拆 4 条各归所属组 |

**依赖联动**（只改 CSS，Chromium `:has`）：`.settings-fold:has(#set-obs-enabled:not(:checked)) .dep-obs { opacity:.45; pointer-events:none }`；同理 `.dep-twitch / .dep-http / .dep-turn-sound（volume）/ .dep-cloud（四切片）/ .dep-streamer`（组内作用域）；**`.dep-overlay` 跨三个折叠组（悬浮层组其余项 + 模块组 + 外观组的三滑杆），作用域改为页级：`#tab-settings:has(#set-overlay:not(:checked)) .dep-overlay { opacity:.45; pointer-events:none }`**；第三档补 `disabled` 属性阻断键盘。

**热键 `#set-hotkey`**：捕获框（TS）：只读 input + 点击进入监听态（1px accent + placeholder「按下组合键…」）+ keydown 组合成 Electron accelerator 校验 + 「清除」；注册失败 `.setting-error-msg`（`i-err-f`）并同步状态页。**密钥 `#set-obs-password / #set-twitch-oauth`**：右侧 `i-eye` 显隐（兄弟按钮）+ 已设置态「••••••（已设置）」；保存失败行内 `.setting-error-msg` + toast。

**保存反馈**：每行右 16px 状态点（`settings.saving` 启用）。**破坏性动作**（清除全部战绩 / 轮换令牌 / 重置布局）：`.btn.danger` + modal。**外观组三滑杆**移入后，悬浮层组该位置放一行 `.note.info`「不透明度 / 缩放 / 字号已移到外观组」+ 深链（首个版本保留，之后删）。

---

## 6 悬浮层

**尺寸总则（重申 §2.3）**：本章所有裸写的 px 尺寸（行高、chip 高、图标、圆卡图、padding、坐标）在 CSS 里一律写 `calc(N px × var(--body-zoom, 1))`；字号一律 em + §2.2 兜底公式；只有 1px 线、2px 左缘线 / 内环、`--hm-radius-*` 圆角与舞台的 vh 体系不乘 `--body-zoom`。§6.11 战棋一节 px 最密集（chip 20 / 16px 圆卡图 / 30px 行 / 26px 行 / 3px 线），实现前逐项核对。

### 6.1 面板骨架与工具条

`.panel` 280px（220–420 可拉伸）、radius 14、底 `--hm-glass`（2026-09-24 UI-07 起**不挂 `backdrop-filter`**：透明置顶窗里 WebView2 只采样得到自己窗口的透明底，模糊不到游戏画面、白占 GPU；低不透明度下的可读性由 §6.16 文字光晕兜）、1px `--hm-line`、`--hm-shadow-2` + `--hm-inset-top`、顶部 2px `--klass-line` + 56px `--klass-soft` 渐变（现状保留）、`contain: paint`、`overflow: hidden`；`.panel::before` 皮肤底图层、`.panel::after` 色罩（§7.6），`.panel > * { position: relative; z-index: 1 }`。缩放 `transform: scale(overlayScale)` `transform-origin: top left`（UI-06 起为「clamp(客户区高 / 1080, 0.8, 2) × 用户倍率」）；高度 `calc(82vh / var(--overlay-scale,1))`，自动高度面板另由 JS 按上缘写行内上限 `min(82% 客户区高, 客户区高 − 上缘 − 边距) ÷ 缩放`（IR-F-08：面板被拖低后底栏不掉出屏外；战棋面板同口径）。纵向槽位（空槽 `:empty` 折 0——C）：

| # | 槽 | 高（×--body-zoom） | 内容 |
|---|---|---|---|
| ① | `.panel-header`（拖拽把手，cursor grab） | 44 | 行 1 24：职业点 + `#deck-title` + 锁定角标 `.lock-badge`（`i-lock` 12px `--hm-text-3`，只在 `html[data-locked='true']` 显示，说明 `status.overlay.locked`——UX-3，卡组 / 对手 / 战棋三块都有）+ `#deck-hp` 胶囊组；行 2 18：`#deck-runes` + `#deck-sub` chip 行 |
| ② | `.panel-tools` | 22（绝对定位锚在 header **行 2（副标题行）右端**，不占高；`.panel-sub-row` 右侧预留 `calc(92px × --body-zoom)`，`#deck-sub` chips 从右截断本就预留） | 4 枚 20px ghost；不与行 1 的 `#deck-hp` 胶囊组同位 |
| ③ | `#turn-line` | 24 | 回合 / 归属 / 时钟 / 预算条 |
| ④ | `.alert-line` | 22 | 告警合并 1 行（最紧要一条 + 「+n」；正文整句写入、放不下时 CSS 按宽度在行尾省略——2026-09-24 IR-F-12 起不再按 12 字硬截） |
| ⑤ | `.panel-body` | 滚动区 | 阶段区块 → 主列表 → C 级折叠 |
| ⑥ | `.panel-counters` | 自适应，padding 6 8，上 1px 线 | 计数器徽章 |
| ⑦ | `.panel-footer` | 26 | 牌库 / 手牌 / 今日 / 思考；「今日」胶囊只放「今日 3-1」，`session.bgAvg / bgTop1 / bgTop4 / bgRating` 进该胶囊 `data-tip` 键值表（底栏放不下四项，无溢出规则时一律进 tip） |
| ⑧ | `.resize-grip` | 16×16 右下 | `i-resize` 默认 .35，panel:hover 1，自身 hover accent |

`#opp-panel` 同骨架（无 `#turn-line`、无 runes）。

**工具条 `.panel-tools`**（加节点于每个 `.panel` 的 header 内 → 在穿透白名单 `.panel` 内；`tabindex=-1`）：高 22、`position:absolute; top: calc(22px × --body-zoom); right: calc(6px × --body-zoom)`——覆盖副标题行（24–42px）而非行 1，**不压 `#deck-hp` 血量 / 攻击 / 法伤 / 法力胶囊**；`.panel-sub-row` `padding-right: calc(92px × --body-zoom)`（4×20 + 3×2 + 6）常驻预留，`#deck-sub` chips 按 §6.2 从右截断；右对齐、gap 2；**4 枚（卡组面板 5 枚，预留 `calc(114px × --body-zoom)`，IR2-F-24）20×20 radius 4 ghost，图标 14px `--hm-text-2`，静止态 opacity 1（IR2-F-10：工具条只在解锁态出现，.35 叠 text-2 只有 1.5:1）**（D + 美学）；`clickThroughLocked` 时 `display:none`；solo 窗常显 opacity 1。按钮均为「点击」，无输入框（`focusable:false`）：

1. `i-sliders`「调整」→ `.tools-pop`（面板内绝对定位 200px，radius 8，底 `--hm-pop-bg`，1px `--hm-line-strong`，`--hm-shadow-2`，padding 8）：三行「点击循环」分段档（无 range 控件）：不透明度 `.4 / .56 / .7 / .86 / 1`（写 `overlayOpacity`；档位落在设置页滑杆 `step .02` 的栅格上，IR-G1c-07——旧档 .55 / .85 点完后设置页吸附走样）、字号 `.9 / 1 / 1.15`（写 `overlayFontScale`）、缩放 `.8 / .9 / 1 / 1.15 / 1.3`（写 `overlayScale`——**仅在特性开关 `INPANEL_SCALE` 打开时显示**，默认隐藏）；第四行「固定高度」toggle（写 `overlaySizeDeck.h`，前缀 `overlaySize` 已放行）、「重置本面板位置」（写 `overlayPos*`，已放行——C）；底部「更多设置…」→ IPC `focusMain('settings', 'set-opacity')`。
2. `i-layers`「区块」→ `.tools-pop` 列出本面板 C 级区块的**折叠 / 展开**开关（走既有本地 collapse 键 `drawStatsCollapsed / gcMine / fxMine / poMine / secrets / grave`，不写 show*）+ 底部「显示 / 隐藏区块…」→ IPC 深链 `#set-show-*`。
3. `i-lock`「锁定穿透」→ 单向：写 `clickThroughLocked=true`；**主反馈在悬浮层**：锁前工具条上方 `.tip` 行提示一次「锁定后鼠标穿透悬浮层、工具条隐藏；按住 Alt 把指针移到面板上可临时查看说明、滚动列表。解锁：托盘菜单、主窗，或「锁定 / 解锁鼠标穿透」热键（需先在设置里绑定）；再点一次锁定」（`tools.lockHint`），锁后 `.tip` 行变「已锁定（鼠标穿透）· 按住 Alt 可临时查看说明 · 解锁：托盘菜单「锁定鼠标穿透」、主窗，或「锁定 / 解锁鼠标穿透」热键」（`tools.lockedToast`；2026-09-24 IR-F-19 补上锁定热键这条路径）1.6s 后随工具条一起隐去；**锁定态语义**（2026-09-23 D-12 / D-8 / D-6，WP-3A 落地）：锁定时按住 Alt 且指针在面板矩形内，宿主临时取消穿透（`html[data-peek]` 描一圈 accent 线），松开即恢复并收起 Alt 唤出的说明与卡图；三枚舞台拖柄与拉伸把手在锁定态隐藏、不上报命中矩形；全新安装首启默认锁定；**锁上的那一帧**（托盘 / 主窗 / 热键 / 本按钮任一来源）收起卡牌大图（含钉住的）、图例、工具弹层与自绘说明（IR-F-06）；主窗 toast 同文案作次要反馈并带「解锁」动作（用户在游戏内，主窗在后），经 IPC `notifyMain('locked')`（列入 §9.2 ⑧）。**全局热键不是锁定键**：它绑的是整层显示 / 隐藏（`overlayEnabled`，落盘），文案不得写「按热键解锁」（F2-02）；逐面板「显隐：…面板」热键只收起**本局**（不写设置），下一局开始（本局键 `matchStartedAt` 变了 / 无键时由局外进局内）复位——此前整个进程生命周期都不复位（IR-F-18）；普通模式设置页平铺行含「锁定悬浮层」，状态页在锁定 / 关闭悬浮层时出 `#st-overlay-row`（锁定 info +「解锁」、关闭 warn +「重新启用」）。
4. `i-question`「图例」→ `#card-pop` 文字模式渲染图例列表（§6.5）。

**写入路径**（落地评审）：`settingsSchema.ts` 新增 `OVERLAY_INPANEL_KEYS = ['overlayOpacity','overlayFontScale','clickThroughLocked'] as const`（显式枚举，不加前缀），`isOverlayWritableKey(key) = 前缀匹配 || INPANEL_KEYS.includes(key)`；`preload-overlay.ts` 同步；主进程仍 `sanitize`（范围钳制）；`settingsSchema.test` 补三键断言 + 「其余键拒绝」断言。**退化路径**：若安全评审否决，1 的三行改为「打开设置」深链（IPC `focusMain('settings', id)`），2 / 4 本地态不受影响，3 改为「打开设置」。`overlayScale` 放行与否单列议题（§11）。

### 6.2 头部与回合行

- 行 1：**职业点 8px**（`--klass`；我方面板实心圆；对手面板 2px 环空心圆——B 形状通道；两者都加 1px `rgba(0,0,0,.45)` 外描边）+ `#deck-title` 1.0em/600 单行省略（`.panel-title { min-width: 0 }` 字面保留）+ 右侧 `#deck-hp` 胶囊组 `.hud-pill`（18 高 radius 999、.81em/600 tabular、底 `--hm-chip-bg` 1px `--hm-line`、图标 12px）：生命 `i-heart-f` err 色 + 「24」（有甲「30+5」甲数 `--hm-text-2`；**hp <15 时整胶囊 err-soft 底 + err-text 字 + ▼**——C）；攻击 `i-sword` + 数；法伤 `i-spell` `--hm-tone-resource`（该 token 本就为此保留；法伤不是「样本不足」，不用 sample 色）+ 「+1」（去 ✦）；法力 `i-mana` accent + 「6/6」；`data-tip`「生命 24 · 护甲 0」。
- 行 2：`#deck-runes` 三枚 14px `.rune-chip` + `#deck-sub` chip 化（`.sub-chip` .81em/500 底 `rgba(var(--hm-surface-rgb)/.5)` radius 4，各 ≤6 字：「法师」「标准」「先手」+ 本机 W-L（MOCK 未给本机战绩，示例显示「—」）；超出按 先后手 > W-L > 格式 > 职业 从右截断——TS 拆段；第一档只加 `text-overflow`）。示例头部：● 冰法 · 标准 ｜ `i-heart-f` 24 · `i-sword` 0 · `i-spell` +1 · `i-mana` 6/6 ／ 法师 · 标准 · 先手 · —（示例只写图标 id，不用 ✧ / ♥ 等字符）。
- `#turn-line`（局外 `:empty` 隐藏）：左 `.turn-no`「回合 6」.885em/500；`.turn-who` 胶囊——我的回合 = `--hm-accent-soft` 底 + `--hm-accent-text` 字 + 实心圆「我方回合」（accent 已定义为「当前」；不用 ok，避免 deuteranopia 方案下 ok 变蓝与 accent 混淆、也不把「我方」读成「良好」）；对手 = `rgba(surface/.5)` 底 `--hm-text-2` + 空心圆「对手回合」；结算 `.turn-result` 「胜」ok / 「负」err 700 带字；右 `#turn-elapsed` tabular「07:12 · ⏱ 00:41」（`i-timer`）；底 2px `.turn-progress`（normal `--hm-accent` / ≥55s `--hm-warn` / ≥75s `--hm-err` rope 闪 6 次 opacity，时钟文字 err 700）。示例：进度 55%（41/75s）。`overlay.turnBudgetTip` 35 字与 `overlay.turnRope`（拉绳）、`overlay.matchClock` 三条孤儿键进时钟 `data-tip` 键值表（引导评审点名）。我方回合时整行底 `color-mix(in srgb, var(--hm-accent) 4%, transparent)` **纯色**（不用渐变——原则 5 的 >120px 渐变禁令；不用 ok）；`showTimer` 关时只留回合号与胶囊。

### 6.3 卡牌行规范（`.row` 27px / `.hm-cardrow` 主窗 34px 共用 CSS 变量 `--row-h / --gem-w / --name-size`；规划中的 `.pop-rel-row` 26px 未落地——弹层关联牌走 `.pop-rel-grid` 卡面，2026-09-23 D1-15 删其样式）

结构不变 `[.shade][.gem][.name][.marks（新，可选）][.cnt][.pct]`，从左到右固定槽位：

| 槽 | 宽 | 规格 |
|---|---|---|
| `.gem` | 24×27 | 稀有度渐变；数字 .96em/700 `#fff` + `--hm-gem-text-shadow`；品质 2px 内圈；传说 6px 星角标；费用变化数字换色 + 6px ▲▼角标；unknown「?」灰 + 1px dashed |
| `.name` | flex 1 | .92em/500 `--hm-text-on-tile` + `--hm-text-shadow`，padding 0 6，单行省略；depleted → `--hm-text-3` + 删除线；unknown → 斜体 `--hm-text-2` |
| `.marks` | 0–32 | **最多 2 枚 14px 单色 `--hm-mark` 图标**（gap 2；超过 2 枚时只画 1 枚 + 「+n」，1 枚 + 「+n」≈28px 留在 32px 槽内，IR-H2-06——两枚 + 「+n」会越过槽压到 `.cnt`；口径单源 `shared/cardRow.marksShownCount`，两窗同用）：品质 `i-star-f / i-diamond-f / i-brush-f`（品质图标例外用 `--hm-q-*` 色）、来源 `i-sparkle / i-gift / i-forge / i-steal / i-buff / i-link`；优先级 品质 > 关联 > 来源；超出「+n」进弹层；opacity .85，不算焦点 |
| `.cnt` | min 22 | 胶囊 18 高、.885em/600 tabular、底 `--hm-chip-bg` 1px `--hm-line`；**完整「×2」**；不确定上界「≤2」用 `--hm-text-2`（否决 warn 字） |
| `.pct` | 34 右对齐 | **.885em/700 `#fff`**（局内评审：概率是扫视核心，0.4 alpha 叠木质棋盘时 text-2 只剩 3.5:1，白 700 为 8.9:1）tabular；不可靠时 `--hm-unknown` + 「≤」前缀；**不可靠 / 局外时空占位保留 34px 以免抖动**；徽章（推荐 / 留换 / 评分）**占此槽**而非并列 |

**行内焦点 ≤3**（D 硬规则）：gem（700 白 + 彩底）/ name（500 白）/ 右侧数值（pct 700 白；局外该槽显示 cnt）。cnt 在局内是 600 `--hm-text-2` 次级——不计焦点。右侧卡图 tile 保留：`background-position: right 0 top 32%`、shade 渐变 `rgba(var(--hm-shade-rgb)/.98) 34% → .6 70% → .06`；浅色皮肤用 `--hm-tile-text-bg` 底衬。行底 `--hm-row-bg`（联动公式）；radius 8。

**行态**：hover（非锁定）底 `--hm-row-bg-hover` + `inset 0 0 0 1px var(--hm-accent-line)`；`.linked`（关联）左缘 2px `--hm-accent` 竖线（通道 ①）+ 名字 `--hm-accent-text`；`.arena-offer-best` 1px `--hm-ok-line` inset + `.cnt` 变「推荐」ok 胶囊；`.excluded`（奥秘）opacity .32 + 灰度 + 删除线；`.mull-row` 右侧「留 / 换 / 中」胶囊 + 留牌率 + 样本；`.secret-known` 左缘 2px `--hm-ok` 线 + `i-ok-f`；`.gift / .forged / .stolen / .buffed / .derived` 只用 marks 图标，不再用边框（删除 >10 种 border 规则）。**`.row.gift` 选择器保留**（测试锁，内容改为 marks 规则）。

**主窗 34px 版**：gem 28×34 数字 13/700、name 13/500、cnt 20 高、pct 40px 11/700；**弹层 26px 版** gem 22。稀有度渐变只定义一次（`.gem.r-*` 在 tokens.css）。示例行（局内，回合 6）：「4 ｜ 火球术 ｜ ×2 ｜ 10.5%」（普通灰宝石）；「2 ｜ 血法师萨尔诺斯 ◆ ｜ ×1 ｜ 5.3%」（金渐变 + 钻内圈 + 钻石 mark）；「1 ｜ 法力浮龙 ｜ ×0 ｜ —」（depleted）；「1 ｜ 镜像 [`i-sparkle`] ｜ ×1 ｜ 5.3%」（marks 槽衍生图标；示例不用 ✧ 字符）。

### 6.4 区块层级与四场景默认集

**三级**（A）：
- **A 主列表**：无标题（卡组面板）/ 「已使用的牌」（对手面板 `.sep.primary` .885em/600 `--hm-text`）。
- **B 阶段区块**（只在特定阶段出现，出现即置顶于主列表之上，**卡组面板同一时刻最多 1 个、互斥**；对手面板不适用互斥：奥秘助手是 B 级，手牌 chips 是 L1 常显区而非 B 级，二者可并存）：发现 `discover-block`（**发现期间常显**，否决 D 的 5 秒）。调度留牌已改到全屏 `#mulligan-stage`，不再占卡组面板 B 槽；我方手牌 / 我方奥秘区块已移除。B 级 `.sep` .81em/600 `--hm-accent-text` + 右侧计数胶囊 + 「示例」sample chip（如适用）；块底 `--hm-accent-soft` 2%（radius 8）。
- **告警**：`.alert-line` 22px（合并 4 个 `.placeholder`）：`i-warn-f / i-err-f / i-unknown` + 最紧要一条（整句，放不下时 CSS 省略，IR-F-12）+ 「+n」（hover 列全部）；空则折 0。「整局视图可能不可信」三条（本地玩家未解析 / 追赶丢事件 / 日志摄入异常，`shared/overlay/panel.ingestAlertKeys`）的常驻出口是卡组面板告警行；卡组面板**看不见**时转到当时可见的面板——战棋局走战棋面板 `#bg-alert`（IR-F-07），全屏层卡组面板被「显隐：卡组面板」热键收起时走对手面板 `#opp-alert`（IR-F-07-r1），独立对手窗自带；卡组面板可见时不重复。
- **C 辅助区块**（默认折叠，标题 20px：`.sep` .81em/600 `--hm-text-2` + `i-chevron-right/down` 12 + 计数 `--hm-text-3`；折叠键保留）：抽牌概率 `.draw-stats`（展开时一行 7 个 badge 20px「1 费 15.8%」…+ 曲线 36px）、备牌（默认展开，允许手动收起；专家模式场景切换不得把备牌重新展开）、获得 / 洗入、关键牌、场上持续物、入场序、墓地（含 pool badges；**普通 / 专家都显示**，简洁档也不得关掉；默认展开，允许手动收起）。每个 C 级标题右 `i-question` → 图例说明。
- **顺序（卡组面板）**：告警 → 阶段区块 → 主列表 → 抽牌概率 → 备牌 → 获得 / 洗入 → 关键牌 → 场上 → 入场序 → 墓地（第一档 CSS `order` 于 flex column；第三档 TS 调整 `shared/overlay.ts` 拼接顺序）。**对手面板**：告警 → 奥秘助手 → 手牌 chips（L1 常显）→ 已使用（L2）→ 牌库推算 / 原型（L3 折）→ 衍生 / 召唤 → 墓地。
- 视觉分隔：C 级区块间 6px + 上 1px `--hm-line`；B 级底块；A 级无框。

**四场景默认展开集**（C 原文，改「只增不减」）：

| 场景 | 默认展开 | 说明 |
|---|---|---|
| 等待（预览 / solo 局外） | 全折，只有 `.waiting-card` | |
| 调度（turn ≤1） | 全屏留牌舞台 + 主列表 | 抽牌概率折；舞台不占面板 B 槽 |
| 我方回合 | 抽牌概率 + 主列表 + 发现（如有）+ 关键牌（非空） | 第一次进入我方回合时展开抽牌概率 |
| 对方回合 | 主列表 + 奥秘（对手面板 L1 + 奥秘展开） | **不折叠**我方回合已展开的区块（只增不减） |

规则：本局内自动展开只发生一次且只增不减；手动折叠 / 展开本局优先（写现有 collapse 键）；跨局重置为默认集；`helpLevel=lean` 时抽牌概率 / 关键牌不自动展开，`all` 时全部展开。锁定穿透（`clickThroughLocked`）时**自动按 more 档渲染**：C 级区块标题全部可见（折叠态计数 chip 可见），B 级阶段区块展开，无 hover 依赖（D）。

### 6.5 语义编码五通道 + 图例

按位置分通道，每通道值域 ≤3（C），颜色相同也不会互相误读；否决 C 的「绿色四重含义」——**good 色只出现在通道 ③ 的数字角标与胶囊字，左缘线只用 accent**：

| # | 通道（位置） | 值 | 载体 |
|---|---|---|---|
| ① | 左缘 2px 竖线 | 关联 / 已知（`--hm-accent`）、已确认奥秘（`--hm-ok`，唯一例外，恒带 `i-ok-f`） | `.linked`、`.secret-known`、`.hand-chip.known` |
| ② | 宝石 2px 内环 | 金 / 钻 / 异画 | `.q-1/2/3` |
| ③ | 宝石 2px 外环 + 6px 角标 | 减费 ▼ `--hm-cost-down` / 加费 ▲ `--hm-cost-up` | `.cost-down / .cost-up`、手牌 chip |
| ④ | 整行淡化 + 删除线 | 已用尽 / 已排除 / 已见（opacity .5 / .32 / .5） | `.depleted / .excluded / .guessSeen`；不可靠数字 → `--hm-unknown` + 「≤」 |
| ⑤ | 1px 外框 inset | 推荐（`--hm-ok-line` + 「推荐」胶囊）/ 下个对手（`--hm-accent-line` + `i-arrow-right-f`）/ 当前回放（`--hm-accent-line`）/ hover（`--hm-accent-line`） | `.arena-offer-best`、`.next-opp`、`.current` |
| — | marks 槽 14px 单色图标 | 生成 / 礼物 / 锻造 / 偷取 / buff / 已预备（`i-bolt`，对手手牌，IR-F-16）/ 关联链（≤2 枚，超出 1 枚 + 「+n」） | `.marks` |

手牌 chip（面板与弧形）同映射：known = 卡图 + 左缘 2px accent；derived = 创建者卡图 + 右下 `i-sparkle` 角标（`--hm-mark` 单色）；origin-created（无创建者卡图）= 同一 `i-sparkle` 角标 `--hm-mark`，chip 底不变（生成 ≠ good，不用 ok 色——原则 2 / 0.1 #6）；buffed = `i-buff` 角标（不再橙边）；gift = `i-gift`；forged = `i-forge`；stolen = `i-steal`；age-old = 回合数字 `--hm-text-3`。**`.hand-chip.derived / .forged / .buffed / .gift / .known` 选择器保留且无 `box-shadow` 声明**（测试锁）。

**图例**：工具条 `i-question` → `#card-pop` 文字模式「图例」：5 条通道 + 7 枚标记（含对手手牌「已预备」`i-bolt`，IR-F-16） + 形状 ▲▼●?○ 各一行（14px 图标 + ≤10 字）；主窗设置 → 悬浮层组底部同一图例静态版。

### 6.6 计数器

`.panel-counters` flex-wrap gap 4；`.counter-badge` 18 高 radius 4 padding 0 6 底 `--hm-chip-bg` 1px `--hm-line`；`.counter-label` .77em/500 `--hm-text-2` ≤4 字、`.counter-val` .885em/700 tabular。**默认 neutral（值色 `--hm-text`，无顶线）；仅值有语义时上色 + 形状**：疲劳即将超牌库 → err ▼；任务完成 → ok ▲；值为 0 且 always → label `--hm-text-3`（C）。局部变量只留 `--tone-text` 一个（原来配色点底色的那个通道随色点一起废掉，2026-09-19 按用户裁决删除声明）。默认显示 ≤6 枚（always 模式永远进前列，其余按 spec 优先级 turn > game > resource > tribe > card），其余合并 `.counter-more`「+4」（hover 在 counters 区内 wrap 展开——D）；锁定态显示全部（wrap 两行）。hover（非锁定）→ `#card-pop` 文字模式：标题 + `counterTip`（54 条）+ 相关牌。示例：「法术 7」「元素 2」「已抽 9」「本回合 2」「法术学派 3」。对手侧不可得 / 单例规则不变；计数器条不吃 `--panel-alpha` 以外的透明度；hover 时整条 opacity 1。

### 6.7 对手面板与手牌 chip

`#opp-panel`：header 行 1 = 空心职业点 + `#opp-title`「对手」+ 昵称 chip「Rexxar#3124」（streamerMode 时「对手」）+ 右 `#opp-hp`（♥18 · 手牌 4 · 牌库 21 · 奥秘 2）；行 2 `#opp-sub` = 「疑似 · 野兽猎 78%」sample chip ○ + 历史交手胶囊（`i-sword` 12px + 短版战绩 `overlay.rematchShort`「1胜2负」/「1W-2L」，完整句「交手 1胜2负」进副标题 tooltip——2026-09-22 UI-16）。body：
- 奥秘助手（§6.8）置顶。
- 手牌 `.hand-block`（L1 常显）：B 级标题「手牌 4」+ `i-question`；chips 行 flex-wrap gap 4，`.hand-chip` 22×22 radius 4：中心回合数字 .885em/700 或卡图 tile；角标 10px；`.chip-label '✦N'` → `i-sparkle` + N（TS）；可能池「?n」；`data-tip`「回合 3 入手 · 来自 X · 可能 5 张」。示例：#1「M」（起手，久持 ≥4 回合 → 数字 `--hm-text-3`）· #2「3」· #3 食腐鬣狗卡图 + `i-sparkle`（动物伙伴生成）· #4「6」。
- 已使用的牌（L2，A 级列表）：奥术射击 ×1 · 食腐鬣狗 ×1 · 动物伙伴 ×1 · 杀戮命令 ×1 · 饥饿的秃鹫 ×1。
- 牌库推算 / 原型（L3 默认折，`sep-count`「推算 ×12 · 已见 3」）：已见 / 未见用通道 ④；导入卡组行右「×N / ≤N」；不可靠 `.alert-line` unknown。
- 衍生 / 召唤（≤5 默认展开）、墓地（默认展开，可手动收起；普通 / 专家都显示）。
- 底栏顺序（手牌左、牌库右）保留；只在 `showOpponentPanel` 时显示；solo=opp 强制显示；`data-klass` 驱动色带。

### 6.8 奥秘助手

`.secret-block`：B 级标题「奥秘 · 可能 3/6」（`.sep-count` sample 胶囊 ○）+ `i-question`；`overlay.secretHint` 改「左键排除 / 恢复 · 悬停查看」（删不存在的右键）；行 `.secret-row` 27px：gem（奥秘费用）+ 名 + marks 放触发 chip（14px 图标 + 数量：随从 `i-minion` / 法术 `i-spell` / 打脸 `i-face` / 攻击 `i-sword` / 回合结束 `i-timer` / 抽牌 `i-deck`，≤2 枚其余「+N」）；`.cond` 用 `--hm-text-3` 空心图标；manual `i-undo` warn（替代「 ↺」）；`.secret-known` 左缘 2px ok 线 + `i-ok-f`；excluded 通道 ④。示例：冰冻陷阱 ✓ / 爆炸陷阱 ✓ / 毒蛇陷阱 ✓ / 狙击（已排除 · 本回合下过随从）/ 误导（已排除）/ 猎人印记 ?。普通模式的贴屏奥秘浮窗 `.secret-cands` 落在对手英雄簇右侧、手牌下方：`left: calc(50% + 24vh); top: 11vh; max-height: 20vh`（UI-03 / D2-29，1080p 估值、待真机校准），不再压随从行。演示数据「示例」chip；竞技场局标题小注「(竞技场池)」`--hm-text-3`（B2-05 起竞技场卡组奥秘按本赛季竞技场池收，旧注「全卡池」2026-09-24 IR-F-11 改）。专家面板行与贴屏浮窗行同一套构建（`overlayConstructed/secretRows`，IR-F-21：触发 chip / 仅手动 / 条件型 / 已确认行说明逐项一致，浮窗另挂右键大图）。点击乐观更新，失败回滚并 toast（solo）。

### 6.9 弧形标记

`#hand-marks` 舞台 1:1，圆球只吃 `--arc-scale`；**`.hand-marks-arc .hand-chip-arc { transform: translateX(-50%) scale(var(--arc-scale, 1)) }` 字面保留**（测试锁）；hover 不覆写 transform，只加 `box-shadow: 0 0 0 1px var(--hm-accent-line)` + z 20（否决 D 放大 1.15）。`.hand-chip-arc` 25px 圆：底 `rgba(var(--hm-surface-rgb)/.9)` + 1px `--hm-line` + `--hm-shadow-chip`；未知牌数字 .9em/700 系统字（去 Sumana）；known 卡图椭圆裁切；derived 创建者卡图 + 右下 12px `i-sparkle` `--hm-mark` 单色（不用 ok 色）；buffed / gift / forged → 对应角标；age-old 数字 `--hm-text-3`。`#hand-marks-handle`：默认 opacity 0，条 hover 时 1，`i-drag` 16 在条左端 22×22 圆底；`aria-label` 保留；首次显示配 `.coach`「Alt 拖动对齐手牌」一次。可能牌池 `data-possible-*` 悬停走 `#card-pop`。

**现行实现（2026-09-24，见附录 B.1）**：标记层是 `#opp-hand-markers`（`.ohm-stage` 舞台 1:1 + `.ohm-chip` 胶囊：入手回合 + 来源图标 + 已知牌的费用宝石与卡名缩写 + 增益计数），落位用 Firestone 扇形表（`shared/overlay/geometry.handArcOffsetVh`）。**拥挤态**（D2-07 → IR2-F-02，`oppHandMarkerCompact` / `oppHandMarkerDrops`）：对手 ≥7 张时揭示牌胶囊只留回合 + 宝石、身份未知的牌只留回合 + 来源，卡名 / 预备 / 增益 / 揭示牌的来源角标进悬停提示；错排不再按奇偶，而是按胶囊实测宽高从左到右逐张排，与已排好的胶囊相交才下移一排（行内 `margin-top` 像素，`.lower` 只是标记；扇形贴屏顶只能往下错；不改 `[LOCK]` 的 transform）。胶囊字号下限的分母是 `--ohm-scale`（屏上 ≥9px）。与真实手牌扇形的对位待真机。

### 6.10 卡牌弹层与 tooltip 策略

**`#card-pop`**（`pointer-events:none` 硬约束；z `--z-card-pop` 50）：宽 280（two-col 400）、radius 8、底 `--hm-pop-bg`（不随 `--panel-alpha`）、1px `--hm-line-strong`、`--hm-shadow-pop`；`.pop-art` 256 radius 6 + 品质光晕；`.pop-title` .885em/600；`.pop-rel-row` 26px 版；`.pop-cost-chip`（solo 才可交互）胶囊 20 .81em，active `--hm-accent-soft` 底 `--hm-accent-text` 字（去金色）；`.pop-gen-search` 28px（solo）；`.pop-meta` .81em `--hm-text-3`；**`.is-pinned`：1px accent 外框 + `.pop-pin-hint` 胶囊「已固定」（3 字）+ `i-pin`，说明句「Ctrl 或点击取消」放 `.pop-meta` 行**（§9 合规；`.pop-pin-hint` 仍在 `OVERLAY_IGNORE_CLOSEST_SEL` 内可点击）。新增底部 `.pop-tip` 区（TS）：承接卡牌类解释（顶牌概率 / 留牌率 / 奥秘触发 / 云端来源），键值表模板。字号全 em；`fitPopToViewport` 不变。**主窗 `#main-card-pop`**（组卡器 / 卡组页悬停）与 `#card-pop` 共用同一套 `.pop-*` token 与 `.is-pinned` 规范：`.pop-gen-pager` 用 `.chip`（active `--hm-accent-soft`）、`.pop-cost-chip.active` 同 accent-soft / accent-text（去琥珀）、`.pop-pin-hint` 同「已固定」+ `i-pin`（去金色）；字号走主窗 px 阶（标题 13/600、正文 12）。

**文字模式**（B）：非卡牌锚点（计数器、pct、sep、hud 胶囊、chip、工具条、图例）hover → `#card-pop` 只渲染 `.pop-text`（宽 220，标题 .885em/600 + 正文 .846em `--hm-text-2`，三模板：纯文本 / 键值表 / 图例列表），锚定规则同 `positionPop`（`cardPop.ts` 支持无 cardId 锚点——TS 档）。**不新增 `#hm-tip` 于悬浮层、不放进 `.panel`**（避免 `contain:paint` 裁切与新 z 层）。

**主窗 `#hm-tip`**（A）：一个，`pointer-events:none`，z 60，radius 8、底 `--hm-pop-bg`、1px `--hm-line-strong`、`--hm-shadow-pop`、padding 8 10、max-width 260、12px；触发：`mousemove` 委托在 `#content` 找 `[data-tip]` 最近祖先，350ms 后显示，位置优先右侧、越界翻转；`focus` 也触发；`data-tip` 值是 i18n key 或 `key|param=val` 序列，`ui/tip.ts` 解析三模板。

**迁移规则**：94 处 `.title =` 增量改为**同时写 `data-tip`**（`setV / cardRow / counterBadgeTitle / arenaOfferTip / chip.title` 等写入点），title 保留给 solo 窗与测试（D）；每处迁移前先确认可见面已有最短表达（A 验收标准）。锁定态（无 hover）：自动 more 档渲染 + 主窗设置静态「图例与说明」面板（D + A）。舞台（不在 `.panel` 内，无 hover）：舞台下方 `.arena-draft-note` 0.9vh `--hm-text-3`「样本 2.4k · 普通竞技场 · 云端数据」（A）。

### 6.11 战棋面板

`#bg-panel` 同骨架；战棋局全屏层**不画**卡组面板与对手面板（`deckPanelHiddenForBg` / `oppPanelHiddenForBg` 同口径，IR-F-20：缺省同落左侧时对手面板会从战棋面板底下露出一截）。`#bg-alert` 告警行放「整局视图可能不可信」三条——本地玩家未解析 / 追赶丢事件 / 日志摄入异常（`shared/overlay/panel.ingestAlertKeys`，与卡组面板、独立对手窗同源，IR-F-07）。① `.bg-env` **单列、每行按内容自适应高度**（IR-F-10；原设计的「2 行 chip 网格」在 4–6 项时挤成三列 × 83px，已废）（chip 20 radius 4 底 `--hm-chip-bg`；金币 / 对手 MMR 两行是整串文本，挂 `.bg-env-text` 放开折行）：异常（`i-warn-f` + 名 / 「无」）、饰品 ×2（16px 圆卡图 + 名 / 「无」）、部落「野兽 / 鱼人 / 机械 / 恶魔 / 龙」（approx 加 ○ 「≈」）、差一张三连（`.want` 通道 ⑤ accent 外框）、商店 chips（环境区单列后卡名 chip 上限改为整行宽 `max-width:100%`，原 120px 把多数英文卡名截成省略号——IR-F-10 收口）、对手 MMR；**金币不在环境区**（D2-30 #4，2026-09-24 用户拍板）：头部 `#bg-sub` 放「回合 7 · 酒馆 4 · 金币 7」三枚 `.sub-chip`（回合 = `game.turn` 过 `bgRound`、酒馆 = 我方英雄 `techLevel`、金币 = `bg.gold`；缺哪项不出哪枚；放不下按 金币 > 酒馆 > 回合 保留），下回合金币 / 血宝石整句进金币胶囊 `data-tip`；这一行每帧按自己的指纹写（回合不在主区指纹里、金币不再进主区两份指纹）。生命曲线 `.bg-hp-curve` 高 28：**折线**（D2-30 #4 拍板「改折线」；原柱对在全 40 血时像条形码）——左侧 `svg.bg-hp-plot`（`preserveAspectRatio=none` 横向拉满、`vector-effect: non-scaling-stroke`）画我方 ok 实线 / 对手 err 虚线各 3px（线型是颜色以外的第二通道），右侧 `.bg-hp-legend` 两色图例带最新值「我方 24 / 对手 26」，最近 8 回合逐值进键值表提示。② 英雄列表 `.bg-hero-row` 30px：place 数字 tile 20×20（#1 ok 底 + `i-star-f`、#5–8 err-soft）+ 名 .92em/500；`.next-opp` 通道 ⑤ + `i-arrow-right-f`；右 `.bg-meta`：hp「32」tabular、`.bg-tier`「T5」胶囊（替代 ⭐×N，字 `--hm-text` 700——酒馆等级不是警告，不用 warn 色；胶囊右 `--hm-text-3` 小字「↑7」= 最近一次升本回合，`data-tip` 键值表列全部升本历史「T2 · 回合 3 / T3 · 回合 5 / T4 · 回合 7」= `.bg-tier-ups`，替代原 title 藏法）、`.bg-cloud-avg`「均 4.1」`--hm-text-2`；hover 展开 `.bg-last-board`（linger 150ms）。示例：1 伊利丹 32 T5 · 2 玛法里奥 30 T4 ▶ 下个对手 · 3 我（吉安娜）28 T4（实心圆标我方）· 4 加尔鲁什 25 · 5 乌瑟尔 22 · 6 萨尔 19 · 7 瓦莉拉 14 ▼（<15 err）· 8 古尔丹 8 ▼。③ **`.bg-combat-block`**（「上次战斗」由 `overlayBg/combat.ts` 建在 `#bg-main` 里；overlay.html 原先的静态 `#bg-combat` 宿主从无写入者，2026-09-24 删除；模拟相关部分按 D-5 已删，见附录 B.1）（C）：标题行 20px「上次战斗」+ 右「Firestone 引擎 · 8000 次」`--hm-text-3`；**6px 三色比例条**（ok / `--hm-tie` / err = 胜 / 平 / 负，radius 3，1px 分格）；下行三大数 1.55em/700「62 · 6 · 32」+ `.77em` 标签「胜 平 负」（形状 ▲ ● ▼；纳入 §2.2 兜底公式，禁 px）+ 「致死 4%」`.81em`；不支持 = 虚线条 + ? + 6 字原因「不支持 · 双人」；计算中 = 灰条 + `i-loading`；警告 `i-warn-f` + 「+2」进 `#card-pop` 文字模式（不再拼灰字）。展开 `.bg-sim-detail`（补 ok/err 类）两行：伤害「造成 12（5–18）· 承受 8（2–14）」、致死「致死 21% · 被致死 4%」；`.bg-combat-tools` 四按钮 22px secondary（重摆 / 最优站位 / 导出 / 导入，非锁定可点）；**`.bg-board-io` textarea 仅 solo 渲染，全屏层显示 `.note.info`「复制 / 粘贴需独立窗口」**（B，focusable:false 合规）；`.bg-combat-cols` 双列 26px 行；重摆 `.bg-resim-moves` ▲▼ → `i-chevron-up/down` 16 按钮。④ `.bg-pool-block` C 级折叠：部落 chips（active `--hm-accent-soft`）+ 每 tier 手风琴「等级 1 · 剩 14」+ 26px 行（gem 显示 tier 数字用 `--hm-gem-common`、右「剩 8 / 见 2」）。

### 6.12 竞技场舞台与列表

`#arena-draft-stage`（`pointer-events:none`、无 transform、无 max-width——测试锁；`z --z-arena-stage 40`）：`#arena-draft-handle` `i-drag` 22×22 圆底 `rgba(var(--hm-surface-rgb)/.8)` 默认 .5 hover 1（`pointer-events:auto` 保留）；`.arena-draft-card-widget` 每格：顶行**只写样本量**「2.4k」1vh `--hm-text-3` + 低样本追加「样本少」标记，**不写卡名**（D2-30 #6：舞台叠在游戏自身的候选卡正下方，卡名与之重复且会挤占 13vh 的格宽；卡名仍在整格 tooltip 里）；2×2 stat 网格（radius 6、**底 `--hm-stage-bg rgba(12,12,16,.82)` 固定深底**、1px `--hm-line`）：抽到影响 / 对套牌影响 / 选取率 / 6+胜选取率，label 1.05vh/500 `rgba(220,228,240,.78)`、value 1.55vh/700 tabular，影响值正 ok-text ▲ 负 err-text ▼；`.arena-draft-card-badge`「推荐」ok 胶囊置格顶中央（-0.8vh）+ 格 1px `--hm-ok-line`；`.arena-offer-low-data` 格右上 ○ + label 行追加「样本少」（不只靠透明）。「推荐」胶囊高度不钉 px（vh 字号 × 行高 + vh 内距撑出，4K 下字不溢出底色；舞台主规则 / 评分格 / 统计格 / 推荐胶囊只在 overlay.css 写一份——IR-F-14）。三张父卡的统计全缺（四格、胜率、评分、整组分一项都没有：云统计关着 / 没拉到 / 本池无样本）时不画三格全「—」，与读不到候选同位出一枚 `.arena-draft-miss` 原因胶囊（云统计关 → `arena.offerNeedCloud`，开着 → `arena.statsMissNoData`；IR-F-17）；独立窗列表的等待原因复用同一套五档（`arenaDraftMissReason`），统计全缺时列表顶一行原因。示例：火球术 58.2% ▲ 71% 推荐 / 水元素 55.9% 44% / 狗头人地卜师 52.1% 30% ○ 样本少。舞台下方 `.arena-draft-note`（§6.10）。solo `#arena-draft-panel` 用 27px 行 + 「礼包内」缩进 + 通道 ⑤ / sample ○。`--arena-draft-font-scale` 注入保留。

### 6.13 等待态与结算态

**等待态**（A 结构，落地评审触发条件）：`body[data-phase="waiting"]`，由 overlay.ts 在 `!inGame && (overlayPreview || solo)` 时设置（非预览非 solo 时窗口本就隐藏；不改 `overlayShouldShow`）。阶段标记在 body 上，但**隐藏规则只作用于卡组面板**：`#deck-body > :not(.waiting-card)`、`#deck-counters`、（waiting 时）`#turn-line`——对手 / 战棋面板照常（IR-F-04；旧规则 `.panel-body > :not(.waiting-card)` 把所有面板抹白）。`#deck-panel` 只显示 header + `.waiting-card`（加节点于 body 内）：`i-status` 20 `--hm-text-3` + 「等待对局」.92em/600 + 状态行「炉石运行中 · 主界面」（复用 `status.scene`）或「未检测到炉石」warn；`.coach` 三行 .81em `--hm-text-2`：「拖动标题栏移动 · 右下角拉伸」「悬停卡牌看大图，Ctrl 固定」「按 {hotkey} 显示 / 隐藏整个悬浮层（会记住）」（按当前热键写；热键留空时改为「托盘菜单「悬浮层」可显示 / 隐藏整个悬浮层」，F2-02）；底部「打开设置」按钮（IPC 让主窗聚焦设置页）；`overlayHintsSeen ≥3` 后 coach 行不再出现（跨启动生效——否决 B 的会话计数）。**写入方是主进程**：悬浮层 / solo 渲染进程每次展示 coach 行只发 IPC `overlayHintShown()`（无参数、无键名），主进程 `sanitize` 后把 `overlayHintsSeen` 自增（上限 9）并落盘，再经 `state.settings` 广播回来；悬浮层 preload 不放行 `overlayHintsSeen`（它既不在 `OVERLAY_INPANEL_KEYS` 三键内也不是 `overlayPos*/overlaySize*` 前缀，§6.1 / §7.5 的「其余键拒绝」保持不变）。预览模式下奥秘 / 调度示例数据带「示例」chip。**局内无卡组**（`inGame` 且 deck 空、且不是战棋局，`overlay.noDeck`）：`body[data-phase="nodeck"]`，复用 `.waiting-card` 结构，图标 `i-deck`、标题「未检测到卡组」、coach 行「在主窗粘贴卡组码」+「打开设置」按钮改为「打开卡组页」（IPC `focusMain('deck')`）；`#turn-line` 仍显示。战棋 `bg.waiting` / 竞技场 `arena.offerWaiting` 空态改用同一 `.waiting-card` 结构。**否决**：ready-chip、8s 结算延时。

**结算态**（`hs.scene` 仍 GAMEPLAY、`inGame=false`、胜负已出：不挂 `data-phase`、不出等待卡，回到主界面才进等待态——IR-F-04-r1，`shared/overlay/panel.overlaySettling`）：对局结束时 `#turn-line` 只显示 `.turn-result`「胜」/「负」700 + 「本局 07:12 · 思考 2:40 / 3:05」；显隐时机仍由主进程决定，渲染层不延时。

### 6.14 独立窗口

`body.solo-panel`：底 `var(--hm-base)`（替换 `#16161a`）；面色 `--hm-surface-rgb` 与全屏层一样从 `<html>` 继承（皮肤注入的行内值），样式表**不得**在 `body.solo-panel` 上重设它——否则非「象牙」预设 + 浅色基底时成了浅面配浅字（IR-H2-02-r1，`soloPanelSurfaceSkin.test` 锁）；**`body.solo-panel .panel { border-radius: 0; border: none; box-shadow: none; }` 三条字面保留 + `.panel-header { -webkit-app-region: drag }`**（测试锁）；`.panel` 100% 宽高、无 backdrop（不透明，`--panel-alpha` 视为 1）；`.panel-tools` 常显（`no-drag`）、不含锁定按钮（改 `i-external`「回到叠加层」说明）；`.resize-grip` 隐藏；弧形条 / 遮罩不显示；`#card-pop` 正常；生成池搜索框 `.pop-gen-search` 与 `.bg-board-io` textarea 只在此模式可输入（主窗 input 规范 28px）；皮肤底图与色罩同吃；浅色皮肤整窗浅底；四种 `?panel=deck|opp|bg|arena` 骨架一致；`explicitH` 下 `fitBodyZoom` 继续生效，新增尺寸全走 `--body-zoom`。

### 6.15 主播遮罩

`#streamer-mask / #streamer-mask-bg`：底 `--hm-mask-bg #1a1c22`（alpha 恒 1，不吃底图、不吃 `--panel-alpha`，皮肤任何层不可改 alpha；高级层 v2 可改色相）；文字 `--hm-text` `.846em/600`（body 13px 下 11px，禁 px）；1px `--hm-line-strong` 边；z `--z-streamer-mask 30` 高于所有 `.panel`；`overlayPosStreamerMask*` 拖动保留。

### 6.16 透明度 / 缩放 / 字号规则

- **透明度**：`overlayOpacity` 0.4–1 → `--panel-alpha`；面板底 `--hm-glass`（字面下限 .4，无 `backdrop-filter`，UI-07）；**实际** `--panel-alpha`（按预设 / 基底钳制后）< .7 时窗壳打 `html[data-halo='on']`，面板文字吃 `text-shadow: var(--hm-text-halo)`（深色 `0 0 2px rgba(0,0,0,.9), 0 0 4px rgba(0,0,0,.55)`；浅色 B 段换亮晕 `rgba(255,255,255,.95 / .6)`；卡牌行名字 / 宝石自带阴影的照旧；主播遮罩与独立窗不加。口径 `shared/overlay/panel.overlayTextHaloOn`）；「下限提到 .6」不做（会改掉老用户存的 .4–.6，R2）；行底 / hover 走联动公式；chip / 徽章 `--hm-chip-bg .8`；弹层 / tooltip `--hm-pop-bg .96` 不联动；计数器条 hover opacity 1；底图层 `.panel::before` opacity = `--panel-alpha`。浅色皮肤：JS 钳 `--panel-alpha = max(overlayOpacity, .55)`（B），设置页滑杆最左段标「浅色下最低 .55」。
- **缩放**：`overlayScale` 0.7–1.6 → `transform: scale` + `--overlay-scale` 注入；高度 `calc(82vh / scale)`；字号兜底公式（§2.2）保证任何缩放下可读像素 ≥9px；弧形条只吃 `--arc-scale`。
- **字号**：`overlayFontScale` 0.85–1.3 → `.panel { font-size: calc(13px * scale) }`（行内 px）；窗壳每帧另把同一个值注入 `--overlay-font-scale`（IR-F-15）——贴屏奥秘浮窗、对手手牌标记层、卡牌弹层、校准层标签按它缩字号；全部 em；弹层 / 战棋 / 舞台（`--arena-draft-font-scale`）同源。
- 三者在设置「外观」组（DOM 移入）；就地工具条只写 opacity / fontScale（scale 可议）。
- **强制配色（Windows 高对比度，UI-18）**：`@media (forced-colors: active)` 下 box-shadow 失效、背景换成 Canvas，靠内阴影 / 彩底 / 伪元素色条表达的状态改用 outline / border + 系统色（`Highlight` / `CanvasText` / `GrayText`）：焦点环 2px Highlight；关联 / 已知左缘线的伪元素 `forced-color-adjust: none` 钉成 Highlight；协同高亮三档 = 虚线 1px / 实线 2px / 实线 3px；推荐格、留牌徽章（留 / 换加粗、均可虚线 GrayText）、手牌标记已知态左缘 3px、战棋可三连 / 置顶实线 / 虚线；面板加 1px CanvasText 边框。两窗共用的卡牌行 / 焦点环在 tokens.css，悬浮层专有的在 overlay.css；主窗其余组件（导航当前项、分段控件）未覆盖。

---

## 7 皮肤系统

### 7.1 简单层 UI（设置 → 外观，置顶）

控件自上而下（全部走 `data-setting` 声明式绑定；改动即时生效 = `deriveSimple(settings) → skinToCssVars → applySkin`）：

1. **主题卡片画廊 `.skin-presets`**（D 168×104）：横向滚动，每张 168×104：内联 SVG 缩略图（左半迷你侧栏 + 卡片、右半迷你玻璃面板 + 一条职业色线 + 强调色点，颜色绑定该预设 token，纯 CSS 变量渲染，无图片）+ 名称 13/600 + 一句描述 12 `--hm-text-2`；选中 1px `--hm-accent` 实色外框（`box-shadow: 0 0 0 1px`，§2.3「2px 只给四处」）+ 右上 `i-ok-f` accent 角标；hover 显示「应用」；用户预设同格式同画廊，尾部「+ 保存当前为预设」；首位「恢复上一个」槽（应用任何预设前自动存当前 skin）。写 `skinPreset`。
2. **基底** `#set-skin-base`（`.seg` 深色 / 浅色，`skinBase`）。
3. **背景** `#set-skin-bg-mode`（`.seg` 纯色 / 图片，`skinBgMode`）：纯色 → `#set-skin-bg-color`（`input[type=color]`，`skinBgColor`，旁 hex 文本 + 8px 默认色点单项重置）；图片 → `#btn-skin-bg-pick`「选择图片…」（主进程 dialog，png/jpg/webp ≤8MB，最长边 ≤4096，复制到 `userData/skins/current/bg.<ext>` 返回 `file://`，写 `skinBgImage`）+ 48×30 缩略 + 「移除」+ `#set-skin-bg-mask`（range **.3–.9** step .05，默认 .55，「遮罩强度」；下限 .3 与 §7.6 / `SETTING_NUM_RANGES` 同值，无「不建议」段）+ `#set-skin-bg-blur`（0–20px，默认 6，「模糊（仅底图）」）+ `#set-skin-bg-fit`（select cover / contain / tile）；内置 1 张 1920×1080 暗色抽象纹（随包 `assets/skins/texture-1.jpg`，<300KB，**不内联为 data:**）作「底图示例」；skin JSON 里以 `asset:texture-1.jpg` 引用（§7.2 `src` 三种合法形式之一），复制内置预设到用户槽时保留该引用不内联，故不受 64KB 上限影响。
4. **强调色** `#set-skin-accent`（`type=color`，`skinAccent`，默认 `#3b8de0`）+ 6 预置色点（全部预校验过 §2.1.3 守卫）：蓝 `#3b8de0` / 青 `#30b0c7` / 青绿 `#2fa3a0`（与 ok 48°）/ 琥珀 `#e0a13a`（warn 自动改橙并显示回退原因行）/ 玫红 `#d94f9a`（与 err 38°）/ 蓝紫 `#6a7fe0`（与 sample 31°，5.0:1）。原 绿 `#4fae6a`（与 ok 7°）、玫红 `#e0577a`（与 err 21°）、紫 `#9a7fd0`（与 sample 0°）废弃。
5. **悬浮层不透明度 / 缩放 / 字号**：`#set-opacity / #set-scale / #set-font-scale`（DOM 移入，data-setting 唯一）。
6. **职业色方案** `#set-skin-class-scheme`（select：WoW 职业色 / 卡框色，`skinClassScheme`）。
7. **色盲方案** `#set-skin-semantic-scheme`（select：默认 / 红绿色盲 / 蓝黄色盲 / 高对比，`skinSemanticScheme`）。
8. **高级（token JSON）** 折叠（§7.2）。
9. 「全部重置外观」ghost（批量回默认，仿 `#btn-reset-overlay`）+ 「导入…」「导出」。
右侧 sticky `.skin-preview` 240×140：一个迷你悬浮面板 + 一个迷你主窗卡片，用同一批 token 渲染。每个控件旁 8px 默认色点单项重置；每个可回退的自动修正在控件下方显示 `.note.warn` 回退原因行（C）。

### 7.2 高级层 JSON schema（`shared/skinSchema.ts`，JSON Schema draft-07；`schemaVersion` 必填）

```json
{
  "schemaVersion": 1,
  "name": "我的皮肤",
  "description": "",
  "base": "dark",
  "surface": {
    "baseColor": "#151517", "sidebarColor": "#111113", "elevatedColor": "#1c1c1f",
    "surfaceRgb": "21 21 23", "line": "rgba(255,255,255,.08)", "lineStrong": "rgba(255,255,255,.14)",
    "image": { "src": "file:///…/bg.jpg", "mask": 0.55, "blur": 6, "fit": "cover", "position": "center" }
  },
  "text": { "primary": "#f2f2f4", "secondary": "rgba(242,242,244,.64)", "tertiary": "rgba(242,242,244,.42)",
            "onTile": "#ffffff", "tileShadow": "auto" },
  "accent": { "color": "#3b8de0", "hover": "#5aa0e8", "softPct": 14, "linePct": 45, "text": "#8fbfef" },
  "status": { "ok": "#6fb07a", "warn": "#d9a441", "err": "#d05a4e", "info": "#3b8de0", "sample": "#9a8fb0", "unknown": "#8a93a8" },
  "overlay": { "surfaceRgb": "15 16 22", "rowRgb": "35 36 43", "shadeRgb": "15 16 22",
               "blur": 14, "saturate": 1.25, "chipAlpha": 0.8, "popAlpha": 0.96,
               "image": { "src": "", "mask": 0.55, "blur": 6, "fit": "cover", "position": "center" },
               "stageBg": "rgba(12,12,16,.82)", "maskBg": "#1a1c22" },
  "shape": { "radiusXs": 4, "radiusSm": 6, "radiusMd": 8, "radiusLg": 12, "radiusPanel": 14 },
  "motion": { "fast": 120, "base": 160, "reduce": false },
  "semantic": { "classScheme": "wow", "semanticScheme": "default" }
}
```

规则（A 规则集 + B 白名单 + C 枚举 + D 兜底）：
- 任何颜色值可写字符串或 `{ "dark": "#…", "light": "#…" }` 成对对象，按 `base` 取值；`{}` 合法；缺键回 `DEFAULT_SKIN`；未知键忽略并在校验结果里列出计数。
- **颜色值白名单**：只接受 `#rgb / #rrggbb / #rrggbbaa / rgb() / rgba()`；`surfaceRgb / rowRgb / shadeRgb` 只接受 `"r g b"` 三整数；拒绝 `url() / var() / ; / expression / calc()`（B，防 JSON 注入 CSS）。
- **硬拒绝**：`overlay.maskBg` alpha ≠1；`motion.reduce` 只能加严；`schemaVersion` 高于当前 → 拒绝并提示升级；`overlay.image.src` 与 `surface.image.src` 只接受三种形式：① `asset:<file>`（随包只读，`assets/skins/` 内文件名白名单，由主进程解析为包内绝对 `file://` 后交给渲染层）；② 主进程返回的 `userData/skins/**` 内 `file://` 路径；③ `data:` 且 **≤48KB**（小图 / 纹理片，大图一律走 ①②）；文本 ≤64KB（含 data:）。
- **不存在的键**：`overlay.glassMinAlpha`（下限是 CSS 字面，不可配）；`semantic.classColors / rarity / quality / cost / result / runes`（v1 不接受 hex，出现即忽略 + warn「v1 语义层只接受 scheme」）。
- **对比度兜底**（D）：`text.primary / secondary`、`accent.color / text`、`status.*` 每键与最终 `surface.baseColor`（主窗）或 `rgb(overlay.surfaceRgb)`（悬浮层）算对比度，<3:1 时自动换用同色相 L±20 的兜底值并 warn「已自动提亮 3 个颜色」；仍 <3:1 回默认并 warn「已回退：对比不足」。
- **hue 守卫**（§2.1.3 定义）：`accent.color` 对 `status.ok / warn / err / sample` 四项（按 `semanticScheme` 实际值）：与 warn 过近 → `status.warn` 自动改 `#e08a3c` 并 warn；与 ok / err / sample 过近 → accent 吸附到最近预校验色点并 warn「强调色与状态色过近，已改用 X」。
- 校验器 `validateSkin(json) → { ok, tokens, warnings[], errors[] }`，主窗与测试共用；错误定位到路径与行「第 8 行：surface.baseColor 不是合法颜色」。
- 编辑器：`textarea#set-skin-json`（`data-setting=skinAdvancedJson`，等宽 12px，min-height 220，失焦校验通过才落盘）+ 按钮「校验」「格式化」「导入文件…」「导出 JSON」「从当前简单设置生成」「清空（{}）」+ 结果 `.form-msg`（ok「有效 · 覆盖 12 个 token」/ err / warn）；token 在 UI 显示人话名（「页面底色」「卡片底」「强调色」…）分组，绝不显示变量名（D）。

### 7.3 预设清单（名称与 MOCK-DATA 一致；内置只读，复制后可改）

| 预设 | 一句描述 | 关键 token |
|---|---|---|
| 石板（默认） | 中性深灰玻璃，单一蓝强调 | base dark；surface `#151517`；overlay `15 16 22`；accent `#3b8de0`；classScheme wow |
| 炭墨 | 高对比纯黑，适合 OLED 与直播捕获 | surface `#0f0f10`；sidebar `#0a0a0b`；overlay `8 8 10`；accent `#e0a13a`（warn 自动改 `#e08a3c`）；text `#f7f7f5`；建议 overlayOpacity ≥.55（提示，不强制） |
| 炭金 | 暖炭灰 + 琥珀，保留木质暖感，不用米色与花纹 | surface `#1a1614`；sidebar `#141110`；elevated `#221d1a`；line `rgba(255,238,220,.09)`；overlay `24 20 18`；accent `#e0a13a`（warn → `#e08a3c`）；text `#f4ede4`；classScheme frame |
| 深海 | 冷调蓝灰，DK / 法师取向 | surface `#121722`；sidebar `#0e121a`；overlay `14 20 32`；accent `#3f9be8`（6.0:1；与 `--hm-q-diamond #7fd0ff` 明度差 .17，不再同值）；info 同 accent |
| 象牙（浅色） | 浅色基底；悬浮层浅玻璃，适合独立窗口 / 双屏 | base light；surface `#f2f2f5`；sidebar `#e9e9ee`；overlay `244 244 248`；accent `#2468c4`；tileShadow none；`--hm-tile-text-bg rgba(0,0,0,.55)`；alpha 钳 ≥.55 |
| 高对比 | 黑底白字、粗线，弱视友好 | **预设层**：surface `#000`；sidebar `#000`；elevated `#1a1a1a`；line `rgba(255,255,255,.3)`；text `#fff`；secondary `.8`；accent `#4cc3ff`（10.6:1 于 #000；原 `#ffd60a` 与本方案 warn `#ffa62b` 15°、sample `#ffd166` 8° 撞色，废弃）；alpha 钳 ≥.7；classScheme frame + 职业点描边。**语义层**：semanticScheme high-contrast（只换 ok / err / sample + warn 例外，见 §3.8） |
| 色盲安全 | 蓝 / 橙 / 紫替代红绿，胜负加 W / L 字母 | = 石板 + semanticScheme deuteranopia（good `#3a8dde` / bad `#e07b1d` / sample `#a394c9`，warn → `#f0d24a`）；结果文案「胜 W / 负 L」 |
| 主播干净 | 悬浮层去玻璃、无阴影、绿幕友好 | overlay 实底（`overlayOpacity` 钳 1、blur 0、saturate 1；钳制时设置页滑杆下方显示 §7.8 回退原因行「主播干净预设下不透明度固定为 1」）；shadow none；可选绿幕底色 `#00b140` **只铺 `body.solo-panel` 与主窗 `body`**——全屏穿透层的 `body` 永远透明（铺色会整屏盖住游戏画面），不进面板 |
| 底图示例 | 演示图片皮肤怎么配 | surface.image.src = `asset:texture-1.jpg`（随包，<300KB，不内联）、mask .6、blur 8；overlay 同图 |
| 自定义（用户槽） | 用户背景图 / 另存的预设 | 与内置同 schema，存 `userData/skins/<slug>/skin.json` + `index.json`（带 version） |

### 7.4 导入导出

导出：设置 → 外观「导出 JSON」→ 主进程 dialog 保存 `<name>.hmskin.json`（当前生效的完整 skin JSON，含 name / schemaVersion）；底图为 `file://` 时改写为相对路径并提示「含图片将打包 ZIP」→ `<name>.hmskin.zip`（`skin.json` + `assets/bg.<ext>`）；`asset:` 引用原样导出不打包（对方安装包自带）。导入：「导入文件…」接受 `.json / .hmskin.json / .hmskin.zip`；主进程解包到 `userData/skins/<slug>/`，校验 schema（≤64KB）与图片（≤8MB、后缀白名单、路径限制 userData），返回 skin 对象；成功后进画廊「我的预设」区；失败 toast err + 校验详情。textarea 支持直接粘贴 JSON，校验通过即预览。回滚：应用任何预设前自动把当前 skin 存到「上一个」槽，画廊首位「恢复上一个」（A；否决 B 的 3s 撤销窗）。

### 7.5 token 映射与注入点

- **共享** `src/renderer/src/shared/skin.ts`：`DEFAULT_SKIN`、`validateSkin(json)`、`deriveSimple(settings) → SkinJson`、`skinToCssVars(skin, host: 'main'|'overlay'|'solo') → Record<'--hm-*', string>`（含 light/dark 成对解析、`-soft/-line/-text` 派生、职业色表、色盲表、对比度兜底、hue 守卫）。映射：`surface.baseColor → --hm-base`、`sidebarColor → --hm-base-sidebar`、`elevatedColor → --hm-base-elevated`、`surfaceRgb → --hm-surface-rgb`、`line → --hm-line`、`text.* → --hm-text / -2 / -3`、`accent.* → --hm-accent / -hover / -soft / -line / -text`、`status.* → --hm-ok / -warn / -err / -info / -sample / -unknown（+ 派生）`、`overlay.* → --hm-surface-rgb（overlay 宿主）/ --hm-row-rgb / --hm-shade-rgb / --hm-glass-blur / --hm-glass-saturate / --hm-chip-bg / --hm-pop-bg / --hm-stage-bg / --hm-mask-bg / --hm-panel-image…`、`shape.* → --hm-radius-*`、`motion.* → --hm-motion-*`、`semantic.classScheme → .panel[data-klass] 的 --klass 表与主窗 .klass-tile`、`semanticScheme → --hm-ok / -err / -sample 三色 + warn 例外`。在用的旧名（`--surface / --accent / --green / --radius-sm …`）由 tokens.css C 段 `var()` 自动跟随，注入器不写旧名；零引用的别名（`--bg / --hm-label / --hm-green …`）已删，见 §2.1「文件与加载」。
- **主窗** `src/renderer/src/skin.ts`：`applySkin(vars)` 逐键 `document.documentElement.style.setProperty`；在 `app.ts` render 循环加 settings 指纹守卫后调用（新增注入点，主窗此前没有）；首屏前从 `localStorage` 读上次 vars 先写（C）；`html[data-base=light]` 由 base 决定，**`html, body { color-scheme: dark }` 字面保留为默认声明，light 时 JS **同时**写 `document.documentElement.style.colorScheme = 'light'` 与 `document.body.style.colorScheme = 'light'`（测试锁的声明对 body 也有效，只写 html 覆盖不到 body）**（B，测试不改）。
- **悬浮层** `overlay.ts:251` 现有 `--panel-alpha` setProperty 旁并排 `applySkin(skinToCssVars(state.settings, solo ? 'solo' : 'overlay'))` + `--overlay-scale`；solo 同路径。
- **设置键**（扁平，`AppSettings / SETTING_SCHEMA / defaultSettings / SETTING_NUM_RANGES` 四处登记；新 `SettingKind`：`'color'`（正则 `^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$`）/ `'enum'`（值表）/ `'path'`（仿 `sanitizeHsPath`，限制 `userData/skins/**` 的 `file://` 或 `asset:<file>` 白名单）/ `'json'`（解析 + 白名单 + 大小）——B）：

| 键 | kind | 默认 / 范围 |
|---|---|---|
| `skinPreset` | str | `'slate'`；校验正则 `^(slate|ink|charcoal-gold|deep-sea|ivory|high-contrast|colorblind|streamer|photo|custom:[a-z0-9-]{1,32})$`（含 `custom:` 前缀故不能是 enum） |
| `skinBase` | enum | `'dark' | 'light'` |
| `skinBgMode` | enum | `'color' | 'image'` |
| `skinBgColor` | color | `'#151517'` |
| `skinBgImage` | path | `''` |
| `skinBgMask` | num | `.55`，**.3–.9**（与 §7.1 UI、§7.6 下限、高级层 `image.mask` 校验同值） |
| `skinBgBlur` | num | `6`，0–20 |
| `skinBgFit` | enum | `'cover' | 'contain' | 'tile'` |
| `skinAccent` | color | `'#3b8de0'` |
| `skinClassScheme` | enum | `'wow' | 'frame'` |
| `skinSemanticScheme` | enum | `'default' | 'deuteranopia' | 'tritanopia' | 'high-contrast'` |
| `skinAdvancedJson` | json | `'{}'`，≤64KB |
| `onboardingDone` | bool | 老用户 migrate → true |
| `onboardingStep` | num | 0–5 |
| `helpLevel` | enum | `'lean' | 'recommended' | 'all'`，老用户 migrate → `'all'` |
| `prevSettingsSnapshot` | json | `'{}'`，≤16KB |
| `overlayHintsSeen` | num | 0–9；**只由主进程经 IPC `overlayHintShown()` 自增**（悬浮层不直写，见 §6.13） |
| `lastSeenVersion` | str | 更新横幅「永久关闭」 |

全部只在主窗写（悬浮层 preload 不放行 `skin*`，只读 `state.settings`）；`overlayHintsSeen` 的例外是「主进程写」而非「悬浮层写」——悬浮层只发无参 IPC `overlayHintShown()`，主进程自增落盘，白名单不变。CSP：`index.html` 与 `overlay.html` 的 `img-src` 追加 `file:`（`data:` 已有；`style-src` 不改）。测试：新增 `skin.test.ts`（`{}` 合法、缺键回默认、未知键忽略、颜色白名单拒绝 `url()`、maskBg alpha 拒绝、schemaVersion 拒绝、对比度兜底、hue 守卫、light alpha 钳 .55）；`settingsSchema.test` 补新 kind 与 `OVERLAY_INPANEL_KEYS`。

### 7.6 图片皮肤规则

「颜色或图片二选一」（`skinBgMode`）。图片只作用于：主窗 `body::before`（`position:fixed; inset:0; background: var(--hm-panel-image) var(--hm-panel-position)/var(--hm-panel-size); filter: blur(var(--hm-panel-blur)); transform: translateZ(0); z:-1`）+ `body::after` 色罩 `rgba(var(--hm-surface-rgb)/var(--hm-panel-mask))`；悬浮层 `.panel::before`（`inset:0`，同图，`opacity: var(--panel-alpha)`）+ `.panel::after` 色罩；solo 窗底。**不作用于** `#card-pop / #hm-tip / .tools-pop / 主播遮罩 / modal / toast`（必须实心）。图片上永远叠色罩，mask 默认 .55、下限 .3（简单层 range、`SETTING_NUM_RANGES.skinBgMask`、高级层 `surface.image.mask / overlay.image.mask` 校验三处同为 .3–.9，低于 .3 钳到 .3 并 warn）；模糊只作用于自己的底图，UI 文案写明「模糊仅作用于底图」，`backdrop-filter` 保留但只是柔化，不承诺游戏画面模糊。`.row` 的 `background-image` 由 JS 写卡图，不碰（C）。加载失败（`Image.onerror` 探测）自动回退纯色并 toast warn「背景图加载失败，已改用纯色」。性能：`will-change: auto`，不做动画。

### 7.7 浅色皮肤局内规则（B 规则集 + A 底衬）

`skinBase=light` 时悬浮层：`--hm-surface-rgb 244 244 248`、`--hm-row-rgb 232 232 238`；JS 钳 `--panel-alpha ≥ .55`（CSS 下限仍字面 .4）；`--hm-text-shadow none`；卡图 tile 上文字用 `--hm-tile-text-bg rgba(0,0,0,.55)` 底衬（名字 padding 0 4 radius 3，仍白字）；gem 数字保持白 + `--hm-gem-text-shadow` 四向 1px `#3a3a3c` 描边；chip / 弹层 / 计数徽章加 1px `rgba(40,30,20,.2)` 边；shade 渐变 `rgba(244,244,248/.98→.06)`；舞台统计条固定深底不变；职业色自动换深化表（§3.1）。预设说明写明「适合独立窗口 / 双屏」。默认与推荐预设都是深色。

### 7.8 校验与回退

- 三层回退顺序：字段非法 → 回该字段默认；对比不足 → 同色相 L±20 → 回默认；`schemaVersion` 高 → 整份拒绝、沿用上次生效。
- 每次回退在设置页外观组显示 `.note.warn` 回退原因行（C），可点「查看详情」展开逐条。
- 「恢复上一个」槽 + 「全部重置外观」ghost；应用失败不落盘（`skinAdvancedJson` 只在 `validateSkin.ok` 时写入）。
- 底图缺失（文件被删）→ `onerror` 回退纯色 + `skinBgMode` 不改，状态页数据组一行 warn「背景图文件缺失」+ `.kv-act`「重新选择」。

---

## 8 组件清单（尺寸 / 状态 / token）

| 组件 | 尺寸与规格 | 状态 | 主要 token |
|---|---|---|---|
| 按钮 `.btn` | 高 32、padding 0 14、**`border-radius: var(--hm-radius-sm)`（6，不是旧名 `--radius-sm` 8）**、13/500、gap 6（图标 16）；icon-only 28 / 24（悬浮层 20）；**结构**：`<svg class="ic">` + `<span data-i18n>`，`data-i18n` 永不挂在 `<button>` 本体（§2.4 按钮结构） | primary（底 `--hm-accent-fill` 字 `#fff`；hover `--hm-accent-fill-hover`；active `--hm-accent-fill-active`——三档白字都 ≥4.5:1）/ secondary（底 surface-1 + 1px line；hover surface-hover；active surface-active）/ ghost（无底无边 text-2；hover surface-hover 字 text）/ danger（ghost 变体字 err-text + 1px err-line；hover err-soft）/ disabled .45 / loading（`i-loading` + disabled 保宽）/ focus-visible 2px accent outline offset 2 / toggle（secondary + `aria-pressed` + accent-soft 底 accent-text 字） | `--hm-accent* / --hm-surface-* / --hm-err*` |
| 文本输入 / textarea | 高 32（textarea min 72）、padding 0 10、radius 6、底 surface-3、1px line、13 text、placeholder text-3 | hover line-strong / focus 1px accent + `0 0 0 3px accent-soft` / disabled .45 / invalid 1px err + `.form-msg.err` / readonly 透明 + 虚线 / search 前缀 `i-search` + 右 `i-close` / password 右 `i-eye` 兄弟按钮 + 已设置态 / hotkey 捕获态 1px accent + placeholder | `--hm-surface-3 / --hm-line* / --hm-accent*` |
| select | 高 32、radius 6、底 surface-3、1px line、右 `i-chevron-down` 12 text-3（data-URI mask）、option 底 `--hm-base-elevated` | 同输入；（`.seg-like` 计数器矩阵着色未落地，已删）always 字 accent-text / never 字 text-3 | 同上 |
| 开关 `.switch` | 轨 36×20 radius 999 底 `rgba(120,120,128,.36)`、knob 16 白 shadow-1 | on 轨 accent / disabled .45 / focus-visible 轨外 2px accent / 右侧 16px 保存点 | `--hm-accent / --hm-shadow-1` |
| 滑杆 `.range-wrap` | 轨 4px radius 2 底 `rgba(255,255,255,.14)`、已填 accent（linear-gradient 按 value）、thumb 16 白 1px line-strong shadow-1；右值 42px 12 tabular text-2 | hover thumb 18 / focus-visible thumb 外 3px accent-soft / disabled .45 | `--hm-accent` |
| 分段 `.seg` | 容器 32 radius 6 底 surface-3 padding 2；项 padding 0 12 13/500 text-2 radius 4 | 选中底 `--hm-base-elevated` 字 text shadow-1 / focus-visible | 用于 精简 / 推荐 / 全部、纯色 / 图片、深 / 浅、卡组库导航 |
| 卡片 `.card` | 底 surface-1、1px line、radius 12、padding 16 18、**无阴影**；h2 15/600 + `.card-tools`；卡内不嵌套卡片，二级只用 hairline + h3（D） | `.is-sticky` 右列 | `--hm-surface-1 / --hm-line` |
| 指标卡 `.metric` | min-width 160、padding 14 16、底 surface-1、1px line、radius 12；label 11/400 text-3 上、value 32/700 `--hm-font-num` tabular、副行 12 text-2 + 形状；`.mini` 20/600 | 空值「—」text-3 / 骨架 / 只在有语义时上色 | `--hm-wr-* / --hm-ok / --hm-err` |
| 表格 `.table` | 100% collapse 13；th 11/500 text-2 padding 8 10 上下 1px line-strong sticky top；td padding 8 10 下 1px line；行 36 | hover surface-hover / 战绩行 `tr.match-row:focus-visible > td` inset 2px accent（上下每格、左右只画首尾格；行在横向滚动容器里，outline 会被裁，2026-09-23 D1-21）/ 展开行底 surface-1 radius 8 / 空态 td `.note` / 横向溢出容器 `overflow-x:auto` | |
| 条形统计 `.bar-stats` | 行 24 grid 72px 1fr 64px；label 12 text-2 + `.klass-tile` 16；track 6 radius 4 底 `--hm-track`；fill wr 三色；text 11 tabular 右 + 形状 | 空 `.note` | `--hm-wr-*` |
| 图表 | 柱 radius 2 gap 6、底轴 1px line-strong、网格 `--hm-grid`、标签 11 text-3、图例 8px 方块 + 11 文字、hover `data-tip`；颜色只用 accent（数量）、ok / tie / err（构成）；折线 stroke 2 accent + area 12%；无 3D / 渐变 / 阴影 / 纹理 | 空态 `.note` / 骨架 | |
| 徽章 `.badge` | 18 高 radius 4 padding 0 6 11/600；状态 `-soft` 底 + `-text` 字；≤4 字 | ok / warn / err / info / sample / unknown（「实验」「示例」「重抽中」「进行中」「推荐」「样本少」） | 六态 token |
| 胶囊 `.pill` | radius 999；W-L / 连胜 / ×N / foot-pill / hud-pill | | |
| chip `.chip` | 20 高 radius 4 底 `--hm-base-elevated` 1px line 11/500 text-2；`.sub-chip`（悬浮层）.81em | active accent-soft / disabled | |
| 职业 tile `.klass-tile` | 24 / 20 / 16 正方 radius 6 底 klass-soft 1px klass-line + 12px 职业图标（无图标则纯色） | | `--klass*` |
| 宝石 `.gem` | 主窗 28 / 悬浮层 24 / 弹层 22；稀有度渐变 + 数字 700 白 + gem-text-shadow；品质 2px 内圈；传说 6px 星；费用变化数字换色 + 6px 角标；unknown ? + dashed | | `--hm-gem-* / --hm-q-* / --hm-cost-*` |
| 卡牌行 `.row / .hm-cardrow / .pop-rel-row` | §6.3 | hover / linked / best / excluded / depleted / mull / secret-known | |
| 计数器徽章 `.counter-badge` | 18 高 radius 4 底 chip-bg 1px line；label .77em/500、val .885em/700 | neutral / 有语义 ▲▼ / `+N` 溢出 / hover 文字模式 | `--tone-text` |
| 手牌 chip `.hand-chip / .hand-chip-arc` | 22×22 方 radius 4 / 25 圆；底 `rgba(surface/.9)` 1px line；数字 .885em/700；角标 10–12 | known / derived / created / buffed / gift / forged / stolen / age-old / hover 1px accent 外环 | |
| Tooltip `#hm-tip`（主窗）/ `#card-pop .pop-text`（悬浮层） | §6.10；三模板（文本 / 键值表 key 11 text-3 左 value 12 tabular 右 / 图例列表 14px 图标 + 文字）；350ms 延迟、160ms 淡入、pointer-events none | | `--hm-pop-bg / --hm-shadow-pop` |
| Modal `<dialog class="hm-modal">` | 420 宽 radius 12 底 base-elevated 1px line-strong shadow-pop、`::backdrop rgba(0,0,0,.5)`；标题 15/600、正文 13 text-2、按钮右对齐；取消默认聚焦 | danger 主按钮红 / Esc / 点遮罩 / 焦点返回 | |
| Toast `#toast-host` | 右下 fixed 16；320×≥44 radius 8 底 base-elevated 1px line-strong shadow-2；图标 20 + 文字 13 + action accent-text；无左色条 | ok / info 4s、warn 6s、err 常驻可关；hover 暂停；≤3 条；aria-live | |
| 横幅 `.banner` | 高 44、padding 0 16、左 20 图标、文字 13、右按钮组、`-soft` 底 + 下 1px `-line` | fatal err 常驻 / clipboard info（成功变 ok 1.6s）/ update info 可永久关 | |
| 备注 `.note` / `.hint` | 12 text-2（`.note` 带 16 图标：info / warn / err / sample / unknown）上边距 8；`.hint` 纯文字 text-3；不再用 `.hint.ok` 绿字表达成功 | | |
| 空态 `.empty-state` | 居中 padding 36 16；图标 32 text-3；标题 14/600；说明 12 text-2（说明体）；≤2 动作按钮；inline 版单行 `i-info-f` + 12 | `.err` 变体 `i-err-f` + 重试 | |
| 加载态 | `.skel`（`--hm-skel` radius 4，不动画）、`.skel-row`（34px 行含 gem 方块 + 名条）、按钮 loading、表格 `.is-loading` 5 行、悬浮层灰条 + `i-loading` | | |
| 分区标题 `.sep`（悬浮层 A/B/C）/ `.section-title`（主窗 13/600 text-2 上 24 下 8） | 折叠 chevron 12px `i-chevron-right → -down` 旋转 90° 120ms | | |
| 菜单 / 弹出 `.menu / .tools-pop` | radius 8 底 pop-bg 1px line-strong shadow-2 padding 4；项 28 高 radius 4 13 text | hover surface-hover / danger 项 err-text；悬浮层 `.tools-pop` 在 `.panel` 内 | |
| 就绪旅程 `#onboard-card` | §5.2；行 40；序号圆 20 | 未完成 / 完成 / 出错 / 折叠行 32 | |
| 拖拽 / 拉伸把手 | `i-drag` 16 text-3（hover text）；`.resize-grip` 16×16 `i-resize` .35 / hover 1 / active accent；cursor grab / grabbing / nwse-resize | | |
| 数据形状 `.shape` | 8px `::after` 字形 ▲ ▼ ● ? ○，随语义 token 上色，紧跟数字后 2px | | 六态 token |

---

## 9 落地路径

### 9.1 第 0 步 · 基线（M1 前置，2 天）

- 新建 `src/renderer/styles/tokens.css`（§2.1 三段），`index.html` / `overlay.html` 首先引入；`main.css:1-24` 与 `overlay.css:6-45` 的 `:root` 值改为 `var(--hm-*)`（**名不变**）。
- 新建 `src/renderer/icons.svg` 68 枚 + 构建脚本插入两 html（或手写 `<svg hidden>`）。
- `BrowserWindow.backgroundColor` 改 `#151517`（两处）。
- 测试：新增 `tokens.test.ts`（grep 断言两份 css 不再含 `#23242b / #16161a / #1c1c22 / rgba(28,28,30 / rgba(10,132,255 / #8cc4ff / #9cc7ff / #7ab8ff / rgba(8,10,16` 与 `font-size:\s*\d+px` 于 overlay.css；断言 `--hm-glass` 含字面 `.4)`；断言 `.btn {` 块含 `border-radius: var(--hm-radius-sm)` 且不含 `var(--radius-sm)`——过渡期 6 / 8 错位高风险点）；`renderShellFixes` 现有字面锁全部不动；修 `npm test` 门禁「零匹配静默全绿」（在本次改测试文件时加计数断言——A）。

### 9.2 三档清单

**第 1 档 · 只改 CSS（约 60% 视觉收益，零 DOM / TS 变更）**
- 主窗：组件规范重写 `.nav-btn / .btn / input / select / .switch / range / .card / .table / .bar-stats / .deck-row / .card-row / .pop-rel-row`（`.card-row` 六条字面声明与 `:hover / :focus-visible` 原样保留；`.matches-filters input[type='search']` 三条保留）；`.kv` 状态图标 `:has()` + mask；`.st-group` / `.dep-*` 联动 `:has()`；字符箭头 ▸▾▶ ✎ `::before` mask；页头 sticky 玻璃；`.tab` 1240 + `@container` 两列；`.form-msg / .note / .empty-state` 规范；`h1` 毛玻璃 `rgba(28,28,30)` → `--hm-base-elevated`；select option `#1c1c22` → `--hm-base-elevated`。
- 悬浮层：`overlay.css` 全量令牌化（38 处 px → em + 兜底公式、17 处 text-shadow → token、字面 accent / 金色 / 圆角归档、`#23242b` → `--hm-row-bg`、shade 用 `--hm-shade-rgb`、gem 渐变单点定义、`.panel-hp / .panel-footer / 弧形条` 重复规则去重）；`.sep` 三级样式（通过现有 class `.mull-head / .draw-stats-head / .effects-head / .grave-head …` 映射，不需新 class）；body 区块顺序 flex `order`；语义编码收敛（删除 >10 种 border 规则，改 inset / 左缘线 / marks）；`.hand-chip` 修饰类改角标（`.derived / .forged / .buffed` 无 box-shadow）；`.bg-tier` 星先保留字符仅换色；solo 底色；舞台 stat 网格；`.resize-grip`；hud-pill hp<15 用 `[data-hp-low]`（需 TS 写属性，第一档先按现有 class）。
- 验收：`npm test` 全绿；四种 `?panel` 与 820 / 1000 宽截图对照；**0.4 透明度截图对照**（无「一块不透明」露出）。

**第 2 档 · 加节点 / 包裹层（不改 id、不改 i18n 键集合以外的东西；新键 zh/en 成对）**
- `index.html`：`#banner-stack`；每页 `.page-head` + `.page-tools`；状态页 `.st-group` ×4、`.status-hero`、`#onboard-card`、`.metric-strip`、`.kv-act` 插槽；战绩页 `.filter-bar`（含 `#btn-filter-more`）、`.metric-row`（`#winrate / #matches-streak` 移入——移动不改 id；`#matches-cap` 按 §5.5 移到表卡 header 右侧 11px，不进指标卡）、趋势图例 / 轴；卡组库 `.seg` 导航 + 两列容器；设置页 `.settings-nav`、外观组骨架（新 id `#set-skin-*`、`#btn-skin-*`）、三滑杆 DOM 移入、计数器五小节、密钥 `i-eye` 兄弟按钮、`.dep-*` 类、悬浮层组「图例与说明」静态面板、系统组「引导」小节；`#toast-host`、`#hm-tip`、`<dialog class="hm-modal">`；`#health-pill / .readiness`、`#btn-lang-quick`。
- `overlay.html`：每个 `.panel` header 内 `.panel-tools`（4 枚，初始 hidden）、`.alert-line`、`.waiting-card`、`.coach`、`.bg-combat-block` 比例条节点、`.counter-more`。
- 新文案登记（§10）；图标一律兄弟节点。**受影响按钮清单（`data-i18n` 由 `<button>` 移入 `<span>`）**：`#btn-preview`（render 写 span）、`#btn-refresh-cards`、`#btn-open-logs`、`#btn-import`、`#btn-clear-manual`、`#btn-import-opp`、`#btn-clear-opp`、`#btn-decklib-add`、`#btn-decklib-save-current`、`#btn-decklib-retry`、`#btn-builder-encode / -save / -copy / -clear`、`#btn-export-csv`、`#btn-backup`、`#btn-share-image`、`#btn-clear-matches`、`#btn-matches-more`、`#btn-http-overlay-copy`、`#btn-http-overlay-rotate`、`#btn-reset-overlay`、`#fatal-banner-dismiss`、`#clipboard-import`、`#clipboard-dismiss`、明细行「导入对手已用牌」；对应 TS 写入点（`flashStatusButton / flashElementText / #btn-preview 切换 / importOppDeck 成功态 / http-overlay-copy 已复制`）改写 `btn.querySelector('span') ?? btn`（第 3 档 ②，随 toast 一起）。
- 测试：`renderShellFixes` 对 `.panel` 白名单的断言不变（新元素都在 `.panel` 内）；新增 DOM 结构测试「`[data-i18n]` 节点无子元素」（覆盖上述全部按钮）「i18n 键集合 zh/en 一致且含新键，期望键数 = §10 表合计（常量写死，改表必须同步改常量）」。

**第 3 档 · 改 TS（按收益排序，每项独立可发布，各带回退开关）**

| # | 项 | 文件 | 回退开关 |
|---|---|---|---|
| ① | 皮肤系统：`shared/skin.ts` + `renderer/skin.ts` + overlay.ts 注入 + 18 个设置键登记 + 新 `SettingKind` ×4 + 主进程 `pickSkinImage`（复制到 userData）/ 导入导出 IPC + CSP `img-src file:` + `settingsMigrate`（`onboardingDone / helpLevel`） | main / renderer / shared | `skin.enabled=false` → 不注入 |
| ② | `ui/toast.ts` + `ui/modal.ts` 替换 `flash*`（保留降级）与 `confirm() / showMessageBox` 5 处 | renderer | `useLegacyFeedback` |
| ③ | `ui/tip.ts`（主窗 `data-tip` 委托三模板）+ `cardPop.ts` 文字模式（无 cardId 锚点、`.pop-text`、`.pop-tip`）+ **94 处** `.title =` 增量改「同时写 `data-tip`」（按文件分批：`app.ts / appStatus / appMatches / appArena / appDeck / cardRow.ts / overlayHud.ts / opp.ts / deck.ts / bg.ts / counters`） | renderer | `legacyTooltips`（只写 title） |
| ④ | 状态页：`.status-hero` / `#health-pill` / `#onboard-card` 五步推导 + `helpLevel` 预设写入 + `prevSettingsSnapshot` + 「恢复上次设置」+ `.kv-act` 动作 + `setV` 追加 `<svg>` | renderer | `onboardingDone=true` 即不显示 |
| ⑤ | `appMatches`：`#winrate` 拆大数 + 副行、筛选「更多 / 清除」、加载态、明细三列、图表轴 / 图例 / 段位标注 | renderer | `useLegacyMatches` |
| ⑥ | `appDeck.ts:84-128` 元信息 chip 化；`renderBarStats` 写 `data-klass`；`appArena` 赛季四格拆段、三选一 44px 双行 | renderer | `useLegacyMeta` |
| ⑦ | 悬浮层：`shared/overlay.ts` 区块顺序重排 + 四场景默认集「只增不减」判定；副标题 chip 化（`deck.ts / opp.ts`）；告警合并 `.alert-line`；session recap 写 footer 胶囊；`.chip-label / .bg-tier / collapseChevron` 改 `<svg>`；战棋结果三色条 + 三大数；`body[data-phase=waiting]`；hud-pill `data-hp-low`；计数器 `+N` 折叠；`--overlay-scale` 注入 | renderer | `useLegacyOverlayLayout` |
| ⑧ | `.panel-tools` 写入：`OVERLAY_INPANEL_KEYS` 显式白名单 + `preload-overlay` + 主进程 sanitize + IPC `focusMain('settings', id)` + IPC `overlayHintShown()`（主进程自增 `overlayHintsSeen`）+ IPC `notifyMain(kind, key)`（锁定穿透的次要 toast，§6.1 工具 3）+ 测试 | main / renderer | 白名单为空 → 全部深链；`overlayHintShown` 失败 → coach 行退化为会话内计数 |
| ⑨ | 热键捕获框、密钥已设置态、`hsPath` 失败原因、依赖 `disabled` 属性、设置搜索别名 + 「本版本新增」过滤、更新横幅 `lastSeenVersion` | renderer | — |
| ⑩ | `share.ts` 从 computed style 读色 | renderer | — |

### 9.3 里程碑与工作量（单人前端，估算含测试）

| 里程碑 | 内容 | 工期 | 可发布物 |
|---|---|---|---|
| M1 | 第 0 步 + 第 1 档主窗 + 图标 sprite 68 枚（含手绘 2.5 天） | 1.5 周 | 「视觉刷新」 |
| M2 | 第 1 档悬浮层 + 第 2 档 overlay 节点 + ⑦ 中的 CSS 可达部分 + 0.4 透明度对照 | 1.5 周 | 「悬浮层收敛」 |
| M3 | ① 皮肤系统 + 外观组 + 画廊 + 9 预设 + 导入导出 + `skin.test.ts` | 2 周 | 「换肤」 |
| M4 | ② ③ ④ 反馈 / tooltip（94 处分 4 批）/ 引导 + 约 220 条新文案 zh/en（含 en 溢出预审） | 2.5 周 | 「引导与反馈」 |
| M5 | ⑤ ⑥ ⑦ ⑧ ⑨ ⑩ 页面级重排 + in-panel 控制 + 白名单评审 | 1.5 周 | 「完成」 |
| 合计 | | 9 周 | 每个里程碑带回退开关与截图对照 |

（A 原估 5.5 周；按 94 处 title、68 枚图标、约 220 条文案、新 SettingKind 与 migrate 重估。）

### 9.4 测试锁处理

- **保留不动**：全部 `#st-*`、`#set-*[data-setting]`（含 `data-setting=obsAllowRemote`）、`#btn-*`、`#match-filter-*`、`section#tab-*`、`.nav-btn[data-tab]`、消息槽（`#import-msg / #decklib-msg / #builder-msg / #matches-io-msg / #clear-matches-msg`）、空态与横幅 id、悬浮层 `#*-panel/-title/-sub/-hp/-body/-counters/-footer`、`#turn-line`、`#hand-marks*`、`#arena-draft-*`、`#streamer-mask*`、`#card-pop`、`.row` 结构、`.hand-chip.*` 语义类、`body.solo-panel`、`OVERLAY_IGNORE_CLOSEST_SEL`（含 `.panel / .arena-draft-handle / .pop-pin-hint`）。
- **字面声明保留**（B 清单 + 本次复核）：`#builder-results .card-row, #builder-list .card-row {` 六条 + `:hover` + `:focus-visible`；`.matches-filters input[type='search'] {` 三条；`input[type='search']:focus,\nselect:focus {` 选择器组；`html,\nbody { … color-scheme: dark; }`；`body.solo-panel .panel {` 三条 + `.panel-header { -webkit-app-region: drag }`；`.hand-marks-arc .hand-chip-arc` 的 `transform: translateX(-50%) scale(var(--arc-scale, 1))`；`.arena-draft-stage {` 无 `max-width` / 无 `transform:` / 含 `pointer-events: none;` + `.arena-draft-handle { pointer-events: auto }`；`.bg-place-wall { height: 60px }` + `.col i { flex-shrink: 0 }`；`.panel-title { min-width: 0 }`；`.hand-chip.derived / .forged / .buffed` 无 `box-shadow`；`.row.gift` 选择器存在。
- **需同步改的测试**：`settingsSchema.test`（新 kind、新键、`OVERLAY_INPANEL_KEYS` 三键放行 + 其余拒绝——`overlayHintsSeen` 明确列在「拒绝」侧，并加一条「`overlayHintShown()` IPC 使主进程自增且上限 9」断言）；i18n 键集合测试（新键成对）；新增 `skin.test.ts / tokens.test.ts / dom-i18n.test.ts`；`overlayPolicy.test` **不改**（不动显隐策略）。
- 移动节点（指标卡、分组包裹、三滑杆）只改父级，`querySelector` 仍命中；`assertDataSettingsKnown` 因键扁平不受影响。
- 新增 id 前缀约定：`#set-skin-*`、`#btn-skin-*`、`#hm-tip`、`#toast-host`、`#onboard-card`、`#health-pill`、`#btn-filter-more`、`#btn-lang-quick`。

### 9.5 回退开关总表

`skin.enabled`、`useLegacyFeedback`、`legacyTooltips`、`useLegacyMatches`、`useLegacyMeta`、`useLegacyOverlayLayout`、`INPANEL_SCALE`（overlayScale 放行）、`useLegacyTiles`（第 1 档 CSS 整体切回旧 :root 值——通过 `html[data-legacy]` 选择器）；均为构建期常量或 `localStorage` 开关，不进 AppSettings。

---

## 10 文案与术语

采用简报 §9 全部规则：第二人称「对手」；第一人称「我方」（标题可「我的卡组」）；页签与页头同名；「云端数据」「内存侧车」「场均名次 / 前四率 / 第一率」「段位」；不确定性分级 推算（规则）/ 估算（模型）/ 疑似（模式匹配）+ 样本量；示例统一「示例」；全角括号；数字与汉字间半角空格；「 / 」带空格；范围「–」；胜负「W-L」；HUD 行内标签 ≤6 字、徽章 ≤4 字、说明进 tooltip 面板；设置项 label ≤12 字 + hint ≤40 字；破坏性动作 danger + 二次确认。补充：空态一律说明体（删「去打一局吧！」）；术语统一表：对局记录→战绩；夺冠率 / 吃鸡→第一率；战棋分→段位；联网拉取环境统计 / 云统计 / 云端胜率→云端数据；衍生 / 生成 / 获得→「生成」（卡牌由效果产生）/「获得」（进入手牌 / 牌库）；阵亡 / 死亡 / 已亡→阵亡；打出 / 使用 / 出牌→打出；胜利→胜；备注 / 笔记→笔记；关闭 / 忽略 / 取消→关闭（横幅）/ 取消（对话框）；检测 / 探测→检测。例外（IR-E2-02）：`matches.barLine`「{w}-{l} ({rate}%)」这类窄列里的紧凑数字徽章改用半角括号、与英文同形——四宫格 76px 数值列放不下全角括号（「（100%）」比「(100%)」宽约一个字符），全角括号规则只适用于正文说明。

**长文案处理**（16 条 >30 字）：`overlay.oppHoldChance`（37）/ `oppDrawHoldChance`（41）→ `#card-pop` 键值表两行；`handLegend`（37）/ `oppHandLegend`（47）→ 图例列表；`bg.simNotePro`（50）→ 战棋标题右 `--hm-text-3`「Firestone 引擎 · 8000 次」+ 详情进文字模式；`turnBudgetTip`（35）→ 时钟 `data-tip`；`settings.clearMatchesHint`（218）→ 3 行 + 折叠；`streamerModeHint`（126）→ 3 条 hint；`settings.hint` → 4 条分归各组。**孤儿键启用**：`overlay.turnRope`（rope 段时钟 `data-tip`）、`overlay.matchClock`（对局时钟 `data-tip`）、`settings.saving`（保存点）。**删除文案**：奥秘「右键查看」。**`#overlay-fatal`**：沿用 `overlay.fatalBoot / fatalUnhandled`，样式改 `.banner.err` token 化（z `--z-fatal`）。

**新增文案键清单（zh-CN / en-US 成对，本节合计 239 键；`domI18n.test.ts` 校验的是语言包总量，当前 `EXPECTED_I18N_KEYS = 1389`，改表必须同步核验总量；en 列给每组最长者，820 宽下按 en 值预审溢出）**

| 前缀 | 数 | 键 | en（最长者示例） |
|---|---|---|---|
| `nav.` / `*.title` | 0 | 值统一（不新增键） | — |
| `onboard.` | 24 | `title`「五步开始」、`step.hsPath / logConfig / cards / preview / helpLevel`（5）、`hint.hsPath / logConfig / logConfigChanged / cards / preview`（5）、`act.manualPath / restarted / preview`（3）、`dismiss`「不再显示」、`done`「已就绪 · 重看引导」、`reshow`「重新显示引导」、`restorePrev`「恢复上次设置」、`helpLevel.lean / recommended / all`（3）、`helpLevel.leanDesc / recommendedDesc / allDesc`（3） | `hint.logConfigChanged` = "Log config written · restart Hearthstone to apply" |
| `status.` | 13 | `hero.ok / warn / err`（3）、`group.game / data / integrations / system`（4）、`attention`「{n} 项注意」、`normal`「正常」、`health.ok`「运行正常」、`health.pending`「{n} 项待处理」、`health.err`「未找到炉石」、`health.errors`「{n} 项错误」、`hero.errRow` / `hero.errRows`「（共 {n} 项错误 · ）{row}：{reason}」（2026-09-24 IR2-E-01 改为计数前置，FIX-r5f `fe390354`：原「{row}：{reason}（· 共 {n} 项错误）」在结论条被截断时会先丢计数）、`readiness`「就绪 {n} / 5」 | `hero.err` = "Hearthstone not found — set the install folder in Settings" |
| `act.` | 8 | `restarted`「我已重启」、`manualPath`「手动指定」、`fillPassword`「去填密码」、`goSettings`「去设置」、`enable`「去开启」、`retry`「重试」、`openBackup`「打开备份目录」、`why`「了解原因」 | `openBackup` = "Open backup folder" |
| `tools.` | 14 | `adjust / blocks / lock / legend / opacity / fontSize / scale / pinHeight / resetPos / moreSettings / showBlocks`（11）、`lockedToast`「已锁定（鼠标穿透）· 按住 Alt 可临时查看说明 · 在托盘菜单「锁定鼠标穿透」或主窗解锁」、`lockHint`「锁定后鼠标穿透悬浮层、工具条隐藏；按住 Alt 把指针移到面板上可临时查看说明、滚动列表。解锁在托盘菜单或主窗；再点一次锁定」、`backToOverlay`「回到叠加层」 | `lockedToast` = "Locked (click-through) · hold Alt to peek at details · unlock from the tray menu or the main window" |
| `legend.` | 17 | `title`、`ch1 … ch5`（5）、`mark.created / gift / forged / stolen / buffed / linked`（6）、`shape.good / bad / neutral / unknown / sample`（5） | `ch4` = "Faded row = used up / excluded / seen" |
| `skin.` | 61 | `group`「外观」、`presets`、`preset.<id>.name` ×9 + `preset.<id>.desc` ×9（slate / ink / charcoalGold / deepSea / ivory / highContrast / colorblind / streamer / photo）、`base / bgMode / color / image / pick / remove / mask / maskLow / blur / fit / accent / classScheme / semanticScheme / advanced / validate / format / import / export / generate / clear / resetAll / saveAsPreset / restorePrev`（23）、`msg.ok / msg.err / msg.warn`（3）、`fallbackReason`、`imageFailed`「背景图加载失败，已改用纯色」、`imageMissing`「背景图文件缺失」、`tooBig / badExt / empty`（图片选择三类失败）、`reselect`「重新选择」、`blurNote`「模糊仅作用于底图」、`lightMinAlpha`「浅色下最低 .55」、`opacityClamped`「主播干净预设下不透明度固定为 1」、`hueGuard`「强调色与状态色过近，已改用 {c}」、`contrastFixed`「已自动提亮 {n} 个颜色」、`contrastFallback`「已回退：对比不足」、`zipHint`「含图片将打包 ZIP」、`v1SemanticOnly`「v1 语义层只接受 scheme」 | `preset.ivory.desc` = "Light base; light-glass overlay, best for a solo window or a second screen" |
| `toast.` | 12 | `imported / saved / exported / backedUp / shared / copied / cleared / loadMoreFailed / settingFailed / locked / imageFailed / undo` | `loadMoreFailed` = "Couldn't load older records" |
| `modal.` | 13 | `clearDeck / clearOppDeck / resetLayout / clearMatches / rotateToken` 各 `.title` + `.body`（10）、`confirm / cancel / danger`（3） | `clearMatches.body` = "This deletes every match record. A backup is written first; see Data › Backup & restore." |
| `waiting.` | 9 | `title`「等待对局」、`running`、`notRunning`、`coach1 / coach2 / coach3`（3）、`openSettings`、`noDeck`「未检测到卡组」、`noDeckCoach`「在主窗粘贴卡组码」 | `coach2` = "Hover a card for the big image, Ctrl to pin" |
| `matches.` | 10 | `filterMore`「更多筛选 · {n}」、`filterMoreIdle`「更多筛选」、`clearFilters`、`metric.winrate / games / streak / bgAvg`（4）、`empty.filtered`「没有符合筛选条件的对局」、`empty.none`「还没有对局记录」、`empty.noneDesc`「开一局后自动出现」 | `empty.filtered` = "No matches fit the current filters" |
| `deck.` | 6 | `empty.title`「尚未检测到卡组」、`empty.desc`、`empty.paste`「粘贴卡组码」、`matchupTitle`「本套对阵」、`matchupSample`「样本 {n} 场」、`unreliable`「抽牌概率不可靠 · 卡组与手牌不一致」 | `unreliable` = "Draw odds unreliable · deck and hand disagree" |
| `decklib.` | 2 | `empty`「卡组库为空」、`emptyDesc` | `emptyDesc` = "Add a deck code or save the current deck" |
| `arena.` | 3 | `empty`「还没有竞技场轮抽记录」、`emptyDesc`「开始选秀后自动记录」、`loadMoreRuns`「加载更早轮次」（>50 轮次，`arena.showMore` 键保留为别名） | `empty` = "No Arena draft records yet" |
| `overlay.` | 6 | `bgIoSolo`「复制 / 粘贴需独立窗口」、`bgEngine`「Firestone 引擎 · {n} 次」、`resultW`「胜 W」、`resultL`「负 L」（色盲安全）、`today`「今日」、`tierUp`「升本：T{tier} · 回合 {turn}」 | `bgIoSolo` = "Copy / paste needs the solo window" |
| `bg.simUnsupportedShort.` | 7 | `duo / trinket / dark-gift / mega-windfury / anomaly / unknown / unsupported`（HUD 短原因，完整说明仍用 `bg.simUnsupported.*`） | `mega-windfury` = "Mega-Windfury" |
| `rank.` | 5 | `bronze / silver / gold / platinum / diamond`（普通段位折线末点标签） | `platinum` = "Platinum" |
| `state.` | 8 | `sample`「示例」、`lowSample`「样本少」、`sampleN`「样本 {n}」、`estimate`「估算 · {n}」、`suspect`「疑似 · {name} {p}%」、`unreliable`「不可靠 · {why}」、`unsupported`「不支持 · {why}」、`statsFailed`「统计失败」 | `suspect` = "Likely · {name} {p}%" |
| `settings.` | 21 | `group.appearance / group.counters / group.guide`（3）、`newInVersion`「本版本新增」、`movedToAppearance`「不透明度 / 缩放 / 字号已移到外观组」、`hotkeyCapture`「按下组合键…」、`hotkeyClear`「清除」、`secretSet`「已设置」、`hsPathInvalid`「仅支持本地盘符绝对路径（如 D:\Hearthstone）」、`restoreHint`「查看恢复说明」、`changedN`「已改动 {n} 项」、`streamerModeHint1 / 2 / 3`（3，拆自 126 字）、`clearMatchesHint1 / 2 / 3`（3，拆自 218 字）、`hint1 / 2 / 3 / 4`（4，拆自 `settings.hint`） | `movedToAppearance` = "Opacity, scale and font size moved to Appearance" |
| **合计** | **239** | | |

现有键值改动（不计入新增）：锁定语义三处按 D-12 改写（2026-09-23 WP-3A）——`status.overlay.locked`「已锁定（鼠标穿透，工具条隐藏；按住 Alt 临时交互）」（兼作 UX-3 锁定角标的说明）、`settings.clickThrough`「锁定悬浮层（鼠标穿透，按住 Alt 临时交互）」；`settings.extraWindowsHint` 按分窗行为改写（「开启后按对局模式把面板拆到独立窗口（构筑：我方卡组 / 对手；战棋；竞技场选秀），适合副屏；游戏画面上仍保留留牌 / 选秀评分、对手手牌标记与奥秘提示。」）；`status.title` 等页头与 nav 同名；`overlay.secretHint` 删「右键」；`settings.bgMmrHint / arenaTimeSliceHint` 归为 `#set-bg-time / #set-arena-time` 的 hint；`arena.showMore` 作 `arena.loadMoreRuns` 别名。

---

## 11 风险与开放问题

1. **`overlayScale` 是否放行给就地工具条**（开放）：三键白名单已达成一致；scale 影响窗口几何，主进程需在 sanitize 后触发 `fitBodiesZoom`。默认不放行（`INPANEL_SCALE=false`），M5 安全评审后决定。
2. **`.row-bar` 概率长度条**（开放，v2）：局内评审建议、美学评审否决、落地评审指出是 TS 档指纹改动。v1 不做；v2 以 `overlay.rowBar` 高级层开关试验，只用 `--hm-accent-line`。
3. **通用感风险**：中性灰 + 单一蓝仍可能像通用工具。对策：三母题（职业色带 / 稀有度宝石 / 卡图 tile）出现在每个界面；「炭金 / 深海」预设提供温度；不靠装饰补。
4. **边框编码收敛的老用户习惯**：gift / forged / stolen 边框色变 marks 单色图标；若实测反对，高级层 v2 开放 `overlay.markTint:true` 各配一色（默认关）。
5. **`--hm-surface-rgb` 化改写漏改**：任何一处漏改会在 0.4 时露出不透明块。缓解：`tokens.test.ts` grep 断言 + 0.4 截图对照列入 M2 验收。
6. **色盲方案下 accent 与 good 同为蓝**（deuteranopia）：靠位置通道 + ▲ 形状区分；若用户反馈混淆，方案内追加 accent 备选 青绿 `#2fa3a0`（与 deuteranopia good 32°、sample 79°，过 §2.1.3 守卫；原候选紫 `#9a7fd0` 与 sample 撞色，废弃）（开放）。
7. **锁定穿透态信息可达性**：54 条计数器说明、12 项三选一指标在锁定态只剩主窗静态图例与 more 档渲染——这是穿透窗物理限制，文档明示。
8. **`:has()` / `color-mix()`** 依赖 Chromium ≥105 / 111，当前 Electron 满足；降级 Electron 需 JS 联动回退。
9. **浅色皮肤局内可读性**：底衬 + 描边 + alpha ≥.55 比深色更遮挡画面；预设说明明示「适合独立窗口 / 双屏」；默认与推荐都是深色。
10. **首启信息量三档改写既有设置**：只在 `onboardingDone=false` 首次；老用户 migrate 为 `all`；`prevSettingsSnapshot` 可回滚。
11. **title 迁移 94 处**分四批，每批带「可见面最短表达」检查表；分批期间 title 与 `data-tip` 并存，solo 窗体验不变。
12. **`.tools-pop` 与 `contain:paint`**：弹出层在 `.panel` 内绝对定位，靠近面板底部时被裁切——规定 `.tools-pop` 固定锚在 header 下方（top 44）向下展开，最大高 `min(240px, 60%)`，面板高 <300 时改为向内滚动。
13. **自动取色 / 强调色跟随图片**（B）：整套主进程新功能，未计费，列为 v2 候选。
14. **图标 68 枚手绘质量**：M1 内 2.5 天；若不足，先用 24 枚核心（导航 6 + 状态 7 + 动作 11），其余 CSS mask 过渡。
15. **主窗无现成注入点**：`app.ts` render 循环加指纹守卫是新增路径；配合 localStorage 预写避免首屏闪色，需在 M3 验收「换肤后重启无闪色」。
16. **`#opp-panel` 空心职业点在 0.7 缩放下**：8px 环变 5.6px；补偿是 header 文字「对手」恒在且 `.turn-who` 同用空心圆；若仍难辨，开放 `overlay.oppRingWidth` 微调（开放）。

---

## 附录 A · 修订记录（2026-09-12，据 CRITIC.md 逐条修订；v1.0 → v1.1）

| 条目 | 级别 | 处置 | 改动位置 |
|---|---|---|---|
| B1 `overlayHintsSeen` 写入方 | 阻塞 | 修：计数放主进程，悬浮层只发无参 IPC `overlayHintShown()`；白名单三键不变 | §6.13、§7.5 键表与尾注、§9.2 ⑧、§9.4 |
| B2 图标进 `[data-i18n]` 按钮 | 阻塞 | 修：硬规则「`data-i18n` 从 `<button>` 移到内层 `<span>`」+ 受影响按钮清单 + TS 写入点改 `querySelector('span')` + `dom-i18n.test` | 原则 3、§2.4 按钮结构、§4.3、§8 按钮行、§9.2 第 2 档 |
| I1 兜底公式写死 `.885em` | 重要 | 修：`max(var(--fs), calc(9px / var(--overlay-scale,1)))`，各类只声明 `--fs`；TOKENS.css 同步（regex 全量替换） | §2.2 |
| I2 悬浮层 px 字号残留 | 重要 | 修：`.rune-chip .846em`、`.bg-bignum small .77em`、遮罩 `.846em`；§2.2 表补三行；TOKENS.css 同步 | §2.2、§3.7、§6.11、§6.15 |
| I3 遮罩下限 0 vs .3 | 重要 | 修：统一 .3–.9，删「不建议」段 | §7.1、§7.5、§7.6 |
| I4 内置底图引用 vs 64KB | 重要 | 修：`asset:<file>` 随包只读白名单；`data:` ≤48KB；复制预设不内联；导出不打包 asset | §7.1、§7.2、§7.3、§7.4、§7.5 |
| I5 `.dep-overlay` 跨组 | 重要 | 修：作用域改 `#tab-settings:has(#set-overlay:not(:checked))`；TOKENS.css 补规则 | §5.7 |
| I6 工具条压 `#deck-hp` | 重要 | 修：锚到副标题行右端（top 22），`.panel-sub-row` 右预留 92；TOKENS.css 同步 | §2.3、§6.1 |
| I7 状态色作品类色 | 重要 | 修：法伤 → `--hm-tone-resource`；derived / created → `--hm-mark`；`.bg-tier` → `--hm-text`；`.turn-who` 我方 → accent；回合行底改 accent 4% 纯色；TOKENS.css 同步 | §6.2、§6.5、§6.9、§6.11 |
| I8 hue 守卫只护 warn | 重要 | 修（部分）：守卫扩到 accent 对 {ok, warn, err, sample}，含明度豁免；六色点改 青绿 `#2fa3a0` / 玫红 `#d94f9a` / 蓝紫 `#6a7fe0`（批评建议的紫 `#7b6fd8` 与 sample 仍只差 13°，未采用）；深海 accent `#3f9be8`；高对比 accent `#4cc3ff`。**`q-diamond` 不纳入守卫**（默认 accent 本身与钻石 8°，按批评实施会拒绝默认值；改用位置通道 + 明度差 ≥.15）——该子项在 CRITIC.md 标【驳回】 | §2.1.3、§7.1、§7.2、§7.3 |
| I9 high-contrast 方案越界 | 重要 | 修：表面 / 线 / 文字 / alpha 钳全部归「高对比」预设；方案只换三色 + warn | §3.8、§7.3 |
| I10 `#00b140` 铺全屏层 | 重要 | 修：只铺 `body.solo-panel` 与主窗 body；alpha 钳 1 显示回退原因行 | §7.3 |
| I11 图标数 56 | 重要 | 修：清单 68 枚，补 `i-chevron-up`（动作 25）；全文 56 → 68，手绘 2 → 2.5 天 | 0.1 #27、§2.4、§9.1、§9.3、§11 #14 |
| I12 文案「约 118 键」 | 重要 | 修：表重算为 223 键，补齐正文出现的全部新文案，每组给 en 最长者；测试期望数写死；M4 2 → 2.5 周，合计 9 周 | §10、§9.3、0.1 #27 |
| I13 功能落点缺失 ×7 | 重要 | 修：升本历史进 `.bg-tier` tip + 「↑n」；金币 chip 含下回合 / 血宝石；竞技场「加载更早轮次」；`#main-card-pop` 共用 `.pop-*`；局内无卡组 `nodeck` 态；`bgMmrHint / arenaTimeSliceHint` 归组；底栏今日只放 W-L，其余进 tip | §5.6、§5.7、§6.1 ⑦、§6.10、§6.11、§6.13 |
| I14 `#matches-cap` 去向 | 重要 | 修：以 §5.5 为准，§9.2 改 | §9.2 |
| S1 字号阶缺 14 / 28 | 建议 | 修：增「列表标题 14/18/600」；`#builder-meta` 改 20；TOKENS.css 增 `.t-list-title` | §2.2、§5.4 |
| S2 700 规则冲突 | 建议 | 修：700 = 数字 + 结果字 | §2.2 |
| S3 text-3 3.8:1 | 建议 | 修：深 .5（4.9:1）/ 浅 .62（4.6:1，原 .45 实测仅 2.8:1）；TOKENS.css 同步 | §2.1.2 |
| S4 色相数值口径 | 建议 | 修：221 → 139，守卫加明度豁免定义（并入 I8） | §2.1.3、§3.8 |
| S5 `--hm-surface-2` 未定义 | 建议 | 修：改 `--hm-surface-hover` | §5.5 |
| S6 示例数据 | 建议 | 修：131-100；头部 W-L 示例「—」、今日「2-1」（MOCK 当日样本）；示例统一图标 id | §5.2、§5.3、§5.5、§6.2、§6.3 |
| S7 0.2 未记录裁决 | 建议 | 修：0.2 增 #33 | 0.2 |
| S8 B 级互斥 vs 对手面板 | 建议 | 修：互斥只限卡组面板 | §6.4 |
| S9 原则 5 冲突 ×3 | 建议 | 修：预设选中框 1px；回合行纯色（并入 I7）；滑杆硬边 gradient 与 `.pop-art` 光晕写成显式例外；TOKENS.css 同步 | 原则 5、§7.1 |
| S10 `color-scheme` body | 建议 | 修：JS 同时写 body | §7.5 |
| S11 精简档动 `showSession` | 建议 | 修：精简档不动 `showSession` | §5.2 |
| S12 设置页 seg 语义 | 建议 | 修：每次切换改写并先刷新快照 | §5.7 |
| S13 `skinPreset` kind | 建议 | 修：str + 正则 | §7.5 |
| S14 锁定反馈落主窗 | 建议 | 修：悬浮层 `.tip` 为主，主窗 toast 次要，IPC 列入 ⑧ | §6.1、§9.2 |
| S15 `.k` 默认中文 | 建议 | 修：`.skel` 占位 | §5.1 |
| S16 按钮圆角落地写法 | 建议 | 修：§8 明写 `var(--hm-radius-sm)`；tokens.test 加断言 | §8、§9.1 |
| S17 `--body-zoom` 漏写 | 建议 | 修：§6 开头加尺寸总则 | §6 |
| S18 deuteranopia sample 撞 warn | 建议 | 修：sample → `#a394c9` | §3.8、§7.3 |

TOKENS.css 同步改动：`--hm-text-3`（深 .5 / 浅 .62）；兜底公式改 `--fs` 变量式（14 处）；`.rune-chip` / `.bg-bignum small` / `#streamer-mask` 去 px；`.hud-pill.spell`、`.turn-who.mine`、`#turn-line.mine`、`.bg-tier`、`.hand-chip.derived / .created`、`.hand-chip-arc .badge-ic` 换 token；`.panel-tools` 定位 + `.panel-sub-row` 预留；`.dep-overlay` 页级 `:has`；`.skin-card.selected` 1px；`.t-list-title`；`.k .skel` 规则；`--hm-panel-mask` 注释标 .3–.9。

## 附录 B · 与现行源码的偏差（2026-09-23 核对，C3-18）

脚本扫描本文所有 `.class` / `#id` / `--hm-*` 引用，对照 `src/renderer/**`（ts / css / html / svg）与 `src/shared/**`。正文保留原名作设计记录，这里标出现状。

### B.1 已移除或改名的类名与 id

| 正文里的名字 | 出现处 | 现状 |
| --- | --- | --- |
| `#hand-marks` / `#hand-marks-handle` / `.hand-marks-arc` / `.hand-chip-arc`（含 `.hand-chip-arc .badge-ic`） | §6 手牌弧形条、§8 组件表、§9 字面声明保留清单、TOKENS 同步改动 | 34e2bb7 移除弧形条；U10（2026-09-22）以 `#opp-hand-markers`（`.ohm-stage`）/ `#opp-hand-markers-handle`（`.ohm-handle`）/ `.ohm-chip` 恢复对手手牌标记层。正文所说的 `.hand-marks-arc .hand-chip-arc { transform … }`「字面保留（测试锁）」已不成立，对应的锁随之改写 |
| `.bg-combat-tools` / `.bg-board-io` / `.bg-resim-moves`（以及 `.bg-sim-detail` 的重摆 / 最优站位 / 导入导出） | §6 战棋面板 ③、solo 面板 | 战斗模拟不移植（ROADMAP R1），TD-06 删除；剩余 `BgVM.sim*` 契约与 `showBgSim` 按 D-5 删除 |
| `.draw-stats` / `.draw-stats-head` / `.mull-head` / `.hand-block` / `.chip-label` / `.bg-stat` / `.badge-ic` | §6 卡组 / 对手 / 战棋面板、§9 落地路径 | 源码中不存在：实现时改用了别的类名（如调度区是 `.mull-row` / `.mull-pill` / `.mulligan-*`，手牌区是 `.hand` / `.hand-head` / `.hand-chip`），以源码为准 |
| `.row-bar` / `.panel-explain` / `.ready-chip` / `.panel-quick` / `.blurb` / `.page-blurb` | §0.2 否决表、§11 开放项 | 否决项，本来就不应存在于源码；`.row-bar` 仍是 §11 的 v2 开放项 |
| 静态 `#bg-combat`（`.bg-combat-block` 宿主） | §6 战棋面板 ③ | 从无写入者（「上次战斗」区块由 `overlayBg/combat.ts` 建在 `#bg-main` 里），2026-09-24 随 IR-F-07 删除；`.bg-combat-block` 类名仍由 combat.ts 产出 |

### B.2 已删除的设计令牌

2026-09-19 按 U6「只保留仍被 `var()` 引用的」清理（4deaede）后，下列正文引用的令牌在源码里已没有定义或引用：
`--hm-alpha-floor`、`--hm-glass-min`（这两条本是 §0.2 否决项）、`--hm-divider`、`--hm-ease`、`--hm-fill`、`--hm-fill-hover`、`--hm-glass-top`、`--hm-hairline`、`--hm-inset`、`--hm-label`、`--hm-secondary`、`--hm-tertiary`、`--hm-radius`、`--hm-shadow`、间距阶 `--hm-sp-1` ~ `--hm-sp-7`，以及色名 `--hm-red` / `--hm-green` / `--hm-orange` / `--hm-yellow` / `--hm-teal` / `--hm-purple` / `--hm-pink`（语义色改走 `--hm-ok` / `--hm-err` / `--hm-warn` 等与各自的 `-text` / `-fill` 派生）。现行令牌以 `src/renderer/styles/tokens.css` 为准。

### B.3 其它

- 图标：本目录 `icons.svg` 是设计稿时的 85 枚；产品 sprite `src/renderer/icons.svg` 其后新增到 91 枚，以产品为准。
- 高保真原型 `prototype/prototype.html` 改为装配产物、不入版本库（C3-21）；装配脚本 `scripts/build-prototype.mjs` 已于 2026-10-08 删除（r15 U7，去 npm），画板片段留在 `prototype/boards/`，见 `prototype/README.md`。
