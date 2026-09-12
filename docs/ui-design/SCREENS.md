# HearthMate 设计画布 · 画板计划（SCREENS v1.0，2026-09-12）

> 依据：`final/FINAL-SPEC.md`（唯一规范）+ `canvas/MOCK-DATA.md`（唯一示例数据）+ `final/TOKENS.css`（唯一样式源）。
> 供多名作者并行绘制：每块画板一个 `<Name>.dc.html`，互不依赖；作者只需读本文对应条目 + 规范引用条款。

## 0 通用约定（每位作者必读）

| 项 | 约定 |
|---|---|
| 文件格式 | `<Name>.dc.html`（Design Component），头部保留 `<script src="./support.js"></script>`；静态画板不写 `data-dc-script`。根元素固定尺寸 = canvas.json 的 `w×h`，并给根元素显式底色（surplus 区域画底色，不得裁切）。 |
| 样式 | 把 `final/TOKENS.css` 全文粘进 `<helmet><style>`（不改值、不加外部字体）。悬浮层画板在 `<html>` 上写 `data-host="overlay"`（--hm-surface-rgb 变 15 16 22）；浅色画板写 `data-base="light"`；frame 职业表写 `data-class-scheme="frame"`。主窗画板 `<html>` 不带 data-host。 |
| 主窗尺寸 | 1440×900 起（侧栏 196 + 内容区 `.tab` max 1240、padding 24 28）。需要展示长页时加高，不加宽。 |
| 悬浮层尺寸 | `.panel` 280 宽、13px 基准、`--panel-alpha .86`、`--body-zoom 1`、`--overlay-scale 1`；面板叠在 **游戏画面示意** 上：用 `canvas/board.svg`（1600×900，10 KB，`--image board.svg` 后 `background: url(./board.svg) center/cover`）。不得用木纹贴图做 UI 本身（§1-5）；board.svg 只是「窗外的游戏」。 |
| 卡图 | 从 `assets/out/` 引用，文件名精确匹配：行 tile `tile-<ID>.jpg`（256×59），`.row` 上 `style="background-image:url(./tile-CS2_029.jpg)"`；头像 `hero-HERO_01…09.jpg`（96×96，战棋 8 英雄 + 竞技场轮次头像的占位，按名次顺序取 01–08）；大图 `render-CS2_029.webp`（火球术）、`render-EX1_559.webp`（安东尼达斯）。全部 ≤15 KB，总量 408 KB，可整套 `--image`。 |
| 图标 | 只用 `canvas/icons.svg` 里的 `<symbol id="i-*">`（85 枚，含规范 56 枚 + `i-chevron-up / i-tri-up-f / i-tri-down-f / i-dot-f / i-ring / i-crown / i-skull / i-secret / i-hand / i-hourglass / i-tier-up / i-coin / i-tribe / i-bolt / i-keyboard / i-palette / i-image / i-json / i-ok / i-warn / i-err / i-info / i-degraded / i-heart`）。用法：把用到的 symbol 复制进画板顶部 `<svg hidden>`，再 `<svg class="ic"><use href="#i-lock"/></svg>`。禁止 emoji / Unicode 当图标（§1-5）；▲▼●?○ 走 `.shape` 类。 |
| 数据 | 只用 MOCK-DATA：冰法 · 标准 vs 猎人 Rexxar#3124，回合 6，火球术 10.5%，战绩 56.3%（131/233），战棋回合 9，竞技场 12/30。 |
| 状态标注 | 每块画板右下角留 24px 高「状态条」区域（`--hm-text-3` 11px），列出本画板展示的状态（hover / 空态 / 降级 / 示例）。hover 态用「在旁边复制一份同元素并加 hover 样式 + 标签『hover』」的方式表现，不依赖真实指针。 |
| 文案 | §10：第二人称「对手」、「我方」；徽章 ≤4 字、HUD 标签 ≤6 字；全角括号；数字与汉字间半角空格；空态说明体。 |
| 禁止 | §1-5 清单：木纹 / 花纹 / 双线框 / 发光 / 文字渐变 / 衬线字 / 左侧色条 / 第二强调色 / hover 放大 >1.02。 |

画布共 5 页：`Flows`（主窗）/ `Overlay`（悬浮层）/ `Skin`（皮肤）/ `Components`（组件）/ `Alternates`（备选）。坐标全画布唯一（各页不重叠），行间 ≥120、列间 ≥80。

---

## 1 页 Flows · 主窗（F-01 … F-09）

### F-01 `Main.dc.html` — 状态页（含首启就绪旅程） · 1440×1100 · (0, 0)
入口画板（必须叫 Main）。`<html>` 无 data-host。
- **侧栏 196**（§5.1）：`#logo`（`.logo-gem` 22 + `i-deck` 14 accent + 「HearthMate」13/600）；6 个 `.nav-btn`（状态 / 卡组 / 卡组库 / 战绩 / 竞技场 / 设置，图标 `i-status i-deck i-library i-matches i-arena i-settings`），「状态」为 `aria-current`（底 surface-active、图标 accent，无左色条）；中部 `.readiness`「就绪 3 / 5」+ 4px accent 进度条（旅程未完成时替代 `#health-pill`）；底部 `#version`「v0.9.1」+ `#btn-lang-quick` ghost。
- **`.page-head`** sticky 56：h1「状态」+ `.page-tools`（`#btn-preview` primary `i-play`「预览悬浮层」/ `#btn-refresh-cards` secondary `i-refresh` / `#btn-open-logs` secondary `i-folder`）。
- **`#onboard-card`**（§5.2 五步）：标题「五步开始」+ 右上 ghost「不再显示」。五行 40px：① 找到炉石安装目录 — 完成（ok 实心圆 + `i-ok-f`）「D:\Hearthstone」；② 写入日志配置 — warn「已写入 · 重启炉石后生效」+ 动作「我已重启」；③ 卡牌库 — 完成「12,431 张 · 已缓存」；④ 预览悬浮层 — 未完成（空心序号圆）+ 动作「预览」；⑤ 你想要多少信息 — `.seg`「精简 / 推荐 / 全部」（推荐选中）+ 三段 12px 说明「只留卡组列表与回合 / 常用区块与计数器 / 所有区块常显」。
- **`.status-hero`**：28px `i-warn-f` + 15/600「日志配置已写入，重启炉石后生效」+ 右三按钮（同页头，可复用）。
- **四组 `.st-group`**（§5.2）：
  - 游戏：`#st-hspath`「安装目录 · D:\Hearthstone」ok；`#st-logsdir`「日志目录 · …\Logs」ok；`#st-process`「炉石进程 · 运行中 (PID 18240)」ok；`#st-scene`「场景 · 对局中」ok；`#st-logconfig`「日志配置 · 已写入 · 重启炉石后生效」warn + `.kv-act`「我已重启」；组底 `.note.info`「炉石运行时自动读取日志…」。组标题右 chip「1 项注意」。
  - 数据：`#st-cards`「卡牌库 · 12,431 张 · 09-12 更新」ok；`#st-update-row`「版本 · v0.9.1 新增 3 项 · 查看」info；`#st-store-row`「战绩存档 · 正常 · 233 场」ok；`#st-pending-matches-row`「待写入 · 3 场对局待写入 · 稍后自动重试」warn；`#st-ingest-row`「日志事件 · 缺失 2 条 · 本局计数可能偏差」err；`#st-local-unresolved-row`「本地玩家 · 未识别 · 面板可能错位」unknown（虚线下划）+ `.kv-act`「了解原因」。组标题 chip「3 项注意」。
  - 集成：`#st-obs-row`「OBS · 未连接 · 检查密码」warn + `.kv-act`「去填密码」；`#st-cloud-row`「云端数据 · 已启用 · 最近 2000 条」info；`#st-mem-row`「内存侧车 · 未读到数据 · 重启炉石后重试」unknown + `.kv-act`「重试」。其余行 `.hidden`（画板上不画）。
  - 系统：`#st-hotkey-row`「热键 · Alt+H」ok；`#st-autolaunch-row`「开机启动 · 关」（右 11px「正常」）。
