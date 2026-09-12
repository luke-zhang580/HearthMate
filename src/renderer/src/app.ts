import { initSharedState } from './shared/context.js';
import { btnLabel, onAsync } from './shared/dom.js';
import { t, fmt, fmtOr, tOr } from './shared/i18n.js';
import { contentFpVolatile as contentFp, makeRenderScheduler } from './shared/schedule.js';
import { activeTileLoader } from './shared/tileLoader.js';
import { buildCardRow, type CardRowOpts, type CardRowStyle } from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';
import { bindFatalHandlers, showFatalBanner } from './shared/fatal.js';
import {
  SPECIAL_COUNTER_IDS,
  counterSideAvailable,
  counterVisSelectValue,
} from '../../shared/counters.js';
import {
  appVersionLabel,
  cardPopPosition,
  cloudStatusClock,
  cloudStatusDegraded,
  sceneI18nKey,
  statusProcessKind,
} from '../../shared/overlay.js';
import { errorText } from '../../shared/format.js';
import {
  initAppMatches,
  renderMatches,
  maybeRefetchMatches,
  bindMatchesEvents,
  getMatchesCache,
  filteredMatches,
} from './appMatches.js';
import {
  initAppArena,
  renderArena,
  maybeRefetchArena,
  scheduleArenaRefetch,
  isArenaLoaded,
} from './appArena.js';
import {
  initAppDeckLib,
  renderDeckLib,
  reloadDeckLib,
  isDeckLibLoaded,
  deckLibLoadState,
} from './appDeckLib.js';
import {
  initAppBuilder,
  bindBuilderEvents,
  fillBuilderHeroSelect,
  renderBuilderStandardStaleHint,
} from './appBuilder.js';
import { initAppDeck, renderDeck, bindDeckEvents } from './appDeck.js';
import {
  initAppSettings,
  renderSettings,
  bindSettingsEvents,
  bindPrivacyEvents,
} from './appSettings.js';

let state: AppState | null = null;
// 共享模块（i18n / 卡行 / 弹层）经此闭包读取本窗口最新 state
initSharedState(() => state);

/** 本窗口由 preload.ts 注入，暴露面为 MainApi（一次性收窄，见 types.d.ts Window.api） */
const api = window.api as MainApi;

/* ---------- OBS 浏览器源地址（拉取式） ---------- */
/** getHttpOverlayUrl 拉取结果缓存；服务未就绪/失败时为 null */
let httpOverlayUrl: string | null = null;
/** 上次拉取时的条件键（开关/就绪/端口）；变化才重新拉取 */
let httpOverlayUrlKey = '';
/** 拉取序号：丢弃乱序返回的旧结果 */
let httpOverlayUrlSeq = 0;

/** 与 httpOverlay.maskedHttpOverlayUrl 同口径（renderer 不能 import main） */
function maskedHttpOverlayUrl(url: string): string {
  try {
    const parsed = new URL(url);
    const token = parsed.searchParams.get('token') ?? '';
    if (token) parsed.searchParams.set('token', `••••••${token.slice(-6)}`);
    return parsed.toString();
  } catch {
    return '••••••';
  }
}

/** 开关/端口/就绪态变化时经 IPC 重新拉取浏览器源地址（失败显示空） */
function maybeRefetchHttpOverlayUrl(): void {
  if (!state) return;
  const ready = !!state.settings.httpOverlayEnabled && !!state.hs.httpOverlayReady;
  const key = `${ready ? 1 : 0}|${state.settings.httpOverlayPort ?? 0}`;
  if (key === httpOverlayUrlKey) return;
  httpOverlayUrlKey = key;
  const seq = ++httpOverlayUrlSeq;
  // 与 overlay 的 simulateBgBattle 同款防御：主进程/preload 版本尚未同步时不抛错
  if (!ready || !api.getHttpOverlayUrl) {
    httpOverlayUrl = null;
    return;
  }
  void api
    .getHttpOverlayUrl()
    .then((url) => {
      if (seq !== httpOverlayUrlSeq) return;
      httpOverlayUrl = url;
      scheduleRender();
    })
    .catch(() => {
      if (seq !== httpOverlayUrlSeq) return;
      httpOverlayUrl = null;
      scheduleRender();
    });
}

/* ---------- 增量渲染基础设施（对齐悬浮层 scheduleRender 思路） ---------- */
/** 状态页上次 DOM 重建的内容指纹；相同则跳过重建（其余标签页的指纹在各自模块内持有） */
const lastFp = { status: '' };

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;

/** 场景显示：locale 无 scene.X 键时回退「未知场景（{raw}）」而非裸英文枚举（键单源：shared/overlay.sceneI18nKey） */
function sceneLabel(raw?: string): string {
  const key = sceneI18nKey(raw);
  if (!raw) return t(key);
  return state?.i18n[key] ?? fmtOr('scene.unknown', 'Unknown scene ({raw})', { raw });
}

