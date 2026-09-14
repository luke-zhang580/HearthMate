/**
 * 对手面板与手牌标记：内容指纹切片、手牌 chip（面板列表 / 顶部弧形标记条共用）、对手牌库推断行。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr, fmtOr } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader } from '../shared/dom.js';
import { withTileLoader } from '../shared/tileLoader.js';
import {
  remainingDeckLinkKeys,
  chipLinkedToDeck,
  lookupArchetypeStat,
  handChipAgeOld,
} from '../overlayMath.js';
import {
  handArcOffsetVh,
  handChipDerived,
  handChipOriginClass,
  handChipSlotLabel,
  handChipTurnLabel,
  handMarksArcSize,
  handMarksFpSlice,
  handMarksShouldShow,
  hsArtPortraitUrl,
  oppCreatedHandCount,
  oppDeckDrawPct,
  oppDeckGuessVisible,
  oppHandSectionVisible,
  showPossibleCount,
  timesCountLabel,
  hsArtTileCss,
  oppPanelFpSlice,
} from '../../../shared/overlay.js';
import { MARKER_I18N } from '../../../shared/cardMarkers.js';
import { ui, lastFp } from './state.js';
import { setTip, setTipKv } from '../ui/tip.js';
import {
  addMarks,
  fallbackAlertPlaceholders,
  footPill,
  icon,
  renderAlertLine,
  renderSubChips,
  setOrder,
  orderAll,
  OPP_ORDER,
  type AlertItem,
  type SubChip,
} from './ui.js';

const oppTiles = makeTileLazyLoader();

/**
 * 对手面板指纹切片：切片本体是 shared 纯函数（表驱动测试锁字段）。
 * 手牌 chip 的 linked 高亮读我方剩余牌库联动键，键列表必须进指纹（O-06）。
 */
function oppContentSlice(deckLinkKeys: readonly string[]): unknown {
  const s = liveState()!;
  const st = s.settings;
  const normal = s.settings.uiMode !== 'expert';
  const opp = s.opp;
  const archStat =
    opp.archetype && s.cloud?.archetypes
      ? lookupArchetypeStat(opp.archetype.name, s.cloud.archetypes)
      : undefined;

  return {
    ...oppPanelFpSlice({
      lang: s.lang,
      solo: ui.soloPanel,
      opp,
      deckLinkKeys,
      inGame: s.game.inGame,
      gameType: s.game.gameType,
      secrets: s.secrets ?? null,
      secretsKnown: s.secrets?.known ?? null,
      preview: st.overlayPreview,
      effects: s.effects?.opp ?? null,
      // 关键牌普通模式搬去贴屏竖条：留在指纹里会让每次场上变化白重建整个面板
      gameChangers: normal ? null : (s.gameChangers?.opp ?? null),
      board: s.board?.opp ?? null,
      grave: s.grave?.opp ?? null,
      // 奥秘助手与手牌推测普通模式不出：指纹按「开关关闭」计，口径与渲染处早退一致
      // （settings 本身不改，只是喂给纯函数的那份副本——纯函数签名有测试锁，不动）
      settings: normal ? { ...st, showSecrets: false, showOppHand: false } : st,
      graveCollapsed: ui.graveOppCollapsed,
      overlayFold: ui.overlayFold,
      archStat: archStat ?? null,
      cloudConstructed: s.cloud?.constructed ?? null,
    }),
    // 显隐随模式翻转：不进指纹的话切模式后面板不重建
    normal,
  };
}

/** 构造一个对手手牌标记 chip（面板列表与弧形标记条共用）；deckKeys 由调用方整帧算一次 */

