/**
 * 战棋随从池：结构签名、种族筛选、按酒馆等级手风琴。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { withTileLoader } from '../shared/tileLoader.js';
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
 * 签名本体与 overlayCounters.bgPoolSignature 同口径（id hash + seen:remaining 后缀）。
 */
function bgPoolFp(pool: BgPoolVM): string {
  if (bgPoolFpRef?.deref() === pool) return bgPoolFpMemo;
  let sig = '';
  for (const g of pool.tiers) {
    let h = 0;
    const rem: string[] = [];
    for (const m of g.minions) {
      const id = m.cardId;
      for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
      h = (h * 31 + 0x7c) >>> 0; // '|' 作 id 间分隔，避免相邻 id 拼接歧义
      rem.push(`${m.seen ?? 0}:${m.remaining ?? ''}`);
    }
    sig += `${g.tier}:${g.minions.length}:${h.toString(36)}:${rem.join(',')};`;
  }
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
  const pfp = [
    liveState()?.lang ?? '',
    bgPoolCollapsed ? 1 : 0,
    bgPoolRaceFilter ?? '',
    [...bgPoolOpenTiers].sort((a, b) => a - b).join(','),
    bgPoolFp(pool),
  ].join('|'); // bgPoolRenderKey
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

  const raceSet = new Set<string>();
  for (const t of pool.tiers) {
    for (const m of t.minions) for (const r of m.races) raceSet.add(r);
  }
  const races = [...raceSet].sort((a, b) => a.localeCompare(b));
  const selected = bgPoolRaceFilter && bgPoolRaceFilter !== 'ALL' ? bgPoolRaceFilter : null; // bgPoolSelectedRace

  const wrap = document.createElement('div');
  wrap.className = 'bg-pool-block';

  const head = document.createElement('div');
  head.className = 'sep bg-pool-head';
  head.style.cursor = 'pointer';
  head.textContent = `${bgPoolCollapsed ? '▸' : '▾'} ${t('overlay.bgPool')}`;
  host.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgPoolCollapsed = !bgPoolCollapsed;
    host.render();
  });
  wrap.append(head);

  if (!bgPoolCollapsed) {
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
        const minions =
          selected == null
            ? group.minions
            : group.minions.filter((m) => m.races.includes(selected));
        if (minions.length === 0) continue;

        // tier 手风琴：只有展开的等级才生成随从行，避免整池全量 DOM
        const opened = bgPoolOpenTiers.has(group.tier);
        const tierHead = document.createElement('div');
        tierHead.className = 'sep bg-pool-tier';
        tierHead.style.cursor = 'pointer';
        tierHead.textContent = `${opened ? '▾' : '▸'} ${fmt('bg.tier', { n: group.tier })} ×${minions.length}`;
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
