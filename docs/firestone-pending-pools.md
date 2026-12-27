# 64 组候选的回放与 Firestone 复核

2026-12-27，以随包 `260747` 的中英文生产卡库检查。**本次补齐了可从合表复验的候选卡号，新增可按原局验收的场景 0 组，仍待证 64 组。** 按来源、模式和职业计数。两种语言、己方和对手各自复验，不重复计数。

| 来源与待核问题 | 标准 | 狂野 | 普通竞技场 | 地下竞技场 | 能确认该组的记录 |
| --- | ---: | ---: | ---: | ---: | --- |
| 阿莱纳希 `EDR_493` 能否变出自身 | 11 | 11 | 0 | 0 | 阿莱纳希的战吼、原有手牌实体、同一实体变为 `EDR_493`，核对费用和身材 |
| 敦霍尔德、黑色沼泽、海加尔山卧底 `WON_026/039/077` 能否变出自身 | 0 | 33 | 0 | 0 | 同一手牌的触发和变形结果，分别核对剧毒、法术伤害或潜行。仅同卡号刷新不足以认定变形 |
| 奥术锁匠 `GIL_116` 在潜行者、圣骑士空池时是否回退法师 | 2 | 0 | 2 | 2 | 轮换后的对应职业打出锁匠，可辨认同一次发现的实际奥秘选项，同时检查在场奥秘和可用位置 |
| 法师施放始生研习 `SCH_270` 能否出选西芙 `TTN_071` | 0 | 1 | 1 | 1 | 施法时为法师，研习为来源，西芙在同组选择内。看见出选即可，实选与减费分开核对 |
| 合计 | 13 | 45 | 3 | 3 | 保留构建、赛制、当时职业、触发实体或选择编号 |

## 本机原始记录

