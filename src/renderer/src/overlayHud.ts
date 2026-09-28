/**
 * 悬浮层 HUD：奥秘/墓地/计数器/主播遮罩。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt, tOr, isArenaGameType } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import type { CardRowOpts, RowMark } from './shared/cardRow.js';
import { metaOf, turnTimerTone, turnProgressPct } from './overlayMath.js';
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
  heroPowerAutoVisible,
  manaCrystalLine,
  maskTilePixel,
  maskTileRatio,
  menagerieAutoVisible,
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
  bgSessionBucket,
  sessionPillFace,
  type CounterBadgeItem,
  type SessionPillFace,
  type TurnTimerTone,
} from '../../shared/overlay.js';
import { shouldShowCounter, counterSideAvailable } from '../../shared/counters.js';
import { setTip, setTipKv } from './ui/tip.js';
import { isPointerHeld, resolvePendingPos } from './overlayFrame.js';
import { refocusKey } from './shared/dom.js';
import { hideTextPop, showTextPop } from './shared/cardPop.js';
import {
  addMarks,
  chevronize,
  footPill,
  icon,
  shape,
  type ShapeTone,
} from './overlayConstructed/ui.js';
import {
  buildSecretCandidateRow,
  buildSecretKnownRow,
  type SecretRowDeps,
} from './overlayConstructed/secretRows.js';
import { cardIdLookupKeys } from '../../shared/cardId.js';
import {
  streamerMaskBgVisible,
  streamerMaskGameStartAction,
  streamerMaskMainVisible,
  streamerMaskTimerDelay,
  streamerMaskWithinWindow,
} from '../../shared/streamer.js';
import { isBattlegroundsType } from '../../shared/matches.js';
import type {
  GravePoolBadgeVM,
  GravePoolsVM,
  OverlayRatioPos,
} from '../../shared/contract/index.js';

interface OverlayHudHost {
  soloPanel: string | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  api: OverlayApi;
  render(): void;
  scheduleRender(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  bindOverlayFold(head: HTMLElement, key: string): void;
  overlayFold: Record<string, boolean>;
  tEnum(prefix: string, raw?: string): string;
  streamerMask: HTMLElement | null;
  streamerMaskBg: HTMLElement | null;
  positionMask?(el: HTMLElement, pos: OverlayRatioPos | undefined, def: OverlayRatioPos): void;
}

let ui: OverlayHudHost;
/** §6.2：生命低于此值时生命胶囊转 err 态并补 ▼ 形状 */
const HP_LOW_THRESHOLD = 15;
let graveMineCollapsed = false;
let graveOppCollapsed = false;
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
function demoSecrets(): SecretVM {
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
  // 竞技场局：候选按本赛季竞技场池收（B2-05，CardPoolFormat::Arena；只有「生成」的奥秘才放宽），
  // 标题追加「(竞技场池)」小注，说明候选口径与天梯不同（IR-F-11：旧注「(全卡池)」已不成立）
  let secretsTitle = `${t('overlay.secrets')} ×${sec.count}`;
  if (preview) secretsTitle += ` ${t('overlay.secretsDemoNote')}`;
  else if (isArenaGameType(liveState()?.game.gameType)) {
    secretsTitle += ` ${t('overlay.secretsArenaNote')}`;
  }
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = secretsTitle;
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
  // 行构建与交互单源 overlayConstructed/secretRows（IR-F-21：与普通模式贴屏浮窗同一套）；
  // 面板行由悬停委托出大图，不挂右键
  const deps: SecretRowDeps = {
    mkRow: (opts) => ui.mkRow(opts),
    makeKeyboardClickable: (el) => ui.makeKeyboardClickable(el),
    toggleSecret: (cardId) => ui.api.toggleSecret(cardId),
  };
  for (const k of sec.known ?? []) wrap.append(buildSecretKnownRow(k, deps));
  for (const c of sortSecretCandidates(sec.candidates)) {
    wrap.append(buildSecretCandidateRow(c, deps));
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
    const row = ui.mkRow({ cost: e.cost, name: e.name, right, cardId: e.cardId });
    // 任务达成（progress ≥ total）：进度数字本身读不出「已经成了」——
    // 右端计数走 .cnt.best 的 ok 色，并补一枚 i-ok-f（形状通道，不只靠颜色）
    if (e.kind === 'quest' && (e.progress ?? 0) >= (e.total ?? 0) && (e.total ?? 0) > 0) {
      row.dataset.questDone = '1';
      row.querySelector('.cnt')?.classList.add('best');
      addMarks(row, ['i-ok-f']);
    }
    wrap.append(row);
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
      handSize?: number;
      deckCount?: number;
      secretCount?: number;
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
    // NEW-overlay-02：牌库排在手牌前面（DOM 次序即让位次序，见 components-overlay.css 的
    // `.hud-pills` 注释）——手牌数在悬浮层里还有一处备份（对手手牌标记数得出实际张数），放不下时
    // 用户自己数得出来；牌库数在 IR2-F-19 去掉底栏兜底之后没有任何别的可见出口，头部一放不下
    // 就彻底看不见，只剩胶囊组整体的键值表 tooltip。放不下时先让手牌让位。
    if (opts.deckCount != null) {
      const text = `${t('overlay.deckCount')} ${opts.deckCount}`;
      pills.push({
        cls: 'deck',
        iconId: 'i-deck',
        text,
        tip: [[t('overlay.deckCount'), String(opts.deckCount)]],
      });
    }
    if (opts.handSize != null) {
      const text = `${t('overlay.handCount')} ${opts.handSize}`;
      pills.push({
        cls: 'hand',
        iconId: 'i-hand',
        text,
        tip: [[t('overlay.handCount'), String(opts.handSize)]],
      });
    }
    if (opts.secretCount != null) {
      const text = `${t('overlay.secrets')} ${opts.secretCount}`;
      pills.push({
        cls: 'secret',
        iconId: 'i-secret',
        text,
        tip: [[t('overlay.secrets'), String(opts.secretCount)]],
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
    // 攻 / 法伤 / 法力与我方对称：对手英雄有武器或受了法伤 buff 时，
    // 「他这回合能打出多少」正是决定我方留不留嘲讽的那个数，只给我方一侧等于让人自己去数水晶
    atk: g?.oppHeroAtk,
    spellPower: g?.oppSpellPower,
    mana: g?.oppMana,
    manaMax: g?.oppManaMax ?? liveState()?.counters?.oppMaxResources,
    handSize: liveState()?.opp.handSize,
    deckCount: liveState()?.opp.deckCount,
    // SecretVM 缺省表示当前没有权威奥秘数据；此时不把未知伪装成 0。
    secretCount: liveState()?.secrets?.count,
  });
}

/** 墓地机制池徽章规格：键表来自 shared GRAVE_POOL_KEYS（单源，O-18） */
const GRAVE_POOL_SPECS: readonly { key: (typeof GRAVE_POOL_KEYS)[number]; locale: string }[] =
  GRAVE_POOL_KEYS.map((key) => ({ key, locale: `grave.pool.${key}` }));

const EMPTY_CARD_IDS: ReadonlySet<string> = new Set<string>();

/**
 * 机制池的 cardId 集合，供阵亡行挂标记。该侧没有池数据时返回空集合让 `has()` 恒假，
 * 调用处不必再写一次判断。
 */
function gravePoolCardIds(pool: GravePoolBadgeVM | undefined): ReadonlySet<string> {
  if (!pool?.cards?.length) return EMPTY_CARD_IDS;
  return new Set(pool.cards.map((c) => c.cardId));
}

/**
 * 按 side 取机制池（契约 2）：我方读 `grave.pools`，对手读 `grave.oppPools`。
 * 两侧此后走同一套徽章 + 行内标记渲染——对手墓地的「可复活 / 亡语 / 鱼人」
 * 与我方一样是要当场算的牌，没有理由只给一侧。
 */
function gravePoolsOf(side: 'mine' | 'opp'): GravePoolsVM | undefined {
  const grave = liveState()?.grave;
  return side === 'mine' ? grave?.pools : grave?.oppPools;
}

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
  head.setAttribute('aria-expanded', String(!collapsed));
  head.dataset.focusKey = `fold:grave:${side}`;
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    if (side === 'mine') graveMineCollapsed = !graveMineCollapsed;
    else graveOppCollapsed = !graveOppCollapsed;
    // 整面板重建会换掉这枚标题：焦点在它身上就按键聚焦新节点（UI-10）
    const keep = document.activeElement === head;
    ui.render();
    if (keep && !head.isConnected) refocusKey(document, `fold:grave:${side}`);
  });
  wrap.append(head);

  // 机制池徽章（可复活 / 亡语 / 鱼人）；两侧同一套，仅 N>0 显示
  const pools = gravePoolsOf(side);
  if (pools) {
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
    const died = cards.filter((c) => c.kind === 'died');
    const discarded = cards.filter((c) => c.kind === 'discarded');
    const milled = cards.filter((c) => c.kind === 'milled');
    // 机制池不再各铺一遍子列表（resurrect 池 = 全部阵亡随从，逐池铺会让每只随从至少
    // 出现两次、亡语鱼人四次）。改为一只随从只列一次，池归属退化成行内标记 + 区头徽章。
    const deathrattleIds = gravePoolCardIds(pools?.deathrattle);
    const murlocIds = gravePoolCardIds(pools?.murloc);
    for (const c of died) {
      const marks: RowMark[] = [];
      if (deathrattleIds.has(c.cardId)) {
        marks.push({ id: 'i-skull', label: t('grave.mark.deathrattle') });
      }
      if (murlocIds.has(c.cardId)) marks.push({ id: 'i-tribe', label: t('grave.mark.murloc') });
      wrap.append(
        ui.mkRow({
          cost: c.cost,
          name: c.name,
          right: timesCountLabel(c.count),
          cardId: c.cardId,
          marks: marks.length ? marks : undefined,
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
  if (!el && !bar) return;
  const g = liveState()?.game;
  const setBar = (pct: number): void => {
    if (!bar) return;
    // 只写 --p：进度条的 transform 由 CSS 读这个自定义属性（双份样式并存期曾内联 transform
    // 与 --p 同写，收口后内联值会压住 CSS，留一份即可）
    bar.style.setProperty('--p', turnProgressScale(pct).toFixed(4));
  };
  if (!g?.inGame) {
    if (el) {
      el.replaceChildren();
      delete el.dataset.shape;
      delete el.dataset.sig;
    }
    setBar(0);
    for (const cls of ['warn', 'rope']) {
      setClassIfChanged(track, cls, false);
      setClassIfChanged(el, cls, false);
    }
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
    const lang = liveState()?.lang ?? '';
    // IR2-H-17 / R7-X2：只在结构（有没有对局钟 / 回合钟、语言）变了时重建子节点；每秒只改已有文字节点的
    // nodeValue——那是 characterData 变更，不在矩形上报的 MutationObserver 观察范围内（tauri/api.ts
    // observe()）。此前每秒 replaceChildren() 产生 childList 记录，每跳一秒触发一轮整表矩形重采。
    const shape = `${matchText ? 'm' : ''}${turnText ? 't' : ''}|${lang}`;
    if (el.dataset.shape !== shape) {
      el.dataset.shape = shape;
      el.replaceChildren();
      el.classList.add('turn-elapsed');
      if (matchText) {
        const m = document.createElement('span');
        m.dataset.part = 'match';
        m.append(document.createTextNode(''));
        el.append(m);
      }
      if (turnText) {
        el.append(icon('i-timer'));
        const c = document.createElement('span');
        c.dataset.part = 'turn';
        c.append(document.createTextNode(''));
        el.append(c);
      }
    }
    const setPart = (part: string, text: string): void => {
      const node = el.querySelector(`[data-part="${part}"]`)?.firstChild;
      if (node && node.nodeValue !== text) node.nodeValue = text;
    };
    setPart('match', matchText);
    setPart('turn', turnText);
    const sig = `${matchText}|${lang}`;
    if (el.dataset.sig !== sig) {
      el.dataset.sig = sig;
      const rows: [string, string][] = [];
      // 「对局 {t}」模板去掉占位符即得标签，不新增文案键
      if (matchText) rows.push([tLabel('overlay.matchClock', 't'), matchText]);
      rows.push([t('overlay.turnRope'), `${TURN_BUDGET_SEC}s`]);
      setTipKv(el, rows, t('overlay.turnBudgetTip'));
    }
    setClassIfChanged(el, 'warn', tone === 'warn');
    setClassIfChanged(el, 'rope', tone === 'rope');
  }
  setClassIfChanged(track, 'warn', tone === 'warn');
  setClassIfChanged(track, 'rope', tone === 'rope');
}

/**
 * 只在状态真变了时才动 class（R7-X2）：秒表每秒都会走到这里，`classList.toggle(x, force)` 在状态不变时
 * 按规范不写属性，但并非每个 DOM 实现都守这一条（happy-dom 会照写），一写就是一条 `class` 属性记录，
 * 矩形上报的 MutationObserver 会因此每秒整表重采。先比对再写，各实现行为一致。
 */
function setClassIfChanged(node: Element | null, cls: string, on: boolean): void {
  if (node && node.classList.contains(cls) !== on) node.classList.toggle(cls, on);
}

/**
 * 带占位符的文案模板 → 键值表用的「键」（如「对局 {t}」→「对局」）。
 * 只为复用既有文案键，不新增 i18n 键（§10）。
 */
function tLabel(key: string, ph = 'n'): string {
  const raw = t(key);
  // 「Top 4 ×{n}」这类行内短句（IR2-F-21）：作键值表的键时去掉尾部 ×
  const label = raw
    .replaceAll(`{${ph}}`, '')
    .replace(/\s*×\s*$/, '')
    .trim();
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
 * 计数徽章规格（表驱动）。id 与 SPECIAL_COUNTER_IDS 同表——src/test/sharedModules.test「IR-G3-02 ②」
 * 扫描每个 `id: 'x'` 字面量与 cardCounter / synergyCounter 首参，要求每个 id 恰好登记一次；
 * tone 与设置页分节由 rendererR5Units.test「IR-E-04」对拍。value 返回 null = 该侧无数据（连 Always 也隐藏）。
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
    // 协同门控接上 `my/oppAbyssalSynergy`：这两个字段一直由主进程算、却没有任何读者，
    // 于是 abyssalCurse 是全部 40 余项卡牌计数里唯一不看协同的一项（Firestone 同名计数
    // 有 `cards` 门控）。`value` 仍在缺 TAG 时返回 null 整侧隐藏，所以协同只能让
    // 「已有标签但当前为 0」的那一侧亮出来，不会凭空造一个 0（abyssalAutoVisible 的顾虑）。
    auto: (c, s, x) =>
      abyssalAutoVisible(s === 'mine' ? c.myAbyssalCurse : c.oppAbyssalCurse, x.bg) ||
      synergyOnlyAuto(x.bg, flag(c, s, 'myAbyssalSynergy', 'oppAbyssalSynergy')),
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
  // ---- 2025–26 新机制（B2-21）：字段缺省即 0 / 空 / false，num / flag 已按缺省读 ----
  cardCounter('herald', 'card', 'myHerald', 'oppHerald', 'myHeraldSynergy', 'oppHeraldSynergy'),
  {
    id: 'kindred',
    tone: 'tribe',
    // 上一回合打出的种族 + 施放的学派：同种族 / 同学派的延系牌本回合激活
    value: (c, s) => {
      const races = (s === 'mine' ? c.myKindredRaces : c.oppKindredRaces) ?? [];
      const schools = (s === 'mine' ? c.myKindredSchools : c.oppKindredSchools) ?? [];
      const parts = [
        ...races.map((r) => ui.tEnum('race', r)),
        ...schools.map((k) => ui.tEnum('school', k)),
      ];
      return parts.length > 0 ? parts.join(' ') : '0';
    },
    auto: (c, s, x) => synergyOnlyAuto(x.bg, flag(c, s, 'myKindredSynergy', 'oppKindredSynergy')),
  },
  cardCounter(
    'rafaam',
    'card',
    'myRafaam',
    'oppRafaam',
    'myRafaamSynergy',
    'oppRafaamSynergy',
    (v) => `${v}/9`,
  ),
];

/** 计数徽章：色调点 + 标签 + 数值；悬停出解释文案（counterTip.*） */
/**
 * §6.6 / §0.1 #6：计数徽章默认中性（`--tone-text` 不上色、无形状）；
 * 只有「值本身带语义」的两种情况才上色并补形状——疲劳即将致命（err ▼）、进度达成（ok ▲）。
 */
/**
 * 徽章的语义上色。`deckLeft` 是**本侧**牌库剩余（CounterBadgeItem 带过来）：
 * 疲劳危险色要按各自的牌库判断，此前两侧都读我方 `deck.totalRemaining`，
 * 我方牌库见底时对手那枚疲劳徽章也跟着红一片。
 *
 * 这里没有 quest 分支：计数器表（COUNTER_SPECS）里没有 id 含 quest 的项，
 * 任务进度是持续物行（EffectVM.kind==='quest'）的事，见 effectsSection。
 */
function counterSemantics(
  id: string,
  value: string,
  deckLeft?: number,
): { cls?: 'good' | 'bad'; tone?: ShapeTone } {
  if (id === 'fatigue') {
    const left = deckLeft ?? 99;
    const dmg = Number(value);
    if (Number.isFinite(dmg) && (dmg > 1 || left <= 3)) return { cls: 'bad', tone: 'bad' };
  }
  return {};
}

function counterTipText(id: string, label: string, value: string): string {
  return counterBadgeTitle(label, value, tOr(`counterTip.${id}`, ''));
}

/** 计数器详情复用唯一 #card-pop；dataset 让原位数值 patch 后监听器读取最新文案。 */
export function syncCounterTextPop(el: HTMLElement, title: string, body: string): void {
  el.dataset.popTitle = title;
  el.dataset.popBody = body;
  if (el.dataset.popBound === '1') return;
  el.dataset.popBound = '1';
  el.addEventListener('mouseenter', () =>
    showTextPop(el.dataset.popTitle ?? '', el.dataset.popBody ?? '', el),
  );
  el.addEventListener('mouseleave', () => hideTextPop());
}

/** 徽章上色 / 形状 / 零值降级的统一落点（整建与原位 patch 共用） */
function applyCounterTone(el: HTMLElement, id: string, value: string, deckLeft?: number): void {
  const { cls, tone } = counterSemantics(id, value, deckLeft);
  el.classList.toggle('good', cls === 'good');
  el.classList.toggle('bad', cls === 'bad');
  el.classList.toggle('zero', value === '0');
  const old = el.querySelector('.shape');
  if (old) old.remove();
  if (tone) el.append(shape(tone));
}

function counterBadge(spec: CounterSpec, value: string, deckLeft?: number): HTMLElement {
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
  el.dataset.deckLeft = String(deckLeft ?? '');
  applyCounterTone(el, spec.id, value, deckLeft);
  const detail = counterTipText(spec.id, label, value);
  setTip(el, detail);
  syncCounterTextPop(el, label, detail);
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
    out.push({ id: spec.id, value, deckLeft: ctx.deckLeft });
  }
  return out;
}

/** §6.6 默认最多 6 枚，其余进「+N」；锁定穿透或用户展开后全显 */
const COUNTER_MAX_SHOWN = 6;
const countersExpanded: Record<'deck' | 'opp', boolean> = { deck: false, opp: false };
/** 上次看到的本局键（matchStartedAt|inGame）：换局就把「展开」复位（IR2-F-13 跨局复位） */
let countersMatchKey = '';

function syncCountersExpandedForMatch(): void {
  const g = liveState()?.game;
  const key = `${g?.matchStartedAt ?? 0}|${g?.inGame ? 1 : 0}`;
  if (key === countersMatchKey) return;
  countersMatchKey = key;
  countersExpanded.deck = false;
  countersExpanded.opp = false;
}

function counterShownCount(total: number, key: 'deck' | 'opp'): number {
  if (countersExpanded[key]) return total;
  if (liveState()?.settings.clickThroughLocked) return total;
  return Math.min(total, COUNTER_MAX_SHOWN);
}

/** 溢出按钮是 HTML 里的常驻节点（`#deck-counter-more`），重建徽章时不能被清掉 */
function counterMoreBtn(host: HTMLElement): HTMLElement | null {
  return host.querySelector<HTMLElement>('.counter-more');
}

/**
 * 「+N」/「收起」开关（IR2-F-13）：展开后按钮留着、文案换成「收起」，再点回到 6 枚。此前展开后
 * `hidden = 0` 按钮被判「无溢出」隐藏，本会话再也收不回（状态还跨局保留）。锁定态本就全显、点不到，
 * 那时不出按钮。
 */
function syncCounterMore(
  host: HTMLElement,
  total: number,
  shown: number,
  key: 'deck' | 'opp',
): void {
  const btn = counterMoreBtn(host);
  if (!btn) return;
  const hidden = total - shown;
  const collapsible =
    hidden <= 0 &&
    countersExpanded[key] &&
    total > COUNTER_MAX_SHOWN &&
    !liveState()?.settings.clickThroughLocked;
  btn.classList.toggle('hidden', hidden <= 0 && !collapsible);
  btn.classList.toggle('expanded', collapsible);
  if (hidden <= 0 && !collapsible) return;
  const label = collapsible ? t('overlay.countersCollapse') : `+${hidden}`;
  btn.textContent = label;
  setTip(btn, label);
  btn.setAttribute('aria-expanded', String(collapsible));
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
    const badge = counterBadge(spec, item.value, item.deckLeft);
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
    // deckLeft 不上屏但决定上色：值没变也要重涂一次（疲劳危险色随本侧牌库）
    if (val.textContent !== item.value || badge.dataset.deckLeft !== String(item.deckLeft ?? '')) {
      val.textContent = item.value;
      badge.dataset.deckLeft = String(item.deckLeft ?? '');
      applyCounterTone(badge, item.id, item.value, item.deckLeft);
      const label = t(`counter.${item.id}`);
      const detail = counterTipText(item.id, label, item.value);
      setTip(badge, detail);
      syncCounterTextPop(badge, label, detail);
    }
  }
  return true;
}

function thinkLineText(): string | null {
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
 * 「今日」胶囊的面文案（IR-H2-04）：有非战棋局写「今日 3-1」；当天只打了战棋时 W-L 走空态，
 * 写「今日战棋 3.5 · 前四 60%」（Duo「今日 Duo 2.3 · 前二 67%」）。
 */
function sessionPillText(face: SessionPillFace): string {
  if (face.kind === 'wl') return fmt('session.today', { w: face.w, l: face.l });
  const avg = face.avg != null ? face.avg.toFixed(1) : '—';
  const rate = face.rate != null ? `${face.rate}%` : '—';
  return face.kind === 'duo'
    ? fmt('session.todayDuo', { avg, rate })
    : fmt('session.todayBg', { avg, rate });
}

const signedText = (n: number): string => `${n > 0 ? '+' : ''}${n}`;

/**
 * §6.1 槽⑦「今日」胶囊：面上只放「今日 3-1」，
 * 战棋场均 / 吃鸡 / 前四 / 段位四项底栏放不下，一律进键值表提示。
 *
 * IR-H2-04：W-L 只算非战棋局（宿主 SessionRecapVM 已按新口径）；当天只打了战棋时面上改写战棋的
 * 场均名次 + 前四率（sessionPillFace）。键值表按 bgSessionBucket 选单人 / Duo 桶，末尾补前四率
 *（Duo 前二率）与样本局数。IR-F-13：今日会话在卡组面板里仍只有这一处出口。
 */
export function sessionFootPill(): HTMLElement | null {
  const st = liveState();
  const session = st?.session;
  if (!st?.settings.showSession || !session) return null;
  const face = sessionPillFace(session, st.game.gameType);
  if (!face) return null;
  const faceText = sessionPillText(face);
  const pill = footPill('i-matches', faceText, 'today');
  const rows: [string, string][] = [];
  const duo = bgSessionBucket(session, st.game.gameType) === 'duo';
  if (duo) {
    const games = session.bgDuoGames ?? 0;
    if (session.bgDuoAvgPlace != null)
      rows.push([tLabel('session.duoAvg'), String(session.bgDuoAvgPlace)]);
    if (session.bgDuoTop1 != null)
      rows.push([tLabel('session.duoTop1'), String(session.bgDuoTop1)]);
    if (session.bgDuoTop2 != null) {
      rows.push([tLabel('session.duoTop2'), String(session.bgDuoTop2)]);
      if (games > 0)
        rows.push([
          t('session.metric.duoTop2'),
          `${Math.round((session.bgDuoTop2 / games) * 100)}%`,
        ]);
    }
    if (session.bgDuoRatingDelta != null)
      rows.push([tLabel('session.duoRating'), signedText(session.bgDuoRatingDelta)]);
    if (games > 0) rows.push([t('matches.bgGames'), String(games)]);
  } else {
    const games = session.bgGames ?? 0;
    if (session.bgAvgPlace != null)
      rows.push([tLabel('session.bgAvg'), String(session.bgAvgPlace)]);
    if (session.bgTop1 != null) rows.push([tLabel('session.bgTop1'), String(session.bgTop1)]);
    if (session.bgTop4 != null) {
      rows.push([tLabel('session.bgTop4'), String(session.bgTop4)]);
      if (games > 0)
        rows.push([t('session.metric.bgTop4'), `${Math.round((session.bgTop4 / games) * 100)}%`]);
    }
    if (session.bgRatingDelta != null)
      rows.push([tLabel('session.bgRating'), signedText(session.bgRatingDelta)]);
    if (games > 0) rows.push([t('matches.bgGames'), String(games)]);
  }
  if (rows.length) setTipKv(pill, rows, faceText);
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
  syncCountersExpandedForMatch();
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
function positionMaskTile(
  el: HTMLElement,
  pos: OverlayRatioPos | undefined,
  def: OverlayRatioPos,
): void {
  // 拖动中不回写；松手后到回显之前用已提交的比例坐标，不闪回旧位（UI-04）
  if (isPointerHeld(el)) return;
  pos = resolvePendingPos(el, pos);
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