function applyI18n(): void {
  document.documentElement.lang = state?.lang ?? 'zh-CN';
  document.title = t('app.title');
  document.querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n!);
  });
  document
    .querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-i18n-placeholder]')
    .forEach((el) => {
      el.placeholder = t(el.dataset.i18nPlaceholder!);
    });
  refreshCounterModesLabels();
  fillBuilderHeroSelect();
}

/** 计数器 id 表单源：src/shared/counters.SPECIAL_COUNTER_IDS（R-16；shared 新增 id 时设置页自动跟上） */
const COUNTER_MODE_IDS = SPECIAL_COUNTER_IDS;

/** dataset 回读时收窄为已知计数器 id */
function isCounterModeId(id: string): id is SpecialCounterId {
  return (COUNTER_MODE_IDS as readonly string[]).includes(id);
}

/**
 * 单格改动的本地待确认层（R-16）：主进程 counterModes 为全键 Record，每次提交都要重建全表；
 * 连续改两格时第二次若以尚未回流的 state 为底会把第一格改回旧值。
 * 待确认值在 state 追平（syncCounterModesUi 看到同值）或提交失败时清除。
 */
const pendingCounterModes = new Map<string, CounterVis>();

function counterModeKey(id: SpecialCounterId, side: 'mine' | 'opp'): string {
  return `${id}.${side}`;
}

/** 当前生效值：待确认层优先于 state */
function counterModeValue(
  s: AppSettings | undefined,
  id: SpecialCounterId,
  side: 'mine' | 'opp',
): CounterVis {
  const pending = pendingCounterModes.get(counterModeKey(id, side));
  if (pending) return pending;
  return counterVisSelectValue(s?.counterModes?.[id]?.[side] ?? '');
}

function visSelect(id: SpecialCounterId, side: 'mine' | 'opp', value: string): HTMLSelectElement {
  const sel = document.createElement('select');
  sel.dataset.counterId = id;
  sel.dataset.counterSide = side;
  sel.setAttribute(
    'aria-label',
    `${t(`counter.${id}`)} ${t(side === 'mine' ? 'settings.counter.mine' : 'settings.counter.opp')}`,
  );
  for (const vis of ['auto', 'always', 'never'] as const) {
    const opt = document.createElement('option');
    opt.value = vis;
    opt.textContent = t(`settings.counter.${vis}`);
    sel.append(opt);
  }
  sel.value = counterVisSelectValue(value);
  sel.addEventListener('change', () => {
    const picked: CounterVis = counterVisSelectValue(sel.value);
    const key = counterModeKey(id, side);
    pendingCounterModes.set(key, picked);
    // 以「state ⊕ 待确认层」为底重建全表：只有本格与其它未回流的改动是差量，其余沿用当前值
    const next = {} as CounterModes;
    for (const cid of COUNTER_MODE_IDS) {
      next[cid] = {
        mine: counterModeValue(state?.settings, cid, 'mine'),
        opp: counterModeValue(state?.settings, cid, 'opp'),
      };
    }
    api
      .setSetting({ counterModes: next })
      .then((res) => {
        if (res.ok) return;
        pendingCounterModes.delete(key);
        if (state) syncCounterModesUi(state.settings);
        sel.title = tOr('settings.saveFailed', 'Failed to save setting');
      })
      .catch(() => {
        pendingCounterModes.delete(key);
        if (state) syncCounterModesUi(state.settings);
        sel.title = tOr('settings.saveFailed', 'Failed to save setting');
      });
  });
  return sel;
}

function ensureCounterModesUi(): void {
  const host = $('#counter-modes');
  if (!host || host.childElementCount > 0) return;
  const head = document.createElement('span');
  head.className = 'cm-head';
  host.append(head, document.createElement('span'), document.createElement('span'));
  for (const id of COUNTER_MODE_IDS) {
    const label = document.createElement('span');
    label.className = 'cm-label';
    label.dataset.counterLabel = id;
    const rowId = `cm-label-${id}`;
    label.id = rowId;
    const mineSel = visSelect(id, 'mine', 'auto');
    const oppSel = visSelect(id, 'opp', 'auto');
    // 对手侧不可得 / 单例计数器：与悬浮层同表（shared/counters.counterSideAvailable，C-22）；
    // `drawn` 的对手抽牌张数可得，此前设置页多禁了一项
    if (!counterSideAvailable(id, 'opp')) oppSel.disabled = true;
    const wrap = document.createElement('div');
    wrap.className = 'cm-row';
    wrap.dataset.counterRow = id;
    wrap.append(label, mineSel, oppSel);
    host.append(wrap);
  }
  const search = document.getElementById('counter-modes-search') as HTMLInputElement | null;
  search?.addEventListener('input', () => {
    const q = search.value.trim().toLowerCase();
    host.querySelectorAll<HTMLElement>('[data-counter-row]').forEach((row) => {
      const id = row.dataset.counterRow ?? '';
      const name = t(`counter.${id}`).toLowerCase();
      row.hidden = !!q && !name.includes(q) && !id.toLowerCase().includes(q);
    });
  });
}

