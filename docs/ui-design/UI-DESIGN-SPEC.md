# HearthMate 前端 UI 升级 · 最终设计规范（FINAL-SPEC v2.1，2026-11-07）

> **版本基线说明（v2.0 源码级重构版）**
> 1. 本文档已彻底替代表述 Electron 旧时代的 `v1.1 (2026-09-12)` 快照，所有 DOM 节点、类名、状态机与数据绑定均 **100% 逆向重构自现行 Rust (`tao + wry + crates/hm-ui`) 源码**：
>    - 局内悬浮层与舞台：[`crates/hm-ui/src/overlay/`](../../crates/hm-ui/src/overlay/mod.rs)（含 `deck/`、`opp/`、`hud/`、`stage/`、`arena/`、`bg/`、`synergy.rs`、`synergy/pool_tooltip.rs` 及子模块、`badges.rs`、`tools.rs`、`tools_pop.rs`、`legend.rs`）
>    - 桌面主窗口：[`crates/hm-ui/src/pages/`](../../crates/hm-ui/src/pages/mod.rs)
>    - 皮肤契约与注入引擎：[`crates/hm-contract/src/skin.rs`](../../crates/hm-contract/src/skin.rs)、[`crates/hm-ui/src/skin.rs`](../../crates/hm-ui/src/skin.rs)
>    - 样式与令牌体系：[`crates/hm-ui/static/styles/tokens.css`](../../crates/hm-ui/static/styles/tokens.css)、[`main.css`](../../crates/hm-ui/static/styles/main.css)、[`overlay.css`](../../crates/hm-ui/static/styles/overlay.css)、[`components-overlay.css`](../../crates/hm-ui/static/styles/components-overlay.css)
> 2. **定稿视觉体系（双核素雅主题）**：
>    - **风格 C（主推浅色 · 素雅宣纸 `Serene Alabaster`）**：温润宣纸米白 `#F4F3EF` + 纯白卡片 `#FFFFFF` + 普鲁士蓝印泥主调 `#3568D4` + 浓墨文字 `#1A1917`。清爽通透、久看不累，适合日间桌面与副屏独立面板。
>    - **风格 E（主推深色 · 暮云水墨 `Dusk Ink Wash`）**：徽墨淡染暖炭 `#181A20` + 松烟墨卡片 `#20242C` + 暮云青蓝强调色 `#73A2CC` + 亚麻宣纸白字 `#ECEAE4`。专为暗光/夜间对局打造，拒绝刺眼纯黑电竞风，与炉石棋盘浑然一体。
>    - **C + E 双态联动模式**：支持「桌面主窗口使用风格 C（素雅宣纸）+ 局内全屏悬浮窗自动使用风格 E（暮云水墨）」。
> 3. **原型**：v2.0 的单文件交互原型没有入库；2026-11-06 批准的 v3 交互原型 `prototype/v3.html` 与设计说明在 v3 实施完成后都已移到项目外归档（设计说明 2026-11-07 移出，原型 2026-11-08 移出）；2026-09 v1 原型的画板与截图已于 2026-11-07 移出仓库（项目外归档）。本规范以现行 `crates/hm-ui` 源码为准。
> 4. **v2.1（2026-11-07）**：并入 v3 原型已落地、长期有效的规范（ROADMAP §4 D12）：悬浮层见 §3.1、§3.3.1 第 6 项、§3.4，主窗见 §4 第 2、3、4、6 项。逐项提交号与实测见项目外归档的 PROTOTYPE-v3 §5、§6、§8。

---

## 1 核心设计原则（5 条可裁决铁律）

1. **先过 26px 卡牌行，再谈其他。**
   任何视觉决定先在局内卡牌行 `.row`（行高 26px，面板缺省宽 262 或 280，见 §3.1）上验证「0.5 秒扫视能否读懂」。一行最多 **3 个视觉焦点**：费用宝石 `.gem`、卡名 `.name`、右侧主数值 `.pct`（或徽章槽）。`.marks` 是低权重单色图标（最多显示 2 枚，超出收敛为 `1 枚 + "+n"`），不算焦点；推荐/状态徽章占 `.pct` 槽，永不并列挤压卡名。
2. **一色制 + 六态 + 五形。**
   全产品每个主题只有一个主强调色 `--hm-accent`（代表可交互 / 当前 / 关联）；四个语义状态（`ok / warn / err / info`）各有固定的「图标 + 色彩 token + 文案模式」，首页「系统状态」的“未知”档沿用 `info` 图标、配 `--hm-unknown` 色；数据语义携带无障碍几何形状 **`▲ ▼ ●`**（形状是第一通道，颜色是第二通道）。按 ROADMAP §4 D15（U-7）与 D18 第 6 项（R4），拿不准的内容不显示、不再用 `?` 标注，样本少照常显示数值、不再加 `○`。职业色只出现在面板顶部色带、职业点 `.klass-dot`、职业方块 `.klass-tile` 三处。
3. **源码契约零破坏（不改 ID、不破锁、皮肤可变）。**
   所有 DOM `id`、`data-setting`、`data-i18n`、`.row` / `.ohm-chip` / `.mulligan-card-widget` / `.arena-draft-card-widget` 结构、穿透白名单选择器（`crates/hm-contract/src/overlay.rs` 的 `OVERLAY_IGNORE_CLOSEST_SEL`，共 8 项：`.panel`、`.arena-draft-handle`、`.mulligan-handle`、`.secret-cands-list`、`.ohm-chips .ohm-chip`、`.mulligan-card-stats`、`#hm-pool-tooltip[data-scroll='1']`、`#hm-played-pool`；xtask `locks/shell_fixes.rs` 读它断言）以及单元测试锁定的字面 CSS 声明原样保留。当前界面通常将翻译文字与图标分为兄弟节点；`data-i18n` 只标识文案键，不另设「不得有子元素」的源码锁。文案键由现有字典审计检查，修改节点时仍须保持实际消费者与交互契约。
4. **可见面先有最短表达，Tooltip / 弹层只承接「更多」。**
   在鼠标穿透锁定态（`clickThroughLocked`）、全屏贴牌舞台或 0.5 秒快速扫视场景下，核心结论必须直接呈现在可见面上（图标 / 数值 / ≤4 字胶囊）；悬浮层的 `#hm-pool-tooltip` / `#hm-played-pool` / `#legend-pop` 与双窗 `#hm-tip` 仅用于补充解释、候选池卡图与键值明细（旧 `#card-pop` 全卡大图弹层已退役）。
5. **素雅克制禁止清单（设计审阅准则）。**
   严禁厚重木纹 / 皮革 / 石纹贴图；严禁金色花纹角饰与双线框；严禁文字金属渐变与衬线展示字体；严禁大面积高饱和色块（饱和度 >60%）；严禁使用彩色 Emoji 充当 UI 图标；严禁卡片左侧粗色条（仅允许 `.row` 2px 语义关联线）；严禁 hover 放大 >1.02 或弹性果冻动画。此清单用于设计审阅，不声称每一项都有源码锁；现有 `backdrop-filter` 禁用和玻璃底不透明度等专项护栏继续有效。

