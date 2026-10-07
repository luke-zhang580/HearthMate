/**
 * 主窗组卡器。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt, fmtPlural } from './shared/i18n.js';
import { mkCurveChart, mkIcon, mkKlassTile, reloadDeckLib } from './appDeckLib.js';
import { fillSelect, onAsync, preserveFocus } from './shared/dom.js';
import { tEnum } from './shared/format.js';
import { setTip } from './ui/tip.js';
import { rarityClass } from './shared/cardRow.js';
import { toast } from './ui/toast.js';
import { picksToCurve } from '../../shared/curve.js';
import {
  DECK_MAX_SIZE,
  builderCanAdd,
  builderCanEncode,
  builderCapFor,
  builderDraftProblems,
  builderEncodeProblem,
  builderIsLegalDeck,
  builderMaxCopies,
  builderStandardSetsStaleVisible,
  builderTotal as builderTotalOf,
  compareBuilderDraftCards,
} from '../../shared/deckBuilder.js';

interface AppBuilderHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
}

let ui: AppBuilderHost;

export function initAppBuilder(h: AppBuilderHost): void {
  ui = h;
}

type BuilderCard = {
  cardId: string;
  name: string;
  cost: number;
  dbfId: number;
  count: number;
  cardClass?: string;
  rarity?: string;
  /** 多职业牌的全部职业（宿主下发，职业冲突按它判：NEW-w2-deck-matches-01） */
  classes?: string[];
};
const builderCards: BuilderCard[] = [];
let builderDraftRev = 0;
let builderCodeRev = -1;

function builderTotal(): number {
  return builderTotalOf(builderCards);
}

/**
 * `#builder-msg` 三态（§4.1：成功与失败永远不能长得一样）。
 * tone 缺省按内容归 neutral —— 清空文案时连同状态类一起清掉。
 */
/**
 * 当前提示条是不是搜索自己写的（「无结果 / 已截断 / 搜索失败」）。只有这类会在下一次
 * 搜索回包时被清掉；加牌超限、职业冲突这类草稿提示不归搜索管（UI-11）。
 */
let builderMsgFromSearch = false;

function setBuilderMsg(
  text: string,
  tone: 'ok' | 'err' | 'warn' | '' = '',
  fromSearch = false,
): void {
  const msg = document.getElementById('builder-msg');
  builderMsgFromSearch = fromSearch && !!text;
  if (!msg) return;
  msg.className = tone ? `form-msg ${tone}` : 'form-msg';
  msg.replaceChildren();
  if (!text) return;
  if (tone) msg.append(mkIcon(tone === 'ok' ? 'i-ok-f' : tone === 'warn' ? 'i-warn-f' : 'i-err-f'));
  const span = document.createElement('span');
  span.textContent = text;
  msg.append(span);
}

/**
 * 组卡器行：.gem 费用 + .name 卡名子节点（悬停弹层卡图失败时回退读取，R-23）。
 * `suffixMuted`（IR-H2-01）：搜索结果行的职业后缀拆成独立的 `.t-3` 小字并加分隔，
 * 不再与卡名糊成一个文本节点、同色同底；草稿列表的「×N」份数后缀不受影响。
 * `rarity`（IR2-E-19）：宝石按稀有度上色、传说右上角星标，与卡组页 / 悬浮层同类行一致——
 * 「传说最多 1 张」的规则提示下，传说卡此前没有任何标识（全部灰色普通宝石）。
 */
function builderRowBody(
  row: HTMLElement,
  cost: number,
  name: string,
  suffix = '',
  suffixMuted = false,
  rarity?: string,
): void {
  row.replaceChildren();
  const gem = document.createElement('span');
  gem.className = `gem${rarityClass(rarity)}`;
  gem.textContent = String(cost);
  const nameEl = document.createElement('span');
  nameEl.className = 'name';
  if (suffix && suffixMuted) {
    nameEl.append(name, ' · ');
    const suffixEl = document.createElement('span');
    suffixEl.className = 't-3';
    suffixEl.textContent = suffix;
    nameEl.append(suffixEl);
  } else {
    nameEl.textContent = suffix ? `${name} ${suffix}` : name;
  }
  setTip(nameEl, name);
  row.dataset.cardName = name;
  row.dataset.cardCost = String(cost);
  row.append(gem, nameEl);
}

/**
 * 重建草稿列表（卡名 / 「−」按钮的可访问名）+ 计数 / 曲线（IR-E-11：切语言时也要调，
 * 否则草稿栏「0 / 30」、曲线标题、行内卡名停在切语言前的那门语言，直到用户再动一次草稿）。
 */