- **`.metric-strip`**：`#st-session-row` 首格 32/700「3-1」+ 11/400「今日」；「战棋场均 3.6」「前四率 68%」`.metric.mini`。
- **画板底部附加条（y≥960）**：五步全绿后的折叠行 32px「已就绪 · 重看引导」+ 侧栏 `#health-pill` 三态并排小样：`i-ok-f`「运行正常」/ `i-warn-f`「2 项待处理」/ `i-err-f`「未找到炉石」。
- 规范条款：§5.1、§5.2、§4.1、§4.2（日志丢事件 / 待落库 / OBS / 侧车 / 本地玩家未识别 / 需重启）、§8（.kv / .metric / .btn）。
- 必须出现：warn + err + unknown + info + ok 五种行；`.kv-act` 至少 4 个；折叠态；readiness 进度；空值 `.skel`（在 `#st-scene` 旁画一个 60×12 骨架标「加载中」）。

### F-02 `Deck.dc.html` — 卡组页 · 1440×900 · (1520, 0)
- 页头 h1「卡组」。≥1100 两列 7/5（§5.3）。
- 左 `#deck-info`：`b`「冰法 · 标准」17/600；chip 序列：「自动识别」`.chip` · `.klass-tile` 24（MAGE）+「法师」·「标准」·「30 张」·「剩余 19」·「手牌 5」·「尘 5,120」· W-L 胶囊「12-8」；`.note.unknown`「抽牌概率不可靠 · 卡组与手牌不一致」（作降级示例，放在列表上方，标签「降级示例」）。
- `#deck-cards` 用 `.hm-cardrow` 34px（gem 28×34 数字 13/700）按费用列出 MOCK 全部 23 种卡（含 tile 卡图）：镜像 1 ×1 + marks `i-sparkle`（衍生）pct 5.3%；冰枪术 ×2 10.5%；奥术飞弹 ×1；法力浮龙 ×0 `depleted`（删除线）；寒冰箭 ×2；奥术爆裂 ×1；巫师学徒 ×1 `q-1` 金内圈 + `i-star-f`；血法师萨尔诺斯 ×1 传说金渐变 + 星 + `q-2` 钻内圈 + `i-diamond-f`；狗头人地卜师 ×2；奥术智慧 ×1；寒冰护体 / 寒冰屏障（史诗紫）/ 法术反制（稀有蓝）各 ×1（奥秘）；火球术 ×2 10.5%；变形术 ×1；水元素 ×1；碧蓝幼龙 ×2（蓝）；暴风雪 ×1（蓝）；烈焰风暴 ×1；安东尼达斯 ×1 金 + `q-3` 粉内圈 + `i-brush-f`；拉格纳罗斯 ×1 金；阿莱克丝塔萨 ×1 金；炎爆术 ×1 紫。`.deck-sep`「获得 / 洗入」分隔镜像（衍生）。
- 右 sticky：`#deck-matchup`「本套对阵」h2 + 右「样本 100 场」；`.bar-stats`：vs 猎人 48% ●（41）、vs 战士 62% ▲（37）、vs 法师 55% ●（33）、vs 圣骑士 60% ▲（30）、vs 潜行者 51% ●（28）、vs 术士 57% ▲（26），label 前 `.klass-tile.sm` 16。导入卡「导入卡组码」textarea 72 + `#btn-import` primary `i-download`「导入」/ `#btn-clear-manual` secondary `i-trash`「清除」+ `#import-msg` `.form-msg.ok`「已导入为当前卡组」；对手卡同构（`#btn-clear-opp` disabled）。
- 画板下方 240px 附加区：`.empty-state`（`i-deck` 32「尚未检测到卡组」+ 说明「开一局或粘贴卡组码后自动出现」+ primary「粘贴卡组码」）。
- 规范：§5.3、§6.3（主窗 34px 版）、§3.2（宝石示例四金三紫四蓝）、§3.3、§4.2（概率不可靠）、§8。
- 必须出现：depleted、q-1/2/3、传说星、衍生 mark、unknown note、空态、disabled 按钮、hover 行（复制一行标 hover）。

### F-03 `DeckLib.dc.html` — 卡组库 + 组卡器 · 1440×1200 · (3040, 0)
- 页头 h1「卡组库」+ `.seg` 导航「我的卡组 / 新增卡组 / 组卡器」（我的卡组选中）。
- 左 8 列 `#decklib-list`：3 条 `.decklib-item` 56px：① `.klass-tile` 28 MAGE +「冰法 · 标准」14/600 + 第二行「法师 · 12-8 胶囊 · 60% ▲」+ tags「天梯」「本季」+ notes「对猎人换掉镜像」；右「使用」primary + 4 个 28px ghost（`i-copy i-matches i-edit i-trash`，删除红字）；② HUNTER「野兽猎」· 战绩 `.skel` 48×12（加载）；③ PRIEST「宇宙牧」· `i-warn-f`「统计失败」+ ghost「重试」。展开 ① 的 `.deck-analysis`：四格 `.metric.mini`（尘 5,120 / 法术 17 随从 13 / 传说 4 / 符文 —）+ 法力曲线 `mkCurveChart`（0…7+：0,4,6,3,3,2,1,4 柱高 56、柱顶数字）。
- 右 4 列 sticky 新增表单卡：`#decklib-name`、`#decklib-code` textarea、`#btn-decklib-add` primary「新增」/ `#btn-decklib-save-current` secondary「保存当前卡组」+ `#decklib-msg` `.form-msg.err`「卡组码无法解析 · 检查是否完整」+ `#btn-decklib-retry` ghost。
- 整宽 `section#builder-section`：`.toolbar` 40（`#builder-hero` select 前缀 `.klass-tile` + 格式 / 类型 / 稀有度 / 费用 4 个 120 select + `#builder-search` `i-search` 前缀「搜索卡牌…」）；`#builder-results` 2 列 `button.card-row`（.hm-cardrow 34）12 行（用冰法卡 tile），其中一行标 hover、一行标 focus-visible（2px accent outline）、一行标「刚加入 120ms accent-soft 闪」；草稿栏 sticky：`#builder-meta`「24 / 30」28/600 + 32px 环形 SVG（stroke 3 accent，80%）+ 小曲线高 40；`#builder-list` 30px 行 ×6（gem + 名 ×count + 「−」24 ghost）；按钮 `#btn-builder-encode` primary「生成卡组码」/ 保存 / 复制 / 清空（ghost 红字）；`#builder-msg` ok「已复制卡组码」；`#builder-code` readonly 12px 底 surface-3 + 复制图标按钮。
- 底部 `#decklib-empty` 小样：`i-library`「卡组库为空」+「新增卡组」「保存当前卡组」。
- 规范：§5.4、§6.3、§8（.seg / 表单 / 骨架 / 空态）、§9.4（`.card-row` 六条字面锁）。
- 必须出现：loading 骨架、统计失败、form-msg err + ok、hover / focus / 刚加入三态、空态。

