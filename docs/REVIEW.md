# HearthMate 审阅台账（滚动维护）

> 更新于 **2026-09-24**。这一份是 docs 下唯一的问题台账：2026-09-09 以来的九份审阅 / 实施 / 整改文档
> 已在本次整并到这里，**已修复的条目直接删除，不留「已修」状态行**（原文见 git 历史，索引见 §7）。
> 优先级与裁决在 [ROADMAP.md](ROADMAP.md)。

**级别**：P0 = 崩溃 / 数据丢失 / 安全；P1 = 用户可见的错误行为或核心体验缺失；P2 = 条件触发的局部问题或技术债；P3 = 小瑕疵。

**证据标记**：🔬 已用脚本或用例复现 ／ ✅ 已到源码逐行核实 ／ ○ 代码路径确定、触发条件属推断 ／ ⏳ 须真机才能判定。

**本机环境**：Windows 10（26200），MSVC + stable-msvc Rust + Tauri CLI；炉石 `6000.3.11.3145967` Mono（`mono-2.0-bdwgc.dll`）；本机有 Firestone Overwolf 扩展。双屏物理拔插不具备。未装入的 MSI/NSIS 与未满 60 分钟长稳仍进 §4，不写成「已验证」。

**2026-09-22 全面审阅新查实 P0 × 2、P1 × 29**（时区族、移植接线缺口、战棋池计数、主线程阻塞等），条目与分批执行计划在 [改进计划-2026-09-22.md](改进计划-2026-09-22.md)（**批 1–5 已全部合入（未推送）；剩余为待拍板项与真机复核**），销项后并入本文 §1。下面 §2 是此前遗留的 P2/P3，§3 是有意的契约差异，§4 是只能在真机结案的事项。

**2026-09-23 第二轮审阅**：15 路审阅新查实 226 条（P0 × 1、P1 × 18），含上一轮修复复核（TD-01 删错两处、CR-14 修错等）；条目、两轮拍板（D-1～D-22）与分批计划在 [改进计划-2026-09-23.md](改进计划-2026-09-23.md)（**批 0～4 已合入，销项见 §1.5 / §1.6；独立审阅 P2 第二波见 §1.7**），销项后并入本文 §1。下文「当前没有未修复的 P0 / P1」类表述以该文为准。

**2026-09-22 归档口径**：Electron/TypeScript 主进程（`src/main/`）与 electron-builder 打包链已整棵
归档到分支 **`archive/electron-ts`**（建于 `dab45be`），主线只剩 Rust/Tauri 一条。本文里凡提到
「Electron 版 / 旧壳」的条目一律按「归档分支上的实现」理解：它们仍是可查的参照物与回退底稿，
但不再是生产版本，也不再有对应的门禁。金标（`fixtures/golden/**`）从此是 **Rust 回归快照**，
由 `hm-golden` 整局回放对拍，重录 / bless 走 Rust 侧的金标工具，不再由 TS 的 `dump-golden` 产出。

---

## 1. 本轮修复与验收（2026-09-20）

| #   | 问题                                                                                                                                                         | 落地                                                                                                                                       | 回归                                                                                                                         |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------- |
| 1   | **「清除全部战绩」要确认两遍**：渲染层先弹 modal，主进程（与 Tauri 版）再弹一个原生框，两段措辞几乎一样                                                      | 主进程与 Rust 侧都不再弹原生框，确认只在渲染层 modal（UI 规范 §4.3 本就要求用 modal 替换 `showMessageBox`）；备份与回滚口径搬进 modal 正文 | `domI18n.test.ts`「破坏性动作只确认一遍」（两种语言的 locales 一起锁，对两个壳同时生效）、`fsSafe.test.ts` 的 handler 结构锁 |
| 2   | 7 个孤儿文案键（`dialog.clearMatches.*` 5 条 + `settings.resetOverlayConfirm` + `settings.httpOverlay.rotateConfirm`）                                       | 删除，`EXPECTED_I18N_KEYS` 1372 → 1365                                                                                                     | `domI18n.test.ts` 键数与键集合断言                                                                                           |
| 3   | **Tauri 版主播模式出口脱敏没接线**：`mask_opponent_names` 定义了却没人调用，对手名 / 战网名 / 官方榜 MMR 照样进广播帧（P1，✅）                              | `build_state_map` 在叠完数据面之后、序列化之前做脱敏，顺序与 TS `buildState` 一致                                                          | `app::tests::streamer_mode_masks_the_broadcast_frame`                                                                        |
| 4   | **Tauri 版战绩列表脱敏取了不存在的文案键**：`streamer.opponent` 在 `locales/` 里没有，`t()` 一路回落到硬编码的「对手」，英文界面显示中文（P2，✅）           | 改用 `mask.opponent`（与 TS 同键）                                                                                                         | `ipc::tests::i18n_keys_exist_in_locales`：扫 `hm-app` 全部 `i18n.t("…")` 的键，缺一个就红                                    |
| 5   | Tauri 版缺 `deck.record`（本机同牌表战绩）                                                                                                                   | `Stores::state_lookups()` 在 `Ctx` 锁外取战绩投影，`attach_store_lookups` 按 `matchesShareDeckList` 比牌表（不是比卡组码字符串）           | `app::tests::deck_record_counts_only_matches_sharing_the_card_list` / `…absent_without_code`                                 |
| 6   | Tauri 版缺 `opp.history`（与该对手的重逢战绩）                                                                                                               | 同上；精确 BattleTag 匹配，0-0 不填这一段                                                                                                  | `app::tests::opp_history_needs_an_exact_battle_tag_and_a_decided_game`                                                       |
| 7   | Tauri 版缺 `discover.cards[].wr`（发现助手的抽到胜率）                                                                                                       | 锁外按 `discover_wr_from_stats` 预取一张表，锁内复现 `MetaStatsDb::get` 的归一化回退查表                                                   | `app::tests::discover_wr_falls_back_to_the_normalized_card_id`                                                               |
| 8   | Tauri 版缺战棋云端英雄场均 / 前四 / 第一与对手 MMR                                                                                                           | 叠到已入场英雄与**英雄选择候选**两处（决策发生在选之前）；MMR 只查非我方英雄；缺分布时不透出 0                                             | `app::tests::bg_cloud_stats_land_on_both_seated_heroes_and_pick_candidates`、`…bg_opp_mmr_matches_opponent_names_only`       |
| 9   | Tauri 版战绩不写 `bgLastCombat`（战绩详情的「复制盘面」按钮因此永远不出现，新记录永久缺这段数据）                                                            | `hm_core::bg::view` 补 `bg_board_minion_to_json` / `pick_opp_combat_board` / `snapshot_bg_board_export`，落库点接线                        | `bg::view::board_export_tests` 四条（假值不落键、附魔错配整份丢弃、对手盘面优先级、v2 字段与 simTiers 回落）                 |
| 10  | Tauri 版 `skin-import` 少一道扩展名闸（对话框的 filter 只是默认项，用户可手打任意文件名）                                                                    | 补 `is_skin_import_name`（与 TS `isSkinImportName` 同口径）                                                                                | `ipc::shell::tests::skin_import_accepts_only_json_names`                                                                     |
| 11  | `npm run unused-exports` 把 `src/shared/generated/`（cargo 生成、不入版本库、前端不 import 的 ts-rs 契约对照件）算进扫描面，结论因此取决于「跑没跑过 cargo」 | 扫描面与 eslint / prettier 对齐，跳过该目录：「零 import 的导出」由 220 回到真实的 58（那 162 条全是同一个生成文件里的类型别名）           | `rendererShared.test.ts` 的 O-03 用例追加「不该扫 `src/shared/generated`」断言                                               |

### 1.1 对抗式复核后补修

上面那批改完之后另跑了一轮对抗式复核，逐条证伪。以下是复核查实、**同一批次内补修**的：

| #   | 问题                                                                                                                                                                                                                                                                                                                                                                                                              | 落地                                                                                                                                                                           | 回归                                                                                                                                    |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| 12  | **`deck.record` 把 TS 的 O(1) 记忆化退化成每帧 O(n) 解码**（P1）。TS `withDeckRecord` 按 `(卡组码, matchesRevision)` 记忆化；我第一版在每帧里对活动集**每一行**调 `matches_share_deck_list`，而它两侧各跑一次 base64 解码 + 序列化，且跑在 `Ctx` 互斥锁内。复核方在本机（aarch64）用 2000 条合成卡组码测得 ~22 ms/帧（release）、~469 ms/帧（debug）——绝对值换平台会变，「每行四次解码 + 两次序列化」这个量级不会 | 指纹搬进已按版本号记忆化的 `Stores::state_lookups()`（`MatchLite.deck_fingerprint`，每个 matches 版本算一次）；帧里只剩字符串比较，新增 `MatchLite::shares_deck_list` 承载判定 | `stores::tests::shares_deck_list_matches_the_core_predicate`：8 组输入逐一与 `matches_share_deck_list` 对拍，并自证真假两种答案都出现过 |
| 13  | `sync_cloud_stats` 先抬云代际、后 `reset()`，中间夹进来的广播帧会把**清空前**的 `bg_heroes` 缓存到新键下；关云统计那条路径直接 return，此后没有代际变化能顶掉它                                                                                                                                                                                                                                                   | 代际改到 `reset()` 之后抬。反向交错最坏只是某帧提前拿到空表，下一帧自愈                                                                                                        | 读码结论，窄窗口未复现；注释写清了两种次序的后果差别                                                                                    |
| 14  | Tauri 版 `skin-import` 先把整个文件读进内存再判 64 KB（TS 是 `statSync` 先判）                                                                                                                                                                                                                                                                                                                                    | 体积闸挪到 `read_to_string` 之前，`metadata` 读不到时由读后那道兜住                                                                                                            | —（纯顺序调整，行为不变）                                                                                                               |
| 15  | `pick_opp_combat_board` 专门为对齐 TS 稳定排序写的「同回合取先出现英雄」分支没有用例，退化回裸 `max_by_key` 四条测试仍全绿                                                                                                                                                                                                                                                                                        | 补用例，并换序再断言一次（否则「恒取第一个」也能蒙混过关）                                                                                                                     | `bg::view::board_export_tests::tied_turns_pick_the_first_hero_in_order`                                                                 |
| 16  | 新加的「`unused-exports` 不该扫 `src/shared/generated`」断言在该目录不存在时空转（CI 没跑过 cargo 就永远绿）                                                                                                                                                                                                                                                                                                      | 脚本的 `--json` 输出带上 `skipDirs`，测试直接断言排除清单本身                                                                                                                  | `rendererShared.test.ts` 的 O-03 用例                                                                                                   |

复核**驳回**一条：它说 `bg/view.rs` 的注释「渲染层再把 `v: 1` 拼回去」与 `BG_BOARD_EXPORT_VERSION = 2` 矛盾。
注释说的是战绩详情的「复制盘面」按钮（`appMatches/detail.ts:134`，确实写字面量 `v: 1`），复核引的是悬浮层那条
另一个导出路径（`overlayBg/combat.ts:597`，用常量 2）。注释无误，但两处口径不一致本身是 TS 侧既有问题，登记在 §2.2 E5。

**顺带更正的台账错误**（原文说法与代码不符，已在下文按实际情况改写）：

- `skin-import`「缺 `validateSkin` 的语义校验」——Electron 版主进程**同样**只验形状，语义校验在两个壳共用的渲染层
  （导入后立即 `validateAdvanced(true)`）。这不是 Tauri 版的降级，已从 §3.2 移除。
- `cardsDb` 分片的 `error` / `source` / `build` / `firestone`「只在 `--replay` dump 时露脸」——`run_replay` 走的也是
  `DataPlane::collect`，分片同样完整。条目作废。
- 「盘面 JSON 导入导出已移植到 `hm-core::bg::{view,tribes}`」——导出方向本轮才补（见上表 #9），导入方向仍未移植（§3.1）。

### 1.2 Windows 真机批次（2026-09-20）

| #   | 问题                                                       | 落地                                                                                                     | 回归                                                                                            |
| --- | ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| 17  | 开发版 `npm run build` 清掉 `dist/tauri` 导致 WebView 白屏 | `clean-dist` 保留 live stage；`publishStage` 先覆盖资源、最后换 HTML                                     | `tauriBridge.test.ts` 的清理 / 发布用例                                                         |
| 18  | Unity 6000.3 跟窗 15 s 后被标 stale、回落到工作区          | 窗口几何不变时仍刷新 `hs_window_vm.updated_at`                                                           | `memory::tests::unchanged_window_poll_keeps_cached_vm_fresh`；真机炉石客户区 2560×1440 稳定跟窗 |
| 19  | 主播模式 CSV/回放默认未脱敏；备份散落 userData 根          | 默认脱敏 + 显式保留真名；备份进 `userData/backups`，旧根目录仍可发现                                     | IPC 契约与 `fsSafe` 发现用例                                                                    |
| 20  | 无限命名皮肤预设与 `custom:/current` 迁移                  | 两壳 `userData/skins/index.json`，碰撞不覆盖已有槽                                                       | `skinFiles.test.ts` / `skin_presets` 迁移用例                                                   |
| 21  | 卡库进度伪造 N/N；Electron 盘面导出标 v1                   | 下载显示字节/百分比，解析后显示张数；Electron 用 `BG_BOARD_EXPORT_VERSION`；Tauri 隐藏无消费者的复制盘面 | `cardsStatus` / `rendererMatchBoardExport`                                                      |
| 22  | REVIEW §5 文案与界面待办                                   | 短原因、段位名、筛选别名、皮肤图片错误、HUD/chip/waiting-card/更新点                                     | `rendererReviewUi.test.ts`、`EXPECTED_I18N_KEYS = 1389`                                         |
| 23  | F6 两份 `BgLeaderboardRow`                                 | `hm-data` 再导出 `hm-core` 行类型，`OppMmr = BgOppMmrVM`                                                 | `hm-data` leaderboard 12 条                                                                     |
| 24  | 安装包未打 `locales/` / `data/`                            | `tauri.conf.json` `bundle.resources` 映射到 `$RESOURCE/locales` 与 `$RESOURCE/data`                      | 配置已核；**尚未用新资源重打并装包验收**                                                        |

### 1.3 渲染层扫雷批次（2026-09-22，WP-4b）

对抗式审阅查实的 20 条渲染层缺陷。契约两条由 WP-4a 落 Rust：
① `turnsInHand` 单位统一为**游戏回合**（`gameRound(t) = ceil(t/2)`，双方各走一次算一回合）；
② `GraveVM.oppPools`（对手墓地的可复活 / 亡语 / 鱼人池，形状同 `pools`）。
本批只改渲染层（含 `src/shared/overlay`、样式、locales、渲染层用例——用例已于 2026-09-22 迁到 `src/test/`）。

| #   | 级别 | 问题与修法                                                                                                                                                             | 证据                                                 |
| --- | ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| 1   | P1   | 久持沙漏的单位口径：`OPP_HAND_AGED_TURNS = 4` 改述为「4 个游戏回合」，与回合行同一把尺子；用例按契约 1 的数值重写                                                      | `overlayCounters.test.ts`、`overlayOppDom.test.ts`   |
| 2   | P1   | 贴屏奥秘浮窗：候选改走 `sortSecretCandidates`（已排除沉底压暗）、加「可能 x/y」标题行、内层 `.secret-cands-list` 承担滚动与命中（替下白名单里的 `.secret-cands .row`） | `overlayBoardDom.test.ts`                            |
| 3   | P2   | 对手 HUD 只有生命 / 手牌 / 牌库 / 奥秘；补攻 / 法伤 / 法力，与我方对称                                                                                                 | `rendererReviewUi.test.ts` 两条                      |
| 4   | P1   | 未知身份的行只有「可能的牌」池、没有 `data-card-id`，`bindHoverContainer` 的 `closest('[data-card-id]')` 把它们整批挡在弹层之外；锚点放宽 + `show()` 纯池子分支        | `overlayCardPopPoolDom.test.ts`                      |
| 5   | P2   | 普通模式整段不渲染「获得」分节，列表张数与底栏「牌库 N」对不上；标题仍不出，衍生牌改为裸行                                                                             | `overlayDeckDom.test.ts`                             |
| 6   | P2   | `OppVM.deckKnown`（L3 已知牌）无出口；新增「牌库已知」分节并收进 `oppPanelFpSlice`                                                                                     | `overlayOppDom.test.ts`                              |
| 7   | P2   | `DeckVM.topKnown` / `bottomKnown`（L4）无出口；新增「牌库顶 / 底已知」两段并进结构指纹                                                                                 | `overlayDeckDom.test.ts`                             |
| 8   | P1   | 墓地机制池徽章与行内标记只给我方；按 side 取池（`pools` / `oppPools`）后两侧同一套渲染，`sections.ts` 指纹一并带上对手池                                               | `overlayGraveDom.test.ts`                            |
| 9   | P2   | `archetype.ambiguous` 从未上屏，并列第一的猜测冒充结论；文案改「疑似：X（存疑）」，理由进副标题提示                                                                    | `overlayOppDom.test.ts`                              |
| 10  | P1   | 专家 / 锁定态每换一次场景就 `setAllFolds(false)`，手动折起的区块被回合切换重新打开；锁定态还每帧执行。改为「每键本局只自动展开一次」+ 锁定态并入早退条件               | `overlayCounters.test.ts`（`autoExpandKeys` 表驱动） |
| 11  | P2   | 普通模式在 mull / mine 直接早退，`showEffects` / `showPlayOrder` 开着却永远是折叠标题；进入对局时各展开一次                                                            | 同上                                                 |
| 12  | P2   | 疲劳徽章危险色两侧都读我方 `deck.totalRemaining`；`deckLeft` 随 `CounterBadgeItem` 走，按各自牌库判断                                                                  | `overlayHudDom.test.ts`                              |
| 13  | P3   | 未知手牌行不显示具名生成池；`poolKey` 有值时挂 `.pool-tag`，复用既有 `pool.<SPECIAL_HAND_POOLS>` 文案（13 条此前无读者）                                               | `overlayOppDom.test.ts`                              |
| 14  | P3   | 手牌行 tooltip 只有附魔数量、没有名字；键值表补一行 `buffs.map(b => b.name).join(' · ')`                                                                               | `overlayOppDom.test.ts`                              |
| 15  | P3   | `counterSemantics` 的 quest 分支是死代码（计数器表里没有含 quest 的 id）；删掉，改为给 `EffectVM.kind==='quest'` 且 `progress>=total` 的持续物行加达成态               | `overlayHudDom.test.ts`                              |
| 16  | P3   | `abyssalCurse` 是 40 余项卡牌计数里唯一不看协同的一项（`my/oppAbyssalSynergy` 无读者）；auto 接上协同门控，`value` 仍在缺标签时整侧隐藏                                | `overlayHudDom.test.ts`                              |
| 17  | P3   | 久持整句塞进键值表的**键位**、值留空；改成「在手 · 已在手 N 回合」，机制标记那行的键换 `overlay.oppHandMarkers`                                                        | `overlayOppDom.test.ts`                              |
| 18  | P3   | 衍生 / 召唤行的机制标记 `.join('')` 把「嘲讽亡语」糊成一个词；改 `' '`                                                                                                 | `overlayOppDom.test.ts`                              |
| 19  | P2   | 手牌分节计数用 `hand.length`，与底栏 `handSize` 对不上；以 `handSize` 为准，漏张时写「已知 M / N」                                                                     | `overlayOppDom.test.ts`                              |
| 20  | P2   | 备牌区多组共用一把 `spare` 钥匙，折起一组其余跟着没；每组一把 `spare:<ownerCardId>`，基键作缺省，`overlayFold` 键集放开为字符串键                                      | `overlayDeckDom.test.ts`、`overlayCounters.test.ts`  |

同批清掉基线既有的门禁红：`npm run format:check` 的 `docs/REVIEW.md` / `docs/ROADMAP.md` 表格列宽（单独一个纯排版提交）。
`EXPECTED_I18N_KEYS` 1399 → 1416（新增 17 条静态键；13 条池名复用既有 `pool.*`，该族已登记进 `DYNAMIC_I18N_FAMILIES`）。

