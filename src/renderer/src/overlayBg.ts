/**
 * 悬浮层战棋面板：英雄/环境/战斗快照/随从池。
 * 不持有 AppState；经 currentState() 与 OverlayBgHost 读写 DOM / IPC。
 */
import { currentState } from './shared/context.js';
import { t, fmt, tOr } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader, type TileLazyLoader } from './shared/dom.js';
import type { CardRowOpts } from './shared/cardRow.js';

export interface OverlayBgHost {
  soloPanel: string | null;
  bgPanel: HTMLElement | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  setActiveTileLoader(loader: TileLazyLoader | null): void;
  render(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  tEnum(prefix: string, raw?: string): string;
  api: OverlayApi;
}

let host: OverlayBgHost;
const lastBgFp = { bg: '', bgPool: '' };
const bgPoolTiles = makeTileLazyLoader();

export function initOverlayBg(h: OverlayBgHost): void {
  host = h;
}

function liveState(): AppState | null {
  return currentState();
}

/** 战棋玩家感知的酒馆轮数：TURN tag 双方各计一步，除 2 上取整。 */
function bgRound(turn: number): number {
  return Math.ceil(turn / 2);
}

/** 战棋随从池区块折叠状态（默认折叠） */
let bgPoolCollapsed = true;
/** 战棋「上次战斗」区块折叠状态（默认折叠） */
let bgCombatCollapsed = true;
/** 战棋「重摆」模式：本地调整我方顺序并重跑模拟 */
let bgResimMode = false;
let bgResimMine: BgBoardCardVM[] | null = null;
let bgResimOpp: BgBoardCardVM[] | null = null;
let bgResimOdds: BgSimResultVM | null = null;
let bgResimStatus: 'idle' | 'loading' | 'error' = 'idle';
let bgResimSignature = '';
let bgResimRequestSeq = 0;
let bgBoardIoOpen = false;
let bgBoardIoText = '';
let bgBoardIoMsg = '';
/** 战棋随从池种族筛选：null/'ALL' = 全部 */
let bgPoolRaceFilter: string | null = null;
/** 战棋随从池：已展开的酒馆等级（手风琴，默认全收起） */
const bgPoolOpenTiers = new Set<number>();

/** 与 overlayCounters.tribesForDisplay 同口径 */
function tribesForDisplay(
  available: readonly string[] | undefined,
  seen: readonly string[] | undefined,
): { races: string[]; approx: boolean } {
  const fromAvailable = (available ?? []).filter(Boolean);
  if (fromAvailable.length) {
    return { races: [...fromAvailable].sort((a, b) => a.localeCompare(b)), approx: false };
  }
  const fromSeen = (seen ?? []).filter(Boolean);
  return { races: [...fromSeen].sort((a, b) => a.localeCompare(b)), approx: fromSeen.length > 0 };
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
    bgCombatCollapsed,
    bgResimMode,
    bgResimMine,
    bgResimOpp,
    bgResimOdds,
    bgBoardIoOpen,
    bgBoardIoText,
    bgBoardIoMsg,
  };
}

/** bgPoolFp 的引用 memo：AppState 每次广播都是新对象，同一份 bgPool 内重复 render 不重算 */
let bgPoolFpRef: BgPoolVM | null = null;
let bgPoolFpMemo = '';

/**
 * 随从池结构签名：对每 tier 的 cardId 序列做 31 进制滚动 hash（mod 2^32），
 * 并附上 seen/remaining 串。池成员不变仅 remaining/seen 变时也必须换指纹，
 * 否则对局中最频繁的「剩余数」变化不会刷新 UI。
 * O(池大小)，按 bgPool 引用 memo。
 * 签名本体与 overlayCounters.bgPoolSignature 同口径（id hash + seen:remaining 后缀）。
 */
