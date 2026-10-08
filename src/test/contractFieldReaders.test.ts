/**
 * IR2-D-14：契约（`src/shared/contract/*.ts`，Rust 经 ts-rs 生成）里渲染层零读取的字段必须有归类。
 *
 * 审阅按词法统计出 44 个字段在 `src/renderer` 与 `src/shared`（去掉生成物与测试）里一次都不出现，其中
 * 5 个意味着界面少一条应有的提示，其余是宿主自用 / 诊断 / 导出件专用——但哪一类都没写，新加的死字段
 * 也不会有人发现。这里用同一口径（字段名作为标识符在渲染层源码里出现过即算有读者；`types.d.ts` 只是
 * 声明、不算读者）重算：零读取的字段必须登记在 {@link UNREAD_CONTRACT_FIELDS} 并写明归类，登记项必须
 * 还是契约里真实存在的字段。归类写在这里而不是 Rust 定义处：`hm-core/src/types.rs` 正被 r7-wasm0a 整体
 * 迁进 `hm-contract`，逐字段加注释会与迁移大面积冲突；WASM 重写后渲染层即 Rust，按读点重新定性。
 *
 * r15（r15-rebase-main 删 TS 主窗、r15-del-ovl-ts 删 TS 悬浮层）：渲染层 = 两窗共用、尚未随 de-npm 删除的共享 TS
 * （`src/renderer`、`src/shared`）+ hm-ui（`crates/hm-ui/src`，主窗与悬浮层唯一的渲染层）。hm-ui 里按 Rust 字段名
 * （camelCase → snake_case）或原名出现即算有读者。于是「WASM 页面读（TS 不读）」一类绝大多数随之出表；TS 两窗删掉后
 * 只剩宿主读的字段（设置键、状态页 / 战绩页原始量、悬浮层面板 VM 的输入与计数器原始量）按三个新归类登记。本用例随
 * r15-de-npm 删除（契约字段的「零读取登记」改由 Rust 侧承担，见 ts-test-ledger）。
 *
 * 词法口径只会少报（同名字段在别处被读就算有读者），不会误报。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const REPO_ROOT = path.join(__dirname, '..', '..');

/** 词法口径撞名：字段名在渲染层作为 i18n 键 / 泛名出现，词法扫描算它「有读者」，但 TS 并不读契约里的这个字段。 */
const COLLISION = '词法撞名（i18n 键 / 泛名），TS 不读';

type Category =
  | '宿主自用'
  | '诊断'
  | '导出件专用'
  | '宿主专用设置键'
  | '待接：界面缺提示'
  | '待接或删'
  | 'WASM 页面读（TS 不读）'
  | '设置页按宿主元数据读写'
  | '宿主下沉（主窗页 VM 由宿主读它拼）'
  | '宿主下沉（悬浮层面板 VM 由宿主读它拼）'
  | typeof COLLISION;

