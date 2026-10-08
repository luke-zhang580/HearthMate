import { reportRendererError, setRendererLogSink } from './shared/fatal.js';
import { initSharedState } from './shared/context.js';
import {
  applyI18nAttrs,
  t,
  fmt,
  fmtOr,
  tEnumOr,
  tOr,
  displayDeckName,
  isArenaGameType,
} from './shared/i18n.js';
import { applySkinIfChanged, applySkinVMIfChanged, onSystemSchemeChange } from './skin.js';
import { hideTip, installTips, setTip, setTipKv } from './ui/tip.js';
import {
  icon,
  OVERLAY_ROW_STYLE,
  setIconId,
  shape,
  type ShapeTone,
} from './overlayConstructed/ui.js';
import { makeRenderScheduler } from './shared/schedule.js';
import { refocusKey } from './shared/dom.js';
import { initOverlayBoard, renderSecretCandidates } from './overlayBoard.js';
import { activeTileLoader } from './shared/tileLoader.js';
import { buildCardRow, buildUnknownRow, type CardRowOpts } from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';
import { initOverlayBg, renderBgPanel } from './overlayBg.js';
import { metaOf, metaNum } from './overlayMath.js';
import { errorText, readingMs } from '../../shared/format.js';
import {
  cardPopPosition,
  fitMoreTotal,
  genPoolSearchEnabled,
  graveTotalCount,
  isSoloPanelName,
  autoExpandKeys,
  OVERLAY_HOVER_CONTAINERS,
  OPP_HAND_PREPARED_ICON,
  deckIndexOf,
  overlayFoldFamily,
  parseOverlayHotkey,
  SOLO_PANEL_NAMES,
  type OverlayAvoidZoneId,
  type SoloPanelName,
  arenaDraftStageRect,
  handMarkersStageRect,
  overlayAvoidZones,
  overlayDefaultPanelPos,
  overlayEffectiveScale,
  overlayFontPx,
  overlayPanelTopAvoiding,
  overlayPanelWidth,
  overlayTextHaloOn,
  secretCandsPlacement,
  type OverlayScreenRect,
  overlayPhase,
  overlaySettling,
  fitPopExtraRows,
  fitPopKeepItems,
  popArtMaxHeightVh,
  sceneI18nKey,
  synergyKeySet,
  turnChimeVolume,
} from '../../shared/overlay.js';
import {
  applySynergyKeys,
  clearSynergy,
  createPopSynergy,
  type SynergyDetail,
} from './shared/synergy.js';
import {
  initOverlayConstructed,
  invalidateOverlayFps,
  mulliganAvoidRects,
  renderArenaDraftPanel,
  renderMulliganStage,
  renderDeckPanel,
  renderOppPanel,
  renderOppHandMarkers,
} from './overlayConstructed.js';
import {
  initOverlayFrame,
  positionPanel,
  applySize,
  applyAutoMaxHeight,
  fitBodiesZoom,
  enqueueZoom,
  bindBodyLoadRefit,
  bindDrag,
  bindResize,
  isPointerHeld,
  migrateLegacyPositions,
  syncClickThroughLock,
  type LegacyPosJob,
} from './overlayFrame.js';
import {
  initOverlayHud,
  secretSection,
  graveSection,
  effectsSection,
  playOrderSection,
  discoverSection,
  fillFooterThink,
  sessionFootPill,
  patchFooterThink,
  patchCounters,
  patchHeroHp,
  renderStreamerMasks,
  noteStreamerGameFlow,
  updateTurnElapsed,
  ensureTurnElapsedTimer,
  metaForIds,
  metaSourcesForIds,
  getGraveMineCollapsed,
  getGraveOppCollapsed,
  setGraveCollapsed,
} from './overlayHud.js';

/** 独立窗口单面板：?panel=deck|opp；全屏悬浮层为空（createOverlay 里按 location 取） */
let soloPanel: string | null = null;

let state: AppState | null = null;

/**
 * 本窗口的宿主桥（OverlayApi 最小面）：tauri/api.ts 的 shim。
 * 取桥在入口 overlay.entry.ts（shared/bridge.ts），经 createOverlay 注入；本模块 import 期
 * 不取桥、不碰 DOM，happy-dom 用例可带一份假桥加载它（D1-14）。
 */
let api!: OverlayApi;
/**
 * 悬浮层分区折叠（默认展开）。
 *
 * 键集是**开放**的：除了下面这几把固定钥匙，备牌区还会按组动态追加
 * `spare:<ownerCardId>`（shared/overlay.spareFoldKey）——一局里可以有好几组备牌，
 * 共用一把钥匙时折起一组会把其余几组一起折掉。按族处理的逻辑一律过
 * `overlayFoldFamily()`，于是动态键跟着基键 `spare` 的语义走。
 */
const overlayFold: Record<string, boolean> = {
  secrets: false,
  fxMine: false,
  fxOpp: false,
  poMine: false,
  poOpp: false,
  /** 备牌区：默认展开，允许手动收起；跨局重置为展开。按组动态键的缺省值也读它 */
  spare: false,
  /** 我方手牌区：与备牌同档——默认展开、允许手动收起，场景切换不得替用户重新展开 */
  myHand: false,
};
/** 折叠键：上面的固定键，或 `spare:<ownerCardId>` 这类带后缀的动态键 */
type OverlayFoldKey = string;

function bindOverlayFold(head: HTMLElement, key: OverlayFoldKey): void {
  head.style.cursor = 'pointer';
  makeKeyboardClickable(head);
  // 标题每帧随面板重建：展开态直接按当前折叠表写（UI-17），焦点身份给重建后找回用（UI-10）
  head.setAttribute('aria-expanded', String(!overlayFold[key]));
  head.dataset.focusKey = `fold:${key}`;
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    overlayFold[key] = !overlayFold[key];
    rerenderKeepingFocus(head);
  });
}

/**
 * 折叠标题点击 / 回车后整面板重建：旧标题节点被换掉，键盘焦点会掉回 <body>。
 * 重建前焦点在它身上，就按 data-focus-key 聚焦新节点（UI-10）。
 */
function rerenderKeepingFocus(head: HTMLElement): void {
  const key = document.activeElement === head ? head.dataset.focusKey : undefined;
  render();
  if (key && !head.isConnected) refocusKey(document, key);
}

/** 上一帧 myTurn（对局中），用于回合提示音 */
let lastOverlayMyTurn = false;

function makeKeyboardClickable(el: HTMLElement): void {
  el.tabIndex = 0;
  el.setAttribute('role', 'button');
  el.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    event.preventDefault();
    el.click();
  });
}

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;
/* 宿主节点：createOverlay → queryOverlayHosts 取（import 期不碰 DOM，D1-14） */
let deckPanel!: HTMLElement;
let oppPanel!: HTMLElement;
let bgPanel!: HTMLElement;
let arenaDraftPanel: HTMLElement | null = null;
let arenaDraftStage: HTMLElement | null = null;
let mulliganStage: HTMLElement | null = null;
let oppHandMarkersStage: HTMLElement | null = null;
let cardPop!: HTMLElement;
let streamerMask: HTMLElement | null = null;
let streamerMaskBg: HTMLElement | null = null;

/**
 * ?panel= 名字 → 面板元素（solo 布局与 main() 的「只留自己」共用一张表）。
 * Record<SoloPanelName,…> 保证名单里新增面板时这里编译期就会缺键报错。
 */
let panelByName!: Record<SoloPanelName, HTMLElement | null>;

function queryOverlayHosts(): void {
  deckPanel = $('#deck-panel');
  oppPanel = $('#opp-panel');
  bgPanel = $('#bg-panel');
  arenaDraftPanel = document.getElementById('arena-draft-panel');
  arenaDraftStage = document.getElementById('arena-draft-stage');
  mulliganStage = document.getElementById('mulligan-stage');
  oppHandMarkersStage = document.getElementById('opp-hand-markers');
  cardPop = $('#card-pop');
  streamerMask = document.getElementById('streamer-mask');
  streamerMaskBg = document.getElementById('streamer-mask-bg');
  panelByName = {
    deck: deckPanel,
    opp: oppPanel,
    bg: bgPanel,
    arena: arenaDraftPanel,
  };
}

/** 枚举翻译（缺 raw 回退空串，与主窗 misc.unknown 不同）；口径单源见 i18n.tEnumOr */
function tEnum(prefix: string, raw?: string): string {
  return tEnumOr(prefix, raw, t('misc.unknown'));
}

/* ---------- 卡行 tile 背景懒加载（P2-15c，战棋池方案共享化） ---------- */
/**
 * 面板 build 期间由 withTileLoader 把共享槽位指到自己的 loader（shared/tileLoader.ts，
 * try/finally 保证出口恢复），期间所有 mkRow（含各区块构建器）自动走懒加载；
 * 槽位为 null 时 mkRow 保持同步写背景（战棋主区、弹层等小列表）。
 */
function mkRow(opts: CardRowOpts): HTMLElement {
  return buildCardRow(OVERLAY_ROW_STYLE, opts, activeTileLoader());
}

/**
 * 内容指纹直接用共享 contentFp（默认稳定哨兵 fp:err，不再令面板每帧 dirty 空转）。
 * IPC 连续 'state' 合并成一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建）。
 */
const { render, scheduleRender } = makeRenderScheduler(renderOverlayFrame);

/** 各子模块的宿主注入（createOverlay 调；原为模块顶层语句，D1-14 挪进工厂，顺序不变） */
function initOverlayModules(): void {
  initOverlayFrame({
    soloPanel,
    api,
    deckPanel,
    oppPanel,
  });
  initOverlayHud({
    soloPanel,
    $,
    mkRow,
    api,
    render,
    scheduleRender,
    makeKeyboardClickable,
    bindOverlayFold,
    overlayFold,
    tEnum,
    streamerMask,
    streamerMaskBg,
  });
  initOverlayConstructed({
    soloPanel,
    deckPanel,
    oppPanel,
    bgPanel,
    arenaDraftPanel,
    arenaDraftStage,
    mulliganStage,
    $,
    mkRow,
    tEnum,
    api,
    render,
    makeKeyboardClickable,
    bindOverlayFold,
    secretSection,
    graveSection,
    effectsSection,
    playOrderSection,
    discoverSection,
    fillFooterThink,
    sessionFootPill,
    unknownRow,
    overlayFold,
    get graveMineCollapsed() {
      return getGraveMineCollapsed();
    },
    get graveOppCollapsed() {
      return getGraveOppCollapsed();
    },
    metaForIds,
    metaSourcesForIds,
    updateTurnElapsed,
    ensureTurnElapsedTimer,
    // IR-F-07-r1：卡组面板被热键收起时，整局告警改走对手面板告警行
    deckPanelHotkeyHidden: () => hotkeyHiddenPanels.has('deck'),
    positionPanel,
  });
  initOverlayBoard({
    toggleSecret: (cardId) => api.toggleSecret(cardId),
    showCardPop: (cardId, anchor) => {
      void cardPopCtl.show(cardId, anchor).catch(() => hideCardPop());
    },
    makeKeyboardClickable,
  });
  initOverlayBg({
    soloPanel,
    bgPanel,
    $,
    mkRow,
    render,
    makeKeyboardClickable,
    tEnum,
    api,
  });
}

/**
 * 贴屏浮窗（奥秘候选）。on=false 时渲染函数自己加 hidden 并清空，所以隐藏路径也要走
 * 这里，指纹才不会和 DOM 脱节（同 O-01 的教训）。节流收在 overlayBoard 内部那份指纹上，
 * 这里刻意不再套一层——外层指纹漏字段就会把内容冻住（D1 的教训）。
 */
function renderOverlayBoard(secOn: boolean): void {
  renderSecretCandidates(secOn ? (state?.secrets ?? null) : null, secOn);
}

/**
 * 每帧都要重刷的「窗壳」：语言、皮肤 token、缩放分母、穿透锁定标记、阶段与默认展开集、
 * 面板根字号。与面板内容无关，不看面板指纹，整段跑一遍——除皮肤外这几样加起来只是
 * 十几次属性写入，比为它们各维护一份指纹便宜；皮肤要写几十个 token、落 localStorage，
 * 单独走 skin.applySkinVMIfChanged 的守卫（分片对象 / 内容不变不重写，UI-05）。
 */
/** 上次回写 data-i18n-aria 时的语言：只在切语言时重扫整棵 DOM */
let lastI18nAttrsLang = '';