export function renderBuilderList(): void {
  const host = document.getElementById('builder-list');
  if (!host) return;
  // 整表重建保住键盘焦点（D1-07）：按 data-focus-key 找回同一张牌的「−」；那张减没了就落到
  // 剩下的第一行，全空了落到搜索框
  preserveFocus(
    host,
    () => fillBuilderList(host),
    () =>
      host.querySelector<HTMLElement>('[data-focus-key^="builder:minus:"]') ??
      document.getElementById('builder-search'),
  );
  renderBuilderMeta();
}

function fillBuilderList(host: HTMLElement): void {
  host.innerHTML = '';
  for (const c of builderCards) {
    const row = document.createElement('div');
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    builderRowBody(row, c.cost, c.name, `×${c.count}`, false, c.rarity);
    const minus = document.createElement('button');
    minus.type = 'button';
    // 图标按钮，不用「−」字符当图标（§2.4 / 铁律 4）
    minus.className = 'btn ghost icon sm';
    minus.append(mkIcon('i-minus'));
    minus.dataset.focusKey = `builder:minus:${c.dbfId}`;
    minus.setAttribute('aria-label', t('builder.removeOne'));
    setTip(minus, t('builder.removeOne'));
    minus.addEventListener('click', () => {
      c.count -= 1;
      if (c.count <= 0) {
        const i = builderCards.indexOf(c);
        if (i >= 0) builderCards.splice(i, 1);
      }
      invalidateBuilderCode();
      renderBuilderList();
    });
    row.append(minus);
    host.append(row);
  }
}

function renderBuilderMeta(): void {
  const meta = document.getElementById('builder-meta');
  if (meta) {
    meta.innerHTML = '';
    const n = builderTotal();
    const cap = builderCapFor(n);
    const count = document.createElement('div');
    count.className = 'hint';
    // 分母随总量：≤30 标准卡组，超过按 40 张（雷纳索尔）；硬上限 DECK_MAX_SIZE（R-11）
    count.textContent = fmt('builder.count', { n, cap });
    meta.append(count);
    // 每张按 count 展开进曲线（与 analyzeDeck.curve 同桶）
    const expanded = builderCards.flatMap((c) => Array.from({ length: c.count }, () => c));
    if (n > 0) meta.append(mkCurveChart(picksToCurve(expanded), 'analysis.curve'));
    syncBuilderRing(n, cap);
  }
}

/**
 * 草稿栏 32px 环形进度（§5.4）：HTML 里已有 `.builder-ring` 骨架（r=14，周长 2πr≈88），
 * 这里只按 n / cap 写 `stroke-dasharray`。没有骨架（旧 HTML / 独立窗）就跳过。
 */
function syncBuilderRing(n: number, cap: number): void {
  const ring = document.querySelector<SVGSVGElement>('.builder-ring');
  const fg = ring?.querySelector<SVGCircleElement>('circle.fg');
  if (!ring || !fg) return;
  const CIRC = 2 * Math.PI * 14;
  const pct = cap > 0 ? Math.max(0, Math.min(1, n / cap)) : 0;
  fg.setAttribute('stroke-dasharray', `${(CIRC * pct).toFixed(1)} ${CIRC.toFixed(1)}`);
  // 齐了转 ok 色（main.css `.builder-draft.is-full`，此前没人挂这个类，D1-15）
  ring.closest('.builder-draft')?.classList.toggle('is-full', cap > 0 && n >= cap);
  setTip(ring, fmt('builder.count', { n, cap }));
}

/** `#builder-hero` 前缀职业 tile（§5.4）：select 本身没法带图，tile 插在它前面 */
function syncBuilderHeroTile(): void {
  const sel = document.getElementById('builder-hero') as HTMLSelectElement | null;
  if (!sel?.parentElement) return;
  // 方块与下拉包进同一个行内容器（D2-21）：筛选标签是纵向 flex，方块直接插在 select 前面会
  // 自占一行，把职业下拉挤低 9px、与同排其它下拉错位
  let pick = sel.parentElement;
  if (!pick.classList.contains('builder-hero-pick')) {
    pick = document.createElement('span');
    pick.className = 'builder-hero-pick';
    sel.replaceWith(pick);
    pick.append(sel);
  }
  let tile = pick.querySelector<HTMLElement>(':scope > .klass-tile');
  if (!tile) {
    tile = mkKlassTile(sel.value, 'sm');
    pick.insertBefore(tile, sel);
  }
  tile.dataset.klass = (sel.value || 'NEUTRAL').toUpperCase();
}

