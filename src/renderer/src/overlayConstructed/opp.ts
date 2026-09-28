/**
 * 对手面板与手牌标记：内容指纹切片、手牌 chip（面板列表 / 顶部弧形标记条共用）、对手牌库推断行。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, fmtOr, fmtPlural } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader } from '../shared/dom.js';
import { withTileLoader } from '../shared/tileLoader.js';
import { cloudFormatLabel, cloudSliceLabel, lookupOppArchetypeStat } from '../overlayMath.js';
import {
  drawOddsFor,
  formatDrawPct,
  gravePanelVisible,
  oppDeckGuessVisible,
  oppHandAged,
  oppHandKnown,
  oppHandSource,
  oppHandTurnLabel,
  oppPanelHiddenForBg,
  i18nKeyOrRaw,
  ingestAlertKeys,
  OPP_HAND_PREPARED_ICON,
  OPP_HAND_SOURCE_I18N,
  timesCountLabel,
  oppPanelFpSlice,
} from '../../../shared/overlay.js';
import { MARKER_I18N } from '../../../shared/cardMarkers.js';
import type { RowMark } from '../shared/cardRow.js';
import { ui, lastFp } from './state.js';
import { appendSectionHost, renderSectionHost } from './sections.js';
import { buildDeckKnownSection } from './deckKnown.js';
import { setTip, setTipKv } from '../ui/tip.js';
import {
  addMarks,
  fallbackAlertPlaceholders,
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
 * Firestone 具名生成池（`OppHandCardVM.poolKey`）→ 池名文案。
 *
 * 键族是 `pool.<SPECIAL_HAND_POOLS 成员>`：这 13 条文案本来就在两份 locales 里、
 * 且刻意写得极短（「药剂」「跟班」），正是给行内标签用的，只是自 34e2bb7 删掉手牌
 * chip 之后没有任何读者。弹层那族 `pop.pool_*` 是生成池浏览器的**属性**分支标签
 * （野兽 / 法术 / 2 攻…），语义不同，不混用。
 * 表里没有这个池时退回原始键名：显示 `CREWMATES` 也比一片空白说得出更多。
 */
export function poolKeyLabel(poolKey: string): string {
  const key = `pool.${poolKey}`;
  return i18nKeyOrRaw(t(key), key, poolKey);
}

/**
 * 对手面板指纹切片：切片本体是 shared 纯函数（表驱动测试锁字段）。
 * 手牌 chip 的 linked 高亮读我方剩余牌库联动键，键列表必须进指纹（O-06）。
 */
function oppStructureSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  const normal = s.settings.uiMode !== 'expert';
  const opp = s.opp;
  const archStat = lookupOppArchetypeStat(opp.archetype, s.cloud?.archetypes);

  return {
    ...oppPanelFpSlice({
      lang: s.lang,
      solo: ui.soloPanel,
      // 结构指纹只回答「有哪几行、什么顺序」：逐行的计数、底栏的手牌 / 牌库数
      // 全部投影掉，交给 oppValueSlice + patchOppPanelValues 原位更新。
      // 此前它们都在这一份指纹里，于是对手每抽一张牌整个面板就重建一次（docs/12 §4.4）。
      opp: {
        ...opp,
        handSize: 0,
        deckCount: 0,
        played: opp.played.map((c) => [c.cardId, c.cost, c.name, c.premium ?? 0]),
        // 导入卡组的列表按「还有剩余 / 已抽光」分两段排：跨过 0 才是结构变化，
        // 计数本身不是。所以这里只收布尔，不收 remaining。
        deck: opp.deck.map((c) => [c.cardId, c.cost, c.name, c.rarity ?? '', c.remaining > 0]),
      },
      inGame: s.game.inGame,
      gameType: s.game.gameType,
      secrets: s.secrets ?? null,
      secretsKnown: s.secrets?.known ?? null,
      preview: st.overlayPreview,
      // 持续物与墓地走常驻宿主与各自的指纹（sections.ts），内容不进本指纹
      effects: null,
      board: s.board?.opp ?? null,
      grave: null,
      // 奥秘助手与手牌推测普通模式不出：指纹按「开关关闭」计，口径与渲染处早退一致
      // （settings 本身不改，只是喂给纯函数的那份副本——纯函数签名有测试锁，不动）
      settings: {
        ...st,
        showGrave: gravePanelVisible(s.settings.uiMode, st.showGrave),
        ...(normal ? { showSecrets: false } : {}),
      },
      graveCollapsed: false,
      overlayFold: ui.overlayFold,
      archStat: archStat ?? null,
      cloudConstructed: s.cloud?.constructed ?? null,
    }),
    // 显隐随模式翻转：不进指纹的话切模式后面板不重建
    normal,
    // 对手面板要带的整局告警行（独立对手窗 IR-F-07 / 卡组面板被热键收起 IR-F-07-r1）：
    // 告警翻转是结构性的，只改它（或只翻了热键收起态）也要重建
    ingest: oppIngestAlertKeys().join(','),
  };
}

