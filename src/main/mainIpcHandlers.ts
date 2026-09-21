/**
 * IPC 通道登记：业务 handler 从 main.ts 抽出，ACL 仍走 mainIpc.handleIpc/onIpc。
 */
import { app, clipboard, dialog, nativeImage, shell } from 'electron';
import { randomBytes } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type {
  BrowserWindow,
  MessageBoxOptions,
  MessageBoxReturnValue,
  OpenDialogOptions,
  OpenDialogReturnValue,
  SaveDialogOptions,
  SaveDialogReturnValue,
  WebContents,
} from 'electron';
import type { AppContext, AppStateWire } from './mainContext';
import type { AppState } from './types';
import type { ArenaOfferVM, ArenaStatBundle } from './arenaPickScore';
import type { ArenaCardCloudStat } from './cloudStats';
import { handleIpc, ipcSenderRole, onIpc } from './mainIpc';
import { CardsDb, cardDetailsDynamic, cardDetailsPayload } from './cards';
import { analyzeDeck } from './deckAnalysis';
import { deckHeroClassFromDbf, deckLibDisplayName } from './deckLibrary';
import {
  decodeDeckstring,
  encodeDeckstring,
  extractDeckstring,
  heroDbfForClass,
  playedToDeckCards,
  preferredDeckstring,
} from './deckstring';
import { ensureHsLogConfig } from './mainBoot/bootEnv';
import { normalizeLang } from './i18n';
import { redactSettings } from './settingsSchema';
import {
  LOG_DIR_NAME,
  diagnosticsCanceled,
  diagnosticsDirName,
  diagnosticsEnvironmentText,
  diagnosticsFailed,
  diagnosticsOk,
  redactLogText,
} from './logFile';
import { retryPendingArenaDecksFor } from './arenaDeckSync';
import { arenaRunsNewestFirst, type SetRunModeResult } from './arenaStore';
import { arenaCurrentOffer } from './arenaPickScore';
import { arenaRunsView } from './arenaRuns';
import { arenaRunsInSeason } from '../shared/arena.js';
import {
  afterMatchesCleared,
  attachClearDiagnostics,
  runClearMatches,
  runClearMatchesAfterFlush,
} from './matchesClear';
import {
  officialPremiumImageShouldFetch,
  officialImages,
  resolveOfficialPremiumImage,
} from './officialCards';
import {
  restrictSettingsPatchToOverlayKeys,
  sanitizeSettingsPatch,
  settingsPatchEmpty,
  settingsPatchHasAny,
  settingsPatchHasKey,
  settingsPatchHotkeyChanged,
  settingsPatchIsGeometryOnly,
  settingsPatchShouldScheduleUpdates,
  settingsPatchStreamerFlush,
  SETTINGS_OBS_SYNC_KEYS,
  SETTINGS_TWITCH_SYNC_KEYS,
  SETTINGS_HTTP_OVERLAY_SYNC_KEYS,
  SETTINGS_CLOUD_SYNC_KEYS,
  SETTINGS_HOTKEY_KEYS,
  SETTINGS_PROXY_SYNC_KEYS,
  SETTINGS_TRAY_MENU_KEYS,
} from './settingsSchema';
import {
  parseArenaModePayload,
  parseCardId,
  parseDeckLibSave,
  parseDeckLibUpdate,
  parseDeckText,
  parseMatchFilter,
  parseMatchKey,
  parseMatchNotePayload,
  parseIncludeArchived,
  parseCsvExportOpts,
  parseReplayExportOpts,
  parseMatchPageQuery,
  parseOverlayIgnore,
  parsePremium,
  parseShareImageDataUrl,
  parseEncodeDeck,
  parseCardSearch,
  parseHeroClass,
  parseDeckStatsQuery,
  sharePngSaveDialogOpts,
  matchesCsvSaveDialogOpts,
  saveDialogFilePath,
  openDialogDir,
  CARD_DETAILS_FETCH_MAX,
  CARD_DETAILS_FETCH_WINDOW_MS,
  RateLimiter,
  ipcCaughtError,
  ipcOk,
  ipcOkApplied,
  ipcErr,
  ipcImportResult,
  ipcCanceled,
  ipcSavedPath,
  ipcBadData,
  ipcOkFlag,
  ipcOkOrNotFound,
  ipcOpenDirResult,
  ipcBadCode,
  ipcNoDeck,
  ipcInvalid,
  ipcNotFound,
  ipcUnavailable,
  ipcWrite,
  ipcPayloadParsed,
  ipcNonEmpty,
  ipcHasDeckCode,
  shareImageRejectReason,
  ipcSenderIsMain,
  parseFocusMainTarget,
  parseOverlayNotice,
  parseSkinExportPayload,
  parseUserSkinId,
  parseUserSkinRenamePayload,
  parseUserSkinSavePayload,
} from './ipcSchema';
import {
  encodeHttpOverlayTokenForDisk,
  httpOverlayCanRotate,
  httpOverlayRotateOk,
  httpOverlayTokenFileBody,
  httpOverlayUrlIfReady,
} from './httpOverlay';
import {
  applyOverlayIgnore,
  mainWin,
  seedOverlayIgnoring,
  syncExtraWindows,
  updateOverlayVisibility,
} from './mainWindows';
import { showMainWindow } from './mainShell';
import {
  SKIN_IMAGE_EXTS,
  checkSkinImage,
  cleanupSkinCurrentExcept,
  isSkinImportName,
  skinBgUniqueDest,
  skinCurrentDir,
  skinExportFileName,
  toFileUrl,
  deleteUserSkinPreset,
  listUserSkinPresets,
  readUserSkinPreset,
  renameUserSkinPreset,
  saveUserSkinPreset,
} from './skinFiles';
import {
  BACKUP_USER_DATA_FILES,
  BACKUP_USER_DATA_TREES,
  backupCopyUserDataFiles,
  backupCopyUserDataTree,
  backupDestDir,
  backupDirStamp,
  backupFileDigest,
  backupIpcFailed,
  backupIpcOk,
  backupJoin,
  backupManifestJson,
  backupOpenDialogOpts,
  backupRestoreStartDir,
  backupsDir,
  restoreCanceled,
  restoreConfirmDialogOpts,
  restoreConfirmed,
  restoreFailed,
  restoreNotFound,
  restoreOk,
  restoreUserDataFiles,
  backupStagingDir,
  relatedCardsJsonPaths,
  writeFileAtomic,
} from './fsSafe';
import { matchRecordKey, matchesFilter, matchesToCsv } from './stats';
import { matchPageFilterOf, matchPagePayload } from './matchRecord';
import { exportMatchRecords, visibleMatchRecords } from './streamerMode';
import { hsLogsDirKnown, resolveHsLogsDir } from './hsPath';
import { parseSimBattlePayload } from './bgSimSanitize';
import { simulateBattleProRaced } from './bgSimPro';
import { runBgManualSim } from './bgManualSim';
import {
  hasActiveTimer,
  instancePresent,
  nativeDialogParent,
  overlayIgnoringForceRefreshSeed,
  settingEnabled,
  windowIsOpen,
} from './overlayPolicy';