function applyFrameChrome(s: AppSettings): void {
  document.documentElement.lang = state!.lang;
  // 工具条按钮 / 拖柄的 aria-label 走 data-i18n-aria（UI-16：此前 16 处英文写死）
  if (state!.lang !== lastI18nAttrsLang) {
    lastI18nAttrsLang = state!.lang;
    applyI18nAttrs(document);
  }
  // §7.5 悬浮层注入点：皮肤 token + `--panel-alpha`（按 preset / 面板面明暗钳制）统一交给
  // skin.ts，渲染层不再另写 --panel-alpha，避免两处打架。
  // WASM 批 3「皮肤单源」：令牌表与宿主属性由宿主算好随 `skin` 分片下发（SkinFrameVM），这里只按
  // 本窗口（悬浮层 / 独立面板窗都取 overlay 那套）与系统深浅色（跟随系统时取 autoLight）挑一套写进去；
  // 分片对象没换、或换了对象但挑出来的内容相同，都不重写、不写 localStorage（UI-05）。
  // 分片缺席（宿主恒给；只有老宿主 / 没带 skin 的 DOM 夹具）或形状不对（`false`：不是完整的 SkinFrameVM，
  // 只在契约漂移时出现，NEW-r12-ts-overlay-skin-01）时回落到按设置派生（主窗那条路径，指纹守卫
  // SKIN_FP_KEYS + 系统深浅色 + 宿主）。形状不对的分片不记进 VM 守卫，下一帧照样先判再回落。
  try {
    const frame = state!.skin;
    if (frame == null || applySkinVMIfChanged(frame) === false) {
      applySkinIfChanged({ ...s, overlayOpacity: s.overlayOpacity });
    }
  } catch (err) {
    // 皮肤是装饰层：解析失败不能连累整帧渲染（否则悬浮层直接白屏挂 fatal 横幅）
    console.error('[overlay] applySkin failed:', err);
    document.documentElement.style.setProperty('--panel-alpha', String(s.overlayOpacity));
  }
  // UI-07：面板实际不透明度（皮肤按预设 / 基底钳过的 --panel-alpha）< .7 时文字加光晕（CSS data-halo）
  const panelAlpha = Number.parseFloat(
    document.documentElement.style.getPropertyValue('--panel-alpha'),
  );
  document.documentElement.dataset.halo = overlayTextHaloOn(panelAlpha, !!soloPanel) ? 'on' : 'off';
  // §2.2 字号兜底公式的分母 = 面板实际缩放（UI-06：自动基准 × 用户倍率）；独立面板窗由 OS 缩放，
  // 面板本身不 scale，故恒 1。按 vh 落位的部件（奥秘候选）自己已随客户区缩放，只吃用户倍率
  document.documentElement.style.setProperty(
    '--overlay-scale',
    String(soloPanel ? 1 : overlayEffectiveScale(s.overlayScale, innerHeight)),
  );
  document.documentElement.style.setProperty(
    '--overlay-user-scale',
    String(soloPanel ? 1 : s.overlayScale),
  );
  // 穿透锁定时工具条整体隐藏（CSS html[data-locked='true']）；solo 窗常显
  if (soloPanel) delete document.documentElement.dataset.locked;
  else document.documentElement.dataset.locked = s.clickThroughLocked ? 'true' : 'false';
  // 布局校准层（UX-1）：解锁态预览时常显避让区；拖动 / 拉伸中由 overlayFrame 另打 data-dragging
  document.documentElement.dataset.calib =
    !soloPanel && !s.clickThroughLocked && s.overlayPreview ? 'preview' : 'off';
  renderCalibZones();
  applyPhase(s);
  applyDefaultBlockSets(s);

  // 字号倍率注入点（IR-F-15）：不在 .panel 里的部件——贴屏奥秘浮窗、对手手牌标记层、卡牌弹层、
  // 校准层标签——按 `--overlay-font-scale` 缩字号（overlay.css / components-overlay.css），此前全仓没人写它，
  // 工具条 / 设置里的「字号」对这几块无效。面板本身走下面的行内 px，同一个设置值
  const fontScale = Number.isFinite(s.overlayFontScale) ? s.overlayFontScale : 1;
  document.documentElement.style.setProperty('--overlay-font-scale', String(fontScale));
  // 根字号驱动面板内 em 文字缩放（布局尺寸仍用 px）
  const fontPx = `${overlayFontPx(s.overlayFontScale)}px`;
  deckPanel.style.fontSize = fontPx;
  oppPanel.style.fontSize = fontPx;
  if (bgPanel) bgPanel.style.fontSize = fontPx;
  if (arenaDraftPanel) arenaDraftPanel.style.fontSize = fontPx;
  // 穿透锁翻转时上次已发的穿透值失效（O-22）
  const locked = !!s.clickThroughLocked;
  syncClickThroughLock(locked);
  // 锁上的那一帧收起浮层（IR-F-06）：托盘 / 主窗 / 工具条三条锁定路径都经由设置回推到这里
  if (!soloPanel && locked && lastChromeLocked === false) collapseFloatingPops();
  lastChromeLocked = locked;
}

/** 上一帧窗壳的穿透锁定值（IR-F-06 判「锁上」这一翻转）；null = 首帧，首帧不算翻转 */
let lastChromeLocked: boolean | null = null;

/**
 * 锁定后窗口整体穿透：图例、工具弹层、卡牌大图（含点击钉住的）、自绘说明都等不来点击与 mouseout，
 * 留着就是一块关不掉的浮层压在游戏上，直到解锁再点（IR-F-06）。锁定的来源——托盘 / 主窗
 * （宿主翻设置后推帧）、工具条锁定按钮（写设置后回推）、锁定热键（事件可能先于新一帧到达）——
 * 都走这里；解锁不收（解锁正是为了交互）。
 */
function collapseFloatingPops(): void {
  closeToolPops();
  hideLegend();
  hideCardPop();
  // 自绘说明同理：锁上后等不来 mouseout（与松开 Alt 退出临时交互同一处理）
  hideTip();
}

/** 避让区 → 标签文案键（两个英雄簇共用一个名字） */
const CALIB_ZONE_LABEL: Record<OverlayAvoidZoneId, string> = {
  endTurn: 'overlay.zone.endTurn',
  history: 'overlay.zone.history',
  heroOpp: 'overlay.zone.hero',
  heroMine: 'overlay.zone.hero',
  oppHand: 'overlay.zone.oppHand',
};
/** 上次重建校准层时的客户区尺寸 + 语言：没变就不碰 DOM */
let lastCalibKey = '';

/**
 * 布局校准层（UX-1）：按当前客户区画出避让区虚线框（shared/overlay.overlayAvoidZones）。
 * 显隐只靠 CSS（html[data-calib] / [data-dragging]），这里只在尺寸或语言变了时重建内容。
 */
function renderCalibZones(): void {
  const host = document.getElementById('calib-zones');
  if (!host || soloPanel) return;
  const key = `${innerWidth}x${innerHeight}|${state?.lang ?? ''}`;
  if (key === lastCalibKey) return;
  lastCalibKey = key;
  host.replaceChildren();
  for (const zone of overlayAvoidZones(innerWidth, innerHeight)) {
    const box = document.createElement('div');
    box.className = 'calib-zone';
    box.dataset.zone = zone.id;
    box.style.left = `${zone.x}px`;
    box.style.top = `${zone.y}px`;
    box.style.width = `${zone.w}px`;
    box.style.height = `${zone.h}px`;
    const label = document.createElement('span');
    label.className = 'calib-zone-label';
    label.textContent = t(CALIB_ZONE_LABEL[zone.id]);
    box.append(label);
    host.append(box);
  }
}

/**
 * 独立面板窗开着（extraWindows）时的全屏层（IR-F-03）：卡组 / 对手 / 战棋 / 竞技场列表面板都在
 * 副屏独立窗里，全屏层不再各画一份，只收起不清 DOM（指纹保留，关掉独立窗后按内容补渲染）；
 * 留牌 / 三选一舞台、对手手牌标记、主播遮罩这些贴在游戏画面上的部件照常画（贴屏奥秘浮窗只在普通
 * 模式画——`boardBase` 看 `normal`；独立面板窗只在专家模式可开，那时奥秘在副屏「对手」窗里，IR2-D-09）——
 * 主播与非主播同一口径（旧实现非主播两处各一份，主播反而把舞台与标记一起清掉）。
 * 独立面板窗（soloPanel）自己不走这条。
 */
function panelsDetached(s: AppSettings): boolean {
  return !soloPanel && !!s.extraWindows;
}

/** 上一帧是否处于「面板在独立窗」口径：翻转那一帧收起可能锚在面板行上的卡牌大图 */
let lastPanelsDetached = false;

function hideDetachedPanels(): void {
  deckPanel.classList.add('hidden');
  oppPanel.classList.add('hidden');
  if (bgPanel) bgPanel.classList.add('hidden');
  if (arenaDraftPanel) arenaDraftPanel.classList.add('hidden');
}

/** layoutPanels 的产出：两块主面板是否固定高度 + 我方面板屏上矩形（贴屏部件据此让位） */
interface PanelLayout {
  deckExplicitH: boolean;
  oppExplicitH: boolean;
  /** 我方面板屏上左上角与宽（全屏层；独立面板窗为 null） */
  deckRect: { x: number; y: number; w: number } | null;
}

/**
 * 留牌期让位（IR2-F-04）：面板横向压住评分格、上缘又在评分格底边之上时，本帧把上缘挪到评分格下方
 * （不落盘，留牌结束即回到原位）。拖动 / 拉伸中的面板归指针管，不动。
 * @returns 本帧面板实际上缘（没有落位时 undefined）
 */
function yieldToMulligan(
  panel: HTMLElement,
  pos: { x: number; y: number } | null,
  width: number,
  rects: readonly OverlayScreenRect[],
): number | undefined {
  if (!pos) return undefined;
  if (!rects.length || isPointerHeld(panel)) return pos.y;
  const y = overlayPanelTopAvoiding({ x: pos.x, y: pos.y, w: width }, rects);
  if (y !== pos.y) panel.style.top = `${y}px`;
  return y;
}

/**
 * 面板几何：独立面板窗铺满窗口，全屏层按设置落位 / 缩放 / 定高。
 * @returns 两块主面板是不是被用户拖成了固定高度（决定后面要不要测内容缩放）与我方面板屏上矩形
 */
function layoutPanels(s: AppSettings): PanelLayout {
  if (isSoloPanelName(soloPanel)) {
    for (const name of SOLO_PANEL_NAMES) {
      const el = panelByName[name];
      if (!el) continue;
      if (name === soloPanel) {
        el.classList.remove('hidden');
        el.style.transform = '';
        el.style.width = '100%';
        el.style.height = '100%';
        el.style.maxHeight = 'none';
        el.style.left = '';
        el.style.top = '';
        el.style.position = 'static';
      } else {
        el.classList.add('hidden');
      }
    }
    return {
      deckExplicitH: soloPanel === 'deck',
      oppExplicitH: soloPanel === 'opp',
      deckRect: null,
    };
  } else {
    // UI-06：面板实际缩放 = 自动基准（客户区高 / 1080，夹 0.8–2）× 用户倍率
    const scale = overlayEffectiveScale(s.overlayScale, innerHeight);
    // 屏上实际宽：带锚点的位置按它折算（D-7，贴右的面板要知道自己多宽才能贴住右缘）
    const deckW = overlayPanelWidth(s.overlaySizeDeck.w) * scale;
    const oppW = overlayPanelWidth(s.overlaySizeOpp.w) * scale;
    const listW = 280 * scale;
    // 留牌期评分格（IR2-F-04）：压住它的面板本帧让到它下方
    const mullRects = mulliganAvoidRects();
    // UI-02 / IR2-F-05：没拖过的面板按客户区比例落位、贴紧屏边；16:10 / 4:3 上我方面板让到结束回合下方
    const deckDef = overlayDefaultPanelPos('right', deckW, innerWidth, innerHeight);
    const oppDef = overlayDefaultPanelPos('left', oppW, innerWidth, innerHeight);
    const deckPos = positionPanel(deckPanel, s.overlayPosDeck, deckDef.x, deckDef.y, deckW);
    const oppPos = positionPanel(oppPanel, s.overlayPosOpp, oppDef.x, oppDef.y, oppW);
    const deckTop = yieldToMulligan(deckPanel, deckPos, deckW, mullRects);
    const oppTop = yieldToMulligan(oppPanel, oppPos, oppW, mullRects);
    if (bgPanel) {
      const bgDef = overlayDefaultPanelPos('left', listW, innerWidth, innerHeight);
      const bgPos = positionPanel(
        bgPanel,
        s.overlayPosBg ?? { x: -1, y: -1 },
        bgDef.x,
        bgDef.y,
        listW,
      );
      const bgTop = yieldToMulligan(bgPanel, bgPos, listW, mullRects);
      bgPanel.style.width = '280px';
      bgPanel.style.transform = `scale(${scale})`;
      // 战棋面板只有自动高度：上限按上缘与缩放折算，拖低 / 放大后底部不掉出屏外（IR-F-08）
      applyAutoMaxHeight(bgPanel, bgTop ?? bgPanel.offsetTop, scale);
    }
    // 全屏选秀用卡下舞台（CSS vh），不再定位可拖列表面板
    if (arenaDraftPanel && !arenaDraftPanel.classList.contains('hidden')) {
      positionPanel(
        arenaDraftPanel,
        s.overlayPosArena ?? { x: -1, y: -1 },
        Math.max(28, (innerWidth - 280) / 2),
        28,
        listW,
      );
      arenaDraftPanel.style.width = '280px';
      arenaDraftPanel.style.transform = `scale(${scale})`;
    }
    applySize(deckPanel, s.overlaySizeDeck, deckTop);
    applySize(oppPanel, s.overlaySizeOpp, oppTop);
    deckPanel.style.transform = `scale(${scale})`;
    oppPanel.style.transform = `scale(${scale})`;
    // D-7：旧版绝对像素位置迁移成锚边 + 比例（只在客户区可信时，每键每会话至多一次）
    if (positionsTrusted(s)) migrateLegacyPositions(s, legacyPosJobs(deckW, oppW, listW));
    return {
      deckExplicitH: s.overlaySizeDeck.h > 0,
      oppExplicitH: s.overlaySizeOpp.h > 0,
      deckRect: deckPos ? { x: deckPos.x, y: deckTop ?? deckPos.y, w: deckW } : null,
    };
  }
}

