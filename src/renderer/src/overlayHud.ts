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
  CEASELESS_BASE_COST,
  GRAVE_POOL_KEYS,
  NAGA_GIANT_BASE_COST,
  counterBadgeTitle,
  countersPatchPlan,
  ratioPosState,
  turnProgressScale,
  turnTickDelayMs,
  turnTimerShouldRun,
  type CounterBadgeItem,
} from '../../shared/overlay.js';
import { streamerMaskGameStartAction } from '../../shared/streamer.js';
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
let graveMineCollapsed = true;
let graveOppCollapsed = true;
/** 回合秒表：对齐整秒边界的 setTimeout 链（O-16），局外不空跑 */
let turnElapsedTimer: ReturnType<typeof setTimeout> | null = null;
const STREAMER_MASK_SHOW_MS = 20_000;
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

/** 本地 meta 查询（CORE_ 归一化，与 archetypes.lookupCoreVan 同口径） */
type MetaCardVM = NonNullable<AppState['metaStats']>[string];

/** 奥秘助手区块（左键排除/恢复） */
/** 预览模式的奥秘演示数据（不在对局中且开了预览时展示，便于确认样式与位置） */
/** 演示奥秘 ID 与 overlayCounters.DEMO_SECRET_IDS 同口径（不新造） */
export function demoSecrets(): SecretVM {
  return {
    count: 1,
    candidates: [
      { cardId: 'CORE_EX1_294', name: t('overlay.secretsDemoMirror'), cost: 3, possible: true },
      { cardId: 'CORE_EX1_289', name: t('overlay.secretsDemoBarrier'), cost: 3, possible: true },
      { cardId: 'CORE_LOOT_101', name: t('overlay.secretsDemoRunes'), cost: 3, possible: false },
    ],
  };
}

