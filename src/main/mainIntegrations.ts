/**
 * 外部集成：OBS 录像、Twitch 播报、HTTP overlay、只读内存侧车、密钥编解码。
 */
import { app, net, safeStorage, session } from 'electron';
import * as fs from 'node:fs';
import type { AppContext } from './mainContext';
import { proxyConfigSummary, resolveProxyConfig, setDefaultFetch } from './fetchSafe';
import {
  OBS_STOP_DELAY_MS,
  ObsClient,
  obsClientConfigFromSettings,
  obsEffectiveInGame,
  obsProcessAllowsRecording,
  obsRecordClientReady,
  obsRecordShouldStart,
  obsRecordShouldStop,
  obsRecordShouldStopDelayed,
  obsRecordTransition,
  obsShouldClearAwaitingFresh,
} from './obs';
import { TwitchBot, twitchBotSyncArgs, twitchDeckShare } from './twitchBot';
import {
  HttpOverlayServer,
  deckToOverlayJson,
  overlayDeckFromTracker,
  decodeHttpOverlayTokenFromDisk,
  encodeHttpOverlayTokenForDisk,
  httpOverlayListenLooksFailed,
  httpOverlayListenPort,
  httpOverlayPersistedToken,
  httpOverlayShouldListen,
  httpOverlayTokenFileBody,
  httpOverlayTokenFileReadable,
  httpOverlayTokenNeedsEncryptMigration,
  httpOverlayTokenNeedsPersist,
  httpOverlayFailedFromListenEvent,
  HTTP_OVERLAY_READY_POLL_MS,
} from './httpOverlay';
import {
  MemoryReaderService,
  applyMemoryArenaDeck,
  arenaDeckFrameStatsShouldLog,
  formatArenaDeckFrameStats,
  rankForFormat,
} from './memoryReader';
import {
  enqueuePendingSidecarEnrichment,
  partitionSidecarEnrichment,
  stampSidecarEnrichment,
  type PendingSidecarEnrichment,
} from './stats';
import {
  wrapEncryptedSecret,
  unwrapEncryptedSecret,
  secretDecryptReady,
  secretEncryptAvailable,
} from './settings';
import { writeFileAtomic } from './fsSafe';
import { todayRecordFrom } from './matchRecord';
import {
  instancePresent,
  hasActiveTimer,
  processIsQuitting,
  gameIsInProgress,
  gameHasResult,
  settingEnabled,
  serviceWorkStillWanted,
} from './overlayPolicy';

export interface MainIntegrationsHost {
  ctx: AppContext;
  broadcast(): void;
}

let host: MainIntegrationsHost;

export function initMainIntegrations(h: MainIntegrationsHost): void {
  host = h;
}

/** 对局开始 StartRecord；对局结束且有 result 时延迟停录 */
export function maybeObsRecord(): void {
  try {
    if (processIsQuitting(host.ctx.isQuitting)) return;
    if (
      !obsRecordClientReady(settingEnabled(host.ctx.settings?.all.obsEnabled), host.ctx.obsClient)
    ) {
      host.ctx.lastInGame = gameIsInProgress(host.ctx.tracker?.gameVM());
      return;
    }
    const game = host.ctx.tracker?.gameVM();
    const trackerInGame = gameIsInProgress(game);
    if (obsShouldClearAwaitingFresh(host.ctx.obsAwaitingFreshGameState, trackerInGame)) {
      host.ctx.obsAwaitingFreshGameState = false;
    }
    const inGame = obsEffectiveInGame({
      trackerInGame,
      processAllowsRecording: obsProcessAllowsRecording(
        process.platform,
        host.ctx.hsProcessRunning,
      ),
      awaitingFreshGameState: host.ctx.obsAwaitingFreshGameState,
    });
    const action = obsRecordTransition(host.ctx.lastInGame, inGame, gameHasResult(game));
    if (obsRecordShouldStart(action)) {
      if (hasActiveTimer(host.ctx.obsStopTimer)) {
        clearTimeout(host.ctx.obsStopTimer);
        host.ctx.obsStopTimer = null;
      }
      host.ctx.obsClient.startRecord();
    } else if (obsRecordShouldStop(action)) {
      if (hasActiveTimer(host.ctx.obsStopTimer)) clearTimeout(host.ctx.obsStopTimer);
      const stop = () => {
        host.ctx.obsStopTimer = null;
        try {
          host.ctx.obsClient?.stopRecord();
        } catch (err) {
          console.warn('[obs] stopRecord', err);
        }
      };
      if (obsRecordShouldStopDelayed(action)) {
        host.ctx.obsStopTimer = setTimeout(stop, OBS_STOP_DELAY_MS);
      } else {
        stop();
      }
    }
    host.ctx.lastInGame = inGame;
  } catch (err) {
    console.warn('[obs] maybeObsRecord', err);
  }
}