---

---

### 1.4 用户三项问题批次（2026-09-22，WP-1 / WP-2 / WP-3a / WP-3b / WP-4a）

用户报三项：墓地阵亡随从重复计数、对手手牌助手应贴在游戏对手手牌处（参考 Firestone）、我方手牌悬停 / 点击应点亮记牌器里受影响的牌。查实根因与落地如下；同批顺带把 d3ef7db 基线上既有的门禁红清零。

| #   | 问题                                                                                                                                       | 落地                                                                                                                                                                                                          | 回归                                                                                                                        |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| 1   | **墓地重复**：Rust VM 计数正确（真实日志逐实体核对），错在 `graveSection` 展开态把「可复活池」子列表（= 全部阵亡随从）与 died 列表各铺一遍 | 阵亡随从只列一次；三个机制池退化为徽章 + 行内标记（亡语 `i-skull` / 鱼人 `i-tribe`）                                                                                                                          | `overlayGraveDom.test.ts`（精确计数 3 行、徽章 3 / 2 / 1）                                                                  |
| 2   | **对手手牌贴屏**：功能在 49bd355 做过、34e2bb7（09-15）删除并加了策略锁；用户本轮裁决恢复                                                  | 标记层 `#opp-hand-markers`（不挂 `.panel`）：Firestone `opponent-card-infos` 落位表 × 0.2 vh，舞台 `min(W,H)×0.1H`，胶囊 = 入手回合 + 来源图标 + 费用宝石 + 卡名缩写 + 增益；悬停走「可能的牌」弹层；拖柄校准 | `overlayOppHandMarkersDom.test.ts`、`uiMode.test.ts` / `renderShellFixes.test.ts` 的策略锁改为新行为锁；§4.2 第 17 条待真机 |
| 3   | **手牌高亮**：高亮机制（`synergyKeySet` / 内存侧车 `hoverCardId`）本已存在，缺的是我方手牌没有行、面板重建丢高亮、无钉住态                 | `DeckVM.hand`（`OwnHandCardVM`，939437e 删掉的构造移植回 Rust）；卡组面板「手牌」区；三档 `.synergy` / `.synergy-src` / `.synergy-locked`，键集合缓存重涂；调度舞台参与悬停                                   | `own_hand_vm.rs`（7+4 条）、`overlayHandHighlightDom.test.ts`；§4.2 第 16 条待真机                                          |
| 4   | 用户例子「牧师 2 费给复制自对手的牌减费」（神秘访客 REV_246）是硬编码分支，规则表不能表达「来源」                                          | `DeckAffectRule` 增 `gained` / `foreign` / `includeDeck`，`hand_affect_cards` 改实体级上下文；REV_246 收敛成规则，另按卡文补 5 张（JAIL_434 / LOOT_537 / TLC_364 / KAR_070 / VAC_463）                        | `dynamic_related.rs` 新增 6 条；`rules::tests::repo_rules_load_clean` 16 条                                                 |
| 5   | 金标 vm.json 是 TS 导出物，TS 归档后 schema 变更无法再生成                                                                                 | `HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm` 重写 + `scripts/golden-diff-check.mjs` 按 `[kinds:]path` 放行核对；本轮两次 bless（130 份收 `deck.hand`、10 份收单位 / `oppPools` / `stolen`）  | `tracker_vm` 421/421；`docs/rust/00` §2.3                                                                                   |
| 6   | 基线 d3ef7db 既有红：`ts_contract`（`BgSimResultVM.iterations`）、`cargo fmt`、workspace clippy 5 处、docs 两份 prettier                   | 全部清零                                                                                                                                                                                                      | `cargo fmt --check` / `clippy --workspace -D warnings` / `format:check` 全绿                                                |

### 1.5 第二轮批 1（2026-09-23，WP-1A～1K）

条目的场景、位置与修法见 [改进计划-2026-09-23.md](改进计划-2026-09-23.md) §3–§8，合并号与逐包偏差见该文 §12 状态表，真机复核项见 [Windows真机验收计划-2026-09-22.md](Windows真机验收计划-2026-09-22.md) §3.2。每包一行，只记落地要点与关键回归。

| #     | 问题                                                                                                                                                                                                                                                                                       | 落地                                                                                                                                                                                                                                                                                                                                      | 回归                                                                                                                                                                                                                         |
| ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| WP-1A | **战棋在真实日志下整体失效**：身份按 CONTROLLER 建模、占位英雄当 Bob、阶段与随从池占用错、Duo 组队 / 名次 / 分数错（B3-01～11、B3-16～18、B4-15）                                                                                                                                          | 身份按英雄 `PLAYER_ID`、阶段按 GameEntity `TURN` 奇偶、商店开始时按 PLAY + HAND 重算占用、Duo 按 `BACON_DUO_*` / `BACON_CURRENT_COMBAT_PLAYER_ID` 组队；占位英雄 `TB_BaconShop_HERO_PH` 按占位迁移；本局种族改读内存侧车；Duo 前二为胜、汇总分桶、读 `DuosRating`、查 Duo 榜；reference-data 3.0.211、部落整型表补 126                    | `hm-golden/tests/real_bg.rs`（6 个 CC0 真实 case，期望值取自日志与独立真值）；`bg/ops.rs` 真实形态单测；91 个合成战棋金标退役，理由逐个写在 `fixtures/golden/README.md`                                                      |
| WP-1B | 卡组模型与重连：断线回主界面后重连快照白存、伪装随从记错方、Beatrix 备牌 / Zilliax 模块 / 牌库整体变形、生成牌重复计数、补丁日未知卡记成异职业（B1-03 = CR-08、B1-09、B2-01、B2-02、B2-06～09、B2-13、B2-16、B2-18、B2-19、CR-50）                                                         | CREATE_GAME 一律缓存到 STEP 再定夺，批尾 `end_batch_into`；Zone 事件带 `block_ctx`，打出按 PLAY 块发起方归属、洗入按「块 × 牌库主人」计次；新规则表 `data/rules/deckModel.json`，`DeckVM.modelTainted` 时悬浮层降级为「≤n」；`PowerEvent::Rewind` 防御性去重；三处饱和运算                                                                | `hm-core/tests/deck_model_fixes.rs`（30 条，修前红）；`overlayDeckDom` ⑧；金标 421/421 不变                                                                                                                                  |
| WP-1C | 奥秘助手按英雄职业取池、不认锁定、竞技场用狂野全池，反制 / 濒死误算；规则表校验随 TS 归档失效；新机制计数器缺失（A1-05、B2-03～05、B2-10～12、B2-14、B2-15、B2-17、B2-20、B2-21）                                                                                                          | 解析器转发 CLASS / SECRET_LOCKED / COUNTER / PREPARE；候选池按奥秘自身职业求并、锁定不排除、竞技场用本赛季竞技场池；CR-46 标记只认打出方对手的 SECRET 区 TRIGGER；新增兆示 / 延系 / 拉法姆计数器，灌注 / 星舰协同走表，对手手牌「已预备」                                                                                                 | `hm-core/tests/secrets_counters.rs`（日志行 → 解析器 → tracker 全链路）；`hm-golden/tests/rule_tables.rs`（逐表 RuleExpect、奥秘池覆盖、变异核对）                                                                           |
| WP-1D | **重启复制战绩的第二根因**（跨午夜早 24 h）与追赶时间轴、观战守卫、会话目录、截断 / 读失败归并、log.config 编码、安装目录中文路径、日志格式漂移无信号（A1-01、A1-02、A1-06、A1-08、A1-09、B1-01、B1-02、B1-04、B1-06～08、B1-10～15）                                                      | 追赶统一为「文件尾锚定 + 回退计数反推首日」、在墙钟帧推进，时区经 `Engine::with_local_tz` 注入；重试回滚追赶状态；观战 token 按 hslog；会话目录只收完整时间戳命名、按创建时间取最新；截断按文件分别重置；log.config 逐字节保真；product.db 路径按 UTF-8 解码；格式漂移计数进 `logIngestError` 与悬浮层告警                                | `tz_catchup`（跨午夜 / 夏令时 / 多日 / 64 MiB 中途）、`replay_e2e` UTC+8 端到端、watcher / tail 纯函数用例、`hm-golden` `parse_errors`                                                                                       |
| WP-1E | **归档一个坏字节整份消失、满 2000 后每局卡 4–5 s**；备份不一致、换入失败静默放弃、清除战绩 journal 不推进、卡库缓存 / 下载劣化、网络冷却与代理（A2-14、A3-03、A3-05、B4-01～14、B4-16～19、C3-03、C3-12、F2-13）                                                                           | 归档按字节有损读、读失败不建索引；归档轻量投影缓存 + 增量索引；备份在各存储锁内复制、先冲刷；换入带退避重试、失败保留暂存；journal 推进到 committed；随包卡库更新时优先、下载条数劣化拒收；游戏 build 高于卡库时后台刷新（B2-09 卡库部分）；清除战绩前自动备份、toast 一键撤销                                                            | `hm-data/tests/matches_volume.rs`（增量索引 / 去重 / 恢复不重复，另有两个 ignored 基准）；`stores.rs` 回归用例                                                                                                               |
| WP-1F | **手拼 `hs` 漏 9 个字段**（HTTP 覆盖页地址拿不到、OBS / Twitch 恒未连接、提示音响两次）；竞技场开局码解码链删错、重抽不算选秀、模式未知跨表、按稀有度限张、一次性修复不读 Decks.log；卡库进度、窗口推帧、内存帧 id 校验（A1-07、B3-12～15、C1-01 = C2-01、C1-12、C2-02～07、C2-10、C2-14） | `build_hs_vm` 逐字段构造 `HsVM`，`cardsDb` 同样类型化，新增叶子锁 `ShellPlane`；开局码完整即整表替换，`Stores::retry_pending_arena_decks` 统一卡库就绪入口；REDRAFTING 算选秀态；取消限张、重放按事件去重；修复标记升 `arena-repaired-v3`；赛季摘要按普通 / 地下分列                                                                      | `app::tests::production_hs_covers_every_ts_field`、`stores::tests::cards_db_vm_covers_every_ts_field`（运行期契约：生产帧键集 = types.ts）；`one_shot_repair_rebinds_deck_codes_and_anchors_multi_day_sessions` 等（修前红） |
| WP-1G | 独立面板被夹回主屏、最小化到托盘仍弹主窗、设置写序与托盘读改写竞争、自启 Run 值不加引号、代理凭据明文、secrets.json 非 0600、皮肤预设收任意路径、tauri GHSA、WebView2 在线引导、卸载残留（A2-03、A2-06、A2-09～11、C3-09、C3-11、C3-15、E1-06～11、E1-16、F2-17）                          | 面板按所在显示器夹取；`SettingsSequencer` 按 invoke 到达序裁决；自启一律经 winreg 写带引号的 exe；代理剥 userinfo、诊断打码；secrets 单实现 0600；预设底图只收 skins 树内；tauri 2.11.6；`embedBootstrapper` + 安装包 40 MiB 预算；卸载删 `%APPDATA%\HearthMate`；跟窗与内存读取解耦（D-19）；MSRV 1.89                                   | `display_matching_*`、`windows_autostart_plan_*`、`settings_order_*`、`save_rejects_*` 等纯函数与接线守卫；`installerHardening.test.ts`（6 条）                                                                              |
| WP-1H | 「需重启炉石」点一下就绿、热键被说成锁定键、任何 err 都说「未找到炉石」、深链落回状态页、内存读取开关藏在专家模式、没有关于页（C2-08、D1-11、D1-12、D1-14、F2-01～03、F2-05、F2-07、F2-10、F2-12、F2-14、F2-19）                                                                           | 按炉石进程创建时间判定是否需重启、炉石在跑却无日志时告警；热键文案改「整层显示 / 隐藏」、普通模式露出锁定行；结论条按第一条 err 行复述；安装目录「浏览…」+ Rust 校验回显；内存读取开关进普通模式并告知 EULA 风险；「关于」页（D-11 数据来源标注）；入口拆成 `createMainApp` / `createOverlay`                                             | `mainAppDom` / `overlayEntryDom` 真入口 DOM 用例；`log_config_restart_stays_pending_until_hearthstone_really_restarts` 等（修前红）                                                                                          |
| WP-1I | 浅色基底对比度 1.05:1、传说星标不显示、死导出 / 孤儿键 / 死样式、modal 与可访问名、复数与全角标点、CSP `unsafe-inline`、一批主窗视觉问题（C2-15、C2-17、C2-18、C3-02、D1-03～10、D1-15～21、D2-01、D2-09～22、D2-26、D2-27）                                                               | 侧栏 / 页头按真实底色取色、浅色主题进对比度矩阵；卡行拼小写稀有度类；删 13 个死导出、16 个孤儿键、51 个死样式类，i18n-audit / unused-exports 补盲区；皮肤校验产出 `{code, params}`；去掉 `style-src 'unsafe-inline'`；Tauri 桥补回行为测试                                                                                                | `skin.test` / `tokens.test` 对比度矩阵；`tauriBridge.test.ts`（30 条）；`i18nAudit`；`rendererI18nResidue`                                                                                                                   |
| WP-1J | 等待卡被整建删掉、对手头部胶囊越界、浅色皮肤下舞台格与英雄名不可读、部落行被裁、低样本只靠透明度、卡名 tip 重复、按卡组码文本认当前卡组（A3-04、A3-07、D1-13 = D2-25、D2-03～06、D2-08、D2-23、D2-24、D2-28）                                                                              | 整建前摘下等待卡、教练提示确认显示后才计数；舞台色按深底取（`--hm-stage-*`）；低样本改「○ + 样本少 + 样本量」、影响值加 ▲▼；按牌表指纹认卡组（`shared/deckFingerprint.ts`）；构筑面板只放 W-L、战棋四项进战棋面板                                                                                                                         | `fixtures/overlayHost.ts` 起真入口的接线用例（`overlayWaitingDom`、皮肤注入计数）；`deckFingerprint.test.ts`；`overlayUiLocks` 对比度核算                                                                                    |
| WP-1K | 数据来源与许可无声明、README 仍宣传战斗模拟、金标缺失照绿、解析器锁中毒后整场停解析、复杂度门禁未生效、测试桩八份手抄、构建链静默内嵌旧前端、规格漂移（C3-01、C3-04、C3-10、C3-14、C3-18、C3-19、C3-21、E1-12～14、F2-18、F2-20、F2-21）                                                   | LICENSE / NOTICE / THIRD-PARTY-NOTICES 随包（D-11 口径）；README 拆「用户指南」、删模拟承诺；`require_golden` 缺即失败；`lock_or_recover` 中毒自愈；`#[expect]` 取代 allow、`cognitive_complexity` 开启并记基线；`hm_core::test_support` 共用桩；`npm run build` 末尾自带装配；新增补丁日 SOP（[`rust/03`](rust/03-补丁日与规则维护.md)） | `licenseNotices.test.ts`、`buildManifest.test.ts`；`poisoned_*_parser_lock_recovers`；夹具目录改名后 hm-golden 15 个测试二进制全红（反证）                                                                                   |

C2-09（17 个无读者 VM 字段逐字段定性）批 1 未做，顺延批 2 随 D-1 契约生成处理，仍按改进计划 §3.7 跟踪。

**上一轮条目结案 / 更正**（编号见 [改进计划-2026-09-22.md](改进计划-2026-09-22.md)）：

- CR-14 **修错**：依据的战斗模型与真实日志相反；B3-04 改为战斗阶段不记占用、商店开始时按 PLAY + HAND 整份重算。
- CR-16 结案：`Race.ABERRATION = 126`（reference-data 3.0.211 与 HearthDb 同值），两份部落整型表已补，侧车报上来的畸变不再丢弃（B3-17）。
- CR-17 **修漏**：真实根因是占位英雄 `TB_BaconShop_HERO_PH` 被当 Bob，不是「候选在 HAND 带 HEALTH」；B3-02 已修。
- CR-18 已修：真实 Duo 名次 1–4、前二为胜，汇总与今日摘要单人 / Duo 分桶（B3-11；渲染层尚未展示 Duo 桶，见 [ROADMAP §2](ROADMAP.md)）。
- CR-19 前提不存在：真实日志没有「队友 Player 实体」；Duo 组队改按 `BACON_DUO_*` / `BACON_CURRENT_COMBAT_PLAYER_ID`（B3-05）。
- CR-08 = B1-03 已修；CR-50 并入 WP-1B 已修（两条上一轮都没排进工作包）。
- Q8 结案（D-16）：份数表与 wiki.gg 现行表一致，Duo 同表并放开「余 n」；已从 §6 删除。
- 本文 §1 #8 / #9（战棋云端场均与对手 MMR、`bgLastCombat`）此前只在合成形态下成立，B3-01～05 之后在真实日志下生效，待真机复核。

**顺带更正的台账错误**：

- 「有一份真实战棋 Duo 夹具」不成立：初版 421 个 power case 里只有地下竞技场 1 个是真实日志，战棋 case 全是合成 DSL。现有真实战棋 case 是 B3-18 引入的 HearthSim CC0 日志（Duo 那份由 annotated XML 转写）；§2.2 E1 与 ROADMAP §2 已改写。
- 「`BACON_SUBSET_*` 挂在 GameEntity」不成立：2019 / 2022 / 2024 的真实日志里都挂在随从上，GameEntity 上从来没有；本局种族改读内存侧车，解析器不再转发 GameEntity 上的该标签（B3-07）。

### 1.6 第二轮批 2–4 + 独立审阅修复（2026-09-23/24，WP-2A/2B/2D、3A、4A～4F、IR-data、IR-UI）

条目场景、位置与修法见 [改进计划-2026-09-23.md](改进计划-2026-09-23.md) §3–§9，合并号与逐包偏差见该文 §12 状态表；独立审阅原文与逐条修复状态见 [独立审阅-2026-09-23.md](独立审阅-2026-09-23.md)。批 2C（业务下沉）未开工，按用户决定顺延；批 3 视觉余项（D2-07 / UI-07 / UX-3 / UI-18 / D2-30）移交 3B（3B 未开工），现已由独立审阅第二波 PD 完成（D2-30 为逐项评估提请），见 §1.7。每包一行，只记落地要点与关键回归；P1 / P2 独立审阅条目的提交号见独立审阅文档。

