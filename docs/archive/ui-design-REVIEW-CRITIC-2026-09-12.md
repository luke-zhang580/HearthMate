# FINAL-SPEC v1.0 独立批评（完整性 + 合规）

> **归档，只读。** 2026-11-06 从 `docs/ui-design/` 移入 `docs/archive/`。评审对象 FINAL-SPEC v1.0 已由 [UI-DESIGN-SPEC v2.0](../ui-design/UI-DESIGN-SPEC.md)（2026-10-15）取代，文中提到的 TS / preload / 测试文件多已随 r15 删除，本文只作历史参考。

> 对照物：DESIGN-BRIEF §2 §5 §6 §9、INVENTORY-SHORT（抽 40 条）、judges/*.md 四份「约束违反」、canvas/MOCK-DATA.md；数值复核用 contrast.py 同式（sRGB 相对亮度 / HLS 色相）。
> 结论先行：四份评审列出的全部「约束违反」在规范中都已有合规写法（附录 B）；简报 §5 硬约束整体合规。但规范内部有 2 处按字面实施即违反自身安全边界 / 简报 §5.4 的阻塞项，以及十余处会让实现者做出相反选择的自洽性缺口。**不修改 FINAL-SPEC.md，仅列发现。**

---

## 阻塞（按字面实施会违反硬约束或无法工作）

### B1 · §6.13 / §7.5 — `overlayHintsSeen` 由悬浮层写入，但悬浮层 preload 只放行 3 键
- **问题**：§6.13 规定 `.waiting-card` 的 coach 行「`overlayHintsSeen ≥3` 后不再出现（写设置，跨启动生效）」，计数与展示都发生在悬浮层 / solo 渲染进程；而 §6.1 / §7.5 明确「`OVERLAY_INPANEL_KEYS = ['overlayOpacity','overlayFontScale','clickThroughLocked']`、其余键拒绝」「全部只在主窗写」。`overlayHintsSeen` 既不在 3 键内也不是 `overlayPos*/overlaySize*` 前缀 → 主进程静默丢弃，coach 行永远出现；若为此把它加进白名单，则与 0.1 #17「最小安全面」及 §9.4 settingsSchema.test「其余键拒绝」断言冲突。简报 §5.7 同样只允许 overlayPos*/overlaySize*。
- **建议改法**：二选一并写明——(a) 计数放主进程：悬浮层发 IPC `hintShown()`，主进程 `sanitize` 后自增并落盘；(b) 改为主窗在 `overlayPreview` 切换时自增（预览是主窗触发的），solo 场景用 `localStorage` 会话计数降级。§7.5 键表和 §9.4 测试同步注明写入方。

### B2 · §5.1 §5.2 §5.3 §5.5 §4.3 §8 — 图标放进带 `data-i18n` 的 `<button>` 内，违反简报 §5.4
- **问题**：INVENTORY 证实 `#btn-refresh-cards / #btn-open-logs / #btn-import / #btn-clear-manual / #btn-import-opp / #btn-clear-opp / #btn-decklib-add / #btn-builder-* / #btn-export-csv / #btn-backup / #btn-share-image / #btn-clear-matches / #btn-http-overlay-copy / #btn-http-overlay-rotate / #fatal-banner-dismiss / #clipboard-import / #clipboard-dismiss` 的 `data-i18n` 直接挂在 `<button>` 上；`#btn-preview` 无 data-i18n 但由 render `textContent` 写入。规范却要求这些按钮带前置图标（`#btn-preview` `i-play/i-eye-off`、`#btn-refresh-cards` `i-refresh`、`#btn-import` `i-download`、`#btn-clear-manual` `i-trash`、页头三枚 secondary 图标按钮、关闭 ghost `i-close` …），且原则 3 只写了「图标永远是兄弟 `<svg>`」——对 data-i18n 在按钮本体的情况没有给出结构，按字面做就是 `[data-i18n]` 节点内放子元素，`applyI18n` 的 `textContent` 会抹掉图标；`flashStatusButton / syncActionButtons`（§4.3 说「flash 保留为降级」）也写 `button.textContent`。
- **建议改法**：在 §2.4 或 §8「按钮」行增加一条硬规则：凡要加图标的按钮，`data-i18n` **从 `<button>` 移到内层 `<span>`**（`<button id="btn-import" class="btn primary"><svg class="ic"><use href="#i-download"/></svg><span data-i18n="btn.import">导入</span></button>`），id / class 不动；所有对 `#btn-*` 写 `textContent` 的 TS（`flashStatusButton`、`flashElementText`、`#btn-preview` 文案切换、`matches.importOppDeck` 成功态）改为写 `btn.querySelector('span')`，并在 §9.2 第 2 档列出受影响按钮清单 + `dom-i18n.test`「`[data-i18n]` 无子元素」覆盖。

