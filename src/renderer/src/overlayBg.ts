/**
 * 悬浮层战棋面板入口：宿主注入与整面板渲染调度（主区 / 随从池双指纹）。
 * 分节在 ./overlayBg/：state（宿主 + 指纹）、main、combat、pool。
 */
import { currentState as liveState } from './shared/context.js';
import { contentFp } from './shared/schedule.js';
import { restoreScrollTop } from './shared/dom.js';
import { host, setHost, lastBgFp, bgPoolTiles, type OverlayBgHost } from './overlayBg/state.js';
import { renderBgMain } from './overlayBg/main.js';
import { combatSliceState } from './overlayBg/combat.js';
import { renderBgPoolIfChanged } from './overlayBg/pool.js';

export type { OverlayBgHost } from './overlayBg/state.js';

export function initOverlayBg(h: OverlayBgHost): void {
  setHost(h);
}

/** 战棋主区（英雄/战斗）指纹切片；随从池有独立指纹，不进这里 */
function bgContentSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  return {
    lang: s.lang,
    bg: s.bg,
    showBgPanel: st.showBgPanel,
    showBgSim: st.showBgSim,
    ...combatSliceState(),
  };
}

/** 酒馆战棋英雄面板 */
export function renderBgPanel(): boolean {
  if (!host.bgPanel || !liveState()) return false;
  if (host.soloPanel && host.soloPanel !== 'bg') {
    host.bgPanel.classList.add('hidden');
    return false;
  }
  const bg = liveState()!.bg;
  const show = !!bg && liveState()!.settings.showBgPanel !== false; // bgPanelShouldShow
  host.bgPanel.classList.toggle('hidden', !show);
  if (!show || !bg) {
    lastBgFp.bg = '';
    lastBgFp.bgPool = '';
    // 离开战棋：断开 tile 懒加载观察器并清空随从池 DOM，不留 detached 观察目标
    bgPoolTiles.reset();
    const poolHost = host.$('#bg-pool-host');
    if (poolHost.childElementCount) poolHost.innerHTML = '';
    return false;
  }

  let dirty = false;
  // 主区或随从池任一重建都会把 #bg-body 滚动位置钳到 0：重建前记录、重建后恢复（P2-15a）
  const bgBody = host.$('#bg-body');
  const prevScroll = bgBody.scrollTop;
  const fp = contentFp(bgContentSlice());
  if (fp !== lastBgFp.bg) {
    dirty = true;
    renderBgMain(bg);
    lastBgFp.bg = fp;
  }
  if (renderBgPoolIfChanged()) dirty = true;
  if (dirty) restoreScrollTop(bgBody, prevScroll);
  return dirty;
}