| #           | 问题                                                                                                                                                                                                  | 落地                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | 回归                                                                                                                                                             |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| WP-2A       | 日志快速路径慢、S3/S4 投递未做、覆盖页 / OBS / 战棋榜手拼帧成本高、设置 / 字典 / log.config / 品质写盘在锁内、watcher 阻塞 tokio worker（B1-05、C1-03、C1-05、C1-06、C1-07、C1-08、C1-13）            | 手写 `split_log_line` / 时间段解析与 `memchr` 扫描（逐位等价正则对拍）；广播改全局一次投递、数据面并入广播锁；热帧由类型化 `AppState` 直出、settings / bgPool 分片按修订号记忆化；OBS / 覆盖页 / 战棋榜改走引擎窄接口；设置写盘拆锁内 stage / 锁外 IO（新增 `settings_io` 落盘串行闸）、字典与 log.config 同样挪出、品质档案锁内序列化锁外写（新增 `LockRank::QualityIo`，`ALL` 20→21）；watcher 挪专用 OS 线程 `hm-log-watcher`，追赶按块推进进度                                                                                             | hm-core `log::{time,power,tail}` 正则对拍与 memchr 等价测试；hm-app `state/app/engine/context/stores/watcher` 全套改写；`lock_order` 计数对拍                    |
| WP-2B       | Engine 困在 Ctx 里，读者（穿透 / OBS / 覆盖页 / 战棋榜等）取锁等喂行与建帧；114 个编排函数绑死 `AppHandle<Wry>` 无法单测；三处进程级 static                                                           | 引擎移出 Ctx，收成单写者 `EngineHost`（新增 `LockRank::Engine` 排第一位，写用 `with`，只读用 `facts()` / `last_frame()` 不取锁）；12 个编排函数泛型化 `R: Runtime` + MockRuntime 接线测试；`ARENA_MEM_DECK` / `PUBLISHED_FRAME_STATS` / 渲染层日志闸三处 static 收进 `Stores` / `AppContext`（新增 `ArenaMemDeck` / `ArenaFrameStats` 锁，`ALL` 21→24）；核对 Settings 锁外写全部落地并补源码守卫。S5 只做成「单写者槽 + 发布快照」，未上专用线程 actor；Ctx 未收缩成独立 `ShellState`（详见改进计划 §4.4 偏差说明）                           | 新文件 `wiring_tests.rs`（11 条接线测试）；`engine_host::tests`；`context::tests`                                                                                |
| WP-2D       | 手写 `types.ts` 与 Rust 契约漂移、IPC 返回值手写、66 个 VM 字段零读取（C2-09 16 个 + IR-G1c-11 补报约 50 个）、旧对照目录遮住 CI 守卫、前端桥迟到的旧 `get-state` 回包盖新值                          | ts-rs 生成物入库 `src/shared/contract/*.ts`，删除手写 `types.ts`，前端改 import；IPC 信封一族与三种载荷改由契约类型构造；C2-09 + IR-G1c-11 共约 66 个字段逐字段定性（接 UI / 删除 / `#[serde(skip)]` 内部保留）；新增 `store-versions.json` 版本旁路与向前迁移框架（D-2）；C1-11 生成 TS/Rust 对拍向量 `vectors.ts`；IR-G-13 让 CI 断言 `src/shared/generated` 不存在；IR-G-05 前端桥分片 / 字典按 seq 取舍；随 D-5 删除战斗模拟契约 `BgVM.sim*` 与 `showBgSim`（F2-11）                                                                       | `ts_contract.rs` 生成链门禁（`HM_TS_BLESS=1`）；`contractVectors.test.ts`；`tauriBridge.test.ts`                                                                 |
| WP-3A       | 悬浮层锁定 / 落位 / 缩放批 3 项，加独立审阅转派的穿透冷启动死锁（IR-F-01，P1）、独立面板窗不分模式同显（IR-F-02，P1）、全屏层与独立窗语义矛盾（IR-F-03）、热键双执行（IR-F-05 / IR-G-04）             | 全新安装首启默认锁定穿透（老用户不变）；面板位置改存「锚边 + 比例」，旧像素一次性迁移；锁定态拖柄淡出不上报矩形，按住 Alt 临时取消穿透（含调度评分格悬停）；自动基准缩放 `clamp(客户区高/1080, 0.8, 2) × 用户倍率`；默认落位按比例贴边避让结束回合区（历史栏只在 ≥21:9 才被让开，更窄比例上对手面板仍会压住它，属有意保留）；奥秘框移到对手英雄簇右侧；未锁定冷启动首帧主动上报一次穿透矩形；独立面板窗按对局模式（构筑 / 战棋 / 选秀）分窗显隐，空窗整窗可拖；锁定 / 下一套热键悬浮层只反馈不重复写设置；下一套热键与剪贴板改按牌表指纹认卡组 | 新增 `overlayPlacement.test.ts`、`overlayColdReportDom.test.ts`、`overlayBgSessionDuoDom.test.ts`；Rust `policy::tests::extra_panels_follow_the_game_mode` 等    |
| WP-4A       | 对手原型不入库、无对阵矩阵、原型库刷新未接线、对手剩余牌无逐张概率（F1-03、F1-09）                                                                                                                    | 结算写入 `oppArchetype`（历史用 `oppPlayed` 离线回填并标「回填」）；战绩页「原型 × 我的卡组」矩阵 + 刷新对话框；对手剩余牌逐张概率标「推测」并淡化下回合打不出的牌；集成后修复 IR-G3-01（原型改按稳定 `cloudKey` 查环境胜率，不再拿本地化名碰 Firestone slug）                                                                                                                                                                                                                                                                                 | `rendererArchetypeMatrix.test.ts`、`overlayOppGuessDom.test.ts`、`overlayOppArchetypeCloudDom.test.ts`；hm-golden `archetypes` 族                                |
| WP-4B       | 无个人留牌统计、无战棋 MMR 曲线（F1-02、F1-04）；顺带修 Duo 局从战绩汇总消失（IR-B-06，P1，主窗部分）                                                                                                 | 调度结束记 `mulligan{initial,replaced,final,coin}`，落库前按当时 meta 写建议快照；按「卡组 × 对阵职业」出留牌率与一致率；战棋单人 / Duo MMR 曲线 + 今日会话回顾；修 Duo 名次按前二判色、只打 Duo 时战绩页 / 状态页三格 / 战棋分按 Duo 桶显示                                                                                                                                                                                                                                                                                                   | `rendererMulligan.test.ts`、`rendererBgInsights.test.ts`、`rendererDuoBuckets.test.ts`（5 条）                                                                   |
| WP-4C       | 战棋饰品 / 黑暗赠礼选择无数据参考、无随从 / 种族置顶（F1-07、F1-05）；顺带修 Duo 升本因 `TagTransfer` 清零被重复计次（IR-B-01）                                                                       | 饰品四选一 / 黑暗赠礼三选一识别 + 战绩记选择；Firestone 饰品统计（黑暗赠礼无公开云端数据，只做本机统计）；随从 / 种族图钉置顶，商店高亮；`PLAYER_TECH_LEVEL` 为 0 不再覆盖等级、不记升本                                                                                                                                                                                                                                                                                                                                                       | `bg::offers::tests`、`bgOfferDom.test.ts`、`bgPinsDom.test.ts`；hm-golden `real_bg` 新增/改写 case                                                               |
| WP-4D       | 传说组无整组分、重抽无整副排序、无对手传说组提示（F1-06）；顺带修 IR-B-02～05（一次性修复漏纠正存量轮次 / Decks.log 有损读 / redraft 金标未改真实行文 / 冷启动追赶稀有度盲区）                        | 传说组按整组均分推荐；重抽阶段整副按云端分排序，标最低 5 张「可考虑替换」；本机累积「传说 → 组卡」表，对手打出其一时列出其余（标「本机学习」）                                                                                                                                                                                                                                                                                                                                                                                                 | `arena_pick_score::tests`、`arena::packages::tests`（11 条）、`overlayArenaAssistDom.test.ts`；hm-golden `arena`（redraft 金标手写）                             |
| WP-4E       | 无不上传也能用的盘面回放 / 图文战报（F1-10）                                                                                                                                                          | 每局保存压缩 Power.log 片段（新文件 `replays/`，保留上限 150 个 / 256 MiB），hm-core 重放出逐回合快照 + 文字战报；环境卡组浏览 + 一键导入；顺带发现并修构筑云统计端点拼写（`past-seven/past-three` 应为 `past-7/past-3`，403 → 200）                                                                                                                                                                                                                                                                                                           | `hm_core::replay::tests`、hm-golden `replay_turns`；`rendererBoardReplay.test.ts`、`rendererMetaDecks.test.ts`                                                   |
| WP-4F       | 大陆网络可用性未验证、卡图 / 卡库无镜像覆盖（F1-08）                                                                                                                                                  | 数据源基址（卡库 / 卡图 / 国服）进覆盖文件；慢网判定 + 「离线快照模式」；国服官网卡牌接口兜底中文整卡图（无字符串 cardId，兜底不了卡名）                                                                                                                                                                                                                                                                                                                                                                                                       | `net::sources::tests`、`net::health::tests`、`cards::cn_official`                                                                                                |
| IR-data     | 独立审阅在数据持久化读路径 / 备份恢复找出 17 条问题，含 P1 · 落库重试耗尽后永久丢失（IR-C-01）                                                                                                        | 耗尽 / 挤出改为「暂停重试」，启动与下次落库成功后重新入队；换入成功后原文件发布成标准 `pre-restore` 备份包；`MatchRecord`/`SavedDeck` 末尾加 `extra` 保留未知字段；归档索引去重、清除只留 3 份 pre-clear 包等 15 条修复，2 条（IR-C-13 真机项、IR-C-14 需拍板）跳过                                                                                                                                                                                                                                                                            | hm-data `matches::pending/store` 全套；hm-app `stores::tests` 落库重试族                                                                                         |
| IR-UI       | 独立审阅在主窗找出 P1 · 全部模态框贴左上角（IR-H-01，`* {margin:0}` 压掉 UA 居中）等问题                                                                                                              | `dialog.hm-modal` 补 `margin:auto`；结论条 / toast 溢出收缩；破坏性确认键改动作词；关于页数据来源按 NOTICE 校正；全新安装按系统 locale 落语言等 13 条修复，6 条（IR-E-04/05/06/09 评估后跳过，E-08/10/12～15/17～18/21～22 时间不足未做）                                                                                                                                                                                                                                                                                                      | `layoutLocks.test.ts`、`rendererModal.test.ts`、`rendererSettingsSnapshot.test.ts`、`mainAppDom.test.ts`                                                         |
| 批 2–4 集成 | 11 个包分支依序合入 `int/batch234`（基线 `a36fd7c`），跨包接口冲突（引擎泛型化适配、`compose_frame` 字段并集、金标三方结构合并等）与门禁假红（duo_trinket 行号、回放行动方读法、r2 计数误判）逐一收口 | 主线快进到 `53a877a`（未推送）：`EXPECTED_I18N_KEYS` 1680、`IPC_COMMANDS` 62、主窗 / 悬浮层暴露面 62 / 15、`AppSettings` 101 键、`LockRank` 24                                                                                                                                                                                                                                                                                                                                                                                                 | `npm test` 643/643；`cargo test --workspace --all-features` 1808 通过 / 0 失败 / 6 忽略；clippy 0（含 Windows 交叉）；ts-bless / 金标 bless 零差异；金标审计通过 |

**架构与契约约定（批 2 起生效，供后续包遵循）**：

- 引擎访问一律经 `AppContext::engine()`：写用 `with`，整段只读查询用 `read`，只要一两个字段的读者用 `facts()` / `last_frame()`（后两者不取任何锁）。`Ctx::tracker` 是迁移期适配句柄，新代码禁止使用。
- 设置写盘一律走锁外路径：`AppContext::write_settings` / `flush_settings` / `write_settings_ordered`；禁止在 `ctx.with` 闭包里直接调 `settings.set` / `flush`，有全仓源码守卫 `settings_writes_never_bypass_the_out_of_lock_path`。品质档案写盘走 `Stores::flush_quality`（锁内序列化、锁外写）。
- `LockRank` 全序现为 24 项（新增 `QualityIo`、`Engine`、`ArenaMemDeck`、`ArenaFrameStats`）；持任何存储锁不得取引擎，引擎锁内不得进 Ctx。
- 契约由 ts-rs 从 Rust 生成，产物入库 `src/shared/contract/*.ts`，渲染层与新测试一律从这里 import，不再手写 `src/shared/types.ts`；新增契约类型要在 `ts_contract.rs` 的 `modules()` 登记。
- `MatchRecord`（及 `SavedDeck`）末尾 `#[serde(flatten)] extra` 保留未知字段（新旧构建互相兼容）；各包在结构体末尾新增具名字段时，`extra` 必须留在最后一位，并把新字段名追加进 `MATCH_RECORD_KEYS` 快路径（漏加时探针兜底，只是多一次反序列化）。

### 1.7 独立审阅 P2 第二波（2026-09-24，PA～PE + FIX-r4）

独立审阅余下 25 条 P2 由五个包在 `c191a8d` 上并行修复，经 `int/p2wave` 集成到 `ab666e1`（未推送）。逐条红测 / 修复提交与验收结论见 [独立审阅-2026-09-23.md](独立审阅-2026-09-23.md) 修复状态 §2.2 / §3.1，合并号与偏差见 [改进计划-2026-09-23.md](改进计划-2026-09-23.md) §12 状态表，真机项见 [Windows真机验收计划-2026-09-22.md](Windows真机验收计划-2026-09-22.md) §3.4。每包一行。仍未修的 r1 残留（P3）：IR-A-02-r1、IR-F-04-r1、IR-F-07-r1、UI-18-r1、IR-E2-08-r1、IR-A2-01-r1、IR-H2-02-r1。

| #                   | 问题                                                                                                                                                                                                                                                                                                                                                             | 落地                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | 回归                                                                                                                                                                                                                                                                  |
| ------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| PA                  | 宿主帧与日志 7 条：追赶游标水位跨局钳制，重启多出战绩（IR-A-01）；退出观战后自己排队的对局不记（IR-A-02）；日志摄取告警翻转不推帧（IR-D-01）；偏移失配提示不锁存（IR-D-02）；进程内内存采样周期被截到 500 ms（IR-D-03）；选秀读不到候选不报 arenaMiss（IR-D-04）；手填 hsPath 的拒绝原因不当场重算（IR-D-07）                                                    | `LogDayCursor::begin_game()` 开局放掉上一局水位；从自己排队的界面进 GAMEPLAY 且无新观战标记时清陈旧观战标志（只兜实时路径，追赶窗口残留 IR-A-02-r1）；引擎记账上次交给驱动方的 `logIngestError`，翻转即广播；VM 与排程改用 reader 锁存的 `offsets_suspect`；`ReaderCadence` 复用侧车 `Scheduler` 到期语义（2 s 心跳 / 5 s 疑点退避，失配提示约 20 s 出现）；arenaMiss 条件改为候选未命中且当前模式牌集未满 30 张；set-setting 含 hsPath 追加 `refreshHsInstallDir` 副作用，探测一拍按变化推帧                                                                                                                          | hm-data `tz_catchup`；hm-app `engine::tests`、`wiring_tests`、`memory::tests`、`ipc::core::tests`；hm-memory `runner` / `sched` 单测                                                                                                                                  |
| PB                  | 密钥缺失原因不可区分，后端错误被吞成 None、Electron 旧密文被报成认证失败（IR-D-06）；OBS 重连后录像所有权不按实况收敛（IR-D-08）；切覆盖页语言会重启监听并与旧监听抢端口（IR-D-09）                                                                                                                                                                              | `SecretStore::get` 改 `Result<Option<String>, String>`，逐键登记 `SecretIssueKind`（缺失 / 后端错误 / Electron 密文），经 `HsVM.obs_secret_issue` / `twitch_secret_issue` 下发，界面文案与深链已接（`EXPECTED_I18N_KEYS` 1680→1686）；`owned` 提到 `obs_task` 作用域跨重连存活，重连后先查 `GetRecordStatus` 再经 `reconcile_after_reconnect` 收敛；`lang` 改 `Arc<RwLock<Lang>>` 原地热更新、不碰监听套接字（FIX-r4 补「新请求值等于已绑定端口」判据）                                                                                                                                                                | hm-app `settings::tests`、`app::tests::secret_issues_reach_hs_distinctly`、`integrations::obs::tests`（4 条）、`integrations::http_overlay::tests::switching_lang_does_not_restart_the_listener`；`mainAppDom.test.ts`「IR-D-06」                                     |
| PC                  | 金标审计 raw 行能放行被修改的 `vm.json` / `records.json`（IR-G-01 = IR-G2-01）；IPC 形参门禁只对拍两份手抄表（IR-G-02）；push 审计按 `before` 取范围，上次越界的提交下次审不到（IR-G2-02）                                                                                                                                                                       | `planAudit` 新增 strict：raw 不放行 M 状态的可比对 JSON，`records.json` 纳入可比对，`rawStrictSinceCommit` 只对新提交生效、历史 bless 不追溯；新测试扫描 `#[tauri::command]` 真实签名（剔除 AppHandle / Window / State，换 lowerCamel）对拍 `IPC_CHANNEL_POLICY.args`；push（含首推）恒定排除远端其它分支已有的提交，不看 `before`；`fixtures/golden/README.md` 与 `rust.yml` 注释同步                                                                                                                                                                                                                                 | `goldenDiffCheck.test.ts`（IR-G-01 两条、IR-G2-02 红测、A3-01 改写）；hm-app `ipc::tests::command_args_match_real_signatures`                                                                                                                                         |
| PD                  | 悬浮层 7 条：nodeck 阶段规则波及所有面板（IR-F-04）；锁定后钉住的大图 / 图例 / 弹层关不掉（IR-F-06）；整局告警只接卡组面板（IR-F-07）；放大或拖低后面板底栏出屏（IR-F-08）；竞技场显隐热键对三选一舞台无效（IR-F-09）；战棋环境区挤成窄列被裁（IR-F-10）；战棋局对手面板从战棋面板下露出（IR-F-20）。另收 3A 移交的视觉余项 D2-07 / UI-07 / UX-3 / UI-18 / D2-30 | 阶段规则只藏卡组面板，战棋局不进 nodeck；锁定翻转收起卡图（含钉住）/ 图例 / 工具弹层 / 自绘说明；告警走 `ingestAlertKeys` 单源并接到战棋面板与独立对手窗，删 `#bg-combat` 死宿主；`overlayPanelAutoMaxHeight` 按上缘与缩放折算行内 max-height；热键收起 / 放回三选一舞台；环境区单列、金币 / MMR 行可折行；战棋局全屏层隐藏对手面板；对手手牌 ≥7 张揭示牌去卡名、≥9 张错层（阈值待真机）；面板去 backdrop-filter，实际不透明度 < .7 加文字光晕（下限 .6 不做）；锁定角标；forced-colors 兜底（悬浮层 + 两窗共用卡牌行 / 焦点环，主窗专有组件未覆盖 → UI-18-r1）；D2-30 逐项评估出 8 项提请清单（PD 报告 §7，不作缺陷） | 新文件 `overlayPanelsIrDom.test.ts`（8 条）、`overlayOppHandDenseDom.test.ts`；`overlayUiLocks` / `bgOverlayDom` / `overlayPlacement` / `overlayCounters` / `overlaySoloEntryDom` 补断言                                                                              |
| PE                  | 补审杂项：剩余法力漏算临时水晶与过载锁定（IR-A2-02）；规则表 id 碰撞与自相矛盾过滤器导致生成池错条目（IR-A2-01）；组卡器搜索结果浅色下卡名 / 宝石对比度不足（IR-H2-01）；`color-scheme` 重复声明与 skin.ts 冗余内联（IR-E2-08）。另收验收打回的 IR-H-02 与 r1 残留 IR-B-06-r1、IR-H-03-r1                                                                        | 剩余法力 = `RESOURCES + TEMP_RESOURCES − RESOURCES_USED − OVERLOAD_LOCKED`（各项钳 0），解析器转发 `TEMP_RESOURCES`（三份金标 `events.jsonl` 随之 bless）；`gen_pool_of` 精确 id 优先、再剥前缀兜底，`CORE_EDR_001` / `EDR_001` 分条、`TLC_479` 改固定 token 集，新增自相矛盾过滤器护栏（两条重护栏未做 → IR-A2-01-r1）；搜索结果卡名改 `--hm-text`、职业后缀拆 `.t-3`；删重复声明（真层叠冒烟未做 → IR-E2-08-r1）；结论条 `.lead` 改 `flex-basis:0`；只打 Duo 时隐藏空的单人英雄表；`#clear-matches-msg` 补 `overflow-wrap:anywhere`                                                                                  | hm-core `tracker_smoke`、`dynamic_related`、`tracker::views::tests`；hm-golden `rule_tables::gen_pool_filters_are_not_self_contradictory`；`renderShellFixes.test.ts`、`rendererBuilder.test.ts`、`layoutLocks.test.ts`、`rendererDuoBuckets.test.ts`                 |
| 第二波集成 + FIX-r4 | 5 包依序合入 `int/p2wave`（基线 `c191a8d`，无手工冲突解决）；r4 门禁失败 cargo 6 条、npm 2 条；IR-H2-02（浅色下卡图行行态卡名与未知宝石对比度不足）PE 判为「无主窗侧可改」未修，由修复代理复核后直接修复                                                                                                                                                         | `int/p2wave` @ `ab666e1`（未推送）：IR-D-09 改实现、IR-A2-01 改测试、IR-A2-02 改夹具，金标 `TEMP_RESOURCES` 有意变化按 strict 口径改写 `BLESS.allow` 并 bless amend；UI-07 注释措辞、L-23 锁改单源行为断言；IR-H2-02 浅色下行态卡名垫面板面色底片、未知宝石白字（含主窗卡组页 `.deck-row`）；`EXPECTED_I18N_KEYS` 1686；验收（ACCEPTANCE-LOG §4）第二波抽查 10 条与 IR-H-02 返工复验全部通过，两波合计抽查 16/39（41%），验收方同意主线 @ `ab666e1` 推送                                                                                                                                                               | `npm test` 672/672；`cargo test --workspace --all-features` 1837 通过 / 0 失败 / 6 忽略；clippy 0（含 Windows 交叉）；ts-bless / 金标 bless 零差异；金标审计通过；`lightTileRowStates.test.ts`（3 条）；30 条修前红 / 修后绿见归档 `impl/test-runs/r4/P2-evidence.md` |