function buildHandChip(
  c: OppHandCardVM,
  deckKeys: readonly string[],
  opts?: { arc?: boolean },
): HTMLElement {
  // 面板条用 tile；弧形圆球用肖像（CDN 地址单源：shared/overlay）
  const tileBg = (cardId: string) =>
    `linear-gradient(rgba(10,8,20,.5),rgba(10,8,20,.5)), ${hsArtTileCss(cardId)}`;
  const chip = document.createElement('div');
  chip.className = opts?.arc ? 'hand-chip hand-chip-arc' : 'hand-chip';
  // 提示逐条往前累积，出口一次性写 setTip（悬浮层没有 #hm-tip，setTip 同时写 title，行为不变）
  let tip = '';
  const originClass = handChipOriginClass(c.origin);
  if (originClass) chip.classList.add(originClass);
  // 生成入手或带创建者的抽到复制（单源：shared/overlay.handChipDerived）
  const derived = handChipDerived(c.origin, c.creatorCardId);
  if (derived) {
    chip.classList.add('derived');
    tip = fmt('overlay.createdBy', { name: c.creatorName ?? c.creatorCardId ?? '?' });
  }
  const slotLabel = handChipSlotLabel(c.pos);
  if (slotLabel) {
    chip.dataset.slot = slotLabel;
    const slot = fmt('overlay.oppHandSlot', { n: slotLabel });
    tip = tip ? `${slot} · ${tip}` : slot;
  }
  if (c.turnsInHand && c.turnsInHand > 0) {
    const held = fmt('overlay.turnsInHand', { n: c.turnsInHand });
    tip = tip ? `${held} · ${tip}` : held;
    // 久持标记（单源：shared/overlay.handChipAgeOld）
    if (handChipAgeOld(c.turnsInHand)) chip.classList.add('age-old');
  }
  if (c.forged) {
    chip.classList.add('forged');
    const tag = t('overlay.forged');
    tip = tip ? `${tag} · ${tip}` : tag;
  }
  if (c.stolen) {
    chip.classList.add('stolen');
    const tag = t('overlay.stolen');
    tip = tip ? `${tag} · ${tip}` : tag;
  }
  if (c.gift) {
    chip.classList.add('gift');
    const tag = t('overlay.gift');
    tip = tip ? `${tag} · ${tip}` : tag;
  }
  if (c.poolKey) {
    chip.classList.add('pool');
    const tag = tOr(`pool.${c.poolKey}`, c.poolKey);
    tip = tip ? `${tag} · ${tip}` : tag;
  }
  if (c.buffs?.length) {
    chip.classList.add('buffed');
    const tag = c.buffs.map((b) => b.name).join(' · ');
    tip = tip ? `${tag} · ${tip}` : tag;
  }
  if (c.possibleCards?.length) {
    chip.dataset.possiblePool = '1';
    chip.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
    chip.dataset.possibleJson = JSON.stringify(c.possibleCards);
    // 身份已知时不在标题写「可能 N」（单源：shared/overlay.showPossibleCount → cardMarkers）
    if (showPossibleCount(c.cardId, c.possibleCards.length)) {
      const pool = fmt('overlay.possibleCount', { n: c.possibleCards.length });
      tip = tip ? `${pool} · ${tip}` : pool;
    }
  }
  if (c.markers?.length) {
    const labels = c.markers.map((m) => t(MARKER_I18N[m])).join(' ');
    tip = tip ? `${labels} · ${tip}` : labels;
  }
  if (chipLinkedToDeck(c, deckKeys)) {
    chip.classList.add('linked');
    const tag = t('overlay.linked');
    tip = tip ? `${tag} · ${tip}` : tag;
  }

  // 弧形：对齐 Firestone——已知/生成显示圆形卡图，未知显示入手回合；悬停出大图与衍生物池
  if (opts?.arc) {
    const artId = c.cardId || (derived ? c.creatorCardId : undefined);
    if (artId) {
      chip.classList.add('known');
      if (c.cardId) {
        const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
        tip = tip ? `${own} · ${tip}` : own;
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
      img.src = hsArtPortraitUrl(artId);
      chip.append(img);
      if (derived && !c.cardId) {
        const badge = document.createElement('span');
        badge.className = 'chip-created-badge';
        badge.append(icon('i-sparkle'));
        chip.append(badge);
      }
    } else {
      const label = handChipTurnLabel(c.turn, c.origin);
      const main = document.createElement('span');
      main.className = 'chip-label';
      main.textContent = label;
      chip.append(main);
    }
    setTip(chip, tip);
    return chip;
  }

  let label: string;
  let labelIcon = '';
  if (c.cardId) {
    chip.classList.add('known');
    const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
    tip = tip ? `${own} · ${tip}` : own;
    chip.dataset.cardId = c.cardId;
    label = String(c.cost ?? '?');
    chip.style.backgroundImage = tileBg(c.cardId);
  } else if (derived) {
    // 未知生成牌：i-sparkle + 可能张数（字符 ✦ 由 §0.1 #4 禁用）；悬停展示创建者大图与可能牌池
    const n = c.possibleCards?.length ?? 0;
    label = n > 0 ? String(n) : '';
    labelIcon = 'i-sparkle';
    if (c.creatorCardId && !chip.dataset.cardId) {
      chip.style.backgroundImage = tileBg(c.creatorCardId);
      chip.dataset.cardId = c.creatorCardId;
      chip.dataset.possiblePool = '1';
    }
  } else {
    // 起手 M，其余入手回合（单源：shared/overlay.handChipTurnLabel）
    label = handChipTurnLabel(c.turn, c.origin);
  }
  const main = document.createElement('span');
  main.className = 'chip-label';
  if (labelIcon) main.append(icon(labelIcon));
  if (label) {
    const num = document.createElement('span');
    num.textContent = label;
    main.append(num);
  }
  chip.append(main);
  const markBits: string[] = [];
  if (c.markers?.length) markBits.push(...c.markers.map((m) => t(MARKER_I18N[m])));
  if (c.poolKey) markBits.push(tOr(`pool.${c.poolKey}`, c.poolKey));
  if (c.buffs?.length) markBits.push(fmt('overlay.handBuffs', { n: c.buffs.length }));
  if (markBits.length) {
    const marks = document.createElement('span');
    marks.className = 'chip-marks';
    marks.textContent = markBits.join('');
    chip.append(marks);
  }
  // §6.5 手牌 chip 角标：礼物 / 锻造 / 偷取 / buff 各一枚单色图标（优先级取第一条命中）
  const badgeIcon = c.gift
    ? 'i-gift'
    : c.forged
      ? 'i-forge'
      : c.stolen
        ? 'i-steal'
        : c.buffs?.length
          ? 'i-buff'
          : '';
  if (badgeIcon && !chip.querySelector('.chip-created-badge')) {
    const badge = document.createElement('span');
    badge.className = 'chip-created-badge';
    badge.append(icon(badgeIcon));
    chip.append(badge);
  }
  setTip(chip, tip);
  return chip;
}

/** 游戏画面顶部的对手手牌弧形标记：Firestone 扇形定位，按 ZONE_POSITION 逐张对应 */
export function renderHandMarks(): boolean {
  const strip = ui.handMarksStrip;
  if (!strip || !liveState()) return false;
  // chips 写进独立舞台，拖动手柄常驻不被重建
  const chipsHost = document.getElementById('hand-marks-chips') ?? strip;
  const s = liveState()!.settings;
  const hand = liveState()!.opp.hand ?? [];
  const show = handMarksShouldShow({
    soloPanel: !!ui.soloPanel,
    overlayEnabled: s.overlayEnabled,
    showOppHandMarks: s.showOppHandMarks,
    inGame: liveState()!.game.inGame,
    handLen: hand.length,
  });
  strip.classList.toggle('hidden', !show);
  strip.classList.add('hand-marks-arc');
  if (!show) {
    if (chipsHost.childElementCount) chipsHost.innerHTML = '';
    lastFp.hand = '';
    return false;
  }
  const deckKeys = remainingDeckLinkKeys(liveState()!.deck?.cards);
  const fp = contentFp(
    handMarksFpSlice({
      lang: liveState()!.lang,
      hand,
      inGame: liveState()!.game.inGame,
      overlayEnabled: s.overlayEnabled,
      showOppHandMarks: s.showOppHandMarks,
      deckLinkKeys: deckKeys,
    }),
  );
  const skipped = fp === lastFp.hand;
  if (!skipped) {
    chipsHost.innerHTML = '';
    const n = hand.length;
    hand.forEach((c, i) => {
      const chip = buildHandChip(c, deckKeys, { arc: true });
      const { leftVh, topVh } = handArcOffsetVh(n, i);
      chip.style.left = `calc(50% + ${leftVh}vh)`;
      chip.style.top = `${topVh}vh`;
      // 中间牌叠在上层，贴近 Firestone 手牌扇形遮挡关系
      chip.style.zIndex = String(1 + Math.min(i, n - 1 - i));
      chipsHost.append(chip);
    });
    const handle = document.getElementById('hand-marks-handle');
    if (handle) {
      const label = tOr('overlay.dragHandle', 'Drag hand-arc hints');
      setTip(handle, label);
      handle.setAttribute('aria-label', label);
    }
    lastFp.hand = fp;
  }
  // Firestone widget：宽=游戏高、高=0.1×高、水平居中（单源：shared/overlay.handMarksArcSize）
  const arc = handMarksArcSize(innerWidth, innerHeight);
  strip.style.width = `${arc.width}px`;
  strip.style.height = `${arc.height}px`;
  ui.positionPanel(strip, s.overlayPosHandMarks ?? { x: -1, y: -1 }, arc.defaultX, arc.defaultY);
  // 缩放只作用到圆球自身（CSS 变量 --arc-scale），舞台保持 1:1（P2-23）。
  // 整条 scale + .panel 的 transform-origin:top left 会把弧心从 defaultX + w/2
  // 推到 defaultX + scale·w/2（1920×1080、scale 1.3 时右移 162px），与游戏手牌扇形脱开。
  strip.style.transform = '';
  strip.style.setProperty('--arc-scale', String(s.overlayScale));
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

  // 联动键整帧算一次（此前每张 chip 重算一次整副牌库键）；普通模式不建手牌 chip，省掉
  const normal = liveState()!.settings.uiMode !== 'expert';
  const deckKeys = s.showOppHand && !normal ? remainingDeckLinkKeys(liveState()!.deck?.cards) : [];
  const fp = contentFp(oppContentSlice(deckKeys));
  if (fp === lastFp.opp) return false;

  ui.$('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? ui.tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : ''; // battleTagNick
  // §6.7 行 2 chip 化：职业 / 昵称 / 疑似套路（sample 形状通道）/ 历史交手
  const subChips: SubChip[] = [];
  if (klass) subChips.push({ text: klass, prio: 1 });
  if (name) subChips.push({ text: name, prio: 2 });
  const parts = [klass, name].filter(Boolean);
  if (opp.archetype) {
    const label = fmtOr('overlay.archetypeCount', '{label} ({n})', {
      label: fmt('overlay.archetype', { name: opp.archetype.name }),
      n: opp.archetype.matchedCount,
    });
    parts.push(label);
    // 推算结果是「样本 / 不确定」语义：sample chip（CSS 已给 .sub-chip.sample）
    subChips.push({ text: label, prio: 4, cls: 'sample' });
  }
  if (opp.history) {
    const rematch = fmt('overlay.rematch', { w: opp.history.wins, l: opp.history.losses });
    parts.push(fmtOr('overlay.rematchBadge', '{text}', { text: rematch }));
    subChips.push({ text: rematch, prio: 3 });
  }
  const oppSub = ui.$('#opp-sub');
  const subText = parts.join(' · ');
  renderSubChips(oppSub, subChips);
  ui.oppPanel.dataset.klass = opp.klass ?? '';
  // 行 1 职业点：对手侧 2px 环空心圆（CSS .klass-dot.opp）
  const dot = ui.oppPanel.querySelector<HTMLElement>('.klass-dot');
  if (dot) {
    dot.dataset.klass = opp.klass ?? '';
    setTip(dot, klass);
  }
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
  setTip(oppSub, subTitle);

  const body = ui.$('#opp-body');
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）；withTileLoader 的 try/finally 保证出口恢复（O-11）
  oppTiles.reset();
  withTileLoader(oppTiles, () => buildOppBody(body, s, opp, deckKeys));
  restoreScrollTop(body, prevScroll);
  lastFp.opp = fp;
  return true;
}

function buildOppBody(
  body: HTMLElement,
  s: AppSettings,
  opp: OppVM,
  deckKeys: readonly string[],
): void {
  // 普通模式只回答「对手打出过什么」：奥秘候选 / 对手手牌推测 / 关键牌都不进面板
  // （前两者搬去贴屏浮窗与手牌弧形条）。早退放在渲染处，shared 的可见性纯函数不动。
  const normal = s.uiMode !== 'expert';
  // §6.4 对手面板顺序：告警 → 奥秘 → 手牌 chips → 已使用 → 牌库推算 → 衍生 / 召唤 → 墓地
  const alerts: AlertItem[] = [];
  if (s.showSecrets && !normal) {
    const sec = ui.secretSection();
    if (sec) {
      setOrder(sec, OPP_ORDER.secrets);
      body.append(sec);
    }
  }

  if (s.showEffects) {
    const gcOpp = normal ? null : ui.gameChangersSection('opp');
    if (gcOpp) {
      setOrder(gcOpp, OPP_ORDER.keyCards);
      body.append(gcOpp);
    }
    const fxOpp = ui.effectsSection('opp');
    if (fxOpp) {
      setOrder(fxOpp, OPP_ORDER.board);
      body.append(fxOpp);
    }
  }
  if (s.showPlayOrder) {
    const po = ui.playOrderSection('opp');
    if (po) {
      setOrder(po, OPP_ORDER.playOrder);
      body.append(po);
    }
  }

  // 对手手牌 chips（在「已使用的牌」之前）
  const hand = opp.hand ?? [];
  if (!normal && oppHandSectionVisible(s.showOppHand, hand.length, opp.mulliganCount)) {
    const head = document.createElement('div');
    head.className = 'sep hand-head';
    const title = document.createElement('span');
    title.className = 'sep-label';
    title.textContent = fmt('overlay.oppHand', { n: hand.length });
    head.append(title);
    setTip(head, t('overlay.oppHandLegend'));
    // 生成/衍生牌计数徽章（含带创建者标记的抽到复制）
    const createdN = oppCreatedHandCount(hand);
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
    setOrder(head, OPP_ORDER.hand);
    body.append(head);

    if (hand.length > 0) {
      const chips = document.createElement('div');
      chips.className = 'hand-chips';
      for (const c of hand) chips.append(buildHandChip(c, deckKeys));
      setOrder(chips, OPP_ORDER.hand);
      body.append(chips);
    }
  }

  if (oppDeckGuessVisible(s.showOppDeckGuess, opp.deckImported, (opp.guess?.length ?? 0) > 0)) {
    const guessBlock: HTMLElement[] = [];
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppDeckGuess');
    if (opp.archetype?.confidence != null) {
      setTipKv(sep, [
        [
          t('overlay.oppDeckGuess'),
          fmt('overlay.archetypeConfidence', {
            n: Math.round(opp.archetype.confidence * 100),
          }),
        ],
      ]);
    }
    if (opp.deckImported && !opp.deckModelReliable) {
      setTip(sep, t('overlay.oppDrawChanceUnreliable'));
    }
    guessBlock.push(sep);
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
        guessBlock.push(row);
        body.append(row);
      }
    }
    // 不可靠推算不再在列表里占一行 .placeholder：合并进 header 下的告警行（§6.4）
    if (opp.deckImported && !opp.deckModelReliable) {
      alerts.push({ state: 'unknown', text: t('overlay.oppDrawChanceUnreliable') });
    }
    if (opp.deckImported) {
      const holdOf = (c: CardVM) => (opp.holdModelReliable ? c.holdChance : undefined);
      const alive = opp.deck.filter((c) => c.remaining > 0);
      const inHand = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) === 100);
      const gone = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) !== 100);
      for (const c of [...alive, ...inHand, ...gone]) {
        const drawChance = oppDeckDrawPct(c.remaining, opp.deckCount, opp.deckModelReliable);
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
        const row = ui.mkRow({
          cost: c.cost,
          name: c.name,
          right: opp.deckModelReliable
            ? timesCountLabel(c.remaining)
            : c.remaining > 0
              ? `≤${c.remaining}`
              : '',
          cardId: c.cardId,
          rarity: c.rarity,
          depleted: opp.deckModelReliable && c.remaining === 0 && holdChance !== 100,
          pct,
          pctTitle,
        });
        // 「≤N」不确定上界：CSS .cnt.upper 用 text-2，不用 warn 字（§6.3）
        if (!opp.deckModelReliable && c.remaining > 0) {
          row.querySelector('.cnt')?.classList.add('upper');
        }
        guessBlock.push(row);
        body.append(row);
      }
    }
    orderAll(guessBlock, OPP_ORDER.guess);
  }

  if (opp.played.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.played') + ' —';
    setOrder(ph, OPP_ORDER.played);
    body.append(ph);
  } else {
    const sep = document.createElement('div');
    // A 级主列表标题（§6.4「已使用的牌」用 .sep.primary）
    sep.className = 'sep primary';
    sep.textContent = t('overlay.played');
    setOrder(sep, OPP_ORDER.played);
    body.append(sep);
    for (const c of opp.played) {
      const row = ui.mkRow({
        cost: c.cost,
        name: c.name,
        right: timesCountLabel(c.count),
        cardId: c.cardId,
        premium: c.premium,
      });
      setOrder(row, OPP_ORDER.played);
      body.append(row);
    }
  }
  // 衍生/召唤进场的牌（非从手牌打出）：token、复活、从牌库拉出
  if (opp.summoned.length) {
    const summonedBlock: HTMLElement[] = [];
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppSummoned');
    summonedBlock.push(sep);
    body.append(sep);
    for (const c of opp.summoned) {
      const marks = (c.markers ?? []).map((m) => t(MARKER_I18N[m])).join('');
      const right = [c.gift ? t('overlay.gift') : '', marks, timesCountLabel(c.count)]
        .filter(Boolean)
        .join(' ');
      const row = ui.mkRow({ cost: c.cost, name: c.name, right, cardId: c.cardId });
      if (c.possibleCards?.length) {
        row.dataset.possiblePool = '1';
        row.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
        row.dataset.possibleJson = JSON.stringify(c.possibleCards);
      }
      if (c.gift) {
        row.classList.add('gift');
        // §6.5 marks 槽：礼物图标（不再靠边框区分）
        addMarks(row, ['i-gift']);
      }
      const bits = [
        c.creatorName ? fmt('overlay.createdBy', { name: c.creatorName }) : '',
        marks,
      ].filter(Boolean);
      if (bits.length) setTip(row, bits.join(' · '));
      summonedBlock.push(row);
      body.append(row);
    }
    orderAll(summonedBlock, OPP_ORDER.summoned);
  }
  if (s.showGrave) {
    const gOpp = ui.graveSection('opp');
    if (gOpp) {
      setOrder(gOpp, OPP_ORDER.grave);
      body.append(gOpp);
    }
  }
  if (!renderAlertLine(document.getElementById('opp-alert'), alerts, setTip)) {
    fallbackAlertPlaceholders(body, alerts, OPP_ORDER.placeholder);
  }
  const foot = ui.$('#opp-footer');
  foot.replaceChildren();
  // §6.7 底栏顺序保留（手牌左、牌库右）
  foot.append(footPill('i-hand', `${t('overlay.hand')} ${opp.handSize}`, 'hand'));
  foot.append(footPill('i-deck', `${t('overlay.deck')} ${opp.deckCount}`, 'deck'));
}