function bgPoolFp(pool: BgPoolVM): string {
  if (pool === bgPoolFpRef) return bgPoolFpMemo;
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
  bgPoolFpRef = pool;
  bgPoolFpMemo = sig;
  return sig;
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

/** 战棋主区：环境行 + 英雄列表 + 上次战斗（写入 #bg-main，不碰随从池宿主） */
function renderBgMain(bg: BgVM): void {
  host.$('#bg-title').textContent = t('overlay.bgTitle');
  host.$('#bg-sub').textContent = '';
  const body = host.$('#bg-main');
  body.innerHTML = '';

  // 头部下方：异常 / 饰品 / 本局种族（无数据不渲染）
  renderBgEnvRow(body, bg);

  // 空态占位：刚进战棋、英雄列表还没解析出来时不留一块空面板
  if (bg.heroes.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = tOr('bg.waiting', '…');
    body.append(ph);
  }

  for (const h of bg.heroes) {
    const row = document.createElement('div');
    row.className = 'bg-hero-row' + (h.isNextOpponent ? ' next-opp' : '');
    if (h.heroCardId) {
      row.dataset.cardId = h.heroCardId;
      row.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(h.heroCardId)}.png)`;
    }
    const shade = document.createElement('div');
    shade.className = 'shade';

    const mark = document.createElement('div');
    mark.className = 'bg-mark';
    mark.textContent = h.isNextOpponent ? '▶' : '';
    mark.title = h.isNextOpponent ? t('bg.nextOpp') : '';

    const name = document.createElement('div');
    name.className = 'name';
    const placeStr = h.place != null ? `#${h.place} ` : ''; // bgHeroPlacePrefix
    name.textContent = `${placeStr}${h.name}`;
    name.title = h.name;

    // 对手已获得饰品：整行与名字 title 追加饰品名列表（日志可见时才有）
    if (h.trinkets && h.trinkets.length > 0) {
      const trinketLine = `${t('bg.trinkets')}: ${h.trinkets.map((x) => x.name).join(' · ')}`;
      row.title = trinketLine;
      name.title = `${h.name}\n${trinketLine}`;
    }

    const meta = document.createElement('div');
    meta.className = 'bg-meta';
    const hp = document.createElement('span');
    hp.textContent = h.armor > 0 ? `${h.health}+${h.armor}` : String(h.health); // bgHeroHpText
    meta.append(hp);
    if (h.techLevel != null) {
      const tier = document.createElement('span');
      tier.className = 'bg-tier';
      tier.textContent = '⭐'.repeat(Math.max(1, Math.min(h.techLevel, 7))); // bgTierStars
      tier.title = fmt('bg.tier', { n: h.techLevel });
      meta.append(tier);
    }
    if (h.tierUps && h.tierUps.length > 0) {
      const up = document.createElement('span');
      up.className = 'bg-tier-ups';
      const last = h.tierUps[h.tierUps.length - 1]!;
      up.textContent = fmt('bg.tierUp', { tier: last.tier, turn: bgRound(last.turn) });
      up.title = h.tierUps
        .map((u) => fmt('bg.tierUp', { tier: u.tier, turn: bgRound(u.turn) }))
        .join('\n');
      meta.append(up);
    }
    // Firestone 公开场均（设置开启且有数据时）。
    // top1/top4 在缺 placementDistribution 时为 undefined：只在有限数时展示，杜绝 NaN%/0% 误导。
    const avgRaw = h.avgPlace ?? h.cloudAvgPlace;
    const top4Raw = h.top4Pct ?? h.cloudTop4;
    const top1Raw = h.top1Pct ?? h.cloudTop1;
    const avg = typeof avgRaw === 'number' && Number.isFinite(avgRaw) ? avgRaw : undefined;
    const top4 = typeof top4Raw === 'number' && Number.isFinite(top4Raw) ? top4Raw : undefined;
    const top1 = typeof top1Raw === 'number' && Number.isFinite(top1Raw) ? top1Raw : undefined;
    if (avg != null) {
      const cloud = document.createElement('span');
      cloud.className = 'bg-cloud-avg';
      cloud.textContent = fmt('cloud.avgPlace', { n: avg.toFixed(2) });
      const details: string[] = [];
      if (top4 != null) details.push(fmt('cloud.top4', { n: top4.toFixed(1) }));
      if (top1 != null) details.push(fmt('cloud.top1', { n: top1.toFixed(1) }));
      if (h.cloudN != null) details.push(fmt('meta.sampleN', { n: h.cloudN }));
      details.push(
        fmt('cloud.bgSlice', {
          source: 'Firestone',
          mmr: liveState()?.settings.bgMmrSlice ?? 'mmr-100',
          time: liveState()?.settings.bgTimeSlice ?? 'last-patch',
        }),
      );
      cloud.title = details.join('\n');
      meta.append(cloud);
    }

    row.append(shade, mark, name, meta);

    // 悬停展开交手阵容：最近一次 + 最近 2–3 次历史 + 交手次数
    const hasLast = !!(h.lastBoard && h.lastBoard.length > 0);
    const boards = h.boards && h.boards.length > 0 ? h.boards : undefined;
    if (hasLast || boards) {
      const board = document.createElement('div');
      board.className = 'bg-last-board hidden';
      const head = document.createElement('div');
      head.className = 'sep';
      head.textContent = t('bg.lastBoard');
      board.append(head);
      const latestCards = h.lastBoard?.length
        ? h.lastBoard
        : [...(boards ?? [])].sort((a, b) => b.turn - a.turn)[0]?.cards;
      if (latestCards) {
        for (const c of latestCards) {
          board.append(host.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
        }
      }
      // 多条历史：按回合倒序展示最近 2–3 次（紧凑：标题 + 随从名）
      if (boards && boards.length > 1) {
        const recent = [...boards].sort((a, b) => b.turn - a.turn).slice(0, 3); // bgRecentBoards
        for (const snap of recent) {
          const turnHead = document.createElement('div');
          turnHead.className = 'sep bg-board-turn';
          turnHead.textContent = fmt('bg.turnLabel', { n: bgRound(snap.turn) });
          board.append(turnHead);
          const names = document.createElement('div');
          names.className = 'bg-board-names';
          names.textContent = snap.cards.map((c) => c.name).join(' · ') || '—';
          board.append(names);
        }
      }
      const nEnc = boards?.length ?? (hasLast ? 1 : 0);
      if (nEnc > 0) {
        const foot = document.createElement('div');
        foot.className = 'bg-encounters';
        foot.textContent = fmt('bg.encounters', { n: nEnc });
        board.append(foot);
      }
      // hero 行与阵容包进同一 hover 容器：从行移到阵容不再触发 mouseleave 秒隐藏；
      // 离开整个容器后短延时收起，斜向滑出/短暂越界也不会闪没
      const group = document.createElement('div');
      group.className = 'bg-hero-group';
      group.append(row, board);
      let hideTimer: ReturnType<typeof setTimeout> | null = null;
      group.addEventListener('mouseenter', () => {
        if (hideTimer) {
          clearTimeout(hideTimer);
          hideTimer = null;
        }
        board.classList.remove('hidden');
      });
      group.addEventListener('mouseleave', () => {
        if (hideTimer) clearTimeout(hideTimer);
        hideTimer = setTimeout(() => {
          hideTimer = null;
          board.classList.add('hidden');
        }, 150);
      });
      body.append(group);
    } else {
      body.append(row);
    }
  }

  // 可折叠「上次战斗」双方快照
  renderBgLastCombatSection(body);
}

/** 随从池独立指纹渲染：只有池结构 / 折叠态 / 筛选 / 展开 tier / 语言变了才重建 */
function renderBgPoolIfChanged(): boolean {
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

/** 与 overlayCounters.bgBaseMinionId / bgShopCompletesTriple 同口径 */
function bgBaseMinionId(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '').replace(/_G$/i, '');
}
function bgShopCompletesTriple(
  shopCardId: string,
  near: readonly { cardId: string }[] | undefined,
): boolean {
  if (!shopCardId || !near?.length) return false;
  const want = bgBaseMinionId(shopCardId);
  if (!want) return false;
  return near.some((n) => n.cardId && bgBaseMinionId(n.cardId) === want);
}

/** 战棋环境信息：异常名（悬停大图）+ 饰品小行 + 种族 chips；无数据不渲染 */
function renderBgEnvRow(body: HTMLElement, bg: BgVM): void {
  const hasAnomaly = !!bg.anomaly;
  const hasTrinkets = !!(bg.myTrinkets && bg.myTrinkets.length > 0);
  const tribes = tribesForDisplay(bg.availableRaces, bg.seenRaces);
  const hasRaces = tribes.races.length > 0;
  const hasTriples = !!(bg.triplesNear && bg.triplesNear.length > 0);
  const hasGold =
    bg.gold != null || bg.goldNext != null || bg.bloodGemAtk != null || bg.bloodGemHealth != null;
  const hasCurve = !!(bg.hpCurve && bg.hpCurve.length);
  const hasShop = !!(bg.shop && bg.shop.length);
  const hasMmr = !!(bg.oppMmr && bg.oppMmr.length);
  if (
    !hasAnomaly &&
    !hasTrinkets &&
    !hasRaces &&
    !hasTriples &&
    !hasGold &&
    !hasCurve &&
    !hasShop &&
    !hasMmr
  ) {
    return;
  } // bgEnvRowShouldShow

  const env = document.createElement('div');
  env.className = 'bg-env';

  if (hasAnomaly && bg.anomaly) {
    const row = document.createElement('div');
    row.className = 'bg-env-anomaly';
    row.dataset.cardId = bg.anomaly.cardId;
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.anomaly');
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = bg.anomaly.name;
    row.append(lab, name);
    env.append(row);
  }

  if (hasTrinkets && bg.myTrinkets) {
    const row = document.createElement('div');
    row.className = 'bg-env-trinkets';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.trinkets');
    row.append(lab);
    for (const tr of bg.myTrinkets) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = tr.cardId;
      chip.textContent = tr.name;
      chip.title = tr.name;
      row.append(chip);
    }
    env.append(row);
  }

  if (hasRaces) {
    const row = document.createElement('div');
    row.className = 'bg-env-races bg-env-tribes' + (tribes.approx ? ' approx' : '');
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t(tribes.approx ? 'bg.races' : 'bg.tribes');
    if (tribes.approx) {
      lab.title = t('bg.racesApprox');
      row.title = t('bg.racesApprox');
    }
    row.append(lab);
    for (const race of tribes.races) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-race-chip';
      chip.textContent = host.tEnum('race', race) || race;
      row.append(chip);
    }
    env.append(row);
  }

  if (hasTriples && bg.triplesNear) {
    const row = document.createElement('div');
    row.className = 'bg-env-triples';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.tripleNear');
    lab.title = t('bg.tripleNearHint');
    row.title = t('bg.tripleNearHint');
    row.append(lab);
    for (const m of bg.triplesNear) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = m.cardId;
      chip.textContent = m.name;
      chip.title = m.name;
      row.append(chip);
    }
    env.append(row);
  }

  if (hasGold) {
    const row = document.createElement('div');
    row.className = 'bg-env-races';
    const bits = [
      bg.gold != null ? fmt('bg.gold', { n: bg.gold }) : '',
      bg.goldNext != null ? fmt('bg.goldNext', { n: bg.goldNext }) : '',
      bg.bloodGemAtk != null || bg.bloodGemHealth != null
        ? fmt('bg.bloodGem', { atk: bg.bloodGemAtk ?? 0, hp: bg.bloodGemHealth ?? 0 })
        : '',
    ].filter(Boolean);
    row.textContent = bits.join(' · ');
    env.append(row);
  }
  if (hasCurve && bg.hpCurve) {
    const row = document.createElement('div');
    row.className = 'bg-hp-curve';
    row.title = t('bg.hpCurve');
    const maxHp = Math.max(1, ...bg.hpCurve.map((p) => Math.max(p.mine, p.opp ?? 0)));
    for (const p of bg.hpCurve) {
      const col = document.createElement('span');
      col.className = 'bg-hp-col';
      const mineBar = document.createElement('i');
      mineBar.className = 'mine';
      mineBar.style.height = `${Math.round((p.mine / maxHp) * 100)}%`;
      col.append(mineBar);
      if (p.opp != null) {
        const oppBar = document.createElement('i');
        oppBar.className = 'opp';
        oppBar.style.height = `${Math.round((p.opp / maxHp) * 100)}%`;
        col.append(oppBar);
      }
      row.append(col);
    }
    env.append(row);
  }
  if (hasShop && bg.shop) {
    const row = document.createElement('div');
    row.className = 'bg-env-triples';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.shop');
    row.append(lab);
    for (const m of bg.shop) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = m.cardId;
      chip.textContent = m.name;
      if (bgShopCompletesTriple(m.cardId, bg.triplesNear)) {
        chip.classList.add('want');
        chip.title = t('bg.shopTriple');
      }
      row.append(chip);
    }
    env.append(row);
  }
  if (hasMmr && bg.oppMmr) {
    const row = document.createElement('div');
    row.className = 'bg-env-races';
    row.textContent = bg.oppMmr
      .map((m) => fmt('bg.oppMmr', { name: m.name, n: m.rating }))
      .join(' · ');
    env.append(row);
  }

  body.append(env);
}

