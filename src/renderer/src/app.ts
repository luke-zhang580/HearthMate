import { initSharedState } from './shared/context.js';
import { t, fmt, fmtOr } from './shared/i18n.js';
import { contentFpVolatile as contentFp, makeRenderScheduler } from './shared/schedule.js';
import type { TileLazyLoader } from './shared/dom.js';
import { buildCardRow, type CardRowOpts, type CardRowStyle } from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';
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
import { initAppDeckLib, renderDeckLib, reloadDeckLib, isDeckLibLoaded } from './appDeckLib.js';
import { initAppBuilder, bindBuilderEvents, fillBuilderHeroSelect } from './appBuilder.js';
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

/* ---------- 增量渲染基础设施（对齐悬浮层 lastContentFp / scheduleRender 思路） ---------- */
/** 各模块上次 DOM 重建的内容指纹；相同则跳过重建。deckValue 为卡组页数值级指纹（P2-15b） */
const lastFp = {
  status: '',
  deck: '',
  deckValue: '',
  settings: '',
  matches: '',
  deckLib: '',
  arena: '',
};

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;

/** 场景显示：locale 无 scene.X 键时回退「未知场景（{raw}）」而非裸英文枚举（与 overlayCounters.sceneI18nKey 同口径） */
function sceneLabel(raw?: string): string {
  if (!raw) return t('misc.unknown');
  return state?.i18n[`scene.${raw}`] ?? fmtOr('scene.unknown', 'Unknown scene ({raw})', { raw });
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

/** 与 specialCounters.SPECIAL_COUNTER_IDS 同口径 */
const COUNTER_MODE_IDS = [
  'fatigue',
  'died',
  'drawn',
  'played',
  'atk',
  'schools',
  'corpses',
  'corpsesSpent',
  'excavate',
  'dragons',
  'maxResources',
  'overload',
  'spells',
  'elementals',
  'heroPower',
  'menagerie',
  'classPlayed',
  'cthun',
  'jade',
  'galakrond',
  'cthunShattered',
  'pogo',
  'watchPost',
  'libram',
  'relic',
  'abyssalCurse',
  'imbue',
  'starship',
  'secrets',
  'holy',
  'starshipPieces',
  'spellsPlayed',
  'combo',
  'otherClass',
  'shuffled',
  'discovers',
  'heroAttacks',
  'elementalStreak',
  'locationsUsed',
  'damageOnTurn',
  'dragonsSummoned',
  'piratesSummoned',
  'treants',
  'treantsDead',
  'earthenGolem',
  'volatileSkeleton',
  'elwynnBoar',
  'chaoticTendril',
  'ceaseless',
  'dragonsInHand',
  'notInDeck',
  'overloadGame',
  'spellMana',
  'libramReduction',
] as const;

/** 与 specialCounters.SPECIAL_COUNTER_IDS 同口径（dataset 回读时收窄为已知计数器 id） */
function isCounterModeId(id: string): id is SpecialCounterId {
  return (COUNTER_MODE_IDS as readonly string[]).includes(id);
}

function visSelect(id: SpecialCounterId, side: 'mine' | 'opp', value: string): HTMLSelectElement {
  const sel = document.createElement('select');
  sel.dataset.counterId = id;
  sel.dataset.counterSide = side;
  for (const vis of ['auto', 'always', 'never'] as const) {
    const opt = document.createElement('option');
    opt.value = vis;
    opt.textContent = t(`settings.counter.${vis}`);
    sel.append(opt);
  }
  sel.value = value === 'always' || value === 'never' ? value : 'auto'; // counterVisSelectValue
  sel.addEventListener('change', () => {
    // 主进程 counterModes 为全键 Record：以当前值为底，重建全表后改写单格
    const cur: Partial<CounterModes> = state?.settings.counterModes ?? {};
    const next = {} as CounterModes;
    for (const cid of COUNTER_MODE_IDS) {
      next[cid] = { mine: cur[cid]?.mine ?? 'auto', opp: cur[cid]?.opp ?? 'auto' };
    }
    next[id][side] = sel.value as CounterVis;
    void api.setSetting({ counterModes: next });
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
    const oppSel = visSelect(id, 'opp', 'auto');
    // 对手侧日志不可得的计数器：发现次数 / 手牌龙数（与 overlayHud OPP_UNAVAILABLE 同表）
    if (id === 'drawn' || id === 'discovers' || id === 'dragonsInHand') oppSel.disabled = true;
    host.append(label, visSelect(id, 'mine', 'auto'), oppSel);
  }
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
    const v = isCounterModeId(id) ? s.counterModes?.[id]?.[side] : undefined;
    sel.value = v === 'always' || v === 'never' ? v : 'auto';
  });
}

