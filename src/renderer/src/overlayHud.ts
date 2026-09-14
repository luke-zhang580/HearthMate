/**
 * 悬浮层 HUD：奥秘/墓地/手牌/计数器/主播遮罩。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt, tOr, isArenaGameType } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import type { CardRowOpts } from './shared/cardRow.js';
import {
  metaOf,
  metaNum,
  metaSampleSuffix,
  metaSourceOf,
  turnTimerTone,
  turnProgressPct,
} from './overlayMath.js';
import { formatMmSs } from '../../shared/format.js';
import {
  BOARD_MARK_I18N,
  DEMO_SECRET_IDS,
  GRAVE_POOL_KEYS,
  abyssalAutoVisible,
  boardAtkHp,
  boardKeywordMarks,
  cardSpecificCounterAuto,
  ceaselessLabel,
  classPlayedAutoVisible,
  counterHostNeedsRefit,
  counterBadgeTitle,
  counterTurnSuffix,
  countersPatchPlan,
  cthunBodyStats,
  elementalStreakAuto,
  fatigueAutoVisible,
  fatigueNextDamage,
  gravePoolBadgeVisible,
  graveTotalCount,
  handCostDelta,
  heroPowerAutoVisible,
  manaCrystalLine,
  maskTilePixel,
  maskTileRatio,
  menagerieAutoVisible,
  mullKeepAdviceTrusted,
  mullKeepTone as mullKeepToneOf,
  mulliganSectionVisible,
  nagaGiantCost,
  nextJadeSize,
  overloadLabel,
  playOrderRight,
  playedThisTurnVisible,
  ratioPosState,
  secretPossibleCount,
  secretsUseDemo,
  sortSecretCandidates,
  synergyOnlyAuto,
  timesCountLabel,
  turnElapsedSec,
  weaponAtkDurability,
  thinkLineShouldShow,
  turnProgressScale,
  turnTickDelayMs,
  turnTimerShouldRun,
  TURN_BUDGET_SEC,
  type CounterBadgeItem,
  type TurnTimerTone,
} from '../../shared/overlay.js';
import { shouldShowCounter, counterSideAvailable } from '../../shared/counters.js';
import { setTip, setTipKv } from './ui/tip.js';
import {
  addMarks,
  chevronize,
  footPill,
  icon,
  shape,
  type ShapeTone,
} from './overlayConstructed/ui.js';
import { GC_REASON_ICON } from './overlayBoard.js';
import { cardIdLookupKeys } from '../../shared/cardId.js';
import {
  streamerMaskBgVisible,
  streamerMaskGameStartAction,
  streamerMaskMainVisible,
  streamerMaskTimerDelay,
  streamerMaskWithinWindow,
} from '../../shared/streamer.js';
import { isBattlegroundsType } from '../../shared/matches.js';
import type { OverlayRatioPos } from '../../shared/types.js';

export interface OverlayHudHost {
  soloPanel: string | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  api: OverlayApi;
  render(): void;
  scheduleRender(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  bindOverlayFold(head: HTMLElement, key: string): void;
  overlayFoldMark(key: string): string;
  overlayFold: Record<string, boolean>;
  tEnum(prefix: string, raw?: string): string;
  streamerMask: HTMLElement | null;
  streamerMaskBg: HTMLElement | null;
  positionMask?(el: HTMLElement, pos: OverlayRatioPos | undefined, def: OverlayRatioPos): void;
}

let ui: OverlayHudHost;
/** §6.2：生命低于此值时生命胶囊转 err 态并补 ▼ 形状 */
const HP_LOW_THRESHOLD = 15;
let graveMineCollapsed = true;
let graveOppCollapsed = true;
/** 回合秒表：对齐整秒边界的 setTimeout 链（O-16），局外不空跑 */
let turnElapsedTimer: ReturnType<typeof setTimeout> | null = null;
const STREAMER_MASK_DEF: OverlayRatioPos = { x: 0.72, y: 0.58 };
const STREAMER_MASK_BG_DEF: OverlayRatioPos = { x: 0.035, y: 0.12 };
let streamerMaskGameStart = 0;
let streamerMaskTimer: ReturnType<typeof setTimeout> | null = null;
let lastStreamerModeOn: boolean | null = null;
let lastStreamerFp = '';

export function initOverlayHud(h: OverlayHudHost): void {
  ui = h;
}

export function getGraveMineCollapsed(): boolean {
  return graveMineCollapsed;
}
export function getGraveOppCollapsed(): boolean {
  return graveOppCollapsed;
}

/** 墓地折叠态写入口（工具条「区块」弹层走既有本地 collapse 键，不写 show*） */
export function setGraveCollapsed(side: 'mine' | 'opp', collapsed: boolean): void {
  if (side === 'mine') graveMineCollapsed = collapsed;
  else graveOppCollapsed = collapsed;
}

/** 跟踪 inGame 与 streamerMode 的上升/下降沿，驱动「对局开始约 20 秒」窗口 */
export function noteStreamerGameFlow(inGame: boolean, streamerModeOn: boolean): void {
  const action = streamerMaskGameStartAction(
    inGame,
    streamerMaskGameStart > 0,
    streamerModeOn,
    lastStreamerModeOn,
  );
  if (action === 'set' || action === 'reset') {
    // reset：对局中途把 streamerMode 由关切开，即使已过 20 秒也立即可见可拖
    streamerMaskGameStart = Date.now();
  } else if (action === 'clear') {
    streamerMaskGameStart = 0;
    if (streamerMaskTimer) {
      clearTimeout(streamerMaskTimer);
      streamerMaskTimer = null;
    }
  }
  lastStreamerModeOn = streamerModeOn;
}

/** 本地 meta 查询（CORE_/VAN_ 归一化单源：shared/cardId，见 overlayMath.metaOf） */
type MetaCardVM = NonNullable<AppState['metaStats']>[string];

/** 奥秘助手区块（左键排除/恢复） */
/** 预览模式的奥秘演示数据（不在对局中且开了预览时展示，便于确认样式与位置） */
/** 演示奥秘 ID 单源：shared/overlay.DEMO_SECRET_IDS（不新造） */
export function demoSecrets(): SecretVM {
  const [mirror, barrier, runes] = DEMO_SECRET_IDS;
  return {
    count: 1,
    candidates: [
      { cardId: mirror, name: t('overlay.secretsDemoMirror'), cost: 3, possible: true },
      { cardId: barrier, name: t('overlay.secretsDemoBarrier'), cost: 3, possible: true },
      { cardId: runes, name: t('overlay.secretsDemoRunes'), cost: 3, possible: false },
    ],
  };
}

export function secretSection(): HTMLElement | null {
  if (!liveState()) return null;
  const preview = secretsUseDemo(
    liveState()!.game.inGame,
    !!liveState()!.settings.overlayPreview,
    !!liveState()!.secrets,
  );
  const sec = preview ? demoSecrets() : liveState()!.secrets;
  if (!sec) return null;
  const wrap = document.createElement('div');
  wrap.className = 'secret-block';
  const head = document.createElement('div');
  head.className = 'sep secret-head';
  // 竞技场未建模轮换池，助手用狂野全集——标题追加小注避免误导
  let secretsTitle = `${t('overlay.secrets')} ×${sec.count}`;
  if (preview) secretsTitle += ` ${t('overlay.secretsDemoNote')}`;
  else if (isArenaGameType(liveState()?.game.gameType)) {
    secretsTitle += ` ${t('overlay.secretsArenaNote')}`;
  }
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = `${ui.overlayFoldMark('secrets')} ${secretsTitle}`;
  head.append(label);
  const { possible: possibleN, total: totalN } = secretPossibleCount(sec.candidates);
  if (totalN > 0) {
    const cnt = document.createElement('span');
    // §6.8「可能 3/6」是样本 / 不确定语义：sample 胶囊 + ○ 形状通道
    cnt.className = 'sep-count pill sample';
    cnt.textContent = fmt('overlay.secretsPossible', { x: possibleN, y: totalN });
    cnt.append(shape('sample'));
    head.append(cnt);
  }
  setTip(head, t('overlay.secretHint'));
  chevronize(head, ui.overlayFold.secrets);
  ui.bindOverlayFold(head, 'secrets');
  wrap.append(head);
  if (ui.overlayFold.secrets) return wrap;
  for (const k of sec.known ?? []) {
    const row = ui.mkRow({ cost: k.cost, name: k.name, right: '', cardId: k.cardId });
    row.classList.add('secret-row', 'secret-known');
    // 通道①：左缘 2px ok 线（CSS）+ marks 槽的 i-ok-f，不再用 ✓ 字符拼名字
    addMarks(row, ['i-ok-f']);
    setTip(row, t('overlay.secretConfirmed'));
    wrap.append(row);
  }
  const ordered = sortSecretCandidates(sec.candidates);
  for (const c of ordered) {
    const row = ui.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId });
    row.classList.add('secret-row');
    if (!c.possible) row.classList.add('excluded');
    if (c.manual) row.classList.add('manual');
    if (c.manualOnly) row.classList.add('manual-only');
    const tips: string[] = [];
    // 触发提示 chip：会被哪些我方动作检验；条件型带 ?；仅手动带 ✋
    const trigs = document.createElement('span');
    trigs.className = 'secret-trigs';
    if (c.manualOnly) {
      const chip = document.createElement('span');
      chip.className = 'secret-trig manual';
      chip.append(icon('i-undo'));
      trigs.append(chip);
      tips.push(t('overlay.secretManualOnly'));
    } else {
      const names: string[] = [];
      for (const tr of c.triggers ?? []) {
        const chip = document.createElement('span');
        chip.className = 'secret-trig';
        const name = tOr(`secretTrig.${tr}`, tr);
        chip.textContent = name;
        names.push(name);
        trigs.append(chip);
      }
      if (names.length) tips.push(fmt('overlay.secretTrigHint', { list: names.join(' / ') }));
      if (c.conditional) {
        const chip = document.createElement('span');
        chip.className = 'secret-trig cond';
        // 「?」是数据语义形状：走 .shape.unknown（CSS ::after），不写字符
        chip.append(shape('unknown'));
        trigs.append(chip);
        tips.push(t('overlay.secretConditional'));
      }
    }
    if (trigs.childElementCount) {
      const cnt = row.querySelector('.cnt');
      if (cnt) row.insertBefore(trigs, cnt);
      else row.append(trigs);
    }
    if (!c.possible)
      tips.push(c.manual ? t('overlay.secretManualExcluded') : t('overlay.secretAutoExcluded'));
    tips.push(t('overlay.secretHint'));
    setTip(row, tips.join(' · '));
    ui.makeKeyboardClickable(row);
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      // 乐观更新：点击即本地切换排除态，state 回推后以服务端结果为准重建
      row.classList.toggle('excluded');
      ui.api.toggleSecret(c.cardId).catch(() => {
        // IPC 失败不会有 state 回推：回滚本地切换，避免显示与主进程排除态背离
        row.classList.toggle('excluded');
      });
    });
    wrap.append(row);
  }
  return wrap;
}