/** 与 overlayCounters.pickOppCombatBoard 同口径（最新盘用 latestHeroBoard） */
function pickOppCombatBoard(
  bg: BgVM,
): { turn: number; cards: BgBoardCardVM[]; label: string } | null {
  const next = bg.heroes.find((h) => h.isNextOpponent);
  const lastCombat = bg.heroes.find((h) => h.isLastCombatOpponent);
  const withBoards = bg.heroes
    .filter((h) => h.boards && h.boards.length > 0)
    .map((h) => {
      const latest = [...h.boards!].sort((a, b) => b.turn - a.turn)[0];
      return { hero: h, latest };
    })
    .sort((a, b) => b.latest.turn - a.latest.turn);
  const pick =
    (lastCombat?.boards && lastCombat.boards.length
      ? {
          hero: lastCombat,
          latest: [...lastCombat.boards].sort((a, b) => b.turn - a.turn)[0],
        }
      : null) ??
    (next?.boards && next.boards.length
      ? { hero: next, latest: [...next.boards].sort((a, b) => b.turn - a.turn)[0] }
      : null) ??
    withBoards[0] ??
    (next?.lastBoard?.length ? { hero: next, latest: { turn: 0, cards: next.lastBoard } } : null) ??
    (() => {
      const h = bg.heroes.find((x) => x.lastBoard && x.lastBoard.length > 0);
      return h?.lastBoard ? { hero: h, latest: { turn: 0, cards: h.lastBoard } } : null;
    })();
  if (!pick) return null;
  return {
    turn: pick.latest.turn,
    cards: pick.latest.cards,
    label: pick.hero.name,
  };
}

