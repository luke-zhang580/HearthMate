// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 整帧状态 AppState 与宿主面：炉石 / 侧车 / 存档问题 / 卡库 / 云统计 / meta

import type { ArenaDraftVM } from './arenaDraft.js';
import type { BgPanelVM, BgPoolVM, BgVM } from './battlegrounds.js';
import type { DeckVM } from './cards.js';
import type { BoardVM, CoinPlay, CounterBadgeVM, CountersVM, DiscoverVM, EffectsVM, GameVM, GraveVM, OppPanelVM, OppVM, SecretVM, SessionRecapVM } from './constructed.js';
import type { DeckPanelVM } from './deckPanel.js';
import type { OverlayVM } from './overlay.js';
import type { ArenaOfferVM, ArenaRedraftVM, WrTone } from './records.js';
import type { AppSettings, SkinFrameVM, UiMode } from './settings.js';

export type StoreKind = "matches" | "decks" | "quality" | "arena" | "settings" | "restore" | "config";

export type StoreIssueKind = "corrupt" | "read-error" | "archive-failed" | "persist-failed";

export type SecretIssueKind = "electron-ciphertext" | "missing" | "backend-error";

export type RestoreNoticeKind = "applied" | "deferred" | "failed" | "discarded";

export type RestoreNoticeVM = { kind: RestoreNoticeKind, files: number, attempts: number, error?: string, ts: number, };

export type StoreIssue = { store: StoreKind, kind: StoreIssueKind, ts: number, 
/**
 * 备份文件名（同目录）
 */
backup?: string, 
/**
 * 元素级损坏：丢弃条数
 */
dropped?: number, total?: number, detail?: string, };

export type DipRect = { x: number, y: number, width: number, height: number, };

export type HsWindowMode = "windowed" | "borderless" | "fullscreen" | "unknown";

export type HsWindowVM = { 
/**
 * 炉石客户区（悬浮层贴合此矩形）
 */
client: DipRect, 
/**
 * 所在显示器工作区；侧车未给 monitor 时缺省
 */
monitorWork?: DipRect, 
/**
 * 炉石是否在前台；侧车未给时缺省（未知不隐藏，fail-open）
 */
foreground?: boolean, minimized?: boolean, mode?: HsWindowMode, 
/**
 * GetDpiForWindow，96 = 100%
 */
dpi?: number, 
/**
 * 主进程收到该快照的时刻（epoch ms）
 */
updatedAt: number, };

export type RankMedal = { league?: number, stars?: number, legend?: number, starScale?: number, };

export type RankDetail = { standard?: RankMedal, wild?: RankMedal, };

export type RankTier = "bronze" | "silver" | "gold" | "platinum" | "diamond";

export type RankLabelVM = { 
/**
 * 传说名次（> 0）
 */
legend?: number, tier?: RankTier, 
/**
 * 段内级数：10 最低 … 1 最高
 */
n?: number, };

export type ArenaDeckFrameStat = { frames: number, firstTs: number, lastTs: number, };

export type MemReaderVM = { attached: boolean, scene?: number, rank?: string, bgRating?: number, 
/**
 * 战棋 Duo 分（内存 `DuosRating`，B3-11）；Duo 局的战绩取它而不是单人分
 */
bgDuosRating?: number, arenaChoices?: Array<string>, arenaPackages?: Array<Array<string>>, arenaPackagePopup?: Array<string>, error?: string, offsetsSuspect?: boolean, 
/**
 * 炉石窗口当前悬停卡；侧车读不到时缺省
 */
hoverCardId?: string, 
/**
 * 内存读到的商店 cardId（有则覆盖日志商店）
 */
bgShop?: Array<string>, 
/**
 * 结构化段位（标准/狂野）；展示串仍走 rank
 */
rankDetail?: RankDetail, 
/**
 * 内存读到的本局可用部落 TAG_RACE 整型，已映射为种族名
 */
bgRaces?: Array<string>, 
/**
 * 握手上报的侧车版本 / 偏移方案 / 能力清单（协议 v2 §2；老侧车缺省）
 */
sidecarVersion?: string, offsetsSchema?: string, capabilities?: Array<string>, 
/**
 * 协议 v2 §2：侧车实现（rust）与偏移表来源（embedded / file:&lt;path&gt;）
 */
sidecarImpl?: string, offsetsSource?: string, 
/**
 * A-01 影响度量：按「有/无进行中轮次 × 快照 none/empty/nonEmpty × scene」计数
 */
arenaDeckFrameStats?: Record<string, ArenaDeckFrameStat>, 
/**
 * 炉石进程在，但打不开（权限被拒：炉石 / 战网以管理员运行或安全软件拦截，F2-10）
 */
accessDenied?: boolean, 
/**
 * 选秀期没读到三张候选时的诊断串（类缺失 / 无单例 / 列表尺寸，F2-10）
 */
arenaMiss?: string, };