function refreshCounterModesLabels(): void {
  const host = $('#counter-modes');
  if (!host) return;
  const heads = host.querySelectorAll(
    ':scope > .cm-head, :scope > span:nth-child(2), :scope > span:nth-child(3)',
  );
  if (heads[0]) heads[0].textContent = '';
  if (heads[1]) heads[1].textContent = t('settings.counter.mine');
  if (heads[2]) heads[2].textContent = t('settings.counter.opp');
  host.querySelectorAll<HTMLElement>('[data-counter-label]').forEach((el) => {
    el.textContent = t(`counter.${el.dataset.counterLabel}`);
  });
  host.querySelectorAll<HTMLSelectElement>('select[data-counter-id]').forEach((sel) => {
    const id = sel.dataset.counterId ?? '';
    const side = sel.dataset.counterSide === 'opp' ? 'opp' : 'mine';
    sel.setAttribute(
      'aria-label',
      `${t(`counter.${id}`)} ${t(side === 'mine' ? 'settings.counter.mine' : 'settings.counter.opp')}`,
    );
  });
  host.querySelectorAll('select option').forEach((opt) => {
    opt.textContent = t(`settings.counter.${(opt as HTMLOptionElement).value}`);
  });
}

function syncCounterModesUi(s: AppSettings): void {
  ensureCounterModesUi();
  refreshCounterModesLabels();
  const host = $('#counter-modes');
  if (!host) return;
  host.querySelectorAll<HTMLSelectElement>('select[data-counter-id]').forEach((sel) => {
    const id = sel.dataset.counterId ?? '';
    const side = sel.dataset.counterSide === 'opp' ? 'opp' : 'mine';
    if (!isCounterModeId(id)) {
      sel.value = 'auto';
      return;
    }
    // state 已追平待确认值 → 撤掉该格的本地层
    const key = counterModeKey(id, side);
    const pending = pendingCounterModes.get(key);
    const fromState = s.counterModes?.[id]?.[side];
    if (pending && counterVisSelectValue(fromState ?? '') === pending) {
      pendingCounterModes.delete(key);
    }
    sel.value = counterModeValue(s, id, side);
  });
}

/* ---------- 状态页 ---------- */
/** StoreIssue → 状态页文案；store 名与错误种类均走 i18n */
function storeIssueText(issue: NonNullable<AppState['hs']['storeIssues']>[number]): string {
  const vars = {
    store: t(`status.store.${issue.store}`),
    backup: issue.backup ?? '',
    dropped: String(issue.dropped ?? 0),
    total: String(issue.total ?? 0),
    detail: issue.detail ?? '',
  };
  if (issue.kind === 'corrupt') {
    if (!issue.backup) return fmt('status.storeIssue.corruptNoBackup', vars);
    if (issue.dropped !== undefined) return fmt('status.storeIssue.corruptElements', vars);
    return fmt('status.storeIssue.corrupt', vars);
  }
  if (issue.kind === 'read-error') return fmt('status.storeIssue.readError', vars);
  if (issue.kind === 'archive-failed') return fmt('status.storeIssue.archiveFailed', vars);
  return fmt('status.storeIssue.persistFailed', vars);
}