### 1.8 第三波 r5（2026-09-24，用户要求「梳理未完成的工作继续完成」）

覆盖独立审阅剩余 102 条「未覆盖」（A/A2/B/D/F/G·G2/G1c/G3/H2 十组）+ r1 残留 7 条，共 11 个实现包 + 6 轮验收打回 / IR2 收尾修复，在 `3cb9208` 上并行、经 `int/r5` 集成到终轮头 `4fe3aac`（后续 IR2 收尾继续跑到 `85b68c6`）。逐条红/绿提交、偏差理由见各包报告路径（[改进计划-2026-09-23.md](改进计划-2026-09-23.md) §12「状态表（续）」已登记），条目级台账见 [独立审阅-2026-09-23.md](独立审阅-2026-09-23.md) §5、IR2 7 条 P1 修复见 [独立审阅IR2-2026-09-24.md](独立审阅IR2-2026-09-24.md) 修复状态。

| #                          | 问题                                                                                                                                                                                | 落地                                                                                                                                                                                                                    | 回归                                                                                                        |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| r5-core                    | IR-A/A2/B 组 30 条：规则表装表前未知触发名/算子/键名不留痕会误排除、重连白名单遗漏批 1 字段、法术法力不饱和、Duo 队友与前二着色缺失、战棋血线只剩末几轮、亡者归来鱼人池漏对手墓地等 | 规则表装表护栏改「登记空规则=永不排除」；`ConstructedSession` 176 字段穷尽解构护栏；法术法力/深渊诅咒改饱和运算；`BgHeroVM.isTeammate`/`BgVM.isDuo`；血线采样上限 16→40 轮、覆盖整局；`PoolKind::Murloc` 取双方墓地并集 | hm-core `deck_model_fixes.rs`/`dynamic_related.rs`/`bg_tracker.rs`；hm-golden `rule_tables.rs`/`real_bg.rs` |
| r5-data                    | IR-C/G/E/H2 组 12 条：从备份恢复未清清空 journal、云统计校验器与解析器口径不同、含归档行的写操作必失败、卡图协议等待超时 10s、竞技场表外牌仍给构筑胜率                              | 恢复换入时一并挪走清空 journal 与恢复副本；draft/概览校验与解析器同口径；归档行支持只读操作、笔记只读；卡图等待/回源超时降到 5s+30s短负缓存；竞技场表外/样本不足不给构筑胜率                                            | hm-data `fs::restore`/`cloud::parse`/`matches::store`；hm-app `card_art`/`stores::tests`                    |
| r5-integ                   | IR-D-10～21、G1c-09/10 共 14 条：Twitch 重连退避不归零、OBS 握手不设超时、token 重置提示被清、settings 写失败不补偿凭据后端                                                         | 抽出 `TwitchBackoff`；OBS 整握手罩超时+停机可打断；`OverlayTokenSession` 提示位进程内粘性；写失败补偿凭据后端、补偿不了下次保存重写                                                                                     | hm-app `integrations::*::tests`、`settings::tests`、`context::tests`                                        |
| r5-shell                   | IR-D-22～28、B-10、G-14/15、G3-06/08、E-05/08、H-10、A-02-r1 共 15 条：面板几何落盘假防抖、跟窗用逻辑像素跨 DPI 错位、独占全屏按 DWM 遮蔽误判、偏移失准帧仍采信候选                 | 面板几何真防抖（每面板一个在途定时器）；跟窗改下发物理像素；独占全屏改 Shell D3D 判定；`drop_untrusted_reads` 疑点帧不采信候选/商店/悬停卡                                                                              | hm-app `windows::tests`/`policy::tests`/`engine::tests`/`watcher::tests`；hm-memory `window::tests`         |
| r5-infra                   | IR-E2-08-r1、G-06/16、D-29、E-21、G2-03～07、G3-04/05/09、G1c-06/12 共 14 条：CI 无真层叠冒烟、IPC 命令数漂移、`#[allow]` 回流、第三方声明模板占位                                  | 新增 `scripts/cascade-smoke` 真 Chromium 冒烟套件；修正 IPC 命令数/归档路径注释；`#[allow]` 回流改 `#[expect(reason=…)]`；WebView2 许可证条目补齐（3 组模板占位交 r5-g3）                                               | `src/test/licenseNotices.test.ts`（新断言暂留红交 r5-g3）、`toolchainConfig.test.ts`                        |
| r5-ui                      | IR-E-04/06/10～18/22、H-07/09、H2-07～11、G1c-05/08 共 20 条：「高级」死开关、竞技场参考榜空态无说明、结论条最多 3 主动作未接线                                                     | 删「高级」开关、计数器按 tone 五类折叠；结论条常驻 3 按钮 +「更多」，err 态固定「去设置」；竞技场参考榜按原因分五档文案                                                                                                 | 新文件 `settingsR5Dom`/`statusR5Dom`/`rendererR5Units.test.ts`                                              |
| r5-uicss                   | D2-30 结构偏差、IR-E2-01～12（部分）、H2-03/05/12/13/14、UI-18-r1 共约 20 条                                                                                                        | 两列断点从 1100 降到 900（后由 FIX-r5 改 780）；滑杆 `--fill` 按值写、卡组库条目并成单行；forced-colors 补主窗专有组件兜底（一半）                                                                                      | `layoutLocks.test.ts`（12 条新锁）、`tokens.test.ts`                                                        |
| r5-overlay                 | D2-30#4、IR-F-10 收口、F-04-r1/F-07-r1/H2-02-r1、F-11～19/21、H2-06、G1c-03/04/07 共 17 条：战棋面板头部缺回合/酒馆/金币胶囊、悬浮层告警行按 12 字硬截                              | 战棋头部三枚胶囊 + 生命曲线改折线双色图例；告警行整句写入交 CSS 省略；奥秘候选行专家面板与浮窗收成一处 `secretRows.ts`                                                                                                  | 新文件 `overlayR5Dom`/`overlayR5Units.test.ts`                                                              |
| r5-g3                      | IR-G3-02/04/05/10 共 4 条：第三方声明模板占位（ISC/MIT/BSD-3）、依赖闭包朴素 resolve 比实际链入闭包多 38 个 crate、卡图回源链/ISO 解析各有两份                                      | `about.toml` 补 `clarify` 指向真实原文 + WebView2 SDK 许可证；`runtimeClosure` 按特性+msvc 目标重推，325=325；卡图回源链/ISO 解析/战棋池份数各收成一份                                                                  | `licenseNotices.test.ts`（新增闭包比对用例）、`contractVectors.test.ts`                                     |
| r5-tls                     | IR-D-14 改判：OBS `wss://` 被直接拒绝，用户改判「应支持 TLS」                                                                                                                       | 打开 obws `tls` 特性，wss 真走 TLS、失败不回落明文；顺带修复进程级 rustls provider 未装默认会 panic                                                                                                                     | hm-app `integrations::obs::tests`（3 条新增）                                                               |
| r5-bgsplit + FIX-r5b-rs    | IR-H2-04 后半：战棋前四记 WON 混进总胜负/场次/月份/连胜/Twitch `!wr`/归档索引                                                                                                       | 拆出非战棋口径，战棋单独给场均名次+前四率；`!wr` 与归档索引按用户 09-24 13:2x 拍板补齐两个余项                                                                                                                          | hm-data `matches::store`/`record`/`archive`；hm-core `session_tests`                                        |
| FIX-r5、r5b-ui、c、d、e、f | 各包分支门禁交叉失败、验收打回 5 条（R5-X1/X2、IR-H2-02-r2、IR-E2-05 重修）、IR2 新发现 7 条 P1                                                                                     | 断点最终定 780；战绩表 sticky 表头改包裹不建纵向滚动容器；悬浮层令牌统一 `tileSurfaceTone`；结论条按真实宽度换行；悬浮层 `focusable(false)`                                                                             | `test-runs/r5/summary-final-4fe3aac.txt`、`test-runs/r5/cascade-smoke/`                                     |

**终轮门禁（`4fe3aac`）**：npm 793/793、lint/format/i18n 过、cargo 1935/0/7、clippy 0、winclippy 0、ts-bless/金标 bless 零差、审计 17 提交过；证据 `test-runs/r5/r5-evidence.md`；独立验收 `ir2/accept-r5/*.md`。

### 1.9 第四波 r6（2026-09-24，IR2 首批 P1 + r1/r2 残留收口）

用户额度重置后追加多路子代理；6 个包在 `4fe3aac`（`r6-archive` 在 `int/r6` 头 `1e11328f`）上并行，经 `int/r6` 集成到终轮头 `15b9e4a4`（本 worktree 基线）。

| #          | 问题                                                                                                                                           | 落地                                                                                                                                     | 回归                                                                               |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| r6-core    | IR-A2-06-r1/r2：牌库侧已知洗入牌与直接进手的复制都无法按「从对手复制」认出                                                                     | 新增 `my_deck_creator` 字段 + creator 表 `copiedFromOpponentCreators`（50 条），带证据的复制逐张认出                                     | hm-core `dynamic_related.rs`（2 条新增）                                           |
| r6-watch   | IR-A-02-r2/r3、D-17-r1：冷启动追赶窗口内的补记与守卫释放仍不完整、面板几何即时写不按到达序                                                     | 场景切换按日志时间以「观战标记确认时刻」为界喂兜底；追赶守卫可被窗口内自行排队的对局撤销；面板几何即时写改「此刻到达」领号               | hm-app `watcher::tests`（5 条新增）、`windows::tests`                              |
| r6-sec     | IR-D-18-r1、G2-04-r1：URL userinfo 两级判据漏网三种形态、`#[allow]` 平台占位 16 处                                                             | 判据收紧为三级 + 锚点；工作区开 `allow_attributes`/`allow_attributes_without_reason`，13 处空转注解删除、3 处改 `cfg(any(windows,test))` | hm-app `logging::tests`/`settings::tests`；新文件 `src/test/rustLintAttrs.test.ts` |
| r6-data    | IR-C-09-r1：卡库追版本按 build 号相等才算最新、下载别名会被 CDN 旧副本盖成新 build                                                             | 线上核对 HSJSON 发布口径后：按索引给出的 build 目录下载并盖章、启动改 `>=` 判最新、退避节奏改 12h/30min→3h                               | hm-data `cards::db::tests`（4 条新增）                                             |
| r6-a11y    | IR-E2-05-r1、UI-18-r2、IR-E2-02-r1：引导圆点/下拉箭头/开关/滑杆非文本对比度 1.0～2.9、forced-colors 未覆盖主窗专有组件、条形统计数值列压进度条 | 4 处对比度全部 ≥3:1（1120 组皮肤矩阵核算）；开关 forced-colors 系统色自绘；条形三列提到容器、数值列 `max-content`+subgrid                | `src/test/tokens.test.ts`/`skin.test.ts`/`layoutLocks.test.ts`                     |
| r6-archive | IR2-D-05/C2-11：`get_archive_summary` 命令零消费者                                                                                             | 战绩页新增「归档概览」卡（`ArchiveSummaryReply` 契约化，非战棋口径）                                                                     | hm-core `ipc::tests`；新文件 `matchesArchiveOverviewDom.test.ts`                   |
| FIX-r6     | r6 门禁 2 条 cargo 失败：卡库下载前补探 build 排在标记 `Downloading` 之前，界面停在旧状态最长 8s                                               | 补探挪到标记之后；补两条镜像用例的测空缺口                                                                                               | `stores::tests::card_download_*`                                                   |

**终轮门禁（`15b9e4a4`）**：npm 823/823、lint/format/i18n 过、cargo 1968/0/7、clippy 0、winclippy 0、ts-bless/金标 bless 零差、审计过；cascade-smoke 绿 7/7、红仅 IR2-E-01/E-02/IR-E2-03 三条符合预期（`test-runs/r6/cascade-smoke/`）。

### 1.10 IR2 与 WASM 方向

r5 推送前后，验收会话 work-8c 开 10 路只读代理对 `4fe3aac` 做第二轮完整独立审阅（IR2，架构/技术债/WASM 迁移台账/功能完整性/主窗 UI/悬浮层 UI/可用性/性能/数据正确性/宿主平台十路 + 一路解析器/追踪器/战棋/规则文件补审），交付 180 条（P1 7 / P2 52 / P3 121，`ir2/IR2-2026-09-24.md`），全文见 [独立审阅IR2-2026-09-24.md](独立审阅IR2-2026-09-24.md)。7 条 P1 已随 r5 收尾包（FIX-r5c～f）修复。

用户 09-24 13:2x 就 IR2 的架构方向拍板（详见 [改进计划-2026-09-23.md](改进计划-2026-09-23.md) §11.4 D-IR2-1～3）：

- **渲染层终态改 Rust → WASM**（不是长期维持当前 TS + Tauri IPC 架构），逻辑随页面一并进 Rust；IR2 交付后直接启动 WASM 重写，不再等 WP-2C（业务下沉）单独完工。
- **WP-2C 与 IR2 C 组（`ir2/raw/C.md`，158 行 npm→Rust/WASM 迁移台账）合并成一次性迁移**，随 WASM 重写一并做。
- **美观类问题（非对比度的视觉打磨）本轮只记录，不立项修复**，改为 WASM 重写时重定；纯结构性技术债随 WASM 重写自然消失，不单独派修复代理。
- P2 / P3（真正的功能 / 可用性 / 性能 / 数据正确性缺陷）交第五波 r7（12 个 worktree：`wp7/r7-{core,data,shell,integ,perf,ui-a,ui-b,uicss,overlay,infra,wasm0a,wasm0b}`，基线 `b2bcb1a`）。

### 1.11 第五波 r7（2026-09-24，IR2 修复 + WASM 批 0）

覆盖 IR2 清单 P2 52 条 / P3 121 条（P1 7 条已随 r5 收尾包修复，见 §1.9 上文）。12 个包 + FIX-r7 五个修复包（fix7-settings/arena/matches/overlay/host）+ 单独一包 r7b-pac，在 `int/r6` 头 `b2bcb1aa` 上并行，经 `int/r7` 集成到当前头 `b3fd4ff6`（12 包合并见 `impl/r7/reports/INT-r7.md`）。逐条状态、修复包与提交、用户裁决口径见 [独立审阅IR2-2026-09-24.md](独立审阅IR2-2026-09-24.md) 的「r7 逐条修复状态对账」小节；本节只做包级小结。

| #            | 问题                                                                                                                                                | 落地                                                                                                                                                                 | 回归                                                                                                                                             |
| ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| r7-core      | IR2-I2-01/02、I-03、I-04、I2-03～07、A-13 共 10 条：重连快照重放误判回合翻转、断线期间离场实体成幽灵、经典模式生成池当狂野、新皮肤职业永久缺失等    | `Turn{N,0}` 不再判成回合翻转；客户端内重连以快照重建在场集合；卡库查不到英雄退回 Hero 实体 CLASS 标签；经典模式生成 / 发现池改按经典池取；spill 写盘与队列快照串行   | hm-core `tracker::*`、`bg::*` 各测试新增；I-04② 旧战绩职业回填、I2-02 战棋侧同一路径未做                                                         |
| r7-data      | IR-02/05/06/07/08/09、A-01（+C-03）、H-11、B-05～08 共 12 条：非天梯局写天梯段位、竞技场轮次胜负不持久、金标夹具超阈值明文入库、导出 CSV 锁内整读等 | 段位只写天梯标准 / 狂野；竞技场轮次胜负固化进 `ArenaRun.tally`；金标阈值 20MiB→1MiB 超阈值改 gzip；导出 CSV 锁内只取快照，反序列化移锁外                             | hm-data `matches::*`、`arena::*`；I-05/I-08 最终按用户裁决改（见下）                                                                             |
| r7-shell     | IR2-J-01/05/06/08/09/10/11/13/15/16/17、D-01/03、H-09/12 共 15 条：改热键与按热键互等冻死、混合 DPI 独立面板落错屏、锁中毒不自愈等                  | 热键注册 / 注销投主线程；独立面板按物理像素落盘；三把锁毒化后自愈（`lock_recover`）；WebView2 渲染进程失败自动恢复（reload / 重建 / 风暴告警）                       | hm-app `windows::tests`、`hotkeys::*`；D-01 未响应态、J-06 提示未做，均 ⏳ 真机                                                                  |
| r7-integ     | IR2-J-04/07/14、A-15、D-02 共 5 条：OBS 断线跨终局录像不停、TLS provider 随连接历史漂移、代理不认 PAC/WPAD                                          | OBS last_in_game 跨重连补录像；rustls provider 改 `run()` 启动时统一装 `aws-lc-rs`；D-02 必做两项（文案如实写明不认 PAC/WPAD）完成，可选 WinHTTP 解析交 r7b-pac      | hm-app `integrations::*`；D-02 完整实现见 r7b-pac 行                                                                                             |
| r7-perf      | IR2-H-01～07/10/13/15～17、A-08 共 13 条：竞技场轮次每帧整份重建、卡组库 200 次 get-deck-stats、选秀 250ms 整档重写等                               | 竞技场轮次逐轮增量 + 广播锁外预热；`build_arena_offer` 按内容指纹记忆化；选秀 arena.json 最长 60s 合并写、锁外 durable 写；锁序秩系统扩到 29 把                      | hm-app `perf::*`；H-02①批量 IPC、H-05②③、H-13 计数器零值省略均随 WASM 契约再定                                                                   |
| r7-ui-a/ui-b | IR2-D-11～13、E-02/07/14/15/33～41、G-01～26（含并入 E 组）共约 50 条：术语不一、模式开关越权改写、状态页噪音、图标语义错位等                       | 术语统一（内存读取 / 云统计）；toast 叠满只挤可自动消失条；错误行补齐修复动作；下拉菜单文档级委托收起；G-03/G-05/E-23/J-12 最终按用户裁决改（见下）                  | `src/test/settingsR5Dom`、`statusR5Dom`、`r7UiADom`、`r7UiBDom` 等；G-15 与 ui-a/ui-b 合并冲突取 ui-a                                            |
| r7-uicss     | IR2-E-03～13/17～25/28/31/32/43 共约 20 条：深色三级文字 4.42:1、依赖行 opacity .45、宝石白字 <4.5、竞技场选牌卡名截断等                            | 深色三级字 .5→.55；依赖未开启行不再整行压暗；四档宝石渐变压暗白字达 4.5+；选牌格列下限 240、≤1099 固定两列                                                           | `src/test/tokens.test.ts`、`layoutLocks.test.ts`；E-12/19 部分（需宿主字段配合）                                                                 |
| r7-overlay   | IR2-F-02～24、H-14/17、A-02/03/10 共约 30 条：拥挤态揭示牌被盖、图例弹层放生态关不掉、宝石/图标对比度 <3:1、悬浮层大小对三选一无效等                | 拥挤态逐张避让；图例释放闸门只在指针落到卡牌区才让位；工具条 / 拉伸把手 / 拖柄静止态达 3:1；三选一 / 留牌舞台格随悬浮层大小缩放                                      | `overlayR7Dom`/`overlayR7Units.test.ts`；F-03/05/13 附带症状最终按用户裁决维持现状                                                               |
| r7-infra     | IR2-A-04/09/11、B-01～04/09～11、C-02/05、D-04/06～09/14～16、H-08 共约 20 条：金标审计越界洗绿、热键 Enter 不识别、命令返回类型化漂移等            | push 审计改全部历史 + 发版独立重审 + `AUDIT.waive`；热键捕获 `Return` 归一为 `Enter`；61 项零读取字段全部登记归类；用例数下限回写实测 × 0.95                         | `goldenDiffCheck.test.ts`、`deadPubFns.test.ts`、`contractFieldReaders.test.ts` 等新文件                                                         |
| r7-wasm0a    | WASM 批 0（一半）：`hm-core`/`hm-app` 纯类型无统一 crate、Rust 测试仍读 TS 源码生成向量、更新源绑死 `package.json`                                  | 新 crate `hm-contract`（`hm-core` `pub use` 重导出保持旧路径可用）；Rust 侧 4 组契约向量脱离 TS 源码；更新源改 `Cargo.toml [package.metadata.hearthmate]` + build.rs | `ts_contract.rs`；合并后与 data/shell/perf/infra 对 `types.rs`/`ipc.rs` 的改动逐项核对孤儿 impl                                                  |
| r7-wasm0b    | WASM 批 0（另一半）：无 Leptos CSR 骨架与发布通道验证                                                                                               | 新 crate `hm-ui`（Leptos 0.8.20 CSR + trunk 入口 + overlay/status 两页 PoC，独立工作区 `exclude`、自带 `Cargo.lock`），不接入现有构建与发布                          | 体积 / 帧耗时实测**完成**（gzip 135.8 KB、overlay p95 1.4–1.5 ms；每帧 DOM 变更数对照已于 r8 补上：TS 75.75 次/帧、hm-ui 38.26 次/帧，见 §1.12） |
| FIX-r7 五包  | int7 首轮/二轮门禁失败（hm-app 编译错、cascade-smoke 4 条、hm-golden bg 金标）+ 用户裁决落地（G-03/G-05/J-12/I-05/I-08/E-23/C-06/A-12）             | fix7-host 查明 4 条红均为测试侧问题（金标本身正确，副本入口补终局采样）；fix7-settings/arena/matches 按裁决改写；fix7-overlay 补 3 条 happy-dom 假红                 | 详见 [独立审阅IR2-2026-09-24.md](独立审阅IR2-2026-09-24.md) 「r7-6 fix7-host 门禁失败复核」                                                      |
| r7b-pac      | IR2-D-02（可选项）、IR2-G-20（`settings.proxyHint` 128 字超限）：跟随系统代理不解析 PAC/WPAD                                                        | `hm-data::net` 新增 WinHTTP PAC/WPAD 解析（按 scheme+host 缓存 5 分钟、专用线程、回调最多等 3 秒）；`proxyHint` 压到 ≤60 字 + 「更多说明」                           | hm-data `net::system_proxy::tests`（17 条纯逻辑）；⏳ 六条只能真机验证的项见 [Windows真机验收计划](Windows真机验收计划-2026-09-22.md)            |