/** 上次写进奥秘浮窗的落位（left,width）：没变就不碰 style（样式写入会触发命中矩形重采） */
let lastSecretGeom = '';

/**
 * 奥秘候选浮窗与我方面板互避（IR2-F-03）：浮窗左缘固定在中线 +24vh、宽随「字号 × 悬浮层大小」长，
 * 我方面板贴右缘往左长，此前谁也不知道谁（4:3 出厂压 91px，缩放 ≥1.3 盖住面板头部与前两行）。
 * 面板在屏上且挡在浮窗右侧时，按 shared/overlay.secretCandsPlacement 先缩宽、再左移；
 * 面板被热键收起 / 在独立窗 / 整块在浮窗下方时照缺省。独立面板窗不出浮窗。
 */
function placeSecretCands(s: AppSettings, deckRect: PanelLayout['deckRect']): void {
  const el = document.getElementById('secret-cands');
  if (!el || soloPanel || el.classList.contains('hidden')) return;
  const deckOnScreen =
    !!deckRect && !deckPanel.classList.contains('hidden') && !hotkeyHiddenPanels.has('deck');
  const p = secretCandsPlacement({
    innerW: innerWidth,
    innerH: innerHeight,
    fontScale: s.overlayFontScale ?? 1,
    userScale: s.overlayScale ?? 1,
    avoid: deckOnScreen ? deckRect : null,
  });
  const geom = `${p.left},${p.width}`;
  if (geom === lastSecretGeom && el.style.left) return;
  lastSecretGeom = geom;
  el.style.left = `${p.left}px`;
  el.style.width = `${p.width}px`;
}

/**
 * 客户区可信（D-7 迁移的前提）：对局中或预览中——悬浮层此时已按跟窗 / 回落几何贴好并显示在屏上，
 * 旧像素就是在这个坐标系里拖出来的；尺寸太小多半是建窗 / 登录期的过渡窗口，不拿它解读旧值。
 */
function positionsTrusted(s: AppSettings): boolean {
  return !!(state?.game.inGame || s.overlayPreview) && innerWidth >= 400 && innerHeight >= 300;
}

/** 六个像素位置键各自的迁移口径（D-7）：列表面板贴边、三类舞台相对居中缺省 */
function legacyPosJobs(deckW: number, oppW: number, listW: number): LegacyPosJob[] {
  const stageW = arenaDraftStageRect(innerWidth, innerHeight).width;
  const jobs: LegacyPosJob[] = [
    { key: 'overlayPosDeck', el: deckPanel, width: deckW, mode: 'edge' },
    { key: 'overlayPosOpp', el: oppPanel, width: oppW, mode: 'edge' },
    { key: 'overlayPosBg', el: bgPanel, width: listW, mode: 'edge' },
    // 全屏层里 overlayPosArena 落的是三选一舞台（列表面板只在独立窗出现，独立窗不迁移）
    { key: 'overlayPosArena', el: arenaDraftStage, width: stageW, mode: 'center' },
    { key: 'overlayPosMulligan', el: mulliganStage, width: stageW, mode: 'center' },
    {
      key: 'overlayPosOppHandMarkers',
      el: oppHandMarkersStage,
      width: handMarkersStageRect(innerWidth, innerHeight).width,
      mode: 'center',
    },
  ];
  // 本窗口没有这个宿主（精简 HTML / 测试）就不迁它的键：落位与迁移必须是同一个元素
  return jobs.filter((j) => j.el !== null);
}

function renderOverlayFrame(): void {
  if (!state) return;
  const s = state.settings;
  const normal = state.settings.uiMode !== 'expert';
  applyFrameChrome(s);
  // 新一局开始：热键收起的面板放回来（IR-F-18）。放在各面板渲染之前——对手面板的告警出口
  // （IR-F-07-r1）与帧末的 applyHotkeyPanelHides 都读这份集合
  resetHotkeyHidesOnNewMatch();

  // IR-F-03：面板在独立窗里时全屏层只画贴屏部件（舞台 / 手牌标记 / 奥秘浮窗 / 主播遮罩）
  const detached = panelsDetached(s);
  if (detached !== lastPanelsDetached) {
    lastPanelsDetached = detached;
    if (cardPopCtl.activeCardId()) hideCardPop();
  }

  const { deckExplicitH, oppExplicitH, deckRect } = layoutPanels(s);

  const { drafting, dirty: arenaDirty } = renderArenaDraftPanel();
  const { dirty: mullDirty } = renderMulliganStage();
  const skipPanels = drafting || detached;
  const deckDirty = skipPanels ? false : renderDeckPanel();
  const oppDirty = skipPanels ? false : renderOppPanel();
  const bgDirty = skipPanels ? false : renderBgPanel();
  if (detached) hideDetachedPanels();
  // 贴屏浮窗只属于全屏战场视图：独立面板窗（?panel=）与选秀期都不出。
  // soloPanel / overlayEnabled / inGame 三项与手牌弧形条同口径——少了 inGame，
  // 对局结束回到炉石主界面时它会继续糊在屏幕中央。showSecrets 关掉时也必须真的不出。
  const boardBase = normal && !soloPanel && !drafting && !!s.overlayEnabled && state.game.inGame;
  renderOverlayBoard(boardBase && !!s.showSecrets);
  placeSecretCands(s, deckRect);
  // 对手手牌标记层：显隐口径在 shared/overlay.oppHandMarkersShouldShow（普通 / 专家两档都出，
  // ROADMAP U2「对手手牌是对局事实类」）；选秀期整屏是三选一舞台，标记层让位
  const handMarksDirty = drafting ? false : renderOppHandMarkers();
  renderStreamerMasks();

  // 思考时间每秒变，不进内容指纹；跳过重建时只改这一行文本
  patchFooterThink($('#deck-footer'));
  // 先刷新徽章再测缩放：徽章在 .panel-body 外，增减会改变内容区可用高度
  const counterRefit = patchCounters();
  patchHeroHp();

  const zoomJobs: { panel: HTMLElement; explicitH: boolean }[] = [];
  if (soloPanel === 'deck' || soloPanel === 'opp') {
    const active = soloPanel === 'deck' ? deckPanel : oppPanel;
    const dirty = (soloPanel === 'deck' ? deckDirty : oppDirty) || counterRefit[soloPanel];
    enqueueZoom(active, soloPanel, dirty, true, zoomJobs);
  } else {
    enqueueZoom(deckPanel, 'deck', deckDirty || counterRefit.deck, deckExplicitH, zoomJobs);
    enqueueZoom(oppPanel, 'opp', oppDirty || counterRefit.opp, oppExplicitH, zoomJobs);
  }
  if (zoomJobs.length) fitBodiesZoom(zoomJobs);

  applyHotkeyPanelHides();
  markJustShown();
  reportCoachHintIfShown();

  const anyDirty = deckDirty || oppDirty || bgDirty || arenaDirty || mullDirty || handMarksDirty;
  if (anyDirty) {
    reconcileCardPop();
    // 面板整建（body.innerHTML = ''）把三档 class 一起清掉了：弹层路径按缓存键集合重涂，
    // 钉住态照旧是钉住态（内存悬停那条路走 applyMemHover 自己的缓存）
    popSynergy.repaint(cardPopCtl.isPinned());
  }
  // 内存读卡悬停高亮：只在 DOM 重建或悬停卡变化时重涂（O-13）
  void applyMemHover(anyDirty);
}

/* ---------- §6.4 四场景默认展开集（本局内只增不减，跨局重置） ---------- */
/** 场景枚举与「本帧该展开哪些键」的决策都在 shared（纯函数，表驱动用例锁死） */
type ScenePhase = import('../../shared/overlay.js').ScenePhase;
/** 本局标识：matchStartedAt 变了就算新一局 */
let lastMatchKey = '';
let lastScenePhase: ScenePhase | '' = '';

/** 本局已**自动**展开过的键：自动展开每键只发生一次，此后手动折叠说了算（见下） */
const autoExpanded = new Set<OverlayFoldKey>();
/** 上一帧的穿透锁定态；与 lastScenePhase 一起决定本函数要不要真干活 */
let lastLocked: boolean | null = null;

function setAllFolds(collapsed: boolean, except?: ReadonlySet<string>): void {
  for (const key of Object.keys(overlayFold)) {
    // 动态键按族对齐：`spare:<id>` 跟着 `spare` 一起被豁免
    if (except?.has(overlayFoldFamily(key))) continue;
    overlayFold[key] = collapsed;
  }
}

/** 把一整族（基键 + 全部带后缀的动态键）写成同一个折叠态 */
function setFoldFamily(family: string, collapsed: boolean): void {
  overlayFold[family] = collapsed;
  for (const key of Object.keys(overlayFold)) {
    if (overlayFoldFamily(key) === family) overlayFold[key] = collapsed;
  }
}

/**
 * 自动展开：只对本局尚未自动展开过的键生效，且只会置 false。
 *
 * 此前专家 / 锁定态每换一次场景就 `setAllFolds(false)` 一遍，于是用户手动折起的
 * 持续物 / 入场序在下一次回合切换时又被打开——一个「关掉了又自己回来」的开关。
 */
function autoExpand(keys: readonly OverlayFoldKey[]): void {
  for (const key of keys) {
    if (autoExpanded.has(key)) continue;
    autoExpanded.add(key);
    overlayFold[key] = false;
  }
}

/**
 * 规则（§6.4）：
 *   · 自动展开本局只发生一次且只增不减——这里只会把 collapsed 置 false，从不置 true；
 *   · 手动折叠 / 展开本局优先（写的是同一批 collapse 键，下一帧不会被覆盖，因为场景没变）；
 *   · 跨局重置为默认集；
 *   · 专家模式全部自动展开；普通模式按 lean 档（持续物 / 入场序等不进面板）；
 *   · 墓地两档都渲染，不跟 lean 一起藏；
 *   · 锁定穿透时按 more 档渲染：B 级展开、C 级标题全可见（计数器另见 patchCounters）。
 */