export function gameChangersSection(side: 'mine' | 'opp'): HTMLElement | null {
  // 普通模式：关键牌改由战场竖条（overlayBoard.renderKeyCards）就地呈现，不再占面板行；
  // 缺 state 时按普通处理（与全库 uiMode 判断同口径），宁可少显示也不要抢面板高度
  if (liveState()?.settings.uiMode !== 'expert') return null;
  const list = side === 'mine' ? liveState()?.gameChangers?.mine : liveState()?.gameChangers?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: string = side === 'mine' ? 'gcMine' : 'gcOpp';
  const wrap = document.createElement('div');
  wrap.className = 'effects-block game-changers-block';
  const head = document.createElement('div');
  head.className = 'sep effects-head';
  head.textContent = t('overlay.gameChangers');
  chevronize(head, ui.overlayFold[foldKey]);
  ui.bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (ui.overlayFold[foldKey]) return wrap;
  for (const e of list) {
    const row = ui.mkRow({
      cost: e.cost,
      name: e.name,
      right: t(`overlay.gameChanger.${e.reason}`),
      cardId: e.cardId,
    });
    // 五类原来只靠右侧一个文字标签区分：扫一眼全是同色同形的行，认哪类得逐个读字。
    // 形状是主通道（FINAL-SPEC §4.1），marks 槽补上与战场竖条同一张表的类图标。
    addMarks(row, [GC_REASON_ICON[e.reason]]);
    wrap.append(row);
  }
  return wrap;
}

/** 场上持续物：武器 / 任务进度 / 地标（紧凑小区块） */
export function effectsSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? liveState()?.effects?.mine : liveState()?.effects?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: string = side === 'mine' ? 'fxMine' : 'fxOpp';
  const wrap = document.createElement('div');
  wrap.className = 'effects-block';
  const head = document.createElement('div');
  head.className = 'sep effects-head';
  head.textContent = t('overlay.effects');
  chevronize(head, ui.overlayFold[foldKey]);
  ui.bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (ui.overlayFold[foldKey]) return wrap;
  for (const e of list) {
    const right =
      e.kind === 'quest'
        ? fmt('overlay.questProgress', { x: e.progress ?? 0, y: e.total ?? 0 })
        : e.kind === 'weapon'
          ? // 攻/剩余耐久口径单源：shared/overlay.weaponAtkDurability；只有耐久时用带单位的文案
            e.atk == null && e.durability != null
            ? fmt('overlay.weaponDurability', {
                n: weaponAtkDurability(undefined, e.durability, e.damage),
              })
            : weaponAtkDurability(e.atk, e.durability, e.damage)
          : e.kind === 'location'
            ? [
                e.uses != null ? fmt('overlay.locationUses', { n: e.uses }) : '',
                e.cooldown != null ? fmt('overlay.locationCooldown', { n: e.cooldown }) : '',
              ]
                .filter(Boolean)
                .join(' ')
            : '';
    wrap.append(ui.mkRow({ cost: e.cost, name: e.name, right, cardId: e.cardId }));
  }
  return wrap;
}

/** 场上随从入场序（亡语触发顺序近似） */
export function playOrderSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? liveState()?.board?.mine : liveState()?.board?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: string = side === 'mine' ? 'poMine' : 'poOpp';
  const wrap = document.createElement('div');
  wrap.className = 'play-order-block';
  const head = document.createElement('div');
  head.className = 'sep play-order-head';
  head.textContent = t(side === 'mine' ? 'overlay.playOrderMine' : 'overlay.playOrderOpp');
  chevronize(head, ui.overlayFold[foldKey]);
  ui.bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (ui.overlayFold[foldKey]) return wrap;
  for (const m of list) {
    // 关键词表与 i18n 键单源：shared/overlay.boardKeywordMarks / BOARD_MARK_I18N
    const atkHp = boardAtkHp(m.atk, m.health);
    const marks = boardKeywordMarks(m).map((k) => t(BOARD_MARK_I18N[k]));
    const titan = m.titanUsed != null ? fmt('overlay.titanAbilities', { n: m.titanUsed }) : '';
    const rightBits = [playOrderRight(m.playIndex, atkHp), titan, ...marks].filter(Boolean);
    const row = ui.mkRow({
      cost: m.cost,
      name: m.name,
      right: rightBits.join(' '),
      cardId: m.cardId,
    });
    if (marks.length || titan) setTip(row, rightBits.join(' · '));
    wrap.append(row);
  }
  return wrap;
}

export function discoverSection(): HTMLElement | null {
  if (!liveState()?.settings.showDiscover) return null;
  const d = liveState()!.discover;
  if (!d?.cards.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'discover-block';
  const head = document.createElement('div');
  head.className = 'sep discover-head';
  head.textContent = d.sourceName
    ? fmt('overlay.discoverFrom', { name: d.sourceName })
    : t('overlay.discover');
  wrap.append(head);
  for (const c of d.cards) {
    // 只信主进程 attachDiscoverWr 挂上的 wr；不回退 metaStats（样本库会把演示胜率画成真数）
    const wr = c.wr != null && Number.isFinite(c.wr) ? c.wr : undefined;
    const right = [
      c.inArenaPool ? t('overlay.discoverInPool') : '',
      wr != null ? fmt('overlay.discoverWr', { n: Math.round(wr) }) : '',
    ]
      .filter(Boolean)
      .join(' ');
    const row = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right,
      cardId: c.cardId,
    });
    if (c.inArenaPool) row.classList.add('arena-offer-best');
    if (wr != null) {
      setTip(
        row,
        c.wrN
          ? fmt('overlay.discoverWrSample', { n: Math.round(wr), s: c.wrN })
          : fmt('overlay.discoverWr', { n: Math.round(wr) }),
      );
    }
    wrap.append(row);
  }
  return wrap;
}

/** §6.2 行 1 胶囊组：生命 / 攻击 / 法伤 / 法力，各带 12px 图标 */
interface HudPill {
  cls: string;
  iconId: string;
  text: string;
  /** 护甲数（`--hm-text-2` 次级，跟在生命后） */
  armor?: string;
  tip: [string, string][];
  low?: boolean;
}