---

## 重要（内部矛盾 / 会导致错误实现或测试变红 / 功能落点缺失）

### I1 · §2.2 兜底公式把 `.885em` 写死到所有类
- **问题**：公式原文 `font-size: max(.885em, calc(9px / var(--overlay-scale, 1)))` 要「写在 `.pct / .cnt / .name / .gem / .sep / .sub-chip / .counter-label / .counter-val / .turn-no / .foot-pill / .bg-hero-row .name`」，但表中 `.name` 是 .92em、`.gem` .96em、`.sep / .sub-chip / .foot-pill` .81em、`.counter-label` .77em。按字面复制会把 `.name` 缩到 .885、把 `.sub-chip` 放大到 .885，字号阶自相矛盾（0.1 #19 写的是通用 `max(<em>, …)`）。
- **建议改法**：改为 `font-size: max(var(--fs), calc(9px / var(--overlay-scale, 1)))`，各类只声明 `--fs: .92em` 等；表格增列「`--fs`」。

### I2 · §3.7 §6.11 §6.15 — 悬浮层仍有 px 字号残留，与 §2.2「禁止 px 字号」及 §9.1 `tokens.test` 冲突
- **问题**：`.rune-chip` 「内符文字母 11/700」（`#deck-runes` 在悬浮层）；战棋结果「10px 标签『胜 平 负』」；主播遮罩「文字 `--hm-text` 11/600」。§9.1 规定 `tokens.test.ts` grep 断言 overlay.css 无 `font-size:\s*\d+px`——按规范写就红。
- **建议改法**：分别改 `.846em/700`、`.77em`（并纳入 I1 兜底）、`.846em/600`；§2.2 悬浮层表补这三行。

### I3 · §7.1 / §7.5 与 §7.6 — 遮罩强度下限矛盾（0 vs .3）
- **问题**：§7.1 `#set-skin-bg-mask` 「range 0–.9 … 最左段标『不建议』」、§7.5 `skinBgMask` 「0–.9」；§7.6 「图片上永远叠色罩，mask 默认 .55、**下限 .3**」。`SETTING_NUM_RANGES` 只能登记一个下限。
- **建议改法**：统一为 `.3–.9`（UI 与 schema 同值），删「不建议」段；高级层 `image.mask` 校验同下限。

### I4 · §7.1 / §7.3 / §7.2 — 「底图示例」的引用方式与大小上限互相矛盾
- **问题**：§7.1 说内置纹理「随包 assets，<300KB」；§7.3 底图示例写 `surface.image = 内置暗纹（data:，<300KB）`；§7.2 又限定 `src` 只接受 `userData/skins/**` 的 `file://` 或 `data:`，文本 ≤64KB，且 `skinAdvancedJson ≤64KB`。300KB 的 data: URI 放不进 64KB JSON；「内置只读，复制后可改」一旦复制到用户槽即超限；随包 assets 路径又不在 `userData/skins/**` 白名单内。
- **建议改法**：内置纹理走随包 `assets/skins/texture-1.jpg`，`src` 白名单增加 `app://` / 包内相对路径一种；用户复制内置预设时保留该引用不内联；`data:` 只允许 ≤48KB 的小图。

### I5 · §5.7 依赖联动 `.dep-overlay` 跨折叠组无法用 `.settings-fold:has()` 命中
- **问题**：写法 `.settings-fold:has(#set-obs-enabled:not(:checked)) .dep-obs` 以单个 `details` 为作用域；但 `.dep-overlay` 要置灰「模块组 + 外观组的三滑杆」，它们与 `#set-overlay` 不在同一个 `details.settings-fold`，选择器不命中。
- **建议改法**：作用域改 `#tab-settings:has(#set-overlay:not(:checked)) .dep-overlay`；其余 `.dep-*` 保持组内作用域即可。

### I6 · §6.1 — `.panel-tools` 绝对定位覆盖 header 右上，与 `#deck-hp` 胶囊组同位
- **问题**：header 行 1（24px）右侧是 `#deck-hp` 胶囊组（生命 / 攻击 / 法伤 / 法力四枚），工具条 22px「绝对定位覆盖 header 右上，不占高，默认 opacity .35」，两者同一区域叠放：默认态半透明按钮压在血量数字上，hover 时完全遮住；280px 宽下四胶囊 + 4×20px 按钮也放不下。
- **建议改法**：工具条锚到行 2 右端（`#deck-sub` chips 从右截断本就预留空间），或 `panel:hover` 时用工具条**替换** `#deck-hp` 的位置并把 hp 胶囊短暂上移到行 2；写明 `--body-zoom` 下的坐标。