/** 整段指纹与 overlayCounters.bgCombatSignature 同口径；字段序走 bgCombatCardFields */
function bgCombatSignature(
  bg: BgVM,
  mine: BgBoardSnapVM | null | undefined,
  opp: { turn: number; cards: BgBoardCardVM[]; label: string } | null,
): string {
  const me = bg.heroes.find((h) => h.isMine);
  const opponent =
    bg.heroes.find((h) => h.isLastCombatOpponent) ?? bg.heroes.find((h) => h.isNextOpponent);
  const cards = (list: BgBoardCardVM[] | undefined) =>
    (list ?? []).map((c) => [
      c.cardId,
      c.atk,
      c.health,
      c.taunt,
      c.divineShield,
      c.poisonous,
      c.venomous,
      c.windfury,
      c.reborn,
      c.cleave,
      c.megaWindfury,
    ]);
  return JSON.stringify({
    mine: [mine?.turn, cards(mine?.cards)],
    opp: [opp?.label, opp?.turn, cards(opp?.cards)],
    duo: [
      bg.duoBoards?.myTeammate?.playerId,
      bg.duoBoards?.myTeammate?.heroCardId,
      bg.duoBoards?.myTeammate?.board.turn,
      cards(bg.duoBoards?.myTeammate?.board.cards),
      bg.duoBoards?.oppTeammate?.playerId,
      bg.duoBoards?.oppTeammate?.heroCardId,
      bg.duoBoards?.oppTeammate?.board.turn,
      cards(bg.duoBoards?.oppTeammate?.board.cards),
    ],
    heroes: [
      me?.heroCardId,
      me?.health,
      me?.armor,
      me?.techLevel,
      opponent?.heroCardId,
      opponent?.health,
      opponent?.armor,
      opponent?.techLevel,
    ],
    unsupported: bg.simUnsupportedReason,
    simContext: bg.simContext,
  });
}