### F-04 `Matches.dc.html` — 战绩页 · 1440×1300 · (0, 1320)
- 页头 h1「战绩」+ `.page-tools`（`#btn-export-csv` `i-download` / `#btn-backup` `i-upload` / `#btn-share-image` `i-share`，secondary 图标按钮）；`.note.info`「基于最近 2000 条活动集」。
- `.filter-bar` 一行 40：模式 / 我方职业 / 对手职业 / 结果 4 个 select（浮动 11px 标签）+ `#btn-filter-more`「更多筛选 · 2」+ 右端「清除筛选」ghost；第二行展开示意（格式 / 月份 / 先后手 / 时长 / 对手 / 笔记 `input[type=search]`）。
- `.metric-row` 4 格：胜率「56.3%」▲ + 副行「131-102（2 平）」；场次「233」+「最近 2000 条」；连胜「4 连胜」ok 胶囊 + `i-ok-f`；战棋场均「3.6」。
- 趋势卡：图例（胜 ok / 平 tie / 负 err 8px 方块）+ 六柱堆叠 `.bar-stack`（04 31/52%、05 42/55%、06 38/58%、07 44/54%、08 47/59%、09 31/58%），柱 18 gap 6，底轴 + 3 条网格 + 左 0 / 50% / max；一柱标 hover `data-tip`「2026-08 · 47 场 · 59%」（画 `#hm-tip` 在旁）。段位折线 `.rank-spark` 56 高 + 末点「钻石 5」。
- `.stats-grid` 四格：按我方职业（法师 61% ▲ 75 / 猎人 52% ● 44 / 术士 49% ● 38 / 牧师 58% ▲ 31 / 德鲁伊 55% ● 22 / 其他 50% ● 23）；对阵职业（vs 猎人 48% ● 41 / vs 战士 62% ▲ 37 / vs 法师 55% ● 33 / vs 圣骑士 60% ▲ 30 / vs 潜行者 51% ● 28 / vs 术士 57% ▲ 26）；战棋卡（`.metric.mini` ×4：场均 3.6 / 前四 68% / 第一 19% / 32 场 + `.bg-place-wall` 60px 八列 1–4 ok 5–8 err + 英雄表首列 20px 圆头像 `hero-HERO_01…03.jpg`）；第四格「按模式」（排名 / 竞技场 / 战棋 三行 `.bar-stats`，数值自拟须标「示例」chip）。
- 对局表 `.table` 6 行（MOCK 对局表 1–6）：列 时间 / 模式 / 对阵（`.klass-tile.sm` + 职业 + 对手 ID）/ 结果（胜 ok 700 / 负 err 700 / 战棋「#2」）/ 回合 / 时长 / 先后手 / `i-note`；第 1 行 hover + 展开明细行（三列：我打出的牌 8 张 tile 行 / 对手打出的牌 5 张（奥术射击、食腐鬣狗、动物伙伴、杀戮命令、饥饿的秃鹫）/ 笔记 textarea 100 + `.match-note-hint` `i-ok-f`「已保存」）；明细顶 `.match-deck-name`「冰法 · 标准」+ chips「排名 · 标准 · 先手」+ `.btn-row`「导入对手已用牌」secondary（成功态加 `i-ok-f`）；时间轴 `.match-timeline-turn` sticky 11/600 + 24px `.match-timeline-play`（「我方」accent-soft 胶囊 / 「对手」surface 胶囊），一条 `.current`；回放组（逐步 / 上一步 / 下一步 / 自动 28px + 「3 / 18」）。表头右 `#matches-cap`「显示 233 / 233」+ `#matches-click-hint`「点击行展开」；底 `#btn-matches-more` 整宽 ghost「加载更早记录」。
- 底部两个空态小样：有筛选 `i-filter`「没有符合筛选条件的对局」+「清除筛选」；无记录 `i-matches`「还没有对局记录」+「开一局后自动出现」；表格 `.is-loading` 5 行骨架小样。
- 规范：§5.5、§3.6、§8（表格 / 图表 / 指标卡 / bar-stats）、§9.4（`.matches-filters input[type='search']`、`.bg-place-wall{height:60px}`）。
- 必须出现：▲●▼ 形状、tie 色、hover 行、展开明细、`.current`、note 三态之一、两种空态、骨架、tooltip。

### F-05 `Arena.dc.html` — 竞技场页 · 1440×1000 · (1520, 1320)
- 页头 h1「竞技场」+ `#arena-legend` chip 组（▲ ≥56 / ● 45–56 / ▼ <45 / ○ 样本少）。
- 左 8 列：进行中轮次卡（sticky）：`.arena-run-badge`「进行中」info；`.klass-tile` 24 MAGE「法师 · 普通竞技场」；`.arena-picked` 30 格（12 亮）+「已选 12 / 30」；`.arena-mode-select` 正常态（另画一个 warn 边 + `i-warn-f`「请选择本轮模式」的小样）；`.arena-curve`（1:2 2:3 3:3 4:2 5:1 6:1 7+:0）；`.arena-offer`「本手三选一」+ chip「样本 · 云端数据」：三张 `.hm-cardrow.two-line` 44px —— 火球术（`.arena-offer-best`，「推荐」ok 胶囊占 pct 槽；下行「入组 58.2% ▲ · 选取率 71% · 抽到 +0.12 ▲ · 6+胜 41%」）/ 水元素（55.9% · 44%）/ 狗头人地卜师（`.arena-offer-low-data`：52.1% ○ · 30% + chip「样本少」，**数值不变灰**）；`.arena-ref` 折叠头「本轮已选 12」`i-chevron-right`。三种空态 `.note` 小样（需内存侧车「去开启」/ 需云端数据「去开启」/ 等待选牌 `i-loading`）。
- 已完成轮次卡：header 44：32px 圆头像 `hero-HERO_04.jpg` +「牧师」14/600 +「09-10」11；右 W-L 胶囊「7-3」ok + 套分；`.arena-picks-title`「已选 30 张」+ 2 列 `.hm-cardrow` 34 ×6（`.cnt`「评分 82」、`.pct` 55% ● 等）。
- 右 4 列 sticky：`.arena-season` 4 格 `.metric.mini`（本季 6 场 / 27-14 / 场均胜 4.5 / 最高胜 7）；`.arena-class-ladder` h3「职业梯队 · 普通」8 行 28（名次 11 + `.klass-tile.md` 20 + 职业名 + 胜率 wrTone + 形状 + 100px 细条；数值须标「示例」chip）；`.arena-high-wins` 3 行 32。
- 底部 `#arena-empty` 小样（`i-arena`「还没有竞技场轮抽记录」+「开始选秀后自动记录」）与 `.empty-state.err`（`i-err-f`「加载失败 · 读取轮次记录出错」+「重试」）。
- 规范：§5.6、§3.6、§4.2（样本不足 / 侧车未开 / 云统计关）、§6.3。
- 必须出现：推荐态、样本少 ○（不变灰）、warn 未选模式、三空态、err 空态、进行中 / 重抽中徽章。

### F-06 `Settings.dc.html` — 设置页（外观组展开） · 1440×1400 · (3040, 1320)
- 页头 h1「设置」+ `#settings-search` 280（`i-search` 前缀「搜索设置…」）+ chip「本版本新增」。
- 左 `.settings-nav` 168 sticky：外观（当前）/ 悬浮层 / 模块 / 计数器 / 系统 / 主播工具 / 数据 + 底部「高级」开关。
- 右 max 720，**外观组全展开**（§5.7 / §7.1 顺序）：
  1. `.skin-presets` 画廊：首位「恢复上一个」槽（虚线框 + `i-undo`）→ 石板（选中：2px accent-line 外框 + `i-ok-f`）/ 炭墨 / 炭金 / 深海 / 象牙（浅）/ 高对比 / 色盲安全 / 主播干净 / 底图示例 → 尾「+ 保存当前为预设」。每卡 168×104 内联 SVG 缩略（左半迷你侧栏 + 卡片，右半迷你玻璃面板 + 一条职业色线 + 强调色点，颜色 = 该预设 token，见 §7.3 表）+ 名 13/600 + 描述 12。其中一张标 hover「应用」。
  2. `#set-skin-base` `.seg` 深色 / 浅色。
  3. `#set-skin-bg-mode` `.seg` 纯色 / 图片（纯色选中）→ `#set-skin-bg-color` color input「#151517」+ 8px 默认色点；图片态小样：48×30 缩略 +「移除」+ `#set-skin-bg-mask` range .55（最左段标「不建议」）+ `#set-skin-bg-blur` 6px「模糊（仅底图）」+ `#set-skin-bg-fit` select cover。
  4. `#set-skin-accent` color「#3b8de0」+ 6 色点（#3b8de0 / #30b0c7 / #4fae6a / #e0a13a / #e0577a / #9a7fd0）；下方 `.note.warn` 回退原因行示例「已选琥珀强调色 · 警告色自动改为橙 #e08a3c」（标「回退示例」）。
  5. `#set-opacity` range .86（值 42px）、`#set-scale` 1.0、`#set-font-scale` 1.0（DOM 移入后，hint「浅色下最低 .55」）。
  6. `#set-skin-class-scheme` select「WoW 职业色」；7. `#set-skin-semantic-scheme` select「默认」。
  8. 「高级（token JSON）」`details` **折叠态**（summary + `i-chevron-right`「高级 · token JSON」+ hint「粘贴或编辑皮肤 JSON，校验通过后生效」）；旁画一个展开态小样：`#set-skin-json` 220 高等宽 + 按钮行「校验 / 格式化 / 导入文件… / 导出 JSON / 从当前简单设置生成 / 清空」+ `.form-msg.ok`「有效 · 覆盖 12 个 token」。
  9. 「全部重置外观」ghost +「导入…」「导出」。右侧 sticky `.skin-preview` 240×140（迷你面板 + 迷你卡片）。
- 其余组只画折叠 summary（悬浮层 / 模块 / 计数器 / 系统 / 主播工具 / 数据），悬浮层组下多画一行 `.note.info`「不透明度 / 缩放 / 字号已移到外观组」+ 深链；系统组「引导」小节小样：「重新显示引导」「恢复上次设置」（disabled）「信息量：精简 / 推荐 / 全部」。
- 每行 44 + 右 16px 保存点（一行 `i-loading` / 一行 `i-ok-f` / 一行 `i-err-f` + hint）；一行 `.dep` 置灰示例；密钥行 `••••••（已设置）` + `i-eye`；热键捕获框「按下组合键…」accent 边。
- 规范：§5.7、§7.1、§7.3、§7.8、§8（switch / range / seg / select / 输入态）、§4.3（保存点）。
- 必须出现：画廊选中 + hover、JSON 折叠 + 展开、回退原因行、保存三态、dep 置灰、deep-link 高亮行（accent-soft 底，标「1.2s 渐隐」）。

