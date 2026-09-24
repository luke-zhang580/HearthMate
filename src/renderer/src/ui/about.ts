/**
 * 「关于」对话框（F2-14）：点侧栏版本号打开。
 *
 * 此前界面里没有「这是哪个版本、从哪里来、出了问题找谁」的任何线索：补丁日内存偏移失配、原型库
 * 过期时状态页只说「等待适配」「待更新」，用户不知道新版从哪里来。这里给出：
 *   · 版本与构建信息（build.rs 注入的提交号 / 构建日期）；
 *   · 数据目录与应用日志目录（可打开）；
 *   · 发行来源：配置了更新源才给「检查更新」入口（D3：更新检查缺省不发网，未配置时整条不显示）；
 *   · 数据来源与授权状态（D-11「自用口径 + 如实标注」，文字与 README / NOTICE 同口径）；
 *   · 反馈方式（诊断包）。
 * 信息由主进程 `get-about-info` 一次性给出；失败时仍按 state 里已有的版本号出框，其余标「—」。
 */
import { t, fmt } from '../shared/i18n.js';
import { infoParagraph, showInfoDialog, type InfoDialogAction } from './infoDialog.js';

/** `get-about-info` 的回包（主进程 ipc/shell.rs） */
export interface AboutInfo {
  version: string;
  /** 构建时的提交号（短）；源码包构建拿不到 git 时为 `unknown` */
  commit: string;
  /** 构建日期（UTC，YYYY-MM-DD） */
  buildDate: string;
  /** 用户数据目录（设置 / 战绩 / 卡库缓存 / 备份） */
  dataDir: string;
  /** 应用自身日志目录 */
  logsDir: string;
  /** LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 所在目录（IR-G3-04）；旧宿主未升级时缺省 */
  licensesDir?: string;
  /** 配置的发布源（owner/repo）；未配置为空串 */
  updateRepo: string;
}

export interface AboutHost {
  getAboutInfo(): Promise<AboutInfo>;
  /** 打开数据目录 / 应用日志目录 / 许可证与第三方声明所在目录（IR-G3-04 新增 licenses） */
  openAppDir(kind: 'data' | 'logs' | 'licenses'): Promise<{ ok: boolean; error?: string }>;
  /** 回落用：state 里的版本号 */
  fallbackVersion(): string;
  /** 「检查更新」：跳到设置页更新检查那一行 */
  goUpdateSetting(): void;
  /** 「导出诊断包」：跳到状态页那颗按钮 */
  goDiagnostics(): void;
  /** 打开目录失败的反馈 */
  notifyFail(message: string): void;
}

/**
 * 数据来源与授权（D-11）：顺序即显示顺序；文字在 locales，与 NOTICE 同口径。
 *
 * IR-E-03：此前 cards / golden 两条把版权口径写反（说成 HearthSim 以 CC0 发布，
 * NOTICE §3 写的是 HearthstoneJSON 官方声明版权归暴雪；golden 的对局日志说成合成数据，
 * NOTICE §5 写的是 HearthSim hsreplay-test-data 的真实对局、CC0-1.0），firestone 一条
 * 把本该归 Blizzard 官网（NOTICE §3）的关联卡快照也算进了 Firestone 名下。这里按
 * NOTICE 逐条改正，并补上 NOTICE §3 / §4 里两条界面从未提过的运行期来源。
 */
export const ABOUT_SOURCE_KEYS: readonly string[] = [
  'about.source.cards',
  'about.source.relatedCards',
  'about.source.firestone',
  'about.source.archetypes',
  'about.source.golden',
  'about.source.blizzard',
];

function section(body: HTMLElement, titleKey: string): HTMLElement {
  const h = document.createElement('h3');
  h.className = 'about-h';
  h.textContent = t(titleKey);
  body.append(h);
  return h;
}

/** 目录行：标签 + 路径（可选中复制）+「打开」 */
function dirRow(labelKey: string, path: string, open: () => void): HTMLElement {
  const row = document.createElement('div');
  row.className = 'about-dir';
  const label = document.createElement('span');
  label.className = 'k';
  label.textContent = t(labelKey);
  const value = document.createElement('code');
  value.className = 'v';
  value.textContent = path || '—';
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn ghost xs';
  btn.textContent = t('about.open');
  btn.disabled = !path;
  btn.addEventListener('click', open);
  row.append(label, value, btn);
  return row;
}

/** 发布页地址（只认 owner/repo 形状，别的一律不拼链接） */
export function releasesUrl(repo: string): string | null {
  return /^[\w.-]+\/[\w.-]+$/.test(repo.trim())
    ? `https://github.com/${repo.trim()}/releases`
    : null;
}

async function openDir(host: AboutHost, kind: 'data' | 'logs' | 'licenses'): Promise<void> {
  try {
    const res = await host.openAppDir(kind);
    if (!res.ok) host.notifyFail(t('about.openFailed'));
  } catch {
    host.notifyFail(t('about.openFailed'));
  }
}

/** 打开「关于」；主进程取不到信息时按已知版本号降级出框 */
export async function openAbout(host: AboutHost): Promise<boolean> {
  let info: AboutInfo;
  try {
    info = await host.getAboutInfo();
  } catch {
    info = {
      version: host.fallbackVersion(),
      commit: '',
      buildDate: '',
      dataDir: '',
      logsDir: '',
      updateRepo: '',
    };
  }
  const releases = releasesUrl(info.updateRepo);
  const actions: InfoDialogAction[] = [
    { labelKey: 'about.feedback', closes: true, run: () => host.goDiagnostics() },
  ];
  // D3：更新源未配置时不给「检查更新」——那条路径整体禁用
  if (releases) {
    actions.unshift({
      labelKey: 'about.checkUpdates',
      closes: true,
      run: () => host.goUpdateSetting(),
    });
  }
  return showInfoDialog({
    title: t('about.title'),
    build: (body) => {
      body.append(
        infoParagraph(
          fmt('about.version', {
            v: info.version || host.fallbackVersion(),
            commit: info.commit || '—',
            date: info.buildDate || '—',
          }),
          'about-version',
        ),
      );
      section(body, 'about.dirs');
      body.append(
        dirRow('about.dataDir', info.dataDir, () => void openDir(host, 'data')),
        dirRow('about.logsDir', info.logsDir, () => void openDir(host, 'logs')),
        // IR-G3-04：此前找许可证 / 第三方声明只能去装目录翻，这里补一个入口
        dirRow('about.licensesDir', info.licensesDir ?? '', () => void openDir(host, 'licenses')),
      );
      section(body, 'about.release');
      body.append(
        infoParagraph(
          releases ? fmt('about.releaseFrom', { url: releases }) : t('about.releaseNone'),
        ),
      );
      section(body, 'about.sources');
      const list = document.createElement('ul');
      list.className = 'about-sources';
      for (const key of ABOUT_SOURCE_KEYS) {
        const li = document.createElement('li');
        li.dataset.sourceKey = key;
        li.textContent = t(key);
        list.append(li);
      }
      body.append(list);
      section(body, 'about.feedbackTitle');
      body.append(infoParagraph(t('about.feedbackHow')));
    },
    actions,
  });
}