function applyDefaultBlockSets(s: AppSettings): void {
  const g = state?.game;
  const matchKey = `${g?.matchStartedAt ?? 0}|${g?.inGame ? 1 : 0}`;
  if (matchKey !== lastMatchKey) {
    lastMatchKey = matchKey;
    lastScenePhase = '';
    lastLocked = null;
    autoExpanded.clear();
    // 跨局重置：等待场景全折，进对局后按下面的场景集逐步展开。
    // 备牌默认展开（允许手动收起），不跟 C 级助手区块一起折起来；
    // 按组的动态键（spare:<ownerCardId>）跟着一起回到展开。
    setAllFolds(true);
    setFoldFamily('spare', false);
    // 手牌区不跟 C 级助手区块一起折起来：普通模式下 mull / mine 两个场景直接早退，
    // 折了就整局都展不开，而它是对局事实类区块（ROADMAP U2）。
    overlayFold.myHand = false;
    // 这两族本局不再参与自动展开：它们的折叠态从此只由用户说了算
    autoExpanded.add('spare');
    autoExpanded.add('myHand');
    setGraveCollapsed('mine', false);
    setGraveCollapsed('opp', false);
  }
  const phase: ScenePhase = !g?.inGame ? 'wait' : g.turn <= 1 ? 'mull' : g.myTurn ? 'mine' : 'opp';
  const locked = !!s.clickThroughLocked;
  // 锁定态此前不参与早退判定，于是锁定期间**每一帧**都走一遍全量展开。
  // 锁定翻转本身是要重算的，所以把它一起并进短路条件，而不是整条早退去掉。
  if (phase === lastScenePhase && locked === lastLocked) return;
  const prevPhase = lastScenePhase;
  lastScenePhase = phase;
  lastLocked = locked;
  autoExpand(
    autoExpandKeys({
      phase,
      prevPhase,
      expert: s.uiMode === 'expert',
      locked,
      showEffects: !!s.showEffects,
      showPlayOrder: !!s.showPlayOrder,
      autoExpanded,
      keys: Object.keys(overlayFold),
    }),
  );
}

/* ---------- §2.5 面板进入动画：只在真正由隐到显时播一次 ---------- */
/** 上一帧各面板是否隐藏；首帧按「隐藏」起算（HTML 初始带 .hidden） */
const lastPanelHidden = new WeakMap<HTMLElement, boolean>();

function markJustShown(): void {
  for (const el of [deckPanel, oppPanel, bgPanel, arenaDraftPanel]) {
    if (!el) continue;
    const hidden = el.classList.contains('hidden');
    const prev = lastPanelHidden.get(el) ?? true;
    lastPanelHidden.set(el, hidden);
    if (hidden) {
      el.classList.remove('just-shown');
      continue;
    }
    if (!prev) continue;
    el.classList.add('just-shown');
    setTimeout(() => el.classList.remove('just-shown'), 400);
  }
}

/* ---------- §6.13 等待态 / 局内无卡组 ---------- */
/**
 * `body[data-phase]` 只在预览或独立面板窗设置（§0.2 #30：非预览时窗口本就被
 * overlayShouldShow 隐藏，设了也没人看见，反而会在下一次真进对局前留下空壳）。
 */
let hintReportedThisEpisode = false;
/** 本轮等待态已渲染出教练提示、还没确认显示过（D2-03：提示要真被看见才计数） */
let coachHintPending = false;
/** IPC 自增失败时的会话内退化计数（§6.13：正常路径由主进程落盘） */
let sessionHintsSeen = 0;

function coachVisible(s: AppSettings): boolean {
  return Math.max(s.overlayHintsSeen ?? 0, sessionHintsSeen) < 3;
}

/** 卡组库的后台探测（IR2-G-26）：只在第一次进无卡组态、缓存还没拉过时发一次 */
let deckLibProbe: Promise<unknown> | null = null;

/**
 * 卡组库里有没有存货：缓存（工具条「切换卡组」弹层拉过的那份）没拉过就后台拉一次，
 * 回来后重画一帧，等待卡的签名里带着它，教练行随之换成「用工具条『卡组』换上库里的卡组」。
 */
function deckLibHasDecks(): boolean {
  if (deckLibCache === null && !deckLibProbe) {
    deckLibProbe = loadDeckLib().finally(() => {
      deckLibProbe = null;
      scheduleRender();
    });
  }
  return Array.isArray(deckLibCache) && deckLibCache.length > 0;
}

function waitingButton(labelKey: string, iconId: string, onClick: () => void): HTMLElement {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn';
  btn.append(icon(iconId));
  const span = document.createElement('span');
  span.textContent = t(labelKey);
  btn.append(span);
  btn.addEventListener('click', (e) => {
    e.stopPropagation();
    onClick();
  });
  return btn;
}

function applyPhase(s: AppSettings): void {
  const inGame = !!state?.game.inGame;
  const previewable = !!s.overlayPreview || !!soloPanel;
  const noDeck = !state?.deck?.cards.length;
  // data-phase 在 body 上，CSS 只拿它藏卡组面板自己的内容（#deck-body / #deck-counters / #turn-line，
  // IR-F-04；此前 `.panel-body > :not(.waiting-card)` 连对手 / 战棋面板一起抹白）。仍有几种情况不设：
  //   · 竞技场选秀（局外但舞台 / 列表要显示）；
  //   · 只承载 opp / bg / arena 的独立面板窗（它们没有 .waiting-card 节点）；
  //   · 非预览的全屏层（窗口本就被 overlayShouldShow 隐藏，§0.2 #30）；
  //   · 战棋局：卡组面板整块隐藏（deckPanelHiddenForBg），「未检测到卡组」本来就不是战棋的事；
  //   · 结算画面（inGame=false、胜负已出、炉石仍在 GAMEPLAY）：保留这一局的牌表与结果行（IR-F-04-r1）。
  const phase = overlayPhase({
    previewable,
    drafting: !!state?.hs.arenaOffer,
    deckHosted: !soloPanel || soloPanel === 'deck',
    inGame,
    settling: overlaySettling({ inGame, result: state?.game.result, scene: state?.hs.scene }),
    noDeck,
    bgGame: !!state?.bg,
  });
  if (phase) document.body.dataset.phase = phase;
  else delete document.body.dataset.phase;
  if (!phase) {
    hintReportedThisEpisode = false;
    coachHintPending = false;
  }

  const card = document.getElementById('deck-waiting');
  if (!card) return;
  card.classList.toggle('hidden', !phase);
  if (!phase) {
    // 签名随阶段一起作废：下一轮等待态（哪怕场景相同）要重新渲染、重新计一次显示
    delete card.dataset.sig;
    return;
  }

  const running = !!state?.hs.processRunning;
  const scene = state?.hs.scene ?? '';
  const coach = coachVisible(s);
  // 全局热键实际绑的是「整层显示 / 隐藏」（hotkeys.rs → tray::toggle_overlay_enabled，并落盘），
  // 不是锁定键：教练行按真实绑定与当前按键写（F2-02）
  const hotkey = (s.hotkeyToggleOverlay ?? '').trim();
  // IR2-G-26：无卡组态的教练行要知道卡组库有没有存货（有就指向工具条「卡组」直接换上）
  const libHas = phase === 'nodeck' && deckLibHasDecks();
  const sig = [phase, state?.lang ?? '', running, scene, coach, hotkey, libHas].join('|');
  if (card.dataset.sig === sig) return;
  card.dataset.sig = sig;

  const waiting = phase === 'waiting';
  setIconId(card.querySelector('.head .ic'), waiting ? 'i-hourglass' : 'i-deck');
  const title = card.querySelector<HTMLElement>('.head .t');
  if (title) title.textContent = waiting ? t('waiting.title') : t('waiting.noDeck');

  const stateLine = card.querySelector<HTMLElement>('.state');
  if (stateLine) {
    stateLine.replaceChildren();
    // IR-H-05：`hs.scene` 是内部枚举（"HUB" / "GAMEPLAY" …），此前原样拼进等待卡上屏；
    // 状态页的 sceneLabel（app.ts）已经在做本地化回显，这里改走同一份 scene.* 字典
    // （单源 shared/overlay.sceneI18nKey），缺译时回退「未知场景（原值）」而不是裸英文。
    const sceneText = scene
      ? (state?.i18n[sceneI18nKey(scene)] ??
        fmtOr('scene.unknown', 'Unknown scene ({raw})', { raw: scene }))
      : '';
    // 无卡组态的状态行说「本局没认出卡组」，怎么办交给下面的教练行（IR2-G-26：此前两行取同一个键，
    // 「在主窗粘贴卡组码」说两遍）
    const text = waiting
      ? running
        ? sceneText
          ? `${t('waiting.running')} · ${sceneText}`
          : t('waiting.running')
        : t('waiting.notRunning')
      : t('waiting.noDeckState');
    stateLine.append(icon(waiting && !running ? 'i-warn-f' : 'i-status'));
    const span = document.createElement('span');
    span.textContent = text;
    stateLine.append(span);
    stateLine.classList.toggle('warn', waiting && !running);
    if (scene) setTipKv(stateLine, [[t('status.scene'), scene]]);
    else setTip(stateLine, text);
  }

  const coachHost = card.querySelector<HTMLElement>('.coach');
  if (coachHost) {
    coachHost.replaceChildren();
    if (coach) {
      const lines = waiting
        ? [
            t('waiting.coach1'),
            t('waiting.coach2'),
            hotkey ? fmt('waiting.coach3', { hotkey }) : t('waiting.coach3.noHotkey'),
          ]
        : // 卡组库有存货：工具条第一枚「卡组」就能直接换上，比回主窗粘贴卡组码近（IR2-G-26）
          [libHas ? t('waiting.noDeckCoachLib') : t('waiting.noDeckCoach')];
      for (const line of lines) {
        const row = document.createElement('div');
        row.textContent = line;
        coachHost.append(row);
      }
      // 每显示一次记一次：这里只登记，帧末确认卡片真的在屏上再报（reportCoachHintIfShown）
      if (!hintReportedThisEpisode) coachHintPending = true;
    }
  }

  const btnRow = card.querySelector<HTMLElement>('.btn-row');
  if (btnRow) {
    btnRow.replaceChildren();
    btnRow.append(
      waiting
        ? waitingButton('waiting.openSettings', 'i-settings', () => {
            void api.focusMain('settings');
          })
        : waitingButton('nav.deck', 'i-deck', () => {
            void api.focusMain('deck');
          }),
    );
  }
}

/**
 * 帧末上报教练提示（§6.13：每显示一次记一次，主进程自增并落盘；IPC 不可用时退化为会话内计数）。
 * 放在热键显隐、主播早退之后判：等待卡还在文档里、没收起、卡组面板也没被藏，才算用户看见了。
 * 此前 applyPhase 填完就报，而同一帧的面板重建随即把卡删掉——计数满 3 次后提示永久消失，
 * 用户一次都没看到（D2-03）。
 */
function reportCoachHintIfShown(): void {
  if (!coachHintPending || hintReportedThisEpisode) return;
  const card = document.getElementById('deck-waiting');
  if (!card?.isConnected || card.classList.contains('hidden')) return;
  if (deckPanel.classList.contains('hidden')) return;
  if (!card.querySelector('.coach')?.childElementCount) return;
  coachHintPending = false;
  hintReportedThisEpisode = true;
  void Promise.resolve(api.overlayHintShown()).catch(() => {
    sessionHintsSeen++;
  });
}

/* ---------- §6.1 面板内工具条 ---------- */
/** §6.1 ①：就地缩放档默认关闭（overlayScale 是否放行为 §11 单列议题） */
const INPANEL_SCALE = false;
/**
 * 不透明度档位必须落在设置页滑杆的栅格上（settingsMeta：0.4–1、step 0.02，IR-G1c-07）：
 * 旧档 .55 / .85 不在栅格上，工具条点完设置页滑杆吸附到 .56 / .86、标签却写 55%。
 * .56 恰在浅色皮肤的下限 .55 之上（不会被钳），.86 与 --panel-alpha 的 CSS 缺省同值。
 */
const OPACITY_STEPS = [0.4, 0.56, 0.7, 0.86, 1];
const FONT_STEPS = [0.9, 1, 1.15];
const SCALE_STEPS = [0.8, 0.9, 1, 1.15, 1.3];

type ToolPanelName = 'deck' | 'opp' | 'bg' | 'arena';
const TOOL_PANEL_NAMES: readonly ToolPanelName[] = ['deck', 'opp', 'bg', 'arena'];

function isToolPanelName(v: string): v is ToolPanelName {
  return (TOOL_PANEL_NAMES as readonly string[]).includes(v);
}

const TOOL_SIZE_KEY: Partial<Record<ToolPanelName, 'overlaySizeDeck' | 'overlaySizeOpp'>> = {
  deck: 'overlaySizeDeck',
  opp: 'overlaySizeOpp',
};
const TOOL_POS_KEY: Record<
  ToolPanelName,
  'overlayPosDeck' | 'overlayPosOpp' | 'overlayPosBg' | 'overlayPosArena'