export function patchHeroHp(): void {
  const g = liveState()?.game;
  const fillHud = (
    id: 'deck-hp' | 'opp-hp',
    opts: {
      hp?: number;
      armor?: number;
      atk?: number;
      spellPower?: number;
      mana?: number;
      manaMax?: number;
    },
  ): void => {
    const el = document.getElementById(id);
    if (!el) return;
    if (!liveState()?.game.inGame) {
      el.replaceChildren();
      el.removeAttribute('title');
      el.removeAttribute('data-tip-kv');
      el.removeAttribute('data-tip');
      // 清掉签名：下一局同值胶囊才会重新渲染
      delete el.dataset.sig;
      return;
    }
    // heroHudLine 的同一批字段，拆成胶囊：生命(+护甲) / 攻 / 法伤 / 法力
    const pills: HudPill[] = [];
    if (opts.hp != null) {
      const armor = opts.armor ?? 0;
      const tip: [string, string][] = [[t('overlay.hudHp'), String(opts.hp)]];
      if (armor > 0) tip.push([t('overlay.hudArmor'), String(armor)]);
      pills.push({
        cls: 'hp',
        iconId: 'i-heart-f',
        text: String(opts.hp),
        armor: armor > 0 ? `+${armor}` : undefined,
        tip,
        // §6.2：hp <15 整胶囊 err-soft 底 + err-text 字 + ▼（形状通道，不只靠颜色）
        low: opts.hp < HP_LOW_THRESHOLD,
      });
    }
    if (opts.atk && opts.atk > 0) {
      pills.push({
        cls: 'atk',
        iconId: 'i-sword',
        text: String(opts.atk),
        tip: [[t('overlay.heroAtk'), String(opts.atk)]],
      });
    }
    if (opts.spellPower && opts.spellPower > 0) {
      pills.push({
        cls: 'spell',
        iconId: 'i-spell',
        text: `+${opts.spellPower}`,
        tip: [[t('overlay.spellPower'), `+${opts.spellPower}`]],
      });
    }
    const manaText = manaCrystalLine(opts.mana, opts.manaMax) ?? '';
    if (manaText) {
      pills.push({
        cls: 'mana',
        iconId: 'i-mana',
        text: manaText,
        tip: [[t('overlay.hudMana'), manaText]],
      });
    }
    const sig = pills.map((p) => `${p.cls}:${p.text}${p.armor ?? ''}${p.low ? '!' : ''}`).join('|');
    if (el.dataset.sig === sig) return;
    el.dataset.sig = sig;
    el.replaceChildren();
    for (const p of pills) {
      const span = document.createElement('span');
      span.className = `hud-pill ${p.cls}`;
      span.append(icon(p.iconId));
      const val = document.createElement('span');
      val.textContent = p.text;
      span.append(val);
      if (p.armor) {
        const armor = document.createElement('span');
        armor.className = 'armor';
        armor.textContent = p.armor;
        span.append(armor);
      }
      if (p.low) {
        span.dataset.hpLow = '1';
        span.append(shape('bad'));
      }
      setTipKv(span, p.tip);
      el.append(span);
    }
    setTipKv(
      el,
      pills.flatMap((p) => p.tip),
    );
  };
  fillHud('deck-hp', {
    hp: g?.myHeroHp,
    armor: g?.myHeroArmor,
    atk: g?.myHeroAtk,
    spellPower: g?.mySpellPower,
    mana: g?.myMana,
    manaMax: g?.myManaMax ?? liveState()?.counters?.myMaxResources,
  });
  fillHud('opp-hp', {
    hp: g?.oppHeroHp,
    armor: g?.oppHeroArmor,
    atk: g?.oppHeroAtk,
    spellPower: g?.oppSpellPower,
    mana: g?.oppMana,
    manaMax: g?.oppManaMax ?? liveState()?.counters?.oppMaxResources,
  });
}

export function mySecretsSection(): HTMLElement | null {
  const list = liveState()?.deck?.secrets;
  if (!list?.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'hand-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head';
  head.textContent = t('overlay.mySecrets');
  wrap.append(head);
  for (const c of list) {
    wrap.append(ui.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
  }
  return wrap;
}

export function currentHandSection(): HTMLElement | null {
  if (!liveState()?.game.inGame || liveState()!.game.turn <= 1) return null;
  const hand = liveState()!.deck?.hand;
  if (!hand?.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'hand-block own-hand-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head own-hand-head';
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = `${t('overlay.hand')} ×${hand.length}`;
  head.append(label);
  const gainedN = hand.filter((c) => c.gained || c.creatorCardId).length;
  if (gainedN > 0) {
    const cnt = document.createElement('span');
    cnt.className = 'sep-count gained';
    cnt.append(icon('i-sparkle'));
    const n = document.createElement('span');
    n.textContent = String(gainedN);
    cnt.append(n);
    head.append(cnt);
  }
  setTip(head, t('overlay.handLegend'));
  wrap.append(head);
  for (const c of hand) {
    const row = ui.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId });
    row.classList.add('own-hand-row');
    const tips: string[] = [];
    // 负=减费 / 正=加费（单源：shared/overlay.handCostDelta）
    const base = c.baseCost ?? c.cost;
    const delta = handCostDelta(c.cost, base);
    if (delta < 0) {
      row.classList.add('cost-down');
      tips.push(
        fmt('overlay.handCostDown', { n: -delta }),
        fmt('overlay.handBaseCost', { n: base }),
      );
    } else if (delta > 0) {
      row.classList.add('cost-up');
      tips.push(fmt('overlay.handCostUp', { n: delta }), fmt('overlay.handBaseCost', { n: base }));
    }
    const marks = document.createElement('span');
    // 与顶部 #hand-marks 弧形容器同名异义：改为 own-hand-marks（O-18）
    marks.className = 'own-hand-marks';
    /** 标记一律「图标 [+ 数字]」，不用 ✦ / ⏳ 等字符（§0.1 #4） */
    const mark = (cls: string, iconId: string, tip: string, num?: number) => {
      const m = document.createElement('span');
      m.className = `hand-mark ${cls}`;
      m.append(icon(iconId));
      if (num != null) {
        const n = document.createElement('span');
        n.textContent = String(num);
        m.append(n);
      }
      setTip(m, tip);
      marks.append(m);
    };
    if (c.gained || c.creatorCardId) {
      row.classList.add('gained');
      const tip = c.creatorName
        ? fmt('overlay.createdBy', { name: c.creatorName })
        : t('overlay.handGained');
      mark('gained', 'i-sparkle', tip);
      tips.push(tip);
    }
    const held = c.turnsInHand ?? 0;
    if (held >= 3) {
      const tip = fmt('overlay.turnsInHand', { n: held });
      mark('held', 'i-hourglass', tip, held);
      tips.push(tip);
    }
    if (c.forged) {
      mark('forged', 'i-forge', t('overlay.forged'));
      tips.push(t('overlay.forged'));
    }
    if (marks.childElementCount) {
      const cnt = row.querySelector('.cnt');
      if (cnt) row.insertBefore(marks, cnt);
      else row.append(marks);
    }
    if (tips.length) setTip(row, tips.join(' · '));
    wrap.append(row);
  }
  return wrap;
}

/** 调度助手：对局中 turn≤1 且有我方手牌时，列在卡组面板顶部 */
export function mulliganSection(): HTMLElement | null {
  if (!liveState()) return null;
  const hand = liveState()!.deck?.mulliganHand;
  if (
    !mulliganSectionVisible(liveState()!.game.inGame, liveState()!.game.turn, hand?.length ?? 0)
  ) {
    return null;
  }
  if (!hand?.length) return null;

  const wrap = document.createElement('div');
  wrap.className = 'mull-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head';
  head.textContent = t('overlay.mullTitle');
  wrap.append(head);

  for (const c of hand) {
    const meta = metaOf(c.cardId);
    const keepSource = metaSourceOf(c.cardId, 'mullKeep');
    let mullKeepBadge: string | undefined;
    let mullKeepTitle: string | undefined;
    let mullKeepTone: 'high' | 'mid' | 'low' | undefined;
    let advKey = 'overlay.mullNoData';
    let advCls = 'mull-adv-none';
    if (meta?.mullKeep != null) {
      const k = meta.mullKeep;
      mullKeepBadge = `${metaNum(k)}%`;
      mullKeepTitle =
        fmt('meta.keep', {
          mullKeep: metaNum(k),
          mullWr: meta.mullWr != null ? metaNum(meta.mullWr) : '—',
        }) +
        metaSampleSuffix(keepSource) +
        (meta.mullKeepN ? ` · ${fmt('meta.sampleN', { n: meta.mullKeepN })}` : '');
      const trusted = mullKeepAdviceTrusted({
        sample: !!liveState()!.metaStatsSample,
        cloudAggregate: keepSource === 'cloud' && !!liveState()!.cloud?.constructed?.aggregate,
        reliable: meta.mullKeepReliable,
        n: meta.mullKeepN,
      });
      if (!trusted) {
        // 演示、跨原型聚合、无样本口径或低样本数据：只展示数值，不伪装成可信建议。
        mullKeepTone = 'mid';
        advKey = liveState()!.metaStatsSample
          ? 'overlay.mullSample'
          : meta.mullKeepReliable !== true || !meta.mullKeepN
            ? 'overlay.mullLowSample'
            : 'overlay.mullAggregate';
        advCls = 'mull-adv-none';
      } else {
        mullKeepTone = mullKeepToneOf(k); // 不是 arenaOfferWrTone
        if (mullKeepTone === 'high') {
          advKey = 'overlay.mullAdvKeep';
          advCls = 'mull-adv-keep';
        } else if (mullKeepTone === 'low') {
          advKey = 'overlay.mullAdvSwap';
          advCls = 'mull-adv-swap';
        } else {
          advKey = 'overlay.mullAdvMid';
          advCls = 'mull-adv-mid';
        }
      }
    }
    const row = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right: '',
      cardId: c.cardId,
      mullKeepBadge,
      mullKeepTitle,
      mullKeepTone,
    });
    row.classList.add('mull-row');
    // 悬停整行给出留牌率/留牌胜率；无数据时不设 title，避免空提示
    if (mullKeepTitle) setTip(row, mullKeepTitle);
    const adv = document.createElement('div');
    adv.className = `mull-adv ${advCls}`;
    adv.textContent = t(advKey);
    row.append(adv);
    wrap.append(row);
  }
  return wrap;
}

