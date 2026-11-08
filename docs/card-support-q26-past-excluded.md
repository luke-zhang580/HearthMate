# Q26：“来自过去”的随机生成排除的旧版本

用户 2026-11-07 第九轮裁定 Q26 甲：过去系列的随机生成去掉“当前标准里有同名可收藏牌”的旧版本，标准与狂野对局、过去来源的奥秘一并适用。**后续可能需要重新裁定**：以后任何一份日志出现这类旧版本由“来自过去”的效果产生（尤其是狂野或奥秘），就回到 [`card-support-questions.md` Q26](card-support-questions.md) 重新裁定。

- 口径：可收藏、系列在过去系列（38 个）里、能进普通随机生成（不在 `UNGENERATABLE_SETS`，也不是受限机制、点名单卡或三符文牌），且卡名等于当前标准系列（8 个）某张可收藏牌的卡名（按当前语言卡库比：zhCN 比中文名、enUS 比英文名；build 256589 下两种语言排除的旧版本逐张相同）；与 `crates/hm-data/src/cards/db.rs` 的 `past_pool`（`generation_pool` 的过去分支再加普通生成的准入）一致。两张三符文牌 `RLK_063` 冰霜巨龙之怒、`RLK_706` 亚历山德罗斯·莫格莱尼因此不在表里。
- 数据：HearthstoneJSON build 256589（enUS / zhCN）。共 264 张、256 个卡名。补丁日或标准轮换后按补丁日 SOP 逐张复核，zhCN / enUS 两种语言各对一遍（译名改动可能让两边的名单不同）。
- 怎么算出来 / 怎么重算：数据来源是随包卡库快照 `data/cards-snapshot-zhCN.json.gz` 与 `data/cards-snapshot-enUS.json.gz`（都是 build 256589），第（3）条的受限机制还要并上 `crates/hm-data/data/card-mechanics.json` 里同一 build 的补充事实（`FABLED`、`FABLED_PLUS`、`OLD_GOD`、`DONT_PICK_FROM_SUBSETS` 只在那里）。逐张按四个条件筛，全部满足才进表：（1）可收藏；（2）系列在 `PAST_SETS_256589` 的 38 个过去系列里；（3）能进普通随机生成——系列不在 `UNGENERATABLE_SETS`，不带 `GENERATION_RESTRICTED_MECHANICS` 里的机制，不是 `GENERATION_RESTRICTED_IDS` 点名的牌，符文总数不到 3；（4）卡名等于当前标准系列某张可收藏牌的卡名（按当前语言比）。“当前标准的同名牌”一栏填同名的那张标准牌的卡号。本文件是人读的名单，不被代码或 xtask 读；代码侧的同一判定在 `crates/hm-data/src/cards/db.rs` 的 `past_pool`，卡库升级后按上述条件重算整表，条数与卡名数一起改。

