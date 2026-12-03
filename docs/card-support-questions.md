# 标准 / 狂野全卡支持：待确认的日志与规则

范围按用户 2026-11-03 的要求：对战模式全部标准与狂野卡牌，包括关联衍生物、特殊结算及 UI 标记。开发状态与批次结果统一记在 [ROADMAP §3.14](ROADMAP.md)；本文件只记录不能靠猜测确定的事项及其证据，不替代覆盖验收。每题固定五栏：问题 / 已证实事实 / 当前口径 / 未决及所需证据 / 关联 B 编号；状态词只用 **已验收 / 部分验收 / 待核实 / 待用户裁定 / 已裁定**，定义见 [docs/README.md](README.md)。批次流水和 2026-11-06 重写前的原文见 全卡支持执行记录（项目外归档）；文中的收据、扫描清单、审阅稿与逐项规格都只在维护者本机（不入库），正文只写结论和可查的来源（上游固定提交的源码、HSJSON / CardDefs build 号、本仓库提交号），各批主收据的摘要见全卡支持证据索引（项目外归档）。

| 编号 | 主题 | 状态 | 仍待确认 |
| --- | --- | --- | --- |
| Q1 | 回溯的恢复与重新结算 | 部分验收 | 只有孤立 `RESET_GAME` / `USED_REWIND`、没有完整重置块的路径；真实拼装界面中的回溯 |
| Q2 | 护甲吸收的伤害 | 部分验收 | `TTN_462` / `VAC_945` 的实战样本与真实整局验收（没有伤害元数据时退回生命增量的路径已随 `e17a1675` 删除） |
| Q3 | 拼装的精确组合限制 | 已裁定 | 第九轮乙，已实施：按 Firestone 19.3.2 的拼装观测统计与实现（随包快照 `17c1be85`，拉夏的精选池即它的统计，没有配对排除表）；云统计每日更新端点（C 定丙）已接（`36fa7373`）；内存读取验收仍待真机 |
| Q4 | 普通生成池的起始牌库条件 | 已裁定 | 随 Q24、Q25 实施（`750dcc9e` / `54d1e741`），待验收；日志只能提供反例 |
| Q5 | 法术的实际支付与效果统计 | 部分验收 | 被反制时“在法术上消耗法力”类效果是否计数；护甲替代支付与“消耗所有法力”（生命替代支付已有本机样本） |
| Q6 | 奥秘触发历史 | 部分验收 | 目标三卡、偷取 / 摧毁、同实体额外触发、触发中变形、未知身份的实机正样本；对手一侧九号机器人的动态列表 |
| Q7 | 持有期、学派条件与展示入口 | 待核实 | 持有期牌的 37.2 实盘；持有学派进度的权威状态；SW_113 窗口口径；可见的展示入口 |
| Q8 | 候选池遗漏（R15） | 部分验收 | `BOT_254` 已接入现版法伤候选。`TOY_700t` 已接入可负担费用和固定职业范围，37.2 同次实盘待补。`JAIL_986` 继续取证。相对费用与历史来源池 214 条已落地，`JAIL_458t4` 按本机实测登记。巨型禁配与卡牌类型口径已收口，68 条池不限类型，`TIME_432` 两支已随 `3bc63814` 放开并逐支显示未知张数。 |
| Q9 | 运行时费用池（R16） | 部分验收 | `DEEP_003` 伤害受阻时的费用与单卡法强观测；零残骸能否手动使用；减费 / 变形后的费用桶（星辰排列 `TTN_485` 已按本机实测改数据（`179d24a8`），其余仍缺实测） |
| Q10 | 过去系列候选池（R17） | 部分验收 | 标准同名旧版的实战核对随 Q26；旧核心武器与未来构建已收口为已知边界 |
| Q11 | 变体候选与固定职业奥秘（R18） | 已验收 | — |
| Q12 | 施放历史与目标（R19） | 部分验收 | 重定向按 PLAY 首次 Target（[B001](../bug.md#b001-法术重定向后的历史目标归属)，实现已入库）、影子 token 不做绑定（[B002](../bug.md#b002-暗脉女勋爵影子的法术绑定)，实现已入库）、VAC_407 的敌方非角色目标 |
| Q13 | 非起始套牌来源与罗曼斯次数（R20） | 部分验收 | Q13.1 偷牌 / 变形 / 归还原控制方的来源资格（缺日志）；Q13.2 罗曼斯“每局一次”已按 U-8 实现、待实战日志验收；R20 已在干净 HEAD `c6e6a49a` 复验通过（2026-11-07） |
| Q14 | “抽一张其他 / 另一个”会不会抽到自己的同名复制 | 已裁定 | 8 张新登记、`TLC_451` 改回排除同名、56 条无限定词规则改为不排除同名已提交（`e65f310e`）；主表 B 牌库侧 4 张（`WORK_013` / `DMF_709` / `DEEP_999t4` / `TSC_039t`）排除同名已提交（`08f6339b`）；4 张抽牌池加排除同名（`NX2_026` / `VAC_431` / `WW_425` / `AV_290`）已提交（`410131ba`），绿色拉法姆 `TIME_005t2` 已提交（`179d24a8`）；待验收 |
| Q15 | 中央回归文件的大小上限 | 已验收 | 已实施（`ec2871aa`）：上限 131,072 B，按去掉 CR 的字节计；`size_budget` 与 `matrix_case_floor` 两个用例每次跑 `hm-golden` 都会检查 |
| Q16 | HDT 会高亮、现有区块标题都不贴切的 6 张卡 | 已裁定 | 6 张与第四轮扩展的 50 张“牌库里没有 X”的牌（含复审 H-77 补登的 7 张）都已实施（`0af57bf8` / `cf616d15` / `e8c86130`）：条件区块与原有区块并存，新增“让条件不成立的牌”“抽到后会留在手里的牌”两种标题，克洛诺戈尔分“你抽到 / 对手抽走”两组；待真机验收 |
| Q17 | HDT 计数器缺口与界面体积 | 已裁定 | 计数器实现已落地，真实样本验收仍待补：手写序列化已提交，第 1–4 批共 17 个已实现（`diedAll`、`bloodRunes`、`voidSoul`、`archmage`、`ysondre`、`bigSpells`、`colossus`、`deathwing`、`friendlyAttacks`、`beastsSummoned`、`golakka`、`kiljaeden`、`targetSpells`、`healed`、`automaton`、`jadeDisplay`、`recruitBuff`），第 5a 批 4 个已实现（`protoss`、`ashalon`、`leyline`、`asteroid`），第十二轮加 6 个（`comboThisTurn`、`enemyHeroHitsThisTurn`、`discarded`、`felSpells`、`renferal`、`animalCompanion`，其中 `animalCompanion` 对应 HDT 的动物伙伴两枚）；倒计时类的艾维娜、泰兰德已进持续效果面板；死亡轮盘 / 阿纳克洛斯的回合计数已照 HDT 读法走持续效果面板（D-61b，无本机样本、待真机验收）；`twoMana` 已随 `3bc63814` 实施：解析器提供本实体 PLAY 首次区移动冻结的实际支付与付款实体取消事实，按既定口径计数并对重复取消保持幂等；仍待真实对局复验；撤回 `DRG_324` 已获同意 |
| Q18 | 英雄护甲“未观测”是否等于 0 | 已裁定 | 已实施（`e17a1675`），待验收：现场新局的完整定义里缺省的护甲、法力等 9 个数值标签按 0；重连、中途接入、战棋等六种情形不补 |
| Q19 | 种族计数的口径 | 已裁定 | 已按 HDT 最大匹配实现（计数器 `2952a679`、登山地图 `TLC_464` 的候选池 `085fa412`），待验收 |
| Q20 | 深渊诅咒徽章归哪一方 | 已裁定 | 已按 HDT 口径实现（`e9eefa8d`），待验收 |
| Q21 | 无稀有度、带传说边框的衍生牌算不算“传说牌” | 已裁定 | 已实施（`72c84004`）：算传说牌，抽牌池与生成池同口径；待真机验收 |
| Q22 | 普德的“食人魔帮众”是否包括石拳食人魔 | 已裁定 | 已登记：普德的生成池包括石拳食人魔（已随 R22a 提交，`a1d157ee`） |
| Q23 | 多职业牌算不算“中立牌” | 已裁定 | 第九轮甲：多职业牌不算中立，条件区块只列单一中立牌；已随 Q16 其余的条件区块实施 |
| Q24 | “起始牌库包含”类生成池按谁的名单 | 已裁定 | 第九轮乙：按本机 Firestone 19.3.2 的五道闸实施（克苏恩、迦拉克隆、灌注、兆示、星际三派系；`750dcc9e`），名单见 `data/rules/startDeckGroups.json`；“需要特别关注”三点已按实际规则改写 |
| Q25 | 带“不进普通随机生成”标志、但没有官方说明的牌要不要排除 | 已裁定 | 第九轮丁：按标志 676 全部排除（78 张可收藏牌），并立反例规则；已实施（`54d1e741`） |
| Q26 | 过去系列的随机生成是否排除“当前标准里有同名牌”的旧版本 | 已裁定 | 第九轮甲：排除，逐张列在 [Q26 名单](card-support-q26-past-excluded.md)，后续可能需要重新裁定；已实施（`54d1e741`） |
| Q27 | 用户第十二轮裁定：Firestone 真缺口 40 族与 17 族衍生 | 已裁定 | 已落地：雷斯 / 瓦洛 `ae838c22`，其余各组随 D-57 `e11fd58e`（2026-11-08）；4 族（+ `BE_781` 衍生）已有处理且有证据；条件提示的界面标记随 `96227254`；预审余项（H-162 / H-165 / H-167 / H-169）已随 D-58 `094f7f5b` 入库，H-168 随 D-59 `afd15228` 入库（见 Q8 卡牌类型口径） |

## Q1 回溯的恢复与重新结算

**状态**：部分验收

**问题**：带“回溯”的牌打出后，游戏会撤销这次动作并在块外自动重新结算。记牌状态必须撤销被取消分支的派生状态，再按恢复快照与新分支重建。

**已证实事实**：

- 真实输入：本机炉石日志 `Hearthstone_2026_11_02_20_53_00/Power.log`（不入库）。只计 `GameState.DebugPrintPower()`，同文件的 `PowerTaskList` 重复输出不作为第二次结算。
- 第一处“传送门卫士”（`TIME_003`，实体 49）的事实：第 106495 行首次从手牌 PLAY；第 106770–109642 行是 `GAME_RESET` 块，内含 `RESET_GAME` 和全量实体快照，第 107497 行起把实体 49 恢复至 HAND；第 109720 行在重置块外自动重新 PLAY，第 109759 行定义 `USED_REWIND=1`。第 113415 行还有实体 57 的第二次回溯。首次出牌时对手实体未公开 cardId，不能仅为已知带回溯关键词的牌保留撤销状态。
- 因此，“仅在 GAME_RESET 块内抑制计数”和“整回合抑制计数”都不完整：前者漏掉块外重新结算，后者误吞后续正常动作。

**当前口径**：顶层 PLAY 建立一份有界的状态检查点，遇到匹配的 GAME_RESET 时恢复，随后照常处理块外的重新结算；同回合后续的回手、洗入、阵亡和出牌正常记账。三份本机日志里的 12 次真实回溯（随从、法术、英雄技能），各取动作前、恢复完成、自动重放完成三个快照，共 36 份逐字段核对通过。

**未决及所需证据**：只出现孤立 `RESET_GAME` 或 `USED_REWIND`、没有完整重置块的客户端路径。发现这种输入时保留为未验收，不猜测超时或下一次 PLAY 为结束边界。真实拼装界面中的回溯也还没有正样本。

**关联 B 编号**：—

## Q2 护甲吸收的伤害

**状态**：部分验收

**问题**：`TTN_462`（被禁锢的恐魔）及 `VAC_945` 的相关统计需要“受到的伤害”。旧实现只观测英雄生命 DAMAGE 增量；普通 ARMOR 减少也可能是移除 / 支付护甲，不能一律当作受到伤害。

**已证实事实**：

- Q1 同一份日志中，第 25748–25750 行 `META_DATA Meta=DAMAGE Data=3`、`Info[0]` 指向英雄实体 68，然后 ARMOR 从 8 降至 5；第 25794–25796 行为 4 点伤害、护甲从 5 降至 1；第 28386–28388 行为最后 1 点护甲吸收。
- 没有伤害元数据时退回生命正增量的路径（2026-11-07 按 `log/power.rs` 的口径重放本机 6 份 Power.log，171 局天梯；脚本与逐条收据只在维护者本机）：真正的英雄伤害全部带 `META_DATA - Meta=DAMAGE`。没有元数据覆盖的正 DAMAGE 增量共 109 次：
  - 地标使用时的耐久消耗 47 次，回退不处理地标；
  - 随从 40 次，没有一次是攻击块的目标，回退的随从分支一次也没触发；
  - 英雄 22 次。其中 19 次是从手牌打出英雄牌时新英雄继承旧英雄的伤害，解析器按“不是当前英雄”正确跳过。另外 3 次回退会发出伤害事件，但都不是伤害：阿莱克丝塔萨 `EX1_561` 把英雄剩余生命值设为 15（`11_01_11_38_16` 第 278830 行），石头护手 `BE_558` 两次把英雄的 5 点生命值转化为护甲（`11_05_21_43_50` 第 36677、40851 行）。
  - 仓库里的真实构筑夹具 `real-arena-underground-2026-09-10` 的 15 次英雄掉血全部带元数据；另有 23 份合成金标夹具依赖这条回退。

**当前口径**：按 `META_DATA DAMAGE` 的伤害包累计（含护甲吸收），随后的生命 DAMAGE 不重复记账；支付或移除护甲不计伤害。伤害元数据与生命标签去重、穿透护甲、自伤、护甲支付和跨读取批次的回归通过。游戏直接给出的 COST、任务进度等权威值仍优先使用。没有伤害元数据时退回生命正增量的路径已删除（线程 A，`e17a1675`，缺陷审阅 LOG-10）：受到伤害只认 `META_DATA DAMAGE`，原先误报的“改生命值、不算伤害”效果不再计入，依赖这条路径的合成金标夹具同批补上了元数据。

**未决及所需证据**：`TTN_462`、`VAC_945` 还没有实战样本，真实整局与桌面验收完成前，不宣称覆盖完整；不猜测未知数字标签的含义。

**关联 B 编号**：—

## Q3 拼装的精确组合限制

**状态**：已裁定（第九轮乙），已实施（随包快照 2026-11-07 `17c1be85`；云统计每日端点 2026-11-07 `36fa7373`）；内存读取验收仍待真机

**裁定**（用户 2026-11-07 第九轮）：拼装按 Firestone 的清单做。用户原话：“拼装可以参考 https://www.firestoneapp.com/constructed/cards/assemble?card=BE_571，firestone 提供了一份清单，完整获取所有卡牌并且参考 fire stone 的实现”。这个页面由前端渲染，清单数据要从它背后的数据源完整取下（含拉夏（Rajh）`BE_004` 的精选池与组件配对排除），记下来源地址、版本 / build、取数时间与哈希；实现方式参照本机安装的 Firestone（线程 G 解包核对，公开源码 2026-02 早于拼装）。

**实施**（2026-11-07，`17c1be85`；照 Firestone 19.3.2 的 `assemble-pools.ts` / `assemble-card-pool.ts` / `assemble-tooltip.ts`）：

- 数据：Firestone 的“清单”是观测统计，不是人工精选表——每张拼装牌被看到生成过的主体（`bases`）与提供过的组件（`donors`）及出现局数，另按玩家职业切片；构筑、竞技场、乱斗各一份，另有合并的 `all`。随包快照 `data/assemble-pools.json.gz` 收这四份里 13 张拼装牌的条目，文件里逐份记来源地址（`https://static.zerotoheroes.com/hearthstone/data/assemble-card-pools[-constructed|-arena|-brawl].json?v=4`）、取数时间、服务端 Last-Modified、字节数与 SHA-256、文件头的 build 与统计截止时间（构筑 / 竞技场 build 256589、截至 2026-11-06 23:35；`all` 截至 2026-11-07 00:50；乱斗那份停在 2026-10-21）。云统计开关打开时按 12 h TTL 拉同一组原文件（缓存键 `assemble-card-pools-<mode>`），某份的 `countedThrough`（两边都先核是定宽 `YYYY-MM-DD HH:MM:SS`，合格式才按字典序比）比手头新才换那一份；关闭云统计会停止安排新的拉取轮次，已经装入卡库的统计仍可在本次运行中使用；关闭并重启后从随包快照读。校验失败时可回落到有效旧缓存，校验合格且比手头新才覆盖；旧数据或不合格式的截止时间不会覆盖当前统计。补丁日用 `cargo xtask-gen build-assemble-pools --online` 刷新随包兜底。拉夏 `BE_004` 的“精选池”在 Firestone 里就是它的统计（构筑 13 个主体、14 个组件）。
- 取统计的顺序同 `getAssembleCardPool`：本模式的职业切片 → `all` 的职业切片 → 本模式合并池 → `all` 合并池，主体与组件都空的不算有数据；模式按对局类型，普通竞技场（`GT_ARENA`）与乱斗（`GT_TAVERNBRAWL`）用各自统计，其余走构筑分支。地下竞技场（`GT_UNDERGROUND_ARENA`）也走构筑，沿用当时核对的 Firestone 19.3.2 映射，实际样本仍待核对。
- 有统计时：主体是统计里见过的可拼装随从（不限职业）、组件是见过的组件再过卡面上的组件条件（Mismatcher 的“法力值消耗不少于 5”）；都按出现局数从多到少（同数按卡名），占比四舍五入到 0.1% 为 0 的不列。没有统计时：主体按卡面条件（Firestone `BODY_RULES`），组件取全部可拼装随从。格式合法与同名 Core 去重沿用收藏池。
- Firestone 没有组件配对排除表，原先按主体费用 +2 的窗口配组件的做法已去掉。
- 11 月 13 日补齐普通及地下竞技场的赛季过滤。13 张拼装牌的主体和组件均通过本局版本检查，再按可确认的竞技场轮换取候选。轮换未知时收起主体与组件的统计候选，修补的固定超负荷运转仍可查询。观测统计取法见上方，逐模式比对见 [拼装主体与组件的竞技场轮换](firestone-parity-checklist.md#拼装主体与组件的竞技场轮换)。
- 11 月 13 日接入日志里本局已公开的拼装组件。按选择所属玩家和来源牌保留可确认半边的组件，统计缺样本或显示占比太低时仍显示这张已观察到的卡。拉夏缺统计时可显示本局有证据的组件，主体继续按 U-7 保留未知。证据见 [本局出现过的拼装组件](firestone-parity-checklist.md#本局出现过的拼装组件)。
- 界面只列候选，不显示占比与选中率（C 09:40）。

**问题**：组件表只给出普通费用范围和已知特例。拉夏的独立精选池、部分组件互斥组合仍缺准确事实，组件范围不能当成每个组合都可实际出现。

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

- `AssembleUIManager.m_instance` → `m_isShowingAssembleUI` / `m_choicesConcealed`；读取成功且界面关闭或遮蔽时才清掉旧选项。读取失败只说明这一帧没读到，不清旧选项（2026-11-06 A6 更正）。
- `m_assembleTarget` / `m_currentAssembleChoice` 是实体；候选来自 `m_cachedChoiceState.m_cards` 中的 `Card.m_entity`，以实体 `m_tags.m_values` 的 tag 53 读取 ID，并保留原顺序及重复身份。
- `m_assembleCardProperties` 是 MonoArray，各项的两半按钮交互状态 2/3 表示悬浮；与普通 Discover 的 `ChoiceCardMgr` 及竞技场三选是不同入口。

- 未知数字标签已查至 [HearthDb `47b0fa0` 的枚举](https://github.com/HearthSim/HearthDb/blob/47b0fa09500b904c1b20f47bf7a40f927395a198/HearthDb/Enums/Enums.cs)、[python-hearthstone `5259ec6` 的枚举](https://github.com/HearthSim/python-hearthstone/blob/5259ec6c498428104132d7020a15bb6b3c9bdada/hearthstone/enums.py) 和 [Firestone 的 256589 枚举](https://github.com/Zero-to-Heroes/hs-reference-data/blob/c24d956a34bb8d5d228e275fe889ae585caa0a68/ref/enums/256589.game-tags.ts)，均未给 4546、4548、4930 命名；HearthDb 枚举生成器的可变源端点本次响应 SHA-256 为 `4939c4f5c4524916eaa6e010ae39865db4ec32dd28708e4da43577bf3a722122`。CardDefs 的 `name="1"` 不能解释为规则名；已知标签共现也不足以推断禁配逻辑。
- 本机 `Assembly-CSharp.dll`（23,115,264 字节，SHA-256 `2408c5eae3d5ab083b8b290a7278147159e79a3c6e72e1d922ef44028ed16afb`）只读解析、未执行：GAME_TAG 常量没有上述名称，方法体中未发现这些编号和拉夏 dbf 132353 的直接 `ldc.i4` 引用。此检查只覆盖这份 DLL 及该种引用，本机精确 build 尚未验证，不能据此断言服务器或其他资源没有池定义；当前 hsdata 的拉夏 / 英雄技能实体也未提供池成员列表。

**当前口径**：拼装候选按上面的“实施”给出；观测数据只含出现过的组件，罕见组件可能缺（Firestone 同此）。以下为实施前的口径与事实，留作记录：组件表已更新至 CardDefs build 256589 的 314 个身份，普通费用范围和已知特例已建模。区分实际选项与成品，按两半还原文案与效果关联，优先展示游戏当次提供的候选；普通组件池不冒充拉夏的精选池，不编造完整精选表。已按本机 Assembly-CSharp 元数据接入对局拼装只读内存状态，并打通实体详情 IPC 与对手上下文；集中合成回归覆盖候选筛选后列索引、重复身份、选中 / 悬停、读中变化、关闭 / 重开与迟到帧，但不等于实际 build 256589 游戏进程验收。[HDT 的卡牌详情](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/Card.cs#L112) 把控制方传给效果半的动态池；本项目也按查询阵营和实体读取对应历史，对手实体不借用我方手牌、墓地或已施放历史。

**内存读取与日志路径的差异**（实现与验收分开看）：HDT / HSTracker 的拼装选择状态（目标、实际候选、选中与悬停的半边）来自内存读取（见上表）。本项目两条路并存，共用一套半边哨兵解码（`crates/hm-core/src/tracker/assemble.rs`）。内存读取（`crates/hm-memory/src/hs/assemble.rs`，只读 `AssembleUIManager`，不注入）给的是可见、己方、未遮蔽界面的目标实体、按原顺序的实际候选实体（含重复身份）、选中的实体与悬停的半边；一次读取只在 1.5 s 内有效，要对上当前对局与己方控制者，日志里有正在进行的选择时，读到的必须与它是同一个（选择编号与候选实体逐项一致，来源实体、玩家有就比）才用，对不上就不用；日志里没有选择时，要求目标实体在可见的牌区里（`crates/hm-core/src/tracker/live_assemble.rs`）。日志路径只有实体标签里的两半 dbf（`CRAFTABLE_FIRST_HALF_DBID` / `CRAFTABLE_SECOND_HALF_DBID`，随实体定义 / `SHOW_ENTITY` 揭示 / 标签变更到达，说明哪个实体提供哪一半）与选择事件里的候选名单，没有选中 / 悬停；四份原始标准日志中已核实 8 组由 `GENERAL` 选择事件公开的拼装选项（见「实施」）。读到界面已关闭或被遮蔽时收起日志侧的同一选择；读取器自己不可靠（关掉、脱离、偏移存疑）时回落到日志侧、不收起；一帧读失败不发任何东西。验收时两条路分开核：内存侧核候选顺序、重复身份、选中 / 悬停与关闭 / 重选时序；日志侧只核两半标签解出的半边与成品名。

**未决及所需证据**：拉夏在 build 256589 的完整精选成员与组件配对排除条件（“别的项目未找到禁表”不能推出“所有组合都合法”）；炉石运行中的拼装内存读取验收，包括字段晚加载和实战关闭 / 重选时序的正样本；英雄关键词与被动英雄技能的 UI 验证。HDT / HSTracker 的内存选择状态接入与本项目日志选择路径的差异已说明（见上方「内存读取与日志路径的差异」一段），验收时两条路分开核。

**关联 B 编号**：—

## Q4 普通生成池的起始牌库条件

**状态**：已裁定（随 Q24、Q25），已实施（`750dcc9e` / `54d1e741`），待验收；日志只能提供反例

**问题**：部分牌只有起始牌库包含对应组卡时，才会被随机生成、发现或变形得到。需要各组“起始牌库包含”的精确成员闭包，以及未知起始牌库时的候选标示。

**已证实事实**：

- 当前 CardDefs 256589 有 78 条可收藏身份带 `DONT_PICK_FROM_SUBSETS=1`，其中包括泰坦、任务、Fabled 与其他特殊牌，这不是可直接整体应用的永久禁表。[31.0 官方补丁](https://hearthstone.blizzard.com/en-us/news/24149389/31-0-patch-notes) 明确克苏恩 / 迦拉克隆相关牌的生成、发现和变形资格取决于起始牌库是否包含对应组卡，但没有点名任何一张牌；这个标签能否当作禁表、`DRG_099` 等要不要因此排除，原文没有说明（见 Q25）。
- 已独立确认：[泰坦 FAQ](https://hearthstone.blizzard.com/en-gb/expansions-adventures/titans) 与 [26.0.4 系统更新](https://hearthstone.blizzard.com/en-gb/news/23935323/26-0-4-patch-notes) 禁止普通随机生成泰坦 / 三符文死骑牌；[官方开发者问答](https://us.forums.blizzard.com/en/hearthstone/t/dev-talk%E2%80%94totally-titans-all-about-the-new-keyword/109540) 还确认 `ETC_079`；[ClayByte 原始回复](https://www.reddit.com/r/hearthstone/comments/1nzs1hs/comment/ni4r7wp/) 确认 Fabled 与附带卡。这些限制不等同于禁止复制已有手牌 / 牌库 / 打出历史，具名精选池也要按自身规则处理。
- 灌注：ClayByte [确认起始牌库至少包含一张灌注牌才会随机生成相关牌](https://www.reddit.com/r/hearthstone/comments/1reubn0/comment/o7kckv7/)，并在追问点名 Petal Picker / Resplendent Dreamweaver / Malorne 后[确认它们都属于灌注包](https://www.reddit.com/r/hearthstone/comments/1reubn0/comment/o7nyg8p/)。因此不能只判断卡面是否执行灌注。
- [HDT 的 `FilterGenerationPool`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Utility/Extensions/CardListExtensions.cs) 除明确不生成的身份表外，按 deck 中的 IMBUE、Galakrond 数字标签 3623、HERALD、EXCAVATE、ZERG、TERRAN、PROTOSS 决定相关候选，并排除三符文、Fabled、巨型、泰坦、任务和备牌主人；[`DiscoverPoolCard`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/DiscoverPoolCard.cs) 在每次查询时应用该过滤，具名泰坦 / 巨型池单独跳过。HDT 的调用使用 `PlayerCardList` / `OpponentCardList`，[Player.cs](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/Player.cs#L373) 的当前牌表受显示设置、剩余数量、生成手牌和预测影响，不是不可变的起始牌库。这里只确认静态调用关系，不据此宣称已复现其他记牌器的运行时错误。
- 标签核对：实际 `IMBUE=3626` 标签在可收藏牌上为 0 个，`ReferencedTag` 为 19 个；实际 `CARES_ABOUT_IMBUE_CARDS=3692` 为 20 个，额外包含 `EDR_940`；HDT 的 `HasTag` 读取实际 tag，不能混同 ReferencedTag。HERALD 实际标签 14 个、引用标签 7 个，未知 4538 恰为 21 个并集；旧克苏恩的 RITUALIST_MINION 28 个，而未知 3633 为 31 个；Galakrond 3623 有 22 个，却未包含带禁选标签的 `DRG_099`。ZERG / TERRAN / PROTOSS 实际标签分别 17 / 14 / 17 个。单个 tag 不能未经核对就当作完整成员闭包。

**当前口径**：泰坦、三符文、Fabled、古神的普通生成限制已实现（见 Q8）；直接上场的随机 / 发现随从池默认排除巨型，逐卡例外见 Q8，进手 / 进牌库不限；任务 30 张与 `TOY_378`、`ETC_079` 等单卡已按 Q25 排除（`54d1e741`）。起始牌库条件已按 Q24 实施（`750dcc9e`，本机 Firestone 19.3.2 的五道闸）：对手的起始牌库不知道时按职业猜测，是用户 2026-11-07 确认的 U-7 例外；官方说明一律写“起始牌库”，所以临时获得不解锁，星际派系的“你正在扮演该派系的英雄”是官方写明的例外（2026-11-07 收口：官方卡牌说明的「起始牌库」措辞 + Firestone 19.3.2 `libs/game-state/src/lib/related-cards/dynamic-pools.ts` 的起始牌库闸，Q1–Q13 收口批 `179d24a8`）。

**未决及所需证据**：名单与标志都已按 Q24、Q25 实施。日志只能提供反例：起始牌库里没有本组的牌却生成了本组的牌，或者带标志的牌由普通随机生成产生；两类反例的留意点见 Q24、Q25 的未决栏。

**关联 B 编号**：—

## Q5 法术的实际支付与效果统计

**状态**：部分验收

**问题**：法术的实际耗费可能不是法力（尸体、生命、护甲），也可能被反制。资源扣除的事实与某张卡的效果累计必须分别证明。

**已证实事实**（六份本机日志，2026-10-31 至 11-02）：

- `TLC_436` 用尸体支付，整个 PLAY 没有法力累计标签 418 的增量；2026-10-31 23:02:57 会话第 122553–122619 行中，支付时费用是 1，结算后在 `WORK_004e` 的 TRIGGER 内恢复为 5。因此 `BLOCK_END` 取最新 COST 既可能拿到结算后的数值，也可能把尸体当成法力。法力燃烧的独立 TRIGGER 与 DECK_ACTION 中也有 418 增量，不能简单归给上一次出牌或任意祖先 PLAY。
- 正常费用恢复的素材（本机炉石日志，不入库）：`Hearthstone_2026_10_31_23_02_57/Power.log` 第 24908–25117 行，`EX1_183` 起始 COST 1、418 增量 1，块内失去减费后 COST 恢复为 8；`Hearthstone_2026_11_01_00_45_46/Power.log` 第 28123–28386 行，`REV_939` 起始 COST 0、无 418 增量，块尾恢复为 2；同文件第 33925–34144 行，`WORK_004` 付款 2，块尾 COST 恢复为 4。三例都无 COUNTER。解析器只在 HAND 区转发 COST，这些 PLAY 区恢复值不会覆盖 tracker 的手牌费用。
- 对手 SHOW_ENTITY 同块给出费用和 HAND→PLAY：本机炉石日志 `Hearthstone_2026_10_31_23_02_57/Power.log`（不入库）第 139781–139785 行，实体 368 先创建未知 HAND、无 COST；140217 根 PLAY；140220 的 418 从 72 增至 73；140224–140231 SHOW_ENTITY 揭示 `UNG_028t`、`TAG_LAST_KNOWN_COST_IN_HAND=1`、`COST=1`、`ZONE=PLAY`。原实现抑制定义块内 COST，收尾又已不在 HAND，最终回退印刷费 5。
- 真实反制：本机炉石日志 `Hearthstone_2026_11_01_15_36_15/Power.log`（不入库）第 194333–194396 行，`CORE_EX1_246` 妖术打出，`CORE_EX1_287` 法术反制触发后给妖术的是 `CANT_PLAY=1`，随后去 SETASIDE。
- 上游：[HDT 的随从法力计数](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/CounterSystem/Counters/ManaSpentOnMinionsThisGameCounter.cs#L42) 只认当前最内层 PLAY 的对应类型 / 支付方，证明普通支付的归因方式，不能证明所有额外支付的嵌套行为；[Firestone 公开版本](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/libs/game-state/src/lib/models/deck-state.ts#L182) 接收插件的 cost，并由调用方排除被反制的法术；[插件固定源码](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplays/Events/Parsers/CardPlayedFromHandParser%20.cs) 在 HAND→PLAY 时提前捕获实体 COST，延迟回调沿用已捕获对象；SHOW_ENTITY 收尾的另一路附加属性不含 Cost。它没有读取 418 资源增量，不能作为“COST 等于实际法力”的证明。

**当前口径**：冻结 SHOW 定义块内的实际费用（包含明确零费），与独立 ZONE 变更共用所属 PLAY 的延迟结算；再次移区或匹配 PLAY 尾才发布，后到的反制先被消费。识别 CANT_PLAY / 231，内部沿用 COUNTER 事件名并兼容原 COUNTER / 340 输入，不把这两个原始标签称为同一枚举；被反制的法术不计次数、学派与耗蓝。集中矩阵以 90 个组合覆盖双方、0 / 1 / 2 费、SHOW 的 COST / ZONE 顺序、两种反制标签及三种嵌套 PLAY。四份真实日志共 2,348,655 行逐事件核对通过：时空扭曲只增加 1，上述正常费用恢复三例保持 1 / 0 / 2，妖术在 194378 收到反制标志、194389 消费入场，法术次数、学派与耗蓝均不增；核对收据只在维护者本机（摘要见证据索引的结算批一行；核对程序固定 player 1 视角、只为指定法术注入必要卡库资料，不算完整 UI 或目标累计卡的实战验收）。旧竞技场输入的 MEND_504 / MEND_500 明确为 0 费，消除了原来回退印刷 2 / 4 的多计；该例只有 `counters.oppSpellMana` 由 19 校正为 13，其余 VM 字段完全相等。

**未决及所需证据**：被反制时具体卡牌的“在法术上消耗法力”效果计数是否增加；护甲替代支付与“消耗所有法力”的 418 更新层级；替代支付和“消耗所有法力”在效果统计里怎么算。本机六份日志里，生命替代支付已有正样本：26 个带 `META_DATA - Meta=SPEND_HEALTH` 的出牌块（可确认是法术的有涣漫洪流 `CATA_533`、海洋咒符 `CATA_528`），已用法力与 418 都不变，记录顺序是指向英雄的伤害元数据、英雄 DAMAGE 增加、`SPEND_HEALTH` 元数据。护甲替代只有一个支付量为 0 的样本，“消耗所有法力”只有一个出牌时已无剩余法力的样本，目标卡纳迦巨人的效果计数没有样本。不能仅因“扣了资源”就删除现有反制门槛，也不能用合成日志宣称真实游戏行为已确认。

**关联 B 编号**：—

## Q6 奥秘触发历史

**状态**：部分验收

**问题**：九号机器人、赛格、群星之弓需要本局实际触发过的奥秘次数与身份，不能从离开 SECRET 区、施放历史或墓地推断。

**已证实事实**：

- 三份本机真实日志中 10 次 `GameState` 的 `TRIGGER / TriggerKeyword=SECRET`，全部先结束触发块，再离开 SECRET 区；旧逻辑在离区时查自身 TRIGGER 栈，因此漏认。固定 [HDT PowerHandler](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/LogReader/Handlers/PowerHandler.cs#L1204) 和 [Firestone 底层解析器](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplays/Events/Parsers/SecretTriggeredParser.cs) 都以明确的触发关键字登记；[HDT Product9](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/Cards/Hunter/Product9.cs) 的展示列表按身份去重。
- 独立真实预期：本机炉石日志 `Hearthstone_2026_11_01_15_36_15/Power.log`（不入库）第 166505 / 180605 / 194374 行分别是 controller 2 的 `CORE_EX1_289` / 同名第二实体 / `CORE_EX1_287`；该局总触发 3，已知身份 2 种。另两份 `Hearthstone_2026_11_01_00_45_46/Power.log` 与 `Hearthstone_2026_11_02_20_53_00/Power.log` 分别 2 / 3 次，不能用文件最后一局状态代替全文件各局历史。六份日志共 20 次触发均已有缓存公开身份，14 次 BLOCK_START 引用自身的 cardId 为空。

**当前口径**：只消费 GameState 一路，避免与 PowerTaskList 镜像重复；以实际 `TRIGGER + SECRET` 事件冻结触发时的控制方与已公开身份，不保留可被变形污染的实体引用，按块去重并支持重连与回溯。重复触发累加次数，身份列表去重，未知身份仍计次数并显示未知；九号机器人列表包含实际触发过的跨职业奥秘；赛格与群星之弓共用触发次数徽章，实际费用以实体 COST 为准、不再次扣减已生效的减费。上述 10 个独立预期逐事件核对通过；卡牌详情已按查询阵营和实体读取（Q3）。

**未决及所需证据**：本地日志没有目标三卡、偷取 / 摧毁互动、同实体额外触发、触发中变形或未知身份的正样本，这些边界目前只有集中合成回归，回溯沿用本项目精确动作检查点，不声称其他记牌器已经证明该路径；源资料与回归通过均不能替代实际互动的验收。对手一侧的九号机器人动态列表也需要实机核对。

**关联 B 编号**：—

## Q7 持有期、学派条件与展示入口

**状态**：待核实

**问题**：四种 Held3 为 TSC_087 / VAC_304（上限三张）、TSC_658 / DEEP_004（无上限）；八张可收藏持有学派条件牌为 BE_012 / BE_171 / BE_303 / TID_002 / TID_085 / TID_706 / TID_717 / TIME_213，另有非收藏别名 CORE_Mon_0002；还有 SW_113 近三己方回合的火焰条件。它们需要真实触发时机、持有进度的权威状态和可见的展示入口。

**已证实事实**：

- 需求卡文按 build 256589；六份本机炉石日志 Power.log（不入库）共 406,219,458 字节，路径、SHA、扫描范围与命中位置记在维护者本机的扫描清单里。
- 189384 标准绿洲歹徒和 195635 普通竞技场蛛魔元老的原件均在手牌就绪时公开 `POWERED_UP`，出牌时清零。258741 中英文生产入口按该手牌实体分别给出减 1、减 2 的候选提示，16 组通过。此证据覆盖这两张牌的已确认状态。 [卡面、原件及回放](firestone-parity-checklist.md#绿洲歹徒和蛛魔元老的出牌前减费)
- 首席法师安东尼达斯 `SW_113` 的 Firestone 19.5.8 就绪判断使用本侧前三个结束的回合。258741 双语已补同侧手牌、牌库的火焰关联高亮。223542 原局只出现未选候选，2021 年原片能看到战吼和终局。当前仍需同一次完整回放核对现版窗口与实际火球数量。 [版本、窗口和高亮回执](firestone-parity-checklist.md#首席法师安东尼达斯的火焰回合与高亮)
- 12 月 3 日补到潮池学徒、指挥官西瓦拉与异端纳迦海德拉在手牌中的具名 `TRIGGER`。210640 普通竞技场中学徒的三次有效累计与同次选项逐卡号一致。两次挂在随从打出下的触发没有增加数值。两项海德拉解析缺口也已修复，192896 原件复跑读回 12 次实际施法，258741 双语四模式受控测试覆盖四张持有期牌。地幔塑型者的具名原件和 37.2 同次原件待补。 [动作、牌面与生产回放](firestone-parity-checklist.md#持有期法术的原始触发与父动作)
- 在先前六份本机日志中，TSC_087 唯一命中是感知宝珠翻出的弃牌。BE_303 与 TIME_213 命中均为 SETASIDE 选择候选。BE_012 在对手出牌 SHOW 中有 POWERED_UP=1、USE_ALTERNATE_CARD_TEXT=1、TAG_SCRIPT_DATA_NUM_1=0，脚本值是否对应学派进度仍待其他样本确认。
- 固定源码（HDT `2698623dc0e91491671a614ae176f9db68831aa7` 的 2,583 个 C# / XAML 文件、Firestone `0a30f066eb77a417637d95cec86444456f607ba1` 的 2,693 个 TS / HTML 文件、HSTracker 公共快照 `782c881c26e0ee7e105bfa130562c2f36950bf80` 的 1,999 个 Swift 文件）：HDT 的希瓦娜 / 潮汐之池学徒在自身 TRIGGER 时按实体 ID 回查父法术，分支可达；HSTracker 也有自身触发、直接父法术及三张上限的处理。这些旁证不能替代缺失的本机正样本，也不自动定义反制或持有期边界。Firestone 只为四张 TID 牌和 TIME_213 提供学派候选高亮，选择器含“生成该学派法术”等启发式，不能转用为实际持有进度。HDT / HSTracker 的 BE_012 只返回克苏恩技能关联，源码注释仍写两张暗影，不能覆盖 build 256589 的一张卡文。原始标签存储和整局学派集合均不证明逐手牌完成状态。固定源码 `hdt-ArchmageAntonidasCode.cs` 是旧 CORE 安东尼达斯的火球关联，不能当作 SW_113 实现依据。逐卡结论、固定链接、代码行号与各快照的逐文件 SHA-256 清单只在维护者本机；Firestone 外部原生转换插件仍是未核查边界。

**当前口径**：Held3 只累计同实体当前持有期中已确认成功的施法。延迟发布的 PLAY 记录携带该次新入手和手牌身份变化，支持按每张牌的实际取得时机过滤。HDT 从自身 TRIGGER 回查父法术，仍可用于确认动作归属。当前我方手牌分区已有逐实体行，游戏内内存悬停取得实体时会附带场次、阵营与实体编号，后端详情按这三项校验。可见入口的同名实例及完整提示仍待真机验收。现有 SCRIPT_DATA_NUM_1/2 字典会删除非正值，权威零与缺证的区分仍待核对。已有 POWERED_UP 的逐卡接线，持有学派的通用状态继续等待证据。

**未决及所需证据**：现版 Held3 自身 TRIGGER 的实盘，需覆盖施法前已持有、施法中抽入或离手、嵌套触发和被反制法术。另需持有学派进度的权威状态、SW_113 的实际窗口及可靠实体身份的可见展示。待测场景包括下列各项。

- 施法前已经持有、施法中抽入、施法中离手、嵌套触发及被反制法术，须以目标卡实际触发证据决定是否计入。
- 同名两实例的独立持有期、上限三张与无上限、回手 / 变形 / 重连 / 回溯后的历史恢复。
- 同学派重复与两种不同学派、未知学派、权威零 / 缺失 / 晚到状态、对手未知身份边界。
- SW_113 当前己方回合是否进入窗口、对手回合、多次同回合火焰、未施法回合、回溯及新局重置，均先核实规则再断言。
- 正式可见入口中的双语更新 / 清除，同名实例不得串用；不以隐藏手牌组件的单元断言代替展示验收。

**关联 B 编号**：—

## Q8 候选池遗漏（R15）

**状态**：部分验收

**问题**：固定 HDT 源码里有大量生成 / 发现池来源没有在本项目登记，部分上游实现只是近似。

**已证实事实**：

- HDT 源码库存覆盖 1,089 个文件中的 1,252 个 GetCardId 类，限定 7,156 个构筑收藏身份及静态 token 闭包，并扣除现有 genPool / poolRules / oracles / deckAffect 登记；登记缺口只是审阅入口，不等于同数量的功能缺陷。
- 审阅与决策资料（只在维护者本机）：简单池审阅 122 项、49 个基类（含逐卡 build 256589 卡文、实际类体、基类过滤谓词、固定提交链接 / 行号 / SHA），自定义池审阅 51 项，另有简单池实施决定、语义样例（52 个形状分组、36 张样例卡附 HSJSON / CardDefs 属性及源摘要）与官方更正清单。
- BOT_087 和 ICC_811 仅取对手职业。CAP_405t6 在同 build HSJSON 与 CardDefs 均为召唤三只 2 费随从。END_036 米罗克的战吼只发现各职业的回溯牌，TIME_035 时间机器的亡语可以获得中立回溯牌。TOY_830 已移除无依据的巨型排除。[米罗克和时间机器的规则与候选](firestone-parity-checklist.md#米罗克的战吼和时间机器的亡语)
- 官方依据：[28.0.2 补丁原帖](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446/1)明确净化龙巢不再发现 Rheastrasza，许愿井可以生成巨型随从，而 Glaciate / Azerite Ox 不得直接召唤巨型；[37.0 官方补丁](https://hearthstone.blizzard.com/en-gb/news/24301454/37-0-patch-notes)给出 Beast Speaker Taka 的单卡巨型禁配依据；AT_018 / WON_063、AV_107、TTN_429t3 分别按 28.2、28.0.2、27.0.2 官方补丁补全普通召唤的巨型禁配；[ClayByte 的官方答疑](https://www.reddit.com/r/hearthstone/comments/1whw4cv/comment/pa8rflm/)确认新版古神沿用泰坦的生成限制，build 256589 的 BE_009 / BE_013 / BE_017 / BE_784 各有 OLD_GOD=1（4754）却没有 TITAN 标签。
- 发现职业回退：固定 HDT `DiscoverPoolCard.cs` 的 FallbackClass / GetBasePool 在当前职业合法基础池为空时，尝试来源卡的唯一非中立职业。
- 小朋友 `JAIL_458t4`（英雄攻击后随机获取一张战吼随从，其费用减 2）的职业范围：本机 `11_05` 日志里，牧师（`HERO_09aa`）从萨满对手处复制来这把武器，触发后拿到猎人 / 圣骑士双职业随从 `END_013`（第 442239 行触发，第 442242 行创建，第 442298 行费用 3 → 1）。它既不是玩家职业，也不是中立，否定 HDT 的“玩家职业加中立”，与卡文一致；按“实战优先”登记为任意职业的战吼随从池，泰坦 / Fabled 等通用随机生成限制照常。一个样本不能证明池里含所有职业的全部战吼随从，所以不放宽通用限制。

**当前口径**：共补 172 个来源（117 个简单池 / 分支 / 回溯池、51 个自定义 / 符文池、4 个官方召唤禁配来源），当时手工登记 341 条（现值以 `crates/hm-core/src/rules/mod.rs` 里 `repo_rules_load_clean` 的断言为准）；机制补充含 16 个 PALADIN_AURA、4 个 OLD_GOD；32 个分支标签双语，条件标签只说明适用条件、不代表已满足。WW_824t 单独排除 WW_824 及其复刻身份，WW_415 保留巨型获得池；明确泰坦来源 WW_001t24 绕过普通禁泰坦条件，但不放开普通池或三符文牌；TLC_830 任务奖励及 DRG_270 升级法术保留固定关联数据。职业回退只在空池时借唯一来源职业（例如法师持有 CFM_313 时获得萨满过载候选），多职业 / 中立来源、明确指定职业、对手职业、随机生成和未知当前职业都不借此改池。本批验收的原生候选 SHA-256 为 `27de6f69ef55168204382222e2b91baff83a8c689d41ed1162b42ac78f7168c0`，主收据只在维护者本机（摘要见证据索引 CS-R15）。

**巨型（Colossal）禁配口径**（2026-11-07 复审 H-132 收口，原先只记在简单池实施决定的 33 条 “Creates a new generated minion directly on the battlefield” 里，没进本文件）：随机 / 发现结果**直接上场**的随从池默认排除巨型，逐卡例外见下文，写 `randomToBoard: true`——召唤随机随从、召唤 N 费随从、填满战场、发现后召唤 / 孵化（`DRG_086` 多彩龙卵的孵化、`AV_107` 冰川急冻、`UNG_854` 琥口脱险等）、场上变形成随机或相邻费用的随从（进化 / 退化、`ULD_172` 鱼人之灾祸、`MIS_701` 恋旧风潮）都算，收藏源与过去源同口径（`TIME_052` 琥珀守卫、`ETC_349` 过气明星、`TIME_711` 闪回、`MIS_701` 这 4 条过去池的 13 张巨型传说随之不列）。生成到手牌 / 牌库、在手牌 / 牌库里变形的不受限（`WW_415` 许愿井、`DRG_092`、`EDR_493`、`OG_123`、`SW_078`、`WON_026` / `WON_039` / `WON_077`、`TTN_485`），牌库 / 手牌 / 墓地等对局内来源召唤的就是那张牌、也不裁。依据：[28.0.2 补丁](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446/1)同一批修了两条——“Fixed a bug where Colossal minions couldn't be created by Wishing Well”（进手可以）与 “Fixed a bug where Glaciate and Azerite Ox could summon Colossal minions directly into play”（直接上场不行），27.0.2 / 28.2 又分别给 `TTN_429t3`、`AT_018` / `WON_063` 补同样的修正，说明“直接上场不出巨型”是设计意图、个别卡出巨型是 bug；HDT 的 `FilterGenerationPool` 对所有生成（含进手）排除巨型，与许愿井那条官方修正相悖，不照抄；Firestone 公开源码 16.12.8（`0a30f066`）的 `doesSummonInPlay` 名单只是手工枚举（漏了 `MIS_701`，却把进手的 `FIR_900` / `DINO_434` / `MIS_705` 也列进去）；本机 19.3.2 安装包已改为按卡实现声明 `summonInPlay`（`fetid-devourer-t*`、`mister-clocksworth`、`twilight-influence`、`conflux-future` 等 10 张声明 true）——两版都不作依据，按官方补丁说明定。`TOY_830` 玩具医生斯缔修只召唤发现到的 5 费那只，维持上文“无依据巨型排除已移除”的裁定不动（守卫的卡文判据不把它算作上场类）。守卫：`hm-golden tests/rule_tables.rs::summon_into_play_pools_exclude_colossal` 按卡文认出上场类随从池、缺禁配即红，不上场的例外要附理由登进 `COLOSSAL_GUARD_EXCEPTIONS`；`cargo xtask build-genpool` 对 “Summon … random” 与 “Discover …. Summon it” 子句自动写禁配。生成段原有 93 条上场类规则（`SCH_711` 魔药始祖龙、`DAL_553` 恶狼大法师、`WW_427` 夕阳漫射等）此前都漏了禁配，这次一并补上。

**逐卡例外（2026-11-11）**：扎罗格的王冠 `VAC_702t` 先发现，再召唤两份复制。Firestone 256589 的发现归档有 10 张满足其牌面的可收藏巨型传说，共 194 次。由此允许王冠的巨型候选，并在 `COLOSSAL_GUARD_EXCEPTIONS` 单列。原有单卡和普通直接召唤的禁配继续生效。狂野候选与 Firestone 仍差乐队经理精英牛头人酋长 `ETC_080`、克罗斯·龙蹄 `DRG_099`。两张都带 `DONT_PICK_FROM_SUBSETS`。前者在同一归档里有 11 次观测，仍缺可按实体确认的原始日志，按 Q25 保持禁配。[逐卡候选记录](firestone-parity-checklist.md#跨职业发现与巨型候选)

**逐卡例外（2026-12-03）**　充能召唤 `SW_035` 的构筑发现汇总记录猎潮者耐普图隆 `TID_712` 出选 22 次、实选 18 次。相关卡面和机制在 256589、258741 一致。该来源按观察到的费用档保留有资格的巨型，并入规则守卫的逐卡例外。37.2 仍待能关联实选与召唤的原局。 [卡号、历史原片与四模式复验](firestone-parity-checklist.md#充能召唤的过载档位和巨型候选)

英雄欢迎仪式 `DINO_424` 的巨型禁配有 35.6 明确的单卡依据。Firestone `256589` 汇总仍记有克洛玛图斯、沃坎诺斯和希奈丝特拉的出选及实选，汇总缺逐局构建和结算实体。`258741` 双语四模式各 44 组验证沿用巨型禁配。`240818` 标准原件确认实选后生成新实体，纳拉雷克斯，龙群先锋以 10/10 入场。 [暴雪 35.6 说明](https://news.blizzard.com/en-us/article/24276665/35-6-patch-notes) · [原局及候选回执](firestone-parity-checklist.md#英雄欢迎仪式的巨型禁配和实际召唤)

**卡牌类型口径**（2026-11-08 复审 H-168 收口）：卡文只写“牌”（card）的生成 / 发现池**不限卡牌类型**——地标、英雄牌只要满足同样的职业 / 费用 / 机制条件就是候选。此前生成器对只写“牌”的子句缺省补 `types: [MINION, SPELL, WEAPON]`，`genPool.json` 里 68 条池因此把地标 / 英雄牌排在候选外（U-7 方向的错：候选少列比多列更糟）：生成段 46 条“随机 / 发现一张 X 牌”（子弹上膛 `AT_061` / `WON_023`、十字军统领 `AT_118`、黑市摊贩 `LOE_023` / `WON_096`、污手街情报员 `CFM_321` / `WON_331` 等三职业牌、窃取 `EX1_182` / 吹嘘海盗 `KAR_069` 的其他职业牌、闪狐 `GIL_827` / 幽暗城商贩 `OG_330` 的对手职业牌、矮人考古学家 `ULD_309` 的“发现一张牌”等）与手写段 22 条牌库来源（`source: deck` / `oppDeck`：追踪术 `DS1_184`、思维窃取 `EX1_339`、达卡莱幻术师 `TRL_527`、波涛形塑 `TIME_701` 等），这次全部去掉 `types`，其余字段不动；秘制配料 `JAIL_201` / `JAIL_201b` 此前已按同一口径放开。依据：

- Firestone 19.3.2 的候选基池（`libs/game-state/src/lib/related-cards/dynamic-pools.ts` 的 `getBaseCards` / `filterCards`）不按卡牌类型过滤——只剔除泰坦、上古之神、传奇故事、禁用名单、任务与三符文牌，再按赛制 / 模式合法、竞技场禁用、召唤类去巨型、起始牌库闸过滤；只有卡模块显式写 `hasCorrectType(c, CardType.X)` 才限类型。各卡模块调用的 `libs/game-state/src/lib/services/cards/utils.ts` 里的 `filterCards` 只是薄包装，不加任何过滤。
- 68 张里 Firestone 有专门模块的 40 张（`libs/game-state/src/lib/services/cards/` 下的 `lock-and-load.ts`、`dark-peddler.ts`、`grimestreet-informant.ts`、`kabal-courier.ts`、`lotus-agents.ts`、`swashburglar.ts`、`blink-fox.ts`、`undercity-huckster.ts`、`dwarven-archaeologist.ts`、`thoughtsteal.ts` 等），谓词只有 `hasCorrectClass` / `canBeDiscoveredByClass` / `fromAnotherClass`（职业）、`hasCost`（费用）、`hasMechanic`（流放 / 亡语 / 连击 / 快枪）、`entityPool(对手牌库)`（原样列出），一处 `hasCorrectType` 都没有。
- 没有专门模块的 13 张（`AT_118`、`DAL_736`、`EX1_182`、`GIL_696`、`LOE_029`、`MIS_708`、`OG_072`、`TLC_460`、`TRL_096`、`ULD_188`、`ULD_231`、`UNG_922`、`YOD_025`）：Firestone 19.3.2 `services/cards/` 下没有该卡模块（只在 `gift-creators.ts` / `card-tutors.ts` 名单或静态衍生表里，这两份名单都不建池），公共基池本身含地标 / 英雄牌，卡文都只写“牌”、没有一张写“随从 / 法术 / 武器”，按 Q14“卡面没写限定词就正常抽取”不限类型（线程 C 2026-11-08 03:17 裁定，用户可推翻；不走“两边都查不到就整条不出”，否则是把现有候选池撤掉的功能倒退）。
- 牌库来源的 22 条：池就是真实牌库内容，牌库里有地标 / 英雄牌时它们必然可被选中，`types` 没有任何依据。

生成器（`cargo xtask build-genpool`）改为：子句只写“牌”时不写 `types`，写明“随从 / 法术 / 武器 / 地标”的照旧限类型，“发现一张牌”这类理解完了就是空过滤器（本职业或中立的任意牌）、不再当没理解跳过。守卫：`crates/hm-core/tests/l12_rules_data.rs` 锁这 68 条（加 `JAIL_201` / `JAIL_201b`）不限类型，`xtask/src/tasks/build_genpool.rs` 的单测锁生成器口径。交织的命运 `TIME_432` 的两个牌库分支（我方 / 对手牌库，Firestone `intertwined-fate.ts` 用 `knownDeckCardIds` 原样列牌库、无类型谓词）是同一个错，现已随 D-60 / H-176（`3bc63814`）去掉这两支的类型限制，`DynamicRelatedBranchVM` 带逐支未知数，界面按支显示。只有能确定成员资格和数量的隐藏牌才显示背面与张数；身份仍不泄露，不确定的部分不伪造卡名。

**2026-11-07 复核**（审阅报告只在维护者本机）：

- 职业回退的判空阶段与 HDT 不同，但按现有数据逐例等价：对生成池里 171 个可能回退的单职业来源，在标准、狂野、经典、过去四种口径下逐个职业算（5,263 组），结果没有一次不同，两边都借职业的 491 组。只有“当前职业的池子里每张牌都被普通生成限制或起始牌库闸去掉”时才会不同，那时 HDT 的顺序会给出它自己说游戏不会给的空发现，所以不改成 HDT 的顺序。
- 判空以外的范围差异：沉没的卷轴 `TSC_772t` 卡文写“你职业的”，不借职业；拾荒清道夫 `TLC_461` 会借，但借来的法师 0 费池在标准下也是空的，目前看不出差异；当前职业未知时整块不出。
- 相对费用与历史来源池共审 214 条（生成池 179、墓地池 25、预言池 10）：魔导师晨拥 `AV_200` 改为只列有派系的法术，维伦 `GDB_131` 改为只列有战吼或亡语的德莱尼；克罗米 `TIME_103` 我方改走抽牌池，只列牌库里还有、且本局打出过同名的牌（新键 `playedThisGame`）；对手的牌库通常拿不全，对手侧照旧列对手本局打出过的牌（剥前缀去重），标题“本局已打出”，不叫抽牌池（线程 C 2026-11-07 代定，用户可推翻）；两侧打出记录有缺口时都整块不出；HDT 写错、本项目合卡文的 7 处不改（例如开赛集结 `YOP_009` 按费用、沙德沃克 `GIL_820` 排除自身）；扭曲的织网蛛 `EDR_540` 按 Q14 的裁定排除同名复制，不改。
- 雷斯·范盖斯特 `CAP_806`、瓦洛 `EDR_487`、吉姆·雷诺 `SC_400` / 雷神 `SC_414`：消费侧按 A1-11 五个实体标签现算。复生只记开局后的 `HAS_BEEN_REBORN` 正值、**按实体 ID 记账（不同实体即使同名也各自计入并可同时被复活）**，变形或进 `SETASIDE` / `REMOVEDFROMGAME` 清掉；瓦洛我方列进手之后的黑暗之赐法术（同一项两次列两次），对手侧用附魔上的 `TAG_SCRIPT_DATA_NUM_6` 还原原卡，还原不了任何一件就整块不出；星舰看 `LAUNCHPAD` 1 → 0，部件取当时 `PARENT_CARD` 指向它的 `STARSHIP_PIECE`，被偷走仍算原主人，发射时挂着的部件有一件卡号未知就整块不出（A3-9 / H-150）。打出记录有缺口时三张都整块不出。

鲁莽试验 `BOT_254` 已按暴雪 22.6 修复后的规则读取当前持续与临时法伤。127581 普通竞技场保留临时 +2 时实际召唤的两张 2 费随从。258741 双语四模式受控回放按公告核对现版候选。37.2 同次临时法伤与具名召唤待原件。 [版本分界和生产回放](firestone-parity-checklist.md#鲁莽试验的临时与持续法伤)

发现时刻 `TOY_700t` 接入 258741 的德鲁伊法术、德鲁伊随从和中立随从候选。已用同次正向支付和缺少支付证据的对照验证候选上限，暗牌亮出后采用实际费用。37.2 的实际出选与实选待原件。 [两侧费用与回放](firestone-parity-checklist.md#发现时刻的可用法力)

**其他未决证据。** `JAIL_986` 仍需当前可用牌样本。驯服宠物 `MEND_300`、迁徙的雷象 `MEND_303`、自由漫步 `MEND_307` 的悬停池按当前伙伴费用加偏移实现（见 Q17 第十二轮），`CATAFX_TamePet_Reveal_*` 的实际形态待核。`TRL_065`、`SW_044`、`RLK_608` 暂按成功施放记录，克罗米两侧按打出记录，反制是否计入仍待原始对局。

克罗米对手侧的「本局已打出」用于查看公开历史。对手实际经克罗米亡语从牌库抽到暗牌时，手牌详情保存抽取当时的候选。这个候选在牌库可完整核对时取仍在库的交集，在出牌历史有缺口时省略。 [现版回放与原局证据](firestone-parity-checklist.md#克罗米的已用牌副本与亡语抽牌)

慌乱的造假者 `JAIL_986` 补上了对手公开战吼入手的候选。258741 双语标准回放确认按这次实际支付后的剩余法力冻结，并保留临时标签和晚揭示。缺少支付或来源冲突时保持未知，37.2 具名结算仍待原件。 [生成费用、回放与实盘缺口](firestone-parity-checklist.md#慌乱的造假者的实付与临时法术)

**关联 B 编号**：—

## Q9 运行时费用池（R16）

**状态**：部分验收

**问题**：一批候选池依赖运行时状态（剩余法力、攻击力、护甲、尸体、手牌数、相对费用、升级次数等），上游实现有不少近似。

**已证实事实**：

- 固定 HDT 的 RelativeCostPoolCard / StateValuePoolCard 两个公共基类及 67 个实际来源（含继承变体），源摘要全部匹配；来源审阅、独立复核（含 14 个独立边界和固定 HSJSON 卡牌属性）与覆盖台账只在维护者本机。
- [32.2 官方规则](https://hearthstone.blizzard.com/en-us/news/24198086)：原费用不超过 10 时进化最多到 10，原费用大于 10 时保留该费用；退化缺档向更低费用寻找。固定 build 的狂野卡库有 13 费 AV_265、没有 14 费收藏随从，不能把补丁中“15 → 12”的例子硬编码。
- 不可照抄的上游近似：精确状态费用不存在时夹到邻费 / 回退全池；按 cardId 取首张同名手牌；任意随从目标却只取友方；DEEP_999t5 漏排实际自身实体；BT_106 把相邻目标当作全部友方；三次退化弹只取初始减一；JAIL_EVENT_102 不考虑满场而固定添加两份 2 费目标。
- MEND_502 的升级费用来自固定 HDT `LeylineEffectIncreaseCounter` 的数值标签 4288（实际 CONTROLLER 归属，明确跳过零值），4283 只增加触发次数；6 个脚本候选 JAIL_732 / JAIL_200 / MEND_100t / YOG_514 / SW_035 / EDR_445pt3 的原始 CardDefs 均含单个 `@-Cost` 和 `TAG_SCRIPT_DATA_NUM_1`，其中 MEND_100t 另有固定 HDT 类明确该字段表示当前法术费用。
- 污染厨房 `JAIL_200` 补齐数值标签和同侧攻击推算。36.6.3 起，完整攻击记录按基础 2 费加攻击次数计算，上限 10。插入对手同名牌的脚本数值未影响己方候选。37.2 同次具名召唤待补。 [版本、依据与验证](firestone-parity-checklist.md#污染厨房的基础费用与英雄攻击)
- 其余五张在 258741 均按各自实体的数字 `2` 或具名 `TAG_SCRIPT_DATA_NUM_1` 读取费用档，翡翠传送门也可从同侧已知牌库查询。双语四模式 48 组通过，旧版触须、传送门与花苞原局只用于核对字段或既有行为。五张牌的当版实际结算仍待取证。 [回放和版本依据](firestone-parity-checklist.md#五张脚本费用牌的实体与档位)
- 充能召唤的 8 费档已找到 2023 年幻变原片，三个选项与风领主奥拉基尔实际入场可核。258741 再用 1／4／7／8／9／10 费六档复验，当前费用仍取对应实体标签。 [双语状态与现场证据](firestone-parity-checklist.md#充能召唤的过载档位和巨型候选)
- 手牌费用口径：[群星排列重复施放的 4 → 基础 7 / 当前 4 → 基础 7](https://us.forums.blizzard.com/en/hearthstone/t/the-stars-align-and-starlight-reactor-potential-bug/137294)；塑能师的[洛欧塞布高费用报告](https://us.forums.blizzard.com/en/hearthstone/t/energy-shaper-doesnt-work-properly-with-loatheb-effect/140364)含相互冲突的解释。DMF_108 有[玩家第一手试验](https://www.reddit.com/r/hearthstone/comments/jwjxon/)：2020 年减为 3 费的火球术经愚人套牌变成基础 6 费法术；[2021 年玩家实战策略](https://www.reddit.com/r/CompetitiveHS/comments/mjy81k/the_meta_is_warped_around_paladin_not_mage/)也记录了先减费再变形的费用桶差异。这些是历史证据，不是当前构建真机验收，也不证明高费缺档的通用回退。
- 零状态冲突：Firestone 的凉心农场规则排除零残骸手动使用，HDT 的算术池却包含零费；现有 CardDefs / HSJSON 没有 PlayRequirement 数据。
- 场上费用与数值解析：原解析器只发布 HAND 的独立 COST 变化，PLAY 没有对应出口，变形 Reveal 还会清除旧费用。原始日志案例清单只在维护者本机：费用事件 7 个，覆盖 FULL / CHANGE / 独立标签、手牌折扣转场、缺失 / 零 / 负值及武器；数值解析 8 类情境、6 个共享数值，含有效→非法→恢复、定义块 / 独立标签及分批时序。
- 星辰排列 `TTN_485`（把手牌中的随从变形为费用多 3 点的随从）在本机 `11_05` 日志里打出过两次：第 298670 行那次，实体 266 `TLC_811` 印刷 3 费、当前被降到 0 费，变形结果是 3 费的 `TIME_037`，按当前费用加 3、不是印刷费用加 3，同次另外 4 张当前费用等于印刷费用的随从也都加 3；第 323433 行那次，两张 10 费随从变形后仍是 10 费，7 费的 `JAIL_430` 变成 10 费，与 32.2 官方规则“原费用不超过 10 时最多到 10”一致。据此把规则里的 `maxInputCost: 7` 改为 `evolve: true`（8 费以上的输入不再整块不出），随 `179d24a8` 入库。

**当前口径**：67 个来源中 66 个有条件规则，逐项对应中央回归的行号（对照表只在维护者本机）；当时手工规则总数 404（现值以 `repo_rules_load_clean` 的断言为准）。只读取已观测的状态：`HeroVitals` 的默认 armor=0 与 `Counts` 的默认手牌零值都不算已观测，无武器与未观测武器分开，畸形或溢出的数值使观测失效；PLAY / DECK 只采用实际 COST；未来施法、死亡及攻击触发只预览当前来源，并标明“按当前状态预览”。JAIL_313 / BE_009t3、六个未来法术触发来源和 LOOT_539 要求完整实际费用与印刷费用相等才展开；LOOT_539 分为“揭示的法术”与“召唤的随从”两个分支。零残骸保持未知。MEND_502 只在 4288 收到实际正值时交给 `6 + n` 的费用规则，缺失 / 零值不擅自推出 6 费；定义块只延迟本次收到的标签，控制者齐全后发出，后续 SHOW 若没有新标签，不重播旧实体的过期累计值；该状态随动作检查点回滚、新局清空，离场重连等待完整日志标签重建，不从缺失快照补零。本批验收的原生候选 SHA-256 为 `49818b018a5858a4fda6cbd75e5d3d614e5436ebb8bd742734e31967fe85f3c6`，主收据只在维护者本机（摘要见证据索引 CS-R16）。

**未决及所需证据**：旧 Firestone 源码快照给 `DEEP_003` 固定 2 费，19.5.8 的实际回调已改成固定 1 费。历史狂野录像显示加成后造成 4 点并召出 4 费地狱公爵，另一次 1 点全扣护甲也召出了随从。HDT 以玩家与单卡法强计算，HearthMate 缺少单卡法强的可靠观测。37.2 仍待同次核对修正伤害、实际减免和具名产物。当前已观察的产物照常显示，候选费用保持未知。 [原片、版本和生产回放](firestone-parity-checklist.md#磷光射击的法强与召唤费用)

零残骸能否手动使用需要触发施放证据。除 `TTN_485` 外，减费或变形后的费用桶没有当前构建的实测。`RLK_545`、`BE_009t3`、`JAIL_313`、`DMF_108`、`ULD_304` 在 6 份本机日志里零出牌，`RLK_545` 措辞虽与 `TTN_485` 相同也不类推。英雄护甲“未观测”是否等于 0 见 Q18。

**关联 B 编号**：—

## Q10 过去系列候选池（R17）

**状态**：部分验收

**问题**：“来自过去”的生成需要明确合法系列、版本和去重顺序，上游实现互相矛盾。

**已证实事实**：

- 固定 HDT 的 23 个 `FromThePastPoolCard` 来源、基类和通用生成过滤器已逐个清点（清单只在维护者本机）。HDT 基类只用 WildOnlySets，四个 ICardGenerator 路径却还允许 ClassicOnlySets；固定数据中的 HERO_04ay 是 collectible=true 的英雄皮肤，必须先排除非可生成系列。
- 版本差异：EX1_323 / CORE_EX1_323 是 8 费英雄，VAN_EX1_323 是 9 费随从；EX1_606 与 VAN_EX1_606 分别是 2 / 3 费。过去系列条件要在 CORE 优先去重前生效。TIME_861 随机法术的 GetCardPool 与 ICardGenerator 职业限制不一致。
- 旧核心影子数据：Firestone 固定依赖 3.0.167 的合法系列明确排除旧核心影子数据；HDT 的 1810 旧别名经未映射空字符串误混入。654 条旧核心记录中 652 条有现行退环境 / LEGACY 同名对应，诈死的旧英文临时名称另有 LOOT_204；唯一只有当前 CORE 对应的 LEG_RLK_067 是死亡骑士武器，不匹配这 23 个来源。

**当前口径**：独立的 Past 来源，build 256589 的 38 个明确过去系列，先筛系列与卡面条件再去重；当前对局的 Standard / Wild 格式不裁掉过去卡；未知构建返回未知。23 条规则：TIME_861 随机法术和 WW_428 任意元素跨职业；GDB_857 按当前职业 / 中立；VAC_336 排除五张迦拉克隆及英雄皮肤；CATA_EVENT_000 仅指定巨型机制，不撤销其他通用生成限制；直接上场的 4 条（`TIME_052` 琥珀守卫、`ETC_349` 过气明星、`TIME_711` 闪回召唤，`MIS_701` 恋旧风潮场上变形）按 Q8 的巨型禁配口径写 `randomToBoard: true`，过去系列的 13 张巨型传说不列为候选（2026-11-07 复审 H-132；HDT 同样排除，Firestone 公开源码 16.12.8（`0a30f066`）的 `doesSummonInPlay` 名单只列了 `TIME_711`、漏了 `MIS_701`，本机 19.3.2 改为按卡实现声明 `summonInPlay`；按官方 28.0.2 “直接上场不出巨型”定，不照 Firestone）。过去来源奥秘只按实际奥秘 CLASS 缩小范围，缺 CLASS 时不借当前英雄职业；版本不可确认时隐藏无法可靠计算的候选，保留已观测数量和已知奥秘。旧核心的过期费用、种族、稀有度不作为有效候选卡面。本批验收的原生候选 SHA-256 为 `e77ba2a5f6afec2c7b3e214be17b8cab363b16a19ffd2a506ec0139b559174dc`（摘要与验收过程见证据索引 CS-R17）。

已知边界（2026-11-07 收口）：

- 旧核心影子记录里的死亡骑士武器 `LEG_RLK_067`（唯一同名的非隐藏记录是当前标准的 `RLK_067`）：现行 23 个过去来源里只有 `MIS_700` 会生成武器，而且只要圣骑士武器，所以当前没有来源会生成它。以后新增会生成过去武器的来源时再审。依据只在维护者本机（摘要见证据索引 CS-R17）。
- 未来构建：过去系列只登记到 build 256589，新构建下过去系列池返回未知；只是估计为 256589 的卡表（按 `latest/` 别名下载、补充事实继承或未知的卡表，以及 meta 没有正文证明的缓存）也返回未知，只有卡表确定就是该 build（随包快照、按 build 目录下载、meta 证明正文）才给（H-103）；补丁日按 [`docs/rust/03-补丁日与规则维护.md`](rust/03-补丁日与规则维护.md) 更新 `PAST_SETS_256589` 等维护点。这属于补丁日维护，不是待证事实。

**未决及所需证据**：Firestone 服务端卡表及奥秘配置归一不可获取，其 exact-ID 减集不能证明要排除所有标准同名旧版。本机日志的实战统计与裁定见 Q26。

**关联 B 编号**：—

## Q11 变体候选与固定职业奥秘（R18）

**状态**：已验收

**问题**：锻造 / 迷你 / 巨型 / 腐蚀 / 升级 / 双生 / 碎裂身份缺少动态规则；固定职业奥秘在 CLASS 缺失时误用施法者职业。

**已证实事实**：证据固定为 HSJSON / CardDefs build 256589、HDT `2698623dc0e91491671a614ae176f9db68831aa7` 及 Firestone `0a30f066eb77a417637d95cec86444456f607ba1`。逐身份卡文、30 个源文件哈希、上游实现范围与实施记录只在维护者本机。Firestone 旧版 `sweetened-snowflurry.ts` 的 SECRET 限制与固定卡文及 HDT 的 FrostSpellPool 冲突，不采用，只把其双身份登记视为身份旁证。

**当前口径**：

- 9 个生成 / 复活变体：`TTN_039t`、`TTN_076t`、`TOY_307t`、`DAL_141ts`、`TTN_855`、`MIS_006t`、`CATA_488t2`、`JAIL_879t`、`TTN_302t`。逐个显式登记，不按静态父子关系自动继承；`TTN_855` 才是锻造版；`MIS_006t` 必须额外排除原型 `MIS_006`。数量、结果减费、身材修改不改变候选身份条件。
- 12 个抽牌身份：奇亚幼龙原卡 / 迷你 / 抽牌选项、活体种子三级、洞察原卡 / 腐蚀版、植树造林升级版及两个窄化选项、补给线抽牌半张。仅法伤的 `TOY_801b` 不登记抽牌；`CATA_820t2` 只列受增益的手牌随从，原卡 `CATA_820` 分开列牌库和手牌随从。
- `DAL_141` / `DAL_141ts` 固定圣骑士奥秘：日志未给奥秘 CLASS 时不套用英雄职业；已知 CLASS 与固定职业取交集。保留既有过去来源奥秘及未知池的行为。
- 已集中验证独立卡库正负事实、双侧墓地、抽牌分支窄化与手牌 / 牌库区分、跨职业及未知英雄奥秘、原生详情 IPC 与真实日志回放。本批只验收上述明确候选和奥秘职业功能，全卡 / 全结算目标继续；主收据只在维护者本机（摘要见证据索引 CS-R18）。

**未决及所需证据**：无。

**关联 B 编号**：—

## Q12 施放历史与目标（R19）

**状态**：部分验收

**问题**：克拉格瓦使用上一己方回合的成功施放历史；暗脉女勋爵本体使用最后成功施放的暗影法术；女伯爵莉亚德琳和话痨鹦鹉需要当次施法目标的归属。目标可能晚于 ZONE，应在观察时冻结归属，不能等换控 / 死亡后再查。

**已证实事实**：已核对 HDT `2698623dc0e91491671a614ae176f9db68831aa7`、Firestone `0a30f066eb77a417637d95cec86444456f607ba1` 与固定 HSTracker 源码，追到实际事件写入和反制撤销，未把卡名登记当作完整实现；41 个引用区间 / 35 个文件哈希记在维护者本机的审阅清单里。VAC_407 只写“对一个敌人”，上游未证明敌方地标 / 武器等非角色目标的资格；BT_334 明写友方角色，明确排除非角色。

**当前口径**：四族（含 CORE 共 7 个来源）接入逐次成功施法历史：上一己方回合按实际回合交接；目标在观察时冻结类型和归属；晚到的 CARD_TARGET、COUNTER 及其别名参与本次 PLAY 的结果，其中 CARD_TARGET 只在尚无正目标、需要补全时成立，已有正目标后的改写与清零忽略（见 Q12.1）。PLAY 内的共享观测在 BLOCK_END 才确定；截断、缺块尾或中途快照不会把未完成动作视作确定；重连 / 回溯复制历史时深拷贝最终观测，未完成记录保持未知。已知友方非角色不符合 VAC_407，潜在敌方或未知归属的非角色保留未知，不能跳过它后断言旧角色法术为最后一张。JSON 事件不保存块上下文，实际目标链必须通过原始 Power.log 验证。已确认部分已集中验收：四族共 7 个来源与公共成功施法消费链通过后端及原生 IPC，336 份 VM 金标未修改（主收据只在维护者本机，摘要见证据索引 CS-R19）。**重定向 / 影子绑定**已按本机 Firestone 19.3.2 入库（见 Q12.1 / Q12.2 与 [bug.md](../bug.md)）。

**未决及所需证据**：Q12.1 / Q12.2 实现已入库；VAC_407 敌方非角色目标的资格仍缺证据。

**关联 B 编号**：B001、B002

### Q12.1 被重定向的法术按原目标还是实际目标计入？

例如本来指向友方随从的法术被“扰咒术”转到敌方随从后，女伯爵莉亚德琳是否仍会返还；话痨鹦鹉是否应把它认作最近对敌方施放的法术？

**2026-11-08 按 Firestone 19.3.2 定口径（G 解包，公开仓 `0a30f066` 过时不用）**：记 **PLAY 块首次 Target（原目标）**，不跟随后续 `CARD_TARGET` 改写或清零。解析器 `card-played-from-hand-parser.ts` 只在手牌进 PLAY 时读 `parentAction.Target`；`DeckState.updateSpellsPlayedThisMatch` 用该 ID 相对本侧英雄 + 场面分成友方 / 敌方列表；莉亚德琳吃友方列表全部，话痨鹦鹉吃敌方列表最后一张；被反制的不进列表。束里没有按 `CARD_TARGET` 回写这两份列表的解析器。实现已入库：方案甲 keep_fill，见 [bug.md B001](../bug.md#b001-法术重定向后的历史目标归属)。

**2026-11-09**：扰咒术原始日志已到：本机 `Hearthstone_2026_11_09_00_30_57/Power.log`（不入库）第三局，本机法师打出 `tt_010`，对手 `BRM_007` 夜幕奇袭 PLAY `Target=青玉之灵 id=11`，奥秘 TRIGGER 后 `TAG_CHANGE` 该法术 `CARD_TARGET=194`（扰咒师 `tt_010a`），POWER / `HISTORY_TARGET` 用 194。B001 选定改全局 `note_play_target`（方案甲）；实现已入库。

### Q12.2 暗脉女勋爵影子保存的法术如何从日志核实？

固定 256589 CardDefs 的 `REV_373t` 是独立 2/1 随从，`REV_373e` 附魔写有“含有法术{0}”，但文案不能证明 script tag 保存的是 dbfId、实体 ID 或其他编码。已扫描现存 6 份原始 Power.log、406,219,458 字节 / 3,251,931 行，没有本体、影子或附魔命中。

**2026-11-08 按 Firestone 19.3.2 定口径**：只做本体预览 = 本局 `spellsPlayedThisMatch` 里学派为暗影的最后一张（`lady-darkvein.ts`）；**没有** `REV_373t` / `REV_373e` 模块，也不把本体后来的 lastShadow 抄到已生成的影子上。静态关联只是本体 → 影子衍生。本条收口 = 与 Firestone 对齐：影子不显示绑定法术（U-7）。实现已入库，见 [bug.md B002](../bug.md#b002-暗脉女勋爵影子的法术绑定)。

**2026-11-09 已裁定收口**：金标锁「打出暗影后 `REV_373t` 仍无动态池」+ 注释即可关单，不要求真机悬停。

## Q13 非起始套牌来源与罗曼斯次数（R20）

**状态**：部分验收

**问题**：大法师罗曼斯 `RLK_803`、莱登 `TTN_481`、阿克蒙德 `GDB_128` 需要“不在起始套牌中”的逐实体来源和成功行动历史；罗曼斯每局一次。下分两个小节：Q13.1 是偷牌、变形与归还原控制方时的来源资格，Q13.2 是罗曼斯“每局一次”什么时候算用掉。

**已证实事实**：

- HDT / Firestone 的生产与消费链已逐条核对（记录只在维护者本机）。不能以“卡号不在选中牌表里”判断来源：同名生成复制、原实体回手 / 洗回、偷牌、变形和开局生成牌组必须分开，并在每次成功行动时冻结依据。
- HDT 的 Created 与 Stolen 分开；Firestone 通用来源规则包含偷牌及非锻造变形，但阿克蒙德专门规则省略变形。二者的实现差异不足以证明游戏边界。
- build 256589 与[暴雪 35.0.3 补丁说明](https://hearthstone.blizzard.com/en-us/news/24271854/35-0-3-patch-notes)均明确罗曼斯每局一次。标签 4128 在多张没有这项卡文的牌和未打出的手牌上也出现，不能当作“罗曼斯已用”；一次 PLAY 本身也不足以证明战吼已成功生效。
- 本机炉石日志 `Hearthstone_…/Power.log`（6 份，不入库）没有三张本体的正样本。幸运币按既有口径属于“不在起始套牌”的牌（见本文末“本轮已自行确定”）。

**当前口径**：逐实体来源与成功行动历史已接入候选池（ROADMAP §3.14 的 CS-R20），R20 已在干净 HEAD `c6e6a49a` 上复验通过（2026-11-07）：clippy `-D warnings`、纯换控往返、随从未封口与漏块尾、实体台账上限、中央回归行都已补齐；推迟发出的打出在入队时冻结来源观测（`a6c8fb01`），R20 首次验收的缺陷全部修复。Q13.1 的几种情况保持未知，不虚构标签，也不用未知来源填成肯定结果；Q13.2 已按 U-8 实现（见下）。用户 2026-11-05 回复“暂时没有，继续处理已确认部分”，不等待额外日志。

**未决及所需证据**：Q13.1 需要包含相应情况的本机炉石日志；Q13.2 已实现，待用包含罗曼斯使用前后、回溯、复制战吼的日志验收。R20 的修复与复验已完成，复验报告只在维护者本机（不入库）。

**关联 B 编号**：—

### Q13.1 偷牌、变形与归还原控制方时的来源资格

偷来的起始牌、原起始实体变形后再打出、被偷后又归还原控制方时，这张牌算不算“不在起始套牌中”？HDT 与 Firestone 的处理不一致（见上），现有原件也未记录三类场景下罗曼斯、莱登或阿克蒙德的结算。需要在对手偷走或变形我方起始牌之后，或者牌被归还之后，观察对应来源牌的实际结算。这几种来源资格保持未知。

乌鲁在自己的手牌触发内用同卡号刷新抉择时，继续使用该实体已知的起始或生成来源。宝石鹦鹉生成的乌鲁已在历史原件中核实，`258741` 受控回放中的莱登候选由此补齐。外部同卡号改写和明确的变形命令仍按上面的待证情形处理。 [原局与四模式回归](firestone-parity-checklist.md#乌鲁手牌上的两项抉择)

另有 `210640` 普通竞技场原件证实阿克蒙德实际召唤了五个先前生成并打出的恶魔，生成者可追到恶魔交易及基尔加丹的传送门。HearthMate 现按其当次出牌前的已知历史保存候选，仍独立记录公开的召唤实体。该局结算占满七格，提供的是这两类生成事实及五个实际结果，偷取、外部变形和归还资格仍待专门原局。 [原件与 258741 双语复跑](firestone-parity-checklist.md#阿克蒙德的当次候选与实际召唤)

### Q13.2 罗曼斯“每局一次”什么时候算用掉

**状态**：已裁定

**裁定**（2026-11-06 第二轮细化为 U-8，见 [ROADMAP §4 D16](ROADMAP.md)，细则见 D18）：“每局一次”只在效果真正触发时才算用掉；战吼必须是我方从手牌主动打出，被脏鼠拉上场或被召唤、复活、复制召唤上场都不算；罗曼斯在没有可重施法术时打出、效果为空，也算用掉；适用于所有“每局一次”的卡（含最新扩展的新古神）；确定已用掉才隐藏候选，不加“是否仍可触发”这类说明。

现状：已实现（`722a3211`）。规则表 `data/rules/oncePerGame.json` 登记 build 256589 卡文带“每局一次”的 7 张：罗曼斯 `RLK_803`、哈斯·石酒 `GIFT_01`、摄影师菲兹尔 `ETC_113` 与它洗入牌库的菲兹尔的照片 `ETC_113t`、最新扩展的新古神 `BE_009`、扎里米 `TOY_385`、时空扭曲 `UNG_028t`。随从从手牌打出且没被反制、法术施放完成且没被反制，就记为打出的那一方用掉；核心 / 经典版与原版共用一次。扎里米只在本局已召唤过 8 条其他龙（卡文是“召唤”：打出与被拉上场都算，被反制的没进场不算，复审 H-34）、且这局的打出记录没有缺口时才记；条数不够或记录有缺口都不记，候选照常显示。用掉之后，这一方这张牌的候选与关联不再显示，扎里米也不再拉起龙的计数器；回溯到打出之前会一起撤销记账，新的一局清空。复制战吼不额外记账，因为第一次打出时已经记过。

## 验收约束

- 全卡清点同时覆盖数据库中的卡牌身份、复刻版本和衍生物；“有卡牌资料”不等于“特殊结算已验证”。
- 全卡支持的行为回归分两处放，2026-11-08 起按现状记录、不迁测试：`crates/hm-golden/tests/card_support.rs` 仍是中央回归文件（单文件，上限 128 KiB，即 131,072 B，按去掉 CR 的字节计，见 Q15），使用参数化场景和独立预期，不为每张卡复制一个测试函数，不外移数据或增加格式跳过；各批次的解析器驱动用例按主题分文件放在 `crates/hm-core/tests/`（如 `r12_start_deck.rs`、`secrets_counters.rs`、`dynamic_related.rs`）。128 KiB 是用户 2026-11-06 第二轮裁定的值（[ROADMAP §4 D16](ROADMAP.md) 的 A-Q3）；用户原先只要求单文件并限制大小，没有指定 32 KiB，历史验收中的 32 KiB 与补齐 156 项玩家效果时扩到的 64 KiB 都是当时的自设值。此调整不改变产品 WASM 体积预算。
- 缺日志 / 待裁定项保留为未完成，不以通过通用标签测试宣称全卡验收完成。

## 2026-11-06 批：全卡缺口复核后的新问题（Q14–Q26）

2026-11-06 重新清点了三类对照对象（明细只在维护者本机）：

- HDT `2698623dc0e91491671a614ae176f9db68831aa7` 的 1,252 个关联卡类；
- 66 个构筑计数器；
- 构筑范围内的 112 张奥秘。

构筑范围内仍有 193 个关联卡类没有登记。其中 49 个已被随包的暴雪 children / Firestone 关联数据覆盖，5 个是此前记录的有意保留未知，其余约 139 个按批次补齐。下面 9 项无法从卡文和固定源码直接确定，需要用户裁定；每项都写了建议做法。2026-11-06 第二轮裁定了其中 7 项（Q15、Q17–Q22），Q14、Q16 在第三至第五轮裁定，结论都写在各题的“裁定”一行。按用户 2026-11-06 19:42 的指示，在改代码顺序拍板之前，这些都不改代码。Q23 是 2026-11-07 实施 Q16 扩展时发现的；Q24–Q26 由 Q4、Q10 的剩余点整理而来。这四项已由用户 2026-11-07 第九轮裁定（Q24 未知起始牌库按职业猜测一点由用户另行确认）。

### Q14 “抽一张其他 / 另一个”会不会抽到自己的同名复制？

**状态**：已裁定（第五轮定稿；抽牌池 4 张已随 `410131ba` 提交，绿色拉法姆 `TIME_005t2` 已随 `179d24a8` 提交，待验收）

**裁定**（2026-11-06 第三轮）：本条已被下面的第五轮裁定取代，保留作历史记录。用户原话“需要具体看待，如果牌面写明了不同的xxx（比如始祖龟），则不抽同名复制，否则正常抽取。要列出所有类似话术仔细检查而不是乱下结论一概而言”。即卡面写“不同的 X”的排除同名复制；只写“其他 / 另一个”的只排除这张牌本身，牌库里的同名复制照常算候选。用户举例的始祖龟旅行者 `VAC_518` 原文是“抽一张其他嘲讽随从牌”（Draw another Taunt minion），按这条规则它的同名复制照常算候选，与用户的举例矛盾。C 在第四轮向用户说明了这一点，用户决定等逐卡盘点完成后再定规则。盘点已完成，结论见本题末尾；中英文措辞不一致的 `DAL_052` 已在第五轮裁定，`SCH_259t` 的参照物不是本牌，不受影响。

**裁定**（2026-11-06 第五轮，C 23:17 转达）：用户在第五轮决策包里选乙。决策包的甲是第三轮的字面读法，乙是卡面写“其他 / 另一 / 不同的”一律排除同名复制，所以这次裁定取代了第三轮的读法。这里的编号与下文不同，不要混淆：就下文的三张牌而言，第五轮的乙相当于“未决及所需证据”里的方案甲（排除同名复制）。裁定内容如下：

- 卡面写“其他”“另一”“不同的”（other / another / different）这三种措辞的牌，一律排除同名复制：牌库、手牌、墓地里与本牌卡牌 ID 相同的复制都不算候选。始祖龟旅行者 `VAC_518` 写的是“其他 / another”，按此排除同名复制，结果与用户第三轮的举例一致。
- 卡面没有这类限定词的牌正常抽取，同名复制照常算候选。仓库里有 56 条这样的对局内来源生成池规则（来源是牌库、手牌、墓地、已打出等），现在按缺省排除同名，改为写 `excludeSelf: false`；清单是逐卡盘点的附录 A，见本题末尾。
- 逐卡落地：`VAC_518` 始祖龟旅行者、`YOG_510` 报警安保机器人、`RLK_830` 血肉巨兽（抽牌池），以及 `RLK_217` 天灾幻术师、`REV_015` / `CORE_REV_015` 假面狂欢者（牌库来源的生成池）按排除同名复制登记；`DAL_721` 亡者卡特琳娜、`ETC_532` 倒带、`JAIL_500` 快刀乱斩、`GIL_820` 沙德沃克、`GDB_131` 维伦、`TTN_481` 莱登的现有规则已经排除同名，保持不变；`NX2_026` 邪鳞唤醒师、`VAC_431` 畅游海底、`WW_425` 观星的抽牌池加上排除同名；`DRG_089` 红龙女王阿莱克丝塔萨从全卡池随机生成，照常登记并排除自身。
- `DAL_052` 泥沼变形怪中英文不一致（中文“其他随从”，英文 “different minion”），以英文原文为准，排除同名复制。按第五轮口径，中文的“其他”同样排除同名，两种读法的结果相同。
- 只扣掉悬停的那一张实体（“按实体排除”）等新能力不做。
- 新增通用原则“实战优先”：以后实战证据与卡面字面冲突时，按实战处理，并在本文件写明证据来源；这条原则不限于本题。已有一例：hearthstone.wiki.gg“Shudderwock”（沙德沃克，`GIL_820`）页的 Notes（2026-11-06 检索）写明 “Unlike its card text suggests ("Repeat all other Battlecries"), Shudderwock's Battlecry does not include previous Shudderwock's Battlecries.”，即它不会重复之前沙德沃克的战吼，与排除同名复制一致。

**问题**：下面三张牌的亡语都写着“其他 / 另一个”。牌库里如果还有一张同名复制，它算不算合法候选？这决定了我们把哪些牌列为“可能抽到 / 复制到”的牌。下面的“我们现在”是裁定前（2026-11-06）的状况，现状见“当前口径”。

先说明两边的界面怎么呈现这类牌：

- **HDT**：鼠标停在我方这张牌上（手牌、场上或发现选项）时，HDT 叠加层的我方牌库列表把候选牌那几行点亮，没有文字说明。
- **我们**：鼠标停在这张牌上时，详情弹层多出一个列表区块，列出牌库里剩余的候选牌；同时叠加层牌库列表里对应的行也会高亮。

逐张说明：

1. `VAC_518` 始祖龟旅行者（德鲁伊 3 费 1/5）
   - 卡文：嘲讽。亡语：抽一张其他嘲讽随从牌，其法力值消耗减少（2）点。
   - 我们现在：没有规则。悬停时弹层只有卡图和卡文，牌库列表不高亮。
   - HDT：点亮牌库里所有嘲讽随从，**不点亮**另一张始祖龟旅行者。
2. `YOG_510` 报警安保机器人（圣骑士 4 费 4/3）
   - 卡文：亡语：抽一张其他随从牌，将其攻击力、生命值和法力值消耗变为 5。
   - 我们现在：同上，没有任何关联显示。
   - HDT：点亮牌库里所有随从，**不点亮**另一张报警安保机器人。
3. `RLK_217` 天灾幻术师（潜行者 4 费 4/4）
   - 卡文：亡语：将你牌库中另一个亡语随从的 4/4 复制置入你的手牌，其法力值消耗减少（4）点。（只复制，原牌留在牌库里。）
   - 我们现在：同上。
   - HDT：点亮牌库里所有亡语随从，**不点亮**另一张天灾幻术师。

**对局例子**（以报警安保机器人为例）：你的牌库还剩 4 张：报警安保机器人 ×1、随从 A ×1、随从 B ×1、法术 C ×1。场上的另一张报警安保机器人死亡，亡语触发。

- 方案甲（排除同名复制）：悬停这张牌时，弹层“抽牌池（牌库剩余）”列出随从 A、随从 B 两张，牌库列表点亮这 2 行；报警安保机器人那一行不亮。
- 方案乙（不排除）：列出报警安保机器人、随从 A、随从 B 三张，点亮 3 行。
- 差别只在第二张同名牌：如果游戏实际抽不到它，乙就多列了一个不可能的结果；如果抽得到，甲就漏了一个可能的结果。

**已证实事实**：

- HDT 对三张都按卡牌 ID 排除自身（`card.Id != GetCardId()`）。但 HDT 的牌库列表一行对应一个卡牌 ID，本来就没法只排除某一张实体，所以这个写法不能单独证明游戏规则。
- 三张牌自己都符合各自的条件（嘲讽随从 / 随从 / 亡语随从）。如果“其他”不排除同名复制，就可能出现“抽到 / 复制到同名牌 → 再触发 → 再抽到”的连锁；“其他”的用意很可能是防止这种连锁。
- 旁证（hearthstone.wiki.gg“Alarmed Securitybot”页的 Trivia）：2023 年 11 月官方卡牌库误传过它的早期版本，卡文是“抽一张随从牌”，正式版改成了“抽一张其他随从牌”。亡语触发时这张牌已经不在牌库里，如果“其他”只排除它本身，这次改字不会有任何效果。
- 没有找到能直接证明的实战日志。

**当前口径**：按第五轮口径全部已提交：不碰金标的部分随 `e65f310e`，随金标的 4 张抽牌池随 `410131ba`，绿色拉法姆 `TIME_005t2` 随 `179d24a8`。

- 已符合第五轮口径、不用再改：生成池里按卡牌 ID 排除同名的 `DAL_721`（`CORE_DAL_721` 共用）、`ETC_532`、`JAIL_500`、`GIL_820`、`GDB_131`、`TTN_481`、`GDB_451`、`BE_541`、`EDR_892`、`GDB_468`；抽牌池写了 `excludeSelf: true` 的 `BE_801`（抽牌池的 `excludeSelf` 已随 R21a-2 进入主树）；从全卡池生成并排除自身的 `DRG_089`（已随 R22a 登记）。
- 已登记（`e65f310e`）：`VAC_518`、`YOG_510`、`RLK_830` 为抽牌池并写 `excludeSelf: true`；`RLK_217`、`REV_015`（`CORE_REV_015` 共用）、`DAL_052` 为牌库来源的生成池，按缺省排除同名；`TLC_888` 云端翔龙为手牌来源的生成池（手牌里的元素或龙），按缺省排除同名；`EDR_540` 扭曲的织网蛛（使用“其他的你已经使用过的随从牌”时抽牌）为已打出来源的生成池，列出已使用过的随从，按缺省排除它自己。
- 已修改（`e65f310e`）：`TLC_451` 咒怨之墓“发现另一张牌”去掉了 `excludeSelf: false`，改回排除同名；附录 A 的 56 条改写 `excludeSelf: false`（生成段 19 条用手写覆盖）。
- 已修改（随金标，`410131ba`）：`NX2_026`、`VAC_431`、`WW_425`、`AV_290` 冰血哨塔（“施放另一个法术”，本身就是法术）的抽牌池加 `excludeSelf: true`，金标 `fixtures/golden/rules/pools.json` 里这 4 张的两处同批改。
- `TLC_451`、`AV_290`、`TLC_888` 三张不在 C 转达的落地清单里，但第五轮乙的定义（卡面写“其他 / 另一 / 不同的”就排除同名）覆盖它们，线程 D 按这个定义一并处理，已告知 C。

**未决及所需证据**：只剩验收：全部已提交（抽牌池 4 张随 `410131ba`，绿色拉法姆 `TIME_005t2` 的手牌侧随 Q1–Q13 收口批，其余见下表）。之后在真实对局里核对，例如始祖龟旅行者在牌库里还有第二张时，抽牌池不列同名复制。

**裁定前的选项**（就这三张牌而言，用户第五轮的乙相当于这里的甲）：

- 甲：排除同名复制（与 HDT 一致）。始祖龟旅行者、报警安保机器人显示为“抽牌池（牌库剩余）”；天灾幻术师不抽牌，用现有的“从牌库发现”候选区块，神秘的蛋等“复制牌库中随机一张”的卡现在也用这个标题。
- 乙：不排除，同名复制也列为候选，其余显示同甲。

当时的建议是甲，理由是上面的连锁用意和改字旁证；如用户掌握实战行为，以实战为准。

**逐卡盘点结论**（2026-11-06，HSJSON 256589）：

- 检索范围：构筑范围内的 9545 张牌（7156 张可收集牌加 2389 张关联衍生牌）。中文或英文出现“其他 / 另一 / 不同”等限定词的有 590 张，补充检索（except、不包括、单字“另”、关联范围以外的衍生牌）又找到 3 张，共逐张判定 593 张。
- 落入本题的 40 张（`CORE_` 复刻单独计，合并后是 36 个卡牌身份）：从某处选牌的 32 张（下称主表 A），影响手牌 / 牌库中其他牌的 8 张（下称主表 B）。另有 98 张选牌卡的限定词不指向本牌（几张之间互不相同、修饰职业或类型、“另一张复制”），455 张与选牌无关，都不涉及排除本牌。
- 措辞分布：“不同的” 10 张，“其他 / 另一” 27 张（含“不包括这张牌” 1 张），中英文不一致 2 张（`DAL_052`、`SCH_259t`），点名排除 1 张（`WW_372t` 的“TNT炸药除外”）；没有一张卡同时写两种。始祖龟旅行者 `VAC_518` 的简中是“其他”、英文是 “another”、繁中是“另一個”，只有日文写“自身と異なる”（与自身不同），卡面没有“不同的”。
- 盘点是在第三轮口径下写的，明细里“按裁定”“需改仓库数据”等列按第三轮字面计算。下表按第五轮口径重新归类主表 A 的 32 张：

| 卡 | 措辞 | 第五轮的处理 |
| --- | --- | --- |
| `VAC_518` 始祖龟旅行者、`YOG_510` 报警安保机器人、`RLK_830` 血肉巨兽 | 其他 / 另一 | 新登记抽牌池，排除同名复制（已提交 `e65f310e`） |
| `RLK_217` 天灾幻术师、`REV_015` / `CORE_REV_015` 假面狂欢者 | 另一 | 新登记牌库来源的生成池，排除同名复制（已提交 `e65f310e`） |
| `DAL_052` 泥沼变形怪 | 中文“其他”，英文 “different” | 以英文为准，新登记牌库来源的生成池，排除同名复制（已提交 `e65f310e`） |
| `NX2_026` 邪鳞唤醒师、`VAC_431` 畅游海底、`WW_425` 观星 | 不同的 | 现有抽牌池不排除同名，加上排除同名（已提交 `410131ba`） |
| `DAL_721` / `CORE_DAL_721` 亡者卡特琳娜、`ETC_532` 倒带、`JAIL_500` 快刀乱斩、`GIL_820` 沙德沃克、`GDB_131` 维伦、`TTN_481` 莱登 | 其他 / 另一 | 现有规则已按卡牌 ID 排除同名，保持不变；沙德沃克另有实战证据支持 |
| `GDB_451` 三角测量、`BE_801` 百花齐放、`BE_541` 恩佐斯的密探、`EDR_892` 残暴的魔蝠、`GDB_468` 灵魂唤醒者 | 不同的 | 现有规则已排除同名，保持不变 |
| `DRG_089` 红龙女王阿莱克丝塔萨 | 其他（全卡池） | 全卡池只有卡牌身份，排除自身就是排除同名；已登记 |
| `TLC_451` 咒怨之墓、`AV_290` 冰血哨塔 | 另一 | 现有规则不排除同名，按第五轮的定义改为排除同名（`TLC_451` 已提交 `e65f310e`；`AV_290` 已提交 `410131ba`）。HDT 对 `AV_290` 按卡牌 ID 排除自身；`TLC_451` 的日文写“もう1枚”（再一张），它的“另一张”也可能只是“再一张”的意思，按第五轮口径仍排除同名 |
| `TLC_888` 云端翔龙 | 另一（手牌来源） | 没有规则。第三轮口径下要按实体排除；第五轮口径下用现有的按卡牌 ID 排除就能表达，已登记（`e65f310e`） |
| `JAIL_384` 破链灾星霍格、`TRL_318` 妖术领主玛拉卡斯 | 其他 / 不包括这张牌 | 传说牌只能带 1 张，两种口径没有差别，不登记 |
| `REV_515` / `CORE_REV_515` 豪宅管家俄里翁、`TLC_102` 托加、`SCH_259t` 新的命运 | 不同的 / 另一 / 中英文不一致 | 参照物不是本牌，预览时无从得知，不做（见下） |

- 主表 B 的 8 张（7 张给手牌 / 牌库里的其他牌加成，`WW_372t` 随机摧毁），按第五轮口径逐张处理：
  - `WORK_013` 湍流元素特布勒斯（手牌、牌库和战场上的其他战吼随从 +1/+1）：现有的牌库侧规则补上排除同名（已提交 `08f6339b`）。
  - `DMF_709` / `CORE_DMF_709` 巨型图腾埃索尔（其他图腾 +1/+1）、`DEEP_999t4` 艾泽里特龙（其他随从 +3/+3）、`TSC_039t` 沉没的拾荒者（其他鱼人 +1/+1，无论在哪）：新登记牌库侧的“受影响的牌”，列出牌库里符合条件的牌，排除同名（已提交 `08f6339b`）。与 `WORK_013` 一样只列牌库，手牌和战场上的不列。
  - `TIME_005t2` 绿色拉法姆（手牌和战场上的其他拉法姆 +2/+2）：已登记手牌侧的“会加成的手牌”（Q1–Q13 收口批）。哪些牌算“拉法姆”有据可查：CardDefs 256589 里一个未命名标签（编号 3928）恰好只出现在 `TIME_005` 一族的 11 张牌上，旧版的 `LOE_092`、`DAL_422` 没有。手牌来源的规则装表时不收 `excludeSelf`，所以用这 11 张去掉绿色拉法姆本身的 10 个精确 ID 表达排除同名（含拉法姆绵羊 `TIME_005t9t`）；战场上的拉法姆本来就看得见，不另列。
  - `TLC_110` 城市首脑埃舒（如果牌库里的随从牌都属于同一随从类型，其他随从 +2/+2）：前提“同一随从类型”没有建模，按 U-7 不显示；现在没有规则，界面不列任何牌，不冲突。
  - `WW_372t` TNT炸药（抽到时随机摧毁手牌、牌库和战场上的各一张牌，TNT炸药除外）：是随机摧毁，不是改费用或加身材，不属于“受影响的牌”；现在没有规则，不冲突。
  - 核对（`data/rules/deckAffect.json`，2026-11-08）：主表 B 里实际登记的是 `WORK_013`、`DMF_709`（`CORE_DMF_709` 查表时剥前缀共用这一条）、`DEEP_999t4`、`TSC_039t` 四条牌库来源规则（都写 `excludeSelf: true`，同名按剥前缀后的卡牌 ID 比）与 `TIME_005t2` 一条手牌来源规则（只点名上述 10 个精确 ID、不含它自己）；`TLC_110`、`WW_372t` 在 `deckAffect.json` / `poolRules.json` / `genPool.json` 里都没有条目。所以不做的牌界面上没有列出含同名复制的“受影响的牌”，做了的牌列出的“受影响的牌”也不含同名复制。
- 附录 A 的 56 条：对局内来源的生成池规则，卡面没有指向本牌的限定词，本牌又满足自身的过滤条件，所以排除与否结果不同。来源分布是牌库 19 条、对手牌库 1 条、墓地 14 条、手牌 16 条、已打出 3 条、弃掉的牌 2 条、已施放 1 条。生成池的 `excludeSelf` 缺省就是排除，原本是为全卡池发现（不会发现自身）设计的，但同样作用于对局内来源，所以这些规则现在会把同名复制去掉；按第五轮“没有限定词的正常抽取”，改写 `excludeSelf: false`，例如牌库里的第二张追踪术 `DS1_184` 可以被第一张发现。`BAR_334`、`CATA_591`、`TIME_701`、`TLC_515` 卡面虽有“其他”，修饰的是场上随从或未选的发现选项，不是选牌限定，所以也在其中。
- 这 56 条里有 19 条在生成段。金标测试 `crates/hm-golden/tests/rule_tables.rs` 要求生成段的纯发现规则不写 `false`，线程 D 在手写段写覆盖条目（照抄生成段的过滤器，再加 `excludeSelf: false`），生成任务 `xtask/src/tasks/build_genpool.rs` 和这条测试都不动；以后要并回生成器，再删掉这 19 条覆盖即可。
- 需要新能力、本轮不做的两类：
  - 按实体排除（只扣掉悬停的那一张实体）：第五轮口径下，写了限定词的牌按卡牌 ID 排除同名就够了，不再需要它。仍会用到它的是附录 A 里预览时本牌就在来源区的规则，主要是手牌来源：改为不排除同名后，手牌里只有悬停的这一张时，它也会被列为候选。
  - 参照物不是本牌：`REV_515` / `CORE_REV_515` 的参照物是刚被揭示的奥秘，`TLC_102` 是先抽到的延系牌，`SCH_259t` 是检视的那张顶牌，预览时都无从得知。

**关联 B 编号**：—

### Q15 中央回归文件的大小上限

**状态**：已验收

**裁定**（2026-11-06 第二轮）：`card_support.rs` 单文件上限上调到 128 KiB，按 LF 归一后计字节，在专用测试里报告。

**问题**：新增行为回归要集中在一个文件里，自设上限已几乎用完，需要决定上限和后续批次的放法。

**已证实事实**：

- 裁定前（2026-11-06）：`crates/hm-golden/tests/card_support.rs` 为 65,498 B，自设上限 65,536 B，只剩 38 B。
- 用户 11-03 的原始要求是“新增回归集中在一个精简、有大小限制的文件”，没有给出具体数字。32 → 48 → 64 KiB 都是代理自行调整的。
- 裁定前对后续批次的估计：奥秘触发、候选池等几批还需 2–3 KB 到更多（R21 / R22 各批此后已落地，现值见「未决及所需证据」）。
- 仓库 `.gitattributes` 为 `* text=auto eol=lf`，Windows 检出也是 LF，不存在 CRLF 让文件超限的问题。

**当前口径**：已随 `ec2871aa` 实施。独立用例 `size_budget` 按去掉 CR 的字节计，上限 131,072 B（128 KiB）；各参数化表另有行数下限（`matrix_case_floor`）。提交时文件为 68,045 B。全卡支持的行为回归分两处放，2026-11-08 起按现状记录、不迁测试：`crates/hm-golden/tests/card_support.rs` 仍是中央回归文件（单文件，上限 128 KiB）；各批次的解析器驱动用例按主题分文件放在 `crates/hm-core/tests/`（如 `r12_start_deck.rs`、`secrets_counters.rs`、`dynamic_related.rs`）。

**未决及所需证据**：无。`size_budget` 与 `matrix_case_floor` 两个用例每次跑 `hm-golden` 都检查（2026-11-08 `d228d89e` 上文件为 73,158 B，去掉 CR，在上限内），据此改为已验收；最终以验收时的实跑为准。

**裁定前的选项**（用户选了甲）：

- 甲：上调到 128 KiB，作为全卡工作的最终上限，此后不再上调，仍为一个文件；
- 乙：保持 64 KiB，2026-11-06 起的批次另开第二个集中文件，结构和上限相同；
- 丙：保持 64 KiB，把独立预期数据移到 JSON 夹具，由中央文件读取。

当时的建议是甲：乙违背“一个文件”的要求；丙等于外移数据，此前的批次一直刻意避免这样做。

**关联 B 编号**：—

### Q16 HDT 会高亮、我们现有区块标题都不贴切的 6 张卡

**状态**：已裁定

**裁定**（2026-11-06 第三轮）：用户原话“我们也需要采用类似的高亮，并且增加相关区块和标题”。6 张都按下文建议做：牌库行高亮加详情区块，新增“让条件不成立的牌”“抽到后会留在手里的牌”“对手会抽走的牌”三种标题，克洛诺戈尔按方案二。其余“如果你的牌库里没有 X”的牌（48 张中去掉巴库、吉恩的 44 张）是否也做，交第四轮。

**第四轮裁定**（2026-11-06）：其余“如果你的牌库里没有 X”的牌也做，悬停时出现同一个“让条件不成立的牌”区块；“没有重复”的判断在 hm-core 新增。

**实施时的复核**（2026-11-07，HSJSON 256589）：第四轮报的 44 张里含穆格·兹伊 `JAIL_800`。它的条件（“如果你的牌库里没有其他随从”）在游戏开始时判定，和巴库、吉恩一样，对局中再高亮没有意义，按同一原则不做。实际是 43 张可收集牌（复刻与原版共用规则，登记 40 条）：没有随从 14 张、没有重复 14 张、没有中立 8 张、没有 4 费牌 3 张、只有奇数费 3 张、只有偶数费 1 张；另有 4 张故事模式的不可收集版本不登记。其中 13 张原本就有生成池或抽牌池区块（如红龙女王 `DRG_089`、纯净馆长 `NX2_023`），条件区块与原有区块并存，不替换它。“没有中立牌”遇到多职业牌拿不准，见 Q23。

**复审补登**（2026-11-07，H-77）：第四轮清单漏了 4 条——卡文里有多个空格或换行，逐字搜索没搜到。缚链者拉兹 `CFM_020`（没有重复）、凯雷塞斯王子 `ICC_851`（没有 2 费牌）、塔达拉姆王子 `ICC_852`（没有 3 费牌）、女伯爵 `REV_951`（没有中立牌），连同 3 张隐藏的核心复刻共 7 张。现为 50 张可收集牌、登记 44 条：没有随从 14 张、没有重复 15 张、没有中立 10 张、没有 4 费牌 3 张、没有 2 费牌 2 张、没有 3 费牌 2 张、只有奇数费 3 张、只有偶数费 1 张。乱斗版缚链者拉兹 `FB_Champs_CFM_020` 不可收集，不登记。“如果你的套牌里没有相同的牌”的 9 张（如孤胆游侠雷诺 `WW_0700`）与“如果你的套牌中没有法术牌”的妖术长官 `JAIL_806`（enUS “If your deck started with no duplicates / spells”；zhCN 用“套牌”指组好的卡组、“牌库”指当前牌库，雷诺·杰克逊 `LOE_011` 是“如果你的牌库里没有相同的牌”）看的是起始套牌，整局不变，不属第四轮“牌库里没有 X”的范围。这 10 张已在第十二轮登记为起始套牌条件（见 Q27 的“条件提示”行）：`poolRules.json` `deckCondition` 段的 `startDeck`，`tracker/pools.rs::my_start_deck_copies` 取导入卡组的起始张数，只在我方导入卡组且可靠时出，标题 `pop.conditionStartDupes` / `pop.conditionStartSpells`；用例 `crates/hm-core/tests/r12_start_deck.rs`。

**问题**：HDT 在鼠标停在这些牌上时，会点亮牌库列表里的一些牌（只点亮、不加说明）。我们的详情弹层每个区块都有标题，现有标题是“抽牌池（牌库剩余）”“受影响的牌”“减费 / 受影响的牌”“会加成的牌库牌”和各种生成池。这 6 张牌套用现有标题，要么说错卡效，要么需要新能力。下面逐张说明，每张单独选方案。

**共同前提**：

- 裁定前（2026-11-06）6 张都没有规则，下文各张的“我们现在”也是那时的状况，现状见“当前口径”。除范达尔·鹿盔外，悬停时弹层只有卡图和卡文，牌库列表不高亮任何牌；范达尔·鹿盔现在会在弹层显示三张“融合形态”衍生牌（利爪德鲁伊、烈焰德鲁伊、刃牙德鲁伊），牌库列表同样不高亮。
- 下面各方案落地后，都按 U-7 处理：牌库内容拿不准时（例如牌库模型不可靠）整块不显示，不加说明文字。
- 界面文案放在运行期加载的语言文件里，不编进 WASM；新增一种区块标题只多一个键名和一个分支，两个 WASM 包各约几十字节，需先在体积账本里抵扣。

#### 1. `TIME_449` 绵延传承（恶魔猎手 3 费法术）

- 卡文：本回合英雄 +4 攻击力；如果你的牌库里没有随从牌，你手牌里的随从牌也获得 +4 攻击力。
- HDT：点亮牌库里所有剩余的随从，也就是“让条件不成立”的牌。一张都不亮，表示条件已满足。
- 方案一：不做，界面保持现状。
- 方案二（新区块“让条件不成立的牌”）：悬停时弹层列出牌库里剩余的随从（例如“随从 A ×2、随从 B ×1”），牌库列表点亮这些行；牌库里已经没有随从时，区块改为一行“牌库里已没有这类牌，条件已满足”。这个区块以后可以复用给其他“如果你的牌库里没有 X”的牌（没有随从 14 张、没有重复 14 张、没有中立 8 张等，共约 48 张），不过 HDT 只给绵延传承做了高亮，其余属于超出 HDT 的扩展，另行决定。
- 不建议借用“受影响的牌”：牌库里的随从并不受这张牌影响，标题会说错。
- **建议**：方案二。

#### 2. `JAM_036` 乐坛灾星玛加萨（中立 5 费）

- 卡文：战吼：抽五张牌，抽到的法术牌交给你的对手。
- HDT：点亮牌库里所有随从（会留在你手里的牌）；法术不亮（会被送给对手）。HDT 漏了武器、地标、英雄牌，这些抽到后同样留在你手里。
- 方案一：不做。
- 方案二（新区块“抽到后会留在手里的牌”）：悬停时弹层列出牌库里剩余的非法术牌（随从、武器、地标、英雄牌），牌库列表点亮这些行。
- 不建议借用“抽牌池（牌库剩余）”只列随从：它实际抽的是任意 5 张，这个标题会让人以为只抽随从。
- **建议**：方案二。

#### 3. `REV_946` / `CORE_REV_946` 蒸汽清洁器（中立 5 费）

- 卡文：战吼：摧毁双方玩家牌库中所有不在原始套牌里的牌（被洗入、生成进牌库的牌）。
- HDT：只点亮**你自己**牌库里不在原始套牌的牌；对手牌库不显示。
- 方案一：不做。
- 方案二（用现有“受影响的牌”）：悬停时弹层“受影响的牌”列出你牌库里会被摧毁的牌，牌库列表点亮这些行。被洗入但游戏没公开身份的牌按背面朝上显示张数（U-7 中“游戏隐藏身份”一类），不配说明文字。对手牌库里会被摧毁的牌不显示，与 HDT 相同。依赖本批 R21a-2 新增的“非原始套牌”判断。
- **建议**：方案二。

#### 4. `TIME_032` 克洛诺戈尔（术士 6 费）

- 卡文：战吼：你抽你牌库里法力值消耗最高的两张牌，你的对手抽你牌库里法力值消耗最低的两张牌。
- HDT：用两种颜色点亮“最高两档”和“最低两档”费用的牌。它按“不同的牌”取前两名、不按张数，所以同名有两张时会多亮。例子：你的牌库剩 10 费 A ×1、8 费 B ×1、8 费 C ×1、1 费 D ×2、3 费 E ×1。实际是你抽 A 加上 B、C 中随机一张，对手抽走两张 D；HDT 却会把 E 也点亮。
- 方案一（用现有“抽牌池（牌库剩余）”，只显示你抽的）：悬停时列出 A、B、C（按张数取前 2 名，并列的都列出），点亮这 3 行；对手抽走的牌不显示。
- 方案二（在方案一基础上加新区块“对手会抽走的牌”）：再列出 D ×2，并点亮。
- 方案三：不做。
- 两个方案都要在 hm-core 新增“按张数取费用最高 / 最低的前 N 张”的能力，这部分不占 WASM 体积。
- **建议**：方案二（对手拿走哪两张同样影响你的决策）；如果不想增加区块，方案一。

#### 5. `OG_044` / `CORE_OG_044` 范达尔·鹿盔（德鲁伊 4 费）

- 卡文：你的抉择牌和英雄技能同时拥有两种效果。
- 我们现在：弹层显示三张“融合形态”衍生牌，牌库列表不高亮。
- HDT：点亮牌库里所有抉择牌。
- 方案一（用现有“受影响的牌”）：悬停时，弹层在衍生牌之外多出“受影响的牌”，列出牌库里剩余的抉择牌，并点亮这些行。需要让规则允许“受影响但不指定是减费还是加成”，不占 WASM 体积。
- 方案二：不做。
- **建议**：方案一。

#### 6. `TOY_809` 纸板魔像（圣骑士 3 费）

- 卡文：战吼：你手牌、牌库和战场上的光环持续时间延长 1 回合。
- HDT：点亮牌库里所有圣骑士光环牌（目前 13 张可收藏卡带这个标签）。
- 方案一（用现有“受影响的牌”）：悬停时“受影响的牌”列出牌库里剩余的光环牌，并点亮。手牌和战场上的光环不在这个列表里，与 HDT 相同。改动和体积同上。
- 方案二：不做。
- **建议**：方案一。

**已证实事实**：上面每张的“HDT”一行都来自固定源码（`RelatedCardsSystem/Cards/` 下同名文件），点亮时机来自 `Watchers.cs` 的悬停回调；卡文来自 HSJSON 256589；13 张光环牌来自 CardDefs 256589 的 `PALADIN_AURA` 标签。

**当前口径**：`REV_946`、`OG_044`、`TOY_809` 登记为“受影响的牌”（`0af57bf8`）。绵延传承 `TIME_449` 与第四轮扩展的 50 张（登记 44 条，含复审 H-77 补登的 4 条）出条件区块（`cf616d15`，补登的 4 条随 `e8c86130`）：卡牌详情的 `condition` 与原有的 `dynamic` 并存，标题“让条件不成立的牌”，牌库里已没有这类牌时标题改为“条件已满足”。乐坛灾星玛加萨 `JAM_036` 出“抽到后会留在手里的牌”（随从、武器、地标、英雄牌）。克洛诺戈尔 `TIME_032` 的抽牌池分“你抽到 / 对手抽走”两组，按张数取费用最高 / 最低的两张，末档同费的都列。只看己方牌库；牌库内容拿不准时整块不出（U-7），牌库里有身份未知的牌也整块不出，不按推断的类型算（Firestone 会把推断为随从的未知牌也点亮）。“没有重复”按剥前缀后的身份数张数；同一张牌的 `CORE_X` 与 `X` 两种写法同时在牌库里时，游戏算不算重复没有证据，整块不出（复审意见 2026-11-07）。

**未决及所需证据**：只剩真机验收：在真实对局里悬停这几张牌，核对区块列出的牌与牌库变化前后的标题。

**裁定前的建议汇总**（用户第三轮照此采纳）：

| 卡牌 | 建议 | 界面变化 | 体积 |
| --- | --- | --- | --- |
| 绵延传承 | 方案二 | 新区块“让条件不成立的牌” | 新增一种标题 |
| 乐坛灾星玛加萨 | 方案二 | 新区块“抽到后会留在手里的牌” | 新增一种标题 |
| 蒸汽清洁器 | 方案二 | “受影响的牌”列出你牌库里会被摧毁的牌 | 0 |
| 克洛诺戈尔 | 方案二 | “抽牌池”列出你抽的 + 新区块“对手会抽走的牌” | 新增一种标题 |
| 范达尔·鹿盔 | 方案一 | “受影响的牌”列出牌库里的抉择牌 | 0 |
| 纸板魔像 | 方案一 | “受影响的牌”列出牌库里的光环牌 | 0 |

**关联 B 编号**：—

### Q17 HDT 计数器缺口与界面体积

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：全部补齐；先做手写序列化腾出体积，再分 5 批加入。

**更正**（D，2026-11-06 第二轮之后）：撤回 `DRG_324` 一项，不补进元素连击的卡表。[维护说明](rust/03-补丁日与规则维护.md) 已规定支线任务的阶段进度不能冒充全局累计，`DRG_324` 正是当时有意从卡表移除的一项：任务进度以游戏给任务实体的进度标签（534 / 535）为准，任务面板已经显示；全局元素连击与任务进度的统计窗口不同，放进卡表会让两者混淆。31 个新计数器按裁定执行，不受影响。

**裁定**（2026-11-06 第三轮）：用户同意撤回 `DRG_324`。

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

**初始盘点事实（2026-11-06，以下体积余量与计数器数量是当时的改造依据，不是当前基线）**：
- 另外 35 个已有对应计数器：25 个完全等价；10 个只差卡牌关联或显示条件。这 10 个里只有元素盟军 `DRG_324` 差卡表条目，但它是按维护说明有意不进卡表的（见上方“更正”）；其余 9 个的自动显示本来就不看卡表，无需改动。
- 体积实测：每个新计数器 ID 主窗约 +40 B、悬浮层约 +20 B（gzip），27 个合计约 1.1 KB / 0.54 KB；当前余量只有 18 / 26 B。计数逻辑、徽章判定、规则表和文案都在宿主侧，不占 WASM。
- 把计数器 ID 的序列化从 serde 派生改为按名字表手写，删减实验估计可腾出主窗约 1.2–1.3 KB、悬浮层约 0.55–0.65 KB；之后每个 ID 只增加约 10–15 B。需要真实构建确认。
- 设置页的计数器搜索用 64 位掩码，现有 61 个计数器，只能再加 2 个，需要先改宽。

**当前口径**：第 1 批的两个已实现，覆盖 HDT 的 3 个计数器：`diedAll` 是全场随从阵亡，双方合计、本局与本回合（愤怒残魂、火山邪木、矿坑老板雷斯卡）；`bloodRunes` 是本局打出的牌所带的鲜血符文，被反制的也算（戈霍恩）。两者都只在本侧有对应卡时自动显示。第 2 批 5 个只用已有的打出 / 阵亡记录，口径照 HDT 同名计数器：`voidSoul` 显示下一只恶魔的费用（1 + 本局成功施放的虚空灵魂数）；`archmage` 是本侧本局阵亡的被绑的大法师数，写成 n/4；`ysondre` 显示下次亡语召唤的龙数（本侧本局死亡次数 + 1）；`bigSpells` 是本局成功施放的卡面 5 费及以上法术数，只在本侧有巨龙召唤者奥兰纳时自动显示；`colossus` 是本局成功施放的星灵法术数（星灵按 CardDefs 的 PROTOSS 标签，共 7 张法术）。这一批的“施放”都不算被反制的那次（HDT 的大法术计数会算进去，这里按项目统一的成功施放口径）。第 3 批 6 个要新的对局状态：`deathwing` 是本侧奥卓克希昂附魔 `CATA_497e` 记的减费之和，徽章写“-n”（本机日志核过：灭世者死亡之翼 10 → 7 → 3，正好是同一回合两张附魔的 3 + 4）；`friendlyAttacks` 是本局友方角色（英雄与随从）的攻击次数，每个攻击块一次（本机日志核过：穆拉丁的奋战的费用 9 − n 与攻击块数逐次一致），只在本侧有穆拉丁的奋战时自动显示；`beastsSummoned` 是本局进场的野兽，含召唤，只在本侧有荒野骑士 / 霜刃豹头领时自动显示；`golakka`、`kiljaeden` 照 HDT 取潜入葛拉卡的 `TAG_SCRIPT_DATA_NUM_1`、基尔加丹传送门的 `TAG_SCRIPT_DATA_NUM_2`，写“+n/+n”（本机日志里没有这两张，待验收）；`targetSpells` 是本局成功对角色施放的法术数（不分敌我；被反制、还没封口、目标未知的不算），只在本侧有海上船歌时自动显示；它按整局单独累计，不受施放缓冲上限影响，历史有缺口（重连、施放结果丢失）或这一侧有结果再也观测不到的施放时不出数（复审 H-39）。这一侧施放结果丢失时，`voidSoul`、`bigSpells`、`colossus`、`targetSpells` 与其他按成功施放计的计数器一样隐藏（复审 H-40）。第 4 批 4 个：`healed` 是本局恢复的生命值，取玩家实体的 `AMOUNT_HEALED_THIS_GAME`（本机日志核过：这个标签只挂在玩家实体上），只在本侧有晶角雄鹿时自动显示；`automaton`、`jadeDisplay` 按附魔 `TTN_401e`、`TOY_803e` 进场计数，写“+n/+n”（下一个星界自动机、青玉展品获得的属性）；`recruitBuff` 按 `MEND_803e`（+1/+1）、`MEND_800e`（+1 攻）、`MEND_801e`（+1 血）进场分别累计，写“+攻/+血”。附魔进场用解析器现有的 `ATTACHED` 事件，同一附魔实体只算一次（本机日志里没有这三类附魔，待验收）。第 5a 批 4 个：`protoss` 是本侧灵能之力 `SC_755e` 的减费之和，阿塔尼斯创建的每件算 2、其余算 1（创建者从区移动与揭示事件的 CREATOR 取，`ATTACHED` 不带创建者），徽章写“-n”，只在本侧有星灵协同卡时自动显示；`ashalon` 把阿沙隆的完美异变 `TLC_229t14e` 两格 `TAG_SCRIPT_DATA_NUM_1/2` 里的卡牌 dbfId 按先后转成卡名、用「 · 」连起来，一格也没有时写 0、不自动显示（卡库查不到的编号跳过）；`leyline` 合一枚：减费是解封魔网附魔 `MEND_501t2e` 的张数（写“-n”）、效果加成取玩家实体 `LEYLINE_EFFECT_INCREASE`（写“+n”）、额外触发取 `LEYLINE_EXTRA_TRIGGER`（写“×n”），只写大于 0 的段、一段也没有时写 0，只在本侧有魔网牌时自动显示；`asteroid` 写“2+n”，n 是流彩巨岩 `GDB_434` 给的加成，没有加成不自动显示。四个都双方分开算（除魔网减费外没有样本：金标 `real-arena-underground-2026-09-10` 里对手两次导通共 4 件 `MEND_501t2e`，其余待验收）。与 Firestone 19.3.2 的差异（线程 G 2026-11-07 17:36 第四轮，本项目维持 HDT 口径）：星灵减费每件的量这里按创建者定（阿塔尼斯 2、其余 1），Firestone 读附魔的 `SPAWN_TIME_COUNT`，解析器不另读，真机样本若是一件带 2 则两边同值；魔网效果加成 / 额外触发这里读玩家标签 `LEYLINE_EFFECT_INCREASE`（4288）/ `LEYLINE_EXTRA_TRIGGER`（4283），Firestone 数 `MEND_506` / `MEND_505t3` / `MEND_503` / `MEND_505t` 的 POWER 块；阿沙隆两格 dbfId 相同时 Firestone 去重、这里按格列；折跃门 `SC_751e`「下一张少 (3)」Firestone 有计数器、不在 HDT 清单里，不做（Firestone 多出的）。2 费打出已随 D-61a 实现（`3bc63814`），动物伙伴 / 塔雅计次已在第十二轮实现（见下一段）；`DRG_324` 有意不进元素连击的卡表（见“更正”）。倒计时类走持续效果面板，不新增计数器 ID：艾维娜的月相演变 `EDR_895t`、泰兰德的月神引力 `EDR_464e2` 在面板那一行写“进度 x/3”（艾维娜是已过的回合，泰兰德是已施放两次的法术），读附魔的 `TAG_SCRIPT_DATA_NUM_1`，口径照 HDT 的 `AvianaElunesChosenTurnCounter` / `TyrandeSpellsPlayedCounter`（本机日志 2026-11-01 / 2026-11-05 核过）；同一侧同时有两个同名效果时分不清各自的进度，只写层数。

**当前口径（第十二轮新计数器，2026-11-07）**：这一轮加了 6 个计数器 id 与 2 张自动显示表，仍以 HDT 同名计数器为准、HDT 没有的以 Firestone 19.3.2 `counters/impl` 为旁证。`comboThisTurn` 是本回合打出的连击牌数（卡库 `COMBO`，从手牌经 PLAY 块打出，被反制的也算；亚基巨怪 `BE_721` 每张减 (2)），按打出方记、回合边界清零、不进重连快照，只在本侧有亚基巨怪时自动显示（Firestone `aqirGoliath` 的 `cards` 门控；Firestone 只做我方，这里对手侧按对手亮出过 / 导入牌表）；本回合打出过卡库查不到、或补充事实未知且卡面没写连击的牌时这一侧不出数（同本局 `combo` 的 CDB-2 口径）。`enemyHeroHitsThisTurn` 是本回合敌方英雄受到伤害的次数（每条 `META_DATA DAMAGE` 的受击者各算一次，含被护甲吸收的，0 伤害不算；狡诈的郊狼 `TIME_047` 每次减 (1)），对手那一枚数的是我方英雄，标签写成不带视角的“对面英雄”；显隐同上，Firestone `heroDamageInstancesThisTurn` 只做我方。这两个窗口量在重连 / 中途接入所在的回合有一段没看到，到下一个回合边界前两侧都不出数（同非公平游戏的 H-30 口径），不拿偏低的数当确定值。`discarded` 是本局弃掉的牌数（墓地里“从手牌进墓地且不是打出”的条目，按实体不去重；地狱公爵 `CATA_493` 每张 +2/+2、鲜血女王兰娜瑟尔 `ICC_841` 每张 +1 攻击力），只在本侧有这两张时自动显示，对手侧也只按表、不加 Firestone 的“对手是术士”门槛；战棋里手牌进墓地是酒馆流程，不算（HDT 没有同名计数器，Firestone `cardsDiscarded` 为旁证）。`felSpells` 是本局成功施放的邪能法术数（被反制的不算，按项目统一的成功施放口径；Firestone `felSpells` 用打出记录、含被反制的），只在本侧有贪婪的邪能钓鱼者 `CATA_529` 时自动显示，施放结果丢失时连 Always 也不出。`renferal` 是本局打出雷弗拉尔，恶念巨蛛 `EDR_526` 的次数（回手再打、复制都算，含被反制的），值 > 0 或本侧有牌即显示（Firestone `renferalTheMalignant`）。`animalCompanion` 显示每张召唤动物伙伴的牌会召唤几个，写 1 + n：n 取游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`（4629，HDT `ExtraAnimalCompanionCounter` 同源，全量快照会重发、不受断线缺口影响；Firestone `talyaEarthstriderGlobalAura` 数塔雅的 POWER 块，不照它），我方在卡组 / 手牌 / 已打出有会召唤动物伙伴的牌（HDT `AnimalCompanionCounter.RelatedCards` 的 11 张 + 驯服宠物 / 迁徙的雷象 / 塔雅）时 0 也显示“1”，对手侧只在对手打出过塔雅·陆行 `MEND_304` 时显示（HDT 两侧都只在 n > 0 时显示、只认塔雅）。驯服宠物 `MEND_300` / 迁徙的雷象 `MEND_303` / 自由漫步 `MEND_307` 的悬停池是费用等于“本侧当前伙伴费用 + 1 / + 2”的可收藏野兽随从（任意职业，不含巨型）：当前伙伴费用 = 3 + 本局本侧生效过的升级（驯服宠物 / 雷象各 +1、自由漫步 +2，封顶 10；生效按 `SUB_SPELL_END` 的 `CATAFX_TamePet_Reveal_*` 特效记，同一来源实体只记一次，进重连快照），口径同 Firestone 19.3.2 `libs/game-state/src/lib/services/cards/animal-companion-buffs.ts`（`min(10, 3 + buff)`）与 `animal-companion.ts`（悬停池：我方当前费用 + 偏移、对手当前费用）；历史有缺口（重连、中途接入）时累计档位说不准，整块不出；迁徙的雷象是战吼牌，离手后不再按当前状态展开（H-118）；对手侧缺省不加查询卡的偏移、只列对手当前伙伴费用的野兽（Firestone 同口径：对手的升级牌一般只在打出后才看得见，那次已计入账，再加偏移会多算一档）；只有按实体查对手手里身份已知、还没打出的那张（弹回手的雷象一类）才加偏移（复审 H-164）。升级后的三只新伙伴（缓冲实体的 `HIDDEN_SCRIPT_DATA_4/5/6`）与动物伙伴本体 / 兽群呼唤等召唤类牌的悬停池还没做。两张自动显示表：`heroPower`（英雄技能次数）的自动档只在本侧有明根捕食花 `EDR_477` / 冰霜巨人 `AT_120` 时显示，无协同时数值非零也不自动拉起，`died`（友方随从阵亡）在本侧有星涌术 `EDR_941` / 艾森娜 `EDR_430` / 乌祖尔巨人 `AV_265` 时 0 也显示，两表照 Firestone 19.3.2 `hero-power-used.ts` / `friendly-minions-dead-this-game.ts` 的 `cards`；HDT 的 `HeroPowersThisGameCounter` 只认明根捕食花、`FriendlyMinionsDiedThisGameCounter` 只认艾森娜 / 星涌术（另有“计数 ≥ 10 且有玛洛恩 `EDR_888`”与对手侧门槛）。冰霜巨人 / 乌祖尔巨人保留：卡文就是按这两个量减费，表只影响显隐不影响数值；两张都是狂野卡，相关卡表仍保留；其中英雄技能次数的对手侧只认当前公开手牌和已打出，不能由导入牌表拉起，友方阵亡维持原判据；玛洛恩条件与 HDT 的对手侧门槛没做。第十二轮的几类样本（亚基巨怪 / 郊狼 / 弃牌 / 邪能 / 雷弗拉尔 / 塔雅 / 驯服宠物特效）本机日志里都没有，待真机验收。

**自动显示的模式门控**：自动档会结合本局模式检查计数器的相关卡表。天梯、休闲和好友对战的标准局按卡库的标准系列判断，经典局只认 `VANILLA`，竞技场和地下竞技场按当前赛季的系列名单判断。只有相关卡都能确认在该模式不可用、且该侧本局尚未实际出现相关卡，才会因这个条件收起徽章。相关卡缺失、系列未知、竞技场名单降级、规则表未装入时不据此收起；狂野、幻变、乱斗、练习、冒险、教程、未识别模式或尚未获得对局元信息，也不增加这层门控。没有相关卡表的通用量和职业门照旧；龙与法术学派在检查范围内，英雄技能次数与友方阵亡不因这一层模式门控收起。自动档原有的协同、对局状态及历史可知性条件仍需满足。

这里的“实际出现”只认日志已经提供的身份，并分别记在公开时所属的一侧。我方已知手牌、出牌、墓地及被接受的实时生成入库、洗入、牌库揭示会保留观察事实；对手只认已打出和公开身份的手牌。初始牌表、备牌、导入的对手牌表、仅有创建者提示的隐藏实体，以及初始或重连快照里的牌库库存，不会凭空算作新观察。已公开后再弃掉、洗回或变形，不撤销原侧的观察事实；本局重连保留，回放回退恢复到对应时点，新局清空。这份粘性记录只解除模式不可达的限制，不强制所有计数器始终显示。

**五枚计数器的协同显隐**：亡语召唤数 `deathrattleSummons`、随从法力 `minionMana`、英雄技能次数 `heroPower`、龙 `dragons`、法术学派 `schools` 在自动档都要求本侧有相关卡；仅仅数值大于 0 不再使它们出现。我方沿用初始牌表、备牌及当前已知手牌、已打出牌的协同判定；对手只看当前仍在手中的公开牌和已打出的牌，导入牌表不算公开。已公开的对手牌如果离手且没有打出，可以失去这份协同资格；这不撤销前段的模式门控观察史。每局一次的协同牌用完后的既有收起规则保留。五枚的数值继续照常计算，战棋自动档仍不显示它们；“总是”和“从不”保留原有行为，“总是”也不能绕过未知历史或不可用侧等原有条件。友方阵亡 `died`、元素、奥秘、神圣及其它通用量不随此修改。

解除穿透锁且未手动展开时，每侧默认显示前六枚，其余进入“+N”；锁定穿透或手动展开时全部显示。收起时过滤掉前面的徽章后，后面的存留徽章可能进入这六个位置；这是显示位置变化，不是计数值变化。

**未决及所需证据**：已登记计数器仍待真实样本验收。计数器 ID 的手写序列化已由 E-23 提交（`0ba1d23d`）；线程 D 分 5 批加入新计数器（逐项规格与体积测量见 Q 文档 Q17 各批「当前口径」），每批跑体积门禁。第 1–4 批与第 5a 批（星灵减费、阿沙隆、魔网、小行星）已实现、待验收；2 费打出已经由 `3bc63814` 接上解析器实际支付与取消事实，待真实对局复验；动物伙伴 / 塔雅计次已随第十二轮实现（塔雅读 4629、升级池读 `CATAFX_TamePet_Reveal_*` 特效，待真机样本验收）。倒计时类的死亡轮盘 `TOY_529` / 阿纳克洛斯 `RLK_919` 已照 HDT 读法走持续效果面板（`deckAffect.json` 的 `playerEffects` 登记附魔 `TOY_529e1` / `RLK_919e`，两侧都显示）：附魔在场时按游戏给的脚本值原样显示——死亡轮盘只写 `TAG_SCRIPT_DATA_NUM_1` 的数字（HDT `WheelOfDeathTurnsCounter` 同样只显示数字），阿纳克洛斯写 `TAG_SCRIPT_DATA_NUM_2` / 2（HDT `AnachronosTurnCounter`），同侧多于一张在场时不写进度，附魔离场即消。本机日志里两张都没有样本，NUM_1 是剩余回合还是已过回合、附魔的控制者 / 挂点、阿纳克洛斯每次打出一张附魔还是每个随从一张，都待真机验收（真机计划 CS12-17-5b），确认后再定要不要写成「x/5」与收成一侧。

**裁定前的问题**（用户第二轮选了全部补齐，并同意先做手写序列化）：

1. 全部补齐（27 个 ID），还是只补当前标准模式相关的子集；
2. 体积来源：是否同意先做“计数器 ID 改手写序列化”这项削减（属于 U-1 的“先削减等量”）；不够时再等技术债线程删除死代码。

**当时的建议**（用户采纳）：
- `DRG_324` 的卡表条目先做，体积 0（已撤回，见“更正”）；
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

**已证实事实**（2026-11-06 用本机 6 份 Power.log、171 局核实，只计 `GameState.DebugPrintPower()`；逐份统计与原文片段只在维护者本机）：

- `FULL_ENTITY - Creating` 定义块共 231,663 行标签，没有一行值为 0；非零护甲会打印，例如 `CATA_190h` 的 `FULL_ENTITY` 带 `ARMOR=12`，见本机炉石日志 `Hearthstone_2026_11_02_20_53_00/Power.log`（不入库）第 401542 行。
- 342 个开局英雄的 `FULL_ENTITY` 都不带 ARMOR 行。
- `SHOW_ENTITY` 和 `CHANGE_ENTITY` 则会显式写出值为 0 的标签（分别约占 17.6% 和 71.8%），所以“定义块省略零值”只对 `FULL_ENTITY` 成立。
- 打出英雄牌时，定义块里的 ARMOR 是牌面值，随后会由 `TAG_CHANGE` 清零再加上，例如孤胆游侠雷诺（同一文件第 117859–118009 行），因此要以最后一次 `TAG_CHANGE` 为准。
- 171 局都是天梯，没有“开局就带护甲”的英雄作对照；两个重连样本的护甲恰好都是 0。

**当前口径**：现场看到的新局（`CREATE_GAME` 之后、不是战棋），带 cardId 的完整定义里缺省的护甲按 0；同一口径补 0 的共 9 个数值标签：随从 / 武器攻击力，随从 / 法术 / 武器 / 地标费用，英雄护甲，任务进度，玩家的法力、临时法力、已用法力、过载锁定与基础法伤。重连快照、中途接入、`GAME_RESET` 倒回、回溯、截断与战棋六种情形不补，没收到 ARMOR 标签之前护甲仍按未知（R16 口径，见 Q9）。

**未决及所需证据**：只剩验收。甲方案的补 0 已由线程 A 随批 2 + 3 提交（`e17a1675`，缺陷审阅 ARMOR-1 / 4b）。之后在真实对局里核对，例如新开局后 `LOOT_519`、`TRL_324` 的护甲费用池不再整局显示未知。

**裁定前的选项**（用户选了甲）：

- 甲：新开局（不是重连）时观测到英雄的 `FULL_ENTITY`，且之后没有该英雄的 ARMOR `TAG_CHANGE`，就按 0 处理。下列情况仍保持未知：中途接入或没有 `CREATE_GAME` 的合成开局、重连快照、换英雄后没看到新英雄的定义、回溯之后、日志截断，以及战棋等本机没有样本的模式；
- 乙：维持现状，看到 ARMOR 标签之前一律未知。

当时的建议是甲。

**关联 B 编号**：—

### Q19 种族计数的口径

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐。种族计数按 HDT 最大匹配，同一口径用于登山地图 `TLC_464` 的候选池。

**问题**：统计“本局打出过的不同随从类型”时，双种族随从和“全部”类型（融合怪）该怎么计？

**已证实事实**：
- 裁定前（2026-11-06）的项目实现（`crates/hm-core/src/tracker/counters.rs` 的 `unique_minion_races`）：双种族随从算作 2 种，“全部”类型不计。
- HDT 的 `MinionTypesPlayedThisGameCounter`：按最大匹配计算，即每张随从只算它的一种类型，“全部”类型可以算作任一种；只统计从手牌打出的牌，共 12 种类型。固定源码见 [`MinionTypesPlayedThisGameCounter.cs`](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/CounterSystem/Counters/MinionTypesPlayedThisGameCounter.cs)（类型表第 25–29 行，打出判定第 97–138 行，最大匹配第 150–173 行）。
- 受影响的卡：登山地图 `TLC_464`、群山之灵 `TLC_229`、`ETC_408`、`ETC_409`。37.0 环境的“马克杯萨满”套牌带登山地图。
- 同一口径还决定登山地图的候选池：它要列出“本局还没打出过的随从类型”。Firestone 用的是第三种做法，按稀缺度给每张多类型随从指定一种类型（公开版本 [`menagerie.ts` 第 97–150 行](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/libs/game-state/src/lib/counters/impl/menagerie.ts#L97-L150)）。计数器和候选池共用这里的结论。

**当前口径**（计数器 `2952a679`、登山地图 `085fa412`）：按 HDT 的最大匹配：每张从手牌打出的随从只算它的一种类型，“全部”可当任一种，HDT 那 12 种以外的类型不计，被反制的那次打出不算。徽章逐项写类型；还能让给别的类型的那一项，写占着它的那张随从的类型集合（例如“龙/机械”，12 种都可以的写“全部”）。登山地图 `TLC_464` 用同一套匹配：列出职业与中立随从里，还有一种类型能让这个计数增加的（“全部”恒列入，与 HDT `MountainMap` 一致）；打出历史有缺口、或有打出的牌卡库查不到时不列。

**未决及所需证据**：只剩验收：计数器与登山地图 `TLC_464` 的候选池都已实现，待真实对局核对。游戏实际怎么统计，仍只有 HDT 的做法可依。

**裁定前的选项**（用户选了甲）：

- 甲：改成 HDT 口径（最大匹配）；
- 乙：维持现状。

当时的建议是甲：只改宿主侧计算，不增加体积。

**关联 B 编号**：—

### Q20 深渊诅咒徽章归哪一方

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐，按 HDT 口径。

**问题**：深渊诅咒计数器的我方徽章，应该统计“我手里的诅咒”，还是“我给对手的诅咒”？

**已证实事实**：
- 裁定前（2026-11-06）的项目口径：我方徽章统计“我手里的诅咒”，但显示与否看我方卡组里有没有深渊诅咒卡（`crates/hm-core/src/tracker/counters.rs` 里手牌诅咒数取自 `abyssal_curse_in_hand`，显示条件是 `my_abyssal_synergy`）。于是我方带深渊诅咒卡时，我方徽章多半显示 0，真正的诅咒数出现在对手一侧。
- HDT 的 `AbyssalCurseCounter`：我方计数是“我给对手的诅咒”。
- 依据：[HDT `AbyssalCurseCounter.cs` 第 40–55 行](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/CounterSystem/Counters/AbyssalCurseCounter.cs#L40-L55)（诅咒的 `TAG_SCRIPT_DATA_NUM_1` 变化时，对手控制的那张记进我方计数）。

**当前口径**：按 HDT：我方徽章 = 我给对手的诅咒，即对手控制的深渊诅咒最近一次的伤害值；对手徽章反之。取最近一次、不相加，诅咒离手后值仍保留；未曾观测为 0，最近一次观测被作废则整侧未知。

**未决及所需证据**：只剩验收。已实现（`e9eefa8d`）：`crates/hm-core/src/tracker/constructed/entity_tags.rs` 在诅咒的 `TAG_SCRIPT_DATA_NUM_1` 变化时按控制者记最近一次的值，`tracker/counters.rs` 的 `abyssal_curse_in_hand` 换成 `abyssal_curse_given`；两份合成金标 `counters-487c42552b45`、`counters-cf47f490f2cd` 按新口径重新 bless。之后用含深渊诅咒的真实对局核对，例如我方连续给出两张诅咒后，我方徽章是第二张的伤害值。

**裁定前的选项**（用户选了甲）：

- 甲：改成 HDT 口径，我方徽章 = 我给对手的诅咒；
- 乙：保持统计口径，只把显示条件改为看对手卡组；
- 丙：维持现状。

当时的建议是甲：只改宿主侧，不增加体积。

**关联 B 编号**：—

### Q21 无稀有度、带传说边框的衍生牌算不算“传说牌”

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐，无稀有度、带传说边框的衍生牌算传说牌。

**问题**：弑君者 `TIME_875t1`（“在你的英雄攻击后，双方玩家各抽一张传说卡牌”）这类按“传说”取牌的效果，是否包含没有稀有度、但带传说边框（`elite`）的衍生牌？

**已证实事实**：
- HSJSON 256589 的构筑范围内有 414 张这类牌，其中有开局就在牌库里的奇闻随附牌，例如第一道阿古斯传送门 `TIME_020t2`、高山之王的战锤 `TIME_209t`。
- HDT 的弑君者判定是“稀有度为传说，或稀有度缺失且带 `ELITE` 标签”，也就是把这类衍生牌算作传说。
- 随包卡库没有 `elite` 字段。R21a-1 新增的弑君者抽牌池只按稀有度判断，会漏掉这类牌。

**当前口径**：稀有度为传说，或没有稀有度、带传说边框（HSJSON `elite`）的牌，都算传说牌（`72c84004`）。卡库裁剪时只给没有稀有度的牌留下 `elite` 标记（HSJSON 256589 有 1,444 张，全不可收集），随包快照与下载的卡表同一个口径；抽牌池与生成池判稀有度都按它。普通随机生成只取可收集牌，不受影响。旧的卡表缓存里没有这个标记，缓存文件随之升到 v7。

**未决及所需证据**：无，待真机验收。实现时没有走补充事实，改为卡库自带字段（线程 A 2026-11-07 定）：补充事实要按 build 从 CardDefs 生成，带 `ELITE` 的 3,547 张都会进表；新 build 上还会因为事实未知，让弑君者的池整块不出。HSJSON 自带 `elite`，云端下载的新 build 也有。

**裁定前的选项**（用户选了甲）：

- 甲：跟随 HDT，把稀有度缺失且带 `ELITE` 的牌也算作传说。需要先在卡库补充事实里加入 `ELITE`，属于数据层（A9）的改动；
- 乙：维持只看稀有度。

当时的建议是甲。

**关联 B 编号**：—

### Q22 普德的“食人魔帮众”是否包括石拳食人魔

**状态**：已裁定

**裁定**（2026-11-06 第二轮）：采纳推荐，普德的帮众包括石拳食人魔。

**问题**：帮派头领普德 `WW_421` 的卡文是“战吼：复活你的食人魔帮众，使其获得风怒”。石拳食人魔 `CS2_200`（及其复刻版本）算不算帮众？

**已证实事实**：
- 名字带“食人魔帮”的三张牌是食人魔帮歹徒 `WW_418`、食人魔帮骑手 `WW_419`、食人魔帮王牌 `WW_420`。
- HDT 的 `KingpinPud.cs` 把石拳食人魔的三个版本也列入；Firestone 的关联数据也含 `CS2_200`。
- 暴雪官方关联（`data/related-cards.json` 的 children）只有那三张；CardDefs 256589 里这四张牌没有共同标签；卡文没有定义谁是帮众。
- 依据：[HDT `KingpinPud.cs` 第 8–15 行](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/Cards/Neutral/KingpinPud.cs#L8-L15)。

**当前口径**：普德的复活候选池包括三张食人魔帮成员与石拳食人魔（`CS2_200` 及其复刻版本），已随 R22a 登记（`a1d157ee`）。

**未决及所需证据**：只剩验收：已随 R22a 登记（`a1d157ee`），本局阵亡过的石拳食人魔会列为普德的复活候选，待真实对局核对。

**裁定前的选项**（用户选了甲）：

- 甲：包括，跟随 HDT 和 Firestone；
- 乙：只算三张食人魔帮成员，跟随暴雪关联。

当时的建议是甲：只有石拳食人魔本局真的阵亡过才会出现，最多多列一张；如果用户掌握实战行为，以实战为准。

**关联 B 编号**：—

### Q23 多职业牌算不算“中立牌”

**状态**：已裁定（第九轮甲），已随 Q16 其余实施

**裁定**（用户 2026-11-07 第九轮）：甲。多职业牌不算中立牌：那 8 张“牌库里没有中立牌”的条件区块，只把单一中立牌列为“让条件不成立的牌”，多职业牌不列，也不因它整块不出（原建议丙作废）。

**问题**：“如果你的牌库里没有中立牌”的 8 张牌按 Q16 扩展会列出“让条件不成立的牌”。标准模式里是警戒哨卫 `JAIL_035`、血色斗士 `JAIL_328`；狂野另有大主教伊瑞尔 `DMF_241`、光铸远征军 `DRG_231`、光铸狂热者 `DRG_232`、集体诉讼律师 `MAW_017`（及复刻版）、纯净馆长 `NX2_023`。牌库里的多职业牌，例如污手街情报员 `CFM_321`（猎人 / 圣骑士 / 战士三职业），算不算中立牌？

**已证实事实**：

- HSJSON 256589 有 78 张可收集的多职业牌，分两类：
  - 38 张的 `cardClass` 写中立，另用 `classes` 列出几个职业。来自龙争虎斗加基森（三职业）、通灵学园、暗月马戏团和 `WONDERS`，全部只在狂野。
  - 40 张没有 `cardClass`，只在 `classes` 里列职业（穿越时空、太空、大灾变）。不管游戏按职业标签判断还是按“多职业”判断，它们都不是中立牌。
- 卡文没有定义多职业牌是否算中立；HDT 只给绵延传承做了高亮，没有可参照的实现；手上没有相关的实战日志。

**当前口径**（随 Q16 的 `cf616d15` 实施）：Q16 扩展只把单一中立牌算作让条件不成立的牌。多职业牌一律按职业牌算：`cardClass` 写中立又列了几个职业的（第一类），和 `cardClass` 缺省、只列职业的一样，不再整块隐藏。卡库没有职业信息的牌仍按 U-7 整块不出。

**未决及所需证据**：无。用户第九轮已裁定按职业牌算；真实对局里的核对随 Q16 一起做。

可选做法：

- 甲：不算中立，牌库里有这类牌时照常列出单一中立牌；
- 乙：算中立，把它们也列为让条件不成立的牌；
- 丙：维持现状，有这类牌时整块不显示。

**建议**：丙，直到有实战证据；如果用户掌握实战行为，按实战选甲或乙。只影响带这类牌的狂野卡组。

**关联 B 编号**：—

### Q24 “起始牌库包含”类生成池按谁的名单

**状态**：已裁定（第九轮乙），已实施（2026-11-07，`750dcc9e`）

**裁定**（用户 2026-11-07 第九轮）：乙。用户原话：“起始牌库里有同组的牌才会被生成 先按照 firestone 的实现，但是要再文档中额外注明这个需要特别关注”。以本机安装的 Firestone 现行规则为准（公开源码 2026-02 早于兆示，可能已改），由线程 G 解包核对各组名单与未知卡组的处理后实施。

**实施**（2026-11-07，照 Firestone 19.3.2 安装包 `libs/game-state/src/lib/related-cards/dynamic-pools.ts` 的 `canIncludeStarcraftFaction` / `canIncludeCthun` / `canIncludeGalakrond` / `canIncludeImbue` / `canIncludeHerald`，线程 G 解包）：普通随机生成池（收藏、过去系列、对手职业池，含发现池为空时改用来源卡职业的那一次）按生成方的起始牌库过五道闸，候选牌所在的每一道闸都要放行才列出。生成方起始牌库：我方取绑定卡组码的初始牌表（含并进主牌的备牌区）；对手侧只在用户导入了对手卡组码时知道，此时按导入的牌表判、不再按职业猜（复审时 H 的建议）。名单在 `data/rules/startDeckGroups.json`，由 CardDefs 256589 按标签生成，各组可收藏成员与 Firestone 19.3.2 参考数据逐张相同。

**后续补证**。没有完整牌表时，已公开出牌且日志确认原属该方起始牌库的实体，可以证明其所属组存在。其他组仍按下方第 3 条的职业规则。生成牌、来源不明的牌和变形后不能确认初始身份的牌不作补证。完整牌表继续优先。[对照和定向回放](firestone-parity-checklist.md#起始牌库条件与固定减费)

**最初实施的全局排除**（同样照 19.3.2 的 `getBaseCards`）：泰坦、`OLD_GOD_CARD_IDS` 四张古神、奇闻、任务与任务线、三符文、`BAN_LIST` 十张，任何普通随机生成都不出。本项目原有的机制排除与 Q25 的标志 676 已覆盖 `BAN_LIST` 里的八张，新增玛瑟里顿 `BT_850`、黑暗之主 `LOOT_526`（Firestone 的依据是 wiki 的禁池查询页）；竞技场与地下竞技场另按 `BAN_LIST_ARENA` 不出 14 张（`FIR_907`、`FIR_959`、`GDB_145`、`TLC_463`、`EDR_846`、`TLC_EVENT_400`、`DINO_415`、`DINO_401`、`EDR_471`、`CATA_465`、`CAP_106`、`END_001`、`END_003`、`END_000`）。本项目比 Firestone 多排除的 `BE_014`、`DRG_099`、`ETC_080` 三张来自 Q25 的标志裁定。点名具体卡牌的池不受这些排除影响。

**具名机制池补正（2026-11-12）**。标志 676 在具名机制池可豁免。下水道之王 `JAIL_831` 因此混入了标准和狂野的战吼、发现候选。根据 Firestone 的全局禁表，将下水道之王、奇利亚斯豪华版3000型 `TOY_330` 和破碎的巨龙之魂 `CATA_EVENT_110` 纳入按 ID 的排除。只有普通生成与按机制筛选应用该排除，指定牌号的池仍按原规则查询。[四个来源的对照](firestone-parity-checklist.md#具名机制池的全局禁配)

**竞技场禁配补正（2026-12-02）**。黑暗帝国轮次的两个地下竞技场原片分别显示死亡脚步与虚空经文可以发现围攻城门。将 `TLC_EVENT_400` 从竞技场普通生成的单卡禁配移出，由法术资格、职业及赛制照常裁剪。竞技场额外禁配由 14 张降为 13 张。 [两次实际发现](firestone-parity-checklist.md#围攻城门的选秀与场内发现)

**休眠随从补正（2026-12-03）**。玛瑟里顿 `BT_850`、黑暗之主 `LOOT_526` 从全局禁配移出。两张在 `256589` 与 `258741` 的卡表均没有 676。前者有传奇商贩的具名狂野原局，两张均有多来源的 Firestone 构筑出选与实选记录。开发者明确说明会自行苏醒的休眠随从可被随机召唤，黑暗之主受随机召唤和进化限制。两张都依赖打出的战吼为自己建立唤醒条件，直接随机上场的候选排除这两个卡号。普通发现、生成进手或进库继续按职业与赛制筛选。已知牌库、手牌或墓地实体按各来源的实体证据处理。 [Liv Breeden 的答复](https://www.reddit.com/r/hearthstone/comments/fksv51/comment/fkumbrc/) · [玛瑟里顿官方牌面](https://hearthstone.blizzard.com/en-us/cards/58549-magtheridon) · [两张牌的原局与统计](firestone-parity-checklist.md#玛瑟里顿与黑暗之主的候选范围)

**需要特别关注**（用户要求额外注明；用户看过这几点仍选 Firestone，若改口再调）：

1. 与 HDT、CardDefs 分组标签、官方说明的差异（按 19.3.2 实际规则）：Firestone 现行有五道闸，灌注、兆示两道是公开源码（16.12.8）之后加的。成员按它参考数据的 `mechanics` / `referencedTags` 判定，与 CardDefs 256589 的标签逐张相同：克苏恩组是未命名标签 3633（可收藏 31 张）；迦拉克隆组是未命名标签 3623 的 22 张，加克罗斯·龙蹄 `DRG_099`（Firestone 参考数据给它 GALAKROND 机制；它作为候选另被 Q25 的标志 676 排除，这里只影响放行）；灌注是 IMBUE（3626，含被引用的标签）19 张；兆示是 HERALD（4309，同上）21 张；异虫、星灵、人族各 17、17、14 张。与官方说明不同的有两处：发掘不设闸（HDT 设了，没有依据）；扮演派系英雄不算放行，只看起始牌库里的派系牌（`SC_004`、`SC_400`、`SC_754` 作为牌在起始牌库里照样算）。人族三张星舰组件 `SC_405` / `SC_406` / `SC_409` 永远可生成，与设计师说明一致。起始牌库里有卡库查不到的牌时，克苏恩、迦拉克隆、星际三派系当作放行，灌注、兆示跳过这张。
2. 标准模式受限张数：灌注 19 张、兆示 21 张，共 40 张；克苏恩、迦拉克隆、星际三派系都只在狂野。
3. 起始卡组未知时按职业猜，用户 2026-11-07 09:55 明确确认照 Firestone，不按 U-7（拿不准就不显示）收起。规则：克苏恩、迦拉克隆一律不出；灌注除恶魔猎手、术士、战士外都放行；兆示只对死亡骑士、恶魔猎手、潜行者、萨满、术士、战士放行；星际按职业猜派系（异虫：死亡骑士、恶魔猎手、猎人、术士；星灵：德鲁伊、法师、牧师、潜行者；人族：战士、圣骑士、萨满）；职业也未知时都不放行。对手侧通常不知道起始牌库，所以对手的随机生成候选基本都走这一条。

**问题**：有几组牌只有在起始牌库里有同组的牌时，才会被随机生成、发现或变形出来（见 Q4）。官方只给了规则，没有给名单；HDT、Firestone 和游戏数据 CardDefs 256589 的名单互不一致。本项目现在完全没有这个条件，这些牌在任何卡组的候选池里都会出现。要定每一组的名单。涉及克苏恩、迦拉克隆、灌注、兆示、星际的三个派系（异虫、人族、星灵），以及只有 HDT 限制的发掘。

**已证实事实**：

- 官方说明：31.0 补丁说明了克苏恩、迦拉克隆两组。31.4 补丁说明了星际派系，解锁条件是起始牌库里有一张该派系的牌，或者你正在扮演该派系的英雄（`SC_004`、`SC_400`、`SC_754`）。设计师 2025-01-17 说明人族三张星舰组件（`SC_405`、`SC_406`、`SC_409`）例外，可以被找到。灌注只有 ClayByte 的回复（起始牌库至少一张灌注牌）；兆示只有 wiki 转述的私信；发掘没有任何说明。
- CardDefs 有三个没有名字的分组标签，成员与官方描述逐张吻合：克苏恩组 31 张（28 张强化克苏恩一类的牌，加克苏恩的两个版本和克苏恩的眼柄），迦拉克隆组 22 张（12 张祈求牌、5 张卡面引用祈求的牌、5 张迦拉克隆英雄），兆示组 21 张。另有灌注相关标签 20 张（包括 ClayByte 点名的三张），三个派系标签分别是 17、14、17 张。克罗斯·龙蹄 `DRG_099` 不在迦拉克隆组里。
- HDT 没有克苏恩组；它判断灌注用的标签没有任何牌带，等于不生效；兆示只限 14 张；限制了没有依据的发掘；没有人族例外和“扮演派系英雄”的条件；看的是当前牌表，不是起始牌库。Firestone 的公开源码（2026-02）早于兆示，没有灌注、兆示、发掘的限制，标准模式一张都不限；它把克罗斯·龙蹄算作迦拉克隆组；起始卡组未知时按职业猜派系。
- 影响面：标准模式只涉及灌注 20 张和兆示 21 张，共 41 张；其余各组都只在狂野。

**当前口径**：见上方“实施”。点名具体卡牌的池、区域池（牌库、手牌、墓地、起始手牌等）与拼装不受这五道闸影响。换 build 时按上述标签从 CardDefs 重生成名单，Firestone 换版本时请线程 G 复核五道闸（补丁日 SOP 5c）。

**未决及所需证据**：三个分组标签的含义只能从成员推断；兆示、灌注的解锁范围没有一手说明；五张迦拉克隆英雄解锁后能否被生成、喜悦的枭兽 `EDR_940` 算不算灌注组、新版克苏恩的相关牌，都没有说明。日志只能提供反例，也就是起始牌库没有本组的牌，却生成了本组的牌。

可选做法：

- 甲：按 HDT 的标签口径。标准模式实际只限 14 张兆示牌。
- 乙：按 Firestone。标准模式一张都不限；起始卡组未知时按职业猜派系，这一部分不符合 U-7。
- 丙：维持不实现。
- 丁：按 CardDefs 的分组标签逐组列出精确卡牌 ID，再按官方与设计师说明修正：人族去掉三张例外；当前英雄是该派系的英雄牌时也算解锁；发掘不限；克罗斯·龙蹄不算迦拉克隆组，它是否永久不生成交 Q25。每组的解锁集合等于受限集合，只看起始牌库。换 build 时从 CardDefs 重新生成名单，成员数变化由测试报警。对手的起始牌库不知道时，含受限成员的候选池按 U-7 整块不出。

**建议**：丁。它是唯一在每一组都与现有一手说明一致的做法；甲在标准模式基本无效，乙在标准模式一张都不限，丙会让标准模式 41 张牌在不可能出现时照样列为候选。实现在宿主侧的生成池计算里，不增加界面体积，约 1–2 天。如果用户掌握实战行为，以实战为准。

**不裁定时**：维持现状，不实现起始牌库条件。

**关联 B 编号**：—

### Q25 带“不进普通随机生成”标志、但没有官方说明的牌要不要排除

**状态**：已裁定（第九轮丁），已实施（2026-11-07，`54d1e741`）

**裁定**（用户 2026-11-07 第九轮）：丁。按标志 `DONT_PICK_FROM_SUBSETS`（676）从普通随机生成里全部排除（build 256589 共 78 张可收藏牌，今后的新卡随卡库版本自动跟进），三符文、泰坦等现有规则照旧；点名具体卡牌或机制的池不受影响。

**反例规则**：以后任何一份日志出现带这个标志的牌由随机生成效果产生，就把这张牌改回候选（在排除里单独豁免），并在本节写明证据：日志文件、对局与实体。补丁日 SOP 另有一行提醒。

**问题**：CardDefs 有一个标签 `DONT_PICK_FROM_SUBSETS`（编号 676，字面意思是“不从子集里挑选”）。build 256589 有 78 张可收藏牌带它，其中 62 张能找到官方或开发者说明它们不能被随机生成，另外 16 张找不到任何说明。要定的是：这 16 张，以及今后新出现的带标志牌，是否按这个标志从普通随机生成的候选池里排除。点名具体卡牌或机制的池不受影响。

**已证实事实**：

- 78 张里有泰坦、古神、奇闻与奇闻+、任务、任务线全部成员，以及三符文的奥迪尔隔离区 `BE_780`、构筑时另组备牌的牌、对战开始时破碎的牌、重放类法术、克罗斯·龙蹄 `DRG_099`、克苏恩的子嗣 `BE_014`。能找到说法的 62 张，说法全部是“不能随机生成”，没有一张相反。
- 这个标志只能当作“排除”的充分信号，不是完整禁表：官方禁止随机生成的 16 个三符文身份里只有 `BE_780` 带它，克苏恩组、迦拉克隆组也不带它（它们另有分组标签，见 Q24）。
- 暴雪社区经理于 2024 年 3 月 22 日在 X 上确认星空投影球 `TOY_378`、舞动全场 `ETC_079` 不能被发现或生成。官方 2019 年的文章写明任务不能被随机效果生成。快刀乱斩 `JAIL_500` 的官方答复见下文，当时克苏恩，破碎之劫 `DMF_254` 的声明来自 wiki 转引。
- 第九轮改动前，普通随机生成只排除泰坦、古神、奇闻、奇闻+和三符文，78 张里已排除 28 张。此次裁定补齐任务、四张手写禁配法术及其它带标记的牌。现行规则见下文。
- HDT、Firestone 都不读这个标志。HDT 用自己的规则排除 78 张里的 70 张，剩余 16 张里排除 14 张（不排除 `DRG_099`、`BE_014`）。
- 本机 6 份日志里出现过 18 种带标志的牌，全部来自复制、从牌库或手牌取牌、复活或“变成指定的牌”，没有一次来自随机生成。这只说明没有反例。

**当前口径**。普通随机生成排除泰坦、古神、奇闻、奇闻+、任务、带 `DONT_PICK_FROM_SUBSETS`（676）的牌、三符文牌，以及 `TOY_378`、`ETC_079`、`DMF_254`、`JAIL_500`、`TOY_330`、`CATA_EVENT_110`、`JAIL_831`。点名卡号的池按自己的名单。具名机制池按本题的标志豁免及 Q24 的具名机制池补正处理。直接上场的休眠限制及竞技场额外禁配见 Q24。

**未决及所需证据**：第九轮裁定时有 16 张缺少现行禁配的点名说明，包括任务线 10 张、构筑时另组备牌的 `ETC_080`、`TOY_330`、`JAIL_831`，破碎的巨龙之魂 `CATA_EVENT_110`、`DRG_099` 和 `BE_014`。官方明确点名普通生成资格即可作为规则依据。反例需能定位对局版本、普通生成的来源实体和实际候选或产物。

12 月 2 日复核发现，乐队经理 `ETC_080` 在 `36.0.3.247416` 尚无标签 676，`36.2.0.248348` 已是 `DONT_PICK_FROM_SUBSETS=1`，`37.2.0.258741` 仍保留。ClayByte 在 25.6 首发日说明，若在对局中随机获得乐队经理，仍使用该玩家剩余备牌。这条答复没有指明生成来源，早于本次查到的客户端标签变化。同期官方公告直接说明竞技场不能选秀此牌，34.2.1 热修说明修正的是乐队经理自身战吼从备牌取牌的范围。 [开发者原答](https://www.reddit.com/r/hearthstone/comments/11rbzgr/comment/jc7z4ld/) · [25.6 公告](https://hearthstone.blizzard.com/en-us/news/23921496) · [34.2.1 热修](https://us.forums.blizzard.com/en/hearthstone/t/3421-hotfix-patch/155101) · [247416 卡表](https://github.com/HearthSim/hsdata/commit/cc80e8aa220f39632c9c742f8587265f7569c5ef) · [248348 卡表](https://github.com/HearthSim/hsdata/commit/51a0fc969353e1deae96aff363a8c9a4eb9eb388)

`258741` 的克苏恩的子嗣 `BE_014` 同样带 676。已复核的两张牌发现记录都能追到原有实体，另有公开聚合列出疑似普通生成的来源。当前继续按本题裁定筛普通收藏池，并用逐局材料验证蛙生、命源、扎罗格的王冠和狡诈拷问者。 [两张牌的逐局证据](firestone-parity-checklist.md#克苏恩的子嗣与乐队经理的普通生成资格)

12 月 3 日补到快刀乱斩 `JAIL_500` 的官方答复。炉石团队明确其不能随机生成，并点名尤格-萨隆和谜之匣两个来源。258741 卡表仍为 `676=1`，这两张来源在标准、狂野和两种竞技场的 176 组双语生产查询均排除此牌。ClayByte 另确认星空投影球仍可从当局已施放记录重放它，投影球完成后才结束回合。 [炉石团队答复](https://www.reddit.com/r/hearthstone/comments/1tux9zu/comment/or9s5u1/) · [ClayByte 答复](https://www.reddit.com/r/hearthstone/comments/1u1iejq/comment/oqqbm2l/) · [258741 卡表及回执](firestone-parity-checklist.md#三张法术的随机施法候选)

可选做法：

- 甲：按标志全部排除，今后的新卡随卡库版本自动跟进。
- 乙：只排除有一手依据的 62 张，剩余 16 张照常作为候选。
- 丙：按组裁定。
- 丁：在甲的基础上写明反例规则：按标志排除；以后任何一份日志出现带标志的牌由随机生成产生，就把这张牌改回候选，并在本文件写明证据。三符文、泰坦等现有规则照旧保留。

**建议**：丁。标志是游戏自己的数据；能核对的 62 张全部与官方说法一致，剩余 16 张里 HDT 也排除了 14 张。按 U-7，把游戏数据标为“不挑选”、又没有任何说法证明能出现的牌列为候选，正是在显示拿不准的信息；反例规则保证实战优先。标志随卡库版本自动提取，新卡不用逐张裁定。

**不裁定时**：剩余 16 张维持现状，照常作为候选。有一手依据的任务 30 张与 4 张单卡不需要裁定，D 随 `cards/db.rs` 交接后的那批补上排除。

**关联 B 编号**：—

### Q26 过去系列的随机生成是否排除“当前标准里有同名牌”的旧版本

**状态**：已裁定（第九轮甲），已实施（2026-11-07，`54d1e741`）

**裁定**（用户 2026-11-07 第九轮）：甲。“来自过去”的随机生成排除当前标准里有同名可收藏牌的旧版本，标准、狂野对局与过去来源的奥秘一并适用。用户要求特别列明：被排除的旧版本逐张列在 [Q26 名单](card-support-q26-past-excluded.md)（卡号、卡名、对应的标准同名牌），**后续可能需要重新裁定**；日志一出现这类旧版本由“来自过去”的效果产生，就回到本节重新裁定。

**问题**：23 个“来自过去”的来源（例如先知者沃 `TIME_013`、操控时间 `TIME_857`、时光之末迪斯科 `WON_040`）从 38 个过去系列里取候选。有一类旧版本属于过去系列，但当前标准的核心系列里有同名重印版，例如经典系列的闪电箭 `EX1_238` 与核心系列的 `CORE_EX1_238`。游戏生成“来自过去”的牌时会不会排除这类旧版本？这决定悬停这些来源时，候选列表要不要列出它们。

**已证实事实**：

- 规模：全部可生成的过去系列可收藏牌共 5,047 个卡名（裁定前按当时的普通生成限制算；Q24、Q25 实施后为 5,011 个卡名，同名旧版本仍是 256 个），其中 256 个属于这类旧版本，对应的标准版本全部在核心系列。
- 本机 6 份日志（171 局天梯）里，9 个过去来源留下了 84 个已揭示的结果，其中 83 个可计入统计（先知者沃 45 个、操控时间 26 个、其余 12 个）。没有一个是这类旧版本，也没有一个是当前标准的牌。每个结果都在项目按当次职业算出的候选池里；重算的候选池与项目原生程序的回放收据逐 ID 一致。
- 如果游戏不排除，这 83 个结果预期应命中约 4.6 次，全部避开的概率约 0.81%。主要证据来自一局里先知者沃的 15 次发现（单独约 3.0%）；其余来源合计约 50%，提供的信息很少。
- 已出现的结果里有 6 张另有已退出核心系列的重印版，照常出现。所以如果游戏确实排除，依据是“当前标准里有同名版本”，不是“曾经进过核心系列”。
- 狂野对局只有 3 个结果，过去来源的奥秘（时光之末迪斯科）没有样本。

**当前口径**：过去系列池不出当前标准里有同名可收藏牌的旧版本（逐张见 [Q26 名单](card-support-q26-past-excluded.md)），卡库与金标夹具同一口径；同名按当前语言卡库的卡名比（zhCN 比中文名、enUS 比英文名），build 256589 下两种语言排除的旧版本逐张相同；这份名单只对精确 build 成立，过去系列池只在卡表确定就是 build 256589 时给，按 `latest/` 别名下载、build 只是估计的卡表不算（H-103，见 Q10 已知边界）；标准轮换或补丁日按 SOP 第 5b 行复核名单，两种语言都要对一遍。

**未决及所需证据**：这是统计倾向，不是证明，而且假设游戏在候选池里均匀抽取。最有用的补充日志：德鲁伊打出平行现实 `TIME_707`；狂野对局里打出时光之末迪斯科；更多先知者沃的发现。

可选做法：

- 甲：排除。在过去系列池里去掉当前标准里有同名可收藏牌的旧版本，标准和狂野对局都适用，过去来源的奥秘一并排除。例如萨满的先知者沃候选从 68 个变为 63 个。
- 乙：维持现状，继续列出这类旧版本。
- 丙：只在标准对局排除，或者照常列出但另加标注。前者没有证据支持两种格式口径不同，后者要改界面。

**建议**：甲。按“实战优先”，实战样本与现状冲突：如果不排除，本机日志里应出现约 4.6 次，实际一次也没有，出现这种结果的概率约 0.8%。强度要如实说明：证据主要来自一局、一个职业，狂野和奥秘没有证据。以后的日志只要出现一次这类旧版本（尤其是在狂野或奥秘里），就回到这里重新裁定。

**不裁定时**：维持现状，继续列出。

**关联 B 编号**：—

### Q27 用户第十二轮裁定：Firestone 真缺口 40 族与父规则不覆盖的 17 族衍生

**状态**：已裁定（第十二轮），已落地（雷斯 / 瓦洛 `ae838c22`；其余各组随 D-57 `e11fd58e` 入库，2026-11-08；条件提示的界面标记随 B 第十二轮界面 `96227254`）；合并后补的修正随 `094f7f5b` 入库；卡文只写“牌”的 68 条生成 / 发现池不再限定随从 / 法术 / 武器随 `afd15228` 入库（见 Q8 卡牌类型口径）

**裁定**（用户 2026-11-07 19:40 裁定，线程 C 19:42 转达）：Firestone 真缺口 40 族 / 47 张**全部做**，“起始牌库”10 张**做**条件提示。转达要点（节录，省略了「你 16:03 拿到初筛后标过」「照你 15:45 的“若做”方案——」两处过程性说明）：“40 族分三组（G 对 Firestone 19.3.2 `libs/game-state/src/lib/services/cards/*.ts` 逐卡预筛的 40 族表）：1. 规则数据 17 族：你直接做（`genPool` / `poolRules` / `deckAffect` 等），规格按 G 的表。2. 要解析器新标签 / 事件 15 族：你写解析器规格给 A，照 Q8 / A1-11 的分法（A 只做 `power.rs` 转发，你接消费侧）。3. 新计数器 8 族：你做，要 `CountersVM` 字段的话占 `types.rs` 一格，能并进 D-49 或 5b 就并。”“疑似已有处理 37 族里有 17 族要确认父规则是否覆盖衍生，也请顺带核掉，真没覆盖的并进第 1 组。”“起始牌库 10 张（`WW_0700`、`DEEP_020`、`DEEP_037`、`WW_010`、`WW_401`、`WW_815`、`WW_824`、`WW_337`、`WW_392`、`JAIL_806`）：只在我方导入卡组且可靠时出，另起标题列起始卡组里的重复牌 / 法术，复用条件区块；标题文案找 B 定稿。”C 20:02 另定：“已有处理、不用改”的族也要写依据（现有哪段代码、哪条用例），审计里按“已有处理且有证据”算。

**实施**（分组、做法与落地位置；逐族依据是 Firestone 19.3.2 `libs/game-state/src/lib/services/cards/<卡>.ts` 各卡模块与 `related-cards/dynamic-pools.ts` 的公共过滤，各族的代码位置与用例见下表）：

| 组 | 族 | 做法 | 落地提交 |
| --- | --- | --- | --- |
| 已落地 | `CAP_806` 雷斯·范盖斯特（复生历史池）、`EDR_487` 瓦洛（黑暗之赐历史池） | Q8 历史池，消费侧按 A1-11 五个实体标签现算；对手瓦洛还原不了任何一件就整块不出（H-88） | `ae838c22`（D-51）；用例 `crates/hm-core/tests/q8_history_pools.rs` |
| 已有处理且有证据（4 族 + `BE_781` 的 6 张衍生，不改） | `FIR_919` 永燃火凤、`CATA_570` 莫卓克、`JAIL_502` 狂乱报警机、`TIME_EVENT_998` 时光卫士露妮、`BE_781t5/t6/t7/t11/t13/t15` | 火凤 = 现有“本回合出牌”计数器（`played`，HDT 口径，被反制也计）；莫卓克与 6 张吞噬者衍生 = 现有抽牌来源标记 `entity_drawers`（任何公开 POWER / TRIGGER 块的抽牌都记来源，不猜身份）；报警机 = 换进对手手牌的实体以已知卡号显示，手牌换控另有 `stolen` 标记；露妮 = 回来的随从按身份未知的生成牌显示，Firestone 同样不猜 | 无需提交；代码位置与用例见逐族账证据表（只在维护者本机） |
| 规则数据（10 族） | `CATA_616` 戈隆巨人、`EDR_812` 畸怪符文剑（`lastPlayed`，同 `BOT_434`）；`TIME_714` 时光领主埃博克（`oppPlayed` + `playedLastTurn` + `MINION`，同 `WW_053`）；`BE_588` 米米尔隆（静态观测名单 288 张 + `playerClassOrNeutral: true`——名单是 Firestone 19.3.2 `discover-offerings.json` 全体玩家合并的观测、各职业混在一起，卡文「发现一张完美的针对牌」没写任意职业，按发现通用口径只列本方职业与中立的牌，本方职业还没解析出来时整块不出（U-7，H 01:21 (b)）；日后 Power.log 或 Firestone 观测里出现跨职业样本（同一英雄发现到既非本职业也非中立的牌）就去掉这个键改回全名单，`rule_tables` 的 `mimiron_exact_ids_keep_the_player_class_trim` 会红、随之改）；`BE_781` 腐臭吞噬者（`ids` 19 张变形目标）；`CORE_ETC_111` 商品卖家、`JAIL_448` 崩坏的卡洛夫、`JAIL_986` 慌乱的造假者（`costState`）、`CORE_WON_145` 具象炉石（各一条 `genPool`）；`JAIL_851` 摩洛克·福尔摩斯（genPool `ids` 固定身份 = 幸运币 `GAME_005`，不走 `oracles`） | 写进 `data/rules/*.json`，不改解析器；点名的卡登进 `fixtures/rules/rule-cards.json`，`repo_rules_load_clean` 计数同步 | `e11fd58e`（D-57，2026-11-08） |
| 解析器转发（A1-15）+ 消费侧（7 族） | `BE_036` 纯净圣母（POWER 块关事件带 `Target=` 与手牌 `ZONE_POSITION` 快照 → 目标 −5、左右每隔 1 位少减 1；对手手牌费用修正字段进 `types.rs`，界面 “−n” 归 B）；`CATA_697` 恶念变异体（PLAY 块 `Target=` 实体 id）；`CATA_720` 战争大师黑角（`SUB_SPELL_END` DeckBurn prefab → 双方牌库 ≤2 费清单行标为已离开）；`CATA_897` 宝石囤积者、`TLC_109` 遗宝挖掘工（块发起实体 id）；`EDR_950` 锐目侦察兵（`USE_ALTERNATE_CARD_TEXT` 955 + 已转发的 `TAG_SCRIPT_DATA_NUM_6` → 我方牌库顶）；`MEND_304` 塔雅·陆行（计次改读解析器已转发的玩家标签 `EXTRA_ANIMAL_COMPANION` 4629，不数 POWER 块；驯服宠物 / 雷象 / 自由漫步的升级按 `CATAFX_TamePet_Reveal_*` 的 `SUB_SPELL_END` 记账，见 Q17 第十二轮段） | 解析器转发（A1-15，`log/power.rs`：POWER 块关事件、`SUB_SPELL_END` 特效名、块发起实体、955 / 1078 标签）已入库，D 接消费侧 | `e11fd58e`（D-57，2026-11-08） |
| tracker 消费侧（3 族，不改解析器） | `EDR_494` 饥饿古树、`CORE_RLK_086` 霜之哀伤（按宿主收集附魔 `EDR_494e` / `ICC_314t1e` 的 `TAG_SCRIPT_DATA_NUM_1` → 实体 → 卡号，列被吃 / 被杀的随从；`ATTACHED` 与 `NUM_1` 已转发，`ench_parent` / `script_data_num1` 原料已有，差消费侧）；`TIME_061` 越时因果（牌库顶 / 底标记整体反转） | tracker 新表 + 候选池 / 特例 | `e11fd58e`（D-57，2026-11-08） |
| 新计数器（7 族，占 `types.rs` 一格） | 现成计数器只登自动显示表：`EDR_477` 明根捕食花（英雄技能次数）、`EDR_941` 星涌术（友方随从死亡）；现成状态加新 id：`CATA_493` 地狱公爵（本局弃牌数）、`CATA_529` 贪婪的邪能钓鱼者（本局邪能法术施放数）、`EDR_526` 雷弗拉尔（本局打出次数）；tracker 新窗口量：`BE_721` 亚基巨怪（本回合连击牌数）、`TIME_047` 狡诈的郊狼（本回合敌方英雄受击次数） | 照 Q17 的落点（`CountersVM`、徽章、`specialCounters.json`、字典键）；与圣母的对手手牌字段合用一格 `types.rs` | `e11fd58e`（D-57，2026-11-08） |
| 条件提示（7 族 + 起始牌库 10 张；复用条件区块，按类标题键归 B） | 本局打出：`CATA_557` 希尔瓦娜斯的胜利；本回合学派：`CATA_EVENT_002` 怨毒焰魔；起始随从总费用 100：`CATA_213` 威拉诺兹；上回合没打出随从：`MEND_041` 年迈的荒语者、`MEND_043` 根心之石；牌库 ≥ 25 张：`JAIL_311` 顽强的防御者、`JAIL_456` P1CK-P0K3T；起始牌库 10 张（见裁定）：起始卡组里的重复牌 / 法术；卡组带指挥官碧阿崔克丝 `JAIL_397` 并入备牌区且选了牌时，起始套牌条件与威拉诺兹的起始随从总费用整块不出（并入的复制算不算起始卡组待真机对局定，L16）| 现有条件区块（`pop.conditionMet`）+ 卡组行标记；标题键 `pop.conditionStartDupes` / `pop.conditionStartSpells` 已定（B 20:02），其余按类的标题键也已定；只我方，条件数据拿不准时整块不出 | `e11fd58e`（D-57，2026-11-08） |
| 17 族衍生 · 规则数据 | `CAP_002e`（跟随足迹 `CAP_002` 的附魔，附魔本身没有中文名）、`EDR_463b` 控制藤蔓、`JAIL_201b` 一点那个、`TIME_038t1/t2/t3` 钟表先生克劳沃斯、`TIME_211t1` 永恒之井、`TLC_900e` 虫巢地图（复用父卡过滤器或各一条）；`END_000p` 青铜龙的祝福（`excludePlayerClass`，已核同时排本职业与中立）；`EDR_449p` 月亮的祝福（`costState` 新枚举：剩余法力 − 英雄技能费用 + 灌注层数）；`JAIL_504t3` / `t5` 暗金幸运币 / 卡扎库斯药水生成器（genPool `ids` → `JAIL_504t3p` 卡扎库斯药水，不走 `oracles`）；`EDR_271t` 生机树人（按 HSJSON 256589 新卡文“随机自然法术”：`anyClass` + `SPELL` + `NATURE`，不照 Firestone 19.3.2 的旧实现）；`TIME_EVENT_999t` 时间之沙（`SPELL` + `classOnly`；`SHATTERED` 4240 门槛可选）；`TIME_436t2` 未来的时光流汇（规则数据 + tracker 按创建者匹配最近入场随从） | `gen_pool_of` 精确 id 后只剥 `CORE_` / `VAN_`，token 后缀不继承父卡，所以要逐张登记 | `e11fd58e`（D-57，2026-11-08） |
| 17 族衍生 · 新实体标签 + tracker | `DISPLAY_CARD_ON_MOUSEOVER`（1078）→ `BE_055t` 阿扎达斯之锤、`EDR_454t` 恐怖的龙蛋、`TIME_704t` 上层精灵小学生；`TAG_SCRIPT_DATA_ENT_1`（4）→ `EDR_259e1` 乌索尔的光环（值是实体 id，反查卡号） | 两个标签由 A 转发（A1-11 格式，含 1078 的数值写法），tracker 记“实体 → 关联卡” | `e11fd58e`（D-57，2026-11-08） |
| 17 族衍生 · 已有处理 | `CATA_EVENT_110t3` 蓝色守护巨龙的精华 | 只 `publicTutor`，抽牌来源 `entity_drawers` 已覆盖 | 无需提交 |

分组按实施落点计数：已落地 2 + 已有处理 4 + 规则数据 10 + 解析器转发 7 + tracker 消费侧 3 + 新计数器 7 + 条件提示 7 = 40 族（`BE_781` 的 6 张衍生随本族算在已有处理行）。C 19:42 转达的「规则数据 17 / 解析器 15 / 新计数器 8」是初筛分组名，落地时按做法重新归类，不再沿用那套数字。

**问题**：线程 G 解包本机安装的 Firestone 19.3.2，对照本项目的规则表与 tracker，筛出 40 族（47 张）Firestone 有逐卡处理、本项目没有的牌，另有 17 族衍生牌父卡有规则但 token 后缀不继承。要定是否全部做、各自走规则数据、解析器转发还是新计数器，以及“手牌条件已满足”这类界面能力怎么给。

**已证实事实**：

- 第一批 15 族（G 19:52）：真正的新标签只有 `USE_ALTERNATE_CARD_TEXT`（955）；其余是新事件 / 块上下文：POWER 块结束事件（带 `Target=` 实体 id 与该控制者手牌的 `ZONE_POSITION` 快照；A1-15 只实现了块结束事件 `powerBlockEnd`，没有块开始事件）、PLAY 块 `Target=` 实体 id、`SUB_SPELL_START / END`（只转发白名单 3 个 prefab：`ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super`、`CATAFX_TamePet_Reveal_Super`、`CATAFX_TamePet_Reveal_Fadeout_Super`）、`ZoneBlockCtx` 的最内层块发起实体 id。7 族不需要解析器改动（3、4、8、9、10、13、14）。本机 2026-11-05 Power.log（build 255790）里用到的标签全部按名字打印（`ZONE_POSITION` 19,670 次、`ATTACHED` 2,302 次、`USE_ALTERNATE_CARD_TEXT` 392 次等），没有一次以数字出现；两类 TamePet prefab 与 DeckBurn prefab 本机没有样本。
- 第二批 8 族（G 19:56）：都不需要解析器改动；6 族本项目已有同口径计数器，只差登自动显示表或新 id；2 族要 tracker 新窗口量。差异：`CATA_529` Firestone 按打出记录（含被反制）计，本项目 `my_spell_schools["FEL"]` 按成功施放计（B2-15），与卡文“施放”一致；`EDR_477` 本项目读游戏自己算的玩家标签 `NUM_TIMES_HERO_POWER_USED_THIS_GAME`，比 Firestone 数事件稳。
- 第三批 17 族（G 20:00）：全部不需要解析器改动。第一批里 3 族（戈隆巨人、符文剑、埃博克）更正为现有 `lastPlayed` / `playedLastTurn` 过滤器即可。米米尔隆的“科技牌”没有游戏标签，Firestone 用服务端汇总的真实发现记录（云端文件里 `BE_588` 共 42,203 次 / 373 种 id，≥1% 的 21 张），这是随版本漂移的数据（Firestone 19.3.2 `libs/game-state/src/lib/related-cards/discover-offerings.ts` 的 `getDiscoveredCards`，只被 `services/cards/mimiron.ts` 调用）；本项目取其 288 张（删去 4 张英雄皮肤 `HERO_05*`，预审 G1-L1b-2）并按「本方职业 + 中立」裁剪展示（Firestone `mimiron.ts` 展示前同样过一遍 `canBeDiscoveredByClass(当前职业)`）。具象炉石在 Firestone 里恒给标准池，狂野局也是；本项目规则写死 `format: standard`，狂野局同样只给标准池（用例 `crates/hm-core/tests/r12_rule_data.rs::avatar_of_hearthstone_keeps_the_standard_pool_in_wild_games`）。福尔摩斯创建的牌一定是幸运币。
- 第四批 17 族衍生（G 20:03）：10 族是规则数据（多数复用父卡过滤器）；生机树人 `EDR_271t` 的 HSJSON 256589 卡文已是“亡语：获得一张随机自然法术”，Firestone 19.3.2 源码注释写明 37.0 改文而实现仍是旧的，所以按新卡文做；`END_000p` 已核 `rules/gen_pool.rs` 的 `excludePlayerClass` 同时排除本职业与中立，与 Firestone `fromAnotherClass` 一致；两个新实体标签在本机日志按名字打印（`DISPLAY_CARD_ON_MOUSEOVER` 240 次、`TAG_SCRIPT_DATA_ENT_1` 92 次）。
- “已有处理”7 行的核证（线程 D 子代理 L7，2026-11-07，逐族账证据表，只在维护者本机）：火凤、莫卓克、报警机、露妮、吞噬者 6 张衍生 5 行有代码位置与用例（莫卓克那条路径另有真样本：金标 `real-arena-underground-2026-09-10` 对手手牌 `drawerCardId: MEND_504`）；饥饿古树、霜之哀伤 2 行只有解析器转发与 tracker 原料表（`ench_parent` / `ench_cards` / `script_data_num1`），没有按宿主收集附魔再反查实体的消费侧，`genPool` / `deckAffect` / `crates/` 里当时也没有 `EDR_494` / `ICC_314t1e`（消费侧此后已随 `e11fd58e` 落地，见「当前口径」），G 19:52 的原文本就是“tracker 需要新表”。

**当前口径**：按上表分组落地。统一原则：候选拿不准整块不出（U-7）；解析器只转发、消费侧在 tracker / 规则数据；Firestone 落后于当前卡文时按卡文（生机树人）；Firestone 自己也不猜身份的（莫卓克、露妮）本项目同样不猜。饥饿古树、霜之哀伤的 tracker 消费侧已随 `e11fd58e` 落地（墓地反查表 `grave_entity_cards`，用例 `crates/hm-core/tests/r12_enchant_links.rs`）。

**未决及所需证据**：

- A1-15（`b489ccd6`）的五项解析器转发（POWER 块结束事件、`play_target_entity`、`SUB_SPELL` 白名单、`block_source_entity`、955）与 `DISPLAY_CARD_ON_MOUSEOVER` / `TAG_SCRIPT_DATA_ENT_1` / `SHATTERED` 三个实体标签都已入库；解析器 + 消费侧组与 4 族衍生的消费侧随第十二轮合并批（D-57 `e11fd58e`）落地，上表已填提交号。
- `types.rs` 排队（Q17 第 5a 批 `022e319c`、新计数器 7 族与圣母对手手牌费用修正 `e11fd58e`）、B 的按类标题键（随 `e11fd58e`）、卡组行「条件已满足」标记与对手手牌 “−n / +n” 角标（`96227254`）、饥饿古树 / 霜之哀伤的墓地反查（`grave_entity_cards`，`e11fd58e`）都已完成。
- 真机样本缺口：圣母 POWER 块的 `Target=` 与手牌位置、塔雅的玩家标签 4629 挂在哪个实体、TamePet / DeckBurn 的 `SUB_SPELL`、侦察兵的 `NUM_6` + 955、1078 / 4 两个标签、越时因果的顶底反转，本机日志里都没有样本或没有相关对局。
- 米米尔隆名单随 Firestone 观测数据漂移，补丁日按维护 SOP 复核（名单里混进的 4 张英雄皮肤已剔除，292 → 288；`hm-golden tests/rule_tables.rs` 有护栏不许生成池点名 `HERO_SKINS`）。
- `CATA_529` 被反制的邪能法术算不算：按施放（卡文），与 Firestone 不同，待真机样本。

**关联 B 编号**：—

### D63

D28 的 721 张是 Firestone 19.3.2 的协同高亮提取范围，按当次标准／狂野分桶。D63 冻结版登记了 687 张、734 个分支，包含 679 个可直接登记的卡号和 8 个需要新增过滤键的卡号。

| 提取分桶 | 提取 | 已登记 | 未登记 |
| --- | ---: | ---: | ---: |
| 标准 | 172 | 163 | 9 |
| 狂野 | 549 | 524 | 25 |
| 合计 | 721 | 687 | 34 |

下表记录这 34 张在 D63 提取时未登记的原因。D28 细化提到的 `JAIL_514` 属于无谓词、会整手高亮的情况；其余条目还有对局状态依赖、卡库标签缺失、占位谓词和过滤器表达能力等各自限制。这里的范围是悬停协同高亮，实战命中以及这些牌的其他功能按各自验收项跟踪。

| 分桶 | 卡牌 | 提取时未登记的原因 |
| --- | --- | --- |
| 标准 | `MEND_503` Surge Needle | `isLeyline` · LEYLINE_FRANCHISE_CARD_IDS ∪ 名字含 Leyline ∪ 占位机制（按名字猜，不收） |
| 标准 | `MEND_506` Mystic Runesaber | `isLeyline` · LEYLINE_FRANCHISE_CARD_IDS ∪ 名字含 Leyline ∪ 占位机制（按名字猜，不收） |
| 标准 | `JAIL_514` The Unseen Atlas | `no-predicate` · 无谓词（整区都亮，如 JAIL_514） |
| 标准 | `BE_337` Therazane the Earthmother | `hasSpellSchool` · BE_337 还看本局已施放学派（对局状态） |
| 标准 | `FIR_955` Emberroot Destroyer | `selfDamageHero` · Firestone 实现是 `input => false`（占位，什么都不亮） |
| 标准 | `DINO_416` Hollow Direhorn | `db-missing:mechanics:GENERATE_CORPSE` · 我方卡库 ∪ 补充表 ∪ 派生表的 `mechanics` 没有该值（GENERATE_CORPSE / LIBRAM 不在白名单）→ 扩白名单或等卡库升级 |
| 标准 | `TLC_436` Reanimated Pterrordax | `db-missing:mechanics:GENERATE_CORPSE` · 我方卡库 ∪ 补充表 ∪ 派生表的 `mechanics` 没有该值（GENERATE_CORPSE / LIBRAM 不在白名单）→ 扩白名单或等卡库升级 |
| 标准 | `END_026` Fragment of Nothing | `canTargetMinion` · Firestone `otherTags` TARGETS_*（hsjson 没有，白名单外） |
| 标准 | `TIME_063` Timelord Nozdormu | `fromLatestExpansion` · 最新扩展及其迷你包（随版本漂移） |
| 狂野 | `DED_501` Sunwing Squawker | `top` · 选择器依赖本局对友方随从施放过的最后一个法术 |
| 狂野 | `RLK_214t` Bound Soul | `lastAffectedByCardId` · 对局状态 |
| 狂野 | `AV_711` Double Agent | `fromAnotherClass` · 看玩家当前职业（对局状态） |
| 狂野 | `JAM_006` Cold Feet | `not` · `not(...)` 的内容无键可表达（含 `not(side(...))` = 对手侧） |
| 狂野 | `DAL_716` Vendetta | `fromAnotherClass` · 看玩家当前职业（对局状态） |
| 狂野 | `VAC_332` Sea Shill | `fromAnotherClass` · 看玩家当前职业（对局状态） |
| 狂野 | `VAC_440` Customs Enforcer | `not` · `not(...)` 的内容无键可表达（含 `not(side(...))` = 对手侧） |
| 狂野 | `WORK_028` Eternal Layover | `db-missing:mechanics:GENERATE_CORPSE` · 我方卡库 ∪ 补充表 ∪ 派生表的 `mechanics` 没有该值（GENERATE_CORPSE / LIBRAM 不在白名单）→ 扩白名单或等卡库升级 |
| 狂野 | `WORK_032` Job Shadower | `selfDamageHero` · Firestone 实现是 `input => false`（占位，什么都不亮） |
| 狂野 | `RLK_570` Ghoulish Alchemist | `isConcoctionRelated` · Firestone 自定义（固定 cardIs 列表，本版未展开） |
| 狂野 | `GDB_121` Foreboding Flame | `notInInitialDeck` · 我方 `notInInitialDeck` 键表示「成功打出的来历」，区域匹配里恒不中（H 09:58）；不可表达 |
| 狂野 | `SC_002` Infestor | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_004hp` Ravage | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_008` Hydralisk | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_009` Lurker | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_011` Creep Tumor | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_012` Roach | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_018` Viper | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_021` Evolution Chamber | `db-missing:races:ZERG` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SC_764` Sentry | `db-missing:races:PROTOSS` · 我方卡库没有 ZERG / PROTOSS / TERRAN 种族值（Firestone 走 classGroup 机制，白名单外） |
| 狂野 | `SW_411` SI:7 Informant | `isSi7` · Firestone 实现是 `input => false` |
| 狂野 | `SW_417` SI:7 Assassin | `isSi7` · Firestone 实现是 `input => false` |
| 狂野 | `TID_098` 纳迦侍从 | 当时缺少“能指定友方随从”的卡库标签。现已接入。在狂野录像里，光铸远征军同时给了纳迦侍从和智慧圣契。重建这手牌后，悬停侍从会高亮智慧圣契。[卡文、五张手牌与实测](firestone-parity-checklist.md#光铸远征军与同批入手的纳迦侍从) |
| 狂野 | `TOY_386` Giftwrapped Whelp | `not` · `not(...)` 的内容无键可表达（含 `not(side(...))` = 对手侧） |
| 狂野 | `WW_430` Tae'thelan Bloodwatcher | `notInInitialDeck` · 我方 `notInInitialDeck` 键表示「成功打出的来历」，区域匹配里恒不中（H 09:58）；不可表达 |

后续补录依据为 Firestone 19.3.2 安装包中的 `CONCOCTIONS` 和 `CONCOCTION_GENERATORS`。
Ghoulish Alchemist（`RLK_570`）对本方已知手牌与可靠牌库应用这两份表的十个明确卡号，不按名字匹配。
补录后 D63 冻结版规则表覆盖 688 张、735 个分支；后续活牌池与协同高亮扩展已将 `data/rules/highlights.json` 扩至 914 条规则（893 显式 + 21 `sharedWith`，共 1,045 个分支）。上表保留 D63 冻结版的 34 张原始差额。
其中 `FIR_955`、`WORK_032`、`SW_411` 和 `SW_417` 的原选择器恒为 false，维持无高亮。

### D64

D28 的标准 30 张和狂野 164 张是 Firestone 19.3.2 两张创建者表的初筛范围。原表有三个注释行 `EDR_253`、`TSC_654`、`TSC_908`，有效初筛范围为标准 29、狂野 162。

找牌口径采用标准 16、狂野 37 个来源条目，去掉 `CORE_` / `VAN_` 别名重复及跨分桶重复后，`unreliableCreators` 实际登记 50 个键。现行表另有 32 个显示父卡映射（`deckModel.json` `creatorDisplayParents`）和 6 个独立悬停排除项。D64 增加 103 个精确键的定牌池，包含后续扩展筛出的确定卡，范围与 194 个初筛条目有交叉。

悬停只用日志公开的创建者。创建者在不可信来源或独立排除名单时，保留可确认的创建者显示，隐藏关联池；显示父卡与底层来源判断各走自己的规则。仅召唤上场、随机发现、隐藏牌复制等情形按各自证据处理。`TTN_482` / `VAC_427` 缺少足够的确定池证据，`SW_450t` / `VAC_464t31t` 暂不新增规则。实现随 `6c3fecd3` 入库，实际对局见真机计划 D64 条目。

### 本轮已自行确定、无需裁定的事项

用户 2026-11-06 第三轮已同意这里列出的口径（C 21:54 转达）。

- `WORK_050t` 达拉然宣传单：HDT 高亮的是随从，但当前卡文是“抽两张法术牌”，按卡文处理。另一面 `WORK_050` 才是抽随从。
- `WW_402` 盲眼神射手：中文卡文同时写出两面（抽法术 / 抽纳迦），抽牌池取两者并集。
- 星灵、异虫、消耗残骸的牌：使用 CardDefs 256589 的精确标签成员（PROTOSS 3469、ZERG 3457、CORPSE_SPENDER 4058）列出 ID，不加入机制补充事实。这样候选池筛选按钮不会出现新的原始键名，机制补充文件（现已迁到 `crates/hm-data/data/card-mechanics.json`）也不用改。
- 法瑞克只有 `CORE_EDR_003` 这一个身份，抽牌池需要先按精确 ID 查表。
- 寒冰屏障 `EX1_295` 的触发条件（受到致命伤害）没有可观测的反证，维持“仅手动排除”。
- 狙击 `WON_018` 早已通过别名归到 `EX1_609`，能自动排除。此前把它算作缺规则，是统计脚本漏查了别名。
- 毒镖陷阱 `LOE_021`：用英雄技能使用次数标签的增量判定“对手用过英雄技能”，并加基线检查，避免重连快照误触发。2026-11-07 已实现：本局头一次按缺省 0 算，本局历史有缺口（重连等）时一律不判。
- 非公平游戏 `DMF_107`：只有确定奥秘方英雄在对手回合没有受伤时才排除；护甲被打掉也算受伤。额外回合、重连和中途接入的回合一律不判，宁可漏排除，也不误排除。2026-11-07 已实现：伤害按 `Meta=DAMAGE` 记，含被护甲吸收的部分；额外回合边界之后整段不判。
- 扰咒术 `tt_010`：要求奥秘方场上有空位才可能触发。项目现有 21 条“场上有空位”条件都用于召唤类奥秘，与 HDT 逐条一致。2026-11-07 已接线：解析器给出法术目标是不是随从后（`d3768d17`），我方法术以随从为目标、PLAY 封口且未被反制、奥秘方有空位时自动排除；以英雄为目标不排除。
- 清算 `CS3_016`（用户 2026-11-07 第九轮裁定乙）：“造成 3 点以上伤害”包含被护甲吸收的部分。英雄身上按生命值实际减少加护甲吸收量判；吸收量未知时照 U-7 不排除。已实施（`314a9a35`）：英雄身上按这一下的伤害值判（解析器给的伤害值本身含护甲吸收量），替换 `e0474c90` 只按生命值判的口径。
- Beaststalker Tavish（`AV_113`）的强化奥秘池取 9 张：HSJSON 256589 里名字以 Improved 开头的猎人奥秘正好 9 张，都只由 Tavish 生成，Firestone 也是这 9 张。项目现有的 6 张是按 ID 前缀猜的，没有来源。2026-11-07：奥秘助手已按这 9 张出候选（`a350ea8c`），9 张的触发规则镜像各自的基础版。
- 我方额外回合会误排除对手“在你的回合开始时”类奥秘（DEEP_000、DMF_123、AT_073、MAW_018），这是已在代码里确认的缺陷（`tracker/mod.rs` 回合切换处：`extra_turn` 分支触发 `SecretTrigger::EndMyTurn` 的那段），按 HDT 的做法修：只在奥秘方的回合真正开始时判定。2026-11-07 已实现：四张改挂“奥秘方回合开始”触发，正常交接与对手额外回合都判，我方额外回合不判。
- 星光雏龙 `TTN_718`、超时空鳍侠 `TIME_706` 的“起始手牌”包含这张牌自己：卡文没有写“其他”，HDT 也包含（Firestone 排除）。2026-11-07 已实现：取我方调度结束后的手牌（不含幸运币、按调度时的身份），调度还没结束、起手里有身份未知的牌、对手侧都不显示。
- 动物伙伴在对手侧只知道费用、不知道身份时：召唤伙伴的卡保持未知；升级卡本身显示“该费用的野兽”池，因为它的卡效就是随机野兽。
- 覆盖统计的误报：`Core_LOE_115`、`Core_UNG_072` 的真实 ID 就是混合大小写，项目剥前缀不区分大小写，已有规则会命中；`TIME_045` 的卡文只有“剧毒、复生”，不按 HDT 挂水蛭；`BE_017` 靠卡名兜底已经正确。
- 幸运币按既有口径属于“不在起始套牌”的牌；R20 的修复需要给它一条有证据的来源路径（见 Q13）。

## 附：对手原型的决定性信号例外（复审 H-27）

用户 2026-11-07 09:58 确认保留：对手原型“只在把握高时叫名”（第四轮乙）之下有一个例外。同职业里若有原型命中了权重不低于 3 的决定性信号卡（代码常量 `SINGLE_HIT_MIN_WEIGHT` = 3，例如任务卡），它可以压过同时过了置信门槛、但没有命中这类信号的第二个原型，照样叫名。代码不改，规则写在 `crates/hm-data/src/archetypes/db.rs` 的模块说明里；ROADMAP §4 D21 第 3 条同记。