---

## 2 双核素雅视觉系统与 Token 全表

### 2.1 风格 C（素雅宣纸）与 风格 E（暮云水墨）Token 映射表

所有令牌统一定义于 `crates/hm-ui/static/styles/tokens.css`，并由 [`crates/hm-contract/src/skin.rs`](../../crates/hm-contract/src/skin.rs) 与 [`crates/hm-ui/src/skin.rs`](../../crates/hm-ui/src/skin.rs) 注入。下表数值以 [`skin/presets.rs`](../../crates/hm-contract/src/skin/presets.rs) 的 `design_skin`（dusk / alabaster / linked 预设）与 [`skin/vars.rs`](../../crates/hm-contract/src/skin/vars.rs) 的 `design_surfaces` 为准（与 v3 原型一致）；用户自定义皮肤的取值由 `vars.rs` 按同一套规则派生：

| Token 名称 | 风格 C · 素雅宣纸 (`light` 默认) | 风格 E · 暮云水墨 (`dark` 默认) | 用途与派生说明 |
| :--- | :--- | :--- | :--- |
| `--hm-base` | `#F4F3EF` | `#181A20` | 主窗页面基底 / 独立面板窗 `body.solo-panel` 背景 |
| `--hm-base-sidebar` | `#ECEAE3` | `#14161B` | 主窗左侧导航栏 `#sidebar` 底色 |
| `--hm-base-elevated` | `#E5E2D9` | `#262A33` | 分段控件轨道、区块标题 `.sep`、浮起层底色 |
| `--hm-surface-1` | `#FFFFFF` | `#20242C` | 主窗卡片 `.card`、指标卡 `.metric`、设置行底色 |
| `--hm-surface-3` | `#F0EEE8` | `#2B303B` | 输入框、`select`、只读代码框底色 |
| `--hm-surface-rgb` | 主窗 `250 249 245` / 悬浮层 `248 247 242` | 主窗 `24 26 32` / 悬浮层 `24 27 34` | 面板玻璃基底 RGB（配合 `--panel-alpha`）；按宿主取 `surface.surface_rgb` / `overlay.surface_rgb`（`vars.rs` `surfaces`） |
| `--hm-row-rgb` | `255 255 255` | `34 38 48` | 局内卡牌行 `.row` 联动底色 RGB |
| `--hm-glass` | `rgba(var(--hm-surface-rgb) / max(var(--panel-alpha, .86), .4))` | 同左（宿主按 `skin/presets.rs` 的 `clamp_panel_alpha` 钳 `--panel-alpha`：面板面为浅色时 ≥ .55） | 面板背景，字面下限 `.4` 自证（xtask `locks/tokens.rs` 断言不许变量化） |
| `--hm-row-bg` | `rgb(255 255 255)` | `rgb(34 38 48)` | C / E 取 `vars.rs` `design_surfaces` 写的 `--hm-design-row-bg` 实底，不随面板透明度变；其余预设没有这个令牌，回落 `rgba(var(--hm-row-rgb) / calc(.55 + .45 * var(--panel-alpha, .86)))`，随面板透明度联动（`tokens.css`） |
| `--hm-stage-bg` | `rgba(250, 249, 245, 0.94)` | `rgba(24, 27, 34, 0.93)` | 起手留牌 `#mulligan-stage` 与竞技场 `#arena-draft-stage` 数据盒底色 |
| `--hm-pop-bg` | `rgba(252, 251, 248, 0.98)` | `rgba(28, 32, 40, 0.98)` | `#hm-pool-tooltip`、`#hm-played-pool`、`#legend-pop`、`.tools-pop`、`#hm-tip` 实心高可读弹层底色 |
| `--hm-text` | `#1A1917`（浓墨黑） | `#ECEAE4`（亚麻宣纸白） | 一级主文字、核心数值 |
| `--hm-text-2` | `#57544E`（淡墨灰） | `#A8A59D`（暖云灰） | 二级标签、副标题、`.cnt` 数量文字 |
| `--hm-text-3` | `#68645C`（碑拓浅灰，≥4.5:1） | `#9B9891`（松烟暗灰，≥4.7:1） | 三级辅助说明、时间戳、久持回合数。对比度按基底 / 侧栏 / 卡片层 / 输入框底 / 嵌套卡片取最小（两档都卡在嵌套卡片：C 4.56、E 4.70；对 `--hm-base` 本身为 5.30 / 6.04），与 `vars.rs` `texts` 的 AA 护栏同一组承载面 |
| `--hm-line` | `rgba(26, 25, 23, 0.085)` | `rgba(236, 234, 228, 0.075)` | 常规 1px 分隔线与卡片边框 |
| `--hm-line-strong` | `rgba(26, 25, 23, 0.16)` | `rgba(236, 234, 228, 0.15)` | 悬浮窗外框、弹层外框、表头强分隔线 |
| `--hm-accent` | `#3568D4`（普鲁士蓝） | `#73A2CC`（暮云青蓝） | 唯一主强调色（选中 / 关联 / 当前回合 / 焦点环） |
| `--hm-ok` | `#237B52` | `#56B886` | 正向状态 / 建议留 / 推荐 / 胜率 ≥56%（恒配 `▲` 或 `✓`） |
| `--hm-warn` | `#B87314` | `#D99B43` | 警告状态 / 需重启 / 可考虑替换 / 回合 ≥55s |
| `--hm-err` | `#C43B3B` | `#DF6C6C` | 错误状态 / 建议换 / 血量 <15 / 胜率 <45%（恒配 `▼`） |
| `--hm-sample` | `#7055B8` | `#A38CE0` | 次要标识：牌库「推测」小签、奥秘标题饰线、获得牌连线、示例数据；R4 之后不再表示样本少，不配 `○` |
| `--hm-unknown` | `#616875` | `#8A93A8` | “未知 / 无数据”语气：首页「系统状态」的未知档、没有统计的留牌徽章（`.mull-adv-none` 虚线框）、键值表里的未知值；U-7 之后不配 `?`，身份隐藏的牌画牌背 |

状态色的 `-text` 档（`--hm-ok-text` 等）不取上表的值：`vars.rs` 的 `status_vars` 用 `text_variant` 在承载面上朝 ≥7:1 逐档加深或提亮（最多 6 档）。风格 E 的 ok / warn 本身已过 7:1，`-text` 与原色相同；其余都另派生一档。

### 2.2 字体阶与 0.7× 缩放防崩兜底公式