/** 与 overlayCounters.bgHeroMine 同口径 */
function bgHeroMine(bg: BgVM): BgHeroVM | undefined {
  return bg.heroes.find((h) => h.isMine);
}

/** 与 overlayCounters.bgHeroOpp 同口径 */
function bgHeroOpp(bg: BgVM): BgHeroVM | undefined {
  return bg.heroes.find((h) => h.isLastCombatOpponent) ?? bg.heroes.find((h) => h.isNextOpponent);
}

/** overlay VM 剩余生命+护甲（与 overlayCounters.bgHeroEffectiveHealth 同口径；不是 tracker 的 tag 公式） */
function bgHeroEffectiveHealth(h: BgHeroVM | undefined): number | undefined {
  if (!h || h.health <= 0) return undefined;
  return h.health + h.armor;
}

/** 与 overlayCounters.bgTierFromHeroes 同口径 */
function bgTierFromHeroes(bg: BgVM, mine: boolean): number {
  if (bg.simTiers) return mine ? bg.simTiers.mine : bg.simTiers.opp;
  const hero = mine ? bgHeroMine(bg) : bgHeroOpp(bg);
  return hero?.techLevel && hero.techLevel > 0 ? hero.techLevel : 1;
}

/** overlay 侧盘面 JSON（主进程 simulate-bg-battle 仍会再 sanitize） */
function parseOverlayBoardJson(
  text: string,
): { mine: BgBoardCardVM[]; opp: BgBoardCardVM[] } | null {
  const t = text.trim();
  if (!t || t[0] !== '{') return null;
  let src: unknown;
  try {
    src = JSON.parse(t) as unknown;
  } catch {
    return null;
  }
  if (!src || typeof src !== 'object' || Array.isArray(src)) return null;
  const obj = src as Record<string, unknown>;
  const mapBoard = (raw: unknown): BgBoardCardVM[] => {
    if (!Array.isArray(raw)) return [];
    const out: BgBoardCardVM[] = [];
    for (const item of raw) {
      if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
      const row = item as Record<string, unknown>;
      if (typeof row.cardId !== 'string' || !row.cardId) continue;
      const atk = Number(row.atk);
      const health = Number(row.health);
      out.push({
        cardId: row.cardId.slice(0, 80),
        name: typeof row.name === 'string' && row.name ? row.name.slice(0, 200) : row.cardId,
        cost: Number.isFinite(Number(row.cost)) ? Number(row.cost) : 0,
        atk: Number.isFinite(atk) ? atk : 0,
        health: Number.isFinite(health) ? health : 0,
        taunt: row.taunt === true,
        divineShield: row.divineShield === true,
        poisonous: row.poisonous === true,
        venomous: row.venomous === true,
        windfury: row.windfury === true,
        reborn: row.reborn === true,
        techLevel: Number.isFinite(Number(row.techLevel)) ? Number(row.techLevel) : undefined,
        cleave: row.cleave === true,
        megaWindfury: row.megaWindfury === true,
      });
      if (out.length >= 7) break;
    }
    return out;
  };
  const mine = mapBoard(obj.mine);
  const opp = mapBoard(obj.opp);
  if (!mine.length && !opp.length) return null;
  return { mine, opp };
}

/** 与 bgSimSanitize.boardToSimPayload 同口径（主进程仍会再 sanitize） */
function toSimPayload(cards: BgBoardCardVM[]) {
  return cards.map((c) => ({
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
    cost: c.cost,
    taunt: c.taunt,
    divineShield: c.divineShield,
    poisonous: c.poisonous,
    venomous: c.venomous,
    windfury: c.windfury,
    reborn: c.reborn,
    // 与自动模拟同一契约：真实酒馆等级与顺劈/超级风怒不丢失（重摆精度对齐）
    techLevel: c.techLevel,
    cleave: c.cleave,
    megaWindfury: c.megaWindfury,
    enchantCardIds: c.enchantCardIds,
  }));
}

/**
 * 手动重摆 / 最佳站位共用上下文：异常 + 可用部落。
 * 非白名单异常时 rerunBgResim 已因 simUnsupportedReason 提前 return，此处只带白名单内的。
 * availableRaces 空/缺省不传（未知 ≠ 无部落）。
 */
function bgManualSimCtx(bg: BgVM): {
  anomalies?: string[];
  availableRaces?: string[];
} {
  return {
    ...(bg.anomaly?.cardId ? { anomalies: [bg.anomaly.cardId] } : {}),
    ...(bg.availableRaces?.length ? { availableRaces: bg.availableRaces } : {}),
  };
}