function renderStatus(): void {
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    hs: state.hs,
    cardsDb: state.cardsDb,
    obs: state.settings.obsEnabled,
    twitch: state.settings.twitchEnabled,
    http: state.settings.httpOverlayEnabled,
    // 拉取式浏览器源地址：缓存更新后本模块需要重建
    httpUrl: httpOverlayUrl,
    cloud: state.settings.cloudStatsEnabled,
    mem: state.settings.memoryReaderEnabled,
    preview: state.settings.overlayPreview,
    relatedErr: state.cardsDb.relatedError?.message,
    processErr: state.hs.processDetectionError ?? false,
    session: state.session,
    obsForeign: state.hs.obsForeignRecording ?? false,
    cloudDegraded: state.cloud?.degraded ?? false,
    memSuspect: state.hs.memReader?.offsetsSuspect ?? false,
    memArenaFrames: state.hs.memReader?.arenaDeckFrameStats ?? null,
    twitchAuth: state.hs.twitchAuthError ?? '',
    obsRemoteBlocked: state.hs.obsRemoteBlocked ?? false,
    localUnresolved: state.game.localUnresolved ?? false,
  });
  if (fp === lastFp.status) return;
  lastFp.status = fp;
  const hs = state.hs;
  if (hs.appVersion) $('#version').textContent = appVersionLabel(hs.appVersion);

  const setV = (id: string, text: string, cls?: string) => {
    const el = $(id);
    el.textContent = text;
    el.className = 'v' + (cls ? ` ${cls}` : '');
    el.title = text;
  };

  setV('#st-hspath', hs.hsPath ?? t('status.notFound'), hs.hsPath ? '' : 'err');
  setV('#st-logsdir', hs.logsDir ?? t('status.notFound'), hs.logsDir ? '' : 'warn');
  const processKind = statusProcessKind(!!hs.processRunning, hs.processDetectionError);
  if (processKind === 'err') {
    setV('#st-process', t('status.processError'), 'err');
  } else {
    setV(
      '#st-process',
      hs.processRunning ? t('status.running') : t('status.notRunning'),
      processKind,
    );
  }
  setV('#st-scene', sceneLabel(hs.scene));
  if (hs.logConfigError) {
    setV('#st-logconfig', fmt('logConfig.error', { err: hs.logConfigError }), 'err');
  } else {
    setV(
      '#st-logconfig',
      hs.logConfigChanged ? t('logConfig.changed') : t('logConfig.ok'),
      hs.logConfigChanged ? 'warn' : 'ok',
    );
  }

  const db = state.cardsDb;
  if (db.status === 'ready')
    setV('#st-cards', fmt('cards.ready', { count: db.count, locale: db.locale }), 'ok');
  else if (db.status === 'downloading') setV('#st-cards', t('cards.downloading'), 'warn');
  else if (db.status === 'error')
    setV('#st-cards', fmt('cards.error', { err: db.error ?? '?' }), 'err');
  else setV('#st-cards', t('cards.idle'));

  const relatedRow = $('#st-related-row');
  const relErr = db.relatedError;
  if (relErr) {
    relatedRow.classList.remove('hidden');
    const extra =
      relErr.page != null
        ? fmt('cards.relatedErrorExtra', {
            page: relErr.page,
            attempts: relErr.attempts ?? 1,
          })
        : '';
    setV('#st-related', fmt('cards.relatedError', { err: `${relErr.message}${extra}` }), 'err');
  } else {
    relatedRow.classList.add('hidden');
  }

  const obsRow = $('#st-obs-row');
  if (state.settings.obsEnabled) {
    obsRow.classList.remove('hidden');
    // 认证熔断优先于普通「未连接」：此时重连已停止，用户须改密码才能恢复
    setV(
      '#st-obs',
      hs.obsAuthError
        ? t('status.obsAuthFailed')
        : hs.obsRemoteBlocked
          ? t('status.obsRemoteBlocked')
          : hs.obsForeignRecording
            ? t('status.obsForeign')
            : hs.obsConnected
              ? t('status.obsConnected')
              : t('status.obsDisconnected'),
      hs.obsAuthError || hs.obsRemoteBlocked
        ? 'err'
        : hs.obsForeignRecording
          ? 'warn'
          : hs.obsConnected
            ? 'ok'
            : 'warn',
    );
  } else {
    // 可选集成统一口径（R-22）：关闭即整行隐藏，与 Twitch / HTTP / 侧车一致
    obsRow.classList.add('hidden');
  }

  // L-23：本地玩家未解析时整局事件不可信（面板可能为空、战绩不记），状态区明确告警
  const localUnresolvedRow = $('#st-local-unresolved-row');
  if (state.game.localUnresolved) {
    localUnresolvedRow.classList.remove('hidden');
    setV('#st-local-unresolved', t('overlay.localUnresolved'), 'warn');
  } else {
    localUnresolvedRow.classList.add('hidden');
  }

  const sess = state.session;
  const sessEl = document.getElementById('st-session');
  if (sessEl) {
    if (!state.settings.showSession || !sess) {
      sessEl.textContent = '—';
    } else {
      sessEl.textContent = fmt('session.today', { w: sess.wins, l: sess.losses });
      if (sess.bgAvgPlace != null) {
        sessEl.textContent += ` · ${fmt('session.bgAvg', { n: sess.bgAvgPlace })}`;
      }
      if (sess.bgTop1 != null)
        sessEl.textContent += ` · ${fmt('session.bgTop1', { n: sess.bgTop1 })}`;
      if (sess.bgTop4 != null)
        sessEl.textContent += ` · ${fmt('session.bgTop4', { n: sess.bgTop4 })}`;
      if (sess.bgRatingDelta != null) {
        const delta = `${sess.bgRatingDelta > 0 ? '+' : ''}${sess.bgRatingDelta}`;
        sessEl.textContent += ` · ${fmt('session.bgRating', { n: delta })}`;
      }
    }
  }

  btnLabel($('#btn-preview')).textContent = state.settings.overlayPreview
    ? t('btn.overlayPreview.on')
    : t('btn.overlayPreview.off');

  const twitchRow = $('#st-twitch-row');
  if (state.settings.twitchEnabled) {
    twitchRow.classList.remove('hidden');
    // 登录失败优先于普通「未连接」：此时重连已停止，用户须换 OAuth 令牌才能恢复
    setV(
      '#st-twitch',
      hs.twitchAuthError
        ? fmt('status.twitchAuthFailed', { msg: hs.twitchAuthError })
        : hs.twitchConnected
          ? t('status.twitch.connected')
          : t('status.twitch.disconnected'),
      hs.twitchAuthError ? 'err' : hs.twitchConnected ? 'ok' : 'warn',
    );
  } else {
    twitchRow.classList.add('hidden');
  }

  const httpRow = $('#st-http-overlay-row');
  if (state.settings.httpOverlayEnabled) {
    httpRow.classList.remove('hidden');
    if (!hs.httpOverlayReady) {
      setV('#st-http-overlay', t('status.httpOverlay.failed'), 'err');
    } else if (httpOverlayUrl) {
      setV('#st-http-overlay', maskedHttpOverlayUrl(httpOverlayUrl), 'ok');
    } else {
      // 就绪但地址拉取中/失败：显示空占位
      setV('#st-http-overlay', '—', '');
    }
  } else {
    httpRow.classList.add('hidden');
  }

  const updateRow = $('#st-update-row');
  if (hs.updateAvailable) {
    updateRow.classList.remove('hidden');
    setV('#st-update', fmt('status.updateAvailable', { v: hs.updateAvailable }), 'ok');
  } else if (hs.updateCheckError) {
    // 检查失败不弹窗，只在状态页给出可诊断信息
    updateRow.classList.remove('hidden');
    setV('#st-update', t('status.updateCheckFailed'), 'err');
  } else {
    updateRow.classList.add('hidden');
  }

  // 热键/自启注册失败透出（D4）：失败才显示行，问题即诊断信息
  const hotkeyRow = $('#st-hotkey-row');
  if (hs.hotkeyRegisterError) {
    hotkeyRow.classList.remove('hidden');
    setV(
      '#st-hotkey',
      fmt('status.hotkeyRegisterFailed', { accel: hs.hotkeyRegisterError }),
      'err',
    );
  } else {
    hotkeyRow.classList.add('hidden');
  }
  const autoLaunchRow = $('#st-autolaunch-row');
  if (hs.autoLaunchError) {
    autoLaunchRow.classList.remove('hidden');
    setV('#st-autolaunch', t('status.autoLaunchFailed'), 'err');
  } else {
    autoLaunchRow.classList.add('hidden');
  }
  // 跨机器恢复的浏览器源 token 解不开而重生成：OBS 里的旧地址已失效（M-28）
  const httpTokenRow = $('#st-http-token-row');
  if (hs.httpOverlayTokenReset) {
    httpTokenRow.classList.remove('hidden');
    setV('#st-http-token', t('status.httpOverlay.tokenReset'), 'err');
  } else {
    httpTokenRow.classList.add('hidden');
  }

  // 日志摄入故障（L-02 追赶降级 / L-20 解析异常超阈值）：失败才显示行
  const ingestRow = $('#st-ingest-row');
  ingestRow.classList.toggle('hidden', !hs.logIngestError);
  if (hs.logIngestError) {
    setV('#st-ingest', fmt('status.logIngestError', { err: hs.logIngestError }), 'err');
  }

  // 战绩落库重试 / 永久失败 / spill 文件异常（T-02）：有挂起才显示行
  const pendingMatchesRow = $('#st-pending-matches-row');
  const pendingMatches = hs.pendingMatchWrites;
  if (pendingMatches) {
    pendingMatchesRow.classList.remove('hidden');
    const detail = fmt('status.pendingMatchesDetail', {
      retrying: pendingMatches.retrying,
      failed: pendingMatches.failed,
    });
    setV(
      '#st-pending-matches',
      pendingMatches.spillError
        ? `${detail}; ${fmt('status.pendingMatchesSpillError', { err: pendingMatches.spillError })}`
        : detail,
      pendingMatches.failed || pendingMatches.spillError ? 'err' : 'warn',
    );
  } else {
    pendingMatchesRow.classList.add('hidden');
  }

  // 存档问题透出（D-02 / D-09 / D-01）：损坏已备份 / 读失败 / 归档失败，失败才显示行
  const storeRow = $('#st-store-row');
  if (hs.storeIssues?.length) {
    storeRow.classList.remove('hidden');
    setV('#st-store', hs.storeIssues.map(storeIssueText).join('；'), 'err');
  } else {
    storeRow.classList.add('hidden');
  }

  const cloudRow = $('#st-cloud-row');
  cloudRow.classList.toggle('hidden', !state.settings.cloudStatsEnabled);
  if (state.settings.cloudStatsEnabled) {
    if (cloudStatusDegraded(state.settings.cloudStatsEnabled, state.cloud?.degraded)) {
      setV('#st-cloud', t('status.cloudStats.degraded'), 'err');
    } else {
      const cloudClock = cloudStatusClock(hs.cloudStatsUpdatedAt, hs.cloudStatsFetchedAt);
      if (cloudClock) {
        setV(
          '#st-cloud',
          fmt('status.cloudStats.on', {
            t: new Date(cloudClock).toLocaleString(state.lang),
          }),
          'ok',
        );
      } else {
        setV('#st-cloud', t('status.cloudStats.pending'), 'warn');
      }
    }
  }

  const memRow = $('#st-mem-row');
  if (state.settings.memoryReaderEnabled) {
    memRow.classList.remove('hidden');
    const mr = hs.memReader;
    if (!mr) {
      setV('#st-mem', t('status.memReader.pending'), 'warn');
    } else if (mr.error) {
      setV('#st-mem', mr.error, 'err');
    } else if (!mr.attached) {
      setV('#st-mem', t('status.memReader.detached'), 'warn');
    } else {
      const bits: string[] = [t('status.memReader.attached')];
      if (typeof mr.scene === 'number') bits.push(fmt('status.memReader.scene', { n: mr.scene }));
      if (mr.rank) bits.push(mr.rank);
      if (typeof mr.bgRating === 'number')
        bits.push(fmt('status.memReader.bgRating', { n: mr.bgRating }));
      if (mr.offsetsSuspect) bits.push(t('status.memReader.offsetsSuspect'));
      setV('#st-mem', bits.join(' · '), mr.offsetsSuspect ? 'warn' : 'ok');
    }
  } else {
    memRow.classList.add('hidden');
  }
  // A-01 影响度量：侧车牌集帧计数（有/无进行中轮次 × 快照 × 场景），有数据才显示
  const memArenaRow = $('#st-mem-arena-row');
  const frames = state.settings.memoryReaderEnabled ? hs.memReader?.arenaDeckFrameStats : undefined;
  const frameText = arenaDeckFrameStatsText(frames);
  if (frameText) {
    memArenaRow.classList.remove('hidden');
    setV('#st-mem-arena', frameText, '');
  } else {
    memArenaRow.classList.add('hidden');
  }
}