- **字体栈**：中文界面（`html[lang^='zh']`）为 `--hm-font: "Inter", "HarmonyOS Sans SC", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif`，英文界面为 `"Inter", "Segoe UI", system-ui, sans-serif`（`tokens.css`）；数字列强制启用 `font-variant-numeric: tabular-nums`。
- **字号阶梯与悬浮层兜底公式**：两窗文本统一用 `tokens.css` 的七级字号 `--hm-fs-11/12/13/14/16/20/24`（`--hm-fs-28` 只给主窗指标卡大数），英文最小 11px，中文界面（`html[lang^='zh']`）最小 12px。悬浮层面板里的子元素先乘用户字号倍率 `--hm-type-scale`（即 `--overlay-font-scale`），再按面板缩放 `--hm-type-transform`（即 `--overlay-scale`）兜住屏上最小字号；留牌 / 竞技场舞台另按客户区高缩放（`overlay.css`）：
  ```css
  --fs: calc(var(--hm-fs-12) * var(--hm-type-scale));
  font-size: max(var(--fs), calc(var(--hm-fs-11) / var(--hm-type-transform)));
  ```
- **低不透明度文字光晕兜底 (`html[data-halo="on"]`)**：当实际 `--panel-alpha < 0.70` 时，窗壳自动挂载 `data-halo="on"`，为面板文字注入 `--hm-text-halo`（深色黑晕 / 浅色白晕），不依赖占用 GPU 且在透明 WebView2 中无效的 `backdrop-filter` 即可确保木质棋盘上的锐利可读性。

---

## 3 局内悬浮层与舞台规范（100% 对应 `crates/hm-ui/src/overlay/`）

### 3.1 宿主键控与窗口形态 (`overlay/mod.rs`)

- **全屏透明穿透宿主**：同时承载 `#deck-panel`（我方牌库）、`#opp-panel`（对手记牌）、`#bg-panel`（酒馆战棋，战棋局自动隐藏构筑双面板 `deckPanelHiddenForBg / oppPanelHiddenForBg`）、`#mulligan-stage`（起手留牌舞台）、`#arena-draft-stage`（竞技场三选一舞台）、`#opp-hand-markers`（对手扇形手牌弧线标记）、`#secret-cands`（贴屏奥秘候选浮窗）、`#hm-pool-tooltip` / `#hm-played-pool`（协同与候选池卡图浮窗）、`#legend-pop`（图例弹层）、`#hm-tip`（文字提示）及 `#streamer-mask`（主播遮罩）。
- **4 类独立单面板宿主 (`?panel=deck|opp|bg|arena`)**：挂 `body.solo-panel`，填满独立窗口，支持副屏摆放与 OBS 窗口源捕获。
- **左侧面板缺省宽**：全屏悬浮层的对手、战棋面板采用自动宽时，客户区 16:9 及更宽用设计宽 262，16:10 / 4:3 用 280（`overlay/geometry.rs` 的 `LEFT_PANEL_W_WIDE`，ROADMAP §4 D12）。竞技场三选一舞台和独立面板窗各自布局。对手面板出厂 / 复位宽为「自动」（`df7a6cd9`）；此前存过 280 宽的，要在设置里点一次「复位布局」才改用自动宽。右侧我方面板默认落位的水平交叠达到「结束回合」估算区宽度的 25% 时，整块移到估算区下方（ROADMAP §4 D16）；左侧出牌历史栏的低分辨率容差见 D20。实际按钮与历史栏位置留真机量测。

### 3.2 面板头部 `.panel-header` 与就地工具条 `.panel-tools` (`deck/header.rs`, `opp/header.rs`, `sub_chips.rs`, `tools.rs`, `tools_pop.rs`)

1. **第一行 `.panel-title-row`**：
   - **面板身份圆点 `.klass-dot[data-klass]`**：我方面板为 **8px 实心职业色圆点**；对手面板为 **2px 环空心职业色圆点**（0.2 秒区分面板归属，无需左侧粗色条）。
   - **标题 `.panel-title`**：`#deck-title` / `#opp-title` / `#bg-title` / `#arena-draft-title`（保留 `min-width: 0` 单行省略）。
   - **锁定角标 `.lock-badge`**：仅在 `html[data-locked="true"]` 下显示 `i-lock`。
   - **英雄状态胶囊组 `#deck-hp` / `#opp-hp` (`hud/hp.rs`)**：
     - 我方：生命+护甲（`i-heart-f`；生命 `<15` 时挂 `[data-hp-low]` 变 `--hm-err-soft` 底 + `--hm-err-text` 字 + `▼`）、攻击（`i-sword`）、法强（`i-spell`）、法力（`i-mana`）；图标都是 `icons.svg` 的单色 SVG（`hud/hp.rs`）。
     - 对手：除血甲/攻/法强/法力外，包含 `.hud-pill.hand`（`手牌 N`）、`.hud-pill.deck`（`牌库 N`）、`.hud-pill.secret`（`奥秘 N`）。
     - 两侧末尾：英雄关键词胶囊 `.hud-pill.keywords`（圣盾 / 扰魔 / 冻结等，宿主拼好的文案，最多显示两项、其余折成「+n」，悬停列全部；图标 `i-shield`，`i-sparkle` 在图例里表示「生成」，不再借用）。
2. **第二行 `.panel-sub-row`**：
   - **左侧元信息芯片组**：
     - 我方：`#deck-runes`（死骑三色符文 `.rune-chip.rune-blood|frost|unholy`）+ `#deck-sub`（`.sub-chip` 按「职业、模式、先后手、战绩」排列，空间不足时依「职业、模式、战绩、先后手」顺序逐项隐藏）。
     - 对手：`#opp-sub`（原型名只在把握高时出现，不写“疑似”（ROADMAP §4 D18 第 1 项）、历史交手 `⚔ X胜Y负`、战网昵称）。
     - 战棋：`#bg-sub`（`回合 N` · `酒馆 T4` · `金币 N`，金币悬停提示下回合金币与血宝石）。
   - **右侧就地工具条 `.panel-tools`**：
     - 锚定于第二行右侧（我方面板 5 枚：`切换卡组 / 调整 / 区块 / 锁定 / 图例`；对手与战棋面板 4 枚：`调整 / 区块 / 锁定 / 图例`），锁定穿透态自动隐藏。独立面板窗没有可用的锁定按钮，工具条常显。
     - **`.tools-pop` 弹层 (`tools_pop.rs`)**：
       - `调整 (Adjust)`：无原生输入框，采用点击分段胶囊——不透明度 5 档（`.40 / .56 / .70 / .86 / 1.0`）、字号 3 档（`90% / 100% / 115%`）、`📌 固定高度`、`↺ 重置本面板位置`、`更多设置…`。
       - `区块 (Blocks)`：就地切换本面板辅助区块的折叠状态。
       - `切换卡组 (Deck)`：快速切换下一套或已保存卡组。
       - `图例 (Legend)`：唤起 `#legend-pop` 渲染 16 项视觉符号图例（五通道色块、八枚标记图标、三种数据形状 `▲ ▼ ●`；`legend.rs`）。

### 3.3 26px 卡牌行 `.row` 与五通道语义编码 (`tokens.css`、`overlay.css`)