/* ---------- 状态页 ---------- */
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
  });
  if (fp === lastFp.status) return;
  lastFp.status = fp;
  const hs = state.hs;
  if (hs.appVersion) $('#version').textContent = `v${hs.appVersion.replace(/^v/i, '')}`; // appVersionLabel

  const setV = (id: string, text: string, cls?: string) => {
    const el = $(id);
    el.textContent = text;
    el.className = 'v' + (cls ? ` ${cls}` : '');
    el.title = text;
  };

  setV('#st-hspath', hs.hsPath ?? t('status.notFound'), hs.hsPath ? '' : 'err');
  setV('#st-logsdir', hs.logsDir ?? t('status.notFound'), hs.logsDir ? '' : 'warn');
  if (hs.processDetectionError && !hs.processRunning) {
    setV('#st-process', t('status.processError'), 'err');
  } else {
    setV(
      '#st-process',
      hs.processRunning ? t('status.running') : t('status.notRunning'),
      hs.processRunning ? 'ok' : '',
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
    obsRow.classList.remove('hidden');
    setV('#st-obs', t('status.obsDisabled'));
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

  $('#btn-preview').textContent = state.settings.overlayPreview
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

  const cloudRow = $('#st-cloud-row');
  cloudRow.classList.remove('hidden');
  if (state.settings.cloudStatsEnabled) {
    if (state.cloud?.degraded) {
      setV('#st-cloud', t('status.cloudStats.degraded'), 'err');
    } else {
      const cloudClock = hs.cloudStatsUpdatedAt ?? hs.cloudStatsFetchedAt;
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
  } else {
    setV('#st-cloud', t('status.cloudStats.off'), '');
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
 * 当前列表构建期间生效的懒加载器（build 开始设、出口清）；
 * 为 null 时 mkDeckRow 保持同步写背景（弹层等小列表）。
 */
let activeTileLoader: TileLazyLoader | null = null;

function mkDeckRow(opts: CardRowOpts): HTMLElement {
  return buildCardRow(DECK_ROW_STYLE, opts, activeTileLoader);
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
  // 与 overlayCounters.cardPopPosition(prefer: 'right') 同口径
  let x = ar.right + 10;
  if (x + popW > innerWidth - 8) x = ar.left - popW - 10;
  if (x < 8) x = Math.max(8, innerWidth - popW - 8);
  let y = ar.top;
  if (y + popH > innerHeight - 8) y = Math.max(8, innerHeight - popH - 8);
  if (y < 8) y = 8;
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
  setActiveTileLoader: (loader) => {
    activeTileLoader = loader;
  },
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
  setActiveTileLoader: (loader) => {
    activeTileLoader = loader;
  },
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
      if (btn.dataset.tab === 'decklib' && !isDeckLibLoaded()) void reloadDeckLib();
      if (btn.dataset.tab === 'arena') void maybeRefetchArena(true);
      // 隐藏期间跳过的更新，切回该 tab 时按指纹补渲染
      renderActivePanels();
    });
  });
}

/** 状态页操作按钮 */
function bindStatusEvents(): void {
  $('#btn-preview').addEventListener('click', () => {
    void api.setSetting({ overlayPreview: !state?.settings.overlayPreview });
  });
  $('#btn-refresh-cards').addEventListener('click', () => void api.refreshCards());
  $('#btn-open-logs').addEventListener('click', async () => {
    const btn = $('#btn-open-logs');
    const res = await api.openLogsDir();
    if (res.ok || !res.error) return;
    const orig = btn.textContent;
    btn.textContent = res.error;
    window.setTimeout(() => {
      btn.textContent = orig ?? t('btn.openLogs');
    }, 1600);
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
  $('#clipboard-import').addEventListener('click', async () => {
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
    } finally {
      btn.disabled = false;
    }
  });
  $('#clipboard-dismiss').addEventListener('click', () => hideClipboardBanner());
  api.rendererReady();
}

void main();