### F-07 `OnboardLevel.dc.html` — 首启「精简 / 推荐 / 全部」选择卡 · 760×480 · (0, 2840)
- 单独放大的 `#onboard-card` 第 5 步（§5.2）：卡片 `.card` 720 宽；标题「你想要多少信息」15/600 + 副句 12 text-2「随时可在设置 → 系统 → 引导 改回」；`.seg` 三段 32（推荐选中）；下方三列说明各配一张 200×120 迷你面板示意（精简 = 只有主列表 + 回合行；推荐 = 主列表 + 抽牌概率 + 计数器 4 枚；全部 = 全区块常显 + 计数器 6 枚 + C 级标题），用 TOKENS 的 `.panel` 缩小绘制（`--overlay-scale .6`）；底部按钮行「稍后再说」ghost +「就这样」primary；`.note.info`「选择会写入设置，可用『恢复上次设置』回滚」。
- 规范：§5.2（第 5 步 + 写入规则）、§6.4（四场景 / helpLevel）、§8（.seg）。
- 必须出现：三段各自的面板差异、默认推荐、回滚提示。

### F-08 `Feedback.dc.html` — 反馈组件页 · 1440×1100 · (840, 2840)
六个分区，各带 `.section-title`：
1. **Toast**（§4.3）右下叠 3 条 320 宽：ok「已导入为当前卡组」（4s）/ warn「云端数据为 3 天前缓存」+ action「刷新」/ err「设置写入失败 · 磁盘只读」+ `i-close`（常驻）；第四条 info 单独「已锁定 · 按 Alt+H 或在设置解锁」。标注滑入 8px / hover 暂停。
2. **Inline**：`.form-msg` ok / err / warn；`.note` info / warn / err / sample / unknown 五条（unknown 虚线圆图标）；`input.is-invalid` + `.form-msg.err`「卡组码无法解析」。
3. **Banner** 3 条 44：fatal err「战绩存档损坏 · 已切换到备份」+「打开备份目录」；clipboard info「检测到剪贴板卡组码」+「导入」「关闭」（旁画成功态 ok「已导入」1.6s）；update info「v0.9.1 新增 3 项 · 查看」+「永久关闭」。
4. **Modal** `dialog.hm-modal` 420：「清除全部战绩？」15/600 + 正文「将删除 233 场记录，备份不受影响。」+ 「取消」secondary（默认聚焦，画 focus 环）+「清除」danger；背后 `rgba(0,0,0,.5)` 遮罩示意。
5. **状态六态**（§4.1 表）：六行「图标 + 色块 + `.dot` + `.badge` + 文案模式」：ok「已保存」/ warn「需重启 · 重启炉石后生效」/ err「未找到炉石 · 去设置」/ info「基于最近 2000 条活动集」/ sample「示例」「样本少」「估算 · 1.2k」/ unknown「不可靠 · 卡组与手牌不一致」；旁列六色 hex 与对比度（§2.1.3）。
6. **指标卡**：`.metric` 32/700「56.3%」▲ + 副行；`.metric.mini`「3.6」；空值「—」；骨架态；按钮 `is-loading` + disabled + primary / secondary / ghost / danger / toggle(on) 六种 `.btn`。
- 规范：§4.1、§4.2、§4.3、§8（toast / banner / modal / badge / note / btn / metric）。
- 必须出现：err 常驻可关、成功≠失败视觉、六态全、按钮全态、deep-link 高亮示例（一行设置行 accent-soft 底）。

---

## 2 页 Overlay · 悬浮层（O-01 … O-09）

所有悬浮层画板：`<html data-host="overlay">`；根底为 `board.svg` 局部（`background: url(./board.svg) -640px -80px / 1600px 900px` 或按需裁剪）；面板 `.panel[data-klass]`；`--panel-alpha .86`。每块另画一个 **0.4 透明度小样**（`--panel-alpha .4`，同面板缩至 `--overlay-scale .7`）放画板右下角，标「0.4 · 0.7 缩放」——验证 §2.2 兜底与 §6.16。

### O-01 `OvlDeck.dc.html` — 我的卡组面板（我方回合，工具条 hover 态） · 400×760 · (0, 4200)
`#deck-panel` MAGE，高 640：
- header：实心职业点 + 「冰法 · 标准」+ `#deck-hp` 胶囊组（`i-heart-f`「24」/ `i-sword`「0」/ `i-spell`「+1」sample 色 / `i-mana`「6/6」accent）；行 2 `#deck-sub` chips「法师」「标准」「先手」「12-8」。**`.panel-tools` 画 opacity 1（hover 态）**：`i-sliders i-layers i-lock i-question`；并在面板右侧画展开的 `.tools-pop` 200（不透明度 `.4/.55/.7/.85/1`（.85 选中）· 字号 `.9/1/1.15` · 「固定高度」toggle ·「重置本面板位置」·「更多设置…」）。
- `#turn-line`：「回合 6」+ `.turn-who.mine`「我方回合」+ 右「07:12 · `i-timer` 00:41」+ 底 2px 进度 55%（accent）。
- `.alert-line`：`i-unknown`「未识别本地玩家」+「+1」。
- body：C 级「抽牌概率 · 19」展开（7 个 `.draw-badge`：1 费 15.8% · 2 费 26.3% · 3 费 21.1% · 4 费 21.1% · 5+ 15.8% · 下一抽 火球术 10.5% · 2 张内 20.5%，+ 36px 曲线）→ 主列表 `.row` 27px 按费用（tile 卡图）：镜像 1 ×1 5.3% + `i-sparkle` / 冰枪术 ×2 10.5% / 奥术飞弹 ×1 5.3% / 法力浮龙 ×0 depleted / 寒冰箭 ×2 / 奥术爆裂 ×1 / 巫师学徒 ×1 q-1 / 萨尔诺斯 ×1 传说 q-2 / 狗头人 ×2 / 奥术智慧 ×1 / 寒冰护体 ×2 / 寒冰屏障 ×1 紫 / 法术反制 ×1 蓝 / 火球术 ×2 10.5%（**hover 态**：row-bg-hover + accent-line inset）/ 变形术 ×1 / 水元素 ×1 / 碧蓝幼龙 ×2 / 暴风雪 ×1 / 烈焰风暴 ×1 / 安东尼达斯 ×1 q-3 / 拉格纳罗斯 ×1 / 阿莱克丝塔萨 ×1 / 炎爆术 ×1 紫 → C 级折叠标题「备牌 0」「获得 / 洗入 1」「关键牌 3」「场上 · 无武器」「入场序」「墓地 8」（chevron 右向 + 计数）。
- `.panel-counters`：「法术 7」「元素 2」「已抽 9」「本回合 2」「法术学派 3」+ `.counter-more`「+1」。
- `.panel-footer`：`.foot-pill.deck` `i-deck`「19」/ `i-hand`「5」/「今日 3-1」/ 右「思考 2:40 / 3:05」；`.resize-grip` opacity 1。
- 规范：§6.1（八槽 + 工具条 4 枚 + tools-pop）、§6.2、§6.3（行槽位 / 兜底）、§6.4（我方回合默认集）、§6.6、§6.16。
- 必须出现：hover 行、hover 工具条 + tools-pop、alert-line、C 级折叠 + 展开各一、depleted、q-1/2/3、`+N` 计数器、0.4 小样。