/** 渲染层零读取的契约字段 → 归类（`类型.字段`）。有了读点就从这里删掉。 */
const UNREAD_CONTRACT_FIELDS: Readonly<Record<string, Category>> = {
  // ── WASM 页面读、但 hm-ui 用的不是同名字段（词法口径扫不到），TS 不读 ──
  'OnboardingVM.allDone': 'WASM 页面读（TS 不读）', // w2-host-status
  'OppArchetypeVM.cloudWr': 'WASM 页面读（TS 不读）', // w4-host-opppanel
  'SettingDepRule.equals': 'WASM 页面读（TS 不读）', // w3-host-schema
  // ── 待接：界面少一条应有的提示（IR2-D-14 点名，归 UI / 悬浮层包） ──
  'MetaStatEntry.mullWrN': '待接：界面缺提示', // 调度留牌胜率不给样本量
  'MetaStatEntry.mullWrReliable': '待接：界面缺提示', // 调度留牌胜率不标「样本少」
  'MatchReplayVM.turnsCapped': '待接：界面缺提示', // 回放超 240 回合截断不提示
  'ArenaOfferVM.classWr': '待接或删', // 选秀三选一的职业胜率基线
  'NetHealthVM.slowSince': '待接或删', // 网络变慢的起始时刻
  // r15：设置页「专家模式已开」清单项的出厂值，TS 主窗删除后渲染层不再读（hm-ui 只读 key / 文案）
  'SettingExpertActiveEntry.factory': '待接或删',
  // ── 导出件专用：战棋最后一战盘面，只随单局「导出回放」的整条记录导出（IR2-D-04） ──
  'MatchRecord.bgLastCombat': '导出件专用',
  'MatchBgCombat.myHero': '导出件专用',
  'MatchBgCombat.oppHero': '导出件专用',
  'MatchBgCombat.myTier': '导出件专用',
  'MatchBgCombat.oppTier': '导出件专用',
  'MatchBgCombat.myHealth': '导出件专用',
  'MatchBgCombat.oppHealth': '导出件专用',
  'MatchBgCombatMinion.venomous': '导出件专用',
  'MatchBgCombatMinion.cleave': '导出件专用',
  'MatchBgCombatMinion.megaWindfury': '导出件专用',
  'MatchBgCombatMinion.enchantScriptNums': '导出件专用',
  'MatchBgCombatMinion.enchantScriptNums2': '导出件专用',
  'MatchBgCombatMinion.enchantCardIds': '导出件专用',
  // ── 宿主自用：持久化 / 归轮 / 打分的中间量，渲染层不需要 ──
  'MatchRecord.scenarioId': '宿主自用',
  'MatchRecord.myName': '宿主自用',
  'MatchRecord.bgOfferPicks': '宿主自用', // bg/offers.rs 用
  'ArenaRun.runKey': '宿主自用', // 轮次绑定
  'ArenaRun.runKeyAliases': '宿主自用',
  'ArenaRun.redrafted': '宿主自用',
  'ArenaRun.deckCodes': '宿主自用', // 开局码归轮
  // IR2-I-05（r7-data）：轮次里固化的分账胜负只是取数口径的输入，行上下发的是合并后的 wins / losses
  //（hm-app `arena_run_row` 删掉 `tally` 再下发）；集成 int/r7 时登记
  'ArenaRun.tally': '宿主自用',
  'ArenaRunTally.normalWins': '宿主自用',
  'ArenaRunTally.normalLosses': '宿主自用',
  'ArenaRunTally.undergroundWins': '宿主自用',
  'ArenaRunTally.undergroundLosses': '宿主自用',
  'ArenaRunRow.runKey': '宿主自用',
  'ArenaRunRow.runKeyAliases': '宿主自用',
  'ArenaRunRow.redrafted': '宿主自用',
  'ArenaRunRow.deckCodes': '宿主自用',
  'ArenaRefCard.deckN': '宿主自用',
  'ArenaRefCard.drawnN': '宿主自用',
  'BgOfferCandidateVM.statId': '宿主自用',
  // WASM 批 0 ①（w0-typed-a）：restore-data 回包的「即将重启」恒 true，宿主据此排定自动重启，渲染层只看 ok / restored
  'RestoreDataReply.restarting': '宿主自用',
  'DraftAddition.droppedOverlap': '宿主自用',
  // w0-typed-b（WASM 批 0 ①）：shared/skin.ts 手写的预设摘要接口改为契约生成物后，`createdAt` 这个词在渲染层
  // 源码里一次都不出现了——此前是那份手写声明让词法口径把两处都算成「有读者」
  'UserSkinPreset.createdAt': '宿主自用', // 建槽时刻只进 skins/index.json；画廊签名只用 updatedAt
  'SavedDeck.createdAt': '宿主自用', // 建库时刻只存盘；卡组库界面不显示、不按它排序
  // ── 宿主专用设置键：窗口几何 / 迁移水位，只由宿主读写 ──
  'AppSettings.extraWinDeckBounds': '宿主专用设置键',
  'AppSettings.extraWinOppBounds': '宿主专用设置键',
  'AppSettings.extraWinBgBounds': '宿主专用设置键',
  'AppSettings.extraWinArenaBounds': '宿主专用设置键',
  // r14-ovl-trial：悬浮层引擎试用开关，宿主建悬浮层 / 面板窗时读（windows.rs），设置页不露出、只能改配置文件
  'AppSettings.overlayEngine': '宿主专用设置键',
  // ── r15：设置页按宿主元数据读写——hm-ui 设置页的行由宿主 `settings_ui_schema()` 下发，值按键名字符串取 / 写，
  //    键名不作为标识符出现在渲染层源码里（TS 主窗删除前由 appSettings.ts / settingsMeta.ts 按名读写） ──
  'AppSettings.arenaTimeSlice': '设置页按宿主元数据读写',
  'AppSettings.autoDetectDeck': '设置页按宿主元数据读写',
  'AppSettings.clipboardWatch': '设置页按宿主元数据读写',
  'AppSettings.cnCardsFallback': '设置页按宿主元数据读写',
  'AppSettings.metaDemoMode': '设置页按宿主元数据读写',
  'AppSettings.minimizeToTray': '设置页按宿主元数据读写',
  'AppSettings.notifyTurnFlash': '设置页按宿主元数据读写',
  'AppSettings.obsAllowRemote': '设置页按宿主元数据读写',
  'AppSettings.obsEnabled': '设置页按宿主元数据读写',
  'AppSettings.obsPassword': '设置页按宿主元数据读写',
  'AppSettings.obsUrl': '设置页按宿主元数据读写',
  'AppSettings.overlayHideWhenUnfocused': '设置页按宿主元数据读写',
  'AppSettings.recordFriendlyMatches': '设置页按宿主元数据读写',
  'AppSettings.startMinimized': '设置页按宿主元数据读写',
  'AppSettings.twitchChannel': '设置页按宿主元数据读写',
  'AppSettings.twitchEnabled': '设置页按宿主元数据读写',
  'AppSettings.twitchNick': '设置页按宿主元数据读写',
  'AppSettings.twitchOauth': '设置页按宿主元数据读写',
  // r15-prep-stack：云端切片三键——TS 主窗设置页与 TS 悬浮层切片标签都读过它们，两窗 TS 删后只剩宿主（hm-data cloud slices）读
  'AppSettings.bgTimeSlice': '设置页按宿主元数据读写',
  'AppSettings.constructedRank': '设置页按宿主元数据读写',
  'AppSettings.constructedTime': '设置页按宿主元数据读写',
  // ── r15：宿主下沉——TS 主窗删除前由 app.ts / ui/statusRows / appMatches/* 直接读的原始量；hm-ui 改读宿主据此拼好的
  //    整页 VM（状态页 `hm_app::status_page` 的 StatusPageVM、战绩页 `hm_data::matches` 的行 / 摘要视图），
  //    渲染层不再按字段名读。批 5 去 npm 时随 WASM 读点复核：真没人读的改归「待接或删」 ──
  'CardsDbRelatedError.attempts': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CardsDbVM.catchupNextAt': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CardsDbVM.downloadedBytes': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CardsDbVM.gameBuild': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CardsDbVM.latestBuild': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CardsDbVM.relatedError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CardsDbVM.totalBytes': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CatchupVM.bytesDone': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CatchupVM.bytesTotal': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CloudVM.archetypesPatch': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'CloudVM.archetypesStale': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'DiagnosticsExportReply.files': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.arenaRunsTotal': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.autoLaunchError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.cloudStatsFetchedAt': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.cloudStatsStaleAt': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.cloudStatsUpdatedAt': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.httpOverlayTokenReset': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.logIngestIssues': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.logsSilent': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.netHealth': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.obsAuthError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.obsConnected': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.obsForeignRecording': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.obsRemoteBlocked': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.obsSecretIssue': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.pendingMatchWrites': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.processDetectionError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.restoreNotice': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.storeIssues': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.twitchAuthError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.twitchConnected': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.twitchSecretIssue': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsVM.updateCheckError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsWindowVM.foreground': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'HsWindowVM.minimized': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'LoopHealthEntryVM.restarts': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'LoopHealthVM.restarts': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchMulligan.final': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchRecord.bgHeroCardId': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchRecord.oppArchetype': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchReplayVM.bgMode': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchSummaryBg.top2': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchSummaryBgHero.top2': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.arenaChoices': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.arenaDeckFrameStats': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.attached': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.bgDuosRating': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.rankDetail': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'NetHealthVM.cnFallbackError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'NetHealthVM.slow': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'PendingMatchWritesVM.retrying': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'PendingMatchWritesVM.spillError': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'RestoreNoticeVM.attempts': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'RestoreNoticeVM.files': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'StatusHealthVM.firstWarn': '宿主下沉（主窗页 VM 由宿主读它拼）',
  // r15-prep-stack：TS 主窗与 TS 悬浮层都读过、两窗 TS 删后才出表的状态页 / 战绩页原始量（hm_app::status_page 拼）
  'HsVM.arenaDraftMode': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MatchRecord.bgRating': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.accessDenied': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.arenaMiss': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.bgRating': '宿主下沉（主窗页 VM 由宿主读它拼）',
  'MemReaderVM.offsetsSuspect': '宿主下沉（主窗页 VM 由宿主读它拼）',
  // ── 诊断：进诊断包 / 日志，界面不展示 ──
  'HsWindowVM.monitorWork': '诊断',
  'HsWindowVM.dpi': '诊断',
  'MemReaderVM.arenaPackages': '诊断',
  'MemReaderVM.arenaPackagePopup': '诊断',
  'MemReaderVM.bgShop': '诊断',
  'MemReaderVM.bgRaces': '诊断',
  'MemReaderVM.sidecarVersion': '诊断',
  'MemReaderVM.offsetsSchema': '诊断',
  'MemReaderVM.capabilities': '诊断',
  'MemReaderVM.sidecarImpl': '诊断',
  'MemReaderVM.offsetsSource': '诊断',
  'LoopHealthEntryVM.lastTickAt': '诊断',
  // ── r15-del-ovl-ts：宿主下沉——TS 悬浮层（overlay*.ts）删除前直接读的原始量；hm-ui 悬浮层改读宿主据此拼好的面板
  //    VM（AppState.deckPanel / oppPanel / bgPanel / arenaDraft / overlay 等），这些键名不在渲染层源码里出现 ──
  'BgHeroPickVM.top4Pct': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgHeroPickVM.top1Pct': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgHeroVM.tierUps': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgHeroVM.top4Pct': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgHeroVM.top1Pct': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgOfferCandidateVM.giftName': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgVM.seenRaces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgVM.availableRaces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgVM.goldNext': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgVM.bloodGemAtk': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgVM.bloodGemHealth': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'BgVM.isDuo': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'OppArchetypeVM.matchedCount': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'OppArchetypeVM.confidence': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'OppArchetypeVM.historyGames': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'OppArchetypeVM.cloudKey': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'SpellSchoolCountVM.school': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'GameVM.unsupportedMode': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'GameVM.playTimelineTruncated': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MatchBgCombat.availableRaces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MatchOppArchetype.confidence': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'ArenaOfferCard.drawnImpact': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatEntry.mullWr': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatEntry.mullKeepN': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatEntry.mullKeepReliable': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatEntry.wrSliced': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatEntry.mullKeepSliced': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatEntry.mullWrSliced': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'MetaStatSourceEntry.mullWr': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CloudConstructedVM.aggregate': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CloudConstructedVM.matchedCards': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CloudConstructedVM.opponentClass': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'AppSettings.bgMmrSlice': '宿主专用设置键', // 战棋 MMR 切片只有一个合法值（HiddenReason::Fixed），TS 悬浮层删后无渲染层读者
  // ── r15-del-ovl-ts：计数器原始量——TS 悬浮层 overlayHud.ts 的 COUNTER_SPECS 逐键读 CountersVM 自己判；hm-ui 悬浮层改读
  //    宿主 `hm-core counters/badges.rs` 拼好的 AppState.counterBadges（w4-host-badges，O-03），205 个键整表下沉 ──
  'CountersVM.myMinionsDied': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppMinionsDied': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellSchools': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCardsDrawn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myBoardAtk': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppBoardAtk': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCardsPlayedThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCardsPlayedThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCorpses': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCorpses': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCorpsesSpent': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCorpsesSpent': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myExcavate': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppExcavate': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDragonsPlayed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppDragonsPlayed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOverloadOwed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOverloadOwed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOverloadLocked': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOverloadLocked': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySpellsThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellsThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySpellsLastTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellsLastTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElementalsThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElementalsThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElementalsLastTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElementalsLastTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHeroPower': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHeroPower': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myTribes': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppTribes': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myClassPlayed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppClassPlayed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCthunAtk': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCthunHp': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCthunAtk': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCthunHp': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myJade': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppJade': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myGalakrond': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppGalakrond': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCthunPieces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCthunPieces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myPogo': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppPogo': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myWatchPost': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppWatchPost': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myLibram': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppLibram': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myRelic': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppRelic': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myAbyssalCurse': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppAbyssalCurse': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myImbue': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppImbue': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myStarship': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppStarship': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySecrets': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSecrets': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySecretsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSecretsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHoly': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHoly': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHolySynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHolySynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myStarshipPieces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppStarshipPieces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySpellsPlayed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellsPlayed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySpellsPlayedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellsPlayedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCombo': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCombo': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myComboSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppComboSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOtherClass': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOtherClass': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOtherClassSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOtherClassSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myShuffled': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppShuffled': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myShuffledSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppShuffledSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHeroAttacks': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHeroAttacks': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHeroAttacksSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHeroAttacksSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElementalStreak': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElementalStreak': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElementalStreakSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElementalStreakSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myLocationsUsed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppLocationsUsed': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myLocationsUsedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppLocationsUsedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDamageOnTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppDamageOnTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDamageOnTurnSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppDamageOnTurnSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDragonsSummoned': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppDragonsSummoned': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDragonsSummonedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppDragonsSummonedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myPiratesSummoned': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppPiratesSummoned': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myPiratesSummonedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppPiratesSummonedSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myTreants': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppTreants': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myTreantsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppTreantsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myTreantsDead': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppTreantsDead': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myTreantsDeadSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppTreantsDeadSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myEarthenGolems': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppEarthenGolems': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myEarthenGolemsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppEarthenGolemsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myVolatileSkeletons': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppVolatileSkeletons': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myVolatileSkeletonsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppVolatileSkeletonsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElwynnBoars': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElwynnBoars': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElwynnBoarsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElwynnBoarsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myChaoticTendrils': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppChaoticTendrils': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myChaoticTendrilsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppChaoticTendrilsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myNotInDeck': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppNotInDeck': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myNotInDeckSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppNotInDeckSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOverloadGame': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOverloadGame': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOverloadGameSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOverloadGameSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySpellMana': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellMana': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySpellManaSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSpellManaSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myLibramReduction': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppLibramReduction': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myLibramReductionSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppLibramReductionSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDiscovers': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDiscoversSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDragonsInHand': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDragonsInHandSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.ceaselessSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myMinionsDiedThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppMinionsDiedThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCardsDrawnThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCardsDrawnThisTurn': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myOverloadSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppOverloadSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myElementalsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppElementalsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myDragonsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppDragonsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myExcavateSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppExcavateSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCorpsesSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCorpsesSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.mySchoolsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppSchoolsSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCthunSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCthunSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myJadeSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppJadeSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myGalakrondSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppGalakrondSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myCthunShatteredSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppCthunShatteredSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myPogoSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppPogoSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myWatchPostSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppWatchPostSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myLibramSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppLibramSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myRelicSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppRelicSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myAbyssalSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppAbyssalSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myImbueSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppImbueSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myStarshipSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppStarshipSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHerald': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHerald': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myHeraldSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppHeraldSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myKindredRaces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppKindredRaces': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myKindredSchools': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppKindredSchools': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myKindredSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppKindredSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myRafaam': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppRafaam': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.myRafaamSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  'CountersVM.oppRafaamSynergy': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
  // r15-prep-stack：TS 主窗与 TS 悬浮层都读过的调度手牌（宿主 overlay_vm 拼留牌舞台）
  'DeckVM.mulliganHand': '宿主下沉（悬浮层面板 VM 由宿主读它拼）',
};

