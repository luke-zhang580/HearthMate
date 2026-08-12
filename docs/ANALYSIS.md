# 实现分析：如何从零做一个"类 Firestone"的炉石助手

本文回答三个问题：Firestone 是怎么工作的、为什么我们能摆脱 Overwolf、本项目的架构与后续路线。

## 1. Firestone 的工作原理

[Firestone](https://github.com/Zero-to-Heroes/firestone)（Zero-to-Heroes/firestone）是一个 **Overwolf 平台应用**：

- **技术栈**：TypeScript + Angular 的 nx monorepo，功能拆成 `libs/` 下的模块（`game-state`、`constructed`、`battlegrounds`、`arena`、`collection`、`memory`、`settings`…）
- **数据来源**分三类：
  1. **游戏日志文件**（所有卡组跟踪器的根基）：炉石客户端会把每个对局的完整事件流写进日志
  2. **内存读取**：通过 Overwolf 的 C# 插件读取炉石进程内存，才能拿到日志里没有的信息——收藏、卡包、商店、天梯段位详情、战棋阵容细节等（其 `libs/memory` 模块，以及社区的 HearthMirror 技术）
  3. **云端服务**：Firestone 自家 API 提供战棋英雄胜率、组牌统计、全球 meta 数据；这也是它订阅收费的主要价值
- **Overwolf 提供**：游戏内悬浮窗、进程事件、发行/更新渠道——这就是那个"讨厌的启动器"存在的原因

## 2. 为什么可以不用 Overwolf

核心洞察：**卡组跟踪本身只需要读日志文件**，这是纯粹的本地文件 IO：

- 悬浮窗 → 用 Electron 的透明置顶无边框窗口自绘（HDT 用 WPF 做了同样的事）
- 游戏事件 → 自己解析日志（本项目已实现）
- 内存读取 → 只有收藏跟踪等少数功能需要，可以后续单独攻克或放弃
- 云端 meta 数据 → 可接第三方公开数据，或不做

## 3. 数据管线（本项目实现）

### 3.1 日志开关：log.config

`%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 控制客户端输出哪些日志。本项目启动时自动补全
`[Power] Verbose=true`、`[Decks]`、`[LoadingScreen]`、`[Arena]` 四节（改动后需重启炉石）。

### 3.2 日志目录结构

客户端每次启动新建 `<炉石目录>\Logs\Hearthstone_YYYY_MM_DD_HH_MM_SS\`，内含 `Power.log`、`Decks.log`、`LoadingScreen.log` 等。`logWatcher.ts` 每 400ms 轮询：发现新会话目录就切换并做一次追赶解析（Power.log 只从最后一个 `CREATE_GAME` 开始，避免重放几十兆历史），之后按字节偏移增量读取。

### 3.3 Power.log：对局事件流（最关键）

`GameState.DebugPrintPower()` 打印一套**实体-标签状态机**（`PowerTaskList.*` 是动画同步的副本，忽略）：

```
CREATE_GAME                                    对局开始，重置一切
  GameEntity EntityID=1                        全局实体（TURN/STEP/STATE 标签在它身上）
  Player EntityID=2 PlayerID=1 ...             玩家实体（CONTROLLER/HERO_ENTITY）
FULL_ENTITY - Creating ID=4 CardID=            实体创建（自己牌库开局 30 张，CardID 为空=未知）
SHOW_ENTITY - Updating Entity=[...id=98...] CardID=EDR_272   隐藏实体被揭示（你抽到的牌）
TAG_CHANGE Entity=[...] tag=ZONE value=HAND    区域变化：DECK→HAND=抽牌，HAND→PLAY=打出…
TAG_CHANGE Entity=<名字> tag=PLAYSTATE value=WON            胜负
TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE       对局结束
BLOCK_START BlockType=PLAY Entity=[...]        动作块：区分"打出"与"弃牌/被偷"等
GameState.DebugPrintGame() - GameType=GT_RANKED / PlayerID=1, PlayerName=xxx   模式与玩家名
```

`powerLog.ts` 还原实体状态并发出语义事件（zone/turn/hero/gameOver…），要点：

- **本地玩家判定**：联机对局中只有对手名字是 `UNKNOWN HUMAN PLAYER`，据此确定"我"；兜底逻辑是"调度阶段只有我的手牌会被揭示"
- **区域变化语义**：`DECK→HAND` 抽牌、`HAND→DECK` 调度换回/洗回、`DECK→PLAY/GRAVEYARD` 从牌库直接打出/烧牌、对手 `HAND→PLAY` 且处于 PLAY 块内=对手用牌
- **胜负**：`PLAYSTATE` 的实体引用有玩家名/数字实体 id 两种形式，统一解析到 playerId

### 3.4 Decks.log：当前卡组自动检测

排队进对局时客户端会打印整套卡组与**卡组码**（构筑是 `Finding Game With Deck:`，竞技场是 `Starting Arena Game With Deck:`），取最近一次排队的卡组码即为本局套牌——这就是"打开就能用、不用手动导入"的原理。

### 3.5 卡组码（deckstring）与卡牌数据库

- 卡组码 = base64(varint 流)：版本、模式、英雄 dbfId、单张/双张/N 张列表，尾部可选备牌区（ETC 乐队、千变机甲），`deckstring.ts` 实现解码
- 卡牌静态数据用 [HearthstoneJSON](https://hearthstonejson.com)：`https://api.hearthstonejson.com/v1/latest/{zhCN|enUS}/cards.json`，含 `dbfId ↔ cardId ↔ 本地化名称/费用/稀有度`，双语各缓存一份，实现"界面语言切换=卡牌名切换"
- 卡牌条图（悬浮层背景）：`https://art.hearthstonejson.com/v1/tiles/{cardId}.png`

### 3.6 LoadingScreen.log：场景检测

`prevMode=HUB currMode=GAMEPLAY` 等行给出当前场景（主界面/竞技场/对局中），用于控制悬浮层显隐。

## 4. 架构总览

```
炉石客户端 ──写──> Logs\Hearthstone_*\{Power,Decks,LoadingScreen}.log
                         │ 400ms 轮询增量读取 (logWatcher)
                         ▼
        powerLog / decksLog / loadingScreen 三个解析器
                         │ 语义事件
                         ▼
                    tracker（聚合状态）──> stats（战绩落盘）
                         │ IPC 广播（80ms 节流）
            ┌────────────┴────────────┐
            ▼                         ▼
      主窗口（管理/设置/战绩）   悬浮层（透明置顶、鼠标穿透+局部交互）
```

主进程核心逻辑不依赖 Electron，可用 `node --test` 单测、用 `tools/replay.ts` 对真实日志离线回放（本机 50 万行 Power.log 312ms 解析完，17 局全部正确识别）。

## 5. 与 Firestone 的功能差距 & 路线图

| 功能 | Firestone 的做法 | 本项目路线 |
|---|---|---|
| 构筑/竞技场卡组跟踪 | 日志 | ✅ v0.1 已实现 |
| 对手用牌/手牌数 | 日志 | ✅ v0.1 已实现 |
| 战绩统计 | 日志 + 云端 | ✅ 本地版已实现，可扩展图表 |
| 奥秘助手（排除法提示） | 日志 + 规则库 | ✅ v0.2 已实现：候选池取自卡牌数据库（SECRET 机制），触发排除规则见 `src/main/hs/secrets.ts`，新奥秘只需往表里加一行 |
| 卡牌衍生物查看 | 自家整理的关联数据 | ✅ v0.3 完整实现：**炉石官网卡牌库 API**（hearthstone.blizzard.com/en-us/api/cards，免认证，与 battle.net Game Data API 同构）提供官方 `childIds`/`parentId` 关系；配合反向索引（衍生物→所有来源卡）与 token 命名规则兜底。快照内置于 `data/related-cards.json`，应用内"刷新卡牌数据"或 `npm run fetch-related` 可更新 |
| 酒馆战棋英雄/伙伴胜率 | 自家云端 meta API | 需要外部数据源；对局内的战棋阵容跟踪可用日志做 |
| 竞技场选牌评分 | 云端 | 可接第三方公开数据或不做 |
| 收藏/开包跟踪 | Overwolf 内存读取插件 | 最难：需要读 Unity 进程内存（社区方案 HearthMirror）；建议放最后或放弃 |
| 换肤/表情等 QoL | 内存/注入 | 不建议做（风险高） |

## 6. 合规与风险

- 读取本地日志文件是暴雪长期默许的做法（HDT、Firestone、HSReplay 均基于此运行多年）；日志本身就是暴雪为第三方跟踪器保留的接口
- 不要做的事：写内存、注入、模拟操作、自动打牌——这些才是封号风险区
- 维护成本：大版本补丁偶尔改日志格式/新增机制（如新的备牌区卡牌），需要小幅跟进；HearthstoneJSON 会随版本自动更新

## 7. 参考

- Firestone 源码: https://github.com/Zero-to-Heroes/firestone
- HDT（C# 同类实现，日志解析的事实标准）: https://github.com/HearthSim/Hearthstone-Deck-Tracker
- HearthstoneJSON 数据与卡图: https://hearthstonejson.com
- HearthSim 社区（日志格式研究）: https://hearthsim.info