- **固定槽位**：`[.shade 卡图渐隐底] [.gem 费用宝石 20×20 圆角内嵌] [.name 卡名 flex:1] [.marks 来源 / 条件单色图标 ≤2] [.cnt 数量标签：×1 紧凑无描边底片 / ≥×2 描边胶囊] [.pct 概率/胜率/推荐槽 34px]`。
- **覆盖窗卡名底片**：普通卡名、已知/关联、未知、已用尽分别按各自字色配底片，优先融入行色或面板色；对比不足时才使用黑/白实底。保留自定义 `text.onTile` 的 RGB，半透明字在最佳底上仍不足时仅提升不透明度并沿用皮肤修正提示。普通/已知/未知卡名要求 ≥4.5:1，保留整行淡化的已用尽卡名按既有 ≥3:1；斜体、删除线和长名省略保留。主窗卡牌配方单独验收。
- **五通道正交语义编码**：
  1. **通道 ① 左缘 2px 竖线**：`--hm-accent` 表示关联牌 `.linked` 或已知手牌 `.ohm-chip.known`；`--hm-ok` 表示已确认明牌奥秘 `.secret-known`（唯一例外，恒带 `i-ok-f`）。
  2. **通道 ② 宝石微缩内环**：金 `.q-1` / 钻 `.q-2` / 异画 `.q-3`（收敛为 `1px` 细腻内环，不再叠加冗余右侧黄星）。
  3. **通道 ③ 费用修正色**：对手手牌的小号「−n / +n」（`#opp-panel .cost-delta.down` / `.up`），减费 `--hm-cost-down` / 加费 `--hm-cost-up`（见 §3.4 `HandSection`，第十二轮 `96227254`）；卡牌行的宝石不再用这一通道。
  4. **通道 ④ 状态降权**：已抽空及已见推算牌使用 `.depleted`，整行 .8 + 删除线；已排除奥秘 `.excluded` 同时保留灰度。三级卡名与底片配对切换：排除 / 已见在合成后按 ≥3:1；不沿用普通卡名的底片。（原「当前法力不足 `.guess-unplayable`」已随 ROADMAP §4 D19 第 5 项删除，`299a6068`。）
  5. **通道 ⑤ 1px 内嵌外框**：最优推荐 `.arena-offer-best`（`--hm-ok-line`）/ 下回合对手 `.next-opp`（`--hm-accent-line`）/ 当前回放步 `.current`。

#### 3.3.1 天梯悬浮窗六大视觉精修规范（基于实机截图诊断 v2.1）

针对实机构筑天梯悬浮窗（如 40 血宇宙/王子牧全金卡组）中暴露的视觉噪点与割裂感，制定以下 6 项强制美化规范：

1. **消除卡图左缘“腰斩竖向黑缝”（`.row .shade` 与行底同用 `--hm-row-rgb` 羽化）**：
   - **旧版痛点**：`.row` 底色 `--hm-row-rgb (35,36,43)` 与 `.row .shade` 遮罩终点色 `--hm-shade-rgb (15,16,22)` 存在明显色差，导致每张卡牌行中央（`--art-w: 118px` 处）出现一条生硬的深黑竖向接缝。
   - **精修方案**：`.row .shade` 直接用行底同一个 `--hm-row-rgb`（风格 E 为 `34, 38, 48`，风格 C 为 `255, 255, 255`）作渐变色。渐变站点以卡图实际宽 `--art-w`（行高 × 正文缩放 `--body-zoom` × 256 / 59）为基准，由右向左，遮罩的不透明度在卡图宽的 36% 处为 .14、56% 处为 .68、72% 处起直到行左缘保持 .96，让右侧原画自然融入行底（`tokens.css` 的 `.row .shade`）。
2. **告别全金卡组“满屏黄星 `★` + 2px 粗金框”双重轰炸**：
   - **旧版痛点**：全金卡组在每行 `.marks` 渲染高饱和黄色五角星 `★` (`i-star-f`)，同时 `.gem` 又画 `2px` 粗金内框与传说右上角标星，25 行叠出 50+ 个金色噪点。
   - **精修方案**：移除牌库行右侧冗余的 `★` 品质星标；将 `.gem` 从撑满行高的 `24×27px` 直角块精简为 **`20×20px` 圆角微缩铭牌（`border-radius: 5px`，左留 `3px` 呼吸边距）**，采用低饱和釉彩稀有度底色（普通灰釉 / 稀有青金 / 史诗紫晶 / 传说琥珀金），金卡仅以细腻微光边体现。
3. **宇宙/40 卡组 `×1` 轻量化 vs `≥×2` 胶囊高亮（呼吸感层级）**：
   - **旧版痛点**：宇宙卡组满屏 `×1` 全部套着厚重的深黑描边胶囊框，右侧形成一条沉闷的“黑块墙”。
   - **精修方案**：单张 `.cnt-single`（`×1`）采用紧凑、无描边底片，多张 `.cnt-multi`（如 `维伦，流亡者领袖 ×2`、`未知牌 ×27`）采用较宽的描边胶囊，以间距、字重和边框区分。两者的底色均为不透明 `rgb(var(--hm-surface-rgb))`，字色均为配对的 `--hm-text`；金色只保留在多张边框。数量落在卡图区域，不能用透明底或额外淡化文字来降噪。`R25-OVERLAY-COUNT-CONTRAST` 覆盖内置预设及明暗面色/行色组合的 `×1/×2`，要求 ≥4.5:1；不把该结果外推为任意自定义字色的保证。
4. **顶栏去灰雾、去方框化与工具条悬停渐显（Header De-boxing）**：
   - **旧版痛点**：牧师职业色 `#d8d8d8` 在顶部 `56px` 渐变下形成浑浊灰雾；第二行挤入 4 个带框 `.sub-chip`（`牧师 / 狂野 / 1-6 (14%) / 后手`）与 5 个常驻工具图标，视觉极其局促。
   - **精修方案**：取消浑浊大面积顶栏灰雾，改为顶部 `2px` 精致职业/主题色饰线；第二行 `.sub-chip` 去方框化，合并为干净的圆点分隔微排版 `狂野 · 后手 · 1-6 (14%)`（标题已含职业名时自动省去重复职业芯片）；我方全屏悬浮层右侧的 `.panel-tools` 图标在全屏悬浮层闲置时保持 `opacity: 0.75`，以保留可辨认的图标对比度；鼠标移入面板、键盘焦点进入面板或工具条带 `.show` 时为 `opacity: 1`，独立面板窗恒为 `1`；锁定态整块隐藏（`display: none`）。
5. **备牌（E.T.C.）与局内衍生分区树状缩进层级**：
   - **旧版痛点**：`v 乐队经理精英牛头人酋长 · 备牌 ×3` 与 `获得 / 洗入的牌` 标题平铺直叙，子卡与主牌库混为一谈。
   - **精修方案**：分区标题 `.sep` 增加左侧 `2.5px` 语义色竖标，冗长前缀精简为 `牛头人酋长 · 备牌`；备牌改成主人行正下方的内联抽屉 `.sideboard-host > .sideboard-drawer`（左缩进 `6px`、`1.5px` 纵向引导线，主人行挂 `✦ 备牌 N ▾` 小胶囊）；获得 / 洗入的衍生行 `[data-deck-gained='1']` 左缩进 `6px`、带 `1px` 纵向引导线（`overlay.css`）。
