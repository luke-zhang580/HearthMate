/**
 * 战棋主区：环境行（异常/饰品/部落/三连/铸币/血线/商店/MMR）+ 英雄列表（悬停交手阵容）。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr } from '../shared/i18n.js';
import { setTip, setTipKv } from '../ui/tip.js';
import { cardArtTileCss, svgIcon } from '../shared/dom.js';
import { bgRound } from '../overlayMath.js';
import {
  bgEnvRowShouldShow,
  bgHeroHpText,
  bgOfferCloudView,
  bgOfferMineView,
  bgPoolRaceIndex,
  bgPoolRacesOf,
  bgRecentBoards,
  bgShopCompletesTriple,
  bgShopPinMark,
  bgTrinketNames,
  latestHeroBoard,
} from '../../../shared/overlay.js';
import { tribesForDisplay } from '../../../shared/bgTribes.js';
import { host } from './state.js';
import { renderBgLastCombatSection } from './combat.js';
import { currentBgPins } from './pins.js';

/**
 * 英雄行里的新节点抬到 `.shade` 之上。
 * overlay.css 只给 `.bg-mark / .name / .bg-meta` 写了 `position: relative; z-index: 1`，
 * 而 `.shade` 是 absolute，会盖住新增的静态子节点（名次 tile / 头像 / 圆点 / 箭头）。
 * 本轮不改 CSS，故在 TS 里内联抬层；CSS 补上同名规则后可删。
 */