> = {
  deck: 'overlayPosDeck',
  opp: 'overlayPosOpp',
  bg: 'overlayPosBg',
  arena: 'overlayPosArena',
};

/** 本面板的 C 级折叠开关（走既有本地 collapse 键，不写 show*） */
interface BlockToggle {
  label: string;
  collapsed: () => boolean;
  toggle: () => void;
}

function blockToggles(name: ToolPanelName): BlockToggle[] {
  const foldRow = (label: string, key: OverlayFoldKey): BlockToggle => ({
    label,
    collapsed: () => overlayFold[key],
    toggle: () => {
      overlayFold[key] = !overlayFold[key];
    },
  });
  if (name === 'deck') {
    return [
      foldRow(t('overlay.hand'), 'myHand'),
      // 备牌是一族（每组一把钥匙）：工具面板里这一格管整族，逐组的钥匙在面板内的组标题上
      {
        label: t('deck.sideboard'),
        collapsed: () => !!overlayFold.spare,
        toggle: () => setFoldFamily('spare', !overlayFold.spare),
      },
      foldRow(t('overlay.effects'), 'fxMine'),
      foldRow(t('overlay.playOrderMine'), 'poMine'),
      {
        label: fmt('overlay.graveyard', { n: graveTotalCount(state?.grave?.mine ?? []) }),
        collapsed: () => getGraveMineCollapsed(),
        toggle: () => setGraveCollapsed('mine', !getGraveMineCollapsed()),
      },
    ];
  }
  if (name === 'opp') {
    return [
      foldRow(t('overlay.secrets'), 'secrets'),
      foldRow(t('overlay.effects'), 'fxOpp'),
      foldRow(t('overlay.playOrderOpp'), 'poOpp'),
      {
        label: fmt('overlay.graveyard', { n: graveTotalCount(state?.grave?.opp ?? []) }),
        collapsed: () => getGraveOppCollapsed(),
        toggle: () => setGraveCollapsed('opp', !getGraveOppCollapsed()),
      },
    ];
  }
  return [];
}

function toolRow(label: string): HTMLElement {
  const row = document.createElement('div');
  row.className = 'trow';
  const lab = document.createElement('span');
  lab.textContent = label;
  row.append(lab);
  return row;
}

/** 「点击循环」分段档：每格可直接点选，当前值高亮 */
function stepsControl(
  values: readonly number[],
  current: number,
  fmtLabel: (v: number) => string,
  onPick: (v: number) => void,
): HTMLElement {
  const steps = document.createElement('span');
  steps.className = 'steps';
  // 浮点比较留 1e-3 容差：设置里的值可能是 0.7000000000000001
  const active = values.reduce((best, v) =>
    Math.abs(v - current) < Math.abs(best - current) ? v : best,
  );
  for (const v of values) {
    const cell = document.createElement('span');
    cell.textContent = fmtLabel(v);
    if (Math.abs(v - active) < 1e-3) cell.classList.add('on');
    cell.addEventListener('click', (e) => {
      e.stopPropagation();
      onPick(v);
    });
    steps.append(cell);
  }
  return steps;
}

function toolMoreLink(label: string, onClick: () => void): HTMLElement {
  const more = document.createElement('div');
  more.className = 'trow more';
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn ghost xs';
  btn.append(icon('i-external'));
  const span = document.createElement('span');
  span.textContent = label;
  btn.append(span);
  btn.addEventListener('click', (e) => {
    e.stopPropagation();
    onClick();
  });
  more.append(btn);
  return more;
}

function renderAdjustPop(pop: HTMLElement, name: ToolPanelName): void {
  const s = state?.settings;
  if (!s) return;
  pop.replaceChildren();

  const opacity = toolRow(t('tools.opacity'));
  opacity.append(
    stepsControl(
      OPACITY_STEPS,
      s.overlayOpacity,
      (v) => String(Math.round(v * 100)),
      (v) => {
        void api.setSetting({ overlayOpacity: v });
      },
    ),
  );
  pop.append(opacity);

  const font = toolRow(t('tools.fontSize'));
  font.append(
    stepsControl(
      FONT_STEPS,
      s.overlayFontScale,
      (v) => String(Math.round(v * 100)),
      (v) => {
        void api.setSetting({ overlayFontScale: v });
      },
    ),
  );
  pop.append(font);

  if (INPANEL_SCALE) {
    const scale = toolRow(t('tools.scale'));
    scale.append(
      stepsControl(
        SCALE_STEPS,
        s.overlayScale,
        (v) => String(Math.round(v * 100)),
        (v) => {
          void api.setSetting({ overlayScale: v });
        },
      ),
    );
    pop.append(scale);
  }

  const sizeKey = TOOL_SIZE_KEY[name];
  const panel = panelByName[name];
  if (sizeKey && panel) {
    const cur = s[sizeKey];
    const row = toolRow(t('tools.pinHeight'));
    const pin = document.createElement('button');
    pin.type = 'button';
    pin.className = cur.h > 0 ? 'btn ghost xs on' : 'btn ghost xs';
    pin.append(icon('i-pin'));
    setTip(pin, t('tools.pinHeight'));
    pin.addEventListener('click', (e) => {
      e.stopPropagation();
      const patch: Partial<AppSettings> = {};
      patch[sizeKey] = { w: cur.w, h: cur.h > 0 ? 0 : Math.round(panel.offsetHeight) };
      void api.setSetting(patch);
      renderAdjustPop(pop, name);
    });
    row.append(pin);
    pop.append(row);
  }

  const reset = toolRow(t('tools.resetPos'));
  const resetBtn = document.createElement('button');
  resetBtn.type = 'button';
  resetBtn.className = 'btn ghost xs';
  resetBtn.append(icon('i-reset'));
  resetBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    const patch: Partial<AppSettings> = {};
    patch[TOOL_POS_KEY[name]] = { x: -1, y: -1 };
    void api.setSetting(patch);
  });
  setTip(resetBtn, t('tools.resetPos'));
  reset.append(resetBtn);
  pop.append(reset);

  pop.append(
    toolMoreLink(t('tools.moreSettings'), () => {
      void api.focusMain('settings', 'set-opacity');
    }),
  );
}

/* ---------- 悬浮层内切换卡组（docs/12 §4.3：OverlayApi 原本没有 deck 通道） ---------- */

/** 卡组库缓存：弹层与热键共用；换过卡组或再次打开弹层时刷新 */
let deckLibCache: SavedDeck[] | null = null;

async function loadDeckLib(): Promise<SavedDeck[]> {
  try {
    deckLibCache = await api.deckLibList();
  } catch {
    // 主进程不在 / 通道未开放：当作空库，按钮给「卡组库为空」而不是静默什么都不做
    deckLibCache = [];
  }
  return deckLibCache;
}

/** 当前生效卡组在库里的下标（按牌表指纹认身份，A3-07）；不在库里返回 -1 */
function currentDeckIndex(decks: readonly SavedDeck[]): number {
  return deckIndexOf(decks, state?.deck?.code);
}

/** 换上指定卡组；失败时不做局部回滚——state 回推是唯一事实来源 */
async function applyDeck(deck: SavedDeck): Promise<void> {
  try {
    await api.importDeck(deck.code);
  } catch {
    // 通道失败没有 state 回推：静默即可，面板仍显示原卡组，不会出现「显示换了实际没换」
  }
}

/**
 * 切到卡组库的下一套（工具条「下一套」）：定位与导入都在宿主（`deck-lib-next`），与「下一套卡组」
 * 热键同一个函数（IR2-C-06）——此前这里自己在库里找下一套（`nextDeckIndex`，规则与热键不同，库里
 * 同一牌表存了多份时两边都原地打转）。失败不做局部回滚：state 回推是唯一事实来源。
 *
 * NEW-ui-css-05：宿主已经能区分「库为空」`empty` 与「库里只有与当前同牌表的卡组」`noOther`
 * （`IpcResult.error`，见 `crates/hm-app/src/ipc/deck.rs`），此前渲染层只吃 `ok`、两种失败都跟
 * 通道异常一样静默丢掉——用户点了「下一套」，弹层照常收起，什么反馈都没有，容易当成按钮失灵。
 * 现在两种失败各给一行一次性提示（复用「锁定」用的同一枚 `tipOnce` host）；引擎错误码 /
 * `forbidden` 不在这里重复报（导入失败、越权各有自己的报错口径）。
 */
async function switchToNextDeck(tipOnce: HTMLElement | null): Promise<void> {
  try {
    const res = await api.deckLibNext();
    if (!res.ok) {
      const key =
        res.error === 'empty'
          ? 'tools.deckLibEmpty'
          : res.error === 'noOther'
            ? 'tools.deckNextNoOther'
            : null;
      if (key) {
        const msg = t(key);
        showToolTipOnce(tipOnce, msg, readingMs(msg, 1600));
      }
    }
  } catch {
    // 通道失败没有 state 回推：静默即可，面板仍显示原卡组（同 applyDeck）
  }
}

/** 切换卡组弹层：首行「下一套」，其后是卡组库逐套（当前那套标 .on） */
function renderDeckPickPop(pop: HTMLElement, tipOnce: HTMLElement | null): void {
  pop.replaceChildren();
  const loading = toolRow(t('tools.deckLoading'));
  pop.append(loading);
  void loadDeckLib().then((decks) => {
    // 异步回来时弹层可能已被关掉 / 改渲染成别的：认节点还在不在
    if (!pop.isConnected || !loading.isConnected) return;
    pop.replaceChildren();
    if (!decks.length) {
      pop.append(toolRow(t('tools.deckLibEmpty')));
      pop.append(
        toolMoreLink(t('tools.deckLibOpen'), () => {
          void api.focusMain('decklib');
        }),
      );
      return;
    }
    const cur = currentDeckIndex(decks);
    const nextRow = toolRow(t('tools.deckNext'));
    nextRow.classList.add('clickable');
    makeKeyboardClickable(nextRow);
    nextRow.append(icon('i-chevron-right'));
    nextRow.addEventListener('click', (e) => {
      e.stopPropagation();
      closeToolPops();
      void switchToNextDeck(tipOnce);
    });
    pop.append(nextRow);
    for (let i = 0; i < decks.length; i++) {
      const d = decks[i]!;
      const row = toolRow(displayDeckName(d.name, undefined, t('overlay.myDeck')));
      row.classList.add('clickable');
      if (i === cur) row.classList.add('on');
      makeKeyboardClickable(row);
      row.addEventListener('click', (e) => {
        e.stopPropagation();
        closeToolPops();
        void applyDeck(d);
      });
      pop.append(row);
    }
    pop.append(
      toolMoreLink(t('tools.deckLibOpen'), () => {
        void api.focusMain('decklib');
      }),
    );
  });
}

function renderBlocksPop(pop: HTMLElement, name: ToolPanelName): void {
  pop.replaceChildren();
  for (const item of blockToggles(name)) {
    const row = toolRow(item.label);
    row.classList.add('clickable');
    makeKeyboardClickable(row);
    row.append(icon(item.collapsed() ? 'i-chevron-right' : 'i-chevron-down'));
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      item.toggle();
      renderBlocksPop(pop, name);
      render();
    });
    pop.append(row);
  }
  pop.append(
    toolMoreLink(t('tools.showBlocks'), () => {
      void api.focusMain('settings', 'set-show-counters');
    }),
  );
}

/* ---------- §6.5 图例（工具条 i-question → #card-pop 文字模式） ---------- */
const LEGEND_CHANNELS: readonly [string, string][] = [
  ['legend.ch1', 'var(--hm-accent)'],
  ['legend.ch2', 'var(--hm-q-gold)'],
  ['legend.ch3', 'var(--hm-cost-down)'],
  ['legend.ch4', 'var(--hm-text-3)'],
  ['legend.ch5', 'var(--hm-ok)'],
];
const LEGEND_MARKS: readonly [string, string][] = [
  ['i-sparkle', 'legend.mark.created'],
  ['i-gift', 'legend.mark.gift'],
  ['i-forge', 'legend.mark.forged'],
  ['i-steal', 'legend.mark.stolen'],
  ['i-buff', 'legend.mark.buffed'],
  // 对手手牌「已预备」（IR-F-16）：图标与对手面板行 / 手牌标记层同源
  [OPP_HAND_PREPARED_ICON, 'legend.mark.prepared'],
  ['i-link', 'legend.mark.linked'],
];
const LEGEND_SHAPES: readonly [ShapeTone, string][] = [
  ['good', 'legend.shape.good'],
  ['bad', 'legend.shape.bad'],
  ['neutral', 'legend.shape.neutral'],
  ['unknown', 'legend.shape.unknown'],
  ['sample', 'legend.shape.sample'],
];

