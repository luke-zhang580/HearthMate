/**
 * 状态页两条提示的行为（D-04 / D12）。
 *
 * 都是「有数据却说错话」类的问题：
 *   · 全部端点 stale 回落时 fetchedAt 缺省，此前会拿数据源自报的 updatedAt 写成「更新于 …」，
 *     用户以为刚刚同步过，其实手上是几天前的缓存；
 *   · 原型库标注补丁落后于上游主版本时，对手原型识别可能整体失准，状态页却一个字没提。
 * 这里在真实 index.html 的状态页 DOM 上驱动 renderCloudStatsRow / renderArchetypesRow，
 * 断言说哪一句、什么色档、行显不显。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

interface StatusRowsModule {
  renderCloudStatsRow(
    write: (sel: string, text: string, cls?: string) => void,
    i18n: {
      t(k: string): string;
      fmt(k: string, v: Record<string, string | number>): string;
      localTime(ms: number): string;
    },
    input: { degraded: boolean; updatedAt?: number; fetchedAt?: number; staleAt?: number },
  ): void;
  renderArchetypesRow(
    write: (sel: string, text: string, cls?: string) => void,
    i18n: {
      t(k: string): string;
      fmt(k: string, v: Record<string, string | number>): string;
      localTime(ms: number): string;
    },
    input: { stale: boolean; patch?: string },
  ): void;
  renderLoopHealthRow(
    write: (sel: string, text: string, cls?: string) => void,
    i18n: {
      t(k: string): string;
      fmt(k: string, v: Record<string, string | number>): string;
      fmtPlural(k: string, n: number, v?: Record<string, string | number>): string;
    },
    input: { restarts: number },
  ): void;
  renderNetHealthRow(
    write: (sel: string, text: string, cls?: string, act?: unknown) => void,
    i18n: {
      t(k: string): string;
      fmt(k: string, v: Record<string, string | number>): string;
    },
    input:
      | {
          slow: boolean;
          cnFallbackError?: string;
          relatedError?: string;
          cloudDegraded?: boolean;
          updateCheckError?: string;
        }
      | undefined,
    act?: { labelKey: string; run: () => void } | { labelKey: string; run: () => void }[] | null,
  ): string;
  renderRestoreRow(
    write: (sel: string, text: string, cls?: string, act?: unknown) => void,
    i18n: { fmt(k: string, v: Record<string, string | number>): string },
    notice:
      | { kind: 'applied' | 'deferred' | 'failed' | 'discarded'; attempts: number; error?: string }
      | undefined,
    act?: { labelKey: string; run: () => void } | null,
  ): void;
}

/** 记录 setV 调用；文案用 `键|参数` 形式，便于断言「说了哪一句、填了什么」 */
function writer(): {
  calls: { sel: string; text: string; cls?: string }[];
  write: (sel: string, text: string, cls?: string) => void;
} {
  const calls: { sel: string; text: string; cls?: string }[] = [];
  return { calls, write: (sel, text, cls) => calls.push({ sel, text, cls }) };
}

const I18N_FMT = (k: string, v: Record<string, string | number>): string =>
  `${k}|${Object.entries(v)
    .map(([key, val]) => `${key}=${String(val)}`)
    .join(',')}`;

const I18N = {
  t: (k: string) => k,
  fmt: I18N_FMT,
  localTime: (ms: number) => `T${ms}`,
  /** 复数走 `.one` 与否由 shared/i18n 决定；这里只记「按哪个数取复数」 */
  fmtPlural: (k: string, n: number, v: Record<string, string | number> = {}) =>
    I18N_FMT(k, { n, ...v }),
};

test('云端数据：stale 回落且未抓到新鲜数据时说「离线缓存」，不拿 updatedAt 冒充「更新于」', async () => {
  const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
  const { calls, write } = writer();
  mod.renderCloudStatsRow(write, I18N, {
    degraded: false,
    updatedAt: 1_700_000_000_000,
    fetchedAt: undefined,
    staleAt: 1_600_000_000_000,
  });
  assert.deepEqual(calls, [
    { sel: '#st-cloud', text: 'status.cloudStats.stale|t=T1600000000000', cls: 'warn' },
  ]);
});

test('云端数据：抓到新鲜数据后回到「更新于 …」，时间取数据源自报值', async () => {
  const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
  const { calls, write } = writer();
  mod.renderCloudStatsRow(write, I18N, {
    degraded: false,
    updatedAt: 1_700_000_000_000,
    fetchedAt: 1_800_000_000_000,
    staleAt: 1_600_000_000_000,
  });
  assert.deepEqual(calls, [
    { sel: '#st-cloud', text: 'status.cloudStats.on|t=T1700000000000', cls: 'ok' },
  ]);
});

