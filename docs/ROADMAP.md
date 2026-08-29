# HearthMate 功能清单与剩余项

> 更新时间：2026-08-22。对标：[HDT](https://github.com/HearthSim/Hearthstone-Deck-Tracker)、[Firestone](https://github.com/Zero-to-Heroes/firestone)、炉石传说盒子、HSReplay。
> 原则：**纯本地日志优先**；静态数据可随版本维护；云端数据与只读内存侧车默认关闭。不注入/修改游戏内存，不做游戏内换肤或任何自动操作。
> 本文件按 2026-08-22 源码独立复核（基线：commit e38fab7 + 其后审计修复 / Tracker 会话块 / AppContext）。已完成项按能力域列出。未完成、部分完成、文档曾误标的项单独保留。

## 已完成功能清单

### 构筑对局跟踪

- 我方卡组剩余、手牌、法力曲线、2/3 张内累计抽牌概率
- 对手手牌逐张追踪（入手回合 / 来源 start·drawn·created / 已知牌 / 调度换牌数）
- 对手已打出、衍生/召唤进场（token / 复活 / 从牌库拉出）及创建者提示
- 对手卡组导入与 remaining 推算；生成牌不写回导入模型；隐藏离库/变形污染时降级，不伪报下一抽
- 导入卡组且 `remaining` 总和等于物理牌库、无挂账、无隐藏变形时，展示下一抽百分比
- 导入卡组且 `remaining` 总和 = 物理牌库 + 未知来源手牌、无污染时，展示「至少一张在手」超几何概率；已知揭示在手为 100%；生成牌未知槽与隐藏变形关闭模型，不伪精确
- 双方墓地面板（阵亡 / 弃牌 / 被磨）；我方复活 / 亡语 / 鱼人专用列表（白名单 + 名称兜底）
- 已亡查询卡：Discover 走生成池 `source:died`；非 Discover 的复活/亡语/种族/费用/本回合/上一回合之后/最高费/最后一只已亡集合同样走生成池。每类型各一只展示有种族的候选（不猜具体哪一只）。`Rest in Peace` 用我方/对手墓地双分支最高费。Tyr `TTN_857` 按本职业 2/3/4 攻已亡分支。本局已打出走 `source:played`（1 费 / 法术 / 邪能 / 亡语 / 1 攻或 1 血随从 / 战吼随从 / 德莱尼）；`lastPlayed` 取时间线最后一张（Pet Parrot / Grey Sage Parrot / Astral Vigilant / Floop）。`playedThisTurn` 取当前回合时间线（Vargoth 法术 / 圣窟神圣法术 / Slice and Dice）；`firstPlayed` 取本回合第一只战吼（Bolner）。`playedLastTurn` 取该侧上一完整回合（Sasquawk 我方 / Tram Heist 对手）。对手上一张已打出走 `source:oppPlayed`（Vanessa / Fate Splitter / Asvedon / Mirrex）。本局弃牌走 `source:discarded`（Soulwarden / Cruel Dinomancer）。不含 from the past / copy of 等无法确定集合的文案
- 场上持续物：武器 / 任务进度 / 地标
- 场上随从入场顺序（`playIndex`）
- 双方场攻（PLAY 区随从 ATK；战棋不展示以免与战斗快照重复）
- 回合秒表、思考时间、回合任务栏闪烁
- 卡牌品质（金卡等）跟踪；悬停整卡大图 + 衍生牌（官网关系 + entourage + token 命名）
- 备牌区展示（乐队经理 / 千变机甲等）

### 奥秘助手

- 候选池按标准/狂野过滤；规则表自动排除 + 手动排除
- 条件型奥秘（满场、手满、圣盾、亡语补场、控制者回合总闸等）按 HDT 安全方向（宁可漏排除）
- 争强好胜 / 我的天啊 已入表；Hidden Wisdom / Galloping Savior / Emergency Maneuvers / Perjury / Bargain Bin 已按核实触发入表。Azerite Vein（本回合入手再打出）与 Shenanigans（本回合第二张抽牌）已按安全方向自动排除。寒冰屏障斩杀、扰咒术指定随从法术、Reckoning 伤害阈值、英雄技能奥秘仍不自动排除

### 机制计数器

- 11 项：疲劳、阵亡、已抽、本回合出牌、场攻、学派、尸体拥有/消耗、挖掘层级、龙打出、最大法力
- 双方独立 Auto / Always / Never；玩家标签只用已核实 GameTag
- 龙 Auto：`ONY_005` Kazakusan、`TOY_385` Timewinder Zarimi
- 挖掘 Auto：卡文含 Excavate 的 23 张 `WW_*` / `DEEP_*`（不含 `LOE_111` / `TSC_911`）
- 非 DK 尸体 Auto：`END_005` Bygone Echoes；DK 走职业
- 学派 Auto：11 张已核实「本局已施放学系」协同卡（`DED_524` / `TTN_071` 等）
- 我方协同看卡组 + 备牌区；对手只看已打出或已导入卡组，不按职业猜

### Oracle（已观测集合，不是发现池）

- 共享接口 `hs/oracles.ts`
- Tess Greymane（`GIL_598`）与 Contraband Stash（`AV_405`）：本局我方打出的其他职业牌
- Mixtape（`ETC_074`）：对手从手牌打出的已知牌，按 cardId 去重
- Sivara / Tidepool Pupil（`TSC_087` / `VAC_304`）：持有期间最多 3 张法术，按实体记账；手里优先，全部离手后回退最长列表
- Photographer Fizzle（`ETC_113`）与快照牌（`ETC_113t`）：首次战吼冻结手牌，保留顺序和重复
- Brilliant Macaw（`DED_509`）：重复上一个战吼随从（跳过 macaw 自身）
- 未知身份只计数，不推断；独立双语标题/空态

### OutFinder（发现/生成池，不是牌库剩余）

- 声明式规则：类型、关键词、种族、学派、稀有度、精确费用、费用区间、精确攻血、`anyClass` / `classOnly` / `poolClasses`、`source`（收藏/牌库/手牌/已亡/对手已亡/对手牌库/对手职业/本局已打出/对手已打出/本局弃牌）、`excludePlayerClass`、`any` 并集、Choose One `branches`、默认排除来源自身
- 已覆盖：HearthstoneJSON 可收藏卡里，能用声明式过滤器编码的 Discover / 随机生成池（`scripts/build-genpool.mjs` 生成）。Discover 默认职业+中立；`random`/`from any class` 为 `anyClass`；`from your class` 为 `classOnly`；Gadgetzan 三职业走 `poolClasses`
- 对局内来源：从牌库（无卡组不猜）、手牌、本局已亡、本局已打出、本回合已打出、上一回合已打出、对手已打出、本局弃牌、对手剩余牌库（未导入则空表，不猜）、对手职业（职业未知不猜）。手牌召唤/施放：Boomship / Krul / Anaconda（≥5 攻）/ 亡语费用上限 / 最高费法术或随从（Clumsy Courier / Felwalker）。Archwitch Willow `SCH_181` 手牌+牌库恶魔并集。Nightshade Bud `REV_311` 牌库随从/法术双分支；Service Bell `REV_948` 仅本职业牌库牌。对手牌库复制/发现（Thoughtsteal / Mindgames / Drakonid Operative 等）未导入则空表。Intertwined Fate `TIME_432` 己方/对手牌库双分支。Tyr's Tears `TTN_855t` 仅本职业已亡随从。Nefarian `BRM_030` 对手职业法术。灌注/升级 token：`MAW_012t` / `BT_309t` 已亡恶魔，钻石法术宝石 `LOOT_507t`/`t2` 走复活池
- 主窗口与 overlay 共用同一 VM；完整池浏览器：搜索、费用/类型/ATK/HP/关键词 chip、分页 16、Choose One 双池页签。弹窗不可滚动，不用截断冒充「看完全表」
- 无规则静默隐藏；`CORE_` / `VAN_` / `Core_` 前缀归一化；`WON_` 复刻单独入表

### 已知抽牌池（牌库剩余里的确定集合）

- Elven Minstrel / Arcanologist / Sandbinder / Howling Commander / Tol'vir Warden / Crystology（1 攻）/ Holy Eggbearer（0 攻）/ Sense Demons / Small-Time Recruits（1 费随从）/ Ice Fishing（鱼人）/ Captain's Parrot（海盗）/ Ancient Mysteries（奥秘）/ Predatory Instincts（野兽）/ Ursatron（机械）/ Stitched Tracker（牌库随从）/ Storm Chaser（≥5 费法术）
- Dead Ringer / Necrium Apothecary（亡语随从）/ Town Crier / Diving Gryphon / Akali（突袭随从）/ Ancharrr / Raiding Party（海盗）/ Jepetto / Bogshaper（随从）/ Forge of Souls / Cavern Shinyfinder（武器）/ Double Jump（流放）/ Cursed Castaway（连击）/ Subject 9（奥秘）/ Arcane Fletcher / Elemental Allies（法术）/ Bwonsamdi（1 费随从）/ Murloc Tastyfin（鱼人）/ Salhet's Pride（1 血随从）
- 2026-08 扩表：Myra 剩余全库、Countess/Curator/Whatley/Varian 等并集、费用上限、有种族随从，以及从牌库置入/召唤/施放的确定剩余集合（Mysterious Challenger / Mad Scientist / Oaken Summons 等）。Juicy Psychmelon / Hybridization 按 7–10 / 1–4 费随并从并集展示。牌库复制/发现的确定剩余集合（Shadow Visions / Selective Breeder / Shek'zara 等）同样入表。学派精确匹配（冰霜/神圣/火焰/邪能/暗影/自然/奥术）与亡灵/1 费法术/5 费以上随从或法术已入表。抉择法术/抉择牌、过载牌、双抽同池、圣契名称前缀已入表。共 215 条规则（含 `CORE_`/`VAN_` 归一化与 `WON_`/`LEG_` 复刻）
- 不含发现/生成；无卡组不猜。不含最低费（Witchwood Piper / Call to Adventure）、不含随从+法术双池换费（Prismatic Lens）、不含抽后再减费、不含牌序（顶/底）、不含相对费用（Spirit of the Frog / Meat Wagon）

### 卡组、战绩、调度

- 卡组库（标签 / 备注 / 按卡组胜率）；剪贴板卡组码
- 战绩：模式/职业/结果主进程筛选后分页（每页 200）；胜率、职业/对阵、月份、连胜、卡组、战棋英雄在主进程对全部记录聚合
- 对局明细（双方已用牌）+ 逐回合文字时间线（构筑 PLAY 顺序；旧记录缺字段不猜）+ 对局笔记；对手重逢历史（精确 BattleTag）
- CSV 导出（防公式注入）/ 数据备份（原子发布，含 WAL、品质档案、manifest）
- 好友局战绩可配置
- 调度：起手手牌 + meta 留牌徽章；云统计分母/可靠性不丢失；来源、格式、段位、时间窗、更新时间公开
- 云统计切片可设置：构筑段位 `legend-diamond`/`legend`、时间窗 `last-patch`/`past-seven`/`past-three`；战棋时间窗同上，MMR 仅核实 `mmr-100`。概览与明细同切片；缓存键含切片，切换后重拉
- 在前 12 热门原型中按卡牌重合度选单一原型并公开命中数；匹配失败或低样本不得给留/换结论
- 命中单一原型后，用已拉明细里的 `coinPlayInfo` / `matchupInfo` 切先后手与对手职业（`coin`=后手，`play`=先手；职业键小写对齐）。嵌套缺失回退顶层，不另发明端点、不藏徽章。组合起手（3–4 张联合留牌）这份 JSON 没有，不伪造
- 演示样本（`_sample`）不得当真实天梯建议
- 原型库：`archetypes.json` 圣甲虫年 20 原型；`meta-stats.json` 可被用户文件/云端覆盖

### 酒馆战棋

- 英雄血甲 / 等级 / 名次、随从池浏览器、异常 / 饰品 / 已见种族
- 对手阵容历史、战斗快照、升级时机（`tierUps`）、战棋战绩
- 换控/换牌结算；三连按实体 `PREMIUM` 排除金色，开战快照后独立冻结
- 本地模拟：basic 蒙特卡洛 + Firestone 官方 pro 引擎；平均伤害 + 明确口径区间（basic 样本极值 / pro 10–90 分位）
- 真实剩余生命+护甲；完整八人大厅才应用 5/10/15 伤害上限；上下文未知时隐藏致死率
- 阵容按 `ZONE_POSITION`；首攻冻结初始盘；锁定交手对手；`VENOMOUS` / `POISONOUS` 分离
- Duo：按 `TEAM_ID` 四盘交给官方引擎；空盘 `cards:[]` 合法；身份不全、不支持机制或 pro 失败则禁用，不回退伪 1v1
- Season 14 Dark Gift 在 zone/reveal 识别后 **全局 fail-close**，UI 明示未建模
- 已知饰品未建模时模拟 fail-close；pro/basic 分开提示限制
- 手动重摆只开放单人模式

### 竞技场

- 轮抽记录与统计；redraft 态
- 已选牌保留真实 pick 顺序
- 云端高胜率参考：仅在 `deckN/drawnN` 达最小样本时展示，标注样本/口径及普通/地下模式
- 职业未知不输出跨职业参考榜；对应模式数据缺失时不跨模式回退
- Discover / 来源不明奥秘按 Wild 并集；draft 七系列不混入生成池
- runKey catchup 可 upsert 当前轮，W/L 窗口始终按 `startTs` 排序
- **逐 pick 评分（HDT/Firestone 同路径）：** 三张候选只从只读内存侧车读 `DraftManager`/`DraftDisplay`（Arena.log 没有选前三选一）。评分用已拉的 Firestone 公开 `deckWr`/`drawnWr`/`pickRate` + Wilson 下界；再加透明卡组修正（曲线缺口 / 同族≥3 / 重复≥2）。无候选或无样本不造分、不推荐。主窗口与 overlay 在 `DRAFT` 场景显示本手三张。不接 HSReplay 私有 `card_pick` / `arenasmith_dyn`

### 主播、OBS、Twitch、窗口

- 游戏画面对手名遮罩（比例定位/可拖/两档时机）；战棋排行榜遮罩
- 记牌器输出脱敏；CSV/备份有意保留真名
- `extraWindows + streamerMode`：全屏层只渲染遮罩贴片，独立面板不受影响
- OBS 自动录制（所有权对账、端点切换、退出结算）；回合提示音（只播一次）
- Twitch 机器人 + OBS 浏览器源（token 鉴权，JOIN 后才连通）
- HTTP overlay：loopback + token；费用/备牌
- 全屏透明层跟随炉石所在 display（含 DPI/热插拔）；独立窗口保留负坐标副屏
- 全局热键、托盘、开机自启（Portable 登记原始可执行文件）
- 更新检查未配置源时开关禁用
- 已知限制：悬停头像的跟随鼠标 tooltip 遮不住（常驻档缓解）

### 安全、存储、发行验证

- 单实例锁；设置磁盘 schema；`hsPath` 拒绝 UNC/device；系统命令绝对路径
- renderer 权限默认拒绝；生产禁 DevTools；preload 拆分
- OBS/Twitch 密钥 `safeStorage`；加密不可用时保留原密文且不被无关保存擦除
- 战绩 WAL + 周期压缩 + fsync；冷启动 catchup 按会话哈希幂等补记
- 卡牌缓存 v6（含 attack / classes）；缺 v6 可读 v5 当 stale；`isCacheFresh` 负 age 视为新鲜
- related / Firestone / 静态数据 TTL、逐记录 schema、失败回退
- 测试与 production 输出隔离；sidecar 进程锁、不可变源码快照、二进制哈希、原子 manifest
- smoke：renderer 初始化完成后确认；asar 无测试/TS/sourcemap
- CI：Node 22.12/24 Windows，钉死 npm；构建 NSIS/portable 并启动 unpacked 产物 smoke

## 未完成 / 部分完成 / 文档曾误标

独立核实日期：2026-08-14。下列项**保留为待办**，不得再写进「已完成」。

### 文档曾误标（已纠正，勿再当缺口或当完工）

| 项                                     | 误标                                 | 实际                                                      |
| -------------------------------------- | ------------------------------------ | --------------------------------------------------------- |
| OutFinder / Oracle / 专用计数器        | AUDIT 第四节仍写成未实现 P0          | 首批已落地；完整 700+ 与协同卡扩表仍是持续维护            |
| Tess / 抽牌池                          | AUDIT 第六节仍列「产品层未做」       | 首批已落地，见上表                                        |
| Studies `anyClass`                     | AUDIT 第 13 轮「落地」条文仍写跨职业 | 同轮 P1 已改回职业+中立；仅 Macaw 等随机卡保留 `anyClass` |
| 数据缓存与 schema                      | 旧 ROADMAP 放在 P2「计划中」         | 卡牌 generation、TTL、v5→v6、相关 Store schema **已做**   |
| Duo 四盘 / 战绩分页 / overlay 跟显示器 | 第十节第 1 轮「仍阻止」快照          | 主链路已落地；Duo 仍缺日志不可见输入（见下）              |

### P0 —— 持续扩表（首批已落地，未完）

- **OutFinder 生成池：** 能声明式编码的 Discover/随机生成已按 HSJSON 扫全，并覆盖从牌库/手牌/对手牌库/对手职业/本局已亡/对手已亡/本局已打出/对手已打出/上一张已打出/本回合已打出/上一回合已打出/本回合第一张/本局弃牌/本回合已亡/上一回合之后已亡/最高费已亡或手牌/最后一只已亡/每类型候选/Choose One 双池/OR 并集/精确 token `ids`/精确攻血/攻击下限/职业限定已亡。非 Discover 的已亡复活查询已补入手写规则。Beaststalker Tavish `AV_113` Improved Secrets 已按核实 token 入池。完整池浏览器（搜索/分页/ATK-HP/关键词/分支页签）已做。仍不做：from the past、copy of、同费召唤、暗赐、英雄技能 Discover；指定目标的鹦鹉（友方/敌方）与跨职业「上一张」；对手手牌 Discover（未知槽不猜）；`or-list` 解析失败的不强猜 ID
- **Oracle：** 首批家族已齐；Tess 覆盖 `GIL_598` / `AV_405`。held3 另含 Hedra `TSC_658` / Mantle Shaper `DEEP_004`（不封顶 3 张）。后续只随补丁扩表，不编造 ID
- **专用计数器协同卡：** 龙/挖掘已有白名单；非 DK 耗尸体仅核实 `END_005`（Bygone Echoes）。DK 尸体计数走职业 Auto。学派协同已按 HSJSON 核实 11 张（Multicaster / Sif / Discovery of Magic 等）

### P1 —— 未完成或部分完成

- **调度多维切片（部分完成）：** 来源/格式/段位/时间窗/单一原型重合度已有。先后手与对手职业取自已拉明细的 `coinPlayInfo` / `matchupInfo`，开局由幸运币/`3` 张手牌判定。**未做：** 组合起手（Firestone 高级调度才有，本仓库 JSON 无此字段）
- **战棋附魔建模（部分完成）：** Dark Gift 已识别并 **fail-close**；`enchantments` 仍为空。取得 36.2 真实 `ATTACHED` fixture 并逐效果验证前不猜
- **Duo 精度边界（部分完成）：** 四盘主链路已通。日志不可见的手牌、英雄技能、任务、奥秘、异常仍 fail-close；手动重摆仅单人

### P2 —— 未完成

- **公开发行身份（需所有者输入）：** 构建/CI/smoke/sidecar 可复现。`author` 仍是 `"you"`，Electron 默认图标，无真实 repository / LICENSE copyright / 签名。只能称自用可构建
- **`main.ts` 拆分：** Tracker 已收成 `cs`/`bg` 会话块，战棋操作在 `trackerBg.ts`；main.ts 的模块级 let 已收进 `AppContext`（`appCtx`）。悬浮层战棋在 `overlayBg.ts`、构筑/对手/选秀在 `overlayConstructed.ts`、HUD/计数器/主播遮罩在 `overlayHud.ts`、定位拖拽缩放在 `overlayFrame.ts`、纯函数在 `overlayMath.ts`；主窗战绩 `appMatches.ts`、竞技场 `appArena.ts`、卡组库 `appDeckLib.ts`、收藏/组卡 `appBuilder.ts`、实时卡组 `appDeck.ts`、设置 `appSettings.ts`；云统计解析 `cloudParse.ts`、端点 `cloudEndpoints.ts`；Tracker 构筑事件分派在 `trackerCs.ts`；IPC 通道登记在 `mainIpcHandlers.ts`；云统计编排在 `mainCloud.ts`、OBS/Twitch/HTTP overlay/侧车在 `mainIntegrations.ts`、托盘/热键/剪贴板/更新在 `mainShell.ts`。窗口生命周期与状态广播仍在 `main.ts` / `mainWindows.ts`。已抽出无 electron 依赖的纯函数：`isNewerVersion`、`fitBoundsToWorkArea` / `resolveExtraPanelBounds` / `overlayBoundsMatchWorkArea` / `parseHsWindowCenter` / `hsWindowCenterKnown` / `extraPanelBoundsPatch` / `extraPanelOffsetX` / `extraPanelRequestedSize` / `extraPanelSavedIsSentinel`、`redactSettings` / `autoLaunchLoginSettings` / `settingsPatchHasAny` / `settingsPatchHasKey` / `settingsPatchHotkeyChanged` / `settingsPatchShouldScheduleUpdates` / `settingsPatchEmpty`、`deckToOverlayJson` / `overlayDeckFromTracker`、构筑刷新键、`constructedMulliganSliceFrom`、`rematchHistoryFrom` / `todayRecordFrom` / `attachMatchRecordKeys` / `matchPageFilterOf` / `matchPagePayload` / `rematchCacheHit` / `withOptionalHistory` / `oppHasName`、`clipboardPollIntervalMs` / `clipboardHiddenToTray` / `clipboardWatchEnabled` / `instancePresent` / `trayShouldCreate` / `trayIconNeedsEmptyFallback` / `trayDisabledShouldRevealMain` / `gameIsMyTurn` / `gameIsInProgress` / `gameHasResult` / `settingEnabled` / `overlayShouldShow` / `oppDeckRowPctKind` / `rendererClipboardWriteAllowed` / `webContentsUrlOrEmpty` / `rendererWebPreferences` / `fullscreenOverlayShouldShow` / `overlayClickThroughIgnore` / `overlayIgnoreUnchanged` / `overlayIgnoringForceRefreshSeed` / `isDevToolsToggleKey` / `devToolsToggleShouldBind` / `mainWindowCloseShouldHide` / `shouldFlashTurn` / `extraPanelSearch` / `extraPanelTitleKey` / `extraPanelTitleFallback` / `extraPanelBoundsSettingKey` / `extraWindowsShouldOpen` / `extraWindowsShouldClose` / `stateContentKey` / `overlayHotkeyAccel` / `overlayHotkeyShouldRegister` / `overlayHotkeyRegisterFailed` / `lastSentStateMissing` / `runningPackagedBuild` / `hasActiveTimer` / `timerShouldUnref` / `broadcastAlreadyScheduled` / `shutdownAlreadyDone` / `processIsQuitting` / `extraPanelNeedsCreate` / `extraPanelIsDeck` / `overlayBoundsNeedFit` / `mainWindowNeedsRestore` / `stateContentKeyReady` / `whenEnabled` / `shouldStayAliveForTray` / `extraWindowReady` / `OVERLAY_ALWAYS_ON_TOP_LEVEL` / `overlayIgnoreMouseOpts` / `windowOpenHandlerDeny` / `mainWindowReadyShouldShow` / `serviceWorkStillWanted` / `stateContentUnchanged` / `skipUnchangedStatePush` / `updateCheckShouldSchedule` / `clipboardPollIntervalUnchanged` / `generationStillCurrent` / `windowIsOpen` / `windowIsVisible` / `nativeDialogParent` / `windowContentsSendable` / `windowVisibilityAction` / `windowVisibilityShouldShow` / `windowVisibilityShouldHide` / `BROADCAST_DEBOUNCE_MS` / `hideOverlayWhenHsExited` / `overlaySceneFlags`、`pickHsInstallDir` / `hsInstallCandidates` / `hsProcessListedInTasklist` / `hsProcessAllowsAction` / `hsProcessCheckAllowed` / `hsProcessErrorShouldAnnounce` / `hsProcessExecFailed` / `hsProcessStateShouldBroadcast` / `hsProcessJustExited` / `overlayDisplaySyncAllowed` / `overlayHsCenterCallbackOk` / `overlayShouldFollowHsProcess` / `windowsSystem32Path` / `tasklistExePath` / `powershellExePath` / `resolveHsLogsDir` / `hsLogsDirKnown` / `hsPathIfKnown` / `stdoutOrEmpty` / `formatMaskOpponentN` / `visibleMatchRecords` / `streamerShouldMaskState`、`parseSmokeResultFile` / `smokeResultFilePresent` / `smokeConsoleMessagePayload` / `smokeUserDataParent` / `smokeCleanupScript` / `smokeResultFileBody` / `smokeFailLoadIsMainFrame` / `smokeSingleInstanceExitCode` / `smokeFinishShouldSkip` / `smokeProcessExitCode` / `smokePendingCleared` / `appRuntimeShouldStart` / `smokeShouldNoteRenderer` / `smokeCleanupHasTarget` / `singleInstanceLockAcquired` / `smokeTimeoutPendingCount` / `smokeRendererNeedsPending`、`arenaShouldFlushContainsOnEvent` / `arenaDraftModeEndsRun` / `arenaEventIs` / `isArenaMatchGameType` / `arenaModeShouldApplyOnMatch` / `arenaModeKnown` / `arenaModeDidChange` / `arenaFlushOk` / `arenaStatsModeField` / `arenaMatchesOf` / `arenaRunsNewestFirst` / `arenaRunNextStartTs` / `arenaRunWindowRecord` / `arenaHeroDisplayName` / `arenaRunPickRows` / `arenaRunHeroClass` / `arenaRunRefCards` / `arenaPickDisplayName` / `arenaRunListExtras` / `pickArenaCloudMap` / `arenaListCloudMap` / `arenaCurrentOffer` / `arenaOfferCanBuild` / `arenaHasDraftChoices` / `arenaCloudStatsOrEmpty` / `arenaOfferLookupFromCard` / `arenaCardCost` / `arenaPickedCardIds` / `arenaActiveDraftRun` / `withArenaCloudWr`、`readPackageVersion` / `newerReleaseTag` / `githubReleasesLatestUrl` / `githubReleaseTagName` / `updateCheckAllowed` / `githubReleaseFetchOk` / `githubReleaseShouldNotify` / `githubReleasesFetchHeaders` / `updateSourceConfigured` / `UPDATE_CHECK_DELAY_MS`、`cardDetailsLite` / `cardDetailsDynamic` / `cardDetailsPayload` / `cardsLoadOnReady` / `memoryReaderStateOrDetached` / `officialGoldImageEligible` / `officialGoldImageShouldFetch`、`parseSimBattlePayload` / `simDamageCapKnown` / `simProAllowed` / `simProResultReady` / `BACKUP_USER_DATA_FILES` / `userDataFile` / `backupDestDir` / `backupManifestJson` / `backupOpenDialogOpts` / `backupCopyUserDataFiles` / `backupIpcOk`、`sharePngDefaultName` / `sharePngSaveDialogOpts` / `httpOverlayListenPort` / `httpOverlayTokenNeedsPersist` / `httpOverlayUrlIfReady` / `httpOverlayListenReady` / `httpOverlayListenLooksFailed` / `httpOverlayShouldListen` / `httpOverlayCanRotate` / `httpOverlayTokenFileBody` / `httpOverlayPersistedToken` / `httpOverlayTokenFileReadable` / `matchesCsvSaveDialogOpts` / `saveDialogFilePath` / `ipcPayloadParsed` / `ipcNonEmpty` / `ipcHasDeckCode` / `ipcCaughtError` / `ipcOk` / `ipcErr` / `ipcImportResult` / `ipcCanceled` / `ipcSavedPath` / `ipcOkFlag` / `ipcInvalid` / `ipcNotFound` / `ipcUnavailable` / `ipcWrite` / `ipcOpenDirResult`、`userThenBundledJson`、`metaStatsOrNull` / `metaStatsSampleFlag`、`clipboardDeckIfChanged` / `clipboardDeckShouldNotify` / `preferredDeckstring` / `preferredDeckstringOrNull` / `deckLibDisplayName` / `deckHeroClassFromDbf`、`obsEffectiveInGame` / `obsRecordClientReady` / `obsClientConnected` / `obsClientConfigFromSettings` / `obsRecordTransition` / `obsRecordShouldStart` / `obsRecordShouldStop` / `obsRecordShouldStopDelayed` / `obsHoldQuitShouldBlock` / `obsShouldHoldQuit` / `OBS_SETTLE_QUIT_MS`、`mergeBgHeroCloudStats` / `withMergedBgHeroCloud` / `cloudFetchHasAny` / `cloudFetchIncomplete` / `cloudRefreshAllowed` / `cloudRefreshStillCurrent` / `constructedStatsNonEmpty` / `cloudMapIfNonEmpty` / `cloudKeepIfNonEmpty` / `cloudMapSize` / `arenaCloudShouldBumpRevision` / `cloudServicePresent` / `cloudStatsShouldEnable` / `cloudConstructedView` / `cloudStateShouldAttach` / `cloudConstructedSliceShouldAttach` / `cloudRetryShouldSchedule` / `constructedDeckKeyUnchanged` / `cloudSliceFromSettings` / `CLOUD_STATS_RETRY_MS` / `CLOUD_DECK_REFRESH_MS`、`clipLogConfigError` / `logConfigHasLocalAppData` / `logConfigShouldEnsure`、`wrapEncryptedSecret` / `secretDecryptReady` / `secretEncryptAvailable`、`twitchDeckShare` / `twitchBotSyncArgs` / `twitchBotConnected`、`BG_SIM_PRO_TIMEOUT_MS`、`shouldPersistMatch` / `powerCatchupFinal` / `emptyGame` / `schoolsToList` / `entityIsHero` / `bgRound` / `costBucketIndex` / `formatMmSs` / `clampBodyZoom` / `overlayArtLocale` / `qualityGlyph` / `overlayDeckDisplayName` / `genPoolHeadingKey` / `genPoolEmptyKey` / `overlayMetaNum` / `oraclePopKeys` / `maskedHttpOverlayUrl` / `isBattlegroundsType` / `matchMonthKey` / `matchStreakFrom` / `matchWlOf` / `manaCurveBucket` / `picksToCurve` / `formatPaddedMmSs` / `drawCumPercents` / `thinkLineShouldShow` / `constructedSliceFlags` / `heldOracleCap` / `atLeastOneDrawProb`。IPC 入参 schema 已覆盖战绩筛选/分页（offset≥0、limit 1–1000）、竞技场模式、对局笔记、卡组导入/库、卡牌 id/品质、分享图 PNG、`overlay-set-ignore` 严格布尔；模拟盘面/血量/回合/英雄 id 走 `bgSimSanitize`，设置仍走 `settingsSchema`
- **抽牌池扩表：** 已核实 221 条规则（HSJSON `cards.collectible.json`）。其余按核实 ID 追加。不含发现/生成、不含「抽一张再按条件减费」（如 Call Pet / Devout Dungeoneer）、不含动态最低费（Witchwood Piper / Call to Adventure）、不含随从+法术换费双池（Prismatic Lens）、不含牌库底部两张（`TIME_023` Contingency，无牌序）、不含相对费用（`TRL_060` Spirit of the Frog / Meat Wagon / Dinner Performer）、不含检索自身（Patches / Peddler）、不含牌序（Ohn'ahra）、不含未核实 token（Shred of Time / Gelbin Aura / Crewmates）、不含双池 AND（Torga Kindred，HSJSON 无 KINDRED mechanic）、不含无 mechanic 的耗尸体、不含星际阵营（HSJSON 无 TERRAN/PROTOSS race）

### P3 —— 挂起

- ~~overlay 徽章：缩放重测 / 结算残留 / 同帧双刷~~ **已做：** 徽章增减后固定高度重测；`gameOver` 清零本回合出牌，overlay 非对局不显示；同帧只 `patchCounters` 一次
- ~~持有概率与抽牌%并列~~ **已做：** overlay 格子只显示下一抽或「手/held」；持有%只在 tooltip。列宽 38px 不够并排两个数字
- 「起始休眠」DORMANT 置位顺序：**PLAY / SHOW / FULL_ENTITY 块内已锁**（ZONE 先于独立 `TAG_CHANGE DORMANT` 时推迟到 `BLOCK_END` / `closePending`）。块外「ZONE 已即时发出后再单独 `TAG_CHANGE DORMANT`」仍待真实日志，不猜
- ~~`npm test` incremental；`dist` 僵尸测试 js 清理脚本~~ **已做：** `tsconfig.main.test.json` 开 incremental；`build:test` 用 `prune-test-dist.mjs` 只删无对应 `.ts` 的产物；生产校验扫 `dist/main/**/*.test.js`

## 明确不做

- 收藏 / 开包 / 成就 —— 依赖读内存，与日志优先定位冲突（仓库内 `memoryReader.ts` 是默认关闭的实验性只读侧车，不写内存、不注入）
- 游戏内换肤、表情增强
- 自动操作（自动打牌 / AutoSquelch 等）
- 完整图形录像回放（文字时间线已做，见已完成清单）
- 商店三连高亮
- HSReplay 私有 Arenasmith `card_pick` / `arenasmith_dyn`（需对方 OAuth；公开 Firestone 统计已覆盖逐 pick 展示）
- HDT 插件 ABI、云账户/跨设备、互动 Twitch 扩展 —— 生态能力，不纳入本地核心验收
- Razer Chroma 等外设灯效

## 长期 backlog（价值存疑，待定）

- 语音播报 / 语音控制
- 本地 HTTP：手机浏览器查看战绩
- 好友对战专用 BO3 记分板

## 维护型数据资产

| 资产                                       | 位置                                                                  | 更新时机                 |
| ------------------------------------------ | --------------------------------------------------------------------- | ------------------------ |
| 标准系列白名单                             | `cards.ts` `STANDARD_SETS`                                            | 每年轮换                 |
| Arena draft 系列与 Discover 规则           | `cards.ts` + `tracker.ts` / 云端 offered                              | 每次 Arena 补丁          |
| 奥秘触发规则表                             | `hs/secrets.ts` `SECRET_TRIGGERS`                                     | 新奥秘发布               |
| 原型定义                                   | `data/archetypes.json`                                                | 天梯环境变化             |
| 调度/胜率样本                              | `data/meta-stats.json`                                                | 随原型或云端覆盖         |
| 衍生卡关系快照                             | `data/related-cards.json`                                             | 「刷新卡牌数据」自动重抓 |
| 卡牌数据库缓存                             | HearthstoneJSON v6（含 attack / classes）                             | 自动                     |
| OutFinder / Oracle / 抽牌池 / 计数器白名单 | `hs/outFinder.ts`、`oracles.ts`、`poolRules.ts`、`specialCounters.ts` | 随卡牌补丁按核实 ID      |