/**
 * 对手面板要带的「整局视图可能不可信」告警（口径单源 shared/overlay.ingestAlertKeys）。
 * 这几条的常驻出口是卡组面板告警行（战棋局在战棋面板），对手面板只在卡组面板**看不见**时接手：
 *   · 独立对手窗：双屏时卡组面板在另一扇窗，对手窗单独一扇，要自己带（IR-F-07）；
 *   · 全屏层卡组面板被「显隐：卡组面板」热键收起：整局告警此前无出口（IR-F-07-r1）。
 * 卡组面板可见时不重复（全屏层战棋局里对手面板本身隐藏，告警在战棋面板）。
 */
function oppIngestAlerts(): { state: 'err' | 'warn'; key: string }[] {
  const deckHidden = !ui.soloPanel && !!ui.deckPanelHotkeyHidden?.();
  if (ui.soloPanel !== 'opp' && !deckHidden) return [];
  const s = liveState()!;
  return ingestAlertKeys({
    inGame: s.game.inGame,
    localUnresolved: s.game.localUnresolved,
    pendingOverflow: s.game.pendingOverflow,
    logIngestError: s.hs?.logIngestError,
  });
}

function oppIngestAlertKeys(): string[] {
  return oppIngestAlerts().map((a) => a.key);
}

/**
 * 对手面板数值切片：行集合与顺序由结构指纹锁定，这里只收「同一批行里会变的数」。
 * 与我方面板 deck.ts 的 deckValueSlice 同一套做法。
 */
function oppValueSlice(): unknown {
  const s = liveState()!;
  const opp = s.opp;
  return {
    handSize: opp.handSize,
    deckCount: opp.deckCount,
    played: opp.played.map((c) => c.count),
    imported: opp.deckImported ? opp.deck.map((c) => c.remaining) : null,
    reliable: opp.deckModelReliable,
    odds: !!s.settings.overlayDrawOdds,
  };
}

/** 对手面板上次数值指纹 */
let lastOppValueFp = '';