12 月 27 日晚用更新后的解析器复跑。当前目录有 150 份压缩回放和 6 份 `Power.log`，工具输出 `inputs=156 incomplete=0`，较下文早先的检查少一份游戏日志。两次盘点分开记录。未发现新增目标原局。另按精确卡号检查了奈利及海盗船、蛊惑、煤烟喷吐装置两个印次和[五个待证核心印次](firestone-shared-rule-checklist.md#尚缺具名结算的-6-个来源)，均未命中。[三张卧底的结算修复](firestone-shared-rule-checklist.md#12-月-27-日的船员费用与卧底变形)覆盖明确触发后的暗牌提示，仍缺同一手牌变为来源卡号的原局。

先复扫 150 份 HearthMate 压缩回放和 6 份游戏 `Power.log`，再补查 12 月 27 日 15:16 开始的第 7 份游戏日志，共 157 份输入，解析器报告不完整的输入为 0。新增日志包含 20 条创建对局记录，均标为 `258741` 狂野天梯，未命中六个来源或西芙的精确卡号。一个文件可含多局，两类输入有重叠。下表按解压后原始行号定位，回放仅列文件名前缀。原文和解析事件均未见三张卧底、锁匠或西芙的目标卡号。未公开身份的实体仍无法判定。

| 版本及模式 | 记录 | 复核结果 |
| --- | --- | --- |
| 258741 标准 | `016c…` 第 19216 行，12 月 7 日原日志第 445063 行 | 冰冷恶兆 `BE_201` 新建 259，直接进场。两份记录前后各 150 行连同本行共 301 行相同，只算一次 |
| 258741 狂野 | 12 月 13 日原日志第 58097、60361 行 | 基尔加丹的传送门 `GDB_145e` 新建 259，后续仍在 `SETASIDE`。实体号仅在本局有效 |
| 255790 标准 | `2a51dd…` 第 21963 行 | 野兽绊索 `JAIL_879` 新建 248，直接进场 |
| 255790 标准 | `cf94b…` 第 4679 行 | 始祖龟图腾 `DINO_412` 新建 101 并入手 |
| 255790 标准萨满 | `750e7a…` 第 8221–8343、8503–8555 行 | 操控时间 `TIME_857` 实体 116，选择 6 出现研习 125，实选 124 星空祈愿，5 费入手。选择 7 实选 129 星云，7 费入手 |
| 255790 标准萨满 | `ac629…` 第 12747–12870、13030–13082 行 | 操控时间实体 151，选择 8、9，研习分别是 155、159，实选 156、160，都是衰变飞弹，各自 0 费入手 |
| 258741 狂野牧师 | 12 月 13 日原日志第 884385–884716 行 | 操控时间实体 151，选择 37、38 各只有一张星辰排列，409 和 411 均从 3 费减到 1 费入手 |

前四次都从新建阿莱纳希开始，缺少其战吼改变手牌的记录。三次出现研习的选择均由萨满的操控时间发起，未选研习。另有 6 次对手操控时间只见暗选，含同一狂野局中对方法师的选择 26、27。Firestone 本机另有 23 个上传索引，未取得对应本地原文，不计入输入。

## 12 月 27 日追加的公开原局

逐份核对 [HearthSim 新增的 40 份 XML](https://github.com/HearthSim/hsreplay-test-data/commit/662b364b7c0af62b96fe45367ad5fc28f3f74e98)。构建均为 `258741`。未见三张卧底、奥术锁匠、始生研习或西芙的目标卡号。唯一的阿莱纳希在[狂野原局第 15617–15649 行](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/a5_opponent_photographer_fizzle.hsreplay.xml#L15617-L15649)，由[基尔加丹的传送门 379](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/a5_opponent_photographer_fizzle.hsreplay.xml#L14721-L14734)触发，新建 421，随后从 `SETASIDE` 进牌库。仍缺战吼改写已有手牌的证据。

另有 4 局标准记录能复核操控时间。依据 `Choices.source` 配对，按选择编号和选项实体跟到 `ChosenEntities`。同一来源的多次选择各算一组。选择结束后才公开的牌只用于复核候选，不回填当时的暗牌。

| 原局 | 选择编号 | 对照结果 |
| --- | --- | --- |
| [对方牌库顶](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/a11_player_qonzu_top_of_opponent_deck.hsreplay.xml#L8574-L9110) | 14、15 | 法师实体 57 的两组，实选 180、200 |
| [星辰排列](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/b16_opponent_the_stars_align.hsreplay.xml#L2626-L2661) | 5、6 | 牧师实体 67 的两次单选，118、120 在第 3437、3532 行才揭示为星辰排列 |
| [同局另一方](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/b16_opponent_the_stars_align.hsreplay.xml#L11930-L12458) | 18–21、31–34、49–52 | 法师实体 48、281、481 各有四次独立选择 |
| [己方牌库顶](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/f5_opponent_qonzu_top_of_player_deck.hsreplay.xml#L2655-L2770) | 8、9 | 法师选中 118、123，后续第 8512、8289 行才揭示身份 |
| [法师内战](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/friendly_standard_mage_vs_mage.hsreplay.xml#L2119-L2240) | 4、5 | 103 在第 2354 行揭示，107 未公开，保留未知 |

法师 18 组三选一共 54 个位置，53 个最终可辨认，去重 34 个卡号全部位于现有 52 张法师候选内。牧师两次单选和本机狂野记录一致。[双语回归](../crates/hm-golden/tests/card_support.rs)对照这 34 个卡号，按本机三局的 6 组实选重建选项顺序、减费和入手实体。原始日志版本与随包版本分开记录。

锁匠另有 [2020 年论坛玩家对标准和狂野潜行者的说明](https://us.forums.blizzard.com/en/hearthstone/t/4-revealed-dod-adventure-cards/22371/52)，支持空池回退方向，未提供可核对的当局选项。6 组锁匠、3 组研习都已模拟换英雄，检查对手历史行保留原职业、新副本采用新职业。这项检查只验证实现。

## 公开统计逐卡比对

[构筑合表](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-constructed.json?v=5)和[竞技场合表](https://static.zerotoheroes.com/hearthstone/data/discover-card-pools-arena.json?v=5)的两个构建字段均为 `260263`，`countedThrough` 原值为 `2026-12-27 05:05:56`。[离线夹具](../fixtures/rules/firestone-discover-260263.json)只留相关来源的局数、各卡号的出选和实选次数及原文件 SHA-256。以下并集用于检查有没有漏列候选。合表没有逐局版本、职业或具体模式，无法拆分到上表的 64 组。

| 研习来源 | 局数 | 西芙出选 | 西芙实选 | 与 12 月 26 日相比，出选 / 实选变化 |
| --- | ---: | ---: | ---: | ---: |
| 构筑 | 21,989 | 335 | 143 | +13 / +6 |
| 竞技场 | 14,341 | 4,357 | 3,613 | +151 / +130 |

- 研习按法师、萨满对照。构筑合并标准和狂野后 41 个卡号全部对应。两种竞技场分别对照同一份合表，各自 6 个全部对应。唯一印次差异是血法师萨尔诺斯 `EX1_012` 与 `CORE_EX1_012`。竞技场两个职业共用坑道地卜师和血法师萨尔诺斯，法师另外两张是艾杰斯亚导师和西芙，萨满另外两张是电击学徒和时光之末的阴影。
- 锁匠在构筑合表有 808 局、40 个卡号。其中 36 张与法师和潜行者的标准、狂野奥秘并集相符，含 `BAR_812`、`EX1_287`、`EX1_289`、`LOOT_101` 四个核心印次对应。余下 `BE_250t/t2` 为保留或翻转圆盘，`TSC_032t/t2` 为剑圣奥卡尼的反制选项，均不加入奥秘。竞技场合表缺锁匠来源行。
- 四张变形牌仅黑色沼泽卧底在构筑有一行，1 局，出选和实选均为空。发现统计无法还原手牌变形。
- 本机 Firestone 的 `discover-offerings.json` 另有研习到西芙 213 次，锁匠关联 53 个卡号，含阿古斯防御者和锋线铁裔。其统计口径不同，不累加。
- 本机 19.5.15 与 20.0.12 的六个来源模块逐一相同。20.0.12 通用过滤排除来源和同根卡号，锁匠仍按当前职业过滤，`primordial-studies.ts` 仍显式排除西芙。后者与两份出选统计冲突。HearthMate 保留原有候选和待证标记。

## 复跑

在仓库根目录执行。第一条使用[筛查工具](../crates/hm-golden/examples/pool_evidence.rs)，可将目录换成单个文件。第二条检查[双语规则表](../crates/hm-golden/tests/rule_tables.rs)、[卡牌支持](../crates/hm-golden/tests/card_support.rs)及筛查工具。

```powershell
./scripts/cargo-shared.ps1 run --locked -p hm-golden --example pool_evidence '--' "$env:APPDATA/HearthMate/replays" "${env:ProgramFiles(x86)}/Hearthstone/Logs"
./scripts/cargo-shared.ps1 test --locked -p hm-golden --test rule_tables --test card_support --example pool_evidence
```

`file` 为按路径排序后从 1 起的文件序号。发现记录按文件、对局和选择编号合并，行号指向解析器发出事件的位置。`hero` 记录选择方的英雄和职业标签，`options` 只列当时公开的实体与卡号。`hidden-choice` 仅表示已确认发现来源，不能从后续揭示反填当时的选项。`created`、`raw-change` 指向原始行，可能和后续事件描述同一实体。跨文件应另核对重叠片段。

规则表双语、四模式和 11 职业的双方视角均用不同职业对阵。35 项规则表、25 项卡牌支持、5 项筛查测试通过，相关目标 Clippy 通过。另用 `./scripts/cargo-shared.ps1 test --locked -p hm-core --features test-support --test discover_shuffle --test secrets_counters` 复验发现 7 项、奥秘 42 项，均通过。