export function secretSection(): HTMLElement | null {
  if (!liveState()) return null;
  const preview =
    !liveState()!.game.inGame && liveState()!.settings.overlayPreview && !liveState()!.secrets; // 与 overlayCounters.secretsUseDemo 同口径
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
  // 与 overlayCounters.secretPossibleCount 同口径：可能 x / 总 y
  const possibleN = sec.candidates.filter((c) => c.possible).length;
  if (sec.candidates.length > 0) {
    const cnt = document.createElement('span');
    cnt.className = 'sep-count';
    cnt.textContent = fmt('overlay.secretsPossible', { x: possibleN, y: sec.candidates.length });
    head.append(cnt);
  }
  head.title = t('overlay.secretHint');
  ui.bindOverlayFold(head, 'secrets');
  wrap.append(head);
  if (ui.overlayFold.secrets) return wrap;
  for (const k of sec.known ?? []) {
    const row = ui.mkRow({ cost: k.cost, name: `✓ ${k.name}`, right: '', cardId: k.cardId });
    row.classList.add('secret-row', 'secret-known');
    row.title = t('overlay.secretConfirmed');
    wrap.append(row);
  }
  // 与 overlayCounters.sortSecretCandidates 同口径：可能的在前、已排除沉底
  const ordered = [
    ...sec.candidates.filter((c) => c.possible),
    ...sec.candidates.filter((c) => !c.possible),
  ];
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
      chip.textContent = '✋';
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
        chip.textContent = '?';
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
    row.title = tips.join('\n');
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
  const list = side === 'mine' ? liveState()?.gameChangers?.mine : liveState()?.gameChangers?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: string = side === 'mine' ? 'gcMine' : 'gcOpp';
  const wrap = document.createElement('div');
  wrap.className = 'effects-block game-changers-block';
  const head = document.createElement('div');
  head.className = 'sep effects-head';
  head.textContent = `${ui.overlayFoldMark(foldKey)} ${t('overlay.gameChangers')}`;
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
  head.textContent = `${ui.overlayFoldMark(foldKey)} ${t('overlay.effects')}`;
  ui.bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (ui.overlayFold[foldKey]) return wrap;
  for (const e of list) {
    const right =
      e.kind === 'quest'
        ? fmt('overlay.questProgress', { x: e.progress ?? 0, y: e.total ?? 0 })
        : e.kind === 'weapon'
          ? (() => {
              const dur =
                e.durability != null ? Math.max(0, e.durability - (e.damage ?? 0)) : undefined;
              if (e.atk != null && dur != null) return `${e.atk}/${dur}`;
              if (e.atk != null) return String(e.atk);
              if (dur != null) return fmt('overlay.weaponDurability', { n: dur });
              return '';
            })()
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
  head.textContent = `${ui.overlayFoldMark(foldKey)} ${t(side === 'mine' ? 'overlay.playOrderMine' : 'overlay.playOrderOpp')}`;
  ui.bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (ui.overlayFold[foldKey]) return wrap;
  for (const m of list) {
    const atkHp = m.atk != null || m.health != null ? `${m.atk ?? '?'}/${m.health ?? '?'}` : '';
    const marks = [
      m.taunt ? t('overlay.boardTaunt') : '',
      m.divineShield ? t('overlay.boardShield') : '',
      m.poisonous ? t('overlay.boardPoison') : '',
      m.reborn ? t('overlay.boardReborn') : '',
      m.windfury ? t('overlay.boardWindfury') : '',
      m.stealth ? t('overlay.boardStealth') : '',
      m.frozen ? t('overlay.boardFrozen') : '',
      m.dormant ? t('overlay.boardDormant') : '',
      m.lifesteal ? t('overlay.boardLifesteal') : '',
      m.silenced ? t('overlay.boardSilence') : '',
      m.immune ? t('overlay.boardImmune') : '',
      m.cantAttack ? t('overlay.boardCantAttack') : '',
    ].filter(Boolean);
    const titan = m.titanUsed != null ? fmt('overlay.titanAbilities', { n: m.titanUsed }) : '';
    const rightBits = [
      atkHp ? `${atkHp} #${m.playIndex}` : `#${m.playIndex}`,
      titan,
      ...marks,
    ].filter(Boolean);
    const row = ui.mkRow({
      cost: m.cost,
      name: m.name,
      right: rightBits.join(' '),
      cardId: m.cardId,
    });
    if (marks.length || titan) row.title = rightBits.join(' · ');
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
      row.title = c.wrN
        ? fmt('overlay.discoverWrSample', { n: Math.round(wr), s: c.wrN })
        : fmt('overlay.discoverWr', { n: Math.round(wr) });
    }
    wrap.append(row);
  }
  return wrap;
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
      el.textContent = '';
      el.removeAttribute('title');
      // 清掉签名：下一局同值胶囊才会重新渲染
      delete el.dataset.sig;
      return;
    }
    // 与 overlayCounters.heroHudLine 同口径的文本，拆成胶囊：生命(+护甲) / 攻 / 法伤 / 法力
    const pills: { cls: string; text: string; tip: string }[] = [];
    if (opts.hp != null) {
      const armor = opts.armor ?? 0;
      pills.push({
        cls: 'hp',
        text: armor > 0 ? `${opts.hp}+${armor}` : String(opts.hp),
        tip: `${t('overlay.hudHp')} ${opts.hp}${armor > 0 ? ` · ${t('overlay.hudArmor')} ${armor}` : ''}`,
      });
    }
    if (opts.atk && opts.atk > 0) {
      pills.push({ cls: 'atk', text: `⚔${opts.atk}`, tip: `${t('overlay.heroAtk')} ${opts.atk}` });
    }
    if (opts.spellPower && opts.spellPower > 0) {
      pills.push({
        cls: 'sp',
        text: `✦${opts.spellPower}`,
        tip: `${t('overlay.spellPower')} ${opts.spellPower}`,
      });
    }
    const manaText =
      opts.mana == null && (opts.manaMax == null || opts.manaMax <= 0)
        ? ''
        : opts.mana == null
          ? String(opts.manaMax)
          : opts.manaMax == null || opts.manaMax <= 0
            ? String(opts.mana)
            : `${opts.mana}/${opts.manaMax}`;
    if (manaText)
      pills.push({ cls: 'mana', text: manaText, tip: `${t('overlay.hudMana')} ${manaText}` });
    const sig = pills.map((p) => `${p.cls}:${p.text}`).join('|');
    if (el.dataset.sig === sig) return;
    el.dataset.sig = sig;
    el.innerHTML = '';
    for (const p of pills) {
      const span = document.createElement('span');
      span.className = `hud-pill ${p.cls}`;
      span.textContent = p.text;
      span.title = p.tip;
      el.append(span);
    }
    el.title = pills.map((p) => p.tip).join(' · ');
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
    cnt.textContent = `✦ ${gainedN}`;
    head.append(cnt);
  }
  head.title = t('overlay.handLegend');
  wrap.append(head);
  for (const c of hand) {
    const row = ui.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId });
    row.classList.add('own-hand-row');
    const tips: string[] = [];
    // 与 overlayCounters.handCostDelta 同口径：负=减费 / 正=加费
    const base = c.baseCost ?? c.cost;
    const delta = c.cost - base;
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
    const mark = (cls: string, text: string, tip: string) => {
      const m = document.createElement('span');
      m.className = `hand-mark ${cls}`;
      m.textContent = text;
      m.title = tip;
      marks.append(m);
    };
    if (c.gained || c.creatorCardId) {
      row.classList.add('gained');
      const tip = c.creatorName
        ? fmt('overlay.createdBy', { name: c.creatorName })
        : t('overlay.handGained');
      mark('gained', '✦', tip);
      tips.push(tip);
    }
    const held = c.turnsInHand ?? 0;
    if (held >= 3) {
      const tip = fmt('overlay.turnsInHand', { n: held });
      mark('held', `⏳${held}`, tip);
      tips.push(tip);
    }
    if (c.forged) {
      mark('forged', t('overlay.forged'), t('overlay.forged'));
      tips.push(t('overlay.forged'));
    }
    if (marks.childElementCount) {
      const cnt = row.querySelector('.cnt');
      if (cnt) row.insertBefore(marks, cnt);
      else row.append(marks);
    }
    if (tips.length) row.title = tips.join(' · ');
    wrap.append(row);
  }
  return wrap;
}