/** "run/nonEmpty/scene10×120 · noRun/empty/scene3×30"；与主进程 formatArenaDeckFrameStats 同格式 */
function arenaDeckFrameStatsText(stats: Record<string, { frames: number }> | undefined): string {
  if (!stats) return '';
  return Object.entries(stats)
    .sort((a, b) => b[1].frames - a[1].frames)
    .map(([k, v]) => `${k}×${v.frames}`)
    .join(' · ');
}

/* ---------- 卡组页 ---------- */
const mainCardPop = $('#main-card-pop');

/** 主窗卡牌行样式：行根 class 与品质卡名 title 文案（与悬浮层 mkRow 的差异点） */
const DECK_ROW_STYLE: CardRowStyle = {
  rowClass: 'deck-row',
  premiumNameTitle: (name, q) => fmt('deck.nameWithQuality', { name, q }),
};

/* ---------- 卡行 tile 背景懒加载（P2-15c，战棋池方案共享化） ---------- */
/**
 * 当前列表构建期间生效的懒加载器由 shared/tileLoader 的作用域槽位提供（R-08）：
 * 各列表用 withTileLoader(loader, build) 包住构建，出口 try/finally 恢复；
 * 不在任何作用域内时为 null，mkDeckRow 保持同步写背景（弹层等小列表）。
 */