### I7 · §6.2 §6.5 §6.9 §6.11 — 状态色 / good 色被用作品类色，违反原则 2 与 0.1 #6
- **问题**（各处）：`#deck-hp` 法伤 `i-spell` 用 **sample 色**（法伤不是「样本不足」）；§6.9 弧形 chip derived 角标 `i-sparkle` **ok 色**、§6.5 `origin-created` chip **`--hm-ok-soft` 底**（生成 ≠ good；§6.5 自己说「good 色只出现在通道 ③」、§6.3 说 marks 单色 `--hm-mark`）；§6.11 `.bg-tier` 「T5」用 **warn-text**（酒馆等级不是警告）；§6.2 `.turn-who` 我方回合用 ok-soft/ok-text（deuteranopia 方案下 ok 变蓝 = accent，「我方回合」会读成「可交互」）。
- **建议改法**：法伤 → `--hm-text-2` 或 `--hm-tone-resource`（该 token 本就为此保留）；sparkle / origin-created → `--hm-mark` 单色 + 角标；`.bg-tier` → `--hm-text`；`.turn-who` 我方 → `--hm-accent-soft` + 实心圆（accent 已定义为「当前」），或明确把「我方回合」列为 ok 的合法状态用法并在 §3.8 各方案下复核。

### I8 · §7.1 §7.3 §2.1.3 — hue 守卫只护 warn，预设 / 色点与 ok / err / sample / 品质色相撞
- **问题**（实测最小色相差）：6 色点里 绿 `#4fae6a` 与 `--hm-ok` 7°、紫 `#9a7fd0` 与 `--hm-sample` 0°、玫红 `#e0577a` 与 `--hm-err` 21°——选中后「关联线 / 选中导航 / primary 按钮」与「成功 / 示例 / 错误」同色；「深海」accent `#7fd0ff` 与 `--hm-q-diamond` 完全相同（钻石内环 = 关联线色）；「高对比」accent `#ffd60a`（旧 `--hm-yellow` 废值）与 high-contrast 方案的 warn `#ffa62b` 15°、sample `#ffd166` 8°。hue 守卫（§2.1.3 / §7.2）只检查 accent-vs-warn。
- **建议改法**：守卫扩展为 accent 对 {ok, warn, err, sample, q-diamond} 五项 ≥30°，不满足者按优先级自动微调对方或提示；6 色点改为预校验过的值（如 绿 → 青绿 `#2fa3a0`、紫 → `#7b6fd8`、玫红 → `#d94f9a`）；深海 accent 改 `#5ab6f0`；高对比 accent 改白 `#fff` + 下划线或 `#4cc3ff`。
- 【部分驳回】`q-diamond` 纳入 ≥30° 守卫不成立：规范默认 accent `#3b8de0` 与 `--hm-q-diamond #7fd0ff` 本身只差 8°（HLS 实测），青 `#30b0c7` 13°，建议的深海 `#5ab6f0` 1°、高对比 `#4cc3ff` 2°——按字面实施会拒绝默认强调色与批评自己给的替代值。钻石与 accent 靠位置通道分离（内环 / marks vs 左缘线 / 外框 / 按钮），规范改为要求二者明度差 ≥.15（默认 .55 vs .75）。其余子项采纳但值有改动：紫 `#7b6fd8` 与 sample 仍只差 13°，改用蓝紫 `#6a7fe0`（31°）；深海 accent 改 `#3f9be8`（明度 .58 vs 钻石 .75）；高对比 accent 取 `#4cc3ff`；守卫扩到 accent 对 {ok, warn, err, sample} 四项。

### I9 · §3.8 与 §7.5 — high-contrast「方案」改动表面 / 线 / 文字 / 玻璃，与「方案只换三色」矛盾
- **问题**：§3.8 开头「方案替换 `--hm-ok / --hm-err / --hm-sample` 三色及其 `-text` 派生；warn / info / accent 不换」，但 high-contrast 行「同时 `--hm-warn #ffa62b`、表面 `#000 / #111 / #1a1a1a`、`--hm-line .3`、文字 `#fff`、`--hm-text-2 .8`、玻璃 alpha ≥.7」；§7.5 映射也只写「`semanticScheme → --hm-ok / -err / -sample 三色 + warn 例外`」。用户单独在 `#set-skin-semantic-scheme` 选「高对比」（不选「高对比」预设）时，表面是否变黑无法判定。
- **建议改法**：把表面 / 线 / 文字 / alpha 钳全部移到 §7.3「高对比」预设；§3.8 high-contrast 行只保留三色 + warn 例外；`semanticScheme` 保持纯语义层。

