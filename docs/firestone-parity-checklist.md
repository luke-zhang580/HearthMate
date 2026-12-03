# Firestone 19.3.2 与 HearthMate 对照清单

基线为 Firestone 19.3.2 主包（`main.js`，下文行号均指向美化后的 Firestone 19.3.2 主包）与 `firestone-live-pools` 工作树。主包提取到 3,608 个不同的自有源码模块路径；六个异步 JS 块（块 64 提供共享卡库、衍生关系与枚举；115 是战棋战斗与卡牌规则；638 和 947 分别是战棋模拟与站位排列模拟的 worker，均依赖 64、115；703 负责回放解析，依赖 64；205 提供 Smithy 事件流编解码）已核对入口。模块索引与逐项原始取证 JSON / 构建回执均留存维护者本机归档（不入库，见 `docs/README.md`），本文仅保留对用户可见的行为结论与仓库外可复查的公开依据。

完成标准是功能超集。对照同一游戏版本和同一局面下能看到的信息、能执行的操作、刷新时机和失败表现。HearthMate 的布局和样式自行设计。截图用于量看图、读数、交互命中和遮挡，界面元素的像素值只用于定位实际问题。

每项关闭前记录两端入口、数据来源、行为差异和验证样本。优先完成标准、狂野对战和竞技场，战棋在这些模式之后推进。既有战斗模拟移除决定在代码中保留了实现限制。当前功能超集目标下，战棋模拟仍是一项缺口，需要可验证的模型、可读的结果和合适的公开数据。

## 核心子弹上膛触发后猎人拿到了什么

Kibler 在贫瘠之地的标准猎人对战战士。视频说明中的套牌码解出两张 DBF 69690（`CORE_AT_061`）。引月长弓（`SCH_279`，DBF 59233）和莫克纳萨将狮（`BT_212`，DBF 56694）都不在起始牌组。第六回合，猎人打出子弹上膛，接着施放追踪术并选中恶魔伙伴。这张被选中的恶魔伙伴来自牌库。[作者的套牌码和回合开始](https://www.youtube.com/watch?v=YPaoeW0DPAg&t=359s) · [追踪术的三个选项](https://www.youtube.com/watch?v=YPaoeW0DPAg&t=367s)

6:11 施放恶魔伙伴，随后手牌右端新增引月长弓。6:21 以击伤猎物指向对方英雄，手牌右端新增莫克纳萨将狮。6:26 猎人拿起引月长弓，装备后将狮留在手中。[恶魔伙伴和引月长弓](https://www.youtube.com/watch?v=YPaoeW0DPAg&t=371s) · [击伤猎物及入手变化](https://www.youtube.com/watch?v=YPaoeW0DPAg&t=381s) · [装备后的手牌](https://www.youtube.com/watch?v=YPaoeW0DPAg&t=390s)

Firestone 19.3.2 第 523432 行将三个版本的子弹上膛接到同一规则，生成池及对方暗牌提示均按猎人职业筛选，可以产生武器、随从等不同类型。使用随包卡库 256589，从发布库的对手卡牌详情入口分别查询原版、核心版和时光之穴版。三个版本逐项返回相同候选。标准 91 张，狂野 443 张，普通和地下竞技场各 80 张。引月长弓和莫克纳萨将狮都在现版狂野池，已轮出标准，本期两种竞技场池也均未收录。录像为玩家视角，对方客户端记录的暗牌实体与出牌详情显示仍须另行核实。时光之穴版的具名结果另见[狂野录像](#时光之穴子弹上膛在狂野生成暴风城吹笛人)。

2015 年的原版日志还给出了对手记牌需要的归属链。母卡实体 21 创建附魔 88，88 挂到猎人的玩家实体 2。随后施放爆炸陷阱时，酸喉的创建者和显示创建者都指向 88。此前记牌器只认识奔踏和天体生物学家的同类附魔，点击已经打出的子弹上膛会漏掉后来公开的牌。现在附魔记录实际母卡的卡号、实体及那一次施法。受控对手视角中，一张新手牌保持未知，同一手牌标记可查 91 张标准猎人候选。揭示后，引月长弓归到核心版；酸喉、莫克纳萨将狮归到第一次原版。第二次打出原版后，前两张移入先前施法结果，新揭示的食腐土狼单独归到第二次。这组样例专门复现多次施法，不占用逐卡对局取证名额。[附魔创建和挂载](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/10357.log#L10940) · [附魔触发及酸喉的创建者](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/10357.log#L11102)

附魔在场时，效果列表显示子弹上膛。悬停该行会检查施法者一侧可见的手牌和牌库里的法术。之前界面虽然传入了附魔实体，却沿用了母卡“打出前”的判断，施法后高亮为空。用双方各一张击伤猎物、对方另有一个随从的样例验证，对方的效果行只点亮对方那张已知法术；附魔离场时该行消失。

## 时光之穴子弹上膛在狂野生成暴风城吹笛人

PhoggedUp 在 2024 年 12 月发布的狂野法术猎录像附有 40 张起始牌的套牌码。HearthMate 解码得到两张时光之穴子弹上膛 `WON_023`（DBF 102546）和两张时光之穴走私货物 `WON_347`（DBF 105901）。原版与核心版子弹上膛、暴风城吹笛人均不在起始牌组。第三局约 16:46，第一个回合的常规抽牌从牌库揭示子弹上膛。[作者的套牌码和首回合抽牌](https://www.youtube.com/watch?v=Av4W_HJ1Jb8&t=1006s) · [暴雪卡库的时光之穴版](https://hearthstone.blizzard.com/en-us/cards/102546-lock-and-load/)

猎人第三回合 17:29 打出子弹上膛。17:34 可见准备施放的走私货物只给手中随机野兽 +2/+2。17:36 走私货物结算，同一回合内新增一张牌。17:38 手牌右端和 Firestone 手牌列表均可见 3 费猎人随从暴风城吹笛人 `SW_459`（DBF 64968）。之后才施放第二张拼布好朋友。这一先后顺序把吹笛人与拼布好朋友给出的动物伙伴区分开。[施放子弹上膛](https://www.youtube.com/watch?v=Av4W_HJ1Jb8&t=1049s) · [走私货物的卡文和出牌](https://www.youtube.com/watch?v=Av4W_HJ1Jb8&t=1054s) · [吹笛人入手](https://www.youtube.com/watch?v=Av4W_HJ1Jb8&t=1058s) · [暴风城吹笛人卡库](https://hearthstone.blizzard.com/en-us/cards/64968-stormwind-piper/)

37.2 随包卡库 `258741` 下，Firestone `19.5.8` 的该局职业与赛制查询返回 471 个候选卡号，HearthMate 为 443 个。两端均包含 `SW_459`，按牌名去重均为相同的 443 张。按录像重建中英文生产解析输入，施法方可见吹笛人由子弹上膛的附魔创建。受控对手视角中，产物在揭示前保持未知，揭示后只归入 `WON_023` 的当次出牌详情。录像没有公开 Power.log，重建使用分配的实体号及原版日志所证实的附魔标签结构。[原版日志的附魔结构](#历史原始日志中的七个生成来源)

早先查到的 2025 年法术猎与 2026 年任务猎分别含两张及一张 `WON_023`，帖子提供套牌码与打法说明。2025 年作者提到第一回合打出地幔塑型者的组合，原始牌库中已有两张地幔塑型者。2026 年的套牌由回复者发布，主帖的套牌未带子弹上膛。这两份记录用于确认可取证的套牌，具名结果采用上述有连贯牌序的独立录像。[2025 年的法术猎](https://www.reddit.com/r/wildhearthstone/comments/1jgsf2f/i_hit_top_1k_with_this_incredibly_complex/) · [2026 年的任务猎](https://www.reddit.com/r/wildhearthstone/comments/1qkvrsz/are_you_struggling_against_the_new_questlock_well/)

## 时光之穴末日灾祸在普通竞技场召唤战斗邪犬

DoseofCoffee 在 2023 年 12 月发布的普通竞技场完整选秀与对局中，最终术士牌表含一张末日灾祸，首局调度可见 5 费、3 点伤害的牌面。暴雪的 28.0 季轮换纳入时光之穴，构筑卡表中原版 `EX1_320`（DBF 23）归专家系列，重印 `WON_323`（DBF 103226）归当季可选的时光之穴。后续对阵死亡骑士时，约 2:04:37 又可看到这张牌从术士的牌库抽入，右侧牌库记录的同名一张随即变暗。[选秀后的牌表](https://www.youtube.com/watch?v=4BEiQ77BhR4&t=410s) · [首局调度牌面](https://www.youtube.com/watch?v=4BEiQ77BhR4&t=430s) · [本局抽牌](https://www.youtube.com/watch?v=4BEiQ77BhR4&t=7477s) · [暴雪竞技场轮换](https://news.blizzard.com/en-us/article/24008693/28-0-patch-notes) · [28.2 固定卡库](https://api.hearthstonejson.com/v1/190920/enUS/cards.collectible.json)

死亡骑士先打出无面腐蚀者 `DRG_076`。术士第七回合约 2:06:30 打出末日灾祸，指定场上已受伤的无面腐蚀者。约 2:06:33，目标显示受到 3 点伤害，术士一侧生成 1/2 随从，目标随后离场。2:06:39 的悬停牌面确认产物为恶魔猎手的战斗邪犬，直接证实术士可召出异职业恶魔。战斗邪犬在当季竞技场轮换中由核心版 `CORE_BT_351`（DBF 69586）代表。[无面腐蚀者出场](https://www.youtube.com/watch?v=4BEiQ77BhR4&t=7562s) · [伤害与召唤](https://www.youtube.com/watch?v=4BEiQ77BhR4&t=7590s) · [战斗邪犬牌面](https://www.youtube.com/watch?v=4BEiQ77BhR4&t=7599s) · [当年暴雪核心卡图](https://blizzard.gamespress.com/en-AU/Hearthstone-Year-of-the-Wolf-Core-Set-Press-Kit-60276)

37.2 随包卡库 `258741` 下，两端术士的普通竞技场生成池都包含核心战斗邪犬。Firestone `19.5.8` 返回 31 个卡号，HearthMate 返回 29 个，两端按牌名均为同样的 29 张。狂野仍保留渊狱魔犬希拉格的候选差异。按录像及原版 Power.log 的伤害与创建标签结构重建生产解析输入，中文和英文卡库都把战斗邪犬记入 `WON_323` 当次的召唤详情，归属为术士。重建使用分配的实体号，录像未公开该局 Power.log。[原版日志的击杀与创建](#历史原始日志中的七个生成来源)

## 永世巫师回溯后对手出牌详情展示哪两张法术

公开对局使用两张永世巫师（套牌码 DBF 119312，`TIME_002`）。潜行者第一次战吼得到菊花茶具（`TOY_514`）和审讯（`TLC_518`）。玩家回溯，重新打出永世巫师，最终手牌右端留下拟态（`EDR_522`）和横夺硬抢（`VAC_700`）。[第一次战吼](https://www.youtube.com/watch?v=GBGJm9ohOLM&t=825s) · [重打永世巫师](https://www.youtube.com/watch?v=GBGJm9ohOLM&t=843s) · [拟态和横夺硬抢](https://www.youtube.com/watch?v=GBGJm9ohOLM&t=849s)

Firestone 19.3.2 第 514313–514323 行按发动方职业筛选法术。随包卡库 256589 中，潜行者标准的 35 张候选包含审讯、拟态，狂野的 169 张包含全部四张，普通和地下竞技场各 33 张，仅包含横夺硬抢。录像属于较早的轮换。

按公开日志中的回溯快照顺序构造对手视角样例，两条时间线复用相同的两个手牌实体编号。现有发布版解析器在牌名尚未公开时保留两张未知手牌，第一次公开时将菊花茶具、审讯归给永世巫师，回溯时撤销这两项。第二次公开时，同一出牌详情只列拟态、横夺硬抢。保持打开的发布版详情窗口也随事件刷新，具名结果从两张变为零张，再变为新的两张。样例重现了录像中的牌序；作者未提供该局原始 Power.log。最初脚本用 Python 默认请求头请求卡图得到 HTTP 403，离线浏览器也将图片请求统一设为 404，当时仅核对了卡名回退。随后使用发布版实际的 HTTP 客户端和卡图下载函数，从默认 HearthstoneJSON 图源取得全部四张中文卡面。把同样的图片字节供给发布版悬浮层后，保持窗口打开，第一次显示菊花茶具和审讯，回溯后这组消失，重新公开时换为拟态和横夺硬抢。1366×768 视口中旧布局给两张结果预留了第三列空位，卡图只显示到 170×257。出牌详情现按实际占用的列排版，同一视口下四张中文卡图均以 256×388 解码、190×288 显示。两张卡左右外边距均约 33 像素。同面板的狂野 169 张法术候选仍按三列展示，能滚到第 169 张并关闭。游戏内双记牌器同屏仍待验收。

## 核心魔杖工匠直接生成闪电反射

Roffle 的标准萨满套牌码使用核心版魔杖工匠（DBF 111471，`CORE_SCH_160`）。15:06 从手中打出工匠，15:09 新增的 1 费闪电反射（`TTN_317`）在手牌中放大。15:11 记牌器把这张标成生成牌，同时牌库里仍有原来带的另一张。下一回合萨满打出闪电反射后才出现立体书。工匠的直接产物只有闪电反射。[工匠打出](https://www.youtube.com/watch?v=MzcU7skgql0&t=906s) · [闪电反射入手](https://www.youtube.com/watch?v=MzcU7skgql0&t=909s) · [下一回合](https://www.youtube.com/watch?v=MzcU7skgql0&t=940s)

Firestone 19.3.2 第 532095–532105 行对原版与核心版工匠共用发动方职业、法术和费用恰为 1 的条件。随包卡库 256589 的萨满标准池为 6 张，闪电反射已轮出；狂野 35 张，普通和地下竞技场各 6 张，这三个池均含闪电反射。

## 核心结网蛛两次亡语给猎人的野兽

2021 年 4 月的贫瘠之地标准对局中，猎人套牌码包含两张 DBF 69692（`CORE_FP1_011`）。10:56 法师以火焰冲击指向第一只结网蛛，当时猎人手中三张牌。10:58 结网蛛受到 1 点伤害并死亡，11:00 手牌最右新增 2 费狂野蟾蜍。11:30 猎人打出第二只结网蛛，12:04 它在攻击中受到 3 点伤害，舞动的眼镜蛇已出现在猎人手牌最右。[火焰冲击](https://www.youtube.com/watch?v=ApBSofuXrIg&t=656s) · [狂野蟾蜍入手](https://www.youtube.com/watch?v=ApBSofuXrIg&t=660s) · [第二只结网蛛](https://www.youtube.com/watch?v=ApBSofuXrIg&t=690s) · [舞动的眼镜蛇入手](https://www.youtube.com/watch?v=ApBSofuXrIg&t=724s)

Firestone 19.3.2 第 532296 行对应野兽随从池。以猎人和卡库 256589 查询，狂野 520 张候选含上述两张，当期标准的 143 张及普通、地下竞技场固定池各 95 张均不含这两张。录像中的标准属于 2021 年的轮换。

## 核心虚空幽龙史学家在手持龙龟时发现辟法巨龙

2025 年 5 月 Christian Hearthstone 的标准龙战对死亡骑士，作者套牌码中的史学家为 DBF 120172（`CORE_KAR_062`）。8:30 手牌里有史学家和两张龙龟，龙龟的种族是野兽和龙。8:36 史学家发动战吼，选项是棘嗣幼龙、辟法巨龙、受难的毁灭者。8:41 史学家已在场上，6 费辟法巨龙位于手牌最右。[手持龙龟](https://www.youtube.com/watch?v=tSWbYL5AyqE&t=510s) · [三个龙选项](https://www.youtube.com/watch?v=tSWbYL5AyqE&t=516s) · [所选的龙入手](https://www.youtube.com/watch?v=tSWbYL5AyqE&t=521s)

Firestone 19.3.2 第 524805 行的筛选为龙随从。以战士和随包卡库 256589 查询，标准 52 张、狂野 124 张，均包含该局的三个选项。普通与地下竞技场固定池各 36 张，三个选项中仅含辟法巨龙。

## 支配仪式召唤的三个随从和手牌复制

暴雪的基希克斯实机演示在 0:43 展开支配仪式。0:55 术士场上从左到右是 5/5 的具象炉石、8/8 的活体疫病、5/6 的指挥官碧阿崔克丝。术士手牌最右侧出现对应的三张复制，费用均为绿色的 1。录像是官方剪辑的演示局，没有提供原始日志。[选中的仪式](https://www.youtube.com/watch?v=BlcFmfabcC8&t=43s) · [三次召唤和手牌费用](https://www.youtube.com/watch?v=BlcFmfabcC8&t=55s)

Firestone 19.3.2 第 526790 行的来源是仪式衍生牌 `BE_090t2`。HearthMate 随包卡库 256589 按术士查询，标准 165 张、狂野 816 张，均包含录像里的三种随从。普通和地下竞技场固定池各 153 张，三者中只有具象炉石入池。

原先在受控狂野牧师对局里，三张复制即使能追到同一仪式且三次公开召唤都已记录，点任一暗牌仍列全部 817 个传说候选。现在按仪式实体和触发序号核对三次公开召唤，暗牌只列这次召唤的三种牌面。打出活体疫病后剩两种，再打出指挥官后只剩具象炉石。打包悬浮层逐次显示 3、2、1 张，卡面均标注生成时 1 费。若有两只活体疫病，第一张亮出后候选中仍保留活体疫病。另一个仪式只观察到两次召唤时，继续列完整候选，已确认的复制仍显示生成时 1 费。实际录像确认游戏结算；上述暗牌变化使用可控的对手视角日志验证。

## 12 个待核核心版本在哪些时期可取证

安插证据、可疑的侍应、污泥仆从各有独立的纳斯利亚堡版与核心版卡号。208182 的收藏牌表只有原版。自 208591 至 256589 的 65 份公开收藏牌表里，三个核心卡号始终都在系列 1810。早期写作 `PLACEHOLDER_202204`，从 248348 起写作 `CORE_HIDDEN`。同一时期雷纳索尔王子确实短暂回归标准，其核心卡号在 208591 的系列为 `CORE`，到 210640 已转入预留系列。三张牌现有的原版对局可以核对机制，仍缺能定位到预留卡号本身的特殊对局记录。[208182 收藏牌表](https://api.hearthstonejson.com/v1/208182/enUS/cards.collectible.json) · [208591 收藏牌表](https://api.hearthstonejson.com/v1/208591/enUS/cards.collectible.json) · [系列 1810 的名称和旧别名](https://github.com/HearthSim/python-hearthstone/blob/5259ec6c498428104132d7020a15bb6b3c9bdada/hearthstone/enums.py#L1588) · [暴雪公布的雷纳索尔回归时间](https://hearthstone.blizzard.com/en-us/news/24145858/30-6-patch-notes) · [三个印次的 258741 生产资格](#三个纳斯利亚堡预留核心印次在-372-的资格)

| 已核对历史范围的核心卡号 | 已核对的取证时间范围 |
| --- | --- |
| 子弹上膛 `CORE_AT_061` | 79904 收藏牌表中为正式核心，208591 时已转到预留系列。已取得该版的[具名对局结果](#核心子弹上膛触发后猎人拿到了什么)。[79904 牌表](https://api.hearthstonejson.com/v1/79904/enUS/cards.collectible.json) |
| 白骨幼龙 `CORE_ICC_027`、孱弱的掘墓者 `CORE_ICC_702` | 154203、154818、155409 的双语卡表都把两张列为正式核心。优先取 24.6 期间的标准原局，核心印次的具名产物仍待证。 [版本窗口与两张原版回放](#白骨幼龙与孱弱的掘墓者的核心印次) |
| 黑市摊贩 `CORE_WON_096` | 在上述 65 份牌表中，自 217964 起为正式核心。[217964 牌表](https://api.hearthstonejson.com/v1/217964/enUS/cards.collectible.json) |
| 虚无行者 `CORE_BT_321`、死亡脚步 `CORE_CATA_009`、空中悍匪 `CORE_DRG_024`、象牙骑士 `CORE_KAR_057`、武装教士 `CORE_ONY_022` | 237510 时均在预留系列，从 238003 至 256589 均为正式核心，可查这一时期的标准实战。死亡脚步在随包收藏牌表中只有这一版。[237510 牌表](https://api.hearthstonejson.com/v1/237510/enUS/cards.collectible.json) · [238003 牌表](https://api.hearthstonejson.com/v1/238003/enUS/cards.collectible.json) · [256589 牌表](https://api.hearthstonejson.com/v1/256589/enUS/cards.collectible.json) |

### 白骨幼龙与孱弱的掘墓者的核心印次

暴雪在 24.6 开放冰封王座卡牌临时进入标准核心，期限为官方公告所用日期 2022 年 11 月 1 日至 12 月 6 日新扩展上线。白骨幼龙的核心卡号是 `CORE_ICC_027`（95648），孱弱的掘墓者是 `CORE_ICC_702`（95750）。152904 只收录相应的冰封王座原版，154203、154818、155409 将两个新卡号都标为 `CORE`，11 月 29 日的 158725 与之后的 159202 已撤下这两个卡号的系列字段。窗口后段需以对局实际卡号确认印次。同期双职业竞技场用基础和经典等系列，24.6.2 补回基础牌。12 月 6 日轮换加入的是冰封王座系列。优先查前三个构建的标准原始日志。 [24.6 公告](https://hearthstone.blizzard.com/en-us/news/23852694/24-6-patch-notes) · [24.6.2 公告](https://hearthstone.blizzard.com/en-us/news/23874319/2462-patch-notes) · [25.0 公告](https://hearthstone.blizzard.com/en-us/news/23882860/25-0-patch-notes) · [双语固定版卡表与版本对账](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/window-sources.json)

| 原始回放 | 亡语及具名产物 |
| --- | --- |
| 白骨幼龙 `ICC_027`（42439），24769 标准天梯 | 实体 55 在玩家 2 一侧死亡，块 486 创建实体 181 夜鳞龙后 `GIL_190`，同方入手。两条创建者标签均指向实体 55。原始 XML 明文提供牌号，生产回放在手牌与对手已用牌的亡语详情中读回同一结果。 [原始 XML](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.choose_one_transform.hsreplay.xml) |
| 孱弱的掘墓者 `ICC_702`（42785），20457，赛制未知 | 实体 9 在玩家 1 一侧死亡，块 147 创建实体 76 哈多诺克斯 `ICC_835`，同方入手。生产回放按创建者标签和手牌读回相同实体。 [原始 XML](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.fatespinner.hsreplay.xml) |

20457 的 XML 未记录赛制、构筑格式及场景。日志转换入口已支持逐项省略缺失字段，有记录的构建号照常输出。9 个受控日志头和 3 份原件的转换检查通过。两份原件均用 258741 双语生产解析复跑。离线回放按原日志的时分秒锚定测试日，供已用牌详情查询当前对局。 [转换脚本](../scripts/hsreplay-xml-to-power-log.py) · [转换回执](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/converter-checks.json) · [两份原局回执](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/originals-production-confirmed.json)

两个核心印次在 258741 都标为 `CORE_HIDDEN`。各自与原版的现版身材、费用及亡语一致，白骨幼龙为 6 费 6/5 的龙和亡灵，掘墓者为 3 费 3/1 的亡灵。154203 白骨幼龙只有龙标签，掘墓者无种族。现版查询按四个来源、四种赛制、11 职业、双方及中英文复跑 704 组，和 Firestone 19.5.8 原回调的候选牌面全部一致。标准、普通与地下竞技场逐卡号一致，狂野差集为同牌面的重印卡号。白骨幼龙的候选数为标准 84–88、狂野 217–221、两种竞技场各 58。掘墓者分别为 138–140、567–571、各 106。96 组生产回放验证亡语原触发、对手产物入手即公开和后续揭示，133 项创建者与详情定向回归通过。 [候选差集](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/candidate-comparison.json) · [双语受控回放](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/controlled-production-expanded.json) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/targeted-tests.log)

本轮扫描 444 个可读文件，去重后 320 份回放输入。构建窗口内命中 12 个文件，其中有一组 XML 及其转换件。两个核心卡号及其 DBF 均未命中。另核对两支 24.6 期间标准套牌的作者牌表，均未携带对应四个卡号。在找到精确核心实体及同次亡语的具名入手前，两个核心印次继续待证，具名结算覆盖为 339/345。 [回放索引](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/historical-archive-index.json) · [作者牌表解码](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/historical-video-decks.json)

### 三个纳斯利亚堡预留核心印次在 37.2 的资格

258741 的 CardDefs 和中英文牌表均把原版标成 `REVENDRETH`（1691），对应核心印次标成 `CORE_HIDDEN`（1810）。六张记录的收藏标记均为真，每对的牌文、费用、攻血、类型、职业及机制一致。暴雪甲虫年完整核心名单无这三张，12 月 3 日 01:22 读取的官方标准卡表共 1,322 条，六个 DBF 均未出现。37.0 公布的普通和地下竞技场仍使用七个系列，37.2 公告只调整黑暗帝国卡的选秀频率。六个卡号所属的两个系列均未进入赛季名单。 [258741 双语卡表与标签](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/catalog.json) · [官方核心全表](https://bnetcmsus-a.akamaihd.net/cms/page_media/4w/4W8XOJQ2WAIZ1770082535464.pdf) · [官方标准名单回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/official-standard-receipt.json) · [37.0 竞技场系列](https://hearthstone.blizzard.com/en-us/news/24301454) · [37.2 选秀调整](https://hearthstone.blizzard.com/en-us/news/24316976/)

| 牌名 | 纳斯利亚堡印次 | 预留核心印次 |
| --- | --- | --- |
| 可疑的侍应 | `REV_002`（75922） | `CORE_REV_002`（118047） |
| 安插证据 | `REV_313`（77654） | `CORE_REV_313`（118079） |
| 污泥仆从 | `REV_947`（78080） | `CORE_REV_947`（118164） |

- 组卡器生产搜索用两种语言的牌名、原版卡号和核心卡号各跑标准与狂野，共 36 个请求。狂野按名称或基础卡号只找到原版，标准无命中，核心卡号全文搜索无命中。指定 DBF 读取两版可分别取回精确卡面，预留版的构筑资格为假。标准资格通过生产刷新入口读取三页官方原始响应后得出。
- 54 组卡库生成筛选覆盖普通按类型取牌、同时列两个卡号和按预留卡号查同名牌，狂野均只列原版，标准与竞技场均无这三对牌。把两个印次分别作为效果来源，按标准、狂野、普通和地下、11 职业、双方及两种语言跑 528 对详情查询，候选卡号逐对相同。条件回放里的核心身份保留用于精确读档，具名结算仍需包含该核心卡号的原件。 [组卡、生成和来源详情回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/production-after.json)
- 竞技场三职业的普通与地下选秀和对局共 12 份公开统计中无三个核心卡号。地下圣骑士的 `last-patch` 选秀表在 12 月 2 日 21:28 更新，原版污泥仆从 `REV_947` 在 0、4、6 胜档均是出选和实选各 1 次，按 0 胜档计 1 次。对应对局表无该卡，汇总未提供该次选秀的构建、牌组或同组卡号。 [地下圣骑士选秀表](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/paladin.gz.json?v=6) · [12 份原表和汇总](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/public-index.json)
- 竞技场参考榜已按精确卡号排除 `CORE_HIDDEN`。修前，合并两种印次的云表可把原版的出选样本挂到预留卡号，双语普通与地下共 12 个受控场景都出现误列。修后都读回可用参照卡，选项和历史流水仍按观测中的精确 ID 读取。定向回归覆盖同一张预留牌的 `CORE_` 和 `Core_` 写法、合法当季核心卡以及原版选秀样本。 [过滤入口](../crates/hm-data/src/cards/db.rs) · [修前失败](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/regression-repro.log) · [修前生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/production-before.json) · [修后生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/production-after.json)
- `hm-data` 全量在受限环境有三项备份与恢复测试因临时目录联接访问被拒失败。常规 Windows 离线重跑 947 项通过、6 项沿用原标记忽略，库级严格 Clippy 通过。 [受限环境回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/hm-data-after.log) · [常规环境回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/hm-data-after-native.log) · [Clippy 回执](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/clippy-after.log)

### 旧卡库中的狂野候选与猎人奥秘

把 30.6 的 208591 收藏牌表送入发布版卡库读取器，猎人狂野奥秘共有 22 个牌名。此前豹子戏法、否决动议、毒蛇陷阱、游荡怪物用了系列 1810 的卡号，眼镜蛇陷阱则用了缺少系列的冰封王座核心卡号。修正后仍是 22 种奥秘，这五张均采用对应的正式版本。直接查询退役的安插证据仍能取回其历史卡号 118079。指定安插证据、可疑的侍应、污泥仆从与雷纳索尔王子的两个版本来核对，前三张返回纳斯利亚堡版，王子返回当时的正式核心版。

同一份卡库中的 135 个冰封王座核心卡号里，6 张仍为正式核心，3 张属于系列 1810，126 张没有系列。后面这 126 张在中英文卡库里都能对应到同名的冰封王座收藏原版。旧版会把 5 费的灵魂掠夺者和退役的 6 费复制分别列入两个费用的池子。新版按该版次保留 5 费原版，6 费池继续包含白骨幼龙，孱弱的掘墓者仍为 3 费。用 135 对卡号核对狂野候选，208591 返回 6 张当时活跃的核心版及 129 张原版。在正式回归的 154203 牌表上，同一查询全部返回当时合法的 135 张核心版。这项核验使用历史卡库和发布程序，逐卡对局结果的计数仍以原局为准。[30.6 简中牌表](https://api.hearthstonejson.com/v1/208591/zhCN/cards.collectible.json) · [冰封王座回归时的简中牌表](https://api.hearthstonejson.com/v1/154203/zhCN/cards.collectible.json)

## 核心黑市摊贩发现莫瑞甘的灵界

Tarantula Gaming 发布的标准术士套牌码中有两张 DBF 120467（`CORE_WON_096`），原版 DBF 2895 和时光之穴版 DBF 102639 均为零张。13:05 玩家从手牌打出金色黑市摊贩。13:10 画面里的三张 1 费选项依次是莫瑞甘的灵界、炽烈烬火、宝藏经销商。第一张被选中后进入手牌，同一回合施放，剩余法力从 8 降到 7。这局可以确认摊贩的来源卡号和选中的牌名。录像没有给出生成法术的实体卡号。[作者的套牌码与摊贩出牌](https://www.youtube.com/watch?v=HnELgwg7hC0&t=785s) · [三个选项](https://www.youtube.com/watch?v=HnELgwg7hC0&t=790s) · [施放与抽牌](https://www.youtube.com/watch?v=HnELgwg7hC0&t=793s)

Firestone 19.3.2 第 517925 行筛选 1 费牌。用随包卡库 256589 从 HearthMate 的对手牌详情入口查询术士，标准 39 张含炽烈烬火，狂野 202 张含炽烈烬火和宝藏经销商，普通和地下竞技场各 38 张，均未包含录像的三张牌。莫瑞甘的灵界原版与退役核心版的现版费用都是 2，录像里当时是 1；把它补进今天的 1 费池会给出错误候选。[随包版本的简中收藏卡表](https://api.hearthstonejson.com/v1/256589/zhCN/cards.collectible.json)

## 安插证据的回合内减费

纳斯利亚堡版与核心版在我方手牌悬浮时，候选组注明选中的法术仅在发现回合减 2 费。对方来源和入手回合均确认时，在暗牌的候选组也显示这个期限。发布库接入受控狂野日志，同一张暗牌在回合 6 与 7、核心版在回合 8 与 9，候选范围均保持牧师的 212 张法术。手牌费用修正从 −2 回到无修正，候选组同时撤掉减费说明。原版两次实际发现记录见下文「安插证据」；核心版仍待对应卡号的原局。

暴雪在 35.0.2 热修中确认安插证据可以生成猎人法术「直面托维尔」（`CATA_560`）。公告没有给出发动者职业、赛制或安插证据的卡号。用随包卡库 256589 分别查询两个版本，猎人标准 43 张和狂野 183 张法术候选均包含直面托维尔；德鲁伊标准 49 张、狂野 209 张均不含。普通和地下竞技场固定池里，两个职业都查不到这张法术。这个结果可以核对按施法者职业筛选的行为，核心版仍缺可辨认版本的原局。[暴雪 35.0.2 热修公告](https://us.forums.blizzard.com/en/hearthstone/t/3502-hotfix-patch/158856)

## 汇编阵线发现的外职业机械

Biscuit 的机械贼原局中，20:36 手牌展开 1 费汇编阵线，玩家有 6 个可用水晶。20:44 施法后剩 5 个水晶，三个选项为战士的机甲爆王、圣骑士的吵吵演艺团和圣骑士的崇高的迷你机。20:48 崇高的迷你机已进手，此时玩家正在为冰川裂片选目标。[施法前](https://www.youtube.com/watch?v=Ly1WS7LwlvA&t=1236s) · [三个选项](https://www.youtube.com/watch?v=Ly1WS7LwlvA&t=1244s) · [右侧新手牌](https://www.youtube.com/watch?v=Ly1WS7LwlvA&t=1248s)

Firestone 19.3.2 第 515340 行对应汇编阵线的外职业机械规则。以潜行者和随包卡库 256589 查询 HearthMate，狂野 111 张候选包含录像里的三张。标准 16 张候选中只有机甲爆王，两个竞技场固定卡池各 24 张，含机甲爆王与崇高的迷你机。录像中的发现按当时版本记录。

## 克熙尔祭师把萨隆苦囚送给对方

2023 年 12 月的新年庆典由潜行者和德鲁伊合作。1:35 潜行者展开 3 费 4/4 克熙尔祭师，1:41 从手中打出，1:43 对方手里多了一张生成牌。4:11 德鲁伊打出 4 费 2/3 萨隆苦囚，客户端在卡面下明确显示「创建者 克熙尔祭师」。4:13 德鲁伊场上有两个萨隆苦囚；第二个由苦囚自己的战吼召唤。随包卡库中祭师只有 `DMF_081` 一个卡号。录像能读出苦囚的名字，未公开其内部版本号。[祭师打出](https://www.bilibili.com/video/BV1pG411r7bm/?t=101) · [苦囚牌面和创建者](https://www.bilibili.com/video/BV1pG411r7bm/?t=251) · [苦囚召唤复制](https://www.bilibili.com/video/BV1pG411r7bm/?t=253)

Firestone 第 522821–522832 行筛选四费随从。以潜行者为发动方、构建 256589 查询 HearthMate，标准 141 张、狂野 692 张，两种竞技场固定基线各 129 张。狂野含 `ICC_466` 萨隆苦囚。按录像里的来源和去向构造接收方的对局事件，HearthMate 的对手出牌详情在苦囚打出前后都只列一张赠牌。其后场上的复制也归给苦囚。该段归属检查使用构造的事件，作者公开的是游戏画面。

### 对手手牌上的原费和当前费用

Firestone 19.3.2 的 `KthirRitualist.guessInfo`（522821–522832 行）同时返回随从、4 费和候选。旧版 HearthMate 能打开候选卡图，却漏掉了费用。现在我方祭师送出的未知手牌显示「原4」，牌名保持隐藏。日志随后公开当前费用为 2 时，角标显示 2，提示保留「生成牌的牌面费用 4」。同一实体公开为萨隆苦囚后显示牌名，打出后从手牌移除。

核对随包卡库 256589 的 163 条顶层固定费用规则，并按产物实际去向筛选。新增手牌原费判断涵盖共用清单中的 21 个卡号（包括魔杖工匠和黑市摊贩的核心版本），另有 18 个清单外卡号。费用从生成规则读取。只在手牌实体和对应动作、发动方吻合时使用。有些规则的费用限定的是场上的召唤物。野兽绊索的五费野兽仍可在绊索本身的召唤候选里查看，不能拿来猜它洗进牌库的法术。窃贼工具的两张产物均为原费 4 的法术；11 月 4 日原局归档 `26716fc7` 第 13428–13518 行记录了 166、168 两张法术的牌面费用 4 和实际减为 2。

对手手牌入口使用受控事件验证我方祭师生成的实体 161、181。两者均有创建者，只有 161 另带显示创建者标签。标准返回 141 张、狂野 692 张，当前竞技场基线返回 129 张；三个入口均显示原费 4。Chromium 载入打包悬浮层后可从手牌行打开候选卡图。反向注入对手祭师把牌给自己的事件时，手牌行和按实体查询的详情均没有随从类型或候选。直接注入绊索产生暗手牌也不会把场上的五费野兽列作候选。此处的事件和浏览器截图用于检查显示，游戏内同屏仍待现场核对。

陶罐商人还有可直接复查的标准天梯原局。实体 87 死亡后，第 4308–4314 行生成一张暗牌 92，只有显示创建者标签指向 87。原始日志逐行送入发布版后，第 4320 行的 92 号手牌显示「原1」和随从，仍未公开牌名；第 5787 行公开鱼人袭击者 `CS2_168`，随后该实体离手。另一组受控输入验证杂毛秘术师分别由两方发动时，受赠手牌有二费随从卡图；宝石甲虫的三费候选也能直接打开。[亡语和公开创建者](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/cd8468bbce3656b678a445093ee56e143b611aec/HearthstoneReplayTests/TestData/lady_liadrin.txt#L4308) · [92 号实体公开牌名](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/cd8468bbce3656b678a445093ee56e143b611aec/HearthstoneReplayTests/TestData/lady_liadrin.txt#L5787)

## 追踪护符生成纳拉雷克斯

炉石港湾东少记录了标准发现猎对节奏死亡骑士的一局。格里伏塔给出的三个选项中，右侧追踪护符写着随机获取三张传说卡牌。作者说明选择护符后拿到了斩杀所需的龙群先锋；下一幅图展开其完整牌面「纳拉雷克斯，龙群先锋」，可以读到 7 费、7/7 和橙色稀有度宝石，对应 `EDR_844`。后续又打出龙群先锋和奈丽。按这一局确认一个具名产物，另两张未逐张核实。[作者战报](https://news.17173.com/content/02152026/095515839.shtml) · [护符三选一原图](https://i.17173cdn.com/2fhnvk/YWxqaGBf/cms3/MrTUIDbtrpqetEj.png) · [护符结算后的手牌原图](https://i.17173cdn.com/2fhnvk/YWxqaGBf/cms3/cXWISPbtrpqeufg.png)

格里伏塔的七种护符各有正品和赝品。同名追踪护符中，正品 `VAC_959t05t` 保留三张传说，赝品 `VAC_959t05` 最后变为普通卡牌。Firestone 514836–514866 行分别按传说和普通稀有度筛选。HearthMate 原先只给正品提供候选，现已为赝品接上普通牌候选和对手暗牌提示。另补赝品生灵护符 `VAC_959t06` 的四费随从池，与正品 `VAC_959t06t` 使用相同的召唤范围；赝品召唤的随从不能攻击。其余五种护符的卡文处理伤害、控制、回复、抽弃或手牌减费。该场发现猎实录只为正品追踪护符提供具名结算证据。

用发布版和随包卡库 256589，以猎人查询。标准正品 187 张、赝品 497 张；狂野正品 923 张、赝品 2226 张。纳拉雷克斯在两个赛制的正品池都能找到，在两个赝品池均未出现。生灵护符正、赝品分别查询，标准均为 139 张，狂野均为 693 张；每张都是四费。上述数量来自本次随包卡库，与作者 2026 年 2 月对局当时的轮换分开记录。

## 竞技场选牌时需要先在场的机械与鱼人

煤烟喷吐装置的战吼在控制另一台机械时获取火焰法术，A3型机械金刚在相同条件下发现机械，蛮鱼斥候则要控制另一个鱼人才能发现鱼人。Firestone 的生成池分别见第 528494、521025、525619 行；竞技场选牌使用的正向和反向选择器入口在第 91680–91695 行。HearthMate 原先对战中能识别这些前置条件，选牌时会跳过带有「打出前」条件的高亮规则。

在普通与地下竞技场各放入三张选项、八行已选牌。两种印刷版本的装置和金刚，以及蛮鱼斥候共五个卡号，均按「先在场」给出条件描边。回收机器人可满足机械条件，鱼人猎潮者可满足鱼人条件，梦魇融合怪两种都能满足；同一张牌的第二个实体也能作为伙伴。工程师学徒、矿道工程师与法术黑暗曙光均无这项描边。旧发布库在相同输入里没有返回这两种条件。新发布前端已检查候选牌和已选牌双向悬停、移开清除，以及注入游戏悬停事件后的描边。这个样例核对选牌交互，本赛季能否实际遇到所有这些牌仍取决于轮换。

## 煤烟喷吐装置在回收机器人旁生成爆炸陷阱

2023 年 9 月的日文幻变机械法录像中，作者的套牌码包含两张 DBF 102558，对应 `WON_033`。3:43 回收机器人（`GVG_106`）展开牌面，3:52 它已在场上成长到 5/9。4:15 法师从手中打出 3 费 3/4 煤烟喷吐装置，旁边仍是这台回收机器人；4:18 战吼给右手添了一张牌，4:20 展开可读到「爆発の罠」、2 费和火焰派系，即猎人奥秘爆炸陷阱。[原作者录像及套牌码](https://www.youtube.com/watch?v=NGNmTAIN1IM) · [另一台机械](https://www.youtube.com/watch?v=NGNmTAIN1IM&t=223s) · [打出装置](https://www.youtube.com/watch?v=NGNmTAIN1IM&t=255s) · [展开生成的牌](https://www.youtube.com/watch?v=NGNmTAIN1IM&t=260s)

Firestone 第 528494–528507 行对两个版本的隐藏手牌和生成池都按法术、火焰派系筛选。HearthMate 还在手牌提示里检查是否控制其他机械。以卡库 256589、法师视角查询，标准 36 张，狂野 113 张，普通及地下竞技场固定池各 26 张，都包含爆炸陷阱。原局证明法师可以得到猎人火焰法术，画面未公开所获陷阱的内部版本号。地精大战侏儒版装置 `GVG_123` 仍需本版本现行战吼的原局。

### 地精大战侏儒版煤烟喷吐装置的战吼分界

原版 `GVG_123`（DBF 2249）在 build `183433` 是 3 费 3/3，只有法术伤害 +1。`183876` 和 `184727` 已有友方另一机械在场时生成火焰法术的战吼，原版仍为 3/3。同批时光之穴版 `WON_033`（DBF 102558）为 3/4。原版卡库在 `185054` 改为 3/4，暴雪同时公告需客户端更新与服务端热修共同修复场内和收藏的生命值。战吼与生命值应按各自的版本分界查证。 [183433 卡表](https://api.hearthstonejson.com/v1/183433/enUS/cards.json) · [183876 卡表](https://api.hearthstonejson.com/v1/183876/enUS/cards.json) · [185054 卡表](https://api.hearthstonejson.com/v1/185054/enUS/cards.json) · [暴雪 9 月 6 日热修](https://us.forums.blizzard.com/en/hearthstone/t/2723-patch-notes/113008)

受控狂野回放复现了旧版详情错误。即使客户端构建已知为 `183433`，原版仍会显示火焰法术候选，并把场上或手里的机械标成战吼搭档。现在仅在该原版且确认客户端早于 `183876` 时省去战吼候选、就绪提示和双向机械描边。回归覆盖改动前、战吼首版、37.2 和构建号未知，后者沿用当前卡面。 [回归](../crates/hm-core/tests/r12_condition_hints.rs)

历史 `hs-bugs-438.log` 第 8919 行公开了原版实体 59，第 9019 行进入该牌的结算块，仍没有当次创建的火焰法术。现有具名录像的套牌码是时光之穴版。在 27.2 改动后提交原版套牌码或有精确卡号的原始日志，能同时看到 `GVG_123` 打出时另一台友方机械在场，以及本次新生成并公开的火焰法术，即可补齐原版。2024 年 3 月幻变从第 3 天开放地精大战侏儒，可按当日系列资格缩小原片范围，再核对实际印次。 [27.2 改动](https://hearthstone.blizzard.com/en-us/news/23987537/27-2-patch-notes) · [3 月幻变规则](https://hearthstone.blizzard.com/en-gb/news/24056184/28-6/)

补查 3 月幻变的手牌术和宇宙术录像。作者的公开套牌均为术士，抽查对手场面和出牌分镜也未确认原版装置出现。现有原版记录仍只证实改动前出场。改动后的另一机械、战吼和具名入手三项待在同一原局核对。 [手牌术录像](https://www.youtube.com/watch?v=wwoP1IFjJyE) · [宇宙术录像](https://www.youtube.com/watch?v=Z2y4qc5WI9U)

补查 9x、Roffle、JKL 三段 2023 年改版后的机械法影片，三份套牌码各带两张 DBF 102558（`WON_033`）。八份公开狂野机械法榜单牌表和 MarkMcKz 的机械法均未收录两个印次。为 2024 年 3 月幻变第 3 天发布的机械法套牌也未带这张牌。继续寻找带 DBF 2249 或能由当季合法系列确定 `GVG_123` 的对局。 [9x](https://www.youtube.com/watch?v=58Z9dLyLB7M) · [Roffle](https://www.youtube.com/watch?v=ZZRFF6q00Kw) · [JKL](https://www.youtube.com/watch?v=pUNz6TOJdfk) · [狂野榜单](https://hearthstone-decks.net/wild-decks/mage-wild-decks/mech-mage/) · [3 月幻变套牌](https://eu.forums.blizzard.com/de/hearthstone/t/decksammlung-m%C3%A4rz-twist/8437/8)

12 月 2 日按 `GVG_123` 与 `WON_033` 扫描 828 份去重的日志、回放和测试输入，精确命中仍只有 `hs-bugs-438.log`。源帖发表于 2016 年 4 月。中英文生产回放均在第 8927 行确认 2 号玩家的实体 59 以 DBF 2249 从手牌进入战场。原日志无 `BuildNumber`，第 9019 行的旧格式结算块没有新增卡牌。回放使用本地 `hammer-replay` 的 `soot_legacy_archive`，输出为 `soot-legacy-production.txt`。`r12_condition_hints` 的 22 项开发回归均通过。 [公开源帖](https://github.com/HearthSim/hs-bugs/issues/438) · [原始日志](https://github.com/HearthSim/hs-bugs/files/217854/Power.txt)

27.2 公告确认原有收藏随 8 月 22 日补丁更新，时光之穴于 8 月 31 日发售。补查该窗口内 2023 年 8 月 24 日发布的狂野机械法，37:00 可定位收藏页的装置牌面，作者公布的 30 张狂野套牌无 DBF 2249 或 102558。2024 年 2 月 23 日发布的另一段狂野机械法的 30 张套牌也无这两项，抽查其对局分镜未确认装置触发。仍需 `183876` 或之后的同局证据，确认原版的打出、当时在场的另一台友方机械、同次结算新入手的具名火焰法术。 [27.2 公告](https://hearthstone.blizzard.com/en-us/news/23987537/27-2-patch-notes) · [8 月 24 日原片与套牌码](https://www.youtube.com/watch?v=Mm9ahsEF-fY&t=2220s) · [2 月 23 日原片与套牌码](https://www.youtube.com/watch?v=eA0Ssraw1qA)

四份公开竞技场归档的同名装置现在都渲染为 `WON_033`，其中三份最终牌表收录一张，四份均缺可核的原局日志。此处只记录选秀页上的卡号。2025 年 2 月的 31.4 幻变同时开放地精大战侏儒与时光之穴，追这段原片时需套牌码或原局实体卡号来判定印次。另抽查 12 月 2 日发布的中文宇宙法短片八个时点，未能辨认装置触发，发布页也未给牌表。 [竞技场第 10 选](https://www.heartharena.com/arena-run/palwfx#choices) · [竞技场第 12 选](https://www.heartharena.com/arena-run/2mjp5e#choices) · [另一轮第 10 选](https://www.heartharena.com/arena-run/qr394m#choices) · [第 20 选出选](https://www.heartharena.com/arena-run/594vym#choices) · [31.4 公告](https://hearthstone.blizzard.com/en-us/news/24166286/31-4-patch-notes) · [宇宙法短片](https://www.bilibili.com/video/BV1bN1BzpEJb/)

用生产套牌码解码器检查 Firestone 12 月 2 日的公开狂野统计缓存。当前赛季有 1 条牌表，上一补丁有 4,869 条，均解码成功。这一批的主牌及牌表差异的新增字段均未见 `GVG_123`（DBF 2249）或 `WON_033`（DBF 102558）。统计批次没有逐局结算字段，原版的火焰战吼继续等待可定位的对局。 [解码回执](../target/codex-firestone-continuation/actual-evidence/dec2-mode-markers/wild-feed-exact-deckstrings.json)

另从 HSGuru 主播牌表公开镜像解码 73 条狂野法师牌表，其中 67 条带录像链接。牌表最近使用时间覆盖北京时间 10 月 19 日至 11 月 28 日，两个印次均未出现。Hearthstone Hungary 的 DBF 2249 专属索引另有 14 条牌表，最晚一条发布于 2016 年 3 月 8 日。现有公开记录仍缺改版后原版登场、另一台友方机械在场和同次拿到的具名火焰法术。 [主播牌表解码回执](../target/codex-firestone-continuation/actual-evidence/dec2-event-arena-trace/wild-mage-streamer-card-scan.json) · [DBF 2249 牌表索引](https://hearthstonehungary.hu/card/2249/soot-spewer/deck)

Firestone 构筑发现汇总截至北京时间 12 月 2 日 13:06，始生研习名下的 `GVG_123` 有 896 次出选、219 次实选，较 09:05 版增加 2 次出选、1 次实选。两个快照均未单列 `WON_033`，同批竞技场汇总没有研习选到两种装置的记录。这些汇总仍标为 `256589`，缺构筑子模式、施法方及原始实体卡号。另用生产解码器检查 155 条狂野法师和 296 条狂野萨满主播牌表，其中 283 条附录像链接。牌表最后使用时间覆盖 9 月 4 日至 11 月 30 日，431 个不同套牌码均无始生研习或任何一版煤烟喷吐装置。 [Firestone 构筑汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [竞技场汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [两类主播牌表及解码回执](../target/codex-firestone-continuation/actual-evidence/dec2-studies-soot-route/deck-scan-production.log)

沿已确认研习录像的作者补查另外两个狂野法师投稿。两份公开套牌均未收录研习或装置，时间轴抽查到的三选一也未取得原版装置的结算。此前确认的那次研习仍只有血法师萨尔诺斯、大法师和被污染的狂热者三个实际选项。 [两局 Bolt School](https://www.youtube.com/watch?v=198RotBXCPk) · [Gambit + Sif](https://www.youtube.com/watch?v=MBGsVr1wOjs) · [已确认的研习三选一](https://www.youtube.com/watch?v=dgp9AvD_DVg&t=145s)

258741 受控回放把始生研习的实选分别设为两个印次，牌库中的同名牌作为对照。生产候选池按牌名只出一行 `GVG_123`，公开三选一、实选入手和打出保留日志给出的原始卡号。友方另一机械在场的输入中，具名爆炸陷阱 `EX1_610` 的创建者落到该次打出的实体。只有敌方机械的输入中，就绪提示保持关闭，手牌没有该产物。中英文共 8 组通过，条件提示回归 22 项通过。火焰法术的实战验收仍需改版后原版实体、友方机械和具名产物的同一结算。 [受控回放回执](../target/codex-firestone-continuation/actual-evidence/dec2-studies-soot-route/controlled-production.log) · [条件回归](../target/codex-firestone-continuation/actual-evidence/dec2-studies-soot-route/condition-regression.log)

补查日语、韩语、俄语卡名和 2024 年 3 月幻变素材。三个语种中两种印次同名。日文机械法候选为已登记的 2023 年录像，作者套牌码经生产解码器确认两张均为 `WON_033`，与前述爆炸陷阱记录为同一局。该作者频道检索到的 30 条机械法相关投稿中，只有这条同时命中装置牌名。原版具名结算继续待证。 [公开投稿索引](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/japanese-mech-mage-channel.json) · [牌表解码回执](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/japanese-mech-deck-production.log) · [已登记的同一结算](#煤烟喷吐装置在回收机器人旁生成爆炸陷阱)

截至 12 月 2 日 13:06，Firestone 的构筑发现汇总在七个来源下记录 `GVG_123`。其中始生研习有 896 次出选、219 次实选，能量之泉有 151 次出选、20 次实选，找不同有 35 次出选、24 次实选。三条均可用来定位构筑录像里从牌组外取得装置的对局。表中没有装置本身的结算行，原版印次与火焰战吼仍需在同一局确认。 [构筑发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [七个来源的计数与原表哈希](../target/coordination/overlay-removal/258741/arena-current/soot-spewer-discover-route.json)

12 月 3 日 01:31 复核 Firestone 构筑汇总，统计截至 01:06:11，构筑及竞技场的版本字段仍为 `256589`。按 `GVG_123` 记账的出选与实选为始生研习 906／222、能量之泉 154／22、汇编阵线 `YOG_410` 18／6、狡诈巨龙威拉罗克 `WW_364t` 15／3。汇总缺原始印次、具体对局及施法方，装置的战吼验收仍需原局。258741 双语、双方、四模式的 16 组生产查询中，后两项只在狂野列出一行同名装置 `GVG_123`。普通和地下各按自己的 `GameType` 套用当季范围。两印次的火焰候选逐卡号一致，四模式分别有 36、113、26、26 张。找不同的 36／25 计入发现后直接召唤，需要找到后续回手再打出的原局才能接上战吼。 [公开汇总回执](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/public-route.json) · [生产候选回执](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/soot-source-production.json)

补查 212 条狂野分类下的潜行者牌表，103 条带录像链接，最新关联记录为 11 月 30 日。两个装置印次均未在这些牌表出现，9 条带汇编阵线，其中三条关联录像显示竞技场。11 月 25 日的潜行者对战士在 2:40:20 显示带 `Assembly Line` 的竞技场侧栏，11 月 24 日的归档在 5:17:55 和 5:29:07 也显示同轮竞技场牌表。用录像里的对局记录确认赛制。 [牌表解码](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/deck-decode.json) · [11 月 25 日 2:40:20](https://www.twitch.tv/videos/2940218170?t=2h40m20s) · [11 月 24 日 5:29:07](https://www.twitch.tv/videos/2938501202?t=5h29m7s)

一段 2024 年 2 月的狂野原片确认了汇编阵线的实际取牌。2:58.48，潜行者手中的 1 费汇编阵线可见，法力为 5/7。2:58.61 施放后降至 4/7，随后出选健身肌器人 `YOG_525`、碎雪机器人 `GVG_002`、铁甲战车 `YOP_014`，3:01.05 已看到碎雪机器人以 2 费入手。作者套牌码为狂野，带两张汇编阵线且两个装置印次均为零。原片的确切构建未知，2 月公开参考卡库 `193541` 与 `258741` 的这四张牌及两个装置印次在英文卡文、费用、身材、种族和机制字段一致。按画面重建的 258741 中英文生产回放均通过，核对三选顺序、支付法力、实选入手与创建者。原版装置的验收仍需改动后实打 `GVG_123`、另一台友方机械在场和具名火焰法术入手的同一结算。 [狂野原片 2:58](https://www.bilibili.com/video/BV1RK421b772/?t=178) · [画面顺序](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/BV1RK421b772/mech-discover-sequence.jpg) · [逐版卡面比对](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/card-version-receipt.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/assembly-wild-production.json)

12 月 3 日 05:20 增查两份潜行者和一份萨满的公开主播牌表。258741 卡库入口用生产解码器确认三份均为狂野，主牌和乐队备牌都未见原版 `GVG_123`、重印 `WON_033`、始生研习、汇编阵线或威拉罗克，三条均未附对局录像。Firestone 构筑汇总更新至 05:05:43，元数据仍为 `256589`。始生研习项下记作 `GVG_123` 的出选从 906 增至 907，实选仍为 222，两种印次都没有以装置为来源的结算行。原版仍需同局的精确印次、友方另一机械和具名火焰法术。 [狂野牌表生产解码](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0514/wild-deck-production.json) · [公开汇总差值](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0514/wild-discover-update.json)

12 月 3 日 13:06 的 Firestone 构筑汇总中，始生研习项下记作 `GVG_123` 的出选／实选为 910／222，比早间多 3 次出选。构筑及竞技场元数据仍是 `256589`，两种印次均缺各自作为来源的结算行。用 258741 卡表和中英文普通牌面渲染核对，原版 DBF 2249 与重印 DBF 102558 都是 3 费 3/4、卡文相同。原版文字区有地精大战侏儒齿轮徽记，重印有时光之穴徽记。清晰的展开牌面可用于辨认印次，牌名和数值不足以区分。本次解码的三条近期主播记录及两份历史作者牌表都没有两个装置。原版具名实盘仍需要同次看清印次、场上另一台友方机械与新入手的火焰法术。 [中英文牌面与版本回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-130503/soot-print-and-discover-receipt.json) · [作者牌表解码](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-130503/wild-deck-production.json) · [构筑发现汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5)

同日补核 258741 德语 Rußspeier、法语 Cracheur de suie、西语 Rociador de hollín 和巴葡语 Cospe-Fuligem。四种语言各自的 `GVG_123` 与 `WON_033` 同名、同费用身材、同战吼卡文，搜索标题时仍需用卡图徽记、卡号或牌组码核印次。四种语言的新检索暂未定位具名火焰产物。 [四语版本快照](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-131304/soot-additional-locales.json)

12 月 3 日循怀旧狂野原片查作者公开的三份牌组码。两份奴隶战及一份点燃法均经 258741 生产入口解码为狂野，主牌与备牌都未列 `GVG_123`、`WON_033` 或始生研习。这三份牌组码用于缩小原片搜索范围。原版仍待同次战吼中的系列徽记或卡号、另一台友方机械及具名火焰法术。 [奴隶战原片](https://www.bilibili.com/video/BV1Je7Gz8EuN/) · [点燃法原片](https://www.bilibili.com/video/BV1BfrrBEEWA/) · [牌组码生产解码](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-132546/retro-deck-production.json)

2024 年 3 月 3 日的「快进」幻变在传承和纳克萨玛斯之后加入地精大战侏儒。时光之穴已于 2023 年 8 月 31 日发行。2024 年 3 月有玩家报告时光之穴的重印在该阶段无法组牌。Mischko 的录像在 5:40 显示原生「快进」入口和 26 天 8 小时倒数，可用来定位这个历史阶段。对照当期参考卡表 `194648` 和 `258741`，`GVG_123` 与 `WON_033` 都是 3 费 3/4、法术伤害 +1，英文战吼逐字相同，简中仅有措辞变化。用牌串、展开卡面的系列徽记或原始日志确定实际印次。 [快进开放日历](https://hearthstone.blizzard.com/en-us/news/24056181) · [时光之穴上线说明](https://hearthstone.blizzard.com/en-us/news/23987537) · [当月重印资格报告](https://us.forums.blizzard.com/en/hearthstone/t/caverns-of-time-not-usable-in-twist/122475) · [幻变原生入口](https://www.youtube.com/watch?v=-iFh3BFwoEg&t=340s)

这批抽查了七份 3 月幻变录像和 2026 年 5 月的一局狂野机械法。玩家为幻变准备的机械法牌串及 12 月 3 日 13:38 后更新的三条狂野主播牌表均未列两个印次。狂野原片 3:52 的对手侧栏可见酷冰机器人、发明机器人和烈焰风暴，尚无煤烟喷吐装置及其产物的归属证据。原版 `GVG_123` 的覆盖继续等待同一次打出、友方另一台机械及具名火焰法术入手。 [历史机械法牌串](https://eu.forums.blizzard.com/de/hearthstone/t/decksammlung-m%C3%A4rz-twist/8437/8) · [狂野机械法原片](https://www.youtube.com/watch?v=codZV2P38dU&t=232s) · [双语卡表和素材回执](../target/codex-firestone-continuation/actual-evidence/dec3-gvg123-fast-forward-1753/observations.json)

## 已知生成减费在候选卡面上的显示

对手的博物馆馆长生成暗牌时，手牌行已记录减 1 费，但候选窗原先把 280 张亡语牌全部按普通牌面列出。现在已确认由对手来源生成、且有对应入手减费记录的卡牌，其候选图也显示「生成时减 1 费」等说明。保留印刷费用，避免把后续费用修正或未知的当前费用当作牌面费用。

用发布库的对手手牌入口覆盖现有 21 个固定减费来源，核对每个候选的减费数值。馆长两个版本各 280 张标减 1 费，侦察 291 张标减 2 费，不稳定的传送门 3861 张标减 3 费；均为受控狂野输入。作为对照，没有减费效果的象牙骑士无此标注。同样核对了我方手牌悬浮入口的 21 个来源。小帕尔的战吼分支有 1842 张候选显示减费，另一个分支的 3 种弹药保留原费用。在打包悬浮层中，我方悬停馆长时首屏 9 张均显示中文减费说明。对方暗牌入口默认的 9 张与展开后的首批 64 张也都显示该说明。以上验证了候选归属和牌面展示，各来源在实战中的触发时机仍须单独验收。

## 黑暗曙光、盛气凌人和博物馆馆长在改卡前后给了什么

27.2 的首个游戏构建是 183876。上一版 183433 中，原版黑暗曙光发现随从并给 +1/+1，盛气凌人只发现嘲讽随从，博物馆馆长只发现亡语牌。183876 起，黑暗曙光改为发现圣骑士随从并给 +2/+2，盛气凌人给予 +1/+2，馆长发现的牌减 1 费。时光之穴重印版和核心盛气凌人使用各自的卡号。[暴雪改动表](https://hearthstone.blizzard.com/en-us/news/23987537/27-2-patch-notes) · [改动前的游戏数据](https://github.com/HearthSim/hsdata/tree/8e245b2261e8ad268fdc1b6be514a9116cf2fef4) · [新版本提交](https://github.com/HearthSim/hsdata/commit/0403e1f741685c19216e432ca8f097e07c7ff32e)

真实旧局里，黑暗曙光（实体 94）给出三个背面选项。选中的 132 后来揭示为藏宝海湾保镖，创建者仍为 94，公开时为 6/5。该回放没有客户端构建号，保镖的牌面和实际攻血可独立核对。此前记牌器即使拿到可信的旧版本号，也只在手牌行提示 +1/+1，点原出牌行时会丢掉加成。另外两张原版则会在旧局也标上新卡文的加成或折扣。[选择与附魔](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/mulligan.hsreplay#L2257-L2294) · [保镖揭示](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/mulligan.hsreplay#L3103-L3135)

用桌面发布库在对手为圣骑士的狂野局面核对上述三张牌的七个卡号。原版黑暗曙光在 183433 中给已揭示的藏宝海湾保镖标 +1/+1；未提供构建号时只展示这张已揭示的牌。现版 256589 的 225 张候选均标 +2/+2，盛气凌人的 189 张嘲讽候选均标 +1/+2，馆长的 278 张亡语候选均标减 1 费。三组数量对应这次固定输入。对手手牌和原出牌行分别查询，旧版原卡的嘲讽随从加成和亡语牌折扣均已撤下。普通竞技场的实际选项另用受控输入查询，直接点发现来源和点触发它的上层来源均采用实际施法牌的版本；与随从一起展示的附带卡面独立处理。1366×768 的发布界面预览载入九张简中候选卡图，展开后首批 64 张均显示 +2/+2，首张暗鳞劫掠者从印刷 2/1 对应到生成时 4/3。这里的窗口来自受控的对手视角，本项未新增已取证卡号。

### 时光之穴黑暗曙光在普通竞技场的两次发现

Mifundi 于 2024 年 1 月 5 日发布的普通竞技场录像从选秀开始。1:55 可见黑暗曙光已在圣骑士牌组里，悬停牌面写明发现圣骑士随从并给 +2/+2。8:27 的起手有两张黑暗曙光。暴雪公布的该季选秀池包含时光之穴，古神的低语不在轮换内。对应时期的卡表中两个可收藏版本分别为 `WON_333`（时光之穴，DBF 103236）和 `OG_311`（古神的低语，DBF 38913），因此按选秀资格认定这两张为 `WON_333`。录像直接记录卡面、选项与实选，未公开内部实体号。 [选秀牌面](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=115s) · [起手](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=507s) · [暴雪 28.0 选秀池](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes) · [下一季 1 月 18 日轮换](https://hearthstone.blizzard.com/en-gb/news/24046221/note-della-patch-28-4/) · [191554 卡表](https://api.hearthstonejson.com/v1/191554/enUS/cards.json)

| 施放与施法方 | 录像中的三张选项 | 实选与入手 |
| --- | --- | --- |
| 12:38，圣骑士对法师 | 污手街供货商、报警安保机器人 `YOG_510`、夜色镇执法官 | 13:06 选报警安保机器人，13:07 可见它成为施法方手里最右一张。 [施放](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=758s) · [候选](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=762s) · [实选与入手](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=786s) |
| 14:06，同一圣骑士 | 神秘挑战者 `WON_334`、夜色镇执法官、健身肌器人 `YOG_525` | 14:11 选健身肌器人，14:12 可见它进入自己的手牌。 [候选](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=849s) · [实选与入手](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=851s) |

报警安保机器人在三选一时为 4/3，下个己方回合以 7/6 打出。第一次发现到它上场之间经过场上污手街惩罚者一次回合结束，额外给手牌随从 +1/+1，与黑暗曙光的 +2/+2 合计 +3/+3。本条关闭时光之穴版的历史具名结算缺口。37.2 两端仍对异职业施法有候选差异，继续等异职业视角的三张候选。 [打出时的 7/6 和附魔](https://www.youtube.com/watch?v=rSMsvjbB6nQ&t=854s) · [两端职业差集](#沙库尔与四个发现来源的职业范围)

### 时光之穴博物馆馆长选中一费战利品贮藏者

Mifundi 于 2024 年 1 月 13 日发布的普通竞技场录像从选秀开始。10:28 开打时，右侧牧师起始牌表可见博物馆馆长。28.0 这一季轮换包含时光之穴，未列探险者协会。`191554` 卡表中，可收藏的馆长只有时光之穴 `WON_056`（DBF 102590）和探险者协会 `LOE_006`（DBF 2878）。录像所见是牧师从自己起始牌库抽到的版本，当季选秀资格指向 `WON_056`。 [竞技场原片和牌表](https://www.youtube.com/watch?v=TRNVdP9M0Yc&t=628s) · [28.0 选秀范围](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes) · [下一季 1 月 18 日轮换](https://hearthstone.blizzard.com/en-gb/news/24046221/note-della-patch-28-4/) · [191554 卡表](https://api.hearthstonejson.com/v1/191554/enUS/cards.json)

46:00，馆长在牧师手里，剩余 6 点法力。46:04，馆长上场，剩余 4 点，随即出现三张亡语选项。画面按顺序给出 4 费炸裂元素（`WW_397`）、2 费战利品贮藏者、6 费显眼的诱饵（`ULD_706`）。46:16，战利品贮藏者进入牧师手牌，费用变为绿色的 1。46:25 进入对手回合后仍是 1 费。录像保留了卡面、选项及入手费用，内部实体号未公开。 [馆长在手](https://www.youtube.com/watch?v=TRNVdP9M0Yc&t=2760s) · [打出与三选一](https://www.youtube.com/watch?v=TRNVdP9M0Yc&t=2764s) · [实选入手](https://www.youtube.com/watch?v=TRNVdP9M0Yc&t=2776s) · [跨回合费用](https://www.youtube.com/watch?v=TRNVdP9M0Yc&t=2785s)

按录像重建发现和入手事件，使用分配的实体号并以当季核心卡号 `CORE_EX1_096` 表示战利品贮藏者。中英文随包卡库各跑一次生产解析和普通竞技场卡详情，三张选项保留印刷费用并各标减 1，只有实选实体进入牧师手牌且当前费用为 1，跨回合费用一致。录像索引、关键帧、重建日志和回执存于 `target/codex-firestone-continuation/actual-evidence/dec2-printings`。

37.2 build `258741` 与 Firestone 19.5.8 按四模式和 11 职业共核对 176 组，涵盖煤烟喷吐装置和馆长的两种印次。每组按简中牌名的候选一致。同一项目内两印次逐卡号相同。标准与两种竞技场逐卡号也一致。狂野中额外卡号都可在 HearthMate 找到同名版本，例如火球术或战利品贮藏者。对照的逐卡差集留在同一归档。

## 核心象牙骑士和武装教士发现了什么

Cai seafood 发布的标准套牌码含两张 DBF 128336（武装教士，`CORE_ONY_022`）。1:16 打出教士，剩余法力从 5 降到 3。发现画面的三张神圣法术分别为 7 费永存石中、3 费修补时间线、2 费休养。1:24 画面只留下修补时间线，下一秒该牌进入手牌。[出牌](https://www.youtube.com/watch?v=0BLDqm_iYEY&t=76s) · [三个选项](https://www.youtube.com/watch?v=0BLDqm_iYEY&t=80s) · [实选与入手](https://www.youtube.com/watch?v=0BLDqm_iYEY&t=84s)

Christian Hearthstone 的标准套牌中有两张 DBF 130821（象牙骑士，`CORE_KAR_057`）和两张核心武装教士。5:01 圣骑士从手中打出象牙骑士，生命为 30。三张选项是 4 费团队协作、5 费蛇颈龙骑手的祝福、6 费审判。5:14 手中最右侧可见蛇颈龙骑手的祝福，右侧记牌器也将其标为生成牌。骑士的英雄保持满血。飞龙机动是这时打出的另一张法术。团队协作没有法术派系，可以进入象牙骑士的池。[作者套牌与象牙骑士](https://www.youtube.com/watch?v=SKVoeRTPcPM&t=301s) · [三个选项](https://www.youtube.com/watch?v=SKVoeRTPcPM&t=310s) · [入手后的卡名](https://www.youtube.com/watch?v=SKVoeRTPcPM&t=314s)

Firestone 19.3.2 第 515757 行起按发动者职业筛神圣法术，第 522338 行起按发动者职业筛法术。用 HearthMate 发布库与卡库 256589 查询圣骑士，未知对手牌表时，武装教士在标准、狂野、普通竞技场、地下竞技场分别有 25、93、24、24 种，象牙骑士分别有 46、190、39、39 种。录像两组三选一在现版标准和狂野均完整命中。现版竞技场还包含教士的永存石中和修补时间线，排除了休养及骑士的三张录像选项。分别导入作者的套牌码后，两份起始牌表在标准都排除了灌注牌圣光护盾，教士降到 24 种，骑士降到 45 种。

将两局里观察到的发现效果放入同一个对手视角样例。象牙骑士在满血、没有实际治疗记录时，暗牌保持未知，未推断印刷费用，仍可展开 46 张候选，包括蛇颈龙骑手的祝福。武装教士的另一手牌实体仅有 25 张候选。让两张手牌分别公开后，点击对手的骑士行可见蛇颈龙骑手的祝福，教士行可见修补时间线。这个样例验证发布库归属；两段录像均来自出牌玩家，未提供对手客户端的 Power.log。

## 时光之穴版象牙骑士的两次发现和治疗

Christian Hearthstone 公布的狂野圣骑士套牌码含一张 DBF 102572，对应 `WON_045`。28:06 象牙骑士上场，布莱恩·铜须已在场，英雄有 20 点生命、9 点护甲。第一次战吼在神圣愤怒、阿达尔之手和审判恶徒中选中 4 费审判恶徒，生命升到 24。第二次在战争前线、游园日和坎格尔的无尽大军中选中 3 费游园日。28:30 两张法术都可在手牌中辨认，生命 27、护甲仍为 9；此时右侧放大的传奇随从是随后打出的狗仔队发现的。[上场和第一次发现](https://www.youtube.com/watch?v=7PjHCM_N0jo&t=1686s) · [第一次治疗和第二次发现](https://www.youtube.com/watch?v=7PjHCM_N0jo&t=1691s) · [两张入手和最终生命](https://www.youtube.com/watch?v=7PjHCM_N0jo&t=1710s)

Firestone 第 522336–522353 行对三个版本共用当前职业可发现的法术筛选。HearthMate 发布库在卡库 256589 下以对方圣骑士查询，标准 46 张、狂野 190 张，普通及地下竞技场固定池各 39 张。狂野含上述六张，标准含阿达尔之手，两类竞技场含阿达尔之手和审判恶徒。录像确认了选牌和治疗，未公开原始 Power.log，无法从画面确认两次战吼各自的日志块边界。核心版 `CORE_KAR_057` 仍待本版的直接证据。

另一份公开原局里，布莱恩在场时卡扎库斯的一次出牌（块 476）包含两个来自同一实体的独立效果块（477、478）；原版象牙骑士的单次发现与治疗顺序可在另一局的块 173 复核。参照这两种日志结构，将录像的两次战吼送入发布版，并交换第二次治疗和入手的记录顺序。对手手牌实体 88 只列 22 张 4 费候选，含审判恶徒；实体 92 只列 34 张 3 费候选，含游园日。打包前端来回悬停时依次显示 22、34、22 张，均保留未知牌名。该检查使用受控日志和宿主的候选窗展开事件。[布莱恩与卡扎库斯双战吼日志](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.brann_kazakus.hsreplay.xml) · [象牙骑士单次治疗日志](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.dirty_rat.xml)

## 众神之父的恩赐的过量治疗与发现

- `TTN_745`（DBF 98434）在 `210009`、`210640`、`256589` 和 `258741` 均为泰坦诸神系列的 3 费牧师神圣法术。卡文为恢复 8 点生命并按过量治疗值发现同费牌。2024 年《深暗领域》构筑原片未显示具体构建号，两次实际结算用于核对费用规则，37.2 的对应原局继续待证。 [官方卡面](https://hearthstone.blizzard.com/en-us/cards/98434-grace-of-the-highfather/) · [过量治疗的官方定义](https://news.blizzard.com/en-us/article/23921495/year-of-the-wolf-core-set-update) · [中英文卡表与统计复核](../target/codex-firestone-continuation/actual-evidence/dec2-highfather/version-and-aggregate.json)
- 11:08 以 3 费打出，英雄从 28 回到 30，过量 6。11:10 的同组三选一为莱登 `TTN_481`、过气明星 `ETC_349`、日斑巨龙 `WW_434`，均为 6 费。11:20 可见实选的莱登入手。14:06 无界空宇 `GDB_142` 攻击后剩 9/15，第二次施法恢复 6 点，过量 2。14:08 出选伪信徒 `TTN_484`、扩音机 `ETC_087`、摇滚巨石 `ETC_742`，均为 2 费，14:12 可见实选的伪信徒。六张选项在 `258741` 的原始费用均一致。无界空宇现版最大生命为 10，受控回放保持缺失 6 点、用现版 4/10 的输入。 [第一次施法](https://www.youtube.com/watch?v=jrDBdcqVu3w&t=668s) · [6 费三选一](https://www.youtube.com/watch?v=jrDBdcqVu3w&t=670s) · [莱登入手](https://www.youtube.com/watch?v=jrDBdcqVu3w&t=680s) · [第二次治疗目标](https://www.youtube.com/watch?v=jrDBdcqVu3w&t=846s) · [2 费三选一](https://www.youtube.com/watch?v=jrDBdcqVu3w&t=848s) · [伪信徒入手](https://www.youtube.com/watch?v=jrDBdcqVu3w&t=852s)
- 后端以同次成功施法的治疗目标、`HEALING` 实际数值、恢复后的伤害标签和入手实体的创建者确定一次发现的候选。满血目标可由当次明确生成确认 8 费。候选使用原始费用，并保留公开标签给出的实际手牌费用。无过量时无候选，治疗加倍等修改、英雄换实体或日志矛盾时保留费用未知，仍记录能从创建者确认的具名入手。公开的 `201392` 原始回放只观察到恩赐本身出选，未观察到它被施放。 [解析与归属](../crates/hm-core/src/log/power/highfather.rs) · [D64 定向回归](../crates/hm-core/tests/d64_creator_parent.rs) · [201392 原始回放](../target/firestone-public-game-logs/public-choices/icETMy3qSUqnj8eh68FuEZ.xml)
- 用 `258741` 双语生产卡库复跑标准、狂野、普通和地下竞技场，每组分别覆盖过量 6、2、8 的受控输入，共 24 组。同一模式中英文的候选卡号集合一致。三种费用的候选数在标准为 `23/71/16`，狂野为 `159/342/85`，普通和地下各为 `24/65/17`。两次历史发现的六张选项均在现版狂野池。核心和金标的共享回归 1,661 项通过、5 项沿用忽略，核心严格 Clippy 通过。 [24 组生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-highfather/production-258741.json) · [共享回归](../target/codex-firestone-continuation/actual-evidence/dec2-primus-runes/core-golden-integrated.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-highfather/core-clippy.log)
- Firestone 竞技场发现汇总标注 `256589`，恩赐名下有 53,951 局和 330 个出选卡号。按 `258741` 卡表核对，所有 0 费记录均为不可收藏的克苏恩技能，有 2,394 次出选分布在四张原价 10 费的可收藏牌。汇总没有同次施法、治疗修改或目标生命的归属证据，0 费或治疗加倍时的实际可选范围仍待逐局核对。 [Firestone 汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [费用分布](../target/codex-firestone-continuation/actual-evidence/dec2-highfather/version-and-aggregate.json)

## 磷光射击的法强与召唤费用

258741 的 `DEEP_003` 是 1 费猎人奥术法术，卡文把召唤费用与伤害量关联。其 `WILD_WEST` 系列属于当期竞技场，也可在狂野使用。旧 Firestone 源码快照用固定 2 费，19.5.8 的真实回调在中英文各 44 组赛制与职业输入里都返回固定 1 费。该回调提供的是参考候选。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/102158-shimmer-shot?set=showdown-in-the-badlands) · [Firestone 回调和证据索引](../target/codex-firestone-continuation/actual-evidence/dec3-shimmer-shot-372/observations.json)

2026 年 5 月 27 日发布的狂野奥术猎原片里，4:50 手中的磷光射击显示 4 点伤害，4:54 命中对方英雄并召唤 2/2，4:56 悬停读出 4 费地狱公爵 `CATA_493`。第二张在 4:57 再造成 4 点并召出另一只随从。17:19 对手施放卡面仍显示 1 点的磷光射击，命中随从并在对手一侧召唤。29:33 另一次发现给出磷光射击，29:40 同次施放后对面圣骑士的护甲从 13 降至 12，生命保持 30，本方新增一只随从。实见 4 费产物排除了两版 Firestone 给出的固定 1 费和固定 2 费，护甲一例确认只扣护甲也能召唤。三段都还不能区分伤害修正值与受圣盾或类似效果减免后的伤害值。录像未显示数字构建。同期 `241170`、`241958` 与 `242566` 的磷光射击和地狱公爵与 258741 双语卡文、费用、身材、派系和机制一致。 [4 伤与地狱公爵](https://www.youtube.com/watch?v=Zvuan7vF0MM&t=290s) · [对手未加成施放](https://www.youtube.com/watch?v=Zvuan7vF0MM&t=1039s) · [护甲一例](https://www.youtube.com/watch?v=Zvuan7vF0MM&t=1774s) · [35.4 牌组来源](https://hearthstone.blizzard.com/en-us/news/24266874/35-4-patch-notes) · [版本对照](../target/codex-firestone-continuation/actual-evidence/dec3-shimmer-shot-372/version-comparison.json)

474 份去重的原始输入里仅命中一份 `192896` 标准回放。魔法新发现 `TTN_476` 的 22 号选择里展示了磷光射击实体 235，实际选中并打出的是生而平等 `CORE_EX1_619` 实体 236。生产解析确认 235 只在弃牌区揭示，磷光射击施放数为零。258741 中英文四种赛制共八组受控回放通过。解析器读回当次 4 点伤害，已用牌详情保留同一施法创建的地狱公爵，1 点完全被护甲吸收时也保留伤害记录。后一次缺召唤身份时保留早前实见结果，该次费用候选保持未知。卡池金标通过。37.2 仍需同次记录修正伤害、实际减免与具名召唤或明确无召唤的原局。 [原始输入检索](../target/codex-firestone-continuation/actual-evidence/dec3-shimmer-shot-372/raw-evidence.json) · [原局及八组生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-shimmer-shot-372/production-replay.json) · [卡池金标](../target/codex-firestone-continuation/actual-evidence/dec3-shimmer-shot-372/current-pools.log)

## 莱妮莎·炎伤的友方随从施法历史

- `LOOT_216`（DBF 45539）在 `256589` 与 `258741` 均为狗头人与地下世界的 7 费 1/1 圣骑士随从。战吼对自身施放本局由己方施放在己方随从上的法术。暴雪 11.2 公告说明战吼以随机顺序施放，最多 30 次，并能处理抉择牌。详情展示符合条件的施法记录，不预测这次战吼的随机顺序、实际施放总数或未公开的抉择项。 [官方卡面](https://hearthstone.blizzard.com/en-us/cards/45539-lynessa-sunsorrow/) · [11.2 公告](https://news.blizzard.com/en-gb/article/21802981/update-11-2-june-5) · [现版多语言卡表](../target/coordination/overlay-removal/258741/CardDefs.xml#L664885)
- Firestone 19.5.8 第 126779–126788 行从当前查询侧的 `spellsPlayedOnFriendlyMinions` 读取卡号。第 205051–205089 行逐次追加成功施法及其目标，保留同名重复项。HearthMate 沿用现有施法时间线和原始 `PLAY` 目标。只读取成功封口的手动施法，目标须为施法方同侧的随从。反制、英雄、敌方和自动重放不进入候选。对手已用行读取该次打出时保存的记录。断线、缺少目标或结算不明时保留未知，改写目标后的服务器结算仍待实际日志。 [候选实现](../crates/hm-core/src/tracker/pools/oracles_history.rs) · [Firestone 回调回执](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/firestone-reference.json)
- 2018 年 HysteriA 原片在 0:08 显示 7 费 1/1 的原版莱妮莎，0:10 打出后法力由 9/9 降到 2/9，0:13 战吼出现术士法术牺牲契约 `NEW1_003`，0:17 莱妮莎离场。此前原始施法和对局构建号未上镜。这是 11.2 前的历史结算，牺牲契约的手动目标在 17.0.2 改成友方恶魔，不能由旧片推断现版自毁。11 月 28 日公开狂野牌表仍收录原版，但 37.2 逐次具名重放继续待原局。 [原片出牌](https://www.youtube.com/watch?v=HQferouGG7U&t=10s) · [术士法术结算](https://www.youtube.com/watch?v=HQferouGG7U&t=13s) · [牺牲契约改卡公告](https://us.forums.blizzard.com/en/hearthstone/t/1702-balance-patch/30521) · [11 月 28 日狂野牌表](https://www.hearthpwn.com/decks/1466852-paladin)
- 墨泽 2018 年国服竞技场原片在 10:45 打出莱妮莎，法力从 10 降到 3，随后打出另一张 3 费随从。战吼过程中可辨认 10:51 的 6 费剑龙骑术 `UNG_952`、10:52 的智慧祝福 `EX1_363` 和 10:55 的王者祝福 `CS2_092`。11:03 场上的莱妮莎是 14/15。当前 `258741` 的剑龙骑术已是 5 费，画面没有数值构建号，几张法术最初的手动目标仍待逐一配对。 [莱妮莎入场](https://www.bilibili.com/video/BV1RW411J7Cd/?t=645) · [剑龙骑术与智慧祝福](https://www.bilibili.com/video/BV1RW411J7Cd/?t=651) · [王者祝福](https://www.bilibili.com/video/BV1RW411J7Cd/?t=655) · [最终身材](https://www.bilibili.com/video/BV1RW411J7Cd/?t=663) · [结算画面索引](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/BV1RW411J7Cd/battlecry-detail.jpg)
- `258741` 标准、狂野、普通和地下竞技场各有中英文受控回放，共 8 组。己方详情为阿达尔之手，对手手牌和已用行保留两次智慧圣契。后来对手手动施放力量祝福，只有尚未打出的另一张莱妮莎增加该牌。8 组的实际卡号和 Firestone 回调相同。两项定向回归包含反制标签后到、自动重放、未知目标、断线历史缺口和重复出牌。 [生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/production-258741.json) · [定向回归](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/history-second.log) · [核心严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/core-clippy-first.log)

## 时光之穴版玉莲帮密探

Christian Hearthstone 公布的幻变青玉潜行者套牌码含两张 DBF 103235，对应随包卡库中的 `WON_332`。对术士一局，13:36 打出这张 3 费 3/3 随从，13:39 出现刀扇、星火术和先祖知识。13:45 刀扇进入手牌最右，记牌器里原套牌的两张刀扇仍在牌库。对战士一局，19:16 再次打出密探，19:20 选中星辰坠落。[原作者录像及套牌码](https://www.youtube.com/watch?v=YFaqtFWr-3s) · [第一局战吼](https://www.youtube.com/watch?v=YFaqtFWr-3s&t=816s) · [刀扇入手](https://www.youtube.com/watch?v=YFaqtFWr-3s&t=825s) · [第二局战吼](https://www.youtube.com/watch?v=YFaqtFWr-3s&t=1156s)

Firestone 第 523453–523475 行按德鲁伊、潜行者、萨满祭司三职业筛选来源候选和未知生成牌。HearthMate 在卡库 256589、对方潜行者的输入下，标准候选 275 张，狂野 1302 张，普通和地下竞技场固定池各 242 张。四个赛制都可列出刀扇，只有狂野同时收录录像里出现的四个牌名。录像能确认当年幻变的两次选择；其余赛制的数量来自当前卡库。

## 竞技场选英雄的职业胜率、强度和推荐

Firestone 19.3.2 第 100249–100273 行按职业合计胜场和场次，第 318733–318773 行把对应职业的胜率和档位交给每个候选英雄。第 294395–294425、294450–294502 行按同一模式各职业胜率的平均值和总体标准差划分 S 至 E 档。HearthMate 现将这一档位显示在候选英雄下方、独立侧窗的胜率提示及主窗候选行。选英雄显示分职业胜率，选英雄技能显示当前职业与技能组合的胜率。每个职业的统计按普通和地下竞技场分别计算。

同一份本机缓存分别输入解包原函数和 HearthMate 发布库，两种竞技场各 11 个职业，22 项的胜率与档位逐项一致。以历史选秀日志中反复选看的冬天爷爷麦格尼、勇士泰兰德、芬利与梅森为例，普通竞技场分别为 56.58%（C）、55.73%（C）、61.92%（A），地下竞技场为 55.08%（B）、54.55%（B）、56.27%（B）。原日志最终选中勇士泰兰德。以上数字来自本次缓存。用发布版舞台和独立侧窗加载这组三选一，已核对两个模式的推荐、胜率和强度文字。[原局选英雄记录](acceptance/wave-b-2026-10-14/hs/Arena.log.redacted.log#L30)

HearthMate 沿用每项至少 100 场的推荐门槛。只要一名候选缺数据或不足 100 场，或者最高胜率并列，就不给三选一标单独推荐。已用只保留牧师样本、圣骑士仅 99 场、全部职业胜率均为 50% 的输入分别复核。样本不足的职业没有档位，全职业胜率相同时也没有档位。新客户端同一局的两端叠层仍待实战验收。

Firestone 选英雄时按职业取第一条攻略，并显示作者与补丁（103486–103505、294407–294416）。改用 HearthMate 发布版请求头后，攻略源可读。2026 年 12 月 1 日取得 12 条英文记录，其中 11 条可按合法职业匹配。圣骑士使用 10 月 20 日的 `paladin` 条目，另有一条拼作 `paldadin` 的 7 月旧记录。11 条的作者均为 dreads，攻略标记均为 37。同期补丁索引的 132 项以客户端构建号作 `number`，没有 37，Firestone 的精确匹配也得不到补丁名称。可显示作者、原文、日期与来源标记 37，不能据此指定某个 37.x 小补丁。HearthMate 在普通竞技场和地下竞技场按候选英雄的职业匹配攻略，支持英雄皮肤。职业攻略在三选英雄时单独加载，主窗候选行、叠层的「职业攻略」和独立侧窗可展开英文原文及出处。缺少职业胜率时仍可读攻略，推荐继续按胜率样本判定。[职业攻略源](https://static.zerotoheroes.com/hearthstone/data/arena/strategies/hero-strategies.gz.json?v=2) · [同期补丁索引](https://static.zerotoheroes.com/hearthstone/data/patches.json)

用发布库取得全部 11 个职业的攻略，随后断网重新打开缓存，正文与署名逐项一致。对普通、地下各输入有胜率及攻略、只有胜率、只有攻略三种情况。以历史候选勇士泰兰德为例，在 1366 × 768 的发布前端，主窗候选行获得焦点、独立侧窗悬停短名称、选英雄叠层悬停「职业攻略」均可读到完整的 385 字符英文正文、作者、补丁及日期。锁定穿透时按住 Alt 悬停也可显示全文。该核对以历史三选一驱动发布前端，当前客户端与 Firestone 同局选英雄的实战验收仍待完成。

## 竞技场选牌的高胜选取率

普通竞技场当前提供 0 胜和 4 胜两档选取次数，地下竞技场另有 6 胜和 8 胜。将本机四份统计文件逐行交给 Firestone 19.3.2 的 `buildDraftStats`（99945–99947、100109–100129 行），它只找 6 胜或 3 胜。普通竞技场全职业的 1,073 行和牧师的 304 行均返回空的高胜选取率。地下竞技场的 1,118 行全职业记录和 304 行牧师记录均取 6 胜档。

HearthMate 按卡保存采用的胜场档。优先取有效的 6 胜样本，其次取 4 胜、旧版 3 胜，只有 8 胜可用时使用 8 胜。零次选中可显示 0%，零次提供或选中次数多于提供次数的档跳过。日斑巨龙在普通竞技场牧师的 4 胜档被选中 190/366 次（51.9%），在地下牧师的 6 胜档被选中 1,147/2,053 次（55.9%）。两份记录都使用本职业的数据。候选牌标出相应的胜场档；待战牌表悬停选取率可查看采用的档位。当只有全轮次选取率时，待战牌表标明「全部轮次选取率」。

发布库逐行复算了这四份缓存中的 2,799 条记录，均与该档选中次数除以提供次数一致。用同一份日斑巨龙数据驱动 1366 × 768 的发布前端，普通与地下的候选牌下方和待战牌表分别显示 51.9% 和 55.9%，待战数字的悬停提示分别标出 4+ 胜和 6+ 胜。主窗按现有取整规则显示 52% 和 56%，同时标明胜场档。此项尚待当前客户端与 Firestone 当局同屏核对。

## 竞技场选牌与成牌的胜率基准

Firestone 第 100243–100249 行按主职业及所选英雄技能查胜负记录，第 103591–103637 行计算入组和抽到时的胜率差，第 306974–306975 行在显示时保留两位小数。HearthMate 原先在选牌、重抽和历次抓牌使用整个职业的平均值，成牌列表使用职业和技能的联合样本，评分还会提前舍入到一位小数。现有四个入口共用基准。命中技能样本时显示技能、基准胜率与场次，技能未知或无匹配样本时使用该职业的整体记录。

以本机缓存中牧师的日斑巨龙为例，普通竞技场次级治疗术胜 15982/28676 场，地下竞技场胜 162668/298171 场。将这两份数据分别交给解包中的 Firestone 原函数和 HearthMate 发布库选牌入口，四个影响值在小数点后十位内一致。打包的悬浮层显示，普通竞技场入组影响为 −0.03 个百分点，抽到影响为 +2.28；地下竞技场分别为 −0.04 和 +2.66。另用牧师配战士技能、未知技能和缺失技能分别核对了基准选择。这些读数来自本机云统计和实际界面渲染，仍待游戏内同屏验收。

## 时光之穴版污手街情报员

Roffle 的幻变战士套牌码包含两张 DBF 103234。随包卡库将其对应到 `WON_331`。32:47，玩家手牌中可见这张 2 费 2/2 的污手街情报员；32:49 它从手牌进入场上。32:51 的三个选项依次为猎人的快速射击、圣骑士的战马训练师和战士的怒袭。32:53 怒袭进入手牌最右侧。[原作者录像与套牌](https://www.youtube.com/watch?v=xYbnoUIAiPM) · [来源卡](https://www.youtube.com/watch?v=xYbnoUIAiPM&t=1967s) · [发现选项](https://www.youtube.com/watch?v=xYbnoUIAiPM&t=1971s) · [入手结果](https://www.youtube.com/watch?v=xYbnoUIAiPM&t=1973s)

Firestone 19.3.2 在 521093 附近让两个版本共用猎人、圣骑士、战士职业筛选，已知来源的候选窗与隐藏生成牌的候选提示都用这项筛选。用战士视角查询 HearthMate 随包卡库 256589，标准为 278 张，狂野为 1309 张，普通与地下竞技场的固定名单均为 243 张。狂野包含录像的三个牌名，其余三个输入包含快速射击和怒袭。录像记录的是当年的幻变发现，不能凭这三个选项推算当时完整卡池或每个职业的出现概率。

## 幻变术士的三张生成来源

Roffle 的幻变术士录像附有原始套牌码。按卡号解码，牌库中有两张黑市摊贩（102639，WON_096）、两张暗金教信使（102674，WON_130）、两张虚空召唤（52263，EX1_181）。前两张都能落实到时光之穴版。第一局的黑市摊贩在起手，第二局的暗金教信使也在起手。[原作者录像与套牌](https://www.youtube.com/watch?v=si-duqJOk7Q)

| 来源 | 画面可确认的结果 | HearthMate 256589 术士候选数（标准 / 狂野 / 固定普通竞技场 / 固定地下竞技场） |
| --- | --- | --- |
| 黑市摊贩 | 0:59 上场。三个选项依次是亡灵药剂师、蹩脚海盗、鱼人袭击者。玩家选了亡灵药剂师，1:07 手牌最右可见其卡面。另一次结算选了虚空行者。[三选一](https://www.youtube.com/watch?v=si-duqJOk7Q&t=60s) · [入手](https://www.youtube.com/watch?v=si-duqJOk7Q&t=67s) · [另一次选择](https://www.youtube.com/watch?v=si-duqJOk7Q&t=1900s) | 39 / 202 / 38 / 38。狂野包含上述四个牌名，其他三组只包含蹩脚海盗。 |
| 虚空召唤 | 对萨满的第一回合抽到这张 1 费法术。原手牌最右是幸运币，法力从 1/1 降至 0/1，玛尔加尼斯随后出现在币的右边。原始牌库中那张玛尔加尼斯仍在记牌器的牌库列表里。[抽到法术](https://www.youtube.com/watch?v=si-duqJOk7Q&t=708s) · [生成后手牌](https://www.youtube.com/watch?v=si-duqJOk7Q&t=712s) | 41 / 190 / 29 / 29。其中狂野池包含玛尔加尼斯。 |
| 暗金教信使 | 同一局第二回合，12:07 上场，选项为冰枪术、爆晶药水、圣殿执行者。结束回合时爆晶药水在手牌最右。[信使上场和三个选项](https://www.youtube.com/watch?v=si-duqJOk7Q&t=727s) · [实际入手](https://www.youtube.com/watch?v=si-duqJOk7Q&t=736s) | 279 / 1309 / 242 / 242。其中狂野池包含这三个牌名，其他三组均未收录。 |

Firestone 19.3.2 第 517923–517935 行让黑市摊贩各版共用 1 费与发现职业筛选。第 516668–516680 行要求虚空召唤的候选同时是随从和恶魔。第 522882–522892 行把信使的候选限定在法师、牧师、术士。录像对应当年的幻变轮换，表中的四组数值取自当前固定输入。

## 同一副德鲁伊牌表中的共生术和腐毒贿赂

标准抢先体验赛中，德鲁伊的牌表带有两张腐毒贿赂。33:27 玩家展示并施放的是 1 费共生术，33:30 的三个选项从左至右是猎人的巨狼的恩赐、牧师的暮光侵扰、法师的生命火花。33:36 选中巨狼的恩赐并打出，33:38 游戏再显示它自己的两个抉择效果。这一局可以核对共生术的发现及实选。[出牌](https://www.youtube.com/watch?v=PaKTvRimAfQ&t=2007s) · [发现](https://www.youtube.com/watch?v=PaKTvRimAfQ&t=2010s) · [实选](https://www.youtube.com/watch?v=PaKTvRimAfQ&t=2016s) · [打出后的两项效果](https://www.youtube.com/watch?v=PaKTvRimAfQ&t=2018s)

Firestone 19.3.2 第 529648–529657 行对共生术的悬停候选和暗牌候选均要求抉择且来自其他职业。以德鲁伊和卡库 256589 调用 HearthMate 发布核心，共生术在标准、狂野各列 10 张，均含上述三张。腐毒贿赂在相同输入下分别列 10、63 张，两种赛制中与共生术的候选卡号交集均为空。腐毒贿赂的具名结算见下文。

## 腐毒贿赂给双方的野性之怒

标准抢先体验赛的德鲁伊对术士，18:43 共生术发现了麻痹睡眠。紧接着 18:47 腐毒贿赂给出野性之怒、森林再生和乌鸦神像。18:49 德鲁伊选中野性之怒，18:52 该牌位于手牌最右。18:53 展开的游戏行动历史把腐毒贿赂直接连到野性之怒。[前一次发现](https://www.youtube.com/watch?v=HRuqy6O7Du0&t=1123s) · [腐毒贿赂的三个选项](https://www.youtube.com/watch?v=HRuqy6O7Du0&t=1127s) · [入手与行动历史](https://www.youtube.com/watch?v=HRuqy6O7Du0&t=1132s)

18:56 德鲁伊打出 3 费野性之怒，19:01 画面上同时显示英雄 4 攻和 8 甲，对术士的攻击造成 4 点伤害。19:19 术士打出自己的野性之怒，19:22 英雄获得 8 甲，头像未显示攻击力。录像能确认两边各自使用的牌、结算顺序与效果；原始日志的实体号、复制标签、重连时序和两端叠层仍待原局核对。[德鲁伊打出](https://www.youtube.com/watch?v=HRuqy6O7Du0&t=1136s) · [德鲁伊的攻甲](https://www.youtube.com/watch?v=HRuqy6O7Du0&t=1141s) · [术士打出并获得护甲](https://www.youtube.com/watch?v=HRuqy6O7Du0&t=1159s)

以 256589 随包卡库、德鲁伊和发布核心查询腐毒贿赂，标准 10 张、狂野 63 张，均含录像中的三个牌名。Firestone 19.3.2 第 524894–524904 行对悬停及隐藏选牌仅筛选抉择牌，已公开的牌跳过候选猜测。此次录像只涉及德鲁伊施放。其他职业的候选差异和玩家样本见[跨职业发现与巨型候选](#跨职业发现与巨型候选)。

## 可疑的摊贩与法师打出的邪能学说

Christian Hearthstone 的狂野录像中，术士在 1:38 打出可疑的摊贩（`NX2_044`）。1:40 起画面完整列出邪能学说、火羽精灵、南海船工。1:53 法师打出邪能学说，牌面下方明确标出由可疑的摊贩创建。这个标记能把法师拿到的复制和术士上回合的战吼对应起来，也确定了术士选的是哪一张。[打出与发现](https://www.youtube.com/watch?v=Oy3VQjU3uGA&t=98s) · [法师打出的复制牌](https://www.youtube.com/watch?v=Oy3VQjU3uGA&t=113s)

Firestone 19.3.2 主包第 529442–529452 行让悬停候选和对手暗牌沿用同一个按当前职业筛选的 1 费池。HearthMate 用随包卡库 256589 查询狂野术士，202 张候选含上述三个牌名。另用受控日志从猜牌方复核出牌详情，猜中产生一次复制事件，赠牌和摊贩出牌行都能查到邪能学说。猜错时没有发放复制，也没有把猜测写进原暗手牌。原录像提供结算证据，受控日志用来核对 HearthMate 的事件归属。

## 战士连续发现的两把武器

Kenneth Henseler 的战士内战录像保留了发动者的手牌、两次选择和旁边的 Firestone 牌库。7:37 战士打出符文供能魔像，右侧的可疑的海盗此时仍在牌库。第一组是匠人之锤、奥达奇战刃、疾速矿锄；第二组选项出现时，疾速矿锄已经在手里。第二组是斩炎、搓盘机、断魂，7:58 画面确认选中斩炎。8:01 战士装备疾速矿锄，斩炎仍在手里。[魔像出牌](https://www.youtube.com/watch?v=MwQPbvMExTc&t=457s) · [第一组](https://www.youtube.com/watch?v=MwQPbvMExTc&t=461s) · [第二组与实选](https://www.youtube.com/watch?v=MwQPbvMExTc&t=477s)

在随包卡库 256589 按狂野战士查询，上述六个牌名都在魔像的候选里，可疑的海盗只包含匠人之锤。另用受控的对手视角复核出牌详情：两张刚进对手手牌时均保持未知。第一张装备后，魔像已公开的结果只有疾速矿锄。第二张在手中公开后，魔像的同一次出牌才同时列出疾速矿锄和斩炎，随后打出斩炎也只保留一份。海盗的出牌行始终没有这两张结果。录像的六个选项都是职业武器，魔像能否发现中立武器仍待证。

## 核心空中悍匪在标准天梯拿到的两张海盗

2026 年 8 月 28 日，Christian Hearthstone 发布的标准战士录像说明附有套牌码。解码后，30 张起始牌中有两张核心空中悍匪（DBF 127088，`CORE_DRG_024`），血帆袭击者和沙赫柯特工兵均未编入。战士内战 5:18 的起手展开空中悍匪，第一回合抽到喷发火山，5:39–5:41 悍匪上场。5:45 玩家展开新到手的血帆袭击者，牌面显示 2 费 2/3。对牧师一局，14:03 悍匪仍在手中，14:06 已上场，14:10 最右侧多出 4 费沙赫柯特工兵。赤红深渊是该回合抽到的地标。[作者套牌与第一局起手](https://www.youtube.com/watch?v=U-9XW8SFk5s&t=318s) · [血帆袭击者](https://www.youtube.com/watch?v=U-9XW8SFk5s&t=345s) · [沙赫柯特工兵入手](https://www.youtube.com/watch?v=U-9XW8SFk5s&t=843s)

Firestone 19.3.2 第 528249 行登记两版悍匪。HearthMate 用 256589 卡库重放此前标准对局的第 102 号暗牌，按来源查询得到 15 张候选，包含本次录像的两个牌名（`CORE_NEW1_018`、`CORE_ULD_280`）。这能验证旧日志暗牌的候选，旧日志自身仍未公开 102 号实体的最终牌名。

## 敦霍尔德卧底变成恐鳞

2024 年 11 月 11 日的玩家原图在同一张恐鳞牌面旁，展开了「敦霍尔德卧底」附魔和「剧毒」两个提示。恐鳞为 3 费 4/2 野兽。这直接把变形来源、当前牌名和附加能力对应到同一张牌。画面没有产物的内部卡号，也看不出赛制。256589 卡库有两个同名同身材的恐鳞，分别为 `AT_063t`、`WON_025`。[当事人原帖](https://www.reddit.com/r/hearthstone/comments/1goyiny/) · [附魔与牌面原图](https://i.redd.it/tfvx72x8ab0e1.png)

Firestone 19.3.2 第 518909 行按三费随从筛选。用受控事件复核发布库的对手手牌时，隐藏变形仅提供候选；狂野场景按牌名列出 820 张，含恐鳞。分别以两个恐鳞卡号公开同一手牌实体，两次都恢复对应实际牌面，悬停可查下一回合的三费剧毒候选。原图没有出现卧底变回自身，七项候选差异中这一项仍待取证。

## 猜中可疑海盗后拿到的武器

2022 年 8 月 4 日的原图中，对手场上有 3/4 可疑的海盗，装备的剧毒武器显示 1 耐久。猜牌方展开手里的毒袭之弓（`WC_037`），同样显示 1 耐久。发帖玩家说明对手先装备并攻击，他们接着拿到这张弓。历史收藏牌表 154203 中只有原版 `REV_006`，当时尚无核心重印。截图没有逐项展示竞猜选项。现版猎人狂野的 27 张武器候选含这把弓。保留实际竞猜日志的共用附魔 `REV_000e`，把母卡、选中和入手的牌面替换为海盗与毒袭之弓，发布库在猜中时把一把弓归入海盗赠牌，猜错时为零。截图里的耐久是当局实际值。[原帖](https://www.reddit.com/r/hearthstone/comments/wg0trp/) · [双方武器原图](https://i.redd.it/mw0gones3pf91.png) · [历史收藏牌表](https://api.hearthstonejson.com/v1/154203/enUS/cards.collectible.json)

一名玩家把可疑的海盗交给恶魔猎手，对方当回合打出海盗、发现并装备了武器。玩家没有公开武器名。Firestone 第 529456–529469 行按武器类型与发动方职业计算悬浮和暗牌候选。[玩家描述的对局](https://outof.games/realms/hearthstone/3xp/rewards-track-current-progress-60/?page=1)

另一位玩家在黑麦切割者成就帖回复，采用可疑的海盗后第二次尝试即完成。主帖的截图与套牌属于使用符文供能魔像的潜行者。回复者没有附上海盗发现武器的画面或日志。[成就原帖与玩家回复](https://www.reddit.com/r/hearthstone/comments/1egodsv/)

过去，下一回合猜牌成功只更新仍在对手手里的原牌，点击对手此前打出的海盗看不到我方收到的武器。现在，猜牌附魔记住生成它的那一次出牌。猜中的选项确实进入我方手牌、创建者与显示来源吻合时，记牌器把这张卡图加入对应出牌的赠牌分组。已装备的原武器无需再占对手手牌。猜错、选项留在一旁时不会产生赠牌。炼金师、侍应、海盗和摊贩使用同一条判断。

定向验证用同一海盗实体先后打出两次。对手已装备第一次发现的血吼，我方后来猜中并收到复制，第二次猜错。点开海盗的出牌行，血吼只出现在「此前打出送入我方手牌」，第二次发现的对手暗牌保持未知。发布版悬浮窗在 1440×900 的受控场景中展开了该分组，成功解码血吼的中文卡图，关闭后回到原行。血吼是这项验证使用的武器，上方原图中能核实的实际武器是毒袭之弓。

### 萨满手里的死亡脚步

标准天梯归档 `d274d949` 第 12541–12545 行中，蔽影密探（31）展示窒息、吞噬和死亡脚步（160）。第 12644、12664 行确认萨满选中死亡脚步并拿到手里。第 15057 行起，游戏列出的合法冻结目标包括双方英雄和双方各一台不稳定的原型机。实体 160 此后一直留在手里，直到第 28834 行对局结束。

按原始事件在第 12665、15058 和 28000 行查询我方手牌，随包卡库 256589 三次均返回相同的 41 张法术。其中 35 张萨满单职业、1 张牧师和萨满共用的力敌万世、5 张中立。Firestone 主包第 518063 行的规则按使用者职业筛选法术。这次查询保留了当前萨满的职业；死亡脚步的印刷职业和上一组密探选项都是死亡骑士。

把这份原局查询结果交给 1440×900 发布版悬浮层，悬停显示 9 张预览和总数 41，按住 Shift 后的 41 张卡图顺序与查询相同，首张、中间和末张都能滚到并解码。这里使用原局事件和模拟的悬停位置。萨满施放时的发现结果仍待实战。

### 标准死亡骑士用死亡脚步发现感染吐息

RazerXPGaming 11 月 17 日公开的标准三冰死亡骑士录像中，牌组码用 HearthMate 解码为标准且含两张 DBF `127412`，即 `CORE_CATA_009`。第六回合约 4:19，死亡骑士用死亡脚步指定对手右侧的 6/6 随从，随后该随从出现冰冻。4:24 至 4:31 的选项依序为焦油狂潮 `TLC_439`、感染吐息 `EDR_814`、赤红汲取 `TIME_612`。约 4:32，中间的感染吐息进入死亡骑士手牌，同回合用掉剩余两费后召出蛭。 [原片与牌组码](https://www.youtube.com/watch?v=romkCf6EnX8) · [施法和目标](https://www.youtube.com/watch?v=romkCf6EnX8&t=259s) · [三选一](https://www.youtube.com/watch?v=romkCf6EnX8&t=264s) · [入手](https://www.youtube.com/watch?v=romkCf6EnX8&t=272s) · [后续结算](https://www.youtube.com/watch?v=romkCf6EnX8&t=281s)

按录像重建可复跑的 `Power.log` 输入，给死亡骑士和对手分别分配控制方 1、2，给施法、冻结目标、实选分配实体 20、50、62。原片没有公开原始日志、内部实体号或目标卡号。生产解析器确认 20 属于控制方 1，50 为控制方 2 的冻结目标，三张选项来自同一施法。`EDR_814` 从暂存区进入控制方 1 的手牌，追踪器把生成来源记为 `CORE_CATA_009`，随后收到同一实体的施放。按随包库 256589 查询，HearthMate 与 Firestone 两版的标准死亡骑士候选均有 45 张，包含三个实际选项。

回放输入和验收输出保存在 `target/codex-firestone-continuation/actual-evidence/` 下的 `deaths-advance-video-reconstruction.power.log` 和 `deaths-advance-video-check.txt`。复跑使用 `target/codex-firestone-continuation/hammer-replay/src/bin/deaths_advance_replay.rs`。

### 猜牌选项少于三个时的赠牌记录

在 256589 卡库中按 11 个职业分别查询可疑的海盗，标准、狂野、普通竞技场、地下竞技场合计 44 组。7 组只有一张候选：标准德鲁伊的诡计法杖（JAIL_875），标准及两种固定竞技场卡池中，术士的时空之爪（END_016）和牧师的黑暗帝国之刃（BE_227）。这里统计的是候选名单；客户端是否自动发牌或打开竞猜，取决于当次实际事件。2024 年 10 月有玩家报告竞技场两次打出海盗都没有触发发现，帖子没有披露职业、候选或武器名。[竞技场玩家记录](https://us.forums.blizzard.com/en/hearthstone/t/suspicious-pirate-doesnt-work-in-arena/136724)

2023 年的对决模式中，一位德鲁伊玩家记录打出可疑的海盗后只见到世界之树的嫩枝（LOOT_392）。原帖没有录像，也没有说明对手是否猜中或收到复制。因此它能旁证单选项确实出现过，尚不能用于核对标准、狂野或竞技场的赠牌。[德鲁伊玩家原帖](https://us.forums.blizzard.com/en/hearthstone/t/fol-cards-not-generatable-in-duels/105790)

原解析器在收到猜牌选项和确认赠牌时都要求恰好三个实体。用两个选项、血吼已实际进入我方手牌的受控事件重放，修复前海盗出牌详情漏掉血吼。现在按同一猜牌附魔、选择者、被选实体以及实际入手确认赠牌。重复实体、未列出的答案和没有入手的选项均不记为赠牌。

发布版还重放了可疑的炼金师的三选一原局，玩家猜中并获得龙火护符（ONY_029），出牌详情记录一次。保留原选中实体和入手事件，分别将选项列表缩到两个和一个，结果均保留同一张龙火护符。改成猜错，赠牌为零。这三个改动后的场景是受控对照，可疑的海盗的毒袭之弓另有[实际赠牌原图](#猜中可疑海盗后拿到的武器)。[炼金师原局](https://hsreplay.net/replay/eyyMr3JwqNjiDyi2AJak7j)

## 丢弃辎重的两次发现

HSideas 的标准战士对法师原局，1:56 战士手里有丢弃辎重，5/5 法力、11 点护甲。打出后还剩 3/5 法力，第一次给出盾牌猛击、绝命乱斗、化工泄漏。2:02 手牌最右多出盾牌猛击，此时仍有 11 点护甲。第二次给出莎拉达希尔、预留泊位、腱力金杯，此时护甲已降到 9。2:10 手牌最右的两张依次是盾牌猛击、腱力金杯。两次发现都来自这张丢弃辎重，录像能确认同一次出牌的两个实选结果。[出牌与第一次发现](https://www.youtube.com/watch?v=8mowPsuokSI&t=116s) · [第二次发现前后](https://www.youtube.com/watch?v=8mowPsuokSI&t=122s) · [两张入手牌](https://www.youtube.com/watch?v=8mowPsuokSI&t=130s)

Firestone 522709 行按来源职业列出法术。随包卡库 256589 的战士标准候选有 40 张，在录像六个选项中只包含莎拉达希尔。狂野有 169 张，六个牌名齐全。普通和地下竞技场固定基线各有 33 张，均包含其中的预留泊位、腱力金杯。录像对应的旧版标准轮换与这些基线分别记录。

## 织漩者发现棱光元素

Roffle 的狂野法师在第六回合用减为 1 费的灼烧击杀对手的 2/2 随从。第七回合打出织漩者后，发现界面从左到右为火羽凤凰、奥术统御者和棱光元素。法师选择棱光元素，先用剩余 2 点法力打出流水档案管理员，再打出减为 0 费的棱光元素。此时出现的新一轮发现归棱光元素。[灼烧造成 4 点伤害](https://www.youtube.com/watch?v=MRM0hsfUwpk&t=1214s) · [织漩者的三个选项](https://www.youtube.com/watch?v=MRM0hsfUwpk&t=1249s) · [棱光元素上场](https://www.youtube.com/watch?v=MRM0hsfUwpk&t=1255s)

Firestone 的 532348–532354 行按随从类型、元素种族和职业筛选，95252–95253 行处理手牌及牌库的法术协同。HearthMate 随包卡库 256589 的法师狂野池有 155 张，包含原局全部三个牌名。标准池有 33 张，普通和地下竞技场的固定基线各 35 张，三者只包含这三个牌名中的火羽凤凰。卡池数量对应当前基线，录像记录的是当年的一次发现。

Firestone 的 79653–79659 行还为沼泽之子及其核心版、洪流、破碎奔行者和余震检查上回合施法。HearthMate 已补接洪流、破碎奔行者和余震。洪流与余震满足条件时减费，破碎奔行者满足条件时对所有其他随从造成 2 点伤害。悬浮在我方手牌上能看到有结算记录的上回合法术卡图。只观察到手牌激活标记时显示条件状态，完整回合里没有施法时显示所缺条件，记录不足时保留未知。定向用例覆盖六个卡号，核对了双方分开记账、当回合施法、正常结算、被反制及重连缺记录。用发布版悬浮窗输入两组受控详情，有施法时同时看到灼烧卡图和 155 张狂野候选，无施法时同时看到所缺条件和同一候选池。

### 沼泽之子的逐实体激活

12 月 3 日复现了沼泽之子两张手牌的客户端激活标签不同步时，已激活的那张也失去提示。修后手牌行和详情按当前实体读取 `POWERED_UP`（数字标签 `386`），原版与核心版可各自显示条件。该实体缺标签时查实际施法历史，同条件的其他牌也用施法历史。两种状态都可查参考法术候选。256589 与 258741 的两个印次均为 3 费，双语条件卡文一致。旧竞技场 217964 原局提供核心版在上回合用幸运币后发现星云的结算。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-marshspawn/before.log) · [印次与原局头](../target/codex-firestone-continuation/actual-evidence/dec3-marshspawn/carddefs-and-public-replay.json) · [历史原局](https://hsreplay.net/replay/AkDCY858tyDfwq3F8QUerz)

258741 双语四种模式共核对 32 个手牌位置，同时读取手牌标记与详情条件。数字和文本标签交换取值后，提示随各自实体正确更新。两种印次和激活状态的参考候选逐卡号相同，萨满视角标准 41 张、狂野 184 张、普通与地下各 40 张。23 项条件回归通过。 [双语候选与手牌回包](../target/codex-firestone-continuation/actual-evidence/dec3-marshspawn/production-query-exact.json) · [条件回归](../target/codex-firestone-continuation/actual-evidence/dec3-marshspawn/targeted.log)

## 触发的野兽绊索召唤量产品9号

Dreads 对 SATORU 的地下竞技场原局中，第九回合猎人剩 2/9 法力、场上三只随从，手里有一张金色「量产品9号」。1:01:50 抽到的卡面写着「触发的野兽绊索」（JAIL_879t）和「抽到时施放，随机召唤一只五费野兽」。到 1:01:55，场上最右多了一只与手牌同画的普通 4/4 传说野兽「量产品9号」（MIS_914），金卡仍在手里，右侧新抽到警卫犬，法力仍为 2/9。Firestone 的牌库计数从 17 变成 15，母卡「野兽绊索」仍在库中。[翻开衍生法术](https://www.youtube.com/watch?v=cmfjut5yjbk&t=3710s) · [召唤后场面与手牌](https://www.youtube.com/watch?v=cmfjut5yjbk&t=3715s)

Firestone 19.3.2 的 515809–515828 行让母卡和洗入版共用五费野兽候选。逐项查询 HearthMate 发布核心，随包卡库 256589 中母卡和衍生的候选卡号、顺序在四种模式均一致。猎人标准 19 张、狂野 59 张、普通与地下竞技场固定基线各 13 张。狂野包含量产品9号和实验体9号，当前竞技场基线均未收录。录像能确认那一局的召唤结果；当期竞技场的完整轮换与本机同屏仍待取证。

另有 8 月 14 日标准原局的逐实体记录。09:58:32 母卡 59 直接创建场上的环形山实验体（DINO_435，实体 164），随后公开两张「触发的野兽绊索」165、166，创建者均为 59，两者都隐藏回牌库。对局结束前这两张副本均没有自己的施法记录。[标准原局](https://hsreplay.net/replay/Y9BqyG8w4BcNHtbt3E2nfM)

点击对手已用的野兽绊索，先前只能看到洗入的法术后来施放过。现在还会显示那次施放实际召唤的随从卡图，连续打出两张绊索时分别列在「本次洗入的法术召唤了」与「此前洗入的法术召唤了」。只有副本实体、创建者、控制方和当次施法记录均吻合才关联。定向回归先后洗入两张绊索，让较早的副本后触发，在直接触发与内层法术效果中分别生成实验体9号和量产品9号，并插入由其他实体创建的同名随从。两次出牌的卡图归属均正确，每只只记录一次。发布版悬浮窗用上述卡号进行受控点击检查，两组卡图都能加载，收起后回到原行。

## 奈瑟匹拉在地下竞技场生成的一费纳迦

DoseofCoffee 发布的地下竞技场原局于 2026 年 4 月 15 日录制。2:46:48，恶魔猎手场上还是剩 1 耐久的地标。2:46:52 用掉最后一点耐久并打出邪能灌魔；随后场上可见 6/6 的奈瑟匹拉，脱困古灵（`CATA_527t2`）。2:47:00 手牌最右出现绿色 1 费的潮池学徒（`VAC_304`）。下一次邪能灌魔结算后，2:47:04 学徒右侧又多了一张绿色 1 费的干鳞警官（`WW_383`），2:47:08 打出时可以读到完整卡面。2:47:12 才出现三张法术的发现界面。[地标用尽与邪能灌魔](https://www.youtube.com/watch?v=f965IL7WO-s&t=10012s) · [两张一费手牌](https://www.youtube.com/watch?v=f965IL7WO-s&t=10024s) · [打出的干鳞警官](https://www.youtube.com/watch?v=f965IL7WO-s&t=10028s)

两张实际入手的随从都是原始 2 费的非巨型纳迦。Firestone 19.3.2 的 `nespirah-unshackled.ts`（524782 起）对生成池筛随从、纳迦、无巨型，对手暗牌推断还给出生成后 1 费。HearthMate 的 `genPool.json` 使用同一类型、种族和机制条件，`highlights.json` 关联可施放的邪能法术，来源费用规则将入手费用设为 1。随包卡库 256589 的恶魔猎手标准候选为 8 张，均非这两张；狂野池 84 张，含这两张；普通及地下竞技场固定基线各 13 张，也都含这两张。这局提供生成随从的实战牌名和费用。4 月当期竞技场的完整轮换和本机记牌器实战截屏尚缺。

## 不败冠军填满对手场上的五个空位

Kibler 的标准对局中，6:00 不败冠军还在死亡骑士手牌最右端。6:02 打出时，法师场上已有一个 4/2 和一个 2/2。6:07 这两个随从都还在，右侧五格依次出现了以下随从。可由原画、身材、圣盾和亡语图标辨认牌名，表中卡号取自当前标准候选。[出牌前](https://www.youtube.com/watch?v=v5u3OfKvnYY&t=360s) · [结算后的场面](https://www.youtube.com/watch?v=v5u3OfKvnYY&t=367s)

| 从左数新增位置 | 实际随从 | 入场身材 | 当前候选卡号 |
| --- | --- | --- | --- |
| 1 | 正义保护者 | 1/1，圣盾、嘲讽 | `CORE_ICC_038` |
| 2 | 腐心树妖 | 1/1，亡语 | `EDR_485` |
| 3 | 黑暗的龙骑士 | 1/1 | `EDR_456` |
| 4 | 异教水晶工匠 | 1/2 | `CORE_RLK_814` |
| 5 | 传奇商贩 | 1/2 | `TLC_514` |

Firestone 19.3.2 的 `undefeated-champion.ts`（531443 附近）在候选和暗牌推断中均筛选恰好 1 费的随从。HearthMate 随包卡库 256589 的标准池有 72 张、狂野池有 323 张，五个具名结果均在标准池中。本机另一局 8189dd83 里，瞬时多重宇宙直接召唤不败冠军，没有触发这次战吼。

此前记牌器能显示对手给我方装备的武器，却漏记同类出牌给我方召唤的随从。现在点击对手的已用牌，可按本次和此前出牌查看这些随从的卡图及入场身材。归属要求同一次出牌的效果、创建者实体和接收方相符。按原局五个结果构造的日志检查了原有随从、再次打出和其他创建者。发布版悬浮窗在受控输入下分别显示本次五张，以及本次一张和此前五张。原录像未提供双方的原始日志，本机游戏内同屏验收仍待完成。

同一条修复还用 Firestone 的地下竞技场原始日志核对。玩家 2 用实体 95「咒术师的召唤」消灭玩家 1 的圣光抚愈者，随后为玩家 1 创建实体 128「约德尔狂吼歌手」3/4 和 129「原始剑齿豹」5/3。原日志来自施法方。另一次受控回放在开局将本地视角设为接收方，施法和创建记录逐行沿用原件。生产核心在对手出牌详情返回这两张牌及对应身材；原视角的「对手召唤到我方场上」为空。这一局另外验证通用记录，不增加逐卡表的来源数。[Firestone 原始日志](https://github.com/Zero-to-Heroes/firestone/blob/7d8e8266cdf2f0243e1ab74800abccd28a5dbf72/test-tools/scrappy.log#L8638-L8697)

## 淹没的陨石在双方回合触发的亡语

淹没的陨石（`TID_707`）的亡语给持有者两张法师奥术法术。MarkMcKz 发布的狂野排位录像里能看到两次完整结算。

| 对手 | 陨石离场时 | 加到法师手中的牌 | 实际弃置时点 |
| --- | --- | --- | --- |
| 海盗战士 | 对手回合，5:40–5:42，战士的随从与陨石交换，法师手牌从 7 张变成 9 张 | 变形术：野猪、法力虹吸 | 法师开始自己的回合时两张仍在手中。6:09 两张同时弃掉。[亡语入手](https://www.youtube.com/watch?v=_lc_UFod_iY&t=338s) · [弃牌卡面](https://www.youtube.com/watch?v=_lc_UFod_iY&t=369s) |
| 弃牌术士 | 法师自己的回合，11:24，陨石交换后手牌右侧新增一张 7 费和一张 3 费法术 | 强能奥术飞弹、奥术智慧 | 11:37 法师结束同一个回合时两张一起弃掉。[亡语入手](https://www.youtube.com/watch?v=_lc_UFod_iY&t=683s) · [弃牌卡面](https://www.youtube.com/watch?v=_lc_UFod_iY&t=696s) |

Firestone 19.3.2 的 `submerged-spacerock.ts`（解包 529304 起）在生成池与对手暗牌候选两处都筛法师、法术、奥术学派。HearthMate 发布库使用随包卡库 256589 查询狂野法师，返回 77 张，含 `AT_005`、`AV_212`、`CFM_623` 和同名合并后的 `CORE_CS2_023`。录像可以辨认奥术智慧的牌名，无法区分其印刷版本。[现行官方卡文](https://hearthstone.blizzard.com/en-us/cards/75555-submerged-spacerock/)

此前我方手牌只在日志明确给出临时标签时显示角标，相关协同也会漏亮。现在对已知牌面的手牌按新实体、同一控制者、同一创建者和对应结算识别。唤醒、影像操作师和狂野的卡牌包查自身出牌结算，陨石查亡语触发，血瓣群系等到这次地标启动得到冷却确认。游戏明确清除临时标签时立即撤销。针对性回归同时读取手牌角标和协同目标，覆盖普通同名抽牌、错误的触发方式、创建者冲突、未确认的地标和同一实体离手再回手。两局公开视频提供实际牌名和弃置时点，当前客户端的两端同屏和这两局的原始实体日志仍待取得。

## 我方猜中对手的龙火护符

2023 年 3 月 7 日的竞技场回放来自猜牌的一方。对手打出可疑的炼金师（31），第一次发现的三个选项是 92–94。真正进对手手牌的是另一个实体 95；同一次战吼还创建了挂在 31 上的猜牌附魔 96。在我方回合，96 给出新的三个实体（97–99）。14:02:28 我方选中 98，龙火护符进入我方手牌，显示创建者为 31。直到 14:09:28，对手才打出 95，公开的也是龙火护符。[竞技场原局](https://hsreplay.net/replay/eyyMr3JwqNjiDyi2AJak7j)

此前只处理对手猜中我方的方向。我方猜中时，现按同一次战吼新建的原手牌、猜牌附魔和我方实际入手的实体关联。发布库在猜牌前仍将 95 显示为未知；猜中结算结束当行，对手手牌 95 和炼金师出牌行同时显示龙火护符。把选中实体改错、附魔挂错、同批多给一张匿名手牌，或把复制的创建者改错，四个对照都未提前显示牌名。将既有六次正向猜牌的原始日志送入同一发布库，仍只在两次猜中时得到爆炸符文和脱罪力证。[原局](https://hsreplay.net/replay/eyyMr3JwqNjiDyi2AJak7j) · [正向竞猜记录](#可疑的炼金师对手猜中和猜错时的手牌)

可疑的侍应另有 2022 年 8 月玩家记录：选择了飞行管理员杜加尔，对手猜错。玩家说明没有录像，这次早于核心版，不能作为 `CORE_REV_002` 的具名对局。可疑的海盗仍缺能看清武器名的实选记录。可疑的摊贩已有独立的狂野录像，见上文。[玩家记录](https://www.reddit.com/r/hearthstone/comments/wfncjx)

## 小朋友召唤烬鳞雏龙和核心盛气凌人的三次结算

11 月 14 日标准天梯，武器 55 原先装填战吼弹药，13:18:51 触发后改选召唤弹药（`JAIL_458t3`）。13:21:06 的英雄攻击后，该武器生成 3 费烬鳞雏龙（170），单独的嘲讽标签随即从该实体公开。接下来的三个弹药选项为 t1、t2、t4，玩家选 t4。用发布库在原局此时查询武器，召唤分组含烬鳞雏龙，换弹分组列三张可改选的弹药；场面数据中 170 带嘲讽。Firestone 19.3.2 第 530633 行按 3 费随从筛选并标注为场上召唤。HearthMate 在本次标准输入下给出 150 张召唤候选。[武器使用者原局](https://hsreplay.net/replay/5ZNEMpNGva3tXbapoG3WNN)

11 月 21 日标准天梯，阿扎达斯之锤（132）三次触发核心盛气凌人（`CORE_WON_350`）。法术实体分别为 141、156、172，实际进手的嘲讽随从分别是恐怖海盗（144）、时间机器（157）、固执的守护者（175）。三份 `CFM_940e` 附魔各自指向对应随从和法术来源。上传者使用武器；回放中三次都是锤子触发法术后的自动选择。发布库恢复了三个实际手牌实体。两种盛气凌人共用 Firestone 第 521837 行的筛选。时光之穴版由对手手动发现的记录见下文。[标准原局](https://hsreplay.net/replay/TKkMe6TyNN8BX4gCe5SZ9P) · [时光之穴版](#竞技场的盛气凌人符文供能魔像沼泽之子嗜法者和幽影恶鬼)

## 竞技场中的秘法宝典、机械侏儒向导和象牙城堡

| 来源 | 在上传者视角实际看到的结果 |
| --- | --- |
| 秘法宝典 `WON_037` | 对手 15:54:48 打出实体 273，三个新手牌实体 305、306、307 均未公开牌名。307 和 305 先后打出，都是星辰能量；306 最后公开为幻觉药水。三张都以 273 为创建者。发布库在三个公开时点依次返回一、二、三张。用真实返回值点击发布版对手出牌行，可见两张星辰能量和一张幻觉药水。[原局](https://hsreplay.net/replay/R98ygbjoR6ZhxQbJgWYhQY) |
| 机械侏儒向导 `TTN_076` | 21:43:43 直接打出实体 21，保留未锻造卡号。三个选项是可靠陪伴、翡翠厚赠和耐普图隆的指令，选中 341 号耐普图隆的指令。它以 5 费进入手牌。另一局实体 69 先锻造为 `TTN_076t` 才发现，选中 1 费焦油飞溅，改为 0 费入手，减费附魔指向 203 号焦油飞溅。两份回放都来自使用者。[未锻造原局](https://hsreplay.net/replay/nof2hVBwqLUQykLpAmVa4k) · [锻造原局](https://hsreplay.net/replay/m6Uvj8Fj2oszj8BCpr77ti) |
| 象牙城堡 `WON_116` | 23:27:55 打出实体 12，提供森金持盾卫士、奔雷骏马和艾泽里特苦囚。使用者选中 4 费的苦囚（187）。23:28:01 城堡的护甲效果命中己方英雄 64，护甲从 3 变为 7。发布库从这一段公开护甲变化算出所选牌为 4 费，并绑定到 187。[原局](https://hsreplay.net/replay/QdHjcV8fwXJMkRqRp9X2Av) |
| 逐月幼龙 `EDR_462` | 同一只幼龙（50）五次回合结束触发，依次生成涡流风暴幼龙、礼盒雏龙、变异生命体、云端翔龙和翡翠龙探险者。五张都在创建时进入使用者手牌，创建者都是 50。发布库重放得到相同的五个手牌实体（86、92、98、110、121）。[原局](https://hsreplay.net/replay/XsvKFBHu2PedJ6ukun3W7E) |
| 核心狐人恶棍 `CORE_ULD_209` | 对手以实体 4 发起四选一。选中的实体 110 先匿名入手，后来公开为冰霜打击，创建者为 4。其他三张始终匿名，无法判定当时点了明示牌还是神秘选项。对手出牌行在冰霜打击公开后列出它。[原局](https://hsreplay.net/replay/7ipQGG39QbtghMLBFVm8MN) |
| 核心虚灵巫师 `CORE_LOE_003` | 对手的实体 5 发起三选一，选中实体 169。169 公开为奥术智慧，创建者为 5。其余两项没有公开牌名。这局展示的是法师职业法术，单凭它无法判断跨职业候选。[原局](https://hsreplay.net/replay/czxpgPot42sn7hJixZay39) |

Firestone 19.3.2 对秘法宝典、向导、城堡、逐月幼龙、狐人恶棍、虚灵巫师的主包入口依次在第 516548、523759、522430、527458、532031、519485 行。六个卡号都取得了各自的具名结算。虚灵巫师的 Firestone 回调只检查法术类型，HearthMate 按施法方职业限制候选，四个赛制的差异继续保留在逐卡表中。

另查丢弃辎重 `GDB_227`。第 522709 行的 Firestone 回调按当前职业列出法术。HearthMate 现为手牌和牌库中已识别的实体显示第二次发现的条件。已观测护甲为 0 或 1 时显示只能发现一次，达到 2 时显示第二次消耗 2 点护甲。护甲未知、实体已离手或查询历史出牌时不据当前护甲推断过去的选择。已用发布库检查未知、0、1、2 护甲及离手。后来取得的[标准原局](#丢弃辎重的两次发现)能同时核对两次发现及护甲从 11 降到 9。[官方卡文](https://hearthstone.blizzard.com/en-us/cards/110899-jettison/)

## 竞技场的盛气凌人、符文供能魔像、沼泽之子、嗜法者和幽影恶鬼

| 实际打出的卡 | 原局中可核对的事件 |
| --- | --- |
| 盛气凌人 `WON_350` | 14:49:55，对手从奇利亚斯、始生幼龙和艾泽里特苦囚中选了苦囚（实体 106）。公开时为 3/5，附魔 `CFM_940e` 的创建者是盛气凌人（56），目标是 106。苦囚之后召唤的同名复制（111）在创建记录中为 2/3，创建者是 106；这里的数值只指创建的那一刻。对手出牌行只把 106 计作盛气凌人的产物。[回放](https://hsreplay.net/replay/jy4mrzaHhYrCLW2aWhp4Nu) |
| 符文供能魔像 `TTN_714` | 11:22:01，实体 20 的发现依次列出蜡烛弓、血石牌铁铲和斩炎。选中记录指向 84，后来打出的 84 是斩炎，创建者为 20。对手出牌行在斩炎公开后才列出它。[回放](https://hsreplay.net/replay/V4TmNXa2XdwrpxvkupLFuL) |
| 沼泽之子 `CORE_BT_115` | 对手在全局第 4 回合使用幸运币，第 6 回合打出核心版沼泽之子（45），触发「你在上回合施放过法术」。三个选项是星云、莎拉达希尔、冰霜摆件，选中实体 87（星云）。其创建者为 45，发布库重放时历史只返回星云。[回放](https://hsreplay.net/replay/AkDCY858tyDfwq3F8QUerz) |
| 嗜法者 `WON_344` | 对手三次出牌的实体为 40、39、50。我方依次得到扫清道路、墓地夜战、作战动员。对手第一次拿到的幽灵视觉和第三次拿到的兽性癫狂随后打出，均有各自的减费附魔。第二次拿到的实体 101 至结束仍未公开。原观察视角重放中，最近一次和此前结果各归对应出牌，只有对手自己拿到的两张已知法术显示减 2 费。[回放](https://hsreplay.net/replay/WxqwoeDBJNwdDYz44UozwA) |
| 幽影恶鬼 `RLK_914` | 两场各有一条亡语生成。第一场 17:45:06，死亡的 27 号恶鬼生成洞察（105，`DMF_054`），洞察此后才在手中腐蚀为 `DMF_054t`。第二场 23:12:03，23 号恶鬼生成吸取灵魂（87）。两张均为暗影法术，入手时的创建者都指向死亡的恶鬼。观察者两场都在恶鬼这一方。[洞察](https://hsreplay.net/replay/6aWehGPSW7RdJnWo4HLvRj) · [吸取灵魂](https://hsreplay.net/replay/929PJAQVUdPosMQ9aPwjqe) |

Firestone 19.3.2 的发现池和未知手牌推断分别见主包第 521837、526858、523666、528792、531402 行。盛气凌人筛嘲讽随从，魔像筛任意职业武器，沼泽之子筛当前职业可发现的法术并另查上回合施法，嗜法者筛不限职业法术，幽影恶鬼筛暗影法术。发布库按原观察视角重放前四张的对局。发布版悬浮层接入盛气凌人的真实返回值，点击对手出牌行可看到苦囚简中卡图及「生成时 +1/+2 · 3/5」。核心版与时光之穴版共用同一 Firestone 回调，HearthMate 两版在四赛制各 11 个职业的牌名集合也全部相同；核心版已有[锤子三次施放的具名结果](#小朋友召唤烬鳞雏龙和核心盛气凌人的三次结算)。上述原局来自 2023–2025 年，用于核实选中哪张、何时公开、归到哪次出牌。当前赛制的候选差异见逐卡表。

## 奔踏在同一回合连续生成两只野兽

2017 年 4 月 10 日，标准猎人对法师，猎人 14:23:53 施放奔踏（49），将 74 号奔踏附魔挂到自己的玩家实体。14:23:56 打出迅猛龙宝宝（57），附魔生成倔强的蜗牛（75）入手。14:24:05 再打出这张蜗牛，附魔生成筑巢双头鹏（76）入手。两个新实体的创建者都是 74。14:24:10 附魔还有一次触发记录，里面没有生成实体；双头鹏随后在 14:24:38 打出。[猎人视角原局](https://hsreplay.net/replay/8eHyMgY6u8omu6HXcfKwVH)

Firestone 19.3.2 主包第 529018–529029 行将奔踏和玩家附魔接入同一筛选：不限职业的野兽随从。协同选择器检查施法方手牌、牌库里的野兽。HearthMate 同样为母卡、附魔提供候选池。现在还会根据附魔挂在哪名玩家身上、由哪次施法创建，把触发后入手的野兽关联回那一次奔踏。把施法者回放中的 75、76 在入手时遮名，仅在各自打出时公开，发布库依次返回零张、一张、两张，空触发没有增加结果。点击发布版对手出牌行，可见倔强的蜗牛和筑巢双头鹏两张简中卡图。对手视角的这部分来自对原局作明确遮名的重放；真实上传方是猎人。[原局](https://hsreplay.net/replay/8eHyMgY6u8omu6HXcfKwVH)

## 绿洲歹徒与混乱品味的四次发现

2024 年 7 月 5 日发布的标准纳迦瞎对局中，施法者的画面同时包含当时版本的 Firestone 记牌器。下面按手牌前后的位置和数字区分原有的牌与新生成的牌。

| 来源 | 画面中的三个选项 | 实际加入手牌的牌 |
| --- | --- | --- |
| 绿洲歹徒，对猎人 | 焦渴的亡命徒、蛇啮鼓手、融合独奏团 | 17:32 施放，17:42 选择焦渴的亡命徒。17:44 手牌最右边多了一张绿色 1 费的亡命徒，原有的同名亡命徒仍为 2 费。[原局](https://www.youtube.com/watch?v=2kjITAJ22q0&t=1052s) |
| 绿洲歹徒，对法师 | 盲眼神射手、干鳞警官、游荡贤者 | 31:10 展示选项，31:14 游荡贤者进入盲眼神射手右侧，仍为卡面费用 2。[原局](https://www.youtube.com/watch?v=2kjITAJ22q0&t=1868s) |
| 混乱品味，对猎人 | 混乱打击、迅疾连射、献祭光环 | 17:55 用掉剩下的 1 点法力。18:00 展示三张邪能法术，18:02 右侧手牌出现 4 费迅疾连射。[原局](https://www.youtube.com/watch?v=2kjITAJ22q0&t=1075s) |
| 混乱品味，对牧师 | 时间咒符、献祭光环、装填弹膛 | 22:40 法力为 0/5，22:42 最右侧新手牌为 3 费装填弹膛；两张时间咒符均已在手。[原局](https://www.youtube.com/watch?v=2kjITAJ22q0&t=1358s) |

Firestone 19.3.2 主包第 524935–524947 行按可被当前职业发现的纳迦随从筛选，第 529785–529797 行按可被当前职业发现的邪能法术筛选。候选面板和对手手牌推测均使用对应规则。第 93866–93867 行另行高亮本方手牌、牌库里的纳迦。

在 HearthMate 的发布版中，用匿名对手、三选一、选中实体入手、随后公开牌面的四段受控日志核对。原先匿名玩家的选择无法归属，另外即使记录了减 1 费，选中实体公开牌面后仍会退回卡库原价。已修复这两处。暗牌阶段，第一张显示「未知随从」与「−1」，其余三张仅显示已知类型。公开后，悬浮窗四行依次显示焦渴的亡命徒 1 费、游荡贤者 2 费、迅疾连射 4 费、装填弹膛 3 费。点击出牌记录所用的详情接口在公开前没有给出所选牌名，公开后返回对应牌。这是受控日志通过发布版解析、记牌和界面显示的结果；当前客户端的对手视角仍待[原始日志](../bug.md#绿洲歹徒的对手视角减费还缺原始对局日志)。

随包卡库 256589 的恶魔猎手候选按「纳迦随从、邪能法术」计数，标准为 8、8，狂野为 47、34，固定普通竞技场和地下竞技场各为 9、9。录像中四张实选牌在本版狂野池全部命中，当前标准池均已轮出；两个竞技场基线中都有焦渴的亡命徒、迅疾连射、装填弹膛。

另找到三份有实体编号的公开天梯回放。恶魔猎手视角的绿洲歹徒（17）给出巫婆纳迦、焦渴的亡命徒、纳迦巨人。玩家选中 113 号亡命徒后，减 1 费附魔 115（GBL_003e）以 17 为创建者、113 为目标，随后 113 的费用从 2 变为 1。这种结算也已接入费用识别。另一场从牧师视角记录，对面的死亡骑士施放绿洲歹徒（255），选中 269；接着用幸运币，再打出这张 2 费干鳞警官。该局在选中时公开了另外两张纳迦，干鳞警官的名字直到打出才公开。混乱品味也有牧师对手视角的样本，施法者选中 116 号突破邪火，弃选迅疾连射与时间咒符。[亡命徒的附魔及费用](https://hsreplay.net/replay/h4hVoeZPpvJ988VZAWG3uS) · [干鳞警官的公开时机](https://hsreplay.net/replay/RnShzTE7UkiEZBfXZ2FjqX) · [突破邪火的选择](https://hsreplay.net/replay/iWSYhqtfpR4QphYRuWvtFs)

### 绿洲歹徒和蛛魔元老的出牌前减费

189384 标准天梯原局的绿洲歹徒 `WW_404` 实体 17 在手中收到 `POWERED_UP=1`，出牌后清零。该次发现选中的焦渴的亡命徒 `WW_407` 实体 113 从 2 费降到 1 费。195635 普通竞技场的蛛魔元老 `RLK_834` 实体 233 在手中收到数字 `386=1`，入场后清零。该次选中 `RLK_025` 实体 237，2 费入手后明确更新为 0。两份原件保留各自构建和赛制。 [绿洲歹徒官方卡文](https://hearthstone.blizzard.com/en-us/cards/100361-oasis-outlaws/) · [历史原件与现版双语卡面](../target/codex-firestone-continuation/actual-evidence/dec3-powered-discover-preview/source-receipt.json)

以 `258741` 的中英文生产卡库复跑标准、狂野、普通和地下竞技场共 16 组。详情收到同一手牌实体的就绪标签后，绿洲歹徒标记减 1 费，蛛魔元老标记减 2 费。候选卡号与印刷费用逐项一致。标签清零、离手再入手和同名无标签副本无减费提示。本方手牌先收到标签再亮牌时，在身份明确后显示该副本的已知状态。37.2 同次具名结算仍待原件。 [修前](../target/codex-firestone-continuation/actual-evidence/dec3-powered-discover-preview/before.json) · [修后](../target/codex-firestone-continuation/actual-evidence/dec3-powered-discover-preview/after.json)

## 邪魔修音连续选中两张融合独奏团

2024 年 1 月 11 日的标准天梯（build 190416），牧师记录了对面死亡骑士施放 251 号邪魔修音。第一次选择编号 20，选中 295；第二次选择编号 21，选中 298。两次弃选的都是深海融合怪和错误产物。295 与 298 分别进入手牌，后来公开时均为融合独奏团。附魔 297 指向 295，附魔 301 指向 298，创建者都是 251，均为本牌的压轴附魔 ETC_083e。第一张正常打出，第二张在脏鼠（283）的战吼中从手牌被拉上场。两张公开时都为 7/8，卡面基础值都是 6/6。Firestone 第 518230 行根据施法者职业生成可发现的恶魔随从池；HearthMate 对应候选在四种赛制的固定输入下按牌名一致。手牌额外身材还要有该手牌实体的附魔证据。[牧师视角原局](https://hsreplay.net/replay/Eqnvr8brSHSrkYtvBLUFFJ)

将这场公开回放的实体、选项和标签按原顺序转换为日志，并按上传方还原牧师视角后，在发布库中重放。原先第一次打出时详情里有一张，脏鼠拉出第二张后仍只有一张。已修复生成手牌经其他效果入场时漏记的问题。修复后，两张尚在暗手时详情为空，295 出牌后返回一张，298 被拉上场后返回两张。来源出牌数始终为一次。在发布版悬浮窗点击邪魔修音这一行，「当次生成的已揭示卡牌 · 2」分组显示两张可正常解码的简中融合独奏团卡面。卡图保留印刷身材 6/6。每张附魔公开后，对应卡图旁会显示「压轴 +1/+2 · 7/8」。把第二张附魔改为另一创建者或错接到第一张时，仅第一张有标记；保留原局身材但移除两次压轴附魔时，两张都没有标记。

## 三纪暴龙原卡生成的长颈龙蛋

标准猎人对法师，23:29 可见猎人的 6 费掠食飞翼龙，23:31 手中三纪暴龙显示 5 费、5/5，23:32 将它打出。登场时没有新牌加入手中。随后掠食飞翼龙在手中显示 4 费，它在三纪暴龙出场前就已在手里。24:49 法师打出火焰之地传送门，24:51 三纪暴龙受到 6 点伤害，24:53 亡语结算，猎人手牌右端新增 0 费长颈龙蛋（DINO_130，印刷费用 2）。这段录像证明原卡亡语的产物；原卡延系成功时的产物仍待具名结算。已有一局以三纪暴龙为组件的僵尸兽记录了两次生成的实体与减费。[猎人出牌 23:29](https://www.youtube.com/watch?v=XyLocY116oo&t=1409s) · [亡语 24:49](https://www.youtube.com/watch?v=XyLocY116oo&t=1489s) · [组件的原始日志记录](#一件不留的双召唤和三纪暴龙的组件效果)

Firestone 19.3.2 主包第 531081–531093 行在候选面板和对手生成推测中按亡语随从筛选。对照 HearthMate 发布版随包卡库 256589，以猎人身份查询，标准 137 张，狂野 568 张，普通及地下竞技场固定池各 105 张。四个候选池均排除了三纪暴龙自身和掠食飞翼龙。长颈龙蛋在当前标准、狂野池内，两种竞技场固定池均未收录。

以对手视角重建这次死亡触发，原手牌和生成牌分别保留独立实体。发布版在新牌尚未亮明时显示减 2 费，悬停该实体能看到 137 个标准候选，三纪暴龙的出牌行仍无确定产物。亮明牌名后，手牌显示 0 费，暴龙的后续触发结果只列长颈龙蛋，登场结果仍为空。以同一份后端结果驱动发布版记牌器，点击对手的三纪暴龙，面板显示「触发效果生成的已揭示卡牌 · 1」，加载长颈龙蛋的简中卡面，下方标注「生成时减 2 费」。录像来自猎人视角，对手视角的实体关联和点击显示使用重建日志验收。

## 格尔宾的胜利生成的沙怒光环

Hearthstone ideas 的标准天梯录像中，圣骑士在 0:44 手牌里已有一张 3 费沙怒光环，位于幸运币左侧。0:45 抽到格尔宾的胜利，0:46.8 从手中打出，法力从 1/1 变成 0/1。0:49 第二张沙怒光环出现在幸运币右侧，原来那张仍在左侧。这个顺序能确定新生成的是哪一张。格尔宾的胜利还会让生成的光环多持续一回合。这段开局画面验证到入手，实际生效回合数仍待核实。[标准原局 0:44](https://www.youtube.com/watch?v=dTTr85xNzPc&t=44s) · [格尔宾的胜利](https://hearthstone.blizzard.com/en-us/cards/123403-gelbins-triumph/) · [沙怒光环](https://hearthstone.blizzard.com/en-us/cards/123691-sandfury-aura/)

Firestone 19.3.2 主包第 520665–520675 行允许公开生成来源，候选面板和对手暗牌推测均按圣骑士光环标签筛选。HearthMate 发布版使用随包卡库 256589 查询圣骑士，标准 6 张，狂野 12 张，普通及地下竞技场固定池各 7 张。标准候选为加速光环、抗性光环、沙怒光环、誓缚光环、援军光环和时序光环。这次实际生成的沙怒光环也在当前狂野池中，两种竞技场固定池均未收录。

按录像重建对手视角，同时放入一张已知沙怒光环和一张带有格尔宾的胜利创建者标签的未知牌。发布版悬停该未知实体时返回 6 张候选，点击格尔宾的胜利时尚无已确认结果。待这张实体公开为沙怒光环，出牌行才显示 1 张沙怒光环。此项验证使用重建日志；录像只提供施法者视角。

## 甲龙的亡语召唤与两次攻击

2025 年 12 月 10 日发布的地下竞技场猎人录像中，13:37，场上 7/5 嘲讽甲龙与敌方随从交战后死亡。13:40，亡语先召唤 4/3 的怒袭甲龙（DINO_400），它立即攻击对方英雄，英雄从 10 血降至 6 血。13:42，第二只野兽是 3/4 的米尔雷斯，晶化镜甲龙（DINO_407）。它立即攻击敌方 4/5 的阿肯尼特防护水晶，对水晶造成 3 点伤害，自己受到 4 点伤害而死亡。两只野兽均按画面中的原画和身材核对。甲龙的卡文写明两只野兽分别攻击随机敌人。[竞技场原局 13:35](https://www.youtube.com/watch?v=jUdf47wiHYs&t=815s) · [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/118620-ankylodon/)

Firestone 19.3.2 主包第 514976–514983 行按随从、野兽和基础费用 3 筛选；候选面板与生成推测共用这个条件。HearthMate 发布版使用随包卡库 256589 查询猎人，标准 27 张，狂野 108 张，普通及地下竞技场的固定池各 26 张。四池逐张核实均为基础费用 3 的野兽或全种族随从，均无巨型。上述两只野兽在当前标准与狂野池里；当前竞技场固定池与这段 2025 年录像所属的轮换不同，均未列出这两张。

按录像已公开的两只随从重建对手亡语事件，第二只离场后，从对手已使用列表点击甲龙，发布版面板的「后续效果召唤 · 2」仍能看到两张简中卡面。这里分别验证了录像里的结算、生产后端根据创建者记录召唤，以及前端的点击显示。前端使用了这次后端返回的记录，对手视角的游戏同屏仍待验收。

## 小偷小摸的两张异职业法术

2024 年 9 月 20 日发表的标准潜行者录像中，8:41 小偷小摸为 2 费，8:42 玩家打出它，8:44 两张 1 费法术加入手牌右端。随后玩家分别放大仙人掌构造术（德鲁伊，WW_818）和阿尔萨斯的礼物（死亡骑士，GIFT_04）。在另一局的 33:22，玩家从满手牌打出小偷小摸，33:24 可以确认仙人掌构造术占据空出的手牌位置。这段画面没有确认第二张生成法术的牌名。稍后因手牌已满而出现的龟壳游戏是另一张牌，未计入本次结果。[第一局 8:40](https://www.youtube.com/watch?v=2yPozt9xkBY&t=520s) · [第二局 33:22](https://www.youtube.com/watch?v=2yPozt9xkBY&t=2002s)

随包卡库 256589 的小偷小摸本身为 1 费。用发布版按潜行者查询，标准、狂野、普通竞技场和地下竞技场固定候选依次为 63、320、57、57 张；逐张核对均为基础费用 1 的法术，均不带潜行者职业。狂野候选包含录像中的两张法术，两种竞技场候选各含仙人掌构造术，当前标准池均未收录。Firestone 19.3.2 对应规则在第 525437 行，逐卡表记录了四种赛制各 11 个职业的候选对照。

## 菊花茶具发现与复制的法术

潜行者录像 20:15，菊花茶具仍在手中，位于劫掠队伍左侧。20:20 茶具已经离手，发现面板从左到右显示星辰能量（JAM_002）、炮灰出动（TOY_603）和小型法术欧珀石（TOY_645）。20:26 手中右侧先出现第一张欧珀石，20:27 可以看到两张相邻的 2 费欧珀石。暴雪卡文说明发现一张另一职业的法术并获得它的复制。[玩家录像 20:15](https://www.youtube.com/watch?v=Vv7i1fC9mVc&t=1215s) · [暴雪卡文](https://hearthstone.blizzard.com/en-us/cards/103433-thistle-tea-set/)

Firestone 19.3.2 的候选函数在主包第 530335 行。HearthMate 发布版使用卡库 256589 查询潜行者，狂野 1639 张候选包含录像里的三张。标准 389 张，普通及地下竞技场在固定卡池下各 351 张，均无这三张。此前双方所有职业、四种赛制的候选按牌名比对均一致。

对手只公开其中一张时，Firestone 第 75836–75840、75996–76024 行会检查手牌、牌库中其余卡的创建者实体，匹配后更新牌名。录像展示了施法者的手牌，看不到对手日志中的创建者、复制来源或出牌序号。150 份本机归档没有茶具的卡号，这次没有把对手手里另一张欧珀石的自动识别计为通过。

本机回放里有两个容易误认复制牌的例子。在归档 3177e711 第 2941、2967、2997 行，三个发现选项都标有同一个创建者 43。第 3128 行选中无面复制者（实体 100），第 3147 行只有它进入手牌。另一张无面复制者是实体 101。鲜血克隆在同一局的第 12643–12679 行也生成了两张错位拼配者，一张进手牌（146），一张上场（147）。在另一局 385d65d3 第 10836–10895 行，同一创建者 147 同时出现在随从 150 和附在它身上的附魔 151 上。随从自己的复制来源标签指向实体 17。要给茶具的另一张暗牌补名，须确认两张实际进入手牌的实体属于同一次结算，并检查亮牌前后是否发生过变形。

HearthMate 现按茶具单次 POWER 结算配对。两张都进入同一对手手牌、且各自公开的创建者或显示创建者指向这件茶具时，一张亮出牌名会给另一张标出同名法术。每次结算单独计数，只有一张入手时保留未知。创建者发生冲突会撤销推断；一张牌变形后再公开新牌名，另一张沿用变形前已有的证据。通过日志解析器输入同一实体多次施放、公开不同法术、创建者冲突与变形事件，已核对记牌器发给界面的对手手牌数据。仍待对手视角自然日志核实实际客户端何时公开创建者和牌名。

## 抽牌前公开的牌库顶

Firestone 19.3.2 的置顶表在主包 76719、76976 行登记了六个来源卡号。两版商品卖家在对手牌库顶生成随机法术。恶魔交易把原始费用至少为 5 的随机恶魔放在自己牌库顶。线圈携载机和时道漫步者各发现一张法术放在自己牌库顶，分别减 2 费和 5 费。甜美梦境给选中的随从 +4/+5，再把该随从放回牌库顶。牌名或费用尚未公开时，界面只展示能确定的牌种、效果来源和位置。[固定版本英文卡文](https://api.hearthstonejson.com/v1/256589/enUS/cards.json) · [甜美梦境卡面](https://hearthstone.blizzard.com/en-us/cards/113884-sweet-dreams/)

| 原局和截面 | 可以确定的信息 |
| --- | --- |
| `e80d57bb` 第 10965–10979 行 | 商品卖家 133 触发，158 在对手牌库创建，第 10972 行公布创建者。此时牌库顶可显示「未知法术」，费用显示问号。第 11046 行该实体进手，牌库行消失，直至第 13847 行才公开为毒蛛噬咬。 |
| `a4376001` 第 8784–8824 行 | 未知实体 106 入手后回到牌库。甜美梦境 109 和黑暗之赐代理 104 都明确指向 106。这时对手的牌库顶可显示「未知随从」，不公开随从名字。 |
| `078550bf` 第 29416–29517 行 | 另一局中的实体 287 是已公开的克罗雷船长。甜美梦境指向同一实体，记牌器在原有牌面上显示牌库顶和来源；30719 行该牌离开牌库。 |
| `298b9aaf` 线圈携载机 | 12917–12918 行是 GameState 的空战吼块，动画频道 13044–13045 行同样为空。日志没有给出入库实体或被选法术。此局不能确认实际置顶了哪张。 |

普通生成效果要求生成或发现的那张牌确实进入正确一方的牌库，同一次效果的公开创建者须能对上实体编号。甜美梦境改用被选中的随从编号。这些行与真实牌名的账目分开，未知牌不会参加要求已知身份的候选计算。同一份卖家日志插入洗牌事件后顶牌提示撤销，插入翻转后改为牌库底，更换创建者后不会得到提示。在 1440×900 和 1366×768 的发布版悬浮层中，上述原局分别显示「? 未知法术 商品卖家 牌库顶」「? 未知随从 甜美梦境 牌库顶」和「5 克罗雷船长 甜美梦境 牌库顶」。翻转后的卖家暗牌显示「牌库底」。这些截面由同一发布库生成，尚待游戏中与 Firestone 同屏核对。三个原局以外，线圈携载机、时道漫步者与恶魔交易已验证明确创建者的日志形式，仍缺它们成功置顶时的自然对局样本。

### 甜美梦境回库时的费用

暴雪的区移动规则明确，手牌放回牌库会失去原有附魔。32.2 为瓦洛，污邪古树单列了保留黑暗之赐的例外，普通减费仍按区移动处理。12 月 1 日的玩家记录描述了触须刺鞭减费、梦魇之王萨维斯选中克苏恩，以及甜美梦境回库后费用恢复的过程。帖子没有原始日志或明确构建号。另两局本机原始日志确认了不同的实际标签顺序。实体 106 先进入手牌再回牌库，未公开牌名。克罗雷船长实体 287 回库后，客户端先报 0 费，随后用完整实体报出 5 费。 [暴雪区移动规则](https://hearthstone.blizzard.com/en-us/news/21965466) · [32.2 的瓦洛例外](https://hearthstone.blizzard.com/en-gb/news/24198086/32-2-patch-notes) · [玩家记录](https://us.forums.blizzard.com/en/hearthstone/t/cthun-and-xavius-interaction/168835)

用 258741 卡库复现克苏恩以 8 费从手牌回库。旧解析器会把手牌的 8 费重新发成牌库费用，下一次抽到时仍显示 8 费。修复后，回库丢弃上一个区缓存的费用，同一实体定义内或回库后收到的新费用继续生效。标准、狂野、普通和地下竞技场的中英文双方视角共 32 组通过，覆盖未收到新费用时用现版 10 费，以及收到新的 7 费时采用该值。两种情形均保留甜美梦境的确切置顶实体，抽回后清除置顶标记。37.2 的克苏恩、萨维斯和甜美梦境同次原局仍待取得。 [失败复现](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/backward-cost-before.log) · [四模式回执](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/sweet-dreams-production.json)

#### 触须刺鞭减费与虫蛀缠蟒原局

论坛原始时间戳显示，两条玩家报告分别发表于北京时间 12 月 1 日 17:36 和 21:28，暴雪的 37.2 上线公告发表于 12 月 2 日 01:55。第一条描述触须刺鞭减费后，萨维斯发现 8 费克苏恩 `BE_013`，甜美梦境置顶后抽出为 10 费。第三楼描述用伊莉达·寻罪 `JAIL_719` 后，经虫蛀缠蟒 `BE_566` 把 8 费克苏恩洗回，抽出为 9 费。两条均缺对局构建、赛制、画面和日志，保留为取证线索。伊莉达的牌面会留一张牌，报告中的空库状态也需从同局确认。 [萨维斯报告](https://us.forums.blizzard.com/en/hearthstone/t/cthun-and-xavius-interaction/168835/1) · [虫蛀缠蟒报告](https://us.forums.blizzard.com/en/hearthstone/t/cthun-and-xavius-interaction/168835/3) · [暴雪上线公告](https://us.forums.blizzard.com/en/hearthstone/t/patch-372-is-now-live-battlegrounds-season-15-new-event-and-more/168844/1)

两局 `255790` 标准原始 XML 的虫蛀缠蟒战吼均记录了 `HAND → DECK` 和洗牌。同一实体重新抽出时，恐怖收割 `EDR_840` 实体 78 为 2→1 费，飞龙之眠 `EDR_820` 实体 62 为 3→2 费，滑行者巨怪 `BE_204` 实体 9 为 6→5 费。另一局 `255790` 标准原始日志中，萨维斯实体 59 实选克苏恩选项 113，该选项通过 `COPIED_FROM_ENTITY_ID=41` 对应原牌库实体 41。赐福为短小利爪 `EDR_100t2`，公开的选项和实际入手均为 10 费。 [恐怖收割与飞龙之眠原始 XML](../target/firestone-public-game-logs/public-choices/fk4YcueRDxZHWLZzSuQxrt.xml) · [滑行者巨怪原始 XML](../target/firestone-public-game-logs/public-choices/G5WynojLPuu555QWMMoHPC.xml) · [实体、费用和原始行号](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-deck-cost-372/observations.json)

`255790` 至 `258741` 的双语卡库中，虫蛀缠蟒、触须刺鞭、萨维斯和甜美梦境的参考字段一致。克苏恩的费用一直为 10，触发四项技能后的效果从三倍改为四倍。现有 32 组甜美梦境受控回放继续作为费用标签对照。37.2 仍需同一个已减费的克苏恩实体在甜美梦境置顶或虫蛀缠蟒洗回前后的实际标签，以及再次抽出时的费用。 [双语版本字段](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-deck-cost-372/observations.json) · [现有受控回放](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/sweet-dreams-production.json)

## 商品卖家与罪孽交响曲

2023 年 5 月的狂野对局中，恶魔猎手打出的「消失」和「罪孽交响曲」都显示“由商品卖家创建”。视频附的牧师牌组码含原版商品卖家（DBF 92258）。画面足以确认来源卡名，无法区分场上两只同名卖家各给了哪张。Firestone 19.3.2 的 `main.js:523844–523858` 对应不限职业的随机法术。核心版的两份本机日志另有实体编号，分别追到了毒蛛噬咬和刀扇。[消失出牌画面](https://www.youtube.com/watch?v=2Ggufed-PAg&t=165s) · [罪孽交响曲出牌画面](https://www.youtube.com/watch?v=2Ggufed-PAg&t=195s)

随包卡库 build 256589 下，以牧师为来源逐卡号对比原版和核心版商品卖家，两版的法术候选完全相同。狂野 1811 张，包括录像里的两张法术；标准 425 张，两种竞技场的固定输入各 386 张，这三个池均不含上述两张。

另一局狂野日志记录了对方结算交响曲的全过程。来源实体 68 给出三个备选，以实体 203 演奏欲望乐章。编号 204–209 的公开牌面依次为嫉妒、暴食、贪婪、傲慢、怠惰、愤怒，随后对手洗牌。日志没有给出这六张与洗牌后暗牌实体 210–215 的逐张映射。Firestone 在 `main.js:61067–61070` 通过暂置实体推断乐章，并在 52191 附近对交响曲的私有元数据作限制。[原始结算](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wheel2.log#L19982) · [对手洗牌](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wheel2.log#L20358)

在修复前的发布版回放此日志，演奏和洗入两组均为空。修复后，从对手已出牌展开交响曲，可以分别看到演奏的欲望乐章和洗入的六张中文牌面。删去洗牌事件后仅保留演奏结果，改错演奏实体的创建者后两组均为空。1366 和 1440 像素宽的浏览器窗口均已点开七张牌面。这次验证使用原始日志与构建出的界面，同局双记牌器实机对照仍待进行。

## 八爪碟机生成的鬼魅攻击

潜行者对猎人的第 4 回合，1:17 手里有一张鬼魅攻击。它打出后造成 1 点伤害，1:21 抽到八爪碟机。1:23 玩家花掉剩余两点法力打出碟机，1:25 至 1:26 一张新的鬼魅攻击进入手牌最右侧，位于暗影之门右边。碟机以连击生成的是第二张鬼魅攻击。[从第一张鬼魅攻击到第二张入手](https://www.youtube.com/watch?v=hIIw-YGXKek&t=77s)

Firestone 19.3.2 第 518423–518436 行的手牌推断和悬浮候选都检查连击词条，允许任意职业。HearthMate 256589 的标准、狂野和普通、地下竞技场固定池分别为 15、66、12、12 张，四组候选全有连击，且排除碟机自己。鬼魅攻击在狂野池里。用受控的对手出牌事件检查，碟机打出、生成牌仍盖住时，手牌有候选，出牌详情没有已揭示牌；待该手牌公开为鬼魅攻击后，出牌详情只列这一张。

## 尼斐塞特武器匠给的遥控器

标准对局中，潜行者先使用幸运币，随后打出尼斐塞特武器匠。17:02 手里最右边多了一把猎人武器「遥控器」。17:20 将它从手里拖出时，牌面显示 3 攻、3 耐久。随包卡库中的遥控器是 1 攻、3 耐久，符合武器匠连击给予的 +2 攻击力。稍后场上的武器又升至 5 攻，这次变化发生在装备之后。[武器入手](https://www.youtube.com/watch?v=rKHqbjupC-o&t=1016s) · [装备前后的攻击力](https://www.youtube.com/watch?v=rKHqbjupC-o&t=1040s)

Firestone 19.3.2 第 524683–524694 行的悬浮候选与暗手牌推断均筛选其他职业的武器，公开的是创建者。用潜行者作为生成方，HearthMate 卡库 256589 的标准与狂野候选分别为 36 和 172 张，固定普通、地下竞技场卡池各 30 张。狂野池含遥控器，四组均排除潜行者的刺客之刃。四组使用同一生成方，竞技场两组是固定卡池核对。

用受控对手日志把同一个暗手牌实体依次置于三个状态。入手时只知道它是武器；记录到该实体的「狠厉武器」附魔后可确认 +2 攻击力；公开遥控器的卡号后，武器匠出牌详情才出现该牌名。玩家录像拍到的是潜行者本人视角，不能用它证明对手在揭示前知道牌名。

发布前端以前在武器已有附魔时仍只显示通用候选标题。现在穿透锁定下按 Alt 悬浮这张手牌，可看到「候选武器（生成时攻击力 +2） · 172」。黑暗符文产生的武器若有「黑暗设计」附魔，标题写明攻击力和耐久度各 +1。用上述发布版事件输出驱动 Chromium，在鼠标停留原位时加入和移除附魔，两组标题均随之更新，候选总数分别保持 172 与 29。该界面核对使用模拟宿主。

## 黑暗符文的武器空池

三次竞技场轮换都记录到使用黑暗符文 `YOG_511` 后没有发现选项。2023 年 28.0 的玩家记录包括牧师和变成加拉克苏斯的术士，2024 年 30.2 有法师主职业的双职业竞技场，2026 年 34.6 有牧师。按当期公告和三个固定构建 `189017`、`205267`、`235290` 重算，相关职业与中立的可收藏武器均为零，三期死亡骑士分别有 6、6、4 张。可收藏名单与玩家报告共同支持空池结算，当前仍缺这一情况的 37.2 原始日志。 [28.0 轮换与玩家记录](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes) · [2023 年实战报告](https://us.forums.blizzard.com/en/hearthstone/t/runes-of-darkness-bug/115860) · [30.2 双职业轮换](https://hearthstone.blizzard.com/en-us/news/24122902/30-2-patch-notes) · [法师实战报告](https://us.forums.blizzard.com/en/hearthstone/t/arena-runes-of-darkness-no-discover-or-weapon-generated/133888) · [34.4 赛季卡池](https://hearthstone.blizzard.com/en-gb/news/24245106/34-4-patch-notes) · [2026 年牧师报告](https://us.forums.blizzard.com/en/hearthstone/t/runes-of-darkness-didn%E2%80%99t-discover/157531) · [三份卡表的武器及哈希](../target/coordination/overlay-removal/258741/arena-current/runes-of-darkness/historical-weapons.json)

Firestone 19.5.8 第 130990–131006 行将黑暗符文交给共用生成筛选，固定卡表对照仍从死亡骑士补足空池。HearthMate 修复前同样返回这些候选。修复后按玩家当前职业和中立武器取池，五个当版职业与赛制组合的结果为空。标准法师移除 7 张，普通、地下竞技场的法师和德鲁伊每组各移除 5 张。死亡骑士本职业仍可获得其武器，标准德鲁伊的诡计法杖及竞技场牧师的黑暗帝国之刃仍按实际赛制入池。 [Firestone 候选原表](../target/coordination/overlay-removal/258741/firestone-current.tsv) · [修复代码](../crates/hm-core/src/rules/gen_pool.rs)

用 258741 中英文快照复验四种赛制、11 个职业和我方手牌、对手已用牌两个生产入口，共 176 次。20 次对应上述空池修正，其余 156 次的候选卡号与修复前逐一一致。定向回归同时覆盖了合法中立武器与奥术锁匠的奥秘回退。 [双语生产回执](../target/coordination/overlay-removal/258741/arena-current/runes-of-darkness/production-details.log) · [回归](../crates/hm-core/src/tracker/pools_tests.rs)

用同一份 Firestone 固定输出复算 345 个来源、四种模式与 11 个职业，共 15,180 组。黑暗符文与该输出新增的五组差异全部对应上述空池。较早的竞技场比较基线还少了此后经实战证实的围攻城门，本轮矩阵已将它纳入。 [完整矩阵的本轮差集](../target/coordination/overlay-removal/258741/arena-current/runes-of-darkness/matrix-delta.json)

## 奇异的地图与异教地图的两次选择

**奇异的地图。** 猎人对战士的录像中，1:34 先展示了灵魂联结、奇异的地图和击伤猎物。那是另一次选择。2:10 猎人花掉最后一点法力，2:13 地图展示原始剑齿豹（5 攻）、穆拉克（5 攻）和栉龙（1 攻），2:15 手里多了栉龙。穆拉克早在展示选项前就在手里。2:18 回合交给战士，没有触发第二次选择。Firestone 19.3.2 第 525010–525023 行的悬浮候选与暗牌推断都检查随从、野兽、奇数攻击和可发现职业。HearthMate 256589 的猎人候选在标准为 41 张，狂野 173 张，两者均有录像中的三张。普通与地下竞技场固定卡池各 37 张，三张里只列穆拉克。[从展示到入手、结束回合](https://www.youtube.com/watch?v=5q3S44885VA&t=128s)

另一场猎人对法师的录像拍到了完整的复选。第 57 秒首选是原始剑齿豹、宠物鹦鹉、栉龙。玩家选中并打出宠物鹦鹉。鹦鹉战吼又施放了一次地图，第 67 秒手里多出甲虫钥匙链。第 70 秒原地图只让玩家从栉龙和原始剑齿豹里再选，第 73 秒选中剑齿豹。随后玩家使用幸运币打出钥匙链，它的战吼给了生化罐仓。第 91 秒再次出现两张野兽选项，远古剑龙与暴掠龙女王，最终入手的是女王。这一组不属于首张地图，也不能把生化罐仓算成地图给的野兽。[首次选牌、鹦鹉重放与两次复选](https://www.youtube.com/watch?v=51RbY6xGmaE&t=53s)

将同样三张牌代入已有地图的原始日志结构，经发布版解析和手牌详情查询，手中的宠物鹦鹉只有原始剑齿豹、栉龙两张复选，另一张同名鹦鹉没有这组候选。打出后提示收起。发布前端在模拟宿主下显示了这两张可解码的中文整卡。此项验证使用受控事件；玩家原局的选择顺序见上段录像。

另有玩家在 2026 年 4 月报告，地图给了赛博格族长，当回合打出却没有复选。暴雪在 35.4 补丁中明确记录了对此组合的修复。当前四组猎人候选均含赛博格族长。修复后打出族长并完成第二次选择的具名原局仍待补。[玩家原帖](https://us.forums.blizzard.com/en/hearthstone/t/dormant-minion-does-not-proc-the-odd-map/159199) · [暴雪 35.4 补丁](https://news.blizzard.com/en-us/article/24266874/35-4-patch-notes)

**异教地图。** 暴雪《安戈洛龟途》演示文件 `1100_0507_HS_33Broll_CultistMap_KD_01.mp4` 第 7 秒展示刺骨、刀扇和雾帆劫掠者。潜行者先抽到刺骨并在当回合施放，第 19 秒第二组仅有雾帆劫掠者与刀扇，第 22 秒抽到劫掠者，随后把它打出。地图两次都是从牌库取牌。Firestone 第 52241 行把地图本体和复选附魔都列为抽牌来源，第 70104–70111 行还明确指出对手抽牌时可能发生展示实体与暗手牌的复制链接。HearthMate 原先只将复选附魔列为抽牌来源。现在首次和复选都按取牌处理。用同一份受控日志重放，若只看到劫掠者带地图创建者入手、随后被打出，旧规则会把它列到莱登能复活的额外随从，新规则保留来源未知；奇异的地图实际生成的栉龙仍在莱登候选中。此对照使用受控实体事件，公开演示未给出原始日志。[暴雪演示，文件名含 CultistMap](https://blizzard.gamespress.com/Hearthstone-The-Lost-City-of-UnGoro---Press-Kit)

## 奥术锁匠遇到五个已占用的奥秘位

法师在第 12:42 有五个奥秘标记。12:51 打出锁匠，战吼结算后五个标记仍在，手牌少了锁匠，没有出现发现界面。12:56 玩家已能指向场上的锁匠。Firestone 19.3.2 第 515127–515145 行按牌型、职业和赛制提供候选，模块里的发现函数未检查当前空位。[玩家实机演示](https://www.youtube.com/watch?v=bHLt04Hw6Y4&t=762s)

用同一组受控事件咨询狂野法师手牌，修复前奥秘位已满仍显示 23 张。现在满位时为 0；对手占满时，我方手牌的锁匠仍能看到正常的 23 张。对手在满位时打出的第一张，后来腾出一位再点击其出牌行，仍为 0；第二张在四位已占时打出，后来补满再查看，保留当时的 23 张。这里核实的是五个位置已满的情况。标准和当前竞技场没有本职业奥秘时，潜行者与圣骑士的回退候选仍待原局。

## 独演者的出牌记录

| 卡牌 | 对手使用后能看到什么 | 核对依据 |
| --- | --- | --- |
| 口琴独演者（ETC_028） | 当次战吼出现发现选项或施放了奥秘时，显示当时职业可用的奥秘。等实体和创建者公开后，列出实际施放的牌。有同伴时打出且战吼未触发，此次出牌没有候选。 | Firestone 19.3.2 解包第 521296–521312 行。猎人狂野录像中实际施放冰霜陷阱。同一实体四次打出的受控回放另核对未触发、选项隐藏及捕熊陷阱稍后公开。带同伴而未触发的原局仍缺。[空场录像](https://www.youtube.com/watch?v=eKWfBBaf4EY&t=771s) |
| 吉他独演者（ETC_026） | 显示这次战吼从对手牌库抽进手牌的数量，牌名公开后逐张补入。只有抽牌顺序与已经公开的类型足以确定暗牌类型时，才在对手手牌上标出该类型。 | Firestone 19.3.2 第 521197–521216 行按位置标法术、随从、武器。竞技场原局只抽了两张，详见下文。 |
| 萨克斯独演者（ETC_358） | 只有战吼实际把复制放入手牌，这次出牌才显示一张萨克斯独演者。再次打出而没有获得复制时，先前的复制留在先前的出牌记录。 | 256589 卡文和受控回放。现有公开 XML 未找到该卡的原局。 |

2024 年 11 月 10 日的竞技场原局（build 210640）里，吉他独演者是实体 18。21:49:01，其战吼从牌库抽入实体 90 和 17，两张均未公开。按对手视角重放至发布版后，出牌详情在转换日志第 10221 行显示两张未知。第 10972 行补出恶魔交易（WORK_014），另一张仍未知。第 12303 行再补出精魂狱卒（SCH_700），两张的顺序与原局一致。期间没有武器从牌库进入手牌。该局卡号及日期属于旧版竞技场，本轮未取得现版客户端同屏画面。[竞技场原局](https://hsreplay.net/replay/C9hZSEyPhNMUF9pjjhHstk)

用上述三帧发布版数据驱动 1366×768 的悬浮窗，点击对手已用牌中的吉他独演者后，面板保持展开，标题一直显示「本次战吼抽到的牌 · 2」，随后依次出现恶魔交易、精魂狱卒。此次核对的是卡位、牌名与刷新；两处卡图服务均返回 HTTP 403，因此只确认了缺图时的显示。

同系列另外四张的卡文分别是键盘独演者召唤两个固定随从、鼓乐独演者强化自身并获得突袭、歌剧独演者造成群体伤害、牛铃独演者造成伤害。四张均无此类抽牌或发现选择。吉他和萨克斯的结果单独记录，345 项的具名取证数仍为 323。

## 换英雄后的奥秘候选、套圈圈和伪证

对手先以法师身份打出奥术锁匠，再换成猎人，打出第二张，最后换成圣骑士。修复前点击第二次出牌，显示当前圣骑士的 15 张。现在第一次的记录保留 23 张法师奥秘，第二张在猎人手里和打出后都是 23 张猎人奥秘。口琴独演者还须实际触发战吼；更新后的出牌详情见上节。两个 23 的卡号不同，狂野法师集合中有轮回（AT_002），猎人集合中有捕熊陷阱（AT_060）。用 256589 发布版核心和受控 Power.log 按完整候选卡号集合比对，以下 14 个卡号均保留各自出牌时的职业。

| 卡号 | 法师打出时 | 猎人打出时 |
| --- | ---: | ---: |
| GIL_116、BOT_402、DMF_105、DMF_105t、DMF_122、ETC_028、TOY_037、TTN_302、TTN_302t、UNG_011 | 23 | 23 |
| REV_945、CORE_REV_945（发现其他职业奥秘） | 51 | 51 |
| BAR_030（野兽、奥秘或武器） | 241 | 354 |
| SW_049（奥秘、武器或圣盾随从） | 62 | 84 |

套圈圈的腐蚀形态 DMF_105t 明确写着发现两个奥秘并施放。补上该形态的卡牌规则后，以潜行者查询，普通版和腐蚀版在标准、狂野、普通和地下竞技场的候选卡号逐一相同，分别为 6、13、7、7 张。此处核对的是可发现的牌种，两次发现仍是两个选择。

伪证（MAW_018、CORE_MAW_018）在下回合开始时发现并施放一个其他职业的奥秘。Firestone 解包 main.js 第 525411–525429 行的悬浮和推断两个入口都有职业、奥秘和法术三个条件。HearthMate 此前只排除了当前职业，潜行者在标准、狂野和两种竞技场看到 908、3905、783、783 张。修复后为 11、61、13、13 张，两个版本的集合相同，每张都用 256589 卡库核对了职业、牌型和奥秘机制。

2024 年 2 月的两场标准天梯原局共五次触发伪证。第一局来源实体 4、28 都选了爆炸符文（CORE_LOOT_101）。第二局来源 56、66、396 分别选了异议（MAW_006）、法术反制（CORE_EX1_287）、紧急机动（TSC_929）。每次被选中的实体都有对应的创建者，且由预留区进入奥秘区，未选的展示牌没有进入奥秘区。[2 月 9 日原局](https://hsreplay.net/replay/NKmvbgnL2i45aWeWmZPh7a) · [2 月 11 日原局](https://hsreplay.net/replay/4jd7fYPReqTHYe3XsPvsQj)

用发布版按对手视角重放这两份 XML。2 月 9 日第 1959 行，实体 4 从手牌盖下时卡名未知，只记录手动出牌序号 90；第 2588 行公开为伪证，才回填出牌列表。其产物 118 在第 2664 行盖下时详情仍为空，第 4080 行已经公开身份与创建者，详情才出现第一张爆炸符文。第二张在第 11934 行显示。2 月 11 日的前两张伪证直接从牌库进奥秘区，第三张从手牌打出；只有第三张计入手动出牌。三个产物分属三个触发实体，按公开顺序，详情先显示法术反制，再显示异议，最后显示紧急机动。以上行号指项目从 XML 转出的事件日志。两场均为历史回放。

2020 年有玩家记录，当时标准潜行者卡池没有本职业奥秘，锁匠会给法师奥秘，狂野仍能给潜行者奥秘。这条历史说明尚缺原始选择记录，当前轮换下的六组职业和赛制组合继续保留在差异清单。[当时的讨论](https://us.forums.blizzard.com/en/hearthstone/t/4-revealed-dod-adventure-cards/22371/52)

## 血帆征兵员、口琴独演者与符文供能魔像

**血帆征兵员。** 标准圣骑士打出征兵员，看到雾帆劫掠者、笨拙的搬运工和椰子火炮手，选中搬运工。狂野战士在另一局的第二回合打出征兵员，看到暴风城海盗、葛拉卡蟹杀手和盗版之王托尼，选中暴风城海盗。在这位战士的上一局，17:18 是深海融合怪以海盗为目标，随后发现了血帆征兵员。那一次的来源是融合怪。[标准圣骑士从打出到选中](https://www.youtube.com/watch?v=EKduGWRY_Ds&t=40s) · [狂野战士从打出到选中](https://www.youtube.com/watch?v=oZgvqXFnaxM&t=1518s) · [融合怪发现征兵员](https://www.youtube.com/watch?v=oZgvqXFnaxM&t=1037s)

Firestone 19.3.2 第 516149–516159 行同时检查随从、海盗和操控者职业。HearthMate 256589 狂野战士的 72 张候选包括两段录像里的六张。狂野圣骑士的 56 张里没有战士专属的暴风城海盗。当前标准圣骑士的 8 张里仍有雾帆劫掠者，另外两个历史选项已轮换。固定竞技场圣骑士的 20 张包括录像中三个圣骑士选项。另用发布版从对手视角给征兵员绑定一张未公开的手牌：选择结束时出牌行不点名，卡牌公开为暴风城海盗后才列出它。

**口琴独演者。** 狂野猎人在空场打出独演者，选择画面列出捕鼠陷阱、冰霜陷阱和捕熊陷阱。结算后玩家指向英雄头顶的奥秘，游戏显示冰霜陷阱。同一时段抽到手里的暗藏深意是另一张牌。Firestone 第 521296 行起的推断和悬浮入口都按当前职业筛选奥秘。[独演者打出、选择和场上奥秘](https://www.youtube.com/watch?v=eKWfBBaf4EY&t=771s)

发布版使用猎人核对了狂野 23、标准 5、固定竞技场 6 张候选。录像中的三张都在狂野池，后两个池里只保留捕鼠陷阱。用受控事件从对手视角结算时，盖放的奥秘仍隐藏，触发公开后出牌行才列出冰霜陷阱，同回合抽到的暗藏深意没有归到独演者。现在悬浮手牌中的独演者时，若操控者场上有其他随从，会提示「其他友方随从离场后可发现的奥秘」。用发布版前端保持悬浮同一张牌，将另一只随从从对方换控到我方再移出场面，提示随之出现和消失，23 张候选的数量保持一致，中文冰霜陷阱卡图可正常显示。此项使用真实候选回包和模拟宿主驱动，双端同局实机验收仍待进行。

**符文供能魔像。** 一位死亡骑士玩家在狂野友谊赛录像里展示并装备了圣骑士武器无穷之手，本人说明它来自符文供能魔像。另有标准盗贼玩家展示了黑麦切割者成就和两张魔像的牌表。前者的短片从武器已在手中开始，后者的原图只有成就，均缺少魔像发现武器的画面或原始事件。后来取得竞技场对手视角的完整发现和选中记录，见[魔像发现斩炎](#竞技场的盛气凌人符文供能魔像沼泽之子嗜法者和幽影恶鬼)。Firestone 第 526858–526868 行的候选与未知手牌推断均只筛武器。发布版死亡骑士和潜行者的狂野候选同为 201 张，均含无穷之手及黑麦切割者；当前标准的 42 张只含前者，固定竞技场的 34 张中两者都有。[死亡骑士实战短片](https://www.youtube.com/watch?v=YsB6vr5cOyc) · [作者对来源的说明](https://www.reddit.com/r/hearthstone/comments/1qd57xo/) · [盗贼玩家原帖](https://www.reddit.com/r/hearthstone/comments/1egodsv/) · [成就原图](https://i.redd.it/jq8gzd3c5vfd1.png)

## 训练课程实际发现的三张嘲讽随从

战士玩家的录像 9:22 亮出一费法术训练课程，施放后剩余法力从 1 降到 0。9:23–9:25 的三个选项从左到右是黑鳞蛮兵（7 费 5/6）、后台保镖（4 费 4/5）、吵吵机器人（2 费 1/2）。9:26 选择界面关闭，手牌最右边多了一张后台保镖。手里原先已有一张同名随从，画面中能区分两张。这一段只证明首次发现，当回合没有打出新拿到的牌。该局早些时候另有两次随从战吼触发的发现，未算在训练课程名下。[施放、选择及入手的连续录像](https://www.youtube.com/watch?v=zt-Amkf542Q&t=561s)

Firestone 19.3.2 主包第 530849–530865 行按随从、嘲讽和当前职业筛选。HearthMate 发布版 256589 的战士狂野候选共 207 张，含录像里的全部三张。当前标准候选共 43 张，其中只含吵吵机器人。按历史画面确认当时出现过的牌，当前卡池的轮换差异另计。

## 可疑的炼金师：对手猜中和猜错时的手牌

我方用可疑的炼金师发现爆炸符文。日志把这张符文记为实体 86，把下一回合发起猜牌的附魔记为 89，并在附魔上明确记录原先选中了 86。对手猜的是另一张当时没有牌名的实体 92。它随后进入对手手牌，显示创建者为同一只炼金师。发布版解析原始日志时在这次猜牌结算结束即把 92 显示为爆炸符文；两分钟后游戏揭开这张奥秘，卡号一致。其余四张暗手牌在结算时仍然未知。[发现和原选择](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L14918-L14949) · [对手猜中并得到复制](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L15606-L15622) · [奥秘揭示](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L21014)

另一局我方从群体变形、奥术溢爆、复仇之像中选择了奥术溢爆。对手猜的实体 108 没有进入手牌，下一张实际入手的是从牌库抽出的实体 44。回放中 44 保持未知，未产生赠牌记录。[我方三选一](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L39432-L39436) · [我方入手](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L39518-L39527) · [对手猜错后的正常抽牌](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L39813-L39837)

在同一归档里继续逐行回放另外四次猜牌。对手猜中脱罪力证时，实体 86 显示为脱罪力证，同手的幸运币仍为幸运币。另三次我方分别选中冰风暴（等级1）、暴风雪、火山术，对手选中的实体均未进手。六次结算合计产生两条赠牌记录，恰好对应两次猜中。[脱罪力证入手](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L61337-L61352) · [冰风暴猜牌](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L51886) · [暴风雪猜牌](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L76189) · [火山术猜牌](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L89600)

猜牌判断检查原选择、附魔、创建者、对手的选项和最终入手实体。仅当这些证据一起出现才显示复制的牌名。此处理也接受侍应、海盗和摊贩作为来源，条件相同。六次猜牌的来源都是炼金师，其他三张的原局样本仍待补。

## 研究员的在场奥秘、交际鱼人的同名产物和祭师的赠牌

**神圣遗物学会研究员。** 一张游戏内出牌记录截图直接连着研究员与艾泽里特矿脉。另有竞技场玩家记录了两次战吼的顺序。他先用狗头人矿工和矿工炎术师发掘，第一次打出研究员挂了法术反制和寒冰护体，用沙龙酒仙收回后再次打出，只挂上火焰结界。这局发生在 2023 年 11 月 17 日的服务器修复前。暴雪确认过当时会抽中已挂的奥秘。原记录不足以确定第二次落空的具体牌名。[出牌记录原图](https://i.redd.it/dn6pg799px0c1.png) · [竞技场玩家的逐步记录](https://us.forums.blizzard.com/en/hearthstone/t/reliquary-researcher-only-casted-one-mage-secret/115766) · [28.0.2 修复说明](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446)

Firestone 19.3.2 主包第 526283–526294 行按法师、法术和奥秘筛选。HearthMate 的对局详情额外扣除操控者已公开、仍在场的奥秘，按统一卡号识别普通版和核心版。对手只露出问号时，没有据此删去具体牌名。按日志中的奥秘区实体数判断是否还有格子。盖着的奥秘和共用该区的任务、持续法术也占格；五格已满时收起候选。历史记录保存研究员当次打出前已公开的奥秘。28.0.2 是服务端热修，同一客户端号跨过了修复日期，因此只在能确定已经修复的构建（190145 起）启用排除。Firestone 第 530168–530185 行让暗夜要塞跨赛制使用狂野圣骑士奥秘。暗夜要塞也有同类官方修复，场上悬浮按激活时可用的圣骑士奥秘筛选。[暗夜要塞的热修](https://us.forums.blizzard.com/en/hearthstone/t/2741-patch-notes/113699) · [游戏内五格提示及丹巴达尔碉堡占格的记录](https://us.forums.blizzard.com/en/hearthstone/t/beaststalker-tavish-sets-the-secret-limit-to-4/77121)

发布版卡库 256589 的狂野受控场面中，双方分别挂着寒冰护体、核心版法术反制。两边研究员的 22 张候选分别排除自己挂着的牌。对手的法术反制离场、换成寒冰护体后，第一张研究员的记录仍排除法术反制，手中第二张以及它随后打出的记录均排除寒冰护体。打包悬浮层的手牌入口和对手出牌入口均已核对中文卡图。暗夜要塞在崇高牺牲生效时还有 14 张候选，五个已知奥秘挂满时收起，崇高牺牲触发后重新进入候选。

**交际鱼人。** 2024 年 3 月 6 日的竞技场萨满原图可见 8 胜、两负，一只交际鱼人、三只本回合上场的金色鱼人木乃伊，玩家正从手中拖起第四只。左侧历史里连续交替出现交际鱼人的触发和木乃伊的出牌。Firestone 第 521716–521720 行筛鱼人随从。HearthMate 卡库 256589 的标准 23 张、狂野 106 张及固定竞技场查询 17 张均有鱼人木乃伊，均排除交际鱼人自身。用四个独立手牌实体复核对手视角，第四张仍隐藏时只显示三张已揭示的木乃伊；第四张公开后，点击对手的交际鱼人显示四张独立的中文卡图。[竞技场原图](https://i.redd.it/b2hv0j9whqmc1.png) · [玩家原帖](https://www.reddit.com/r/hearthstone/comments/1b82uey/)

**克熙尔祭师。** 两名合作乱斗玩家分别报告收到黑骑士、艾欧娜尔的信徒。第一局的截图里，祭师仍在对方场上，黑骑士在我方场上。第二局可读到已打出的信徒的完整牌面。两份相册都缺少从战吼到入手的连续画面或明确的创建者连线，这两局保留为旁证。后来另一份录像公开了萨隆苦囚的创建者，见[祭师的具名赠牌](#克熙尔祭师把萨隆苦囚送给对方)。Firestone 第 522821–522832 行给对方一张随机四费随从；HearthMate 狂野的 690 张候选包含两张，当前标准的 139 张中只有黑骑士。受控日志用一个明确由对方祭师创建的信徒验证，发布版将其记在「这次打出送入我方手牌」下。[黑骑士原帖和实战图](https://www.reddit.com/r/hearthstone/comments/18v4i01/) · [信徒原帖和实战图](https://www.reddit.com/r/hearthstone/comments/18x5db6/)

## 鱼人魔术师、团队协调员、黑曜亡魂和跨鞍飞驰的实际产物

| 来源 | 可复查的对局画面 | Firestone 19.3.2 与 HearthMate 卡库 256589 |
| --- | --- | --- |
| 鱼人魔术师 | Firebat 的实机展示中，1:59 鱼人飞骑阵亡，手中出现终身教授图拉扬。2:00 又出现一张鬼灵飞骑，这是鱼人飞骑自己的亡语。2:06 蓝鳃战士撞死，2:09 手里多了红龙女王阿莱克丝塔萨。[两次触发](https://www.youtube.com/watch?v=zPpXcba-te0&t=112s) | Firestone 第 523595 行筛传说随从，开放所有职业。HearthMate 狂野萨满的 842 张候选含图拉扬、红龙女王；标准的 178 张均不含这两张。两个池都没有鬼灵飞骑。 |
| 团队协调员 | Bon Marroe 的德鲁伊在 5:28 打出协调员，5:30 出现占领冷齿矿洞、滋养、马戏团树艺师，5:35 滋养已在手牌最右端。此时屏幕中间显示的二选一属于手里原有的占领冷齿矿洞。[打出、三选一及入手](https://www.youtube.com/watch?v=raZDPzOGPtk&t=326s) | Firestone 第 525932 行按操控者职业筛抉择牌。三张均在 HearthMate 狂野德鲁伊的 63 张候选中，均已离开当前标准的 10 张候选。 |
| 黑曜亡魂 | Zemcore 的猎人在 20:34 失去 4/6 嘲讽黑曜亡魂。20:38 左侧两个新随从分别是 4/3 暗影之灵和 1/5 枪尾蛇，已用原画核对。右侧还在结算其他随从的效果。[猎人场面及亡语](https://www.youtube.com/watch?v=b7GRlMUCYDg&t=1230s) | Firestone 第 524983 行筛 3 费及以下亡语随从。两张均在 HearthMate 狂野猎人的 260 张候选中，均不在当前标准的 64 张里。 |
| 跨鞍飞驰 | 猎人 2:57 打出法术，场上四个随从获得亡语。3:23 时两只 2/1 蝙蝠仍在场；第一只交换后出现 3/2 凶恶的血虫。3:44 第二只蝙蝠死亡，3:46 出现带圣盾的 1/1 械钳虾。两张均已对照整卡原画。[施法](https://www.youtube.com/watch?v=IzH83w8zvyk&t=174s) · [两只蝙蝠的结果](https://www.youtube.com/watch?v=IzH83w8zvyk&t=203s) | Firestone 第 526993 行筛 3 费及以下野兽。两张均在 HearthMate 狂野猎人的 241 张候选中，均不在当前标准的 55 张里。 |

复核对手记录时，把录像上看得见的卡名放进受控日志，经发布库的 Power.log 解析器按实体查询。鱼人魔术师的触发记录只有两张传说；黑曜亡魂的后续召唤只有暗影之灵、枪尾蛇；团队协调员有一张战吼产生的滋养。这个场景没有发送选牌消息，因此详情保留公开产物，选中项一栏留空。四段录像都没有附该局的 Power.log。

跨鞍飞驰原先能点开法术看野兽候选，但随从获得亡语后，悬停该随从缺少对应的池。现在附魔 `WW_812e` 明确挂在场上实体时，双方该随从的详情都能显示「跨鞍飞驰可召唤的野兽」。若对手的附魔自己触发、创建者指向原法术且召唤物的创建者与这条关系吻合，对手法术的出牌行也会列出实际召唤物。仅有随从自身的触发记录时，不能区分其原生亡语与获授的亡语。这一情况保留在待取证清单。场上随从被沉默、变形、回手重打时清理旧候选；同一随从后来重新获授亡语会恢复显示。两次附魔叠加时，移除其中一个仍保留候选。 已用正式版内核处理受控日志，再把查询结果送入打包的悬浮层。悬停对手的受附魔随从可见 241 张狂野野兽候选；点击对手的跨鞍飞驰可见「后续效果召唤 · 2」，凶恶的血虫和械钳虾均显示了中文卡图。

## 猎人打出聒噪的挖掘者

2023 年 11 月 28 日，一位猎人玩家报告从结网蛛获得术士随从聒噪的挖掘者，打出后发现猎人法术兽群呼唤。Firestone 第 517043 行的发现入口和未知手牌推断都按当前操控者职业筛法术。HearthMate 卡库 256589 的标准猎人有 43 张候选，狂野猎人有 183 张，均包含兽群呼唤。玩家同时报告英雄没有受伤。暴雪在同年 12 月的 28.2 补丁中确认修复了这张牌战吼不造成伤害的问题。这条玩家自述没有附上原始对局，仍保留在待取证清单中。[玩家的原始报告](https://us.forums.blizzard.com/en/hearthstone/t/bug-discovered-chittering-tunneler/115359/9) · [暴雪 28.2 补丁](https://hearthstone.blizzard.com/en-us/news/24008697/28-2-patch-notes)

## 对手场上的乐器箱给我方的武器

xnick 的潜行者对圣骑士录像中，18:05 潜行者手里有幸运币、伪证和狼人场务。18:07 对面场上的一个乐器箱碎掉，18:08 潜行者手中第四张牌显示为 3 费爵士贝斯（Jazz Bass，`ETC_813`）。卡库 256589 的狂野候选共 200 张，包含爵士贝斯。当前标准池的 41 张武器中没有它。这把萨满武器与 Firestone 第 522231 行的筛选一致，乐器箱可以给出任意职业的武器。录像拍到的是当年的对局和当时的 Firestone。[查看乐器箱碎掉前后的手牌](https://www.youtube.com/watch?v=Nk-byP9svBM&t=1084s)

原先只有对手打出一张牌、在该次出牌中直接给我方卡牌，才能把结果记进对手的出牌记录。乐器箱通常由狼人场务召唤到对面，其亡语给我方武器时没有对应的出牌记录。现在，点对手召唤记录中的乐器箱，可以在「触发后给我方的牌」下看到日志确认的武器。原始熊猫人给我方的法术也走这个入口。记牌器核对触发实体、创建者、收牌方和牌的类型，之后发现创建者冲突会撤下该牌。定向回归覆盖上述两张来源、错类型、错创建者和同方触发。用上述标准与狂野候选，分别在 1440×900 与 520×680 的发布前端中点击对手召唤行，两个窗口都能展开赠牌分组，解码简中爵士贝斯卡图，并关闭弹窗。这里用受控详情输入核对渲染。原局录像没有附带原始 Power.log，当前客户端对这一局面的日志字段和双端同屏仍待实战核对。

## 原始熊猫人在标准触发后给法师无穷烈焰

RazerXPGaming 在 2026 年 11 月发布的标准法师录像附有套牌码。HearthMate 解码为标准、30 张起始牌，其中两张是原始熊猫人 `BE_997`（DBF 132135）。私藏魔杖 `JAIL_312`（DBF 126109）与无穷烈焰 `END_024`（DBF 121187）均不在这副起始牌组里。 [录像和套牌码](https://www.youtube.com/watch?v=pvWIwU7Ibt8) · [暴雪原始熊猫人卡库](https://hearthstone.blizzard.com/en-us/cards/132135-proto-pandaren/)

约 26:18，法师打出原始熊猫人，随后施放显示为 0 费的私藏魔杖，三张奥术飞弹进入法师手牌。26:22 起，原始熊猫人的触发动画伴随双方新增手牌。26:28 第三次触发时，法师收到一张 3 费法术，对手也收到一张背面牌。26:29 悬停法师手里最右的新牌，确认是无穷烈焰。录像公开了法师的这张结果与收牌方，对手同次入手的牌面仍待公开。 [上场及私藏魔杖](https://www.youtube.com/watch?v=pvWIwU7Ibt8&t=1578s) · [奥术飞弹与触发](https://www.youtube.com/watch?v=pvWIwU7Ibt8&t=1582s) · [第三次双方入手与无穷烈焰牌面](https://www.youtube.com/watch?v=pvWIwU7Ibt8&t=1588s)

用该牌序重建输入后，37.2 随包卡库 `258741` 的中英文生产解析均把奥术飞弹归到私藏魔杖，把法师的无穷烈焰和同次对手暗牌归到原始熊猫人。受控输入用分配的实体号和创建者标签，公开录像提供牌序与可见结果。现版标准法师候选均含无穷烈焰。Firestone `19.5.8` 有 427 张，HearthMate 有 426 张，唯一差值是活动牌奥术封印 `BE_EVENT_106`，随 37.2 活动牌继续验收。

## 手牌悬浮和对手已出牌的衍生牌位置

发布页面的样式安全策略拦住了悬浮窗的内联样式。原先虽然算出了避开手牌的位置，浏览器实际仍把窗口放在右下角。手牌悬浮、点击出牌记录和长列表的翻页标记已改用页面允许的样式设置方式。

用发布前端在 1366×768 的窗口悬停手牌，一张候选的面板出现在 (281, 384)，宽 240 像素，190 像素宽的卡面完整居中。两张候选并排占 398 像素。390 像素窄屏上，单张面板从横坐标 75 开始，仍然居中。鼠标离开后正常关闭。点击对手已打出的「起源大厅」，卡库 256589 的标准场景展示 38 张，狂野场景展示 165 张，在 520×680 的窗口能滚到最后一张并关闭。以上是浏览器实际渲染和交互记录，游戏内双记牌器同屏仍待验收。

## 始生龙探险者发现的维拉努斯

ChristianHS 的猎人原局，第 17 分 18 秒打出金色始生龙探险者，第 17 分 20 秒显示维拉努斯、双头暴虐龙、深蓝系咒师。第 17 分 24 秒悬停手里新增的金色维拉努斯，可以读到它的牌名和战吼。Firestone 第 525640 行按随从、龙和发动方可用职业筛选。HearthMate 卡库 256589 的狂野猎人有 111 张候选，包括这张猎人龙和另外两张中立龙；当前标准猎人有 41 张候选，这三张均已轮换。[打出、发现与入手 17:18](https://www.youtube.com/watch?v=CzJEsfpR7o8&t=1038s)

## 狂野的卡牌包生成五张野兽和萨瓦丝女王的回手

炉石科技第 345 期的玩家视角录像中，第 22 秒手里最左侧仍是卡包法术，右边新出现的五张野兽从左到右是铜尾刺探鼠、玛洛恩、火山龙、萨瓦丝女王、剧毒魔蝎。将原帧放大并与现版简中卡图核对，五张按牌名均在 HearthMate 狂野猎人的 521 张候选里。Firestone 第 532425 行筛所有职业的野兽随从，所以猎人也可能得到术士传说萨瓦丝女王。[五张牌同框 0:22](https://www.youtube.com/watch?v=hgIfHnERC1I&t=22s)

第 38 秒可见萨瓦丝女王被弃后以 4/4 回到手里，随后又一次弃置回手，第 44 秒显示 6/6。这是旧版游戏的录像，录像中卡文直接写回合末弃置；卡库 256589 已使用「临时牌」关键词。现在的卡牌包已登记为临时手牌来源。当前客户端在女王回手时会发出哪些实体标签，仍需原始日志核对。[两次回手](https://www.youtube.com/watch?v=hgIfHnERC1I&t=35s) · [临时牌角标和协同](#临时牌角标和协同)

## 挟持射线连续施放产生的恶魔费用

MarkMcKz 的狂野术士原局，第 4 分 32 秒手中有挟持射线，尚余 3 点法力。第 4 分 37 秒手里出现 1 费塔尔加斯，第 4 分 51 秒出现 6 费莫尔葛熔魔，第 5 分 05 秒出现 7 费深渊指挥官；对应牌面的印刷费用是 3、8、9。三次都减了 2 费，同回合可再次使用的挟持射线仍显示 1 费。Firestone 第 514254 行列恶魔随从，HearthMate 狂野术士的 190 张候选包含三者。此前核过的对手牌背，仍需该视角的原始日志确认每一次生成关联哪个实体。[狂野原局 4:32](https://www.youtube.com/watch?v=LCrNOmZNlIE&t=272s) · [HearthMate 如何区分恶魔和可重复施放的法术](#巅峰无限与挟持射线的固定减费)

## 远足步道获得护甲后再次发现

暴雪《胜地历险记》演示 HikingTrail 第 10 秒，德鲁伊第一次开启远足步道，三张选项为卑劣的脏鼠、威严的阿努比萨斯和焦油爬行者。玩家选中脏鼠，随后打出护甲商贩，双方各获得 4 点护甲。第 19 秒同一回合再次发现，选项为贪睡巨龙、音乐节保安和焦油泥浆怪。第 22 秒手里同时能读到卑劣的脏鼠和贪睡巨龙，地标剩 1 点耐久。[暴雪演示，文件名含 HikingTrail](https://blizzard.gamespress.com/Hearthstone-Perils-in-Paradise---Press-Kit)

Firestone 第 521536 行筛选嘲讽随从。用随包卡库 256589 查询德鲁伊，狂野 210 个候选包括录像里的六个牌名。当前标准 42 个候选包括脏鼠、焦油爬行者和贪睡巨龙。录像中的威严的阿努比萨斯、音乐节保安和焦油泥浆怪在此标准快照中已离开候选。将这两个发布核心的候选列表送入发布前端，实际点击对手已出牌的远足步道，标准窗口（1440×900）与狂野窄窗口（520×680）都可滚到最后一张并关闭。此前狂野潜行者对局里的实体 177 仍未公开，这次确认的两个选择来自另一局。[潜行者原局的实体记录](#地标启动与已使用行)

## 幻化师连续三抽的变形结果

Game*Spark 首发录像里，潜行者打出幻化师并施放烛火吐息。第 12、16、19 秒依次能读到莫瑞甘博士、考古专家雷诺和诺兹多姆。第二抽先展示刺杀，再变成考古专家雷诺；三张传说都进了施法者的手牌。Firestone 第 530894 行列出传说随从。HearthMate 当前狂野潜行者的 842 张候选包含三张结果。录像可核实连续三抽的牌名、时机和归属，无法读出 Power.log 对应的目标实体编号。对手视角如何关联具体牌背仍待原始日志验证。[首发录像 0:08 起](https://www.youtube.com/watch?v=ZvE6gIluG4A&t=8s) · [首发媒体原文](https://www.gamespark.jp/article/2019/11/28/95004.html)

## 手牌协同与固定衍生牌同时显示

手里只有夜魇骑士时，旧发布前端会展示它召唤的 1/1 雏龙。把伊瑟拉加入同一副手牌后，旧前端先展示满足战吼条件的龙，再跳过固定衍生牌。用相同输入复核了夜魇骑士、织法巨龙玛里苟斯、龙巢守护者、奥妮克希亚守卫。加入龙之前它们分别有 1、10、1、1 张关联牌可看，加入龙之后四者都丢失了整组衍生牌。修复后两种输入都保留各自的衍生牌。各组只有一张牌时，宽度足够便并排显示。在 1366×768 的发布前端中，伊瑟拉和雏龙都完整出现在首屏。

点击对手已出牌记录也会显示分组。织法巨龙玛里苟斯的战吼可以发现 9 张升级法术，羊是变形术产生的随从。Firestone 第 538641 行关联这 10 张牌，HearthMate 将羊单列。可靠的商贩格里伏塔的 7 张真护符列在己方发现项，同名的 7 张假护符列在交给对手的一组。发布前端实际点击这两张出牌记录，分别取得 9＋1、7＋7 张卡面，均能滚动到末尾并关闭。

Firestone 仓库的原局日志中，实体 10 的格里伏塔选中迷情护符，己方拿到实体 127（真护符）。对手拿到实体 129，直到第 8768 行才公开为假迷情护符。按原日志顺序输入 HearthMate，在公开前对手牌仍为未知，公开后显示假护符。另一份暴雪演示展示的是灵动护符。两者都没有展示追踪护符生成随机传说的结算。[Firestone 原局日志](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/stealing_opp_minion.log#L8739-L8793)

## 烟火技师在狂野牧师手里生成的火焰法术

Dane 的狂野牧师录像在 2:30 放大烟火技师的卡文，随后将它打在场面最右侧。2:50 时，永恒之火已经在手中；2:53 手中出现龙息术，2:55 出现熔岩震击。三张均有火焰派系，分别来自萨满祭司、法师、萨满祭司。Firestone 第 525834 行按火焰法术筛选。用 HearthMate 发布版规则查询卡库 256589 的狂野牧师，113 张候选中包含这三个卡号（WC_020、BRM_003、BRM_011）。这是玩家视角的录像证据，没有该局的实体编号或结算日志。[狂野原局 2:30](https://www.youtube.com/watch?v=M6OLNcVRaqQ&t=150s) · [连续生成时的手牌 2:50](https://www.youtube.com/watch?v=M6OLNcVRaqQ&t=170s)

## 超值惊喜的 7/7 和古生物秘术的三张亡灵

**超值惊喜。** 暴雪《威兹班的工坊》演示 IncredibleValue 第一段第 10 秒给出三张 4 费随从：观察者奥尔加隆、食人魔帮骑手、封面艺人。中间的食人魔帮骑手原为 3/6，第 18 秒在手牌中为 7/7，费用仍为 4。第二段再次放大 7/7 的骑手并将其打出。Firestone 第 522114 行限定印刷费用为 4 的随从，HearthMate 当前狂野萨满的 320 个候选包含这三张，生成牌手牌投影单独记录 7/7。[暴雪官方演示，两段 IncredibleValue](https://blizzard.gamespress.com/Hearthstone-Whizbangs-Workshop---Press-Kit)

**古生物秘术。** 暴雪《安戈洛龟途》演示 Paleomancy 中，死亡骑士在施放前有 5 份残骸。结算后余额为 0，第 7、9、11 秒依次展示已进手的业余傀儡师、蹒跚的僵尸坦克、扣子。蹒跚的僵尸坦克同时具有机械和亡灵类型。Firestone 第 525149 行按亡灵随从筛选，当前 HearthMate 狂野死亡骑士的 227 个候选包含这三张，已有残骸提示会按持有者余额判断能否全留。此录像直接覆盖花 5 份全留的分支，残骸不足时三选一的原局还待取得。[暴雪官方演示，Paleomancy](https://blizzard.gamespress.com/Hearthstone-The-Lost-City-of-UnGoro---Press-Kit)

## 信任背摔的两次发现和手牌攻血

暴雪发布的《行旅旅行社》客户端演示中，圣骑士在第 8 秒从受伤的托维尔人、舞王坎格尔、王牌发球手里选中受伤的托维尔人（2/6）。第 11 秒从精英牛头人歌王、独眼突击者、捣蛋林精里选中精英牛头人歌王（5/5）。第 14、15 秒依次放大两张手牌，托维尔人获得 +5/+5，歌王获得 +2/+6，两张都是 7/11。文件名为 `0819_HEA30.4_TrustFall_GH_01.mp4`。[暴雪官方演示](https://blizzard.gamespress.com/Hearthstone-The-Traveling-Travel-Agency-Mini-Set---Press-Kit)

Firestone 主包第 531134 行起限定两次发现至多 5 费的随从，第 531152 行起按另一张手牌推算身材。用当前发布版对狂野圣骑士查询，六个牌名和基础攻血与演示一致。两张选择及双方加成有公开画面，录像没有公开实体号、两种附魔的日志顺序或叠加其他增益的情况。此条计为官方演示中的具名结算，当前客户端同屏验收仍待进行。

### 258741 的两次选取与同次手牌数值

- 258741 中英文卡表的信任背摔 `WORK_001`（DBF 110844）均为 4 费圣骑士法术，专用附魔为 `WORK_001e`、`WORK_001e2`。旧官方演示的两张具名随从仍是印刷 2/6 和 5/5，两张当时在手牌均为 7/11。以这两个牌面作对照的受控回放按顺序打开两组选择，所选实体 111、122 分别进入手牌位置 1、2。将第二次也选为同一牌面，两张同名仍分别进手。 [258741 双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/cards-258741.json) · [30.4 官方演示](https://blizzard.gamespress.com/Hearthstone-The-Traveling-Travel-Agency-Mini-Set---Press-Kit) · [两次选择及实例记录](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/production.json)
- 修前，同次 `POWER` 封口已正确配对两张牌，但会丢掉封口前在手牌中同一实体定义内明确给出的 7 攻、11 血。现在按实体保留该观察，并在封口复核同一专用附魔、当前攻血及来源。原 2/6 的公开牌将完整手牌攻血归给此组，另一暗牌由此可按印刷 5/5 筛选。只见入场攻血、手里只有一个明确数值、封口前数值发生变化或来源产物已变形时，均不据此缩窄。再次打出同一张法术后，新的一组使用新实体，未公开数值不继承。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/probe-before.json) · [解析实现](../crates/hm-core/src/log/power/trust_fall.rs) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)
- 四模式、两种语言共 64 组受控回放复核，16 组因同次明确手牌数值而产生预期修正。八组来源详情验证了 5/5 筛选。两项信任背摔定向回归及严格 Clippy 通过。37.2 的同一局实际两选、附魔和手牌攻血继续待原始日志或录像。 [差分汇总](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/matrix-summary.json) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/focused-tests.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/clippy.log)

## 躁动的愤怒卫士的两次发现

普通竞技场构建 217964 中，法师的两张躁动的愤怒卫士分别打死了目标。当地回放时间 36:37:39，来源实体 61 对目标 21 造成 2 点伤害，从血蓟幻术师、狡诈拷问者、莫尔葛熔魔中选中狡诈拷问者 92。37:01:11，另一个来源 43 对目标 296 造成 2 点伤害，从基尔加丹、变异生命体、狡诈拷问者中选中狡诈拷问者 325。92 和 325 分别进入手牌，21 和 296 分别进墓地。[普通竞技场公开回放](https://replays.firestoneapp.com/?reviewId=71d66136-82a6-45c7-b42e-ad83307d5b58) · [分享两局回放的原帖](https://www.reddit.com/r/ArenaHS/comments/1jltsx3/)

Firestone 19.3.2 主包第 526220 行同时检查随从类型、恶魔种族和发现者职业。HearthMate 使用相同的三项条件；变异生命体具有全部随从类型，莫尔葛熔魔同时具有机械和恶魔。把这局的公开事件按顺序输入发布版后，两次查询各自来源都只返回当次的三张牌，次序与对应游戏选项一致。另一局地下竞技场选择的实体 231 仍未公开牌名。

## 标准天梯里的地窟地图和凋零同化

地窟地图的同一局标准天梯（构建 225406）记录了两种结果。24:47:43，地图 56 给出霜噬海盗、滑坡、髓骨使御者。玩家选中髓骨使御者 81，附魔 83 随后失效，本次没有复选。24:58:18，地图 54 给出甜筒殡淇淋 249、寒骨剑龙 248 和毛绒暴暴狗 250。玩家选中寒骨剑龙并在当回合打出，附魔 252 发起的第二次选择只有原先的 249 和 250，最终选中甜筒殡淇淋。用发布版核心按回放顺序查询手牌 248：进手前详情为空，附魔生效后恰好返回毛绒暴暴狗和甜筒殡淇淋，打出后这组候选收起。[地窟地图公开回放](https://replays.firestoneapp.com/?reviewId=d1c1c02c-d029-4bdf-8a80-7d01047c334a)

凋零同化的另一局标准天梯（构建 213490）记录了两个独立的召唤。15:21:05，来源 33 给出枪尾蛇、饥饿的海怪、红衣指挥官。玩家选中枪尾蛇 119，实际召唤实体为 122，创建者为 33。15:23:21，来源 28 给出捣蛋林精、软软多头蛇、清仓销售员。选中清仓销售员 170，实际召唤实体为 171，创建者为 28。两次都是新召唤的实体收到复生标签（1085 = 1），选项本身没有入场。[凋零同化公开回放](https://replays.firestoneapp.com/?reviewId=82c4b765-5055-4fa8-962f-9bf25fc0119e)

## 地下竞技场里的蛛丝缝纫与躁动的愤怒卫士

同一局地下竞技场（游戏类型 42，构建 223542）记录了三次可定位的发现。两个蛛丝缝纫的来源、所选法术和附魔宿主均可在回放 XML 分别对应。[玩家分享的三局竞技场对局](https://www.reddit.com/r/ArenaHS/comments/1lxzxu2/) · [本局公开回放](https://replays.firestoneapp.com/?reviewId=d36b6011-1e8f-4fbd-9da2-584657188ba3)

| 来源与时间 | 原局候选 | 实选与去向 |
| --- | --- | --- |
| 蛛丝缝纫 31，19:51:31 | 殉船 135、暴行祭礼 134、封冻沉眠 136 | 选择暴行祭礼 134。附魔 138 的创建者为 31，挂在目标随从 34。 |
| 蛛丝缝纫 162，19:53:17 | 灵界打击 170、火化 168、殉船 169 | 选择火化 168。附魔 172 的创建者为 162，挂在目标随从 22。 |
| 躁动的愤怒卫士 20，19:56:42 | 被禁锢的邪犬 230、变异生命体 229、未揭示身份的 231 | 选择实体 231，随后从暂置区进入手牌。本次始终未揭示其卡号。另有普通竞技场两次具名结算，见[躁动的愤怒卫士的两次发现](#躁动的愤怒卫士的两次发现)。 |

两次蛛丝缝纫的五种法术印刷费用均不超过 4。附魔上的标签 2 分别指向新实体 137 和 171，与所选实体 134 和 168 不同，不能将其直接用作选中卡号。按回放记录者（玩家 2）还原，两个宿主都在对手场上。发布版首次在霜灼巢母 34 的悬停详情返回暴行祭礼，随后在矮人考古学家 22 上返回火化。两次在附魔生效前和离场后均为空。构建页面分别在 1920×1080、1366×768 的悬浮窗中解码出对应的 256×388 中文卡图，移开后收起。另从第一个附魔生效时点分别注入换控、沉默、原地变形事件。换控后只有新控制方的详情含暴行祭礼，沉默和变形后两边都没有旧法术。这三种变化仍缺当前客户端实战同屏记录。

## Firestone 原局里的九个生成来源

下表保留游戏日志中的真实模式。末列是使用同一职业和 256589 卡库查询 HearthMate 得到的标准、狂野首次候选数。

| 来源 | 模式 | 实际结算 | 现版标准 / 狂野 |
|---|---|---|---:|
| `GDB_873` | 标准天梯 | 幸运彗星展示艾瑞达潜藏者、塔尔加斯和军情七处特工。玩家选了塔尔加斯，实体 96 入手。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/triangulate.log#L3265-L3367) | 10 / 43 |
| `CORE_SCH_158` | 标准天梯 | 核心版恶魔研习展示「阿克蒙德」「末日女武神」「地狱火！」。玩家选择「地狱火！」，实体 89 入手，随后创建减费附魔。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/ysera.log#L3794-L3926) | 23 / 127 |
| `FIR_924` | 地下竞技场 | 影焰猎豹 24 通过黑暗之赐 106 发现秘迹观测者 107，选中梦境行者效果。另一张观测者 115 入手，日志明确标为 107 的复制；它的附魔 116 也是附魔 114 的复制。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/crater.log#L5522-L5970) | 23 / 127 |
| `TOY_520` | 地下竞技场 | 上行的观测者 107 打出后，失时往生 126、折价篓 127 进入奥秘区，两张的创建者都为 107。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/crater.log#L8230-L8311) | 11 / 74 |
| `EDR_102` | 狂野好友对战 | 狡诈拷问者选中的实体 91 先以未知牌入手，打出时才揭示为游学者周卓。另一局同样追到选中的实体 135，后来揭示为飞火流星·芬杰。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wallow.log#L3467-L3533) · [周卓揭示](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wallow.log#L5399-L5402) · [第二局选择](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wheel.log#L8471-L8477) · [芬杰揭示](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wheel.log#L17321-L17323) | 58 / 325 |
| `TLC_442` | 乱斗，狂野格式 | 淹没的地图先选紫色珍鳃鱼人 118。打出它之后，第二次只给剩下的赤鳞驯龙者 119 和填鳃暴龙 120。119 被选中并入手。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L9271-L9362) · [剩余选项](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L9687-L9690) · [第二次入手](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L9938-L9948) | 22 / 79 |
| `CORE_BT_018` | 乱斗，狂野格式 | 核心版幽光鱼竿 51 在英雄攻击后两次触发。红鳃锋颚战士 101、鱼人木乃伊 113 分别进入手牌，两张的创建者都为 51。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L5527-L5551) · [第二次攻击](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L7689-L7715) | 23 / 107 |
| `TTN_715` | 狂野格式，人机 | 迷时始祖幼龙 8 被抽到后直接给了胆大的幼龙 156。创建者为 8，区域为手牌。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/protodrake.log#L14616-L14649) | 84 / 217 |
| `VAC_438` | 狂野格式，人机 | 旅行社职员 24 展示粉丝俱乐部、赤红岩床、丛林乐园。选择回执和入手事件都指向粉丝俱乐部 168。 [结算记录](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/top.log#L15406-L15518) | 21 / 52 |

地下竞技场这局实际施放的两个奥秘分属猎人。乱斗这局地图第二次选择沿用原先的两个实体，新的全体鱼人列表会多出无关牌。现版狂野的首次候选用原版 `DMF_194` 表示赤鳞驯龙者；本局第二次选择仍保留实际出现的核心版实体 `CORE_DMF_194`。

### 地图选中的手牌会显示剩余选项

此前初次发现结束便丢掉了地图的选项，悬停紫色珍鳃鱼人时返回空列表。现在会把我方看到的第一次选项保留到当回合结束，用场上的地图附魔和它指定的手牌实体确认触发者。地窟地图、淹没的地图、登山地图、异教地图、奇异的地图和虫巢地图的卡文与对应玩家附魔均规定从原选项中再选，六张共用这一处理。

将上表乱斗原日志输入 Windows 发布版核心。第 9276 行尚未选牌，手牌详情没有追加候选；第 9365 和 9450 行查询手牌 118 时返回填鳃暴龙 120、赤鳞驯龙者 119 对应的两个牌面；第 9689 行鱼人已经打出，额外提示消失。游戏随后给出的两张实际选项与提示一致，选择界面的排列顺序由游戏决定。[手牌与附魔绑定](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L9303-L9365) · [实际第二组选项](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/dive.log#L9681-L9690)

在 1920×1080 和 1366×768 的构建页面中，通过手牌悬停入口显示同一份发布版详情，两张牌的名字和费用均与原局相符，移开鼠标后提示收起。此前取图脚本收到 HTTP 403，页面验证也只给填鳃暴龙提供了图片。用发布版的取图函数按原局卡号重新下载，得到填鳃暴龙（TLC_240，163426 字节）和核心版赤鳞驯龙者（CORE_DMF_194，157064 字节）的简中整卡。将这两份图片交给构建页面，在上述两种尺寸下均确认两张图片解码为 256×388，悬停结束后收起。地窟地图也已有标准天梯复选原局，异教地图的官方演示已确认复选抽到雾帆劫掠者（见[两张地图的对局](#奇异的地图与异教地图的两次选择)）。奇异的地图也已有猎人复选原始剑齿豹的录像。登山地图和虫巢地图仍缺各自复选的原局，六张的当前游戏客户端同屏验收仍待完成。

## 闪电反射的两次发现

萨满第一次发现后，选中的自然法术进入手牌。在同一回合打出这张法术才会再发现一张。两段 2024 年 12 月的录像分别拍到了以下结果。

| 对局 | 可辨认的选项和操作 |
|---|---|
| 天天卡牌攻略组 | 01:04 选中「变音和弦」，01:07 对敌方随从打出，随后英雄恢复 6 点生命。第二组展示「闪电风暴」「余震」「向下深挖」。01:15 画面切走，第二次选了哪张仍未知。[第一次选牌](https://www.bilibili.com/video/BV1xxCGYdEco/?t=63) · [施法与第二次发现](https://www.bilibili.com/video/BV1xxCGYdEco/?t=67) |
| 星龙XL | 04:04 打出闪电反射，三张选项为「巨型风滚草！」「电流导联」「潮流逆转」。玩家选择中间的电流导联，04:06 可见它进入手牌最右侧。[出牌、选择和入手](https://www.bilibili.com/video/BV19JkvYNE4Q/?t=244) |

Firestone 19.3.2 主包第 523358 行按法术类型、自然派系和发现者职业筛选。HearthMate 使用随包卡库 256589 和发布版核心查询萨满，标准有 16 种、狂野有 78 种，两个赛制均排除闪电反射本身。上表具名的 7 种选项在现版狂野全部可见，在现版标准只有核心版闪电风暴仍在池中。录像证明了当时的选牌和触发顺序，当前版本的双记牌器同屏显示仍待验收。

## 命源的两张手牌和永时坚垒的跨职业恶魔

炉石 Brox 在甲虫年标准天梯用恶魔猎手对阵牧师，原片记录了本方手牌和三次地标启动。[作者原片及套牌](https://www.bilibili.com/video/BV1jQRyBZE9T/)

| 来源 | 画面中的选项和结果 |
|---|---|
| 命源 `TIME_448` | 08:12 打出命源。第一组选中间的钟表先生克劳沃斯，第二组三张出现前就能在手中看到它。第二组选右侧的穆克拉，08:29 两张牌均已入手。此前本机对手视角只公开了未选的四张牌。 [施法与首次发现](https://www.bilibili.com/video/BV1jQRyBZE9T/?t=492) · [第二组与穆克拉入手](https://www.bilibili.com/video/BV1jQRyBZE9T/?t=504) |
| 永时坚垒 `TIME_446` | 06:42 打出地标。第一次启动展示提克迪奥斯、术士的绝息剑龙和伊利达雷审判官，选了审判官。第二次展示年兽、魔神暴龙和残暴的魔蝠，年兽进入手牌。第三次展示术士的裂隙屠夫、年兽和伊利达雷审判官，又选了审判官，随后打出。 [第一次启动](https://www.bilibili.com/video/BV1jQRyBZE9T/?t=402) · [第二次启动](https://www.bilibili.com/video/BV1jQRyBZE9T/?t=627) · [第三次启动及出牌](https://www.bilibili.com/video/BV1jQRyBZE9T/?t=822) |

Firestone 19.3.2 的 `main.js` 第 529990 行按发动者职业过滤永时坚垒的恶魔。原片中的绝息剑龙和裂隙屠夫都是术士牌，恶魔猎手两次看到了这一过滤会漏掉的选项。用 HearthMate 11 月 30 日 Windows 发布库和随包卡库 256589 查询恶魔猎手，永时坚垒在标准列 22 种、狂野列 77 种。录像三次展示的 7 种不同恶魔在两种赛制均可找到。命源在标准列 321 种、狂野列 1777 种，均包含钟表先生克劳沃斯和穆克拉。以上总数对应 256589，录像用于核对该局展示和产出的牌。

原片的公开元数据将发布日期定在 2026 年 5 月 5 日。35.4 修复了永时坚垒漏掉中立恶魔的问题。35.6.2 将无随从条件下的下一张随从由 0 费调为 1 费。258741 的中英文 `TIME_446` 卡文和附魔 `TIME_446e` 均写 1 费。 [原片元数据](../target/codex-firestone-continuation/actual-evidence/dec2-2134-hold-arena/BV1jQRyBZE9T/view.json) · [暴雪 35.4 修复](https://hearthstone.blizzard.com/en-us/news/24266874/35-4-patch-notes) · [暴雪 35.6.2 调整](https://hs.blizzard.cn/news/24271882/)

### 37.2 费用附魔和魂狱破坏者的标签

12 月 2 日 37.2 上线后，뀨효미 的韩语标准原片在 43:29 打出永时坚垒，法力由 7 到 1。43:33 的三选一为贪婪的地狱猎犬 `EDR_891`、下水道小鬼 `JAIL_007` 和小鬼地狱火！ `JAIL_398`，后两张都是中立恶魔。43:41 下水道小鬼从原价 6 费变为手牌中的 1 费。44:00，迷时战刃 `TIME_444` 攻击耗尽后以亡语取得癫狂的游客 `DMF_114`，它入手也显示 1 费。44:15 随下水道小鬼打出，剩余法力由 1 到 0，游客恢复为 2 费。该局没有公开原始客户端日志。两份同期公开标准牌表以 258741 中英文生产入口分别解码，唯一印刷随从均为开局离开牌库的布洛克斯加 `TIME_020`。 [暴雪 37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24315645) · [标准原片](https://chzzk.naver.com/video/16473520) · [包含迷时战刃的牌表](https://www.hsguru.com/deck/43647131) · [较早场次牌表](https://www.hsguru.com/deck/43646722) · [布洛克斯加卡面](https://hearthstone.blizzard.com/en-gb/cards/120074/) · [带帧哈希的实战回执](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/kkyuhyomi-hold-observation.json)

用 258741 中英文生产卡库重建该局可见的结算，两边都在标准候选列出三张实际选项，保留入手的下水道小鬼原价 6 费、实付 1 费，以及癫狂的游客费用从 1 到 2 的变化。游客的生成来源显示为迷时战刃。迷时战刃四模式、双方及两种语言共 16 组查询均列 149 张过去系列恶魔，包含游客。另以受控日志在标准、狂野、普通与地下竞技场跑永时坚垒的双方视角，共 16 组。收到 `TIME_446e` 后只在其控制方显示条件效果。花 1 费施放法术后效果仍在，第一张随从支付 1 费时日志报附魔离场，第二张按 4 费支付。四种模式中至少 5 费的恶魔分别为 22、77、12、12 种，各有 5、31、3、3 种来自恶魔猎手以外的职业。 [迷时战刃卡面](https://hearthstone.blizzard.com/en-us/cards/120993) · [具名双语回放](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/kkyuhyomi-hold-production.json) · [四模式回放](../target/codex-firestone-continuation/actual-evidence/dec2-current-hold/eternal-hold-production.json)

Firestone 19.5.8 的迷时战刃模块在 `main.js` 第 135246 行，详情和来源猜测共用第 113108 行的过去系列筛选。四种模式和 11 个职业共 44 组均列 165 个卡号，也包含癫狂的游客。比 HearthMate 多出的 16 个卡号中，13 个已有 258741 标准同名核心版，按 Q26 排除。另三个时光之穴重印与 HearthMate 所列牌名相同，分别对应 `AT_021`、`CFM_750`、`CFM_039`。现版原片确证游客，13 张旧版的资格仍沿用既有裁定。 [Q26 裁定](card-support-questions.md#q26-过去系列的随机生成是否排除当前标准里有同名牌的旧版本) · [逐卡差集](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/glaive-pool-comparison.json)

另用 258741 双语生产解析器复跑一份 255790 的标准镜像原局。原始日志第 1734 和 1787 行分别将两个布洛克斯加实体从牌库移到暂存区。以这一标签顺序和上面的 37.2 公开牌表重建开局，双语条件查询从列出布洛克斯加改为已满足，原始牌表仍记一张、当前剩余为零。洗入传送门法术后仍满足。 [开局离库和无随从条件回执](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/broxigar-hold-condition.json)

同日一份标准恶魔猎手牌表包含永时坚垒和多张随从。该材料没有给出地标启动时的剩余牌库和费用。帖子同时指出魂狱破坏者 `JAIL_734` 的嘲讽变化。36.2.2 公告曾添加嘲讽。255790、256589 的机制列表带 `TAUNT`，两版英文卡文均未写出嘲讽。258741 的原始 CardDefs 和中英文卡库均无此标签。已复核 37.2 标准与狂野的普通随从候选仍包含这张牌，按嘲讽筛选会排除它。普通和地下竞技场的赛季候选池都没有它。 [玩家牌表和截图](https://www.reddit.com/r/hearthstone/comments/1yac31l/did_blizzard_seriously_forget_they_buffed/) · [暴雪 36.2.2 公告](https://hearthstone.blizzard.com/en-gb/news/24293284) · [当前 CardDefs](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef) · [逐版卡数据](../target/codex-firestone-continuation/actual-evidence/dec2-current-hold/hellraiser-and-hold-card-data.json)

## 竞技场选秀里两张空中悍匪的高亮

选秀原先把普通海盗列表直接拿来标记伙伴，漏掉了战吼排除来源自身这一步。已选和候选各有一张空中悍匪时，原版与核心版的四种组合都会提示“可随机生成”。Firestone 19.3.2 在 `main.js` 第 528249 行把两版接入同一生成函数，第 2463 行按根卡号排除来源。HearthMate 的选秀现与对战详情共用同一条排除规则。

使用随包卡库 256589 和 Windows 发布库，以已选牌和当轮三选一为输入，核对了悬浮层收到的每一行。海盗池原有 40 项，排除空中悍匪后剩 39 项。原版与核心版同版、跨版均无直接或随机生成标记；粗暴的猢狲在已选区和候选区两种摆法下均保留随机生成提示；火球术均无提示。这次核对覆盖本机选秀数据投影，核心版的原局取证仍在逐卡清单中。

## 机械侏儒向导锻造前后的发现归属

本机 11 月 15 日开局的日志里，同一个实体 8 先后用了两个卡号。第 381646、381663 行记录它在手中锻造，从原版 `TTN_076` 变为已锻造的 `TTN_076t`。第 386793 行才打出随从。第 386875–386878 行将飞车劫掠、神圣新星和夜影花茶列为它的三个选项。第 386972 行选中神圣新星（实体 169），第 387008、387014 行记录其费用由 3 降到 0 并进入手牌。此次发现归到已锻造版本。未锻造直接上场并选中耐普图隆的指令的竞技场原局见[两个版本的发现结果](#竞技场中的秘法宝典机械侏儒向导和象牙城堡)。

另有一局牧师录像，16:18 手牌可见 4 费机械侏儒向导，16:24 它离手上场。随后展示精神灼烧、暗弦术：改和暗中生长。16:36 手牌最右侧出现绿色 0 费的精神灼烧，选择时牌面为 1 费。此处记录所选法术及实际手牌费用，未从这段画面读到打出时的完整卡文，原版一行继续待证。[玩家录像 16:18](https://www.youtube.com/watch?v=x_jCBgI_Luo&t=978s)

同一日志第 319326–319367 行也出现过核心版空中悍匪。钩手拖曳提供三个选项，玩家选了实体 115；空中悍匪是未选的实体 114。这段只能证明它进过其他卡的候选池。日志文件为 `Hearthstone_2026_11_15_21_48_25/Power.log`。

## 法术法的连续发现和地标重开

录像发表于 2026 年 1 月 4 日，作者列出了迅猛龙年标准套牌，牌表全为法术和地标。候选数取自 11 月 30 日 Windows 发布构建的核心库，按随包卡库 256589 查询法师。录像对应当时的标准轮换。[原局及牌表](https://www.bilibili.com/video/BV14GizB5Exi/)

| 来源 | 对局里选了什么，去了哪里 | 当前标准 / 狂野候选 |
|---|---|---|
| 找不同 | 1:32 打出。1:35 第一次选中 3 费 1/4 永恒雏龙并召唤；1:38 再次发现，选中 3 费 2/3 恋旧的新生，随后两只都在场。狂野池收录 3 费原卡，排除 1 费微缩版。[两次选牌](https://www.bilibili.com/video/BV14GizB5Exi/?t=92) | 66 / 390。标准含永恒雏龙；狂野含两张。 |
| 潮汐之池 | 4:33 打出 3 耐久地标，4:36 首次选中寻物解谜。施法重开后，5:04 第二次选中远古雕文；用雕文发现并打出 0 费寒冰箭后，5:59 第三次选中生命火花，地标耗尽。寒冰箭归入雕文的发现。[第一次](https://www.bilibili.com/video/BV14GizB5Exi/?t=273) · [第二次](https://www.bilibili.com/video/BV14GizB5Exi/?t=302) · [第三次](https://www.bilibili.com/video/BV14GizB5Exi/?t=356) | 36 / 140。标准含生命火花；狂野三张均有。 |
| 袖珍次元 | 17:30 打出 4 费法术。17:34、17:40、17:47 依次选中超级新星、寻物解谜、镜像维度。第二轮的护盾充能器由任务武器自动施放，玩家拿进手的是寻物解谜。[连续发现与手牌](https://www.bilibili.com/video/BV14GizB5Exi/?t=1050) | 56 / 218。标准含镜像维度；狂野三张均有。 |

Firestone 19.3.2 主包第 528914、530376、525528 行的职业筛选依次限制为 3 费随从、至多 3 费法术、法术。另有萨满玩家贴出第七回合用闪电反射选中立体书的原局链接。回放服务本次返回 HTTP 403，该局选中立体书的画面仍待核对。另两局已记录[闪电反射的两次发现](#闪电反射的两次发现)。[当事人的第七回合记录](https://us.forums.blizzard.com/en/hearthstone/t/conductivity-didnt-work/142675)

## 一件不留的双召唤和三纪暴龙的组件效果

标准潜行者在 1:57 将减至 0 费的「一件不留」从手中打出。1:58 时场上原有四只随从，右侧出现两道召唤动画。1:59 两张牌都已入场，依次是 4/5 嘲讽亡语「幻影绿翼龙」和 4/4「滑雪高手」。后续出现的火凤另算。当前随包卡库中两只随从的费用都是 4；滑雪高手是死亡骑士牌，符合这张潜行者法术可从其他职业召唤随从的规则。[标准原局 1:57](https://www.bilibili.com/video/BV1mRavz5ExN/?t=117) · [暴雪卡文](https://hearthstone.blizzard.com/en-gb/cards/104864-everything-must-go/)

11 月 26 日 19:21 会话的第 4 局是标准排位。Power.log 第 63518–63546 行记录的实体 97 显示卡号 END_015，同时有僵尸兽标记、名称覆盖及两个组件编号 72248、121157，分别对应翡翠天爪枭和三纪暴龙。它出场时生成的手牌 113 后来亮明为凯恩·血蹄，实际为 4 费，印刷费用为 6。实体 97 进入墓地后，亡语又生成手牌 163，后来亮明为迅猛龙巢护工，实际为 0 费，印刷费用为 1。两个减费附魔 GBL_002e 分别挂到 113 和 163，创建者都是 97。可在第 63633、65772、65817、68910、68939、69117、69156 行交叉核对。本局确认了组件触发及费用下限。原卡单独出牌的亡语已有[标准天梯录像](#三纪暴龙原卡生成的长颈龙蛋)。 原生核心回放里，63660 至 65771 行的手牌 113 和 68960 至 69116 行的手牌 163 在亮明前均显示来源三纪暴龙、类型随从、减 2 费；两次各有 137 张候选，其中都含后来实际亮明的牌。这里核对的是候选查询与手牌数据，画面还需在游戏内验收。

同一会话另有两张待查牌只出现在选项中。第 5 局通缉海报给出永世巫师，玩家选了兽语者塔卡（86818–86822、86952–86953 行）。第 10 局洞见之子给出地窟地图，玩家选了死灵殡葬师（193271–193275、193386–193387 行）。这两局均未触发待查牌本身的效果。

## 跟随足迹第二次发现的来源和手牌悬浮窗

11 月 1 日狂野对局，玩家 2 的英雄是牧师。对手打出「跟随足迹」拿到「小个子法师」，同一回合打出小个子法师，又发现了一张牌。第 64554 行把新手牌 366 的显示创建者写成随从 357。旧版因此把发现归给小个子法师，候选为空。第 64609–64610 行的玩家附魔同时给出手牌实体 366 和法术编号 127041，先前的附魔 360 也能追到原法术实体 155。现在凭这些记录把来源显示为「跟随足迹」。单独看到随从创建了手牌时，仍需等这些信息到齐。

在这局的狂野牧师条件下，Firestone 的 33 个卡号含三个重复印刷版本，分别是狼人渗透者、荆棘谷猛虎和飞火流星·芬杰。HearthMate 显示 30 种不同的潜行随从，与 Firestone 逐名相同。悬停该手牌时，两张已知未选牌「荆棘帮小偷」和「鬼祟恶魔」单列，另一组先显示 9 张候选预览，按住展开键可滚动查看全部 30 张。1920×1080 和 1366×768 两种窗口尺寸均逐张核对了这两组的 32 个卡面。原局没有公开手牌 366 的名字。

对手出牌记录也能看到这次发现。旧版点击「小个子法师」只有随从本身；现在同一次出牌结算后，从第 64795 行的画面点击该行，可以看到这次没选的两张，以及由「跟随足迹」赋予的 30 种候选。原局的「实际选中」保持为空。另用受控场景核对了手牌后来亮明和下一张同名随从正常打出两种情况，只有前一种给对应的出牌补上实选卡名。两种窗口尺寸的回放与原生冒烟回执均留存维护者本机归档。

12 月 1 日补查两种日志顺序。若对手选中的随从在弃牌或从手牌进入战场时才首次公开，记牌器现在能把牌名补进原随从那次出牌的「实际选中」。若手牌仍在手中，后续创建者指向另一实体，原出牌的实选牌、未选项和候选池同步撤回。用同一个手牌实体分别重建了公开上场、公开弃牌、亮牌后更正创建者三种记录。该回归没有给原局的暗牌 366 指定名字。

点开已使用的小个子法师时，此前同名随从通过「跟随足迹」发现过的牌也能回看。之前这行只读取最近一次出牌，第二张小个子法师正常上场后，第一次的结果就消失了。用 11 月 1 日狂野原局回放至 64795 行，发布库返回两张未选牌（荆棘帮小偷、鬼祟恶魔）和 30 种潜行随从候选。随后在样例里追加另一实体的小个子法师普通出牌。同一个详情窗口将两张未选卡图移到「此前打出时，跟随足迹没选的牌」，最新一次没有额外候选。两张中文卡图在 1366×768 视口中分别显示为 190×288、190×287。原局的实选牌仍未公开。另一个专门重建手牌亮明的样例中，已经公开的实选牌移到此前的实选分组，未收录的未选卡保留一个未知卡位。该历史行为已在打包前端核实；第二次普通出牌为追加的验证场景。

另有一段潜行者录像公开了法术本身的首次选择。18:37 打出「跟随足迹」，18:38 出现飞火流星·芬杰、时光之末的阴影、间谍女郎，18:41 选中间谍女郎。回合结束时她仍在手中，因此这段录像只补强了法术本身的记录，这局没有触发随从附魔。[公开对局 18:37 起](https://www.youtube.com/watch?v=PYu0rNY53fE&t=1117s)

竞技场另有一次完整连锁。4:27 潜行者施放「跟随足迹」，第一组是军情七处杀手、时光之末的阴影和狡诈的郊狼。4:32 选中的军情七处杀手（`CAP_000`）在手里亮明，4:33 打上场。4:35 第二组是时光之末的阴影、军情七处补给官和原始剑齿豹。4:38–4:40 玩家从手里打出刚选的军情七处补给官（`CAP_003`），4:41 再次出现三个潜行随从。第二次发现来自杀手身上的限时效果；杀手本身的卡文只在友方潜行随从攻击时加身材。录像给出了实选牌名，狂野牧师原始日志提供了对手视角的实体和创建者。两份证据来自不同对局。[竞技场录像 4:27 起](https://www.youtube.com/watch?v=i0xHJ2Y4Vts&t=267s)

同局三轮合计九个选项、六个不同牌名。第三组为狡诈的郊狼、马迪亚斯·肖尔、时光之末的阴影。按暴雪 36.4 公布的六个系列，筛 250339 收藏卡表中潜行者可用且带潜行标签的随从，得到九个卡号，包含录像中的六种。另三张是 `CATA_158`、`TIME_710`、`TLC_522`；这段录像没有展示这三张，也无法据此认定服务端一定允许生成。用随包的 37.0 轮换查询同职业的跟随足迹附魔，普通和地下竞技场各给出 11 张，录像中只有时光之末的阴影和狡诈的郊狼还在池里。旧录像里的军情七处杀手、军情七处补给官、马迪亚斯·肖尔和原始剑齿豹都是当季真实选项。复查这局时须保留三次发现各自公开的牌面。[第三次发现](https://www.youtube.com/watch?v=i0xHJ2Y4Vts&t=281s) · [36.4 轮换](https://hearthstone.blizzard.com/en-us/news/24293283/364-patch-notes) · [250339 收藏卡表](https://api.hearthstonejson.com/v1/250339/enUS/cards.collectible.json) · [37.0 轮换](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes)

## 本回合打出发现牌后的下一组候选

| 来源 | 对局中能直接看到的结果 | 与当前卡池的核对 |
|---|---|---|
| 大主教哈塔鲁 | 法师打出哈塔鲁。11.5 秒从第一组发现中选择 2 费虚空经文，12.5 秒手中显示 1 费，13 秒打出。虚空经文自己也会发现并施放法术，所以取证只把第一组归入哈塔鲁的战吼。[出牌与选择](https://www.bilibili.com/video/BV1WyD3YgEWR/?p=5&t=8) | 256589 的法师狂野与两种竞技场基线均含虚空经文。两端所有 44 组输入按牌名一致。录像未标明排位或竞技场。 |
| 燃魂者瓦利亚 | 普通冒险夜之魇，先打出瓦利亚，友方亡灵在 17–20 秒的攻击中阵亡。24 秒敌方英雄剩 28 血，原有的腐烂通灵师右边新增 2 费暗影之握（OG_104）。[死亡与入手](https://www.youtube.com/watch?v=J5WOAhVHvac&t=17s) | 当前两端的牧师狂野池均含暗影之握。标准和两个竞技场基线均没有这张旧牌。四个赛制共 44 组按牌名一致。 |
| 跟随足迹的附魔（CAP_002e） | 11 月 1 日本机对局中，64293 行起附魔 360 挂到手牌 357。357 打出时揭示为小个子法师。下一次发现中，未选的鬼祟恶魔 364 和荆棘帮小偷 365 公开，64551 行所选的 366 进入对手手牌。玩家附魔 369 同时指向 366 和跟随足迹的卡库编号 127041。此局在 65865 行结束，366 的身份一直未公开。 | 第 35857 行确认对手英雄是牧师（HERO_09a）。两张公开的潜行随从均在两端的狂野牧师候选中。这一项留下选项证据，未计入具名产物的 233 个来源。Firestone 追溯创建实体的实现在 `main.js` 第 59087–59145 行。 |

手中获得一次限时发现后，悬停这张牌会在它自己的卡池前显示本回合额外可发现的整卡候选。按附魔区分哈塔鲁的减 1 费法术、闪电反射的自然法术、跟随足迹的潜行随从、训练课程的嘲讽随从、导师火心的至少 1 费法术。只认本回合在手的那一张和仍在场的效果。导师火心的附魔挂在玩家身上，用脚本字段指定手牌实体。仅有创建者、同名牌或训练课程的成就附魔均不足以给卡牌加上这个提示。

导师火心的标准原局开局将双方都写作未知玩家。两次换牌的初始选项分别属于玩家 1、2，客户端提交结果时为同一选择编号给出各自的战网名。旧解析把萨满的回合算给对手。修复后，原局 6189 行的闪电箭（实体 132）和 6390 行的衰变飞弹（137）分别显示 40 张当前基线候选；6324、6726 行它们各自离手后清除。衰变飞弹本身的变形候选单独保留。[留牌归属](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/88998_async_player_name.power.log#L419-L446) · [发现和附魔实体](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/88998_async_player_name.power.log#L6130-L6390)

打包界面在 1920×1080 深色和 1366×768 浅色下均随上述四个原局时刻刷新。闪电箭显示 40 张额外候选；衰变飞弹先显示这 40 张，再显示它自己的 301 张变形候选。两张牌打出后，对应的限时网格都消失。原始对拍与冒烟回执留存维护者本机归档。

## 烈焰猛兽和玛鲁特的生成结果

- **烈焰猛兽（TTN_716）**。2023 年 7 月的客户端出场演示中，6 费烈焰猛兽进场并完成战吼。第 7 秒，手牌最右侧新增两张绿色 0 费牌。第 9 和 13 秒分别放大了酷冰机器人（TTN_077）和崇高的迷你机（TTN_852）。两张牌的卡库费用都是 2，均具有磁力。录像没有给出天梯或竞技场标记。[战吼与两张 0 费牌](https://www.youtube.com/watch?v=xcqukb25gwA&t=7s)
- **玛鲁特·缚石（DEEP_037）**。战士对旅店老板的录像在第 46 秒同时显示发现选项欧泽鲁克、始生保护者和潮汐亡魂。第 50 秒新上场的是 5/8 潮汐亡魂，原先的 10/12 同名随从仍在场。手牌由 8 张变为 10 张，最右两张是始生保护者、欧泽鲁克。该录像证明三个元素的去向。256589 英文卡文写明起始牌组无重复，录像单独无法判定该条件的检查时机。 [选择与结算](https://www.youtube.com/watch?v=A0ejLokgJkg&t=45s)

29.2.2 公告将玛鲁特的条件改为起始牌组无重复，258741 沿用该条件。修前绑定重复起始牌组仍能打开元素候选。修后按能确认的起始牌表判断，抽走开局重复牌后仍隐藏预测，开局无重复后洗入同名牌仍可查候选。起始牌表未知时仍显示可能的元素，世界之柱碎片 `DEEP_999t3` 继续按自身无条件牌文显示。258741 双语双方四模式共 48 组生产查询通过，允许生成时法师的标准池有 32 张、狂野 154 张、普通与地下各 35 张。现版战吼逐局证据仍待补录。 [29.2.2 官方改动](https://hearthstone.blizzard.com/en-gb/news/24087317/29-2-2-patch-notes/) · [修前回归](../target/codex-firestone-continuation/actual-evidence/dec3-maruutt-deck/before.log) · [生产查询](../target/codex-firestone-continuation/actual-evidence/dec3-maruutt-deck/production-query.json) · [起始牌组回归](../crates/hm-core/tests/r12_start_deck.rs)

按本机 Firestone 和 HearthMate 的当前卡库重算，烈焰猛兽 11 职业 × 4 种赛制的候选卡号集合逐项一致。狂野 20 张，两个竞技场基线各 8 张，均包含录像中的两张，标准基线为空。玛鲁特的三个元素都在双方战士狂野池内。其已知的巨型随从差异另见本清单的巨型过滤记录。

对手手牌原本能列出减费角标，但大部分确认身份的牌仍显示印刷费用。现在，生成减 1、2、3 费的既有规则由手牌行和这次出牌或触发的卡图详情共用。牌面公开前仅记录能确认的减费，客户端明确给出实体费用时优先显示该值，嗜法者和巨型剧斗送给另一方的牌单独保留。宿主重建烈焰猛兽后，两张机械各显示 0，只有第二个实体收到新费用 4 时才改为 4；两张历史卡图都保留“生成时减 2 费”。1920×1080、1366×768 的实际界面均通过出牌行点击显示了这两张卡图。玛鲁特的对手视角重建在两张手牌揭示前只给出一个已召唤随从，揭示后另外列出两张入手牌。

两个新来源计入有具名结算的 231 个，剩余 114 个。当前补丁的两端同屏实战另待验收。

### 红龙女王按出牌时的牌库判断

258741 的红龙女王阿莱克丝塔萨 `DRG_089`（DBF 55441）在出牌时检查牌库。如果无重复牌，随机获得两条其他龙。修前牌库中已有确认的重复牌，详情仍显示候选。修后，双方的可靠牌库或已公开的同名实体可证实条件不成立。抽走重复牌后预览恢复，之后新洗入的重复牌不会改变对手先前出牌时的详情。模型的剩余张数与已观测张数冲突时，保留可能的龙，直到有明确重复的公开实体。已有的起始牌组分组筛选继续应用。 [当前官方牌面](https://hearthstone.blizzard.com/en-us/cards/55441-dragonqueen-alexstrasza) · [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-dragonqueen/before.log) · [牌库张数冲突回执](../target/codex-firestone-continuation/actual-evidence/dec3-dragonqueen/observed-count-before.log) · [受控回归](../crates/hm-core/tests/dynamic_related.rs)

258741 双语、双方、四模式共 48 组生产查询通过。确认无重复的测试牌库中，标准有 83 张龙，狂野 216 张，普通与地下各 58 张，均排除来源自己。现版实盘仍待补录。 [双语逐模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-dragonqueen/production-query-final.json)

## 巨型剧斗给施法者的耐普图隆

狂野战士在 1:34 手牌有 3 费巨型剧斗。1:36 法术离手，法力变为 0/3，1:38 新入手的猎潮者耐普图隆显示绿色 8 费，卡库费用为 10。对手的手牌数量增加一张，牌面在这段录像中不可见。[MarkMcKz 第一局狂野战士，1:34 起](https://www.youtube.com/watch?v=dMVz1ZF7nyQ&t=94s)

对照本机 Firestone 19.3.2 和当前 HearthMate，11 个职业、四种赛制的 44 组候选集合逐项相同。每职业的标准候选有 11 张，狂野有 24 张，耐普图隆在狂野池内。两个竞技场基线返回空集合。累计 229/345 个来源取得本卡号的具名结算证据。

复现时，对手施放这张牌，记牌器已经记录减 2 费，手牌行却仍显示 10 费。修复后，该实体揭示为猎潮者耐普图隆时显示 8 费。若客户端随后报告 5 费，手牌行随即显示 5。点击这次出牌，施法者所得卡图标注“生成时减 2 费”，送给另一方的牌单列。归属回归用例给两个独立实体指定同名牌，验证界面只给施法者的一张标注减费。两种窗口尺寸均通过，分别为 1920×1080 和 1366×768。原局录像只用来认定施法者一侧的牌。

## 凶险梦魇的两个抉择分支

地下竞技场原始日志中，手牌实体 14 是凶险梦魇，15 是群伤分支「噩梦爆发」，16 是增益分支「动荡能量」。第 4217 行客户端暂时禁止使用增益分支。到第 6741 行，实体 10 成为增益分支的合法目标。第 6742、6743 行的双方英雄均被拒绝。群伤分支全程没有指定目标。[不可用的分支](../fixtures/golden/power/real-arena-underground-2026-09-10/input.log#L4217) · [逐个目标的判定](../fixtures/golden/power/real-arena-underground-2026-09-10/input.log#L6738)

原局实体 10 是晦鳞巢母。保留该局行动顺序、分支、伤害与目标行，仅将这只随从替换为纳迦侍从，分别在第 4217 和 6743 行查询。前一刻四个悬停入口均未标出协同。后一刻悬停凶险梦魇，牌面旁显示「动荡能量」卡图，场上的侍从使用次级描边；悬停「动荡能量」时侍从使用主描边；悬停群伤分支时侍从无描边；反向悬停侍从只标出手里的凶险梦魇。1920×1080 和 1366×768 的页面均加载出相同的分支卡图。另用两个同名实体核对了健康、受伤和刷新选项后的结果。

该场原局没有纳迦侍从，仍缺它实际抽牌及与 Firestone 同屏的记录。

## 空中悍匪第一回合给的海盗

Christian 在巨龙年的标准战士对局使用了两张原版空中悍匪。作者公开的套牌码中，两张卡的编号为 55005（`DRG_024`）。录像 00:13 的回合抽牌是恐怖海盗，它已经在手里。00:14 支付 1 费打出空中悍匪，00:17 手牌最右侧多出一张 6 费的被诅咒的海盗（`GIL_557`）。此时套牌仍剩 25 张。按先后顺序可以区分正常抽牌和战吼生成。[抽牌及出牌](https://www.youtube.com/watch?v=Qvu8K1BK0Ng&t=12s) · [生成后的手牌](https://www.youtube.com/watch?v=Qvu8K1BK0Ng&t=17s)

本机 Firestone 的两版悍匪都使用第 528249 行的随机海盗函数。HearthMate 也为两版使用相同规则。每一端分别比较 11 个职业、四种赛制，原版与核心版的候选卡号逐一相同。两端按卡名比也相同。当前战士狂野池中 Firestone 列 129 个卡号，HearthMate 列 121 个，差额是八个已在池中的海盗重印卡号。被诅咒的海盗在双方当前狂野池内，已经退出本次比对所用的标准和竞技场参考池。核心版没有本卡号的原局记录。

用当前宿主按对手视角重建时，子实体尚未公开的阶段，出牌行的已知产物为空。公开后，这一行增加一张 6 费被诅咒的海盗。录像证明的是当年战士自己的手牌。

## 纳迦侍从的双向高亮和场上目标

「在你对本随从施放一个法术后，抽一张牌。」Firestone 第 93787、440816–440818 行在己方手牌和牌库中查询能指定友方角色或随从的法术。此前 HearthMate 从侍从能找到智慧圣契，从圣契却找不回侍从；原版标签还漏了神圣寿司卷。现在悬停圣契或寿司卷都能反向找到侍从。火球术、月火术、寒冰箭可以选它作目标，使用次级描边，能否抽牌还取决于结算。萎缩射线影响全场，悬停它不会把侍从标成指定目标。[玩家记录的寿司卷及圣契组合](https://www.reddit.com/r/wildhearthstone/comments/wv5sck)

同场多个侍从按实体判断。当一张有扰魔或禁止被法术指定时，另一张仍可高亮。免疫不妨碍友方指定。侍从沉默、休眠或濒死时移除其场上协同。普通法术的客户端目标列表会给出逐个目标的允许或拒绝；HearthMate 用这份结果覆盖同一次决定里的牌面推断。新选项包、战局状态变化和回滚均清掉上一次的结果。缺少目标行时，「暗言术：灭」和「暗言术：痛」使用侍从当前已知攻击力检查门槛。抉择分支和缺少客户端判定的其他限制仍见 `bug.md`。

回归检查覆盖同名双实体、双方阵营、免疫、扰魔、沉默、休眠、攻击力门槛、选项失效和反向悬停。用实际卡库驱动 1920×1080、1366×768 两种构建页面时，悬停侍从都标出智慧圣契、神圣寿司卷和火球术，只有火球术使用次级描边。反向悬停三种法术都只命中手牌中的侍从。本项尚缺当前客户端中实际施法、抽牌与两款记牌器同屏的记录。

## 光铸远征军与同批入手的纳迦侍从

Christian 的狂野圣骑士镜像在 32:29 悬停手牌区，游戏提示手里有六张牌。32:32 支付 7 费放下光铸远征军，原有手牌剩五张。32:38 五张新牌已在右侧排齐，分别为智慧圣契、纳迦侍从、萎缩射线、血色净化者、放克鱼人。按卡面可见的费用、牌名及原画逐张核对。光铸远征军的战吼要求牌库里没有中立牌，生成的是圣骑士牌，可以同时包含随从和法术。[出牌前后](https://www.youtube.com/watch?v=bkq0LJ87ArQ&t=1949s) · [五张新牌](https://www.youtube.com/watch?v=bkq0LJ87ArQ&t=1958s) · [暴雪卡文](https://hearthstone.blizzard.com/en-gb/cards/55067-lightforged-crusader/)

在 256589 版卡库中，Firestone 第 523342 行的生成函数与 HearthMate 比出的圣骑士牌名数分别为标准 96、狂野 449、普通及地下竞技场固定轮换各 84。五张录像产物都在当前狂野池。另用对手视角模拟身份逐张公开，在出牌行读到的五张结果与录像逐一对应。

纳迦侍从的卡文是「在你对本随从施放一个法术后，抽一张牌」。把同批五张牌放入我方手牌后，悬停纳迦侍从，当前宿主标出智慧圣契。智慧圣契可以指定它，萎缩射线作用于全场，无须选择它作目标，因此没有高亮。Firestone 源码第 93787 行选择己方手牌和牌库里能指定友方随从的法术。构建页面按 1920×1080、1366×768 两种尺寸重放这次悬停，两次均只有手牌实体 80「智慧圣契」描边。这段录像证明五张入手；悬停属于独立的受控场景。

## 超级新星的六张火焰法术

Chump 的法师对萨满录像 4:03 时有五张手牌和 7 点可用法力。支付 6 费打出手里的超级新星后，剩余 1 点法力，原来的四张手牌右侧新增六张，全部显示 1 费。从左到右为火球术、火焰试炼、地狱烈焰、炽热火炭、热浪来袭、火焰试炼。第 4 张可与炽热火炭的紫色卡画及下回合露出的牌名前缀对上。火焰试炼生成了两份，玩家当回合用掉一份，下一回合手里还有一份。下回合用牌前和用牌后，同一张法术先后可显示 0 费和 1 费。录像来自法师本人。[施放与生成](https://www.youtube.com/watch?v=Q82J_ekJvf8&t=243s) · [下回合手牌](https://www.youtube.com/watch?v=Q82J_ekJvf8&t=294s) · [火球术牌面与目标](https://www.youtube.com/watch?v=Q82J_ekJvf8&t=304s)

Firestone 主包第 529393 行按火焰法术筛选，允许跨职业。用 256589 卡库对照法师时，双方在标准、狂野、普通竞技场固定轮换、地下竞技场固定轮换分别有 36、112、26、26 个不同牌名。狂野原版输出 122 个卡号，同名版本合并后与 HearthMate 相同。

对手视角另用解析器重建。旧版能认出暗牌由超级新星生成且生成时为 1 费；一旦牌名公开，费用宝石却退回卡库印刷值，火球术变成 4，火焰试炼变成 7。现已修正先暗后明和入手时就公开两条路径。两份火焰试炼分别归到原出牌行，同名的原手牌仍单独计算。牌上另有公开 COST 时采用新值，仍保留生成时的 1 费。负例中显示创建者指向另一实体，该格的推断费用、类型和候选都已撤下。点击出牌行后，六张实际卡图各显示「生成时 1 费」，112 张狂野候选保留印刷费用。已在 1920×1080 和 1366×768 两种尺寸检查六张卡图载入、重复项、公开后的手牌费用和持续打开时的刷新。本项直接录像只计超级新星一个来源。

## 虚无行者发现的愤怒的女祭司

kolst 的猎人竞技场对局里，对手连续打出两张愤怒的女祭司。1:12:22 第一张的卡面下方标有「Created by Netherwalker」。1:13:17 第二张没有该标记，随后玩家也说明只有第一张来自发现。按 2021 年 4 月 24 日发布时的 79904 版卡库，虚无行者只有 `BT_321`，愤怒的女祭司只有 `BT_493`。[第一张女祭司的创建者](https://www.youtube.com/watch?v=8XYwgPzM5wI&t=4342s) · [第二张女祭司](https://www.youtube.com/watch?v=8XYwgPzM5wI&t=4397s) · [79904 版可收藏卡目录](https://api.hearthstonejson.com/v1/79904/enUS/cards.collectible.json)

在 256589 卡库下按恶魔猎手计算，两端逐牌名相同，标准有 25 种恶魔，狂野 96 种，两种竞技场固定轮换各 16 种。四组都有愤怒的女祭司。Firestone 使用同一函数处理两版虚无行者；按 11 个职业和 4 个赛制逐一比对，两版在每一端的结果也都相同。核心版另有地下竞技场的完整选牌和发现录像。

## 地下竞技场核心虚无行者的三个恶魔

Dreads 的地下竞技场录像里，2:41 牌组为 27/30，2:42 选中间的虚无行者，牌组增至 28/30。29:43 恶魔猎手打出这张 2 费 2/2，29:47 的三个选项从左到右是 8 费玛瑟里顿（未发售版）、9 费提克迪奥斯、4 费残次聒噪怪。29:54 左侧的玛瑟里顿进入手牌，29:56 仍在最右侧。[第 28 抓](https://www.youtube.com/watch?v=hUd5jGJSZYc&t=161s) · [打出来源](https://www.youtube.com/watch?v=hUd5jGJSZYc&t=1783s) · [三个选项](https://www.youtube.com/watch?v=hUd5jGJSZYc&t=1787s) · [实际入手](https://www.youtube.com/watch?v=hUd5jGJSZYc&t=1794s)

来源卡号由选牌和当季轮换共同判定。录像发布于 8 月 19 日，当季官方选牌系列包含核心，外域的灰烬不在其中，下一季从 8 月 25 日开始。同期可收藏卡库只有核心版 DBF 129167 和外域版 DBF 56985 两个虚无行者。因此第 28 抓可定位到核心版。录像本身没有显示服务器实体编号。[当季轮换](https://hearthstone.blizzard.com/en-us/news/24287396/36-0-patch-notes) · [下一季开始时间](https://hearthstone.blizzard.com/en-us/news/24293283/364-patch-notes) · [同期卡库](https://api.hearthstonejson.com/v1/248348/enUS/cards.collectible.json)

用 256589 卡库核对恶魔猎手的生产候选，狂野 96 张包括录像三张。标准 25 张、普通及地下竞技场的固定轮换各 16 张，三张里只保留提克迪奥斯。当季录像可以核实战吼与实际入手；复现当时的全部候选还需要使用当季轮换。

用相同的两张女祭司检验宿主时，第一张在手中公开，虚无行者的出牌详情随即显示她。第二张由牌库抽到且没有创建者。打出两张之后，出牌记录计数为 2，虚无行者的生成结果仍为 1。

## 苦工受伤和口袋发现

在 kolst 的猎人竞技场录像里，51:39 时手里有两张牌，法力为 10/10。51:40 苦工攻击敌方圣盾随从，自身从 2/3 变成 2/2。51:43 手里多了随心口袋，法力仍为 10/10。随后玩家花 1 费打出口袋，当时的三个 9 费选项为窜逃的黑翼龙、生命的缚誓者阿莱克丝塔萨和沉睡者伊瑟拉。52:17 可见伊瑟拉已在手中。逐卡表仅给苦工增加一个实战来源。[从苦工受伤看到口袋入手](https://www.youtube.com/watch?v=8XYwgPzM5wI&t=3098s) · [口袋的选项与选择结果](https://www.youtube.com/watch?v=8XYwgPzM5wI&t=3105s)

在独立的对手视角事件样本中，无面跟班召唤苦工，苦工受伤后给对手一张隐藏手牌。点击苦工的召唤行能查看随心口袋；点击口袋的出牌行能查看沉睡者伊瑟拉。若日志记录了口袋结算时剩余 9 费，当前狂野猎人样本另有 48 个 9 费候选。删去付款记录后，口袋行仍能展示已公开的伊瑟拉，候选池保持未知。已按 1920×1080、1366×768 两种尺寸点击这两行，并确认各自结果的中文卡图载入。错配创建者和拼装实体的对照样本均未显示误归属。

地下竞技场的原始日志另有拾荒清道夫发现违禁魔杖的例子。移除那次付款记录，保留手牌入手和随后公开牌面的事件，清道夫的详情仍能在揭示时显示魔杖。

我方手牌悬停现按口袋或清道夫那张实体的费用计算。将当前狂野猎人的输入代入 Firestone 第 527366 行清道夫函数和 HearthMate 后，剩 9、7、0、2 费时两端分别给出 48、106、11、369 个不同牌名，逐名一致。Firestone 会把付不起的费用折到 0 费，并且手牌预览一律扣法力。HearthMate 遇到无法支付或支付类型未知时收起预览；已知改用生命支付且生命足够时保留全部法力，10 费池有 41 个牌名。这项比较执行了清道夫的原函数，口袋的直接对照来自上面的猎人录像。

在 1920×1080 和 1366×768 的构建页面上回放宿主查询结果，悬停同一实体时验证了改费、改用生命、费用不足和变为免费。正常预览每组显示前九张，标题计入全池。最初缺图时验证了按名称与费用回退。补齐实际中文卡面后，两种尺寸中每组前九张均完成解码，沉睡者伊瑟拉的卡图宽 256 像素。

## 载货科多兽的三类发现选项

在 kolst 的贫瘠之地猎人竞技场录像中，23:36 从手里打出载货科多兽，23:38 到 23:39 可同时读到穆克拉、集群战术和瑞林的步枪。23:40 选中的步枪显示在屏幕右侧，随后进入手牌。[第三回合之后的科多兽战吼](https://www.youtube.com/watch?v=8XYwgPzM5wI&t=1414s)

Firestone 19.3.2 的 `pack-kodo.ts`（主包第 525132 行）检查野兽随从、奥秘法术或武器，再检查发现方的职业。HearthMate 保留整池的职业判断，在出牌详情里把已经算出的候选分成三组。这样别的职业有野兽或本职业武器、没有本职业奥秘时，奥秘组会为空；无需用猎人奥秘补位。256589 卡库下猎人各组如下。两端按牌名逐组一致。

| 猎人赛制 | 野兽 | 奥秘 | 武器 | 历史三选一中仍在该池的牌 |
| --- | ---: | ---: | ---: | --- |
| 标准 | 67 | 5 | 5 | 穆克拉 |
| 狂野 | 304 | 23 | 27 | 穆克拉、集群战术、瑞林的步枪 |
| 普通及地下竞技场固定轮换（各） | 58 | 6 | 6 | 穆克拉 |

在 1920 × 1080 和 1366 × 768 的已构建悬浮窗里，点击狂野对手的科多兽先显示这三组可能结果。通过公开出牌事件识别到瑞林的步枪后，同一弹窗最前方多出一张已揭示的中文武器卡图，原有三组仍在。

## 能提供树人的牌与场上已有的树人

Firestone 的树人选择器同时查看牌本身的 `isTreant` 以及关联卡号中是否有树人（主包第 440785–440787 行）。它用于空气栽培、生长古树及其古树生长分支、护园森灵、栽培、强力巨树格鲁、豆蔓疯长、快速成长英雄技能、破碎现实，共 9 个卡号。逐个核对后发现原工作树只有空气栽培、强力巨树格鲁和古树生长分支配置了树人高亮，三者都只检查本体。现已接齐九个入口，并依各自卡文接入树木学家、树语者和植被破碎机。

按 256589 卡库的树人关联、实际卡文和重印卡号核对了 38 个可收藏的树人来源版本。Firestone 的关联卡号能找出其中 33 个。另外五个是林地塑型者、核心版自然死亡和罪恶谋划、经典版丛林之魂和塞纳留斯。林地塑型者需要施放自然法术，女巫森林苹果和巴珊娜·符文图腾把树人给到手中，林木幼苗需要等到开花。基础版罪恶谋划可以召唤树人，灌注版只召唤古树。名单包括抉择、双生法术副本、腐蚀和碎裂形态。

悬停手里的树木学家时，己方场上存活、未休眠的树人能直接满足战吼，手中植树造林等来源显示间接高亮。休眠树人、对方树人、小树苗和已灌注的罪恶谋划都不会冒充当前条件。打出树木学家后，手中植树造林不再反向高亮它。选秀时已有的鲜血树人显示实线，可能提供树人的牌显示点线。两种分辨率均已核对正反向高亮及移开后的状态。

## 树木学家发现终极感染

树木学家此前只有一次无树人在场的竞技场战吼。Warshack 的渡鸦年标准录像中，24:53 友方场上已有树人，24:56 打出树木学家。24:59 三张发现选项从左到右是终极感染、自然印记、撕咬。25:13 手牌右端可见选中的 10 费终极感染。这一局补齐了有树人时的实际结算。[从树木学家上场看到选项和入手](https://www.youtube.com/watch?v=YAYpaHpKipM&t=1493s)

在 256589 卡库下，按德鲁伊逐牌名比较，标准 49 种、狂野 210 种、两种竞技场固定轮换各 42 种，两端各组均一致。录像的三张法术今天都在这次核算的狂野候选中。

## 流放牌的两端手牌与武器亡语

| 来源 | 原局里看到了什么 |
| --- | --- |
| 灾难之握 | 在传奇音乐节的标准预览对局里，武器只剩 1 点耐久。玩家打出最后一张手牌，再用武器攻击。5:05 武器消失，5:07 可以看清新手牌是滑翔。[亡语前后的空手与入手](https://www.youtube.com/watch?v=ay3-f8jTmm0&t=299s) |
| 被遗忘的费勒林 | Kibler 在 1:25 打出费勒林。1:29 手牌最左和最右各有一张 0 费火色魔印奔行者。接着他打出右边那张，左边那张仍在。一次战吼可以给两个同名结果。[战吼与两端手牌](https://www.youtube.com/watch?v=NUxgcXUY8i0&t=83s) |
| 失心流亡者 | 同一局 2:43 打出失心流亡者。之后火色魔印奔行者抽到复仇重击者。2:51 凶猛的外来者上场，流亡者随之给了幽灵视觉，2:53 在手牌右端可见。凶猛的外来者本身的流放效果让下一张流放牌减 1 费。[从奔行者的抽牌到流亡者的触发](https://www.youtube.com/watch?v=NUxgcXUY8i0&t=163s) |

按恶魔猎手逐一比较这三个生成来源，Firestone 主包对应行号为 516613、519867、532648。在 256589 卡库中，三者的标准池各有 9 个牌名，狂野各 31 个，普通与地下竞技场固定轮换各 8 个。四组的两端牌名完全一致。狂野下 Firestone 的 34 个卡号包含同名重印。滑翔在当前四组里只进狂野，火色魔印奔行者和幽灵视觉四组都有。

对手详情另外按两张手牌实体分别核过。只看到费勒林战吼时，点出牌行显示 31 种狂野候选。第一张奔行者公开后显示一张已揭示卡图，第二张也公开后，同一弹窗显示两张奔行者，两幅中文牌图均成功加载。此项使用受控日志和已构建的悬浮窗，在 1920 × 1080 和 1366 × 768 下各走了一遍。两端手牌在原局显示的 0 费是减费后的手牌费用，历史牌图展示印刷牌面。

失心流亡者、越线的游客、获救的流民现在会区分两类手牌。可直接打出的流放牌使用主要高亮，费勒林、灾难之握和伊利达雷研习能间接给流放牌，使用次要高亮。盲眼掠心者本身就有流放，优先显示直接配合。竞技场选秀也区分这两种关系，移开鼠标会清除高亮。已核对宿主返回和两种分辨率下的实线、点线显示。

二段跳和机器调酒师从牌库抽已有的流放牌。在对战里，只有确认牌库中还存在流放牌时，这两张才与失心流亡者、越线的游客、获救的流民形成间接高亮。已通过正反两向悬停和实际抽走最后一张目标的受控日志核对。选秀则查看已经选进卡组的牌，三个备选中未选的流放牌不会提前计入。两种分辨率的已构建界面均显示了抽牌的点线和中文原因。

## 塞泰克织巢者与复苏在同一回合的三张牌

Warshack 的狮鹫年标准牧师录像中，23:07 从手牌打出塞泰克织巢者。23:28 玩家拿起神圣惩击，对敌方随从造成伤害后，23:34 手牌右端多出暗中生长。23:35 复苏指定受伤的友方织巢者，随后展开三张发现选项。23:44 手牌右端依次出现灵魂之镜和倦怠光波。灵魂之镜在复苏的三选一画面里，倦怠光波来自织巢者的第二次触发。倦怠光波同时属于牧师和圣骑士。[织巢者上场](https://www.youtube.com/watch?v=cUQitc1UuiQ&t=1387s) · [两次施法及手牌变化](https://www.youtube.com/watch?v=cUQitc1UuiQ&t=1408s)

本机 Firestone 19.3.2 的 `sethekk-veilweaver.ts` 在解包主文件第 527522 行按「法术且有牧师职业」筛选。以 256589 卡库查询牧师，狂野下 Firestone 的 215 个卡号、HearthMate 的 205 个卡号均对应相同的 205 个牌名，包含暗中生长与倦怠光波。当前标准两端各 43 种，两种竞技场固定轮换各 39 种，这三组均不含上述两张。录像中的赛制和当前候选分别记录。

在构造的对手视角里，保留神圣惩击、复苏、织巢者各自的实体和触发。手牌未公开时，织巢者详情没有具名结果；两张产物各自公开后，触发记录列出暗中生长、倦怠光波。已知是天梯、尚未收到具体赛制时，也能记录已经公开的牌，等赛制到达再计算候选。此前在这段时间被公开并弃掉的牌会永久漏记。受控事件见 `crates/hm-core/tests/r12_rule_data.rs`。

在 1920 × 1080 和 1366 × 768 的已构建悬浮窗中点击对手的织巢者，赛制未到时能看到一张已公开的暗中生长。狂野赛制到达、第二张公开后，同一个弹窗显示两张已揭示卡图和 205 种候选。两张中文图均已实际解码，宽度各为 256 像素。

## 变形手牌公开离手时的记录

对手手牌受阿莱纳希、星辰排列或能量塑形师影响后，日志有时在从手牌移到墓地或场上的那一行才给出牌名。先前只有主动出牌和单独的揭示事件会回填变形来源。用阿莱纳希的两个已知结果构造弃牌和被效果拉上场，修正前点击对手的阿莱纳希得到空列表，修正后分别显示年兽（变形时 1 费）、邪鬼皇后（变形时 2 费）。两张都没有进入对手主动出牌统计。洗回牌库和匿名进墓的对照样本保持未知。

我方视角另走手牌卡行，用同一对变形结果核过两种日志写法。年兽显示 1 费、原费 10，邪鬼皇后显示 2 费、原费 8。随后年兽降到 0 费时仅这张手牌更新。以上是日志解析至面板数据的受控回归；原局画面见下文阿莱纳希条目。

## 终极索兰莉安在大师赛决胜局的法术

2021 年 5 月 8 日欧洲大师赛第一赛季第四周八强赛，Jarla 对 Zhym 的决胜局中，50:20 的出牌区显示终极索兰莉安，牌下还有由星术师索兰莉安生成的说明。沿同一段官方转播逐帧读取，50:24 是能量之泉，50:27 是套圈圈，50:29 是符文宝珠，50:35 是火球术，50:38 是克苏恩面具。后三张的伤害说明分别为 3、7、11，已计入终极索兰莉安的法术伤害。这里记录的是战吼直接施放的五张法术。[官方转播的连续片段](https://www.youtube.com/watch?v=44ic85PH008&t=3017s)

在游戏版本 256589 的狂野法师输入下，Firestone 和 HearthMate 的终极索兰莉安候选均有上述五种牌。当前标准中两端都保留符文宝珠和火球术的核心版，另外三张已不在两端的标准候选内。

## 许愿井、硬币和洛卡拉

在 Danehearth 的狂野潜行者录像中，11:26 打出许愿井，11:30 放大的是伪造的幸运币。结算后，手牌最右侧新增绿色 1 费的洛卡拉，11:49 可以读出卡名，12:00 可见她已上场。对游戏版本 256589 分别执行两端的狂野潜行者候选查询，均包含洛卡拉 `BAR_847`。Firestone 返回 536 个卡号，HearthMate 返回 511 个卡号，两端均对应相同的 511 个中文牌名。录像没有公开游戏实体号。[原局 11:26](https://www.youtube.com/watch?v=gQffIv3ON9Y&t=686s) · [洛卡拉在手 11:49](https://www.youtube.com/watch?v=gQffIv3ON9Y&t=709s)

游戏设计师确认伪造的幸运币与加里维克斯的幸运币均可触发许愿井。此前 HearthMate 只显示可能获得的传说随从和 1 费提示，缺少选牌和手牌协同。现在悬停许愿井或手里的硬币均可看到另一方。能给己方硬币的 31 张来源按间接协同处理。激活、囤积巨龙和贸易大王加里维克斯本体不触发；加里维克斯给对方的那张幸运币本身可以触发。[两种特殊硬币的设计师答复](https://www.reddit.com/r/hearthstone/comments/17kskq0/new_card_revealed_wishing_well/)

受控宿主输入核对了普通币、异画币、伪造币、加里维克斯的币和玉莲幸运币。许愿井从手牌进入战场后，反向高亮跟随同一实体，沉默和离场后解除。艾雅和黑掌的链镖也已接入产币来源。悬停邮箱舞者可同时看到三张受益牌，悬停受益牌也能找到它。伪造币能和艾雅联动，不能降低黑掌的链镖费用。[玩家对两种实际效果的记录](https://us.forums.blizzard.com/en/hearthstone/t/blackpaw-whip-does-not-interact-with-counterfeit-coin/163401)

竞技场在 1920 × 1080 和 1366 × 768 均用许愿井、艾雅、链镖作为同一组可选牌。五张产币来源显示虚线，四张无关牌无标记。伪造币对许愿井和艾雅显示实线，对链镖不亮。三个提示分别说明打出硬币触发、战吼升级、持币减费。反向聚焦及移开后清除也已核对。此项的游戏内双记牌器同屏仍待取证。

另在 1440 × 900 的对战悬浮层用正式宿主回包检查了七次手牌悬停。修正前，普通幸运币会把静态母卡中的囤积巨龙、邮箱舞者及场上两只玉莲帮荷官都涂成直接协同，即使巨龙只给对手硬币。现在以这枚在手幸运币的实际联动对象描边。许愿井已沉默或离场时，该场景仅剩手里的艾雅和链镖亮起。伪造币仍能点亮未沉默的许愿井和艾雅。

## 黑色沼泽卧底在同一局里的三次变形

Roffle 在 2023 年 9 月发布的幻变法师录像附有套牌码，第一局第 40 秒，黑色沼泽卧底出现在亡灵药剂师与暗金教炼金师之间。第 43 秒还是这一格，放大后可读到银色警卫（Argent Watchman）。亡灵药剂师打出后，变形牌成为最左一张，右邻仍是暗金教炼金师。第 52 秒它变成上古看守者（Ancient Watcher），第 56 秒悬停时游戏同时显示黑色沼泽卧底的附魔和法术伤害 +1。第 68 秒同一格变成侏儒变形师（Recombobulator），第 77 秒玩家放大该牌，第 81 秒用它的战吼指向场上的亡灵药剂师。这次场上变形归侏儒变形师。[原作者与牌表](https://www.youtube.com/watch?v=YahIzmoqnFY) · [起手及第一次变形](https://www.youtube.com/watch?v=YahIzmoqnFY&t=40s) · [上古看守者附魔](https://www.youtube.com/watch?v=YahIzmoqnFY&t=55s) · [侏儒变形师出牌](https://www.youtube.com/watch?v=YahIzmoqnFY&t=77s)

随包卡库 build 256589 的狂野候选共 625 张，含银色警卫（AT_109）、上古看守者（EX1_045）和侏儒变形师（GVG_108）。上古看守者另有同名版本，录像能确认牌名，无法区分两个卡号。当前标准和两种固定竞技场样本都没有这三个牌名。Firestone 19.3.2 解包第 515882–515894 行的悬停与手牌推断都按 2 费随从筛选。录像没有一次变回黑色沼泽卧底，关于能否变成自己的候选差异仍待验证。

将影片所示的三个牌名按顺序输入发布版核心，用受控事件模拟对手看不到新牌面的情况。每次附魔触发后，上一张已知牌名从手中清除；公开后才显示本次牌名。这三次悬停的下次变形候选均有 625 张。侏儒变形师打出后，手牌记录及下次变形候选一并消失。影片提供玩家自己的画面，对手视角的检查使用模拟事件。

## Firestone 19.5.6 的生成池变化

- 19.3.2 对照表覆盖 345 个卡号。19.5.6 主包 `main-45YYHKKB.js` 的 SHA-256 为 `c1673d26ba72fa0460fcd2bf0f1ef4e2d5ce24151df2e5ffa8ffd75bb53709bd`。逐一解析两版的卡号枚举、模块内常量和完整卡号数组，345 个卡号都落到原来的实现，合计 294 个独立模块。每个模块均执行了 `dynamicPool` 与 `guessInfo`，四赛制全量结果见[运行对照](#345-个来源的两版运行对照)。
- 七项未决差异的逐卡筛选在新版中仍能找到。擎天雷龙筛 5 费及以上嘲讽随从，阿莱纳希筛恶魔随从，玛润筛鱼人随从。三张卧底依次筛 3、2、4 费随从。公共筛选继续剔除来源本身和同根版本。奥术锁匠仍从当前英雄取职业，同时要求法术、奥秘、指定职业及该职业可发现。它们的实际结算疑点继续列在下节。
- 另有四个在旧包逐卡模块中未找到的生成池入口。克苏恩，帝国之眼（`BE_013`）列出愤怒、领域、凝视、仆从四项技能，分别为 `BE_013t1` 至 `BE_013t4`。HearthMate 已给本体接入这四项，使用「克苏恩技能」标题。随包关系数据还列出无面狂热者（`BE_013t5`），它是衍生随从，保留在关联牌中。对我方手牌实体和对手侧无实体卡牌详情分别查询，两次都得到同一个技能标题和四项不可收藏技能，静态衍生牌关系也都保留。该检查使用构造的对局状态。
- 37.2 的五张活动牌已在 Firestone 19.5.6 中英文参考库按卡号和 DBF ID 对齐。北京时间 12 月 1 日晚复查，本机最新日志仍为 `37.0.0.0 / Data 37003`，该次启动未记录对局。HearthstoneJSON `latest` 英文全量的 ETag 和大小仍与已核对的固定版 256589 一致。国服定于 12 月 2 日上线 37.2，亚煞极之战活动同日起开放前三张卡的领取。 [HearthstoneJSON 版本入口](https://hearthstonejson.com/) · [国服 37.2 活动公告](https://hs.blizzard.cn/news/24316976/index.html)

| 37.2 活动牌 | 核对与接续验收 |
| --- | --- |
| `BE_EVENT_106` 奥术封印，DBF 132663 | 提供 `BE_013t1`–`t4` 四项技能目录与同侧已知 `BE_013` 的牌库高亮。可靠的实际技能结算可确认克苏恩在起始牌组。当前牌库仍需独立的在库实体。 [后端回归和待采样本](#奥术封印的起始牌组证据) |
| `BE_EVENT_107` 帝国余孽，DBF 132533 | 同一技能目录。实盘需求为一局至少 3 护甲的选择、扣除与触发，加一局护甲不足的负例。 |
| `BE_EVENT_108` 上古之神的低语，DBF 132536 | 19.5.6 的高亮范围已核实为我方手牌和牌库中的 `BE_009`、`BE_013`、`BE_017`、`BE_784`。需等运行卡库可载入，复验四位古神收到减费的证据。 |
| `BE_EVENT_104` 最初的被腐蚀者，DBF 132666 | Firestone 的生成池和手牌推断入口以 `CORRUPTED` 筛往期。直接执行 19.5.6 的两端入口，四种模式各核三种职业，原始参考库均为空。仅补入 256589 的 35 条精确腐蚀标签后仍为空，该来源不在允许不可收藏卡面的名单中。HearthMate 的受控回放能按来源实体在四种模式中显示当次公开的不可收藏形态。完整名单需要公开选择事件核对，国服冬幕节活动 12 月 23 日开始。 |
| `BE_EVENT_105` 堕落的霍鲁萨斯，DBF 132665 | 高亮范围同 `BE_EVENT_108`。对局里确认控制者打出符合条件的古神后，详情显示条件已满足。当前转轮的实战结算待核。国服新年活动 12 月 30 日开始。 |

37.2 公告的竞技场改动是黑暗帝国系列的选秀出现频率恢复到其他系列的水平。候选池还需与实际版本及当季名单核对，其中普通与地下模式分开验收。 [暴雪 37.2 竞技场说明](https://hearthstone.blizzard.com/en-us/news/24316976/)

## 黑暗帝国的四张上古之神构筑限制

暴雪的扩展包公告规定，一副套牌只能携带四张新古神中的一张。258741 的四张可收藏 `OLD_GOD=1` 牌分别为 `BE_009`／132547、`BE_013`／132339、`BE_017`／128389、`BE_784`／131851。乐队经理的备牌遵循所在套牌的组卡规则，因此与主牌合计。狂野中的旧版上古之神沿用各自的组卡规则。 [扩展包公告](https://hearthstone.blizzard.com/en-us/news/24304163/reign-of-the-black-empire-is-now-live) · [乐队经理官方规则](https://hearthstone.blizzard.com/en-us/news/23921496) · [258741 卡表核验](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carddefs-258741.json)

12 月 2 日有玩家报告标准收藏页面里的星界尤格-萨隆显示「Banned」，同一帖子也报告对手在标准打出该牌。11 月一份报告的发帖者确认换到未携带另一张新古神的套牌后可以加入尤格。组卡限制仍按上述官方公告执行。 [12 月玩家报告](https://us.forums.blizzard.com/en/hearthstone/t/yogg-mastermind-is-banned-but-played-by-others/168876) · [11 月玩家复核](https://us.forums.blizzard.com/en/hearthstone/t/did-they-accidentally-ban-yog-in-standard/168015)

修前中英文标准、狂野对四张牌的 24 个无序组合均允许添加。修后使用同版双语卡库验证 48 组有序主牌添加和 72 组狂野主牌至备牌、备牌至主牌、备牌至备牌的方向。第二种新古神被拒绝，重复的同一张沿用传说牌份数提示。导入含冲突的牌表仍可编辑、保存草稿码和删除单牌，具体原因随草稿更新。 [修前](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/before.json) · [修后](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/after.json) · [组卡器全量回归](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/builder-full.log)

Chromium 使用开发版页面和模拟宿主回包，中英文各核对标准拒绝加牌、狂野导入的草稿提示、三张备牌齐全时的分组冲突、编码保留备牌和删牌后清除提示。`hm-contract` 的 132 项和 `hm-ui` 的 915 项单元测试、两包严格 Clippy 均通过。 [中文浏览器](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-full-band-zh-CN.json) · [英文浏览器](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-full-band-en-US.json)

Gemini 4 Carbon (High) 已完成组卡方案咨询。12 月 3 日使用本机 Antigravity CLI 提交实际的前端状态和双语文案差异。指定模型完成会话连通测试。七分钟的状态审阅及文案审阅均超时，状态进一步拆成主牌警告、备牌组警告和拒绝加牌三段后仍超时。组卡器前端终审继续待回执。最新 Chromium 开发页中英文各通过五项组卡验证，包含标准拒绝第二张古神、狂野主牌与三张完整备牌的规则提示、保留备牌编码及移除一张古神后清除提示。 [方案咨询](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-consult-approved.log) · [主牌警告终审请求](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-dec3-state-validation.log) · [备牌组终审请求](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-dec3-state-sideboard.log) · [拒绝加牌终审请求](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-dec3-state-reject.log) · [双语文案终审请求](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-dec3-warnings.log) · [中文开发页](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-current-zh-CN.json) · [英文开发页](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-current-en-US.json)

随后在同一指定模型上提交两轮实际前端及双语文案终审，分别给出十五分钟和六分钟。两轮都完成连通回执，审阅均超时，终审仍开放。 [合并终审日志](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-long-final.log) · [按界面行为核对的终审日志](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-contract-review-normal.log)

另从本机 CLI 确认 ACP 支持 Plan 模式和独立的推理档位。本次选择同一个 `gemini-4-carbon-high`、`thought_level=high` 和 `mode=plan`，取得连通回执。七分钟审阅超时前未收到结论。 [Plan 模式终审日志](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-plan-mode.log)

本机直接输出模式返回了独立连通测试。随后的结构化终审完成初始化，退出码为 3。普通终端终审的初始化事件确认选用 `gemini-4-carbon-high`，终端回执状态为 `ERROR`，诊断为超时。流式会话也确认同一模型并完成首轮握手，提交实际差异后超时。随后按题目和咨询时间接回原方案会话，CLI 确认了原会话及同一指定模型，复送实际前端差异又超时。组卡器前端终审仍待结论。提交的七段前端差异和两段双语文案与工作区吻合。 [直接输出回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-direct-neutral.json) · [结构化审阅回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-structured-review.json) · [普通终端审阅回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-plain-review.json) · [流式会话回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-stream-review.json) · [接回原咨询会话的回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-resumed-consult-review.json) · [工作区差异核对](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/current-review-hunks.json)

12 月 3 日复查本机 Antigravity，正常登录环境能查询用量。交互命令显示 Gemini 4 Carbon (High)，启动停在首次配色配置，随后退出。组卡器的实际前端差异仍待终审结论。 [命令行状态回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-cli-state-dec3-0201.json)

随后用本机 CLI 分组审阅时，Gemini 4 Carbon (High) 实际返回双语文案的两处遗漏，指出提示需明确主牌与乐队备牌共用上限。按此补齐中英文，在 Chromium 开发页核对了狂野冲突牌表的草稿和备牌分组提示、删去主牌古神后清除提示，以及从搜索重新加入第二张时拒绝。组卡器 24 项定向测试通过。同模型再次提交的最终文案、草稿状态和加牌状态审阅均超时，前端终审保持开放。 [Carbon 文案意见](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-current-locales.json) · [中文开发页](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-locales-fixed-zh-CN.json) · [英文开发页](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-locales-fixed-en-US.json) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/ui-final-locales.log) · [最终文案复审](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-bounded-final-copy.json) · [草稿状态复审](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-bounded-draft.json) · [加牌状态复审](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-bounded-actions.json)

接回给出两条意见的原审阅会话后，Gemini 4 Carbon (High) 复审实际落盘的两条文案并返回 `PASS`。同会话审阅完整七段 Rust 状态差异和两段小组请求均超时。会话的保存记录仅有已完成的文案结论，组卡状态终审仍待回执。 [原会话改后复审](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-resume-locale-findings.json) · [状态终审请求](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-resume-state-review.json) · [会话保存状态](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-saved-session-state.json)

本机 Antigravity 的 ACP 会话已读完隔离目录里仅含组卡器七段 Rust 差异的授权补丁，生成结论和续接会话均超时。随后用本机 CLI 把同一补丁分为四组，Gemini 4 Carbon (High) 审阅实际导入段并返回 `PASS`。另外三组共六段，涉及问题判定、编辑拒绝和提示优先级，分组和按编辑流程合看均超时，仍待终审。 [隔离审阅回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-scoped-artifact-review.json) · [会话状态](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-scoped-artifact-session-state.json) · [续接回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-resume-scoped-artifact-review.json) · [四组实际差异审阅](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-sliced-final-review.json) · [编辑流程复审回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-edit-flow-review.json) · [六段最终状态复审](../target/codex-firestone-continuation/actual-evidence/dec3-browser-full/carbon-old-god-pending.json)

12 月 3 日 Gemini 4 Carbon (High) 通过本机 Antigravity 审阅了工作区里的七段 Rust 差异和中英文文案。审阅覆盖拒绝加牌、只读牌表的警告过滤、提示去重、备牌结构问题的优先级，以及保留原有警告后追加古神提示。最后一段在同一审阅会话续接并取得通过结论。双语 Chromium 确认缺备牌和超古神上限会同时显示，古神提示仅出现一次。移除冲突的新古神后，缺备牌提示继续显示。24 项组卡器测试通过。 [逐段终审回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-old-god-review-coverage.json) · [最后一段的续接回执](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/carbon-append-resumed.json) · [双语并存警告](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/browser-carbon-combined-warning.json)

解码的 11,692 份 Firestone 公开标准与狂野牌表中，210 份同时携带一张新古神主牌和乐队经理，137 份在乐队里携带一张新古神，未见同副牌携带两张。22 份狂野牌表同时携带旧版尤格-萨隆 `OG_134` 和一张新古神。榜单覆盖多个时间窗，用于核对实际牌表的分布。竞技场仍读取客户端给出的选项，同轮实际选入两张新古神的条件待实盘。 [公开牌表对账](../target/codex-firestone-continuation/actual-evidence/dec2-old-god-deck/after.json)

12 月 3 日 00:12 刷新的四份汇总共 10,826 条牌表。其中两份按补丁汇总更新到前一晚 22:59，当季两表沿用上次内容。215 份同时携带新古神主牌和乐队经理，147 份在乐队里携带新古神，未见两张新古神同组。24 份狂野记录同时携带旧版尤格-萨隆和一张新古神。该批代表牌表和新增变体字段内也未检出奥术封印 `BE_EVENT_106`。汇总未提供逐局构建或施放事件。 [四份统计时间与哈希](../target/codex-firestone-continuation/actual-evidence/dec3-constructed-public-refresh/refresh.json) · [生产解码](../target/codex-firestone-continuation/actual-evidence/dec3-constructed-public-refresh/production.json) · [牌表变体核验](../target/codex-firestone-continuation/actual-evidence/dec3-constructed-public-refresh/variation-evidence.json)

## 37.2 首批活动牌的四模式核验

北京时间 12 月 2 日，国服 37.2 上线，亚煞极之战开放奥术封印、帝国余孽和上古之神的低语的领取。258741 中英文卡表各有 36,802 条记录，三张牌及四种克苏恩技能的卡号与 DBF ID 均已对齐。首轮对 440 个工作区和本机日志路径检查后得到 361 份去重日志或回放 XML，未见三张牌的卡号或对应 `CREATOR_DBID`。本机当次 `Power.log` 为空，客户端日志记录 `37.0.0.0 / Data 37003`。帝国余孽与低语后来分别补到标准天梯录像。 [国服上线与奖励](https://hs.blizzard.cn/news/24315645/index.html) · [暴雪原始牌面](https://hearthstone.blizzard.com/en-us/news/24316976/) · [帝国余孽原片](#帝国余孽在标准触发克苏恩的领域) · [低语原片和回放](#上古之神的低语费用追踪)

wtybill 的回放第三集 51:57 显示活动已开放，进度为 0。画面显示帝国余孽在 400 点奖励中、奥术封印在 1,200 点奖励中。 [中文活动进度画面](https://www.bilibili.com/video/BV1ZC1vzfES1/?p=3&t=3117)

使用与当前随包卡库逐字节相同的 258741 快照，经生产日志解析器和 `Tracker::card_related_context` 分别核对标准、狂野、普通竞技场与地下竞技场。四种模式使用受控持牌与公开实体，竞技场可否实际选到活动牌仍由当季选秀名单和实战决定。

| 活动牌 | 公开卡文与四模式生产结果 | 可关闭实战缺口的记录 |
| --- | --- | --- |
| 奥术封印 `BE_EVENT_106`，132663 | 4 费德鲁伊法术，获得一个空法力水晶。英文牌面条件是 `C'Thun started in your deck`。双方详情均显示 `BE_013t1` 至 `t4` 的技能目录。可归属的实际技能结算确认起始牌组事实，牌库高亮跟随该侧已知的在库实体。 | 在未满 10 个水晶时记录施法实体、增加的空水晶、起始牌表及同一结算中的技能选项、实选和效果。采克苏恩已出库、开局缺少而后洗入、封印被反制的对照。 |
| 帝国余孽 `BE_EVENT_107`，132533 | 3 费战士随从，战吼消耗 3 点护甲选择并触发克苏恩技能。标准天梯原片确认护甲 5→2，四选一选择克苏恩的领域并强化两名友方随从。对手已出牌详情按来源实体和出牌序号显示明确结算的技能。 | 继续取证正好有 3 点护甲、只有 2 点护甲和狂野实盘，优先保存同一出牌实体、原始 `ARMOR` 变化与具名技能。已激活过技能的场次一并记录菜单中的已用状态。 [标准结算](#帝国余孽在标准触发克苏恩的领域) |
| 上古之神的低语 `BE_EVENT_108`，132536 | 4 费潜行者法术，整局古神费用减少 2 并抽两张牌。四模式均命中同侧手牌与已知牌库中的 `BE_009`、`BE_013`、`BE_017`、`BE_784`。后端现在按每次结算计算同侧既有和后续识别实体的费用，实际 `COST` 优先。 | 国服标准录像确认两次具名抽牌、8 费恩佐斯和 7 费尤格-萨隆。原始 `Power.log` 及其 `COST`、归属和重连时序待核。 [原片和生产回放](#上古之神的低语费用追踪) |

本机安装的 Firestone 19.5.8 主包 `main-54K5TOQW.js` SHA-256 为 `518daaa4ad0bf1901b1775e1f2c372f760d852ee287785d714f17a788c29bbb1`。三个模块沿用 19.5.6 的技能目录和高亮范围。

帝国余孽的模块在 129726–129735 行调用 `cthunPool`，115052–115063 行的目录固定为四个主技能。这个入口与 HearthMate 四种模式的卡牌详情一致。标准原片确认同一次战吼的四项技能、护甲支付和实际选择。 [标准结算](#帝国余孽在标准触发克苏恩的领域)

### 活动奖励日期与竞技场出选

国服公告将最初的被腐蚀者和堕落的霍鲁萨斯分别排入 12 月 23 日与 12 月 30 日开始的领取活动。12 月 3 日 02:31 取到的 Firestone 普通和地下竞技场选秀表在两次活动开始前已同时记录五张牌。下表取各表的 `0` 胜起算档，出选与入选两列使用同一个分母范围。公开补丁元数据仍标 `256589`，四份表没有逐局构建号。 [国服活动日程](https://hs.blizzard.cn/news/24316976/index.html) · [普通选秀表](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/global.gz.json?v=6) · [地下选秀表](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/global.gz.json?v=6) · [抓取时间与哈希](../target/codex-firestone-continuation/actual-evidence/dec3-event-release-boundary/fetch.json)

| 活动牌 | 普通出选／入选 | 地下出选／入选 |
| --- | ---: | ---: |
| 最初的被腐蚀者 `BE_EVENT_104` | 24／17 | 137／114 |
| 堕落的霍鲁萨斯 `BE_EVENT_105` | 19／4 | 169／22 |
| 奥术封印 `BE_EVENT_106` | 11／2 | 27／6 |
| 帝国余孽 `BE_EVENT_107` | 35／22 | 260／218 |
| 上古之神的低语 `BE_EVENT_108` | 16／7 | 65／22 |

258741 的五张牌均为可收藏活动牌，仅奥术封印带有 `DONT_PICK_FROM_SUBSETS`。双语生产查询在标准和狂野按所属职业搜到五张，同版普通生成池按该标记排除奥术封印。普通、地下选秀生产入口按各自公开表读回五张的出选样本，共 20 组，奥术封印的现场选秀路径保留。标准官方列表在 01:22 抓取的 1,322 个编号中五张都未出现，构筑发现汇总同样未记录这五张。标准、狂野的搜索结果说明卡库和系列支持，后续两张的领取资格与实际构筑原局仍按活动和对局取证。 [公告与原表对账](../target/codex-firestone-continuation/actual-evidence/dec3-event-release-boundary/evidence.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-event-release-boundary/production.json)

### 最初的被腐蚀者的过去系列候选

最初的被腐蚀者 `BE_EVENT_104` 在国服 12 月 23 日的冬幕节活动开放。官方资料确认牌面要求在持有它时打出过更高费牌，再发现一张来自过去的已腐蚀牌。258741 的 CardDefs 有 35 个 `CORRUPTED_CARD=1` 实体，与 256589 的卡号集合逐一相同。32 个形态对应 31 张印刷腐蚀的可收藏牌，另三条为转校生场景形态 `SCH_199t26t` 与两个故事实体 `Story_08_KeeperCorrupt`、`Story_09_RingTosst`。19.5.8 仍以 `CORRUPTED` 筛选，现存 Firestone 英文参考库 36,803 条记录命中零条。官方公开资料尚未给出服务端可发现名单。生产回放在四种模式均能按实际来源实体读回公开选项，包括灾难连连的两个同名形态，另一张同卡号来源不会继承选项。实战需保存来源入手、持有期间较高费的出牌及费用、战吼、三个公开选项和实选。 [官方活动牌面](https://hearthstone.blizzard.com/en-us/news/24316976/) · [暴雪腐蚀机制说明](https://hearthstone.blizzard.com/en-us/news/23558961) · [游戏卡表提取来源](https://github.com/HearthSim/hsdata/)

12 月 2 日核对 Firestone 19.5.8 卡牌页使用的发现统计。竞技场汇总已有该来源的 71 局、224 次出选计数，31 个结果卡号归并后覆盖 31 张基础卡牌中的 30 张。套圈圈同时记录了原版 `DMF_105` 和已腐蚀形态 `DMF_105t`。唯一未出现的是暗言术：禁 `WON_064 / WON_064ts`。统计的构筑和竞技场元数据仍为 `256589`，缺少逐局构建号、普通与地下分项和选择顺序。具体形态与暗言术：禁是否可出选继续等真实选择记录。 [Firestone 竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)

14:06 的新汇总计入至北京时间 13:06，版本字段仍为 `256589`。该来源增加到 191 局、601 次出选计数、33 个结果卡号。新增的结果卡号是最初的被腐蚀者本身（出选 3 次）和战地医师老兵 `BAR_878`（出选 4 次、实选 1 次）。258741 的 CardDefs 中这两个卡号都无 `CORRUPTED_CARD` 标签，已知 31 张腐蚀基础牌仍覆盖 30 张。`256589` 的中英文固定卡表和 CardDefs 均未收录最初的被腐蚀者，实际构建与两个额外卡号须从同次战吼的原始选择事件核对。 [竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [本次回执](../target/coordination/overlay-removal/258741/arena-current/dec2-1405-discover-poll.json) · [固定版卡表复核](#实战材料的版本复核)

16:10 再取的汇总计入至 16:06，积累 332 局、1,043 次出选，33 个结果卡号与上次一致。最初的被腐蚀者本身增至出选 5 次、实选 1 次，`BAR_878` 仍是出选 4 次、实选 1 次。版本字段仍为 `256589`，继续按逐局素材核对这两张的确切来源。 [16:10 汇总回执](../target/coordination/overlay-removal/258741/arena-current/discover-current/20261202T081037Z/receipt.json)

12 月 3 日再取的发现汇总计入至 01:06，名下累计 1,049 局、3,370 次出选和 39 个结果卡号。额外出现四种克苏恩技能及白银之手新兵，来源自身出选 10 次，战地医师老兵 6 次，暗言术：禁原版和腐蚀版仍为零。具名候选继续沿用已有口径，实际选项按同次战吼的原始记录确认。 [原始汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [异常卡号与计数](../target/codex-firestone-continuation/actual-evidence/dec3-event-release-boundary/evidence.json)

258741 的已核对过去系列包含时光之穴 `WONDERS`。`WON_064ts` 的 `CORRUPTED_CARD=1` 与其余 31 个可追溯到印刷牌的腐蚀形态一致。这 32 个形态均无显式禁配标签。暗言术：禁的腐蚀形态另外保留了可交易标签和交易费用，尚未发现游戏按这一条件筛除选项的证据。 [CardDefs 258741](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef)

HearthMate 按汇总能对应到的 30 张印刷牌接入 31 个已腐蚀牌面，其中有 18 个随从、11 个法术和 2 个武器。候选按精确卡号取牌，覆盖任意职业，灾难连连保留两种已腐蚀形态。258741 中英文卡库对四种模式、11 个职业及双方详情入口的 176 组查询均返回这 31 个牌面。受控回放将战地医师老兵和最初的被腐蚀者本体作为明确出选，验证实际来源的详情照录三张选项，另一实体的详情继续使用静态候选。两个额外卡号、暗言术：禁以及灾难连连实际出选的腐蚀阶段仍待原始对局。 [候选核对](../target/coordination/overlay-removal/258741/arena-current/first-corrupted/corrupted-forms-reconcile.json) · [双语复跑](../target/coordination/overlay-removal/258741/arena-current/first-corrupted/production-after.log)

12 月 2 日的 Firestone 圣骑士选秀表显示，最初的被腐蚀者在普通竞技场的 0 胜档出选 3 次、入选 1 次，地下竞技场出选 28 次、入选 21 次。对应职业对局表分别记录打出 13 次和 177 次。双语评分复跑得到相同的选取率，普通场标低样本并留空打出胜率，地下场显示打出胜率 50.85%。逐局选择仍需原始记录。 [普通竞技场圣骑士选秀](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/paladin.gz.json?v=6) · [地下竞技场圣骑士选秀](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/paladin.gz.json?v=6) · [四份表的时间、哈希及计数](../target/coordination/overlay-removal/258741/arena-current/first-corrupted/paladin-receipt.json)

对手分表里，圣骑士对死亡骑士打出本体的次数最多，普通场 7 次、地下场 50 次，适合据此筛选牌表。12 月 2 日的公开索引及新增分集里，wtybill 第五集的待核牌组确认是潜行者，后续转为死亡骑士。古尔丹第四、五集可见战士选秀与换牌。这批片段未找到本体的战吼或选项。需取得可定为 258741 的同一局，串起 `BE_EVENT_104` 入手、持有期间打出更高费牌、本体战吼和三张具名选项。普通场若同时可见，继续记录该轮的入场和第二败。 [wtybill 潜行者牌组](https://www.bilibili.com/video/BV1ZC1vzfES1/?p=5&t=241) · [古尔丹战士选秀](https://www.bilibili.com/video/BV16D1rzEEij/?p=4&t=1020) · [古尔丹地下换牌](https://www.bilibili.com/video/BV16D1rzEEij/?p=5&t=2652) · [搜索与抽帧回执](../target/codex-firestone-continuation/actual-evidence/dec2-paladin-first-corrupted/)

#### 最初的被腐蚀者的持有触发与选项归属

- 258741 中英文四模式用生产解析与详情完成 32 组受控回放。两张同名手牌当前分别为 2 费、3 费，两个场景分别从牌库带入减费和在手牌临时改费，出牌都实付 3 费。仅第一张收到客户端就绪标签，手牌行与详情都只为该实体亮起。实付较高但缺标签时，状态保持未知。来源先匿名收到标记、后在同一手牌停留期间揭示，或在揭示行直接收到标签，均在身份确认后读回。标签清零、重新入手、换控和重连重新定义会清除旧状态。核心库与相关回归 882 项、金标 166 项及严格 Clippy 通过。 [修前双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/probe-before.json) · [修后双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/production.json) · [手牌回归](../crates/hm-core/tests/r12_condition_hints.rs) · [验证汇总](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/validation-summary.json)
- 发现窗口关掉后，留场的来源仍可查看自己本次完整的三张选项。实选的实体 61 从选项区进入手牌，保留了 `DMF_117t2` 的精确卡号。两张同名来源可以各有一组结果，其中一张回手重打时清除自己的旧选项。记录只采用本方明确观察到的选项，其余同名实体和对手暗选项不会补入。 [发现与回手回归](../crates/hm-core/tests/discover_shuffle.rs) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/production.json)
- 250339 标准原局为标签形状提供对照。8 费莎拉达希尔实体 50 在手时，实体 68 的菲莱克实付 10 费，包含 9 个常规法力和 1 个临时法力。同次块内手牌触发更新实体 50 的脚本数值，随后单独出现 `386=1`。暴雪 32.0.2 也确认莎拉达希尔可以由减费后仍然更高费的卡触发。37.2 的最初的被腐蚀者仍待同局实录确认其实际标签、三张选项和实选。 [莎拉达希尔原局与行号](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/shala-native-reference.json) · [暴雪 32.0.2 修复](https://us.forums.blizzard.com/en/hearthstone/t/3202-hotfix-patch/143615) · [37.2 活动卡牌](https://hearthstone.blizzard.com/en-us/news/24316976/)

### 堕落的霍鲁萨斯的古神条件

258741 的 CardDefs 与官方 37.2 卡图均显示 6 费 6/6，要求本局使用过古神才转动尤格-萨隆的转轮。CardDefs 中四张可收藏牌带 `OLD_GOD=1`，分别为 `BE_009`、`BE_013`、`BE_017`、`BE_784`。Firestone 19.5.8 的 `fallen-horusath.ts` 也只用这四个卡号高亮同侧手牌和牌库。旧版同名卡的卡号没有该标记。 [官方 37.2 卡图](https://hearthstone.blizzard.com/en-us/news/24316976/) · [CardDefs 258741](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef)

HearthMate 现在沿用详情的「条件已满足」区块，按本局同侧确认打出的古神列出证据。仅见召唤、反制或对方打出时，提示留空。补齐重连手牌后可继续使用缺口前已有的打出记录。已出牌行不会用后来的古神补写条件。258741 中英文卡库分别覆盖标准、狂野、普通和地下竞技场，每种组合对两边各四个古神单独回放，共 64 组。`hm-core` 与 `hm-golden` 合计 1,616 项通过、5 项按原标记忽略。 [详情实现](../crates/hm-core/src/tracker/card_details/highlights.rs) · [重连与反制回归](../crates/hm-core/tests/d63_highlights.rs) · [中英文受控回放](../target/coordination/overlay-removal/258741/arena-current/fallen-horusath/production-replay.log)

12 月 2 日 14:26–14:27 更新的 Firestone 地下竞技场法师汇总记录 60 次入组、30 次抽到、7 次打出。0 胜档出选 34 次、入选 5 次。普通场法师表只更新到 10:25–10:27，尚无该条目。中英文生产评分均保留普通场的 6 费史诗牌面，统计留空。地下场显示 14.71% 选取率和低样本标记，打出胜率与推荐留空。汇总用于筛选片源，仍需同一场 37.2 对局看到此前打出的古神、霍鲁萨斯战吼和转轮实际落点。 [地下法师对局表](https://static.zerotoheroes.com/api/arena/stats/cards/arena-underground/last-patch/mage.gz.json?v=6) · [地下法师选秀表](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/mage.gz.json?v=6) · [四份统计回执](../target/coordination/overlay-removal/258741/arena-current/fallen-horusath/latest-mage-receipt.json)

新筛的 TeamAmerica 起始轮为牧师。WinBrownie 先打圣骑士，后用死亡骑士迎战法师，随后进入五张重抽，能确认地下竞技场。抽取的法师对局画面尚无具名霍鲁萨斯及转轮，原局构建也需独立证据。 [TeamAmerica 牧师对局](https://www.twitch.tv/videos/2946722543?t=0h13m0s) · [WinBrownie 法师对局](https://www.twitch.tv/videos/2946508298?t=1h49m0s) · [WinBrownie 五张重抽](https://www.twitch.tv/videos/2946508298?t=2h5m0s)

Redbeard 的地下法师同轮已有 37.2 活动结算画面。对照起始牌表、重选与局内发现片段，尚未取到该轮法师先打出四个指定古神之一，再触发霍鲁萨斯及转轮结果的同局录像。 [法师选秀](https://www.twitch.tv/videos/2946874268?t=1h27m20s) · [37.2 版本画面及选项](#操控时间的连续发现)

证据保存在 `target/codex-firestone-continuation/events-37.2/`，其中 `activity-card-facts.json` 记录卡面、机制标志和文件哈希，`existing-replays.json` 记录日志检索结果，`production-mode-probe.txt` 记录四模式验收。复跑入口为 `target/codex-firestone-continuation/hammer-replay/src/bin/event_cards_37_2.rs`。

### 首批活动牌在两种竞技场的选秀统计

12 月 2 日，Firestone 的普通竞技场职业表更新至北京时间 14:26–14:29，三张活动牌都已有入选计数。地下的德鲁伊表时间为当天 07:26，仍缺奥术封印的条目。地下战士和潜行者表分别更新至 12:29 和 14:28。下表读取各职业的 `statsByWins[0]`。同一轮是否选入克苏恩，仍需查看其牌表或对局。 [普通德鲁伊](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/druid.gz.json?v=6) · [普通战士](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/warrior.gz.json?v=6) · [普通潜行者](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/rogue.gz.json?v=6) · [六份数据的时间和哈希](../target/coordination/overlay-removal/258741/arena-current/event-draft-live/receipt.json)

| 活动牌 | 普通出选 / 入选 | 地下出选 / 入选 | 普通打出 | 地下打出 |
| --- | ---: | ---: | ---: | ---: |
| 奥术封印 `BE_EVENT_106` | 2 / 1 | 暂无条目 | 3 | 2 |
| 帝国余孽 `BE_EVENT_107` | 1 / 1 | 24 / 22 | 5 | 221 |
| 上古之神的低语 `BE_EVENT_108` | 1 / 1 | 21 / 5 | 3 | 25 |

把六份原始选秀统计交给 258741 双语生产评分。受控候选以活动牌搭配两个对照选项，共 12 组。真实传入的活动牌均保留，职业及赛制标记、姓名、费用、统计及出选样本通过。地下德鲁伊缺统计时，仍可展示日志实际给出的奥术封印，选取率保持空值。奥术封印的 `DONT_PICK_FROM_SUBSETS` 继续用于普通生成限制，选秀入口保留游戏给出的选项。仅有出选统计时，胜率和推荐留空。普通场的完整具名三选一和终局仍需同轮原局。 [生产评分结果](../target/coordination/overlay-removal/258741/arena-current/event-draft-live/scored.log)

普通场的 `played` 来自北京时间 14:25 的职业对局表。地下三表来自德鲁伊 07:26、战士 12:26、潜行者 14:26。将这六份对局表与选秀表合用，双语生产评分再通过 12 组。五组职业和赛制组合的入组样本为 4 至 75，均低于推荐门槛，带低样本标记，打出胜率留空。地下战士的帝国余孽有 354 个入组样本、221 次打出，达到打出胜率门槛，数值为 53.85%。职业对局表可确认曾打出，仍需通过同一轮具名选择与原局核实入手方式和结算。 [普通德鲁伊](https://static.zerotoheroes.com/api/arena/stats/cards/arena/last-patch/druid.gz.json?v=6) · [普通战士](https://static.zerotoheroes.com/api/arena/stats/cards/arena/last-patch/warrior.gz.json?v=6) · [普通潜行者](https://static.zerotoheroes.com/api/arena/stats/cards/arena/last-patch/rogue.gz.json?v=6) · [原表时间与哈希](../target/codex-firestone-continuation/actual-evidence/dec2-event-arena-trace/latest-card-and-draft-receipt.json) · [双语评分回执](../target/coordination/overlay-removal/258741/arena-current/event-draft-live/scored-with-match.log)

### 帝国余孽在标准触发克苏恩的领域

- Cogwebs 于北京时间 12 月 2 日发布的标准天梯录像中，战士对术士的第四局第 5 回合，15:41 从牌库抽到帝国余孽 `BE_EVENT_107`。15:42.5 打出这张 3 费 3/3，落场时还有 5 点护甲。15:43.5 四选一画面显示护甲降为 2，依次列出克苏恩的愤怒 `BE_013t1`、领域 `BE_013t2`、凝视 `BE_013t3` 和仆从 `BE_013t4`，四项均未标记用过。 [牌表与套牌码](https://www.youtube.com/watch?v=wzzPl9zo3t4&t=44s) · [入手与出牌](https://www.youtube.com/watch?v=wzzPl9zo3t4&t=941s) · [扣甲与技能菜单](https://www.youtube.com/watch?v=wzzPl9zo3t4&t=943s)
- 15:45 实选克苏恩的领域。到 15:46.5，托维尔先锋 `BE_572` 从 1/4 变为 3/6，钢铁活化者 `BE_600` 从 2/5 变为 4/7，帝国余孽保持 3/3，护甲仍为 2。随后的托维尔先锋又给英雄加甲，取值以该随从战吼前为止。录像中可确认 37.2 活动牌已可用，未显示精确客户端构建号。 [具名结算](https://www.youtube.com/watch?v=wzzPl9zo3t4&t=945s) · [加成后的两名随从](https://www.youtube.com/watch?v=wzzPl9zo3t4&t=946s)
- 按可见事件重建日志，用 `258741` 中英文卡库和生产解析器各复跑战士视角与受控对手视角，四组通过。战士视角读出四个候选、同一帝国余孽的护甲支付及领域结算。对手视角省略战士私有的菜单日志，仍从已完成的战吼把 `BE_013t2` 绑定到该张帝国余孽的已出牌详情。实体号和标签按已验证的日志形状重建，原片没有公开 `Power.log`。`arcane_seal` 的 6 项定向回归通过。两位作者发布的套牌码均为 30 张标准战士，含两张 DBF `132533`。 [重建输入](../target/codex-firestone-continuation/actual-evidence/dec2-remnant/wzzPl9zo3t4/reconstructed-domain.power.log) · [生产复跑回执](../target/codex-firestone-continuation/actual-evidence/dec2-remnant/production-domain.log) · [另一份标准牌表](https://www.youtube.com/watch?v=NasWQgBl93Q&t=10105s)
- 15:41 画面里，控制者有 5 点护甲，手中的帝国余孽已经亮起。现有详情在可确认来源实体和控制者的当前护甲时显示这个条件。中英文四种赛制、两侧分别核对护甲未知、0、2、3、5 五种输入，共 80 组。3 和 5 点显示「条件已满足」，其余状态留空。四项技能目录在这些输入中都能查看，已出牌详情继续使用该次确切技能。 [持牌画面](https://www.youtube.com/watch?v=wzzPl9zo3t4&t=941s) · [双语四模式回执](../target/coordination/overlay-removal/258741/arena-current/dark-deacon/cthun-battlecry-production.log)

### 黑暗执事实际触发的克苏恩技能

暴雪 37.0.2 平衡补丁将黑暗执事 `BE_012` 持有期间的暗影施法要求从两次改为一次。258741 的简中及英文 CardDefs 都写一次，`TAG_SCRIPT_DATA_NUM_1` 也是 1。部分官网卡牌页仍显示首发卡文。克苏恩的愤怒、领域和仆从也随同一补丁调整，现版普通技能分别为 6 点伤害、给两名其他友方随从 `+2/+2`、召唤两名 2/2 狂热者。 [37.0.2 公告](https://news.blizzard.com/en-us/article/24307311/37-0-2-patch-notes) · [258741 CardDefs](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef)

11 月 6 日的标准原局标为客户端构建 `255790`。对手实体 45 在打出时公开为黑暗执事，`POWERED_UP` 从 1 清为 0。四个背面选项中，实选实体 106 公开为克苏恩的仆从 `BE_013t4`。随后同卡号的实体 107 在该战吼内实际执行，`CREATOR=45`、`CREATOR_DBID=132348`，召唤两名 2/2 狂热者。中英生产回放各确认一次结算，并从对手已出牌详情读回该技能。之后打出同名卡时仍按新的来源实体和结算归属。旧原局用于核对标签顺序和来源，37.2 当前卡文和强度以固定构建及平衡公告为准。 [HSReplay 原局](https://hsreplay.net/replay/jCYu73yQiAiEZUvwxVuYLP) · [可复跑结果](../target/coordination/overlay-removal/258741/arena-current/dark-deacon/cthun-battlecry-production.log)

TeamAmerica 12 月 2 日的地下竞技场原片在 47:30 显示黑暗执事已入手，56:30 仍可见手牌。55:16 的四项选择来自对手战士打出的滑行者巨怪 `BE_204`，牌面标明由盛气凌人生成。黑暗执事的 37.2 具名结算仍待取证。 [黑暗执事在手](https://www.twitch.tv/videos/2946722543?t=0h47m30s) · [滑行者巨怪打出](https://www.twitch.tv/videos/2946722543?t=0h55m16s)

未附枚举名称的 HSReplay 导出现在将数字出牌块、效果块和基本区域标签转换成生产解析器使用的名字。创建者 DBF ID 也会保留，便于从原局判断选项和实际执行是否属于同一个战吼。 [转换脚本](../scripts/hsreplay-xml-to-power-log.py) · [HearthSim 枚举](https://github.com/HearthSim/python-hearthstone/blob/master/hearthstone/enums.py)

### 奥术封印的起始牌组证据

12 月 2 日的法语狂野天梯原片先展示本期亚煞极活动任务，结算又将任务推进到 750/750。5:56 可见 6 费 6/7 的滑行者巨怪 `BE_204`。8:17 出牌前有 6/6 法力，8:23 打开克苏恩的四个具名选项，随后法力为 0/6。当前卡库与画面均确认克苏恩的领域为 +2/+2，8:35 两个其他友方随从从 3/1 和 2/3 变为 5/3 和 4/5。这次克苏恩技能由巨怪战吼触发。 [狂野原片从 8:17 起](https://www.twitch.tv/videos/2947026738?t=8m17s) · [归属和帧校验](../target/codex-firestone-continuation/actual-evidence/dec2-2030-constructed-arena/current-ability-observations.json) · [奥术封印独立实录](#372-奥术封印的实付水晶与克苏恩的领域)

Firestone 19.5.8 主包第 115070–115096 行处理对手封印的 `powerEnd`。它检查 `BE_013` 是否已在 `additionalKnownCardsInDeck` 或当前牌库的已知实体里，缺少时补进 `additionalKnownCardsInDeck`。回调依据控制方、结算封口和现有在库记录。暴雪卡面要求克苏恩在施法方的起始牌组，后续抽走或打出也满足这个条件。 [暴雪活动公告与原始牌面](https://hearthstone.blizzard.com/en-us/news/24316976/)

15:00 复查 Firestone 标准和狂野的四份公开构筑牌表。数据时间仍为北京时间 08:59 或 10:59。生产解码器读回四表的 11,692 条牌组码，主牌与备牌均暂无奥术封印、帝国余孽和上古之神的低语。已公开的标准帝国余孽与低语录像各能独立证实卡牌已使用。奥术封印的当前普通场职业表已有选秀和打出计数，构筑仍需一局能核实起始牌组与技能结算的实录。 [数据时间与哈希](../target/coordination/overlay-removal/258741/arena-current/event-constructed-live/receipt.json) · [生产解码](../target/coordination/overlay-removal/258741/arena-current/event-constructed-live/production-decode.log)

12 月 2 日 15:38 再核，Firestone 四份牌表的条件请求均为 `304`。另外解码 HSGuru 近两天德鲁伊主播牌表，标准 11 条、狂野 6 条，主牌和备牌均无奥术封印。当天的三条中文短片展示活动、任务和奖励，未见这张牌的施放。任务作者置顶说明下公开的一个套牌码也无此牌。韩国直播 Ghost 的克苏恩预览显示战士套牌，牌表上可见帝国余孽。上述公开素材仍缺一局能串起封印入手、施放、空水晶与具名技能执行的实录。 [条件请求回执](../target/codex-firestone-continuation/actual-evidence/dec2-explicit-arena-seal/deck-source-receipt.json) · [主播牌表生产解码](../target/codex-firestone-continuation/actual-evidence/dec2-explicit-arena-seal/streamers-production-decoding.log) · [活动任务原片](https://www.bilibili.com/video/BV1nK1zzrEEm/) · [任务牌表解码](../target/codex-firestone-continuation/actual-evidence/dec2-explicit-arena-seal/event-quest-production-decode.log) · [Ghost 截图](../target/codex-firestone-continuation/actual-evidence/dec2-explicit-arena-seal/chzzk-ghost-cthun-screen.jpg)

16:33 的四份 Firestone 牌表继续返回 `304`，德鲁伊主播的 17 个套牌码也无新增。新增的韩语原片 5:50 展示活动中的金色奥术封印，随后自选职业为战士。Redbeard 观战 sQuERia 的同日地下德鲁伊局中，1:20:00 至 1:24:40 的抽查画面未定位到封印施放。这两条素材分别保留已开放的奖励画面和德鲁伊实战线索，空水晶和技能的同次结算仍待核。 [韩语原片](https://chzzk.naver.com/video/16468215) · [奖励画面](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/seopseop-mode-transition/frame-00350.jpg) · [德鲁伊观战](https://www.twitch.tv/videos/2946874268?t=1h20m0s) · [条件请求回执](../target/codex-firestone-continuation/actual-evidence/dec2-seal-arcane-route/index-receipt.json)

17:41 复查 Firestone 四份构筑牌表，均返回 `304`，源数据时间仍为北京时间 08:59 或 10:59。HSGuru 德鲁伊主播牌表仍为标准 11 条、狂野 6 条，生产解码器读回 17 条，主牌、备牌均无奥术封印。中文片源检索的最新命中发布于 12 月 1 日 20:32。当前待取证的是 37.2 同次施放的水晶变化、具名选项和实际执行的克苏恩技能。 [牌表条件请求](../target/codex-firestone-continuation/actual-evidence/dec2-1740-normal-seal/deck-refresh.json) · [生产解码](../target/codex-firestone-continuation/actual-evidence/dec2-1740-normal-seal/production-decode.log) · [中文片源索引](../target/codex-firestone-continuation/actual-evidence/dec2-1740-normal-seal/bili-refresh.json)

17:49 复查两种竞技场的德鲁伊职业表，普通场两份均返回 `304`，仍为 0 胜档出选 2、入选 1，对局表记录打出 3 次。地下场数据更新至 16:26，0 胜档出选 16、入选 5，4 胜档出选 6、入选 2。地下场对局表记录打出 8 次，其中对战士 3 次、圣骑士 2 次，另有对德鲁伊、牧师和萨满各 1 次。这些行没有可定位原局的标识。补看 Redbeard 的地下观战，1:19:15 确认 sQuERia 执德鲁伊对牧师，1:25:19 牧师打出滑行者巨怪 `BE_204`，随后出现四张背面选项，1:25:23 对德鲁伊的一名随从造成 5 点。该片段确认四选一的来源是巨怪，技能名称未公开。公开频道索引没有检索到 sQuERia 的自播录像。 [竞技场条件请求与计数](../target/codex-firestone-continuation/actual-evidence/dec2-1740-normal-seal/arena-seal-refresh.json) · [地下对局统计](https://static.zerotoheroes.com/api/arena/stats/cards/arena-underground/last-patch/druid.gz.json?v=6) · [地下选秀统计](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/druid.gz.json?v=6) · [对阵画面](https://www.twitch.tv/videos/2946874268?t=1h19m15s) · [巨怪与四选一](https://www.twitch.tv/videos/2946874268?t=1h25m19s) · [频道索引](../target/codex-firestone-continuation/actual-evidence/dec2-1740-normal-seal/druid-channel-archives.json)

18:00 之后复查主播牌表和公开对局表。Firestone 四份公开构筑牌表仍返回 `304`，HSGuru 仍为标准 11 条、狂野 6 条，牌表、录像字段和最后出场时间均无新增。奥术封印的 `past-3` 德鲁伊选秀表更新至 17:26，0 胜档普通场 2 次出选、1 次入选，地下场 18 次出选、5 次入选。同期 `past-3` 对局表分别为 3 次和 6 次打出，`last-patch` 两表仍为 3 次和 8 次。公开汇总没有逐局标识可据此定位原局。俄语主播 `gahan_dm` 的构筑线索在 2:22 展示术士自组牌表，3:27 可见对德鲁伊的硬币动画，7:05 本方英雄落败。抽查到终局仍未定位奥术封印，录像未显示构建号。 [端点、时间和原始计数](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/arena-seal.json) · [主播牌表对照](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/streamer-comparison.log) · [原局开始](https://www.twitch.tv/videos/2946966874?t=3m27s) · [原局终局](https://www.twitch.tv/videos/2946966874?t=7m05s)

18:59 再查，四份 Firestone 构筑牌表仍返回 `304`，HSGuru 标准 11 条与狂野 6 条牌表的文件哈希均与上一批一致。普通和地下德鲁伊的 `last-patch` 表仍为 3 次与 8 次打出。`past-3` 选秀表更新至 17:26，普通场 0 胜档仍是 2 次出选、1 次入选，地下场 0 胜档为 18/5，4 胜档为 7/2。本轮的 B 站奥术封印及克苏恩德关键词未发现晚于 18:08 的结果。仍待 37.2 同次施放的空法力水晶、具名选项和已触发技能。 [公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/source-index.log) · [公开竞技场表](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/arena-seal.json)

19:19 补查 B 站 19:00 发布的一份新线索。标题提到克苏恩德上线，画面中两局均为死亡骑士，5:15 能确认对手为法师，9:16 能确认下一局对手为术士。两局的抽帧未定位奥术封印，画面未显示构建号。 [法师对局](https://www.bilibili.com/video/BV1B11qzKEY6/?t=315) · [术士对局](https://www.bilibili.com/video/BV1B11qzKEY6/?t=556) · [高清抽帧索引](../target/codex-firestone-continuation/actual-evidence/dec2-1920-arena-seal/bili-exact.log)

按 258741 中英文卡面构造两种资源与结算输入，覆盖标准、狂野、普通和地下竞技场的双方视角，共 32 组。生产记牌器显示可用水晶与总水晶从 `5/5 → 1/5 → 1/6`，另一方始终为 `3/3`。只有带同次同侧技能标记的输入才在外层 `PLAY` 封口后记下克苏恩的领域 `BE_013t2`，并确认该方克苏恩属于起始牌组。仅加空水晶时该条件保持未知。赛制、资源变化和技能标签均为受控输入。37.2 实盘仍需定位同次施放的空水晶变化、菜单候选和选中技能。原有封印及关联牌定向套件另有 9 项通过。 [活动卡面](https://hs.blizzard.cn/news/24316976/index.html) · [32 组受控回放](../target/codex-firestone-continuation/actual-evidence/dec2-normal-seal-live/arcane-seal-mana-production.log) · [回放程序](../target/codex-firestone-continuation/hammer-replay/src/bin/arcane_seal_mana.rs) · [定向回归](../target/codex-firestone-continuation/actual-evidence/dec2-normal-seal-live/arcane-seal-regression.log)

20:09 复查哔哩哔哩公开搜索和 Twitch 最新 100 份归档的标题。哔哩哔哩的补丁后新结果仍是 19:00 发布且已核对的死亡骑士录像。12 月 2 日的公开讨论有人提到两张新 4 费牌，另有玩家报告测试克苏恩德组合约二十局，帖子未附奥术封印施法、技能选择或同一局回放。 [公开索引回执](../target/coordination/overlay-removal/258741/repackage/public-current.json) · [玩家原帖](https://www.reddit.com/r/CompetitiveHS/comments/1yadglj/whats_working_and_what_isnt_tuesday_december_01/)

本机旧版原始日志验证了技能结算的两种形态。11 月 15 日的 `Power.log` 第 149158–149376 行中，克苏恩的子嗣 `BE_014` 选择领域，`CTHUN_ABILITY2_USED` 直接写在该战吼 POWER 内。11 月 26 日的 `Power.log` 第 99289–99320 行中，克苏恩仪式 `BE_726` 公开 `BE_013t4`、同一次 `CREATOR` 及技能本身的 POWER。生产解析器重放两份原始输入，共读到 9 次其他来源的技能使用标签，奥术封印的结算事件为 0。 [原始回放汇总](../target/codex-firestone-continuation/events-37.2/arcane-seal-raw-controls.txt)

另从七份公开原始回放核到 16 个同名凝视 `BE_013t6` 实体。11 个由菜单中的凝视 `BE_013t3` 创建，另外 5 个由克苏恩本体直接创建。后续检查奥术封印的实际选择时按 `t3` 的技能归属向内追伤害实体 `t6`，目录继续列四项技能。 [萨满回放的内层实体](https://hsreplay.net/replay/5ZNEMpNGva3tXbapoG3WNN/) · [克苏恩与凝视的两种路径](https://hsreplay.net/replay/MiXTAm9XqZSPm4dZpMCNoX/)

封印和帝国余孽都需要同一控制方在该来源 POWER 内记录新写入的玩家 `CTHUN_ABILITYn_USED=1`，或观察到已封口且以 `CREATOR` 连回该来源的 `BE_013t1`–`t4` 技能 POWER。结算中夹有同一来源实体、同一控制方的 TRIGGER 时，也可把技能归入这次 POWER。若外层存在同源 PLAY，等它闭合并确认反制状态后才发出含来源实体和技能卡号的结算记录。封印与克苏恩的子嗣的同次技能可以补证该控制方的起始牌组。当前在库实体、位置和高亮来自独立的区变及揭示。 [生产解析](../crates/hm-core/src/log/power/cthun_abilities.rs) · [起始牌组记录](../crates/hm-core/src/tracker/origin.rs) · [生产入口回归](../crates/hm-core/tests/arcane_seal.rs)

11 月 15 日地下竞技场原始日志第 404241–404639 行记录滑行者巨怪 `BE_204`（实体 252）的 `PLAY`、`POWER`、同实体 `CRAFTABLE_OUTPUT_POWER` 触发和 `BE_013t1` 技能结算。赛制按原始 `GT_UNDERGROUND_ARENA` 复核。此前将来源及创建者 DBF 换为帝国余孽，保留原始层级和时序，解析仅在第 404639 行出牌结束时记下克苏恩的愤怒。原始输入和故意保留旧创建者 DBF 的输入均未误记为帝国余孽。另把 11 月 26 日克苏恩仪式的来源换为封印，保留延时效果的独立 TRIGGER，原始和替换输入均未记录封印效果。仍缺两张活动牌对应的 37.2 原始日志。 [真实事件结构与受控身份替换](../target/coordination/overlay-removal/258741/arena-current/dec2-cthun-real-wrapper-replay.log)

#### 当次出牌的克苏恩技能

11 月 15 日构建 `255790` 的三局原始日志经 `258741` 中英文生产入口复跑。三个来源的两版英文卡文、费用和 DBF 相同，现版中英文均读回对应技能卡号。 [克苏恩的子嗣卡面](https://hearthstone.blizzard.com/en-gb/cards/132347-spawn-of-cthun/) · [滑行者巨怪卡面](https://hearthstone.blizzard.com/en-us/cards/128215/) · [凌空守望卡面](https://hearthstone.blizzard.com/en-gb/cards/131357-watch-over/) · [卡表版本回执](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-battlecries/versions.json) · [三局双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-battlecries/production.json)

| 原始赛制 | 来源 | 该次公开技能 |
| --- | --- | --- |
| 标准天梯 | 克苏恩的子嗣 `BE_014` | 两次出牌分别为领域 `BE_013t2` 和凝视 `BE_013t3`，对手详情依次读回两个不同来源实体。 |
| 标准天梯 | 凌空守望 `BE_778` | 同次施法依次结算凝视 `BE_013t3` 和仆从 `BE_013t4`，对手详情在出牌封口后读回两项。 |
| 地下竞技场 | 滑行者巨怪 `BE_204` | 本方战吼内的同实体触发结算愤怒 `BE_013t1`。 |

结算按来源实体、控制方及该次出牌记录。凌空守望选择凝视时只记录一次菜单技能 `BE_013t3`，其内层伤害实体为 `BE_013t6`。克苏恩的子嗣只有结算完成时才补证起始牌组。258741 双语四模式和双方共 48 组受控回放通过，另有 11 项封印和克苏恩技能定向用例通过。封印施放与领域结算见下方的 37.2 原片。 [修前滑行者](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-battlecries/cthun-before.log) · [修前凌空守望](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-battlecries/watch-over-before.log) · [定向用例回执](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-battlecries/cthun-after.log)

奥术封印和帝国余孽在对手已出牌行按同次结算列出已确认的技能，缺证据时仍可查四项技能目录。受控回放验证了封印触发领域、帝国余孽一次出牌中两次战吼、标签与同一技能实例同时出现时去重，以及后续同名牌未确认技能时不沿用上一张的结果。帝国余孽的结算不补记起始牌组。奥术封印的 37.2 原始结算仍待核实。 [已出牌详情](../crates/hm-core/src/tracker/card_details/dynamic.rs) · [定向回归](../crates/hm-core/tests/arcane_seal.rs)

本轮复跑 `arcane_seal` 定向回归 7 项全部通过。仅出现选项或实选、技能执行属于另一实体、外层出牌被反制时，起始牌组仍待证。已确认的同源执行在重连后仍可查询，克苏恩的当前在库状态独立读取。 [本轮回归回执](../target/codex-firestone-continuation/actual-evidence/dec2-explicit-arena-seal/arcane-seal-regression.log)

7 项定向回归覆盖双方、已用过技能的再次触发、同源与跨实体触发、只有空水晶、反制、只选技能、缺失封口、重连和新局。克苏恩已抽出或已打出时，结算只补记起始牌组条件。当前在库高亮在收到同一实体重新入库的独立记录后恢复。258741 中英文卡库的四模式受控回放此前已通过 8 组。仍需封印来源、控制方、技能结算和克苏恩区变可在同局核对的 37.2 原始 `Power.log`。 [四模式结果](../target/codex-firestone-continuation/events-37.2/production-mode-probe.txt) · [最新定向回归](../target/coordination/overlay-removal/258741/arena-current/dec2-cthun-wrapper-after.log)

#### 凌空守望的一次施法与两次实选

- Dreads 于 11 月 16 日发布的牧师地下竞技场原片在 16:25 展示 6 费凌空守望 `BE_778`，施放后法力从 `8/8` 到 `2/8`。16:29 原生菜单列出四项技能，16:31 确认先实选领域 `BE_013t2`，两名友方由 5/2、1/2 变成 7/4、3/4。第二次菜单移除领域，16:34 实选愤怒 `BE_013t1`，随后可见分次伤害。该轮在首败后补选，并以 12–2 领奖。同片 0:42 黑暗执事在三选一显示持有时施放一张暗影法术，0:48 确认实选，12:17 牌表有三张。上述卡面和技能数值与 `256589`、`258741` 一致。原片早于 37.2，具体数字构建未展示。按录像顺序重建的 258741 双语四模式双方共 16 组通过，两个具名技能按原顺序归到同次施法。 [原片选秀](https://www.youtube.com/watch?v=jDw6zjqIXKI&t=42s) · [施法和两次实选](https://www.youtube.com/watch?v=jDw6zjqIXKI&t=985s) · [九帧和版本比对](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/jDw6zjqIXKI/observation.json) · [16 组重建](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/jDw6zjqIXKI/production.json)

- Akula 于北京时间 12 月 2 日 20:01 发布的第三局，18:10.65 显示萨满手中的凌空守望 `BE_778`（俄语「Присмотр」，DBF `131357`）已降至 3 费。施法后法力从 `3/8` 降到 `0/8`。18:12 的第一次菜单有四项技能，18:16 实选克苏恩的仆从 `BE_013t4`，召唤两名 2/2 嘲讽无面狂热者 `BE_013t5`。18:18 第二次菜单只列愤怒、领域和凝视。随后实选克苏恩的凝视 `BE_013t3`，对敌方鲜血邪魔 `BE_283` 造成 5 点伤害。18:23 萨满实际回复 2 点至 30，两名狂热者仍在场。19:06 同局另一次技能选择的菜单里，仆从和凝视均标记为使用过。 [施放和第一选](https://www.youtube.com/watch?v=-SqstT3U4sU&t=1090s) · [第二选和伤害结算](https://www.youtube.com/watch?v=-SqstT3U4sU&t=1098s) · [两次实选与逐帧记录](../target/codex-firestone-continuation/actual-evidence/dec3-normal-run-proof/-SqstT3U4sU/observation.json)
- 作者随片发布的套牌码经生产解码确认是标准，含两张凌空守望。录像给出了同次两项选择顺序、第二次排除第一项和各自结算。该局未显示标准／狂野入口、客户端构建或可独立确认 37.2 的活动画面。实际技能数值与 `256589`、`258741` 卡表均一致，早期 `255790` 的仆从为 2/3。原片按可确认数值的实战对照登记，37.2 构建与赛制仍待同局证据。 [发布牌串的生产解码](../target/codex-firestone-continuation/actual-evidence/dec3-normal-run-proof/published-video-deck-scan.json) · [258741 俄语固定卡表](https://api.hearthstonejson.com/v1/258741/ruRU/cards.json) · [第二次选择到实际命中的连续截图](../target/codex-firestone-continuation/actual-evidence/dec3-normal-run-proof/-SqstT3U4sU/second-choice-sequence.jpg)

#### 37.2 奥术封印的实付水晶与克苏恩的领域

- 小芝佩奇于北京时间 12 月 2 日 22:21 发布的中文对局，0:37 显示德鲁伊持有 4 费奥术封印 `BE_EVENT_106`（DBF `132663`），可用法力和上限为 `4/9`。0:38 实付 4 费变为 `0/9`，0:39 上限增加到 10，可用法力保持为 0。0:40 显示克苏恩的愤怒、领域、凝视和仆从四项技能，其中愤怒与凝视已经标为使用过。0:41 实选克苏恩的领域 `BE_013t2`（DBF `132344`），0:42 两名友方随从均由 3/3 变为 5/5，法力保持 `0/10`。2:37 从手牌拖出的克苏恩本体及其后续强化技能属于另一次出牌。 [封印、扣费与空水晶](https://www.bilibili.com/video/BV1TJkvzvE6a/?t=37) · [四项菜单与实选](https://www.bilibili.com/video/BV1TJkvzvE6a/?t=40) · [水晶和结算帧](../target/codex-firestone-continuation/actual-evidence/dec3-post-0149-live/BV1TJkvzvE6a/payment-and-option.jpg)
- 首次随 37.2 开放的活动牌及同局四项技能数值均与 258741 双语卡库相符。英文卡文明确以克苏恩在施法方起始牌组为条件。原片从对局中段开始，在斩杀画面结束，实际构建号、赛制、施法时克苏恩的当前牌库位置和原始日志归属仍待各自证实。 [37.2 国服上线公告](https://hs.blizzard.cn/news/24315645/index.html) · [暴雪活动牌说明](https://hearthstone.blizzard.com/en-us/news/24316976/#tavern-brawls-and-events) · [双语卡表、时间点与版本边界](../target/codex-firestone-continuation/actual-evidence/dec3-post-0149-live/BV1TJkvzvE6a/observation.json)
- 按实录的 `4/9 → 0/9 → 0/10` 重建输入，使用 258741 中英文生产入口覆盖标准、狂野、普通和地下竞技场及双方视角，16 组均仅在该次出牌闭合且有技能执行时记下 `BE_013t2` 和施法方的起始牌组条件。另 16 组只增加空水晶，条件保持未知。两批输入中对手牌库都没有凭结算补出克苏恩。赛制、实体号与底层标签由受控回放提供。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-post-0149-live/BV1TJkvzvE6a/production.log) · [回放入口](../target/codex-firestone-continuation/hammer-replay/src/bin/arcane_seal_release_clip.rs)

- 另按画面中的两名随从补做场面校验。258741 中英文、四种模式与双方合计 16 组，生产棋盘读回两张 `3/3 → 5/5`，法力仍为 `0/10`，并在施放结束时记录同次领域与起始牌组条件。随从卡号、实体号、赛制与标签为重建输入。 [场面和水晶回执](../target/codex-firestone-continuation/actual-evidence/dec3-gemstone-hoarder/production.json) · [取证帧哈希](../target/codex-firestone-continuation/actual-evidence/dec3-gemstone-hoarder/version-and-frame-receipt.json)

#### 克苏恩仪式与触须刺鞭的延后技能

三局 `255790` 标准原始日志记录两次克苏恩仪式 `BE_726` 和一把触须刺鞭 `BE_771` 的后续技能。两次仪式分别执行愤怒和仆从，11 月 26 日一例在 `TURN=3` 施放，到 `TURN=7` 执行。刺鞭在 `TURN=11` 装备，同一把武器在 `TURN=11` 和 `TURN=13` 分别执行愤怒和仆从。四个技能实体都有对应来源的 `CREATOR` 与 `CREATOR_DBID`。 [原始日志事件索引](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-battlecries/delayed-trigger-witnesses.json)

延后技能按来源实体和每次独立触发记录。来源与技能必须同侧，技能 `POWER` 需经 `CREATOR` 连回所在的触发，等外层封口后才记入。对手已出牌详情在已有的触发结果栏展示最近打出实体的公开技能，四项参考技能仍可查。重复技能按实际触发次数显示，刺鞭耗尽后仍可读回最后一次。以 `258741` 双语卡库复跑三局 `255790` 原件，均读回原来的四次技能。现版双语四模式、双方控制方共 32 组受控场景通过。 [修前回归](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-delayed/before.log) · [原局与四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-delayed/production.json)

#### 上线日的克苏恩仪式与触须刺鞭

三月野免的国服标准录像在 6:23–6:24 显示克苏恩仪式 `BE_726`，第七回合开始时弹出四项技能。6:24.6 已用过的凝视仍可选，6:31.5 该技能对敌方随从造成 5 点伤害，术士由 15 回复到 20，法力保持 7/7。约 6:34 打出的克苏恩本体另开技能结算。录屏时钟显示 12 月 2 日 08:16，具体客户端构建和本局最初支付仪式费用的画面待确认。延时的两回合边界另有 `255790` 原始日志的 `TURN=3→7` 记录。 [仪式提示和技能菜单](https://www.bilibili.com/video/BV1Dp1zzfEW5/?t=383) · [凝视与回复](https://www.bilibili.com/video/BV1Dp1zzfEW5/?t=391) · [选项与结算关键帧](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-resolution-proof/BV1Dp1zzfEW5/ritual-turn-seven.jpg)

infernohs1 的标准原片在 1:13:17 支付 5 费装备触须刺鞭 `BE_771`，首击后剩 1 耐久并出现技能选择。同一局 1:15:26，恶魔猎手以 2 点攻击力打对手最左侧随从，英雄生命从 20 降至 15。1:15:30 武器已降为 0 耐久，仍弹出四项技能。1:15:33 同一侧出现两名 2/2 嘲讽狂热者 `BE_013t5`，对应克苏恩的仆从 `BE_013t4`。1:15:31 被攻击的随从以 5/0 短暂留场，暴雪当版已知问题另有凝视可选已获致死伤害随从的说明。本局选的是仆从，凝视选中该类目标的实录仍开放。直播开始时间为北京时间 12 月 2 日 10:38，1:15:58 回到标准选牌页。具体客户端构建未在原片展示。 [装备](https://www.twitch.tv/videos/2946761439?t=1h13m17s) · [攻击与仆从](https://www.twitch.tv/videos/2946761439?t=1h15m26s) · [标准入口](https://www.twitch.tv/videos/2946761439?t=1h15m58s) · [暴雪已知问题首帖](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567/1)

用生产解码器核对 96 条标准及狂野公开牌表。kubu_gaming 的标准萨满原片 2:57:15 可读到两张凌空守望 `BE_778` 仍在牌库，随后回到选牌页，当版双技能结算仍待原局。11 月 15 日 `255790` 标准原始日志的来源实体 26 在第 356504 行进入 PLAY，356586 行进入 POWER。第 356702 行的凝视经 `BE_013t6` 执行，第 356818 行执行仆从，两个技能创建者都指向 26。两版来源牌面一致。由 `255790` 到 `258741`，仆从牌文与衍生牌身材从 2/3 变为 2/2，愤怒从 7 伤变为 6 伤，领域从 +2/+3 变为 +2/+2。对照的 `256589` 卡面与现版一致。现版候选依现版卡文，旧原件用来确认两项技能的来源和顺序。 [萨满原片](https://www.twitch.tv/videos/2946231779?t=2h57m15s) · [牌表解码](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-resolution-proof/deck-scan.json) · [版本字段](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-resolution-proof/card-version-receipt.json) · [事件时间和原始行号](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-resolution-proof/observations.json)

### 上古之神的低语费用追踪

Firestone 19.5.8 主包第 137532–137561 行在低语的 `powerEnd` 中记录整局效果，并为施法方当前已知的手牌和牌库古神应用 2 点减费。HearthMate 复用 POWER 块封口事件与已有的四项古神卡号表。每次观察到来源为 `BE_EVENT_108`、控制方明确且未被反制的 POWER 封口，累计 2 点。费用按施法方和已知卡号计算，最低为 0。 [结算入口](../crates/hm-core/src/log/power/blocks.rs) · [每局状态](../crates/hm-core/src/tracker/constructed.rs) · [古神卡号表](../data/rules/specialCounters.json)

手牌和已知牌库保留实际 `COST`，并记录当时已确认的低语减费。结算后仍沿用旧费用时，只补扣该次费用记录之后已经确认的减费。抽牌和揭示补发的缓存标签延续原观测时序。结算内的新 `COST` 已包含当次减费，之后游戏重发同一数值也算新观测。没有费用观测时，按印刷费用和已经确认的累计减费计算。同一局重连保留已确认的结算，断线期间仍可能缺事件。冷接入时，历史实体与 `BE_EVENT_108e` 附魔仅能确认已看到的实体和附魔。待采原局需同时留存来源和控制方、手牌及牌库费用标签的时序、两次抽牌和重连前后变化。 [受控日志回归](../crates/hm-core/tests/whispers_cost.rs)

三月野免于北京时间 12 月 2 日 10:11 发布的国服标准天梯录像，约 3:28 在伺机待发后拖出显示为 2 费的低语，施放后法力从 `2/4` 降至 `0/4`。约 3:31、3:32 从右侧牌库依次抽到半兽人迦罗娜 `TIME_875` 和殒命暗影 `CORE_RLK_567`。这次施法后，Firestone 牌库栏的恩佐斯由 15 费变为 13 费。约 6:28 原生手牌显示古神主谋尤格-萨隆为 7 费，右侧追踪器同时给出牌名。约 6:33 在获得临时法力后，从原生手牌拖出并支付 8 费打出恩佐斯。该牌的亡语召唤减费也生效。第二张低语随后才抽到，未施放。 [施法及两次抽牌](https://www.bilibili.com/video/BV1oG1zziEPm/?t=208) · [两位古神的手牌与实际支付](https://www.bilibili.com/video/BV1oG1zziEPm/?t=388) · [画面收据](../target/coordination/overlay-removal/258741/arena-current/whispers-actual/native-cost-check.jpg)

按录像重建受控输入，258741 中英文生产解析均读回两次抽牌的顺序和 2 点法力支付。施法方的恩佐斯由在库 15 费变为 13 费，后续读入的手牌费用保留为 8 费。后来才识别的尤格-萨隆显示 7 费，新 `COST=7` 更新后仍是 7 费。另一方 15 费对照和第二张未施放低语均通过。实际录像提供施法、牌序和可见费用，回放的实体编号、对手视角和费用标签来自受控输入。5 项低语开发回归也通过。 [四组生产回放](../target/coordination/overlay-removal/258741/arena-current/whispers-actual/production-replay.log) · [低语定向测试](../target/coordination/overlay-removal/258741/arena-current/whispers-actual/whispers-tests.log)

12 月 2 日以 258741 的中英文卡库复跑标准、狂野、普通竞技场和地下竞技场，8 组均通过。受控结算后，缺少费用标签的克苏恩费用从 10 到 8，恩佐斯从 15 到 13，亚煞极从 9 到 7。4 项低语定向回归已纳入本轮 900 项通过的核心、牌库、重连、协同高亮和金标检查，另有 3 项按原标记忽略。 [低语回归](../crates/hm-core/tests/whispers_cost.rs) · [四模式输出](../target/codex-firestone-continuation/events-37.2/production-mode-probe.txt)

同日追加旧费用的复跑。四种赛制和两种语言均得出克苏恩 9→7、恩佐斯 13→11，结算中读到的克苏恩 8 费照常显示。定向用例还验证了两边拥有各自的减费、抽进手牌时补发旧费用、连续施放和结算后的真实同值费用更新。`hm-core`、`hm-data` 和 `hm-golden` 合计通过 2,552 项，11 项按原标记忽略。四模式输入从日志事件重建，37.2 原局仍待取证。 [中文回放](../target/coordination/overlay-removal/258741/whispers-observed-cost-production.log) · [英文回放](../target/coordination/overlay-removal/258741/whispers-observed-cost-production.enUS.log) · [定向回归](../crates/hm-core/tests/whispers_cost.rs)

## 345 个来源的两版运行对照

12 月 1 日用同一份 Firestone 归档参考卡库和 HearthMate 随包卡库 256589，对 345 个来源分别查询 11 个生成方职业及四种模式。两版 Firestone 均执行安装主包中的生成池、手牌推断及公共筛选，每版各返回 15,180 组生成池和 15,180 组手牌推断。HearthMate 走生产 `Tracker::dynamic_related_for`，使用双方同职业的固定开局、蔽影密探公开的当次结算职业、空起始牌表及各项目内置的竞技场轮换。真实选秀名单、其他对手职业及动态手牌状态仍按各自样本核验。

| 模式 | 组合 | 原始返回逐卡号相同 | 原始返回逐牌名相同 | 生成候选逐牌名相同 | 生成候选有差异 | Firestone 两版生成池变化 | Firestone 两版手牌推断变化 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 标准 | 3,795 | 3,468 | 3,468 | 3,479 | 316 | 0 | 0 |
| 狂野 | 3,795 | 167 | 3,219 | 3,230 | 565 | 0 | 0 |
| 普通竞技场 | 3,795 | 3,134 | 3,544 | 3,555 | 240 | 0 | 0 |
| 地下竞技场 | 3,795 | 3,134 | 3,544 | 3,555 | 240 | 0 | 0 |

「原始返回」两列直接比较 HearthMate 生产候选和 Firestone `dynamicPool` 返回的卡号与牌名。「生成候选」按 256589 英文牌名合并重印，并将钩手拖曳详情固定附带的火炮手 `CAP_107t` 计入召唤关联。两版各有且仅有钩手拖曳的 44 组生成池和手牌推断结果不同，差集均为该火炮手。HearthMate 宿主在关联牌返回它，两端发现海盗的候选逐牌名一致。死亡脚步 `CORE_CATA_009` 的推断也读取 `hero.classes[0]`，补齐此实际职业字段后，两版的两种回调在 44 组中逐卡号一致。蔽影密探 `CATA_614` 带实际结算职业的 44 组也一致。HearthMate 在对局中仍需要该次结算的职业标签或公开选项。 [蔽影密探证据](#蔽影密探的-44-组候选差异)

两端生成候选共有 55 个来源、1,361 个组合有牌名差异。按 256589 的类型、费用、身材、职业、种族、法术学派、符文和机制核对 Firestone 额外列出的同名卡号，每个都能找到这些字段及显示卡文一致的 HearthMate 候选。四张狂野牌名出现的原始卡文差异来自排版符号或内部代理标记。

| 差异依据 | 来源数 | 组合数 | 当前处理 |
| --- | ---: | ---: | --- |
| 普通随机生成禁配 | 23 | 550 | 差集是克苏恩的子嗣和乐队经理精英牛头人酋长，按精确卡号和禁配标签保留现有过滤。 [Q25 决议](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除) |
| 巨型直接召唤限制 | 9 | 110 | Firestone 多列巨型随从。保留直接上场限制和已有单卡例外。 [暴雪热修](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446/1) · [巨型规则](card-support-questions.md#q8-候选池遗漏r15) |
| 卡文、职业或分支已查明 | 16 | 546 | 包括苦工、龙眠净化者、收集者沙库尔、黑暗曙光、永时坚垒、新月仪式、口琴独演者等。逐卡对照保留原因和实盘覆盖。 [职业范围](#沙库尔与四个发现来源的职业范围) · [逐卡清单](firestone-shared-rule-checklist.md) |
| 初次对照中待确认实际结算 | 7 | 155 | 当时待确认六张牌的自身召唤或变形，以及奥术锁匠六组空职业候选。37.2 已修订两张随机召唤牌。 [逐项证据](#七个待核来源与手牌下次变形) |

口琴独演者 `ETC_028` 的两版回调都把数字职业交给要求职业名字符串的 Firestone 筛选函数。该函数用 `.length` 判断已知职业，导致 44 组都放入该赛制下的外职业奥秘。HearthMate 使用发动者的职业，职业候选为空时回退猎人。狂野猎人原局已见施放冰霜陷阱。随包卡库回归核对了四种模式下全部 11 个职业、我方和对手共 88 次查询的完整集合；外职业空池与有同伴时跳过战吼的实盘仍按原局取证。 [发现规则](https://hearthstone.blizzard.com/en-us/news/19932699) · [空奥秘池的设计师答复](https://pic.iyingdi.com/post/content/2021/01/30/812e49da-95c4-478c-aa56-f132694a1f3a.png) · [狂野猎人原局](https://www.youtube.com/watch?v=eKWfBBaf4EY&t=771s) · [生产回归](../crates/hm-golden/tests/rule_tables.rs)

复跑程序与逐组输出留在 `target/codex-firestone-continuation/`。`run-shared-firestone.cjs` 读取两版真实主包，`19.3.2-shared-hero.tsv` 和 `19.5.6-shared-hero.tsv` 保留两种回调的完整卡号。两版另在标准法师的 345 个来源关闭公共筛选缓存重跑，每版 690 个回调输出与全量执行逐项一致。`hammer-replay/src/bin/shared_candidates.rs` 走生产追踪器并导出 `hm-shared-current.tsv`。`compare-shared-candidates.py hm-shared-current.tsv --label current` 输出按模式和来源汇总的 `shared-pool-summary-current.json` 及逐职业双向差集 `shared-pool-differences-current.jsonl`。同名卡面的核查结果在 `shared-pool-reprints-corrected-hero.json`，钩手拖曳的宿主回包在 `target/coordination/overlay-removal/d63-hook-n-heave/hook-card-detail.json`。

## 七个待核来源与手牌下次变形

初次用 HearthMate 和 Firestone 19.3.2、19.5.6 的实际候选函数，以 256589 同期卡库重算标准、狂野、普通竞技场和地下竞技场。每个来源覆盖 11 个职业 × 4 个赛制，合计 308 组。下表保留当时按英文牌名合并重印后的差异。擎天雷龙和玛润已按随后查到的[暴雪随机召唤答复](#随机召唤的同卡号与回溯形态)修正。

| 来源 | 有差异的组数（每项共 44 组） | 差异及还缺的证据 |
| --- | ---: | --- |
| 擎天雷龙 | 22 | 原先的差异是 HearthMate 多列雷龙自身。37.2 已按官方说明移除。 |
| 阿莱纳希 | 22 | 唯一差异是 HearthMate 列出阿莱纳希自身。需要能把打出的阿莱纳希与手中某张随从变成阿莱纳希的那次变形对应起来。 |
| 奥术锁匠 | 34 | Firestone 均返回空池，HearthMate 列法师奥秘。28 组符合设计师说明；余下 6 组是潜行者、圣骑士在标准及两种竞技场的空职业池，缺能看清实际发现选项的原局。 |
| 玛润 | 11 | 原先狂野 11 组中 Firestone 多列老巨鳍、HearthMate 多列玛润。37.2 已移除玛润自身，老巨鳍仍按服务端热修排除。 [暴雪热修原文](https://us.forums.blizzard.com/en/hearthstone/t/3143-patch-notes/141949) |
| 敦霍尔德卧底、黑色沼泽卧底 | 各 11 | 两者唯一差异都是 HearthMate 在狂野列出来源自身。各待同一实体变回自身的游戏记录。 |
| 海加尔山卧底 | 44 | HearthMate 在狂野另列自身。Firestone 另列的克苏恩的子嗣、乐队经理精英牛头人酋长均带禁止普通随机生成标签。是否能变成自己仍待原局。 |

最初在擎天雷龙、阿莱纳希、玛润和三张卧底的同名候选卡图上标记「能否出现同名牌待确认」。玩家已经召出的实体按日志显示，保留重复召唤及实际身材。构建 256589 下，用 11 个职业分别查询四种赛制与双方视角。每一侧，狂野有 66 组显示这条标记（六张牌各 11 组），标准有 22 组（擎天雷龙和阿莱纳希各 11 组），两个固定竞技场池均为零。另用核心版虚无行者（CORE_BT_321）作对照，四种赛制均无此标记。37.2 晚间修订后，该标记用于阿莱纳希和三张卧底的自身变形候选。

12 月 1 日追加生产卡库回归，七个来源按 11 个职业、四种模式和双方查询共跑 616 次。逐项锁住六种自身标记的范围、玛润排除 `TSC_962`，以及奥术锁匠使用职业池或空池时回退法师池的完整名单。四种模式分别有 9、7、9、9 个职业回退，合计 34 组。 [生产卡库回归](../crates/hm-golden/tests/rule_tables.rs)

另在离线环境执行了 Firestone 19.5.6 主包的实际筛选和这七个模块的两个回调。308 组中每组的生成池和手牌推断输出一致。按 256589 英文名与 HearthMate 当时的生产候选对照，153 组一致、155 组有差。用于复跑的脚本和三份输入输出留在 `target/codex-firestone-continuation/`，其中 `firestone-19.5.6-seven-diff.json` 列出每个职业和模式的两端差集。竞技场使用包内固定赛季名单，实时出牌和选择取证条件见上表。

12 月 2 日先用 37.2.0.258741 随包卡库和 Firestone 19.5.8 复跑同样的 308 组。HearthMate 中英文结果逐卡号一致，Firestone 生成池和手牌推断两种回调逐组一致。召唤规则修订前按卡名为 153 组一致、155 组有差，逐组差集与 256589 相同。 [修订前的 37.2 逐组证据](../target/coordination/overlay-removal/258741/seven-current-audit/comparison.json)

### 自身候选规则的官方依据

- 18.0.1 热修分别公告 “Discover cards can no longer Discover themselves.” 和 “Cards that ‘generate a random card’ can no longer generate themselves.” 同帖补充暗影视界 `UNG_029` 可从自己当时的牌库发现另一张。Celestalon 在原帖里将发现的这次修改限定在从全部或部分收藏牌中取选项，并列出手牌、牌库、死亡记录等已有记录的发现未受这次修改影响。该论坛主题共 125 条公开帖子，首帖为唯一官方发言。 [18.0.1 蓝贴](https://us.forums.blizzard.com/en/hearthstone/t/1801-server-hotfix/39314/1) · [Celestalon 原帖](https://x.com/Celestalon/status/1294046293631762432)
- 已有记录也有单张牌的限制。34.6 在竞技场修了相似曾识 `TOT_108` 可以发现自身的问题，37.2 卡文仍从本局已打出法术中发现复制，连击时再从已打出的随从中取一张。31.2 单独修了灵魂唤醒者 `GDB_468` 在特定情况下复活自己，37.2 卡文要求另一个友方亡语随从。37.0.2 的狗头人幻术师 `LOOT_412` 则由召唤手牌复制改为召唤手牌里的实体，再设为 1/1。 [34.6 公告](https://news.blizzard.com/en-us/article/24242740/34-6-patch-notes) · [31.2 公告](https://hearthstone.blizzard.com/en-gb/news/24163459) · [37.0.2 公告](https://hearthstone.blizzard.com/en-us/news/24307311)
- 28.0 修复部分卡牌发现自身的其他系列版本，28.4 又修复了部分有多个版本的狂野卡牌发现另一印次。37.2 的 `UNG_941` 与 `CORE_UNG_941` 是一组同名重印。三张卧底各自带同名 `e2` 附魔，那些实体的类型为附魔，候选表仅计随从。 [28.0 公告](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes) · [28.4 公告](https://hearthstone.blizzard.com/en-us/news/24046221/28-4-patch-notes) · [37.2 中英文卡号对照](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/self-candidate-review-258741.json)
- 16.0 的进化说明给出过同名变形的例子。没有合格的 26 费随从时，进化 `OG_027` 把目标希尔瓦拉 `TRL_300` 变成另一个希尔瓦拉。32.2 随后明确，进化超过 10 费的随从时从原费用随机选择，结果可以与目标同名。HearthMate 已有该进化费用分支及回归。阿莱纳希和三张卧底的手牌变形仍待同次结算证据。31.4.3 另修了玛润 `SC_013` 在狂野召出老巨鳍 `TSC_962`。 [16.0 进化说明](https://hearthstone.blizzard.com/en-gb/news/23239986) · [32.2 进化规则](https://hearthstone.blizzard.com/en-us/news/24198086) · [进化费用回归](../crates/hm-core/src/tracker/relative_pools.rs) · [31.4.3 热修](https://us.forums.blizzard.com/en/hearthstone/t/3143-patch-notes/141949/1)
- 按卡名召唤与按实体复制均有独立的卡文。32.2.4 将原版萨隆苦囚 `ICC_466` 从召唤本随从的复制改为召唤一个萨隆苦囚。37.2 卡库仍分别记载原版和核心版这两种卡文。两者的目标均由卡面指定。 [32.2.4 公告](https://news.blizzard.com/en-us/article/24204920/32-2-4-patch-notes) · [37.2 卡表对照](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/self-candidate-review-258741.json)

共享规则更新后，用 37.2 中英文生产卡库复核狂野双方详情。旅社谍战 `WORK_004` 排除自身，远古雕文 `UNG_941` / `CORE_UNG_941` 及熔火符文 `TTN_477` / `TTN_477t1` 分别排除同名印次或锻造前形态。暗影视界仍列出已知牌库里的另一张暗影视界。共 22 次生产查询通过。另有 35 项规则表检查和 64 项来源回归通过，覆盖相似曾识从已打出的法术中排除自己、牌库和墓地的已有记录，以及已公开产物按日志如实显示。 [生产查询回执](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/self-policy-production.log) · [来源回归](../crates/hm-core/tests/d64_creator_parent.rs)

下表计修订后 HearthMate 候选含精确来源卡号的组数，每种模式查询 11 个职业。Firestone 19.5.8 的共用筛选用根卡号排除来源，六张在其四种模式均未列出同名来源。候选对照记录两端推断，服务器结算继续按原局核验。 [修订前卡表和双语复跑](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/self-candidate-review-258741.json) · [修订后逐组回执](../target/coordination/overlay-removal/258741/official-random-summon/candidate-receipt.json)

| 来源 | 标准 / 狂野 / 普通竞技场 / 地下竞技场 | 现行规则或核对同名结果所需证据 |
| --- | --- | --- |
| 擎天雷龙 `DINO_431` | 0 / 0 / 0 / 0 | 亡语召唤至少 5 费的嘲讽随从，排除自身的精确卡号。 [官方依据及修正](#随机召唤的同卡号与回溯形态) · [亡语和安息原局](#擎天雷龙的亡语与安息复活) |
| 玛润 `SC_013` | 0 / 0 / 0 / 0 | 战吼随机召唤四个鱼人，排除自身的精确卡号。狂野老巨鳍继续按热修排除。 [官方依据及修正](#随机召唤的同卡号与回溯形态) · [历史战吼](#玛润战吼的具名召唤结果) |
| 阿莱纳希 `EDR_493` | 11 / 11 / 0 / 0 | 对照已打出的战吼实体与被改写的手牌实体。后者变为 `EDR_493` 且保留原费用和身材。 [历史战吼](#阿莱纳希的新增战吼取证) |
| 敦霍尔德卧底 `WON_026` | 0 / 11 / 0 / 0 | 记录该牌触发变形时同一手牌实体变为 `WON_026` 并获得剧毒。 [历史变形](#敦霍尔德卧底变成恐鳞) |
| 黑色沼泽卧底 `WON_039` | 0 / 11 / 0 / 0 | 记录该牌触发变形时同一手牌实体变为 `WON_039` 并获得法术伤害 +1。 [历史变形](#黑色沼泽卧底在同一局里的三次变形) |
| 海加尔山卧底 `WON_077` | 0 / 11 / 0 / 0 | 记录该牌触发变形时同一手牌实体变为 `WON_077` 并获得潜行。 [历史变形](#海加尔山卧底在同一轮竞技场的两次变形) |

12 月 1 日扩查 359 份按内容去重的工作区日志或回放 XML，并检查本机当前日志。已有可核实的结果包括擎天雷龙的亡语召唤、玛润战吼的四张鱼人、阿莱纳希改写的手牌，以及两张卧底的连续变形。海加尔山卧底旧局的实体 48 是黄金狗头人改写成 `TTN_752`。本次仍无一条实际结算把六个来源之一与自身结果直接关联。 [玛润原局](#玛润战吼的具名召唤结果) · [阿莱纳希与海加尔山卧底原局](#阿莱纳希的变形结果与三张手牌的协同高亮) · [敦霍尔德卧底](#敦霍尔德卧底变成恐鳞) · [黑色沼泽卧底](#黑色沼泽卧底在同一局里的三次变形)

阿莱纳希及三张卧底的同名变形候选显示待确认。普通复制、复活、其他来源改写和连续入手均按各自的结算记录。 [新增狂野变形原片](#阿莱纳希在一局狂野中的七张变形结果) · [卧底选秀与现版取证](#三张卧底首次入手与变形后的悬停)

本轮以 `258741` 现行规则各跑 176 组中英文候选，与 Firestone 19.5.8 的同卡号输出核对。阿莱纳希在标准与狂野各有 11 组列出自身，三张卧底分别只在狂野有 11 组。两种竞技场均无自身候选。另复跑了 48 组暗置和公开结果。历史 `29349` 的变色龙卡米洛斯会把同一实体连续变成同一个已复制牌面，也曾变回本体，这两种事件来自复制对手手牌的附魔，四张随机收藏牌变形牌的结算仍待各自原局。 [逐组候选、公开结果与历史原件](../target/codex-firestone-continuation/actual-evidence/dec3-transform-origin/observations.json)

#### 37.2 收藏池候选修正与重建

在 `258741` 中英文生产入口各检查 7,348 组候选。对可出现同名候选的 109 个来源逐项比对改动前后，26 个来源共移除 436 条自身或同名重印候选，其余候选集合无增减。`AT_033` 与 `WON_071`、`OG_330` 与 `WON_317` 双向使用精确重印卡号。已核定的六个加基森印次也移到手写规则，重建时保留重印排除。红宝石的升级印次和熔火符文的锻造印次排除收藏原版。相似曾识按 34.6 的具名修复排除自己，并保留本局记录里的其他法术与随从。 [逐职业差集和所有受影响卡号](../target/coordination/overlay-removal/258741/self-source-audit/candidate-receipt.json) · [生成器重建回执](../target/coordination/overlay-removal/258741/self-source-audit/generator-final.json)

独立运行生产入口各 4,972 组中英文查询，对照改动前同来源的 4,796 组，确认发生变化的 436 组各只移除一条同名卡号。 [独立复核回执](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/shared-self-policy-verified.json)

Firestone 19.5.8 的原始候选和暗牌回调各用两种语言跑了 68 个来源的 2,992 组输入。两端对应组均排除来源及同名重印。旅社谍战 `WORK_004` 的 44 组都排除了自身，原来多出的 30 组全部消失。现版的 40 组差异只涉及奥术封印 `BE_EVENT_106`，构建 `258741` 的 `DONT_PICK_FROM_SUBSETS` 仍用于普通生成禁配。受控日志回归确认已公开的洗入牌、立即抽牌与后续亮牌仍按原实体和来源展示。 [Firestone 逐组比对](../target/coordination/overlay-removal/258741/self-source-audit/candidate-receipt.json) · [公开产物回归](../crates/hm-core/tests/d64_creator_parent.rs) · [普通禁配决议](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除)

`build-genpool` 按子句区分收藏池随机获得、随机召唤和直接施放。明确指定本职业的获取效果遇到空池时，继续使用原职业范围。现版卡库离线重建报告保留三项先前已知的差异，分别是两个已由手写规则覆盖的重复项和遗物之王的独立职业规则。 [更新的生成器](../xtask/src/tasks/build_genpool.rs) · [重建差集](../target/coordination/overlay-removal/258741/self-source-audit/generator-final.json)

### 37.2 候选表重建回归

使用 `258741` 固定版卡表离线重建候选表，再由生产卡库和详情入口读取结果。修复前中英文各 132 组查询中，各有 110 组出现以下差异。三条规则现保留在手写段，重建报告为 0 新增、0 移除、0 改写。再次载入重建产物，两个语言的全部候选和池存在状态逐组恢复。 [重建前后逐组对照](../target/codex-firestone-continuation/actual-evidence/dec3-generation-rebuild-drift/receipt.json) · [重建报告](../target/codex-firestone-continuation/actual-evidence/dec3-generation-rebuild-drift/rebuild-after-report.json)

| 来源 | 修复前重建结果 | 现行规则 |
| --- | --- | --- |
| 魔网地图 `MEND_505` | 四模式共 44 组失去候选 | 保留迸发魔网、晶化魔网和魔网枢纽三个固定卡号 |
| 游侠队长奥蕾莉亚 `TIME_609t1` | 非可收藏衍生牌，四模式共 44 组失去候选 | 继续按实际职业和赛制查询法术发现池 |
| 列王遗宝 `TLC_334` | 标准 11 组多列莎拉达希尔，狂野 11 组还多列太阳之井 | 职业法术费用至少 8。Firestone 19.5.8 的该牌回调也明确排除中立 |

北京时间 12 月 3 日 10:44 实取的构筑发现汇总仍标为 `256589`，列王遗宝累计 56,868 局，莎拉达希尔与太阳之井均未出选。同期竞技场汇总没有列王遗宝的条目，两份汇总都尚未切到 37.2。 [公开构筑统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [版本和逐牌计数](../target/codex-firestone-continuation/actual-evidence/dec3-generation-rebuild-drift/public-discovery-freshness.json)

### 三张法术的随机施法候选

Cora Georgiou 确认万灵之召 `REV_365` 不会随机施放自身，Ryan Masterson 给尤格-萨隆的谜之匣 `ULD_216` 答过同一问题。原帖链接和回复由当期报道与讨论保存。历史原始 XML 另读到万灵之召的五次效果和谜之匣的一次效果，按父动作和创建者实体确认直接施放的法术。现版候选以 `258741` 卡库复跑，历史记录只用来核对旧局的实际结算。 [万灵之召答复及存档](https://outof.games/news/5080-hearthstone-designer-cora-georgiou-shares-insights-on-convoke-the-spirits-gameplay-prioritization-more/) · [谜之匣答复及存档](https://www.hearthpwn.com/forums/hearthstone-general/card-discussion/235017-new-mage-card-puzzle-box-of-yogg-saron) · [旧局实体与哈希](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/historical-cast-observations.json)

匣中古神 `TOY_372` 的 2024 年 5 月官方服务器测试施放了 3,468 次。统计图的 58 个卡号合计 17,340 个产物，来源 DBF `103270` 出现零次。测试未注明服务器构建。对应时期的 `199503` 与 `258741` 双语卡表逐字段对照，印刷费用从 8 降至 7，随机施法与无随从时的 5 费下限文字一致。Firestone 19.5.8 明确在有、无随从的两种分支都排除这个来源，共复跑 88 组。`258741` 的服务器实战仍待对应局。 [暴雪测试答复](https://www.reddit.com/r/hearthstone/comments/1cysbsq/possible_yogg_in_the_box_bug/) · [官方统计原图](https://i.imgur.com/pwu9zWD.png) · [34.6 费用调整](https://hearthstone.blizzard.com/en-gb/news/24242740/34-6-patch-notes) · [逐卡频次](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/toy-372-official-server-rolls.json) · [双语版本对照](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/toy-372-version-comparison.json)

用 `258741` 的标准、狂野、普通竞技场和地下竞技场生产入口，每种语言完成 440 组修前修后对比。狂野下，`REV_365`、`CORE_REV_365`、`ULD_216` 和 `TOY_372` 各 11 组仅删除自身或同名印次。尤格-萨隆 `OG_134` 的狂野候选仍含这三张。匣中古神另有双方五种牌库状态共 80 组通过，确认无随从时仍选 5 费及以上。Firestone 的万灵之召回调也排除自身，按卡名仅另列带禁配标记的奥术封印。 [生产候选及差集](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/candidate-receipt-all-three.json) · [牌库状态回执](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/yogg-box-after.json) · [Firestone 回调结果](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/firestone-enUS.tsv)

炉石团队在《逃离紫罗兰监狱》答疑中确认，快刀乱斩 `JAIL_500` 禁止随机生成，点名了尤格-萨隆和谜之匣。`258741` 仍有标签 `676=1`。四种模式下两张来源各查询 11 个职业，中英文各 88 组，所有候选均排除快刀乱斩，并保留符合条件的潜行者法术。另以 16 组双语受控回放确认，快刀乱斩成功施放后进入同侧星空投影球的候选，反制时排除。 [官方原答](https://www.reddit.com/r/hearthstone/comments/1tux9zu/comment/or9s5u1/) · [双语卡面与标记回执](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/carddefs-258741-and-tag676.json) · [重复施法回放](../target/codex-firestone-continuation/actual-evidence/dec3-random-cast-self/q25-spell-history.json)

### 随机召唤的同卡号与回溯形态

暴雪客服 Tyrskorn 在 2026 年 1 月 7 日答复钟表先生克劳沃斯的竞技场报告时写道 “cards can’t summon their own exact copy”，并说明不同回溯次数的形态可以互相召唤。论坛原始响应将第 5 楼标为 `staff: true`，主组为 `cs-support-sse`。当前 `258741` 卡表仍将 `TIME_038`、`TIME_038t1`、`TIME_038t2`、`TIME_038t3` 分为四个卡号。现行暴雪卡库与固定卡表都显示原版三次回溯。 [暴雪客服原帖](https://us.forums.blizzard.com/en/hearthstone/t/mister-clocksworth-summons-itself/156012/5) · [论坛结构化原文](../target/coordination/overlay-removal/258741/official-related-pages/156012-clocksworth.json) · [现行暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/120646/) · [37.2 CardDefs](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef)

34.0 曾公告将原版回溯从三次改为两次。1 月原帖截图无法分辨两只的确切回溯次数，官方答复确认了不同形态可以互召。37.2 候选按该版卡表的四个精确卡号生成。 [34.0 公告](https://hearthstone.blizzard.com/en-us/news/24243857/34-0-patch-notes)

HearthMate 按同一规则排除擎天雷龙 `DINO_431`、玛润 `SC_013` 等从收藏池随机召唤的来源本身。钟表先生的四种形态各排除自己，保留同一赛制中的另外三种形态。Firestone 19.5.8 对四种形态都用原版卡号筛选，候选里没有这四个卡号。重建器按效果区分随机召唤、直接施放、随机获得和召唤牌库里的已有实体。86 条自动规则只改变自身排除，另有七条手写规则应用同一政策。阿莱纳希和三张卧底的自身变形候选暂按待确认显示。 [生产候选回归](../crates/hm-golden/tests/rule_tables.rs) · [自动规则改动](../target/coordination/overlay-removal/258741/official-random-summon/generator-applied.json) · [Firestone 回调回执](../target/coordination/overlay-removal/258741/official-random-summon/firestone-enUS.tsv)

用 `258741` 中英文生产入口各跑 4,444 组，结果逐卡号相同。18 个来源的 440 组有变，共移除 308 条来源候选，新增的 396 条全部是钟表先生的不同回溯形态。擎天雷龙的 22 组差异全部消除。玛润在狂野的 11 组仍与 Firestone 差一张老巨鳍 `TSC_962`，按 31.4.3 热修保留这项排除。此前七项的 308 组按牌名现为 175 组一致、133 组有差异。 [逐组卡号与旧基线对照](../target/coordination/overlay-removal/258741/official-random-summon/candidate-receipt.json) · [31.4.3 热修](https://us.forums.blizzard.com/en/hearthstone/t/3143-patch-notes/141949/1)

三份早期标准原始日志用 `258741` 中英文卡库复跑，仍将焦油暴君 `TLC_605`、扭曲畸怪 `CATA_206` 各归到实际触发的雷龙亡语，圣地卡拉赞 `TIME_890t2` 召出的雷龙归于圣地卡拉赞。37.2 的实际产物继续按同局日志登记。 [六次原始日志复跑](../target/coordination/overlay-removal/258741/official-random-summon/atlasaurus-replay.log)

该次随机召唤修订的 `hm-core` 与 `hm-golden` 共 1,658 项通过、5 项按原标记忽略。Clippy 与桌面宿主开发检查通过。 [全量测试](../target/coordination/overlay-removal/258741/official-random-summon/core-golden.log) · [Clippy](../target/coordination/overlay-removal/258741/official-random-summon/clippy.log) · [宿主检查](../target/coordination/overlay-removal/258741/official-random-summon/app-check.log)

补查手写规则时，用 258741 中英文卡库和受控事件复现了 13 个随机召唤来源，以及深空策展人 `GDB_311` 的随机入手。刺牙按 5 攻，钢铁舞者按武器 4 攻，地塑师伊普按 8 护甲，星术师按打出后 7 张手牌，法奥瑞斯国王按手中的 10 费法术，店铺奸商按可用的 3 点法力。其余条目按印刷费用、手中同费法术或死亡随从的费用判定。两种语言各跑 120 组，候选卡号逐组一致。每语言有 62 组仅去掉一个来源卡号或其核心印次，标准、狂野、普通竞技场和地下竞技场分别为 10、28、12、12 组。琥珀守卫 `TIME_052` 的过去池对照未出现来源。改动只涉及这 14 个手写来源，均在 345 项固定对照范围之外。 [手写规则](../data/rules/genPool.json) · [前后候选与触发费用](../target/codex-firestone-continuation/actual-evidence/dec2-2134-hold-arena/manual-372-receipt.json) · [双方星术师回归](../crates/hm-core/tests/r12_baseline_fixes.rs) · [随机获得公告](https://us.forums.blizzard.com/en/hearthstone/t/1801-server-hotfix/39314/1)

店铺奸商 `CATA_EVENT_400` 与禁忌畸变 `OG_101` 的我方手牌候选原先只在卡牌为 0 费时出现。现按日志中的卡牌实际费用、临时法力和已用法力，计算打出后可供效果消耗的法力。两张都只为已确认的正数剩余法力计算召唤池。店铺奸商的两组受控输入分别是付 3 费后余 4 费、卡牌改成 2 费后打出余 5 费，候选读取对应费用档。被加到 2 费的禁忌畸变余 4 点也通过。零剩余、付款类型未知和已离手的战吼仍需实际结算才能显示结果。 [店铺奸商官方卡面](https://hearthstone.blizzard.com/en-us/cards/130005/) · [暴雪预备机制](https://hs.blizzard.cn/news/24276664/) · [费用场景](../crates/hm-golden/tests/card_support.rs)

12 月 3 日全量金标抓到店铺奸商付清法力后，手牌提示误列 0 费随从。恢复两张消耗法力召唤牌的正数门槛。随心口袋按剩余法力发现时仍可列 0 费。Firestone 19.5.8 的店铺奸商展示函数会把付不起或刚好付清的成本都钳到 0，公开 `256589` 汇总只有一局且无具名产物。暴雪卡面写明按消耗法力召唤，258741 剩余零法力时的场内产物仍待原局。现有金标的付 3 余 0、付费后还有法力，以及随心口袋的零费发现都已通过。 [修前金标](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/core-golden-serial.log) · [修后 22 项金标](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/remaining-mana-final.log)

### 擎天雷龙的亡语与安息复活

- 2025 年标准录像的 30 张起始牌表含两张 DBF 118656。11:50.8 右侧的擎天雷龙耗尽生命，11:52.3 原位置出现 4/5 暮光灵媒师 `VAC_423`。玩家随后在 11:53 施放安息 `VAC_457`，到 11:59 新的 5/10 擎天雷龙已经在场。两次结算都有可定位画面，亡语产物由牌面身材和肖像确认。 [亡语原片](https://www.youtube.com/watch?v=9XEGSVqsWsE&t=710s) · [安息原片](https://www.youtube.com/watch?v=9XEGSVqsWsE&t=712s) · [暮光灵媒师卡牌库](https://hearthstone.blizzard.com/en-gb/cards/106724-twilight-medium/)
- 两段标准录像另有可定位的同名牌。you Reka 的起始牌表含两张，9:20 展开手牌，9:24 打出。Christian Hearthstone 的牌表含一张，14:30 二选一出现擎天雷龙，14:37 可见选择后手牌。这两条分别登记为手牌打出与从选项入手。 [手牌打出](https://www.youtube.com/watch?v=cGKltraoaL4&t=560s) · [选择入手](https://www.youtube.com/watch?v=yD7fgalQMJQ&t=870s)
- 历史标准原始日志 build `255790` 记录了两次亡语。1 号玩家的实体 253 在 83909–83943 行召唤实体 292 焦油暴君 `TLC_605`。2 号玩家的实体 274 在 394712–394749 行召唤实体 312 扭曲畸怪 `CATA_206`。同局的实体 274 则于 389014 行由圣地卡拉赞 `TIME_890t2` 的实体 55 召唤。中英文生产回放逐次验证来源、控制方及独立的入场实体。两次亡语产物均在现版标准候选，暮光灵媒师在现版狂野候选。收据为 `atlasaurus-production.txt`。
- 随机召唤修订前，以 `258741` 生产卡库对擎天雷龙和阿莱纳希复跑四种模式和 11 个职业，每种语言 88 组，两种语言所得卡号集合一致。双语查询、九张狂野产物及两张历史标准产物的现行资格见 `target/codex-firestone-continuation/actual-evidence/dec2-printings/` 中的 `self-candidate-*.tsv` 和结算记录。规则表 35 项、阿莱纳希实体归属与费用回归 3 项均通过。晚间再按暴雪答复及生产复跑排除雷龙亡语的自身候选。 [阿莱纳希新增结算](#阿莱纳希的新增战吼取证) · [雷龙修订回执](#随机召唤的同卡号与回溯形态)
- 20:24 对按内容去重的 845 份原始日志、回放及输入搜索 `DINO_431` 和玛润 `SC_013`。雷龙的三份原始记录都是 `255790` 标准天梯，两份首先公开手牌实体 209、253，第三份由圣地卡拉赞实体 55 创建雷龙 274。玛润两份带数值构建的原始日志属 `223542` 和 `226021` 的旧标准环境。此批原局证实其他随从的召唤归属。 [逐文件、构建及来源事件](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/atlasaurus-grunty-raw-log-search.json) · [玛润历史实际战吼](#玛润战吼的具名召唤结果)
- Firestone 上一补丁的五份标准牌表含擎天雷龙，控制牧两份、偷牌牧三份，共 322 局。该批只提供牌表和场次，可以用来筛选原片。狂野两份含玛润的牌表都是鱼人任务骑，共 210 局。 [逐份牌表、更新时间和场次](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/source-deck-archetypes.json)
- 用 `258741` 中英文卡库完整复跑三份 `255790` 原始对局。实体 209 入场后先后攻击两张随从，原局结束前未录到其亡语。第 31,145 和 36,403 行的两次亡语分别新建实体 292 和 312，后续 `FULL_ENTITY - Updating` 重报同一编号，双语生产入口均只记一次实际召唤。两个版本的雷龙、圣地卡拉赞及两个产物的相关卡文、费用、身材、种族和机制一致。观察到同名牌上场时，按新实体的创建者区分亡语、复活与其他召唤来源。 [六次生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/atlasaurus-native-production.log) · [卡表版本对照](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/atlasaurus-version-comparison.json)
- 按控制牧和偷牌牧继续追原片。Patrix01 在北京时间 12 月 2 日 20:00 发布的控制牧录像有两份公开牌组码，12 月 1 日偷牌牧录像的码与其中一份相同。三次解码均未在主牌中找到 DBF `118656`。公开页面给出发布时间，画面中的实际构建仍待核实。11 月 22 日直播的 2:29:20 可看清擎天雷龙收藏卡面，右侧已入组的四张里没有它，2:29:30 仍为同四张。该处只提供收藏和组卡画面。 [控制牧原片与牌表](https://www.youtube.com/watch?v=cYrM47LxzHk) · [偷牌牧原片](https://www.youtube.com/watch?v=i2wCOxZ-sWU) · [收藏画面](https://www.youtube.com/watch?v=2yJC9GceJIk&t=8960s) · [牌表解码回执](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/patrix-exact-decks.json)

### 奥术锁匠的空职业池取证

- 复核 Celestalon 2021 年对套圈圈的答复。玩家询问本职业卡池无奥秘时为何得到法师奥秘，答复说明无指定职业的奥秘效果先按当前职业取牌，无该职业奥秘时取来源牌职业。答复未举出圣骑士或潜行者因轮换而无奥秘可选的结算。 [设计师答复截图](https://pic.iyingdi.com/post/content/2021/01/30/812e49da-95c4-478c-aa56-f132694a1f3a.png)
- 用 build 29933 收藏牌表按 2019 年 4 月 9 日公布的轮换重算。奥术锁匠 `GIL_116` 在标准和那一期普通竞技场均有资格进入本赛制的生成池。潜行者的三张奥秘都随狗头人与地下世界退出，标准有 6 张法师奥秘、7 张圣骑士奥秘，普通竞技场分别有 7 张和 8 张。2019 年 6 月 3 日普通竞技场再轮换，移出女巫森林。该时段的标准潜行者和 4 月 9 日至 6 月 3 日轮换前的普通竞技场潜行者适合检索空池战吼。 [29933 收藏牌表](https://api.hearthstonejson.com/v1/29933/enUS/cards.collectible.json) · [暴雪 4 月轮换](https://hearthstone.blizzard.com/en-us/news/22938499) · [暴雪 6 月轮换](https://hearthstone.blizzard.com/en-us/news/22990355)
- 2019 年 7 月 29 日的标准天梯 `WBHzm4a6YHjx3U8ss6adKA.xml` 中，潜行者用女巫跟班 `DAL_615` 将实体 58 变成奥术锁匠。锁匠留在场上，未再次打出。9 月 19 日的狂野好友对局 `YPY2L9beN6FzbPbye6Co5P.xml` 中，法师两次正常打出锁匠。转换后通过生产日志解析器读回实体 63 和 60 各三张法师奥秘，原始选择记录分别选了 `AT_002` 和 `EX1_287`。这两份回放可核实来源与选择链，六组空职业池的实选仍缺。原始 XML 在 `target/firestone-public-game-logs/`，回放探针在 `target/codex-firestone-continuation/hammer-replay/src/bin/keysmith_replay.rs`。
- 2018 年 10 月 27 日标准天梯的原始 XML 为 build `27358`。法师玩家 1 两次打出锁匠，对面是潜行者。两次选择都对法师公开，新奥秘都由法师控制。生产解析器读回了两组实际选项和入区关系。 [HSReplay 原局](https://hsreplay.net/replay/zQkMTrK9cvJBdjvs6Agn8U)

| 锁匠来源 | 原局三选一（按显示顺序） | 实选及战场去向 |
| --- | --- | --- |
| 实体 12 · 选择 3 | 蒸发 `EX1_594`（164）、镜像实体 `EX1_294`（165）、扰咒术 `tt_010`（166） | 选 164。新实体 167 为蒸发，`ZONE=SECRET`、`CONTROLLER=1`、`CREATOR=12`。 |
| 实体 156 · 选择 4 | 寒冰护体 `EX1_289`（253）、爆炸符文 `LOOT_101`（254）、法术反制 `EX1_287`（255） | 选 254。新实体 256 为爆炸符文，`ZONE=SECRET`、`CONTROLLER=1`、`CREATOR=156`。 |

- 37.2（build `258741`）的标准和两种竞技场固定牌池均无 `GIL_116`，三种模式下两端的琥珀守卫 `TIME_052` 候选都包含它。标准潜行者可用欺诈之网 `EDR_523` 收回召出的锁匠，标准圣骑士可由对方潜行者用暮光主母 `CATA_201` 将锁匠弹回，两种竞技场可用中立沙龙酒仙 `WW_423`。已用生产查询验证两个语言各六组路线。潜行者和圣骑士的琥珀守卫池分别有 3,071 和 3,068 张。 [琥珀守卫](https://hearthstone.blizzard.com/en-us/cards/120951-amber-warden/) · [暮光主母](https://hearthstone.blizzard.com/en-us/cards/123072-twilight-mistress/) · [沙龙酒仙](https://hearthstone.blizzard.com/en-us/cards/101871)
- 六组回退中，Firestone 19.5.8 都给空池。HearthMate 的标准候选是 `CORE_BAR_812`、`CORE_EX1_287`、`CORE_EX1_289`、`CORE_LOOT_101`、`END_024`、`JAIL_315`。两种竞技场用 `DEEP_000`、`WW_422` 替换 `JAIL_315`，共 7 张。狂野潜行者 13 张、圣骑士 15 张，两端逐卡号一致。六组仍待能定位施法方和同次发现或暗置的原局。对手视角按实际公开的选项和后续揭示逐个登记。
- Firestone 卡牌页公布的构筑聚合收录锁匠 631 局及 38 个结果卡号，竞技场聚合无此来源。两份文件的构筑和竞技场 build 都是 `256589`，聚合未附逐局出牌方、赛制子类和实际入区。它们可提供检索线索，六组 37.2 回退继续按原局取证。 [构筑发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)
- 当战吼在出牌块结束前把第五张奥秘放进场，已用牌曾读到结算后的五个奥秘位，误将这次战吼显示为零候选。现在从同次出牌块的开头读取出牌方的奥秘位。受控日志回归覆盖狂野法师、标准潜行者、地下竞技场圣骑士，从四格打到五格、满五格再打出及后来释放奥秘位三种状态，暗置的奥秘仍保持未知。神圣遗物学会研究员（`WW_432`）也按出牌前的状态排除当时已经生效的奥秘。相关 `hm-core` 和 `hm-golden` 检查共 897 项通过，3 项按原标记忽略。 [锁匠奥秘位回归](../crates/hm-core/tests/secrets_counters.rs) · [研究员回归](../crates/hm-core/tests/r12_rule_data.rs)

#### 对手奥秘的公开范围

- 新取回的 2019 年 7 月 25 日标准天梯原局为 build `31761`。2 号潜行者的学术剽窃实体 47 和 37 各洗入十张牌，原始 XML 中可辨识的实体均未出现 `GIL_116`。本机日志、公开归档和仓库样本的 834 份去重载荷也只命中先前登记的三局和其中一局的转换日志。已洗入但身份始终未公开的实体仍记为未知。 [标准原局](https://hsreplay.net/replay/6h7KVtsvuBrNnCerLpEgEG) · [对局录像](https://www.youtube.com/watch?v=WE0vYuSpGQM)
- 两局历史普通竞技场的对手都从手牌打出锻造后的泰坦锻造陷阱 `TTN_302t`。记录者为 1 号玩家，施法与选择方为 2 号玩家。四次选择的 `Choices` 只列三个实体编号。`ChosenEntities` 记录选中的编号后，未选的两张在进入墓地区时公开卡号，实选实体无卡号进入 `SECRET`，同次结算的 `DISPLAYED_CREATOR` 指回来源。实选牌名在触发时才随同一实体的 `ShowEntity` 公开。 [190416 原局](https://hsreplay.net/replay/mDJgwjicBPy83n6BzSbEUr) · [189384 原局](https://hsreplay.net/replay/QdHjcV8fwXJMkRqRp9X2Av)

| 构建与来源实体 | 选择及结算时公开的未选项 | 暗置实体及触发时公开的实选 |
| --- | --- | --- |
| `190416` · 108 | 选择 4 · 法术反制 `CORE_EX1_287`（119）、爆炸符文 `CORE_LOOT_101`（117） | 118 · 火焰结界 `ULD_239` |
| `190416` · 108 | 选择 5 · 法术反制 `CORE_EX1_287`（121）、艾泽里特矿脉 `WW_422`（122） | 120 · 爆炸符文 `CORE_LOOT_101` |
| `189384` · 36 | 选择 4 · 游荡怪物 `CORE_LOOT_079`（137）、豹子戏法 `CORE_KAR_004`（136） | 135 · 冰冻陷阱 `CORE_EX1_611` |
| `189384` · 36 | 选择 5 · 游荡怪物 `CORE_LOOT_079`（138）、压感陷阱 `ULD_152`（140） | 139 · 诱骗诡计 `TTN_504` |

- 将两份原始 XML 转为生产日志后，解析器在入奥秘区时保留四个实体的未知卡号，均在明确触发时读出，且未发出这两次施法的具名发现选项。原始 XML 步骤、实体表、转换日志和探针输出见 `target/codex-firestone-continuation/actual-evidence/dec2-public/` 中的 `review-secret-option-visibility.py`、`secret-option-visibility.json` 和 `secret-option-visibility-production.txt`。`secrets_counters` 37 项、`rule_tables` 35 项通过，37.2 中英文六组生产查询复跑通过。

#### 37.2 首个实盘结算待取证

| 模式 | 潜行者 | 圣骑士 |
| --- | --- | --- |
| 标准天梯 | 待核从手牌打出锁匠后的发现或入区 | 待核从手牌打出锁匠后的发现或入区 |
| 普通竞技场 | 待核从手牌打出锁匠后的发现或入区 | 待核从手牌打出锁匠后的发现或入区 |
| 地下竞技场 | 待核从手牌打出锁匠后的发现或入区 | 待核从手牌打出锁匠后的发现或入区 |

- 核验时按同一局的构建、赛制、控制方和实体串起获得锁匠、回到手牌、实际打出及发现结果。任何能够归到该次战吼的具名法师奥秘都能证明当次有回退。只有暗置实体时，可以确认奥秘已入区，牌名和候选职业仍待揭示。完整候选范围继续按逐个公开的卡号验收。上面的四组可见性记录只用于判读原局日志。

- 12 月 2 日 19:28 补查上一批之后的三个 Twitch 新归档、六组 B 站关键词和 Chzzk 新发布列表。`badgrandpa73` 1:30 有随 37.2 上线的星界尤格-萨隆，6:00–8:20 的抽帧是对局。`vital_mlja` 的 3:30 为战棋，`zukejoue` 的 1:40 仍在开场等待。B 站 80 条索引记录及 Chzzk 当批无晚于上次检查的结果。六格未找到施法方和具名发现选项。普通场同轮及奥术封印的同次施放也无可新增的证据。 [新批索引](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/source-index.json) · [有版本标志的原片](https://www.twitch.tv/videos/2946998499?t=1m30s)
- 19:44 的新批次发现 `nzt48hs` 标为狂野的圣骑士录像。7:20 可辨圣骑士英雄技能，10:00 是下一局起手。4:00–11:30 的抽帧未定位锁匠，画面未给出构建号。新增 Chzzk 标题指向战棋，B 站 96 条索引没有新的命中。 [圣骑士原片](https://www.twitch.tv/videos/2947003365?t=7m20s) · [抽帧](../target/codex-firestone-continuation/actual-evidence/dec2-1945-openparity/paladin-sample.jpg) · [来源索引](../target/codex-firestone-continuation/actual-evidence/dec2-1945-openparity/source-index.json)
- 北京时间 12 月 3 日 00:07 复取的 Firestone 构筑汇总仍标为 `256589`。奥术锁匠名下仍为 638 局、38 个结果卡号。潜行者卡狡诈巨龙威拉罗克 `WW_364t` 的攻击发现曾给出锁匠 12 次，其中选中 7 次。这些计数与上一快照相同，汇总没有施法方、构筑子模式或逐局记录，尚无法追到锁匠入手后再打出的战吼。258741 中英文狂野生产查询覆盖双方共四组，威拉罗克的 3,908 个候选均包含精确印次 `GIL_116`，锁匠在潜行者一侧均列 13 张本职业奥秘。竞技场汇总仍无锁匠来源，相关多语种检索未找到 37.2 圣骑士或潜行者的具名选项。 [威拉罗克牌面](https://hearthstone.blizzard.com/en-us/cards/101135-velarok-the-deceiver/) · [构筑与竞技场汇总回执](../target/codex-firestone-continuation/actual-evidence/dec3-keysmith-live/firestone-discover-snapshot.json) · [双语生产查询](../target/codex-firestone-continuation/actual-evidence/dec3-keysmith-live/velarok-keysmith-production.json)

- 12 月 3 日 18:30 反查威拉罗克的公开汇总与原局。公开归档的每个来源仅给对局数、按卡号计的出选和实选，无逐局标识。`193541` 的历史标准原局确证威拉罗克实体 31 打开选择 25，三项是 `WW_384`、`ETC_382`、`JAM_008`，随后同实体 `WW_384` 入手再公开。这段可用于定位同形状的选择事件。28 份近期标准潜行者及圣骑士牌表、29 份去重回放输入和当日地下潜行者原片均未取得锁匠的具名战吼。普通和地下竞技场的琥珀守卫实选计数继续作为片源线索。六格仍待对应的原局。 [原始选项、检索范围和帧哈希](../target/codex-firestone-continuation/actual-evidence/dec3-keysmith-velarok-1830/observations.json)

### 变形后的悬停

先前只有卡米洛斯和伪装的克熙尔能在公开新牌面后查看下一次变形。现在敦霍尔德卧底、黑色沼泽卧底、海加尔山卧底、百变泽鲁斯、熔岩之刃和变形卷轴也使用手牌实体上的持续变形附魔。当前牌面原有的生成池与下回合的候选可同时查看。三张卧底的标题分别标出 3 费和剧毒、2 费和法术伤害 +1、4 费和潜行。候选按控制方当前的职业、赛制和牌池计算，移除附魔后下回合候选消失。

受控狂野场景逐一经过生产解析与详情查询。六种来源分别在双方手牌中经历原形、变成有生成池的合法牌面、变成无生成池的合法牌面和移除附魔四步，共 48 个状态。三张卧底额外用六次浏览器悬停核对了我方游戏手牌入口和已公开的对手手牌入口、标题及候选卡图。本项仍待双记牌器同屏实战，逐卡具名结算维持 214 / 345。

**对手手中本次变形的候选。** 已确认卧底变形、牌名仍隐藏时，悬停卡图上方现在写明本次变形的费用和获得的能力。对手为牧师、狂野、随包卡库 256589 的受控场景中，敦霍尔德卧底列出 820 张 3 费随从并标明剧毒，黑色沼泽卧底列出 625 张 2 费随从并标明法术伤害 +1，海加尔山卧底列出 690 张 4 费随从并标明潜行。三组费用均已逐张核对。原始牌名公开后显示下回合的变形候选，再次变形后回到本次暗牌候选，移除变形附魔后撤销本次候选。发布页面在面板解锁时直接悬停、锁定时按住 Alt 悬停，六种组合均显示对应标题和卡格。继续悬停期间推进一帧对局，各只查询一次。现存六份本机 Power.log 均未出现这三张卧底及其附魔，能否变回自身及双记牌器同屏表现仍待原局。

## 对战手牌里的话痨鹦鹉

悬停我方手牌里的话痨鹦鹉，可以看到同手可对敌人施放的已核实法术。反向悬停法术也能标出鹦鹉。识别沿用选秀已核实的可指定敌方法术，并按对局事实检查快枪和已经改变目标方式的法术。鹦鹉离开手牌打到场上后，这组出牌前的高亮结束。实际重施哪张牌仍由玩家上一次对敌施法的记录决定。

将七个受控手牌实体接在一段标准对局日志后，通过正式宿主查询两次悬停方向。火球术与鹦鹉互亮，烈焰风暴和幸运币均未命中；两张快枪牌在入手当回合与下回合互换命中，鹦鹉打出后，火球术与已打出的鹦鹉不再互亮。这次验收覆盖宿主输出；该局面仍缺当前游戏客户端同屏记录。逐卡具名结算数维持 214 / 345。

## 话痨鹦鹉选秀的法术来源与重印版本

话痨鹦鹉会重施玩家上一个对敌人使用过的法术。选秀中，能直接对敌方施放的牌有实线标记；能把这种法术交到玩家手里的来源用点线标记。之前选秀只列出部分来源卡号，尽管重印版象牙骑士和黑市摊贩在对战中各有正确的发现池，选秀时仍漏掉了点线。现在按来源的实际结算判断能否获得法术，再用当季池、职业和可选目标判断能否形成联动。

构建 256589 下，将 345 个来源分别放入 11 个职业的选秀输入，用保留的修复前宿主库与新库比对相同的 3,795 组输入。能提示「取得法术后亲自对敌方施放」的组合由 225 增至 1,580。原有 225 组全部保留，新增 1,355 组涉及 125 个来源卡号。每组还交换了候选与已选牌的查询顺序。这里统计选秀遇到这些来源时可提示的关系，赛季并不保证每张来源都能选到。

| 战士选秀中的来源 | 来自当季候选的例子 |
| --- | --- |
| 黑市摊贩（`CORE_WON_096`） | 斩杀，可对受伤的敌方随从施放 |
| 象牙骑士（`WON_045`）、锻造后的机械侏儒向导（`TTN_076t`） | 力量展现 |
| 暗金教信使（`WON_130`）、嗜法者（`WON_344`） | 冰冷恶兆 |

新增组合中有 1,331 组可以在 Firestone 和 HearthMate 候选中找到同一张可对敌使用的法术。其余 24 组来自之前已核实的职业差异。两个版本的收集者沙库尔共 22 组，Firestone 按对手职业，而现版卡文给「另一个职业」的牌。不虚此行另外有圣骑士、术士两组，HearthMate 的德鲁伊抉择池含活体根须、愤怒。终极索兰莉安自行施法，商品卖家把牌放入对方牌库，蛛丝缝纫和学校教师将法术交给随从施放。这些效果都没有计为玩家获得法术。[沙库尔的实际结算](#沙库尔与四个发现来源的职业范围) · [不虚此行的实际选项](#奥秘和抉择的跨职业候选)

选秀悬浮窗使用原局 `fixtures/golden/arena/real-fixture-arena-log/Arena.log` 的两次 26 张快照，在两次快照中等量替换十张已选牌，设置三张候选。1920×1080、1366×768 下悬停鹦鹉均有六行应亮、四行应保持常态；键盘聚焦象牙骑士能反查鹦鹉，移开后描边清除。这是含受控卡牌的选秀回放，尚待在线选秀同屏验收。

另对 131 个尚缺该卡号实战的来源逐项查找同名已有记录的版本。其中 28 个有完全相同的当前卡文和同一个 Firestone 生成函数。每对在两端各自的 44 组固定输入里候选相同，11 个职业的鹦鹉选秀联动也分别相同。逐卡表已给出对应版本的卡号。小朋友和机械侏儒向导的不同形态虽然同名，卡文不同，未归入这 28 个。具名实战覆盖仍为 214 / 345。

## 对战侧栏的稀有度、长卡名与数量

Firestone 19.3.2 的 `deck-card` 将费用、插图、卡名和数量分开绘制。卡名字号为 13 px，用多方向文字阴影描边。源包 `main.9f29245e901b1160.js` 第 249166–249187 行会先测量溢出宽度，悬停半秒后才滚动被截断的名字；第 249114–249125 行在移开后复位。卡图遮罩与卡名样式见第 249471 行。

用户提供的 1106 × 1740 同屏截图中，「女巫的学徒」所在行在 HearthMate 高 58 像素，在 Firestone 高 62 像素。取卡名实心字色像素的最上至最下位置，分别高 23 和 28 像素。将原图中学徒、天空之墙哨兵、蛙生的两侧牌行分别裁出，与新版按相同数量和相近行高（59–61 像素）复现的画面对照，三列保留各自的渲染像素。[三张牌的原图与新版](acceptance/constructed-card-rows-2026-12-01.png)

原 HearthMate 悬浮层在 1366 × 768、面板缩放 80% 时，常见的普通、稀有、史诗和传说牌行都用相同的灰色遮罩，稀有度只在费用槽上可辨。现在我方牌库与对手已用牌的名牌区也有相应的灰、蓝、紫或金色，向右渐隐以露出卡图。此视口的实际卡名字号从 12 px 调至 13 px，字重从 550 调至 650。使用同一批八张简中横幅卡图对照过两个面板，含女巫的学徒、天空之墙哨兵、蛙生、癫狂元素和起源大厅。

在宽 190 CSS 像素、缩放 80% 的面板内，悬停「奥拉基尔，风暴之主」半秒后，卡名在原行向左移动，我方行约 43 屏幕像素，对手行约 55 屏幕像素，均显示到最后一个字。数量与费用位置固定，移开后恢复省略。癫狂元素在两侧均可完整放下，没有位移。对手可点击牌行用键盘聚焦也能读到末尾，启用减少动画后直接显示尾部。这是发布悬浮层的受控渲染与交互验收；仍需游戏内与 Firestone 同场景对照。

## 玛润战吼的具名召唤结果

逐卡清单现有 **214 / 345** 个来源能确认至少一张实际产物，余下 **131** 个。2025 年 12 月 30 日，玩家在暴雪论坛贴出了对手使用玛润后的游戏内战斗记录。展开玛润这一行，可以直接读到赤鳞驯龙者、寒光先知和鱼人木乃伊。同名卡面出现多次，而鱼人木乃伊带复生，因此只记录可辨认的三种牌名。截图没有实体编号，没有显示玛润召唤自己或巨型随从。[玩家的原帖](https://us.forums.blizzard.com/en/hearthstone/t/grunty-first-atack-bypassed-taunt/155836) · [游戏内战斗记录原图](https://i.imgur.com/aK3Zjw2.jpeg)

构建 256589 下，两端狂野牌池都包含这三个牌名。当前标准及两种固定竞技场牌池都包含寒光先知和鱼人木乃伊，均未列赤鳞驯龙者。截图只证明当时这一局的结果，无法据此补入后续轮换。2025 年 1 月另有玩家报告竞技场玛润召唤了湾鳍健身鱼人，并明确说明没有截图或录像。该报告只作线索。两个当前竞技场基线都包含湾鳍健身鱼人。[竞技场当事人记录](https://us.forums.blizzard.com/en/hearthstone/t/bayfin-bodybuilder-didnt-silence-knapsack-before-destroying/141088)

2025 年 7 月 24 日一场标准天梯对局保存了完整的结算顺序。玛润实体 37 召唤了脑鳃鱼人（146）、泼漆彩鳍鱼人（148 和 150）和填鳃暴龙（152）。四个随从的创建者都是 37，创建时均已在场。随后两次选目标分别选中巢群虫后 139 和 140。按第一位玩家视角重放，发布版的对手出牌详情返回了上述四张召唤牌，两张泼漆彩鳍鱼人各占一项。两只巢群虫后都未计入召唤。 [标准天梯原局](https://hsreplay.net/replay/UHekBSE3bScShvixmfYSiR/)

2025 年 8 月 8 日的标准休闲对局（构建 226021）也能逐只还原。圣骑士的玛润（实体 66）依次创建紫色珍鳃鱼人（348）、鱼人猎潮者（350）、抛石鱼人（352）和第二只鱼人猎潮者（354）。四只都直接进入战场。接下来的四次选择指向 322、263、313、10，它们是攻击目标。用这份圣骑士上传的回放重建战士一侧，在对手用过的玛润牌行可展开四张召唤牌，两只猎潮者分别显示。37.2 的狂野候选已按暴雪答复排除玛润自身，老巨鳍按 31.4.3 热修排除。 [玩家原帖](https://us.forums.blizzard.com/en/hearthstone/t/is-he-cheating-hacking/150204) · [标准休闲原局](https://hsreplay.net/replay/SP55gaLHBoc8opQqAo5a8e/) · [现版候选](#随机召唤的同卡号与回溯形态)

## 对手生成的手牌在什么时候显示费用和牌名

**青玉守卫。** 在这场标准对局里，记牌器给实体 148 和 156 都显示了 1 费、生成时费用 1、来源青玉守卫。原局直到两张牌打出才公开身份。破链灾星霍格在第 10637 行、莫尔葛熔魔在第 14831 行各有独立的 `COST=1` 记录。两次揭示都属于已经开始的出牌动作，目标区域都是战场。[标准原局](https://github.com/Ratpido-dev/cairn/blob/263afe51ca5bcd95b317a241405c7cc06fea533c/data/fixtures/Hearthstone_2026_08_01_19_09_13/Power.log.gz)

点开对手用过的青玉守卫，起初能看到 42 种八费随从候选。「当次生成的已揭示卡牌」在霍格打出后出现，莫尔葛熔魔打出后增至两张。另一张留在手里期间始终显示为 1 费暗牌。三个时点的来源行和每个暗牌的桌面详情查询，其候选卡号分别与 Firestone 的标准 42 张逐项相同。1920×1080、1366×768 两个窗口均只需点击一次，已打开的面板能随对局更新。

**大头目梵妮莎。** 同一场标准对局中，对手的两张梵妮莎分别生成五张和一张随从牌。六个实体在手里都能确认减 2 费，当时还看不到牌名或最终费用。各张实际打出时公开的费用如下。[标准原局](https://github.com/Ratpido-dev/cairn/blob/263afe51ca5bcd95b317a241405c7cc06fea533c/data/fixtures/Hearthstone_2026_08_01_00_06_06/Power.log.gz)

| 生成来源实体 | 手牌实体 | 实际公开的牌 | 原始费用 | 公开费用 |
| --- | --- | --- | ---: | ---: |
| 11 | 200 | 残恶梦魇 | 3 | 1 |
| 11 | 203 | 废土先锋 | 4 | 2 |
| 11 | 206 | 湍流之针 | 4 | 2 |
| 11 | 210 | 冰川裂片 | 1 | 0 |
| 11 | 213 | 时光领主埃博克 | 6 | 4 |
| 105 | 283 | 乌索克 | 9 | 7 |

梵妮莎的出牌行合并同名来源，列出 392 张可能的战吼牌。第一张梵妮莎生成的五张随从公开后，详情显示五张已揭示卡牌。第二张梵妮莎触发时仍显示五张，乌索克公开后增至六张。两种窗口的暗牌行均显示「−2」「未知随从」及生成者。在 1366×768 下，第二张梵妮莎登场后，来源行移出了可视区，详情随之关闭。滚回该行并重开后能继续看到后续揭示。

这两张来源此前已计入具名结算，本次补足其显示时机和费用证据。

## 暴行祭礼的两次选牌和三个标准来源

原局新增四项具名结算，总计 **213 / 345**。两端构建 256589 的标准候选都包含以下实际卡名。

| 来源 | 原局结算 |
| --- | --- |
| 暴行祭礼 | 同一张牌 317 连续结算两次。第一次选中消散的回忆 323，入手并获得回荡恐怖；第二次选中鱼人木乃伊 331，入手并获得衣甲厚实。第 42875 行打出的是第一次选的 323。两个版本的日志文件记录的是同一场对战，只计一次。[第一次选择](https://github.com/AssassinQuin/hs_analysis/blob/227ec6c3da69da55f3c4ebd9059557cd87299ead/tests/fixtures/game7_rogue_vs_priest_26t_full.log#L42217) · [第二次选择](https://github.com/AssassinQuin/hs_analysis/blob/227ec6c3da69da55f3c4ebd9059557cd87299ead/tests/fixtures/game7_rogue_vs_priest_26t_full.log#L42653) |
| 英雄欢迎仪式 | 实体 101 的效果召唤纳拉雷克斯，龙群先锋 166。第 13845–13846 行分别将生命和攻击设为 10，随后 166 进入战场并标记显示创建者为 101。[记录中的攻血和入场](https://github.com/AssassinQuin/hs_analysis/blob/227ec6c3da69da55f3c4ebd9059557cd87299ead/tests/fixtures/game5_rogue_vs_warrior_15t.log#L13845) |
| 青玉守卫 | 实体 25 生成两个未知手牌实体 148、156。156 在第 10632 行公开为破链灾星霍格，148 在第 14826 行公开为莫尔葛熔魔，均为印刷费用 8 的随从。两张初次入手时只能显示牌背。[8 月 1 日晚对局的原始压缩日志](https://github.com/Ratpido-dev/cairn/blob/263afe51ca5bcd95b317a241405c7cc06fea533c/data/fixtures/Hearthstone_2026_08_01_19_09_13/Power.log.gz) |
| 大头目梵妮莎 | 两份标准天梯记录追到 23 个入手实体、21 个不同卡号。第一次记录中，梵妮莎 11 先后生成残恶梦魇、废土先锋、湍流之针、冰川裂片和时光领主埃博克。两份数据的 21 个卡号都有战吼，全部命中两端标准候选。[第一份原局](https://github.com/Ratpido-dev/cairn/blob/263afe51ca5bcd95b317a241405c7cc06fea533c/data/fixtures/Hearthstone_2026_08_01_00_06_06/Power.log.gz) · [第二份原局](https://github.com/Ratpido-dev/cairn/blob/263afe51ca5bcd95b317a241405c7cc06fea533c/data/fixtures/Hearthstone_2026_08_02_12_07_01/Power.log.gz) |

两份暴行祭礼日志采用相反的选项记录方式。旧记录依次列赐福实体，通过赐福找到随从；新记录列随从实体，通过 `HAS_DARK_GIFT` 找到赐福。现在发现面板和来源详情都按实体配对，保留服务器给出的原始选择编号。构建后用旧记录、两次新记录分别悬停，三组选项均显示同组随从和赐福的中文卡面。移除或改错第一组指针后，只有该组选项保留单张卡面。[新记录的关联标签](https://github.com/AssassinQuin/hs_analysis/blob/227ec6c3da69da55f3c4ebd9059557cd87299ead/tests/fixtures/game7_rogue_vs_priest_26t_full.log#L41980)

地下竞技场另核了四次发现的 12 组选项。火化这局选中暮光头领古加尔，配短小利爪；疯狂生物三次分别选中巢群虫后配梦境行者、海关执法者配休憩饱足、甜蜜雪灵配回荡恐怖。原局分别记录了入手实体。构建后的发现面板和卡面浮窗均显示全部 12 组。解析时区分 `DARK_GIFT_ENTITY`（4865）和 `HAS_DARK_GIFT`（3880）。后者在部分客户端先记录实体编号，结算后变为 1。值为 1 时只表明存在赐福。[第一场的选项](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6a30b9365dedc28b456cdb8b516c47a6635350d8/HearthstoneReplayTests/TestData/bugs.txt#L16764) · [疯狂生物的选项与入手](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L28175)

以上界面验收由原局帧驱动，尚待两套记牌器同时在线的实战复核。

## 六个来源在标准天梯的实际产物

两版公开 Power.log 和一份客户端构建 250339 的 HSReplay 补齐六个来源。在这一批结束时 **209 项有具名结算，136 项待取证**。下表列出进入手牌的实体。候选复核使用两端现有的构建 256589 标准卡库。

| 来源 | 对局中看到了什么 |
| --- | --- |
| 米罗克 | 标准天梯中同一实体 39 的两次发现分别选中过去的末日宣言者 158、抹除存在 164。另一版日志还记录了修补时间线、半稳定的传送门和再生德鲁伊。两端固定候选均含五张牌。[第一次选择](https://github.com/Whyareyouu/hs-analyzer/blob/3d0734f40c8bbe21e709efd459c417499e2eb1fb/logs/Power.log#L40277) · [第二次选择](https://github.com/Whyareyouu/hs-analyzer/blob/3d0734f40c8bbe21e709efd459c417499e2eb1fb/logs/Power.log#L40494) |
| 诡计法杖 | 同一把武器 44 四次触发，长颈龙蛋 101、濒危的渡渡鸟 115、野性之怒 132 和播种的绿龙 162 入手后，费用分别记为 1、2、0、0。四张都在两端的德鲁伊牌候选中。[第一次减费](https://github.com/Manacost-Labs/ManacostTeam/blob/bc6c093588bd7488312c582e04912b1a567d74d3/XMLTeam/test.xml#L2724) · [第四次减费](https://github.com/Manacost-Labs/ManacostTeam/blob/bc6c093588bd7488312c582e04912b1a567d74d3/XMLTeam/test.xml#L6506) |
| 播种的绿龙 | 法杖生成的 162 随后发动亡语，青铜龙士兵 172 入手，显示创建者为 162，费用降到 3。两端的标准龙池均含青铜龙士兵。[亡语、入手及费用](https://github.com/Manacost-Labs/ManacostTeam/blob/bc6c093588bd7488312c582e04912b1a567d74d3/XMLTeam/test.xml#L7238) |
| 亢祖 | 实体 60 发现镜像维度 127，客户端提交 127，随后记为己方手牌，创建者仍是 60。这一局核到保留分支。[选中的实体](https://github.com/Whyareyouu/hs-analyzer/blob/d0d7c98fa5847b95e15913b8b8a567e32d7a5f29/logs/Power.log#L33591) · [入手](https://github.com/Whyareyouu/hs-analyzer/blob/d0d7c98fa5847b95e15913b8b8a567e32d7a5f29/logs/Power.log#L33608) |
| 修补时间线 | 实体 256 的同一效果块内创建了麦迪文的胜利 258、银月城传送门 259、生而平等 260，三张均为神圣法术并进入手牌。随后英雄收到 10 点预治疗记录。当前卡文写两张；本局的三个实体只用于核实可生成的卡名，单凭这次结算无法解释数量差异。[生成与治疗](https://github.com/Whyareyouu/hs-analyzer/blob/d0d7c98fa5847b95e15913b8b8a567e32d7a5f29/logs/Power.log#L73518) |
| 烟雾弹 | 德鲁伊的火光之龙菲莱克自动施放烟雾弹。黑暗之赐 296 创建飞翼畸变体 297、蛮鱼挑战者 298 和狼人渗透者 299，分别配对起床怒气、鹰身人之爪和休憩饱足。实际入手的是 299。两端标准德鲁伊候选都含后两张，均漏了飞翼畸变体。该牌在两端的潜行者和萨满祭司候选中出现。此局没有手动施放烟雾弹，跨职业自动施放的完整职业范围仍待取证。[施放和三个随从](https://github.com/Manacost-Labs/ManacostTeam/blob/bc6c093588bd7488312c582e04912b1a567d74d3/XMLTeam/test.xml#L14934) · [赐福与入手](https://github.com/Manacost-Labs/ManacostTeam/blob/bc6c093588bd7488312c582e04912b1a567d74d3/XMLTeam/test.xml#L15084) |

烟雾弹原局由游戏自动选牌。狼人渗透者实体 299 入手后，黑暗之赐代理 296 将数字标签 `262` 写为 299，即 `LINKED_ENTITY`。解析器现可用原始数字写法确认该次休憩饱足。用原始 XML 转换事件，保留该数字标签，258741 双语生产复跑均在对手手牌的同一实体显示烟雾弹来源和休憩饱足。删掉这一行的对照仍记入手，赐福保持未知。 [原始链接标签](https://github.com/Manacost-Labs/ManacostTeam/blob/bc6c093588bd7488312c582e04912b1a567d74d3/XMLTeam/test.xml#L15144) · [双语生产回放](../target/coordination/overlay-removal/258741/arena-current/smoke-bomb/production-raw.log) · [去掉链接的对照](../target/coordination/overlay-removal/258741/arena-current/smoke-bomb/production-without-link.log)

烟雾弹的连击候选现在单独判空。施法者职业加中立没有合法连击随从时，沿用发现的来源职业回退。原局重放后，标准德鲁伊的候选覆盖当次三张具名随从。258741 的标准、狂野、普通与地下竞技场分别有 10、43、7、7 张合法连击随从，全部能通过潜行者加中立的范围取得。按两种语言、11 个职业和双方入口核对 176 组，140 组补齐空连击池，36 组已有连击候选的逐卡对照通过。与 Firestone 19.5.8 固定输出相比，四种模式分别有 9、8、9、9 个职业多出这些连击候选。37.2 的跨职业手动施放仍待实盘。 [原局复跑](../target/coordination/overlay-removal/258741/arena-current/smoke-bomb/combo-production-raw.log) · [逐模式差异](../target/coordination/overlay-removal/258741/arena-current/smoke-bomb/empty-combo-delta.json) · [Firestone 对照](../target/coordination/overlay-removal/258741/arena-current/smoke-bomb/firestone-combo-delta.json)

2025 年 10 月 5 日发布的潜行者截图在左右两项同时出现潜踪大师奥普，分别配鹰身人之爪和甜美梦境。中间是异教低阶牧师配回荡恐怖。对局构建未能确认。该图用于构造三项回归输入，258741 中英文复跑验证了按随从实体和按赐福实体列选项时，发现数据和来源牌详情都保留三项及其各自赐福。37.2 同名选项的实际出选仍待本版截图或原始日志。 [玩家截图与说明](https://www.reddit.com/r/hearthstone/comments/1nyw4xs/since_when_does_the_same_minion_pop_up_twice_in_a/) · [双语受控回放](../target/coordination/overlay-removal/258741/arena-current/smoke-bomb/manual-dual-offer-check.log)

#### 烟雾弹的战士手动施放与萨满自动施放

- **历史标准手动施放。** Hearthstone ideas 的原片标为标准，末尾显示天梯胜利。1:23 打出 5 费 6/5 的面具变装大师 `VAC_336`，1:30 出选天灾领主加尔鲁什 `ICC_834`，4:24 已换成战士并装备 4/3 影之哀伤。6:35 烟雾弹 `FIR_920` 加入手牌，6:37 手动支付 2 费，法力从 10 到 8。6:41 依次出现潜行者连击塔尔加斯 `GDB_472` 配短小利爪 `EDR_100t2`、中立战吼异教低阶牧师配粗暴唤醒 `EDR_100t7`、中立潜行混蒙畸体 `GDB_343` 配回荡恐怖 `EDR_100t9`。按旧标准系列核异教低阶牧师为 `CORE_SCH_713`。6:42 塔尔加斯进入手牌，6:44 已显示 1 费。原片保留实际实选卡面，数字实体号待原始日志。 [变装大师](https://www.youtube.com/watch?v=Bn56BDDQzk4&t=83s) · [换为战士](https://www.youtube.com/watch?v=Bn56BDDQzk4&t=264s) · [烟雾弹施放及三选一](https://www.youtube.com/watch?v=Bn56BDDQzk4&t=395s) · [实选后 1 费](https://www.youtube.com/watch?v=Bn56BDDQzk4&t=404s) · [逐帧回执](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/manual-warrior-observation.json)
- **版本与生产核对。** 影片的确切构建待证，录像于北京时间 2025 年 10 月 11 日 00:20 发布。两份近版 `228587`、`229543` 的固定双语卡表均显示当季战士加中立可收藏连击随从为零。这次出选证实旧版手动施放可从潜行者取到塔尔加斯，另外两支只观测到中立结果。258741 中塔尔加斯和混蒙畸体的相关字段一致，深暗领域已离开标准。变装大师由 5 费 6/5 变为 2 费 3/2。异教低阶牧师的卡文只变更格式，回荡恐怖的复生从引用标签转为机制标签。258741 双语标准、狂野共四组受控回放核对了换职业后的战吼范围、三组选项与赐福以及实选实体入手。狂野候选覆盖旧局三张，现版标准对照以飞翼畸变体和飞火流星·芬杰替代轮换的两张。37.2 同次实际施放仍待证。 [33.6 官方公告](https://hearthstone.blizzard.com/en-gb/news/24232759/33-6-patch-notes) · [33.6.2 官方公告](https://us.forums.blizzard.com/en/hearthstone/t/3362-patch-notes/152981/1) · [逐字段卡表](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/manual-warrior-card-versions.json) · [四组生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/warrior-production.json)
- **255790 标准萨满自动施放。** 11 月 26 日本机原局有 `GT_RANKED`、`FT_STANDARD`、萨满 `HERO_02`。第 183570 行在菲莱克 93 的结算中公开烟雾弹 154，第 183598 行进入其自动施放的 POWER 块。代理 155 的三个脚本数值在第 183607、183608、183621 行分别对应飞翼畸变体 `END_032`、被破解的安保机器人 `JAIL_457` 与飞火流星·芬杰 `CORE_CFM_344`。萨满的连击分支可用该双职业随从。手牌 158 先以未知身份入手，鹰身人之爪 `EDR_100t13` 的效果 161 在第 183654 行指向 158，代理于第 183683 行写入 `LINKED_ENTITY=158`，第 186982 行同实体才揭示为芬杰。卡表的七个相关卡号在两构建同语言的比对字段一致。258741 双语生产入口各复跑原件和删去链接的对照，共四组通过。移除链接时保留入手和迟揭示，礼物维持未知。两个未选赐福和三个选项的私有面板仍缺原局记录。 [保留行号的原局](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/nov26-standard-shaman-255790.power.log) · [卡表对照](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/shaman-card-versions.json) · [生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/shaman-production.json)

### 实战材料的版本复核

- **12 月 3 日 10:13（北京时间）。** 暴雪公开版本清单的国服、欧美韩和所列安卓、iOS 分发渠道均为 `37.2.0.258741`。暴雪另记录了 iOS 初期更新延迟，随后确认已恢复发布。移动端片段仍要用录制画面或原始日志确认当局版本。 [暴雪版本清单](https://us.version.battle.net/hsb/versions) · [更新延迟公告](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567/1) · [本次响应](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/blizzard-versions-1013.txt)
- **12 月 3 日 10:56（北京时间）。** 重新从暴雪拉取清单，12 个桌面及移动分发条目均为 `37.2.0.258741`。同次下载的 HearthstoneJSON 中英文最新卡表各 36,802 张，与已经验证的固定版逐字节一致。玩家论坛报告使用了 `37.2.2` 的称呼，仍待实际客户端构建号核对。公开卡库与分发清单继续支持 `258741`。 [暴雪响应](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/blizzard-versions.txt) · [卡表哈希与逐卡核对](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/version-comparison.json) · [玩家报告](https://us.forums.blizzard.com/en/hearthstone/t/unable-to-play-since-3722-on-mobile-and-mac/168881)
- **烟雾弹。** 自动施放原局发生于 2026 年 9 月 4 日，XML 声明构建 `250339`。与 `258741` 的固定中英文卡表对照，烟雾弹、菲莱克、三个选项、黑暗之赐代理和实际赐福共七个卡号，费用、身材、卡文、职业及关键词一致。Firestone 19.5.8 的日志枚举也把 `262` 识别为 `LINKED_ENTITY`。这支持卡面核对和旧局复跑，现版的跨职业回退及自动选牌仍需 `258741` 实盘。 [250339 固定版卡表](https://api.hearthstonejson.com/v1/250339/enUS/cards.json) · [258741 固定版卡表](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [逐字段核对](../target/coordination/overlay-removal/258741/arena-current/version-audit/revision-receipt.json)
- **最初的被腐蚀者。** `256589` 与 `258741` 的 `CORRUPTED_CARD=1` 卡号集合均为 35 项。与候选重建相关的 34 个两版共有卡号在中英文卡表的卡文、属性和标签字段一致。本体在 `258741` 有明确牌面。31 个牌面以现版卡表构造，并用 Firestone 汇总的已出选牌名复核。赛制、实选及具体腐蚀形态仍须按当局版本核对。 [256589 CardDefs](https://github.com/HearthSim/hsdata/tree/31b034c26f24b8a66ece845ffd03c1ca397b9a02) · [258741 CardDefs](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef) · [逐字段核对](../target/coordination/overlay-removal/258741/arena-current/version-audit/revision-receipt.json)

狡诈拷问者另有一局，实体 225 入手后因「甜美梦境」进入牌库，记录中始终没公开这个实体的随从牌名。此牌仍待具名产物。[入手和回到牌库](https://github.com/Whyareyouu/hs-analyzer/blob/d0d7c98fa5847b95e15913b8b8a567e32d7a5f29/logs/Power.log#L70753)

此前选择面板已经能配对随从和黑暗之赐，但查询来源牌的详情仍会把三份赐福列作实际候选。两处现在共用同一套实体与卡面选择。用暴行祭礼原局第 12035 行核过来源 66 和黑暗之赐 251，两个入口的三张随从相同。移除第一项的配对记录后，仅第一项退回公开的赐福卡面。

## 手牌变形前后的候选卡图

变色龙卡米洛斯从对手手牌中选牌，伪装的克熙尔从对手牌库中选牌。我方手牌变形后，悬停现在的牌面仍能查看这张牌自身的效果，以及按对手当前区域显示的下次变形候选。对手持有变形牌时，记牌器保存那次变形时我方区域里的候选。以后抽牌或出牌不会改写已经发生的结果。若附魔先离场，仍按本次触发开始时的附魔和目标实体判断，独立的公开揭示到达后才显示对手手牌的牌名。

狂野练习对局的手牌实体 8 依次显示卡米洛斯、幸运币、侏儒发明家。用原局第 1135、1193、1600、1780 行的状态驱动打包版悬浮窗，四次均显示当时对手手里已确认的幸运币和四张未知牌背。克熙尔用可回归的受控场景验证了已知在库实体、未知牌、同名的普通幸运币与附魔移除。归档 `34016cac` 中克熙尔曾作为选项出现，仍缺它自身变形的自然对局。[卡米洛斯第一次变形](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0dac714bf1df9367d954fdbd2df600a0149dff89/HearthstoneReplayTests/TestData/bugs.txt#L1144) · [第二次变形](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0dac714bf1df9367d954fdbd2df600a0149dff89/HearthstoneReplayTests/TestData/bugs.txt#L1690)

对手手里的变形牌公开了当前牌名后，若仍附有变形效果，悬停该牌可以继续看下次候选。卡米洛斯看我方当前手牌，克熙尔看我方当前牌库。对手刚完成一次未公开的变形时，显示那次变形时可复制的牌。两张牌各用四个受控画面核对了可见本体、隐藏结果、再次公开及我方换牌。候选在最后一步从火球术变为侏儒发明家。附魔移除后，定向回归确认当前牌面不再显示下次变形候选。

## 奥秘和抉择的跨职业候选

按 11 个职业分别核对标准、狂野、普通竞技场和地下竞技场的固定输入。下表只统计两个候选列表按牌名有差异的组合。

| 来源 | 差异组合 | 实际候选和证据 |
| --- | ---: | --- |
| 不虚此行 | 24 / 44 | 玩家公开的旅店老板练习对局中，法师看到绿洲涌动者、生命缚誓者的礼物、烈焰德鲁伊。同局行动历史显示选中了生命缚誓者的礼物。当前 HearthMate 狂野法师候选 63 个牌名，包含全部三张。Firestone 同条件只列生命火花。另有构建 49534 的标准天梯原局，德鲁伊在塞纳留斯、水晶之力、利爪德鲁伊中选中塞纳留斯，实体 117 随即入手。[法师的三个选项与行动历史](https://imgur.com/a/4G7Rcn2) · [德鲁伊天梯选项](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/939baad44b67b547ba79045fa7a8597c09939597/HearthstoneReplayTests/TestData/bugs.txt#L2948) |
| 腐毒贿赂 | 22 / 44 | 有差异的组合中，Firestone 多列的全部为未带德鲁伊职业的牌，反向差集为空。构建 256589 的 4,337 次符合卡文的选项均带德鲁伊职业，玩家记录了法师也收到德鲁伊选项。上行相册只展示不虚此行。另有德鲁伊施放、双方打出野性之怒的[连续录像](#腐毒贿赂给双方的野性之怒)。法师施放此牌的具名选择仍待取证。[玩家的原始报告](https://us.forums.blizzard.com/en/hearthstone/t/noxious-bribe-ignores-discover-rules-for-non-druids/163758) |
| 寻物解谜 | 6 / 44 | 六组差异均由 Firestone 写死法师职业造成。HearthMate 使用施法者可用的奥秘。构建 256589 公开统计中有 36 次潜行者奥秘、3 次猎人奥秘，例如邪恶计谋和双面生意各 6 次。统计不含每次施法者或完整三选一。法师的原始对局另有扰咒术入手并减为 1 费的记录。 |
| 奥术锁匠 | 34 / 44 | 34 组中 Firestone 返回空池，HearthMate 列出法师奥秘。死亡骑士、恶魔猎手、德鲁伊、牧师、萨满祭司、术士和战士的 28 组符合设计师给出的规则：若施放者的职业没有奥秘，则使用来源牌的职业。另 6 组来自潜行者和圣骑士，在标准和两种竞技场基线中本职业奥秘池为空。设计师的答复没有明确这两种职业因轮换而无牌可选时的处理，仍待该赛制的原局选项。余下 10 组双方候选牌名一致。[设计师原答复截图](https://pic.iyingdi.com/post/content/2021/01/30/812e49da-95c4-478c-aa56-f132694a1f3a.png) |

## 沙库尔与四个发现来源的职业范围

标准友谊赛中，潜行者的核心版沙库尔（实体 28）攻击后生成德鲁伊的炫晶小熊（实体 102），对手是牧师。按这个职业组合执行 Firestone 原函数，生成候选和手牌推测各返回 94 个卡号，都没有炫晶小熊。HearthMate 标准潜行者候选包含它。固定输入还逐项核对了新旧版各 44 组差集，在双方同职业的这组基线里，Firestone 单方面列出的牌名均有该职业，HearthMate 单方面列出的均来自其他职业。[攻击触发与创建者](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/378e3de60e90c4ea56e05c6bb06371fa852dd8ab/HearthstoneReplayTests/TestData/bugs.txt#L7355)

普通发现使用当前职业可用的牌。原版和核心版虚灵巫师各有 1,929 个不同卡号、魔术戏法有 1,330 个不同卡号只在 Firestone 的候选里出现。按 11 个职业、四种固定赛制逐项查询，这些卡号在产生差异的那一组全部属于其他职业，HearthMate 单方面多列的牌名为零。永时坚垒的卡文明写任意职业的 5 费及以上恶魔。相同条件下，HearthMate 多列的 61 个不同卡号全是符合费用和种族的外职业随从。双职业竞技场和各牌的实战证据仍按对应条目单列。[暴雪的发现机制说明](https://hearthstone.blizzard.com/en-us/news/19932699) · [永时坚垒的卡文改动](https://hearthstone.blizzard.com/en-us/news/24250382/34-2-2-patch-notes)

黑暗曙光的原版和复刻版均指定发现圣骑士随从。Firestone 的两个入口先筛圣骑士随从，再筛施法者能发现的职业。狂野死亡骑士查询因此只列 2 个牌名，HearthMate 列 222 个。逐项核过两版各 44 组输入，HearthMate 单方面列出的卡号每版共 223 个，全部为带圣骑士职业的随从，反向差集为空。此结论限现版规则。原版的旧战斗按当时卡文处理，现版跨职业结算仍缺直接样本。[暴雪对黑暗曙光的改动](https://hearthstone.blizzard.com/en-us/news/23987537/27-2-patch-notes)

当前 55 个固定候选差异来源已解释 48 个。余下 7 个为擎天雷龙、阿莱纳希、奥术锁匠、玛润，以及敦霍尔德、黑色沼泽、海加尔山三张卧底。待核的问题包括自己能否成为变形或召唤目标，以及无本职业奥秘时的实际发现选项。具名实战产物现为 213 / 345。

秘制配料的母卡与抉择分支又分别核过 44 组输入。按 256589 卡库的英文牌名比较，母卡入口在全部 44 组都一致。分支入口在标准、狂野的各 11 个职业中，Firestone 都多列了秘制配料自身。两种竞技场基线的分支均一致。解包第 514295 和 527432 行分别把分支和母卡自己的卡号传给候选筛选器。现有原局两次生成的牌均有母卡的创建者标记，分别揭示为致命配方和班纳布斯的故事。由此能说明两个入口为何列出不同的牌，仍没有观察到分支生成母卡的实例。

固定候选差异现按入口原因记为已解释。暴雪公布的规则排除了随机生成牌生成自身。两次公开的创建者都是秘制配料，因此 HearthMate 两个入口都排除母卡。两场景不能单独证明服务器绝无例外；今后若有生成母卡的直接记录，应按例外复核。[暴雪 18.0.1 热修](https://us.forums.blizzard.com/en/hearthstone/t/1801-server-hotfix/39314)

### 对手实际选了哪个抉择

点击对手已使用的抉择牌，现在先看到上次实际选择的卡面，另一项单列为「其他关联牌」。原局的四次点击中，生命缚誓者的礼物两次都显示「生命缚誓者的生长」，秘制配料两次都显示「一点那个」和 93 张候选。后一次秘制配料还区分了本次与前次公开的产物。解析器按该手牌实体在本局收到的选项编号还原卡面。水晶之力等三张牌出现过选项次序互换，用卡号末尾的 a、b 排序会指错。缺少选项映射和已核实的分支规则时保留可选卡面。

9 月 24 日对局中，对手将「生命缚誓者的礼物」两次用于手牌法术减费。以前点对手已使用行会错误列出 201 张自然法术。第 97774、104267 行结算后，新版都只显示两个印刷抉择卡面。第 99948 行我方打出同一张牌，选择获取自然法术，实际得到丛林之魂和突变；这次我方出牌不会改变对手上次打出的记录。

11 月 1 日对手两次用秘制配料获取德鲁伊牌。点击已使用行，仍可查看 93 张候选，以及当次和较早生成的已揭示卡面。解析器现在保存每次出牌自己的抉择序号，已观测的生成结果优先；手牌预览仍展示可选池。回归覆盖两张牌的相反选项顺序、重复打出和未知选项。四次实际点击使用原局帧驱动构建前端。同局双端在线验收仍待进行。

## 蔽影密探的 44 组候选差异

在先前 15,180 次比对里，蔽影密探有 44 组差异。HearthMate 收到英雄职业，但没有密探实体 81 当次选中的职业，因此没有展开。补入该实体公开的职业标签后，用当前构建和 256589 卡库重新逐牌名比较：11 个职业在标准、狂野和两个固定竞技场牌池的全部 44 组，候选均与 Firestone 对应职业相同。每组也验证了标签到达前的行为。实际对局中，已从密探的标签或当次展示的选项取到职业；对手私下选择而又缺少职业标签时，仍缺少还原那次候选的依据。[本机实战职业标签](#候选集合逐卡对照)

### 苦工、龙眠净化者和新月仪式

苦工要求获得自己职业的法术。逐一回查原版输出的卡号，在 44 组职业与赛制组合中，Firestone 单方面多列的 7 个不同卡号全部是中立法术。龙眠净化者要求把中立牌变成自己职业的牌，44 组中多出的 1,709 个不同卡号全部是中立牌。有 36 个差异牌名同时用于其他职业的卡牌或英雄皮肤，本次以 Firestone 实际返回的卡号核对了职业。这两张来源的反向差集均为空。

新月仪式原版卡面召唤两个 3 费随从，施放三个法术后用升级卡面 `EDR_461t` 召唤两个 6 费随从。256589 基线里，Firestone 在原版卡面另外列出的 338 个不同卡号全部为 6 费随从，其中 3 个为巨型。HearthMate 的升级卡面在 44 组中的候选与这些 6 费随从去除巨型后的集合一致。 [升级卡面的原始对局](#新月仪式的升级与两次召唤)

连同此前两类差异，55 个来源的固定输入差异已解释 36 个，剩余 19 个。这个计数衡量候选列表的差异，具名实战产物仍为 203 / 345。

#### 新月仪式的升级与两次召唤

Firestone 公开的原始日志标为构建 `223542`、`GT_TAVERNBRAWL`、`FT_WILD`。2 号玩家在手牌中保有新月仪式实体 46。施放 `GDB_439`、幸运币 `TTN_COIN2` 与 `CORE_CS2_004` 后，日志将余量依次写为 2、1、0。第 3133 行以 `CHANGE_ENTITY` 将同一个实体变为满月仪式 `EDR_461t`。第 8922 行实际打出，随后生成 6 费的寒骨剑龙 `TLC_401`（实体 114，6/3）和辟法巨龙 `CORE_DRG_079`（实体 115，5/4）。两只均为 2 号玩家所有，`CREATOR` 为 46，`CREATOR_DBID` 为满月仪式的 114493。 [三次施法和升级](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/opp-imbue.log#L2740-L3137) · [两只召唤产物](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/opp-imbue.log#L8922-L9001)

`223542` 与 `258741` 的中英文卡表中，相关四张牌的卡号、费用、身材、职业、系列、卡文与机制一致。用 `258741` 中英文卡库处理原始日志，生产解析器各记录两次召唤并归到实体 46。四模式共八组受控回放在同次满月仪式详情保留两只随从及实际身材。标准、狂野、普通竞技场与地下竞技场的新月仪式候选分别是 150、822、148、148 张，全部为 3 费。满月仪式对应 65、322、59、59 张，全部为 6 费。寒骨剑龙在构筑候选中出现，两种竞技场的固定候选均只有辟法巨龙符合这两张产物中的当季资格。受控输入中的公开实体仍按结算显示。37.2 同版原局仍待取证。 [版本逐字段对照](../target/codex-firestone-continuation/actual-evidence/dec2-2130-matrix-differences/ritual-upgrade-card-versions.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-2130-matrix-differences/ritual-upgrade-production.json)

## 手牌变形后换英雄时的候选

对手手中的牌已经变形，随后对手换英雄，旧形态仍显示变形时的候选。下次真正变形才使用新英雄的牌池。「星辰排列」和「能量塑形师」的已出牌记录保留那次施放时的英雄，并按每张牌原来的费用显示候选。阿莱纳希战吼改变的手牌也记录变形时的英雄。重连时只看到附魔、缺少变形过程的手牌，保留来源提示，等下一次可确认的变形再展开候选。

百变泽鲁斯的对手视角原局有两种记法。第 2186–2196 行，手牌实体 70 自行触发，出现附魔 79。第 2820 行，回合开始时附魔 79 只有一个空触发块，仍然是一次新的变形。第 2866 行才公开为宴会牧师。第 2885 行，出牌过程还出现了同一附魔的清理触发。只收到回合开始的空触发也能更新候选；后续出牌清理不能更新它。[第一次附魔](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/zerus2.hsreplay#L2186) · [下一回合的空触发](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/zerus2.hsreplay#L2820) · [公开与清理](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/zerus2.hsreplay#L2866)

以下是卡库 256589、狂野战士的受控对照。沿用泽鲁斯原局的事件顺序，另行加入凯瑞甘换英雄，并分别替换六种附魔。每张牌都核对了完整候选卡号集合。受控输入没有作为这六张牌的新实战产物计数。

| 来源 | 第一次变形 | 换凯瑞甘后仍持有原形态 | 再次变形 |
| --- | ---: | ---: | ---: |
| 百变泽鲁斯 | 3,858 | 3,858 | 3,867 |
| 敦霍尔德卧底（3 费） | 817 | 817 | 820 |
| 黑色沼泽卧底（2 费） | 622 | 622 | 624 |
| 海加尔山卧底（4 费） | 691 | 691 | 694 |
| 变形卷轴 | 208 | 208 | 208 |
| 熔岩之刃 | 200 | 200 | 200 |

持续悬停敦霍尔德卧底时，构建出的悬浮层发出两次查询：第一次展开，以及再次变形。换英雄时保持原来的 817 张，再次变形后增加感染者、巢群虫后、刺蛇。三张卧底能否变成自己仍缺直接证据。

另用一份历史狂野练习对局复核了我方变色龙卡米洛斯。手牌实体 8 在第 1144 行变成幸运币，第 1696 行变成侏儒发明家。新版逐帧解析都显示了正确卡面。第 1751 行的复制来源指向对手实体 50，其手牌槽仍显示未知。[幸运币](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0dac714bf1df9367d954fdbd2df600a0149dff89/HearthstoneReplayTests/TestData/bugs.txt#L1144) · [侏儒发明家](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0dac714bf1df9367d954fdbd2df600a0149dff89/HearthstoneReplayTests/TestData/bugs.txt#L1696)

## 换成星际英雄后的生成候选

潜行者临时拿到凯瑞甘时，单凭这张手牌不会解锁异虫。打出她成为当前英雄后，潜行者保留原职业，同时可以生成本赛制允许的异虫牌。换成吉姆·雷诺和阿塔尼斯时，同理分别开放人类和星灵。起始带有派系牌仍是独立的开放条件。Firestone 19.3.2 的 `main.js:2696–2727` 只用起始牌库和当前职业判断。HearthMate 之前还在解析日志时跳过保留职业的英雄替换，现在分别记职业和当前派系。癫狂元素的出牌行、生成手牌的候选会使用那次战吼的身份。[暴雪对起始牌库与当前派系英雄的说明](https://hearthstone.blizzard.com/en-gb/news/24166286/31-4-patch-notes/)

标准天梯原局里，潜行者用似曾相识复制对方的凯瑞甘。第 7509 行创建复制品 116，第 7522 行记录创建者，第 7536 行指向原牌 5。第 14090 行潜行者的英雄变为 116，之后对方死亡骑士也在第 33025 行换成原牌 5。用新版解析该日志，两次都识别到凯瑞甘，并保留了各自的职业。另在同一日志时点用卡库 256589 的狂野规则查询星界裂隙，凯瑞甘留在手里时池中没有感染者，打出后多出感染者等九个异虫随从。此处是更换赛制的候选查询；该场标准对局中没有施放星界裂隙。保留标准规则时，这九张始终不在结果中。[复制品入手前的来源记录](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ef5802a28965572eca3565a69c014463ce37d453/HearthstoneReplayTests/TestData/bugs.txt#L7509) · [潜行者更换英雄](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ef5802a28965572eca3565a69c014463ce37d453/HearthstoneReplayTests/TestData/bugs.txt#L14090) · [死亡骑士更换英雄](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ef5802a28965572eca3565a69c014463ce37d453/HearthstoneReplayTests/TestData/bugs.txt#L33025)

345 个来源各按普通潜行者和凯瑞甘形态查询四种赛制，共 2,760 次。普通潜行者的 1,380 个结果与前一版一致。凯瑞甘形态在狂野改变了 45 个来源，新增项逐个核对均属于异虫。标准和两个固定竞技场轮换的候选均无变化。受控对局还让同一名玩家依次换成三个派系英雄、再换成孤胆游侠雷诺，每次重查之前生成的手牌。37 项对手来源和 47 项动态候选检查通过。

为核实悬浮窗刷新，在这场对局的两个时点沿用狂野牌池，额外放入一张 `VAC_438`。鼠标持续悬停在同一张手牌，展开列表时，变身前显示 51 项，变身后显示 53 项，新增「1 孵化池」和「3 雷兽窟」。第 13990、14550 行用的是原局英雄状态，额外手牌和赛制设置用于验证显示。

## 55 个候选差异中已核实的两类

逐一检查此前 15,180 次固定输入比对的双向差集，按牌名和两端能否打开候选核对。**23 个来源的 550 个差异组合**中，Firestone 只多列乐队经理精英牛头人酋长、克苏恩的子嗣中的一张或两张。两个精确卡号在 256589 的 CardDefs 中都有取值为 1 的 `DONT_PICK_FROM_SUBSETS`。这些来源的固定差异已有依据。龙眠净化者和海加尔山卧底还有其他差异，单独保留。[克苏恩的子嗣](https://github.com/HearthSim/hsdata/blob/31b034c26f24b8a66ece845ffd03c1ca397b9a02/CardDefs.xml#L51844) · [乐队经理精英牛头人酋长](https://github.com/HearthSim/hsdata/blob/31b034c26f24b8a66ece845ffd03c1ca397b9a02/CardDefs.xml#L426678)

另有 **9 个来源的 110 个差异组合**，Firestone 只多列了巨型随从。这九个卡号是创世之力、玛鲁特·缚石、世界之柱碎片、安布拉的故事、产品延期、龙火护符、工匠光环和两个版本的末日灾祸。逐条卡文中，随机或发现的随从都直接召唤上场。按本项目已核实的直接召唤限制保留现有过滤。这两类合计解释 32 个来源。其余 23 个中的蔽影密探、苦工、龙眠净化者及新月仪式也已查明。更新后的剩余 7 个来源见[职业范围与剩余清单](#沙库尔与四个发现来源的职业范围)。有具名生成产物的来源仍为 203 / 345。[蔽影密探的 44 组对照](#蔽影密探的-44-组候选差异)[暴雪对直接召唤巨型的修正](https://hearthstone.blizzard.com/en-gb/news/24245106/34-4-patch-notes) · [英雄欢迎仪式的修正](https://hearthstone.blizzard.com/en-gb/news/24276665/35-6-patch-notes)

## 破晓之龙打出前后的手牌高亮

卡库 256589 有 58 个可收集卡号的效果取决于手里有龙。此前它们都使用同一项手牌关联。55 个卡号的条件适用于出牌前，包括战吼、法术和减费。现在这些牌上场后，悬停不会继续标记手中的龙。冰喉（原版及核心版）和时空破坏者的三个卡号使用亡语条件。悬停手中一条龙时，场上具有该亡语的友方随从也会亮起，已沉默或休眠的随从除外。

狂野天梯原局 `Hearthstone_2026_10_07_17_41_39/Power.log` 第 11106、11107 行，破晓之龙和龙族研习在手中可以相互高亮。第 13000、15900 行，破晓之龙的战吼已结算，手中的团本首领奥妮克希亚此前仍被标记。修复后在构建出的悬浮窗回放这四帧，前两帧仍然互亮，后两帧的标记列表均为空。亡语在场、沉默和休眠的行为另用受控场面检查。60 项高亮检查通过。

## 狂野天梯中的太阳之井、血瓣群系和再生德鲁伊

本轮核对了八个公开仓库的 91 条日志或回放文件记录，按原始 Git 文件内容去重后为 88 份。两场狂野天梯首次补到下面三个来源的具名产物。十张牌在 Firestone 19.3.2 和 HearthMate 256589 的狂野固定输入中均能找到，逐一切换 11 个职业后结论相同。

| 来源 | 原局中实际发生的事 |
| --- | --- |
| 太阳之井 | 实体 331 填满对手手牌，生成实体 334 至 339。其中四张后来公开为真言术：韧、通窍、原始护身符和召唤咒符。另外两张到记录末尾仍无公开牌名。通窍是实体 335，第 41345 行从手牌回库，第 51892 行离开牌库时公开。两次创建者标签均指回 331。[六张入手](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/transform_summoning_sickness_match.power.log#L39674) · [回库](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/transform_summoning_sickness_match.power.log#L41345) · [公开卡名与创建者](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/transform_summoning_sickness_match.power.log#L51892) |
| 血瓣群系 | 对手两个地标实体 50 和 40 各启动两次。实体 98、121、127、147 依次入手，之后揭示为深潜炸弹、海中向导芬利爵士、古拉巴什供品、农夫。最后一次使用耗尽了第二个地标的耐久。点击地标的记录行仍可查看四张卡图。[首次选择](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/unused_attack_review_hint_match.power.log#L3108) · [最后一次选择和地标离场](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/unused_attack_review_hint_match.power.log#L11312) |
| 再生德鲁伊 | 己方实体 167 的战吼连续施放了野性之魂和森然巨化。日志分别给出实体 198、203 和创建者。其后出现的「维持时间线」是回溯选项，这里只登记两张自然法术。原记录来自出牌方。在不改动战吼、实体及卡名的情况下，将观察方切到另一席，点击对手的再生德鲁伊行，面板列出这两张卡图。换席结果见 本机归档记录（不入库）。[第一张法术](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/transform_summoning_sickness_match.power.log#L20743) · [第二张法术](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/transform_summoning_sickness_match.power.log#L20945) |

另一场狂野天梯中，修补时间线生成实体 103、104 入手，均缺少公开牌名。可识别的实体 107 是回溯选项「维持时间线」。修补时间线继续待取证。逐卡清单更新至 203 / 345，剩余 142 个来源。[两张牌入手](https://github.com/RainerBlessing/hearthtrace/blob/f2d507d25bad42be957b447fe6bac6979073b561/tests/fixtures/opponent_concede_match.power.log#L6124)

**太阳之井漏牌的原因。** 旧版把生成动作记在对手的手牌实体上。该实体回到牌库时手牌记录被移除，之后即使卡名与创建者同时公开，原出牌行也找不回它。现在回库时保存子实体与原生成动作的关联，等卡牌公开再核实创建者。变形、已知换控、创建者冲突或断线会使待确认关联失效。用这局的第 50000 行和第 52300 行驱动构建后的悬浮窗，保持太阳之井详情打开，具名卡图由三张自动增加为四张。血瓣群系的四张也在地标激活分组。浏览器使用原局解析出来的详情和帧，未替代天梯同屏验收。

**工作树审查和构建。** 当前 320 个改动路径中，17 份变更 JSON 通过重复键检查，两套语言的 2,552 个键与占位符一致。集中执行工作区用例，首次结果为通过 4,366 项、失败 7 项、忽略 16 项。修复其中三个可定位的验证缺口：八张十水晶条件牌把规则表从 79 行增至 87 行，其中七张缺少规则夹具，已用 256589 英文卡库重新抽取；双方最高发掘层级已经写入饱和样本，字段数断言仍停在 344，现已核对 346 个字段及两个新字段的值。对应规则加载、15 项契约往返和 33 项规则表检查复核通过。36 项对手生成来源检查通过，含洗回牌库后揭示与同名来源实体冲突的回归。四条回放参考断言继续失败，本轮导出的 236 份差异文件与前次审查逐文件 SHA-256 相同。

## 米罗克的战吼和时间机器的亡语

此前清单把「具有回溯」当作米罗克战吼的全部入选条件，漏读了「任意职业」的限制。卡库 256589 中有六张中立回溯牌因此误入候选。它们是迅猛龙先锋、永世巫师、传送门卫士、时光流汇扫荡者、钟表先生克劳沃斯和时间之沙。现在米罗克只列各职业的回溯牌。Firestone 19.3.2 的 `main.js:524151` 同时检查回溯标签和职业。HDT 的米罗克类也使用明确排除中立的回溯池。[HDT 回溯候选实现](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/Cards/Pools/RewindCardPool.cs)

在 11 个职业各自的标准、狂野、普通竞技场及地下竞技场固定输入中，两端米罗克的候选均为相同的 11 张。时间机器的亡语写的是「随机获取一张回溯牌」，没有战吼的职业限制；同样四种输入中，时间机器的两端候选均为 17 个不同牌名，仍包含中立牌。加入针对两张来源的回归检查，现场播报员可列入两者，传送门卫士只能列入时间机器。

Firestone 的 256589 构筑发现汇总在这 11 张职业牌上共有 11,523 条计数。另有迅猛龙先锋 2 条，汇总内甚至还有酒馆冻结等无关项，无法从这些行还原属于哪一次战吼。米罗克继续保留「待取直接证据」。另查了 345 个来源里同样写着「发现任意职业」的其余四张：列王遗宝有职业限制，钥匙守护者艾芙瑞按双职业数组识别卡牌；符文供能魔像、旅行社职员在两端的固定狂野池里仍列出中立武器或地标。这两张单列待原局裁决，不能据米罗克的战吼同步收窄。

使用本轮宿主、随包卡库和规则查询了全部 345 个来源、11 个职业和 4 种赛制，共 15,180 次。相较前次保存的实际候选，按牌名和能否打开候选比较，只有米罗克的 44 个组合发生变化。与 Firestone 固定输入仍有差异的来源从 56 个减至 55 个。在狂野开局上放入两张已知手牌，构建后的悬浮窗分别显示「发现/生成池 · 11」和「发现/生成池 · 17」，两者均打开首屏九个卡面位。这个场面验证交互，原局未出现这两张牌。

## 欧米茄装配的发现、手牌标记和十水晶条件

Firestone 19.3.2 的 `main.js:525029` 根据职业列出欧米茄装配的机械。固定为狂野战士，Firestone 返回 170 个卡号，HearthMate 显示 160 张不同牌名，两端的 160 个牌名完全一致。六水晶与十水晶时，机械候选相同，实际拿牌方式不同。此前 HearthMate 在这两种情况下显示同一个候选池，没有提示当次能留几张。现在手牌中的装配会显示还差几个法力水晶，达到十个时显示可以保留全部三张，直到手牌满为止。

| 对局 | 出牌前的界面 | 同次结算 |
| --- | --- | --- |
| 狂野好友对战，第 5653 行 | 战士有 6 个水晶。悬停显示「还差 4 个法力水晶」和 160 张机械。 | 三张选项是砰砰机甲、可升级机器人和陵墓守望者。玩家选了可升级机器人，实体 111 进入手牌。[选中与入手](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ea0be6a8c2732f968ef5da574e590d333fe7d532/HearthstoneReplayTests/TestData/hatchling.txt#L5949) |
| 狂野电脑对战，第 18650 行 | 战士有 10 个水晶。手牌行有条件满足标记，悬停显示可以保留全部三张。 | 实体 153 砰砰机甲、154 载人飞天魔像、155 铍金毁灭者直接进入手牌。[三种机械的创建与入手](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a3389f07501fe451a1e5deff23647292dcc7f629/HearthstoneReplayTests/TestData/fatigue.txt#L18668) |
| 标准好友对战，第 15008 行 | 牧师有 10 个水晶，手中欧米茄医护兵有条件满足标记。 | 医护兵给安度因恢复 10 点生命，英雄的已受伤害从 15 降到 5。[治疗对象与实际数值](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/dbb433d03ad3efd60baa5bf323405b67f80a524a/HearthstoneReplayTests/TestData/bugs.txt#L15027) |

按 256589 英文卡文检索、逐张核对中文卡文，同一水晶门槛的可收藏牌还包括欧米茄防御者、欧米茄探员、欧米茄灵能者、欧米茄毁灭者、模玩泰拉图斯、抱石伙伴。八张均已接入。读取持有者的永久水晶数，区分双方。九个水晶加幸运币仍差一个，十个水晶即使本回合已用完仍满足。数值未知时不显示标记。三场界面验证使用原局经当前解析器得到的帧，其余边界使用受控输入。

**苦工的职业法术。** Firestone 的苦工处理函数位于 `main.js:525397`。对标准、狂野、普通竞技场和地下竞技场各自的固定卡池，逐一检查全部 11 个职业。44 次比较中，Firestone 单方出现的牌名全部属于中立法术。以战士为例，标准多列时间之沙、围攻城门、莎拉达希尔、通缉海报、欢迎回家，狂野再多艾泽拉斯的勇士、太阳之井。两个竞技场固定卡池都只多时间之沙、欢迎回家。苦工卡文要求获取「你职业的法术」，HearthMate 保留职业限制。

## 暴行祭礼的发现选项与本轮回归

标准对战的观战归档中，暴行祭礼发动后，黑暗之赐实体 251 同时建立了三只亡灵和三份赐福。第 11974、11991、12006 行分别将赐福 255、256、257 指向随从 252、253、254。第 12033–12035 行的选择列表只列出赐福。旧版面板因此显示三张 0 费牌。Firestone 19.3.2 的选择组件在主包 317384 行读取赐福标签来调整展示。HearthMate 现在根据公开的实体关联显示下面三组，每行保留自己的卡图、费用和实体编号。[原局中的三组选项](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0c7bdf79c82ca45a83bb02eed4e1fc10c430f34b/HearthstoneReplayTests/TestData/bugs.txt#L11974)

| 发现的随从 | 对应的黑暗之赐 |
| --- | --- |
| 玩具盗窃恶鬼（3 费） | 起床怒气 |
| 疯狂的炼金师（2 费） | 鹰身人之爪 |
| 套娃傀儡（4 费） | 短小利爪 |

鼠标移到随从或赐福任意一行，悬浮窗会并排打开这组选项的两张中文整卡。用第 12035 行的局面逐行悬停，六次都核对了对应的卡号、图片地址及解码尺寸（256 × 388）。保留最后一组浮层再切到对手选择时，旧卡图和发现选项一并收起。移除第一组选项的实体关联后，悬停起床怒气只打开它自己的卡面。另外两组仍按原记录配对。浏览器读取的是与桌面端同源的六张中文卡图。

只有这次选择创建的两张牌均有公开身份、控制者相符且实体指针有效时，界面才配对。去掉指针或替换其中一张的创建者后，另两组仍能显示。另一局对手的暴行祭礼选中了实体 110，之后公开的是它身上的赐福。结算后至该局结束，记录中仍无随从牌名，悬浮窗也未列出对手发现选项。第一份日志止于选择期间，因此这两局仍不能给暴行祭礼登记具名的最终产物。逐卡进度维持 200 / 345。[对手选择与入手](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L43610)

本轮检查了工作树中的规则数据、接口、宿主到前端的字段传递，以及构建后的发现面板。修正卡牌详情接口漏登的发掘查询参数、剩余一份残骸时的英文单数，补齐契约样本的 78 条字段路径。对按版本改变的变形费用补上测试局的构建号。影魔减费检查现在给出复制牌和对方原牌的实体关联，并保留套牌码以外手牌不应误亮的反例。

初次全工作区检查通过 4,330 项、失败 40 项、忽略 16 项。21 项依赖本地套接字或符号链接，已在正常 Windows 权限下复核通过。剩余失败中，卡牌、契约、接口和规则检查修复后分别复核。仍有 4 条回放基准断言失败，涉及 72 / 333 份事件与 158 / 336 份视图。最终导出的 236 份文件与上一包逐文件 SHA-256 一致。与仓库期望相比，119 份视图新增了我方手牌字段，15 份战棋随从池的等级数有变化。6 份战绩文件中，5 份与期望内容相同，另 1 份的差异在双打战棋最后一场战斗。本轮验证使用历史日志，尚缺炉石与 Firestone 的当场同屏验收。

## 安瑟教士的治疗条件与圣杖埃提耶什的装备效果

**安瑟教士（`WC_803`）。** Firestone 19.3.2 的 `main.js:92306` 同时查己方牌库法术和治疗来源。HearthMate 原先只有牌库法术候选。现在教士在手时可以标出能够治疗的伙伴。确定本回合已经治疗后，手牌行显示条件满足，治疗伙伴收起，已知牌库法术仍可查看。这个条件属于玩家，同一玩家的两张教士一起满足。已知的治疗累计值在正式对局事件中增加，或手中教士明确激活，都能提供依据。上回合的治疗、对方的治疗或首次读取的历史累计值都不能单独满足条件。

在一局标准好友对战中，马戏团医师（实体 12）给敌方瓦莉拉恢复 4 点生命，己方教士（28）的 `POWERED_UP` 随即变为 1。重放第 5485 行，悬停教士会标出手里的医师；第 5521 行，医师的描边消失，教士手牌行出现「本回合已恢复生命值」。战吼给出洞察、复苏、神圣化身。玩家选择洞察（选项实体 98），实际从牌库进入手牌的是洞察实体 31。历史文件在发现前未交付完整牌表，未用后来公开的选项回填当时的候选。[医师的治疗](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/78251b86678056e42f249a58dfe4011e6af73fcc/HearthstoneReplayTests/TestData/bugs.txt#L5486) · [教士的三个选项](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/78251b86678056e42f249a58dfe4011e6af73fcc/HearthstoneReplayTests/TestData/bugs.txt#L5688) · [选中与抽到洞察](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/78251b86678056e42f249a58dfe4011e6af73fcc/HearthstoneReplayTests/TestData/bugs.txt#L5803)

**圣杖埃提耶什（`TIME_890t`）。** Firestone `main.js:91921` 查己方圣者麦迪文及可能提供伤害、治疗的法术和生成牌。圣杖在手时，己方场上的圣者麦迪文有主要描边，圣杖牌行提示「你控制着麦迪文」。手里的麦迪文和待装备后使用的法术用次级描边。装备后，火球术、治疗之触改为主要描边，生成治疗法术的粗心的匠人维持次级。此时移除对麦迪文的费用提示。反向悬停火球术可定位当前装备的武器实体，武器离场后撤销。检查的 509 份转换器文件和 49 份 Coliseum XML 中未找到圣杖卡号；这些装备效果的前端验收使用标准对战开局加受控场面。

TeamAmerica 12 月 2 日的地下竞技场原片在 59:43 展示圣杖牌面与 10 点可用法力。此时场上只有己方圣地卡拉赞。59:46 装备为 1 攻 3 耐久，法力降到 0。1:01:20–1:01:21，持杖方打出永时火焰箭 `END_025`，对随从造成 6 点伤害，英雄从 23 回到 30。1:01:27，持杖方的夜影花茶分别对目标与自己造成 4 点伤害。当前卡表的两张牌基础伤害分别为 3 和 2。同一直播 1:08:00 展示 37.2 上线的星界尤格萨隆外观，原局构建号仍待日志确认。 [37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24315645/) · [装备](https://www.twitch.tv/videos/2946722543?t=0h59m43s) · [永时火焰箭](https://www.twitch.tv/videos/2946722543?t=1h1m20s) · [夜影花茶](https://www.twitch.tv/videos/2946722543?t=1h1m27s) · [版本画面](https://www.twitch.tv/videos/2946722543?t=1h8m0s)

11 月 5 日的标准原始日志构建 `255790` 另有永时火焰箭造成 6 点伤害、回复 12 点生命的完整结算。施法实体 398 的伤害和治疗记录在 324476 与 324491 行，英雄实体 58 的已受伤害从 12 变为 0。装备与移除时也分别有持杖方 `SPELLPOWER_DOUBLE` 和 `SPELL_HEALING_DOUBLE` 置 1、置 0 的成对记录。已逐项比对 `255790` 与 `258741` 的相关卡号、职业、费用、身材、耐久和卡文。 [旧版卡表](https://api.hearthstonejson.com/v1/255790/enUS/cards.json) · [当前卡表](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [卡表和录像帧核对结果](../target/coordination/overlay-removal/258741/arena-current/dark-deacon/karazhan-version-and-frames.json) · [装备与移除日志样本](../crates/hm-core/tests/fixtures/power-log/spellpower-double-2026-11-05.log)

三张牌的 0 费条件均有 `255790` 标准原始记录。中英文生产回放读取同一实体的手牌费用 `0` 和印刷费用 `10`。37.2 卡表仍采用相同条件，待补当前构建的 0 费原局。 [中英文生产回放](../target/coordination/overlay-removal/258741/arena-current/dark-deacon/karazhan-production.log)

| 变为 0 费的牌 | 已发生的条件 | `Power.log` 行号 |
| --- | --- | --- |
| 圣者麦迪文 `TIME_890` | 同侧圣地卡拉赞在场 | 563402–563407 |
| 圣杖埃提耶什 `TIME_890t` | 同侧圣者麦迪文在场 | 533147–533156 |
| 圣地卡拉赞 `TIME_890t2` | 同侧装备圣杖埃提耶什 | 294855–294859、377736–377740 |

协同提示覆盖三条费用条件。悬停圣者麦迪文可标记同侧卡拉赞，悬停卡拉赞可标记同侧圣杖。控有场上伙伴时使用主要描边，已知的手牌和牌库伙伴使用次级描边。地标冷却时仍计为在场，耐久耗尽或武器被替换时撤下提示。只给明确识别的当前手牌显示就绪提示，继续采用该实体上报的当前费用。以 `258741` 中英文卡库回放 `255790` 日志，三次动作各自收尾后，手牌均读到 `0 ← 10`，并分别标记场上实体 56、41 和 21。 [规则](../data/rules/highlights.json) · [受控回归](../crates/hm-core/tests/d63_highlights.rs) · [生产回放](../target/coordination/overlay-removal/258741/medivh-production.json)

通过本机 Antigravity CLI 咨询 Gemini 4 Carbon (High)。它指出单列圣杖名无法说明已装备状态，文案已改为明确的在场或装备状态。原审阅会话确认 `Atiesh is equipped` 和三条最终中文提示均清楚。手牌徽标和详情共用完整的状态语句。开发页按生产回放提供的实体悬停，中英文各过两种窗口尺寸，合计 12 组。每组核对了手牌条件徽标、详情状态、场上伙伴卡图和当前费用。 [开发页回执](../target/coordination/overlay-removal/258741/medivh-browser.json) · [Carbon 审阅发现](../target/coordination/overlay-removal/258741/carbon-medivh-badge-review.json) · [英文改后复核](../target/coordination/overlay-removal/258741/carbon-medivh-correction-review.json) · [中文改后复核](../target/coordination/overlay-removal/258741/carbon-medivh-final-zh.json)

**圣地卡拉赞（`TIME_890t2`）。** Firestone 19.5.8 的 `karazhan-the-sanctum.ts` 取任意职业的 8 费随从，并沿用直接召唤排除巨型的规则。HearthMate 补上候选池。按 `258741` 卡库和相同的空起始牌表，四种模式的 11 个职业均与 Firestone 按牌名一致。以牧师为例，标准 38 张、狂野 164 张、普通和地下竞技场各 32 张。狂野的卡号差异来自 Firestone 同时列出核心与旧印刷版本。1:00:02–1:00:04 的地下竞技场画面也显示末次激活后同时出现两个随从。 [两端候选差异](../target/coordination/overlay-removal/258741/arena-current/dark-deacon/karazhan-258741-parity.json) · [末次激活](https://www.twitch.tv/videos/2946722543?t=1h0m2s)

新解析以地标的实际激活确认召唤。标准原始记录里，实体 55 第一次激活召出累世巨蛇 `TIME_022` 和破链灾星霍格 `JAIL_384`，第二次在耐久耗尽后召出石头穴居人 `BE_994` 和擎天雷龙 `DINO_431`。回放逐次确认游戏报告的 `CREATOR`、控制方和冷却标签，并用对手视角核对详情的归属。第二次在召唤前已把地标移入墓地，仍能在激活结算后显示四个实际产物。 [生产回放](../target/coordination/overlay-removal/258741/arena-current/dark-deacon/karazhan-production.log) · [回归](../crates/hm-core/tests/dynamic_related.rs)

本轮用构建后的悬浮窗核对了 11 次悬停与牌行标记。59 项协同回归、33 项规则表检查通过，与上一包的 236 份回放差异输出逐份哈希一致。这两张均不在 345 个共用生成来源之内，原局产物进度仍为 200 / 345。

## 织命者、玻璃骑士和黑血的治疗协同

此前织命者可以显示可能生成的德鲁伊法术，却漏了正在场上、可以实际触发它的吸血随从。冒险原局第 12426 行，水晶树妖（实体 288）发起攻击，英雄实际恢复了 1 点生命。随后织命者（实体 102）的效果生成小型法术玉石（实体 301）。用当前程序读取该局时，攻击前悬停织命者能标出树妖。效果结算后，在对手已使用行点击织命者，能看到「触发效果生成的已揭示卡牌 · 1」。同一窗口另列 203 张按随包卡库计算的候选。这个回放属于旧版冒险对战。[攻击与治疗](https://github.com/Zero-to-Heroes/coliseum/blob/755440ba9159ed26c40019d59ca397cc8e4045dd/replays/replay_bg_no_mulligan.xml#L12426) · [实际产物](https://github.com/Zero-to-Heroes/coliseum/blob/755440ba9159ed26c40019d59ca397cc8e4045dd/replays/replay_bg_no_mulligan.xml#L12461)

三张来源都认自己的治疗。直接恢复生命的法术、仍有吸血的场上随从可以触发。已经结算过战吼的大地之环先知，只有在重新获得吸血等治疗能力后才会亮。产生绷带、召唤吸血随从、真言术：耀所需的攻击、真言术：宴的回合结束治疗都用次级描边。粉丝俱乐部在场上时根据当前实体判定，已知可用时用主要描边，冷却中或冷却状态未知时用次级描边，耐久耗尽就移出。治疗转为伤害时，停止显示该玩家的治疗伙伴。沉默来源也会停止它的反向描边。安瑟教士和圣杖埃提耶什的后续修复见[治疗条件与装备效果](#安瑟教士的治疗条件与圣杖埃提耶什的装备效果)。

这批改动涉及的自然产物以前已逐卡登记，进度仍为 200 / 345。

### 本轮工作区回归审查

盘点了 292 个修改文件、1 个删除文件和 25 个新增文件。17 个变更 JSON 通过解析及重复键检查，中英文各 2,544 个翻译键，具名占位符相符。对协同功能沿日志解析、实体状态、卡牌查询、悬浮窗描边和交付包逐层核对。场上粉丝俱乐部原有两个断点：后端只扫描了武器和随从，前端也只给武器行标记了场上区域。修复后，在最终构建的六组悬停场景中，同一地标实体 9120 依次出现主要描边、次级描边，耗完耐久后退出高亮。对方的同名实体 9121 始终没有被误选。

58 项协同回归和 33 项规则表检查均通过。全量回放基准仍有 72 / 333 组事件和 158 / 336 组视图与仓库期望不同。与改动前留存的 236 份差异输出逐文件比较，文件集合和 SHA-256 全部相同。抽查 `deckExtras-67f902204131` 时，实体 21 从手牌回库后才揭示为 B2，当前只在已知牌库显示一次，总剩余为 1。地下竞技场样本的对手已使用列表仍为 8 种，导入牌表仍为 25 行。未调整基准。本轮未进行天梯或竞技场双端同屏实战。

## 阵亡和施法触发的四张协同牌

鱼人魔术师、女巫的坩埚、特殊坐骑商人原来都能查询生成规则，却没有标出能让它们发动的现有卡牌。燃魂者瓦利亚还有另一处问题：被沉默的友方亡灵只显示为弱关联，瓦利亚自己被沉默后依然提示能触发。已逐张修正。Firestone 19.3.2 主包的四个生成函数分别位于 523595、532571、519608、528535 行。

| 来源 | 什么会亮 | 对局核对 |
| --- | --- | --- |
| 鱼人魔术师 | 场上其他友方鱼人的阵亡能触发它。手里可先打出的鱼人显示为准备牌。 | 狂野练习第 6141 行，悬停手牌实体 5 能标出己方场上的螃蟹骑士。这段记录验证场面；后来另从实战录像确认了[两张生成的传说随从](#鱼人魔术师团队协调员黑曜亡魂和跨鞍飞驰的实际产物)。[原局](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/85447b13ad66eae93b942da328088326865c218a/HearthstoneReplayTests/TestData/bugs.txt#L6144) |
| 女巫的坩埚 | 场上其他友方随从的阵亡都能触发。 | 普通竞技场，第 298415 行的场上只有加基森名媛符合。名媛随后阵亡，坩埚 12 生成手牌 108。等第 307707 行揭示「异变」并结算后，在浏览器点击对手坩埚行可见这张卡图。该历史赛季的完整候选池仍未知。[阵亡与生成](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d8b0907a4067490a7cb2f7fa0794ca47c11f1368/HearthstoneReplayTests/TestData/bug.txt#L298484) · [异变揭示](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d8b0907a4067490a7cb2f7fa0794ca47c11f1368/HearthstoneReplayTests/TestData/bug.txt#L307707) |
| 特殊坐骑商人 | 高亮手里可施放的法术。反过来，悬停手牌法术也会标出场上仍有效的商人。 | 狂野练习，第 15191 行可标出四张手牌法术，包括水晶之力。两行后打出的正是水晶之力，商人随即召唤闪狐。[施法和召唤](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6ceb71268d5162328e0225a50decf6185169f062/HearthstoneReplayTests/TestData/bugs.txt#L15193) |
| 燃魂者瓦利亚 | 被沉默的友方亡灵仍能以阵亡触发瓦利亚。瓦利亚自己被沉默后取消这项协同。 | 用同一场景的两只梦魇融合怪核对，只有未休眠的那只获得主要描边。瓦利亚效果产生暗影法术的自然记录仍待补。 |

在真实标准天梯开局后加入受控场面，比较了修复前后的悬停结果。构建后的悬浮窗完成七次交互核对，涵盖手牌、场上来源、反向悬停和沉默。另用普通竞技场原局结算后的记录核对了对手已使用行的卡图。

规则检查还发现旧计数少登了三个手牌变形规则，规则夹具也缺已被生成池引用的熔岩之刃。已对照旧包和 256589 英文原卡库补齐。33 项规则表检查及沉默对象的专项回归通过。这批修复没有增加已知产物的来源数，逐卡仍为 200 / 345。

## 龙眠净化者在原地替换牌库里的牌

潜行者在狂野电脑练习中打出龙眠净化者（实体 15）。战吼给牌库里的 24 个实体逐一标上来源，实体号和位置都沿用原牌。后来其中的实体 24 以「隐藏」进入我方手牌，日志同时给出了牌名和创建者 15。用当前记牌器读取原始文件，我方手牌第六格显示「隐藏」，来源显示「龙眠净化者」。这场原局只确认这一张产物的牌名，其余 23 个标记只证明受到了战吼影响。[战吼和 24 个标记](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d874b1ab4b6ac49f173bc8fc81682f7d648e4833/HearthstoneReplayTests/TestData/bugs.txt#L2100) · [隐藏的牌名与创建者](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d874b1ab4b6ac49f173bc8fc81682f7d648e4833/HearthstoneReplayTests/TestData/bugs.txt#L2606)

按该局的狂野和潜行者条件，Firestone 19.3.2 的固定输入列出 2,183 张候选，HearthMate 的固定输入和原局查询均列出 445 张。两边都含「隐藏」。Firestone 此处的职业筛选也允许中立牌，HearthMate 按卡文只取发动方职业。候选数量使用随包卡库，历史对局只能证明当时抽到了「隐藏」。

原实现能追踪新建的牌库实体，漏掉了这类沿用旧实体的变形。现在按战吼、发动者和被标记的实体记录来源，原来公开过的旧牌名随变形失效。仅更新位置或对手暗抽时仍隐藏牌名。两次打出同名净化者后公开第一张的产物时，历史行仍归到第一次出牌。来源互相冲突时保留未知。这些对手视角的边界用定向回放核对，原始练习日志来自潜行者本人。

从同一批 509 份历史文本里还能追到两次确实发动、但这段对局始终没有揭示产物牌名的效果。迷时始祖幼龙（实体 57）被抽到，生成的手牌实体 195 标有来源 57。虚空召唤（实体 14）生成手牌实体 78，来源为 14。两张仍计入待取证。当前 345 个来源中，200 个有原局产物证据，145 个待补。[迷时始祖幼龙](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L88836) · [虚空召唤](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/213ad5b314d16b971e82363c2805021db329395d/HearthstoneReplayTests/TestData/bugs.txt#L1100)

### 本次回归与构建

复现时先公开对手牌库里的精灵弓箭手，再让净化者替换它，最后只更新实体的位置。修复前，旧牌名重新出现在已知牌库；修复后，该实体继续保持未知，另一张未被替换的弓箭手仍然可见。同一战吼中明确揭示新牌名后，重复的来源标记也会保留新牌名。35 项来源关联回归和事件类型枚举核对通过。

本轮盘点了 293 个已跟踪变更路径和 25 个新增路径。17 个变更 JSON 文件通过解析和重复键检查，中英文各 2,544 个翻译键，键名、具名占位符一致。整个工作区的所有编译目标通过检查。事件与记牌结果的基准比对仍报错，236 份差异输出与上一版逐文件哈希相同。本轮没有新的双端同屏实战。

## 转换器历史对局中的四十八个生成来源

从 Firestone 公开的对局转换器 Git 历史取回 509 份内容不同的 TestData 文本，逐份校验 Git 对象哈希。一个文件可能包含多局，同一局也可能出现在多个修订中。下表每个来源只记一次；每个产物都追到自己的实体、效果和区域。新增 48 个原先缺证据的卡号，累计 **199 / 345**，仍有 **146** 个缺直接产物。

| 来源 | 原局模式 | 当次实际产物（括号内为实体号） | 两端固定输入核对 | 原始日志 |
| --- | --- | --- | --- | --- |
| 侦察 `AV_710` | 标准天梯 | 入手 提里奥·弗丁（264）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e0e3e43e27f043df47258a083f08702c8c35bafa/HearthstoneReplayTests/TestData/bugs.txt#L21728) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e0e3e43e27f043df47258a083f08702c8c35bafa/HearthstoneReplayTests/TestData/bugs.txt#L22104) |
| 紫色烟雾 `BOT_084` | 乱斗 | 入手 青铜传令官（104），入手 机械袋鼠（105）。 | 两端均含 2/2 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/08b3e2295b1f5635a33c3f4b7eab38768539bfb4/HearthstoneReplayTests/TestData/bug.txt#L168247) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/08b3e2295b1f5635a33c3f4b7eab38768539bfb4/HearthstoneReplayTests/TestData/bug.txt#L168271) |
| 唤醒 `BT_006` | 标准天梯 | 入手 非公平游戏（204），入手 深度冻结（206），入手 虚空之风传送门（208），入手 奥术智慧（210），入手 考前刷夜（212），入手 冰爆冲击（214），入手 虚空之风传送门（216），入手 法术反制（218）。 | 两端均含 7/7 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a91cc48eaf9c97dfee977c9086baf4c3e3d5e70d/HearthstoneReplayTests/TestData/bugs.txt#L56558) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a91cc48eaf9c97dfee977c9086baf4c3e3d5e70d/HearthstoneReplayTests/TestData/bugs.txt#L57922) |
| 复苏 `BT_252` | 英雄对决 | 入手 心灵视界（261）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/9431d142c8495d54b1c1b1c154f9904277270925/HearthstoneReplayTests/TestData/bugs.txt#L12308) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/9431d142c8495d54b1c1b1c154f9904277270925/HearthstoneReplayTests/TestData/bugs.txt#L12484) |
| 先到先得 `CFM_313` | 单人对局 | 入手 蟾蜍雨（873）。 | 命中随职业输入而变，未确认施放职业 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/898ead708a304dd5cadfd516cd5b4ff89351bf61/HearthstoneReplayTests/TestData/bugs.txt#L173759) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/898ead708a304dd5cadfd516cd5b4ff89351bf61/HearthstoneReplayTests/TestData/bugs.txt#L173874) |
| 卡雷苟斯 `CORE_DAL_609` | 狂野好友对战 | 入手 冰冷案例（188）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/357020450b7f94842461646714c03b23bed4656f/HearthstoneReplayTests/TestData/bugs.txt#L14619) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/357020450b7f94842461646714c03b23bed4656f/HearthstoneReplayTests/TestData/bugs.txt#L14823) |
| 迅猛龙先锋 `CORE_EDR_004` | 单人对局 | 黑暗之赐 81 来自先锋 30。首次选中的实体 82 是圣光战马，第 3184 行回溯。第二次选中并入手的 82 是凶恶的鳞皮兽。 | 凶恶的鳞皮兽两端全职业均有，圣光战马两端均仅牧师有 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5b197c64ec455724dba95c75d30eb709def98891/HearthstoneReplayTests/TestData/bugs.txt#L2575) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5b197c64ec455724dba95c75d30eb709def98891/HearthstoneReplayTests/TestData/bugs.txt#L4586) |
| 呓语魔典 `CORE_KAR_009` | 标准天梯 | 入手 能量之泉（135）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d82f25a949e16143a1af8fa0e1d65ccf1e14b7e7/HearthstoneReplayTests/TestData/bugs.txt#L3244) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d82f25a949e16143a1af8fa0e1d65ccf1e14b7e7/HearthstoneReplayTests/TestData/bugs.txt#L3250) |
| 远古雕文 `CORE_UNG_941` | 标准好友对战 | 入手 玩具故障（162）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/eb5dd2cabd716089918e3a626bf600cc353bec10/HearthstoneReplayTests/TestData/bugs.txt#L15979) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/eb5dd2cabd716089918e3a626bf600cc353bec10/HearthstoneReplayTests/TestData/bugs.txt#L16176) |
| 特殊坐骑商人 `DAL_774` | 单人对局 | 进场 闪狐（170）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6ceb71268d5162328e0225a50decf6185169f062/HearthstoneReplayTests/TestData/bugs.txt#L15215) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6ceb71268d5162328e0225a50decf6185169f062/HearthstoneReplayTests/TestData/bugs.txt#L15227) |
| 碧蓝龙探险者 `DRG_102` | 狂野好友对战 | 入手 阿莱克丝塔萨（118）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/4788c165242248253127e73a1b635f818d8f8566/HearthstoneReplayTests/TestData/plagiarize.txt#L9828) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/4788c165242248253127e73a1b635f818d8f8566/HearthstoneReplayTests/TestData/plagiarize.txt#L9996) |
| 青铜龙探险者 `DRG_229` | 狂野天梯 | 入手 龙人打击者（325）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a355a44aa5722580075daa816447daa54773e9d7/HearthstoneReplayTests/TestData/bugs.txt#L17033) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a355a44aa5722580075daa816447daa54773e9d7/HearthstoneReplayTests/TestData/bugs.txt#L17241) |
| 翡翠龙探险者 `DRG_313` | 单人对局 | 入手 阿莱克丝塔萨（133）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6ceb71268d5162328e0225a50decf6185169f062/HearthstoneReplayTests/TestData/bugs.txt#L11443) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6ceb71268d5162328e0225a50decf6185169f062/HearthstoneReplayTests/TestData/bugs.txt#L11593) |
| 共生术 `EDR_273` | 单人对局 | 入手 生命火花（94）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e884acb8d9445400856201b098bbc2b02c5ec09f/HearthstoneReplayTests/TestData/bugs.txt#L1864) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e884acb8d9445400856201b098bbc2b02c5ec09f/HearthstoneReplayTests/TestData/bugs.txt#L2221) |
| 黑暗的龙骑士 `EDR_456` | 标准天梯 | 入手 暮光幼龙（96）。黑暗之赐实体 93 属于来源 9，选择 96，进入手牌后公开为暮光幼龙。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/540f2489cb771bb5399ba7b090a293d1c5dd81ef/HearthstoneReplayTests/TestData/bugs.txt#L2342) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/540f2489cb771bb5399ba7b090a293d1c5dd81ef/HearthstoneReplayTests/TestData/bugs.txt#L5961) |
| 巅峰无限 `ETC_206` | 标准天梯 | 入手 奥术防御者（93）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/631a44235bef96a769ec5f08709e58976679482b/HearthstoneReplayTests/TestData/bugs.txt#L3199) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/631a44235bef96a769ec5f08709e58976679482b/HearthstoneReplayTests/TestData/bugs.txt#L3350) |
| 在轨卫星 `GDB_462` | 竞技场 | 入手 融合独奏团（86），入手 融合独奏团（90）。同一张在轨卫星连续两次发现，选中的两张都是融合独奏团。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/c5aec3a91c7ea8920b0e455a7c26edc98dbbde25/HearthstoneReplayTests/TestData/bugs.txt#L75357) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/c5aec3a91c7ea8920b0e455a7c26edc98dbbde25/HearthstoneReplayTests/TestData/bugs.txt#L75742) |
| 影像操作师 `GDB_723` | 地下竞技场 | 入手 月球开拓者（149），入手 变异生命体（151），入手 变异生命体（153）。三个入手实体里有两张变异生命体。 | 两端均含 2/2 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L65461) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L65876) |
| 女巫的学徒 `GIL_531` | 单人对局 | 入手 终极巫毒（710）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/898ead708a304dd5cadfd516cd5b4ff89351bf61/HearthstoneReplayTests/TestData/bugs.txt#L155644) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/898ead708a304dd5cadfd516cd5b4ff89351bf61/HearthstoneReplayTests/TestData/bugs.txt#L155649) |
| 女巫的坩埚 `GIL_819` | 竞技场 | 入手 异变（108）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d8b0907a4067490a7cb2f7fa0794ca47c11f1368/HearthstoneReplayTests/TestData/bug.txt#L298489) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d8b0907a4067490a7cb2f7fa0794ca47c11f1368/HearthstoneReplayTests/TestData/bug.txt#L307707) |
| 产品延期 `MIS_305` | 地下竞技场 | 进场 踏青驼鹿（93）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L15019) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L15208) |
| 武装教士 `ONY_022` | 标准天梯 | 入手 神圣寿司卷（85）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L137269) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L137405) |
| 龙火护符 `ONY_029` | 标准天梯 | 进场 始生幼龙（296），进场 灭世巨龙死亡之翼（300）。 | 两端均含 2/2。原局的死亡之翼为 CS3_036，卡库 256589 的可用同牌为 LEG_CS3_036 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e0e3e43e27f043df47258a083f08702c8c35bafa/HearthstoneReplayTests/TestData/bugs.txt#L24564) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e0e3e43e27f043df47258a083f08702c8c35bafa/HearthstoneReplayTests/TestData/bugs.txt#L24747) |
| 可疑的炼金师 `REV_000` | 标准天梯 | 入手 爆炸符文（86）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L14770) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L14926) |
| 污泥仆从 `REV_947` | 标准天梯 | 入手 受祝福的货物（88）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L123590) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L123746) |
| 死灵殡葬师 `RLK_116` | 标准天梯 | 入手 凋零打击（179）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d1681cdd13fff64b53de5b37ab32fd30037e563f/HearthstoneReplayTests/TestData/bugs.txt#L16562) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/d1681cdd13fff64b53de5b37ab32fd30037e563f/HearthstoneReplayTests/TestData/bugs.txt#L16725) |
| 广阔智慧 `RLK_546` | 标准天梯 | 入手 冰锥术（183），入手 奥术智慧（188）。 | 两端均含 2/2 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e0e3e43e27f043df47258a083f08702c8c35bafa/HearthstoneReplayTests/TestData/bugs.txt#L12353) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/e0e3e43e27f043df47258a083f08702c8c35bafa/HearthstoneReplayTests/TestData/bugs.txt#L12466) |
| 青铜龙军团 `RLK_917` | 标准天梯 | 入手 胆大的幼龙（193）。发现的龙与另外召唤的固定幼龙分开计。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L12406) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L12588) |
| 恶魔研习 `SCH_158` | 英雄对决 | 入手 恶魔卫士（198）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/cd8468bbce3656b678a445093ee56e143b611aec/HearthstoneReplayTests/TestData/mask_of_mimicry.txt#L9075) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/cd8468bbce3656b678a445093ee56e143b611aec/HearthstoneReplayTests/TestData/mask_of_mimicry.txt#L9269) |
| 体能研习 `SCH_237` | 地下竞技场 | 入手 石槌掌锚手（106）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/c461d44a822da31b1561989d67b34cd7da7fc00d/HearthstoneReplayTests/TestData/torch.txt#L7499) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/c461d44a822da31b1561989d67b34cd7da7fc00d/HearthstoneReplayTests/TestData/torch.txt#L8826) |
| 教师的爱宠 `SCH_244` | 对决 | 进场 异种群居蝎（239）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0b0431fdd11d0f5f7d4224780bf8af53ba745d08/HearthstoneReplayTests/TestData/bugs.txt#L65181) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0b0431fdd11d0f5f7d4224780bf8af53ba745d08/HearthstoneReplayTests/TestData/bugs.txt#L65192) |
| 卷轴管理者 `SCH_245` | 对决 | 入手 秘法宝典（268）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0b0431fdd11d0f5f7d4224780bf8af53ba745d08/HearthstoneReplayTests/TestData/bugs.txt#L69091) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0b0431fdd11d0f5f7d4224780bf8af53ba745d08/HearthstoneReplayTests/TestData/bugs.txt#L69299) |
| 戏法图腾 `SCH_537` | 狂野天梯 | 进场 黑暗天际（83）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L219601) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/56c1b2cc91bcaa17466da88eb0f4f5e022fd99cc/HearthstoneReplayTests/TestData/bugs.txt#L219622) |
| 现场播报员 `TIME_034` | 标准天梯 | 装备 海绵斧（247），装备 燃薪之剑（248）。此处取双方装备后保留的时间线。其他样本含回溯撤销的武器。 | 两端均含 2/2 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/540f2489cb771bb5399ba7b090a293d1c5dd81ef/HearthstoneReplayTests/TestData/bugs.txt#L31359) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/540f2489cb771bb5399ba7b090a293d1c5dd81ef/HearthstoneReplayTests/TestData/bugs.txt#L31392) |
| 冲击波 `TRL_317` | 竞技场 | 入手 寒冰护体（111），入手 蒸发（112），入手 寒冰护体（113），入手 冰锥术（114）。 | 两端均含 3/3 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a83d8381ac25b0e113830e7ce4792e8ba9dfce97/HearthstoneReplayTests/TestData/Power_1.log.txt#L281122) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a83d8381ac25b0e113830e7ce4792e8ba9dfce97/HearthstoneReplayTests/TestData/Power_1.log.txt#L292126) |
| 法术卷积者 `TSC_643` | 标准天梯 | 入手 法力虹吸（118）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/b79c3eb228a2b2d01a143e889d78385f4efe6de8/HearthstoneReplayTests/TestData/bugs.txt#L6345) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/b79c3eb228a2b2d01a143e889d78385f4efe6de8/HearthstoneReplayTests/TestData/bugs.txt#L6603) |
| 积雷母舰 `TSC_645` | 标准天梯 | 进场 机械鲨鱼（211），进场 艾萨拉的清道夫（212）。同一次亡语召唤两种不同的机械。 | 两端均含 2/2 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5141d1d27f1bff221ecd0282132a34b81a182fab/HearthstoneReplayTests/TestData/bugs.txt#L18290) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5141d1d27f1bff221ecd0282132a34b81a182fab/HearthstoneReplayTests/TestData/bugs.txt#L18324) |
| 太阳看护者 `TTN_039t` | 标准天梯 | 入手 神圣寿司卷（128）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L177400) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L177408) |
| 符文装饰 `TTN_845` | 单人对局 | 入手 沉默咒符（83），入库 沉默咒符（85），入库 沉默咒符（87）。先取得一张沉默咒符，另外两张洗入牌库。两个牌库实体后来分别公开。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/f4a32d4d0e4c58c291245a5a3f1c38162eef4449/HearthstoneReplayTests/TestData/bugs.txt#L2695) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/f4a32d4d0e4c58c291245a5a3f1c38162eef4449/HearthstoneReplayTests/TestData/bugs.txt#L13552) |
| 卡亚矿石造物 `TTN_925` | 标准天梯 | 入手 地狱烈焰（154）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L126082) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L126238) |
| 陶罐商人 `ULD_282` | 标准天梯 | 入手 鱼人袭击者（92）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/cd8468bbce3656b678a445093ee56e143b611aec/HearthstoneReplayTests/TestData/lady_liadrin.txt#L4308) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/cd8468bbce3656b678a445093ee56e143b611aec/HearthstoneReplayTests/TestData/lady_liadrin.txt#L5787) |
| 扎罗格的王冠 `VAC_702t` | 标准天梯 | 入手 末世的姆诺兹多（272），进场 末世的姆诺兹多（273），进场 末世的姆诺兹多（274）。273 的创建者是王冠 237，274 的创建者是 273。两个 4/6 均由王冠同一次效果召唤。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ef5802a28965572eca3565a69c014463ce37d453/HearthstoneReplayTests/TestData/bugs.txt#L34036) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ef5802a28965572eca3565a69c014463ce37d453/HearthstoneReplayTests/TestData/bugs.txt#L37734) |
| 农场小助手 `WW_358` | 标准天梯 | 入手 虚魂下士（114）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L118119) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L118310) |
| 弗林特·枪臂 `WW_379` | 标准天梯 | 入手 农场小助手（215）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L146034) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L146043) |
| 持枪要挟 `WW_411` | 标准天梯 | 入手 热浪来袭（138）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L123213) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/5060eeb4f49e9d72d854998fe5f93a64010d1f2b/HearthstoneReplayTests/TestData/bugs.txt#L123407) |
| 虚空经文 `YOG_507` | 标准好友对战 | 入手 奥术智慧（139）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/c53be8f02f5c2e902f7f08981e32022361faaf58/HearthstoneReplayTests/TestData/bugs.txt#L9045) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/c53be8f02f5c2e902f7f08981e32022361faaf58/HearthstoneReplayTests/TestData/bugs.txt#L9202) |
| 黑暗符文 `YOG_511` | 单人对局 | 入手 石英碎击槌（108）。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/73cf45aeacdeb1ad06a7ff76f747f85ce29e33a9/HearthstoneReplayTests/TestData/bugs.txt#L6710) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/73cf45aeacdeb1ad06a7ff76f747f85ce29e33a9/HearthstoneReplayTests/TestData/bugs.txt#L6912) |
| 钥匙守护者艾芙瑞 `YOP_018` | 标准天梯 | 入手 荣誉护盾（127），入手 荣誉护盾（130）。战吼选中的实体 127 与法术迸发生成的复制 130 各自入手，都是荣誉护盾。 | 两端均含 1/1 | [来源](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a91cc48eaf9c97dfee977c9086baf4c3e3d5e70d/HearthstoneReplayTests/TestData/bugs.txt#L17841) · [产物](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/a91cc48eaf9c97dfee977c9086baf4c3e3d5e70d/HearthstoneReplayTests/TestData/bugs.txt#L18162) |

右列用随包卡库 256589 的固定狂野输入，按来源对应的职业对比 Firestone 和 HearthMate 的候选。不同实体的同名牌在实际产物列各自保留，在候选列仅计一种。此列用于判断两端是否列出原局产物。历史标准、竞技场轮换和冒险的完整合法范围需按各自版本另核。

扎罗格的王冠在原标准天梯对局中召唤的第二张末世的姆诺兹多以前会漏掉。原始日志先让王冠生成第一只，再以第一只为创建者生成第二只。现在用同一次出牌的直接效果、创建者实体及已召唤卡面核对第二只。后续再打另一张王冠时，前一次出牌的随从不能作为本次的依据。浏览器实点这条对手出牌行，实际召唤分组显示两张 4/6，另有一张后来公开的手牌。同一轮也点验了影像操作师的三张入手牌、产品延期休眠的踏青驼鹿，以及积雷母舰亡语召唤的两只机械。

下列三份对手视角日志都缺少具名结果。混乱品味已另由[两次实战录像](#绿洲歹徒与混乱品味的四次发现)补齐。暴行祭礼有一局可以读取三张亡灵备选，但文件在选择完成前结束。混乱品味与旅行社职员分别看到选中实体 89、90 进入手牌，两张弃选牌有名字，选中实体在这两局都没有公开牌面。 [暴行祭礼的选项](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/0c7bdf79c82ca45a83bb02eed4e1fc10c430f34b/HearthstoneReplayTests/TestData/bugs.txt#L11887) · [混乱品味的选择](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/631a44235bef96a769ec5f08709e58976679482b/HearthstoneReplayTests/TestData/bugs.txt#L2619) · [旅行社职员的选择](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/ece7f18c7730f6e74f986d47275fbfd379489132/HearthstoneReplayTests/TestData/bugs.txt#L2472)

来源归属专项通过 34 项。全量回放仍有 236 份输出与仓库基准不同，本次与光明之翼修复版逐文件哈希一致。

## 八个生成来源的原局结果

检查 Firestone 回放组件 Coliseum 历史中的 49 个不同 XML 文件，按来源效果、目标实体和后续公开牌名核对。下表八个卡号原先都缺直接样本。逐卡记录现有 **151 / 345** 个来源取得过具名产物，余下 **194** 个。核心版和原版各占一行。

| 来源 | 模式 | 当局发生了什么 | 标准 / 狂野候选命中（卡库 256589） |
| --- | --- | --- | --- |
| 幽光鱼竿 `BT_018` | 标准天梯 | 同一把武器 59 在两次攻击后触发，分别把美味飞鱼 194、沙漠爵士芬利 209 直接置入手牌，创建者均为 59。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/13bb356eafe5416a594cf04494512ec3a26cda3d/replay.xml#L11405) | 0/2 · 2/2 |
| 魔杖窃贼 `SCH_350` | 标准好友对战 | 实体 62 的连击从 96、97、98 中选了 97，后来打出时公开为能量之泉。另一方的实体 18 从烈焰风暴、远古谜团、能量之泉中选了烈焰风暴 130。另一次只看到 125 入手，牌名未知。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/dbcd5dcd0485b622ee97ed887dfb3e3a4e7cb869/replay.xml#L1661) · [第二组明牌选项](https://github.com/Zero-to-Heroes/coliseum/blob/dbcd5dcd0485b622ee97ed887dfb3e3a4e7cb869/replay.xml#L3537) · [另一场标准天梯](https://github.com/Zero-to-Heroes/coliseum/blob/f5d09f895109621251f80d39e670770eb1289e41/replay.xml#L5639) | 1/2 · 2/2 |
| 能量之泉 `BT_021` | 标准好友对战 | 上行选到的 97 随即打出，从 102、101、103 中选了 102。102 入手后公开为法力飓风，创建者为 97。此局只验证三选一；牌库无随从时保留三张仍缺直接样本。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/dbcd5dcd0485b622ee97ed887dfb3e3a4e7cb869/replay.xml#L1758) · [选中 102](https://github.com/Zero-to-Heroes/coliseum/blob/dbcd5dcd0485b622ee97ed887dfb3e3a4e7cb869/replay.xml#L1782) | 0/1 · 1/1 |
| 沼泽龙蛋 `GIL_816` | 标准天梯 | 两枚龙蛋 39、56 的亡语分别生成暮光幼龙 132、夜鳞龙后 138。两张龙牌都进入对应玩家手牌。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/693c0a6eacff187e7e1e9c4a73379664f9dd09aa/replay.xml#L5152) | 1/2 · 2/2 |
| 深蓝系咒师 `DRG_075` | 狂野天梯 | 恶魔猎手第一次打出 59，得到法力燃烧 118 和吞噬魔法 119。第二次打出 51，两张都是法力燃烧（165、166）。出牌行分开显示两次战吼，同名的两张都保留。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/aa9e205b0f94f610576b52845db6bd940f631809/replay.xml#L4340) | 0/2 · 2/2 |
| 不虚此行 `ULD_136` | 标准天梯 | 德鲁伊从 117、111、114 三个正式选项中选了 114，随后打出镰刀德鲁伊。同一实体再变成抉择形态。此局可以确定原始选牌，跨职业施放时的候选仍缺对局证据。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/90a242624b9fd0e52a6e66c0a87ecd121efa74b0/replay.xml#L2650) | 0/1 · 1/1 |
| 织命者 `DAL_355` | 历史单人冒险 | 织命者 102 的八次治疗触发依次产生小型法术玉石、过度生长、青玉绽放、弗洛普的神奇黏液、蛛网、终极感染、水晶之力、星辰坠落。后两张的抉择子实体另有创建者和区域。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/755440ba9159ed26c40019d59ca397cc8e4045dd/replays/replay_bg_no_mulligan.xml#L12461) | 0/8 · 8/8 |
| 光明之翼 `EX1_189` | 历史乱斗、单人冒险 | 乱斗中，光明之翼 18 的战吼生成匿名手牌 186，首次公开时为维西纳，仍标有创建者 18。另一次单人冒险中，实体 59 将魔精大师兹伊希 402 直接置入手牌。 [原局](https://github.com/Zero-to-Heroes/coliseum/blob/e1f0c967fd594c3f2380ea2306b588c8eef94a04/replay.xml#L7511) · [揭示](https://github.com/Zero-to-Heroes/coliseum/blob/e1f0c967fd594c3f2380ea2306b588c8eef94a04/replay.xml#L8282) · [冒险](https://github.com/Zero-to-Heroes/coliseum/blob/11adb6750adae83413a54aba0b0b0e01d85cf9ed/replay.xml#L14105) | 0/2 · 2/2 |

右列将原局中不同的产物逐张与两端的标准、狂野固定输入比对，核心和经典同卡按卡号前缀归一。两端对表中实际产物的命中数相同。历史标准的合法范围与卡库 256589 的轮换不同。单人冒险和乱斗两行只比较卡面规则，无法据此还原当时的特殊卡池。

公开回放以 XML 储存。本次将实体、区域、动作块、选择及揭示事件按原序投给 HearthMate 解析器，按对手座位查询出牌记录。对局中的隐藏身份只在实体公开后计入。浏览器加载本次构建使用的悬浮窗，点击光明之翼、不虚此行、深蓝系咒师、魔杖窃贼和能量之泉五个来源，逐个检查真实查询结果对应的卡图。此项属于回放与浏览器验收，炉石客户端同屏实战仍待验收。

发现并修复了光明之翼在乱斗历史里的漏记。修正前，维西纳已经打出，来源行仍给出 839 张普通候选，实际产物为空。修正后，维西纳公开前没有结果，公开后只显示这一张卡图。特殊模式缺少可验证的生成范围时，公开实体仍可归回对应的那次出牌。

与本次改动直接相关的来源归属回归用例通过 33 项。重新跑过对局事件和记牌器界面投影，两套金标仍有差异。本次的 236 份差异输出与上一 Windows 包逐文件哈希一致。

## 星辰排列、能量塑形师与手牌变形前的费用

对手手里的两张牌即使同时变形，变形前的费用也可能不同。旧查询使用当前整手牌，不能回答某一张暗牌可能变成了什么。现在按来源实体、出牌序号、目标实体保留变形前最后公开的费用。点击对手已使用行可按费用查看当次候选。来源再次打出后，先前已公开的产物归在此前的出牌下。没有费用记录的实体单列。Firestone 19.3.2 主包第 70025、70037 行把这两个来源列入暗牌隐藏逻辑，第 92752 行附近可见手牌与牌库的联动选择器。

标准天梯归档 `61cd31c4` 第 26651、51414 行两次打出星辰排列。下列候选在施放**前**从同一份原始日志重放算出。实际变形记录从后续日志读取。[星辰排列卡文](https://hearthstone.blizzard.com/en-us/cards/98253-the-stars-align/)

| 原局位置 | 变形前的手牌 | 在手费用 | 后来实际变成 |
| --- | --- | --- | --- |
| 26688、26807 | 两张传送门卫士 | 各 3 | 各变成一张 6 费破鳞盾卫 |
| 26926、27005 | 两张预言师 | 各 7 | 10 费阿迦玛甘、10 费棘嗣幼龙 |
| 27089 | 阿凯欧斯，印刷费用为 3 | 0，第 26482 行确认 | 3 费白鸽学徒 |
| 51460、51551 | 上次变出的阿迦玛甘和棘嗣幼龙 | 仍各为 7 | 10 费年兽、10 费托尔托拉 |
| 51636 | 裂魂者阿扎莉娜 | 7 | 10 费被俘的纳斯雷兹姆 |

八个结果全部命中。构建后的悬浮层分别显示 224、11 个候选，手牌中的五个和三个实际目标逐一高亮。对手视角另用受控输入验证，标准、狂野、普通及地下竞技场均按单张手牌取池。同名来源再次打出且没有变形时，不沿用之前的候选。能量塑形师在 28.6.2 从增加 2 费改为增加 3 费。历史版本缺号时不能确定这一费用。星辰排列涉及十费上限时按版本处理。旧版本超出十费档和缺少对应法术费用档的实际去向仍待原局。[28.6.2 版本说明](https://hearthstone.blizzard.com/en-us/news/24056185/28-6-2-patch-notes) [32.2 变形费用规则](https://hearthstone.blizzard.com/en-gb/news/24198086)

585 份归档、验收日志及夹具中，本轮找到一份星辰排列的直接原局，没有找到能量塑形师的直接原局。两张来源均在 345 张共用规则名单之外。

同一份标准原局仅更换观察方后，首次施放的候选分成 3 费 148 张、6 费 65 张、10 费 11 张，第二次仅剩 10 费 11 张。这个回放另外暴露了打出身份的回归：杂项标签里仍可带变形前的卡号，导致后续打出白鸽学徒、两张破鳞盾卫时，历史栏误显示阿凯欧斯、两张传送门卫士。解析器现在忽略隐藏变形后的附带卡号，在独立揭示或明确进入公开区域时采信卡面。第 27955、30670、30845 行的出牌结算逐一恢复为白鸽学徒和两张破鳞盾卫。第二次施放后，这三张仍在此前的公开产物里。原局记录来自施法方，这项对手视图验证使用换席回放。

本轮工作树有 293 个已跟踪变更和 25 个新增文件，17 个变更 JSON 通过解析与重复键检查，中英文各 2,544 个翻译键及其占位符一致。工作区全目标编译通过，15 个接口往返用例和 10 个生成规则用例通过。金标仍有 72 / 333 个事件用例及 158 / 336 个界面投影用例不一致，和上一交付的 236 个差异输出文件逐字节相同。该结果尚不足以确认其余路径都无回归。

## 阿莱纳希的变形结果与三张手牌的协同高亮

阿莱纳希 `EDR_493` 的战吼使手牌中的随从变成随机恶魔，并保留原随从的属性和费用。Firestone 主包第 514495 行以随从类型、恶魔种族筛选，第 70034 行还将阿莱纳希列入对手暗牌身份的隐藏名单。HearthMate 之前已有恶魔筛选，但对手手牌原地变形时会清除身份，无法把该实体连回战吼。[暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/115928-alarashi/)

现在使用对局、发动方、打出的阿莱纳希实体、出牌序号和直接发生变形的手牌实体确认候选。费用和属性的说明随卡图显示。在受控对局中，一次战吼改变了两张手牌，第三张手牌保持原状。其他来源嵌套触发、另一方施放、仅打出而未发生变形，均不会给对应手牌挂上恶魔候选。对手私下变形的日志即使带有结果卡号，也只显示候选。后续独立公开后才显示末日守卫。再次被其他效果变形的实体会失去这次战吼的候选，同手另一张保持有效。百变泽鲁斯或其变形附魔再次自行触发时则继续显示随机随从，直到其他效果改写它。

以卡库构建 256589 和同一组手牌输入，标准得到 41 个恶魔候选，狂野 190 个，竞技场和地下竞技场各 29 个。浏览器中能从首屏滚动到第 190 张。两份标准天梯归档 `2a51dd43` 和 `cf94be25` 分别在第 21963 行和第 4679 行出现阿莱纳希，均没有可追溯到该战吼的手牌变形结果。能否随机变成阿莱纳希自身仍缺直接证据。四个模式的数字来自受控输入。

BigDavehs 的天梯实战录像给出了两张具名结果。16:53 的手牌中可见已降到 1 费的血蓟幻术师和 2 费的脊针爬虫。17:00 阿莱纳希战吼结算，17:03 玩家放大了 2 费 2/6 的邪鬼皇后，17:06 放大了 1 费 2/4 的年兽。年兽和邪鬼皇后的印刷费用分别是 10 和 8。用 256589 的恶魔猎手实算，两端狂野候选均包含两张，现版标准候选均只有年兽。这局没有变出第二张阿莱纳希。[玩家原局 16:53–17:06](https://www.youtube.com/watch?v=02JWA3EOVhQ&t=1013s)

对手手牌发生这次变形时，HearthMate 现在保留该实体已观测到的费用和攻击力。点击已打出的阿莱纳希可以查看本次变形后独立公开的结果。以原局两张结果构造对手隐藏视角，揭示前详情只有候选，第一张公开后显示年兽，第二张公开后才追加邪鬼皇后。其他效果再次改写实体后，之前的费用会清掉，后续露面的末日守卫也没有被记到阿莱纳希名下。缺变形事件、错误发动方、嵌套其他来源三种情况均未产生这次战吼的归属。录像是玩家自己的视角。

在 1920 × 1080 和 1366 × 768 的悬浮层中点击对手出牌行，190 张狂野候选持续可见，已揭示区随事件从空变为年兽、再追加邪鬼皇后。两张卡图分别标出「变形时 1 费」和「变形时 2 费」。再次打出阿莱纳希时，旧结果归入以前那次战吼。新变形没有可核实的旧费用时，不画费用标记。

| 悬停的我方手牌 | 已在构建后的悬浮窗观察到的描边 |
| --- | --- |
| 阿莱纳希、星辰排列 | 冰风雪人亮，火球术保持原状。悬停冰风雪人时，能反向找到手里的来源。 |
| 能量塑形师 | 火球术亮，冰风雪人保持原状。悬停火球术时，能反向找到能量塑形师。Firestone 对应选择器在第 92752 行。 |

六次悬停均核对了被描边的手牌实体。同名对手牌和悬停的来源本身均未被选中。24 项规则与接口检查通过，回放对比的 236 份差异输出与上一包逐字节相同。现行金标仍有 72 / 333 组事件及 158 组视图不一致。

### 阿莱纳希的新增战吼取证

MarkMcKz 的 40 张狂野套牌只含一张 DBF 115928。两局均能看到该牌从手中打出、手牌变形及随后展开的具名结果。下表卡号是 `258741` 双语生产候选中对应牌名的卡号。 [起始牌表及完整原片](https://www.youtube.com/watch?v=A33ukXiNu2s)

| 战吼画面 | 随后认出的手牌 |
| --- | --- |
| 2:37 | 2:40 海盗帕奇斯 `CFM_637`，2:42 血缚小鬼 `SW_084`，2:51 虚魂破坏者 `BOT_226`，2:55 渊狱魔犬希拉格 `TSC_219`。 [出牌与手牌](https://www.youtube.com/watch?v=A33ukXiNu2s&t=157s) |
| 6:54 | 7:01 祭献小鬼 `VAC_943`，7:05 融合独奏团 `ETC_409`，7:09 唤魔者克鲁尔 `CFM_750`，7:13 凶恶的入侵者 `GDB_226`，7:15 血蓟幻术师 `EDR_780`。 [第二次出牌与手牌](https://www.youtube.com/watch?v=A33ukXiNu2s&t=411s) |

第二局 6:51 入手的是暮陨者艾维娜 `GIL_800`。7:15 同一手牌位置的血蓟幻术师仍是 5 费 3/7。按这条牌序重建的中英文生产回放均读回同一手牌实体的牌面、5 费、原始费用 3 和 3 点攻击。回放中的实体编号和 `258741` 是测试值。输入为 `A33ukXiNu2s/alarashi-aviana-reconstruction.power.log`，回放入口为 `hammer-replay` 的 `alarashi_aviana_video`，收据为 `alarashi-aviana-production.txt`。 [艾维娜入手](https://www.youtube.com/watch?v=A33ukXiNu2s&t=411s) · [血蓟幻术师](https://www.youtube.com/watch?v=A33ukXiNu2s&t=435s)

Turantula Gaming 的标准成就录像套牌也只含一张 DBF 115928。7:20 打出阿莱纳希，7:24 可见手牌变化，7:27 展开 2/2 的基尔加丹 `GDB_145`。现版两种语言的狂野候选均包含上述九张及基尔加丹。融合独奏团的全种族与希拉格的巨型机制均得到实际结算支持。暮光灵媒师和基尔加丹所属系列后来退出标准，因此按现行狂野资格复验。 [标准成就原片](https://www.youtube.com/watch?v=ZGdQDd3mq9U&t=440s) · [标准轮换公告](https://hearthstone.blizzard.com/en-us/news/24267727/35-0-patch-notes)

两份可复查的历史 XML 中也出现过 `EDR_493`。2025 年 7 月 build `223542` 的实体 155 由基尔加丹的传送门 `GDB_145e` 产生后进入牌库。另一份公开回放的实体 141 是永时坚垒 `TIME_446` 的暂存选项，随后进入墓地。加上本机归档，共按内容扫描 833 份日志、回放和测试输入。阿莱纳希的自身资格仍需一场能把该战吼与另一张手牌变成 `EDR_493` 对上的原局。 [传送门原局](https://hsreplay.net/replay/dxNsepYm7pBaFKYCdvLMLN)

复读两局 build `255790` 标准原始日志。第一局在第 21900 行公开野兽绊索 `JAIL_879` 的实体 235，第 21963 行由该实体在场上创建阿莱纳希 248。第二局第 4679 行由 `DINO_412` 实体 44 在手里创建阿莱纳希 101。两处都有 `FULL_ENTITY - Creating` 和明确的 `CREATOR`。12 月 2 日复查五份公开构筑牌表索引，共读入 395 条记录，未找到阿莱纳希或三张卧底的主牌实战线索。 [两次创建的行号及标签](../target/codex-firestone-continuation/actual-evidence/dec2-2145-transform/alarashi-other-effects-255790.json) · [公开牌表盘点](../target/codex-firestone-continuation/actual-evidence/dec2-2145-transform/source-index.json)

解析器现在也能由同一实体的 `TRIGGER` 找回阿莱纳希当次打出记录，包括其嵌在同一实体的 `POWER` 内的情况。滑行者巨怪原始日志提供了后一种结算块结构。用 258741 中英文生产卡库复跑四种赛制，共 48 组。阿莱纳希的三种结构在结果公开前只提供来源，公开后在当次战吼详情保留实际给出的卡号和已知费用。三张卧底均在公开后确认同一手牌和对应的剧毒、法术伤害或潜行标签。回放主动给出了同名结果，用来验证读取和展示。四张牌能否在实战中变成自身仍需独立原局。 [原始块结构](../target/coordination/overlay-removal/258741/arena-current/dec2-cthun-real-source-stacks.json) · [双语四模式回执](../target/codex-firestone-continuation/actual-evidence/dec2-2145-transform/hand-transforms-production.json)

RedbeardHS 的另一份历史竞技场原片在 0:10 展示 `EDR_493` 的传说组选秀。38:48 保留完整手牌，38:54 从手中打出阿莱纳希，38:57 同一次战吼改变三张随从。幸运币与昆虫利爪的牌面和费用保持原样。该轮在 43:10 的首败后进入五张弃牌的重抽界面，可确认为地下竞技场。录像于 2026 年 3 月 3 日发布，尚未获得当局的数值构建号。 [选秀](https://www.youtube.com/watch?v=WftT4jWfFb4&t=10s) · [施放前的手牌](https://www.youtube.com/watch?v=WftT4jWfFb4&t=2328s) · [打出与结算](https://www.youtube.com/watch?v=WftT4jWfFb4&t=2334s) · [地下场重抽](https://www.youtube.com/watch?v=WftT4jWfFb4&t=2590s)

| 同一手牌槽的原牌 | 变形后 |
| --- | --- |
| 搁浅巨鲸 `VAC_934` | 贪婪的地狱猎犬 `EDR_891`，7 费 4/20。 [放大牌面](https://www.youtube.com/watch?v=WftT4jWfFb4&t=2340s) |
| 莱恩国王 `TIME_875t` | 3 费小鬼骑士。录像未提供其印次卡号。 [同次结算后的手牌](https://www.youtube.com/watch?v=WftT4jWfFb4&t=2344s) |
| 梦魇龙裔 `EDR_890` | 深海融合怪 `TSC_069`，3 费 4/2，属于全种族。 [随后放大的牌面](https://www.youtube.com/watch?v=WftT4jWfFb4&t=2395s) |

按画面顺序重建地下场输入，在 258741 中英文生产解析和手牌模型各跑两次，分别使用小鬼骑士的 `AT_021`、`WON_099`。四次均读回三张同位置的结果和原费用，幸运币及武器保持原样。回放中的实体号与构建号是测试值。258741 标准 11 个职业的候选都有猎犬，狂野 11 个职业都有猎犬、深海融合怪和小鬼骑士，后者使用 `AT_021` 作为同名候选。当前普通及地下场的 22 组候选均未列这三张，旧赛季的变形结果留作历史证据。阿莱纳希能否变成自身仍待 37.2 原局。 [重建输入](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/redbeard-reconstruction.power.log) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/redbeard-production.log) · [258741 英文候选](../target/codex-firestone-continuation/actual-evidence/dec2-printings/self-candidate-enUS.tsv) · [258741 中文候选](../target/codex-firestone-continuation/actual-evidence/dec2-printings/self-candidate-zhCN.tsv)

另一份韩语原片由狂野德鲁伊视角拍摄，作者公布的 30 张牌串经生产解码确认为狂野德鲁伊。1:57 对手恶魔猎手以 2 费打出 5/5 的阿莱纳希，2:01 可见对手手牌变形。2:03 的暴风城吹笛人 `SW_459` 显示为 1 费 1/1，2:04 的渊狱至尊 `BT_734` 显示为 2 费 1/1，两张都在牌面下标出来源为阿莱纳希。2:03 同屏放大的 5 费阿莱纳希是来源提示。其余暗牌未逐个揭示。这段录像于北京时间 2025 年 12 月 4 日发布，画面未提供实际构建号。 [1:57 对手出牌](https://www.youtube.com/watch?v=wR2dDABNRBc&t=117s) · [2:03 具名结果](https://www.youtube.com/watch?v=wR2dDABNRBc&t=123s) · [34.2 补丁说明](https://hearthstone.blizzard.com/en-gb/news/24244423)

比对录像发布前相邻的 `231191`、`231720` 与现行 `258741`，三张牌的中英文卡文、费用、身材、种族、系列和机制一致。两次 258741 双语生产重建先显示暗牌的战吼来源，公开后在同一次对手战吼下只列出这两张牌及保留的 1 费、2 费。重建使用了受控实体号和结算块，未推断变形前的卡号。两张具名产物均在现行狂野候选内，阿莱纳希的自身候选仍标待确认。 [三个构建对照](../target/codex-firestone-continuation/actual-evidence/dec2-post-2338-acceptance/cards-231191-231720-258741.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-post-2338-acceptance/alarashi-korean-production.json)

#### 阿莱纳希在一局狂野中的七张变形结果

新增的 2025 年 10 月 1 日公开短片在约 0:06 打出阿莱纳希。作者牌组码解码为 30 张狂野恶魔猎手，只有一张 `EDR_493`。约 0:09.5 至 0:10 可辨认同次变形后的七张手牌，依序为怒缚蛮兵、邪犬、灵魂窃贼、祭献小鬼、癫狂的游客、小鬼骑士和次中音号小鬼。历史卡表有两个常规系列的小鬼骑士及一个预留核心记录，原片可确认牌名。阿莱纳希一直留在场上，这次七张手牌都变成了其他随从。画面未提供该局的数字构建。以 `228373`、`228587` 对照 `258741`，阿莱纳希及上述七张随从的常规系列印次在双语卡文、费用、身材、种族和机制字段一致。 [发帖录像及作者牌组码](https://www.reddit.com/r/hearthstone/comments/1nvgyn4/) · [逐帧、牌组码和卡表回执](../target/codex-firestone-continuation/actual-evidence/dec3-self-transform-1805/observations.json)

2025 年 4 月 3 日发布的翡翠梦境成就录像在 1:25 实打阿莱纳希，1:26 能看清手牌变形，1:30 展示 1 费 1/1 阿克蒙德 `GDB_128`，1:32 弹出「Outer Demons」第一阶段成就。该局赛制和数字构建仍待确认。阿克蒙德在参考卡表 `217964` 和 `219197` 是 7 费 7/7，在 `258741` 是 6 费 6/6。另一张公开原截图的历史栏把场上的阿莱纳希标为光明之翼创建。自身变形继续等待能把同次战吼与手牌结果 `EDR_493` 连起来的原局。 [成就原片](https://www.youtube.com/watch?v=nigjCqX7fEs&t=85s) · [光明之翼的创建者标记](https://i.redd.it/mr2nbnd8rvbh1.png) · [关键帧及版本对照](../target/codex-firestone-continuation/actual-evidence/dec3-self-transform-1805/observations.json)

`223542` 原始日志也有一次同名卡号的独立来源。第 6961 行创建阿莱纳希实体 155，第 6984 行的创建者是基尔加丹传送门实体 142，随后在第 6988 行进入牌库。判读同名结果须把本次手牌改写和战吼来源连起来。 [创建及入库原件](../target/codex-firestone-continuation/actual-evidence/dec3-kiljaeden-deck/original-223542.power.log#L6961)

#### 同次变形的身材与费用

12 月 3 日的 258741 受控输入复现了详情偏差。阿莱纳希同次变形把 7 费、4/20 的实体公开为贪婪的地狱猎犬，修正前的详情回包给出 7 费和新牌面印刷的 5/3。同一实体后来入场，场面已经能按入场标签读回 4/20。现在对手已用牌的当前及早期结果只记录该次手牌实体定义明确提供的 `ATK` 和 `HEALTH`。只给一个数值时另一项留空，包括只给 0 点攻击的情况。定义没有新攻血时，详情保留已知费用，手牌追踪仍保留同一实体此前已读到的攻击。晚到的揭示及上场标签按当时状态处理。 [修正前失败回执](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/alarashi-r12-before.log) · [修正后回归](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/alarashi-r12-after.log) · [双语四模式 24 组回放](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/alarashi-public-stats-after.json)

沿用上面的韩语原片对照。原片的暴风城吹笛人和渊狱至尊都显示 1/1，费用分别为 1 和 2。258741 中英文各跑一组只按公开时点还原的输入，以及一组在受控变形定义里补齐明确攻血的输入。前者只读回来源、卡号和费用；后者还逐张读回 1/1，结果在两组中都等到牌面公开才入详情。实体号、标签落点及构建号来自重建，录像仍是历史狂野样本。 [两张 1/1 的原片](https://www.youtube.com/watch?v=wR2dDABNRBc&t=123s) · [两种日志口径的双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/alarashi-korean-production.json)

`hm-core` 和 `hm-golden` 共 1,672 项通过，5 项沿用原标记忽略。核心测试的严格 Clippy 和所改 Rust 文件的格式检查通过。此回执覆盖后台详情，悬浮层攻血标注另由协调会话走 Carbon 审阅和验收。 [全量回归](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/core-golden.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/core-clippy.log)

Chromium 开发版复现了变形结果有费用、缺攻血提示的问题。方案咨询中，Gemini 4 Carbon (High) 指出“保留属性”容易让人把数值理解为当前攻血。中英文提示现写明是变形时记录的攻击力和生命值。对手已用牌的最近与早期变形分组显示 `4/20`、`4/?` 和 `1/1`，两项均未知时省略攻血标签。两种语言各复查了阿莱纳希、同类揭示分组与 `6/6` 召唤分组，共六组通过。915 项前端测试与宿主、Wasm 严格 Clippy 通过。Gemini 4 Carbon (High) 通过本机 Antigravity CLI 终审实际差异，分组和显示两段均通过。 [修正前 Chromium](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/browser-before.json) · [Carbon 咨询](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/carbon-warm-plan.log) · [修正后 Chromium](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/browser-after.json) · [前端测试](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/ui-test.log) · [分组终审](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/carbon-final-routing.log) · [显示终审](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/carbon-final-display.log)

另补四组 Chromium 分页校验。中英文详情都在第 65 张历史变形牌显示 `?/20`，分别覆盖继续滚动加载和浏览器无法建立观察器时一次补齐两条路径。 [分页结果](../target/codex-firestone-continuation/actual-evidence/dec3-alarashi-stats-ui/browser-pagination.json)

#### 恶兆邪火生效时的历史变形

2 月 17 日发布的国服术士截图里，阿莱纳希已在场。手牌可读 3 费愤怒的女祭司和 0 费末日守卫，下一张截图两者已上场，身材为 5/8 和 6/6。作者描述变形前对应全地形虚空猎犬和恐惧地狱火，并记录恶兆邪火已经生效。34.6 对应的 `235290` 和当前 `258741` 双语卡表中，两张原随从与阿莱纳希的费用、身材、效果一致，两种结果的卡文变化为排版和标点。截图缺数字构建、赛制和变形前的同一手牌位置。原帖的另一段描述还提到变形产物阿克蒙德，该描述仍缺同实体或同牌位证据，阿莱纳希变出自身仍待核。 [原帖与原图](https://www.taptap.cn/moment/772831855559837912) · [34.6 公告](https://hearthstone.blizzard.com/en-us/news/24242740) · [双语卡表对照](../target/codex-firestone-continuation/actual-evidence/dec3-transform-origin/taptap-20260217/card-face-comparison.json)

12 月 3 日补核术士取得阿莱纳希的路径。旧帖所附标准代码经生产入口解码，主牌各有两张恶兆邪火 `GDB_121` 和挟持射线 `GDB_123`。作者描述阿莱纳希 `EDR_493` 来自挟持射线。原帖另有编号 5516713、50 秒的封面视频，公开播放接口返回 `INVALID_XUA`，网页播放会话超时。这段视频的画面仍待核。对照 235290 与 258741 的双语卡表，三张牌和两个附魔的所查字段逐项一致。恶兆邪火和挟持射线已随「深暗领域」轮出标准，阿莱纳希仍是恶魔猎手标准牌。258741 中英文离线卡库查询了所配系列，未加载带版本的在线标准资格缓存。 [玩家原帖](https://www.taptap.cn/moment/772831855559837912) · [暴雪轮换公告](https://hearthstone.blizzard.com/en-us/news/24267727/) · [双语卡面、历史来源及播放回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-133619/flame-transform-evidence.json)

已按精确卡号筛 2 份本机原日志、117 份工作区日志或回放输入，未找到同一局同时出现阿莱纳希与恶兆邪火或其附魔的片段。近三天公开主播牌表的 3 条狂野术士、2 条狂野恶魔猎手、28 条标准恶魔猎手记录经生产解码均无这三个卡号，作为找原片的筛查。现版验收需要同一施法方的恶兆邪火生效记录，以及阿莱纳希战吼前后同一实体或手牌位置的可见费用变化。 [原日志筛查](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-133619/flame-raw-input-review.json) · [主播与历史牌组码生产解码](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-133619/flame-deck-code-search.json)

## 三张卧底首次入手与变形后的悬停

2024 年 2 月 8 日有一份确实出现海加尔山卧底的回放。秘密通道（实体 65）结算时，实体 48 在手牌中以 4 费海加尔山卧底公开。15:52:59 同一实体变成 8 费巨人之父霍迪尔，但 CHANGE_ENTITY 的创建者是实体 62，且位于 62 号黄金狗头人的 POWER 块内，同一动作还改了另外三张牌。这个八费结果属于黄金狗头人，不能用来认定卧底每回合的四费变形范围。核查 211 份本地公开选择回放时，可疑的海盗、核心版空中悍匪也各出现一次，均未以来源身份结算。[海加尔山卧底原局](https://hsreplay.net/replay/m6Uvj8Fj2oszj8BCpr77ti) · [可疑的海盗原局](https://hsreplay.net/replay/ifstSqnyoKoaFz75FJrq6x) · [空中悍匪原局](https://hsreplay.net/replay/TmLvBUp7Nd5eKV7miGUy29)

卧底以原始牌面入手时，原先的悬浮窗使用通用生成池标题。现在，悬停我方或对手已公开的卧底都会在候选卡图上方写明下回合变形的费用与附加能力。用发布核心分别查询双方的三张手牌，发布前端六次均展示了对应标题和首屏九张候选卡图。敦霍尔德卧底显示 3 费及剧毒，黑色沼泽卧底显示 2 费及法术伤害 +1，海加尔山卧底显示 4 费及潜行。已触发而牌名仍隐藏时显示本次变形候选；同一实体亮牌后可查看下一回合的候选；移除持续变形附魔后该预览消失。这些交互以注入事件核对，当前游戏客户端同屏仍待验收。

对手手里的卧底第一次发生可识别的变形后，手牌列表和牌背上的标记都会显示这次变形的已知属性。敦霍尔德卧底显示「原3 · 剧毒随从」，黑色沼泽卧底显示「原2 · 法术伤害 +1 随从」，海加尔山卧底显示「原4 · 潜行随从」。「原」是变形结果的牌面费用。若游戏公开了当前费用，标记优先显示当前值，详情保留牌面费用。用发布版解析同一张暗牌从附魔挂上、触发、改费、亮牌、再次变形到移除附魔的顺序，三张牌均只在对应触发生效后带上该提示。再把这三张手牌和各自的牌桌标记送入发布版界面，两个位置都显示了相同的信息，其中黑色沼泽卧底改费后显示为 1。牌名在游戏公开前保持未知。

2024 年 2 月 18 日，一名竞技场玩家报告海加尔山卧底变成了「老腐和老墓」。原图可见场上 2/8 的老腐和老墓带潜行效果，画面未包含变形前的手牌。2023 年 12 月 15 日，另一名玩家报告黑色沼泽卧底变成了「排污助理」，帖子没有附日志或录像。[竞技场原帖和截图](https://www.reddit.com/r/hearthstone/comments/1atqo31/mount_hyjal_imposter_into_maw_and_paw_on_arena_so/) · [排污助理原帖](https://us.forums.blizzard.com/en/hearthstone/t/hemet-jungle-hunter-doesnt-activate-barrels-of-sludge/117989)

海加尔山卧底另有一份潜行者竞技场选秀记录，第 6 选选中该牌并列入最终套牌。该选秀页、老腐和老墓截图和黄金狗头人改写同一实体的 XML 来自三个不同对局，分别记录了选入、场面潜行和外部变形。 [第 6 选与最终套牌](https://www.heartharena.com/arena-run/gg7p99) · [场面截图](https://www.reddit.com/r/hearthstone/comments/1atqo31/mount_hyjal_imposter_into_maw_and_paw_on_arena_so/) · [外部变形原局](https://hsreplay.net/replay/m6Uvj8Fj2oszj8BCpr77ti)

12 月 2 日再按 `WON_077`、`WON_077e` 和 `WON_077e2` 扫描 828 份去重的日志、回放和测试输入。只命中上述黄金狗头人对局的公开回放 XML 及其 Power 格式日志，两份都没有卧底附魔卡号。另在三个包含时光之穴的轮换中找到四次选秀出选，当次玩家均选了另一张牌。另一条玩家自述也提到老腐和老墓，尚缺同局回放。扫描结果在 `target/codex-firestone-continuation/actual-evidence/dec2-hyjal-affect-source-scan.json`。 [28.4 轮换 3:24](https://www.youtube.com/watch?v=xVCotFjWRwg&t=204s) · [28.4 轮换 1:51](https://www.youtube.com/watch?v=nyvwC_DjqmE&t=111s) · [31.0 轮换 2:10](https://www.youtube.com/watch?v=iByM_MsBXBg&t=130s) · [34.4 轮换 3:35](https://www.youtube.com/watch?v=MfsRsVVKj4s&t=215s) · [玩家自述](https://www.reddit.com/r/hearthstone/comments/1ggslbc/)

用卡库 256589 查询潜行者的海加尔山卧底，以及法师的黑色沼泽卧底。各自的狂野与普通、地下竞技场固定候选分别包含老腐和老墓（`WW_357`）和排污助理（`WW_041`），标准均无对应牌名。Firestone 19.3.2 第 524353、515886 行分别要求 4 费、2 费随从。这两份玩家报告都没有给出手牌变形过程。黑色沼泽卧底另有录像可确认三种结果，[见原局逐帧记录](#黑色沼泽卧底在同一局里的三次变形)。三张卧底能否变成自己仍待核对。

补查 31.0 季的两局公开潜行者竞技场，录像均从选秀开始，最终牌表都未收录 `WON_077`。37.2 狂野候选仍有同名差异。HearthMate 列出海加尔山卧底自身，Firestone 列出克苏恩的子嗣与乐队经理精英牛头人酋长。两张都有禁止普通随机生成的标记。要确认同名结果，还需看到这次变形后牌面为 `WON_077` 并获得潜行。 [DoseofCoffee 的成套牌表](https://www.youtube.com/watch?v=3qzkP43XC7U&t=551s) · [Mifundi 的成套牌表](https://www.youtube.com/watch?v=HWtmm7iIV40&t=461s) · [暴雪卡库](https://hearthstone.blizzard.com/en-us/cards/102614-mount-hyjal-imposter/)

另外两份竞技场归档分别在第 17 和第 29 选把 `WON_077` 纳入最终牌表。两份都列出各局职业与胜负，缺原局链接。28.4 的另一段潜行者选秀录像在 2:30 和 4:50 两次给出卧底，随后牌表分别新增 Contraband Stash 和 Bounty Wrangler。Coykins 的狂野理论组牌含两张卧底，发布页缺对局。 [第 17 选和战绩](https://www.heartharena.com/arena-run/qzdc44#choices) · [第 29 选和战绩](https://www.heartharena.com/arena-run/893vk9#choices) · [2:30 出选](https://www.youtube.com/watch?v=b7VYW6SaAPY&t=150s) · [2:39 选入行](https://www.youtube.com/watch?v=b7VYW6SaAPY&t=159s) · [4:50 出选](https://www.youtube.com/watch?v=b7VYW6SaAPY&t=290s) · [5:02 选入行](https://www.youtube.com/watch?v=b7VYW6SaAPY&t=302s) · [狂野牌表](https://www.hearthpwn.com/decks/1438461-stealth-rogue)

12 月 3 日补查阿莱纳希及三张卧底的 37.2 线索。HSGuru 近三日的对应职业列表有 36 条主播牌表，解码得到 28 个不同牌串，主牌与备牌均未命中四个精确卡号。Firestone 近三日的普通与地下各四职业对局、选秀表共 16 份，也未找到四张的行。这四张所属的翡翠梦境和时光之穴均不在当前竞技场七系列，场中跨系列生成及特殊选秀需要逐局证据。更新后的生产解析器重跑四卡、双语四模式 48 组，三张卧底仍在牌面公开后按对应实体显示剧毒、法术伤害或潜行。四张牌都还缺能确认当前构建、同次来源与同卡号结果的原局。 [官方赛季系列](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes) · [原表时间与命中范围](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/source-index.json) · [主播牌串对账](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/hsguru-transform-production.json) · [变形回放](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/hand-transforms-production.json)

这次增查的公开竞技场档案显示，猎人 `3s613g` 第 12 选实选敦霍尔德卧底 `WON_026`，最终 8–3。恶魔猎手 `riz9px` 首选阿莱纳希 `EDR_493`，最终 6–3。两页可核精确卡图和最终牌表，原局的数字构建及手牌事件仍待取得。12 月 3 日 13:50:42 后新增或改写的 80 份去重回放格式输入均未命中这四个卡号及其附魔。四张的同名变形仍按同一次触发及同一手牌实体的精确卡号验收。 [猎人第 12 选](https://www.heartharena.com/arena-run/3s613g#choices) · [恶魔猎手首选](https://www.heartharena.com/arena-run/riz9px#choices) · [新增输入筛查](../target/codex-firestone-continuation/actual-evidence/dec3-self-transform-1805/later-originals.json)

### 海加尔山卧底在同一轮竞技场的两次变形

SaveFile17 在 2024 年 2 月发布的竞技场原片保留了完整选秀和后续对局。9:50 潜行者面对鲨鱼拳击手 `WON_138`、废料回收 `TTN_719` 和海加尔山卧底 `WON_077`，10:02 套牌栏确认选入卧底。这一轮使用 28.4 开启的竞技场轮换，原片未公开精确客户端构建号。 [三选一](https://www.youtube.com/watch?v=jCu7nVcHE68&t=590s) · [已选套牌栏](https://www.youtube.com/watch?v=jCu7nVcHE68&t=602s) · [当季卡池及选秀规则](https://hearthstone.blizzard.com/en-gb/news/24046221/note-della-patch-28-4/)

| 这一轮的对局 | 原牌与回合变化 | 公开的变形牌面 |
| --- | --- | --- |
| 第一局 | 24:38 抽到 `WON_077`。26:00 仍在同一手牌位置，右侧是持枪要挟。己方进入 9 水晶回合时，该位置的牌面改变。 [抽到卧底](https://www.youtube.com/watch?v=jCu7nVcHE68&t=1478s) · [变形前](https://www.youtube.com/watch?v=jCu7nVcHE68&t=1560s) | 26:05 可读出 4 费博学者普克尔特 `SCH_428`，牌面带蓝色遮罩。 [变形后](https://www.youtube.com/watch?v=jCu7nVcHE68&t=1565s) |
| 第二局 | 34:46 抽到 `WON_077`。36:12 仍在喷涌水源右侧。己方进入 7 水晶回合时，该位置再次改变牌面。 [抽到卧底](https://www.youtube.com/watch?v=jCu7nVcHE68&t=2086s) · [变形前](https://www.youtube.com/watch?v=jCu7nVcHE68&t=2172s) | 36:15 悬停公开 4 费墓地叛徒 `TTN_455`，为死亡骑士随从。 [变形后](https://www.youtube.com/watch?v=jCu7nVcHE68&t=2175s) |

用 `258741` 中英文卡库复跑同一轮的三选一和两个手牌片段。生产解析仅保留一次卧底选中，两个变形场景均在同一个手牌实体上更新为录像里的具名产物，相邻手牌保持原身份。复跑中的实体号、附魔事件和回合标签来自按画面重建的输入。两局证明了原牌的具名变形与跨职业产物，能否变成自身仍待取证。 [选秀回放](../target/codex-firestone-continuation/actual-evidence/dec2-mode-markers/hyjal-draft-production.log) · [变形回放](../target/codex-firestone-continuation/actual-evidence/dec2-mode-markers/hyjal-turn-production.log)

## 对手手中的百变泽鲁斯和三张卧底

对手的百变泽鲁斯可以有两个不同的来源信息。一局客户端构建 13921 的记录里，玛克扎尔王子创建了实体 70。实体 70 入手时只露牌背。到第 2192 行，客户端公开变形附魔 `OG_123e`，其附着目标是 70。此时悬停可以列出随机随从。直到第 2866 行，该实体才公开为宴会牧师。另一局从我方视角记录了黄金猿生成百变泽鲁斯，随后同一实体依次变成夜色镇执法官、龙人打击者和凯恩·血蹄。[对手的变形附魔](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/zerus2.hsreplay#L2192) · [宴会牧师亮牌](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/zerus2.hsreplay#L2866) · [我方连续变形](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/zerus.hsreplay#L3935)

下表使用构建 256589 的卡库和明确指定的狂野赛制。两份原局记录没有赛制字段。第一行使用对手原局的公开事件，其余五行在同一输入上替换附魔以核对解析、实体绑定和规则输出。数量会随卡库或赛制变化。

| 手里的牌 | 悬停时可以看到 | 此次狂野输入的候选数 |
| --- | --- | ---: |
| 百变泽鲁斯 | 各职业可随机变成的随从 | 3,858 |
| 变形卷轴 | 法师法术 | 208 |
| 熔岩之刃 | 各职业的武器 | 200 |
| 敦霍尔德卧底 | 恰好 3 费的随从，变形后获得剧毒 | 817 |
| 黑色沼泽卧底 | 恰好 2 费的随从，变形后获得法术伤害 +1 | 622 |
| 海加尔山卧底 | 恰好 4 费的随从，变形后获得潜行 | 691 |

卧底的变形附魔和关键词附魔有不同的卡号。只看到关键词或同一实体有冲突的变形附魔时，悬浮窗不推测当前变形池。三张卧底在 Firestone 的卡号规则分别可定位到主包第 518909、515882、524349 行。它们仍缺各自原局从附魔到亮牌的证据，345 张台账的直接取证数仍为 143。

将原局对手手牌实体 70 的解析结果送入构建后的悬浮窗，浏览器首次显示 9 张，按住展开键时显示 64 张，连续滚动实际到达第 3,858 张。仅推进对局状态时没有再次请求固定狂野池，更换卡库版本触发一次请求，撤除变形附魔后悬浮窗收起。竞技场仍随轮换数据刷新。

检查全量回放差异时还发现，酒馆战棋选英雄阶段把英雄候选送进了构筑记牌器的我方手牌。已在构筑手牌输出处排除不使用构筑牌库的模式。三份受影响的输入分别包含一名英雄、一张火球术和四名候选英雄。修复后这三组均未进入构筑手牌。四名候选英雄来自真实选将回放，其中的构筑留牌提示也已关闭。与上一构建比较，236 份差异输出中仅这三份变化。仓库金标仍有 72 / 333 组事件和 158 组视图不一致。

## 玉莲帮密探和黑暗曙光的实际选牌

从三个公开仓库取回 45 份 XML 或日志，按 Git blob 校验后逐份查找剩余 204 个卡号。两种来源能把当次效果、选项和最终卡名连起来。另一份记录里出现了煤烟喷吐装置，但其效果块没有公开生成的火焰法术，仍保留待取证。逐卡覆盖现为 143 / 345，另有 202 个来源缺直接产物证据。两局都没有可靠的赛制字段。

| 来源 | 当局发生了什么 | 和当前实现的关系 |
| --- | --- | --- |
| 玉莲帮密探 `CFM_852` | 客户端 15590。实体 21 创建了星界沟通 73、青玉之灵 74 和先祖之魂 75。玩家选中 74，第 2277 行入手，第 2570 行上场。 | 两端在 11 个职业的狂野固定输入里都列出这三个原始卡号。青玉之灵属于玉莲帮的三个职业。此次记录仅归入原版密探。[三张选项及提交](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/spelldamage.hsreplay#L2175-L2220) |
| 黑暗曙光 `OG_311` | 实体 94 给出三个背面选项，选中的 132 进入手牌。附魔 135 的创建者是 94，附着对象是 132。132 打出时公开为藏宝海湾保镖，基础 5/4，加成后 6/5。另两个选项的卡名未公开。 | 暴雪在 27.2 改为发现圣骑士随从并给予 +2/+2。两端当前狂野池都排除藏宝海湾保镖。旧局只证明旧规则；现版跨职业施放结果仍待取证。[选牌与附魔](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/mulligan.hsreplay#L2257-L2294) · [打出时的攻血](https://github.com/beheh/hsreplay-examples/blob/5810366e1d5ec56a50575a075267964f5ddfb493/hsreplay/mulligan.hsreplay#L3103-L3135) · [暴雪补丁](https://hearthstone.blizzard.com/en-us/news/23987537/27-2-patch-notes) · [对应的游戏构建](https://github.com/HearthSim/hsdata/commit/0403e1f741685c19216e432ca8f097e07c7ff32e) |

## 发掘计数器卡图和 Windows 启动回归

**悬停发掘牌。** Firestone 主包 2392–2398、2759–2775 行按持有者职业列出各层宝藏。原来的 HearthMate 有按印刷卡号分配的静态衍生牌。例如，向下深挖的静态表固定包含萨满的艾泽里特鱼人，狗头人矿工的静态表只有前三层。现在 15 种发掘牌和 4 种发掘技能共用协同规则里的来源名单，在已确认的场上实体或手牌上按持有者显示宝藏。原卡信息里的宝藏只在有局内分组时被替换，其他衍生牌仍可查看。仅检查过去发掘次数的随从不进入这张名单。

标准天梯 `b9c31693` 第 35449 行，我方手里的向下深挖（实体 280）在出牌前列出普通、稀有、史诗各 6 张和职业传说艾泽里特鱼人。用这帧数据驱动打包的悬浮界面，逐一核对了 19 张卡的名称、四个分组和移出收起。原局下一次实际获得的石头在普通组。改成另一方的同一实体或其他对局时间，查询都得不到这组结果。此局记录的是游戏数据，鼠标悬停是在浏览器里重现的。

**黑暗曙光的版本处理。** 原版有构建号时按 183876 分界显示 +1/+1 或 +2/+2；原版缺版本号时隐藏推定加成。尚无匹配的旧卡库，旧版或版本不明的对局不使用现版圣骑士列表推算全部候选。已公开选项和后来揭示的卡仍走实体记录。复刻版最早发行时就使用新卡文。五个受控局面覆盖改版前、改版首版、当前卡库，以及原版和复刻版分别缺构建号的情况。

**对手已打出的发掘牌。** 地下竞技场 `36e6863a` 的战士打出加固护板（实体 41）。第 10501 行公开牌名，第 10552 行解析器确认这次出牌。回放到第 10700 行后，在锁定的对手记牌面板点击该行，来源卡旁列出四组共 19 张宝藏，第四层是艾泽里特牛。额外插入更换法师英雄事件后，旧出牌仍显示牛。随后受控地再打出一张加固护板，最新一次出牌才改为艾泽里特鹰。

**本轮交付与回归。最终可执行文件使用隔离目录回放竞技场日志。19 项卡牌详情接口检查通过，1 项手动导出检查按原配置忽略。新增检查首次因测试卡缺少费用字段失败，补齐夹具后单独复核通过。全量回放对仓库金标仍有 72 个事件样本与 158 个界面样本不一致。本轮输出与上一交付的全部 236 份留存输出逐字节一致。

11 月 19 日审查覆盖 293 个已跟踪变更和 25 个新增文件。17 个变更 JSON 均可解析。中英文词条的键和具名占位符逐一比对，未发现差异。这项盘点记录审查范围，功能结论以对应入口和对局样本为准。

开启「显示机制计数器」后，悬停任一方的发掘徽章可看下一次的宝藏卡图。前三层各六张。达到职业传说层时显示职业宝藏，只有一种可能的奖励时，同时查询该奖励在持有者一方的效果目标。鼠标停留时，前三层仅在层级或卡库变化时重新加载。传说奖励的目标随场面更新。重连缺失层级、徽章已经消失或返回了上一局的查询时，会收起旧候选。Firestone 对应计数器见主包 42837–42861 行，三层固定名单见 534450–534452 行，职业表见 425489 行起。

| 原始对局 | 观察与核验 |
| --- | --- |
| 地下竞技场 `36e6863a` | 第 457 行为 `GT_UNDERGROUND_ARENA`，下一行为 `FT_WILD`。对手战士三次发掘后显示 1/4、2/4、3/4。浏览器悬停依次出现六张稀有、六张史诗、艾泽里特牛。牛的独立卡图区列出 19 张可发现并召唤的八费随从。移到我方牧师后为 0/3 和六张普通宝藏。移出后关闭。最终桌面包读取截至 16284 行的原始片段，也得到双方层级 0/3 和 3/4。 |
| 标准天梯 `b9c31693` | 第 35450 行我方打出向下深挖（实体 280），发掘前的六张候选含石头。第 35494 行升到第一层，第 35495 行创建石头（实体 314），第 35507 行把创建者指向 280。重放到入手后，徽章的下一层变为六张稀有宝藏。 |

已对 150 份本机压缩归档逐份查找层级变更，只有以上两份命中。两份都是历史回放。七个职业的传说奖励用同一局面替换职业后逐个核对。确切的战士传说候选来自地下竞技场的自然局面；当局未记录第四次发掘或实际打出这张牛。当前客户端同屏实战、其他职业的自然传说结算和狂野天梯发掘仍缺样本。

**对手手里的宝藏。** Firestone 在主包第 480745 行给隐藏的发掘产物列出取得时的那一层。HearthMate 现在把发掘特效内的玩家层级、来源和新手牌实体绑定，并将当时的候选保存在该实体上。地下竞技场的实体 139、149、181 分别获得第一、第二、第三层的六张候选；后来公开的愚人艾泽里特、大块艾泽里特和塌陷各自命中。实际界面的悬停卡格分别核对了六个卡名。离线浏览器用费用和卡名显示缺图卡格，此项验证覆盖交互、顺序和内容。去掉层级、替换动画或改成另一个创建者，原来的宝藏候选均撤销。最终桌面包读到 16296 行时，实体 181 仍然隐藏，六张候选中有塌陷。

**桌面启动。** 新包先在 Windows 默认主线程栈上以 `0xC00000FD` 退出。启动日志最后进入「对局引擎」。追踪器的回溯检查点内含一整份构筑会话，即使没有检查点也占着内联空间。将检查点单独放到堆上后，使用同样的默认栈和隔离用户目录启动，主窗口、悬浮窗均就绪，最终包离线重放也正常退出。25 个交付文件均核对了源文件哈希。

**回归范围。** 核心、卡库、契约和设置四个库合计 1,993 项通过，另有 1 项忽略。其中 3 项涉及 Windows 临时目录联接，沙箱内返回拒绝访问，单独在允许创建联接的环境中通过。另有 19 项条件查询和 15 项序列化契约通过。调整检查点存储后，12 项回溯、牌库与来源历史回归全部通过。既有金标仍有 72 个事件和 158 个界面样本不一致。与上个构建留存的 236 份输出逐文件比较，235 份完全一致，地下竞技场的事件仅增加双方各一条原始日志中存在的最大层级标签。未更新参考金标。

## 发掘战吼和古生物秘术

卡库 256589 中有六张牌要求本局已发掘两次。神圣遗物学会研究员（WW_432）施放两个随机法师奥秘，荒芜之地乱斗打手（WW_349）赢得自己发起的乱斗，泥犁耕牛（WW_356）使本回合下张牌减七费，古董投手（WW_413）消灭一个敌方随从，列车司机杰里（WW_437）召唤六辆突袭矿车，无畏爵士芬利（DEEP_007）把敌方随从变成 1/1 鱼人。六张都接入手牌条件、牌库条件标记和对手出牌记录。悬停时按持有者的记录计算，点击对手出牌行则使用上次出牌时的记录。

**发掘进度。** 第一次发掘得到普通宝藏，第二次得到稀有宝藏，挖完一轮后宝藏品质会从头开始。游戏日志中的层级从零开始。已经看到该玩家达到层级 2 或 3，便能确认两次发掘条件满足。同局层级回到 0 或重连不会抹去这条事实。新对局重新计数。中途接入、仅有低层级读数时保留未知。相同层级重复上报不会累加。Firestone 的徽章读取与事件处理在主包第 42787、64334、82295 行。[暴雪的宝藏层级说明](https://hearthstone.blizzard.com/en-us/news/24008695/showdown-in-the-badlands-is-now-live)

**协同伙伴。** 逐卡核查当前卡库，共有 15 张随从、法术或武器和 4 种英雄技能能实际发掘。芬利和杰里在卡库里带有发掘机制，但只检查既有次数。它们可作为条件牌，无法帮助另一张牌完成一次发掘。无尽挖掘（THD_003p）则确实能在五个友方亡灵死亡后发掘。Firestone 第 440747 行按机制标签加三种阿尔福斯技能筛选。本次按实际卡文修正了这三项。详情也列出本局已经记录的发掘出牌，包括已离手的法术；同名牌合并显示。被反制的法术可以出现在出牌历史里，发掘进度单独以玩家层级判定。

**地下竞技场原局。** 本机归档 `36e6863a` 第 10541、12481、16284 行依次记录了对手层级 1、2、3。第 27460 行，对手打出实体 55，第 27471 行公开为荒芜之地乱斗打手，第 27488 行可见强化标签为 1。第 27530 至 27542 行，另四个随从被标记摧毁。第 27889 行，打手仍在场上。用生产解析器重放到这一行，在浏览器点击对手的出牌记录，悬浮窗显示“上次打出时，已发掘至少两次”。

同一局还可核实三张起初隐藏的实际宝藏。第一次加固护板（41）产生实体 139，第 12168 行公开为愚人艾泽里特；第二次加固护板（54）产生实体 149，第 12592 行公开为大块艾泽里特；起爆炸药（59）产生实体 181，第 29968 行公开为塌陷。三者分别命中 Firestone 第一、第二、第三层各六张的候选。三个创建者均由日志标记。这些发掘法术在 345 个共用来源名单之外。

**古生物秘术（TLC_434）。** 已知持有者有 5 份或更多残骸时显示可以保留全部三张亡灵牌。已知只有 4 份时显示还差 1 份。切换持有者、花费后余额归零、无余额记录都在条件查询中分列验证。本机归档 `adc6b633` 第 7503 行的来源是实体 22 死灵殡葬师，第 7540 行的古生物秘术是它的发现选项。该局没有提供古生物秘术本身的三张产物。345 个共用来源的直接产物仍为 141 个。

**交付。55 项协同、18 项条件、33 项规则表检查通过。对照仓库金标，事件 261/333 相符，最终界面数据 178/336 相符。将本次产生的 72 个事件、158 个界面及 6 个战绩差异输出，逐文件与之前留存的输出比对，236 个文件均逐字节相同。本次没有更新金标。当前客户端与 Firestone 的同屏实战仍待验收。

## 直接悬停入口的 34 个卡号

Firestone 的 `cardIdSelector` 点名了 345 个共用生成来源中的 45 个。本次补齐上轮剩下的 34 个卡号，其中 29 个有独立规则，5 个核心版复用原版。按运行时实际加载的 `RuleSet::highlight_of`，45 个均可查到。下节的 34 项表列出了本次改动前的缺口。

| 涉及的来源 | 现在悬停时看到什么 |
|---|---|
| A3 型机械金刚、煤烟喷吐装置等 13 个种族相关卡号 | 机械或鱼人已经在场时可以满足战吼。要先从手里打出的随从用次级描边。能准备的亡灵、能够触发在场能力的亡灵、已在指定时段阵亡的亡灵分开判断。空中悍匪的海盗伙伴仅作同族提示。 |
| 子弹上膛、新月仪式、塞泰克织巢者等 12 个施法相关卡号 | 可直接施放的法术和可能生成法术的牌使用不同强度。看上回合的战吼只将现在手里的法术作为后续准备。塞泰克要求法术指定随从；纳斯皮拉的触发要求邪能学派。 |
| 光铸远征军、龙眠净化者及三个检查牌库随从的来源 | 按各自卡文标出牌库里的中立牌或随从。仅知道某个实体时只标出该副本；有确切实体的阻碍牌只列一次。随从的战吼已经结算后，不再给该实体显示出牌前的牌库条件。 |
| 莫尔奇、古生魔法、圣物研究员、受难流放者 | 分别关联回溯牌、13 个有明确额外残骸来源的卡号、发掘牌与已识别的发掘技能、带流放关键字的牌。沉默和休眠会关闭场上随从的持续协同。 |

塞泰克织巢者的牌面要求施放一个指定随从的法术。对局记录中，有 79 个法术卡号实际指定过随从，其中 23 个缺少 Firestone 的相关标签。火球术和寒冰箭属于这 23 个。希尔瓦娜斯的凯旋在本局已经打过一张时改为群攻，因此后续副本取消高亮；重连缺少前段出牌记录时不推断其形态。

三份标准天梯归档留下六组不同的悬停状态。第二局第 9540 行，实体 28 和 29 都是被破解的安保机器人。28 已上场，满足 A3 型机械金刚的战吼，显示主描边；29 还在手里，显示次级描边。第三局第 10921 行，悬停新月仪式，手牌里的烈焰震击（138）显示主描边，已知牌库里的穆格·兹伊（28）在后端标为可能提供法术。浏览器实查了上述两个局面的手牌和场上描边。这两张来源此前都已有自然结算记录，所以实际产物覆盖仍为 141 / 345。现有 150 份本机归档里没有找到升级版新月仪式的公开出牌。

可执行文件 SHA-256 为 `7C32068E3E27A789ACE80408E8A722ADF938D4C48E24280CD2241954244495D1`。协同 55 项、条件提示 14 项和规则表 33 项通过。工作树 314 个变化路径中，17 份 JSON 通过解析和重复键检查，简中与英文的 2517 个键和具名占位符一致。上轮全项目金标差异仍列在后文。当前版本同屏实战、其余 204 个自然产物和 56 个候选差集仍待核对。

## 研习和手里有龙的协同高亮

**腐食研习与闪光蝴蝶。** Tespa 归档中的标准好友对战为版本 56359，玩家 1 使用猎人。第一次腐食研习（实体 13）给出显眼的诱饵 92、鱼人飞骑 93、湮灭战车 94。94 在第 7903 行入手，之后费用为 5。随后抽到的闪光蝴蝶 10 显示 0 费。玩家先打出闪光蝴蝶，研习附魔 95 触发，湮灭战车回到 6 费。闪光蝴蝶死亡时在其亡语块中直接创建猛兽出笼 111，初始区域为手牌，创建者为 10。第二次腐食研习（实体 24）的选项是变装游荡者 139、塔隆·血魔 140、锈誓新兵 141；第 18671 行 141 入手。两种来源均首次取得公开的实际产物，累计 141 / 345。固定卡库 256589 的两端猎人狂野候选均包含以上七个原卡号，两端的现版标准池都没有这七张。旧局的标准赛制与现版轮换分开记录。[第一次三选一](https://github.com/Tespa/hearthstone-parser/blob/57b848c47d36eb1867a6d279ed2184f1bfe8d996/test/artifacts/matchlog-secrets.log#L7723) · [先打出闪光蝴蝶](https://github.com/Tespa/hearthstone-parser/blob/57b848c47d36eb1867a6d279ed2184f1bfe8d996/test/artifacts/matchlog-secrets.log#L11785) · [亡语生成法术](https://github.com/Tespa/hearthstone-parser/blob/57b848c47d36eb1867a6d279ed2184f1bfe8d996/test/artifacts/matchlog-secrets.log#L12785) · [第二次三选一](https://github.com/Tespa/hearthstone-parser/blob/57b848c47d36eb1867a6d279ed2184f1bfe8d996/test/artifacts/matchlog-secrets.log#L18579)

**研习的发现候选与减费对象。** Firestone 19.3.2 的腐食研习候选函数在 main.js 第 516829 行，另一个悬停选择器第 92208 行只检索牌库里的亡语随从。体能研习与伊利达雷研习另查手牌（第 91746、93291 行）。HearthMate 原有发现规则，此前缺少这七种研习的双向手牌联动。两种核心版沿用原版规则，共九个来源卡号。恶魔研习找恶魔，龙族研习找龙，体能研习找突袭随从，始生研习找法术伤害随从，腐食研习找亡语随从，自然研习找法术，伊利达雷研习找流放牌。手牌伙伴能与来源相互高亮；牌库里符合条件的牌用次级描边。生命缚誓者的礼物（TTN_955，手牌法术减费选项）、解读手相（DMF_187，手牌法术减费）和幸运彗星（GDB_873，下一张连击随从的连击触发两次）亦按各自牌面连接手牌。实际受影响的牌以结算为准。

**破晓之龙不再把自己算作另一张龙。** 在 10 月 7 日 17:41:39 的狂野天梯局、第 11106 行，我方手里九张牌只有实体 70 破晓之龙带龙种族，还有实体 178 龙族研习。修复前查询实体 70 会把破晓之龙按牌名列为自己的协同。修复后在实际前端悬停 70，只标出研习 178；反向悬停 178，只标出龙 70，生成池显示 125 张。本局手牌状态来自生产解析器。按 256589 英文卡文核查了 57 个可收藏卡号的“holding a Dragon”条件，另有先觉蜿变幼龙（END_033）明写“holding another Dragon”。58 个卡号均按不同实体检查。手牌内两张同名龙仍可互相配合。含未知牌、失效请求和已知牌库实体的用例保留，敌方无具体手牌实体的查询不推算其暗牌。

好友对战重放仅把归档的 `[Power]` 前缀换成解析器读取的时间戳前缀，卡号、实体、创建者和事件顺序均取自原文件。天梯记录使用原始 Power.log。两局不能代替现版与 Firestone 的同屏实战。

**直接悬停选择器的缺项清单。** 将 Firestone 主包第 91722–95440 行 `cardIdSelector` 的 1841 个 case 标签解析成卡号，与 345 个共用生成来源按原卡号相交，并在 HearthMate 按本版、基础版、核心版和怀旧版逐项查高亮规则。该入口直接点名 45 个共用来源；此前仅加兹鲁维有对应静态规则，此轮另覆盖 10 个卡号。其余 34 个缺少这张表上的登记。有些已有独立的手牌条件、场上实体或牌库阻碍提示，实际漏显情况需逐个入口对照。这组 34 个仅指此次直接选择器的交集，与早期 D63 的缺卡清单分别统计。Firestone 的卡牌服务钩子和通用高亮在其他条目追踪。

| 类别 | 尚需逐卡比对的卡号 | 已知实现与待核行为 |
|---|---|---|
| 手里、场上或此前死亡的种族牌 | `LOE_039`、`CORE_LOE_039`、`GVG_123`、`WON_033`、`UNG_937`、`RLK_834`、`RLK_116`、`CORE_RLK_116`、`YOG_520`、`WW_404`、`DAL_049`、`DRG_024`、`CORE_DRG_024` | 机械金刚等已有单独的场面条件。要分别核对当前触发者、可准备的手牌和牌库伙伴；已经死亡的亡灵要按死亡时间判定。 |
| 施法及法术类别 | `AT_061`、`CORE_AT_061`、`WON_023`、`BT_115`、`CORE_BT_115`、`CATA_527t2`、`ETC_540`、`EDR_461`、`BT_254`、`TSC_643`、`VAC_522`、`NX2_003` | 区分本回合、上回合、持有期间、指定随从和邪能法术。可供施放的牌和已达成的条件要分别显示。 |
| 牌库中立牌和随从 | `DRG_231`、`DRG_062`、`TIME_448`、`TOY_374`、`TIME_446` | 已有的套牌条件会标出部分阻碍牌。需检查完整牌库、部分已知牌库、对手历史出牌和变形后牌库。 |
| 回溯、残骸、发掘和流放 | `END_036`、`TLC_434`、`WW_432`、`RLK_210` | 分别核对关键字、可提供残骸的牌、发掘次数和流放牌的实际出牌位置。 |

定向协同用例 53 项通过，规则表用例 33 项通过。此次未重新运行全项目金标，上一轮全局差异见下节。

12 月 3 日以 `258741` 的中英文卡库及生产 `highlight_of` 入口复核上述 34 个卡号。双语 DBF 全部对应。29 个卡号有精确规则，`CORE_LOE_039`、`CORE_RLK_116`、`CORE_DRG_024`、`CORE_AT_061`、`CORE_BT_115` 沿用原版规则，34 个均能读取到协同规则。各牌的实际区位和触发条件仍以逐项回放为准。 [逐卡规则回执](../target/codex-firestone-continuation/actual-evidence/dec3-current-mechanics/highlight-registrations.json)

### 持有期法术的原始触发与父动作

210640 普通竞技场中，潮池学徒 `VAC_304` 实体 48 在两张随从和三个法术的出牌块内都发出 `TRIGGER`。只有麦芽岩浆 `VAC_323t`、最后一杯 `VAC_323t2` 和始生研习 `SCH_270` 让数值升至 1、2、3。随后按三张牌实际出选，始生研习实体 197 实选并以 48 为创建者进入手牌。258741 中英文生产回放均按此过程记录，候选卡号与实选界面一致。229984 标准天梯的另一张学徒实体 44 的数值升到 5，当前回放保留前三个施法候选，该段没有同一实体的实际出选。 [原件摘要](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/raw-triggers.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/original-replay.json)

190416 标准天梯的指挥官西瓦拉 `TSC_087` 实体 217 也有具名触发与累计，双语生产均将 `TSC_209` 读回该实体。192896 标准天梯的异端纳迦海德拉 `TSC_658` 实体 498 有 12 次手牌触发。修前原格式回放漏掉全部 12 次，只把 `CARDTYPE` 的数字值换成等义文本则得到 13 次。多出的一笔是 `ETC_338` 实体 26，它在自己的施法块内创建了海德拉。同一块没有海德拉的手牌触发。 [西瓦拉原局](https://hsreplay.net/replay/iWSYhqtfpR4QphYRuWvtFs) · [海德拉修前和对照](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/perjury-held-replay-delta.json)

同一海德拉随后在第 32009–32380 行结算战吼，以 498 为创建者的随从共 12 个，实际由暂存区进入战场的是实体 708–713，共 6 个。12 个产物的日志费用分布与这 12 次施法对应牌在 258741 的印刷费用分布一致。日志缺少每个施法与单个产物的绑定。 [战吼逐实体回执](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/hydra-battlecry-original.json)

解析器现识别数字 `202` 标签和 `CARDTYPE=5` 的法术类型。在推迟发布的出牌块中，结算按手牌实体确认持有区间。该次施法新入手、回手、换控或变形得到的实体，从下一次成功施法开始累计。同名副本分别记录，被反制的法术不计入。未改写的 `192896` 原件使用 `258741` 双语生产卡库复跑，两种语言均记到海德拉的 12 次有效施法，逐卡号和重复次数与日志触发吻合。潮池学徒两局和西瓦拉一局的回放检查点保持一致。四张牌分别跑完标准、狂野、普通及地下竞技场的 32 组双语受控回放，覆盖三张上限与无上限。`hm-core` 首次运行 1,540 项通过，1 项沿用原忽略，严格 Clippy 通过。地幔塑型者的具名原件和四张牌的 37.2 同次触发仍待补。 [原件与受控验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/production-validation.json) · [32 组生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-held-trigger-evidence/production-matrix.json)

### 法术卷积者按手牌实体显示就绪

258741 双语卡表中的法术卷积者 `TSC_643` 是 2 费 2/3，卡文要求在持有此牌时施放过法术。256589 的英文卡面各项相同。历史标准天梯原始日志 `135540` 中，实体 43 打出时公开 `POWERED_UP=1`，战吼前清零。三张选择先以暗牌出现，实选实体 118 的 `DISPLAYED_CREATOR` 指向 43，之后公开为法力虹吸 `AV_212`。258741 中英文卡库重跑该原局，读回暗牌的来源和后来公开的结果。 [现行官方卡面](https://hearthstone.blizzard.com/en-us/cards/72924-spellcoiler) · [旧局就绪标签](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/b79c3eb228a2b2d01a143e889d78385f4efe6de8/HearthstoneReplayTests/TestData/bugs.txt#L6325) · [牌面和原局回执](../target/codex-firestone-continuation/actual-evidence/dec3-spellcoiler/card-face-and-source.json)

现版后端按我方当前手牌实体读 `POWERED_UP` 或数字标签 `386`。手牌和悬停详情显示同一就绪结果。标签缺失、清零或离手后重新入手时等待该实体的新状态。258741 标准、狂野、普通竞技场、地下竞技场各跑中英文两套，每套有 8 个手牌与详情状态。法师的参考候选分别为 56、219、50、50 张，各状态的精确卡号一致。现版实盘的持有期标签仍待公开原局。 [双语生产回包](../target/codex-firestone-continuation/actual-evidence/dec3-spellcoiler/production.json) · [修前失败回执](../target/codex-firestone-continuation/actual-evidence/dec3-spellcoiler/spellcoiler-before.log) · [25 项条件回归](../target/codex-firestone-continuation/actual-evidence/dec3-spellcoiler/condition-hints-after.log)

12 月 3 日复取的 Firestone 构筑汇总里，法术卷积者有 998 局，法力虹吸出选 17 次、实选 8 次。汇总仍标 `256589`，竞技场汇总没有该来源条目。奥术锁匠的构筑汇总增至 642 局，威拉罗克产生锁匠仍为出选 12 次、实选 7 次。统计未提供执牌职业、逐局赛制或同次选项，锁匠的六组轮换回退继续等待具名原局。 [统计版本与样本数](../target/codex-firestone-continuation/actual-evidence/dec3-spellcoiler/firestone-stats-after.json)

### 上回合结束后的友方亡灵死亡条件

Firestone 19.5.8 用上一回合之后的友方亡灵死亡记录显示就绪。256589 和 258741 的中英文卡表均有九个符合该条件的印次，卡文及费用一致。包括死灵殡葬师的两个印次、白骨投手、淬毒渗透者、无息的勇士、暗言术：丧、挖坟掘墓、蛛魔元老和蛛魔飞虫。

生产端现在用我方阵亡历史确认这一条件。对手回合发生的友方亡灵死亡在接下来自己的回合有效，下一次己方回合结束后失效。敌方亡灵、友方非亡灵或记录未知时不亮就绪标记。验证了死灵殡葬师两个印次的手牌及详情提供相同口径。 [官方卡面](https://hearthstone.blizzard.com/en-gb/cards/111328-necrotic-mortician/) · [双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-undead-window/carddefs-258741-and-256589.json) · [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-undead-window/before.log)

258741 的双语四模式通过 288 个条件标记和 64 个详情检查。现版小精灵带亡灵标签，非亡灵对照使用野兽淡水鳄。24 项条件回归、1,679 项核心与金标测试及严格 Clippy 均通过，沿用 5 项忽略。 [双语生产回包](../target/codex-firestone-continuation/actual-evidence/dec3-undead-window/production-query.json) · [条件回归](../target/codex-firestone-continuation/actual-evidence/dec3-undead-window/targeted.log) · [核心与金标](../target/codex-firestone-continuation/actual-evidence/dec3-undead-window/core-golden.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-undead-window/clippy.log)

## 历史原始日志中的七个生成来源

对 HearthSim 已归档的原始 Power.log 按游戏事件通道重读。下列七个原版卡号此前均待取证，现为 139 / 345。每次核对来源实体、效果块、产物实体和实际去向。两端候选均取固定卡库 256589 的狂野基线，旧日志只能证实列出的实际结果。两端候选的原始卡号数会受核心版别名影响。

| 来源 | 原局实际结算 | 对照结果 |
|---|---|---|
| 子弹上膛 | 猎人打出实体 21，创建附魔 88。随后施放爆炸陷阱、奥术射击、冰冻陷阱，分别由附魔生成酸喉 89、食腐土狼 90、百兽之王 92 入手。 | 三张卡号均命中两端猎人池。旧日志未标出赛制。[第一次触发](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/10357.log#L11102) |
| 末日灾祸 | 术士的法术使森金持盾卫士 41 被标记摧毁，随即由法术实体 12 创建魔犬 72 进场。 | 两端均列魔犬。Firestone 额外列渊狱魔犬希拉格，此局无该结果。[伤害和召唤](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/chogall.log#L17128) |
| 加兹鲁维 | 乱斗中潜行者施放夜幕奇袭，场上加兹鲁维 100 触发，强袭坦克 131 进入手牌，创建者为 100。 | 两端均列强袭坦克；此样本来自费用会变化的乱斗。[触发及入手](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/brawls/randomonium-3.log#L78912) |
| 布林顿3000型 | 一次战吼为使用者装备诅咒之刃 143，为另一方装备炽炎战斧 144，两个武器的创建者均为布林顿 142。另一局托奇冒险中产生的是真银圣剑 124 和银剑 125。 | 乱斗中的两把武器均在两端候选。另按效果实体反查块头没有卡名的情况，九次战吼中有三次从对手视角记录。[乱斗](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/brawls/too-many-portals.log#L24782) · [冒险](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/toki.power.log#L9916) |
| 虚灵巫师 | 法师实体 37 发现老旧的火把、火球术和扰咒术，老旧的火把 138 入手并打出。 | 三个牌名均在两端法师池。火球术在 HearthMate 中由核心版代表。Firestone 的固定狂野候选为 1927 个原始卡号，HearthMate 为 219 个。此次三个选项全是法师法术，跨职业差异保留。[三个选项](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/brawls/deal-your-fate.log#L10450) |
| 惊恐的仆从（原版） | 第一次给出无面蹒跚者、陵墓守望者、邪魂审判官，选中陵墓守望者 133。第二次给出活动假人、场馆保镖、兽人铸甲师，选中活动假人 269。 | 本局是人机冒险，格式标为狂野。发动者布莱恩·铜须的英雄卡同时列猎人和战士。按两端 11 个单职业分别查，四张中立候选都能找到，陵墓守望者和兽人铸甲师只在战士池里。不能用猎人单职业复原这两次冒险发现。[第一次](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/34104_subspell.power.log#L1781) · [第二次](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/34104_subspell.power.log#L13225) |
| A3型机械金刚（原版） | 乱斗中对手场上有发条侏儒 30，机械金刚 148 触发，产生 200、201、202 三个选项。201 入手后打出并公开为攻城车，其余两个未核实牌名。 | 攻城车原始卡号在两端 11 个职业的固定狂野池均能找到。相同卡文也出现在核心版。另为两个版本的煤烟喷吐装置接入同一场面条件，它们获取的是火焰法术。[三个选项](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/brawls/deal-your-fate.log#L175509) · [选中并公开](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/data/brawls/deal-your-fate.log#L175628) |

对手已使用列表的武器详情曾漏掉装备到我方英雄的武器。现按出牌次数和装备方分组。把上表两组公开武器用于同一对手连续打出布林顿的受控场景，点击构建后的悬浮窗，第一组分别显示诅咒之刃和炽炎战斧，第二次刷新后分别显示真银圣剑和银剑，同时保留第一组。测试另覆盖先置于临时区域再装备，以及其他创建者的武器不能归给布林顿。另重放三个对手视角的历史结算，将旧日志的 ACTION 块头、块尾转成现用的 BLOCK 拼写。对手和我方武器依次为淬毒利刃和食人魔战槌、鹰角弓和真银圣剑、真银圣剑和淬毒利刃。三次都从原日志推断本地玩家为 2、出牌方为 1。

**标准天梯手牌悬停。** 本机 11 月 4 日 20:48:18 会话的第 94743 行，我方玩家 2 手牌中的核心版 A3 型机械金刚是实体 89。在新版悬浮窗悬停这张手牌，界面标出一个目标，即我方场上的不稳定的原型机 101；同时显示 23 张发现候选。打出来源后，生产解析器的后续帧不再返回这条手牌条件。浏览器读取的是该局的生产解析结果。

**冒险双职业仍有遗漏。** 将上表布莱恩的原始日志送入生产解析器，悬停两个惊恐的仆从时都展示了 173 张候选，均漏陵墓守望者和兽人铸甲师。当前查询只传入一种职业。原局的职业、实体和取证缺口见[双职业冒险发现池](../bug.md#双职业冒险英雄的发现池漏了实战出现的战士牌)。

**构建及回归。** 当前工作树涉及 314 个改动路径，其中 17 份改动 JSON 通过解析和重复键检查，两种语言的 2517 个键及具名占位符一致。同一前端构建用三次原对局的解析结果和一次重复出牌场景验证了武器分组。与仓库既有金标核对，事件 261 / 333 相符、界面数据 178 / 336 相符。与上一版留存的 72 份事件、158 份界面及 6 份战绩输出逐字节比较，236 份均一致。单列的地下竞技场原局首次差异在从零计数的事件 225。查原日志第 863、872、1045、1048 行可见双方进入留牌和我方提交选择。两次原有的选择结束事件均保留，其间新增了玩家的留牌状态。这解释了首个差异；整局还有其他事件变化。本轮未改写金标。现版同屏实战待验收。

另外定位到女巫的坩埚在友方青蛙死亡后创建了手牌实体 100。这个实体入手时牌名隐藏，现有记录尚未核实最终牌名。煤烟喷吐装置的历史出牌也未找到现版战吼生成火焰法术的正例。当时两张均待取证。后续已在另一场竞技场追到坩埚的产物「异变」。[后续原局与出牌行](#阵亡和施法触发的四张协同牌)

## 树木学家、蛮鱼斥候与场上协同

树木学家需要我方控制树人。蛮鱼斥候需要我方控制另一个鱼人。Firestone 19.3.2 的两个卡牌函数分别按职业筛法术和鱼人（main.js 第 518263、525619 行），函数本身没有用当前场面筛掉候选。HearthMate 保留候选卡图，另从场上的实体判断战吼是否就绪。悬停手牌时，满足条件的随从会出现在详情顶部，展开的入场序会描边对应实体。同名休眠随从、濒死随从和对手随从不算。若有身份或归属未明的随从，又没有确认的友方目标，提示保留未知。打出后的场上实体不会触发这条手牌提示。

历史竞技场原局中，德鲁伊打出树木学家时场上只有它自己，第 885 行的战吼没有产生选项。历史冒险中，对手的两张蛮鱼斥候在第 5340、7849 行公开时均带有激活标记，随后在第 5435、7920 行分别发现鱼人。此次从本机标准天梯真实开局的第 1307 行接入受控手牌与场面事件，验证手牌悬浮时的显示。在该局职业和固定卡库下，蛮鱼斥候展示 18 张候选，树木学家展示 41 张。两张同名梦魇融合怪中，只有清醒的那张获得描边；树木学家只标出友方树人图腾。移除对应随从后两种描边消失，候选卡图仍可查看。六帧使用生产解析器、卡库及构建后的 WASM。树木学家在普通竞技场实际完成发现的正例仍待取得。[竞技场原局](https://github.com/Zero-to-Heroes/coliseum/blob/49e73716e0047403673a95ef88abb5f4ab12db70/test/20190708.xml#L885) · [蛮鱼斥候的原局](https://github.com/Zero-to-Heroes/coliseum/blob/49e73716e0047403673a95ef88abb5f4ab12db70/replays/replay_plague_lord.xml#L5340)

原有召唤、阵亡计数使用的树人名单漏掉八张，已按 Firestone 卡库 256589 的 `isTreant` 标记补上。它们是费伍德树人、生机树人、扭曲的树人、奔逃树人、宁静树人、鲜血树人、树人图腾、法力树人。29 个有标记的原版卡号经版本别名归并后，对应 27 个身份。树人图腾的印刷种族是图腾，同时满足树人条件。

| 本机标准天梯归档 | 对手的真实实体与结果 |
|---|---|
| `5878d909` | 两张费伍德树人（64、43）先后打出并阵亡。第 10599、31448 行分别计入召唤，第 11412、34165 行分别计入阵亡。旧名单到最后仍为 0 / 0，修正后为 2 / 2。 |
| `dd317f21` | 费伍德树人 70 在第 9435 行打出，第 13451 行阵亡。对手计数从 0 / 0 修正为 1 / 1。 |
| `9914ea52` | 宁静树人 258 在第 24089 行直接生成到场上，对手召唤数从 0 修正为 1。 |
| `6f1015b5` | 宁静树人 173、174 创建在临时区域，未召唤上场。全局的新旧计数相同。 |

四份归档均使用同一份程序完整重放两次，唯一的输入差异为这八个树人卡号。本轮未取得当前游戏客户端与 Firestone 同屏截图。共用来源的直接取证计数保持 132 / 345。

11 月 19 日 05:28 检查桌面时，炉石停在“重新连接”，Firestone 窗口标题为 Loading，正在运行的 HearthMate 为上一轮构建。此次桌面观察没有可比较的对局画面。

本次盘点涉及 290 个受版本控制的变更路径和 24 个新增路径。17 份 JSON 可解析，两种语言的 2513 个键及具名占位符一致。事件流与仓库基准比较为 261 / 333 相符，最终界面数据为 178 / 336 相符。与 11 月 18 日保存的实际输出逐文件复核，事件差异样本仍为同一批 72 个，其中 27 个输出发生变化。增加的事件为 39 条对手手牌离手通知、5 条发现未选项和 4 条公开休眠。界面差异样本新增 3 个，均在河爪豺狼人实体 20 的原日志中明确记录了休眠，新增显示涉及休眠状态和关键词。既有的地下竞技场样本另有一份界面输出变化，涉及套牌关联、对手手牌创建者和发现未选项。六份对局记录输出逐字节一致。旧基准仍有差异，全量回归尚未通过。

## 历史冒险中六个生成来源的实际结算

客户端 33717 的瘟疫领主冒险中，我方芬利为圣骑士，对手维希为萨满。同一局有 14 次效果产生 36 个实体，其中 30 个有公开卡名。按双方当时的英雄职业查询当前固定狂野池，两端均能按牌名找到这 30 张。按原始卡号，两端共同命中 26 次。其余四次涉及三个卡号 `EX1_103`、`ULD_723`、`CFM_344`，Firestone 同时列出原版与核心版，HearthMate 选用核心版。六个一直未公开的实体保留未知。此局游戏类型为人机冒险，格式字段为狂野。[Firestone 原始对局](https://github.com/Zero-to-Heroes/coliseum/blob/49e73716e0047403673a95ef88abb5f4ab12db70/replays/replay_plague_lord.xml)

| 来源 | 原局 XML 行号 | 实际生成、选择和去向 |
|---|---|---|
| 下水道渔人 | 3743、4022、4141、40999 | 四次触发各生成一张。按顺序为吹箭鱼人、斯卡基尔、石塘猎人、吹箭鱼人。 |
| 蛮鱼斥候 | 5435、7920 | 两次战吼时对手场上都有其他鱼人。两次选中的牌稍后分别公开为冥光鱼人、腐化先知。其余四个选项始终隐藏。 |
| 耐普图隆 | 6355 | 一次入手四张，后来公开为吹箭鱼人、海魔钉刺者、腐化先知、冥光鱼人。 |
| 污手街情报员 | 9504 | 原版 `CFM_321` 的选项为致命射击、神秘挑战者、污手街走私者，分别属于猎人、圣骑士、战士。我方选中致命射击。时光之穴版 `WON_331` 仍待取证。 |
| 老鲨嘴 | 17138、32740、52044 | 三次分别生成四、三、六张。最后一次有两个实体始终隐藏。第二次生成的鱼人投手是下面第三次出牌的来源。 |
| 鱼人投手 | 19043、22925、39117 | 我方三次收到淤泥吞食者、淤泥践踏者、飞火流星·芬杰。对手同时各收一张，稍后分别公开为鱼人大厨、寒光先知、下水道渔人。 |

原实现只记对手手牌中的生成结果，点击对手打过的鱼人投手会漏掉送给我方的牌。现在从出牌、效果、创建者和入手实体追到同一次结算，详情按最近一次和此前打出分别列出我方收到的牌。在发布用前端加载三次出牌时的实际投影，保持同一详情打开，三次分别显示一张当前结果，此前结果分别为零、一、两张。历史 XML 转换后用生产解析器重放，选择和未公开项另对照原始 XML。[第一次给双方发牌](https://github.com/Zero-to-Heroes/coliseum/blob/49e73716e0047403673a95ef88abb5f4ab12db70/replays/replay_plague_lord.xml#L19043)

### 本机标准天梯的幸运币与灵质

完整重放本机 150 份压缩归档，每份读到归档头所记的末行，共 3,368,934 行。在 140 局天梯、9 局休闲、1 局地下竞技场里，发现符合这条入手路径的 14 个实体，全部来自标准天梯。逐次核对来源牌、入手实体、当前卡面和此前打出所得的完整序列。此前序列可区分重复打出同一牌名且得到同一卡面的情况。

| 对手打出的牌 | 场次与我方收到的牌 | 能定位的重复出牌 |
|---|---|---|
| 致命贿赂 `CATA_EVENT_402` | 6 局共 9 枚幸运币，其中 `REV_COIN2` 五枚、`TIME_COIN1` 四枚 | 归档 `3155a2a7` 第 19972、21201 行入手的是实体 214、238。到第 20003、21232 行，对手出牌详情分别有一枚本次幸运币、以及各一枚本次和此前的幸运币。 |
| 灵质处决 `CAP_805` | 4 局共 5 张灵质 `CAP_805t` | 归档 `cd9f08cb` 第 7631、15089 行入手的是实体 123、191。同一详情在第 7638、15096 行分别列出第一次和第二次结算。 |

上述两份归档各取两帧，直接送入这次构建的 WASM 悬浮窗，并从对手已使用列表点击来源牌核对显示。这两种法术送来的牌有明确实体和创建者，此结论仅适用于生成入手，起手后手币另行判断。

## 惊恐的仆从和两栖药剂的发现结果

另查 HearthSim 归档的 115 份 XML 或 HSReplay 文件，得到下面两次可定位的结算。两份 XML 均未标注赛制。

- **惊恐的仆从（核心版）**。战士实体 52 发起三选一，选中 134 并将它加入手牌。未选的 132、133 稍后公开为银月城哨兵和野蛮的女巫，均有嘲讽。选中那张的卡名始终隐藏。两端当前的固定战士狂野池均收录这两个已知选项，固定标准池均未收录。[第 2614 行的战吼与选择](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/anomalies.185749.annotated.xml#L2614)
- **两栖药剂**。混乱触须代施放药剂。药剂实体 121 生成了剑刃风暴、安全护目镜、鼓动火焰，三个实体最终全部进入墓地。原局没有玩家三选一的记录，也无人从这次结算拿到法术。两端固定战士狂野池均收录三个牌名，其中历史核心版剑刃风暴 `CORE_BT_117` 在当前两端均以 `BT_117` 收录。固定标准池均未收录这三张。这里核实的是代施法产生的选项，手动打出并选牌仍缺样本。[第 3903 行的施法与三个选项](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/friendly_etc_played_twice.195635.hsreplay.xml#L3903)

## 地下竞技场的九个来源与实际选牌

从 Firestone 官方解析器仓库取得五份地下竞技场日志，其中两份内容相同。对四份独立原始日志核对文件指纹，并用 HearthMate 当前解析器从开局逐行重放。四局均为地下竞技场，客户端版本分别为 237510、238003 或 238087。没有用今天的竞技场轮换回填这些历史对局。

| 来源 | 历史档案与入手实体 | 可见的选择或随机结果 | 当前固定地下竞技场候选中，两端均包含的张数 |
|---|---|---|---|
| 安插证据 `REV_313` | [bugs · 1637 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/bugs.txt#L1637)，9 → 89 | 仙人掌构造术、潮起潮落、划水好友。选中仙人掌构造术 | 3 / 3 |
| 安插证据 `REV_313` | [dryscale · 3028 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/dryscale.txt#L3028)，9 → 96 | 荒林怪圈、活体根须、仙人掌构造术。选中荒林怪圈 | 2 / 3 |
| 甲虫钥匙链 `TOY_006` | [bugs · 9558 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/bugs.txt#L9558)，71 → 149 | 雏龙牧人、魔杖工匠、重装上阵。选中魔杖工匠，入手时隐藏，稍后公开 | 1 / 3 |
| 魔杖工匠 `SCH_160` | [bugs · 10554 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/bugs.txt#L10554)，13 → 156 | 随机获得阿肯尼特的启示 | 0 / 1 |
| 雷电跳蛙 `YOG_524` | [torch · 4700 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/torch.txt#L4700)，48 → 94 | 随机获得矿车巡逻兵 | 1 / 1 |
| 沼泽之子 `BT_115` | [torch · 8263 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/torch.txt#L8263)，60 → 112 | 演武仪式、麦芽岩浆、耐普图隆的指令。选中麦芽岩浆 | 1 / 3 |
| 剧毒魔蝎 `BAR_065` | [torch · 8530 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/torch.txt#L8530)，43 → 115 | 耐普图隆的指令、深水炸弹、闪电风暴。选中耐普图隆的指令 | 1 / 3 |
| 甲虫钥匙链 `TOY_006` | [torch · 12065 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/torch.txt#L12065)，41 → 146 | 沙龙酒仙、烬鳍鱼人、太阳看护者。选中沙龙酒仙 | 2 / 3 |
| 太阳看护者 `TTN_039` | [shade2 · 6425 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/shade2.txt#L6425)，42 → 107 | 随机获得真言术：障 | 1 / 1 |
| 太空生物学家 `GDB_874` | [shade2 · 8889 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/shade2.txt#L8889)，41 → 116 | 血虫感染、残骸遍野、采矿事故。选中血虫感染 | 2 / 3 |
| 赤红汲取 `TIME_612` | [shade2 · 9606 行](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/6586ae1bb07443ecc47d2683d114a65bdfed1b00/HearthstoneReplayTests/TestData/shade2.txt#L9606)，60 → 123 | 昨日之影、感染吐息、黑暗突变。选中昨日之影 | 1 / 3 |

表中 11 次结算共产生 27 个已知选项或随机结果，按当局英雄职业对照卡库 256589。固定地下竞技场池覆盖其中 15 个，两端狂野池都含全部 27 个。对局与固定查询使用不同版本，现有记录不足以还原当季完整轮换。

沼泽之子（原版）在 torch 第 6753 行收到游戏的手牌亮起标记，第 6765 行才收到下一个回合号。HearthMate 原先在这段时间漏亮，独立手牌行也没有显示条件图标。现优先使用游戏公开的本方手牌标记，并在离手、换控、换牌面或重连重建时清除。第 6754 行的原始帧在 1920×1080 和 1366×768 两种悬浮层尺寸均显示「条件已满足 · 上回合施放过法术」。核心版仍缺独立自然样本。上回合唯一法术被反制的特例尚未取得。

太空生物学家在 shade2 中由随从 41 创建玩家附魔 111。下一回合是 111 发起发现，选中的血虫感染为 116。原版源卡详情漏掉了这次真实三选一。现用施法方、附着的玩家、创建者与当前触发块核对来源，原随从和该附魔均能查到这一批选项，另一实体查不到，选择结束后原选项关闭。另有对手暗牌的受控回归，核对创建者冲突时撤销候选。本档案录制方是发现者，对手暗牌视角仍待自然样本。

### 太空生物学家的对手已使用牌行

对手出牌记录现在保存创建玩家附魔的随从实体及出牌序号。附魔下一回合发起发现时，用它的创建者、所附玩家和触发实体核对这次出牌。手牌未亮出时不填已揭示结果。受控回归中，两张同名随从各发现一张法术，第二张先亮出，仍分别回到「当次」和「较早打出」两组。同一随从回手重打后，后来一手按新的出牌序号归属。日志更正创建者时撤销那张牌。

另用 shade2 的结算顺序构造对手视角回放。改动了开局玩家识别信息、调度期揭示和该发现的可见选项，并在打出 116 时补入原牌名的公开揭示。第 8907 行，手牌显示由太空生物学家生成，已揭示列表为空。第 9100 行，点击锁定的记牌器行，已构建的悬浮层显示「当次生成的已揭示卡牌 · 1」和血虫感染。未选的两张均未出现。

### 导师火心连续施法的三次发现

标准天梯原局 88998 中，导师火心是实体 23。第一次选择后，玩家附魔 135 的创建者为 23。打出闪电箭后，第二个附魔 141 的创建者为 135。两层附魔均附在同一个玩家实体上。此前详情能列固定对照中的 40 张候选，但三次发现都没有单列实际给出的牌。开局日志把双方都写成未知玩家，后两次发现的来源还是附魔。现按当次发动效果的实体、公开选项的控制者，以及附魔逐层记录的创建者和所附玩家定位；链条矛盾或循环时不向原随从归属。[原始标准天梯日志](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/88998_async_player_name.power.log#L6126-L6730)

| 发起实体 | 当次公开选项 | 选中 |
|---|---|---|
| 23，导师火心 | 岩浆爆裂、闪电箭、妖术 | 闪电箭 132 |
| 135，第一次附魔 | 衰变飞弹、鱼勇可贾、大地崩陷 | 衰变飞弹 137 |
| 141，第二次附魔 | 闪电风暴、妖术、深水炸弹 | 深水炸弹 151 |

在构建后的悬浮层持续悬停实体 23，第 6130、6324、6726 行分别显示三组不同的「当次公开选项 · 3」及「发现/生成池 · 40」。三次选择结束后只留下完整候选组。用错误实体或对手视角查询这三次发现均没有返回我方选项。40 是当前固定卡库的职业候选数。原局使用的是历史标准版本。

## 历史标准天梯的四个法师来源

Firestone 回放播放器的[标准天梯原档](https://github.com/Zero-to-Heroes/coliseum/blob/49e73716e0047403673a95ef88abb5f4ab12db70/test/bug-conjurer-calling-t14.xml)记录了版本 31532 的法师内战。核对阶段使用原档的动作、创建者编号、选项编号、选中编号及区域变更。表中的牌名来自 HearthMate 随包简中卡库，实体编号来自原档。

| 来源实体 | 原档中的可见选项或随机结果 | 实际去向 |
|---|---|---|
| 魔术戏法 `DAL_608` · 15 | 冰霜新星、智慧秘典、镜像实体 | 选中 92 镜像实体，进入手牌 |
| 魔术戏法 `DAL_608` · 19 | 星界裂隙、智慧秘典、冰刺 | 选中 95 智慧秘典，进入手牌 |
| 智慧秘典 `EX1_180` · 95 | 创世之力 | 98 创世之力进入手牌 |
| 星界裂隙 `BOT_101` · 123 | 荆棘帮巫婆、强能雷象 | 126 荆棘帮巫婆、127 强能雷象进入手牌 |
| 创世之力 `DAL_578` · 98 | 奥术暴龙、机械保险箱、受损的机械剑龙 | 选中 162 机械保险箱，召唤两个复制，实体 164、166 |

5 次结算共 12 个可见选项或随机结果（含跨动作重复）。这些原始卡号全部出现在 256589 的双方狂野法师池中，都未出现在同版固定标准查询中。实际比赛使用历史标准牌池。XML 复核没有测量当时悬浮窗的显示。

### 创世之力在地下竞技场的实选入手和两次召唤

`226021` 的地下竞技场原件记录了三次 `DAL_578`。对手的来源实体 `37`、`400`、`289` 各让实选 `220`、`422`、`457` 从暂存进入手牌，随后给该实体写入 `DISPLAYED_CREATOR`。同次另建两个在场复制，分别为 `221`／`222`、`423`／`424`、`460`／`461`。前两次复制为 `TOY_373`，第三次为 `GDB_322`。保留原日志构建和赛制，使用 258741 中英文库从生产入口复跑后，三个手牌实体均保留未知身份，出处为创世之力，候选原价为 6。六个公开复制逐实体通过。 [地下竞技场原始回放](https://hsreplay.net/replay/Yuejut2EJQUs26pEYSHTp8) · [生产解析回执](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-cost-hand-products/current-archive.log)

这一结果补全了历史版本边界。2019 年 `31532` 标准原局只记录选中后召唤两个复制，`226021` 已明确同时入手。创世之力、两个召唤结果和三个具名未选随从的卡号、费用、身材、关键词和卡文在 `226021` 与 `258741` 两种语言一致。未选项 `GIFT_01` 的系列字段变化已单独记录。37.2 地下原片另确认了可从操控时间取得该法术的选项，同构建的实际施放仍待原局。 [固定卡表逐字段对照](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-cost-hand-products/power-of-creation-226021-versus-258741.json) · [37.2 选项原片](#操控时间的连续发现)

## 两张发现牌的攻血和上回合施法条件

逐项读取 Firestone 19.3.2 的 345 个共用来源规则对象。345 个有动态候选和猜牌函数，341 个声明公开创建者，11 个有入场召唤标记，5 个有事件解析器，4 个有选择器，2 个有激活条件。另有各 1 个带回合开始、其他牌打出、猜确定牌名的处理函数。按来源卡号计数，同一来源可有多个函数。

| 来源 | Firestone 行号及行为 | HearthMate 本次修复与证据边界 |
|---|---|---|
| 信任背摔 WORK_001 | 531152–531195。对手打出第一张随从后，用当前攻血减去基础攻血，筛选同一来源的另一张手牌。 | 绑定同一次结算生成的两个手牌实体。第一张基础 2/3，有可归因的手牌攻血 5/7 时，另一张显示获得 +2/+3，候选只留基础 3/4。手牌阶段另有附魔时保留完整候选。只有进场后的攻血时也保留完整候选，以免把场上光环算进来。定向用例含换区、两种揭示顺序和额外手牌增益。 |
| 沼泽之子 BT_115、CORE_BT_115 | 523666 附近的 willBeActive 检查本方上回合打出的牌中有没有法术。 | 卡组条件标记和详情读取我方上一个回合。HearthMate 用已结算的施法记录，能区分反制、重连缺口和对手回合。普通版、核心版均经过解析器到条件显示的定向用例。是否与游戏对反制的战吼判定一致仍待实战。 |

这三个卡号仍待直接对局证据。本轮搜索 150 份本机压缩归档、13 个原始日志路径和 113 个历史 XML，均未出现这三个卡号。逐卡累计仍为 111 个已取到直接证据，234 个待取证。

## 十二个历史来源的实体、治疗与去向

前九个档案没有赛制或队列字段。后三个来自同一场托奇冒险（VS_AI，狂野规则）。表内候选数为卡库 256589 的固定输入，顺序为 HearthMate / Firestone。档案里的实际牌按当时可见的牌面、实体和区域变更核对。

| 来源 | 版本与动作块 | 实际结算 | 当前标准 | 当前狂野 |
|---|---|---|---|---|
| 呓语魔典（KAR_009） | [15590 · 12](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.brann_kazakus.hsreplay.xml) | 实体 30 生成 69，炎枪术直接入手。 | 51 / 51 | 212 / 226 |
| 远古雕文（UNG_941） | [18336 · 45](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.time_warp.replay.xml) | 36 给出奥术智慧、禁忌烈焰、秘法宝典。选中 70 秘法宝典并入手，附魔实体 72 为 UNG_941e。 | 56 / 56 | 218 / 232 |
| 活体风暴（UNG_846） | [18336 · 48](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.time_warp.replay.xml) | 42 生成 73，变形术入手。 | 51 / 51 | 212 / 226 |
| 暗金教信使（CFM_649） | [15590 · 542](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.kazakus_error.hsreplay.xml) | 20 生成 132 蒸发、133 圣殿执行者、134 地狱烈焰。只有 134 入手，无单独的选中回执。 | 277 / 277 | 1310 / 1388 |
| 孱弱的掘墓者（ICC_702） | [20457 · 147](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.fatespinner.hsreplay.xml) | 9 生成 76 哈多诺克斯。 | 138 / 138 | 569 / 598 |
| 虚空幽龙史学家（KAR_062） | [14830 · 86](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.druid_vs_warlock.xml) | 71 发现 86，之后揭示为奥妮克希亚。记录没有给出当时手持的具体龙牌。 | 47 / 47 | 116 / 124 |
| 博物馆馆长（LOE_006） | [20457 · 45](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.bounce.hsreplay.xml) | 9 发现 72，之后揭示为载人收割机。这个版本的记录不能用来判定现版减费。 | 58 / 58 | 280 / 291 |
| 象牙骑士（KAR_057） | [15590 · 173](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.dirty_rat.xml) | 61 给出银月城传送门、生而平等、神圣试炼。88 生而平等入手，英雄 66 的伤害从 16 降到 14，实际治疗 2。 | 46 / 46 | 190 / 203 |
| 黑市摊贩（LOE_023） | [15590 · 171](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.hsreplay.xml) | 81 的选项为奥秘守护者、奥术畸体、狂热的新兵，128 狂热的新兵入手。 | 39 / 39 | 202 / 218 |
| 嗜法者（AT_007） | [23966 · 52](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.toki_game_reset.23966.xml) | 64 给双方各一张。己方 91 牌面未公开，对方 92 为真言术：触。记录不足以确认 91 的最终费用。 | — | 1811 / 1927 |
| 不稳定的传送门（GVG_003） | [23966 · 105](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.toki_game_reset.23966.xml) | 29 生成 109 熔核巨人。没有按打出时的实际支付费用验收折扣。 | — | 3861 / 4091 |
| 奥术锁匠（GIL_116） | [23966 · 242](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.toki_game_reset.23966.xml) | 33 的选项为寒冰屏障、变形药水、复制。选中 116 寒冰屏障后，来源为 33 的新实体 119 直接进入奥秘区。此次动作在首次 GAME_RESET 之前。 | — | 23 / 27 |

象牙骑士还有独立的治疗解析器（Firestone 522353 起）。实际治疗 2 且英雄仍受伤，可以用 2 费筛选该实体的法术。如果恰好回满，只能推断至少 2 费。牌面已变、治疗翻倍或无法把这次治疗与入手实体对应时，不使用这个推断。原版有历史对局证据，其他版本沿用相同逻辑并保留其各自的取证状态。

该档案再用项目实际解析器重放一次，原记录的两次战吼分别关联到实体 88（2 费）和 99（5 费）。在单独的对手观察实验中，隐藏第一组选项的牌名，实体 88 的手牌栏仍然显示 2 费，且未泄露牌名。这个实验没有替原档案补填赛制。

另外逐个读取了 345 个来源在 Firestone 的规则对象。其中 5 个卡号另有独立事件解析器，分属 3 种效果。象牙骑士三版处理治疗；象牙城堡（WON_116，522448 起）在战吼子效果内根据英雄实际增加的护甲筛选嘲讽随从费用；亚煞极的子嗣（BE_784t2，528648 起）根据同一泰坦实际召唤的随从识别手中的复制。固定候选比较没有覆盖后两个动作。本次将两项接入对手手牌。象牙城堡只接受同一物理来源的子效果内、同一英雄从已知旧值增加的护甲，并核对入手实体的来源。受控回归验证了 2 护甲升至 5 时推算 3 费，其他来源的护甲或手牌均不会触发。当前档案没有找到象牙城堡的自然发动。

标准天梯本机回放 `90177dc5` 里，亚煞极实体 32 在第 25005 行发动召唤子效果，第 25007 行创建黑市拍卖师（实体 235，JAIL_718）。接着同一来源的入手子效果创建隐藏实体 236，DISPLAYED_CREATOR 为 32。实际解析到第 25048 行，对手手牌 236 显示黑市拍卖师。之后泰坦换控，第二次召唤和入手对应实体 251、252。第 27501 行我方获取 EDR_453，未写进对手手牌。回放中间还有一次对同一实体的更新，未重复新增手牌。以此计入 BE_784t2 的直接证据。

发布目录的 24 个资源文件逐个与源文件核对。

11 月 19 日从战网打开炉石 37.0.2.256589、独立发布目录的 HearthMate 和已安装的 Firestone，已进游戏大厅。Firestone 欢迎窗显示现场版本 19.4.7，与源码基线 19.3.2 分开记录。欢迎窗挡住大厅中央，重新取得窗口后输入仍被 Windows 识别为落在炉石窗口，未进入练习对局。本次没有取得双方记牌器在战斗中的同屏结果。

## 六个生成来源的发现、减费与入手记录

标准回放 175913 的双方都是死亡骑士。文件标明标准，未填天梯或休闲的队列类型。下面三张都是原版卡号。候选数比较的是双方随包卡库 256589 在标准死亡骑士条件下的结果。逐次把选择回执、未选牌揭示、选中实体入手和之后打出时的牌面对应起来。[原始对局](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/double_etc.175913.annotated.xml)

| 来源 | 实际结算 | 当前候选卡号数（本项目 / Firestone） |
|---|---|---|
| 幽灵写手（ETC_088） | 同一次出牌中，块 300 选择手牌 150，放弃邪爆和冰川突进。块 301 选择 152，放弃活力分流和窒息。150 后来打出解冻，152 后来打出刺耳金属。152 刚进手时牌面隐藏，不能从最终形态倒推入手时的形态。 | 46 / 46 |
| 蛛魔元老（RLK_834） | 块 386 放弃湮灭和直播事故，选中 170。170 打出时才公开是窒息，费用为 1，附魔 172 公开后指向 170 和创建者 34。附魔移除后，费用回到 3。对手在发现时看到的 172 没有公开卡号或附着目标。 | 46 / 46 |
| 鲜血魔术师（RLK_066） | 块 692 放弃尖叫女妖和死亡金属骑士，248 后来打出白骨卫士指挥官。块 759 放弃断魂和凶恶的血虫，268 后来打出血液沸腾。两次花费的残骸都有独立记录，累计消耗分别从 12 增至 13、从 15 增至 16。 | 22 / 22 |

这五次发现已通过现有解析器和对手手牌视图逐次核对。标准下产物隐藏时，各手牌位均有来源、该次未选项和生成池入口。另用同一段事件分别模拟赛制未知和竞技场无轮换表。修复前，已知来源字段为空；修复后五处均保留来源及已公开的未选项。对手手牌保持隐藏，待取得适用卡池后再开启推测列表。两种模拟不计入真实竞技场样本。

蛛魔元老的条件减费也已接入悬浮窗。两局对手视角里，元老被打出并公开牌面时都带有 `POWERED_UP=1`。第一局在战吼开始前将该标记清零，因此读取战吼结束时的值会漏掉减费。现在只取本次出牌公开的标记，并把 −2 绑定到该战吼实际选中、入手、创建者一致的实体。第一局的 170 和第二局的 140 都在手牌身份仍未知时显示 −2；之后揭示的附魔分别指向它们。受控回放分别去掉该标记、将它改为零或改写创建者，均不再推断减费。第二份回放没有赛制字段，未计入竞技场或天梯样本。[第二局的原始回放](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/opponent_sideboard.176014.hsreplay.xml)

狂野好友对局 27358 记录了双方视角。只用实际观察者侧公开的信息检查对手界面，再用施放方的记录核对产物。两个文件是同一局。[萨满视角](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.symmetric_card_swap_a.27358.hsreplay.xml) · [潜行者视角](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.symmetric_card_swap_b.27358.hsreplay.xml)

| 来源 | 实际结算 | 当前狂野候选卡号数（本项目 / Firestone） |
|---|---|---|
| 收集者沙库尔（CFM_781） | 实体 37 的九次攻击触发各生成一张。按顺序是风怒、雷暴术、小型法术蓝宝石、大地震击、深渊魔物、小型法术蓝宝石、元素毁灭、风暴追逐者、元素反应。第一次是实体 108，最后一次是 158。 | 潜行者面对萨满，3,905 / 461。九次都落在两端候选中。 |
| 欧米茄装配（BOT_299） | 在尤格-萨隆的效果中自动施放。结算前有十颗水晶，手里八张。块 751 仅创建可入手的两个实体，342 是麦田傀儡，343 是吵吵机器人。回放无法还原第三张的身份。对手视角块 746 只看到两个隐藏牌位和显示创建者。 | 146 / 153，按牌名集合相同。 |
| 秘法宝典（OG_090） | 萨满方实体 566 创建 567、568、569，分别为变形术、冰龙吐息、寒冰屏障。对手视角块 1079 看到三张隐藏手牌，三张都带秘法宝典的来源。 | 207 / 220，按牌名集合相同。 |

收集者沙库尔按回放真实的两边职业另跑了 Firestone 的 dynamicPool 和 guessInfo。两个函数均只查对手萨满职业。HearthMate 按现版卡文“另一职业”构建候选；这局抽到的八个不同牌名全是萨满牌，因此历史结果本身无法裁定另外九个职业在现版的抽取概率。普通生成禁配及两端按牌名的差异仍见逐卡表。原函数在 main.js 527691–527705。

SHA-256 为 `B0E887E875B71C134332391FE6C81EE9D1940716D51F97753994546FEAB002A1`。24 个随包资源已按打包配置逐一核对。该包尚待现版同屏实战验收。

## 九张生成牌的选项与实际去向

按 XML 原始卡号、控制者、创建者及区域核对了以下九个来源。数字为随包版本 256589 的 HearthMate / Firestone 19.3.2 动态候选卡号数。Firestone 猜牌入口也已单独计算。两个狂野结果仍在双方现版候选内，其余历史结果均已不在该次现版标准候选。

| 来源与回放 | 历史版本、结算块 | 实际发生的牌效 | 现版候选 |
|---|---|---|---|
| [白骨幼龙（ICC_027）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.choose_one_transform.hsreplay.xml) | 标准牧师，24769，块 486 | 亡语实体 55 创建 181，夜鳞龙后直接入手。 | 84 / 84 |
| [结网蛛（FP1_011）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/transformed_on_board.annotated.xml) | 狂野猎人，39954，块 664 | 亡语实体 273 创建 296，魔法乌鸦直接入手。 | 520 / 548 |
| [宝石鹦鹉（UNG_912）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/transformed_on_board.annotated.xml) | 狂野猎人，39954，块 613 | 战吼实体 284 创建 287，臃肿的蛇颈龙直接入手。 | 520 / 547 |
| [凶恶的雨云（BOT_533）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/whizbang_opposing.annotated.xml) | 标准萨满，25770，块 30 | 战吼实体 14 创建 73，蒸汽涌动者直接入手。 | 75 / 75 |
| [大地之力（GIL_586）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/whizbang_opposing.annotated.xml) | 标准萨满，25770，块 52 | 法术实体 24 给凶恶的雨云 14 附上强化，创建低语元素 77 入手。这局只覆盖目标为元素的分支。 | 75 / 75 |
| [符文宝珠（BAR_541）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/tradeable.annotated.xml) | 标准法师，88998，块 101 | 三个选项中选了实体 120。它入手后打出，才公开为制造法力饼干。其余两个选项身份未知。 | 55 / 55 |
| [始生研习（SCH_270）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/tradeable.annotated.xml) | 标准法师，88998，块 221、377 | 两次分别选择 199 和 237。入手后揭示为小个子法师、公会商人。两次都创建了减费附魔。 | 4 / 4 |
| [工匠光环（TOY_808）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/friendly_etc_played_twice.195635.hsreplay.xml) | 标准战士起始，195635，块 266、370 | 光环 142 两次召唤提尔 162 和爆破龟 195。另一次触发（块 320）没有创建随从。 | 65 / 67 |
| [世界之柱碎片（DEEP_999t3）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/zilliax_deluxe_3000_friendly.195635.hsreplay.xml) | 标准圣骑士，195635，块 414 | 三个选项原实体全部进入墓地。选中奔雷骏马 235，另建 238 上场。页岩蛛和炫彩旋岩虫各有一张进手。对手视角只能确定这两张的集合。 | 25 / 25 |

工匠光环触发时，战士已换成中立英雄独行侠雷诺。表中 65 / 67 是战士固定输入值。逐个代入 11 职业得到 64–65 / 65–67，均不含这两个历史结果。其余八行中，当前同职业按牌名比较均吻合。结网蛛和宝石鹦鹉的两个狂野卡号数差异来自同名卡号。

世界之柱碎片的两个文件记录同一局。对手视角里，235、236、237 进入墓地时公开了三个牌面；生成手牌 239、240 时均无卡号。己方视角才给出 239 为炫彩旋岩虫、240 为页岩蛛。将选项顺序对应到对方手牌位置会把这两张标反。[该局的对手视角](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/zilliax_deluxe_3000_opposing.195635.hsreplay.xml)

两栖药剂另有一次自动施放，块 194 在尤格效果中生成了三个可辨认的选项，三者均进入墓地。没有选择回执或入手实体，这次仍留在待取证中。[该局的原始回放](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/friendly_etc_played_twice.195635.hsreplay.xml)

世界之柱碎片已接入对手出牌行和手牌候选。把两个视角的块 413–414 按原始卡号、标签与选择回执投给当前解析器，来自同一角色的两个视角均得到奔雷骏马上场及另外两张入手。对手视角的两个手牌位身份保持未知，各显示页岩蛛、炫彩旋岩虫两个候选。另在受控场景揭示其中一张，另一位置随即只剩一个候选；将第二张的创建者换为别的实体后，程序不再把两张归成一对。

SHA-256 为 `41547DD8CA4C567594D50E2996AE999DF93F84683E0FDDB6C6FC86900E9046A2`。已核对 24 个资源的文件哈希。本次变更盘点共 309 条路径（286 个已跟踪、23 个新增），16 个变更 JSON 均可解析，两个语言文件各有 2,504 个键，键集合和参数名一致。尚缺现版同屏实战。

### 狐人恶棍的第四个选项

同一份狂野回放里，萨满的狐人恶棍（ULD_209）实体 10 在块 125 给出四个实体。选择回执 4 选中 95，95 从待命区进入手牌，之后公开为风暴聚合器（BOT_245），创建者及显示创建者都指向 10。其余三个实体无公开卡号。回放能确认选中的结果，无法确认玩家点击的是明示法术还是神秘选项。当前狂野萨满候选按卡号计为 HearthMate 184、Firestone 196，按牌名比较一致。风暴聚合器在双方动态候选和 Firestone 猜牌列表中。[原始对局](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/transformed_on_board.annotated.xml)

## 六张生成牌的历史对局

用当前日志解析器和记牌器重放 HearthSim 的五份原始对局。下表保留当时的赛制、职业和结果。「当前候选」列按 HearthMate / Firestone 19.3.2 列出同职业、同赛制在随包卡库 256589 上的卡号数。六行的当前候选按简中牌名集合比较均相同。历史标准轮换与当前轮换不同，直接对局样本和现版同屏验收分别计数。

| 来源 | 当时的对局 | 当局发生的事 | 当前候选与历史结果 |
| --- | --- | --- | --- |
| [青铜龙探险者（CORE_DRG_229）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/176014_friendly_sideboard.power.log#L2460-L2548) | 狂野休闲，圣骑士，版本 176014 | 公开亮铜之翼、金翼巨龙、暮光守护者。实体 97 亮铜之翼入手，另外两张进入墓地。 | 125 / 133；三个牌名都在两端候选中 |
| [学校教师（TSC_052）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/176014_opponent_sideboard.power.log#L4023-L4148) | 标准天梯，牧师，版本 176014 | 公开神圣惩击、毒蛇假发、盗用身份。原法术实体没有入手。入手的是实体 131 纳迦小学生，按实体查询已学法术只得到神圣惩击。 | 28 / 28；其中神圣惩击仍在两端候选中 |
| [巨龙宝藏（DRG_028）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/54613_shuffle_deck.power.log#L5741-L5807) | 标准天梯，潜行者，版本 54613 | 公开维西纳、孢子首领姆希菲、黑暗法老塔卡恒。实体 139 孢子首领姆希菲入手。 | 119 / 119；三个旧选项均已不在两端标准池 |
| [凶恶的雨云（CORE_BOT_533）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/88998_async_player_name.power.log#L1771-L1786) | 标准天梯，萨满祭司，版本 88998 | 实体 4 触发战吼，实体 90 冰霜暴怒者入手，创建者为 4。 | 75 / 75；冰霜暴怒者已不在两端标准池 |
| [导师火心（SCH_507）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/88998_async_player_name.power.log#L6074-L6161) | 标准天梯，萨满祭司，版本 88998 | 公开岩浆爆裂、闪电箭、妖术。实体 132 闪电箭入手。这段检验首次发现。 | 40 / 40；闪电箭、妖术仍在两端标准池 |
| [黑岩法术抄写员（SCH_230）](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hslog-tests/54613_friendly_unknown_human_player.log#L5232-L6051) | 标准天梯，对手牧师，版本 54613 | 实体 45 的法术迸发生成两张隐藏手牌 123、124。124 随后公开为暗言术：痛，当前对手行详情将它归入触发效果。123 在这段记录内仍未知。 | 43 / 43；暗言术：痛已不在两端标准池 |

逐卡表中有直接对局记录的来源从 74 个增至 80 个，余 265 个。新增六个均为历史构筑样本。原有 113 批完整公开三选一的统计不含这批历史对局。口琴独演者的另一段记录只显示其获得的亡语召唤树人，不能证明奥秘战吼。

### 两份公开回放中的五次结算

狂野天梯（版本 23966）里，虚灵勇士萨兰德的三次激励分别生成铁炉堡传送门、精灵之森和急速冷冻。结算块 917、955、997 都把创建者记为实体 16，新实体 145、148、152 的初始区域都是手牌。三张法术都在两端当前的狂野候选中。HearthMate 有 1,808 个卡号，Firestone 有 1,924 个，按牌名比较相同。[原始回放](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/annotated.start_of_game.xml)

标准天梯（版本 88998）里，恶魔猎手先后打出两张原版伊利达雷研习。第一次从库尔特鲁斯·陨烬、邪能学说、甘尔葛战刃铸造师中选了邪能学说；第二次从火色魔印奔行者、明星学员斯特里娜、幽灵视觉中选了幽灵视觉。选择回执 4、5 和实体 148、158 入手相符。现版标准候选在两端都是 9 张，历史六个选项中仍有火色魔印奔行者、幽灵视觉。这段证据只覆盖发现与入手，未验证下一张流放牌的实际减费。[原始回放](https://github.com/HearthSim/hsreplay-test-data/blob/a8cb1ba24f0d275d653a7d987d2d9818fdc07302/hsreplaynet-tests/replays/tradeable.annotated.xml)

这两张有原始 XML 结算和双端候选证据。本节的两份 XML 没有经过当前 Power.log 解析器重放。加上前述六张，345 个来源中有 **82 个**取得了直接对局记录，**263 个**尚缺。

### 公开的生成结果在弃牌和竞技场中的归属

原始标准对局中，黑岩法术抄写员生成两张隐藏手牌，其中一张随后打出。以这次生成为起点另做受控回放，修改赛制或把公开后打出改为公开后弃掉。修复前，三种赛制的弃牌都从来源详情消失；普通和地下竞技场缺轮换表时，连正常打出的结果也会消失。

现在已确认生成来源的实体可以记录其公开去向。标准、普通竞技场和地下竞技场各对照打出、弃掉、创建者冲突三种情况。前两种在抄写员的「触发效果生成的已揭示卡牌」下显示暗言术：痛，弃牌不增加对手出牌数，创建者冲突时不归给抄写员。竞技场缺轮换表时，两张牌未揭示前可显示来源和法术类型，完整猜牌名单仍留空。原始对局只覆盖标准打出，另外两种赛制为受控输入。

卡组库也修正了两个显示问题。类型统计现在包含英雄牌，数字表示实际有几类，并列出每类张数；没有符文要求的卡组收起符文栏。1920×1080 和 1366×768 两个窗口尺寸均从卡组行展开牌表，检查含英雄牌的回包、旧版无英雄牌字段的回包以及有无符文的显示。

逐项核对了 24 个随包资源。

该工作树共计 309 个变更路径。工作区所有原生构建目标已通过编译检查，两套前端已正式构建。工作区库测试第一轮通过 3,133 项、失败 21 项、按仓库标注跳过 4 项；21 项涉及本机套接字或临时目录链接，放开相应沙箱限制后，以相同二进制仅复核失败项，21 项全部通过。已检查变更中的 16 个 JSON 文件及 1,922 行 JSONL，无重复键；中英文语言包键和参数占位符相符。这些记录覆盖编译、自动回归和所列场景，逐文件人工审查及炉石与 Firestone 同屏实战仍未完成。

## 幻化师改变原手牌实体

幻化师（`DRG_092`）的效果是把刚抽到的牌随机变成传说随从。旧版能处理新生成的手牌，但牌在原位置变形时还会显示旧牌名，或只记住抽牌回合。现在按实体核对抽到的手牌、幻化师触发时的目标、实际变形和公开的创建者。原牌即使已公开为火球术，变形为暗牌后也会撤下旧牌名与费用。新牌还未公开时显示「传说随从」及候选；新牌公开为希尔瓦娜斯·风行者时改为显示牌名。两种情况的悬浮详情都写明「由幻化师变形」。

没有明确目标、缺变形或创建者记录、其他效果在子块中变形、手牌换控、离手又回来，均不足以给这张牌标传说。若结果后来又变成未知牌，会清掉前一次的来源和候选。已公开牌面与传说随从相矛盾时，保留实际牌面。

| 模式 | HearthMate 对手手牌的候选卡号 | Firestone 19.3.2 原函数的候选卡号 |
| --- | ---: | ---: |
| 标准 | 171 | 171 |
| 狂野 | 835 | 879 |
| 普通竞技场（本次轮换基线） | 153 | 153 |
| 地下竞技场（本次轮换基线） | 153 | 153 |

Firestone 主包 530894–530905 行的 `guessInfo` 和 `dynamicPool` 在四种输入下逐项相同。狂野多出的 44 个卡号中，43 个与 HearthMate 已列出的牌同名；另一个是乐队经理精英牛头人酋长（`ETC_080`），随包 CardDefs 标有 `DONT_PICK_FROM_SUBSETS`。其余三种模式的卡号集合完全一致。

四模式各核对 22 种结算，共 88 例。正式前端 1920×1080、1366×768 两种分辨率各检查 7 个状态的手牌行和牌背。这些输入是受控回放，还缺该卡真实触发和两端同屏实战，逐卡直接证据仍为 74/345。[实战待取记录](../bug.md#幻化师原地改变抽到的手牌)

随包 24 个文件已逐一核对。

## 对手手里哪张牌能确定是传说

有两局可以直接复现旧版漏显。标准对局 `1103d055` 中，崩坏的卡洛夫触发后，生成的三张对手手牌（实体 181、184、187）在第 16843 行都能查到来源、1 费和 1/1。标准对局 `aa3b58fe` 的时空冰封勇士生成了实体 113，第 5258 行已能查到来源。旧版在这四张牌上只显示随从。新版手牌行和对应牌背都显示「传说随从」，悬浮详情显示稀有度，具体牌名仍要等公开。

345 个共用来源中，Firestone 的猜牌函数有 16 个明确返回传说稀有度。下列分组按卡牌效果区分。

| 卡牌 | 可以从效果知道什么 |
| --- | --- |
| 支配仪式、光明之翼（旧版和核心版）、可疑的侍应、鱼人魔术师、巨龙宝藏、狡诈拷问者、狗仔队、崩坏的卡洛夫、时空冰封勇士、传奇商贩、扎罗格的王冠、许愿井 | 已确认由这次效果产生的隐藏随从可以标传说。候选名单还要按相应卡文和赛制筛选。 |
| 追踪护符 | 生成三张传说卡牌，类型没有限定。逐张显示「传说卡牌」。 |
| 英雄欢迎仪式 | 发现的传说随从直接上场并变为 10/10，手牌区没有对应条目。 |
| 幻化师 | 抽到的那张牌变成随机传说随从。现已识别原手牌实体上有明确目标及来源的变形。[逐项结果与候选](#幻化师改变原手牌实体)。 |

按真实来源动作、错误来源、无动作、已公开牌面四种输入，在标准、狂野、普通竞技场、地下竞技场逐一检查 16 个登记项，共 256 例。这项检查覆盖来源归属及属性传递。竞技场缺少轮换表时，卡文明示的稀有度仍可显示，完整候选需有对应卡池。两种分辨率的发布版悬浮窗另核对了上述四个实战实体、追踪护符和错误来源。在另外 12 份原始 Power.log 中也查到了英雄欢迎仪式和狡诈拷问者，但卡号出现时位于 SETASIDE，没有找到它们发动效果的记录。两张已证实生成手牌的来源原已入表，逐卡直接证据仍为 74/345。

已核对 24 个随包文件。该版本同时包含下节冰轮法师修复。工作树检查覆盖 283 个已跟踪变更和 23 个新增文件，16 个变更 JSON 均可解析，中英文各 2502 个翻译键逐项核对了键名和具名占位符。

## 冰轮法师抽到哪张非随从牌

冰轮法师（`BE_270`）的原版战吼抽两张牌，其中每有一张非随从牌，就召唤一个 3/6 水元素。Firestone 19.3.2 主包 521875–521931 行在召唤时从同一来源的抽牌中挑第一张身份未知的牌，给它排除随从类型。直接运行该函数，调换两张暗牌的事件顺序后，它标记的实体也从 110 换成 111。更明显的差异是第一张已公开为火球术、只召唤一个水元素时，它仍会标记第二张暗牌。火球术本身已经能解释这次召唤。

HearthMate 将一次原版战吼内两张实际从牌库进入手牌的实体配成一对，并要求同一只冰轮法师直接创建水元素。两张手牌的提示取决于这次结算已公开的信息。

北京时间 10 月 21 日的上线直播有一局标准法师对牧师。Dmoney 在 1:03:51 打出 5 费冰轮法师。1:03:53 抽出时间之沙，旁边出现第一个水元素。1:03:54 抽出符文宝珠，1:03:55 两个 3/6 水元素均已在场。于是可以从这次原片确认抽牌与召唤各自交替。原始 `Power.log` 的块层级和两个水元素的创建者仍待取证。 [冰轮法师出牌](https://www.twitch.tv/videos/2906321557?t=1h3m51s) · [第一张抽牌](https://www.twitch.tv/videos/2906321557?t=1h3m53s) · [第二张抽牌和两个水元素](https://www.twitch.tv/videos/2906321557?t=1h3m54s)

| 局面 | 对手手牌行和牌背的提示 |
| --- | --- |
| 两张都隐藏，同一战吼的两次当场抽牌分别紧接一个由该冰轮法师直接创建的水元素 | 两张都显示「非随从牌」。要有两个不同的召唤实体，且没有多余的同源水元素。 |
| 两张都隐藏，只能确定战吼直接召唤了水元素 | 两张都显示「两张中有非随从牌」。这包括两次抽牌结束后才集中记录召唤的情况。 |
| 一张已知是随从，另一张隐藏 | 另一张显示「非随从牌」。如果随从稍后才公开，提示会更新。 |
| 一张已知是法术，另一张隐藏 | 另一张保留未知。若日志明确给出法术类型但卡名仍隐藏，法术所在位置显示「未知法术」。 |
| 成品已拼装、其他实体召唤、抽牌不全、爆牌、额外抽牌或没有召唤 | 这些情况缺少原版两张抽牌与召唤的完整对应关系，保留已有手牌信息。 |

只留下共同线索时，后来打出随从可以确认另一张。若其中一张先变形，或先离手再回手，新身份不能用来倒推另一张。对局中途接入也不会从场上的水元素倒推手牌。

标准、狂野、竞技场和地下竞技场此前共核对 72 组受控输入。本轮追加按录像顺序重建的受控日志和多出一个水元素的对照，继续覆盖只保留共同线索的输入。本机 150 份压缩归档与 12 份原始日志中均未出现冰轮法师。仍需同类原始日志验证客户端是否把两次抽牌和召唤记在同一个块。这张牌不在 345 个共用来源里。 [定向回归](../crates/hm-core/tests/icebelt_draw.rs)

## 成品入手后才公开拼装组件

旧版只在成品入手时读取一次选中组件。对手先拿到暗牌、日志稍后才给出组件时，手牌标记会一直列出整组候选。现在为这次选择记下来源实体、成品实体和选中实体。选中实体公开卡号、半段及创建者后，只刷新对应的手牌。成品的底牌仍按公开信息显示候选。

| 核对内容 | 结果 |
| --- | --- |
| 顺序未经调整的原始归档 | 35 次拼装中有 25 次可查看对手手牌。修复前后逐次比较来源、成品、手牌和组件，结果相同。 |
| 延后公开组件 | 基于地下竞技场归档 `36e6863a`，分别把整次揭示、半段标签或创建者移到结算结束后。三种情况下，实体 156 的组件都从 41 张候选收窄到伦萨克大王，底牌保留 6 张候选。 |
| 同一来源连续拼装 | 在同一段归档输入中插入第二次拼装，第一张手牌取伦萨克大王的前半段，第二张取另一组件的后半段。错选实体、错控制方、错创建者、成品更改来源后再改回、变形及离手均未错误确认。 |
| 悬浮层 | 1920×1080 和 1366×768 下，鼠标分别停在对手手牌行或牌背。选中信息到达后，四种组合都自动刷新，显示 256×388 的伦萨克大王中文牌图。 |

组件只在普通标签行的实体描述中第一次出现时，也在处理完整行后刷新。同一行若把创建者指向别人，则保留候选。这两种顺序都已通过归档变体核对。组件离开备选区进入手牌，随后重回备选区，也不会恢复已失效的选择关系。

尚缺自然发生的后揭示对局。此项未增加 345 张清单的直接对局数。

**悬停时的重复请求。** 桌面端原先只要收到一批非动画日志，就可能让界面重新查询正在悬停的卡牌。现在用实际交给记牌器的解析事件触发刷新；解析告警仍按收到的日志判断。将地下竞技场归档 `36e6863a` 的 32,773 行按每批 16 行输入，详情版本更新由 1,117 次降至 846 次，两种计算方式覆盖同一批 3,378 个事件。每批 32 行时由 635 次降至 515 次。此处统计的是可能触发详情刷新的批次数。界面实际延迟仍需实战测量。

已逐文件核对随包的 24 份资源。

## 邦桑迪的身份、亡语候选与地下竞技场拼装

11 月 19 日构建。墓地尊主塔兰吉会抽取邦桑迪（已死亡则复活），再授予恩泽。赞达拉的惨象先对所有敌人造成 2 点伤害，再授予恩泽。Firestone 主包 529704–529769 行按子效果的来源和目标在同侧手牌、场上辨认邦桑迪。HearthMate 已接入两张来源，目标必须能定位到这段效果里唯一的友方实体。先前有确切的暗牌离库记录时，同时结算该实体的离库账。同一段出现敌方伤害目标、缺行、来源矛盾或已有其他身份时，保留原记录。

三种恩泽为威力（嘲讽）、长命（吸血）、速度（突袭）。每份让亡语的随机召唤费用从 4 费再提高 2 费。Firestone 主包 516519–516529 行按玩家附魔实体计数。新版可从已识别的对手手牌行和牌背标记直接打开卡图。鼠标停在原位时，新增恩泽会更新候选。已用牌行也注明显示当前恩泽。重复收到同一个实体、另一方获得恩泽或邦桑迪自身获得关键词，都不会给本方重复加费。

两种来源在标准、狂野、普通竞技场、地下竞技场各走了七种受控状态。逐卡比较 Firestone 原函数，56 组中有 48 组的候选牌名完全相同。其余 8 组均为起始的 4 费池。Firestone 额外列了克苏恩的子嗣，狂野还多乐队经理精英牛头人酋长。两者都在随包禁止普通随机生成的排除范围。1920×1080 和 1366×768 下，对手手牌行和牌背标记均在悬停期间从 139 张四费候选变为 64 张六费候选，再变为 38 张八费候选。150 份对局归档及 12 份原始 Power.log 中未找到两个恩泽来源，实战验收仍待样本。

地下竞技场原先落入构筑拼装统计。随包数据只有一份竞技场统计；两种竞技场现均使用该表，再按对局版本和职业过滤。逐项比对 13 张拼装来源、11 个职业和六种环境，当前地下竞技场 143 组候选发生变化，其余五种环境与修复前相同。以德鲁伊的 F3TCH3R 寻回机为例，底牌仍为 6 张，可选第二组件由 36 张变为 40 张。新增侏儒嚼嚼怪、后世之嗣、星界翔龙、战地医师老兵、三纪暴龙、萨恩诺斯巨兽，移除光沐元素和末日准备狂。统计未区分普通与地下竞技场的独立观测频率。

**对手拼装完成后能看见什么。** Firestone 主包 98914–98990 行把这次四选一、选中实体、该实体后来公开的卡号和它提供的半段串起来。原来的 HearthMate 在地下竞技场归档 `36e6863a` 第 13450 行仍只显示一张无来源的暗牌。新版从对手出牌到后来揭示的显示顺序如下。

| 真实日志 | 此时已公开的信息 | 新版显示 |
| --- | --- | --- |
| 12956–12962 | 寻回机实体 153 指向成品 156，四个待选实体均未翻开 | 仍不知道对手选了哪个组件 |
| 13079–13113 | 对手选中实体 159，随后公开为伦萨克大王。半段标签为第二槽留空，成品 156 入手 | 手牌行和牌背都可打开 6 张可能的底牌，另列「已选组件（替换前半段）」和伦萨克大王的卡图 |
| 15894–16078 | 成品出手，底牌卡号公开为史书守护者，第一半指向伦萨克大王 | 场上显示「史书守护者 · 伦萨克大王」，实际卡文为「突袭。每当本随从攻击时，获得嘲讽和圣盾。」 |

150 份归档中定位到 35 次有拼装目标的四选一，来自 11 个来源卡号。其中 18 局的 25 次能在对手手牌里查到成品并核实所选组件，覆盖 10 个来源，显示的 25 个组件卡号全部与日志一致。其余 10 次不计入对手手牌验收。更换成品实体号、选择另一个未公开的实体、抹去组件卡号、换掉创建者，均不会继续指认伦萨克大王。把组件的空槽换到另一半则会正确显示「替换后半段」。桌面前端在两个分辨率下，从手牌行和牌背均解码出 256×388 的中文伦萨克大王牌面。

最终桌面包的启动回执为 `review-boon-assembly-final-startup.txt`。本次核心回归通过 729 项、忽略 1 项，接口往返通过 15 项，规则数据检查通过 4 项。首轮发现新增的动态费用规则被写进自动生成段，重生成会有丢失风险，已迁入手写段并按卡号锁定。另将玩家效果的集中回归更新到 164 条，逐条验证叠加、控制方变化、离场和回滚，同时核对主谋和奔踏的悬停入口仍指向本方有效实体。本节来源不增加 345 张清单的直接对局计数。

## 11 月 18 日工作树审查

对这次交付重新盘点，工作树相对 HEAD 有 282 个已跟踪文件变更、22 个新增未跟踪文件。覆盖 304 个路径的检查包括文件指纹、冲突标记、16 个变更 JSON 文件的解析，以及中英文各 2,491 条翻译键和具名占位符的一致性。未发现冲突标记、无法解析的 JSON 或两种语言之间的键和占位符差异。每项功能的行为核验和未结事项见下表。

同一工作树的核心回归通过 726 项，渲染接口契约通过 15 项。桌面应用的 1,058 项中，首轮通过 1,038 项、忽略 3 项、失败 17 项。首轮日志含 Windows 套接字错误 10013；在允许本机回环与临时目录操作的环境下，仅重跑这 17 项，全部通过。

### 发掘宝藏、传说邀请函和癫狂元素的费用

Firestone 主包 514381–514425 行以费用表一次登记四张宝藏。愚人艾泽里特、大块艾泽里特、艾泽里特晶石分别发现 2、3、5 费牌，获选牌入手变为 0 费。艾泽里特牛发现两个 8 费随从并直接召唤。另在 523221–523235 行找到传说邀请函的外职业传说随从池，随包简中卡文规定获选随从变为 0 费。这四种入手法术已有牌库筛选，旧版遗漏了对手手牌入口。新版把本次出牌和选中手牌的实体对应后显示候选与费用。邀请函对牌面费用没有限制。

| 地下竞技场归档 36e6863a | 生成者 → 手牌 | 后来揭示 | 两端候选 |
| --- | --- | --- | --- |
| 愚人艾泽里特 | 139 → 146，第 12330 行确认 | 第 13392 行，交际鱼人，牌面 2 费 | 各 73 张 |
| 大块艾泽里特 | 149 → 153，第 12777 行确认 | 第 12865 行，F3TCH3R 寻回机，牌面 3 费 | 各 80 张 |

第 13438 和 12909 行还分别把同一种零费附魔绑定到实体 146 和 153。两次发现的选中牌和四张公开的未选牌都在两端的原始候选中。1920×1080、1366×768 两种视口均核对了对手手牌行和牌背上的牌面费用、生成时费用。展开后两组分别为 2 张未选项和 73 或 80 张完整候选。将来源换成另一实体后推算撤销。另向实体 146 注入公开的 4 费，显示的当前费用变为 4，生成时费用仍为 0。

将这五张牌按 11 个施法职业及标准、狂野、普通竞技场、地下竞技场分别运行，共 220 组。两个竞技场使用固定轮换。四张入手法术的 176 组候选按牌名全部一致。按卡号比对仍有同名不同版本的差异。艾泽里特牛的 44 组中有 15 组出现牌名差异，Firestone 多列了巨型随从。HearthMate 保留直召巨型的排除规则。150 份压缩归档里未找到晶石、邀请函或艾泽里特牛的精确卡号。[暴雪对艾泽里特牛直召巨型的修正](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446/1)

癫狂元素使用这一局结算时的攻值决定发现的是几费法术，免费效果只持续当回合。18 次对手出牌均在入手期间核对了费用。其中 17 次在出牌结算结束时仍在手，一次在第 13210 行入手后于第 13227 行回到暂存区。三次 5 攻产物均显示牌面 5 费和当回合 0 费。在第一份归档同一手牌上单独推进到下一回合，零费推算撤销，仍可查看发现时的 5 费。该跨回合案例为受控输入。交际鱼人那次上场后没有观察到它再生成鱼人，未增加 345 项的直接覆盖数。

标准天梯归档 `73a8fe01` 的第 11561 行记录癫狂元素（30）的攻击力变为 9。第 11600–11602 行只有两个选项：生命绽放（165）和穆拉丁的奋战（166）。玩家选中后者，前者进墓地，后者进手牌并在第 11794 行降到 0 费。旧版要求提供三个选项，这局漏记了生命绽放。修复后，发布版在第 11797 行记录一次未选的生命绽放，关联到同次发现入手的 166。原局是使用者视角；对手手牌详情只能使用其日志实际公开的牌面。只提供一个选项、错误的创建者或选中实体时，定向检验均没有多出一张未选牌。

另在两种视口分别核对传说邀请函及 5 攻癫狂元素的手牌行和棋盘标记。后者可以查看 37 个候选；在受控的下一回合，两处都只保留发现时的 5 费，当前费用栏留空。

本轮文件复核覆盖 304 个变更路径。16 个变更 JSON 解析成功，中英文各 2,492 个键，键集和具名占位符一致。新增了同名不同生成者和后续公开改费两种情况的持续回归覆盖。核心 728 项通过、1 项忽略，契约 15 项通过。

### 对手实际没选的牌

标准天梯的「命源」会连续发现两次随从。在归档 `a8288478` 第 36034 行，第一次选中手牌实体 333，另外两项是永恒龙士兵和纳拉雷克斯，龙群先锋。第 36193 行第二次选中实体 335，另外两项是火羽凤凰和聚积旋风。这两张手牌的身份一直没有公开。旧版查看任一张时只给出同一个生成池。新版在各自手牌的预览中增加「命源：这次没选的牌」，用两张完整卡图显示对应选项。选择发起者取自当次选择记录，保留原有的生成者和抽牌来源。

解析器核对选择编号、玩家、互不重复的选项实体、实际选中的实体，以及该实体随后在同一结算内从暂存区或牌库入手的记录。未选项还要有同一来源和公开卡面。宿主保留这次手牌停留期间的结果。四种对照分别换掉玩家、选中实体、选择数量或创建者，命源第一张手牌的预览均撤掉该组，第二张仍可查看自己的两张。错号、未揭示的选项，以及原本就在手里的另一张牌均有定向检查。

用同一对手原局对照短选项，只从命源第二次的选项列表中移除实体 337，保留之后的公开及入手事件。发布版的第一张手牌仍列原先两张未选牌，第二张只列实体 336 火羽凤凰。即便后来公开了 337 的牌名，系统也不会把它补进这次选择。两张入手牌的身份均保持未知。这个二选一场景是受控改动；真实二选一见上文癫狂元素 9 攻的原始记录。

| 已构建悬浮窗中的场景 | 对手手牌 | 未选牌预览 |
| --- | --- | --- |
| 标准天梯「命源」第一次、第二次 | 333、335 | 两个独立分组，见上文 |
| 标准天梯「诡计法杖」 | 149 | 蜘蛛骑手、森林之王塞纳留斯 |
| 狂野休闲「冰霜打击」 | 98 | 霜鳞海妖、解冻 |
| 地下竞技场「愚人艾泽里特」 | 146 | 贪婪的伴侣、红鳃锋颚战士 |

从 150 份归档中找到 51 份包含这类对手手牌，共 97 次、32 个来源。标准天梯 90 次，标准休闲 1 次，狂野休闲 2 次，地下竞技场 4 次。97 次的选中实体和 194 个未选卡号均与独立读取的选择记录、公开卡面吻合。17 次手牌投影没有生成者牌名，仍能利用当次选择记录显示来源。上表五个场景在 1920×1080 和 1366×768 都打开了正确分组，10 张中文卡图在两个视口均实际解码。普通竞技场和本版真人同屏尚待验收。

另将五张来源卡在对应局面的实际候选与 Firestone 原函数比较。六次选择公开的 12 张未选牌都在两端候选里。共生术均为 19 张，赤红汲取均为 40 张，诡计法杖均为 93 张。命源在本局有 323 张候选，Firestone 为 324 张，多出的克苏恩的子嗣带有随包 CardDefs 补充标志 `DONT_PICK_FROM_SUBSETS`。狂野冰霜打击在两端分别有 47 和 49 个卡号，牌名相同；Firestone 另列死亡寒冰和髓骨使御者的阿尔萨斯之路版本。当前逐卡直接结果仍为 74/345；本节记录公开的未选项，未识别的中选卡继续留待取证。

### 对手在揭牌前选中的黑暗之赐

标准天梯归档 `38457109` 第 7266 行，黑暗之赐代理结算完毕。前卫园艺生成的实体 155 此时仍是暗牌。新版的对手手牌列表与牌背均显示「已选的黑暗之赐 · 短小利爪」，并给出减 2 费、减 2 攻的卡文。打开卡牌预览，第一组是已确认的 1 张赐福，第二组是 59 张可能的亡语随从。第 7394 行才揭示宿主是幻影绿翼龙。两种窗口尺寸（1920×1080、1366×768）均核对了牌背和侧栏的预览、相邻手牌、离手后移除，以及目标不符时的显示。

首次扫描 150 份压缩归档找到 42 组显式配对，覆盖 10 种赐福。逐行回放含这些配对的 35 份完整归档，42 组均找到效果结算。解析器同时核对效果法术的创建者、该法术实际执行的 POWER 块、效果目标和父块最后指向的实体。按对手的结算记录计，有 37 条当时已在手里，另 5 条先回到牌库顶，直到原实体被抽回手才显示赐福。同一份回放内可能再次出现同一实体的结算，因此数字按记录计。错连目标、错连创建者、未执行的效果及变形后旧赐福均未出现在该手牌上；重复的链接只产生一项。新样本补足了前卫园艺的效果归属；345 个来源的直接覆盖仍为 74 个。本项有标准天梯归档和打包悬浮层的浏览器回执，狂野、竞技场以及游戏同屏尚待验收。

标准归档 `ac629e27` 第 6088 行直接指明黑暗的龙骑士（实体 41）是实体 110 的来源。第 6094 行它回到牌库，第 7530 行从牌库抽回。两个分辨率中均可展开「甜美梦境」和 52 张龙牌候选。该局至结束都没有公开实体 110 的卡名。`b661bbb0` 第 21824 行抽回的实体 64 也能显示甜美梦境，其手牌没有可确认的创建者，预览只列已选赐福。

### 对手手牌离场时机、公开费用和前卫园艺

11 月 5 日的两张阿扎达斯之锤（实体 175、265）在对手手里已公开卡名，储存法术的费用仍未知。原版手牌列表留空，牌背却显示 0。两处现在均留空。暗牌有明确费用时可以单独显示费用，未知卡名仍显示「身份未确认」。Firestone 主包 311437–311443 行分别读取实际费用与基准费用，311776–311783 行另处理减费提示。

回放本机 150 份压缩日志，100 份有实体描述中卡号空白且标为手牌的费用变更。去掉重复的 PowerTaskList 输出后，共 368 条 GameState 记录。旧版把其中 311 条投影为身份和生成费用均未知的对手手牌，全部发生在该实体自己的出牌结算内。230 条在新版中已从手牌移除；其余 81 条在该行仍属手牌，均显示已公开费用，含明确的 0 费 6 条。这些数字按日志行计数。原版接到手牌进入场上的记录时，只对我方立即更新列表，对方需要等到整个出牌结算结束。现在双方都在实际离手时更新，出牌历史仍在原结算时点登记。

在 `6e02940c` 中，实体 16 出牌前是 6 张手牌中的一张，第 9536 行已进入场上。第 9590 行的 2 费属于离手后的结算，届时列表和牌背均只剩 5 张。在 `d23454af` 中，实体 131 第 7934 行先公开 0 费，第 7942 行才进入奥秘区。两例均核对了先后顺序。1920×1080 和 1366×768 的浏览器实测还验证了两张锤子的费用为空、暗牌 0 费和 2 费的显示以及实体 16 的离手。

标准天梯归档 `38457109` 中，潜行者打出的前卫园艺（实体 148）在第 7226 行被记为未知手牌 155 的创建者，第 7227 行该牌入手。揭示前，双方的 59 个亡语随从候选卡号完全相同。第 7394 行揭示了其中的幻影绿翼龙，第 7800 行已能在前卫园艺的已生成卡牌中查到它。这次补上一个共用来源的直接结果，当前为 **74/345**，剩余 **271**。完整公开三选一仍为 113 批。第 7229–7233 行另公开了「短小利爪」及其目标实体，旧版手牌提示在第 7378 行尚未显示该赐福；修复和验证见上节。

### 对手手牌的旧版生成来源与生成时属性

盛气凌人（`CFM_940`）、卡雷苟斯（`DAL_609`）、炽焰祈咒（`GIL_836`）和可疑的侍应（`REV_002`）有卡库筛选，原版卡号漏在对手暗手牌入口外。已逐对比过简中卡文、职业、类型、费用和生效的筛选规则，接回四个原版。狂野战士场景下依次有 207 个嘲讽随从、170 个法术、838 个战吼随从和 326 个传说随从。前三组与对应 Firestone 来源的候选牌名一致。可疑的侍应在 Firestone 多出一张带禁止普通随机生成标签的乐队经理精英牛头人酋长。

对手使用超值惊喜后，确认由这次结算生成的手牌显示生成时 7/7。盛气凌人显示 +1/+2，黑暗曙光显示 +2/+2。邪魔修音压轴的 +1/+2、黑暗符文消耗残骸的武器 +1/+1、尼斐塞特武器匠连击的武器 +2 攻，均须在该手牌实体见到相应附魔才显示。后两项使用攻击力和耐久度。若来源实体冲突则撤掉推算；知道加成仍可保留未知卡名。卡洛夫的 1 费 1/1 另用 11 月 1 日原日志回放，三张生成牌均有标记，两张后来公开了身份。

以战士为生成方，对 14 个卡号分别走标准、狂野、普通竞技场和地下竞技场的生产解析、查询和手牌投影，共 56 组。两种竞技场使用固定候选基线。对手手牌列表与场上手牌标记在 1920×1080、1366×768 两种浏览器视口均核对了六种属性提示与信任背摔的未知情况。扫描本机 150 份压缩回放，未找到所查 12 个精确卡号的直接出牌、选项来源或创建记录。这批没有新增 345 个来源的直接实战覆盖。信任背摔还缺同一次结算两张手牌各自获得多少属性的日志。

### 竞技场英雄技能胜率、费用与准备界面的轮次

Firestone 在主包第 100274–100337 行按英雄技能汇总各职业的总胜场和总场次，第 319101–319115 行在选技能时使用这份统计。HearthMate 之前只查所选职业下的技能卡号。现在选牌舞台、独立列表和主窗都能查看全职业胜率，当前职业的组合胜率和推荐仍取各自的样本。三项候选的费用从卡库读取。

用本机普通竞技场的 33 行、地下竞技场的 86 行云缓存运行原版汇总函数，两种模式各 11 个有样本的技能均与 HearthMate 的场次、胜率相符。以地下竞技场的次级治疗术为例，全职业有 123,522 场，胜率 54.53%；战士配这个技能只有 13 场，胜 5 场。两个数字在界面分行显示。牧师皮肤技能 `HERO_09dbp` 可以使用同费用、同名的基础技能统计。升级的治疗术 `HERO_09bp2` 没有自己的样本，选牌时不显示技能胜率，准备界面的套牌影响改用明确标注的职业基准。已逐项核对准备界面用的基准和提示文字。卡库 256589 中符合基础技能皮肤条件的 66 张，与 Firestone 卡库各自的基础技能逐张核过费用和去排版后的卡文。次级治疗术和它的皮肤恢复 2 点生命，升级的治疗术恢复 4 点。

修复了准备信号晚于快照落盘时可能选错轮次的问题。11 月 13 日 14:35 会话的 Arena.log 共 53 行，包含同一副牌的两次 24 张快照。在隔离数据中预置另一轮进行中的牌组，分别连续回放和每个事件后强制冲刷，两种方式都恢复 `draft:9536685330`，逐卡数量完全一致。无键快照、空快照、切换日志会话后的旧信号都不能重新启用旧轮次。换日志会话也会丢弃上一会话未选的三张候选。该日志记录的是准备界面，英雄技能三选一的界面核对使用缓存与构造选项。

工作区和独立前端工程的全部编译目标均通过检查。全目标检查发现契约样本缺少新增的全职业统计字段，已补入并按项目生成器更新夹具，差异仅为该字段。15 项契约回归通过。竞技场模块回归 90 项通过，随后针对拆分同名牌、切换会话时清理旧候选的回归通过。本批没有新增 345 张来源卡的实战证据。

### 未绑定牌表时，已知库牌也能参与协同高亮

之前手牌的反向协同只遍历手牌、场上随从和完整牌表。部分正向规则也只查完整牌表，另一些则把已公开的同名副本合成一个目标。现在未绑定牌表且牌库计数可信时，按日志已经确认的每个实体单独给出描边。手牌反查到仍在库中的搭配牌时用虚线，抽走后移除该实体的库内描边。同名副本可以各自离开牌库。对手已公开的库牌同样能在跨阵营规则下逐张定位。

Firestone 的亡者复生选择器在第 94085–94086 行；第 525972–525975 行按本局已死亡随从另算可获取的牌。库内随从的虚线只提示之后可能形成配合。

用下表 9 月 24 日的狂野牧师原日志，在第 146140、151140 行分别悬停手牌里的亡者复生。两个时点都只给已知库牌中的裂魂者阿扎莉娜（实体 21）画虚线，表示未来可配合的随从。第一帧里同在已知牌库的孤胆游侠雷诺是英雄牌，没有描边。两帧都在 1920×1080 和 1366×768 的构建界面上核了卡号、实体、线型及手牌实际费用。两端同屏仍待实机记录。

52 项协同高亮回归通过。

### 四个来源的狂野天梯实录

9 月 24 日和 10 月 7 日的两份游戏原日志记录了四次完整发现和一次随机获取。结算方均为牧师，游戏版本为 253216。将这些原始事件回放到 HearthMate，再用 Firestone 19.3.2 的狂野牧师池核对，四次发现的十二个选项均按原卡号命中。下表行号取自对应日期的 Power.log。

| 来源 | 实际结算 | 原日志位置 |
| --- | --- | --- |
| 自然研习 `SCH_333` | 牧师发现法术，选中圣水。减费适用于下一张法术。 | 9 月 24 日，来源实体 80，第 98640–98644 行列出选项，98798 行圣水进入手牌。 |
| 详尽笔记 `GDB_844` | 两次分别选中血虫和超巨摩天龙。重新读取这一局后，记牌器手牌数据分别显示血虫从 5 费降到 3 费、超巨摩天龙从 11 费降到 9 费，两张的创建者都是详尽笔记。 | 9 月 24 日，来源实体 208、30，第 145992、151070 行列齐选项，第 146124、151124 行公开实际费用。 |
| 龙族研习 `SCH_233` | 发现龙牌，选中团本首领奥妮克希亚。减费适用于下一张龙牌。同一日志中对手另一次使用只看得见暗牌，对手手牌和已使用行返回相同的 125 张候选。 | 10 月 7 日，来源实体 178，第 11232–11236 行列出选项，11342 行入手。对手另一次使用见第 4724、4768 行。 |
| 生命缚誓者的礼物 `TTN_955` | 此次抉择选择随机获取两张自然法术。丛林之魂和突变分别入手，两张均在两端候选中。 | 9 月 24 日，来源实体 81，第 100032、100050 行分别记录实体 164、165 入手。 |

9 月 24 日第 106011 行还有一次口琴独演者的亡语触发。它此前得到丛林之魂的附魔，死亡后召唤树人。核对创建者、附魔与触发顺序后，统计时排除了这棵树人。它不能用来判断口琴独演者的奥秘候选。

本次历史狂野归档复核后，逐卡清单有 **73/345** 个来源取得直接对局证据，余 272 个。完整公开三选一共 113 批，覆盖 20 个来源。56 个来源在至少一种固定输入下有候选差集。上述两局补的是历史狂野数据，普通竞技场、地下竞技场和当前客户端的同屏验收进度维持原记录。

### 威能恐魔与灼拳智者的手牌悬浮

Firestone 的两条卡牌选择器位于 525716、527308 行，按神圣、冰霜、奥术、暗影、自然、火焰、邪能区分手牌与牌库里的法术。70162 和 78559 行还有独立的记录逻辑，保存该随从在手时各派系打出的第一张法术。战吼只要求两个派系，记录会继续到第三个乃至第七个。此前 HearthMate 只有前向选牌，无法显示具体打过的法术，也不能从手牌里的法术反查这两张随从。

现在双方按实体记录持有期间的出牌。在手牌上悬浮可看各派系第一张法术的卡图。威能恐魔满两个派系时提示召唤自身复制，灼拳智者提示对所有敌人造成 4 点伤害。少于两种时只报告已观察到的派系数。同名实体、不同控制者独立，洗回重抽重新记录。两张随从、卡瑞斯和顶流主唱的派系描边已接入；顶流主唱的减费看手里的各派系法术，不累计打出历史。威能恐魔与灼拳智者在手时，重复派系及已达到战吼条件后的搭配使用虚线。

实际执行 Firestone 的原始去重回调，对每个派系输入两张牌，七个派系各保留第一张。再把火球术、火球术、寒冰箭、奥术智慧依次送入原版及本地桌面宿主，两张随从八次比较的卡号和顺序相同。两种窗口尺寸验证了提示、卡图组数量和火焰、冰霜的实际描边颜色、线型，以及洗回重抽后清零。

另用同一实体依次打出七个派系，宿主回包中的法术卡号在每一步都和原版的记录一致。在 1920×1080 和 1366×768 下，实装悬浮层的历史卡面从一张逐步增至七张，七种描边的实际颜色各不相同。

早期盘点的 150 份归档和 12 份原始日志里，灼拳智者出现在两份归档及对应的两份原日志中，分别见直接上场和选择候选。该次盘点尚未串起持有期与两种派系的出牌。

#### 学派实盘与原生就绪标签

`254477` 预发行乱斗原始 XML 确认，玩家 2 的灼拳智者 `BE_303` 实体 51 已在手牌。该玩家先打出投身战争 `BE_142`（神圣），再打出烈焰震击 `BE_302`（火焰）。5488 行在烈焰震击同一次结算内报告实体 51 的数字标签 `386=1`，即 `POWERED_UP=1`。该实体随后打出，5621 行报告 `386=0`，战吼向对手英雄及四个敌方随从各发出 4 点伤害。该局保留 `GT_TAVERNBRAWL` 与 `FT_WILD` 原字段。 [原始 XML](../target/firestone-public-game-logs/hsr-MiXTAm9XqZSPm4dZpMCNoX.xml) · [实体、时序和版本回执](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/observations.json)

Kubu 的标准原片在 1:12:00 留威能恐魔 `BE_171`，1:12:47 打出炽焰祈咒 `CORE_GIL_836`（火焰）。随后时间之沙 `TIME_EVENT_999` 选到暗影之舞 `BE_071`，1:13:46 又抽到一张灼拳智者。1:13:47 后依次可见暗影之舞结算、幸运币与威能恐魔战吼，1:13:51 同侧已有两只 4/5 威能恐魔。时间之沙与幸运币都没有派系，后抽到的智者也没有经历较早的火焰法术。这局早于 37.2 上线公告，确切构建和威能恐魔的原生标签仍待日志确认。同一直播稍后 2:53:30 出现当期亚煞极活动，作为另一段标准对局的版本线索。 [标准留牌](https://www.twitch.tv/videos/2946231779?t=1h12m0s) · [暗影结算和复制](https://www.twitch.tv/videos/2946231779?t=1h13m46s) · [活动与标准入口](https://www.twitch.tv/videos/2946231779?t=2h53m30s)

HearthMate 现可在只收到原生就绪标签时确认这一张灼拳智者已满足战吼条件，详情中的法术仍只列实际观察到的牌。就绪后两个方向的协同都改用已有虚线样式。实体离手或换控制方时按现有流程清除缓存。同一份 `254477` 乱斗原件在 `258741` 双语卡库生产回放均读回这两张法术及就绪，另有 16 组标准、狂野、普通及地下双方受控回放。断线重连回归确认手牌实体定义自带 `POWERED_UP=1` 时可恢复就绪，同名副本和历史法术各按实见记录。共享源码重编后高亮 80 项全部通过。现版原局与威能恐魔的确切就绪标签继续待证。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/before.log) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/production-latest.json) · [含断线重连的回归](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/highlights-recompile-1055.log)

Kubu 同一录像的后段在 2:53:30 可见当期亚煞极活动和标准入口。接着萨满对战士，2:55:36 本方手牌出现灼拳智者，2:57:24 仍在手中，2:57:36 本方败北。该段确认当期标准对局持有这张牌，构建号、两派系与该次战吼仍缺直接证据。 [活动与入口](https://www.twitch.tv/videos/2946231779?t=2h53m30s) · [手牌及同局结尾](https://www.twitch.tv/videos/2946231779?t=2h55m36s)

### 青玉守卫的两张生成牌与手牌反向协同

青玉守卫（`JAIL_474`）生成两张八费随从。现在分别在随从进入对手手牌时记下施法者已实际花两点法力打出的牌数。如果青玉守卫自身支付了两点，也计入一次。其他付款方式不计，最低减到零费。两张牌不会因后来又打出两费牌而继续降费。日志随后给出实体的实际费用时，手牌行采用新值，悬浮仍能看到生成时费用。来源证据冲突时撤回推算。

Firestone 19.3.2 的原函数在标准、狂野、普通竞技场和地下竞技场基线分别给出 42、179、32、32 种随从。桌面宿主的标准候选与原版 42 个卡号相同。在真实对局开头追加受控结算，两张牌均显示五费。其一随后公开为一费，另一张的来源冲突后撤掉费用提示。在 1920×1080、1366×768 都读到了对应数字和中文提示。当时检查的 150 份归档和 12 份原始日志均未检出该来源。后来取得的标准原局确认两张实际产物及费用。[原局和已打开的详情面板](#对手生成的手牌在什么时候显示费用和牌名)

对 127 个卡牌服务运行 Firestone 的反向选择器，发现 48 项有匹配样例且本地规则没有开启通用手牌反查。原版在 `main.js` 91689 行调用它的入口是竞技场选秀。这个数字包含牌库抽取、专用规则、墓地和场面条件，不能当作缺了 48 个对战功能。其中保留修复前规则和命中的卡号。

本次为其中九张接上对战手牌反查，包括恩佐斯的密探、黑市拍卖师、黑市监管者、加乐宫恶棍、顶流主唱、耐普图隆（潮汐之王）、释放野兽、不可知者和游荡巡逻者。另外按卡文补了幸运币对黑掌的链镖和艾雅（玉莲帮主）的反查。黑市拍卖师、黑市监管者、加乐宫恶棍和游荡巡逻者在我方场上持续生效时也能从手牌点亮，排除对手、休眠、濒死和沉默的实体。战吼已经结算的随从不会因为这一项仍在场上发亮。例如，悬浮连击法术可关联游荡巡逻者，只有连击随从才额外关联不可知者。127 项清单中原先直接显示规则 JSON 的 89 行均已改为中文条件，保留各行的验证状态。

标准归档 `90177dc5` 第 25007 行创建对手的黑市拍卖师（实体 235），第 25499 行我方打出台风（实体 151）。取出牌前的原始前缀查询这张台风，没有点亮对手。随后在同一局面添加我方拍卖师 9900，只有我方入场序的这行点亮。将它沉默后描边撤销。后两步为受控输入。

程序 SHA-256 为 `2E3C907A983070DA04972097F523466C1A53F2607777F1B3D2443350BF52617C`。两费付款组 26 项、协同高亮组 50 项通过。全库回放与仓库基准分别有 72/333 份事件、155/336 份界面差异。逐文件比较，这 72 份事件与上次事件留档完全一致，155 份界面和 6 份战绩与上一桌面版本完全一致。基准未改动。

### 英雄技能原地变形与替换牌库后的记牌

11 月 1 日的原始对局 `Hearthstone_2026_11_01_11_38_16/Power.log` 第 118117 行，对手场上的实体 199 从雷诺的手枪（`WW_0700p`）变为冰霜枪弹（`WW_0700p2`）。英雄技能此前只在进出场时登记。把同一批日志停在变形前、变形后和离场后，修复前的详情查询依次接受旧技能、旧技能、均不接受。修复后依次接受旧技能、新技能、均不接受。三处查询都验证了控制方。

弃明投暗和愚人套牌现在等待施法结算，再对使用方的牌库重新判断。遭反制时保留模型。若牌库张数和已知牌能证明每张牌都不受影响，也保留模型。前者排除含术士的双职业牌，后者排除随从等非法术牌。另修了对手成功打出伊莉达等改变牌库的随从后，对手的原始牌表仍算可靠的问题。受控样本经过实际日志解析器，涵盖双方成功施法、反制、剩余牌豁免、英雄技能接替和同一实体换牌后读取新手牌费用 1、新牌库费用 0。该费用来自场景中的公开标签。

手写的奔踏附魔（`UNG_916e`）和弃明投暗候选已移至生成器会保留的手写区。现在登记检查同时核对这两个卡号的位置。150 份归档和 12 份原始日志中均未找到末尾 `CardID=` 为空的 `CHANGE_ENTITY` 或 `TRANSFORMING_ENTITY` 游戏状态记录。弃明投暗本体实际替换了哪种技能、隐藏身份如何变化、减费通过什么标签公开，仍见 [待修复问题](../bug.md)。

两个窗口启动通过。追踪核心 725 项、桌面宿主 1,055 项、协同与实体详情 48 项通过。宿主中有 17 项首次受回环套接字和目录链接权限影响，单独重跑全部通过。336 份界面基准有 181 份匹配，另 155 份的界面输出及 6 份战绩输出与上一批留档逐字节相同。在逐卡表中把 42 行差集说明补写了卡牌中文名、卡号及哪一侧多出该候选。[345 个共用来源](firestone-shared-rule-checklist.md)

### 林地特使与龙眠净化者的中立牌变形

林地特使 `EDR_873` 只替换牌库里的中立牌，产物固定是德鲁伊牌。龙眠净化者 `DRG_062` 的替换目标相同，产物随使用方职业。此前两张牌一打出就让记牌器降级，即使有完整的实测牌库张数，剩余牌也都属于职业。现在双方共用牌库替换判定。每一张剩余牌及其数量都能核实，且都属于职业时，保留可靠牌表。带中立兼容字段的双职业牌仍按职业牌处理。剩余牌有中立牌、职业未知或未能对齐张数时，牌表继续降级。真正变形的实体仍按当次日志更新。 [暴雪林地特使卡面](https://hearthstone.blizzard.com/en-gb/cards/116495-envoy-of-the-glade/) · [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-generation-inventory/neutral-transform-before.log) · [修后回归](../target/codex-firestone-continuation/actual-evidence/dec3-generation-inventory/neutral-transform-after.log)

2025 年 11 月 29 日天梯术士录像在 2:52 实付 4 费打出金色 3/6 林地特使，3:08–3:09 从己方牌库抽到 3 费远足步道 `VAC_517`，3:21 打出蒸汽清洁器后在 3:24 销毁牌库里的另一张远足步道。画面未给出数字构建号或可确认的标准、狂野入口。同期客户端 `231191` 与 `258741` 的三张相关牌面逐字段一致。远足步道的系列已退出 37.2 标准，现版林地特使候选只在狂野和两种竞技场查询里包含它。 [玩家原片](https://www.bilibili.com/video/BV1BPUZB1EUV/?t=170) · [当时的服务端热修](https://us.forums.blizzard.com/en/hearthstone/t/3403-hotfix-patch/154571) · [牌面和画面回执](../target/codex-firestone-continuation/actual-evidence/dec3-generation-inventory/historical-observation.json)

258741 中英文生产详情覆盖 11 职业、双方和四种模式共 176 组。按已有起始牌库资格，标准为 93 或 94 张，狂野为 437、438 或 446 张，普通与地下竞技场各为 82 张。再用 24 组原始日志格式验证对手变形，创建者一致时暗牌保留来源与候选，公开打出后可回查实际产物。只有显示标记、创建者冲突或另一个普通抽牌实体时，均无该来源的实际产物。当前竞技场两项为受控赛季候选查询，远足步道的录像属于历史环境。37.2 具名原局仍待补录。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-generation-inventory/envoy-production.json)

`hm-core` 和 `hm-golden` 全量通过 1,694 项，另有 5 项沿用原忽略标记，严格 Clippy 通过。林地特使加入巨型规则守卫已有的牌库变形例外，候选继续按对局内替换计算。 [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-generation-inventory/core-golden.log) · [Clippy 回执](../target/codex-firestone-continuation/actual-evidence/dec3-generation-inventory/core-golden-clippy.log)

### 暗金教主谋和歌唱明星卡瑞斯

主谋与卡瑞斯接入时，127 条卡牌服务登记中 125 条找到对应实现，奥迪尔隔离区与弃明投暗仍有部分功能待补。另有一张 345 个共用生成来源的清单，逐项记录候选差集和直接对局证据。

主谋的战吼影响此后召唤的卧底小鬼。敌方抽到其牌库里的小鬼时，会为我方召唤；已经站在场上的小鬼不会因为现在打出主谋而补加属性。Firestone 第 522902–522905 行识别双方手牌、牌库、场上的特定小鬼，并登记战吼效果。HearthMate 给受益方手牌、另一方牌库主要描边，其他相关小鬼次要描边。只有见到相应控制方的 `CAP_406e` 才显示效果已生效。宿主投影覆盖了两侧手牌和场上实体，两个分辨率的悬浮层实查了效果行、双方手牌颜色和中文说明。

卡瑞斯持有期间打出两种不同派系的法术才会变形。同一法术结算中刚抽到的卡瑞斯，也不能把这张法术算作持有期间打出。现在按出牌开始时仍在手的实体登记，分开记录同名副本及双方玩家，换手、变形、离手后清除。只有确认的派系会缩小候选；重连缺少连续持有证据时保留可能形态。重复派系只给次要描边。已实际执行 Firestone 第 516761–516821 行的原函数。用英文卡面核对全部 21 个形态和两种出牌顺序，42 组结果一致；将简中卡面直接传给原函数时，英文词串无法匹配，首张火焰法术返回零个形态。HearthMate 依据独立形态卡号，中文环境会显示六个含火焰的形态。

受控标准场景中，第一张卡瑞斯随火焰、冰霜从 21 种缩至 6 种，再缩至冰火形态 `VAC_449t6`。此间新入手的第二张仍从 21 种开始。对方施法只更新对方那份，洗回重抽的一份回到 21 种。1920×1080 和 1366×768 的构建界面都核对了候选张数及新旧派系描边。主谋和卡瑞斯这两组均为受控场景。345 个共用来源的直接对局证据仍为 69 个。合并本批修正后，155 份界面投影差异及 6 份战绩输出与上一批实际产物逐字节一致。

配套规则及中英文字典位于程序目录。新构建的 Windows 程序启动回执为 `review-constructed-startup.txt`。协同和玩家效果共 49 项检查通过。既有界面基准差异中，122 份涉及新增的我方手牌字段，15 份涉及战棋池等级数，12 份涉及原先为空的卡组投影。它们可能出现在同一份样本中。这些差异仍需逐项核定。

### 卧底小鬼的洗入与跨方召唤

Firestone 19.5.8 对暗金教密谋者 `CAP_400`、跟随证据 `CAP_402` 和强力裁决 `CAP_404` 均关联卧底小鬼 `CAP_400t2t`。HearthMate 按公开的创建者、出牌次序和牌库实体记录洗入结果。抽到时生成的新随从要带原小鬼的创建关系，并出现在另一方。对手已用牌分别列出本次洗入、较早洗入、亡语等触发结果和之后的召唤。同一卡号的多个实体各记一次。跟随证据的附魔只有在身份和原法术都可确认时才归到原法术。强力裁决的 `CAP_404e` 显示在受影响玩家一侧，游戏报告的费用仍由实际标签提供，附魔离场后效果行消失。

构建 255790 的狂野原局中，强力裁决实体 42 为另一方牌库写入实体 105、106，第 130265、130309 行可复核。牌库持有方抽到它们后，第 133028、133248 行出现抽到时召唤，另一方的新随从分别为 129、132。标准原局的第 287041、287085 行，实体 33 确实洗入两张。标准另一局第 691581 行确认跟随证据实体 571 洗入一张，手牌内附魔的具体目标保持未知。双语原局回放在对应已用牌查到 2、2、1 张洗入，狂野回放在抽前查到 0 个后续召唤，抽后查到 2 个。 [原局回放](../target/coordination/overlay-removal/258741/imp-formants/archive.json)

本批先核对 255790 与当前构建 37.2.0.258741 的相关本体、衍生牌和附魔，相关卡号、卡文、费用、身材和关键词均相同。受控回放使用 258741 随包卡库，覆盖标准、狂野、普通竞技场和地下竞技场的中英文八组，验证三种来源、公开的跟随证据附魔、洗入后跨方召唤和强力裁决附魔移除。37.2 原局的同类结算仍待记录。 [37.2 卡库](https://api.hearthstonejson.com/v1/258741/zhCN/cards.json) · [版本逐项核对](../target/coordination/overlay-removal/258741/imp-formants/version-receipt.json) · [四模式回放](../target/coordination/overlay-removal/258741/imp-formants/modes.json)

暴雪在 11 月 2 日确认强力裁决总把小鬼放在相同牌位属于游戏缺陷。11 月 25 日的玩家报告记下了六张牌时的固定顺序，但没有给出对局构建号。本批只用原始区移动和创建关系记录置入、召唤及归属。37.2 的牌库位置与分布等待同版原局核对。另检查 162 份本机日志和回放，未找到暗金教密谋者或跟随证据专属附魔的精确记录，两条路径由受控回放覆盖。 [暴雪已知问题回复](https://us.forums.blizzard.com/en/hearthstone/t/imp-formants-are-not-placed-into-the-enemy-deck-randomly/166616/6) · [11 月 25 日玩家报告](https://us.forums.blizzard.com/en/hearthstone/t/new-imp-formants-mechanic-put-instead-shuffle/168705) · [原局索引](../target/coordination/overlay-removal/258741/imp-formants/additional-archive-index.json)

跟随证据和强力裁决的对手已用牌详情采用“本次置入牌库”“此前置入牌库”，与现版牌面一致。没有牌位标签的实体保持位置未知。Gemini 4 Carbon (High) 经本机 Antigravity ACP 完成双语措辞咨询和差异审阅。核心及黄金回放 1,631 项通过，5 项按既有标记忽略。界面单测 913 项通过，Rust 核心与 WASM Clippy 均通过。 [审阅结果](../target/coordination/overlay-removal/258741/imp-formants/carbon-final-receipt.json) · [牌位回归](../target/coordination/overlay-removal/258741/imp-formants/placement-regression.log) · [界面单测](../target/coordination/overlay-removal/258741/imp-formants/ui-test.log)

### 奔踏效果行与弃明投暗的替换候选

“奔踏”每打出一张野兽，就在本回合内随机将一张野兽牌置入手牌。Firestone 第 529017–529029 行将法术和临时附魔登记为同一来源，只有施法方手牌与牌库中的野兽是触发伙伴。HearthMate 的效果行之前只保留法术卡号，丢了附魔实体，而且悬浮层只处理对手手牌候选的鼠标入口。现在效果行携带施法方和实体编号，鼠标经过时直接显示候选卡图并点亮同侧伙伴。附魔离场后该行消失，点击对手已用牌仍可查当时这张法术能生成什么。收到公开创建者时，暗牌显示“奔踏”来源。

用 256589 卡库实际调用原版选择器、生成池和猜牌函数。标准场景两端 143 个卡号相同，狂野场景 Firestone 549、HearthMate 521，按名称核对无差集。狂野版本差异的例子是女巫的学徒，Firestone 同时给出原版和核心版。桌面宿主的受控样本核对了效果进入和离场、生成暗牌的来源及对手历史行。1920×1080 和 1366×768 的实际界面代码均发出了带附魔实体的对手查询，标记对手的石牙野猪，移除效果后仍可从历史行展开卡图。150 份压缩回放和 12 份 Power.log 未发现公开的奔踏或其附魔。

“弃明投暗”的两部分已接入。悬停时点亮施法方手牌、牌库里将被替换的非术士牌，包含中立，排除术士及含术士的双职业。点击对手的已用法术可查看普通替换牌池。Firestone 第 515006–515018 行的两个池均排除英雄技能。当前标准场景两端 97 张，狂野分别 475、447 个卡号，按名称核对无差集。两种赛制下注入双方石牙野猪、火球术、纯术士法术及牧师／术士双职业法术，只有施法方手中的石牙野猪和火球术被点亮。实际替换英雄技能、实体变形和减费仍在 bug.md 跟踪。

2024 年 8 月 1 日发布的狂野录像中，MarkMcKz 在 1:04 打出弃明投暗，1:06 的生命分流变为 1 费。1:09 可以读到手中改出的 5 费击碎者克里丹（`BT_196`，原价 6），下一回合 1:20 从牌库抽到 0 费墓地污染者（`AV_308`，原价 1）。两张牌分别验证了手牌和牌库内的牌可被替换并减费。2026 年 3 月 4 日发布的另一局狂野录像中，2:09 与 2:15 的新手牌分别为 1 费痛苦女王（`GVG_018`，原价 2）和 5 费绝望哀歌（`ETC_082`，原价 6），英雄技能也显示 1 费。录像无法读出换牌前后的日志实体号及减费的具体标签。 [打出](https://www.youtube.com/watch?v=DRoV3PVvRso&t=64s) · [换后技能](https://www.youtube.com/watch?v=DRoV3PVvRso&t=66s) · [手牌](https://www.youtube.com/watch?v=DRoV3PVvRso&t=69s) · [牌库抽牌](https://www.youtube.com/watch?v=DRoV3PVvRso&t=80s) · [2026 年的第二局](https://www.youtube.com/watch?v=Tzl1pdtgtlk&t=129s)

暴雪 31.2 公告确认该牌可以换出术士地标。用 258741 中英文卡库及生产候选入口按 11 职业、四种赛制复跑，88 组按卡号对齐。术士查询在标准、狂野、普通和地下竞技场分别得到 97、447、81、81 张卡；均含当版合法地标。狂野涵盖上述四张具名产物。英雄技能仍由当前技能实体提供，普通候选池不列英雄技能。候选回执位于 `target/coordination/overlay-removal/258741/arena-current/announce-darkness/`。 [31.2 公告](https://news.blizzard.com/en-gb/article/24163459/31-2-patch-notes) · [34.6 卡牌费用调整](https://hearthstone.blizzard.com/en-us/news/24242740)

替换候选原先只有印刷费用。后端现在按牌面附上 1 点固定减费，并在收到可归属到该施法来源的暗牌后保留费用差。身份公开后按该卡牌面计算，收到游戏 `COST` 则采用实际值。受控回归验证了费用最少为 0、普通抽牌照用原价，以及新费用标签覆盖推算。用 258741 中英文生产卡库复跑四种赛制、11 职业的我方手牌和对手已用牌，共 176 组通过。两段录像里的四张狂野候选都附上正确的减费。258741 的 CardDefs 中 `VAC_941e` 已核对到 DBF `109460`，仍需原始对局确认它与原地改写的手牌、牌库和生命分流如何关联。 [生产回放](../target/coordination/overlay-removal/258741/arena-current/announce-darkness/dec2-production-discounts.log) · [对手手牌回归](../crates/hm-core/tests/d64_creator_parent.rs)

奔踏修复时，127 条卡牌服务登记中 123 条已找到对应实现，两条部分接入（奥迪尔隔离区、弃明投暗），两条待接（歌唱明星卡瑞斯、暗金教主谋）。该轮没有新增 345 个共用来源的直接对局样本。奔踏修复后的 155 份有差异的界面投影及 6 份战绩输出与上一轮实际产物逐字节一致。

### 奥迪尔隔离区的符文手牌与五费召唤池

把两端共有的 36,390 张随包卡逐一送入 Firestone 第 531379 行的原选择器，组合两种来源阵营、两种目标阵营、四个区域。582,240 次调用中，其返回值与按 HearthMate 卡库符文费用推导的优先分支一致，包括 35 张多符文牌。原函数在多个符文都符合时返回首个符合的分支，顺序为鲜血、冰霜、邪恶。它判断候选卡面上的符文，不查询地标实体的开启状态。

已接入符文牌的同侧手牌、牌库及我方手牌反查。经桌面查询和两个分辨率的界面核对，受控局面中凶煞降临、冷暗虚空、鲜血邪魔、萨恩诺斯巨兽四张手牌得到描边，场上的符文随从、无符文法术和对面同名手牌均未被这次我方悬停点亮。反向悬停冷暗虚空能标记地标。95 张五费随从的召唤候选仍有独立卡图区。此数只对应当时的卡库、模式和局面。

暴雪开发者确认地标锁定时可以入场。每张地标从自己入场后开始累计牌面的鲜血、冰霜、邪恶符文，一张多符文牌可以满足多项。第二张地标本身可以替第一张满足符文。凑齐后保持解锁，使用后照常进入两回合冷却。 [暴雪开发者答复](https://www.reddit.com/r/hearthstone/comments/1whw4cv/comment/paez8zr/) · [官方卡面](https://hearthstone.blizzard.com/en-gb/cards/131126/)

北京时间 10 月 21 日 Dmoney 的上线直播中，5:11:26 选择标准模式和彩虹死骑，随后匹配恶魔猎手。5:13:00 打出奥迪尔隔离区，入场时三个符文均未亮、耐久为 3。5:14:26 病变虫群 `EDR_813` 同时满足鲜血和邪恶。5:15:41 施放凶煞降临 `BE_325` 后冰霜也亮起，马上使用地标召唤跑路狂猪 `JAIL_462`，耐久降到 2。5:17:24 同一地标再次使用，召唤疯狂的药剂师，耐久降到 1。后一张随从的牌名可读，实体卡号版本仍需原始日志。 [标准模式](https://www.twitch.tv/videos/2906321557?t=5h11m26s) · [地标入场](https://www.twitch.tv/videos/2906321557?t=5h13m00s) · [病变虫群](https://www.twitch.tv/videos/2906321557?t=5h14m26s) · [解锁和首次使用](https://www.twitch.tv/videos/2906321557?t=5h15m41s) · [再次使用](https://www.twitch.tv/videos/2906321557?t=5h17m24s)

HearthMate 按实体跟踪两边地标各自的进度。同一实体离场后重新打出时重新累计，冷却期间仍能看到符文条件已满足。断线重连或缺失牌面导致记录不完整时省略剩余符文提示，后续记录能证实三种符文齐全时显示已满足。以 37.2.0.258741 卡库通过标准、狂野、普通和地下竞技场的定向回放，覆盖多符文、两张地标、控制方、离场重打和重连。37.2 原始 `Power.log` 中的地标标签、召唤归属及炉石内同屏仍待验收。 [回放测试](../crates/hm-core/tests/uldir_quarantine.rs)

12 月 3 日复核了符文结算顺序。暴雪 32.0 说明被反制的牌不计入此类打出追踪。HearthMate 在成功打出的动作结算后按牌面累计，自动施放和反制结果都不增加符文。地标在延迟移区发出前重新入场时，较早的动作不计入新一轮在场。四模式双方的定向测试共 6 项通过，包含施放中的离场重入、重连、两张地标和冷却。从 `37.0.0.254477` 到 `258741` 的中英文快照中，地标、两张双符文法术、跑路狂猪以及两个疯狂的药剂师印次的卡号、费用、身材、类型、卡文和符文要求一致。上线原片的数字构建号仍待核对。 [暴雪反制规则](https://news.blizzard.com/en-us/article/24187196/32-0-patch-notes) · [定向结果](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/uldir-targeted-fixed.log) · [旧卡面逐项比较](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/version-comparison.json)

用开发版悬浮层在 1366×768 和 1920×1080 检查了中英文显示。鼠标留在同一地标行时，新帧会把三项缺失更新为单项缺失，再更新为条件已满足。两回合冷却同时显示，符文文案没有横向裁切。Chromium 的四组受控结果保存在 `target/coordination/overlay-removal/258741/uldir-overlay-browser.json`。

按上线原片可见的出牌与耐久变化重建回放，使用 258741 中英文卡库和生产解析器各跑我方及对手视角。四组都能复现只缺冰霜、条件满足、耐久 `3→2→1`，施用后的冷却和两张印刷五费候选也一致。重建输入里的实体号和冷却标签按测试约定生成。12 月 3 日修正动作结算后，四组均再次通过。 [回放程序](../target/codex-firestone-continuation/hammer-replay/src/bin/uldir_video_replay.rs) · [本次复跑](../target/codex-firestone-continuation/actual-evidence/dec3-uldir-settlement/standard-reconstruction.log)

本例接入后，127 条卡牌服务登记仅弃明投暗仍标为部分接入。各卡的实战取证仍按登记最后一列跟踪。 [逐卡服务登记](firestone-card-service-highlights.tsv)

### 巢穴女王沙卡尔的突袭协同与战吼进度

Firestone 第 516458 行选择同侧手牌、牌库和场上的突袭随从，第 514762 行登记战吼的全局效果。实际执行原选择器共 72 次，覆盖双方、六种区域输入、突袭随从、普通随从、法术。Firestone 的场上正常行用 `other` 命中；其 `inOther` 用逻辑或连接三个函数，传入 `board` 或 `other-generated` 字符串不会命中。HearthMate 从随从实体确定场上目标，另处理临时获得或失去突袭、已经拥有冲锋的次级描边和我方手牌反查。

“战吼就绪”和“战吼已生效”各有不同证据。玩家日志标签 `NUM_FRIENDLY_MINIONS_THAT_DIED_THIS_TURN`（398）明确给出该方当回合的死亡数。缺标签时沿用本回合已观测的友方随从死亡事件，重连造成记录不全时不猜剩余张数。只有读到相应玩家的 `BE_565e`（沙卡尔之怒），才提示本局效果已生效。第 7 回合标准归档 `0586e9fa` 中，第 6975、7325 行同一方死亡数依次为 4、5。原始日志经宿主回放显示 4、5，换回合回到 0。150 份回放及两处日志目录的 12 个 Power.log 没有找到沙卡尔本体的公开记录。

在上述日志的独立对照版本中加入沙卡尔、泰坦猛击者和明确归属的附魔。同一手牌悬停随计数从“还需 1 个”变为“战吼已就绪”，换回合后回到“还需 5 个”，出现附魔后显示“战吼已生效”；反向悬停泰坦猛击者也能点亮沙卡尔。已核对 1920×1080 和 1366×768。42 项协同和 4 项玩家效果检查通过。对之前有差异的产物逐文件比较，155 份界面投影与上轮完全一致；72 份事件中仅真实地下竞技场样本新增 13 个玩家死亡计数标签，去掉新增标签，其他事件与顺序完全一致。仓库对拍仍有 72 份事件、155 份界面差异。

127 项服务登记中现有 117 项具同卡号规则、1 项复用其他版本、4 项由其他机制提供，还有 5 项待核实。345 个共用生成来源的直接证据仍是 69 个。

### 萨维斯的手牌悬浮与牌库描边

对局 `90177dc5` 没有绑定起始牌表。旧桌面端查询手牌实体 59 梦魇之王萨维斯，第 1300、3200 行均无牌库候选。Firestone 主包第 61865 行记录了卡牌的两段效果，从牌库发现随从，再赋予黑暗之赐。新版悬停在独立的卡图区显示“牌库中已确认的候选”。第 1300 行有不稳定的原型机、蛙生和穆格·兹伊，第 3200 行抽走原型机后只剩蛙生与穆格·兹伊。牌库行的三个描边同步减为两个。这里能证明候选仍在库，日志没有记录此时游戏实际会发哪三个发现选项。

原有悬浮窗会在出现动态候选时隐藏静态关联卡图。萨维斯现同时保留“可能获得的黑暗之赐”，预览前九张，按住 Shift 可查看全部十张。独立牌面详情也采用宿主给出的候选标题。未绑定牌表时，部分候选仅供查看已公开归属和身份的手牌使用。遇到牌库变形导致模型不可靠、需要最高或最低等比较、或已知数超过牌库总数时，不使用这个补充分支。未揭示的牌继续保持未知。

以上两个时点都经过实际桌面引擎回包，再由构建后的 WASM 在 1920×1080、1366×768 检查两个卡图区、每个牌名、Shift 展开和具体描边。42 项牌库定向检查通过。此项有标准对局留档，尚缺狂野、竞技场现场。

本机穆格·兹伊与十张黑暗之赐只有简中 512 像素卡面，悬停请求的 256 像素文件均为空缺。宿主现优先读取完全匹配的图，其次复用同语言、同卡号、同品质的 512 像素整卡图。24 项卡图协议检查通过。用这些本机真实图片复核，两个视口均解码出 3 张候选加 10 张赠礼，抽牌后为 2 张候选加 10 张赠礼。浏览器成功解码两张 256 像素文件和十一张 512 像素文件，各张的图片尺寸记录在浏览器回执中。

### 72 份事件基准差异

按字段和重复次数比对已有 72 份事件差异。新增的 131 条延迟离手标记，均能在同份输出中配对到后续相同实体、相同控制者、相同卡号的 HAND → PLAY。另新增 9 条换牌状态、2 条手牌上限、10 条区域张数和 3 条当前英雄。其中 2 条当前英雄对应旧版重连时再次发出的起始英雄，1 条是新英雄 ICC_830。69 份有事件相对顺序变化。单独取出张数事件、统一两条重连英雄的事件名后，72 份旧事件全部以原有相对顺序保留。张数事件发生的时机仍需和外部观测逐项核对。仓库基准未改。

再从各自的原始 Power.log 单独重算手牌和牌库张数。按玩家和实体记录区域与控制者，每次改变后全表计数，随后按原始时间顺序与应用输出逐条对齐。72 份样本中，新版 788 条张数记录均能定位到对应的原始状态，旧版为 778 条。新增的 10 条里，9 条来自真实地下竞技场，1 条来自双重打出的定向样本。比如竞技场第 3614 行实体 95 离手后双方手牌各 5 张，牌库各 24 张；第 3641 行实体 97 已归对手，手牌变成 5 和 6，牌库仍各 24 张。这项核查覆盖数量和先后顺序，真实窗口的逐帧显示时间仍待同屏验收。

### 牌库换边、手牌来源与同名副本

核对上一轮的 134 份我方牌库投影差异。121 份只新增手牌明细，11 份在没绑定起始牌表时首次显示了有直接证据的在库牌，1 份增加手牌和已知库牌，1 份只增加已知库牌。用本次输出回查原始输入，235 条手牌和 27 条已知库牌都能定位到同一实体的卡号。包括一张由 `TRANSFORMING_ENTITY` 从火球术变为奥术智慧的手牌。没有发现实体同时出现在手牌和牌库，也没有发现已显示的实体数超过对应区总数。

发现并修正无起始牌表时的错误来源标记。旧版把“查不到起始牌表条目”当作这张牌来自卡组外，即使日志已经记录它随起手发入、换回自己的牌库、随后抽回。用真实对局 `90177dc5` 的同一份日志分别喂给旧版和新版的桌面查询入口。实体 46 不稳定的原型机和实体 60 蛙生在第 1160、1192 行回库，第 3100、21536 行重新揭示。第 3200、21650 行的旧版手牌行都带礼物图标，新版两行均去掉了该图标。女巫的学徒生成的实体 151 仍保留创建者标记。1920×1080 和 1366×768 两个浏览器视口均复核过这些行，使用两个版本各自的宿主回包。

另有两个牌库实体问题。公开的手牌回到我方牌库时，单独的移区行现在也能登记其身份；旧逻辑只在对手侧登记，常靠后续费用或身份标签补齐。实体在牌库内换边时，同步转移已知身份并清除旧牌序，移区和独立换控走同一套规则。无牌表时，原牌与生成副本同名，揭示原牌两次、抽出、洗回均不影响生成副本的张数，抽出生成副本时才扣掉这一张。以上边界由 41 项牌库与重连检查覆盖。换边尚缺当局同屏。

重新跑了受影响的 336 份界面投影。相对上轮有 14 份实际输出发生变化。与仓库基准一致的有 181 份，另有 155 份有差异，上轮为 153 份。新增两份差异已检查原始日志。`deckExtras-177d624c90c7` 的普通抽牌 A1 随后打出，未绑定牌表且没有卡组外来源证据，计数由 1 改为 0；输入没有备牌选择记录。`deckExtras-82677a7987bb` 结尾已经看见实体 60 与 20 两张同名牌回库，现显示两张已知库牌、生成张数 1、未知 0。剩余两张触发已有的临近疲劳提示。原基准未改。尚缺新版实际对局同屏、其他事件和战棋差异的逐项验收。

### 亚煞极的手牌进度、对手描边和古神技能

桌面卡面查询原先只向我方返回协同高亮。引擎已识别的对手目标，会在 Windows 宿主组装详情时被丢弃。此前直接给界面注入引擎结果的回放绕过了这个入口。现已允许经过对局与归属校验的对手查询返回带区域、阵营约束的目标。隐藏来源和失效查询继续清空高亮。用标准归档 `cb7eb7bf` 第 40670 行经过桌面入口后，雷斯·范盖斯特的四个同名目标分别为实体 344 的主高亮，以及 335、345、346 的次高亮。

亚煞极，泰坦杀神（`BE_784`）的 Firestone 选择器在主包第 532713 行。现已接入同侧手牌、牌库随从及我方手牌反查。战吼进度按这张手牌的实体、持有方和公开脚本值记录。换控、变形、离手后重新入手均会清理旧身份的读数。热修前的归档 `aa3b58fe` 中，实体 74 经桌面端查询，第 7850 行还差 22 点，第 16400 行还差 4 点，第 17495 行就绪。同一时刻用错误阵营查询没有读数。当时遗忘纪元改付的生命可计入游戏脚本进度。暴雪 11 月 17 日的 37.0.3 服务端热修把条件修正为只计实际法力。 [37.0.3 官方说明](https://us.forums.blizzard.com/en/hearthstone/t/3703-hotfix-patch/168317) · [官方卡面](https://hearthstone.blizzard.com/en-us/cards/131851)

12 月 2 日的 CHZZK 标准天梯原片在 45:10 显示 9 费亚煞极出牌。出牌前后法力为 10/10 和 1/10。画面上的 11/11 是该局已变化的身材，`258741` 卡库的基础身材是 10/10。45:18 的菜单中从左到右可读到凝视、威力、子嗣、领域。相同战斗的 45:24，凝视的图标进入历史，敌方随从先后攻击带免疫光效的亚煞极。45:36 它仍为 11/11。录像给出了实际触发的凝视，构建号与原始实体标签仍需 Power.log 补证。 [当天标准原片](https://chzzk.naver.com/video/16471158) · [具体帧和版本字段](../target/codex-firestone-continuation/actual-evidence/dec2-2030-constructed-arena/current-ability-observations.json)

11 月 26 日两局标准天梯原始 `Power.log` 仍报 `BuildNumber=255790`。第一局第 172673–172901 行用 1 点普通法力和 1 点临时法力打出洞见之子，两点均计入，亚煞极实体 6 剩 28 点。第二局第 201605–201853 行支付 4 点法力打出 `BE_283`，同次结算还记录尸体消耗，亚煞极实体 74 只按 4 点法力向前，剩余从 17 到 13。此后第 206734 行累计随从法力为 33，手牌详情显示战吼就绪。用 258741 中英文卡库各复跑 10 个原局检查点，随从法力、手牌脚本进度和错误阵营查询均通过。原局只直接覆盖临时法力和尸体结算。 [支付解析](../crates/hm-core/src/log/power/blocks_zone.rs) · [旧局与热修后支付记录](../target/coordination/overlay-removal/258741/arena-current/dec2-yshaarj-play-context.json) · [生产回放](../target/coordination/overlay-removal/258741/arena-current/dec2-yshaarj-production.log)

另外发现鼠标停在同一张牌上时，只更新脚本值可能沿用旧详情。构建后的浏览器回放曾停在“战吼还差 4 点”。修正悬浮层对日志版本的订阅后，在保持手牌实体、鼠标位置和可见盘面不变时，进度更新为“战吼已就绪 · 获得免疫 1 回合”。对手归档 `90177dc5` 第 24800 行点击已使用的亚煞极，依次显示凝视、子嗣、威力、领域四个技能。克苏恩、尤格萨隆、恩佐斯和亚煞极的固定技能分别按各自的四个卡号分组。

1920×1080 与 1366×768 两种视口均核对上述进度刷新、历史行点击、四张技能和四个独立描边。回放输入使用随包简中卡库、实际日志及桌面回包，没有预设玩家卡组。浏览器使用宿主回包驱动 WASM，仍缺这一版与炉石和 Firestone 同时运行的现场验收。

127 条卡牌服务登记中，116 条有同卡号规则，1 条复用其他版本，4 条由其他机制提供，6 条待核实。345 个共用来源中，69 个有直接对局证据；这两张清单分别计数。本轮通过 41 项协同场景、33 项规则表检查及桌面入口的双侧与隐藏来源检查。上一轮全库基准中的 72 份事件差异里，59 份新增实体标签；153 份界面差异里，134 份涉及牌库投影。分类允许交叉，各差异仍需按预期行为核销。

复查原有事件差异时，重连样本 `reconnectSnapshot-6fa2cbf50ea9` 表面上少了两条英雄事件。按玩家核对，开局两条仍是 `hero`，重连时的两条改由 `currentHero` 承载，两名英雄身份均保留。当前实现分别记录初始英雄与当前英雄，避免英雄更替改写开局职业。其余差异仍各自保留。

继续检查六条待核实登记。150 份本机压缩回放中，按公开的 `cardId` / `CardID` 字段检索，没有找到这六个卡号。`UNG_916e` 在 Firestone 第 529019–529029 行与母卡共享“己方手牌或牌库的野兽”选择器和随机野兽候选。奔踏的附魔来源及结果已通过[两次连续触发](#奔踏在同一回合连续生成两只野兽)核对。其余五张的具体缺口在逐卡 TSV。此检索覆盖公开身份，无法排除未揭示的暗牌。

### 太阳舞者、太阳的祝福及法术选中限制

Firestone 的太阳舞者（`BE_152`）和太阳的祝福（`BE_152t`）都选择同侧手牌与牌库中的随从。原函数还把太阳舞者的固定产物指向太阳的祝福（主包 529324–529332）。在同一手牌输入下，两个原函数与 HearthMate 均命中实体 11、33、102、117。原版太阳舞者在己方回合结束的直接触发中新建一张对手手牌时，来源实体和控制者吻合即可显示祝福。显示创建者随后发生冲突会撤回推断。拼装改变文字、其他时机、旧手牌移区均没有这项原版推断。

悬浮手里的太阳的祝福，还会在两边场上描出法术可以选中的随从。友方潜行可选，敌方潜行或免疫、扰魔、休眠、已受致命伤害的随从均排除。共用目标判断补读了游戏单独提供的禁止选中、禁止对方选中、禁止法术、英雄技能或战吼选中五种标签，包括数字形式和解除限制。普通竞技场与地下竞技场沿用构筑的场上目标判断。

11 月 5 日对局日志第 45508、45514、45515 行，实体 28「癫狂元素」依次获得扰魔、不能成为法术目标、不能成为英雄技能目标。将一张祝福加入此真实局面的手牌以检查悬浮层，第 45900 行的界面同时标出五个己方随从和一个敌方随从，实体 28 未亮。1920 × 1080 和 1366 × 768 的结果一致。150 份归档及所查原始对局日志里均未找到太阳舞者或祝福本牌。原版实际授予、拼装后授予、竞技场内使用和真人同屏仍缺直接样本。

127 条卡牌服务登记中，115 条有同卡号规则，1 条复用其他版本，4 条由其他机制提供，7 条待接。随包高亮规则共 816 条。345 个共用生成来源中仍有 69 个取得直接证据。有关目标限制和授予归属的定向检查连同原有用例共 40 项通过，另有 33 项规则表检查通过。全套回放中，原有差异的 72 份事件、153 份界面及 6 份战绩实际输出与上一构建逐文件一致。

下一条待核实登记「亚煞极，泰坦杀神」有直接线索。归档 `aa3b58fe` 中的手牌实体 74 在第 7284 行公开剩余 24 点，第 7747 行变为 22，第 10816 行变为 20。同局第 15607 行使用遗忘纪元，生成的亡灵在该回合改付生命。维克多·奈法里奥斯、扛包收尸人、骷髅帮手分别花掉 6、3、3 点生命，手中亚煞极公开的剩余要求从 10 变为 4、1、0。此时 HearthMate 的实付法力累计为 20，到第 18000 行仍为 20。用 30 减实付法力会错误地显示还差 10 点。该卡应优先使用本实体当前公开的剩余要求，缺少该标签时仍需区分可核实的下限和实际是否达成。实付法力计数本身应保留。

### 对手三次发现中公开的选项

三局均为标准天梯。对手没有选的两张牌后来公开，选中的牌可以跟到入手实体，但在该局余下记录中没有公开牌面。用当时对手的职业和手牌实体查询 HearthMate，再与 Firestone 原函数的候选逐卡号比对，结果如下。

| 来源 | 对手职业 | 公开的两项 | 选中后入手 | 两端候选 |
| --- | --- | --- | --- | ---: |
| 共生术 | 潜行者 | 巨狼的恩赐、秘制配料 | `cc107ef1` 第 16654 行，实体 143 | 19 张，一致 |
| 诡计法杖 | 德鲁伊 | 蜘蛛骑手、森林之王塞纳留斯 | `ce44a9a2` 第 11953 行，实体 149，减 1 费 | 93 张，一致 |
| 赤红汲取 | 潜行者 | 快进、拟态 | `bd423db1` 第 19047 行，实体 289，公开类型为法术 | 40 张，一致 |

共生术生成的每张抉择牌还会带两个子选项。子选项的创建者是对应抉择牌的实体，因此只把母卡计入这次发现。三个入手实体都保留了正确的来源，查询暗牌可得到对应候选。部分可见的对手发现由 3 批增至 6 批，完整公开的三选一仍有 109 批，具备直接证据的来源仍是 69 个。

### 穆格·兹伊的开局技能与技能悬浮

穆格·兹伊逐项检查起始牌表。没有其他随从可以获得穆格的魔法，没有法术可以获得兹伊的力量。实际授予按这张穆格的开局触发、双方控制者、技能实体及其创建者核实。游戏进入换牌阶段后仍可能发出开局触发。点击对手已使用的穆格，现在会列出这张牌实际带来的技能。缺少可靠起始牌表时，详情只展示有日志依据的授予。

150 份归档中，127 局有 138 次可确认的授予，其中穆格的魔法 2 次、兹伊的力量 136 次。134 次发生在标准天梯，4 次在标准休闲。原始记录与生产解析器按实体逐条一致。归档 `20ade69a` 第 2100 行，Firestone 三个原函数（524424、524434、532819）分别选中幸运币 68、四个随从 42/49/54/62、两个战吼随从 49/62。HearthMate 此时的实际技能是兹伊的力量，修复技能悬浮入口漏掉英雄技能实体的问题后，手牌描边命中 49、62。归档 `8189dd83` 第 7280 行，点击对手打出的穆格实体 18 显示一张穆格的魔法。在 1920 × 1080 和 1366 × 768 的构建界面均已核对。狂野、竞技场和真人同屏仍缺样本。

### 风暴怒火的手牌变形和起始牌面

构建 255790 的标准原局里，女巫的学徒实体 46 在第 4964 行创建了 7 费法术风暴怒火 `JAIL_805`，实体 109。日志先后报告其剩余施法数 3、2、1、0。第 21009 行同一个实体变为 `JAIL_805t`，第 22503 行以随从形态打出。逐项比对 258741 当前卡表，风暴怒火、衍生随从、女巫的学徒和穆格相关牌的卡文、费用及类型与原局构建一致。 [两版卡表](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/versions.json) · [暴雪风暴怒火卡面](https://hearthstone.blizzard.com/en-us/cards/126413-stormfury)

双语原局回放在变形前读出两张可协同的其他法术，变形后同一个手牌行保留女巫的学徒来源与 7 费，并接受随从牌面查询。另有四模式双方 16 组受控回放，核对另一张同名法术仍保有自己的状态。暴雪组卡器的 30 张萨满牌表也经生产解码，风暴怒火是起始法术，允许获得穆格的魔法。即使手中同一实体后来变成随从，起始牌表的技能条件仍按法术处理。公开玩家材料所述脏鼠拉出的正是随从形态，缺具体构建与原始记录。 [双语回放](../target/codex-firestone-continuation/actual-evidence/dec2-stormfury-xavius/stormfury-production.json) · [暴雪萨满牌表](https://hearthstone.blizzard.com/en-gb/deckbuilder?deckcode=AAECAaoIAtDbB9%2FlBw6vnwTTvgbRmwfwqgf8rQe8sQfLtgfDwAf3wAf5wAfH2wfK2wfN2wfa3wcAAA%3D%3D) · [玩家原帖](https://us.forums.blizzard.com/en/hearthstone/t/mugzee-hero-power-still-bugged/168817)

127 条卡牌服务登记现有 113 条同卡号规则、1 条复用其他版本、4 条由其他机制提供、9 条待接。随包高亮规则共 814 条。345 个共用生成来源中有直接对局证据的为 69 个。两张清单独立计数。

SHA-256 为 `8115EE3CD17435B560DAFE64B10CE1C0BA79FC06698CCB88B04AF89894614B10`。

构建后的集中回归中，事件通过 261/333，界面通过 183/336。把有差异的 72 份事件、153 份界面和另存的 6 份战绩输出逐文件与上一轮实际值比较，内容均相同。战棋生产卡库检查仍在 `battlegrounds-1d90f4068efc` 首次报错。这份快照的随从池从 303 张变为 289 张，少的 14 张全是七本随从。两边共有的 289 张原有字段一致，其中 179 张新增了机制标签。现实现按本局条件决定是否展示七本。基准原样保留。

### 已识别的牌库实体和开局英雄职业

- 在没有绑定牌表的回放 `deckKnown-bb7b70aa070c` 中，己方牌库剩两张，实体 20、21 均有牌名，旧界面却另列两张未知牌。现在按牌面和实体张数核对牌表、已知洗入牌及已公开的在库实体。同一张牌出现在两个来源时只计一次。同名的两张实体各计一张。对比修复前后的全套 336 个界面样本，只有 9 个样本的未知张数改变，8 个从 2 变为 0，1 个从 1 变为 0。
- 卡库尚未收录的开局英雄皮肤，如果实体先入场、稍后才给出第一条职业标签，旧实现会把标签当成换英雄，只更新生成池所用职业，导致战绩职业继续为空。现在按同一英雄实体和牌面补记开局职业。构造的解析器场景里，开局皮肤补出萨满后，再替换成法师，开局职业仍为萨满。相关 26 项检查通过。该项使用构造日志，尚缺相同标签顺序的真人样本。
- 重新比对当前工作树。事件 261/333 与既有基准一致，另 72 份的实际事件流与上次留存的实际值逐字节一致。界面 183/336 与基准一致，另 153 份有差异。相对上次记录的 139 份，新增 14 份，涉及已知牌实体号、无绑定牌表时可见的牌库及相应疲劳提示。生产战棋卡库还存在一项随从池基准差异。原有基准保留。

### 卡多雷培育师的两次发现

标准天梯归档 `ad9f1598` 中，对手德鲁伊打出卡多雷培育师（`TIME_730`，实体 14）。旧版历史详情始终只有 57 张候选。它只追踪直接创建在牌库里的产物，错过了从发现选项洗入牌库、暗抽后才公开的两张野兽。现按本次出牌和选中实体保留洗入记录，公开身份及创建者与该次出牌吻合后才加入详情。

| 选中的野兽 | 洗入牌库 | 暗抽 | 公开身份 | 在该次出牌详情中可见 |
| --- | ---: | ---: | ---: | ---: |
| 沼泽水蛭（实体 163） | 10990 | 11334 | 14633 | 14706 |
| 始生怪熊（实体 165） | 11172 | 11325 | 14822 | 14927 |

57 张候选与 Firestone 的标准德鲁伊池逐卡号一致。将实体 163 的显示创建者改为另一实体后，历史详情只收录 165。用归档驱动本次构建的界面，在 1920 × 1080 和 1366 × 768 点击已使用行，均显示两张已揭示卡图和 57 张候选。两张选中结果计入矩阵，完整公开三选一仍为 109 批。该卡在狂野和竞技场尚缺直接样本。

### 雷斯战吼开始时的候选和当次实际复活

雷斯·范盖斯特（`CAP_806`）复活本局己方实际复生过的随从，并让它们攻击随机敌方随从。点击对手已使用的雷斯，历史详情现在取这次战吼开始时的候选，并另外列出这次出牌直接召唤的实体。复活出来的随从可能在攻击中死亡并再次复生，后一次复生仅影响后续候选。对手手里的牌未公开时保留牌背。

| 标准天梯归档 | 战吼开始时的候选 | 本次直接召唤 | 随后发生 |
| --- | --- | --- | --- |
| `cb7eb7bf` 第 39345 行 | 游荡之魂 167、174、335 | 游荡之魂 342、343、344 | 攻击期间又有 345、346 两个实体复生。之后的历史池已有五个，当次出牌仍显示三张。 |
| `b9c31693` 第 49251 行 | 不稳定的原型机 388 | 不稳定的原型机 456 | 456 攻击后死亡，462 在结算期间复生，亡语还触发了其他效果。当次出牌只显示 456。 |

Firestone 解包第 525988–526009 行的复生池与两局冻结的候选逐张一致。其选择器对拥有复生的随从返回主色，对赋予复生的牌返回次色。随包标签与同一份参考卡库逐号核过，共 74 个卡号带有 `GIVES_REBORN`，其中含其他模式的卡。HearthMate 还读取场上和手牌实体当前的复生标签。归档 `cb7eb7bf` 第 40670 行，场上四个游荡之魂只有 344 仍有复生，主色只亮 344，335、345、346 为次色。用这帧驱动构建后的界面，在 1920 × 1080 和 1366 × 768 都观察到了对应描边，点击对手的雷斯均有两组三张卡图。

同版本 38 项高亮、8 项历史池、33 项规则表检查通过。本次缺少雷斯的狂野、竞技场直接样本和真人同屏操作。

当前 127 条卡牌服务中，112 条有同卡号规则，1 条复用其他版本，4 条由其他机制提供，10 条待接。随包协同规则共 813 条。固定的 345 个共用生成来源中，有直接样本的仍为 68 个。下一项穆格·兹伊已从 150 份归档中定位到 127 局的 138 次开局技能入场；其中 136 次为兹伊的力量，2 次为穆格的魔法。

### 指挥官碧阿崔克丝的十张副本

指挥官（`JAIL_397`）有嘲讽。构筑时选定一张二费随从，它的十张复制加入套牌。实际执行解包第 517360–517370 行，标准对局的选牌来自指挥官的副牌表，两种竞技场都固定为 `JAIL_974`。Firestone 的描边条件另外筛同侧牌库里当前费用低于 3 的随从。选奖品商贩时，工程师学徒同样命中该条件。HearthMate 用所选随从和开局复制实体定位，避免这类无关描边。副牌表缺失且同批没有任何公开身份时，构筑对手的副本保留牌背。

- 正式解析器读取 150 份归档，四局标准天梯各识别一次十张入库。归档前缀分别为 `3de89a7b`、`7f1e8851`、`bc9dc0bc`、`ed024895`。第二局的来源实体 21 在第一次触发块里公开，加入实体 59–68。第 2652 行十张均未公开；第 6000 行已有一张公开为奖品商贩，其余同批副本可以据此识别。改变身份、归属或创建者的实体停止沿用原推断。
- 用第二局归档驱动构建后的界面。第 25000 行悬浮对手手中的指挥官，唯一仍在库的副本 66 得到描边。第 26200 行点击对手已使用的指挥官，显示选中的奖品商贩，以及九张直接公开的卡图和一张牌背。实体 68 在手牌里可按同批推断身份，历史里保留其未单独公开的事实。1920 × 1080、1366 × 768 两种视口均核过。
- 修正竞技场载入构筑副牌表时的选择优先级，补上断线恢复字段分类对霍格及指挥官的遗漏。高亮 37 项、随包规则 33 项和断线恢复字段检查通过。狂野和两种竞技场仍缺该卡实战样本。

127 条卡牌服务登记中，111 条有同卡号规则、1 条复用其他版本、4 条走其他机制、11 条待接。随包规则共 812 条。345 个共用生成来源中有 68 个具备直接样本。两组统计分别维护。

11 条待接登记已与这 150 份归档中的实际出牌逐项交叉查询。穆格·兹伊有 16 局 16 次，亚煞极，泰坦杀神有 3 局 4 次，雷斯·范盖斯特有 2 局 2 次。其余 8 条在这批归档中没有从手牌打出的记录，其中包括奔踏附魔。雷斯的两局标准天梯已定位到效果块，`cb7eb7bf` 的 PowerTaskList 第 39969–40631 行有五个不同的游荡之魂实体；`b9c31693` 的第 49497–49696 行有不稳定的原型机。区分战吼直接复活、此前的复生和嵌套召唤仍在核对。

### 雷斯·范盖斯特的同名复生随从

解包第 525989–526004 行以实体号去重。HearthMate 的记录已经按实体保存，但生成卡图前又按卡号做了一次去重，多个已复生的同名随从因此只显示一张。已移除第二次去重。正式解析器在标准归档 `cb7eb7bf` 第 38870 行读到三个游荡之魂，实体 167、174、335；第 39870 行读到五个，新增实体 345、346。另一局 `b9c31693` 第 49408 行记录两张不稳定的原型机，实体 388 和 462。这里统计截至该行的复生记录，战吼结算期间新发生的复生需要与战吼开始时的候选分别展示。复生等历史池的八项检查通过。雷斯的协同描边与当次结算仍列在 11 条待接之内。

### 破链灾星霍格的开局复制及牌库描边

霍格（`JAIL_384`）有嘲讽，开局复制牌库中的所有其他传说牌。Firestone 516900–516906 的选择器按同侧、牌库区域、传说稀有度及排除霍格判断。HearthMate 现在把仍在库的起始牌表行、已确认的副本实体与后来洗入的牌区分开。开局效果记录每个直接进入牌库的实体。后续只在公开卡号与创建者能对应到当次霍格时填入卡图。原身份未公开就已变形的副本保持未知。

- 用正式解析器重读 150 份归档，在 5 局标准天梯中还原 6 次开局触发，分别有 5、2、14、10、5、8 张直接入库。标准归档 `bbd2e353` 第 2072 行结束对手的触发，14 张均未公开；第 2624 行结束我方的触发，10 张均已公开。Firestone 解包选择函数与本地描边按实体比较，10 张全部一致，霍格自身、异侧和手牌区域也分别检查过。
- 同局第 27846 行，点击对方已打出的霍格，详情列出阿扎达斯、血斗士洛戈什、红色守护巨龙的精华、蓝色守护巨龙的精华，其余 10 张显示牌背。两种视口（1920 × 1080、1366 × 768）用正式界面和归档帧核对了这次点击，以及模拟悬浮我方来源后命中的 10 个牌库实体。
- 高亮检查 36 项、规则表检查 33 项通过。该卡仍缺狂野与竞技场直接样本，本轮也未取得真人客户端同屏操作。127 条卡牌服务登记中有 110 条按同卡号接入、1 条复用其他版本、4 条由其他机制呈现、12 条待接，随包规则 811 条。固定 345 条共用生成规则的直接证据仍为 68 条。

### 时光领主埃博克的上回合出牌与本次消灭

Firestone 517124–517143 同时查询对手上回合打出的随从和当前场上可描边的实体。旧版 HearthMate 在候选区列出了霍格，场上却没有标识。现在以从手牌打出时的实体和回合匹配场上随从，历史详情分别保留当次候选与来源效果直接标记消灭的随从。同名候选保留每次打出的份数。

标准天梯归档 `bbd2e353` 第 27580 行开始打出实体 37，第 27592 行才公开卡号 `JAIL_384`（破链灾星霍格）。第 27847 行的英雄技能不进入候选。第 28286 行埃博克尚在我方手中，归档第 28317 行直接标记消灭霍格。实际执行 Firestone 的选择函数与 HearthMate 得到同一实体；复制召唤、同名重复打出和嵌套触发的目标归属另用规则样本覆盖。控制权中途转移仍缺直接验收样本。

用这局归档驱动构建后的悬浮层，1920 × 1080 和 1366 × 768 两种视口的对方入场序均只描边霍格，死亡后描边消失。将同一日志切换观察方后，点击对手历史行可看到当时的候选和直接消灭的目标。两种视口均由程序送入悬浮事件。规则回归 35 项和规则表 33 项通过，Windows 构建和启动检查通过。卡牌服务的 127 条登记中，109 条有同卡号规则、1 条复用其他版本、4 条经其他机制呈现、13 条待接。埃博克属于卡牌服务专用逻辑，不计入 345 条共用生成规则的归档验收。

### 150 份归档里的真实出牌和开局效果

旧的文本搜索只读取 GameState 的块头，并要求块头已经写出卡号。霍格是一个反例，其卡号在出牌块展开后才公开。重新用 HearthMate 的 PowerLogParser 查找从手牌打出且有独立出牌序号的实体。345 个共用来源与 127 个卡牌服务来源有 4 个重叠，共检查 468 个不同卡号。在 150 份归档中，133 个卡号有出牌记录，共 1,012 次。共用来源中有 69 个卡号被打出，已有生成结果或候选直接证据的仍为 68 个；这两个集合的口径不同。

13 条待接高亮里，有 5 张找到了从手牌打出的证据。

| 卡牌 | 打出次数 | 涉及归档 | 还需核对的行为 |
| --- | ---: | ---: | --- |
| 破链灾星霍格 | 1 | 1 | 开局复制与后来洗入的牌。另在 5 份归档中找到了 6 个开局触发块。 |
| 指挥官碧阿崔克丝 | 1 | 1 | 标准样本中已有 9 个不同实体公开为奖品商贩（`CORE_DMF_067`）并指明由实体 21 创建，第十张的身份仍待核实。Firestone 竞技场分支固定返回被绑的大法师（`JAIL_974`），见解包 517360–517371。 |
| 穆格·兹伊 | 16 | 16 | 原始牌表的随从、法术条件及开局实际获得的英雄技能。 |
| 雷斯·范盖斯特 | 2 | 2 | 按实体识别真正发生的复生。 |
| 亚煞极，泰坦杀神 | 4 | 3 | 区分支付法力、零费和替代支付。 |

弃明投暗、巢穴女王沙卡尔、歌唱明星卡瑞斯、暗金教主谋、奔踏、太阳舞者、太阳的祝福、奥迪尔隔离区均未找到满足上述出牌条件的记录。附魔和衍生牌还需从触发或创建入口查找。

直接匹配块头的卡号，只在 PowerTaskList 找到了霍格的 6 个开局触发。后续用正式解析器按实体关联，已在 GameState 主日志中找到同样 6 次触发。标准归档 `bbd2e353` 第 3321 行为我方实体 83 的触发，10 张入库牌同时公开了卡号并注明创建者是 83。第 3208 行是对方实体 37 的触发，日志当时没有公开这些牌的卡号。霍格的实现与验收见本节上方的逐卡记录。

### 恩佐斯的协同高亮、四个技能和复活池

对照 Firestone 524927–524931，恩佐斯同时提供四个固定技能、可复活的亡语随从，以及手牌、牌库和场上同侧亡语随从的描边。HearthMate 原来已有亡语召唤计数和阵亡池。悬浮详情有了阵亡池以后会隐藏四张固定技能，墓地同名实体也会合并。此次修复保留四个技能卡面，在「本局已亡」中按实际阵亡实体列出候选。恩佐斯及「恩佐斯的大军」共用这一口径。场上的亡语随从主描边，手牌和牌库中召唤后可帮助减费的亡语随从次描边。手牌费用按各实体的费用证据追踪。

- 四局天梯归档出现 25 个以恩佐斯为来源的 PLAY 块，18 个在狂野，7 个在标准。这些块包括技能操作。同一实体反复出现时，不能算作多次从手牌打出。用对应帧核对了 52 个场上描边和 1 个牌库描边，逐项执行 Firestone 原选择器均命中。手牌分支以正反输入核对，这 25 帧没有恩佐斯同时命中手牌的实例。
- `b98eb7f5:27665` 的复活池包含四个同名 `BE_207`，共 9 个候选；`cb7eb7bf:32499` 有四个 `CAP_803` 及两个 `JAIL_912`。25 个帧中的恩佐斯与其复活技能候选逐项按数量核对一致。
- 在狂野归档 `6e02940c:7154` 上用已构建的悬浮层接收悬浮信号。1920 × 1080 和 1366 × 768 下同时显示 4 张技能、1 张本局已亡和 1 张协同牌。入场顺序只给实体 129「狗头人幻术师」描边。仍待真实鼠标悬浮及游戏同屏。

127 条 Firestone 卡牌服务高亮登记中，108 条现已按原卡号接入，1 条由同名版本提供，4 条由牌库条件入口提供，余 14 条。随包高亮规则共 809 条。最新 Windows 调试版同时包含下节的商品卖家修复。双窗口启动回执为 `review-nzoth-startup.txt`。

#### 恩佐斯的实际费用与亡语召唤计数

258741 中英文卡库的恩佐斯，梦境之末 `BE_017`（DBF 128389）均为 15 费 5/7，卡文按本局召唤的亡语随从减费。暴雪在 37.2 已知问题中列出两种未减费的结算，一种是召唤亡语来自拼装组件的随从，另一种是在狂野召唤获得瓦兰奈尔附魔 `LOOT_500e` 的随从。255790 到 258741 的恩佐斯费用、身材和减费条件一致，英文仅修正语法。 [37.2 已知问题首帖](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567/1) · [两个构建的卡面与原始行号](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/original-and-versions.json)

- 12 月 2 日的玩家报告称，第 8 回合打出一张拼有抽牌亡语的战吼随从，手中恩佐斯在打出前后均显示 7 费。报告与已知问题的拼装分支相符。客户端构建、赛制、组件卡号及原始日志待证，现有费用显示继续读取逐实体的客户端费用。 [玩家报告](https://us.forums.blizzard.com/en/hearthstone/t/nzoth-dream-cant-count-deathrattles-in-hand-for-discount/168867)
- 12 月 3 日发布的国服天梯原片中，潜行者对萨满，同局手牌可见 37.2 活动牌上古之神的低语 `BE_EVENT_108`。7:30 原生手牌中的恩佐斯为 3 费，8:30 为 2 费。9:32 仍为 2 费，至 9:36 多张手牌同时变为 0 费。9:40 拖出 0 费的恩佐斯，9:42 四项技能出现时法力仍为 2/9。具体客户端构建和标准／狂野入口未在该段确认。该局可确认出牌的实际费用，两种已知问题仍缺带召唤前后费用的原局。 [手牌 3 费](https://www.bilibili.com/video/BV1Z6kqzZERy/?t=450) · [手牌 2 费](https://www.bilibili.com/video/BV1Z6kqzZERy/?t=510) · [0 费打出和技能](https://www.bilibili.com/video/BV1Z6kqzZERy/?t=580) · [帧号和模式依据](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/public-observations.json)
- 11 月 15 日 `255790` 标准 `Power.log` 的同一对手先后打出实体 205 和 15。第一次在原始第 200580 行耗用 9 点法力，公开定义第 200593 行给出 `COST=9`。第二次第 211486–211488 行给出最后手牌费用和 `COST=0`，已用法力保持 8。两次出牌后标签均重置为 15。用 258741 中英文卡库复跑，前一次实际计入 9 点随从法力，后一次计入 0 点，出牌前的亡语召唤计数分别为 6 和 16。本机两份非空 11 月日志共扫 28 局，只有这局显示恩佐斯，同局未命中瓦兰奈尔附魔或有具体卡号的拼装组件标签。 [原始标准日志切片](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/standard-nzoth-255790.power.log) · [原局双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/production.json) · [日志交集](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/native-overlap-scan.json)
- 258741 双语四模式、双方共 16 组受控回放通过。普通亡语进场使召唤计数增加，恩佐斯读到新的 `COST=14`。拼装随从带公开 `DEATHRATTLE` 进场后计数继续增加，未收到新费用时该实体保持 14。狂野四组同样复核了瓦兰奈尔附魔，持牌时不增加召唤计数，带亡语进场后计数增加，恩佐斯保持已知的 14 费。之后同一手牌收到 `COST=0` 会显示 0，另一同名实体保持自己的 11 费。未公开身份和费用的对手手牌继续留空。现有生产入口通过这批边界，另有 63 项定向测试通过。 [双语四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/production.json) · [复跑程序](../target/codex-firestone-continuation/hammer-replay/src/bin/nzoth_cost_372.rs) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/focused-tests.log)

#### 恩佐斯的大军的实际复活

`255790` 的标准原始日志在第 200964–201037 行记录场上恩佐斯实体 205 选择第一项技能。该次 `PLAY` 和内层 `POWER` 均为 `SubOption=0`，创建实体 306「游荡之魂」`CAP_803` 3/3 和实体 307「预言师」`JAIL_912` 6/6，创建者均为 205。随后该实体的第一项技能标记为已用。`255790` 与 `258741` 的技能卡文和两个产物牌面字段一致。修前两个实体计入召唤总数，恩佐斯的已用牌详情缺失该次结算。修后按原有「后续召唤」回包列出两个实体及其入场攻血。随后的其他技能和第二张恩佐斯出牌均未改变这两条结果。 [官方技能卡面](https://hearthstone.blizzard.com/en-gb/cards/129205-army-of-nzoth/) · [版本和原始行号](../target/codex-firestone-continuation/actual-evidence/dec3-nzoth-army/version-and-video.json) · [修前](../target/codex-firestone-continuation/actual-evidence/dec3-nzoth-army/original-before.json) · [修后](../target/codex-firestone-continuation/actual-evidence/dec3-nzoth-army/original-after.json)

国服当期原片在 9:42.5 直接显示已选「恩佐斯的大军」。9:43 出现四个复活位置，9:45 可见恩佐斯身边新增四个友方亡语随从，场上显示为 8/8、6/4、2/2、4/2。录像能确认实际启用的技能和召唤数。精确构建、标准或狂野入口及四个产物的内部卡号仍待原局确认。暴雪另列出该技能会把已经升级的拉格纳罗斯士兵按初级形态复活，录像未证实这项异常。开发回归分别放入已亡的 8/4 和实际创建的 2/1，同卡号按新实体的实际攻血显示，后续身材变化不改写复活记录。 [当期技能实录](https://www.bilibili.com/video/BV1Z6kqzZERy/?t=582) · [37.2 已知问题](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567/1) · [定向失败回执](../target/codex-firestone-continuation/actual-evidence/dec3-nzoth-army/targeted-before.log)

用 `258741` 随包卡库双语重放原始标准对局，这两个产物的召唤计数与修前一致。另仅替换回放头中的构建和赛制，将同一公开效果块用于标准、狂野、普通竞技场与地下竞技场的八组受控验证。各组均读到两张复活牌和原始攻血，打出当时的产物栏保持空。动态详情回归 64 项通过，包含另一技能、另一控制方的创建及后续改攻血的对照。 [八组生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-nzoth-army/matrix.json) · [动态详情回归](../target/codex-firestone-continuation/actual-evidence/dec3-nzoth-army/dynamic-related-after.log)

### 商品卖家给另一方的牌库置顶法术

商品卖家在自己回合结束时给对方牌库顶放一张随机法术。Firestone 主包 523846–523858 为核心版和原版登记同一套筛选，两条候选入口均选法术，再应用赛制及发动方的生成限制。此前 HearthMate 的牌库生成记录只接受同一控制方在出牌时创建的实体，这张牌的回合结束触发落在相反一侧。

| 标准天梯归档 | 公开的操作及身份 | 修复后的记牌器 |
| --- | --- | --- |
| `e80d57bb` | 我方萨满的卖家 133 在第 10965 行触发。实体 158 进入对手牌库，10972 行指回 133，11046 行对手抽到。13847 行公开为毒蛛噬咬。 | 身份隐藏时显示来源「商品卖家」和类型「法术」，429 张候选与 Firestone 两个入口逐卡号一致，包含毒蛛噬咬。 |
| `da3f9236` | 对手牧师的卖家 156 在第 13967 行触发。实体 171 进入我方牌库，13974 行指回 156。14051 行公开为刀扇。 | 对手来源行有 425 张候选，逐卡号与 Firestone 一致。抽到后，刀扇列入该次触发的实际结果。 |

在两段回放上分别把创建者编号改错，以及把回合结束触发改成普通效果块，四个对照均未产生对应的暗牌候选或触发结果。牌库顺序变化后仍按实体编号归属。两局实际出现的都是核心版 `CORE_ETC_111`。原版 `ETC_111` 的狂野录像已补入[商品卖家与罪孽交响曲](#商品卖家与罪孽交响曲)。25 项来源归属回归通过。

在 1920 × 1080 和 1366 × 768 两种视口，用两局的原生记牌数据驱动构建好的悬浮层。对手的第 158 号手牌显示「未知法术」，卡图入口指向商品卖家。另一局的卖家出现在「召唤」行。点击后有 425 张候选，我方抽到刀扇时，同一面板另增 1 张已揭示卡图。

### 黑暗之赐的发现来源与当次结果

在 150 份本机归档中，四种来源留下了六次完整的黑暗之赐三选一。每次均核对了发动效果的实体、创建黑暗之赐的动作、三个选项实体、最终选择和进入手牌的实体。以下为标准天梯实际发现时的候选，两端均采用当时萨满的职业，对比 Firestone 19.3.2 的 `dynamicPool` 与 `guessInfo`。卡库为 256589，这批对局报告的 build 为 255790。

| 发动发现的牌 | 实际观察 | 两端候选 |
| --- | --- | --- |
| 疯狂生物 `EDR_105` | 归档 `de794c68` 中，实体 54 的一次出牌结算了两次战吼。第 4919–4921、5349–5351 行各给出三个随从。实体 104 时光之主诺兹多姆与 114 远古剑龙分别在第 5121、5588 行进入手牌。 | 65 张，卡号集合一致。 |
| 影焰晕染 `FIR_939` | 归档 `0bad8cd8` 第 14547 行记下入手实体。 | 50 张，卡号集合一致。 |
| 迅猛龙先锋 `CORE_EDR_004_2026` | `1103d055`、`f2f987e6` 各有三个公开选项。两局随后都选择了回溯时间线，这两批计入展示过的选项，已撤销的牌不会保留为最终结果。 | 50 张，卡号集合一致。 |
| 跳脸惊吓 `EDR_882` | 归档 `802f3fd3` 和原始日志保留同一次发现，实体 109 通过黑暗之赐 114 提供三个恶魔选项，117 被选中。按一次统计。 | 5 张，卡号集合一致。 |

12 月 2 日公开的国服录像从 0:48 的标准对战进入同一组术士排位，1:11:44 的该局结算显示 37.2 当期任务「亚煞极苏醒」。1:10:11 对手德鲁伊从手牌打出野兽小蜘蛛 `JAIL_202`，满足下回合的延系条件。1:10:34 打出迅猛龙先锋 `CORE_EDR_004_2026` 时，术士视角看到三个背面选项。1:10:48 手牌栏记录一张由先锋创建的暗牌。德鲁伊下一回合的 1:11:26，法力从 5/5 变成 2/5，公开打出原价 4 费的远古翼手龙 `TLC_246`。原生卡面同时显示 3 费和「创建者 迅猛龙先锋」，实付与延系减 1 费一致。1:11:30 的「闪电之速」来自翼手龙自己的战吼。 [标准入口](https://www.bilibili.com/video/BV1w8kvzZEiV/?t=48) · [上回合打出野兽](https://www.bilibili.com/video/BV1w8kvzZEiV/?t=4211) · [先锋结算](https://www.bilibili.com/video/BV1w8kvzZEiV/?t=4234) · [翼手龙费用与创建者](https://www.bilibili.com/video/BV1w8kvzZEiV/?t=4286) · [翼手龙的风怒选项](https://www.bilibili.com/video/BV1w8kvzZEiV/?t=4290) · [当期任务](https://www.bilibili.com/video/BV1w8kvzZEiV/?t=4304) · [暴雪延系规则](https://hearthstone.blizzard.com/en-us/news/24204896)

用 `258741` 中英文卡库重建录像中的公开事件。入手时只显示迅猛龙先锋为来源，暗牌身份保持未知。翼手龙公开打出后，先锋的已用牌详情保留 `TLC_246`。德鲁伊的标准候选 56 张、狂野 254 张，均含翼手龙。普通和地下竞技场各 44 张，均按本季系列排除不在轮换的翼手龙。本次计一条现版公开实选。录像未展示原始日志、数字构建号、其余两个选项或所选黑暗之赐。 [双语重建回执](../target/codex-firestone-continuation/actual-evidence/dec2-2115-public/raptor-production.json) · [四模式双语候选](../target/codex-firestone-continuation/actual-evidence/dec2-2115-public/)

发现面板现在显示真正发动效果的牌名，解析器同时保留黑暗之赐自身的卡号和实体号。父实体控制方不同或两个创建者标签互相冲突时，面板沿用公开的效果名。另一处修复涉及已经公开身份后才进入手牌的产物。选择牌、黑暗之赐和发动效果的牌可连到同一出牌动作时，已使用行可以显示这次结果。

在构建后的悬浮层用 1920×1080 与 1366×768 两种尺寸核对了六批标题和选项。将疯狂生物归档切换为对手视角后，点击已用行能分别看到两张已揭示牌和完整的 65 张候选。这个视角使用归档里已经公开的结果，游戏对手视角的现场显示仍待核对。

完整公开三选一从 104 批增至 109 批，109 批全部落在两端候选内。新增直接对局证据的来源只有疯狂生物，共 67/345 个，278 个仍待取证。56 个来源仍有静态候选差集。每个卡号的简中卡文、解包行、四种模式的差异与对局证据已列入[逐卡清单](firestone-shared-rule-checklist.md)。24 项来源归属检查和 1 项发现来源冲突检查通过，主窗口及悬浮层启动回执为 `review-gift-startup.txt`。

### 秘密监控与匿名手牌的描边

秘密监控（`JAIL_514`）抽三张牌，每有一张手牌便少一费。Firestone 第 530265–530268 行只判断控制方和手牌区域。实际调用原选择器，测了双方各自的手牌、牌库和其他区域共 36 种组合，包含秘密监控自己、幸运币和无卡号的牌。HearthMate 按每个手牌实体描边，已知手牌可反向标出秘密监控。对手未公开的牌按槽位显示，卡面和名称仍隐藏。点击已使用的来源不会将当前手牌当成历史减费证据。

标准天梯归档 `b9c31693` 第 19807 行记录秘密监控实体 197 入手，第 19835 行给出实际费用 0。它由癫狂元素发现，享有当回合零费，所以此处采用日志给出的手牌费用。构建后的悬浮层在 1920×1080 和 1366×768 均标出当时四张手牌（94、15、182、197）。第 19971 行它离开手牌，描边清除。结算抽三张后，手牌从 3 张增至 6 张。在同一帧另加入一张对手已公开的秘密监控，七个对方手牌实体在记牌器和游戏上方标签中都可见描边，其中五张保持匿名。两种尺寸都核对了匿名胶囊的实际描边样式。这部分为受控场景。

当前 127 条高亮登记中，107 条按原卡号匹配，1 条使用同名版本，4 条由牌库条件入口提供，15 条待补。随包高亮规则共 808 条。秘密监控属于此次高亮服务清单，345 个共用生成来源的直接样本数仍为 66 个。本批 34 项高亮检查通过。规则表首次检查发现英文卡牌夹具少了本牌，按 HSJSON 256589 补入后，失败项单独复核通过。

### 血顶战略家的装备条件、法术发现与弃牌记录

- 血顶战略家（`TRL_349`）的战吼要求己方已装备武器。手牌与牌库中的武器、能装备武器的牌现在使用次描边，已装备武器使用主描边。只加英雄攻击力的牌不会触发。螳螂妖先驱（`BE_169`）、雾帆劫掠者（`CS3_022`）和武装战士（`WC_024`）也按实际装备判断各自的战吼。英雄信息还没到达时可按已公开的控制方识别武器。有未知场上实体且未见武器时，装备状态保留为未知。
- 对照 Firestone 第 516168–516180 行的血顶战略家和第 440835–440836 行的武器选择器。对两端的控制方、区域、卡型和装备效果核了 96 种组合。在对手法师发现法术的受控结算中，标准两端的 56 个卡号一致，竞技场和地下竞技场各 49 个卡号一致。狂野 HearthMate 显示 219 个卡号，Firestone 返回 233 个。逐一对应多出的 14 个印刷版本，其简中名、类型、费用、卡文和机制一致。武器被摧毁、对手换成术士以后，历史仍保留这次法师发现的法术池。
- 修复对手已公开的生成牌从手牌直接进入墓地后，来源行丢失实际结果的问题。只有能核实来源实体和原出牌动作时，才将弃牌加入该次已公开结果。四种赛制的受控回放中，寒冰箭被弃掉后可从第一次血顶战略家的详情查看，第二次空手打出没有发现结果。同名来源实体不同的弃牌另有回归用例。
- 标准归档 `eb7e48ed` 中，手持火炮实际经历装备和耗尽耐久。将血顶战略家加入这段记录后，两种窗口尺寸都能在悬浮期间更新装备高亮，发现池由空变为 48 张牧师法术、再变回空。150 份归档和六份安装目录日志均未找到血顶战略家本身实际打出的记录。
- 127 条卡牌服务高亮登记中，106 条已按原卡号接入，1 条由同名版本规则覆盖，4 条由牌库条件入口覆盖，16 条待接。随包高亮规则共 807 条。固定的 345 个共用生成来源仍有 66 个取得直接样本。覆盖本批改动的五组检查共 139 项通过。

### 火炮长、克罗雷船长和手持火炮

| 来源 | 悬浮时能看到什么 | 核对依据 |
| --- | --- | --- |
| 火炮长（`CAP_107`） | 战吼将一张 1/1 火炮手加入手牌。同侧已知手牌、牌库和场上同名火炮手用次描边。对方打出火炮长时，只有新手牌的生成动作和创建者实体吻合，才把对应暗牌标为火炮手。 | Firestone 第 516698 行。标准天梯归档 `ce5b996a` 第 2103–2108 行，火炮长 63 生成手牌 98。另一张火炮长 41 生成 105。第 4734、4849 行分别翻明 105 和 98，两者均为 `CAP_107t`。另一局 `cd015f9f` 第 2005 行可见火炮长 44 生成的 91 号手牌。 |
| 克罗雷船长（`CAP_106`） | 战吼召唤两个火炮手。场上同侧火炮手用主描边，手牌和牌库中可部署或能提供火炮手的牌用次描边。已观测到沉默时，相关场上火炮手降为次描边。 | Firestone 第 516710 行的召唤池为 `CAP_107t`，随包静态卡图已有此关系。归档 `078550bf` 只找到一次揭示，缺船长加成下额外射击的直接实战样本。 |
| 手持火炮（`CAP_103`） | 英雄攻击后指挥己方火炮手开火。悬浮时可定位场上的火炮手，手牌和牌库中能提供它的牌另用次描边。迪菲亚炮手不会被选中。 | Firestone 第 521280 行只扫描手牌、牌库。标准归档 `eb7e48ed` 第 11322 行有装备动作，该段没有己方火炮手。场上多副本、换区、沉默、另一方同名随从及我方手牌反查用受控局面核对。 |

384 组输入直接运行了 Firestone 原选择器。将同一局的手牌、贴牌标记和详情送入构建后的悬浮层，在 1920×1080 和 1366×768 下，两个位置都逐张显示火炮手，两张打出后相继清除。沉默后的火炮手能否在武器命令下实际开火，仍缺结算样本。

127 条服务登记中，105 条按原卡号匹配，1 条复用同名版本，4 条走牌库条件入口，余下 17 条。随包高亮规则共 806 条。345 条共用生成规则中有直接样本的仍为 66 条。72 项高亮和牌库检查、33 项规则表检查通过。

#### 37.2 手持火炮的攻击和伤害记录

暴雪在 37.2 修复手持火炮 `CAP_103` 可能触发全部回合结束效果的问题。`255790` 与 `258741` 的中英文手持火炮、火炮手、火炮长和克罗雷船长牌面一致，火炮手牌面仍写回合结束造成 1 点伤害。11 月 14 日 `255790` 的标准原局里，玩家 2 装备 3 攻 2 耐久的火炮，随后英雄 66 打出 6 点致死伤害，武器消耗 1 点耐久。这次攻击没有公开火炮手射击的结算。37.2 原局待核同次攻击中的火炮手射击和同侧其他回合结束效果。 [暴雪 37.2 修复公告](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [标准原件](https://hsreplay.net/replay/TmLvBUp7Nd5eKV7miGUy29) · [双语牌面对照](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/versioned-card-faces.json)

原 XML 的 `meta=1` 明确给出伤害量和受击者。转换器此前原样写入 `Meta=1`，生产回放仍更新生命和耐久，但没有发出伤害事件。现将伤害、治疗、拼点和历史目标的已知数字枚举写成对应名称，保留已有文本和原始目标。原件前后仅 61 行的元数据名称变化。`258741` 双语入口均读回攻击者 66、受击者 64、6 点伤害，以及相同的装备和攻击事件。转换 13 项断言及伤害、护甲和高亮的 83 项核心测试通过。 [HearthSim 枚举](https://github.com/HearthSim/python-hearthstone/blob/master/hearthstone/enums.py#L2173-L2181) · [转换对照](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/metadata-conversion.json) · [修前生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/before.json) · [修后生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/after.json) · [核心回归](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/core-targeted.log)

XML 省略 `infoCount` 时，转换器现按实际 `Info` 子项数写入，显式计数继续保留。211 份公开原始档案的 25 条数字拼点元数据中有 24 条缺少显式计数。构建 `13921` 的一份历史原件从未读回拼点变为读回两次共四张牌，实体 88–91 的控制方和牌库区域均可核对。该原件未写赛制。`255790` 火炮原件有明确计数，增加回退后转换内容逐字节一致。 [历史原件](https://hsreplay.net/replay/99qwPPa36knxqbxgHJrHqa) · [四张牌的回执](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/joust.json) · [档案统计](../target/codex-firestone-continuation/actual-evidence/dec3-hand-cannon/raw-archive-metadata-counts.json)

`250339` 地下竞技场金标原件补齐历史开火链。第 7178 行装备 3 攻 2 耐久的手持火炮实体 24。第 8928–9032 行英雄 66 命中对方英雄 68，生命从 13 降到 10，火炮掉 1 耐久。随后火炮手 101 和 127 各造成 1 点，敌方随从 65 从 5 血降到 3 血。第 9342 行实际结束回合后，同两名火炮手又把该随从从 3 血打到 1 血。`258741` 中英文生产回放均读回这些数值和实体。两构建的手持火炮、火炮手及四张相关牌的牌面字段一致。现版尚待一份同侧另有回合结束效果的武器开火原局，核实服务器修复。 [地下竞技场原件](../fixtures/golden/power/real-arena-underground-2026-09-10/input.log#L8928) · [历史原件与双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-cannoneer-trigger-372/observations.json)

同一地下原件的两次钩手拖曳 `CAP_105` 都实选火炮长 `CAP_107`。第 2779、4556 行给出不同选项实体 88 和 105，两次各自召唤两名火炮手。用同一原件换到对手视角复跑，已用牌详情分别保留最近两名与较早两名。此后实际开火的 101 和 127 分别来自火炮长。 [两次选择及已用牌回执](../target/codex-firestone-continuation/actual-evidence/dec3-cannoneer-trigger-372/cannon-hookhand-proof.jsonl)

### 抽牌、揭示和从牌库召唤

- 神圣石索（`JAIL_377`）的第一抽可以抽到任何牌，抽到 2 费及以下才再抽一张。标准归档 `1e30aaac` 第 21874 行用同一来源键保存的实际卡组码还原，6 种剩余牌满足门槛，另 7 种只有第一抽。第 21896 行揭示癫狂元素，卡面 3 费。构建后的悬浮层在 1920×1080 和 1366×768 下均按这两组描边，出牌并移开悬浮后清除。
- 星界之泉（`BE_251`）抽到非随从时刷新两个法力水晶，随从仍可抽。尖塔保安（`JAIL_379`）揭示法术，只有 5 费及以上才造成伤害。两张牌均以主描边区分能触发奖励的候选。标准归档 `61cd31c4` 第 8499 行开始使用星界之泉，暗牌只记录可见的移区；`bccd37c2` 第 11720–11721 行尖塔保安战吼直接结束，缺公开揭示及伤害样本。
- 血色招募者（`JAIL_516`）和援军光环（`JAIL_327`）的召唤池和协同描边共用库中逐副本费用。使用库内实际报告的 COST，未观测到改费的普通牌按卡面计算。牌名相同但门槛结果不同的副本在已知实体行分别标示，合并行不会把一种结果套在全部副本上。未知星舰费用不会按零费算入召唤池。
- 标准归档 `ed024895` 第 8410、8462 行，招募者从牌库拉出紫色珍鳃鱼人和血色斗士。第 8545 行从对手已用行点开能看到两张卡。光环在奥秘区自己的触发块内招募随从，牌的创建者可以与光环无关。`5878d909` 第 18844 行和 `b98eb7f5` 第 9061 行分别开始召唤典狱官玛维和火羽精灵。两局均为我方光环，把同一事件流按对手视角送给追踪器，详情保留对应的后续召唤。敌方真实视角及竞技场、狂野同屏仍待观察。
- Firestone 19.3.2 的五个原选择器实算了 1,800 种来源、区域、卡型、控制方和实体费用组合。127 条服务登记中，102 条按原卡号匹配，死亡之花践踏者的核心版通过 REV_310 的别名规则匹配，另有 4 条由牌库条件入口提供，20 条待补。随包规则共 803 条。这五条属于协同服务，345 条共用生成规则的直接样本数仍为 66。
- 71 项高亮与牌库回归通过。同版本卡库补入两张此前未收的规则夹具，更新登记数量后，33 项规则表一致性检查通过。前端清单及程序旁的规则文件已核对。

### 魔网地图的生成池、升级和协同

魔网地图（`MEND_505`）给三张魔网，随后选择一项升级。悬浮时，迸发魔网、晶化魔网和魔网枢纽用主描边，同侧手牌和牌库中生成或强化魔网的四种牌用次描边。悬浮我方手里的魔网也能反向标出配合的地图。对手已用牌的历史详情保留当次结果，当前手牌的协同单独计算。

- Firestone 的服务在 529922–529930 行登记，440975–440996 行的选择器除七个指定卡号还接受英文名含 Leyline 的卡。在双方、三个区域和十种卡面上执行了原选择器 120 次。英文卡面会误亮魔网操控者和魔网蜘蛛。两者均不参与这套魔网效果，HearthMate 按卡号排除。升级选项“导通”不会被列为获得升级的法术。
- 地下竞技场实战归档第 9805 行，对方手中有三张可受益魔网（实体 134–136）。两次选择“导通”后减费依次为 2 和 4。到第 10942 行，手里符合条件的只剩 134、135。
- 在同一归档帧另加入四张可控的我方手牌，向构建后的悬浮层送入地图的悬浮信号。1920×1080 和 1366×768 均显示三张生成卡图，晶化魔网主描边、秘魔刃豹次描边，地图自身和魔网操控者均未描边。此项为受控悬浮。
- 127 条协同服务登记中，98 条有直接规则，4 条由牌库条件入口支持，25 条仍待补。当前随包有 798 条协同规则。随包规则与源码文件哈希一致。

### 魔力行者的单张亡语魔网

魔力行者 `MEND_501` 的亡语随机获得一张魔网。暴雪卡面列出的三张相关牌为迸发魔网 `MEND_500`、晶化魔网 `MEND_502` 和魔网枢纽 `MEND_504`。`255790` 到 `258741` 的中英文卡表中，这四张牌及魔网地图的牌文、费用、身材和机制字段一致。 [暴雪卡面](https://hearthstone.blizzard.com/en-gb/cards/123496-ley-walker/) · [双语卡表比对](../target/codex-firestone-continuation/actual-evidence/dec3-ley-walker/face-snapshots.json)

`255790` 标准天梯原始 `Power.log` 第 60133–60142 行中，对手实体 56 的亡语复用魔网地图的特效，目标数为 0，无位置记录，创建了暗牌实体 117，`DISPLAYED_CREATOR=56`。第 61600–61621 行公开同一实体为魔网枢纽，牌面报告 1 费并补齐创建标签。补登记前，手牌遗漏来源和候选。补登记后，暗牌显示魔力行者与三张候选，身份和费用等同一实体公开后才确定。该次亡语详情只记录实际入手的魔网枢纽。魔网地图继续用自身三个目标槽定位产物。 [修前原局回放](../target/codex-firestone-continuation/actual-evidence/dec3-ley-walker/native-before.json) · [修后双语原局回放](../target/codex-firestone-continuation/actual-evidence/dec3-ley-walker/native-after.json)

`258741` 的标准、狂野、普通与地下竞技场共 56 组双语受控查询和回放通过，覆盖双方候选、错实体、缺创建者确认、两次亡语取得同名牌及揭示后显示日志报告的手牌费用。`hm-core` 和 `hm-golden` 全量 1,695 项通过，5 项沿用原忽略标记，严格 Clippy 通过。12 月 2 日发布的魔网法录像所附牌表含魔力行者，录制构建仍未知，37.2 同次具名原局待补。 [双语四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-ley-walker/controlled-production.json) · [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-ley-walker/core-golden.log) · [Clippy 回执](../target/codex-firestone-continuation/actual-evidence/dec3-ley-walker/core-golden-clippy.log) · [录像线索](https://www.bilibili.com/video/BV1Ab1YzaEWb/)

### 发现一张入手、另外两张洗入牌库

旧版能列出传奇商贩的发现池，但漏读了选择日志中随后公开的三个选项。在卡面、选择编号、创建者、控制方和实际去向都吻合时，对手手牌现可显示选中的卡。点击对手已使用的来源牌，可以分别查看本次选入手牌和洗入牌库的卡面。同名牌再次打出后，较早一次的结果另列。两张洗入牌的先后顺序仍未知。

| 模式与来源 | 选择结果 | 洗入牌库 | 可复核的位置 |
| --- | --- | --- | --- |
| 狂野，对手第一次传奇商贩 | 基尔加丹，进入手牌实体 113 | 大检察官怀特迈恩、魔像师卡扎库斯 | 归档 `f7554b1e` 第 2399 行，来源实体 22 |
| 同局，对手第二次传奇商贩 | 德雷阿佳丝，进入手牌实体 137 | 山谷之王穆克拉、玛瑟里顿 | 第 6105 行，来源实体 12。第 7551 行揭示同一实体，第 7647 行发布离手事件，第 7650 行手牌栏已经移除它，商贩历史仍保留选择结果 |
| 标准，我方跳脸惊吓 | 下水道小鬼，选项实体 117 直接进入手牌 | 小鬼地狱火！、莫尔葛熔魔 | 归档 `802f3fd3a0c7` 第 6085 行，法术实体 109 通过黑暗之赐代理 114 结算。此局验证我方解析，对手视角仍缺实盘 |

在构建后的悬浮层中按归档顺序点击商贩行并保持弹窗打开。1920×1080 和 1366×768 下，第二次结算均更新了三张本次结果，同时显示第一次的三张卡和一份 331 张发现池。两张来源原已有直接样本，345 个来源的实战覆盖仍为 66 个。82 项定向检查通过。两窗口启动检查通过。

### 对手场面和牌库中的两个效果

- **腐败警员（CAP_401）**。战吼把对手牌库中的一只卧底小鬼移到库顶，并使它获得 +2/+2。Firestone 517534 行还会描边已在对手手里的小鬼。HearthMate 用主要描边标示库内候选，用次级描边标示手中已知的小鬼。结算时用“钱财打点”附魔的实际目标定位到具体库牌。受控局面已从打出、附魔追到库顶及出牌详情，150 份归档未找到腐败警员本身。
- **陷害（CAP_403）**。Firestone 520482 行分别选择对方场上的随从和牌库中的随从。HearthMate 将场上的随机消灭候选和库里的发现候选分别用主、次描边表示，排除已观测到休眠或濒死的实体。查询对手已使用行时，只列该次效果标记消灭的目标和能证实的置顶结果。临时选项须属于本次选择，链接指向另一侧仍在库里的实体；双方已公开的卡名若冲突则作废。选择的临时实体不会作为真正的库牌入账。
- 本机归档 `6b760dbf` 第 25444 和 25454 行，对手实体 37 的同一次陷害标记两只“奥拉基尔的灌能之手”（248、250，卡号分别为 CATA_153t1、CATA_153t）。第 25468 和 25482 行两者进入墓地。第 25715 行选中临时实体 264，日志未提供可用于识别库牌的链接或卡名。第 25736 行的已使用卡牌面板中，点击陷害可见两张灌能之手。受控场景另验证公开链接完整时的置顶结果、同一实体再次打出与未在本次候选里的选择。
- 两张牌的 Firestone 19.3.2 选择器按双方、四个区域及三种参考卡面实际执行 96 次。出牌面板用桌面追踪器生成的归档帧，在 1920×1080 和 1366×768 的打包前端上点击核对。
- 127 条协同服务登记现有 97 条接入规则、4 条经牌库条件入口提供、26 条仍待接。随包协同规则共 797 条。规则夹具从同版本 HearthstoneJSON 补上 10 个漏收卡号，原有事实保留。[逐项登记](firestone-card-service-highlights.tsv)
- 程序旁规则与源码一致。回合跨越、英雄身份和其他卡的全仓回放差异仍按下文单列。

### 对手牌库复制与影魔减费

结晶预言者（`UNG_032`）的亡语从对手牌库复制一张牌。Firestone 517779–517790 行将悬浮选择器和生成池都绑定到使用方的另一侧牌库。现在从我方悬浮取对手牌库，从对方悬浮取我方牌库。对手复制时，即使我方没有导入牌表，已公开的在库副本也能列出。候选卡图按牌名对应的卡号去重，隐藏张数按实体扣减。导入牌表与日志总数相同，但任一已公开牌的副本数超过导入牌表中的剩余张数时，回退到公开副本。抽空行、原型推测行均不能作为在库事实。

受控局面用实际卡库和桌面版追踪器构造。悬浮我方预言者时，对手有一张已知寒冰箭和一张未知牌。反向悬浮，对手面对我方两张已公开的火球术与一张未知牌，两道描边对应一张火球术卡图。导入一张寒冰箭、一张变形术时，两张导入牌均可亮。一旦第二张牌也被揭示为寒冰箭，变形术的描边消失。150 份归档中没有这张预言者的 `GameState.DebugPrintPower` 记录。

被奴役的影魔（`JAIL_434`）有两种关系。Firestone 519185–519188、440736 行按印刷机制 `COPIES_FROM_OPPONENT` 选择同侧手牌、牌库中的复制来源，91465–91467 行从这些牌反查七个搭配卡号。HearthMate 用次级描边表示影魔的复制来源，另按实体用主要描边标记实际上会减费的当前手牌。识别依据包括开局复制的创建者与副本、出生时同一张牌的跨控制方复制链接，以及四种只复制对手牌的效果中能够确认的直接创建动作。确实会减费的牌和能产生复制牌的牌各自展示。悬浮我方复制来源可反查上述七个已登记的搭配卡号。

- 本机归档 `bccd37c2` 第 8625 行，影魔还在我方手里；第 12730 行，同一实体 148 已在场上。两次悬浮均只亮滑行者巨怪（实体 67）、克苏恩，帝国之眼（实体 73）。旧详情还列了心灵扫荡者（实体 46），它的卡文是使用过复制牌后造成伤害，本次亡语没有给它减费。第 12759、12787 行两道附魔分别挂在 67、73 上，第 12774、12802 行费用由 6 降至 5、10 降至 9。
- 本机归档 `da3f9236` 第 21742 行，对手的影魔实体 211 可查询，公开的减费目标是穆格·兹伊（实体 64）。第 21836 行附魔挂在 64 上，第 21851 行费用从 6 降到 5。另有未公开的附魔对象，记牌器不显示猜测的卡名。
- 两局归档帧均在 1920×1080、1366×768 的已构建悬浮层上检查。悬浮信号由浏览器送入。两条服务登记独立于 345 个共用生成规则。目前 127 条中 95 条有协同规则，4 条由牌库条件入口提供，28 条仍待接。随包协同规则共 795 条。[剩余取证边界](../bug.md#b003-d63-协同高亮仍需逐牌来源区域或实体证据)

分别以双方为来源，让 Firestone 19.3.2 的两个原始选择器遍历参考卡库里的 36,391 条记录、双方手牌、牌库、场面和墓地，共 16 种区域组合。使用无附魔的参考卡面。影魔选择器命中 56 个复制来源，原随包标签表少 22 个，包括两个构筑衍生版本的望远镜（`ONY_005ta10`、`VAC_464t10`）以及战棋、冒险等模式的专用卡。现已按上游标签补齐。56 个卡号的 dbfId 均与随包中英文快照一致。预言者只命中另一侧牌库，动态候选和猜牌两个原函数均把两张同名已知火球术合成一张候选卡面。

主窗及悬浮层均返回就绪。

### 毁灭的牌库协同与打出详情

「毁灭」检查同侧牌库底部三张，召唤其中的恶魔。Firestone 19.3.2 的服务在 514993–515001 行选择牌库内的恶魔随从，90738 行从恶魔反查来源。HearthMate 按公开的牌库位置追踪具体副本，未知顺序的大牌库不描边。抽走已知最底一张会改变候选，洗牌或重连时撤销旧顺序。已公开但没有顶、底标记的我方副本在“牌库中其他已知牌”分组显示。反向查询要求悬浮的副本仍可确定在底三张内。

150 份本机归档中找到三局打出记录。旧版两局漏掉了四次从牌库直接上场的召唤。小鬼奶奶由小鬼马仔创建，“当次实际召唤”应归给后来打出的毁灭。新版在 `269fc688` 与 `5e05f78e` 各列两张小鬼奶奶（8/8）。`f36222` 同段清场触发了凯洛斯的蛋的亡语，毁灭的直接召唤结果为空。已使用行保留当时的结果。

`5e05f78e` 第 21400 行公开了对手手牌实体 141。用该归档帧驱动构建出的悬浮层，在 1920×1080 和 1366×768 下均只描边牌库副本 184、185。第 21799 行点击对手已使用行，两张小鬼奶奶均有卡图，原先两道牌库描边已清除。悬浮信号由浏览器送入。

牌库牌行开始携带实体号后，修复了海关执法者的同名副本问题。旧逻辑只要发现两张同名牌的来源不同，就会把整组描边撤销。现在只描边能证明并非起始牌组成员的那张。解析器场景中，对手初始牌库实体 27 与对局中生成的实体 128 同名，两张均被公开，结果只标记实体 128。该例是受控回归场景。

新版已知牌行带稀有度，空牌表也能显示公开副本。对局原始牌行检验之外，浏览器另注入一张有稀有度且位置为 2 的我方已知牌，核实它在空牌表时仍单独显示。两个窗口尺寸均进入“牌库中其他已知牌”，费用格为稀有品质样式。随包高亮表与工作树源文件一致。协同规则 25 项、倒转牌库 13 项、重连 15 项、契约往返 15 项通过。

补完「毁灭」时清单共 127 行，93 行有协同规则，4 行通过牌库条件入口，30 行仍待核实。随包协同规则共 793 条。345 个共用生成规则的实战取证单独计数，本项新增的三局属于协同与召唤记录。

### 我方手牌悬浮与协同高亮

核对 Firestone 主包中同时声明 `cardIds` 和 `selector` 的卡牌服务对象，按卡号列出 127 条登记及其源码行。本轮补 42 条来源规则，随包协同表由 750 条增至 792 条。普通版与核心版共用规则时清单保留两个登记行。这批修改完成时，127 行中有 92 行能找到规则，另 4 行由牌库条件入口提供结果，其余 31 行逐项写明尚需核对的条件。这个统计只覆盖此次提取到的服务对象。其他入口及游戏内验收单独跟踪。[逐项清单](firestone-card-service-highlights.tsv)

原漏接点可在标准对局 `61cd31c4` 第 10869 行重现。我方实体 137 为机灵的即兴舞者。此前能显示六张法师奥秘，七张手牌的协同描边却全为空。Firestone 第 531052、531059 行分别定义生成池与同侧法术高亮。新版悬浮舞者时，暗言术：毁、焚火林地和操控时间亮起。圣杖埃提耶什、圣地卡拉赞和传送门卫士均不亮。六张奥秘与三张协同牌各有独立卡图区。

本轮另有 15 条规则按 Firestone 反向入口核实。悬浮上述三张法术中的任意一张，准确描边手里实体 137。切到武器、地标或无关随从，描边随即清除。同名手牌按实体区分。需要实际费用的手牌只使用已观测费用，可靠牌库中的未来搭配使用次级描边。浏览器顺序悬浮七次，1920×1080 和 1366×768 结果一致。对局数据来自本地归档，鼠标悬浮信号由浏览器夹具送入。

程序旁随包规则与源文件的 SHA-256 一致。主窗和悬浮窗启动回执为 `review-highlight-final-startup.txt`。规则登记、有效目标检查、实体进出手牌及奥秘来源回归均通过。

**机灵的即兴舞者与对手已使用区。** Firestone 531044–531057 的两个入口都按法师、法术和奥秘机制筛选。标准对局归档 `61cd31c4` 中，实体 29 的战吼生成两个隐藏奥秘。实体 317 在第 36766 行公开为秘法误导，实体 318 在第 37183 行公开为无穷烈焰。两张均在双方的六张候选内。点击对手已使用区的舞者，可以在原面板中先后看到两张确认结果。这是原先逐卡表未收进的一个来源。累计出牌结算与公开产物的关联由 85 条增至 87 条。

这次还用同一段回放复现了来源被纠正后的显示错误。原版详情会保留已被公开标签否定的归属。现按生成动作和产物实体撤回该条关系。第二次打出同名来源时，前一次已揭示的牌进入较早出牌组。随后收到冲突标签时只撤回对应的奥秘。同次战吼另一张奥秘正常显示。仅在奥秘离场后插入的标签不会改写已结束的结算。第二次出牌和标签冲突是定向插入的对照场景，原始对局的两次揭示均保留。在 1920×1080 与 1366×768 下点开已使用行、保持面板打开，五帧的分组、卡名及六张候选均一致。

此次也修复了重连字段检查仍引用旧名字 `murozond_reveals` 导致核心测试目标无法编译的问题。实际状态 `murozond_members` 在断线时清除。字段完整性检查和奥秘归属回归均通过。本轮验收使用归档与浏览器，未观察到运行中的炉石客户端。

**尤格-萨隆的崛起与对手手牌。** 150 份归档出现 23 次对手手牌变形。四张玉莲幸运币保留了原牌面 0 费，另外十九张变形前费用未知。新版在手牌下方及侧栏标出「原0」。鼠标悬浮后可展开按原牌面推算的 85 张标准三费法术，包含实体 192 后来公开的赤红汲取。当前费用和原牌面分别展示。只凭宝箱的显示创建者不会重新标币。两个分辨率均通过实际前端核验。定向连续结算另证实，艾雅再次转化同一手牌时，原法术池及费用会撤销。桌面启动结果为 `review-ascent-final-startup.txt`。本轮未观察到运行中的炉石客户端。

| 实际入口 | 本轮发现及处理 | 核验到的行为 |
| --- | --- | --- |
| 对手暗牌生成池 | 追踪器能按实体算出候选，但宿主清理来源卡的静态衍生物时也丢掉了该候选。改为保留已经绑定到这张暗牌的动态池。出生动作与后来显示的创建者冲突时，继续隐藏无法确定的关系。 | 宿主测试检查最终回包。核心用相同卡号、不同来源实体、不同职业的结算分别核对。 |
| 对手已使用行 | 将点击公共牌行与普通对手侧查询区分。行重建时用同区域、同卡号重新定位面板。关闭尚未返回的暗牌查询会撤销它。 | 最终前端在 Edge 中重放第 103500、103556 行。同一面板从「当次生成的已揭示卡牌」更新到「较早打出时生成的已揭示卡牌」，两次详情请求，73 张候选仍可查看。见 本机归档记录（不入库）。 |
| 奥秘、卡组与设置 | 奥秘条件保留手牌数未知状态。旧对局帧缺竞技场牌表位置时能解码。卡牌、留牌、悬停和选秀字段补入类型化往返样本。 | 916 项前端检查全部通过。构筑卡牌行为 20 项、规则表 33 项和契约往返 15 项通过。 |
| 美味奶酪 `VAC_955t` | 高费随机召唤使用直接上场的巨型禁配。扎罗格的王冠保留发现池中有实际观测的巨型。 | 对奶酪的处理依据是随机直接上场规则。暴雪曾修复银色神官帕尔崔丝从随机召唤中拉出巨型的错误。本地奶酪实盘只覆盖低费，尚缺高费同屏实例。[暴雪 28.2 补丁说明](https://hearthstone.blizzard.com/en-us/news/24008697) |
| 酒馆随从机制 | 生产卡库和回放卡库共用同一份按版本限定的机制补充，去重后再返回。 | 两套卡库的随从池与追踪器画面数据对拍通过；旧战棋金标中的等级范围另行核对。 |

本轮以当前桌面版所链接的追踪器和卡库重放本机 6 个日志目录，共 24 局。11 月 15 日新核对 7 批三选一，HearthMate 按牌名全部命中，Firestone 两个回调逐卡号命中全部 21 个选项。标准三选一累计 6 个新增批次。地下竞技场新增的 1 批来自游戏版本 255790，对比卡库为 256589，单独记录。

345 个共用来源里，66 个有直接样本，279 个缺直接样本，3 个有游戏窗口证据。累计 104 批构筑完整三选一均进入两端候选。56 个来源在固定输入下仍有至少一种候选差异；是否符合卡文按原逐卡记录判断。

**半稳定的传送门与机械侏儒向导。** 从 150 份压缩回放重查此前缺直接样本的来源，按原始卡号、结算块、创建者实体、产物实体和入手区域筛选，补入以下两条。公开主池产物命中累计 424 条。此前单列的地下竞技场三选一仍只计一次，构筑完整三选一仍为 104 批。

- 半稳定的传送门 `TIME_000`。标准休闲，双方都是萨满。归档 `ac93503e` 第 9370 行的实体 125 施放传送门，第 9372 行创建无穷永动机 `TIME_043`（实体 130），第 9388 行明确创建者为 125。费用由 6 降至 3，见第 9420 行。无穷永动机同时命中 HearthMate 的 791 张和 Firestone 的 792 张标准候选。唯一差集是既有禁配项 `BE_014`。后续维持时间线和回溯时间线属于回溯操作选项。
- 已锻造的机械侏儒向导 `TTN_076t`。地下竞技场牧师，归档 `36e6863a` 第 14217–14219 行的三选一为飞车劫掠、神圣新星和夜影花茶。第 14313 行选中神圣新星（实体 169），第 14336 行确认附魔挂在 169 上，第 14349 行费用由 3 降到 0，第 14355 行入手。两端的 41 张候选均含选中的牌。此为已有跨版本三选一补齐选中、减费及入手的直接证据。对局版本 255790，候选卡库 256589。

12 条公开创建事件中只采用这两条手牌产物，其余十条是附魔、中介、回溯选项或另一个效果召回的随从。仅在牌库中见到、仅打出来源、或两版同名而卡号不同的记录，均未据此增加覆盖数。

桌面构建的 345 个来源各用 11 个职业和标准、狂野、普通竞技场及地下竞技场基线实算，共 15,180 组。两端按候选牌名一致的组合分别为 3,468、3,219、3,544、3,544，每种基线共 3,795 组。狂野有 197 组虽同名，卡库原始文本不同。逐项核对 Undercity Huckster、Acolyte of Pain、Hematurge、Lord Jaraxxus 的同名版本，差异来自多余的排版符号与内部代理标记；显示卡文、攻血、费用、类型、符文和机制字段均一致。保留原始卡文和逐职业结果供复核。

执行 Firestone 的静态衍生关系导出后，得到 2,160 个来源、5,091 对去重关系。6 对是来源指回自身。余下 5,085 对中，原随包表漏掉姆诺兹多 `TOT_332` 的 34 对。该牌先取得一位随机传说随从和整组配套牌。Firestone 展开 9 组候选，排除布洛克斯加和迦罗娜的组合。提取器现按解包中实际写出的组合及排除条件取牌，随包表也补齐 34 对。34 张是所有可能组合的并集。本轮桌面构建链接的卡库重新提取了整个包，和随包表的 2,155 个来源及 5,085 对非自引用关系一致。双方生成池和静态衍生详情均覆盖 34 张，有明确入手结算的对手暗牌也通过解析器回归。本机实战取证缺口见 [B004](../bug.md#b004-对手生成候选与-firestone-1932-的实战差异)

对手手牌现在按姆诺兹多的实体号和每一次 POWER 结算分别记录。以艾萨拉为例，她公开以后，同批两张未知牌各显示两个地标；某个地标再公开，另一张才显示唯一剩余地标。直接明牌入手也能收窄其余卡。已有额外实体的批次即使有暗牌移回牌库，也不会恢复唯一身份推断。同一来源再次触发时独立计算。生产解析器场景覆盖了这些情况和创建者冲突。150 份本机压缩回放均无该战吼。

沿同一批组合核对对手牌库推测，又发现艾萨拉女士的原始牌库成员误配成两张抉择选项。卡库和 Firestone 均表明配套牌是两个地标 `TIME_211t1`、`TIME_211t2`，`TIME_211a`、`TIME_211b` 只在打出时选择。已修正对手记牌器的组合推测。

主窗和悬浮窗均已就绪。此文件的主窗和悬浮窗也通过启动检查。本轮未观察到运行中的炉石客户端。

独立读取区移动、换控与揭示事件，115 份单独新增手牌的快照共还原 225 个最终手牌实体，卡号逐张一致。另有 18 条卡库与日志均缺费用的手牌被旧代码显示为 0，现保留费用未知。逐个对比修改前后的 139 份界面实际值，只改动这 18 条，19 条确有 0 费的记录原样保留。Edge 对装配前端验证了三种显示：未知费用为「?」，幸运币为「0」，费用标签已变为 2 的火球术显示「2 ← 4」。

**回放基准仍有差异。** 最终全仓检查剩下 3 个失败目标。事件对拍 261/333，界面快照对拍 197/336，生产战棋卡库对旧快照另有 1 项失败。139 份界面快照中，115 份只有新增的我方手牌字段。72 份事件流的变化涉及手牌离区与张数更新时序、当前英雄、留牌状态和手牌上限。竞技场样本实体 135 的「晶化魔网」来自魔网地图的第二个公开生成槽位。多奥秘样本中，清算与冰甲的两段动作分属先后两个根块。战棋双打样本中，移出游戏的附魔从最后战斗阵容移除。已有回放基准与本轮导出的实际值分别保存。同屏实战及剩余逐卡差异仍待验收。

### 癫狂元素按出牌时攻值给出的法术

150 份压缩回放经过生产解析器后，癫狂元素有 104 次出牌（对手 18 次），奥拉基尔，风暴之主有 27 次出牌（对手 4 次）。这批日志中，两张牌都没有同一实体回手再打。回放来自已有对局，其中包含先前长日志覆盖的场次。

- 对手的 18 次癫狂元素都能定位到出牌序号、入手实体和结算时攻值。三次 5 攻时，HearthMate 的已使用行和 Firestone 的 `dynamicPool`、`guessInfo` 均返回相同的 37 张 5 费法术。后来公开的实际结果分别是晶化魔网、苦涩结局、大地庇护。18 张产物里有 14 张后来公开，14 张均在原池，另外 4 张没有观察到身份。
- 用空起始牌表调用 Firestone 原函数，18 次里的 15 次按牌名完全一致。另 3 次都是 2 攻，由牧师打出。两个不同的对局都在开局观察到裂魂者阿扎莉娜创建牌库实体，之后该实体公开为天空之墙哨兵。无牌表输入按牧师职业保留灌注，排除兆示。如果只把这一张哨兵作为已知牌表传给 Firestone，则放行兆示，排除灌注。HearthMate 保留该职业默认的灌注，以及实盘已证实的兆示；127 张恰为两次独立查询的并集。这三个差异出现在两场对局，其中一局有两次出牌。完整已知牌表与仅知道一张开局牌仍分开处理。
- 修复生成后换英雄会改写历史候选的问题。用归档 `3827739e` 第 4345 行的真实牧师 2 攻结算，随后单独注入换成萨满的事件，旧版候选从 124 错增至 127，多了邪能灌魔、暮光祭礼、能量仪式。修复后同一张暗牌、已使用行与生成奥秘都按入手时记录的英雄职业筛选。相同来源实体回手再打时，新产物用新的职业。注入后的旧候选维持 124 张，20 项来源回归通过。重新播放上述 25 张实际入手记录，候选与公开结果逐项一致。真实换英雄后重打的样本仍缺。
- 该文件通过主窗和悬浮窗启动检查。
- 用归档 `20c51a3bb7` 的第 16902 行生成已使用行和详情，送入本次构建的前端。Edge 中点击锁定的对手癫狂元素行，面板显示 37 张卡面；送入第 17132 行的身份揭示后，原面板增加一张「晶化魔网」，37 张候选保留。这次浏览器核查使用回放生成的详情作为桌面接口回包。游戏内两个程序同时运行的验收仍待完成。
- 奥拉基尔的 4 次对手出牌定位到 7 张入手实体，随后都公开并按牌名命中本次候选。上述 25 次有入手实体的记录均为标准。

### 洞见之子的符文候选与实际发现

此前对手手牌已从 62 张收窄，但点击已使用的洞见之子仍显示 62 张。现在两个入口共用生成当时的职业、符文和手牌实体。回手重打或打出另一张洞见之子时，按各自的出牌序号保留后来揭示的结果。创建者冲突时撤回对应实体的归属。

查过 150 份压缩回放，其中 7 份标准对局有可归属到对手的有效样本。12 次出牌、18 次符文特效按卡号核对 Firestone 的 527197–527287 行，9 次后来公开的身份全部命中。11 个职业在标准、狂野、普通和地下竞技场四组固定条件下，无符文限制时的候选按牌名均与 Firestone 两个入口一致。洞见之子在 345 条共用规则之外。

归档 `078550b` 第 5262 行有 14 张冰霜候选，第 7824 行第二次出牌有 4 张冰霜＋邪恶候选。用这四帧的生产详情驱动新版悬浮窗，在 Edge 里点击一次已使用行，第 10763 行「焦油狂潮」归入最近一次，第 21047 行「冷暗虚空」归入此前出牌，两组候选仍可查看。21 项来源定向回归通过。尚缺狂野、竞技场实际出牌和当前游戏同屏。

### 归档标准对局中的召唤来源

150 份压缩回放中有 55 个召唤实体符合来源实体、公开创建者和效果块的核对条件，涉及 10 张共用规则来源，全部来自版本 255790 的标准对局。18 个发生在来源打出的结算中，37 个发生在其后续效果中。对照 256589 版本卡库与两端 11 个职业的标准候选并集，43 个产物按牌名可以在双方找到，10 个是钩手拖曳固定召唤的炮手。按职业取并集不能证明当局职业的具体候选命中。

另两个召唤有完整的变形和附魔链。亢祖原为蛙生，压缩回放 `b0acd26d6c` 的 40788、40864、40869 行依次记录变形、`CATA_567e` 公开及绑定，43182–43203 行记录亡语召回蛙生。警卫犬原为烈焰元素，`ef0191700c` 的 18755、18822、18827 行记录相同附魔，20948–20967 行记录召回烈焰元素。两条均应保留在实际召唤区，不能据此向亢祖的法术发现候选或警卫犬的随机亡语随从候选加牌。其余来源已有直接样本，本次没有增加 345 张清单中有直接样本的卡号。

## P0 构筑与游戏内悬浮

| 项目 | Firestone 19.3.2 对照入口 | HearthMate 状态 | 关闭条件 |
|---|---|---|---|
| P0-01 双方牌库、手牌及来源 | `DeckState` 41721，`card-creator-changed-parser` 77220，`opponent-hand-overlay` 311987 | 已有账本、实体号和来源标记。未知卡的卡图受公开信息限制。 | 对照发牌、后手币、普通抽牌、洗回、回手、复制、变身、烧牌、抽到时施放、换边和重连。每次移动核对实体、数量、牌序、来源及是否公开。 |
| P0-02 幸运币与升级版本 | 对手手牌组件 311987，入手身份 80939，`Aya` 的变币 371899–372051 | 开局发币、公开变币目标和固定造币均已接入。固定造币按结算、公开创建者和接收方绑定。艾雅自己生成的币先标为币，同次结算的版本可公开确认时补具体卡图。实盘回放覆盖永恒宝箱、致命贿赂、玉莲帮荷官和艾雅。 | 核对其余造币来源、非玉莲版本、重连与游戏内显示。 |
| P0-03 生成方职业、赛制和禁配 | `filterCards` 2432–2470，`canBeDiscoveredByClass` 2557 | 共用手牌入口已接标准、狂野以及赛季名单可靠的竞技场。逐卡索引已覆盖 729 个 Firestone 推测卡号的登记位置。共用的 345 个已逐项实算两端的职业与四种赛制候选，各来源的候选差异、具名结算与尚缺原局的数量见[逐卡清单的当前汇总](firestone-shared-rule-checklist.md#当前汇总)。 | 逐卡填齐牌面、类型、费用、职业、模式、同组前置、禁配和公开来源。分开记录固定牌号、动态候选、条件不公开及尚未接入的项目。 |
| P0-04 癫狂元素 `BE_870` | 519027 附近，创建时攻值 → 同费法术 | 已使用行保留生成时攻值的候选，并在身份公开后列出对应的实际产物。标准回放有 12 张实际产物，含两张在场揭示的奥秘及同局 2 攻与 5 攻的两次结算。狂野实机已核对我方 2 攻的三选一。 | 待核对同一实体回手再打、一次战吼内出现不同攻值、竞技场候选，以及对手已使用行的游戏窗口同屏。 |
| P0-05 奥拉基尔，风暴之主 `CATA_153` | 514431–514459，创建者 ATK、合法随从最高费、10 费三者取最小值 | 已接公开创建者，以及来源仍在手牌区时的专用生成特效。记录生成时 ATK，确认同一创建者后显示候选和 1 费。对手已使用行的 5 张公开产物已按实盘回放归属。我方手牌没有 ATK 时按牌面攻值及兆示阶段预览。 | 我方 10 攻和对手 4、6、8 攻均有日志回放。还需核对重触发、换边、狂野和竞技场合法池及游戏窗口同屏。 |
| P0-06 洞见之子 `BE_298` | 527197–527285，先给任一符文，按三类特效收窄 | 已接候选并集，并按结算块内的公开创建者标记锁定所选手牌实体。鲜血对应吸血，冰霜对应复生，邪恶对应突袭。 | 已核本机日志 `2026_11_04_20_48_18` 93888–93903 和 `2026_11_01_15_36_15` 341354–341365。归档中 28 段符文特效均有当块关联。按对手出牌和生成的手牌实体分别留存符文、职业与后续揭示。7 份标准对局覆盖 12 次对手出牌。同一实体回手再打已用定向回归覆盖，游戏同屏和其他赛制的直接样本仍缺。 |
| P0-07 时间之沙 `TIME_EVENT_999t` | 527049–527070，`SHATTERED=1` 后按生成方职业查法术 | 258741 双语四模式已核对两种职业晚到碎裂标签、实际揭示及重入手。回溯后的普通法术按对应赛制与职业资格筛选。 | 继续核对当前原局的碎裂或重新变形与游戏内同屏。 [候选与回放](#时间之沙回溯前后的发现) |
| P0-08 卡图浮层、卡背、分支 | `CardTooltipComponent` 110798，`CardTooltipDirective` 111573，`ScrollPoolPinService` 108669 | 生成、抽牌、受影响、备牌、重放与协同都能画卡图。已知张数但身份隐藏时画卡背。对手手牌以标记为锚点，原生悬停以当次光标为锚点。按住可配置的键保留全部候选，在同一面板连续滚动。 | 按相同 DPI 验证两端的贴边翻向、游戏原生卡图遮挡、混合 DPI 跟窗和关闭。真机验证锁定状态下的物理键和鼠标侧键。 |
| P0-09 协同高亮 | `card-id-selectors` 91719，`cards-highlight-common` 95444，`cards-highlight` 95882，`merged-highlights` 96008 | 规则和区域标记已接入。此轮新增礼盒雏龙、冻感舞步、海关执法者、恶兆邪火、泰瑟兰·血望者与受缚之魂的精确证据路径，逐项限制见 [B003](../bug.md#b003-d63-协同高亮仍需逐牌来源区域或实体证据)。 | 分别对照我方手牌、牌库、场上、发现面板和对手已公开实体。用同名不同实体和主次目标验证，不按卡名跨区染亮。 |
| P0-10 留牌统计 | 构筑来源及窗口 97238、97328、97458，界面 292807、293418 | 构筑起手层显示同牌表、同赛制、同队列的本机留牌样本。已缓存的环境卡组可按牌表指纹找到榜单标注的原型，取该原型的对阵与先后手统计。竞技场使用自己的数据路径。 | 精确牌表的云端响应、段位切片实战与同屏验收仍待核对。个人数据当前取活动战绩，Firestone 的补丁时间窗与完整牌表视图仍待对照。 |
| P0-11 奥秘、任务、疲劳与计数器 | 奥秘事件 71076–72057，秘密配置 72590，疲劳 42977 | 奥秘排除入口已做一轮逐类对照。已接武器、实际伤害、实际花光法力、零法力结束回合、成功出牌数及根结算内的响应归属。分项见下文。 | 核对特定死亡、同一动作内两个奥秘连续触发的实际顺序，以及任务、疲劳与计数器。 |
| P0-12 我的卡组、组卡器、环境卡组 | 构筑卡组选择、原型、留牌牌表 275631–276620，牌组与行渲染 248876–250047 | 我的与环境卡组有牌表入口，当前实现的展开、头像、选中态、滚动及导入须在同版验收。 | 行点击展开、动作按钮独立、同名卡组可从牌表区分。按格式和职业过滤后比较首屏、空态、 loading 与键盘操作。 |
| P0-13 悬浮、换肤、通知延迟 | Tooltip directive 111573，主窗口及设置模块见索引 | 已有关闭按钮与提示时限变更，尚未记录与 Firestone 同机的交互耗时。 | 实测对局内首次与再次打开卡牌详情、换肤、连续切卡和窗口跨屏。记录触发到首帧的时间，以及是否重复读卡库。 |
| P0-14 记牌行可读性、对手出牌衍生与拖动 | `CardTooltipComponent` 110798、起源大厅 521247–521254 | 双方卡牌行扩大卡图、加强稀有度底色和卡名描边。点击对手已使用牌打开来源卡及可滚动的整卡候选，锁定状态可点击。起源大厅固定池、癫狂元素及似曾相识的历史候选已回放。对局内拖动面板时不显示英雄、结束回合及手牌区的校准框。 | 复查实战中深浅皮肤、不同窗口宽度、两端同时显示时的遮挡与点击命中。 |

- 11 月 12 日 07:59 构建将卡名背后的稀有度底色延伸到文字中段。点击靠下的已使用行时，候选面板向上展开。900 px 高的 Chromium 场景中，锁定点击起源大厅打开 638 px 高的面板，38 张候选均可滚动查看，关闭后还原点击范围。拖动对手面板 65 px 时区域框节点为 0。浏览器夹具没有来源卡原图，观察到整卡图请求和中文卡名回退。
- 同日起源大厅回放再用于核对浅色悬浮层的可读性。1440×900 场景测得史诗紫色底、1.5 px 卡名描边及约 170 px 的候选卡面宽度。锁定时点出 38 张候选，来源和首张候选的中文整卡图成功解码，滚动能到最后一张。拖动对手面板 65 px 时无校准框，手牌标记拖柄只显示图标。炉石与 Firestone 同屏实战仍待验收。
- 11 月 12 日 11:46 的 Windows 调试版包含窄窗口落位。已使用行两侧都放不下时，候选窗优先在该行上方或下方留出滚动空间。用同一份起源大厅回放核对了 1440×900 浅色和 520×680 深色视口。两处都在锁定时打开 38 张候选，能滚到最后并关闭。宽视口拖动记牌器 65 px，区域框节点为 0。此次夹具未提供整卡图，验证了中文卡名回退。
- 11 月 12 日 17:54 的 Windows 调试版提高了双方记牌行的卡名最小字号、描边及费用数字对比度，稀有度底色在牌名后与卡图渐变过渡。移除了对手手牌校准拖柄、拖动绑定和命中区域。旧版已保存的手牌标记偏移仍可读取。用同一局起源大厅的回放数据在 1440×900 浅色和 520×680 深色视口验收，锁定时点开 38 张候选并滚到最后一张。宽视口拖动面板 65 px，场上有 9 枚手牌标记，校准框和手牌拖柄均为 0。候选图片资源缺席时使用中文卡名回退。

- 11 月 12 日 18:45 Windows 调试版继续扩大卡名字号和卡图露出范围，按稀有度配费用块底色。候选窗跟随点击的具体行切换选中状态。设置里遗留的手牌拖柄提示已删除。起源大厅回放在 1440×900 浅色和 520×680 深色视口均能在锁定时点开 38 张候选、滚动至末张和关闭。先点同名衍生行再点已使用行能切换来源，来源卡和至少一张候选的中文整卡图均成功解码。拖动 65 px 时校准框和手牌拖柄的节点数均为 0。炉石同屏实战待验收。

- 11 月 12 日 20:31 调试版已切换为桌面实际运行的单实例。11 月 11 日截图对应的主仓库开发前端仍有校准框样式，且缺少已使用牌的候选网格和卡行稀有度底色。旧实例运行时会接管新版的启动请求。旧实例正常退出后，恢复原来的关窗入托盘设置。炉石未运行，实战验收仍待进行。

- 已使用和衍生行增加可点击箭头。候选窗锚定该行的可见部分，随面板和滚动更新位置，保留当前卡图区的滚动位置。来源行离开面板可见范围后关闭。1440×900 浅色回放中，锁定时能点开起源大厅的 38 张候选、滚到末张并关闭。解锁后移动面板 50 px，候选窗同步移动，原滚动位置保留。滚走来源行后候选窗关闭。拖动时校准框和手牌拖柄均为 0，原有 9 枚手牌标记仍显示。
- 22:21 Windows 调试版构建完成，22:23 正常退出旧实例后启动新版，恢复原来的关窗入托盘设置。22:24 在同一狂野电脑练习局点击对手已使用的呓语魔典，选中箭头翻转，显示来源牌及 212 张候选整卡。从游戏区域瞬移鼠标直接点击时，宿主首次命中仍可能落在炉石，指针落到卡行后点击成功。
- 22:47 Windows 调试版接入候选窗的游戏区关闭动作。炉石保持前台，在呓语魔典的 212 张候选打开时，按 Esc 可关闭候选窗并照常打开炉石菜单。点击棋盘空白处也会关闭，鼠标动作正常传给炉石。宿主仅在候选窗可见时采样，迟到的关闭消息按编号丢弃。浏览器用起源大厅的真实回放核对旧编号无效、当前编号能关闭并撤销命中。短按使用 Windows 的近期按下标记补偿采样间隔。其他程序可先读取该标记，极短按键仍可能漏采。[Win32 键态说明](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getasynckeystate)

### 游戏内悬停的候选位置和滚动

- 从手牌取目标的候选现在先扣除悬停来源的实体，再检查费用、攻击、机制和候选数量。同名的其他实体继续按牌面条件入池。逐条核对当前规则表的 37 个手牌池来源，覆盖施法、战吼、亡语、超杀与装备后的回合触发。
- 11 月 1 日狂野天梯在第 12570 行的公开手牌里有狗头人幻术师实体 73 和恩佐斯，梦境之末实体 83。旧的按卡号查手牌会把两张都列为候选。新版按来源实体查得的唯一候选为恩佐斯。第 12620 行幻术师进入墓地，第 12625 行开始亡语，第 12626、12641 行确认召唤恩佐斯实体 142、创建者为 73。定向验证还确认有第二张幻术师时保留该候选，第二张离手后移除。
- 11 月 13 日 01:39:40 Windows 调试版已构建并启动。本批手牌候选修正已核对真实日志回放，炉石窗口同屏仍待验收。

- Firestone 19.3.2 在 95914–95922 按悬停实体、区域和控制方区分状态，并将实体交给协同查询。HearthMate 原先按去系列前缀的卡号给各行标来源，同名的另一张手牌和牌库行也会亮。现由已确认的对局查询、控制方与实体号确定来源，普通关联仍用各自的候选或区域条件。
- 对手暗牌的面板和棋盘标记可用公开生成者作卡图锚点。协同查询现在从当前手牌实体读公开身份。只有该实体的候选包含悬停牌时，暗牌才显示虚线。候选直接按当前帧的切片比对。测试取 `Hearthstone_2026_11_13_00_06_43/Power.log` 第 4396–4397 行的两张火羽精灵，编号 27、6，并注入一张有匹配候选和一张仅有同名来源的对手暗牌。Chromium 核对来源在 27 和 6 之间切换，牌库同名行保持无描边，烈焰元素关系保持，同名来源的暗牌无描边，匹配候选的暗牌在面板与棋盘均为虚线。移开后全部清除。
- 11 月 13 日 01:25:12 Windows 调试版已构建并启动，日志确认附着炉石、恢复日志续读。本批同名切换和暗牌虚线还需在炉石对局窗口实测。

#### 生成候选与卡行描边

- Firestone 95498、95640–95672、95743–95766 用悬停实体与选择器检查实际卡行，生成候选另由卡牌回调提供。HearthMate 原先将动态生成的所有卡号也用于卡行联动。345 条共用规则均取自收藏池，容易把无关的同名行误标为协同。
- 生成候选继续保留整卡图。只有明确取材于当前手牌或牌库的分支才对其控制方和区域添加虚线。对手牌库只标记有公开身份的行。墓地、已使用记录和收藏池只提供候选卡图，明确衍生关系和协同目标沿用原有描边。定向界面单测覆盖收藏池、对手职业池、拼装后的分支、手牌、双方牌库和同名异区。
- 03:48:01 版在 `Hearthstone_2026_11_13_03_46_36/Power.log` 523–525 行确认为 255790 狂野电脑练习。悬停蛙生实体 22 显示 1,831 张整卡，候选内含女巫的学徒。生产回放确认有 15 个剩余牌库卡号与该候选池重合，真机截图中的同名卡行没有被整池描边。悬停癫狂元素仍显示 483 张两费法术。2560×1440 截图为 `live-wild-generation-scope-frog.jpg`、`live-wild-generation-scope-elemental.jpg`。
- 蛙生第 2124–2127 行实际给出不稳定的原型机、贪婪的伴侣、纵火眼魔。第 2322 行选中实体 86，第 2329–2332 行确认入手及来源。按同局牌表、狂野和萨满职业执行 Firestone 532243–532255，两个入口都覆盖三张实际选项。按同名计 Firestone 为 1,833 张，额外两张为 Q25 禁配的 `ETC_080`、`BE_014`。本次开启 Firestone 练习记牌器后，当前局和重开后的完整记牌器均未显示，设置已恢复。两端同屏、标准和竞技场实机仍待验收。

- 11 月 12 日 20:47 启动 37.0.2.256589 的电脑练习局，原始日志为 `Hearthstone_2026_11_12_20_45_48/Power.log`。480–481 行记录 `GT_VS_AI` / `FT_WILD`。实际截图确认新版双方卡条、后手幸运币的两个显示入口，以及我方手中 2 攻癫狂元素的 483 张两费法术整卡池。2560×1440 逻辑像素画面中，旧落位把候选窗画到放大牌面上。按客户区高度预留原生牌面空间后，20:56 Windows 调试版重启、从本局日志恢复，再次悬停同一实体，候选卡图与放大牌面已分开。窄窗实机落位仍待复核。
- 同局 1571–1619 行确认对手呓语魔典实体 58 在自己的 `POWER` 中生成暗牌实体 79，随后收到 `DISPLAYED_CREATOR=58`。在 150% 缩放下，鼠标实际进入该行后，Win32 的命中根窗口是 HearthMate，炉石保持前台。锁定时可直接点开来源卡和 212 张候选，滚动后来源牌保持可见，关闭按钮有效。首轮自动化把光标瞬移到卡行时早于宿主穿透轮询。本局的产物身份暂未公开。
- 呓语魔典两种卡号在 Firestone 515605–515624 共享「法师法术」筛选。以同局狂野、法师及 256589 卡库执行原筛选，Firestone 有 226 个卡号，合并同名版本后与 HearthMate 实盘日志回放的 212 张逐名相同。
- Firestone 的练习模式记牌器开关起初关闭。20:57 点击的「单击重新连接」对应其战棋重接器，日志记录 `Not elevated`。临时打开练习模式显示后，同一屏幕同时看到两端的牌库 25、我方手牌 5、对手手牌 6、幸运币与呓语魔典来源。2560×1440 逻辑像素下两套我方卡行分别约宽 350 与 304 像素，可对照字体、卡图和配色。HearthMate 记牌器拖动后无英雄、结束回合及手牌校准框。
- 21:27 Windows 调试版接入可展开的我方手牌区。练习局中与原生手牌和 Firestone 对照，萨维斯、被破解的安保机器人、癫狂元素和两张附眼战槌的费用与顺序一致。两张同名牌分别显示。照片中 HearthMate 对手手牌为 5、Firestone 为 6，原因及修复见下条。
- 本局在 21:21 自动重连。旧断点的来源键仍指向 20:47 的开局，回读位置却从原始开局的 137 字节推进到重连快照的 207298 字节，丢失重连前的牌库扣牌、幸运币和已使用牌。新版按来源键找回可用范围内的原始开局。快照末张匿名牌实体 79 的手牌区、位置 6 和 `DISPLAYED_CREATOR=58` 均见 2518–2523 行，之后日志切换到 `DebugPrintGame`，旧解析器一直等下一条 Power 行。新版切换通道时提交这条定义。21:37 Windows 调试版从同一旧断点重启后，对手恢复 6 张手牌，包括幸运币和呓语魔典生成的暗牌，已使用行仍能点出呓语魔典及 212 张候选。两端的临时位置和设置已恢复。
- 22:08 同局悬停并打出女巫的学徒 `CORE_GIL_531`。现版牌面及 Firestone 532552–532564 均限定萨满祭司法术。生成实体 99 是图腾物证 `MAW_003`，第 6778、6788 行明确指向来源实体 29。实机悬停显示 174 张，最初只用 `Power.log` 的回放得到 177 张。加入同局 `Decks.log` 第 12–15 行的排队牌表后，HearthMate 候选为 174 张，Firestone 原函数的 186 个卡号合为相同的 174 个卡名。实际生成的图腾物证两端均命中。起始牌表没有灌注和人族派系牌，关闭了守护巨龙之拥 `EDR_231`、锁定 `SC_407`、升空 `SC_410` 的准入。逐卡矩阵已更新。
- 同一版回放器把 11 份原始日志的 `Decks.log` 和 `Power.log` 按时间归并，并用相同输入关闭牌表绑定做一次对照。两次识别的生成实体完全相同。此前已有的 418 个公开主池结果仍全部命中，其中标准 399 个、狂野 19 个。另有这局练习的图腾物证命中 174 张池。245 次的候选数量随牌表变化，全部来自我方来源。对手起始牌表在这批样本中依旧按未知处理。这个结果验证的是实际产物覆盖，只有上述两张牌在同一已知牌表上比较了 Firestone 与 HearthMate 的完整候选。

#### 11 月 13 日狂野同屏复验

- 炉石 `37.0.2.256589.255790` 与 02:05:44 的 HearthMate Windows 调试版。狂野电脑练习在 `Hearthstone_2026_11_13_02_08_49/Power.log` 第 492–494 行记录版本、队列和赛制。2560×1440 同屏中，两端在起手后均显示牌库 27 张、我方手牌 3 张及对手幸运币。拖动双方记牌器时无英雄、手牌或结束回合校准框。卡条可直接比对卡名、稀有度底色和背景图。
- 悬停女巫的学徒显示 174 张候选整卡。打出后，1538–1558 行确认它生成萨满法术「台风」`EDR_232`，实体 82 的两个创建者标签均指向来源实体 29。两端均显示牌库 26 张、我方手牌 4 张，台风在我方手牌明细中带生成标记。1862 行确认对手实际打出的实体 68 是 `GAME_005`。照片与原始行号片段见 `wild-practice-0215-witch-hover.jpg`、`wild-practice-0218-generated-typhoon.jpg`、`wild-practice-0210-log-evidence.txt`。
- 悬停我方手牌中的梦缚迅猛龙 `EDR_849`（实体 14），HearthMate 显示 17 个不同卡名的协同卡图。两端均标亮我方符合条件的随从，武器附眼战槌未被标亮。Firestone 92667–92668 按同方手牌与牌库随从筛选。照片见 `wild-practice-0220-raptor-synergy.jpg`。该帧用于核对协同区域、目标类型和 HearthMate 卡图展示，尚未取得两端的逐目标截图清单。
- 复验后恢复我方 `(2189, 0)`、对手 `(0, 6)` 的记牌器位置、我方手牌折叠状态以及 Firestone 的练习记牌器开关。练习已结束。宿主首次命中的复现与边界见 [快速移入记牌器时的点击命中](../bug.md#快速移入记牌器时的点击命中)。

- 同屏图中协同浮层压住了我方记牌器下半部。按图中的 2560×1440 视口、双方记牌器落位和手牌光标位置，用新旧两套装配前端重现。旧版候选框 x=1519.67，覆盖我方记牌器约 140,666 px²。新版读取两块可见面板的实际矩形，改到左侧空位 x=528.27，与两侧记牌器的重叠均为 0。相同的 17 个卡位可展开并滚到末张。几何夹具沿用归档布局和候选数量，具体卡面从已有回放填充。10:31:47 的 Windows 调试版已构建并启动。实际炉石窗口中仍需复核拖动后重新悬停及窄窗口落位。
- 对手已使用行的图阵也沿可见记牌器外缘寻找空位。用影焰晕染的真实回放和 2560×1440 视口复现双方记牌器靠近的布局。旧版遮住对手约 2,103 px²、我方约 276,768 px²。新版移到对手记牌器左侧，两边重叠均为 0，仍显示毁灭之焰及 50 张候选。10:54:33 Windows 已链接，默认程序路径被运行中的旧实例占用。此项为装配后的浏览器回放验证，实际游戏拖动及窄窗口仍待验收。

#### 11 月 13 日标准休闲实机

- 使用 04:58:50 Windows 调试版。首次休闲匹配在开局前因对手连接失败退出。重试后，`Hearthstone_2026_11_13_03_46_36/Power.log` 第 4253–4255 行明确记录 `255790 / GT_CASUAL / FT_STANDARD`。起手 27 张牌库、3 张我方手牌。对手牌背标记与手牌列表均显示幸运币。标准天梯与竞技场实战需要另验。
- 05:06 同屏显示两端的留牌统计。HearthMate 的逐卡统计和 Firestone 的浮块局部重叠。进场对阵动画还在时已经可见。第 4788–4793 行本地确认留下两张，随后换入末世特使。在对方等待期间，旧版把末世特使标成「建议换」。已将贴牌显隐接到本方 `MULLIGAN_STATE`，本方提交后收起，仍按原全局阶段计时和记留牌历史。副标题把赛制和先后手合在一个保留项，避免缩窄时只剩先后手。
- 第 5546 行打出女巫的学徒，5566、5588、5676 行确认实体 83 为流电爆裂 `CORE_BOT_451` 且由实体 10 生成。实机候选窗显示 35 张整卡，流电爆裂在第二排。第 6056 行对手一张暗牌进入奥秘区。HearthMate 和 Firestone 均显示爆炸陷阱、冰冻陷阱、捕鼠陷阱、失时往生、压感陷阱五个候选。Firestone 完整构筑记牌面板本局未显示，因此只对照了起手与奥秘，无法核对两端的卡行尺寸、双方牌数或对手出牌候选窗。
- 取证后结束休闲局，已恢复原来的狂野赛制并返回大厅。
- 用同局排队牌表和原始结算复算，HearthMate 与 Firestone 原 `dynamicPool`、`guessInfo` 各为 35 张，逐卡号相同。生产回放在第 4787 行显示建议，第 4796 行本方进入 `DEALING` 即收起，第 5079、5104 行等待期间不再显示。第 5169 行全局才进入 `MAIN_READY`。05:22:07 Windows 调试版已包含修正并启动。新版在游戏窗口的起手时机、赛制排版以及两端留牌浮层位置仍需复核。
- Firestone 的本机日志确认 05:06 那局已识别排队牌表。其「启动选项」原本允许休闲局。Firestone 86265–86285 先判定队列可见性，310394–310431 和 310609–310645 再按是否开局、剩余牌数和场景等条件决定两侧面板是否可见。临时关掉「在游戏结束时关闭记牌器」后，上一局的两侧面板在大厅显示。05:34 第二局中，按 Alt+H 隐藏 HearthMate 后，两侧 Firestone 面板从原位露出，确认两套面板占用同一片区域。该结果直接证明第二局存在物理遮挡。
- 05:34 第二局第 7342–7343 行记录 `GT_CASUAL / FT_STANDARD`。05:22:07 构建在起手画面显示「标准 · 后手」。两套留牌统计仍局部重叠。05:34:42.654 客户端提交换牌，第 8099 行写出 `SendChoices`，约 350 ms 后第 8109 行本方进入 `DEALING`。出场动画期间的一张图仍有旧牌的统计，随后取得的图已进入常规棋盘。本方点击到贴牌消失的实机时机仍待复验。
- 解析器现在用本方玩家与换牌选择编号同时匹配客户端的 `SendChoices`，提交当行就设置本方已确认。每个玩家的选择编号独立记录。05:06 与 05:34 两局分别提前约 283 ms、351 ms。六份本机日志的生产回放有 13 次提交，包含 5 次标准天梯、2 次标准休闲、6 次狂野练习。9 月 10 日地下竞技场实盘记录第 1045 行也在本方提交时更新，比服务端状态早约 249 ms。14 次均保留全局换牌阶段。服务器状态继续处理重连和缺少提交行的情况。现有地下竞技场事件快照与工作树还有早先的移区和换牌状态差异。本次单独对照去掉提交行的事件流，差异只有一条本方已提交事件。对局窗口首帧和当前版本竞技场实战仍待验。
- 第 11009 行揭示对手打出的作战动员 `CORE_GVG_061`。该次结算召唤三名白银之手新兵（`CS2_101t3` ×2、`CS2_101t` ×1），装备一把圣光的正义 `CS2_091`。第 11050、11079、11110、11139 行均确认 `CREATOR=29`。Firestone 539050–539051 对普通和核心版本提供同一组固定衍生，实机点击展开新兵和武器两种整卡。HearthMate 卡库已有这两个固定关系，旧版只把三名新兵加入当次实际结果。已将同一来源、控制方和出牌区块内的武器接进「当次实际装备」，与「当次实际召唤」同时显示。已观察到的同卡号从固定衍生一栏去重。
- 用 05:34 的同一份日志回放，对手点击详情查询在第 11167 行返回三名新兵和一把武器，没有更早的装备或后续召唤混入。07:17:19 调试版构建并启动。无头 Chromium 未生成调试端口文件，界面验证未运行。新版点击结果的游戏内显示待验。
- 该局后段在我方手牌实机悬停 2 攻癫狂元素，展开标准两费法术 124 张。该局未打出这张牌。结束后恢复 Hearthstone 原来的狂野赛制和大厅、Firestone 对局结束关闭选项以及 HearthMate 悬浮层启用与锁定状态。

同批扫描本机和归档 12 份 `Power.log` 的 `GameState.DebugPrintPower`，按 `CREATE_GAME`、控制方和实体分组。80 次癫狂元素、19 次奥拉基尔的明确手牌打出记录中，未出现同一开局段中同实体再打一次。回手再打仍需样本，分段结果未用于推断跨重连的重复打出。

- Firestone 108669–108702 从设置读取保留候选的按键，487554 的默认值为 Shift。HearthMate 在可信悬停切换实体时，记录光标在悬浮层客户区的比例位置。窗口几何变动时重采。同一实体持续悬停时复用这次位置。候选窗按左右空位摆放，窄处可转到上方或下方。当前锚点是光标采样，实际游戏卡面矩形仍待取证。
- 普通悬停每组先画至多九个卡位。按住 Alt 后保留候选并展开所有分支，使用一个纵向滚动区。普通悬停鼠标透传，保留期间只上报可见候选窗的命中区域。关闭按钮和释放 Alt 均能退出保留状态。
- Chromium 夹具使用起源大厅的 38 张真实回放候选和注入的第二个分支。在 1440×900、100% 与 520×680、150% 两种视口中，面板分别在光标右侧和左侧，均在视口内。夹具模拟移开原生卡牌，仍可滚到第 44 个卡位，其中有两个卡背。关闭后移除候选窗的命中区域。17:16 Windows 调试版已构建，Win32 采样及与游戏原生卡面的同屏落位仍待真机验收。

- Firestone 348469–348501 按物理键、修饰键及鼠标侧键的按住状态控制候选。HearthMate 的「按住查看全部候选」已进普通和专家设置，可录 Shift、Ctrl、Alt、键盘组合及鼠标中键和侧键，清除后停用。旧设置缺键时沿用 Alt。自定义键可在锁定时接管候选框，原有 Alt 临时窥视独立处理。候选提示随绑定更新。
- 19:09 的 Windows 调试版已构建。基于生产设置表的 Chromium 检查保存了 Shift、Ctrl+Shift+F8 和鼠标侧键 5，再清空设置。起源大厅回放中的两组候选以 Shift、侧键 5 的模拟宿主事件展开至 44 个卡位，含两张卡背。1440×900 与 520×680 下均保留鼠标移出后的卡图，并验证释放或关闭后撤销候选命中区域。炉石窗口内的实际物理按键和两端同屏仍待验证。

### 对手已使用行的公开生成结果

- 图阵曾只在打开时查询一次。现在跟随宿主发布的 Power.log 修订刷新，正在处理的请求合并后续日志，只有内容变化才重画卡图分组。鼠标、计时等不带新日志的帧不重查。原图阵保留，关闭或换局前发出的旧响应不再写入。
- 用 11 月 13 日标准休闲日志第 2000、3400 行的生产投影，宝石鹦鹉图阵打开后从 142 张候选更新为同一池加一张赛博格族长。用 11 月 1 日标准天梯日志第 103500、103556 行，第二次打出熵能裂隙后第一次产物移到「较早打出」，73 张候选保留。装配后的浏览器验证了图阵原节点、相同回包不重建卡图及关掉重开后拒收旧回包。11:03:50 Windows 已链接，默认路径被运行中的旧实例占用。实际炉石窗口里持续打开后实时揭示仍待验收。
- 结算画面保留对手已使用行时，详情继续按该局开局时间查候选及已公开产物。真实标准休闲日志第 6770 行已结束，仍能查宝石鹦鹉的赛博格族长与 142 张候选。实体悬停与其他局的查询均被拒绝。回放切至大厅后对手牌表与详情都已清空。新版本未在炉石结算画面点击验收。

- 对手打出后来公开身份的生成牌时，按入手时确认的创建者实体与结算序号记到来源。相同牌的多次出牌共用一行，最近一次及更早出牌的已公开产物各有卡图区块。完整候选仍按最近一次结算的上下文筛选。实体锻造、变形或创建者证据冲突时跳过。
- 十份日志中，原 345 条共用规则有 74 次隐藏入手后公开打出的实例。首次回放有 65 张进入最近一次出牌区块，5 张进入更早出牌区块，合计覆盖 19 个来源。余下两张发生变形或锻造，另两张是安保盲区的启动产物。后续接入见下文。样本来自标准和狂野。

### 破碎映像的场上、手牌和牌库复制

- 破碎映像 `DEEP_025` 选择一个随从，复制到手牌、牌库和战场各一张。Firestone 61072–61075 从效果内第一条携带卡号的 `FULL_ENTITY` 取复制身份。11 月 1 日 11:38:16 狂野日志中，施法实体 81 在第 128234 行明确选中场上实体 271「恩佐斯，梦境之末」。场上副本 294 当时公开。牌库副本 302 在第 128464 行、手牌副本 307 在第 128486 行分别补上 `DISPLAYED_CREATOR=81`。手牌副本随后公开卡号。
- 已使用详情把场上召唤、手牌复制和牌库复制归入同一次施法。匿名复制需同时匹配公开随从目标、接收方、创建者实体和施法序号，牌库账本记录该副本存在，位置仍未知。回放分别改错两个创建者，各自只撤掉受影响的去向。去掉公开目标后，已公开的场上召唤仍可见，手牌与牌库的推导分支消失。独立公开的手牌身份仍可按揭示显示。11 月 12 日 17:59 已构建 Windows 调试版。该局未观察到牌库副本后来抽出，游戏窗口同屏仍待验收。
- 十份日志另查到共 19 次在常规打出前首次公开生成牌身份，均在 345 条共用规则之外。包括致命贿赂的 8 枚幸运币、月亮的祝福的 4 张到期临时牌、`TIME_706` 的 3 张起手替换副本、`SC_000` 的 2 张跳虫、破碎映像的 1 张手牌副本及 `VAC_955` 的 1 张奶酪。已识别币及灌注候选与待核的其他去向分项见 [B004](../bug.md#b004-对手生成候选与-firestone-1932-的实战差异)

### 跳虫、升级奶酪与起手替换

- **孵化池 `SC_000`。** Firestone 60442–60443 将产物固定为跳虫 `SC_010`。11 月 1 日 00:45:46 狂野局中，地标实体 16 两次启动，分别生成实体 99 和 116。第 104522、107396 行公开创建者，第 104555、107429 行确认地标冷却。两张跳虫在已使用详情按各自启动登记。移除第一次冷却确认后，详情仅保留第二张跳虫，独立揭示的手牌仍显示其实际身份。
- **戈贡佐姆 `VAC_955` 与美味奶酪 `VAC_955t`。** Firestone 520977–521017 读取奶酪的 `TAG_SCRIPT_DATA_NUM_1`，缺少时按入手回合和持有方算。HearthMate 以固定创建者识别初始奶酪，用同一实体在持有方回合触发的升级效果更新手牌候选。同一回合重发的动画只计一次。11 月 9 日 00:30:57 狂野休闲局中，实体 171 入手时为 1 费随从池。第 24651 行升级后变为 2 费池，第 24842 行的重复动画未再加费。第 26464 行打出时公开脚本值 2，归入当次出牌；实际召唤被禁锢的邪犬、昆虫收藏家和药剂大师普崔塞德。抽取本机 Firestone 动态池和基础筛选器，在相同狂野条件下比对中文牌名，1 费 322 张、2 费 627 张均一致。将两个动画的目标改错后，手牌预览维持原池，出牌时仍可凭公开脚本值正确记录 2 费。
- **超时空鳍侠 `TIME_706`。** Firestone 90179 从已知起手取关联牌。11 月 5 日 21:43:50 标准局中，实体 29 的起手替换特效创建临时实体 160、162、164。回合末 `TIME_706e3` 实体 159 清理三张副本，创建者仍是 29。HearthMate 把当次确认的末日预言者、奖品商贩和狂野炎术师放进对应的已使用详情。修改实体 160 的公开创建者后，仅另外两张进入详情。此局没有副本在回合内打出或中途换控的实战样本。
- 11 月 12 日 18:15 已构建 Windows 调试版。竞技场和游戏窗口同屏仍待验收。

### 锈烂蝰蛇拼装后的交易费用

暴雪 37.2 公告修复了锈烂蝰蛇作为顶部组件时交易消耗 0 点法力的问题。普通交易消耗 1 点法力。258741 中英文卡库的 `SW_072`（DBF 64720）和 `CORE_SW_072`（102221）都是 3 费 3/4 中立野兽，牌面战吼摧毁对手的武器。两种印次在同版 CardDefs 均有 `TRADEABLE=1`、`DECK_ACTION_COST=1`。现版标准组卡只列核心印次，狂野组卡两种均可查。标准、狂野、普通与地下的收藏生成查询按同名保留核心版。当季两种竞技场的系列名单均含 `CORE`，仍以实际选项确认个别场次的出选。 [暴雪 37.2 补丁](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [交易关键字](https://hearthstone.blizzard.com/en-us/news/23689677) · [双语卡面与原始标签](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/card-versions.json)

- `190416` 标准原始 XML 中，玩家 2 对同一张核心蝰蛇实体 435 两次发出交易动作，第 29225、29565 行的 `Block type=13` 分别把已用法力从 3 增至 4、从 5 增至 6。两次均将 435 送回牌库，再抽出不同实体 76 和 37，实际入手 `CORE_SW_441` 和 `RLK_706`。258741 中英文生产回放均保持牌库中的蝰蛇身份，牌位留空，打出次数和随从实付法力都保持原值。 [原始 XML](../target/firestone-public-game-logs/public-choices/Eqnvr8brSHSrkYtvBLUFFJ.xml) · [双语原局回放](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/production.json)
- `255790` 标准原始 `Power.log` 第 122963–123020 行，核心蝰蛇实体 25 从手牌正常进入战场，实际支付 3 点法力，生产记录一次打出。另两局的四次 `DECK_ACTION` 共核对迦罗娜的奋战、梅卡托克的光环、侏儒光环，均实付 1 点并抽入另一实体。其中第 290630–290704 行用掉的是 1 点临时法力。四次交易均保持原打出次数和随从实付法力。 [原始切片与行号](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/sources-native-slices.json) · [原始事件索引](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/raw-matches.json) · [双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/production.json)
- 258741 中英文、双方和四模式通过 20 组以蝰蛇为顶部的受控回放，含狂野原版的 4 组。交易按实际资源标签读回 1 费，回库时保留已知身份，重新抽到后正常打出读回 3 费及一次打出。另用 4 组受控旧版输入复现官方所述的 0 费边界，生产记账保持 0。现有生产路径通过这些检查，89 项牌库、拼装和计数器定向测试通过。上面七次历史实际动作提供交易与正常出牌证据。以蝰蛇为顶部的 37.2 同次交易仍待能同时确认上半组件、回库、抽牌和法力变化的原局。 [受控与原局回执](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/production.json) · [复跑程序](../target/codex-firestone-continuation/hammer-replay/src/bin/rustrot_trade_372.rs) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/focused-tests.log)

### 超时空鳍侠的临时牌与艾雅的幸运币

四份公开标准天梯原始记录可复核对手 `TIME_706` 同次换牌。三份 `246003` 有五张临时牌在换回前实际打出。第一局的实体 238、236 是两张奖品商贩 `CORE_DMF_067`，实体 240 是强光护卫 `TIME_015`，三张都归属鳍侠实体 46。另两局各打出一张奖品商贩，分别归属实体 44 和 43。`255790` 的第四局在回合末清理三张临时牌，均归属实体 144。`258741` 双语生产入口按原始日志判定玩家和赛制，四局都读回对应出牌详情，同名副本保留两条。鳍侠与强光护卫在三个构建的双语牌面一致，奖品商贩只差卡文排版。 [第一局原件](https://hsreplay.net/replay/3SgS45gQJR9DrJmU6sUDPo) · [第二局原件](https://hsreplay.net/replay/WQPBoefpA6B68yxuW58UYc) · [第三局原件](https://hsreplay.net/replay/Xy4VHujcpzt73qXr9FoDHi) · [第四局原件](https://hsreplay.net/replay/5ZNEMpNGva3tXbapoG3WNN) · [原局双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-fins-coins/replays-natural.json) · [版本与实体对照](../target/codex-firestone-continuation/actual-evidence/dec3-fins-coins/version-and-spent-copies.json)

暴雪在 37.2 修复了先打艾雅 `JAIL_504` 再打鳍侠可能多给一张幸运币的问题。艾雅的牌面在 `246003` 写两张，`255790` 和 `258741` 写三张。艾雅属潜行者，鳍侠属圣骑士。`258741` 双语四模式 24 组受控回放从两牌已入手开始，覆盖艾雅三张已公开的玉莲幸运币、鳍侠临时手牌有无已公开的幸运币，以及临时币提前打出或在回合末清理。原来的三张币按实体恢复，鳍侠详情只归入本次临时换牌确认的产物。四份原始对局都未出现艾雅。两牌组合和临时牌中途换控仍待现版实盘。 [暴雪 37.2 修复公告](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [24 组受控回放](../target/codex-firestone-continuation/actual-evidence/dec3-fins-coins/controlled.json)

### 阿扎达斯之锤的入手与储存法术

- 阿扎达斯 `BE_055` 的战吼先发现法术，再将它变为等费的 3/3 武器。Firestone 515174–515185 的发现池按生成方职业筛法术，手牌推测也将产物标成法术。521259–521271 的武器详情优先读实体的关联牌标签，标签缺失时显示全法术池。
- 11 月 5 日 `Hearthstone_2026_11_05_21_43_50/Power.log` 的第 48785、469551 行，实体 175、265 从隔离区进入对手手牌，随后公开创建者 38、101。原回放两张均为未知牌。新版在同方出牌战吼、生成实体与创建者一致时显示阿扎达斯之锤 `BE_055t`，费用未知时隐藏费用徽标。改错第 48787 行的创建者后，第一张在揭示前保持未知。
- 装备时第 52247、469733 行的 `DISPLAY_CARD_ON_MOUSEOVER` 分别公开铁炉堡传送门 `CORE_WON_337` 和眺望陆地 `CAP_102`。两把武器均进入各自阿扎达斯的已使用详情。生成时的法术候选与装备时的实际关联法术仍可分别查看。第 48763、469533 行公开的其他选项没有被误作已选法术。本批炉石窗口同屏待验收。
- 复核 19.3.2 和 19.5.6 的锤子入口，两个版本都在缺少原生关联时查法术候选。本轮已接入已确认锤子实体的缺绑定分支，按标准、狂野或已知赛季的竞技场列出跨职业法术候选。有效标签到达即切换到标题为「关联的牌」的单张法术。带标签但卡库无法解析、标签指向非法术时保留未知。沿用两份装备实战作为绑定依据，新增受控回归覆盖两种竞技场、赛季未知、乱斗、错误控制方与空实体。 [实体关联回归](../crates/hm-core/tests/r12_entity_links.rs)
- 公开标准天梯日志 `public-choices/TKkMe6TyNN8BX4gCe5SZ9P.log` 在手牌中也给出这个切换。逐行回放第 4096 行，实体 132 仍缺关联标签，详情返回 425 张候选。第 4097 行公开 `DISPLAY_CARD_ON_MOUSEOVER=120468` 后，同一实体的详情只返回盛气凌人 `CORE_WON_350`。用生产解析器、生产卡库 256589 和我方手牌查询复验。回放程序保存在 `target/codex-firestone-continuation/hammer-replay/`，原日志在 `target/firestone-public-game-logs/`。
- 37.2 公告确认修复了对手所选法术提前可见的问题。用 258741 的模拟日志先将 `DISPLAY_CARD_ON_MOUSEOVER` 写入仍在对手手中的锤子，复现详情提前返回单张。标准、狂野、普通竞技场和地下竞技场四例均已复跑。该实体在装备前仍显示赛制候选，装备后返回确切关联，进入墓地后从已打出记录仍可查询。12 项实体关联回归通过。我方上面那局公开对局用当前卡库复跑，第 4096 行有 426 张候选，第 4097 行仍正确切到盛气凌人。37.2 实盘仍待验收。 [暴雪 37.2 修复说明](https://hearthstone.blizzard.com/en-us/news/24316976/) · [定向回归](../crates/hm-core/tests/r12_entity_links.rs) · [我方公开对局复跑](../target/coordination/overlay-removal/258741/archaedas-own-public-replay.log)

- 12 月 3 日发布的国服标准录像在 24:59 给出阿扎达斯的三项发现：5 费屠灭 `CATA_581`、4 费龟甲旋风 `TLC_601`、1 费跟随引线 `CAP_101`。25:03 手牌中出现 1 费 3/3 阿扎达斯之锤，付费装备后英雄攻击打出 3 点，攻击历史在 25:07 显示自动施放跟随引线，法力仍为 1/6。随后火炮手从手牌实付 1 费打出，25:18 在正常回合结束时造成 1 点。当前双语卡库三项费用与录像相符。屠灭 5 费可追至 37.0.2 平衡公告，作者附的标准牌表含两张当期帝国余孽，录像这局的数字构建仍待确认。 [标准原片](https://www.bilibili.com/video/BV11YkzzGEcD/?t=1499) · [屠灭平衡公告](https://hearthstone.blizzard.com/en-us/news/24307311)
- 用原片实选的 `CAP_101` 作明确关联，`258741` 中英文四模式双方共 16 组受控回放通过。本方手牌读回关联法术，对手手牌继续列候选，装备后只列 `CAP_101`，武器离场后对手已用行仍保留该法术。另一同名锤子独立绑定 `CAP_102`。现版对手视角仍待实盘核验。实体关联回归 12 项通过。 [原片定位、版本和生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-cannoneer-trigger-372/observations.json)

- `255790` 标准原局的锤子实体 132 在三次攻击后各自动施放一次盛气凌人 `CORE_WON_350`，分别为实体 141、156、172。每张都有同侧的 `CREATOR=132` 和公开牌面，三次法术结算在第 4481、5499、6573 行封口。最后一次在第 6408 行武器已进墓后完成。`255790` 与 `258741` 的双语锤子和盛气凌人卡面一致，阿扎达斯简中卡文从「攻击时」改为「攻击后」，原始日志的顺序与现版表述一致。 [255790 标准原局](https://hsreplay.net/replay/TKkMe6TyNN8BX4gCe5SZ9P) · [卡面和行号](../target/codex-firestone-continuation/actual-evidence/dec3-hammer-trigger-link/observations.json)
- 缺少武器的原生关联标签时，后端只在同一锤子的直接触发里读回同侧、创建者一致且已公开的实际法术。原生关联优先，对手手中另一张同名锤子仍按候选显示。修前受控回放在最后一击后没有返回法术。修后用 `258741` 双语生产入口复跑 2 组原件及 24 组四模式对照，包括略去原生关联、只让最后一击提供确认、改错创建者。对手已用牌详情也通过了定向复验。37.2 对手视角原始日志待补。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-hammer-trigger-link/regression-before.log) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-hammer-trigger-link/production.json)

### 原牌在变形或锻造后揭示

- 11 月 9 日狂野日志第 19462–19464 行，狗仔队 `ETC_326` 实体 46 生成手牌 123。第 24159–24196 行公开打出的契约咒术师 `MAW_101` 带 `SHIFTING=1`，原始 dbfId `118481` 指向米尔雷斯，晶化镜甲龙 `DINO_407`。窃贼工具 `JAIL_706` 实体 47 生成的手牌 141 在第 26040–26076 行公开为锻造版清理污染 `YOG_502t`。原始 dbfId `100875`、一次变形和 `FORGED=1` 与卡库的锻造对应关系一致。
- 在隐藏手牌创建者确认时冻结生成动作。公开打出后，只有同一手牌实体及明确的原牌标签才能回填。米尔雷斯需要自身复制效果的 `SHIFTING` 证据，锻造需要一次变形及已知的锻造前后卡号。旧动作的产物后来揭示时仍放在更早出牌组。已观察到的其他身份替换和断线会清除尚未证实的变形归属。
- 两张原牌均进入各自的已使用详情。分别去掉 `SHIFTING`、改错入手创建者和将锻造前的变形次数改为两次后，受影响的原牌保持未知。在第一张窃贼工具的产物揭示前注入第二次同名出牌后，清理污染进入更早出牌组。执行 Firestone 的同职业狂野生成和手牌推测入口，两张原牌均命中。逐卡矩阵的出牌后产物链接由 70 增至 72。17:37 Windows 调试版已构建，标准、竞技场和游戏窗口同屏仍待实战验收。
- Chromium 用熵能裂隙 `BE_220` 的真实日志帧核对锁定后的点击区域，显示最近一次 1 张、更早 2 张及完整候选 74 张，验证了卡图请求、离线卡名回退、侧栏卡名描边和卡图底色。页面中无校准框节点。主窗、悬浮层及 Windows 调试版已构建，游戏窗口同屏仍待验收。

### 生成牌进入奥秘区

- Firestone 84922–84933 把手牌已有的候选带入奥秘区，72609–72624 再按公开职业和奥秘类型取交集。HearthMate 原先在该区移动中只认直接 `CREATOR`，已确认的手牌来源和候选在删除手牌时丢失。现在要求公开 `SECRET=1`、同一手牌实体、同一控制方和吻合的创建者引用，在清理手牌前保存来源、候选和原结算序号。入区后可按公开职业继续收窄。
- 11 月 5 日标准对战第 320756–320761 行，呓语魔橱 `CORE_EDR_001` 实体 383 触发并生成隐藏牌 414。第 322889–322895 行公开它是法师奥秘，并将同一实体移入奥秘区。回放修正前只显示通用法师奥秘池，来源为空。修正后保存呓语魔橱和当次 51 张法术中的 6 张奥秘，实际仍不知牌号。四种赛制的定向对照与 Firestone 逐卡号一致。普通和地下竞技场离线基线各 7 张，狂野注入熵能裂隙生成圣骑士奥秘时只剩古神在上！ `DMF_236`。
- 实战日志没有公开实体 414 的身份。用该帧注入寒冰护体公开，原触发结果新增同一张牌。改变创建者或变形的对照均未记入原结果。重连快照只恢复仍在奥秘区且控制方相同的实体。两端候选差集见 `generated-secret-slot-firestone.json`。

### 离场重连保留奥秘实体职业

- Firestone 84914、84955–84964 在奥秘离手时按事件给出的职业计算候选，并把结果存到该奥秘实体。用十一份原始 `Power.log` 回放到同一行的全部事件，记录到 17 张隐藏入区奥秘，其中 4 张的公开 `CLASS` 与对手英雄不同。HearthMate 实时已经按实体 `CLASS` 取池。狂野第 46103 行是牧师打出的潜行者奥秘实体 88，标准第 618971 行是牧师打出的猎人奥秘实体 164。
- 这两张的公开职业原先只在客户端内重连时保留。离开对局场景后再重连，若快照没有重发 `CLASS`，狂野样本由 13 张变为 0 张，标准样本由 5 张变为未知。新版在离场快照中按实体保存活跃对手奥秘的公开职业，仅给重放中仍在对手奥秘区的同一实体恢复。新快照携带职业时使用新标签。换到我方或离开奥秘区的实体从对手栏移除。
- 用上述两段原始日志分别接入缺职业、带新职业、换到我方及移出奥秘区的合成重连快照。原控制方的两张保留 13 和 5 个候选，均与 Firestone 对应赛制和职业的归档奥秘配置逐名一致。11 月 13 日 00:04 Windows 调试程序已链接，常用文件名被系统拒绝覆盖。当前客户端真实离场重连、竞技场与同屏显示待验收。

### 直接生成到奥秘区的卡牌

- 直接挂出的奥秘按入区时的生成方职业、赛制和卡牌规则保存候选。`CREATOR` 或 `DISPLAYED_CREATOR` 指向该次结算的来源实体后才显示。后来更换英雄继续使用原池。创建者缺失、入区时或确认后的创建者冲突、奥秘 `CLASS` 与已保存池不相容时，该格保持未解析。手牌转入奥秘区的已确认候选也遵循同一冲突口径。
- 256589 卡库的奥术锁匠 `GIL_116` 发现一张奥秘并直接置入战场。运行 Firestone 515127–515145 的两个入口，四种模式和四种职业共 16 组。标准法师、狂野圣骑士、普通和地下竞技场法师分别有 6、15、7、7 张。HearthMate 用同样的最终池职业逐卡对照，同名归一化后四组完全一致。Firestone 对德鲁伊和本季无可发现奥秘的竞技场圣骑士给空池。HearthMate 沿用本项目的来源职业回退，给法师池，该跨职业场景仍缺当前版本原始结算日志。
- 在 11 月 11 日原始开局注入奥术锁匠。对手先从德鲁伊或圣骑士生成奥秘，变成猎人后才收到创建者标签，四种已知模式仍得到原池。未知赛季、矛盾职业、缺创建者、错误创建者和确认后冲突均保留未知。另回放 11 月 5 日真实的即兴舞者，标准候选仍为 6 张，实际两张奥秘仍归到原动作。20:21 Windows 调试版已构建，游戏窗口同屏仍待验收。

- 标准天梯日志 `Hearthstone_2026_11_05_21_43_50/Power.log` 第 305249 行开始对手机灵的即兴舞者 `JAIL_321` 实体 29 的战吼。实体 317、318 直接以 `SECRET=1` 进入奥秘区，305258、305269 行分别补发 `DISPLAYED_CREATOR=29`。308785、309202 行先后公开秘法误导 `JAIL_315` 和无穷烈焰 `END_024`。修正前两张都缺少原出牌归属，修正后按同一来源实体及出牌序号登记，在公开时加入已使用详情。缺少创建者或实体引用冲突时不加入。移除最初标签的回放在揭示时补发同一创建者后才登记结果。
- 执行 Firestone 531044–531057 两个候选入口，对照 11 职业和四种赛制。HearthMate 的活跃奥秘与出牌详情按同名分别为标准 6、狂野 23、普通竞技场 7、地下竞技场 7 张，四个集合与 Firestone 参考一致。普通和地下竞技场使用已核实的生成轮换。换成未知轮换时只保留实际揭示，不补出完整候选。秘法误导进入当季竞技场选秀名单仍缺可绑定版本的证据。[暴雪 37.0 赛季公告](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes)
- 原始样本是标准对战，狂野和竞技场使用同段结算的赛制注入。11 月 12 日 11:31 已构建 Windows 调试版，其他赛制的实际结算和游戏同屏仍待验收。

### 豪宅管家俄里翁的替换奥秘

- 当前卡文要求友方奥秘揭示后施放一个不同的法师奥秘。Firestone 525100–525106 的来源详情筛选法师奥秘，函数本身未排除该次已揭示的奥秘。HearthMate 在确切俄里翁触发块中同时核对奥秘离区、产物入区、控制方及公开创建者。匹配后，实际产物归入该卡的后续触发结果，已揭示的原奥秘从当次候选及新奥秘的候选里排除。
- 11 月 9 日狂野日志第 28772 行揭示扰咒术 `tt_010` 实体 186，第 28798 行开始俄里翁实体 68 的触发，第 28802 行扰咒术离区，第 28803–28817 行创建寒冰屏障 `EX1_295` 实体 195。该样本来自我方，回放投影为对手后，详情显示寒冰屏障。将产物身份隐藏后仍能从创建者确认来源，候选保留寒冰屏障并排除扰咒术。只改产物创建者为另一实体后，详情不再登记该结果。
- Firestone 原函数狂野返回 27 个卡号、23 个不同卡名，HearthMate 在该次触发返回 22 张。差集只有该次已经揭示的扰咒术。Firestone 原函数标准返回 6 个卡号，普通及地下竞技场各 7 个卡号。俄里翁当前实盘证据是狂野，其他模式和同屏待验收。11 月 12 日 12:01 已构建 Windows 调试版。

### 从牌库施放的公开结果

- 紫色珍鳃鱼人 `TLC_438` 的卡文从己方牌库随机施放至多 2 费的法术。Firestone 95185–95186 对同侧牌库里的 0–2 费法术做协同高亮。HearthMate 已使用详情另接公开结果，要求从己方牌库取出的同一实体，在同一个鱼人出牌内进入场上或奥秘和持续法术共用的区域。未公开的牌保留动作关联，身份公开后才显示。
- 11 月 1 日标准实盘第 887819–887914 行由对手打出鱼人实体 16。第 887861 行将牌库实体 14 放到暂存区，第 887869 行公开为加速光环 `END_011`，第 887904 行解析器发出入区事件。实体属于起始牌库，原始日志没有创建者。生产回放中鱼人的已使用详情返回加速光环。只换效果块的发起实体后，原鱼人行没有挂上这张法术。
- Chromium 用该实盘详情点击锁定状态的鱼人行，「从牌库施放的已公开法术」单独显示一张加速光环。离线夹具用费用和卡名回退。12:08 的 Windows 调试版已包含此项。其他从牌库施放的来源、隐藏产物随后揭示、不同赛制以及游戏内同屏仍待核对。
- 12 月 2 日复跑 Firestone 19.5.8 第 260330 行。它筛选同侧牌库里有效费用小于 3 的主动法术。HearthMate 原候选按印刷费用取牌，因此漏掉减到 2 费的副本，并列出已升到 3 费的法术和被动效果。修正后，详情和高亮共用逐实体费用与区变。已知的 2 费和 4 费誓缚光环 `BE_146` 只标前者。可靠牌表的同名聚合行在剩余副本全部符合时才亮。副本离库后立即重算，身份隐藏的对手牌继续保留未知。258741 中英文、标准／狂野／普通和地下竞技场的双方受控输入共 16 组通过。 [Firestone 原回调实算](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/firestone-19.5.8.log) · [修正前回归](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/treasuregill-before.log) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/treasuregill-production.log) · [牌库费用回归](../crates/hm-core/tests/d63_highlights.rs)
- 另外复跑构建 255790 的两局标准原始日志。11 月 1 日第 887904 行把实体 16 的鱼人与牌库实体 14 的加速光环关联。11 月 5 日第 482404 行把鱼人 10 与阿达尔之手 `CORE_BT_292` 实体 4 关联。255790 和 258741 的英文卡文、费用及比较字段一致。中英文各通过两组，已使用行只列该次公开施放。37.2 按同名副本不同费用的实盘高亮仍待核验。 [卡表对照](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/card-def-comparison.txt) · [双语原始输入回执](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/treasuregill-production.log)
- `hm-core` 与 `hm-golden` 全量回归通过 1,623 项，5 项沿用原忽略标记。高亮表补入鱼人后共 921 个登记来源。 [全量回执](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/treasuregill-core-golden.log)

- 灾毁迅疾幼龙 `TIME_029` 和破命之龙 `TIME_028` 的卡文均指定从牌库施放时空撕裂。Firestone 92809–92810、94293–94294 将牌库时空撕裂与可产生它的三张牌分开高亮，540112 为幼龙登记固定衍生。HearthMate 在已使用详情额外显示实际施放。11 月 4 日标准天梯的第 209044、216792 行，两次分别取出牌库实体 104、105。第 209064、216813 行进入施放区的是不同实体 146、194，创建者分别为幼龙 28、29。后续召唤的幼龙实体 147、195 仍走随从产物路径。
- 生产回放在第二次之后显示最近与较早的时空撕裂各一张。定向改变第二次施放的创建者、删掉牌库移出、或把被取出的牌改成幸运币，三种情况下只去掉第二次施放。紫色珍鳃鱼人的同实体牌库施放回放仍能显示加速光环。浏览器夹具在锁定时打开幼龙的已使用行，两组法术和两组召唤都能显示。Windows 调试版 10:16:04 已启动。破命之龙的成功战吼、狂野、竞技场和双端游戏同屏仍缺实际样本。这两张牌属于固定衍生，未计入 345 条共用生成规则的直接样本。

- 将已使用详情接到五张明确从牌库施放奥秘的牌。布置陷阱 `AV_224`、私家眼线 `REV_826`（含核心版）、低调的游客 `DMF_079` 取该次出牌。逝者之剑 `BAR_875` 和相位追猎者 `DRG_252` 取武器或随从自身的触发块。冰血哨塔 `AV_290`、资深档案管理员 `LOOT_414` 和高阶修士奥露拉 `SCH_141` 接同一触发路径，允许实际施放普通法术。Firestone 94058、94656、94802、95345–95349 可对照前五张与牌库奥秘的联动。HearthMate 另记录已公开的实际施放，触发结果独立显示。施放来源不覆盖奥秘原来的创建者。
- 11 月 11 日标准天梯第 2679 行，紫色珍鳃鱼人从牌库移出实体 22。第 2687–2694 行公开为加速光环并移入与奥秘共用的区域。回放显示实际施放，不把它计作暗盖奥秘。同一结算形态的定向回放覆盖上述八张牌，暗牌留在奥秘区时无身份，揭示为崇高牺牲后归入出牌或触发分组。直接从牌库入区也有效，从手牌入区、把触发误作战吼、揭示为非奥秘均不记到来源行。八张牌自身缺原始结算样本。锁定状态的悬浮层也核对了逝者之剑揭示前无卡名、揭示后显示在触发分组。10:24:38 的 Windows 调试版已构建并启动。

### 直接施放随机法术

- 火光之龙菲莱克 `FIR_959` 的战吼随机对敌人施放消耗总计 15 点法力值的火焰法术。Firestone 520589–520603 的候选和推测两个入口共用「火焰、法术」筛选。HearthMate 对直接施放结果要求真实进场、同一控制方、吻合的创建者及出牌序号。直接进入奥秘区的同次公开法术也可回查。暂存区的未使用候选和不可收藏的结算代理不会登记成施放结果。
- 11 月 1 日标准日志第 362645–364365 行，来源实体 236 实际施放 9 张。11 月 2 日标准日志第 83761–84632 行，来源实体 227 实际施放 4 张并将爆炸符文 `CORE_LOOT_101` 实体 271 直接送入奥秘区。两段都是原本我方打出，回放固定另一方为本地座位后，14 张都进入对手已使用详情。只改实体 285 的创建者时，其他 8 张仍归到原出牌。十份日志的直接施放扫描找到 37 次带创建者的法术进场，其中另有 2 次即兴舞者奥秘和 21 次不可收藏代理事件。扫描未覆盖入区之后才补发创建者的场景。
- 运行 Firestone 原候选和推测入口，四种模式各 11 个职业的两入口输出均一致。生产回放中的萨满按同名比较四种模式均与 Firestone 一致，标准 36 张，狂野 HearthMate 113 个卡号、Firestone 123 个卡号，普通和地下竞技场各 26 张。狂野基线未带起始牌表，生产筛选排除了静态候选中的祈求觉醒 `DRG_249`。用标准结算切换到竞技场时，两端都不把影焰晕染和烧灼映像 `FIR_941` 算入当季候选，回放仍保留原日志的已公开结果。竞技场实际生成和游戏同屏仍待验收。
- 11 月 12 日 11:46 的 Windows 调试版已包含此归属。

### 生成的符咒与持续法术

- Firestone 62294–62300、62356–62366 用 `SIGIL=1` 识别进入 `SECRET` 区的符咒，并在 67060–67077 与普通奥秘分开。256589 CardDefs 有 11 个带该标签的牌号，包括非收藏的邪能裂隙衍生 `DEEP_013t`。逐项核对 dbfId 后补入当前卡库，复用按实体登记的持续法术栏。公开身份进区才显示，触发或离区后移除，仍归原控制方。孵化咒符 `BE_873` 补上固定衍生裂爪兽 `BE_873t`，对应 Firestone 490188。
- 标准日志 `Hearthstone_2026_11_01_15_36_15/Power.log` 第 85652 行记录熵能裂隙生成实体 149，第 104506 行公开孵化咒符并进区，第 109018 行离区，第 109022、109047、109072 行生成三只裂爪兽，创建者均为实体 149。生产回放在生效期间返回持续法术行，离区后移除。详情同时返回固定衍生和实际召唤的三张卡。原生成来源仍可查。
- 同批回放还核对了星系远征军生成的真爱永恒和时序光环，以及熵能裂隙、巫毒图腾生成的三张召唤仪式。六个已公开实体均能从原来源查看，全程未算入普通奥秘。呓语魔橱生成的未公开奥秘仍进奥秘栏。直接执行三个生成来源的 Firestone 原函数，两处入口在标准或狂野的 33 个职业组合均包含这六个实际结果的卡号。11 月 12 日 11:19 已构建 Windows 调试版，真机同屏和竞技场符咒实盘待验收。

### 已使用行的后续效果召唤

- Firestone 将预言师、警卫犬和擎天雷龙标为在场召唤来源，候选函数分别见 528517、521163、515460。HearthMate 点击原卡行可查看「后续效果召唤」。以公开创建者、同控制方、直接效果块和新随从实体确认归属。原卡打出当次的召唤保留原区块。地标须由同一效果块的冷却标签确认启动，快照恢复、变形、复生和游戏重置不计为新产物。
- 首次扫描十份日志得到 293 条符合初筛的事件，生产回放中 187 条在对应的来源行显示。原 345 条共用规则占其中 17 条，预言师 14 条和擎天雷龙 1 条显示成功。另两条来自 11 月 2 日变形后的警卫犬，第 559130、559164 行分别创建 `TLC_249` 和 `UNG_809t1`。首次回放缺少变形来源行，补齐后见下节。
- 同一日志第 240171 行附近，预言师实体 50 的亡语确实召唤了 6 费奥卓克希昂 `CATA_497`。HearthMate 显示该实际结果。两端以牧师、未知起始牌表实算的标准候选均为 64 张，均由兆示开局组规则排除它。继续核对该局的初始牌表以及召唤池是否采用同一兆示门槛。
- Chromium 使用标准回放帧，锁定记牌器后点击预言师行，显示强能机械虎及另一区的 64 张候选。11 月 12 日 08:38 的 Windows 调试版已构建。现有竞技场日志未观察到这种召唤，地标后续召唤及炉石同屏仍待实战验收。

#### 原地变形后的来源卡

- Firestone 61712–61756 将在场变形作为独立事件，77168–77218 以同一实体号更新场上身份，并在「其他」保留旧卡和变形目标。HearthMate 在公开的在场身份改写中，要求同一实体、同一对手控制方及已知随从的新身份。衍生区为新牌登记「变形 ×N」，与从牌库拉出、复活、召唤的入场次数分开。原来的打出或召唤记录仍按当时牌号保留。新卡行补上已知稀有度底色。
- 11 月 2 日的实际回放中，实体 165 打出烈焰元素后在第 555963 行变成警卫犬。警卫犬有一条变形记录，零次召唤入场，原烈焰元素仍在已使用区。点击锁定后的警卫犬行，详情显示炽烈烬火、烈焰元素两张实际结果和独立的 16 张候选。两次后续效果都有公开创建者，原始块的效果索引分别为 0 和 -1。后一张烈焰元素仍只作为公开产物显示。压缩回放里确认该次变形附有 `CATA_567e`，死亡时召回变形前的烈焰元素。
- 预言师漏选样本已确认是标准天梯，召唤方为对手泰兰德。第 240121 行亡语治疗该英雄 6 点，第 240137 行嵌套的召唤块创建奥卓克希昂。本局第 223850 行另有一张奥卓克希昂来自我方牌库。扫描九份去重本机日志，14 个公开创建该牌的事件里，此处是唯一一次预言师召唤。对手开局牌组证据及候选修正见下节。

### 裂魂者开局复制牌提供兆示证据

- 同局开局第 219381–219490 行，牧师的裂魂者阿扎莉娜实体 56 创建并标记了牌库实体 77。第 227276 行同一实体抽入手，仍然隐藏。第 230852 行生产解析器确认该实体以末世特使 `CATA_722` 打出，两种创建者引用均指向 56。末世特使是裂魂者开局牌库的一部分，属于兆示组。
- 候选筛选现在用开局创建块、同一实体、控制方、创建者及公开牌号确认复制牌。已确认的开局复制牌可补充导入的牌表。变形或断线会使尚未确认身份的复制证据失效，已确认的起始身份仍可用于筛选。
- 生产回放中，末世特使公开后，预言师的标准候选从 64 张增到 65 张，只新增奥卓克希昂。第 240171 行实际召唤命中。将第 219381 行的开局块发起者换成另一实体后，候选仍是 64 张。执行 Firestone 2308–2326、2432–2469、528514–528526 的原函数，以牧师及同一份可证开局牌作输入，两入口均返回相同的 65 个卡号。无牌表输入仍为 64 张。
- 重新解析原有十份日志后，552 条创建事件中 418 条属于共用规则的公开主池产物，418 条均命中。345 条规则的逐卡证据矩阵已更新，其中仍有 286 个来源没有直接实战样本。11 月 12 日 17:04 Windows 调试版已构建。裂魂者开局复制在狂野、竞技场以及游戏内同屏表现仍待验收。
- 11 月 12 日 08:47 的 Windows 调试版包含以上变形卡行。Chromium 使用生产回放帧核对行标记、命中和整卡面板。实际炉石窗口、当前竞技场和重连变形仍待核对。

### 地标启动与已使用行

- Firestone 65280–65308 在地标自己的 `POWER` 块结束时检查 `LOCATION_ACTION_COOLDOWN`，并在 83165–83176 更新启动计数。HearthMate 以已在场的地标、控制方、当次效果块的序号和同块冷却标签确认启动。隐藏产物还须有同一来源实体的公开创建者。已使用详情在产物公开打出后显示「启动地标生成的已揭示卡牌」。候选可用最近一次已确认的启动上下文，来源入场自身的结算仍按原有出牌路径。
- 345 条中有五个地标。安保盲区 `JAIL_987`、血瓣群系 `TLC_449`、远足步道 `VAC_517`、潮汐之池 `VAC_522` 在既有标准、狂野及竞技场基线的两端实际筛选按牌名一致。永时坚垒 `TIME_446` 继续按卡文和选项归档保留任意职业的 5 费及以上恶魔。37.2 标准原片确认中立恶魔选项、首张随从实付 1 费及另一张随从恢复原价。 [原局和双语回执](#372-费用附魔和魂狱破坏者的标签)
- 标准局安保盲区实体 23 的三个启动分别生成实体 133、174、237。前两张在 157459、156956 行公开为时流亡魂 `TIME_214` 和冰脊剑龙 `DINO_413`，均进入启动产物区并命中 49 张候选。237 未观察到公开打出。另一份日志的远足步道实体 174 在 221873 行创建手牌 177，221876 行确认启动，未观察到该产物公开打出。其余三张缺少启动实盘样本。
- 同一日志将冷却标签改成数字 `2353` 后，两张产物仍正确归属。移除该标签后，两张均退出实际结果区，49 张候选仍可查看。Chromium 加载真实回放帧，点击安保盲区行后显示两张产物和 49 张候选。11 月 12 日 05:51 已构建 Windows 调试版，当前赛季的狂野、竞技场和游戏窗口同屏仍待验收。
- 远足步道 `VAC_517` 的狂野潜行者样本在 11 月 1 日 11:38 会话。第 221770 行把三选一绑到地标 174，第 221819 行确认选中实体 177，第 221875–221876 行确认来源与地标冷却。第 221823、221849 行公开两张未选牌 `TSC_919`、`CFM_652`。两端都包含这两张牌，HearthMate 164 个卡号、Firestone 179 个卡号，按牌名相同，差集是 15 个同名版本。选中的实体入手时仍未知，逐卡表记为部分公开选项。

### 喷发火山的火焰协同与启动

- Firestone 19.5.8 第 257920 行高亮同侧手牌和牌库的火焰法术，也含标记为可生成火焰法术的主动法术。第 256325–256326 行从实际火焰法术反查手牌和牌库的火山，HearthMate 在悬停我方手牌时接入该反查。第 121473–121475 行使用控制方本回合的出牌表判定强化，第 249933、250293 行排除已被反制的牌。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/123163-erupting-volcano/) · [19.5.8 本机参考包](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js) · [强化回调实算](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/firestone-will-be-active.log)
- 在场提示绑定地标实体、控制方和实际回合。该地标公开的 `POWERED_UP=1` 可证实强化。缺少标签时，用该方本回合从手牌成功施放的已知火焰法术补证。反制、自动施放和未封口的出牌不能补证。换回合或地标离场后清除提示。强化条件与剩余次数、冷却分别查询。 [定向回归](../crates/hm-core/tests/d63_highlights.rs) · [修正前回执](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-before.log)

两份构建 255790 的标准原始日志有五次启动。每次的伤害取自同一地标 `POWER` 内的 `Meta=DAMAGE`，生产回放另核对冷却为 1，并消耗一次使用次数。火山和烈火炙烤的英文卡文、费用、学派与相关卡面字段在 255790 和 258741 一致。 [卡表对照](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-card-defs.txt) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-production.log)

| 样本 | 回合与地标 | 启动块／最后一击 | 实际伤害 | 剩余次数 |
| --- | --- | --- | --- | --- |
| 归档 `Power.raw.log` | 12，我方 70 | 13301／13398 | 6 次各 1 点 | 2 |
| 同一局 | 13，对手 42 | 14990／15094 | 6 次各 1 点 | 2 |
| 同一局 | 17，对手 42 | 20207／20255 | 3 次各 1 点 | 1 |
| 同一局 | 18，我方 70 | 21765／21867 | 6 次各 1 点 | 1 |
| 11 月 26 日 `Power.log` | 15，对手 21 | 39484／39587 | 6 次各 1 点 | 2 |

第 17 回合先启动地标，只造成 3 点。第 20375 行才公开打出的烈火炙烤 `CATA_585`，第 20405 行火山收到 `POWERED_UP=1`。11 月 26 日的对局则在第 38541 行先公开烈火炙烤，再于第 39286 行为同一火山写入强化标记，随后实际造成 6 点。两份原始输入双语共 10 个检查点通过。258741 双语在标准、狂野、普通和地下竞技场的双方受控输入共 16 组通过。 [归档证据回执](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-production.log) · [可重跑入口](../target/codex-firestone-continuation/hammer-replay/src/bin/erupting_volcano.rs)

从固定的 258741 卡表生成了火山的规则夹具条目。共享分支的规则与测试同步后，`hm-core` 与 `hm-golden` 全量通过 1,627 项，5 项沿用原忽略标记。将火山的卡牌详情计算提取为独立函数后，严格 `hm-core` Clippy 和火山定向回归再次通过。 [规则夹具](../fixtures/rules/rule-cards.json) · [全量回执](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-core-golden.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-clippy.log) · [定向回归](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-after-refactor.log)

并行补入自伤协同与秘典翻译官后，共用夹具按当前规则和 258741 固定卡表复验，4,179 条与离线重生成一致。夹具专项复跑通过，协调会话的 `hm-core` 与 `hm-golden` 全量通过 1,629 项，沿用 5 项忽略。 [夹具专项复跑](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/volcano-rule-fixture-synced.log) · [同步后全量回执](../target/coordination/overlay-removal/258741/tome-translator/core-golden-final.log)

12 月 2 日按卡名、烈火炙烤、火焰海盗战和帝国余孽筛查公开片源。两轮 B 站索引去重共 67 条，最新片源发布日期为 12 月 1 日 12:29。Cogwebs 有当版帝国余孽实战，其公开起始牌表没有火山。37.2 火山同次启动的录像或原始日志仍待核实。 [卡名搜索回执](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/bili-volcano-index.json) · [火焰海盗战查询回执](../target/codex-firestone-continuation/actual-evidence/dec2-erupting-volcano/bili-fire-warrior-index.json) · [Cogwebs 原片及牌表](https://www.youtube.com/watch?v=wzzPl9zo3t4)

### 无畏的火焰杂耍者与同侧自伤协同

Firestone 19.5.8 的 `fearless-flamejuggler.ts` 第 122064–122065 行和第 256666–256668 行分别查询同侧手牌、牌库的自伤来源及反向联动。HearthMate 接入无畏的火焰杂耍者 `VAC_942`，与影随员工 `WORK_032`、烬根毁灭者 `FIR_955` 共用 37.2 的 78 个归一化来源卡号。补入灵魂炸弹、会伤害全部角色的牌，以及可在抽到或回合内结算的自伤牌。可观察区域仍以各方自己的实体为准。 [现版卡库](https://api.hearthstonejson.com/v1/258741/zhCN/cards.json) · [卡号及版本回执](../target/coordination/overlay-removal/258741/tome-translator/version-and-rules.json)

生命值或护甲支付按照暴雪的构筑规则处理。赤红汲取的生命支付、脱罪力证的伤害上限，以及灰烬元素只对敌人造成的伤害均不计入自伤协同。杂耍者和影随员工的规划描边限于尚待打出的实体，烬根毁灭者可继续查询同侧手牌和牌库。描边指示可用的协同来源，实际扣血与战吼结算由游戏记录确认。 [暴雪 26.0 规则](https://hearthstone.blizzard.com/en-us/news/23934449/26-0-patch-notes) · [侧别、生命支付与离手回归](../crates/hm-core/tests/d63_highlights.rs)

37.2 双语生产卡库的四种赛制均查到同一组已知自伤实体和反向关联。三种无效来源与对手的同名灵魂炸弹各有对照，核心复刻烈焰小鬼亦命中。 [八组生产回放](../target/coordination/overlay-removal/258741/tome-translator/current-modes.json)

### 教父卡扎库斯的实际庭审

教父卡扎库斯 `CAP_405` 的战吼先分两次选择组件，最后选择庭审持续时间。Firestone 19.5.8 第 123342–123394 行从庭审实体的 `MODULAR_ENTITY_PART_1/2` 读取实际配方。其关联表仍提供九种可选组件和三种庭审。HearthMate 的庭审详情现在按实体和控制方读取已公开的组件及持续时间。对手的选择菜单中未公开的卡号保持未知。庭审入手后，确认公开创建者和实际卡号才把它归到对应的卡扎库斯出牌。同一实体再次打出时，前一次生成的庭审留在较早记录。 [Firestone 19.5.8](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js) · [修复前生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/production-before.log)

三份标准天梯原局均由 `BuildNumber=255790`、`GameType=GT_RANKED` 和 `FormatType=FT_STANDARD` 确认。表内回合是日志全局 `TURN`，持续时间按施法方后续回合计算。压缩回放行号包含 `#HMSNIP1` 首行。

| 原始样本 | 创建者 → 庭审实体 | 实际庭审与计时 | 公开选项及实际执行 |
| --- | --- | --- | --- |
| 11 月 26 日 `Power.log`，版本行 191386–191388 | 控制方 1，卡扎库斯 10 → 庭审 297，222943–222951 行入手 | 快速庭审 `CAP_405tb1`，7 费；第 25 回合入手，第 27 回合打出后立即结算 | 225528–225529 行的配方为走私罪责 `CAP_405t3` 和假证精华 `CAP_405t7`。两组件在 225575–225586、225636–225671 行各自执行。前者从控制方 2 转移一张奥卓克希昂 `CATA_497`，后者给手牌实体附加 `CAP_405t7e`。 |
| 11 月 4 日回放 `26716fc7…`，版本行 484–486 | 控制方 1，卡扎库斯 31 → 庭审 220，22313–22317 行入手 | 艰涩庭审 `CAP_405tb2`，4 费；第 16 回合打出，第 18 回合达到 1/1 并结算 | 22401–22402 行的配方为走私罪责 `CAP_405t3` 和违禁物品 `CAP_405t4`。两组件在 25258–25268、25302–25461 行各自执行，第一项转移一张附眼战槌 `BE_349`，庭审随后离开任务区。 |
| 11 月 5 日回放 `d23454af…`，版本行 505–507 | 控制方 2，卡扎库斯 35 → 庭审 131，7884–7888 行入手 | 无尽庭审 `CAP_405tb3`，0 费；第 8 回合打出，第 10、12、14、16 回合依次推进，4/4 时结算 | 7951–7952 行的配方为走私罪责 `CAP_405t3` 和假证精华 `CAP_405t7`。两组件在 19261–19273、19307–19335 行各自执行，第一项转移一张被俘的纳斯雷兹姆 `JAIL_890`。 |

实际执行另取组件自身已封口的 `POWER`，要求实体创建者、当前控制方和父块的庭审一致，且有 `CREATOR_DBID` 时也须相符。快速庭审挂到同次施放结果，延迟庭审挂到该实体的 `TRIGGER`。延迟进度继续使用游戏的 `QUEST_PROGRESS` 和 `QUEST_PROGRESS_TOTAL`。这样等待中的庭审也可显示已公开配方，实际执行栏随日志更新。 [生产解析](../crates/hm-core/src/log/power/kazakus_trials.rs) · [状态与详情](../crates/hm-core/src/tracker/kazakus_trials.rs) · [三份原局的中英文生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/production-final.log)

258741 中英文随包卡表均含本体及庭审家族的 18 个实体，256589 英文卡表与 258741 的相关字段一致。归档的 255790 固定英文卡表还保留热修前的四条卡文，更早的走私罪责写的是转移两张。三份原局中它各只转移一张，与 37.0.2 热修和 258741 一致。护场强化和召唤组件只有版本卡文对照，三个原局未选这两项。 [暴雪 37.0.2 热修](https://news.blizzard.com/en-gb/article/24307311/37-0-2-patch-notes) · [卡表字段对照](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/card-version-pinned-compare.log)

12 月 2 日 Gahan_DM 的公开标准术士原片补到 37.2 的艰涩庭审。2:22 牌表含卡扎库斯，26:24 前一局结算出现「亚煞极苏醒」活动任务的 715/750 进度，26:26 在「标准模式」的排位入口仍显示同一活动条，26:27 随即进入下一局。活动由 37.2 上线公告确认，卡号按当日 258741 卡表对照，数字 `BuildNumber` 待同局原始日志确认。 [暴雪上线公告](https://hearthstone.blizzard.com/en-us/news/24315645/patch-372-is-now-live-battlegrounds-season-15-new-event-and-more) · [标准牌表原片](https://www.twitch.tv/videos/2946966874?t=2m22s) · [活动与紧接的入场画面](https://www.twitch.tv/videos/2946966874?t=26m24s)

| 同局时间 | 原片可见证据 |
| --- | --- |
| 28:58、29:03–29:04 | 打出 3 费 3/3 卡扎库斯。第一轮是毁伤获罪 `CAP_405t1`、可疑快刀 `CAP_405t5` 和违禁物品 `CAP_405t4`，选毁伤获罪。可疑快刀在画面上已是 +2/+2。 |
| 29:05–29:08 | 第二轮是合谋获刑 `CAP_405t2`、走私罪责 `CAP_405t3` 和暴君补剂 `CAP_405t9`，选暴君补剂。随后从 0、4、7 费三种庭审中选 4 费艰涩庭审 `CAP_405tb2`。走私罪责画面写明只转移一张。 |
| 29:14、29:46–29:47 | 4 费庭审入手，展开的卡文确认两个实选及一回合等待。打出后法力由 4/4 降至 0/4，英雄区显示待结算标记。 |
| 30:29–30:40 | 下一个己方回合开始。30:32–30:38 场上随从互相攻击并阵亡，30:39 出现己方 3/9 虚空领主，和 `CAP_405t9` 关联的 `LOOT_368` 卡面一致。 |

画面确认两组件及召唤结果，源实体与标签的旧版原始记录保留在上表。现版艰涩庭审的配方已加入四模式双方回归，三种庭审合计 24 组。另覆盖反制、未封口、来源或控制方不符、同实体重打与两次生成。快速庭审、无尽庭审仍待 37.2 同版原局。 [实际三次选择](https://www.twitch.tv/videos/2946966874?t=28m58s) · [完整牌文与施放](https://www.twitch.tv/videos/2946966874?t=29m46s) · [下一己方回合实际结算](https://www.twitch.tv/videos/2946966874?t=30m29s) · [回归](../crates/hm-core/tests/kazakus_trials.rs) · [结算画面索引](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/gahan-resolution-frames.log)

`hm-core` 与 `hm-golden` 全量通过 1,634 项，沿用 5 项忽略。严格 `hm-core` Clippy、桌面宿主开发检查通过。 [全量回执](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/full-core-golden.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/core-clippy.log) · [宿主检查](../target/codex-firestone-continuation/actual-evidence/dec2-kazakus-trials/desktop-check.log)

### 狂乱报警机的换位与鲁莽的侦探的亡语

Firestone 19.5.8 在 114305–114314 行将狂乱报警机 `JAIL_502` 登记为公开来源，具体交换对象取自游戏实体。在 130149–130158 行把鲁莽的侦探 `JAIL_447` 的固定产物指定为侦探服 `JAIL_447t`，120206–120216 行的手牌与牌库随从协同已在 HearthMate 登记。`247416`、`256589`、`258741` 的中英文卡面回查覆盖五个相关实体，编号、类型、卡文、身材、费用、系列和机制字段一致。`JAIL_502e` 的卡文单独描述当回合的下一张法术减 3 费，报警机的换位由 `JAIL_502` 的同周期实体移动证明。 [19.5.8 本机参考包](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js) · [报警机官方卡面](https://hearthstone.blizzard.com/en-us/cards/125986-alarm-o-matic/) · [侦探官方卡面](https://hearthstone.blizzard.com/en-us/cards/126479-reckless-detective/) · [三个构建字段对照](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/pinned-build-compare.log)

Wowhobbs 的历史狂野圣骑士原片在 4:40 展开 1 费 0/3 报警机，5:10 打出。5:58 出现己方回合开始，6:03–6:04.5 报警机触发并离开倒数第二个场位，蓝色交换动画连到对手手牌。对手手牌中的 7 费 6/6 预言师 `JAIL_912` 当场进入同一场位，6:06 可读全名。录像具名确认了交换对象，实体号和数值构建号待原始日志确认。按画面重建输入后，生产回放核对预言师进入施法方战场、报警机进入另一方手牌，旁边未交换的暗牌身份仍未知。 [报警机牌面与打出](https://www.youtube.com/watch?v=D7kkE_-KEEs&t=280s) · [回合开始与交换原片](https://www.youtube.com/watch?v=D7kkE_-KEEs&t=358s) · [交换逐帧索引](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/alarm-swap-exact-frames.log) · [可重跑输入](../target/codex-firestone-continuation/hammer-replay/src/bin/jail_public_creators.rs)

鲁莽的侦探的确定产物已接入现有对手手牌来源逻辑。新入手实体须处在同一控制方的侦探 `TRIGGER`，源实体在墓地并保留亡语标记，`CREATOR`、`DISPLAYED_CREATOR` 与 `CREATOR_DBID=126479` 相互吻合。日志后来公开创建者冲突时撤销识别。在场触发、卡号冲突与其他来源均在回归中保留未知。实物公开后仍由通用身份记录接管。 [修复前复现](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/production-before.log) · [定向回归](../crates/hm-core/tests/jail_public_creators.rs) · [258741 双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/bilingual-production.log)

当前公开样本以 37.2 的同局画面或带构建号的原始日志验收。HSGuru 检索了六个职业的标准和狂野主播牌表，共 425 行。Firestone 公开牌表截止于北京时间 10:59:58，6,807 行标准与 4,869 行狂野中，报警机出现在标准圣骑士与战士、狂野战士的三个牌表，分别为 59、61、85 局的汇总。两个来源当前只提供排查线索或牌表。HearthArena 历史猎人轮第六选可核对侦探入组，三败终局，版本和实际亡语待确认。37.2 普通和地下竞技场的当季选秀系列均不含「逃离紫罗兰监狱」，两张牌的现版实盘优先查标准、狂野或明确记录场内生成的样本。 [主播牌表首轮](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/public-index.json) · [圣骑士和战士复核](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/public-index-followup.json) · [历史猎人选秀记录](https://www.heartharena.com/arena-run/a9k2i5) · [当季轮换](../crates/hm-data/src/cards/db.rs#L115)

两张牌用 258741 中英文生产卡库复跑标准、狂野、普通和地下竞技场八组，覆盖双向移区换控、已知亡语与来源冲突。`hm-core` 与 `hm-golden` 全量通过 1,637 项，沿用 5 项忽略，严格 Clippy 和桌面宿主开发检查通过。 [全量回执](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/full-core-golden.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/core-clippy.log) · [宿主检查](../target/codex-firestone-continuation/actual-evidence/dec2-jail-public-creators/desktop-check.log)

### 时光卫士露妮的暂离与返手

258741 中英文卡库确认时光卫士露妮 `TIME_EVENT_998`（121676）是 5 费 5/5 圣骑士随从，战吼把己方手牌中所有随从送入两回合后的未来，之后带 +5/+5 返手。时光旅行 `TIME_EVENT_998e1`（123414）是暂离效果，身处何时？ `TIME_EVENT_998e2`（123415）是返手附魔。Firestone 19.5.8 第 131010–131022 行将本体和 `e1` 列为公开来源，暗牌身份保持未知。第 140808–140812、208505–208544 行给己方手牌快照和出牌回合做倒数展示。第 224717–224775 行还记录了 `e1` 可附着玩家实体，返手路径的动画来源可能是英雄。 [官方卡面](https://hearthstone.blizzard.com/en-us/cards/121676-runi-temporal-guardian/) · [258741 CardDefs](../target/coordination/overlay-removal/258741/CardDefs.xml) · [19.5.8 本机参考包](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js)

Onithunder 的历史原片是对夜之魇的单人演示。3:40 打出露妮，3:42 手牌可见正义保护者、伊瑟拉，翡翠守护巨龙和时光探险者露妮，3:46 三张离手。3:54 再出现己方回合，3:56 开始返手。画面有剪辑，原始回合计数和实体号待日志确认。这个片段确认三张牌的可见身材变化，也能区分之后正常抽到的同名保护者。 [出牌与三张手牌](https://www.youtube.com/watch?v=oXDq2zjLsdY&t=220s) · [返手](https://www.youtube.com/watch?v=oXDq2zjLsdY&t=234s) · [逐帧索引](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-historical-frames.log)

| 展开画面 | 卡牌 | 常规身材 → 返手身材 |
| --- | --- | --- |
| 4:02 | 时光探险者露妮 `WON_053` | 3/4 → 8/9 |
| 4:04 | 伊瑟拉，翡翠守护巨龙 `EDR_000` | 4/12 → 9/17 |
| 4:05 | 正义保护者 | 1/1 → 6/6。同次返手之后新抽到的另一张，在 3:57–4:01 显示为 1/1。 |

修复前，生产解析收到明确的 `e1` 进入 `PLAY` 后，持续效果查询仍无结果。现按已有临时玩家效果规则登记 `e1`，仅在活动附魔可见时显示在其控制方，离场后撤销。相同实体 `SETASIDE → HAND` 的返回和公开 `e2` 依旧由通用实体与附魔路径处理，另一张手牌不继承附魔。受控输入里对手返还的暗牌保持未知。倒数数值等 37.2 原始记录确认。 [规则](../data/rules/deckAffect.json) · [回归](../crates/hm-core/tests/runi_temporal_guardian.rs) · [修复前](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-before.log) · [定向回执](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-targeted.log)

258741 中英文生产卡库的标准、狂野、普通及地下竞技场双方共 16 组受控回放通过。玩家效果清单从 166 增至 167，核对旧表哈希后只加入 `e1`。`hm-core` 与 `hm-golden` 全量 1,640 项通过，沿用 5 项忽略。新增回归与核心库通过严格 Clippy。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-bilingual-production.log) · [全量回执](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-core-golden-final.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-clippy.log)

12 月 2 日复查 HSGuru 标准 34 条、狂野 16 条圣骑士主播牌表，未见露妮。Firestone 的公开 `last-patch` 圣骑士对局表记录普通 248 次、地下 1,819 次打出，均无逐局标识。`nilatarion` 同日原片在 0:55 显示地下大厅和 4 胜 1 负，抽查其后至 42:50 的圣骑士手牌、对局内候选与结算，未定位露妮。37.2 原局仍需同次战吼、实际经过的己方回合、返手时的实体身份及附魔证据。 [直播牌表与竞技场统计回执](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/runi-public-sources.json) · [波兰语原片](https://www.twitch.tv/videos/2946977352?t=0m55s)

### 辛艾萨莉之火的牌库替换与费用

258741 中英文卡库确认战士法术辛艾萨莉之火 `TSC_944`（72632）将整副牌库替换成原价至少 5 费的随从。替换牌附魔「熔火深渊」`TSC_944e`（74893）将该实体的基础费用设为 5。Firestone 19.5.8 第 134709–134726 行的候选回调筛随从和原价至少 5，第 243772–243783 行把牌库原有牌面改为未知随从、来源 `TSC_944` 和当时的 5 费。 [258741 卡表与附魔](../target/coordination/overlay-removal/258741/CardDefs.xml) · [Firestone 19.5.8 本机参考包](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js)

修复前，生产入口对这张牌查不到候选池，确认施放后仍保留原牌表的可信状态，已附着 `TSC_944e` 的 15 费样本抽入后仍读到 15 费。现登记四模式的随机随从候选及成功施放后的牌库替换。被反制时保留原牌表，明确受替换的实体撤销旧牌面。牌库中的公开新牌和后续抽到的副本可按已观测附魔显示 5 费，明确的 `COST` 标签优先。没有牌面证据的对手抽牌仍为暗牌，来源也要求与对应结算相符。 [修复前回执](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-before.log) · [规则与定向回归](../crates/hm-core/tests/fires_of_zin_azshari.rs)

以同一构建在标准、狂野、普通和地下竞技场各跑 11 个职业，双语共 88 组。每组的我方手牌和对手已用牌入口一致。标准与 Firestone 逐卡号一致，各职业为 288、293 或 296 张。狂野和两种竞技场含同名重印表示差异，按名称合并后的 88 组全相同。双语双方的受控回放另外验证了替换、公开新牌留在牌库、实际抽牌、下一回合仍为 5 费，以及随后的实际 3 费 `COST` 覆盖。 [候选差集](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-pool-diff.json) · [回放探针](../target/codex-firestone-continuation/hammer-replay/src/bin/fires_production.rs) · [双语各模式回执](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-bilingual-verified.log)

从本机、公开归档和仓库样本扫描 844 份去重对局输入，未找到 `TSC_944` 或 `TSC_944e`。Dreads 2023 年的竞技场原片 10:40 拍到牌库替换效果，作为历史画面对照。37.2 仍待同局的实际抽牌、费用、实体号和标签顺序。 [历史竞技场原片](https://www.youtube.com/watch?v=CG98GwZnqhE&t=640s) · [原始日志扫描范围](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-raw-log-search.json)

一只久兰 2024 年发布的同局片段提供了一次具名抽牌。0:04 展示脱困古神尤格-萨隆 `YOG_516` 的技能，0:10 是诱引狂乱 `YOG_516t2` 结算及随机施放的辛艾萨莉之火，施法方仍为 11/11 法力。1:00 显示该方下回合开始，1:03 新牌进入右侧手牌，1:05 展开是当时为 5 费的亚煞极 `OG_042`，258741 卡表中的原价为 10。这个片段记录了历史自动施放和后续抽牌。37.2 自动施放的日志分支仍待原局。 [技能与施放](https://www.bilibili.com/video/BV1C2miYPEU4/?t=4) · [抽入与费用](https://www.bilibili.com/video/BV1C2miYPEU4/?t=60) · [高清关键帧清单](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-short-cn-draw.log)

完成时的 `hm-core` 与 `hm-golden` 全量 1,645 项通过，沿用 5 项忽略。核心库与新增回归通过严格 Clippy。规则夹具登记本体，附魔用 258741 生产卡库与回放校验。 [全量回执](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-core-golden-clean.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-1930-keysmith-fires/fires-clippy-final.log)

### 艾泽拉斯的勇士的阵营候选和费用

258741 卡库确认艾泽拉斯的勇士 `WON_113`（102657）为传承系列 4 费中立法术，选择阵营后随机获取该阵营的两张传说随从，各减 2 费。Firestone 19.5.8 第 118375–118400 行通过公开来源按卡号读取固定关系，两种语言的分支各五张。本体的静态关系也包含两张选择牌。HearthMate 对未公开阵营的生成暗牌列十张随从，明确来源是选择实体时收敛至该阵营的五张。 [31.0 发布公告](https://hearthstone.blizzard.com/en-us/news/24149389) · [258741 CardDefs](../target/coordination/overlay-removal/258741/CardDefs.xml) · [19.5.8 固定关系](../data/firestone-pack.json)

| 选择 | 固定候选 |
| --- | --- |
| `WON_113a` 为了联盟！ | 布莱恩·铜须 `LOE_077`、大法师安东尼达斯 `EX1_559`、先知维伦 `EX1_350`、提里奥·弗丁 `EX1_383`、瓦里安·乌瑞恩 `AT_072` |
| `WON_113b` 为了部落！ | 暗影猎手沃金 `BAR_080`、凯恩·血蹄 `EX1_110`、希尔瓦娜斯·风行者 `EX1_016`、洛瑟玛·塞隆 `RLK_593`、格罗玛什·地狱咆哮 `EX1_414` |

修复前，同一受控日志输入能读出本体或选择牌为创建者，候选为空且费用未修正。现沿用公开创建者规则及永久生成减费。258741 中英文生产卡库在标准、狂野、普通与地下竞技场对三种来源各跑一次，共 24 组通过。回放覆盖暗牌未揭示、同名原有手牌不受影响、揭示后减 2 费及明确 `COST` 优先。Firestone 19.5.8 回调复跑 264 组，两阵营逐卡号一致，本体的静态关系多两张选择牌。 [修复前](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-baseline.log) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-bilingual.log) · [Firestone 回调对照](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-firestone-comparison.log) · [定向回归](../crates/hm-core/tests/champions_of_azeroth.rs)

公开原始材料中找到一份 build `221908` 的标准好友局。远古雕文 `CORE_UNG_941`（来源实体 66）的发现公开了 `WON_113` 实体 86，以及由 86 创建的两个选择实体 87、88。实选 85 在后来打出时揭示为自燃 `GDB_456`。生产解析器复跑确认五个实体的卡号和创建者，37.2 的两个阵营仍待能绑定同次施放、两张实际入手及各自费用的记录。 [标准好友局的发现选项](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/tidepool_pupil.log#L2082) · [实选揭示](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/tidepool_pupil.log#L3156) · [生产解析回执](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-historical.log) · [原始日志扫描](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-raw-log-search.json)

合入同工作区的重新打包测试清单后，`hm-core` 与 `hm-golden` 全量共 1,648 项通过，5 项沿用忽略。`hm-core` 严格 Clippy 已通过。 [全量测试](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-core-golden-final.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/champions-clippy.log)

### 在场触发与召唤来源详情

- 已公开入手的生成牌现可按创建者、控制方及自身 `TRIGGER` 序号归到对手衍生行。11 月 1 日狂野天梯 `11_38_16` 会话中，星系远征军 `GDB_862` 实体 165 在两次恩佐斯效果里共结算四次亡语。第 257599–257763、264055–264206 行八张入手均归远征军。Firestone 520610–520624 返回 169 个卡号，按同名版本合并为 154 张，与 HearthMate 相同，八张均命中。把实体 167 的晚到 `DISPLAYED_CREATOR` 改成恩佐斯，只撤销该实体的结果。
- 同日标准天梯 `15_36_15` 会话第 1150988、1151032 行，低语之石 `TLC_467` 实体 127 的亡语分别生成 `CATA_528`、`CATA_533`。与 Firestone 532367–532381 同为 11 张候选。第 631275、631332 行妖术长官 `JAIL_806` 的两次战吼在同一次打出中生成 `TLC_236`、`CORE_EX1_312`，两张均进入出牌结果区，Firestone 521437–521451 与 HearthMate 同为 87 张。三个来源均由原我方日志切换席位核对。Chromium 锁定时可点开远征军衍生行，显示八张结果卡位与 154 张候选。真实对手视角和游戏同屏待验收。

- 对十份日志中原 345 条来源逐实体扫描。排除已有出牌序号及地标启动的记录后，有 61 张隐藏入手，28 张后来公开打出。26 张有相同来源实体和控制方的 `TRIGGER` 块，涵盖 11 个来源，包括亡语、回合结束、攻击和同一来源重触发的战吼。现在保留触发当时的候选上下文和独立序号。公开打出后按原创建者归属到卡行，界面显示「触发效果生成的已揭示卡牌」。
- 回放中 26 张直接触发的产物全部进入对应卡行，21 张的来源曾从手牌打出，5 张的来源为召唤进场。「衍生 / 召唤」的卡行现在也可点击。Chromium 从锁定的痴梦树精 `EDR_530` 召唤行打开波涛形塑 `TIME_701` 及 44 张候选，验证了直接命中和卡图结果。
- 收集者沙库尔 `CORE_CFM_781` 由法师控制，从法力风暴召唤入场。标准日志 195580 行的攻击和 195593 行的创建者均指向实体 359，第 196546 行揭示生成的恶魔猎手随从邪能响尾蛇 `CORE_WC_701`。实际双方职业为法师和萨满。用这些输入直接执行 Firestone 527688–527704 的生成与手牌推测回调，两者都只给出 84 张萨满牌，漏掉实战产物。HearthMate 的 889 张候选含该随从，保留现版「另一个职业」的限制。此例确认候选范围能跨到第三种职业。
- 同一批 28 张逐张比对，HearthMate 候选全部包含产物，Firestone 的两处回调各包含 27 张。其中迅猛龙先锋的栉龙与影焰晕染的毁灭之焰通过代理生成，实际结果在下一节接入。11 月 12 日 06:01 已构建 Windows 调试版。这一批真实事件来自标准，狂野、竞技场和游戏窗口同屏仍待核对。

### 黑暗之赐代理的公开产物

- Firestone 58885–58924 将黑暗之赐 `EDR_102t` 产物归回原牌。HearthMate 用原牌的 `PLAY`、原牌 `POWER`、代理 `POWER`、双方控制者以及产物的公开创建者核对同次结算。产物之后公开打出时，核对原牌和代理的实体号，并保留当次结果。代理的两个父标签矛盾或产物公开时的创建者冲突，均不记录实际结果。牌曾入库再抽回时，已使用详情继续等其身份公开。
- 迅猛龙先锋 `CORE_EDR_004_2026` 的来源 56、代理 104、产物 106 分别在 369629、369654、370886 行关联。栉龙 `TLC_603` 第 370890 行入库，第 373011 行抽回时仍无公开牌号，第 373325 行完成公开出牌。影焰晕染 `FIR_939` 的来源 60、代理 125、产物 128 分别在 42249、42293、42458 行关联，第 44322 行完成公开出牌，产物为毁灭之焰 `CATA_586`。两张均已进入来源详情，候选仍包含对应牌号。替换代理的父实体或产物最终的创建者，两张均不进入实际结果区。Chromium 核对了影焰晕染的实际产物和 50 张候选。
- 345 条中有 10 个卡号的牌面涉及黑暗之赐。十份日志里确认三种来源共六次代理入手，其中上述两张后来公开打出。第三种来源黑暗的龙骑士 `EDR_456` 只观察到暗牌入手。另有不在 345 条中的永时之翼 `END_027`、梦魇供能 `EDR_528` 各三次代理入手，三张后来公开打出，候选和产物接入见下一节。11 月 12 日 06:10 已构建 Windows 调试版，实际结果样本来自标准。
- 11 月 13 日以当前解析器重放 150 份完整本机片段，得到 74 次共用来源暗牌公开打出。用原始日志会话名、开局时刻、来源和产物实体对齐回放副本。迅猛龙先锋的栉龙、影焰晕染的毁灭之焰在完整日志与片段均归属正确，逐卡表原先缺少这两条出牌详情关联。Firestone 的生成和手牌推测回调在当时职业、标准口径下分别给出 66、50 张，两张产物均命中。补记后出牌揭示关联为 81 条，直接证据卡号仍为 63。

### 永时之翼与梦魇供能

- 永时之翼 `END_027` 的 Firestone 532477–532498 用狂野合法且标准非法的龙，按生成方职业筛选。HearthMate 将现有过去牌池接入对手暗牌和已使用详情。三次牧师生成均列 81 张候选，第 700058 行公开打出的团本首领奥妮克希亚 `ONY_004` 命中并列入实际结果。Firestone 两个回调按同名计 89 张，多出的八张都在既有 Q26 名单。光明之翼、冰喉、始生幼龙、暮光幼龙、窜逃的黑翼龙、精灵龙、贪睡巨龙、辟法巨龙均有标准同名版本，沿用已裁定的排除规则。[Q26 旧版本名单](card-support-q26-past-excluded.md)
- 梦魇供能 `EDR_528` 复制施法者对手牌库中的随从，连击赋予黑暗之赐。Firestone 524853–524860 用施法者对手的牌库实体筛随从。对手施放时，HearthMate 保存我方在当次入手时已知的随从牌号。牌库有未知身份时，标题显示「牌库已知」，未知牌的类型不推测。有完整可信牌库时显示完整可选随从。当前手牌与已使用行都读取这份历史快照。
- 用当局的 `Decks.log` 和 `Power.log` 按时间顺序回放，第 251359、254942 行的两次结算分别得到 16、15 张已知随从，均有一张未识别的牌库槽。用相同的已知剩余牌运行 Firestone 原函数，两次同名集合一致。两张复制牌在 260462、266582 行打出，均为奥拉基尔，风暴之主 `CATA_153`，按各自结算归属。后来牌库只剩 11 张已知可选随从，最近一次的已使用详情仍有当时的 15 张。去掉 `Decks.log` 后只显示已公开的复制结果。完整已知牌库的定向对照另验证更换当前牌表后，旧手牌保留原候选。
- Chromium 加载第二次结算的回放帧，确认实际产物和「牌库已知 · 15」。11 月 12 日 06:23 已构建 Windows 调试版。狂野、竞技场和游戏窗口同屏待验收。

## P1 竞技场和战棋

| 项目 | Firestone 19.3.2 对照入口 | 状态与补齐条件 |
|---|---|---|
| P1-01 竞技场选牌和地下模式 | 100243、101094、101810–101845、319084–319118 | 已接英雄、英雄技能、选牌与重抽。选英雄的职业胜率与强度已用普通、地下两套各 11 个职业核对；两种模式已接入 11 个职业的英文攻略。选牌确认和旧候选帧已用日志与注入帧对照。英雄技能已用两种模式的缓存核对职业、胜率和样本。当前版本真实技能选择、选择确认、断线恢复与同屏仍待验收。 |
| P1-02 竞技场生成、协同和留牌 | 2435–2454、90630、91678、103129、103196、103364–103378、319454、319608、320276 | 普通和地下竞技场的生成池按本局与卡库版本匹配赛季。轮换未确认时，详情可显示本局来源实体已公开的当次选项。已选区和候选区支持双向协同。观察名单中的 12,707 对 Firestone 参考关系已按直接联动、弃牌风险或条件提示核对。起手悬浮层分别显示两种模式的留牌率、换牌后在手胜率及与同范围职业基准的百分点差。特殊生成、当季精确选秀名单、双职业与当前客户端实战仍待核对。 |
| P1-06 竞技场待战牌表 | `ArenaInfoReader.ReadArenaDeck`、`AddCardsFromSlots`、`arena-decktracker-ooc` 320276–320367 | 地下竞技场待战页和查看套牌页已同屏确认 24 种、30 张。已用牧师皮肤技能验证技能基准与全部卡行统计。切换至没有活动轮次的普通大厅后自动隐藏，地下轮次保持进行中。普通竞技场有套牌、不同职业的技能组合及选秀中的整套交互仍待实机核对。 |
| P1-03 战棋英雄、种族与随从池 | 战棋模块索引 174 项，英雄头像提示 149827，牌面提示 178600，种族提示 323165，分级入口 351457 | HearthMate 有英雄和随从环境层。逐项比对英雄技能、英雄选择统计、随从等级与禁用种族、双打、饰品和异常。 |
| P1-04 战棋面板、对手棋盘历史和高亮 | 棋盘高亮 140963，当前局棋盘提示 312550，战棋计数器 32270 起 | 商店原位已显示单卡、种族、等级、机制和金色规则及三连提示。已接当前英雄技能、饰品和我方场上的自动联动。单人和双打日志已回放，当前游戏版本的落位与重连待验收。还需比对升级、交手轮次、棋盘历史和战力统计。 |
| P1-05 战斗模拟 | 48485、48755、73932、179277、187571、322386 | Firestone 有运行模拟、胜负和致死概率等界面。HearthMate 路线图记录此前移除。作为明确产品差异单列，需要单独核算模型、资源、双打和真机误差。 |

## 外围差异

回放、战绩同步、牌库收藏、成就、开包、直播扩展和社区模块在模块索引中单列。以 [路线图](ROADMAP.md) 的既有产品取舍为准记录，完成核心对照后再处理。旧 G1 和历史回放结果仅对应当时的版本和样本。

## 逐卡索引

记录 Firestone 入口、共用规则、已有字段证据和下一步。729 个推测卡号来自 614 个带推测函数的对象。包含公开创建者/检索登记时是 663 个对象、785 个不同卡号。D63 协同规则另算，三个数字不能相互抵扣。

113 批构筑完整三选一均被两端覆盖，涉及 20 个来源，包含 11 月 13 日狂野练习的蛙生三选一与 11 月 2 日跳脸惊吓的黑暗之赐选项。女巫的学徒另登记 11 月 13 日标准休闲的悬停与实际生成。历史地下竞技场两批真实选项列在独立列。已并入双方直接公开产物、隐藏产物揭示及菲莱克的 14 条直接施放记录。**73 个卡号有直接样本，272 个仍缺这种样本**。同一张牌可能出现在多列，各列数量不相加。56 个卡号在至少一种离线模式有候选差异，包含已裁定的禁配和牌面口径。表中 `Core_UNG_072` 样本沿用两端实际查询的 `UNG_072` 规则，日志保留原始卡号。

- 11 月 13 日 10:36 标准休闲局，`Hearthstone_2026_11_13_10_34_01/Power.log` 第 1875 行公开对手打出的宝石鹦鹉 `CORE_UNG_912`（实体 15），第 1910–1915 行记录暗牌 83 入手及 `DISPLAYED_CREATOR=15`，第 3287–3305 行在打出时公开赛博格族长 `TIME_046` 与创建者。生产回放第 3399 行把它归到宝石鹦鹉当次实际生成。标准猎人候选两端均为 142 张，均包含它。新增一条直接取证来源，普通版 `UNG_912` 继续按自己的卡号记录。游戏窗口已显示对手已使用行，点击展开未取得实机结果。

- 11 月 13 日三条新登记的公开产物来自已同屏的对局。狂野女巫的学徒在 02:08 会话第 1557 行生成台风，蛙生在 03:46 会话第 2329 行将不稳定的原型机入手，标准休闲的女巫的学徒在同会话第 5587 行生成流电爆裂。逐条核对来源实体、生成实体、控制方、入手区域和两端候选。矩阵的公开主池产物为 422 条，全数命中当前 HearthMate 池。三条均来自已有实盘样本的来源，61 个卡号的覆盖数维持原值。11 月 9 日原日志已轮换，保留其先前的三条主池产物及其回放收据。

- 鲜血魔术师 `CORE_RLK_066` 在两份 255790 标准日志重建了六批对手三选一。每批用同局三选一的三个实体、未选牌公开身份、入手牌晚到身份和同实体的 `DISPLAYED_CREATOR` 核对。候选按出牌方的死亡骑士职业查询，256589 的 HearthMate 与 Firestone 候选各 22 张，18 个选项全部命中。11 月 5 日第 363583 行这组含复活的奥妮克希亚 `CATA_155`。该牌在死亡骑士池内，换用另一方的牧师职业会漏掉。两端在这六批无候选缺项。六批来自此前已有直接证据的核心版，原版 `RLK_066` 仍缺实盘样本。
- 对手回放扩至十份构筑日志，并按时间送入各局的 `Decks.log`。队列牌表用于本机玩家，对手起始牌表仍保持未知。逐卡表现有 26 批完整的对手三选一，涵盖 10 个来源，标准 20 批、狂野 6 批。26 批的 HearthMate 入手候选与 Firestone 按当时赛制、来源英雄职业查得的现版候选，逐个卡名一致。跟随足迹 `CAP_002`、钩手拖曳 `CAP_105`、解读手相 `DMF_187` 和冰霜打击 `RLK_025` 的卡号差集来自同名版本。其余 79 次关联揭示因缺唯一三选一、选择前换英雄或未选实体身份缺失，未计入。
- 现版两个候选池均包含 78 个实际选项中的 77 个。唯一例外是 11 月 1 日 `Hearthstone_2026_11_01_15_36_15/Power.log` 的鲜血魔术师。第 337304 行公开第 95 号选项为拼接骑士 `BE_285`，第 337311、337323 行记录 3 血和双鲜血符文，37.0.2 将其改为 4 血和三鲜血。现版两端都按三符文禁配排除该牌。11 月 13 日战网显示 `37.0.2.256589.255790`，新练习局仍在 `Power.log` 506–509 行报告 `BuildNumber=255790`。因此按补丁发布时间（北京时间 11 月 4 日 03:00）与对局日期核分，26 批中 15 批在发布前，11 批在发布后（标准 10、狂野 1）。两端均包含发布后 11 批的全部 33 个实际选项。[暴雪 37.0.2 补丁说明](https://hearthstone.blizzard.com/en-us/news/24307311)
- 命源 `TIME_448` 有两批部分公开的对手发现。11 月 1 日同一标准局第 589232、589408 行均指向牧师控制的施法实体 171。第 589317、589474 行的选中实体 333、335 以暗牌入手，直到对局结束仍未公开身份。第 589261、589290、589420、589448 行公开了四张未选随从。生产回放的两个手牌槽归到同一次施法，均有 323 张候选。Firestone 528478 的同职业标准池有 324 张，四张实际公开选项两端均命中，唯一差异为 Q25 禁配的克苏恩的子嗣 `BE_014`。逐卡矩阵单列这四张，完整样本计数保持原口径。

### 牌库条件的协同描边

- Firestone 94645–94649 的命源和找不同 `TOY_374` 只描边同方牌库里的随从。91836、92819 的埃匹希斯冲击和邪多雷战队采用相同规则。现版卡库有 14 张牌写明「牌库里没有随从」，HearthMate 之前已有详情条件卡图区，但对应牌库行未描边，原生悬停也缺少该区。
- 复用详情的当前牌库阻碍条件结果，覆盖已登记的 44 条规则（含 14 张无随从条件）。描边目标带我方牌库区域，原生悬停把同一批牌放在「让条件不成立的牌」卡图区。用生产解析器喂入抽牌与洗入事件，命源、找不同和永时坚垒在剩余随从入手后撤销该目标，洗入后恢复。当前牌库重复牌也会标出，起始套牌条件继续显示起始牌表的详情。普通和地下竞技场的现场牌表、实际悬停及与 Firestone 同屏仍待验收。
- 原生悬停此前只保留带卡图的分组，宿主确认条件成立后，提示会随着最后一张阻碍牌一起消失。现在保留宿主返回的「条件已满足」，同时显示生成候选整卡。无卡图时省略计数和滚动提示。Chromium 用四个模拟宿主帧核对「命源」有阻碍、抽走最后一张随从、只有条件提示、牌库出现未知牌四种状态。炉石游戏内悬停仍待验收。

### 固定费用条件按手牌实体描边

- Firestone 440658 的 `effectiveCostEqual` 通过 480449–480467 取实际费用，再回退到参考费用。逐个核对 91719–95444 的当前手牌选择器。补登直面托维尔、加兹鲁维、口渴的流浪者、排舞的伴侣、贪婪的伴侣。摇滚巨石、环形山的尼利、水上舞者索尼娅、皮普，强力水霸、吵闹的伴侣从印刷费用改为观察到的手牌费用。
- 同一张牌加费后失去实线描边，另一张同名牌若仍符合则保留。悬停来源实体不参与判断，另一张同名手牌可以参与。无费用观测、无手牌槽或即将离手的牌不画实线。当前牌库中的印刷费用匹配用虚线表示，间接提供法术的牌也用虚线。两个费用分支与原生成候选可同时显示。
- 11 月 13 日真实狂野练习的蛙生三选一中，第 2126 行公开贪婪的伴侣实体 87。回放当时的四张手牌为 6、0、3、5 费，四种印刷 2 费牌只在牌库里，因此只返回四条牌库虚线。定向用例另外核对两张同名伴侣、3→2 减费、2→3 加费、无费用标签和对手手牌。这 10 张的炉石悬停同屏仍待验收。源表另列 23 个含手牌的费用范围选择器，需要逐张核对费用、已支付法力和历史区分。

### 费用上限、下限与抽牌区域

- 核对上述 23 个选择器与 256589 卡文。塔姆辛·罗姆、速逝鱼人、雷鸣流云、炎魔之火、灰叶树精、园地管理员、阳光汲取者莱妮莎改为读取手牌当前费用。新接剃刀野猪、剃刀沼泽兽王、实木手鼓和先行打击。塔姆辛的暗影法术需要至少 1 费，银月城宣传单的神圣面和能提供暗影法术的牌显示为虚线。先行打击的手牌条件是至少 5 费的随从，牌库随从显示为条件满足后的抽牌候选。
- 恐惧迅猛龙和杂交育种从牌库抽牌。Firestone 92663–92664、93258–93259 也会标记手中符合条件的随从。HearthMate 只在牌库标当前牌表的抽牌候选。前者筛 3 费及以下亡语随从，后者筛 1–4 费随从。泰瑟兰·血望者沿用已接的非起始牌实体与费用门槛。
- 余下九项中，残暴的魔蝠、灰贤鹦鹉、发明家砰砰、轮回转生、荆棘谷之心的规划和历史区域见下节。另四项是酒馆乱斗或地下城专用被动，按模式单列。范围规则未做炉石同屏验收。
- 定向场景验证速逝鱼人接受降为 3 费的 4 费鱼人、排除加为 4 费的 3 费鱼人，剃刀野猪对降到 3 费的手牌实体画实线，恐惧迅猛龙只选牌库亡语随从。Windows 调试版 04:18:38 构建成功，新窗口已启动并响应设置操作。关闭旧进程前临时切换了关窗行为，启动后恢复关窗入托盘。

### 复活牌的墓地候选和规划描边

- Firestone 547297–547301、547388–547398、547552–547559、547595–547599 从该方阵亡实体中取卡。四张分别筛至少 5 费的其他亡语随从、至少 5 费机械、1–3 费随从和至少 5 费野兽。480328–480390 对普通卡用牌面，星舰、奇利亚斯和拼装使用各自的组合资料。547316–547325 的灰贤鹦鹉同样用这份牌面解析取最后一张至少 6 费的已打出法术。HearthMate 保留成功施放历史，反制牌继续排除。普通牌的规则没有改为用最后看到的手牌费用套历史。
- 接入五张的手牌和牌库规划虚线。当前手牌按已观察费用和位置核对，牌库按牌面。残暴的魔蝠排除同名自身。来自阵亡历史的已解析卡图候选会实线标记本方或对方对应的阵亡行。被弃、被磨和其他区域不随同名标亮。卡库可借复刻牌的元数据，墓地候选保留日志中的原卡号，以便准确命中墓地行。
- 11 月 1 日标准日志 `Hearthstone_2026_11_01_15_36_15/Power.log` 第 589773 行是对手的轮回转生实体 339 结算前。用实际死亡事件执行 Firestone `entityPool` 和 `Ressucitate.getRelatedCards`，得到 12 个阵亡实体、10 个不同卡号。HearthMate 当前卡图按卡号显示 10 张，同名的月翼信使和心灵扫荡者在 Firestone 各显示两个实体。双方 10 个卡号一致。第 589803、589865、589924 行实际召唤奥拉基尔的士兵、月翼信使、癫狂元素，均由实体 339 产生。新版对手已使用行的详情数据单列这三张。
- 同名阵亡实体在候选卡图中的数量、星舰/奇利亚斯/拼装的组合费用与机制、其余四张的直接实盘、炉石同屏仍待验收。现有样本比较使用的是 256589 卡库与历史标准日志，没有在当前版本重新打出该卡。
- 对 91719–95444 的整段协同选择器核出 74 个引用墓地区的来源卡号，其中 51 个在 HearthMate 生成规则表中明确引用己方或对方死亡记录。其余 23 个需要核对专用路径、卡面和模式，包含群体复活 `DAL_724`、恩佐斯 `OG_133` 以及地下城专用牌。
- 只运行了墓地目标侧与区域的定向用例，通过。04:28:38 的 Windows 版含本次主窗和悬浮层 WASM，已启动并恢复关窗入托盘设置。

#### 同名阵亡副本与旧墓地池

- 墓地账保留每次观察到的实体、死亡回合和顺序。回溯撤销具体死亡记录，同名后来死亡的实体不受影响。逐实体候选先用该牌的资格条件筛选，再合并同一实体的重复引用。对照 23686–23713、483540–483570，按不同卡号计数的规则仍使用原有过滤。轮回转生回放中，结算前与对手已使用行均列 12 张候选。月翼信使和心灵扫荡者各两张，另八种各一张。与 Firestone 的 12 个实体逐卡号对账一致，三张实际召唤的归属保持正确。
- 对上述 23 项逐张核对。10 个卡号已有旧墓地机制池，包括群体复活、哈多诺克及复刻、钻石法术石各级及复刻、恩佐斯、亡者复生和坎格尔的无尽大军。改接明确的墓地区域，部分经原函数确认的池可显示同名独立副本。卡扎库斯三种亡灵灵液 `CFM_621t37–39` 新接友方死亡随从候选，瑞文戴尔 `NX2_034` 新接四骑士死亡明细。阿克蒙德只规划已证实未从初始套牌开始的恶魔，退货政策继续用打出历史判断实际候选。十一条手牌与牌库规划规则用虚线，复刻版沿用同根规则。轮回转生的同一回放帧查得亡灵灵液与复刻钻石法术石各 19 个阵亡候选，四骑士为零。这些是同一墓地的规则查询，样本里实际打出的牌是轮回转生。
- 其余专项。团本首领奥妮克希亚的 `WHELP` 与场上免疫见下节。`REV_789` 卡文是占位符，真实可用的 `REV_835` 和灌注后 `REV_835t` 已有死亡规则，需核实占位实体是否出现。五项为乱斗或地下城专用。坎格尔的磁力组件与其他复活牌的拼装、星舰、奇利亚斯特例仍待核，亡者复生对手入手时的候选归属需另取直接样本。炉石同屏未验收。

#### 37.2 碧蓝传说组的奥术联动与复活

- 12 月 2 日按 `37.2.0.258741` 双语卡库核对碧蓝女王辛达苟萨 `TIME_852`、碧蓝之王玛里苟斯 `TIME_852t1` 和碧蓝誓言石 `TIME_852t3`。前两者都是 5 费 2/8 龙。辛达苟萨在控制另一条龙时使奥术法术少 2 费，玛里苟斯在同一条件下使其施放两次。誓言石是 8 费且没有法术派系，召唤己方本局阵亡的龙。 [现版中文卡库](https://api.hearthstonejson.com/v1/258741/zhCN/cards.json) · [现版英文卡库](https://api.hearthstonejson.com/v1/258741/enUS/cards.json)
- Firestone 19.5.8 第 257110–257115 行按同方区域匹配辛达苟萨的龙，以及两条龙的奥术法术和奥术生成牌。HearthMate 增加双方当前区域的协同描边。另一条友方龙在场且未濒死、未休眠时，场上未沉默的来源向手中奥术法术显示实线，反向悬停也指回该来源。牌库和生成牌继续显示规划虚线。另一条同名实体可以满足条件，被沉默的另一条龙仍有种族。实付费用和重复施法继续取日志。 [协同回放](../crates/hm-core/tests/d63_highlights.rs)
- Firestone 第 141459–141465 行从施法方的阵亡记录逐实体筛龙。誓言石保留各个同名阵亡副本。对手已使用行按实体与本次打出序号保存其首个直接结算块开始时的候选，并单列日志明确归属的召唤。反制后缺少结算块、或墓地记录有缺口时不补猜历史池。回手、弃牌、敌方阵亡和施法后阵亡各有独立检查。 [墓地与历史回放](../crates/hm-core/tests/dynamic_related.rs)
- 标准、狂野、普通竞技场和地下竞技场均用 `258741` 中英文生产卡库通过定向回放。八组结果各含奥术弹幕当前费用、双向描边、两条同名阵亡候选和一条归属到本次的实际召唤事件。当前原始日志与公开录像仍缺这组三张牌的直接结算样本。 [四模式双语回放结果](../target/coordination/overlay-removal/258741/azure-production.json)

#### 团本首领奥妮克希亚的雏龙联动

- Firestone 94105–94106 以 440858 的 `WHELP` 谓词匹配同方手牌、牌库、场上和墓地。Firestone 卡库 45 个带标签的卡号中，14 个是战棋实体，其余 31 个与归档 CardDefs 标签 2355 逐卡一致。HearthMate 使用这 31 个卡号，并按双方各自已知区域查询。手牌、牌库和墓地使用虚线。当前场上实线同时要求源实体已公开观测到免疫、未被沉默或休眠，目标是该方场上仍活跃的雏龙。场上目标带实体号，悬停只应用这些有侧和区域依据的目标，固定衍生牌的卡号联动不参与涂色。无可信悬停实体时也保留这一约束。
- 标准日志 `Hearthstone_2026_11_02_20_53_00/Power.log` 中，对手奥妮克希亚实体 585 召唤雏龙 642–647，699911 行记录免疫。第 700060 行的生产详情返回六条对手场上实线。最后三只在 702831、702843、702856 行阵亡，702862 行清除免疫。第 702866 行详情已无场上目标，只剩该方墓地虚线。实战回放覆盖对手这一次结算，当前客户端的鼠标悬停、换控和沉默仍待同屏验收。
- 前端定向用例验证，对手实体 642 可亮，我方同号行和对手同卡号的 643 均不被带亮。主窗与悬浮层 WASM 已随 04:58:50 Windows 调试版装配，程序启动后恢复关窗入托盘。

### 先处理的过滤差异

- 机械种族的四项自动告警为 `YOG_410`、`TTN_716`、`GVG_117` 和 `TSC_645`。Firestone 用 `Race.MECH`，HearthstoneJSON 用 `MECHANICAL`，例如 `TSC_645` 的两种表示见 Firestone 524327–524340 与同版卡库条目。逐卡还需核对职业、磁力和费用，名称对齐只关掉字符串差异。
- Firestone 共用 `filterCards` 在 2463 行按根卡号去掉来源本体。`ICC_027`、`OG_090`、`TRL_317` 和 `RLK_590` 已在 HearthMate 的生成规则中排除本体，当前四种模式的候选对照均无差集。直接召唤和变形的六个剩余来源见下文的来源卡排除记录。

- `CFM_781` / `CORE_CFM_781` 收集者沙库尔，Firestone 527688–527704 用对手职业，当前 256589 卡文是「另一个职业」，两者在双方同职业时尤其不同。保留 HearthMate 的现版卡文范围。
- 同版原始结算确认两种职业组合。11 月 1 日 11:38 归档为狂野盗贼内战，第 525611–525637 行的沙库尔实体 101 生成德鲁伊随从 `DMF_733`，产物实体 126。11 月 1 日 15:36 归档为标准法师对萨满，第 195586–195593 行的法师沙库尔实体 359 生成暗牌 381，第 196502 行揭示为恶魔猎手随从 `CORE_WC_701`，第 196546 行进入打出记录。HearthMate 的同局候选分别有 3,905 与 888 张，两张实际产物均命中，第二张离手后仍在沙库尔的触发结果中。按对局双方当时职业执行 Firestone 原 `dynamicPool` 与 `guessInfo`，各自返回 472 与 84 个卡号，两处实际产物在两个入口都缺席。两条已单列进逐卡矩阵的实战差异列，沿用已有直接样本计数。竞技场与同屏待核。
- `END_036` 米罗克，Firestone 524148–524162 显式去掉中立回溯卡。11 月 19 日已修正 HearthMate 的战吼职业筛选。[具体卡名和复核结果](#米罗克的战吼和时间机器的亡语)
- `RLK_025` 冰霜打击，Firestone 520547–520551 同时排除 Core 和教学版。HearthMate 按来源 ID 排除，两个 ID 不归到同一个根。256589 收藏快照只找到 Core 版，仍需确认教学版在哪些模式实际可进入生成池。

- 以 256589 原卡库逐项核验了苦工 `BAR_022`、龙眠净化者 `DRG_062`、新月仪式 `EDR_461` 与一点那个 `JAIL_201b` 的候选差集。扣除已单列的通用禁配和巨型限制，按标准、狂野、普通竞技场基线、地下竞技场基线计，苦工的 5/7/2/2 张全为中立法术，净化者的 281/1705/270/270 张全为中立牌。两张卡的现版文字均限定己方职业。新月仪式本体多出的 65/335/58/58 张全部是 6 费随从，HearthMate 用 `EDR_461t` 的独立规则查询升级候选。抉择衍生选项只多出构筑中的来源本体 `JAIL_201`。11 月 5 日日志 475271–475547、585572 只公开未升级的新月仪式。另有 223542 乱斗原局保留满月仪式的两次实际召唤。 [满月仪式原局](#新月仪式的升级与两次召唤)
- 11 月 1 日 15:36 的标准对局，秘制配料实体 257 和 30 分别在 689496、692922 行打出，均为 `SubOption=1`。第 689532、692960 行公开对应分支一点那个实体 259、32，其 `CREATOR` 和 `PARENT_CARD` 均指回各自本体。第 689556、692984 行的暗牌实体 274、297 同样公开本体为来源，后在 692537、693104 行揭示为致命配方 `JAIL_866` 和班纳布斯的故事 `TLC_231`。HearthMate 的两个暗牌详情均有 93 张候选，分别打出后归入当次和较早结算。256589 的 Firestone 本体池同为 93 张，分支单独查为 94 张，多出秘制配料本体。两张实际产物均命中两端池。现有样本未观察到生成本体，保留来源排除。两条结算在逐卡表本体和分支各自的行均可追溯。

## 精度优先的实现口径

- 能从日志核对的候选按来源卡、结算批次、目标实体、控制方和对局版本区分。洞见之子按本次结算更新所选手牌，两次使用同一个随从也分开记。
- 当前区域、来源和费用各自取证。海关执法者、恶兆邪火和泰瑟兰·血望者使用实体出生账。泰瑟兰只有读到当前费用且大于 1 时才亮。
- 同名实例互不继承来源。同一已知牌库列表有原始与生成两份同名牌时，卡图可以显示合格副本，牌库聚合行暂不描边。对手未公开的卡、套牌原型推测和无法确证的来源不计入。
- Firestone 与现版卡文冲突时核对版本和实战。例如收集者沙库尔仍按现版的「另一职业」实现。可以据此扩展 Firestone 没登记的卡，或减少上游因同名实体而误报的候选。

## 本轮构建

隔离工作树的主窗及悬浮层 WASM 已构建，Tauri 前端已装配。11 月 13 日 04:58:50 完成 Windows 调试构建，新版已启动。此前 03:48:01 版有狂野练习局实机截图。其余同屏及实战验收按各项记录。

11 月 13 日 05:22:07 的调试版已装配到同一路径，SHA-256 为 `20B17A3974865C09453943874095BA93A71A4B44D0AD438AB0AD9F9328A764C7`。主窗已启动，并恢复原有的关窗入托盘设置。含本方提交后收起留牌建议、构筑记牌器赛制与先后手同组显示。

11 月 13 日 07:23:48 的 Windows 调试版已在同一路径构建并启动，SHA-256 为 `BCAC663089B3049A0C01BD17D318DD3137B5AD7D9FDD2A6C9EDC89C641B45774`。该版包含对手出牌实际装备的卡图和客户端提交换牌时收起提示。悬浮层启用、鼠标穿透锁定和关窗入托盘均已恢复原值。

11 月 13 日 07:37:04 的 Windows 调试版已在同一路径构建并启动，SHA-256 为 `04D89D3749504332A587B7F51D8580C49875488AA7DC429B882D4D5A5386809E`。包含纳迦小学生的公开法术详情与固定衍生身份，主窗和悬浮层资源已重新装配，关窗入托盘已恢复。

11 月 13 日 08:03:13 的 Windows 调试版已构建并启动，SHA-256 为 `68D170846C8AAE13A339ADD7CDB6D6023D515DD37EAA4793213544BB494873F6`。包含临时牌角标、任务和裂隙的实体协同以及五条衍生卡号的参考标签。关窗入托盘、悬浮层启用及鼠标穿透锁定已恢复原值。

11 月 13 日 08:29:40 的 Windows 调试版已装配并启动，SHA-256 为 `84BEC516B49793A4A04513F7E6436ACE20F28AABBC7738DBC76FBD5FC618104D`。包含对手生成暗牌当前费用的显示修正。悬浮层开关、锁定和关窗入托盘均已恢复原值。

11 月 13 日 08:43:16 的 Windows 调试版已构建并启动，SHA-256 为 `CCA111367D8ABFC261C4606ED6B470A839A07DC6DB7C62C32F683737E9CBF2DC`。包含符文装饰的洗入副本归属。悬浮层开关、锁定和关窗入托盘均已恢复原值。

11 月 13 日 08:55:06 的 Windows 调试版已构建并启动，SHA-256 为 `CFB46B84705D33E35CD7D4318F1BFCD4A62A923BD4F87E1BF32A6C52384DAA07`。符文装饰已使用行可记录已确认的抽到时施放副本。替换前正常退出旧实例，启动后恢复关窗入托盘。

11 月 13 日 09:05:34 的 Windows 调试版已构建并启动，SHA-256 为 `65486444A2C7370EF7297A043AEC60BC3C3BB34ED1B9C4613D770856C0495F7B`。包含压感陷阱的封口判定修正。启动后恢复关窗入托盘。

11 月 13 日 09:14:33 的 Windows 调试版已构建并启动，SHA-256 为 `2B827BB10E54DBF8907BA7DEFFDE6BB71F7ABD3815A971A930414964A4F31150`。包含偷梁换柱的第二张抽牌判定。启动后恢复关窗入托盘。

11 月 13 日 09:22:13 的 Windows 调试版已构建并启动，SHA-256 为 `F949DD7C9CE95B51DF4D17950DB28DF8D1E3D0CB0026900868E20DBEBD044616`。包含毒镖陷阱的英雄技能结算判定。启动后恢复关窗入托盘。

11 月 13 日 09:28:42 的 Windows 调试版已构建并启动，SHA-256 为 `0B733BF53F8A50D8236C0AEDDB81DBA0FD92D6803F44598CBBBE0985345F3F54`。包含误导的改向目标判定。启动后恢复关窗入托盘。

11 月 13 日 09:35:13 的 Windows 调试版已构建并启动，SHA-256 为 `8467E341B9B6F3741BF1DFA7411724C8BEDD93AE710049BB676D2857E6FCCB37`。包含攻击改向后的奥秘候选和伤害归属修正。

11 月 13 日 09:41:24 的 Windows 调试版已构建并启动，SHA-256 为 `4AAEDCDF7B0B87FC3DC43D5EF536E6ACD657057CFE53A12582D073894EBAF113`。包含野兽绊索和奥术绊索的洗入、抽到时施放归属。启动后恢复关窗入托盘。

## 11 月 11 日的逐卡源码与战棋模块证据

- 345 张都定位到了两个筛选调用，逐卡行为验收仍待完成。
- `TIME_613` 的生成减费为 1。`JAIL_875` 按生成时公开的英雄攻击力减费。晚到的创建者必须匹配入手时记录的结算实体。诡计法杖样本见 `Hearthstone_2026_11_01_15_36_15/Power.log` 147366、147532、147541。青玉守卫 `JAIL_474` 已接入每张随从的生成减费，同一次结算中支付两费的顺序已用桌面宿主核对。[标准原局的两张生成牌及实际费用](#对手生成的手牌在什么时候显示费用和牌名)
- 已确认来源及结算的暗牌，若共用生成规则明确只出随从或只出法术，手牌行和牌背现在直接显示对应类型。固定牌号、多类型及分支池暂不从规则推导这项提示。11 月 5 日标准日志第 332608–332613 行，时空冰封勇士 `TIME_613` 的实体 109 生成暗牌 113。第 356859–356864 行揭示 10 费欧洛尼乌斯 `EDR_489` 的最后在手费用为 9，第 356902–356910 行公开 `GBL_003e` 挂在 113，创建者为 109。生产回放在揭示前显示「未知随从」、减 1 费，两端的 178 张候选按卡名一致。两次呓语魔橱分别生成 `DINO_414`、`TIME_859`，各显示「未知法术」，两端候选各 51 张。匿凶蛋糕的 42 张武器候选作为对照。四条证据已关联到逐卡表原有结算，未重复计入直接覆盖。12:32 Windows 调试版已链接，游戏内显示待复验。
- 同轮查了半稳定的传送门 `TIME_000`。11 月 1 日第 618852 行的实体 162 是癫狂元素的选项，第 618893–618894 行实际入手的是同组选项中的实体 164。第 623102 行只重放了处于墓地的 162。Firestone 527475–527485 的两处候选函数均只限随从，卡文注明减 3 费。当时核对的日志没有传送门自身结算。11 月 18 日在压缩回放 `ac93503e` 中找到入手产物与实际减费，见本页「半稳定的传送门与机械侏儒向导」。
- 12:38 继续核对固定类型。345 个来源中有 8 个固定武器池和 1 个固定地标池。布林顿3000型 `GVG_119` 与现场播报员 `TIME_034` 直接装备，手牌提示仍要求实际入手和确认的来源结算。`type` 与只含一个类型的 `types` 都可提供类型提示。匿凶蛋糕 `JAIL_460` 在 11 月 5 日第 229699–229707 行生成暗牌 186，第 240391 行揭示为 `CORE_LOOT_044`。生产回放输出「未知武器」，HearthMate 与 Firestone 各 42 张，逐名一致。旅行社职员 `VAC_438` 的 530921–530930 行明确筛地标，归档第 137136 行只有被展示为其他卡的发现选项，仍缺它实际生成地标的日志。当前共用规则没有只出英雄牌的实战样本。
- 同版悬浮层用上述真实回放帧验证，侧栏和牌背同时显示「未知武器」。牌背悬停发出 `JAIL_460` 与实体 186 的查询，预览九张，模拟按住候选快捷键后展开 42 张。修正了上轮新增类型提示后牌背撤掉候选入口的问题。实际炉石窗口同屏待验收。
- 已列 16 个模块的对应入口或具体功能缺口，逐模块实战验收仍待完成。横跨构筑和战棋的解析与统计模块还需补到关联条目。

## 候选集合逐卡对照

用同一份 Firestone 19.3.2 归档中的 8,328 张可收藏牌，对 345 个候选规则各取 11 种职业。Firestone 的分支从解包里的 `guessInfo` 筛选表达式提取，HearthMate 跑原生 `card_matches_gen_pool`。Firestone 把单职业也写在 `classes`，HearthMate 的数据源把单职业写在 `cardClass`。按各自实际格式重算并补齐列王遗宝，初次的 161 条差异修正为 37 条。再修正冰霜打击和四张抉择生成牌后，差异为 33 条。下方记录后续纳入磁力标签与外层巨型规则后的统计。

- 同名 JSON 保留各职业的全部差集。
- 蔽影密探 `CATA_614` 按公开源实体的职业标签展开。我方悬停取当前标签，对手已生成的牌在创建者关联时记录标签，后续换职业不会改旧牌的候选。标签缺失时，可由同一个源实体当前公开的至少两张发现法术确认唯一职业。实盘日志 `Hearthstone_2026_11_01_15_36_15/Power.log` 460133、461915、463352 记录实体 55 的职业由 1 变为 7 后打出，发现候选是潜行者法术。同文件 338062–338065 记录一次候选入手后才到达的创建者事件。
- 列王遗宝 `TLC_334` 的 8 费及以上法术池排除了中立的太阳之井和莎拉达希尔。冰霜打击 `RLK_025` 显式排除自身的常规和教学版。共生术、团队协调员、不虚此行和腐毒贿赂排除了卡文明示的四张抉择两次或三次牌。
- Firestone 外层 `filterCards`（2432–2469）根据注册对象的 `summonInPlay` 排除巨型。加入该层后，支配仪式、亚煞极的子嗣、英雄欢迎仪式、擎天雷龙、预言师和生命绽放的差集归零。这 6 张的 HearthMate 规则已经有相同排除。其他召唤条目仍有差集，包括创世之力、玛鲁特·缚石、世界之柱碎片、安布拉的故事、末日灾祸、产品延期、龙火护符、玛润、工匠光环和扎罗格的王冠。两端的普通生成禁配及实际召唤行为仍需核对。
- `BAR_022`、`DRG_062` 的牌面限定本职业，Firestone 的筛选还接受中立。虚灵巫师的两个版本与魔术戏法则反过来，Firestone 的筛选式未限职业。黑暗曙光、永时坚垒、地窟地图和寻物解谜的后续证据见下方逐卡核对。
- 新月仪式 `EDR_461` 已有独立的 3 费本体与 6 费升级卡 `EDR_461t`，Firestone 的同一筛选合并了两个费用。需要用已升级时的实际实体确认两种情况。烈焰猛兽 `TTN_716` 的差异来自磁力字段，按两端卡库实际使用的 `MAGNETIC` 和 `MODULAR` 统一语义后归零。米罗克和收集者沙库尔的已知语义差异见上文。
- 最新逐卡表共有 **313 条筛选式候选集合一致**。再计入已经核实的外层巨型排除，**319 条一致，26 条仍有差集**。逐卡表的 `equalAfterSummonRestriction` 列可复查。这个统计沿用同一可收藏卡库，仍待加入两端实际标准、狂野、竞技场、历史系列、公开事件和回退条件。

## 战棋酒馆等级

对照 Firestone `tiers-to-include.ts` 49958–49980 和卡面。HearthMate 随从池会去掉本局异常禁止的等级，并在诺甘农的奥秘、我方挑选勇士、帕格的鱼竿或诺甘农的奖赏允许时显示七本。过滤使用本局的异常、英雄技能、饰品和任务奖励，池缓存跟随可用等级更新。尚需真机核对异常揭示时机和实际显示。

## 战棋随从池机制和搜索

- Firestone `mechanics-tiers-builder.ts`（49767–49957）按自身机制、卡文引用词条和少数专用标注组织卡牌。HearthMate 已接战吼、亡语、回合结束、集结、抉择、发现、发动、圣盾、弃牌、嘲讽、复生、磁力和强化酒馆法术，并增加复仇、战斗开始、塑造法术、风怒和剧毒。覆盖范围是本局随从池，伙伴、饰品和时空扭曲卡仍需单独接入。
- 筛选与种族取交集，按酒馆等级显示匹配结果。独立战棋面板还支持随从名称和卡牌编号搜索。全屏悬浮层使用鼠标选择机制，沿用不抢占炉石键盘焦点的窗口行为。
- `crates/hm-data/data/bg-mechanics-256589.json` 为卡库 256589 补齐 88 张随从的缺失机制标签。数据来自该版 HearthstoneJSON 的引用词条和同卡号、同 DBF ID 的 Firestone 标签，后续卡库直接读取 HearthstoneJSON 的新引用词条。Firestone 独有的协同标签仍需要随卡库版本重新核对。主窗、悬浮层和 Windows 程序已重新构建。
- 后续模块对照确认时空扭曲用公开商店卡和局内回合做选择推荐（141797）。任务选择以任务、奖励、英雄、难度为输入（142911），HearthMate 当前已跟踪选定任务奖励，候选展示和统计仍缺。饰品候选已有本机及云数据入口，仍需对照 Firestone 的饰品策略提示和实时换选行为（142108、181560）。

## 大候选池和赛制对照

- 构筑悬停网格已取消超过 50 张只显示张数的分支。卡图按每页最多 9 张呈现，牌背占用同样的分页位置。Alt 键态在可见悬浮层独立于光标命中上报，网格按住 Alt 保持，切页后回到顶部，松开后恢复随悬停更新。
- 实际卡库对照使用随包 256589 快照和 HearthMate 原生收藏池，Firestone 使用 19.3.2 的标准、狂野、竞技场内置系列表和外层静态禁配。对照按卡名折叠同名版本，逐职业保留差集原始卡号。竞技场使用归档内置列表，未注入当前会话的服务器配置。两端都未注入起始牌库与对局事件。Firestone 的空池回退和 HearthMate 的专用事件入口还需分别核对。
- 原生卡库缺的牌面关键词共补 8 个卡牌身份。被俘的纳斯雷兹姆、迁徙的雷象、威能恐魔补嘲讽，法夜朝臣瑟赛莉两个版本补亡语，烈焰震击、图腾巨怪和运河慢步者补过载。用同版卡文、CardDefs 引用和 Firestone 机制字段三方确认。卡库只对相同卡牌编号和 DBF ID 应用该事实，更新版需满足既有的未改动记录继承条件。
- 迅猛龙先锋旧核心版 `CORE_EDR_004` 和 2026 核心版 `CORE_EDR_004_2026` 的卡文、身材相同，ID 后缀不同。两个版本现在互相排除。暴雪 28.0 修复过发现同一张牌不同系列版本的问题；此规则用于发现，其他随机生成的自我候选按实际触发核对。[暴雪 28.0 补丁说明](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes)
- 补齐牌面关键词后，345 个规则中，标准候选同名集合一致 286 条，狂野 237 条，竞技场内置列表 304 条。再纳入下文三张跨职业规则，分别为 **286、236、305**。同名 JSON 保存完整差集，`-before-printed-keywords.tsv` 保存修正前摘要。这项统计衡量两端静态集合的差异，已经确认的游戏行为也可能与 Firestone 不同。
- 竞技场按 37.0 的七系列核对。37.0.2 公告的 Kith'ix 移除和出率改动属于选秀池；发现池另取服务器提供的有效名单，仍需核对当局数据。[暴雪 37.0 赛季公告](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes) [暴雪 37.0.2 选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311)
- 战棋商店高亮仍有覆盖差异。Firestone `bgs-board-highlighter.service.ts`（140963）可按随从、种族、等级、机制和阵容标记商店。HearthMate 已有随从、种族置顶及三连提醒，机制目前用于浏览池，尚未接入商店标记。任务选择需要读公开的 `QUEST_REWARD_DATABASE_ID` 和候选难度，再按同次选择关联。现有日志里未找到该任务选择来源 `BG24_QuestsPlayerEnch_t` 的样本。

## 对战日志与竞技场离线候选

- 六份 255790 对局日志中的逐步发现事件合并为 96 批，涉及 345 条共用规则中的 14 条。95 批来自标准，1 批来自狂野。修正前 83 批的公开选项均包含在预测候选里，9 批蔽影密探没有展开，剩下 4 批是回溯、选择弹药或克苏恩能力的后续选项。
- 蔽影密探的 9 批缺标签样本均能从公开选项唯一确认萨满职业。用当前 256589 卡库重新回放了其中 8 批，每批展开 36 张候选并包含全部实际选项。还有一批同类样本待复核。未公开对手的选项时，候选仍依赖生成时的职业标签。
- 关闭云统计时，普通和地下竞技场的收藏牌生成改用与卡库相符的 37.0 赛季系列。用 256589 卡库和两种竞技场模式的离线会话核对 `BE_220` 熵能裂隙，均得到 65 张暗影法术，全部属于公告中的七个系列。六份日志里没有该赛季竞技场对局，服务器配置变化与现场显示仍待验收。
- Firestone `secret-config.service.ts` 72601–72787 对普通生成用 `arena`，对选秀带入用 `arena-deckbuilding`。旧的 `cdn/secrets_config.json` 归档中，后者比前者多秘法误导 `JAIL_315`（折叠同名版本并排除强化奥秘后）。HearthMate 的原始牌库和已归类普通生成均按竞技场赛季系列筛选，缺少赛季配置时保持未知。暗夜要塞 `WON_053t4` 按牌面施放三个随机圣骑士奥秘，并沿用 Firestone 530165–530196 的全量狂野范围。
- 256589 卡库按 37.0 七系列筛出的 13 张可收藏奥秘，与归档 Firestone 普通生成配置逐名相同。选秀配置列出的其他 13 张奥秘，在 11 月 12 日普通和地下竞技场的末补丁选牌聚合中都有实际出现记录。唯一额外的秘法误导属于越狱牌集，两个聚合均无该卡或同名版本。官方公告未公布传奇礼包的逐卡清单，暂缺能确认该牌进入 37.0.2 初始牌库的选牌或对局日志。[暴雪 37.0 竞技场公告](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes) [37.0.2 选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311)
- 12 月 2 日读取的 Firestone CDN 配置在北京时间 12 月 1 日 19:42 更新。与旧归档相比，`arena-deckbuilding` 只删除了秘法误导，`arena` 的奥秘记录未变。折叠重印编号并去掉 `isTavish` 标记的两张强化衍生奥秘后，两份均为法师 7 张、猎人 6 张。HearthMate 用 258741 卡库，经候选入口及日志到奥秘悬浮数据的生产链路复跑。两种语言、两种竞技场和两种入场来源共 16 组，全部与对应名单一致。标准和狂野仍列秘法误导。当前证据覆盖奥秘名单，竞技场完整选秀和当局选项仍看实际轮次。 [Firestone 奥秘配置](https://static.zerotoheroes.com/hearthstone/data/secrets_config.json) · [配置差集](../target/coordination/overlay-removal/258741/arena-current/dec2-secret-config-source.json) · [生产回放](../target/coordination/overlay-removal/258741/arena-current/dec2-secret-config-replay.log)
- 同批日志扫描 `CREATOR`、`DISPLAYED_CREATOR` 和结算源实体，未找到明确生成另一张同名牌的样本。缺样本的随机生成牌继续保留现有范围，逐张通过游戏规则或事件取证。

## 竞技场选秀牌表与协同

### 地下竞技场待战与查看套牌

- 炉石 `37.0.2.256589` 在地下牧师待战和查看套牌时处于 `DRAFT` / `ACTIVE_DRAFT_DECK`。Firestone 两页均显示牌表。HearthMate 旧版的窗口和面板都只在选秀状态开放。现在待战时显示套牌，三选一贴牌评分仍由选秀状态触发。套牌局外面板使用自己的拖动位置，默认靠左，避免继承居中或靠右的选秀舞台坐标。
- 真实 `Arena.log` 的 `Draft deck contains card` 对每个牌号只记一条。`DraftManager` 在此客户端没有旧读取预期的静态单例，实际对象由 `DraftDisplay.m_draftManager` 持有。`CollectionDeckSlot.m_count` 是各版本数量的整数列表。对照 Firestone `UnitySpy.HearthstoneLib.dll` 中 `ReadArenaDeck` 和 `AddCardsFromSlots` 的字段及当前客户端元数据，读取该列表并合计。熵能裂隙、和善的银行职员各两张，纠缠宿命、古言术：现各三张，24 种合计 30 张。新版在两页均显示完整牌表。
- 切到普通大厅只输出 `NO_ACTIVE_DRAFT`。旧版把当前地下轮次标成结束。`IN_REWARDS` 保留结束语义。切回时按炉石紧随完整牌表给出的 `ACTIVE_DRAFT_DECK` 绑定同一个稳定编号，也能修复先前误标。本机再次从地下切到普通，截图 `live-arena-normal-hidden-after.jpg`，地下轮次仍为未结束、30 张。切回后再次收到相同轮次的 `ACTIVE_DRAFT_DECK`。本机普通竞技场没有活动轮次。
- Firestone 320340–320354 优先取高胜选取率，缺失时取总体选取率。影响取含该牌套牌胜率与职业基准的差。HearthMate 分普通与地下、按同职业匹配统计。熵能裂隙为 1,679 / 1,820 选取，34,916 / 63,415 含牌胜场，两端均为 92.3% 和约 +0.50 个百分点。Firestone 能取更细的英雄技能基准，HearthMate 此面板目前使用职业聚合。该牧师轮次两者基准接近，其他技能仍待核对。
- 23:17 启动最终 Windows 构建，默认牌表移到左侧，待战页的「开始」「切换模式」和「查看套牌」可见。已实机点击选取率和胜率差列，两列降序首行分别为古言术：现（95.6%）与滑行者巨怪（+2.16 个百分点）。两套悬浮层默认都靠左，Firestone 开启时会部分重叠，待战牌表底缘在此次分辨率下会碰到游戏返回按钮的左缘。只使用现成轮次，未开启竞技对局或消耗通票。
- 23:28 构建在同一地下轮次读到牌组号 9536685330 和皮肤技能 `HERO_09dbp`。Firestone 69793、100051、100243–100248、380992–381025 先按技能所属职业归并皮肤，再用技能所在统计行作为基准。在当前单职业版本，其含牌胜率仍取职业表。HearthMate 按同一轮次编号绑定实际技能，将该技能归到 `HERO_09bp`，基准为 46,276 / 84,817。普通与地下继续各用自己的统计表。技能基准缺数据时，提示明确标出职业基准。每张牌的提示含该牌和基准的胜率与样本数。
- 从原始缓存逐行重算并与实际悬浮层读数核对，24 行的选取率、胜率差和张数全匹配，9 行因采用技能基准变化 0.01 个百分点。古言术：现为 95.6%、+1.44。默认顶边上移后保留 24 行，炉石返回、开始、切换模式和查看套牌按钮都可见。实机把面板移到 Firestone 右侧拍摄后拖回原坐标。
- 11 月 13 日再次用 13:04 Windows 调试版在炉石 `37.0.2.256589.255790` 第 10 赛季核对同一轮次。正常桌面进程确认附着炉石、收到 `scene10` 非空套牌。新 `Arena.log` 的 24 个不同卡号和持久化轮次逐个一致，屏幕上的 24 行与原生查看套牌均合计 30 张。第 26、27、53 行先后写出地下活动套牌、普通无活动轮次、地下活动套牌。普通大厅稳定后旧牌表消失，切回后恢复。仍有 14 张通票，地下轮次保留 0 胜 0 负，关窗入托盘和悬浮层锁定已恢复。
- 两套面板在这台机器都靠左，默认位置仍重叠。此轮用桌面工具拖动时，系统命中报告为炉石窗口，未取得分开放置的同屏图，不能凭该结果判定鼠标手动拖动失效。缩短待战套牌标题区，释放原先留给空副标题的高度，保留选秀与重抽阶段的副标题。当前赛季完整选秀和实战仍待核验。

- Firestone `arena-decktracker-ooc` 在 320276 从当前轮的 `DeckList` 取已选牌，320375 将礼包子卡加入候选，91680 合并选秀专用和反向规则。HearthMate 独立竞技场面板已显示已选牌、费用和份数。卡表优先读取当前轮的权威主牌区和并入主牌区的备牌；缺牌集时用选牌流水。已选牌表无需云统计，选项暂空时也可查看。重抽中在原重抽表显示联动，避免重复两份牌表。
- 悬停或键盘聚焦候选（含礼包子卡），点亮已选区匹配行；从已选区也能反向点亮候选。依据现有高亮表的确定性牌库规则，剔除需要实战状态的规则。红牌 `TOY_644` 的休眠使累世巨蛇 `TIME_022` 减费，已接入专用匹配。时空封冻者 `TIME_617` 跳过回合开始抽牌，已关联明确登记的抽牌效果。Firestone 90635 调用的 `drawCard` 在该解包版本 440958 固定返回 `false`。未登记的抽牌牌面、跨多张牌的条件以及完整反向规则仍需取证。
- 用真实 `Arena.log` 夹具回放当前轮，再注入选项核对数据投影。共恢复 25 个牌号、26 张牌，其中 `EDR_459` 有 2 张。抽牌效果 `TIME_750` 关联到注入候选 `TIME_617`。撤掉候选后仍有 25 行，旧关联全部清除。主窗、悬浮层和 Windows 程序均已构建。该回放覆盖数据，悬停描边与实际游戏窗口仍待现场验收。
- Firestone 99943 的 `stats/draft` 记录观察到的选秀。缺席的牌仍要按当季名单或实战选项判断。12 月 2 日读取的 `secrets_config` 中，`arena-deckbuilding` 与 `arena` 对应的 13 张普通奥秘一致。传奇礼包、扩展卡池等其余选秀资格分别按当季资料核对。 [37.2 奥秘配置](#对战日志与竞技场离线候选)

### 37.0.2 的选秀禁用与对局生成

- 37.0.2 公告明确从选秀池移除基希克斯 `BE_090`。11 月 12 日 21:25（北京时间）更新的 Firestone 本机聚合仍分别记录普通竞技场 199 次、地下竞技场 1,622 次出现。单条统计没有客户端版本或出现时间，这些计数不能推翻当季禁用。HearthMate 的选秀面板从日志和侧车接收游戏实际给出的选项，统计只给这些选项附加评分。[暴雪 37.0.2 选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311)
- 基希克斯属于黑暗帝国系列，Firestone 的竞技场普通生成禁配不含该卡。原 345 个来源的 256589 固定池对照中，HearthMate 在 33 个来源的 478 个竞技场组合可生成该卡，Firestone 为 34 个来源的 464 个组合，两端共有 438 个组合。余下差集来自两版收集者沙库尔的职业范围，以及 Firestone 把新月仪式的 3 费与 6 费合在本体候选中。另查 256589 的竞技场发现归档，13 个来源下共计 7,408 次出选、5,714 次实选计数，其中景区代泊下有 5,682 次出选、4,753 次实选。该数据支持保留场内生成资格。普通与地下的分别计数、该牌实际入手的实体和逐局补丁仍待原局。 [Firestone 竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)
- 旧版 Firestone 配置只在选秀奥秘中列出秘法误导 `JAIL_315`。256589 卡库显示该牌来自越狱系列，普通和地下竞技场的 345 条共用候选基线均未列出该牌。11 月 12 日的两份选秀聚合以及构建 `255130` 的 494 条发现聚合行均未观察到该牌。12 月 2 日读取的配置已从选秀奥秘中移除该卡，37.2 的双语生产回放复验了这一差异。 [版本与回放](#对战日志与竞技场离线候选)
- 12 月 2 日读回两种竞技场的 `last-patch` 选秀归档。迷醉召唤者 `BE_196` 在普通记录 6,745 次出选、2,258 次选入，在地下记录 91,431 次出选、27,590 次选入，与官方的选秀修复一致。秘法误导在两套选秀和 256589 发现归档均无记录。`BE_090` 在没有逐局日期或构建号的选秀归档中仍有计数，按官方补丁的选秀禁用处理。 [暴雪 37.0.2](https://hearthstone.blizzard.com/en-us/news/24307311)
- 首次复核发现归档时，在 9 张全局禁配和 14 张额外竞技场禁配中，只有围攻城门 `TLC_EVENT_400` 有记录，共 379,424 次出选和 23,915 次实选。赤红汲取、两栖药剂、潮汐之池的记录最多。随后核到死亡脚步和虚空经文的实际出选。 [Firestone 竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [实证与修正](#围攻城门的选秀与场内发现)
- 克苏恩的子嗣 `BE_014` 有 18,894 次出选和 12,290 次实选计数，主要来自牌库与手牌复制。阿曼苏尔项下另有 48 次出选，但该牌是稀有牌，与阿曼苏尔发现传说随从的牌面条件不符，需原局确认该记录对应哪个结算。景区代泊的 146 万次出选计数中没有 `BE_014`。拼接骑士 `BE_285` 的汇总可能混有改为三符文之前的选择，也包含从牌库取牌的来源。两张牌继续按现有普通生成限制处理。 [Firestone 竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [三符文改动](https://hearthstone.blizzard.com/en-us/news/24307311)

- 12 月 3 日逐组核对 DoseofCoffee 的 37.2 地下术士同一轮。20:35 的亚煞极活动及 20:50 的两票入口确认补丁和赛制，原片的数值构建号待证。25:50 的传说组及牌表从 4/30 到 29/30 的 26 组初选均可读，本轮这些选项未出现基希克斯。1:06:00 首败，1:06:32 显示 3 胜 1 负和三个败场格。首败后的五组三选一同样未见基希克斯。1:07:16 第四组是景区代泊 `VAC_432`、触须宠溺者 `YOG_517` 和迷时始祖幼龙 `TTN_715`。1:07:20 进入 35/30 的移除五张阶段，1:08:00 的新增牌表行确认实选触须宠溺者。 [传说初选](https://www.twitch.tv/videos/2947046154?t=25m50s) · [首败与三败场格](https://www.twitch.tv/videos/2947046154?t=1h6m32s) · [第四组补选](https://www.twitch.tv/videos/2947046154?t=1h7m16s) · [32 组牌名与原片帧号](../target/codex-firestone-continuation/actual-evidence/dec3-kithix-372-public/underground-warlock-observation.json)
- 对 474 份按文件指纹去重的原始输入核对精确卡号。六份命中记录逐局均属 255790 标准天梯，其中同一场可有原始 XML 和转换后的 Power.log。37.2 普通和地下的局内生成仍待带来源、选项或暴露实体的原局。258741 的两种竞技场参考榜定向回归通过，并保留已观测的选项和历史选中行。 [逐局元数据](../target/codex-firestone-continuation/actual-evidence/dec3-kithix-372-public/raw-card-match-modes.json) · [数据层定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-kithix-372-public/reference-test.log)

### 迷醉召唤者的场面候选与回合结束召唤

- `BE_196`（DBF `130092`）在 `258741` 中仍为牧师 4 费 0/3。英文 `255790` 和简中 `256589` 的费用、身材与对应语言的现版卡文一致。37.0.2 公告确认恢复该牌的竞技场选秀。Firestone 19.5.8 在对应模块中登记卡号，当前候选依据卡文和公开场面计算。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/130092-befuddled-summoner/) · [选秀修复公告](https://hearthstone.blizzard.com/en-gb/news/24307311/3702-patch-notes) · [版本与模块回执](../target/codex-firestone-continuation/actual-evidence/dec3-befuddled-summoner/card-facts.json)
- 修前的持牌详情没有敌方候选。修后按牌的控制方列出当前可被复制的敌方随从。两个同名实体分别保留，已在敌方场上的同名迷醉召唤者、潜行随从和非收藏衍生牌均在候选范围。休眠随从与地标排除。来源已沉默、休眠、没有召唤空位或场面仍缺事实时收起候选。对手已用牌详情继续从同次来源明确的召唤记录读实际产物。 [暴雪的休眠规则](https://hearthstone.blizzard.com/en-us/news/23369565) · [修前复现](../target/codex-firestone-continuation/actual-evidence/dec3-befuddled-summoner/before.log) · [定向回归](../crates/hm-core/tests/dynamic_related.rs)
- 用 `258741` 中英文生产卡库在标准、狂野、普通与地下竞技场按双方控制方回放 16 组，确认换控后候选按新控制方重算，场上身份未知时收起。受控 `TRIGGER` 和 `ATTACK` 输入中，复制实体入场为 3/2，攻击方向读回为控制方到敌方。一个敌方同名随从离场后，实时池随场面更新，历史召唤保留该次结果。六份本机原始 `Power.log` 无该卡号，现版实际结算继续待逐局原件。 [四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-befuddled-summoner/production.json) · [原始日志索引](../target/codex-firestone-continuation/actual-evidence/dec3-befuddled-summoner/raw-log-index.json)

### 围攻城门的选秀与场内发现

- HearthArena 的一轮萨满选秀在第 14 选给出围攻城门，玩家选择了鱼人木乃伊。牌表含黑暗帝国系列卡牌，赛果为 5 胜 3 负，符合地下竞技场的赛制上限。这份公开记录能检查当季选秀出现，页面只提供胜负，缺少出牌与发现事件及客户端号。Firestone 的 `last-patch` 牌表统计也分别有普通竞技场 13,051 次、地下竞技场 112,858 次在起始牌表中的记录。 [第 14 选和战绩](https://www.heartharena.com/arena-run/w54rbf) · [两种竞技场的胜负上限](https://hearthstone.blizzard.com/en-us/news/24208800/hearthstone-arena-expands-with-new-underground-mode)
- Firestone 的竞技场发现样本 `arena-discover-latest` 有一行 `TLC_EVENT_400`，明确标记 `buildNumber=255130`，总数 1,365。来源汇总是另一个接口，12 月 2 日重新取得的公开正文仍标为 `arenaBuildNumber=256589`，与本地归档哈希一致。其赤红汲取、两栖药剂、潮汐之池分别记录该牌出选 91,600、57,518、55,636 次。两份文件均缺单局标识，无法将 `255130` 的计数和某次具体来源或普通、地下分项相连。 [按来源发布的发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)
- 精确卡号扫描覆盖 826 份去重输入，包括 150 份本机压缩回放。命中两场 build `255790` 的标准排位。新增命中的压缩回放中，实体 52 开局在牌库，第 14085 行抽入手牌，第 14273 行打出时揭示为 `TLC_EVENT_400`。这一实体的日志能串起抽牌和打出。已有 11 月 26 日记录的实体 26 同样出自标准，当前两局都无法给竞技场发现定案。日志索引在 `target/codex-firestone-continuation/actual-evidence/dec2-arena-storm-scan.json`。
- 修正前用 258741 卡库对赤红汲取 `TIME_612`、潮汐之池 `VAC_522`、两栖药剂 `WW_080` 各跑四种模式与 11 个职业，两端各 132 组。HearthMate 详情以及 Firestone 19.5.8 的详情、暗牌推断都在标准和狂野列出围攻城门，在普通和地下竞技场排除。候选收据保存在 `target/codex-firestone-continuation/actual-evidence/dec2-arena-storm/`。

| 公开原片 | 出牌和发现 | 实选 |
| --- | --- | --- |
| RedbeardHS 的地下竞技场死亡骑士，12 胜轮次 | 38:54 拖出死亡脚步 `CORE_CATA_009`，冻结对面 5/7 随从。39:00 同一次三选一依次为围攻城门 `TLC_EVENT_400`、黑暗符文 `YOG_511`、时间之沙 `TIME_EVENT_999`。 | 39:01 选黑暗符文，39:02 在右侧手牌出现。 [施法](https://www.youtube.com/watch?v=OvzvDndnNlo&t=2334s) · [三项和实选](https://www.youtube.com/watch?v=OvzvDndnNlo&t=2340s) |
| dreads 的地下竞技场法师，对手萨满 | 22:18 打出显示为 0 费的虚空经文 `YOG_507`。22:21 同一次三选一依次为抱团 `WORK_012`、熔火符文 `TTN_477`、围攻城门。 | 22:27 可见熔火符文入手并在出牌历史中公开。 [施法](https://www.youtube.com/watch?v=FBrthMEoS4s&t=1338s) · [三项和实选](https://www.youtube.com/watch?v=FBrthMEoS4s&t=1341s) |

原片分别于北京时间 11 月 29 日和 11 月 7 日发布，属于 37.0 黑暗帝国竞技场轮次。该时段的公开卡库补丁为 37.0.2 `256589`，11 月 17 日的 37.0.3 为服务端热修。日期来自发布者元数据，两份录像均未露出该局 `Power.log` 的 `BuildNumber`。两个来源都是普通发现法术。37.2 的官方竞技场变更为调整黑暗帝国系列的选秀出率，继续沿用同一赛季系列。已从 HearthMate 共用的竞技场普通生成禁配移除围攻城门，其余名单现有 13 张。普通竞技场与 37.2 现场发现仍缺原局，结论以当前共用牌池和上述两局地下实证为依据。 [37.0.2 补丁公告](https://hearthstone.blizzard.com/en-us/news/24307311) · [256589 固定卡表](https://api.hearthstonejson.com/v1/256589/enUS/cards.json) · [37.0.3 服务端热修](https://us.forums.blizzard.com/en/hearthstone/t/3703-hotfix-patch/168317) · [37.2 竞技场调整](https://hearthstone.blizzard.com/en-us/news/24316976/)

- 用两段录像重建输入，按 `258741` 卡库运行生产解析器和追踪器。两次都读回原片的三个选项、施法方、实选实体及来源。死亡脚步还核对了目标冻结。用相同对局上下文分别查两种竞技场，死亡脚步的 39 张和虚空经文的 49 张候选均包含原局各自的三个选项。两种语言共八组通过。重建输入中的构建号及实体编号是受控字段。复跑入口是本地 `target/codex-firestone-continuation/hammer-replay` 的 `storm_the_gates`，回放及收据 `verified-video-replay.txt` 照前述目录保存。
- 修正后对上述五个来源逐一比较四种模式及 11 职业。每种语言各 220 组，卡号集合完全一致。普通和地下竞技场各 55 组只新增 `TLC_EVENT_400`，标准及狂野各 55 组的候选一致。`hm-data` 的定向回归同时覆盖围攻城门的普通法术资格与另一张额外禁配，差集见 `hearthmate-membership-delta.json`。
- 全量开发测试 `hm-core` 与 `hm-golden` 共 1,605 项通过、5 项按原标记忽略。`hm-data` 共 946 项通过、6 项按原标记忽略。初跑的两处规则计数已与并行改动同步，沙箱内三项 Windows 目录联接失败亦在授权复跑中通过。收据为 `final-core-golden.txt` 和 `final-hm-data.txt`。

- 新增 37.2 国服地下场的初选实证。战士长录 `BV1tBkiz3ESw` 在 6:06 的牌表为 28/30，同一组三选一确有围攻城门 `TLC_EVENT_400`。同一轮 26:00 的地下补选给出当期活动牌帝国余孽，26:16 已实选，确认补丁和模式。此段记录初选出选，37.2 场内发现仍待同次牌面。 [围攻城门初选](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=366) · [同轮 37.2 活动牌](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=1560) · [截帧回执](../target/codex-firestone-continuation/actual-evidence/dec3-valet-372-public/observations.json)

### 景区代泊的地下竞技场发现

- 在 11 月 15 日晚启动的日志会话中，第 373115–373117 行记录该局为 `GT_UNDERGROUND_ARENA`、日志构建 `255790`。第 402959、402996–403013 行公开对手战士本次出牌为 `VAC_432`（实体 35），战吼给出实体 281、283、282。第 403144–403191 行确认选中 283 后仍是暗牌，入手的 `DISPLAYED_CREATOR` 指向 35。未选实体 281 和 282 公开为力量展现 `BE_559` 和螳螂妖先驱 `BE_169`。该局结束前未再揭示实选牌名。
- 旧规则缺少景区代泊的候选。补入按对局构建选择最新已发布系列，再按控制者职业、中立和普通生成禁配裁剪的后端规则。当前核实的日志构建范围为 `255790` 至 `258741`，系列为黑暗帝国。范围外或缺构建的对局仍可显示日志公开选项。用 258741 中英文卡库回放旧日志，两种语言都给这名战士 30 张候选，包含两张公开选项。选中的实体仍为暗牌。 [暴雪扩展发布日](https://hearthstone.blizzard.com/en-us/news/24301454) · [官方卡牌](https://hearthstone.blizzard.com/en-us/cards/107851-resort-valet/) · [规则回归](../crates/hm-core/tests/r12_rule_data.rs)
- 37.2 用四种模式与 11 职业复跑，HearthMate 的两种语言逐卡号一致。Firestone 19.5.8 的详情与暗牌推断也逐组一致，两端唯一差异是 Firestone 每组多列 `BE_014`。术士的两种竞技场查询均包含基希克斯。256589 归档中景区代泊有 112 个出选卡号，其中 106 个落在 37.2 两种竞技场候选并集。其余六个是四项克苏恩技能、改为三符文的拼接骑士和景区代泊本体，仍需同局选择链确认来源和阶段。此牌单列于原 345 个来源的历史统计之外。收据位于 `target/codex-firestone-continuation/actual-evidence/dec2-valet-archive/`。 [Firestone 竞技场发现统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)

#### 37.2 地下潜行者的三张选项与同名入手

- Redbeard 的 12 月 2 日直播从 `The Underground` 进入，景区代泊所在的潜行者对法师局显示三个败场格，其中两个已记为败。1:06:53 抽到 4 费 3/5 景区代泊 `VAC_432`，1:06:55 打出幸运币，1:06:57 实付 4 费打出代泊，法力为 0/3。直播后段的当期亚煞极活动和同期地区版本表确认 37.2，原片未展示该局的数值构建号。 [地下入口](https://www.twitch.tv/videos/2946874268?t=3s) · [幸运币与代泊](https://www.twitch.tv/videos/2946874268?t=1h6m55s) · [同一直播的版本证据](../target/codex-firestone-continuation/actual-evidence/dec2-258741-replay-index/redbeard-37-2-receipt.json)
- 1:07:00 的同次战吼从左到右为 6 费滑行者巨怪 `BE_204`、7 费猎物搜寻者 `BE_998`、0 费暗影之舞 `BE_071`，均属黑暗帝国。1:07:01 实选滑行者巨怪，1:07:02 新副本以 6 费进入右侧手牌，原有的同名牌仍在左侧。以画面重建生产输入，258741 中英文各跑地下和普通模式，四组均读回 30 张参考候选、相同顺序的三项和一次实选入手。两张同名手牌分别保留，只有本次选中的实体归给景区代泊。回放的实体编号是重建字段。 [实际三选一](https://www.twitch.tv/videos/2946874268?t=1h7m) · [两张同名牌在手](https://www.twitch.tv/videos/2946874268?t=1h7m2s) · [逐帧观察](../target/codex-firestone-continuation/actual-evidence/dec3-valet-372-public/observations.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-valet-372-public/production.json)
- 04:24 核对的 Firestone 近三日对局表分别记录普通场 2,882 次、地下场 38,005 次打出。公开发现汇总仍标 `256589`，景区代泊名下有 478,506 局和 112 个出选卡号。汇总仅用于定位片源，37.2 普通场仍需具名的三项、实选和入手。 [两种赛制统计与发现汇总](../target/codex-firestone-continuation/actual-evidence/dec3-valet-372-public/public-index.json)

### 地下竞技场重抽的牌表来源

- Firestone 101856–101886 从内存取当前轮牌表，读不到时保留上一份。其 101118、101217 另记当前轮已接受的牌表签名，以识别重复快照。HearthMate 侧车会分别上报普通初选、地下初选和地下重抽槽，原先在重抽槽缺失或日志结算清除 `redrafting` 后会误读地下初选槽。
- 普通轮次只读普通槽，地下轮次有本轮重抽记录才读重抽槽。预期槽缺失时保留轮次牌表。日志提交重抽快照后，内存牌表须按份数覆盖已确认的卡，仍可补齐日志省略的复份。
- 回放 9 月 10 日真实地下竞技场 `Arena.log` 的第一份 26 张牌表，再注入重抽日志和侧车帧。在缺重抽槽、两槽并存和迟到重抽快照三种场景下，换入的火球术均保留；有额外复份的完整重抽槽可将它补至两张。新地下轮只读到旧重抽槽时保持空表，普通标记与地下槽同帧到达时也不串牌。新版 Windows 调试程序已构建，当前赛季的实机重抽与侧车槽变化仍需现场采样。

### 选秀反向联动的候选实算

- 运行本机 Firestone 解包中的三个反向选择器和第 91661 行的实际分派。输入使用该版本中文参考库与 11 月 10 日普通、地下选秀缓存中观察到的 1,073 个卡号。保留两端都出现在该名单里的关系，按无向牌对去重，得到 12,707 对。原查询方向保留在明细里。赛季允许名单和本局实际选项仍由各自数据确定。
- HearthMate 原先匹配其中 4,811 对。新版复用牌库检索规则和只依赖卡面的手牌高亮条件，并补入卡文可确认的种族、亡语、学派、武器和地标联动。新版匹配 12,092 对，增加 7,281 对。普通抽牌、依赖实际费用排序、牌库动态来源和上一回合历史的条件仍按各自证据处理。
- 仍有 615 对 Firestone 参考关系未匹配。其中 `WW_436` 的 376 对涉及弃掉最低费法术，需要明确代价及费用排序。`BE_349`、`BE_552`、`BE_771` 各 39 对把其他武器列为候选，替换当前武器会移除触发。`DRG_024` 的 28 对涉及随机生成海盗，该效果无需套牌里已有海盗。`VAC_407` 的 22 对涉及曾指定敌方目标的法术。对应关系留在明细中继续核对。
- 用真实 `Arena.log` 夹具恢复 25 个已选牌号和 26 张牌，再注入两组各三张候选。验证了四费随从检索与五费边界、法术与武器区分、元素、龙、武器增攻、地标，以及从已选区反查候选和撤掉选项后清除联动。生产投影样本见 `arena-compatibility-replay.json`。实际选秀同屏显示仍待验收。

### 选秀协同和列车难题的弃牌风险

- Firestone 95038–95039 将列车难题 `WW_436` 与手牌和牌库里的法术联动。牌面写的是打出时弃掉手牌中费用最低的一张法术，快枪会免弃。竞技场已选区和候选区现在双向显示独立的琥珀色虚线及该条件。高费法术也可能是某一手牌里的最低费。这里按法术资格给提示，最终目标取实战手牌费用。正常协同保持原有样式。
- 补上卡兹格罗斯「泰坦熔炉」抽武器、弦歌之弓的奥秘、口渴的流浪者的 1 费牌、绿洲歹徒的纳迦、贪婪的伴侣的 2 费牌，以及六张要求发掘的牌与带发掘机制的候选。用原 12,707 对参考配对复算，正向联动从 12,092 对增到 12,158 对。另有 376 对显示弃牌风险，173 对待核对。
- 用真实选秀日志恢复 25 个已选牌号，再注入列车难题、卡兹格罗斯与口渴的流浪者。Chromium 在独立竞技场窗口核对了七张法术的虚线提示、从已选法术按键盘反查、卡兹格罗斯的武器联动，以及移开后清除。11 月 12 日 09:32 Windows 调试版已构建，当前赛季实际选秀和炉石同屏仍待验收。

### 话痨鹦鹉的历史法术与竞技场配对

- Firestone 547254–547263 从使用方的施法历史取最后一次指定敌方的法术，41892–41929 记录施法目标。HearthMate 的实时手牌关联已有这一过滤条件。对手侧栏已使用行现在在打出时保存该法术，之后出牌不会改写这次的详情。同一牌再次打出时，行详情更新到该次对应的法术。敌方地标、武器等非角色是否符合战吼条件仍缺牌效实盘，沿用 Q12 的未知处理。
- 11 月 1 日归档中，第 349053 行玩家 2 用劫持 `JAIL_225` 指定玩家 1 的恩佐斯。第 354830 行查询实际入手的鹦鹉实体 269，显示劫持。另一局第 455959 行的鹦鹉实体 105 没有可显示的法术。另一段回放以第 4282–4343 行实盘致聋术为基线，注入两次鹦鹉、后续火球术和被反制的熔火符文。第一次已使用行保留致聋术，第二次显示火球术，反制法术没有覆盖它。
- Firestone 92236–92237 的选秀关系包括能产生法术的牌。逐条核对这组关系后，补上四张可直接指定敌方的法术 `BAR_541`、`CORE_CATA_009`、`TTN_477`、`WW_080`。例如北境导航随机冻结，虚空经卷施放所发现的法术，两张本身都没有直接指定敌方目标。直接联动增至 12,162 对，另有 376 对弃牌风险，169 对待处理。剩余包括会相互替换的武器、随机海盗池、鹦鹉的间接法术来源，以及潮汐之池先发现法术再施放的关系。
- 11 月 12 日 09:45 Windows 调试版已构建。真实鹦鹉战吼、当前赛季实际选秀和炉石同屏仍待验收。

### 选秀中的武器栏冲突与施放条件

- Firestone 90882、91499、91531、91647 将英雄攻击、武器与部分加攻随从连在一起。逐对检查 256589 的牌面和类型，剩余 114 对中，93 对是附眼战槌、喷火器或触须刺鞭与另一把武器，21 对是这三把武器与七张给英雄加攻的随从。已选区与候选区现在能双向悬停或聚焦。共用武器栏用琥珀色虚线提示，给英雄加攻用蓝色点线提示，并明确武器仍需英雄实际攻击。
- Firestone 94948–94952 把潮汐之池与法术及法术来源一并联动。HearthMate 补上九对需要先发现低费法术、再施放来满足另一张牌条件的关联，使用蓝色点线。直接施放法术重开潮汐之池的关联仍为实线。
- 用同一份 12,707 对参考复算，12,162 对为直接联动，376 对为弃牌风险，本次补上 123 对条件提示，余下 46 对。实际选牌日志恢复的牌表额外注入克罗妮卡和萨隆铁矿蹒跚者，再注入三张选项。Chromium 确认手持火炮的武器栏冲突、克罗妮卡加攻、潮汐之池两种关联、列车难题弃牌、键盘反查与移开清除。11 月 12 日 09:53 Windows 调试版已构建。实际选秀和炉石同屏待验收。
- 剩余 46 对为 28 对空中悍匪和 18 对话痨鹦鹉。Firestone 95410 给空中悍匪高亮已在手牌或牌库中的海盗，528250–528261 的真实效果是从池中随机生成一个海盗。用 256589 卡库复查，28 张按现行同名版本均在两端普通与地下竞技场参考池内。三个基础版本在池里以 Core 卡号出现，蹩脚海盗用 `CORE_WON_351`。选秀需要把它们显示为随机生成候选，并按当季卡池检查。鹦鹉剩余关系仍需确认每个来源能否实际提供可指定敌方的法术。

### 选秀中的随机海盗与话痨鹦鹉候选

- 空中悍匪改用原有随机海盗规则和当前可核实的竞技场生成池。原 28 对按卡名对照现行版本，使用点线和随机生成说明。回放中注入的蹩脚海盗旧版 `CFM_325` 可按池中的 `CORE_WON_351` 关联。旧赛季已选的火炮长虽然是海盗，仍因该版竞技场生成池外而不亮。轮换未知时隐藏依赖它的提示。
- 从原始 Power.log 提取了 57 个有明确敌方目标且动作封口的法术卡号，其中 53 个可收藏。另以 256589 牌面核对少量明确目标的法术。鹦鹉选秀联动用这些正例判断生成池是否有可施放的目标法术，保留来源的职业、派系、费用、其他职业以及过去系列限制。直接能指定敌方的牌用实线，需先取得并亲自施放的来源用点线。北境导航要求当前已选牌表已有符合条件的法术。虚空经卷的联动基于发现入手的原牌。操控时间复用对局的过去系列池，法师可得到奥术冲击等目标法术。
- 在同一份 12,707 对 Firestone 参考清单中，12,162 对直接联动，376 对有弃牌风险，169 对按牌效给条件提示，其中本轮新增 28 对随机海盗和 18 对敌方目标法术来源。没有未分类参考关系。生成条件在复算时按来源职业检查，北境导航提供一个已选目标法术见证；实际选秀会用玩家当局已选牌表。日志目标见证见 `arena-macaw-enemy-target-log-witnesses.json`。
- 用实际选秀日志恢复牌表并注入三张已选牌及三张候选。Chromium 确认随机海盗点线、当季池外海盗不亮、时间之沙点线、先行打击实线、键盘反查及移开后清除。北境导航有无目标法术、职业未知时隐藏依赖职业的关系在同一回放脚本核对。实际选秀和炉石同屏仍待验收。

### 话痨鹦鹉的选秀法术目标与职业回退

- Firestone 92235–92237 的高亮用 `spellExtended`，547254–547262 的重施查询取实际对敌方施放的最后一张法术。用 256589 卡文检查选秀缓存中 1,073 个观察卡号里的 385 张法术。此轮补入 64 个可指定敌方的卡号，包括灵魂虹吸、灵界打击和冰霜打击。误炸 `WW_348` 只有触发快枪时可选择目标，热浪来袭 `WW_377` 在未触发快枪时可选择目标，分别显示条件点线。起源大厅、烈焰风暴和混乱吞噬没有直接联动。
- 接入额外的实际取牌来源。呓语魔橱 `CORE_EDR_001` 用法师池，满怀希望的树妖 `EDR_001` 保持原来的梦境卡规则。癫狂元素用选秀时可核实的 2 攻牌面筛 2 费法术，实战仍取结算时的攻值。和善的银行职员 `WW_384` 的己方牌库分支只看已选牌，快枪分支依赖未知对手牌库。安东尼达斯的固定火球术不依赖赛季随机池。武装教士 `ONY_022` 按 Firestone 2468–2493、515757–515773 的空池回退逻辑复用 HearthMate 的对局判断。当前职业的神圣法术池为空才查圣骑士池。
- 执行 Firestone 11 个生成入口的原函数，其中 9 个属于 345 条共用规则。在普通及地下竞技场、11 个职业的 242 组离线查询中，修正武装教士前有 16 组对「是否存在可指定敌方的法术」的判断不同，修正后 242 组一致。原 12,707 对参考关系复算结果相同。Chromium 核对误炸和热浪来袭的两种提示、实线和点线、反向高亮及移开清除。11 月 12 日 10:57 已构建 Windows 调试版。实际选秀、当前赛事的实战重施和同屏仍待验收。

## 跨职业发现与巨型候选

- 腐毒贿赂 `JAIL_861` 和不虚此行 `ULD_136` 按德鲁伊职业筛抉择，保留带德鲁伊的多职业牌和既有四张禁配。256589 归档中，按牌面筛出的 4,337 和 370 次记录全部带德鲁伊。法师施放两张牌仍出现德鲁伊选项的直接观察与此一致。Firestone 对前者用了不限职业，对后者用了通常的施法者职业。归档没有逐条施法者，非德鲁伊来源还需当前版本实战确认。[玩家原始观察](https://us.forums.blizzard.com/en/hearthstone/t/noxious-bribe-ignores-discover-rules-for-non-druids/163758)
- 本机归档对腐毒贿赂只有两次公开出现。11 月 5 日 146040 行是癫狂元素 `BE_870` 的未选选项，11 月 1 日 707338 行是另一组发现的未选选项。两次均未打出腐毒贿赂，不能拿来判断该牌自己生成的候选职业。逐卡矩阵的直接来源样本数保持原计数。
- 扎罗格的王冠 `VAC_702t` 按使用方职业和中立选传说随从，允许巨型。Firestone 532750–532761 同样按使用方职业筛选，也没有标记为随机直接上场的禁巨型池。256589 归档含 10 张符合牌面的可收藏巨型，共 194 次，厄祖玛特 65 次、猎潮者耐普图隆 64 次、奈利 41 次。保留赛制、稀有度、随从和通用禁配过滤。只给该卡登记巨型例外，其他召唤牌分别核对。[巨型禁配口径](card-support-questions.md#q8-候选池遗漏r15)
- 寻物解谜 `TOY_037` 在本机有一批法师样本，归档另有 36 次潜行者奥秘和 3 次猎人奥秘。保留当前的施法者职业池及空池时回退法师的逻辑，仍需猎人、圣骑士或潜行者视角直接复现。永时坚垒 `TIME_446` 的官方卡文写「任意恶魔」，归档有 323 次术士恶魔以及多种其他职业。保留不限职业的 5 费及以上恶魔池。[暴雪 34.2.2 补丁](https://hearthstone.blizzard.com/en-us/news/24250382)
- 地窟地图 `TLC_435` 的 28,340 次符合冰霜符文牌面的记录均为死亡骑士卡，没有三符文牌。256589 的可收藏冰霜符文牌也只见死亡骑士。保留按符文筛选及通用三符文禁配，等待跨职业实战。黑暗曙光 `OG_311` / `WON_333` 在 256589 的归档里都只见带圣骑士的随从，保留牌面指定职业。
- 安布拉的故事 `DINO_415` 在本机 11 月 1 日的标准局由萨满施放，976154–976157 行给出冰喉、孢子尖牙怪和凯恩·血蹄，现有候选全部覆盖。归档唯一的巨型记录是熔岩之喉 `CATA_550`，缺少亡语条件。没有用这条记录放开该卡的巨型限制。
- 原生卡库重算三张修正规则的 11 种职业与三个赛制。腐毒贿赂和不虚此行跨职业的候选相同，标准、狂野和竞技场基线分别有 10、63、14 张。王冠在标准和竞技场基线与 Firestone 同名集合一致，狂野战士候选包含厄祖玛特、猎潮者耐普图隆和奈利。狂野仍差 `ETC_080` 和 `DRG_099` 两张带通用禁配标志的牌。[通用禁配证据和反例要求](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除)
- 发现的职业回退在去掉来源本身和同根版本之后判断空池。单过滤器与多个可选池都走这条判断，某个分支单独为空时仍不会另行回退。对照 Firestone 2463–2469。Windows 调试版及随包规则表已更新，现场仍待验收。

### 腐毒贿赂的双方手牌副本

- Firestone 59156–59206 记录两个视角。对手施放时，我方收到的明牌有 `COPIED_FROM_ENTITY_ID` 指向对手的暗牌。我方施放时，发现选中的牌公开，对手收到的白板副本可能没有复制标签。HearthMate 只核对该次 `POWER` 中实际入手、创建者一致且分属双方的两个实体。对手施放时还必须有明确的复制指向。两张牌只共享卡号，系统没有从明牌复制双抉择状态、费用或其他标签。发现候选仍按上节的德鲁伊范围过滤。
- 在真实地下竞技场开局后注入九种结算。双方施放都能显示 `CORE_EX1_154`，错误指向、创建者冲突、多个可能副本、旧结算的手牌和缺少复制指向的对手视角均保留未知。后续创建者改指其他实体会撤销身份推断。12:52 Windows 调试版已链接。两种视角都待原始实战和同屏验收，尤其是暗牌在主结算块结束后才入手的时序。
- 按 Firestone 59160–59167 记录的明牌先到顺序，补对手暗牌在 `POWER` 结束后才进入手牌的路径。只暂存明牌指向的单个实体，等该实体入手后复核双方控制者、来源、复制指向和明牌身份。回合变化、同来源开始新结算、回溯或新局会使旧观测失效。追加八个注入场景，其中暗牌定义和暂存移区分别在块外到达均显示 `CORE_EX1_154`。错误指向、同来源再次结算、换回合、明牌离手、复制标签更改和暗牌创建者错误均保持未知。九个先前场景同时通过。12:58 Windows 调试版已链接。待补双方施放的真实日志、跨重连的时序和同屏。
- 接通已确认副本的来源展示。对手手牌只有 `DISPLAYED_CREATOR` 时，身份确认后仍标记来源腐毒贿赂。手牌详情用已确认身份判断是否还可查询来源候选，旧悬停请求也不会把确定的副本重新展开成整个抉择池。18 个定向回放通过。13:04 Windows 调试版已链接。本轮未在炉石窗口启动新版验收。

## 生成当时的职业与英雄更替

- Firestone 480670–480674 的候选入口默认从调用时的 `deckState.getCurrentClass()` 取职业，并接受调用方覆写。HearthMate 旧入口从当前会话的英雄表计算所有隐藏手牌，而这张表只接开局英雄。现在候选计算读取局内英雄更替，战绩分类仍使用开局英雄。
- 需要按职业筛选的对手隐藏手牌，按入手时已公开来源的控制方和职业确定候选。识别 `CREATOR`，或在稍后 `CREATOR` / `DISPLAYED_CREATOR` 与入手时的同一结算实体号吻合时补证。换英雄后旧牌仍沿用旧职业。我方效果发给对手的牌用我方生成时职业。只有来源牌名、缺生成方职业的手牌保留来源展示，相关职业候选保持未知。
- 使用 `KEEP_HERO_CLASS` 保留更替前职业。256589 的 CardDefs 有死亡之翼 `CATA_190h`、凯瑞甘 `SC_004`、吉姆·雷诺 `SC_400`、阿塔尼斯 `SC_754` 和孤胆游侠雷诺 `WW_0700` 五张。六份本机日志中读到 20 条明确的 `HERO_ENTITY` 更替，全部是 `CATA_190h`。其中 `Hearthstone_2026_11_04_20_48_18/Power.log` 3241、27585 行分别提供保留职业标签和更替事件。换为不同职业的行为另用合成日志核对。[CardDefs 256589](https://github.com/HearthSim/hsdata/blob/31b034c26f24b8a66ece845ffd03c1ca397b9a02/CardDefs.xml)
- 同六份日志经过生产解析器和记牌器回放。生成候选审计中有 9 个满足已公开来源、仍隐藏且接入候选的手牌实体，全部返回候选。来源为 `DINO_412`、`BE_264`、`TIME_613` 和 `JAIL_460`。逐个记录含结算来源实体、控制方、行号和候选数量。该样本集用于验证来源链路，未逐张核验候选全集。

- 跨阵营的触发归属补查了乐器箱 `ETC_098t` 和原始熊猫人 `BE_997`。Firestone 522227–522240 与 525781–525793 分别只筛武器和法术，两份牌面都明确可以给另一方。旧解析器只为与触发者同一控制方的入手登记触发序号，导致我方触发给对手的暗牌虽有候选，缺少可用于类型提示的已确认动作。现有触发块和创建者确认用于这两个来源的跨阵营暗牌；同方和公开结果的其他路径沿用原条件。
- 在 9 月地下竞技场真实开局后注入狂野赛制和六种结算。创建者确认后，乐器箱显示未知武器，候选 200 张，与 Firestone 的 211 个卡号按卡名一致。原始熊猫人显示未知法术，候选 1,808 张，与 Firestone 的 1,924 个卡号按卡名一致。乐器箱缺创建者或指错实体时两处均无类型和候选。匿凶蛋糕的注入跨阵营对照仍可根据公开创建者给出已有的收藏池预览，缺少触发确认，因此不显示已知类型。同方匿凶蛋糕继续显示武器。12:43 Windows 调试版已链接，真实跨阵营结算与炉石同屏仍待取证。

## 标准、狂野与竞技场留牌数据

- 11 月 13 日狂野电脑练习局同屏，Firestone 19.3.2 为神圣布蛋者、被破解的安保机器人、哀嚎蒸汽、女巫的学徒显示留牌率 50.0%、17.4%、100.0%、50.0%，对应胜率影响为 −50.00、+5.56、+5.56、0.00 个百分点。实际运行的 HearthMate 23:28 版提示「当前云端样本没有这几张牌的留牌数据」。本局 `Hearthstone_2026_11_13_00_06_43/Power.log` 506–509 行记录 `GT_VS_AI`、`FT_WILD`，战网显示客户端 `37.0.2.256589.255790`。这次使用的是现存运行实例，00:04 构建尚未在该场景启动。
- Firestone 主窗日志第 513–514 行识别原型 42162。缓存中的狂野传说至钻石本补丁总表有 57 胜、114 场。合计互斥的先手和后手统计后，四张牌的留牌原始计数为 1/2、4/23、15/15、1/2，换牌后在手胜场为 0/1、5/9、15/27、1/2。用 50% 原型基准可反算出全部八个画面数值。HearthMate 宿主日志实际查询狂野聚合。其热门榜与本职业补拉的名单均未覆盖全榜第 165、萨满第 10 的该原型，狂野聚合也不含四张牌的本体或核心版卡号。即使命中该原型，四组留牌分母仍低于当前的 30 张展示门槛。需补可信的冷门原型选择，以及标明样本量的低样本观察值。
- 同局等待换牌时，旧版弹出红色「日志读取异常」，确认后消失。`Power.log` 第 506–523 行的开局数据写于 00:08:36.820，`LoadingScreen.log` 第 37 行确认 `GAMEPLAY` 的时间是 00:08:39.471。其后到选牌确认前，190 行由 179 行 `PowerTaskList` 和 11 行 `PowerProcessor` 组成。监视器在加载完成后才计数，旧版把整批动画通道当成可能丢失的游戏状态。宿主现在仅在无事件批次排除这两个已知通道，无法识别的 `GameState` 或新前缀仍会触发原告警。等同样局面复验新版。
- 该告警的宿主回归用例通过，验证动画通道静默与未知 `GameState` 格式告警。11 月 13 日 00:26 的 Windows 调试程序已完成链接。系统拒绝替换运行中的默认文件。
- 完整本机牌表的核心牌可以补充热门榜外的原型。优先沿用同赛制公开牌表的精确关联。无精确关联时，唯一的本机职业原型须命中全部核心牌且无排除牌，公开概览和明细也须一致确认编号、名称、职业和赛制。随后只向现有公共端点请求原型编号。可靠切片继续优先；切片样本很小时从同一原型较大的总体样本取可见观察值，并使用该样本自身基准。少于 30 次起手时显示次数和比例，留换徽章保持空白。只有换牌后在手统计时，该数值及同范围影响也可独立显示。
- 00:41:20 Windows 构建在同一牌表、同一猎人电脑对手的真实先手画面复验。新版 HearthMate 取到 61 胜、120 场，癫狂元素显示 5/13、38.5%、影响 −17.50，末世特使显示 1/1、100%、影响 +15.83。Firestone 用 57 胜、114 场，癫狂元素显示 4/11、36.4%、影响 −25.00，末世特使仅有 0/1 的换牌后在手样本和 −50.00 的影响。两边的始祖龟图腾都无可用计数。等待 2:08 时未再出现红色「日志读取异常」，确认换牌进入第一回合后评分层关闭。首回合计时仍提前启动，`Power.log` 2097 行的 `TURN=1` 比 3088 行的 `MAIN_ACTION` 早约 141 秒。2560×1440 下现有手动位置使评分格偏右约 100 至 150 像素，遮挡部分 Firestone 数字；短暂隐藏 HearthMate 后读数，再恢复悬浮层和原关窗入托盘设置。整副牌的留牌总览、修正后的首回合计时和其他分辨率的实际对位仍待完成。
- 00:52:06 构建包含只有换牌后在手胜率的分支。定向回归重算旧缓存的四张实际留牌读数，另以 0 次起手、换牌后 1 场 0 胜的末世特使复核独立胜率、−50.00 个百分点和空留牌建议。WASM 和 Windows 程序均已完成装配和链接。默认运行实例仍为 00:41:20，独立展示分支尚待用新版客户端窗口复验。
- 01:02:36 调试版已装配并启动。真实狂野电脑练习的 `Power.log` 3673、3833–3839 行在 01:05:02 登记首回合与换牌，4415–4426 行在 01:07:38 完成换牌，4538、4732 行分别登记电脑和我方进入操作。2560×1440 画面在换牌中只显示总计时 2:23，换牌评分消失后显示总计时 2:38 和我方回合 0:01。
- 同局 4395–4398 行确认四个牌位依次为神圣布蛋者、两张火羽精灵、梦缚迅猛龙。01:02 版第一至第三格显示 3、21、21 次起手样本，第四张没有数据。旧四列布局的中心间距约 461 px，实际牌面约 342 px。四列现与三列共用 95vh 宽，后手相邻列为 342 px，默认中心和实盘牌面相差约 7 px。原有手动位置仍由锚点控制，影响四列的整体水平偏移。新版实盘及不同分辨率待复核。
- 01:11:48 已构建包含三列和四列修正的 Windows 调试版。定向留牌检查 12 项通过，包含 2560×1440 后手评分格的默认中心和 1024×768 贴边面板避让。已启动新版并确认附着炉石、读取对局日志，关窗入托盘恢复到原值。
- 新版 01:13 的狂野电脑练习抽到三张起手。末世特使显示 1 次起手、留牌率 100%、换牌后在手胜率 66.7%、影响 +15.83 个百分点。典狱官玛维与梦缚迅猛龙没有评分卡。对手列表与棋盘手牌角标均显示幸运币，另外四张显示起手。评分格整体仍沿用本机手动向右约 134 px 的位置。新版四列目前只有几何验证，实机抽到后手时再验收。

- 10:36 标准休闲先手局用 10:31:47 版观察了两端留牌统计。HearthMate 依次显示末世特使 11.4%、哀嚎蒸汽 97.9%、神圣布蛋者 93%。三个评分格分别比游戏牌面中心右移约 134 px。本机留牌设置保留的居中锚点为 `x=0.0927, y=0.03577`，按 1440 px 高度折算为水平约 133.5 px、垂直约 51.5 px。两侧记牌器显示卡图底色和描边，对手开局幸运币同时出现在手牌角标与列表。主局面未见英雄、手牌和结束回合的区域框。换牌由游戏计时到期提交，`Power.log` 第 1211 行比第 1236 行的本方 `DEALING` 早约 379 ms，首回合操作时留牌层已关闭。现已给留牌拖柄接入双击独立复位，保留其他面板布局。10:43:31 Windows 已链接，默认路径仍被运行中的旧实例占用。该版留牌复位尚待在游戏窗口验证。

- Firestone 构筑入口 97583–97645、97740–97781 按赛制、段位、时间窗加载精确牌表和原型数据。98082–98090 依次取原型对阵、牌表对阵、原型总表、牌表总表中的第一个可用分组，分组内尝试先后手切片。个人样本与社区样本各自计算。HearthMate 已有原型与切片回落，精确牌表加载及起手层个人统计仍列在 P0-10。
- Firestone 竞技场入口 103297–103305、103363–103378 读取职业牌表和对阵行，用 `keptInMulligan / drawnBeforeMulligan` 算留牌率，用 `inHandAfterMulliganThenWin / inHandAfterMulligan` 算换牌后在手胜率，并减职业基准得出影响。本机普通、地下各四份缓存都提供这些计数和对阵数组。HearthMate 旧解析器丢弃了这些字段，起手层曾继续读取构筑的留牌值。
- 现在普通、地下各用自己的职业表。优先取同职业的对阵行，缺对阵时用该职业总样本，缺职业卡牌数据时取同模式全职业表。悬停说明标注实际模式、样本职业、命中的对阵和样本量。换牌后在手胜率包含换入的牌，界面独立命名。样本少于 100 时显示观测数值，建议徽章留空。
- 早一版缓存中，普通竞技场 `TIME_003` 对死亡骑士留牌 10/18、换牌后在手胜率 3/14，地下竞技场 `BE_327` 同对阵留牌 187/290、换牌后在手胜率 202/375。这些计数保留在定向回归用例。英雄技能细分、先后手数据和游戏窗口实战对位仍待核对。
- 起手层现在显示「较职业基准」的百分点差，悬停给出基准胜率和场次。职业总表把同职业下的英雄技能分组按原始胜负计数合并。卡牌数据来自对阵切片时只用对应基准，来自职业总表时用职业总体基准。全职业卡牌回退、同范围基准缺失、统计窗口不一致时省略百分点差。Firestone 19.3.2 的起手入口 103297–103305 在这一版本固定请求地下竞技场。HearthMate 分别使用普通和地下数据。
- 本机更新后的末补丁缓存中，普通竞技场 `TIME_003` 对死亡骑士换牌后在手胜率为 3/15，职业基准为 886/1,722，差 −31.5 个百分点。地下竞技场 `BE_327` 的对应计数为 244/450 和 8,951/16,957，差 +1.4 个百分点。定向用例覆盖普通、地下、同职业多行合并及窗口不一致，主窗与悬浮层均重新构建。

## 继续核对的职业与升级差集

- 虚灵巫师 `LOE_003` / `CORE_LOE_003` 和魔术戏法 `DAL_608` 的 Firestone 实现分别在 519485、523572，仅筛法术和费用。256589 观察表的 `LOE_003` 有 69 次记录，其中 50 次是法师卡；`DAL_608` 有 6,113 次，其中 5,365 次是法师卡。其余记录含多职业和其他职业，原表缺施法者职业与赛制，无法区分换职业后的合法发现和其他触发。六份本机日志没有这三张的公开选择事件。当前按当局生成方职业筛，跨职业差集仍待实战取证。
- 暴雪发布发现机制时写明选项来自当前职业可用的牌。虚灵巫师官方卡文仅写发现一张法术，256589 中魔术戏法仅增加费用上限。扩大至全职业仍需看到带当次生成方职业的公开三选一。 [发现机制说明](https://hearthstone.blizzard.com/en-us/news/19932699) · [虚灵巫师官方卡面](https://hearthstone.blizzard.com/en-gb/cards/2875-ethereal-conjurer/)
- 11 月 13 日重查现存日志和 11 月 1 日至 5 日的本地归档，仍未找到这三个卡号的对局实体。保留己方职业限制和取证项，等待能确认本次生成方及三项发现的样本。
- 补扫本机留存的 150 份完整对局片段。97 批共用规则公开选项中，95 批是主池，按开局时刻、会话摘要、来源实体和全部选项实体均可与旧记录去重。另两批分别为拼装的克苏恩技能和小朋友换弹。95 批的所有实际选项均在 HearthMate 与 Firestone 256589 候选内。原始片段中未出现虚灵巫师两版、魔术戏法和奥术锁匠的卡号。留存日志均为天梯或休闲，竞技场未纳入这个扫描。
- 新月仪式 `EDR_461` 本体已有一条实战验证。日志 `Hearthstone_2026_11_01_15_36_15/Power.log` 1113717 由战士打出实体 145，1113734–1113751 只剩一个空位，实际召唤 3 费钩拳-3000型 `CORE_NX2_028`，`CREATOR` 精确指向 145。Firestone 526816–526824 的本体筛选同时包含 3 费和 6 费，HearthMate 分开登记。升级后的 `EDR_461t` 已补公开的 223542 乱斗实绩，明确召唤两只 6 费随从。 [版本与原始结算](#新月仪式的升级与两次召唤)
- 艾雅，玉莲帮主 `JAIL_504` 的对手样本在 `Hearthstone_2026_11_10_21_10_55/Power.log`。8970 行开始同一结算，9136 行展示隔离区选项实体 121，9153–9169 行的特效列出变币目标 97、31、118、119、120。9342–9406 行公开并打出实体 120。回放中，打出前 5 张只标币，打出后仍在手中的 4 张显示玉莲幸运币 `JAIL_504t`。根据同次结算的实体号继承版本，其他手牌不受影响。第二次结算和冲突公开身份的回退由定向用例覆盖。
- 同局 16693–16697 行是我方实体 73 的三个选项，16830–16831 行确认选中实体 217（玉莲幸运币）。悬停查询回放在 9188 行对手艾雅 4 返回三个选项，9409 行仅返回已公开的玉莲幸运币，17140 行我方艾雅 73 仅返回已选的玉莲幸运币。已选版本按实体和控制方绑定，手牌中的艾雅仍预览三个选项。
- 同局 14609–14644 行，永恒宝箱 `TIME_713t`（实体 169）给对手新增六张隐藏币。现在把入手时生效的版本绑定到这些实体，等 `DISPLAYED_CREATOR` 与生成结算实体吻合后显示。15227、16011、19920、20032、20214 行逐步公开其中五张均为玉莲幸运币。11 月 4 日日志 13779–13788 行还记录玉莲帮荷官 `JAIL_720`（实体 36）生成 165，18587 行公开同一版本。两个来源都经过生产解析器和手牌投影回放。只有规则固定生成幸运币、且公开创建者与入手结算相符时应用。同一实体上的再次变币仍由实际特效更新。

## 共用入口外的对手生成规则

### 凶猛的聒噪怪攻击英雄后的手牌复制

- Kripparrian 2018 年 1 月的竞技场原片在 3:08 展开并打出 1 费 1/1 的凶猛的聒噪怪 `LOOT_218`。4:22.6 对方英雄从 30 变为 29，场上的聒噪怪亮起触发标记。4:23.8 右手新增同名 1 费牌，4:25.0 打出后可读到 1/1。原片未显示构建号。首发卡表 22611、173781 和 258741 的费用、身材、英文效果一致，早期简中表述和触发显示标记有差异。战场复制到手牌的附魔按暴雪的区域规则处理，临时身材仍取实际对局日志。 [攻击与入手原片](https://www.youtube.com/watch?v=VKCgIVYiYYE&t=262s) · [原片帧索引](../target/codex-firestone-continuation/actual-evidence/dec2-gibberer/feral-gibberer-original-video.json) · [版本对照](../target/codex-firestone-continuation/actual-evidence/dec2-gibberer/version-card-comparison.json) · [暴雪 12.0 复制规则](https://hearthstone.blizzard.com/en-us/news/21965466)
- Firestone 19.5.8 的卡牌回调返回固定卡号 `LOOT_218`。HearthMate 绑定攻击者、实际英雄目标、聒噪怪自身触发和新入手实体。创建者标签在实体定义之后到达时，确认后再显示卡面。攻击块后单独发出的触发可以跨过同次的宠物动画块。攻击改到随从、其他同名实体的触发、牌库抽牌和跨回合的旧攻击不建立复制关系。已用牌详情在实际公开牌面后记录产物。
- 258741 中英文卡库验证标准、狂野、普通及地下竞技场共 16 组受控回放，分别覆盖内嵌触发和攻击后经宠物触发再创建。宠物触发、之后才补创建者标签的行序由下面的剑齿豹地下原局复验。聒噪怪的 37.2 直接对局待补。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-gibberer/production-258741.json) · [剑齿豹原局与复跑](#原始剑齿豹的击杀与手牌复制) · [回归](../crates/hm-core/tests/d64_creator_parent.rs)

### 原始剑齿豹的击杀与手牌复制

- 223542 地下竞技场原始日志中，玩家 1 的原始剑齿豹 `TLC_247` 实体 129 攻击玩家 2 的奇迹推销员 `WW_331` 实体 63。攻击块记录对 63 造成 5 点伤害，`LAST_AFFECTED_BY=129`。单独的宠物动画后，129 的 `TRIGGER` 创建暗牌 136，第 10373 行补上 `DISPLAYED_CREATOR=129`。受击随从第 10390 行进墓。暗牌 136 第 10538 行公开为 `WW_331`，生产解析在第 10581 行发出正式揭示。两张牌在 223542 与 258741 的简中和英文费用、身材、卡文及机制字段一致。 [地下原始日志](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/scrappy.log#L10313-L10390) · [复制牌的原始揭示](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/scrappy.log#L10538) · [实体、行号及版本对照](../target/codex-firestone-continuation/actual-evidence/dec2-gibberer/primal-sabretooth-original-223542.json)
- Firestone 19.5.8 在剑齿豹自己的触发里读取 `CARD_TARGET` 对应的牌面。HearthMate 另外核对同次攻击中的实际受击随从、正伤害及 `LAST_AFFECTED_BY`，并要求该次伤害使受击随从达到致死状态。内嵌触发和攻击结束后的同次触发均可确认。新手牌必须由同一侧、同一剑齿豹实体创建，晚到的创建者标签可补齐这项证据。晚到的冲突标签撤销推定。无实际伤害包、可能存活、触发目标冲突或旧攻击均保留暗牌未知。现有证据只确定复制牌的卡号，牌上临时费用、身材和附魔按它自身的日志处理。
- 原始日志在两种语言各复跑一次。修前实体 136 到第一次打出时才确认身份，修后在第 10373 行匹配创建者时显示 `WW_331`。258741 双语生产入口在标准、狂野、普通与地下竞技场共跑 64 个受控场景。手牌创建者定向套件有 70 项通过，其中验证已公开的复制牌归入原来源的触发详情。37.2 的真实击杀复制以及只有非伤害标签的致死场景仍待原局。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/baseline-223542-and-258741.json) · [修后回执](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/production-final.json) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)

### 阿梅达希尔逐次启动的随机召唤

- 构建 `223542` 的标准原局中，己方阿梅达希尔 `FIR_907` 实体 26 首次启动召出 1 费火炭变色龙 `FIR_908`，第二次召出 2 费痴梦树精 `EDR_530`。构建 `238003` 的另一份标准原局由对手启动实体 59，两次分别召出 1 费冰川裂片 `CORE_UNG_205` 和 2 费光明之翼 `CORE_EX1_189`。两局都给出召唤物的创建者实体，并在两次启动中将地标的 `TAG_SCRIPT_DATA_NUM_1` 依次更新为 2、3。 [223542 原始日志](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/loh.log#L10445-L10516) · [238003 原始回放](https://hsreplay.net/replay/UWY2LzEYzud8r23k6pr532)
- 暴雪 33.2.2 将地标费用由 4 调至 5。238003 和 258741 的地标牌面一致。223542 的地标文本与当前相同，旧局实际打出的地标为 4 费。两份原局的四个召唤物在当前卡库均维持对应的 1 或 2 费，痴梦树精的文字格式增加了 `&` 标记。 [33.2.2 官方补丁](https://news.blizzard.com/en-gb/article/24223662/33-2-2-patch-notes) · [当前牌面](https://hearthstone.blizzard.com/en-us/cards/115631-amirdrassil) · [逐版本双语卡表与日志哈希](../target/codex-firestone-continuation/actual-evidence/dec2-amirdrassil/version-card-comparison.json)
- Firestone 19.5.8 的地标回调取来源实体的 `TAG_SCRIPT_DATA_NUM_1` 作为随从费用，初始为 1。HearthMate 的详情按实体和控制方读取下一次费用，同一方另一张仍在手里的地标保留首档。只收到中途快照且未观察到有效脚本标签时，场上实体的费用档位保持未知。修复沿用现有的召唤记录，把已见召唤物按原地标保留。候选可跨职业，并应用该模式的收藏池和随机召唤过滤。
- 两份原局用 258741 中英文卡库复跑，12 个费用档位查询均为 1、2、3，并读回对手地标的两次具名结果。双方视角在标准、狂野、普通和地下竞技场通过 64 个受控档位查询。每语言各用 Firestone 原回调对照四种模式，1 至 3 费的 12 个候选同名集合全部一致。模拟修复耐久后的 4 费档里，Firestone 多列克苏恩的子嗣 `BE_014`，狂野还多乐队经理精英牛头人酋长 `ETC_080`，两者沿用 Q25 裁定。37.2 原局和实际修复耐久后再次启动仍待取证。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec2-amirdrassil/before-originals.json) · [修后生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-amirdrassil/production-258741.json) · [Firestone 逐卡差集](../target/codex-firestone-continuation/actual-evidence/dec2-amirdrassil/firestone-id-comparison.json) · [Q25](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除)

### 微缩和扩大产物的手牌身份

- 258741 的 CardDefs 与关联卡表确认 23 张来源牌对应 19 个微型和 5 个扩大形态。对手打出来源牌后，入手实体在同一个 `PLAY` 块内通过 `CREATED_BY_MINIATURIZE` 或 `CREATED_BY_GIGANTIFY` 指向来源，且双方实体控制者相同，才确认该形态。复制鬼才 `MIS_025` 的 `MIS_025t` 和 `MIS_025t1` 分别用两种标签识别。Firestone 19.5.8 的复制鬼才回调使用创建顺序。标签缺失、冲突或落在其他结算块时，对手暗牌保持未知。已用牌详情在日志随后公开确切牌面时归到原出牌。 [暴雪微缩说明](https://hearthstone.blizzard.com/en-us/news/24056183) · [暴雪扩大说明](https://hearthstone.blizzard.com/en-us/news/24077479) · [逐卡与版本对照](../target/codex-firestone-continuation/actual-evidence/dec2-sized-copies/catalog-size-variants-258741.json)
- 六份历史原局覆盖标准、狂野好友与练习、普通和地下竞技场。标准甜蜜雪灵的微型实体 105 在入手时已公开，接下来的战吼另生成冰霜法术。狂野水宝宝鱼人实体 83 和普通竞技场灯火机器人实体 189 都先以暗牌入手，日志只给扩大关系，实际打出时分别亮为 `MIS_307t1`、`MIS_918t`。原局和 258741 的双语卡表存在两处平衡改动。灯火机器人本体从 3 费变为 5 费，沙箱恶霸本体及微型的战吼从减 3 费改为减 2 费。这两份旧局用于核对身份和标签，费用和卡文取自现版卡表。 [甜蜜雪灵原始日志](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/snow.log#L6114) · [水宝宝鱼人原始日志](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/from_de_other_side.log#L1387) · [223542 普通竞技场原局](https://hsreplay.net/replay/XsvKFBHu2PedJ6ukun3W7E)
- 用 258741 中英文随包卡库分别复跑标准、狂野、普通和地下竞技场的 192 个受控手牌位置，两种语言各复跑六份历史原局。两张旧局暗牌都先凭创建标签显示对应形态，实际打出后各归入原来源的已用历史。定向回归验证同次两种形态、错误实体或重复标签、无关战吼、牌库抽牌和后来公开的不同牌号。37.2 直接实战仍待取证。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-sized-copies/production-final.json) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)

### 乌鲁手牌上的两项抉择

一份 `223542` 狂野好友原始日志同时记录了来源与后续出牌。第 16446–16462 行由宝石鹦鹉实体 10 生成乌鲁实体 187，第 18368、20834 行在 187 自身的手牌触发中用同一 `GDB_854` 重新定义，第 22988 行仍由同一实体打出。修前同卡号刷新会把来源标为已经变形，修后中英文均恢复宝石鹦鹉的创建归属。当前卡库以四模式、双方和两语言复跑 64 组，其中 16 组恢复莱登可复活的已生成乌鲁。外部同卡号变形、明确的变形命令及改成其他牌保持原有的未知处理。现版用 4 费 5/4 牌面，历史原局为 5 费 6/5。 [宝石鹦鹉生成原件](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wallow.log#L16446) · [双语与四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-transform-origin/observations.json)

- 乌鲁 `GDB_854` 在手中刷新时，从同一个触发块读取两项脚本标签。两张子牌须位于 `SETASIDE`，通过 `PARENT_CARD` 指向同一张乌鲁，且控制者一致。卡片详情沿用「当次公开选项」，逐实体显示本回合已读到的两张子牌。离开手牌、控制者改变或进入下一次己方回合后，旧选项不再显示。新回合缺一项标签或子牌仍未知时等待下一次完整记录。对手暗牌不使用我方选项。
- 223542 狂野好友原局中，实体 187 在第 19 回合得到肥料滋养 `SW_422b` 和脊刺异变 `OG_047a`，第 21 回合换成馨暖嬉笑 `ETC_375b` 和星辰漂流 `NEW1_007a`。第 23,000 行附近选第 0 项，随后同实体打开翼手龙宝宝、大叫巨鹦萨考克和结网蛛的发现菜单。34.6 把乌鲁从 5 费 6/5 改为 4 费 5/4。两版中英文卡表的乌鲁效果文字和这四张子牌字段一致。旧局只用于核对刷新、实体归属和实际选项，当前牌面以 258741 为准。 [原始日志](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/wallow.log#L18365) · [34.6 改卡公告](https://hearthstone.blizzard.com/en-gb/news/24242740/34-6-patch-notes) · [双语卡面差分](../target/codex-firestone-continuation/actual-evidence/dec2-uluu/version-card-comparison.json)
- 用 258741 中英文随包卡库复跑两次原始刷新，另跑标准、狂野、普通和地下竞技场 8 组受控对照。覆盖两张同名牌、上一组跨对手回合保留、新的己方回合等待刷新、少标签、错父实体、数字标签和移出手牌。 [中英文生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-uluu/production-replay-final.json) · [定向测试](../crates/hm-core/tests/dynamic_related.rs)
- Firestone 19.5.8 的 44 次固定输入调用按赛制分别列出 20／81／14／14 张抉择本体。狂野输出包含命运织网蛛、利爪德鲁伊等 10 张设计师明确排除或符合自身变形排除条件的本体。设计师同时确认选项取自当局赛制、不会同时抽到两个要求目标的效果。当前详情使用日志的两张实际子牌。完整子选项池和 37.2 原局继续待核。 [设计师的赛制说明](https://x.com/MyntyPhresh/status/1847706066714522056) · [排除范围](https://x.com/MyntyPhresh/status/1847706068899729845) · [目标限制](https://x.com/MyntyPhresh/status/1847706071139533125) · [候选差集](../target/codex-firestone-continuation/actual-evidence/dec2-uluu/firestone-parent-coverage.json)

### 兵主按本次技能发现符文牌

- 兵主 `TTN_737` 的详情按鲜血 `TTN_737t`、冰霜 `TTN_737t3`、邪恶 `TTN_737t1` 列三组候选。牌面须包含对应符文，候选沿用现行赛制的卡池，三符文牌按暴雪发现规则排除。对手暗牌根据同控制者、同一在场兵主、当次生效的技能标签及入手动作选组。来源冲突或没有单一技能证据时不推测符文。 [兵主官方卡面](https://hearthstone.blizzard.com/en-us/cards/98285/) · [三符文发现规则](https://hearthstone.blizzard.com/en-gb/news/23935323/26-0-4-patch-notes)
- 使用 `37.2.0.258741` 随包卡库走中英文详情。标准、狂野、普通竞技场和地下竞技场共核验双方的 48 组候选及对手的 24 个暗牌位置。按鲜血、冰霜、邪恶顺序，标准为 23／19／30 张，狂野为 49／48／74 张，两种竞技场各为 16／25／30 张。测试还核验同一实体先后使用两个技能时，旧手牌的候选仍归到原技能。 [双语回放](../target/codex-firestone-continuation/actual-evidence/dec2-primus-runes/production-verified.json) · [定向回归](../target/codex-firestone-continuation/actual-evidence/dec2-primus-runes/primus-targeted-green.log)
- 13 局旧公开回放共定位 26 次同实体技能及选项记录。193541 标准原局的对手兵主实体 71 使用邪恶符文，实体 145 入手后才有 `DISPLAYED_CREATOR=71`。日志公开了同次出选的邪恶狂热和绞肉机，实体 145 最终亮为海拉。同局另一次邪恶发现包含混合符文的老腐和老墓、残骸遍野，两张均进入现版狂野邪恶候选。旧局用于核对标签顺序、真实产物和混合符文。 [193541 标准回放](https://hsreplay.net/replay/f9Pa972HiHrYnUd58jCBZi) · [旧回放索引](../target/codex-firestone-continuation/actual-evidence/dec2-primus-runes/primus-choices-by-ability.json)
- Firestone 竞技场发现汇总仍标 `256589`，兵主有 5,834 次归档及 60 个具名选项。已比较兵主、三技能和这 60 张在两构建的名称、费用、卡文、符文、系列、收藏状态及机制，64 张的上述字段一致。汇总未给出每次选择所用技能或竞技场赛制，不能证明某张牌在 258741 的选秀或实战发现。当前构建的直接结算继续待取证。 [Firestone 发现汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)

### 时间之沙回溯前后的发现

- 256589 牌面规定首次发现可从任意职业取法术，回溯后只取施法者职业。Firestone 19.3.2 的本体与衍生回调分别见 527023–527045 和 527047–527070。两条手牌推测入口在没有 `SHATTERED=1` 时均返回空。实盘日志里的第二次施法仍用本体卡号，因此需要从当次结算取回溯状态。
- 11 月 4 日标准对战第 142491–142493 行，时间之沙实体 4 把未知法术 80 加入手牌。第 142656 行回滚这次施法，第 143257 行同一来源明确带 `USED_REWIND=1`。第 143279 行实体 84 的旧括号名为「回溯时间线」，随后的新定义没有卡号且把该实体设为 `SETASIDE`。第 143959–143961 行把 84 作为新选中的暗牌放入手牌。旧解析把已撤销时间线的卡号当成了这张手牌的身份。
- 回溯后的同一施法块若重新给选项实体下发无卡号的完整定义，清除旧卡号及该卡号的旧括号引用。新的公开卡号仍按日志识别。手牌候选等待来源实体确认，然后按入手那一刻的回溯状态和施法者职业筛选。使用原始对局的生产回放核对，首次为 428 张跨职业法术，回溯后为 36 张萨满法术，两套候选均和 Firestone 在对应标准输入下逐卡号一致。第二次结果第 160283 行公开为登山地图，第 160546 行进入出牌记录。狂野的真实回溯、碎裂衍生及游戏窗口同屏待验收。[暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/121675/)
- 登山地图离开手牌后，时间之沙的已使用行仍返回回溯后的 36 张候选，并单列登山地图作为已公开结果。11 月 13 日 02:05:44 Windows 调试版已构建并启动。
- 258741 的本体和回溯衍生卡文保留相同的职业区别。圣骑士和法师在标准、狂野、普通和地下竞技场共 16 组双语受控回放通过。两张暗牌都已入手时，晚到的数字或文本碎裂标记只为对应实体显示本职业的两张碎片。实际揭示后保留确切卡号，另一个未揭示的实体进入备用区再回手时清掉旧标记。回溯后的普通候选也按职业列法术，两种竞技场排除轮换外的 `CATACLYSM` 系列。Firestone 的该来源竞技场汇总中两张以 `CATA_` 开头的结果实际为 `EVENT` 系列。当前四种模式的实战碎裂与同屏继续待验收。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-event-release-boundary/sands-production.json) · [Firestone 竞技场汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)

### 瞬时多重宇宙回溯后的召唤

标准天梯 `255790` 原始 `Power.log` 中，瞬时多重宇宙 `TIME_014` 实体 87 首次召出 5 费偷贩炼金师、4 费灼烧掠夺者和 3 费南海船长（第 97393–97485 行）。第 97793–97794 行回到施放前快照。游戏重新结算时复用实体 155，日志第 99782 行的括号仍描述旧随从和旧 `PLAY` 区，完整定义却明确给出新的 `JAIL_890`、`6/12` 和 `CREATOR=87`。第 99996–100024 行另创建 `TIME_601` 实体 166。两张产物分别是 10 费被俘的纳斯雷兹姆和 2 费拾箭龙鹰。源牌、这些产物及附魔的中英文卡文、费用、身材和机制在 `255790` 与 `258741` 一致。 [官方回溯说明](https://hs.blizzard.cn/news/24244423/) · [固定卡表比对](../target/codex-firestone-continuation/actual-evidence/dec3-instant-multiverse/versioned-card-faces.json)

解析器原先用括号先把实体 155 填入战场，读到新定义时漏发它的真实入场。回溯后当同一施放重新结算，只有实体编号晚于动作检查点、当前表中尚无该实体、且完整更新给出确切新卡号时，才按完整创建读取定义。已经在场的实体仍走常规更新，重发定义也不会追加第二份召唤。用原件保留原始构建和结算行，双语分别复跑原视角和受控对手视角，已用详情从仅列拾箭龙鹰恢复为两张最终产物。被撤销的三张牌不进入已用详情。 [修前生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-instant-multiverse/native-before.json) · [修后生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-instant-multiverse/native-after.json) · [解析与详情回归](../crates/hm-core/tests/dynamic_related.rs)

将这一次实际结算按 `258741` 的标准、狂野、普通及地下竞技场分别重建日志头。两种语言的原视角和对手视角共 16 组均读回相同的两个战场实体，对手视角的出牌计数保持 1，已用详情的身材为 6/12 和 3/1。`hm-core` 与 `hm-golden` 全量 1,696 项通过，5 项沿用原忽略标记，严格 Clippy 通过。37.2 直接实盘和 12 费的随机费用分配仍待原局。 [双语四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-instant-multiverse/four-mode.json) · [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-instant-multiverse/core-golden.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-instant-multiverse/core-golden-clippy.log)

### 深海融合怪按实际目标取种族

- 深海融合怪 `TSC_069` 的战吼根据所选友方随从的种族发现随从。Firestone 514665–514686 从来源的目标卡号取种族，再按生成方职业和赛制筛选。暴雪 35.0 修复了该牌只发现中立随从的问题。HearthMate 现在在战吼开始时保存目标卡号，并将候选归到同一出牌动作。双种族取并集，全种族目标接受有种族的随从，无种族或目标缺失时留空。[暴雪 35.0 补丁](https://hearthstone.blizzard.com/en-us/news/24267727/)
- 11 月 1 日 11:38:16 的狂野日志来自 255790 客户端。第 526952、527058 行显示我方潜行者的融合怪实体 135 选择碎冰蹒跚者实体 51。第 527052–527054 行公开熔核巨人、奥术畸体、好奇的积云，第 527154 行确认好奇的积云入手。用当前 256589 卡库和 Firestone 原候选函数重算，按中文牌名对齐的 113 张元素候选一致，覆盖全部三项。将目标替换成全种族或无种族随从，两端分别得到 910 张和 0 张。
- 同局投影到对手视角，在原结算内注入一张匿名产物。创建者指向 135 时，隐藏手牌和已使用详情各返回同一组 113 张候选。把手牌创建者改成另一张同名融合怪的实体 134 后，仅关闭该手牌的候选。缺失公开目标时，原出牌详情也没有候选。11 月 12 日 18:27 已构建 Windows 调试版。对手真实暗牌、受牌面之外种族修改的目标及竞技场赛季仍待现场取证。

- 灵质处决 `CAP_805` 与灵质 `CAP_805t` 已接按实体记录的复活名单。Firestone 528285–528320 保存打出前双方非休眠随从的实体号，再用接收方的在场和死亡实体过滤。518968–518986 从具体灵质实体读回名单。HearthMate 读取原法术的 `POWER` 块中标为消灭并进入墓地的随从，以入手实体的 `DISPLAYED_CREATOR` 及控制方分账。同名随从按实体保留。独立亡语中新产生或消灭的随从不并入这份名单。
- 11 月 1 日及 2 日的五次标准天梯结算中，六张灵质确实进手。用相同的场面及死亡实体直接执行 Firestone 的两个回调，六张灵质的逐牌号与数量全部一致。11 月 1 日第 543211、543221 行双方分别收到实体 207 和 211。207 的名单只有凯洛斯的蛋，211 的名单有六个随从，其中三个为奥拉基尔的士兵。五次打出的灵质共观察到 25 次复活，均命中各自名单。211 的六张中实际复活五张，奥卓克希昂在第 545080 行创建。
- Chromium 悬停对手手牌实体 207，显示一张凯洛斯的蛋。点击已使用的灵质 415，分别显示 6 张当次实际召唤和 6 张可复活随从。11 月 12 日 09:02 的 Windows 调试版已构建。复制出的新灵质缺少足够的公开绑定样本。狂野、竞技场和炉石窗口现场仍待验收。

- 729 个登记卡号中，有 384 个在 345 条共用规则之外。其中 139 个已有生成规则、9 个已有固定牌号入口、2 个有专用路径、58 个只有静态关系、176 个暂未找到规则或静态关系。这里沿用初次逐卡索引的证据列，具体入口和展示仍需逐个确认。
- 对手隐藏手牌新增八个卡号。剽窃 `AT_033`、`WON_071` 和孢子致幻 `UNG_856` 按入手时对方的当前职业。闪狐 `GIL_827`、奈法利安 `BRM_030`、幽暗城商贩 `OG_330`、`CORE_OG_330`、`WON_317` 的开局与当前职业一致时展开，奈法利安只列法术。Firestone 516073、524662、531486 三个模块优先用开局职业。两种职业已发生变化时缺实战证据，HearthMate 保持候选未知。晚到的 `DISPLAYED_CREATOR` 必须和入手时的结算实体相同；后续英雄更替不改旧手牌。
- 直接运行 Firestone 八个卡号的 `dynamicPool` 与 `guessInfo`。用同一职业、赛制和空牌表比较，除孢子致幻外的七个卡号在四种模式的同名候选集合一致。狂野中 Firestone 还列同名的不同系列版本。孢子致幻的 Firestone 筛选还允许中立，256589 的 1,116 次归档观测只见两次可收藏纯中立牌，分别是风潮浪客和了不起的杰弗里斯。归档缺施法者、赛制和结算实体，先沿用现有卡文口径，只列指定职业。
- 用 11 月 11 日真实开局日志和注入的后续事件，经过生产解析器核对标准、狂野、普通及地下竞技场的隐藏手牌详情。验证了晚到来源、换职业前后的不同候选、拒绝同名错误实体和奈法利安的法术限制。这批卡仍缺实盘生成样本。莉莉安·沃斯须辨认原地替换的手牌，学术剽窃须从洗入追到抽出，搜索 `GIL_696` 须分辨回响副本与随机生成牌。

### 学术剽窃洗入、抽回与公开结果

- 11 月 1 日归档 `Hearthstone_2026_11_01_11_38_16/Power.log` 第 274815、316177、435893 行开始三次学术剽窃。每次创建十张牌库实体，逐张收到指向同一结算实体的 `DISPLAYED_CREATOR`。在相邻的 SETASIDE 实体上没有这一牌库来源。Firestone 77220–77282 的通用事件更新牌库实体的创建者与实体号。安装包里只找到学术剽窃及附魔的卡号登记，未找到专用候选回调。[学术剽窃官方卡面](https://hearthstone.blizzard.com/en-us/cards/48040-academic-espionage/)
- HearthMate 在原结算块记录同控制者的新牌库实体，公开创建者指向同次出牌才确认。抽回时要求同一实体、同控制者和未变形。手牌悬停给出生成时的 1 费及原职业候选。对手的已使用行可打开当次候选和后来公开的入手或入墓结果。生成时的费用提示与入手后的实时费用分开。
- 上述三次出牌均为本机玩家的狂野天梯归档。对手记牌器用同一批事件反向投影，三次候选分别为 446、439、445 张。6 张公开入手和 2 张从牌库公开进入墓地的牌均命中当次候选和结果区。首次实体 173 的实际身份为 `JAIL_202`。将这张的身份从输入中隐藏后，来源仍为学术剽窃，候选仍为 446 张。注入当前英雄换职业后，实时参考池变化，旧出牌与旧手牌保留当时的候选。11 月 12 日 10:23 Windows 调试版已构建。
- 12 月 3 日复查同一份 `255790` 狂野归档的真实对手视角。两局中，牧师对盗贼实际用实体 120、79、70 三次施放学术剽窃，每次洗入十张。实体 155、157 之后从牌库暗抽，日志的创建者分别在 42363、42375 行指回第一次施放。用 `258741` 双语生产入口原样回放，两张仍显示暗牌，入手记为抽取，来源为学术剽窃，生成费用为 1，各有 439 张同卡号的盗贼候选。实体 155 打出后揭示为跟随足迹 `CAP_002`，出现在第一次施放的结果中。两个构建的来源、附魔和产物牌面字段一致。现版逐局原件、回溯与游戏同屏继续待验。 [原始行号、版本字段及双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-opposing-class-372/espionage-observations.json)

### 旅社谍战的洗入牌与立即抽牌

- `WORK_004` 在 34.6 新增立即抽一张洗入牌。Firestone 514343–514356 将它登记为公开检索来源，候选用 2569–2574 的其他职业判断，费用为 1。HearthMate 复用逐实体洗入追踪，记录同次效果生成的牌和洗入时的施法者职业。立即抽出的牌有同一个创建者和抽牌来源。后来被其他效果抽到时分别保留两个来源。 [暴雪 34.6 改动](https://hearthstone.blizzard.com/en-us/news/24242740)
- 11 月 1 日两份狂野天梯归档共六次打出，均为本机玩家。每次确认十张洗入实体及一次当块抽取。用原日志反向投影给对手记牌器，六张立即入手与六张后来公开入手均标记为生成时 1 费。第 89726、89793 行，奔雷骏马从牌库召出流水档案管理员和秃鹫信使。14 张公开产物都归入原出牌的已揭示结果，并按卡名命中两端狂野潜行者候选。第一局第 23405 行公开的实体 213 在定向回放中隐藏身份及费用后，仍显示 3,905 张生成候选和生成时 1 费。换英雄职业后旧候选保留，注入冲突创建者后该手牌的候选和生成费用提示退出。
- 直接执行 Firestone 原函数，潜行者在标准、狂野、普通竞技场、地下竞技场四种历史离线基线的同名候选与 HearthMate 分别一致，数量为 908、3,905、783、783。11 职业共 44 组，标准 11 组一致，其他三种模式各有 10 组的唯一差异是非潜行者视角下旅社谍战本身。当时的 HearthMate 候选保留了自身，12 月 2 日复核按暴雪随机生成规则登记修正。来源不明的牌继续保持未知，已公开的牌可见完整身份。11 月 12 日 10:37 Windows 调试版已构建。真实对手暗抽、现场同屏与当季竞技场行为待验收。 [自身候选规则](#自身候选规则的官方依据)

### 宇宙具象的洗入与对手暗抽

- `JAIL_892` 造成 2 点伤害，随机将一张恶魔猎手法术洗入己方牌库，流放时重复一次。Firestone 517581–517595 的两个候选入口均指定恶魔猎手法术，使用通用赛制与起始牌表筛选。候选职业取卡牌效果，施法者可以是其他职业。
- 11 月 1 日归档 `Hearthstone_2026_11_01_15_36_15/Power.log` 的两局均为构建 255790、标准天梯。对手牧师在第 566062 和 629888 行分别打出实体 168 与 217。四张新实体在第 566147、566178、629974、630005 行进入牌库，随后每张都有相符的公开创建者和洗牌事件。
- 实体 171、222、221 在第 588887、631956、640208 行暗抽。生产回放保留「宇宙具象」作为生成来源，实体 221 另记录 `JAIL_430` 为抽牌来源。三张在第 589149、632191、660438 行分别公开为命源、眼棱和涣漫洪流，出牌结算后进入各自的已使用详情。
- 两局均在开局把对方牌库复制成暗牌，后来在第 556356 和 612901 行公开了复制牌「天空之墙哨兵」。直接执行 Firestone 的两个候选函数：牧师无牌表基线为 28 张，传入这张已确认的兆示牌后为 29 张，多出的牌是邪能灌魔。29 个卡号与 HearthMate 的三张暗抽候选、两次出牌详情完全一致。
- 已纳入 09:47:42 Windows 调试版并确认主窗口启动。SHA-256 为 `83B6A85DB15061D8B27248B2E0016C7C7AEEC560468E4226C9746C79B13E789B`。尚需非流放只洗一张、狂野、竞技场和游戏内同屏样本。

## 起始牌库条件与固定减费

- 逐卡对照现已纳入起始牌库条件。对 Firestone 19.3.2 直接执行解包中 2309–2331、2630–2735 的五个相关筛选函数，HearthMate 使用生产 `StartDeckTables::open / admits`。起始牌库未知和已知但无同组牌这两种场景下，11 个职业在可收藏 ID 层面的排除集均一致。已知牌表场景用无同组机制的 `CS2_231`。对应候选同名集合相同数是标准 **286/345**、狂野 **237/345**、竞技场内置基线 **305/345**。相较未加入该条件的对照，狂野的预言师 `JAIL_912` 差集归零。输出为 `shared-rule-format-comparison-unknown.tsv`、`shared-rule-format-comparison-known_no_group.tsv` 和同名 JSON。
- 同一对照补测了七个已知牌表场景。克苏恩 `OG_162`、迦拉克隆 `DRG_099`、灌注 `EDR_226`、兆示 `CATA_153`、异虫 `SC_000`、星灵 `SC_750`、人族 `SC_400` 分别单独入表。七个场景加无牌表、无同组牌，共 9 × 11 个组合，可收藏卡号排除集全部一致。这里只核对同组条件，赛制合法性在外层判断。
- 无完整牌表时，HearthMate 会使用该侧已公开出牌的起始牌实体作为放行证据。已有导入牌表时按牌表。未观察到的组仍走职业回退。生产解析器定向回放确认，对手打出生成的 `OG_162` 时不会放开克苏恩组，打出开局位于对手牌库的同名实体后才加入 `OG_162`、`OG_280`，我方候选和迦拉克隆组均不受影响。六份本机日志中扫描到 546 次兆示组和 62 次灌注组公开出牌，暂无克苏恩组公开出牌可作真机样本。
- 克苏恩的子嗣 `BE_014` 仍影响标准的 12 条差集。Firestone 卡库没有给它 `CTHUN` 标签，HearthMate 按 Q25 的 `DONT_PICK_FROM_SUBSETS` 排除。11 月 1 日日志 107533–107550 记录 `CREATOR_DBID=115323` 的黑暗之赐选项，107780 将该实体列为选项。同份日志有 7 个黑暗之赐创建的 `BE_014` 隔离区实体。另有交错命运从牌库复制及灵质复活的样本。该证据尚不能扩展到普通随机随从池。对照牌表机制限制与全局禁配的口径见 [31.0 补丁说明](https://hearthstone.blizzard.com/en-us/news/24149389/31-0-patch-notes)。
- 固定生成减费新增 16 个规则卡号。减 1 为 `GIL_836`（含 Core）、`LOE_006`、`WON_056`。减 2 为 `AV_710`、`EDR_270`、`END_015`、`JAIL_328`、`JAIL_407`、`JAIL_458t4`、`MEND_045`、`RLK_215`、`TTN_716`。减 3 为 `GDB_862`、`GVG_003`、`TIME_000`、`TTN_076t`。入手时没有直接来源时，晚到的 `CREATOR` 或 `DISPLAYED_CREATOR` 必须与原结算实体吻合。同卡号的另一张来源无法确认这张牌的减费。
- 11 月 1 日日志 219687、219704、219733 确认炽焰祈咒所选实体 227 由 3 费降到 2 费。11 月 5 日日志 442242–442298 确认小朋友实体 82 生成 `END_013` 实体 273，3 费降到 1 费。前者的选择、后者的创建及费用事实来自真实日志。对手隐藏手牌的来源匹配和 1/2/3 档角标由定向用例验证。丰裕之角另有公开创建者日志，当前已按卡文接固定减费。临时减费、下一张同类牌、只减我方获得的牌、种族或快枪条件、动态减费仍需对应的局内事实。
- 18.0.1 公告确认普通随机生成和发现的自身排除，并单独确认暗影视界从已有牌库取牌的例外。跨系列发现、已有记录的单牌限制、随机召唤与变形各按对应证据查验。 [自身候选规则](#自身候选规则的官方依据)

## 实际悬停入口、法术伤害与复刻牌

- 始生研习 `SCH_270` 发现法术伤害随从。CardDefs 256589 的三份记录仅以 `ReferencedTag` 标注 `SPELLPOWER`，原快照的 `mechanics` 漏了达拉然铁骑士 `AT_006` / `WON_029` 和欧洛尼乌斯 `TOY_807`。三份卡面均自带法术伤害 +1。Firestone 525692–525704 使用该机制筛选，256589 归档中 `WON_029` 和 `TOY_807` 分别有 67 和 2 次发现观测。按精确卡号和 DBF ID 补入版控卡库。给予其他对象法术伤害、召唤带法术伤害的衍生物和有条件才获得法术伤害的牌不从引用标签并入。
- 西芙 `TTN_071` 在 CardDefs 256589 中只有 `SPELLPOWER` 引用，258741 改为静态 `SPELLPOWER=1`。当前中英文卡库据此在狂野法师与两种竞技场法师的始生研习候选中列出这张牌。Firestone 19.5.8 的旧筛选仍显式排除西芙，标记为 256589 的实战聚合也没有发现记录。27.4.3 官方公告确认下一张随从的减费可作用于西芙。保留随包标签给出的候选，37.2 的实战发现仍待同次选项核对。 [旧版卡表](https://github.com/HearthSim/hsdata/tree/31b034c26f24b8a66ece845ffd03c1ca397b9a02) · [37.2 卡表](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef) · [暴雪 27.4.3 公告](https://us.forums.blizzard.com/en/hearthstone/t/2743-patch-notes/114241)
- 暗金教信使 `CFM_649` / `WON_130`、污手街情报员 `CFM_321` / `WON_331`、玉莲帮密探 `CFM_852` / `WON_332` 的六个精确身份按现版牌面、身材和职业确认是原版与复刻。旧候选中三个 `WON_` 来源均能发现原版。六个来源现在按精确编号双向排除，仍可发现符合各自三职业条件的其他牌。256589 归档在这三对的两个方向均没有互相发现的观测。[暴雪 28.0 补丁说明](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes)
- 345 条静态同名集合中，狂野一致数由 237 条增至 241 条，标准 286 条、竞技场基线 305 条。无牌表、已知无同组牌两组输入均得到相同计数。生产悬停入口确认狂野法师的始生研习能列出达拉然铁骑士，德鲁伊视角能列出欧洛尼乌斯。三个复刻配对的六个来源都在狂野 11 职业下排除两种版本。
- 用 256589 卡库对 345 条规则各取 11 个生成方职业，直接调用生产 `Tracker::dynamic_related_for` 的我方入口，分别测标准、狂野、普通竞技场和地下竞技场，共 15,180 个组合。没有注入牌表、实体结算或线上竞技场配置。
- 标准 14 条、狂野 10 条、两种竞技场各 17 条的 HearthMate 悬停入口与 HearthMate 静态筛选有差异。两种竞技场在无线上配置的基线中返回相同候选。蔽影密探缺结算职业时四种模式均返回无候选。寻物解谜等受空池职业回退影响。烟雾弹的三种机制分支各自应用 Q25 的具名机制豁免，分支汇总时能包含克苏恩的子嗣、下水道之王，后者仅在适用赛制和职业下出现。静态比较把三支放在同一条筛选里，因此少算了这些候选。

### 匣中古神按施放时牌库筛选法术

37.2.0.258741 原始 `CardDefs` 中英文卡文均说明，匣中古神 `TOY_372` 随机施放五个法术，牌库没有随从时只选 5 费及以上。34.6 将匣中古神本身从 8 费调为 7 费。受控详情复现了确认无随从后仍列入 4 费法术的错误。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/103270-yogg-in-the-box) · [34.6 更新](https://hearthstone.blizzard.com/en-gb/news/24242740/34-6-patch-notes) · [258741 双语卡文与校验值](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/card-text-258741.json) · [修正前回执](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/before.log)

详情现在用已公开且张数相符的在库实体或可信的剩余牌库模型判断条件。确认无随从时应用 5 费下限，已知有随从或仍有未知牌时列出该赛制的完整可能法术。对手已用牌显示当次手动施放时的候选，下一次施放重新判断。定向回放覆盖同一个施放块内洗入随从，以及第二次施放后随从离库。固定 258741 中英文卡库，用双方、四种模式和五种牌库状态复跑 80 项，逐项核对候选卡号。标准为 422 / 86，狂野 1801 / 363，普通和地下竞技场各 388 / 62，分别为完整候选和 5 费及以上候选。 [同块洗入回放](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/after-in-cast-shuffle.log) · [双语生产候选](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/production-matrix-deck-minions.json)

两张牌的牌库条件合并复验后，核心与金标全量 1,675 项通过，5 项沿用原忽略。核心层严格 Clippy 通过。 [全量开发验证](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/core-golden-deck-minions.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/core-clippy-deck-minions.log)

实战取证保留构建边界。195635 的公开回放只看到 8 费匣中古神作为发现选项。11 月 23 日近版公开狂野牌表确认收录 7 费匣中古神，抽样的影片画面尚无法确认它同次施放及当时的完整牌库。 [近版玩家牌表](https://www.hearthpwn.com/decks/1466741-time-warp-and-mastermind-yogg-saron) · [原片来源与版本时间](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/msQkqMjoriQ/metadata.json)

### 埃匹希斯冲击的召唤条件

258741 的埃匹希斯冲击 `BT_291` 造成 5 点伤害，牌库没有随从时再随机召唤一名 5 费随从。复现时，详情在我方已知剩余牌库中仍有随从的情况下列出了召唤候选。详情现只在牌库可能无随从时展示候选。之后抽走最后一张随从时，当前候选恢复，对手已用牌继续按施放时的牌库条件显示。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/57217-apexis-blast) · [258741 双语卡文](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/apexis-card-text-258741.json) · [修正前回执](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/apexis-before.log)

双语生产入口按双方、四种模式和五种牌库状态复跑 80 项，标准、狂野、普通和地下竞技场的 5 费随从池分别为 92、512、79 和 79 张。双语卡号集合一致。动态详情 62 项全部通过，包含对手已用牌在随从离库后的回归。 [双语卡池](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/production-matrix-deck-minions.json) · [动态详情回归](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-box/current-deck-after.log)

### 37.2 始生研习与西芙

- 258741 的 CardDefs 为西芙 `TTN_071`（DBF 96875）设静态 `SPELLPOWER=1`，没有 `DONT_PICK_FROM_SUBSETS`。始生研习 `SCH_270`（DBF 59213）是法师、萨满的奥术法术，牌面有发现与下一张法伤随从减费两个效果。Firestone 19.5.8 的 `primordial-studies.ts` 在生成候选和来源猜测的共用谓词中专门排除西芙。27.4.3 的官方热修只给出了西芙能接收研习减费的证据。 [始生研习牌面](https://hearthstone.blizzard.com/en-gb/cards/59213-primordial-studies/) · [西芙牌面](https://hearthstone.blizzard.com/en-us/cards/96875-sif/) · [258741 卡表](https://github.com/HearthSim/hsdata/commit/79371753e30aaeddf9d8bc33303813144bfc49ef) · [27.4.3 热修](https://us.forums.blizzard.com/en/hearthstone/t/2743-patch-notes/114241)
- 12 月 2 日 13:05 的两份公开汇总都标构筑和竞技场为 `256589`，`countedThrough` 原值为 `2026-12-02 03:05:59`。构筑的 `SCH_270` 行为 17,661 局、37 个不同出选卡号，竞技场为 9,714 局、5 个不同出选卡号。两份的 `offered` 和 `picked` 字段都没有 `TTN_071`。竞技场的电击学徒和时光之末的阴影只能来自包含萨满的职业池，汇总未给逐局构建、施法方或普通与地下标识。 [构筑汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [竞技场汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)
- 14:06 复查时，统计已滚动至 13:06，标记仍为 `256589`。始生研习增加到构筑 17,688 局、竞技场 9,729 局。两边都能从其他来源统计到西芙，始生研习的出选和实选仍为零。37.2 法师场次继续按单局取证。 [本次汇总回执](../target/coordination/overlay-removal/258741/arena-current/dec2-1405-discover-poll.json)
- 晚间两份汇总的 `countedThrough` 更新为 `2026-12-02 12:06:36`，构筑与竞技场的构建标记仍为 `256589`。始生研习增至构筑 17,809 局、竞技场 9,807 局，出选和实选都未录到西芙。37.2 的法师三选一继续以能确认版本的单局为准。 [晚间汇总回执](../target/codex-firestone-continuation/actual-evidence/dec2-2107-alignment/discover-receipt.json)
- 北京时间 23:24 更新，始生研习增至构筑 17,864 局、竞技场 9,846 局，两边仍没有西芙的出选或实选记录。两份汇总仍标 `256589`，`countedThrough` 原始值分别为 `2026-12-02 14:06:56` 和 `2026-12-02 15:06:48`。37.2 候选继续按 258741 卡表，实盘待同组三选一确认。 [23:24 汇总回执](../target/codex-firestone-continuation/actual-evidence/dec2-late-sif/discover-receipt.json)
- 12 月 3 日 00:24 的两次条件请求都返回 `304`。合计 27,710 局仍出自标为 `256589` 的两份汇总。00:06 的现版矩阵复核中，相关差异仅是狂野、普通及地下竞技场法师分别多一张西芙。258741 中英文生产库都能读取其法伤机制。三组选项仍需能确认现版与赛制的原局。 [条件请求和构建标记](../target/codex-firestone-continuation/actual-evidence/dec3-residual-audit/public-refresh.json) · [三组逐卡差集](../target/codex-firestone-continuation/actual-evidence/dec3-residual-audit/midnight-residual-audit.json)
- 以法师视角查询中英文生产候选，标准 4 张且无西芙，狂野 36 张且含西芙。两种竞技场各 4 张，分别是血法师萨尔诺斯 `CORE_EX1_012`、坑道地卜师 `CATA_EVENT_401`、艾杰斯亚导师 `TIME_856` 和西芙。现行竞技场七系列含泰坦诸神，通灵学园的研习本体不在固定选秀系列。实际取证可从操控时间 `TIME_857` 入手，生产查询在四种模式的法师视角均从 52 张过去奥术法术中列出始生研习。相同输入的规则边界测试通过。 [赛季系列](https://news.blizzard.com/en-us/article/24301454/37-0-patch-notes#arena-updates) · [37.2 竞技场调整](https://hearthstone.blizzard.com/en-us/news/24315645/patch-372-is-now-live-battlegrounds-season-15-new-event-and-more) · [操控时间牌面](https://hearthstone.blizzard.com/en-us/cards/119633-alter-time/)
- 2025 年 1 月 3 日（北京时间）上传的狂野法师对牧师录像中，第 5 回合 2:23 打出始生研习，2:25 完整展示血法师萨尔诺斯、大法师和被污染的狂热者。2:27.5 选中的萨尔诺斯以 1 费入手，2:29 支付 1 费打出，3:20 另从牌库抽出一张 2 费萨尔诺斯。西芙在录像的牌库栏内，该次三选一未出现。按可见事件重建后，258741 中英文生产候选均含三个实见牌名，实际选项顺序、来源、选中牌 1 费及原牌库副本 2 费均通过。重建的实体号、代表印次与日志标签用于复跑，录像未给出精确客户端构建号。 [法术与完整选项](https://www.youtube.com/watch?v=dgp9AvD_DVg&t=143s) · [选中与 1 费打出](https://www.youtube.com/watch?v=dgp9AvD_DVg&t=147s) · [另抽到的 2 费同名牌](https://www.youtube.com/watch?v=dgp9AvD_DVg&t=200s) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-primal-studies/historical-wild/production.log)
- 11 月 27 日的地下竞技场录像在法师第一回合已于起始牌库一栏显示西芙。两份 2024 年普通竞技场 XML 的四次研习选择分别由萨满和牧师结算，部分选项保持未知。12 月 2 日的取证检查了古尔丹和 wtybill 各一轮法师录像的可读起始牌表及局内发现片段，尚未定位到一组能绑定到始生研习的实际选项。保留当前候选，待补一份可定位 258741、法师、研习出牌与同组三选一的原局。回执在 `target/codex-firestone-continuation/actual-evidence/dec2-primal-studies/` 中的 `discover-receipt.json`、`production-*.tsv` 与 `route-*.tsv`。 [旧版起始牌表](https://www.bilibili.com/video/BV1XY1szdEqp/?t=36) · [萨满原局](https://hsreplay.net/replay/C9hZSEyPhNMUF9pjjhHstk) · [牧师原局](https://hsreplay.net/replay/R98ygbjoR6ZhxQbJgWYhQY) · [古尔丹牌表](https://www.bilibili.com/video/BV16D1rzEEij/?p=2&t=2280) · [wtybill 对局](https://www.bilibili.com/video/BV1ZC1vzfES1/?p=4&t=35)
- 12 月 3 日复核精确印次。`TTN_071`（DBF 96875）是 6 费随从西芙，258741 CardDefs 的数字标签 `192` 为 1。`TTN_476`（DBF 98111）是 1 费法术魔法新发现。以 `SCH_270` 的生产入口按 11 职业和四模式各语言复跑 44 组，西芙只在狂野、普通与地下竞技场的法师候选中出现。标准法师 4 张，狂野 36 张，普通与地下各 4 张。00:32 的两份公开发现汇总仍标 `256589`。 [精确卡号与法伤标签](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/carddefs-exact-ids.json) · [双语生产候选](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/current-candidate-receipt.json) · [条件请求回执](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/public-index.json)
- 01:09 复核四份原始 CardDefs。`255026`、`255790` 和紧邻的 `256589` 都没有西芙的静态法伤标签，`258741` 才有 `192=1`。四份牌文保留按已施放派系提高法术伤害的说明。Firestone 构筑汇总本次返回 `200`，研习增至 17,948 局，原始 `countedThrough` 为 `2026-12-02 17:06:11`。竞技场汇总返回 `304`，仍为 9,846 局。两份标记为 `256589`，研习均没有西芙出选或实选。现版继续按 258741 的资格列候选，留待同次实际发现验收。 [四构建标签与牌文](../target/codex-firestone-continuation/actual-evidence/dec3-sif-rule/carddefs-four-builds.json) · [公开汇总与回执](../target/codex-firestone-continuation/actual-evidence/dec3-sif-rule/public-receipt.json)

- 12 月 3 日 02:12 复查，两份公开汇总的条件请求均返回 `304`。与前述 01:09 的记录比较，竞技场的 `SCH_270` 增至 9,874 局，构筑仍为 17,948 局。两份当前文件的构建标记均为 `256589`，`countedThrough` 均为 `2026-12-02 17:06:11`，西芙的出选与实选都为 0。现版法师的实际发现格继续待证。 [构建、覆盖时间及精确卡号计数](../target/codex-firestone-continuation/actual-evidence/dec3-normal-run-proof/card-source-refresh.json)
- 03:12 再读暴雪版本表，美服、欧服、国服和韩服均为 `37.2.0.258741`。Firestone 构筑汇总更新到 17,965 局，竞技场文件继续是 9,874 局，两份仍标 `256589`，均未记录 `TTN_071` 出选或实选。狂野及两种竞技场的 37.2 同次出选待原局。 [版本表](https://us.version.battle.net/hsb/versions) · [本次公开查询](../target/codex-firestone-continuation/actual-evidence/dec3-current-mechanics/public-build-refresh.json)

- 12 月 3 日新增一条狂野法师的来路。23:48 用 2 费打出巅峰无限 `ETC_206`，23:50 同组出选禁忌烈焰 `OG_086`、能量之泉 `BT_021` 和操控时间 `TIME_857`。23:55 实选能量之泉，施放前后均剩 5 点法力，24:00 同组可读法术卷积者 `TSC_643`、矿工炎术师 `WW_426` 和小个子扰咒师 `GVG_122`，24:06 可见 2 费法术卷积者入手。狂野由传说天梯及牌表中的寒冰屏障、雷纳索尔王子确认，原片构建待证。相关来源和这六个选项的 256589 与 258741 英文牌文、费用及机制一致。按可见事件重建的 258741 中英文生产回放均读回两组三选一、各自选中实体和 0／2 费入手，实选能量之泉承接下一次发现。狂野、普通和地下的始生研习出选西芙仍待 37.2 原局。04:27 的 Firestone 构筑和竞技场汇总仍标 `256589`，分别有 17,965 和 9,894 局，始生研习出选或实选西芙均为 0。 [巅峰无限三选一](https://www.bilibili.com/video/BV1gC1Bz4EPd/?t=1430) · [实际选中能量之泉](https://www.bilibili.com/video/BV1gC1Bz4EPd/?t=1435) · [下一组三选一](https://www.bilibili.com/video/BV1gC1Bz4EPd/?t=1440) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-studies-372-public/production.json) · [版本逐字段对照](../target/codex-firestone-continuation/actual-evidence/dec3-studies-372-public/version-card-diff.json) · [汇总原始标记](../target/codex-firestone-continuation/actual-evidence/dec3-studies-372-public/public-index.json)

- 12 月 3 日 17:42 再查，四区公开客户端仍是 `37.2.0.258741`。Firestone 构筑、竞技场的研习统计分别增至 18,092、9,957 局，两份的构建标记仍是 `256589`，`countedThrough` 原值均为 `2026-12-03 08:06:17`，西芙仍是零出选、零实选。另核对 2025 年 1 月的狂野法师录像，1:24 已见手中 6 费西芙，牌库跟踪栏仍有两张研习，1:32 的三张牌来自派系跟踪面板。HearthArena 的法师档案同时有两张牌的选秀记录，赛果 6–3。两条历史线索仍缺同次研习的三选一和确切构建。 [公开版本与发现汇总回执](../target/codex-firestone-continuation/actual-evidence/dec3-discover-1742/public-summary.json) · [狂野原片](https://www.youtube.com/watch?v=obFTB69GBIs&t=84s) · [原片帧及哈希](../target/codex-firestone-continuation/actual-evidence/dec3-discover-1742/sif-wild-video.json) · [历史选秀](https://www.heartharena.com/arena-run/495995)

- 12 月 2 日驴鸽的新增长录中，第二段 9:18 的三张牌是开局换牌。24:01 法师从手中打出景区代泊 `VAC_432`，法力从 9 降至 5，24:05 同组出选星界坠雨 `BE_258`、冰冷恶兆 `BE_201` 和始生浮龙 `BE_255`，24:20 可见实选的 4 费星界坠雨入手。同轮的三格败场与 36:00 的六胜奖励确认是地下竞技场。两段所查法师场次的分段录制时间分别从北京时间 10:11:57 和 11:12:22 开始，原片数字构建仍待确认。对这轮筛了 965 张约六秒间隔的分镜，并精读可见组选项，现版研习出选西芙仍待同次画面。 [换牌原片](https://www.bilibili.com/video/BV1vF1kzGE2s/?p=2&t=558) · [父牌与实际选项](https://www.bilibili.com/video/BV1vF1kzGE2s/?p=2&t=1441) · [六胜结算](https://www.bilibili.com/video/BV1vF1kzGE2s/?p=2&t=2160) · [分镜及关键帧回执](../target/codex-firestone-continuation/actual-evidence/dec3-sif-studies-1812/observations.json)
- 2025 年 6 月的禁忌序列文章用游戏收藏与营地检索计算研习概率。另一份公开的 40 张狂野组卡经牌串解码各含一张始生研习 `SCH_270` 和禁忌序列 `TLC_460`，可用于找这类牌表的对局。12 月 3 日 18:13 取回的两份 Firestone 汇总与 17:42 的原文件哈希相同，仍为 `256589`。另筛 04:32:59 后新增或改写的 97 份去重回放格式输入，未见同局同时记录研习与西芙。37.2 的狂野、普通及地下竞技场仍需法师同次施放和完整三选一。 [禁忌序列的计算](https://www.bilibili.com/opus/1078005816007589889) · [公开狂野牌串](https://www.iyingdi.com/tz/post/5654023) · [汇总、牌串及回放索引](../target/codex-firestone-continuation/actual-evidence/dec3-sif-studies-1812/observations.json)

#### 两局原始日志中的研习来路

两个本机留存的 `255790` 标准原局共三次明确把研习列入操控时间 `TIME_857` 的选择。保留原始构建和来源实体，使用 258741 中英文生产入口读回全部选项、实选和入手。操控时间和研习的英语牌文、费用、派系和机制在两个构建一致，西芙在 258741 卡库增加了静态法伤机制标记。 [版本对照](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/upstream-version-card-diff.json) · [原局文件指纹](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/upstream-inputs.json)

| 原局 | 来源实体 | 日志中的三选一 | 实选及入手实体 |
| --- | ---: | --- | --- |
| 第一局 8225 行 | 116 | 星空祈愿 `TOY_877`、始生研习 `SCH_270`、星云 `GDB_479` | 星空祈愿 124 |
| 第二局 12751 行 | 151 | 始生研习 `SCH_270`、衰变飞弹 `SCH_235`、星云 `GDB_479` | 衰变飞弹 156 |
| 第二局 13034 行 | 151 | 始生研习 `SCH_270`、衰变飞弹 `SCH_235`、星空祈愿 `TOY_877` | 衰变飞弹 160 |

按文件指纹去重扫描了 472 份原始与归档输入，并用前一份录像重建检验选项提取。命中精确卡号的文件中仍缺 258741 原局的研习三选一。三项差异继续等狂野、普通和地下竞技场的法师实际施放，需把同一次研习的来源实体和三张公开选项连起来。 [原始选择复跑](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/upstream-production.json) · [原始日志扫描](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/raw-option-receipt.json)

#### 操控时间的连续发现

Redbeard 在 12 月 2 日的公开录像中，于同一轮地下竞技场的第一、二、四局用法师打出操控时间 `TIME_857`。第四局结算直接发放 12 点活动进度，接着显示「亚煞极觉醒」任务 654/750，活动页面标题为「亚煞极之战」。官方公告确认这项活动随 37.2 上线。同期暴雪版本表的美国、欧洲、国服和韩国行均为 `37.2.0.258741`。录像无原始日志或数值构建号。以下选项按画面从左到右排列。 [第一局施放前](https://www.twitch.tv/videos/2946874268?t=1h34m47s) · [第二局施放前](https://www.twitch.tv/videos/2946874268?t=1h50m46s) · [第四局活动进度](https://www.twitch.tv/videos/2946874268?t=2h27m0s) · [活动页](https://www.twitch.tv/videos/2946874268?t=2h28m20s) · [37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24315645) · [版本表与画面回执](../target/codex-firestone-continuation/actual-evidence/dec2-258741-replay-index/redbeard-37-2-receipt.json)

| 局次 | 实际选项 | 实选及实际入手费用 |
| --- | --- | --- |
| 第一局第一组 | 群体变形 `AV_218`、考前刷夜 `SCH_353`、观星 `WW_425` | 群体变形 7→5 [1:34:49](https://www.twitch.tv/videos/2946874268?t=1h34m49s) |
| 第一局第二组 | 魔术戏法 `DAL_608`、奥术光辉 `AV_116`、咒术师的召唤 `DAL_177` | 咒术师的召唤 3→1 [1:34:56](https://www.twitch.tv/videos/2946874268?t=1h34m56s) |
| 第二局第一组 | 奥术防御者 `RLK_544`、星界裂隙 `BOT_101`、灯光表演 `ETC_528` | 灯光表演 3→1 [1:50:50](https://www.twitch.tv/videos/2946874268?t=1h50m50s) |
| 第二局第二组 | 惊奇套牌 `LOOT_106`、法术共鸣 `UNG_024`、咒术师的召唤 `DAL_177` | 咒术师的召唤 3→1 [1:50:54](https://www.twitch.tv/videos/2946874268?t=1h50m54s) |
| 第四局第一组 | 奥术防御者 `RLK_544`、惊奇套牌 `LOOT_106`、不稳定的传送门 `GVG_003` | 不稳定的传送门 2→0 [2:20:40](https://www.twitch.tv/videos/2946874268?t=2h20m40s) |
| 第四局第二组 | 创世之力 `DAL_578`、衰变飞弹 `SCH_235`、唤醒 `BT_006` | 衰变飞弹 1→0 [2:20:48](https://www.twitch.tv/videos/2946874268?t=2h20m48s) |

第四局 2:20:55 将 0 费传送门从手牌打出，法力保持 5/9。2:21:00 随机生成的萨满随从电击学徒 `CS3_007` 已在同侧手牌中，费用为 0。以 258741 重建画面序列，生产入口在中英文均把该随从列入传送门候选，并把入手归给实际施放传送门的实体。六组三选一双语共十二组读回，确认各组的独立结束、选项顺序和实选费用，包括两次 0 费。 [传送门出牌](https://www.twitch.tv/videos/2946874268?t=2h20m55s) · [电击学徒入手](https://www.twitch.tv/videos/2946874268?t=2h21m0s) · [双语生产复跑](../target/codex-firestone-continuation/actual-evidence/dec2-258741-replay-index/alter-time-production.log)

用同一回放查询卡牌详情时，发现生成候选和当次三选一缺少生成后减 2 费的提示。已把操控时间接入固定生成减费规则，并在按实体确认的当前选择中使用同一个数值。详情保留选项的原始费用，实际入手仍读取游戏费用。对手手牌在来源确认后只应用一次减费，缺来源的同块暗牌仍保持未知。双语生产复跑核对十二组完整选项、每组之外的 52 张参考候选及两次 0 费实选。四种模式的选项回归和三个相关测试套件共 105 项通过。全量 `hm-core` 与 `hm-golden` 共 1,619 项通过、5 项按原标记忽略。 [费用规则](../crates/hm-core/src/card_id.rs) · [实际选项的详情](../crates/hm-core/src/tracker/card_details/dynamic.rs) · [修正前回执](../target/codex-firestone-continuation/actual-evidence/dec2-seal-arcane-route/alter-time-detail-before.log) · [双语修正后回放](../target/codex-firestone-continuation/actual-evidence/dec2-seal-arcane-route/alter-time-detail-after.log) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec2-seal-arcane-route/alter-time-regression.log) · [全量测试](../target/codex-firestone-continuation/actual-evidence/dec2-seal-arcane-route/alter-time-core-golden.log)

258741 的法师操控时间候选仍为 52 张，包含录像的 15 个不同选项及始生研习。六组原片均未见始生研习。与 256589 相比，操控时间、始生研习及 15 张选项的已比较字段一致，西芙在 258741 才有静态法伤值。始生研习在现版实际出选西芙仍需同局证据。 [来源和西芙的卡表对照](../target/codex-firestone-continuation/actual-evidence/dec2-paladin-first-corrupted/frame-version-cards.json) · [15 张选项的对照回执](../target/codex-firestone-continuation/actual-evidence/dec2-258741-replay-index/redbeard-37-2-receipt.json)

#### 更换英雄后的历史发现候选

对手打出操控时间 `TIME_857` 或始生研习 `SCH_270` 后，已用牌详情曾按后来更换的英雄职业重算。现记录牌打出时的英雄职业，已用行按当次职业取候选，新抽到的同名牌和下一次出牌按新的结算职业处理。已有公开三选一仍由原局选项决定。

`258741` 中英文、标准／狂野／普通和地下竞技场验证了 32 组。操控时间由圣骑士空池回退时列 52 张法师过去奥术牌，含惊奇套牌 `LOOT_106`。换成潜行者后，下一张只列幻觉药水 `SCH_352`，第一次施放仍列 52 张。法师打出的研习在狂野有 36 张，普通和地下各 4 张，包含西芙；改为牧师后，新副本不含西芙，旧行仍保留法师候选。标准法师候选不含西芙。奥术锁匠和寻物解谜的换英雄对照均保持既有结果。6 月 3 日的标准玩家自述也分别点名了圣骑士的惊奇套牌和潜行者的幻觉药水，原始构建和完整选项未知。 [修前与修后矩阵](../target/codex-firestone-continuation/actual-evidence/dec3-discover-fallback-current/observations.json) · [玩家记录](https://www.reddit.com/r/hearthstone/comments/1tvoxb6/)

本次读回暴雪美服、欧服、国服、韩服均为 `37.2.0.258741`。Firestone 构筑和竞技场发现文件的构建字段仍是 `256589`，始生研习样本分别增至 18,051 局和 9,919 局，依然没有西芙出选或实选。构筑锁匠更新到 648 局，缺逐局职业。狂野及两种竞技场的 37.2 西芙实际出选、锁匠的六组现版回退仍待同次原局。 [暴雪版本表](https://us.version.battle.net/hsb/versions) · [Firestone 文件与精确卡号统计](../target/codex-firestone-continuation/actual-evidence/dec3-discover-fallback-current/public-summary.json)

## Firestone 悬停入口和职业回退实算

- 直接执行安装包 2432–2511 的 `filterCards`、候选卡实际谓词、五组起始牌库条件和 541567–541571 的根卡号查询。候选来自 19.3.2 随档卡库与内置赛制表，保留同根、巨型、全局和竞技场禁配。执行了 345 条规则、11 职业、标准／狂野／普通和地下竞技场四种基线，共 15,180 个组合。Firestone 生成与猜测回调在该输入下返回同一候选。此处记录的是候选筛选层，蔽影密探给 Firestone 注入与英雄一致的结算职业，收集者沙库尔的对照令双方同职业。没有注入真实结算或服务器竞技场配置。
- 初次以两端运行候选比较同名集合时，标准 **285/345**、狂野 **240/345**、普通和地下竞技场基线各 **305/345**。与静态数字的变化来自实际运行了回退和分支，以及 Firestone 用卡库的根卡号匹配版本。具名机制池的禁配修正后，标准为 **289/345**、狂野为 **244/345**，竞技场基线各 **305/345**。按牌浏览见同名 TSV。
- Firestone 回退成功的组合分别为标准 98、狂野 61、普通与地下竞技场各 123。全部 405 个组合的两端同名候选一致。奥术锁匠 `GIL_116` 另有 34 个组合中 Firestone 回退仍空。它的 515126–515140 谓词要求候选包含当前职业，2489–2500 的回退只给候选增加中立标记，所以无奥秘的职业仍无法通过。HearthMate 在这些组合从来源职业补出法师奥秘。256589 归档记录奥术锁匠的法师、潜行者、圣骑士奥秘各 111、27、6 次，六份本机日志缺少可判明非奥秘职业回退的实际结算。
- 仅涉及自身生成的差异为标准 23、狂野 50、两种竞技场各 14 条。仅涉及 Q25 三张 `BE_014`、`DRG_099`、`ETC_080` 为标准 10、狂野 20、竞技场各 10 条。仅涉及巨型为标准 6、狂野 9、竞技场各 0 条。蔽影密探的无结算职业另记 1 条。其余差异合计涉及 25 个不同规则卡号，主要是明确职业、升级费用、巨型与同名的组合差异、以及具名机制池的禁配。玛润 `SC_013` 的 Firestone 直接召唤池仍含巨型老巨鳍 `TSC_962`，按 HearthMate 既定直接召唤规则继续排除。
- 101 个有差集的来源中，57 个出现来源同名牌，25 个出现 Q25 牌号，14 个出现巨型，三列可重叠。逐个剥离这三类实际差集后，17 个来源还有其他差集，表中逐卡列出卡文、已有证据及待核项。该统计以候选牌号为单位，所以与上文整条差异分组的 25 个来源不同。原始按职业差集仍在 `shared-rule-runtime-parity.json`。

### 从收藏池随机生成时排除来源卡

- 18.0.1 官方热修同时规定了发现和普通随机生成排除来源卡。28.0 修复了发现可获得自身其他系列版本的情况。Firestone 2463 行在共用收藏池筛选里按根卡号去掉来源。本批将 51 个相关来源卡号接到相同口径，包含核心版共用规则、子弹上膛与秘法宝典的原版和复刻版。秘制配料的抉择衍生选项按实际来源排除本体，Firestone 的选项入口仍可列出本体。当时另列六个随机召唤和变形来源，37.2 晚间已按暴雪答复修订其中两张随机召唤牌。 [18.0.1 热修](https://us.forums.blizzard.com/en/hearthstone/t/1801-server-hotfix/39314) · [28.0 补丁](https://hearthstone.blizzard.com/en-us/news/24008693/28-0-patch-notes) · [现版召唤规则](#随机召唤的同卡号与回溯形态)
- 用当前生产入口重算 345 × 11 × 4 个组合。针对修正的 51 个卡号，与上次候选记录比较，共移除 1,155 条来源自身或同名版本候选，其他卡号无增减。完整集合按卡名与 Firestone 一致的规则数为标准 **309/345**、狂野 **289/345**、普通与地下竞技场基线各 **319/345**。跨四模式共有 56 个来源仍有差异，6 个仍含来源同名差异，另有 Q25 禁配、巨型及卡牌特例。
- 当前逐卡差集表的 56 个来源中，25 个含 Q25 禁配差异、14 个含巨型、6 个含来源同名。三类候选逐项扣除后，仍有 18 个来源存在其它差异。此处类别有交集，18 条包含已核实的牌面、职业和结算证据差异。较早的 101 条统计只对应修正来源自排前的基线。
- 256589 归档在这 57 个来源中只有光合作用具备记录到的发现选项，三条均无本体。此处候选修正依据官方规则和 Firestone 生产筛选，游戏实盘及竞技场线上池仍待验证。12:15 调试版的相邻规则资源与仓库规则表 SHA-256 相同。

- 当时另复查六个保留自身差异的来源。Firestone 共用筛选均按根卡号排除来源。九份构筑日志只找到擎天雷龙两个实际结果，分别是 `TLC_605` 和 `CATA_206`。后续已按暴雪答复排除擎天雷龙与玛润的自身召唤，阿莱纳希和三张卧底的自身变形继续待证。 [现版召唤规则](#随机召唤的同卡号与回溯形态) · [变形的取证条件](#自身候选规则的官方依据)

### 具名机制池的全局禁配

- Firestone 2415–2419 将下水道之王 `JAIL_831`、奇利亚斯豪华版3000型 `TOY_330`、破碎的巨龙之魂 `CATA_EVENT_110` 列入全局禁配。现版三张牌分别依赖组牌时选违禁野兽、组牌时选模块、开局拆成六张精华。HearthMate 256589 卡库原先只靠三张的 `DONT_PICK_FROM_SUBSETS` 标签，按机制查询时可豁免。现在三张均按 ID 排除。狂野猎人的点名卡号池仍能查到下水道之王，卡库本身保留它的收藏身份。
- 用生产卡库和生成候选入口重算炽焰祈咒 `CORE_GIL_836`、烟雾弹 `FIR_920`、大头目梵妮莎 `JAIL_407`、小朋友 `JAIL_458t4`。四条各取 11 个职业和四种模式，共 176 个组合。标准与狂野各 24 个组合移除了下水道之王，其余候选和两种竞技场基线均未变化。四条的同名候选在四种模式基线均与 Firestone 一致。
- 完整差集使用更新后的运行报告。已构建 Windows 调试版。这批候选用 256589 快照实算，尚无上述来源产生下水道之王的逐实体日志，竞技场为离线基线。

### 克苏恩的子嗣与乐队经理的普通生成资格

- 乐队经理 `ETC_080` 在 `36.0.3.247416` 的 CardDefs 没有 676，`36.2.0.248348` 起查到 `DONT_PICK_FROM_SUBSETS=1`，后续 `249896`、`250339`、`251332` 和 `258741` 都保留。ClayByte 的 25.6 首发答复谈到随机获得乐队经理后如何使用该玩家的剩余备牌，未列出生成来源。36.2 公告未点名说明普通生成的变化。标签变化直接来自客户端快照，仍需现版实战核对服务器行为。 [开发者原答](https://www.reddit.com/r/hearthstone/comments/11rbzgr/comment/jc7z4ld/) · [36.2 公告](https://hearthstone.blizzard.com/en-us/news/24290432) · [卡表版本回执](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/etc-36-series-tag-transition.json)
- 212 份公开回放 XML 共读到 19 组显示 `ETC_080` 的选项，每组都有 `COPIED_FROM_ENTITY_ID`（1565）。来源为造物协议两种形态、洛肯和咒怨之墓。`192896` 标准原局的锻造造物协议实体 71 列出乐队经理实体 154，复制自牌库实体 54。`244584` 狂野原局第 11804–11834 行，咒怨之墓实体 14 将牌库实体 23 复制为乐队经理 296，第 11855–11870 行列出选项、实选并记其入手。公开 XML 中没有 `258741` 对局。 [标准原局](https://hsreplay.net/replay/NKmvbgnL2i45aWeWmZPh7a/) · [狂野原局](https://hsreplay.net/replay/7cJJK2T5mCZdeC3H8CG5TZ/) · [XML 逐实体回执](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/public-choice-audit.json)
- 生产解析器复查 11 份 `Power.log`，读到 200 个开局记录，构建为 `192896` 和 `255790`。按文件、对局、选择包、来源实体和候选实体合并重复事件，两张牌合计 13 组具名选项。乐队经理 3 组都由造物协议从牌库复制。克苏恩的子嗣 `BE_014` 10 组都带复制实体，7 组为萨维斯的黑暗之赐代理，另有纠缠宿命 1 组、黑暗贿赂 2 组。现版卡面给子嗣的起始牌库条件约束战吼，同时客户端给子嗣标记 676。两张牌仍按 Q25 处理普通收藏池。Firestone 聚合里的蛙生、命源、狡诈拷问者和扎罗格的王冠有待对应原局，当前需能从同一选择链核实生成方和具体来源。 [子嗣官方卡面](https://hearthstone.blizzard.com/en-gb/cards/132347-spawn-of-cthun/) · [生产解析回执](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/native-production-choices.json) · [Q25](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除)
- 本轮定向复跑两项通过。数据层校验普通收藏池排除 676，同时核对具名机制与精确卡号的既定豁免。核心层核对造物协议本体和锻造形态返回同一份剩余牌库随从。 [生成池回归](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/q25-pool-test.log) · [牌库候选回归](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/q25-deck-copy-test.log)

### 通用禁配的实盘核查与萨维斯抽牌来源

- 用生产解析器扫描十份标准、狂野和历史地下竞技场日志。三个差集卡号 `BE_014`、`ETC_080`、`DRG_099` 中，前两张有 90 个首次公开区域身份，最后一张无样本。72 个来自起始牌库。其余 18 个可归到萨维斯的牌库发现代理、黑暗贿赂、纠缠宿命、心灵咒术师、观赏鸟类、灵质复活或裂魂者阿扎莉娜的牌库复制。31 个选项事件按对局、来源实体、选择和候选实体去重后是 10 个实际候选，全是克苏恩的子嗣。7 个属于萨维斯，1 个属于纠缠宿命，2 个属于黑暗贿赂。没有观察到从普通收藏池生成这三张的反例，Q25 的普通禁配继续生效。
- Firestone 58926–58953 和 61915 从黑暗之赐代理回溯抽牌来源。HearthMate 现按仍有效的同控制方代理、它的创建者和牌库实体槽位 4–6 三项确认萨维斯。槽位 1–3 存的是卡牌编号，不拿来匹配抽到的实体，也不拿来推断隐藏卡牌身份。找不到唯一合法来源时沿用原有的代理信息。
- 同一批日志中有 81 次萨维斯抽牌，均来自标准，其中 24 次本来就是对手抽牌。11 月 1 日第 360316 行，代理 254 的创建者是萨维斯实体 9，第 360327 行的槽位 6 指向牌库实体 16，第 360544 行该实体仍隐藏身份并入手。生产回放的对手手牌返回「由梦魇之王萨维斯抽到」，身份和生成者字段为空。更换实体槽位或代理创建者的对照都只保留黑暗之赐代理。12:24 Windows 调试版已构建，竞技场和炉石同屏仍待验收。
- 22:01 Windows 调试版在狂野练习局与 Firestone 同屏验证。打出萨维斯后，火羽精灵、典狱官玛维与哀嚎蒸汽三张发现牌在 HearthMate 牌库列表上方。Firestone 在手牌下方提供「发现（3）」分区。发现期间双方各显示牌库 22、手牌 7。选择火羽精灵后，代理候选实体 90 退场，牌库实体 20 入手，两端同步显示牌库 21、手牌 8，且两张火羽精灵分别显示。回放第 6351 行的抽牌事件确认来源是萨维斯。位置与 Firestone 练习模式设置已恢复。竞技场仍待验收。

### 巨型候选与直接召唤结果

- 14 个来源的差集中出现了巨型随从。其中收集者沙库尔的两个版本和龙眠净化者这三处，差异来自职业条件，前两项入手，后一项在牌库内变形。其余 11 项涉及直接召唤或发现后立即召唤。256589 归档中，创世之力有 1,534 条选项记录，玛鲁特与世界之柱碎片分别为 211 和 313 条，产品延期为 331 条，龙火护符为 582 条，这五项都没有巨型。安布拉的故事唯一一条巨型归档是无亡语的熔岩之喉，不符合该卡的牌面条件。保留现有禁配。 [28.0.2 官方修正](https://us.forums.blizzard.com/en/hearthstone/t/2802-patch-notes/116446/1) · [37.0 官方修正](https://hearthstone.blizzard.com/en-gb/news/24301454)
- 用生产解析器扫描十份日志。共用规则的公开选项里有两个巨型，都是蛙生给到的奥拉基尔，风暴之主，两次均入手。九条相关区移动还含入手后的正常打出。当前样本未观察到共用规则从收藏池直接把巨型召唤上场。
- 标准日志第 976154–976164 行，安布拉的故事实体 156 给出三个选项并选择凯恩·血蹄。第 976213 行创建实体 175，归到实体 156 的出牌。第 976241 行的贝恩是实体 175 的亡语结果。读到原出牌块收尾后，详情可分别回查凯恩和贝恩。两者的创建者或控制方不混用。
- 原实现会在同名牌再次打出后清掉较早一次的实际召唤。现在按来源实体和出牌序号保留旧结果，点击该行可同时查看当次实际召唤和较早召唤。在原本由我方打出的安布拉日志上投影对手视角，再注入另一张安布拉召唤孢子尖牙怪，验证两次分别显示孢子尖牙怪与凯恩。更换原凯恩的创建者后，凯恩退出安布拉详情，贝恩仍归凯恩。Chromium 读取 12:38 构建的悬浮层核对了两个卡图区，离线夹具显示费用和卡名。实际重复出牌和同屏待验收。

### 英雄欢迎仪式的巨型禁配和实际召唤

- 暴雪 35.6 明确修复了英雄欢迎仪式 `DINO_424` 能召唤包括希奈丝特拉在内的巨型随从的问题。Firestone 公开构筑汇总标注 `256589`，该来源 17,012 局，仍把克洛玛图斯、沃坎诺斯和希奈丝特拉分别列为出选 336、226、129 次，实选 298、144、110 次。汇总缺逐局构建、触发与召唤的实体链。现行 `258741` 双语四赛制每语言 44 组生产查询均只列符合职业和轮换的非巨型传说随从。 [暴雪 35.6 修复说明](https://news.blizzard.com/en-us/article/24276665/35-6-patch-notes) · [Firestone 构筑汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [逐组候选及汇总回执](../target/codex-firestone-continuation/actual-evidence/dec3-noon-candidate-reconciliation/blizzard-35-6-checks.json)
- 公开原始 `240818` 标准天梯日志里，潜行者的实体 101 给出纳拉雷克斯，龙群先锋 `EDR_844`、奥卓克希昂 `CATA_497`、诺格弗格市长 `CORE_CFM_670`。第 13784 行选中实体 163。第 13804 行另建召唤实体 166，同次附魔指向该实体，攻血由 7/7 设为 10/10，第 13852 行入场。使用 `258741` 中英文卡库复跑原件，棋盘读回 10/10。将原事件投影到对手视角后，出牌块封口时已用详情也只记录这一张 10/10。现版标准潜行者的候选含三个实见卡号。 `258741` 同次实际施放仍待原局。 [公开三选一与实选](https://github.com/AssassinQuin/hs_analysis/blob/227ec6c3da69da55f3c4ebd9059557cd87299ead/tests/fixtures/game5_rogue_vs_warrior_15t.log#L13773) · [公开攻血和入场](https://github.com/AssassinQuin/hs_analysis/blob/227ec6c3da69da55f3c4ebd9059557cd87299ead/tests/fixtures/game5_rogue_vs_warrior_15t.log#L13845) · [双语原件复跑](../target/codex-firestone-continuation/actual-evidence/dec3-noon-candidate-reconciliation/hero-welcome-full-block.jsonl)
- 同一官方公告另修复了淹没的地图发现休眠鱼人与考达拉幼龙的狂野发现。`258741` 双语四赛制每语言另核 132 组。地图在狂野的候选含潜水泥鳞鱼人 `TSC_013`，圣骑士的狂野池也含被禁锢的阳鳃鱼人 `BT_009`。两个印次的虚空幽龙史学家都能在狂野法师池中发现原版 `AT_008`，其预留核心印次 `CORE_AT_008` 由系列规则排除。标准圣骑士的史学家也可发现克洛玛图斯。 [暴雪 35.6 公告](https://news.blizzard.com/en-us/article/24276665/35-6-patch-notes) · [双语候选回执](../target/codex-firestone-continuation/actual-evidence/dec3-noon-candidate-reconciliation/blizzard-35-6-checks.json)

## 发现后直接入手与洗入牌库

- 传奇商贩 `TLC_514` 选一张传说随从入手，另外两张洗入牌库。狂野休闲日志 `Hearthstone_2026_11_09_00_30_57/Power.log` 17105–17125 公开了三个新实体的去向：113 进手、114 和 115 进牌库。三者的 `DISPLAYED_CREATOR` 都指向对手潜行者打出的传奇商贩实体 22，三个牌号仍隐藏。
- 直接入手的牌按入手时已公开的来源卡号、生成方及职业展开。晚到的 `DISPLAYED_CREATOR` 必须和入手时的来源实体吻合。来源后来变身，旧手牌仍沿用入手时的来源卡号。以同一段真实日志为起点注入来源变形，修正前实体 113 的候选从 331 张降为 0，修正后仍为原来的 331 张。
- Firestone 70094–70097、70356–70373 对传奇商贩和跳脸惊吓 `EDR_882` 的洗入余牌隐藏抽牌来源。以同一段日志为起点注入实体 114 抽入手牌及晚到的 `CREATOR`。修正前抽牌行会标记由传奇商贩创建；修正后仍是身份和来源未公开的普通抽牌。两张来源共用这条分流。
- 对照 Firestone 523862–523878 在狂野潜行者的同职业候选：350 个卡号、332 个卡名。HearthMate 给出 331 个卡名，唯一少的卡名是带通用禁配标志的乐队经理精英牛头人酋长 `ETC_080`，沿用 Q25 的裁定。
- 从同一局的完整对局片段 `f7554b1eb217…log.gz` 追到第二次商贩。第 6089 行确认对手潜行者的实体 12 创建暗牌 137，第 6091–6104 行记录另外两张洗入。旧版直到第 7551 行才从手牌实体 137 的打出记录认出德雷阿佳丝。重新逐项核对后，第 5998 行的选择和 6002–6058 行公开的选项已经能确定选入德雷阿佳丝，另外两张是玛瑟里顿和山谷之王穆克拉。两个新牌库实体与这两个名字之间的一一对应仍未知。

### 玛瑟里顿与黑暗之主的候选范围

- 狂野休闲原始 `255790` Power.log 第 6002、6031、6058 行依次公开了玛瑟里顿 `BT_850`、山谷之王穆克拉 `OG_122` 和德雷阿佳丝 `BE_703`，来源是传奇商贩实体 12。第 5998 行实选实体 134。258741 中英文生产回放均读回德雷阿佳丝入手、另两张洗入，并保留两个新牌库实体各自的身份未知。 [中文版回执](../target/codex-firestone-continuation/actual-evidence/dec3-dormant-collectible/merchant-original-zhCN.jsonl) · [英文版回执](../target/codex-firestone-continuation/actual-evidence/dec3-dormant-collectible/merchant-original-enUS.jsonl)
- Firestone 19.5.8 的安装包仍在 `BAN_LIST` 列出两张牌。公开构筑发现汇总的两个构建字段均为 `256589`，`countedThrough` 为 `2026-12-03 02:05:50`。其中 `BT_850` 有 20 个来源、2,939 次出选、974 次实选，`LOOT_526` 有 7 个来源、1,132 次出选、225 次实选。传奇商贩分别出选 36、32 次，实选 21、14 次。两个相邻版本的 CardDefs 都将两牌标为可收藏、4 费、休眠与战吼，没有标志 676。仍待同一 `258741` 原局确认两张牌的实际选取及直接上场边界。 [Firestone 构筑汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [快照与按来源统计](../target/codex-firestone-continuation/actual-evidence/dec3-dormant-collectible/observations.json)
- 新规则把随机召唤、场上随机变形和适用同一限制的发现后召唤，标为 `randomToBoard`。这些池仍排除巨型和上述两张休眠牌，允许其余符合条件且能自行醒来的休眠牌。发现后召唤复制的扎罗格的王冠沿用已有的例外。258741 中英文各 136 组修前修后生产查询，16 组变化均在狂野，新增卡号仅这两张。潜行者的传奇商贩和狗仔队均由 331 增为 333 张。各 56 组召唤和变形查询全部返回候选，均排除这两张及巨型。场上进化的对照按实际 3 费实体查询 4 费变形。两种竞技场和标准的普通收藏池按各自轮换出牌。 [开发者答复](https://www.reddit.com/r/hearthstone/comments/fksv51/comment/fkumbrc/) · [候选差值](../target/codex-firestone-continuation/actual-evidence/dec3-dormant-collectible/matrix-diff.json) · [召唤及变形回执](../target/codex-firestone-continuation/actual-evidence/dec3-dormant-collectible/validation-summary.json)

- 狂野进化和铁炉堡传送门的双方候选均保留会在 6 回合后醒来的 `WW_375`。这给出了休眠标签相同、唤醒条件不同的正例。 [双语结果](../target/codex-firestone-continuation/actual-evidence/dec3-dormant-collectible/validation-summary.json)

### 衍生卡与替代印次的发现候选

- 从 Firestone `256589` 构筑 570 个、竞技场 694 个有统计的来源中，确认 13 个精确卡号在 HearthMate 候选详情缺少规则。两份汇总的 `countedThrough` 均为 `2026-12-03 02:05:50`。按 `258741` 随包中英文卡文和相关标签逐卡定规则，13 张与 `256589` 的对应字段一致。Firestone 汇总用于定位来源，逐局构建号和选项仍须看原始日志。 [构筑汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [竞技场汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [双语卡表及候选差值](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/candidate-validation.json)
- 现在的时光流汇 `TIME_436t1` 列 5 费起的龙，发现后直接上场，排除巨型。橱窗看客微缩 `TOY_652t` 列恶魔，黑暗幻象 `RLK_816t3` 列暗影法术，自然枪弹 `WW_0700p5` 与虚灵跟班 `DAL_741` 列法术，龙族跟班 `DRG_052` 列龙，无人运输机 `BOT_238p4` 列机械，跃动的南瓜 `TOY_829hp` 列亡灵。火焰之赐 `EDR_872A` 列法师法术并排除本体，自然之赐 `EDR_872B` 列德鲁伊法术。乌鸦神像的冲破束缚 `LOE_115a` 列随从，梦醒时分 `LOE_115b` 列法术并排除本体及同名重印。扎罗格的王冠 `LOOT_998j` 先发现传说随从再召唤两张复制，与 `VAC_702t` 候选逐组一致。 [手写规则](../data/rules/genPool.json) · [公开入手来源规则](../data/rules/opponentCreatorPools.json)
- `258741` 标准、狂野、普通和地下竞技场，每种语言按 11 个职业复跑 836 组生产查询，572 组恢复候选，另 264 组原样通过。能入手的 12 张另有每语言 48 组真实解析入口的受控回放，按具体实体关联创建者，且以产物入手时职业为准。对手换英雄后仍读回原候选，暗牌身份维持未知。乌鸦神像详情用本体作入口，分别读回实际出牌的选项分支。微缩橱窗看客在狂野恶魔猎手池里可列另一印次 `TOY_652`。Firestone `256589` 构筑汇总有 6 次该精确组合出选和 0 次实选，`258741` 的同次出选仍待原局。 [中文版回放](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/hidden-final-zhCN.jsonl) · [英文版回放](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/hidden-final-enUS.jsonl)
- `190416` 标准原件有七次黑暗幻象结算。首例中实体 215 在原日志第 7234–7243 行已经以同次来源实体 204 进入手牌，第 7249 行才开始发现，实选 `CORE_EX1_622` 实体 216 在第 7318 行入手。双语回放逐次读回留手和实选；对手的留手实体若仍暗置，只保留已经公开的来源。回归同时覆盖同一发现块内以及发现块结束后才到达的入手信息。 [标准原件回放](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/svalna-original-zhCN.jsonl) · [修前失败](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/retained-unit-before.log) · [修后通过](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/retained-unit-after.log)
- `195635` 分流前的竞技场原件三次跃动的南瓜实选为 `RLK_834`、`RLK_592`、`RLK_720`，双语回放都读回选项、入手与英雄技能来源。另一份 `190416` 标准原件里，雷诺在第 13927 行使用自然枪弹，实体 331 在第 14013 行进入对手手牌，直到第 14033 行才揭示 `ETC_364`。该对手原件缺可确认的选择或入手创建者事件，详情依公开事实处理。两份旧原件用于对照结算结构，当前构建的同次实盘继续待核。 [南瓜原件回放](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/pumpkins-original-zhCN.jsonl) · [自然枪弹原件回放](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/reno-original-zhCN.jsonl)
- Firestone 19.5.8 有 11 个精确卡号的候选回调，中英文各 484 组。与 HearthMate 相同卡号的有 268 组，按牌名有 340 组，另 144 组的逐卡差值保存在回执中。现在的时光流汇四模式 44 组牌名一致。微缩橱窗看客在狂野的 11 组牌名差值均为玛瑟里顿。原版王冠的狂野差值沿用玛瑟里顿、黑暗之主和乐队经理的裁定。自然枪弹和虚灵跟班的额外牌名为围攻城门、奥术封印，沿用现版活动牌的口径。两个乌鸦神像分支没有独立回调供这一轮比较。 [Firestone 四模式逐卡对照](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/firestone-comparison.json) · [休眠牌](#玛瑟里顿与黑暗之主的候选范围) · [活动牌](#首批活动牌在两种竞技场的选秀统计)
- `255790` 标准天梯同一原件中，生命火花的两个自然之赐在第 15618 和 22058 行明确使用 `SubOption=1`。分别公开德鲁伊法术毒蛛噬咬与橡树的召唤、共生术与荒林怪圈，另一个被选入手的实体在各自结算中维持暗牌。第 43210 行火焰之赐使用 `SubOption=0`，从急速冷却、星体平衡、紫罗兰条令中实选星体平衡，第 43293 行入手。对应牌文、费用、职业与类型在 `255790` 与 `258741` 双语一致，三组具名选项均在现版各自分支。Firestone 的自然之赐回调额外按当前英雄职业过滤，标准法师查到空池。按现版卡文与公开选项，HearthMate 同条件保留 44 张德鲁伊法术。 [原局逐行与卡表版本](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/spark-branches.json) · [标准原局回放](../target/codex-firestone-continuation/actual-evidence/dec3-exact-discover-sources/spark-original-zhCN.jsonl)

### 黄金狗头人的手牌替换和费用

- 黄金狗头人 `LOOT_998k`（DBF 45727）和经理马林的 `VAC_702t4`（DBF 114404）都是 3 费衍生随从。Firestone 19.5.8 的两个独立模块在来源详情和暗牌提示中都筛传说随从，按当前赛制的收藏池展开。`208591` 双语卡表只写替换，`209698` 的两个卡号同时新增减 1 费，`258741` 双语沿用该效果。暴雪公告明列经理马林版，原版的版本边界来自两个构建的客户端卡表。 [30.6.2 公告](https://news.blizzard.com/en-us/article/24149104/30-6-2-patch-notes) · [相邻构建双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-evening-candidate-audit/golden-kobold-patch-cards.json) · [候选规则](../data/rules/genPool.json)
- `192896` 竞技场原件的第 11289–11448 行，原版黄金狗头人实体 62 就地替换四个手牌实体 60、48、258、259，结果依次是 `CORE_EX1_002`、`TTN_752`、`CORE_DMF_733`、`CORE_EX1_110`，费用为 4、8、3、6。`210640` 的第 12986–13178 行，经理马林版实体 280 改写 46、37、216，产物 `GDB_455`、`VAC_923`、`WW_417` 的实录费用分别从 5、5、4 降到 4、4、3。现版阿斯卡拉基础费用已变为 4，回放仍保留旧局原读数。 [192896 原局](https://hsreplay.net/replay/m6Uvj8Fj2oszj8BCpr77ti) · [210640 原局](https://hsreplay.net/replay/C9hZSEyPhNMUF9pjjhHstk) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-evening-candidate-audit/golden-kobold-production.jsonl)
- 同次战吼替换按原手牌实体登记。己方读新牌的创建者及实际费用，即使新旧卡号恰好相同。敌方在战吼内保持暗牌，候选上标记传说随从和当版减费。`210640` 原件中三张对手产物后来依次公开打出，双语详情按实体补回 `VAC_923`、`WW_417` 和 `GDB_455`。两张同名产物在受控回放中也分别登记。暴雪 10.0 公告曾修复旧印次偶然将结果亮给对手的问题。`258741` 两种语言、四模式、双方共 32 组生产入口受控回放通过，37.2 两个印次的真实战吼仍待原局。 [暴雪公开说明](https://hearthstone.blizzard.com/en-us/news/21274279) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-evening-candidate-audit/golden-kobold-production.jsonl)
- 两个印次和 11 职业共 88 组每语言。修前全部没有生产候选。修后标准、普通和地下竞技场各 22 组与 Firestone 的来源详情及暗牌候选逐卡号相同。狂野去同名重印后，HearthMate 多 `BT_850` 玛瑟里顿和 `LOOT_526` 黑暗之主，Firestone 多 `ETC_080` 乐队经理。前两张沿用已核的场上随机召唤与手牌候选边界，乐队经理沿用通用禁配裁定，三张仍需这两个来源的现版原局确认。 [场上和手牌的规则证据](#玛瑟里顿与黑暗之主的候选范围) · [逐组候选差值](../target/codex-firestone-continuation/actual-evidence/dec3-evening-candidate-audit/audit-summary.json)

### 莎拉达希尔的普通与腐蚀梦境

- `EDR_846` 现版为 8 费。来源详情有五张普通 `DREAM_01` 至 `DREAM_05`，以及五张腐蚀 `EDR_846t1` 至 `EDR_846t5`。暴雪明确腐蚀比较手中莎拉达希尔的当前费用与己方出牌的实付费用，32.2.4 将本体从 7 费调到 8 费。`250339` 与 `258741` 的这 11 张中英文费用、身材、类型、卡文及机制字段一致。`223542` 的本体简中文案有措辞变化，腐蚀的欢笑姐妹少单独的 `ELUSIVE` 机制字段。原件的五张普通梦境的相关字段与现版一致。 [触发说明](https://us.forums.blizzard.com/en/hearthstone/t/320-known-issues/143315) · [费用调整](https://hearthstone.blizzard.com/en-us/news/24204920) · [三个构建的双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-shaladrassil/cards-by-build.json)
- `223542` 狂野原始 Power.log 第 23390–23485 行记录实体 38 的施法。`237 DREAM_02`、`238 DREAM_01`、`239 DREAM_04`、`240 DREAM_05`、`241 DREAM_03` 同次入手，五个创建者字段均指向实体 38。后来从同侧手牌确实使用 `DREAM_04`、`DREAM_02` 和 `DREAM_05`。另有 `250339` 标准原件在同一实体 50 上记录先持有 8 费莎拉达希尔、再实付 10 费打出菲莱克、随后为 50 发布数字 `386=1`。该标准原件只证明腐蚀就绪。 [狂野原始日志](../target/firestone-public-game-logs/test-tools__wheel2.log) · [标准原件与行号](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/shala-native-reference.json) · [两份原件的双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-shaladrassil/production.jsonl)
- 己方手牌有明确 `POWERED_UP` 时按实体显示对应五张，标签缺失时保留两组。对手暗牌按来源实体和生成它的 `POWER` 块关联。该批有梦境牌公开用出后，余牌候选才缩至同组并去掉已使用的卡号；同名无关牌及同一来源的再次施法各自独立。中英文四模式 72 个受控观察点通过，其中 56 个逐卡号与 Firestone 19.5.8 回调一致。37.2 的原始施法及腐蚀产物继续待同局日志。 [生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-shaladrassil/production.jsonl) · [Firestone 回调逐项对照](../target/codex-firestone-continuation/actual-evidence/dec3-shaladrassil/firestone-comparison.json)

### 四张牌的固定发现选项

- `258741` 生产入口确认四张牌都缺固定发现规则。虚灵大盗拉法姆 `LOE_092` 和邪恶交易 `ULD_160` 的静态衍生与候选均为空。时光探险者露妮 `WON_053` 的暗牌原先用七张静态衍生牌，织法巨龙玛里苟斯 `DRG_270` 原先用十张，其中包括变形产物绵羊 `DRG_270t6t`。修前四张的暗牌均未进入按创建者查询的详情入口。 [修前暗牌回执](../target/codex-firestone-continuation/actual-evidence/dec3-live-discover-coverage/hidden-before.jsonl) · [露妮官方卡面](https://hearthstone.blizzard.com/en-us/cards/102580-runi-time-explorer/) · [玛里苟斯官方卡面](https://hearthstone.blizzard.com/en-gb/cards/56161-malygos-aspect-of-magic/)
- 按精确卡号补齐 26 个固定选项。露妮有七张时光地标，玛里苟斯有九个升级法术，拉法姆有能量之光、恐怖丧钟、末日镜像，邪恶交易有七个跟班。玛里苟斯候选只列法术，绵羊继续作为变形产物；有龙牌在手才触发战吼。`256589` 和 `258741` 的 4 张来源、26 张选项及两张核对用牌的中英文字段一致。Firestone 的构筑汇总记载四组各个选项均有出选和实选，竞技场汇总也有玛里苟斯和邪恶交易的全组记录。文件构建字段仍为 `256589`，逐局当前版本待实录。 [构筑统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [竞技场统计](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [跟班官方规则](https://hearthstone.blizzard.com/en-gb/news/23230080)
- `190416` 普通竞技场原局里，混乱触须 `YOG_514` 143 自动施放邪恶交易 148。地精跟班 149、泰坦造物跟班 150、无面跟班 151 均由 148 创建，150 入手，另外两只进入墓地。更早的 `13921` 拉法姆原件在选项和入手阶段都遮蔽了身份，后来打出同一实体 91 才揭示为恐怖丧钟 `LOEA16_4`。旧局用来核对实际创建、入手和揭示，现版规则取相邻构建的卡表及统计。 [邪恶交易原局](https://hsreplay.net/replay/V4TmNXa2XdwrpxvkupLFuL) · [拉法姆原局](https://hsreplay.net/replay/Br5CjK4reP3pvWs2RrfWX2) · [双语原局复跑](../target/codex-firestone-continuation/actual-evidence/dec3-live-discover-coverage/sinister-deal-archive.jsonl)
- 标准、狂野、普通和地下竞技场的 258741 生产入口按每种语言、每模式 11 个职业查询。每种语言 572 组中有 176 组恢复了这四张的候选，396 组对照逐项一致。64 组双语受控回放确认错误实体没有候选，正确实体的身份保持遮蔽，换英雄后仍显示该创建者的固定列表。四张在当前补丁实盘的同组选项仍待补录。 [候选、版本与测试回执](../target/codex-firestone-continuation/actual-evidence/dec3-live-discover-coverage/observations.json) · [定向回归](../crates/hm-core/tests/r12_rule_data.rs)

### 职业礼物的临时发现与欧斯克的亡语形态

- 11 张职业礼物 `GIFT_02` 至 `GIFT_12` 按牌面各取三张法术，共 33 个固定选项。对手暗牌在确认本次创建者后显示该组，临时标记由同一入手实体和施法记录关联。迟到的 `DISPLAYED_CREATOR` 也通过回放；客户端以 `3630=0` 清除标记后，普通抽牌继续独立。暴雪 28.6 发布这 11 张牌，31.6 另行确认它们随 2025 标准轮换退出。 [28.6 发布](https://hearthstone.blizzard.com/en-us/news/24056184/28-6-patch-notes) · [31.6 轮换](https://hearthstone.blizzard.com/en-us/news/24179332)
- Firestone 构筑统计在加尔鲁什的礼物下额外列了一项 `SCH_259t` 新的命运，其文字是另抽一张牌。`258741` 加尔鲁什的礼物与 `225406` 狂野原局的三张可见选项都为斩杀、盾牌格挡、绝命乱斗。该局实选斩杀 258 并入手。`208591` 标准原件里，实体 131 暗置入手后再公开为盾牌格挡。`198314` 普通竞技场的两次萨尔礼物分别把 `CORE_EX1_259` 闪电风暴和 `CORE_EX1_246` 妖术送入手牌。现版这两个核心印次与基础印次的卡文和费用一致，原局保留实际卡号。两种语言另复跑 `201392` 乌瑟尔与安度因的礼物。四份历史原件合计读回七次实选、五次入手时具名及两次迟揭示。 [狂野原件](https://hsreplay.net/replay/iHWJsee3YeA7Z44btuFhEp) · [标准原件](https://hsreplay.net/replay/PupXp4XoFkVrS7enVdR2am) · [普通竞技场原件](https://hsreplay.net/replay/BbeUyp2ntfNgXx4anDAQAc) · [四份历史回放](../target/codex-firestone-continuation/actual-evidence/dec3-gifts-osk/archives.jsonl)
- 泰坦考据学家欧斯克的 `TLC_452t4` 形态按施法方职业筛亡语随从，获选牌减 3 费。已知牌面变形后才展示该分支。对手晚揭示时，同次产物沿用减费，收到公开费用后优先显示实际值。`256589` 的构筑统计记录 97 局和 41 个观察到的候选，按当前牌面全部能在双语构筑查询中对上。5 张由有效的核心印次覆盖。狂野结果中的 `REV_319` 在原始 HSJSON 只把亡语列入引用标签，暴雪卡面和随包生产卡库均确认它有亡语。33.0.3 已把欧斯克从 7 费 7/7 调为 6 费 6/6，旧素材需按原构建读。 [欧斯克平衡公告](https://hearthstone.blizzard.com/en-us/news/24224212/33-0-3-patch-notes) · [`REV_319` 官方卡面](https://hearthstone.blizzard.com/en-us/cards/78383-sesselie-of-the-fae-court/)
- `258741` 双语四赛制各 704 组生产查询，其中 528 组补回这 12 个来源的候选，176 组对照逐项一致。法师施放欧斯克的亡语形态时，标准、狂野、普通和地下分别返回 52、251、42、42 张。368 组双语受控回放包含 352 组礼物创建者与临时状态，以及 16 组欧斯克形态、身份晚揭示和减费。51 个相关卡号的 `256589`、`258741` 中英文字段和版本来源都已记录。Firestone 汇总构建仍为 `256589`，现版同组选项和欧斯克实际支付链路继续待原局。 [双语候选、版本及回放回执](../target/codex-firestone-continuation/actual-evidence/dec3-gifts-osk/observations.json) · [定向回归](../crates/hm-core/tests/r12_rule_data.rs)

### 罪孽交响曲的入库乐章与赛·墨克斯的圣物施放

- 罪孽交响曲 `ETC_085` 的七个固定乐章都可在详情查询。`244584` 狂野原局的菜单列出嫉妒、愤怒、贪婪，真正施放的是嫉妒乐章实体 173。之后实体 180–185 逐张从暂存进入同侧牌库，分别是欲望、暴食、贪婪、傲慢、怠惰和愤怒。六张都有这次交响曲实体 19 作为创建者。回放没有独立洗牌行，仍可从这六次入库恢复详情。牌库位置保留未知。两版双语卡表的本体和七个乐章一致，暴雪早先在 26.2.2 将本体费用从 6 降到 5。 [原局](https://hsreplay.net/replay/7cJJK2T5mCZdeC3H8CG5TZ) · [历史费用变更](https://hearthstone.blizzard.com/en-gb/news/23957164/26-2-2-patch-notes)
- 圣物匠赛·墨克斯 `REV_937` 显示三张圣物供选择，注能形态 `REV_937t` 施放全部三张。`190416` 标准原局中，注能战吼直接施放幻灭心能圣物 163、灭绝圣物 164、次元圣物 165。次元圣物抽牌时，尤顿的迅捷独立施放了另一张幻灭心能圣物 172。计数从 1 到 5，战吼详情仅列自身三次。两版的赛·墨克斯和两张圣物卡面一致，次元圣物在原局构建为 6 费，`258741` 为 5 费。 [标准原局](https://hsreplay.net/replay/iWSYhqtfpR4QphYRuWvtFs) · [暴雪圣物仓库卡面](https://hearthstone.blizzard.com/en-us/cards/77615-relic-vault)
- 同一原局的两次圣物仓库让实体 34 和 10 各施放两次。每次都带 `REVFX_Relics_RestOfGameAE_Super` 和玩家的 `2363` 标签，计数分别为 5→7、9→11。生产按玩家读取客户端总数。只收到对应强化特效时，仍可单独记录该次。只有移区和结算时按实体入场记一次。同一施放带总数标签和特效只登记一次，晚到的反制标记保留原计数。Firestone 19.5.8 的圣物计数回调也使用这个强化特效。
- `258741` 双语各 264 组生产候选查询，三条规则共恢复每种语言 132 组，另 132 组对照逐项一致。144 组受控回放覆盖标准、狂野、普通与地下竞技场、双方、重复施放、反制和缺失入库证据，也验证了日志明确公开预留核心印次时保留其精确卡号。Firestone `256589` 汇总记有交响曲 128,737 场构筑和 196 场竞技场，以及未注能赛·墨克斯 239 场构筑，能逐卡核对固定选项。37.2 的实际施放和对应选项仍待同版原局。 [版本、原局与生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-direct-discover-casts/observations.json)

### 格里伏塔的同次交付与药水腰带的混合结果

- 诚信商家格里伏塔 `VAC_959` 的参考关联有七对护符。对手已出牌详情按结算中的实体和接收方记录实选的正品与我方收到的赝品。原 `217964` 标准局由实体 24 选中迷情护符，正品 104 与赝品 107 分别进两边手牌。`228587` 狂野人机原件复核了另一组实体 127 与 129。两个原件都有赝品先入暗位、随后公开的过程。 [标准原局](https://hsreplay.net/replay/2rAnE58Vc7HRtkr3wCZxZb) · [Firestone 人机原件](https://github.com/Zero-to-Heroes/firestone/blob/0a30f066eb77a417637d95cec86444456f607ba1/test-tools/stealing_opp_minion.log#L8739-L8793)
- 药水腰带 `RLK_569` 的五张基础候选均可查。两次实选按各自实体记入同次出牌。混合时记录另一个新入手的实体，已公开的成分保留入手时的卡号。`192896` 标准原局的两张选择为泡泡药剂 692 和恐怖药剂 696，混合为实体 697 `RLK_570t2t1`。第一次选择随后带有 `435` 变形记录，修复后仍能回看原选择。暴雪 25.0.4 修复过无法发现两份同名药剂的问题。 [具名选项原局](https://hsreplay.net/replay/4jd7fYPReqTHYe3XsPvsQj) · [暴雪 25.0.4 公告](https://hearthstone.blizzard.com/en-us/news/23892223/notes-de-la-mise-a-jour-25-0-4)
- 两份 `190416` 标准原件分别在敌方药水腰带结算中产生暗置的 109 和 106。等到同一实体在打出时揭示，详情才记下 `RLK_570t1t1` 与 `RLK_570t2t1`，四张未公开的选择保留未知。混合按直接触发内的两份实体离手和一份新牌入手识别。 [实体 109 的原件](https://hsreplay.net/replay/ifstSqnyoKoaFz75FJrq6x) · [实体 106 的原件](https://hsreplay.net/replay/YeoREErK72iXR7aJtHw9Rz)
- 版本字段对照覆盖格里伏塔与七对护符、药水腰带与五种基础药剂和十五种混合药剂。已取得的 `190416`、`192896`、`217964`、`228587` 卡表与 `258741` 的对应卡号、卡文、费用和其他已核字段一致。Firestone 汇总仍标 `256589`。格里伏塔有 23,457 场构筑、17,326 场竞技场，构筑汇总还混有一条异源的「新的命运」。药水腰带在构筑 1,282 场、竞技场 1,199 场的出选均为同五张基础牌。37.2 的原局实选、交付和混合继续取证。 [版本字段对照](../target/codex-firestone-continuation/actual-evidence/dec3-griftah-potion-belt/version-field-comparison.json)
- `258741` 双语各 176 组生产查询，每种语言补齐 44 组药水腰带候选，132 组对照逐项相同。双语四模式双方共 128 组受控回放通过，包含同名两选、混合已有手牌、赝品迟揭示、同名来源实体冲突、其他特效和间接触发。 [候选、原件与验证回执](../target/codex-firestone-continuation/actual-evidence/dec3-griftah-potion-belt/observations.json)

### 探险者拉法姆的牌库发现

- 探险者拉法姆 `TIME_005t3` 的战吼从发动者的当次牌库发现一张拉法姆。现版 `258741` 的 CardDefs 用 `3928=1` 标记时空大盗、九个随包形态和拉法姆绵羊，共 11 个卡号。候选按实际已确认的牌库实体取值，另一张探险者仍在库时可以列入。虚灵大盗、至尊盗王和小鬼大王没有该标签。牌库信息不全时，只列明确在库且符合条件的条目。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/119441) · [版本与规则回执](../target/codex-firestone-continuation/actual-evidence/dec3-explorer-rafaam/observations.json)
- `246003` 标准原局的战吼来源为实体 41。第 4124–4129 行确认三个暗置选项与实选 121。随后 121 公开为大酋长拉法姆，`LINKED_ENTITY` 和 `COPIED_FROM_ENTITY_ID` 均为 14。第 4160 行实际由牌库入手的是原实体 14，第 7780 行它也以大酋长拉法姆公开。已出牌详情按当次选择和原实体归属，另外两项保留未知。当次牌库候选在菜单出现时保存，后续抽牌不会改写。 `246003` 至 `258741` 的 11 个相关印次，中英文卡文、费用和攻血均一致。 [标准原局](https://hsreplay.net/replay/3SgS45gQJR9DrJmU6sUDPo) · [双语原局复跑](../target/codex-firestone-continuation/actual-evidence/dec3-explorer-rafaam/replay-after.jsonl)
- Firestone 的构筑聚合仍标 `256589`，该来源有 177,592 场记录。汇总中的四项克苏恩技能缺少探险者当次的牌库实体。北京时间 12 月 3 日发布的术士录像中，11:10 的菜单是教父卡扎库斯的审判，26:50 的三选一来自咒怨之墓。 `258741` 同次具名实战继续取证。 [玩家录像](https://www.youtube.com/watch?v=PIhzYYhKakw) · [双语受控回放](../target/codex-firestone-continuation/actual-evidence/dec3-explorer-rafaam/matrix-258741.jsonl)

### 咒怨之墓的牌库实选与临时状态

- 咒怨之墓 `TLC_451` 的候选按发现菜单打开时已确认的发动方牌库读取，沿用当前规则对另一张咒怨之墓的排除。33.2 将只发现随从改成发现另一张牌，保留临时效果。两份历史构建 `244584` 和 `255790` 已采用新卡文，与 `258741` 的中英文费用、牌文及临时附魔文本一致。 [暴雪 33.2 改动说明](https://news.blizzard.com/en-us/article/24223019/33-2-patch-notes) · [卡牌库](https://hearthstone.blizzard.com/en-gb/cards/117892/)
- `255790` 的一份标准原件依次确认咒怨之墓实体 8 和 36。选项 109 通过 `262` 和 `1565` 指向原牌库实体 10 秘密监控，选项 290 指向原实体 11 克苏恩仪式。另一份标准原件的来源 39 选择 239，原实体 78 巨人拉法姆入手后到下一次打出才公开，附魔 242 也在那时解为 `GBL_999e`，由 39 创建并附于 78。 `244584` 狂野原件中的来源 14 从牌库取出乐队经理实体 23，原生公开附魔目标和手牌 `3630=1`。 [标准原局一](https://hsreplay.net/replay/5ZNEMpNGva3tXbapoG3WNN) · [标准原局二](https://hsreplay.net/replay/9s4HCeUgr99fTdBLUVXGtA) · [狂野原局](https://hsreplay.net/replay/7cJJK2T5mCZdeC3H8CG5TZ)
- 对手出牌详情分开保留本次和较早的实选。临时状态归到真正离库的实体，手牌来源仍为抽牌。以客户端的明确临时标签为准。牌离手后清除本次临时状态，链接冲突或同名的其他实体沿用各自已有状态。原件双语复跑均读回四次实选及对应的临时状态。北京时间 12 月 3 日发布的片段在 26:47–26:54 公开三项 `EDR_485`、`BE_733`、`JAIL_509`，实选 `EDR_485` 入手并随即打出。画面没有数字构建，37.2 的原始日志继续取证。 [视频片段](https://www.youtube.com/watch?v=PIhzYYhKakw&t=1607s) · [原始和双语回放回执](../target/codex-firestone-continuation/actual-evidence/dec3-catacombs-deck-match/observations.json)

### 四类从牌库发现后直接入手的牌

- 追踪术的 `DS1_184` 和核心 `CORE_DS1_184` 使用当次牌库。同一张牌的另一个实体仍在库时，也能出选。原件 `248348` 中，来源 35 选择 143，两个原生标签都指向牌库实体 50，后者以核心追踪术入手。50 随后作为新来源选中击伤猎物实体 39。另一份 `246003` 原件读取来源 43 选中炽烈烬火实体 61。两个标准版本的当次结果分开保留。怀旧 `VAN_DS1_184` 保留原有查看顶三张并弃掉其余牌的规则。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/69545-tracking) · [选中同卡原局](https://hsreplay.net/replay/Y9BqyG8w4BcNHtbt3E2nfM) · [另一标准原局](https://hsreplay.net/replay/ChTMz6YFdymgEnZqhcu6xq)
- 暗中生长的 `CS3_028` 与 `LEG_CS3_028` 走现有牌库法术过滤。三份标准原件的具名入手分别为野蛮残食 `NX2_020`、真爱永恒 `ETC_335` 和盗用身份 `REV_253`。原印次及现行重印的卡文和费用一致。重印的收藏、套牌和选秀资格仍由各赛制卡库决定。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-gb/cards/130585-thrive-in-the-shadows/) · [有完整选项的标准原局](https://hsreplay.net/replay/Eqnvr8brSHSrkYtvBLUFFJ)
- 大地坠饰 `DEEP_026` 的 `193541` 原件实际抽到脱困古神尤格-萨隆和生命的缚誓者艾欧娜尔，并分别记录恢复 7 点和 2 点生命。28.4.1 将护甲改为回复。另有一份 `192896` 回放的实际日志已记为治疗，同时该构建缓存卡表仍显示护甲。本轮用它核对原实体入手，现行回复口径按暴雪公告和 `193541` 后的卡表核验。 [28.4.1 改动说明](https://hearthstone.blizzard.com/en-us/news/24046220/28-4-1-patch-notes) · [恢复 7 点的原局](https://hsreplay.net/replay/2bWzxMLYsPG6iMwWAG8TLE) · [恢复 2 点的原局](https://hsreplay.net/replay/55iBybfCzXjdQxRmF77Nxb)
- 洛肯 `TTN_487` 在 `190416` 原件中选择乐队经理的选项 202，实际入手的是原牌库实体 8。实体 206 为本次实际召唤的 4/4 嘲讽触手，实体 205 始终在场外。已出牌详情同时显示实选与原有的触手记录。源卡及触手的相关牌面字段和当前版本一致。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-gb/cards/98280-loken-jailer-of-yogg-saron/) · [标准原局](https://hsreplay.net/replay/ifstSqnyoKoaFz75FJrq6x)
- 九份原件共十次实选已通过 `258741` 中英文复跑。四模式双语双方的 688 组受控回放覆盖选项晚亮、同名实体、链接冲突、错边与仅生成复制牌，探险者拉法姆和咒怨之墓原有 320 组回包逐字节一致。核心与金标全量 1,735 项通过，5 项沿用原忽略，严格 Clippy 与宿主库开发检查均通过。37.2 同次原始实盘继续取证。 [原件、版本和验证回执](../target/codex-firestone-continuation/actual-evidence/dec3-tracking-deck-match/observations.json)

### 和善的银行职员的两套牌库

- `WW_384` 的普通战吼从自己的牌库发现法术，快枪改从对手牌库。手牌预览按该实体入手的回合判断，起手和较早入手走普通分支，重连资料有缺口时保留未知。对手已打出详情按选项链接指向的牌库控制方保存当次已知候选，实选按真正离库入手的实体记录。 [官方卡牌库](https://hearthstone.blizzard.com/en-gb/cards/101955-benevolent-banker/) · [暴雪快枪说明](https://hearthstone.blizzard.com/en-us/expansions-adventures/showdown-in-the-badlands)
- `190416` 标准原件中，来源 27 的快枪选中代理 99，`262` 和 `1565` 均指向对手牌库实体 55 黑石摇滚。原日志第 1476 行控制者由 2 改 1，同一实体实际入手。晚些时候来源 32 普通战吼选中代理 158，绑定并取出本方实体 21 野蛮残食。`210640` 狂野乱斗原件另确认来源 292 从敌方牌库取走愤怒之锤实体 85。四个历史构建中留存的对应语种卡表，与 `258741` 的卡文、3 费和 2/4 身材一致。 [标准原件](https://hsreplay.net/replay/WWcwvYZUj5m33VjE3manQx) · [乱斗原件](https://hsreplay.net/replay/YsCNQe9itXKyPaQYAb33Pp)
- 50 份历史原件共 83 次实选，46 次从本方取得、37 次从敌方取得，生产解析逐实体读回。74 次在开菜单时已确认牌库来源，9 次的实体链接要等选完才收到，继续保留当次候选来源未知并记录后来确证的实选。两份原件详细对照以 `258741` 双语、两个观察方复跑通过。四模式双语双方的 128 组受控回放通过，前三批 1,008 组结果逐字节一致。核心与金标全量 1,736 项通过，5 项沿用原忽略，严格 Clippy 和宿主库开发检查通过。 [原始选择、版本及验证](../target/codex-firestone-continuation/actual-evidence/dec3-banker-quickdraw/observations.json)
- TeamAmerica 的 37.2 地下竞技场公开原片在 1:26:47 抽到银行职员，1:27:52 仍可见于手牌，1:27:55 该局获胜。原片没有可读数字构建，37.2 的具名实选和同次换控继续取证。 [当期入手画面](https://www.twitch.tv/videos/2946722543?t=1h26m47s) · [胜局前最后手牌](../target/codex-firestone-continuation/actual-evidence/dec3-banker-quickdraw/2946722543/frame-05272.jpg)

### 大主教奈丽替换出的追踪术

- 大主教奈丽 `GDB_846` 换出的追踪术是独立的 1 费英雄技能 `GDB_846hp`。当前技能实体的详情按其控制方的剩余牌库列候选。公开的实选需与同一发动块内实际离库入手的实体相符，晚揭示在同一实体可见时补上。同一技能连续发动时分别保存本次和较早的结果，空结算也结束本次。更换到新的技能实体后按新实体查询。Firestone 19.5.8 的父牌关联和牌库检索来源分别在第 99354、216937 行指向该技能。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-gb/cards/111074/)
- WhirlXbow 于 2026 年 7 月 12 日发布的狂野对局在 18:00 显示追踪术英雄技能与 7/7 法力。18:04 实付 1 费，原生选项依次是音箱践踏者、异教低阶牧师、孵化池。18:10 异教低阶牧师在手牌中，牌库显示从 25 减到 24，18:11 实付 2 费打出它。牌表中同名的追踪术法术仍在库。作者公布的 40 张狂野牌串用生产解码确认三项精确卡号 `JAM_034`、`CORE_SCH_713`、`SC_000`。原片数字构建仍待确认。 [1 费技能与三选一](https://www.youtube.com/watch?v=Wn74gq233fA&t=1080s) · [实际入手画面](../target/codex-firestone-continuation/actual-evidence/dec3-naielle-tracking-power/Wn74gq233fA/frame-001090.0.png)
- `210640`、`246003`、`250339`、`255790` 的中英文快照核对奈丽本体和技能与 `258741` 的可见属性一致。三张选项从 `246003` 起对照现版费用、身材、类型和机制一致，旧快照的异教低阶牧师仅有一处文本格式符差异。现版双语四模式双方 144 组受控回放及 4 组逐帧重建通过。前四批 1,136 组回包逐字节一致，核心与金标 1,737 项、严格 Clippy 和宿主库开发检查通过，5 项沿用原忽略。37.2 的同次实际放技和入手原局继续取证。 [构建、录像和回放回执](../target/codex-firestone-continuation/actual-evidence/dec3-naielle-tracking-power/observations.json)

### 从牌库发现后复制入手

- 造物协议 `TTN_430`／`TTN_430t`、选种饲养员 `CS3_015`／`LEG_CS3_015` 和暗影视界 `UNG_029` 现把同一结算中实选、入手的复制归到具体来源。牌库原实体按实际位置独立记账。锻造版可记两张实体不同的复制，单张暗牌等到自身揭示才显示身份。对手已用行保留选项出现时可确认的牌库候选，之后的抽牌不改该次候选。暗影视界可选牌库里另一张自身。 [造物协议卡面](https://hearthstone.blizzard.com/en-gb/cards/97264/) · [选种饲养员卡面](https://hearthstone.blizzard.com/en-us/cards/113351/) · [暗影视界的暴雪说明](https://us.forums.blizzard.com/en/hearthstone/t/1801-server-hotfix/39314/1)
- 从 211 份公开 XML 核出 55 局、77 次实际结算。两个普通造物协议各有一张复制，74 个锻造造物协议各有两张，另一次选种饲养员有一张。造物协议的 76 次中，72 次来自历史标准天梯、4 次来自历史普通竞技场。71 次的所选复制有本方牌库原实体链接。另五次锻造的两张牌先以暗牌入手。选种饲养员在 `174258` 原件的选项 81 暗置入手，后来揭示为海卓拉顿 `TSC_950` 并链接到牌库实体 27。该原件有狂野格式标记，游戏类型缺失。 `174258`、`190416`、`192896`、`193541`、`201392` 可核的双语牌面与 `258741` 费用、卡文、身材和机制一致。旧核心 `CS3_015` 的系列标记有变化。 `189384` 的一局保留原始动作和构建，精确卡表待补。 [普通造物协议原局](https://hsreplay.net/replay/4jd7fYPReqTHYe3XsPvsQj/) · [锻造版迟揭示原局](https://hsreplay.net/replay/3Ns8QKJDkrjjSNKZKfUnzg/) · [选种饲养员原局](https://hsreplay.net/replay/6596ozkgYcx4F9TUfA2FFt/) · [逐实体和卡表回执](../target/codex-firestone-continuation/actual-evidence/dec3-deck-discover-copies/observations.json)
- 37.2 地下竞技场原片的锻造造物协议依次展示伪信徒、和善的银行职员和白鸽学徒，实选后两张白鸽学徒同时在手。画面可确认同一活动期和赛制，具体客户端构建号与原始 `Power.log` 仍待核。标准、狂野、普通和地下竞技场的 `258741` 双语四模式双方 696 组通过，含用这组三选一及两张入手重建的 8 组。正反例覆盖暗牌晚揭示、相同牌名、不同控制方、选项实际入手、冲突链接和未经实选的同名候选。 [原片三选一及入手](#372-地下竞技场的锻造造物协议) · [四模式逐组回执](../target/codex-firestone-continuation/actual-evidence/dec3-deck-discover-copies/matrix.jsonl)
- 修前上述 77 次历史结算无结果记录，修后全部按入手实体、控制方和已知身份对齐，共 151 张，结算时 11 张仍暗置。另抽取六局，以中英文生产详情复跑 12 组，确认两张暗牌可先后补录，以及只公开一张时只显示该张。核心与金标 1,738 项通过，5 项沿用原忽略。严格 Clippy 和宿主库开发检查通过。 [双语详情原局](../target/codex-firestone-continuation/actual-evidence/dec3-deck-discover-copies/detail-archive.jsonl) · [修前修后与检查回执](../target/codex-firestone-continuation/actual-evidence/dec3-deck-discover-copies/observations.json)

### 纠缠宿命从两副牌库复制

- 纠缠宿命 `TIME_432` 是 3 费牧师法术。从同一次施法确认实际选择与入手的复制，保留两张同名实体。对手已用行保存首组选项出现时的牌库候选。完整观察到两组选项时可按顺序分别取施法者与对手牌库。已知原牌链接与顺序冲突时按链接确定来源。只有单组选项且缺链接时，来源保持未知。同次实选后直接进墓的牌不计入入手结果。Firestone 19.5.8 第 125305–125320 行也分两副牌库取候选。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/120477-intertwined-fate/) · [逐次发现回执](../target/codex-firestone-continuation/actual-evidence/dec3-intertwined-fate/observations.json)
- 本机 `255790` 原始日志覆盖六次标准天梯、一次狂野天梯，共 14 组实选、13 张复制入手。标准实体 108 实选不稳定的原型机 `BE_207` 和灵质处决 `CAP_805`，分别为入手实体 120、124。复制链接指向施法者牌库的 63 和对手牌库的 13，两张原牌在施法结束时仍在库。另一局第二组实选的被奴役的影魔 `JAIL_434` 实体 355 从暂存区直接进墓，只有第一张复制入手。另有四张暗牌后来揭示，详情按各自实体补上。 [原始菜单、实选与位置](../target/codex-firestone-continuation/actual-evidence/dec3-intertwined-fate/native-observations.json) · [双语生产复跑](../target/codex-firestone-continuation/actual-evidence/dec3-intertwined-fate/native-after.jsonl)
- `255790` 与 `258741` 的中英文数据确认纠缠宿命的费用、卡文和机制一致。受查牌面中，不稳定的原型机按 37.0.2 从手牌随从获得 +1/+1 改为仅加 1 点攻击力。旧日志用于复核复制和入手。当前暴雪 12 个地区与平台渠道均为 `258741`。上线后找到两份带本卡的标准牧师玩家牌表，均指向 LaTrentaine31 同一场直播，匿名播放列表返回 HTTP 403。37.2 的同次两组选项、实际入手和原始日志继续取证。 [37.0.2 改动](https://hearthstone.blizzard.com/en-us/news/24307311) · [当前客户端版本](https://us.version.battle.net/hsb/versions) · [现版牌表与直播线索](../target/codex-firestone-continuation/actual-evidence/dec3-intertwined-fate/public-leads.json)
- `258741` 双语四模式双方 128 组受控通过，含单组未知、只取对方牌库、同名两张、晚揭示、重复实体和冲突原牌。此前从牌库复制的 696 组受控和 77 次历史原局逐字节一致。核心与金标 1,739 项通过，沿用 5 项忽略标记。严格 Clippy 和宿主库开发检查通过。 [受控结果](../target/codex-firestone-continuation/actual-evidence/dec3-intertwined-fate/matrix.jsonl) · [版本、修前修后与测试](../target/codex-firestone-continuation/actual-evidence/dec3-intertwined-fate/observations.json)

### 月光指引的复制与原牌抽取

- 月光指引 `DED_002` 从施法者的剩余牌库发现复制。对手暗牌按确认的选择与入手实体读取当次候选，后续抽牌不会改写这份候选。月光之路 `DED_002e` 的两个脚本标签分别指向复制和原牌。复制在本回合打出且附魔实际把对应原实体从库中移入手牌时，已用详情单列这张抽到的原牌。原牌未揭示时显示一张暗牌，同一实体后来揭示才补牌名。Firestone 19.5.8 第 216814–216816 行登记两张牌，第 243157 行把附魔列为按实体抽牌。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/65583-moonlit-guidance/) · [同回合抽牌官方修复](https://us.forums.blizzard.com/en/hearthstone/t/2401-patch-notes-pt-2/91849)
- `255790` 狂野原始日志中，来源 5 选了暗牌 171，附魔 177 以 `NUM_1=171` 和 `NUM_2=11` 将复制与库中原实体绑定。附魔在 `TURN=8` 结束时离场。复制到 `TURN=10` 打出才揭示为滋养 `EX1_164`，同一定义的 `COPIED_FROM_ENTITY_ID=11` 再次确认原实体。日志余下段落未见实体 11 离库抽入手。`255790` 与 `258741` 的双语月光指引、附魔、滋养和同回合打出的占领冷齿矿洞卡面一致。两语言生产回放均读回滋养的复制来源及空的原牌抽取记录。 [版本字段与原始行号](../target/codex-firestone-continuation/actual-evidence/dec3-moonlit-guidance/native-observations.json) · [双语原件回放](../target/codex-firestone-continuation/actual-evidence/dec3-moonlit-guidance/moonlit_native_372.jsonl)
- `258741` 双语四模式双方共 128 组受控回放通过，含嵌套触发、独立触发、同名其他手牌、同名其他库牌、晚回合、缺标签、其他来源抽牌和先后两次施放。标准、普通竞技场及地下竞技场均为受控输入。较早的牌库复制 696 组受控、77 次原始施放与纠缠宿命的 128 组回执逐字节对齐。当前狂野汇总有带月光指引的牌表，37.2 同回合打出复制并抽到原牌的逐局原件继续待证。 [狂野牌表](https://hsmonk.com/decks/wild?class=DRUID&min=1000&period=last-patch) · [生产矩阵](../target/codex-firestone-continuation/actual-evidence/dec3-moonlit-guidance/matrix.jsonl) · [验证回执](../target/codex-firestone-continuation/actual-evidence/dec3-moonlit-guidance/observations.json)

### 荒野之神、寻宝任务和星舰组件的候选

- 从 Firestone 19.5.8 的候选回调扫描出 140 个没有精确规则表项的构筑与竞技场来源。用 `258741` 正常后端入口查过四模式和 11 职业，共 6,160 组。两张核心印次 `CORE_CATA_009` 和 `CORE_EDR_004` 已通过原版规则正常返回。潮池学徒使用实际持有期的施法记录。确认八个静态规则缺口后，双语四模式各复跑 616 组，其中 352 组恢复规则，231 组有可用候选。与 Firestone 实际回调按卡号比对一致 284 组，按牌名一致 308 组。 [全表查询索引](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/production-index.json) · [逐组差值及中英文卡表](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/candidate-comparison.json)
- 护路者玛洛恩 `EDR_888` 的 11 张荒野之神按固定卡号取值，覆盖 11 个职业。与 Firestone 回调及 `256589` 构筑的 22,799 局来源统计逐卡一致，样本中 11 张都有实选记录。护路者自身与 11 张候选在 `258741` 的卡文、费用和职业等字段保持一致。37.2 的当局实选与灌注后实付仍待直接记录。 [暴雪系列规则](https://hearthstone.blizzard.com/en-us/expansions-adventures/into-the-emerald-dream) · [护路者卡面](https://hearthstone.blizzard.com/en-gb/cards/115186-malorne-the-waywatcher) · [11 张的来源与实选次数](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/candidate-comparison.json)
- 尤朵拉的猎宝之旅 `VAC_464t` 的出选池取 `256589` 构筑及竞技场两份汇总共同出现且均有实选的 28 个精确卡号。Firestone 的 31 条关联还含由牌面变化得到的美女野兽、完整奎尔德拉和铸造奎尔德拉。 `217964` 标准原局的任务实体 200 先后给出两个三选一。裂解魔杖 `VAC_464t16` 实体 286 和拉格纳罗斯的余烬 `VAC_464t23` 实体 290 各自入手，两个原始选择 ID 均由 `258741` 双语回放读回。35.4.1 官方曾修正竞技场无法完成这项任务的服务端问题。37.2 完成后实际出选仍待同局原件。 [两次选择的生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/eudora-original-zhCN.jsonl) · [暴雪竞技场修正](https://us.forums.blizzard.com/en/hearthstone/t/3541-hotfix-patch/160926)
- 星舰详图 `GDB_102` 和四处搜刮的造舰师 `GDB_876` 依发动方职业筛其他职业组件。游荡探机 `SC_500` 取当期可生成的各职业及中立组件。 `210640` 卡表中详图没有减费，造舰师为亡语。31.0.3 增加详图的减 1 并将造舰师改为战吼，`212031` 与现版卡面确认了变化。 `223542` 地下竞技场原件的探机有五笔具名产物，含战吼的生化罐仓和亡语的中立阿肯尼特防护水晶。 `258741` 狂野按职业给前两张 12–14 个组件，探机 16 个，均与对应 Firestone 回调逐卡一致。标准与两种竞技场的常规赛季基线给出空池。 `256589` 竞技场汇总仍记到详图被使用时出选超级电容器、大和炮和飞弹舱，三张均属当季常规轮换之外。现版需要逐局核实此来源能否越过赛季边界。 [31.0.3 公告](https://hs.blizzard.cn/news/24161533/) · [当季轮换](https://hearthstone.blizzard.com/en-us/news/24301454) · [探机原件回放](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/probe-original-zhCN.jsonl) · [组件候选与汇总差异](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/candidate-comparison.json)
- 旧原始日志 `YsCNQe9itXKyPaQYAb33Pp` 标记客户端 `210640`、`GT_TAVERNBRAWL`、`FT_WILD`。2024 年 11 月 22 日北京时间 11:05:51，施法方英雄为光铸凯瑞尔，详图实体 20 提供引力置换器 `GDB_466`、引航舰首像 `GDB_106`、军团之心 `GDB_109`。11:05:54 实选实体 627，引力置换器由 5 费变成 4 费入手。原包同时有由实体 20 创建、附着于 627 的减费附魔 `GBL_003e`。258741 双语生产回放读回同一组三个选项及实选入手，4 费取自原包的显式数值。HearthArena 旧牌表另在第 2、28 抓确实选入两张详图，缺该轮施放记录、数字构建与竞技场子模式。 [乱斗原件和对账](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-120716/schematic-evidence.json) · [旧竞技场逐抓](https://www.heartharena.com/arena-run/84029y#choices)
- 复核 Firestone 竞技场发现汇总的两次增量。星舰详图记录从 162 增到 164 局，超级电容器 `SC_405`、大和炮 `SC_406`、飞弹舱 `SC_409` 各增加 2 次出选。新增两次实选都是大和炮。三张组件在 `258741` 仍属 `SPACE`，37.0 当季七系列没有该系列，37.2 公告只调整黑暗帝国的选秀出现率。汇总仍标 `256589`，缺逐局时间、构建及普通／地下分项。三张组件在 37.2 是否能跨轮换出选继续等同局原件。 [汇总时间序列](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-120716/firestone-schematic-history.json) · [Firestone 汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5) · [暴雪 37.0 赛季说明](https://hearthstone.blizzard.com/en-us/news/24301454) · [暴雪 37.2 更新](https://hearthstone.blizzard.com/en-us/news/24316976/)
- 北京时间 12:29:24 复取 Firestone 竞技场发现汇总，响应与 12:12 的文件字节一致，`GDB_102` 仍为 164 局。超级电容器、大和炮、飞弹舱的实选分别为 7、119、37，汇总构建仍为 `256589`。现版跨轮换仍待同局赛制、构建和完整三选一。 [汇总时间、哈希和计数](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-121805/observations.json) · [Firestone 汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)
- 北京时间 12:44:23 取到 Firestone 更新表，星舰详图从 164 增至 165 局。超级电容器、大和炮、飞弹舱各增加一次出选，实选只增加一次大和炮。竞技场构建字段仍为 `256589`，此次增量缺逐局构建和赛制，37.2 跨轮换实盘继续待证。 [时间、哈希和增量](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-123632/observations.json) · [Firestone 原表](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)
- 馨暖嬉笑 `ETC_375b` 列野兽随从并排除抉择本体。生命缚誓者的绽放 `TTN_955A` 列各职业的自然法术。上古号角 `TSC_641tb` 列当期规则下有资格的巨型随从，公开来源确认后记录其生成原价为 1。两份 `201392` 普通竞技场原件共有三次上古号角结算，产生两张厄祖玛特和一张黑水巨鳗。三张的原日志手牌费用均出现 1，首例随后又变为 3 和 2。用现行卡表复跑时仍按同次来源读取已公开产物。 [号角原件一](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/horn-a-original-zhCN.jsonl) · [号角原件二](../target/codex-firestone-continuation/actual-evidence/dec3-dynamic-module-coverage/horn-b-original-zhCN.jsonl) · [馨暖嬉笑原局](#乌鲁手牌上的两项抉择)

### 重混衍生形态与牌库产物的候选

- 按 `258741` 中英文卡表补齐九个精确来源。冰爽派送机 `JAM_000t` 取各职业冰霜法术，周边派送机 `JAM_000t2` 取各职业机械，现金派送机 `JAM_000t3` 的产物为固定两张幸运币，神秘派送机 `JAM_000t4` 取法师奥秘。备用音叉 `JAM_015t4` 是普通嘲讽发现，按施放方职业与中立筛选。母牌和其余三个音叉形态随实际打出的卡号结算。 [暴雪发现规则](https://hearthstone.blizzard.com/en-us/news/19932699) · [备用音叉卡面](https://hearthstone.blizzard.com/en-gb/cards/95412-backup-tuning-fork/) · [双语查询和卡表](../target/codex-firestone-continuation/actual-evidence/dec3-remixed-and-deck-products/candidate-comparison.json)
- 沉没的清道夫 `TSC_776t` 取各职业机械。暴雪 28.6.2 新增产物减 1，`193541` 卡表无此句，`194648` 与 `258741` 的费用描述一致。双语回放按原始对局构建读取减费。奴役 `CATA_190t13` 由死亡之翼的技能分支洗入五张传说龙并设为 1 费，其卡面在 `237510`、`238087` 和 `258741` 一致。恶魔交易 `WORK_014` 把一张至少 5 费的随机恶魔放到牌库顶。两种牌库产物都按具体实体和已确认的施放来源进入手牌详情。 [28.6.2 公告](https://hearthstone.blizzard.com/en-us/news/24056185) · [死亡之翼技能发布](https://hearthstone.blizzard.com/en-us/news/24250357) · [受控回放和版本边界](../target/codex-firestone-continuation/actual-evidence/dec3-remixed-and-deck-products/validation-summary.json)
- 高戈奈斯潮汐之石 `TSC_641td` 的 `192896` 标准原始对局记录了两次施放。来源实体 156 和 217 各自以 `DISPLAYED_CREATOR` 绑定五张新洗入的法术，随后各抽两张已经在牌库中的牌。用 `258741` 双语生产回放，十个生成实体随后各自抽到时带同次来源及 1 费生成原价，另外四个实体按普通抽牌处理。原牌 86 曾在换牌时回库，后由第一次潮汐之石抽到。原局的牌面与 `258741` 一致，37.2 的同次洗入与抽牌仍待原始记录。 [历史标准原局](https://hsreplay.net/replay/4jd7fYPReqTHYe3XsPvsQj) · [逐实体回执](../target/codex-firestone-continuation/actual-evidence/dec3-remixed-and-deck-products/validation-summary.json)
- `258741` 标准、狂野、普通与地下竞技场按 11 职业每种语言各复跑 792 组，396 组恢复候选，396 组对照逐卡一致。八个有 Firestone 19.5.8 候选回调的来源各语言对照 352 组，132 组卡号一致、264 组同名一致。备用音叉的 44 组 Firestone 还列其他职业的嘲讽牌。潮汐之石标准差值只有奥术封印的普通生成禁配。两类竞技场另有同名凉心农场的重印以及已由地下原片支持的围攻城门生成资格。 [对照差值](../target/codex-firestone-continuation/actual-evidence/dec3-remixed-and-deck-products/candidate-comparison.json) · [奥术封印的选秀与生成](#首批活动牌在两种竞技场的选秀统计) · [围攻城门实盘](#围攻城门的选秀与场内发现)
- 生产入口每种语言另跑 36 组现版受控输入与两组历史构建减费边界。牌库洗入和牌库顶路径均由公开创建关系确认，另有普通抽牌及同名错误创建者回归。五个重混生成形态、沉没的清道夫、奴役、恶魔交易的 `258741` 同次实盘仍待具名原局。规则夹具新增七个精确卡号，离线重建无差，核心与金标共 1,715 项通过、5 项沿用原标记忽略，严格 Clippy 通过。 [开发验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-remixed-and-deck-products/validation-summary.json)

### 无面跟班与终极莫戈尔格的随机召唤

- 无面跟班 `DAL_613` 从当期赛制取各职业的 2 费随从。两份历史原始对局保留了同次战吼的创建者关系。`31761` 标准天梯中，实体 110 创建酸性沼泽软泥怪 `EX1_066` 实体 112。`183876` 狂野格式的原局里，潜行者从迦拉克隆技能取得的无面跟班实体 116 召唤德鲁伊的达纳苏斯豹骑士 `AT_038` 实体 118。两次创建设定的费用都是 2，并直接进入战场。用 `258741` 双语生产入口复跑均读回精确来源和产物。 [无面跟班官方卡文](https://hearthstone.blizzard.com/en-us/cards/53160) · [历史标准原局](https://hsreplay.net/replay/6h7KVtsvuBrNnCerLpEgEG) · [历史狂野原局](https://hsreplay.net/replay/L6HLwGKiA8FzGtn7VStc2Y)
- 终极莫戈尔格 `BT_019t` 的当版卡文为随机召唤四个鱼人并赋予圣盾。详情按当期赛制和直接上场资格列各职业鱼人，保留狂野的原版莫戈尔·莫戈尔格。标准和两种竞技场的当前参考候选与 Firestone 逐卡一致。狂野 Firestone 多列七个同名重印和巨型老巨鳍；HearthMate 沿用普通随机上场的巨型限制。老巨鳍是否会被这个来源召唤，仍以 37.2 原局为准。 [终极莫戈尔格官方卡文](https://hearthstone.blizzard.com/en-us/cards/57478-murgurgle-prime/) · [两端候选差值](../target/codex-firestone-continuation/actual-evidence/dec3-random-board-legacy-cards/validation-summary.json)
- 两个来源的 `256589` 和 `258741` 中英卡面字段一致。四模式每种语言各查 176 组，88 组恢复候选、88 组对照逐卡一致。每语言 16 组受控输入复核双方直接进入战场的产物、对手已用牌的当次召唤和候选池。现版两张的同次具名结算继续待证。 [逐实体与双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-random-board-legacy-cards/validation-summary.json)

### 下水道之王的竞技场备牌与大主教奥萨尔的奥术产物

- 暴雪 36.0 竞技场备牌演示的第 62 帧列出下水道之王 `JAIL_831` 的伟岸的德拉克雷斯 `DINO_401`、乌索尔 `EDR_259` 和托尔托拉 `EDR_471`。第 218 帧的主牌计数为 4/30，备牌区单列这三张。Firestone 19.5.8 的普通和地下回调逐卡相同。两种竞技场详情按已确认赛制读固定名单，并优先展示日志当次公开的选项。标准和狂野读取本方已绑定牌组的备牌。MarkMcKz 11 月 28 日的标准猎人牌表列出女巫的学徒、活泼的松鼠和巢穴女王沙卡尔，属于切换至 37.2 前的构筑对照。 [暴雪竞技场规则及原始动图](https://hearthstone.blizzard.com/en-gb/news/24287396) · [选秀原帧](../target/codex-firestone-continuation/actual-evidence/dec3-arena-sideboards-and-arcane/official-frame-62.png) · [选后备牌原帧](../target/codex-firestone-continuation/actual-evidence/dec3-arena-sideboards-and-arcane/official-frame-218.png) · [作者标准牌表](https://www.hearthpwn.com/decks/1466849-give-all-dragons-charge)
- `248348` 标准原件中，下水道之王实体 47 开出三项暗选，选中实体 185 在生产回放第 8088 行入手，到 8090 行补发 `DISPLAYED_CREATOR=47`。原局与 `258741` 的该牌费用及战吼卡文一致。双语复跑在 8090 行显示来源并按卡文标记减 3，所选卡号仍未知。受控回归覆盖同名另一实体的冲突、双方详情和对局赛制与已导入牌组不符时的候选。 [标准原件](https://hsreplay.net/replay/Y9BqyG8w4BcNHtbt3E2nfM) · [逐实体与双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-sideboards-and-arcane/validation-summary.json)
- 大主教奥萨尔 `GDB_856` 的 `210009` 历史竞技场原件有五次战吼，各入手三个带自身实体来源的产物。15 张牌中 13 张后来公开，均为奥术，包含德鲁伊星域相变射线、法师秘法宝典和萨满星云。显式费用按当期牌面减 2，最低 0。34.6 将奥萨尔本身从 4 费改为 3 费。星夜露宿在旧对局的印刷费用为 7，出现时实际 5，现版印刷费用为 8。现版将各职业奥术法术作为参考候选，实际入手的来源与减费按同次结算确认。 [历史竞技场原件](https://hsreplay.net/replay/R98ygbjoR6ZhxQbJgWYhQY) · [34.6 平衡性调整](https://hearthstone.blizzard.com/en-gb/news/24242740) · [历版费用与五次结算](../target/codex-firestone-continuation/actual-evidence/dec3-arena-sideboards-and-arcane/observations.json)
- `258741` 每种语言查询 176 组，66 组恢复候选，另 88 组原有来源逐卡一致。下水道之王的 44 组 Firestone 回调逐组相符，构筑未绑定牌组时均为空。奥萨尔的标准、狂野、普通和地下分别列 33、111、20、20 张。Firestone 各模式还列奥术封印，狂野另列五个重印。每语言 16 个对手入手场景及四个本方详情场景通过。37.2 的实际备牌实选与奥萨尔同次三张仍待原始记录。 [格式、职业及候选差集](../target/codex-firestone-continuation/actual-evidence/dec3-arena-sideboards-and-arcane/validation-summary.json)
- 补到历史玩家地下原片。DoseofCoffee 标记为 2026 年 8 月 7 日录制。30:00 的下水道之王战吼依次展示乌索尔、托尔托拉、伟岸的德拉克雷斯，印刷费用为 8、10、8。30:10 手牌右侧出现伟岸的德拉克雷斯，32:10 悬停可读 5 费，1:08:00 的败后补选确认是同轮地下竞技场。40:10 另一局再次展示三张固定备牌。Dreads 历史录像 37:20 可见本体，37:30 也展示同三张。两份原片未显示数字构建。按画面重建的 `258741` 双语普通和地下共四组生产回放读回三项、减 3 标注及唯一入手的 5 费伟岸的德拉克雷斯。37.2 实盘仍需同次选牌与手牌费用。 [30:00 战吼](https://www.youtube.com/watch?v=gfi-Xv8UpZw&t=1800s) · [32:10 手牌费用](https://www.youtube.com/watch?v=gfi-Xv8UpZw&t=1930s) · [同轮败后补选](https://www.youtube.com/watch?v=gfi-Xv8UpZw&t=4080s) · [Dreads 的三项](https://www.youtube.com/watch?v=sES4vOs7WXY&t=2250s) · [截图和双语回放回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-121805/king-evidence.json)

### 跳脸惊吓的黑暗之赐代理

- Firestone 58897–58924 从黑暗之赐代理 `EDR_102t` 反查施放来源，522778–522789 用该来源的当前职业筛 5 费及以上的恶魔。HearthMate 现在根据实际创建者、代理的父实体、相同控制方与公开显示标签核对这条链。对手手牌用真实来源和入手时职业查询。日志事件继续保留原始的 `EDR_102t`。父实体缺失或显示创建者指向另一张同名牌时，保持未知。
- 本机标准日志 `Hearthstone_2026_11_02_20_53_00/Power.log` 91293–91316 记录跳脸惊吓实体 109 创建代理 114。91469–91473 是同次三个选项。91647 将下水道小鬼 `JAIL_007` 放入手牌。91701、91734 创建两个牌库实体，91727、91761 分别公开为小鬼地狱火！ `JAIL_398` 和莫尔葛熔魔 `CORE_SW_068`，原始创建者均为代理。用生产入口回放时，三个实际选项均在我方当时的 5 张候选内。
- 原逐卡表按 `Discover` 的来源卡号归档，漏掉该局代理 `EDR_102t` 的一批。用父实体 109 和本方萨满职业接回 `EDR_882` 后，256589 的 Firestone 标准候选与当前 HearthMate 同为 5 个相同卡号。此批已并入逐卡矩阵。原始日志版本为 255790。
- 在同一局注入对手死亡骑士的相同结算，直接入手的隐藏牌显示跳脸惊吓为来源，并列出 6 张候选，与同职业同赛制的 Firestone 卡号集合完全一致。洗回再暗抽的测试牌保持普通抽牌；不同实体的同名来源和断开的代理链均未展开候选。我方出牌和选项是实战日志，对手暗牌行为用注入回放核对。仍待对手视角实盘、来源标签分次补发以及 Firestone 的 `TAG_SCRIPT_DATA_ENT_1` 独立回退样本。

### 野兽绊索与奥术绊索的洗入副本

- Firestone 515809–515828 将野兽绊索 `JAIL_879` 与衍生 `JAIL_879t` 绑定到同一五费野兽池。515148–515156、531121–531127 和 537001–537002 登记两种绊索的固定衍生。HearthMate 现把每张公开副本绑定到同方、同实体、同一出牌结算。副本须实际在牌库且具备抽到时施放标签。对手已使用行保留本次洗入的两张卡和后续真正施放记录。
- 11 月 1 日奥术绊索实体 16 的副本 104、105 在 520259、520287 行公开，520314 行结算封口。11 月 5 日野兽绊索实体 235 的副本 249、250 在 636508、636534 行公开，636559 行封口。两局的生产回放分别显示两张已知牌库衍生和两条来源结果。在原局末尾注入后续抽到时施放，两种牌各自剩一张牌库副本，并只在自己的已使用行增加一条施放记录。符文装饰原有逐副本回放通过。这两份本机原局覆盖洗入。野兽绊索副本的实际召唤见[地下竞技场原局](#触发的野兽绊索召唤量产品9号)，本机同屏仍待验收。固定衍生不计为 345 条主池的新直接样本。

#### 奥术绊索的公开原局与终局标签

- `248348` 标准天梯原始 XML 的赛制字段为 `type=7`、`format=2`。2 号猎人在 09:56:08.943042 用实体 46 打出奥术绊索 `JAIL_881`。实体 116、117 都在同次结算中以 `CREATOR=46`、`CASTS_WHEN_DRAWN=1` 公开为 `JAIL_881t`。用 `258741` 中英文卡库复跑，各在已用行读回两张结果，施法方牌库从 24 增至 26，无固定牌位。原局此后没有抽出这两张。在独立回放中从洗入后的同一检查点接入实体 116 的抽到时施放，牌库减至 25，仅实体 117 留在牌库，同次来源的施放详情增加一条。 [标准原局](https://hsreplay.net/replay/Y9BqyG8w4BcNHtbt3E2nfM) · [双语复跑](../target/codex-firestone-continuation/actual-evidence/dec3-one-ticket-tripwire/production-original.json)
- 10 月 5 日发布的国服龙猎原片附标准牌表。8:36 画面显示第二次打出本体时洗入的两张四伤衍生。8:53.7 猎人的武器攻击让法师从 11 血到 10 血并耗尽耐久，紧接着从牌库公开抽出「触发的奥术绊索」`JAIL_881t`。8:54.8 法师降到 7 血，右侧敌方随从由 9/5 降到 9/4，猎人法力始终为 3/7，随后补抽乌鳞斥候 `CATA_552`。同局两次施放本体，精确创建者和客户端构建号待证。36.2.2 官方将伤害从 5 改为 4，`258741` 双语卡文与画面中的四伤自动施放一致。37.2 公告修复的致死后无法结束对局仍待同版原局。 [洗入原片](https://www.bilibili.com/video/BV18rHJ6aEkE/?t=515) · [抽到时施放](https://www.bilibili.com/video/BV18rHJ6aEkE/?t=533) · [36.2.2 公告](https://hs.blizzard.cn/news/24293284/index.html) · [37.2 公告](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [时间点与双语牌面](../target/codex-firestone-continuation/actual-evidence/dec3-one-ticket-tripwire/tripwire-version-evidence.json)
- 该标准原局在第 16 回合先记录双方 `PLAYSTATE`，再写 GameEntity 数字标签 `204=3`。转换脚本现将数字 `204` 渲染为 `STATE`，识别其四个已定义值。修复前的双语回放保持局内，修复后各发一次本地胜利的 `GameOver`。同一 XML 转换前后只有 `STATE=RUNNING` 与 `STATE=COMPLETE` 两行变化。另有两份明确标为 `GT_ARENA` 的历史 XML 读回各自的一次终局标签。7 个转换断言和 8 项现有生成、洗入回归通过。 [转换脚本](../scripts/hsreplay-xml-to-power-log.py) · [HearthSim 枚举](https://github.com/HearthSim/python-hearthstone/blob/master/hearthstone/enums.py) · [三份原件的转换回执](../target/codex-firestone-continuation/actual-evidence/dec3-one-ticket-tripwire/converter-checks.json) · [修复前的回放](../target/codex-firestone-continuation/actual-evidence/dec3-one-ticket-tripwire/production-before.json) · [既有洗入回归](../target/codex-firestone-continuation/actual-evidence/dec3-one-ticket-tripwire/discover-shuffle.log)

### 秘典翻译官已用牌的实际解译

`BE_327` 在 37.2 的固定关联中有四种解译形态。已公开卡文分别描述召唤两个 2 费亡语随从、本回合下一个法术减 4 费、向其他随从随机分配 6 点伤害，以及获得随机相邻随从的属性值。Firestone 19.5.8 第 135588–135596 行同样列出这四个卡号。未见结算的本体仍可查看固定关联。 [现版卡库](https://api.hearthstonejson.com/v1/258741/zhCN/cards.json) · [随包关联](../data/firestone-pack.json)

11 月 15 日归档含一场 `255790` 狂野对局。对手实体 50 在第 380165 行打出，实际创建实体 123 托维尔先锋与 124 排污助理。第 380668、380696 行写入同一创建者 50，第 380727 行公开实体 50 改为 `BE_327t`。五个翻译官牌面及两张召唤牌的身份、卡文、费用和身材与 `258741` 逐项一致。 [两版卡面与公开事件](../target/coordination/overlay-removal/258741/tome-translator/version-and-rules.json)

已用牌详情在看到本次打出的同一实体、同一控制方和直接 `POWER` 块内的 `CHANGE_ENTITY` 后，显示当次已公开解译牌面。两张实际召唤仍单独按创建者和该次打出归属。后来独立生效的变形与较早召唤均不会进入最新打出的结果。 [定向回归](../crates/hm-core/tests/dynamic_related.rs) · [双语原始回放](../target/coordination/overlay-removal/258741/tome-translator/actual-replay.json)

`258741` 中英文生产卡库覆盖标准、狂野、普通竞技场和地下竞技场，共 32 次解译形态检查通过。核心和金标全量通过 1,629 项，5 项沿用原忽略标记。严格 Clippy 和桌面端检查通过。 [受控回放](../target/coordination/overlay-removal/258741/tome-translator/current-modes.json) · [全量回执](../target/coordination/overlay-removal/258741/tome-translator/core-golden-final.log)

Dreads 的 37.2 地下竞技场战士原片补到相邻随从分支。2:42:39 对手打出 `BE_327`，可用法力由 10 降至 6。2:42:44 翻译官以 5/4 位于 0/2 和 30/30 之间。2:42:45 开始揭示解译，2:42:48 翻译官变为 35/34，右邻保持 30/30。2:42:50 的历史牌面并列显示原卡和「获得一个随机相邻随从的属性值」，对应 `BE_327t3`（DBF 131121）。赛制由同轮两票入口与轮次结算确认，版本由同一录像前段的「亚煞极之战」活动确认。录像没有数值构建号、实体编号或原始事件块。 [当期活动](https://www.twitch.tv/videos/2946391260?t=8m28s) · [地下入口](https://www.twitch.tv/videos/2946391260?t=16m56s) · [打出](https://www.twitch.tv/videos/2946391260?t=2h42m39s) · [身材变化](https://www.twitch.tv/videos/2946391260?t=2h42m48s) · [并列牌面](https://www.twitch.tv/videos/2946391260?t=2h42m50s) · [本地取证回执](../target/codex-firestone-continuation/actual-evidence/dec2-2144-regular-entry/tome-translator-observation.json)

在当前工作区复跑 `258741` 双语四模式的 32 次受控检查。地下场收到同一对手实体在当次战吼中的解译变更后，已用详情只出现 `BE_327t3`。卡牌身材变化来自原片，原始 `CHANGE_ENTITY` 与属性标签的逐项核对仍待 37.2 日志。 [本轮回放](../target/codex-firestone-continuation/actual-evidence/dec2-2144-regular-entry/tome-translation-37-2-modes.json)

### 候选之外的卡牌结算

| 来源 | Firestone 19.3.2 和现版卡文 | HearthMate 实现与验收缺口 |
|---|---|---|
| 学校教师 `TSC_052` | 527178–527193 筛当次职业的 0–3 费法术。60390–60391 将固定入手产物识别为纳迦小学生 `TSC_052t`。66486–66489 取 `ADDITIONAL_PLAY_REQS_1`（515），81293–81296 将其作为法术 DBF 写进该实体的关联卡。 | 已接教师同方、同次战吼的固定产物。学徒详情按实体和当前对局显示已公开的那张法术。注入生产回放覆盖两个同名学徒学不同法术、错误控制方、错误创建者、未知值、错误牌型、变形和标签迟到。见 本机归档记录（不入库）。缺实际出牌与游戏内悬停样本。 |
| 符文装饰 `TTN_845` | 526941–526963 给 0–3 费职业法术池。59234–59252 从本次出牌自己的 `POWER` 中找到入手的所选法术，识别洗入副本。256589 中 `TTN_845e`、`TTN_845e1` 是抽到时施放的附魔。 | 候选已接。已证实的洗入副本记入双方牌库知识和对手当次出牌详情。对手副本的实际施放需由同一实体触发并结算，再记入来源牌详情。符文装饰自身的选项、附魔、施放与同屏仍缺直接样本。 |
| 蛛丝缝纫 `TOY_822` | 528128–528142 给 0–4 费职业法术池。`TOY_822e` 写明宿主随从死亡时施放所选法术。 | 已接候选与宿主亡语法术牌面。两次实选、附魔离场，以及沉默、变形和换控的验证范围见[原局实体记录](#地下竞技场里的蛛丝缝纫与躁动的愤怒卫士)。 |
| 广阔智慧 `RLK_546`、信任背摔 `WORK_001` | 531687 起为两次 0–3 费法术，附魔 `RLK_546e` 交换费用。531134 起为两次 0–5 费随从，`WORK_001e`、`WORK_001e2` 增加攻血。 | 候选已接。需逐次确认两张所选实体与费用或攻血附魔，同名两张也应独立。日志还没有两张的完整结算。 |
| 唤醒 `BT_006`、影像操作师 `GDB_723`、狂野的卡牌包 `MIS_104`、淹没的陨石 `TID_707`、血瓣群系 `TLC_449` | 519555、521605、532425、529304、516132 分别筛法师法术、德莱尼、野兽、奥术法师法术、1 费随从。440926 将生成临时牌纳入机制联动。唤醒、狂野的卡牌包、淹没的陨石的到期附魔分别为 `BT_006e`、`MIS_104e`、`TID_707e`。 | 五张已接候选。暗牌入手时，按同方、同次结算和已确认的公开创建者推导临时状态，游戏实际标签优先。五个来源均有具名产物；陨石有双方回合触发与弃牌录像。见[两场陨石亡语](#淹没的陨石在双方回合触发的亡语)和逐卡表。各来源的临时标签、清除和断线重建仍需对应原始日志。通用标签、到期和提前打出已有实盘回放，见下方临时牌条目。 |

- 符文装饰在本次出牌的同方 `POWER` 封口时，读取从隔离区入手、仍在手中的唯一已公开法术。洗入实体各自需要同一创建者、仍在牌库、`CASTS_WHEN_DRAWN=1`（也接受数字 1077）且已公开身份无冲突。11 月 2 日归档第 2643–2692 行的暮光时空跃迁者结算提供了同方洗入、创建者、抽到时施放标签的真实形态，所用牌是时空撕裂，符文装饰仍缺自身实盘。11 月 11 日真实开局加八种注入结算后，两个同名副本各有一条牌库与当次产物记录。一张离库后当前牌库只剩另一张。错来源、错身份、缺标签或不在同次结算的副本不进记录。选择身份迟到但在封口前公开时仍能识别。
- 11 月 2 日的时空撕裂 `TIME_025t` 实体 179 在第 28520 行公开，第 28540 行从牌库到手牌，第 28548 行开始自己的 `CASTS_WHEN_DRAWN` 触发。触发头里的 `zone=DECK` 沿用旧区。第 28579 行移至隔离区，第 28581 行才抽替换牌，第 28588 行结束触发。生产解析器在第 28588 行发出一次施放，创建者实体为 65。符文装饰已使用行只接受先前确认洗入且卡号、控制方和创建者都一致的副本。同名两份可分别归属，普通打出、反制、换控、创建者冲突和其它同名牌都没有记入。用归档开局注入符文装饰来核对绑定，直接日志来自时空撕裂。本项不改变 61 个直接样本的计数。
- 信任背摔的 Firestone 531152–531195 会从已打出随从的当前攻血减去印刷值，再筛同创建者的另一张暗牌。其它手牌增益也会进入差值，代码没有扣除。CardDefs 256589 的两种专用附魔只确认有属性增益。当前没有带实际附魔数值和两张实体的完整日志，保留原候选。广阔智慧在 Firestone 531686–531697 只登记原始候选，也没有按交换费用收窄。当前手牌公开费用可以显示，仍需实际交换时的费用和两张牌归属来判断是否可以收窄。

### 美梦放回牌库后再次抽到

- Firestone 517955–517969 按职业筛黑暗的龙骑士 `EDR_456` 的龙，81405–81418 从美梦 `EDR_100t8` 和黑暗之赐代理回查原创建者。11 月 5 日标准对战第 39173 行，黑暗的龙骑士实体 41 经代理 107 给对手生成实体 110。第 39177 行同一实体进牌库。第 39178–39183 行公开美梦的效果实体 113，其 `TAG_SCRIPT_DATA_NUM_1` 指向 110，`CREATOR` 指向 107。第 40613 行抽回 110，卡牌身份仍隐藏。
- 修正前抽回后有来源卡号，候选为空。修正后按相同产物实体、公开创建者和保存的结算序号恢复 52 张候选，和 Firestone 19.3.2 标准战士筛选逐卡号相同。抽牌回合照常更新。另在该帧注入换成法师、不同创建者和原始身份变形，前者仍取原战士候选，后两种候选保持未知。传奇商贩与跳脸惊吓的未选余牌仍按原来的隐藏抽牌处理。
- 这批实盘只覆盖黑暗的龙骑士标准局。狂野、竞技场、实际牌号揭示与游戏窗口同屏仍待核对。Windows 调试版 08:18 已构建。

## 对手隐藏候选与事后揭示

- 六份 255790 `Power.log` 通过生产解析器与详情入口回放，按同局实体追踪生成入手、`DISPLAYED_CREATOR`、来源牌离手及手牌揭示。总计扫描 572 次生成牌隐藏入手，其中 96 张属于共用规则、有公开来源、且后来揭示，覆盖 31 个来源。94 张揭示卡号直接命中。审计首次用了日内毫秒当绝对时间，导致部分夜间局的查询时间变成负数。改用日志文件绝对时间和 UTC+8 后，再沿 `DISPLAYED_CREATOR` 追踪来源牌的后续公开区变化。
- 两个表面差异都能在 11 月 9 日的同一份日志追到身份变化。狗仔队 `ETC_326` 的 123 号结果在 24159 行亮为普通随从契约咒术师，24184–24196 行给出 `TRANSFORMED_FROM_CARD=118481`、`SHIFTING=1` 和变形次数 5，指向传说随从米尔雷斯，晶化镜甲龙 `DINO_407`。窃贼工具 `JAIL_706` 的 141 号结果在 26040 行亮为锻造清理污染 `YOG_502t`，26057 行指回 `YOG_502`，26076 行确认 `FORGED=1`。这两条只能用变化前的身份对照生成候选。
- 用日志给出的两个原卡 DBF ID 回查，两张原卡都在对应隐藏实体曾返回的候选中。11 月 9 日的窃贼工具隐藏实体 141 回放显示 `costDelta=-2`，来源确认与候选查询走同一个实体。当前 96 张样本的结果可解释，覆盖仍限于已观察的 31 个来源及这六份日志。
- 复核 345 条现版卡文的费用条件。将大主教哈塔鲁 `GDB_136` 的固定减 1，以及详尽笔记 `GDB_844`、窃贼工具 `JAIL_706`、远古雕文 `UNG_941` 与 Core 版的固定减 2 接入已公开来源的手牌角标。与晚到的 `CREATOR` / `DISPLAYED_CREATOR` 按结算实体匹配。11 月 4 日日志 211511–211601 记录窃贼工具实体 162 创建实体 166、168，并将两张的费用均由 4 改为 2。只减一方、回合内减费、条件式与固定改为 1 费均需单独处理。

### 巅峰无限与挟持射线的固定减费

- Firestone 514250–514265 和 522182–522198 的两个生成入口分别给出恶魔随从和可发现法术。执行原函数的八组赛制输入时，猜测结果没有 `costModifier`。现版牌面规定挟持射线的随机恶魔减 2、巅峰无限发现的法术减 1。HearthMate 在来源自己的 `PLAY` 与同控制方 `POWER` 内观察到新实体入手后保存该效果，等同一个来源实体公开确认才显示。晚到的标签指向另一张同名牌时撤掉减费。[巅峰无限补丁说明](https://hearthstone.blizzard.com/en-us/news/23935323) · [挟持射线卡面](https://hearthstone.blizzard.com/pt-br/cards/111169-abduction-ray)
- 巅峰无限的压轴附魔 `ETC_206e` 走独立回手。挟持射线只有公开类型为随从的产物标减 2。若同次来源给出的隐藏实体公开为法术，该槽不展开恶魔候选，也不会当成当次生成的恶魔。类型未公开时减费保持未知。
- 在 11 月 11 日真实开局注入九种情况，标准和狂野的巅峰无限、普通和地下竞技场的挟持射线各自确认了减费。四组实际候选与 Firestone 按同名归一化后一致。其余场景覆盖压轴回手、可重复法术、缺类型、缺创建者、指错同名实体及确认后矛盾。20:31 Windows 调试版已构建。两张牌在本机仍缺实际隐藏产物日志，同屏待验收。

### 对手锻造后的候选

- Firestone 62128–62148 把 `FORGE_REVEALED` 转为手牌事件，77654–77696 按实体加锻造标记。HearthMate 原先只跟踪 `FORGED`，本机狂野日志中该标签到牌名揭示才出现。现在消费手牌区的 `FORGE_REVEALED=1` 公开事件，列表和棋盘手牌胶囊显示锻造标记，按该实体原生成候选与锻造牌号的对应关系收窄候选。
- 256589 快照的 20 张可收藏锻造牌均有对应牌。19 张由 CardDefs `FORGES_INTO` 核对，悼词宣诵者用 `COLLECTION_RELATED_CARD_DATABASE_ID`、锻造后卡文和 Firestone 关联确认。提尔之涕的可收藏版为 `TTN_855t`，锻造版为 `TTN_855`，熔火符文的锻造版为 `TTN_477t1`。[CardDefs 256589](https://github.com/HearthSim/hsdata/blob/31b034c26f24b8a66ece845ffd03c1ca397b9a02/CardDefs.xml)
- 11 月 9 日狂野日志 25830 行公开实体 141 的锻造，26040 行才揭示锻造清理污染 `YOG_502t`。回放中锻造前有 210 张窃贼工具候选，锻造后只剩 `YOG_502t`，手牌身份保持隐藏，减 2 费标记仍在。26031 行累计支付由 22 增至 24，生产解析器确认该次打出实付 2。鼠标停留在同一手牌上时，Chromium 中的候选卡图也从 210 张刷新为 1 张，两处锻造标记均出现。已构建 Windows 调试版，同屏实战待验收。

### 对手预备与通缉海报

- Firestone 68106–68124 将 `PREPARE_REVEALED` 的数值按实体转发，78756–78766 将投入的法力和额外减费相加。HearthMate 现保留每张对手手牌的预备减费量，0 视为动作信号复位。离开对手手牌或身份明确变化时清除记录。列表和棋盘手牌的悬停显示具体减费量，独立于其他费用修正。11 月 5 日日志 103423、103454、103455 行上报实体 54 的 `3 → 1 → 0`，117535 行揭示审判 `JAIL_326`，117576 行给出 `PREPARED=4`，实际打出支付 2。回放与 Chromium 均核对了隐藏状态下的「预备减 4 费」。[暴雪预备规则](https://hearthstone.blizzard.com/en-us/news/24276664)
- 通缉海报 `CAP_407` 的 Firestone 筛选位于 532115–532128，取生成方职业与中立的 5 费及以上随从，排除牌面已有预备、锻造、可交易的随从。补齐同版 CardDefs 的 10 条带牌面预备、但只给 `ReferencedTag` 的卡，连同已有 8 条共 18 张。通缉海报本身的引用标签用于授予效果。将该卡接入对手候选后，11 月 4 日标准对战中 `DISPLAYED_CREATOR` 指向海报的实体 89 和 157 均展开 113 张候选。实体 89 随后揭示为候选中的永恒龙士兵 `TIME_051`，实体 157 未揭示。[通缉海报卡文](https://hearthstone.blizzard.com/en-gb/cards/129888/)
- 用两端生产筛选对照通缉海报的 11 个职业和四种模式，按卡名比较，标准、狂野、普通竞技场基线、地下竞技场基线各有 11 个职业一致。通缉海报独立于原 345 条基线。没有确切来源的预备牌只显示已观察到的减费，仍待核对可用的身份约束。实际选秀与炉石同屏待验收。

## 实战发现选项与拼装效果

### 本局出现过的拼装组件

- 四份标准对局原始日志回放中，有 8 组本机玩家的公开拼装选项，共 32 个可确认半边的选项实体。11 月 4 日第 68895–68898 行以 `CRAFTABLE_FIRST_HALF_DBID`、`CRAFTABLE_SECOND_HALF_DBID` 的值 `1` 标出四个实体各自空着的半边。第 68929–68933 行确认来源为暗影塑形实体 98，痴梦树精实体 171、172 与宁静树人实体 173、174 各提供一组触发条件和效果选项。
- Firestone 79531–79533、79567–79571 按玩家牌组和拼装来源合并公开选项，90262、90332–90357 在排序时保留这些组件，即使统计占比四舍五入为零。HearthMate 用选项实体的半边标签确定组件，按本局玩家和来源记录，在组件卡图中保留符合赛制及卡面条件的观测。当前选项仍各自保留实体和半边，组件卡图按卡名对应的版本合并。
- 从回放用的统计副本中移除痴梦树精和宁静树人，再用同一段真实日志复现缺样本时的表现。旧版暗影塑形为 74 个组件，新版为 76 个，选择关闭后仍可看到这两张，对手同名牌未继承。其余真实选项的顺序和半边逐项核对。另直接执行 Firestone 原版合并与排序函数，两个零样本组件均保留。02:57:04 的 Windows 调试版已启动，仍待真实窗口中的拼装悬停、内存入口与竞技场复验。

- 生产解析器重放了本机现存六份 Power.log 的 77 局。按同局、选项编号、来源卡号和来源实体保留完整选项，合并逐条到达的快照。345 条共用规则中，10 个来源有可核对的主池选项，共 49 批、147 张。48 批来自标准，1 批来自狂野。实际选项按卡名均在 HearthMate 的当时候选和 Firestone 19.3.2 的同赛制参考候选里。蔽影密探的 14 批按公开选项的唯一共同职业查询 Firestone，逐批记录该职业取自选项；普通来源用日志记录的英雄职业。
- 另两批是独立效果。11 月 5 日第 442393 行是小朋友 `JAIL_458t4` 的下一次弹药三选一，上一结算已在第 442272 行公开战吼随从的来源。第 639134 行是拼装时间机器的克苏恩技能选择。第 638304 行把实体 257 的效果半段设为 `128215`，对应滑行者巨怪 `BE_204`。第 638998–638999 行确认亡语触发的正是拼装效果，随后创建四个技能实体。不能用普通战吼随从池或印刷版时间机器的回溯池来验证这两批选项。
- Firestone 4405–4406 和六个卡牌模块都使用同一套四项克苏恩技能。已给黑暗执事、克苏恩的子嗣、滑行者巨怪、克苏恩仪式、触须刺鞭和凌空守望补入同一份精确卡号列表 `BE_013t1` 至 `BE_013t4`。凝视的同名版本 `BE_013t6` 没有单独列为第五项。时间机器实体 257 修正前能显示拼装文字、没有候选；修正后，在手牌和场上两个生产详情查询中，都能从第二半段打开四张技能卡图，且与随后实际弹出的选项逐卡相同。
- 335 个来源在这六份日志里没有公开的主池选项，其中部分另有对手隐藏牌的揭示或归档数据。这里没有普通或地下竞技场的公开选项样本，也未用该结果替代游戏窗口同屏验收。
- 另回放三份 11 月 1 日归档日志的 102 局，新增 47 批、141 张公开主池选项，46 批标准、1 批狂野。两端候选均包含全部实际选项。安布拉的故事 `DINO_415`、烬鳞雏龙 `FIR_927`、列王遗宝 `TLC_334` 首次进入公开主池对照。此处烬鳞雏龙是归档狂野局第 83654 行，三个法术是 `YOP_035`、`TOY_891`、`TOY_511`。
- 同一批日志第 204159 与 621259 行是迅猛龙先锋的「维持时间线／回溯时间线」。它们使用 `ChoiceType=GENERAL`，两次最终都选了回溯，随后第 204396 与 621471 行启动 `GAME_RESET`。Firestone 在 99013 行登记两个时间线牌号并从发现统计排除。HearthMate 现在在解析到任一选项时就跳过该发现快照。对比归档前后，只有这两批从发现结果中移除。

### 小朋友的生成和换弹

- Firestone 536985–536989 给初始武器列四种弹药，给已装弹版本列另外三种。530628–530662 分开计算召唤 3 费随从和加入手牌的战吼随从。HearthMate 对武器实体的详情新增「可选弹药」卡图组。两种会产生随从的弹药同时显示各自的随从候选。对手隐藏手牌的详情继续按生成来源计算，只返回该牌可能是什么。
- `Hearthstone_2026_11_05_21_43_50/Power.log` 第 428086、429820、442393 行的三组真实选项，分别对应初始武器、弹药 `t1`、弹药 `t4`。三组与新版详情和 Firestone 均逐卡一致。战吼随从池有 396 个卡名，与 Firestone 标准牧师参考池一致，包含本次实际生成的 `END_013`。另外两种弹药按 Firestone 的精确卡号做了注入回放，`t3` 的召唤组只含 3 费随从。注入的对手隐藏战吼随从仍显示生成来源和减 2 费，不显示弹药。
- 中英文标签已随主窗、悬浮层和 Windows 调试版重新构建。游戏窗口同屏尚未验收。

## 归档选项与固定生成费用

- 妖术长官 `JAIL_806` 的 11 月 1 日标准天梯日志中，两次战吼分别把 `GBL_011e` 附到生成实体 227 和 229（第 631284–631303、631341–631360 行），公开费用从 5→0、8→3。现按同一结算、创建者和附魔目标标记各自减 5。套牌没有法术的条件继续按牌面处理，未知的对手起始牌表不用于推断减费。Firestone 521437 的标准萨满候选与 HearthMate 同为 87 张，两张实盘产物均命中。
- 昼夜节律术师 `TIME_102` 在 11 月 11 日标准日志第 17138–17160 行给熔岩猎犬实体 168 生成 8 费并挂 `TIME_102e`。第 18947–18972 行在持有者下一回合产生独立 `GBL_003e`，费用降到 7。Firestone 517188–517241 用入手回合与当前回合的差计算展示值，HearthMate 按附魔实际生效与公开 `COST` 更新。候选仍按印刷 8 费筛，标准萨满两端均为 42 张，包含熔岩猎犬。投影对手视角、再隐藏其身份和费用的回放依次给 8、8、7，离手后消失。改错附魔目标的对照不会给对应手牌加减费。真实对手暗牌在日志中是否能看到附魔、以及重连和同屏待验收。

- 256589 的 `discover-offerings.json` 在 345 个规则卡号里覆盖 167 个，累计 2,168,162 次选项计数。逐来源将结果卡名与两端在已跑赛制和职业下的候选并集对照。蔽影密探补入 44 个带职业标签的生产候选查询后，2,075,454 次在两端并集中均有匹配，41 次只在 HearthMate 并集中，191 次只在 Firestone 并集中。剩余 31,103 次是两端均未列出的可收藏牌，另有 61,373 次指向非收藏牌。这份聚合没有同局施法方、阶段与选项归属，已经看到同一来源下面混入后续抉择和衍生牌。
- 只在 Firestone 并集出现的 191 次来自四个来源与结果配对。蛙生和命源分别关联克苏恩的子嗣 174、5 次，扎罗格的王冠和狡诈拷问者分别关联乐队经理精英牛头人酋长 11、1 次。两张结果带 `DONT_PICK_FROM_SUBSETS`，按 Q25 继续应用普通生成禁配，等能确认来源实体、候选阶段和赛制的实际选择日志。
- 列王遗宝 `TLC_334`、奈瑟匹拉，脱困古灵 `CATA_527t2`、超级新星 `GDB_301`、崩坏的卡洛夫 `JAIL_448` 与奥拉基尔，风暴之主 `CATA_153` 的牌面固定将生成牌费用设为 1。入手日志明确创建者，或晚到的 `DISPLAYED_CREATOR` 与入手时的结算实体吻合，才显示「生成时费用」。隐藏牌仍保留原来的来源和候选，费用修正也保留独立角标。提示已去掉对所有费用修正都归因给纯净圣母的错误说明。麦琳瑟拉的累计消费条件及永时坚垒的下一张牌条件仍需对应实体和触发证据。
- 崩坏的卡洛夫的亡语另有明确的 1/1。11 月 1 日标准实战中，实体 44 在第 215887 行触发亡语，随后实体 181、184、187 分别在第 215903、215919、215935 行公开同一创建者。新版要求来源归属与触发结算同时确认，三个暗牌位均标为「未知随从」，手牌详情显示生成时 1 费、1/1。实体 187、181 后来揭示为 `BE_337`、`BE_856`，公开的 COST/ATK/HEALTH 均为 1。实体 184 仍未揭示。生产回放中三张各有 170 张候选，Firestone 522974–522983 的标准牧师基线也有 170 张，两个公开产物均在两端池内。逐卡矩阵新增两条暗牌揭示证据，已有的触发关联未重复计数。12:27 已构建主窗、悬浮层和 Windows 调试版。游戏内同屏仍待验收。
- `Hearthstone_2026_11_05_21_43_50/Power.log` 第 290244–290246 行记录隐藏手牌实体 197 入手并由列王遗宝实体 41 创建。第 290323–290327 行揭示为生命绽放 `MEND_042`，并给出在手费用 1。回放中来源确认前无费用标记，确认后该隐藏实体有 1 费和原来的 16 张候选，包含生命绽放。把该帧送进构建后的悬浮层，记牌器和棋盘手牌胶囊均显示 1，身份仍为隐藏。
- 11 月 9 日狂野日志中，寻物解谜 `TOY_037` 实体 65 的三个选项在 27321–27325 行。扰咒术实体 186 在 27349 行入手，27375 行记录费用由 3 改为 1。用同一条入手事件构造对手隐藏视角，确认来源后显示生成费用 1。原有 23 张候选仍覆盖该局全部三项。Firestone 521478–521492 的狂野法师候选为 27 个卡号，按爆炸符文、法术反制、寒冰护体、绿洲盟军的核心与原版合并后，23 个卡名完全一致。[寻物解谜卡文](https://hearthstone.blizzard.com/en-us/cards/102449-hidden-objects)
- 同一局本机留存片段中，12603、12622、12625、12648 和 12797 行分别对应选中、入手、创建者、费用改为 1、置入奥秘区。两处对手手牌显示现在先取已确认生成牌的公开当前费用，当前费用未知时沿用生成时费用，悬停单独保留生成时费用。身份仍按原来的公开信息显示。跨职业的寻物解谜和奥术锁匠保留原候选规则，仍待当前补丁的实战样本。
- Chromium 用同一来源和实体编号喂入五帧。仅知道生成费用和公开实际 1 费时，两处均显示 1；随后注入公开费用 0 和 3 时，两处跟着更新，悬停仍写生成时费用 1；费用均未确认时留空。牌面身份始终隐藏，棋盘标记可显示公开的来源和牌型。0 和 3 是定向注入，实际对局片段只确认了入手时改为 1。新版游戏窗口验收待补。
- 嗜法者 `AT_007` / `WON_344`、巨型剧斗 `TID_715` 只给施放方得到的牌减 2。只有确认是对手施放、且该牌进入对手手牌时才标减费。安插证据 `REV_313` / `CORE_REV_313` 确认来源后只在入手回合标减 2，下一回合撤销这项减费。Firestone 528792–528805、517254–517265、525512 的生成筛选用于确认卡牌身份范围。三种减费的对手视角通过注入入手和回合事件核对，当前无实盘对应场景。Windows 调试版已构建。[嗜法者卡文](https://hearthstone.blizzard.com/en-us/cards/105688-spellslinger) [安插证据卡文](https://hearthstone.blizzard.com/en-us/cards/77654/)

### 许愿井与支配仪式的固定 1 费

- 从 345 条的 256589 牌面筛出 9 个将产物或下一张牌设为 1 费的来源，7 个对其生成产物无额外费用条件，另外两个是麦琳瑟拉和永时坚垒。此前 7 个来源只接了 5 个费用标记。补许愿井 `WW_415` 与支配仪式 `BE_090t2`。Firestone 532534–532550、526786–526799 给这两张登记了候选，两处 `guessInfo` 都没有写费用。费用依据同版卡文。
- 许愿井保留其他职业的传说随从和合法巨型。支配仪式保留能先召唤再复制的传说随从。它在离开 `SECRET` 区前生成复制时，记录公开仪式实体。仪式离场后，同一实体的迟到来源仍能确认候选及费用。已经记录了确切生成动作时，指向另一实体的迟到 `DISPLAYED_CREATOR` 无法确认候选或费用。显式 `CREATOR` 仍可独立确认。
- 用生产解析器注入构筑和竞技场日志形状，验证直接来源、晚到同实体、同名不同实体、我方来源和条件未证实的麦琳瑟拉。对手为潜行者的四种模式中，许愿井的标准、狂野、普通与地下竞技场分别有 119、511、100、100 张候选，按卡名和 Firestone 一致。支配仪式分别为 167、818、153、153 张，狂野保留对 `ETC_080` 的通用禁配差异。两个来源目前都缺真实生成日志。Windows 调试版已于 08:09 构建。

### 梦境之龙麦琳瑟拉的生成费用与当时职业

- `Hearthstone_2026_11_01_15_36_15/Power.log` 第 587796 行确认麦琳瑟拉 `CATA_140` 实体 253 还差 22 点。第 588002 行打出，第 588038 行开始生成特效，实体 321–328 分别以 5、4、3、2、6、6、2、9 费入手。八张的创建者均为 253。第 588266 行来源计数重置为 25。原始样本为本机玩家的标准天梯，将八张牌的身份隐藏并反向投影到对手侧后，原版与修正版的候选都覆盖全部真实结果。
- 直接运行 Firestone 523882–523898 的两个入口，共 44 个赛制与职业组合，均只报告随从类型、龙种族及候选。此局开场为萨满，实体 53 在第 576279 行变为战士英雄 `HERO_01bn`。用结算时的战士运行 Firestone，86 张均在 HearthMate 的 87 张内。唯一差异为 HearthMate 按既有随机生成口径保留麦琳瑟拉本体。按开局萨满复算会额外纳入灌注牌金萼幼龙 `EDR_451`，该张不在战士当次候选。
- 只在来源实体明确记录 `TAG_SCRIPT_DATA_NUM_1=0`，且自己的战吼结算及专属入手特效都吻合时，给该批结果保存 1 费证据。每张暗牌等公开创建者确认后才显示。用真实日志注入零值，8 张均显示 1 费，来源重置后保持。原 22 点、作废值、错误创建者和错误特效均未显示 1 费。11 月 12 日 11:10 已构建 Windows 调试版，达成条件后的原始对局与游戏内同屏仍待验收。

## 竞技场发现统计与赛季回退

- Firestone 72435–72463 从 `stats/discover/latest` 取记录中的牌号。2435–2454 在有效系列表可用时按系列筛，只有缺少系列表才借用这些牌号。11 月 10 日的本机缓存有 498 张，标记 `patch=255130`。其中 23 张不可收藏，按原始卡号能归入四个名单外系列，同时缺黑暗帝国、泰坦、决战荒芜之地和胜地历险记。该观测不能决定 37.0 的合法牌范围。
- 用这份缓存和 256589 卡库直接复现。修正前数据被拒收后，`arena_set_legality` 仍返回未知，普通和地下竞技场的 `BE_220` 悬停候选从各 65 张变成无候选。修正后已核实的 37.0–37.0.2 轮换继续生效，拒收诊断仍保留。两种模式均恢复与离线状态完全相同的 65 张。未覆盖的新卡库版本、未知系列哨兵仍有各自的判断。[暴雪 37.0 赛季公告](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes)
- 另核对 11 月 10 日普通和地下竞技场的全职业选秀统计。两份各有 1,073 个有出选记录的 ID，其中 210 个的原始系列不在七系列内，但在 Firestone 卡库都有同组的赛季内版本。`JAIL_315` 在两份都没有观测。官方已从选秀移除的基希克斯 `BE_090` 仍各有 179、1,501 次记录，说明该窗口不能当成现时精确名单。`CORE_EDR_004` 在两份都有数据，新核心版本 `CORE_EDR_004_2026` 缺原始行，待核对其选秀统计版本回查。[暴雪 37.0.2 选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311)
- 12 月 2 日 37.2 上线后，Firestone 的竞技场统计元数据仍标为 `256589`，502 条发现观测也逐条标为 `255130`。普通、地下的 `past-3` 都记录了同样的 1,073 个出选卡号，其中已移出选秀的 `BE_090` 仍分别计为 1 次和 12 次。两种模式的 `last-patch` 与 `past-3` 统计没有逐场的客户端构建号。37.2 已调整黑暗帝国系列的选秀频率，当季精确名单和频率以实际选项继续核对。 [暴雪 37.2 公告](https://hs.blizzard.cn/news/24315645/index.html)
- 竞技场后台现在按统计时间窗提交普通与地下的数据。跨窗时清掉两种模式的旧卡表和职业表，并发布本轮已取得的新表。同一个窗口临时取数失败时，仍沿用已提交的数据。受控回归覆盖单模式取数、职业先到和旧请求晚到。

### 公开选秀与生产回放

- HearthArena 评分页的 1,160 个不同卡号均能在 258741 英文卡库找到。其中 1,057 个同时出现在 Firestone 两种 `past-3` 选秀统计。评分页仍列出基希克斯，也没有发布所用的客户端版本和普通、地下分项。当季选秀资格仍依据暴雪公告和可关联到当局的候选。 [HearthArena 评分页](https://www.heartharena.com/tierlist) · [暴雪选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311)
- 四份 HearthArena 公开记录的 120 轮中，有 108 轮保留三张候选。按原始卡号、位置及已选记录，分别送入普通与地下竞技场的中英文生产评分入口，四组均核对 324 张候选卡面、顺序与该模式的出选样本数。公开记录没有客户端版本及模式，回放中的这些上下文由测试指定。两局分别在第 19 和第 29 轮给出原始熊猫人，两次都未选择它。熊猫人的具名结果已在标准录像核对，竞技场仍可继续补样。回放结果保存在 `target/coordination/overlay-removal/258741/arena-current/heartharena-production-offers.json`。 [死亡骑士选秀](https://www.heartharena.com/arena-run/dc72y3) · [术士选秀](https://www.heartharena.com/arena-run/awnmal) · [标准录像](#原始熊猫人在标准触发后给法师无穷烈焰)
- 用 Firestone 的普通竞技场 `last-patch` 原始样本复现了基希克斯排在术士参考榜第一。样本仍记录 185 次出选，以及带该牌的 742 局、491 胜。现在参考榜在已核实的 37.0.2 至 37.2 构建范围内，按暴雪公告在排名前筛掉这张牌。相同数据的中英文生产回放均已移除该榜行。回归覆盖普通和地下两种模式，真实候选和已选牌的评分照常使用原始记录。支配仪式的生产查询在四种模式共 44 个职业组合中继续列出基希克斯。 [暴雪选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311)
- 北京时间 12 月 3 日 04:36 重取近三日选秀表，数据截止 03:25。普通与地下分别记录基希克斯出选和实选 2／2、19／19，缺逐局构建号、选秀时间及同组候选。37.2 已知问题的禁牌栏说明的是持有禁牌后退赛并退票，37.0.2 的基希克斯条目明确写在移出选秀池一节。当版恢复选秀资格仍需对应公告或同局的实际选项。 [37.2 已知问题](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567) · [37.0.2 选秀调整](https://news.blizzard.com/en-us/article/24307311/37-0-2-patch-notes) · [两张统计表](../target/codex-firestone-continuation/actual-evidence/dec3-version-refresh/kithix-current-slice.json)
- 轮次日志延迟时，实时评分优先采用与候选同帧读取的赛制。切换普通与地下竞技场会清除上一赛制的候选回放。短暂漏读赛制时沿用最近确认值，已确认赛制缺样本时保留选项并将统计留空。把下面两段地下竞技场原片的八轮具名选项分别投给两种模式的生产评分入口，双语共 96 条均命中对应统计表。同为拆迁修理工，Firestone 的 `last-patch` 全职业表在普通竞技场记录 22,680 次出选，在地下竞技场记录 252,040 次。普通模式这部分是按相同选项复算，37.2 普通竞技场原局仍待补。结果在 `target/coordination/overlay-removal/258741/arena-current/selection-mode-258741-production.json`。 [宿主回归](../crates/hm-app/src/stores_tests.rs)
- 切回一轮已经记录的选秀时，按轮次标识清除上一轮候选和评分缓存。回到地下轮且内存漏读赛制的受控回归中，空帧不带入普通轮的选项，收到本轮选项后以已记录的地下赛制评分。同一轮重复收到开始事件仍过滤已经选走的候选。竞技场数据层通过 92 项。全量桌面宿主回归通过 1,055 项，3 项按原标记忽略。 [轮次切换处理](../crates/hm-data/src/arena/store.rs) · [宿主回归](../crates/hm-app/src/stores_tests.rs)
- 12 月 2 日查到的三段更新后录像里，Neogreg 和 pluivzhs 在旧轮结束后画面均返回地下竞技场，两人随后在该入口开始新一轮选秀；Vlady 的录像直接显示地下竞技场的当前轮。普通竞技场样本需要确认单票入口或两败结束的计分画面，并与同一轮的选项相连。 [Neogreg 23:13](https://www.twitch.tv/videos/2946422241?t=0h23m13s) · [pluivzhs 1:26:30](https://www.twitch.tv/videos/2946606257?t=1h26m30s) · [Vlady 8:20](https://www.twitch.tv/videos/2946395055?t=0h8m20s)

#### 参考榜中的可入牌库英雄牌

- 12 月 3 日读取 Firestone 普通、地下各自的 `last-patch` 选秀与对局表。加拉克苏斯大王 `EX1_323` 在术士分表中分别有 1,671 次出选、344 次实选，以及 9,163 次出选、1,669 次实选。全职业地下表有 9,122 次出选。公开补丁元数据仍标 256589，聚合没有逐场构建号。普通和地下全职业表中有出选记录的 1,078 和 1,123 个卡号均能在 258741 中英文卡库中找到。 [普通术士表](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/warlock.gz.json?v=6) · [地下术士表](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/warlock.gz.json?v=6) · [八份原表回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/fetch.json) · [补丁元数据](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/upstream-patches.json)
- 参考榜曾在排序前排除所有英雄类型。现在按卡库区分可入牌库的收藏级英雄牌、初始英雄、皮肤和英雄技能。258741 的 `EX1_323` 是 8 费术士英雄卡，非收藏形态 `EX1_323h` 仍排除。对局统计中的雷诺和灭世者死亡之翼因缺当表的出选记录仍不进入参考榜。双语、两赛制及两种统计范围共 8 组生产入口验证通过，这批完整公开表中的加拉克苏斯大王按样本评分仍在前 30 之外。144 项数据层竞技场回归、948 项全量数据层测试、46 项宿主竞技场测试及数据层测试目标严格 Clippy 通过，数据层 6 项沿用忽略。 [修前复现](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/before.log) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/production.json) · [全量数据层](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/data-all.log) · [竞技场宿主](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/host-arena.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/data-clippy.log)

#### 加拉克苏斯战吼作为拼装组件

暴雪 37.2 修复了拼装随从调用加拉克苏斯战吼时替换英雄技能的问题。258741 的中英文组件表对原版 `EX1_323` 和核心印次 `CORE_EX1_323` 均显示装备 3/8 血怒。两印次、双方、四模式和两种语言共 32 组受控生产回放均读回拼装卡的两段说明与血怒实体 `EX1_323w`，英雄技能继续使用原实体。对照中，日志明确显示新技能 `EX1_tk33` 入场时，追踪器才更新对应玩家的技能槽。沿用现有后台。37.2 的拼装实战日志待补。 [暴雪 37.2 修复说明](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [拼装组件表](../data/rules/assemble.json) · [双语受控生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/assemble-production.json)

#### 37.2 中文选秀与模式辨认

- 古尔丹 12 月 2 日上午场第二集 34:42 写明「地下竞技场」，入场需两张通票，规则为 12 胜或 3 负。画面随后进入同一轮的英雄选择、法师传说组和普通三选一。35:48 的三张牌为消散的回忆 `TIME_040`、虚无残遗 `END_026`、库区守卫 `BE_151`。36:00 的三张为贪婪的伴侣 `WW_901`、搁浅巨鲸 `VAC_934`、淘金客 `WW_391`，此时右侧牌表已经有虚无残遗。第一集 12:00 展示的是传说组，克苏恩的子嗣 `BE_014` 在 256589 和 258741 都是 4 费 2/2。录像能确认模式与选项，原局构建待核。生产复跑使用 `258741` 中英文卡库。 [第一集传说组](https://www.bilibili.com/video/BV16D1rzEEij/?p=1&t=720) · [两票入场](https://www.bilibili.com/video/BV16D1rzEEij/?p=2&t=2082) · [法师传说组](https://www.bilibili.com/video/BV16D1rzEEij/?p=2&t=2100) · [35:48 选项](https://www.bilibili.com/video/BV16D1rzEEij/?p=2&t=2148) · [36:00 选项与已选牌](https://www.bilibili.com/video/BV16D1rzEEij/?p=2&t=2160)
- 两组三选一分别送入普通和地下的法师统计，双语共 24 条评分。六张牌均保持原顺序、牌名和费用，两种模式各自取正确的出选样本数。库区守卫的法师出选样本为地下 29,583 次、普通 2,437 次，两个切片的高胜档从 6 胜和 4 胜起算。地下评分与画面可读的九个总体或高胜选取率双语共比较 18 次，其中 14 次保留一位小数后相同，最大差约 0.065 个百分点。普通评分是同一批选项的对照。职业表凭据与复跑见 `target/codex-firestone-continuation/actual-evidence/dec2-normal-arena/` 中的 `mage-public-stats-receipt.json`、`cn-arena-production-mage.json` 和 `cn-arena-visible-rates.json`。竞技场定向开发测试 146 项通过。 [普通法师选秀统计](https://static.zerotoheroes.com/api/arena/stats/draft/arena/last-patch/mage.gz.json?v=6) · [地下法师选秀统计](https://static.zerotoheroes.com/api/arena/stats/draft/arena-underground/last-patch/mage.gz.json?v=6)
- wtybill 在活动上线后打开地下竞技场，画面同时显示 2 胜 2 负、第三个空的败场格和可继续对局的按钮。后续分集继续使用这轮法师套牌。普通竞技场的两败证据须是同轮终局，需与该轮具名三选一及 37.2 版本线索一并核对。目前仍缺满足这些条件的普通竞技场公开原局。 [地下竞技场仍在进行](https://www.bilibili.com/video/BV1ZC1vzfES1/?p=3&t=3150) · [后续对局](https://www.bilibili.com/video/BV1ZC1vzfES1/?p=4&t=35) · [暴雪两种模式的入场与收场规则](https://hs.blizzard.cn/news/24208800/index.html)
- 12 月 2 日午间复查 B 站和 Twitch 的公开录像。近期可读的中文选秀为地下场，后续抽查的两条 Twitch 回放画面为天梯、收藏或其他游戏。另有一场竞技场直播可见萨满 4 胜 2 负，但当前公开画面缺同轮的选秀和入场。索引及抽查画面位于 `target/codex-firestone-continuation/actual-evidence/dec2-normal-arena/`。本机最近的客户端日志仍为 `37.0.0.0 / Data 37003`，该次 `Power.log` 为空。 [Twitch 天梯片段](https://www.twitch.tv/videos/2946761439?t=2h14m20s) · [Twitch 收藏片段](https://www.twitch.tv/videos/2946782220?t=1h13m20s)
- 帝国余孽取证后再核 12 月 2 日更新的 B 站、YouTube 与 Twitch 公开索引。三条带竞技场标题的 Twitch 归档中，两场已登记为地下竞技场，另一次抽查至 3:03:20 仍在用同一副潜行者天梯套牌。午间萨满主播尚未刊出当天的公开归档或片段。虎牙可读的选牌和匹配片段分别发布于 9 月 30 日及 11 月 3 日。37.2 仍缺同一轮中可相互核对的单票或两败终局与具名选项，检索回执位于 `target/codex-firestone-continuation/actual-evidence/dec2-remnant/`。 [Twitch 后段天梯](https://www.twitch.tv/videos/2946761439?t=3h3m20s) · [虎牙 9 月选牌片段](https://www.huya.com/video/play/1127603220.html) · [虎牙 11 月匹配片段](https://www.huya.com/video/play/1131496520.html)
- Dmoney 的 12 月 2 日公开回放第 1:49:15 明确显示 `Play Standard`，选择自组机械猎 `Mech DR`。3:02:10 配对框底部滚动到普通竞技场介绍，后方仍是同一套牌选择界面。3:11:15 的四张牌处于 `Starting Hand` 留牌画面，右侧仍是 `Mech DR`，左下显示天梯等级。该回放用于排除配对提示误判。 [标准入口](https://www.twitch.tv/videos/2946747331?t=1h49m15s) · [配对提示](https://www.twitch.tv/videos/2946747331?t=3h2m10s) · [天梯留牌](https://www.twitch.tv/videos/2946747331?t=3h11m15s)
- Redbeard 北京时间 12 月 2 日 13:44 开始的公开回放，0:03 显示 `The Underground`、0 胜 0 负和三个败场格，0:29 进入这轮的英雄三选一。该轮从地下入口继续选秀。 [模式画面](https://www.twitch.tv/videos/2946874268?t=0h0m3s) · [同轮英雄选项](https://www.twitch.tv/videos/2946874268?t=0h0m29s)
- 同一直播 1:25:40 购票面板选中两张通票，随后进入新的地下法师轮次。1:27:20 的具名选项为机械侏儒向导 `TTN_076`、虚无残遗 `END_026`、页岩蛛 `DEEP_034`，下一组选项出现时牌表已加入机械侏儒向导。2:13:00 第二败后同轮换牌，2:27:00 第三败结束并增加 37.2 的活动进度。1:19:00 的观战等待框把 sQuERia 的模式统称为 `Arena`，1:20:00 对局左下有三个败场格。同日新增的战士录像也有三个败场格。普通竞技场仍缺同轮具名选秀与第二败记录。 [两票购买项](https://www.twitch.tv/videos/2946874268?t=1h25m40s) · [三选一](https://www.twitch.tv/videos/2946874268?t=1h27m20s) · [已选牌表](https://www.twitch.tv/videos/2946874268?t=1h27m24s) · [第二败换牌](https://www.twitch.tv/videos/2946874268?t=2h13m0s) · [第三败与活动进度](https://www.twitch.tv/videos/2946874268?t=2h27m0s) · [观战三败场格](https://www.twitch.tv/videos/2946874268?t=1h20m0s) · [战士录像](https://www.bilibili.com/video/BV1ms1qzSE2T/?p=1&t=360)
- 北京时间 12 月 2 日 14:05 按新手、回流、单票、五胜和两败补查六组 B 站查询、八组 YouTube 查询和 Twitch 的当日归档与直播标题。公开索引未给出可匹配同轮入场、具名三选一及第二败终局的 37.2 普通场。已知地下场和天梯队列提示仍保持原判定。本机最近的客户端会话也无 `Arena.log`，该次 `Power.log` 为空。 [本轮检索回执](../target/codex-firestone-continuation/actual-evidence/dec2-open-cases/) · [37.2 国服公告](https://hs.blizzard.cn/news/24315645/index.html)
- 14:20 后另查 15 个小频道的公开直播预览，并沿档案抽查四个开场及后续画面。两条可直接辨认天梯奖励星或组好的套牌选择页。新发布的中文联赛两集都显示地下选秀画面，第二集还显示换牌。补查公开官方论坛时未找到能绑定这次补丁普通场、实际选牌与同一轮次的日志。37.2 普通场的实战验收仍待原局。 [天梯奖励星](https://www.twitch.tv/videos/2946868505?t=0h1m15s) · [套牌选择页](https://www.twitch.tv/videos/2946883862?t=0h2m5s) · [联赛选秀](https://www.bilibili.com/video/BV1er16ziEcj/?p=2&t=8) · [公开检索回执](../target/codex-firestone-continuation/actual-evidence/dec2-mode-markers/)
- 按北京时间 14:25 的普通场对局分表缩小原片搜索。奥术封印记录到对死亡骑士打出两次、对法师一次。帝国余孽对萨满祭司两次，对德鲁伊、牧师和战士各一次。上古之神的低语对死亡骑士、法师和战士各一次。这些分表没有对局 ID。卡牌统计与选秀统计合并后，258741 双语生产评分通过 12 组，普通场保留出选及选取数据，打出胜率样本不足 100 时留空，三张活动牌均带低样本标记且无推荐。 [活动牌数据](#首批活动牌在两种竞技场的选秀统计) · [对手职业及原表回执](../target/codex-firestone-continuation/actual-evidence/dec2-event-arena-trace/latest-card-and-draft-receipt.json) · [复跑回执](../target/codex-firestone-continuation/actual-evidence/dec2-event-arena-trace/event-match-production.log)
- 低语录像的新候选 Bonmarroe 在 2:05 展开自组套牌 `Drest`，牌表中有两张低语，41:40 显示对局留牌。Redbeard 的归档继续查到 58:20，39:30 的备战画面为潜行者 1 胜 1 负，仍有三个败场格。当前仍缺能单独确认普通场模式并保留同轮具名三选一的 37.2 录像或日志。 [自组套牌](https://www.twitch.tv/videos/2946647654?t=0h2m5s) · [对局留牌](https://www.twitch.tv/videos/2946647654?t=0h41m40s) · [地下备战](https://www.twitch.tv/videos/2946874268?t=0h39m30s)
- 北京时间 15:01 复查 Twitch 最新 100 个归档和 82 个直播条目，三条新增归档的标题指向战棋或冲传说。另检查六张正在直播的预览。挽歌的新补丁录像第五集 12:00 显示双方天梯排名 95 和 158。曾发布 35.4 普通场原片的 Schmoopydady HS 最新归档标为狂野冲传说。此次范围内仍缺能把 37.2 普通场身份、具名三选一和第二败连到同一轮的原局。 [Twitch 索引](../target/codex-firestone-continuation/actual-evidence/dec2-studies-soot-route/fresh-twitch-public-index.json) · [挽歌天梯画面](https://www.bilibili.com/video/BV1St1zzxExk/?p=5&t=720) · [Schmoopydady 新归档](https://www.youtube.com/watch?v=_R0PD7bWUkE)

- 19:45 复查三份 HearthArena 公开轮次，战绩分别为 6 胜 3 负、8 胜 3 负和 6 胜 3 负，均超出普通竞技场的上限，页面也缺少可验证的补丁号。 [三份选秀战绩与回执](../target/coordination/overlay-removal/258741/further-deck-sources/public-arena-receipt.json) · [暴雪普通场规则](https://hearthstone.blizzard.com/en-us/news/24208800/hearthstone-arena-expands-with-new-underground-mode)

#### 37.2 日韩俄公开录像复核

- 12 月 2 日北京时间 15:20，韩国直播平台 치지직 的 플러리 画面同时出现法师对局内的发现选项和三个败场格。이섭섭 的画面要求从牌组中移除五张牌，为地下竞技场败后换牌。两路公开直播时间轴当时只有末端约半分钟，前后同频道列表也未发布这两场的完整回放。同日另一条可读的 37.2 归档在 0:18 显示克苏恩的子嗣改动，8:00 至 3:55:00 的抽查画面为构筑对局与留牌。 [플러리直播](https://chzzk.naver.com/live/fe558c6d1b8ef3206ac0bc0419f3f564) · [三个败场格](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/chzzk-flurry-screen.jpg) · [이섭섭直播](https://chzzk.naver.com/live/65ef4db0b56a4ba207ffbb5d49ee4bb2) · [移除五张的画面](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/chzzk-seopseop-screen.jpg) · [已发布录像](https://chzzk.naver.com/video/16467339)
- 两条韩语 YouTube 竞技场新发布录像的作者简介分别注明原播日期为 11 月 29 日和 30 日。俄语 Dark sorrow 的当天上传从死亡骑士实选开始，0:10 有传说组，0:25 有同轮普通牌三选一。官方说明两种模式都可出现传说组。这条录像缺可核的 37.2 开场标志和普通场第二败终局。日语搜索返回的竞技场相关新结果为英文作者 dreads 的自动翻译标题，内容为 12 胜回合。可读索引中仍缺能用牌表和时间串起普通场入场、具名实选及第二败的 37.2 轮次。 [韩语 11 月 29 日原播说明](https://www.youtube.com/watch?v=t44CmdVwwxM) · [韩语 11 月 30 日原播说明](https://www.youtube.com/watch?v=dul1hRG3628) · [俄语原片选秀](https://www.youtube.com/watch?v=ZciOE8j7Mz0&t=10s) · [暴雪两模式规则](https://hearthstone.blizzard.com/ja-jp/news/24208800) · [公开索引与抽查回执](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/)
- 当前工作区 `Arena.log` 解析回归 9 项通过，包括实际选中去重、重选日志仍归同一轮以及终局标记。 [回归回执](../target/codex-firestone-continuation/actual-evidence/dec2-international-arena/arena-log-regression.log)

#### 37.2 普通竞技场整轮片源复核

- 이섭섭 12 月 2 日新发布的原片在 2:30 展示随 37.2 上线的星界尤格-萨隆，在 5:50 显示活动奖励。战士 7:00 具名选秀后，25:00 是一败且留有两个空败场格，1:06:00 显示第三败和活动进度。1:06:26 返回地下大厅，随后进行法师选秀。1:08:46 再次清楚显示地下大厅与两票入口，接着换为恶魔猎手选秀。这三轮转场提供地下竞技场的实证，普通场同轮仍待片源。Redbeard 录像最新的死亡骑士也在败后继续同轮换牌，该画面还需移除三张。 [韩语原片](https://chzzk.naver.com/video/16468215) · [第三败和两票入口](../target/codex-firestone-continuation/actual-evidence/dec2-seal-arcane-route/seopseop-entries.jpg) · [Redbeard 败后换牌](https://www.twitch.tv/videos/2946874268?t=2h46m20s) · [37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24315645)

- 12 月 2 日按「普通竞技场」「一票」「两败」及英语、西语、葡语、波兰语对应关键词检查当天的公开标题与简介。Twitch 取到 100 条当天开始的归档和 83 条直播，标题中无明确普通场的命中。B 站明确日期的新补丁结果是更新前的讲解。同日发布的希腊语候选自 0:10 起显示留牌，0:44 的三选一发生在对局中，结尾仍是同一局。公开素材仍缺单票或普通场标志、具名选秀及同轮第二败结算。 [公开索引与截图](../target/codex-firestone-continuation/actual-evidence/dec2-explicit-arena-seal/) · [希腊语候选的对局内选项](https://www.youtube.com/watch?v=uQK36QhLLbE&t=44s)
- 同日下午补查 23 个 Twitch 直播预览及两个待判定归档。onlybirdfly 的 3:30–34:10 抽帧显示战棋，1:21:40 后的抽帧仍在主菜单。goodc_c 在 1:00 为留牌，2:30 和 9:40 为对局。B 站竞技场新手课为选牌讲义，另一条邀请赛原片在 1:09:22 有选秀，标题标注录制日期为 12 月 1 日，仍缺可核到 37.2 的版本画面。这批样本未补到当前普通场的一票或模式标识、同轮具名选秀、第二败及奖励结算。 [直播索引与抽帧](../target/codex-firestone-continuation/actual-evidence/dec2-normal-seal-live/) · [onlybirdfly 原片](https://www.twitch.tv/videos/2946911465?t=3m30s) · [goodc_c 原片](https://www.twitch.tv/videos/2946939771?t=1m0s) · [选牌讲义](https://www.bilibili.com/video/BV1wg1CzsEJK/) · [邀请赛选秀](https://www.bilibili.com/video/BV1cg1CzsEGf/?t=4162)
- 17:16 补查 B 站单票入场、第二败、新补丁对局、奥术封印和克苏恩德五组关键词。索引返回 56 条，最新是北京时间 11 月 30 日 03:54 的前瞻解说。普通场整轮与奥术封印的同次施放仍待现版实盘。 [五组搜索回执](../target/codex-firestone-continuation/actual-evidence/dec2-treasuregill/arena-seal-followup-index.json) · [更新前的预测视频](https://www.bilibili.com/video/BV12h1UzLE1f/)
- 17:41 补查 Twitch 的 25 条新归档、12 张直播预览和 B 站 53 条去重结果。俄语主播 `ojlehb_hs` 的原片在 1:30 有随 37.2 上线的星界尤格-萨隆商店画面，构建号未显示。2:35 的大厅标题为地下竞技场，14:05 法师轮落败，14:14 发放结算奖励。14:20 回到两票入口，14:28 开始下一轮英雄选择，15:20 已是潜行者轮的三选一。两轮的赛制由大厅标题和两票入口确认，法师结算和潜行者选牌分别归各自轮次。37.2 普通场仍待一票或普通场标题、同轮具名三选一和第二败奖励的原片。 [37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24315645) · [商店画面](https://www.twitch.tv/videos/2946952064?t=1m30s) · [地下大厅](https://www.twitch.tv/videos/2946952064?t=2m35s) · [法师轮结算](https://www.twitch.tv/videos/2946952064?t=14m14s) · [两票入口](https://www.twitch.tv/videos/2946952064?t=14m20s) · [潜行者轮选牌](https://www.twitch.tv/videos/2946952064?t=15m20s) · [筛查回执](../target/codex-firestone-continuation/actual-evidence/dec2-1740-normal-seal/source-index.log)

- 北京时间 18:00 至 18:08 补查 17:57 后开始的五份 Twitch 新归档，三份标题指向战棋。`sechi_game` 在 1:36 展示随 37.2 上线的星界尤格-萨隆商店画面，之后进入任务贼构筑对局，画面未显示数值构建号。`gahan_dm` 展示自组术士并对阵德鲁伊。B 站当批索引无符合时间条件的新结果，Chzzk 17:59 的新结果标题标为标准天梯。普通场仍待可关联同一轮的模式依据、具名选秀和第二败结算。 [37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24315645) · [日语原片的商店画面](https://www.twitch.tv/videos/2946966388?t=1m36s) · [日语原片的开局](https://www.twitch.tv/videos/2946966388?t=4m30s) · [韩语天梯归档](https://chzzk.naver.com/video/16469279) · [后续索引](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/)

- 18:59 的新批次检查 12 个 Twitch 归档、10 张直播预览、B 站索引 59 条和两份新 Chzzk 归档。`플러리` 18:50 发布的原片在 0:45:00 显示 37.2 上线的战棋第 15 赛季，1:54:00 显示地下标题、两张入场券和 12 胜或 3 负规则。战士 1:55:00 同组选项是卡兹格罗斯 `TTN_415`、维扎克斯将军 `YOG_500`、克罗米 `TIME_103`，1:55:30 牌表确认实选卡兹格罗斯。2:42:30 的败后换牌仍显示同一战士牌表。Twitch 的 `nilatarion` 0:55 已在地下大厅，`aslanbek_ai` 的 28:00 一败后直接排入对局，未拍到可判定赛制的入口。普通场同轮的具名选秀、第二败和奖励仍待 37.2 原片或日志。 [韩语原片](https://chzzk.naver.com/video/16469808) · [赛季标志](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/chzzk-16469808/frame-02700.jpg) · [两票入口](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/chzzk-16469808/frame-06840.jpg) · [三选一](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/chzzk-16469808/frame-06900.jpg) · [选中行](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/chzzk-16469808/frame-06930.jpg) · [败后换牌](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/chzzk-16469808/frame-09750.jpg) · [公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-1900-arena-seal-runi/source-index.json)

- 19:19 补查 4 个新 Twitch 归档和 5 张直播预览。`sa3_hs` 的 1:10 显示日语地下大厅，萨满 6 胜 1 负。`helleius` 的 0:35 展示随 37.2 上线的星界尤格-萨隆，1:30 是俄语地下大厅，萨满 3 胜 1 负。两份都从已有轮次继续，已排除这两轮是普通竞技场。 [日语大厅](https://www.twitch.tv/videos/2946989889?t=1m10s) · [俄语商店画面](https://www.twitch.tv/videos/2946990092?t=35s) · [俄语大厅](https://www.twitch.tv/videos/2946990092?t=1m30s) · [公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-1920-arena-seal/source-index.json)

- 19:50 新出现的俄语 `art9393_stream` 直播标题标竞技场，第一张预览是主菜单。后续预览中左下显示 2 胜 2 负、第三个败场格仍为空，死亡骑士已经在打下一场。该轮符合地下场流程，尚未看到大厅与数值构建号。新索引的其他归档标题为天梯死亡骑士或战棋，B 站 85 条索引无新发布的命中。普通场同轮及奥术封印仍无新增原局。 [俄语直播](https://www.twitch.tv/art9393_stream) · [两败后对局画面](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/arena-latest-preview.jpg) · [来源索引](../target/codex-firestone-continuation/actual-evidence/dec2-1950-arena-seal-champions/source-index.json)
- 20:03 补查七个 Twitch 新归档和四张直播预览。俄语 `kasssick` 的 1:50 和 2:30 都在准备记牌器。西语 `xeno_wild` 的可见预览还在候场，公开回放当时返回 403。B 站 85 条和 Chzzk 当批无新命中。普通竞技场仍待同轮入口、具名选秀和第二败结算。 [公开来源索引](../target/codex-firestone-continuation/actual-evidence/dec2-2003-live-parity/source-index.json) · [俄语归档](https://www.twitch.tv/videos/2947015522?t=2m30s)
- 20:11 查看六个新 Twitch 归档和五张直播预览。`justemick`、`ber_1998`、`morge26` 的画面为战棋，`nukesaku_` 的标题也标战棋。`reborn_of_gamer` 的繁体预览只显示主菜单。B 站 84 条搜索记录和 Chzzk 八条索引未出现本批次的新命中。普通竞技场与奥术封印的当版原局均继续待证。 [公开来源索引](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/source-index.json) · [繁中直播](https://www.twitch.tv/reborn_of_gamer) · [主菜单画面](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/preview-reborn_of_gamer.jpg)
- 20:17 再看三条线索。`reborn_of_gamer` 开始了一场潜行者对死亡骑士的对局，所见片段未给出竞技场选秀。`xeno_wild` 的德鲁伊对圣骑士片段未出现奥术封印，未看到客户端构建号。`art9393_stream` 的竞技场战绩为 4 胜 2 负，画面中仍在完成对局。 [繁中画面](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/late-preview-reborn_of_gamer.jpg) · [西语德鲁伊画面](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/late-preview-xeno_wild.jpg) · [俄语两败后对局](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/late-preview-art9393_stream.jpg)
- 20:22 重新获取 Firestone 的标准、狂野当前赛季和上一补丁四份构筑牌表，四份 ETag 与 15:00 相同，源数据覆盖仍到 08:59 或 10:59。在这批中解码德鲁伊的主牌卡号，标准为当前赛季 1 条、上一补丁 361 条，狂野为 0 条和 586 条，均未见 `BE_EVENT_106`。这四份仍是同批聚合数据，奥术封印的 37.2 原局验收继续开放。 [重新抓取的时间、ETag 与解码回执](../target/codex-firestone-continuation/actual-evidence/dec2-2010-alarashi-parity/seal-constructed-public/receipt.json)
- 20:28 至 20:36 追查新归档及有普通场历史的作者。西语 `usulp11` 的新片从 3:05 起是牧师对术士，7:35 的 4 费卡面读作 `Blasfemia`。SchmoopydadyHS 同日最新公开视频标题为狂野冲传说；Dreads 的德鲁伊轮于北京时间 12 月 1 日 00:00 发布，描述明确有两次重抽。一份 HearthArena 死亡骑士整轮记录到第三败。现版普通场仍待同一轮具名选秀与第二败结算。 [西语回放](https://www.twitch.tv/videos/2947022435?t=7m35s) · [狂野归档](https://www.youtube.com/watch?v=_R0PD7bWUkE) · [Dreads 原片](https://www.youtube.com/watch?v=vySEHuc4xSM) · [三败轮次](https://www.heartharena.com/arena-run/7r2jgc) · [公开频道时间回执](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/source-followup.json)
- 12 月 2 日 19:05 发布的 DawNHS 竞技场录像从 0:10 可见选秀，接近 39:00 回到战绩页。作者注明原播是 11 月 30 日，按历史竞技场留档。另一条韩语德鲁伊牌表含克苏恩 `BE_013`，没有奥术封印 `BE_EVENT_106`。已用 Firestone 多语言卡表核对奥术封印的韩语 `비전 문장`、法语 `Sceau arcanique` 等名称均为 DBF `132663`。这批材料仍缺 37.2 普通场同轮证据与奥术封印同次法力和技能实录。 [竞技场原片](https://www.youtube.com/watch?v=lWxylZ532ko&t=10s) · [德鲁伊原片](https://www.youtube.com/watch?v=I20u0nareh0) · [牌表回执](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/regional-deck-check.json) · [译名对照](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/localization.json)
- 北京时间 20:44 开始的 `pivopick` 直播在 1:10 明示俄语「地下竞技场」，圣骑士已组好 30 张牌，战绩为 0 胜 0 负。右侧的一张票为当前持有数量。1:12 展开满编牌表，2:36 开场留牌，4:51 的三选一发生在对局内。10:16 首局获胜，10:20 结算显示 37.2 当期活动「亚煞极苏醒」的任务进度，画面未显示具体构建号。 [地下竞技场标题](https://www.twitch.tv/videos/2947038160?t=1m10s) · [满编牌表](https://www.twitch.tv/videos/2947038160?t=1m12s) · [首局与当期活动](https://www.twitch.tv/videos/2947038160?t=10m16s) · [现场画面索引](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/late-archive-2947038160.jpg)
- 同批的狂野克苏恩德视频 `C95KRDHIbR8` 于北京时间 12 月 1 日 20:00 发布，早于本轮活动上线。该作者 12 月 2 日公开上传的是两份战士主题视频。B 站定向查询最新仍是同日的冰死亡骑士视频。 [克苏恩德原片](https://www.youtube.com/watch?v=C95KRDHIbR8) · [频道上传时间](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/seal-author-followup.json) · [B 站定向索引](../target/codex-firestone-continuation/actual-evidence/dec2-2030-live-self/bili-specific-index.json)
- 20:42 补查法语狂野录像的后续片段。11:06 领取 400 点活动经验档的战士和潜行者奖励，15:36 起已转入新版酒馆战棋。补看片段未确认奥术封印施放。下一次取证可优先找已经领取奥术封印奖励的德鲁伊构筑局。 [活动奖励画面](https://www.twitch.tv/videos/2947026738?t=11m06s) · [后续画面](../target/codex-firestone-continuation/actual-evidence/dec2-2042-live-arena-constructed/twitch-druid-tail-contact.jpg)
- 20:58 新增的英语 `sinf3rn0` 狂野画面先玩潜行者，随后换到恩佐斯术士，抽查时点未见奥术封印。 [原片](https://www.twitch.tv/videos/2947041060) · [带时间点的画面](../target/codex-firestone-continuation/actual-evidence/dec2-2058-arcane-followup/)
- 北京时间 20:59 开始的 DoseofCoffee 录像，6:22 在游戏本体写明 `The Underground`，法师当前 3 胜 2 负，第三个败场格空着且仍可开始下一局。开播前 4 分多钟为片头集锦。此处补充地下场在第二败后可继续的对照，普通场仍需同一轮的选秀和终局。 [战绩及赛制画面](https://www.twitch.tv/videos/2947046154?t=6m22s)
- 北京时间 20:57 开始的 `fenomen_unique` 录像在 2:10 展示 37.2 上线的星界尤格-萨隆暗月宝藏，2:44 选法师。3:20 至 3:30 的同一次选秀从同化软泥怪 `BE_734`、止水湖蛇颈龙 `CORE_SCH_605`、岩熔冶锻师 `TTN_729` 中选了岩熔冶锻师。蛇颈龙的印次按该轮竞技场系列确认。9:22 同轮游戏原生准备页有三个败场框，对应地下竞技场，9:50 首场对猎人的起手再次出现岩熔冶锻师。画面能定位 37.2，未提供数值构建。 [37.2 上线说明](https://hearthstone.blizzard.com/en-us/news/24315645) · [两种模式规则](https://hearthstone.blizzard.com/en-us/news/24208800) · [选项](https://www.twitch.tv/videos/2947044564?t=3m20s) · [实选后的牌表](https://www.twitch.tv/videos/2947044564?t=3m30s) · [三败位画面](https://www.twitch.tv/videos/2947044564?t=9m22s) · [首场起手](https://www.twitch.tv/videos/2947044564?t=9m50s)
- 用这组三张重建 258741 的生产选秀输入。两种语言与两个赛制的四组均保持排列顺序、读入法师的相应统计表，并只登记一次 `TTN_729`。该牌在保存的普通场和地下场职业表样本分别为 424 和 2,097，生产评分分别为 44.81 和 47.40。回执使用 Firestone 已保存的职业表和受控输入，普通竞技场同轮具名选秀至第二败仍需实战。 [四组生产评分](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/fenomen-draft-scoring.log) · [统计来源与更新时间](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/fenomen-mage-stats-receipt.json)
- 21:00 后的首批公开归档以构筑为主。法语 `fordakinghs` 在 5:52 展示 37.2 的暗月宝藏，9:14 首局是战士对萨满。另一条法语标准录像查询时返回 403。两条均未提供奥术封印具名结算。 [轮换首局](https://www.twitch.tv/videos/2947048901?t=9m14s) · [新增公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-2043-locale-replay-leads/late-twitch-since-130000.json)
- 北京时间 21:21 开始的 `dsorrowya` 录像在 3:26 展示奥术封印的 1200 点活动奖励，3:34 的进度仍是 0。8:43 大厅标题为俄语「地下竞技场」，同时显示持有一张票、两票入场按钮以及 12 胜或 3 负的规则，9:31 进入英雄选择。这轮归入 37.2 地下场，普通场和封印的实际施放仍待原局。 [奥术封印奖励](https://www.twitch.tv/videos/2947059001?t=3m26s) · [地下大厅](https://www.twitch.tv/videos/2947059001?t=8m43s) · [场次截图](../target/codex-firestone-continuation/actual-evidence/dec2-2123-public/vod-2947059001-00523.jpg)
- 이섭섭 在北京时间 21:29 发布的韩语归档 `16472381` 含一轮法师的初选、败后换牌及结算。按归档媒体起点换算，约 2:24 从穿越的炎术士 `TIME_101`、战利品贮藏者 `CORE_EX1_096` 与艾泽里特矿脉 `WW_422` 中选中战利品贮藏者，牌表从 18 张变为 19 张。约 9:11 显示当期「亚煞极苏醒」任务，定位为 37.2。约 22:11 的同轮败后第一抓从腐化残渣 `YOG_519`、流水档案管理员 `TTN_095` 与时光扭曲先知 `END_022` 中选了档案管理员，约 22:41 的五张移除列表中有原来的战利品贮藏者。约 2:02:11 原生战绩为 12 胜、2 败，第三败格仍空，随后领取奖励，确认为地下竞技场。 [完整原片](https://chzzk.naver.com/video/16472381) · [初选入组](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/seopseop-detail/frame-00014.jpg) · [换牌移除](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/seopseop-detail/frame-01230.jpg) · [12 胜结算](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/seopseop-latest/frame-07200.jpg) · [37.2 韩国公告](https://hearthstone.blizzard.com/ko-kr/news/24315645)
- 用 `258741` 中英文生产入口重建这两组法师三选一、可见的换牌和 12 胜 2 败终局。两组都使用已归档的地下法师统计并返回评分，档案管理员替换贮藏者后仍归同一轮，奖励画面的对应事件正常结束该轮。受控输入只覆盖可确认的选项、换牌与终局计数，原片未展示数值构建号，逐局顺序及其余牌位未转录。 [选秀与结算回执](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/seopseop-production.json) · [录像时钟](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/seopseop-detail-rewind-extent.json)
- 12 月 2 日玩家发布了以奥术封印和克苏恩命名的德鲁伊牌表链接。21:36 初查时，能读到的 30 张牌串来自同帖的标准战士牌表，解码含两张帝国余孽 `BE_EVENT_107`。当时的德鲁伊详情直读返回 HTTP 403，构筑统计的标准与狂野各两份均返回 HTTP 304。后续找到同一作者的德鲁伊牌串和牌表修订，见下文。 [玩家原帖](https://www.reddit.com/r/hearthstone/comments/1yay5z9/arcane_seal_tempo_cthun_druid_and_cthun_warrior/) · [初查牌串](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/author-visible-deck-code.json) · [统计返回](../target/codex-firestone-continuation/actual-evidence/dec2-2135-arcane-seal-tempo/constructed-stats-conditional.json)
- Dreads 的战士轮在 2:44:52 结算后，2:44:55 返回 `The Underground`，画面同时显示两票入场和 12 胜或 3 负。新轮法师 2:45:33 的三张牌是顺水漂流 `VAC_428`、A3型机械金刚 `CORE_LOE_039` 和流水档案管理员 `TTN_095`，2:45:40 的牌表已收入档案管理员。机械金刚的印次按当季核心系列确认。Redbeard 在 3:20:30 仍是此前三个败场格的死亡骑士轮，3:25:30 已换游戏。两段延伸取证均未增加普通场原局。 [两票入口](https://www.twitch.tv/videos/2946391260?t=2h44m55s) · [法师三选一](https://www.twitch.tv/videos/2946391260?t=2h45m33s) · [实选入组](https://www.twitch.tv/videos/2946391260?t=2h45m40s) · [Redbeard 战败](https://www.twitch.tv/videos/2946874268?t=3h20m30s)
- 21:47 重查两种竞技场的德鲁伊选秀和卡牌统计，四份均返回 HTTP 304。普通和地下的奥术封印打出记录仍各为 3、8 次，行内没有可对应到同轮选秀或施放的对局标识。按新人、回归和单票标题扩查后，中文当日新增结果仍是此前登记的选秀讲义。新归档中 `osirrii` 进入构筑对局，`arisu_gra` 是战棋，`gotorkun` 已公开的开场片段尚未进入游戏。普通场同轮与奥术封印的同次结算仍待实证。 [四份条件请求](../target/codex-firestone-continuation/actual-evidence/dec2-2144-regular-entry/arena-seal-statistics-refresh.json) · [中文搜索索引](../target/codex-firestone-continuation/actual-evidence/dec2-2144-regular-entry/bili-beginner-titles.json) · [公开归档索引](../target/codex-firestone-continuation/actual-evidence/dec2-2144-regular-entry/twitch-most-recent.json)
- 北京时间 21:58 复查新归档。`gagabbbb` 从构筑选牌界面进入对局，`gotorkun` 的后续片段到达战棋入口，`dab_kov` 和 `hi_genki_des` 都进入战棋，韩语归档 `16473034` 的开场为其他游戏。中文搜索再次命中已核过的死亡骑士原片 `BV1B11qzKEY6`。这批素材未补到具名选秀至第二败的普通场同轮记录，也未补到奥术封印的实际施放。 [公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/recent-public-sources.json) · [模式画面索引](../target/codex-firestone-continuation/actual-evidence/dec2-q25-direct/current-archive-mode-contact.jpg)
- 已读到发帖者同一条公开评论和他链接的 HearthPwn 修订 2。HearthPwn 当天 21:04 更新的标准德鲁伊牌表与评论里的 30 张封印版相差 12 个牌位，两份均有两张奥术封印、一张克苏恩，帝国之眼和两张克苏恩的子嗣。用 `258741` 双语生产解码校验评论的两份牌串，确认链接的 Cogwebs 亚煞极野兽德是改造前版本，三张目标卡计数均为零。帖子另一个视频是已核过的 Cogwebs 克苏恩战士。作者的可见发布记录未给出封印版实战链接或施放时间点。 [作者评论](https://www.reddit.com/r/hearthstone/comments/1yay5z9/comment/19tin9ajupjc5/) · [HearthPwn 牌表和修订](https://www.hearthpwn.com/decks/1466961-arcane-seal-cthun-tempo-druid) · [亚煞极原片](https://www.youtube.com/watch?v=RSSWTG-acpA) · [生产解码](../target/codex-firestone-continuation/actual-evidence/dec2-2210-seal-author/author-deck-normalization.json) · [来源回执](../target/codex-firestone-continuation/actual-evidence/dec2-2210-seal-author/author-source-verification.json)
- 22:10 后的新索引中，CHZZK 的竞技场查询没有同一时段新增，分类页新增的是克苏恩战士录像，已同步给负责该场的协调会话。官方论坛的 `GT_ARENA`、普通竞技场及竞技场公开回放链接查询没有补到 37.2 原始记录。新 Twitch 归档抽查确认 `mondeus_hs` 在打构筑，`draqo48` 在打战棋，`typayadeffka` 切到其他游戏，`elik912345` 当时没有公开播放返回。这一时段仍缺普通场同轮选秀、第二败和领奖。 [东亚公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-2210-seal-author/chzzk-verified-index.json) · [论坛和归档回执](../target/codex-firestone-continuation/actual-evidence/dec2-2210-seal-author/live-index.json)

- 22:09 之后的新 Twitch 片段中，Reqvam 的画面是天梯战士对法师，留牌阶段显示帝国余孽。DROODTHUND3R 的新片段也属天梯战士对法师，聊天提到起始牌库有克苏恩，画面未见奥术封印。抽查这场直播的炉石段，在 4:48:20、5:06:40 和 6:15:00 分别看到法师、术士和战士的天梯对局。韩语归档 `16473687` 前段为 TFT，6:23:20 和 7:46:40 看到构筑对局。哔哩哔哩同一时间窗的九项查询未返回新增相关录像。这批素材未补到普通场同轮记录或奥术封印的实际结算。 [公开索引](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/source-index.json) · [Twitch 片段与韩语归档时间点](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/new-public-clips.json) · [意大利语天梯录像](https://www.twitch.tv/videos/2946924265?t=6h19m24s) · [韩语归档](https://chzzk.naver.com/video/16473687)

- 22:30 后的新一批索引覆盖 9 份 Twitch 归档、4 张直播预览和 B 站 9 组查询。日语回流玩家原片在 8:40 编辑构筑牌组、10:10 回到标为标准的回归套牌页面。波兰语片段 6:00 展示萨满和战士的构筑牌组，9:50 已进入天梯对局。22:53 补查的 4 份新归档均无当前普通场材料，唯一未注明玩法的片段在 4:00 至 5:05 仍在设置直播。韩语分类页无新增。本机最近一份非空 `Power.log` 为 11 月 26 日。普通场同轮记录和奥术封印同次实际施放继续待证。 [日语标准入口](https://www.twitch.tv/videos/2947104245?t=10m10s) · [波兰语构筑牌组](https://www.twitch.tv/videos/2947109235?t=6m0s) · [22:30 后索引](../target/codex-firestone-continuation/actual-evidence/dec2-highfather/source-index.json) · [22:53 补查索引](../target/codex-firestone-continuation/actual-evidence/dec2-highfather/late-public/refresh-2245.json)

- 北京时间 23:02 的新增索引覆盖 8 份 Twitch 归档和 4 张直播预览。法语 `koleraat` 在 4:05 打开酒馆战棋单人统计，俄语 `waizash` 在 3:50 已进行战棋双打，俄语 ECUP 赛事开场文字也标酒馆战棋。韩语分类页在本批无新增。中文五组定向检索只有既有讲义及较早素材。当前普通场同轮选秀、第二败与领奖和奥术封印同次施放仍待证。 [法语战棋统计](https://www.twitch.tv/videos/2947119784?t=4m5s) · [俄语战棋双打](https://www.twitch.tv/videos/2947120226?t=3m50s) · [23:02 索引](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/new-archives/source-index.json) · [23:04 画面与中文索引](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/new-archives/focused-review.json)

- 23:10 复查三份新增 Twitch 归档。`kubu_gaming` 新卡直播在 1:50 编辑潜行者牌组，韩语新增归档的标题为战棋入门。另查 `ClarkHELLSCREAM` 标为克苏恩德的长片，9:10 的 30 张德鲁伊牌表含克苏恩的子嗣、奔行豹面具和梦魇之王萨维斯，未列奥术封印。37:55 已是天梯恶魔猎手，2:04:00 组潜行者牌时加入两张 37.2 活动卡上古之神的低语。后段画面可确认当期活动卡已开放。现有画面仍未补到封印施放或普通场同轮。 [克苏恩德牌表](https://www.twitch.tv/videos/2946299442?t=9m10s) · [天梯恶魔猎手](https://www.twitch.tv/videos/2946299442?t=37m55s) · [活动卡进组](https://www.twitch.tv/videos/2946299442?t=2h4m0s) · [新索引与时间点](../target/codex-firestone-continuation/actual-evidence/dec2-lynessa/post-2304/)
- 23:25 公开索引新增 9 份 Twitch 归档，哔哩哔哩和 CHZZK 的同时间窗未返回对应新片。`wobbleweezy` 在 2:25 的三选一属于战棋，`k4izer_8` 在 0:37 已进入战棋大厅，`besnabese_` 的开场匹配也显示战棋标志。`lebed93` 检查到 2:45 仍是开场画面。这批片源未补到普通场同轮或封印施放。 [新片源索引](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/source-index.json) · [战棋三选一](https://www.twitch.tv/videos/2947133606?t=2m25s) · [战棋大厅](https://www.twitch.tv/videos/2947130205?t=37s) · [采样截图](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/public-vod-contact.jpg)
- 23:31 刷新索引发现 CHZZK 归档 `16476026`，直播片段从北京时间 19:22:53 开始。开局术士的战绩栏有三格败场。死亡骑士在 1:36:50 获得弃换五张牌的界面，2:09:50 战败并在 2:10:05 结算。随后 2:10:11 明确显示两票入场，证实下一轮属于地下竞技场。圣骑士 2:10:23 在大领主弗塔根、克罗米、桶沿警长三组传说组合中选择弗塔根，2:10:32 牌组已有其组合共四张。暴雪说明开局传说组由两种竞技场共用，赛制需由独立标记确认。采样画面未显示确切构建号，也未发现普通场同轮或奥术封印的完整施放。 [官方赛制说明](https://news.blizzard.com/en-us/article/24208800/hearthstone-arena-expands-with-new-underground-mode) · [公开原片](https://chzzk.naver.com/video/16476026) · [死亡骑士换牌和末段](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/after-2325/chzzk-16476026-sheet-4980.jpg) · [两票与下一轮选秀](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/after-2325/chzzk-16476026-sheet-7786.jpg) · [直播起点与截图时间](../target/codex-firestone-continuation/actual-evidence/dec2-sabretooth/after-2325/chzzk-16476026-frames-7786.json)
- 23:38 的新增档案中，波兰语 `nilatarion` 回放在 1:40 显示已开启的亚煞极之战，可以确认是 37.2 内容。1:48 同次直播的大标题为 `Podziemie`，规则为 12 胜或 3 败，随后选萨满，属于地下竞技场。新韩语片段 `16476358` 到 42:40 可见圣骑士留牌，采样没有普通场的模式标记。公开竞技场助手仓库的 7 月样例只有 `Arena.log`，缺构建号、模式和终局。本机近期可读 `Power.log` 未检出 `BuildNumber=258741`。HSGuru 的这次公开德鲁伊列表有 15 份牌串，经生产解码均无 `BE_EVENT_106`，最近的对局时间约为北京时间 12:05。这批材料仍缺普通场同轮与奥术封印施放。 [波兰语活动画面](https://www.twitch.tv/videos/2947141067?t=1m40s) · [地下入口](https://www.twitch.tv/videos/2947141067?t=1m48s) · [韩语片源和时间点](../target/codex-firestone-continuation/actual-evidence/dec2-post-2331-arena/chzzk-16476358-frames-1950.json) · [公开日志样例](https://github.com/oliviahelens/hs_arena/tree/claude/hearthstone-arena-helper-6ejysl/sample_logs) · [牌串解码](../target/codex-firestone-continuation/actual-evidence/dec2-post-2331-arena/hsguru-druid-production.log)
- 北京时间 23:49 复查 23:38 后的新增索引。Twitch 新归档 `2947151874` 的抽查画面均显示 11 月天梯钻石 IV 的结算；俄语直播 `phenomengames` 的公开预览停留在卡牌展示。CHZZK 当批没有新归档，中文普通场、奥术封印及德鲁伊对战士或圣骑士的检索未返回该时点之后的候选。两项现版实盘继续待核。 [俄语原片](https://www.twitch.tv/videos/2947151874?t=22s) · [索引与节目范围](../target/codex-firestone-continuation/actual-evidence/dec2-post-2338-acceptance/source-index.json) · [采样时点](../target/codex-firestone-continuation/actual-evidence/dec2-post-2338-acceptance/twitch-review-index.json)
- 12 月 2 日 23:56 复查 23:49 后的四份新 Twitch 短归档。`2947155889` 的 0:24 至 1:25 是酒馆战棋，另一份标题明确为战棋新赛季，另外两份采样只见直播开场或移动端启动。CHZZK 和中文索引当批没有新线索。12 月 3 日 00:02 的第二批又有四份，其中一份标题为战棋，其余三个回放的采样只有移动端设置、直播开场和游戏加载。37.2 普通竞技场同轮选秀、第二败、领奖和奥术封印同次施放仍待原局。 [23:56 索引](../target/codex-firestone-continuation/actual-evidence/dec2-old-gods-arena/public-sources.json) · [00:02 索引](../target/codex-firestone-continuation/actual-evidence/dec2-old-gods-arena/twitch-0002-refresh.json) · [午夜后采样时点](../target/codex-firestone-continuation/actual-evidence/dec2-old-gods-arena/twitch-0002-frames.json)
- 12 月 3 日 00:09 前查到三份新 Twitch 归档，并续查刚越过开场的法语原片。战士录像于 0:25 显示天梯匹配，1:00 换牌，当前采样到 3:30。法语录像于 3:45 编辑术士牌组，5:00 显示起手。另一份新归档只见直播设置，日语新归档标题指向战棋。本时段 CHZZK 及五组中文检索没有新候选。复取的 Firestone 两份发现汇总仍标 `256589`，都没有奥术封印的来源行。普通竞技场同轮选秀、第二败、领奖，以及奥术封印同次施放、空水晶和具名技能继续待 37.2 原局。 [战士天梯匹配](https://www.twitch.tv/videos/2947163480?t=25s) · [法语术士牌组](https://www.twitch.tv/videos/2947161589?t=3m45s) · [索引及采样时间](../target/codex-firestone-continuation/actual-evidence/dec3-keysmith-live/twitch-incremental-review.json) · [发现汇总回执](../target/codex-firestone-continuation/actual-evidence/dec3-keysmith-live/firestone-discover-snapshot.json)
- 00:09 至 00:17 又查到六份新 Twitch 归档。Theo 与 Reqvam 的原片标题及切换视角为 2v2 乱斗；一份显示战棋，一份标题为战棋，其余采样见直播开场和移动端界面。复查的波兰语原片至 3:50 仍在开场。CHZZK 和中文定向索引本批没有匹配新录像。37.2 普通竞技场同轮和奥术封印完整施放继续待核。 [2v2 归档](https://www.twitch.tv/videos/2947168292?t=1m48s) · [战棋画面](https://www.twitch.tv/videos/2947170198?t=1m1s) · [首批索引与首帧](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/twitch-review.json) · [后续归档与采样](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/twitch-later-review.json)
- 00:20 再查公开 Twitch 索引无新归档。波兰语原片续查到 6:40，已进入炉石主菜单，采样仍没有看到选中赛制。 [主菜单画面](https://www.twitch.tv/videos/2947169274?t=6m40s) · [续查时间](../target/codex-firestone-continuation/actual-evidence/dec3-transforms/twitch-latest-review.json)
- 00:24 至 00:29 的新索引共有五份 Twitch 归档。一份标题为 2v2 乱斗，两份采样是移动端界面或相机，另一份在开场等待。法语标准天梯直播至 8:28 仍在处理登录后的卡牌改动弹窗。同期 CHZZK 与四组哔哩哔哩搜索未命中新增的普通竞技场同轮或奥术封印出牌画面。 [00:24 跨平台索引](../target/codex-firestone-continuation/actual-evidence/dec3-residual-audit/public-refresh.json) · [00:29 Twitch 索引](../target/codex-firestone-continuation/actual-evidence/dec3-residual-audit/twitch-follow-up.json) · [抽帧时点](../target/codex-firestone-continuation/actual-evidence/dec3-residual-audit/twitch-follow-up-verified-frames.log) · [法语直播 8:28](https://www.twitch.tv/videos/2947174902?t=0h8m28s)
- 00:29 至 00:36 的 Twitch 索引新增七份归档，另有四份原直播延长。俄语录像 0:35 显示构筑选套牌入口并选中潜行者，0:45 的匹配提示提到竞技场，2:52 可见盗贼对战士继续结算。法语标准天梯至 14:17 可见恶魔猎手的法术选择。其余取样包含酒馆战棋、旁观和其他游戏，一份回看返回 HTTP `403`。同段的 CHZZK 与六组哔哩哔哩索引没有新匹配。普通竞技场同轮仍缺选秀至第二败和领奖，奥术封印仍缺同次法力变化与克苏恩技能。 [俄语构筑入口](https://www.twitch.tv/videos/2947182608?t=0h0m35s) · [法语标准 14:17](https://www.twitch.tv/videos/2947174902?t=0h14m17s) · [00:36 索引](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/twitch-final-index.json) · [跨平台索引](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/public-index.json)
- 00:36 至 00:42 补查三个新归档。两个标题分别标为酒馆战棋和《暗黑破坏神 IV》，意大利语归档 1:46 可见克苏恩牧师的天梯牌表和构装选项。00:39 的 CHZZK 与四组哔哩哔哩检索没有新命中。同轮普通竞技场与奥术封印完整施放继续待证。 [意大利语原片 1:46](https://www.twitch.tv/videos/2947189060?t=0h1m46s) · [00:42 新归档](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/twitch-follow-up.json) · [跨平台索引](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/public-index.json)

#### 37.2 普通竞技场第二败与领奖原片

> **37.2 普通场同轮实证已齐。** 12 月 3 日北京时间 15:18 至 15:47 的 trojandownload 猎人轮串起三组具名初选、实选、两场同牌表、第二败、实际奖励和返回一票大厅。258741 中英文复跑分别保存猎人 0–2 与术士 5–0。 [完整猎人时码与原始帧](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/hunter-draft-observed.json) · [双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/hunter-validation-summary.json)

- 北京时间 12 月 3 日 00:50:50 发布的韩国归档 `16476879` 在 0:35 显示 37.2 亚煞极活动。1:40 的普通竞技场 `투기장` 大厅显示猎人 0 胜 1 负、两个败场格、评分 4,862，随后进入同一轮匹配。12:47 猎人对牧师落败，13:00 显示本轮奖励为 25 奥术之尘和 1 包。13:04 回到一票入口，规则写明 5 胜或 2 负，评分为 4,838。活动画面锁定补丁，原片未展示精确构建号。 [韩语原片](https://chzzk.naver.com/video/16476879) · [37.2 活动公告](https://hearthstone.blizzard.com/en-us/news/24315645) · [暴雪韩文赛制说明](https://hearthstone.blizzard.com/ko-kr/news/24205006) · [原片时间与帧号](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/arena-16476879/observation.json)
- 同一轮起手可用 `WW_827` 雏龙牧人、`TIME_060` 量子反稳定机和 `BE_733` 泰坦猛击者比对后续找到的牌表。三张在 2:22 的换牌画面可读，2:38 是已经开打后的构装选项。频道当前公开的炉石归档仅有此段，仍缺同轮具名选秀和实选。用 258741 中英文卡库按录像里的战绩构造受控 `GT_ARENA` 输入，两组均保持同轮从 0 胜 1 负到 0 胜 2 负，奖励信号结束该轮，重复信号和返回大厅后仍只有一条结算记录。受控回放的选中牌保持为空。同期新增的公开索引仍无奥术封印施法、空法力水晶和克苏恩技能的同次结算。 [频道归档索引](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/arena-16476879/channel-archive-index.json) · [双语生产复跑](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/arena-16476879/terminal-production.log) · [同期公开索引](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/final-public-archives.json)
- 00:52 至 00:59 登记六份新增 Twitch 归档。三份抽查只见开场或主菜单，另三份标题指向天梯或同频道重开。续查意大利语牧师原片至 16:12、法语标准场原片至 34:50，相关画面可见牧师对死亡骑士和恶魔猎手对猎人。CHZZK 当批另有一条目录记录，播放页返回视频不可用，中文索引本批无新命中。仍缺奥术封印同一次施放中的空法力水晶和具名克苏恩技能。 [意大利语对局 13:23](https://www.twitch.tv/videos/2947189060?t=13m23s) · [法语标准 34:50](https://www.twitch.tv/videos/2947174902?t=34m50s) · [该批索引](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/after-0052/index.json) · [播放状态与采样位置](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/after-0052/playback-review.json)
- 00:59 至 01:06 的新增 Twitch 索引有七份记录，抽查五份。两份俄语录像进入酒馆战棋，一份标题为萨满的直播至 6:57 显示其他游戏，另外两份进入构筑对战。CHZZK 与三组中文检索当批没有新增命中。普通场仍缺同一轮猎人的具名选秀，奥术封印仍缺同次施放的空法力水晶和技能结果。 [新增索引](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/public-index.json) · [采样时间](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/public-samples.json)
- 01:06 至 01:14 核对四份新增 Twitch 归档，三份画面为酒馆战棋的大厅、季票或对战，一份访问返回 403。CHZZK 及中文检索没有新增可用样本。普通竞技场猎人同轮选秀与奥术封印同次施放保持待证。 [新增索引](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/public-index.json) · [采样时间与播放状态](../target/codex-firestone-continuation/actual-evidence/dec3-icc-core-deathrattles/public-samples.json)
- 01:14 至 01:25 的四份新增 Twitch 记录中，两份抽查看到战棋，一份是 19 秒测试归档，Feelink 的克苏恩战士直播在 4:22 是西语客户端主菜单。CHZZK 与中文检索无新增命中。本批仍缺普通场同轮选秀和奥术封印同次结算。 [首次索引](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/public-index.json) · [增量索引](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/public-follow-up/index.json) · [片源采样](../target/codex-firestone-continuation/actual-evidence/dec3-rev-core-eligibility/public-review.json)
- 01:25 至 01:36 登记三份新增 Twitch 归档。两份录像分别进入英雄乱斗和战棋，第三份标题指向战棋。续查 Feelink 的克苏恩战士直播，8:25 至 10:52 仍在编辑战士牌组。CHZZK 与中文索引当批未发现新增可用素材。普通场仍需同一轮猎人的具名选秀，奥术封印仍需一次可同时核对法力水晶和克苏恩技能的实战。 [新增索引](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/public-route.json) · [抽样画面](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/twitch-current-contact.jpg) · [后续索引](../target/codex-firestone-continuation/actual-evidence/dec3-soot-original-proof/follow-up/index.json)

- 01:36 至 01:49 两次公开索引新增六份 Twitch 归档。俄语测试直播在 6:10 显示酒馆战棋的六星发现，标注新补丁的另一份直播在 2:33 已进入战棋对战，另两份标题指向战棋。西语天梯直播抽查到 6:05 仍在开场，未标模式的英文录像在 0:20 是其他游戏。CHZZK 与中文索引当批没有新增可用材料。普通竞技场同轮具名选秀及奥术封印同次施放继续待证。 [首批目录](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-resolution-proof/public-index.json) · [增量目录](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-resolution-proof/follow-up/index.json) · [战棋测试 6:10](https://www.twitch.tv/videos/2947232815?t=6m10s) · [新补丁直播 2:33](https://www.twitch.tv/videos/2947240735?t=2m33s)

- 12 月 3 日 02:06 再查 `16476879` 发布者的公开回放与上传列表。四条回放中只有已核对的猎人第二败及领奖片段属于炉石，上传列表为空。这一轮的具名三选一仍待同轮原片或原始选秀记录。 [发布者公开归档](https://chzzk.naver.com/2f687097faf5e24927b7f701230075a1/videos) · [02:06 核对结果](../target/codex-firestone-continuation/actual-evidence/dec3-post-0149-live/channel-verification.json)

- DoseofCoffee 长归档新增核对后续术士轮次。20:35 的亚煞极苏醒任务显示 366/750，确认 37.2 活动。20:50 切到写有 `The Underground` 的两票入口。25:50 传说组为恩佐斯，梦境之末 `BE_017`、纯净圣母 `BE_036`、弗林特·枪臂 `WW_379`，25:56 右侧牌表已录入弗林特的四张组合。第一次单卡三选一为无畏的火焰杂耍者 `VAC_942`、悖论活体 `TIME_059`、星光雏龙 `TTN_718`，26:05 牌表新增星光雏龙。另一条韩语直播 20:00 也显示 `지하`、两票、12 胜或三负。两条视频均未展示具体构建号。普通场仍待独立的同轮具名选秀与终局。 [37.2 活动](https://www.twitch.tv/videos/2947046154?t=20m35s) · [两票入口](https://www.twitch.tv/videos/2947046154?t=20m50s) · [术士同轮选秀](https://www.twitch.tv/videos/2947046154?t=25m50s) · [韩语两票入口](https://www.youtube.com/watch?v=t7y8zOR0-8c&t=1200s) · [画面及精确卡号](../target/codex-firestone-continuation/actual-evidence/dec3-normal-run-proof/arena-observations.json)

- 12 月 2 日发布的中文长录 `BV1r3kizfEj5` 第一段 26:23、58:03 都显示术士满编 30 张后进行五次补选。第二段 12:11 可见 9 胜 2 负和第三个败场格，12:37 出现九胜奖励，12:50 大厅写明「地下竞技场」、两票及 12 胜或三负。13:03 新一轮从战士、圣骑士、牧师中选英雄，15:38 牧师具名三选一含破碎映像 `DEEP_025`，18:00 的牌表已经录入。第五段 19:42–20:05 的法师也有三个败场格和满编后的五次补选。录像的精确构建号待证。Meta Legend 公开普通场索引的 11 局最晚为 2020 年 4 月 6 日。本轮仍待能和同轮选秀相连的 37.2 普通竞技场原片或日志。 [地下两票入口](https://www.bilibili.com/video/BV1r3kizfEj5/?p=2&t=770) · [牧师具名选牌](https://www.bilibili.com/video/BV1r3kizfEj5/?p=2&t=938) · [普通和地下赛制](https://news.blizzard.com/en-us/article/24208800/hearthstone-arena-expands-with-new-underground-mode) · [分段取证](../target/codex-firestone-continuation/actual-evidence/dec3-one-ticket-tripwire/normal-mode-evidence.json) · [公开回放索引](https://metalegend.com/arena)

- 02:38 将两个活动牌聚合记录当作检索线索，新增按一票、普通场圣骑／法师和卡名查询。B 站宽检索找到 12 月 2 日「熊jolababy」竞技场长录。3:19:59 同一轮潜行者是 8 胜 2 负，第三个败场格仍为空，画面中的三张牌是对法师的起手换牌。3:44:59 同轮以 12 胜 2 负结束，确认地下场。精确客户端构建待证。新手教学显示选牌讲义。本批仍待 37.2 普通场的同轮具名三选一及实选。 [潜行者开局](https://www.bilibili.com/video/BV1vckvzmECb/?t=11999) · [12 胜 2 负结算箱](https://www.bilibili.com/video/BV1vckvzmECb/?t=13499) · [片源与采样](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/public-observations.json) · [检索记录](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/public-index.json)

- 12 月 3 日新公开的 Vlady 录像 `2947283602`，10:45 大厅明确显示 `The Underground` 及猎人 2 胜 1 负、三个败场格。韩语新归档 `16477059` 在 2:15 和 26:40 均为天梯潜行者，1:00:00 为收藏页。02:53 更新的目录另有两场标题标战棋、一场标冒险，模式未标明的一场在 0:40 和 1:30 仅显示主播画面。该批仍缺普通场同一轮的具名三选一及实选。 [英文地下大厅](https://www.twitch.tv/videos/2947283602?t=10m45s) · [韩语归档](https://chzzk.naver.com/video/16477059) · [时间和帧号](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/public-observations.json) · [新增目录](../target/codex-firestone-continuation/actual-evidence/dec3-normal-nzoth/follow-up/index.json)

- 02:53 至 02:59 新增五份 Twitch 归档。标题分别指向一场冲传说、两次英雄乱斗入口和一场新补丁战棋，另一份 31 秒归档在 0:20 只显示稍后返回的画面。同期 CHZZK 和中文查询未新增一票场，已确认第二败与领奖的猎人轮次仍缺同轮具名选秀及实选。 [首批目录](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/public-index.json) · [增量目录](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/follow-up/index.json) · [短归档采样](../target/codex-firestone-continuation/actual-evidence/dec3-rustrot-trade/2947296628/frame-00020.jpg)

- 02:59 至 03:13 三批索引新增 14 份 Twitch 归档，抽查 7 份。Dreads 当轮在 10:43 进入标题为 `The Underground` 的大厅，10:47 开始英雄选秀，11:15 出现传说组。Homi 在 7:50 是钻石天梯潜行者内战，可见上古之神的低语活动牌。其余抽查见藏品组卡、战棋或其他节目。同期 CHZZK 与中文查询无新增命中。已确认第二败和领奖的普通场猎人轮次仍缺同轮具名三选一和实选。 [Dreads 的地下场入口](https://www.twitch.tv/videos/2947303872?t=10m43s) · [新增索引与采样证据](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/public-observations.json)

- 03:13 至 03:26 查询到 7 份新增 Twitch 归档，抽查 4 份。helleius 在 2:47 和 4:16 均显示俄语地下竞技场标题，5:03 进入同轮对局，画面未显示精确客户端构建。其余抽查见战棋、其他游戏或没有赛制入场证据的术士内战。CHZZK 和中文检索无新增命中。03:24 后再次核对 helleius 和 Dreads 的两个地下场归档，分别跟到 7:25 的法师对战士、23:55 的下一次匹配。03:27:51 复查 Twitch 剪辑索引也没有新的整轮线索。普通场猎人仍待同轮具名选秀，也未取到最初的被腐蚀者实际三选一和实选。 [地下竞技场入口](https://www.twitch.tv/videos/2947317647?t=2m47s) · [新增索引与采样](../target/codex-firestone-continuation/actual-evidence/dec3-first-corrupted-holding/public-observations.json)

- 03:27 至 03:37 的目录新增五份 Twitch 归档。抽查四份，booobsich 的 0:45 和 xqn 的 1:25 分别显示战棋大厅和对局。abgemiked 到 5:42 仍是开场图，makadamnazarniko 到 2:30 仍在商店。CHZZK、中文检索和当批 Twitch 剪辑无新增命中。普通场仍待和第二败、领奖对应的具名三选一及实选。 [战棋大厅](https://www.twitch.tv/videos/2947331056?t=45s) · [检索与采样回执](../target/codex-firestone-continuation/actual-evidence/dec3-trust-fall/public-observations.json)

- 03:37:39 至 03:48:43 的目录新增四份 Twitch 归档，两份标题为战棋，一份抽查到圣骑士构筑藏品页，一份公开回放返回 403。CHZZK、中文检索和 Twitch 剪辑无新增命中。上一批录像的新增片段中，abgemiked 到 12:35 已在观战棋。makadamnazarniko 的 7:15 同屏出现俄文「标准对局」标题和轮播中的竞技场提示，7:50 是死亡骑士对法师的起手换牌。这帧可以直接复核匹配提示的适用边界。截至 03:51 又核对了韩语原主播公开目录、Inven 竞技场结果帖、YouTube 和 B 站宽关键词检索，尚缺这轮的选秀片段。已确认第二败和领奖的普通场猎人轮次仍待同轮具名三选一及实选。 [标准匹配与竞技场提示同屏](https://www.twitch.tv/videos/2947330765?t=7m15s) · [归档、时间和取证范围](../target/codex-firestone-continuation/actual-evidence/dec3-smoke-bomb-manual/public-observations.json)

- 03:51:22 至 04:04:12 的公开索引新增五份 Twitch 归档。gospodarlive 在 1:25 显示战棋大厅，y4kitori_daisuki 在 7:50 已排入战棋。另两份标题指向战棋，其中一份播放返回 403。Neogreg 的短归档在 0:18、0:57 和 1:45 均为开场图。同期 B 站和 CHZZK 的相关索引无新增命中。普通场仍待同一轮的具名选项和实选，能与第二败及领奖关联。 [检索和逐条采样](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-372-public/observations.json) · [韩语普通场第二败及领奖](https://chzzk.naver.com/video/16476879)

- 04:04:12 至 04:14:34 的新增中文长录 `BV1tBkiz3ESw` 从一轮战士选秀开始。26:00 已满编 30 张，第五次补选的具名三选一是帝国余孽 `BE_EVENT_107`、昼夜节律术师 `TIME_102`、晶石魔像 `BE_861`。26:16 右侧及游戏牌表均新增帝国余孽，界面显示 35/30 并要求移除五张。活动牌锁定 37.2，五次补选确认是地下场。2:16:47 可见同轮战败，标题记为 7 胜 3 负。Neogreg 延长的归档在 9:55 显示 `The Underground` 和三个败场格，另一份俄语新归档在 1:45 为战棋匹配。本批仍待一票普通场把具名选牌、第二败和领奖串到同一轮。 [中文第五次补选](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=1560) · [帝国余孽实选](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=1576) · [Neogreg 地下场](https://www.twitch.tv/videos/2947354031?t=9m55s) · [归档与选项回执](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-372-public/observations.json)

- 04:14:34 至 04:24:01 的公开索引新增四份 Twitch 归档。法语新直播到 7:00 显示战棋匹配，另外三份标题分别指向狂野和两场战棋。CHZZK 和 B 站查询同期无新增。再查 `16476879` 发布者目录，四份回放中仍只有已经确认第二败和领奖的猎人片段属于炉石，上传列表为空。一票普通场仍待补同轮具名三选一和实选。 [法语战棋匹配](https://www.twitch.tv/videos/2947366664?t=7m) · [韩语发布者目录复核](../target/codex-firestone-continuation/actual-evidence/dec3-valet-372-public/public-index.json) · [本批验收记录](../target/codex-firestone-continuation/actual-evidence/dec3-valet-372-public/observations.json)

- 04:24:01 至 04:32:59 新增三个 Twitch 归档。两段进了战棋，一段到 5:10 仍在开包。延长的狂野录像为战士对德鲁伊。Neogreg 在 18:45 显示地下场大厅，27:55 是第五次补选，30:20 要求移除五张。同期 CHZZK 与 B 站的公开索引没有新增命中，`16476879` 发布者仍只有已确认第二败和领奖的猎人片段。另核 wtybill 四段长录，第一段 0:00 显示 37.2 亚煞极之战，1:05 的圣骑士三选一为无穷永动机 `TIME_043`、过去的诺莫瑞根 `TIME_044`、青铜龙士兵 `TIME_720`，1:07 实选诺莫瑞根并增至 7/30。第四段 41:30 同一牌表有 11 胜和三个败场格，42:17 赢下最后一局，随后画面左上记录 12–1。普通场的同轮具名选秀与实选仍待补。 [圣骑士三选一与实选](https://www.bilibili.com/video/BV1o1kqzsEM1/?p=1&t=65) · [三个败场格](https://www.bilibili.com/video/BV1o1kqzsEM1/?p=4&t=2490) · [地下第五次补选](https://www.twitch.tv/videos/2947354031?t=27m55s) · [具体画面与归档回执](../target/codex-firestone-continuation/actual-evidence/dec3-studies-372-public/observations.json) · [04:32 增量索引](../target/codex-firestone-continuation/actual-evidence/dec3-studies-372-public/follow-up/index.json)

- 04:32:59 至 04:41:23 的公开索引新增两份 Twitch 归档。furiousfluffinator 在 3:45 是酒馆战棋匹配，mauritzttv 在 2:31 是《魔兽世界》竞技场。CHZZK 和 B 站当批没有新增命中。已确认第二败和领奖的 `16476879` 仍缺同一轮的具名三选一与实选。 [战棋匹配](https://www.twitch.tv/videos/2947383010?t=3m45s) · [另一归档的实际游戏](https://www.twitch.tv/videos/2947384016?t=2m31s) · [检索时段与采样](../target/codex-firestone-continuation/actual-evidence/dec3-kithix-372-public/normal-arena-observations.json)

- 04:41:23 至 04:48:52 两次复查 Twitch、CHZZK 与 B 站公开索引，无新增命中。Twitch 有 15 份仍在增长的归档，本次抽查其中五份。reapz_hs 在 16:50 是天梯构筑，Neogreg 在 41:20 是带三个败场格的地下竞技场，另三份的采样片段均为战棋。猎人录像 `16476879` 的第二败、领奖及返回一票入口继续沿用，待补同轮具名三选一与实选。 [猎人原片](https://chzzk.naver.com/video/16476879) · [检索与实际采样](../target/codex-firestone-continuation/actual-evidence/dec3-old-gods-redraft-372/normal-arena-observations.json)

- 04:48:52 至 05:02:39 共核六份新增 Twitch 归档。doctorbix 的 5:45 为暗月马戏团装扮页，coolicenuts8 的 2:55 在主菜单，lostmorrow 的 0:22 是战棋入口，flattered_ 和 nohandsgamer 分别在 2:25、1:10 进入天梯构筑，kubu_gaming 的 2:03 是有亚煞极的英雄乱斗牌组。CHZZK 和 B 站本轮在索引中无新增命中。普通场仍缺同轮具名三选一及实选，双古神仍缺同轮第二张的实际出选或保留。 [六份原片与索引](../target/codex-firestone-continuation/actual-evidence/dec3-shimmer-shot-372/observations.json)

- 05:02:39 至 05:10:46 核对两份新增归档。Twitch `timefornerd` 在 2:17 匹配战棋，3:16 进入招募。CHZZK `16481141` 同时录了三款游戏，炉石窗口在 0:40 和 9:50 都可见天梯段位。补查新号、首次入场、两败和韩语普通场标题时，韩语竞技场命中的是先前已确认两票入口的 `16476026`。一票猎人轮次 `16476879` 仍缺同轮具名选秀与实选。 [战棋原片](https://www.twitch.tv/videos/2947404053?t=3m16s) · [韩语原片](https://chzzk.naver.com/video/16481141) · [两轮索引与采样](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0502/observations.json)

- 05:10:46 至 05:14:34 复查公开归档及实际录像标题。韩语 `투기장 (패)` 唯一返回已确认第二败和领奖的 `16476879`，其频道没有同轮的选秀录像。Ryuukarma 的牧师原生选秀在 0:10–2:10 可见，视频发布于太平洋时间 11 月 30 日，早于 37.2 上线。DoseofCoffee 的潜行者轮虽在 37.2 上线后上传，作者注明录于 11 月 30 日，简介标注两次地下补选。VladyHS 的公开直播仍无可定位选秀的归档帧。普通场待补同轮具名出选与实选，双古神待补第二张的出选、实选与保留，或原生界面明确限制第二张的证据。 [韩语猎人原片](https://chzzk.naver.com/video/16476879) · [牧师选秀](https://www.youtube.com/watch?v=ZY5xg_WUuek&t=10s) · [潜行者选秀和原播说明](https://www.youtube.com/watch?v=Fbo6FDHUkoU&t=130s) · [37.2 上线公告](https://hearthstone.blizzard.com/en-us/news/24316976/) · [索引、版本与画面回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0510/observations.json)

- 05:14:34 至 05:20:36 的公开索引新增两份 Twitch 录像。lat_zinn 在 1:50 显示八名玩家的战棋准备界面，dgameraries 在 5:15 仍是开场图。同期 B 站和 CHZZK 未见新候选。猎人 `16476879` 保留第二败和领奖的同轮证据，具名选秀与实选仍待补。 [战棋画面](https://www.twitch.tv/videos/2947412662?t=1m50s) · [开场帧](https://www.twitch.tv/videos/2947412462?t=5m15s) · [公开索引及采样回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0514/observations.json)

- 05:20:36 至 05:30:49 的公开索引新增五份 Twitch 归档。tororomeshi 在 2:20 显示金色天梯段位，jensenw1309 的两份归档按玩家和对手相接，均为同一轮战士对潜行者并显示段位 2。hets_98 在 3:10 已进入八人战棋，verxus_tv 的 2:25 是战士对死亡骑士，标题为冲传说。同期 B 站和 CHZZK 没有新候选。一票场仍待同轮具名选秀，第二张黑暗帝国古神仍待 37.2 出选、实选及同轮完整牌表。 [五份原片时码与索引](../target/codex-firestone-continuation/actual-evidence/dec3-forger-372/observations.json)

- 05:30:49 至 05:42:29 的新增公开索引核到三份 Twitch 归档。`2947424966` 的 0:20 是单人战棋入口，`2947424478` 的 0:20 是双打战棋入口并在 3:10 进入酒馆，`2947429548` 的 0:15 至 1:40 显示战棋开场页。同期 B 站与 CHZZK 未出现新候选。普通场仍需同一轮的具名三选一和实选，第二张古神仍需同轮出选、实选与最终牌表。 [索引和时间点](../target/codex-firestone-continuation/actual-evidence/dec3-charged-call-372/observations.json)

- 05:42:29 至 10:08:49 的新增索引里，国服 `BV1EckqzxEVH` 在 0:28 显示时光之主诺兹多姆 `TIME_063`、游侠将军希尔瓦娜斯 `TIME_609`、穿刺者克洛恩 `BE_732`，0:40 实选希尔瓦娜斯，10:27–10:35 查看同一套 30 张牌。两种竞技场都可能以传说团队开局，片中缺入场票数、确切客户端版本和同轮终局。这组保留作具名初选证据。 [国服原片](https://www.bilibili.com/video/BV1EckqzxEVH/?t=28) · [暴雪竞技场模式说明](https://hearthstone.blizzard.com/en-us/news/24208800)
- CHZZK `16481453` 由法师在 1:12 初选，20:28 弃五张并继续，确认为地下场。Twitch `2947578791` 在 5:37 明示地下标题和两票，6:55 查看初选传说团队，44:50 补选，45:45 开始移除五张。意大利语 `2947555230` 在 32:05 展示当期亚煞极章节，32:55 后进入竞技场，缺同轮首选画面。`16481375` 可读公开索引，视频端返回 401。当前仍缺 37.2 一票场同轮的具名实选与第二败领奖链，以及第二张当期古神实选后与首张同留。 [韩语开局](https://chzzk.naver.com/video/16481453) · [双票与补选原片](https://www.twitch.tv/videos/2947578791?t=0h5m37s) · [新增源回执](../target/codex-firestone-continuation/actual-evidence/dec3-antonidas-372/observations.json)

- 北京时间 10:08:49 至 10:18:00 的新增目录中，按账号和原片标题检索 `Blover233` 只见此前的猎人初选。`BV1EckqzxEVH` 的公开视频详情为单分 P、10:40，说明为空，没有同轮续片。Twitch `2947650339` 6:50 显示 `Play Standard`，`2947657062` 0:34 的竞技场字样来自主播转盘，1:10 已从组好的套牌进入匹配。另有战棋选英雄、标题为狂野的构筑匹配。CHZZK `에라제일` 的炉石归档仍只列出已有第二败与领奖的 `16476879`。普通场仍需同轮一票入口或原始 `GT_ARENA`、具名选秀和第二败领奖，第二张新古神仍需同轮出选、实选和最终保留。 [猎人初选原片](https://www.bilibili.com/video/BV1EckqzxEVH/?t=28) · [标准入口](https://www.twitch.tv/videos/2947650339?t=0h6m50s) · [转盘与匹配](https://www.twitch.tv/videos/2947657062?t=0h0m34s) · [公开目录和本轮回执](../target/codex-firestone-continuation/actual-evidence/dec3-cthun-deck-cost-372/observations.json)

- 10:18 起的公开目录复查找到哔哩哔哩实时房间 `26725922`。直播标题为「欧服休闲竞技场」，10:23 与 10:28 的画面均有三个原生败场格，属于地下场。HearthArena 的两份独立公开牌表给出逐抓及赛果，战绩分别为 6–3、10–3，均缺游戏构建。SaveFile17 的同轮死亡骑士在 1:10:54 可见当期亚煞极活动，1:10:59 至 1:11:34 可读第二败的五组选项，1:13:25 显示 1 胜 2 败且仍可继续。五组补选未见四张当期新古神。下一轮战士在 1:24:42 至 1:24:54 选入泰坦版脱困古神尤格-萨隆 `YOG_516`。 [直播房间](https://live.bilibili.com/26725922) · [公开选秀档案一](https://www.heartharena.com/arena-run/7r2jgc) · [公开选秀档案二](https://www.heartharena.com/arena-run/08tt8x) · [地下第二败原片](https://www.twitch.tv/videos/2947578791?t=1h10m54s) · [战士传说组原片](https://www.twitch.tv/videos/2947578791?t=1h24m42s)
- 10:36 至 10:48 的虎牙公开直播封面显示，`30214356` 与 `24187677` 都有三个原生败场格。`24187677` 战士 1 胜 1 败时的本方剩余牌库行可见克苏恩，帝国之眼 `BE_013`。同局随后可辨认对手和本方场上的这张牌，最后对手英雄败北。画面缺该轮初选、第二张古神实选及客户端构建。另按文件内容去重核对了 179 份本地 HSReplay 原始 XML，其中 53 份标 `GT_ARENA`、4 份标 `GT_UNDERGROUND_ARENA`，均早于 `258741`。普通一票同轮和地下场第二张新古神的实选与保留仍待证。 [战士直播](https://www.huya.com/24187677) · [死亡骑士直播](https://www.huya.com/30214356) · [公开封面与时间戳](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/observations.json) · [原始回放索引](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/local-original-replay-index.json)
- 同一地下战士轮来到 2 胜 1 败后，10:50:43 的对局内发现展示过去的时光流汇 `TIME_436`、永时坚垒 `TIME_446`、鹦鹉乐园 `VAC_409`。10:51:07 显示旅行社职员 `VAC_438` 已用、鹦鹉乐园在手以及该轮的克苏恩仍在本方牌库。两个构建的四张牌面字段一致，`258741` 地下战士的双语生产候选共 16 张，包含这三张。直播缺确切构建号，这组三选一记入局内发现。 [实际选项与入手](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/travel-agent-underground.json)
- 虎牙 `30214356` 的另一地下轮于 10:53:56 显示死亡骑士 2 胜 2 败和「选择新卡牌」。弃五页可见冰川裂片、死亡侍僧、黑曜亡魂 `DEEP_005`、愤怒残魂 `END_004` 四张标「新」。10:55:37 以同一战绩进入下一局，牌库仍可辨认后三张。黑曜亡魂和愤怒残魂的 `classes` 均包含死亡骑士。公开封面未覆盖完整补选三选一，也未显示数字构建。 [直播](https://www.huya.com/30214356) · [弃牌和保留牌表](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/huya-dk-second-loss.json) · [官方败后补选说明](https://hearthstone.blizzard.com/en-us/news/24208800)
- 公开目录复查至北京时间 10:57:42。新增 Twitch `2947685260`、CHZZK `16482408` 的公开索引可读，视频端分别返回 403 和 401，赛制待核。普通场仍缺同一轮的一票入口、具名实选、第二败与领奖相连的原件。双古神仍待同轮第二张出选、实选和两张同在最终牌表。 [目录与访问回执](../target/codex-firestone-continuation/actual-evidence/dec3-school-ready-372/observations.json)
- `BV1wgkizhECW` 在 2:25 可见地下战士开局牌表，包含 37.2 活动牌帝国余孽 `BE_EVENT_107` 与泰坦版脱困古神尤格-萨隆 `YOG_516`。19:10 显示 11 胜 2 败，19:27 显示 12–2 结算。19:42 切至下一轮战士的 0/30 首抓，三组为末世的姆诺兹多 `END_037`、首席管理官奥丁 `TTN_811`、深岩矿工布莱恩 `DEEP_020`。19:56 的奥丁组预览列清理污染、米诺陶牛头人、匠人之锤，20:00 实选奥丁后为 4/30。23:18 新轮以 0–0、三个败场格开打。两轮开局各可还原 30 张牌，其中黑暗帝国四张新古神均未出现。 [旧轮开局](https://www.bilibili.com/video/BV1wgkizhECW/?t=145) · [37.2 活动公告](https://hearthstone.blizzard.com/en-us/news/24315645) · [12–2 收官](https://www.bilibili.com/video/BV1wgkizhECW/?t=1167) · [新轮首抓](https://www.bilibili.com/video/BV1wgkizhECW/?t=1182) · [新轮开打](https://www.bilibili.com/video/BV1wgkizhECW/?t=1398)
- 258741 双语生产回放分别保存旧轮 12–2 的结束记录和旧牌表，以及新轮实选奥丁、完整组卡与新牌表。原片未显示客户端构建号。三张首抓面卡及可见的三张奥丁组卡在 256589 和 258741 的双语卡面字段一致。原片中的同名重印按现行赛季卡库写入受控回放。 [双语回放与截图](../target/codex-firestone-continuation/actual-evidence/dec3-normal-round-105742/observations.json)
- 10:57:42 至 11:09 的公开目录和画面复查中，amortean、mrvery888 和国服「龙巢战」单局都可见三个败场格。CHZZK `16463393` 于 12 月 2 日 00:02 开播、12 月 3 日 11:05 发布，开头可见天梯赛季结算，片尾抽样仍有段位。Twitch `2947687481` 先展示当期亚煞极活动，4:00 至 9:20 抽见带段位的构筑。虎牙此前已确认带克苏恩的地下战士由 2–1 升到 3–1，进入下一场时仍只有一败。两个整轮验收继续待证。 [龙巢战](https://www.bilibili.com/video/BV1Us1qzSEZf/?t=3) · [韩语天梯录像](https://chzzk.naver.com/video/16463393) · [活动与构筑原片](https://www.twitch.tv/videos/2947687481?t=4m0s) · [虎牙战士](https://www.huya.com/24187677) · [目录与实际画面](../target/codex-firestone-continuation/actual-evidence/dec3-normal-round-105742/observations.json)
- 从 11:09:25 接续核对普通猎人 `16476879`。1:40、2:22、12:47、13:04 的游戏时钟依次为 00:42、00:43、00:53、00:53，与平台开播时间（韩国时间 00:40:53）加上各自录像偏移相符。开头进大厅时该轮已是 0–1、评分 4862。2:22 起手确认为 `WW_827`、`TIME_060`、`BE_733`，画面将第三张标为换掉。后段连续录到同轮第二败、25 尘和一包，以及返回一票入口时的评分 4838。公开频道目录有七段视频，炉石仍只有这一段。以三张起手牌反查 228 份去重缓存回放 XML 与 18 份公开逐抓页面，均未找到同一份记录包含三张。三份单张相符的逐抓是术士或死亡骑士。本机最新 `Power.log` 为 12 月 1 日，早于这轮。该猎人的具名初选与实选仍待补。 [原片](https://chzzk.naver.com/video/16476879) · [时钟、牌名与索引回执](../target/codex-firestone-continuation/actual-evidence/dec3-ordinary-hunter-110925/observations.json)
- 新增 CHZZK `16481667` 的长录在 1:50 进入收藏，23:20 和 3:53:20 可见带段位的构筑对局。Twitch `2947698253` 在 0:21 的匹配提示提及竞技场，0:32 的实际背景仍显示构筑套牌选择。33.4 官方只确认该赛季的地下第二败取消保底传说位，现版同轮第二张新古神仍依出选、实选和最终牌表验收。 [韩语长录](https://chzzk.naver.com/video/16481667) · [Twitch 选套牌和进局](https://www.twitch.tv/videos/2947698253?t=32s) · [33.4 官方说明](https://hearthstone.blizzard.com/en-us/news/24229030)
- 虎牙地下战士 `24187677` 的 3–1 对局在北京时间 11:17:45 可见对手败北，11:18:26 同轮以 4–1 进入下一局，起手可见克苏恩 `BE_013`。该画面可读牌库 26 张及起手 4 张，另有一张幸运币。258741 双语生产回放保持同一轮记录，读回 4–1 和 30 张牌。其中新古神只有一张 `BE_013`，另有两个克苏恩的子嗣。原片构建号待证，两个同名核心印次按当季卡库还原。此为后续补选前的牌表。 [战士直播](https://www.huya.com/24187677) · [30 张牌及双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-ordinary-hunter-110925/observations.json)
- 北京时间 11:19:35 至 11:39:13 复查六批公开目录。CHZZK 的普通场定向搜索仍指向 `16476879` 已知的第二败和领奖。新增 Twitch 画面为战棋、开播倒计时或黑屏，普通一票仍缺能与同轮终局相连的具名初选和实选。虎牙新增两轮地下第二败补选，含实际三选一和各自提交后的 30 张牌表。 [普通猎人原片](https://chzzk.naver.com/video/16476879) · [本批索引与原件](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-111935/observations.json) · [地下古神取证](#372-竞技场古神的选秀范围)
- 北京时间 11:39:13 至 12:07:16 又复查七批公开目录。虎虎侠_与残影的直播画面均显示三个原生败场格，残影的 B 站与虎牙为同一局猎人对战。CHZZK 作者的炉石归档仍只有已知的猎人第二败和领奖，国服猎人初选仍为一段。普通场同轮的具名初选与实选继续待证。 [普通猎人原片](https://chzzk.naver.com/video/16476879) · [国服初选](https://www.bilibili.com/video/BV1EckqzxEVH/?t=28) · [目录及逐帧回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-113913/observations.json)
- 北京时间 12:07:16 至 12:18:05 的公开目录增量仍缺普通场同轮具名初选到第二败领奖。虎牙 `30214356` 的新猎人在 12:12:36 从失时往生、机轮车、沙龙酒仙三张中实选机轮车，12:13:18 的 27/30 牌表显示四张机轮车。12:13:36 的可见大厅标题为地下竞技场，按钮显示两票。随后一轮死亡骑士在 12:16:18 以 0–0 和三个败场格开打。此前短暂出现的圣骑士选秀及完成画面缺票数、失败次数与奖励内容。猎人的具名实选用 258741 双语生产回放读回；地下第二张新古神的同轮实选及保留继续待证。 [直播](https://www.huya.com/30214356) · [时间点和赛制画面](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-120716/observations.json) · [猎人双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-120716/hunter-initial-pick-production.json)
- 北京时间 12:18:05 后的公开目录复查到 12:36:14，直播原帧核到 12:36:32。虎牙 `30214356` 的死亡骑士为 2 胜 0 败且显示三个败场格，`31368935` 的猎人以 5 胜 2 败继续对局，第三败场格仍空。两场均未显示数字构建。CHZZK 普通猎人已有同轮第二败和领奖，具名初选仍待原件。地下场也仍缺同轮第二张黑暗帝国古神的出选、实选及两张同留的牌表。 [死亡骑士直播](https://www.huya.com/30214356) · [猎人直播](https://www.huya.com/31368935) · [普通猎人后半程](https://chzzk.naver.com/video/16476879) · [检索和同轮画面回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-121805/observations.json)
- 北京时间 12:36:32 至 12:43:44 续查。虎牙 `31368935` 同一地下猎人从 5 胜 2 败到 6 胜 2 败，12:40:31 进入下一局。17 个 B 站公开缩略图中，`21078545`、`1760813413`、`26725922` 均可见三个败场格，战绩分别为 2–1、3–1、9–2。画面均无数字构建。普通猎人发布者公开归档仍只有第二败和领奖所在的炉石精简片段，第三方直播目录对应的开播时间是北京时间 12 月 2 日 23:40:53。普通一票场仍缺同轮具名初选，地下场仍缺第二张新古神实选和两张同留的完整牌表。 [普通猎人频道](https://chzzk.naver.com/2f687097faf5e24927b7f701230075a1/videos) · [地下猎人直播](https://www.huya.com/31368935) · [跨平台索引和原帧](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-123632/observations.json)
- 同轮归并的原生对照使用 `255790` 本机地下原局。两个客户端会话共五份 `Arena.log` 快照，`Draft Deck ID` 与同轮开局的 `Decks.log` 完全一致，`Power.log` 明确为 `GT_UNDERGROUND_ARENA`。每份快照列 24 个不同卡号，开局码补出六个重复副本，主牌合计 30 张。用 `258741` 双语卡库走生产入口，切到无轮次模式又返回时仍归同一轮；开局码入账后，随后的两份快照继续保留精确 30 张。此原件用于验证归并和牌表计数，缺初选和奖励原始记录。 [原生行号、逐卡份数及双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-123632/native-correlation.json)
- 北京时间 12:43:44 至 12:50:55 的公开目录新增片段仍未补到普通一票场的同轮初选。虎牙地下猎人 `31368935` 的 6–2 和 7–2 开局分别能从 26 张牌库加四张起手、27 张牌库加三张起手还原 30 张牌，共 23 个不同卡号，份数逐张相同。12:46:51 的匹配文字明确写地下竞技场，12:47:09 的下一局仍有三个败场格。258741 双语按两个画面重放轮次，重开后仍为同一轮 7–2，普通场分账 0–0。两份开局牌表均无黑暗帝国新古神，源片数字构建未显示。 [猎人直播](https://www.huya.com/31368935) · [两帧逐卡与双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-124344/hunter-production.json) · [本批公开索引](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-124344/observations.json)
- 北京时间 12:57:52 的虎牙公开帧承接此前 7–2 的猎人，第三个败场格转红，最终 7–3。完成「帝国竞争者（第2步）」也符合暴雪公告所列的地下场六胜以上条件。这轮的领奖画面待证。12:58:34 另起死亡骑士，首个传说组列老腐和老墓 `WW_357`、亚历山德罗斯·莫格莱尼、纯净圣母 `BE_036`，下一帧右侧牌表确认实选莫格莱尼。`CORE_RLK_706` 和 `RLK_706` 同名、同费、同攻血，原片印次和新轮赛制待证。258741 双语按两个印次和两种模式重建 8 组，重开后旧猎人保存 7–3 和精确 30 张，新选牌只属于死亡骑士。回连后的公开帧出现不同昵称和段位徽章，无法连到此前死亡骑士选秀。两段公开帧均未显示数字构建。 [虎牙直播](https://www.huya.com/31368935) · [暴雪赛季成就条件](https://hs.blizzard.cn/news/24301454/) · [原始帧与双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-125055/observations.json)
- 19 份 HearthArena 公开页面中，17 份能以同一站内轮次编号串起 30 抓、完整牌表、编号赛果和领奖条目，结尾均为第三败。逐抓逐局按 258741 卡库双语重跑，每种语言 510 笔实选、470 组具名三选一和 109 场赛果一致，40 笔只保留可见的已选卡。这批页面的赛果缺客户端构建、原始 GameType、逐局标识、时间戳与补选后的逐局牌表。跨站关联仍需要原始轮次键，或同一玩家下完整主牌及份数与连续战绩。现有页面没有连上已知普通猎人，也未出现同一轮保留两张新古神。 [猎人逐局记录](https://www.heartharena.com/arena-run/1l7qjz#results) · [死亡骑士逐局记录](https://www.heartharena.com/arena-run/dk1d26#results) · [页面关联及双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-125055/public-join-production.json)
- 北京时间 13:05:03 至 13:11:18 补录了斗鱼和 B 站的公开画面。斗鱼 `300358` 和 `128489` 的新画面均为五次补选中的第 2 次，可确认地下竞技场。`12144113` 可见选秀选项，源片赛制与实选待证。B 站 `26725922` 在 13:06:22 显示弃五张界面和 `34/30`，13:10:47 同房可见 0–1、三个败场格及一次局内发现，三项为半稳定的传送门 `TIME_000`、星界坠雨 `BE_258`、围攻城门 `TLC_EVENT_400`。该次发现来源、实际选择及与较早画面的完整轮次关联继续待证。这批画面均缺可读的数字构建与最终完整牌表。 [斗鱼选秀](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-130503/douyu-selection-details.jpg) · [B 站直播](https://live.bilibili.com/26725922) · [逐帧与索引回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-130503/observations.json)
- 北京时间 13:13:04 后复查公开目录及本机存档。注册安装路径最新的 `Arena.log` 停在 11 月 16 日，`Power.log` 和 `Decks.log` 停在 12 月 1 日，HearthMate 现有三轮也早于 37.2。公开助手的 `Arena.log` 是回放示例，缺真实构建和对应 `Power.log`。新增 Twitch `2947771790` 和 `2947776185` 为战棋，`2947776228` 第 32 秒是观战猎人 1–0，原生三个败场格确认地下场。新 B 站画面的战绩为 6–1、6–2，同一位主播后帧为 7–2。普通场同轮首选至第二败和领奖保持开放。 [本机文件时间](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-131304/local-arena-freshness.json) · [新归档与画面](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-131304/observations.json)
- 从北京时间 13:25:46 到 13:36:19 续查公开归档。Twitch、CHZZK 的相应目录无新增录像，Redbeard 延续观战猎人，原生仍有三败格。另沿曾发布普通场选秀的四位 B 站作者查看公开合集，投稿动态接口返回 `412`，作者最近一期活动仍需从可访问归档核对。已验明的普通猎人第二败和领奖仍缺同一轮的具名首选。 [公开目录和观战画面](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-132546/observations.json) · [作者公开合集检查](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-132546/ordinary-video-authors.json)
- 12 月 3 日俄语术士普通竞技场。13:48 对死亡骑士时徽章为 0 胜，13:53 对牧师时为 1–0。14:11:11 击杀牧师时计时浮层消失，原生徽章完整露出两个空败场格。14:11:23 赛后显示「亚煞极苏醒」485/750，定位到 37.2。14:11:57 对法师开场时徽章为 2–0。从两次开场的 26 张牌库与 4 张起手、27 张牌库与 3 张起手分别复原出同一份 24 种共 30 张。牌表含泰坦版尤格 `YOG_516`，两张有同名印次的牌按当季系列映射。与 19 份 HearthArena 旧页面无完整牌表匹配，频道尚未发布这次开播的归档。258741 中英文生产回放重开后都读回同一普通轮、2–0 和 30 张，回放按权威牌表补齐的 30 条空名记录仅代表已知卡号。数字构建、原生轮次号、初选及第二败领奖待核。 [直播来源](https://www.twitch.tv/trojandownload) · [37.2 上线和当期活动](https://hearthstone.blizzard.com/en-us/news/24315645) · [暴雪普通场规则](https://hearthstone.blizzard.com/en-us/news/24208800) · [同轮原帧与牌表](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-133619/trojan-normal-round-2-0.json) · [双语回放索引](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-133619/observations.json)
- 12 月 3 日 trojandownload 普通术士续查。北京时间 14:35:19 法师 Naufomi 认输，14:35:29 同期「亚煞极苏醒」到 617/750，14:35:37 原生准备页确认 3–0。第四局对法师 Vajdasagi95、第五局对恶魔猎手 dollface 的开场分别从 26＋4 张、27＋3 张再次复原同一份 24 种共 30 张。第四局重连后完成，14:59:17 原生准备页确认 4–0。15:16:27 第五胜露出两个空败场格，15:16:47 金色宝箱页确认本轮结束，开箱后约 15:16:56 实际发放两个卡包和一张旅店门票，15:16:59 返回普通竞技场一票入口。以 258741 卡库中英文重建到生产轮次存储，重开都只有同一已结束普通轮、同一 30 张及 5–0，地下记账为 0–0。数字构建与原生轮次号未显示。15:53:42 频道仍在直播，公开归档列表与本场关联归档均无此次开播的前段。术士同轮具名初选和实选待证。普通场第二败继续独立引用猎人原片。 [同轮原始帧回执](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/continuation.json) · [实际领奖画面](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/terminal-media-segments/20261203T071655189000Z/frame-02.jpg) · [258741 双语生产回放核对](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/validation-summary.json)
- 12 月 3 日 trojandownload 新猎人轮。术士领奖后另开一轮。约 15:18:29 传说包三选一为桶沿警长 `WW_359`、梦想策划师杰弗里斯 `WORK_027` 和米米尔隆 `BE_588`。实选米米尔隆，4/30 画面另有 `BE_207`、`TID_099`、`BE_900`，其中 K9-0 型机械狗来自该传说包。普通选秀 `WORK_040`／`WORK_020`／`BE_861` 实选晶石魔像，下一组 `TIME_EVENT_999`／`CORE_EX1_611`／`TTN_931` 实选时间之沙。对恶魔猎手 EdgeRunner 的第一局开场有 0 胜和两枚空败场格，从 26 张牌库与 4 张原始起手重组为 27 种共 30 张，包含三项已见实选及米米尔隆整个组包。258741 双语均以当次复取的普通猎人分表通过三组选秀评分和实际选择落库，重开后猎人牌表仍与已完成的术士轮独立。首局对 EdgeRunner 失利后，15:33:37 对牧师 Patriote 开场显示 0–1；27＋3 张再次独立核出同一份 30 张。15:46:43 同一猎人对牧师落败，15:46:53 的 0 胜宝箱确认本轮结束，约 15:46:58 实际领取 25 奥术之尘和 1 个卡包，15:47:01 回到单票入口。双语重开均保持同一猎人轮的三项实选、30 张牌、0–2 和已结束状态，术士 5–0 单独保留。普通场的 37.2 同轮具名初选、实选、第二败及领奖实证已齐。 [初选、实选及第一局原始帧](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/hunter-draft-observed.json) · [双语回放核对](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/hunter-validation-summary.json)

#### 258741 选秀和第二败的生产回放

- 中英文固定卡库均返回 `BE`、`TIME_TRAVEL`、`TITANS`、`WILD_WEST`、`ISLAND_VACATION`、`CORE`、`EVENT` 七个赛季系列，普通与地下使用同一个系列查询。`WONDERS`、`SCHOLOMANCE` 和 `ESCAPEFROM_VIOLET_HOLD` 均不在当季系列表。37.2 调整黑暗帝国系列的出选频率，基希克斯 `BE_090` 仍在已确认的选秀禁选表中。实时三选一和历史选中行保留实际观察到的卡号。 [37.0 系列](https://news.blizzard.com/en-us/article/24301454/37-0-patch-notes#arena-updates) · [37.2 选秀调整](https://hs.blizzard.cn/news/24315645/index.html) · [基希克斯禁选公告](https://hearthstone.blizzard.com/en-us/news/24307311) · [卡库判定](../crates/hm-data/src/cards/db.rs) · [实时和历史投影](../crates/hm-data/src/arena/view.rs)
- `258741` 的 CardDefs 和两份随包卡库确认六张可收藏核心牌使用 `Core_` 前缀。乌鸦神像、石丘防御者和石拳食人魔为 `CORE`，月火术、空气元素和荒蛮之主卡利莫斯为 `CORE_HIDDEN`。以全大写 `CORE_` 作为受控输入，修前六张均回退到原版，竞技场直接查卡面时显示卡号和 0 费。现在先按两种核心前缀核同一印次，参考榜对同一核心印次只列一次，有足量样本时优先用目录卡号对应的统计。预留印次退出参考榜，实时选项与历史选中记录保留输入卡号并补足牌名和费用。中英文共验证 12 次印次查找，普通与地下、德鲁伊与萨满的 8 组投影共检查 24 条候选行和 8 条历史选中行。另有 `hm-data` 950 项通过、6 项原标记忽略，`hm-golden` 166 项通过、4 项原标记忽略，数据层严格 Clippy 通过。 [CardDefs 精确身份](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/current-core-printings.json) · [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/core-printings-before.json) · [修后回执](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/core-printings-after.json) · [验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/validation-summary.json)
- 将印次修正后的同八组回包交给本地 Chromium，主窗竞技场页的 24 条候选、52 条参考榜和 8 条已选记录逐行对齐卡号、双语牌名与费用，浏览器无页面错误。 [主窗渲染回执](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/arena-browser.json)
- 已选行用全大写卡号打开详情时，宿主原先返回 `card: null`。`get_card_details` 现按同一核心印次读卡面。乌鸦神像的双语回归核对当前费用、抉择卡面、可独立读取的原版以及缺失印次的空回包。宿主库 1,058 项通过、3 项原标记忽略，严格 Clippy 通过。 [宿主修前](../target/codex-firestone-continuation/actual-evidence/dec3-printing-details/detail-before.log) · [宿主修后](../target/codex-firestone-continuation/actual-evidence/dec3-printing-details/detail-after.log) · [严格检查](../target/codex-firestone-continuation/actual-evidence/dec3-printing-details/detail-clippy.log)
- HearthstoneJSON 的卡图请求区分大小写。乌鸦神像和石丘防御者都用卡表的 `Core_` 取到缩略图和完整卡面，全大写写法四次返回 404。宿主卡图协议现在按随包卡库解析同一核心印次，两种写法共用相同的图源和缓存。原版仍用自己的卡图。宿主回归复现修前的 404，并验证缩略图、完整卡面和原版的独立命中。宿主库 1,057 项测试通过、3 项原标记忽略，宿主及数据层严格 Clippy 通过。 [图源状态](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/art-cdn-response.json) · [宿主修前](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/art-host-before.log) · [宿主修后](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/art-host-final.log) · [严格检查](../target/codex-firestone-continuation/actual-evidence/dec3-catalog-parity/art-host-clippy.log)
- 用古尔丹 12 月 2 日地下竞技场原片中的 `TIME_040`、`END_026`、`BE_151` 三选一，在 258741 卡库构造两种赛制各一轮。生产服务保留候选顺序，中英文 `Arena.log` 的两条同次 `Client chooses` 只记一张虚无残遗 `END_026`，随后丢弃已经选走的旧候选帧。普通场以 `GT_ARENA` 记账，地下以 `GT_UNDERGROUND_ARENA` 记账。控制输入分别复现同轮 2 胜 1 负到 2 胜 2 负。普通场 `NO_ACTIVE_DRAFT` 只切换显示状态，`IN_REWARDS` 确认结束，重复奖励信号保持幂等。地下场这时收到 `REDRAFTING`，同轮保留选中行并继续，第三败后收到 `IN_REWARDS` 才结束。中英文两种模式共四组通过。普通场的一整轮仍需 258741 公开原片或原始日志。 [实际三选一](https://www.bilibili.com/video/BV16D1rzEEij/?p=2&t=2148) · [解析与轮次接线](../crates/hm-core/src/log/arena.rs) · [生产复跑](../target/codex-firestone-continuation/actual-evidence/dec2-normal-branches/production-rounds.log)
- 本轮 `Arena.log` 解析 9 项、竞技场金标 5 项、数据层 92 项均通过。数据层覆盖基希克斯从两种模式的参考榜移除，同时保留公开候选和历史选中行。 [数据层回执](../target/codex-firestone-continuation/actual-evidence/dec2-normal-branches/hm-data-arena-tests.log)

#### 竞技场局内职业分表

- 推帧后的按需补表此前只查看本地选秀轮次的英雄。缺少此轮的本地记录，或本地轮次的英雄与实际开局不同，都会使本局职业分表的请求缺失。现在局内用引擎从本局确认的 `GameType` 和职业，只请求对应的普通或地下分表。赛制或职业未确认时等待本局证据，已确认赛制仍可用自己的全职业表。局外选秀英雄可预取两种模式。 [宿主调度](../crates/hm-app/src/store_tasks.rs) · [两种模式的请求与缓存](../crates/hm-data/src/cloud/runtime.rs)
- 宿主回归先用无本地轮次的普通德鲁伊补表，再用本地仍记法师的地下德鲁伊补表。两次通过生产云服务入口加载不同的受控回包，切换后分别保留在正确的模式。职业未知、构筑对局、返回选秀大厅和同窗冷却也有覆盖。宿主 45 项，数据层竞技场 53 项及时间窗 3 项通过，两包严格 Clippy 通过。 [宿主回执](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/hm-app-arena-tests.log) · [数据层回执](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/hm-data-arena-tests.log) · [时间窗回执](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/hm-data-window-tests.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/backend-clippy.log)
- 以 Firestone 19.5.8 第 265199–265225 行的同模式职业请求为对照。本次对局端点声明 `druid`，职业选秀端点的响应声明 `druid-hero_06bp`。收到的两种模式、两种时间窗表分别用 `258741` 中英文卡库走生产评分，8 组均读回对应奥术封印计数。样本量不足时可见选取率，打出胜率及推荐保持缺省。评分输入为受控候选，统计为公开聚合数据。 [原始报文与时间窗](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/arena-seal.json) · [生产评分回执](../target/codex-firestone-continuation/actual-evidence/dec2-1757-arena-routing/production-tables.log)
- 当普通德鲁伊补表仍在请求中，确认下一场是地下德鲁伊时，旧代码会把地下场的请求挡在相同的职业和时间窗键上。已按赛制独立认领和提交，同赛制请求仍去重。修复前的复现取不到地下请求。修复后让普通场请求失败，地下分表仍能提交 40 次出选，普通职业表保持缺省。宿主回归通过生产云服务入口加载受控报文，两表逆序返回后分别读回普通 20 次和地下 40 次。宿主 1,056 项、数据层 916 项通过，3 项按原标记忽略。两包严格 Clippy 通过。 [修复前](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/class-fetch-before.log) · [修复后](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/class-fetch-after.log) · [开发测试](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/backend-tests-unrestricted.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/backend-clippy.log)
- `258741` 中英文各跑普通和地下两种回放。`Power.log` 起初只给构建号，第二败前再给明确的 `GameType`。战绩存储随该场结果纳入正确的赛制。完全缺少赛制的一局单独记录，竞技场胜负不计这一局。`Arena.log` 确认同轮普通场以 2 胜 2 败领奖，地下场 2 胜 2 败后重选，第三败后以 2 胜 3 败领奖。两种语言都保留 37.2 具名选牌中的 `END_026`，重复确认只记一次。 [四组生产回放](../target/codex-firestone-continuation/actual-evidence/dec2-late-arena-mode/production-rounds.log) · [复跑程序](../target/codex-firestone-continuation/hammer-replay/src/bin/arena_late_mode_probe.rs)

#### 35.4 普通竞技场单票与终局

- 2026 年 5 月 5 日的 35.4 双职业普通竞技场录像在 53:10 显示 `The Arena`、一张通票和 5 胜或 2 负的规则。接着进入同一轮法师与德鲁伊选秀。54:30 的选项为艾瑞达蛮兵 `GDB_320`、破链角斗士 `TTN_475` 和龙脉混血兽 `CATA_723`。54:58 的选项为树木生长 `YOP_026`、音频切分机 `ETC_536` 和淘金客 `WW_391`，右侧牌表已加入龙脉混血兽。 [单票入场](https://www.youtube.com/watch?v=FS1uF0bqlX8&t=3190s) · [第一组三选一](https://www.youtube.com/watch?v=FS1uF0bqlX8&t=3270s) · [第二组三选一](https://www.youtube.com/watch?v=FS1uF0bqlX8&t=3298s) · [35.4 双职业公告](https://hearthstone.blizzard.com/en-us/news/24266874/35-4-patch-notes)
- 同一轮在 1:39:17 已有 2 胜 1 负，右侧牌表仍有龙脉混血兽。英雄落败后，1:39:28 显示奖励，1:39:32 回到单票入口。用 `ArenaMode::Normal`、258741 中英文卡库和普通场全职业统计复跑两组三选一，共核对 12 条候选。两种语言均保留卡号、顺序和牌面费用。每种语言有两条匹配当前普通场统计，使用普通场的 4 胜高胜档。复跑结果位于 `target/codex-firestone-continuation/actual-evidence/dec2-normal-arena/historical-normal-production.json`。此原局用于辨认普通模式和复验评分入口，37.2 的同轮原局仍待取证。 [第二败前的战绩与牌表](https://www.youtube.com/watch?v=FS1uF0bqlX8&t=5957s) · [结算奖励](https://www.youtube.com/watch?v=FS1uF0bqlX8&t=5968s) · [返回单票入口](https://www.youtube.com/watch?v=FS1uF0bqlX8&t=5972s)

#### 37.2 地下竞技场传说组和重抽

- 波兰语 `nilatarion` 的 37.2 地下场在 2:15 展示萨满的风暴之王托里姆 `TTN_835`、梦想策划师杰弗里斯 `WORK_027`、歌唱明星卡瑞斯 `VAC_449` 三组。托里姆的组员中有当季七系列之外的元素毁灭 `AT_051`、雷霆绽放 `SCH_427`，以及存在同名印次的强行透支。2:46 选定卡瑞斯，2:50 牌表读到卡瑞斯和炫目演出者 `VAC_301`、海妖之歌 `VAC_308`、麦芽岩浆 `VAC_323`。以可见牌面重建三张主卡和六个可核组员，用 258741 中英文卡库及 Firestone 普通、地下萨满分表复跑。两个可能的强行透支印次各验证一次，共 8 组。生产评分保留画面中的组员及归属，元素毁灭和雷霆绽放的独立赛季系列检查均为排除，四张入选牌均写入同轮。录像未穷尽杰弗里斯组员，普通场为受控输入。 [三张传说主卡](https://www.twitch.tv/videos/2947141067?t=2m15s) · [托里姆组员](https://www.twitch.tv/videos/2947141067?t=2m22s) · [卡瑞斯入组](https://www.twitch.tv/videos/2947141067?t=2m50s) · [官方七系列](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes#item5) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec2-post-2331-arena/legendary-groups-production.json)
- Firestone 北京时间 23:26 更新的普通场萨满近三日对局表中，元素毁灭、雷霆绽放和风暴之王托里姆各有 27 次在起始牌库的记录，各对应 17 次胜利。23:29 更新的选秀表只列托里姆。近三日窗口跨补丁且没有逐局标识，三个计数相同仍不能确认三张牌在同一轮，当前普通场的赛制和完整选秀继续按原片或原始日志验收。 [普通场对局表](../target/codex-firestone-continuation/actual-evidence/dec2-post-2331-arena/firestone-arena-cards.json) · [普通场选秀表](../target/codex-firestone-continuation/actual-evidence/dec2-post-2331-arena/firestone-arena-draft.json)
- Dreads 的 12 月 1 日回放先显示亚煞极之战活动入口和本赛季的七个系列，再从 `The Underground` 进入新轮次并选择战士。传说组展示三张主卡和各三张组员。云端翔龙 `TLC_888` 和焦油暴君 `TLC_605` 都是安戈洛龟途卡牌，分别出现在梦想策划师杰弗里斯和塞拉赞恩组内。选择阿扎达斯后，武器专家、升级和凿刻随它进入牌表。 [已上线活动和赛季系列](https://www.twitch.tv/videos/2946391260?t=0h8m28s) · [地下入场](https://www.twitch.tv/videos/2946391260?t=0h16m56s) · [三个传说组](https://www.twitch.tv/videos/2946391260?t=0h20m0s) · [选组后的牌表](https://www.twitch.tv/videos/2946391260?t=0h20m16s)
- Vlady 的潜行者在地下重抽首轮见到异教低阶牧师、三条七和小玩物小屋，随后进入弃牌阶段。另一个新开轮次录到萨满的三次出选。按两场画面录入八轮三选一和三组传说组合，用 258741 的生产评分入口复跑中英文，共 72 条候选行。双语均保留候选顺序、费用和所属传说组。同名印次按固定版卡表的现行印次录入。普通竞技场的 37.2 具名出选与本机原始选秀日志继续收集。 [潜行者重抽](https://www.twitch.tv/videos/2946395055?t=0h47m9s) · [五张替换牌](https://www.twitch.tv/videos/2946395055?t=0h49m12s) · [萨满选秀](https://www.twitch.tv/videos/2946395055?t=1h30m12s)
- 对同一八轮加载战士、潜行者和萨满职业表后，两种语言的总体选取率及 6 胜选取率共 96 项，88 项与 Firestone 画面显示一致。异教低阶牧师在重抽画面显示 23.3% 和 21.2%，同一回放按潜行者分表复算为 26.7% 和 25.1%。画面的抽到影响与入组影响都为空，选秀当时的统计请求仍待核实。其余两处总体选取率差值分别为 0.1 和 0.4 个百分点。 [重抽画面](https://www.twitch.tv/videos/2946395055?t=0h47m9s) · [萨满选秀画面](https://www.twitch.tv/videos/2946395055?t=1h30m12s)
- 37.2 的排队画面提示，两种竞技场使用相同的卡牌。暴雪确认两种模式开轮都有四张牌的传说组，37.2 又将黑暗帝国系列的出现频率调回与其他系列相同。普通竞技场当局选项、地下组员和各模式统计分别以对应样本为准。 [37.2 排队画面](https://www.twitch.tv/videos/2946722543?t=0h7m0s) · [两种模式的传说组](https://news.blizzard.com/en-us/article/24208800/hearthstone-arena-expands-with-new-underground-mode) · [37.2 选秀频率](https://hearthstone.blizzard.com/en-us/news/24315645/patch-372-is-now-live-battlegrounds-season-15-new-event-and-more)
- 用同版卡库与职业表复算七轮常规出选、三张传说主卡和九张组员能从画面读出的抽到或入组影响。中英文共 114 个数值，70 项保留两位小数后完全一致，最大误差为 0.03 个百分点。重抽那组三张牌在画面上有六个空白影响值。回放在英雄未知时进入地下全职业统计，重现这组六个空白，两种语言合计 12 项。该组三张牌的总体和 6 胜选取率也都在画面值 0.1 个百分点以内。这支持选秀当时可能用了地下全职业表，实际请求仍待核实。 [传说组画面](https://www.twitch.tv/videos/2946391260?t=0h20m0s) · [重抽画面](https://www.twitch.tv/videos/2946395055?t=0h47m9s)

复跑结果保存在 `target/coordination/overlay-removal/258741/arena-current/twitch-258741-production.json`，职业表复跑和逐项核对见同目录 `twitch-258741-production-class-stats.json`、`twitch-258741-rate-parity.json` 和 `twitch-258741-impact-parity.json`。输入为按录像记录的牌面，直播开始时间、回放编号和模式见 `twitch-public-archives.json`、`dec2-vod-archive-expansion.json` 及对应时间点的帧。

#### 37.2 竞技场古神的选秀范围

12 月 3 日公开俄语直播在 13:20 取样时见到弃五张后的 30/30，以及原生牌表末段的亚煞极 `BE_784`。同房随后明示地下场匹配，实际对局画面显示 4–1。13:22 的两张画面独立抄录后，分别用 24 张牌库、5 张原牌手牌、1 张已打原牌，以及 23、4、3 张，恢复到同一份 25 种共 30 张的牌表。硬币及后来生成的兵主之杖不计入原始牌组。原生删牌界面有一张冰霜巨龙之怒，已进入对局的牌组仍保留两张同名。258741 两种语言的生产回放均保存同一轮、4–1、30 张及单独的亚煞极。源片数字构建与四个同名牌的原始卡号待证，回放按当前七个系列内的印次读取。同牌组的新古神只有亚煞极，第二张实际出选、实选并同留仍待原件。 [俄语直播](https://www.twitch.tv/amortean) · [补选、原生赛制与生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-131304/amortean-retained-30.json)

同一直播北京时间 13:29 在对死亡骑士时显示 5–1，13:37 在对萨满开场时显示 6–1，两局的原生徽章都带三个败场格。分别用 26 张牌库、3 张手牌和 1 张已打原牌，以及 27 张牌库和 3 张起手，独立复原出与 4–1 两帧相同的 25 种共 30 张，包含一张亚煞极 `BE_784`、两张冰霜巨龙之怒和两张滑行者巨怪。以完整牌表、连续战绩和对手变化关联三局，原生轮次 ID 和准确构建号待核。258741 中英文受控回放保存为同一轮地下 6–1，四个同名牌采用当季参考印次。第二张新古神仍待同轮实际出选、实选与同留。 [俄语直播](https://www.twitch.tv/amortean) · [牌表、原生战绩和双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-132546/amortean-round-advance.json)

黑暗帝国上线公告写明牌组限一名古神。258741 可收藏且标有 `OLD_GOD=1` 的是古神主谋尤格-萨隆 `BE_009`、克苏恩，帝国之眼 `BE_013`、恩佐斯，梦境之末 `BE_017` 和亚煞极，泰坦杀神 `BE_784`。竞技场公告说明普通与地下的首选都用传说组，地下有五张败后重选。37.2 公告的竞技场变动是恢复黑暗帝国系列的普通出选权重，未说明已有一张古神时是否会限制第二张的出选或确认。33.4 曾移除该季第二次重选的保底传说，适用范围是当时的赛季。普通与地下的现行古神选秀限制继续分别待证。 [扩展上线规则](https://hearthstone.blizzard.com/en-us/news/24304163/reign-of-the-black-empire-is-now-live) · [竞技场传说组与重选](https://news.blizzard.com/en-us/article/24208800/hearthstone-arena-expands-with-new-underground-mode) · [37.2 竞技场更新](https://hearthstone.blizzard.com/en-us/news/24315645) · [33.4 赛季规则](https://hearthstone.blizzard.com/en-us/news/24229030)

12 月 2 日北京时间 17:18 和 17:23 的两条尤格禁用报告来自同一名玩家，均明确指向标准组卡，描述古神主谋尤格-萨隆 `BE_009` 在自己的收藏列表中显示禁用、标准对手仍能打出。可见回复均来自玩家，指出牌组已有一张黑暗帝国古神时，其余会标 `BANNED`。发帖人在第二帖表示此前不了解这个限制。两帖没有当时的牌表、禁用画面或构建号。另一条 `168833` 于 12 月 1 日 17:17 发布，比 37.2 上线公告早约 8 小时 38 分，作者在「Blessings of Yogg-Saron」任务中见到 `Banned`，后补充可以打出传说牌完成任务，原帖未给具体赛制，也无官方回复。 [标准组卡首帖](https://us.forums.blizzard.com/en/hearthstone/t/banned-card-yogg-mastermind/168875) · [同玩家续帖](https://us.forums.blizzard.com/en/hearthstone/t/yogg-mastermind-is-banned-but-played-by-others/168876) · [任务帖](https://us.forums.blizzard.com/en/hearthstone/t/mastermind-yogg-saron-banned-even-though-required/168833) · [37.2 上线时点](https://us.forums.blizzard.com/en/hearthstone/t/patch-372-is-now-live-battlegrounds-season-15-new-event-and-more/168844)

37.2 官方禁牌表在构筑栏仅列狂野背叛者高弗雷 `JAIL_509`，竞技场与乱斗的全局禁牌栏为空。竞技场栏的红色卡牌说明对应退赛退款，调整出选名单另有公告，例如 37.0.2 移出的基希克斯。国服 12 月 3–10 日为标准构筑的英雄乱斗，美洲公告为当地 12 月 2–9 日。`258741` 中英生产复验中，标准和狂野均可单独搜索并加入 `BE_009`，另外三张古神在主牌时会触发单古神限制。两个竞技场入口都投影了受控输入的 `BE_009`，国服地下牧师原局也有从牌库实际抽到并打出的记录。第二张新古神的败后出选、实选和同留仍待同轮直接证据。 [暴雪禁牌表](https://us.forums.blizzard.com/en/hearthstone/t/bans-what-and-where/151289) · [37.2 已知问题首帖](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567) · [选秀调整](https://hearthstone.blizzard.com/en-us/news/24307311) · [国服英雄乱斗日程](https://hs.blizzard.cn/news/24315645/index.html) · [论坛、卡号与生产验证回执](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-ban-scope/observations.json)

北京时间 12 月 3 日 16:13 复取 HearthPulse 展示的 HSReplay 首抓快照，页面标注源更新时间为 14:00:07。按公开卡图的精确卡号逐组读取 133 组，四张新古神各自只占一个组的主卡，配套牌与其余 129 组均未出现这些卡号。用 `258741` 中英文卡库核对主卡与配套牌的卡号、稀有度和牌名。亚煞极组的三个配套卡号与下方国服原片一致。德雷阿佳丝和财宝猎人尤朵拉的组员也与 RedBeard 当天地下潜行者原片一致。快照只展示成员身份，重复副本数量以原生牌表为准。逐局构建、竞技场子模式及败后补选待按原局记录。两张同留仍需当期同轮原件。 [公开首抓组合](https://hearthpulse.net/legendaries/) · [133 组回执与三处原生对照](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/public-initial-groups.json)

八份可读的 HearthArena 记录都有 30 抓、30 张牌及第三败。猎人 `1l7qjz` 在首选选中克苏恩，术士 `1ungzh` 选中恩佐斯，死亡骑士 `dk1d26` 和猎人 `vib7di` 选中亚煞极。四次实选都能在对应的记录页牌表读到，八轮的可读选项和牌表均未显示同轮第二张新古神。记录页没有数值构建或败后各版牌表。 [猎人首选克苏恩](https://www.heartharena.com/arena-run/1l7qjz#choices) · [术士首选恩佐斯](https://www.heartharena.com/arena-run/1ungzh#choices) · [死亡骑士首选亚煞极](https://www.heartharena.com/arena-run/dk1d26#choices) · [八轮原始选中项与牌表对账](../target/codex-firestone-continuation/actual-evidence/dec2-old-gods-arena/heartharena-readback.json)

11 月 28 日发布的死亡骑士录像单列为历史样本。短版 0:50 已选的四张牌里有 9 费亚煞极，4:50 拍到败后五抓，7:10 的换牌画面中亚煞极仍在 30 张牌里。长版 2:14:00 可读同一轮 12 胜 2 败的奖励箱，确认是地下场。256589 与 258741 双语快照中四张古神的名称、费用和身材相同。这份旧局仍缺完整的重选牌序，不能用来裁定 37.2 能否同时保留两张。 [短版初选](https://www.bilibili.com/video/BV1821KzNEiB/?t=50) · [换牌画面](https://www.bilibili.com/video/BV1821KzNEiB/?t=430) · [12 胜 2 败](https://www.bilibili.com/video/BV1D21KzNENh/?t=8040)

12 月 3 日用 258741 中英文随包卡库解码 HSMonk 当季两页的 32 份套牌码。其中有 27 份狂野、5 份标准，狂野页嵌有 3 份标准牌表。27 份狂野只覆盖萨满和死亡骑士。9 份主牌各有一张新古神，分别为 5 份尤格-萨隆和 4 份亚煞极；所有狂野样本主牌与乐队经理备牌合计至多一张。页面提供套牌码，未提供添加第二张的客户端结果、对局构建号或竞技场选秀顺序。两种竞技场的同轮实选与狂野局内获得第二张都继续按相应原局验收。 [当季狂野牌表](https://hsmonk.com/decks/wild?period=current-season) · [当季标准牌表](https://hsmonk.com/decks?period=current-season) · [按牌串赛制和精确卡号对账](../target/codex-firestone-continuation/actual-evidence/dec3-keysmith-live/hsmonk-deck-production.json)

德雷阿佳丝 `BE_703` 的亡语先从牌库抽古神，抽不到才随机获得。当前定向回归通过，生产入口把牌库中的已知卡与四张场内生成候选保留为独立分支。通过生成、复制或场内洗入取得的古神单列。选秀验收仍需要同一轮先后选中并保留两张的证据，或已有一张时原生选秀明确限制第二张的画面。 [暴雪对亡语的说明](https://hearthstone.blizzard.com/en-us/news/24294373/updated-9-29-2026-36-6-patch-notes) · [生产候选回归](../target/codex-firestone-continuation/actual-evidence/dec2-old-gods-arena/gen-pool-branches.log)

12 月 3 日国服地下战士原片补齐同轮的传说组实选与两次败后补选。0:16 的传说组展示塞特斯 `BE_557`、亚煞极，泰坦杀神 `BE_784` 和阿扎达斯 `BE_055`。0:26 原生牌表增至 4/30，确认选中亚煞极组，另外三张是 `BE_044`、`BE_861`、`BE_327`。首败后五组出现在 25:12–26:00，最后一组实选当期活动牌帝国余孽 `BE_EVENT_107`。第二败后在 47:21 见到 2 胜、2 败、第三败格空着，47:24–48:04 又有五组补选。两次调整完成时，28:15 和 49:10 的原生 30 张牌表均保留同一张亚煞极，28:48 的下一局起手也可直接看到它。帝国余孽确认该轮处于 37.2 活动版本，原片未显示数字构建。 [开局传说组](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=16) · [实选四张](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=26) · [首败后实选帝国余孽](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=1576) · [第二败战绩与补选入口](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=2841) · [首轮保留](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=1695) · [次轮保留](https://www.bilibili.com/video/BV1tBkiz3ESw/?t=2950)

- 12 月 3 日虎牙战士 `24187677` 的同轮战绩由 4–1 变为 4–2。北京时间 11:31:46 的第 2 抓展示猛击 `CORE_EX1_391`、碎裂扫荡者 `END_034`、匠人之锤 `TTN_467`，实选匠人之锤。11:32:47 的 35/30 编辑页确认五张新牌，分别是灶头厨师、匠人之锤、秘典翻译官、滑行者巨怪及 37.2 活动牌帝国余孽。编辑过程中一度把虚空幽龙史学家移出，随后撤回，最终移出新抓的灶头厨师。11:38:43 同轮开局的牌库 27 张加起手 3 张，确认保留克苏恩 `BE_013` 和帝国余孽 `BE_EVENT_107`。活动牌锁定 37.2 期间，数字构建号待证。 [战士直播](https://www.huya.com/24187677) · [补选与后续牌表原件](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-111935/observations.json) · [37.2 活动公告](https://hearthstone.blizzard.com/en-us/news/24316976/)
- 同日独立的虎牙牧师 `30214356` 在 11:30:20 的第 5 抓显示灵知沙漏 `TIME_050`、神圣惩击 `CORE_CS1_130`、火羽凤凰 `CORE_UNG_084`，实选火羽凤凰。11:30:35 的编辑页可见五张新增牌，11:31:17 以 0–2 继续，牌库 26 张加四张起手牌，另有一张幸运币。最终 30 张保留一张克苏恩及两张古言术：预，火羽凤凰已移出。该轮原片构建待确认，同名印次均按 258741 当季卡库还原。两轮中英生产回放共四组，核对了可见的三选一、实选和权威牌表替换，各自重开后仍为同一轮。两份最终牌表各只有一张新古神，第二张的实际出选、实选和同留仍待证。 [牧师直播](https://www.huya.com/30214356) · [双语逐卡回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-111935/redraft-production.json)
- 两轮虎牙地下补选后的牌表继续追到新开局。11:54:27 的战士为 6–2，26 张剩余牌和四张手牌与 4–2 提交的牌表逐张一致，含一张克苏恩、一张帝国余孽及两把匠人之锤。11:59:56 的牧师为 3–2，26 张剩余牌、四张起手牌和额外的幸运币可单独核对，30 张仍含一张克苏恩和过去的时光流汇。12:00:34 该局手中展示当期活动牌上古之神的低语，支持 37.2 活动期。12:03:59 至 12:04:35，该牌从手牌移到全局效果，手中克苏恩由 10 费变为 8 费，牌库由 19 张减至 17 张，旅行社职员和古言术：现进入手牌。12:05:16 已用列表显示 8 费克苏恩，客户端数字构建仍待证。258741 中英四组回放在原轮次读回相同战绩、牌表及普通场 0–0 分账。 [原件与时间戳](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-113913/observations.json) · [四组生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-113913/followup-production.json)
- SaveFile17 的同一直播在 1:10:54 出现亚煞极苏醒活动。3:13:30 战士第二败后为 3–2，第三个败场格空着，随后连续五抓实选针岩图腾、倒霉的炸药师、破地钻机、晶石魔像、石头护手。3:15:40 的编辑页确认五张移出牌中的晶石魔像标「新」，其余四张为原有牌。3:16:40 的 27 张剩余牌和三张起手可还原整套 30 张，传说尤格为泰坦版脱困古神尤格-萨隆 `YOG_516`，四张黑暗帝国新古神均未入组。258741 双语生产回放读回全部 15 个选项、五个实选及最终牌表。原片数字构建仍待证，第二张新古神的同轮出选、实选和保留继续待证。 [同直播活动](https://www.twitch.tv/videos/2947578791?t=1h10m54s) · [第二败及补选](https://www.twitch.tv/videos/2947578791?t=3h13m30s) · [30 张开局牌表](https://www.twitch.tv/videos/2947578791?t=3h16m40s) · [双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-113913/savefile17-production.json)
- 同一战士轮次的新归档末段中，3:53:00 可见 4–2 和三个败场格，3:58:02 悬停手牌显示 `Yogg-Saron, Unleashed` 及 `Titan`，锁定 `YOG_516`。两种尤格印次在 258741 都是 9 费 7/5。3:58:10 明示单局胜利，3:58:30 的 150 金币对应通行证 92 级奖励，随后的画面回到主菜单，未拍到竞技场领奖。第二张当期古神的原生出选和同留继续待证。 [尤格手牌](https://www.twitch.tv/videos/2947578791?t=3h58m02s) · [单局胜利](https://www.twitch.tv/videos/2947578791?t=3h58m10s) · [奖励画面及时间戳](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-124344/observations.json)

两次补选的十组三选一已逐组对照时码、选项与实选，均未出现另外三张新古神。在 258741 中英文卡库用生产 `score_offer` 复跑 20 组，均读回原片选项顺序、牌名、费用和实选对应行。竞技场日志的两种重选开始写法也均延续本轮。当前能确认已有古神可跨两次败后补选保留。普通场第二张能否出选，以及地下场能否出选并保留第二张，仍待原生牌表或原始选秀日志裁定。场内生成继续单列。 [十组三选一、实选与帧号](../target/codex-firestone-continuation/actual-evidence/dec3-old-gods-redraft-372/god-draft-observation.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-old-gods-redraft-372/redraft-production.json) · [重选日志定向回归](../target/codex-firestone-continuation/actual-evidence/dec3-old-gods-redraft-372/redraft-tests.log)

258741 的四张精确卡号均有 `OLD_GOD=1` 和 `DONT_PICK_FROM_SUBSETS=1`。用这四张做了生产记录的独立受控回放。在普通初选或地下败后补选的输入中先给定一张，再给定第二张的三选一、实选与最终 30 张牌表。12 个有序搭配分别在中英文和两种竞技场通过，共 48 组。第二张能进入实时选项和选中记录，牌表保存及重开后两张都在。下一份完整快照移除第二张时，也会撤掉该张的选中记录。同轮出现第二张的服务器实盘仍待证。 [回放及字段核对](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0502/observations.json) · [48 组生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0502/observed-pair-production.json)

另核对一条标题指向双尤格的公开录像。作者注明该轮录于 2026 年 6 月 4 日，具体为 `OG_134` 尤格-萨隆和 `DMF_004` 尤格-萨隆，命运主宰。1:11:30 可见地下场补选，适用范围为黑暗帝国上线前的旧卡。37.2 的第二张黑暗帝国古神仍需原生选秀选项、实选及之后的完整牌表。 [原片与录制说明](https://www.youtube.com/watch?v=IAhAU4ei11I&t=4290s) · [印次与采样回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-after-0514/observations.json)

- 12 月 3 日 15:49 后新增的地下死亡骑士。tommy_y_fontana 的新归档在 17:00 可见 2–0 与三个空败场格，17:30 显示首败后的第一抓，`TIME_612`／`WW_331`／`TTN_715` 中选了奇迹推销员。41:28 的第二次补选第二抓可见骨堆、受伤的托维尔人、苦痛侍僧。受伤的托维尔人入选后在 41:40 带「新」标记被移出，41:58 继续排队，45:00 为同一死亡骑士 3–2，第三个败场格仍空。片段缺核定构建的画面，也未见补选第二张黑暗帝国古神并同留。Redbeard 15:50 的潜行者 28/30 可见宝藏猎人尤朵拉，仍未出现双古神证据。 [第一抓](https://www.twitch.tv/videos/2947810736?t=17m30s) · [第二次补选](https://www.twitch.tv/videos/2947810736?t=41m28s) · [原帧与字段](../target/codex-firestone-continuation/actual-evidence/dec3-trojan-ordinary-terminal-141330/underground-two-redraft-review.json)

- 继续检查 RedBeard 当天的地下潜行者。2:19:38 的原生大厅同时显示 `The Underground`、入场需两票、12 胜或三败结束。右上方的一票是账户票数。2:21:15 的三组主卡为半兽人迦罗娜 `TIME_875`、德雷阿佳丝 `BE_703` 和财宝猎人尤朵拉 `VAC_464`。2:21:45 已实选尤朵拉，另外三张是饮品侍者 `VAC_461`、龟壳游戏 `WW_416` 和愚人金 `DEEP_022`。此轮在 2:48:10 对死亡骑士开场时为 2–0，仍显示同组尤朵拉。原片未显示数字构建号。 [RedBeard 地下入口](https://www.twitch.tv/videos/2947776228?t=2h19m38s) · [传说组实选](https://www.twitch.tv/videos/2947776228?t=2h21m45s) · [原始画面回执](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/live-observations.json)
- 同一轮 RedBeard 地下潜行者在 3:16:58 首败后为 4–1，3:17:03–3:17:24 五次补选依次实选卡亚矿石造物、似曾相识、吹嘘海盗、暗言术：窃、沙赫柯特工兵。暗言术：窃 `DEEP_021` 的 `258741` 卡库记录列牧师、潜行者两个职业。3:19:54 的 30/30 提交页上，沙赫柯特工兵带「新」标记被移出，其余四张新牌保留。3:23:06 以 4–1 对另一名潜行者开打，牌表仍显示尤朵拉和四张补选牌。用 `258741` 双语生产入口逐组核了 15 个选项、五次实选及提交的 30 张牌，重开后为同一地下轮次。该轮传说首选是尤朵拉，原片数字构建待核。 [首败与补选](https://www.twitch.tv/videos/2947776228?t=3h16m58s) · [提交牌表](https://www.twitch.tv/videos/2947776228?t=3h19m54s) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/rogue-first-defeat-production.json)

- 12 月 3 日地下牧师从首局追到第一次补选提交。16:15 的中文直播显示 0–0 和三个空败场格。16:19 从牌库抽出 9 费 7/5 的古神主谋尤格-萨隆 `BE_009`，16:21 打出并在额外回合选择头脑 `BE_009t1`、领域 `BE_009t4`。16:22 首败后五组三选一均可读，依次实选影叶入侵、永时火焰箭、白鸽学徒、古言术：预、影叶入侵。编辑时曾显示暂时移出五张新牌，提交前改为移出五张原牌。16:23 随同一轮 0–1 进入下一战，对手为战士。0–1 原片仍有一张尤格及三张影叶入侵，其中两张来自补选。五抓的十五个选项内没有第二张新古神。原片数字构建待核，按现赛季核心印次补齐同名牌的卡号。用 `258741` 中英文生产入口重建，在两种语言中均逐行读回五抓、五次实选与最终 30 张，重开后保留同一地下轮次与 0–1。 [直播原始帧和牌表](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/priest-first-defeat.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/priest-production.json)

- 同轮牧师在 16:33 对战士落败，大厅显示 0–2、两个红叉和一个空败场格。第二次补选依序实选拆迁修理工 `CORE_REV_023`、和善的银行职员 `WW_384`、异教水晶工匠 `CORE_RLK_814`、伪装的克熙尔 `TTN_741`、炽热火炭 `VAC_414`。16:34 提交前移出本轮新选的拆迁修理工、伪装的克熙尔，以及原有的符文供能魔像、昼夜节律术师、海关执法者。16:35 同一轮以 0–2 对另一名牧师开打，四张起手中的古神主谋尤格-萨隆与本次新选的异教水晶工匠同时可见，牌库加起手共 30 张。按 `258741` 双语重建，生产评分和轮次存储各读回两次补选共十组三选一、十次实选，重开后仍是同一地下轮次、0–2 和最终 30 张，各有两张银行职员、两张炽热火炭、一张尤格。原片未显示数字构建。该轮补选的三十个候选中没有第二张新古神，第二张实际出选、实选和同留仍待同轮原件。 [第二败、逐抓与提交原帧](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/priest-second-defeat.json) · [双语两次补选回放](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/priest-two-redrafts-production.json)

- 12 月 3 日另一轮国服地下萨满在 16:48 对萨满时为 0–0，牌库栏可见克苏恩，帝国之眼 `BE_013`。16:57 首胜后直接排队，下一局对术士可见 1–0 与三个空败场格。按开局的 27 张牌库加 3 张原起手、首抽后的 26 张牌库加 4 张手牌，各自复原同一副 22 种共 30 张，其中一张克苏恩、两张克苏恩的子嗣和两张滑行者巨怪。按 `258741` 中英文卡库核对精确卡号，两种同名印次按当季核心牌记录。两局之间没有补选，第二张当期古神的出选、实选和同留仍待败后原件。原片未显示数字构建。 [首局、战绩与两帧牌表](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/shaman-first-win.json) · [公开直播](https://live.bilibili.com/1901380765)

- 同轮地下萨满在 17:07 对术士落败，大厅为 1–1，显示一个红叉和两个空败场格。完整五抓依次选食人魔帮歹徒 `WW_418`、灼拳智者 `BE_303`、针岩图腾 `DEEP_008`、哀嚎蒸汽 `CORE_WC_042`、步移山丘 `WW_382`。17:08 的 30/30 编辑页确认五张全部保留，移出五张原牌，其中闪电箭由两张减为一张。紧接着以 1–1 对法师开打，牌库 26 张加四张原起手，可再次复原同一副 23 种共 30 张，克苏恩、帝国之眼在第二个起手槽。幸运币单列。以 `258741` 中英生产入口复跑，五组三选一、五次实选、最终牌表及重开后的同轮战绩均一致。这次 15 个选项没有第二张新古神，原片数字构建待证。 [首败、五抓与独立的两份牌表](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/shaman-first-loss.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/shaman-first-loss-production.json)

- 国服萨满同轮在 17:23 对法师落败，原生大厅显示 1–2、两个红叉和一个空败场格。第二次补选依序选风暴勇士 `TTN_801`、破地钻机 `WW_002`、可靠陪伴 `WW_027`、针岩图腾 `DEEP_008`、雷电跳蛙 `YOG_524`。17:25 原生 30/30 页移出本次新选的风暴勇士和破地钻机，以及三张原牌闪电箭、哀嚎蒸汽和雷电崩鸣。17:26 以 1–2 对另一位萨满开打，牌库 27 张加三个先手起手能独立复原同一副 30 张。仍有一张克苏恩，针岩图腾从一张增至两张。`258741` 中英文生产回放在同一轮次依序读回两次补选、十组三选一、十次实选和两份提交牌表，重开后保留 1–2 与最终牌表。第二次补选的 15 个选项也未见另一张新古神，原片数字构建待证。 [第二败、逐抓、提交与开局原帧](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/shaman-second-loss.json) · [双语两次补选回放](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/shaman-two-redrafts-production.json)

- 12 月 3 日俄语主播 TommyFontana 的独立萨满轮次在 2:27:20 显示 3–2、两个红叉和一个空败场格。五抓依次实选消融元素 `VAC_328`、癫狂元素 `BE_870`、锐目侦察兵 `EDR_950`、麦芽岩浆 `VAC_323`、妖术 `CORE_EX1_246`。2:29:58 的原生 30/30 页移出带「新」标记的锐目侦察兵及四张原牌，最终 30 张的唯一传说为地母塞拉赞恩 `BE_337`。2:30:30 继续以 3–2 对另一位萨满。用 `258741` 俄语卡库核对原片牌名与印次，中英文生产回放读回 15 个选项、五次实选及编辑后的牌表，重开后保留同一地下轮次。原片数字构建待核。 [第二败](https://www.twitch.tv/videos/2947810736?t=2h27m20s) · [提交前 30 张](https://www.twitch.tv/videos/2947810736?t=2h29m58s) · [逐帧证据](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/tommy-shaman-second-loss.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/tommy-shaman-second-loss-production.json)

六个独立地下轮次共留有四次首败和五次第二败的完整补选，合计 45 组三选一、135 个选项位置。按 `258741` 中英文卡库对账，普通 78、稀有 41、史诗 16，传说为零。重复出选按其所在组分别计数。此范围只覆盖完整拍到的五抓，第二张新古神能否出选并同时保留仍待同轮原件。 [九次补选逐卡对账](../target/codex-firestone-continuation/actual-evidence/dec3-underground-legendary-redraft-1610/visible-redraft-offer-coverage.json)

12 月 3 日北京时间 19:04 汇合 Firestone 两个公开导出窗口，去重后有 2,727 个 10 至 12 胜轮次，每轮都有完整的 30 张主牌。按北京时间 12 月 2 日 02:00 后创建筛得 869 轮，其中 189 轮含当期新古神，未见同一牌串有两张不同的新古神。导出有轮次创建时间、牌串及战绩，缺客户端构建号和逐抓选项。第二张当期新古神的出选、实选和同留仍待同轮原片或明文规则。 [上个补丁牌表](https://static.zerotoheroes.com/api/arena/stats/decks/last-patch/overview.gz.json) · [最近 20 天牌表](https://static.zerotoheroes.com/api/arena/stats/decks/past-20/overview.gz.json) · [逐轮核对](../target/codex-firestone-continuation/actual-evidence/dec3-dual-god-1859/firestone-highwins-readback.json)

北京时间 12 月 3 日 19:22，虎牙 30214356 的地下萨满从 7–1 变为 7–2。第二败后的五张实选和 30/30 提交均已对账。第 2 抓可逐张确认虚空幽龙史学家、萨隆邪铁托维尔和止水湖蛇颈龙，实选萨隆邪铁托维尔。提交保留新选的炽焰祈咒和混调师，原古神主谋尤格-萨隆 `BE_009` 也留在下一局牌库。其余四抓缺完整落选画面，直播未显示数字构建号。该轮加入提交牌表样本，九次完整五抓样本的数量不变。 [虎牙直播](https://www.huya.com/30214356) · [实选、提交与下一局原帧](../target/codex-firestone-continuation/actual-evidence/dec3-dual-god-1859/observations.json)

北京时间 12 月 3 日 20:02，B 站 30461232 的地下克苏恩萨满从 4–1 变为 4–2，完整拍到败后五组、五次实选和 30 张提交。三选一的 15 个位置有 12 张普通和 3 张稀有，20:06 下一局的 26 张牌库与四张起手再次对到同一副牌，仍保留 `BE_013`。用 `258741` 中英文生产入口重放，两次都读回五抓、30 张、4–2 以及重开后同一轮。完整样本现为七轮十次、50 组三选一、150 个位置，其中普通 90、稀有 44、史诗 16、传说 0。原片未显示数字构建，当日暴雪分发清单各区均为 `37.2.0.258741`。地下同轮第二张新古神的出选、实选和提交仍待直接证据。 [公开直播](https://live.bilibili.com/30461232) · [原帧、选项、提交和双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-underground-followup-1932/observations.json)

12 月 3 日 17:38 后的国服续查中，虎虎侠的新一轮传说首抓可见戈贡佐姆 `VAC_955`、纯净圣母 `BE_036` 和半兽人迦罗娜 `TIME_875`，实选迦罗娜并进入常规选牌。这三个传说组的主卡均无 `OLD_GOD`。另一个死亡骑士轮次在 17:40 落败后直接进入匹配，画面未给出这是第几败或五抓提交。俄语牧师续片也只补到匹配与下一局。原片均未显示数字构建号，完整五抓样本仍为九次，第二张当期古神实选并同留继续待证。 [国服传说首抓](https://live.bilibili.com/21078545) · [俄语牧师续片](https://www.twitch.tv/videos/2947862288?t=16m0s) · [直播范围和关键帧哈希](../target/codex-firestone-continuation/actual-evidence/dec3-underground-late-1737/observations.json)

17:49:46 至 18:00:55 的新增公开素材里，国服已有克苏恩的同一轮萨满在 17:54 到达 3–2，牌表仍显示克苏恩。该轮第二败后的五抓已计入上文。新增 Twitch 归档的抽查画面只见主菜单及英雄收藏。完整补选仍为九次，第二张当期古神同轮出选、实选和提交后保留待证。 [公开目录与关键帧](../target/codex-firestone-continuation/actual-evidence/dec3-gvg123-fast-forward-1753/arena-since-174946.json)

12 月 3 日 17:31 开始抽帧时，另一轮地下死亡骑士已到第四抓。出选时的牌表和 17:33 编辑后的 30/30 都有三条带星牌，逐张确认为墓地尊主塔兰吉 `TIME_619`、邦桑迪 `TIME_619t`、赞达拉的惨象 `TIME_619t2`。只有塔兰吉本体可收藏，后两张是同一奇闻的随组组件，与公开首抓第 17 组完全一致。这三张均未标记 `OLD_GOD`。数字构建和该轮首抓画面待证。 [公开直播](https://live.bilibili.com/4987701) · [两张原始帧及卡库对照](../target/codex-firestone-continuation/actual-evidence/dec3-yogg-ban-scope/observations.json) · [暴雪奇闻组选秀说明](https://hearthstone.blizzard.com/en-us/news/24244423/34-2-patch-notes-battlegrounds-arena-and-gameplay-updates)

#### 37.2 地下竞技场的锻造造物协议

- TeamAmerica 以牧师继续地下竞技场的 6 胜 2 负轮次。造物协议消耗 2 点法力，依次展示伪信徒 `TTN_484`、和善的银行职员 `WW_384` 和白鸽学徒 `TIME_037`。选中白鸽学徒后，两张复制在下一次出牌前均可见于手牌。 [手中的造物协议](https://www.twitch.tv/videos/2946722543?t=1h25m26s) · [三张选项](https://www.twitch.tv/videos/2946722543?t=1h25m29s) · [两张复制入手](https://www.twitch.tv/videos/2946722543?t=1h25m38s)
- 生产候选查询按基础卡号 `TTN_430` 已能列出剩余牌库中的随从，锻造牌面 `TTN_430t` 原先缺这条规则。现在两种形态筛出同一份剩余随从候选。按录像三张牌及一张对照法术构造 258741 地下场景，查询返回三张随从，源牌库里的白鸽学徒仍只有一张。 [候选规则](../data/rules/poolRules.json) · [回归](../crates/hm-core/tests/dynamic_related.rs)

#### 白鸽学徒的抽牌和手牌生命值

Firestone 19.5.8 第 257752 行标记同侧手牌与牌库随从。HearthMate 补上白鸽学徒 `TIME_037` 的当前高亮，手中随从是生命值加成目标，已知牌库随从用于抽牌规划。11 月 5 日构建 `255790` 的对局第 234074–234273 行记录了该战吼抽到圣者麦迪文，抽到时生命值为 7，随后同一实体变为 9，`LAST_AFFECTED_BY` 指向白鸽学徒。同次结算也更新了祖拉玛特的仆从等原有手牌随从的生命值。已复核该卡的费用、身材和卡文与 `258741` 一致。12 月 2 日的地下竞技场原片在 1:26:44 打出先前复制的白鸽学徒，约 1:26:47 抽到和善的银行职员，随后手中随从出现加成动画。 [当日打出](https://www.twitch.tv/videos/2946722543?t=1h26m44s) · [抽到的随从](https://www.twitch.tv/videos/2946722543?t=1h26m47s) · [当前卡表](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [回归](../crates/hm-core/tests/d63_highlights.rs)

当日原片用同一直播的 37.2 新外观作版本参照。原始标准日志有精确构建号，入手和加成后的生命值可按实体核查。 [卡表和逐帧回执](../target/coordination/overlay-removal/258741/arena-current/dove-version-and-frames.json)

### 对局内发现的抽到胜率和当前选项

- Firestone 352964–352999 的竞技场发现组件读取 `drawnThenWin / drawn`，再减同职业基准。拼装组件跳过此统计。HearthMate 原来把构筑抽到胜率填入竞技场发现行，还把曾出现在发现样本中的牌标成推荐。18:50 Windows 调试版按普通、地下分别读取本模式的抽到胜率。职业行与基准同一时间窗且各有至少 100 个样本时显示差值，悬停可看绝对值和样本数。同模式全职业回退只显示绝对值及范围。发现观测只作行说明，拼装组件没有抽到胜率。
- 本机 `last-patch` 缓存中，牧师 `BE_151` 普通竞技场是 140 胜 / 280 次抽到，地下是 1000 / 1822，职业基准分别为 4492 / 8194 和 43056 / 78928。起源大厅普通竞技场全职业是 988 / 1612。定向帧检查用这些数据锁定模式、统计口径和拼装边界。炉石内显示仍待实战核对。
- 同一局的来源实体有公开选项时优先展示这组选项。回放钩手拖曳旧地下竞技场第 2647 行，原 build 250339 和注入 build 256589 均显示原始日志的三张实际选项。注入的已知轮换场景同时具备 23 张完整池，选完后恢复完整池。换来源实体、阵营或对局时均拿不到这组三张。
- 11 月 13 日核对发现，9 月 10 日地下竞技场第 2647 行的时空艇长 `TIME_054`，会被套用当前补丁的全职业抽到胜率（363 胜 / 742 次）。当前统计补丁开始于北京时间 11 月 4 日 03:00。12:05 Windows 调试版在已知对局开场早于 `last-patch` 开始时收起该局的竞技场抽到胜率、留牌云统计及牌表胜率；实际三张发现选项照常显示，竞技场帧仍按竞技场处理。本次以已取得明确起点的 `last-patch` 窗口为限；跨补丁滚动窗和旧赛季完整名单仍待取证。
- `arena_discover_uses_drawn_stats_for_the_match_mode_and_scope` 定向通过。普通与地下竞技场在补丁开始时仍分别显示本模式的数据，注入历史选项的帧保留三张牌并收起 `TIME_054` 的胜率。
- 12:12 Windows 调试版把 `discover/latest` 的构建号从缓存传到候选行的说明。11 月 12 日刷新文件有 502 个不同卡号，构建号 `255130`。9 月的钩手拖曳选项中只有时空艇长在这份样本里。它的说明现在明确写明 Firestone 来源和 `255130`，抽到胜率仍按对局统计窗口处理。旧缓存缺构建号时明确写补丁未知。样本只按原卡号匹配。缓存里的 `CORE_EDR_001` 是 2/4 呓语魔橱，`EDR_001` 是 3/3 满怀希望的树妖；`CORE_CS1_112` 与 `VAN_CS1_112` 同为神圣新星，分别 3 费、5 费，样本只包含前者。Firestone 72450–72460 同样取原始卡号，但丢弃了构建号。
- `arena_discover_pool_reaches_engine_tracker` 定向通过。离线载入样本后回放地下竞技场原始日志至第 2647 行，保留全部三张选项，只有时空艇长得到 `255130`。注入的两组核心版和旧版也只标记原始样本包含的卡号。主窗和悬浮层已装配，当前客户端同屏仍待验收。

### 按本局版本核对竞技场轮换

- Firestone 2435–2454 优先使用内置或覆写的赛季系列，只有系列为空时才看 `validArenaPool`。72450–72460 从聚合统计的 `cards` 提取观察到的卡号，尚无字段证明每张是当季普通发现合法牌。69793 关闭双职业竞技场开关，100047–100052 在该版本会从统计请求移除英雄技能后缀。双职业的裂变池已有独立规则，其余双职业生成语义待逐牌取证。
- 本地真实地下竞技场夹具 `real-arena-underground-2026-09-10/input.log` 第 497–500 行记录 build 250339。第 2644–2647 行记录钩手拖曳实体 5 的三张公开选项。用 256589 卡库回放，原先从 37.0 轮换给出 23 张候选，排除了本次实际出现的炸药工程师与火炮长。36.4 和 37.0 的系列名单来自不同赛季。[暴雪 36.4 公告](https://hearthstone.blizzard.com/en-us/news/24293283/364-patch-notes) [暴雪 37.0 公告](https://hearthstone.blizzard.com/en-us/news/24301454/370-patch-notes)
- 现在收藏牌候选和按赛季系列判断的奥秘、计数器先检查对局版本与卡库的轮换是否兼容。版本缺失时，以已核实的卡库版本作为参考。轮换拿不准时，详情可按同一局、我方玩家和确切来源实体显示当前公开选项；选择结束即收起。修正后的回放正确显示炸药工程师、火炮长、时空艇长。普通及地下竞技场在 build 255790、256589 的钩手拖曳仍为 23 张基线候选；未知更新的 build 256590 没有借用旧轮换。历史完整候选名单和当季逐卡禁配仍待独立证据。
- 旧赛季是实战日志回放，37.0 与未知版本为注入场景。主窗、悬浮层和 Windows 调试版已构建。

#### 拼装主体与组件的竞技场轮换

- Firestone 19.3.2 的 `assembleModeOf`（25496–25505）用模式选择观测统计，地下竞技场取构筑统计。实际候选还须过赛制过滤。游戏内入口 95597–95608 传入对局模式，主体与组件分别在 90259、90353–90357 调用 `filterCards`，2436–2454 对普通和地下竞技场都使用赛季轮换。HearthMate 原先只有修补走这条合法性判断，其余 12 张拼装牌在竞技场从狂野格式读取候选。
- 统一到现有按对局版本校验的竞技场候选入口。用 256589 卡库和 255790 对局版本复算 13 张来源、11 种职业，地下竞技场移除 994 条主体和 3451 条组件条目，共涉及 120 个不同卡号。逐卡用 Firestone 原始赛制过滤函数实算，这 4445 条全部被拒。过滤后重新计算观测占比，104 条当季候选达到显示阈值。法师的拉夏由 10 个主体、14 个组件收窄到 5 个主体、8 个组件，剔除烬根毁灭者与讲故事的始祖龟等不在当季的牌。
- 用旧版 250339 地下竞技场和未知版 256590 普通竞技场的元数据注入场景核对。两种情况均收起无法确认轮换的主体和组件候选，修补的固定超负荷运转仍可见。普通竞技场当季的观测数据已通过赛季合法性过滤，这批输入没有需要移除的候选。02:46:42 Windows 调试版已构建并启动，当前赛季的真实拼装选择、重连和两端同屏仍待实机验收。

### 地下竞技场的第二组发现与魔网地图

- 同一份 250339 地下竞技场日志还在第 4415–4418 行公开第二次钩手拖曳。两次分别来自实体 5 与 22，HearthMate 均按实际选项显示。执行 Firestone 521641–521658 与 2432–2470 的原函数时，19.3.2 内置 37.0 轮换在两批中各漏两张。按暴雪 36.4 公告的六组系列，用同版 250339 的 35,807 张卡重新运行原函数，返回炸药工程师、火炮长、时空艇长和环形山实验体四张，与此前用 256589 复算的卡号相同，两批真实选项全部命中。当前运行时在旧赛季仍使用该局已公开的选项，服务端的逐牌禁配和完整历史池接入待补。两批证据已按来源实体登记在 345 条逐卡表。[暴雪 36.4 赛季说明](https://hearthstone.blizzard.com/en-us/news/24293283/364-patch-notes) [250339 卡库](https://api.hearthstonejson.com/v1/250339/enUS/cards.json)

### 竞技场重连保留赛制与版本

- 11 月 1 日标准天梯第 697658 行开始重连，直到第 701315 行才重新打印版本，后续三行依次补发模式、赛制和场景。旧版收到其中一条时会用部分字段替换整份元数据。离场后或从断点恢复时，元数据也没有从同局快照继承。
- 同局重连现在恢复已知模式、赛制、版本和场景。逐行补发的 `DebugPrintGame` 只更新其中明确出现的字段。新开局清空旧局元数据。新增断点字段向后兼容。定向集成检查验证 250339 地下竞技场的模式、赛制和版本写入断点，并能读取缺少该字段的旧断点。
- 用 9 月 10 日地下竞技场开局和上述实际重连头组合复现。注入当季版本和普通、地下两种模式，旧版在客户端内重连的单字段更新后将钩手拖曳从 23 张扩大至狂野的 73 张。新版在客户端内、离场和断点三种恢复中均保留原有 23 张，逐个卡号等于 Firestone 当季基线。250339 的三条恢复路径均保持旧版次的完整候选未知。另用原始标准日志保留了重连前的标准赛制，三组新对局均未继承竞技场模式。
- 17:25 的 Windows 调试版已构建。当前竞技场实盘重连与游戏窗口同屏仍待验收。
- 对手越狱构造师 `JAIL_123` 使魔网地图 `MEND_505` 施放两次。第一次的生成特效在第 9799–9802 行公布三个按位排列的目标 134、135、136，第 9782、9788、9794 行分别确认创建者为实体 122。第二次在第 10066–10069 行只给三个 0，当时手牌已经满。Firestone 529923–529930 的 `guessCardId` 按生成顺序返回 `MEND_500`、`MEND_502`、`MEND_504`。HearthMate 采用同一固定牌序，以同一施法块的目标槽位、控制方和公开创建者绑定到手牌实体。空位不会新建标记或改写第一次的三张牌。点已使用行可以打开三张固定产物的卡图。
- 第 10710、10870 行随后公开实体 136 为 `MEND_504`、134 为 `MEND_500`，均与两端的入手推断相同。135 没有在这段实战公开身份，按已证实的生成槽位及 Firestone 原函数确定为 `MEND_502`。固定槽位只适用于 `MEND_505`，魔力行者复用同一特效时按其单张亡语登记。本次用真实地下竞技场日志核对了入手、满手重施、后续公开及已使用候选。05:03 已构建 Windows 调试版。普通竞技场的实盘来源、只剩一两个手牌空位和游戏同屏仍待核对。 [魔力行者原局回放](#魔力行者的单张亡语魔网)

### 拾荒清道夫和随心口袋的剩余法力

- 同局拾荒清道夫 `TLC_461` 在第 3095 行有 3 点资源，第 3367 行扣去 1 点，第 3543 行确认生成手牌实体 95，第 3608 行揭示为 2 费法术违禁魔杖 `JAIL_312`。Firestone 527351–527407 的已使用行和隐藏手牌读取来源的 `manaLeftWhenPlayed`，没有记录时回退到当前法力。HearthMate 现在按同方结算实体、付款观测和公开创建者保留生成时剩余法力。旧地下赛季的完整池未知，回放中实体 95 在揭示前显示拾荒清道夫与 2 费，完整候选保持未知。
- 同一段实战回放切换赛制及卡库版本后，手牌候选与已使用行逐卡相同。标准 76 个卡号，狂野 343，普通及地下竞技场基线各 70，均为 2 费。直接运行 Firestone 两处原函数后，四种模式按卡名全部一致。狂野的 Firestone 结果保留同名版本，共 370 个卡号。注入当前法力变化时，旧候选维持 2 费。注入错误创建者时，隐藏手牌上的费用和候选都收起。删除原付款观测后，两处均没有候选或费用推测。
- `YOP_029` 的卡文同样按剩余法力发现并入手，接入同一路径。用来源卡号替换做了狂野回放，仍按 2 费查询。消耗全部法力的 `CATA_EVENT_400`、`OG_101`、`EDR_520` 分别是召唤或施放，`JAIL_986` 是按上限随机获得，继续走各自规则。11 月 1 日归档标准对局实体 99 虽然印着 `TLC_461`，第 595260–595261 行确认拼装，第 597731 行附近的拼装输出生成 `TLC_249`，因此拒绝把印刷发现池套给该实体。05:12 已构建 Windows 调试版。`YOP_029` 原始实盘、普通竞技场当局轮换、非零费用的我方手牌预览及同屏待验收。这两个新增的对手入口在原 345 条之外。

### 越狱构造师的双次施放与揭示

- Firestone 516360–516376 的生成与推测均为可发现的 5 费及以上法术，读取当前职业。旧地下竞技场原始日志第 7712–7715 行只公开来源和三张未知选项。第 7786–7796 行确认实体 122 入手，来源与附魔特效都指向越狱构造师实体 65。HearthMate 按相同 `PLAY` 序号、同方结算和公开创建者绑定，实体 122 仍隐藏时显示法术类型、来源及「生死逃亡」附魔。未确认旧赛季轮换时保持完整池未知。拼装来源保留其自身效果判断。
- 第 9717 行公布实体 122 是魔网地图，9732–9733 行给出两个创建者标签，第 9756–9764 行公布附魔 `JAIL_123e` 挂在实体 122 上。第 9773、10058 行是两次施放。生产解析器在 10360 行先发带身份的 `HAND→PLAY`，再发揭示。新版在离手清理前将公开法术记到当次越狱构造师的已使用行，点击可看「揭示的法术」魔网地图。来源或身份发生变化时不把它记作原产物。
- 用同一段回放注入四种赛制和当前卡库时，手牌与已使用行的完整候选相同。Firestone 原函数与 HearthMate 按卡名四种基线均一致，标准 14、狂野 54、普通和地下竞技场各 13。Firestone 狂野含同名版本，共 58 个卡号。注入拼装标记后，手牌不套用印刷法术池和附魔。这是原 345 条之外的入口。05:24 已构建 Windows 调试版，当前赛季实盘及游戏同屏仍待验收。

## 竞技场选秀统计的卡牌版本

- Firestone 101967、103603–103608 对轮次评分和三选一统计用 `getRootCardId` 查同组身份。用本机两份选秀与对局统计、Firestone 卡库的 `counterpartCards` 和 HearthMate 的 37.0 七系列核对，确认有五组卡因为新核心卡号变化而丢失统计。迅猛龙先锋 `CORE_EDR_004_2026` 对应 `CORE_EDR_004`，黑市摊贩 `CORE_WON_096` 对应 `LOE_023`，铁炉堡传送门 `CORE_WON_337` 对应 `KAR_091`，盛气凌人 `CORE_WON_350` 对应 `CFM_940`，蹩脚海盗 `CORE_WON_351` 对应 `CFM_325`。同组相关版本在 256589 的卡文、类型、职业、费用、身材与稀有度均已核对。
- 竞技场统计查表和选秀样本合并共用版本键。独立统计行优先，缺行时回查已核实同组版本。选秀与对局统计先保留精确行，再处理版本键，避免较早出现的旧版行覆盖新版自己的样本。普通、地下竞技场各用原有统计表。五组版本只用于竞技场统计，发现规则和牌面身份仍按各自卡号处理。
- 使用 11 月 10 日缓存重跑生产选秀评分。两种模式的五张牌修正前均无胜率样本，修正后均有同组的入组胜率、样本数和选取率，并保留选项真实卡号。迅猛龙先锋在普通竞技场为 14,789 个入组样本、5,355 次出现，地下竞技场为 159,179 个入组样本、67,025 次出现。另用定向用例确认同时有两版样本时精确行优先。这里使用本机已有统计和注入选项，实际选秀窗口仍待验收。

### 只有选秀样本的卡牌

- Firestone 19.3.2 的合并入口见 100059–100108。对局文件缺失时它仍显示选秀数据。两份文件同时存在时由对局行驱动合并，遗漏只有选秀记录的卡。HearthMate 现在在两种情况下都保留选取率和出现次数。已有同组版本提供相同统计时沿用版本查表。选秀计数按职业分表的实际样本显示，三选一仍能使用原先可查的全职业胜率。只有选秀记录的卡没有胜率、胜率差或推荐。
- 用 11 月 12 日本机缓存的四个切片经生产解析与三选一评分核对。普通竞技场牧师多保留 1 张，鱼人领军出现 82 次、选取 0 次。地下竞技场全职业多保留 42 张，其中迪斯科战槌出现 2 次、选取 1 次。另两个切片没有这种遗漏。模拟对局文件完全缺失时，四个切片分别保留 1,073、304、1,118、304 张有选秀分母的牌。现有解析金标逐字段一致。这些样本说明统计端点记录了出现情况，赛季合法名单仍需独立查证。
- 11 月 13 日 01:50:11 Windows 调试版已构建并启动，竞技场页正常打开。实际三选一里的显示仍待核验。

### 选牌确认后关闭上一组选项

- Firestone `ArenaDraftTracker` 101102–101198 记录已离开的选项签名，并通过牌表增长、候选队列和轮次识别确认选牌。HearthMate 原先在 `DRAFT` 场景漏读时继续回放最后一组内存选项，选牌日志确认后仍然如此。旧内存帧再次发来同一组时也会重画，进入地下重抽时还可能带进上一阶段的选项。
- 选牌落入当前轮次且命中上一组选项，或英雄正式确认且在候选里时，结束对应选项的展示。候选完全相同的重复帧和空帧都被挡住，读到不同选项后正常显示。进入地下重抽会清空上阶段选项，同一组尚未确认时继续容忍短暂漏读。已开始计算的旧帧也不能跨越选牌或阶段变化回写。
- 使用 `draft-basic` 日志夹具配合注入内存帧复现，确认前的空帧照常显示火球术、水元素、奥术飞弹。火球术确认后的空帧和重复帧均清空，下一组三张立即可见，重抽开始时也清空上一组。

### 竞技场传说礼包的评分和悬停

- Firestone 19.3.2 的 `main.js:307453` 按已打开礼包的卡号顺序查找子卡。直接执行该映射，输入 B、A、B 时输出 B、A、B，跳过同卡号的父卡。307455–307475 将游戏窗口内的悬停和移开事件传给选秀高亮服务。307551 用弹层里是否有卡决定显示。
- HearthMate 原先把子卡送进独立列表，画在游戏上的评分格只选父卡。现在从当帧打开的礼包取卡，按弹层顺序匹配子卡评分。同一子卡占两个位置时两格都显示。礼包关闭后恢复父卡。只有胜率或评分时，格子显示有数据的指标，胜率注明抽到或入组口径。礼包与评分未能按卡号对齐时不显示错位的评分。
- 独立选秀面板现在也接收炉石窗口的悬停卡号。打开礼包时只匹配当前可见子卡，关闭后匹配当前三个候选。两种悬停入口复用已选牌的协同、弃牌和条件关联。14 项选秀投影用例通过。在本地 Chromium 加载构建后的独立竞技场窗并注入五帧：悬停父卡显示协同；打开礼包后原父卡不亮；悬停子卡出现弃牌提示；移开后清除；关闭礼包后旧子卡不亮。仍需当前版本真机捕获打开礼包、悬停和关闭的连续帧，并与 Firestone 同屏核对。

### 竞技场迟到的选牌确认与旧候选帧

- Firestone 101153–101166 和 101472–101485 保留已经离开的候选组。下一组到达后仍挡住一次旧组重发，看到第二个不同新组后允许再次出现。直接执行解包中的 `ArenaDraftTracker` 确认了这段时序。其 101643–101645 用有序面卡号作比较，因此三张重排会被识别为新组，面卡相同而礼包子卡有变化则被忽略。
- HearthMate 比较面卡和礼包子卡的集合，界面继续按当前实际顺序显示。收到新组后，迟到的上一组选牌按上一组处理，即使两组都含同一张牌。旧组重发保留当前候选。礼包补齐时更新当前组，同一组晚到的无子卡帧保留已显示的礼包。面卡相同、子卡实际不同可更新。两组确实连续完全相同且侧车无选秀序号时，仍按 Firestone 的窗口处理，待有能区分两个选秀步骤的证据。
- 使用 `draft-basic` 选牌日志与注入的内存帧，在普通选秀及地下重抽各复现一遍。旧版在两组都有火球术时会被迟到的上一组确认清空，随后又把上一组的重排帧显示出来。修正后两处保持新组，选中新组寒冰箭后正常清空，下一组到达仍拒绝一次旧帧，经过两组后接受真实重复。礼包子卡漏读和换组均通过定向对照。已构建 Windows 调试版，当前赛季真实侧车帧和同屏仍待验收。

### 竞技场英雄技能三选一

- Firestone 101810–101845 将英雄、英雄技能和普通选牌作为独立步骤。319084–319118 用按技能合并的职业数据画技能选项，100243–100251 另有按英雄职业和技能精确取行的入口。HearthMate 原先在侧车和候选清洗两处丢弃 `HERO_*bp`，舞台也没有对应的三选一分支。
- 侧车只在明确的选秀候选字段接受三个英雄技能。混入普通卡、附带礼包或只在通用字段扫描中命中的技能仍被过滤。独立选秀列表和游戏内三选一均标出技能阶段。统计取当前模式、已选英雄职业和确切技能 ID 对应的样本。缺样本的技能照常显示名称。全部三个技能各有至少 100 场才标出胜率最高者，沿用已有选牌推荐门槛。
- 普通和地下竞技场的本机云缓存原始表分别有 24 和 73 行。注入战士的三个技能候选，普通模式的全副武装、生命分流和次级治疗术分别为 7351/12935、5/11、缺样本，地下模式分别为 103787/186491、5/11、5/13。逐项与缓存的原始计数对上，两个场景均未给出推荐。旧格式的英雄技能选择日志也未写入普通选牌或覆盖英雄。
- 已用构造的 Mono 候选列表验证字段限制，并用 Chromium 核对已装配的三选一舞台和离线状态。Firestone 19.3.2 的双职业开关在 69793 关闭。本机日志还未捕获当前版本的英雄技能选择帧，技能选择确认的持久化、后续双职业选牌与留牌，以及真机显示仍待核对。

### 奥秘排除的武器与实际伤害

- 折价篓 `MIS_105` 的 256589 卡文列随从、法术和武器。Firestone 71941–71986 检查打出武器以及装备事件，手牌上限固定取 10。HearthMate 原先漏掉武器。现在根据同一武器实体的手牌打出记录，在 PLAY 封口且未被反制后才据此排除。场上奥秘锁定、手牌已满或上限未知时保留候选。上限取公开玩家标签 `MAXHANDSIZE`（亦接受 28）。装备由技能或其他牌生成的武器是否能触发折价篓，仍需该奥秘在场的实际对局证据。
- 11 月 10 日标准日志第 5571、5587 行记录弑君者 `TIME_875t1` 实体 77 进入 PLAY。该日志只证明武器事件形态。在折价篓的构造场景中，10 上限下 9 张可排除、10 张满手保留，12 上限下 10 张可排除、12 张满手保留。未观察到上限、PLAY 尚未完成及武器被反制均保留。源码回归见 `crates/hm-core/tests/secrets_counters.rs`。
- Firestone 71347–71414 从伤害事件取当前敌方英雄。按 256589 卡文，以眼还眼 `EX1_132` 和闪避 `LOOT_214` 都需要英雄受到伤害。HearthMate 从宣告攻击改为消费对手当前英雄的正数 `Meta=DAMAGE`，包含护甲吸收，法术等来源也可检验。定向场景覆盖了仅宣告攻击、我方英雄受伤、对手随从受伤、零伤害及全由护甲吸收。仍需核对对手同时有多个奥秘的真机结算顺序。

| Firestone 触发入口 | HearthMate 已确认入口与待核项 |
|---|---|
| 71078 法术结算后 | 压感陷阱 `ULD_152` / `CORE_ULD_152` 只在已封口、未反制的施法后排除。打出事件到达和根结算封口时均需确认施法方同一在场随从仍可作为目标。唯一随从濒死、离场、休眠，同实体离场重进或只有后到召唤时保留候选。详见下文回放。 |
| 71136 攻击 | 已分攻击英雄、随从、攻击方类型和目标圣盾。误导按公开的第三个合法角色判断。攻击改向后保留按原目标推导的候选，伤害归给实际防御者。已用市长和神秘恐魔的真实改向回放，同一攻击触发多个奥秘及同屏待验。 |
| 71296 打出本回合入手的牌 | 艾泽里特矿脉 `WW_422` 以同一实体入手回合和调度标记判断。待验回手、变形、重连后的同回合入手。 |
| 71347 伤害 | 以眼还眼和闪避改用正数英雄伤害。清算继续要求我方随从造成至少 3 点伤害且伤害来源存活。待验多目标与非攻击随从伤害。 |
| 71417 奥秘方随从死亡 | 已有死亡、场上空位和亡语门槛。复仇 `FP1_020` 核对同次结算的存活目标。失时往生 `TIME_620` 核对该在场实体自己的出牌和下一回合的死亡。两个奥秘都在根动作封口时落排除。 |
| 71483 英雄技能 | 毒镖陷阱要求同一英雄技能的 `POWER` 封口、玩家使用次数加一、根 `PLAY` 完成。免费和替换技能已有真实日志。奥秘实际响应、断线重连和同屏待验。 |
| 71516 打出随从 | 已过滤休眠入场。`CFM_026` 需奥秘方手里确有随从，隐藏手牌类型无法确认时维持手动。待验战吼改变场地容量。 |
| 71614 回合第几次抽牌 | 偷梁换柱 `YOP_017` 按公开抽牌数从 1 到 2 及根结算结束判定。待验奥秘实际替换、满手抽牌、重连和同屏。 |
| 71651 回合第几次出牌 | `GIL_577`、`GIL_903`、`BAR_550`、`MAW_010`、`MAW_010t` 按每回合公开出牌序号核对成功次数。武器、地标和英雄牌可计入，反制、英雄技能与自动施放不计。历史中断时保留候选。 |
| 71705 花光法力 | 双面生意 `REV_825` 已接实际支付和响应边界。正常出牌、英雄技能的 PLAY 支付均走同一条判断。特殊效果耗费与多个奥秘同根结算仍待真机对照。 |
| 71742 使用法术 | 已接施法与指向随从两种入口，等待 PLAY 封口。待验改写法术、重定向与反制后仍可能触发的个别奥秘。 |
| 71824 动作方回合结束 | 已接回合交接和额外回合。暗藏深意 `JAM_003` 从 `MAIN_END` 确认零法力，在回合交接后判断。满场、结算中对手奥秘响应或场面变化时保留候选。 |
| 71888 奥秘方回合开始 | 已区分对手真正开始回合与我方额外回合。待验双方各自额外回合、开始时满场和重连。 |
| 71941 武器 | 折价篓已接打出并完成结算的武器。技能或其他牌产生的装备以及当前版本同屏尚待验收。 |

11 月 12 日 06:55 已构建 Windows 调试版。两项奥秘定向回归均通过。Windows 窗口清单发现炉石与主工作树的 HearthMate，Firestone 尚未运行。读取炉石窗口的应用授权超时，未取得本批的游戏窗口画面。

### 压感陷阱的施法后目标

- 256589 两版卡文都是在对手施放法术后消灭随机敌方随从。执行 Firestone 71078–71123 的原函数，空场、休眠和反制均保留候选。唯一随从仍列在场上但已受致命伤害时，原函数仍排除两版压感陷阱。11 月 11 日原始日志中，冰冷异常实体 108 在第 6389 行移到墓地，生产解析器因此先发出挂起的手牌打出事件。相同 PLAY 的根块直到第 6591 行才结束，其间还有重复施法和召唤。原跟踪器在第 6389 行保存可排除的候选，第 6591 行没有重新检查目标。
- 在这一真实施法段注入压感陷阱与场面变化。修复前，施法事件后唯一随从濒死仍会错误排除。修复后，六个场景中只有已确认随从仍在同一次在场期间且存活的场景排除。濒死、消灭、休眠、同实体离场重进和只有后到召唤都保留。用同一套候选 UI 数据核对两个版本共用的 `ULD_152` 规则。原始对局未打出该奥秘，只有后到召唤时的真实触发时机和新版同屏仍待核对。

### 误导的合法改向目标

- 256589 卡库中，误导 `EX1_533`（含 `VAN_EX1_533`）改向另一个角色。Firestone 71265–71271 先从双方英雄和场上实体去掉攻击者、原目标，再判断是否为空。HearthMate 旧版以攻击方是否为随从代替这一步，英雄攻击时即使有可改向的随从也会保留误导。新版按攻击宣告时的公开实体检查，允许双方角色，排除地标、休眠、免疫、濒死和带不可攻击标签的角色。仍等待根结算完成才排除。
- 11 月 10 日第 5687 行确认为双方英雄互攻，第 5724 行结束。用这段日志注入一个对手暗奥秘及不同场面，九种场景中仅有合格第三个角色的三种排除误导。第 308807 行的真实触发来自 11 月 5 日标准对局的秘法误导 `JAIL_315`，该牌把攻击随从变成绵羊，随从攻击另一随从也能触发。两张牌各走自己的规则。现有对局日志没有经典误导自身的实际改向记录，免疫与不可攻击标签的实机边界及同屏仍待验。

### 攻击改向与实际防御者

- Firestone 56065–56113 在 `DEFENDING=1` 时读取实际防御者，71136–71290 按攻击事件判断奥秘。HearthMate 从攻击宣告保存候选推断，实际防御者经 `PROPOSED_DEFENDER`（37）或同一攻击块的 `DEFENDING`（36）改写时，作废该次宣告对应的推断。伤害继续按实际防御者和攻击者入账。独立攻击各自保存目标，父结算和同根奥秘响应仍控制提交时机。
- 原始日志找到七条不同于宣告目标的正数防御者标签。11 月 1 日第 712580 行原目标为诺格弗格市长实体 267，第 712590 行改到英雄实体 76，第 712616 行英雄受攻击者实体 340 的 3 点伤害。11 月 2 日第 658394 行内嵌攻击原指向英雄实体 56，第 658397 行改到神秘恐魔实体 106，第 658413 行由实体 231 对其造成 3 点伤害。
- 在原始日志注入一个暗奥秘。市长样本改向后保留诱饵调包，去掉两种改向标签的对照会按原随从目标排除它。命名和数字标签、只保留 `DEFENDING` 及整批和逐行投递均保留实际伤害归属。原局改向真实发生，奥秘候选验证用注入场面。改向前后两个奥秘先后真实触发、改向后候选的现场同屏仍待验。

### 毒镖陷阱与英雄技能结算

- Firestone 64961–64991 在 `EffectIndex=0` 的英雄技能 `POWER` 结束时报告使用，71483–71512 随即检查毒镖陷阱。HearthMate 原先收到累计次数上涨就检查。11 月 10 日月亮的祝福由实体 102 发起，12444 行开始技能效果，12623 行结束，12626 行公开累计次数，12634 行才结束根 `PLAY`。现在要求同方同实体的技能效果和次数相符，根块封口后才排除。仅有快照计数时仍更新累计显示。
- 生产解析器在十份标准和狂野的原始日志中识别了 367 次使用，匹配全部真实的正数计数变更。另有四条正数来自重置块和三条来自开局或重连定义，不作为技能使用。11 月 1 日第 516054 行稳固射击实体 69 的费用变为 0，516134–516167 行完整使用仍命中。以月亮的祝福的原始日志注入奥秘，六个定向场景核对正常结算、数字 394、只有计数、缺计数、根块未关闭和同根已有响应。当前没有毒镖陷阱本身响应的日志，也未验收对局中的候选同屏。

### 偷梁换柱的第二张抽牌

- 256589 卡文指定对手本回合抽到的第二张牌。Firestone 66098–66111 读取 `NUM_CARDS_DRAWN_THIS_TURN`，71614–71639 允许第二张及之后排除。HearthMate 在有结算块的日志中使用同一公开标签（也接受数字 399），只认当前玩家从 1 到 2 的变化。只检查当时在场的奥秘。根结算结束前保留候选，同根出现对手奥秘响应时维持候选。重连未完整观察到的回合、重置块和调度不据此排除。仅有移区且没有结算块的旧输入仍可按第二次同方牌库入手判断。
- 11 月 11 日第 6335–6344 行以揭示定义把奥拉基尔实体 64 从牌库移进手牌，第 6382 行公开计数 2，第 6591 行结束根块。六个定向场景使用此段原始施法。名称与数字标签、以及移除移区行的对照都只在封口后排除。只有第 3 张、第二张之后才入场的奥秘和同根已有响应均保留。11 月 2 日第 28540–28585 行还确认，抽到即施放的时空撕裂和补抽分别把游戏计数推进到 1 和 2。
- 历史地下竞技场第 10757 行新增回合 11 的第二张抽牌事件。使用同一解析器去除抽牌计数行后，其他事件逐条一致。事件金标只增补这条记录，完整快照仍有早先的延迟手牌移区和调度状态差异。原始对局未出现偷梁换柱，满手、替换为香蕉和当前版本同屏待验。

### 奥秘排除的实际支付与结束回合

- 双面生意 `REV_825` 在 Firestone 71705–71739 由 `RESOURCES_UPDATED` 的剩余法力触发。HearthMate 读取顶层 PLAY 开始时的可用法力，随后要求同一玩家的 `NUM_RESOURCES_SPENT_THIS_GAME` 正增量与该动作花光的法力相符，并同时观察到剩余为零。临时水晶计入可用法力，单独清空水晶或调高已用水晶不记作付费。待同次结算封口，再排除未响应的候选。反制、支付取消与未封口保持候选。
- 暗藏深意 `JAM_003` 在 Firestone 71824–71884 用下一回合开始代理上一回合结束，并读取法力余额。HearthMate 在 `STEP=MAIN_END` 记录实际剩余为零及当时可排除的奥秘实体，等到交接才落账。对手满场或奥秘锁定时保留。期间有对手奥秘响应、场位变化或结束回合一方的法力变化时作废。两张仍可手动标记。
- 11 月 11 日第 2084、2220 行是同一回合两次实际花光法力，中间用幸运币恢复了法力。第 2384 行为零法力结束，第 2410 行才交接。11 月 10 日第 8927–8929 行记录临时法力与普通法力共同支付，累计消耗最后更新。历史地下竞技场第 1839 行记录支付，第 2106 行记录零法力结束，第 2133 行交接。
- 生产解析器重放六份本机标准和狂野日志及历史地下竞技场日志，观察到 931 次支付耗尽和 914 次零法力结束。930 个支付动作正常封口，一个被作废。回放中没有公开这两张奥秘，满场、临时水晶、未封口和反制行为用定向场景核对。规则矩阵和三份受影响的真实事件快照只更新已核实的新增事件和规则项，保留现场同屏和多奥秘验收。

### 本回合第三次成功打出

- Firestone 71651–71703 使用 `NUM_CARDS_PLAYED_THIS_TURN` 减去已经反制的牌和本次反制。判定涉及捕鼠陷阱的原版与核心版、隐秘的智慧、迅疾救兵、否决动议和强化否决动议。HearthMate 原先从随从和法术入口读取尝试打出次数。此次改为将游戏公开的序号与同一张手牌的顶层 PLAY 绑定，封口时扣除该实体的反制，支持第 3 次及之后的成功出牌。缺序号、结算未完成或重连后只有半个回合时保留候选。
- 11 月 9 日狂野日志第 26032 和 26253 行分别把出牌尝试数加到 1、2，第 26123 和 26302 行在对应反制块对各自牌实体标记 `CANT_PLAY=1`。第 26456 行显示第 3 次尝试，实际是该回合第 1 次成功。生产解析器重放命中这三次动作。
- 捕鼠陷阱和迅疾救兵需要召唤位，隐秘的智慧需要手牌有空位，使用实际手牌上限。若出牌时有空位但同一结算结束时已经占满，则保留相应候选。否决动议两版无召唤位或手牌门槛。定向场景覆盖武器、地标、英雄牌、先反制后成功，以及第三次成功的动作结算中填满对手场地。
- 六份本机日志和一份历史地下竞技场日志共读取 2,483 次公开出牌计数，其中 2,476 次正常封口、3 次反制、4 次结算不全。连续可核对的第 3 次成功包含 213 张随从、150 张法术、4 把武器、2 个地标。英雄牌的定向场景通过。11 月 2 日两次灭世者死亡之翼英雄牌打出时，对手均在块内投降，日志先到 `STATE=COMPLETE`，再在第 466549 和 515244 行关闭 PLAY。解析器在终局放弃这两次未完成的奥秘判断。战棋原始日志没有进入该入口。多奥秘同根结算及游戏窗口同屏仍待验收。

### 奥秘响应按最外层结算归属

- Firestone 71145–71164 在攻击事件计算可排除候选，随后 `SECRET_TRIGGERED` 分支保留了按奥秘先后顺序回推的注释，实际直接返回状态。71759–71776 的施法检查使用具体反制来源和被反制实体。HearthMate 原先把攻击事件当作新动作，即使该攻击在出牌块内。整批解析提前封口时，嵌套攻击可能提交同一次出牌的排除，后续奥秘响应已经无法撤销。
- 攻击、伤害、出牌、实际耗尽法力及区移动推导出的抽牌和死亡现在保留解析器的最外层块。只有该块结束、没有观察到该根内的对手奥秘响应，才提交排除。后续独立根块的响应不会取消前一个已完成动作的证据。奥秘锁定在封口时重查，重连和中止的块保留未知。攻击与伤害的根块数据只在进程内流转，地下竞技场的 1,189 条持久化事件与原快照逐条一致。
- 用标准、狂野及历史地下竞技场的 10 份原始日志核对了 27 条奥秘响应。两处当时对手已有两个奥秘位，11 月 1 日第 180605 行冰甲、11 月 5 日第 308807 行秘法误导均在各自攻击块响应，另一奥秘位保留原候选。现有日志没有同一根块连续响应两个奥秘的样本。分批与整批的定向场景覆盖出牌内嵌套攻击和伤害、晚到的同根响应、单奥秘在封口前保留，以及不同根的独立响应。

### 同名生成的日志证据

- 生产解析器重读六份本机 `Power.log`，找到 434 个可同时确认共用规则创建者与结果身份的入手、入库或入场实体。唯一同名记录在 11 月 11 日日志第 71678–71704 行。实体 283 的 `CREATOR=10` 与 `HAS_BEEN_REBORN=1` 说明女巫的学徒 `CORE_GIL_531` 是以 1 点生命复生，牌面的随机萨满法术战吼仍只列法术。这批日志没有提供可裁定普通随机同名生成的样本。

### 幸运币皮肤与手牌变形

- Firestone 80931–80951 用公开 `COIN_CARD` 或卡库 `isCoin` 识别皮肤。11 月 4 日对局第 244597、250332 行揭示的 `DFT_ALEX_COIN1` 是阿莱克丝塔萨主题的普通幸运币。对照 CardDefs 256589 的 69 个 `COIN_CARD=1` 身份，排除附魔 `GAME_005e` 和单独跟踪的三张艾雅币后，这张是既有普通币卡号规则唯一遗漏的皮肤。补入精确卡号，保留具体皮肤卡图。
- Firestone 515204–515216 把尤格-萨隆的崛起 `BE_009t3` 归为手牌变形，保留已知原费用，隐藏牌只公开法术类型。11 月 10 日实战日志中，永恒宝箱生成的实体 192 原为玉莲幸运币。古神主谋尤格-萨隆实体 8 先公开身份，后在第 21487–21494 行执行第三选项，并把这张仍在手中的牌标记为该结算的目标及公开来源。第 22020 行才揭示赤红汲取 `TIME_612`，第 22052 行公开已变形一次。此前 HearthMate 会撤掉币图，但未展示法术类型和变形来源。现在要求来源身份、第三选项、同方手牌和同一结算的 `DISPLAYED_CREATOR` 同时吻合，显示未知法术与技能来源，保留原本已知的费用。手牌没有可靠旧费用时不列具体候选。
- 使用生产解析器复现实体 192 从币到未知法术，再将两帧送到已装配的 Chromium 悬浮层。侧栏与牌背标记均从同一张币刷新为未知法术，提示带技能名。已构建 Windows 调试版，真机同屏待验收。
- 六份日志的揭示差集还核对了狗仔队实体 123、窃贼工具实体 141、似曾相识实体 97。前两张的揭示定义指向候选里的米尔雷斯，晶化镜甲龙 `DINO_407`、清理污染 `YOG_502`，揭示身份分别为 `MAW_101`、`YOG_502t`。实体 97 被艾雅变为 `JAIL_504t`，日志记录它已变形三次，并在揭示时列出 `TRANSFORMED_FROM_CARD=126088`（殒命暗影 `CORE_RLK_567`）。这个字段不能单独证明似曾相识最初复制的是殒命暗影。

### 月亮的祝福与生成时的法力

- 月亮的祝福 `EDR_449p` 选择能打出的牧师随从或法术，按灌注层数减费，生成的牌为临时牌。Firestone 515978–516012 的候选用剩余法力减去英雄技能费用再加灌注。它的隐藏手牌查询读取查询时刻的状态。HearthMate 先前有技能本身的动态规则，但未把技能和新生成的对手手牌绑在一起。
- 从同一实体的技能打出与效果块取来源，只有该新入手实体的公开 `DISPLAYED_CREATOR` 与来源实体一致才显示。在对手付款后的入手事件记录可用法力和当时灌注，候选印刷费用上限是二者之和。技能已扣费，计算时只扣一次。保留已知的零费技能。日志从真实开局连续读到时，尚未出现的临时水晶取开局初值 0。缺付费证据或关键资源值时只保留能确认的信息。之后花费法力或再灌注不改这张已生成的牌。
- 六份日志找到 34 张先隐藏、后从手牌离开时揭示的牌，均来自标准牧师。修正前 34 张都没有技能来源或候选，修正后 34 张均显示来源、减费和候选，揭示结果全部包含。将同一时点的法力与灌注交给 Firestone 的实际 `guessInfo` 和卡库筛选，34 组同名集合一致。18 张在后续资源变化时仍可查询，18 组均保持原候选。例如 11 月 2 日第 155411 行的实体 125，付款后余 2 费、灌注 1，印刷费用上限为 3，后续实际打出永时火焰箭 `END_025`。
- 本批是共用 345 条之外的英雄技能动态入口。尚无狂野、竞技场、零费改费和断线后的实战样本。

### 临时牌角标和协同

- Firestone 434159 将 `TEMPORARY` 定义为 3630，440926 用机制或引用标签找临时牌来源，并排除任务本体和洞穴专家。HearthMate 现在按实体跟踪手牌中的 3630 状态。对手暗牌的公开结算与创建者一致时可提前显示「临时」，游戏标签为 0 时撤销，牌离手或变形时清除旧状态。手牌角标说明到持有者的回合结束时弃掉。
- `temporary-hand-evidence.json` 回放了六个实际手牌实体。11 月 1 日和 2 日的实体 243、263、184、191 仍为暗牌时标记临时，随后到期进入墓地。11 月 5 日的暗牌实体 134 同样提前标记，之后作为熵能裂隙 `BE_220` 正常打出。11 月 1 日 11:38 那份日志中，我方致聋术 `JAM_022` 实体 65 在第 3616 行收到 3630，4311 行清除，离手后不再显示。
- 按 Firestone 92756–92759、94602–94603 接入逃离邪能地窟 `TLC_446`、两种邪能地窟裂隙 `TLC_446t` / `TLC_446t1` 和洞穴专家 `TLC_450`。实盘回放四个入口均以实体 65 为实际临时牌描边，离手后清除。能生成临时牌的来源用次级描边，牌库里的同类来源用于规划。256589 的卡号与 DBF 对照共核出 48 条临时牌引用，其中旧表遗漏注能后的暗影之门 `REV_938t`、两种永恒之井 `TIME_211t1` / `TIME_211t1t`、迷你甜蜜雪灵 `TOY_307t` 及月亮的祝福英雄技能 `EDR_449p`，已补入同版标签表。英雄技能不在手牌或牌库的协同范围。按 Firestone 排除任务本体和洞穴专家后，静态来源判定剩 46 个卡号。生产匹配器核对了四个入口对五条衍生标签的全部 20 个组合。
- 当前证据为归档实战日志的生产解析回放。五个来源的具名产物见逐卡表。当前窗口同屏、各来源的临时标签和断线重建仍待验收。[陨石的手牌角标与协同回归](#淹没的陨石在双方回合触发的亡语)

### 固定入手与奥妮克希亚、希奈丝特拉衍生

- Firestone 60059–60062、60364、60540–60541、60635–60636 对火羽精灵、能量仪式、烈火炙烤、永时火焰箭附魔直接给出固定卡号。HearthMate 将同次入手结算和同一实体的公开创建者对上后，显示烈焰元素 `UNG_809t1`、幼体风灵 `CATA_561t`、返回的烈火炙烤 `CATA_585` 或永时火焰箭 `END_025`。身份推定只用于当前手牌展示，真实揭示覆盖推定。炙烤的剩余伤害不从卡号推断。

### 私藏魔杖、死亡绽放和毒蛛噬咬

- Firestone 19.5.8 的这三个模块分别给出奥术飞弹 `EX1_277`、食肉植物 `BE_802t` 和毒蛛美餐 `JAIL_436t`。HearthMate 的生产回放原先无法为原局六张暗牌恢复这三种确定产物。现在只有同一次出牌的 POWER 内创建实体、且公开来源能对上时才显示确定牌名。真实揭示优先，旧牌抽入、创建者冲突与结算外生成均保留原有证据边界。 [固定产物规则](../crates/hm-core/src/card_id.rs) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)
- 11 月 1 日本机原始记录在第 193112–193129 行把实体 364、365、366 归到同一次私藏魔杖。实体 366 和 365 后于第 197172、197453 行分别揭示为奥术飞弹。死亡绽放第 144351–144362 行公开两个新实体和同一个来源。毒蛛噬咬第 448518–448523 行公开实体 182 的来源。使用 258741 中英文卡库逐局从原始日志开局回放，三组都在揭示前显示对应产物。

### 抢夺装备与抽到时施放

构建 255790 的标准原局 `bbd2e353` 中，抢夺装备实体 32 给同侧牌库加入五个夺得装备实体 209–213。第 17134–17251 行可核对五个实体、创建者和 `CASTS_WHEN_DRAWN=1`。实体 209、211 后于第 19108、24677 行触发抽到时施放。生产解析器读取了同一结算的游戏状态记录，确认五个副本和两次实际施放。 [原局与四模式回放](../target/coordination/overlay-removal/258741/scramble-for-gear/production.json)

原有抽到时施法账本现在按来源卡采用该来源的副本数，抢夺装备使用五张。原出牌的历史仍保留五个实体，后续实际施放根据原创建者和实体单列。255790 与 258741 的本体、衍生牌卡文和费用一致。用 258741 中英文卡库覆盖标准、狂野、普通竞技场、地下竞技场八组，分别确认五张历史产物和两张后续施放。两次受控触发分别用名称和数字标签。37.2 原局仍待补录。 [版本核对](../target/coordination/overlay-removal/258741/scramble-for-gear/version-receipt.json) · [定向回归](../target/coordination/overlay-removal/258741/scramble-for-gear/after.log)

### 育植林精生成的焕烂花苞

11 月 1 日标准原局的构建号为 255790。育植林精实体 227 的战吼在第 224869–224889 行创建焕烂花苞实体 273，游戏给出 3 费和 `TAG_SCRIPT_DATA_NUM_1=1`，并公开创建者。生产回放用 258741 双语卡库均认出该花苞，初始档位返回同样的 72 张一费法术。两个构建的本体和衍生牌卡文、费用、身材及分类一致。 [原局回放](../target/coordination/overlay-removal/258741/cultivating-sprite/production.json) · [版本核对](../target/coordination/overlay-removal/258741/cultivating-sprite/version-receipt.json)

对手侧沿用同次出牌的新生手牌规则。只有这次战吼确实创建该实体且公开创建者相符时，暗牌才显示焕烂花苞；创建者改指另一随从、普通抽牌和结算外入手仍按各自的证据处理。258741 卡库的八组四模式回放及手牌归属测试通过。37.2 原局和花苞升阶过程仍待补录。 [归属回归](../target/coordination/overlay-removal/258741/cultivating-sprite/after.log)

### 紧急手术与孤守晶塔的原始召唤

两局标准原局的构建号均为 255790。紧急手术实体 32 的通灵护士 221–224 逐一保留 3/1，入场记录在第 355122、355149、355177、355205 行。孤守晶塔实体 41 首次召唤的实体 128 为 6/6（第 9510–9525 行），再次召唤的实体 157 为 10/10（第 15707 行，任务清单副本见第 15820 行）。旧详情把孤守晶塔产物回填为印刷 1/1。修正后，每份记录以该实体入场时的数值为准，地标再次激活时另建记录。 [修复前基线](../target/coordination/overlay-removal/258741/fixed-summons/baseline.json) · [双语生产回放](../target/coordination/overlay-removal/258741/fixed-summons/stats-production.json)

已核对来源、产物和关联附魔的卡文、费用、身材、赛制相关牌面字段在 255790 与 258741 一致。37.2 卡库双语回放覆盖标准、狂野、普通和地下竞技场。召唤详情保留同名实体的独立卡图，单项缺失显示问号，两项缺失显示「召唤身材未知」。当前与较早的牌库施放结果也显示召唤时身材。已用本地无头 Chromium 核对中文 1440×900、英文 520×680 下的身材和提示，并由 Gemini 4 Carbon (High) 通过终审。37.2 原局的直接结算仍待补录。 [版本核对](../target/coordination/overlay-removal/258741/fixed-summons/version-receipt.json) · [渲染记录](../target/coordination/overlay-removal/258741/fixed-summons/rendered-overlay.json) · [审阅记录](../target/coordination/overlay-removal/258741/fixed-summons/carbon-receipt.json)

### 污染厨房的基础费用与英雄攻击

污染厨房 `JAIL_200` 在 36.6.3 把两张召唤随从的基础档位从 3 费降为 2 费。258741 中英文卡面及 CardDefs 数字标签 `2` 均核准 2 费基准，法术本身仍为 5 费。Firestone 19.5.8 已以 2 费加英雄攻击次数并封顶 10 费，同一函数也会遍历双方的同名牌。HearthMate 只使用查询方的完整攻击记录和对应手牌实体报告的费用。同一实体的数字、文本脚本标签共用一份状态。更早构建或有缺口的对局依实际标签。 [暴雪 36.6.3 公告](https://hearthstone.blizzard.com/en-us/news/24303864/3663-patch-notes) · [258741 CardDefs](../target/coordination/overlay-removal/258741/CardDefs.xml)

258741 四模式中英文共核对 56 个观察点。无脚本标签时，本方从 0 次到 3 次攻击的候选由 2 费变为 5 费，11 次攻击仍列 10 费。对手无攻击时保持 2 费，同名另一实体报告 8 费或 6 费只改变该实体的候选。旧版费用、已用牌和实际召唤继续按原有证据读取。37.2 同次实际召唤待补。 [修前结果](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/before.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/after.json)

### 五张脚本费用牌的实体与档位

258741 的客户端 CardDefs 确认虚空灵魂 `JAIL_732`、焕烂花苞 `MEND_100t`、混乱触须 `YOG_514`、充能召唤 `SW_035` 和翡翠传送门 `EDR_445pt3` 的数字标签 `2` 均为 `TAG_SCRIPT_DATA_NUM_1`，初始候选档为 1 费。运行时用同一实体实际收到的值筛选。费用标签缺失、为零或无效时保留未知，同名牌和另一侧的数值均不影响该查询。翡翠传送门允许查询同侧在牌库中已确认身份的实体，离开牌库或手牌后关闭当前预览。 [客户端 CardDefs](../target/coordination/overlay-removal/258741/CardDefs.xml) · [HearthSim 标签定义](https://github.com/HearthSim/python-hearthstone/blob/master/hearthstone/enums.py#L7) · [暴雪传送门卡文](https://hearthstone.blizzard.com/en-gb/cards/114070/)

217964 普通竞技场原始日志里，传送门实体 100、115 在牌库的最后公开档位分别为 3、5，抽到后实际召唤 3 费 `EDR_571` 和 5 费 `GDB_860`。移到暂存区时同一标签重置为 2、3。190416 普通竞技场的混乱触须由实体 143、144、144 分别施放 1 费 `ULD_160`、2 费 `CORE_AT_053`、3 费 `YOG_301`，192896 普通竞技场另有 1 费 `AV_324`。255790 标准原局的焕烂花苞实体 273 刚入手读到 1 费档，尚无逐回合升级记录。 [传送门原始日志](../target/firestone-public-game-logs/wrathguard.log) · [190416 触须原局](https://hsreplay.net/replay/V4TmNXa2XdwrpxvkupLFuL) · [192896 触须原局](https://hsreplay.net/replay/m6Uvj8Fj2oszj8BCpr77ti) · [花苞原局回放](../target/coordination/overlay-removal/258741/cultivating-sprite/production.json)

同一套受控输入在 258741 双语卡库覆盖标准、狂野、普通和地下竞技场。五张手牌及传送门已知牌库共 48 组，修前均因数字别名或牌库入口缺失而未通过，修后均通过。两种语言返回相同卡号，原有文本标签查询的卡号保持一致。37.2 五张的完整实际结算仍待原件，虚空灵魂与充能召唤也缺精确的历史原始结算。 [修前](../target/codex-firestone-continuation/actual-evidence/dec3-script-cost-sources/before.json) · [修后](../target/codex-firestone-continuation/actual-evidence/dec3-script-cost-sources/after.json) · [版本和原件定位](../target/codex-firestone-continuation/actual-evidence/dec3-script-cost-sources/source-receipt.json)

提取 Firestone 19.5.8 的五张卡候选函数，以相同的 2 费、3 费档对照法师与萨满在四种模式的输出。80 组中 54 组逐卡号一致，余下 26 组按牌名合并后一致。`hm-core` 与 `hm-golden` 共 1,703 项通过、5 项原标记忽略，严格 Clippy 通过。 [逐组差集](../target/codex-firestone-continuation/actual-evidence/dec3-script-cost-sources/firestone-comparison.json) · [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-script-cost-sources/core-golden.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-script-cost-sources/clippy.log)

### 充能召唤的过载档位和巨型候选

`SW_035` 在 258741 仍为 3 费萨满自然法术，随从档位初始为 1，按本局打出的过载牌数升级。前置条件是查询该侧同一实体报告的脚本数值。2023 年幻变「新时代」试玩原片 11:40 可见充能召唤，12:15 的三个 8 费选项是托加斯特管理员 `MAW_030`、风领主奥拉基尔及瘟血狂战士 `RLK_551`，12:20 风领主已召唤。暴雪的赛季系列说明将该风领主限定在核心系列，推定为 `CORE_NEW1_010`。瘟血狂战士在 258741 为 7 费。原片没有客户端构建号或完整过载日志。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/64356-charged-call/) · [幻变原片 11:40](https://www.youtube.com/watch?v=nl9m1B2prmo&t=700s) · [暴雪 26.6 幻变试玩与系列说明](https://hearthstone.blizzard.com/en-gb/news/23968054/introducing-hearthstone-s-new-mode-twist)

截至北京时间 05:05:43 的构筑发现表标 256589，在充能召唤的 894 局汇总下记录 10 费猎潮者耐普图隆 `TID_712` 出选 22 次、实选 18 次。另一份同构建出选汇总还记有 8 费厄祖玛特 `TID_711`。同一时点附近的竞技场汇总有 1,615 局，未记录巨型选项。构筑汇总缺逐局模式、过载计数和入场日志。256589 与 258741 中英文双语的来源与两张产物卡面、费用、机制和脚本标签一致。 [发现汇总](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5) · [两表回执](../target/codex-firestone-continuation/actual-evidence/dec3-charged-call-372/discover-aggregates-receipt.json) · [两构建卡表](../target/codex-firestone-continuation/actual-evidence/dec3-charged-call-372/card-build-comparison.json)

只为 `SW_035` 移除巨型排除，并在直接上场的金标守卫登记这一项。258741 四模式、萨满和法师各查 1／4／7／8／9／10 费档，中英文各 48 组所得卡号一致。修前到修后有 8 组补回合计 10 次巨型候选，按牌名与 Firestone 19.5.8 一致的组数由 32 增至 40，余 8 组均为 Q25 的 `BE_014` 或 `ETC_080` 差异。受控狂野回放中，8 费风领主与 10 费耐普图隆均归入各自同次施法的召唤详情，修前修后相同。37.2 还需逐局过载、完整选项与召唤同次可见的实盘。两份 2022 年玩家分享的 HSReplay 原件接口返回 403，保留为材料线索。 [候选差集](../target/codex-firestone-continuation/actual-evidence/dec3-charged-call-372/candidate-diff.json) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-charged-call-372/production-after.json) · [历史原件线索](https://www.reddit.com/r/hearthstone/comments/s51ibo/charged_call_vs_stormwind_questline/)

### 首席法师安东尼达斯的火焰回合与高亮

首席法师安东尼达斯 `SW_113` 在 256589、258741 均为 8 费 6/6 法师随从，卡文要求最近三个己方回合每回合都施放过火焰法术，随机对敌人施放三个火球术。Firestone 19.5.8 将 `TURN` 折算为 `ceil(TURN / 2)`，检查同侧前三个回合各有一条火焰记录。原函数复跑五个输入，只有三个历史回合都有火焰时成立，本回合补第三次、同回合重复、对方填空三种均不成立。自身在对手回合自动施放、额外回合及日志缺口仍待官方原件。 [两构建双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-antonidas-372/version-carddefs.json) · [Firestone 原函数回执](../target/codex-firestone-continuation/actual-evidence/dec3-antonidas-372/firestone-window.json)

223542 训练原局在传说邀请函 `REV_951t` 的三个候选里公开了实体 166。重新核对选择块后，实际选择的是 `RLK_538` 实体 165，`SW_113` 在第 7984 行由暂存进墓。2021 年狂野原片的 11:05–11:20 可见两段安东尼达斯战吼动画与终局，间隔抽帧不足以逐个核对火球及前置施法。21.2 修过法伤，21.3 修过潜行目标和打到己方英雄的问题。37.2 的窗口和单次火球实数继续待同局原始施法记录。 [223542 转换日志](../target/codex-firestone-continuation/actual-evidence/dec3-antonidas-372/223542-antonidas-choice.power.log#L7974) · [历史狂野原片](https://www.youtube.com/watch?v=5niIlruYgW8&t=665s) · [暴雪 21.2 公告](https://hearthstone.blizzard.com/en-us/news/23712592/21-2-patch-notes) · [暴雪 21.3 公告](https://news.blizzard.com/en-us/article/23724327/21-3-patch-notes)

补入现有卡牌详情的同侧手牌与已知牌库高亮。目标为火焰法术及已有标签证明能提供火焰法术的牌，地下城被动、墓地与另一侧实体不参与。使用 258741 双语卡表驱动生产解析和详情，各语言在四模式、双方和五类施法历史共 40 组，确认火球术关联、标记目标、同回合重复及反制归属。高亮定向回归先失败后通过，`d63_highlights` 全组 79 项通过。游戏的就绪状态和火球数量仍等待上述实盘证据。 [双语核心回放](../target/codex-firestone-continuation/actual-evidence/dec3-antonidas-372/core-after.json) · [高亮回归](../target/codex-firestone-continuation/actual-evidence/dec3-antonidas-372/highlights-after.log)

### 发现时刻的可用法力

发现时刻 `TOY_700t` 在 258741 为 0 费。候选为付完这张牌后能负担的德鲁伊法术、德鲁伊随从或中立随从。有明确创建者的对手暗牌使用该次结算剩余法力作为费用上限。4 费上限仍含 0 到 4 费，回合法力变化不改写这次发现，暗牌身份和实际费用等待公开。 [暴雪卡面素材](https://blizzard.gamespress.com/Hearthstone-Whizbangs-Workshop---Press-Kit) · [258741 双语卡表](../target/coordination/overlay-removal/258741/CardDefs.xml)

中英文四模式共核对 72 个观察点。包括临时法力、施法费提高、恰好付完与付不起，以及对手暗牌晚公开。定向回归另核对对手实付 2 费后剩 5 费，实际支付记录缺失时保留未知。两种竞技场和标准的受控输入用于验证各自候选与同次归属。37.2 的实际三选一与实选仍待原件。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/after.json) · [定向回归](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/r12.log)

联合回归覆盖污染厨房、发现时刻及同步会话修复的慌乱的造假者。核心与金标共 1,701 项通过，5 项沿用原忽略标记，严格 Clippy 通过。 [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/core-golden.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/core-golden-clippy.log)

### 鲁莽试验的临时与持续法伤

鲁莽试验 `BOT_254` 的 258741 卡面写明召唤两个随机 2 费随从，费用随法伤提高。127581 普通竞技场原局第 2881 行记录星界密使给玩家 1 临时法伤 +2。第 2944–2989 行，鲁莽试验实体 95 实际召出了两张 2 费随从，疯狂投弹者 `CORE_EX1_082` 实体 113 和伏兵 `AV_238` 实体 114。第 3002 行临时法伤回到 0。暴雪 22.6 公告明确修复了鲁莽试验漏算临时法伤的问题。两份中英文生产回放仍保留此旧局实际的两个 2 费产物。 [鲁莽试验卡面](https://hearthstone.blizzard.com/en-us/cards/48803/) · [暴雪 22.6 公告](https://hearthstone.blizzard.com/en-us/news/23765275/22-6-patch-notes) · [原始回放](../target/firestone-public-game-logs/public-choices/czxpgPot42sn7hJixZay39.xml)

258741 候选按施法方当前的通用持续法伤与临时法伤，在基础 2 费上相加。玩家标签 `291`、`2258` 和对应文字写法共用同一读数。四种模式中英文双方共通过 48 个候选观察点，验证了无加成、临时 +2、生效后清零、其他学派标签及另一方的状态。重连后根据重新收到的玩家标签恢复候选。存在临时加成而版本分界不可确认时，费用档保留未知。已用牌详情沿用各次实际召唤。37.2 的临时法伤具名实盘待补。 [标签编号](https://raw.githubusercontent.com/HearthSim/python-hearthstone/master/hearthstone/enums.py) · [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-unexpected-results/before.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-unexpected-results/after.json) · [定向回归](../crates/hm-core/tests/r12_rule_data.rs)

Q8 对照的 HDT 代码继承固定 2 费候选，只记录两次抽样。现版费用扩展有卡文和 22.6 公告依据。 [HDT 卡牌实现](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/Cards/Mage/UnexpectedResults.cs#L7) · [固定池实现](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/2698623dc0e91491671a614ae176f9db68831aa7/Hearthstone%20Deck%20Tracker/Hearthstone/RelatedCardsSystem/Cards/Pools/Cost2MinionPool.cs#L11)

核心与金标测试共 1,698 项通过，5 项沿用原忽略标记。严格 Clippy 通过。 [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-unexpected-results/core-golden.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-unexpected-results/core-golden-clippy.log)

### 慌乱的造假者的实付与临时法术

`JAIL_986`（DBF 126937）在 258741 的中英文卡表均为 2 费 2/2，并写明战吼生成一张临时可用法术。Firestone 19.5.8 的手牌预览用当前法力减来源实体当前费用，对手暗牌用同次生成时的剩余法力。HearthMate 原先按前一项算手牌预览，识别暗牌的来源和临时标签后仍没有对手候选。现在复用已确认的同次支付和入手归属，以当次余量为法术费用上限。后续法力变化不重算该实体，冲突的创建者会撤下候选，支付或余量缺证时只显示已知事实。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/126937-frantic-forger/) · [Firestone 回调](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js) · [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-forger-372/forger-before.json)

258741 双语标准受控回放覆盖双方和两种改费，7 点可用法力实付 1 或 3 后，上限分别为 6 或 4，对应 393 或 339 张标准法术。对手身份仍暗时按该实体出候选，揭示后保留精确卡号和临时状态，离手后移除该行。数字 `3630` 与 `TEMPORARY` 都经生产解析。定向回归另外核对实付后余量为 0、缺少支付标签和同名其他实体的创建者冲突。7 月玩家帖仅描述生成了一张当时无法使用的法术，未公开精确卡号和构建。37.2 实盘仍需同次实付、余法力、具名法术及临时状态。 [双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-forger-372/forger-after-payment.json) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs) · [7 月原帖](https://www.reddit.com/r/hearthstone/comments/1uqyrmc/literally_unplayable/)

两份旧视频的作者套牌码经生产解码，分别确认 7 月标准萨满和 10 月狂野术士各带两张 `JAIL_986`。狂野原片在 20:10–20:40 有与造假者卡图相符的手牌及场面，公开分镜未能对上同次实付、具名法术和数值构建。另核 10,825 条 Firestone 公开构筑牌表记录，主牌和备牌都未找到该卡。牌表汇总未提供逐局实付或产物。 [标准萨满原片](https://www.youtube.com/watch?v=d5kC5iOcu8A) · [狂野术士原片](https://www.youtube.com/watch?v=tI7UdLCe4w4&t=1210s) · [牌表解码与时码回执](../target/codex-firestone-continuation/actual-evidence/dec3-forger-372/observations.json)

同一对手的四组候选在打出前后按精确卡号一致。核心与金标共享全量 1,701 项通过、5 项沿用原忽略标记，严格 Clippy 通过。 [逐卡双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-forger-372/forger-final.json) · [全量测试](../target/codex-firestone-continuation/actual-evidence/dec3-scullery-moment/core-golden.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-forger-372/clippy.log)

### 饮品侍者的亡语和三杯饮品

饮品侍者 `VAC_461` 的亡语随机获得一张饮品。258741 中英文卡表和 Firestone 19.5.8 的关联表都列出银樽海韵 `VAC_520`、神圣佳酿 `VAC_916`、夜影花茶 `VAC_404`、麦芽岩浆 `VAC_323`、腱力金杯 `VAC_338` 和「健康」饮品 `VAC_951` 六张三杯形态。与 226021 相比，麦芽岩浆的伤害目标已由敌方随从改为所有敌人，其他五张饮品及来源的受查牌面字段一致。候选按 258741 显示当前牌文。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/109334-drink-server/) · [35.0 公告](https://hs.blizzard.cn/news/24267727/index.html) · [双语卡表比对](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/versioned-faces.json)

226021 标准休闲原局第 7548–7565 行记录了对手实体 155 的亡语，并公开生成实为 1 费的神圣佳酿实体 186。修前手牌能显示创建者，已用牌详情缺少候选和该次产物。加上固定候选后，候选详情列出六种三杯饮品，该次亡语只归属实体 186。后续实体 198 和 200 分别由上一杯生成，创建者是 186 和 198，按各次施放独立记录。 [原始回放](../target/firestone-public-game-logs/dec1-grunty-actual.log) · [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/native-before.json) · [修后双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/native-after.json)

258741 中英文四种模式共 16 个双方候选查询通过，回放覆盖暗牌的创建者确认、身份迟揭示、冲突或缺失的绑定和后续剩余杯数。首次全量测试发现规则夹具缺少五个引用条目。按 258741 英文卡表补齐后，核心与金标共 1,697 项通过，5 项沿用原忽略标记，严格 Clippy 通过。37.2 同次具名原局待补。 [四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/four-mode.json) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs) · [首次测试](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/core-golden-before-fixture.log) · [补齐后全量结果](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/core-golden.log) · [严格 Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/core-golden-clippy.log)

### 恐怖收割的休眠与唤醒标签

- 255790 标准天梯原始回放中，对手施放恐怖收割 `EDR_840` 实体 78，创建 5/5 的蛇魔之种 `EDR_840t2` 实体 174。XML 第 8182 行以 `1518=1` 进入休眠。第 13394 行同一实体改为 `1518=0`，第 13403、13405 行恢复嘲讽 `190=1` 和吸血 `685=1`。255790 与 258741 中英文卡表的本体和三种种子，费用、身材、卡文和机制标签均一致。 [原始 XML](../target/firestone-public-game-logs/public-choices/fk4YcueRDxZHWLZzSuQxrt.xml) · [版本和原件哈希](../target/codex-firestone-continuation/actual-evidence/dec2-dreadseeds/version-comparison.json)
- 修正前，同一原局的生产回放遗漏休眠标记。日志入口现在将三个数字标签和对应的文本标签存为同一状态。休眠时读回休眠标记，唤醒后读回嘲讽和吸血。召唤历史按实体保留一条 5/5，并归到原来的恐怖收割。 [标签编号](https://github.com/HearthSim/python-hearthstone/blob/master/hearthstone/enums.py) · [修前状态](../target/codex-firestone-continuation/actual-evidence/dec2-dreadseeds/before-original.json) · [修后回放](../target/codex-firestone-continuation/actual-evidence/dec2-dreadseeds/production-258741.json)
- 用 258741 双语卡库在标准、狂野、普通及地下竞技场通过 48 个受控场景，覆盖三种种子和双方召唤。验证数字与文本更新混用时取最后一次实测状态。三个固定产物卡号与 Firestone 19.5.8 一致。37.2 原局的具名召唤和唤醒仍待补录。 [四模式回放](../target/codex-firestone-continuation/actual-evidence/dec2-dreadseeds/production-258741.json) · [固定产物卡号](../target/codex-firestone-continuation/actual-evidence/dec2-dreadseeds/fixed-outcomes.json) · [定向回归](../crates/hm-core/tests/dynamic_related.rs)

#### 恐魂腐蚀者的战吼与亡语

231191 地下竞技场原局中，恐魂腐蚀者 `EDR_841` 实体 38 的战吼和亡语各召唤一只 4/4 的犬魔之种 `EDR_840t`，实体分别为 94、108。258741 中英文回放逐实体读回这两次召唤，切换到对手视角后，已用牌详情分别读取战吼和后续亡语的产物。双语四模式双方共 48 个受控场景覆盖三种种子，全部通过。37.2 同次具名原局待补。 [原始回放](../target/firestone-public-game-logs/hologram-7027cc.log) · [双语原局回放](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/native-after.json) · [四模式回执](../target/codex-firestone-continuation/actual-evidence/dec3-fixed-deathrattles/four-mode.json)

### 构筑和竞技场的数字战斗标签

原始回放同时包含数字标签和文本标签。`238087` 地下竞技场原件里的正义保护者 `CORE_ICC_038` 实体 48 带数字 `194=1`，随后同一实体用 `194=0` 记录失去圣盾。以 258741 卡库回放，修前数字记录漏掉了圣盾。解析器现将编号和名称写入同一状态，支持圣盾、潜行、冰冻、沉默、复生等 19 个已核对的映射。定向回归覆盖每个编号，包含两个方向的数字和文本更新。 [原始 XML](../target/firestone-public-game-logs/public-choices/Q2dxFZCRWG6Jy7XRw82Z2m.xml) · [标签编号](https://github.com/HearthSim/python-hearthstone/blob/master/hearthstone/enums.py) · [解析器映射](../crates/hm-core/src/log/power/tags.rs) · [定向回归](../crates/hm-core/tests/deck_model_fixes.rs)

用 258741 中英文卡库回放九份对局原件，保留各自的构建和赛制。每份分别以原始数字标签和同义文本标签运行，比较相同位置的 `BoardVM` 和公开事件字段。下表按每种语言计数，中英文结果一致。 [原件构建、时间与哈希](../target/codex-firestone-continuation/actual-evidence/dec2-numeric-board/inputs.json) · [修前比较](../target/codex-firestone-continuation/actual-evidence/dec2-numeric-board/before.json) · [修后比较](../target/codex-firestone-continuation/actual-evidence/dec2-numeric-board/after.json)

| 赛制 | 原局构建 | 原局数 | 棋盘观察点 | 修前有差异 | 修后有差异 |
| --- | --- | ---: | ---: | ---: | ---: |
| 标准 | 255790 | 3 | 6,198 | 4,329 | 0 |
| 狂野 | 244584、250339 | 2 | 9,738 | 6,510 | 0 |
| 普通竞技场 | 221908、223542 | 2 | 4,449 | 3,777 | 0 |
| 地下竞技场 | 223542、238087 | 2 | 2,856 | 2,270 | 0 |

修后所有公开事件逐条一致。九份原件用于核对标签含义和棋盘状态，赛季候选、选秀及单卡的 37.2 实际结算继续以上述对应条目验收。 [逐模式计数](../target/codex-firestone-continuation/actual-evidence/dec2-numeric-board/comparison-summary.json)

37.2 修复了复制失去圣盾的随从时为副本重新赋予圣盾的问题。用 258741 双语卡库重建无面操纵者与吵吵机器人的两侧共 16 组四模式结算。来源的圣盾已明确消失时，副本缺失该标签或收到 `194=0` 均只保留嘲讽。另一侧同卡号且保持圣盾的实体不受影响，另一次复制明确收到 `194=1` 时正常显示圣盾。现有后台按实体和日志标签处理。37.2 原始对局仍待补录。 [暴雪 37.2 修复说明](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [双语受控生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-arena-hero-cards/shield-copy-production.json)

### 紫罗兰惩戒者的抉择嘲讽

暴雪 37.2 公告确认修复了紫罗兰惩戒者从抉择随从窃取嘲讽的行为。258741 双语 CardDefs 中，`JAIL_101`（DBF 124003）是 3 费 4/3 中立随从。战吼指定一个敌方随从，每窃取一个额外效果就获得 +1/+1。卡表为这项增益登记了附魔 `JAIL_101e`。 [官方补丁](https://hearthstone.blizzard.com/en-us/news/24316976/) · [官方牌面](https://hearthstone.blizzard.com/en-us/cards/124003-violet-punisher/) · [构建和双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/carddefs-258741.json)

258741 的标准、狂野、普通和地下竞技场共通过 256 组双语受控 Power.log 回放。战争古树 `EX1_178` 覆盖由抉择授予嘲讽，圣光抚愈者 `EDR_257` 覆盖印有嘲讽并由抉择获得吸血。双方视角的 `TAUNT` 和 `190`、`LIFESTEAL` 和 `685` 读回相同棋盘。一个额外效果使惩戒者从 4/3 到 5/4，两个使它到 6/5，目标沿用已记录的攻击、最大生命和受伤值。分别省略目标清除标签、惩戒者取得标签或攻血增量时，生产入口保留各实体已观察到的状态。`deck_model_fixes` 45 项通过。 [回放摘要](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/controlled-receipt.json) · [逐步棋盘回包](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/controlled-production.json) · [核心测试](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/deck-model-test.log)

7 月 26 日发布的历史录像在 0:20 至 0:35 展示凶暴猿猴和裂地触须可被窃取嘲讽，银背族长仍保有嘲讽。0:50 至 1:00 展示雷象坐骑与剑龙骑术授予的嘲讽结算不同。另一份历史分享元数据是 246003 地下竞技场，报告涉及剑龙骑术，原始 XML 返回 HTTP `403`。本机与公开归档的 507 份输入均未命中 `JAIL_101` 或其附魔。37.2 实盘仍需同一战吼的抉择目标、双方嘲讽标签和攻血。 [历史同场对照](https://www.youtube.com/watch?v=VP-ROI-MAsg&t=20s) · [附魔对照](https://www.youtube.com/watch?v=VP-ROI-MAsg&t=50s) · [地下场玩家原帖](https://us.forums.blizzard.com/en/hearthstone/t/violet-punisher-failed-to-remove-taunt-granted-by-spikeridge/163293) · [分享元数据](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/historical-replay-metadata.json) · [原件状态](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/historical-original-receipt.json) · [日志扫描](../target/codex-firestone-continuation/actual-evidence/dec3-violet-punisher/original-scan.json)

### 魂狱破坏者的嘲讽版本

暴雪在 36.2.2 给魂狱破坏者 `JAIL_734`（DBF 126664）加上嘲讽。对照中英文卡库，249896 的卡文和机制均有嘲讽。254477、256589 的卡文省略了嘲讽，机制字段仍有 `TAUNT`。258741 中两者均无嘲讽，四个快照的费用和身材都是 3 费 2/2。12 月 1 日的玩家报告观察到了实战变化，暴雪在 37.2 已知问题首帖确认嘲讽丢失并表示正在调查。 [36.2.2 公告](https://hearthstone.blizzard.com/en-gb/news/24293284) · [37.2 官方已知问题](https://us.forums.blizzard.com/en/hearthstone/t/372-highlights-known-issues/153567) · [玩家报告](https://us.forums.blizzard.com/en/hearthstone/t/hellraiser-incorrectly-lost-taunt-in-patch-372/168856) · [四构建双语回执](../target/codex-firestone-continuation/actual-evidence/dec3-hellraiser/hsjson-version-comparison.json)

258741 的八组双语生产查询确认，标准和狂野的通用 3 费随从池包含魂狱破坏者，两种竞技场本季池均不包含。四种模式都不把它列进嘲讽随从候选。本次沿用生产卡库，无需单卡覆盖。 [双语候选回执](../target/codex-firestone-continuation/actual-evidence/dec3-maruutt-deck/production-query.json)

### 蒸汽清洁器的牌库销毁与同名高亮

37.2 公告修复了移动端长动画可能跳过下一回合的问题。`255790` 与 `258741` 的双语原版 `REV_946` 和核心 `CORE_REV_946` 都写明销毁双方牌库里的非起始牌，费用和身材一致。旧对局回放可核对移区和回合交接。移动端长动画仍需用 37.2 实盘核对。 [官方 37.2 说明](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [双语卡面对照](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner/versioned-faces.json)

从 72 份提及这两个印次的独立公开 XML 中定位了八次标准战吼。保留原局构建号并用 258741 双语生产入口复跑，每种语言均读回 57 张销毁牌的实体、卡号和控制方。`255790` 核心版的结算令对手牌库从 26 张降到 11 张。`190416` 原版的一次战吼使两边分别从 10 张降到 9 张、36 张降到 22 张。八局均读回随后回合，销毁牌按牌库移除记账。 [原件标识与哈希](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner/raw-expectations.json) · [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner/production-before.json)

一张暗牌离开牌库时若才揭示身份，原账本会误扣仍在牌库里的同名明牌。现在普通离库、迟揭示和抽牌补记都复用离库前的逐实体来源，先扣该实体原来的未知桶。同时，临时离库的暗牌若在返回同一牌库时翻明，会把现有的未知张数转入明牌行。258741 中英文四种模式的 40 组生产回放验证了手牌、墓地、迟揭示、回库和随后清库，21 项账本测试通过。修后复跑八份历史原件，各实体的身份、销毁去向、前后张数和回合结果与修前回执完全一致。 [两条修前回归](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-ledger/before-both-tests.log) · [40 组生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-ledger/production-matrix.json) · [修后八局原件](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-ledger/production-original-after.json)

按 Q16 的显示口径，258741 的八组修前浏览器回放中，受影响清单能识别酸性沼泽软泥怪，高亮仍按卡号误亮同名起始牌。Gemini 4 Carbon (High) 确认将洗入汇总行设为独立目标。已公开的洗入牌也可按实体编号高亮。中英文四种模式各复跑结算前后两阶段，共 16 组 Chromium 验证通过，亮起的是洗入汇总行和对应已知实体。另在八次同页结算中确认受影响行移除后起始牌仍在。 [Q16 裁定](card-support-questions.md#q16-hdt-会高亮现有区块标题都不贴切的-6-张卡) · [八组修前复现](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner/browser-before.json) · [Carbon 方案回执](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-ledger/carbon-short-decision.json)

Gemini 4 Carbon (High) 通过本机 Antigravity ACP 审阅最终前端差异，确认 `addedDeck` 解码、同侧约束和通用牌库匹配。按审阅提醒复跑 16 组 Chromium 与 8 次同页结算，核对 56 行。每行仅带一项牌库类型标记，已知实体行带 `data-deck-known`，洗入汇总行带 `data-deck-gained`。 [Carbon 终审回执](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-ledger/carbon-frontend-review-receipt.json) · [行标记与渲染回执](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-ledger/scope-browser-carbon-row-markers.json)

#### 蒸汽清洁器公开原片及版本复核

- 雪妍在 11 月 27 日发布的桌面标准局中，5:27 从手牌打出 5 费 5/5 的蒸汽清洁器，法力从 10 降到 5。5:28 至 5:35 依次销毁 4 张对手牌库里的牌，5:36 同一次战吼的历史条目显示 4 个销毁标记。5:43 对手进入下一回合，法力为 10/10。5:51 对手实付 2 费，用先行打击对清洁器造成 3 点伤害。该片发布于 37.2 之前，具体构建号和销毁实体编号待证。 [实际打出](https://www.bilibili.com/video/BV1pp17znEFB/?t=327) · [战吼历史](https://www.bilibili.com/video/BV1pp17znEFB/?t=336) · [对手下一次出牌](https://www.bilibili.com/video/BV1pp17znEFB/?t=351) · [作者标注标准天梯](https://www.youtube.com/watch?v=925zeCJb8oA&t=327s)
- Christian 的 12 月 2 日桌面直播在 6:00 显示本期 37.2 活动奖励，2:17:20 的狂野对局可见帝国余孽。该直播的抽查区段仍缺清洁器的完整结算。当天发布的炸弹战剪辑通过对局画面、手牌、牌表和画面时钟匹配到 11 月 28 日的狂野原直播，实录早于 37.2。牌表把 `CORE_REV_946` 放在乐队备牌，剪辑 15:33 至 15:46 是 TNT 连续触发期间，清洁器仍在手。当前验收仍需同一段 37.2 移动端标准或狂野实录，能核对实际出牌、双方各自销毁的张数，以及长动画结束后对手能行动。 [37.2 活动画面](https://www.twitch.tv/videos/2946892269?t=6m) · [狂野局活动牌](https://www.twitch.tv/videos/2946892269?t=2h17m20s) · [炸弹战剪辑](https://www.youtube.com/watch?v=NZx-fN2zfiI&t=933s) · [原直播核对](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-372-public/observations.json) · [取证回执及时间点](../target/codex-firestone-continuation/actual-evidence/dec3-steamcleaner-372-public/observations.json)

### TNT 炸药与牌库最后一张牌

258741 的 `WW_372t`（DBF 102028）为 TNT 炸药，中英文均写抽到时施放，随机摧毁抽到方手牌、牌库和战场各一张，排除其他炸药。CardDefs 给 `CASTS_WHEN_DRAWN`（1077）置 1。29.2.2 将索格伦 `WW_372` 的三个炸药改为洗入对手牌库，由抽到方承受效果。36.0 修复手牌或战场同一实体可能重复被摧毁，37.2 修复牌库最后一张符合条件的牌有时未被摧毁。 [258741 双语卡表](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/carddefs-258741.json) · [29.2.2 改动](https://hearthstone.blizzard.com/en-gb/news/24087317/29-2-2-patch-notes/) · [36.0 改动](https://hearthstone.blizzard.com/en-us/news/24287396/36-0-patch-notes) · [37.2 改动](https://hearthstone.blizzard.com/en-us/news/24316976/)

208591 标准原始 XML 由实体 59 把六张炸药 161 至 166 洗入玩家 1 牌库。原件随即用 `HideEntity` 的数字区域 `2` 重新隐藏这六张牌。转换脚本曾把 `2` 原样写进 Power.log，产生六条虚假的 `DECK → 2` 离库。现已在转换时沿用区域映射，脚本输出和后续实体引用都保留 `DECK`，双语生产复跑六张均无离库。数字、文本及带注释的 24 个区域输入检查通过。223542 狂野原始 Power.log 则记录死亡轮盘 `TOY_529` 实体 76 把 152、153、154 三张炸药从玩家 2 牌库送进墓地，生产入口正常扣账。 [标准原局](https://hsreplay.net/replay/WUd2eXzfNzJ4yY5FeddbgJ) · [修前事件](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/historical-production-before-hide-normalization.json) · [修后双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/historical-production.json) · [区域编码检查](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/hide-zone-encoding-tests.json)

以真实抽到施放的日志形态构造 258741 双语四模式的 112 组回放。炸药从牌库进入 `SETASIDE` 后，手牌和战场分别按各自明确离开的实体更新。最后一张牌只在有离库记录时归零，区移动自带卡号时写入磨牌记录。隐藏离库立即更新张数，同一实体晚到的卡面补扣账本；牌库仅余另一张炸药或日志没有离库时，读回仍为一张。重复区域标签没有生成第二笔，疲劳按游戏事件确认。牌库模型及来源归属共 115 项定向测试通过。 [受控逐场输出](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/controlled-production.json) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/model-tests.log)

2024 年 5 月的玩家原片在约 0:30 展示抽到炸药后摧毁持有方的牌，约 0:40 对照历史手动施放分支。四个历史公开 HSReplay 链接的原始回包访问返回 `403`，另一个 Firestone 分享未返回元数据。37.2 实盘仍需同一触发下可定位的最后一张非炸药、离库动作及三处实际目标。 [历史玩家原片](https://www.youtube.com/watch?v=XNIuaujLHqU&t=25s) · [旧回放访问状态](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-last-card/alternate-replays.json)

#### TNT 连续自动施放的狂野原片

- Christian 的炸弹战剪辑于 12 月 2 日发布，实际对局来自 11 月 28 日狂野直播 `2943031440`。2:23:00 可见对手抽到并自动施放 6 费 `WW_372t`，此时对手牌库显示 6 张。2:23:14 牌库仅剩 1 张，2:23:16 抽到并展示最后一张 TNT 后变为 0。2:23:24 对手在补抽时受到 1 点疲劳，生命从 29 降至 28。该段确认补丁前的连续触发和最后一张 TNT 的实际抽出。 [11 月 28 日原直播](https://www.twitch.tv/videos/2943031440?t=2h23m14s) · [后发布的剪辑](https://www.youtube.com/watch?v=NZx-fN2zfiI&t=959s)
- 12 月 2 日发布的国服狂野对局在 8:24 可见战士打出乐队经理生成的索格伦 `WW_372`，8:48 起恶魔猎人在 15/15 法力时连续抽到并自动施放炸药，场上随从逐个消失。战吼后的连爆画面和手牌记录确认了克苏恩，帝国之眼 `BE_013`、虫蛀缠蟒 `BE_566`、枯须铸甲师 `LOOT_367` 离手。9:04 出现空牌库提示时仍公开显示 TNT，9:08 显示 3 点疲劳，9:10 使用陨烬之怒后法力为 14/15。克苏恩的四倍卡文可确认该局至少为 37.0.2，上传时间和回放界面不足以锁定原局构建。256589 至 258741 的英文卡面、费用与机制字段一致，最后一张非 TNT 的身份和同次离库仍需能确认 37.2 的原始日志或牌面。已有 112 组生产回放继续作为账本对照。 [索格伦实际战吼](https://www.bilibili.com/video/BV11p1kz4Ezz/?t=504) · [空牌库与后续疲劳](https://www.bilibili.com/video/BV11p1kz4Ezz/?t=544) · [37.0.2 卡文改动](https://hs.blizzard.cn/news/24307311/) · [版本和逐帧回执](../target/codex-firestone-continuation/actual-evidence/dec3-tnt-372-public/observations.json)

### 宝石囤积者的弃牌实体与返还减费

`CATA_897` 在 255790 与 258741 的英文卡文、费用和身材一致。现版双语卡文确认弃牌亡语返还且减一费。37.2 的官方修正针对返还牌的品质。11 月旧版标准原件中，宝石囤积者实体 `147` 弃掉 `11` 号灭世者死亡之翼。附魔 `CATA_897e3` 的 `ATTACHED` 和 `CREATOR` 均指向 `147`，`TAG_SCRIPT_DATA_NUM_1` 指向 `11`。其死亡后实际返还同卡号的新实体 `206`，同次 `GBL_003e` 附在 `206`，随后 `COST` 从 10 变为 9。该原件的品质记录为普通。37.2 金色或异画牌的返还品质继续等待可定位的现版原局。 [官方卡面](https://hearthstone.blizzard.com/en-us/cards/123660-gemstone-hoarder) · [37.2 修正](https://hearthstone.blizzard.com/en-us/news/24316976/) · [卡表对照](../target/codex-firestone-continuation/actual-evidence/dec3-gemstone-hoarder/version-and-frame-receipt.json)

对手返还牌只在公开附魔能指向可识别的弃牌，或该囤积者只有一种已知弃牌时填入身份。带其他创建者的入手及牌库抽牌保持自己的来源。减费按同一亡语来源、同侧和返还实体上的 `GBL_003e` 确认，之后读取到实际费用就使用该值。Firestone 19.5.8 的关联读取同样按宿主附魔的 `TAG_SCRIPT_DATA_NUM_1` 找弃牌实体。用 258741 中英文卡库复跑旧版原件，均读回第 22546 行的 9 费。四模式双语 8 组受控输入补足公开减费但没有最终 `COST` 的情况，15 项定向回归通过。 [原件与受控回执](../target/codex-firestone-continuation/actual-evidence/dec3-gemstone-hoarder/production.json) · [修前两处复现](../target/codex-firestone-continuation/actual-evidence/dec3-gemstone-hoarder/before.log) · [修后定向回归](../target/codex-firestone-continuation/actual-evidence/dec3-gemstone-hoarder/after.log)

### 地母塞拉赞恩与烈焰震击的派系次数

258741 中，地母塞拉赞恩 `BE_337` 是 6 费 5/5，战吼使每个派系的下一张法术施放两次。烈焰震击 `BE_302` 是 1 费火焰法术，对两个不同的敌人各造成 2 点伤害并过载 1。37.2 公告点名修复两者的交互。旧版塞拉赞恩 `DEEP_036` 是 7 费 7/5，其亡语令手牌和牌库中的元素身材翻倍。 [37.2 官方修正](https://hearthstone.blizzard.com/en-us/news/24316976/) · [地母塞拉赞恩](https://hearthstone.blizzard.com/en-us/cards/131010-therazane-the-earthmother/)

11 月 1 日的 37.0 档案用 258741 双语卡库复跑，读取对手七个 `BE_337e2` 派系次数，暗影附魔离场后读回六个。烈焰震击另外出现在该档案的另一局。258741 双语四模式、双方共 16 组受控回放，验证同次模拟双施放后仍等火焰附魔明确离场才扣除火焰，冰霜和另一方的火焰次数保持原值。现版实盘仍需同一次烈焰震击的两次实际结算。 [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-therazane/production-query.json)

- 11 月 26 日 `255790` 标准原局记录菲莱克 `FIR_959` 实体 93 自动施放烈焰震击实体 165。第 183758 行的 `EffectIndex=0` 中，来源标签 `LAST_AFFECTED_BY=165` 指向两次伤害。中英文生产回放均读回典狱官玛维 3→1、死亡骑士英雄 26→24。第 183813 行另有 `EffectIndex=1` 写入施法方过载 1。由此可区分普通一次施放里的伤害、过载和真实重复施放。自动施放未进入手牌已用计数。两版双语牌面的卡号、卡文、费用与派系无变化。 [两版卡面与实录校验](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/versions-and-native-evidence.json) · [双语生产回执](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/production.json)
- 258741 中英文、四种模式、双方跑 64 个受控场景。两轮明确的伤害标签依次把三个敌方目标的生命从 10／10／10 改为 8／8／10 和 8／6／8。全程只实付 1 费，结束时手牌已用与成功火焰法术均记一次。火焰附魔离场后只扣该施法方的该派系，冰霜及另一方火焰保留。未收到离场时保留火焰，反制时保持所有目标原生命和派系次数。现有生产追踪足以读回这些明确标签。 [受控回放与原始结算](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/production.json) · [复跑程序](../target/codex-firestone-continuation/hammer-replay/src/bin/therazane_flame_shock_372.rs) · [既有派系定向回归](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/hm-core-school-regression.log) · [金标派系回归](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/hm-golden-school-regression.log)
- 新核对的 kubu_gaming 归档在 2:53:50 显示 37.2 亚煞极活动。紧接的标准萨满对战士，2:55:15 塞拉赞恩还在牌库，2:57:10 已在手牌，2:57:40 对局结束。该段证实当期实盘入手，精确构建号与战吼仍待明确记录。现版同次烈焰震击的两轮伤害及过载效果待原局。 [当期活动](https://www.twitch.tv/videos/2946231779?t=2h53m50s) · [塞拉赞恩入手](https://www.twitch.tv/videos/2946231779?t=2h57m10s) · [标准牌表](https://www.hsguru.com/deck/43638370) · [证据帧索引](../target/codex-firestone-continuation/actual-evidence/dec3-normal-therazane/public-observations.json)

### 女巫的学徒印次与战吼入手

暴雪 37.2 公告修复了女巫的学徒有时添加两张萨满法术的问题。258741 双语 CardDefs 和卡库按卡名及精确卡号查得两个印次。两张都是 0 费、0/1、嘲讽野兽，战吼随机将一张萨满祭司法术置入己方手牌。 [37.2 补丁公告](https://hearthstone.blizzard.com/en-us/news/24316976/) · [核心官方卡面](https://hearthstone.blizzard.com/en-us/cards/130790-witchs-apprentice) · [双语卡表和标签](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/printings.json)

| 系列 | 精确卡号 | DBF ID | 258741 费用和触发 |
| --- | --- | --- | --- |
| 黑巫森林 | `GIL_531` | 46998 | 0 费、战吼，`BATTLECRY=1` |
| 核心 | `CORE_GIL_531` | 130790 | 0 费、战吼，`BATTLECRY=1` |
| 时光之穴 | 同名查询 0 条 | — | — |

23966 首发、34104 单人原局、183876 时光之穴时期和 223542 的原版均为 1 费战吼。237510 的核心预留印次已经是 0 费，原版当时仍为 1 费。256589 两张均为 0 费战吼，与 258741 一致。34104 原局中，原版实体 707 在第 155644 行战吼并生成终极巫毒 `TRL_082` 实体 710，实体 721 在第 158962 行战吼并生成冰霜震击 `CS2_037` 实体 725。第 159944 行实体 721 的亡语来自鱼人之魂 `DAL_710`，召唤鱼人斥候 `EX1_506a` 实体 737 到战场，当次手牌入手为零。 [甲虫年费用调整](https://bnetcmsus-a.akamaihd.net/cms/page_media/dp/DPFBD4AIU6P41770084120938.pdf) · [历史卡表](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/historical-sources.json) · [34104 双语牌面](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/original-34104-cardfaces.json) · [历史战吼](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/898ead708a304dd5cadfd516cd5b4ff89351bf61/HearthstoneReplayTests/TestData/bugs.txt#L155644) · [附加亡语](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/898ead708a304dd5cadfd516cd5b4ff89351bf61/HearthstoneReplayTests/TestData/bugs.txt#L159944)

Firestone 19.5.8 解包第 137782–137801 行的 `witchs-apprentice.ts` 同时注册两张牌，公开创建者，两侧回调都限定萨满祭司法术。两印次、四模式、11 职业、双方和双语共比较 352 组。无起始牌表的查询中，标准 35–36 张，普通和地下各 37 张，双方与 Firestone 逐卡号一致。狂野 HearthMate 为 174–177 张，Firestone 每组多 12 个卡号，均对应已有候选的同名重印。按名称、卡文、费用、法术派系及机制复核后，两边的狂野候选一致。可用印次以原局的精确卡号记录。 [逐组候选和同名对应](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/candidate-comparison.json)

中英文生产入口各复跑 34104 的两次原版战吼和 255790 的 34 次核心战吼，逐次读回来源实体、控制方和唯一的入手实体。其中核心有 32 次标准天梯、2 次标准休闲，11 月 26 日原局第 19258 行实体 47 生成凌空守望 `BE_778` 实体 104。两印次双语双方四模式共 32 组受控回放通过。每次实际入手只记一笔，重复区域或创建者标签不增加数量。对手暗牌保留来源，卡面公开后归到原战吼。同一实体回手后再次打出，前后两次即使生成同名法术，也各自保留该次结果。原有候选和创建者归属通过 133 项定向回归。37.2 服务器修复后的实际触发仍待同版实盘。 [历史触发清单](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/original-triggers.json) · [历史原局生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/originals-production.json) · [受控回放](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/controlled-production.json) · [定向回归](../target/codex-firestone-continuation/actual-evidence/dec3-witch-apprentice/targeted-tests.log)

### 星界坠雨的战场与空场条件

`BE_258`（DBF 129811）在 256589 与 258741 的双语卡文、费用和奥术派系均一致。它随机对敌方随从触发五次伤害。暴雪在 37.2 修复了无敌方随从时仍可打出的问题。这项可打出条件由对局客户端决定。 [37.2 官方修正](https://hearthstone.blizzard.com/en-us/news/24316976/)

用 258741 双语卡库复跑两份 37.0 日志，原件载明数据版 37002 和 37003。两局共四次打出，其中两次是对手在出牌时才揭示的暗牌。生产入口按实体各记一次。其中一次打出前对侧有四个随从，结算后全部离场，施法方的随从保留。另一局多次伤害后，对侧三个仍在场的随从各损失 4 点生命。四次均在敌方有随从时打出。37.2 空场不可打出的客户端实盘仍待录。 [双语棋盘与出牌回执](../target/codex-firestone-continuation/actual-evidence/dec3-astral-rain/production-replay-final.json)

### 美味变异鱼的双边手牌变形

两局 255790 狂野原局里，来源 43 让实体 149 和帆船舰长 151 分别进入双方手牌，来源 15 则产出实体 267 和话痨鹦鹉 269。生产解析器在第 217885、217891、354513、354519 行记录了双方的入手归属。游戏对每张实际入手的牌给出对应的 `DISPLAYED_CREATOR`。对手暗牌独立保留，明确露面后才写入真实卡面。以 37.2 构建号运行的受控回归验证了我方与对方施法的两个场景。创建者与入手结算相符的替换牌才显示这组候选。 [原局生产回放](../target/coordination/overlay-removal/258741/savory-delight/production.json) · [手牌归属回归](../crates/hm-core/tests/d64_creator_parent.rs)

候选为可用的海盗或带潜行的随从，覆盖全部职业。Firestone 19.5.8 的 `dynamicPool` 和 `guessInfo` 在 44 个职业与模式组合中返回相同卡号。HearthMate 中英文候选一致，按同名重印合并后 44 组均与 Firestone 一致，两局原局的暗牌各有 190 个候选。已逐项核对来源和具名产物在 255790 与 258741 的卡文、费用、身材、关键词和系列。37.2 狂野原局仍待补录。 [牌面](https://hearthstone.blizzard.com/en-us/cards/63359-savory-deviate-delight/) · [44 组逐项对比](../target/coordination/overlay-removal/258741/savory-delight/comparison.json)

### 六张狂野来源的生成与发现候选

使用 37.2.0.258741 卡库新增六个来源的卡片详情和对手暗牌候选。卡面、官方定义的衍生牌及 Firestone 19.5.8 模块分别核对。生产受控回放覆盖中英文、标准、狂野、普通和地下竞技场，共 56 个场景。37.2 的直接实战结算待补录。 [双语回放](../target/coordination/overlay-removal/258741/wild-additional-pools/production.json) · [逐职业差集](../target/coordination/overlay-removal/258741/wild-additional-pools/comparison.json)

| 来源 | 当前候选与归属 |
| --- | --- |
| 药剂师赫布瑞姆 `BAR_324` | 战吼与亡语共用精确的五张药膏，包含核心版致命药膏和吸血药膏。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/62895-apothecary-helbrim/) |
| 骸骨巨龙 `BT_341` | 回合结束给不限职业的龙，排除来源自身，按当前赛制与职业状态解析。 [暴雪卡面](https://hearthstone.blizzard.com/en-gb/cards/57688-skeletal-dragon/) |
| 调皮的大二学妹 `SCH_234` | 法术迸发给带连击的牌，按当前赛制选取。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/58975-shifty-sophomore/) |
| 紧急会议 `GDB_119` | 总池包含八张 4/4 乘务员及不高于 3 费的恶魔。结算结束时，若日志确认三张新牌同源、同侧且入手时卡位相邻，中间一张按恶魔给候选，两侧按乘务员给候选。缺少第三张或可靠手牌位置时保留总池，已确认的归属按当次卡位保存。 [暴雪卡面与八张乘务员](https://hearthstone.blizzard.com/en-us/cards/111075/) · [卡位回归](../crates/hm-core/tests/d64_creator_parent.rs) |
| 机械腐面 `TOY_906` | 从现版 CardDefs 确认 19 张不可收藏的微型牌，包含 18 个随从和武器砰砰扳手，狂野逐卡与 Firestone 一致。受控场景中直接出现同一来源时也能查询整组微型牌。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/102405-botface/) · [37.2 CardDefs](../target/coordination/overlay-removal/258741/CardDefs.xml) |
| 砰砰战队 `YOD_023` | 普通机械、龙按当前职业与中立发现规则解析，卡面点名的七个跟班用不可收藏卡号直接纳入。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/56101-boom-squad/) · [暴雪的跟班介绍](https://hearthstone.blizzard.com/en-gb/news/23230080) |

六个来源各覆盖四模式和 11 个职业的 264 组总池。按英文牌名合并重印后，187 组一致。其余 77 组只有两类差异。Firestone 在现行标准和两种竞技场裁掉机械腐面的微型牌，HearthMate 在可查询到这张来源时保留 19 张固定牌面，共 33 组。砰砰战队在两端的机械与龙逐组一致，HearthMate 额外列出七个跟班，共 44 组。两种语言关闭缓存的参考输出相同。修正复跑脚本的缓存键后，启用缓存也得到相同结果。 [固定数据与复跑结果](../target/coordination/overlay-removal/258741/wild-additional-pools/comparison.json)

### 费林大使、熊猫人进口商与玛克扎尔王子

用 37.2.0.258741 中英文卡库和 Firestone 19.5.8 复验三张牌的候选。每张覆盖标准、狂野、普通和地下竞技场的 11 个职业，共 132 组。两种语言的卡号集合一致，Firestone 的卡片详情和暗牌推断返回相同集合。对账按英文牌名合并同名重印。 [逐职业差集](../target/coordination/overlay-removal/258741/further-deck-sources/comparison.json) · [定向回放](../crates/hm-core/tests/d64_creator_parent.rs)

| 来源 | 候选与日志证据 |
| --- | --- |
| 费林大使 `TSC_067` | 4 费 4/5，战吼把三张巨型随从放到牌库底。44 组候选全与 Firestone 一致，两种竞技场在此轮换的候选均为空。回放验证新实体、创建者、入库与后续抽牌相符后才认领来源，手牌原本隐藏时等待牌名公开。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/74907-ambassador-faelin/) |
| 熊猫人进口商 `SW_065` | 2 费 1/3，候选按施法时的职业与中立法术计算。按绑定的起始牌表和已经确认的起始牌排除同名牌，原牌已打出时仍排除，后加进牌库的法术仍能出现。无绑定牌表的对照有 20 组完全一致。两种竞技场的 22 组保留围攻城门，四个模式的德鲁伊组按现版 `DONT_PICK_FROM_SUBSETS` 排除奥术封印。 [258741 卡牌数据](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [围攻城门的实战发现](#围攻城门的选秀与场内发现) · [奥术封印的选秀与普通生成口径](#首批活动牌在两种竞技场的选秀统计) |
| 玛克扎尔王子 `KAR_096` | 5 费 5/6，开局把五张传说随从加入牌库。HearthMate 的候选暂沿用首发时说明的职业和去重限制，按职业和中立筛选，排除已知原牌以及同一触发已公开的其他产物。Firestone 的回调保留其他职业。把参考池收窄到对应职业和中立后，狂野余下的差异只有带普通生成禁配标签的乐队经理。回放只对带同侧开局触发和创建者证据的新实体建立来源。37.2 仍待核实职业、重名与开局伪装的实际交互。 [暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/39840-prince-malchezaar/) · [既有普通生成禁配决议](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除) |

构建 `221908` 的竞技场归档用来核对日志顺序。四次王子触发均发生在 `BEGIN_MULLIGAN` 后、`MAIN_READY` 前。20 张开局生成的暗牌通过 `DISPLAYED_CREATOR` 指向各自的动画实体，动画实体再以 `CREATOR` 指向实际触发的王子。同一输入用中英文生产解析各回放 13 次抽牌。仍带动画实体的 12 张保留归属，游戏在抽牌前明确清掉创建者的 1 张保持未知。现版回归覆盖同一动画路径及冲突的创建者标记。 [旧版回放](https://hsreplay.net/replay/nof2hVBwqLUQykLpAmVa4k/) · [双语归属回执](../target/coordination/overlay-removal/258741/further-deck-sources/prince-archive.log)

三张牌的实际结算都待 37.2 原局。11 月 23 日玩家发布的狂野战士牌表包含玛克扎尔王子，发布时间及牌表只能确定取证线索。当前费林大使能生成哪些后续系列的巨型随从，也需要可核验的具名产物。 [11 月 23 日组卡和录像索引](https://www.hearthpwn.com/decks/1466737-my-new-100-cards-warrior-2-0-deck-is-pure-fun-deck?sort=name) · [本机与原始输入检索](../target/coordination/overlay-removal/258741/further-deck-sources/local-source-scan.json)

### 风潮浪客与对手当前牌库

风潮浪客 `ETC_103` 在构建 `258741` 仍为 2 费 1/3。候选只列当时对手职业中可发现的法术，按同名牌排除仍能确认在对手牌库的牌。抽掉一份后，若库里还有另一份，仍排除该牌。最后一份离库后可重新进入候选。牌库信息不足时保留未知，已生成手牌和已用牌详情读取当次结算所见的牌库，后续抽牌、洗牌不会改写旧候选。 [当前卡文](https://hearthstone.blizzard.com/en-us/cards/91989-hipster?set=festival-of-legends) · [双份、洗牌与历史归属回归](../crates/hm-core/tests/d64_creator_parent.rs)

两个标为 `GT_ARENA` / `FT_WILD` 的历史原局均向萨满寻找法术。构建 `210640` 的来源是实体 20，三个选项后来核实为三角测量、麦芽岩浆、转生。实选实体 79，第 1043 行进手，第 1045 行标记创建者，第 1294 行公开为三角测量 `GDB_451`。构建 `221908` 的来源是实体 50，三个选项是三角测量、异变、苏打火山。实选实体 148，第 4092 行进手，第 4094 行标记创建者，第 16689 行公开为异变 `OG_027`。当前卡库的基本费用、类型和卡文与旧版逐张对照，只有转生 `WON_335` 的卡文变化会影响结算。37.0.2 将目标从任意随从改为非传说随从。中英文生产解析保留这两个暗牌的创建者，随后在第 1395 行与第 16989 行发出相同实体的揭示事件。两局用于核对选牌和归属顺序，37.2 的直接施放和具名选项仍待原局。 [210640 原局](https://hsreplay.net/replay/C9hZSEyPhNMUF9pjjhHstk) · [221908 原局](https://hsreplay.net/replay/nof2hVBwqLUQykLpAmVa4k/) · [37.0.2 补丁](https://hearthstone.blizzard.com/en-us/news/24307311) · [逐卡版本对照](../target/coordination/overlay-removal/258741/hipster/card-versions.json) · [双语生产回放](../target/coordination/overlay-removal/258741/hipster/archive.log)

用 `258741` 卡库及 Firestone 19.5.8 的发现和暗牌判断回调，对标准、狂野、普通与地下竞技场的 11 个对手职业逐一比较。中英文结果一致，44 组中有 40 组按牌名完全相同。四组德鲁伊各差一张奥术封印，Firestone 返回该牌，HearthMate 按现版 `DONT_PICK_FROM_SUBSETS` 排除。现有选秀统计不用于判断该牌能否被风潮浪客发现。 [候选差集](../target/coordination/overlay-removal/258741/hipster/pools.json)

### 棱彩透镜的两张定向抽牌

棱彩透镜 `BOT_436` 在 `258741` 是 4 费圣骑士法术。牌面要求从自己的牌库抽一张随从和一张法术，并交换两张牌的费用。对照构建 `256589` 和 `258741`，来源、费用附魔 `BOT_436e` 及本次回放使用的三张牌在所查字段一致。11 月 20 日的狂野牌表仍带两张棱彩透镜，实际交换的 37.2 原局仍待补。 [当前卡库](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [11 月 20 日玩家牌表](https://www.hearthpwn.com/decks/1466615-duel-big-paladin?sort=name) · [逐卡版本对照](../target/coordination/overlay-removal/258741/prismatic-lens/card-versions.json)

Firestone 19.5.8 的实际回调把位置 0 标为随从、位置 1 标为法术。HearthMate 按同次直接抽牌的顺序和公开类型推断该次手牌。只有一张暗牌且没有其他可核对类型时会保留未知。已经公开的费用取游戏标签。暴雪修复公告明确说明，抽到一张随从和一张「抽到时施放」法术时仍交换费用。受控回放中的小行星在自己的触发块离库，补抽手牌不计为透镜的法术位。 [Firestone 回调回执](../target/coordination/overlay-removal/258741/prismatic-lens/firestone-reference.json) · [暴雪补丁说明](https://hearthstone.blizzard.com/en-gb/news/22933721/hearthstone-update-may-14-the-dalaran-heist)

用 37.2 生产卡库在中英文四种模式完成八次受控回放。各次核对时光巨龙诺兹多姆与战争前线按日志显示 9 费和 4 费、小行星触发后的补抽保持未知，以及只抽到一张时的回退。连续施放分别保留各自的抽牌实体。四种赛制用于复验解析，原始卡的可用赛制按官方卡池判定。 [双语生产回放](../target/coordination/overlay-removal/258741/prismatic-lens/production.log) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)

### 计拍侏儒的定向抽牌费用

计拍侏儒 `ETC_422` 在 `258741` 中英文卡库均为 3 费 2/4 的中立机械。打出当前要求费用的牌后，它抽取另一固定费用的牌，随后提高两项门槛。Firestone 19.5.8 在抽牌事件中按直接来源实体读取 `TAG_SCRIPT_DATA_NUM_2`，把它作为暗牌的费用线索。 [暴雪卡库](https://hearthstone.blizzard.com/en-gb/cards/91215-metrognome/) · [258741 卡库](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [Firestone 费用回调](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js#L127301)

HearthMate 在该随从直接把同侧实体从牌库抽入手中时保存这次的费用线索。后续门槛增长只影响下次抽牌，已公开的 `COST` 优先。同一次效果中由别的实体触发的抽牌、缺失或无效的费用标签，以及这张牌离手后再次普通抽到，都保留费用未知。用 `258741` 中英文狂野生产入口回放，连续两张暗牌分别保留 2 费、3 费，第一张后来公开为 1 费，普通抽牌保持未知。定向回归验证了前述归属边界。当前构建的真实对局仍待取证。 [中英文生产回放](../target/coordination/overlay-removal/258741/metrognome/production-wild.json) · [定向回归](../crates/hm-core/tests/metrognome_draw.rs)

### 充盈仪式实际抽牌的减费

充盈仪式 `BE_005` 在 `255790` 和 `258741` 的中英文卡面一致。它是 3 费术士暗影法术，2 回合后抽两张并各减 2 费。Firestone 19.5.8 将其登记为公开抽牌来源，给这两张加上 `costModifier: -2`。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/132346/) · [构建逐字段对照](../target/codex-firestone-continuation/actual-evidence/dec3-ritual-excess/card-facts.json) · [Firestone 回调](../target/coordination/overlay-removal/258741/firestone-19.5.8-main.js#L130842)

两局 `255790` 标准原始日志有三次仪式完成。`500307` 行开始的实体 57 抽入 64、77，`204159` 行的实体 30 抽入 27、37，`216645` 行的实体 17 抽入 10、45。后一局的自然抽牌 6、33 均在各自仪式结束后发生。修前手牌已记录正确的抽牌来源，但六张都缺减费。修后用 `258741` 中英文卡库各复跑原件，六张各显示 `−2`，仍按从牌库抽入记账，两张自然抽牌结果逐项一致。六张在入手时均缺新的 `COST`，实际费用保留未知。 [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-ritual-excess/raw-before.json) · [修后回放](../target/codex-firestone-continuation/actual-evidence/dec3-ritual-excess/raw-after.json)

Christian Hearthstone 于 12 月 3 日北京时间 06:00 发布的录像中，牧师在 11:57–12:03 实付 3 费打出阿扎莉娜·窃魂者复制的充盈仪式。13:20–13:22 回合开始时仪式亮出，手牌由 6 张增至 8 张，牌库由 30 降至 28，两张暗牌带仪式图标。13:23 随后的自然抽牌使手牌增至 9 张、牌库降至 27。作者给出的套牌为标准。对比同一主播五份公开档案的相同钟点，画面均为其他对局。原局录制日期、实际构建及两张暗牌的费用待证。 [打出仪式](https://www.youtube.com/watch?v=PIhzYYhKakw&t=717s) · [结算与下一张抽牌](https://www.youtube.com/watch?v=PIhzYYhKakw&t=798s) · [原帧和版本核查](../target/codex-firestone-continuation/actual-evidence/dec3-ritual-excess/observations.json)

`258741` 的标准、狂野、普通和地下竞技场共 32 组双语受控回放通过。只在同侧仪式的直接触发中、进度达到日志给出的目标时记录减费。未完成的仪式、另一侧的仪式、嵌套效果与自然抽牌均无该笔减费。牌库中的旧费用不会填入手牌实际费用，手牌公开 `COST` 后显示实际值，包括 0 费。晚揭示保留原减费，变形或回库再次抽到时清除旧标记。四模式覆盖用于复核解析入口，37.2 实际原局继续取证。 [双语受控回放](../target/codex-firestone-continuation/actual-evidence/dec3-ritual-excess/production.json) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)

### 伊希斯特构造体的冻结进度

`255790` 与 `258741` 的中英文卡面一致。6 费 5/5 伊希斯特 `BE_259` 的战吼召唤两只 10/10 冰寒巨人守护者 `BE_254`，它们需要消耗 15 点法术法力才解冻。Firestone 19.5.8 的本方计数器用 15 减去整局法术支出。标准原始日志逐只记录了入场时的剩余法力。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/129851-isiset/) · [双语卡面和 Firestone 回调](../target/codex-firestone-continuation/actual-evidence/dec3-isiset-constructs/card-facts.json)

`255790` 标准原件中，对方法师在战吼前已有四次法术实付 4、4、3、2。第 `286726`、`286792` 行入场的 177、179 归伊希斯特实体 39，`286758` 行入场的 178 是实体 48 卡德加复制 177 得到。三只的首次 `TAG_SCRIPT_DATA_NUM_1` 都是 15，随后各自变为 13、12，原生 `FROZEN=1` 一直保留至离场。双语生产详情读回伊希斯特两只及卡德加的一只，并保留每只入场的 10/10。同一验证还读回另一局投身战争 `BE_142` 召唤的 2/2 圣盾士兵。 [修前原样复跑](../target/codex-firestone-continuation/actual-evidence/dec3-isiset-constructs/raw-before.json) · [修后原样复跑](../target/codex-firestone-continuation/actual-evidence/dec3-isiset-constructs/raw-final.json)

入场序的冻结标签现在可显示每只守护者的实见剩余法力。状态随当前实体更新，沉默、解冻、离场和变形清掉旧值。重连后，卡片详情能显示快照中明确的数值，缺字段的同名牌保留未知。`258741` 中英文四模式共 16 组受控验证，覆盖双方、数字及文本标签、不同进度、普通再冻结和重连。37.2 同次召唤、付费到完整解冻的原始对局继续取证。 [双语生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-isiset-constructs/production.json) · [定向回归](../crates/hm-core/tests/deck_model_fixes.rs)

实战悬浮层的入场序行内用「冻结 13」，悬停给出完整的法术法力说明。Chromium 双语复验三只守护者的数字从 13 更新到 12。默认宽度下，卡名可用空间从约 10 像素恢复到 69 像素（英文）和 68 像素（中文）。180 像素窄栏仍可显示冻结值，长卡名会省略。核心与金标通过 1,743 项，5 项沿用原忽略。入场序 4 项回归、核心与 WASM 严格 Clippy、宿主库开发检查和文案键审计通过。 [浏览器实测](../target/codex-firestone-continuation/actual-evidence/dec3-isiset-constructs/browser-render.json)

### 不稳定的施法者的当回合法术伤害

不稳定的施法者 `CATA_483` 是 4 费 2/5 法师随从，本回合用法术实际造成伤害时，战吼召唤自身的复制。Firestone 19.5.8 按伤害来源的控制者及牌型判定，记录正数伤害，剔除生命支付，每回合清空。用其原回调核对了有效法术伤害、随从伤害、对手伤害、生命支付、零伤害、来源缺失以及跨回合七种输入。 [暴雪卡面](https://hearthstone.blizzard.com/en-gb/cards/123351-unstable-spellcaster) · [Firestone 原回调验证](../target/codex-firestone-continuation/actual-evidence/dec3-unstable-spellcaster-372/firestone-activation.log)

修前对手随从受到己方法术的正数伤害后，卡片详情和我方手牌行的条件提示仍为空。现在用正数 `Meta=DAMAGE` 和同一解析块中明确的法术身份及控制者记录实际伤害。随后在同回合抽到或揭示施法者也能读到该方的伤害证据。回溯恢复打出前的记录，换回合后旧记录失效。客户端明确给出的数字 `386=1` 或文本 `POWERED_UP=1` 可直接确认当回合条件。 [修前复现](../target/codex-firestone-continuation/actual-evidence/dec3-unstable-spellcaster-372/regression-before.log) · [定向回归](../crates/hm-core/tests/r12_condition_hints.rs)

保留两份 `255790` 标准原局的烈火炙烤 `CATA_585` 结算。本方实体 58 的伤害在第 10615–10616 行对实体 27 造成 1 点。另一局对手实体 35 在第 38582–38583 行对实体 41 造成 2 点。两局分别插入该施法方的一张测试手牌，保留原伤害输入，两种语言均读回正确的伤害方。施法者和烈火炙烤的中英文卡面与 258741 一致。受击者 `BE_055` 的简中卡文现写为「攻击后」，英文调整了 Cost 的大小写，受击者的卡号、类型和身材保持一致。 [原始行号、哈希和回放摘要](../target/codex-firestone-continuation/actual-evidence/dec3-unstable-spellcaster-372/observations.json) · [两版卡表](../target/codex-firestone-continuation/actual-evidence/dec3-unstable-spellcaster-372/version-and-scope.json)

`258741` 的标准、狂野、普通竞技场和地下竞技场合计 16 个双语受控场景通过。覆盖随从和英雄受击、延后抽牌、回溯恢复，以及回读施法者本体与复制体。两份原局的施法来源、受击者和受控加入的施法者均有精确卡号。施法者所属的大灾变系列位于本季标准系列，当前竞技场常规轮换不含该系列。标准或狂野 37.2 同次战吼和复制的原始对局仍待取证。 [四模式回放](../target/codex-firestone-continuation/actual-evidence/dec3-unstable-spellcaster-372/production.json) · [核心和金标](../target/codex-firestone-continuation/actual-evidence/dec3-unstable-spellcaster-372/core-golden.log)

大灾变上线期的公开标准对局补到了具名结算。Christian Hearthstone 对死亡骑士时，9:27–9:30 的法师屠灭 `CATA_581` 实付 3 费，七个敌方和四个友方随从各显示受到 12 点伤害。9:33.5 可见手中的 4 费 2/5 不稳定的施法者，9:34–9:36.5 同回合打出后出现两只同名 2/5，随后才施放奥术飞弹。录像未显示数字构建号。对照上线期 `238003`、`238087` 与 `258741` 双语卡表，施法者的卡面和触发条件一致，屠灭的印刷费用在 37.0.2 从 6 降到 5。历史实付和伤害数按原片记录，37.2 同次结算继续待证。 [原片](https://www.youtube.com/watch?v=JyfQZ966sTE&t=567s) · [大灾变上线公告](https://hearthstone.blizzard.com/en-us/news/24267727/35-0-patch-notes) · [屠灭费用改动](https://hearthstone.blizzard.com/en-us/news/24307311) · [八帧哈希与双语卡表对照](../target/codex-firestone-continuation/actual-evidence/dec3-spellcaster-public-1737/observations.json)

### 沼泽女王哈加莎与德鲁斯瓦恐魔

构建 `258741` 中，沼泽女王哈加莎 `DAL_431` 是 7 费 5/5，CardDefs 的 `COLLECTION_RELATED_CARD_DATABASE_ID=52812` 指向 5 费 5/5 的德鲁斯瓦恐魔 `DAL_431t`。与构建 `256589` 比对，两张牌的卡号、费用、身材、职业、类型、机制和卡文一致。卡面将恐魔置入手牌，教学使用萨满祭司法术，即使施法者是其他职业。 [暴雪卡库](https://hearthstone.blizzard.com/en-us/cards/52409-swampqueen-hagatha/) · [两个构建及 CardDefs](../target/coordination/overlay-removal/258741/swampqueen/card-versions.json)

来源牌的候选按各赛制取萨满祭司法术。Firestone 19.5.8 的发现和暗牌判断回调一致。两端各跑了 11 职业和四种赛制，中英文每种 44 组按牌名全部一致。标准 35–36 张，狂野 174–177 张，普通和地下竞技场各 37 张。在 37.2 卡库的八次双语受控回放中，经同次战吼和创建者确认的实体能显示为恐魔。公开类型为法术的实体和战吼结束后才新建的手牌保持未知。 [候选差集](../target/coordination/overlay-removal/258741/swampqueen/pools.json) · [生产回放](../target/coordination/overlay-removal/258741/swampqueen/production.log) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)

Firestone 上一补丁狂野公开统计有一份含这张牌的酷炫的威兹班战士跟班套牌，汇总 199 局。统计提供牌表和汇总局数，当前验收还需要能确认同一个恐魔及两次实际选择或施法的 37.2 原局。 [上一补丁公开统计](https://static.zerotoheroes.com/api/constructed/stats/decks/wild/all/last-patch/overview-from-hourly.gz.json?v=6) · [牌表出现的核查回执](../target/coordination/overlay-removal/258741/swampqueen/public-deck-locate.json)

### 至尊盗王拉法姆的手牌和牌库替换

构建 `258741` 中，原版 `DAL_422` 和核心重印 `CORE_DAL_422` 都是 7 费 7/8 的术士传说随从，拥有嘲讽，战吼把自己的手牌和牌库替换为传说随从。两版在 `256589` 与 `258741` 的费用、身材、职业、关键字和卡文一致。核心重印在现版标为 `CORE_HIDDEN`。HSReplay 对早期实战的记录确认原有牌位可以在原地更换身份，抽到新随从时不能据此恢复起始牌表。 [现版卡库](https://api.hearthstonejson.com/v1/258741/enUS/cards.json) · [两套卡库与随包标签](../target/coordination/overlay-removal/258741/arch-villain-rafaam/card-versions.json) · [HSReplay 的历史原局分析](https://articles.hsreplay.net/2019/06/04/mulligan-guides-and-arch-villain-rafaam/)

确认本体从手牌打出并执行战吼后，追踪器清除结算开始时同侧手牌和牌库中受影响牌位的旧身份。对手牌位保留传说随从类型和同次战吼的归属，在随后公开亮牌时再记录新身份。结算期间其他效果才新增的牌位不计入这次替换。本方同实体的亮牌可恢复新的身份。在 `258741` 中英文卡库上，两种卡号、四种赛制共 16 组受控回放通过。 [双语回放](../target/coordination/overlay-removal/258741/arch-villain-rafaam/production.log) · [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)

增加同一实体的 `POWER → TRIGGER` 结算和块内重复 `SHOW_ENTITY`。解析用同一个战吼读取受影响的牌位、藏住正在替换的对手牌面、登记后来公开的结果。以 `258741` 两种语言、两种卡号、四种模式和两种块结构共跑 32 组。回放中，手牌替换为血法师萨尔诺斯，牌库同次替换的米米尔隆随后被抽到。两张都在独立亮牌后才出现在当次战吼结果中。 [双语新回执](../target/codex-firestone-continuation/actual-evidence/dec2-2145-transform/rafaam-production.tsv) · [两种结构的回归](../crates/hm-core/tests/d64_creator_parent.rs)

Firestone 19.5.8 的暗牌提示给出类型和稀有度，来源候选按赛制取各职业的传说随从。中英文各核 44 组，标准及两种竞技场的 33 组候选牌名相同。狂野 11 组中，Firestone 额外列出乐队经理精英牛头人酋长 `ETC_080`。当版 CardDefs 的 `DONT_PICK_FROM_SUBSETS=1` 支持继续应用 Q25 的普通生成禁配。 [候选逐组回执](../target/coordination/overlay-removal/258741/arch-villain-rafaam/pools.json) · [Q25 决议](card-support-questions.md#q25-带不进普通随机生成标志但没有官方说明的牌要不要排除)

同批上一补丁的狂野统计有一份包含拉法姆的酷炫的威兹班战士跟班套牌，汇总 199 局。统计仅核实牌表收录，仍需 `37.2` 原局确认实际施放及替换结果。 [公开统计](https://static.zerotoheroes.com/api/constructed/stats/decks/wild/all/last-patch/overview-from-hourly.gz.json?v=6) · [牌表匹配回执](../target/coordination/overlay-removal/258741/swampqueen/public-deck-locate.json)

### 基尔加丹的传送门与实际抽牌

构建 `258741` 的中英文卡库中，基尔加丹 `GDB_145` 为 7 费 7/7 恶魔，战吼用无尽恶魔传送门替换牌库，每回合额外获得 +2/+2。传送门附魔为 `GDB_145e`，其卡文及本体的费用、身材、种族和卡文与历史 `223542` 快照一致。烈焰小鬼 `CORE_EX1_319` 两版都是 1 费 3/2，战吼均对己方英雄造成 3 点伤害，现版文本多一个格式符。 [英文卡面比对](../target/codex-firestone-continuation/actual-evidence/dec3-kiljaeden-deck/card-versions-enUS.json) · [中文卡面比对](../target/codex-firestone-continuation/actual-evidence/dec3-kiljaeden-deck/card-versions-zhCN.json)

历史标准原局 `223542` 中，基尔加丹实体 123 的战吼把同方牌库从 15 张清到 0 张，随后传送门 142 进入场上并补到 30 张。第 7796 行附魔的数字标签 3 变为 2。第 8676 行才公开入手实体 194 的牌面，实际是 5/4 烈焰小鬼。抽取时牌库变为 29 张，第 8761 行传送门补入实体 216 后回到 30 张。修前产品已经列出 30 张尚未公开的在库身份，增益也未读到。现在牌库仍按实见数量记账。传送门在库产物保持匿名，后续 `SHOW_ENTITY` 只揭示对应实体，并按同一创建者登记这张牌的来源。 [历史标准原局](https://hsreplay.net/replay/dxNsepYm7pBaFKYCdvLMLN) · [修前读数](../target/codex-firestone-continuation/actual-evidence/dec3-kiljaeden-deck/before-enUS.json)

历史竞技场原件 `210640` 的传送门 325 来自通过恶魔交易获得并实际打出的基尔加丹 240。日志在直接传送门触发块里创建暗牌后移入牌库，相关定义可省略创建者标签。解析按该触发块和同方新实体补记来源，38 次入库保持匿名，8 次后续抽取保留来源，增益按标签读回 +2、+4、+6、+8、+10。另一份 `221908` 地下原件的实体 208 由抓娃娃 `TOY_884` 直接召唤入场，牌库可靠度与传送门计数均维持原值。牌库是否失效由同方传送门实际进入场上决定。 [历史竞技场原局](https://hsreplay.net/replay/C9hZSEyPhNMUF9pjjhHstk) · [地下召唤原局](https://hsreplay.net/replay/eRwrGj2JpEWnAruknsWCyo) · [定向回归](../crates/hm-core/tests/deck_model_fixes.rs)

现版四种模式的参考入口均按各自收藏生成规则筛各职业的恶魔随从，排除基尔加丹本体。两张来源卡号、四种模式与 11 职业每语言各运行 88 个查询。Firestone 19.5.8 原回调与 HearthMate 的标准候选各 41 张，两个竞技场按牌名各 29 张，Firestone 多两个同名印次。狂野按牌名分别为 189 和 190，HearthMate 保留玛瑟里顿 `BT_850` 的普通入库生成资格。另跑 32 组双语双方回放，覆盖实际生效、仅打出本体、同名旧牌被替换和暗牌后续亮牌。37.2 的传送门实际结算与玛瑟里顿是否能从该传送门产出继续待原局。 [三局原件及 258741 验证回执](../target/codex-firestone-continuation/actual-evidence/dec3-kiljaeden-deck/validation-summary.json) · [玛瑟里顿的候选范围](#玛瑟里顿与黑暗之主的候选范围)

### 克罗米的已用牌副本与亡语抽牌

`TIME_103` 在 `258741` 是 6 费 4/6。亡语抽取本局使用过的牌在牌库里的另一张同名副本。Firestone 19.5.8 把这次结算登记为可见的定向抽牌，按同侧出牌记录和仍在牌库里的牌做高亮。HearthMate 详情现已接上这项高亮。牌库未完整展开时，高亮只标记身份已知且仍在库的实体。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/121672) · [Firestone 实现位置与版本](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/validation-summary.json)

对手暗牌从牌库进入手牌，且日志把抽牌绑定到同侧克罗米时，手牌详情保存抽取当时的候选。牌库能完整核对时，只列仍在库的已用牌副本。牌库有未知牌时，候选来自当时公开的出牌记录。日志历史有缺口时省略候选，已确定的抽牌来源仍可显示。后续打出的牌不改变先前的候选，同一实体亮牌后显示实际身份。`258741` 中英文标准、狂野、普通与地下竞技场共 32 组受控回放通过。 [英文回放](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/controlled-verified-enUS.json) · [中文回放](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/controlled-verified-zhCN.json) · [定向回归](../crates/hm-core/tests/deck_model_fixes.rs)

5 月 18 日发布的标准战士原片在 2:56.5 实付 6 费打出克罗米。3:23.5 克罗米受到致死伤害，3:24.6 抽到灼热裂隙 `CATA_582`，3:25.8 抽到喷发火山 `CATA_584`，3:27.5 才出现己方回合横幅。作者附的 30 张标准牌表含两张灼热裂隙、两张喷发火山及一张克罗米。原片数字构建号未知。`241170`、`241958` 与 `258741` 的这三张牌的中英文费用、身材、类型和卡文一致。同片可见的黑暗的龙骑士攻击力后来由 2 降到 1。按画面重建的两次 `258741` 生产回放均按顺序读回两张抽牌及同一次亡语来源。 [原片 3:23](https://www.youtube.com/watch?v=B8S5ja3I51A&t=203s) · [原生抽牌帧](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/B8S5ja3I51A/deathrattle-sequence.jpg) · [逐卡版本差异](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/card-versions.json) · [暴雪 35.4.2 平衡公告](https://hearthstone.blizzard.com/en-us/news/24276662)

37.2 活动期间的地下竞技场原片在 1:55:00 以 6 费 4/6 展示了克罗米，实选为卡兹格罗斯。另有一份 `255790` 标准原件在第 8762 行展示未选的克罗米实体 188。37.2 的亡语实际抽牌，以及被反制的出牌是否计入，继续等待原局。 [地下原片](https://chzzk.naver.com/video/16469808) · [选项帧](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/chzzk-offer-372.jpg) · [原件及验证回执](../target/codex-firestone-continuation/actual-evidence/dec3-chromie/validation-summary.json)

### 感知宝珠置底与私法程序额外抽牌

感知宝珠 `SCH_259` 在 `258741` 是 1 费、0 攻、4 耐久。历史 `145077` 与现版的中英文卡文一致。两局历史狂野原始日志共四次选择「新的命运」`SCH_259t`。被检视的另一张选项随后带 `LINKED_ENTITY` 和 `COPIED_FROM_ENTITY_ID` 揭示，指向原牌库实体 `61`、`63`、`28`、`18`。第一局另一次实选的是被检视牌本身，随后直接抽取其关联实体 `35`。四次置底的下一张抽牌另有自己的实体编号。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/59151-sphere-of-sapience) · [版本字段、原件行号与回放](../target/codex-firestone-continuation/actual-evidence/dec3-sphere-dew/validation-summary.json)

追踪器把已确认的实选、同一宝珠和另一选项的库内链接合并处理。置底只移动该张实体。牌库张数按换区记账，创建者按独立日志标签记录。已有牌面或同时公开的复制链接足以确认身份。只知道实体时保存顺序，等该实体亮牌才显示牌面。已选「新的命运」并观察到耐久损失但原牌链接缺失或冲突时，作废该侧旧顺序，保留已有牌面。另一方的顺序、实选原牌的正常抽取及后续洗牌各按对应日志独立处理。 [定向回归](../crates/hm-core/tests/deck_model_fixes.rs) · [Firestone 19.5.8 的触发和选择证据位置](../target/codex-firestone-continuation/actual-evidence/dec3-sphere-dew/validation-summary.json)

私法程序 `MAW_024` 的 `193541`、`229984` 与 `258741` 印刷费用均为 4，两个历史构建的中英文卡文与现版一致。`229984` 狂野友谊原件的噬渊律法附魔分别挂在两位玩家上，三笔额外入手均由 `MAW_024e2` 或 `MAW_024e3` 的触发块确立。其中对手的实体 `42` 保持暗置，己方的实体 `16` 公开为 `TLC_236`，随后实体 `34` 的普通回合抽牌独立记录。`193541` 标准原件还有两笔额外入手。现版中英文在标准、狂野、普通和地下竞技场共 96 组受控回放通过，覆盖实选、保留顶牌、暗牌迟揭示、复制关联、缺链接和跨侧冲突，并核对额外抽牌与正常抽牌分别归账。现版搜索中两张原版均可在狂野组卡，预留核心 `CORE_MAW_024` 可按精确 DBF 读取。标准组卡和当季竞技场基础池中，这三个印次的结果均为 0。 [私法程序的暴雪平衡公告](https://hearthstone.blizzard.com/en-us/news/24046220/28-4-1-patch-notes) · [英文生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-sphere-dew/production-final-enUS.json) · [中文生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-sphere-dew/production-final-zhCN.json)

玩家论坛关于九张手牌时少抽一次的首帖发表于北京时间 11 月 17 日。12 月 3 日的追问提出感知宝珠可能参与，没有提供同局日志、构建或选项记录。公开新录像的已采样片段仍缺 37.2 同回合的两张牌实结算和满手分支，继续作为实盘待证。 [论坛原帖及后续](https://us.forums.blizzard.com/en/hearthstone/t/dew-process-sphere-of-sapience-bug/168447) · [原片采样和卡表](../target/codex-firestone-continuation/actual-evidence/dec3-sphere-dew/public-inputs.json)

### 重新打包与打包箱的内容归属

构建 `231191` 的地下竞技场原始日志中，牧师法术实体 11 在第 30045 行公开为重新打包 `TOY_879`。同一 POWER 内，实体 195 在另一方牌库公开为打包箱 `TOY_879t`。双方原场上的实体 172、174、54、61、186、178 分别成为六个待开箱实体 197、199、200、201、202、203。`COPIED_FROM_ENTITY_ID` 逐张给出原实体，原随从随后移出游戏。这里分别记录了两张残次聒噪怪。两种语言重放均从第 30504 行读出相同的箱子和六张随从。 [旧版原始日志](https://github.com/Zero-to-Heroes/hs-game-converter-csharp-port/blob/7027ccf4e6882e42a8969f93191df851a8086598/HearthstoneReplayTests/TestData/bugs.txt#L30045) · [原始与生产回放](../target/coordination/overlay-removal/258741/repackage/replay-archive.log)

分别用 `231191` 和 `258741` 的卡库核对两张法术及当次五个牌名。重新打包仍为 7 费，打包箱仍为 2 费。疯狂生物 `EDR_105` 的基础身材从 1/2 改为 1/1。候选详情使用当前卡库，归属则取自日志中的实体和创建者。Firestone 19.5.8 的装箱、箱子详情和开箱回调用同一组六个牌面及受控休眠随从对照。HearthMate 用相同的日志结构和 `258741` 卡库在标准、狂野、普通与地下竞技场共复验八组。 [两个构建的逐卡字段差异](../target/coordination/overlay-removal/258741/repackage/card-versions.json) · [Firestone 双语结果](../target/coordination/overlay-removal/258741/repackage/firestone-reference.json)

详情按打包箱实体和施法记录读取内容。同一个来源实体二次施放后，旧箱子仍保留自身随从。开箱时只记录实际进入手牌的原实体或能核对复制链接的实体。溢出的牌以及休眠随从不补记为入手。身份变更清除该实体的箱子关联，重连后先用当前日志确认箱子身份。现版的直接施放、开箱与满手分支仍待 37.2 原局核对。 [定向回归](../crates/hm-core/tests/repackage.rs)

### 昆虫学家托鲁与标本罐的内容归属

`258741` 的昆虫学家托鲁 `TLC_841` 为 8 费 7/7，标本罐 `TLC_841t` 为 1 费 0/1。战吼将同侧手牌中的各张随从装入独立标本罐。两种语言的现版原始卡定义都用第六个文本参数填罐内牌名。33.0.3 将托鲁从 9 费改成 8 费。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/119755-entomologist-toru/) · [33.0.3 官方说明](https://hearthstone.blizzard.com/en-us/news/24224212)

炉石科技原片在 3:29 标明构建为 `33.4.0.226928`。1:20.5 手中的石牙野猪为 31/31，1:23 托鲁实付 8，1:24 将野猪装罐，1:25.5 以 1 费打出 0/1 标本罐。1:27 罐子受到 2 点伤害，1:29.5 实际释放的野猪为 1/1。另一段 1:38.5 写明释放标本罐，1:42.5 新出现的 0/1 内罐没有亡语标记。`226928` 和 `258741` 的双语卡库中，托鲁、罐子、装罐附魔、野猪和微缩沙德木刻的卡文、费用、身材及机制字段一致。画面没有模式入口或原始日志，按 33.4 实录登记。 [同次装罐与释放](https://www.bilibili.com/video/BV1M1W3zREvf/?t=80) · [原帧和双语版本对照](../target/codex-firestone-continuation/actual-evidence/dec3-specimen-jar/validation-summary.json)

Firestone 19.5.8 的标本罐详情从同一罐子读取 `TAG_SCRIPT_DATA_NUM_6`（数字 `2921`）。手中与场上的同名罐可以显示不同内容，且支持非收藏衍生物。标签明确为零、DBF 未知、暗牌身份未确认和罐中罐都没有可列的内容。托鲁战吼中新创建的对手手牌在公开创建者一致后才显示为标本罐。换牌面时先清旧状态，再读取该次新定义的标签。沉默和破罐清除旧内容。 [修前详情](../target/codex-firestone-continuation/actual-evidence/dec3-specimen-jar/regression-before.log) · [修前公开创建者](../target/codex-firestone-continuation/actual-evidence/dec3-specimen-jar/creator-before.log)

标准、狂野、普通及地下竞技场的双方与双语共 200 项标签查询通过，其中 144 项与 Firestone 原详情回调逐卡号和名称一致。其余是暗牌、错误控制方、非随从与沉默检查。 [生产查询](../target/codex-firestone-continuation/actual-evidence/dec3-specimen-jar/production.jsonl) · [Firestone 实际回调](../target/codex-firestone-continuation/actual-evidence/dec3-specimen-jar/firestone-reference.jsonl)

缺少原生标签时，HearthMate 和 Firestone 都用同次特效列出的目标顺序与新罐入手顺序配对。HearthMate 核对托鲁实体、各目标实际离手、新罐创建者和目标与新罐的数量，保留未知目标的原位置。特效未闭合、目标缺行或重复、创建者冲突时保持内容未知。后到的原生标签优先，标签明确为零时详情继续为空。 [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-toru-order/regression-before.log) · [缺少结尾时的复现](../target/codex-firestone-continuation/actual-evidence/dec3-toru-order/unclosed-before.log) · [定向回归](../crates/hm-core/tests/r12_rule_data.rs)

`258741` 双语、双方和四种赛制的顺序回放共 144 组。Firestone 实际顺序回调在 80 组读出相同卡号。另 16 组显式给零，Firestone 会按顺序补牌名，HearthMate 保留客户端给出的空详情。48 组缺目标、创建者冲突或特效来源不符的输入均保持未知。核心和金标共 1,753 项通过，5 项沿用原忽略。严格 Clippy 和宿主库检查通过。 [生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-toru-order/production.jsonl) · [实际回调及零值差异](../target/codex-firestone-continuation/actual-evidence/dec3-toru-order/firestone-order-reference.jsonl) · [验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-toru-order/validation-summary.json)

独立复核的 499 份去重回放中，有 22 份声明 `258741`，均未取得同一次装罐或释放。`255790` 的托鲁为圣地卡拉赞直接召唤，`223542` 的托鲁由场上变形得到。较早原件中的 `2921=0` 归另一随从。标准近期任务恶魔猎手的公开牌表含一张托鲁，聚合数据没有该次战吼或原局链接。补查公开录像与牌表后，37.2 同次目标、入手和释放仍待原始日志。 [独立实盘索引](../target/codex-firestone-continuation/actual-evidence/dec3-toru-1851/observations.json) · [新增片源和牌表](../target/codex-firestone-continuation/actual-evidence/dec3-toru-1851/follow-up-1856/continuation.json)

### 火成熔岩吞食者的探底与费用

`258741` 中英文卡库的火成熔岩吞食者 `TID_714` 均为 4 费 3/5，嘲讽、野兽与元素。战吼探底并获得等于所选牌费用的护甲。`190416`、`192896` 与现版相同。三张结算产物的基础费用也一致，蒸汽守卫的现版卡文明确改为随机选择手牌中的火焰法术。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/75631-igneous-lavagorger/) · [双语卡库与原件行号](../target/codex-firestone-continuation/actual-evidence/dec3-lava-dredge/source-versions.json)

三份带构建号的历史标准日志记录了四次结算。选中临时选项后，`COPIED_FROM_ENTITY_ID`（数字 `1565`）和该次 `HISTORY_TARGET` 共同指向库中原牌。实际置顶的四张原牌依次是蒸汽守卫 `TTN_468`（3 费）、海中向导芬利爵士 `TSC_908`（1 费）、爆破龟 `WW_346`（6 费）、蒸汽守卫（3 费）。修前四次均无对应牌库顶行。修后两种语言均读回同一原牌实体，第一局后续两次自然抽牌也按原实体保留 3 费和 1 费。 [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-lava-dredge/raw-before.jsonl) · [原局与后续抽牌](../target/codex-firestone-continuation/actual-evidence/dec3-lava-dredge/raw-after-with-draws.jsonl)

HearthMate 在同一次战吼结束时确认选项、实体和控制方。费用优先读原牌明确记录的值。缺少原牌费用时读取选项的明确费用或同次、同侧当前英雄的护甲增量，两项都存在而相互冲突时不补费用。解析器为缺省字段补出的零不带实见费用口径，日志明确给出的零仍有效。暗牌只保存已证的实体位置和费用，不补牌名。先前已知的牌库顶按新位置刷新。Firestone 19.5.8 的原费用回调也在牌库和手牌两处各复验四组。 [Firestone 回调](../target/codex-firestone-continuation/actual-evidence/dec3-lava-dredge/firestone-callback.json) · [定向回归](../crates/hm-core/tests/deck_model_fixes.rs)

`258741` 中英文、双方和四种赛制共 176 组受控回放通过，包括明示 0 费、缺前置护甲、选项与护甲冲突、其他来源护甲、错边实体和暗牌置顶。37.2 的实际对局仍待同次原始日志。 [四模式生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-lava-dredge/matrix.jsonl) · [验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-lava-dredge/validation-summary.json)

### 萤光虫群与瓶装萤光的剩余数量

`258741` 的萤光虫群 `WW_052` 为 5 费法术，最多尝试召唤 10 只 1/1 吸血萤光虫 `WW_052t`，放不下的存入 1 费瓶装萤光 `WW_052t2`。`190416`、`192896`、`193541` 的这三张牌在中英文名称、卡文、费用、类型、身材和关键词上均与现版相同。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/101110-swarm-of-lightbugs/) · [双语版本核对](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/card-versions.json)

十二份历史标准对局各有一次明确的虫群结算和同一瓶子的后续施放。原始日志用 `CREATOR` 绑定召唤实体和瓶子，逐瓶写出 `TAG_SCRIPT_DATA_NUM_1`，实见存入 3 至 6 只。有两次存入 5 只的瓶子后来各召唤了 4 只，实际召唤还受当时的场上空位限制。修前中英文均读到了原生数量，瓶子的详情没有数量。 [实体、行号与原局哈希](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/raw-observation.json) · [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/production-before.jsonl)

详情按当前手牌实体显示存入数量。优先采用游戏记录的数值，包含明确的零。缺少数值时，只有同次虫群召唤已结束、入手目标及创建者一致、召唤产物都可归属时才补算。不同创建者、未完成的召唤、错误标签和身份变化会阻止沿用旧数量。重连后重新读取快照明确给出的数量。Firestone 19.5.8 的原手牌回调以这十二次同源召唤为输入，逐瓶结果与原生数量一致。 [回调核对](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/firestone-callback.json) · [定向回归](../crates/hm-core/tests/bottled_lightbugs.rs)

十二份原局分别用 `258741` 的中英文卡库回放。有原生标签及临时移除数量标签后，各 24 次详情查询通过。同版本在标准、狂野、普通和地下竞技场共完成双方视角的 144 组双语受控回放。37.2 同次实盘仍待取证。 [原生标签回放](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/production-after.jsonl) · [移除标签后的回放](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/production-fallback.jsonl) · [四赛制受控回放](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/matrix.jsonl) · [验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-lightbugs/validation-summary.json)

### 复制孢子的五费随机池与重复召唤

暴雪在 34.6 为孢子女皇摩尔达拉 `GDB_234` 增加「战吼：施放其中一张」。31.0.2 已修复后续孢子错误重复变形后随从的问题。`235290` 与 `258741` 的中英文卡库中，女皇均为 6 费 6/7，复制孢子 `GDB_234t` 均为 5 费，两张卡的卡文相同。女皇现版增加了静态 `START_OF_GAME_KEYWORD`，末日守卫两个印次有卡文排版变化，所见费用和身材一致。 [34.6 公告](https://news.blizzard.com/en-us/article/24242740/34-6-patch-notes) · [31.0.2 热修](https://us.forums.blizzard.com/en/hearthstone/t/3102-patch-notes/137531/1) · [双语版本差分](../target/codex-firestone-continuation/actual-evidence/dec3-replicating-spores/card-versions.json)

Zemcore 的历史标准录像在 4:02 展开 5 费复制孢子，战士当时为 5/5 法力且空场；4:06 为 0/5，新增 5/5 受难的恐翼巨龙 `EDR_572`。4:31 从 6/6 法力打出减至 4 费的另一张，4:34 为 2/6，新增术士末日守卫 5/7 和第二只 5/5 恐翼巨龙。第一只受伤的 5/4 恐翼巨龙仍在。狂野 MarkMcKz 另一局在 3:37 从空场、6/6 法力开始，3:40 实付 5 费，3:43 可见女巫森林灰熊与另一只 5/5。两个原片均未展示数字构建号。末日守卫和灰熊的原版与核心卡图不能区分。 [标准第一次施放](https://www.youtube.com/watch?v=8uV3sjc7hW8&t=242s) · [标准第二次施放](https://www.youtube.com/watch?v=8uV3sjc7hW8&t=271s) · [狂野原片](https://www.youtube.com/watch?v=lWfXnNpMRwA&t=217s) · [原帧与证据范围](../target/codex-firestone-continuation/actual-evidence/dec3-replicating-spores/observations.json)

复制孢子详情按现版赛制列出可随机召唤的五费随从，覆盖其他职业。此前的公开召唤单独列出，取同一控制方、当次孢子结算内新建并进场的实体。不同结算重复出现的随从取曾在单次出现的最大数量，场上空位较少的下一次施放保留已有记录。变形后沿用入场时已确认的牌面，重连保留同局记录。按原片具名结算重建输入后，Firestone 19.5.8 的原回调读回相同的随从集合，按精确卡号去重。 [修前回放](../target/codex-firestone-continuation/actual-evidence/dec3-replicating-spores/baseline.log) · [Firestone 回调](../target/codex-firestone-continuation/actual-evidence/dec3-replicating-spores/firestone-callback.json) · [定向回归](../crates/hm-core/tests/replicating_spores.rs)

用 `258741` 的生产卡库按四模式、双方和双语复跑四个阶段，共 64 次查询。标准 92 张，狂野 512 张，普通和地下竞技场各 79 张。恐翼巨龙在两个构筑池内，两种竞技场的随机池均排除该牌。按画面重建的已知召唤仍能按精确卡号保留。定向用例另核对控制方、创建者、场上变形和反制。37.2 同次施放及女皇自动施放的实际日志标签仍待查。 [逐卡号与四阶段详情](../target/codex-firestone-continuation/actual-evidence/dec3-replicating-spores/matrix.jsonl) · [验证摘要](../target/codex-firestone-continuation/actual-evidence/dec3-replicating-spores/validation-summary.json)

### 粉笔美术家的抽牌与传说变形

`TOY_388` 在 `258741` 中英文均为 4 费 4/3。战吼先抽一张随从，再将该手牌变形成随机传说随从，保留原始费用和身材。Firestone 19.5.8 的 `chalk-artist.ts` 分别提供来源详情与对手暗牌推断，两个回调的候选均为当期牌池的可收藏传说随从，仍通过赛制和职业关联筛选。 [暴雪卡牌库](https://hearthstone.blizzard.com/en-us/cards/103566-chalk-artist/) · [两个回调的逐组对照](../target/codex-firestone-continuation/actual-evidence/dec3-chalk-artist/candidate-comparison.json)

HearthMate 的来源详情同时列出已知牌库随从和传说变形候选。当次战吼内确实变形的对手抽牌实体，在其公开创建者与该次来源一致后才显示传说类型和候选，并使用变形当时的职业。单有创建者标签、其余抽牌和标签撤销的实体均保留未知。费用和攻血仍以公开实体记录为准。双语、四模式、11 职业和双方共 176 组生产查询。标准与两个竞技场共 132 组逐卡号一致。狂野每组 Firestone 多列 43 个同名印次与乐队经理 `ETC_080`，HearthMate 另保留可在手牌变形的玛瑟里顿 `BT_850` 和黑暗之主 `LOOT_526`。 [乐队经理的生成资格](#克苏恩的子嗣与乐队经理的普通生成资格) · [两张休眠随从的候选范围](#玛瑟里顿与黑暗之主的候选范围) · [对手抽牌及变形回归](../crates/hm-core/tests/r12_rule_data.rs)

2025 年 5 月玩家截图中，永恒者诺兹多姆 `CS3_035` 显示为 125 费 10/10，发帖者确认该局用了粉笔美术家。画面没有抽到的原牌或数字构建号。旧版无界空宇的 125 费和 10/10 与图相符，来源牌身份仍待日志确认。暴雪在 35.0 将无界空宇改回 100 费，`258741` 仍为 100 费 10/10。截图用于佐证当时可出现保留旧数值的变形，37.2 同次的确切攻血、费用及赛制继续取证。 [玩家原帖](https://www.reddit.com/r/hearthstone/comments/1ku6qzy/never_playing_chalk_artist_again/) · [32.0 攻血](https://hearthstone.blizzard.com/en-us/news/24187196) · [32.0.3 费用](https://hearthstone.blizzard.com/en-us/news/24191047/32-0-3-patch-notes) · [35.0 费用](https://hearthstone.blizzard.com/en-us/news/24267727/)

### 巢群虫后与幼虫的连续变形

巢群虫后 `SC_003` 在本人回合结束时将幼虫 `SC_003t` 加入手牌。幼虫按回合变形，其后续效果由附魔 `SC_003te` 标记。`258741` 的原始 CardDefs 与 `255026` 金标卡库所用的 CardDefs 均用 `3457=1` 标明 20 个星际英雄实体的虫群资格。按两个固定构建补入精确卡号和 DBF 后，生成池仍使用赛制、派系、可收藏性与随从类型筛选，并排除虫后自己。原始 Firestone 19.5.8 回调采用相同筛选。 [官方卡面](https://hearthstone.blizzard.com/en-us/cards/112834-hive-queen/) · [当前 CardDefs](https://github.com/HearthSim/hsdata/blob/79371753e30aaeddf9d8bc33303813144bfc49ef/CardDefs.xml)

`244584` 狂野日志中，虫后 319 和 320 分别生成幼虫实体 329 和 330。两只第一次变为 `SC_009`、`SC_002`，下一次变为 `SC_012`、`SC_023`。旧附魔随当次变形离场，新附魔用数字 `40` 指向相同手牌实体。现在构筑与竞技场把数字 `40` 读为 `ATTACHED`。双语生产回放保留两个实体各自的下一次候选，回库时移除提示，实体 329 重抽后确有新附魔时重新出现，实打后清除。八张相关牌的卡文、费用、身材、职业与系列在两份双语卡表一致。 [原始狂野日志](../target/codex-firestone-continuation/actual-evidence/dec3-direct-discover-casts/symphony-244584.power.log) · [回放与对照](../target/codex-firestone-continuation/actual-evidence/dec3-larva-transformation/validation-summary.json)

现版中英文、两来源、双方、四模式和 11 职业共 352 次生产查询，逐卡与 Firestone 一致。普通职业上下文中，狂野的死亡骑士、恶魔猎手、猎人和术士各有相同八张虫群随从。标准、普通竞技场和地下竞技场的固定池没有这批候选。另有 8 组对手暗牌受控回放，明确附魔只能让对应暗牌展示其候选，卡牌身份仍需公开揭示。`37.2` 的连续变形原局待补录。 [四模式候选和暗牌核对](../target/codex-firestone-continuation/actual-evidence/dec3-larva-transformation/replay-after.jsonl)

### 跟随幽灵的手牌附魔与复生

跟随幽灵 `CAP_802` 可召唤带复生的 2/1 恐怖幽灵 `CAP_802t`，并给一张手牌附上本回合效果。已核对 `255790` 和 `258741` 的三张相关英文卡表记录，费用、攻血、卡文与机制一致。Firestone 19.5.8 的来源回调给出固定的恐怖幽灵，随包关联表也有该卡号。暴雪 36.4.1 的修复针对效果附在奥秘类牌时无法触发的情形。 [官方卡牌](https://hearthstone.blizzard.com/en-us/cards/127062-follow-the-ghosts/) · [36.4.1 热修](https://us.forums.blizzard.com/en/hearthstone/t/3641-hotfix-patch/165130)

保留的 `255790` 标准原始 `Power.log` 第 11429 行打出来源实体 89，第 11453 行创建首次召唤的幽灵 152。第 11486–11505 行揭示附魔 153 并明确附到手牌实体 124「星空祈愿」。第 12162 行附魔在回合结束时进墓。第 14373 行幽灵 169 的创建者是幽灵 152，采用复生的独立实体。`258741` 双语回跑后，来源详情仍只记一次实际召唤。手牌详情在确认附魔后显示关联的 2/1 恐怖幽灵，回合结束后关闭，且同名的另一张手牌和未公开的身份均无该输出。 [原始标准日志](../target/codex-firestone-continuation/actual-evidence/dec3-primal-studies-sif/alter-time-upstream-1.power.log) · [修前与修后回执](../target/codex-firestone-continuation/actual-evidence/dec3-follow-ghosts/validation-summary.json)

现版标准、狂野、普通竞技场和地下竞技场的双语双方 16 组受控验证共检查 160 个状态，覆盖同名实体、控制方冲突、迟揭示、摘除、变形及缺摘除标签时的回合推进。另有 1,748 项核心与金标、严格 Clippy 和宿主库检查通过。原局的载体没有在附魔期间打出，37.2 同回合打出载体后的连续传递仍需实盘。 [源码回归](../crates/hm-core/tests/r12_rule_data.rs) · [受控与原件复跑](../target/codex-firestone-continuation/actual-evidence/dec3-follow-ghosts/replay-after.jsonl)

### 饥饿古树的亡语返还

`258741` 的饥饿古树 `EDR_494` 是 8 费 6/7 术士随从。回合结束吞食牌库随从并获得其身材，亡语把吞过的随从加入手牌。Firestone 19.5.8 的实际 `hungering-ancient.ts` 回调按宿主找 `EDR_494e`，用 `TAG_SCRIPT_DATA_NUM_1` 找被吞实体。其对手暗牌回调按生成顺序读取该清单。用两棵古树、三个具名随从复跑，两棵的场上详情及暗牌输出各自对应。 [当前官方卡面](https://hearthstone.blizzard.com/en-us/cards/117498-hungering-ancient/) · [Firestone 原回调](../target/codex-firestone-continuation/actual-evidence/dec3-hungering-ancient/firestone-callbacks.jsonl)

HearthMate 原先能列出场上古树吞过的牌，亡语后生成的对应手牌仍为未知。客户端先将附魔移出场时，现从附魔自己的触发读取 `ATTACHED` 和 `TAG_SCRIPT_DATA_NUM_1`，再核对同侧入手和 `CREATOR` 或 `DISPLAYED_CREATOR`。只有宿主标记时，所有有效吞食记录须能确定同一个卡号。多个身份缺少逐张绑定、原牌身份未揭示或创建者冲突时，手牌保留牌背。同名的另一棵古树使用自己的附魔。`258741` 中英文四模式的 8 组受控生产回放逐组确认三张可归属手牌与三张未知对照，附魔相关 8 项定向回归通过。 [修前复现](../target/codex-firestone-continuation/actual-evidence/dec3-hungering-ancient/regression-before.log) · [生产回放](../target/codex-firestone-continuation/actual-evidence/dec3-hungering-ancient/production-final.log)

32.0.2 修正邪火篝火对饥饿古树的减费。32.4.2 修正末日使者安布拉重放其他来源授予的亡语。2025 年玩家报告记录安布拉重放古树时没有返还随从，作为历史场景保留。37.2 的同次吞食、附魔指向和亡语返还仍需原局。 [32.0.2 热修](https://us.forums.blizzard.com/en/hearthstone/t/3202-hotfix-patch/143615) · [32.4.2 公告](https://hearthstone.blizzard.com/en-us/news/24205944) · [玩家原帖](https://us.forums.blizzard.com/en/hearthstone/t/330-highlights-known-issues/148159/251)

新增两份历史原片。Hearthstone Journey 在 0:06–0:19.4 展示并打出 8 费 6/7 古树，回合结束吞食 5/6 艾瑞达蛮兵 `GDB_320`，古树变为 11/13 并存活至终局。国服特殊变形演示在 0:37–0:39 拍到古树吞食伪装的克熙尔，1:14.5 对手以大灾变清场，1:17–1:20 的原生历史将回手的 10 费灭世者死亡之翼归给古树，原生手牌由零到一。之后的自然抽牌为疲劳。两个原片的数字构建与赛制均未显示。参考卡表核对 `233275`、`239550` 与 `258741` 的两种语言，相关牌面及机制一致。37.2 同一实体的普通吞食、附魔和具名亡语返还仍待日志。 [艾瑞达蛮兵原片](https://www.youtube.com/watch?v=qtjpK3-R-lM&t=17s) · [特殊返还原片](https://www.bilibili.com/video/BV1mPdVBpEpr/?t=74) · [版本、帧与哈希](../target/codex-firestone-continuation/actual-evidence/dec3-hungering-ancient-1820/observations.json)

### 愚人金和能量窃取的候选

- 两份普通竞技场原始回放中，愚人金 `DEEP_022` 同次结算的第一张都是牧师海盗随船外科医师，第二张分别为法师元素碎裂巨岩迈沙顿与萨满元素活体原野岩。四个产物均为金色并带对应施法实体的创建者标记。整张来源牌的候选按施法方职业排除本职业和中立，保留两种种族。258741 的四种模式、11 职业和两种语言合计 88 组，按牌名与 Firestone 完全一致。当前潜行者在狂野为 218 张，在普通与地下竞技场各 57 张。 [暴雪卡文](https://hearthstone.blizzard.com/en-us/cards/102421-fools-gold) · [192896 原局](https://hsreplay.net/replay/m6Uvj8Fj2oszj8BCpr77ti) · [210009 原局](https://hsreplay.net/replay/R98ygbjoR6ZhxQbJgWYhQY)
- 同次施法的两张新牌都带有相符的创建者证据且进手后，第一张暗牌只列海盗，第二张只列元素。缺少一张产物或创建者标记冲突时，有效来源的候选仍保留两种种族。保留原始回放的结算行，遮住产物身份并将观察视角设为施法者的对手，再用 258741 的标准、狂野、普通与地下竞技场及两种语言复算，32 张暗牌的候选均只含对应种族。结果保存在 `target/coordination/overlay-removal/258741/fools-gold-real-order.json`。当前版本实盘仍待补样。 [定向回归](../crates/hm-core/tests/d64_creator_parent.rs)
- 能量窃取 `CATA_202` 第 1036542–1036573 行公开生成并收入完整的飞龙机动 `CATA_479`。现在候选按当前职业和版本筛，只列已经合并的裂变卡。潜行者在 258741 标准和狂野各有 5 张。五个各有一张裂变卡的职业施放时，各自的同职业牌按卡文排除，Firestone 19.5.8 在这五种职业仍列 5 张。当季竞技场基础轮换内两端均无裂变牌。完整双语对照保存在 `target/coordination/overlay-removal/258741/new-creator-pool-comparison.json`。 [258741 卡库](https://api.hearthstonejson.com/v1/258741/enUS/cards.json)
- Firestone 23533–23555、483605–483653、528430–528446 用 `TAG_SCRIPT_DATA_NUM_1` 决定奥妮克希亚的士兵和两片翅膀的随机随从费用。HearthMate 在衍生牌入手时保存对应来源的标签，只取已核实的 2、4、8 档。希奈丝特拉的士兵和两片翅膀按生成方职业取其他职业的法术，同时记录该来源的减费。对照 Firestone 528448–528470，候选范围和减费分别取各自的证据。
- 六份日志回放共找到 40 张已揭示结果，修正前在隐藏阶段均未显示来源。修正后四种固定来源的 24 张都提前显示正确卡号，与 Firestone 固定映射相同。奥妮克希亚三种来源的 13 张都在各自候选内，9 组同名集合一致。剩下 4 组都是 4 费士兵池，Firestone 多列克苏恩的子嗣 `BE_014`，HearthMate 沿用 Q25 的禁配裁定。
- 希奈丝特拉的士兵 3 组候选与 Firestone 同名集合一致，其中 2 张的揭示结果在原候选。11 月 4 日第 132406–132407 行的实体 182 最初来自士兵，第 136019 行公开成普通幸运币 `TTN_COIN2`，定义给出 `TIMES_BEEN_TRANSFORMED=1` 和已变化的创建者。原法术身份没有公开。保留变形前的法术候选，不据最终身份把普通币加入士兵池。
- 这批入口在共用 345 条之外。实战样本覆盖标准，狂野、竞技场、希奈丝特拉翅膀与游戏窗口同屏仍需验收。

#### 奥妮克希亚衍生牌的生命支付

- Firestone 62267–62280 用实付事件识别生命或护甲支付，483605 与 528430 的源卡实现注明奥妮克希亚生成当回合改用生命值。11 月 5 日的 13 张样本中，12 张当回合打出，均有 `SPEND_HEALTH` 与揭示定义的 `CARD_ALTERNATE_COST=1`。其中 4 张 `SPEND_HEALTH Data=0`，所以印刷候选档位不用于显示实付。另有实体 186 留到后续回合，210031 行的公开定义为 `CARD_ALTERNATE_COST=0`。
- 确认同一入手实体与来源后，生成回合的侧栏和牌背标记显示心形，提示为「本回合消耗生命值」。收到明确取消或切换回合时撤掉标记，候选仍保留。重连期间未观察到的当前支付方式不从历史回填。用同一份日志复现 13 张生成时有标记、12 张同回合打出前仍有、1 张过期；已装配的 Chromium 悬浮层两处均通过实体 186 的标记出现和消失。

#### 公开支付方式与烧牌证据

- 11 月 1 日标准天梯第 1151011、1151055 行，低语之石的产物实体 151、153 收到 `CARD_ALTERNATE_COST=1`。11 月 5 日标准天梯第 343057、343114、343169、343228 行，遗忘纪元的四张产物实体 163、165、167、169 收到同一标签。第 343606、344700、344824 行实际支付 6、3、3 点生命。未打出的实体 165 到回合结束才在第 345151 行收到 `0`。低语之石和遗忘纪元的 Firestone 532367、520454 筛选与 HearthMate 在当局职业的标准候选分别同为 11、61 张。
- 侧栏和对手牌背标记现在优先读取当前手牌实体的公开支付标签。明确为 `1` 显示「消耗生命值」，明确改成其他值时撤销。奥妮克希亚仍可用同回合的来源证据处理缺标签的手牌。新定义的手牌在入手后补发观察到的支付标签，变形清掉旧值。用两局原始日志切换观察席位验证六张牌的标记，并用 Chromium 确认遗忘纪元留在手里的同一张牌在回合切换时撤掉两处心形。炉石实机同屏及重连待验收。
- Firestone 58624–58669 读取 `BURNED_CARD`，76104–76171 将烧掉的实体从牌库移到其他区。扫描本机和归档 12 份 Power.log 的 `GameState.DebugPrintPower`，这类元数据共有 49 个目标引用，48 个明确在牌库、1 个引用无法还原区域。未发现能确认是生成当时因满手烧掉的实体。发现时未选的 `SETASIDE→GRAVEYARD` 实体另有大量样本，不能用这个区域移动判满手产物。继续保留该场景的实战取证项。

### 来源尚在手牌区时的奥拉基尔战吼

- Firestone 514431–514459 根据生成者 ATK 展开随从池。11 月 4 日第 260426 行公开来源实体 174 的 4 攻，第 260433–260457 行在它仍显示为匿名手牌时执行专用 `CATAFX_Al'Akir_SpawntoHand`，并为实体 232、234 分别给出 `DISPLAYED_CREATOR=174`。旧实现要求来源已进场，两个新实体都缺来源及候选。
- 现在由同一结算块和专用特效记录来源及当时攻值。新手牌确认同一创建者前保持未知，确认后展示 1 费与候选，并按来源实体和打出编号保留给对手已使用行。同样规则覆盖 11 月 2 日的 8 攻和 11 月 5 日的 6 攻。来源攻击力未公开时可显示来源及固定费用，候选仍待证据。
- 三份标准日志中的 7 张牌均有候选和固定费用，6 张直接命中揭示卡号。第 592209 行揭示的 `TLC_452t26` 是泰坦考据学家欧斯克 `TLC_452` 在手牌中获得泰坦技能后的形态，生成时的 6 费候选含可收藏本体。以日志记录的生成方职业执行 Firestone 的候选函数，6 攻与 8 攻同名集合一致，4 攻只差 Q25 禁配的克苏恩的子嗣 `BE_014`。
- 对手已使用行有 4 次对应的结算样本，其中 5 张结果离手后仍可查询。共用历史入口另外核对癫狂元素 12 张、似曾相识 3 张离手后的候选。

### 操控时间与游侠队长奥蕾莉亚的重复发现

- Firestone 514622–514638 给操控时间 `TIME_857` 两次过去奥术法术发现及固定减 2，526037–526051 给游侠队长奥蕾莉亚 `TIME_609t1` 按职业发现法术，希尔瓦娜斯与温蕾萨的前置决定额外次数。HearthMate 已把这两张接入原 345 条之外的共用手牌入口。操控时间沿用过去系列和 Q26 同名排除，奥蕾莉亚的额外发现各自按游戏给出的入手实体登记。两张都按公开来源、生成方职业和实际打出序号保留候选。
- 11 月 5 日的标准日志有 7 张实际入手牌，旧手牌入口均无候选。操控时间的 4 张在入手时已有公开来源，均显示减 2，候选各 52 张。奥蕾莉亚的 3 张在入手后 2 行收到对应 `DISPLAYED_CREATOR`，确认时给出 43 张猎人法术。7 张揭示卡号都直接命中两端候选。HearthMate 的已使用行按 4 次实际打出核对，候选与各次入手相同。回放日志 build 为 255790，候选对照卡库为 256589。
- 用 Firestone 安装包的两处原函数及 HearthMate 原生池比对 11 职业、四种模式基线。奥蕾莉亚四种各 11/11 个职业的同名集合相同。操控时间四种各 4/11 相同，其余 7 职业差异仅是 Q26 排除的当前标准同名旧版奥术智慧、法术反制、符文宝珠、奥术射击。Firestone 的过去池走排名狂野与标准系列差集，因此该池可在竞技场赛季未知时按已确认版本的卡库查询。奥蕾莉亚在竞技场仍使用可靠的赛季池。实际狂野、竞技场与游戏窗口同屏待验收。
- 原 345 条统计口径不变。

### 高弗雷找回爆牌与伊莉达从虚空取回

- Firestone 41692–41712 在高弗雷的未知手牌上保留未知，59455–59489 通过专用特效识别触发者，76186–76210 用 `COPIED_FROM_ENTITY_ID` 关联爆牌的展示副本。11 月 2 日的 6 次找回均有公开展示副本，明确指回后来入手的实体。HearthMate 在同控制者的监控触发块内，核对特效目标及副本的创建者和复制来源。6 张在入手时显示的卡号均与之后揭示一致，费用显示减少 1。没有一致的公开副本时保留未知牌名。
- Firestone 81178 的虚空选择器按 `receivedFromTheVoid` 展示来源。11 月 4 日伊莉达战吼把 21 个原牌库实体移到暂存区。后续的虚空触发块和专用特效确认其中 10 个原实体回到对手手牌，8 张之后揭示，2 张留在手里。10 张入手时均只显示来源，继续按原牌库实体记账。
- Firestone 250188–250202 另外有虚空和高弗雷两个专属区块。HearthMate 已接入双方可折叠的虚空区块。Firestone 364734–364784 在效果结束后从暂存区搜集虚空牌并清空牌库视图。HearthMate 按专用特效后的同控制者 `DECK→SETASIDE` 逐实体归属。11 月 4 日第 37063–37116 行记到 21 张进虚空，游戏当时的牌库还有 1 张，保留该计数。第二次战吼（42260 行）没有移走任何牌，原有 17 张继续留在虚空。10 张陆续取回后余 11 张，虚空取回时牌库数字没有重复扣减。
- 虚空状态随动作检查点回滚。重连逐实体与当前快照核对，快照确认仍在暂存区的旧成员才回到区块，计数写为「已确认」。生产解析回放核对了两次实际战吼和 10 次取回。另用这局实体做了合成重连与回滚事件，Chromium 核对了对手未公开数量、折叠期间更新、键盘展开、我方已知牌行和空区块收起。实际重连、同屏及我方虚空实战仍待验收。
- Firestone 3132–3205 和 42065–42083 从已爆牌扣除可确认取回的牌，隐藏取回实体时可能需要等牌名揭示。HearthMate 的「高弗雷待取回」区块读取监控实体的 `TAG_SCRIPT_DATA_NUM_2`，以同监控创建、公开展示副本的 `COPIED_FROM_ENTITY_ID` 和实际仍在暂存区的目标识别逐张牌。支持暂存实体显式复制已进墓地的原牌。证据不足的部分只计张数，同名牌逐实体核算。取回使对应实体离开区块，计数归零即收起区块。
- 11 月 2 日的两局标准记录有 12 次有效队列更新和 6 张取回。实体 140 先取回时队列由 2 变 1，留下实体 142；随后 170 加入并先于 142 取回。6 张的队列身份与之后的揭示一致。已构建的 Chromium 悬浮层核对了真实对手队列、折叠后的数量更新、未知张数、与虚空并存，以及模拟我方区块。实际重连、我方与跨控制者样本及游戏窗口同屏待验收。
- Firestone 41963–42063 还把两类存量用于相关牌和机制可用性判断，待逐消费入口核对。常规抽牌计数仍使用游戏报告的牌库区。
- 两份标准实战日志通过生产解析器和追踪器回放。Chromium 使用回放生成的牌面数据，确认对手侧栏和牌背均显示取回图标、对应中文提示，并继续隐藏未揭示的虚空手牌。游戏窗口同屏仍待验收。

另复跑 11 月 14 日 `255790` 标准天梯公开 XML。监控实体 75 的九次特效各指向一个实际入手的实体，九张公开历史副本逐一给出卡号。使用 `258741` 中英文卡库的生产回放均读回九笔同侧取回、18 次队列更新及九条减 1 费标记。其中五张后来亮牌时的实际费用也与减费一致。原记录在取回瞬间未公开实际费用。双语卡表核验范围内的高弗雷、监控及产物牌面一致，另用四组 `258741` 受控回放核对了入手前后实际 `COST=3` 优先显示。官方确认萨维斯与末日女武神从牌库取牌也能触发，返回时保留强化。当前版本跨牌库来源仍待实盘。 [同侧原局和回放](../target/codex-firestone-continuation/actual-evidence/dec3-generation-rebuild-drift/godfrey-validation.json) · [实际费用受控回执](../target/codex-firestone-continuation/actual-evidence/dec3-generation-rebuild-drift/godfrey-258741-cost-probe.json) · [双语牌面](../target/codex-firestone-continuation/actual-evidence/dec3-generation-rebuild-drift/godfrey-card-version-check.json) · [暴雪答复](https://www.reddit.com/r/hearthstone/comments/1tux9zu/comment/oqk3sph/) · [36.0.2 热修](https://us.forums.blizzard.com/en/hearthstone/t/3602-hotfix-patch/163357)

### 喷火器和修补的超负荷运转

- Firestone 520235–520242 固定识别喷火器 `BE_552` 的超负荷运转 `BE_553t`。530583–530596 按修补 `BE_553` 的创建顺序区分拼装随从与超负荷运转，7128–7135 查询拼装组件。HearthMate 用同控制者结算的机械入手特效及公开创建者确认固定牌。修补的拼装随从按同次结算的 `ASSEMBLE_TARGET` 精确确认，手牌候选只给拼装分组。已使用的喷火器给固定牌图，修补给主卡、次卡与超负荷运转三个分组。
- 11 月 5 日标准日志覆盖喷火器两次触发（620390、623542）及修补两次结算（540039–540061、623340–623362）。4 张固定牌的识别与之后揭示的 `BE_553t` 一致。两个拼装实体的揭示主卡 `BE_550`、`BE_900` 和公开选择的组件 `FIR_953`、`CORE_TRL_900` 均在对应分组。Chromium 核对了修补已使用行的三组卡图、拼装手牌的两组候选与固定牌的卡图。
- 使用 256589 卡库和安装包原函数执行猎人的四种模式基线。固定产物相同。Firestone 推测入口使用跨职业统计合并的组件清单，标准、狂野、普通竞技场、地下竞技场按卡名分别为 132、135、89、73。HearthMate 沿用 Q3 的生成方职业切片和模式合法性，分别显示 65、65、48、43 个次卡组件，均在这次 Firestone 合并清单内。两张公开选择的组件也都在 Firestone 的标准候选内。狂野、竞技场、重连及游戏同屏待实战验收。

## 11 月 11 日记牌器对照截图

- 起源大厅 `BE_183` 的 Firestone 规则见 521247–521254。使用 `Hearthstone_2026_11_11_21_58_30/Power.log` 回放到第 11867 行，HearthMate 的对手已使用行详情返回 38 张标准模式的 8 费随从，包含同一结算实际召唤的泰坦猛击者 `BE_733`。打出前同一对手查询未获对局上下文。
- 将这份回放结果接到已装配的 WASM 悬浮层做一次 Chromium 场景核对。点击起源大厅触发 `side: opp` 的详情请求，打开第一页 9 张卡，直接翻到第 2/5 页，关闭按钮可用。读取了该行的紫色底、卡图地址、14 px 浅色卡名。拖动显示标记下区域框节点数为 0。同屏实战仍待复核。
- 全屏悬浮层原先在锁定时将所有普通点击透传给游戏。新版只为可见的已使用牌列表和打开的卡图面板上报独立点击区域。使用同一张起源大厅回放检查锁定状态，已使用行接收命中，标题区域透传，卡图可翻页，关闭后点击区域缩回列表。拖动区域框节点数为 0。
- 桌面程序在 22:28 完成构建，内嵌已装配的主窗与悬浮层。
- 11 月 12 日 02:02 调试版将点击面板更新为来源卡大图和连续滚动的候选网格，宽处并排，窄处上下排列。使用上述同一回放及两张实际中文整卡图核对 Chromium：锁定点击打开 38 个候选位，来源卡和首张候选成功解码，能滚到最后一张，关闭后只剩已使用牌的点击区域。解锁拖动记牌器实测移动 65 px，拖动中的校准区域框为零。炉石同屏实战待验收。

### 点击出牌行时的历史候选

- 生命仪式 `DINO_426` 在 11 月 5 日标准天梯两次结算中，分别把无面复制者实体 100、凯洛斯的蛋实体 96 放进手牌，再召唤同名的实体 101、98。手牌入手在第 185133、212854 行，召唤在第 185193、212910 行。第 185172、212890 行将「延续生命」附魔指向场上副本，第 185187、212904 行把副本攻击设为 2。Firestone 526770–526781 的标准牧师池与 HearthMate 同为 67 个卡号，六个公开选项全部命中。
- 两次原始结算都来自我方，回放切换观察席位来核对对手已使用详情。旧版只列出召唤，卡图数据沿用印刷身材。现在已公开入手按同控制者、创建者和出牌序号登记，召唤保留入场时公开的攻血。附魔和未选牌不计入实际结果。注入冲突的 `DISPLAYED_CREATOR` 后只撤销入手归属；同名入手牌后来打出也不改原召唤的 2/3。Chromium 点击出牌行看到 1 张实际召唤（卡图下标 2/3）、1 张已揭示入手、67 张候选。真实对手视角、游戏同屏与竞技场待验收。

- 新增「当次实际召唤」卡图组。要求新上场随从的 `CREATOR` 指向同方来源实体，并与该来源自己的 `PLAY` 序号和当时效果块吻合。按随从实体保留顺序及数量，两名同名炮手各显示一张。同名来源再次打出时，已使用行转到新动作。牌库拉出、墓地复活、重连快照和回溯重放不计入。已有生成候选保持可查。
- 九份构筑日志及一份历史地下竞技场日志的生产回放捕获 276 次对手出牌、86 个来源和 422 个召唤实体。28 次后续同名出牌替换了前一次的结果，其中 3 次新动作没有可确认的直接召唤。此批捕获的直接召唤来自标准与狂野。原 345 条中，生命绽放 `MEND_042` 在 11 月 5 日第 290433、290460 行召唤 `TLC_810` 和 `EDR_978`，野兽绊索 `JAIL_879` 在第 636499 行召唤 `EDR_493`，三个结果均命中两端主池。钩手拖曳 `CAP_105` 七次各召唤两名炮手，Firestone 521647–521657 同样把炮手作为固定结果加入动态详情。这些炮手不进入发现海盗候选。
- 用 11 月 11 日起源大厅回放将实际产物与候选送入已构建的悬浮层。Chromium 中锁定点击命中，第一组是泰坦猛击者，第二组保留 38 张候选，面板可滚动。浏览器请求了 `BE_733.png`，离线夹具缺整卡图时显示正确卡名。主窗、悬浮层与 05:30 Windows 调试版已构建。竞技场的同类直接召唤、游戏同屏和整卡图仍待实机验收。

- 原先癫狂元素和似曾相识的出牌行从对手当前手牌读取候选依据。生成牌打出后，条目随即被移除。解析器现按来源实体与自身 `PLAY` 块编号关联生成记录，跟踪器保存当次的公开攻值或我方手牌快照。似曾相识取最近一次。癫狂元素与奥拉基尔保留此前已确认的不同攻值，并按最近一次、此前分组显示。
- 标准对战中有 12 次对手癫狂元素入手且离手，揭示的卡都属于当次候选。其中三次为 5 攻，每次 37 张 5 费法术。例如 `2026_11_10_21_10_55` 第 40791 行生成实体 171，第 40814 行发布源牌实体 19 的打出，第 41043 行揭示并打出 `MEND_502`。从出牌行查询，揭示前后仍是同一池。
- 11 月 5 日标准对局从第 567135 行开局。对手先以 2 攻打出实体 9，生成实体 116，随后以 5 攻打出实体 29，生成实体 201。两张产物在第 573408、585810 行揭示为 `CAP_802`、`END_023`，均在各自候选中。21:46 Windows 调试版保留两次记录。用真实日志回放驱动同版悬浮层，点击聚合行显示「最近一次 · 5 攻」37 张与「此前 · 2 攻」127 张，逐卡与两次单独结算一致。历史分组仍待炉石窗口实战。
- 11 月 13 日复查发现，癫狂元素和奥拉基尔的攻值结算记录没有实际产物字段，公开打出后只剩候选。现按来源实体、`PLAY` 序号和产物实体保存已揭示身份。奥秘移入场上时保留来源证据，揭示前仍隐藏身份。11 月 2 日标准对局中，冰冻陷阱实体 133 与秘法误导实体 197 分别在第 226575、537665 行公开，盖下时不进入实际产物，公开后各归原癫狂元素。11 月 5 日第 585810 行回放中，本次是 `END_023`，此前是 `CAP_802`。
- 11 月 5 日第 592209 行，奥拉基尔生成的实体 219 公开为泰坦考据学家欧斯克的 `TLC_452t26`。第 592230–592232 行确认两种创建者标签均为实体 31，变形前的 dbfId `117956` 对应 `TLC_452`。详情按公开的原卡显示欧斯克，保留 6 攻的候选。四份标准 Power.log 定向回放中，两张来源共有 19 个可关联入手实体，17 张后来公开，旧版详情均为空，新版 12 张癫狂元素及 5 张奥拉基尔产物全部归到对应出牌。19 个来源快照的候选逐张一致。同屏和竞技场结算仍待实机验收。
- 21:49 狂野练习局中，2 攻癫狂元素实体 17 提供力量展现 `BE_559`、征服者战旗 `REV_931`、亵渎 `ICC_041`。三张都出现在悬浮层的实际发现列表，并命中两端候选。亵渎实体 84 入手时为 0 费，回合结束后恢复 2 费，原生手牌和记牌器都读到了变价。实机悬停显示 483 张。首次回放未绑定排队牌表，职业回退多纳入了三张受灌注前置约束的牌，即不测之变 `END_000`、圣光护盾 `EDR_264`、守护巨龙之拥 `EDR_231`。加入本局 `Decks.log` 后，HearthMate 为 483 张，Firestone 原函数的 512 个卡号合为相同的 483 个卡名。
- 似曾相识有 4 次入手样本，3 次后续揭示并离手。两次揭示为原候选中的牌。另一张是 `2026_11_10_21_10_55` 第 5267 行的实体 97，第 9153–9154 行出现艾雅变币特效并明确指向实体 97，第 13881 行公开的身份已经是 `JAIL_504t`。回点似曾相识保留原始四张候选。
- 11 月 13 日将公开结果接到似曾相识的已使用详情。核对冻结的手牌候选、公开创建者、原出牌序号及产物实体。11 月 4 日的实体 269 在第 25975 行公开为钥匙专家阿拉巴斯特，11 月 11 日的实体 107 在第 25643 行公开为烈焰震击。两张各列入原动作的实际产物。11 月 10 日变币的实体 97 和未公开的实体 185 都没有被当作已揭示产物。隐藏的复制奥秘走同实体的奥秘揭示路径，现有日志尚无这个场景的样本。
- 对四个入手时的我方手牌快照直接执行 Firestone `DejaVu.guessInfo`（518129–518135）、`entityPool`（23686–23713）和 `dedupeRelatedCards`（483551–483570）。11 月 4 日的手牌有钥匙专家阿拉巴斯特实体 253、255，Firestone 返回 8 个实体，原 HearthMate 将这两张合为一个候选。03:11:36 的 Windows 调试版按目标手牌实体冻结候选，暗牌悬停与已使用详情均返回 8 个卡位、两张阿拉巴斯特，离手后还能查询。四组两端候选卡号及出现次数一致。浏览器夹具的本机 Chromium 调试端口连接被环境拒绝，未取得这次卡图截图。仍需实机核对同屏和带拼装或附魔的手牌快照。
- 11 月 10 日标准天梯中，对手先后在第 5272、14499 行完成两次似曾相识，来源分别是实体 37 和 30，产物是 97 和 185。我方在第 12082 行也打出一次，始终独立处理。旧版第二次出牌后只能查最近的 8 个卡位。新版保留此前的 4 个卡位，两次快照均与 Firestone 原选择器逐项相同。第一张后来公开的是变更后的玉莲幸运币，未加入原结算的实际产物，第二张在采样时仍隐藏。以该回放驱动已装配的悬浮层，锁定时点击对手已使用行，显示最近一次 8 张、此前 4 张，可用关闭按钮收起。10:05:15 的 Windows 调试版已构建并启动。较早产物在第二次之后以原身份公开、以及本场景的双端游戏同屏仍待实盘取证。
- 奥拉基尔，风暴之主接入同一攻值快照路径。六份日志里没有录到可用于对手出牌行核对的生成结果。11 月 12 日 01:04 已构建 Windows 调试程序，现场同屏、狂野及竞技场仍需样本。

- 将同一动作的职业记录接到共用生成池。对手结算产生的隐藏手牌需要由 `DISPLAYED_CREATOR` 或确切的 `CREATOR` 实体确认，并和来源自己的 `PLAY` 序号匹配。点击同名已使用牌时读取最近一次打出的生成方和对方职业。原 345 个来源中有 344 个的过滤条件符合这个记录方式。蔽影密探 `CATA_614` 仍按当次结算职业走专用入口。当前费用、实时手牌和出牌历史等条件各自使用相应的实战证据。
- 六份原始 `Power.log` 中，17 个来源有 60 次可连接到对应出牌动作的隐藏入手。60 次的已使用详情和入手详情候选卡号集合均一致。另从中选出 13 个查询职业会改变候选的来源，注入英雄换职业事件，13 个来源的已使用详情均保留原候选。炽焰祈咒 `CORE_GIL_836` 保留核心版卡号，烬鳞雏龙 `FIR_927` 在原有分段里读取历史职业。两处分别验证 155 张与 41 张。11 月 12 日 04:44 已构建 Windows 调试版。原始样本在入手时未携带可直接确认的 `CREATOR`，该入口与游戏窗口同屏仍需实战核对。
- 蔽影密探的 Firestone 候选函数见 527628–527654。其查询读取来源实体当前的 `TAG_SCRIPT_DATA_NUM_1`，缺失时退到英雄职业。HearthMate 已使用详情现在按实际 `PLAY` 序号保存当时的职业标签。九份日志有 22 次真实我方出牌，15 次带标签，7 次无标签。把这些事件换到对手投影视角，15 次的已使用候选均包含当次三张实际选项，注入来源标签变化后均保留原池。7 次无标签的已使用详情保持未知。我方选项预览仍可用同次公开选项的共同职业。对手现场公开标签和同屏显示仍待验证。11 月 12 日 04:53 调试版包含这项和时间线提示修正。

### 阿克蒙德的当次候选与实际召唤

- 历史普通竞技场原局的元数据是 `210640 / GT_ARENA / FT_WILD`，赛制由 `GT_ARENA` 确认。第 26188 行开始打出阿克蒙德 `GDB_128` 实体 349。此前六张参考候选均有同侧打出和生成记录。燃琴小鬼 329、杂耍小鬼 351、凶恶的入侵者 357 由基尔加丹的传送门 325 创建，融合独奏团 140、基尔加丹 240、变异生命体 242 由三次恶魔交易创建。阿克蒙德 349 本身也是该传送门生成。 [原始对局](https://hsreplay.net/replay/C9hZSEyPhNMUF9pjjhHstk) · [转换日志](../target/codex-firestone-continuation/actual-evidence/dec3-archimonde-origin/archimonde-210640.power.log)
- 同次战吼实际新增五个同侧随从，分别为 `WON_365` 599、`GDB_226` 600、`ETC_409` 601、`JAM_032` 602、`GDB_145` 603，创建者均为 349。结算时阿克蒙德与已有的一个随从占两格，余五格被这五只填满。变异生命体仍在六张参考候选中，其旧实体只有抑制语音标记，未观察到新召唤实体。34.6 官方将阿克蒙德由 7 费 7/7 调至 6 费 6/6。两版双语卡表中的阿克蒙德战吼和种族一致，日志显示该实体当次实际为 17/17。 [34.6 官方公告](https://hearthstone.blizzard.com/en-gb/news/24242740/34-6-patch-notes) · [双语版本差异](../target/codex-firestone-continuation/actual-evidence/dec3-archimonde-origin/card-version-diff.json)
- 用 `258741` 双语生产卡库分别复跑原记录席位和同事件的对手详情投影。修前打出后从六张增加到七张，新增项是刚打出的阿克蒙德。现以实际打出动作保存该次之前的候选，两种语言均恢复六张，五个实际召唤仍可独立读回。双语四模式 48 组受控回放覆盖已有候选、已知为空、来源未知与两种分批。后续符合条件的恶魔进入手中下一张的预览及下一次出牌，历史候选保持原值；较早打出的生成版阿克蒙德仍可进入后一次候选。`37.2` 直接原局及 Q13.1 的偷取和变形资格继续待证。 [实盘复跑与受控回放回执](../target/codex-firestone-continuation/actual-evidence/dec3-archimonde-origin/observations.json) · [生产入口回归](../crates/hm-core/tests/origin_history.rs)

### 似曾相识面对单张已拼装手牌

`TIME_039`（DBF 120647）在 255790 与 258741 中英文均为 1 费潜行者法术，发现对手一张手牌的复制。35.0 已移除这张法术早期的额外减费。暴雪 37.2 公告修复了面对单张拼装牌时可能卡住的问题。 [35.0 牌文调整](https://hearthstone.blizzard.com/en-us/news/24267727/35-0-patch-notes) · [37.2 修复](https://hearthstone.blizzard.com/en-us/news/24316976/#bug-fixes) · [两构建牌面](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/cards-version.json)

- 受控输入让对手只有一张已拼装手牌 70，复制选项 71 的两段 DBF 明确为 102221（核心锈烂蝰蛇）和 131157（萨恩诺斯巨兽）。修前解析已保留两段，发现面板回包只给基础牌名，`assemble` 为空。修后 `Tracker::discover_vm` 复用已完成拼装的组合名和中英文两段牌文，通过现有发现契约返回。该选项保持单张、实体 71 和 `CORE_SW_072`，不会被标成尚待选取的某一半。选中后同一实体 71 从选项区进入手牌，原牌 70 仍留在对方手牌。 [修前回执](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/probe-before.log) · [生产视图](../crates/hm-core/src/tracker/mod.rs) · [定向回归](../crates/hm-core/tests/r12_rule_data.rs)
- 258741 双语四模式通过 8 组已完成拼装和 8 组普通单选。另一视角的 16 组分别覆盖单张候选和两张同名手牌。对方的实际暗选项不公开，同名候选按实体保留，目标牌离手后快照保持，产物公开时归回原次施法。168 项发现、来源与牌面规则回归、4 项发现面板原生测试及严格 Clippy 通过。 [本方选项与入手](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/production.json) · [对手视角与历史回放](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/history-production.json) · [定向测试](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/focused-tests.log) · [面板测试](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/discover-hud-tests.log) · [Clippy](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/clippy.log)
- 两局 `255790` 标准原始日志提供四次实际施法。11 月 26 日的 14、37 分别实选并收到 85、146，目标手牌快照分别有三和五个实体。第 55086 行实体 146 公开为 `CATA_565`，两种语言回放均归来源 37。11 月 15 日的实体 127 同样晚到揭示为 `CATA_565`，第二次施法后仍保留在此前的产物区。这四次均未记录对手手中仅有一张已拼装牌。37.2 同次施法、公开组件和实际入手的原局仍待核验。 [原始片段出处及行号](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/native-sources.json) · [255790 双语回放](../target/codex-firestone-continuation/actual-evidence/dec3-deja-vu-assemble/history-production.json)

### 公开发现选项与入手后的职业证据

- 11 月 1 日归档第 337942–337945 行，蔽影密探实体 61 的三张公开选项都属于萨满。第 338041 行关闭选择，第 338062 行同一选项实体 98 才进手。旧入口在这段间隔后丢失公开职业。现在解析器把选项留在来源自己的效果块，要求实际入手的实体和卡号都在该批选项中，且控制者一致。只在两张或更多公开法术能唯一确认职业时保存。已使用详情按实际打出序号读取，回手后的新出牌需要新证据。
- 十份日志共找到 49 个共用来源的 552 条公开创建事件。按卡面和结算剔除 91 个附魔、20 个钩手拖曳的固定衍生、16 个黑暗之赐代理、5 个抉择或拼装输出及 2 个独立亡语，剩 418 个主池产物。蔽影密探修正后命中 417 个，比修正前多 9 个。后续接入裂魂者开局复制证据，预言师第 240171 行召唤的奥卓克希昂也命中，原 418 个样本全部命中 HearthMate。Firestone 的同赛制、英雄职业基线仍为 392 个，26 个差异分别是蔽影密探 24 个异职业法术、沙库尔 1 个第三职业随从和奥卓克希昂。给 Firestone 同一份开局复制证据后也能匹配奥卓克希昂。蔽影密探的基线未输入每次结算职业。历史地下竞技场仅有六条固定衍生，公开发现选项仍见独立的 36.4 回放列。
- 将 22 次真实我方出牌投影成对手视角，七次无职业标签的出牌现在都能依据公开选项返回 36 张萨满法术。22 次的候选均包含全部公开选项，追加不同职业标签后已使用详情保持原候选。11 月 12 日 09:12 Windows 调试版已构建。对手暗选项与无标签同时出现时仍保持未知。当前竞技场和炉石窗口同屏仍需实战验收。

## 构筑个人留牌统计

- Firestone 97740–97770 将社区牌表和个人对局分别取样。HearthMate 在战绩版本更新时按牌表指纹、标准或狂野、对局队列建立统计。逐牌优先同对手职业与先后手，再尝试只同对手、只同先后手、同牌表全样本。悬停标注实际命中的范围。留牌率按起手出现张次计算，保留了同一局出现两张同名牌的两次决策。留牌后的胜负按局计算，平局不计入分母。
- 起手格单独显示「我的留牌率」和样本次数。个人样本单独显示时没有建议徽章。云端与个人都没有当前起手的统计时，原因提示说明实际缺的是哪一类样本。
- 用生产战绩服务打开本机活动战绩的临时副本。6 条活动战绩中，所核标准天梯先手对潜行者的一局为弑君者、卡多雷女祭司、殒命暗影提供各 1 次起手记录，三张都留下。定向回归覆盖同一分享牌表的识别、先后手分桶、对手回落、标准和狂野隔离、天梯与休闲隔离。Chromium 渲染了这三格和悬停计数，无整排原因胶囊或建议徽章。
- Firestone 精确云端牌表请求位于 96517、96840–96880，键包含归一化牌表、赛制、段位与窗口。HearthMate 当前构筑端点包含原型总览与职业原型详情。精确牌表响应结构及原型回退顺序仍待核对。

## 公开环境卡组的原型归属

- Firestone 19.3.2 96840–96880 请求精确牌表统计，98082–98090 依次查原型对阵、精确牌表对阵、原型总表、精确牌表总表。现有 HearthMate 原型识别只比较卡牌 ID 交集。用 256589 卡库、已缓存的标准传说至钻石末补丁榜与原型明细复算主牌列表，1,513 套中 334 套与榜单原型相同，92 套会选到另一原型，1,087 套会回落聚合。这个复算使用同一时点的缓存，未执行线上请求。
- 已缓存环境榜时，HearthMate 用赛制、段位、时间窗对应的榜单按牌表指纹核对英雄、卡牌数量和备牌。同牌表有单一原型时优先取该原型明细，无可用原型数据时可回落聚合。牌表指纹也参与刷新键，换同名牌数量后会重新选数据。现有原型详情请求仍只包含公开原型编号及切片条件。
- 用本机缓存运行生产取数代码。36,218 场的 `nzoth-warrior` 从聚合改为原型 4790，命中先手对法师切片，有 50 张牌提供留牌率。1,791 场的 `pirate-warrior` 原本误用原型 4790，缓存缺原型 750 的明细时现回落聚合。定向回归覆盖精确命中无需原型总览。22:49 完成桌面构建。
- 精确牌表接口的请求尝试被自动审批拦截。自动审批指出命令会把从本机缓存读取的具体牌表发往外部 AWS，涉及本地数据外传。已完成以上离线核对。精确牌表接口响应仍未核实。

## 11 月 11 日对局生成归属复查

- `Hearthstone_2026_11_11_21_58_30/Power.log` 第 16375–16376 和 16781–16782 行各为蛙生 `JAIL_EVENT_100` 同次发现的两步日志。两次完整的三选一全部落在标准候选。第 7136、8831、13062、20141 行的血色斗士 `JAIL_328` 共四张隐藏生成牌，揭示身份全部在原候选，入手时均标为减 2 费。四张属于 345 条共用规则的新增实战样本。
- 似曾相识 `TIME_039` 的牌面是「发现对手手牌中一张牌的复制」，Firestone 518126–518137 使用对方手牌实体列表。第 25557–25558 行中，隐藏手牌 107 的公开创建者和结算块均指向似曾相识实体 66。HearthMate 现在把该结算时我方手牌存到实体 107 上。悬停该手牌或点击对手已使用行都可看同一候选。回放返回癫狂元素、奥拉基尔，风暴之主、末世特使和烈焰震击。第 25836 行揭示实际结果为烈焰震击。
- 同一日志扫描到 28 次匿名入手。24 张在日志中后续可核对身份，其中 5 张有候选并精确命中，6 张由现有永恒宝箱路径提前确认是玉莲幸运币，另 13 张待逐类核对。待核项包括致命贿赂和玉莲帮荷官各 1 张普通幸运币、艾雅结算的 3 张玉莲幸运币、导航员伊莉斯的 2 张地标及其地标的 4 张生成法术，另 2 张揭示为飞龙机动或其分支。地标部分须先核对能公开证明具体组件的标签与结算，组件 `TLC_100t13`、`TLC_100t23`、`TLC_100t33` 的公开牌面分别减 1、4、7 费。余下 4 张没有可核对的揭示。修改前存同名 `-before.json`。

### 第五回合的四张玉莲幸运币

150 份压缩回放中，`bd423db1bd` 第 12961 行同时满足标准天梯、对方 20 血、1/5 法力、连续五个 3/3 至 7/7 青玉魔像和八张手牌。按从左到右的实际位置，第 1 张起手，第 2 张第二回合入手，第 3 张由似曾相识复制。第 4～7 张为永恒宝箱生成的玉莲幸运币（实体 189～192），第 8 张来源是梦魇供能。同一批的 193 在第 12961 行离手，189、190、191 后来各自揭示为 `JAIL_504t`，192 作为币的依据是已确认的艾雅替换和永恒宝箱的固定产物。它后来被尤格-萨隆的崛起变形。第 18382 行仍为玉莲幸运币，第 18385 行同一实体已撤销币标记并显示未知法术；第 18911 行才公开新身份赤红汲取。回放帧含完整手牌、位置、场上随从和法力。

此前工作树在七张以上的拥挤布局中只保留费用，前端把已知的升级币统称为「幸运币」。现在四张均显示「0 玉莲幸运币」，后手币在拥挤布局也保留名称。胶囊量宽使用对应手牌实际显示的币名、费用和回合。1920×1080 与 1366×768 两种视口中，第 12961 行的八枚标记均无重叠。主播模式仍收起具体升级名称。实测来自将生产回放帧送入装配好的悬浮窗，不包含炉石与 Firestone 同开。

另一个问题发生在 `3845710954` 的实体 22。第 2218 行从牌库匿名入手，第 6164 行打出时才公开皮肤 `BAR_COIN2`。第 6195 行标明殒命暗影是变形前的身份。解析器在第 6257 行已发出带皮肤卡号的 `COIN_CARD=1`，但手牌投影还在等延迟到第 6293 行的出牌事件。现在投影读取同一实体的公开幸运币卡号。未知入手阶段仍未标币。150 份归档中共定位到 148 个对手币实体首次具名的区域或揭示事件，141 个事件前仍有手牌槽，修复后这 141 个槽当时均有币标记。其余 7 个实体首次具名时已在墓地。前后逐事件比较只改变实体 22 的两条手牌观测。再从已标币的一端检查，157 个实体中 141 个有对应币身份，15 个后续没有具名记录，另外 1 个是上述先变形再揭示的实体 192。

尚缺狂野和竞技场中同类升级币的现场显示证据。

### 匿名入手的五张幸运币

- 对 256589 中文卡库单独复核普通幸运币的卡号识别。以中文同名且类型为法术筛出 65 张，现有识别条件与这 65 个卡号一致。同名的附魔和冒险英雄技能均被排除。在 150 份压缩回放中，143 份公开过至少一个普通幸运币卡号，合计出现 26 种。这里统计的是日志里公开的卡号，识别匿名手牌还需按每张实体的入手和揭示时间核对。
- Firestone 80931–80951 在入手时用 `COIN_CARD`、参考库的 `isCoin` 或皮肤卡号识别普通币，并沿用已经确认的艾雅版本。本局 5 张币的匿名定义均先公开 `DISPLAYED_CREATOR`。HearthMate 结合确切的结算实体和固定造币效果标记这些牌，普通币先显示经典币卡图，后续公开皮肤时再替换。致命贿赂 `CATA_EVENT_402` 的实体 134 在第 28592 行标记，玉莲帮荷官 `JAIL_720` 的实体 151 在第 31141 行标记。两张随后均公开为 `MUDAN_COIN1`。
- 玉莲帮主 `JAIL_504` 结算由实体 46 发起，第 31482 行的入手特效后依次生成实体 156、157、158。回放在第 31489、31495、31501 行只标幸运币，具体版本为空。第 32284 行公开的同次结算币确认了 `JAIL_504t`，随后给三张仍在手里的币补上玉莲版本。三张后来分别在第 32516、32635、32762 行公开，版本全部吻合。
- 同一份回放的 24 张可核对身份中，5 张命中候选，9 张在揭示前给出确切卡号，2 张在皮肤揭示前给出普通币。剩余 8 张为伊莉斯相关 6 张、飞龙机动相关 2 张，另有 4 张未揭示。旧样本同时复核了艾雅的 5 个公开变币目标、永恒宝箱的 6 张入手币和荷官变币样本。
- 卡面核对覆盖了其他固定造币来源与给币方向。`MIS_706` 会在四种杂物之间随机，`GVG_028` 的赠币是有独立卡号和额外限制的 `GVG_028t`，`CATA_200` 会改变已有手牌身份。这三种效果需要各自的实体证据才能在隐藏时给出具体结果。

### 古神的眼线和灰尘兔

- 古神的眼线 `CATA_200` 的战吼指定一张己方手牌，将它变成幸运币。Firestone 70071、77313–77315 根据公开创建者变化更新原手牌。HearthMate 还比对当前 `POWER` 块的来源、指定目标和控制方，保留原实体和入手回合，同时清掉旧身份的费用、词条和候选。普通币先用经典币图，公开时更新皮肤。若当时已有同方艾雅变币的证据，沿用已确认的版本。卡牌详情同时可查看固定衍生幸运币。
- 11 月 4 日第 8294、20625、127340、132889、242980、275942 行和 11 月 2 日第 387165 行的七个目标都在身份揭示前标为幸运币，其他手牌逐项一致。三张立即显示已确认的玉莲版本，三张先显示普通币再揭示皮肤。第 387165 行的币先显示普通币，之后同方于第 400423 行打出艾雅，再揭示玉莲版本。将第 8290 行目标改为另一实体后，第 8294 行保持未知。
- 灰尘兔 `MIS_706` 的战吼和亡语共享四张固定候选。现版牌面及 Firestone 539732 一致，依次是幸运币、石头、香蕉和邪恶短刀。四张都经生产候选入口返回。现有日志没有灰尘兔匿名产物的揭示样本。贸易亲王的两种产物仍待按接收方核对，见 `bug.md`。11 月 12 日 16:54 Windows 调试版已包含以上修正。战网窗口可见，桌面操作授权超时，本轮未进入同屏对局。

### 加里维克斯的法术复制与专用幸运币

- 256589 卡文确认加里维克斯 `GVG_028` 收到对手施放法术的复制，施法者收到 `GVG_028t`。这枚币本身不会触发加里维克斯。Firestone 60544–60545 的创建者回查直接返回专用币，539055 的静态衍生也登记该卡。HearthMate 从公开的根施法、仍在场的触发实体及接收方判定结果，并按新手牌实体等创建者确认。确认后的专用币使用自己的卡图和名称。复制牌保留当次法术的卡号。晚到的复制来源或创建者若矛盾，撤销推断。
- 在 11 月 11 日真实开局的第 2080 行后注入八种狂野场景。两种有效方向分别显示火球术和加里维克斯的幸运币，币不计为开局后手币。创建者缺失、同名错误创建者、反制、错误复制源、嵌套代施法和专用币本身均没有推断身份。18:59 Windows 调试版已构建。原始对局内的实际触发形态、嵌套代施法和同屏仍待验收。

### 梦想策划师杰弗里斯的三条路线

- Firestone 532826–532836 对三个路线 token 从卡库读 `relatedCardDbfIds`，538264–538266 登记固定名单。按 256589 逐个解析卡号，简便之行 `WORK_027t1` 有 21 张，奢华之行 `WORK_027t2` 和紧凑之行 `WORK_027t3` 各 19 张。HearthMate 用各自固定池显示本体的三组预览。在已使用行中，路线需要由同方 POWER、`CREATOR`、目标实体和原 PLAY 同时确认。同一打出触发多条路线时分别列出。只知道本体时保留三组预览。
- 11 月 1 日 `Hearthstone_2026_11_01_00_45_46/Power.log` 的狂野局，第 12127 行执行简便之行实体 138，创建者与目标均为杰弗里斯实体 39。实体 139、140 在第 12133 和 12139 行公开同一创建者。两张暗牌各展示 21 张候选，原出牌第 12150 行封口后，已使用详情只列简便之行。两张直到该局结束都没有公开牌号。
- 固定路线允许跨赛制生成名单内的牌。奢华之行包含寒冰屏障，进奥秘区时从已确认来源取交集。明确的候选集合缺少可匹配奥秘时该格保持未解析。当前版本另两条路线、竞技场的实际盖下与同屏显示待验收。
- 同一原始日志注入标准、未知轮换的普通竞技场和地下竞技场。三种模式均能按路线显示完整固定池。标准与普通竞技场将奢华之行的暗牌盖为法师奥秘时，只剩寒冰屏障。更换路线目标后，已使用行恢复三组预览，无法匹配来源的奥秘保留未解析。19:21 Windows 调试版已构建，随版规则和语言资源与工作树一致。

### 益智大师卡德加和魔法智慧之球

- Firestone 19.3.2 的 538243、538263、539843 登记 `TOY_373t` 与 10 张固定法术。72681–72682 将该来源的奥秘收窄到法术反制与寒冰护体。256589 卡库确认 10 张均为法师法术，只有 `CORE_EX1_287` 和 `CORE_EX1_289` 带奥秘标签。对手已使用行将战吼装备与智慧球可施放的法术分组显示；智慧球本身显示 10 张。按回合结束施放处理。[暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/103271-magic-wisdomball/)
- 奥秘在该武器的公开效果块中直接入区时，按当前奥秘实体保存来源。确认创建者与武器实体相同后才收窄。武器的回合结束效果没有手牌打出序号，因此不会挂到卡德加或同回合另一张牌的出牌记录上。公开奥秘职业与固定池冲突时，该格保持未解析。
- 以 11 月 11 日日志的真实开局注入六种结算，标准、狂野和赛季未知的普通竞技场均得到相同的十张卡图候选，以及同一实体确认后的两张奥秘。覆盖创建标签随定义到达、稍后到达、缺失、指错来源和地下竞技场的矛盾职业。可见手牌数在武器结算前后一致。19:30 Windows 调试版已构建，待当前客户端真实智慧球结算和同屏显示。

### 复仇的死亡结算与存活目标

- Firestone 71417–71470 对同一死亡批次比较非休眠随从数和死亡数。直接执行解包函数，确认有剩余目标时排除复仇，唯一剩余随从休眠或对手场上全灭时保留。HearthMate 在我方回合的公开 `DEATHS` 块读取实际阵亡和对手另一个随从的生命、伤害与休眠状态。结算封口时须仍是同一在场实体、同一控制方；同根有别的奥秘响应，或死者有亡语、复生可能改变结算时，保留复仇。[暴雪卡面](https://hearthstone.blizzard.com/en-us/cards/1804/)
- 11 月 11 日日志第 14069 行，泰坦猛击者实体 142 阵亡。血色招募者实体 18 当时有 4 点生命上限、2 点伤害且未休眠。将同一段真实结算按狂野候选口径注入一张未知圣骑士奥秘，HearthMate 在第 14074 行封口前保留复仇，封口后排除。休眠、生命耗尽、同根稍后死亡、另一奥秘响应及非死亡移除的五个对照均保留复仇。实际对局没有注入的奥秘，仍待复仇原始触发日志与同屏验收。

### 失时往生的出牌与下一回合死亡

- 执行 Firestone 71456–71464 的原逻辑，确认死亡实体必须有打出记录且 `NUM_TURNS_IN_PLAY=1`。433275 给出数字标签 `271`。HearthMate 保存同一实体这一段在场时间的实际手牌打出回合，死亡时核对标签、控制方和紧接的原始回合号。换边、变形、离场重进和重连快照不继承这份记录。亡语、复生或场位变化可能影响触发时保留候选。
- 11 月 4 日标准日志第 192882 行，癫狂元素实体 54 被效果从手牌拉上场。第 193147 行在场计数为 1，第 194001 行进入墓地。生产解析器确认该次 `HAND→PLAY` 无自己的 `PLAY`。在同一局状态注入真正打出的对手随从后，两种公开标签写法均在下一回合的死亡块封口后排除。缺标签、错回合、离场重进、亡语及同样从手牌被拉上场的五个对照均保留。已有日志的失时往生只作发现选项，尚无该奥秘实际触发样本。
- 20:10 Windows 调试版包含两项自动排除，随版奥秘规则哈希与工作树一致。奥秘条件矩阵、触发索引、规则状态和逐动作排除四项金标通过，未跑无关规则组。

### 哈斯·石酒的奥秘来源

- Firestone 72519–72532 的经典手牌表与 72673–72685 的静态奥秘逻辑合计六张。256589 卡库逐号确认猎人组的误导、豹子戏法、爆炸陷阱、冰冻陷阱、游荡怪物，以及法师组的寒冰屏障。`GIFT_01` 与 `CORE_GIFT_01` 共用这一名单，固定池保留跨赛制卡牌，独立于原始牌库奥秘和普通收藏池生成。牌离手成为奥秘后，按已公开来源和奥秘实体自己的 `CLASS` 取交集，职业缺失时保留两职业的并集，职业矛盾时该格未解析。
- 11 月 11 日的开局注入六种场景。标准法师奥秘只剩寒冰屏障，狂野和地下竞技场的猎人奥秘各有五张，普通竞技场未知职业有六张。原版和核心版、`CREATOR` 和 `DISPLAYED_CREATOR` 均覆盖。潜行者标签冲突、赛季未知且缺来源两例均未给出确定候选数。19:55 Windows 调试版已构建，随版奥秘表校验一致。
- 手中牌位的推断仍开放。Firestone 的邪恶死亡骑士表为空，牧师九个槽位里重复 `DRG_660`，德鲁伊表有十个槽位。暴雪 29.0 也更换过恶魔猎手组的卡牌版本。当前本机缺该战吼的原始结算日志，需要从实际入手顺序、创建者和揭示样本核实，再接逐槽推断。[暴雪 29.0 补丁说明](https://hearthstone.blizzard.com/en-gb/news/24064735/290-patch-notes) · [缺陷记录](../bug.md#哈斯石酒的替换手牌)
- 本轮桌面验收尝试发现已有 HearthMate 主项目窗口，战网窗口处于最小化。Firestone 启动调用未取得可操作窗口，炉石启动等待桌面授权超时。未进入对局，未采集本轮同屏图像。

### 导航员伊莉斯的地标和符文铭文

- Firestone 519054–519061 用起始牌组的不同费用数判定伊莉斯战吼，526962–526980 将三档符文铭文限制为当前职业可发现的法术。解包 433402–433403 确认 `MODULAR_ENTITY_PART_1/2` 的数字编号为 471/472。当前已接起始费用种数提示、对手地标入手候选、公开地标的符文铭文候选，以及对应生成手牌的来源和减费。条件按起始牌表的印刷费用去重。费用未达 10 种时，详情列每种已覆盖费用的一张代表牌。起始牌表不可靠时保留未知。
- 对局第 64564、64752 行创建实体 214、225。当两张牌仍隐藏时，伊莉斯公开来源可确认，两张都显示三档地标候选。第 64809–64810 行公开了实体 225 的符文铭文和筑巢之地，第 65282–65283 行公开了实体 214 的符文铭文和噬咬植物。两座都是 1 费档。组件以地标实体为键，生成法术以入手时的结算实体和职业为准，并由同一实体的 `DISPLAYED_CREATOR` 确认。组件缺失或来源矛盾时保留未知。
- 实体 225 在第 65074、73423 行分别确认法术 231、290 的来源，实体 214 在第 65460、74044 行分别确认法术 238、300 的来源。四张均得到 49 张职业法术候选和减 1 费，后续揭示分别是 `CORE_AT_037`、`TIME_701`、`CORE_AT_037`、`TLC_230`，全部命中。4 费和 7 费减免已按两档卡面接入，同份日志只有减 1 费的实例。
- 同一回放现有 11 张精确命中候选、9 张预先给出确切卡号、2 张预先识别普通币，尚有 2 张已揭示但缺少入手候选。飞龙机动的碎片实体 92 在 1493 行有 `SHATTERED=1`。实体 104 在 4404–4407 行经合体特效入手。Firestone 480611–480650 分别用碎片和整牌池，72984–73048 将合体特效与入手实体绑定。两种应按各自的公开事件处理。修改前留存同名 `-before-elise.json`。

### 裂变碎片与合体

- Firestone 480570–480650 分别计算碎片池、合体池，以及双职业竞技场的职业范围。`EDR_872` 的法师和德鲁伊范围见 528552–528594。HearthMate 按 256589 卡面登记 `CATA_134`、`CATA_306`、`CATA_479`、`CATA_489`、`CATA_820` 的五组整牌和十张碎片。Firestone 540208–540214 的静态衍生表还含召唤物，卡池仅保留能进入手牌的整牌或碎片。
- `SHATTERED=1` 及分裂特效标记碎片。合体要求特效来源和目标是同一新入手实体，绑定同一触发块中实际离手的两片。若合体用了后来公开的碎片，可由该碎片的牌组进一步缩窄整牌候选。两片公开身份冲突时只用职业候选。对手职业或双职业英雄技能职业不明时，保留已登记的候选范围。
- 实体 92 在第 1494 行仍隐藏，已列 `CATA_479t`、`CATA_479t2`，第 4438 行揭示后者。实体 104 在第 4407 行合体入手，公开特效绑定碎片 91、92，当时即列 `CATA_479`，第 18080 行揭示命中。该回放的 24 张已揭示生成牌全部命中或提前识别，其中 13 张命中候选、9 张预先给出确切卡号、2 张提前识别普通币。另有 4 张未揭示。修改前留存同名 `-before-shatter.json`。
- 当前实盘样本只覆盖飞龙机动。其他四组、跨职业来源、双职业竞技场与游戏内同屏显示仍待实盘复核。
- 双职业裂变职业来源已修。9 月 10 日地下竞技场开局中，英雄技能实体 69 的 `PLAY` 先于第 500 行 `ScenarioID=5511`。旧逻辑只在技能进入 `PLAY` 时已经收到 `5505` 才记下职业。现在先记录在场技能卡号，计算候选时按场景读取。Firestone 480546–480599 优先读技能的 `classes`，无列表才读 `cardClass`，仅合并非中立职业。HearthMate 按同一字段顺序取职业。重连清空旧技能的实体与身份，待当前快照重建。
- 用上述原始开局的解析事件顺序注入 `5505`、技能卡号与隐藏裂变碎片。法师加牧师、猎人技能时分别返回对应两职业的 4 张，法师同职业技能仍为 2 张。`SC_754p` 的法师、德鲁伊、牧师、潜行者范围返回 6 张，当前五组裂变中无潜行者组。注入重连后，技能尚未恢复时保留 10 张，猎人技能重建后收窄到法师与猎人的 4 张。原始 `5511` 对照保持单职业。12:19 Windows 调试版已链接。此次场景与碎片为注入，仍缺 `5505` 实战日志和游戏同屏。共用生成规则的双职业语义须按各卡文本继续核对。

### 战棋商店标记的显示位置

- Firestone 141113–141175 按招募阶段的商店实体计算标记，支持种族、等级、单卡、机制和金色条件。324455–324514 每个命中实体渲染一个不接鼠标的图钉，324576–324624 用实体编号维持节点身份。HearthMate 按酒馆座位的公开 `ZONE_POSITION` 排列实体，单卡和种族置顶显示图钉，能补现有一对时显示星号。酒馆法术保留槽位。位置缺失或重复时收起整排标记，进入战斗即隐藏。旧商店列表仍按费用和卡名排序，内存提供的列表也可继续用于面板。
- `real-bg-139963` 第 988 行两张同名随从 268、272 分别占第 1、3 槽。第 1145、1533 行购买后，第 272 号实体移至第 2、1 槽。第 1839 行进入战斗时标记消失。第 7573 行 `BG_TID_713` 出现三连星号。`real-bg-duo-206605` 第 16304 行四个随从和酒馆法术 3259 分别占第 1 至 5 槽，第 43917 行 `BG26_502` 出现三连星号。
- 用上述回放帧加载已构建的悬浮层，在 1366 × 768 Chromium 视口中核对了三槽及购买后的两槽、鼠标透传与进入战斗时卸载。商店图层使用 Firestone 的招募区高度比例，仍需用当前游戏版本验证真机落位、冻结和重连。
- 等级标题旁的图钉会高亮该等级的酒馆随从与酒馆法术。选择机制后，可把它加入独立的高亮列表。两类都可同时选多项并随「记住置顶」保存。机制使用随从池已有的自身词条、引用词条和补充标签。金色随从有独立设置，遵循 141178 对 `BG27_Anomaly_801`、`BG32_236`、`BG32_236_G` 的自动高亮例外。手动高亮继续生效。已是金色的同名随从不画补三连星号。
- 执行了 Firestone 原版 141156–141181、49952 的判断。在当前卡库中，一本的爆裂飓风和酒馆币命中一本，二本的青铜守卫不命中。旧日志 `real-bg-139963:988` 的三张死亡之声随从都命中机制，三个实体在 HearthMate 的历史卡库中均有一本等级。追加公开金色标签后只标其中一个实体；金色竞技场异常下取消自动标记。Chromium 场景确认了等级、机制和金色按钮的命令、原位图钉及鼠标透传。
- Firestone 141184–141300 从英雄技能、饰品和阵容推导自动高亮。实跑解包的 11 项英雄技能、菌菇术士标签、两个场上规则和两个种族规则。其中种族规则收到的是技能 ID，内部匹配的是英雄 ID。HearthMate 按当前技能 `TB_BaconShop_HP_072` 推荐海盗，按 `TB_BaconShop_HP_088` 在六本前推荐元素。拉格纳罗斯的当前卡文在获得萨弗拉斯 `TB_BaconShop_HP_087t` 后才有回合结束效果，对应推荐达卡莱附魔师。
- 老迈的船长在我方场上时推荐每张可见的酒馆法术。Firestone 函数只登记酒馆币，且当前调用传入饰品列表。极速野猪骑士按现版卡文推荐自身带「抉择」的牌，Firestone 用的是 `CHOOSE_BOTH`。这些规则每帧从当前技能、饰品与我方场上重算。推荐用闪光图标，列表提示来源；卡牌和种族各有开关，手动置顶独立生效。
- 真实日志 `real-bg-139963:58988` 中，米尔豪斯的法力风暴命中商店实体 6924 商贩元素。另在该日志开局后的招募帧注入替换技能、升级到六本、获得及移除饰品、出售场上来源等公开事件。验证帕奇斯的单卡与种族开关独立、齐恩瓦拉六本时停止推荐、拉格纳罗斯升级前后、船长推荐两张酒馆法术、野猪骑士只推荐抉择，以及离场后清除。Chromium 复用这些帧核对了开关、图标、鼠标透传和来源提示。这些替换与离场分支仍待当前版本真机观察。
