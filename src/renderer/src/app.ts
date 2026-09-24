import { initSharedState } from './shared/context.js';
import { btnLabel, focusHeading, onAsync, svgIcon } from './shared/dom.js';
import { applyI18nAttrs, t, fmt, fmtOr, fmtPlural, tOr, isArenaGameType } from './shared/i18n.js';
import { contentFpVolatile as contentFp, makeRenderScheduler } from './shared/schedule.js';
import { sidebarStatusHsSlice } from './shared/statusFp.js';
import { maskedHttpOverlayUrl, snapshotFitsLimit } from '../../shared/settingsMeta.js';
import { activeTileLoader } from './shared/tileLoader.js';
import { buildCardRow, type CardRowOpts, type CardRowStyle } from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';
import { bindFatalHandlers, setRendererLogSink, showFatalBanner } from './shared/fatal.js';
import {
  appVersionLabel,
  cardPopPosition,
  cloudStatusDegraded,
  sceneI18nKey,
  statusProcessKind,
} from '../../shared/overlay.js';
import { errorText } from '../../shared/format.js';
import {
  initAppMatches,
  renderMatches,
  maybeRefetchMatches,
  refetchMatchesIfStale,
  bindMatchesEvents,
  getMatchesCache,
  filteredMatches,
  matchesSummaryReady,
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
  deckImportErrText,
} from './appDeckLib.js';
import {
  initAppBuilder,
  bindBuilderEvents,
  fillBuilderHeroSelect,
  refreshBuilderSearchForLang,
  renderBuilderList,
  renderBuilderStandardStaleHint,
} from './appBuilder.js';
import { initAppDeck, renderDeck, bindDeckEvents } from './appDeck.js';
import { renderMetaDecks } from './appMetaDecks.js';
import {
  applySkinIfChanged as applyLiveSkinIfChanged,
  onSkinImageFailed,
  onSystemSchemeChange,
  primeSkinFromCache,
} from './skin.js';
import { deepLink, initDeepLink } from './ui/deepLink.js';
import { bindSeg, labelSeg, syncSeg } from './ui/seg.js';
import {
  renderArchetypesRow,
  renderCloudStatsRow,
  renderLoopHealthRow,
  renderNetHealthRow,
  renderRestoreRow,
} from './ui/statusRows.js';
import { rankDetailText } from './ui/rankText.js';
import { hotkeyFailuresOf, hotkeyRowId, ingestText, ingestTip } from './ui/hostIssues.js';
import { memBgRatingText, renderSessionStrip } from './ui/sessionStrip.js';
import { cardsDownloadingText, cardsReadyRow } from './ui/cardsStatus.js';
import { userErrText } from './ui/errText.js';
import { installDisclosureMenus } from './ui/disclosure.js';
import { infoParagraph, showInfoDialog } from './ui/infoDialog.js';
import { openAbout } from './ui/about.js';
import { installTips, setTip } from './ui/tip.js';
import { toast, withButtonLoading, type ToastKind } from './ui/toast.js';
import { runRestoreData } from './ui/backup.js';
import {
  initAppSettings,
  renderSettings,
  bindSettingsEvents,
  bindPrivacyEvents,
  clearRevealedSettingFolds,
  composeSnapshot,
  hsPathRejectText,
  uiModePatch,
} from './appSettings.js';
import { refreshCounterModesLabels } from './settingsCounters.js';

let state: AppState | null = null;

/**
 * 本窗口的宿主桥（MainApi）：src/renderer/src/tauri/api.ts 的 shim。
 * 取桥在入口 app.entry.ts（shared/bridge.ts），经 createMainApp 注入；本模块 import 期
 * 不取桥、不碰 DOM，happy-dom 用例可带一份假桥加载它（D1-14）。
 */
let api!: MainApi;

/* ---------- OBS 浏览器源地址（拉取式） ---------- */
/** getHttpOverlayUrl 拉取结果缓存；服务未就绪/失败时为 null */
let httpOverlayUrl: string | null = null;
/** 上次拉取时的条件键（开关/就绪/端口）；变化才重新拉取 */
let httpOverlayUrlKey = '';
/** 拉取序号：丢弃乱序返回的旧结果 */
let httpOverlayUrlSeq = 0;