export type LoopHealthVM = { 
/**
 * 各循环 panic 后被退避重启的累计次数
 */
restarts: number, loops: Array<LoopHealthEntryVM>, };

export type LoopHealthEntryVM = { name: string, 
/**
 * 最近一次成功一拍（epoch ms，按 5 s 取整）；从未跑过时缺省
 */
lastTickAt?: number, restarts: number, };

export type PendingMatchWritesVM = { retrying: number, failed: number, spillError?: string, };

export type LostMatchesVM = { 
/**
 * 累计局数（本次运行）
 */
count: number, 
/**
 * 最近一次判定的时刻（epoch ms）
 */
lastAt: number, };

export type ArenaSeasonVM = { games: number, wins: number, losses: number, avgWins?: number, avgScore?: number, highWins: number, startTs: number, 
/**
 * 普通竞技场分列（5 胜 2 负，D-15）；本季没有该赛制的轮次时缺省
 */
normal?: ArenaSeasonModeVM, 
/**
 * 地下竞技场分列（12 胜 3 负）
 */
underground?: ArenaSeasonModeVM, };

export type ArenaSeasonModeVM = { games: number, wins: number, losses: number, 
/**
 * 场均胜场（只按已结束的轮次）
 */
avgWins?: number, 
/**
 * 高胜套数：普通 = 满 5 胜，地下 = 10 胜以上
 */
highWins: number, };

export type CatchupPhase = "scan" | "replay";

export type CatchupVM = { phase: CatchupPhase, bytesDone: number, bytesTotal: number, };

export type NetHealthVM = { 
/**
 * 离线快照模式：近期请求接连超时 / 连不上，已缩短超时、取消重试，
 * 卡名卡图以随包快照与本地缓存为主。i18n: status.net.slow
 */
slow: boolean, 
/**
 * 进入离线快照模式的时刻（epoch ms）；不在该模式时缺省
 */
slowSince?: number, 
/**
 * 国服官网卡库兜底已开启、但最近一次请求失败时的原因；可用 / 未开启时缺省。
 * i18n: status.net.cnFallbackUnavailable
 */
cnFallbackError?: string, };

export type IngestIssueKind = "catchup-skipped" | "read-failing" | "parse-errors" | "power-silent" | "arena-dropped" | "lines-skipped";

export type IngestIssue = { kind: IngestIssueKind, 
/**
 * 次数 / 条数 / 行数：读失败次数、解析异常条数、无事件的行数、丢弃的事件数
 */
n: number, 
/**
 * 涉及的日志文件（`Power.log` / `LoadingScreen.log` / …）；与具体文件无关时缺省
 */
file?: string, 
/**
 * 原始诊断（`os error 32`、解析异常的原行片段），只进悬停提示
 */
detail?: string, };

export type HotkeyFailureReason = "duplicate";

export type HotkeyRegisterFailure = { 
/**
 * 设置键（`hotkeyToggleOverlay` / `hotkeyToggleLock` / …）：设置页据此把错误挂到那一行
 */
key: string, 
/**
 * 加速键串（如 `Alt+H`）
 */
accel: string, 
/**
 * 失败原因（IR2-J-12）：缺省 = 系统拒绝注册（多为被其它程序占用）；`duplicate` = 与本应用
 * 另一项热键同一组合（见 `conflictsWith`）。i18n: status.hotkeyDuplicate / settings.hotkeyDuplicate
 */
reason?: HotkeyFailureReason, 
/**
 * `reason = duplicate` 时先用了这个组合的那一项设置键（设置页据此点名那一行）
 */
conflictsWith?: string, };

