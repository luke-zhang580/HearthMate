/**
 * 战棋随从池：结构签名、种族筛选、按酒馆等级手风琴。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { svgIcon } from '../shared/dom.js';
import { setTip } from '../ui/tip.js';
import { withTileLoader } from '../shared/tileLoader.js';
import {
  bgPoolFilterMinions,
  bgPoolRaces,
  bgPoolRenderKey,
  bgPoolSelectedRace,
  bgPoolSignature,
} from '../../../shared/overlay.js';
import { host, lastBgFp, bgPoolTiles } from './state.js';

/** 战棋随从池区块折叠状态（默认折叠） */
let bgPoolCollapsed = true;

/** 战棋随从池种族筛选：null/'ALL' = 全部 */
let bgPoolRaceFilter: string | null = null;

/** 战棋随从池：已展开的酒馆等级（手风琴，默认全收起） */
const bgPoolOpenTiers = new Set<number>();

/**
 * bgPoolFp 的引用 memo：AppState 每次广播都是新对象，同一份 bgPool 内重复 render 不重算。
 * 弱引用持有（O-21）：memo 不再把上一份 VM 钉在内存里。
 */
let bgPoolFpRef: WeakRef<BgPoolVM> | null = null;
let bgPoolFpMemo = '';

/**
 * 随从池结构签名：对每 tier 的 cardId 序列做 31 进制滚动 hash（mod 2^32），
 * 并附上 seen/remaining 串。池成员不变仅 remaining/seen 变时也必须换指纹，
 * 否则对局中最频繁的「剩余数」变化不会刷新 UI。
 * O(池大小)，按 bgPool 引用 memo。
 * 签名本体单源：shared/overlay.bgPoolSignature（id hash + seen:remaining 后缀）。
 */
function bgPoolFp(pool: BgPoolVM): string {
  if (bgPoolFpRef?.deref() === pool) return bgPoolFpMemo;
  const sig = bgPoolSignature(pool.tiers);
  bgPoolFpRef = new WeakRef(pool);
  bgPoolFpMemo = sig;
  return sig;
}

/** 随从池独立指纹渲染：只有池结构 / 折叠态 / 筛选 / 展开 tier / 语言变了才重建 */
export function renderBgPoolIfChanged(): boolean {
  const poolHost = host.$('#bg-pool-host');
  const pool = liveState()?.bgPool;
  if (!pool) {
    lastBgFp.bgPool = '';
    if (poolHost.childElementCount) {
      bgPoolTiles.reset();
      poolHost.innerHTML = '';
      return true;
    }
    return false;
  }
  // CR-20：筛选状态跨局保留；选中的种族不在本局池里（轮空）时回落「全部」，
  // 否则整池空白、也没有任何 chip 高亮
  const selectedRace = bgPoolSelectedRace(bgPoolRaceFilter);
  if (selectedRace != null && !bgPoolRaces(pool.tiers).includes(selectedRace)) {
    bgPoolRaceFilter = null;
  }
  const pfp = bgPoolRenderKey({
    lang: liveState()?.lang ?? '',
    collapsed: bgPoolCollapsed,
    raceFilter: bgPoolRaceFilter ?? '',
    openTiers: [...bgPoolOpenTiers],
    poolFp: bgPoolFp(pool),
  });
  if (pfp === lastBgFp.bgPool) return false;
  renderBgPoolSection(poolHost, pool);
  lastBgFp.bgPool = pfp;
  return true;
}

