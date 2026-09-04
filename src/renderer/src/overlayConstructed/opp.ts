/**
 * 对手面板与手牌标记：内容指纹切片、手牌 chip（面板列表 / 顶部弧形标记条共用）、对手牌库推断行。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr, fmtOr } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader } from '../shared/dom.js';
import {
  remainingDeckLinkKeys,
  chipLinkedToDeck,
  lookupArchetypeStat,
  HAND_AGE_OLD_TURNS,
} from '../overlayMath.js';
import { ui, lastFp } from './state.js';

const oppTiles = makeTileLazyLoader();

function oppContentSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  const opp = s.opp;
  const archStat =
    opp.archetype && s.cloud?.archetypes
      ? lookupArchetypeStat(opp.archetype.name, s.cloud.archetypes)
      : undefined;

  return {
    lang: s.lang,
    solo: ui.soloPanel,
    opp: {
      klass: opp.klass,
      name: opp.name,
      handSize: opp.handSize,
      deckCount: opp.deckCount,
      played: opp.played,
      summoned: opp.summoned,
      hand: st.showOppHand ? opp.hand : null,
      mulliganCount: opp.mulliganCount,
      deck: st.showOppDeckGuess ? opp.deck : null,
      deckImported: opp.deckImported,
      deckModelReliable: opp.deckModelReliable,
      holdModelReliable: opp.holdModelReliable,
      holdUnknownHand: opp.holdUnknownHand,
      holdPool: opp.holdPool,
      archetype: opp.archetype,
      guess: st.showOppDeckGuess ? opp.guess : null,
      history: opp.history,
    },
    inGame: s.game.inGame,
    gameType: s.game.gameType,
    secrets: st.showSecrets ? s.secrets : null,
    secretsKnown: st.showSecrets ? (s.secrets?.known ?? null) : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.opp ?? null) : null,
    gameChangers: st.showEffects ? (s.gameChangers?.opp ?? null) : null,
    board: st.showPlayOrder ? (s.board?.opp ?? null) : null,
    grave: st.showGrave ? (s.grave?.opp ?? null) : null,
    showOpponentPanel: st.showOpponentPanel,
    showSecrets: st.showSecrets,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showOppHand: st.showOppHand,
    showOppDeckGuess: st.showOppDeckGuess,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    graveCollapsed: ui.graveOppCollapsed,
    overlayFold: { ...ui.overlayFold },
    archStat: archStat ?? null,
    cloudConstructed: s.cloud?.constructed ?? null,
  };
}

/** 构造一个对手手牌标记 chip（面板列表与弧形标记条共用） */