/**
 * 卡池首查（D2-21）：职业下拉一进页就有选中值，此前却要先换职业或输入才会查询。
 * 卡池区第一次进入视口时按当前筛选查一次（组卡器在卡组库页下方，启动期不白查）。
 */
function primeBuilderSearch(): void {
  const results = document.getElementById('builder-results');
  if (!results || results.dataset.primed) return;
  results.dataset.primed = '1';
  const run = (): void => {
    if (!results.childElementCount) void runBuilderSearch();
  };
  if (typeof IntersectionObserver !== 'function') {
    run();
    return;
  }
  const io = new IntersectionObserver((entries) => {
    if (!entries.some((e) => e.isIntersecting)) return;
    io.disconnect();
    run();
  });
  io.observe(results);
}

const BUILDER_CLASSES = [
  'WARRIOR',
  'SHAMAN',
  'ROGUE',
  'PALADIN',
  'HUNTER',
  'DRUID',
  'WARLOCK',
  'MAGE',
  'PRIEST',
  'DEMONHUNTER',
  'DEATHKNIGHT',
] as const;
type BuilderClass = (typeof BUILDER_CLASSES)[number];

function invalidateBuilderCode(): void {
  builderDraftRev++;
  const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
  if (ta) ta.value = '';
}

export function fillBuilderHeroSelect(): void {
  const sel = document.getElementById('builder-hero') as HTMLSelectElement | null;
  if (!sel) return;
  const keep = sel.value || liveState()?.game.myClass || '';
  fillSelect(
    sel,
    BUILDER_CLASSES.map((k) => ({ value: k, label: tEnum('class', k) })),
    keep,
  );
  syncBuilderHeroTile();
}

