/**
 * 悬浮层战棋面板入口：宿主注入与整面板渲染调度（主区 / 随从池双指纹）。
 * 分节在 ./overlayBg/：state（宿主 + 指纹）、main、combat、pool。
 */
import { currentState as liveState } from './shared/context.js';
import { contentFp } from './shared/schedule.js';
import { restoreScrollTop } from './shared/dom.js';
import { host, setHost, lastBgFp, bgPoolTiles, type OverlayBgHost } from './overlayBg/state.js';
import { patchBgMainValues, renderBgMain, renderBgSub } from './overlayBg/main.js';
import { combatSliceState } from './overlayBg/combat.js';
import { renderBgPoolIfChanged } from './overlayBg/pool.js';
import { renderBgSessionRecap } from './overlayBg/session.js';
import { currentBgPinsFp, syncBgPinsSession } from './overlayBg/pins.js';
import { renderAlertLine } from './overlayConstructed/ui.js';
import { t } from './shared/i18n.js';
import { setTip } from './ui/tip.js';
import { bgPanelShouldShow, ingestAlertKeys } from '../../shared/overlay.js';
import { bgMainStructureSlice, bgMainValuesSlice } from '../../shared/bgView.js';

export type { OverlayBgHost } from './overlayBg/state.js';

export function initOverlayBg(h: OverlayBgHost): void {
  setHost(h);
}

/**
 * 战棋主区（英雄/战斗）指纹切片；随从池有独立指纹，不进这里。
 * 切片本体是 shared 纯函数（表驱动测试锁字段）：bgMmrSlice / bgTimeSlice 渲染进英雄场均 tooltip（O-20）。
 *
 * docs/12 §4.4：拆成结构 / 数值双指纹。金币在招募阶段几乎每次操作都在变，
 * 旧的单指纹让它每变一次就整建英雄列表（8 行 hero-row + 每行交手阵容）。
 */
function bgStructureSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  return bgMainStructureSlice({
    lang: s.lang,
    bg: s.bg!,
    showBgPanel: st.showBgPanel,
    bgMmrSlice: st.bgMmrSlice,
    bgTimeSlice: st.bgTimeSlice,
    // WP-4C：置顶（商店高亮）与云统计开关（饰品候选的「已关闭」提示）也决定主区结构
    combat: { ...combatSliceState(), bgPins: currentBgPinsFp(), cloudOn: st.cloudStatsEnabled },
  });
}

/** 上次写进 #bg-alert 的告警指纹（语言 + 告警键）：没变就不碰 DOM */
let lastBgAlertFp = '';

/**
 * 战棋面板告警行（IR-F-07）：「整局视图可能不可信」三条（本地玩家未解析 / 追赶丢事件 / 日志摄入异常，
 * 口径单源 shared/overlay.ingestAlertKeys）。战棋局卡组面板整块隐藏，此前 `#bg-alert` 没有写入者——
 * 真实日志格式漂移时战棋面板照常显示错数，悬浮层上没有任何提示。
 * 每帧跑、自带指纹，不进主区结构指纹：告警翻转不该整建英雄列表。
 */
function renderBgAlert(): void {
  const line = document.getElementById('bg-alert');
  const s = liveState();
  if (!line || !s) return;
  const alerts = ingestAlertKeys({
    inGame: s.game.inGame,
    localUnresolved: s.game.localUnresolved,
    pendingOverflow: s.game.pendingOverflow,
    logIngestError: s.hs?.logIngestError,
  });
  const fp = `${s.lang}|${alerts.map((a) => a.key).join(',')}`;
  if (fp === lastBgAlertFp) return;
  lastBgAlertFp = fp;
  renderAlertLine(
    line,
    alerts.map((a) => ({ state: a.state, text: t(a.key) })),
    setTip,
  );
}

/** 酒馆战棋英雄面板 */
export function renderBgPanel(): boolean {
  if (!host.bgPanel || !liveState()) return false;
  if (host.soloPanel && host.soloPanel !== 'bg') {
    host.bgPanel.classList.add('hidden');
    return false;
  }
  const bg = liveState()!.bg;
  // WP-4C（F1-05）：离开战棋 / 换局时本局置顶作废
  syncBgPinsSession(!!bg, liveState()!.game?.matchStartedAt);
  const show = bgPanelShouldShow(!!bg, liveState()!.settings.showBgPanel);
  host.bgPanel.classList.toggle('hidden', !show);
  if (!show || !bg) {
    lastBgFp.bg = '';
    lastBgFp.bgValues = '';
    lastBgFp.bgPool = '';
    lastBgFp.bgSub = '';
    lastBgAlertFp = '';
    // 离开战棋：断开 tile 懒加载观察器并清空随从池 DOM，不留 detached 观察目标
    bgPoolTiles.reset();
    const poolHost = host.$('#bg-pool-host');
    if (poolHost.childElementCount) poolHost.innerHTML = '';
    return false;
  }

  // 今日战棋一行：常驻宿主 + 自己的指纹（D2-24），不进主区整建
  renderBgSessionRecap();
  // 告警行同理：常驻宿主 + 自己的指纹（IR-F-07）
  renderBgAlert();
  // 头部「回合 · 酒馆 · 金币」胶囊（D2-30 #4）：回合不在主区指纹里、金币走数值指纹，这一行自带指纹每帧跑
  renderBgSub(bg, liveState()!.game?.turn ?? 0);
  let dirty = false;
  // 主区或随从池任一重建都会把 #bg-body 滚动位置钳到 0：重建前记录、重建后恢复（P2-15a）
  const bgBody = host.$('#bg-body');
  const prevScroll = bgBody.scrollTop;
  const fp = contentFp(bgStructureSlice());
  const valueFp = contentFp(bgMainValuesSlice(bg));
  if (fp !== lastBgFp.bg) {
    dirty = true;
    renderBgMain(bg);
    lastBgFp.bg = fp;
    lastBgFp.bgValues = valueFp;
  } else if (valueFp !== lastBgFp.bgValues) {
    // 只有数字变了：原位 patch 金币行与血线。patch 不成立（宿主不在）则退回整建
    if (patchBgMainValues(bg)) {
      lastBgFp.bgValues = valueFp;
    } else {
      dirty = true;
      renderBgMain(bg);
      lastBgFp.bgValues = valueFp;
    }
  }
  if (renderBgPoolIfChanged()) dirty = true;
  if (dirty) restoreScrollTop(bgBody, prevScroll);
  return dirty;
}