/** 开关/端口/就绪态变化时经 IPC 重新拉取浏览器源地址（失败显示空） */
function maybeRefetchHttpOverlayUrl(): void {
  if (!state) return;
  const ready = !!state.settings.httpOverlayEnabled && !!state.hs.httpOverlayReady;
  const key = `${ready ? 1 : 0}|${state.settings.httpOverlayPort ?? 0}`;
  if (key === httpOverlayUrlKey) return;
  httpOverlayUrlKey = key;
  const seq = ++httpOverlayUrlSeq;
  if (!ready) {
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
/**
 * 状态页上次 DOM 重建的内容指纹（其余标签页的指纹在各自模块内持有）。
 * `statusSidebar` 是它的子集口径：状态页不在前台时按这一份判重建（U6）。
 */
const lastFp = { status: '', statusSidebar: '' };

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;

/** 宿主错误原文 → 可见短因（IR2-E-35：EPERM / getaddrinfo / 完整路径不上屏，原文进悬停） */
const userErr = (raw: string): string => userErrText(raw, t);

/** 可见文案换成了短因时，把宿主原文补进悬停（IR2-E-35：诊断信息不丢，只是不上屏） */
function tipRaw(sel: string, raw: string | undefined): void {
  const el = document.querySelector<HTMLElement>(sel);
  const original = raw?.trim();
  if (!el || !original) return;
  const shown = (el.textContent ?? '').trim();
  if (shown.includes(original)) return;
  setTip(el, `${shown}\n${original}`);
}

/** 场景显示：locale 无 scene.X 键时回退「未知场景（{raw}）」而非裸英文枚举（键单源：shared/overlay.sceneI18nKey） */
function sceneLabel(raw?: string): string {
  const key = sceneI18nKey(raw);
  if (!raw) return t(key);
  return state?.i18n[key] ?? fmtOr('scene.unknown', 'Unknown scene ({raw})', { raw });
}

/**
 * 侧车读到的 SceneMgr.Mode 编号 → `scene.*` 键名（HDT / Firestone 的枚举；DRAFT = 10、
 * FRIENDLY = 8 与 hm-memory 的 SCENE_DRAFT 同表）。认不出的编号不上屏，只进悬停（IR-H2-07）。
 */
const MEM_SCENE_NAMES: Readonly<Record<number, string>> = {
  1: 'STARTUP',
  2: 'LOGIN',
  3: 'HUB',
  4: 'GAMEPLAY',
  5: 'COLLECTIONMANAGER',
  6: 'PACKOPENING',
  7: 'TOURNAMENT',
  8: 'FRIENDLY',
  10: 'DRAFT',
  13: 'ADVENTURE',
  16: 'BACON',
};

function memSceneName(scene: number | undefined): string {
  if (typeof scene !== 'number') return '';
  return MEM_SCENE_NAMES[scene] ?? '';
}

/** 游戏窗口模式 → 文案键（IR-H2-07：原先把宿主枚举 borderless / windowed 原样拼进中文界面） */
function hsWindowModeKey(mode: string | undefined): string {
  // 先归一成 string：`string | undefined` 是联合类型，switch-exhaustiveness-check 不认 default 兜 undefined
  switch (mode ?? '') {
    case 'windowed':
      return 'status.hsWindow.mode.windowed';
    case 'borderless':
      return 'status.hsWindow.mode.borderless';
    case 'fullscreen':
      return 'status.hsWindow.mode.fullscreen';
    default:
      return 'status.hsWindow.mode.unknown';
  }
}

/**
 * 用户手填的安装目录被主进程拒绝的原因码（F2-05 / IR-H2-08）；只在确实没找到炉石时才算数
 * （自动探测兜底找到了就是正常态）。
 */
function hsPathRejectedCode(): string {
  if (!state || state.hs.hsPath) return '';
  return state.hs.hsPathRejected ?? '';
}

/** 被拒原因 → 状态行 / 首启第 1 步的短句（带用户填的那条路径）；未知码按「不是炉石目录」说 */
function hsPathRejectedText(code: string): string {
  const path = state?.settings.hsPath ?? '';
  if (code === 'shape') return fmt('status.hsPathRejected.shape', { path });
  if (code === 'missing') return fmt('status.hsPathRejected.missing', { path });
  return fmt('status.hsPathRejected.notHs', { path });
}

/**
 * 没找到炉石时安装目录行的文案（IR-H2-08）：用户手动指定过、且被拒了，就说「已指定的目录不是
 * 炉石目录：D:\…」，不再一律「未找到」——那与他已经做过的操作矛盾。
 */
function hsPathMissingText(): string {
  const code = hsPathRejectedCode();
  return code ? hsPathRejectedText(code) : t('status.notFound');
}

/** 安装目录行 / 首启第 1 步的动作：被拒 →「重新选择」（直接弹目录选择）；未指定 →「手动指定」 */
function hsPathAct(): KvAct {
  return hsPathRejectedCode()
    ? { labelKey: 'act.repick', run: () => void repickHsPath() }
    : { labelKey: 'act.manualPath', run: goHsPathSetting, anchor: 'set-hspath' };
}

/** 「重新选择」：与设置页「浏览…」同一条 IPC（主进程校验并写设置），结果走 toast */
async function repickHsPath(): Promise<void> {
  try {
    const res = await api.pickHsInstallDir();
    if (res.ok) {
      toast('ok', fmt('settings.hsPath.picked', { path: res.path ?? '' }));
      return;
    }
    if (res.error === 'cancel') return;
    if (res.error === 'shape' || res.error === 'missing' || res.error === 'notHs') {
      toast(
        'err',
        fmt('settings.hsPath.rejectWithPath', {
          reason: hsPathRejectText(res.error),
          path: res.path ?? '',
        }),
      );
      return;
    }
    toast('err', SAVE_FAILED());
  } catch {
    toast('err', SAVE_FAILED());
  }
}

function applyI18n(): void {
  document.documentElement.lang = state?.lang ?? 'zh-CN';
  document.title = t('app.title');
  applyI18nAttrs(document);
  refreshCounterModesLabels();
  fillBuilderHeroSelect();
  // IR-E-11：组卡器草稿计数「0 / 30」、曲线标题与草稿行卡名（「移除」可访问名）走的是
  // 事件触发的重建，不在常规的按 state 渲染循环里，语言切换不会自动碰到它们
  renderBuilderList();
  // 搜索结果列表同理（卡名 / 职业后缀）：按新语言重查一次
  refreshBuilderSearchForLang();
}

/* ---------- 六态 / 图标 / 深链（FINAL-SPEC §4.1–4.3） ---------- */

/** 六态（§4.1）：状态类名单源，行类 / 胶囊 / 结论条共用 */
type StateKind = 'ok' | 'warn' | 'err' | 'info' | 'sample' | 'unknown';
const STATE_KINDS: readonly StateKind[] = ['ok', 'warn', 'err', 'info', 'sample', 'unknown'];
/** 六态 → 图标 id（必须是 icons.svg 里真实存在的 symbol） */
const STATE_ICON: Record<StateKind, string> = {
  ok: 'i-ok-f',
  warn: 'i-warn-f',
  err: 'i-err-f',
  info: 'i-info-f',
  sample: 'i-sample-f',
  unknown: 'i-unknown',
};
/** 只有这三态给值文字上色：ok 行图标绿但文字不变色，避免满屏绿（§4.1） */
const COLORED_VALUE: readonly StateKind[] = ['warn', 'err', 'unknown'];

/** 旧 setV 的 cls 参数（''/'ok'/'warn'/'err'）收窄为六态；无状态的说明行按 info 处理 */
function stateKind(cls?: string): StateKind {
  return (STATE_KINDS as readonly string[]).includes(cls ?? '') ? (cls as StateKind) : 'info';
}

/** 图标节点；单源：shared/dom.svgIcon */
const mkIcon: (iconId: string, cls?: string) => SVGSVGElement = svgIcon;

/** 换掉既有 `<svg class="ic">` 里的 `<use href>`；节点缺失时静默跳过（旧 HTML / 独立面板窗） */
function setIcon(svg: Element | null | undefined, iconId: string): void {
  const use = svg?.querySelector('use');
  if (!use) return;
  use.setAttribute('href', `#${iconId}`);
}

/** 写六态类：先摘掉其余五个再加，`hidden` / `kv` / `card` 等其它类不动（tokens.css 据此派生 --st 系列） */
function setStateClass(el: Element | null | undefined, kind: StateKind | ''): void {
  if (!el) return;
  for (const k of STATE_KINDS) if (k !== kind) el.classList.remove(k);
  if (kind) el.classList.add(kind);
}

/** 状态行 / 引导行的修复动作（§4.2 N14 分派表）：文案键 + 点击行为 */
interface KvAct {
  labelKey: string;
  run: () => void;
  /**
   * 动作深链到的设置行 id（有才写）：结论条按「目标」去重（IR2-E-16）——行动作已经去往某一
   * 设置行时，不再补一颗去同一处的「去设置」
   */
  anchor?: string;
}

/** `.btn.ghost` + 内层 `<span>`（图标槽结构，btnLabel 兼容）；data-i18n 让换语言自动跟上 */
function mkActButton(act: KvAct): HTMLButtonElement {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn ghost';
  const label = document.createElement('span');
  label.dataset.i18n = act.labelKey;
  label.textContent = t(act.labelKey);
  btn.append(label);
  btn.addEventListener('click', act.run);
  return btn;
}

/** 一行的修复动作：多数一个，少数两个（如 log.config 写失败的「重试 / 复制配置」，F2-01） */
type KvActs = KvAct | readonly KvAct[] | null;

/**
 * 各行 `.kv-act` 上挂的修复动作（按 `.v` 的 id 记）：结论条在 err 态复用第一条 err 行的动作
 * （IR-H-07 / D2-30 #7：此前结论条恒以「预览悬浮层」为主按钮，与错误无关）。
 */
const rowActs = new Map<string, readonly KvAct[]>();

/** 填 `.kv-act` 插槽；传 null 清空。行或插槽不存在时跳过（铁律 5） */
function setKvAct(row: Element | null | undefined, act: KvActs): void {
  const slot = row?.querySelector<HTMLElement>('.kv-act');
  if (!slot) return;
  slot.textContent = '';
  if (!act) return;
  for (const one of Array.isArray(act) ? act : [act as KvAct]) slot.append(mkActButton(one));
}

/* ---------- 侧栏导航分模式（uiMode） ---------- */

/**
 * 普通模式保留的侧栏页：主页 / 卡组 / 战绩 + 设置。卡组库（组卡器与它同页）只给专家——
 * 被深链点名时例外，就地露出（见 decklibNamed，D1-12）。
 * 用白名单而不是黑名单：以后新增的页默认不在普通模式露出，要露出得显式登记进来——
 * 漏登记只是少一项，错漏进来则违背「普通模式只留必需」的初衷。
 */
const NORMAL_NAV_TABS: readonly string[] = ['status', 'deck', 'matches', 'settings'];

/**
 * 竞技场上下文一经出现就留到本次会话结束。
 * 证据本身是会消失的（战绩缓存分页/筛选/主播模式清空、赛季窗口翻篇、对局结束），
 * 侧栏项跟着时有时无比多显示一项更糟，所以只升不降。
 */
let arenaTabSeen = false;

/**
 * 卡组库在普通模式下被深链点名（悬浮层「切换卡组 → 打开卡组库」）后就地露出，本会话保留
 * （D1-12，与 U1「深链就地露出」、竞技场「被点名即算上下文」同口径）。此前落回状态页、
 * 没有任何说明——空库时弹层唯一的出路就是这条链接。
 */
let decklibNamed = false;

/** 有没有「这个人玩竞技场」的现成信号；只读 state 与已加载的战绩缓存，不额外发 IPC */
function hasArenaContext(): boolean {
  if (!state) return false;
  const hs = state.hs;
  // 全量轮次数：主进程随 arenaRuns 记忆化下发，不限赛季窗口，也不需要打开竞技场页。
  // 这是首选信号——下面几条都是有窗口 / 有时效的，单靠它们会漏掉「上个赛季玩过」的人。
  if ((hs.arenaRunsTotal ?? 0) > 0) return true;
  // 本赛季轮次数：旧主进程（或 arenaStore 未就绪）没有上面那个字段时的兜底
  if ((hs.arenaSeason?.games ?? 0) > 0) return true;
  // 正在轮抽：三选一评分 / Arena.log 的 SetDraftMode / 内存侧车读到的候选，任一即可
  if (hs.arenaOffer || hs.arenaDraftMode) return true;
  if ((hs.memReader?.arenaChoices?.length ?? 0) > 0) return true;
  // 正在打竞技场
  if (isArenaGameType(state.game.gameType)) return true;
  // 已加载的战绩里有竞技场对局：历史比赛季窗口长时的兜底（缓存只有当前页，故只作补充信号）
  return getMatchesCache().some((m) => isArenaGameType(m.gameType));
}

/** 某个侧栏页在当前模式下该不该出现 */
function navTabVisible(tab: string): boolean {
  const normal = state ? state.settings.uiMode !== 'expert' : true; // 缺 state 时按普通
  if (!normal) return true;
  if (tab === 'arena') {
    if (!arenaTabSeen && hasArenaContext()) arenaTabSeen = true;
    return arenaTabSeen;
  }
  if (tab === 'decklib' && decklibNamed) return true;
  return NORMAL_NAV_TABS.includes(tab);
}

/** 上次应用的导航显隐指纹；模式或竞技场可见性没变就不动 DOM */
let lastNavFp = '';
/** 重入闸：本函数可能回调 activateTab，而 activateTab 也会回调本函数 */
let navSyncing = false;

/** 侧栏项按模式显隐；藏掉的正好是当前页时落回主页 */
function syncNavVisibility(): void {
  if (!state || navSyncing) return;
  const normal = state.settings.uiMode !== 'expert';
  const fp = `${normal ? 'n' : 'e'}|${navTabVisible('arena') ? '1' : '0'}|${decklibNamed ? '1' : '0'}`;
  if (fp === lastNavFp) return;
  lastNavFp = fp;
  navSyncing = true;
  let activeHidden = false;
  try {
    // 只认 [data-tab]：设置页左栏那七枚 .nav-btn 是 [data-group]，扫到它们会把整栏藏掉
    document.querySelectorAll<HTMLElement>('.nav-btn[data-tab]').forEach((btn) => {
      const show = navTabVisible(btn.dataset.tab ?? '');
      btn.classList.toggle('hidden', !show);
      if (!show && btn.classList.contains('active')) activeHidden = true;
    });
  } finally {
    navSyncing = false;
  }
  // 专家→普通时人可能正停在卡组库：那个 tab 已经看不见了，落回主页
  if (activeHidden) activateTab('status');
}

/** 切页：导航点击 / 深链 / 健康胶囊共用；`aria-current="page"` 与 `.active` 同步（§5.1） */
function activateTab(want: string): void {
  // 目标页当前不在侧栏时先收口：竞技场是「有上下文才出现」，被点名（深链 / 程序化切页）
  // 就算上下文，就地点亮；卡组库在普通模式下被点名同样就地露出（D1-12）。其余不认的页落回
  // 主页，免得停在看不见的 tab 上。
  if ((want === 'arena' || want === 'decklib') && !navTabVisible(want)) {
    if (want === 'arena') arenaTabSeen = true;
    else decklibNamed = true;
    syncNavVisibility();
  }
  const tab = navTabVisible(want) ? want : 'status';
  // 切 tab 先收起悬停大图：原 tab 隐藏后不会触发 mouseout，大图会残留在新 tab 上
  hideCardPop();
  // 上一次深链在普通模式下临时露出的折叠组到此为止；本次深链要露的那组在 rAF 里重新露
  clearRevealedSettingFolds();
  // 同样只认 [data-tab]：设置页左栏那七枚 [data-group] 的 .active / aria-current
  // 由 appSettings.markNav 维护，这里扫到它们只会把高亮抹掉。
  document.querySelectorAll<HTMLElement>('.nav-btn[data-tab]').forEach((b) => {
    const on = b.dataset.tab === tab;
    b.classList.toggle('active', on);
    if (on) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  });
  document.querySelectorAll('.tab').forEach((s) => s.classList.remove('active'));
  document.getElementById(`tab-${tab}`)?.classList.add('active');
  const content = document.getElementById('content');
  if (content) content.scrollTop = 0;
  if (tab === 'decklib' && deckLibLoadState() !== 'ready') void reloadDeckLib();
  if (tab === 'arena') void maybeRefetchArena(true);
  // 战绩页不可见期间攒下的刷新（IR2-H-05）
  if (tab === 'matches') refetchMatchesIfStale();
  // 隐藏期间跳过的更新，切回该 tab 时按指纹补渲染
  renderActivePanels();
}

/**
 * 悬浮层 notify 的附带动作（F2-02）：锁定后工具条整体隐藏，热键又只管整层显隐——
 * 锁定 toast 必须自带「解锁」，否则普通模式用户只剩托盘这一条路。
 */
function overlayNotifyOptions(key: string): Parameters<typeof toast>[2] {
  if (key !== 'tools.lockedToast') return {};
  return {
    action: {
      label: t('act.unlock'),
      onClick: () => void writeSetting({ clickThroughLocked: false }),
    },
  };
}

/** 悬浮层 notify 的 kind 收窄（IPC 来的是裸 string） */
function toToastKind(kind: string): ToastKind {
  return (STATE_KINDS as readonly string[]).includes(kind) ? (kind as ToastKind) : 'info';
}

/* ---------- 皮肤注入点（§7.5「主窗」：render 循环 + 设置指纹守卫） ---------- */

/** 主窗注入点：指纹守卫（键表与系统深浅色、宿主一起）单源在 skin.applySkinIfChanged */
function applySkinIfChanged(): void {
  if (!state) return;
  applyLiveSkinIfChanged({ ...state.settings, overlayOpacity: state.settings.overlayOpacity });
}

/* ---------- 反馈通道（§4.3 四通道） ---------- */

/** 正常路径走 toast；没有 toast 宿主（旧 HTML）时降级为按钮文案闪烁 */
function statusFail(btn: HTMLElement | null, message: string): void {
  if (document.getElementById('toast-host')) {
    toast('err', message);
    return;
  }
  if (btn) flashStatusButton(btn, message);
}

const SAVE_FAILED = (): string => tOr('settings.saveFailed', 'Failed to save setting');

/** 设置写入 + 失败 toast；返回是否成功 */
async function writeSetting(patch: Partial<AppSettings>): Promise<boolean> {
  try {
    const res = await api.setSetting(patch);
    if (!res.ok) toast('err', SAVE_FAILED());
    return res.ok;
  } catch {
    toast('err', SAVE_FAILED());
    return false;
  }
}

/**
 * 「我已重启」：让主进程当场探一次炉石进程并重跑 log.config 自检，再拉 state 并强制重建状态页。
 * F2-01 起主进程按「炉石进程创建时间 vs 写入时间」判定是否仍需重启——文件已合规不再算数，
 * 没真重启就点不会变绿；真重启之后即便不点，下一拍进程探测也会自动清掉。
 */
async function recheckStatus(): Promise<void> {
  try {
    await api.recheckLogConfig();
  } catch {
    // 重算失败不挡住后面的刷新：下面的 getState 至少能把其它状态刷新一遍
  }
  try {
    const next = await api.getState();
    if (!state || next.seq >= state.seq) state = next;
  } catch {
    toast('err', SAVE_FAILED());
    return;
  }
  // 强制重建：两份指纹都要清，否则不在状态页时按子集判重会把这次刷新吃掉
  lastFp.status = '';
  lastFp.statusSidebar = '';
  render();
  // 「需要重启」由 Rust 按进程创建时间判定：仍为真说明当前这个炉石就是写入前开的那个（F2-01）
  if (state?.hs.logConfigError)
    toast('err', fmt('logConfig.error', { err: userErr(state.hs.logConfigError) }));
  else if (state?.hs.logConfigChanged) toast('warn', t('logConfig.stillPending'));
  // IR-H-06：`logConfig.ok` 是状态行里的短值（「正常」），拿来单独当 toast 正文时看不出
  // 是哪件事正常——重探成功换一句完整话，状态行继续用短值
  else toast('ok', t('logConfig.recheckOk'));
}

/** 侧车「重试」：关掉再打开内存侧车，触发主进程重新附加 */
async function retryMemoryReader(): Promise<void> {
  if (!(await writeSetting({ memoryReaderEnabled: false }))) return;
  await writeSetting({ memoryReaderEnabled: true });
}

/* ---------- 状态页汇总（§5.2 ②③④ + §5.1 侧栏胶囊） ---------- */

interface HealthCounts {
  err: number;
  warn: number;
  /** unknown 行数（如「本地玩家未识别」：整局事件不可信、本局不记战绩） */
  unknown: number;
  /** 可见的 err 行（页面顺序）：结论条在首启旅程展开时要剔掉旅程已列出的行（IR2-E-16） */
  errRows: readonly ErrRowSummary[];
  /** 结论条 / 侧栏胶囊要复述的那条 err 行（按 ERR_PRIORITY 取；无 err 为 null，F2-03） */
  firstErr: ErrRowSummary | null;
  /** 没有 err 时结论条复述的那条 warn 行（IR2-E-18：此前 warn 态只给计数不给原因） */
  firstWarn: ErrRowSummary | null;
  /** 没有 err / warn 时结论条复述的那条 unknown 行（IR-E-12；IR2-E-18 起排在 warn 之后） */
  firstUnknown: ErrRowSummary | null;
}

/** 一条 err 行的摘要：行 id（`.v` 的 id）、行名（`.k`）、短因（`.v` 的文案） */
interface ErrRowSummary {
  id: string;
  row: string;
  reason: string;
}

/**
 * 结论条复述哪条 err（F2-03）：安装目录 → 独占全屏 → 日志配置 → 存档，其余按页面顺序。
 * 此前结论条只看 err 计数，独占全屏 / 热键冲突 / 衍生关系失败都被说成「未找到炉石」，
 * 把人引去改一个本来正确的安装目录。
 */
const ERR_PRIORITY: readonly string[] = ['st-hspath', 'st-hswindow', 'st-logconfig', 'st-store'];

function pickFirstErr(rows: readonly ErrRowSummary[]): ErrRowSummary | null {
  for (const id of ERR_PRIORITY) {
    const hit = rows.find((r) => r.id === id);
    if (hit) return hit;
  }
  return rows[0] ?? null;
}

/**
 * 组标题上的计数（IR2-E-18）：错误与待处理分开说——此前 err 与 warn / unknown 一律「N 项注意」
 * （英文「N to check」），2 条错误的组头与 2 条进行中提示读起来一样。复数走 `.one`。
 */
function groupAttentionText(err: number, pending: number): string {
  if (!err && !pending) return t('status.normal');
  const parts: string[] = [];
  if (err) parts.push(fmtPlural('status.health.errors', err));
  if (pending) parts.push(fmt('status.health.pending', { n: pending }));
  return parts.join(' · ');
}

/**
 * 扫描四组里可见的 `.kv`：err / warn 计入健康度，unknown 计入「需注意」。
 * 读 DOM 而不是在 setV 里累加，是为了让「行被隐藏」这件事只有一个真相来源。
 *
 * 行态 → 计入口径（IR2-E-18）：进行中类（卡库首次下载、日志追赶、卡库后台更新 / 等待数据源）记 info，
 * 不计入；数据降级（卡库落后且连不上 / 更新失败）至少 warn；只有核心链路出错才 err。
 */
function summarizeStatusRows(): HealthCounts {
  let err = 0;
  let warn = 0;
  let unknown = 0;
  const errRows: ErrRowSummary[] = [];
  const warnRows: ErrRowSummary[] = [];
  const unknownRows: ErrRowSummary[] = [];
  const summaryOf = (kv: HTMLElement): ErrRowSummary => {
    const v = kv.querySelector<HTMLElement>('.v');
    return {
      id: v?.id ?? '',
      row: (kv.querySelector('.k')?.textContent ?? '').trim(),
      reason: (v?.textContent ?? '').trim(),
    };
  };
  document.querySelectorAll<HTMLElement>('#tab-status .st-group').forEach((group) => {
    let groupErr = 0;
    let groupPending = 0;
    group.querySelectorAll<HTMLElement>('.kv').forEach((kv) => {
      if (kv.classList.contains('hidden')) return;
      if (kv.classList.contains('err')) {
        err++;
        groupErr++;
        errRows.push(summaryOf(kv));
      } else if (kv.classList.contains('warn')) {
        warn++;
        groupPending++;
        warnRows.push(summaryOf(kv));
      } else if (kv.classList.contains('unknown')) {
        unknown++;
        groupPending++;
        unknownRows.push(summaryOf(kv));
      }
    });
    const normal = group.querySelector<HTMLElement>(':scope > h2 .normal');
    if (normal) normal.textContent = groupAttentionText(groupErr, groupPending);
  });
  return {
    err,
    warn,
    unknown,
    errRows,
    firstErr: pickFirstErr(errRows),
    firstWarn: warnRows[0] ?? null,
    firstUnknown: unknownRows[0] ?? null,
  };
}

/**
 * err 态的结论条文案（§5.2 ② / F2-03）：安装目录报错仍用「未找到炉石 · 请在设置中指定安装目录」
 * （它自带去向）；其余复述第一条 err 行「{行名}：{短因}」，多条时带总数。
 */
function heroErrText(health: HealthCounts, first: ErrRowSummary | null): string {
  // 用户手填的目录被拒（IR-H2-08）时不能再叫人「去设置中指定安装目录」——他指定过了；
  // 改复述这一行（「炉石安装目录：已指定的目录不是炉石目录：…」）
  if (!first || (first.id === 'st-hspath' && !hsPathRejectedCode())) return t('status.hero.err');
  const vars = { row: first.row, reason: first.reason };
  return health.err > 1
    ? fmtPlural('status.hero.errRows', health.err, vars)
    : fmt('status.hero.errRow', vars);
}

/**
 * 没有 err 时的结论条文案（IR2-E-18）：与 err 态同式复述首条待处理行（warn 优先于 unknown），
 * 多条时带总数——此前 warn 态只给「有 N 项需要处理」、不说是什么，优先级更低的 unknown 反倒复述原因。
 */
function heroPendingText(health: HealthCounts): string {
  const row = health.firstWarn ?? health.firstUnknown;
  if (!row) return t('status.hero.ok');
  const n = health.warn + health.unknown;
  const vars = { row: row.row, reason: row.reason };
  return n > 1 ? fmtPlural('status.hero.warnRows', n, vars) : fmt('status.hero.errRow', vars);
}

/** 侧栏胶囊的 err 文案：安装目录报错说「未找到炉石」，其余只报错误条数（F2-03） */
function pillErrText(health: HealthCounts): string {
  if (health.firstErr?.id === 'st-hspath' && !hsPathRejectedCode()) return t('status.health.err');
  return fmtPlural('status.health.errors', health.err);
}

/** 汇总档位：unknown 与 warn 同档（IR-E-12：「本地玩家未识别」时结论条 / 胶囊不能仍全绿） */
function healthKind(health: HealthCounts): StateKind {
  return health.err ? 'err' : health.warn || health.unknown ? 'warn' : 'ok';
}

/** 首启旅程卡第 1–3 步逐条列出的状态行（错误原因与修复按钮都在旅程卡上） */
const JOURNEY_ROW_IDS: readonly string[] = ['st-hspath', 'st-logconfig', 'st-cards'];

/** 首启旅程卡此刻的样子：展开着没有、五步里就绪了几步 */
interface JourneyInfo {
  active: boolean;
  ready: number;
}

/**
 * 健康总览结论条（§5.2 ②）。
 *
 * IR2-E-16：首启旅程卡展开时，安装目录 / 日志配置 / 卡牌数据三行的错误与修复按钮已经在旅程卡上
 * （状态行里也有一份）——结论条再复述一遍就是一屏三颗「重新选择」。这三行之外的错误照常复述；
 * 错误全在旅程卡上时，结论条只说「就绪 n / 5，按上方步骤完成」，不再挂修复按钮。
 */
function renderStatusHero(health: HealthCounts, journey: JourneyInfo): void {
  const hero = document.querySelector<HTMLElement>('.status-hero');
  if (!hero) return;
  const kind = healthKind(health);
  setStateClass(hero, kind);
  setIcon(hero.querySelector(':scope > .ic'), STATE_ICON[kind]);
  const rows = journey.active
    ? health.errRows.filter((r) => !JOURNEY_ROW_IDS.includes(r.id))
    : health.errRows;
  const first = health.err ? pickFirstErr(rows) : null;
  const journeyOnly = health.err > 0 && !first;
  layoutHeroActions(first);
  const lead = document.getElementById('status-hero-lead');
  if (!lead) return;
  const text = journeyOnly
    ? fmt('status.hero.journey', { n: journey.ready })
    : health.err
      ? heroErrText(health, first)
      : heroPendingText(health);
  lead.textContent = text;
  // 复述的短因可能很长（存档问题会串起多条）：单行省略，悬停看全文
  setTip(lead, text);
}

/**
 * 结论条右侧常驻三颗（规范 §5.2「右三按钮」：预览 / 刷新卡牌数据 / 打开日志目录），
 * 其余（备份目录 / 导出诊断包 / 从备份恢复）进「更多」菜单（D2-30 #7：此前 6 颗平铺，1000 宽折两行）。
 * 收成 3 颗后按钮行仍可能放不下（820 宽、英文、错误态长文案）：这时由 CSS 把按钮行整体折到第二行，
 * 文案保持完整（IR2-E-01，components-main.css `.status-hero`），不再压缩文案给按钮让位。
 */
const HERO_STATIC_IDS: readonly string[] = [
  'btn-preview',
  'btn-refresh-cards',
  'btn-open-logs',
  'btn-open-backups',
  'btn-export-diagnostics',
  'btn-restore-data',
];
const HERO_MAX_ACTIONS = 3;

/** err 行 → 「去设置」落到哪一行；没登记的（没有设置项可改）结论条不补「去设置」（IR2-E-27） */
const ERR_SETTING_ANCHOR: Readonly<Record<string, string>> = {
  'st-hspath': 'set-hspath',
  'st-hotkey': 'set-hotkey',
  'st-obs': 'set-obs-password',
  'st-twitch': 'set-twitch-oauth',
  'st-http-overlay': 'set-http-overlay',
  'st-http-token': 'set-http-overlay',
  // 内存读取 / 云统计 / 衍生关系 / 更新检查的失败按 warn 计、不会成为 err 行（IR2-G-02），不再登记
  'st-cards': 'set-proxy-mode',
  'st-autolaunch': 'set-autolaunch',
};

/**
 * 结论条的主动作：最多 3 个，其余进「更多」（D2-30 #7）。
 * err 态：先放复述的那条 err 行自己的修复动作（行上已有的 act 复用，IR-H-07），该行在
 * ERR_SETTING_ANCHOR 里登记了设置行时再补「去设置」（IR2-E-27），剩下的名额才轮到常驻三颗；
 * ok / warn 态（以及错误全在首启旅程卡上时）就是常驻三颗。
 * 「去设置」按目标去重（IR2-E-16）：行动作已经深链到同一设置行（「手动指定」= 设置页安装目录行）
 * 时不再补——此前「未找到炉石」态「手动指定」「去设置」两颗按钮跳到同一锚点。
 */
function layoutHeroActions(first: ErrRowSummary | null): void {
  const row = document.querySelector<HTMLElement>('.status-hero > .btn-row');
  const more = document.getElementById('status-hero-more') as HTMLDetailsElement | null;
  const menu = more?.querySelector<HTMLElement>('.menu');
  if (!row || !more || !menu) return;
  row.querySelectorAll('[data-hero-fix]').forEach((el) => el.remove());
  const fixes: HTMLElement[] = [];
  if (first) {
    const acts: KvAct[] = [...(rowActs.get(first.id) ?? [])];
    // 只有登记了对应设置行的错误才补「去设置」（IR2-E-27）：日志摄入、存档、追踪线程这类
    // 没有设置项可改的错误，此前补一颗只会跳到设置页顶；已有行动作深链到同一行时也不补（IR2-E-16）
    const anchor = ERR_SETTING_ANCHOR[first.id];
    const covered = acts.some(
      (a) => a.labelKey === 'act.goSettings' || (!!anchor && a.anchor === anchor),
    );
    if (anchor && !covered) {
      acts.push({ labelKey: 'act.goSettings', run: () => deepLink('settings', anchor), anchor });
    }
    acts.forEach((act, i) => {
      const btn = mkActButton(act);
      btn.className = i === 0 ? 'btn primary' : 'btn';
      btn.dataset.heroFix = '1';
      fixes.push(btn);
    });
  }
  const statics = HERO_STATIC_IDS.map((id) => document.getElementById(id)).filter(
    (el): el is HTMLElement => !!el,
  );
  const ordered = [...fixes, ...statics];
  ordered.forEach((btn, i) => {
    const inMenu = i >= HERO_MAX_ACTIONS;
    btn.classList.toggle('item', inMenu);
    if (inMenu) btn.setAttribute('role', 'menuitem');
    else btn.removeAttribute('role');
    // err 态的主按钮是修复动作：预览退回次要样式，免得同一行两颗 primary；
    // 没有修复动作可放（IR2-E-27 不再硬补「去设置」）时预览照旧是主按钮
    if (fixes.length && !btn.dataset.heroFix && btn.classList.contains('primary')) {
      btn.classList.remove('primary');
      btn.classList.add('secondary');
    }
    if (inMenu) menu.append(btn);
    else row.insertBefore(btn, more);
  });
  more.classList.toggle('hidden', ordered.length <= HERO_MAX_ACTIONS);
  if (ordered.length <= HERO_MAX_ACTIONS) more.open = false;
}

/** 今日会话指标条（§5.2 ④）：首格 W-L 大数 + 副行场数，三个 mini 格无数据写「—」（ui/sessionStrip） */
function renderSessionMetrics(): void {
  if (!state) return;
  // IR-B-06：两桶都有时按当前对局的 GameType 选单人 / Duo 桶
  // IR-E-12：关掉「今日会话」时副行写「今日会话已关闭」，不再把「已关闭」说成「还没有对局记录」
  renderSessionStrip(
    state.settings.showSession ? (state.session ?? null) : null,
    state.game.gameType,
    !state.settings.showSession,
  );
}

/** 侧栏健康胶囊 / 就绪进度（§5.1）：旅程未完成时胶囊让位给 `.readiness` */
function syncSidebarHealth(health: HealthCounts, readySteps: number): void {
  const onboarding = !!state && !state.settings.onboardingDone;
  const pill = document.getElementById('health-pill');
  if (pill) {
    pill.classList.toggle('hidden', onboarding);
    const kind = healthKind(health);
    setStateClass(pill, kind);
    setIcon(pill.querySelector('.ic'), STATE_ICON[kind]);
    const text = health.err
      ? pillErrText(health)
      : health.warn || health.unknown
        ? fmt('status.health.pending', { n: health.warn + health.unknown })
        : t('status.health.ok');
    const txt = pill.querySelector<HTMLElement>('.txt');
    if (txt) txt.textContent = text;
    setTip(pill, text);
  }
  const readiness = document.querySelector<HTMLElement>('.readiness');
  if (!readiness) return;
  readiness.classList.toggle('hidden', !onboarding);
  if (!onboarding) return;
  const txt = readiness.querySelector<HTMLElement>('.txt');
  if (txt) txt.textContent = fmt('status.readiness', { n: readySteps });
  const bar = readiness.querySelector<HTMLElement>('.readiness-bar > i');
  if (bar) bar.style.width = `${Math.round((readySteps / 5) * 100)}%`;
}

/* ---------- 更新横幅（§4.3 Banner / §4.2 版本更新可用） ---------- */

function syncUpdateBanner(): void {
  const banner = document.getElementById('update-banner');
  if (!banner || !state) return;
  const version = state.hs.updateAvailable ?? '';
  const show = !!version && state.settings.lastSeenVersion !== version;
  const dot = document.getElementById('btn-update-dot') as HTMLButtonElement | null;
  dot?.classList.toggle('hidden', !show);
  if (dot && show) {
    const label = fmt('status.updateAvailable', { v: version });
    dot.setAttribute('aria-label', label);
    setTip(dot, label);
  }
  banner.classList.toggle('hidden', !show);
  if (!show) return;
  const text = document.getElementById('update-banner-text');
  if (text) text.textContent = fmt('status.updateAvailable', { v: version });
}

/* ---------- 就绪旅程 #onboard-card（§5.2「就绪旅程」） ---------- */

/**
 * 界面模式 → 设置补丁（§5.2 第 5 步）。口径单源在 shared/uiMode.ts，包装也只有一份
 * （IR-E-22）：设置页那个开关与这里都吃 appSettings.uiModePatch——counterModes 以
 * 「state ⊕ 待确认层」为底（settingsCounters.counterModeValue），此前这里叠待确认层、
 * 设置页那份不叠。`uiMode` 本身由调用方另写，这里只取被改写的模块键。
 * 助手类区块在普通模式下由渲染层直接不出，这里只把「模块」开关调到相称的位置
 * （IR2-G-03 用户裁决：选专家即一键打开全部模块）。
 */
function uiModeSettings(mode: AppSettings['uiMode']): Partial<AppSettings> {
  const { uiMode: _mode, ...changes } = uiModePatch(mode);
  return changes;
}

/**
 * `onboardingStep` 里记两件互相独立的事（IR-E-06）：第 4 步「悬浮层预览」与第 5 步「选档」。
 * 此前两步共用一个递增计数（预览 = ≥4、选档 = 5），直接在第 5 步选档就写 5，第 4 步随之变绿、
 * 五步全绿后折叠——从没打开过预览。Rust 侧只把它夹在 0–5 的整数里，不解释含义，
 * 所以不加新键，用这三个值编码两位：
 *   4 = 只完成预览（旧值原义）、3 = 只选了档（新）、5 = 两步都完成（旧值：旧数据里的 5 一律按两步都完成读，R2）。
 */
const STEP_PREVIEW_ONLY = 4;
const STEP_MODE_ONLY = 3;
const STEP_BOTH = 5;

function onboardFlags(step: number): { preview: boolean; mode: boolean } {
  return {
    preview: step === STEP_PREVIEW_ONLY || step === STEP_BOTH,
    mode: step === STEP_MODE_ONLY || step === STEP_BOTH,
  };
}

function onboardStepValue(flags: { preview: boolean; mode: boolean }): number {
  if (flags.preview && flags.mode) return STEP_BOTH;
  if (flags.preview) return STEP_PREVIEW_ONLY;
  return flags.mode ? STEP_MODE_ONLY : 0;
}

/**
 * 写模式；首次引导时才改写既有设置（模块开关 / 计数器表，与设置页开关同一份补丁），并把被改动键的
 * 旧值存进 prevSettingsSnapshot 的 `mode` 一类（≤16KB）。IR2-G-03 用户裁决：回到 r7 之前的口径。
 */
async function applyUiMode(raw: string, btn: HTMLButtonElement | null): Promise<void> {
  if (!state) return;
  if (raw !== 'normal' && raw !== 'expert') return;
  const mode: AppSettings['uiMode'] = raw;
  const settings = state.settings;
  // 只点亮第 5 步；第 4 步（预览）是否完成照旧由它自己的条件决定（IR-E-06）
  const onboardingStep = onboardStepValue({
    preview: onboardFlags(settings.onboardingStep).preview || markedPreview,
    mode: true,
  });
  const patch: Partial<AppSettings> = { uiMode: mode, onboardingStep };
  if (!settings.onboardingDone) {
    const changes = uiModeSettings(mode);
    Object.assign(patch, changes);
    // IR-E-02 → IR2-G-25：写进快照槽位的 `mode` 一类，皮肤画廊「恢复上一个」的 `skin` 一类原样保留
    // （appSettings.composeSnapshot 单源）——此前单槽，选一次皮肤就把这里的快照冲掉
    const snapshot: Record<string, unknown> = {};
    for (const key of Object.keys(changes) as (keyof AppSettings)[]) snapshot[key] = settings[key];
    const json = composeSnapshot(settings.prevSettingsSnapshot, 'mode', snapshot);
    // 上限 16 KB，按 UTF-8 字节计、与 Rust 净化同口径（IR-G1c-09）；超了就不写，宁可不能回滚，
    // 但要让用户知道「恢复上次设置」这次不可用
    if (json !== null && snapshotFitsLimit(json)) patch.prevSettingsSnapshot = json;
    else
      toast(
        'warn',
        tOr(
          'toast.snapshotTooLarge',
          'Too many settings changed to keep an undo snapshot this time',
        ),
      );
  }
  await withButtonLoading(btn, async () => {
    await writeSetting(patch);
  });
}

/** 引导档位分段的取值口径：`data-level`（其余分段用 `data-value`） */
const uiModeLevel = (item: HTMLElement): string => item.dataset.level ?? '';

/**
 * 第 5 步 `.seg` 的选中态（CSS 认 aria-checked）。本步没做之前两项都不选中（IR2-G-11）：
 * 出厂 `uiMode = normal`，此前「普通」一上来就高亮、左侧也写「普通」，看着像已经选过，
 * 就绪条却停在 4/5，要再点一次已选中的项才算完成。
 */
function syncUiModeSeg(): void {
  const seg = document.getElementById('onboard-ui-mode');
  if (!seg || !state) return;
  const chosen = onboardFlags(state.settings.onboardingStep).mode;
  syncSeg(seg, chosen ? state.settings.uiMode : '', uiModeLevel);
}

interface OnboardStep {
  done: boolean;
  err: boolean;
  loading: boolean;
  text: string;
  act: KvAct | null;
}

/** 预览步骤的本地进度：曾打开又关掉 / 曾进入对局即算完成，落盘到 onboardingStep（编码见 onboardFlags） */
let previewOpenSeen = false;
/** 本会话已发出「预览完成」写入（回流前不重复写） */
let markedPreview = false;

function markPreviewDone(): void {
  if (!state || state.settings.onboardingDone) return;
  const flags = onboardFlags(state.settings.onboardingStep);
  if (flags.preview || markedPreview) return;
  markedPreview = true;
  // 保留「已选档」那一位：只加上预览这一位
  void api
    .setSetting({ onboardingStep: onboardStepValue({ preview: true, mode: flags.mode }) })
    .catch(() => {
      // 进度记录失败不打扰用户：下次满足条件会再写一次
      markedPreview = false;
    });
}

function trackPreviewProgress(): void {
  if (!state) return;
  const s = state.settings;
  // 总开关关着时预览什么也不出现（宿主 overlay_should_show 先看总开关），开过也不算看过（IR2-G-12）
  if (s.overlayPreview && s.overlayEnabled) previewOpenSeen = true;
  else if (previewOpenSeen && !s.overlayPreview) markPreviewDone();
  if (state.game.inGame) markPreviewDone();
}

function previewStepDone(): boolean {
  if (!state) return false;
  return (
    onboardFlags(state.settings.onboardingStep).preview ||
    state.game.inGame ||
    (previewOpenSeen && !state.settings.overlayPreview)
  );
}

/** 五步完成态全部由现有 state 推导（§5.2） */
function onboardStepModels(): OnboardStep[] {
  if (!state) return [];
  const hs = state.hs;
  const db = state.cardsDb;
  const hsPathOk = !!hs.hsPath;
  const logErr = !!hs.logConfigError;
  const logChanged = !!hs.logConfigChanged;
  const logSilent = !logErr && !logChanged && !!hs.logsSilent;
  const hsPathRejected = !hsPathOk && !!hsPathRejectedCode();
  return [
    {
      done: hsPathOk,
      err: !hsPathOk,
      loading: false,
      // 手填的目录被拒：说原因并给「重新选择」，不再叫人再去指定一次（IR-H2-08）；
      // 只是没找到时说这一步要做什么，不复述下方状态行的「未找到」（IR2-G-11）
      text: hsPathOk ? hs.hsPath! : hsPathRejected ? hsPathMissingText() : t('onboard.hint.hsPath'),
      act: hsPathOk
        ? null
        : hsPathRejected
          ? hsPathAct()
          : { labelKey: 'onboard.act.manualPath', run: goHsPathSetting },
    },
    {
      done: !logErr && !logChanged && !logSilent,
      err: logErr,
      loading: false,
      text: logErr
        ? fmt('logConfig.error', { err: userErr(hs.logConfigError!) })
        : logChanged
          ? t('onboard.hint.logConfigChanged')
          : logSilent
            ? t('logConfig.silent')
            : t('logConfig.ok'),
      act: logChanged
        ? { labelKey: 'onboard.act.restarted', run: runRecheck }
        : logErr
          ? { labelKey: 'act.retry', run: runRecheck }
          : null,
    },
    {
      done: db.status === 'ready',
      err: db.status === 'error',
      loading: db.status === 'downloading',
      text:
        db.status === 'ready'
          ? fmt('cards.ready', { count: db.count, locale: db.locale })
          : db.status === 'downloading'
            ? cardsDownloadingText(db, state.lang, t, fmt)
            : db.status === 'error'
              ? fmt('cards.error', { err: userErr(db.error ?? '?') })
              : // 尚未开始：说这一步会做什么，不复述下方状态行的「尚未加载」（IR2-G-11）
                t('onboard.hint.cards'),
      act: db.status === 'error' ? { labelKey: 'act.retry', run: runRefreshCards } : null,
    },
    {
      done: previewStepDone(),
      err: false,
      loading: false,
      // 按钮文案随预览开关切换、与点击动作一致（IR2-G-01）：此前预览打开后状态格写「关闭悬浮层预览」
      // （那是按钮文案），按钮却仍写「打开预览」，再点一次实际是关闭并打勾。
      // 总开关关着时预览无效（IR2-G-12）：说明原因，动作改为「启用并预览」（一次写两个键）
      text: !state.settings.overlayEnabled
        ? t('onboard.hint.previewDisabled')
        : state.settings.overlayPreview
          ? t('onboard.hint.previewOn')
          : t('onboard.hint.preview'),
      act: previewStepDone()
        ? null
        : {
            labelKey: !state.settings.overlayEnabled
              ? 'onboard.act.previewEnable'
              : state.settings.overlayPreview
                ? 'onboard.act.previewClose'
                : 'onboard.act.preview',
            run: runTogglePreview,
          },
    },
    {
      done: onboardFlags(state.settings.onboardingStep).mode,
      err: false,
      loading: false,
      // 没选之前不写当前档名（出厂的「普通」不是用户选的，IR2-G-11）
      text: onboardFlags(state.settings.onboardingStep).mode
        ? t(`onboard.uiMode.${state.settings.uiMode}`)
        : t('onboard.hint.uiModePick'),
      act: null,
    },
  ];
}

let onboardCollapsed = false;

/** 就绪旅程卡正展开在状态页上（未完成、未折叠）：状态行不再重复挂它已经给出的动作 */
function onboardCardOpen(): boolean {
  return !!state && !state.settings.onboardingDone && !onboardCollapsed;
}
let onboardCollapseTimer = 0;
/** 上一次渲染看到的 onboardingDone：true → false 的那一跳就是「重新显示引导」（D1-11） */
let lastOnboardingDone: boolean | null = null;

/** 「重新显示引导」：设置页那颗按钮与折叠行共用同一个写入 */
function reshowOnboarding(): void {
  void writeSetting({ onboardingDone: false, onboardingStep: 0 });
}

/** 全绿 400ms 后折叠为 32px 行「已就绪 · 重看引导」并落 onboardingDone（§5.2） */
function collapseOnboardCard(card: HTMLElement): void {
  card.classList.add('collapsed');
  for (const child of Array.from(card.children)) child.classList.add('hidden');
  if (!card.querySelector('[data-onboard-collapsed]')) {
    // 折叠行本身就是「重看引导」按钮（D1-11：此前只是一段文字，点了没反应）
    const label = document.createElement('button');
    label.type = 'button';
    label.className = 'btn ghost';
    label.dataset.onboardCollapsed = '1';
    label.dataset.i18n = 'onboard.done';
    label.textContent = t('onboard.done');
    label.addEventListener('click', reshowOnboarding);
    card.append(label);
  }
}

/**
 * 摘掉折叠态并复位本地进度（D1-11）：同一会话里折叠之后点「重新显示引导」，此前
 * `onboardCollapsed` 没有任何复位点，renderOnboard 第一行就早退，卡片保持折叠直到重启；
 * 预览步骤的本地进度（markedPreview / previewOpenSeen）也不复位，第 4 步不会重新落盘。
 */
function resetOnboardCard(card: HTMLElement): void {
  onboardCollapsed = false;
  if (onboardCollapseTimer) {
    window.clearTimeout(onboardCollapseTimer);
    onboardCollapseTimer = 0;
  }
  markedPreview = false;
  previewOpenSeen = false;
  card.classList.remove('collapsed');
  card.querySelector('[data-onboard-collapsed]')?.remove();
  for (const child of Array.from(card.children)) child.classList.remove('hidden');
}

function renderOnboard(steps: OnboardStep[]): void {
  const card = document.getElementById('onboard-card');
  if (!card || !state) return;
  const done = state.settings.onboardingDone;
  // 只认「已落盘为 true 之后又变回 false」：折叠定时器写 true 之前 state 仍是 false，那段不能算
  if (lastOnboardingDone === true && !done) resetOnboardCard(card);
  lastOnboardingDone = done;
  if (onboardCollapsed) return;
  if (state.settings.onboardingDone || steps.length === 0) {
    card.classList.add('hidden');
    return;
  }
  card.classList.remove('hidden');
  card.querySelectorAll<HTMLElement>('.step').forEach((node, i) => {
    const model = steps[i];
    if (!model) return;
    node.classList.toggle('done', model.done);
    node.classList.toggle('err', model.err);
    const num = node.querySelector<HTMLElement>('.num');
    if (num) {
      num.textContent = '';
      if (model.done) num.append(mkIcon('i-ok-f'));
      else if (model.loading) num.append(mkIcon('i-loading'));
      else num.textContent = String(i + 1);
    }
    const stateSlot = node.querySelector<HTMLElement>('.state');
    if (stateSlot) stateSlot.textContent = model.text;
    const act = node.querySelector<HTMLElement>('.act');
    // 第 5 步的 .act 里是静态 `.seg`，不能清
    if (act && !act.querySelector('.seg')) {
      act.textContent = '';
      if (model.act) act.append(mkActButton(model.act));
    }
  });
  syncUiModeSeg();
  if (!steps.every((s) => s.done) || onboardCollapseTimer) return;
  onboardCollapseTimer = window.setTimeout(() => {
    onboardCollapseTimer = 0;
    onboardCollapsed = true;
    collapseOnboardCard(card);
    void writeSetting({ onboardingDone: true });
  }, 400);
}

/* ---------- 状态页 / 引导共用的动作 ---------- */

/** 打开「关于」（侧栏版本号 / 补丁日两处「等待适配」「待更新」的去向，F2-14） */
function runOpenAbout(): void {
  void openAbout({
    getAboutInfo: () => api.getAboutInfo(),
    openAppDir: (kind) => api.openAppDir(kind),
    fallbackVersion: () => (state?.hs.appVersion ? appVersionLabel(state.hs.appVersion) : ''),
    goUpdateSetting: () => deepLink('settings', 'set-updates'),
    goDiagnostics: () => deepLink('status', 'btn-export-diagnostics'),
    notifyFail: (message) => toast('err', message),
  });
}

function goHsPathSetting(): void {
  deepLink('settings', 'set-hspath');
}

function runRecheck(): void {
  void recheckStatus();
}

function runRefreshCards(): void {
  const btn = document.getElementById('btn-refresh-cards') as HTMLButtonElement | null;
  void withButtonLoading(btn, async () => {
    try {
      await api.refreshCards();
    } catch (err: unknown) {
      statusFail(
        btn,
        fmtOr('cards.error', 'Card data error: {err}', { err: userErr(errorText(err)) }),
      );
    }
  });
}

/**
 * 预览是总开关之内的子状态（宿主 overlay_should_show 先看 overlayEnabled）。总开关关着时
 * 此前照样翻 overlayPreview，按钮翻成「关闭悬浮层预览」但什么也不出现（IR2-G-12）；
 * 现在一次写 `{overlayEnabled: true, overlayPreview: true}`——「启用并预览」。
 */
function previewTogglePatch(): Partial<AppSettings> {
  const s = state?.settings;
  if (s && !s.overlayEnabled) return { overlayEnabled: true, overlayPreview: true };
  return { overlayPreview: !s?.overlayPreview };
}

function runTogglePreview(): void {
  const btn = document.getElementById('btn-preview') as HTMLButtonElement | null;
  void withButtonLoading(btn, async () => {
    try {
      const res = await api.setSetting(previewTogglePatch());
      if (!res.ok) statusFail(btn, SAVE_FAILED());
    } catch {
      statusFail(btn, SAVE_FAILED());
    }
  });
}

/* ---------- 状态页 ---------- */

/**
 * 日志配置行（F2-01）：
 * - 写失败（只读 / 杀软拦截）→ err +「重试」「复制配置」（手动粘贴的出路）；
 * - 需要重启（Rust 按炉石进程创建时间早于写入判定，不再自证）→ warn +「我已重启」（触发当场重探）；
 * - 炉石在跑却没有对局日志 → warn（配置被还原 / 别的账户的 log.config 之类）；
 * - 其余 ok。
 */
function renderLogConfigRow(setV: StatusRowSetter): void {
  if (!state) return;
  const hs = state.hs;
  if (hs.logConfigError) {
    setV('#st-logconfig', fmt('logConfig.error', { err: userErr(hs.logConfigError) }), 'err', [
      { labelKey: 'act.retry', run: runRecheck },
      { labelKey: 'act.copyConfig', run: () => void copyLogConfig() },
    ]);
    tipRaw('#st-logconfig', hs.logConfigError);
  } else if (hs.logConfigChanged) {
    // N14「需重启炉石」→「我已重启」触发重检。引导卡展开期间第 2 步已经给了同一个键，
    // 这里不再挂第二枚（IR2-G-11：同屏两个「我已重启」）
    setV(
      '#st-logconfig',
      t('logConfig.changed'),
      'warn',
      onboardCardOpen() ? null : { labelKey: 'act.restarted', run: runRecheck },
    );
  } else if (hs.logsSilent) {
    setV('#st-logconfig', t('logConfig.silent'), 'warn');
  } else {
    setV('#st-logconfig', t('logConfig.ok'), 'ok');
  }
}

/** log.config 的缺省位置：回包没带路径时（理论上只在非 Windows 宿主）给用户看的写法 */
const LOG_CONFIG_PATH_HINT = '%LOCALAPPDATA%\\Blizzard\\Hearthstone\\log.config';

/** 「复制配置」：向主进程要所需配置全文与路径，放进剪贴板并告诉用户粘贴到哪（F2-01） */
async function copyLogConfig(): Promise<void> {
  try {
    const res = await api.recheckLogConfig();
    if (!res.config) throw new Error('no config');
    await navigator.clipboard.writeText(res.config);
    toast('ok', fmt('logConfig.copied', { path: res.path || LOG_CONFIG_PATH_HINT }));
  } catch {
    toast('err', t('settings.httpOverlay.copyFailed'));
  }
}

type StatusRowSetter = (id: string, text: string, cls?: string, act?: KvActs) => void;

/**
 * 悬浮层开关 / 锁定行（F2-02）：误按热键把整层关了（落盘，下一局也不出）→ warn +「重新启用」；
 * 锁定穿透中 → info +「解锁」（不计入待处理）；开着且没锁定 → 整行隐藏。
 */
function renderOverlaySwitchRow(setV: StatusRowSetter): void {
  const row = document.getElementById('st-overlay-row');
  if (!row || !state) return;
  const s = state.settings;
  if (s.overlayEnabled && !s.clickThroughLocked) {
    row.classList.add('hidden');
    return;
  }
  row.classList.remove('hidden');
  if (!s.overlayEnabled) {
    setV('#st-overlay', t('status.overlay.off'), 'warn', {
      labelKey: 'act.enable',
      run: () => void writeSetting({ overlayEnabled: true }),
    });
    return;
  }
  setV('#st-overlay', t('status.overlay.locked'), 'info', {
    labelKey: 'act.unlock',
    run: () => void writeSetting({ clickThroughLocked: false }),
  });
}

/**
 * OBS 行的修复动作（N14 + IR2-G-14）：只有密钥 / 认证问题才「去填密码」；地址被拒去开
 * 「允许连接非本机 OBS 地址」那一行；只是没连上（OBS 没开 / 地址不对）去看地址。
 * 此前后两种也给「去填密码」，跳到一个本来就填对了的密码框。
 */
function obsRowAct(hs: AppState['hs']): KvAct | null {
  if (hs.obsSecretIssue || hs.obsAuthError)
    return { labelKey: 'act.fillPassword', run: () => deepLink('settings', 'set-obs-password') };
  if (hs.obsRemoteBlocked)
    return { labelKey: 'act.goSettings', run: () => deepLink('settings', 'set-obs-allow-remote') };
  if (!hs.obsConnected)
    return { labelKey: 'act.checkObsAddress', run: () => deepLink('settings', 'set-obs-url') };
  return null;
}

/**
 * 网络行（IR2-G-02）：各路联网增强的失败合成一行。动作按成因给：衍生关系失败给【重试】
 * （refresh-cards 顺带重拉衍生关系，IR-H-07 同一条路）；只有国服兜底不可用去兜底开关，
 * 其余（离线快照 / 云统计 / 更新检查，多半是网络或代理）去代理设置。
 */
function renderNetRow(setV: StatusRowSetter): void {
  if (!state) return;
  const hs = state.hs;
  const net = hs.netHealth;
  const relErr = state.cardsDb.relatedError;
  const relatedError = relErr
    ? `${relErr.message}${
        relErr.page != null
          ? fmt('cards.relatedErrorExtra', { page: relErr.page, attempts: relErr.attempts ?? 1 })
          : ''
      }`
    : undefined;
  const cloudDegraded = cloudStatusDegraded(
    state.settings.cloudStatsEnabled,
    state.cloud?.degraded,
  );
  const onlyCn =
    !!net?.cnFallbackError && !net.slow && !relatedError && !cloudDegraded && !hs.updateCheckError;
  const acts: KvAct[] = [];
  if (relatedError) acts.push({ labelKey: 'act.retry', run: runRefreshCards });
  acts.push({
    labelKey: 'act.goSettings',
    run: () => deepLink('settings', onlyCn ? 'set-cn-cards-fallback' : 'set-proxy-mode'),
  });
  const detail = renderNetHealthRow(
    setV,
    { t, fmt },
    {
      slow: !!net?.slow,
      cnFallbackError: net?.cnFallbackError,
      relatedError,
      cloudDegraded,
      updateCheckError: hs.updateCheckError,
    },
    acts,
  );
  const v = document.getElementById('st-net');
  if (v && detail) setTip(v, `${v.textContent ?? ''}\n${detail}`);
}

/** 字节 → MB（一位小数）：追赶进度行用 */
function mbText(bytes: number): string {
  return (Math.max(0, bytes) / (1024 * 1024)).toFixed(1);
}

/**
 * 冷启动追赶进度（C2-08）：`hs.catchup` 只在追赶大 Power.log 期间产出（scan 找锚点 / replay 回放），
 * 此前无人消费——冷启动时状态页没有任何「正在追赶」提示，记牌器看着像卡住了。
 * info 行：是过程提示，不计入待处理。
 */
function renderCatchupRow(setV: StatusRowSetter): void {
  const row = document.getElementById('st-catchup-row');
  const catchup = state?.hs.catchup;
  if (!row) return;
  if (!catchup) {
    row.classList.add('hidden');
    return;
  }
  row.classList.remove('hidden');
  const total = Math.max(0, catchup.bytesTotal);
  const pct = total > 0 ? Math.min(100, Math.floor((catchup.bytesDone / total) * 100)) : 0;
  setV(
    '#st-catchup',
    fmt('status.catchup.progress', {
      phase: t(`status.catchup.${catchup.phase}`),
      done: mbText(catchup.bytesDone),
      total: mbText(total),
      pct,
    }),
    'info',
  );
}

/** StoreIssue → 状态页文案；store 名与错误种类均走 i18n */
function storeIssueText(issue: NonNullable<AppState['hs']['storeIssues']>[number]): string {
  const vars = {
    store: t(`status.store.${issue.store}`),
    backup: issue.backup ?? '',
    dropped: String(issue.dropped ?? 0),
    total: String(issue.total ?? 0),
    detail: userErr(issue.detail ?? ''),
  };
  // IR-C-06：用户可编辑的配置文件不是 UTF-8（记事本另存 ANSI）——已有损读入，不是拒写
  if (issue.detail?.startsWith('invalid-utf8:'))
    return fmt('status.storeIssue.invalidUtf8', {
      ...vars,
      file: issue.detail.slice('invalid-utf8:'.length).trim(),
    });
  if (issue.kind === 'corrupt') {
    if (!issue.backup) return fmt('status.storeIssue.corruptNoBackup', vars);
    if (issue.dropped !== undefined) return fmt('status.storeIssue.corruptElements', vars);
    return fmt('status.storeIssue.corrupt', vars);
  }
  // B4-01：归档读失败不拒写，只是「含归档」的视图暂缺归档记录
  if (issue.kind === 'read-error' && issue.detail?.startsWith('archive:'))
    return fmt('status.storeIssue.archiveReadError', vars);
  if (issue.kind === 'read-error') return fmt('status.storeIssue.readError', vars);
  if (issue.kind === 'archive-failed') return fmt('status.storeIssue.archiveFailed', vars);
  if (issue.store === 'restore') return fmt('status.storeIssue.restoreFailed', vars);
  return fmt('status.storeIssue.persistFailed', vars);
}

/** 已提示过的换入结论（按 ts；主窗重载也不重复弹，B4-08） */
let restoreNoticeShownTs = 0;
const RESTORE_NOTICE_KEY = 'hm.restoreNoticeShown';

/** 本次启动「从备份恢复」的换入结论：成功 / 延期 / 失败都 toast 一次（B4-08） */
function maybeToastRestoreNotice(hs: AppState['hs'] | undefined): void {
  const notice = hs?.restoreNotice;
  if (!notice || notice.ts === restoreNoticeShownTs) return;
  restoreNoticeShownTs = notice.ts;
  try {
    if (sessionStorage.getItem(RESTORE_NOTICE_KEY) === String(notice.ts)) return;
    sessionStorage.setItem(RESTORE_NOTICE_KEY, String(notice.ts));
  } catch {
    /* 存储不可用：只按内存记一次 */
  }
  const vars = {
    n: String(notice.kind === 'applied' ? notice.files : notice.attempts),
    error: userErr(notice.error ?? ''),
  };
  if (notice.kind === 'applied')
    toast('ok', fmtPlural('status.restoreNotice.applied', notice.files, { error: vars.error }));
  // 延期 / 丢弃 = 恢复没有发生：toast 常驻到用户关掉（IR2-E-09；状态页「数据」组另有一行一直挂着）
  else if (notice.kind === 'deferred')
    toast('warn', fmt('status.restoreNotice.deferred', vars), { sticky: true });
  else if (notice.kind === 'discarded')
    toast('warn', fmt('status.restoreNotice.discarded', vars), { sticky: true });
  else toast('err', fmt('status.restoreNotice.failed', vars));
}

function renderStatus(): void {
  if (!state) return;
  const fpInput = {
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
    // 悬浮层开关 / 锁定：#st-overlay-row 与 #st-hswindow-row 的显隐都看它们
    overlay: state.settings.overlayEnabled,
    locked: state.settings.clickThroughLocked,
    relatedErr: state.cardsDb.relatedError?.message,
    processErr: state.hs.processDetectionError ?? false,
    session: state.session,
    // IR-B-06：今日会话三格与「战棋分」按当前对局的 GameType 选单人 / Duo 桶
    gameType: state.game.gameType ?? '',
    obsForeign: state.hs.obsForeignRecording ?? false,
    cloudDegraded: state.cloud?.degraded ?? false,
    archetypesStale: state.cloud?.archetypesStale ?? false,
    memSuspect: state.hs.memReader?.offsetsSuspect ?? false,
    hsWindow: state.hs.hsWindow ?? null,
    memArenaFrames: state.hs.memReader?.arenaDeckFrameStats ?? null,
    twitchAuth: state.hs.twitchAuthError ?? '',
    obsRemoteBlocked: state.hs.obsRemoteBlocked ?? false,
    localUnresolved: state.game.localUnresolved ?? false,
    // 安装目录被拒时状态行 / 结论条要复述用户填的那条路径（IR-H2-08）
    hsPathSetting: state.settings.hsPath,
    // 就绪旅程 / 侧栏胶囊 / 更新横幅都由本模块汇总，它们的输入也要进指纹
    inGame: state.game.inGame,
    showSession: state.settings.showSession,
    onboardingDone: state.settings.onboardingDone,
    onboardingStep: state.settings.onboardingStep,
    uiMode: state.settings.uiMode,
    lastSeenVersion: state.settings.lastSeenVersion,
  };
  const fp = contentFp(fpInput);
  // 状态页不在前台时，只有「侧栏摘要相关字段」变了才值得重建这 25 行
  // （renderStatus 每帧都跑：侧栏胶囊 / 就绪进度 / 更新横幅都由它汇总，而胶囊的计数
  //   是从状态页各行的 .kv 类名统计出来的，所以那些行必须先画对）。
  const sidebarFp = contentFp({
    ...fpInput,
    hs: sidebarStatusHsSlice(state.hs),
    session: null,
  });
  const onStatusTab = activeTab() === 'status';
  if (onStatusTab ? fp === lastFp.status : sidebarFp === lastFp.statusSidebar) return;
  lastFp.status = fp;
  lastFp.statusSidebar = sidebarFp;
  const hs = state.hs;
  if (hs.appVersion) $('#version').textContent = appVersionLabel(hs.appVersion);

  /**
   * 六态写行（§4.1 / §4.2）：值文案 + `.v` 上色（只 warn / err / unknown）
   * + `.kv` 行类 + 行首 `svg.ic.state` 图标 + `.kv-act` 修复动作。
   * 节点缺失时整行跳过（旧 HTML / 独立面板窗）。
   */
  const setV = (id: string, text: string, cls?: string, act?: KvActs) => {
    const el = document.querySelector<HTMLElement>(id);
    if (!el) return;
    const kind = stateKind(cls);
    el.textContent = text;
    el.className = 'v' + (COLORED_VALUE.includes(kind) ? ` ${kind}` : '');
    // 单行省略，悬停看全文（setTip 同时写 data-tip 与 title 兜底）
    setTip(el, text);
    const row = el.closest('.kv');
    setStateClass(row, kind);
    setIcon(row?.querySelector(':scope > .ic.state'), STATE_ICON[kind]);
    setKvAct(row, act ?? null);
    const acts: readonly KvAct[] = !act ? [] : Array.isArray(act) ? act : [act as KvAct];
    rowActs.set(el.id, acts);
  };

  setV(
    '#st-hspath',
    hs.hsPath ?? hsPathMissingText(),
    hs.hsPath ? 'ok' : 'err',
    // N14「未找到炉石」→ 深链设置页安装目录行；手填的目录被拒 →「重新选择」（IR-H2-08）
    hs.hsPath ? null : hsPathAct(),
  );
  setV('#st-logsdir', hs.logsDir ?? t('status.notFound'), hs.logsDir ? 'ok' : 'warn');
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
  renderOverlaySwitchRow(setV);
  renderLogConfigRow(setV);

  const db = state.cardsDb;
  if (db.status === 'ready') {
    // B2-09 / IR-E-13：落后于游戏时区分「等待数据源」「连不上」「更新失败」；ready 下的失败原因上屏（IR-C-09 ③）
    // IR2-E-35：失败原因换成短因上屏，宿主原文进悬停
    const shownDb = db.error ? { ...db, error: userErr(db.error) } : db;
    const row = cardsReadyRow(shownDb, state.lang, fmtPlural, fmt);
    setV(
      '#st-cards',
      row.text,
      row.kind,
      row.refresh ? { labelKey: 'act.refreshNow', run: runRefreshCards } : null,
    );
    tipRaw('#st-cards', db.error);
  } else if (db.status === 'downloading') {
    // IR2-E-18：首次下载是进行中的过程提示——与日志追赶同口径记 info，不计入「待处理」
    setV('#st-cards', cardsDownloadingText(db, state.lang, t, fmt), 'info');
  } else if (db.status === 'error') {
    // 首启第 3 步同一错误有「重试」，状态行此前没有（IR2-G-14）；IR2-E-35：原文进悬停
    setV('#st-cards', fmt('cards.error', { err: userErr(db.error ?? '?') }), 'err', {
      labelKey: 'act.retry',
      run: runRefreshCards,
    });
    tipRaw('#st-cards', db.error);
  } else setV('#st-cards', t('cards.idle'));

  const obsRow = $('#st-obs-row');
  if (state.settings.obsEnabled) {
    obsRow.classList.remove('hidden');
    // IR-D-06：密钥缺失（读不出来）优先于认证熔断——此时密码框本来就是空的，「认证失败，
    // 请检查密码」会误导用户去改一个不存在的密码；真正要做的是重新填一次
    setV(
      '#st-obs',
      hs.obsSecretIssue === 'electron-ciphertext'
        ? t('status.obsSecretIssue.electronCiphertext')
        : hs.obsSecretIssue === 'missing'
          ? t('status.obsSecretIssue.missing')
          : hs.obsSecretIssue === 'backend-error'
            ? t('status.obsSecretIssue.backendError')
            : hs.obsAuthError
              ? t('status.obsAuthFailed')
              : hs.obsRemoteBlocked
                ? t('status.obsRemoteBlocked')
                : hs.obsForeignRecording
                  ? t('status.obsForeign')
                  : hs.obsConnected
                    ? t('status.obsConnected')
                    : t('status.obsDisconnected'),
      hs.obsSecretIssue || hs.obsAuthError || hs.obsRemoteBlocked
        ? 'err'
        : hs.obsForeignRecording
          ? 'warn'
          : hs.obsConnected
            ? 'ok'
            : 'warn',
      obsRowAct(hs),
    );
  } else {
    // 可选集成统一口径（R-22）：关闭即整行隐藏，与 Twitch / HTTP / 侧车一致
    obsRow.classList.add('hidden');
  }

  // L-23：本地玩家未解析时整局事件不可信（面板可能为空、战绩不记），状态区明确告警
  const localUnresolvedRow = $('#st-local-unresolved-row');
  if (state.game.localUnresolved) {
    localUnresolvedRow.classList.remove('hidden');
    // N14「本地玩家未识别」= unknown（不是 warn），动作是「了解原因」——给的是原因与去向，
    // 不是把行内那句原样再弹一遍（IR2-G-14）
    setV('#st-local-unresolved', t('overlay.localUnresolved'), 'unknown', {
      labelKey: 'act.why',
      run: () => toast('unknown', t('status.localUnresolved.why')),
    });
  } else {
    localUnresolvedRow.classList.add('hidden');
  }

  const previewBtn = document.getElementById('btn-preview');
  if (previewBtn) {
    // 总开关关着时预览无效：按钮写「启用并预览悬浮层」，点了一次打开两者（IR2-G-12）
    const disabled = !state.settings.overlayEnabled;
    const on = state.settings.overlayPreview && !disabled;
    // 文案只写内层 <span>：兄弟 <svg> 图标不能被抹掉（§2.4）
    btnLabel(previewBtn).textContent = disabled
      ? t('btn.overlayPreview.enable')
      : on
        ? t('btn.overlayPreview.on')
        : t('btn.overlayPreview.off');
    previewBtn.setAttribute('aria-pressed', on ? 'true' : 'false');
    previewBtn.classList.toggle('primary', !on);
    previewBtn.classList.toggle('secondary', on);
    setIcon(previewBtn.querySelector('.ic'), on ? 'i-eye-off' : 'i-play');
  }

  const twitchRow = $('#st-twitch-row');
  if (state.settings.twitchEnabled) {
    twitchRow.classList.remove('hidden');
    // IR-D-06：密钥缺失优先于登录失败——令牌本来就是空的，「登录失败，令牌可能已过期」
    // 会误导用户去撤销重发一个不存在的令牌；真正要做的是重新填一次
    setV(
      '#st-twitch',
      hs.twitchSecretIssue === 'electron-ciphertext'
        ? t('status.twitchSecretIssue.electronCiphertext')
        : hs.twitchSecretIssue === 'missing'
          ? t('status.twitchSecretIssue.missing')
          : hs.twitchSecretIssue === 'backend-error'
            ? t('status.twitchSecretIssue.backendError')
            : hs.twitchAuthError
              ? fmt('status.twitchAuthFailed', { msg: hs.twitchAuthError })
              : hs.twitchConnected
                ? t('status.twitch.connected')
                : t('status.twitch.disconnected'),
      hs.twitchSecretIssue || hs.twitchAuthError ? 'err' : hs.twitchConnected ? 'ok' : 'warn',
      // 登录失败 / 令牌读不出：去重填令牌（IR2-G-14：此前 err 行没有任何去向）
      hs.twitchSecretIssue || hs.twitchAuthError
        ? { labelKey: 'act.goSettings', run: () => deepLink('settings', 'set-twitch-oauth') }
        : null,
    );
  } else {
    twitchRow.classList.add('hidden');
  }

  const httpRow = $('#st-http-overlay-row');
  if (state.settings.httpOverlayEnabled) {
    httpRow.classList.remove('hidden');
    if (!hs.httpOverlayReady) {
      // 启动失败多半是端口被占：去端口那一行（IR2-G-14）
      setV('#st-http-overlay', t('status.httpOverlay.failed'), 'err', {
        labelKey: 'act.goSettings',
        run: () => deepLink('settings', 'set-http-overlay-port'),
      });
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
    setV('#st-update', fmt('status.updateAvailable', { v: hs.updateAvailable }), 'info');
  } else {
    // 检查失败并进「网络」一行按 warn 计（IR2-G-02）：后台检查失败是可忽略的联网增强，
    // 此前按 err 计，与「未找到炉石」同级把结论条与侧栏胶囊染红
    updateRow.classList.add('hidden');
  }

  // 热键/自启注册失败透出（D4）：失败才显示行，问题即诊断信息。
  // IR-E-08：报全部失败的加速键，「去设置」深链到第一个失败的那一行（此前只认「显示 / 隐藏」）
  const hotkeyRow = $('#st-hotkey-row');
  const hotkeyFails = hotkeyFailuresOf(hs);
  if (hotkeyFails.length) {
    hotkeyRow.classList.remove('hidden');
    const anchor = hotkeyRowId(hotkeyFails[0]?.key);
    setV(
      '#st-hotkey',
      fmt('status.hotkeyRegisterFailed', {
        accel: hotkeyFails.map((f) => f.accel).join(t('list.sep')),
      }),
      'err',
      // §5.2「hotkey 注册失败 → 去设置」
      { labelKey: 'act.goSettings', run: () => deepLink('settings', anchor) },
    );
  } else {
    hotkeyRow.classList.add('hidden');
  }
  const autoLaunchRow = $('#st-autolaunch-row');
  if (hs.autoLaunchError) {
    autoLaunchRow.classList.remove('hidden');
    // 文案说「可重试或改用手动方式」：去开关那一行重试（IR2-G-14）
    setV('#st-autolaunch', t('status.autoLaunchFailed'), 'err', {
      labelKey: 'act.goSettings',
      run: () => deepLink('settings', 'set-autolaunch'),
    });
  } else {
    autoLaunchRow.classList.add('hidden');
  }
  // 跨机器恢复的浏览器源 token 解不开而重生成：OBS 里的旧地址已失效（M-28）
  const httpTokenRow = $('#st-http-token-row');
  if (hs.httpOverlayTokenReset) {
    httpTokenRow.classList.remove('hidden');
    // 旧地址已失效：去浏览器源那一行复制新地址（IR2-G-14）
    setV('#st-http-token', t('status.httpOverlay.tokenReset'), 'err', {
      labelKey: 'act.goSettings',
      run: () => deepLink('settings', 'set-http-overlay'),
    });
  } else {
    httpTokenRow.classList.add('hidden');
  }

  renderCatchupRow(setV);

  // 日志摄入故障（L-02 追赶降级 / L-20 解析异常超阈值）：失败才显示行。
  // IR-E-05：按结构化问题逐条本地化（宿主诊断串是英文，只进悬停），两种语言都不再混语言
  const ingestRow = $('#st-ingest-row');
  const ingest = ingestText(hs);
  ingestRow.classList.toggle('hidden', !ingest);
  if (ingest) {
    const shown = fmt('status.logIngestError', { err: ingest });
    // 没有可改的设置项，能做的是导出诊断包反馈（IR2-G-14 / IR2-E-27）
    setV('#st-ingest', shown, 'err', DIAGNOSTICS_ACT);
    setTip($('#st-ingest'), ingestTip(shown, hs));
  }

  // 常驻循环 panic 后被重启过（AR-05）：重启过才显示行，次数即诊断信息
  // 文案叫人「反复出现请导出诊断包反馈」，行上就给导出键（IR2-G-14）
  renderLoopHealthRow(
    setV,
    { t, fmt, fmtPlural },
    { restarts: hs.loopHealth?.restarts ?? 0 },
    DIAGNOSTICS_ACT,
  );

  // 「从备份恢复」没有如愿发生（延期 / 丢弃 / 失败）：本次会话一直挂着（IR2-E-09）
  renderRestoreRow(setV, { fmt }, hs.restoreNotice, {
    labelKey: 'act.openBackup',
    run: () => void openBackupsDirectory(),
  });

  // 网络行（WP-4F / F1-08 + IR2-G-02）：离线快照模式、国服官网卡库兜底不可用，以及衍生关系 /
  // 云统计 / 更新检查这几项可选联网增强的失败，同类合并为一行按 warn 计；宿主原文只进悬停
  renderNetRow(setV);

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
        ? `${detail}; ${fmt('status.pendingMatchesSpillError', { err: userErr(pendingMatches.spillError) })}`
        : detail,
      pendingMatches.failed || pendingMatches.spillError ? 'err' : 'warn',
      // 文案指向 pending-matches.json：给打开数据目录的键（IR2-G-14）
      { labelKey: 'act.openDataDir', run: () => void openDataDirectory() },
    );
    tipRaw('#st-pending-matches', pendingMatches.spillError);
  } else {
    pendingMatchesRow.classList.add('hidden');
  }

  // 存档问题透出（D-02 / D-09 / D-01）：损坏已备份 / 读失败 / 归档失败，失败才显示行
  const storeRow = $('#st-store-row');
  if (hs.storeIssues?.length) {
    storeRow.classList.remove('hidden');
    setV('#st-store', hs.storeIssues.map(storeIssueText).join(t('list.sepClause')), 'err', {
      labelKey: 'act.openBackup',
      run: () => void openBackupsDirectory(),
    });
    // IR2-E-35：各条的宿主原文（EBUSY … / disk full）换成了短因，原文进悬停
    tipRaw(
      '#st-store',
      hs.storeIssues
        .map((issue) => issue.detail ?? '')
        .filter(Boolean)
        .join('\n'),
    );
  } else {
    storeRow.classList.add('hidden');
  }

  const cloudRow = $('#st-cloud-row');
  cloudRow.classList.toggle('hidden', !state.settings.cloudStatsEnabled);
  const statusI18n = {
    t,
    fmt,
    localTime: (ms: number) => new Date(ms).toLocaleString(state!.lang),
  };
  if (state.settings.cloudStatsEnabled) {
    renderCloudStatsRow(setV, statusI18n, {
      degraded: cloudStatusDegraded(state.settings.cloudStatsEnabled, state.cloud?.degraded),
      updatedAt: hs.cloudStatsUpdatedAt,
      fetchedAt: hs.cloudStatsFetchedAt,
      staleAt: hs.cloudStatsStaleAt,
    });
  }

  // 原型库过期（D12）：标注补丁落后于上游主版本，对手原型识别可能整体失准
  renderArchetypesRow(
    setV,
    statusI18n,
    {
      stale: !!state.cloud?.archetypesStale,
      patch: state.cloud?.archetypesPatch,
    },
    // 「待更新」给出去向：「关于」里是版本与发行来源（F2-14）
    { labelKey: 'act.about', run: runOpenAbout },
  );

  const memRow = $('#st-mem-row');
  if (state.settings.memoryReaderEnabled) {
    memRow.classList.remove('hidden');
    const mr = hs.memReader;
    // N14「侧车未读到」→「重试」（关掉再打开，触发主进程重新附加）
    const retryAct: KvAct = { labelKey: 'act.retry', run: () => void retryMemoryReader() };
    if (!mr) {
      setV('#st-mem', t('status.memReader.pending'), 'warn', retryAct);
    } else if (mr.error) {
      // IR-H-10：宿主给的是英文诊断常量（sidecar error），正文按 i18n 说，原文进悬停。
      // 按 warn（IR2-G-02）：内存读取是可选的实验性增强，出错时记牌与战绩照常（走日志），
      // 与「未找到炉石」「存档损坏」这类核心链路错误不同档
      const text = t('status.memReader.sidecarError');
      setV('#st-mem', text, 'warn', retryAct);
      setTip($('#st-mem'), `${text}\n${mr.error}`);
    } else if (mr.accessDenied) {
      // F2-10：权限被拒（炉石 / 战网以管理员运行、安全软件拦截）此前也说成「炉石未运行」
      setV('#st-mem', t('status.memReader.accessDenied'), 'warn', retryAct);
    } else if (!mr.attached) {
      setV('#st-mem', t('status.memReader.detached'), 'warn', retryAct);
    } else {
      const bits: string[] = [t('status.memReader.attached')];
      // IR-H2-07：告警类短因排在段位之前——行宽不够时省略号截掉的是段位，不是「选秀没读到候选」；
      // offsetsSuspect 文案不再以「已附加」起句（行首已经有了）
      // IR2-G-15（附）：出厂构建没配置发行来源，「关于」答不出有没有新版本——不再承诺「在『关于』
      // 查看是否有新版本」，改说新版本的获取方式见「关于」
      if (mr.offsetsSuspect) {
        bits.push(
          t(
            hs.updateSourceConfigured
              ? 'status.memReader.offsetsSuspect'
              : 'status.memReader.offsetsSuspectNoSource',
          ),
        );
      }
      // 选秀期没读到三张候选（F2-10）：短因进正文，诊断串进悬停
      if (mr.arenaMiss) bits.push(t('status.memReader.arenaMiss'));
      // 场景按 SceneMgr.Mode 译名（原先原样拼「场景 2」）；认不出的编号只进悬停。
      // IR2-G-21：状态页已有「当前场景」（日志）一行，内存场景不再并列上屏——一致时不重复，
      // 不一致时只进悬停（两个来源并列且可不一致，读者不知道信哪个）
      const sceneName = memSceneName(mr.scene);
      const sceneDiff =
        sceneName && sceneName !== (hs.scene ?? '')
          ? fmt('status.memReader.scene', { scene: sceneLabel(sceneName) })
          : '';
      // 段位按 locale 拼（D2-10）：宿主的 mr.rank 是中文诊断串，只留作诊断
      const rankLine = rankDetailText(mr.rankDetail);
      if (rankLine) bits.push(rankLine);
      // IR-B-06：Duo 局写 Duo 分（侧车 bgDuosRating），其余写单人分
      const bgRatingLine = memBgRatingText(mr, state.game.gameType);
      if (bgRatingLine) bits.push(bgRatingLine);
      const warn = !!mr.offsetsSuspect || !!mr.arenaMiss;
      // 「等待适配」给出去向：新版本从哪里来看「关于」（F2-14）
      setV(
        '#st-mem',
        bits.join(' · '),
        warn ? 'warn' : 'ok',
        mr.offsetsSuspect ? { labelKey: 'act.about', run: runOpenAbout } : null,
      );
      // 原值（与日志不一致的内存场景 / 场景编号 / 选秀诊断串）只进悬停
      const diag = [
        sceneDiff,
        typeof mr.scene === 'number' ? `scene=${mr.scene}` : '',
        mr.arenaMiss ?? '',
      ].filter(Boolean);
      if (diag.length) setTip($('#st-mem'), `${bits.join(' · ')}\n${diag.join('\n')}`);
    }
  } else {
    memRow.classList.add('hidden');
  }
  // 跟窗（M2 / O4）：侧车上报窗口时给出模式与尺寸，独占全屏直接给出改无边框窗口的指引
  const hsWinRow = $('#st-hswindow-row');
  const win = hs.hsWindow;
  if (state.settings.overlayEnabled && (win || state.settings.memoryReaderEnabled)) {
    hsWinRow.classList.remove('hidden');
    if (!win) {
      setV('#st-hswindow', t('status.hsWindow.untracked'), 'warn');
    } else if (win.mode === 'fullscreen') {
      setV('#st-hswindow', t('status.hsWindow.fullscreen'), 'err');
    } else if (win.minimized) {
      setV('#st-hswindow', t('status.hsWindow.minimized'), 'warn');
    } else if (win.foreground === false) {
      setV('#st-hswindow', t('status.hsWindow.background'), 'warn');
    } else {
      // IR-H2-07：窗口模式按 i18n 显示（原先原样拼 borderless / windowed），原值进悬停
      const text = fmt('status.hsWindow.tracking', {
        mode: t(hsWindowModeKey(win.mode)),
        w: win.client.width,
        h: win.client.height,
      });
      setV('#st-hswindow', text, 'ok');
      setTip($('#st-hswindow'), `${text}\nmode=${win.mode ?? '?'}`);
    }
  } else {
    hsWinRow.classList.add('hidden');
  }
  // IR2-G-21：页脚「独占全屏下悬浮层无法显示」只在窗口模式未知或确为独占全屏时出现——
  // 此前无条件常驻，与「已跟随（无边框窗口）」同屏
  const winMode = hs.hsWindow?.mode;
  document
    .getElementById('status-tip')
    ?.classList.toggle('hidden', winMode === 'windowed' || winMode === 'borderless');
  // A-01 影响度量：侧车牌集帧计数（有/无进行中轮次 × 快照 × 场景），有数据才显示。
  // IR2-G-21：这是给开发者的诊断度量（Q6 的裁决依据），只在专家模式出现，不对所有人上屏
  const memArenaRow = $('#st-mem-arena-row');
  const frames =
    state.settings.memoryReaderEnabled && state.settings.uiMode === 'expert'
      ? hs.memReader?.arenaDeckFrameStats
      : undefined;
  const frameText = arenaDeckFrameStatsText(frames);
  if (frameText) {
    memArenaRow.classList.remove('hidden');
    setV('#st-mem-arena', frameText, '');
  } else {
    memArenaRow.classList.add('hidden');
  }

  // 汇总：组标题计数 → 结论条 → 指标条 → 就绪旅程 → 侧栏胶囊 → 更新横幅（§5.1 / §5.2）
  // 旅程五步先算：结论条要知道旅程卡展开着没有、已列出哪几行（IR2-E-16）
  const health = summarizeStatusRows();
  trackPreviewProgress();
  const steps = onboardStepModels();
  const readySteps = steps.filter((step) => step.done).length;
  renderStatusHero(health, {
    active: !state.settings.onboardingDone && !onboardCollapsed && steps.length > 0,
    ready: readySteps,
  });
  renderSessionMetrics();
  renderOnboard(steps);
  syncSidebarHealth(health, readySteps);
  syncUpdateBanner();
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
/** 主窗悬停大图宿主；createMainApp 里取（import 期不碰 DOM） */
let mainCardPop!: HTMLElement;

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
let cardPopCtl!: ReturnType<typeof createCardPop>;

function createMainCardPop(): ReturnType<typeof createCardPop> {
  return createCardPop({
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
}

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
  // IR-E-16：只有手动粘贴的卡组才有「清除手动卡组」可清；自动识别的卡组下点了它
  // 会弹「已清除」toast 却什么都没变——用户以为清空了自动检测，其实原样还在
  ($('#btn-clear-manual') as HTMLButtonElement).disabled = state?.deck?.source !== 'manual';
  // IR2-E-15：兄弟按钮同口径——没导入过对手卡组时「清除对手卡组」无可清，此前照样弹确认、
  // 确认后还提示「已清除」
  ($('#btn-clear-opp') as HTMLButtonElement).disabled = !state?.opp?.deckImported;
  ($('#btn-decklib-save-current') as HTMLButtonElement).disabled = !state?.deck?.code;
  // IR2-E-36：卡组库空态只留一颗「新增卡组」，「保存当前卡组」只在右侧表单里（此前空态两颗按钮
  // 与紧挨着的表单重复）
  ($('#btn-decklib-add') as HTMLButtonElement).disabled = !libCode.value.trim();
  ($('#btn-export-csv') as HTMLButtonElement).disabled = getMatchesCache().length === 0;
  // IR2-A-01：分享图只画摘要（全量口径），摘要就绪前禁用，不把已加载页的局部数字当全量出图
  ($('#btn-share-image') as HTMLButtonElement).disabled =
    filteredMatches().length === 0 || !matchesSummaryReady();
  // #btn-backup 不依赖战绩缓存：置灰/复位都由 io.ts 的点击处理器自己负责（R-03），
  // 这里不碰它，避免请求在途时被一次 render 提前复位而重复点击
}

/** 当前激活 tab（nav 按钮 data-tab） */
function activeTab(): string {
  return (
    (document.querySelector('.nav-btn[data-tab].active') as HTMLElement | null)?.dataset.tab ??
    'status'
  );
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
      // 切语言后卡库按新语言重载完才轮到这里（cardsDb.locale 变了）：搜索结果再按新卡名查一次（IR-E-11）
      refreshBuilderSearchForLang();
      // 环境卡组区跟着云统计开关变（WP-4E / D-11），同样不依赖卡组库是否已加载
      renderMetaDecks();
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
  // §7.5 主窗注入点：皮肤设置指纹变了才重算 token 表
  applySkinIfChanged();
  maybeRefetchHttpOverlayUrl();
  applyI18nIfChanged();
  // 先按模式收拢侧栏（可能把当前页顶回主页），再渲染，免得白渲染一个马上要换掉的 tab
  syncNavVisibility();
  // 状态页同时喂养侧栏健康胶囊 / 就绪进度 / 更新横幅，故不论当前在哪个 tab 都按指纹汇总一次
  renderStatus();
  renderActivePanels();
  syncActionButtons();
  void maybeRefetchMatches();
}

/** IPC 连续 state 合并到下一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建） */
const { render, scheduleRender } = makeRenderScheduler(renderMainWindow);

/** 各页模块的宿主注入（createMainApp 调；原为模块顶层语句，D1-14 挪进工厂，顺序不变） */
function initTabModules(): void {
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
    replaceState: (next) => {
      state = next;
    },
  });
  initAppMatches({
    $,
    api,
    syncActionButtons,
    reconcileMainCardPop,
    // 只在卡组库页签可见时补渲染（IR2-H-02）：页签不可见时战绩回包不再顺带为每套卡组发统计 IPC，
    // 切回卡组库时 renderActivePanels 按需补取
    renderDeckLibIfLoaded: () => {
      if (isDeckLibLoaded() && activeTab() === 'decklib') renderDeckLib();
    },
    // 战绩缓存/摘要变化：当前 tab（含卡组页对阵分布）按指纹补渲染（R-15）
    scheduleRender,
    // IR2-H-05：战绩页签激活且主窗没被隐藏才算可见
    matchesVisible: () => activeTab() === 'matches' && document.visibilityState !== 'hidden',
  });
}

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
  // 必须带 [data-tab]：设置页左栏的分组导航也叫 .nav-btn（七枚 [data-group]），
  // 不限定的话点分组会走 activateTab(undefined ?? 'status')，把人弹回状态页。
  // 那七枚由 appSettings.bindSettingsHeader 负责滚动定位。
  document.querySelectorAll<HTMLButtonElement>('.nav-btn[data-tab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      activateTab(btn.dataset.tab ?? 'status');
      // 切页后焦点落到新页 h1（UI-10）：否则键盘 / 读屏用户停在侧栏，不知道内容区换了
      focusHeading(document.querySelector('.tab.active'));
    });
  });
  // 首屏把 aria-current 同步到 HTML 里已经 .active 的那一枚（§5.1）
  const current = document.querySelector<HTMLElement>('.nav-btn[data-tab].active');
  current?.setAttribute('aria-current', 'page');
  // 侧栏健康胶囊点击跳状态页；语言快捷键就地切 zh / en
  document.getElementById('health-pill')?.addEventListener('click', () => {
    activateTab('status');
  });
  // 侧栏版本号 →「关于」（F2-14）
  document.getElementById('version')?.addEventListener('click', runOpenAbout);
  document.getElementById('btn-lang-quick')?.addEventListener('click', () => {
    const next = state?.lang === 'en-US' ? 'zh-CN' : 'en-US';
    api
      .setLang(next)
      .then((res) => {
        if (!res.ok) toast('err', SAVE_FAILED());
      })
      .catch(() => toast('err', SAVE_FAILED()));
  });
  bindUpdateBannerEvents();
}