function mkDeckRow(opts: CardRowOpts): HTMLElement {
  return buildCardRow(DECK_ROW_STYLE, opts, activeTileLoader());
}

/* ---------- 悬停卡牌大图（共享控制器；主窗差异经配置注入） ---------- */
const cardPopCtl = createCardPop({
  pop: mainCardPop,
  popSelector: '#main-card-pop',
  position: positionMainPop,
  // 模块重建后找回锚点：限当前 tab 内（其他 tab 的同名行不接管悬停）
  findAnchor: (cardId) => {
    const scope = document.querySelector('.tab.active') ?? document;
    if (typeof CSS !== 'undefined' && typeof CSS.escape === 'function') {
      return scope.querySelector(`[data-card-id="${CSS.escape(cardId)}"]`) as HTMLElement | null;
    }
    return (
      [...scope.querySelectorAll<HTMLElement>('[data-card-id]')].find(
        (el) => el.dataset.cardId === cardId,
      ) ?? null
    );
  },
  getCardDetails: (cardId, premium) => api.getCardDetails(cardId, premium),
  // 详情返回时锚点已脱离 DOM：退回旧锚定位（与悬浮层「收起」策略不同）
  hideWhenDetailAnchorLost: false,
  // 主窗可聚焦：Ctrl 走 keydown，不注册 document 级 mousemove（R-13）
  mouseCtrlPin: false,
});

function hideCardPop(): void {
  cardPopCtl.hide();
}

/**
 * 模块重建后维持悬停大图：同一张牌仍在当前 tab 内 → 重新锚定并跟随新行位置；
 * 已消失才隐藏（对齐悬浮层 reconcileCardPop，不再每次重建强制闪断）。
 */
function reconcileMainCardPop(): void {
  cardPopCtl.reconcile();
}

function positionMainPop(anchor: HTMLElement): void {
  const ar = anchor.getBoundingClientRect();
  const popW = mainCardPop.offsetWidth || 270;
  const popH = mainCardPop.offsetHeight || 360;
  const { x, y } = cardPopPosition({
    prefer: 'right',
    anchorLeft: ar.left,
    anchorRight: ar.right,
    anchorTop: ar.top,
    popW,
    popH,
    innerW: innerWidth,
    innerH: innerHeight,
  });
  mainCardPop.style.left = `${x}px`;
  mainCardPop.style.top = `${y}px`;
}