async function heroDbfForBuilder(): Promise<{ dbfId?: number; error?: string }> {
  const klass = (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value;
  if (!klass) return { error: 'no-class' };
  try {
    const res = await ui.api.heroDbfForClass(klass);
    if (res.ok && res.dbfId) return { dbfId: res.dbfId };
    return { error: res.error ?? 'hero-missing' };
  } catch {
    return { error: 'hero-missing' };
  }
}

function builderHeroClass(): string {
  return (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
}

function builderFormat(): number {
  return (
    Number((document.getElementById('builder-format') as HTMLSelectElement | null)?.value) || 2
  );
}

/**
 * 「标准过滤表可能已过期」提示（X-07）：格式为标准且卡牌库哨兵 degraded 时显示；
 * 文案走 data-i18n，这里只管显隐。state 推送（renderActivePanels）与格式切换都会调到。
 */
export function renderBuilderStandardStaleHint(): void {
  const hint = document.getElementById('builder-standard-stale');
  if (!hint) return;
  hint.classList.toggle(
    'hidden',
    !builderStandardSetsStaleVisible(builderFormat(), liveState()?.hs.cardSetsDegraded),
  );
}

function applyBuilderStatus(): void {
  const problems = builderDraftProblems(builderCards, builderHeroClass());
  if (!problems.length) return;
  if (problems.includes('classConflict')) setBuilderMsg(t('builder.classConflict'), 'warn');
}

let builderSearchSeq = 0;

/** 当前搜索结果是按哪门界面语言 / 哪份卡库语言画的（IR-E-11） */
let builderResultsLangKey = '';

function builderLangKey(): string {
  const st = liveState();
  // cardsDb 也可能缺（首帧前 / 测试替身只给部分 state），链到底，别让搜索整条链抛 TypeError
  return `${st?.lang ?? ''}|${st?.cardsDb?.locale ?? ''}`;
}

/**
 * 切语言后重画搜索结果（IR-E-11 未完成的那一半）：结果行的卡名来自宿主卡库、职业后缀来自 i18n，
 * 都跟着语言走；列表却只在输入 / 筛选变化时重建，切语言后停在旧语言。卡库按新语言重载完
 * （cardsDb.locale 变了）要再查一次卡名才换过来，所以按「界面语言 | 卡库语言」判。
 * 没有结果行（没搜过 / 空结果）时什么都不做。
 */
export function refreshBuilderSearchForLang(): void {
  const results = document.getElementById('builder-results');
  if (!results?.querySelector('[data-card-id]')) return;
  if (builderResultsLangKey === builderLangKey()) return;
  void runBuilderSearch();
}

/** 上一次搜索留下的提示：新搜索开跑与回包时都清，不让过时的「无结果」挂着 */
function clearSearchMsg(): void {
  if (builderMsgFromSearch) setBuilderMsg('');
}

/** 请求在途：结果区铺 3 条骨架行 + aria-busy，别让旧结果冒充新查询的结果 */
function showSearchLoading(results: HTMLElement): void {
  const rows: HTMLElement[] = [];
  for (let i = 0; i < 3; i += 1) {
    const row = document.createElement('div');
    row.className = 'skel-row';
    row.setAttribute('aria-hidden', 'true');
    rows.push(row);
  }
  results.replaceChildren(...rows);
  results.setAttribute('aria-busy', 'true');
  // 上一轮的「无结果 / 已截断 / 失败」说的是旧查询，骨架旁边不该还挂着
  clearSearchMsg();
}

async function runBuilderSearch(): Promise<void> {
  const results = document.getElementById('builder-results');
  if (!results) return;
  const query =
    (document.getElementById('builder-search') as HTMLInputElement | null)?.value.trim() ?? '';
  const cardClass = builderHeroClass();
  const rarity =
    (document.getElementById('builder-rarity') as HTMLSelectElement | null)?.value ?? '';
  const type = (document.getElementById('builder-type') as HTMLSelectElement | null)?.value ?? '';
  const cost = (document.getElementById('builder-cost') as HTMLSelectElement | null)?.value ?? '';
  const format = builderFormat();
  const seq = ++builderSearchSeq;
  if (query.length < 2 && !cardClass) {
    results.innerHTML = '';
    results.removeAttribute('aria-busy');
    clearSearchMsg();
    return;
  }
  showSearchLoading(results);
  builderResultsLangKey = builderLangKey();
  let reply: Awaited<ReturnType<MainApi['searchCards']>>;
  try {
    reply = await ui.api.searchCards({ query, cardClass, rarity, type, cost, format });
  } catch {
    if (seq !== builderSearchSeq) return;
    results.replaceChildren();
    results.removeAttribute('aria-busy');
    setBuilderMsg(t('builder.searchFailed'), 'err', true);
    return;
  }
  if (seq !== builderSearchSeq) return;
  // 通过序号校验才动提示：乱序旧回包不得清掉新查询的提示
  results.removeAttribute('aria-busy');
  clearSearchMsg();
  results.innerHTML = '';
  const hits = reply.cards;
  if (!hits.length) {
    setBuilderMsg(t('builder.searchEmpty'), '', true);
    return;
  }
  // 截断与否由主进程说了算（search-cards 的 `truncated`），渲染层不再按条数猜
  if (reply.truncated) setBuilderMsg(t('builder.searchTruncated'), 'warn', true);
  for (const c of hits) {
    if (!c.dbfId) continue;
    const dbfId = c.dbfId;
    const row = document.createElement('button');
    row.type = 'button';
    // `card-row` 必须保留（CSS 字面声明被 renderShellFixes.test 锁住）；`.hm-cardrow` 是 34px 规范类
    row.className = 'card-row hm-cardrow';
    row.dataset.cardId = c.cardId;
    const klass = c.cardClass ? tEnum('class', c.cardClass) : '';
    builderRowBody(row, c.cost, c.name, klass, true, c.rarity);
    row.addEventListener('click', () => {
      // 总量与单卡份数上限（R-11）：满了给提示而不是静默不加
      const verdict = builderCanAdd(builderCards, dbfId, c.rarity);
      if (verdict === 'full') {
        setBuilderMsg(fmt('builder.full', { cap: DECK_MAX_SIZE }), 'err');
        return;
      }
      if (verdict === 'copies') {
        setBuilderMsg(t('builder.copiesCap'), 'err');
        return;
      }
      const exist = builderCards.find((x) => x.dbfId === dbfId);
      if (exist) exist.count = Math.min(builderMaxCopies(c.rarity), exist.count + 1);
      else
        builderCards.push({
          cardId: c.cardId,
          name: c.name,
          cost: c.cost,
          dbfId,
          count: 1,
          cardClass: c.cardClass,
          rarity: c.rarity,
          ...(c.classes?.length ? { classes: c.classes } : {}),
        });
      invalidateBuilderCode();
      setBuilderMsg('');
      applyBuilderStatus();
      renderBuilderList();
      // 加入草稿：该行 120ms accent 闪一下（§5.4），动画时长由 --hm-motion-fast 决定
      row.classList.remove('just-added');
      row.getBoundingClientRect();
      row.classList.add('just-added');
      window.setTimeout(() => row.classList.remove('just-added'), 120);
    });
    results.append(row);
  }
}

/**
 * 载入已有卡组码到草稿（U7）。
 *
 * 解码与卡牌明细都在主进程做（`decode-deck`）：渲染层只有 dbfId，没有按 dbfId 反查卡库的
 * 通道，为一份 30 张的卡组发 30 次 IPC 不合算。卡库未就绪时明细为空，草稿仍按 dbfId 建行，
 * 只是显示不出名字与费用——比整个拒绝载入好。
 */
async function loadBuilderCode(): Promise<void> {
  const input = document.getElementById('builder-load-code') as HTMLInputElement | null;
  const text = input?.value.trim() ?? '';
  if (!text) {
    setBuilderMsg(t('builder.loadEmpty'), 'err');
    return;
  }
  let res: Awaited<ReturnType<MainApi['decodeDeck']>>;
  try {
    res = await ui.api.decodeDeck(text);
  } catch {
    setBuilderMsg(t('builder.loadFail'), 'err');
    return;
  }
  if (!res.ok || !res.cards) {
    setBuilderMsg(t('builder.loadFail'), 'err');
    return;
  }

  const hero = document.getElementById('builder-hero') as HTMLSelectElement | null;
  if (hero && res.heroClass && BUILDER_CLASSES.includes(res.heroClass as BuilderClass)) {
    hero.value = res.heroClass;
    syncBuilderHeroTile();
  }
  const format = document.getElementById('builder-format') as HTMLSelectElement | null;
  if (format && res.format) format.value = String(res.format);

  builderCards.splice(0, builderCards.length);
  for (const c of res.cards) {
    builderCards.push({
      cardId: c.cardId || String(c.dbfId),
      // 卡库缺这张时的回退名与 Rust 卡组 VM 同为「#dbfId」（NEW-core-data-04）：同一套牌在组卡器与
      // 卡组页的排序键、显示一致（此前组卡器写裸数字，整理序里与「#」开头的位置不同）
      name: c.name || `#${c.dbfId}`,
      cost: c.cost,
      dbfId: c.dbfId,
      count: c.count,
      ...(c.cardClass ? { cardClass: c.cardClass } : {}),
      ...(c.rarity ? { rarity: c.rarity } : {}),
      ...(c.classes?.length ? { classes: c.classes } : {}),
    });
  }
  // 按费用再按名字排，和主进程给的顺序无关——草稿栏要稳定可读。卡名口径与 Rust 卡组 VM 行相同
  //（ICU zh-Hans-CN 整理序，不随系统区域 / 界面语言变，IR2-A-12）
  builderCards.sort(compareBuilderDraftCards);
  invalidateBuilderCode();
  renderBuilderList();
  renderBuilderStandardStaleHint();
  if (input) input.value = '';
  // 职业变了，搜索结果面也要跟着换；先等它跑完再写提示——runBuilderSearch 自己会写
  // `#builder-msg`（空结果时的 searchEmpty），顺序反了会把载入结果的提示盖掉。
  await runBuilderSearch();
  const sideboards = res.sideboards?.length ?? 0;
  setBuilderMsg(
    sideboards
      ? fmtPlural('builder.loadedWithSideboard', builderTotal(), { side: sideboards })
      : fmtPlural('builder.loaded', builderTotal()),
    sideboards ? 'warn' : 'ok',
  );
}

export function bindBuilderEvents(): void {
  fillBuilderHeroSelect();
  // 首屏就画草稿计数「0 / 30」与空环（D2-21：此前只剩一个空环，像在加载）
  renderBuilderList();
  primeBuilderSearch();
  const search = document.getElementById('builder-search') as HTMLInputElement | null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      void runBuilderSearch();
    }, 200);
  };
  search?.addEventListener('input', schedule);
  for (const id of [
    '#builder-hero',
    '#builder-type',
    '#builder-rarity',
    '#builder-cost',
    '#builder-format',
  ]) {
    document.querySelector(id)?.addEventListener('change', () => {
      if (id === '#builder-hero' || id === '#builder-format') invalidateBuilderCode();
      if (id === '#builder-hero') syncBuilderHeroTile();
      if (id === '#builder-format') renderBuilderStandardStaleHint();
      applyBuilderStatus();
      void runBuilderSearch();
    });
  }
  onAsync(document.getElementById('btn-builder-load'), 'click', loadBuilderCode);
  document.getElementById('builder-load-code')?.addEventListener('keydown', (e) => {
    // 回车即载入：这个输入框不在 <form> 里，不会有默认提交行为
    if ((e as KeyboardEvent).key === 'Enter') void loadBuilderCode();
  });
  document.getElementById('btn-builder-clear')?.addEventListener('click', () => {
    builderCards.splice(0, builderCards.length);
    invalidateBuilderCode();
    setBuilderMsg(t('builder.cleared'), 'ok');
    renderBuilderList();
  });
  const encode = async (): Promise<string | undefined> => {
    const problems = builderDraftProblems(builderCards, builderHeroClass());
    if (!builderCanEncode(problems)) {
      if (problems.includes('noClass')) setBuilderMsg(t('builder.needClass'), 'err');
      else if (problems.includes('empty')) setBuilderMsg(t('builder.needCards'), 'err');
      else if (problems.includes('tooMany') || problems.includes('tooManyKinds'))
        setBuilderMsg(fmt('builder.tooMany', { cap: DECK_MAX_SIZE }), 'err');
      else setBuilderMsg(t('builder.encodeFail'), 'err');
      return undefined;
    }
    const encodeProblem = builderEncodeProblem(builderCards);
    if (encodeProblem && encodeProblem !== 'empty') {
      setBuilderMsg(fmt('builder.tooMany', { cap: DECK_MAX_SIZE }), 'err');
      return undefined;
    }
    try {
      const hero = await heroDbfForBuilder();
      if (!hero.dbfId) {
        if (hero.error === 'no-class') setBuilderMsg(t('builder.needClass'), 'err');
        else if (hero.error === 'cards-unavailable')
          setBuilderMsg(t('builder.cardsUnavailable'), 'err');
        else setBuilderMsg(t('builder.heroMissing'), 'err');
        return undefined;
      }
      const res = await ui.api.encodeDeck({
        format: builderFormat(),
        heroes: [hero.dbfId],
        cards: builderCards.map((c) => [c.dbfId, c.count]),
      });
      const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
      if (res.ok && res.code && ta) {
        ta.value = res.code;
        builderCodeRev = builderDraftRev;
        if (!builderIsLegalDeck(problems)) setBuilderMsg(t('builder.encodedDraft'), 'warn');
        else setBuilderMsg(t('builder.encoded'), 'ok');
        return res.code;
      }
    } catch {
      /* IPC 拒绝与编码失败同一提示（R-07） */
    }
    setBuilderMsg(t('builder.encodeFail'), 'err');
    return undefined;
  };
  document.getElementById('btn-builder-encode')?.addEventListener('click', () => {
    void encode();
  });
  onAsync(document.getElementById('btn-builder-save'), 'click', async () => {
    const code = await encode();
    if (!code) return;
    const klass =
      (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
    const name = tEnum('class', klass) || t('builder.title');
    try {
      const saved = await ui.api.deckLibSave({ name, code, tags: [], notes: '' });
      setBuilderMsg(saved.ok ? t('builder.saved') : t('builder.saveFail'), saved.ok ? 'ok' : 'err');
      toast(saved.ok ? 'ok' : 'err', saved.ok ? t('toast.saved') : t('builder.saveFail'));
      if (saved.ok) void reloadDeckLib({ force: true });
    } catch {
      setBuilderMsg(t('builder.saveFail'), 'err');
      toast('err', t('builder.saveFail'));
    }
  });
  /** 复制卡组码：没有现成码就先编码一次；成功 / 失败都走 toast + 行内双写（§4.3） */
  const copyBuilderCode = async (): Promise<void> => {
    let code: string | undefined;
    if (builderCodeRev === builderDraftRev) {
      code = (document.getElementById('builder-code') as HTMLTextAreaElement | null)?.value;
    }
    if (!code) code = await encode();
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code);
      setBuilderMsg(t('settings.httpOverlay.copied'), 'ok');
      toast('ok', t('toast.copied'));
    } catch {
      setBuilderMsg(t('settings.httpOverlay.copyFailed'), 'err');
      toast('err', t('settings.httpOverlay.copyFailed'));
    }
  };
  onAsync(document.getElementById('btn-builder-copy'), 'click', copyBuilderCode);
  // `#builder-code` 右侧的图标按钮走同一条路径（§5.4）
  onAsync(document.getElementById('btn-builder-code-copy'), 'click', copyBuilderCode);
}
