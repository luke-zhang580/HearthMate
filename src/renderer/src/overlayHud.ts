/**
 * 悬浮层 HUD：奥秘/墓地/手牌/计数器/主播遮罩。
 */
import { currentState } from './shared/context.js';
import { t, fmt, tOr, isArenaGameType } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import type { CardRowOpts } from './shared/cardRow.js';
import { metaOf, metaNum, metaSampleSuffix, metaSourceOf, formatMmSs } from './overlayMath.js';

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
  positionMask?(
    el: HTMLElement,
    pos: { x: number; y: number } | undefined,
    def: { x: number; y: number },
  ): void;
}

let ui: OverlayHudHost;
let graveMineCollapsed = true;
let graveOppCollapsed = true;
let turnElapsedTimer: ReturnType<typeof setInterval> | null = null;
const STREAMER_MASK_SHOW_MS = 20_000;
const STREAMER_MASK_DEF = { x: 0.72, y: 0.58 };
const STREAMER_MASK_BG_DEF = { x: 0.035, y: 0.12 };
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
export function setGraveMineCollapsed(v: boolean): void {
  graveMineCollapsed = v;
}
export function setGraveOppCollapsed(v: boolean): void {
  graveOppCollapsed = v;
}

function liveState(): AppState | null {
  return currentState();
}