function buildHandChip(c: OppHandCardVM, opts?: { arc?: boolean }): HTMLElement {
  // 面板条用 tile；弧形圆球用肖像（与 overlayCounters.hsArtPortraitUrl 同口径）
  const tileBg = (cardId: string) =>
    `linear-gradient(rgba(10,8,20,.5),rgba(10,8,20,.5)), url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(cardId)}.png)`;
  const portraitUrl = (cardId: string) =>
    `https://art.hearthstonejson.com/v1/256x/${encodeURIComponent(cardId)}.jpg`;
  const chip = document.createElement('div');
  chip.className = opts?.arc ? 'hand-chip hand-chip-arc' : 'hand-chip';
  if (c.origin === 'created') chip.classList.add('origin-created');
  else if (c.origin === 'start') chip.classList.add('origin-start');
  // 与 overlayCounters.handChipDerived 同口径：生成入手或带创建者的抽到复制
  const derived = c.origin === 'created' || !!c.creatorCardId;
  if (derived) {
    chip.classList.add('derived');
    chip.title = fmt('overlay.createdBy', { name: c.creatorName ?? c.creatorCardId ?? '?' });
  }
  if (c.pos != null && c.pos > 0) {
    // handChipSlotLabel
    chip.dataset.slot = String(c.pos);
    const slot = fmt('overlay.oppHandSlot', { n: c.pos });
    chip.title = chip.title ? `${slot} · ${chip.title}` : slot;
  }
  if (c.turnsInHand && c.turnsInHand > 0) {
    const held = fmt('overlay.turnsInHand', { n: c.turnsInHand });
    chip.title = chip.title ? `${held} · ${chip.title}` : held;
    // 与 overlayCounters.handChipAgeOld 同口径：久持标记
    if (c.turnsInHand >= HAND_AGE_OLD_TURNS) chip.classList.add('age-old');
  }
  if (c.forged) {
    chip.classList.add('forged');
    const tag = t('overlay.forged');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.stolen) {
    chip.classList.add('stolen');
    const tag = t('overlay.stolen');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.gift) {
    chip.classList.add('gift');
    const tag = t('overlay.gift');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.poolKey) {
    chip.classList.add('pool');
    const tag = tOr(`pool.${c.poolKey}`, c.poolKey);
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.buffs?.length) {
    chip.classList.add('buffed');
    const tag = c.buffs.map((b) => b.name).join(' · ');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.possibleCards?.length) {
    chip.dataset.possiblePool = '1';
    chip.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
    chip.dataset.possibleJson = JSON.stringify(c.possibleCards);
    const pool = fmt('overlay.possibleCount', { n: c.possibleCards.length });
    chip.title = chip.title ? `${pool} · ${chip.title}` : pool;
  }
  if (c.markers?.length) {
    const labels = c.markers.map((m) => t(`marker.${m}`)).join(' ');
    chip.title = chip.title ? `${labels} · ${chip.title}` : labels;
  }
  const deckKeys = remainingDeckLinkKeys(liveState()?.deck?.cards);
  if (chipLinkedToDeck(c, deckKeys)) {
    chip.classList.add('linked');
    const tag = t('overlay.linked');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }

  // 弧形：对齐 Firestone——已知/生成显示圆形卡图，未知显示入手回合；悬停出大图与衍生物池
  if (opts?.arc) {
    const artId = c.cardId || (derived ? c.creatorCardId : undefined);
    if (artId) {
      chip.classList.add('known');
      if (c.cardId) {
        const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
        chip.title = chip.title ? `${own} · ${chip.title}` : own;
        chip.dataset.cardId = c.cardId;
      } else if (c.creatorCardId) {
        chip.dataset.cardId = c.creatorCardId;
        chip.dataset.possiblePool = '1';
      }
      const img = document.createElement('img');
      img.className = 'chip-art';
      img.alt = c.name ?? c.creatorName ?? artId;
      img.decoding = 'async';
      img.draggable = false;
      img.src = portraitUrl(artId);
      chip.append(img);
      if (derived && !c.cardId) {
        const badge = document.createElement('span');
        badge.className = 'chip-created-badge';
        badge.textContent = '✦';
        chip.append(badge);
      }
    } else {
      // handChipTurnLabel(turn, origin)
      const label = c.origin === 'start' || c.turn <= 0 ? 'M' : String(c.turn);
      const main = document.createElement('span');
      main.className = 'chip-label';
      main.textContent = label;
      chip.append(main);
    }
    return chip;
  }

  let label: string;
  if (c.cardId) {
    chip.classList.add('known');
    const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
    chip.title = chip.title ? `${own} · ${chip.title}` : own;
    chip.dataset.cardId = c.cardId;
    label = String(c.cost ?? '?');
    chip.style.backgroundImage = tileBg(c.cardId);
  } else if (derived) {
    // 未知生成牌：✦ + 可能张数；悬停展示创建者大图与可能牌池
    const n = c.possibleCards?.length ?? 0;
    label = n > 0 ? `✦${n}` : '✦';
    if (c.creatorCardId && !chip.dataset.cardId) {
      chip.style.backgroundImage = tileBg(c.creatorCardId);
      chip.dataset.cardId = c.creatorCardId;
      chip.dataset.possiblePool = '1';
    }
  } else {
    // handChipTurnLabel：起手 M，其余入手回合
    label = c.origin === 'start' || c.turn <= 0 ? 'M' : String(c.turn);
  }
  const main = document.createElement('span');
  main.className = 'chip-label';
  main.textContent = label;
  chip.append(main);
  const markBits: string[] = [];
  if (c.markers?.length) markBits.push(...c.markers.map((m) => t(`marker.${m}`)));
  if (c.poolKey) markBits.push(tOr(`pool.${c.poolKey}`, c.poolKey));
  if (c.buffs?.length) markBits.push(fmt('overlay.handBuffs', { n: c.buffs.length }));
  if (markBits.length) {
    const marks = document.createElement('span');
    marks.className = 'chip-marks';
    marks.textContent = markBits.join('');
    chip.append(marks);
  }
  return chip;
}