**用户裁决（09-24 12:00～13:02 UTC，详见 [改进计划-2026-09-23.md](改进计划-2026-09-23.md) §11.4 与独立审阅 IR2 文档的裁决速查）**：I-05 清除全部战绩连带清零竞技场轮次胜负（撤销一并恢复）；G-03 恢复一键开启（切专家仍一键开持续物/入场顺序/发现助手/计数器，IR2-G-03 按裁决维持现状不修）；G-05 备份/恢复只留设置页（战绩页头按钮与状态页结论条入口均撤掉）；D-03 维持方案①（托盘态闪炉石窗口任务栏按钮）；G-13 维持（本机存储记「已提示」）；E-23 只有战棋局时四格改显示战棋指标（局数/平均名次/前四率/最佳名次）；F-13 跨局复位、F-05 不加拖开提示、F-03 奥秘浮窗固定 20vh 均维持现状；F-01 悬浮层面板保持深色（确认 FIX-r5e 第三方案满足预期）；D-02 实现 WinHTTP 解析 PAC/WPAD；I-08 备牌区现在按份数并入主牌区；J-12 出厂不设任何全局热键（仅新装，老用户已存设置不迁移）。IR2-C-06（「下一套卡组」两份实现统一）与 IR2-A-12（组卡器排序改 ICU 同口径）是编排者补派的未认领条目，**不是**用户裁决（此前 `FIX-BRIEF-r7.md` §2 误列，已更正）。IR2-A-05（`hm-app` 24 模块强连通分量）与 IR2-A-07（VM 组装分散三个 crate）未被 r5/r6/r7 任何一波处理，顺延到 WP-2C（业务下沉）与 WASM 重写一并解决。

**门禁**：int7 第 1 轮（`531d3a2f`）编译错 2 处（编排者直接修 `f58a57f9`）；第 2 轮（`f58a57f9`）cargo 2064/5 败、npm 969/18 败、clippy 10 处 auto-deref → 派 FIX-r7 五包；第 6 轮 **`ae7dcbc4`**：cargo **2078 过 / 0 败**、clippy/winclippy 0、ts-bless/金标 bless 零差、审计过，npm **973 过 / 972**（仅 IR2-G-20 一条失败，随 r7b-pac `fded2e2b` 合入 `b3fd4ff6` 后转绿）、cascade-smoke **20/20**。**第 8 轮（终轮，全清）@ `f92e8ae3`**：cargo **2108 过 / 0 败 / 8 忽略**、npm **976 过 / 976**、clippy/winclippy 0、ts-bless/golden-bless 零差、审计过，cascade-smoke **20/20**（`ir2/ACCEPTANCE-LOG-r7.md` §1/§7）。证据代理清单见 `ir2/WATCH-r7.md` 20:30 节；红→绿证据索引见 `impl/test-runs/r7/r7-evidence.md`（59 条全部有红→绿证据）。验收结论：**work-f4 放行（ACCEPTANCE-LOG-r7），已推送 f92e8ae3**。

**WASM 批 0 产出**（D-IR2-1 的前置工程，不改变现有 npm+Tauri IPC 运行时行为）：新 crate `hm-contract`（`hm-core` 通过 `pub use` 重导出保持旧路径兼容）承接原先散落在 `hm-core`/`hm-app` 的纯类型定义；62 条 IPC 命令中 3 条完成返回类型化（其余 59 条已于 r8 全部类型化，无类型命令 0；现命令 68 条，见 §1.12 / §1.13）；新 crate `hm-ui`（Leptos 0.8.20 CSR + trunk，独立工作区 `exclude`、自带 `Cargo.lock`）搭好 overlay / status 两页 PoC，尚未接入现有构建与发布链。**实测**（`impl/r7/reports/r7-wasm0b-measure.md`，首次 `trunk build --release` 一次成功）：wasm 体积 gzip **135.8 KB**（预算 ≤600 KB，优于台账估计区间 150–400 KB 下限）；帧耗时 overlay `fine` 模式 p95 **1.4–1.5 ms**（预算 ≤2 ms）、`rebuild`（整表重建对照）p95 **5.9–6.3 ms**（约 fine 的 4 倍，符合预期）；每帧 DOM 变更数与 TS 现状的对比当时未测，已由 r8 w0-measure-ts 在 D2 悬浮层场景实测补上：TS 75.75 次/帧、hm-ui 38.26 次/帧（「≤ TS 版」成立，`impl/r8/INT-r8.md`，见 §1.12）。批次概览与后续批 1–5 计划见 [ROADMAP.md](ROADMAP.md) 「WASM 重写批次概览」。

### 1.12 第六、七波 r8 / r9（2026-09-28 / 10-07，r8 修复 + WASM 批 0 余项 / 批 1 / 批 2）

两波的数字只取各自集成报告（`impl/r8/INT-r8.md`、`impl/r9/INT-r9.md`）。实现代理全程未编译、未跑测试，由编排者集中门禁与修复；两波实施期间无独立会话验收；之后审阅会话 work-aa（原 work-f4）对已推送的 `6fd4357b` 做了补验收：**r8 + r9 有条件通过**（`ir2/ACCEPTANCE-LOG-r8r9.md` §7，代码复核 333 条、出货路径 ❌ 0；退回 R9-X2～X5 在 r10 修复，R9-X1 判测量伪影撤回）。

| 波 / 头                                  | cargo                   | npm         | cascade-smoke | hm-ui 原生单测 | wasm gz（预算 600 KB）         |
| ---------------------------------------- | ----------------------- | ----------- | ------------- | -------------- | ------------------------------ |
| r8 终轮 `cc01af80`（第 5 轮 `9985697e`） | 2193 过 / 0 败 / 8 忽略 | 1021 / 1021 | 20 / 20       | 128            | 576.7 KB（PoC 135.8 KB）       |
| r9 终轮 `6fd4357b`（第 3 轮 `94da61de`） | 2285 过 / 0 败 / 8 忽略 | 1022 / 1022 | 20 / 20       | 255            | 1 094.7 KB（批 1 后 577.7 KB） |

两波 clippy 与 windows-gnu 交叉 clippy 均 0、ts-bless / golden-bless 零差、金标审计过。用例基线 133 文件 / 1022 用例（下限 126 / 970）；死 pub fn 47、String 错误 51、无类型命令 0。

**r8**（基线 `f92e8ae3`，12 个实现包 + 1 个测试代理）：r7 台账回填与 §6.2 订正；PAC 解析等待改一轮共用预算、OBS 首条对账超时按断线；对手头部先丢手牌保牌库数；清除战绩与竞技场落库竞态（代次校验）；E-19 稀有度；Zilliax 模块费用；依赖行 ⓘ、「?」对比度等 UI 修复。WASM 批 0 余项：**其余 59 条命令全部类型化**（无类型命令 59 → 0）、状态流改每窗 `tauri::ipc::Channel`（`subscribe-state-stream`，命令 63 → 64，**锁秩 29 → 30**）；批 1：宿主 `StatusVM.health` 等新字段、hm-ui 主窗壳 + 反馈 + CardRow + 卡组页 / 竞技场页 / 分享图函数。TS 悬浮层每帧 DOM 变更 75.75 对 hm-ui 38.26（「≤ TS 版」成立，补上 r7 待补项）。

**r9**（基线 `cc01af80`）：WASM 批 2 全部：M-06 战绩页宿主字段（`MatchSummary` 追加 rankSeries 等，只在回包投影、金标不变）、M-05 `hm-contract::deck_rules` 组卡器纯规则单源、M-01 `StatusPageVM` 与 M-02 `OnboardingVM` + 类型化命令 `set-ui-mode`（**命令 64 → 65**）；hm-ui 卡组库 / 组卡器 / 战绩页（a/b）/ 状态页 + 首启 + 关于对话框。集成发现并修复战绩页回放「下一步」按钮真缺陷（view! 属性里裸 `>` 被当标签结束，加花括号，`94da61de`）。**wasm 体积 1 094.7 KB 已超 600 KB 预算**（卡组库 +92、组卡器 +66、战绩页 +284、状态页 +75），批 3 开工前须定预算与规约。

**口径**：WASM 批 0 余项、批 1、批 2 已完成并合入本地 `feat/rust-rewrite`；**批 1–2 不切发布**——出货的仍是 TS 主窗与 TS 悬浮层，hm-ui 仍是独立工作区、不接入现有构建与发布，批 3 末才切主窗。r9 末命令数 65、锁秩 30（r10 后命令 68，见 §1.13）。

**已定**：`6fd4357b` 已推送；**NEW-ui-css-03（1000 宽竞技场选牌行胜率格只留档位形状、百分比进悬停）用户已于 10-07 定保留**；r8 / r9 有条件通过（见上）。已知缺口见 `INT-r9.md` §4（宿主缺 DeckStats.rateTone / lowSample 等字段、`status.page` 随热帧发全部窗口须在批 4 前实测 overlay p95、view! 属性值含 `>` 须加花括号）。

### 1.13 第八波 r10（2026-10-07，批 0 ④ xtask + 批 2 缺口 + 批 3 / 4 / 5 宿主侧 + R9 退回修复）

数字取 `impl/r10/INT-r10.md`。基线 `6fd4357b`，用户要求在子代理上限内多开：十一包 + r10b 五包 + 验收修复（R9-X2～X5、R9-X1 复核）+ w-size，实现代理未编译，编排者集中门禁。头 `1c364234`；**r10 已通过审阅会话 work-aa 的独立验收，推送头 `9d14439e`**（含 r10 收尾；委托 `ir2/ACCEPT-REQUEST-r10.md`）。

| 头                                                                                                    | cargo                   | npm         | cascade-smoke | hm-ui 原生单测 | wasm gz                                                       |
| ----------------------------------------------------------------------------------------------------- | ----------------------- | ----------- | ------------- | -------------- | ------------------------------------------------------------- |
| r10 `1c364234`（第 3 轮 `4e33dd41` 的 cargo / clippy；npm 与金标审计在后续头补修补跑，见 INT-r10 §3） | 2617 过 / 0 败 / 8 忽略 | 1028 / 1028 | 20 / 20       | 267            | 1 147.4 KB（合包；r11 拆包后主窗 988.8 KB / 悬浮层 141.9 KB） |

- **新增**：根 `xtask/` crate（13 个任务，JS 版本波不删、CI 不切、两版逐字节对跑未做）；宿主 `settings_ui`（76 行设置元数据）/ `counters_ui` / `hotkey` / `prev_settings` / `skin`（皮肤引擎下沉，`SkinFrameVM` 低频分片）；悬浮层 `OverlayVM`、`counterBadges`、`deckPanel` / `oppPanel` / `arenaDraft` / `bgPanel` 与对局态语义字段；**帧按窗口裁剪**（`status.page·onboarding` 只发主窗，悬浮层专属字段只发悬浮层类窗口）。
- **命令 65 → 68**（`restore-prev-settings` / `get-settings-ui-schema` / `bg-pin`），锁秩仍 30。棘轮：死 pub fn 47 → 45、用例基线 133 文件 / 1028 用例（下限 126 / 976）、String 错误 51、无类型命令 0。
- **金标两轮 bless**（只增；奥秘候选改稳定排序致 14 个 case 换序，TS 出货端本就再排一次，可见顺序不变）。
- **用户已定（10-07）**：Leptos `erase_components` 不启用；体积按「分包 + 按批阈值棘轮」守门（主窗包 ≤ 1 020 KB、悬浮层包 ≤ 150 KB，gzip -9 -n）。

### 1.14 第九波 r11（2026-10-07，体积三项 + w-d2b 修复 + 批 3 前置 + r10 收尾）

数字取 `impl/r11/INT-r11.md`。基线 `1c364234`（r10）→ 集成分支 `int/r11`，头 `6ae058a9`（含 r10 收尾 @ `9d14439e` 的合并）。**已合入 `feat/rust-rewrite`**：r10 @ `9d14439e` 先推送，本批 `6ae058a9` 经 r11 独立验收后随 r13 落地合并 `2bdf4c96` 进主线（`git merge-base --is-ancestor 6ae058a9 feat/rust-rewrite` 成立）。实现代理未编译（测量代理 w-size-apply 除外），编排者集中门禁。

| 头                                         | cargo                   | npm  | hm-ui 原生单测 | 主窗 gz（gzip -9 -n） | 悬浮层 gz |
| ------------------------------------------ | ----------------------- | ---- | -------------- | --------------------- | --------- |
| 全量 @ `d19e0e53`（五包 + r10 收尾，终轮） | 2634 过 / 0 败 / 9 忽略 | 1032 | 308            | 1 013 284 B           | 141 959 B |

clippy / windows-gnu 交叉 clippy 均 0、bless 零差、金标审计 142 提交过。`6ae058a9` 只改用例基线常量，补跑 npm。棘轮：死 pub fn 45、String 错误 51、无类型命令 0、用例 133 文件 / 1032（下限 126 / 980）。ui-gate 分包阈值当时为主窗 1 020 000 / 悬浮层 150 000。

**包**：

- **w-size-apply**（`ca55285e`）：W-0 列表行 `into_any` −55.7 KB、`IpcReply` 手写 `Value` 分派 + bridge 统一 −33.7 KB、**拆主窗 / 悬浮层双 wasm**（主窗 −52.2 KB）；DOM 与每帧变更逐字节相同；`erase_components` 按用户决定不启用。
- **r10-d2-fix**（rebase 后 `9c0c4d42`）：w-d2b D-1 label 空白节点、D-2 摘要缺席且无构筑局收起趋势 / 四宫格、D-5 模态框外 tip 不出。
- **r11-host-p3**（`6bfeb78e`）：M-09 `summary_reply` 缓存 + 体量基准；**双职业卡 `class_conflict` 误报（宿主 + TS 同修，改出货）**；`deck_rules` 跨语言向量 7 组；`compare_draft_cards` 收单；bg 会话桶单源；重投批次与清除竞态。
  - M-09 `--release` 正式基准（r13 int13g @ c87c334d，aarch64 Linux）：2000 活动 + 1 万归档 open 552 ms、page(含归档) 首次 7.6 ms、summary_reply(含归档) 命中缓存 11.6 µs、落库后整份现算 31 ms、archetype_matrix 26 ms、all_records + CSV 2.40 s、RSS 增量 233 MB；旧记录首次 summary_reply 255 ms。完整表见 `crates/hm-data/tests/matches_volume.rs` 头注释。
- **r11-hmui-status**（`016b180a`）：首启 / 14 动作 / 侧栏 / 回放纯函数 + 27 单测；`counter_pending` 待确认层随 `set-ui-mode`；就绪 n/5 口径；`status_rows` / health 收进测试；`HOTKEY_ROWS` 改取 `ui_schema` + 锚点防漂移；`set-ui-mode` × `set-setting` 交错端到端；失败信封落日志；预览按钮焦点。
- **r11-hmui-pages**（`c1f9f932`）：hmui-b1-05～15、b2-02/03/05/06/08 共 16 条；删 `wr_tone` / `wr_shape` / `pages::art`。
- **r10 收尾**（`9d14439e`）：R10-X2 文档、R10-X1 方案 ② + 皮肤 P3、R10-X1 用例回声 + `skinFrameVm` 向量。
- 编排者：`dedbb318` 删 r10 落空的 `manual_contains` 期望；`d19e0e53` 合并时 builder* 与 `skinFrameVm` 两组向量取并集。

**改变出货 TS 行为**：① **双职业卡在组卡器选中其一职业时不再提示「职业冲突」**，编码提示由 warn 变 ok（纠错）；② 皮肤导入 / 写设置的原因行（恢复修前体验）。

**待办（进 r12 / r13）**：主窗包距阈值仅约 6.7 KB；w-d2b D-1/2/5 与 r11 hm-ui 改动的截图复核；r10 P3 与 b2-09（`refresh-cards` 拒绝短因键）未做。

### 1.15 第十波 r12（2026-10-07，WASM 批 3：设置页 + 皮肤单源 + 主窗投影）

数字取 `impl/r12/INT-r12.md`。基线 `d19e0e53` → 集成分支 `int/r12`，头 **`49745b13`**（含 int/r11 @ `6ae058a9` 的合并 `ec7af8a3`）。**已合入 `feat/rust-rewrite`**：顺序是 r10 推送 → r11 验收后快进 → r12 验收后快进，`49745b13` 随 r13 落地合并 `2bdf4c96` 进主线（`git merge-base --is-ancestor 49745b13 feat/rust-rewrite` 成立）。测量代理 w3-ui-proj / w3-size-settings / w3-d2 均经 `heavy.sh`、每步单独持锁；首次合入的 hm-ui 设置页约 1.3 万行，trunk / wasm32 clippy 首编即过。