export type HsVM = { appVersion?: string, hsPath?: string, logsDir?: string, scene?: string, processRunning: boolean, 
/**
 * 进程探测失败（权限/WMI 等）；成功探测后清掉
 */
processDetectionError?: boolean, logConfigChanged?: boolean, logConfigError?: string, 
/**
 * 炉石在跑过了宽限期、最新会话目录里却没有对局日志（F2-01）；正常时缺省。
 * i18n: logConfig.silent
 */
logsSilent?: boolean, 
/**
 * 设置里的自定义安装目录没被采用的原因码（F2-05）：`shape` / `missing` / `notHs`。
 * i18n: settings.hsPath.reject.*
 */
hsPathRejected?: string, 
/**
 * 日志摄入故障；正常时缺省。i18n: status.logIngestError
 */
logIngestError?: string, 
/**
 * 常驻循环健康度（AR-05）。i18n: status.loopRestarts
 */
loopHealth?: LoopHealthVM, 
/**
 * 检测到的新版本号（如 v1.2.3）；无更新时缺省
 */
updateAvailable?: string, 
/**
 * 最近一次更新检查失败原因；成功后清掉，不弹窗打扰用户
 */
updateCheckError?: string, 
/**
 * 更新源（UPDATE_REPO）是否已配置；false 时更新检查为禁用态
 */
updateSourceConfigured: boolean, 
/**
 * 全局热键注册失败的加速键串。i18n: status.hotkeyRegisterFailed
 */
hotkeyRegisterError?: string, 
/**
 * 开机自启设置写入失败信息。i18n: status.autoLaunchFailed
 */
autoLaunchError?: string, 
/**
 * 战绩落库受控重试队列（T-02/T-04）。i18n: status.pendingMatches
 */
pendingMatchWrites?: PendingMatchWritesVM, 
/**
 * 本次运行没能保存的对局（C8）；一局没丢时缺省。i18n: status.lostMatches / lostMatch.toast
 */
lostMatches?: LostMatchesVM, 
/**
 * 战绩 / 卡组库 / 品质档案的存档问题。i18n: status.storeIssue.*
 */
storeIssues?: Array<StoreIssue>, 
/**
 * 本次启动「从备份恢复」的换入结论（B4-08）。i18n: status.restoreNotice.*
 */
restoreNotice?: RestoreNoticeVM, 
/**
 * OBS WebSocket 是否已连接（Identified）
 */
obsConnected?: boolean, 
/**
 * OBS 端存在非本端启动的录像（P3-28）
 */
obsForeignRecording?: boolean, 
/**
 * OBS 认证失败（缺密码/错密码）。i18n: status.obsAuthFailed
 */
obsAuthError?: string, 
/**
 * OBS 密码在设置加载时判定不可用的具体原因（IR-D-06）；密码本身缺失（从没填过）时
 * 缺省，只在「盘上曾经有过、现在读不出来」时才下发。i18n: status.obsSecretIssue.*
 */
obsSecretIssue?: SecretIssueKind, extraDeckWindowReady?: boolean, 
/**
 * Twitch IRC 机器人是否已连接
 */
twitchConnected?: boolean, 
/**
 * Twitch 登录失败原文。i18n: status.twitchAuthFailed
 */
twitchAuthError?: string, 
/**
 * 同 [`HsVM::obs_secret_issue`]，但对应 Twitch OAuth 令牌（IR-D-06）。
 * i18n: status.twitchSecretIssue.*
 */
twitchSecretIssue?: SecretIssueKind, 
/**
 * OBS 地址为非本机且未 opt-in 远程连接而被拒连。i18n: status.obsRemoteBlocked
 */
obsRemoteBlocked?: boolean, 
/**
 * OBS 浏览器源 HTTP 服务是否已就绪：缺省=功能关闭 / false=启动失败 / true=已监听
 */
httpOverlayReady?: boolean, 
/**
 * http-overlay.token 曾持久化但本机解不开而被重新生成。i18n: status.httpOverlay.tokenReset
 */
httpOverlayTokenReset?: boolean, 
/**
 * Firestone 数据源自报更新时间（epoch ms）
 */
cloudStatsUpdatedAt?: number, 
/**
 * 本地最近一次成功抓取时间
 */
cloudStatsFetchedAt?: number, 
/**
 * 全部端点 stale 回落时，所用那份过期缓存的落盘时间
 */
cloudStatsStaleAt?: number, 
/**
 * 实验性只读内存侧车状态；未启用时缺省
 */
memReader?: MemReaderVM, 
/**
 * 侧车上报的炉石窗口（协议 v2 §4），矩形已转成 DIP
 */
hsWindow?: HsWindowVM, 
/**
 * 本地竞技场**全量**轮次数（不限赛季窗口）
 */
arenaRunsTotal?: number, 
/**
 * 本赛季本地竞技场摘要
 */
arenaSeason?: ArenaSeasonVM, 
/**
 * 竞技场当前三选一评分；无可靠候选时缺省
 */
arenaOffer?: ArenaOfferVM, 
/**
 * Arena.log SetDraftMode；未读到时缺省
 */
arenaDraftMode?: string, 
/**
 * 卡牌库赛季哨兵。i18n: builder.standardSetsStale
 */
cardSetsDegraded?: boolean, 
/**
 * 冷启动日志追赶进度（L1）。空闲时缺省。
 */
catchup?: CatchupVM, 
/**
 * 地下竞技场输后重抽的整副排序与「可考虑替换」标记；不在重抽中时缺省
 */
arenaRedraft?: ArenaRedraftVM, 
/**
 * 数据源网络状况（WP-4F / F1-08）：离线快照模式、国服官网卡库兜底不可用时下发，
 * 一切正常时缺省。i18n: status.net.*
 */
netHealth?: NetHealthVM, 
/**
 * 日志摄入故障的结构化形态（IR-E-05）：渲染层按 i18n 拼句；`logIngestError` 仍是同一组
 * 问题的英文诊断串（只进悬停提示）。正常时缺省。i18n: status.ingest.*
 */
logIngestIssues?: Array<IngestIssue>, 
/**
 * 注册失败的全部全局热键（IR-E-08）：设置页把错误挂到各自那一行；`hotkeyRegisterError`
 * 仍是第一个失败的加速键。全部成功时缺省。i18n: status.hotkeyRegisterFailed
 */
hotkeyRegisterFailures?: Array<HotkeyRegisterFailure>, };