export interface MainIpcHost {
  ctx: AppContext;
  smoke: boolean;
  /** 完整快照（含 i18n 字典），供 get-state；广播帧走 buildState */
  buildFullState(): AppState;
  buildState(): AppStateWire;
  broadcast(): void;
  flushState(state: AppStateWire): void;
  /** 记录某窗口已拿到当前语言的字典（get-state 内联下发时调用） */
  noteI18nPushed(contents: WebContents, lang: string): void;
  noteSmokeRendererReady(contents: WebContents): void;
  destroyTray(): void;
  createTray(): void;
  registerOverlayHotkey(): void;
  syncTray(): void;
  /** 托盘菜单勾选态（悬浮层 / 锁定穿透）随设置刷新 */
  syncTrayMenu(): void;
  applyAutoLaunch(): void;
  syncClipboardWatch(): void;
  scheduleUpdateCheck(): void;
  syncObsClient(): void;
  syncTwitchBot(): void;
  syncHttpOverlay(): void;
  syncCloudStats(): void;
  /** 代理设置变更后重配 session（M4） */
  applyProxySettings(): Promise<void>;
  syncMemoryReader(): void;
  bundledDataFiles(fileName: string): string[];
  streamerMaskLabels(): {
    opponent: string;
    opponentN: (n: number) => string;
    myName?: string;
  };
  arenaStatMaps(): {
    normal: ArenaStatBundle<ArenaCardCloudStat>;
    underground: ArenaStatBundle<ArenaCardCloudStat>;
  };
  buildArenaOffer(): ArenaOfferVM | undefined;
  resolveHsDir(): string;
  encryptSecretForDisk(value: string): string | undefined;
}

/**
 * 通道登记入口（M-17）：按所有权拆成若干注册函数，每个函数只碰自己那组 ctx 字段。
 * 竞技场（registerArenaIpc）与战棋模拟（registerBgIpc）的 handler 分别由竞技场 / 战棋模块维护。
 */
/**
 * 「有主窗就当父窗、没有就不传」——此前在 8 个 handler 里各写了一遍同样的三元。
 * 模态父窗只关系到对话框是否随主窗置中/置顶，收成一处即可（审阅 §1.3 重复项）。
 */
/** get-card-details 的外联限流器（进程级，跨窗口共用一个预算） */
const cardDetailsFetchLimiter = new RateLimiter(
  CARD_DETAILS_FETCH_WINDOW_MS,
  CARD_DETAILS_FETCH_MAX,
);

function dialogParent(): BrowserWindow | undefined {
  return nativeDialogParent(mainWin);
}

function showOpenDialogOnMain(opts: OpenDialogOptions): Promise<OpenDialogReturnValue> {
  const parent = dialogParent();
  return parent ? dialog.showOpenDialog(parent, opts) : dialog.showOpenDialog(opts);
}

function showSaveDialogOnMain(opts: SaveDialogOptions): Promise<SaveDialogReturnValue> {
  const parent = dialogParent();
  return parent ? dialog.showSaveDialog(parent, opts) : dialog.showSaveDialog(opts);
}

function showMessageBoxOnMain(opts: MessageBoxOptions): Promise<MessageBoxReturnValue> {
  const parent = dialogParent();
  return parent ? dialog.showMessageBox(parent, opts) : dialog.showMessageBox(opts);
}

export function registerAppIpc(host: MainIpcHost): void {
  registerCoreIpc(host);
  registerDeckIpc(host);
  registerMatchIpc(host);
  registerArenaIpc(host);
  registerCardIpc(host);
  registerShellIpc(host);
  registerBgIpc(host);
  registerExportIpc(host);
  registerSkinIpc(host);
  registerOverlayBridgeIpc(host);
}

/** 状态快照 / 就绪信号 / 语言 / 设置补丁（写：settings、i18n、托盘、悬浮层可见性） */
function registerCoreIpc(host: MainIpcHost): void {
  handleIpc('get-state', (e) => {
    const state = host.buildFullState();
    host.noteI18nPushed(e.sender, state.lang);
    return state;
  });
  // 渲染层就绪：只有 --smoke 消费（判定页面能跑起来）；常规运行下 did-finish-load 已补发快照
  onIpc('renderer-ready', (event) => {
    if (host.smoke) host.noteSmokeRendererReady(event.sender);
  });

  handleIpc('set-lang', (_e, lang: unknown) => {
    // 白名单归一化：非法值回退默认语言，不抛异常、不拼路径
    const safe = normalizeLang(lang);
    try {
      host.ctx.settings.set({ lang: safe });
    } catch (error) {
      // settings 读失败会话 / 加密不可用时 set 会抛：不能让渲染层拿到未处理拒绝（M-07）
      console.warn('[settings] set-lang failed', error);
      return ipcWrite();
    }
    return ipcOkApplied(
      runSettingsSideEffects([['applyLanguage', () => applyLanguage(host, safe)]]),
    );
  });

  handleIpc('set-setting', (e, rawPatch: Record<string, unknown>) => {
    // P1-7 纵深：preload-overlay.ts 已过滤一次，但主进程不信任 preload——非主窗角色
    // （overlay / extra）只允许写 overlayPos* / overlaySize*，其余键（含密钥/集成开关）丢弃。
    const scopedPatch = ipcSenderIsMain(ipcSenderRole(e))
      ? rawPatch
      : restrictSettingsPatchToOverlayKeys(rawPatch);
    const patch = sanitizeSettingsPatch(scopedPatch);
    if (settingsPatchEmpty(patch)) return ipcInvalid();
    const prevHotkey = host.ctx.settings.all.hotkeyToggleOverlay;
    // P2-33 第一段：只有「设置本身没写成」才回 ipcWrite（渲染层据此闪「保存失败」）。
    // settings.set 在 save() 抛错时已回滚内存并 rethrow，所以这一段的异常确实等于没落盘。
    try {
      // A02：含 lang 的补丁也只落盘一次。语言副作用（字典/托盘/卡库）进隔离执行器，
      // 不得先 set({lang}) 再 set(rest)，否则第二次失败会留下半份设置却回 ipcWrite。
      // M6：纯几何补丁（面板拖动 / 缩放）走合并写，不在拖动路径上同步写盘 + fsync
      if (settingsPatchIsGeometryOnly(patch)) host.ctx.settings.setDeferred(patch);
      else host.ctx.settings.set(patch);
    } catch (error) {
      console.warn('[settings] save failed', error);
      return ipcWrite();
    }
    // P2-33 第二段：设置已落盘，后续副作用逐个隔离（见 runSettingsSideEffects）。
    const steps: SettingsSideEffect[] = [];
    if (settingsPatchHasKey(patch, 'lang')) {
      const safe = normalizeLang(patch.lang);
      steps.push(['applyLanguage', () => applyLanguage(host, safe)]);
    }
    if (settingsPatchHasKey(patch, 'clickThroughLocked')) {
      steps.push([
        'clickThroughLocked',
        () => {
          seedOverlayIgnoring(
            overlayIgnoringForceRefreshSeed(settingEnabled(patch.clickThroughLocked)),
          );
          applyOverlayIgnore(true);
        },
      ]);
    }
    if (
      settingsPatchHotkeyChanged(patch, prevHotkey) ||
      settingsPatchHasAny(patch, SETTINGS_HOTKEY_KEYS)
    ) {
      steps.push(['registerOverlayHotkey', () => host.registerOverlayHotkey()]);
    }
    if (settingsPatchHasAny(patch, SETTINGS_TRAY_MENU_KEYS)) {
      steps.push(['syncTrayMenu', () => host.syncTrayMenu()]);
    }
    if (settingsPatchHasKey(patch, 'minimizeToTray'))
      steps.push(['syncTray', () => host.syncTray()]);
    if (settingsPatchHasKey(patch, 'autoLaunch')) {
      steps.push(['applyAutoLaunch', () => host.applyAutoLaunch()]);
    }
    if (settingsPatchHasKey(patch, 'clipboardWatch')) {
      steps.push(['syncClipboardWatch', () => host.syncClipboardWatch()]);
    }
    if (settingsPatchShouldScheduleUpdates(patch)) {
      steps.push(['scheduleUpdateCheck', () => host.scheduleUpdateCheck()]);
    }
    if (settingsPatchHasKey(patch, 'extraWindows')) {
      steps.push(['syncExtraWindows', () => syncExtraWindows()]);
    }
    if (settingsPatchHasAny(patch, SETTINGS_OBS_SYNC_KEYS)) {
      steps.push(['syncObsClient', () => host.syncObsClient()]);
    }
    if (settingsPatchHasAny(patch, SETTINGS_TWITCH_SYNC_KEYS)) {
      steps.push(['syncTwitchBot', () => host.syncTwitchBot()]);
    }
    if (settingsPatchHasAny(patch, SETTINGS_HTTP_OVERLAY_SYNC_KEYS)) {
      steps.push(['syncHttpOverlay', () => host.syncHttpOverlay()]);
    }
    if (settingsPatchHasAny(patch, SETTINGS_PROXY_SYNC_KEYS)) {
      steps.push(['applyProxySettings', () => void host.applyProxySettings()]);
    }
    if (settingsPatchHasAny(patch, SETTINGS_CLOUD_SYNC_KEYS)) {
      steps.push(['syncCloudStats', () => host.syncCloudStats()]);
    }
    if (settingsPatchHasKey(patch, 'metaDemoMode')) {
      // D5：演示模式即时生效，不必重启；样本已解析在内存里，只是可见视图重建
      steps.push([
        'syncMetaDemoMode',
        () => {
          if (host.ctx.metaStats.setDemoMode(host.ctx.settings.all.metaDemoMode)) {
            host.ctx.metaStatsRevision++;
          }
        },
      ]);
    }
    if (settingsPatchHasKey(patch, 'memoryReaderEnabled')) {
      steps.push(['syncMemoryReader', () => host.syncMemoryReader()]);
    }
    if (settingsPatchStreamerFlush(patch)) {
      // 隐私边界不走 80ms 合并：同步向 overlay/独立窗口推送已脱敏快照。
      steps.push([
        'streamerFlush',
        () => {
          if (hasActiveTimer(host.ctx.broadcastTimer)) {
            clearTimeout(host.ctx.broadcastTimer);
            host.ctx.broadcastTimer = null;
          }
          host.flushState(host.buildState());
          updateOverlayVisibility();
        },
      ]);
    } else {
      steps.push(['broadcast', () => host.broadcast()]);
    }
    return ipcOkApplied(runSettingsSideEffects(steps));
  });
}

