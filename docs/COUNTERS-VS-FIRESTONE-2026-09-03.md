# HearthMate 计数器 vs Firestone 对照（2026-09-03）

> 对照源：Firestone 仓库 `libs/game-state/src/lib/counters/impl` 的 81 个计数器实现（master，2026-09-03 抓取）。
> 卡牌 ID 用 `@firestone-hs/reference-data` 的 `CardIds` 枚举解析，并与 HearthstoneJSON 2026-09 核实。
> 本地计数器 id 见 `src/main/hs/specialCounters.ts`（SPECIAL_COUNTER_IDS，54 项）。
> 统计：已有 30 · 2026-09 新增 23 · 部分覆盖 1 · 未做/不做 27。
> HearthMate 独有（Firestone 无对应）：`atk` 场攻、`maxResources` 最大法力、`cthunShattered` 碎片、`starshipPieces` 场上零件。

原则：只收**纯 Power.log 可得**的计数器；依赖玩家级附魔标签、内存或法术目标（CARD_TARGET）的明确不做。
「未做」= 日志可得但本轮未实现，可按表内说明补；「不做」= 日志不可得。
新增项目前只有合成日志夹具证据（`counters.test.ts`），真机复验清单见 ROADMAP。

| Firestone impl                      | 含义（Firestone 口径）                                                                     | HearthMate id    | 状态         | 说明 / 差异                                                  |
| ----------------------------------- | ------------------------------------------------------------------------------------------ | ---------------- | ------------ | ------------------------------------------------------------ |
| `abyssal-curse`                     | Abyssal Curse: highest curse damage dealt so far \| total damage of Abyssal Curse token…   | abyssalCurse     | 已有         | 只显示手牌合计，不显示历史最高                               |
| `anachronos`                        | Turns until Anachronos returns the removed minions: ceil((4 - (gameTagTurnNumber - last…   | —                | 未做         | 回合倒计时，需记录打出回合；可后续补                         |
| `astral-automaton`                  | Number of Astral Automatons summoned this game.                                            | —                | 未做         | 同 treants 的进场计数法可补（TTN_401）                       |
| `aviana-elunes-chosen`              | Moon-cycle progress: sum of TAG_SCRIPT_DATA_NUM_1 over AvianaElunesChosen_MoonCycleEnch…   | —                | 未做         | 附魔 TAG_SCRIPT_DATA_NUM_1                                   |
| `bolner-hammerbeak`                 | Card id of the first Battlecry minion played this turn (what Bolner Hammerbeak will rep…   | —                | 未做         | 本回合首个战吼随从；可后续补                                 |
| `bonelord-frostwhisper`             | Turns left before Bonelord Frostwhisper's delayed kill: ceil((6 - (gameTagTurnNumber - …   | —                | 未做         | 首次触发回合倒计时；可后续补                                 |
| `cards-drawn-this-turn`             | Cards drawn this turn (cardsDrawnByTurn entry for currentTurn).                            | drawn            | 已有         | 本回合数在括号内                                             |
| `cards-drawn`                       | Cards drawn this game (cardDrawnThisGame).                                                 | drawn            | 已有         |                                                              |
| `cards-played-from-another-class`   | Cards played this match whose class list is non-neutral and does not overlap the hero's…   | otherClass       | 2026-09 新增 | 职业集非中立且不含本方职业                                   |
| `cards-played-not-in-starting-deck` | Cards played this match that were created (isCardCreated), i.e. not from the starting d…   | notInDeck        | 2026-09 新增 | 我方按 myHandGained，对手按手牌来源 created/带创建者         |
| `cards-played-this-turn`            | Number of cards played this turn (cardsPlayedThisTurn.length).                             | played           | 已有         |                                                              |
| `cards-shuffled-into-deck`          | Cards shuffled into your deck this game (cardsShuffledIntoDeck).                           | shuffled         | 2026-09 新增 | 非 DECK→DECK 区移动，排除开局/调度/重连快照                  |
| `ceaseless-expanse`                 | Game-wide count feeding The Ceaseless Expanse discount: both players' cards drawn + mis…   | ceaseless        | 2026-09 新增 | 双方打出+抽牌+随从阵亡；缺弃牌/磨牌/牌库摧毁项（略高估费用） |
| `chained-guardian`                  | Plagues shuffled into the enemy deck (plaguesShuffledIntoEnemyDeck).                       | —                | 未做         | 需按 cardId 统计洗入对方牌库的瘟疫                           |
| `chaotic-tendril`                   | Chaotic Tendrils played this match (chaoticTendrilsPlayedThisMatch).                       | chaoticTendril   | 2026-09 新增 |                                                              |
| `combo-cards-played`                | Cards played this match whose mechanics include COMBO (Rhyme Spinner).                     | combo            | 2026-09 新增 | COMBO 机制                                                   |
| `corpse-spent`                      | Corpses spent this game (corpsesSpent).                                                    | corpsesSpent     | 已有         |                                                              |
| `corpses`                           | Corpses currently available: corpsesGainedThisGame - corpsesSpent.                         | corpses          | 已有         | CORPSES 玩家标签                                             |
| `cthun`                             | C'Thun's current stats {atk, health} (cthunAtk/cthunHealth, default 6/6), shown 'atk / …   | cthun            | 已有         |                                                              |
| `damage-taken-on-your-turn`         | Damage taken on your own turns: value is TurnDamage[]; formatted 'number of hits \| tot…   | damageOnTurn     | 2026-09 新增 | 英雄 DAMAGE 增量，己方回合；护甲吸收不计（低估）             |
| `dark-gifts`                        | Dark Gifts obtained: unique card ids of entities with IS_NIGHTMARE_BONUS=1 (player: SPE…   | —                | 未做         | 需扫描 IS_NIGHTMARE_BONUS 标签（未解析）                     |
| `discovers`                         | Discovers done this game (discoversThisGame).                                              | discovers        | 2026-09 新增 | 来源卡带 DISCOVER 机制的 EntityChoices；仅我方               |
| `dive-the-golakka-depths`           | Quest progress: TAG_SCRIPT_DATA_NUM_1 of the Dive the Golakka Depths card sitting in th…   | （场上任务进度） | 部分覆盖     | 任务进度已在「场上持续物」显示                               |
| `dragoncaller-alanna`               | Spells played this match with effective mana cost >= 5.                                    | —                | 未做         | 需逐张法术实际费用列表                                       |
| `dragons-in-hand`                   | Dragons currently in hand (hand cards with DRAGON tribe).                                  | dragonsInHand    | 2026-09 新增 | 仅我方                                                       |
| `dragons-played`                    | Dragons played this match (cardsPlayedThisMatch with DRAGON tribe).                        | dragons          | 已有         |                                                              |
| `dragons-summoned`                  | Dragons summoned this game (dragonsSummoned).                                              | dragonsSummoned  | 2026-09 新增 | 首次进场                                                     |
| `earthen-golem`                     | Earthen Golems summoned this game (earthenGolemsSummoned).                                 | earthenGolem     | 2026-09 新增 | TTN_900t                                                     |
| `elemental-streak`                  | Consecutive turns (counting back from current turn) in which at least one Elemental (or…   | elementalStreak  | 2026-09 新增 | 翻边时按本回合是否打元素累加/归零                            |
| `elemental`                         | Elementals played last turn / this turn ({elementalsPlayedLastTurn}/{elementalsPlayedTh…   | elementals       | 已有         | 本回合/上回合                                                |
| `eliza-goreblade`                   | Total Eliza Goreblade buff: sum of SPAWN_TIME_COUNT over ElizaGoreblade_VitalityShiftEn…   | —                | 未做         | 附魔 SPAWN_TIME_COUNT                                        |
| `elwynn-boar`                       | Elwynn Boars that died this match (elwynnBoarsDeadThisMatch).                              | elwynnBoar       | 2026-09 新增 | 墓地 died，显示 n/10                                         |
| `excavate`                          | Excavate progress: {currentExcavateTier, maxExcavateTier+1, totalExcavates, hero classe…   | excavate         | 已有         |                                                              |
| `fatigue`                           | Next fatigue damage (fatigue+1, 0 if no fatigue yet).                                      | fatigue          | 已有         |                                                              |
| `friendly-minions-dead-this-game`   | Friendly minions that died this game (playerDeck.minionsDeadThisMatch.length).             | died             | 已有         |                                                              |
| `galakrond`                         | Galakrond invoke count (galakrondInvokesCount).                                            | galakrond        | 已有         |                                                              |
| `gardens-grace`                     | Mana spent on Holy spells this match (manaSpentOnHolySpellsThisMatch); tooltip shows re…   | —                | 未做         | 可由 spellMana 扩展为神圣学派分量                            |
| `hero-power-damage`                 | Hero Power damage dealt this match (heroPowerDamageThisMatch).                             | —                | 不做         | 伤害来源归因日志不可得（仅攻击块可归因）                     |
| `hero-power-used`                   | Times the Hero Power was used this game (heroPowerUsed).                                   | heroPower        | 已有         |                                                              |
| `holy-spells`                       | Holy spells played this match (cardsPlayedThisMatch that are SPELL with spellSchool HOLY). | holy             | 已有         |                                                              |
| `imbue`                             | Imbues this game: IMBUES_THIS_GAME tag on the PlayerEntity (fullGameState).                | imbue            | 已有         |                                                              |
| `jade-golem`                        | Current Jade Golem size (jadeGolemSize).                                                   | jade             | 已有         |                                                              |
| `kiljaeden`                         | Kil'jaeden portal buff: TAG_SCRIPT_DATA_NUM_2 of Kiljaeden_KiljaedensPortalEnchantment_…   | —                | 未做         | 玩家级附魔 TAG_SCRIPT_DATA_NUM_2                             |
| `libram-played`                     | Librams played this match (libramsPlayedThisMatch).                                        | libram           | 已有         |                                                              |
| `libram-reduction`                  | Total Libram cost reduction: count(InterstellarStarslicer_InterstellarLibramEnchantment…   | libramReduction  | 2026-09 新增 | 按打出/亡语近似，Firestone 按玩家附魔                        |
| `lightray`                          | Paladin cards played this match (card classes include PALADIN); tooltip shows Lightray'…   | classPlayed      | 已有         |                                                              |
| `locations-used`                    | Locations used this game (locationsUsed).                                                  | locationsUsed    | 2026-09 新增 | LOCATION_ACTION_COOLDOWN 0→>0                                |
| `menagerie`                         | Value = cardsPlayedThisMatch; formatted as the maximum number of distinct tribes achiev…   | menagerie        | 已有         | 列出种族而非最优组合数                                       |
| `minions-dead-this-game`            | All minions dead this game: playerDeck.minionsDeadThisMatch.length + opponentDeck.minio…   | died             | 已有         | Firestone 为双方合计；本地双方各自 died，合计=两侧相加       |
| `minions-dead-this-turn`            | All minions dead this turn: both decks' minionsDeadThisTurn.length summed.                 | died             | 已有         | 本回合数在括号内                                             |
| `multicaster`                       | Distinct spell schools played this match (uniqueSpellSchools), shown as count; tooltip …   | schools          | 已有         | 按学派逐项列出，不只计数                                     |
| `naga-giant`                        | Mana spent on spells this match (manaSpentOnSpellsThisMatch); tooltip shows Naga Giant …   | spellMana        | 2026-09 新增 | 我方用手牌 COST 标签，对手按基础费（高估）                   |
| `next-starship-launch`              | Discount on the next Starship launch: STARSHIP_LAUNCH_COST_DISCOUNT tag on PlayerEntity…   | starship         | 已有         | 另有 starshipPieces（场上零件）                              |
| `outcast`                           | Cards played this match with the OUTCAST mechanic (Vengeful Walloper).                     | —                | 未做         | 需手牌位置判定是否真的外放                                   |
| `overdraft`                         | Currently overloaded mana crystals (overloadedCrystals).                                   | overload         | 已有         | 显示欠费/锁定；本局总量见 overloadGame                       |
| `overload-this-game`                | Total Overload this game: OVERLOAD_THIS_GAME tag on playerDeck.fullGameState.PlayerEntity. | overloadGame     | 2026-09 新增 | 新转发 OVERLOAD_THIS_GAME 玩家标签                           |
| `pirates-summoned`                  | Pirates summoned this game (piratesSummoned).                                              | piratesSummoned  | 2026-09 新增 |                                                              |
| `pogo`                              | Current Pogo-Hopper size (pogoHopperSize).                                                 | pogo             | 已有         |                                                              |
| `protoss-minion-reduction`          | Protoss minion discount as 'gameReduction \| nextReduction': game = sum of SPAWN_TIME_C…   | —                | 不做         | 依赖玩家附魔标签                                             |
| `protoss-spells`                    | Protoss spells played this match (spellsPlayedThisMatch with PROTOSS mechanic); formatt…   | —                | 未做         | PROTOSS 机制计数可补                                         |
| `queensguard`                       | Spells played this turn (cardsPlayedThisTurn filtered to SPELL type).                      | spells           | 已有         | 本回合法术数即女王护卫口径                                   |
| `rafaam-time`                       | Timethief Rafaam package: {uniqueRafaams, totalRafaams, playedRafaams} from cardsPlayed…   | —                | 未做         | 卡包内独立卡追踪                                             |
| `relic`                             | Relics played this match (relicsPlayedThisMatch); tooltip shows value+1 (next relic lev…   | relic            | 已有         |                                                              |
| `renferal-the-malignant`            | Times Renferal the Malignant was played this match.                                        | —                | 未做         | 单卡打出次数（已用牌列表已含 ×N）                            |
| `runi-temporal-guardian`            | Turns until Runi returns the stored cards: ceil((currentTurnNumeric - gameTagTurnNumber…   | —                | 未做         | 需存储信息标签                                               |
| `sea-shanty`                        | Spells cast on characters this match: spellsPlayedOnFriendlyEntities + spellsPlayedOnEn…   | —                | 不做         | 需 CARD_TARGET（法术目标），本项目不跟踪                     |
| `secrets-played`                    | Secrets played this match (cardsPlayedThisMatch with SECRET mechanic).                     | secrets          | 已有         |                                                              |
| `shockspitter`                      | Hero attacks this match (heroAttacksThisMatch).                                            | heroAttacks      | 2026-09 新增 | ATTACK 块攻击者为英雄                                        |
| `spell-cast-on-friendly-character`  | Spells cast on friendly characters this match (spellsPlayedOnFriendlyEntities.length).     | —                | 不做         | 需 CARD_TARGET                                               |
| `spells-played`                     | Spells played this match (spellsPlayedThisMatch.length).                                   | spellsPlayed     | 2026-09 新增 |                                                              |
| `starships-launched`                | Starships launched by the opponent (opponentDeck.starshipsLaunched.length); cardTooltip…   | —                | 未做         | 需识别发射实体                                               |
| `table-flip`                        | Current Table Flip cost: max(0, baseCost - (hand.length - 1)).                             | —                | 未做         | 按手牌数算费用；可后续补                                     |
| `thirsty-drifter`                   | Cards played this match with effectiveCost === 1.                                          | —                | 未做         | 需逐张打出时实际费用                                         |
| `treant-dead`                       | Treants that died this match (minionsDeadThisMatch filtered by isTreant(cardId)); null …   | treantsDead      | 2026-09 新增 | 墓地 died                                                    |
| `treant`                            | Treants summoned this game (treantsSummoned).                                              | treants          | 2026-09 新增 | HSJSON name=Treant id 表（Firestone 用 isTreant 标记）       |
| `tyrande`                           | Pull of the Moon progress: sum of TAG_SCRIPT_DATA_NUM_1 over Tyrande_PullOfTheMoonEncha…   | —                | 未做         | 附魔 TAG_SCRIPT_DATA_NUM_1                                   |
| `volatile-skeleton`                 | Volatile Skeletons that died this match (volatileSkeletonsDeadThisMatch).                  | volatileSkeleton | 2026-09 新增 | 墓地 died                                                    |
| `watchpost`                         | Watch Posts played this match (watchpostsPlayedThisMatch).                                 | watchPost        | 已有         |                                                              |
| `wheel-of-death`                    | Turns remaining on Wheel of DEATH!!! — CROSS-SIDE: the player counter reads state.oppon…   | —                | 未做         | 需读附魔计数标签                                             |
| `windrunner-sisters`                | Windrunner sisters played: unique cardsPlayedThisMatch in windrunnerSistersFablePackage…   | —                | 未做         | 卡包内独立卡追踪                                             |
| `ysondre`                           | Ysondre deaths across both sides (Ysondre_EDR_465 in playerDeck + opponentDeck minionsD…   | —                | 未做         | 双方 EDR_465 阵亡数；可按墓地补                              |
