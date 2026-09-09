/**
 * IPC 通道登记：业务 handler 从 main.ts 抽出，ACL 仍走 mainIpc.handleIpc/onIpc。
 */
import { app, clipboard, dialog, nativeImage, shell } from 'electron';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { WebContents } from 'electron';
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
  preferredDeckstringOrNull,
} from './deckstring';
import { normalizeLang } from './i18n';
import {
  clearMatchesCanceled,
  clearMatchesConfirmed,
  clearMatchesDialogOpts,
  runClearMatches,
} from './matchesClear';
import {
  sortArenaRunsChronologically,
  arenaRunWindowRecord,
  arenaModeDidChange,
  arenaFlushOk,
  arenaRunNextStartTs,
  arenaHeroDisplayName,
  arenaRunRefCards,
  arenaPickDisplayName,
  arenaRunListExtras,
  arenaMatchesOf,
  arenaRunsNewestFirst,
} from './arenaStore';
import {
  pickArenaStatBundle,
  arenaHeroCardClass,
  arenaCurrentOffer,
  arenaOfferLookupFromCard,
} from './arenaPickScore';
import { scoreArenaRunPicks } from './arenaLive';
import { arenaRunScoreAvg } from './arenaSeason';
import { arenaClassWinrate, topArenaCardsForClass } from './cloudStats';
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
  settingsPatchShouldScheduleUpdates,
  settingsPatchStreamerFlush,
  SETTINGS_OBS_SYNC_KEYS,
  SETTINGS_TWITCH_SYNC_KEYS,
  SETTINGS_HTTP_OVERLAY_SYNC_KEYS,
  SETTINGS_CLOUD_SYNC_KEYS,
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
  parseMatchPageQuery,
  parseOverlayIgnore,
  parsePremium,
  parseShareImageDataUrl,
  parseEncodeDeck,
  parseCardSearch,
  sharePngSaveDialogOpts,
  matchesCsvSaveDialogOpts,
  saveDialogFilePath,
  openDialogDir,
  ipcCaughtError,
  ipcOk,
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
import {
  BACKUP_USER_DATA_FILES,
  backupCopyUserDataFiles,
  backupDestDir,
  backupDirStamp,
  backupIpcCanceled,
  backupIpcFailed,
  backupIpcOk,
  backupManifestJson,
  backupOpenDialogOpts,
  backupStagingDir,
  relatedCardsJsonPaths,
  writeFileAtomic,
} from './fsSafe';
import { matchRecordKey, matchesToCsv } from './stats';
import { matchPageFilterOf, matchPagePayload } from './matchRecord';
import { visibleMatchRecords } from './streamerMode';
import { hsLogsDirKnown, resolveHsLogsDir } from './hsPath';
import { getBgDamageCap, simulateBattle, summarizeSimResult } from './bgSim';
import {
  parseSimBattlePayload,
  simBasicFallbackAllowed,
  simDamageCapKnown,
  simKnownHealth,
  simProAllowed,
  simProResultReady,
} from './bgSimSanitize';
import { simulateBattleProRaced } from './bgSimPro';
import { searchBestBgLineup } from './bgBestPos';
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
  applyAutoLaunch(): void;
  syncClipboardWatch(): void;
  scheduleUpdateCheck(): void;
  syncObsClient(): void;
  syncTwitchBot(): void;
  syncHttpOverlay(): void;
  syncCloudStats(): void;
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
export function registerAppIpc(host: MainIpcHost): void {
  registerCoreIpc(host);
  registerDeckIpc(host);
  registerMatchIpc(host);
  registerArenaIpc(host);
  registerCardIpc(host);
  registerShellIpc(host);
  registerBgIpc();
  registerExportIpc(host);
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
    try {
      applyLanguage(host, normalizeLang(lang));
      return ipcOk();
    } catch (error) {
      // settings 读失败会话 / 加密不可用时 set 会抛：不能让渲染层拿到未处理拒绝（M-07）
      console.warn('[settings] set-lang failed', error);
      return ipcWrite();
    }
  });

  handleIpc('set-setting', (e, rawPatch: Record<string, unknown>) => {
    // P1-7 纵深：preload-overlay.ts 已过滤一次，但主进程不信任 preload——非主窗角色
    // （overlay / extra）只允许写 overlayPos* / overlaySize*，其余键（含密钥/集成开关）丢弃。
    const scopedPatch = ipcSenderIsMain(ipcSenderRole(e))
      ? rawPatch
      : restrictSettingsPatchToOverlayKeys(rawPatch);
    const patch = sanitizeSettingsPatch(scopedPatch);
    if (settingsPatchEmpty(patch)) return ipcInvalid();
    try {
      const prevHotkey = host.ctx.settings.all.hotkeyToggleOverlay;
      if (settingsPatchHasKey(patch, 'lang')) {
        // lang 经 set-setting 写入也要触发 i18n / 托盘 / 卡库副作用（M-06），与 set-lang 同一条路
        const { lang, ...rest } = patch;
        applyLanguage(host, normalizeLang(lang));
        if (settingsPatchEmpty(rest)) return ipcOk();
        host.ctx.settings.set(rest);
      } else {
        host.ctx.settings.set(patch);
      }
      if (settingsPatchHasKey(patch, 'clickThroughLocked')) {
        seedOverlayIgnoring(
          overlayIgnoringForceRefreshSeed(settingEnabled(patch.clickThroughLocked)),
        );
        applyOverlayIgnore(true);
      }
      if (settingsPatchHotkeyChanged(patch, prevHotkey)) {
        host.registerOverlayHotkey();
      }
      if (settingsPatchHasKey(patch, 'minimizeToTray')) host.syncTray();
      if (settingsPatchHasKey(patch, 'autoLaunch')) host.applyAutoLaunch();
      if (settingsPatchHasKey(patch, 'clipboardWatch')) host.syncClipboardWatch();
      if (settingsPatchShouldScheduleUpdates(patch)) host.scheduleUpdateCheck();
      if (settingsPatchHasKey(patch, 'extraWindows')) syncExtraWindows();
      if (settingsPatchHasAny(patch, SETTINGS_OBS_SYNC_KEYS)) host.syncObsClient();
      if (settingsPatchHasAny(patch, SETTINGS_TWITCH_SYNC_KEYS)) {
        host.syncTwitchBot();
      }
      if (settingsPatchHasAny(patch, SETTINGS_HTTP_OVERLAY_SYNC_KEYS)) host.syncHttpOverlay();
      if (settingsPatchHasAny(patch, SETTINGS_CLOUD_SYNC_KEYS)) {
        host.syncCloudStats();
      }
      if (settingsPatchHasKey(patch, 'memoryReaderEnabled')) host.syncMemoryReader();
      if (settingsPatchStreamerFlush(patch)) {
        // 隐私边界不走 80ms 合并：同步向 overlay/独立窗口推送已脱敏快照。
        if (hasActiveTimer(host.ctx.broadcastTimer)) {
          clearTimeout(host.ctx.broadcastTimer);
          host.ctx.broadcastTimer = null;
        }
        host.flushState(host.buildState());
        updateOverlayVisibility();
      } else {
        host.broadcast();
      }
      return ipcOk();
    } catch (error) {
      console.warn('[settings] save failed', error);
      return ipcWrite();
    }
  });
}

