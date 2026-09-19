/**
 * onAppReady 步骤：持久层与卡库——settings / i18n / 卡库 + Firestone 包快照 / 战绩 / 卡组库 / 竞技场。
 * 同步段只做「打开窗口前必须有」的轻量读取并写 ctx，不广播。
 *
 * 重活（本机 Firestone bundle 解包、Arena.log 一次性修复）挪到窗口创建后的后台任务
 * runDeferredStoreBoot（D-06 / M-09 / A-14 的调用侧）：先开窗再加载，完成后抬版本号广播。
 * 旧的「首启一次性清空战绩 / 已结束竞技场轮次」逻辑已按 Q1(a) 删除，改为设置页手动清除（clear-matches）。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  ARENA_REPAIR_FLAG,
  repairArenaFromLogsAsync,
  shouldRepairArenaFromLogs,
} from '../arenaRepair';
import { retryPendingArenaDecks } from '../arenaDeckSync';
import { ArenaStore } from '../arenaStore';
import { setBgSimProCacheDir, setBgSimProEnabled } from '../bgSimPro';
import { CardsDb, cardsLoadOnReady, firestonePackEntryCount, snapshotRegression } from '../cards';
import { DeckLibrary } from '../deckLibrary';
import {
  compareFirestoneVersion,
  extractFirestonePackFromInstallAsync,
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
import { PENDING_MATCHES_FILE } from '../pendingMatches';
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

  // D1：内置裁剪卡库快照随包放在 <appPath>/data，首装离线时先解压它顶上，后台再拉最新。
  ctx.cardsDb = new CardsDb(userDataFile(userData, 'cards'), {
    bundledDir: path.join(appPath, 'data'),
  });
  setBgSimProCacheDir(userDataFile(userData, 'cards'));
  setBgSimProEnabled(true);
  // 衍生卡关系数据：优先用户目录的最新数据，其次应用内置快照（来源：官网卡牌库 API）
  ctx.cardsDb.loadRelated(relatedCardsJsonPaths(userData, appPath));
  // Firestone 包：此处只读用户目录 / 内置快照（≈90 KB JSON）；本机更高版本的解包在开窗后后台跑
  ctx.firestonePack = loadFirestonePack(firestonePackJsonPaths(userData, appPath));
  ctx.cardsDb.loadFirestonePack(ctx.firestonePack);

  ctx.matchesFile = userDataFile(userData, 'matches.json');
  ctx.matches = new MatchStore(ctx.matchesFile, {
    pendingFile: userDataFile(userData, PENDING_MATCHES_FILE),
  });
  ctx.deckLib = new DeckLibrary(userDataFile(userData, 'decks.json'));
  ctx.arenaStore = new ArenaStore(userDataFile(userData, 'arena.json'), {
    rarityOf: (id) => ctx.cardsDb.get(id)?.rarity,
  });
}

/**
 * 本机装有比快照更新的 Firestone 时重新解包（几十到几百 ms 的整块读 + 多轮正则）。
 * D-06 调用侧：走 extractFirestonePackFromInstallAsync——异步读盘且每个解析阶段之间让出
 * 事件循环，主进程不会被整块解包冻住。成功即写回用户目录并热替换 ctx.firestonePack /
 * cardsDb 关系；云端点模板仍沿用启动时那份（下次启动读到新快照后生效），
 * 避免运行中重建 CloudStatsService。
 */
export async function refreshFirestonePackFromInstall(
  ctx: AppContext,
  deps: StoreBootDeps,
): Promise<boolean> {
  try {
    const packPaths = firestonePackJsonPaths(deps.userData, deps.appPath);
    const local = findLocalFirestone();
    if (!local || compareFirestoneVersion(local.version, ctx.firestonePack?.version ?? '0') <= 0) {
      return false;
    }
    const extracted = await extractFirestonePackFromInstallAsync(local);
    // P2-8：非空不等于可用。Firestone 换打包器后三组正则可能只捞到零星几条 related，
    // 而 loadFirestonePack 纯按版本号择优——写进去就凭更高版本永久压过内置好快照。
    // 判据与 cards.refreshRelated（P2-6）同一口径，见 snapshotRegression 注释。
    const regression = snapshotRegression(
      'firestone pack',
      firestonePackEntryCount(extracted),
      firestonePackEntryCount(ctx.firestonePack),
    );
    if (regression) {
      console.warn('[firestone]', regression, `(local version ${local.version})`);
      return false;
    }
    writeJsonAtomic(packPaths[0]!, extracted);
    ctx.firestonePack = extracted;
    ctx.cardsDb.loadFirestonePack(extracted);
    return true;
  } catch (err) {
    console.warn('[firestone] pack refresh failed', err instanceof Error ? err.message : err);
    return false;
  }
}