/** set-setting 的单个副作用步骤：[诊断名, 执行体] */
type SettingsSideEffect = readonly [name: string, run: () => void];

/**
 * P2-33：设置副作用的隔离执行器。
 *
 * settings.set 成功后设置**已经落盘**，此后任何副作用抛错都不等于「保存失败」：
 * 原实现把 settings.set 与其后十来个 sync 放在同一个 try 里，syncExtraWindows
 * （内部 new BrowserWindow）或 syncTray 抛错时既向渲染层回 ipcWrite（界面闪「保存失败」，
 * 与实际落盘矛盾），又整体跳过排在后面的 obs / twitch / httpOverlay / cloud / memoryReader
 * 同步——多键补丁下集成会一直停在旧配置直到重启。
 *
 * 这里逐个执行、逐个兜底：单步失败只 console.warn 并继续后续步骤。返回失败的步骤名。
 */
export function runSettingsSideEffects(steps: readonly SettingsSideEffect[]): string[] {
  const failed: string[] = [];
  for (const [name, run] of steps) {
    try {
      run();
    } catch (error) {
      failed.push(name);
      console.warn(`[settings] side effect failed: ${name}`, error);
    }
  }
  return failed;
}

/**
 * 语言切换的副作用（set-lang 与 set-setting{lang} 共用）：重载字典 →
 * 重建托盘文案 → 广播 → 后台切卡库语言。
 * 持久化由调用方一次性 settings.set 完成，这里不再写盘（A02）。
 */
function applyLanguage(host: MainIpcHost, safe: ReturnType<typeof normalizeLang>): void {
  host.ctx.i18n.load(safe);
  if (instancePresent(host.ctx.tray)) {
    host.destroyTray();
    host.createTray();
  }
  host.broadcast();
  host.ctx.cardsDb
    .load(CardsDb.localeOf(safe))
    .then(() => {
      if (retryPendingArenaDecksFor(host.ctx)) host.ctx.arenaRevision++;
      host.broadcast();
    })
    .catch((err: unknown) => {
      console.warn('[cards] load after lang switch failed', err);
    });
}