/** 更新横幅（§4.3 Banner）：永久关闭写 lastSeenVersion，查看跳设置页 */
function bindUpdateBannerEvents(): void {
  document.getElementById('btn-update-dot')?.addEventListener('click', () => {
    const banner = document.getElementById('update-banner');
    if (!banner || !state?.hs.updateAvailable) return;
    banner.classList.remove('hidden');
    banner.focus({ preventScroll: true });
    banner.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  });
  document.getElementById('btn-update-dismiss')?.addEventListener('click', () => {
    const version = state?.hs.updateAvailable ?? '';
    document.getElementById('update-banner')?.classList.add('hidden');
    if (version) {
      document.getElementById('btn-update-dot')?.classList.add('hidden');
      void writeSetting({ lastSeenVersion: version });
    }
  });
  // IR-E-19：真正的发行来源在「关于」（版本号 / 发行来源 / releases 链接），设置页顶部
  // 什么更新信息都没有——此前点这里只会把人送到一个空落落的设置页顶
  document.getElementById('btn-update-view')?.addEventListener('click', () => {
    runOpenAbout();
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

/** 打开数据目录（pending-matches.json 等所在的 userData；「关于」页同一条 IPC） */
async function openDataDirectory(): Promise<void> {
  let error = '';
  try {
    const res = await api.openAppDir('data');
    if (!res.ok) error = tOr('status.openDataDirFailed', 'Could not open the data folder');
  } catch (err) {
    error = errorText(err);
  }
  if (error) statusFail(null, error);
}

/** 导出诊断包（M1）：成功给出落地目录，失败走同一条 toast 通道；结论条按钮与状态行动作共用 */
async function runExportDiagnostics(btn?: HTMLButtonElement | null): Promise<void> {
  const button =
    btn ?? (document.getElementById('btn-export-diagnostics') as HTMLButtonElement | null);
  await withButtonLoading(button, async () => {
    let error = '';
    try {
      const res = await api.exportDiagnostics();
      if (res.ok && res.path) toast('ok', fmt('status.diagnosticsSaved', { path: res.path }));
      else if (res.error !== 'cancel')
        error = tOr('status.diagnosticsFailed', 'Could not export diagnostics');
    } catch (err) {
      error = errorText(err);
    }
    if (error) statusFail(button, error);
  });
}

/** 「反复出现请导出诊断包反馈」一类行的动作（IR2-G-14） */
const DIAGNOSTICS_ACT: KvAct = {
  labelKey: 'btn.exportDiagnostics',
  run: () => void runExportDiagnostics(),
};

async function openBackupsDirectory(button?: HTMLElement): Promise<void> {
  let error = '';
  try {
    const res = await api.openBackupsDir();
    if (!res.ok) error = tOr('status.openBackupsFailed', 'Could not open backup folder');
  } catch (err) {
    error = errorText(err);
  }
  if (error) statusFail(button ?? null, error);
}

function bindStatusEvents(): void {
  // 三个按钮统一：期间进 loading 态、文字不变，失败走 toast（§4.3）
  document.getElementById('btn-preview')?.addEventListener('click', runTogglePreview);
  document.getElementById('btn-refresh-cards')?.addEventListener('click', runRefreshCards);
  const logsBtn = document.getElementById('btn-open-logs') as HTMLButtonElement | null;
  onAsync(logsBtn, 'click', async () => {
    await withButtonLoading(logsBtn, async () => {
      let error = '';
      try {
        const res = await api.openLogsDir();
        if (!res.ok)
          error = res.error || tOr('status.openLogsFailed', 'Could not open logs folder');
      } catch (err) {
        error = errorText(err);
      }
      if (error) statusFail(logsBtn, error);
    });
  });
  const backupsBtn = document.getElementById('btn-open-backups') as HTMLButtonElement | null;
  onAsync(backupsBtn, 'click', async () => {
    await withButtonLoading(backupsBtn, () => openBackupsDirectory(backupsBtn ?? undefined));
  });
  // 导出诊断包（M1）：成功给出落地目录，失败走同一条 toast 通道
  const diagBtn = document.getElementById('btn-export-diagnostics') as HTMLButtonElement | null;
  onAsync(diagBtn, 'click', () => runExportDiagnostics(diagBtn));
  // 从备份恢复（M8 / CR-44）：主进程只暂存备份并写标记，随即自动重启；
  // 下次启动在任何 store 打开前换入（内存旧态的退出 flush 不会盖掉恢复结果）
  // 与设置页「数据与备份」同一份动作（IR2-G-05，ui/backup.ts）
  const restoreBtn = document.getElementById('btn-restore-data') as HTMLButtonElement | null;
  onAsync(restoreBtn, 'click', () => runRestoreData(api, restoreBtn));
  // 结论条「更多」菜单（D2-30 #7）：点完一项即收起
  const heroMore = document.getElementById('status-hero-more') as HTMLDetailsElement | null;
  const heroMenu = heroMore?.querySelector('.menu');
  if (heroMore && heroMenu) {
    heroMenu.addEventListener('click', () => {
      heroMore.open = false;
    });
  }
  bindOnboardEvents();
  bindRestoreGuide();
}

/**
 * 设置「数据」组的「查看恢复说明」（F2-12）：此前 #btn-restore-doc 全仓无绑定，是死按钮；配套文案
 * 还叫安装包用户去看 README、跑 npm。现在弹内置说明，指向状态页真正可用的「从备份恢复」
 * （两段式自动重启）。绑在这里而不是 appSettings：要用深链切页，appSettings 引 deepLink 会成环。
 */
function bindRestoreGuide(): void {
  document.getElementById('btn-restore-doc')?.addEventListener('click', () => {
    showInfoDialog({
      title: t('settings.restoreGuide.title'),
      build: (body) => {
        for (const key of [
          'settings.restoreGuide.body1',
          'settings.restoreGuide.body2',
          'settings.restoreGuide.body3',
        ]) {
          body.append(infoParagraph(t(key)));
        }
      },
      actions: [
        { labelKey: 'btn.openBackups', run: () => openBackupsDirectory() },
        {
          labelKey: 'settings.restoreGuide.goStatus',
          closes: true,
          run: () => deepLink('status', 'btn-restore-data'),
        },
      ],
    });
  });
}

/** 就绪旅程：档位三选一 + 「不再显示」（§5.2） */
function bindOnboardEvents(): void {
  const uiModeSeg = document.getElementById('onboard-ui-mode');
  labelSeg(uiModeSeg, '.title');
  bindSeg(uiModeSeg, {
    value: uiModeLevel,
    select: (level, item) => {
      void applyUiMode(level, item as HTMLButtonElement);
    },
  });
  // 内存读取说明里的「去设置」：深链到开关那一行（普通模式平铺行里也有它，D-19）
  document.getElementById('btn-onboard-memory')?.addEventListener('click', () => {
    deepLink('settings', 'set-memory-reader');
  });
  document.getElementById('btn-onboard-dismiss')?.addEventListener('click', () => {
    document.getElementById('onboard-card')?.classList.add('hidden');
    void writeSetting({ onboardingDone: true });
  });
}

/**
 * 「仍在托盘运行」的一次性提示（IR2-G-13）。出厂开着「关闭窗口时最小化到托盘」，点 × 静默藏进托盘，
 * 托盘图标在 Windows 默认收进溢出区——新用户以为已经退出，悬浮层与内存读取却仍在运行。
 * 宿主每次拦下关窗都推一次 `main-hidden-to-tray`；这里只在第一次给一条常驻 toast（窗口此刻已隐藏，
 * 常驻才能等到主窗下次露面），带「去设置」直达那个开关。已提示过记在本机 localStorage
 * （每台机器一次、不进 settings.json；读写失败时退回本次运行内只提示一次）。
 */
const TRAY_HINT_KEY = 'hm.trayHintShown';
let trayHintShownThisRun = false;

function maybeShowTrayHint(): void {
  if (trayHintShownThisRun) return;
  trayHintShownThisRun = true;
  try {
    if (localStorage.getItem(TRAY_HINT_KEY) === '1') return;
    localStorage.setItem(TRAY_HINT_KEY, '1');
  } catch {
    /* 存储不可用：按本次运行只提示一次 */
  }
  toast(
    'info',
    fmt('tray.hint.stillRunning', { quit: t('tray.quit'), setting: t('settings.tray') }),
    {
      sticky: true,
      action: { label: t('act.goSettings'), onClick: () => deepLink('settings', 'set-tray') },
    },
  );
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
  // 读 state 之前先铺上次生效的 token，避免换肤后重启闪一帧旧色（§11-15）
  primeSkinFromCache();
  installTips();
  // 「更多」/「⋯」下拉：点别处、Esc、焦点离开都收起（IR2-G-19）
  installDisclosureMenus();
  // 深链的切页动作：activateTab 还要管滚动复位、懒加载重拉与按指纹补渲染
  initDeepLink(activateTab);
  onSkinImageFailed(() => {
    toast('warn', t('skin.imageFailed'));
  });
  // 「基底 = 跟随系统」时，系统换深浅色不会带来任何 state 变化，只能自己听
  onSystemSchemeChange(() => {
    scheduleRender();
  });
  // 主窗从托盘 / 最小化恢复：停在战绩页时补上隐藏期间攒下的刷新（IR2-H-05）
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'hidden' && activeTab() === 'matches') {
      refetchMatchesIfStale();
    }
  });
  state = await api.getState();
  maybeToastRestoreNotice(state?.hs);
  bindEvents();
  render();
  syncActionButtons();
  api.onState((s) => {
    if (state && s.seq <= state.seq) return;
    const arenaChanged = !!state && s.arenaRevision !== state.arenaRevision;
    const matchesChanged = !!state && s.matchesRevision !== state.matchesRevision;
    state = s;
    maybeToastRestoreNotice(s.hs);
    if (arenaChanged) scheduleArenaRefetch();
    if (matchesChanged) void maybeRefetchMatches(true);
    scheduleRender();
  });
  api.onClipboardDeck((code) => {
    showClipboardBanner(code);
  });
  // 关窗被拦成「藏进托盘」（IR2-G-13）：第一次给一条常驻提示，主窗下次露面时就在那儿
  api.onMainHiddenToTray(() => maybeShowTrayHint());
  onAsync($('#clipboard-import'), 'click', async () => {
    if (!pendingClipboardCode) return;
    const code = pendingClipboardCode;
    const btn = $('#clipboard-import') as HTMLButtonElement;
    btn.disabled = true;
    // 三个「导入为当前卡组」入口（卡组页导入 / 卡组库「使用」/ 这条横幅）同一套反馈（IR2-G-08）：
    // toast + 卡组页行内提示。此前这里只写卡组页的行内槽——横幅在状态页，成功后横幅一收，
    // 当前页上什么都没说
    try {
      const res = await api.importDeck(code);
      const msg = $('#import-msg');
      msg.textContent = res.ok ? t('deck.import.ok') : deckImportErrText(res.error);
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) {
        hideClipboardBanner();
        toast('ok', t('decklib.used'));
      } else {
        // 导入失败：保留 banner 并就地给出失败提示，避免无反馈（原因码见 deckImportErrText）
        $('#clipboard-banner-text').textContent = deckImportErrText(res.error);
        toast('err', deckImportErrText(res.error));
      }
    } catch {
      // IPC 拒绝同样就地提示（R-07）
      const msg = $('#import-msg');
      msg.textContent = t('deck.import.err');
      msg.className = 'form-msg err';
      $('#clipboard-banner-text').textContent = t('deck.import.err');
      toast('err', t('deck.import.err'));
    } finally {
      btn.disabled = false;
    }
  });
  $('#clipboard-dismiss').addEventListener('click', () => hideClipboardBanner());
  // 悬浮层「更多设置…」深链（§6.1 工具 1 / §4.3）
  api.onFocusMain(({ tab, anchor }) => {
    deepLink(tab, anchor);
  });
  // 悬浮层的次要提示统一落到主窗 toast（§6.1 工具 3）
  api.onOverlayNotify(({ kind, key }) => {
    toast(toToastKind(kind), t(key), overlayNotifyOptions(key));
  });
  api.rendererReady();
}