| 头                                           | cargo                   | npm  | hm-ui 原生单测 | 主窗 gz（gzip -9 -n） | 悬浮层 gz | cascade-smoke |
| -------------------------------------------- | ----------------------- | ---- | -------------- | --------------------- | --------- | ------------- |
| 全量 @ `9ffea898`（六包 + N-1 + 瘦身，终轮） | 2636 过 / 0 败 / 9 忽略 | 1035 | 352            | 1 122 921 B           | 142 089 B | 20 / 20       |

fmt / clippy 0（0 警告）、windows-gnu 交叉 clippy 0、golden-audit 142 提交过、after-bless 零差、i18n 0。`49745b13` 只动用例基线与 IR2-D-14 登记，补跑 npm 1035/1035、lint 0。棘轮：死 pub fn 45、String 错误 51、无类型命令 0、用例 136 文件 / 1035（下限 129 / 983）。

**包**：

- **w3-ts-overlay-skin**（`af0b07a2`，**出货 TS 改动**）：悬浮层 / 独立面板窗改读宿主 `state.skin.overlay`（`SkinFrameVM`），跟随系统取 `autoLight`；共用写入器 `injectSkinVM`；宿主缺皮肤分片时回落按设置派生；`skinVmParityDom` 48 组锁「新旧两路写进 `:root` 的变量逐字节相同」。主窗 TS 不动。
- **w3-ui-settings-counters**（`ae3db182`）：计数器组 `CountersSection`（`counter_table` 五小节 / 三态格 / 待确认层 `counter_pending`）、热键行 `HotkeyRow`（`capture_keydown` / `hotkey_clash` / 注册失败提示）；12 原生单测。
- **w3-ui-settings-skin**（`c5b27226`）：皮肤编辑器 `SkinEditor(children)`（画廊 / 简单层即时预览 / 高级层校验导入导出 / 用户预设；`skin-import` 回包 `issues` 照 R10-X1 方案 ②）；`hm-ui/src/skin.rs` 改为直接应用宿主 `SkinFrameVM`，删前端派生。
- **w3-ui-settings-core**（`815f1fc7`）：`#tab-settings` 整页：7 组 / 导航 / 普通专家显隐 / **76 行由宿主 `get-settings-ui-schema` 驱动的通用行** / 依赖灰显 / `set-setting` 每键保存点 + `skinIssues` / 动作行；接上上面三个子组件。
- **w3-ui-proj**（`d9cfa977`）：主窗整帧解码改为投影 `MainState`，**保留 14 个顶层字段**（seq / arena_revision / matches_revision / lang / settings / hs / cards_db / deck / opp / game / session / cloud / status / skin），去掉 18 个悬浮层 / 对局态子树。主窗包 gz 1 013 628 → 919 230 B（−94.4 KB）；domdump / D2 / 每帧变更数全零差。
- **w3-size-settings**（`589bd217`）：设置页体积 −30.0 KB gz、零行为差（元数据结构体改手写 `Value` 分派 −20.5、主播脱敏原地改不克隆 `MainState` −8.0、行骨架共用 −1.2、闭包合并 −0.4）；设置页真实边际约 231 KB。
- **w3-d2（测量）**：D-1 / D-4 / D-5 归零；D-2 剩余即 N-1；卡组页 / 卡组库差异系夹具缺 `DeckStats` 新字段（真实产出 0 差）；contrast 10 538 行同；TS 悬浮层读 SkinVM 283 张非探针无实质差。
- 编排者：`deb904b1`（N-1：战绩首页拉取成功前不拉原型对阵矩阵，同 TS `appMatches.ts:707`）；`ec7af8a3` 合 int/r11 用例基线；`49745b13` 用例基线回写 + IR2-D-14 删 8 条已有读者的过时登记、加反向守卫。

**门禁过程**：ui-gate @ `0871c26b`（设置页三包、未含投影）主窗 1 258 374 B（+245 KB）size=FAIL；@ `b8463b29`（+投影）1 152 837 B，超当时阈值 1 060 000，派 w3-size-settings 瘦身；终轮 @ `9ffea898` size=ok。

**改变出货 TS 行为**：TS 悬浮层 / 独立面板窗的皮肤改读宿主 `SkinFrameVM`（设计为视觉零变化，48 组对拍锁变量逐字节相同，D2 283 张无实质差；路径变化本身是出货变化）。主窗 TS 仍按设置自己派生，批 3 末主窗切 WASM 时整条退场。其余均在 hm-ui（未出货）。

**阈值决定**：**主窗包阈值定为 1 130 000 B gz（批 3 末）**——原规划 1 150 000，投影后曾收紧到 1 060 000，实测在「不砍设置页功能、不开 `erase_components`（用户 10-07 决定不开）」前提下不可达；此后只降不升，已告用户可改。悬浮层 150 000 不变。构建路径会影响 panic 串约 1 KB gz：ui-gate 每波快照路径固定，跨波比较以同一路径为准。

**待办（进 r13）**：批 3 验收缺口（`main-settings-*` 全组展开 × 四主题 × 两语言截图对拍、对比度扫描含非文本、主窗全矩阵 diff 全有解释；Rust 单测平移 `skin.test.ts` / `uiMode.test.ts` / `rendererSettingsRows` / `rendererSettingsSnapshot` / `settingsSnapshotLimit`；真机项：主窗托盘 / 单实例 / 深链）；主窗切 WASM 发布（构建 / stage / tauri.conf / CSP / CI 接线，主窗侧 TS 删除放到真机验收后）；hm-ui 缺带输入框的确认框（皮肤预设命名暂用 `window.prompt`）；b2-09 失败短因；竞技场页每采样间隔约 281 条 childList、卡组页每帧约 160 条，批 4「每帧变更 ≤ TS」口径要求先查清；work-aa r10 P3、xtask 四项、BLESS.allow 换序规则过宽、主窗帧精简。

### 1.16 第十一波 r13（2026-10-08，WASM 批 3 收尾：验收缺口 + 主窗切到 WASM 发布）

数字取 `impl/r13/INT-r13.md`、`ir2/ACCEPT-REQUEST-r13.md` §0 与 `ir2/ACCEPTANCE-LOG-r13.md`。基线 `49745b13`（r12）→ 集成分支 `int/r13`，头 **`50be8a06`**（最终门禁跑在 `c87c334d`，`50be8a06` 只多一次预算文件 `last` 刷新），其后为验收退回项的追加提交（`484519a4` 起，至 `49ef34b1`）。**验收状态**：work-18 验收退回 `R13-X1`～`X6`（修后快进），`X7` / `X8` 见 LOG 状态栏；追加提交经独立审阅 work-42 放行，放行头 `int/r13` @ `49ef34b1`。合进 `feat/rust-rewrite` 走落地分支 `land/r13` @ `2bdf4c96`（`feat/rust-rewrite` 在 `0d1ae8a2` 之后另有 3 个 CI 修复 `78df5e9c` / `8fbd99a7` / `d3e0f02e`，不能快进），`int/r14` 已并入该分支。

| 头                         | cargo                   | npm        | hm-ui 原生单测 | 主窗 gz（gzip -9 -n） | 悬浮层 gz | cascade-smoke（WASM 主窗） |
| -------------------------- | ----------------------- | ---------- | -------------- | --------------------- | --------- | -------------------------- |
| gate2 @ `c87c334d`（全绿） | 2682 过 / 0 败 / 9 忽略 | 140 / 1066 | 380            | 1 115 444 B           | 143 389 B | 20 / 20                    |

fmt / clippy / windows-gnu 交叉 clippy 0、ts-bless / golden-bless 零差、golden-audit `--full` 通过、lint / format / i18n 0；npm 用例下限回写 133 / 1012。xtask-parity @ `350d49c6`：对拍 40 例一致 39，唯一差异是用例本身写错（dry-run 不写文件），`dff141d4` 已修。`cargo build --release -p hm-app`（int13g @ `c87c334d`）12 min 通过，产物 `hearthmate` 17.7 MB（aarch64 Linux），内嵌表里有 hm-ui wasm、`boot.js`、`renderer/overlay.html`、`assets/skins/texture-1.jpg`；Windows 安装包由 CI release.yml / 真机出。

**主窗切到 WASM 发布（w3-switch，第一次用户可见的出货变化）**：

- 构建：`npm run build:ui` 跑 trunk（release 档带 `--remap-path-prefix`），beforeBuild / DevCommand 第一步调它；stage 把 hm-ui 产物装到 `dist/tauri` 根，TS 悬浮层留在 `renderer/`；PoC 页、fixtures、samples、locales 不装，与 TS 同名时报错。
- 主窗 URL：`tauri.conf.json` 的 `app.windows[0].url = "index.html"`（label 仍是 `main`），`build.rs` 入口判据跟这个 url 走。**回退只改 `tauri.conf.json` 第 20 行为 `"renderer/index.html"`。**
- CSP：宿主 `script-src` 只加 `'wasm-unsafe-eval'`；hm-ui 页过 `stageHtml` 后与 `tauri.conf.json` 逐字相同，`verify-production-build` 断言。CI 7 个作业装 wasm32 + trunk 0.21.14。真机核对清单见 `docs/rust/main-window-switch.md`。
- **主窗侧 TS 不删**，放 r15、真机之后。

**回退**：只改主窗 url 一行为 `renderer/index.html`。这一条在 `50be8a06` 上**不成立**（R13-X1）：r13-size-ratchet 之后加的 `rust.yml` windows 作业「hm-ui size budget」步骤不读开关，回退后 `build:ui` 跳过、`check-ui-size` 因产物不存在退出 1，作业红、`release.yml` ci-gate 拦发版；fix13-ci-docs 让 `check-ui-size` / `cargo xtask ui-size` 跟开关走（主窗为 TS 时跳过且退出 0，`--force` 照量），并在本地演练回退（三步全绿）。

**验收退回（`ACCEPTANCE-LOG-r13` §6.1）**：R13-X1 一行回退（CI 体积步骤）；R13-X2 浅色皮肤冷启动先深后浅；R13-X3 CardRow 悬停中提示变空时旧 title 装回；R13-X4 竞技场英雄卡图回退耗尽后永久丢图；R13-X5 panic 横幅不吸顶 / 对话框打开时 inert；R13-X6 真机清单与文档未跟上切换（本节、ROADMAP、两份 README、真机验收计划 §3.9 / §3.10、main-window-switch §7）；R13-X9 主窗页入口扫描在 trunk dev 档误判（`484519a4` 已修）；另有 R13-X8 tip 残留（fix13-tip）、R13-X10 tip 计时闭包用 `once_into_js`、取消的计时泄漏（`49ef34b1`；r14 的 r14-timers 把计时收进 `timers.rs`，同一写法），R13-X7 `--base` 守卫补全在 r14（r14-ratchet）。「恢复上次设置」/ 设置页模式开关写失败 toast 已与 TS 对齐为 `toast.settingFailed`（LOG §6.2）。

**R12-X1 / R12-X3 与 r12 LOG §6.2「切换前必收」的落点**：

| 条目                                                     | 包                        | 合入                                            |
| -------------------------------------------------------- | ------------------------- | ----------------------------------------------- |
| R11-X1、R12-X2                                           | r12-accept-fix            | 内含 `int/r12` @ `0d1ae8a2`，work-18 已复核放行 |
| **R12-X1** 阈值机制                                      | r13-size-ratchet          | `ac9984f6`                                      |
| **R12-X3** 深链露出不收回                                | w3-settings-dom           | `0bfff7a8`                                      |
| §6.2 ① 帧追平才撤待确认值 / ⑥ 热键 / ⑦ 外观预览          | w3-settings-write         | `f7e9e879`                                      |
| §6.2 ② 输入预览收回                                      | w3-settings-write         | `f7e9e879`                                      |
| §6.2 ③ schema 失败静默                                   | w3-parity-fix             | `28531c56`                                      |
| §6.2 ④ 搜索高亮缺槽                                      | w3-settings-dom           | `0bfff7a8`                                      |
| §6.2 ⑤ `window.prompt`                                   | w3-feedback-prompt        | `3b9a5fbd`                                      |
| §6.2 ⑧ 皮肤分片形状回落（**出货 TS**）/ ⑨ 跨语言全矩阵锁 | w3-overlay-skin-lock      | `2dd0630c`                                      |
| 对等审计 P1 ×3 / P2 ×4                                   | w3-switch / w3-parity-fix | `e0ebc8ca` / `28531c56`                         |

R12-X1：预算进仓库 `crates/hm-ui/size-budget.json`，`scripts/check-ui-size.mjs` ≡ `cargo xtask ui-size`（共享判定向量），棘轮下调、上调须写理由与批准人、`--base` 只许追加、未映射路径的产物判「不作数」，CI windows 作业校验。w3-parity-audit：111 条行为，81 条等价，P1 3 / P2 4，真机清单 10 条。其余包：w3-test-port（15 例原生单测，111 个 TS 用例逐条映射）、r13-xtask、r13-host-p3（work-aa r10 P3 七项 + b2-09）、w3-perf-churn、w3-size-r13。

**D2 终拍（主窗全矩阵 TS vs WASM，@ `c87c334d`）**：584 张中 **41 张有差异**，相对 @ `49745b13` 的 45 张。

- 有意差异 35：导航高亮（r12 core / skin §5-4，同一批 35 张）。
- 夹具 4：`r7a-g03-roundtrip-*` 替身缺 `set_ui_mode`；`h-firstrun-restarted-ok-*` 是静态 status。
- **新增 2**：`r7b-decklib-more-close-{en,zh}`，卡组库「更多」菜单点外部收起后 WASM 偶发残留 `#hm-tip`，TS 稳定不出，时序相关；已派 fix13-tip（分支 `fix13/tip-linger`）查根因，修完作为 r13 追加提交交验收核 diff 与复拍。
- 相对 @ `49745b13` 消失 6 张：纹理 404（w3-switch）、外观预览 ×3（⑦）、热键保存点 ×2（⑥）。
- 对比度 72 页 12 050 行逐行同值（ratioDiff / onlyTs / onlyWasm 均 0，不达标 828 / 828 为存量）；深链 21 / 21 一致。
- 测量说明：第一轮 584 / 584 全差是测量问题——`boot.rs` 发现 `<head>` 样式表与清单不符就整体重挂，把截图替身字体 `/__mock/harness.css` 挤掉；出货页没有外来 link，不算产品缺陷，harness 已改为轮询补回后重拍 WASM 半边。

**M-09 正式数值**（`cargo test --release -p hm-data --test matches_volume -- --ignored --nocapture --test-threads=1`，int13g @ `c87c334d`，aarch64 Linux，3/3 通过，22.6 s；完整表见 `crates/hm-data/tests/matches_volume.rs` 头注释）：

| 场景                    | 数值                                                                                                                      |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| 2000 活动 + 1 万归档    | open 552 ms；RSS +233 MB                                                                                                  |
| summary（含归档）       | 首次 25.2 ms                                                                                                              |
| summary_reply（含归档） | 首次（本体已缓存）9.9 ms，命中 11.6 µs；**落库后首次 31.0 ms**（dev 83 ms），不含归档 3.6 ms                              |
| 其他                    | archetype_matrix 26.1 ms；deck_stats ×200 2.9 ms；page（含归档）首次 7.6 ms；page（不含归档）×10 34.9 ms                  |
| 逐局落库                | 稳态 page 2.5 ms，每局落库 1.0–1.6 ms                                                                                     |
| 旧格式记录              | summary / summary_reply 首次 **255–279 ms**，命中 13–19 µs；落库后含归档首次 274 ms（超「近百毫秒」判据，已提请验收定级） |

**改变出货行为**：① 主窗由 TS 换成 WASM（设计目标视觉 / 行为对等，已知有意差异仅导航高亮）；② 悬浮层皮肤分片形状不对时回落设置派生（正常路径不可达，零变化）。

**待办（进 r14 / r15）**：Windows 真机核对（托盘 / 单实例 / 深链 / 首帧，[真机验收计划 §3.10](Windows真机验收计划-2026-09-22.md)，含回退包）；`ACCEPTANCE-LOG-r13` §6.2 三项已由用户 10-08 裁定（卡组页导入框文字与设置页搜索 / 只看新增 / 手动折叠切页保留，同 TS；restore-data 失败显示宿主短因为有意差异），真机核对见 M34–M36；LOG-r13 §6.3 的 P3 / P4 登记进 r14；二级投影（主窗再省约 35 KB，r14 已做，见 §1.17）；合帧器只拷本窗口要解码的键、宿主给主窗摘 7 个不读的热帧键（约 9.7 KB/帧）；work-aa r11 / r12 P3 / P4（LOG §6.2）；`vectors.ts` 随安装包发布（P4）；remap 的 rust-cache 键；Windows CI 上 gzip / 映射实测。

### 1.17 第十二波 r14（2026-10-08，进行中：批 3 余项 + WASM 批 4 / 批 5 悬浮层正式实现）

数字取 `impl/r14/` 各包报告与 `impl/agents.md`「r14」节。基线 `int/r13` @ `50be8a06` → 集成分支 `int/r14`，最终头 **`dc175c12`**。规约：A 组 `IMPL-BRIEF-r14.md`，B 组 `WASM-BRIEF-w4.md`（含 §10 变更登记）。**状态：门禁已全绿（int/r14 @ `dc175c12`），work-24 验收中**；B 组集成编译修复（fix14/compile）、审计 P2 修复（r14-ovl-fix-a/b/c）与 fix14-prereq 均已合入。悬浮层包实测 **750 518 B gz**、主窗包 **1 041 706 B gz**（`22d19c08`）。

**A 组（批 3 余项，5 包已合）**：

| 包              | 合入       | 内容                                                                                                                                                                                                             |
| --------------- | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| r14-infra       | `d9dc9679` | `vectors.js` 不随安装包（stage `SHARED_SKIP` + `bundleGuard` 禁止规则）；rust-cache 加键 `hm-ui-remap-v1`；M-09 正式数值与 `main-window-switch.md` §9 门禁数字                                                   |
| r14-proj2       | `306e6cb7` | **主窗二级投影**：`hs` / `opp` / `game` / `cards_db` 换成精简结构 `MainHs` / `MainOpp` / `MainGame` / `MainCardsDb`（保留 11/46、2/16、6/31、4/13 字段），行为零变化；每帧少解码对局中 `opp` 与 `hs` 的大量子 VM |
| r14-frame-keys  | `9473b287` | 键集接口定 `Frame::KEYS` 关联常量，合帧器按本窗口键集拷贝                                                                                                                                                        |
| r14-p3-settings | `366832db` | 设置页 P3                                                                                                                                                                                                        |
| r14-p3-misc     | `9e8cffad` | 其余 P3                                                                                                                                                                                                          |

主窗体积：ui-gate @ `306e6cb7` 的 ui 段全绿，主窗 **1 079 979 B**（相对 r13 的 1 115 444 B 少 35 465 B，A 组已合部分合计；上限仍 1 130 000）。此为 A 组合入时的中间数；r14 最终门禁（`22d19c08`）主窗 **1 041 706 B**，上限已只降到 1 050 000；全量门禁已全绿，work-24 验收中。

**B 组（悬浮层，12 包已合入 `int/r14`，集成编译修复中）**：悬浮层 TS 渲染层（`overlay.ts` 等）按 `overlay/**` 模块树平移为 Rust → WASM，**本波不切发布，出货仍是 TS 悬浮层**。合入顺序与提交：

- 合入：w4-zoom `b8faed5f`；w4-shell `d3018af7`（含 `d97b7414` FoldHead 画箭头）；w4-frame `f1962861`；
- 其后：w4-tools `85999c61`、w4-opp-b `e36f05df`、w4-opp-a `ddc2c58f`、w4-badges `ae1bdc74`、w4-stage `a1c139ef`、w5-bg `39c16a06`、w5-arena `8b38f9ea`、w4-deck `36bd2599`；
- 编排者：NodeList 去重 `963b2b24`。