/**
 * Firestone 扇形偏移（与 overlayCounters.handArcOffsetVh 同表 ×0.2 vh）。
 * renderer 不能 import main，表内联保持同口径。
 */
const HAND_ARC_LEFT_RAW: Record<number, readonly number[]> = {
  1: [-31],
  2: [-58, -4],
  3: [-75, -25, 23],
  4: [-95, -52, -7, 39],
  5: [-99, -65, -29, 6, 42],
  6: [-103, -75, -45, -15, 17, 45],
  7: [-106, -81, -56, -29, -3, 22, 46],
  8: [-104, -84, -62, -40, -17, 6, 28, 48],
  9: [-106, -87, -69, -49, -30, -10, 9, 29, 49],
  10: [-108, -90, -74, -56, -39, -21, -3, 15, 33, 50],
  11: [-109, -92, -76, -60, -44, -28, -13, 3, 20, 35, 50],
  12: [-109, -95, -80, -66, -51, -37, -22, -7, 9, 23, 38, 53],
};
const HAND_ARC_TOP_RAW: Record<number, readonly number[]> = {
  1: [29],
  2: [28, 29],
  3: [28, 28, 28],
  4: [14, 24, 29, 25],
  5: [15, 23, 30, 27, 21],
  6: [10, 21, 27, 31, 29, 23],
  7: [11, 21, 28, 31, 30, 26, 19],
  8: [9, 19, 25, 29, 31, 30, 26, 19],
  9: [3, 14, 23, 29, 31, 30, 28, 23, 15],
  10: [5, 14, 21, 26, 31, 32, 31, 29, 23, 16],
  11: [7, 15, 22, 28, 32, 34, 34, 32, 28, 23, 19],
  12: [3, 11, 18, 25, 29, 32, 33, 33, 31, 28, 23, 18],
};

function handArcOffsetVhLocal(handSize: number, index: number): { leftVh: number; topVh: number } {
  if (handSize <= 0 || index < 0) return { leftVh: 0, topVh: 5.8 };
  const tableN = Math.max(1, Math.min(12, handSize));
  const leftTable = HAND_ARC_LEFT_RAW[tableN]!;
  const topTable = HAND_ARC_TOP_RAW[tableN]!;
  let i = index;
  if (handSize > 12) i = Math.round((index / Math.max(1, handSize - 1)) * (tableN - 1));
  i = Math.max(0, Math.min(leftTable.length - 1, i));
  const round1 = (n: number) => Math.round(n * 10) / 10;
  return { leftVh: round1(leftTable[i]! * 0.2), topVh: round1(topTable[i]! * 0.2) };
}