### I10 · §7.3「主播干净」— `#00b140` 底色若铺在全屏悬浮层 body 会盖住游戏画面
- **问题**：「可选底色 `#00b140`（仅 `body` 底，不进面板）」。全屏悬浮层的 `body` 是透明穿透层，铺色即整屏绿幕盖住炉石；只有 solo 独立窗口需要绿幕。另「`overlayOpacity` 钳 1」会静默覆盖用户设置且 UI 未提示。
- **建议改法**：限定「仅 `body.solo-panel` 与主窗」，全屏层 body 永远透明；alpha 钳 1 在设置页滑杆旁显示回退原因行（复用 §7.8 机制）。

### I11 · §2.4 / §0.1 #27 / §9.1 / §9.3 / §11 #14 — 图标数「56 枚」与清单不符
- **问题**：清单实数 = 导航 6 + 状态 7 + 动作 24 + 工具 5 + 炉石 14 + 其他 11 = **67**；正文另用了 `i-chevron-up`（§6.11 重摆按钮）未入清单 → 68。M1「手绘 2 天」与 §11 #14「先用 24 枚核心」的基数都错。
- **建议改法**：清单改 68 并补 `i-chevron-up`；或合并（`i-chevron-up` 由 `-down` 旋转、`i-opacity/i-text-size/i-scale` 只在 `.tools-pop` 内用文字代替）回到 ≤60；全文数字同步。

### I12 · §10 — 新文案「约 118 键」严重低估，且多处新 UI 文案未登记
- **问题**：§10 表内逐项相加：onboard 24（写 16）、status 9（写 8）、legend 17（写 14）、skin 49（写 30）… 合计 ≈173；此外规范正文出现但表内没有的键：`pop.pinnedHint` 拆成「已固定」+ `.pop-meta` 说明句（2）、战棋 IO「复制 / 粘贴需独立窗口」、「Firestone 引擎 · 8000 次」短句、「浅色下最低 .55」、hotkey 捕获「按下组合键…」「清除」、密钥「已设置」、`hsPath` 失败原因、「背景图文件缺失」「重新选择」、「就绪 3 / 5」、`.readiness`、`streamerModeHint` 拆 3 / `clearMatchesHint` 拆 3 + 「查看恢复说明」/ `settings.hint` 拆 4、空态拆分（「尚未检测到卡组」+ 说明 + 「粘贴卡组码」、「卡组库为空」、「开始选秀后自动记录」、「开一局后自动出现」）、「统计失败」、「本套对阵 · 样本 n 场」、指标标签「今日 / 战棋场均 / 前四率」、`#health-pill` 三态、色盲安全「胜 W / 负 L」…… 估计 ≥200 键；M4「~120 条」估算失真。en-US 值全篇未给，820 宽下英文溢出无法预审。
- **建议改法**：表内按实际计数修正并补上述键；每个新键给 en 值（至少给最长者），并在 §9.2 第 2 档把「i18n 键集合 zh/en 一致且含新键」测试的期望数写死。

### I13 · 功能落点缺失（简报 §2.5「全部功能都要有位置」）
- §6.11 — **`.bg-tier-ups` 升本历史**（「T{tier} · 回合 {turn}」，简报 §4.1 点名「升本历史藏在 title」）未出现在英雄行 `.bg-meta` 规格中。建议：`.bg-tier` 胶囊 `data-tip` 键值表「升本：T4 · 回合 7」，胶囊右加 `--hm-text-3` 小字「↑7」。
- §6.11 — 金币行只写「金币 8 · 酒馆 4 级」，`bg.goldNext`「下回合 n」与 `bg.bloodGem`「血宝石 n」无去向。建议：同一 chip 内「金币 8 · 下回合 10 · 血宝石 3」，超宽走 `data-tip`。
- §5.6 — 轮次 >50 时的 `arena.showMore`「显示更多」按钮未提。建议：与战绩页同构的整宽 ghost「加载更早轮次」。
- §5 / §6.10 — **主窗 `#main-card-pop`** 及其 `.pop-gen-pager`、`.pop-cost-chip.active`（现琥珀）、`.pop-pin-hint`（现金色）全篇未点名；§6.10 只规范了悬浮层 `#card-pop` 与主窗 `#hm-tip`。建议：§6.10 加一句「`#main-card-pop` 与 `#card-pop` 共用同一套 `.pop-*` token 与 `.is-pinned` 规范，pager chip 走 `.chip`」。
- §6.13 — 局内无卡组的 `overlay.noDeck`「未检测到卡组」占位（inGame 且 deck 空）未规范（等待态只覆盖 `!inGame`）。建议：复用 `.waiting-card` 结构，图标 `i-deck`，coach 行「在主窗粘贴卡组码」。
- §5.7 — `settings.bgMmrHint` / `settings.arenaTimeSliceHint` 两条现有 hint 未归组（只说 `settings.hint` 拆 4 条）。建议：随 `#set-bg-time / #set-arena-time` 作 hint。
- §6.1 ⑦ / §9.2 ⑦ — 今日会话进 26px 底栏胶囊，但 `session.bgAvg / bgTop1 / bgTop4 / bgRating` 四项在底栏「牌库 / 手牌 / 今日 / 思考」中放不下，无溢出规则。建议：底栏只放「今日 3-1」，其余进 `data-tip` 键值表。