test('云端数据：降级优先于其它三档（IR2-G-02：按 info 指去「网络」行，不再计 err）；全无时间戳时是「拉取中」', async () => {
  const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
  const degraded = writer();
  mod.renderCloudStatsRow(degraded.write, I18N, {
    degraded: true,
    staleAt: 1_600_000_000_000,
  });
  assert.deepEqual(degraded.calls, [
    { sel: '#st-cloud', text: 'status.cloudStats.degraded', cls: 'info' },
  ]);

  const pending = writer();
  mod.renderCloudStatsRow(pending.write, I18N, { degraded: false });
  assert.deepEqual(pending.calls, [
    { sel: '#st-cloud', text: 'status.cloudStats.pending', cls: 'warn' },
  ]);
});

test('原型库：过期才露出该行，文案带标注补丁号；不过期时收回', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const row = doc.querySelector('#st-archetypes-row')!;
    assert.ok(row.classList.contains('hidden'), '默认应当是收起的');

    const stale = writer();
    mod.renderArchetypesRow(stale.write, I18N, { stale: true, patch: '36.2' });
    assert.equal(row.classList.contains('hidden'), false, '过期时这一行必须露出来');
    assert.deepEqual(stale.calls, [
      { sel: '#st-archetypes', text: 'status.archetypes.stale|p=36.2', cls: 'warn' },
    ]);

    const fresh = writer();
    mod.renderArchetypesRow(fresh.write, I18N, { stale: false });
    assert.ok(row.classList.contains('hidden'));
    assert.deepEqual(fresh.calls, [], '不过期时不写这一行');
  });
});

test('原型库：补丁号缺失也要露出警告，只是填破折号', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const { calls, write } = writer();
    mod.renderArchetypesRow(write, I18N, { stale: true });
    assert.equal(doc.querySelector('#st-archetypes-row')!.classList.contains('hidden'), false);
    assert.equal(calls[0]!.text, 'status.archetypes.stale|p=—');
  });
});

test('追踪线程（AR-05）：重启过才露出「已重启 N 次」，没重启过收起', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const row = doc.querySelector('#st-loops-row')!;
    assert.ok(row.classList.contains('hidden'), '默认应当是收起的');

    const restarted = writer();
    mod.renderLoopHealthRow(restarted.write, I18N, { restarts: 3 });
    assert.equal(row.classList.contains('hidden'), false);
    assert.deepEqual(restarted.calls, [
      { sel: '#st-loops', text: 'status.loopRestarts|n=3', cls: 'warn' },
    ]);

    const healthy = writer();
    mod.renderLoopHealthRow(healthy.write, I18N, { restarts: 0 });
    assert.ok(row.classList.contains('hidden'));
    assert.deepEqual(healthy.calls, []);
  });
});

test('网络行（WP-4F / F1-08）：离线快照模式按 warn 露出并带去设置；正常时收起', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const row = doc.querySelector('#st-net-row')!;
    assert.ok(row, 'index.html 里要有网络行');
    assert.ok(row.classList.contains('hidden'), '默认应当是收起的');

    const calls: { sel: string; text: string; cls?: string; act?: unknown }[] = [];
    const act = { labelKey: 'act.goSettings', run: () => {} };
    mod.renderNetHealthRow(
      (sel, text, cls, a) => calls.push({ sel, text, cls, act: a }),
      I18N,
      { slow: true },
      act,
    );
    assert.equal(row.classList.contains('hidden'), false);
    assert.deepEqual(calls, [{ sel: '#st-net', text: 'status.net.slow', cls: 'warn', act }]);

    const healthy = writer();
    mod.renderNetHealthRow(healthy.write, I18N, undefined);
    assert.ok(row.classList.contains('hidden'));
    assert.deepEqual(healthy.calls, [], '正常时不写这一行');
    mod.renderNetHealthRow(healthy.write, I18N, { slow: false });
    assert.ok(row.classList.contains('hidden'));
  });
});

test('网络行（WP-4F / F1-08 + IR2-G-02）：国服官网卡库不可用如实露出原因、按 warn 计；与离线快照模式同时成立时两句都写', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const row = doc.querySelector('#st-net-row')!;
    const cnOnly = writer();
    mod.renderNetHealthRow(cnOnly.write, I18N, { slow: false, cnFallbackError: 'HTTP 503' });
    assert.equal(row.classList.contains('hidden'), false);
    assert.deepEqual(cnOnly.calls, [
      { sel: '#st-net', text: 'status.net.cnFallbackUnavailable|err=HTTP 503', cls: 'warn' },
    ]);
    const both = writer();
    mod.renderNetHealthRow(both.write, I18N, { slow: true, cnFallbackError: 'HTTP 503' });
    assert.deepEqual(both.calls, [
      {
        sel: '#st-net',
        text: 'status.net.slow · status.net.cnFallbackUnavailable|err=HTTP 503',
        cls: 'warn',
      },
    ]);
  });
});