/** 墓地机制池徽章 / 子列表规格：键表来自 shared GRAVE_POOL_KEYS（单源，O-18） */
const GRAVE_POOL_SPECS: readonly { key: (typeof GRAVE_POOL_KEYS)[number]; locale: string }[] =
  GRAVE_POOL_KEYS.map((key) => ({ key, locale: `grave.pool.${key}` }));

/** 面板末尾的可折叠墓地区块 */
export function graveSection(side: 'mine' | 'opp'): HTMLElement | null {
  const cards = side === 'mine' ? liveState()?.grave?.mine : liveState()?.grave?.opp;
  if (!cards || cards.length === 0) return null;
  const collapsed = side === 'mine' ? graveMineCollapsed : graveOppCollapsed;
  const total = graveTotalCount(cards);

  const wrap = document.createElement('div');
  wrap.className = 'grave-block';

  const head = document.createElement('div');
  head.className = 'sep grave-head';
  head.style.cursor = 'pointer';
  head.textContent = fmt('overlay.graveyard', { n: total });
  chevronize(head, collapsed);
  ui.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    if (side === 'mine') graveMineCollapsed = !graveMineCollapsed;
    else graveOppCollapsed = !graveOppCollapsed;
    ui.render();
  });
  wrap.append(head);

  // 我方机制池徽章（可复活 / 亡语 / 鱼人）；仅 N>0 显示
  const pools = liveState()?.grave?.pools;
  if (side === 'mine' && pools) {
    const badges = document.createElement('div');
    badges.className = 'grave-pool-badges';
    let any = false;
    for (const s of GRAVE_POOL_SPECS) {
      const p = pools[s.key];
      if (!gravePoolBadgeVisible(p?.count)) continue;
      any = true;
      const b = document.createElement('span');
      b.className = 'grave-pool-badge';
      b.textContent = fmt(s.locale, { n: p.count });
      if (p.names.length) setTip(b, p.names.join(' · '));
      badges.append(b);
    }
    if (any) wrap.append(badges);
  }

  if (!collapsed) {
    if (side === 'mine' && pools) {
      for (const s of GRAVE_POOL_SPECS) {
        const p = pools[s.key];
        if (!p?.cards?.length) continue;
        const sub = document.createElement('div');
        sub.className = 'sep grave-sub';
        sub.textContent = fmt(s.locale, { n: p.count });
        wrap.append(sub);
        for (const c of p.cards) {
          wrap.append(
            ui.mkRow({
              cost: c.cost,
              name: c.name,
              right: timesCountLabel(c.count),
              cardId: c.cardId,
            }),
          );
        }
      }
    }
    const died = cards.filter((c) => c.kind === 'died');
    const discarded = cards.filter((c) => c.kind === 'discarded');
    const milled = cards.filter((c) => c.kind === 'milled');
    for (const c of died) {
      wrap.append(
        ui.mkRow({
          cost: c.cost,
          name: c.name,
          right: timesCountLabel(c.count),
          cardId: c.cardId,
        }),
      );
    }
    if (discarded.length) {
      const sub = document.createElement('div');
      sub.className = 'sep grave-sub';
      sub.textContent = t('grave.discarded');
      wrap.append(sub);
      for (const c of discarded) {
        wrap.append(
          ui.mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }),
        );
      }
    }
    if (milled.length) {
      const sub = document.createElement('div');
      sub.className = 'sep grave-sub';
      sub.textContent = t('grave.milled');
      wrap.append(sub);
      for (const c of milled) {
        wrap.append(
          ui.mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }),
        );
      }
    }
  }
  return wrap;
}

/**
 * §6.2 回合行右端时钟 + 底部 2px 预算条。
 * 文案「07:12 · ⏱ 00:41」：对局总时长在前、本回合在后（`i-timer` 图标，不用 ⏱ 字符）。
 * 三条孤儿键（turnBudgetTip / turnRope / matchClock）挂在时钟的键值表提示里。
 */
export function updateTurnElapsed(): void {
  const el = document.getElementById('turn-elapsed');
  const bar = document.getElementById('turn-progress');
  const track = bar?.parentElement ?? null;
  const ribbon = document.getElementById('turn-line');
  if (!el && !bar) return;
  const g = liveState()?.game;
  const setBar = (pct: number): void => {
    if (!bar) return;
    const scale = turnProgressScale(pct);
    // 内联 transform 与 --p 同写：tokens.css 用 var(--p)，overlay.css 用内联值（两份样式并存期）
    bar.style.setProperty('--p', scale.toFixed(4));
    bar.style.transform = `scaleX(${scale.toFixed(4)})`;
  };
  if (!g?.inGame) {
    if (el) el.replaceChildren();
    setBar(0);
    ribbon?.classList.remove('tone-warn', 'tone-rope');
    track?.classList.remove('warn', 'rope');
    el?.classList.remove('warn', 'rope');
    return;
  }
  const now = Date.now();
  let tone: TurnTimerTone = 'ok';
  const matchText = g.matchStartedAt ? formatMmSs(turnElapsedSec(now, g.matchStartedAt)) : '';
  let turnText = '';
  if (g.turnStartedAt) {
    const sec = turnElapsedSec(now, g.turnStartedAt);
    turnText = formatMmSs(sec);
    // 75s 预算，最后 20s 预警（单源：shared/overlay.turnTimerTone / turnProgressPct）
    tone = turnTimerTone(sec);
    setBar(turnProgressPct(sec));
  } else {
    setBar(0);
  }
  if (el) {
    const sig = `${matchText}|${turnText}|${liveState()?.lang ?? ''}`;
    if (el.dataset.sig !== sig) {
      el.dataset.sig = sig;
      el.replaceChildren();
      el.classList.add('turn-elapsed');
      if (matchText) {
        const m = document.createElement('span');
        m.textContent = matchText;
        el.append(m);
      }
      if (turnText) {
        el.append(icon('i-timer'));
        const c = document.createElement('span');
        c.textContent = turnText;
        el.append(c);
      }
      const rows: [string, string][] = [];
      // 「对局 {t}」模板去掉占位符即得标签，不新增文案键
      if (matchText) rows.push([tLabel('overlay.matchClock', 't'), matchText]);
      rows.push([t('overlay.turnRope'), `${TURN_BUDGET_SEC}s`]);
      setTipKv(el, rows, t('overlay.turnBudgetTip'));
    }
    el.classList.toggle('warn', tone === 'warn');
    el.classList.toggle('rope', tone === 'rope');
  }
  track?.classList.toggle('warn', tone === 'warn');
  track?.classList.toggle('rope', tone === 'rope');
  if (ribbon) {
    ribbon.classList.toggle('tone-warn', tone === 'warn');
    ribbon.classList.toggle('tone-rope', tone === 'rope');
  }
}

/**
 * 带占位符的文案模板 → 键值表用的「键」（如「对局 {t}」→「对局」）。
 * 只为复用既有文案键，不新增 i18n 键（§10）。
 */
function tLabel(key: string, ph = 'n'): string {
  const raw = t(key);
  const label = raw.replaceAll(`{${ph}}`, '').trim();
  return label || raw;
}

/**
 * 回合秒表定时器：对齐 turnStartedAt / matchStartedAt 的整秒边界逐跳（不跳秒、不停两拍），
 * 局外 / 关闭计时时自行停掉（不再每秒空跑）；对局开始由 onState / 卡组面板重建再次 ensure（O-16）。
 */
export function ensureTurnElapsedTimer(): void {
  if (turnElapsedTimer) return;
  if (!turnTimerAlive()) return;
  scheduleTurnTick();
}

function turnTimerAlive(): boolean {
  const s = liveState();
  const g = s?.game;
  return turnTimerShouldRun({
    inGame: !!g?.inGame,
    showTimer: !!s?.settings.showTimer,
    turnStartedAt: g?.turnStartedAt,
    matchStartedAt: g?.matchStartedAt,
  });
}

function scheduleTurnTick(): void {
  const g = liveState()?.game;
  const delay = turnTickDelayMs(Date.now(), g?.turnStartedAt || g?.matchStartedAt);
  turnElapsedTimer = setTimeout(() => {
    turnElapsedTimer = null;
    updateTurnElapsed();
    if (turnTimerAlive()) scheduleTurnTick();
  }, delay);
}

export function counterVis(id: SpecialCounterId, side: 'mine' | 'opp', auto: boolean): boolean {
  // 三态口径单源：shared/counters.shouldShowCounter（C-04）
  return shouldShowCounter(liveState()?.settings.counterModes?.[id]?.[side], auto);
}

type CounterSide = 'mine' | 'opp';
type CounterTone = 'turn' | 'game' | 'resource' | 'tribe' | 'card';
/** CountersVM 里数值 / 布尔字段的键（typo 由编译期拦下） */
type NumKey = {
  [K in keyof CountersVM]-?: NonNullable<CountersVM[K]> extends number ? K : never;
}[keyof CountersVM];
type FlagKey = {
  [K in keyof CountersVM]-?: NonNullable<CountersVM[K]> extends boolean ? K : never;
}[keyof CountersVM];