6. **底部计数器条“零值自动静默”与底栏无框微排版**：
   - **旧版痛点**：第 3 回合底部常驻一整排 `阵亡 0 | 本回合 0 | 场攻 0 | 学派 0 | +48`，全是无意义的 `0`；底栏 `牌库 52 · 手牌 8` 与 `思考 0:29` 又套两层厚方框。
   - **精修方案**：默认**静默隐藏未触发的 `0` 值计数器**，仅高亮展示当前有意义的活跃指标（如 `已抽 4 (1)`、`疲劳 1`），右侧常驻 `+N` 按钮 `button.counter-more` 按需展开全部；锁定且没按 Alt 时先藏零值（全是零时不藏）、再限高两行，按住 Alt（`html[data-peek]`）全部恢复（v3 §6.1，`0dcb66ea`）。底栏 `.panel-footer` 去除冗余内嵌胶囊框，分两行（v3 §6.1，`0dcb66ea`）：第一行左 `牌库 52 · 手牌 8`、右 `⏱ 思考 0:29 / 1:27`，第二行 `今日 3-2 · 连胜 1`；胶囊整枚换行，不用省略号截断。

### 3.4 构筑双面板主体区块 (`overlay/deck/`, `overlay/opp/`, `overlay/hud/`, `overlay/badges.rs`)

- **我方面板 `#deck-body`**（按 CSS `order` 排布）：
  - `#deck-alert`（`.alert-line` 22px，合并最紧要一条告警 + `+n`）
  - `order: -1` `DiscoverSection`（`hud/discover.rs`，`.discover-block`：发现期间常显，展示候选卡与 `抽到 X%`）
  - `order: 0` **主牌库列表**（`deck/rows.rs`：按费用排序 `.row`，抽光的行原位灰显 `.row.depleted`（设置项 `overlayShowDrawn`「已抽走的牌灰显」关掉时，宿主标 `hidden`，整行不进列表）；`.cnt` 写剩余张数 `×n`（卡组整体变形时不写，抽光的行也不灰显），`.pct` 写下一抽概率、悬停给 2 / 3 抽内累计；宿主判定手牌条件已满足的行在 `.marks` 挂一枚 `i-ok`，悬停写「条件已满足 · 原因」，第十二轮 `96227254`）
  - `order: 1` 牌库已知（`deck/known.rs`：紧跟主列表，分 `牌库顶已知 ×N`、`牌库底已知 ×N` 两段，不可折叠）
  - 备牌（`deck/rows.rs`，牛头人酋长 / 奇利亚斯模块）：主人卡在主列表里时，悬停或点击主人行，在它正下方展开 `.sideboard-host > .sideboard-drawer` 抽屉（默认收起，带左缩进引导线）；主人卡不在可见主列表时，才在 `order: 2` 退回折叠块 `.sideboard-block`（钥匙 `spare:<主人卡 id>`）
  - `order: 3` 获得 / 洗入的牌（`deck/rows.rs`：普通档不出分节标题 `获得 / 洗入的牌`、行照留；行带左缩进引导线 `[data-deck-gained='1']`；身份未知的牌合成一行牌背「×N」）
  - `order: 5` `EffectsSection`（`hud/effects.rs`，区头 `场上`：任务写 `进度 2/5`（达成时计数格换成 `.cnt.best`、`.marks` 补 `i-ok-f`、行挂 `data-quest-done="1"`）、武器攻耐、地标 `次数 N` 与冷却中的 `冷却 N`）
  - `order: 6` `PlayOrderSection`（`hud/play_order.rs`，区头 `我方入场序`（对手面板同一组件写 `对手入场序`）：`#1`、`#2` 结算顺位与词条）
  - `order: 8` `GraveSection`（`hud/grave.rs`，`墓地 ×N`：顶部 `.grave-pool-badges` `可复活随从 M / 亡语 K / 鱼人 J` + 阵亡随从（亡语随从标 `#i-skull`、鱼人标 `#i-tribe`）+ `.sep.grave-sub` `被弃 / 被摧毁`；本局历史有缺口（重连 / 中途接入）时宿主不给合计与机制池，区头只写 `墓地`、逐行不写 `×N`、徽章不出，行照列（H-162 / H-117））
- **对手面板 `#opp-body`**（按 CSS `order` 排布）：
  - `order: -2` `SecretsSection`（`hud/secrets.rs`，`.secret-block`：`奥秘 ×N` + `剩余 x/y`（`.sep-count.pill`），含明牌 `.secret-known` 与左键点击排除/恢复的 `.secret-row`，右侧展示 `.secret-trigs` 触发条件芯片 `法术 / 随从 / 打脸 / 攻击`）
  - `order: -1` `HandSection`（`opp/hand.rs`，`对手手牌`：`已知 M/N` + `调度换 K 张`，已知牌渲染 `.row.known`，身份隐藏但带候选池或具名池的渲染 `.row.unknown`（牌背 `.gem.r-unknown.back`，不写文字），带 `#i-sparkle / #i-steal / #i-deck / #i-forge / #i-bolt / #i-gift / #i-buff / #i-hourglass` 标记（`opp/hand.rs` 的 `hand_marks`）与 `.pool-tag` 来源池；身份未知、也没有候选池或具名池的牌合成一行压缩行 `.row.unknown.opp-pack`，排在手牌区最后：牌背宝石 +「×N」+ `.chips` 逐张胶囊（按手牌位置从左到右；入手回合「起手 / 回合 n」+ 第一枚来源图标，久持压一档字色，悬停给与整行相同的键值表）（v3 §6.2，`99415107`））
    - 费用修正（第十二轮 `96227254`）：宿主给了改费（纯净圣母）时，行内宝石后、压缩行胶囊里多一个小号「−n / +n」（`.cost-delta.down` / `.up`，色走 §3.3 通道 ③；0 不画；宝石仍写宿主给的费用），键值表多一行「费用修正」（值如「−5（纯净圣母）」）。
  - `order: 0` `PlayedSection`（`opp/lists.rs`，`.sep.primary` `已使用的牌 ×N`）
  - `order: 1` `KnownSection`（`牌库已知`）+ `GuessSection`（`opp/guess.rs`，`牌库（推算）` + 「推测」小签 `.sample-tag`：展示原型匹配概率 `94.2%`，已打出标 `已见`；“下回合打不出”变淡已按 ROADMAP §4 D19 第 5 项去掉）+ `PackageSection`（`opp/lists.rs`，`传说组 · 本机学习`：`对手打出了 X，同组其他牌：` + `未见`）
  - `order: 2` `SummonedSection`（`衍生 / 召唤`，含 `.row.gift` 礼物牌）
  - `order: 5/6/8` 对手场上持续物 / 入场序 / 墓地。