/** 与 overlayCounters.bgResimAllowed 同口径 */
async function rerunBgResim(bg: BgVM, oppCards: BgBoardCardVM[]): Promise<void> {
  if (
    bg.simUnsupportedReason ||
    bg.duoBoards ||
    !bgResimMine?.length ||
    !(bgResimOpp ?? oppCards).length ||
    !host.api.simulateBgBattle
  ) {
    return;
  }
  const requestSeq = ++bgResimRequestSeq;
  const signature = bgResimSignature;
  bgResimOdds = null;
  bgResimStatus = 'loading';
  host.render();
  try {
    const mine = bgHeroMine(bg);
    const opponent = bgHeroOpp(bg);
    const r = await host.api.simulateBgBattle({
      mine: toSimPayload(bgResimMine),
      opp: toSimPayload(bgResimOpp ?? oppCards),
      myTier: bgTierFromHeroes(bg, true),
      oppTier: bgTierFromHeroes(bg, false),
      // 英雄上下文：pro 引擎可用英雄技能/特性提高重摆精度
      myHero: mine?.heroCardId,
      oppHero: opponent?.heroCardId,
      myHealth: bgHeroEffectiveHealth(mine),
      oppHealth: bgHeroEffectiveHealth(opponent),
      currentTurn: bg.simContext?.currentTurn,
      numberOfPlayersAlive: bg.simContext?.numberOfPlayersAlive,
      ...bgManualSimCtx(bg),
    });
    if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
    bgResimOdds = r;
    bgResimStatus = r ? 'idle' : 'error';
    host.render();
  } catch {
    if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
    bgResimOdds = null;
    bgResimStatus = 'error';
    host.render();
  }
}