| 职业 | 系列 | 卡号 | 英文名 | 中文名 | 当前标准的同名牌 |
| --- | --- | --- | --- | --- | --- |
| DEATHKNIGHT | RETURN_OF_THE_LICH_KING | `RLK_121` | Acolyte of Death | 死亡侍僧 | `CORE_RLK_121` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_087` | Asphyxiate | 窒息 | `CORE_RLK_087` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_712` | Blood Tap | 活力分流 | `CORE_RLK_712` |
| DEATHKNIGHT | RETURN_OF_THE_LICH_KING | `RLK_506` | Boneguard Commander | 白骨卫士指挥官 | `CORE_RLK_506` |
| DEATHKNIGHT | WILD_WEST | `WW_374` | Corpse Farm | 凉心农场 | `CORE_WW_374` |
| DEATHKNIGHT | BATTLE_OF_THE_BANDS | `ETC_523` | Death Metal Knight | 死亡金属骑士 | `CORE_ETC_523` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_083` | Deathchiller | 死亡寒冰 | `CORE_RLK_083` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_086` | Frostmourne | 霜之哀伤 | `CORE_RLK_086` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_066` | Hematurge | 鲜血魔术师 | `CORE_RLK_066` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_745` | Malignant Horror | 恶毒恐魔 | `CORE_RLK_745` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_505` | Marrow Manipulator | 髓骨使御者 | `CORE_RLK_505` |
| DEATHKNIGHT | RETURN_OF_THE_LICH_KING | `RLK_116` | Necrotic Mortician | 死灵殡葬师 | `CORE_RLK_116` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_062` | Nerubian Swarmguard | 蛛魔护群守卫 | `CORE_RLK_062` |
| DEATHKNIGHT | PATH_OF_ARTHAS | `RLK_118` | Tomb Guardians | 坟墓守卫 | `CORE_RLK_118` |
| DEMONHUNTER | LEGACY | `BT_921` | Aldrachi Warblades | 奥达奇战刃 | `CORE_BT_921` |
| DEMONHUNTER | DEMON_HUNTER_INITIATE | `BT_351` | Battlefiend | 战斗邪犬 | `CORE_BT_351` |
| DEMONHUNTER | LEGACY | `BT_035` | Chaos Strike | 混乱打击 | `CORE_BT_035` |
| DEMONHUNTER | BLACK_TEMPLE | `BT_480` | Crimson Sigil Runner | 火色魔印奔行者 | `CORE_BT_480` |
| DEMONHUNTER | TITANS | `TTN_843` | Eredar Deceptor | 艾瑞达欺诈者 | `CORE_TTN_843` |
| DEMONHUNTER | DEMON_HUNTER_INITIATE | `BT_801` | Eye Beam | 眼棱 | `CORE_BT_801` |
| DEMONHUNTER | THE_BARRENS | `WC_701` | Felrattler | 邪能响尾蛇 | `CORE_WC_701` |
| DEMONHUNTER | DARKMOON_FAIRE | `YOP_001` | Illidari Studies | 伊利达雷研习 | `CORE_YOP_001` |
| DEMONHUNTER | BLACK_TEMPLE | `BT_187` | Kayn Sunfury | 凯恩·日怒 | `CORE_BT_187` |
| DEMONHUNTER | TITANS | `TTN_866` | Mythical Terror | 神秘恐魔 | `CORE_TTN_866` |
| DEMONHUNTER | BLACK_TEMPLE | `BT_321` | Netherwalker | 虚无行者 | `CORE_BT_321` |
| DEMONHUNTER | BLACK_TEMPLE | `BT_493` | Priestess of Fury | 愤怒的女祭司 | `CORE_BT_493` |
| DEMONHUNTER | DEMON_HUNTER_INITIATE | `BT_416` | Raging Felscreamer | 暴怒邪吼者 | `CORE_BT_416` |
| DEMONHUNTER | BLACK_TEMPLE | `BT_491` | Spectral Sight | 幽灵视觉 | `CORE_BT_491` |
| DEMONHUNTER | DEMON_HUNTER_INITIATE | `BT_510` | Wrathspike Brute | 怒刺蛮兵 | `CORE_BT_510` |
| DRUID | STORMWIND | `SW_429` | Best in Shell | 紧壳商品 | `CORE_SW_429` |
| DRUID | ALTERAC_VALLEY | `ONY_018` | Boomkin | 暴烈枭兽 | `CORE_ONY_018` |
| DRUID | ULDUM | `ULD_133` | Crystal Merchant | 水晶商人 | `CORE_ULD_133` |
| DRUID | OG | `OG_044` | Fandral Staghelm | 范达尔·鹿盔 | `CORE_OG_044` |
| DRUID | OG | `OG_047` | Feral Rage | 野性之怒 | `CORE_OG_047` |
| DRUID | THE_SUNKEN_CITY | `TSC_650` | Flipper Friends | 划水好友 | `CORE_TSC_650` |
| DRUID | LEGACY | `EX1_169` | Innervate | 激活 | `CORE_EX1_169` |
| DRUID | TGT | `AT_037` | Living Roots | 活体根须 | `CORE_AT_037` |
| DRUID | LEGACY | `CS2_009` | Mark of the Wild | 野性印记 | `CORE_CS2_009` |
| DRUID | LOOTAPALOOZA | `LOOT_309` | Oaken Summons | 橡树的召唤 | `CORE_LOOT_309` |
| DRUID | EXPERT1 | `EX1_160` | Power of the Wild | 野性之力 | `CORE_EX1_160` |
| DRUID | LOE | `LOE_115` | Raven Idol | 乌鸦神像 | `Core_LOE_115` |
| DRUID | TROLL | `TRL_240` | Savage Striker | 野蛮先锋 | `CORE_TRL_240` |
| DRUID | RETURN_OF_THE_LICH_KING | `RLK_657` | Underking | 地底虫王 | `CORE_RLK_657` |
| DRUID | STORMWIND | `SW_439` | Vibrant Squirrel | 活泼的松鼠 | `CORE_SW_439` |
| DRUID | EXPERT1 | `EX1_154` | Wrath | 愤怒 | `CORE_EX1_154` |
| HUNTER | LEGACY | `NEW1_031` | Animal Companion | 动物伙伴 | `CORE_NEW1_031` |
| HUNTER | LEGACY | `DS1_185` | Arcane Shot | 奥术射击 | `CORE_DS1_185` |
| HUNTER | BLACK_TEMPLE | `BT_201` | Augmented Porcupine | 强能箭猪 | `CORE_BT_201` |
| HUNTER | TGT | `AT_062` | Ball of Spiders | 天降蛛群 | `CORE_AT_062` |
| HUNTER | WONDERS | `WON_021` | Ball of Spiders | 天降蛛群 | `CORE_AT_062` |
| HUNTER | OG | `OG_211` | Call of the Wild | 兽群呼唤 | `CORE_OG_211` |
| HUNTER | DRAGONS | `DRG_256` | Dragonbane | 灭龙弩炮 | `CORE_DRG_256` |
| HUNTER | EXPERT1 | `EX1_610` | Explosive Trap | 爆炸陷阱 | `CORE_EX1_610` |
| HUNTER | EXPERT1 | `EX1_611` | Freezing Trap | 冰冻陷阱 | `CORE_EX1_611` |
| HUNTER | TROLL | `TRL_900` | Halazzi, the Lynx | 哈尔拉兹，山猫之神 | `CORE_TRL_900` |
| HUNTER | TROLL | `TRL_111` | Headhunter's Hatchet | 猎头者之斧 | `CORE_TRL_111` |
| HUNTER | UNGORO | `UNG_912` | Jeweled Macaw | 宝石鹦鹉 | `CORE_UNG_912` |
| HUNTER | ALTERAC_VALLEY | `AV_337` | Mountain Bear | 山岭野熊 | `CORE_AV_337` |
| HUNTER | ULDUM | `ULD_152` | Pressure Plate | 压感陷阱 | `CORE_ULD_152` |
| HUNTER | BRM | `BRM_013` | Quick Shot | 快速射击 | `CORE_BRM_013` |
| HUNTER | GILNEAS | `GIL_577` | Rat Trap | 捕鼠陷阱 | `CORE_GIL_577` |
| HUNTER | LEGACY | `DS1_184` | Tracking | 追踪术 | `CORE_DS1_184` |
| HUNTER | THE_BARRENS | `BAR_801` | Wound Prey | 击伤猎物 | `CORE_BAR_801` |
| MAGE | LEGACY | `CS2_023` | Arcane Intellect | 奥术智慧 | `CORE_CS2_023` |
| MAGE | EXPERT1 | `EX1_559` | Archmage Antonidas | 大法师安东尼达斯 | `CORE_EX1_559` |
| MAGE | BOOMSDAY | `BOT_256` | Astromancer | 星术师 | `CORE_BOT_256` |
| MAGE | EXPERT1 | `CS2_028` | Blizzard | 暴风雪 | `CORE_CS2_028` |
| MAGE | EXPERT1 | `EX1_287` | Counterspell | 法术反制 | `CORE_EX1_287` |
| MAGE | BLACK_TEMPLE | `BT_072` | Deep Freeze | 深度冻结 | `CORE_BT_072` |
| MAGE | LOOTAPALOOZA | `LOOT_101` | Explosive Runes | 爆炸符文 | `CORE_LOOT_101` |
| MAGE | LEGACY | `CS2_029` | Fireball | 火球术 | `CORE_CS2_029` |
| MAGE | STORMWIND | `SW_108` | First Flame | 初始之火 | `CORE_SW_108` |
| MAGE | LEGACY | `CS2_032` | Flamestrike | 烈焰风暴 | `CORE_CS2_032` |
| MAGE | LEGACY | `CS2_024` | Frostbolt | 寒冰箭 | `CORE_CS2_024` |
| MAGE | EXPERT1 | `EX1_289` | Ice Barrier | 寒冰护体 | `CORE_EX1_289` |
| MAGE | DALARAN | `DAL_575` | Khadgar | 卡德加 | `CORE_DAL_575` |
| MAGE | THE_BARRENS | `BAR_812` | Oasis Ally | 绿洲盟军 | `CORE_BAR_812` |
| MAGE | THE_BARRENS | `BAR_541` | Runed Orb | 符文宝珠 | `CORE_BAR_541` |
| MAGE | DRAGONS | `DRG_107` | Violet Spellwing | 紫罗兰魔翼鸦 | `CORE_DRG_107` |
| NEUTRAL | EXPERT1 | `CS2_188` | Abusive Sergeant | 叫嚣的中士 | `CORE_CS2_188` |
| NEUTRAL | EXPERT1 | `EX1_007` | Acolyte of Pain | 苦痛侍僧 | `CORE_EX1_007` |
| NEUTRAL | WONDERS | `WON_357` | Acolyte of Pain | 苦痛侍僧 | `CORE_EX1_007` |
| NEUTRAL | GVG | `GVG_085` | Annoy-o-Tron | 吵吵机器人 | `CORE_GVG_085` |
| NEUTRAL | LEGACY | `WON_145` | Avatar of Hearthstone | 具象炉石 | `CORE_WON_145` |
| NEUTRAL | ULDUM | `ULD_191` | Beaming Sidekick | 欢快的同伴 | `CORE_ULD_191` |
| NEUTRAL | EXPERT1 | `EX1_005` | Big Game Hunter | 王牌猎人 | `CORE_EX1_005` |
| NEUTRAL | EXPERT1 | `EX1_012` | Bloodmage Thalnos | 血法师萨尔诺斯 | `CORE_EX1_012` |
| NEUTRAL | EXPERT1 | `NEW1_018` | Bloodsail Raider | 血帆袭击者 | `CORE_NEW1_018` |
| NEUTRAL | DRAGONS | `DRG_403` | Blowtorch Saboteur | 喷灯破坏者 | `CORE_DRG_403` |
| NEUTRAL | LEGACY | `CS2_200` | Boulderfist Ogre | 石拳食人魔 | `Core_CS2_200` |
| NEUTRAL | LEGACY | `EX1_189` | Brightwing | 光明之翼 | `CORE_EX1_189` |
| NEUTRAL | EXPERT1 | `EX1_110` | Cairne Bloodhoof | 凯恩·血蹄 | `CORE_EX1_110` |
| NEUTRAL | TGT | `AT_123` | Chillmaw | 冰喉 | `CORE_AT_123` |
| NEUTRAL | EXPERT1 | `EX1_103` | Coldlight Seer | 寒光先知 | `CORE_EX1_103` |
| NEUTRAL | EXPERT1 | `EX1_059` | Crazed Alchemist | 疯狂的炼金师 | `CORE_EX1_059` |
| NEUTRAL | SCHOLOMANCE | `SCH_713` | Cult Neophyte | 异教低阶牧师 | `CORE_SCH_713` |
| NEUTRAL | REVENDRETH | `REV_023` | Demolition Renovator | 拆迁修理工 | `CORE_REV_023` |
| NEUTRAL | EXPERT1 | `EX1_162` | Dire Wolf Alpha | 恐狼前锋 | `CORE_EX1_162` |
| NEUTRAL | GANGS | `CFM_790` | Dirty Rat | 卑劣的脏鼠 | `CORE_CFM_790` |
| NEUTRAL | EXPERT1 | `NEW1_021` | Doomsayer | 末日预言者 | `CORE_NEW1_021` |
| NEUTRAL | EXPERT1 | `NEW1_022` | Dread Corsair | 恐怖海盗 | `CORE_NEW1_022` |
| NEUTRAL | LEGACY | `CS2_189` | Elven Archer | 精灵弓箭手 | `CORE_CS2_189` |
| NEUTRAL | DRAGONS | `DRG_079` | Evasive Wyrm | 辟法巨龙 | `CORE_DRG_079` |
| NEUTRAL | EXPERT1 | `NEW1_023` | Faerie Dragon | 精灵龙 | `CORE_NEW1_023` |
| NEUTRAL | GANGS | `CFM_344` | Finja, the Flying Star | 飞火流星·芬杰 | `CORE_CFM_344` |
| NEUTRAL | UNGORO | `UNG_809` | Fire Fly | 火羽精灵 | `CORE_UNG_809` |
| NEUTRAL | UNGORO | `UNG_084` | Fire Plume Phoenix | 火羽凤凰 | `CORE_UNG_084` |
| NEUTRAL | UNGORO | `UNG_205` | Glacial Shard | 冰川裂片 | `CORE_UNG_205` |
| NEUTRAL | LOE | `LOE_039` | Gorillabot A-3 | A3型机械金刚 | `CORE_LOE_039` |
| NEUTRAL | GILNEAS | `GIL_534` | Hench-Clan Thug | 荆棘帮暴徒 | `CORE_GIL_534` |
| NEUTRAL | BLACK_TEMPLE | `BT_156` | Imprisoned Vilefiend | 被禁锢的邪犬 | `CORE_BT_156` |
| NEUTRAL | ULDUM | `ULD_271` | Injured Tol'vir | 受伤的托维尔人 | `CORE_ULD_271` |
| NEUTRAL | SCHOLOMANCE | `SCH_717` | Keymaster Alabaster | 钥匙专家阿拉巴斯特 | `CORE_SCH_717` |
| NEUTRAL | EXPERT1 | `EX1_014` | King Mukla | 穆克拉 | `CORE_EX1_014` |
| NEUTRAL | SCHOLOMANCE | `SCH_605` | Lake Thresher | 止水湖蛇颈龙 | `CORE_SCH_605` |
| NEUTRAL | GILNEAS | `GIL_622` | Lifedrinker | 吸血蚊 | `CORE_GIL_622` |
| NEUTRAL | EXPERT1 | `EX1_096` | Loot Hoarder | 战利品贮藏者 | `CORE_EX1_096` |
| NEUTRAL | EXPERT1 | `EX1_100` | Lorewalker Cho | 游学者周卓 | `CORE_EX1_100` |
| NEUTRAL | EXPERT1 | `EX1_082` | Mad Bomber | 疯狂投弹者 | `CORE_EX1_082` |
| NEUTRAL | GANGS | `CFM_670` | Mayor Noggenfogger | 诺格弗格市长 | `CORE_CFM_670` |
| NEUTRAL | REVENDRETH | `REV_308` | Maze Guide | 迷宫向导 | `CORE_REV_308` |
| NEUTRAL | WONDERS | `WON_141` | Menagerie Mug | 展馆茶杯 | `CORE_WON_141` |
| NEUTRAL | BATTLE_OF_THE_BANDS | `ETC_111` | Merch Seller | 商品卖家 | `CORE_ETC_111` |
| NEUTRAL | GVG | `GVG_103` | Micro Machine | 微型战斗机甲 | `CORE_GVG_103` |
| NEUTRAL | STORMWIND | `SW_068` | Mo'arg Forgefiend | 莫尔葛熔魔 | `CORE_SW_068` |
| NEUTRAL | EXPERT1 | `EX1_509` | Murloc Tidecaller | 鱼人招潮者 | `CORE_EX1_509` |
| NEUTRAL | LEGACY | `EX1_506` | Murloc Tidehunter | 鱼人猎潮者 | `CORE_EX1_506` |
| NEUTRAL | EXPERT1 | `EX1_507` | Murloc Warleader | 鱼人领军 | `CORE_EX1_507` |
| NEUTRAL | ULDUM | `ULD_723` | Murmy | 鱼人木乃伊 | `CORE_ULD_723` |
| NEUTRAL | KARA | `KAR_062` | Netherspite Historian | 虚空幽龙史学家 | `CORE_KAR_062` |
| NEUTRAL | LOOTAPALOOZA | `LOOT_413` | Plated Beetle | 硬壳甲虫 | `CORE_LOOT_413` |
| NEUTRAL | UNGORO | `UNG_848` | Primordial Drake | 始生幼龙 | `CORE_UNG_848` |
| NEUTRAL | DARKMOON_FAIRE | `DMF_067` | Prize Vendor | 奖品商贩 | `CORE_DMF_067` |
| NEUTRAL | LEGACY | `CS2_122` | Raid Leader | 团队领袖 | `CORE_CS2_122` |
| NEUTRAL | LEGACY | `CORE_EDR_004` | Raptor Herald | 迅猛龙先锋 | `CORE_EDR_004_2026` |
| NEUTRAL | STORMWIND | `SW_066` | Royal Librarian | 王室图书管理员 | `CORE_SW_066` |
| NEUTRAL | DARKMOON_FAIRE | `YOP_034` | Runaway Blackwing | 窜逃的黑翼龙 | `CORE_YOP_034` |
| NEUTRAL | STORMWIND | `SW_072` | Rustrot Viper | 锈烂蝰蛇 | `CORE_SW_072` |
| NEUTRAL | LEGACY | `CS2_179` | Sen'jin Shieldmasta | 森金持盾卫士 | `CORE_CS2_179` |
| NEUTRAL | ULDUM | `ULD_178` | Siamat | 希亚玛特 | `CORE_ULD_178` |
| NEUTRAL | LOOTAPALOOZA | `LOOT_137` | Sleepy Dragon | 贪睡巨龙 | `CORE_LOOT_137` |
| NEUTRAL | GANGS | `CFM_325` | Small-Time Buccaneer | 蹩脚海盗 | `CORE_WON_351` |
| NEUTRAL | WONDERS | `WON_351` | Small-Time Buccaneer | 蹩脚海盗 | `CORE_WON_351` |
| NEUTRAL | GVG | `GVG_114` | Sneed's Old Shredder | 斯尼德的伐木机 | `CORE_GVG_114` |
| NEUTRAL | EXPERT1 | `NEW1_027` | Southsea Captain | 南海船长 | `CORE_NEW1_027` |
| NEUTRAL | REVENDRETH | `REV_946` | Steamcleaner | 蒸汽清洁器 | `CORE_REV_946` |
| NEUTRAL | UNGORO | `UNG_072` | Stonehill Defender | 石丘防御者 | `Core_UNG_072` |
| NEUTRAL | LEGACY | `CS2_222` | Stormwind Champion | 暴风城勇士 | `CORE_CS2_222` |
| NEUTRAL | EXPERT1 | `EX1_028` | Stranglethorn Tiger | 荆棘谷猛虎 | `CORE_EX1_028` |
| NEUTRAL | EXPERT1 | `EX1_058` | Sunfury Protector | 日怒保卫者 | `CORE_EX1_058` |
| NEUTRAL | GILNEAS | `GIL_558` | Swamp Leech | 沼泽水蛭 | `CORE_GIL_558` |
| NEUTRAL | UNGORO | `UNG_928` | Tar Creeper | 焦油爬行者 | `CORE_UNG_928` |
| NEUTRAL | EXPERT1 | `EX1_002` | The Black Knight | 黑骑士 | `CORE_EX1_002` |
| NEUTRAL | KARA | `KAR_061` | The Curator | 馆长 | `CORE_KAR_061` |
| NEUTRAL | EXPERT1 | `EX1_043` | Twilight Drake | 暮光幼龙 | `CORE_EX1_043` |
| NEUTRAL | LEGACY | `EX1_011` | Voodoo Doctor | 巫医 | `CORE_EX1_011` |
| NEUTRAL | EXPERT1 | `NEW1_020` | Wild Pyromancer | 狂野炎术师 | `CORE_NEW1_020` |
| NEUTRAL | GILNEAS | `GIL_623` | Witchwood Grizzly | 女巫森林灰熊 | `CORE_GIL_623` |
| NEUTRAL | EXPERT1 | `EX1_010` | Worgen Infiltrator | 狼人渗透者 | `CORE_EX1_010` |
| PALADIN | EXPERT1 | `EX1_362` | Argent Protector | 银色保卫者 | `CORE_EX1_362` |
| PALADIN | ALTERAC_VALLEY | `ONY_022` | Battle Vicar | 武装教士 | `CORE_ONY_022` |
| PALADIN | GVG | `GVG_059` | Coghammer | 齿轮光锤 | `CORE_GVG_059` |
| PALADIN | LEGACY | `CS2_093` | Consecration | 奉献 | `CORE_CS2_093` |
| PALADIN | EXPERT1 | `EX1_619` | Equality | 生而平等 | `CORE_EX1_619` |
| PALADIN | TROLL | `TRL_307` | Flash of Light | 圣光闪现 | `CORE_TRL_307` |
| PALADIN | GANGS | `CFM_753` | Grimestreet Outfitter | 污手街供货商 | `CORE_CFM_753` |
| PALADIN | LEGACY | `CS2_094` | Hammer of Wrath | 愤怒之锤 | `CORE_CS2_094` |
| PALADIN | BLACK_TEMPLE | `BT_292` | Hand of A'dal | 阿达尔之手 | `CORE_BT_292` |
| PALADIN | STORMWIND | `SW_047` | Highlord Fordragon | 大领主弗塔根 | `CORE_SW_047` |
| PALADIN | THE_SUNKEN_CITY | `TSC_076` | Immortalized in Stone | 永存石中 | `CORE_TSC_076` |
| PALADIN | KARA | `KAR_057` | Ivory Knight | 象牙骑士 | `CORE_KAR_057` |
| PALADIN | WONDERS | `WON_045` | Ivory Knight | 象牙骑士 | `CORE_KAR_057` |
| PALADIN | GVG | `GVG_061` | Muster for Battle | 作战动员 | `CORE_GVG_061` |
| PALADIN | ICECROWN | `ICC_038` | Righteous Protector | 正义保护者 | `CORE_ICC_038` |
| PALADIN | KARA | `KAR_077` | Silvermoon Portal | 银月城传送门 | `CORE_KAR_077` |
| PALADIN | WONDERS | `WON_309` | Silvermoon Portal | 银月城传送门 | `CORE_KAR_077` |
| PALADIN | UNGORO | `UNG_952` | Spikeridged Steed | 剑龙骑术 | `CORE_UNG_952` |
| PALADIN | EXPERT1 | `EX1_383` | Tirion Fordring | 提里奥·弗丁 | `CORE_EX1_383` |
| PALADIN | THE_BARRENS | `BAR_878` | Veteran Warmedic | 战地医师老兵 | `CORE_BAR_878` |
| PRIEST | RETURN_OF_THE_LICH_KING | `RLK_814` | Crystalsmith Cultist | 异教水晶工匠 | `CORE_RLK_814` |
| PRIEST | THE_BARRENS | `BAR_311` | Devouring Plague | 噬灵疫病 | `CORE_BAR_311` |
| PRIEST | TGT | `AT_055` | Flash Heal | 快速治疗 | `CORE_AT_055` |
| PRIEST | GANGS | `CFM_604` | Greater Healing Potion | 强效治疗药水 | `CORE_CFM_604` |
| PRIEST | LEGACY | `CS1_112` | Holy Nova | 神圣新星 | `CORE_CS1_112` |
| PRIEST | LEGACY | `CS1_130` | Holy Smite | 神圣惩击 | `CORE_CS1_130` |
| PRIEST | SCHOLOMANCE | `SCH_512` | Initiation | 通窍 | `CORE_SCH_512` |
| PRIEST | THE_BARRENS | `BAR_310` | Lightshower Elemental | 光沐元素 | `CORE_BAR_310` |
| PRIEST | LEGACY | `EX1_198` | Natalie Seline | 娜塔莉·塞林 | `CORE_EX1_198` |
| PRIEST | ICECROWN | `ICC_214` | Obsidian Statue | 黑曜石雕像 | `CORE_ICC_214` |
| PRIEST | LEGACY | `CS2_004` | Power Word: Shield | 真言术：盾 | `CORE_CS2_004` |
| PRIEST | THE_BARRENS | `BAR_313` | Priest of An'she | 安瑟祭司 | `CORE_BAR_313` |
| PRIEST | LEGACY | `EX1_193` | Psychic Conjurer | 心灵咒术师 | `CORE_EX1_193` |
| PRIEST | ICECROWN | `ICC_210` | Shadow Ascendant | 暗影升腾者 | `CORE_ICC_210` |
| PRIEST | LEGACY | `EX1_197` | Shadow Word: Ruin | 暗言术：毁 | `CORE_EX1_197` |
| PRIEST | STORMWIND | `SW_442` | Void Shard | 虚空碎片 | `CORE_SW_442` |
| ROGUE | LEGACY | `CS2_076` | Assassinate | 刺杀 | `CORE_CS2_076` |
| ROGUE | LEGACY | `CS2_072` | Backstab | 背刺 | `CORE_CS2_072` |
| ROGUE | BOOMSDAY | `BOT_576` | Crazed Chemist | 疯狂的药剂师 | `CORE_BOT_576` |
| ROGUE | LEGACY | `CS2_074` | Deadly Poison | 致命药膏 | `CORE_CS2_074` |
| ROGUE | EXPERT1 | `EX1_131` | Defias Ringleader | 迪菲亚头目 | `CORE_EX1_131` |
| ROGUE | LEGACY | `EX1_129` | Fan of Knives | 刀扇 | `CORE_EX1_129` |
| ROGUE | DARKMOON_FAIRE | `DMF_511` | Foxy Fraud | 狐人老千 | `CORE_DMF_511` |
| ROGUE | THE_SUNKEN_CITY | `TID_931` | Jackpot! | 头等大奖 | `CORE_TID_931` |
| ROGUE | EXPERT1 | `EX1_145` | Preparation | 伺机待发 | `CORE_EX1_145` |
| ROGUE | EXPERT1 | `EX1_134` | SI:7 Agent | 军情七处特工 | `CORE_EX1_134` |
| ROGUE | ULDUM | `ULD_280` | Sahket Sapper | 沙赫柯特工兵 | `CORE_ULD_280` |
| ROGUE | RETURN_OF_THE_LICH_KING | `RLK_567` | Shadow of Demise | 殒命暗影 | `CORE_RLK_567` |
| ROGUE | GANGS | `CFM_781` | Shaku, the Collector | 收集者沙库尔 | `CORE_CFM_781` |
| ROGUE | LEGACY | `EX1_278` | Shiv | 毒刃 | `CORE_EX1_278` |
| ROGUE | BLACK_TEMPLE | `BT_701` | Spymistress | 间谍女郎 | `CORE_BT_701` |
| ROGUE | KARA | `KAR_069` | Swashburglar | 吹嘘海盗 | `CORE_KAR_069` |
| ROGUE | DALARAN | `DAL_720` | Waggle Pick | 摇摆矿锄 | `CORE_DAL_720` |
| SHAMAN | GILNEAS | `GIL_836` | Blazing Invocation | 炽焰祈咒 | `CORE_GIL_836` |
| SHAMAN | EXPERT1 | `EX1_250` | Earth Elemental | 土元素 | `CORE_EX1_250` |
| SHAMAN | EXPERT1 | `CS2_053` | Far Sight | 视界术 | `CORE_CS2_053` |
| SHAMAN | LEGACY | `CS2_042` | Fire Elemental | 火元素 | `CORE_CS2_042` |
| SHAMAN | ALTERAC_VALLEY | `AV_107` | Glaciate | 冰川急冻 | `CORE_AV_107` |
| SHAMAN | OG | `OG_031` | Hammer of Twilight | 暮光神锤 | `CORE_OG_031` |
| SHAMAN | LOOTAPALOOZA | `LOOT_373` | Healing Rain | 治疗之雨 | `CORE_LOOT_373` |
| SHAMAN | LEGACY | `EX1_246` | Hex | 妖术 | `CORE_EX1_246` |
| SHAMAN | TROLL | `TRL_345` | Krag'wa, the Frog | 卡格瓦，青蛙之神 | `CORE_TRL_345` |
| SHAMAN | EXPERT1 | `EX1_238` | Lightning Bolt | 闪电箭 | `CORE_EX1_238` |
| SHAMAN | EXPERT1 | `EX1_259` | Lightning Storm | 闪电风暴 | `CORE_EX1_259` |
| SHAMAN | TGT | `AT_052` | Totem Golem | 图腾魔像 | `CORE_AT_052` |
| SHAMAN | BOOMSDAY | `BOT_451` | Voltaic Burst | 流电爆裂 | `CORE_BOT_451` |
| SHAMAN | THE_BARRENS | `WC_042` | Wailing Vapor | 哀嚎蒸汽 | `CORE_WC_042` |
| SHAMAN | GILNEAS | `GIL_531` | Witch's Apprentice | 女巫的学徒 | `CORE_GIL_531` |
| WARLOCK | SCHOLOMANCE | `SCH_181` | Archwitch Willow | 高阶女巫维洛 | `CORE_SCH_181` |
| WARLOCK | LOE | `LOE_023` | Dark Peddler | 黑市摊贩 | `CORE_WON_096` |
| WARLOCK | WONDERS | `WON_096` | Dark Peddler | 黑市摊贩 | `CORE_WON_096` |
| WARLOCK | STORMWIND | `SW_088` | Demonic Assault | 恶魔来袭 | `CORE_SW_088` |
| WARLOCK | EXPERT1 | `EX1_310` | Doomguard | 末日守卫 | `CORE_EX1_310` |
| WARLOCK | ICECROWN | `ICC_055` | Drain Soul | 吸取灵魂 | `CORE_ICC_055` |
| WARLOCK | YEAR_OF_THE_DRAGON | `YOD_026` | Fiendish Servant | 邪魔仆从 | `CORE_YOD_026` |
| WARLOCK | EXPERT1 | `EX1_319` | Flame Imp | 烈焰小鬼 | `CORE_EX1_319` |
| WARLOCK | ICECROWN | `ICC_407` | Gnomeferatu | 侏儒吸血鬼 | `CORE_ICC_407` |
| WARLOCK | LEGACY | `CS2_062` | Hellfire | 地狱烈焰 | `CORE_CS2_062` |
| WARLOCK | EXPERT1 | `EX1_323` | Lord Jaraxxus | 加拉克苏斯大王 | `CORE_EX1_323` |
| WARLOCK | LEGACY | `EX1_302` | Mortal Coil | 死亡缠绕 | `CORE_EX1_302` |
| WARLOCK | ULDUM | `ULD_165` | Riftcleaver | 裂隙屠夫 | `CORE_ULD_165` |
| WARLOCK | EXPERT1 | `EX1_309` | Siphon Soul | 灵魂虹吸 | `CORE_EX1_309` |
| WARLOCK | BOOMSDAY | `BOT_222` | Spirit Bomb | 灵魂炸弹 | `CORE_BOT_222` |
| WARLOCK | EXPERT1 | `EX1_312` | Twisting Nether | 扭曲虚空 | `CORE_EX1_312` |
| WARLOCK | LOOTAPALOOZA | `LOOT_368` | Voidlord | 虚空领主 | `CORE_LOOT_368` |
| WARLOCK | LOOTAPALOOZA | `LOOT_013` | Vulgar Homunculus | 粗俗的矮劣魔 | `CORE_LOOT_013` |
| WARRIOR | TGT | `AT_064` | Bash | 怒袭 | `CORE_AT_064` |
| WARRIOR | LOOTAPALOOZA | `LOOT_044` | Bladed Gauntlet | 铁刃护手 | `CORE_LOOT_044` |
| WARRIOR | OG | `OG_218` | Bloodhoof Brave | 血蹄勇士 | `CORE_OG_218` |
| WARRIOR | BLACK_TEMPLE | `BT_781` | Bulwark of Azzinoth | 埃辛诺斯壁垒 | `CORE_BT_781` |
| WARRIOR | WILD_WEST | `WW_329` | Detonation Juggernaut | 机甲爆王 | `CORE_WW_329` |
| WARRIOR | LEGACY | `CS2_108` | Execute | 斩杀 | `CORE_CS2_108` |
| WARRIOR | EXPERT1 | `EX1_604` | Frothing Berserker | 暴乱狂战士 | `CORE_EX1_604` |
| WARRIOR | EXPERT1 | `EX1_414` | Grommash Hellscream | 格罗玛什·地狱咆哮 | `CORE_EX1_414` |
| WARRIOR | RETURN_OF_THE_LICH_KING | `NX2_028` | Hookfist-3000 | 钩拳-3000型 | `CORE_NX2_028` |
| WARRIOR | GANGS | `CFM_940` | I Know a Guy | 盛气凌人 | `CORE_WON_350` |
| WARRIOR | WONDERS | `WON_350` | I Know a Guy | 盛气凌人 | `CORE_WON_350` |
| WARRIOR | KARA | `KAR_091` | Ironforge Portal | 铁炉堡传送门 | `CORE_WON_337` |
| WARRIOR | WONDERS | `WON_337` | Ironforge Portal | 铁炉堡传送门 | `CORE_WON_337` |
| WARRIOR | OG | `OG_149` | Ravaging Ghoul | 暴虐食尸鬼 | `CORE_OG_149` |
| WARRIOR | REVENDRETH | `REV_990` | Sanguine Depths | 赤红深渊 | `CORE_REV_990` |
| WARRIOR | LEGACY | `EX1_606` | Shield Block | 盾牌格挡 | `CORE_EX1_606` |
| WARRIOR | DRAGONS | `DRG_024` | Sky Raider | 空中悍匪 | `CORE_DRG_024` |
| WARRIOR | EXPERT1 | `EX1_391` | Slam | 猛击 | `CORE_EX1_391` |
| WARRIOR | BLACK_TEMPLE | `BT_120` | Warmaul Challenger | 战槌挑战者 | `CORE_BT_120` |