- **底部计数器条 `#deck-counters` / `#opp-counters` (`overlay/badges.rs`)**：
  - 收起态按宿主给出的默认可见组展示：其中有非零项时，将该组的零值项一起折入其余项；默认可见组全部为零时保留该组，避免底栏空掉。存在折叠项时 `button.counter-more` 显示 `+N`，展开后显示本侧已提供的全部徽章，按钮可切回收起；没有折叠项、也无需提供收起操作时按钮隐藏。锁定态显示本侧全部徽章，见 §3.3.1 第 6 项。悬停由 `#hm-tip` 显示计数器详细说明。
- **回合行 `#turn-line`**：回合读数超过 15 分钟、对局钟超过 3 小时不显示该读数，两个都超限时整个秒表不挂（`overlay/deck/turn.rs` 的 `TURN_CLOCK_CAP_SEC` / `MATCH_CLOCK_CAP_SEC`；按 U-7 不显示不确定的信息，v3 §6.1，`21de17ab`）。底栏两行见 §3.3.1 第 6 项。

### 3.5 对手扇形手牌弧线标记层 `#opp-hand-markers` (`overlay/stage/hand_markers.rs`)

- **几何与防重叠错排**：采用 Firestone 扇形弧线表（`hand_arc_offset_vh`）贴合屏幕顶部对手手牌下沿；当相邻 `.ohm-chip` 实测宽高发生碰撞时，从左向右自动计算 `margin-top` 错排（最多下移四排），并挂 `.lower` 标记；对手手牌 `≥7` 张或开着主播模式时进入紧凑态（`OppHandMarkersVM.compact`；主播模式这条见 ROADMAP §4 D26），次要角标移入悬停提示。
- **胶囊内容**：入手回合（`起手` / `回合 n`，英文 Opening / Turn {n}，久持挂 `.aged`）+ 来源图标（`#i-sparkle / #i-steal / #i-forge / #i-gift`）+ 已预备减费 `#i-bolt` + 已知牌 `.ohm-gem` 费用与缩略卡名 + `.ohm-buff` 增益计数。

### 3.6 起手留牌舞台 `#mulligan-stage` (`overlay/stage/mulligan.rs`)

- **舞台几何**：`1.4H × H` 居中舞台（与竞技场舞台同几何），左上角配 `#mulligan-handle`（`svg#i-drag` + `.handle-label` `留牌评分`），主体 `#mulligan-options[data-count="3|4"]` 按客户区比例估算落位，对应炉石起手 3 张（先手）或 4 张（后手）候选牌（过滤幸运币），贴牌位置需在游戏中量测。
- **单卡组件 `<section class="mulligan-card-widget [mull-offer-best]" data-card-id="...">`**：
  1. **顶部建议胶囊 `.mulligan-card-badge`**：
     - `.mull-adv-keep`：`建议留 ▲`（`--hm-ok-soft` 底 + `--hm-ok` 字）
     - `.mull-adv-swap`：`建议换 ▼`（`--hm-err-soft` 底 + `--hm-err` 字）
     - `.mull-adv-mid`：`均可 ●`（中性圆点 `.shape.neutral`）
     - `.mull-adv-none`：宿主没有建议色阶时使用；有统计但没有建议文案时，徽章保留同高空白占位。生产装配中，某张牌没有留牌率时不提供可显示统计，只留空的 `aria-hidden` 格位；整组都没有留牌率时舞台只出一枚「暂无留牌统计 · 原因」胶囊，战绩页有同牌表的本机留牌统计时末尾再接「战绩页有本机留牌统计」（ROADMAP §4 D26）
  2. **数据盒 `.mulligan-card-stats`**：
     - 可选头部 `.mulligan-card-head`：`样本 5.2k`（任一槽位有头部时全列对齐渲染）。
     - 至多两行 `.mulligan-stat`；生产装配先要求有留牌率，再按留牌胜率是否存在显示第二行：
       1. `留牌率`（`overlay.mullKeepLabel`）→ `.value.impact-pos` / `.impact-neg`
       2. `留牌胜率`（`overlay.mullWrLabel`）→ 普通 `.value`
- **显隐与缺数据提示**：不满足舞台显隐条件（含过滤幸运币后候选不足 3 张）时舞台隐藏。舞台已启用但整组没有留牌率时，渲染居中单行胶囊 `.arena-draft-miss`；原因由宿主根据本帧统计数据给出，界面不单凭云统计开关决定显示胶囊。

### 3.7 竞技场三选一贴牌舞台 `#arena-draft-stage` 与独立选秀面板 `#arena-draft-panel` (`overlay/arena/stage.rs`, `arena/list.rs`)

1. **全屏三选一贴牌舞台 `#arena-draft-stage` (`ArenaDraftStageKind`)**：
   - **`Offer` 态**：在 `#arena-draft-options` 下渲染 3 个 `<section class="arena-draft-card-widget [arena-offer-best]">`：
     - **推荐胶囊 `.arena-draft-card-badge`**：最优项顶部居中展示 `推荐 ▲`。
     - **样本头 `.arena-draft-card-head`**：左侧 `<span class="sample">样本 3.8k</span>`，不重复写卡名，避免挤占格宽。2026-11-06 起按 ROADMAP §4 D18 的 R4 不再追加“入组样本少”标记（原为 `<span class="low"><span class="shape sample pre">○</span>入组样本少</span>`），样本量照常显示。
     - **至多 4 项核心指标 `.arena-draft-stat`**（严格按源码顺序；没有值的格不出，ROADMAP §4 D15（U-7）与 D17「无数值占位不显示」）：
       1. `抽到影响`（`arena.offerDrawnImpactLabel`）：如 `+2.15 ▲`
       2. `对套牌影响`（`arena.offerDeckImpactLabel`）：如 `+1.40 ▲` / `-0.20 ▼`
       3. `选取率`（`arena.offerPickRateLabel`）：如 `64.2%`
       4. `6+胜选取率`（`arena.offerPickRateHighLabel`）：如 `71.8%`
     - **第 5 项：地下竞技场传说礼包指标 `.arena-draft-stat.arena-draft-package`**（候选是传说组父卡、宿主给了整组均分时渲染）：
       - `label`：`整组 均 / 低`，`value`：`58.6 / 56.2`（整组均分 / 最低单卡分）；只有部分组员有数据时补「 · 2/3」（有数据的张数 / 组员数）。
     - **舞台底部胶囊**：
       - `.arena-draft-note`：`地下竞技场统计 · 全职业样本`
       - `.arena-draft-redraft`：`重抽参考 · 可考虑替换：弱卡一 ×2 · 弱卡二 ×1`
   - **`Redraft` 态（地下竞技场战败重抽阶段）**：单独渲染 `.arena-draft-redraft` 替换建议胶囊。
   - **`Miss` 态**：渲染 `.arena-draft-miss` 原因说明胶囊。
   - **拖柄 `.arena-draft-handle`**：拖动写回 `overlayPosArena`；双击拖柄单独复位（发 `overlayPosArena = {x:-1,y:-1}` 复位舞台，独立选秀窗外框由 `extraWinArenaBounds` 管理；拖动刚松手或第二下有位移的双击不复位；缺陷 #12，ROADMAP §4 D26，`ae1d92f8`）。