### O-02 `OvlOpp.dc.html` — 对手面板（手牌 chip / 奥秘助手 / 疑似原型） · 400×760 · (480, 4200)
`#opp-panel` HUNTER，高 620：
- header：空心职业点（2px 环）+「对手」+ chip「Rexxar#3124」+ `#opp-hp`（`i-heart-f`「18」/ `i-hand`「4」/ `i-deck`「21」/ `i-secret`「2」）；行 2 `#opp-sub`：`.sub-chip.sample` ○「疑似 · 野兽猎 78%」+ 胶囊「1-2」。
- body 顺序（§6.4 对手）：`.alert-line` 空（折 0，标注）→ **奥秘助手** `.secret-block`：B 级 sep「奥秘 · 可能 3/6」sample 胶囊 + `i-question`；6 行 `.secret-row`（tile）：冰冻陷阱 `.secret-known`?—不，known 是「已确认」；这里三条可能（冰冻 / 爆炸 / 毒蛇）带触发 chip（`i-minion`「1」/ `i-face` / `i-minion`），狙击 `.excluded` + 「已排除 · 本回合下过随从」，误导 `.excluded`，猎人印记 `.cond` 「?」；一行 manual `i-undo` warn 示例；sep 右「示例」chip（预览态）→ **手牌** `.hand-block`：sep「手牌 4」+ `i-question`；4 枚 `.hand-chip` 22：#1「M」age-old（text-3）/ #2「3」/ #3 食腐鬣狗 tile（`tile-EX1_531.jpg`）`.derived` + 右下 `i-sparkle` / #4「6」；旁画 `data-tip` 文字模式「回合 3 入手 · 来自 动物伙伴 · 可能 3 张」→ **已使用的牌** `.sep.primary` + 5 行 27：奥术射击 ×1 / 食腐鬣狗 ×1 / 动物伙伴 ×1 / 杀戮命令 ×1 / 饥饿的秃鹫 ×1（tile：DS1_185 / EX1_531 / NEW1_031 / EX1_539 / CS2_237）→ **牌库推算 / 原型** C 级折叠「推算 ×12 · 已见 3」+ 展开小样 3 行：冻原犀牛 `≤2` text-2、误导 `.guessSeen`、杀戮命令 `.guessSeen` → 衍生 / 召唤（1 行）→ 墓地折叠。
- counters：「野兽阵亡 2」「已抽 8」「法术 3」；footer：`i-hand`「4」左、`i-deck`「21」右。
- 规范：§6.7、§6.8、§6.5（chip 映射）、§4.2（疑似原型 / 未知牌）、§9.4（`.hand-chip.derived` 无 box-shadow）。
- 必须出现：空心职业点、疑似 chip、excluded 两种、cond、manual、derived chip、age-old、≤N、示例 chip、0.4 小样。

### O-03 `OvlMulligan.dc.html` — 调度助手态 · 400×720 · (960, 4200)
`#deck-panel` MAGE，回合 0（turn ≤1）：
- `#turn-line`「回合 0」+ `.turn-who.mine`「调度中」+ 无进度；
- B 级 `.block.stage`：sep「调度助手 · 对 猎人」accent-text + 右「样本 1.2k」text-3 + 「示例」sample chip；4 行 `.mull-row`（起手 3 张 + 硬币位）：镜像 — 留牌率 71% + `.mull-pill.keep`「留 ▲」/ 火球术 — 38% `.swap`「换 ▼」/ 巫师学徒 — 52% `.mid`「中 ●」/ 变形术 — `.none`「— ?」（无数据）。
- 主列表 27px 全 23 种（局外：pct 槽显示 cnt，pct 空占位 34px），抽牌概率折叠。
- counters 空（折 0）；footer「30」「0」「今日 3-1」。
- 规范：§3.5、§6.4（调度场景）、§6.3（pct 占位）、§4.2（示例）。
- 必须出现：留 / 换 / 中 / 无数据四态、样本量、示例 chip、pct 空占位、0.4 小样。

### O-04 `OvlWaitingResult.dc.html` — 等待态 + 结算态 · 760×520 · (1440, 4200)
左右两块 `#deck-panel` MAGE：
- **等待态**（`body[data-phase="waiting"]`，预览 / solo）：header + `.waiting-card`：`i-status` 20 +「等待对局」.92em/600；状态行「炉石运行中 · 主界面」；`.coach` 三行「拖动标题栏移动 · 右下角拉伸」「悬停卡牌看大图，Ctrl 固定」「Alt+H 隐藏 / 显示悬浮层」；按钮「打开设置」；旁画 warn 变体状态行「未检测到炉石」。
- **结算态**：`#turn-line` 只显示 `.turn-result.win`「胜」700 + 「本局 07:12 · 思考 2:40 / 3:05」；下方主列表保持（半高即可）；旁画 `.turn-result.loss`「负」小样。
- 规范：§6.13、§6.2（结算）、§0.2 #14（无 ready-chip / 无 8s）。
- 必须出现：coach 三行、warn 状态行、胜 / 负两种。

### O-05 `OvlBg.dc.html` — 战棋面板（三色比例条 + 随从池） · 400×800 · (2280, 4200)
`#bg-panel`（`data-klass="NEUTRAL"`），回合 9：
- header：「酒馆战棋」+ hud：`i-coin`「8」/ `i-tier`「4 级」/ `i-heart-f`「28」；sub「回合 9」「MMR 6,120」。
- `.bg-env` 2 行 chips：异常「无」/ 饰品「无」/ 部落「野兽 / 鱼人 / 机械 / 恶魔 / 龙」/ 金币「金币 8 · 酒馆 4 级」/ 差一张三连 `.want`（accent 外框）「鱼人猎潮者」；`.bg-hp-curve` 28（我方 ok / 对手 err）。
- 8 行 `.bg-hero-row` 30（头像 `hero-HERO_01…08.jpg`）：1 伊利丹 32 `T5` `.bg-place.top1` + `i-star-f`；2 玛法里奥 30 T4 `.next-opp`（accent 外框 + `i-arrow-right-f`）；3 我（吉安娜）28 T4 `.me` 实心点；4 加尔鲁什 25 T4；5 乌瑟尔 22 T3 `.bottom`；6 萨尔 19 T3；7 瓦莉拉 14 T3 hp `.low` ▼；8 古尔丹 8 T2 ▼；`.bg-cloud-avg`「均 4.1」。
- **`.bg-combat-block` 常显**：head「上次战斗」+「Firestone 引擎 · 8000 次」；`.bg-ratio` 6px（62 / 6 / 32）；`.bg-bignums`「62 ▲ 胜 · 6 ● 平 · 32 ▼ 负」1.55em/700 + `.bg-lethal`「致死 4%」；`.bg-sim-detail` 两行「造成 12（5–18）· 承受 8（2–14）」「致死 21% · 被致死 4%」；`.bg-combat-tools` 4 按钮 22（重摆 / 最优站位 / 导出 / 导入）+ `.note.info`「复制 / 粘贴需独立窗口」。旁画两个变体条：不支持（虚线 + ? +「不支持 · 双人」）、计算中（灰条 + `i-loading`）。
- `.bg-pool-block` C 级展开：部落 chips（野兽 active）+ 「等级 1 · 剩 14」手风琴展开 4 行 26（叫嚣的中士 / 鳞甲预言者 / 虚空行者 / 幽灵；gem 显示 tier「1」common 底，右「剩 8 / 见 2」）+ 「等级 2 · 剩 12」折叠。
- 规范：§6.11、§3.6（名次 1–4 ok / 5–8 err）、§0.1 #13、§4.2（不支持模拟）。
- 必须出现：三色条 + 三大数常显、不支持 / 计算中变体、next-opp、me 行、hp<15 ▼、want 外框、随从池两级。

### O-06 `OvlArenaStage.dc.html` — 三选一舞台（叠在候选卡示意上） · 1280×720 · (0, 5120)
- 底：`board.svg` 全幅缩到 1280×720；中央画三张 **候选卡示意**（180×260 圆角卡框，用 `render-CS2_029.webp`（火球术）、`tile-CS2_033.jpg` 放大填充（水元素）、`tile-CS2_142.jpg`（狗头人地卜师）——无 render 的两张用 tile 平铺 + 深色卡框 + 卡名，标「示意」）。
- `.arena-draft-stage` 叠在卡下沿：三个 `.arena-draft-card-widget`：火球术 `.best`（head「火球术 · 2.4k」；2×2 stat：抽到影响 +0.12 ▲ / 对套牌影响 +0.08 ▲ / 选取率 71% / 6+胜选取率 41%；`.arena-draft-card-badge`「推荐」；格 1px ok-line）；水元素（55.9% ● / +0.04 / 44% / 33%）；狗头人地卜师 `.arena-offer-low-data`（52.1% · -0.02 ▼ · 30% · 28%，head 右 ○「样本少」）。格底固定 `--hm-stage-bg`。
- `#arena-draft-handle` 22 圆（.5 → 旁标 hover 1）；`.arena-draft-note`「样本 2.4k · 普通竞技场 · 云端数据」。
- 右下小样：浅色皮肤（`data-base="light"`）下同舞台一格，证明深底不变。
- 规范：§6.12、§0.1 #14、§9.4（stage 无 transform / pointer-events none）、§6.10（舞台说明行）。
- 必须出现：推荐、样本少 ○、正负影响 ▲▼、handle 两态、浅色对照格。