/** 战棋随从池：种族 chips + 按酒馆等级手风琴（默认收起，展开的 tier 才建行 DOM） */
function renderBgPoolSection(poolHost: HTMLElement, pool: BgPoolVM): void {
  // tile 懒加载走共享 bgPoolTiles（P2-15c）：重建前断开旧观察目标
  bgPoolTiles.reset();
  poolHost.innerHTML = '';

  const races = bgPoolRaces(pool.tiers);
  const selected = bgPoolSelectedRace(bgPoolRaceFilter);

  const wrap = document.createElement('div');
  wrap.className = 'bg-pool-block';

  const head = document.createElement('div');
  head.className = 'sep bg-pool-head';
  head.style.cursor = 'pointer';
  // 折叠箭头走 SVG 图标（§0.1 #4），不再用 ▸ / ▾ 字符
  head.append(svgIcon(bgPoolCollapsed ? 'i-chevron-right' : 'i-chevron-down', 'ic chev'));
  const headLabel = document.createElement('span');
  headLabel.className = 'sep-label';
  headLabel.textContent = t('overlay.bgPool');
  // B1：「余 n」是我方占用口径的上界，不说清楚就会被当成真实余量
  setTip(headLabel, t('overlay.bgPoolBasis'));
  head.append(headLabel);
  host.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgPoolCollapsed = !bgPoolCollapsed;
    host.render();
  });
  wrap.append(head);

  if (!bgPoolCollapsed) {
    // B1：口径不可信时数字会被隐藏，必须说明原因，而不是让右列默默变空。
    // D-16：Duo 份数表与单人相同，主进程已不再给 Duo 打这个标记（契约保留）
    if (pool.remainingDoubt) {
      const doubt = document.createElement('div');
      // 复用既有的「不支持说明」样式（tokens.css 归 WP-G 拆分，本包不新增 CSS）
      doubt.className = 'bg-unsupported-why';
      doubt.textContent = t(`bg.poolRemainingDoubt.${pool.remainingDoubt}`);
      wrap.append(doubt);
    }
    const chips = document.createElement('div');
    chips.className = 'bg-pool-chips';
    const allChip = document.createElement('button');
    allChip.type = 'button';
    allChip.className = 'bg-pool-chip' + (selected == null ? ' active' : '');
    allChip.textContent = t('race.ALL');
    allChip.addEventListener('click', (e) => {
      e.stopPropagation();
      bgPoolRaceFilter = 'ALL';
      host.render();
    });
    chips.append(allChip);
    for (const race of races) {
      const chip = document.createElement('button');
      chip.type = 'button';
      chip.className = 'bg-pool-chip' + (selected === race ? ' active' : '');
      chip.textContent = host.tEnum('race', race) || race;
      chip.addEventListener('click', (e) => {
        e.stopPropagation();
        bgPoolRaceFilter = race;
        host.render();
      });
      chips.append(chip);
    }
    wrap.append(chips);

    // 行 tile 经 bgPoolTiles 懒加载；withTileLoader 的 try/finally 保证出口恢复槽位（O-11）
    withTileLoader(bgPoolTiles, () => {
      for (const group of pool.tiers) {
        const minions = bgPoolFilterMinions(group.minions, selected);
        if (minions.length === 0) continue;

        // tier 手风琴：只有展开的等级才生成随从行，避免整池全量 DOM
        const opened = bgPoolOpenTiers.has(group.tier);
        const tierHead = document.createElement('div');
        tierHead.className = 'sep bg-pool-tier tier-head';
        tierHead.style.cursor = 'pointer';
        tierHead.append(svgIcon(opened ? 'i-chevron-down' : 'i-chevron-right', 'ic chev'));
        const tierLabel = document.createElement('span');
        tierLabel.className = 'sep-label';
        tierLabel.textContent = `${fmt('bg.tier', { n: group.tier })} ×${minions.length}`;
        tierHead.append(tierLabel);
        host.makeKeyboardClickable(tierHead);
        tierHead.addEventListener('click', (e) => {
          e.stopPropagation();
          if (bgPoolOpenTiers.has(group.tier)) bgPoolOpenTiers.delete(group.tier);
          else bgPoolOpenTiers.add(group.tier);
          host.render();
        });
        wrap.append(tierHead);
        if (!opened) continue;

        for (const m of minions) {
          // gem 显示酒馆等级（战棋随从 cost 多为 0）；tile 背景经 activeTileLoader 懒加载
          wrap.append(
            host.mkRow({
              cost: group.tier,
              name: m.name,
              right:
                m.remaining != null
                  ? fmt('overlay.bgPoolLeft', { n: m.remaining, seen: m.seen ?? 0 })
                  : '',
              cardId: m.cardId,
            }),
          );
        }
      }
    });
  }

  poolHost.append(wrap);
}