w4-d2（对拍 / 性能 / 体积测量）已并入最终门禁：悬浮层包实测 750 518 B gz（raw 1 973 267 B），结果见 `impl/r14/INT-r14.md`，work-24 验收中。

**三份对等审计**（w4-parity-audit-a/b/c，只读；TS 悬浮层 → hm-ui 逐条对照）：

| 审计 | 范围                            | 条数 | P1  | P2  | P3  |
| ---- | ------------------------------- | ---- | --- | --- | --- |
| a    | 壳 / 落位 / 工具条 / 缩放等     | 146  | 0   | 2   | 4   |
| b    | 卡组 / 对手 / HUD / 徽章 / 留牌 | 141  | 0   | 2   | 6   |
| c    | 战棋 / 竞技场 / 舞台            | 76   | 0   | 0   | 5   |
| 合计 |                                 | 363  | 0   | 4   | 15  |

P2 四条：a-7 运行期异常横幅在悬浮层应落 TS 同形 `#overlay-fatal` 且 Unhandled 8 s 后收起（现为常驻通栏、命中白名单外按钮点不到）；a-8 panic 后命中矩形停摆致穿透失效（panic hook 先发空矩形）；b-10 副标题 chip 溢出删减把缩放后的 bounding rect 与布局像素混算；b-125 留牌格提示缺来源 / 切片说明（宿主 `MulliganStageCardVM` 需补 `tip`）。P3 约 15 条（各面板局部重绘不触发协同高亮重涂、拖动待回显守卫、`title`/`data-tip` 等）。四条 P2 的修复包已派（r14-ovl-fix-a/b/c，规约 `FIX-BRIEF-r14-ovl.md`，基线 `fix14/compile`；宿主缺字段另派 r14-host-gaps），P3 择要处理、其余进 r15。

**阈值决定**：**悬浮层包上限 150 000 → 580 000 B gz（r14 初值，已被下文最终结论取代）**（`c249ce0b`，按 `size-budget.json` 规则追加 history；批准人记「编排者 work-8f（10-08，已告用户，用户可改）」）。理由：r13 末悬浮层仅 143 389 B 且含约 20–25 KB 将被删的 PoC；WASM-BRIEF-w4 §7 按 TS 行数折算，批 4（壳 / 构筑 / 留牌 / 计数徽章 / 卡牌大图悬浮层版，约 477 KB）加批 5（战棋约 1 450 行 TS + 竞技场，约 572 KB）同波落地，各包自估合计净增约 300–400 KB；悬浮层最多 5 个 webview 各实例化一次，冷启动另列真机项。**最终结论**：集成实测悬浮层包 **750 518 B gz**，超过 580 000，已按用户 U2「压完按实测上调」于 `44aca984` 把上限改为 **760 000**（history 已追加；580 000 作废）；主窗上限只降不升，由 1 130 000 降到 **1 050 000**，实测 **1 041 706**（`22d19c08`）。r15 计划做悬浮层再压缩，超限时先看 twiggy top，不得靠砍功能。

**待办**：（全量门禁、悬浮层体积实测、r14-ovl-fix 与 fix14-prereq 已完成，r14 整体由 work-24 验收中）fix13-tip 验收；r14-getstate-audience（get-state 按窗口受众）、r14-xtask-port；真机项（悬浮层跟窗 / 失焦隐藏 / 多 webview 冷启动）；主窗侧 TS 删除（r15-del-main-ts，准备分支，真机后才合）。

## 2. 未修复的问题

### 2.1 功能缺口

| #   | 级别  | 问题                                                                                                                                                                   | 为什么还没修 / 修法要点                                                                                                                                          |
| --- | ----- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| F3  | P3 ✅ | Tauri 版不做战棋盘面 JSON 的**导入**（`parseBgBoardExport` / `bgSimSanitize`）                                                                                         | 导入的唯一去向是手动战斗模拟，而模拟按裁决 R1 不移植。除非将来恢复模拟，否则这条永久留在 §3.1                                                                    |
| F5  | P3 ✅ | `npm run unused-exports` 仍有零静态 import 导出与只被测试消费的导出                                                                                                    | 三类：测试经 `importRenderer` / `req()` 动态加载、跨包接口、公开签名类型。扫描器现带 classification；不机械删除。`npm run i18n:audit` 已把门禁做成动态键族登记   |
| F6  | P3 ⏳ | 调度期入手的我方手牌 `turnsInHand` 偏高 1–2 个游戏回合：`own_hand_vms` 对 `from_mulligan` 的牌不走推断值（当时 `game.turn` 仍为 0），只能退到 `NUM_TURNS_IN_HAND` 折算 | WP-4a 残项。修法是把「调度期 = 第 1 个游戏回合」写进 `hand_age_rounds` 的入手回合推断；金标里只有合成夹具 `counters-eb547b189c3f` 覆盖这条，改前先补真实日志断言 |

### 2.2 工程与维护

| #   | 级别  | 问题                                                                                                                                                                                                       | 修法要点                                                                                                                                                                                                         |
| --- | ----- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| E1  | P2 ⏳ | 真实日志夹具：地下竞技场 1 份（2 局）；战棋 6 份（B3-18，HearthSim CC0：2022 单人整局与 3 份前缀、2019 单人整局、2024 Duo 由 annotated XML 转写）。标准天梯局 / 观战局 / 断线重连 / 跨日会话仍全是合成 DSL | 见 [ROADMAP §2](ROADMAP.md) 第 2 项。TS 主进程归档后这是 Rust 实现唯一的真实日志安全网，不是可选项                                                                                                               |
| E2  | P2 ✅ | 工具链 Node 26.8.1 ≠ Electron 43.4.0 内置的 Node 24.18.1                                                                                                                                                   | 2026-09-22 主进程归档后该断层自然消失（Tauri 无 Node 运行时）；`ci.yml` 的 electron-node 作业随之删除                                                                                                            |
| E3  | P2 ✅ | 渲染层仍有一批 `readSrc` / `[LOCK]` 正则源码锁：锁的是实现文本而非行为，重构即断                                                                                                                           | happy-dom 基础设施已就位（`src/test/fixtures/dom.ts`），碰到哪块就把那块的正则锁换成 DOM 行为断言，不做集中重写                                                                                                  |
| E6  | P2 ✅ | 「`defaultSettings` 必须与 `uiModeShowPatch('normal')` 一致」（2026-09-15 用户裁决）的 TS 侧载体随 `archive/electron-ts:src/main/settings.ts` 归档                                                         | 2026-09-22 改由 Rust 锁：`settings::tests::defaults_match_normal_ui_mode_show_patch` 读 `src/shared/uiMode.ts` 的 `UI_MODE_SHOW_KEYS` / `NORMAL_MODULE_OFF`，逐键对 `AppSettings::default()`（扫描面非空才算数） |
| E7  | P3 ⏳ | `crates/hm-app/tests/fixtures/ts-default-settings.json` 的生成命令依赖 `archive/electron-ts:src/main/settings.ts`，归档后只能在 `archive/electron-ts` 上跑                                                 | 夹具冻结为参照；新增设置键时按 TS 语义手工追加（WP-2 即如此），`settings_compat.rs` 头注释已写明                                                                                                                 |
| E4  | P3 ✅ | `data/archetypes.json` 绑死补丁版本，需人工刷新                                                                                                                                                            | 2026-09-20 半自动刷新：本地 28 条 / 云端 top 24，核心卡全部通过 HSJSON。新增候选未写入正式库（权重与中文名需人工定）。过期提示机制保留                                                                           |

---

## 3. Tauri 版与 Electron 版的已知差异

两个壳现在共用的是 `src/shared` / `locales` / `data`（契约、字典、数据），**不再共用渲染层**：Tauri 主窗自 r13 起是 hm-ui 的 WASM 主窗包（`crates/hm-ui`，装配在 `dist/tauri` 根的 `index.html`），`src/renderer` 只剩 TS 悬浮层 / 独立面板窗（出厂在用）和留作一行回退的 TS 主窗；归档的 Electron 版（`archive/electron-ts`）仍是整套 `src/renderer`。Tauri 悬浮层出厂仍载 TS 的 `renderer/overlay.html`；hm-ui 悬浮层页是 `dist/tauri` 根的 `overlay.html`，由设置 `overlayEngine`（`ts` / `wasm`，仅配置文件）切换，真机验收通过后再切默认。主进程一侧的差异见下。

### 3.1 有意不移植

| 项                                                                                                   | 结论                                                                                                                                                                                                                |
| ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **战棋战斗模拟整族**（`bgSim*` / `bgBestPos` / `bgManualSim` / `bgSimSanitize` / `bgSimPro.worker`） | 裁决 R1。D-5 起模拟契约（`BgVM.sim*`）、`showBgSim` 设置键与 `simulate-bg-battle` 命令全部删除，悬浮层不显示任何模拟占位（2026-09-24 IR2-D-08，r7-infra 复核后更正此行；此前的「保留形状恒缺省」措辞已随 D-5 过期） |
| 战棋盘面 JSON 的**导入**方向                                                                         | 随上一条。导出方向（写进战绩的 `bgLastCombat`）已补                                                                                                                                                                 |
| `HmReader.exe` 子进程管理整套（spawn / 握手 / 重启退避 / 杀进程升级链）                              | 改为**进程内 OS 线程**（`hm-app::memory`）。`HmReader` 二进制保留给外部工具，协议逐字节不变（[侧车协议v2](侧车协议v2.md)）                                                                                          |
| `rendererWebPreferences` / `hardenWindow`                                                            | Tauri 没有 preload / sandbox 那套开关，导航由 CSP + `app.security` 管                                                                                                                                               |
| OBS 跨连接多版本状态机（11 项字段 / 机制）                                                           | 只保留三条用户可见语义：开局开录、终局停录、我们开的才停                                                                                                                                                            |
| Twitch 令牌刷新（refresh token）                                                                     | TS 版也没有，登记为不做                                                                                                                                                                                             |
| `trayIcon.encodePng`、`smokeCleanupScript`                                                           | Tauri `Image` 直接吃 RGBA；退出前直接删临时目录                                                                                                                                                                     |

### 3.2 简化 / 降级

**命令层面（4 条行为 / 契约差异）**：

| 命令                 | 差异                                                                                                                                                                                                                                       |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `renderer-ready`     | **有意契约变更**：Tauri webview 没有 `did-finish-load`，因此常规运行也补发整份快照（Electron 版只有 `--smoke` 消费这条）                                                                                                                   |
| `overlay-set-ignore` | **有意契约变更**：入参由 `boolean` 改为 `{ignore, rects?}`（矩形上限 64）。`set_ignore_cursor_events(true)` 的窗口收不到 hover，只靠布尔值会死锁在「穿透了 → 收不到 hover → 永不解除」，改由 Rust 侧 60 fps 轮询 `GetCursorPos` 做命中测试 |
| `save-share-image`   | 不写剪贴板——Tauri 剪贴板插件没有写图片的 API                                                                                                                                                                                               |
| `export-diagnostics` | 已对齐原子发布与 `settings.redacted.json`；日志二次脱敏。**安装包内导出仍待装后手验**                                                                                                                                                      |

**运行时与存储层面**：

| 项                  | 差异                                                                                                                                                                      |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 密钥存储            | `safeStorage` → `keyring`（Windows 凭据管理器）。Electron 的 `safeStorage:v1:` 密文不是公开契约，Rust 解不开 → 视为缺失要求重填，**不删原值**，便于回退 Electron          |
| 非 Windows 密钥     | 走 `secrets.json`（0600）并 `warn`，不拉 libsecret 依赖                                                                                                                   |
| 任务栏闪烁          | 已接 `FlashWindowEx`；真实任务栏观感仍待对局中手验                                                                                                                        |
| 置顶层级            | Electron 有 `screen-saver` 档，Tauri 只有布尔 `always_on_top`                                                                                                             |
| 日志                | 去掉 300 ms 批量队列，每条直接 append；其余口径一致（2 MB × 5、连续 5 次失败停写、落盘前脱敏）                                                                            |
| 定时器与运行时      | `hm-core` 无运行时：4 个定时器、`fs.statSync`、本地时区、`console.warn`、`power.reset()` 全部改注入或搬到宿主；存储的 250 ms 防抖与失败退避由 hm-app 驱动                 |
| 折日                | 按系统本地时区（`hm-data::clock::LocalTz::System`，`offset_minutes` 读系统时区偏移），与前端 `new Date()` 同口径——WP-1D 之后已从早期的「一律 UTC」改回本地时区（IR-E-21） |
| 并发                | `inflight` / `loadGeneration` / `endpointInflight` 等单飞与代际提交整体取消，改阻塞式 + 调用方串行调度                                                                    |
| `matches.json`      | 字段顺序与 TS 不同（快照字节数不同）；WAL v2 检查点靠 `count+bytes` 自洽，双向互读有金标                                                                                  |
| 解析器细节          | 事件出口由回调改返回 `Vec`；`dispatchErrorCount` 恒 0；`parseInt` 的 `NaN` → `0`；规则条目结构非法时直接丢弃该条（TS 留脏条目让匹配函数判否）                             |
| `bgLastCombat` 读回 | 只做结构校验（TS 走 `bgSimSanitize`，属不移植的一族）——写入侧口径已与 TS 对齐                                                                                             |
| Twitch / OBS        | 手写最小 IRC；obws 的 OBS ≥30.2 版本校验用 `DangerousConnectConfig` 跳过（每连一行 warn）                                                                                 |
| 非 Windows          | 一律占位实现，返回「不可用」而非 panic                                                                                                                                    |

---

## 4. 待真机复验（Windows + 炉石 + 显示器）

> 2026-09-22 批次的可执行测试计划（步骤 / 预期 / 记录方式）见 [Windows真机验收计划-2026-09-22.md](Windows真机验收计划-2026-09-22.md)（第二轮批 1 的复核项在该文 §3.2）；结论回填本节，编号沿用。

**CI 已自动覆盖、不必人工重列的**：`rust.yml` ubuntu 作业跑 fmt / clippy / `cargo test --workspace --all-features`；
windows-latest 作业**真编译 + 真跑** `hm-memory` 与 `hm-app` 的 `#[cfg(windows)]` 分支并出 msi / nsis 产物，
**且已装包 + 启动 + 跑 smoke**（IR-G-06：此前「不安装、不启动、不跑 smoke」的说法已过时）——`rust.yml` 的
windows 作业依次静默安装 NSIS 包、`--smoke` 起真实进程等主窗 + 悬浮层到齐、`--replay` 跑金标重放、
最后静默卸载并核对目录清空（步骤名分别是 `Install NSIS package (silent)` / `Smoke (installed build)` /
`Replay golden (installed build)` / `Uninstall (silent) and verify clean`）。`windows-verify.yml` 在
2026-09-22 删掉了 electron-builder 的打包 / NSIS 装卸作业，现在只在真机上跑一遍 TS 单测、前端构建与
侧车产物，这一份确实不覆盖「装上并启动 Tauri 包」，但 `rust.yml` 已经覆盖，不是空白。

每条结案都要记录：版本、输入样本、预期、实际、日志或截图、操作者。「未观察到问题」不算结案；
真机发现的缺陷转成最小匿名化回归样本再进夹具。

### 4.1 侧车 / 内存读取

1. 进程附着与多开：战网闪屏 8 s 内不附着；`Hearthstone.exe` 多开时选中正确 pid；退游戏后 `attached` 回落且不泄漏句柄。
2. PE / 根域定位：在真实 `mono-2.0-bdwgc.dll` 里找到 `mono_get_root_domain`、rip 相对解码得非空根域、`Assembly-CSharp` image 命中。
3. 偏移表选表：stderr 的 `unity=` 不是 `?`；`classCount` 非 0 且 `SceneMgr` 在表内。
4. 逐字段与 v1 对拍：`scene` / `rank` / `bgRating` / `arenaDraft.*` / `hoverCard` / `bgShop` / `bgRaces`。
5. `offsets-suspect` 诊断：偏移不匹配时第 10 轮出现一次，恢复即复位。
6. 握手与协议兼容：`offsetsSchema` 以 `unity2019-22/` 开头、`capabilities` 含 `hsWindow`；窗口变化的稀疏帧要带上最近一次完整帧的 v1 字段。
7. 收尾不留孤儿：stdin 写 `exit` 后 0 退出；主进程被杀时随 EOF 退出。
8. 进程权限 / 杀软：普通账户下 `OpenProcess(VM_READ|QUERY_INFORMATION)` 是否成功；被拦截时按「读不到窗口」降级。
9. 进程内线程 ≠ 侧车进程：hm-app 进程内读取的采样节奏（疑点 5 s / 热态 200 ms / 有数据 1 s / 心跳 2 s）与独立 `HmReader.exe` 一致。
10. pid 定位：`hearthstone_pid`（IR-D-29：模块头旧名 `find_hearthstone` 已不存在）在闪屏期就能给 `ProcessOnly(pid)`，使跟窗先于 mono 加载起效。
11. **Q6 的度量数据**：侧车在非选秀场景读 `m_draftDeck` 的实际影响（`hs.memReader.arenaDeckFrameStats`），跑一段时间后据此裁决是否去掉。

### 4.2 悬浮层与窗口

1. 穿透：`set_ignore_cursor_events(true/false)` 对 `WS_EX_LAYERED` 透明置顶 WebView2 窗的实际效果，切换无闪烁。
2. 混合 DPI 命中测试：`GetCursorPos` 是物理像素，按窗口 `scale_factor` 换算；125% / 150% / 多显示器混合缩放下边界正确。
   **矩形上报通路是最近才修好的**（此前形参名写错，`rects` 根本到不了 Rust），真机要从零开始看。