/** createMainApp 的返回面：入口只调 start；render 给 DOM 用例同步刷一帧（不经 rAF） */
export interface MainAppHandle {
  /** 装致命错误兜底并跑 main()；返回的 Promise 在 main 结束（或失败落横幅）后 resolve */
  start(): Promise<void>;
  /** 立即渲染一帧（与 IPC 推送后 rAF 合并的那一帧同一个函数） */
  render(): void;
}

/**
 * 主窗工厂（D1-14）：原先 import 期执行的初始化（注入共享 state 闭包、渲染层日志落盘、
 * 取悬停大图宿主、各页模块的宿主注入）按原顺序挪到这里；取桥与 start() 留在 app.entry.ts。
 * 一个页面只建一次——各页模块本身是模块级单例。
 */
export function createMainApp(bridge: MainApi): MainAppHandle {
  api = bridge;
  // 共享模块（i18n / 卡行 / 弹层）经此闭包读取本窗口最新 state
  initSharedState(() => state);
  // 渲染层异常同时落主进程日志（EN-07）：横幅照旧，另经 renderer-log 通道写盘
  setRendererLogSink((level, message) => api.rendererLog(level, message));
  mainCardPop = $('#main-card-pop');
  cardPopCtl = createMainCardPop();
  initTabModules();
  return {
    start(): Promise<void> {
      // 致命错误兜底（R-02）：全局 unhandledrejection / error + main() 拒绝都落到顶部横幅（shared/fatal.ts）
      bindFatalHandlers();
      return main().catch((err: unknown) => showFatalBanner(err, 'init'));
    },
    render,
  };
}
