地下竞技场真机对局夹具（2026-09-10 21:37–21:41）

来源：Hearthstone_2026_09_10_21_34_54
模式：GT_UNDERGROUND_ARENA
我方：PlayerOne#1001 / 战士 HERO_01q（冬天爷爷麦格尼），后手，硬币 REV_COIN2
对手：PlayerTwo#1002 / 法师，先手，第 12 回合投降
夹具已按稳定映射匿名化：玩家 BattleTag → PlayerOne#1001 / PlayerTwo#1002；Power.log 的 GameAccountId → hi=1 lo=1001 / lo=1002（与 BattleTag 序号对应）；Decks.log 登录时收到的两个构筑卡组 Deck ID → 1000000001 / 1000000002（卡组码只是牌表，保留）；竞技场 Draft Deck ID → 1000000003（Arena.log / Decks.log / deck-slots.json 三处同改，轮次键 draft:<id> 的跨文件关联保持）。PlayerID / entityID / 时间差与跨文件关联保持不变。
结果：WON；牌库 30 张（含套牌包复份），终局剩余 20
权威张数见 deck-slots.json（钩手拖曳 CAP_105×3、手持火炮 CAP_103×2、火炮长 CAP_107×2）

离线回放（需先 npm run build）：
  node dist/main/tools/replay.js src/main/test/fixtures/arena-underground-2026-09-10/Power.log --decks src/main/test/fixtures/arena-underground-2026-09-10/Decks.log --cards "%APPDATA%\HearthMate\cards" --locale zhCN

回归：src/main/test/arenaRealGame.test.ts
已知曾测出的缺陷：
  1) CREATE_GAME 先揭示起手再打印 BattleTag → 战绩被 localViaNames 门禁丢掉
  2) 只认 GAME_005，REV_COIN2 被标成先手
  3) Arena.log contains 不写套牌包复份（26）且会覆盖 Decks.log 的 30 张