export type CardsDbStatus = "idle" | "downloading" | "ready" | "error";

export type CardsDbSource = "bundled" | "cache" | "network";

export type CardsDbRelatedError = { message: string, page?: number, attempts?: number, };

export type CardsDbFirestone = { version: string, related: number, };

export type CardsDbVM = { status: CardsDbStatus, locale: string, count: number, 
/**
 * 卡库正文下载进度；仅 `downloading` 阶段提供。
 */
downloadedBytes?: number, totalBytes?: number, error?: string, relatedError?: CardsDbRelatedError, firestone?: CardsDbFirestone, 
/**
 * 当前卡名数据的来源（D1）
 */
source?: CardsDbSource, 
/**
 * 当前数据对应的 HearthstoneJSON build 号（D2 过期判定依据）
 */
build?: number, 
/**
 * 游戏客户端 build（Power.log `BuildNumber`）高于卡库 build 时给出（B2-09）：
 * 补丁日卡库落后，新卡会显示成编号；后台已在刷新，界面据此提示
 */
gameBuild?: number, 
/**
 * 最近一次探测到的 HearthstoneJSON 线上 build（IR-C-09 / IR-E-13）；探测失败（离线）时缺省。
 * 卡库落后于游戏而它不比 `build` 新 = 数据源还没发布这个客户端 build（等待数据源，不是在下载）
 */
latestBuild?: number, 
/**
 * 卡库落后于游戏时下一次自动追版本的时刻（epoch ms，IR-E-13；同一游戏 build 前 12 h 每 30 min、之后每 3 h，IR-C-09-r1）；不落后 / 还没试过时缺省
 */
catchupNextAt?: number, };