function legendRow(lead: Node, text: string): HTMLElement {
  const row = document.createElement('div');
  row.className = 'legend-row';
  row.append(lead);
  const span = document.createElement('span');
  span.textContent = text;
  row.append(span);
  return row;
}

/** 图例是否正占用 #card-pop（与卡牌大图共用同一个弹层节点） */
let legendOpen = false;

function showLegend(anchor: HTMLElement): void {
  cardPopCtl.hide();
  legendOpen = true;
  const wrap = document.createElement('div');
  wrap.className = 'pop-text';
  const head = document.createElement('div');
  head.className = 't';
  head.textContent = t('legend.title');
  wrap.append(head);
  for (const [key, color] of LEGEND_CHANNELS) {
    const sw = document.createElement('span');
    sw.className = 'sw';
    sw.style.background = color;
    wrap.append(legendRow(sw, t(key)));
  }
  for (const [iconId, key] of LEGEND_MARKS) wrap.append(legendRow(icon(iconId), t(key)));
  for (const [tone, key] of LEGEND_SHAPES) wrap.append(legendRow(shape(tone), t(key)));
  cardPop.replaceChildren(wrap);
  cardPop.classList.add('text-mode');
  cardPop.classList.remove('hidden');
  const r = anchor.getBoundingClientRect();
  const w = cardPop.offsetWidth || 220;
  const h = cardPop.offsetHeight || 260;
  cardPop.style.left = `${Math.max(8, Math.min(r.left - w + r.width, innerWidth - w - 8))}px`;
  cardPop.style.top = `${Math.max(8, Math.min(r.bottom + 6, innerHeight - h - 8))}px`;
}

function hideLegend(): void {
  if (!legendOpen) return;
  legendOpen = false;
  cardPop.classList.remove('text-mode');
  cardPop.classList.add('hidden');
  cardPop.replaceChildren();
}

/**
 * 卡牌大图接管弹层：内容已被 cardPop 控制器换掉，这里只摘掉图例的 `.text-mode`
 * 宽度类（220 → 280），不能再动显隐，否则会把刚弹出的卡图一起藏掉。
 *
 * 只在指针真的落到卡牌锚点（会弹卡图的行 / 胶囊）上时让位（IR2-F-07）：此前 body 上任何 mouseover
 * 都让位，指针掠过「手牌 6 张」这类分区标题或行间空隙时图例被摘掉宽度类（220 → 280，右溢 47px），
 * 而卡图永远不会来接管——`legendOpen` 已置 false，此后点面板任何位置 / 再点图例按钮都收不掉它。
 */
function releaseLegend(e: Event): void {
  if (!legendOpen) return;
  const el = e.target instanceof Element ? e.target : null;
  if (!el?.closest('[data-card-id], [data-possible-pool]')) return;
  legendOpen = false;
  cardPop.classList.remove('text-mode');
}

/* ---------- 工具条绑定 ---------- */
/** 「锁定前提示一次」：本会话内第一次点锁只出提示行，再点才真锁（§6.1 ③） */
let lockHintShown = false;
let tipOnceTimer: ReturnType<typeof setTimeout> | null = null;

function showToolTipOnce(host: HTMLElement | null, text: string, ms: number): void {
  if (!host) return;
  host.textContent = text;
  host.classList.remove('hidden');
  if (tipOnceTimer) clearTimeout(tipOnceTimer);
  tipOnceTimer = setTimeout(() => {
    tipOnceTimer = null;
    host.classList.add('hidden');
  }, ms);
}

function closeToolPops(except?: HTMLElement): void {
  for (const pop of document.querySelectorAll<HTMLElement>('.tools-pop')) {
    if (pop !== except) pop.classList.add('hidden');
  }
}

function onToolClick(
  kind: string,
  name: ToolPanelName,
  pop: HTMLElement | null,
  tipOnce: HTMLElement | null,
  btn: HTMLElement,
): void {
  if (kind === 'legend') {
    closeToolPops();
    // 再点一次收起（IR2-F-07：此前只会重开，图例按钮不是开关）
    if (legendOpen) hideLegend();
    else showLegend(btn);
    return;
  }
  hideLegend();
  if (kind === 'lock') {
    closeToolPops();
    if (!lockHintShown) {
      lockHintShown = true;
      // IR2-G-20：停留按字数放宽（≥ 字数 × 60 ms）——此前 89 字的说明只停 2.6 s，读不完就没了
      const hint = t('tools.lockHint');
      showToolTipOnce(tipOnce, hint, readingMs(hint, 2600));
      return;
    }
    void api.setSetting({ clickThroughLocked: true });
    // NEW-overlay-01：锁定提示补全四条解锁路径后变长（出厂不设热键时它是游戏内唯一的解锁教学），
    // 停留同 IR2-G-20 口径按字数放宽（≥ 字数 × 60 ms），不再固定 1.6 s
    const locked = t('tools.lockedToast');
    showToolTipOnce(tipOnce, locked, readingMs(locked, 1600));
    // 用户此刻在游戏里，主窗在后台：主窗 toast 作次要反馈
    void Promise.resolve(api.notifyMain('warn', 'tools.lockedToast')).catch(() => {
      /* 主窗不在时静默：主反馈已在悬浮层给过 */
    });
    return;
  }
  if (!pop) return;
  const open = !pop.classList.contains('hidden');
  closeToolPops(pop);
  if (open) {
    pop.classList.add('hidden');
    return;
  }
  if (kind === 'adjust') renderAdjustPop(pop, name);
  else if (kind === 'blocks') renderBlocksPop(pop, name);
  else if (kind === 'deck') renderDeckPickPop(pop, tipOnce);
  else return;
  pop.classList.remove('hidden');
}

function bindPanelTools(): void {
  for (const bar of document.querySelectorAll<HTMLElement>('.panel-tools')) {
    const panel = bar.closest<HTMLElement>('.panel');
    if (!panel) continue;
    const prefix = panel.id.replace(/-panel$/, '');
    if (!isToolPanelName(prefix)) continue;
    // 工具条落在 .panel-header 内，而 header 是拖拽把手：按下按钮不能顺带开始拖面板
    bar.addEventListener('pointerdown', (e) => e.stopPropagation());
    const pop = document.getElementById(`${prefix}-tools-pop`);
    const tipOnce = document.getElementById(`${prefix}-tool-tip`);
    for (const btn of bar.querySelectorAll<HTMLElement>('[data-tool]')) {
      const kind = btn.dataset.tool ?? '';
      if (!kind) continue;
      // 独立面板窗没有全屏穿透层，锁定按钮改成「回到叠加层」说明（§6.14）
      setTip(btn, soloPanel && kind === 'lock' ? t('tools.backToOverlay') : t(`tools.${kind}`));
      if (soloPanel && kind === 'lock') {
        btn.classList.add('hidden');
        continue;
      }
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        onToolClick(kind, prefix, pop, tipOnce, btn);
      });
    }
  }
  // 悬停卡牌行会让 #card-pop 换成卡图：图例让位（只摘宽度类，不动显隐）
  for (const sel of ['#deck-body', '#opp-body', '#bg-body', '#arena-draft-body']) {
    document.querySelector(sel)?.addEventListener('mouseover', releaseLegend, true);
  }
  // 面板外任意按下即收起弹层与图例（弹层自身与工具条按钮除外）
  document.addEventListener(
    'pointerdown',
    (e) => {
      const el = e.target instanceof Element ? e.target : null;
      if (el?.closest('.tools-pop, .panel-tools')) return;
      closeToolPops();
      hideLegend();
    },
    true,
  );
}

/**
 * 重渲染后维持卡牌大图弹窗：面板 body 每次重建会让原悬停行失效，
 * 若仍在悬停同一张牌就重新锚定并保持显示（对局中状态频繁广播时不再闪烁/秒消），
 * 该牌已从列表消失才隐藏。真正的鼠标移开由 mouseout 处理。
 */
/** 按 data-card-id 精确找行：无 CSS.escape 时不拼原始字符串进选择器，改为遍历 + 全等比较 */
function findCardRow(cardId: string): HTMLElement | null {
  if (typeof window.CSS?.escape === 'function') {
    return document.querySelector(`[data-card-id="${CSS.escape(cardId)}"]`) as HTMLElement | null;
  }
  for (const el of document.querySelectorAll<HTMLElement>('[data-card-id]')) {
    if (el.dataset.cardId === cardId) return el;
  }
  return null;
}

function reconcileCardPop(): void {
  cardPopCtl.reconcile();
}

/* ---------- 悬停卡牌大图（共享控制器；悬浮层差异经配置注入） ---------- */
/** 弹层底部本地 meta 行（有数据才显示） */
function buildPopMetaLine(cardId: string): HTMLElement | null {
  const meta = metaOf(cardId);
  if (!meta) return null;
  const sample = state?.metaStatsSample ? ` · ${t('meta.sampleTag')}` : '';
  // IR-C-14：竞技场对局里 wr 只留竞技场口径——表外 / 样本不足的牌宿主已清掉构筑胜率并标
  // wrReliable=false，这里写「胜率 —（竞技场样本不足）」（与卡组行 tooltip 同一句），不再只剩「—」或整行不出。
  // 云统计关着 / 没有竞技场表时宿主只清 wr、不标 wrReliable=false：不写「样本不足」
  if (meta.wr == null && meta.wrReliable === false && isArenaGameType(state?.game.gameType)) {
    const line = document.createElement('div');
    line.className = 'pop-meta';
    const bits = [t('meta.wrArenaLowSample')];
    if (meta.wrN) bits.push(fmt('meta.sampleN', { n: meta.wrN }));
    if (meta.mullKeep != null)
      bits.push(`${t('overlay.mullKeepLabel')} ${metaNum(meta.mullKeep)}%`);
    line.textContent = bits.join(' · ') + sample;
    return line;
  }
  if (meta.wr == null && meta.mullKeep == null) return null;
  const line = document.createElement('div');
  line.className = 'pop-meta';
  line.textContent =
    fmt('meta.line', {
      wr: meta.wr != null ? metaNum(meta.wr) : '—',
      mullKeep: meta.mullKeep != null ? metaNum(meta.mullKeep) : '—',
    }) + sample;
  return line;
}

/**
 * 弹层路径的高亮会话（键集合缓存 + 三档视觉在 shared/synergy.ts）。
 * onDetails 只涂一次的老毛病由它接管：面板重建后 repaint、钉住时 setLocked、收起才 clear。
 */
const popSynergy = createPopSynergy();

/** 内存读卡悬停：同款「只留 Set」的缓存（不长期持有整份 CardDetailVM，O-21） */
function applyMemSynergy(cardId: string, det: SynergyDetail): ReadonlySet<string> {
  const keys = synergyKeySet(cardId, det, '');
  // 游戏里悬停的那张自己也要亮（includeSelf）：它在记牌器里对应的行就是来源行
  applySynergyKeys(cardId, keys, { includeSelf: true });
  return keys;
}

let lastMemHover = '';
/** 内存读卡悬停的协同键集合（只留 Set，不长期持有整份 CardDetailVM，O-21） */
let lastMemHoverKeys: ReadonlySet<string> | null = null;

let cardPopCtl!: ReturnType<typeof createCardPop>;

function createOverlayCardPop(): ReturnType<typeof createCardPop> {
  return createCardPop({
    pop: cardPop,
    popSelector: '#card-pop',
    guardPopLeave: true,
    position: positionPop,
    findAnchor: findCardRow,
    getCardDetails: (cardId, premium) => api.getCardDetails(cardId, premium),
    onDetails: (cardId, det, anchor) => {
      popSynergy.note(cardId, det, anchor.dataset.possibleIds ?? '', cardPopCtl.isPinned());
    },
    // 点击固定发生在 show() 之后：钉住这一刻整组换成 locked 档，不必重新取详情
    onPinChange: (pinned) => {
      popSynergy.setLocked(pinned);
    },
    onHide: () => {
      popSynergy.clear();
      lastMemHover = '';
      lastMemHoverKeys = null;
    },
    // 卡图异步加载：onload 后重新按视口裁剪+定位（否则加载前测得偏矮而溢出）
    asyncArt: true,
    // 未知生成牌（✦ chip）：用创建者 related 作「可能的牌」池
    possiblePool: true,
    buildMetaLine: buildPopMetaLine,
    // 详情返回时锚点已脱离 DOM：收起，避免大图按旧矩形跳位
    hideWhenDetailAnchorLost: true,
    // 全屏悬浮层窗口 focusable:false，搜索框永远收不到键盘（P2-24）：只在独立面板窗渲染
    genPoolSearch: genPoolSearchEnabled(soloPanel),
    clickToPin: true,
  });
}