3. 跟窗：150 ms 内出帧并贴合客户区，静止时不刷帧，CPU 占用可接受。
4. 窗口 mode 判定：窗口化 / 无边框 / 独占全屏 / 最小化四态；独占全屏下置顶窗画不上去时状态页给出「改无边框」提示。
5. 置顶层级：无 `screen-saver` 档时能否稳定盖住炉石（含 Alt-Tab 往返、其它置顶程序共存）。
6. DPI 感知：`init_dpi_awareness` 只在侧车 bin 里调用；进程内跟窗依赖 Tauri 自身的 per-monitor v2，核对 `GetDpiForWindow` / `frame` / `client` 是否仍是物理像素。
7. 前台状态：切走后 `foreground:false` 在 150 ms 内到达；Alt-Tab 往返不抖动。
8. 工作区回落：跟窗失败时回落主显示器工作区，矩形正确扣掉任务栏。
9. 四个独立面板的几何：拔插显示器后被拉回可见区；拖动 / 缩放后落盘、重启复位。
10. 建窗即穿透的时序：推迟到 `show()` 之后下发是否仍必要、首帧有无「短暂可点 / 可穿」空窗期。
11. 悬浮层页面与 WebView2 形态：打包后 `renderer/overlay.html` 能加载；`tauri.localhost` / `ipc.localhost` 与 CSP 匹配；`withGlobalTauri` 注入脚本不被 `script-src` 挡。
12. 皮肤底图：`convertFileSrc` + asset 协议在真机放行。原静态 scope `$APPDATA/HearthMate/skins/**` 从代码即可判定会拒（`$APPDATA` = identifier 目录），已改为 boot 时 `allow_directory(<userData>/skins)`（改进计划 EN-02），待真机确认放行。
13. **留牌舞台的纵向落位**：`16vh / 20vh / 100vh` 与四张牌时的 `6vh / 128vh` 是一组没有出处的魔数（竞技场舞台那组 `13vh / 55vh / 80vh` 是对着真机截图调的，这组没有）。内部自洽，但是否真的压在游戏换牌展示牌上只能看真机。**不要凭感觉改数值**。
14. 三枚新图标与关键牌五类色的目视确认；浅色主题对比度按公式复算过（`#825d22` on `#f6f6f9` ≈ 5.5:1）。
15. 悬浮层观感：0.7 缩放档下 `.pct` 列「100.0%」的可读性、30 张全灰显时的面板高度、工具条 5 枚按钮与副标题 chip 抢宽度、面板 280 px 下的卡图悬停、锁定穿透态下指针压到奥秘候选行时穿透是否按预期解除。
16. **手牌 → 记牌器高亮（WP-3b）**：内存侧车上报的游戏内悬停（`hs.memReader.hoverCardId`）命中手牌 / 牌库行时三档高亮的实际观感——`.synergy` 受影响行、`.synergy-src` 来源行、`.synergy-locked` 钉住整组在真机缩放档下是否分得开；调度舞台上悬停贴牌评分块（`#mulligan-options` 现在是悬停容器）会弹出卡图大图，压在游戏换牌展示牌上的观感要一并看。Linux 上无炉石、无内存读取，这两条一行都没跑过。
17. **对手手牌标记层与游戏手牌扇形的对齐**（WP-2，2026-09-22 用户裁决推翻 34e2bb7 的移除）。
    标记按 Firestone `opponent-card-infos` 的落位表落在 `min(W,H) × 0.1H` 的舞台上
    （`shared/overlay/geometry.handArcOffsetVh` / `handMarkersStageRect`），坐标一律 vh ——
    前提是悬浮层窗口确实贴着炉石**客户区**（`policy::overlay_target_bounds`）。本机无炉石、
    无显示器，整条对齐关系**一次都没在真机上看过**，要验三件事：
    - 缺省几何：舞台原点取窗口水平中线（`defaultX = 0.5(W−H)`）。spec-common 记下的 Firestone
      缺省是客户区宽度的 **0.53** 处，差 ≈0.03W（1080p 约 58px），而那份数字本身标着「待真机校准」，
      所以先取中线这个中性值。真机量出扇形中心后若确为 0.53W，改 `handMarkersStageRect` 的
      `defaultX` 一处即可（落位表与舞台宽高都不用动）。
    - 拖柄校准：拖 `#opp-hand-markers-handle` 写 `overlayPosOppHandMarkers`（像素），`{-1,-1}`
      是「用缺省几何」哨兵。要确认拖完重启仍复位、且跟窗刷新不会把它拽回缺省位。
    - **1080p / 1440p / 21:9 各验一次**：vh 坐标系理论上与分辨率无关，但 21:9 下舞台宽被
      `min(W,H)` 夹成 H、左右各溢出一大截，实际扇形是否仍落在表里的 −21.8vh…+10.6vh 区间
      只能看真机。顺带看 1 / 7 / 12 张与「爆手牌」（>12 张按比例映射回 12 张表）四档的叠序。

    另两件同样只能真机看：胶囊在窗口化小分辨率下会不会互相压住（它横向排四格，不是当年那个
    30px 圆球），以及锁定穿透态下指针压在胶囊上时穿透是否按预期解除（`.ohm-chips .ohm-chip`
    与 `.ohm-handle` 已进 `OVERLAY_IGNORE_CLOSEST_SEL` / `OVERLAY_RECT_SEL`，10 张牌 + 拖柄
    共 11 个矩形，在 hm-app 的 64 上限内）。

18. **奥秘候选浮窗的滚动手感（锁定穿透态）**（WP-4b #2）。候选列表现在由内层
    `.secret-cands-list` 承担 `overflow-y: auto` 与 `pointer-events: auto`，并顶替
    `.secret-cands .row` 进了 `OVERLAY_IGNORE_CLOSEST_SEL` / `OVERLAY_RECT_SEL`（12 张候选
    从 12 个矩形收敛成 1 个）。本机无炉石无显示器，要验三件事：锁定穿透态下指针压在列表上时
    穿透确实解除、滚轮能翻候选且不把滚动透传给游戏、列表的空白间隙现在也可命中（此前只有行本身
    可命中）会不会让人觉得「浮窗变成了一块吃鼠标的板子」。
19. **对手 HUD 胶囊的拥挤度**（WP-4b #3）。对手侧现在最多七枚胶囊（生命+护甲 / 攻 / 法伤 /
    法力 / 手牌 / 牌库 / 奥秘），与我方对称但对手面板默认宽 280px。要看的是窗口化小分辨率与
    0.7 缩放档下会不会换行或互相压住；真挤的话优先砍「牌库」（底栏已有同一个数），而不是砍
    法力——那是「他这回合能打出多少」的唯一出口。

### 4.3 系统集成

1. 托盘：图标在 16 / 20 / 24 / 32 档的清晰度；浅色与深色任务栏都看得见；双击展开主窗；四项菜单与勾选态同步；托盘建不出时「关窗即退出」的降级。
2. 全局热键：七个加速键被占用时的失败码与状态页提示；一个失败不影响其余六个；既有 `settings.json` 的加速键串不用迁移。
3. 自启：勾选后 HKCU Run 项是带引号的当前 exe（便携版为 `PORTABLE_EXECUTABLE_FILE`），插件写过的旧值与换目录后的旧路径被改写；取消时连 StartupApproved 一起删干净（E1-07）。
4. 任务栏闪烁：确认是否确需提醒，再定走 `FlashWindowEx` 还是托盘气泡。
5. 剪贴板：复制炉石卡组码后 2 s 内弹出导入；与第三方剪贴板管理器共存不抢占。**判定与载荷最近才改过，要重新走一遍。**
6. 分享图不入剪贴板：确认用户是否依赖「保存即入剪贴板」。
7. `open-logs-dir`：能拉起资源管理器并定位到 Logs；目录缺失时的弹框文案与 `{ok:false}` 口径。
8. 单实例：再次双击图标时第二进程立刻退出且已有主窗被拉到前台。
9. 退出 / 关机清理：托盘退出 / 关主窗 / Windows 注销关机三条路径都能 flush 设置与存储、停 OBS、反注册热键、拆托盘，不留僵尸进程。
10. 密钥：Windows 凭据管理器读 / 写 / 删都通；老 `safeStorage:v1:` 密文按「已丢失」提示重填且**原值不被删**；诊断里 `secrets=windows-credential-manager`。
11. OBS 起停与重连、Twitch 拒连与重连、HTTP 覆盖页 token 轮换与端口占用（归档分支上的 Electron 版同样未验）。

### 4.4 数据与网络

1. 老密文的回退兼容：升级到 Tauri 版后再回退到 `archive/electron-ts` 的构建，`settings.json` 里的旧密文仍能被那个版本解开用。
2. 代理三档：系统 / 手动 / 直连在真机网络下生效；改设置后取数客户端重建；非法地址有日志无崩溃。
3. 更新检查：GitHub latest 可达（含代理下）、超时与错误文案、无 release 时不误报。
4. **安装包签名与装后能起**：msi / nsis 在真机安装、SmartScreen 提示、装完能起主窗、卸载无残留——目前完全没有自动化证据。2026-09-22 起这是唯一的出包路径（Electron 的 NSIS / portable 作业已随归档删除，那条线本来也未验）。
5. 云统计：端点可达、12 h 周期与失败退避；`cloudStatsEnabled` 关掉后确实不出网。
6. 卡图回源：首次进卡组页时逐步补齐、界面不卡；离线时只记 debug 不写占位文件。
7. `card-art:` 协议在 WebView2：`uri().path()` 确为 `/tile/X.png`、CSP `img-src` 放行——否则表现是「图全不显示、日志没异常」。
8. 出包后的资源路径：安装版里 `locales/` 与 `data/`（含 `data/rules/`）真被打进 resources 且解析命中；否则会静默落到相对路径 → 空卡库 / i18n 键裸露。
9. userData 向后兼容：真机落在 `%APPDATA%\HearthMate`，Electron 老用户（归档分支的构建）的存档直接被读到。
10. HTTP 覆盖页：127.0.0.1 端口绑定是否触发防火墙弹窗；OBS 浏览器源能取到 `/deck`，token 轮换后旧 URL 失效。
11. 持续运行 60 分钟：日志追赶、多窗口、侧车开关下的主线程 / CPU / 内存 / IPC 记录。

### 4.5 日志与追赶

1. `log.config` 读改写：四段被正确补齐且用户自有 section 不被吃掉；炉石退出回写后「我已重启」（`recheck-log-config`）能重算结论。
2. 安装目录探测：`product.db` + 125 条候选的命中率与耗时（C–Z 盘枚举会不会卡住启动）。
3. 日志目录与进程存活：炉石启停时 `hsProcessRunning` 8 s 内翻转、悬浮层随之显隐。
4. 会话目录切换：重开炉石产生新 `Logs/Hearthstone_<时间戳>` 时旧句柄关闭、新会话从头读、不串场。
5. 大文件冷启动追赶：几十 MB `Power.log` 的追赶耗时、界面是否卡顿；失败降级（跳到文件尾 + `degraded=true`）是否被触发。
6. 观战守卫：进出观战时 Begin/End 成对、观战局不进战绩。
7. 滚动日志：`%APPDATA%\HearthMate\logs` 的滚动份数与命名；磁盘满 / 无权限时连续 5 次失败即停写不崩；脱敏后无绝对路径与 token。
8. **只有合成夹具证据的解析口径**（用真实 `Power.log` 对拍）：2026-09 扩充的 23 项计数器、跨日时间锚推进、对局中 `CREATE_GAME` 的断线重连快照、战棋酒馆法术时序与 `BACON_PLAYER_EXTRA/OVERDRAWN_GOLD_NEXT_TURN`、附魔 `TAG_SCRIPT_DATA_NUM_1/2`。战棋身份 / 阶段 / 英雄三选一 / Duo 组队已有 CC0 真实日志（B3-18，2019–2024 客户端），现行客户端按验收计划 §3.2 复核；Q8 已结案（D-16）。
9. 诊断包：导出的包里 `secrets=windows-credential-manager`、`memory_impl` 标进程内线程、脱敏无遗漏。
10. `--replay` / `--smoke` 人工核对：真机 `--replay <Power.log>` 起壳后状态页 / 卡组页确实显示这一局；`--smoke` 在安装版里写出 `SMOKE_OK` 并 0 退出。

### 4.6 对局内容矩阵（两个壳都要走一遍）

| 范围                | 必测操作 / 条件                                                             | 验收证据                                           |
| ------------------- | --------------------------------------------------------------------------- | -------------------------------------------------- |
| 首启 / 离线         | 空 userData、卡库无缓存、下载失败、旧缓存、重新联网                         | 可进 UI，状态真实，重试后恢复，设置与卡库状态一致  |
| 构筑 / 好友局       | 双方先后手、本地 PlayerID 1 / 2、换牌、投降、完整结算、返回菜单             | 卡数、硬币、胜负、对手与去重结果可对照真实日志     |
| 竞技场 / 地下竞技场 | 新选秀、礼包复份、代码先到、卡库晚到、重抽、重新打开客户端                  | picks、权威 deck、模式、W-L 正确；旧轮不污染新轮   |
| 重连 / 日志轮转     | 中局启动、断线重连、进程重启、新日志目录、截断、读取短暂失败                | 无重复战绩，牌数 / 历史可恢复，降级原因可见        |
| 战棋                | 单人、Duo、身份不全、不支持异常 / 饰品、英雄三选一                          | 不支持时不显示伪概率；Tauri 版恒显示「不支持模拟」 |
| 显示环境            | 820 / 1000 宽、满数据长列表、中英文、125% / 150% DPI、双屏、断开副屏        | 无挡住关键按钮、裁切提示、无法触达内容或失控窗口   |
| 文件存储            | 备份取消、磁盘失败、每个清除写入点失败、恢复含 WAL / archive 的备份         | 失败不谎报成功，恢复后记录与设置逐项一致           |
| 无障碍              | 屏幕阅读器读出 108 个计数器下拉的「计数器 + 我方 / 对手」名称；键盘焦点可见 | 逐项记录读出的文本                                 |

---

## 5. 界面待办（UI 改版遗留）

§5.1–§5.3 已在 2026-09-20 Windows 批次落地（见 §1.2 #22）。下面只保留改动时仍会踩的脆弱处。

### 5.4 已知脆弱处（不是缺陷，但改动时会踩）

- 设置页导航滚动高亮的 `rootMargin: -72px` 假定 sticky 页头高 72 px，页头高度变了要同步。
- `syncDepDisabled` 必须早于 `renderSettings` 尾部对 `#btn-http-overlay-*` 的 disabled 赋值，否则 dep 规则会把按钮重新放开。
- 搜索高亮改写 `.lbl` 的 `textContent`，切语言后 `applyI18n` 会覆盖，需重新输入触发。
- `tokens.css` 在两份 CSS **之前**加载，让令牌生效的办法是删掉重复与冲突的声明，不是再写一层。
- 源码锁类的扫描一律先断言**扫描面非空**（文件读到了、选择器块找得到、命中数 > 0）再断言内容——grep 型断言零匹配时会静默全绿。

---

## 6. 不确定 / 待裁决

这些不是「还没来得及做」，是**缺判据**：拿到数据或用户拍板之前不该动代码。

| #   | 事项                                                               | 缺什么                                                                                                                                                                                                                                                                                                                    |
| --- | ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Q6  | 侧车是否继续在非选秀场景读 `m_draftDeck`                           | 真机跑一段时间的 `arenaDeckFrameStats` 数据（§4.1 第 11 条）                                                                                                                                                                                                                                                              |
| U7  | 悬浮层面板内「缩放」档是否放行（`INPANEL_SCALE = false`）          | 产品取舍。放行要同时把 `overlayScale` 加进悬浮层角色的 `set-setting` 白名单（现有用例明确断言它**不在**白名单内），属放宽权限面                                                                                                                                                                                           |
| U8  | 留牌舞台的一组纵向魔数                                             | 真机截图（§4.2 第 13 条）。**仓库里没有任何可据以判断的材料，不要凭感觉改**                                                                                                                                                                                                                                               |
| U9  | 「保存分享图即入剪贴板」是否是用户依赖的行为                       | 用户意见。Tauri 版做不到（§3.2），若确实依赖就得另想办法                                                                                                                                                                                                                                                                  |
| R5  | `bgLastCombat` 在 Tauri 版的实际价值                               | 数据已按 TS 口径写入，但「复制盘面」的唯一站内消费者（手动模拟）不移植（2026-09-22 WP-4C：Tauri 下本就不渲染的「复制盘面」按钮与悬浮层重摆 / 盘面导入导出交互代码已删）。若用户只往外部模拟器粘贴，现状够用；否则要重新审视裁决 R1                                                                                        |
| A10 | 首启是否要先征得同意再开云统计 / 内存侧车、再改游戏的 `log.config` | 产品拍板。现状：`defaultSettings` 的 `cloudStatsEnabled` / `memoryReaderEnabled` 都是 `true`（Rust `crates/hm-app/src/settings.rs` 的 `AppSettings::default()`），`ensureLogConfig` 在启动时就写。五步引导是**事后**告知（「已写入 · 重启炉石后生效」），不是事前确认。要么补首启开关，要么把「自动开启」写成一条正式裁决 |
| A11 | 主播模式该不该延伸到导出（CSV / 回放）                             | 产品拍板。现状：CSV 导出**有意不脱敏**，理由写在 `mainIpcHandlers.ts:1056` 的注释里（「用户主动发起的本地数据导出 = 完整个人存档」），但界面没有任何提示。屏幕上打了码、导出的文件里却是真名，这个落差目前只有读代码的人知道                                                                                              |
| R6  | 折日按系统本地时区对跨时区用户的影响                               | 真机改系统时区后跑一遍，看「今日会话」「月度趋势」的分界与缓存是否随之正确失效（§3.2；IR-E-21：此前写成「一律 UTC」已过时，现按 `LocalTz::System`）                                                                                                                                                                       |

---

## 7. 历史审阅索引

以下文档已于 2026-09-20 并入本文并删除。代码与测试注释里形如 `docs/12 §4.2`、`docs/11 B05`、`WP-D` 的引用
指向并入前的原文，可用 `git log -- docs/` 找回。编号命名空间不再复用。

| 原文件                                                                                   | 编号空间                                                   | 产出时间           | 现状                                                                                                                  |
| ---------------------------------------------------------------------------------------- | ---------------------------------------------------------- | ------------------ | --------------------------------------------------------------------------------------------------------------------- |
| `REVIEW.md`（旧台账的历史快照段）                                                        | L / T / C / B / M / D / A / R / O / E                      | 2026-09-09 ~ 09-10 | 全部销项；裁决 Q1–Q9 收进 ROADMAP §4                                                                                  |
| `REVIEW.md` 顶部「2026-09-12 当前审查」                                                  | N01–N17                                                    | 2026-09-12         | 全部销项                                                                                                              |
| `09-HearthMate-2388b9b-对抗审阅-2026-09-12.md` + `09-附件/`                              | X-01–X-07                                                  | 2026-09-12         | 全部销项                                                                                                              |
| `10-UI改版实施记录-2026-09-13.md`                                                        | —（实施记录）                                              | 2026-09-13 ~ 09-15 | 存活的未完成项收进 §5                                                                                                 |
| `review2.md`                                                                             | A01–A16                                                    | 2026-09-16         | A01（快照缺件，非仓库缺陷）与 A02–A09 销项；**A10 / A11 是没裁决过的产品项，收进 §6**；A12–A14 的后裔见 §2 的 E3 / F4 |
| `review-2026-09-17.md`                                                                   | R01–R06                                                    | 2026-09-17         | 全部销项                                                                                                              |
| `11-b2885b5-审阅-2026-09-19.md`                                                          | B01–B19                                                    | 2026-09-19         | 全部销项；B10 / B19 不采纳，理由收进 ROADMAP §4（U3 / R4）                                                            |
| `12-全量代码审阅与Rust可行性-2026-09-19.md`                                              | L1–L11 / B1–B10 / D1–D12 / M1–M11 / U1–U10 / O1–O5 / Q1–Q9 | 2026-09-19         | 全部销项；§8 的 Rust 可行性结论收进 `rust/00-架构与阶段.md` 与 ROADMAP §4（R1–R3）                                    |
| `remediation-12/00-工作包与约束.md`                                                      | WP-A ~ WP-H                                                | 2026-09-19         | 七包 + 收尾全部合并；存活项收进 §2 / §4                                                                               |
| `remediation-12/01-侧车协议v2.md`                                                        | —（协议规格）                                              | 2026-09-19         | 未删，移到 [`侧车协议v2.md`](侧车协议v2.md)                                                                           |
| `rust/02-波次2收口与真机复验清单.md` §3 / §4（其余章节留在 `rust/02-装配现状与出包.md`） | —                                                          | 2026-09-19         | 差异表收进 §3，真机清单收进 §4                                                                                        |
| `review-evidence/`                                                                       | —（门禁快照 JSON / 日志）                                  | 2026-09-12         | 对应的问题已全部销项，证据随文档删除                                                                                  |

docs 下现存文件：

| 文件                                                         | 性质                                                                    |
| ------------------------------------------------------------ | ----------------------------------------------------------------------- |
| [`ROADMAP.md`](ROADMAP.md)                                   | 滚动台账：现状、下一步、裁决                                            |
| `REVIEW.md`（本文）                                          | 滚动台账：问题、差异、真机清单                                          |
| [`侧车协议v2.md`](侧车协议v2.md)                             | 规格：内存侧车的 stdout 协议（`crates/hm-memory` 引用）                 |
| [`rust/00-架构与阶段.md`](rust/00-架构与阶段.md)             | 规格：crate 划分、序列化契约、金标口径                                  |
| [`rust/01-前端桥.md`](rust/01-前端桥.md)                     | 规格：`window.api` shim、`IPC_ARG_NAMES` 登记面、CSP                    |
| [`rust/02-装配现状与出包.md`](rust/02-装配现状与出包.md)     | 记录：装配现状、68 条命令状态、Windows 出包、用户升级说明               |
| [`rust/03-补丁日与规则维护.md`](rust/03-补丁日与规则维护.md) | 规程：补丁日 / 新扩展上线前后的录日志、检查清单与待更新文件（F1-R3）    |
| `ui-design/`                                                 | 规格：设计规范、画板与原型（`tokens.test.ts` 会读 `tokens.css` 与画板） |