interface CounterCtx {
  inGame: boolean;
  bg: boolean;
  klass?: string;
  isDk: boolean;
  deckLeft: number;
}

/**
 * 计数徽章规格（表驱动）。id 与 SPECIAL_COUNTER_IDS 同表——specialCounters.test 源码锁
 * 扫描每个 `id: 'x'` 字面量。value 返回 null = 该侧无数据（连 Always 也隐藏）。
 * auto 直接调用 shared/overlay 的纯函数（fatigueAutoVisible / cardSpecificCounterAuto /
 * synergyOnlyAuto / elementalStreakAuto …），不再手抄。
 */
interface CounterSpec {
  id: SpecialCounterId;
  tone: CounterTone;
  value(c: CountersVM, side: CounterSide, ctx: CounterCtx): string | null;
  auto(c: CountersVM, side: CounterSide, ctx: CounterCtx): boolean;
}

function num(c: CountersVM, side: CounterSide, mine: NumKey, opp: NumKey): number {
  const v = c[side === 'mine' ? mine : opp];
  return typeof v === 'number' ? v : 0;
}

function flag(c: CountersVM, side: CounterSide, mine: FlagKey, opp: FlagKey): boolean {
  return !!c[side === 'mine' ? mine : opp];
}

/** 「有数值或有协同」的卡牌专属计数（单源：shared/overlay.cardSpecificCounterAuto） */
function cardCounter(
  id: SpecialCounterId,
  tone: CounterTone,
  mine: NumKey,
  opp: NumKey,
  mineSyn: FlagKey,
  oppSyn: FlagKey,
  format: (v: number) => string = String,
): CounterSpec {
  return {
    id,
    tone,
    value: (c, s) => format(num(c, s, mine, opp)),
    auto: (c, s, x) =>
      cardSpecificCounterAuto(x.bg, num(c, s, mine, opp), flag(c, s, mineSyn, oppSyn)),
  };
}

/** 只有协同卡（卡组 / 对手已打出或导入）才自动显示（Firestone `cards` 门控；单源：shared/overlay.synergyOnlyAuto） */
function synergyCounter(
  id: SpecialCounterId,
  tone: CounterTone,
  mine: NumKey,
  opp: NumKey,
  mineSyn: FlagKey,
  oppSyn: FlagKey,
  format: (v: number) => string = String,
): CounterSpec {
  return {
    id,
    tone,
    value: (c, s) => format(num(c, s, mine, opp)),
    auto: (c, s, x) => synergyOnlyAuto(x.bg, flag(c, s, mineSyn, oppSyn)),
  };
}

