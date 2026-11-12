# 待修复问题

用户 2026-11-05 曾将下列两项记为择期。**2026-11-08 改口：纳入本轮，须在最终 G1 之前修完**（ROADMAP §4 D30）。口径按本机 Firestone **19.3.2**（线程 G 的本机解包取证）。两项已修（`b097d5f0`，方案甲 keep_fill / 影子锁测；B001 畸形值跟进 `66a2310e`），已随 `720d52a7` 通过本地正式 G1。

冻结候选的根工作区与金标回放已通过，正式结果和真实环境验收分项见 [路线图 §1](docs/ROADMAP.md#1-当前状态)。下方保留当时的取证、裁定与开工记录。

取证说明：线程 G 的对话本身没有单独写 B001 / B002 结论。下面是用本机取证脚本 `tools/dump_modules.py` 从已美化的 `pretty/main.js` 抽出的卡模块与解析器（安装包 19.3.2，公开 GitHub `0a30f066` 早于这些卡的现行实现，不以公开仓为准）。

## B004 对手生成候选与 Firestone 19.3.2 的实战差异

Firestone 的 729 个手牌推测卡号与协同高亮的 D63 统计是两套范围。当前有 345 个卡号接上了共用候选入口。筛选依据是解包中 `dynamicPool` 与 `guessInfo` 直接调用同一筛选器，并且 HearthMate 有不依赖结算时状态的收藏池规则。这个数字表示入口覆盖，仍需核对逐张牌的卡面、完整过滤条件、来源日志及实战显示。

- 共用入口只在已确认的标准、狂野对局启用。竞技场与乱斗有独立候选限制，需要核对后再接。
- 345 项内需要确认职业、赛制、禁配、规则版本、来源实体和实际候选。自动字段检查只对照了能识别的类型、费用和种族约束。
- 其余卡号中仍有固定候选与专用处理。逐项确认已经可用的路径，避免重复统计或替换有效规则。
- `CATA_153` 奥拉基尔，风暴之主需要生成时攻值与合法候选池费用上限。不能从事后攻击力反推。
- `BE_298` 洞见之子需要生成时公开关键词和对应符文组合。现有符文分池缺少与对手手牌实体的绑定。
- `TIME_EVENT_999t` 时间之沙有碎裂标签门槛。通过门槛后还需按生成方职业查询该手牌的候选。
- 游戏内悬停的卡面网格需要真机验收。分别核对生成池展示、目标描边、固定滚动和同名实体切换。

## B003 D63 协同高亮仍需逐牌来源、区域或实体证据

2026-11-10 补录后仍未登记的六张，以及已登记但只做了可确认部分的边界。这里跟踪悬停协同高亮。旧 G1 的覆盖范围见 [D63 对账](docs/card-support-questions.md#d63)。

| 卡牌 | 缺口与补齐条件 |
| --- | --- |
| 受缚之魂 `RLK_214t` | 大图应列噬魂者之镰这局开场吞掉的随从。当前高亮扫描没有已移出牌库的实体，也未找到可复用的逐实体吞噬账。需先从真实开局及重连日志证明哪几张由镰刀移出，再接提示框。 |
| 冻感舞步 `JAM_006` | 应亮对方手牌与牌库里的已公开随从。当前高亮回包只描述我方区域，需要对手侧的可见牌与所在区域，以及对应的画面定位。未知手牌和推测牌库不参与。 |
| 海关执法者 `VAC_440` | 应亮对方手牌与牌库里开局不在其套牌中的牌。在冻感舞步的区域证据之外，还须证明这张具体牌的来源。公开卡名或原型推测不能证明来源。 |
| 礼盒雏龙 `TOY_386` | 应亮我方手牌与牌库中的龙，但排除正在悬停的那一个实例，同名另一张仍可亮。回包目前只按卡号与区域定位，游戏内内存悬停也缺实例号。需贯通悬停实例与目标行，聚合行需要明确显示口径。 |
| 恶兆邪火 `GDB_121` | 应亮开局不在套牌中的恶魔。现有打出来源账不等同于当前手牌及牌库的每张实例，原始副本与后来洗入的副本可能共用卡号。需连接当前区域、实例和出生来源，并区分重连后的未知状态。 |
| 泰瑟兰·血望者 `WW_430` | 与恶兆邪火共用来源缺口，另外需按实例读到该牌当前费用，且只亮大于 1 费的牌。未知费用、已经减到 1 费及来源不明的牌均不可按卡面原价猜测。 |
| 空角恐角龙 `DINO_416`、重生的翼手龙 `TLC_436`、无限滞留 `WORK_028` | 已按卡面补明确产残骸及倍增残骸的目标，例如天灾谷物、扛包收尸人、法瑞克。归档中 `GENERATE_CORPSE` 没有目标，暂不扩到依靠生成随从再死亡的间接产骸链。锻造后的悼词宣诵者可产残骸，未锻造版本不亮。 |
| 纳迦侍从 `TID_098` | 卡面是「在你对本随从施放一个法术后，抽一张牌。」已补能选中友方随从的确定候选，包括可选任意随从的法术。目标取自归档标签并用卡面约束筛选，条件式目标、当拍免疫或扰魔等实战可选性仍需单独处理。 |
| 烬根毁灭者 `FIR_955`、影随员工 `WORK_032` | 已补牌面明确会对我方英雄造成伤害的候选，包括双方英雄一起受到伤害的牌。命中代表有这种用法。敌方造成的伤害由对局决定，卡面费用写作消耗生命、只观察伤害或阻止伤害的牌不作自伤来源。 |
| 时光之主诺兹多姆 `TIME_063` | 已补构建 256589 对应的黑暗帝国集合。后续版本若换最新扩展或发迷你系列，需要更新版本映射。没有复核过的版本不沿用旧集合。 |

## B001 法术重定向后的历史目标归属

- 状态：**已修（`b097d5f0`；畸形值跟进 `66a2310e`），已随 `720d52a7` 通过本地正式 G1**（方案甲 keep_fill）。
- 影响：女伯爵莉亚德琳 `BT_334` / `CORE_BT_334`、话痨鹦鹉 `VAC_407`。
- 场景：法术 PLAY 块先带一个 Target，随后被扰咒术等改写 `CARD_TARGET`，或同一 PLAY 内目标被清零。
- 当前处理：`power.rs` 的 `note_play_target` 按 PLAY 首次正目标 keep_fill（已有正目标则忽略之后的 `CARD_TARGET` 改写 / 清零）。块头 `Target=0` 且尚未补到正目标时，畸形 `CARD_TARGET`（非数字或负数）使本次目标保持未知且不再补全；块头缺省时，畸形值与已有 `None` 同值早退，后续正目标仍可补全。已有正目标时畸形值与改写一样忽略。
- 依据：[Q12.1](docs/card-support-questions.md#q121-被重定向的法术按原目标还是实际目标计入)。

### Firestone 19.3.2 怎么做

1. **只在 CARD_PLAYED 记一次目标**，来源是 PLAY 块的 `Target`（手牌进 PLAY 那一刻），不是事后的 `CARD_TARGET` 标签。解析器 `libs/power-log-parser/src/lib/parsers/card-played-from-hand-parser.ts`：`targetId = parentAction.Target`，写入事件的 `TargetEntityId`。束里没有按 `GameTag.CARD_TARGET` 改写施法历史的解析器。
2. **被反制的法术不进历史**（`updateSpellsPlayedThisMatch(isCardCountered ? null : card, …)`）。
3. **友方 / 敌方按「当时这副套牌的英雄 + 场面」分类**（`DeckState.updateSpellsPlayedThisMatch`）：目标实体 ID 在本侧 `board ∪ hero` 里 → `spellsPlayedOnFriendlyEntities`（若还在 `board` 上再进 `spellsPlayedOnFriendlyMinions`）；有目标但不在本侧 → `spellsPlayedOnEnemyEntities`；没有目标则两边都不进。
4. **莉亚德琳**（`libs/game-state/src/lib/services/cards/lady-liadrin.ts`）：候选池 = 友方列表里所有有 `cardId` 的法术，按时间顺序、允许重复。只有对手侧、且所有入选法术都是同一张时，才把生成物猜成那一张；我方生成物只给池、不猜单卡。
5. **话痨鹦鹉**（`libs/game-state/src/lib/services/cards/global/chatty-macaw.ts`）：相关卡 = 敌方列表的**最后一张**（`at(-1)`）。空则无相关卡。

结论：**按原目标（PLAY 块首次 Target）计入，不跟随后续重定向 / 清零。** 这就是「跟 Firestone 一样」。

### 本仓库要实现的改动

**2026-11-09 扰咒术日志后选定方案甲**：改全局 `note_play_target`（keep_fill）。已定：冻结已出现的正目标、`Target=0` 仍允许 CARD_TARGET 补全、对手莉亚德琳不做手牌贴身份、VAC_407 非角色不在本条扩大。已修（`b097d5f0`），已随 `720d52a7` 通过本地正式 G1。

## B002 暗脉女勋爵影子的法术绑定

- 状态：**已修（`b097d5f0`），已随 `720d52a7` 通过本地正式 G1**（影子锁测；本体预览已有；影子 token 按 Firestone **不做绑定**）。
- 影响：影子「具象暗影」`REV_373t`、附魔「黑暗常驻」`REV_373e`；本体 `REV_373` / `CORE_REV_373`。
- 当前处理：本体 lastShadow 已验收；影子不套用本体随后变化的 lastShadow。
- 依据：[Q12.2](docs/card-support-questions.md#q122-暗脉女勋爵影子保存的法术如何从日志核实)。

### Firestone 19.3.2 怎么做

1. **只有本体模块** `libs/game-state/src/lib/services/cards/global/lady-darkvein.ts`：`getRelatedCards` = `spellsPlayedThisMatch` 里学派为暗影的**最后一张**（`filter(…SHADOW).pop()`）。没有 `REV_373t` / `REV_373e` 卡模块。
2. 协同高亮：本体只高亮我方手牌 / 牌库里的暗影法术（`card_highlights` 的 `spell ∧ shadow`），不是影子上的绑定。
3. 静态关联表：`REV_373` / `CORE_REV_373` → `REV_373t`（衍生关系），不含法术绑定。
4. `CARDS_THAT_REMEMBER_SPELLS_PLAYED`（指挥官西瓦拉等）名单里**没有**暗脉女勋爵。

结论：**跟 Firestone 一样只做本体「本局最后一张暗影法术」预览；影子 token 不显示绑定法术、不从附魔猜 script tag。** 现有「影子不抄本体随后变化的 lastShadow」与此一致。本条收口不要求再解 `REV_373e` 的编码。

### 本仓库要实现的改动

1. 核对本体 `REV_373` / `CORE_REV_373` 的 lastShadow 与 Firestone 相同：本局成功施放（不含被反制）的暗影法术取最后一张。已有 CS-R19 矩阵则只补文档，不改行为。
2. `REV_373t`：继续无绑定候选（未知则不出，U-7）。在规则 / 注释里写明「与 Firestone 19.3.2 一致，不是漏做」。
3. 不要把本体后来打出的暗影法术回写到已经生成的影子上。

## 开工前核对（2026-11-09）

下列是按「现在就要改代码」把 HEAD、金标、Firestone 19.3.2 解包对过之后仍缺的信息和数据。能补的已写在下面；标了 **不确定** 的不擅自选，等裁定。

### 已核对、可直接用的事实

- 本机解包取证包含 `pretty/main.js`、`extract/mod-lady-liadrin.js`、`mod-chatty-macaw.js`、`mod-lady-darkvein.js`（不入库）。公开 GitHub `0a30f066` 过时，不以它为准。
- 真实日志样本（仓库内）：`crates/hm-core/tests/fixtures/power-log/armor-absorb-2026-11-01.log` 第 1301–1304 行，致聋术 `JAM_022` 的 `BLOCK_START … Target=[… id=137 …]` **已经带正目标**，紧接着同一实体 `CARD_TARGET value=137`（同值，不是改写）。说明常见有目标法术在 PLAY 块头就有 `Target=`。
- HEAD 解析器：`crates/hm-core/src/log/power.rs` `handle_block_start` 读 PLAY 的 `Target=`；`note_play_target`（约 3957 行）keep_fill：已有正目标则忽略随后 `CARD_TARGET` 改写 / 清零。`events.rs` 写明「第一段 Zone 可能早于 CARD_TARGET」，读者在 `BLOCK_END` 封口前看到的是未完成。
- 消费：`data/rules/genPool.json` — `BT_334` `castTarget: friendly`（`CORE_BT_334` 剥前缀命中）；`VAC_407` `castTarget: enemy` + `lastPlayed`；`REV_373` lastShadow（`CORE_REV_373` 同样剥前缀）。**没有** `REV_373t` / `REV_373e` 行；`gen_pool.rs`：无规则则调用方隐藏。
- 金标：`crates/hm-golden/tests/card_support.rs` `cast_history` 表（约 488–503 行）和 `S1|REV_373 …`（约 300–302 行）。合成夹具 `stage_cast` 展开为 `BLOCK_START … Target={initial}`，额外标签写在 Zone 之后、`BLOCK_END` 之前。
- Firestone `CardTargetParser`（`pretty/main.js` ~37676）只给**回放动作条**合并 POWER/TRIGGER 的 target，**不**回写 `spellsPlayedOnFriendlyEntities` / `spellsPlayedOnEnemyEntities`。莉亚德琳 / 鹦鹉走的是 `CARD_PLAYED` 那一次的 `parentAction.Target`。
- 扰咒术改写样本：本机 `Hearthstone_2026_11_09_00_30_57/Power.log`（不入库），见下文「扰咒术真实样本」。`CARD_TARGET` 打在法术实体上，value 从原随从改成扰咒师。

### B001：HEAD 金标对照（改代码时必须一起改期望）

`cast_history` 列：目标类型 | 相对控制者 | PLAY 的 Target 实体 | 块内附加 | 莉亚德琳期望 | 话痨鹦鹉期望。

| 行 | 现期望 | 若冻结 PLAY 首次正目标 |
| --- | --- | --- |
| `M\|1\|90\|\|CS2_061\|` | 莉亚德琳 `CS2_061`，鹦鹉空 | 不变 |
| `M\|2\|0\|@100 CARD_TARGET=90\|\|CS2_061` | PLAY Target=0，靠 CARD_TARGET 补敌方 90；鹦鹉 `CS2_061` | **已裁定不变**（维持补全） |
| `M\|1\|90\|@100 CARD_TARGET=0\|?\|?` | 清零 → 两边未知 | 应变为莉亚德琳 `CS2_061`，鹦鹉空 |
| `M\|1\|90\|@100 CARD_TARGET=91;@100 CARD_TARGET=90\|?\|?` | 改写 → 两边未知 | 应变为莉亚德琳 `CS2_061`，鹦鹉空（夹具没有实体 91，只证明「改写被忽略」） |
| `LOCATION\|2\|90\|\|\|?` | 敌方非角色：莉亚德琳空，鹦鹉未知 | 本条不扩大；仍是 Q12 的 VAC_407 非角色资格 |

`H|1|90|@90 p=2;@100 267=90`：先按控制者 1 冻结，再换控。这是「观察时冻结」，与 B001 的重定向不是同一件事，现期望应保持。

### B001：会碰到的其它读者（改 `note_play_target` 就是改全局）

同一份 `PlayTargetObservation` 还被：

- 扰咒术奥秘排除（`session.rs` `require_minion_target`：封口时目标须是随从）
- 角色目标施放计数 `PlayTimeline::character_casts`
- 恶念变异体 `CATA_697` 的 `play_target_entity`（正 id 才写入 Zone 块上下文）
- 一切 `castTarget` 生成池，不只有莉亚德琳 / 鹦鹉

Firestone 把「套牌施法历史」和「回放动作条上的 CARD_TARGET」分成两路。本仓库只有这一路。2026-11-09 日志证明改写走 `note_play_target`，已选方案甲。`castTarget` 规则表里目前只有 `BT_334` 与 `VAC_407`。

### B002：HEAD 已与 Firestone 对齐的部分

- 本体 lastShadow 金标已有（含反制、对手侧、重连清空）。
- `REV_373t` 不在 `genPool.json`，动态相关为隐藏；`data/related-cards.json` 按 dbfId，不含卡号字符串 `REV_373`（静态子卡若有，是官网 childIds，不是法术绑定）。
- 收口是「影子不显示绑定」：代码路径本来如此；`b097d5f0` 已加**锁测**（打出暗影后查 `REV_373t` 仍无动态池）和 `gen_pool.rs` 模块注释。

`rule-cards.json` 子集里有 `REV_373` 卡面，没有 `REV_373t` / `REV_373e` 条目；完整 256589 CardDefs 的 token 文案以 Q12.2 为准。

### 缺的数据（补不了的）

1. ~~扰咒术 `CARD_TARGET` 打在哪个实体上~~：2026-11-09 样本已回答，打在 PLAY 发起者（法术）上，并改写 value。
2. PLAY 块 `Target=0`、之后才出现正 `CARD_TARGET` 的真实对局日志：已裁定维持补全，**不挡开工**。本把扰咒术 PLAY 本身是 `Target=0`（奥秘），与施法目标补全不是同一条。
3. 暗脉女勋爵生成影子后再施放暗影法术的原始日志：B002 已裁定不靠它关单。

### 已裁定（2026-11-09）

- **B002 收口**：金标锁「打出暗影后 `REV_373t` 仍无动态池」+ `gen_pool.rs` / 本文件注释即可关单，不要求真机悬停。
- **扰咒术日志**：用户尚未打；随后打一把再交会话目录。B001 的解析器改哪一层 **等这份日志**，不用合成用例先收口。
- **B002 暂不单独入库**：与 B001 一起再动。
- **`Target=0` 后补 `CARD_TARGET`**：维持 HEAD。B001 只冻结**已经出现过的正目标**；块头 `Target=0` 仍允许用后来的正 `CARD_TARGET` 补全。现有金标 `M|2|0|@100 CARD_TARGET=90` 的鹦鹉期望不动。
- **对手莉亚德琳手牌贴身份**：B001 不做。悬停对手莉亚德琳仍只给完整池；不把对手手里的生成物标成某一张法术。
- **解析器改哪一层（2026-11-09 日志后）**：**方案甲**，改全局 `note_play_target`。依据见下节扰咒术样本：改写打在 PLAY 发起者上，走的就是这条函数；与 Firestone「只记 PLAY 首次 Target」对齐后，其它读者（`character_casts`、扰咒术排除）也应看到原目标，不必另开一份只给两张卡。

### 扰咒术真实样本（2026-11-09，不入库）

会话 `C:\Program Files (x86)\Hearthstone\Logs\Hearthstone_2026_11_09_00_30_57\Power.log`。只计 `GameState.DebugPrintPower()`。本文件第三局 `CREATE_GAME` 第 14729 行：本机 player 2 法师 `HERO_08a`，对手 player 1 潜行者 `HERO_03bg`（对决潜伏者）。本机打出扰咒术；对手法术被重定向。

时间线（行号为该 `Power.log`）：

1. 第 27512 行：本机 PLAY 扰咒术 `tt_010` id=186，`Target=0`（奥秘无目标），进 SECRET。
2. 第 28732 行：对手 PLAY `BRM_007` 夜幕奇袭 id=27，**块头已经带正目标**：`Target=[青玉之灵 id=11 … player=1]`（对手场上友方随从）。
3. 第 28745–28756 行：同块 `SHOW_ENTITY` 揭示 `CardID=BRM_007`，标签 `CARD_TARGET=11`（与块头 Target **同值**，不是改写）。HEAD 此处 `note_play_target(27, "11")` 会因同值直接 return。
4. 第 28772–28796 行：嵌套 `TRIGGER` 扰咒术 `TriggerKeyword=SECRET`。生成 `tt_010a` 扰咒师 id=194（1 攻 3 血，`CONTROLLER=2`，本机场面）。紧接着 **`TAG_CHANGE Entity=27 tag=CARD_TARGET value=194`**：改写打在**法术实体（PLAY 发起者）**上，原 11 → 扰咒师 194。
5. 第 28861–28865 行：法术 `POWER` 块 `Target=194`；`META_DATA OVERRIDE_HISTORY` + `HISTORY_TARGET Info=194`。结算与历史条用**实际**目标；三张洗入牌库的复制 `DISPLAYED_CREATOR=27`。

keep_fill（`b097d5f0`）：`note_play_target(27, "194")` 见已有正目标 11，忽略改写、历史保持 11。Firestone 只读第 2 步的 `parentAction.Target=11`，不读第 4 步。

本会话另有两局（法师 vs 法师、法师 vs 死亡骑士）未触发扰咒术；第一局留牌里出现过 `tt_010` id=30，未打出。

## 开工单（2026-11-09）

按「现在就要改代码」把步骤、文件、期望、命令写齐。B002 材料已齐。B001 扰咒术日志已到，**选定方案甲**；与 B002 一起再动（11-09 早先裁定仍有效）。方案乙段落仅留作对照，不要按乙改。

### B002（材料齐，可先做）

生产卡库 `data/cards-snapshot-zhCN.json.gz` 有 `REV_373t`（dbfId 79311，具象暗影）和 `REV_373e`。`dynamic_related_for` 对 `REV_373t` 不会走附魔反查 / 实体关联白名单（那些只认 `EDR_494` / `RLK_086` / `BE_055t` 等），也没有 genPool 行，结果是隐藏。

1. `crates/hm-core/src/rules/gen_pool.rs` 模块注释补一句：`REV_373t` / `REV_373e` 故意不登记；与 Firestone 19.3.2 一致，影子不显示绑定法术（B002）。JSON 规则表不能写注释。
2. `crates/hm-golden/tests/card_support.rs` `cast_history`：在已有 `pool(&t, "REV_373", "EX1_622")` 之后加 `pool(&t, "REV_373t", "?")`；重连后、以及后来打出 `EX1_302` 本体变为 `EX1_302` 时，影子仍是 `"?"`。本文件体积约 73 KB，上限 128 KB。
3. 不改 `genPool.json` 的 `REV_373` 行，不给 `REV_373t` 加规则。
4. 本文件 B002 状态改为已收口，并删 README / ROADMAP 里「影子绑定待修」的措辞（与关单同时）。

命令：`cargo test -p hm-golden --test card_support cast_history`

### B001 已定、两套方案共用的改动

金标 `cast_history` 只改这两行（`M|2|0|@100 CARD_TARGET=90` **不改**）：

- `M|1|90|@100 CARD_TARGET=0|?|?` → `M|1|90|@100 CARD_TARGET=0|CS2_061|`
- `M|1|90|@100 CARD_TARGET=91;@100 CARD_TARGET=90|?|?` → `M|1|90|@100 CARD_TARGET=91;@100 CARD_TARGET=90|CS2_061|`

`H|1|90|@90 p=2;@100 267=90`、`LOCATION|2|90`、反制行都不动。

`note_play_target` 的 **keep_fill** 口径（两套都要用，只是作用范围不同）：

```
已有正目标（target_entity_id > 0）：忽略后来的 CARD_TARGET 改写和清零，不置 Unknown。
尚无正目标（缺省或 0）：允许第一次正 CARD_TARGET 补上（现有金标 M|2|0 那行）。
同值重复：直接 return（HEAD 已如此）。
```

HEAD 现在是「已有正目标再变 → Unknown」。注释在 `power.rs` 约 3969–3970 行与 `events.rs` 约 419 行（「矛盾的目标不推断归属」）要随选定方案改。

`constructed.rs` 的 `spellbender_needs_a_spell_on_a_minion` 用的是「PLAY Target 与 CARD_TARGET 同值」，不是改写，期望不变。

### B001 方案甲：改全局 `note_play_target`（2026-11-09 已选）

文件：`crates/hm-core/src/log/power.rs` `note_play_target`。`play_target_conflicted` 不再置 true；可留字段以免大范围改结构，也可删——以能否过 `cargo test -p hm-core` 为准，不另开需求。

后果（不另改消费侧）：莉亚德琳 / 鹦鹉、海洋号子 `character_casts`（`VAC_332`）、扰咒术奥秘排除，封口后都看到原目标。`play_target_entity` 在冲突时 HEAD 本来就不改写，恶念变异体 `CATA_697` 这条不受影响。

### B001 方案乙：只给莉亚德琳 / 鹦鹉（对照，不要按此改）

`note_play_target` 冲突仍标 Unknown。另存一份冻结的首次正目标：

1. `PlayFrame` 增加首次正目标（实体 id + 当时的 `PlayTarget`），只在 keep_fill 补全时写，之后不改。
2. 经 `ZoneBlockCtx` 进 `PlayTimeline` 的 `RecordedCast`（现结构只有共享的 `PlayTargetObservation`）。
3. `pools.rs` `timeline_cards` 在 `filter.cast_target` 有值时读这份冻结目标，不读封口后的 Unknown。`records()` / `character_casts` / `require_minion_target` 仍读原来的 observation。

这比方案甲多改 `events.rs`、`model.rs`、`constructed.rs` 记账。日志已证明改写走全局函数，乙没有新的独立理由。

### B001 日志已齐

扰咒术样本见上文「扰咒术真实样本」。不再缺「CARD_TARGET 打在哪个实体」。

### 开工命令（方案甲）

```
cargo test -p hm-golden --test card_support cast_history
cargo test -p hm-core spellbender_needs_a_spell_on_a_minion
cargo test -p hm-core play_target
```

不要跑最终 G1、不要推送。B001 与 W4 hm-browser 无文件重叠，可并行；不要在未关的 W4 hm-core 窗里改 `power.rs` 同一段（若该窗仍开）。