/** 可折叠「上次战斗」：我方 myCombatBoard + 对手最新 boards + 胜率估算 / 重摆 */
function renderBgLastCombatSection(body: HTMLElement): void {
  const bg = liveState()?.bg;
  if (!bg) return;
  const mine = bg.myCombatBoard;
  const opp = pickOppCombatBoard(bg);
  if (!mine && !opp) return; // bgLastCombatShouldShow
  const signature = bgCombatSignature(bg, mine, opp);
  if (signature !== bgResimSignature) {
    bgResimSignature = signature;
    bgResimRequestSeq++;
    bgResimMode = false;
    bgResimMine = null;
    bgResimOpp = null;
    bgResimOdds = null;
    bgResimStatus = 'idle';
    bgBoardIoOpen = false;
    bgBoardIoText = '';
    bgBoardIoMsg = '';
  }

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';

  const head = document.createElement('div');
  head.className = 'sep bg-combat-head';
  head.style.cursor = 'pointer';
  const odds = bgResimMode ? bgResimOdds : bg.simResult;
  let headText = `${bgCombatCollapsed ? '▸' : '▾'} ${t('bg.lastCombat')}`;
  if (odds && liveState()!.settings.showBgSim !== false) {
    // bgSimUiEnabled
    const simKey = odds.engine === 'pro' ? 'bg.simPro' : 'bg.simEstimate';
    headText += ' · ' + fmt(simKey, { w: odds.win, t: odds.tie, l: odds.loss });
    if (odds.unknown) headText += ` · ${fmt('bg.simUnknown', { n: odds.unknown })}`;
    if (odds.trinketsUnknown) headText += ` · ${t('bg.simTrinketsUnknown')}`;
  } else if (bg.simUnsupportedReason && liveState()!.settings.showBgSim !== false) {
    headText += ` · ${t(`bg.simUnsupported.${bg.simUnsupportedReason}`)}`;
  }
  if (bgResimMode && bgResimStatus === 'loading') headText += ` · ${t('bg.resimLoading')}`;
  else if (bgResimMode && bgResimStatus === 'error') headText += ` · ${t('bg.resimError')}`;
  head.textContent = headText;
  head.title = bg.simUnsupportedReason
    ? t(
        bg.simUnsupportedReason === 'duo' ||
          bg.simUnsupportedReason === 'trinket' ||
          bg.simUnsupportedReason === 'dark-gift' ||
          bg.simUnsupportedReason === 'anomaly'
          ? `bg.simUnsupported.${bg.simUnsupportedReason}`
          : 'bg.simUnsupported.unknown',
      )
    : odds?.trinketsUnknown
      ? t('bg.simTrinketsUnknown')
      : t(odds?.engine === 'pro' ? 'bg.simNotePro' : 'bg.simNoteBasic');
  host.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgCombatCollapsed = !bgCombatCollapsed;
    host.render();
  });
  wrap.append(head);

  if (!bgCombatCollapsed && odds && liveState()!.settings.showBgSim !== false) {
    const parts: string[] = [];
    if (odds.unknown) parts.push(fmt('bg.simUnknown', { n: odds.unknown }));
    if (odds.avgDamageDealt != null) {
      const key =
        odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageDealtPctl' : 'bg.simDamageDealt';
      parts.push(
        fmt(key, {
          avg: odds.avgDamageDealt,
          min: odds.minDamageDealt ?? odds.avgDamageDealt,
          max: odds.maxDamageDealt ?? odds.avgDamageDealt,
        }),
      );
    }
    if (odds.lethalFor != null) parts.push(fmt('bg.simLethalFor', { n: odds.lethalFor }));
    if (odds.avgDamageTaken != null) {
      const key =
        odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageTakenPctl' : 'bg.simDamageTaken';
      parts.push(
        fmt(key, {
          avg: odds.avgDamageTaken,
          min: odds.minDamageTaken ?? odds.avgDamageTaken,
          max: odds.maxDamageTaken ?? odds.avgDamageTaken,
        }),
      );
    }
    if (odds.lethalAgainst != null) {
      parts.push(fmt('bg.simLethalAgainst', { n: odds.lethalAgainst }));
    }
    if (parts.length) {
      const detail = document.createElement('div');
      detail.className = 'bg-sim-detail';
      detail.textContent = parts.join(' · ');
      wrap.append(detail);
    }
  }

  // 重摆按钮（有我方阵容且开启模拟时）
  if (
    !bgCombatCollapsed &&
    mine?.cards.length &&
    opp?.cards.length &&
    !bg.simUnsupportedReason &&
    !bg.duoBoards &&
    liveState()!.settings.showBgSim !== false
  ) {
    // bgResimButtonVisible
    const tools = document.createElement('div');
    tools.className = 'bg-combat-tools';
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'bg-resim-btn';
    btn.textContent = bgResimMode ? t('bg.resimDone') : t('bg.resim');
    btn.title = t('bg.simNoteBasic');
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (bgResimMode) {
        bgResimRequestSeq++;
        bgResimMode = false;
        bgResimMine = null;
        bgResimOdds = null;
        bgResimStatus = 'idle';
        host.render();
      } else {
        bgResimMode = true;
        bgCombatCollapsed = false;
        bgResimMine = mine.cards.map((c) => ({ ...c }));
        bgResimOdds = null;
        bgResimStatus = 'idle';
        host.render();
      }
    });
    tools.append(btn);
    const best = document.createElement('button');
    best.type = 'button';
    best.className = 'bg-resim-btn';
    best.textContent = t('bg.bestPos');
    best.addEventListener('click', async (e) => {
      e.stopPropagation();
      if (!host.api.simulateBgBattle || !mine?.cards.length || !opp?.cards.length) return;
      // 与 rerunBgResim 同口径：进入时 ++ 序号，盘面变化或连点使在途请求作废
      const requestSeq = ++bgResimRequestSeq;
      const signature = bgResimSignature;
      bgResimMode = true;
      bgResimMine = mine.cards.map((c) => ({ ...c }));
      bgResimStatus = 'loading';
      host.render();
      try {
        const r = await host.api.simulateBgBattle({
          mine: toSimPayload(bgResimMine),
          opp: toSimPayload(bgResimOpp ?? opp.cards),
          myTier: bgTierFromHeroes(bg, true),
          oppTier: bgTierFromHeroes(bg, false),
          myHero: bgHeroMine(bg)?.heroCardId,
          oppHero: bgHeroOpp(bg)?.heroCardId,
          myHealth: bgHeroEffectiveHealth(bgHeroMine(bg)),
          oppHealth: bgHeroEffectiveHealth(bgHeroOpp(bg)),
          currentTurn: bg.simContext?.currentTurn,
          numberOfPlayersAlive: bg.simContext?.numberOfPlayersAlive,
          searchBest: true,
          ...bgManualSimCtx(bg),
        });
        if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
        bgResimOdds = r;
        bgResimStatus = r ? 'idle' : 'error';
        if (r?.bestMine?.length) {
          const unused = bgResimMine.slice();
          bgResimMine = r.bestMine.map((m) => {
            const idx = unused.findIndex((c) => c.cardId === m.cardId);
            const prev = idx >= 0 ? unused.splice(idx, 1)[0] : undefined;
            return prev
              ? { ...prev, atk: m.atk, health: m.health }
              : {
                  cardId: m.cardId,
                  name: m.cardId,
                  cost: 0,
                  atk: m.atk,
                  health: m.health,
                };
          });
        }
        host.render();
      } catch {
        if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
        bgResimOdds = null;
        bgResimStatus = 'error';
        host.render();
      }
    });
    tools.append(best);
    const exp = document.createElement('button');
    exp.type = 'button';
    exp.className = 'bg-resim-btn';
    exp.textContent = t('bg.exportBoard');
    exp.addEventListener('click', (e) => {
      e.stopPropagation();
      const named = {
        v: 1,
        mine: (bgResimMine ?? mine.cards).map((c) => ({ ...toSimPayload([c])[0], name: c.name })),
        opp: (bgResimOpp ?? opp.cards).map((c) => ({ ...toSimPayload([c])[0], name: c.name })),
        myHero: bgHeroMine(bg)?.heroCardId,
        oppHero: bgHeroOpp(bg)?.heroCardId,
        myTier: bgTierFromHeroes(bg, true),
        oppTier: bgTierFromHeroes(bg, false),
      };
      bgBoardIoText = JSON.stringify(named);
      bgBoardIoOpen = true;
      bgBoardIoMsg = t('bg.exportOk');
      void navigator.clipboard.writeText(bgBoardIoText).catch(() => {
        /* 剪贴板失败仍保留文本框 */
      });
      host.render();
    });
    tools.append(exp);
    const imp = document.createElement('button');
    imp.type = 'button';
    imp.className = 'bg-resim-btn';
    imp.textContent = t('bg.importBoard');
    imp.addEventListener('click', (e) => {
      e.stopPropagation();
      bgBoardIoOpen = !bgBoardIoOpen;
      bgBoardIoMsg = '';
      host.render();
    });
    tools.append(imp);
    wrap.append(tools);
    if (bgBoardIoOpen) {
      const io = document.createElement('div');
      io.className = 'bg-board-io';
      const ta = document.createElement('textarea');
      ta.value = bgBoardIoText;
      ta.addEventListener('click', (e) => e.stopPropagation());
      ta.addEventListener('input', () => {
        bgBoardIoText = ta.value;
      });
      const apply = document.createElement('button');
      apply.type = 'button';
      apply.className = 'bg-resim-btn';
      apply.textContent = t('bg.importApply');
      apply.addEventListener('click', (e) => {
        e.stopPropagation();
        const parsed = parseOverlayBoardJson(bgBoardIoText || ta.value);
        if (!parsed) {
          bgBoardIoMsg = t('bg.importFail');
          host.render();
          return;
        }
        bgResimMode = true;
        bgCombatCollapsed = false;
        bgResimMine = parsed.mine;
        bgResimOpp = parsed.opp;
        bgBoardIoMsg = '';
        void rerunBgResim(bg, parsed.opp);
        host.render();
      });
      io.append(ta, apply);
      if (bgBoardIoMsg) {
        const msg = document.createElement('div');
        msg.className = 'bg-sim-detail';
        msg.textContent = bgBoardIoMsg;
        io.append(msg);
      }
      wrap.append(io);
    }
  }

  if (!bgCombatCollapsed) {
    const cols = document.createElement('div');
    cols.className = 'bg-combat-cols';

    const mkCol = (
      title: string,
      snap: { turn: number; cards: BgBoardCardVM[] } | null | undefined,
      opts?: { reorder?: boolean },
    ) => {
      const col = document.createElement('div');
      col.className = 'bg-combat-col';
      const th = document.createElement('div');
      th.className = 'sep bg-combat-col-title';
      th.textContent =
        snap && snap.turn > 0
          ? `${title} · ${fmt('bg.turnLabel', { n: bgRound(snap.turn) })}`
          : title;
      col.append(th);
      const cards = opts?.reorder && bgResimMine ? bgResimMine : snap?.cards;
      if (cards && cards.length) {
        cards.forEach((c, idx) => {
          const row = host.mkRow({
            cost: c.cost,
            name: c.name,
            right: c.atk != null && c.health != null ? `${c.atk}/${c.health}` : '', // bgCombatAtkHp
            cardId: c.cardId,
          });
          if (opts?.reorder && bgResimMine) {
            const moves = document.createElement('span');
            moves.className = 'bg-resim-moves';
            const up = document.createElement('button');
            up.type = 'button';
            up.textContent = '▲';
            up.title = t('bg.resimUp');
            up.disabled = idx === 0;
            up.addEventListener('click', (e) => {
              e.stopPropagation();
              if (idx <= 0 || !bgResimMine) return;
              const tmp = bgResimMine[idx - 1];
              bgResimMine[idx - 1] = bgResimMine[idx];
              bgResimMine[idx] = tmp;
              void rerunBgResim(bg, opp?.cards ?? []);
              host.render();
            });
            const down = document.createElement('button');
            down.type = 'button';
            down.textContent = '▼';
            down.title = t('bg.resimDown');
            down.disabled = idx >= bgResimMine.length - 1;
            down.addEventListener('click', (e) => {
              e.stopPropagation();
              if (!bgResimMine || idx >= bgResimMine.length - 1) return;
              const tmp = bgResimMine[idx + 1];
              bgResimMine[idx + 1] = bgResimMine[idx];
              bgResimMine[idx] = tmp;
              void rerunBgResim(bg, opp?.cards ?? []);
              host.render();
            });
            moves.append(up, down);
            row.append(moves);
          }
          col.append(row);
        });
      } else {
        const empty = document.createElement('div');
        empty.className = 'bg-board-names';
        empty.textContent = '—';
        col.append(empty);
      }
      return col;
    };

    cols.append(
      mkCol(t('bg.myBoard'), mine, { reorder: bgResimMode }),
      ...(bg.duoBoards?.myTeammate
        ? [
            mkCol(
              `${t('bg.myTeammateBoard')} · ${bg.duoBoards.myTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.myTeammate.board,
            ),
          ]
        : []),
      mkCol(
        opp ? `${t('bg.oppBoard')} · ${opp.label}` : t('bg.oppBoard'),
        bgResimOpp ? { turn: opp?.turn ?? 0, cards: bgResimOpp } : opp,
      ),
      ...(bg.duoBoards?.oppTeammate
        ? [
            mkCol(
              `${t('bg.oppTeammateBoard')} · ${bg.duoBoards.oppTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.oppTeammate.board,
            ),
          ]
        : []),
    );
    wrap.append(cols);
  }

  body.append(wrap);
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

    host.setActiveTileLoader(bgPoolTiles);
    for (const group of pool.tiers) {
      const minions =
        selected == null ? group.minions : group.minions.filter((m) => m.races.includes(selected));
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
  }
  host.setActiveTileLoader(null);

  poolHost.append(wrap);
}