const COUNTER_SPECS: readonly CounterSpec[] = [
  {
    id: 'fatigue',
    tone: 'resource',
    value: (c, s) => String(fatigueNextDamage(num(c, s, 'myFatigue', 'oppFatigue'))),
    // 任一方疲劳>0 或牌库≤6（单源：shared/overlay.fatigueAutoVisible），再按本侧收窄
    auto: (c, s, x) =>
      fatigueAutoVisible(c.myFatigue, c.oppFatigue, x.deckLeft) &&
      (num(c, s, 'myFatigue', 'oppFatigue') > 0 || x.deckLeft <= 6),
  },
  {
    id: 'died',
    tone: 'game',
    value: (c, s) =>
      counterTurnSuffix(
        num(c, s, 'myMinionsDied', 'oppMinionsDied'),
        num(c, s, 'myMinionsDiedThisTurn', 'oppMinionsDiedThisTurn'),
      ),
    auto: (c, s) =>
      num(c, s, 'myMinionsDied', 'oppMinionsDied') > 0 ||
      num(c, s, 'myMinionsDiedThisTurn', 'oppMinionsDiedThisTurn') > 0,
  },
  {
    id: 'drawn',
    tone: 'game',
    value: (c, s) =>
      counterTurnSuffix(
        num(c, s, 'myCardsDrawn', 'oppCardsDrawn'),
        num(c, s, 'myCardsDrawnThisTurn', 'oppCardsDrawnThisTurn'),
      ),
    auto: (c, s) =>
      num(c, s, 'myCardsDrawn', 'oppCardsDrawn') > 0 ||
      num(c, s, 'myCardsDrawnThisTurn', 'oppCardsDrawnThisTurn') > 0,
  },
  {
    id: 'played',
    tone: 'turn',
    value: (c, s) => String(num(c, s, 'myCardsPlayedThisTurn', 'oppCardsPlayedThisTurn')),
    // 结算画面不残留本回合出牌（单源：shared/overlay.playedThisTurnVisible）
    auto: (c, s, x) =>
      playedThisTurnVisible(x.inGame, num(c, s, 'myCardsPlayedThisTurn', 'oppCardsPlayedThisTurn')),
  },
  {
    id: 'atk',
    tone: 'turn',
    value: (c, s) => String(num(c, s, 'myBoardAtk', 'oppBoardAtk')),
    auto: (c, s, x) => x.inGame && !x.bg && num(c, s, 'myBoardAtk', 'oppBoardAtk') > 0,
  },
  {
    id: 'schools',
    tone: 'game',
    value: (c, s) => {
      const schools = s === 'mine' ? c.mySpellSchools : c.oppSpellSchools;
      return schools.length > 0
        ? schools.map((k) => `${ui.tEnum('school', k.school)}×${k.count}`).join(' ')
        : '0';
    },
    auto: (c, s) =>
      (s === 'mine' ? c.mySpellSchools : c.oppSpellSchools).length > 0 ||
      flag(c, s, 'mySchoolsSynergy', 'oppSchoolsSynergy'),
  },
  {
    id: 'corpses',
    tone: 'resource',
    value: (c, s) => String(num(c, s, 'myCorpses', 'oppCorpses')),
    auto: (c, s, x) =>
      x.isDk ||
      num(c, s, 'myCorpses', 'oppCorpses') > 0 ||
      num(c, s, 'myCorpsesSpent', 'oppCorpsesSpent') > 0 ||
      flag(c, s, 'myCorpsesSynergy', 'oppCorpsesSynergy'),
  },
  {
    id: 'corpsesSpent',
    tone: 'resource',
    value: (c, s) => String(num(c, s, 'myCorpsesSpent', 'oppCorpsesSpent')),
    auto: (c, s, x) =>
      x.isDk ||
      num(c, s, 'myCorpses', 'oppCorpses') > 0 ||
      num(c, s, 'myCorpsesSpent', 'oppCorpsesSpent') > 0 ||
      flag(c, s, 'myCorpsesSynergy', 'oppCorpsesSynergy'),
  },
  {
    id: 'excavate',
    tone: 'card',
    value: (c, s) => String(num(c, s, 'myExcavate', 'oppExcavate')),
    auto: (c, s) =>
      num(c, s, 'myExcavate', 'oppExcavate') > 0 ||
      flag(c, s, 'myExcavateSynergy', 'oppExcavateSynergy'),
  },
  {
    id: 'dragons',
    tone: 'tribe',
    value: (c, s) => String(num(c, s, 'myDragonsPlayed', 'oppDragonsPlayed')),
    auto: (c, s) =>
      num(c, s, 'myDragonsPlayed', 'oppDragonsPlayed') > 0 ||
      flag(c, s, 'myDragonsSynergy', 'oppDragonsSynergy'),
  },
  {
    id: 'maxResources',
    tone: 'resource',
    value: (c, s) => String(num(c, s, 'myMaxResources', 'oppMaxResources')),
    auto: (c, s, x) => x.inGame && !x.bg && num(c, s, 'myMaxResources', 'oppMaxResources') > 0,
  },
  {
    id: 'overload',
    tone: 'resource',
    value: (c, s) => {
      const owed = num(c, s, 'myOverloadOwed', 'oppOverloadOwed');
      const locked = num(c, s, 'myOverloadLocked', 'oppOverloadLocked');
      return overloadLabel(owed, locked);
    },
    auto: (c, s, x) =>
      num(c, s, 'myOverloadOwed', 'oppOverloadOwed') > 0 ||
      num(c, s, 'myOverloadLocked', 'oppOverloadLocked') > 0 ||
      flag(c, s, 'myOverloadSynergy', 'oppOverloadSynergy') ||
      x.klass === 'SHAMAN',
  },
  {
    id: 'spells',
    tone: 'turn',
    value: (c, s) =>
      `${num(c, s, 'mySpellsThisTurn', 'oppSpellsThisTurn')}/${num(c, s, 'mySpellsLastTurn', 'oppSpellsLastTurn')}`,
    auto: (c, s) =>
      num(c, s, 'mySpellsThisTurn', 'oppSpellsThisTurn') > 0 ||
      num(c, s, 'mySpellsLastTurn', 'oppSpellsLastTurn') > 0,
  },
  {
    id: 'elementals',
    tone: 'tribe',
    value: (c, s) =>
      `${num(c, s, 'myElementalsThisTurn', 'oppElementalsThisTurn')}/${num(c, s, 'myElementalsLastTurn', 'oppElementalsLastTurn')}`,
    auto: (c, s) =>
      num(c, s, 'myElementalsThisTurn', 'oppElementalsThisTurn') > 0 ||
      num(c, s, 'myElementalsLastTurn', 'oppElementalsLastTurn') > 0 ||
      flag(c, s, 'myElementalsSynergy', 'oppElementalsSynergy'),
  },
  {
    id: 'heroPower',
    tone: 'game',
    value: (c, s) => String(num(c, s, 'myHeroPower', 'oppHeroPower')),
    auto: (c, s) => heroPowerAutoVisible(num(c, s, 'myHeroPower', 'oppHeroPower')),
  },
  {
    id: 'menagerie',
    tone: 'tribe',
    value: (c, s) =>
      (s === 'mine' ? c.myTribes : c.oppTribes).map((r) => ui.tEnum('race', r)).join(' '),
    auto: (c, s) => menagerieAutoVisible((s === 'mine' ? c.myTribes : c.oppTribes).length),
  },
  {
    id: 'classPlayed',
    tone: 'game',
    value: (c, s) => String(num(c, s, 'myClassPlayed', 'oppClassPlayed')),
    auto: (c, s, x) => classPlayedAutoVisible(num(c, s, 'myClassPlayed', 'oppClassPlayed'), x.bg),
  },
  {
    id: 'cthun',
    tone: 'card',
    // 本体 6/6 + 加成（单源：shared/overlay.cthunBodyStats）
    value: (c, s) => {
      const body = cthunBodyStats(
        num(c, s, 'myCthunAtk', 'oppCthunAtk'),
        num(c, s, 'myCthunHp', 'oppCthunHp'),
      );
      return `${body.atk}/${body.hp}`;
    },
    auto: (c, s, x) =>
      cardSpecificCounterAuto(
        x.bg,
        Math.max(num(c, s, 'myCthunAtk', 'oppCthunAtk'), num(c, s, 'myCthunHp', 'oppCthunHp')),
        flag(c, s, 'myCthunSynergy', 'oppCthunSynergy'),
      ),
  },
  {
    id: 'jade',
    tone: 'card',
    value: (c, s) => {
      const n = nextJadeSize(num(c, s, 'myJade', 'oppJade'));
      return `${n}/${n}`;
    },
    auto: (c, s, x) =>
      cardSpecificCounterAuto(
        x.bg,
        num(c, s, 'myJade', 'oppJade'),
        flag(c, s, 'myJadeSynergy', 'oppJadeSynergy'),
      ),
  },
  cardCounter(
    'galakrond',
    'card',
    'myGalakrond',
    'oppGalakrond',
    'myGalakrondSynergy',
    'oppGalakrondSynergy',
  ),
  cardCounter(
    'cthunShattered',
    'card',
    'myCthunPieces',
    'oppCthunPieces',
    'myCthunShatteredSynergy',
    'oppCthunShatteredSynergy',
    (v) => `${v}/4`,
  ),
  cardCounter('pogo', 'card', 'myPogo', 'oppPogo', 'myPogoSynergy', 'oppPogoSynergy'),
  cardCounter(
    'watchPost',
    'card',
    'myWatchPost',
    'oppWatchPost',
    'myWatchPostSynergy',
    'oppWatchPostSynergy',
  ),
  cardCounter('libram', 'card', 'myLibram', 'oppLibram', 'myLibramSynergy', 'oppLibramSynergy'),
  cardCounter('relic', 'card', 'myRelic', 'oppRelic', 'myRelicSynergy', 'oppRelicSynergy'),
  {
    id: 'abyssalCurse',
    tone: 'card',
    // 缺 TAG_SCRIPT_DATA_NUM_1 整侧隐藏（含 Always）：value 返回 null
    value: (c, s) => {
      const v = s === 'mine' ? c.myAbyssalCurse : c.oppAbyssalCurse;
      return v == null ? null : String(v);
    },
    auto: (c, s, x) =>
      abyssalAutoVisible(s === 'mine' ? c.myAbyssalCurse : c.oppAbyssalCurse, x.bg),
  },
  cardCounter('imbue', 'card', 'myImbue', 'oppImbue', 'myImbueSynergy', 'oppImbueSynergy'),
  cardCounter(
    'starship',
    'card',
    'myStarship',
    'oppStarship',
    'myStarshipSynergy',
    'oppStarshipSynergy',
  ),
  cardCounter(
    'secrets',
    'game',
    'mySecrets',
    'oppSecrets',
    'mySecretsSynergy',
    'oppSecretsSynergy',
  ),
  cardCounter('holy', 'game', 'myHoly', 'oppHoly', 'myHolySynergy', 'oppHolySynergy'),
  // 星舰零件沿用星舰协同旗（原实现同口径）
  cardCounter(
    'starshipPieces',
    'card',
    'myStarshipPieces',
    'oppStarshipPieces',
    'myStarshipSynergy',
    'oppStarshipSynergy',
  ),
  // ---- 2026-09 扩充（对标 Firestone；协同门控见 specialCounters 表注释）----
  synergyCounter(
    'spellsPlayed',
    'game',
    'mySpellsPlayed',
    'oppSpellsPlayed',
    'mySpellsPlayedSynergy',
    'oppSpellsPlayedSynergy',
  ),
  synergyCounter('combo', 'game', 'myCombo', 'oppCombo', 'myComboSynergy', 'oppComboSynergy'),
  synergyCounter(
    'otherClass',
    'game',
    'myOtherClass',
    'oppOtherClass',
    'myOtherClassSynergy',
    'oppOtherClassSynergy',
  ),
  synergyCounter(
    'shuffled',
    'game',
    'myShuffled',
    'oppShuffled',
    'myShuffledSynergy',
    'oppShuffledSynergy',
  ),
  {
    id: 'discovers',
    value: (c) => String(c.myDiscovers),
    tone: 'game',
    auto: (c, _s, x) => synergyOnlyAuto(x.bg, !!c.myDiscoversSynergy),
  },
  synergyCounter(
    'heroAttacks',
    'game',
    'myHeroAttacks',
    'oppHeroAttacks',
    'myHeroAttacksSynergy',
    'oppHeroAttacksSynergy',
  ),
  {
    id: 'elementalStreak',
    tone: 'tribe',
    value: (c, s) => String(num(c, s, 'myElementalStreak', 'oppElementalStreak')),
    // 协同卡，或对手已连 ≥2 回合（单源：shared/overlay.elementalStreakAuto）
    auto: (c, s, x) =>
      elementalStreakAuto(
        s,
        num(c, s, 'myElementalStreak', 'oppElementalStreak'),
        flag(c, s, 'myElementalStreakSynergy', 'oppElementalStreakSynergy'),
        x.bg,
      ),
  },
  synergyCounter(
    'locationsUsed',
    'game',
    'myLocationsUsed',
    'oppLocationsUsed',
    'myLocationsUsedSynergy',
    'oppLocationsUsedSynergy',
  ),
  synergyCounter(
    'damageOnTurn',
    'game',
    'myDamageOnTurn',
    'oppDamageOnTurn',
    'myDamageOnTurnSynergy',
    'oppDamageOnTurnSynergy',
  ),
  synergyCounter(
    'dragonsSummoned',
    'tribe',
    'myDragonsSummoned',
    'oppDragonsSummoned',
    'myDragonsSummonedSynergy',
    'oppDragonsSummonedSynergy',
  ),
  synergyCounter(
    'piratesSummoned',
    'tribe',
    'myPiratesSummoned',
    'oppPiratesSummoned',
    'myPiratesSummonedSynergy',
    'oppPiratesSummonedSynergy',
  ),
  synergyCounter(
    'treants',
    'tribe',
    'myTreants',
    'oppTreants',
    'myTreantsSynergy',
    'oppTreantsSynergy',
  ),
  synergyCounter(
    'treantsDead',
    'tribe',
    'myTreantsDead',
    'oppTreantsDead',
    'myTreantsDeadSynergy',
    'oppTreantsDeadSynergy',
  ),
  synergyCounter(
    'earthenGolem',
    'tribe',
    'myEarthenGolems',
    'oppEarthenGolems',
    'myEarthenGolemsSynergy',
    'oppEarthenGolemsSynergy',
  ),
  // 低噪声的卡牌专属死亡/打出：有数值即显示
  cardCounter(
    'volatileSkeleton',
    'card',
    'myVolatileSkeletons',
    'oppVolatileSkeletons',
    'myVolatileSkeletonsSynergy',
    'oppVolatileSkeletonsSynergy',
  ),
  cardCounter(
    'elwynnBoar',
    'card',
    'myElwynnBoars',
    'oppElwynnBoars',
    'myElwynnBoarsSynergy',
    'oppElwynnBoarsSynergy',
    (v) => `${v}/10`,
  ),
  cardCounter(
    'chaoticTendril',
    'card',
    'myChaoticTendrils',
    'oppChaoticTendrils',
    'myChaoticTendrilsSynergy',
    'oppChaoticTendrilsSynergy',
  ),
  {
    id: 'ceaseless',
    tone: 'card',
    // 当前费用 (事件数)（单源：shared/overlay.ceaselessLabel）
    value: (c) => ceaselessLabel(c.ceaseless),
    auto: (c, _s, x) => synergyOnlyAuto(x.bg, !!c.ceaselessSynergy),
  },
  {
    id: 'dragonsInHand',
    tone: 'tribe',
    value: (c) => String(c.myDragonsInHand),
    auto: (c, _s, x) => synergyOnlyAuto(x.bg, !!c.myDragonsInHandSynergy),
  },
  synergyCounter(
    'notInDeck',
    'game',
    'myNotInDeck',
    'oppNotInDeck',
    'myNotInDeckSynergy',
    'oppNotInDeckSynergy',
  ),
  synergyCounter(
    'overloadGame',
    'resource',
    'myOverloadGame',
    'oppOverloadGame',
    'myOverloadGameSynergy',
    'oppOverloadGameSynergy',
  ),
  synergyCounter(
    'spellMana',
    'resource',
    'mySpellMana',
    'oppSpellMana',
    'mySpellManaSynergy',
    'oppSpellManaSynergy',
    // 花费 → 纳迦巨人当前费用（单源：shared/overlay.nagaGiantCost）
    (v) => `${v} → ${nagaGiantCost(v)}`,
  ),
  synergyCounter(
    'libramReduction',
    'card',
    'myLibramReduction',
    'oppLibramReduction',
    'myLibramReductionSynergy',
    'oppLibramReductionSynergy',
    (v) => `-${v}`,
  ),
];