/** 游戏画面顶部的对手手牌弧形标记：Firestone 扇形定位，按 ZONE_POSITION 逐张对应 */
export function renderHandMarks(): boolean {
  const strip = ui.handMarksStrip;
  if (!strip || !liveState()) return false;
  // chips 写进独立舞台，拖动手柄常驻不被重建
  const chipsHost = document.getElementById('hand-marks-chips') ?? strip;
  const s = liveState()!.settings;
  const hand = liveState()!.opp.hand ?? [];
  const show =
    !ui.soloPanel &&
    s.overlayEnabled &&
    s.showOppHandMarks &&
    liveState()!.game.inGame &&
    hand.length > 0; // handMarksShouldShow
  strip.classList.toggle('hidden', !show);
  strip.classList.add('hand-marks-arc');
  if (!show) {
    if (chipsHost.childElementCount) chipsHost.innerHTML = '';
    lastFp.hand = '';
    return false;
  }
  const fp = contentFp({
    lang: liveState()!.lang,
    hand,
    inGame: liveState()!.game.inGame,
    overlayEnabled: s.overlayEnabled,
    showOppHandMarks: s.showOppHandMarks,
    deckLink: remainingDeckLinkKeys(liveState()!.deck?.cards),
    arc: 1,
  });
  const skipped = fp === lastFp.hand;
  if (!skipped) {
    chipsHost.innerHTML = '';
    const n = hand.length;
    hand.forEach((c, i) => {
      const chip = buildHandChip(c, { arc: true });
      const { leftVh, topVh } = handArcOffsetVhLocal(n, i);
      chip.style.left = `calc(50% + ${leftVh}vh)`;
      chip.style.top = `${topVh}vh`;
      // 中间牌叠在上层，贴近 Firestone 手牌扇形遮挡关系
      chip.style.zIndex = String(1 + Math.min(i, n - 1 - i));
      chipsHost.append(chip);
    });
    const handle = document.getElementById('hand-marks-handle');
    if (handle) {
      const label = tOr('overlay.dragHandle', 'Drag hand-arc hints');
      handle.title = label;
      handle.setAttribute('aria-label', label);
    }
    lastFp.hand = fp;
  }
  // Firestone widget：宽=游戏高、高=0.1×高、水平居中（handMarksArcSize）
  const gameH = Math.max(1, innerHeight);
  const gameW = Math.max(1, innerWidth);
  const arcW = Math.min(gameW, gameH);
  const arcH = Math.round(gameH * 0.1);
  strip.style.width = `${arcW}px`;
  strip.style.height = `${arcH}px`;
  ui.positionPanel(
    strip,
    s.overlayPosHandMarks ?? { x: -1, y: -1 },
    Math.max(0, 0.5 * (gameW - gameH)),
    0,
  );
  strip.style.transform = `scale(${s.overlayScale})`;
  return !skipped;
}

/** 遮罩贴片定位：位置为屏幕比例（0–1），-1 用默认；夹紧到视口内 */

