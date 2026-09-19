/**
 * 对手面板与手牌标记：内容指纹切片、手牌 chip（面板列表 / 顶部弧形标记条共用）、对手牌库推断行。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, fmtOr } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader } from '../shared/dom.js';
import { withTileLoader } from '../shared/tileLoader.js';
import { lookupArchetypeStat } from '../overlayMath.js';
import {
  gravePanelVisible,
  oppDeckGuessVisible,
  timesCountLabel,
  oppPanelFpSlice,
} from '../../../shared/overlay.js';
import { MARKER_I18N } from '../../../shared/cardMarkers.js';
import { ui, lastFp } from './state.js';
import { setTip, setTipKv } from '../ui/tip.js';
import {
  addMarks,
  fallbackAlertPlaceholders,
  footPill,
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
function oppContentSlice(): unknown {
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
      inGame: s.game.inGame,
      gameType: s.game.gameType,
      secrets: s.secrets ?? null,
      secretsKnown: s.secrets?.known ?? null,
      preview: st.overlayPreview,
      effects: s.effects?.opp ?? null,
      board: s.board?.opp ?? null,
      grave: s.grave?.opp ?? null,
      // 奥秘助手与手牌推测普通模式不出：指纹按「开关关闭」计，口径与渲染处早退一致
      // （settings 本身不改，只是喂给纯函数的那份副本——纯函数签名有测试锁，不动）
      settings: {
        ...st,
        showGrave: gravePanelVisible(s.settings.uiMode, st.showGrave),
        ...(normal ? { showSecrets: false } : {}),
      },
      graveCollapsed: ui.graveOppCollapsed,
      overlayFold: ui.overlayFold,
      archStat: archStat ?? null,
      cloudConstructed: s.cloud?.constructed ?? null,
    }),
    // 显隐随模式翻转：不进指纹的话切模式后面板不重建
    normal,
  };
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
  withTileLoader(oppTiles, () => buildOppBody(body, s, opp));
  restoreScrollTop(body, prevScroll);
  lastFp.opp = fp;
  return true;
}

function buildOppBody(body: HTMLElement, s: AppSettings, opp: OppVM): void {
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
      alerts.push({ state: 'unknown', text: t('overlay.oppDeckGuessUnreliable') });
    }
    if (opp.deckImported) {
      // 抽牌 / 持有概率已整体移除：这里只回答「这副牌里还剩什么」，剩余为 0 的沉底压暗
      const alive = opp.deck.filter((c) => c.remaining > 0);
      const gone = opp.deck.filter((c) => c.remaining === 0);
      for (const c of [...alive, ...gone]) {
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
          depleted: opp.deckModelReliable && c.remaining === 0,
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
  if (gravePanelVisible(s.uiMode, s.showGrave)) {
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