export type MetaStatEntry = { 
/**
 * 胜率 0–100
 */
wr?: number, 
/**
 * 调度留牌率 0–100
 */
mullKeep?: number, mullWr?: number, wrN?: number, mullKeepN?: number, mullWrN?: number, wrReliable?: boolean, mullKeepReliable?: boolean, mullWrReliable?: boolean, wrSliced?: boolean, mullKeepSliced?: boolean, mullWrSliced?: boolean, };

export type MetaStatSource = "sample" | "local" | "cloud";

export type MetaStatSourceEntry = { wr?: MetaStatSource, mullKeep?: MetaStatSource, mullWr?: MetaStatSource, };

export type CloudArchetypeStat = { 
/**
 * 环境胜率 0–100
 */
wr: number, n: number, };

export type CloudSource = "Firestone";

export type CloudConstructedVM = { source: CloudSource, format: string, rank: string, time: string, 
/**
 * 数据源自报更新时间
 */
updatedAt?: number, 
/**
 * 本地抓取/缓存时间，与数据源更新时间分开展示
 */
fetchedAt?: number, aggregate: boolean, archetypeId?: number, archetypeName?: string, matchedCards?: number, 
/**
 * 命中单一原型后实际用上的先后手切片；未切或缺嵌套时缺省
 */
coinPlay?: CoinPlay, 
/**
 * Firestone 小写职业键，如 mage / deathknight
 */
opponentClass?: string, };

export type CloudArenaClassRow = { playerClass: string, games: number, wins: number, 
/**
 * 胜率 0–100
 */
wr: number, 
/**
 * `wr` 的色阶（WASM 批 1，职业梯队的胜率与细条）；宿主恒给
 */
wrTone?: WrTone, };

export type CloudArenaClassesVM = { underground?: Array<CloudArenaClassRow>, normal?: Array<CloudArenaClassRow>, };

export type CloudVM = { 
/**
 * 任一云端点降级（网络/结构校验失败）：UI 挂「数据源异常」徽标（P2-20c）
 */
degraded?: boolean, 
/**
 * 本地原型库标注的补丁与上游当前补丁主版本不一致（D12）
 */
archetypesStale?: boolean, 
/**
 * 本地原型库标注的补丁号（如 `36.2`）；只在 archetypesStale 为真时下发
 */
archetypesPatch?: string, 
/**
 * 原型名 → 环境胜率
 */
archetypes?: Record<string, CloudArchetypeStat>, constructed?: CloudConstructedVM, arenaClasses?: CloudArenaClassesVM, };

export type StatusGroup = "game" | "data" | "integrations" | "system";

export type StatusRowKind = "err" | "warn" | "unknown";

export type StatusHealthKind = "ok" | "warn" | "err";

export type StatusHealthRowVM = { 
/**
 * 行 id：状态页该行 `.v` 的元素 id（如 `st-hspath`）
 */
id: string, group: StatusGroup, kind: StatusRowKind, };

export type StatusGroupHealthVM = { group: StatusGroup, 
/**
 * 本组 err 行数
 */
err: number, 
/**
 * 本组 warn + unknown 行数
 */
pending: number, };

export type StatusPillVM = { 
/**
 * 文案键：`status.health.ok` / `status.health.pending` / `status.health.errors` / `status.health.err`
 */
key: string, n?: number, plural: boolean, };

export type StatusHealthVM = { kind: StatusHealthKind, err: number, warn: number, unknown: number, 
/**
 * 计入的行（err / warn / unknown），页面顺序
 */
rows: Array<StatusHealthRowVM>, 
/**
 * 四组各自的计数（页面顺序，恒四项）
 */
groups: Array<StatusGroupHealthVM>, 
/**
 * 结论条 / 侧栏胶囊复述的 err 行 id：安装目录 → 跟窗 → 日志配置 → 存档，其余按页面顺序（F2-03）
 */
firstErr?: string, 
/**
 * 第一条 warn 行 id（IR2-E-18）
 */
firstWarn?: string, 
/**
 * 第一条 unknown 行 id（IR-E-12）
 */
firstUnknown?: string, 
/**
 * 侧栏健康胶囊文案（首启旅程未完成时胶囊让位给就绪进度，由渲染层按 `settings.onboardingDone` 显隐）
 */
pill: StatusPillVM, };

