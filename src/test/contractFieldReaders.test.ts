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
  | typeof COLLISION;

/** 渲染层零读取的契约字段 → 归类（`类型.字段`）。有了读点就从这里删掉。 */
const UNREAD_CONTRACT_FIELDS: Readonly<Record<string, Category>> = {
  // ── WASM 批 1（w1-host）：hm-ui 的卡组 / 竞技场 / 主窗壳 / 分享图读这些宿主口径；批 1 不切发布，TS 渲染层照旧自己算 ──
  'DeckRecord.rateTone': 'WASM 页面读（TS 不读）',
  'GameVM.isArena': 'WASM 页面读（TS 不读）',
  'DeckStats.byOppRows': 'WASM 页面读（TS 不读）',
  'ArenaRunRow.displayCount': 'WASM 页面读（TS 不读）',
  'ArenaRunRow.refKlass': 'WASM 页面读（TS 不读）',
  'ArenaRunRow.highWinRank': 'WASM 页面读（TS 不读）',
  'WlBarRowVM.rateTone': 'WASM 页面读（TS 不读）',
  'MatchShareCardVM.bgWinCut': 'WASM 页面读（TS 不读）',
  'MatchSummary.shareCard': 'WASM 页面读（TS 不读）',
  'StatusVM.arenaContext': 'WASM 页面读（TS 不读）',
  // ── WASM 批 2（w2-host-matches）：hm-ui 战绩页读宿主的段位折线 / 月度趋势 / 筛选选项 / 战棋四格 / 单局留牌对比；TS 渲染层照旧本地算 ──
  'MatchSummary.rankSeries': 'WASM 页面读（TS 不读）',
  'MatchSummary.monthTrend': 'WASM 页面读（TS 不读）',
  'MatchSummary.filterOptions': 'WASM 页面读（TS 不读）',
  'MatchSummary.bgOnlyMetrics': 'WASM 页面读（TS 不读）',
  'MatchRankSeriesVM.omitted': 'WASM 页面读（TS 不读）',
  'MatchRatingCurveVM.omitted': 'WASM 页面读（TS 不读）',
  'MatchMonthBarVM.heightPct': 'WASM 页面读（TS 不读）',
  'MatchMonthBarVM.yearMark': 'WASM 页面读（TS 不读）',
  'MatchMulliganViewVM.decisions': 'WASM 页面读（TS 不读）',
  // ── WASM 批 2（w2-host-status）：hm-ui 状态页 / 首启读宿主整页 VM 与 set-ui-mode；TS 渲染层照旧自己判定、自己拼补丁 ──
  'StatusPageVM.footerTip': 'WASM 页面读（TS 不读）',
  'StatusPageVM.restoreToast': 'WASM 页面读（TS 不读）',
  'StatusActionVM.messageKey': 'WASM 页面读（TS 不读）',
  'UiText.sepKey': 'WASM 页面读（TS 不读）',
  'OnboardingVM.allDone': 'WASM 页面读（TS 不读）',
  'OnboardingVM.previewMarkDue': 'WASM 页面读（TS 不读）',
  'OnboardingVM.previewStepValue': 'WASM 页面读（TS 不读）',
  'OnboardingVM.toggles': 'WASM 页面读（TS 不读）',
  'SetUiModeRequest.previewDone': 'WASM 页面读（TS 不读）',
  'SetUiModeReply.snapshotSkipped': 'WASM 页面读（TS 不读）',
  // ── r10-gaps-a：批 2 宿主补缺（hm-ui 战绩页 / 卡组库读宿主口径；TS 渲染层照旧本地算） ──
  'DeckStats.rateTone': 'WASM 页面读（TS 不读）',
  'DeckStats.lowSample': COLLISION,
  'MatchShareCardVM.rateTone': 'WASM 页面读（TS 不读）',
  'MatchShareCardVM.lowSample': COLLISION,
  'BgPlaceHeadlineVM.avgTone': 'WASM 页面读（TS 不读）',
  'MatchBgOnlyMetricsVM.avgTone': 'WASM 页面读（TS 不读）',
  'MatchSummary.barRows': 'WASM 页面读（TS 不读）',
  'MatchSummary.bgStats': 'WASM 页面读（TS 不读）',
  'MulliganGroupStat.winRate': 'WASM 页面读（TS 不读）',
  'MulliganGroupStat.adviceRate': 'WASM 页面读（TS 不读）',
  'MulliganCardStat.keepRate': COLLISION,
  'MulliganCardStat.keptWr': COLLISION,
  'MulliganCardStat.replacedWr': COLLISION,
  'MulliganCardStat.adviceRate': 'WASM 页面读（TS 不读）',
  'ArchiveSummaryReply.rate': COLLISION,
  'ArchiveSummaryReply.nonBgWl': 'WASM 页面读（TS 不读）',
  'ArchiveSummaryReply.monthRows': 'WASM 页面读（TS 不读）',
  'ArchetypeMatrix.thinMin': 'WASM 页面读（TS 不读）',
  'ArchetypeMatrixRow.cellViews': 'WASM 页面读（TS 不读）',
  'ArchetypeMatrixRow.totalView': 'WASM 页面读（TS 不读）',
  // ── w4-host-overlay：hm-ui 悬浮层读宿主阶段机；TS 悬浮层照旧自己判 ──
  'OverlayVM.panels': 'WASM 页面读（TS 不读）',
  'OverlayPanelsVM.arenaStage': 'WASM 页面读（TS 不读）',
  'OverlayPanelsVM.secretCands': 'WASM 页面读（TS 不读）',
  'OverlayPanelsVM.secretsInDeck': 'WASM 页面读（TS 不读）',
  'OverlaySoloVM.deckPhase': 'WASM 页面读（TS 不读）',
  // r10-gaps-a 补登（词法扫描另报的 5 个：战绩矩阵格色阶、战棋英雄 / 桶的前四率与夺冠率）
  'ArchetypeCellVM.rateTone': 'WASM 页面读（TS 不读）',
  'MatchBgHeroRowVM.topRate': 'WASM 页面读（TS 不读）',
  'MatchBgHeroRowVM.top1Rate': 'WASM 页面读（TS 不读）',
  'MatchBgBucketStatsVM.topRate': 'WASM 页面读（TS 不读）',
  'MatchBgBucketStatsVM.top1Rate': 'WASM 页面读（TS 不读）',
  // ── WASM 批 4（w4-host-badges，O-03）：hm-ui 悬浮层按宿主的计数徽章表建徽章；TS 悬浮层照旧读 CountersVM 自己判 ──
  'AppState.counterBadges': 'WASM 页面读（TS 不读）',
  // ── WASM 批 5（w5-host-arena，O-06）：hm-ui 悬浮层按宿主的选秀展示投影（AppState.arenaDraft）建舞台 / 独立竞技场窗列表；TS 悬浮层照旧读 hs.arenaOffer 自己拼 ──
  'ArenaDraftListVM.statsMiss': 'WASM 页面读（TS 不读）',
  // ── WASM 批 4（w4-host-opppanel，O-02）：hm-ui 对手面板 / 奥秘 / 墓地 / 持续物读宿主口径；TS 悬浮层照旧自己算。
  //    其余新字段（known / aged / turnLabel / possibleCount / badges / marks / atkHp / done / AppState.oppPanel 与
  //    OppPanelVM 的大部分字段）按词法口径已有同名标识符，不必登记 ──
  'OppHandCardVM.sourceKind': 'WASM 页面读（TS 不读）',
  'OppArchetypeVM.cloudWr': 'WASM 页面读（TS 不读）',
  'GraveCardVM.poolMarks': 'WASM 页面读（TS 不读）',
  'GraveVM.mineTotal': 'WASM 页面读（TS 不读）',
  'GraveVM.oppTotal': 'WASM 页面读（TS 不读）',
  'EffectVM.atkDurability': 'WASM 页面读（TS 不读）',
  'OppSecretsVM.floatReady': 'WASM 页面读（TS 不读）',
  'OppPanelVM.subTip': 'WASM 页面读（TS 不读）',
  // ── WASM 批 4（w4-host-stage，O-04 / O-07d / O-07g）：hm-ui 留牌舞台 / 对手手牌标记 / 主播遮罩读宿主；TS 悬浮层照旧自己算 ──
  'MulliganStageCardVM.keepText': 'WASM 页面读（TS 不读）',
  'MulliganStageCardVM.wrText': 'WASM 页面读（TS 不读）',
  'OverlayVM.handMarkers': 'WASM 页面读（TS 不读）',
  'GameVM.streamerMaskUntil': 'WASM 页面读（TS 不读）',
  // ── WASM 批 4（w4-host-deckpanel，O-01）：hm-ui 卡组面板读宿主的逐行概率 / 胜率行 / 标签；TS 悬浮层照旧自己算 ──
  'CardVM.drawOdds': 'WASM 页面读（TS 不读）',
  'DeckVM.oddsColumn': 'WASM 页面读（TS 不读）',
  'DeckVM.metaNotes': 'WASM 页面读（TS 不读）',
  'MetaNotesVM.cloudUnsliced': 'WASM 页面读（TS 不读）',
  'DeckKnownCardVM.sourceText': 'WASM 页面读（TS 不读）',
  'DeckKnownCardVM.positionText': 'WASM 页面读（TS 不读）',
  'OwnHandCardVM.sourceKind': 'WASM 页面读（TS 不读）',
  'OppGuessCardVM.probPct': 'WASM 页面读（TS 不读）',
  'SessionPillRowVM.labelTemplate': 'WASM 页面读（TS 不读）',
  // ── WASM 批 5（w5-host-bg，O-05）：hm-ui 战棋面板读宿主 bgPanel 与 bg-pin；TS 悬浮层照旧自己算、本局置顶仍在模块内存 ──
  'BgHpCurveVM.minePoints': 'WASM 页面读（TS 不读）',
  'BgHpCurveVM.oppPoints': 'WASM 页面读（TS 不读）',
  'BgHpCurveVM.mineLegend': 'WASM 页面读（TS 不读）',
  'BgHpCurveVM.oppLegend': 'WASM 页面读（TS 不读）',
  'BgOfferRowVM.mineLow': 'WASM 页面读（TS 不读）',
  'BgHeroTierVM.lastUpRound': 'WASM 页面读（TS 不读）',
  'BgHeroRowVM.hpText': 'WASM 页面读（TS 不读）',
  'BgLastCombatVM.columns': 'WASM 页面读（TS 不读）',
  'BgPoolPanelVM.pinnedMinions': 'WASM 页面读（TS 不读）',
  'BgPinRequest.op': 'WASM 页面读（TS 不读）',
  // r13-host-p3 ②：今日战棋一行的「键 + 值」与卡组面板「今日」胶囊统一形状（labelTemplate），TS 悬浮层照旧自己裁剪
  'BgSessionMetricVM.labelTemplate': 'WASM 页面读（TS 不读）',
  // ── r14-host-gaps（WASM 批 4 / 批 5 悬浮层换读法）：hm-ui 悬浮层读宿主新补字段；出货 TS 悬浮层照旧自己算 ──
  'DeckVM.libDeckId': 'WASM 页面读（TS 不读）',
  'OppVM.oddsColumn': 'WASM 页面读（TS 不读）',
  'OppPanelVM.ingestAlerts': 'WASM 页面读（TS 不读）',
  'OppPanelVM.guessTip': 'WASM 页面读（TS 不读）',
  'DeckPanelVM.turnNo': 'WASM 页面读（TS 不读）',
  // ── WASM 批 3（w3-host-schema，M-08）：hm-ui 设置页读宿主元数据 get-settings-ui-schema；TS 渲染层照旧读 settingsMeta.SETTING_ROWS ──
  'SettingControl.thumbId': 'WASM 页面读（TS 不读）',
  'SettingControl.levels': 'WASM 页面读（TS 不读）',
  'SettingRowSchema.normalLabelKey': 'WASM 页面读（TS 不读）',
  'SettingRowSchema.normalWhen': 'WASM 页面读（TS 不读）',
  'SettingDepRule.equals': 'WASM 页面读（TS 不读）',
  'SettingsUiSchema.depRules': 'WASM 页面读（TS 不读）',
  'SettingsUiSchema.normalOrder': 'WASM 页面读（TS 不读）',
  // r14-p3-settings：hm-ui 通用行原先按行 id / 键名写死的四处改由宿主表给（现场填字槽的文案、「检查更新」可用条件、
  // 「没配更新源」说明的显隐、底图模糊的 px 单位）；TS 渲染层照旧在 renderSettings / PX_RANGE_KEYS 里写死
  'SettingRowSchema.hintText': 'WASM 页面读（TS 不读）',
  'SettingRowSchema.enabledWhen': 'WASM 页面读（TS 不读）',
  'SettingRowSchema.hintHiddenWhen': 'WASM 页面读（TS 不读）',
  'SettingRowSchema.labelText': COLLISION, // appMatches/charts.ts 的局部变量
  'SettingControl.unit': COLLISION, // appSettings.ts 过滤单元的局部变量
  'SettingSlotText.key': COLLISION,
  'SettingSlotText.fallback': COLLISION,
  // ── 待接：界面少一条应有的提示（IR2-D-14 点名，归 UI / 悬浮层包） ──
  'MetaStatEntry.mullWrN': '待接：界面缺提示', // 调度留牌胜率不给样本量
  'MetaStatEntry.mullWrReliable': '待接：界面缺提示', // 调度留牌胜率不标「样本少」
  'MatchReplayVM.turnsCapped': '待接：界面缺提示', // 回放超 240 回合截断不提示
  'ArenaOfferVM.classWr': '待接或删', // 选秀三选一的职业胜率基线
  'NetHealthVM.slowSince': '待接或删', // 网络变慢的起始时刻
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
  'MatchOppArchetype.cloudId': '宿主自用', // 原型回填 / 云端对照
  'ArenaOfferCard.packageOf': '宿主自用',
  'ArenaOfferCard.wrLowerBound': '宿主自用', // 排序依据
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
  'ArenaRefCard.wrLowerBound': '宿主自用', // 参考榜按它排序
  'BgOfferCandidateVM.statId': '宿主自用',
  'DeckStats.listKey': '宿主自用', // 统计缓存键
  'ArchetypeRefreshReport.generatedAt': '宿主自用',
  // WASM 批 0 ①（w0-typed-a）：restore-data 回包的「即将重启」恒 true，宿主据此排定自动重启，渲染层只看 ok / restored
  'RestoreDataReply.restarting': '宿主自用',
  'ArchetypeDiffReport.missingLocally': '宿主自用', // 候选新增另有 additions / skipped 两栏
  'MissingLocal.cloudId': '宿主自用',
  'DraftAddition.cloudId': '宿主自用',
  'DraftAddition.droppedOverlap': '宿主自用',
  'DraftAdditionCard.perGame': '宿主自用',
  'DraftSkipped.cloudId': '宿主自用',
  // w0-typed-b（WASM 批 0 ①）：shared/skin.ts 手写的预设摘要接口改为契约生成物后，`createdAt` 这个词在渲染层
  // 源码里一次都不出现了——此前是那份手写声明让词法口径把两处都算成「有读者」
  'UserSkinPreset.createdAt': '宿主自用', // 建槽时刻只进 skins/index.json；画廊签名只用 updatedAt
  'SavedDeck.createdAt': '宿主自用', // 建库时刻只存盘；卡组库界面不显示、不按它排序
  // ── 宿主专用设置键：窗口几何 / 迁移水位，只由宿主读写 ──
  'AppSettings.extraWinDeckBounds': '宿主专用设置键',
  'AppSettings.extraWinOppBounds': '宿主专用设置键',
  'AppSettings.extraWinBgBounds': '宿主专用设置键',
  'AppSettings.extraWinArenaBounds': '宿主专用设置键',
  'AppSettings.settingsVersion': '宿主专用设置键',
  // r14-ovl-trial：悬浮层引擎试用开关，宿主建悬浮层 / 面板窗时读（windows.rs），设置页不露出、只能改配置文件
  'AppSettings.overlayEngine': '宿主专用设置键',
  'AppSettings.mainWinBounds': '宿主专用设置键',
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
  // ── r15 外部审阅 U6：twitch-auth（Device Code 授权）只有 hm-ui 设置页调；TS 主窗只在回退包里、照旧手工粘贴令牌 ──
  'TwitchAuthReply.userCode': 'WASM 页面读（TS 不读）',
  'TwitchAuthReply.verificationUri': 'WASM 页面读（TS 不读）',
  'TwitchAuthReply.expiresIn': 'WASM 页面读（TS 不读）',
  'TwitchAuthReply.autoRefresh': 'WASM 页面读（TS 不读）',
  // ── r15b C8（用户 10-10 裁定）：「对局没存上」提示只在 hm-ui 主窗（toast）与宿主（状态页文案 / 系统通知）；TS 主窗随 r15b 删 ──
  'HsVM.lostMatches': 'WASM 页面读（TS 不读）',
  'LostMatchesVM.lastAt': '诊断',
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

test('IR2-D-14：契约里渲染层零读取的字段都有归类（新加的死字段要么接上读点，要么登记理由）', () => {
  const fields = contractFields();
  assert.ok(fields.length > 1000, `只解析出 ${fields.length} 个契约字段，扫描不作数`);
  const ids = rendererIdentifiers();
  assert.ok(ids.has('renderArena') && ids.has('cardId'), '渲染层源码扫描失灵');
  const unread = fields.filter((f) => !ids.has(f.slice(f.indexOf('.') + 1)));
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
    .filter(([f, cat]) => cat !== COLLISION && ids.has(f.slice(f.indexOf('.') + 1)))
    .map(([f]) => f);
  assert.deepEqual(nowRead, [], '这些登记项渲染层已有读者，从 UNREAD_CONTRACT_FIELDS 删掉');
  // 反向：归「词法撞名」的字段名必须确实在渲染层词法命中，否则不再撞名，应改回普通归类
  const notColliding = Object.entries(UNREAD_CONTRACT_FIELDS)
    .filter(([f, cat]) => cat === COLLISION && !ids.has(f.slice(f.indexOf('.') + 1)))
    .map(([f]) => f);
  assert.deepEqual(notColliding, [], '这些登记项已不再撞名（渲染层零命中），改回普通归类');
  // 验收口径：零读取数 ≤ 已归类数
  assert.ok(unread.length <= Object.keys(UNREAD_CONTRACT_FIELDS).length);
});