function hideCardPop(): void {
  cardPopCtl.hide();
}

/**
 * 内存读卡悬停协同高亮（游戏内把鼠标停在一张牌上，记牌器里受影响的行发光）。
 *
 * 与弹层的优先级：弹层在显示（`activeCardId()`）时它一概不涂——未钉住时那是用户正拿鼠标
 * 指着的那张，优先级本就更高；钉住时更不能被顶掉。弹层 `onHide` 会把这里的缓存一并清空，
 * 下一帧重新取详情补涂，所以「弹层收起后游戏内悬停还亮着」这条路不会断。
 *
 * 同一张卡且本帧无面板重建时什么都不做（O-13：不再每帧全文档扫 class）；
 * 只有 DOM 重建（dirty）或悬停卡变化时才重涂。命中我方手牌里的牌时，手牌区那一行就是来源行。
 */
async function applyMemHover(dirty: boolean): Promise<void> {
  if (!state || cardPopCtl.activeCardId()) return;
  const id = state.hs.memReader?.hoverCardId;
  if (!id) {
    if (lastMemHover) {
      lastMemHover = '';
      lastMemHoverKeys = null;
      clearSynergy();
    }
    return;
  }
  // DOM 重建后三档 class 会丢：同一张卡用缓存键集合重涂，避免每帧 IPC 与全文档扫描
  if (id === lastMemHover && lastMemHoverKeys) {
    if (dirty) applySynergyKeys(id, lastMemHoverKeys, { includeSelf: true });
    return;
  }
  if (id !== lastMemHover) {
    clearSynergy();
    lastMemHoverKeys = null;
    lastMemHover = id;
  }
  try {
    const det = await api.getCardDetails(id, 0);
    if (lastMemHover !== id || cardPopCtl.activeCardId()) return;
    lastMemHoverKeys = applyMemSynergy(id, det);
  } catch {
    if (lastMemHover === id) lastMemHoverKeys = null;
  }
}

/**
 * 把弹窗内容压进视口高度：弹窗大体鼠标穿透无法滚动，故超高时
 * 先把卡条网格切成双列（收藏式完整卡面已是多列，跳过），再从尾部逐行裁掉并累加到「还有 N 张」。
 * 生成池浏览器已分页，禁止再裁行，以免搜索/分页失效。
 * 布局读取有上限：切列后 1 次、批量删行后 1 次、校正后 1 次、卡图压缩后 1 次（O-15）。
 */
function fitPopToViewport(): void {
  const limit = innerHeight - 16;
  let h = cardPop.offsetHeight;
  if (h <= limit) return;
  // 1) 卡条网格切双列（行数减半）；收藏式完整卡面已是多列，不再改列
  cardPop
    .querySelectorAll('.pop-rel-grid:not(.two-col):not(.gallery)')
    .forEach((g) => g.classList.add('two-col'));
  h = cardPop.offsetHeight;
  if (h <= limit) return;
  // 生成池网格已自带分页，禁止再裁行；按区块 class 认（搜索框在全屏悬浮层不渲染，P2-24）
  const isGenGrid = (grid: HTMLElement): boolean => !!grid.closest('.pop-genpool');
  // 2) 仍超高：按行高估算需删行数后批量删（不在循环里反复读 offsetHeight 强制同步布局）
  const grids = [...cardPop.querySelectorAll('.pop-rel-grid')].filter(
    (g) => !isGenGrid(g as HTMLElement),
  ) as HTMLElement[];
  let trimmed = 0;
  let lastRowH = 26 + 3;
  const colsOf = (grid: HTMLElement): number => {
    const n = Number(grid.dataset.cols);
    if (Number.isFinite(n) && n > 0) return n;
    return grid.classList.contains('two-col') ? 2 : 1;
  };
  const trimRows = (grid: HTMLElement, rowsToDrop: number): number => {
    const cols = colsOf(grid);
    const items = grid.children.length;
    // 行数 → 保留张数换算单源：shared/overlay.fitPopKeepItems（rowH=1 时 overflow 即行数）
    const { needRows, keepItems } = fitPopKeepItems({ items, cols, overflow: rowsToDrop, rowH: 1 });
    for (let i = items; i > keepItems; i--) {
      const last = grid.lastElementChild;
      if (!last) break;
      grid.removeChild(last);
      trimmed++;
    }
    return needRows;
  };
  for (let gi = grids.length - 1; gi >= 0 && h > limit; gi--) {
    const grid = grids[gi];
    if (grid.children.length === 0) continue;
    const firstRow = grid.firstElementChild as HTMLElement | null;
    const measured = firstRow?.offsetHeight ?? 0;
    const fallbackH = grid.classList.contains('gallery') ? 140 : 26;
    const rowH = (measured > 8 ? measured : fallbackH) + 3; // 3 = 网格 gap
    lastRowH = rowH;
    const dropped = trimRows(grid, Math.ceil((h - limit) / rowH));
    h -= dropped * rowH;
  }
  // 3) 估算误差校正：只读一次布局，按超出像素一次算出还要删的行数（最多 8 行）
  const over = cardPop.offsetHeight - limit;
  let extra = fitPopExtraRows(over, lastRowH);
  while (extra > 0) {
    const grid = grids.filter((g) => g.children.length > 0).pop();
    if (!grid) break;
    extra -= trimRows(grid, extra);
  }
  if (trimmed > 0) {
    const wrap = cardPop.querySelector('.pop-related-wrap') ?? cardPop;
    let more = wrap.querySelector('.pop-rel-more.fit-more') as HTMLElement | null;
    if (!more) {
      more = document.createElement('div');
      more.className = 'pop-rel-more fit-more';
      wrap.append(more);
    }
    // 二次调用（如卡图 onload 后再裁）累计，不用本轮的小数覆盖上轮的「还有 N 张」
    const total = fitMoreTotal(Number(more.dataset.trimmed), trimmed);
    more.dataset.trimmed = String(total);
    more.textContent = fmt('pop.more', { n: total });
  }
  // 生成池仍超高：一次算出卡图 max-height，不裁池
  const art = cardPop.querySelector('.pop-art img') as HTMLElement | null;
  if (art) {
    const overPx = cardPop.offsetHeight - limit;
    if (overPx > 0) {
      const cur = parseFloat(art.style.maxHeight);
      const mh = popArtMaxHeightVh({
        overPx,
        artPx: art.offsetHeight,
        innerH: innerHeight,
        startVh: Number.isFinite(cur) && cur > 0 ? cur : 52,
      });
      art.style.maxHeight = `${mh}vh`;
    }
  }
}

