/**
 * onAppReady 步骤：持久层与卡库——settings / i18n / 卡库 + Firestone 包 / 战绩 / 卡组库 / 竞技场，
 * 以及两项一次性历史修复；卡库的启动后异步加载。同步段只写 ctx，不广播。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  ARENA_REPAIR_FLAG,
  repairArenaStoreFromLogs,
  shouldRepairArenaFromLogs,
} from '../arenaRepair';
import { ArenaStore } from '../arenaStore';
import { setBgSimProCacheDir, setBgSimProEnabled } from '../bgSimPro';
import { CardsDb, cardsLoadOnReady } from '../cards';
import { DeckLibrary } from '../deckLibrary';
import {
  compareFirestoneVersion,
  extractFirestonePackFromInstall,
  findLocalFirestone,
} from '../firestoneExtract';
import { loadFirestonePack } from '../firestonePack';
import {
  firestonePackJsonPaths,
  relatedCardsJsonPaths,
  userDataFile,
  writeJsonAtomic,
} from '../fsSafe';
import { resolveHsLogsDir } from '../hsPath';
import { I18n } from '../i18n';
import type { AppContext } from '../mainContext';
import { decryptSecretFromDisk, encryptSecretForDisk } from '../mainIntegrations';
import { defaultSettings, SettingsStore } from '../settings';
import { MatchStore } from '../stats';

export interface StoreBootDeps {
  /** app.getPath('userData') */
  userData: string;
  /** app.getAppPath() */
  appPath: string;
  /** app.getLocale()：默认设置的语言来源 */
  locale: string;
  /** 炉石安装目录（main.ts 带 TTL 缓存的解析） */
  resolveHsDir(): string;
}

export function initAppStores(ctx: AppContext, deps: StoreBootDeps): void {
  const { userData, appPath } = deps;
  ctx.httpOverlayTokenFile = userDataFile(userData, 'http-overlay.token');
  ctx.settings = new SettingsStore(
    userDataFile(userData, 'settings.json'),
    defaultSettings(deps.locale),
    // 与 httpOverlay token 共用同一 safeStorage 编解码（语义见函数注释）
    { encrypt: encryptSecretForDisk, decrypt: decryptSecretFromDisk },
  );
  ctx.i18n = new I18n(path.join(appPath, 'locales'));
  // I18n.load 内部白名单归一化并兜底默认语言，永不抛异常
  ctx.i18n.load(ctx.settings.all.lang);

  ctx.cardsDb = new CardsDb(userDataFile(userData, 'cards'));
  setBgSimProCacheDir(userDataFile(userData, 'cards'));
  setBgSimProEnabled(true);
  // 衍生卡关系数据：优先用户目录的最新数据，其次应用内置快照（来源：官网卡牌库 API）
  ctx.cardsDb.loadRelated(relatedCardsJsonPaths(userData, appPath));
  {
    const packPaths = firestonePackJsonPaths(userData, appPath);
    let pack = loadFirestonePack(packPaths);
    try {
      const local = findLocalFirestone();
      if (local && compareFirestoneVersion(local.version, pack.version) > 0) {
        const extracted = extractFirestonePackFromInstall(local);
        if (Object.keys(extracted.related).length > 0) {
          writeJsonAtomic(packPaths[0]!, extracted);
          pack = extracted;
        }
      }
    } catch {
      /* 本机没有 Firestone 或解包失败：用捆绑快照 */
    }
    ctx.firestonePack = pack;
    ctx.cardsDb.loadFirestonePack(pack);
  }
  ctx.matches = new MatchStore(userDataFile(userData, 'matches.json'));
  ctx.deckLib = new DeckLibrary(userDataFile(userData, 'decks.json'));
  ctx.arenaStore = new ArenaStore(userDataFile(userData, 'arena.json'), {
    rarityOf: (id) => ctx.cardsDb.get(id)?.rarity,
  });
  // 一次性清掉错误的历史战绩 / 已结束竞技场记牌（功能保留；进行中轮次不动）
  try {
    const wipeFlag = userDataFile(userData, 'history-wiped-v1');
    if (!fs.existsSync(wipeFlag)) {
      const clearedMatches = ctx.matches.clearAll();
      const clearedArena = ctx.arenaStore.clearCompletedRuns();
      ctx.arenaStore.flush();
      fs.writeFileSync(
        wipeFlag,
        `${Date.now()}\nmatches=${clearedMatches}\narena=${clearedArena}\n`,
      );
      if (clearedMatches || clearedArena) {
        ctx.matchesRevision++;
        ctx.arenaRevision++;
      }
    }
  } catch (err) {
    console.warn('[history] wipe failed', err instanceof Error ? err.message : err);
  }
  // 一次性历史修复：旧版多次 catchup / 礼包传说重复叠坏的 picks。
  // 实时权威牌集仍走内存 m_slots，不再整份 Arena.log 重放——与这里不冲突。
  try {
    const repairFlag = userDataFile(userData, ARENA_REPAIR_FLAG);
    const logsRoot = resolveHsLogsDir(undefined, deps.resolveHsDir(), (p) => fs.existsSync(p));
    if (shouldRepairArenaFromLogs({ flagExists: fs.existsSync(repairFlag), logsRoot })) {
      const files = repairArenaStoreFromLogs(ctx.arenaStore, logsRoot);
      ctx.arenaStore.clampAllPicks();
      ctx.arenaStore.flush();
      fs.writeFileSync(repairFlag, `${Date.now()}\nfiles=${files}\n`);
      if (files) ctx.arenaRevision++;
    }
  } catch (err) {
    console.warn('[arena] repair failed', err instanceof Error ? err.message : err);
  }
}

/** 启动后异步加载卡库（是否加载见 cardsLoadOnReady）；就绪后重算竞技场权威牌集稀有度并广播。 */
export function loadCardsOnReady(ctx: AppContext, smoke: boolean, broadcast: () => void): void {
  const locale = CardsDb.localeOf(ctx.settings.all.lang);
  if (cardsLoadOnReady(smoke, ctx.cardsDb.hasCache(locale))) {
    void ctx.cardsDb.load(locale).then(() => {
      // 权威牌集改走内存 m_slots；实时路径不再整份 Arena.log 重放。
      // 启动一次性历史修复见 initAppStores 的 arena-repaired-v1，与此不冲突。
      ctx.arenaStore.setRarityOf((id) => ctx.cardsDb.get(id)?.rarity);
      if (ctx.arenaStore.clampAllPicks()) ctx.arenaRevision++;
      broadcast();
    });
  }
}