export function renderOppPanel(): boolean {
  if (!liveState()) return false;
  const s = liveState()!.settings;
  const opp = liveState()!.opp;
  // 独立对手窗口始终显示本面板；全屏模式仍尊重 showOpponentPanel
  if (ui.soloPanel === 'opp') {
    ui.oppPanel.classList.remove('hidden');
  } else if (ui.soloPanel) {
    return false;
  } else {
    ui.oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
    if (!s.showOpponentPanel) return false;
  }

  const fp = contentFp(oppContentSlice());
  if (fp === lastFp.opp) return false;

  ui.$('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? ui.tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : ''; // battleTagNick
  const parts = [klass, name].filter(Boolean);
  if (opp.archetype) {
    const label = fmtOr('overlay.archetypeCount', '{label} ({n})', {
      label: fmt('overlay.archetype', { name: opp.archetype.name }),
      n: opp.archetype.matchedCount,
    });
    parts.push(label);
  }
  if (opp.history) {
    parts.push(
      fmtOr('overlay.rematchBadge', '⚔ {text}', {
        text: fmt('overlay.rematch', { w: opp.history.wins, l: opp.history.losses }),
      }),
    );
  }
  const oppSub = ui.$('#opp-sub');
  const subText = parts.join(' · ');
  oppSub.textContent = subText;
  ui.oppPanel.dataset.klass = opp.klass ?? '';
  // 副标题窄时省略号截断：完整信息（职业+昵称+疑似套路+历史战绩）常驻 title；
  // 云端原型环境胜率有数据时追加一行（按英文 slug / 本地名双向尝试）
  let subTitle = subText;
  const archetypes = liveState()?.cloud?.archetypes;
  if (opp.archetype && archetypes) {
    const stat = lookupArchetypeStat(opp.archetype.name, archetypes);
    if (stat) {
      const wrLine = fmt('cloud.archetypeWrSample', {
        wr: stat.wr.toFixed(1),
        n: stat.n,
      });
      subTitle = subTitle ? `${subTitle}\n${wrLine}` : wrLine;
      const source = liveState()?.cloud?.constructed;
      if (source) {
        subTitle += `\n${fmt('cloud.slice', {
          source: source.source,
          format: source.format,
          rank: source.rank,
          time: source.time,
        })}`;
      }
    }
  }
  if (subTitle) oppSub.title = subTitle;
  else oppSub.removeAttribute('title');

  const body = ui.$('#opp-body');
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）
  oppTiles.reset();
  ui.setActiveTileLoader(oppTiles);

  if (s.showSecrets) {
    const sec = ui.secretSection();
    if (sec) body.append(sec);
  }

  if (s.showEffects) {
    const gcOpp = ui.gameChangersSection('opp');
    if (gcOpp) body.append(gcOpp);
    const fxOpp = ui.effectsSection('opp');
    if (fxOpp) body.append(fxOpp);
  }
  if (s.showPlayOrder) {
    const po = ui.playOrderSection('opp');
    if (po) body.append(po);
  }

  // 对手手牌 chips（在「已使用的牌」之前）
  const hand = opp.hand ?? [];
  if (s.showOppHand && (hand.length > 0 || opp.mulliganCount > 0)) {
    // oppHandSectionVisible
    const head = document.createElement('div');
    head.className = 'sep hand-head';
    const title = document.createElement('span');
    title.className = 'sep-label';
    title.textContent = fmt('overlay.oppHand', { n: hand.length });
    head.append(title);
    head.title = t('overlay.oppHandLegend');
    // 生成/衍生牌计数徽章（含带创建者标记的抽到复制）
    const createdN = hand.filter((c) => c.origin === 'created' || c.creatorCardId).length; // oppCreatedHandCount
    if (createdN > 0) {
      const cr = document.createElement('span');
      cr.className = 'hand-created-count';
      cr.textContent = fmt('overlay.oppCreatedCount', { n: createdN });
      head.append(cr);
    }
    if (opp.mulliganCount > 0) {
      const mul = document.createElement('span');
      mul.className = 'hand-mulligan';
      mul.textContent = fmt('overlay.oppMulligan', { n: opp.mulliganCount });
      head.append(mul);
    }
    body.append(head);

    if (hand.length > 0) {
      const chips = document.createElement('div');
      chips.className = 'hand-chips';
      for (const c of hand) chips.append(buildHandChip(c));
      body.append(chips);
    }
  }

  if (s.showOppDeckGuess && (opp.deckImported || (opp.guess?.length ?? 0) > 0)) {
    // oppDeckGuessVisible
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppDeckGuess');
    if (opp.archetype?.confidence != null) {
      sep.title = fmt('overlay.archetypeConfidence', {
        n: Math.round(opp.archetype.confidence * 100),
      });
    }
    if (opp.deckImported && !opp.deckModelReliable)
      sep.title = t('overlay.oppDrawChanceUnreliable');
    body.append(sep);
    if (opp.guess?.length && !opp.deckImported) {
      for (const g of opp.guess) {
        const row = ui.mkRow({
          cost: g.cost,
          name: g.name,
          right: g.seen ? t('overlay.guessSeen') : t('overlay.guessUnseen'),
          cardId: g.cardId,
          depleted: g.seen,
        });
        body.append(row);
      }
    }
    if (opp.deckImported && !opp.deckModelReliable) {
      const warning = document.createElement('div');
      warning.className = 'placeholder';
      warning.textContent = t('overlay.oppDrawChanceUnreliable');
      body.append(warning);
    }
    if (opp.deckImported) {
      const holdOf = (c: CardVM) => (opp.holdModelReliable ? c.holdChance : undefined);
      const alive = opp.deck.filter((c) => c.remaining > 0);
      const inHand = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) === 100);
      const gone = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) !== 100);
      for (const c of [...alive, ...inHand, ...gone]) {
        const drawChance =
          opp.deckModelReliable && opp.deckCount > 0 && c.remaining > 0
            ? Math.min(100, Math.round((c.remaining / opp.deckCount) * 100))
            : 0; // oppDeckDrawPct
        const holdChance = holdOf(c);
        // 格子只放一种含义（与 overlayPolicy.oppDeckRowPctKind 一致）：有剩余显示下一抽，已揭示在手用短标记，持有%只进 tooltip
        const pct =
          c.remaining > 0 && opp.deckModelReliable
            ? `${drawChance}%`
            : c.remaining === 0 && holdChance === 100
              ? t('overlay.oppHoldInHandShort')
              : '';
        let pctTitle: string | undefined;
        if (opp.deckModelReliable && c.remaining > 0 && holdChance != null) {
          pctTitle = fmt('overlay.oppDrawHoldChance', {
            draw: drawChance,
            count: opp.deckCount,
            hold: holdChance,
          });
        } else if (opp.deckModelReliable && c.remaining > 0) {
          pctTitle = fmt('overlay.oppDrawChance', { n: drawChance, count: opp.deckCount });
        } else if (holdChance === 100 && c.remaining === 0) {
          pctTitle = t('overlay.oppHoldChanceKnown');
        } else if (holdChance != null) {
          pctTitle = fmt('overlay.oppHoldChance', {
            n: holdChance,
            hand: opp.holdUnknownHand,
            pool: opp.holdPool,
          });
        }
        body.append(
          ui.mkRow({
            cost: c.cost,
            name: c.name,
            right: opp.deckModelReliable
              ? `×${c.remaining}`
              : c.remaining > 0
                ? `≤${c.remaining}`
                : '',
            cardId: c.cardId,
            rarity: c.rarity,
            depleted: opp.deckModelReliable && c.remaining === 0 && holdChance !== 100,
            pct,
            pctTitle,
          }),
        );
      }
    }
  }

  if (opp.played.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.played') + ' —';
    body.append(ph);
  } else {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.played');
    body.append(sep);
    for (const c of opp.played) {
      body.append(
        ui.mkRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.count}`,
          cardId: c.cardId,
          premium: c.premium,
        }),
      );
    }
  }
  // 衍生/召唤进场的牌（非从手牌打出）：token、复活、从牌库拉出
  if (opp.summoned.length) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppSummoned');
    body.append(sep);
    for (const c of opp.summoned) {
      const marks = (c.markers ?? []).map((m) => t(`marker.${m}`)).join('');
      const right = [c.gift ? t('overlay.gift') : '', marks, `×${c.count}`]
        .filter(Boolean)
        .join(' ');
      const row = ui.mkRow({ cost: c.cost, name: c.name, right, cardId: c.cardId });
      if (c.possibleCards?.length) {
        row.dataset.possiblePool = '1';
        row.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
        row.dataset.possibleJson = JSON.stringify(c.possibleCards);
      }
      if (c.gift) row.classList.add('gift');
      const bits = [
        c.creatorName ? fmt('overlay.createdBy', { name: c.creatorName }) : '',
        marks,
      ].filter(Boolean);
      if (bits.length) row.title = bits.join(' · ');
      body.append(row);
    }
  }
  if (s.showGrave) {
    const gOpp = ui.graveSection('opp');
    if (gOpp) body.append(gOpp);
  }
  ui.$('#opp-footer').innerHTML = '';
  const left = document.createElement('span');
  left.className = 'foot-pill hand';
  left.textContent = `${t('overlay.hand')} ${opp.handSize}`;
  const right = document.createElement('span');
  right.className = 'foot-pill deck';
  right.textContent = `${t('overlay.deck')} ${opp.deckCount}`;
  ui.$('#opp-footer').append(left, right);
  ui.setActiveTileLoader(null);
  restoreScrollTop(body, prevScroll);
  lastFp.opp = fp;
  return true;
}