/** 空输入/无数据时禁用对应按钮，避免无反馈点击 */
function syncActionButtons(): void {
  const importTa = $('#deck-import') as HTMLTextAreaElement;
  const oppTa = $('#opp-deck-import') as HTMLTextAreaElement;
  const libCode = $('#decklib-code') as HTMLTextAreaElement;
  ($('#btn-import') as HTMLButtonElement).disabled = !importTa.value.trim();
  ($('#btn-import-opp') as HTMLButtonElement).disabled = !oppTa.value.trim();
  ($('#btn-clear-manual') as HTMLButtonElement).disabled = !state?.deck;
  ($('#btn-decklib-save-current') as HTMLButtonElement).disabled = !state?.deck?.code;
  ($('#btn-decklib-add') as HTMLButtonElement).disabled = !libCode.value.trim();
  ($('#btn-export-csv') as HTMLButtonElement).disabled = getMatchesCache().length === 0;
  ($('#btn-share-image') as HTMLButtonElement).disabled = filteredMatches().length === 0;
  // #btn-backup 不依赖战绩缓存：置灰/复位都由 io.ts 的点击处理器自己负责（R-03），
  // 这里不碰它，避免请求在途时被一次 render 提前复位而重复点击
}

/** 当前激活 tab（nav 按钮 data-tab） */
function activeTab(): string {
  return (document.querySelector('.nav-btn.active') as HTMLElement | null)?.dataset.tab ?? 'status';
}

/** 语言变化时才重刷静态 data-i18n 文案 */
let lastI18nLang = '';
function applyI18nIfChanged(): void {
  if (!state || state.lang === lastI18nLang) return;
  lastI18nLang = state.lang;
  applyI18n();
}

/** 只渲染当前激活 tab 的模块；模块内部再按内容指纹决定是否重建 DOM */
function renderActivePanels(): void {
  switch (activeTab()) {
    case 'status':
      renderStatus();
      break;
    case 'deck':
      renderDeck();
      break;
    case 'decklib':
      if (isDeckLibLoaded()) renderDeckLib();
      // 组卡器与卡组库同页：哨兵状态随 state 推送变化，不依赖卡组库是否已加载（X-07）
      renderBuilderStandardStaleHint();
      break;
    case 'matches':
      renderMatches();
      break;
    case 'arena':
      if (isArenaLoaded()) renderArena();
      break;
    case 'settings':
      renderSettings();
      break;
  }
}

function renderMainWindow(): void {
  if (!state) return;
  maybeRefetchHttpOverlayUrl();
  applyI18nIfChanged();
  renderActivePanels();
  syncActionButtons();
  void maybeRefetchMatches();
}

/** IPC 连续 state 合并到下一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建） */
const { render, scheduleRender } = makeRenderScheduler(renderMainWindow);

initAppArena({
  $,
  api,
  mkDeckRow,
  reconcileMainCardPop,
});
initAppDeckLib({
  $,
  api,
  scheduleRender,
  syncActionButtons,
});
initAppBuilder({
  $,
  api,
  scheduleRender,
});
initAppDeck({
  $,
  api,
  mkDeckRow,
  reconcileMainCardPop,
  syncActionButtons,
});
initAppSettings({
  $,
  api,
  scheduleRender,
  getHttpOverlayUrl: () => httpOverlayUrl,
  setHttpOverlayUrl: (url) => {
    httpOverlayUrl = url;
  },
  clearHttpOverlayUrlKey: () => {
    httpOverlayUrlKey = '';
  },
  maskedHttpOverlayUrl,
  syncCounterModesUi,
  replaceState: (next) => {
    state = next;
  },
});
initAppMatches({
  $,
  api,
  syncActionButtons,
  reconcileMainCardPop,
  renderDeckLibIfLoaded: () => {
    if (isDeckLibLoaded()) renderDeckLib();
  },
  // 战绩缓存/摘要变化：当前 tab（含卡组页对阵分布）按指纹补渲染（R-15）
  scheduleRender,
});

/**
 * 事件绑定按域拆分（P2-17）：导航 / 状态页 / 卡组&卡组库 / 战绩 / 设置 / 隐私。
 * 竞技场页无静态控件（run 内交互随 render 动态绑定），故无独立绑定域。
 */
function bindEvents(): void {
  bindNavEvents();
  bindStatusEvents();
  bindDeckEvents();
  bindBuilderEvents();
  bindMatchesEvents();
  bindSettingsEvents();
  bindPrivacyEvents();
  // 悬停大图：事件委托绑在稳定的 #content 上（滚动时收起）
  cardPopCtl.bindHoverContainer($('#content'));
}