### I14 · §9.2 第 2 档 与 §5.5 — `#matches-cap` 去向自相矛盾
- **问题**：§9.2 写「`#winrate / #matches-cap / #matches-streak` 移入 `.metric-row`」，§5.5 写「`#matches-cap` 移到表卡 header 右 11」。
- **建议改法**：以 §5.5 为准，改 §9.2。

---

## 建议（不阻塞，但会降低规范的可执行性或与自身规则轻微冲突）

### S1 · §2.2 主窗字号阶缺 14 与 28 两级
- §5.4 `.decklib-name` 14/600、§5.5 `.match-deck-name` 14/600、§5.6 `.arena-run-hero` 14/600、§8 空态标题 14/600、§5.4 `#builder-meta` 计数 28/600——阶表只有 13 / 15 / 20 / 32。建议：增「列表标题 14 / 18 / 600」一级，`#builder-meta` 改 20（次指标）或 32（主指标）。

### S2 · §2.2「700 只给费用宝石、pct、结果、指标大数」与多处 700 冲突
- 同节表内 `.counter-val .885/700`；§3.7 符文字母 700；§6.7 `.hand-chip` 数字 .885em/700；§6.9 弧形 chip .9em/700；§8 同。建议：规则改为「700 只给数字（费用 / 数量 / 概率 / 指标）与结果字」，或把 chip / 符文降 600。

### S3 · §2.1.2 `--hm-text-3` 3.8:1 用于 11px 标签不满足 AA
- 实测 `#727274` on `#151517` = 3.80:1；规范说「只用于 ≥12px 辅助文字与图标」，但 §2.2「标注 11/500」、`#version` 11、指标标签 11/400、表头 11 都指定 text-3；WCAG 正文（<18.66px 粗 / 24px）要求 4.5:1。建议：text-3 提到 `.5`（≈4.6:1）或 11px 标签改 text-2。

### S4 · §2.1.3 / §3.8 — 色相数值与阈值口径不一
- 「warn 与 sample 221°」应为最小角距 139°；deuteranopia 行把 warn 改 `#f0d24a` 后与 bad `#e07b1d` 仍只差 20°（< 守卫阈值 30°），靠明度解释。建议：守卫定义为「色相差 ≥30° 或 (色相差 ≥15° 且 L 差 ≥.3)」并把 221 改 139。
- 【部分驳回】建议的豁免子句「L 差 ≥.3」本身也放不过这一对：HLS 实测 warn `#f0d24a` L=.62、bad `#e07b1d` L=.50，差 .12（规范原文写的「.65 vs .30」是错的，已改）。守卫定义已按建议写入 §2.1.3（含该子句），deuteranopia 行改为明示「按守卫定义属豁免边缘，方案内靠明度 + 形状区分」，而不是宣称通过守卫。221 → 139 已改。

### S5 · §2.1.1 — `--hm-surface-2` 未定义
- §5.5 明细行 `.side`「对手」用 `surface-2`，token 表只有 surface-1 / hover / active / 3。建议：改 `--hm-surface-hover` 或补定义 `rgba(255,255,255,.065)`。

### S6 · 示例数据与 MOCK-DATA 不一致
- §5.5 胜率副行「131-102（2 平）」：233 场 − 131 胜 − 2 平 = **100 负**，应为「131-100（2 平）」。
- §6.2 副标题示例「12-8」本机战绩 MOCK 无来源（MOCK 只有对手历史交手 1-2）；§5.2 今日会话「3-1」MOCK 未给（当日 6 行样本为 2-1）。建议：MOCK 补两值或规范改用「—」。
- §6.2 头部示例用「✧+1」表示法伤、§6.3 用「镜像 ✧」表示 `i-sparkle`——规范自己的示例复现了简报 §4.4 的「✦ 双义」；建议示例统一写图标 id。

### S7 · 0.2 否决表未记录对美学评审「明确拒绝左缘 2px 关系线」的越权裁决
- 美学评审原文「明确拒绝：C 的行底 2px .row-bar 与左缘 2px 关系线」，规范 0.1 #12 采纳通道 ①（左缘线，只用 accent）而 0.2 只否决了「上色」。裁决顺序允许（局内 > 美学），但应在 0.2 增一行「左缘线保留（accent 单色）——局内 > 美学」以免后续评审再提。