/** 与 streamerMode.streamerMaskGameStartAction 同口径 */
export function streamerMaskGameStartAction(
  inGame: boolean,
  hasStart: boolean,
  streamerModeOn: boolean,
  lastOn: boolean | null,
): 'set' | 'reset' | 'clear' | 'keep' {
  if (!inGame) return 'clear';
  if (!hasStart) return 'set';
  if (streamerModeOn && lastOn === false) return 'reset';
  return 'keep';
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
  head.textContent = `${ui.overlayFoldMark('secrets')} ${secretsTitle}`;
  head.title = t('overlay.secretHint');
  ui.bindOverlayFold(head, 'secrets');
  wrap.append(head);
  if (ui.overlayFold.secrets) return wrap;
  for (const c of sec.candidates) {
    const row = ui.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId });
    row.classList.add('secret-row');
    if (!c.possible) row.classList.add('excluded');
    row.title = t('overlay.secretHint');
    ui.makeKeyboardClickable(row);
    // aria-pressed 表达手动排除态：excluded=已排除=pressed
    const syncExcludedAria = (): void => {
      row.setAttribute('aria-pressed', row.classList.contains('excluded') ? 'true' : 'false');
    };
    syncExcludedAria();
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      // 乐观更新：点击即本地切换排除态，state 回推后以服务端结果为准重建
      row.classList.toggle('excluded');
      syncExcludedAria();
      ui.api.toggleSecret(c.cardId).catch(() => {
        // IPC 失败不会有 state 回推：回滚本地切换，避免显示与主进程排除态背离
        row.classList.toggle('excluded');
        syncExcludedAria();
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
      return;
    }
    const hpText =
      opts.hp == null ? '' : (opts.armor ?? 0) > 0 ? `${opts.hp}+${opts.armor}` : String(opts.hp);
    const atkText = opts.atk && opts.atk > 0 ? `${t('overlay.heroAtk')} ${opts.atk}` : '';
    const spText =
      opts.spellPower && opts.spellPower > 0 ? `${t('overlay.spellPower')} ${opts.spellPower}` : '';
    const manaText =
      opts.mana == null && (opts.manaMax == null || opts.manaMax <= 0)
        ? ''
        : opts.mana == null
          ? String(opts.manaMax)
          : opts.manaMax == null || opts.manaMax <= 0
            ? String(opts.mana)
            : `${opts.mana}/${opts.manaMax}`;
    el.textContent = [hpText, atkText, spText, manaText].filter(Boolean).join(' · ');
    el.title = el.textContent;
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
  wrap.className = 'hand-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head';
  head.textContent = t('overlay.hand');
  wrap.append(head);
  for (const c of hand) {
    wrap.append(ui.mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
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
    const specs: { key: 'resurrect' | 'deathrattle' | 'murloc'; locale: string }[] = [
      { key: 'resurrect', locale: 'grave.pool.resurrect' },
      { key: 'deathrattle', locale: 'grave.pool.deathrattle' },
      { key: 'murloc', locale: 'grave.pool.murloc' },
    ];
    let any = false;
    for (const s of specs) {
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
      const specs: { key: 'resurrect' | 'deathrattle' | 'murloc'; locale: string }[] = [
        { key: 'resurrect', locale: 'grave.pool.resurrect' },
        { key: 'deathrattle', locale: 'grave.pool.deathrattle' },
        { key: 'murloc', locale: 'grave.pool.murloc' },
      ];
      for (const s of specs) {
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
  if (!el) return;
  const g = liveState()?.game;
  if (!g?.inGame) {
    el.textContent = '';
    return;
  }
  const bits: string[] = [];
  if (g.matchStartedAt) bits.push(formatMmSs((Date.now() - g.matchStartedAt) / 1000));
  if (g.turnStartedAt) bits.push(`\u23F1 ${formatMmSs((Date.now() - g.turnStartedAt) / 1000)}`);
  el.textContent = bits.length ? ` ${bits.join(' · ')}` : '';
}

export function ensureTurnElapsedTimer(): void {
  if (turnElapsedTimer) return;
  turnElapsedTimer = setInterval(updateTurnElapsed, 1000);
}

export function badge(text: string): HTMLElement {
  const el = document.createElement('span');
  el.className = 'counter-badge';
  el.textContent = text;
  return el;
}

export function counterVis(id: SpecialCounterId, side: 'mine' | 'opp', auto: boolean): boolean {
  const mode = liveState()?.settings.counterModes?.[id]?.[side];
  // 与 specialCounters.shouldShowCounter 同口径
  if (mode === 'never') return false;
  if (mode === 'always') return true;
  return auto;
}

export function renderCounters(
  hostId: 'deck-counters' | 'opp-counters',
  side: 'mine' | 'opp',
): void {
  const host = document.getElementById(hostId);
  if (!host) return;
  host.innerHTML = '';
  const c = liveState()?.counters;
  if (!c) return;

  const fatigue = side === 'mine' ? c.myFatigue : c.oppFatigue;
  const died = side === 'mine' ? c.myMinionsDied : c.oppMinionsDied;
  const schools = side === 'mine' ? c.mySpellSchools : c.oppSpellSchools;
  const deckLeft =
    side === 'mine'
      ? (liveState()?.deck?.totalRemaining ?? 99)
      : (liveState()?.opp.deckCount ?? 99);
  const klass = side === 'mine' ? liveState()?.game.myClass : liveState()?.opp.klass;
  const isDk = klass === 'DEATHKNIGHT';
  const bg = String(liveState()?.game.gameType ?? '').startsWith('GT_BATTLEGROUNDS'); // 与 tracker.isBattlegroundsType 同口径
  // 与 overlayCounters.fatigueAutoVisible 同口径：任一方疲劳>0 或牌库≤6
  const showFatigue = c.myFatigue > 0 || c.oppFatigue > 0 || deckLeft <= 6;
  if (counterVis('fatigue', side, showFatigue && (fatigue > 0 || deckLeft <= 6))) {
    host.append(badge(`${t('counter.fatigue')} ${fatigue + 1}`)); // 下次伤害 = overlayCounters.fatigueNextDamage
  }
  const diedTurn =
    side === 'mine' ? (c.myMinionsDiedThisTurn ?? 0) : (c.oppMinionsDiedThisTurn ?? 0);
  if (counterVis('died', side, died > 0 || diedTurn > 0)) {
    host.append(
      badge(`${t('counter.died')} ${diedTurn > 0 ? `${died} (${diedTurn})` : String(died)}`),
    );
  }
  const drawn = side === 'mine' ? c.myCardsDrawn : (c.oppCardsDrawn ?? 0);
  const drawnTurn =
    side === 'mine' ? (c.myCardsDrawnThisTurn ?? 0) : (c.oppCardsDrawnThisTurn ?? 0);
  if (counterVis('drawn', side, drawn > 0 || drawnTurn > 0)) {
    host.append(
      badge(`${t('counter.drawn')} ${drawnTurn > 0 ? `${drawn} (${drawnTurn})` : String(drawn)}`),
    );
  }
  const played = side === 'mine' ? c.myCardsPlayedThisTurn : (c.oppCardsPlayedThisTurn ?? 0);
  // 与 overlayCounters.playedThisTurnVisible 同口径：结算画面不残留本回合出牌
  if (counterVis('played', side, !!liveState()?.game.inGame && played > 0)) {
    host.append(badge(`${t('counter.played')} ${played}`));
  }
  const atk = side === 'mine' ? (c.myBoardAtk ?? 0) : (c.oppBoardAtk ?? 0);
  if (counterVis('atk', side, !!liveState()?.game.inGame && !bg && atk > 0)) {
    host.append(badge(`${t('counter.atk')} ${atk}`));
  }
  const corpses = side === 'mine' ? (c.myCorpses ?? 0) : (c.oppCorpses ?? 0);
  const spent = side === 'mine' ? (c.myCorpsesSpent ?? 0) : (c.oppCorpsesSpent ?? 0);
  const corpsesSynergy = side === 'mine' ? !!c.myCorpsesSynergy : !!c.oppCorpsesSynergy;
  if (counterVis('corpses', side, isDk || corpses > 0 || spent > 0 || corpsesSynergy)) {
    host.append(badge(`${t('counter.corpses')} ${corpses}`));
  }
  if (counterVis('corpsesSpent', side, isDk || corpses > 0 || spent > 0 || corpsesSynergy)) {
    host.append(badge(`${t('counter.corpsesSpent')} ${spent}`));
  }
  const excavate = side === 'mine' ? (c.myExcavate ?? 0) : (c.oppExcavate ?? 0);
  const excavateSynergy = side === 'mine' ? !!c.myExcavateSynergy : !!c.oppExcavateSynergy;
  if (counterVis('excavate', side, excavate > 0 || excavateSynergy)) {
    host.append(badge(`${t('counter.excavate')} ${excavate}`));
  }
  const dragons = side === 'mine' ? (c.myDragonsPlayed ?? 0) : (c.oppDragonsPlayed ?? 0);
  const dragonsSynergy = side === 'mine' ? !!c.myDragonsSynergy : !!c.oppDragonsSynergy;
  if (counterVis('dragons', side, dragons > 0 || dragonsSynergy)) {
    host.append(badge(`${t('counter.dragons')} ${dragons}`));
  }
  const maxRes = side === 'mine' ? (c.myMaxResources ?? 0) : (c.oppMaxResources ?? 0);
  if (counterVis('maxResources', side, !!liveState()?.game.inGame && !bg && maxRes > 0)) {
    host.append(badge(`${t('counter.maxResources')} ${maxRes}`));
  }
  if (
    counterVis(
      'schools',
      side,
      schools.length > 0 || !!(side === 'mine' ? c.mySchoolsSynergy : c.oppSchoolsSynergy),
    )
  ) {
    const parts =
      schools.length > 0
        ? schools.map((s) => `${ui.tEnum('school', s.school)}×${s.count}`).join(' ')
        : '0';
    host.append(badge(`${t('counter.schools')} ${parts}`));
  }
  const owed = side === 'mine' ? (c.myOverloadOwed ?? 0) : (c.oppOverloadOwed ?? 0);
  const locked = side === 'mine' ? (c.myOverloadLocked ?? 0) : (c.oppOverloadLocked ?? 0);
  const overloadSynergy = side === 'mine' ? !!c.myOverloadSynergy : !!c.oppOverloadSynergy;
  if (
    counterVis('overload', side, owed > 0 || locked > 0 || overloadSynergy || klass === 'SHAMAN')
  ) {
    host.append(badge(`${t('counter.overload')} ${owed}${locked ? `/${locked}` : ''}`));
  }
  const spellsNow = side === 'mine' ? (c.mySpellsThisTurn ?? 0) : (c.oppSpellsThisTurn ?? 0);
  const spellsLast = side === 'mine' ? (c.mySpellsLastTurn ?? 0) : (c.oppSpellsLastTurn ?? 0);
  if (counterVis('spells', side, spellsNow > 0 || spellsLast > 0)) {
    host.append(badge(`${t('counter.spells')} ${spellsNow}/${spellsLast}`));
  }
  const elNow = side === 'mine' ? (c.myElementalsThisTurn ?? 0) : (c.oppElementalsThisTurn ?? 0);
  const elLast = side === 'mine' ? (c.myElementalsLastTurn ?? 0) : (c.oppElementalsLastTurn ?? 0);
  const elSynergy = side === 'mine' ? !!c.myElementalsSynergy : !!c.oppElementalsSynergy;
  if (counterVis('elementals', side, elNow > 0 || elLast > 0 || elSynergy)) {
    host.append(badge(`${t('counter.elementals')} ${elNow}/${elLast}`));
  }
  const hpUsed = side === 'mine' ? (c.myHeroPower ?? 0) : (c.oppHeroPower ?? 0);
  if (counterVis('heroPower', side, hpUsed > 0)) {
    host.append(badge(`${t('counter.heroPower')} ${hpUsed}`));
  }
  const tribes = side === 'mine' ? (c.myTribes ?? []) : (c.oppTribes ?? []);
  if (counterVis('menagerie', side, tribes.length >= 2)) {
    host.append(
      badge(`${t('counter.menagerie')} ${tribes.map((r) => ui.tEnum('race', r)).join(' ')}`),
    );
  }
  const classPlayed = side === 'mine' ? (c.myClassPlayed ?? 0) : (c.oppClassPlayed ?? 0);
  // 与 overlayCounters.classPlayedAutoVisible 同口径，现走 Auto/Always/Never
  if (counterVis('classPlayed', side, !bg && classPlayed > 0)) {
    host.append(badge(`${t('counter.classPlayed')} ${classPlayed}`));
  }
  const cthunAtk = side === 'mine' ? (c.myCthunAtk ?? 0) : (c.oppCthunAtk ?? 0);
  const cthunHp = side === 'mine' ? (c.myCthunHp ?? 0) : (c.oppCthunHp ?? 0);
  const cthunSynergy = side === 'mine' ? !!c.myCthunSynergy : !!c.oppCthunSynergy;
  if (counterVis('cthun', side, !bg && (cthunAtk > 0 || cthunHp > 0 || cthunSynergy))) {
    const atk = 6 + Math.max(0, cthunAtk); // overlayCounters.cthunBodyStats
    const hp = 6 + Math.max(0, cthunHp);
    host.append(badge(`${t('counter.cthun')} ${atk}/${hp}`));
  }
  const jade = side === 'mine' ? (c.myJade ?? 0) : (c.oppJade ?? 0);
  const jadeSynergy = side === 'mine' ? !!c.myJadeSynergy : !!c.oppJadeSynergy;
  if (counterVis('jade', side, !bg && (jade > 0 || jadeSynergy))) {
    const n = Math.max(0, jade) + 1; // overlayCounters.nextJadeSize
    host.append(badge(`${t('counter.jade')} ${n}/${n}`));
  }
  const galakrond = side === 'mine' ? (c.myGalakrond ?? 0) : (c.oppGalakrond ?? 0);
  const galakrondSynergy = side === 'mine' ? !!c.myGalakrondSynergy : !!c.oppGalakrondSynergy;
  if (counterVis('galakrond', side, !bg && (galakrond > 0 || galakrondSynergy))) {
    host.append(badge(`${t('counter.galakrond')} ${galakrond}`));
  }
  const pieces = side === 'mine' ? (c.myCthunPieces ?? 0) : (c.oppCthunPieces ?? 0);
  const shatteredSynergy =
    side === 'mine' ? !!c.myCthunShatteredSynergy : !!c.oppCthunShatteredSynergy;
  if (counterVis('cthunShattered', side, !bg && (pieces > 0 || shatteredSynergy))) {
    host.append(badge(`${t('counter.cthunShattered')} ${pieces}/4`));
  }
  const pogo = side === 'mine' ? (c.myPogo ?? 0) : (c.oppPogo ?? 0);
  const pogoSynergy = side === 'mine' ? !!c.myPogoSynergy : !!c.oppPogoSynergy;
  if (counterVis('pogo', side, !bg && (pogo > 0 || pogoSynergy))) {
    host.append(badge(`${t('counter.pogo')} ${pogo}`));
  }
  const watchPost = side === 'mine' ? (c.myWatchPost ?? 0) : (c.oppWatchPost ?? 0);
  const watchPostSynergy = side === 'mine' ? !!c.myWatchPostSynergy : !!c.oppWatchPostSynergy;
  if (counterVis('watchPost', side, !bg && (watchPost > 0 || watchPostSynergy))) {
    host.append(badge(`${t('counter.watchPost')} ${watchPost}`));
  }
  const libram = side === 'mine' ? (c.myLibram ?? 0) : (c.oppLibram ?? 0);
  const libramSynergy = side === 'mine' ? !!c.myLibramSynergy : !!c.oppLibramSynergy;
  if (counterVis('libram', side, !bg && (libram > 0 || libramSynergy))) {
    host.append(badge(`${t('counter.libram')} ${libram}`));
  }
  const relic = side === 'mine' ? (c.myRelic ?? 0) : (c.oppRelic ?? 0);
  const relicSynergy = side === 'mine' ? !!c.myRelicSynergy : !!c.oppRelicSynergy;
  if (counterVis('relic', side, !bg && (relic > 0 || relicSynergy))) {
    host.append(badge(`${t('counter.relic')} ${relic}`));
  }
  const abyssal = side === 'mine' ? c.myAbyssalCurse : c.oppAbyssalCurse;
  // 与 overlayCounters.abyssalAutoVisible 同口径；缺 TAG_SCRIPT_DATA_NUM_1 整侧隐藏（含 Always）
  if (abyssal != null && counterVis('abyssalCurse', side, !bg && abyssal > 0)) {
    host.append(badge(`${t('counter.abyssalCurse')} ${abyssal}`));
  }
  const imbue = side === 'mine' ? (c.myImbue ?? 0) : (c.oppImbue ?? 0);
  const imbueSynergy = side === 'mine' ? !!c.myImbueSynergy : !!c.oppImbueSynergy;
  if (counterVis('imbue', side, !bg && (imbue > 0 || imbueSynergy))) {
    host.append(badge(`${t('counter.imbue')} ${imbue}`));
  }
  const starship = side === 'mine' ? (c.myStarship ?? 0) : (c.oppStarship ?? 0);
  const starshipSynergy = side === 'mine' ? !!c.myStarshipSynergy : !!c.oppStarshipSynergy;
  if (counterVis('starship', side, !bg && (starship > 0 || starshipSynergy))) {
    host.append(badge(`${t('counter.starship')} ${starship}`));
  }
  const secrets = side === 'mine' ? (c.mySecrets ?? 0) : (c.oppSecrets ?? 0);
  const secretsSynergy = side === 'mine' ? !!c.mySecretsSynergy : !!c.oppSecretsSynergy;
  if (counterVis('secrets', side, !bg && (secrets > 0 || secretsSynergy))) {
    host.append(badge(`${t('counter.secrets')} ${secrets}`));
  }
  const holy = side === 'mine' ? (c.myHoly ?? 0) : (c.oppHoly ?? 0);
  const holySynergy = side === 'mine' ? !!c.myHolySynergy : !!c.oppHolySynergy;
  if (counterVis('holy', side, !bg && (holy > 0 || holySynergy))) {
    host.append(badge(`${t('counter.holy')} ${holy}`));
  }
  const starshipPieces = side === 'mine' ? (c.myStarshipPieces ?? 0) : (c.oppStarshipPieces ?? 0);
  if (counterVis('starshipPieces', side, !bg && (starshipPieces > 0 || starshipSynergy))) {
    host.append(badge(`${t('counter.starshipPieces')} ${starshipPieces}`));
  }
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

/**
 * 跳过整面板重建时只刷新计数器徽章。
 * 计数器数值（含场攻、疲劳、亡语数等）一律不进面板内容指纹：
 * 徽章位于 .panel-body 之外，每帧在此独立刷新，面板 body 不读 counters。
 */
export function patchCounters(): { deck: boolean; opp: boolean } {
  const changed = { deck: false, opp: false };
  const patchHost = (
    hostId: 'deck-counters' | 'opp-counters',
    side: 'mine' | 'opp',
    key: 'deck' | 'opp',
  ) => {
    const host = document.getElementById(hostId);
    if (!host) return;
    const prev = { count: host.childElementCount, height: host.offsetHeight };
    if (liveState()?.settings.showCounters) renderCounters(hostId, side);
    else host.innerHTML = '';
    const next = { count: host.childElementCount, height: host.offsetHeight };
    // 与 overlayCounters.counterHostNeedsRefit 同口径
    if (prev.count !== next.count || prev.height !== next.height) changed[key] = true;
  };
  if (ui.soloPanel !== 'opp') patchHost('deck-counters', 'mine', 'deck');
  if (ui.soloPanel !== 'deck') patchHost('opp-counters', 'opp', 'opp');
  return changed;
}

/** 遮罩贴片定位：位置为屏幕比例（0–1），-1 用默认；夹紧到视口内 */
export function positionMaskTile(
  el: HTMLElement,
  pos: { x: number; y: number } | undefined,
  def: { x: number; y: number },
): void {
  // 与 overlayCounters.maskTileRatio / maskTilePixel 同口径
  const xr = pos && pos.x >= 0 && pos.x <= 1 ? pos.x : def.x;
  const yr = pos && pos.y >= 0 && pos.y <= 1 ? pos.y : def.y;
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