/** 导航切页 */
function bindNavEvents(): void {
  document.querySelectorAll<HTMLButtonElement>('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      // 切 tab 先收起悬停大图：原 tab 隐藏后不会触发 mouseout，大图会残留在新 tab 上
      hideCardPop();
      document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
      document.querySelectorAll('.tab').forEach((s) => s.classList.remove('active'));
      btn.classList.add('active');
      $(`#tab-${btn.dataset.tab}`).classList.add('active');
      $('#content').scrollTop = 0;
      if (btn.dataset.tab === 'decklib' && deckLibLoadState() !== 'ready') void reloadDeckLib();
      if (btn.dataset.tab === 'arena') void maybeRefetchArena(true);
      // 隐藏期间跳过的更新，切回该 tab 时按指纹补渲染
      renderActivePanels();
    });
  });
}

/** 状态页操作按钮 */
/** 状态页按钮的短暂失败提示：文案换成错误，到期按 data-i18n 还原；连点不会把错误文案写死（R-26） */
const statusFlashTimers = new WeakMap<HTMLElement, number>();
function flashStatusButton(btn: HTMLElement, message: string): void {
  const prev = statusFlashTimers.get(btn);
  if (prev != null) window.clearTimeout(prev);
  // 图标是兄弟 <svg>，文案在内层 <span>：只改文案槽，避免抹掉图标（FINAL-SPEC §2.4）
  const slot = btnLabel(btn);
  slot.textContent = message;
  statusFlashTimers.set(
    btn,
    window.setTimeout(() => {
      statusFlashTimers.delete(btn);
      const key = slot.dataset.i18n;
      slot.textContent = key ? t(key) : '';
    }, 1600),
  );
}

function bindStatusEvents(): void {
  $('#btn-preview').addEventListener('click', () => {
    const btn = $('#btn-preview');
    api
      .setSetting({ overlayPreview: !state?.settings.overlayPreview })
      .then((res) => {
        if (!res.ok) flashStatusButton(btn, tOr('settings.saveFailed', 'Failed to save setting'));
      })
      .catch(() => flashStatusButton(btn, tOr('settings.saveFailed', 'Failed to save setting')));
  });
  $('#btn-refresh-cards').addEventListener('click', () => {
    const btn = $('#btn-refresh-cards');
    api.refreshCards().catch((err: unknown) => {
      flashStatusButton(
        btn,
        fmtOr('cards.error', 'Card data error: {err}', { err: errorText(err) }),
      );
    });
  });
  onAsync($('#btn-open-logs'), 'click', async () => {
    const btn = $('#btn-open-logs');
    let error = '';
    try {
      const res = await api.openLogsDir();
      if (!res.ok) error = res.error || tOr('status.openLogsFailed', 'Could not open logs folder');
    } catch (err) {
      error = errorText(err);
    }
    if (error) flashStatusButton(btn, error);
  });
}

let pendingClipboardCode = '';

function hideClipboardBanner(): void {
  pendingClipboardCode = '';
  $('#clipboard-banner').classList.add('hidden');
}

function showClipboardBanner(code: string): void {
  pendingClipboardCode = code;
  const preview = code.length > 12 ? `${code.slice(0, 12)}…` : code;
  $('#clipboard-banner-text').textContent = fmt('clipboard.banner', { code: preview });
  $('#clipboard-banner').classList.remove('hidden');
}

async function main(): Promise<void> {
  state = await api.getState();
  bindEvents();
  render();
  syncActionButtons();
  api.onState((s) => {
    if (state && s.seq <= state.seq) return;
    const arenaChanged = !!state && s.arenaRevision !== state.arenaRevision;
    const matchesChanged = !!state && s.matchesRevision !== state.matchesRevision;
    state = s;
    if (arenaChanged) scheduleArenaRefetch();
    if (matchesChanged) void maybeRefetchMatches(true);
    scheduleRender();
  });
  api.onClipboardDeck((code) => {
    showClipboardBanner(code);
  });
  onAsync($('#clipboard-import'), 'click', async () => {
    if (!pendingClipboardCode) return;
    const code = pendingClipboardCode;
    const btn = $('#clipboard-import') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await api.importDeck(code);
      const msg = $('#import-msg');
      msg.textContent = res.ok ? t('deck.import.ok') : t('deck.import.err');
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) {
        hideClipboardBanner();
      } else {
        // 导入失败：保留 banner 并就地给出失败提示，避免无反馈
        $('#clipboard-banner-text').textContent = t('deck.import.err');
      }
    } catch {
      // IPC 拒绝同样就地提示（R-07）
      const msg = $('#import-msg');
      msg.textContent = t('deck.import.err');
      msg.className = 'form-msg err';
      $('#clipboard-banner-text').textContent = t('deck.import.err');
    } finally {
      btn.disabled = false;
    }
  });
  $('#clipboard-dismiss').addEventListener('click', () => hideClipboardBanner());
  api.rendererReady();
}

// 致命错误兜底（R-02）：全局 unhandledrejection / error + main() 拒绝都落到顶部横幅（shared/fatal.ts）
bindFatalHandlers();
main().catch((err: unknown) => showFatalBanner(err, 'init'));
