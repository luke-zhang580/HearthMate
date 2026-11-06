# 标准 / 狂野全卡支持：待确认的日志与规则

范围按用户 2026-11-03 的要求：对战模式全部标准与狂野卡牌，包括关联衍生物、特殊结算及 UI 标记。开发状态与批次结果统一记在 [ROADMAP §3.14](ROADMAP.md)；本文件只记录不能靠猜测确定的事项及其证据，不替代覆盖验收。每题固定五栏：问题 / 已证实事实 / 当前口径 / 未决及所需证据 / 关联 B 编号；状态词只用 **已验收 / 部分验收 / 待核实 / 待用户裁定 / 已裁定**，定义见 [docs/README.md](README.md)。批次流水和 2026-11-06 重写前的原文见 [archive/2026-11-全卡支持执行记录.md](archive/2026-11-全卡支持执行记录.md)；文中 `target/card-support-2026110x/` 下的素材在维护者本机，各批主收据的摘要见[证据索引](archive/2026-11-全卡支持证据索引.md)。

| 编号 | 主题 | 状态 | 仍待确认 |
| --- | --- | --- | --- |
| Q1 | 回溯的恢复与重新结算 | 部分验收 | 只有孤立 `RESET_GAME` / `USED_REWIND`、没有完整重置块的路径；真实拼装界面中的回溯 |
| Q2 | 护甲吸收的伤害 | 部分验收 | 不提供伤害元数据的旧客户端路径 |
| Q3 | 拼装的精确组合限制 | 部分验收 | Rajh 完整精选池、组件配对排除；炉石运行中的内存读取验收 |
| Q4 | 普通生成池的起始牌库条件 | 待核实 | 克苏恩 / 迦拉克隆 / 星际 / 灌注等“起始牌库包含”的成员闭包；未知起始牌库时的候选标示 |
| Q5 | 法术的实际支付与效果统计 | 部分验收 | 被反制时“在法术上消耗法力”类效果是否计数；生命 / 护甲替代支付与“消耗所有法力” |
| Q6 | 奥秘触发历史 | 部分验收 | 目标三卡、偷取 / 摧毁、同实体额外触发、触发中变形的实机正样本 |
| Q7 | 持有期、学派条件与展示入口 | 待核实 | Held3 自身 TRIGGER 正样本；持有学派进度的权威状态；SW_113 窗口口径；可见的展示入口 |
| Q8 | 候选池遗漏（R15） | 部分验收 | BOT_254 / JAIL_986 / JAIL_458t4 / TOY_700t；相对费用与历史来源池另批审阅 |
| Q9 | 运行时费用池（R16） | 部分验收 | DEEP_003 |
| Q10 | 过去系列候选池（R17） | 部分验收 | Firestone 服务端奥秘归一；泛用旧核心武器；未来构建的系列范围 |
| Q11 | 变体候选与固定职业奥秘（R18） | 已验收 | — |
| Q12 | 施放历史与目标（R19） | 部分验收 | 重定向后的目标（[B001](../bug.md#b001-法术重定向后的历史目标归属)）、暗脉女士影子绑定（[B002](../bug.md#b002-暗脉女士影子的法术绑定)）、VAC_407 的敌方非角色目标 |
| Q13 | 非起始套牌来源与罗曼斯次数（R20） | 待核实 | 偷牌 / 变形的来源资格；R20 实现尚未验收（罗曼斯“每局一次”已按 U-8 裁定） |
| Q14 | “另一张 / 其他”是否排除自身的同名复制 | 待用户裁定 | 用户要求补充详细说明，D 重写中；`VAC_518` / `YOG_510` / `RLK_217` |
| Q15 | 中央回归文件的大小上限 | 已裁定 | 待实施：上调到 128 KiB，按 LF 归一后计字节 |
| Q16 | 现有界面无法如实表达的 6 张高亮卡 | 待用户裁定 | 用户要求补充详细说明，D 重写中；`TIME_449` / `JAM_036` / `REV_946` / `TIME_032` / `OG_044` / `TOY_809` |
| Q17 | HDT 计数器缺口与界面体积 | 已裁定 | 待实施：先做手写序列化腾出体积，再分 5 批补齐 31 个计数器 |
| Q18 | 英雄护甲“未观测”是否等于 0 | 已裁定 | 待实施：新开局看到英雄完整定义即按 0，临时法力、已用法力、过载锁定同一口径 |
| Q19 | 种族计数的口径 | 已裁定 | 待实施：按 HDT 最大匹配，含登山地图 `TLC_464` 的候选池 |
| Q20 | 深渊诅咒徽章归哪一方 | 已裁定 | 待实施：按 HDT 口径 |
| Q21 | 无稀有度、带传说边框的衍生牌算不算“传说牌” | 已裁定 | 待实施：算传说牌 |
| Q22 | 普德的“食人魔帮众”是否包括石拳食人魔 | 已裁定 | 待实施：包括石拳食人魔 |

## Q1 回溯的恢复与重新结算

**状态**：部分验收

**问题**：带“回溯”的牌打出后，游戏会撤销这次动作并在块外自动重新结算。记牌状态必须撤销被取消分支的派生状态，再按恢复快照与新分支重建。

**已证实事实**：

- 本机真实输入：`C:\Program Files (x86)\Hearthstone\Logs\Hearthstone_2026_11_02_20_53_00\Power.log`。只计 `GameState.DebugPrintPower()`，同文件的 `PowerTaskList` 重复输出不作为第二次结算。
- 第一处“传送门卫士”（`TIME_003`，实体 49）的事实：第 106495 行首次从手牌 PLAY；第 106770–109642 行是 `GAME_RESET` 块，内含 `RESET_GAME` 和全量实体快照，第 107497 行起把实体 49 恢复至 HAND；第 109720 行在重置块外自动重新 PLAY，第 109759 行定义 `USED_REWIND=1`。第 113415 行还有实体 57 的第二次回溯。首次出牌时对手实体未公开 cardId，不能仅为已知带回溯关键词的牌保留撤销状态。
- 因此，“仅在 GAME_RESET 块内抑制计数”和“整回合抑制计数”都不完整：前者漏掉块外重新结算，后者误吞后续正常动作。

**当前口径**：顶层 PLAY 建立一份有界的状态检查点，遇到匹配的 GAME_RESET 时恢复，随后照常处理块外的重新结算；同回合后续的回手、洗入、阵亡和出牌正常记账。三份本机日志里的 12 次真实回溯（随从、法术、英雄技能），各取动作前、恢复完成、自动重放完成三个快照，共 36 份逐字段核对通过。

**未决及所需证据**：只出现孤立 `RESET_GAME` 或 `USED_REWIND`、没有完整重置块的客户端路径。发现这种输入时保留为未验收，不猜测超时或下一次 PLAY 为结束边界。真实拼装界面中的回溯也还没有正样本。

**关联 B 编号**：—

## Q2 护甲吸收的伤害

**状态**：部分验收

**问题**：`TTN_462`（被禁锢的恐魔）及 `VAC_945` 的相关统计需要“受到的伤害”。旧实现只观测英雄生命 DAMAGE 增量；普通 ARMOR 减少也可能是移除 / 支付护甲，不能一律当作受到伤害。

**已证实事实**：Q1 同一份日志中，第 25748–25750 行 `META_DATA Meta=DAMAGE Data=3`、`Info[0]` 指向英雄实体 68，然后 ARMOR 从 8 降至 5；第 25794–25796 行为 4 点伤害、护甲从 5 降至 1；第 28386–28388 行为最后 1 点护甲吸收。

**当前口径**：按 `META_DATA DAMAGE` 的伤害包累计（含护甲吸收），随后的生命 DAMAGE 不重复记账；支付或移除护甲不计伤害。伤害元数据与生命标签去重、穿透护甲、自伤、护甲支付和跨读取批次的回归通过。游戏直接给出的 COST、任务进度等权威值仍优先使用。

**未决及所需证据**：旧客户端确实不提供伤害元数据时退回生命正增量，这条路径还需额外样本；不猜测未知数字标签的含义。真实整局与桌面验收完成前，不宣称覆盖完整。

**关联 B 编号**：—

## Q3 拼装的精确组合限制

**状态**：部分验收

**问题**：组件表只给出普通费用范围和已知特例。Rajh 的独立精选池、部分组件互斥组合仍缺准确事实，组件范围不能当成每个组合都可实际出现。

**已证实事实**：

- [CardDefs 256589](https://github.com/HearthSim/hsdata/blob/31b034c26f24b8a66ece845ffd03c1ca397b9a02/CardDefs.xml)：`CRAFTABLE_OUTPUT_POWER=1` 身份 321 → 314，移除 `CORE_RLK_121`、`RLK_121`、`CORE_SW_047`、`SW_047`、`MEND_801`、`TIME_720`、`TLC_220`；`BE_207` 的效果半从手牌随从 +1/+1 改为 +1 攻击。`JAIL_380` 新增未知 enum 4546、`TIME_720` 移除未知 enum 4548/4930，未给它们编造配对语义。源 XML SHA-256 为 `420224a8c02eeea4ce7d3f1b39f50d5754b2b869118d4d215ef7c5ca1526594c`。应按具体文件和同 build 事实核查，不能把仓库 HEAD 的日期当作每张表的更新时间。
- 官方说明：[HearthstoneTeam 的拼装说明](https://www.reddit.com/r/hearthstone/comments/1wf8f4k/assemble_a_new_keyword_in_reign_of_the_black/)与 [ClayByte 对 Rajh 的具体说明及回复](https://www.reddit.com/r/hearthstone/comments/1woe021/comment/pbmei9o/)：Rajh 不受普通的两费窗口限制，标准 / 狂野使用同一池；明确示范 Iridescent Flitterwing 与 Eredar Deceptor 的组合，文字中的扰魔作用于英雄；可附带圣盾、没有复生组件。官方 Rahul [明确说明 Rajh 使用跨职业（含中立）、适合作为被动英雄技能的精选池](https://www.reddit.com/r/hearthstone/comments/1whw4cv/comment/pc24u9r/)；ClayByte [明确排除 Grazing Stegodon](https://www.reddit.com/r/hearthstone/comments/1woe021/comment/pbno62n/)。这些披露能证实存在精选规则，不能替代 build 256589 的完整成员快照。
- 其他记牌器的公开源码（2026-11-04，固定提交）：

| 项目 / 版本 | 具体实现与结论 |
| --- | --- |
| Firestone 数据仓库 `c24d956a34bb8d5d228e275fe889ae585caa0a68`（2026-11-03，仅战棋种族规则更新到 build 256589） | [`assemble-halves.json`](https://github.com/Zero-to-Heroes/hs-reference-data/blob/c24d956a34bb8d5d228e275fe889ae585caa0a68/src/assemble-halves.json) 是 321 个组件的两半文案和机制，身份集合与本项目旧 build 255026 的组件表完全一致；**组件文件最后修改于 2026-10-05，commit `bac2d96cedcdf55e71078f9bbe978b577ffcc110`，两次读取的 blob 均为 `cadddfd31520d73983ef78ac7a5fed8007e70d0f`，未跟上 256589**。没有来源池或配对排除字段。双语文案规范化比对只有 10 张后半带内部 `~GAMEPLAY ASPROXY` 后缀的差别，不应把这种内部后缀显示给玩家。[Rajh 的静态关联](https://github.com/Zero-to-Heroes/hs-reference-data/blob/c24d956a34bb8d5d228e275fe889ae585caa0a68/src/models/reference-cards/related-cards/black-empire-related-cards.ts) 只有 `BE_004 → BE_004p`，不是精选池。`cards_rules.json` 的 1,349 项全是战棋种族规则，也不能作为构筑拼装限制。 |
| Firestone 主程序公开 `master`：`0a30f066eb77a417637d95cec86444456f607ba1`（2026-02-08，16.12.8） | 此公开版本早于拼装，不能代表本机历史提取的 19.2.0 程序实现，也不能据此断言当前 Firestone 不支持。当前可核查的新事实来自上面的独立数据仓库。 |
| HDT v1.59.8：`2698623dc0e91491671a614ae176f9db68831aa7`（2026-11-03） | [`AssembleStateWatcher`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/HearthWatcher/AssembleStateWatcher.cs#L25) 读取内存提供的目标、实际候选实体、选中与悬浮半边。[`RelatedCardsManager`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/RelatedCardsManager.cs#L130) 只在这些实际候选中选半边，不枚举合法配对。`SECOND_HALF=1` 表示提供第一半，`FIRST_HALF=1` 表示提供第二半；成品的第一半是触发、第二半是效果，关联牌随效果半变。[`AssembledHalves`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/CardExtraInfo/AssembledHalves.cs#L36) 排除 sentinel 1，0 表示保留基础牌自己的半边。Rajh 的专用名字命中只有英雄技能两半的传输，未找到精选池或禁配表。 |
| HSTracker 公开保留的上游 v3.7.1：`782c881c26e0ee7e105bfa130562c2f36950bf80`（2026-10-21） | 当前官方公开仓库仅剩 docs 分支；这里核对的是公开 fork 保存的原上游父提交，不代表最新二进制。[`AssembleStateWatcher`](https://github.com/BubbleCal/HSTracker/blob/782c881c26e0ee7e105bfa130562c2f36950bf80/HSTracker/HearthWatcher/AssembleStateWatcher.swift#L39) 与 [`RelatedCardsManager`](https://github.com/BubbleCal/HSTracker/blob/782c881c26e0ee7e105bfa130562c2f36950bf80/HSTracker/Hearthstone/RelatedCardsSystem/RelatedCardsManager.swift#L76) 同样使用实际候选和半边标签，未找到 Rajh 精选池或禁配表。 |

- HDT 的 [Bootstrap 依赖声明](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Bootstrap/Bootstrap.csproj) 中 HearthMirror 下载地址可变；2026-11-04 所取包 SHA-256 为 `bb851c37659b7ce95d2c01fd186786f997eb3324c3329ac7305877bf9c65d953`，DLL 版本 32.4.2.0、SHA-256 `5daceb8cb7f53d0ef70125a097aa6fb2156722f76b8aaf1c74c393671fd68777`。只解析元数据和 IL，未执行 DLL，不能证明该包就是固定 HDT 提交当时所用版本。静态证据给出的读取路径为：

- `AssembleUIManager.m_instance` → `m_isShowingAssembleUI` / `m_choicesConcealed`；隐藏、遮蔽与读失败应清掉旧选项。
- `m_assembleTarget` / `m_currentAssembleChoice` 是实体；候选来自 `m_cachedChoiceState.m_cards` 中的 `Card.m_entity`，以实体 `m_tags.m_values` 的 tag 53 读取 ID，并保留原顺序及重复身份。
- `m_assembleCardProperties` 是 MonoArray，各项的两半按钮交互状态 2/3 表示悬浮；与普通 Discover 的 `ChoiceCardMgr` 及竞技场三选是不同入口。

- 未知数字标签已查至 [HearthDb `47b0fa0` 的枚举](https://github.com/HearthSim/HearthDb/blob/47b0fa09500b904c1b20f47bf7a40f927395a198/HearthDb/Enums/Enums.cs)、[python-hearthstone `5259ec6` 的枚举](https://github.com/HearthSim/python-hearthstone/blob/5259ec6c498428104132d7020a15bb6b3c9bdada/hearthstone/enums.py) 和 [Firestone 的 256589 枚举](https://github.com/Zero-to-Heroes/hs-reference-data/blob/c24d956a34bb8d5d228e275fe889ae585caa0a68/ref/enums/256589.game-tags.ts)，均未给 4546、4548、4930 命名；HearthDb 枚举生成器的可变源端点本次响应 SHA-256 为 `4939c4f5c4524916eaa6e010ae39865db4ec32dd28708e4da43577bf3a722122`。CardDefs 的 `name="1"` 不能解释为规则名；已知标签共现也不足以推断禁配逻辑。
- 本机 `Assembly-CSharp.dll`（23,115,264 字节，SHA-256 `2408c5eae3d5ab083b8b290a7278147159e79a3c6e72e1d922ef44028ed16afb`）只读解析、未执行：GAME_TAG 常量没有上述名称，方法体中未发现这些编号和 Rajh dbf 132353 的直接 `ldc.i4` 引用。此检查只覆盖这份 DLL 及该种引用，本机精确 build 尚未验证，不能据此断言服务器或其他资源没有池定义；当前 hsdata 的 Rajh / 英雄技能实体也未提供池成员列表。

**当前口径**：组件表已更新至 CardDefs build 256589 的 314 个身份，普通费用范围和已知特例已建模。区分实际选项与成品，按两半还原文案与效果关联，优先展示游戏当次提供的候选；普通组件池不冒充 Rajh 池，不编造完整精选表。已按本机 Assembly-CSharp 元数据接入对局拼装只读内存状态，并打通实体详情 IPC 与对手上下文；集中合成回归覆盖候选筛选后列索引、重复身份、选中 / 悬停、读中变化、关闭 / 重开与迟到帧，但不等于实际 build 256589 游戏进程验收。[HDT 的卡牌详情](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/Card.cs#L112) 把控制方传给效果半的动态池；本项目也按查询阵营和实体读取对应历史，对手实体不借用我方手牌、墓地或已施放历史。

**未决及所需证据**：Rajh 在 build 256589 的完整精选成员与组件配对排除条件（“别的项目未找到禁表”不能推出“所有组合都合法”）；炉石运行中的拼装内存读取验收，包括字段晚加载和实战关闭 / 重选时序的正样本；英雄关键词与被动英雄技能的 UI 验证。HDT / HSTracker 的内存选择状态接入与本项目日志选择路径的差异，须在实现和验收中单独说明。

**关联 B 编号**：—

## Q4 普通生成池的起始牌库条件

**状态**：待核实

**问题**：部分牌只有起始牌库包含对应组卡时，才会被随机生成、发现或变形得到。需要各组“起始牌库包含”的精确成员闭包，以及未知起始牌库时的候选标示。

**已证实事实**：

- 当前 CardDefs 256589 有 78 条可收藏身份带 `DONT_PICK_FROM_SUBSETS=1`，其中包括泰坦、任务、Fabled 与其他特殊牌，这不是可直接整体应用的永久禁表。[31.0 官方补丁](https://hearthstone.blizzard.com/en-us/news/24149389/31-0-patch-notes) 明确克苏恩 / 迦拉克隆相关牌的生成、发现和变形资格取决于起始牌库是否包含对应组卡；`DRG_099` 等不能因这个标签一律删除。
- 已独立确认：[泰坦 FAQ](https://hearthstone.blizzard.com/en-gb/expansions-adventures/titans) 与 [26.0.4 系统更新](https://hearthstone.blizzard.com/en-gb/news/23935323/26-0-4-patch-notes) 禁止普通随机生成泰坦 / 三符文死骑牌；[官方开发者问答](https://us.forums.blizzard.com/en/hearthstone/t/dev-talk%E2%80%94totally-titans-all-about-the-new-keyword/109540) 还确认 `ETC_079`；[ClayByte 原始回复](https://www.reddit.com/r/hearthstone/comments/1nzs1hs/comment/ni4r7wp/) 确认 Fabled 与附带卡。这些限制不等同于禁止复制已有手牌 / 牌库 / 打出历史，具名精选池也要按自身规则处理。
- 灌注：ClayByte [确认起始牌库至少包含一张灌注牌才会随机生成相关牌](https://www.reddit.com/r/hearthstone/comments/1reubn0/comment/o7kckv7/)，并在追问点名 Petal Picker / Resplendent Dreamweaver / Malorne 后[确认它们都属于灌注包](https://www.reddit.com/r/hearthstone/comments/1reubn0/comment/o7nyg8p/)。因此不能只判断卡面是否执行灌注。
- [HDT 的 `FilterGenerationPool`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Utility/Extensions/CardListExtensions.cs) 除明确不生成的身份表外，按 deck 中的 IMBUE、Galakrond 数字标签 3623、HERALD、EXCAVATE、ZERG、TERRAN、PROTOSS 决定相关候选，并排除三符文、Fabled、巨型、泰坦、任务和备牌主人；[`DiscoverPoolCard`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/DiscoverPoolCard.cs) 在每次查询时应用该过滤，具名泰坦 / 巨型池单独跳过。HDT 的调用使用 `PlayerCardList` / `OpponentCardList`，[Player.cs](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/Player.cs#L373) 的当前牌表受显示设置、剩余数量、生成手牌和预测影响，不是不可变的起始牌库。这里只确认静态调用关系，不据此宣称已复现其他记牌器的运行时错误。
- 标签核对：实际 `IMBUE=3626` 标签在可收藏牌上为 0 个，`ReferencedTag` 为 19 个；实际 `CARES_ABOUT_IMBUE_CARDS=3692` 为 20 个，额外包含 `EDR_940`；HDT 的 `HasTag` 读取实际 tag，不能混同 ReferencedTag。HERALD 实际标签 14 个、引用标签 7 个，未知 4538 恰为 21 个并集；旧克苏恩的 RITUALIST_MINION 28 个，而未知 3633 为 31 个；Galakrond 3623 有 22 个，却未包含带禁选标签的 `DRG_099`。ZERG / TERRAN / PROTOSS 实际标签分别 17 / 14 / 17 个。单个 tag 不能未经核对就当作完整成员闭包。

**当前口径**：泰坦、三符文、Fabled、古神等已确认的普通生成限制已实现（见 Q8）；起始牌库条件没有实现，不把 XML 标志或其他记牌器的硬编码当成已证明的游戏规则。

**未决及所需证据**：克苏恩、迦拉克隆、星际各组与灌注包“起始牌库包含”的精确成员闭包；未知起始牌库时如何标示候选范围；临时获得能否解锁；`TOY_378` 等独立限制的一手说明。优先从官方说明与日志核实，具体名单无法确认时再请用户裁定。

**关联 B 编号**：—

## Q5 法术的实际支付与效果统计

**状态**：部分验收

**问题**：法术的实际耗费可能不是法力（尸体、生命、护甲），也可能被反制。资源扣除的事实与某张卡的效果累计必须分别证明。

**已证实事实**（六份本机日志，2026-10-31 至 11-02）：

- `TLC_436` 用尸体支付，整个 PLAY 没有法力累计标签 418 的增量；2026-10-31 23:02:57 会话第 122553–122619 行中，支付时费用是 1，结算后在 `WORK_004e` 的 TRIGGER 内恢复为 5。因此 `BLOCK_END` 取最新 COST 既可能拿到结算后的数值，也可能把尸体当成法力。法力燃烧的独立 TRIGGER 与 DECK_ACTION 中也有 418 增量，不能简单归给上一次出牌或任意祖先 PLAY。
- 正常费用恢复的素材：`2026_10_31_23_02_57` 第 24908–25117 行，`EX1_183` 起始 COST 1、418 增量 1，块内失去减费后 COST 恢复为 8；`2026_11_01_00_45_46` 第 28123–28386 行，`REV_939` 起始 COST 0、无 418 增量，块尾恢复为 2；同文件第 33925–34144 行，`WORK_004` 付款 2，块尾 COST 恢复为 4。三例都无 COUNTER。解析器只在 HAND 区转发 COST，这些 PLAY 区恢复值不会覆盖 tracker 的手牌费用。
- 对手 SHOW_ENTITY 同块给出费用和 HAND→PLAY：`2026_10_31_23_02_57` 第 139781–139785 行，实体 368 先创建未知 HAND、无 COST；140217 根 PLAY；140220 的 418 从 72 增至 73；140224–140231 SHOW_ENTITY 揭示 `UNG_028t`、`TAG_LAST_KNOWN_COST_IN_HAND=1`、`COST=1`、`ZONE=PLAY`。原实现抑制定义块内 COST，收尾又已不在 HAND，最终回退印刷费 5。
- 真实反制：`2026_11_01_15_36_15` 第 194333–194396 行，`CORE_EX1_246` 妖术打出，`CORE_EX1_287` 法术反制触发后给妖术的是 `CANT_PLAY=1`，随后去 SETASIDE。
- 上游：[HDT 的随从法力计数](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/CounterSystem/Counters/ManaSpentOnMinionsThisGameCounter.cs#L42) 只认当前最内层 PLAY 的对应类型 / 支付方，证明普通支付的归因方式，不能证明所有额外支付的嵌套行为；[Firestone 公开版本](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/libs/game-state/src/lib/models/deck-state.ts#L182) 接收插件的 cost，并由调用方排除被反制的法术；[插件固定源码](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplays/Events/Parsers/CardPlayedFromHandParser%20.cs) 在 HAND→PLAY 时提前捕获实体 COST，延迟回调沿用已捕获对象；SHOW_ENTITY 收尾的另一路附加属性不含 Cost。它没有读取 418 资源增量，不能作为“COST 等于实际法力”的证明。

**当前口径**：冻结 SHOW 定义块内的实际费用（包含明确零费），与独立 ZONE 变更共用所属 PLAY 的延迟结算；再次移区或匹配 PLAY 尾才发布，后到的反制先被消费。识别 CANT_PLAY / 231，内部沿用 COUNTER 事件名并兼容原 COUNTER / 340 输入，不把这两个原始标签称为同一枚举；被反制的法术不计次数、学派与耗蓝。集中矩阵以 90 个组合覆盖双方、0 / 1 / 2 费、SHOW 的 COST / ZONE 顺序、两种反制标签及三种嵌套 PLAY。四份真实日志共 2,348,655 行逐事件核对通过：时空扭曲只增加 1，上述正常费用恢复三例保持 1 / 0 / 2，妖术在 194378 收到反制标志、194389 消费入场，法术次数、学派与耗蓝均不增；核对收据为 `target/card-support-20261103/settlement-trace-receipt.json`（核对程序固定 player 1 视角、只为指定法术注入必要卡库资料，不算完整 UI 或目标累计卡的实战验收）。旧竞技场输入的 MEND_504 / MEND_500 明确为 0 费，消除了原来回退印刷 2 / 4 的多计；该例只有 `counters.oppSpellMana` 由 19 校正为 13，其余 VM 字段完全相等。

**未决及所需证据**：被反制时具体卡牌的“在法术上消耗法力”效果计数是否增加；生命 / 护甲动态替代及“消耗所有法力”的 418 更新层级和效果统计口径。六份日志尚无这些目标卡效果计数、生命 / 护甲替代或消耗全部法力的正样本；不能仅因“扣了资源”就删除现有反制门槛，也不能用合成日志宣称真实游戏行为已确认。

**关联 B 编号**：—

## Q6 奥秘触发历史

**状态**：部分验收

**问题**：九号机器人、赛格、群星之弓需要本局实际触发过的奥秘次数与身份，不能从离开 SECRET 区、施放历史或墓地推断。

**已证实事实**：

- 三份本机真实日志中 10 次 `GameState` 的 `TRIGGER / TriggerKeyword=SECRET`，全部先结束触发块，再离开 SECRET 区；旧逻辑在离区时查自身 TRIGGER 栈，因此漏认。固定 [HDT PowerHandler](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/LogReader/Handlers/PowerHandler.cs#L1204) 和 [Firestone 底层解析器](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplays/Events/Parsers/SecretTriggeredParser.cs) 都以明确的触发关键字登记；[HDT Product9](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/Cards/Hunter/Product9.cs) 的展示列表按身份去重。
- 独立真实预期：`Hearthstone_2026_11_01_15_36_15/Power.log` 第 166505 / 180605 / 194374 行分别是 controller 2 的 `CORE_EX1_289` / 同名第二实体 / `CORE_EX1_287`；该局总触发 3，已知身份 2 种。另两份 `2026_11_01_00_45_46` 与 `2026_11_02_20_53_00` 分别 2 / 3 次，不能用文件最后一局状态代替全文件各局历史。六份日志共 20 次触发均已有缓存公开身份，14 次 BLOCK_START 引用自身的 cardId 为空。

**当前口径**：只消费 GameState 一路，避免与 PowerTaskList 镜像重复；以实际 `TRIGGER + SECRET` 事件冻结触发时的控制方与已公开身份，不保留可被变形污染的实体引用，按块去重并支持重连与回溯。重复触发累加次数，身份列表去重，未知身份仍计次数并显示未知；九号机器人列表包含实际触发过的跨职业奥秘；赛格与群星之弓共用触发次数徽章，实际费用以实体 COST 为准、不再次扣减已生效的减费。上述 10 个独立预期逐事件核对通过；卡牌详情已按查询阵营和实体读取（Q3）。

**未决及所需证据**：本地日志没有目标三卡、偷取 / 摧毁互动、同实体额外触发、触发中变形或未知身份的正样本，这些边界目前只有集中合成回归，回溯沿用本项目精确动作检查点，不声称其他记牌器已经证明该路径；源资料与回归通过均不能替代实际互动的验收。对手一侧的九号机器人动态列表也需要实机核对。

**关联 B 编号**：—

## Q7 持有期、学派条件与展示入口

**状态**：待核实

**问题**：四种 Held3 为 TSC_087 / VAC_304（上限三张）、TSC_658 / DEEP_004（无上限）；八张可收藏持有学派条件牌为 BE_012 / BE_171 / BE_303 / TID_002 / TID_085 / TID_706 / TID_717 / TIME_213，另有非收藏别名 CORE_Mon_0002；还有 SW_113 近三己方回合的火焰条件。它们需要真实触发时机、持有进度的权威状态和可见的展示入口。

**已证实事实**（素材在 `target/card-support-20261103/`）：

- 需求卡文见 `held-school-cards-256589.json`；六份本机 Power.log 共 406,219,458 字节的路径、SHA 和扫描范围见 `held-all-local-scan-manifest.json`，命中位置见 `held-all-local-evidence.json`。
- TSC_087 唯一命中是感知宝珠翻出的弃牌，不能充作持有触发样本；BE_303 与 TIME_213 命中均为 SETASIDE 选择候选，不是手牌中完成学派条件；BE_012 在对手出牌 SHOW 中有 POWERED_UP=1、USE_ALTERNATE_CARD_TEXT=1、TAG_SCRIPT_DATA_NUM_1=0，这不能证明脚本值表示学派进度，也不能证明两个状态标签适用于所有条件牌；尚未找到四种 Held3 的自身 TRIGGER 正样本（“本机未找到”不等于游戏不会发出此事件）。
- 固定源码（HDT `2698623dc0e91491671a614ae176f9db68831aa7` 的 2,583 个 C# / XAML 文件、Firestone `0a30f066eb77a417637d95cec86444456f607ba1` 的 2,693 个 TS / HTML 文件、HSTracker 公共快照 `782c881c26e0ee7e105bfa130562c2f36950bf80` 的 1,999 个 Swift 文件）：HDT 的希瓦娜 / 潮汐之池学徒在自身 TRIGGER 时按实体 ID 回查父法术，分支可达；HSTracker 也有自身触发、直接父法术及三张上限的处理。这些旁证不能替代缺失的本机正样本，也不自动定义反制或持有期边界。Firestone 只为四张 TID 牌和 TIME_213 提供学派候选高亮，选择器含“生成该学派法术”等启发式，不能转用为实际持有进度。HDT / HSTracker 的 BE_012 只返回克苏恩技能关联，源码注释仍写两张暗影，不能覆盖 build 256589 的一张卡文。原始标签存储和整局学派集合均不证明逐手牌完成状态。固定源码 `hdt-ArchmageAntonidasCode.cs` 是旧 CORE 安东尼达斯的火球关联，不能当作 SW_113 实现依据。逐卡结论、固定链接及代码行号见 `target/card-support-20261103/q7-held-school-source-audit.md`，各快照另有逐文件 SHA-256 清单；Firestone 外部原生转换插件仍是未核查边界。

**当前口径**：Held3 在延迟 PLAY 消费时读取当前手牌；HDT 在自身 TRIGGER 时读取父法术，提示真实触发时机需要核对，但不能直接据此改成“块开始时在手即计入”。缺少正样本的规则保持未知，没有据此改生产计数。展示链：我方 `OwnHandCardVM.keywords` 能携带并解码 UiText，但 `SHOW_MY_HAND_SECTION=false`，正式产品不显示这个分区，单加该字段不能算完成可见功能；对手手牌只有机制 / 附魔来源，卡牌详情没有任意状态文案字段，内存普通悬停只提供 cardId、不能区分同名手牌实例。现有 SCRIPT_DATA_NUM_1/2 字典会删除非正值，不能区分“权威零”与“没有证据”；TRIGGER_VISUAL / POWERED_UP 没有通用事件及展示接线。

**未决及所需证据**：Held3 自身 TRIGGER 的本机正样本，覆盖施法前已持有、施法中抽入 / 离手、嵌套触发和被反制法术；持有学派进度的权威状态；SW_113 的窗口口径（当前己方回合是否计入、对手回合、多次同回合、未施法回合、回溯与新局重置）；在真实可见入口按可靠实体身份展示的方案，不开启旧分区来掩盖缺口，不从未知手牌或同名记录猜状态。取得足够证据后的待测场景：

- 施法前已经持有、施法中抽入、施法中离手、嵌套触发及被反制法术，须以目标卡实际触发证据决定是否计入。
- 同名两实例的独立持有期、上限三张与无上限、回手 / 变形 / 重连 / 回溯后的历史恢复。
- 同学派重复与两种不同学派、未知学派、权威零 / 缺失 / 晚到状态、对手未知身份边界。
- SW_113 当前己方回合是否进入窗口、对手回合、多次同回合火焰、未施法回合、回溯及新局重置，均先核实规则再断言。
- 正式可见入口中的双语更新 / 清除，同名实例不得串用；不以隐藏手牌组件的单元断言代替展示验收。

**关联 B 编号**：—

## Q8 候选池遗漏（R15）

**状态**：部分验收

**问题**：固定 HDT 源码里有大量生成 / 发现池来源没有在本项目登记，部分上游实现只是近似。

**已证实事实**（素材在 `target/card-support-20261103/`）：

- HDT 源码库存覆盖 1,089 个文件中的 1,252 个 GetCardId 类，限定 7,156 个构筑收藏身份及静态 token 闭包，并扣除现有 genPool / poolRules / oracles / deckAffect 登记；登记缺口只是审阅入口，不等于同数量的功能缺陷。
- 审阅与决策资料：`simple-pool-reviewed.json`（122 项、49 个基类，含逐卡 build 256589 卡文、实际类体、基类过滤谓词、固定提交链接 / 行号 / SHA）、`custom-pool-reviewed.json`（51 项）、`simple-pool-implementation-decisions.json`、`simple-pool-semantic-samples.json`（52 个形状分组、36 张样例卡附 HSJSON / CardDefs 属性及源摘要）、`pool-official-corrections.json`。
- 按当前卡文纠正上游：BOT_087 / ICC_811 仅取对手职业；CAP_405t6 在同 build HSJSON 与 CardDefs 均为召唤三只 2 费随从；END_036 / TIME_035 按当前卡文及 CardDefs 的 REWIND 身份允许中立候选；TOY_830 的无依据巨型排除已移除。
- 官方依据：[28.0.2 补丁原帖](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446/1)明确净化龙巢不再发现 Rheastrasza，许愿井可以生成巨型随从，而 Glaciate / Azerite Ox 不得直接召唤巨型；[37.0 官方补丁](https://hearthstone.blizzard.com/en-gb/news/24301454/37-0-patch-notes)给出 Beast Speaker Taka 的单卡巨型禁配依据；AT_018 / WON_063、AV_107、TTN_429t3 分别按 28.2、28.0.2、27.0.2 官方补丁补全普通召唤的巨型禁配；[ClayByte 的官方答疑](https://www.reddit.com/r/hearthstone/comments/1whw4cv/comment/pa8rflm/)确认新版古神沿用泰坦的生成限制，build 256589 的 BE_009 / BE_013 / BE_017 / BE_784 各有 OLD_GOD=1（4754）却没有 TITAN 标签。
- 发现职业回退：固定 HDT `DiscoverPoolCard.cs` 的 FallbackClass / GetBasePool 在当前职业合法基础池为空时，尝试来源卡的唯一非中立职业。

**当前口径**：共补 172 个来源（117 个简单池 / 分支 / 回溯池、51 个自定义 / 符文池、4 个官方召唤禁配来源），当时手工登记 341 条（现为 444 条，以 `crates/hm-core/src/rules/mod.rs` 的断言为准）；机制补充含 16 个 PALADIN_AURA、4 个 OLD_GOD；32 个分支标签双语，条件标签只说明适用条件、不代表已满足。WW_824t 单独排除 WW_824 及其复刻身份，WW_415 保留巨型获得池；明确泰坦来源 WW_001t24 绕过普通禁泰坦条件，但不放开普通池或三符文牌；TLC_830 任务奖励及 DRG_270 升级法术保留固定关联数据。职业回退只在空池时借唯一来源职业（例如法师持有 CFM_313 时获得萨满过载候选），多职业 / 中立来源、明确指定职业、对手职业、随机生成和未知当前职业都不借此改池。本批验收的原生候选 SHA-256 为 `27de6f69ef55168204382222e2b91baff83a8c689d41ed1162b42ac78f7168c0`，主收据为 `target/card-support-20261103/candidate-pools-final-validation.json`。

**未决及所需证据**：BOT_254（实际法术伤害）、JAIL_986（当前可用牌）、JAIL_458t4（职业范围证据冲突）、TOY_700t（当前可负担费用与固定德鲁伊范围）；更广泛的相对费用与历史来源动态池另批审阅。职业回退的判空阶段与 HDT 不同（HDT 先判空再做通用生成过滤，本项目在收藏池通用过滤之后判空），尚未证明逐步等价。

**关联 B 编号**：—

## Q9 运行时费用池（R16）

**状态**：部分验收

**问题**：一批候选池依赖运行时状态（剩余法力、攻击力、护甲、尸体、手牌数、相对费用、升级次数等），上游实现有不少近似。

**已证实事实**（素材在 `target/card-support-20261103/`）：

- 固定 HDT 的 RelativeCostPoolCard / StateValuePoolCard 两个公共基类及 67 个实际来源（含继承变体），源摘要全部匹配；资料为 `runtime-pool-source-review.json`、`runtime-pool-independent-review.json`（含 14 个独立边界和固定 HSJSON 卡牌属性）与 `runtime-pool-coverage-ledger.json`。
- [32.2 官方规则](https://hearthstone.blizzard.com/en-us/news/24198086)：原费用不超过 10 时进化最多到 10，原费用大于 10 时保留该费用；退化缺档向更低费用寻找。固定 build 的狂野卡库有 13 费 AV_265、没有 14 费收藏随从，不能把补丁中“15 → 12”的例子硬编码。
- 不可照抄的上游近似：精确状态费用不存在时夹到邻费 / 回退全池；按 cardId 取首张同名手牌；任意随从目标却只取友方；DEEP_999t5 漏排实际自身实体；BT_106 把相邻目标当作全部友方；三次退化弹只取初始减一；JAIL_EVENT_102 不考虑满场而固定添加两份 2 费目标。
- MEND_502 的升级费用来自固定 HDT `LeylineEffectIncreaseCounter` 的数值标签 4288（实际 CONTROLLER 归属，明确跳过零值），4283 只增加触发次数；6 个脚本候选 JAIL_732 / JAIL_200 / MEND_100t / YOG_514 / SW_035 / EDR_445pt3 的原始 CardDefs 均含单个 `@-Cost` 和 `TAG_SCRIPT_DATA_NUM_1`，其中 MEND_100t 另有固定 HDT 类明确该字段表示当前法术费用。见 `runtime-followup-evidence.json`。
- 手牌费用口径见 `runtime-hand-cost-evidence.json`：[群星排列重复施放的 4 → 基础 7 / 当前 4 → 基础 7](https://us.forums.blizzard.com/en/hearthstone/t/the-stars-align-and-starlight-reactor-potential-bug/137294)；塑能师的[洛欧塞布高费用报告](https://us.forums.blizzard.com/en/hearthstone/t/energy-shaper-doesnt-work-properly-with-loatheb-effect/140364)含相互冲突的解释。DMF_108 有[玩家第一手试验](https://www.reddit.com/r/hearthstone/comments/jwjxon/)：2020 年减为 3 费的火球术经愚人套牌变成基础 6 费法术；[2021 年玩家实战策略](https://www.reddit.com/r/CompetitiveHS/comments/mjy81k/the_meta_is_warped_around_paladin_not_mage/)也记录了先减费再变形的费用桶差异。这些是历史证据，不是当前构建真机验收，也不证明高费缺档的通用回退。
- 零状态冲突：Firestone 的凉心农场规则排除零残骸手动使用，HDT 的算术池却包含零费；现有 CardDefs / HSJSON 没有 PlayRequirement 数据（`runtime-state-value-samples.json`）。
- 场上费用与数值解析：原解析器只发布 HAND 的独立 COST 变化，PLAY 没有对应出口，变形 Reveal 还会清除旧费用。原始日志案例清单见 `runtime-cost-event-cases.json`（7 个，覆盖 FULL / CHANGE / 独立标签、手牌折扣转场、缺失 / 零 / 负值及武器）与 `runtime-state-parse-cases.json`（8 类情境、6 个共享数值，含有效→非法→恢复、定义块 / 独立标签及分批时序）。

**当前口径**：67 个来源中 66 个有条件规则，`runtime-pool-validated-coverage.json` 逐项对应中央回归行号；当时手工规则总数 404（现为 444 条，以代码断言为准）。只读取已观测的状态：`HeroVitals` 的默认 armor=0 与 `Counts` 的默认手牌零值都不算已观测，无武器与未观测武器分开，畸形或溢出的数值使观测失效；PLAY / DECK 只采用实际 COST；未来施法、死亡及攻击触发只预览当前来源，并标明“按当前状态预览”。JAIL_313 / BE_009t3、六个未来法术触发来源和 LOOT_539 要求完整实际费用与印刷费用相等才展开；LOOT_539 分为“揭示的法术”与“召唤的随从”两个分支。零残骸保持未知。MEND_502 只在 4288 收到实际正值时交给 `6 + n` 的费用规则，缺失 / 零值不擅自推出 6 费；定义块只延迟本次收到的标签，控制者齐全后发出，后续 SHOW 若没有新标签，不重播旧实体的过期累计值；该状态随动作检查点回滚、新局清空，离场重连等待完整日志标签重建，不从缺失快照补零。本批验收的原生候选 SHA-256 为 `49818b018a5858a4fda6cbd75e5d3d614e5436ebb8bd742734e31967fe85f3c6`，主收据为 `target/card-support-20261103/runtime-pools-final-validation.json`。

**未决及所需证据**：DEEP_003 的来源冲突：固定 Firestone 把它归到 2 费池，与当前 1 点伤害卡文不符；HDT 读取玩家与单卡法强，本项目缺少后者的可靠观测，不能用固定 2 或默认零补齐，保持未知。零残骸能否手动使用需要触发施放证据；减费或变形后的费用桶没有当前构建的实测。英雄护甲“未观测”是否等于 0 见 Q18。

**关联 B 编号**：—

## Q10 过去系列候选池（R17）

**状态**：部分验收

**问题**：“来自过去”的生成需要明确合法系列、版本和去重顺序，上游实现互相矛盾。

**已证实事实**（素材在 `target/card-support-20261103/`）：

- 固定 HDT 的 23 个 `FromThePastPoolCard` 来源、基类和通用生成过滤器，清点见 `past-pools-source-review.json`。HDT 基类只用 WildOnlySets，四个 ICardGenerator 路径却还允许 ClassicOnlySets；固定数据中的 HERO_04ay 是 collectible=true 的英雄皮肤，必须先排除非可生成系列。
- 版本差异：EX1_323 / CORE_EX1_323 是 8 费英雄，VAN_EX1_323 是 9 费随从；EX1_606 与 VAN_EX1_606 分别是 2 / 3 费。过去系列条件要在 CORE 优先去重前生效。TIME_861 随机法术的 GetCardPool 与 ICardGenerator 职业限制不一致。
- 旧核心影子数据（`core-hidden-evidence/README.md`、`evidence-receipt.json`）：Firestone 固定依赖 3.0.167 的合法系列明确排除旧核心影子数据；HDT 的 1810 旧别名经未映射空字符串误混入。654 条旧核心记录中 652 条有现行退环境 / LEGACY 同名对应，诈死的旧英文临时名称另有 LOOT_204；唯一只有当前 CORE 对应的 LEG_RLK_067 是死亡骑士武器，不匹配这 23 个来源。

**当前口径**：独立的 Past 来源，build 256589 的 38 个明确过去系列，先筛系列与卡面条件再去重；当前对局的 Standard / Wild 格式不裁掉过去卡；未知构建返回未知。23 条规则：TIME_861 随机法术和 WW_428 任意元素跨职业；GDB_857 按当前职业 / 中立；VAC_336 排除五张迦拉克隆及英雄皮肤；CATA_EVENT_000 仅指定巨型机制，不撤销其他通用生成限制。过去来源奥秘只按实际奥秘 CLASS 缩小范围，缺 CLASS 时不借当前英雄职业；版本不可确认时隐藏无法可靠计算的候选，保留已观测数量和已知奥秘。旧核心的过期费用、种族、稀有度不作为有效候选卡面。本批验收的原生候选 SHA-256 为 `e77ba2a5f6afec2c7b3e214be17b8cab363b16a19ffd2a506ec0139b559174dc`，主收据为 `target/card-support-20261103/past-pools-final-validation.json`。

**未决及所需证据**：Firestone 服务端卡表及奥秘配置归一不可获取，其 exact-ID 减集不能证明要排除所有标准同名旧版；泛用过去死亡骑士武器；未来构建的系列范围。

**关联 B 编号**：—

## Q11 变体候选与固定职业奥秘（R18）

**状态**：已验收

**问题**：锻造 / 迷你 / 巨型 / 腐蚀 / 升级 / 双生 / 碎裂身份缺少动态规则；固定职业奥秘在 CLASS 缺失时误用施法者职业。

**已证实事实**：证据固定为 HSJSON / CardDefs build 256589、HDT `2698623dc0e91491671a614ae176f9db68831aa7` 及 Firestone `0a30f066eb77a417637d95cec86444456f607ba1`。逐身份卡文、30 个源文件哈希、上游实现范围见 `target/card-support-20261103/variant-pool-source-review/review.json` 与同目录 README；实施记录见 `variant-pools-implementation.json`。Firestone 旧版 `sweetened-snowflurry.ts` 的 SECRET 限制与固定卡文及 HDT 的 FrostSpellPool 冲突，不采用，只把其双身份登记视为身份旁证。

**当前口径**：

- 9 个生成 / 复活变体：`TTN_039t`、`TTN_076t`、`TOY_307t`、`DAL_141ts`、`TTN_855`、`MIS_006t`、`CATA_488t2`、`JAIL_879t`、`TTN_302t`。逐个显式登记，不按静态父子关系自动继承；`TTN_855` 才是锻造版；`MIS_006t` 必须额外排除原型 `MIS_006`。数量、结果减费、身材修改不改变候选身份条件。
- 12 个抽牌身份：奇亚幼龙原卡 / 迷你 / 抽牌选项、活体种子三级、洞察原卡 / 腐蚀版、植树造林升级版及两个窄化选项、补给线抽牌半张。仅法伤的 `TOY_801b` 不登记抽牌；`CATA_820t2` 只列受增益的手牌随从，原卡 `CATA_820` 分开列牌库和手牌随从。
- `DAL_141` / `DAL_141ts` 固定圣骑士奥秘：日志未给奥秘 CLASS 时不套用英雄职业；已知 CLASS 与固定职业取交集。保留既有过去来源奥秘及未知池的行为。
- 已集中验证独立卡库正负事实、双侧墓地、抽牌分支窄化与手牌 / 牌库区分、跨职业及未知英雄奥秘、原生详情 IPC 与真实日志回放。本批只验收上述明确候选和奥秘职业功能，全卡 / 全结算目标继续；主收据为 `target/card-support-20261103/variant-pools-final-validation.json`。

**未决及所需证据**：无。

**关联 B 编号**：—

## Q12 施放历史与目标（R19）

**状态**：部分验收

**问题**：克拉格瓦使用上一己方回合的成功施放历史；暗脉女士本体使用最后成功施放的暗影法术；莉亚德琳和健谈的金刚鹦鹉需要当次施法目标的归属。目标可能晚于 ZONE，应在观察时冻结归属，不能等换控 / 死亡后再查。

**已证实事实**：已核对 HDT `2698623dc0e91491671a614ae176f9db68831aa7`、Firestone `0a30f066eb77a417637d95cec86444456f607ba1` 与固定 HSTracker 源码，追到实际事件写入和反制撤销，未把卡名登记当作完整实现；41 个引用区间 / 35 个文件哈希见 `target/card-support-20261103/cast-history-source-review/review.json`。VAC_407 只写“对一个敌人”，上游未证明敌方地标 / 武器等非角色目标的资格；BT_334 明写友方角色，明确排除非角色。

**当前口径**：四族（含 CORE 共 7 个来源）接入逐次成功施法历史：上一己方回合按实际回合交接；目标在观察时冻结类型和归属；晚到的 CARD_TARGET、COUNTER 及其别名参与本次 PLAY 的结果。PLAY 内的共享观测在 BLOCK_END 才确定，目标正值冲突或清零保留未知；截断、缺块尾或中途快照不会把未完成动作视作确定；重连 / 回溯复制历史时深拷贝最终观测，未完成记录保持未知。已知友方非角色不符合 VAC_407，潜在敌方或未知归属的非角色保留未知，不能跳过它后断言旧角色法术为最后一张。JSON 事件不保存块上下文，实际目标链必须通过原始 Power.log 验证。已确认部分已集中验收：四族共 7 个来源与公共成功施法消费链通过后端及原生 IPC，336 份 VM 金标未修改（主收据 `target/card-support-20261103/history-pools-final-validation.json`）；但验收不等同于重定向、影子绑定和敌方非角色资格已经解决。

**未决及所需证据**：Q12.1 与 Q12.2（用户 2026-11-05 决定择期修复）；VAC_407 敌方非角色目标的资格。

**关联 B 编号**：B001、B002

### Q12.1 被重定向的法术按原目标还是实际目标计入？

例如本来指向友方随从的法术被“扰咒术”转到敌方随从后，莉亚德琳是否仍会返还；健谈的金刚鹦鹉是否应把它认作最近对敌方施放的法术？两套上游的历史记录未找到针对重定向 / 清目标的明确回写规则；所核日志只出现正常同源目标，不能证明这条边界。当前实现将同一次法术 PLAY 内正目标冲突或清零保留为未知，既不选初始目标也不猜最终目标。用户于 2026-11-05 明确要求记入 `bug.md` 择期修复，已登记为 [B001](../bug.md#b001-法术重定向后的历史目标归属)。

### Q12.2 暗脉女士影子保存的法术如何从日志核实？

固定 256589 CardDefs 的 `REV_373t` 是独立 2/1 随从，`REV_373e` 附魔写有“含有法术{0}”，但文案不能证明 script tag 保存的是 dbfId、实体 ID 或其他编码。HDT / Firestone / HSTracker 的专门实现只处理本体预览；已扫描现存 6 份原始 Power.log、406,219,458 字节 / 3,251,931 行，没有本体、影子或附魔命中。详见 `cast-history-source-review/darkvein-token-review.md` 与 `darkvein-local-log-scan.json`。

用户于 2026-11-05 明确要求记入 `bug.md` 择期修复，已登记为 [B002](../bug.md#b002-暗脉女士影子的法术绑定)。后续需取得包含“暗脉女士战吼生成影子，之后又施放暗影法术”的日志或已核实绑定资料，并区分重触发战吼、复制、复活、换控、沉默和附魔移除。仅有 CREATOR 不能证明绑定来自哪次效果；影子当前不套用本体随时间变化的 lastShadow，未标记为完整支持。

## Q13 非起始套牌来源与罗曼斯次数（R20）

**状态**：待核实

**裁定**（Q13.2 罗曼斯“每局一次”，2026-11-06 第二轮细化为 U-8，见 [ROADMAP §4 D16](ROADMAP.md)）：“每局一次”只在效果真正触发时才算用掉；战吼必须是我方从手牌主动打出，被脏鼠拉上场或被召唤、复活、复制召唤上场都不算；适用于所有“每局一次”的卡（含最新扩展的新古神）；确定已用掉才隐藏候选，不加“是否仍可触发”这类说明。偷牌 / 变形的来源资格不在这次裁定内，仍待核实。

**问题**：大法师罗曼斯 `RLK_803`、莱登 `TTN_481`、阿克蒙德 `GDB_128` 需要“不在起始套牌中”的逐实体来源和成功行动历史；罗曼斯每局一次。

**已证实事实**：

- HDT / Firestone 的生产与消费链记录在 `target/card-support-20261103/origin-history-source-review/README.md`、`review.json` 和 `once-per-game-followup.md`。不能以“卡号不在选中牌表里”判断来源：同名生成复制、原实体回手 / 洗回、偷牌、变形和开局生成牌组必须分开，并在每次成功行动时冻结依据。
- HDT 的 Created 与 Stolen 分开；Firestone 通用来源规则包含偷牌及非锻造变形，但阿克蒙德专门规则省略变形。二者的实现差异不足以证明游戏边界。
- build 256589 与[暴雪 35.0.3 补丁说明](https://hearthstone.blizzard.com/en-us/news/24271854/35-0-3-patch-notes)均明确罗曼斯每局一次。4128 在多张没有这项卡文的牌和未打出的手牌上也出现，不能当作“罗曼斯已用”；一次 PLAY 本身也不足以证明战吼已成功生效。
- 已查 6 份原始日志，没有三张本体的正样本。幸运币按既有口径属于“不在起始套牌”的牌（见本文末“本轮已自行确定”）。

**当前口径**：逐实体来源与成功行动历史的实现已接入候选池，尚未验收（ROADMAP §3.14 的 CS-R20）；未证实的偷牌 / 变形资格及罗曼斯使用状态保持未知，不虚构标签，也不用未知来源填成肯定结果。用户 2026-11-05 回复“暂时没有，继续处理已确认部分”，不等待额外日志。

**未决及所需证据**：偷来的起始牌、原起始实体变形后再打出，以及归还原控制方时的来源口径；能证明罗曼斯战吼成功生效的运行时状态；包含上述情况或罗曼斯使用前后、回溯、复制战吼的日志。R20 的修复与验收按用户要求在本轮全部完成（ROADMAP §2）。

**关联 B 编号**：—

## 验收约束

- 全卡清点同时覆盖数据库中的卡牌身份、复刻版本和衍生物；“有卡牌资料”不等于“特殊结算已验证”。
- 新增行为回归集中于一个测试文件，当前自设硬上限 64 KiB（是否上调见 Q15），使用参数化场景和独立预期；不为每张卡复制一个测试函数。原用户要求单文件并限制大小，没有指定 32 KiB；历史验收中的 32 KiB 为当时自设值。补齐 156 项玩家效果时，为保留原断言与可读的生命周期矩阵，将自设文件上限扩为 64 KiB；仍为一个文件、9 组，不外移数据或增加格式跳过。此调整不改变产品 WASM 体积预算。
- 缺日志 / 待裁定项保留为未完成，不以通过通用标签测试宣称全卡验收完成。

## 2026-11-06 批：全卡缺口复核后的新问题（Q14–Q22）

2026-11-06 重新清点了三类对照对象，明细在 `target/card-support-20261106/`：

- HDT `2698623dc0e91491671a614ae176f9db68831aa7` 的 1,252 个关联卡类；
- 约 65 个构筑计数器；
- 构筑范围内的 112 张奥秘。

构筑范围内仍有 193 个关联卡类没有登记。其中 49 个已被随包的暴雪 children / Firestone 关联数据覆盖，5 个是此前记录的有意保留未知，其余约 139 个按批次补齐。下面 9 项无法从卡文和固定源码直接确定，需要用户裁定；每项都写了建议做法。2026-11-06 第二轮已裁定其中 7 项（Q15、Q17–Q22，结论写在各题的“裁定”一行），Q14、Q16 待 D 补充详细说明后再裁定。按用户 2026-11-06 19:42 的指示，在改代码顺序拍板之前，这些都不改代码。

### Q14 “另一张 / 其他”是否排除自身的同名复制？

**状态**：待用户裁定（用户要求补充详细说明，D 重写中）

**问题**：涉及三张抽牌 / 检索卡，目前都还没有抽牌池规则：

| 卡牌 | 英文卡文 | 中文卡文 |
| --- | --- | --- |
| `VAC_518` 始祖龟旅行者 | Deathrattle: Draw another Taunt minion. | 亡语：抽一张其他嘲讽随从牌 |
| `YOG_510` 报警安保机器人 | Deathrattle: Draw another minion. | 亡语：抽一张其他随从牌 |
| `RLK_217` 天灾幻术师 | Deathrattle: Add a 4/4 copy of another Deathrattle minion in your deck … | 亡语：将你牌库中另一个亡语随从的 4/4 复制置入你的手牌 |

**已证实事实**：

- HDT 对这三张都按卡牌 ID 排除自身（`card.Id != GetCardId()`），也就是牌库里第二张同名牌不算候选。
- 但亡语触发时，这张牌本身已经不在牌库里。“另一张 / 其他”可能只是排除这一个实体本身；若是这样，同名复制仍是合法候选。卡文和固定源码都不能证明是哪一种。
- 写作“不同的”的卡不属于此问：`VAC_431` 中文卡文是“抽一张与本牌不同的法术牌”，含义明确，`WW_425`、`NX2_026`、`BE_801` 按同一口径排除自身。

**当前口径**：三张都还没有抽牌池规则，详情里不显示这类抽牌池。

**未决及所需证据**：可选做法：

- 甲：跟随 HDT，排除同名复制；
- 乙：只排除实体本身。由于实体不在牌库，实际不排除任何牌。

**建议**：甲。理由是全卡工作一直以 HDT 为对照基准；如用户掌握实战行为，以实战为准。

**关联 B 编号**：—

### Q15 中央回归文件的大小上限

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：`card_support.rs` 单文件上限上调到 128 KiB，按 LF 归一后计字节，在专用测试里报告。

**问题**：新增行为回归要集中在一个文件里，自设上限已几乎用完，需要决定上限和后续批次的放法。

**已证实事实**：

- 现状：`crates/hm-golden/tests/card_support.rs` 为 65,498 B，自设上限 65,536 B，只剩 38 B。
- 用户 11-03 的原始要求是“新增回归集中在一个精简、有大小限制的文件”，没有给出具体数字。32 → 48 → 64 KiB 都是代理自行调整的。
- 后续批次估计还需要：R21a 约 2–3 KB（60 条规则的独立预期，以及 5 个新过滤键的边界）；R21b、R21c、R22、R23 还需更多。
- 仓库 `.gitattributes` 为 `* text=auto eol=lf`，Windows 检出也是 LF，不存在 CRLF 让文件超限的问题。

**当前口径**：自设上限 65,536 B（64 KiB），一个文件、9 组参数化矩阵。

**未决及所需证据**：可选做法：

- 甲：上调到 128 KiB，作为全卡工作的最终上限，此后不再上调，仍为一个文件；
- 乙：保持 64 KiB，2026-11-06 起的批次另开第二个集中文件，结构和上限相同；
- 丙：保持 64 KiB，把独立预期数据移到 JSON 夹具，由中央文件读取。

**建议**：甲。乙违背“一个文件”的要求；丙等于外移数据，此前的批次一直刻意避免这样做。

**关联 B 编号**：—

### Q16 现有界面无法如实表达的 6 张高亮卡

**状态**：待用户裁定（用户要求补充详细说明，D 重写中）

**问题**：HDT 会在牌库列表里高亮这些卡的相关牌，但本项目现有的三种详情区块（抽牌池、受影响的牌 / 减费 / 加成、发现 / 生成池）都无法如实表达：

| 卡牌 | HDT 高亮的内容 | 不能直接套用的原因 |
| --- | --- | --- |
| `TIME_449` 绵延传承 | 牌库里的随从（效果条件是“牌库里没有随从”） | 高亮的是阻止条件成立的牌，不是被抽或受影响的牌 |
| `JAM_036` 乐坛灾星玛加萨 | 牌库里的随从（抽 5 张任意牌，法术交给对手） | 实际抽的是任意牌，标成“抽牌池：随从”会误导 |
| `REV_946` 蒸汽清洁器 | 牌库里不在起始套牌的牌（摧毁双方） | 对手一侧没有逐张的来源账 |
| `TIME_032` 克洛诺戈尔 | 费用最高的 2 张和最低的 2 张 | 需要按复制张数取前 N 名；HDT 自身代码把高低两组弄反了 |
| `OG_044` 范达尔·鹿盔 | 抉择牌 | 卡效是“两种效果都触发”，不是减费也不是加成 |
| `TOY_809` 纸板魔像 | 圣骑士光环 | 卡效是光环持续时间 +1，不是减费也不是加成 |

**已证实事实**：见上表“HDT 高亮的内容”与“不能直接套用的原因”两列；界面已有 `pop.affected`（受影响的牌）文案。

**当前口径**：6 张都没有登记。

**未决及所需证据**：可选做法：

- 甲：
  - `OG_044`、`TOY_809` 归入通用的“受影响的牌”（界面已有 `pop.affected` 文案，不增加 WASM 体积；只需让规则允许不指定影响类型）；
  - `TIME_032` 在 hm-core 实现“按复制取前 N 名”；
  - 其余 3 张不登记。它们需要新的界面语义，受体积上限约束。
- 乙：6 张都不做，只在清单里记录原因。

**建议**：甲。

**关联 B 编号**：—

### Q17 HDT 计数器缺口与界面体积

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：全部补齐；先做手写序列化腾出体积，再分 5 批加入。

**问题**：HDT 的 66 个构筑计数器中，31 个在本项目没有对应；同主题合并后需要 27 个新的计数器 ID。按标准模式相关性排在前面的有：

- 本回合 / 本局全场随从死亡（残余之怒 `END_004`、`BRM_009`、雷斯卡 `WW_373`）；
- 戈霍恩 `BE_287`：打出的鲜血符文牌数；
- 死亡之翼的减费（`CATA_497e` 的累计值）；
- 穆拉丁的奋战 `CATA_568`：本局友方攻击次数；
- 地脉三件（`MEND_501` / `503` / `505` / `506`）；
- 虚空灵魂（`JAIL_732` 等）；
- 动物伙伴，以及塔雅·陆行 `MEND_304` 的额外动物伙伴；
- 以 2 费打出的牌数（`JAIL_474` / `JAIL_470`）。

其余 23 个（白银之手新兵增益、被绑的大法师、伊森德雷、晶角雄鹿、星灵减费等）见规格。

**已证实事实**：
- 另外 35 个已有对应计数器：25 个完全等价；10 个只差卡牌关联或显示条件。这 10 个里只有元素盟军 `DRG_324` 要补进元素连击的卡表，其余 9 个的自动显示本来就不看卡表，无需改动。
- 体积实测：每个新计数器 ID 主窗约 +40 B、悬浮层约 +20 B（gzip），27 个合计约 1.1 KB / 0.54 KB；当前余量只有 18 / 26 B。计数逻辑、徽章判定、规则表和文案都在宿主侧，不占 WASM。
- 把计数器 ID 的序列化从 serde 派生改为按名字表手写，删减实验估计可腾出主窗约 1.2–1.3 KB、悬浮层约 0.55–0.65 KB；之后每个 ID 只增加约 10–15 B。需要真实构建确认。
- 设置页的计数器搜索用 64 位掩码，现有 61 个计数器，只能再加 2 个，需要先改宽。
- 逐项规格与测量数据：`target/card-support-20261106/specs/r23-counters.md`、`r23-counters.json`。

**当前口径**：这 31 个计数器都没有实现；`DRG_324` 的卡表条目可以直接补，不增加体积。

**未决及所需证据**：请用户决定：

1. 全部补齐（27 个 ID），还是只补当前标准模式相关的子集；
2. 体积来源：是否同意先做“计数器 ID 改手写序列化”这项削减（属于 U-1 的“先削减等量”）；不够时再等技术债线程删除死代码。

**建议**：
- `DRG_324` 的卡表条目先做，体积 0；
- 新计数器全部补齐，按标准模式相关性分 5 批：先做手写序列化，用实测确认腾出的空间，再逐批加入，每批都跑体积门禁；
- 以下由 D 按项目惯例决定，用户可推翻：
  - 同主题合并成一个 ID（地脉三件、动物伙伴与塔雅、两项全场死亡）；
  - 对手侧沿用项目惯例，日志可得就允许；
  - 数值沿用项目惯例，显示原始计数；
  - 倒计时类（艾维娜、泰兰德、死亡轮盘、阿纳克洛斯）改走持续效果面板，不新增 ID。

**关联 B 编号**：—

### Q18 英雄护甲“未观测”是否等于 0？

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐。新开局看到英雄完整定义、之后没有护甲变化就按 0；同一口径用于临时法力、已用法力和过载锁定；重连、中途接入、战棋等仍按未知处理，界面上不显示（[ROADMAP §4 D15](ROADMAP.md)）。

**问题**：

- 起因：缺陷审阅线程发现，`LOOT_519`、`TRL_324` 的护甲费用池在整局显示未知。原因是 R16 起，没有收到 ARMOR 标签就不把护甲当成 0（此前 `HeroVitals` 的默认 0 曾被误当成已观测）。

**已证实事实**（2026-11-06 用本机 6 份 Power.log、171 局核实，只计 `GameState.DebugPrintPower()`；逐份统计与原文片段见 `target/card-support-20261106/specs/q18-armor-log-evidence.md`）：

- `FULL_ENTITY - Creating` 定义块共 231,663 行标签，没有一行值为 0；非零护甲会打印，例如 `CATA_190h` 的 `FULL_ENTITY` 带 `ARMOR=12`（`Hearthstone_2026_11_02_20_53_00/Power.log` 第 401542 行）。
- 342 个开局英雄的 `FULL_ENTITY` 都不带 ARMOR 行。
- `SHOW_ENTITY` 和 `CHANGE_ENTITY` 则会显式写出值为 0 的标签（分别约占 17.6% 和 71.8%），所以“定义块省略零值”只对 `FULL_ENTITY` 成立。
- 打出英雄牌时，定义块里的 ARMOR 是牌面值，随后会由 `TAG_CHANGE` 清零再加上，例如孤胆游侠雷诺（同一文件第 117859–118009 行），因此要以最后一次 `TAG_CHANGE` 为准。
- 171 局都是天梯，没有“开局就带护甲”的英雄作对照；两个重连样本的护甲恰好都是 0。

**当前口径**：没有收到 ARMOR 标签之前，护甲一律视为未知（R16 起，见 Q9）。

**未决及所需证据**：日志约定已核实，剩下的是采用哪种口径。

可选做法：

- 甲：新开局（不是重连）时观测到英雄的 `FULL_ENTITY`，且之后没有该英雄的 ARMOR `TAG_CHANGE`，就按 0 处理。下列情况仍保持未知：中途接入或没有 `CREATE_GAME` 的合成开局、重连快照、换英雄后没看到新英雄的定义、回溯之后、日志截断，以及战棋等本机没有样本的模式；
- 乙：维持现状，看到 ARMOR 标签之前一律未知。

**建议**：甲。

**关联 B 编号**：—

### Q19 种族计数的口径

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐。种族计数按 HDT 最大匹配，同一口径用于登山地图 `TLC_464` 的候选池。

**问题**：统计“本局打出过的不同随从类型”时，双种族随从和“全部”类型（融合怪）该怎么计？

**已证实事实**：
- 项目实现（`crates/hm-core/src/tracker/counters.rs` 约 233–257 行）：双种族随从算作 2 种，“全部”类型不计。
- HDT 的 `MinionTypesPlayedThisGameCounter`：按最大匹配计算，即每张随从只算它的一种类型，“全部”类型可以算作任一种；只统计从手牌打出的牌，共 12 种类型。固定源码行号见 `target/card-support-20261106/specs/r23-counters.md`。
- 受影响的卡：登山地图 `TLC_464`、山岭之魂 `TLC_229`、`ETC_408`、`ETC_409`。37.0 环境的“马克杯萨满”套牌带登山地图。
- 同一口径还决定登山地图的候选池：它要列出“本局还没打出过的随从类型”。Firestone 用的是第三种做法，按稀缺度给每张多类型随从指定一种类型。三种做法见 `target/card-support-20261106/specs/r22-generators.md` 第 5 节。计数器和候选池共用这里的结论。

**当前口径**：双种族算 2 种，不计“全部”类型。

**未决及所需证据**：游戏实际如何统计双种族随从与“全部”类型的“不同类型”；卡文和固定源码只能说明 HDT 的做法。

可选做法：

- 甲：改成 HDT 口径（最大匹配）；
- 乙：维持现状。

**建议**：甲。只改宿主侧计算，不增加体积。

**关联 B 编号**：—

### Q20 深渊诅咒徽章归哪一方

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐，按 HDT 口径。

**问题**：深渊诅咒计数器的我方徽章，应该统计“我手里的诅咒”，还是“我给对手的诅咒”？

**已证实事实**：
- 项目口径：我方徽章统计“我手里的诅咒”，但显示与否看我方卡组里有没有深渊诅咒卡（`crates/hm-core/src/tracker/counters.rs` 约 771 行）。于是我方带深渊诅咒卡时，我方徽章多半显示 0，真正的诅咒数出现在对手一侧。
- HDT 的 `AbyssalCurseCounter`：我方计数是“我给对手的诅咒”。
- 依据：`target/card-support-20261106/specs/r23-counters.md` §3.3。

**当前口径**：我方徽章 = 我手里的诅咒。

**未决及所需证据**：用户希望我方徽章表达哪一种含义。

可选做法：

- 甲：改成 HDT 口径，我方徽章 = 我给对手的诅咒；
- 乙：保持统计口径，只把显示条件改为看对手卡组；
- 丙：维持现状。

**建议**：甲。只改宿主侧，不增加体积。

**关联 B 编号**：—

### Q21 无稀有度、带传说边框的衍生牌算不算“传说牌”

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐，无稀有度、带传说边框的衍生牌算传说牌。

**问题**：弑君者 `TIME_875t1`（“在你的英雄攻击后，双方玩家各抽一张传说卡牌”）这类按“传说”取牌的效果，是否包含没有稀有度、但带传说边框（`elite`）的衍生牌？

**已证实事实**：
- HSJSON 256589 的构筑范围内有 414 张这类牌，其中有开局就在牌库里的奇闻随附牌，例如阿古斯传送门 `TIME_020t2`、高山之王的战锤 `TIME_209t`。
- HDT 的弑君者判定是“稀有度为传说，或稀有度缺失且带 `ELITE` 标签”，也就是把这类衍生牌算作传说。
- 随包卡库没有 `elite` 字段。R21a-1 新增的弑君者抽牌池只按稀有度判断，会漏掉这类牌。

**当前口径**：只按稀有度为“传说”判断。

**未决及所需证据**：游戏实际按稀有度还是按 `ELITE` 标签判定“传说牌”；卡文和固定源码只能说明 HDT 的做法。

可选做法：

- 甲：跟随 HDT，把稀有度缺失且带 `ELITE` 的牌也算作传说。需要先在卡库补充事实里加入 `ELITE`，属于数据层（A9）的改动；
- 乙：维持只看稀有度。

**建议**：甲。在此之前，弑君者的抽牌池可能漏列这类牌。

**关联 B 编号**：—

### Q22 普德的“食人魔帮众”是否包括石拳食人魔

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐，普德的帮众包括石拳食人魔。

**问题**：帮派头领普德 `WW_421` 的卡文是“战吼：复活你的食人魔帮众，使其获得风怒”。石拳食人魔 `CS2_200`（及其复刻版本）算不算帮众？

**已证实事实**：
- 名字带“食人魔帮”的三张牌是食人魔帮歹徒 `WW_418`、食人魔帮骑手 `WW_419`、食人魔帮王牌 `WW_420`。
- HDT 的 `KingpinPud.cs` 把石拳食人魔的三个版本也列入；Firestone 的关联数据也含 `CS2_200`。
- 暴雪官方关联（`data/related-cards.json` 的 children）只有那三张；CardDefs 256589 里这四张牌没有共同标签；卡文没有定义谁是帮众。
- 依据：`target/card-support-20261106/specs/r22-generators.md` 第 5 节。

**当前口径**：普德没有复活候选规则。

**未决及所需证据**：游戏实际是否会复活石拳食人魔。

可选做法：

- 甲：包括，跟随 HDT 和 Firestone；
- 乙：只算三张食人魔帮成员，跟随暴雪关联。

**建议**：甲。只有石拳食人魔本局真的阵亡过才会出现，最多多列一张；如果用户掌握实战行为，以实战为准。

**关联 B 编号**：—

### 本轮已自行确定、无需裁定的事项

- `WORK_050t` 达拉然宣传单：HDT 高亮的是随从，但当前卡文是“抽两张法术牌”，按卡文处理。另一面 `WORK_050` 才是抽随从。
- `WW_402` 盲眼神射手：中文卡文同时写出两面（抽法术 / 抽纳迦），抽牌池取两者并集。
- 星灵、异虫、消耗残骸的牌：使用 CardDefs 256589 的精确标签成员（PROTOSS 3469、ZERG 3457、CORPSE_SPENDER 4058）列出 ID，不加入机制补充事实。这样候选池筛选按钮不会出现新的原始键名，`data/card-mechanics.json` 也不用改。
- 法瑞克只有 `CORE_EDR_003` 这一个身份，抽牌池需要先按精确 ID 查表。
- 寒冰屏障 `EX1_295` 的触发条件（受到致命伤害）没有可观测的反证，维持“仅手动排除”。
- 狙击 `WON_018` 早已通过别名归到 `EX1_609`，能自动排除。此前把它算作缺规则，是统计脚本漏查了别名。
- 毒镖陷阱 `LOE_021`：用英雄技能使用次数标签的增量判定“对手用过英雄技能”，并加基线检查，避免重连快照误触发。
- 非公平游戏 `DMF_107`：只有确定奥秘方英雄在对手回合没有受伤时才排除；护甲被打掉也算受伤。额外回合、重连和中途接入的回合一律不判，宁可漏排除，也不误排除。
- 扰咒术 `tt_010`：要求奥秘方场上有空位才可能触发。项目现有 21 条“场上有空位”条件都用于召唤类奥秘，与 HDT 逐条一致。
- Beaststalker Tavish（`AV_113`）的强化奥秘池取 9 张：HSJSON 256589 里名字以 Improved 开头的猎人奥秘正好 9 张，都只由 Tavish 生成，Firestone 也是这 9 张。项目现有的 6 张是按 ID 前缀猜的，没有来源。
- 我方额外回合会误排除对手“在你的回合开始时”类奥秘（DEEP_000、DMF_123、AT_073、MAW_018），这是已在代码里确认的缺陷（`tracker/mod.rs` 约 1167–1169 行），按 HDT 的做法修：只在奥秘方的回合真正开始时判定。
- 星光雏龙 `TTN_718`、超时空鳍侠 `TIME_706` 的“起始手牌”包含这张牌自己：卡文没有写“其他”，HDT 也包含（Firestone 排除）。
- 动物伙伴在对手侧只知道费用、不知道身份时：召唤伙伴的卡保持未知；升级卡本身显示“该费用的野兽”池，因为它的卡效就是随机野兽。
- 覆盖统计的误报：`Core_LOE_115`、`Core_UNG_072` 的真实 ID 就是混合大小写，项目剥前缀不区分大小写，已有规则会命中；`TIME_045` 的卡文只有“剧毒、复生”，不按 HDT 挂水蛭；`BE_017` 靠卡名兜底已经正确。
- 幸运币按既有口径属于“不在起始套牌”的牌；R20 的修复需要给它一条有证据的来源路径（见 Q13）。
