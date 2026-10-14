# 波次 B 缺陷证据包（2026-10-14）

`feat/rust-rewrite` @ `96a80176`。会话 `Hearthstone_2026_10_14_20_20_21`。

脱敏口径与诊断包相同：战网名 → `<BattleTag>` / `<redacted>`，主目录 → `<HOME>`，密钥类字段 → `***`。本目录文本已扫过，没有残留 `名字#数字`。未复制 `%APPDATA%\HearthMate\replays\*.log.gz`（未脱敏，体积大）。

`hearthmate.log` 最后写入 21:02:21。战棋终局 21:44:47 的 WAL / replay 有，应用日志没有对应行。`cargo tauri dev` 约 21:51 被停掉，没有等到 sidecar 补 `bgRating`。

## 本会话 7 局（`hs/Power.excerpts.redacted.log`）

| 开局 | 终局 | 模式 | 落库 | 对应缺陷 |
| --- | --- | --- | --- | --- |
| 20:25:01 | 20:31:09 | `GT_RANKED` / `FT_WILD` | 未写入 | #7 #8 |
| 20:36:53 | 20:37:07 | 同上 | `8ac8ada0…` LOST / 1 回合 | |
| 20:37:39 | 20:38:12 | 同上 | `3341b7cc…` LOST / 1 回合 | |
| 20:38:30 | 20:38:45 | 同上 | `dd04b5a2…` LOST / 1 回合 | |
| 20:39:04 | 20:41:48 | 同上，对手术士 | `c210ef93…` LOST / 9 回合 | #10 |
| 20:42:30 | 20:52:21 | 同上，对手潜行者 | `73b71587…` WON / 21 回合 | #9 |
| 21:15:02 | 21:44:47 | `GT_BATTLEGROUNDS` | `1e301f87…` WON / 第 1 名 / 15 回合 / 无 `bgRating` | #14 #15 |

`matches.json` 仍是空数组。WAL 另有更早的牧师镜像局 `f29a6e20…`（10-07），不是本波次。已落库天梯记录都没有 `rank`。

## 缺陷 → 文件

| # | 现象 | 截图 | 战绩 | 日志 |
| --- | --- | --- | --- | --- |
| 7 | 调度期我方起手画进对手手牌胶囊 | `shots/shot-opp-hand-own-cards-mulligan-2026-10-14.jpg`、`shots/shot-overlay-queue-leak-202507.png` | 本局未落库 | `hs/Power.excerpts.redacted.log` 20:25:01；`hearthmate.hits-2026-10-14.redacted.log` |
| 8 | 首局天梯不记战绩 | `shots/shot-postgame-unrecorded-2026-10-14.png` | `matches.wal.summary.json` 无 20:25 那条 | `hearthmate.hits-2026-10-14.redacted.log`：`12:31:09.833334Z`「本地玩家仅由调度期揭示弱启发认定」 |
| 9 | 对阵画面留牌统计全空 | `shots/shot-mulligan-stats-empty-vs-2026-10-14.jpg` | `73b71587…` | `hs/Power.excerpts.redacted.log` 20:42:30 |
| 10 | 手牌悬停，记牌器同名行不高亮 | `shots/shot-hand-no-tracker-highlight-2026-10-14.jpg` | `c210ef93…` | 同上 20:39:04（对手术士） |
| 11 | 竞技场选英雄无舞台，只出「暂无云统计」 | `shots/shot-arena-hero-no-stage-2026-10-14.jpg`、`shot-arena-hero-select-tip-2026-10-14.jpg` | 无对局战绩 | `hs/Arena.log.redacted.log`、`hs/LoadingScreen.log.redacted.log` 20:54:35 `DRAFT` |
| 12 | 三选一评分格偏移 | `shots/shot-arena-scores-offset-2026-10-14.jpg` | 无 | `hs/Arena.log.redacted.log` `OnChosen` 21:02:07；`settings.excerpt.redacted.json` `overlayPosArena` 1097,76 |
| 13 | 传说组后面板 27 张，游戏 30 张 | `shots/shot-arena-game-30-2026-10-14.jpg`、`shot-arena-panel-27-2026-10-14.png` | `arena.redacted.json` `draft:9536685330` picks=27 | `arena-packages.redacted.json` `BE_227` → `BE_220/221/222` |
| 14 | 战棋已落库，无 `bgRating` | 无战绩页截图 | `matches.wal.redacted.jsonl` 末条；`sourceKey=1e301f87…`；`bgHeroCardId=BG20_HERO_101` | `hs/LoadingScreen.log.redacted.log` 21:15:02 / 21:45:31；应用日志无终局行 |
| 15 | 阿塔尼斯衍生牌两格文字占位 | `shots/shot-bg-artanis-related-fallback-2026-10-14.png` | 与 #14 同一条 WAL | `hs/Power.excerpts.redacted.log` `BG31_HERO_802`；`card-data-snippets.json` |

## #15 卡数据备忘

- 卡库 `cards-zhCN-v6` build `255026`：`BG31_HERO_802` / dbf `118510` 阿塔尼斯；`BG31_HERO_802p` / `119196` 折跃门（费用 0）；`BG31_HERO_802pt4` / `119768` 不朽者。
- `related-cards.json`：`118510` → `[119196,119758,119760,119762,119768,119770,119960]`（7 张）。弹层当时只出「衍生牌 ×2」。
- Firestone 包 `19.2.0`。片段里没有搜到 `BG31_HERO_802` 的 related 键。
- 本局本地英雄是泽瑞拉；阿塔尼斯是大厅里另一名英雄（`Power.log` player=10）。