/** 计数徽章：色调点 + 标签 + 数值；悬停出解释文案（counterTip.*） */
/**
 * §6.6 / §0.1 #6：计数徽章默认中性（`--tone` 不上色、无形状）；
 * 只有「值本身带语义」的两种情况才上色并补形状——疲劳即将致命（err ▼）、进度达成（ok ▲）。
 */
function counterSemantics(id: string, value: string): { cls?: 'good' | 'bad'; tone?: ShapeTone } {
  if (id === 'fatigue') {
    const left = liveState()?.deck?.totalRemaining ?? 99;
    const dmg = Number(value);
    if (Number.isFinite(dmg) && (dmg > 1 || left <= 3)) return { cls: 'bad', tone: 'bad' };
    return {};
  }
  if (id.toLowerCase().includes('quest')) {
    const m = /^(\d+)\s*\/\s*(\d+)$/.exec(value);
    if (m && Number(m[1]) >= Number(m[2])) return { cls: 'good', tone: 'good' };
  }
  return {};
}

function counterTipText(id: string, label: string, value: string): string {
  return counterBadgeTitle(label, value, tOr(`counterTip.${id}`, ''));
}

/** 徽章上色 / 形状 / 零值降级的统一落点（整建与原位 patch 共用） */
function applyCounterTone(el: HTMLElement, id: string, value: string): void {
  const { cls, tone } = counterSemantics(id, value);
  el.classList.toggle('good', cls === 'good');
  el.classList.toggle('bad', cls === 'bad');
  el.classList.toggle('zero', value === '0');
  const old = el.querySelector('.shape');
  if (old) old.remove();
  if (tone) el.append(shape(tone));
}

function counterBadge(spec: CounterSpec, value: string): HTMLElement {
  const el = document.createElement('span');
  el.className = `counter-badge tone-${spec.tone}`;
  el.dataset.counter = spec.id;
  const label = t(`counter.${spec.id}`);
  const lab = document.createElement('span');
  lab.className = 'counter-label';
  lab.textContent = label;
  const val = document.createElement('span');
  val.className = 'counter-val';
  val.textContent = value;
  el.append(lab, val);
  applyCounterTone(el, spec.id, value);
  setTip(el, counterTipText(spec.id, label, value));
  return el;
}

const COUNTER_SPEC_BY_ID: ReadonlyMap<string, CounterSpec> = new Map(
  COUNTER_SPECS.map((spec) => [spec.id, spec]),
);

/** 本帧某侧可见的计数徽章（id 序即 DOM 序）；关闭计数器或无数据时为空 */
function visibleCounters(side: 'mine' | 'opp'): CounterBadgeItem[] {
  const out: CounterBadgeItem[] = [];
  if (!liveState()?.settings.showCounters) return out;
  const c = liveState()?.counters;
  if (!c) return out;
  const klass = side === 'mine' ? liveState()?.game.myClass : liveState()?.opp.klass;
  const ctx: CounterCtx = {
    inGame: !!liveState()?.game.inGame,
    bg: isBattlegroundsType(liveState()?.game.gameType),
    klass,
    isDk: klass === 'DEATHKNIGHT',
    deckLeft:
      side === 'mine'
        ? (liveState()?.deck?.totalRemaining ?? 99)
        : (liveState()?.opp.deckCount ?? 99),
  };
  for (const spec of COUNTER_SPECS) {
    // 对手侧不可得 / 单例：与设置页同表（shared/counters.counterSideAvailable，C-22）
    if (!counterSideAvailable(spec.id, side)) continue;
    const value = spec.value(c, side, ctx);
    if (value == null) continue;
    if (!counterVis(spec.id, side, spec.auto(c, side, ctx))) continue;
    out.push({ id: spec.id, value });
  }
  return out;
}

/** §6.6 默认最多 6 枚，其余进「+N」；锁定穿透或用户展开后全显 */
const COUNTER_MAX_SHOWN = 6;
const countersExpanded: Record<'deck' | 'opp', boolean> = { deck: false, opp: false };

function counterShownCount(total: number, key: 'deck' | 'opp'): number {
  if (countersExpanded[key]) return total;
  if (liveState()?.settings.clickThroughLocked) return total;
  return Math.min(total, COUNTER_MAX_SHOWN);
}

/** 溢出按钮是 HTML 里的常驻节点（`#deck-counter-more`），重建徽章时不能被清掉 */
function counterMoreBtn(host: HTMLElement): HTMLElement | null {
  return host.querySelector<HTMLElement>('.counter-more');
}

function syncCounterMore(
  host: HTMLElement,
  total: number,
  shown: number,
  key: 'deck' | 'opp',
): void {
  const btn = counterMoreBtn(host);
  if (!btn) return;
  const hidden = total - shown;
  btn.classList.toggle('hidden', hidden <= 0);
  if (hidden <= 0) return;
  btn.textContent = `+${hidden}`;
  setTip(btn, `+${hidden}`);
  if (btn.dataset.bound === '1') return;
  btn.dataset.bound = '1';
  btn.addEventListener('click', (e) => {
    e.stopPropagation();
    countersExpanded[key] = !countersExpanded[key];
    ui.render();
  });
}

function renderCounterItems(
  host: HTMLElement,
  items: readonly CounterBadgeItem[],
  key: 'deck' | 'opp',
): void {
  for (const badge of [...host.querySelectorAll('.counter-badge')]) badge.remove();
  const more = counterMoreBtn(host);
  const shown = counterShownCount(items.length, key);
  for (const item of items.slice(0, shown)) {
    const spec = COUNTER_SPEC_BY_ID.get(item.id);
    if (!spec) continue;
    const badge = counterBadge(spec, item.value);
    if (more) host.insertBefore(badge, more);
    else host.append(badge);
  }
  host.dataset.shown = String(shown);
  syncCounterMore(host, items.length, shown, key);
}

/** 徽章集合不变、只有数值变：原位改 .counter-val 与提示，不重建、不打断悬停 tooltip */
function patchCounterValues(host: HTMLElement, items: readonly CounterBadgeItem[]): boolean {
  const badges = host.querySelectorAll<HTMLElement>('.counter-badge');
  if (badges.length !== items.length) return false;
  for (let i = 0; i < items.length; i++) {
    const badge = badges[i]!;
    const item = items[i]!;
    if (badge.dataset.counter !== item.id) return false;
    const val = badge.querySelector<HTMLElement>('.counter-val');
    if (!val) return false;
    if (val.textContent !== item.value) {
      val.textContent = item.value;
      applyCounterTone(badge, item.id, item.value);
      setTip(badge, counterTipText(item.id, t(`counter.${item.id}`), item.value));
    }
  }
  return true;
}

export function thinkLineText(): string | null {
  const game = liveState()?.game;
  const show = thinkLineShouldShow({
    showTimer: !!liveState()?.settings.showTimer,
    inGame: game?.inGame,
    result: game?.result,
    myThinkSec: game?.myThinkSec,
    oppThinkSec: game?.oppThinkSec,
  });
  if (!show || !game) return null;
  return fmt('counter.think', {
    my: formatMmSs(game.myThinkSec ?? 0),
    opp: formatMmSs(game.oppThinkSec ?? 0),
  });
}

export function fillFooterThink(foot: HTMLElement): void {
  const text = thinkLineText();
  if (!text) return;
  // class 保留 think-line：patchFooterThink 与既有选择器按它定位
  const pill = footPill('i-timer', text, 'think think-line');
  setTip(pill, text);
  foot.append(pill);
}

/** 跳过整面板重建时，只刷新思考时间这一行（每秒变，不进内容指纹） */
export function patchFooterThink(foot: HTMLElement): void {
  const text = thinkLineText();
  const el = foot.querySelector<HTMLElement>('.think-line');
  if (!text) {
    el?.remove();
    return;
  }
  if (el) {
    const span = el.querySelector('span');
    if (span && span.textContent !== text) {
      span.textContent = text;
      setTip(el, text);
    }
  } else {
    // 面板跳过重建期间思考时间从无到有：走创建逻辑补上节点
    fillFooterThink(foot);
  }
}