/** 我方 / 对手卡组导入与卡组库 CRUD（写：tracker 手动卡组、deckLib） */
function registerDeckIpc(host: MainIpcHost): void {
  handleIpc('import-deck', (_e, text: unknown) => {
    const err = host.ctx.tracker.importDeck(parseDeckText(text));
    return ipcImportResult(err);
  });

  handleIpc('clear-deck', () => {
    host.ctx.tracker.clearManualDeck();
  });

  handleIpc('import-opp-deck', (_e, text: unknown) => {
    const err = host.ctx.tracker.importOpponentDeck(parseDeckText(text));
    return ipcImportResult(err);
  });

  handleIpc('clear-opp-deck', () => {
    host.ctx.tracker.clearOpponentDeck();
  });

  handleIpc('deck-lib-list', () => host.ctx.deckLib.list());

  /** 卡组分析：解码卡组码后计算曲线/类型/尘/符文；失败返回 null */
  handleIpc('analyze-deck', (_e, code: unknown) => {
    try {
      const raw = parseDeckText(code);
      const extracted = preferredDeckstring(raw);
      if (!ipcNonEmpty(extracted)) return null;
      const def = decodeDeckstring(extracted);
      return analyzeDeck(def, host.ctx.cardsDb);
    } catch {
      return null;
    }
  });

  handleIpc('deck-lib-save', (_e, payload: unknown) => {
    try {
      const parsed = parseDeckLibSave(payload);
      if (!ipcPayloadParsed(parsed)) return ipcBadCode();
      const code = extractDeckstring(parsed.code);
      if (!ipcNonEmpty(code)) return ipcBadCode();
      const def = decodeDeckstring(code);
      const hero = def.heroes[0];
      const klass = deckHeroClassFromDbf(hero, (dbf) => host.ctx.cardsDb.getByDbf(dbf));
      host.ctx.deckLib.save({
        name: deckLibDisplayName(parsed.name, new Date().toLocaleString()),
        code,
        klass,
        tags: parsed.tags,
        notes: parsed.notes,
      });
      return ipcOk();
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('deck-lib-update', (_e, payload: unknown) => {
    try {
      const parsed = parseDeckLibUpdate(payload);
      if (!ipcPayloadParsed(parsed)) return ipcNotFound();
      const updated = host.ctx.deckLib.update(parsed.id, parsed.patch);
      return ipcOkOrNotFound(updated);
    } catch (err) {
      // 读失败拒写的 deck-library-load-failed 必须原样回传，不能吞成泛化 write
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('deck-lib-delete', (_e, id: unknown) => {
    try {
      return ipcOkFlag(host.ctx.deckLib.remove(parseCardId(id)));
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('deck-lib-save-current', () => {
    try {
      const deck = host.ctx.tracker.deckVM();
      if (!ipcHasDeckCode(deck)) return ipcNoDeck();
      const code = preferredDeckstring(deck.code);
      let klass = host.ctx.tracker.gameVM().myClass;
      if (!ipcNonEmpty(klass)) {
        try {
          const hero = decodeDeckstring(code).heroes[0];
          klass = deckHeroClassFromDbf(hero, (dbf) => host.ctx.cardsDb.getByDbf(dbf));
        } catch {
          /* 解码失败时仍保存卡组，仅职业为空 */
        }
      }
      host.ctx.deckLib.save({
        name: deckLibDisplayName(deck.name, new Date().toLocaleString()),
        code,
        klass,
      });
      return ipcOk();
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('encode-deck', (_e, raw: unknown) => {
    const def = parseEncodeDeck(raw);
    if (!def) return ipcBadData();
    try {
      return { ...ipcOk(), code: encodeDeckstring(def) };
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('decode-deck', (_e, raw: unknown) => {
    // 允许粘贴整段分享文本：extractDeckstring 先把卡组码抠出来，再解码
    const code = extractDeckstring(parseDeckText(raw));
    if (!code) return ipcBadData();
    let def;
    try {
      def = decodeDeckstring(code);
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
    // 卡牌明细在这里解析：渲染层只有 dbfId，没有按 dbfId 反查卡库的通道，
    // 让它为一份 30 张的卡组再发 30 次 IPC 不合算。卡库没就绪时 card 为空，
    // 渲染层照常按 dbfId 建草稿行（只是显示不出名字与费用）。
    const cards = def.cards.map(([dbfId, count]) => {
      const card = host.ctx.cardsDb.getByDbf(dbfId);
      return {
        dbfId,
        count,
        cardId: card?.id ?? '',
        name: card?.name ?? '',
        cost: card?.cost ?? 0,
        ...(card?.rarity ? { rarity: card.rarity } : {}),
        ...(card?.cardClass ? { cardClass: card.cardClass } : {}),
      };
    });
    return {
      ...ipcOk(),
      format: def.format,
      heroes: def.heroes,
      heroClass: deckHeroClassFromDbf(def.heroes[0], (id) => host.ctx.cardsDb.getByDbf(id)),
      cards,
      sideboards: def.sideboards ?? [],
    };
  });

  handleIpc('import-opp-from-match', (_e, raw: unknown) => {
    const key = parseMatchKey(raw);
    const rec = host.ctx.matches.list().find((m) => matchRecordKey(m) === key);
    if (!rec?.oppPlayed?.length) return ipcNotFound();
    const hero = heroDbfForClass(rec.oppClass, (id) => host.ctx.cardsDb.get(id));
    if (!hero) return ipcBadCode();
    const cards = playedToDeckCards(rec.oppPlayed, (id) => host.ctx.cardsDb.get(id));
    if (!cards.length) return ipcNoDeck();
    try {
      const code = encodeDeckstring({ format: 2, heroes: [hero], cards, sideboards: [] });
      const err = host.ctx.tracker.importOpponentDeck(code);
      return ipcImportResult(err);
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });
}

/** 战绩分页 / 汇总 / 备注（读 matches；主播模式出口脱敏） */
function registerMatchIpc(host: MainIpcHost): void {
  handleIpc('get-match-page', (_e, raw?: unknown) => {
    const query = parseMatchPageQuery(raw);
    const page = host.ctx.matches.page(
      query.offset,
      query.limit,
      matchPageFilterOf(query),
      query.before || undefined,
      { includeArchived: parseIncludeArchived(raw) },
    );
    const visibleRecords = visibleMatchRecords(
      page.records,
      host.ctx.settings.all.streamerMode,
      host.streamerMaskLabels().opponent,
    );
    return {
      ...matchPagePayload(page, visibleRecords, matchRecordKey),
      ...(page.archived !== undefined ? { archived: page.archived } : {}),
    };
  });
  handleIpc('get-match-summary', (_e, raw?: unknown) =>
    host.ctx.matches.summary(parseMatchFilter(raw), {
      includeArchived: parseIncludeArchived(raw),
    }),
  );
  // 归档概览（D4）：只读按月聚合索引，不解析整份 JSONL，战绩页据此决定是否露出「含归档」
  handleIpc('get-archive-summary', () => ({
    total: host.ctx.matches.archivedCount(),
    months: host.ctx.matches.archiveMonths(),
  }));
  handleIpc('get-deck-stats', (_e, raw: unknown) => {
    const q = parseDeckStatsQuery(raw);
    if (!q.deckCode) return ipcBadData();
    return { ...ipcOk(), stats: host.ctx.matches.deckStats(q.deckCode, q.deckName) };
  });

  handleIpc('set-match-note', (_e, payload: unknown) => {
    const parsed = parseMatchNotePayload(payload);
    if (!ipcPayloadParsed(parsed)) return false;
    return host.ctx.matches.setNote(parsed.key, parsed.note);
  });
}

/** 竞技场轮次列表与模式（竞技场模块维护；写：arenaStore、arenaRevision） */
function registerArenaIpc(host: MainIpcHost): void {
  /**
   * 竞技场轮抽列表（倒序）+ 关联 GT_ARENA / GT_UNDERGROUND_ARENA 战绩 W/L。
   * 行与赛季摘要由 arenaRuns.arenaRunsView 按修订键记忆化（A-05）；只有当前轮的三选一
   * offer 随内存侧车每帧变化，在这里按需附加。读接口不再暗写 ctx 上的赛季缓存（M-08）。
   */
  handleIpc('get-arena-runs', () => {
    const { rows, season } = arenaRunsView(host.ctx);
    // 与赛季摘要同一窗口：上个补丁的轮次不再下发给竞技场页（磁盘仍保留，侧栏全量计数不变）
    const visible = arenaRunsInSeason(rows, season.startTs);
    const currentId = host.ctx.arenaStore.current()?.id;
    let offer: ArenaOfferVM | undefined;
    let offerBuilt = false;
    const buildOffer = () => {
      if (!offerBuilt) {
        offerBuilt = true;
        offer = host.buildArenaOffer();
      }
      return offer;
    };
    return arenaRunsNewestFirst(
      visible.map((row) => {
        const rowOffer = arenaCurrentOffer(row.done, row.id, currentId, buildOffer);
        return rowOffer ? { ...row, offer: rowOffer } : row;
      }),
    );
  });

  // R-21：返回三态而非布尔——渲染层只在 'notfound' 时回滚下拉，
  // 「值没变」不再被误判成「设置失败」。载荷非法与轮次不存在同归 'notfound'（都没写成）。
  handleIpc('set-arena-mode', (_e, raw: unknown): SetRunModeResult => {
    const parsed = parseArenaModePayload(raw);
    if (!ipcPayloadParsed(parsed)) return 'notfound';
    const result = host.ctx.arenaStore.setRunMode(parsed.runId, parsed.mode);
    if (result === 'ok') {
      host.ctx.arenaRevision++;
      host.broadcast();
    }
    return result;
  });
}

/** 卡库刷新 / 卡牌详情 / 搜索 / 奥秘勾选（写：cardsDb、metaStats、tracker 奥秘） */
function registerCardIpc(host: MainIpcHost): void {
  handleIpc('refresh-cards', async () => {
    // 后台同步刷新衍生卡关系（官网卡牌库 API；失败保留旧数据）
    host.ctx.cardsDb
      .refreshRelated(relatedCardsJsonPaths(app.getPath('userData'), app.getAppPath())[0])
      .then(() => host.broadcast())
      .catch((err: unknown) => {
        console.warn('[cards] refreshRelated failed', err);
      });
    await host.ctx.cardsDb.load(CardsDb.localeOf(host.ctx.settings.all.lang), true);
    if (retryPendingArenaDecksFor(host.ctx)) host.ctx.arenaRevision++;
    // 重新加载本地 meta 表现（用户目录优先）；内容版本 +1 让 buildState 的 memo 失效
    host.ctx.metaStats.loadFromFiles(host.bundledDataFiles('meta-stats.json'), {
      demoMode: host.ctx.settings.all.metaDemoMode,
    });
    host.ctx.metaStatsHasCloud = false;
    host.ctx.metaStatsRevision++;
    host.broadcast();
  });

  handleIpc('get-card-details', async (_e, cardId: unknown, premium?: unknown) => {
    const id = parseCardId(cardId);
    const quality = parsePremium(premium);
    const card = host.ctx.cardsDb.get(id);
    const rel = host.ctx.cardsDb.relatedGroupsOf(id);
    // 品质卡：拉官网插画（金色有稳定 imageGold；钻石/异画字段若上游提供则一并解析）
    let goldImage: string | undefined;
    let premiumImage: string | undefined;
    // M10：只对外联那一段限流，本地卡牌数据照常返回（超额时 UI 退化成无品质插画）
    if (
      quality != null &&
      officialPremiumImageShouldFetch(card, quality) &&
      cardDetailsFetchLimiter.allow(Date.now())
    ) {
      const imgs = await officialImages(card.dbfId, card.name, host.ctx.settings.all.lang);
      goldImage = imgs?.imageGold;
      premiumImage = resolveOfficialPremiumImage(imgs, quality);
    }
    const dyn = host.ctx.tracker.dynamicRelated(id);
    return cardDetailsPayload({
      card,
      parents: rel.parents,
      related: rel.tokens,
      goldImage,
      premiumImage,
      dynamic: cardDetailsDynamic(dyn),
    });
  });

  handleIpc('toggle-secret', (_e, cardId: unknown) => {
    const id = parseCardId(cardId);
    if (!ipcNonEmpty(id)) return;
    host.ctx.tracker.toggleSecret(id);
  });

  handleIpc('search-cards', (_e, raw: unknown) => {
    const q = parseCardSearch(raw);
    if (q.query.length < 2 && !q.cardClass) return [];
    return host.ctx.cardsDb
      .searchCollectible(q.query, 80, q)
      .filter((c) => q.format !== 2 || !c.set || host.ctx.cardsDb.isStandardSet(c.set))
      .map((c) => ({
        cardId: c.id,
        name: c.name,
        cost: c.cost,
        dbfId: c.dbfId,
        ...(c.rarity ? { rarity: c.rarity } : {}),
        ...(c.cardClass ? { cardClass: c.cardClass } : {}),
        ...(c.type ? { type: c.type } : {}),
      }));
  });

  handleIpc('hero-dbf-for-class', (_e, raw: unknown) => {
    const klass = parseHeroClass(raw);
    if (!klass) return ipcErr('no-class');
    if (host.ctx.cardsDb.status !== 'ready' && host.ctx.cardsDb.count === 0) {
      return ipcErr('cards-unavailable');
    }
    const dbfId = heroDbfForClass(klass, (id) => host.ctx.cardsDb.get(id));
    if (!dbfId) return ipcErr('hero-missing');
    return { ...ipcOk(), dbfId };
  });
}

/** 悬浮层穿透 / 日志目录 / OBS 浏览器源 token（写：overlay 窗口态、httpOverlay） */
function registerShellIpc(host: MainIpcHost): void {
  handleIpc('overlay-set-ignore', (_e, ignore: boolean) => {
    applyOverlayIgnore(parseOverlayIgnore(ignore));
  });

  handleIpc('recheck-log-config', () => {
    // 与启动期同一条路径：ensureHsLogConfig 会重读 log.config，被炉石写回旧内容时再改一次
    // 并把 logConfigChanged 重新置位，此时提示仍应停留在 warn。
    ensureHsLogConfig(host.ctx, host.smoke);
    host.broadcast();
    return {
      ...ipcOk(),
      changed: host.ctx.logConfigChanged,
      error: host.ctx.logConfigError,
    };
  });

  handleIpc('open-logs-dir', async () => {
    // 优先 watcher 已定位的日志目录；否则回退炉石安装目录下的 Logs 子目录（而非炉石根目录）
    const dir = resolveHsLogsDir(host.ctx.watcher?.logsDir, host.resolveHsDir(), (p) =>
      fs.existsSync(p),
    );
    if (hsLogsDirKnown(dir)) {
      const r = await shell.openPath(dir);
      return ipcOpenDirResult(r === '', r || undefined);
    }
    if (windowIsOpen(mainWin)) {
      void dialog.showMessageBox(mainWin, {
        type: 'info',
        message: host.ctx.i18n.t(
          'hs.logsDirMissing',
          '未找到炉石日志目录（Logs）。请先启动一次炉石传说。',
        ),
      });
    }
    return ipcOpenDirResult(false);
  });

  handleIpc('open-backups-dir', async () => {
    try {
      const dir = backupsDir(app.getPath('userData'));
      fs.mkdirSync(dir, { recursive: true });
      const result = await shell.openPath(dir);
      return ipcOpenDirResult(result === '', result ? 'unavailable' : undefined);
    } catch (err) {
      console.warn('[shell] open backups dir', err);
      return ipcOpenDirResult(false, 'unavailable');
    }
  });

  /**
   * OBS 浏览器源完整地址（含随机 token）。有意不进 host.buildState 广播（token 会
   * 流向悬浮层窗口与状态截图），仅主窗口 preload 暴露、用户点击复制时按需获取。
   * 未启用 / 启动失败 / 尚未监听时返回 null。
   */
  handleIpc('get-http-overlay-url', () => {
    return httpOverlayUrlIfReady(
      host.ctx.settings.all.httpOverlayEnabled,
      host.ctx.httpOverlayFailed,
      host.ctx.httpOverlay?.url,
    );
  });
  handleIpc('rotate-http-overlay-token', () => {
    if (!httpOverlayCanRotate(host.ctx.httpOverlay, host.ctx.httpOverlayTokenFile))
      return ipcUnavailable();
    const previousToken = host.ctx.httpOverlay.accessToken;
    try {
      const token = host.ctx.httpOverlay.rotateToken();
      writeFileAtomic(
        host.ctx.httpOverlayTokenFile,
        httpOverlayTokenFileBody(encodeHttpOverlayTokenForDisk(token, host.encryptSecretForDisk)),
      );
      // 用户主动轮换后旧地址失效是预期行为，清掉「恢复后被重生成」的提示（M-28）
      host.ctx.httpOverlayTokenReset = false;
      host.broadcast();
      return httpOverlayRotateOk(host.ctx.httpOverlay.url);
    } catch {
      host.ctx.httpOverlay.rotateToken(previousToken);
      return ipcWrite();
    }
  });
}

/** 战棋本地战斗模拟（战棋模块维护）；只读 tracker 快照，不碰 host 上的任何 store */
function registerBgIpc(host: MainIpcHost): void {
  /**
   * 战棋本地战斗模拟（悬浮层「重摆」/「最佳站位」/ 导入盘面；pro 优先，失败回退 basic）。
   * 内核在 bgManualSim.runBgManualSim（B-01 / B-02 / B-09 / B-13 / B-16 见其注释）；
   * 这里只注入 tracker 快照与官方引擎。交互线超时（默认 2.5s）由 simulateBattleProRaced
   * 内部处理：超时只放弃等待，不 terminate 热 worker（B-05）。
   */
  handleIpc('simulate-bg-battle', async (_e, payload: unknown) => {
    const bgOps = host.ctx.tracker.bgOps;
    const reply = await runBgManualSim(parseSimBattlePayload(payload), {
      liveBlockReason: () => bgOps.bgLiveSimBlockReason(),
      liveExtras: (myHero, oppHero) => bgOps.bgManualSimExtras(myHero, oppHero),
      pro: (mine, opp, ctx, iterations) => simulateBattleProRaced(mine, opp, ctx, iterations),
    });
    // P2-37：零样本摘要（noData）不是结果，按「引擎不可用」回 null，
    // 不把 0/0/0（旧实现是 25/25/25）当概率下发给悬浮层。
    if (reply && typeof reply === 'object' && 'noData' in reply && reply.noData) return null;
    return reply;
  });
}

/**
 * 皮肤的文件面（§7.1-3 / §7.4）：选底图 / 移除底图 / 导入导出皮肤 JSON。
 *
 * 底图**一律复制**到 `userData/skins/current/` 再回 `file://`：设置里永远不存
 * 用户原路径。换图先落到唯一文件名并提交设置，成功后再回收旧文件（A03）。
 */
function registerSkinIpc(host: MainIpcHost): void {
  const userData = (): string => app.getPath('userData');
  const legacySkin = () => ({
    preset: host.ctx.settings.all.skinPreset,
    json: host.ctx.settings.all.skinAdvancedJson,
    image: host.ctx.settings.all.skinBgImage,
  });
  const selectionPatch = (
    id: string,
    json: string,
    image: string,
  ): Partial<AppState['settings']> => ({
    skinPreset: `custom:${id}`,
    skinAdvancedJson: json,
    skinBgImage: image,
    skinBgMode: image ? 'image' : 'color',
  });

  handleIpc('skin-pick-image', async () => {
    let incoming = '';
    try {
      const opts = {
        title: host.ctx.i18n.t('skin.pick', '选择图片…'),
        properties: ['openFile' as const],
        filters: [{ name: 'Image', extensions: SKIN_IMAGE_EXTS.map((e) => e.slice(1)) }],
      };
      const res = await showOpenDialogOnMain(opts);
      const src = openDialogDir(res);
      if (!ipcNonEmpty(src)) return ipcCanceled();
      const check = checkSkinImage(src, fs.statSync(src).size);
      if (!check.ok || !check.ext) return ipcErr(check.reason ?? 'invalid');
      const userData = app.getPath('userData');
      const currentDir = skinCurrentDir(userData);
      fs.mkdirSync(currentDir, { recursive: true });
      incoming = skinBgUniqueDest(userData, check.ext, randomBytes(4).toString('hex'));
      fs.copyFileSync(src, incoming);
      const url = toFileUrl(incoming);
      try {
        host.ctx.settings.set({ skinBgImage: url, skinBgMode: 'image' });
      } catch (err) {
        try {
          fs.rmSync(incoming, { force: true });
        } catch {
          /* 回滚新文件失败时旧引用仍在 */
        }
        console.warn('[skin] persist image setting', err);
        return ipcWrite();
      }
      cleanupSkinCurrentExcept(currentDir, incoming, {
        readdir: (p) => fs.readdirSync(p),
        rm: (p) => fs.rmSync(p, { force: true }),
      });
      host.broadcast();
      return { ok: true as const, url };
    } catch (err) {
      if (incoming) {
        try {
          fs.rmSync(incoming, { force: true });
        } catch {
          /* ignore */
        }
      }
      console.warn('[skin] pick image', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-remove-image', () => {
    const userData = app.getPath('userData');
    try {
      host.ctx.settings.set({ skinBgImage: '', skinBgMode: 'color' });
    } catch (err) {
      console.warn('[skin] persist remove image', err);
      return ipcWrite();
    }
    cleanupSkinCurrentExcept(skinCurrentDir(userData), undefined, {
      readdir: (p) => fs.readdirSync(p),
      rm: (p) => fs.rmSync(p, { force: true }),
    });
    host.broadcast();
    return ipcOkFlag(true);
  });

  handleIpc('skin-export', async (_e, payload: unknown) => {
    const parsed = parseSkinExportPayload(payload);
    if (!ipcPayloadParsed(parsed)) return ipcInvalid();
    try {
      const opts = {
        defaultPath: skinExportFileName(parsed.name),
        filters: [{ name: 'HearthMate skin', extensions: ['json'] }],
      };
      const res = await showSaveDialogOnMain(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      writeFileAtomic(filePath, parsed.json);
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[skin] export', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-import', async () => {
    try {
      const opts = {
        properties: ['openFile' as const],
        filters: [{ name: 'HearthMate skin', extensions: ['json'] }],
      };
      const res = await showOpenDialogOnMain(opts);
      const src = openDialogDir(res);
      if (!ipcNonEmpty(src)) return ipcCanceled();
      if (!isSkinImportName(src)) return ipcBadData();
      // 体积上限与 shared/skin.ts 的 MAX_SKIN_JSON_BYTES 同值：先看大小再读，别把大文件读进内存
      if (fs.statSync(src).size > 64 * 1024) return ipcBadData();
      const json = fs.readFileSync(src, 'utf8');
      // 语义校验（schemaVersion / 颜色白名单 / 对比度）在渲染层的 validateSkin 做，这里只保证是对象
      if (!parseSkinExportPayload({ name: '', json })) return ipcBadData();
      return { ok: true as const, json };
    } catch (err) {
      console.warn('[skin] import', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-preset-list', () => {
    try {
      return { ok: true as const, ...listUserSkinPresets(userData(), legacySkin()) };
    } catch (err) {
      console.warn('[skin] list presets', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-preset-save', (_e, payload: unknown) => {
    const parsed = parseUserSkinSavePayload(payload);
    if (!parsed) return ipcInvalid();
    try {
      const selection = saveUserSkinPreset(userData(), parsed);
      return { ok: true as const, ...selection };
    } catch (err) {
      console.warn('[skin] save preset', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-preset-rename', (_e, payload: unknown) => {
    const parsed = parseUserSkinRenamePayload(payload);
    if (!parsed) return ipcInvalid();
    try {
      return {
        ok: true as const,
        preset: renameUserSkinPreset(userData(), parsed.id, parsed.name),
      };
    } catch (err) {
      console.warn('[skin] rename preset', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-preset-select', (_e, rawId: unknown) => {
    const id = parseUserSkinId(rawId);
    if (!id) return ipcInvalid();
    try {
      const selection = readUserSkinPreset(userData(), id);
      host.ctx.settings.set(selectionPatch(id, selection.json, selection.image));
      host.broadcast();
      return { ok: true as const, ...selection };
    } catch (err) {
      console.warn('[skin] select preset', err);
      return ipcWrite();
    }
  });

  handleIpc('skin-preset-delete', (_e, rawId: unknown) => {
    const id = parseUserSkinId(rawId);
    if (!id) return ipcInvalid();
    const selected = host.ctx.settings.all.skinPreset === `custom:${id}`;
    const previous = selected
      ? {
          skinPreset: host.ctx.settings.all.skinPreset,
          skinAdvancedJson: host.ctx.settings.all.skinAdvancedJson,
          skinBgImage: host.ctx.settings.all.skinBgImage,
          skinBgMode: host.ctx.settings.all.skinBgMode,
        }
      : undefined;
    try {
      // 先提交可回滚的设置，再删槽；删槽事务失败时把设置写回，旧槽与旧索引均仍在。
      if (selected) {
        host.ctx.settings.set({
          skinPreset: 'slate',
          skinAdvancedJson: '{}',
          skinBgImage: '',
          skinBgMode: 'color',
        });
      }
      deleteUserSkinPreset(userData(), id);
      host.broadcast();
      return ipcOkFlag(true);
    } catch (err) {
      if (previous) {
        try {
          host.ctx.settings.set(previous);
        } catch (rollbackError) {
          console.warn('[skin] rollback deleted preset selection', rollbackError);
        }
      }
      console.warn('[skin] delete preset', err);
      return ipcWrite();
    }
  });
}

/**
 * 悬浮层 → 主窗的三条桥（§6.1 工具 1/3、§6.13）。
 * 全部是**无自由文本**的窄接口：深链只收页签 + id，提示只收状态 + i18n 键。
 */
function registerOverlayBridgeIpc(host: MainIpcHost): void {
  handleIpc('focus-main', (_e, target: unknown) => {
    const parsed = parseFocusMainTarget(target);
    if (!ipcPayloadParsed(parsed)) return ipcInvalid();
    showMainWindow();
    if (!windowIsOpen(mainWin)) return ipcUnavailable();
    mainWin.webContents.send('focus-main', parsed);
    return ipcOk();
  });

  /** 悬浮层不直写 overlayHintsSeen（不在白名单里），只发这条无参 IPC，主进程自增，上限 9 */
  handleIpc('overlay-hint-shown', () => {
    const seen = host.ctx.settings.all.overlayHintsSeen;
    if (seen >= 9) return ipcOk();
    try {
      host.ctx.settings.set({ overlayHintsSeen: Math.min(9, seen + 1) });
    } catch (err) {
      console.warn('[overlay] hint counter', err);
      return ipcWrite();
    }
    host.broadcast();
    return ipcOk();
  });

  handleIpc('overlay-notify', (_e, notice: unknown) => {
    const parsed = parseOverlayNotice(notice);
    if (!ipcPayloadParsed(parsed)) return ipcInvalid();
    if (!windowIsOpen(mainWin)) return ipcUnavailable();
    mainWin.webContents.send('overlay-notify', parsed);
    return ipcOk();
  });
}

/** 文件对话框类：CSV / 备份 / 清除战绩 / 分享图 / 回放导出（主窗口独占的特权面） */
function registerExportIpc(host: MainIpcHost): void {
  handleIpc('export-matches-csv', async (_e, raw?: unknown) => {
    const { filter, includeArchived, preserveRealNames } = parseCsvExportOpts(raw);
    try {
      const opts = matchesCsvSaveDialogOpts();
      const res = await showSaveDialogOnMain(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      const storedRows = host.ctx.matches
        .allRecords({ includeArchived })
        .filter((record) => matchesFilter(record, filter));
      const rows = exportMatchRecords(
        storedRows,
        host.ctx.settings.all.streamerMode,
        preserveRealNames,
        host.streamerMaskLabels().opponent,
      );
      writeFileAtomic(filePath, matchesToCsv(rows));
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[export] csv', err);
      return ipcWrite();
    }
  });

  // 备份原样保留真实对手名；settings 密钥仍是 safeStorage 密文，跨机器恢复需重新输入。
  handleIpc('backup-data', async () => {
    let tempDir = '';
    const copied: string[] = [];
    try {
      const userData = app.getPath('userData');
      const parent = backupsDir(userData);
      fs.mkdirSync(parent, { recursive: true });
      host.ctx.arenaContainsGeneration++;
      if (hasActiveTimer(host.ctx.arenaContainsTimer)) {
        clearTimeout(host.ctx.arenaContainsTimer);
        host.ctx.arenaContainsTimer = null;
      }
      // M6：设置有合并写防抖，不冲刷的话备份包里会少最后一次面板位置
      host.ctx.settings.flush();
      if (!host.ctx.arenaStore.flush()) throw new Error('arena flush failed');
      const persist = host.ctx.tracker.flushPersistence();
      if (!persist.ok) {
        throw new Error(persist.spillError ?? 'quality flush failed');
      }
      const stamp = backupDirStamp(new Date().toISOString());
      const finalDir = backupDestDir(parent, stamp);
      tempDir = backupStagingDir(parent, process.pid, Date.now());
      fs.mkdirSync(tempDir, { recursive: false });
      const copiedNames = backupCopyUserDataFiles(BACKUP_USER_DATA_FILES, userData, tempDir, {
        exists: (p) => fs.existsSync(p),
        copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
        mkdir: (p) => fs.mkdirSync(p, { recursive: true }),
      });
      copied.push(...copiedNames);
      for (const tree of BACKUP_USER_DATA_TREES) {
        copied.push(
          ...backupCopyUserDataTree(tree, userData, tempDir, {
            exists: (p) => fs.existsSync(p),
            stat: (p) => fs.statSync(p),
            readdir: (p) => fs.readdirSync(p),
            mkdir: (p) => fs.mkdirSync(p, { recursive: true }),
            copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
          }),
        );
      }
      const entries = copied.map((name) => backupFileDigest(name, backupJoin(tempDir, name)));
      writeFileAtomic(
        path.join(tempDir, 'manifest.json'),
        backupManifestJson({
          version: app.getVersion(),
          createdAt: new Date().toISOString(),
          files: copied,
          entries,
        }),
      );
      fs.renameSync(tempDir, finalDir);
      tempDir = '';
      return backupIpcOk(copied, finalDir);
    } catch (err) {
      console.warn('[backup]', err);
      if (tempDir) {
        try {
          fs.rmSync(tempDir, { recursive: true, force: true });
        } catch {
          /* ignore cleanup failure */
        }
      }
      return backupIpcFailed();
    }
  });

  /**
   * 导出诊断包（M1）：日志 + 脱敏设置 + 环境说明落到用户选的目录。
   *
   * 不打 zip：仓库无压缩依赖，为一个排障按钮引一个是不划算的；目录一样能拖进聊天窗口，
   * 而且用户在发出去之前能逐个文件看一眼——诊断包里有路径与设置，看得见比压起来更重要。
   */
  handleIpc('export-diagnostics', async () => {
    let tempDir = '';
    try {
      const opts = backupOpenDialogOpts();
      const res = await showOpenDialogOnMain(opts);
      const parent = openDialogDir(res);
      if (!ipcNonEmpty(parent)) return diagnosticsCanceled();

      const userData = app.getPath('userData');
      const stamp = new Date().toISOString();
      const finalDir = path.join(parent, diagnosticsDirName(stamp));
      tempDir = path.join(parent, `.${diagnosticsDirName(stamp)}.tmp`);
      fs.mkdirSync(tempDir, { recursive: false });
      const files: string[] = [];

      // ① 滚动日志全份（含已轮转的）
      host.ctx.logger?.flushSync();
      for (const name of host.ctx.logger?.files() ?? []) {
        try {
          fs.copyFileSync(path.join(userData, LOG_DIR_NAME, name), path.join(tempDir, name));
          files.push(name);
        } catch {
          /* 单份日志拷不动不影响整包 */
        }
      }
      // ② 脱敏设置（密钥已是占位符，再过一遍日志脱敏兜底 token/密文）
      try {
        fs.writeFileSync(
          path.join(tempDir, 'settings.redacted.json'),
          redactLogText(JSON.stringify(redactSettings(host.ctx.settings.all), null, 2)),
          'utf8',
        );
        files.push('settings.redacted.json');
      } catch {
        /* ignore */
      }
      // ③ 环境说明
      try {
        const state = host.buildState();
        const mem = state.hs.memReader;
        fs.writeFileSync(
          path.join(tempDir, 'environment.txt'),
          diagnosticsEnvironmentText({
            createdAt: stamp,
            appVersion: app.getVersion(),
            platform: process.platform,
            arch: process.arch,
            locale: app.getLocale(),
            versions: {
              electron: process.versions.electron ?? '-',
              chrome: process.versions.chrome ?? '-',
              node: process.versions.node,
            },
            userData,
            hsPath: state.hs.hsPath,
            logsDir: state.hs.logsDir,
            sidecar: mem
              ? {
                  version: mem.sidecarVersion,
                  offsetsSchema: mem.offsetsSchema,
                  capabilities: mem.capabilities,
                  impl: mem.sidecarImpl,
                  offsetsSource: mem.offsetsSource,
                }
              : undefined,
            hsWindowMode: state.hs.hsWindow?.mode,
          }),
          'utf8',
        );
        files.push('environment.txt');
      } catch {
        /* ignore */
      }

      fs.renameSync(tempDir, finalDir);
      tempDir = '';
      return diagnosticsOk(finalDir, files);
    } catch (err) {
      console.warn('[diagnostics]', err);
      if (tempDir) {
        try {
          fs.rmSync(tempDir, { recursive: true, force: true });
        } catch {
          /* ignore */
        }
      }
      return diagnosticsFailed();
    }
  });

  /**
   * 从备份目录恢复用户数据（M8）。
   *
   * `restoreUserDataFiles` 早就有了，却一直没有任何 IPC / 界面入口——设置或战绩被判损坏、
   * 自动改名成 `.corrupt-<ts>` 之后，用户没有任何办法把数据捞回来。
   * 恢复是整份覆盖：先让用户确认，成功后要求重启（内存里的 store 仍是旧的）。
   */
  handleIpc('restore-data', async () => {
    try {
      const userData = app.getPath('userData');
      const res = await showOpenDialogOnMain({
        ...backupOpenDialogOpts(),
        defaultPath: backupRestoreStartDir(userData),
      });
      const dir = openDialogDir(res);
      if (!ipcNonEmpty(dir)) return restoreCanceled();

      const confirm = await showMessageBoxOnMain(
        restoreConfirmDialogOpts((key, fallback) => host.ctx.i18n.t(key, fallback)),
      );
      if (!restoreConfirmed(confirm.response)) return restoreCanceled();

      const restored = restoreUserDataFiles(BACKUP_USER_DATA_FILES, dir, userData, {
        exists: (p) => fs.existsSync(p),
        copy: (src, dest) => {
          fs.mkdirSync(path.dirname(dest), { recursive: true });
          fs.copyFileSync(src, dest);
        },
      });
      if (!restored.length) return restoreNotFound();
      console.warn(`[restore] restored ${restored.length} files from backup`);
      return restoreOk(restored);
    } catch (err) {
      console.warn('[restore]', err);
      return restoreFailed();
    }
  });

  /**
   * 手动清除全部战绩（M-01 / Q1a，替代已删除的首启一次性清洗）：
   * 冲刷待落盘战绩 → 备份 matches.json + WAL 为 matches.pre-clear-<ts>.json
   * → 备份失败即放弃 → clearAll（同时备份并清空 pending-matches.json）
   * → 丢弃 Tracker 内存挂起队列（X-04，否则重投 / 退出 spill 会把旧记录写回）
   * → 抬 matchesRevision / arenaRevision 并广播。
   * 竞技场轮次不在本功能内（需要时另加独立按钮，同样先备份）。
   */
  handleIpc('clear-matches', () => {
    // 二次确认在渲染层的 modal 里（UI 规范 §4.3）；这里再弹一个原生框等于让用户确认两遍
    const result = runClearMatchesAfterFlush({
      flush: () => host.ctx.tracker.flushPersistence(),
      runClear: () =>
        runClearMatches({
          matchesFile: host.ctx.matchesFile,
          nowMs: Date.now(),
          io: {
            exists: (p) => fs.existsSync(p),
            copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
          },
          clearAll: () => host.ctx.matches.clearAll(),
          onCleared: () =>
            afterMatchesCleared({
              discardPendingMatchWrites: () => host.ctx.tracker.discardPendingMatchWrites(),
              bumpRevisions: () => {
                host.ctx.matchesRevision++;
                // 竞技场 W/L、对手重逢、卡组战绩都派生自 matches
                host.ctx.arenaRevision++;
              },
              clearRematchCache: () => {
                host.ctx.rematchCache = null;
              },
              broadcast: () => host.broadcast(),
            }),
        }),
    });
    if (result.ok || result.error === 'write') {
      return attachClearDiagnostics(result, {
        steps: host.ctx.matches.lastClearSteps,
        backups: host.ctx.matches.lastClearBackups,
        detail: host.ctx.matches.lastClearError,
      });
    }
    return result;
  });

  /** 保存战绩分享图：弹保存对话框写 PNG，用户确认保存后再复制到剪贴板 */
  handleIpc('save-share-image', async (_e, dataURL: unknown) => {
    try {
      const raw = parseShareImageDataUrl(dataURL);
      const img = ipcNonEmpty(raw) ? nativeImage.createFromDataURL(raw) : nativeImage.createEmpty();
      const { width, height } = img.getSize();
      if (shareImageRejectReason({ parsed: raw, empty: img.isEmpty(), width, height })) {
        return ipcBadData();
      }
      const opts = sharePngSaveDialogOpts(new Date().toISOString());
      const res = await showSaveDialogOnMain(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      const buf = img.toPNG();
      writeFileAtomic(filePath, buf);
      // 用户确认保存后才覆盖剪贴板（M-15）：取消对话框不得动用户剪贴板
      try {
        clipboard.writeImage(img);
      } catch (err) {
        console.warn('[share] clipboard', err);
      }
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[share] save', err);
      return ipcErr('error');
    }
  });

  handleIpc('export-match-replay', async (_e, raw: unknown) => {
    const { key, preserveRealNames } = parseReplayExportOpts(raw);
    const rec = host.ctx.matches.list().find((m) => matchRecordKey(m) === key);
    if (!rec) return ipcNotFound();
    try {
      const opts = {
        title: 'HearthMate replay',
        defaultPath: `hearthmate-replay-${key.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 24) || 'match'}.json`,
        filters: [{ name: 'JSON', extensions: ['json'] }],
      };
      const res = await showSaveDialogOnMain(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      const [exportedRecord] = exportMatchRecords(
        [rec],
        host.ctx.settings.all.streamerMode,
        preserveRealNames,
        host.streamerMaskLabels().opponent,
      );
      writeFileAtomic(
        filePath,
        JSON.stringify(
          {
            version: 1,
            exportedAt: Date.now(),
            record: exportedRecord,
          },
          null,
          2,
        ),
      );
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[export] replay', err);
      return ipcWrite();
    }
  });
}