export function syncObsClient(): void {
  try {
    if (!instancePresent(host.ctx.obsClient)) {
      host.ctx.obsClient = new ObsClient();
      host.ctx.obsClient.onStatusChange = () => host.broadcast();
    }
    host.ctx.obsClient.configure(obsClientConfigFromSettings(host.ctx.settings.all));
  } catch (err) {
    console.warn('[obs] syncObsClient', err);
  }
}

/** 今日战绩：按本地日历日过滤 matches.list() */
export function todayRecord(): { w: number; l: number } {
  return todayRecordFrom(host.ctx.matches.list());
}

export function syncTwitchBot(): void {
  try {
    if (!instancePresent(host.ctx.twitchBot)) {
      host.ctx.twitchBot = new TwitchBot(
        () => twitchDeckShare(host.ctx.tracker?.deckVM()),
        () => todayRecord(),
        // 机器人回复走 locales（A-29）
        { text: (key, fallback) => host.ctx.i18n.t(key, fallback) },
      );
      host.ctx.twitchBot.setStatusListener(() => host.broadcast());
    }
    const twitch = twitchBotSyncArgs(host.ctx.settings.all);
    host.ctx.twitchBot.sync(twitch.enabled, twitch.channel, twitch.oauth, twitch.nick);
  } catch (err) {
    console.warn('[twitch] syncTwitchBot', err);
  }
}

export function overlayDeckJson() {
  return deckToOverlayJson(overlayDeckFromTracker(host.ctx.tracker));
}

/**
 * settings 密钥与 httpOverlay token 共用的 safeStorage 编解码（前缀 safeStorage:v1:）。
 * encrypt：加密不可用返回 undefined（SettingsStore 对新密钥拒写；httpOverlay token 降级保留明文）。
 * decrypt：非密文前缀 / 解密器不可用 / 解密失败一律 undefined，由调用方决定回退语义。
 */
export function encryptSecretForDisk(value: string): string | undefined {
  if (!secretEncryptAvailable(safeStorage.isEncryptionAvailable())) return undefined;
  return wrapEncryptedSecret(safeStorage.encryptString(value).toString('base64'));
}

export function decryptSecretFromDisk(value: string): string | undefined {
  const payload = unwrapEncryptedSecret(value);
  if (!secretDecryptReady(safeStorage.isEncryptionAvailable(), payload)) {
    return undefined;
  }
  try {
    return safeStorage.decryptString(Buffer.from(payload, 'base64'));
  } catch {
    return undefined;
  }
}