/** 生成物里全部对象类型的顶层字段：`类型.字段`（`__` 起头的品牌字段只在编译期存在，不算）。 */
function contractFields(): string[] {
  const dir = path.join(REPO_ROOT, 'src', 'shared', 'contract');
  const out: string[] = [];
  for (const file of fs.readdirSync(dir)) {
    if (!file.endsWith('.ts') || file === 'index.ts' || file === 'vectors.ts') continue;
    const src = fs.readFileSync(path.join(dir, file), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    for (const m of src.matchAll(/export type (\w+) = \{([\s\S]*?)\};/g)) {
      let depth = 0;
      let cur = '';
      const parts: string[] = [];
      for (const ch of m[2]!) {
        if ('{[(<'.includes(ch)) depth++;
        else if ('}])>'.includes(ch)) depth--;
        if (ch === ',' && depth === 0) {
          parts.push(cur);
          cur = '';
        } else cur += ch;
      }
      parts.push(cur);
      for (const part of parts) {
        const f = /^\s*(?:readonly\s+)?"?([A-Za-z_]\w*)"?\??\s*:/.exec(part)?.[1];
        if (f && !f.startsWith('__')) out.push(`${m[1]}.${f}`);
      }
    }
  }
  return out;
}

/** 渲染层源码（`src/renderer`、`src/shared`，去掉生成物、测试与只做声明的 `types.d.ts`）里出现过的标识符。 */
function rendererIdentifiers(): Set<string> {
  const ids = new Set<string>();
  const walk = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name !== 'contract') walk(full);
        continue;
      }
      if (!/\.(ts|html)$/.test(ent.name) || ent.name === 'types.d.ts') continue;
      for (const tok of fs.readFileSync(full, 'utf8').match(/[A-Za-z_]\w*/g) ?? []) ids.add(tok);
    }
  };
  walk(path.join(REPO_ROOT, 'src', 'renderer'));
  walk(path.join(REPO_ROOT, 'src', 'shared'));
  return ids;
}