function positionPop(anchor: HTMLElement): void {
  fitPopToViewport();
  const ar = anchor.getBoundingClientRect();
  const popW = cardPop.offsetWidth || 270;
  const popH = cardPop.offsetHeight || 360;
  const { x, y } = cardPopPosition({
    prefer: 'left',
    anchorLeft: ar.left,
    anchorRight: ar.right,
    anchorTop: ar.top,
    popW,
    popH,
    innerW: innerWidth,
    innerH: innerHeight,
  });
  cardPop.style.left = `${x}px`;
  cardPop.style.top = `${y}px`;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
function unknownRow(count: number): HTMLElement {
  return buildUnknownRow('row', count);
}

/* ---------- 全局热键（宿主推送 `overlay-hotkey`；docs/12 §4.1 O5） ---------- */

/**
 * 被热键临时收起的面板。
 *
 * 为什么不写 `show*` 设置：那几个键不在悬浮层的写白名单里（`tauri/api.ts` 的悬浮层桥只放行
 * overlayPos* / overlaySize* 与就地工具条三键），写了也会被丢掉。逐面板热键要的是
 * 「这一局先把它收起来」，本来也不该落盘——下一局开始时复位（resetHotkeyHidesOnNewMatch），
 * 回到设置里的那份配置。
 */
const hotkeyHiddenPanels = new Set<SoloPanelName>();

/** 上一帧是否在局内、上一次在局内看到的本局键（matchStartedAt）：热键收起按它判「下一局开始」 */
let hotkeyLastInGame = false;
let hotkeyMatchKey: string | null = null;

/**
 * 热键收起只管本局（IR-F-18）：进入新一局（本局键 matchStartedAt 变了；宿主没给键时按「由局外进局内」）
 * 就把收起的面板放回来。此前这个集合整个进程生命周期都不复位，面板上也没有任何标识——常驻托盘的
 * 用户某局按了「显隐：对手面板」，之后几天都没有对手面板，设置页里却显示开着。
 * 一局之内（含结算画面、局间等待）保持收起。
 */
function resetHotkeyHidesOnNewMatch(): void {
  const g = state?.game;
  const inGame = !!g?.inGame;
  const risen = inGame && !hotkeyLastInGame;
  hotkeyLastInGame = inGame;
  if (!inGame) return;
  const key = g?.matchStartedAt != null ? String(g.matchStartedAt) : '';
  const newMatch = key ? key !== hotkeyMatchKey : risen;
  hotkeyMatchKey = key;
  if (!newMatch || hotkeyHiddenPanels.size === 0) return;
  // 舞台被热键藏着时内容指纹照常记账：放回来要按内容补渲染一次（与热键「再按一次」同一处理）
  if (hotkeyHiddenPanels.has('arena')) invalidateOverlayFps(['arena']);
  hotkeyHiddenPanels.clear();
}

/** 把热键收起的面板压在各面板自己的显隐之后（renderOverlayFrame 末尾调用） */
function applyHotkeyPanelHides(): void {
  for (const name of SOLO_PANEL_NAMES) {
    if (!hotkeyHiddenPanels.has(name)) continue;
    panelByName[name]?.classList.add('hidden');
  }
  // 全屏层选秀走三选一评分舞台，竞技场列表面板只在独立竞技场窗出现：「显隐：竞技场面板」
  // 在这里收的是舞台（IR-F-09）——只藏本就隐藏的列表面板，单屏用户按下去什么都不发生
  if (!soloPanel && arenaDraftStage && hotkeyHiddenPanels.has('arena')) {
    arenaDraftStage.classList.add('hidden');
    arenaDraftStage.setAttribute('aria-hidden', 'true');
  }
}

let toolsFlashTimer: ReturnType<typeof setTimeout> | null = null;

/**
 * 解锁穿透后把工具条亮出来几秒（O5：锁定后工具条整体隐藏，解锁只能回主窗）。
 * 工具条平时靠 `.panel:hover` 才现形，而用户此刻手在键盘上、指针可能根本不在面板上，
 * 不主动亮一下等于解锁了也找不到入口。
 */
function flashPanelTools(ms = 2600): void {
  const bars = [...document.querySelectorAll<HTMLElement>('.panel-tools')];
  for (const bar of bars) bar.classList.add('show');
  if (toolsFlashTimer) clearTimeout(toolsFlashTimer);
  toolsFlashTimer = setTimeout(() => {
    toolsFlashTimer = null;
    for (const bar of bars) bar.classList.remove('show');
  }, ms);
}

/**
 * 锁定角标即解锁键（IR2-G-04）：锁定只需在悬浮层点两下，解锁此前却必须离开游戏——锁定后
 * 工具条连同 Alt 窥视一起消失、角标是 aria-hidden 的 span，只剩托盘 / 主窗 / 出厂未绑的热键。
 * 按住 Alt 时宿主临时取消穿透（D-12），面板接得住指针，点标题行这枚锁即写
 * `clickThroughLocked: false`（悬浮层写入白名单里本就有这一键）。没锁时角标不显示，点击也不做事。
 */
function bindLockBadges(): void {
  document.querySelectorAll<HTMLElement>('.panel .lock-badge').forEach((badge) => {
    if (badge.dataset.bound) return;
    badge.dataset.bound = '1';
    badge.addEventListener('click', (e) => {
      e.stopPropagation();
      if (!state?.settings.clickThroughLocked) return;
      hideTip();
      void api.setSetting({ clickThroughLocked: false });
    });
  });
}

/**
 * 锁定态 Alt 临时交互的进出（WP-3A · D-12，宿主事件 `overlay-peek`）。
 *
 * 进入：窗壳打 `data-peek`（CSS 据此给面板一圈提示描边，说明「此刻指针落在面板上会被悬浮层接住」）；
 * 退出：收起 Alt 唤出的说明与卡牌大图（钉住的也收）——窗口已回到穿透，它们等不来 mouseout，
 * 留着就是一块点不掉、也解不开钉的浮层压在游戏上。
 */
function handleOverlayPeek(active: boolean): void {
  if (active) {
    document.documentElement.dataset.peek = 'true';
    return;
  }
  delete document.documentElement.dataset.peek;
  hideTip();
  if (cardPopCtl.activeCardId()) hideCardPop();
}

/**
 * 处理一条热键推送；载荷先过 shared 的校验，认不出来就什么都不做。
 *
 * IR-F-05：`toggle-lock` / `next-deck` 的权威动作宿主已经做过（hm-app hotkeys.rs::run_hotkey
 * 先翻设置 / 换卡组，再推这条事件），这里**只做反馈**——再写一次设置 / 再导入一次，就是
 * 每扇收到事件的窗口（全屏层 + 最多 4 扇独立面板窗）各执行一遍：锁定在 80 ms 广播去抖里互相抵消，
 * 下一套卡组连跳几套。只有 `toggle-panel` 是纯渲染层的显隐，宿主只转发。
 */
function handleOverlayHotkey(raw: unknown): void {
  const ev = parseOverlayHotkey(raw);
  if (!ev || !state) return;
  if (ev.action === 'toggle-lock') {
    // 宿主刚翻转过；这一帧的 state 多半还是翻转前的值，按它推断翻转后的方向
    const nowLocked = !state.settings.clickThroughLocked;
    // 解锁：把工具条亮出来；锁定：收起弹层、图例与卡牌大图（含钉住的），免得它们留在屏幕上还点不到
    // ——事件可能先于翻转后的那一帧到达，窗壳那条路径（applyFrameChrome）这时还没看到锁定（IR-F-06）
    if (nowLocked) {
      collapseFloatingPops();
    } else {
      flashPanelTools();
    }
    return;
  }
  if (ev.action === 'toggle-panel') {
    if (!ev.panel) return;
    if (hotkeyHiddenPanels.has(ev.panel)) {
      hotkeyHiddenPanels.delete(ev.panel);
      // 舞台被热键藏着时内容指纹照常记账：放回来要按内容补渲染一次，否则指纹早退、舞台一直藏着
      if (ev.panel === 'arena') invalidateOverlayFps(['arena']);
    } else {
      hotkeyHiddenPanels.add(ev.panel);
    }
    render();
    return;
  }
  // next-deck：宿主已换好并广播，新卡组随下一帧 state 到达，这里什么都不用做
}

async function main(): Promise<void> {
  // 单面板独立窗口（deck/opp/bg/arena 四种，与 main/overlayPolicy.EXTRA_PANELS 同口径）：
  // 隐藏其余面板；标题栏靠 body.solo-panel 的 -webkit-app-region:drag 拖动整窗，
  // 同一条 CSS 还负责清掉无边框窗口里多余的圆角/边框/投影（P1-2 / P2-30）。
  if (isSoloPanelName(soloPanel)) {
    document.body.classList.add('solo-panel');
    for (const name of SOLO_PANEL_NAMES) {
      if (name !== soloPanel) panelByName[name]?.classList.add('hidden');
    }
  }
  state = await api.getState();
  lastOverlayMyTurn = !!(state.game.inGame && state.game.myTurn);
  noteStreamerGameFlow(state.game.inGame, !!state.settings.streamerMode);
  bindDrag(deckPanel, 'overlayPosDeck');
  bindDrag(oppPanel, 'overlayPosOpp');
  if (bgPanel) bindDrag(bgPanel, 'overlayPosBg');
  if (arenaDraftPanel) bindDrag(arenaDraftPanel, 'overlayPosArena');
  // 三选一评分舞台：舞台本身 pointer-events:none 穿透游戏，只有左上角手柄可抓（P2-30）。
  // 与列表面板共用 overlayPosArena —— 两者互斥出现（全屏走舞台、solo 窗走列表面板）。
  if (arenaDraftStage) {
    const arenaHandle = document.getElementById('arena-draft-handle');
    if (arenaHandle) bindDrag(arenaDraftStage, 'overlayPosArena', arenaHandle);
  }
  if (mulliganStage) {
    const mullHandle = document.getElementById('mulligan-handle');
    if (mullHandle) bindDrag(mulliganStage, 'overlayPosMulligan', mullHandle);
  }
  // 对手手牌标记层：舞台 pointer-events:none 穿透游戏，只有左上角拖柄与胶囊可命中。
  // 拖柄是本机唯一的校准手段（缺省几何取窗口中线，真机扇形位置还没量过）。
  if (oppHandMarkersStage) {
    const ohmHandle = document.getElementById('opp-hand-markers-handle');
    if (ohmHandle) bindDrag(oppHandMarkersStage, 'overlayPosOppHandMarkers', ohmHandle);
  }
  if (streamerMask) bindDrag(streamerMask, 'overlayPosStreamerMask');
  if (streamerMaskBg) bindDrag(streamerMaskBg, 'overlayPosStreamerMaskBg');
  // 独立窗口由 OS 缩放，不再绑面板内拉伸把手
  if (!soloPanel) {
    bindResize(deckPanel, 'overlaySizeDeck');
    bindResize(oppPanel, 'overlaySizeOpp');
  }
  // 悬停大图：事件委托绑在各稳定容器上（滚动时收起）。容器与「指针怎么落到锚点上」单源在
  // shared/overlay.OVERLAY_HOVER_CONTAINERS（D1-02）：调度舞台只有评分格可命中、标记层绑在
  // 稳定的舞台宿主上（胶囊每帧整体重建，绑在胶囊上会随重建丢失）；缺节点的窗口直接跳过
  for (const { container } of OVERLAY_HOVER_CONTAINERS) {
    const host = document.querySelector<HTMLElement>(container);
    if (host) cardPopCtl.bindHoverContainer(host);
  }
  // 捕获阶段监听 img load：卡条若改为 <img> 或弹窗外图片撑高时重测缩放（只绑一次）
  bindBodyLoadRefit(deckPanel);
  bindBodyLoadRefit(oppPanel);
  if (bgPanel) bindBodyLoadRefit(bgPanel);
  bindPanelTools();
  bindLockBadges();
  // 自绘 tooltip（§6.10）：未锁定时走 hover 事件委托；锁定时按住 Alt，宿主临时取消穿透
  // （D-12），事件委托照常工作，overlayFrame 另在 mousemove 上按 altKey 立即唤出（不等 350ms）
  installTips();
  window.addEventListener('resize', () => scheduleRender());
  // 「基底 = 跟随系统」时，系统换深浅色不会带来任何 state 变化（宿主分片里两套都给了），只能自己听：
  // 重渲染一帧，窗壳按新的系统偏好改挑 autoLight / 默认那套（与主窗 app.ts 同一做法）
  onSystemSchemeChange(() => scheduleRender());
  render();
  ensureTurnElapsedTimer();
  api.onState((s) => {
    if (state && s.seq <= state.seq) return;
    const prevTurn = lastOverlayMyTurn;
    state = s;
    noteStreamerGameFlow(s.game.inGame, !!s.settings.streamerMode);
    const myTurn = !!(s.game.inGame && s.game.myTurn);
    const ownsTurnSound = s.settings.extraWindows
      ? soloPanel === 'deck' || (!soloPanel && !s.hs.extraDeckWindowReady)
      : !soloPanel;
    if (ownsTurnSound && s.settings.turnSound && myTurn && !prevTurn) playTurnChime();
    lastOverlayMyTurn = myTurn;
    scheduleRender();
    updateTurnElapsed();
    // 秒表按对局起停（局外不空跑，O-16）：每次状态推送确保该活着时活着
    ensureTurnElapsedTimer();
  });
  // 全局热键（WP-A 的 `overlay-hotkey` 推送）。可选链守卫：主进程还没带这条通道时
  // 悬浮层照常工作，不会因为少一个成员整窗挂掉。
  api.onOverlayHotkey((e) => handleOverlayHotkey(e));
  // D-12：锁定态「按住 Alt 临时交互」的进出由宿主轮询判定并推送（独立面板窗没有这条）
  api.onOverlayPeek?.((active) => handleOverlayPeek(active));
  api.rendererReady();
}

/* ---------- 启动失败兜底（O-02） ---------- */
/**
 * 悬浮层没有主窗那样的状态页：getState() / 初始化抛错时 onState 永不注册、整窗白屏。
 * 这里至少在左上角落一行错误（不依赖 i18n——state 可能根本没拿到），并写 console 便于排查。
 */
let fatalHideTimer: ReturnType<typeof setTimeout> | null = null;

function showFatalBanner(kind: 'boot' | 'unhandled', err: unknown): void {
  const msg = errorText(err);
  console.error(`[overlay] ${kind}:`, err);
  reportRendererError(`[overlay] ${kind}`, err);
  let el = document.getElementById('overlay-fatal');
  if (!el) {
    el = document.createElement('div');
    el.id = 'overlay-fatal';
    el.setAttribute('role', 'alert');
    document.body.append(el);
  }
  const head = tOr(
    kind === 'boot' ? 'overlay.fatalBoot' : 'overlay.fatalUnhandled',
    kind === 'boot' ? 'HearthMate overlay failed to start' : 'HearthMate overlay error',
  );
  el.textContent = `${head}: ${msg}`;
  el.classList.remove('hidden');
  // 启动失败常驻；运行期偶发错误提示几秒后收起，不长期挡住游戏画面
  if (fatalHideTimer) clearTimeout(fatalHideTimer);
  fatalHideTimer = null;
  if (kind !== 'boot') {
    fatalHideTimer = setTimeout(() => {
      fatalHideTimer = null;
      el?.classList.add('hidden');
    }, 8000);
  }
}

/** 运行期未捕获异常落左上角横幅（createOverlay().start() 装；原为模块顶层，D1-14） */
function bindOverlayFatalHandlers(): void {
  window.addEventListener('unhandledrejection', (e) => {
    showFatalBanner('unhandled', e.reason);
  });
  window.addEventListener('error', (e) => {
    showFatalBanner('unhandled', e.error ?? e.message);
  });
}

/** WebAudio 两声提示：880Hz / 1320Hz 各 120ms，音量随设置（默认 0.5） */
let chimeCtx: AudioContext | null = null;

function playTurnChime(): void {
  try {
    const vol = turnChimeVolume(state?.settings.turnSoundVolume);
    // 复用单例 AudioContext：每回合 new + close 会反复建销音频线程
    if (!chimeCtx) {
      const Ctx =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      chimeCtx = new Ctx();
    }
    const ctx = chimeCtx;
    if (ctx.state === 'suspended') void ctx.resume();
    const beep = (freq: number, when: number) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.value = freq;
      gain.gain.value = vol;
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(when);
      osc.stop(when + 0.12);
    };
    const t0 = ctx.currentTime;
    beep(880, t0);
    beep(1320, t0 + 0.14);
  } catch {
    /* 音频失败静默 */
  }
}

/** createOverlay 的返回面：入口只调 start；render 给 DOM 用例同步刷一帧（不经 rAF） */
export interface OverlayHandle {
  /** 装异常兜底并跑 main()；返回的 Promise 在 main 结束（或失败落横幅）后 resolve */
  start(): Promise<void>;
  /** 立即渲染一帧（与 IPC 推送后 rAF 合并的那一帧同一个函数） */
  render(): void;
}

/**
 * 悬浮层 / 独立面板窗工厂（D1-14）：原先 import 期执行的初始化（读 ?panel=、注入共享 state
 * 闭包、渲染层日志落盘、取宿主节点、子模块宿主注入、悬停大图控制器）按原顺序挪到这里；
 * 取桥与 start() 留在 overlay.entry.ts。一个页面只建一次——子模块本身是模块级单例。
 */
export function createOverlay(bridge: OverlayApi): OverlayHandle {
  soloPanel = new URLSearchParams(location.search).get('panel');
  // 共享模块（i18n / 卡行 / 弹层）经此闭包读取本窗口最新 state
  initSharedState(() => state);
  api = bridge;
  // 悬浮层异常同时落主进程日志（EN-07）：悬浮层没有 devtools 可看，release 下这是唯一的现场
  setRendererLogSink((level, message) => api.rendererLog(level, message));
  queryOverlayHosts();
  initOverlayModules();
  cardPopCtl = createOverlayCardPop();
  return {
    start(): Promise<void> {
      bindOverlayFatalHandlers();
      return main().catch((err: unknown) => showFatalBanner('boot', err));
    },
    render,
  };
}