/**
 * 一次性历史修复：旧版多次 catchup / 礼包传说重复叠坏的 picks（arena-repaired-v1 标记幂等）。
 * 实时权威牌集仍走内存 m_slots，不再整份 Arena.log 重放——与这里不冲突。
 * A-14 调用侧：走 repairArenaFromLogsAsync——最多 40 个 Arena.log 用 fs.promises 读且文件间
 * 让出事件循环，不再在启动路径上同步 readFileSync。
 */
export async function repairArenaFromLogsOnce(
  ctx: AppContext,
  deps: StoreBootDeps,
): Promise<boolean> {
  try {
    const repairFlag = userDataFile(deps.userData, ARENA_REPAIR_FLAG);
    const logsRoot = resolveHsLogsDir(undefined, deps.resolveHsDir(), (p) => fs.existsSync(p));
    if (!shouldRepairArenaFromLogs({ flagExists: fs.existsSync(repairFlag), logsRoot })) {
      return false;
    }
    const files = (await repairArenaFromLogsAsync(ctx.arenaStore, logsRoot)).ok;
    ctx.arenaStore.clampAllPicks();
    ctx.arenaStore.flush();
    fs.writeFileSync(repairFlag, `${Date.now()}\nfiles=${files}\n`);
    return files > 0;
  } catch (err) {
    console.warn('[arena] repair failed', err instanceof Error ? err.message : err);
    return false;
  }
}

/**
 * 后台一次性任务的执行体：任一步改了数据即抬 arenaRevision 并广播，保证窗口与 ctx 一致。
 * 两步串行 await（都写 ctx 与用户目录，不并发）；中途退出应用则跳过后一步。
 */
export async function runDeferredStoreBootTasks(
  ctx: AppContext,
  deps: StoreBootDeps,
  broadcast: () => void,
): Promise<{ firestoneUpdated: boolean; arenaRepaired: boolean }> {
  const firestoneUpdated = await refreshFirestonePackFromInstall(ctx, deps);
  const arenaRepaired = ctx.isQuitting ? false : await repairArenaFromLogsOnce(ctx, deps);
  if (firestoneUpdated || arenaRepaired) {
    ctx.arenaRevision++;
    broadcast();
  }
  return { firestoneUpdated, arenaRepaired };
}

/**
 * 窗口创建后再调度（默认下一个宏任务）：窗口先画出来，重 I/O 不挡首帧。
 * schedule 可注入，便于测试断言「不在当前调用栈内执行」。
 */
export function runDeferredStoreBoot(
  ctx: AppContext,
  deps: StoreBootDeps,
  broadcast: () => void,
  schedule: (fn: () => void) => void = (fn) => setTimeout(fn, 0),
): void {
  schedule(() => {
    if (ctx.isQuitting) return;
    void runDeferredStoreBootTasks(ctx, deps, broadcast).catch((err: unknown) => {
      console.warn('[boot] deferred store boot failed', err);
    });
  });
}

/** 启动后异步加载卡库（是否加载见 cardsLoadOnReady）；就绪后重算竞技场权威牌集稀有度并广播。 */
export function loadCardsOnReady(ctx: AppContext, smoke: boolean, broadcast: () => void): void {
  const locale = CardsDb.localeOf(ctx.settings.all.lang);
  if (cardsLoadOnReady(smoke, ctx.cardsDb.hasCache(locale))) {
    ctx.cardsDb
      .load(locale)
      .then(() => {
        // 权威牌集改走内存 m_slots；实时路径不再整份 Arena.log 重放。
        if (
          retryPendingArenaDecks({
            store: ctx.arenaStore,
            cardIdOf: (dbf) => ctx.cardsDb.getByDbf(dbf)?.id,
            pendingCodes: ctx.arenaQueueDeckCodes,
            rarityOf: (id) => ctx.cardsDb.get(id)?.rarity,
          })
        ) {
          ctx.arenaRevision++;
        }
        broadcast();
        // L5：标准系列从官网卡牌库派生（一次轮换只拉一遍，build 未变即跳过）；失败保留内置常量。
        void ctx.cardsDb.refreshStandardSets().catch((err: unknown) => {
          console.warn('[cards] standard sets refresh failed', err);
        });
      })
      .catch((err: unknown) => {
        console.warn('[cards] load on ready failed', err);
      });
  }
}