/**
 * 语言切换的唯一路径（set-lang 与 set-setting{lang} 共用）：持久化 → 重载字典 →
 * 重建托盘文案 → 广播（字典按 lang 变化自动随下一帧补发）→ 后台切卡库语言。
 * settings.set 抛错时向上抛，由调用方决定返回值。
 */
function applyLanguage(host: MainIpcHost, safe: ReturnType<typeof normalizeLang>): void {
  host.ctx.settings.set({ lang: safe });
  host.ctx.i18n.load(safe);
  if (instancePresent(host.ctx.tray)) {
    host.destroyTray();
    host.createTray();
  }
  host.broadcast();
  host.ctx.cardsDb
    .load(CardsDb.localeOf(safe))
    .then(() => host.broadcast())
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
      const extracted = preferredDeckstringOrNull(raw);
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
    const page = host.ctx.matches.page(query.offset, query.limit, matchPageFilterOf(query));
    const visibleRecords = visibleMatchRecords(
      page.records,
      host.ctx.settings.all.streamerMode,
      host.streamerMaskLabels().opponent,
    );
    return matchPagePayload(page, visibleRecords, matchRecordKey);
  });
  handleIpc('get-match-summary', (_e, raw?: unknown) =>
    host.ctx.matches.summary(parseMatchFilter(raw)),
  );

  handleIpc('set-match-note', (_e, payload: unknown) => {
    const parsed = parseMatchNotePayload(payload);
    if (!ipcPayloadParsed(parsed)) return false;
    return host.ctx.matches.setNote(parsed.key, parsed.note);
  });
}