export type StatusVM = { health: StatusHealthVM, 
/**
 * 「这个人玩竞技场」的现成信号（`app.ts` 的 `hasArenaContext`，普通模式下竞技场页签的显隐依据）：
 * 全量轮次数 / 本赛季轮次数 / 三选一评分 / SetDraftMode / 侧车候选 / 当前是竞技场局 /
 * 活动集战绩里有竞技场局，任一即真。「一经出现本次会话不再隐藏」的粘滞由渲染层保留
 */
arenaContext: boolean, 
/**
 * 状态页整页（WASM 批 2，M-01）：每行说哪句 / 什么色档 / 显不显 / 给什么动作、结论条、会话条，全由宿主判定
 */
page?: StatusPageVM, 
/**
 * 首启引导卡（WASM 批 2，M-02）：五步的完成判定与文案
 */
onboarding?: OnboardingVM, };

export type StatusTone = "ok" | "info" | "warn" | "err" | "unknown";

export type UiTextFormat = "localTime" | "clock" | "bytes";

export type UiText = { 
/**
 * 文案键
 */
key?: string, 
/**
 * 插值变量（`{name}` → 变量值渲染后的串）
 */
vars?: Record<string, UiText>, 
/**
 * 走复数时的计数（`fmtPlural(key, n, vars)`）
 */
plural?: number, 
/**
 * 字典里没有 `key` 时改用这段（TS `state.i18n[key] ?? fmtOr(…)` 一类回退）
 */
fallback?: UiText, 
/**
 * 原样文本
 */
raw?: string, 
/**
 * 分段：各段渲染后以分隔连接
 */
parts?: Array<UiText>, 
/**
 * 分段的分隔文案键（`list.sep` / `list.sepClause`）
 */
sepKey?: string, 
/**
 * 分段的字面分隔（` · ` / ` / ` / `; ` / 换行）；`sepKey` 优先
 */
sep?: string, 
/**
 * 本地化数值的格式
 */
format?: UiTextFormat, 
/**
 * 本地化数值（epoch ms / 字节数）
 */
num?: number, };

export type StatusActionKind = "deepLink" | "repickHsPath" | "recheck" | "copyLogConfig" | "enableOverlay" | "unlockOverlay" | "refreshCards" | "explain" | "exportDiagnostics" | "openBackups" | "openDataDir" | "openAbout" | "retryMemoryReader" | "togglePreview";

export type StatusActionVM = { kind: StatusActionKind, 
/**
 * 按钮文案键（`act.retry` / `act.goSettings` / …）
 */
labelKey: string, 
/**
 * `deepLink` 去往的设置行 id（`set-hspath` / `set-proxy-mode` / …）
 */
anchor?: string, 
/**
 * `explain` 弹出的文案键
 */
messageKey?: string, };

export type StatusPageRowVM = { 
/**
 * 行 id：该行 `.v` 的元素 id（`st-hspath` / `st-cards` / …）
 */
id: string, group: StatusGroup, tone: StatusTone, 
/**
 * `.v` 的文案（单行省略，悬停看全文）
 */
text: UiText, 
/**
 * 悬停在全文之后补的原文 / 诊断（TS `tipRaw` / `setTip` 附加段）：渲染后若 `.v` 文案已含这段则不补
 */
tipRaw?: UiText, 
/**
 * `.kv-act` 里的修复动作（页面顺序）
 */
actions: Array<StatusActionVM>, };

export type StatusPageGroupVM = { group: StatusGroup, text: UiText, };

export type StatusHeroVM = { 
/**
 * 结论条档位（同侧栏胶囊）
 */
tone: StatusHealthKind, 
/**
 * `#status-hero-lead` 的文案（单行省略，悬停看全文）
 */
lead: UiText, 
/**
 * err 态复述行的修复动作（行上的动作 + 登记了设置行时补的「去设置」）；排在常驻四颗之前，首颗为主按钮。
 * 「≤3 颗平铺、溢出不止一颗才进『更多』」的排版仍在渲染层
 */
fixes: Array<StatusActionVM>, };