test('IR2-E-35 残留（r8）：国服兜底失败的宿主英文原文不进网络行正文（换短因），原文进悬停', async () => {
  await withDom(hostBodyHtml('index'), async () => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const raw =
      'cn cards request failed: error sending request for url (https://hs.blizzard.cn/action/cards/query)';
    const net = writer();
    const tip = mod.renderNetHealthRow(net.write, I18N, { slow: false, cnFallbackError: raw });
    // 修前：`status.net.cnFallbackUnavailable|err=cn cards request failed: error sending request …`
    assert.deepEqual(net.calls, [
      { sel: '#st-net', text: 'status.net.cnFallbackUnavailable|err=err.kind.net', cls: 'warn' },
    ]);
    assert.doesNotMatch(net.calls[0]!.text, /cn cards|error sending|https?:/);
    assert.match(tip, /cn cards request failed: error sending request/, '原文没进悬停');
    // 熔断冷却中：本地化短因
    const paused = writer();
    mod.renderNetHealthRow(paused.write, I18N, {
      slow: true,
      cnFallbackError: 'cn cards fallback paused after repeated failures',
    });
    assert.equal(
      paused.calls[0]!.text,
      'status.net.slow · status.net.cnFallbackUnavailable|err=status.net.cnReason.paused',
    );
  });
});

test('IR2-G-02：衍生关系 / 云统计 / 更新检查联网失败合并进「网络」一行按 warn 计，宿主原文只进悬停', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const row = doc.querySelector('#st-net-row')!;
    assert.equal(doc.querySelector('#st-related-row'), null, '「衍生关系」单独一行已并入网络行');
    const calls: { sel: string; text: string; cls?: string; act?: unknown }[] = [];
    const acts = [
      { labelKey: 'act.retry', run: () => {} },
      { labelKey: 'act.goSettings', run: () => {} },
    ];
    const tip = mod.renderNetHealthRow(
      (sel, text, cls, a) => calls.push({ sel, text, cls, act: a }),
      I18N,
      {
        slow: false,
        relatedError: 'getaddrinfo ENOTFOUND api.hearthstonejson.com',
        cloudDegraded: true,
        updateCheckError: 'network timeout',
      },
      acts,
    );
    assert.equal(row.classList.contains('hidden'), false);
    assert.equal(calls.length, 1, '同类失败只写一行');
    assert.deepEqual(calls[0], {
      sel: '#st-net',
      text: 'status.net.enhancementsDown|items=status.net.item.related / status.net.item.cloud / status.net.item.update',
      cls: 'warn',
      act: acts,
    });
    // 正文不带英文系统串；原文作为返回值交给调用方挂进悬停
    assert.doesNotMatch(calls[0]!.text, /getaddrinfo|timeout/);
    assert.match(tip, /getaddrinfo ENOTFOUND/);
    assert.match(tip, /network timeout/);

    // 只有一项失败也露出；全都恢复即收起
    const one = writer();
    mod.renderNetHealthRow(one.write, I18N, { slow: false, cloudDegraded: true });
    assert.deepEqual(one.calls, [
      {
        sel: '#st-net',
        text: 'status.net.enhancementsDown|items=status.net.item.cloud',
        cls: 'warn',
      },
    ]);
    const healthy = writer();
    assert.equal(mod.renderNetHealthRow(healthy.write, I18N, { slow: false }), '');
    assert.ok(row.classList.contains('hidden'));
    assert.deepEqual(healthy.calls, []);
  });
});

test('IR2-E-09：「从备份恢复」延期 / 丢弃按 warn、失败按 err 常驻「数据」组（带打开备份目录），成功不占行', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<StatusRowsModule>('ui/statusRows.js');
    const row = doc.querySelector('#st-restore-row')!;
    assert.ok(row, 'index.html 里要有「从备份恢复」结论行');
    assert.ok(
      row.closest('.st-group[data-group="data"]'),
      '结论行应在「数据」组（计入组头与结论条）',
    );
    assert.ok(row.classList.contains('hidden'), '默认应当是收起的');
    const act = { labelKey: 'act.openBackup', run: () => {} };
    const cases = [
      ['deferred', 'status.restoreNotice.deferred|n=2,error=EBUSY', 'warn'],
      ['discarded', 'status.restoreNotice.discarded|n=2,error=EBUSY', 'warn'],
      ['failed', 'status.restoreNotice.failed|n=2,error=EBUSY', 'err'],
    ] as const;
    for (const [kind, text, cls] of cases) {
      const calls: { sel: string; text: string; cls?: string; act?: unknown }[] = [];
      mod.renderRestoreRow(
        (sel, t, c, a) => calls.push({ sel, text: t, cls: c, act: a }),
        { fmt: I18N_FMT },
        { kind, attempts: 2, error: 'EBUSY' },
        act,
      );
      assert.equal(
        row.classList.contains('hidden'),
        false,
        `${kind}：应露出（修前只有 6 秒 toast）`,
      );
      assert.deepEqual(calls, [{ sel: '#st-restore', text, cls, act }], kind);
    }
    const applied = writer();
    mod.renderRestoreRow(applied.write, { fmt: I18N_FMT }, { kind: 'applied', attempts: 0 });
    assert.ok(row.classList.contains('hidden'), '成功只 toast，不占状态行');
    assert.deepEqual(applied.calls, []);
    mod.renderRestoreRow(applied.write, { fmt: I18N_FMT }, undefined);
    assert.ok(row.classList.contains('hidden'));
  });
});