/** 竞技场轮次列表与模式（竞技场模块维护；写：arenaStore、arenaRevision） */
function registerArenaIpc(host: MainIpcHost): void {
  /** 竞技场轮抽列表（倒序）+ 关联 GT_ARENA / GT_UNDERGROUND_ARENA 战绩 W/L */
  handleIpc('get-arena-runs', () => {
    const runs = sortArenaRunsChronologically(host.ctx.arenaStore.list());
    const arenaMatches = arenaMatchesOf(host.ctx.matches.list());
    const out = runs.map((run, i) => {
      const nextStart = arenaRunNextStartTs(runs[i + 1]);
      const { wins, losses, observedMode } = arenaRunWindowRecord(
        run.startTs,
        nextStart,
        run.mode,
        arenaMatches,
      );
      const heroName = arenaHeroDisplayName(run.heroCardId, (id) => host.ctx.cardsDb.get(id));
      // 普通/地下竞技场口径不可互相回退；缺对应数据时明确无统计。
      // 参考榜仍只给进行中；每抓评分对已结束 run 同样计算（历史选牌回顾）。
      const heroClass = arenaHeroCardClass(
        run.heroCardId,
        (id) => host.ctx.cardsDb.get(id)?.cardClass,
      );
      // 进行中且尚未标 mode 时允许回退到已有云表（与直播三选一「先有数据的表」同口径）；
      // 已标明普通/地下则绝不交叉回退。
      const scored = pickArenaStatBundle({
        runMode: observedMode,
        heroClass,
        maps: host.arenaStatMaps(),
        fallbackWhenUnknown: !run.done,
      });
      const listMap = run.done ? null : scored.map;
      const scoreMap = scored.map;
      const cloudMap = listMap;
      const lookup = (id: string) => arenaOfferLookupFromCard(host.ctx.cardsDb.get(id));
      // 有权威牌集快照时优先展示；每抓相对「选它当时已有的牌」打分（不是事后全套）。
      const namedPicks = run.picks.map((p) => ({
        cardId: p.cardId,
        name: arenaPickDisplayName(p.name, host.ctx.cardsDb.get(p.cardId)?.name, p.cardId),
      }));
      const picks = scoreArenaRunPicks({
        picks: namedPicks,
        deck: run.deck,
        stats: scoreMap,
        globalStats:
          scored.statsContext && scored.statsContext !== 'global'
            ? scored.statsMode === 'underground'
              ? host.ctx.cloudArenaUgCards
              : host.ctx.cloudArenaCards
            : undefined,
        classWinrate: arenaClassWinrate(
          scored.statsMode === 'underground'
            ? host.ctx.cloudArenaClassOverviewUg
            : host.ctx.cloudArenaClassOverviewNormal,
          heroClass,
        ),
        lookup,
        rootOf: (id) => host.ctx.cardsDb.getRootCardId(id),
        relatedIdsOf: (id) => host.ctx.cardsDb.firestoneRelatedIds(id),
      });
      // 进行中 run 附带职业+中立高胜率参考；云端 Map 缺失则不带 refCards（前端空态）
      const runClass = heroClass;
      const refCards = arenaRunRefCards(run.done, cloudMap, runClass, (map, klass) =>
        topArenaCardsForClass(map, (id) => host.ctx.cardsDb.get(id), klass),
      );
      const offer = arenaCurrentOffer(run.done, run.id, host.ctx.arenaStore.current()?.id, () =>
        host.buildArenaOffer(),
      );
      const score = arenaRunScoreAvg(picks);
      return {
        ...run,
        heroName,
        picks,
        wins,
        losses,
        ...(score != null ? { score } : {}),
        ...arenaRunListExtras({
          cloudMap,
          observedMode,
          refCards,
          offer,
        }),
      };
    });
    // hs.arenaSeason 改由 buildState 按 arenaRevision 记忆化计算（mainArenaSeason.ts，M-08），
    // 本读接口不再暗写 ctx。
    return arenaRunsNewestFirst(out);
  });

  handleIpc('set-arena-mode', (_e, raw: unknown) => {
    const parsed = parseArenaModePayload(raw);
    if (!ipcPayloadParsed(parsed)) return false;
    const changed = host.ctx.arenaStore.setRunMode(parsed.runId, parsed.mode);
    if (arenaModeDidChange(changed)) {
      host.ctx.arenaRevision++;
      host.broadcast();
    }
    return changed;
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
    // 重新加载本地 meta 表现（用户目录优先）；内容版本 +1 让 buildState 的 memo 失效
    host.ctx.metaStats.loadFromFiles(host.bundledDataFiles('meta-stats.json'));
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
    if (quality != null && officialPremiumImageShouldFetch(card, quality)) {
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
    return host.ctx.cardsDb.searchCollectible(q.query, 80, q).map((c) => ({
      cardId: c.id,
      name: c.name,
      cost: c.cost,
      dbfId: c.dbfId,
      ...(c.rarity ? { rarity: c.rarity } : {}),
      ...(c.cardClass ? { cardClass: c.cardClass } : {}),
      ...(c.type ? { type: c.type } : {}),
    }));
  });
}

/** 悬浮层穿透 / 日志目录 / OBS 浏览器源 token（写：overlay 窗口态、httpOverlay） */
function registerShellIpc(host: MainIpcHost): void {
  handleIpc('overlay-set-ignore', (_e, ignore: boolean) => {
    applyOverlayIgnore(parseOverlayIgnore(ignore));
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

/** 战棋本地战斗模拟（战棋模块维护）；纯计算，不碰 host 上的任何 store */
function registerBgIpc(): void {
  /** 战棋本地战斗模拟（悬浮层「重摆」重跑；pro 优先，失败回退 basic） */
  handleIpc('simulate-bg-battle', async (_e, payload: unknown) => {
    const parsed = parseSimBattlePayload(payload);
    let {
      mine,
      opp,
      myTier,
      oppTier,
      iterations,
      myHealth,
      oppHealth,
      currentTurn,
      numberOfPlayersAlive,
    } = parsed;
    let bestMine: { cardId: string; atk: number; health: number }[] | undefined;
    if (parsed.searchBest) {
      const found = searchBestBgLineup(mine, opp, (m, o) => {
        const r = simulateBattle(m, o, myTier, oppTier, 80, undefined, {
          myHealth,
          oppHealth,
          damageCapKnown: false,
        });
        return { win: r.win, tie: r.tie, loss: r.loss };
      });
      if (found) {
        mine = found.mine;
        bestMine = found.mine.map((m) => ({ cardId: m.cardId, atk: m.atk, health: m.health }));
      }
    }
    const damageCap = getBgDamageCap(currentTurn, numberOfPlayersAlive, false);
    const damageCapKnown = simDamageCapKnown(damageCap);
    const knownHealth = simKnownHealth({ damageCapKnown, myHealth, oppHealth });
    try {
      // 交互线超时（默认 2.5s）由 simulateBattleProRaced 内部处理：超时即升代次
      // 作废底层作业，绝不让被放弃的作业空占 worker 至 90s 兜底线（P1-4）。
      const pro = simProAllowed(mine, opp)
        ? await simulateBattleProRaced(
            mine,
            opp,
            {
              myHero: parsed.myHero,
              oppHero: parsed.oppHero,
              myTier,
              oppTier,
              myHealth,
              oppHealth,
              currentTurn,
              numberOfPlayersAlive,
              damageCapKnown,
              anomalies: parsed.anomalies,
              validTribes: parsed.validTribes,
            },
            iterations,
          )
        : null;
      if (simProResultReady(pro)) {
        const sum = summarizeSimResult(pro, knownHealth);
        return bestMine ? { ...sum, bestMine } : sum;
      }
    } catch (e) {
      console.warn('[simulate-bg-battle] pro failed', e);
    }
    // 异常局禁止回退 basic（P0-2）：basic 不建模异常，回退即系统性错报，宁可无结果
    if (!simBasicFallbackAllowed(parsed.anomalies)) return null;
    const r = simulateBattle(mine, opp, myTier, oppTier, iterations, undefined, {
      myHealth,
      oppHealth,
      damageCapKnown,
      damageCap,
    });
    const sum = summarizeSimResult(r, knownHealth);
    return bestMine ? { ...sum, bestMine } : sum;
  });
}

/** 文件对话框类：CSV / 备份 / 清除战绩 / 分享图 / 回放导出（主窗口独占的特权面） */
function registerExportIpc(host: MainIpcHost): void {
  // 注意：CSV 导出**有意不做**主播模式脱敏——这是用户主动发起的本地数据导出，
  // 语义是"完整个人存档"，与屏幕/直播采集的展示口径（host.buildState/get-matches 已脱敏）不同。
  handleIpc('export-matches-csv', async () => {
    try {
      const opts = matchesCsvSaveDialogOpts();
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      writeFileAtomic(filePath, matchesToCsv(host.ctx.matches.list()));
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
      const opts = backupOpenDialogOpts();
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showOpenDialog(dialogParent, opts)
        : await dialog.showOpenDialog(opts);
      const parent = openDialogDir(res);
      if (!ipcNonEmpty(parent)) {
        return backupIpcCanceled(copied);
      }
      host.ctx.arenaContainsGeneration++;
      if (hasActiveTimer(host.ctx.arenaContainsTimer)) {
        clearTimeout(host.ctx.arenaContainsTimer);
        host.ctx.arenaContainsTimer = null;
      }
      if (!arenaFlushOk(host.ctx.arenaStore.flush())) throw new Error('arena flush failed');
      host.ctx.tracker.flushPersistence();
      const stamp = backupDirStamp(new Date().toISOString());
      const finalDir = backupDestDir(parent, stamp);
      tempDir = backupStagingDir(parent, process.pid, Date.now());
      fs.mkdirSync(tempDir, { recursive: false });
      const userData = app.getPath('userData');
      const copiedNames = backupCopyUserDataFiles(BACKUP_USER_DATA_FILES, userData, tempDir, {
        exists: (p) => fs.existsSync(p),
        copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
      });
      copied.push(...copiedNames);
      writeFileAtomic(
        path.join(tempDir, 'manifest.json'),
        backupManifestJson({
          version: app.getVersion(),
          createdAt: new Date().toISOString(),
          files: copied,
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
   * 手动清除全部战绩（M-01 / Q1a，替代已删除的首启一次性清洗）：
   * 主进程二次确认 → 冲刷待落盘战绩 → 备份 matches.json + WAL 为 matches.pre-clear-<ts>.json
   * → 备份失败即放弃 → clearAll → 抬 matchesRevision / arenaRevision 并广播。
   * 竞技场轮次不在本功能内（需要时另加独立按钮，同样先备份）。
   */
  handleIpc('clear-matches', async () => {
    const opts = clearMatchesDialogOpts((key, fallback) => host.ctx.i18n.t(key, fallback));
    const dialogParent = nativeDialogParent(mainWin);
    const res = dialogParent
      ? await dialog.showMessageBox(dialogParent, opts)
      : await dialog.showMessageBox(opts);
    if (!clearMatchesConfirmed(res.response, opts)) return clearMatchesCanceled();
    try {
      host.ctx.tracker.flushPersistence();
    } catch (err) {
      console.warn('[matches] flush before clear', err);
    }
    return runClearMatches({
      matchesFile: host.ctx.matchesFile,
      nowMs: Date.now(),
      io: {
        exists: (p) => fs.existsSync(p),
        copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
      },
      clearAll: () => host.ctx.matches.clearAll(),
      onCleared: () => {
        host.ctx.matchesRevision++;
        // 竞技场 W/L、对手重逢、卡组战绩都派生自 matches
        host.ctx.arenaRevision++;
        host.ctx.rematchCache = null;
        host.broadcast();
      },
    });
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
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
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
    const key = parseMatchKey(raw);
    const rec = host.ctx.matches.list().find((m) => matchRecordKey(m) === key);
    if (!rec) return ipcNotFound();
    try {
      const opts = {
        title: 'HearthMate replay',
        defaultPath: `hearthmate-replay-${key.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 24) || 'match'}.json`,
        filters: [{ name: 'JSON', extensions: ['json'] }],
      };
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      writeFileAtomic(
        filePath,
        JSON.stringify(
          {
            version: 1,
            exportedAt: Date.now(),
            record: rec,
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
