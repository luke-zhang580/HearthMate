/**
 * 战棋主区：环境行（异常/饰品/部落/三连/铸币/血线/商店/MMR）+ 英雄列表（悬停交手阵容）。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr } from '../shared/i18n.js';
import { bgRound } from '../overlayMath.js';
import {
  bgEnvRowShouldShow,
  bgHeroHpText,
  bgHeroPlacePrefix,
  bgRecentBoards,
  bgShopCompletesTriple,
  bgTierStars,
  bgTrinketNames,
  hsArtTileCss,
  latestHeroBoard,
} from '../../../shared/overlay.js';
import { tribesForDisplay } from '../../../shared/bgTribes.js';
import { host } from './state.js';
import { renderBgLastCombatSection } from './combat.js';

/** 战棋主区：环境行 + 英雄列表 + 上次战斗（写入 #bg-main，不碰随从池宿主） */
export function renderBgMain(bg: BgVM): void {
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
      row.style.backgroundImage = hsArtTileCss(h.heroCardId);
    }
    const shade = document.createElement('div');
    shade.className = 'shade';

    const mark = document.createElement('div');
    mark.className = 'bg-mark';
    mark.textContent = h.isNextOpponent ? '▶' : '';
    mark.title = h.isNextOpponent ? t('bg.nextOpp') : '';

    const name = document.createElement('div');
    name.className = 'name';
    name.textContent = `${bgHeroPlacePrefix(h.place)}${h.name}`;
    name.title = h.name;

    // 对手已获得饰品：整行与名字 title 追加饰品名列表（日志可见时才有）
    if (h.trinkets && h.trinkets.length > 0) {
      const trinketLine = `${t('bg.trinkets')}: ${bgTrinketNames(h.trinkets)}`;
      row.title = trinketLine;
      name.title = `${h.name}\n${trinketLine}`;
    }

    const meta = document.createElement('div');
    meta.className = 'bg-meta';
    const hp = document.createElement('span');
    hp.textContent = bgHeroHpText(h.health, h.armor);
    meta.append(hp);
    if (h.techLevel != null) {
      const tier = document.createElement('span');
      tier.className = 'bg-tier';
      tier.textContent = bgTierStars(h.techLevel);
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
    const avgRaw = h.avgPlace;
    const top4Raw = h.top4Pct;
    const top1Raw = h.top1Pct;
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
      // 显隐完全交给 CSS（.bg-hero-group:hover / .linger）：重建后不再需要 JS 复位
      board.className = 'bg-last-board';
      const head = document.createElement('div');
      head.className = 'sep';
      head.textContent = t('bg.lastBoard');
      board.append(head);
      const latestCards = h.lastBoard?.length ? h.lastBoard : latestHeroBoard(boards)?.cards;
      if (latestCards) {
        for (const c of latestCards) {
          board.append(host.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
        }
      }
      // 多条历史：按回合倒序展示最近 2–3 次（紧凑：标题 + 随从名）
      if (boards && boards.length > 1) {
        const recent = bgRecentBoards(boards);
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
      // hero 行与阵容包进同一 hover 容器：从行移到阵容不再触发 mouseleave 秒隐藏。
      // 展开态由 CSS `.bg-hero-group:hover` 直接驱动（P2-21）：renderBgMain 每次都整建
      // #bg-main，而金币/血量/商店任一变化都会翻指纹，靠 JS 在新元素上等 mouseenter
      // 就会「鼠标没动 → 阵容当场消失」。JS 只留 `.linger` 延时类，保住原来的
      // 150ms 宽限（斜向滑出 / 短暂越界不闪没）。
      const group = document.createElement('div');
      group.className = 'bg-hero-group';
      group.append(row, board);
      let hideTimer: ReturnType<typeof setTimeout> | null = null;
      group.addEventListener('mouseenter', () => {
        if (hideTimer) {
          clearTimeout(hideTimer);
          hideTimer = null;
        }
        group.classList.remove('linger');
      });
      group.addEventListener('mouseleave', () => {
        if (hideTimer) clearTimeout(hideTimer);
        group.classList.add('linger');
        hideTimer = setTimeout(() => {
          hideTimer = null;
          group.classList.remove('linger');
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
  const shouldShow = bgEnvRowShouldShow({
    anomaly: hasAnomaly,
    trinkets: hasTrinkets,
    races: hasRaces,
    triples: hasTriples,
    gold: hasGold,
    curve: hasCurve,
    shop: hasShop,
    mmr: hasMmr,
  });
  if (!shouldShow) return;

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