/** 调度助手：对局中 turn≤1 且有我方手牌时，列在卡组面板顶部 */
export function mulliganSection(): HTMLElement | null {
  if (!liveState()) return null;
  const mullPhase = !!(liveState()!.game.inGame && liveState()!.game.turn <= 1); // mulliganPhase
  const hand = liveState()!.deck?.mulliganHand;
  if (!mullPhase || !hand?.length) return null;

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
      if (
        liveState()!.metaStatsSample ||
        (keepSource === 'cloud' && liveState()!.cloud?.constructed?.aggregate) ||
        meta.mullKeepReliable !== true ||
        !meta.mullKeepN
      ) {
        // 演示、跨原型聚合、无样本口径或低样本数据：只展示数值，不伪装成可信建议。
        mullKeepTone = 'mid';
        advKey = liveState()!.metaStatsSample
          ? 'overlay.mullSample'
          : meta.mullKeepReliable !== true || !meta.mullKeepN
            ? 'overlay.mullLowSample'
            : 'overlay.mullAggregate';
        advCls = 'mull-adv-none';
      } else {
        mullKeepTone = k >= 55 ? 'high' : k <= 45 ? 'low' : 'mid'; // mullKeepTone（不是 arenaOfferWrTone）
        if (k >= 55) {
          advKey = 'overlay.mullAdvKeep';
          advCls = 'mull-adv-keep';
        } else if (k <= 45) {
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
    if (mullKeepTitle) row.title = mullKeepTitle;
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
  const total = cards.reduce((s, c) => s + c.count, 0); // graveTotalCount

  const wrap = document.createElement('div');
  wrap.className = 'grave-block';

  const head = document.createElement('div');
  head.className = 'sep grave-head';
  head.style.cursor = 'pointer';
  head.textContent = `${collapsed ? '▸' : '▾'} ${fmt('overlay.graveyard', { n: total })}`; // collapseChevron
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
      if (!p || p.count <= 0) continue;
      any = true;
      const b = document.createElement('span');
      b.className = 'grave-pool-badge';
      b.textContent = fmt(s.locale, { n: p.count });
      if (p.names.length) b.title = p.names.join(' · ');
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
            ui.mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }),
          ); // timesCountLabel
        }
      }
    }
    const died = cards.filter((c) => c.kind === 'died');
    const discarded = cards.filter((c) => c.kind === 'discarded');
    const milled = cards.filter((c) => c.kind === 'milled');
    for (const c of died) {
      wrap.append(ui.mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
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

export function updateTurnElapsed(): void {
  const el = document.getElementById('turn-elapsed');
  const bar = document.getElementById('turn-progress');
  const ribbon = document.getElementById('turn-line');
  if (!el && !bar) return;
  const g = liveState()?.game;
  if (!g?.inGame) {
    if (el) el.textContent = '';
    if (bar) bar.style.transform = 'scaleX(0)';
    ribbon?.classList.remove('tone-warn', 'tone-rope');
    return;
  }
  const now = Date.now();
  const bits: string[] = [];
  let tone: 'ok' | 'warn' | 'rope' = 'ok';
  if (g.matchStartedAt) bits.push(formatMmSs((now - g.matchStartedAt) / 1000));
  if (g.turnStartedAt) {
    const sec = (now - g.turnStartedAt) / 1000;
    bits.push(`⏱ ${formatMmSs(sec)}`);
    // 与 overlayCounters.turnTimerTone / turnProgressPct 同口径（75s 预算，最后 20s 预警）
    tone = turnTimerTone(sec);
    // 进度条走 transform: scaleX（合成层，不触发布局；CSS 已去掉 width 过渡，O-08）
    if (bar) bar.style.transform = `scaleX(${turnProgressScale(turnProgressPct(sec)).toFixed(4)})`;
  } else if (bar) {
    bar.style.transform = 'scaleX(0)';
  }
  if (el) el.textContent = bits.length ? bits.join(' · ') : '';
  if (ribbon) {
    ribbon.classList.toggle('tone-warn', tone === 'warn');
    ribbon.classList.toggle('tone-rope', tone === 'rope');
  }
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
  const mode = liveState()?.settings.counterModes?.[id]?.[side];
  // 与 specialCounters.shouldShowCounter 同口径
  if (mode === 'never') return false;
  if (mode === 'always') return true;
  return auto;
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
 * auto 与 overlayCounters 的纯函数同口径（fatigueAutoVisible / cardSpecificCounterAuto /
 * synergyOnlyAuto / elementalStreakAuto …）。
 */
interface CounterSpec {
  id: SpecialCounterId;
  tone: CounterTone;
  value(c: CountersVM, side: CounterSide, ctx: CounterCtx): string | null;
  auto(c: CountersVM, side: CounterSide, ctx: CounterCtx): boolean;
  /** 对手侧日志不可得（发现次数 / 手牌龙数）——与 app.ts 设置页禁用项同表 */
  oppUnavailable?: boolean;
  /** 单例：双方同值，只挂在我方面板（无界空宇） */
  singleton?: boolean;
}

function num(c: CountersVM, side: CounterSide, mine: NumKey, opp: NumKey): number {
  const v = c[side === 'mine' ? mine : opp];
  return typeof v === 'number' ? v : 0;
}

function flag(c: CountersVM, side: CounterSide, mine: FlagKey, opp: FlagKey): boolean {
  return !!c[side === 'mine' ? mine : opp];
}

/** 本局累计 + 本回合（与 overlayCounters.counterTurnSuffix 同口径） */
function turnSuffix(total: number, thisTurn: number): string {
  return thisTurn > 0 ? `${total} (${thisTurn})` : String(total);
}

/** 「有数值或有协同」的卡牌专属计数（与 overlayCounters.cardSpecificCounterAuto 同口径） */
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
    auto: (c, s, x) => !x.bg && (num(c, s, mine, opp) > 0 || flag(c, s, mineSyn, oppSyn)),
  };
}

/** 只有协同卡（卡组 / 对手已打出或导入）才自动显示（Firestone `cards` 门控；与 overlayCounters.synergyOnlyAuto 同口径） */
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
    auto: (c, s, x) => !x.bg && flag(c, s, mineSyn, oppSyn),
  };
}