### O-07 `OvlCardPop.dc.html` — 卡牌弹层 + tooltip 面板 · 720×520 · (1360, 5120)
- 左：`#card-pop` 280（卡牌模式）：`.pop-art` `render-EX1_559.webp` 256 + `.pq-3` 光晕；`.pop-title`「大法师安东尼达斯」+ marks `i-brush-f` + `.pop-pin-hint`「已固定」+ `i-pin`（`.is-pinned` 1px accent 外框）；`.pop-rel` 3 行 `.pop-rel-row` 26（火球术 ×∞ 「生成」`i-sparkle`；镜像；奥术飞弹）；`.pop-cost-chips`「7」active /「6」/「5」；`.pop-meta`「Ctrl 或点击取消 · 传说 · 异画」；`.pop-tip` 键值表：顶牌概率 5.3% / 2 张内 10.5% / 来源 云端数据。
- 右上：`#card-pop.text-mode`（220）三模板：纯文本「法术学派 · 本局已打出 3 个学派：火焰 / 冰霜 / 奥术」；键值表「回合预算 · 已用 41s / 预算 75s / 拉绳 ≥75s」；图例列表（3 行示意，完整版见 O-09）。
- 右下：主窗 `#hm-tip` 260 同三模板之一（「2026-08 · 47 场 · 59%」）+ 350ms / 160ms 标注。
- 规范：§6.10、§0.2 #6（「已固定」3 字）、§3.3（光晕）、§8 tooltip 行。
- 必须出现：is-pinned、pq 光晕、三模板、主窗与悬浮层两种承载。

### O-08 `OvlHandArc.dc.html` — 手牌弧形标记条（叠在游戏手牌示意上） · 1280×360 · (2160, 5120)
- 底：`board.svg` 下沿 1280×360 裁剪；画 5 张 **手牌示意**（120×170 扇形排开，倾角 -12°…+12°，深色卡框 + tile 填充：CS2_029 / CS2_024 / EX1_608 / CS2_027 / EX1_289）。
- `#hand-marks` `.hand-marks-arc` 沿弧放 5 枚 `.hand-chip-arc` 25 圆：#1 火球术 known（卡图椭圆裁切 + 左缘 2px accent）/ #2「3」/ #3 镜像 derived（创建者卡图 + 右下 12px `i-sparkle` ok）/ #4「6」`.age-old`? 不——#4 回合 6 普通 / #5「M」age-old text-3；一枚标 hover（1px accent 外环）。`#hand-marks-handle` 22 圆 `i-drag`（条 hover 时 1）；`.coach`「Alt 拖动对齐手牌」一次性提示；可能池 chip「?3」+ 旁 `#card-pop` 文字模式「可能 3 张：奥术飞弹 / 镜像 / 冰枪术」。
- 规范：§6.9、§6.5（chip 映射）、§9.4（transform 字面）、§0.2 #21（hover 不放大）。
- 必须出现：known / derived / 数字 / age-old / 可能池 / hover 外环 / handle / coach。

### O-09 `OvlLegend.dc.html` — 图例块 · 480×520 · (2760, 4200)
- `#card-pop.text-mode` 放大版（宽 220 ×2 并排或 440 单列）「图例」：
  - 五通道各一行（14px 示意 + ≤10 字）：① 左缘线 = 关联 / 已知；② 宝石内环 = 金 / 钻 / 异画；③ 数字色 + 角标 = 减费 ▼ 加费 ▲；④ 淡化删除线 = 用尽 / 排除 / 已见；⑤ 外框 = 推荐 / 下个对手 / 当前。
  - 六枚标记：`i-sparkle` 生成 / `i-gift` 礼物 / `i-forge` 锻造 / `i-steal` 偷取 / `i-buff` 增益 / `i-link` 关联。
  - 形状五行 `.shape.pre`：▲ 好 / ▼ 差 / ● 中性 / ? 未知 / ○ 样本少。
- 下半：主窗设置 → 悬浮层组底部「图例与说明」静态折叠面板同内容（`.tip.static`）+ 3 条 `counterTip` 示例行（「法术 · 本局打出的法术数」等）。
- 规范：§6.5 图例、§2.4 形状、§6.10 锁定态兜底、§10 handLegend / oppHandLegend 拆分。
- 必须出现：5 + 6 + 5 = 16 行齐全、两种承载（弹层 / 静态）。

---

## 3 页 Skin · 皮肤（S-01 … S-03）

### S-01 `SkinSimple.dc.html` — 简单层控件面板 · 760×900 · (0, 5960)
- 设置 → 外观组的 **控件本身放大**（不含页头 / 侧栏），每个控件旁标注写入的设置键（§7.5 表）：画廊（缩 6 张）→ `#set-skin-base` seg → `#set-skin-bg-mode` seg + 纯色 color + 图片态（缩略 48×30 / 移除 / mask range .55「不建议」段 / blur 6「模糊仅作用于底图」/ fit select）→ `#set-skin-accent` + 6 色点 + 8px 默认色点重置 → 三滑杆（.86 / 1.0 / 1.0，hint「浅色下最低 .55」）→ class-scheme select → semantic-scheme select（选项：默认 / 红绿色盲 / 蓝黄色盲 / 高对比）→ 高级 JSON 折叠 → 「全部重置外观」「导入…」「导出」「另存为预设」→ `.note.warn` 回退原因行 +「查看详情」→ 右 `.skin-preview` 240×140。
- 规范：§7.1、§7.5（键表）、§7.8、§7.6（图片规则文案）。
- 必须出现：图片态 + 纯色态、回退行、disabled（`--panel-alpha` 钳制提示）、默认色点。

### S-02 `SkinPresets.dc.html` — 6 个预设缩略卡 · 1160×260 · (840, 5960)
- 一行 6 张 `.skin-card` 168×104 + 名 + 一句描述（§7.3 / MOCK）：石板「中性深灰玻璃，单一蓝强调」/ 象牙「浅色基底，适合独立窗口 / 双屏」/ 深海「冷调蓝灰，DK / 法师取向」/ 炭金「暖炭灰 + 琥珀，保留木质暖感」/ 高对比「黑底白字、粗线，弱视友好」/ 自定义「用户背景图」（缩略用 6px 模糊的 board.svg 局部 + .6 色罩示意）。缩略图内容固定：左半迷你侧栏 + 卡片、右半迷你玻璃面板 + 职业色线（MAGE）+ 强调色点，颜色取各预设 token：石板 base #151517 / accent #3b8de0；象牙 #f2f2f5 / #2468c4；深海 #121722 / #7fd0ff；炭金 #1a1614 / #e0a13a（warn 橙 #e08a3c）；高对比 #000 / #ffd60a；自定义 = 石板 + 底图。石板选中态、炭金 hover「应用」。
- 规范：§7.3、§7.1-1、§2.1.3 hue 守卫（炭金 warn 改橙的标注）。

### S-03 `SkinCompare.dc.html` — 同一卡组面板 × 3 皮肤 · 1160×720 · (2080, 5960)
- 三个 `#deck-panel`（O-01 的精简版：header + turn-line + 抽牌概率 + 8 行主列表 + counters + footer）并排 280 宽、间距 60：
  1. **深色默认（石板）**：`data-host="overlay"`，board.svg 底，alpha .86。
  2. **象牙浅色**：`<div data-base="light">` 包裹（或本画板 `<html data-base="light">` 并把另两块用 `.overlay-host` 深色覆盖——推荐三块各自用容器级 token 覆盖）：`--hm-surface-rgb 244 244 248`、`--panel-alpha .55`（钳制）、名字底衬 `--hm-tile-text-bg`、gem 白字四向描边、职业色深化 MAGE #2f8fc4、chip 1px `rgba(40,30,20,.2)` 边；板底用 board.svg 亮部。
  3. **用户背景图**：`.panel.has-bg-image`，`--hm-panel-image: url(./board.svg)`（示意用户图）、mask .55、blur 6；说明「不作用于 #card-pop / 遮罩 / modal」，旁画一个实心 `#card-pop` 文字模式证明。
- 每块下方 11px 标注：alpha / blur / 主要 token 差异；右端一个 `#streamer-mask` 40×120 示意（`--hm-mask-bg` alpha 1 不变）。
- 规范：§7.7、§7.6、§6.16、§3.1（浅色深化）、§3.9（遮罩不可覆盖）。
- 必须出现：三皮肤同数据、浅色底衬 + 描边、底图色罩、实心弹层、遮罩。