export type StatusPreviewVM = { 
/**
 * 按钮文案键：`btn.overlayPreview.enable`（总开关关着）/ `.on` / `.off`
 */
labelKey: string, 
/**
 * 预览开着（`aria-pressed`，图标 `i-eye-off`，次要样式）
 */
on: boolean, };

export type SessionBgBucket = "solo" | "duo";

export type StatusSessionMetricVM = { 
/**
 * `data-metric`：`bgAvg` / `bgTop4` / `bgTop1`
 */
metric: string, 
/**
 * 标签文案键（Duo 桶换成 `session.metric.duo*`）
 */
labelKey: string, 
/**
 * 数值（`3.7` / `67%`）；缺省写「—」并加 `.empty`
 */
value?: string, };

export type StatusSessionVM = { 
/**
 * 首格 W-L 大数（`#st-session`）；缺省 = 空态「—」（未开会话 / 只打了战棋）
 */
value?: UiText, 
/**
 * 副行（`#st-session-sub`）
 */
sub: UiText, 
/**
 * 三格看哪个战棋桶；缺省 = 今天没打战棋，三格整组收起
 */
bucket?: SessionBgBucket, 
/**
 * 三格（有桶时恒三项、页面顺序；没有桶时空）
 */
metrics: Array<StatusSessionMetricVM>, };

export type StatusToastVM = { 
/**
 * 去重键（`restoreNotice.ts`）
 */
id: number, tone: StatusTone, text: UiText, 
/**
 * 常驻到用户关掉
 */
sticky: boolean, };

export type StatusPageVM = { 
/**
 * 露出的行，页面顺序（`index.html` 里 `.st-group` 的 DOM 顺序）
 */
rows: Array<StatusPageRowVM>, 
/**
 * 四组的组标题文案（页面顺序，恒四项）
 */
groups: Array<StatusPageGroupVM>, hero: StatusHeroVM, session: StatusSessionVM, preview: StatusPreviewVM, 
/**
 * 页脚「独占全屏下悬浮层无法显示」（`#status-tip`）露出：窗口模式未知或确为独占全屏
 */
footerTip: boolean, 
/**
 * 本次启动「从备份恢复」的结论 toast
 */
restoreToast?: StatusToastVM, };

export type OnboardStepVM = { done: boolean, err: boolean, 
/**
 * 进行中（序号位换成 loading 图标）
 */
loading: boolean, 
/**
 * `.state` 的文案
 */
text: UiText, 
/**
 * `.act` 里的按钮（第 5 步的分段控件是静态的，恒缺省）
 */
action?: StatusActionVM, };

export type OnboardToggleVM = { 
/**
 * 设置键（`memoryReaderEnabled` / `cloudStatsEnabled`）
 */
key: string, 
/**
 * 开关 `input` 的 id；标签 id 为 `<id>-lbl`、说明 id 为 `<id>-hint`
 */
id: string, 
/**
 * 标签文案键（开关叫什么、用来做什么）
 */
labelKey: string, 
/**
 * 说明文案键（读取 / 下载什么、关掉少什么）
 */
hintKey: string, 
/**
 * 设置当前值
 */
on: boolean, };

export type OnboardingVM = { 
/**
 * 引导未完成（`!settings.onboardingDone`）：卡片展开、侧栏胶囊让位给就绪进度
 */
active: boolean, 
/**
 * 五步（页面顺序，恒五项）
 */
steps: Array<OnboardStepVM>, 
/**
 * 已完成步数（侧栏 `status.readiness` 的 `{n}`、进度条 n / 5）
 */
ready: number, 
/**
 * 五步全绿（渲染层 400 ms 后折叠并写 `onboardingDone`）
 */
allDone: boolean, 
/**
 * 第 5 步分段的选中值；还没选过档时缺省（两项都不选中，IR2-G-11）
 */
uiModePick?: UiMode, 
/**
 * 第 4 步因「正在对局」而算完成、但还没落盘：渲染层应写 `{ onboardingStep: previewStepValue }`
 *（「开过又关掉预览」的会话记忆仍在渲染层，满足时同样写这个值）
 */
previewMarkDue: boolean, 
/**
 * 第 4 步落盘时要写的 `onboardingStep`（保留已选档那一位，IR-E-06 的位编码由宿主算）
 */
previewStepValue: number, 
/**
 * 卡片底部的就地开关（外审 U4，恒两项、页面顺序：内存读取、云统计）。跳过引导不另弹窗，状态页照旧
 */
toggles: Array<OnboardToggleVM>, };