const COUNTER_SPECS: readonly CounterSpec[] = [
  {
    id: 'fatigue',
    tone: 'resource',
    // 下次伤害 = overlayCounters.fatigueNextDamage
    value: (c, s) => String(num(c, s, 'myFatigue', 'oppFatigue') + 1),
    // 与 overlayCounters.fatigueAutoVisible 同口径：任一方疲劳>0 或牌库≤6
    auto: (c, s, x) => {
      const any = c.myFatigue > 0 || c.oppFatigue > 0 || x.deckLeft <= 6;
      return any && (num(c, s, 'myFatigue', 'oppFatigue') > 0 || x.deckLeft <= 6);
    },
  },
  {
    id: 'died',
    tone: 'game',
    value: (c, s) =>
      turnSuffix(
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
      turnSuffix(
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
    // 与 overlayCounters.playedThisTurnVisible 同口径：结算画面不残留本回合出牌
    auto: (c, s, x) => x.inGame && num(c, s, 'myCardsPlayedThisTurn', 'oppCardsPlayedThisTurn') > 0,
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
      return `${owed}${locked ? `/${locked}` : ''}`;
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
    // 与 overlayCounters.heroPowerAutoVisible 同口径
    auto: (c, s) => num(c, s, 'myHeroPower', 'oppHeroPower') > 0,
  },
  {
    id: 'menagerie',
    tone: 'tribe',
    value: (c, s) =>
      (s === 'mine' ? c.myTribes : c.oppTribes).map((r) => ui.tEnum('race', r)).join(' '),
    // 与 overlayCounters.menagerieAutoVisible 同口径
    auto: (c, s) => (s === 'mine' ? c.myTribes : c.oppTribes).length >= 2,
  },
  {
    id: 'classPlayed',
    tone: 'game',
    value: (c, s) => String(num(c, s, 'myClassPlayed', 'oppClassPlayed')),
    // 与 overlayCounters.classPlayedAutoVisible 同口径
    auto: (c, s, x) => !x.bg && num(c, s, 'myClassPlayed', 'oppClassPlayed') > 0,
  },
  {
    id: 'cthun',
    tone: 'card',
    // overlayCounters.cthunBodyStats：本体 6/6 + 加成
    value: (c, s) =>
      `${6 + Math.max(0, num(c, s, 'myCthunAtk', 'oppCthunAtk'))}/${6 + Math.max(0, num(c, s, 'myCthunHp', 'oppCthunHp'))}`,
    auto: (c, s, x) =>
      !x.bg &&
      (num(c, s, 'myCthunAtk', 'oppCthunAtk') > 0 ||
        num(c, s, 'myCthunHp', 'oppCthunHp') > 0 ||
        flag(c, s, 'myCthunSynergy', 'oppCthunSynergy')),
  },
  {
    id: 'jade',
    tone: 'card',
    // overlayCounters.nextJadeSize
    value: (c, s) => {
      const n = Math.max(0, num(c, s, 'myJade', 'oppJade')) + 1;
      return `${n}/${n}`;
    },
    auto: (c, s, x) =>
      !x.bg &&
      (num(c, s, 'myJade', 'oppJade') > 0 || flag(c, s, 'myJadeSynergy', 'oppJadeSynergy')),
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
    // 与 overlayCounters.abyssalAutoVisible 同口径
    auto: (c, s, x) =>
      !x.bg && (s === 'mine' ? (c.myAbyssalCurse ?? 0) : (c.oppAbyssalCurse ?? 0)) > 0,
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
    tone: 'game',
    oppUnavailable: true,
    value: (c) => String(c.myDiscovers),
    auto: (c, _s, x) => !x.bg && !!c.myDiscoversSynergy,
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
    // 与 overlayCounters.elementalStreakAuto 同口径：协同卡，或对手已连 ≥2 回合
    auto: (c, s, x) =>
      !x.bg &&
      (flag(c, s, 'myElementalStreakSynergy', 'oppElementalStreakSynergy') ||
        (s === 'opp' && num(c, s, 'myElementalStreak', 'oppElementalStreak') >= 2)),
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
    singleton: true,
    // 与 overlayCounters.ceaselessLabel 同口径：当前费用 (事件数)
    value: (c) => `${Math.max(0, CEASELESS_BASE_COST - Math.max(0, c.ceaseless))} (${c.ceaseless})`,
    auto: (c, _s, x) => !x.bg && !!c.ceaselessSynergy,
  },
  {
    id: 'dragonsInHand',
    tone: 'tribe',
    oppUnavailable: true,
    value: (c) => String(c.myDragonsInHand),
    auto: (c, _s, x) => !x.bg && !!c.myDragonsInHandSynergy,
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
    // 与 overlayCounters.nagaGiantCost 同口径：花费 → 纳迦巨人当前费用
    (v) => `${v} → ${Math.max(0, NAGA_GIANT_BASE_COST - v)}`,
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
  el.title = counterBadgeTitle(label, value, tOr(`counterTip.${spec.id}`, ''));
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
    // 与 tracker.isBattlegroundsType 同口径
    bg: String(liveState()?.game.gameType ?? '').startsWith('GT_BATTLEGROUNDS'),
    klass,
    isDk: klass === 'DEATHKNIGHT',
    deckLeft:
      side === 'mine'
        ? (liveState()?.deck?.totalRemaining ?? 99)
        : (liveState()?.opp.deckCount ?? 99),
  };
  for (const spec of COUNTER_SPECS) {
    if (side === 'opp' && (spec.oppUnavailable || spec.singleton)) continue;
    const value = spec.value(c, side, ctx);
    if (value == null) continue;
    if (!counterVis(spec.id, side, spec.auto(c, side, ctx))) continue;
    out.push({ id: spec.id, value });
  }
  return out;
}

function renderCounterItems(host: HTMLElement, items: readonly CounterBadgeItem[]): void {
  host.innerHTML = '';
  for (const item of items) {
    const spec = COUNTER_SPEC_BY_ID.get(item.id);
    if (spec) host.append(counterBadge(spec, item.value));
  }
}

/** 徽章集合不变、只有数值变：原位改 .counter-val 与 title，不重建、不打断悬停 tooltip */
function patchCounterValues(host: HTMLElement, items: readonly CounterBadgeItem[]): boolean {
  const badges = host.children;
  if (badges.length !== items.length) return false;
  for (let i = 0; i < items.length; i++) {
    const badge = badges[i] as HTMLElement;
    const item = items[i]!;
    if (badge.dataset.counter !== item.id) return false;
    const val = badge.querySelector<HTMLElement>('.counter-val');
    if (!val) return false;
    if (val.textContent !== item.value) {
      val.textContent = item.value;
      badge.title = counterBadgeTitle(
        t(`counter.${item.id}`),
        item.value,
        tOr(`counterTip.${item.id}`, ''),
      );
    }
  }
  return true;
}

export function thinkLineText(): string | null {
  const game = liveState()?.game;
  // 与 overlayCounters.thinkLineShouldShow 同口径
  if (!liveState()?.settings.showTimer) return null;
  if (!game || (!game.inGame && !game.result)) return null;
  if ((game.myThinkSec ?? 0) === 0 && (game.oppThinkSec ?? 0) === 0 && !game.inGame) return null;
  return fmt('counter.think', {
    my: formatMmSs(game.myThinkSec ?? 0),
    opp: formatMmSs(game.oppThinkSec ?? 0),
  });
}

export function fillFooterThink(foot: HTMLElement): void {
  const text = thinkLineText();
  if (!text) return;
  const think = document.createElement('div');
  think.className = 'think-line';
  think.textContent = text;
  foot.title = text;
  foot.append(think);
}

/** 跳过整面板重建时，只刷新思考时间这一行（每秒变，不进内容指纹） */
export function patchFooterThink(foot: HTMLElement): void {
  const text = thinkLineText();
  const el = foot.querySelector('.think-line') as HTMLElement | null;
  if (!text) {
    el?.remove();
    return;
  }
  if (el) {
    if (el.textContent !== text) {
      el.textContent = text;
      foot.title = text;
    }
  } else {
    // 面板跳过重建期间思考时间从无到有：走创建逻辑补上节点
    fillFooterThink(foot);
  }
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
    const norm = id.replace(/^(CORE_|VAN_)/i, '');
    const sources = sourceMap[id] ?? sourceMap[norm] ?? sourceMap[`CORE_${norm}`];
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
    if (plan === 'none') return;
    if (plan === 'values' && patchCounterValues(host, items)) {
      lastCounterItems[key] = items;
      // 数值变宽可能改变换行：只在真的改了数值时各测一次高度
      const h = host.offsetHeight;
      if (h !== Number(host.dataset.h)) {
        host.dataset.h = String(h);
        changed[key] = true;
      }
      return;
    }
    renderCounterItems(host, items);
    host.dataset.lang = lang;
    lastCounterItems[key] = items;
    // 集合变化（含首帧）：徽章增减会改变内容区可用高度，交给 refit
    host.dataset.h = String(host.offsetHeight);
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
  // 与 overlayCounters.maskTileRatio / maskTilePixel 同口径；>1 不再静默回退而是告警（O-12）
  const state = ratioPosState(pos);
  if (state === 'invalid' && !ratioPosWarned.has(el)) {
    ratioPosWarned.add(el);
    console.warn('[overlay] ratio position out of range (pixel value stored?):', el.id, pos);
  }
  const xr = state === 'ratio' && pos ? pos.x : def.x;
  const yr = state === 'ratio' && pos ? pos.y : def.y;
  el.style.left = `${Math.max(0, Math.min(Math.round(xr * innerWidth), innerWidth - 48))}px`;
  el.style.top = `${Math.max(0, Math.min(Math.round(yr * innerHeight), innerHeight - 24))}px`;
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
  // 与 streamerMode.streamerMaskWithinWindow / streamerMaskMainVisible / streamerMaskBgVisible 同口径
  const now = Date.now();
  const withinWindow =
    streamerMaskGameStart > 0 && now - streamerMaskGameStart < STREAMER_MASK_SHOW_MS;
  const showMain = enabled && (preview || (inGame && (!!s.streamerMaskAlways || withinWindow)));
  const showBg = enabled && (preview || (inGame && !!liveState()!.bg));
  ui.streamerMask.classList.toggle('hidden', !showMain);
  ui.streamerMaskBg.classList.toggle('hidden', !showBg);
  // 默认档：窗口期内挂一只到期重绘的定时器把遮罩收起（render 自愈重挂，幂等）
  if (showMain && inGame && !s.streamerMaskAlways && !streamerMaskTimer) {
    // 与 streamerMode.streamerMaskTimerDelay 同口径
    const left = Math.max(250, streamerMaskGameStart + STREAMER_MASK_SHOW_MS - now + 250);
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
    ui.streamerMask.title = tip;
    ui.streamerMaskBg.title = tip;
  }
  // 位置每次渲染都应用（开销小），窗口 resize 后按比例自动跟随
  if (showMain) positionMaskTile(ui.streamerMask, s.overlayPosStreamerMask, STREAMER_MASK_DEF);
  if (showBg) positionMaskTile(ui.streamerMaskBg, s.overlayPosStreamerMaskBg, STREAMER_MASK_BG_DEF);
}