2. **独立选秀面板 `#arena-draft-panel` (`?panel=arena`, `arena/list.rs`)**：
   - **候选列表**：主卡 `.row[.arena-offer-best]` 显示费用宝石、卡名、`.arena-offer-package-score`（`整组 均 58.6 · 低 56.2`）、`.cnt`（`推荐` / `评分 X`）与 `.pct`（胜率）；其下缩进渲染礼包附属子卡 `.row.arena-offer-package`，带 `<span class="arena-offer-package-mark">礼包内</span>` 标识。
   - **重抽参考区块 (`redraft_section`)**：`.sep`（`重抽参考`）+ `.arena-redraft-sub`（`当前牌组按云端入组胜率从低到高排列，分数最低的 5 张标为「可考虑替换」`）+ `.row.arena-redraft-replace`（带 `#i-warn-f` 与 `可考虑替换`；同名牌在牌组里有两张及以上时写 `可考虑替换 N 张`，N 是其中被标记的张数）。

### 3.8 酒馆战棋面板 `#bg-panel` (`overlay/bg/mod.rs`, `env.rs`, `offer.rs`, `heroes.rs`, `combat.rs`, `session.rs`, `pool.rs`, `pins.rs`)

1. **头部 `#bg-sub`**：按已知数据展示 `回合 N`、`酒馆 N`、`金币 N`，神祇攻防都有值时再加 `神祇 A/H`；各项为 `.sub-chip`，宽度不足时按保留优先级隐藏。
2. **今日战报条 `#bg-session` (`session.rs`)**：`战棋场均 X · 吃鸡 Y · 前四 Z · 段位 +M`（只出有值的项；Duo 局换成 `Duo 场均` / `Duo 第一` / `前二` / `Duo 分`；今日名次分布只进悬停键值表）。
3. **单列自适应环境盒 `.bg-env` (`env.rs`)**：依次展示畸变 `.bg-env-anomaly`、我方饰品 `.bg-env-trinkets`、本局有效与禁用种族 `.bg-env-tribes`、差一张三连提醒 `.want`、商店刷出已置顶随从高亮 `.pinned` 及对手 MMR。
4. **生命趋势 `.bg-hp-curve` (`bg/env.rs`)**：左侧 `svg` 绘制我方实线 `polyline.me`（`--hm-ok`）与对手虚线 `polyline.opp`（`--hm-err`）；对手优先取上一场战斗对手，没有记录时才取下家。右侧 `.bg-hp-legend` 显示我方最新采样值与对手最近一次有值的采样；没有对手采样时不画对手线及其图例。
5. **英雄与饰品选择辅助 `.bg-hero-picks` & `.bg-offer` (`offer.rs`)**：英雄候选按已有云端数据展示场均名次、前四率、第一率与云端样本；饰品 / 黑暗赠礼候选分云端与本机两栏：云端有场均时展示场均、选取率与样本（各项按数据有无显示），本机在出现或选过时展示可用的场均、选取率与「已选 / 出现」次数；没有数据的统计项不出。
6. **8 人排行榜 `.bg-hero-group` 与悬停阵容记忆 `.bg-last-board` (`heroes.rs`)**：
   - 每行 `.bg-hero-row[.next-opp][.me][.teammate]` 显示名次 `.bg-place.{top1|top4|bottom}`、头像、英雄名、下家箭头 `svg.next-ic`、血量 `.hp[.low]`、酒馆等级与最近升本回合 `.bg-tier`（`T4 ↑7`）、云端均名 `.bg-cloud-avg`。
   - 悬停任一英雄展开 `.bg-last-board`，展示其上次已知阵容随从卡片（含攻击/生命与嘲讽/圣盾词条）、多次交手时按回合倒序列出的最近至多 3 次阵容记录及本局交手次数。
7. **上次战斗阵容复盘 `.bg-combat-block` (`combat.rs`)**：可折叠展示上一场战斗我方、队友、对手的随从攻防结算快照。
8. **随从池与置顶浏览器 `#bg-pool-host` (`pool.rs`)**：顶部种族筛选芯片 + 📌 置顶操作栏 + `已置顶 ×N` 分组 + 按实际池等级生成的折叠手风琴（筛选后为空的等级不出）；每行 `.row[.pinned]` 在份数已知时显示 `共 K · 我方 N`，并带 `.bg-pin` 按钮。

### 3.9 协同与候选池浮窗、图例弹层与文字提示 (`overlay/synergy.rs`, `overlay/synergy/pool_tooltip.rs`, `overlay/legend.rs`)

> 原双窗全卡大图弹层 `#card-pop`（`overlay/zoom.rs`、`components/card_zoom.rs`）已退役并删除，悬浮层弹层职责由以下三类组件承接：

- **协同与候选池卡图浮窗 `#hm-pool-tooltip` / `#hm-played-pool` (`overlay/synergy.rs`, `overlay/synergy/pool_tooltip.rs` 及 `pool_tooltip/{anchor,dom,fetch,groups}.rs`)**：
  - 悬停带生成池 / 关联池 / 协同描边规则的卡牌行，或点击对手已使用行时，按需查询宿主详情并在锚点侧边渲染分组卡图网格（大池按每页最多 9 张分页，带翻页与费用 / 机制信息；按住配置键可锁定滚动进入 `#hm-pool-tooltip[data-scroll='1']` 交互）。
  - 悬停异步请求走 `HoverState` 单飞防重与指数退避负缓存，不因热帧 `power_revision` 抖动反复重建 DOM 或触发无界并发 IPC。
- **视觉符号图例弹层 `#legend-pop` (`overlay/legend.rs`)**：承接工具条「图例」按钮唤起的 16 项视觉符号图例（五通道色块、八枚标记图标、三种数据形状 `▲ ▼ ●`）。
- **文字提示弹层 `#hm-tip`**：承接计数器详细说明、回合耗时预算、手牌胶囊键值明细与辅助状态说明。

---

## 4 桌面主窗口规范（对应 `crates/hm-ui/src/pages/`）

1. **外壳与侧边栏 `#sidebar` (`196px`)**：
   - 顶部 `#logo` + 6 个扁平导航项 `.nav-btn[data-tab]`（`首页 / 卡组 / 卡组库 / 战绩 / 竞技场 / 设置`），无左侧粗色条，选中态采用 `--hm-accent-soft` 底、`--hm-accent-text` 字与 `--hm-accent` 图标（`components-main.css` 的 `.nav-btn.active`）。专家模式六项全露；普通模式（出厂档）只露首页 / 卡组 / 战绩 / 设置，竞技场在宿主报告有竞技场上下文或被深链点名后露出，卡组库被深链点名后露出，露出后本次会话不再收起（`app/mod.rs` 的 `nav_tab_visible`、`app/shell.rs`）。
   - 中部健康胶囊 `#health-pill` 只在异常时出现（`n 项待处理` / `n 项错误`）；底部常驻悬浮层小卡（跟随状态 + 预览 / 锁定），侧栏收成 56px 图标栏时收起。
   - 底部 `#sidebar-footer`：版本号 `#version`（点击打开「关于与数据授权说明」弹窗 `#hm-info`）+ 中英切换 `#btn-lang-quick`。