---

## 4 页 Components · 组件（C-01 … C-03）

### C-01 `CompCardRow.dc.html` — 卡牌行规范图（27px 各槽标注 + 8 行态） · 900×640 · (0, 6980)
- 上半：一行 `.row` 放大 3×（`--overlay-scale 3` 或直接 840 宽等比重绘）「4 ｜ 火球术 ｜ ×2 ｜ 10.5%」，标注引线：`.gem` 24×27（.96em/700 白 + gem-text-shadow + 右侧 inset -1px）/ `.name` .92em/500 padding 0 6 + text-shadow / `.marks` ≤2 枚 14px `--hm-mark` .85 / `.cnt` 18 高胶囊 .885em/600 text-2「×2」/ `.pct` 34 右对齐 .885em/700 #fff / 行底 `--hm-row-bg` 联动公式 / radius 8 / shade 渐变 34% → 70% / tile `background-position: right 0 top 32%`。「行内焦点 ≤3」标注 gem / name / pct。
- 下半：8 行态各一行（1× 尺寸，280 宽，两列排）：① 默认；② hover（row-bg-hover + accent-line inset）；③ `.linked`（左缘 2px accent + 名 accent-text）；④ `.arena-offer-best`（ok-line inset + 「推荐」胶囊占 pct 槽）；⑤ `.excluded`（.32 灰度删除线）；⑥ `.depleted`（.5 + 删除线 + ×0）；⑦ `.mull-row`（留牌率 71% + 「留 ▲」胶囊）；⑧ `.secret-known`（左缘 2px ok + `i-ok-f`）。加两行补充：`.row.unknown`（gem「?」dashed + 斜体名 + pct「≤5.3%」unknown 色）、`.cost-down`（数字绿 + 下角 ▼）。右侧列同一行在 `--overlay-scale .7` 下的渲染（证明 ≥9px 兜底）与主窗 34px 版 / 弹层 26px 版对照。
- 规范：§6.3 全部、§2.2 兜底公式、§3.2–3.4、§0.1 #11。

### C-02 `CompChannels.dc.html` — 语义编码五通道图例 · 900×520 · (980, 6980)
- 表格式图示（§6.5 表）：每通道一行：位置示意（一个 280 行放大局部，用红框圈出通道位置）+ 值域（≤3）+ 载体类 + 示例行。① 左缘 2px（accent 关联 / ok 已确认奥秘唯一例外）② 宝石内环（q-1/2/3 三色）③ 数字色 + 角标（cost-down ▼ / cost-up ▲）④ 整行淡化（.5 / .32 / .5）⑤ 外框 inset（推荐 ok-line / next-opp accent-line / current / hover）；附行 marks 槽 6 枚图标；底部「手牌 chip 同映射」一行 6 枚 `.hand-chip`（known / derived / created / buffed / gift / forged）。右下三套色盲方案下的 ▲▼○ 色板（default / deuteranopia / tritanopia / high-contrast，§3.8 表）。
- 规范：§6.5、§3.8、§0.2 #9（左缘线只用 accent）。

### C-03 `CompTokens.dc.html` — token 色板与字体阶 · 1440×1100 · (1960, 6980)
- 左列 **色板**（每格 96×56 + 名 + hex + 对比度）：基底 4（base / sidebar / elevated / surface-rgb）、表面叠加 4、线 2、文字 3、强调 4（accent / hover / soft / line / text）、状态 6 × 3（主 / -soft / -line / -text）、sample / unknown / mark / tie / wr 三档；语义：职业 12（wow）+ 12（frame）两排 `.klass-tile`；宝石 5 枚渐变 + 品质 3 + 费用 2 + 符文 3。深色 / 浅色两栏对照（右栏 `data-base="light"` 容器）。
- 右列 **字体阶**：主窗 10 级（主指标 32/36/700 「56.3%」… 表格数字 13/500）各一行真实字样 + 规格标注；悬浮层 em 表（13px 基准）11 行 + 「0.7 缩放兜底后 9px」列；字体栈文本；圆角 5 档 + 胶囊示意方块；阴影 4 级示意；间距 7 档标尺；动效三类文字说明。
- 规范：§2.1 全表、§2.2、§2.3、§2.5、§3.1–3.4、§3.7。

---

## 5 页 Alternates · 备选方向（A-01 … A-02）低保真

两块都画 **同一内容**（状态页左半 + 卡组面板右半，同 MOCK 数据），黑白灰 + 一处方向色，手绘感线框（`font-family: system-ui`，2px 描边灰框，无卡图），每块顶部一段 3 行「动机 / 代价 / 被否决的点（§0.2 编号）」。

### A-01 `AltB.dc.html` — 方向 B「克制的酒馆」 · 800×600 · (0, 8200)
- 特征：暖炭灰基底（#1a1614 线框标注）+ 黄铜强调（#c9a25a，只做一处标注色）；面板左缘 3px 双方竖线（被否决 §0.2 #15）；linked 左 2px 黄铜线；`.cnt`「≤N」warn 字（否决 #17）；ready-chip 6s（否决 #14）；行底固定 .92（否决 #18）。标注哪些被采纳（状态色降饱和 §0.1 #5、留换中三态带字 §3.5、胜负带字 §3.6、`#card-pop` 文字模式 §6.10、浅色规则 §7.7）。
- 规范引用：§0（对 B 的采纳 / 否决行）。

### A-02 `AltC.dc.html` — 方向 C「战术 HUD」 · 800×600 · (880, 8200)
- 特征：高密度 HUD、行底 2px `.row-bar` 概率长度条（否决 #8 → v2 开关）；左缘线 good / sample 上色（否决 #9）；`warn = sample` 别名（否决 #10）；`--klass-soft: transparent` 无色带（否决 #11）；底部 28px `.panel-explain` hover 说明条（否决 #12）；按回合自动折叠（否决 #13）。标注被采纳：五通道按位置（§0.1 #12）、形状恒定 + 色盲方案（#7）、战棋三色条 + 三大数（#13）、六态（#20）、pct 700 白（#11）、glass 字面 .4（#3）。
- 规范引用：§0（对 C 的采纳 / 否决行）。

---

## 6 画布坐标总表

| # | 文件 | 页 | x | y | w | h |
|---|---|---|---|---|---|---|
| F-01 | Main.dc.html | Flows | 0 | 0 | 1440 | 1100 |
| F-02 | Deck.dc.html | Flows | 1520 | 0 | 1440 | 900 |
| F-03 | DeckLib.dc.html | Flows | 3040 | 0 | 1440 | 1200 |
| F-04 | Matches.dc.html | Flows | 0 | 1320 | 1440 | 1300 |
| F-05 | Arena.dc.html | Flows | 1520 | 1320 | 1440 | 1000 |
| F-06 | Settings.dc.html | Flows | 3040 | 1320 | 1440 | 1400 |
| F-07 | OnboardLevel.dc.html | Flows | 0 | 2840 | 760 | 480 |
| F-08 | Feedback.dc.html | Flows | 840 | 2840 | 1440 | 1100 |
| O-01 | OvlDeck.dc.html | Overlay | 0 | 4200 | 400 | 760 |
| O-02 | OvlOpp.dc.html | Overlay | 480 | 4200 | 400 | 760 |
| O-03 | OvlMulligan.dc.html | Overlay | 960 | 4200 | 400 | 720 |
| O-04 | OvlWaitingResult.dc.html | Overlay | 1440 | 4200 | 760 | 520 |
| O-05 | OvlBg.dc.html | Overlay | 2280 | 4200 | 400 | 800 |
| O-09 | OvlLegend.dc.html | Overlay | 2760 | 4200 | 480 | 520 |
| O-06 | OvlArenaStage.dc.html | Overlay | 0 | 5120 | 1280 | 720 |
| O-07 | OvlCardPop.dc.html | Overlay | 1360 | 5120 | 720 | 520 |
| O-08 | OvlHandArc.dc.html | Overlay | 2160 | 5120 | 1280 | 360 |
| S-01 | SkinSimple.dc.html | Skin | 0 | 5960 | 760 | 900 |
| S-02 | SkinPresets.dc.html | Skin | 840 | 5960 | 1160 | 260 |
| S-03 | SkinCompare.dc.html | Skin | 2080 | 5960 | 1160 | 720 |
| C-01 | CompCardRow.dc.html | Components | 0 | 6980 | 900 | 640 |
| C-02 | CompChannels.dc.html | Components | 980 | 6980 | 900 | 520 |
| C-03 | CompTokens.dc.html | Components | 1960 | 6980 | 1440 | 1100 |
| A-01 | AltB.dc.html | Alternates | 0 | 8200 | 800 | 600 |
| A-02 | AltC.dc.html | Alternates | 880 | 8200 | 800 | 600 |