export function renderOppPanel(): boolean {
  if (!liveState()) return false;
  const s = liveState()!.settings;
  const opp = liveState()!.opp;
  // 独立对手窗口始终显示本面板；全屏模式仍尊重 showOpponentPanel
  //
  // NEW-overlay-04（P4，纵深防御，随 WASM 一并处理，暂不改）：这一分支不看 `liveState()!.bg`——
  // 与下面的 `oppPanelHiddenForBg` 唯一相反，宿主在战棋 / Duo 局会把独立对手窗整窗收起
  // （crates/hm-app/src/policy.rs `panel-opp` 只在 `!battlegrounds` 时显示），当前不构成用户可见
  // 缺陷（详见 `oppPanelHiddenForBg` 的文档注释）。但这一道防线只在宿主：万一宿主显隐时序出现
  // 竞态（窗口还没来得及收起），本面板此刻构筑口径的 `opp.handSize` 取的其实是
  // `tracker::resolve_opp_pid` 的战棋座位手牌数（`crates/hm-core/src/tracker/mod.rs`），会显示
  // 一个看起来正常、实则文不对题的数字。不在本波改是因为“战棋局是否也要让独立窗整体收起 / 只清空
  // 构筑字段”是产品取舍，不该在这里顺手定；真要修，最小改法是在这个分支也调一次
  // `oppPanelHiddenForBg(!!liveState()!.bg, true)`（函数签名已经留了 `soloPanel` 形参）。
  if (ui.soloPanel === 'opp') {
    ui.oppPanel.classList.remove('hidden');
  } else if (ui.soloPanel) {
    return false;
  } else if (oppPanelHiddenForBg(!!liveState()!.bg, false)) {
    // 战棋对局（IR-F-20）：与卡组面板同口径隐藏，不更新指纹——回到构筑局若 VM 未变可直接复用 DOM
    ui.oppPanel.classList.add('hidden');
    return false;
  } else {
    ui.oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
    if (!s.showOpponentPanel) return false;
  }

  // 墓地 / 持续物走常驻宿主与自己的指纹，必须在结构早退之前跑
  renderSectionHost('grave', 'opp');
  renderSectionHost('effects', 'opp');

  const fp = contentFp(oppStructureSlice());
  const valueFp = contentFp(oppValueSlice());
  if (fp === lastFp.opp) {
    if (valueFp === lastOppValueFp) return false;
    // 结构未变、只是计数变（对手抽一张牌 / 打出一张牌）：原位 patch，不整面板重建
    if (patchOppPanelValues(opp)) {
      lastOppValueFp = valueFp;
      return false;
    }
  }

  ui.$('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? ui.tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : ''; // battleTagNick
  // §6.7 行 2 chip 化：职业 / 昵称 / 疑似套路（sample 形状通道）/ 历史交手。
  // 放不下时先删推断类（疑似套路 → 历史交手），职业 / 昵称是对局事实，留到最后（D2-04：
  // 旧优先级正好反过来，窄宽下头部只剩一句「疑似：…」，职业昵称全没了）
  const subChips: SubChip[] = [];
  if (klass) subChips.push({ text: klass, prio: 4 });
  if (name) subChips.push({ text: name, prio: 3 });
  const parts = [klass, name].filter(Boolean);
  const ambiguous = !!opp.archetype?.ambiguous;
  if (opp.archetype) {
    // ambiguous = 与次名原型的分差很小：首名只是「排在前面」，不是「就是它」。
    // 文案自己把这层不确定说出来，不让一个并列第一的猜测冒充结论。
    const label = fmtOr('overlay.archetypeCount', '{label} ({n})', {
      label: ambiguous
        ? fmt('overlay.archetypeAmbiguous', { name: opp.archetype.name })
        : fmt('overlay.archetype', { name: opp.archetype.name }),
      n: opp.archetype.matchedCount,
    });
    parts.push(label);
    // 推算结果是「样本 / 不确定」语义：sample chip（CSS 已给 .sub-chip.sample）
    subChips.push({ text: label, prio: 1, cls: 'sample' });
  }
  if (opp.history) {
    const wl = { w: opp.history.wins, l: opp.history.losses };
    // 完整句进 tooltip；chip 里是 i-sword 图标 + 短版战绩（UI-16：原先拿 ⚔ 字符当图标，
    // 英文「vs you 3W-2L」在 280px 面板的副标题里放不下）
    parts.push(fmt('overlay.rematch', wl));
    subChips.push({ text: fmt('overlay.rematchShort', wl), prio: 2, icon: 'i-sword' });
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
  // 云端原型环境胜率有数据时追加一行（按宿主给的云端键查，IR-G3-01；旧宿主没给键才按名字回退）
  let subTitle = subText;
  if (ambiguous) {
    subTitle = subTitle
      ? `${subTitle}\n${t('overlay.archetypeAmbiguousTip')}`
      : t('overlay.archetypeAmbiguousTip');
  }
  const archetypes = liveState()?.cloud?.archetypes;
  if (opp.archetype && archetypes) {
    const stat = lookupOppArchetypeStat(opp.archetype, archetypes);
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
          format: cloudFormatLabel(source.format),
          rank: cloudSliceLabel(source.rank),
          time: cloudSliceLabel(source.time),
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
  lastOppValueFp = valueFp;
  return true;
}

/**
 * 数值指纹变化时的原位 patch：行集合与顺序由结构指纹保证不变，
 * 只回写「已使用」的 ×N、导入卡组的 ×N / 概率 / 压暗，以及对手手牌分区的「已知 M / N」。
 * DOM 与 VM 对不上（防御性兜底）时返回 false，调用方落回整面板重建。
 */
function patchOppPanelValues(opp: OppVM): boolean {
  const body = ui.$('#opp-body');
  const handHead = body.querySelector<HTMLElement>('.sep[data-opp-hand-head]');
  if (handHead) syncOppHandCount(handHead, opp);
  const playedRows = body.querySelectorAll<HTMLElement>('.row[data-opp-played]');
  if (playedRows.length !== opp.played.length) return false;
  for (let i = 0; i < opp.played.length; i++) {
    const c = opp.played[i]!;
    const row = playedRows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const cnt = row.querySelector<HTMLElement>('.cnt');
    if (!cnt) return false;
    cnt.textContent = timesCountLabel(c.count);
  }

  const deckRows = body.querySelectorAll<HTMLElement>('.row[data-opp-deck]');
  if (opp.deckImported) {
    // 整建路径的排法：还有剩余的在前、抽光的沉底。结构指纹收了 `remaining > 0`，
    // 所以到这里顺序必然没变，重算一次用于按下标核对。
    const ordered = [
      ...opp.deck.filter((c) => c.remaining > 0),
      ...opp.deck.filter((c) => c.remaining === 0),
    ];
    if (deckRows.length !== ordered.length) return false;
    const oddsOn = !!liveState()!.settings.overlayDrawOdds && opp.deckModelReliable;
    for (let i = 0; i < ordered.length; i++) {
      const c = ordered[i]!;
      const row = deckRows[i]!;
      if (row.dataset.cardId !== c.cardId) return false;
      const cnt = row.querySelector<HTMLElement>('.cnt');
      if (!cnt) return false;
      cnt.textContent = opp.deckModelReliable
        ? timesCountLabel(c.remaining)
        : c.remaining > 0
          ? `≤${c.remaining}`
          : '';
      const pctEl = row.querySelector<HTMLElement>('.pct');
      // 概率列的有无是结构性的；两边对不上说明跨过了一次结构变化，交回整建
      if (oddsOn !== (pctEl !== null)) return false;
      if (pctEl) {
        const odds = drawOddsFor(c.remaining, opp.deckCount);
        pctEl.textContent = odds ? formatDrawPct(odds.next) : '';
        setTip(
          pctEl,
          odds
            ? [
                `${t('overlay.drawNext')} ${formatDrawPct(odds.next)}`,
                ...odds.within.map(
                  (w) => `${fmt('overlay.drawWithin', { n: w.draws })} ${formatDrawPct(w.chance)}`,
                ),
              ].join('\n')
            : '',
        );
      }
      row.classList.toggle('depleted', opp.deckModelReliable && c.remaining === 0);
    }
  } else if (deckRows.length) {
    return false;
  }

  renderOppFooter();
  return true;
}

/**
 * 对手面板底栏（整建与原位 patch 共用，保证两条路径一致）。
 *
 * 手牌 / 牌库数只留头部胶囊一处（IR2-F-19）：此前头部胶囊「手牌 9」、分区计数「对手手牌 ×9」、
 * 底栏「手牌 9」三处写同一个数，280px 面板的纵向空间又最紧。底栏现在没有头部没有的量，
 * 清空后由 `.panel-footer:empty` 收起，把 26px 还给列表。
 */
function renderOppFooter(): void {
  ui.$('#opp-footer').replaceChildren();
}

/**
 * 对手手牌分区的计数（IR2-F-19）：手牌总数只在头部胶囊写一次（「手牌 9」），这里只在逐张列表
 * 漏了牌时直说「已知 M / N」——此前一致时也写「×9」，与头部、底栏凑成同一个数三处。
 * 计数以 `handSize`（对手实际手牌数）为准：逐张列表可能漏掉未跟踪的牌（重连、日志缺口）。
 */
function oppHandCountText(opp: OppVM): string | null {
  const known = (opp.hand ?? []).length;
  const total = Math.max(opp.handSize, known);
  return known < total ? fmt('overlay.oppHandKnownOf', { m: known, n: total }) : null;
}

/** 分区标题上的计数胶囊按 {@link oppHandCountText} 增删改（整建与原位 patch 共用） */
function syncOppHandCount(sep: HTMLElement, opp: OppVM): void {
  const text = oppHandCountText(opp);
  let count = sep.querySelector<HTMLElement>('.sep-count');
  if (!text) {
    count?.remove();
    return;
  }
  if (!count) {
    count = document.createElement('span');
    count.className = 'sep-count';
    const label = sep.querySelector('.sep-label');
    if (label) label.after(count);
    else sep.prepend(count);
  }
  count.textContent = text;
}

/**
 * 对手手牌逐张（docs/12 §4.2：`OppHandCardVM` 一直建得好好的，只是 34e2bb7 把出口删了）。
 *
 * 为什么是行式而不是复原那条弧形条：弧形条贴在游戏画面上、按屏幕宽定位，30px 圆球里
 * 只放得下一个回合数字；对手手牌真正有用的四件事（入手回合 / 来源 / 已知身份 / 久持）
 * 在 280px 的面板行里一次就能读完，且卡图、悬停弹层、marks 槽全是现成的。
 *
 * 一行读法：宝石 = 费用（身份未知时是 `?`），卡名 = 真名或「身份未知」，
 * marks = 来源 / 锻造 / 礼物 / 增益 / 久持沙漏，右端胶囊 = 入手回合（起手牌写「起手」）。
 */
function buildOppHandSection(body: HTMLElement, opp: OppVM): void {
  const hand = opp.hand ?? [];
  if (!hand.length) return;
  const block: HTMLElement[] = [];
  const sep = document.createElement('div');
  sep.className = 'sep';
  sep.dataset.oppHandHead = '1';
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = t('overlay.oppHand');
  sep.append(label);
  syncOppHandCount(sep, opp);
  // 调度换了几张：只在真换过牌时出，0 张不占位
  if (opp.mulliganCount > 0) {
    const mull = document.createElement('span');
    mull.className = 'sample-tag';
    mull.textContent = fmt('overlay.oppHandMulligan', { n: opp.mulliganCount });
    sep.append(mull);
  }
  setTipKv(sep, [[t('overlay.oppHand'), t('overlay.oppHandTip')]]);
  block.push(sep);
  body.append(sep);

  for (const c of hand) {
    const source = oppHandSource(c);
    const known = oppHandKnown(c);
    const aged = oppHandAged(c.turnsInHand);
    const marks: RowMark[] = [];
    // 来源只给「非常规」两种上图标：起手 / 抽到是默认路径，右端胶囊已经说清楚了
    if (source === 'created') marks.push({ id: 'i-sparkle', label: t('legend.mark.created') });
    if (source === 'stolen') marks.push({ id: 'i-steal', label: t('legend.mark.stolen') });
    if (c.forged) marks.push({ id: 'i-forge', label: t('legend.mark.forged') });
    // 对手做过「预备」（B2-20）：下回合这张牌减费；图标与标记层 / 图例同源（IR-F-16）
    if (c.prepared) marks.push({ id: OPP_HAND_PREPARED_ICON, label: t('legend.mark.prepared') });
    if (c.gift) marks.push({ id: 'i-gift', label: t('legend.mark.gift') });
    if (c.buffs?.length) {
      marks.push({ id: 'i-buff', label: fmt('overlay.handBuffs', { n: c.buffs.length }) });
    }
    if (aged)
      marks.push({
        id: 'i-hourglass',
        label: fmtPlural('overlay.oppHandAged', c.turnsInHand ?? 0),
      });
    const turn = oppHandTurnLabel(c);
    const row = ui.mkRow({
      cost: known ? (c.cost ?? 0) : 0,
      name: known ? c.name! : t('overlay.oppHandUnknown'),
      right:
        turn.kind === 'start' ? t('overlay.oppHandStart') : fmt('overlay.turn', { n: turn.round }),
      cardId: known ? c.cardId : undefined,
      marks,
    });
    if (known) {
      // 通道 ①：身份已知 = 左缘 2px accent（`.row.known`），一眼把「确定的牌」挑出来
      row.classList.add('known');
    } else {
      // 未知身份：宝石改成 `?` 的 unknown 档（与 ui.unknownRow 同口径），不硬写一个 0 费
      row.classList.add('unknown');
      const gem = row.querySelector<HTMLElement>('.gem');
      if (gem) {
        gem.className = 'gem r-unknown';
        gem.textContent = '?';
      }
    }
    if (aged) row.classList.add('age-old');
    // 手牌行标记：测试与将来的原位 patch 都按它定位（区别于已使用 / 推算 / 墓地行）
    row.dataset.oppHand = '1';
    // 生成牌的候选池：与衍生 / 召唤行同口径，交给 #card-pop 展开
    if (c.possibleCards?.length) {
      row.dataset.possiblePool = '1';
      row.dataset.possibleIds = c.possibleCards.map((pc) => pc.cardId).join(',');
      row.dataset.possibleJson = JSON.stringify(c.possibleCards);
    }
    // 具名生成池（调制品 / 动物伙伴 / 爪牙…）：身份未知，但「出自哪个池」本身就是信息。
    // 键族 `pop.pool_<key>` 与弹层里那份池名同源；表里没有的池退回原始键名而不是空白。
    const poolName = c.poolKey ? poolKeyLabel(c.poolKey) : '';
    if (poolName) {
      const tag = document.createElement('span');
      tag.className = 'pool-tag';
      tag.textContent = poolName;
      const cntEl = row.querySelector('.cnt');
      if (cntEl) row.insertBefore(tag, cntEl);
      else row.append(tag);
    }
    const rows: [string, string][] = [
      [t('overlay.oppHandSource'), t(OPP_HAND_SOURCE_I18N[source])],
    ];
    if (turn.kind === 'turn') {
      rows.push([t('overlay.oppHandEntered'), fmt('overlay.turn', { n: turn.round })]);
    }
    // 久持写成「在手 · 已在手 N 回合」：键值表的值才是会被读出来的那一格，
    // 把整句塞进键位、值留空，屏幕阅读器与窄屏截断都只剩半句
    if (aged) {
      rows.push([t('overlay.oppHandHeld'), fmtPlural('overlay.oppHandAged', c.turnsInHand ?? 0)]);
    }
    if (poolName) rows.push([t('pop.possiblePool'), poolName]);
    if (c.prepared) rows.push([t('legend.mark.prepared'), t('overlay.oppHandPrepared')]);
    if (c.creatorName) {
      rows.push([t('legend.mark.created'), fmt('overlay.createdBy', { name: c.creatorName })]);
    }
    // 附魔（手牌上的 buff）：标记只说得出「有几个」，名字得在提示里给全
    if (c.buffs?.length) {
      rows.push([t('legend.mark.buffed'), c.buffs.map((b) => b.name).join(' · ')]);
    }
    const marker = (c.markers ?? []).map((m) => t(MARKER_I18N[m])).join(' ');
    if (marker) rows.push([t('overlay.oppHandMarkers'), marker]);
    setTipKv(row, rows);
    block.push(row);
    body.append(row);
  }
  orderAll(block, OPP_ORDER.hand);
}

/**
 * 对手传说组提示（WP-4D，F1-06 c）：对手打出了本机「传说 → 组卡」表里某组的牌时，列出同组还没见到的牌。
 *
 * 表是本机选秀时从三选一候选里读到的（覆盖率随使用增长），分节标题写明「本机学习」；
 * 对手未必带齐整组，所以行尾只写「未见」，不说「在手 / 在牌库」。宿主只在竞技场对局里给这一段。
 */
function buildArenaPackageSection(body: HTMLElement, opp: OppVM): void {
  const hints = opp.arenaPackageHints ?? [];
  if (!hints.length) return;
  const block: HTMLElement[] = [];
  const sep = document.createElement('div');
  sep.className = 'sep';
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = t('overlay.arenaPackageTitle');
  sep.append(label);
  setTipKv(sep, [[t('overlay.arenaPackageTitle'), t('overlay.arenaPackageTip')]]);
  block.push(sep);
  body.append(sep);
  for (const hint of hints) {
    const trigger = hint.played[0]?.name || hint.face.name || hint.face.cardId;
    const note = document.createElement('div');
    note.className = 'opp-package-note';
    note.textContent = fmt('overlay.arenaPackagePlayed', { name: trigger });
    block.push(note);
    body.append(note);
    for (const c of hint.rest) {
      const row = ui.mkRow({
        cost: c.cost,
        name: c.name || c.cardId,
        right: t('overlay.arenaPackageRest'),
        cardId: c.cardId,
        rarity: c.rarity,
      });
      // 传说组提示行标记：与已使用 / 推算 / 手牌行区分（数值 patch 不碰它）
      row.dataset.oppPackage = '1';
      setTipKv(row, [[t('overlay.arenaPackageTitle'), t('overlay.arenaPackageTip')]]);
      block.push(row);
      body.append(row);
    }
  }
  orderAll(block, OPP_ORDER.guess);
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

  // 对手手牌逐张：两档都出。对手侧除了「打过什么」就只剩这一处逐张信息，
  // 藏进专家档等于对普通档用户删掉半个对手面板。
  buildOppHandSection(body, opp);

  // 持续物与墓地走常驻宿主（sections.ts）：内容按自己的指纹更新，不连累整面板
  appendSectionHost(body, 'effects', 'opp', OPP_ORDER.board);
  if (s.showPlayOrder) {
    const po = ui.playOrderSection('opp');
    if (po) {
      setOrder(po, OPP_ORDER.playOrder);
      body.append(po);
    }
  }

  // 牌库已知（L3）：揭示 / 斗蛐蛐 / 复制 / 我方洗入 / 挖掘——这些是**确定**在对手牌库里的牌，
  // 与下面按原型推算的「牌库推测」是两件事，两档都出（它不是助手推断，是事实）。
  buildDeckKnownSection(body, opp.deckKnown ?? [], {
    titleKey: 'overlay.oppDeckKnown',
    order: OPP_ORDER.deckKnown,
    flag: 'opp',
  });

  if (oppDeckGuessVisible(s.showOppDeckGuess, opp.deckImported, (opp.guess?.length ?? 0) > 0)) {
    const guessBlock: HTMLElement[] = [];
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppDeckGuess');
    // WP-4A / F1-09：宿主给了逐张概率 = 这一段是**推测**（核心牌先验 + 本机历史出现频率），
    // 标题旁挂「推测」标签，不让百分比冒充确定结论
    const inferred = !opp.deckImported && !!opp.guess?.some((g) => g.prob != null);
    const sepTip: [string, string][] = [];
    if (opp.archetype?.confidence != null) {
      sepTip.push([
        t('overlay.oppDeckGuess'),
        fmt('overlay.archetypeConfidence', {
          n: Math.round(opp.archetype.confidence * 100),
        }),
      ]);
    }
    if (inferred) {
      const tag = document.createElement('span');
      tag.className = 'sample-tag guess-inferred';
      tag.textContent = t('overlay.guessInferred');
      sep.append(' ', tag);
      const games = opp.archetype?.historyGames ?? 0;
      sepTip.push([
        t('overlay.guessInferred'),
        games > 0 ? fmtPlural('overlay.guessBasis', games) : t('overlay.guessBasisCore'),
      ]);
    }
    if (sepTip.length) setTipKv(sep, sepTip);
    guessBlock.push(sep);
    body.append(sep);
    if (opp.guess?.length && !opp.deckImported) {
      for (const g of opp.guess) {
        const pct = inferred && !g.seen && g.prob != null ? formatDrawPct(g.prob) : '';
        const row = ui.mkRow({
          cost: g.cost,
          name: g.name,
          // 有概率时右端让给概率列；旧宿主（只给核心牌）照旧写已见 / 未见
          right: g.seen ? t('overlay.guessSeen') : inferred ? '' : t('overlay.guessUnseen'),
          cardId: g.cardId,
          depleted: g.seen,
          ...(inferred ? { pct } : {}),
          ...(pct ? { pctTitle: fmt('overlay.guessProbTip', { pct }) } : {}),
        });
        if (inferred) {
          const lines: string[] = [];
          if (g.core !== true) lines.push(t('overlay.guessLearned'));
          if (g.unplayable) {
            // DeckPredictor 的可打出性提示：按基础费用下回合打不出的淡化
            row.classList.add('guess-unplayable');
            lines.push(t('overlay.guessUnplayable'));
          }
          if (lines.length) setTip(row, lines.join('\n'));
        }
        guessBlock.push(row);
        body.append(row);
      }
    }
    // 不可靠推算不再在列表里占一行 .placeholder：合并进 header 下的告警行（§6.4）
    if (opp.deckImported && !opp.deckModelReliable) {
      alerts.push({ state: 'unknown', text: t('overlay.oppDeckGuessUnreliable') });
    }
    if (opp.deckImported) {
      // 剩余为 0 的沉底压暗。下一抽概率只在模型可信时给：deckModelReliable 的定义就是
      // 「Σremaining 恰好等于对手牌库张数、且无未结算的离库牌」——那正是超几何要的分母，
      // 不可信时分母本身是估的，标一个百分比等于拿不确定性冒充精度（docs/12 §4.2）。
      const alive = opp.deck.filter((c) => c.remaining > 0);
      const gone = opp.deck.filter((c) => c.remaining === 0);
      const oddsOn = !!s.overlayDrawOdds && opp.deckModelReliable;
      for (const c of [...alive, ...gone]) {
        const odds = oddsOn ? drawOddsFor(c.remaining, opp.deckCount) : null;
        const oddsLines = odds
          ? [
              `${t('overlay.drawNext')} ${formatDrawPct(odds.next)}`,
              ...odds.within.map(
                (w) => `${fmt('overlay.drawWithin', { n: w.draws })} ${formatDrawPct(w.chance)}`,
              ),
            ]
          : [];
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
          ...(oddsOn ? { pct: odds ? formatDrawPct(odds.next) : '' } : {}),
          ...(oddsLines.length ? { pctTitle: oddsLines.join('\n') } : {}),
        });
        // 「≤N」不确定上界：CSS .cnt.upper 用 text-2，不用 warn 字（§6.3）
        if (!opp.deckModelReliable && c.remaining > 0) {
          row.querySelector('.cnt')?.classList.add('upper');
        }
        // 导入卡组行标记：数值 patch 按它定位（区别于已使用 / 推算 / 手牌行）
        row.dataset.oppDeck = '1';
        guessBlock.push(row);
        body.append(row);
      }
    }
    orderAll(guessBlock, OPP_ORDER.guess);
  }

  // 传说组提示（WP-4D）：排在牌库推算之后、同一档（都是「推测」）；两档都出
  buildArenaPackageSection(body, opp);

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
      // 已使用行标记：数值 patch 按它定位
      row.dataset.oppPlayed = '1';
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
      // 用空格分隔：连写会把「嘲讽亡语」糊成一个词
      const marks = (c.markers ?? []).map((m) => t(MARKER_I18N[m])).join(' ');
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
  appendSectionHost(body, 'grave', 'opp', OPP_ORDER.grave);
  for (const a of oppIngestAlerts()) alerts.push({ state: a.state, text: t(a.key) });
  if (!renderAlertLine(document.getElementById('opp-alert'), alerts, setTip)) {
    fallbackAlertPlaceholders(body, alerts, OPP_ORDER.placeholder);
  }
  renderOppFooter();
}