/** 战棋主区：环境行 + 英雄列表 + 上次战斗（写入 #bg-main，不碰随从池宿主） */
export function renderBgMain(bg: BgVM): void {
  host.$('#bg-title').textContent = t('overlay.bgTitle');
  host.$('#bg-sub').textContent = '';
  const body = host.$('#bg-main');
  body.innerHTML = '';

  // 头部下方：异常 / 饰品 / 本局种族（无数据不渲染）
  renderBgEnvRow(body, bg);
  // 选人阶段：候选英雄 + 云端场均。决策发生在选之前，数据必须在这时候就在屏上
  renderBgHeroPicks(body, bg);
  // WP-4C：饰品 / 黑暗赠礼选择时刻同理——窗口打开期间在候选旁给平均名次与选取率
  renderBgOffer(body, bg);

  // 空态占位：刚进战棋、英雄列表还没解析出来时不留一块空面板
  if (bg.heroes.length === 0) {
    // §6.13：空态统一走 .waiting-card 结构（图标 + 标题 + 状态行）
    const card = document.createElement('div');
    card.className = 'waiting-card';
    const head = document.createElement('div');
    head.className = 'head';
    head.append(svgIcon('i-status'));
    const title = document.createElement('span');
    title.textContent = t('overlay.bgTitle');
    head.append(title);
    const state = document.createElement('div');
    state.className = 'state';
    state.textContent = tOr('bg.waiting', '…');
    card.append(head, state);
    body.append(card);
  }

  // IR-B-07：Duo 的名次是队伍名次（1–4）、前二为胜——着色口径跟着换，不再把 4 支队伍全标「前四」
  const topCut = bg.isDuo ? 2 : 4;
  for (const h of bg.heroes) {
    const row = document.createElement('div');
    row.className =
      'bg-hero-row' +
      (h.isNextOpponent ? ' next-opp' : '') +
      (h.isMine ? ' me' : '') +
      (h.isTeammate ? ' teammate' : '');
    if (h.heroCardId) {
      row.dataset.cardId = h.heroCardId;
      row.style.backgroundImage = cardArtTileCss(h.heroCardId);
    }
    const shade = document.createElement('div');
    shade.className = 'shade';

    // 名次 tile 20×20（§6.11 ②）：第 1 名 ok 底 + i-star-f、前四（Duo 前二）top4、其余 err-soft。
    // 名次未解析时不建 tile，不留空胶囊。
    const p = h.place;
    const place = p != null ? document.createElement('div') : null;
    if (place && p != null) {
      place.className = 'bg-place ' + (p === 1 ? 'top1' : p <= topCut ? 'top4' : 'bottom');
      if (p === 1) place.append(svgIcon('i-star-f', 'ic xs'));
      else {
        const n = document.createElement('span');
        n.textContent = String(p);
        place.append(n);
      }
      setTip(place, fmt('matches.bgPlace', { n: p }));
    }

    const avatar = document.createElement('div');
    avatar.className = 'avatar';
    if (h.heroCardId) avatar.style.backgroundImage = cardArtTileCss(h.heroCardId);

    const name = document.createElement('div');
    name.className = 'name';
    name.textContent = h.name;
    setTip(name, h.name);

    // 对手已获得饰品：整行与名字 tooltip 追加饰品名列表（日志可见时才有）
    if (h.trinkets && h.trinkets.length > 0) {
      const trinketLine = bgTrinketNames(h.trinkets);
      setTipKv(row, [[t('bg.trinkets'), trinketLine]], h.name);
      setTipKv(name, [[t('bg.trinkets'), trinketLine]], h.name);
    }

    const meta = document.createElement('div');
    meta.className = 'bg-meta';
    const hp = document.createElement('span');
    hp.className = 'hp' + (h.health + h.armor < 15 ? ' low' : '');
    hp.textContent = bgHeroHpText(h.health, h.armor);
    meta.append(hp);
    if (h.techLevel != null) {
      // 酒馆等级不是警告：胶囊字 --hm-text 700，星字符改 i-tier-up 图标（§6.11 ②）
      const tier = document.createElement('span');
      tier.className = 'bg-tier';
      tier.append(svgIcon('i-tier-up', 'ic xs'));
      const lvl = document.createElement('span');
      lvl.textContent = String(h.techLevel);
      tier.append(lvl);
      const ups = h.tierUps ?? [];
      if (ups.length > 0) {
        // 胶囊右小字：最近一次升本回合；全部历史进 data-tip 键值表
        const up = document.createElement('span');
        up.className = 'up bg-tier-ups';
        up.append(svgIcon('i-chevron-up', 'ic xs'));
        const turn = document.createElement('span');
        turn.textContent = String(bgRound(ups[ups.length - 1]!.turn));
        up.append(turn);
        tier.append(up);
        setTipKv(
          tier,
          ups.map((u) => [`T${u.tier}`, fmt('bg.turnLabel', { n: bgRound(u.turn) })]) as [
            string,
            string,
          ][],
          fmt('bg.tier', { n: h.techLevel }),
        );
      } else {
        setTip(tier, fmt('bg.tier', { n: h.techLevel }));
      }
      meta.append(tier);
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
      setTip(cloud, details.join(' · '));
      meta.append(cloud);
    }

    row.append(shade);
    // 抬到 .shade 之上由 overlay.css 的 .bg-hero-row 抬层规则负责，不再就地写 style
    if (place) row.append(place);
    row.append(avatar, name);
    if (h.isMine) {
      // 自己那行：实心圆点标记（行本体走 .me 的左缘线）
      const dot = document.createElement('span');
      dot.className = 'me-dot';
      row.append(dot);
    } else if (h.isTeammate) {
      // Duo 队友：同一个圆点（我方队伍），tooltip 写明是队友（IR-B-07）
      const dot = document.createElement('span');
      dot.className = 'me-dot teammate-dot';
      setTip(dot, t('bg.myTeammateBoard'));
      row.append(dot);
    }
    if (h.isNextOpponent) {
      const nextIc = svgIcon('i-arrow-right-f', 'ic next-ic');
      setTip(nextIc, t('bg.nextOpp'));
      row.append(nextIc);
    }
    row.append(meta);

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

/** 金币行文案（建与 patch 共用，避免两处拼法漂移） */
function bgGoldRowText(bg: BgVM): string {
  return [
    bg.gold != null ? fmt('bg.gold', { n: bg.gold }) : '',
    bg.goldNext != null ? fmt('bg.goldNext', { n: bg.goldNext }) : '',
    bg.bloodGemAtk != null || bg.bloodGemHealth != null
      ? fmt('bg.bloodGem', { atk: bg.bloodGemAtk ?? 0, hp: bg.bloodGemHealth ?? 0 })
      : '',
  ]
    .filter(Boolean)
    .join(' · ');
}

/** 血线柱状条：整行子节点重建（最多十几根柱子，比整建面板便宜两个数量级） */
function fillBgHpCurve(
  row: HTMLElement,
  curve: readonly { turn: number; mine: number; opp?: number }[],
): void {
  row.innerHTML = '';
  const maxHp = Math.max(1, ...curve.map((p) => Math.max(p.mine, p.opp ?? 0)));
  for (const p of curve) {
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
}

/**
 * 数值 patch（docs/12 §4.4）：结构指纹不变、只有金币 / 血宝石 / 血线数值变了时走这里，
 * 不再 `innerHTML=''` 整建英雄列表。宿主节点不在（结构其实变了）→ 返回 false，
 * 由调用方退回整建，宁可多建一次也不能让面板停在旧数字上。
 */
export function patchBgMainValues(bg: BgVM): boolean {
  const body = host.bgPanel?.querySelector('#bg-main');
  if (!body) return false;
  const goldRow = body.querySelector('.bg-gold-row');
  const hasGold =
    bg.gold != null || bg.goldNext != null || bg.bloodGemAtk != null || bg.bloodGemHealth != null;
  if (hasGold !== !!goldRow) return false;
  if (goldRow) goldRow.textContent = bgGoldRowText(bg);
  const curveRow = body.querySelector('.bg-hp-curve');
  const hasCurve = !!bg.hpCurve?.length;
  if (hasCurve !== !!curveRow) return false;
  if (curveRow && bg.hpCurve) fillBgHpCurve(curveRow as HTMLElement, bg.hpCurve);
  return true;
}

/**
 * 英雄选择阶段的候选表：每行「英雄名 · 场均 · 前四 · 冠军 · 样本量」。
 * 云端缺数据时显式写「无云端数据」，不留空行让人以为是 0。
 */
function renderBgHeroPicks(body: HTMLElement, bg: BgVM): void {
  const picks = bg.heroPicks;
  if (!picks?.length) return;
  const block = document.createElement('div');
  block.className = 'bg-hero-picks';
  const head = document.createElement('div');
  head.className = 'sep';
  head.textContent = t('bg.heroPicks');
  setTip(head, t('bg.heroPicksHint'));
  block.append(head);
  for (const pick of picks) {
    const row = document.createElement('div');
    row.className = 'bg-env-races';
    row.dataset.cardId = pick.heroCardId;
    const name = document.createElement('span');
    name.className = 'bg-env-label';
    name.textContent = pick.name;
    row.append(name);
    const stat = document.createElement('span');
    const avg =
      typeof pick.avgPlace === 'number' && Number.isFinite(pick.avgPlace)
        ? pick.avgPlace
        : undefined;
    if (avg == null) {
      stat.textContent = t('bg.heroPickNoData');
    } else {
      const bits = [fmt('cloud.avgPlace', { n: avg.toFixed(2) })];
      if (typeof pick.top4Pct === 'number' && Number.isFinite(pick.top4Pct)) {
        bits.push(fmt('cloud.top4', { n: pick.top4Pct.toFixed(1) }));
      }
      if (typeof pick.top1Pct === 'number' && Number.isFinite(pick.top1Pct)) {
        bits.push(fmt('cloud.top1', { n: pick.top1Pct.toFixed(1) }));
      }
      if (pick.cloudN != null) bits.push(fmt('meta.sampleN', { n: pick.cloudN }));
      stat.textContent = bits.join(' · ');
    }
    row.append(stat);
    block.append(row);
  }
  body.append(block);
}

type BgOfferVMOf = NonNullable<BgVM['offer']>;
type BgOfferCandidateOf = BgOfferVMOf['candidates'][number];

/** 候选的云端一栏文案（Firestone；云统计关闭 / 无数据如实写） */
function bgOfferCloudText(c: BgOfferCandidateOf, cloudOn: boolean): string {
  const view = bgOfferCloudView(c, cloudOn);
  if (view.state === 'off') return t('bg.offer.cloudOff');
  if (view.state === 'none') return t('bg.heroPickNoData');
  const bits = ['Firestone', fmt('cloud.avgPlace', { n: view.avg })];
  if (view.pick != null) bits.push(fmt('bg.offer.pickRate', { n: view.pick }));
  if (view.n != null) bits.push(fmt('meta.sampleN', { n: view.n }));
  if (view.low) bits.push(t('bg.offer.lowSample'));
  return bits.join(' · ');
}

/** 候选的本机一栏文案（本机战绩；样本不足只报次数） */
function bgOfferMineText(c: BgOfferCandidateOf): { text: string; low: boolean } {
  const view = bgOfferMineView(c);
  if (view.state === 'none') return { text: t('bg.offer.mineNone'), low: true };
  const picks = fmt('bg.offer.picks', { picked: view.picked, offered: view.offered });
  if (view.state === 'low') {
    return { text: [t('bg.offer.mine'), picks, t('bg.offer.lowSample')].join(' · '), low: true };
  }
  const bits = [t('bg.offer.mine')];
  if (view.avg != null) bits.push(fmt('cloud.avgPlace', { n: view.avg }));
  bits.push(fmt('bg.offer.pickRate', { n: view.pick }), picks);
  return { text: bits.join(' · '), low: false };
}

/**
 * 饰品 / 黑暗赠礼选择（WP-4C，F1-07）：只在选择窗口打开时出现。每个候选两行统计——
 * 云端（Firestone 公开统计，云统计开关下；黑暗赠礼没有公开统计）与本机战绩（同模式）。
 * 数据来源写进标题提示（D-11：如实标注、未获授权、仅供个人使用）。
 */
function renderBgOffer(body: HTMLElement, bg: BgVM): void {
  const offer = bg.offer;
  if (!offer?.candidates.length) return;
  const settings = liveState()?.settings;
  const cloudOn = settings?.cloudStatsEnabled !== false;
  const block = document.createElement('div');
  block.className = 'bg-hero-picks bg-offer';
  block.dataset.kind = offer.kind;
  const head = document.createElement('div');
  head.className = 'sep';
  head.textContent = t(offer.kind === 'darkGift' ? 'bg.offer.darkGift' : 'bg.offer.trinket');
  setTip(
    head,
    cloudOn
      ? fmt('bg.offer.hint', {
          mmr: settings?.bgMmrSlice ?? 'mmr-100',
          time: settings?.bgTimeSlice ?? 'last-patch',
        })
      : t('bg.offer.hintCloudOff'),
  );
  block.append(head);
  for (const c of offer.candidates) {
    const row = document.createElement('div');
    row.className = 'bg-offer-row';
    row.dataset.cardId = c.cardId;
    const name = document.createElement('span');
    name.className = 'bg-env-label bg-offer-name';
    const gift = offer.kind === 'darkGift' ? (c.giftName ?? t('bg.offer.giftUnknown')) : undefined;
    const label = gift ? `${c.name} · ${gift}` : c.name;
    name.textContent = label;
    setTip(name, label);
    const cloud = document.createElement('span');
    cloud.className = 'bg-offer-cloud';
    cloud.textContent = bgOfferCloudText(c, cloudOn);
    const mine = bgOfferMineText(c);
    const mineEl = document.createElement('span');
    mineEl.className = 'bg-offer-mine' + (mine.low ? ' low' : '');
    mineEl.textContent = mine.text;
    row.append(name, cloud, mineEl);
    block.append(row);
  }
  body.append(block);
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
  let hpCurve: HTMLElement | null = null;

  if (hasAnomaly && bg.anomaly) {
    const row = document.createElement('div');
    row.className = 'bg-chip bg-env-anomaly';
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
    row.className = 'bg-chip bg-env-trinkets';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.trinkets');
    row.append(lab);
    for (const tr of bg.myTrinkets) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = tr.cardId;
      chip.textContent = tr.name;
      setTip(chip, tr.name);
      row.append(chip);
    }
    env.append(row);
  }

  if (hasRaces) {
    const row = document.createElement('div');
    row.className = 'bg-chip bg-env-races bg-env-tribes' + (tribes.approx ? ' approx' : '');
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t(tribes.approx ? 'bg.races' : 'bg.tribes');
    if (tribes.approx) {
      setTip(lab, t('bg.racesApprox'));
      setTip(row, t('bg.racesApprox'));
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
    row.className = 'bg-chip bg-env-triples';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.tripleNear');
    setTip(lab, t('bg.tripleNearHint'));
    setTip(row, t('bg.tripleNearHint'));
    row.append(lab);
    for (const m of bg.triplesNear) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = m.cardId;
      chip.textContent = m.name;
      setTip(chip, m.name);
      row.append(chip);
    }
    env.append(row);
  }

  if (hasGold) {
    const row = document.createElement('div');
    // 数值行给稳定类名：结构不变时按类名原位 patch，不整建面板（见 patchBgMainValues）；
    // 整串纯文本，挂 .bg-env-text 放开折行（IR-F-10）
    row.className = 'bg-chip bg-env-races bg-gold-row bg-env-text';
    row.textContent = bgGoldRowText(bg);
    env.append(row);
  }
  if (hasCurve && bg.hpCurve) {
    const row = document.createElement('div');
    row.className = 'bg-hp-curve';
    setTip(row, t('bg.hpCurve'));
    fillBgHpCurve(row, bg.hpCurve);
    hpCurve = row;
  }
  if (hasShop && bg.shop) {
    const row = document.createElement('div');
    row.className = 'bg-chip bg-env-triples';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.shop');
    row.append(lab);
    // WP-4C（F1-05）：置顶的随从 / 种族在商店里描边。商店 VM 不带种族，从随从池按根 id 查
    const pins = currentBgPins();
    const racesOf = bgPoolRaceIndex(liveState()?.bgPool?.tiers ?? []);
    for (const m of bg.shop) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = m.cardId;
      chip.textContent = m.name;
      const tips: string[] = [];
      if (bgShopCompletesTriple(m.cardId, bg.triplesNear)) {
        chip.classList.add('want');
        tips.push(t('bg.shopTriple'));
      }
      const pinMark = bgShopPinMark(m.cardId, bgPoolRacesOf(racesOf, m.cardId), pins);
      if (pinMark) {
        chip.classList.add('pinned');
        tips.push(t(pinMark === 'minion' ? 'bg.pin.shopMinion' : 'bg.pin.shopRace'));
      }
      if (tips.length > 0) setTip(chip, tips.join(' · '));
      row.append(chip);
    }
    env.append(row);
  }
  if (hasMmr && bg.oppMmr) {
    const row = document.createElement('div');
    row.className = 'bg-chip bg-env-races bg-env-text';
    // B9：公开榜只返回昵称、跨区重名取首条 → 只按昵称匹配上的分数标「疑似」
    row.textContent = bg.oppMmr
      .map((m) => {
        const text = fmt('bg.oppMmr', { name: m.name, n: m.rating });
        return m.approx ? fmt('misc.withNote', { text, note: t('bg.oppMmrApprox') }) : text;
      })
      .join(' · ');
    env.append(row);
  }

  body.append(env);
  if (hpCurve) body.append(hpCurve);
}