2. **首页 `#tab-status`（导航「首页」，页标题同名；`pages/status_page.rs`、`pages/status_page/home.rs`）**：
   - 页头：标题旁写当天日期，右侧是「预览悬浮层」。
   - 首启五步就绪旅程 `#onboard-card`（找炉石目录 → 写 `log.config` 并检测进程重启 → 缓存卡牌库 → 预览悬浮层 → 选择「普通 / 专家」界面模式（`uiMode`；`f0c2b884` 起替掉原 `helpLevel` 的「精简 / 推荐 / 全部」三档）并自动保存 `prevSettingsSnapshot` 供一键回滚），完成前置顶。
   - 其下从上到下：结论条 `.status-hero`（只在警告 / 出错时出现，只放修复动作；首启未完成时写“就绪 n / 5”）；当前卡组 + 今日会话（`#status-session-strip` 改成卡片）；上一局（不带筛选的第一页，可点「复盘」跳到战绩页展开那一局）+ 快捷操作（刷新卡牌、打开日志目录、导出诊断包、悬浮层设置；预览在页头，预览 / 锁定在侧栏小卡；原型的「最近 5 局」为腾体积没做，见项目外归档的 PROTOTYPE-v3 §5.2）；今日会话回顾（从战绩页搬来）；「系统状态」抬头复述健康汇总那句，四组 `.st-group`（游戏 / 数据 / 集成 / 系统，未启用项自动隐藏）正常时收起、异常时自动展开，异常项右侧提供 `.kv-act` 一键修复按钮。原今日会话指标条 `.metric-strip` 已删。
3. **卡组页 `#tab-deck` 与卡组库 `#tab-decklib` (`pages/deck.rs`, `decklib.rs`, `builder.rs`)**：
   - 7:5 双栏布局：左侧 34px `.hm-cardrow` 卡牌列表（与悬浮层共享五通道语义），右侧本套对阵胜率条 `#deck-matchup` 与我方 / 对手卡组码导入。
   - 两张导入卡是按需展开的抽屉 `details.import-drawer`，卡片标题即开关；开合记在页外，切页回来照旧；还有没提交的文字时进页就展开；空态主动作「粘贴卡组码」先展开再聚焦（v3 §5.3，`e3721376`）。
   - 卡组库「我的卡组 / 组卡器 / 环境卡组」是真分页签 `#decklib-nav`（`role="tablist"`），一次只显示一个（三组照常挂载，切走的隐藏）；行内胜率条 `.wr-bar` 与迷你费用曲线 `.mini-curve`（0–6 费与 7+，没有分析时不画）（v3 §5.4，`35f73bb8` / `8e727dda`）。卡组库支持展开法力曲线与四维迷你指标 `.deck-analysis`，内置双列离线组卡器 `#builder-section`。
4. **战绩页 `#tab-matches` (`pages/matches/`)**：
   - 页头 `#matches-views` 分段切换「对局 / 统计 / 战棋」三个视图，默认「对局」，一次只显示一个（三组照常挂载，切走的隐藏；v3 §5.5，`f6f6998f`）。
   - 顶部筛选条 `.filter-bar`（4 主筛选项 + `更多筛选 · n` 折叠行 + `清除筛选`）三个视图共用，不吸顶；口径说明收成一行加 ⓘ（`4cd73fd4`）。
   - 「对局」：4 格核心指标 `.metric-row`（总胜率、场次、连胜、战棋场均）+ 对局表 `.table`，表头吸在页头下；一次渲染 50 行，「加载更早记录」每次再放宽 50 行（取数仍按整页）；点击任意行展开三列明细（我方已出牌 / 对手已出牌 / 对局笔记）与回合时间轴回放控制器（支持逐步/自动回放与「导入对手已用牌」）。
   - 「统计」：月度胜平负堆叠趋势柱图 + 段位折线 `.rank-spark`、四宫格分桶 `.stats-grid`、原型对阵、留牌统计、归档概览。
   - 「战棋」：战棋统计卡（含八名次墙 `.bg-place-wall`）。
5. **竞技场页 `#tab-arena` (`pages/arena.rs`)**：
   - 右侧 `.arena-season` 按 **普通竞技场（5 胜 2 负制）** 与 **地下竞技场（12 胜 3 负制）** 分列统计本季场次、胜负、场均胜场与高胜套数；下方展示职业胜率梯队 `.arena-class-ladder`。
   - 左侧置顶进行中轮次卡（含「已选 N 张」计数、模式下拉、法力曲线、本手三选一 44px 双行推荐卡片与已选套牌列表）。
6. **设置页 `#tab-settings` (`pages/settings/`)**：
   - 左侧 sticky 分组导航 `.settings-nav`（**外观置顶** / 悬浮层 / 模块 / 计数器 / 系统 / 主播工具 / 数据）；分组导航只在专家模式出现，普通模式不出分组导航，外观以外的折叠组也收起，不属于专家专用（`expertOnly`）的设置行按 `normalOrder` 平铺进 `#settings-normal`；每组旁的「已改 n」数当前值偏离出厂值的行，为 0 不出，英文只写数字、悬停给全称（v3 §5.7，`3e0c111a`）。
   - 每行说明 `.setting-row > .hnt` 只占一行，悬停、键盘聚焦或搜索命中时展开全文（纯样式，读屏仍读全文；`679c3b13`）。「悬浮层缩放」0.7×–1.4×，旧值读入钳到 1.4×（ROADMAP §4 D12，`e8449604`）。
   - **外观组 (`settings.group.appearance`)**：顶部为「推荐主题」块 `.skin-featured-block`：标题行右侧是「恢复上一个」文字按钮 `.skin-restore`（没有皮肤快照时禁用），下面只给 **C+E 双态联动**（横跨两列）、**风格 C 素雅宣纸**、**风格 E 暮云水墨** 三张推荐卡，标题行与三张卡同属一个搜索单元；色盲 / 高对比等其余内置预设与自定义预设折叠在 `details.skin-more-presets`「更多主题与自定义预设」里（v3 §5.7，`a3c7c3e8`）。其下为深浅基底切换 + 纯色/背景图设置 + 强调色 6 预置色点（带色相冲突守卫）+ **不透明度 / 缩放 / 字号三滑杆** + 职业色与色盲方案 + 高级 JSON 折叠编辑器；右侧配 sticky 实时迷你预览窗 `.skin-preview`。