### S8 · §6.4「B 阶段区块同一时刻最多 1 个」与对手面板矛盾
- §6.7 / §6.8 对手面板同时有 B 级「奥秘 · 可能 3/6」与 B 级「手牌 4」。建议：注明互斥规则仅适用于卡组面板；对手面板奥秘为 B、手牌为 L1 常显区（非 B）。

### S9 · 原则 5 / §2.3 与若干细节冲突（应写成显式例外）
- §7.1 预设卡片选中「2px `--hm-accent-line` 外框」 vs §2.3「2px 只给职业顶线 / 品质内环 / 左缘线 / focus」。
- §6.2「我方回合时整行底 `--hm-ok-soft` 4% 渐变」（280px）与 §8 滑杆「已填 accent（linear-gradient 按 value）」（160px） vs 原则 5「面积 >120px 的线性渐变」禁令。
- §3.3 `.pop-art` `drop-shadow(0 0 8px <彩色>)` vs 原则 5「blur>0 且非黑色的发光」。
- 建议：三处或改写（选中框 1px + `i-ok-f`；回合行用纯色 4%；滑杆用两段 div）或在原则 5 追加「硬边双色 gradient、弹层卡图光晕」例外。

### S10 · §7.5 `color-scheme` 覆盖只写 `documentElement`
- 测试锁 `html, body { color-scheme: dark }` 对 body 也有声明，`document.documentElement.style.colorScheme='light'` 不会覆盖 body 自身声明。建议：JS 同时写 `document.body.style.colorScheme`。

### S11 · §5.2 第 5 步「精简」关闭 `showSession` 的副作用未提
- INVENTORY：`showSession` 同时控制主窗状态页今日会话摘要；精简档会让 §5.2 `.metric-strip` 首格变「—」。建议：精简档不动 `showSession`，或 `.metric-strip` 改读独立数据源。

### S12 · §5.2 与 §5.7 — 「信息量」分段在设置页的语义不清
- §5.2「只在 `onboardingDone=false` 首次显示时改写既有设置」，§5.7 系统组又放「信息量：精简 / 推荐 / 全部 `.seg`（与首启第 5 步同源）」。设置页里再选是否改写 show* / counterModes？建议：明确「设置页 seg 每次切换都改写，且每次改写前刷新 `prevSettingsSnapshot`」。

### S13 · §7.5 `skinPreset` kind「enum/str」二义
- 值域含 `custom:<slug>` 不能是 enum。建议：kind `str` + 校验正则 `^(slate|ink|…|custom:[a-z0-9-]{1,32})$`。

### S14 · §6.1 工具 3「锁定穿透」反馈落在主窗 toast
- 用户在游戏内，主窗在后；且悬浮层触发主窗 toast 需新增 IPC（未列入 ⑧）。建议：反馈以悬浮层 `.tip` 行（已有）为主，主窗 toast 作次要并把 IPC 列入 ⑧。

### S15 · §5.1 `.k` 由 HTML 直接写默认中文
- 英文用户首屏会先闪中文再被 `applyI18n` 覆盖（与现状英文占位相反）。建议：占位仍用 en 或用 `.skel` 条。

### S16 · §2.1.4 / §8 — 按钮圆角 6 与旧名 `--radius-sm` 8 的落地写法未点明
- 落地评审已指出这是过渡期高风险点。建议：§8 按钮行明写 `.btn { border-radius: var(--hm-radius-sm) }`（不是 `--radius-sm`），并在 tokens.test 加断言。

### S17 · §6.11 `.bg-env` 与 §6.12 舞台等处用 px 尺寸未标 `--body-zoom`
- §2.3 总则写了「悬浮层全部 `calc(N × var(--body-zoom,1))`」，但 §6.11 一段密集写「chip 20 / 16px 圆卡图 / 30px / 26px / 3px」等裸 px，实现者易漏。建议：在 §6 开头重申一次并对 §6.11 抽查。

### S18 · §4.2 / §6.2 — 「样本 n」与 §9「示例统一『示例』标签」外，`sample` 态既表示「示例数据」又表示「样本不足」
- 六态表把两者合并为 sample（○），但 4.2 又靠文案区分；deuteranopia 下 sample 变黄 `#c9b52e` 与 warn 改后的 `#f0d24a` 仅 3° 之差（都黄）。建议：deuteranopia 方案 sample 改紫灰保持（`#a394c9` 已用于 tritanopia）或 warn 改橙。

---