行间：1100→1320（220）、1400+1320=2720→2840（120）、1100+2840=3940→4200（260）、800+4200=5000→5120（120）、720+5120=5840→5960（120）、900+5960=6860→6980（120）、1100+6980=8080→8200（120）。列间均 ≥80。

## 7 canvas.json 草案

```json
{
  "pages": [
    { "id": "page-flows", "name": "Flows" },
    { "id": "page-overlay", "name": "Overlay" },
    { "id": "page-skin", "name": "Skin" },
    { "id": "page-components", "name": "Components" },
    { "id": "page-alternates", "name": "Alternates" }
  ],
  "artboards": [
    { "file": "Main.dc.html",             "title": "状态页 · 首启旅程",        "page": "page-flows",      "x": 0,    "y": 0,    "w": 1440, "h": 1100 },
    { "file": "Deck.dc.html",             "title": "卡组页",                   "page": "page-flows",      "x": 1520, "y": 0,    "w": 1440, "h": 900 },
    { "file": "DeckLib.dc.html",          "title": "卡组库 + 组卡器",           "page": "page-flows",      "x": 3040, "y": 0,    "w": 1440, "h": 1200 },
    { "file": "Matches.dc.html",          "title": "战绩页",                   "page": "page-flows",      "x": 0,    "y": 1320, "w": 1440, "h": 1300 },
    { "file": "Arena.dc.html",            "title": "竞技场页",                 "page": "page-flows",      "x": 1520, "y": 1320, "w": 1440, "h": 1000 },
    { "file": "Settings.dc.html",         "title": "设置页 · 外观组",           "page": "page-flows",      "x": 3040, "y": 1320, "w": 1440, "h": 1400 },
    { "file": "OnboardLevel.dc.html",     "title": "首启 · 精简 / 推荐 / 全部",  "page": "page-flows",      "x": 0,    "y": 2840, "w": 760,  "h": 480 },
    { "file": "Feedback.dc.html",         "title": "反馈组件",                 "page": "page-flows",      "x": 840,  "y": 2840, "w": 1440, "h": 1100 },

    { "file": "OvlDeck.dc.html",          "title": "我的卡组面板 · 我方回合",    "page": "page-overlay",    "x": 0,    "y": 4200, "w": 400,  "h": 760 },
    { "file": "OvlOpp.dc.html",           "title": "对手面板",                 "page": "page-overlay",    "x": 480,  "y": 4200, "w": 400,  "h": 760 },
    { "file": "OvlMulligan.dc.html",      "title": "调度助手态",               "page": "page-overlay",    "x": 960,  "y": 4200, "w": 400,  "h": 720 },
    { "file": "OvlWaitingResult.dc.html", "title": "等待态 + 结算态",           "page": "page-overlay",    "x": 1440, "y": 4200, "w": 760,  "h": 520 },
    { "file": "OvlBg.dc.html",            "title": "战棋面板",                 "page": "page-overlay",    "x": 2280, "y": 4200, "w": 400,  "h": 800 },
    { "file": "OvlLegend.dc.html",        "title": "图例块",                   "page": "page-overlay",    "x": 2760, "y": 4200, "w": 480,  "h": 520 },
    { "file": "OvlArenaStage.dc.html",    "title": "三选一舞台",               "page": "page-overlay",    "x": 0,    "y": 5120, "w": 1280, "h": 720 },
    { "file": "OvlCardPop.dc.html",       "title": "卡牌弹层 + tooltip",        "page": "page-overlay",    "x": 1360, "y": 5120, "w": 720,  "h": 520 },
    { "file": "OvlHandArc.dc.html",       "title": "手牌弧形标记条",            "page": "page-overlay",    "x": 2160, "y": 5120, "w": 1280, "h": 360 },

    { "file": "SkinSimple.dc.html",       "title": "皮肤 · 简单层控件",         "page": "page-skin",       "x": 0,    "y": 5960, "w": 760,  "h": 900 },
    { "file": "SkinPresets.dc.html",      "title": "皮肤 · 6 预设缩略卡",       "page": "page-skin",       "x": 840,  "y": 5960, "w": 1160, "h": 260 },
    { "file": "SkinCompare.dc.html",      "title": "皮肤 · 三皮肤对照",         "page": "page-skin",       "x": 2080, "y": 5960, "w": 1160, "h": 720 },

    { "file": "CompCardRow.dc.html",      "title": "组件 · 卡牌行规范",         "page": "page-components", "x": 0,    "y": 6980, "w": 900,  "h": 640 },
    { "file": "CompChannels.dc.html",     "title": "组件 · 五通道图例",         "page": "page-components", "x": 980,  "y": 6980, "w": 900,  "h": 520 },
    { "file": "CompTokens.dc.html",       "title": "组件 · token 色板与字体阶",  "page": "page-components", "x": 1960, "y": 6980, "w": 1440, "h": 1100 },

    { "file": "AltB.dc.html",             "title": "备选 B · 克制的酒馆（低保真）", "page": "page-alternates", "x": 0,    "y": 8200, "w": 800,  "h": 600 },
    { "file": "AltC.dc.html",             "title": "备选 C · 战术 HUD（低保真）",  "page": "page-alternates", "x": 880,  "y": 8200, "w": 800,  "h": 600 }
  ],
  "annotations": [
    { "id": "note-flows",      "page": "page-flows",      "x": 0,    "y": -160, "w": 520, "text": "主窗 · 数据 = canvas/MOCK-DATA.md（冰法 · 标准 vs 猎人 Rexxar#3124 · 56.3% 131/233）\n样式 = final/TOKENS.css，规范 = final/FINAL-SPEC.md §5 / §4 / §8\n每板右下角状态条列出 hover / 空态 / 降级 / 示例" },
    { "id": "note-overlay",    "page": "page-overlay",    "x": 0,    "y": 4040, "w": 520, "text": "悬浮层 · <html data-host=\"overlay\"> · 面板 280 · 13px · --panel-alpha .86\n每板附 0.4 透明度 × 0.7 缩放小样（§6.16 / §2.2 兜底）\n底图 board.svg 只是「窗外的游戏」，不是 UI" },
    { "id": "note-skin",       "page": "page-skin",       "x": 0,    "y": 5840, "w": 520, "text": "皮肤 · 预设名与 MOCK-DATA 一致：石板 / 象牙 / 深海 / 炭金 / 高对比 / 自定义\n浅色：alpha 钳 ≥.55、gem 白字四向描边、tile 文字底衬（§7.7）" },
    { "id": "note-components", "page": "page-components", "x": 0,    "y": 6860, "w": 520, "text": "组件 · 行规范 §6.3 · 五通道 §6.5 · token §2.1 / 字体阶 §2.2\n所有数值取自规范，不得四舍五入到 4/8 栅格" },
    { "id": "note-alternates", "page": "page-alternates", "x": 0,    "y": 8080, "w": 520, "text": "备选 · B / C 低保真对照，标注 §0.2 否决编号与 §0.1 采纳编号；A 为骨架已并入 Main" }
  ],
  "launch": { "view": "canvas", "page": "page-flows" }
}
```

> 种子命令（作者汇总时执行）：所有 `.dc.html` 逐个 `--artboard`，`--canvas canvas.json`，`--image` 传 `canvas/board.svg` 与 `assets/out/` 下实际引用的 `tile-*.jpg / hero-*.jpg / render-*.webp`（basename 唯一，已核对无重名）。标题「HearthMate UI 升级」，文件名 `hearthmate-ui-upgrade.html`。

## 8 分工建议（并行 6 人）

| 作者 | 画板 |
|---|---|
| A | F-01、F-07、F-08 |
| B | F-02、F-03、F-04 |
| C | F-05、F-06、S-01 |
| D | O-01、O-02、O-03、O-04 |
| E | O-05、O-06、O-07、O-08、O-09 |
| F | S-02、S-03、C-01、C-02、C-03、A-01、A-02 |

交付前自检（每板）：① `<Name>.dc.html` 根尺寸 = 表中 w×h；② 只用 TOKENS.css 值；③ 图标来自 icons.svg；④ 数据来自 MOCK-DATA；⑤ 状态条列出必须出现的状态；⑥ 无 §1-5 禁止项。