export function syncHttpOverlay(): void {
  try {
    if (!instancePresent(host.ctx.httpOverlay)) {
      let persistedRaw = '';
      let persistedToken = '';
      try {
        persistedRaw = httpOverlayPersistedToken(
          httpOverlayTokenFileReadable(host.ctx.httpOverlayTokenFile)
            ? fs.readFileSync(host.ctx.httpOverlayTokenFile, 'utf8')
            : '',
        );
        // 磁盘形态：safeStorage 密文（safeStorage:v1:）或旧明文；解不开视为无 token 重新生成
        persistedToken = decodeHttpOverlayTokenFromDisk(persistedRaw, decryptSecretFromDisk);
      } catch {
        persistedToken = '';
      }
      // 曾有 token 却解不开（跨机器恢复的 safeStorage 密文）：重新生成并标记，状态页提示旧地址失效（M-28）
      host.ctx.httpOverlayTokenReset = !!persistedRaw && !persistedToken;
      const candidate = new HttpOverlayServer(persistedToken);
      if (
        httpOverlayTokenNeedsPersist(
          host.ctx.httpOverlayTokenFile,
          persistedToken,
          candidate.accessToken,
        ) ||
        httpOverlayTokenNeedsEncryptMigration(
          persistedRaw,
          secretEncryptAvailable(safeStorage.isEncryptionAvailable()),
        )
      ) {
        writeFileAtomic(
          host.ctx.httpOverlayTokenFile,
          httpOverlayTokenFileBody(
            encodeHttpOverlayTokenForDisk(candidate.accessToken, encryptSecretForDisk),
          ),
        );
      }
      // token 已成功持久化后才发布实例；失败时下次 sync 会重新尝试。
      host.ctx.httpOverlay = candidate;
    }
    if (!httpOverlayShouldListen(host.ctx.settings.all.httpOverlayEnabled)) {
      host.ctx.httpOverlay.stop();
      host.ctx.httpOverlayFailed = false;
      return;
    }
    const port = httpOverlayListenPort(host.ctx.settings.all.httpOverlayPort);
    host.ctx.httpOverlayFailed = false;
    host.ctx.httpOverlay.lang = host.ctx.settings.all.lang;
    // listen 成功/失败直接回调：成功必须能清掉轮询抢先打下的失败位
    const applyListen = (event: 'ready' | 'error') => {
      if (!serviceWorkStillWanted(host.ctx.isQuitting, host.ctx.settings.all.httpOverlayEnabled))
        return;
      host.ctx.httpOverlayFailed = httpOverlayFailedFromListenEvent(event);
      if (event === 'error') console.warn('[httpOverlay] port busy or listen failed:', port);
      host.broadcast();
    };
    host.ctx.httpOverlay.onReady = () => applyListen('ready');
    host.ctx.httpOverlay.onError = () => applyListen('error');
    host.ctx.httpOverlay.start(port, () => overlayDeckJson());
    // listen 是异步的：短暂轮询作兜底，把尚未回调时的失败/URL 刷到状态页
    if (hasActiveTimer(host.ctx.httpOverlayReadyTimer))
      clearTimeout(host.ctx.httpOverlayReadyTimer);
    host.ctx.httpOverlayReadyTimer = setTimeout(() => {
      host.ctx.httpOverlayReadyTimer = null;
      if (!serviceWorkStillWanted(host.ctx.isQuitting, host.ctx.settings.all.httpOverlayEnabled))
        return;
      if (httpOverlayListenLooksFailed(host.ctx.httpOverlay?.failed, host.ctx.httpOverlay?.url)) {
        host.ctx.httpOverlayFailed = true;
        console.warn('[httpOverlay] port busy or listen failed:', port);
      } else {
        host.ctx.httpOverlayFailed = false;
      }
      host.broadcast();
    }, HTTP_OVERLAY_READY_POLL_MS);
  } catch (err) {
    host.ctx.httpOverlayFailed = true;
    console.warn('[httpOverlay] syncHttpOverlay', err);
  }
}

/**
 * 启动 catchup 时侧车尚未就绪的对局；进程内有效，上限见 enqueuePendingSidecarEnrichment。
 * 不写 mainContext（避免与并行代理抢 types/context），语义等同 appCtx 上的内存列表。
 */
let pendingSidecarEnrichment: PendingSidecarEnrichment[] = [];

export function rememberPendingSidecarEnrichment(item: PendingSidecarEnrichment): void {
  // 入队打时间戳（P2-20）：出队侧据此用同一个补录窗口，超时即弃。
  pendingSidecarEnrichment = enqueuePendingSidecarEnrichment(
    pendingSidecarEnrichment,
    stampSidecarEnrichment(item),
  );
}

/**
 * 侧车首次读到有效分数时一次性补写；每个 id 补一次即删。
 * 超出补录窗口的条目直接丢弃（P2-20）：否则玩家离开战棋两小时后侧车才读到的 rating
 * 会被写进那局老对局，且 patchMissingSidecar「已有值不覆盖」让错值永久固化。
 */
export function applyPendingSidecarEnrichment(): boolean {
  const store = host.ctx.matches;
  const mem = host.ctx.memoryReader?.current;
  if (!store || !mem || !pendingSidecarEnrichment.length) return false;
  let changed = false;
  const keep: PendingSidecarEnrichment[] = [];
  const { live, expired } = partitionSidecarEnrichment(pendingSidecarEnrichment, Date.now());
  if (expired.length) {
    console.warn(`[stats] sidecar enrich: dropped ${expired.length} stale item(s)`);
  }
  for (const item of live) {
    if (item.kind === 'bg') {
      const rating = mem.bgRating;
      if (typeof rating === 'number' && Number.isFinite(rating) && rating > 0) {
        if (store.patchMissingSidecar(item.key, { bgRating: Math.round(rating) })) changed = true;
        continue;
      }
      keep.push(item);
      continue;
    }
    const medal = rankForFormat(mem.rankDetail, item.formatType);
    if (medal) {
      if (store.patchMissingSidecar(item.key, { rank: medal })) changed = true;
      continue;
    }
    keep.push(item);
  }
  pendingSidecarEnrichment = keep;
  return changed;
}