## 附录 A · INVENTORY-SHORT 抽样 40 条落点核对

| # | 元素（INVENTORY） | 规范落点 | 结果 |
| --- | --- | --- | --- |
| 1 | `#logo .logo-gem` 渐变 + 阴影 | §5.1 去渐变、accent-soft | ✓ |
| 2 | `#version` 11px tabular | §5.1 `#sidebar-footer` | ✓ |
| 3 | 托盘 / 全局热键 / 任务栏闪烁 / DevTools | §5.1「主进程能力不改」 | ✓ |
| 4 | `#st-mem-arena-row` 侧车牌集帧 | §5.2 集成组 | ✓ |
| 5 | `#st-http-token-row` | §5.2 集成组 | ✓ |
| 6 | `status.tip` 独占全屏提示 | §5.2 游戏组底 `.note.info` | ✓ |
| 7 | `#fatal-banner` + `fatal.ts` 内联兜底 | §4.3 Banner | ✓（B2：dismiss 按钮图标结构） |
| 8 | `#clipboard-banner` 导入成功只写卡组页 | §4.3 横幅自身变 ok 1.6s | ✓ |
| 9 | `#main-card-pop` `.pop-gen-pager` / `.pop-cost-chip` 琥珀 | 未点名 | ✗ I13 |
| 10 | `#deck-meta span.deck-meta-rest` 纯文本拼接 | §5.3 chip 化（第三档） | ✓ |
| 11 | `#deck-matchup` `.bar-row` 72px | §5.3 | ✓ |
| 12 | 备牌 `.deck-sep` / 获得洗入 / `.deck-row.unknown` | §5.3 | ✓ |
| 13 | `#opp-deck-import` 四件 | §5.3 对手卡同构 | ✓ |
| 14 | `#btn-decklib-retry` 隐藏重试 | §5.4 | ✓ |
| 15 | `.decklib-edit-form` 三 input | §5.4 | ✓ |
| 16 | `#builder-code` readonly + `#builder-msg` 无色 | §5.4 三态 + 复制 | ✓ |
| 17 | `#match-filter-duration` 等 10 控件 | §5.5 `.filter-bar` 4+6 | ✓ |
| 18 | `#matches-io-msg` 共享槽 | §5.5 toast + 行内双写 | ✓ |
| 19 | `#matches-rank-chart` 段位折线 | §5.5 `svg.rank-spark` | ✓ |
| 20 | `.bg-place-wall` `height:60px` 锁 | §5.5 / §9.4 | ✓ |
| 21 | 「导入对手已用牌」按钮成功态 | §5.5 明细行 | ✓（B2） |
| 22 | 回放 `data-replay` 三按钮 + 自动 | §5.5 | ✓ |
| 23 | 分享图 canvas 调色板 | §5.5 `share.ts` 读 computed | ✓ |
| 24 | `arena.showMore` >50 轮次 | 未点名 | ✗ I13 |
| 25 | `.arena-ref` Top30 折叠 + `refSub` | §5.6 | ✓ |
| 26 | `.arena-mode-select` 未选 disabled 占位 | §5.6 warn 边 | ✓ |
| 27 | `#set-updates-nosource` | §5.7 系统组 | ✓ |
| 28 | `settings.bgMmrHint`（无控件说明） | 未归组 | △ I13 |
| 29 | `#counter-modes-search` + 54×2 select + 对手 disabled | §5.7 计数器 | ✓ |
| 30 | `#btn-http-overlay-copy / -rotate` + `#set-http-overlay-url` kv | §5.7 主播工具 | ✓ |
| 31 | `#btn-reset-overlay` 在数据组 | §5.7 移入悬浮层组 + modal | ✓ |
| 32 | `overlayPosStreamerMaskBg` 比例坐标 | §6.15 | ✓ |
| 33 | `#deck-runes .rune-chip` | §3.7 / §6.2 | ✓（I2 px） |
| 34 | `.placeholder` 告警 ×4 | §6.4 `.alert-line` | ✓ |
| 35 | `.sep.session-recap` 今日会话（含 bgAvg/Top1/Top4/Rating） | §6.1 ⑦ 底栏胶囊 | △ I13 溢出 |
| 36 | `.draw-stats-badge` ×7 + `.mana-curve-col` | §6.4 C 级 | ✓ |
| 37 | `.grave-pool-badges` | §6.4 | ✓ |
| 38 | `.hand-chip` `data-possible-*` 池弹层 | §6.7 / §6.9 | ✓ |
| 39 | `.secret-trig.cond` / manual `↺` | §6.8 | ✓ |
| 40 | `.bg-tier-ups` 升本历史 | 未点名 | ✗ I13 |
| 41 | 战棋金币行 `goldNext / bloodGem` | 部分 | △ I13 |
| 42 | `.bg-combat-tools` ×4 + `.bg-board-io` + `.bg-resim-moves` | §6.11 | ✓ |
| 43 | `.bg-pool-chips` 部落筛选 + tier 手风琴 | §6.11 ④ | ✓ |
| 44 | `#arena-draft-handle` ⠿ | §6.12 `i-drag` | ✓ |
| 45 | solo `#arena-draft-panel` 礼包缩进 | §6.12 | ✓ |
| 46 | `#overlay-fatal` | §10 | ✓ |
| 47 | 局内空卡组 `overlay.noDeck` | 未点名 | ✗ I13 |
| 48 | `.hand-chip-arc` Sumana 15px | §6.9 系统字 .9em | ✓ |