/** hm-ui（`crates/hm-ui/src` 的 .rs，r15 起主窗唯一的渲染层）里出现过的标识符（Rust 字段名是 snake_case）。 */
function hmUiIdentifiers(): Set<string> {
  const ids = new Set<string>();
  const walk = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) walk(full);
      else if (ent.name.endsWith('.rs'))
        for (const tok of fs.readFileSync(full, 'utf8').match(/[A-Za-z_]\w*/g) ?? []) ids.add(tok);
    }
  };
  walk(path.join(REPO_ROOT, 'crates', 'hm-ui', 'src'));
  return ids;
}

/** 契约字段名（camelCase）→ Rust 字段名（serde `rename_all = "camelCase"` 的反向）。 */
const snakeCase = (name: string): string => name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);

test('IR2-D-14：契约里渲染层零读取的字段都有归类（新加的死字段要么接上读点，要么登记理由）', () => {
  const fields = contractFields();
  assert.ok(fields.length > 1000, `只解析出 ${fields.length} 个契约字段，扫描不作数`);
  const ids = rendererIdentifiers();
  assert.ok(ids.has('initOverlayBridge') && ids.has('cardId'), '渲染层（共享 TS）源码扫描失灵');
  const ui = hmUiIdentifiers();
  assert.ok(ui.has('MainState') && ui.has('card_id'), '渲染层（hm-ui）源码扫描失灵');
  const hasReader = (f: string): boolean => {
    const name = f.slice(f.indexOf('.') + 1);
    return ids.has(name) || ui.has(name) || ui.has(snakeCase(name));
  };
  const unread = fields.filter((f) => !hasReader(f));
  const unregistered = unread.filter((f) => !(f in UNREAD_CONTRACT_FIELDS));
  assert.deepEqual(
    unregistered,
    [],
    '这些契约字段渲染层一次都没读：接上读点，或登记进 UNREAD_CONTRACT_FIELDS 并写明归类',
  );
  // 登记项必须是契约里真实存在的字段（字段删了 / 改名了就把登记也删掉）
  const known = new Set(fields);
  const stale = Object.keys(UNREAD_CONTRACT_FIELDS).filter((f) => !known.has(f));
  assert.deepEqual(stale, [], '这些登记项在契约里已不存在');
  // 登记项必须仍是零读取（同一词法口径下渲染层已出现该字段名，登记就过时了——有了读点就删掉）；
  // 「词法撞名」一类例外：它本来就是词法命中而 TS 不读
  const nowRead = Object.entries(UNREAD_CONTRACT_FIELDS)
    .filter(([f, cat]) => cat !== COLLISION && hasReader(f))
    .map(([f]) => f);
  assert.deepEqual(nowRead, [], '这些登记项渲染层已有读者，从 UNREAD_CONTRACT_FIELDS 删掉');
  // 反向：归「词法撞名」的字段名必须确实在渲染层词法命中，否则不再撞名，应改回普通归类
  const notColliding = Object.entries(UNREAD_CONTRACT_FIELDS)
    .filter(([f, cat]) => cat === COLLISION && !hasReader(f))
    .map(([f]) => f);
  assert.deepEqual(notColliding, [], '这些登记项已不再撞名（渲染层零命中），改回普通归类');
  // 验收口径：零读取数 ≤ 已归类数
  assert.ok(unread.length <= Object.keys(UNREAD_CONTRACT_FIELDS).length);
});