export type AppState = { 
/**
 * 单调递增序号：preload/渲染端据此丢弃乱序到达的旧快照
 */
seq: number, arenaRevision: number, 
/**
 * 战绩存储发生追加/补全时递增；包括启动 catchup，不依赖 game.result 边沿
 */
matchesRevision: number, lang: string, i18n: Record<string, string>, settings: AppSettings, hs: HsVM, cardsDb: CardsDbVM, deck: DeckVM | null, opp: OppVM, game: GameVM, secrets: SecretVM | null, grave: GraveVM | null, 
/**
 * 场上随从入场序；无随从时 null
 */
board: BoardVM | null, counters: CountersVM | null, effects: EffectsVM | null, 
/**
 * 发现/三选；无进行中的选择时为 null
 */
discover: DiscoverVM | null, 
/**
 * 今日会话；无战绩时仍给出 0-0
 */
session: SessionRecapVM | null, bg: BgVM | null, bgPool: BgPoolVM | null, 
/**
 * 本地 meta 卡牌表现（胜率 / 调度留牌）；无数据时为 null
 */
metaStats: Record<string, MetaStatEntry> | null, 
/**
 * 逐卡逐指标来源
 */
metaStatsSources: Record<string, MetaStatSourceEntry> | null, 
/**
 * metaStats 来自内置演示样本时为 true
 */
metaStatsSample: boolean, 
/**
 * Firestone 公开云端统计摘要；未启用或无数据时为 null
 */
cloud: CloudVM | null, 
/**
 * 主窗壳的宿主 VM（WASM 批 1：健康汇总 / 竞技场上下文）；宿主每帧恒给，热帧里（不是分片）
 */
status?: StatusVM, 
/**
 * 悬浮层阶段机（WASM 批 4 O-00：场景 / 阶段标记 / 面板显隐 / 自动展开）；宿主每帧恒给，热帧里
 */
overlay?: OverlayVM, 
/**
 * 悬浮层计数徽章（WASM 批 4 O-03）：两侧要画的徽章，我方在前、各侧按计数器表顺序；宿主每帧恒给（关掉计数器 / 无数据时为空表）
 */
counterBadges?: Array<CounterBadgeVM>, 
/**
 * 皮肤（WASM 批 3，M-08）：主窗 / 悬浮层各自的令牌表与宿主属性，宿主按皮肤设置算好；低频分片（不进热帧）
 */
skin?: SkinFrameVM, 
/**
 * 竞技场选秀悬浮层（WASM 批 5 O-06）：舞台 / 独立竞技场窗要画的文案与色调；只在选秀界面进行中且不在对局时给，悬浮层类窗口专属（主窗帧不带）
 */
arenaDraft?: ArenaDraftVM, 
/**
 * 对手面板（WASM 批 4 O-02）：头部 chip 与提示（含云端环境胜率）、手牌分区计数、区块显隐、奥秘助手标题与演示数据；宿主每帧恒给，只发悬浮层类窗口
 */
oppPanel?: OppPanelVM, 
/**
 * 悬浮层构筑·卡组面板的面板级口径（WASM 批 4 O-01：告警行 / 底栏「今日」与思考胶囊）；宿主每帧恒给，热帧里、只发悬浮层类窗口
 */
deckPanel?: DeckPanelVM, 
/**
 * 战棋面板（WASM 批 5 O-05）：环境行 / 英雄行 / 候选 / 上次战斗 / 今日战棋 / 置顶 / 随从池派生；有战棋 VM 时宿主每帧给，只发悬浮层类窗口
 */
bgPanel?: BgPanelVM, };