40 条核心 + 8 条补充：✓ 40 / △ 4 / ✗ 4。重点项（54 计数器矩阵、主播四件套、清除战绩、Top30、随从池 / 生命曲线 / 环境行、组卡器、剪贴板横幅、独立窗口、DK 符文、品质、今日会话、回放、分享图、CSV / 备份）全部有落点。

## 附录 B · 四份评审「约束违反」→ 规范合规写法对照

| 评审 | 违反项 | 规范位置 | 状态 |
| --- | --- | --- | --- |
| 局内 A/B/C/D | §5.7 白名单放宽（12 键 / 4 键 / 3 键 / 前缀 5 键） | §6.1 三键显式枚举 + IPC 退化；0.2 #3 | ✓ |
| 局内 A/B/D | §9 `.pop-pin-hint` 11 字胶囊 | §6.10「已固定」3 字 + `.pop-meta` | ✓ |
| 局内 C | 职业色带默认 transparent | §3.1 色带保留；0.2 #11 | ✓ |
| 落地 A | `.card-row` 字面锁 | §5.4 / §9.4 六条字面保留 | ✓ |
| 落地 A/B | `--hm-glass-min` / `--hm-alpha-floor` 变量化 | §2.1.1 字面 `.4`；浅色 JS 钳；§9.1 断言 | ✓ |
| 落地 A/B/C/D | CSP `img-src file:` | §7.5 只加 img-src + 主进程复制到 userData | ✓ |
| 落地 B | `style-src file:` | 0.2 #31 否决 | ✓ |
| 落地 B | ready-chip 6s / 结算 8s 改主进程显隐 | §6.13 否决；`overlayPolicy.test` 不改 | ✓ |
| 落地 C | `.row-bar` 归档失实 | §11 #2 v2 开放项（TS 档） | ✓ |
| 落地 C | 28px hover 说明条改面板高度 | 0.2 #12 否决 | ✓ |
| 落地 D | 嵌套 `skin:{}` / `data-setting=skin.*` | §7.5 扁平键 + 新 kind | ✓ |
| 落地 D | 弧形 chip transform 锁 | §6.9 hover 只加外环 | ✓ |
| 落地 D | `.panel-quick` 原生 range | §6.1 点击循环分段 | ✓ |
| 落地 D | `.hm-tip` 在 `.panel` 内被裁 | §6.10 `#card-pop` 文字模式；§11 #12 `.tools-pop` 锚定 | ✓ |
| 引导 D | 全屏层 textarea（focusable:false） | §6.11 仅 solo 渲染 | ✓ |
| 引导 D | `#set-extra-windows` 无落点 | §5.7 悬浮层组 | ✓ |
| 美学（非约束）明确拒绝 | 左缘 2px 关系线 | 0.1 #12 采纳（只 accent） | △ S7：裁决未记录 |

## 附录 C · 自洽性专项核对结果

- token 一处定义多处引用：除 `--hm-surface-2`（S5）外，正文引用的 `--hm-*` 均在 §2.1 / §3 定义或按「`-soft/-line/-text` 派生」规则可推导。
- 字号阶：主窗缺 14 / 28 两级（S1）；悬浮层兜底公式字面 `.885em` 错（I1）；三处 px 残留（I2）。
- 示例数据：与 MOCK-DATA 一致，除「131-102」「12-8」「3-1」（S6）。
- alpha 下限：`--hm-glass` 全篇字面 `.4`，浅色 / 高对比 / 主播干净均通过 JS 钳，未见变量化 ✓（0.2 #2 亦引用了 `--hm-glass-min` 仅作否决项）。
- 图标兄弟规则：nav、`.kv`（CSS mask）、`.k`、`#opp-title` 合规；`#btn-*[data-i18n]` 与 `#fatal-banner-dismiss / #clipboard-*` 不合规（B2）。
- i18n 新键：只给 zh，计数与实际不符，多处新文案未登记（I12）。