/**
 * §6.1 槽⑦「今日」胶囊：面上只放「今日 3-1」，
 * 战棋场均 / 吃鸡 / 前四 / 段位四项底栏放不下，一律进键值表提示。
 */
export function sessionFootPill(): HTMLElement | null {
  const st = liveState();
  const session = st?.session;
  if (!st?.settings.showSession || !session) return null;
  const pill = footPill(
    'i-matches',
    fmt('session.today', { w: session.wins, l: session.losses }),
    'today',
  );
  const rows: [string, string][] = [];
  if (session.bgAvgPlace != null) rows.push([tLabel('session.bgAvg'), String(session.bgAvgPlace)]);
  if (session.bgTop1 != null) rows.push([tLabel('session.bgTop1'), String(session.bgTop1)]);
  if (session.bgTop4 != null) rows.push([tLabel('session.bgTop4'), String(session.bgTop4)]);
  if (session.bgRatingDelta != null) {
    rows.push([
      tLabel('session.bgRating'),
      `${session.bgRatingDelta > 0 ? '+' : ''}${session.bgRatingDelta}`,
    ]);
  }
  if (rows.length)
    setTipKv(pill, rows, fmt('session.today', { w: session.wins, l: session.losses }));
  return pill;
}

export function metaForIds(ids: string[]): unknown {
  if (!liveState()?.metaStats) return null;
  const out: Record<string, MetaCardVM> = {};
  let any = false;
  for (const id of ids) {
    if (!id || out[id]) continue;
    const m = metaOf(id);
    if (m) {
      out[id] = m;
      any = true;
    }
  }
  return any ? out : null;
}

export function metaSourcesForIds(ids: string[]): unknown {
  const sourceMap = liveState()?.metaStatsSources;
  if (!sourceMap) return null;
  const out: Record<string, NonNullable<AppState['metaStatsSources']>[string]> = {};
  for (const id of ids) {
    if (!id || out[id]) continue;
    // 多键查找单源：shared/cardId.cardIdLookupKeys（D-17）
    let sources: NonNullable<AppState['metaStatsSources']>[string] | undefined;
    for (const key of cardIdLookupKeys(id)) {
      sources = sourceMap[key];
      if (sources) break;
    }
    if (sources) out[id] = sources;
  }
  return Object.keys(out).length > 0 ? out : null;
}

/** 两侧徽章上次渲染的 (id, value) 序列；null = 尚未渲染过 */
const lastCounterItems: { deck: CounterBadgeItem[] | null; opp: CounterBadgeItem[] | null } = {
  deck: null,
  opp: null,
};

/**
 * 跳过整面板重建时只刷新计数器徽章。
 * 计数器数值（含场攻、疲劳、亡语数等）一律不进面板内容指纹：
 * 徽章位于 .panel-body 之外，每帧在此独立刷新，面板 body 不读 counters。
 * O-07：按 (spec.id, value) 序列决策——全同则零 DOM 写零布局读；只有数值变则原位改 .counter-val；
 * 集合变才整建。语言切换（lang）会经面板整建路径连带重建徽章文案（见下）。
 */
export function patchCounters(): { deck: boolean; opp: boolean } {
  const changed = { deck: false, opp: false };
  const lang = liveState()?.lang ?? '';
  const patchHost = (
    hostId: 'deck-counters' | 'opp-counters',
    side: 'mine' | 'opp',
    key: 'deck' | 'opp',
  ) => {
    const host = document.getElementById(hostId);
    if (!host) return;
    const items = visibleCounters(side);
    let plan = countersPatchPlan(lastCounterItems[key], items);
    // 徽章标签 / tooltip 随语言：语言切换时强制整建
    if (plan !== 'rebuild' && host.dataset.lang !== lang) plan = items.length ? 'rebuild' : plan;
    // 「+N」展开 / 收起、锁定态切换都会改变可见枚数：与集合变化同等对待
    const shown = counterShownCount(items.length, key);
    if (plan !== 'rebuild' && host.dataset.shown !== String(shown)) plan = 'rebuild';
    if (plan === 'none') return;
    if (plan === 'values' && patchCounterValues(host, items.slice(0, shown))) {
      lastCounterItems[key] = items;
      // 数值变宽可能改变换行：只在真的改了数值时各测一次高度
      const h = host.offsetHeight;
      syncCounterMore(host, items.length, shown, key);
      if (
        counterHostNeedsRefit(
          { count: Number(host.dataset.count ?? -1), height: Number(host.dataset.h) },
          { count: items.length, height: h },
        )
      ) {
        host.dataset.h = String(h);
        host.dataset.count = String(items.length);
        changed[key] = true;
      }
      return;
    }
    renderCounterItems(host, items, key);
    host.dataset.lang = lang;
    lastCounterItems[key] = items;
    // 集合变化（含首帧）：徽章增减会改变内容区可用高度，交给 refit
    host.dataset.h = String(host.offsetHeight);
    host.dataset.count = String(items.length);
    changed[key] = true;
  };
  if (ui.soloPanel !== 'opp') patchHost('deck-counters', 'mine', 'deck');
  if (ui.soloPanel !== 'deck') patchHost('opp-counters', 'opp', 'opp');
  return changed;
}

/** 比例坐标非法（像素值误入）只告警一次，避免每帧刷屏 */
const ratioPosWarned = new WeakSet<HTMLElement>();

/** 遮罩贴片定位：位置为屏幕比例（0–1，OverlayRatioPos），-1 用默认；夹紧到视口内 */
export function positionMaskTile(
  el: HTMLElement,
  pos: OverlayRatioPos | undefined,
  def: OverlayRatioPos,
): void {
  // 比例/像素换算单源：shared/overlay.maskTileRatio / maskTilePixel；>1 不再静默回退而是告警（O-12）
  const state = ratioPosState(pos);
  if (state === 'invalid' && !ratioPosWarned.has(el)) {
    ratioPosWarned.add(el);
    console.warn('[overlay] ratio position out of range (pixel value stored?):', el.id, pos);
  }
  // 非法（像素值误入）整体回退默认，不做单轴混用
  const { x: xr, y: yr } = maskTileRatio(state === 'ratio' ? pos : undefined, def);
  el.style.left = `${maskTilePixel(xr, innerWidth, 48)}px`;
  el.style.top = `${maskTilePixel(yr, innerHeight, 24)}px`;
}

/**
 * 主播模式遮罩贴片：
 * - 主贴片盖 VS 加载画面对手名区域；默认档对局开始约 20 秒后收起，常驻档整局显示；
 * - 战棋贴片盖左侧排行榜名字浮窗区域，战棋对局内整局显示（跟随 streamerMode 开关）；
 * - overlayPreview 预览时两块都显示，便于拖拽定位。
 */
export function renderStreamerMasks(): void {
  if (!ui.streamerMask || !ui.streamerMaskBg || !liveState()) return;
  const s = liveState()!.settings;
  const inGame = liveState()!.game.inGame;
  const enabled = !ui.soloPanel && s.overlayEnabled && !!s.streamerMode;
  const preview = !inGame && !!s.overlayPreview;
  const now = Date.now();
  const withinWindow = streamerMaskWithinWindow(streamerMaskGameStart, now);
  const showMain = streamerMaskMainVisible({
    enabled,
    preview,
    inGame,
    always: !!s.streamerMaskAlways,
    withinWindow,
  });
  const showBg = streamerMaskBgVisible({ enabled, preview, inGame, hasBg: !!liveState()!.bg });
  ui.streamerMask.classList.toggle('hidden', !showMain);
  ui.streamerMaskBg.classList.toggle('hidden', !showBg);
  // 默认档：窗口期内挂一只到期重绘的定时器把遮罩收起（render 自愈重挂，幂等）
  if (showMain && inGame && !s.streamerMaskAlways && !streamerMaskTimer) {
    const left = streamerMaskTimerDelay(streamerMaskGameStart, now);
    streamerMaskTimer = setTimeout(() => {
      streamerMaskTimer = null;
      ui.scheduleRender();
    }, left);
  }
  if (!showMain && !showBg) {
    lastStreamerFp = '';
    return;
  }
  const fp = contentFp({ lang: liveState()!.lang });
  if (fp !== lastStreamerFp) {
    lastStreamerFp = fp;
    ui.streamerMask.textContent = tOr('overlay.yourOpponent', 'Your Opponent');
    ui.streamerMaskBg.textContent = t('overlay.opponent');
    const tip = tOr('overlay.streamerMaskTip', '');
    setTip(ui.streamerMask, tip);
    setTip(ui.streamerMaskBg, tip);
  }
  // 位置每次渲染都应用（开销小），窗口 resize 后按比例自动跟随
  if (showMain) positionMaskTile(ui.streamerMask, s.overlayPosStreamerMask, STREAMER_MASK_DEF);
  if (showBg) positionMaskTile(ui.streamerMaskBg, s.overlayPosStreamerMaskBg, STREAMER_MASK_BG_DEF);
}