/**
 * Firestone m_slots → 当前 run 权威牌集；侧车 m_undergroundActive 回写 run.mode。
 * 门禁与计数在 applyMemoryArenaDeck（A-01 / A-04）：无进行中轮次 / 空快照只计数不写、不建轮。
 * 有变更时抬 arenaRevision。
 */
export function applyMemoryArenaDeckFromReader(): boolean {
  const store = host.ctx.arenaStore;
  const mem = host.ctx.memoryReader?.current;
  if (!store || !mem) return false;
  const now = Date.now();
  const r = applyMemoryArenaDeck({ store, mem, state: host.ctx.arenaMemoryDeckApply, now });
  if (r.key) publishArenaDeckFrameStats(now);
  const changed = r.deckChanged || r.modeChanged;
  if (changed) host.ctx.arenaRevision++;
  return changed;
}

/**
 * A-01 影响度量的低频出口：每 60 s 或键集合变化时刷新 AppState 快照并打一条汇总日志，
 * 便于真机评估后再裁决是否去掉非选秀场景的 m_draftDeck 读取（Q6）。
 */
function publishArenaDeckFrameStats(now: number): void {
  const stats = host.ctx.arenaMemoryDeckApply.stats;
  const keyCount = Object.keys(stats).length;
  if (
    !arenaDeckFrameStatsShouldLog({
      now,
      lastLogAt: host.ctx.arenaDeckFrameStatsLogAt,
      keyCount,
      lastKeyCount: host.ctx.arenaDeckFrameStatsLogKeys,
    })
  ) {
    return;
  }
  host.ctx.arenaDeckFrameStatsLogAt = now;
  host.ctx.arenaDeckFrameStatsLogKeys = keyCount;
  host.ctx.arenaDeckFrameStatsPublished = JSON.parse(JSON.stringify(stats));
  console.log(`[arena] sidecar deck frames: ${formatArenaDeckFrameStats(stats)}`);
}

/**
 * 出网走 Electron `net.fetch` + 应用代理设置（M4）。
 *
 * Node 全局 fetch（undici）不认系统代理 / PAC / 企业策略，大陆玩家的云统计与卡库刷新
 * 会静默失败。`net.fetch` 走 Chromium 网络栈，代理由 session 配置决定，所以这里既要换
 * 实现也要把设置项应用到 defaultSession。必须在 app ready 之后调用。
 */
export function applyNetworkFetch(): void {
  setDefaultFetch((url, init) => net.fetch(url, init));
  void applyProxySettings();
}

export function applyProxySettings(): Promise<void> {
  const s = host.ctx.settings.all;
  const config = resolveProxyConfig(s.proxyMode, s.proxyUrl);
  return Promise.resolve(session.defaultSession.setProxy(config))
    .then(() => {
      console.log(`[net] proxy = ${proxyConfigSummary(config)}`);
    })
    .catch((err: unknown) => {
      // 代理配置失败不能把出网整条掐断：保留上次配置并如实记一行
      console.warn('[net] setProxy failed', err instanceof Error ? err.message : err);
    });
}

export function syncMemoryReader(): void {
  if (!instancePresent(host.ctx.memoryReader)) {
    host.ctx.memoryReader = new MemoryReaderService({ allowBuildSidecar: !app.isPackaged });
    host.ctx.memoryReader.onChange = () => {
      try {
        applyMemoryArenaDeckFromReader();
      } catch (err) {
        console.warn('[arena] memory deck apply', err instanceof Error ? err.message : err);
      }
      try {
        if (applyPendingSidecarEnrichment()) host.ctx.matchesRevision++;
      } catch (err) {
        console.warn('[stats] sidecar enrich', err instanceof Error ? err.message : err);
      }
      host.broadcast();
    };
  }
  host.ctx.memoryReader.setEnabled(settingEnabled(host.ctx.settings.all.memoryReaderEnabled));
}
