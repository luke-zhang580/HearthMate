// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 设置 AppSettings 与悬浮层几何 / 皮肤 / 云统计切片 / 计数器显隐等枚举

export type OverlayPos = { x: number, y: number, };

export type OverlaySize = { w: number, h: number, };

export type OverlayAnchorEdge = "left" | "right" | "center";

export type OverlayAnchor = { h: OverlayAnchorEdge, x: number, y: number, };

export type OverlayPixelPos = { x: number, y: number, anchor?: OverlayAnchor, readonly __unit?: 'px' };

export type OverlayRatioPos = { x: number, y: number, readonly __unit?: 'ratio' };

export type ExtraWinBounds = { x: number, y: number, w: number, h: number, };

export type OverlayPixelPosKey = "overlayPosDeck" | "overlayPosOpp" | "overlayPosBg" | "overlayPosArena" | "overlayPosMulligan" | "overlayPosOppHandMarkers";

export type OverlayRatioPosKey = "overlayPosStreamerMask" | "overlayPosStreamerMaskBg";

export type Lang = "zh-CN" | "en-US";

export type ProxyMode = "system" | "direct" | "manual";

export type ConstructedRankSlice = "legend-diamond" | "legend";

export type ConstructedTimeSlice = "last-patch" | "past-seven" | "past-three";

export type BgMmrSlice = "mmr-100";

export type BgTimeSlice = "last-patch" | "past-seven" | "past-three";

export type ArenaTimeSlice = "last-patch" | "current-season" | "past-3" | "past-7" | "past-20";

export type SkinBase = "dark" | "light" | "auto";

export type SkinBgMode = "color" | "image";

export type SkinBgFit = "cover" | "contain" | "tile";

export type SkinClassScheme = "wow" | "frame";

export type SkinSemanticScheme = "default" | "deuteranopia" | "tritanopia" | "high-contrast";

export type SkinTone = "dark" | "light";

export type SkinVM = { 
/**
 * `--hm-*` → 值，逐键写进 `documentElement.style`（底图 `--hm-panel-image` 的 `file://` 仍由渲染层换成资产协议地址）
 */
cssVars: Record<string, string>, 
/**
 * `html[data-base]`：真实底色的明暗（IR-E2-06，不是名义基底）
 */
base: SkinTone, 
/**
 * `html[data-tile-tone]`：卡图行所在面板面的明暗（IR-H2-02-r2；主窗与 base 同值）
 */
tileTone: SkinTone, 
/**
 * `html[data-class-scheme]`
 */
classScheme: SkinClassScheme, 
/**
 * `html[data-semantic-scheme]`
 */
semanticScheme: SkinSemanticScheme, 
/**
 * `--panel-alpha`（§7.7 预设钳制后的悬浮层不透明度）；主窗缺省
 */
panelAlpha?: number, };

export type SkinHostsVM = { main: SkinVM, overlay: SkinVM, };

export type SkinFrameVM = { 
/**
 * 主窗（基底 auto 时是系统深色那一套）
 */
main: SkinVM, 
/**
 * 悬浮层 / 独立面板窗（同上）
 */
overlay: SkinVM, 
/**
 * 基底「跟随系统」且系统偏好浅色时改用这两套；基底不是 auto 时缺省
 */
autoLight?: SkinHostsVM, };

export type SkinIssueCode = "imageSrc" | "tooLarge" | "jsonParse" | "notObject" | "schemaVersionInvalid" | "schemaVersionTooNew" | "badColor" | "badRgbTriple" | "maskOpaque" | "glassMinAlpha" | "motionReduce" | "classScheme" | "semanticScheme" | "v1SemanticOnly" | "unknownKeys" | "contrastFallback" | "warnAmber" | "hueGuard" | "contrastFixed";

export type SkinIssueParam = number | string;

export type SkinIssueVM = { 
/**
 * 提示码：模板键 `skin.issue.<code>`
 */
code: SkinIssueCode, 
/**
 * 模板变量（`{path}` / `{n}` / `{v}` …）；没有变量的码缺省
 */
params?: Record<string, SkinIssueParam>, };

export type UiMode = "normal" | "expert";

export type CounterVis = "auto" | "always" | "never";

export type CounterSideModes = { mine: CounterVis, opp: CounterVis, };

export type SpecialCounterId = "fatigue" | "died" | "drawn" | "played" | "atk" | "schools" | "corpses" | "corpsesSpent" | "excavate" | "dragons" | "maxResources" | "overload" | "spells" | "elementals" | "heroPower" | "menagerie" | "classPlayed" | "cthun" | "jade" | "galakrond" | "cthunShattered" | "pogo" | "watchPost" | "libram" | "relic" | "abyssalCurse" | "imbue" | "starship" | "secrets" | "holy" | "starshipPieces" | "spellsPlayed" | "combo" | "otherClass" | "shuffled" | "discovers" | "heroAttacks" | "elementalStreak" | "locationsUsed" | "damageOnTurn" | "dragonsSummoned" | "piratesSummoned" | "treants" | "treantsDead" | "earthenGolem" | "volatileSkeleton" | "elwynnBoar" | "chaoticTendril" | "ceaseless" | "dragonsInHand" | "notInDeck" | "overloadGame" | "spellMana" | "libramReduction" | "herald" | "kindred" | "rafaam";

export type AppSettings = { lang: Lang, overlayEnabled: boolean, overlayPreview: boolean, overlayScale: number, overlayOpacity: number, 
/**
 * 悬浮层根字号缩放（相对 13px，范围约 0.85–1.3）
 */
overlayFontScale: number, clickThroughLocked: boolean, showOpponentPanel: boolean, 
/**
 * 悬浮层模块：奥秘助手
 */
showSecrets: boolean, 
/**
 * 悬浮层模块：对手手牌标记层（贴在游戏对手手牌扇形上，Firestone 口径）
 */
showOppHandMarkers: boolean, 
/**
 * 悬浮层模块：机制计数器
 */
showCounters: boolean, 
/**
 * 各计数器双方 Auto/Always/Never；缺省全 auto
 */
counterModes: Record<SpecialCounterId, CounterSideModes>, 
/**
 * 悬浮层模块：墓地
 */
showGrave: boolean, 
/**
 * 悬浮层模块：回合计时 / 思考时间
 */
showTimer: boolean, 
/**
 * 悬浮层模块：对手牌库推算
 */
showOppDeckGuess: boolean, 
/**
 * 我方记牌器主列表：已抽走的牌灰显留在原位（true，默认）还是整行隐藏（false）
 */
overlayShowDrawn: boolean, 
/**
 * 卡牌行右端显示「下一抽 %」（超几何；悬停给 2 / 3 抽内累计）。默认开
 */
overlayDrawOdds: boolean, 
/**
 * 悬浮层模块：场上持续物（武器/任务/地标）
 */
showEffects: boolean, 
/**
 * 悬浮层模块：场上随从入场序（亡语顺序参考；构筑）
 */
showPlayOrder: boolean, 
/**
 * 悬浮层模块：酒馆战棋面板
 */
showBgPanel: boolean, 
/**
 * 悬浮层模块：发现/三选助手
 */
showDiscover: boolean, 
/**
 * 主窗口 / 悬浮层：今日会话摘要
 */
showSession: boolean, autoDetectDeck: boolean, hsPath: string, overlayPosDeck: OverlayPixelPos, overlayPosOpp: OverlayPixelPos, 
/**
 * 战棋面板位置；{-1,-1} 表示用默认角落
 */
overlayPosBg: OverlayPixelPos, 
/**
 * 竞技场逐 pick 评分面板位置
 */
overlayPosArena: OverlayPixelPos, 
/**
 * 留牌助手贴牌舞台位置；{-1,-1} 表示用默认居中
 */
overlayPosMulligan: OverlayPixelPos, 
/**
 * 对手手牌标记层舞台位置；{-1,-1} 表示用缺省几何（居中方形舞台）
 */
overlayPosOppHandMarkers: OverlayPixelPos, overlaySizeDeck: OverlaySize, overlaySizeOpp: OverlaySize, 
/**
 * 炉石不在前台时隐藏悬浮层（O1）。默认 true：Alt+Tab 出去后面板不该继续盖在别的窗口上。
 * 主播模式（遮罩必须常驻）与悬浮层预览为例外；侧车读不到前台状态时不隐藏（fail-open）。
 * /
 */
overlayHideWhenUnfocused: boolean, 
/**
 * 我方回合开始时任务栏闪烁提醒
 */
notifyTurnFlash: boolean, 
/**
 * 切换悬浮层的全局热键；空字符串=禁用
 */
hotkeyToggleOverlay: string, 
/**
 * 锁定 / 解锁鼠标穿透（O5）；空字符串=禁用
 */
hotkeyToggleLock: string, 
/**
 * 逐面板显隐（O5）：我方卡组 / 对手 / 战棋 / 竞技场；空字符串=禁用
 */
hotkeyPanelDeck: string, hotkeyPanelOpp: string, hotkeyPanelBg: string, hotkeyPanelArena: string, 
/**
 * 切换到卡组库里的下一套卡组；空字符串=禁用
 */
hotkeyNextDeck: string, 
/**
 * 常驻托盘图标（r15 U3）；false 时不建托盘，`minimize_to_tray` 随之被纠正为 false
 */
trayResident: boolean, 
/**
 * 关闭主窗口时最小化到托盘而非退出（需同时开启 trayResident）
 */
minimizeToTray: boolean, 
/**
 * 启动时直接最小化到托盘（需同时开启关窗最小化到托盘 minimizeToTray）
 */
startMinimized: boolean, 
/**
 * 开机自启
 */
autoLaunch: boolean, 
/**
 * 监听剪贴板中的卡组码
 */
clipboardWatch: boolean, 
/**
 * 主窗藏在托盘时识别到卡组码发系统通知（r15 R14；默认开，同一卡组码只发一次）
 */
clipboardNotify: boolean, 
/**
 * 启动后检查 GitHub Releases 更新
 */
checkUpdates: boolean, 
/**
 * 好友挑战（GT_VS_FRIEND）对局是否计入战绩；默认记录
 */
recordFriendlyMatches: boolean, 
/**
 * HDT 式独立面板窗口（双屏）；开启时隐藏全屏悬浮层（主播模式遮罩除外）
 */
extraWindows: boolean, 
/**
 * 我方卡组独立窗口 bounds
 */
extraWinDeckBounds: ExtraWinBounds, 
/**
 * 对手独立窗口 bounds
 */
extraWinOppBounds: ExtraWinBounds, 
/**
 * 战棋独立窗口 bounds
 */
extraWinBgBounds: ExtraWinBounds, 
/**
 * 竞技场独立窗口 bounds
 */
extraWinArenaBounds: ExtraWinBounds, 
/**
 * 对局自动联动 OBS 录制（obs-websocket v5）
 */
obsEnabled: boolean, 
/**
 * OBS WebSocket 地址
 */
obsUrl: string, 
/**
 * OBS WebSocket 密码（可空）
 */
obsPassword: string, 
/**
 * 允许连接非本机 OBS 地址（A-18）。默认 false：密码会派生鉴权材料发往对端，
 * 非 loopback 地址必须用户显式 opt-in 才连；未开时状态页给 hs.obsRemoteBlocked 提示。
 * /
 */
obsAllowRemote: boolean, 
/**
 * 我方回合开始时播放轻提示音
 */
turnSound: boolean, 
/**
 * 回合提示音量 0.1-1
 */
turnSoundVolume: number, 
/**
 * Twitch 聊天机器人开关
 */
twitchEnabled: boolean, 
/**
 * Twitch 频道名（不含 #）
 */
twitchChannel: string, 
/**
 * Twitch 机器人登录名。空则回退为频道名。
 * bot 账号与频道不同名时必须填写，否则 IRC NICK 对不上 Token。
 * /
 */
twitchNick: string, 
/**
 * Twitch OAuth token。内存中是明文；落盘经 Electron safeStorage 加密
 * （settings.json 里为 safeStorage:v1: 前缀）。加密不可用时才可能仍是明文。
 * /
 */
twitchOauth: string, 
/**
 * OBS 浏览器源 HTTP 服务开关
 */
httpOverlayEnabled: boolean, 
/**
 * OBS 浏览器源监听端口（仅 127.0.0.1）
 */
httpOverlayPort: number, 
/**
 * 联网拉取 Firestone 公开环境统计（默认开启）
 */
cloudStatsEnabled: boolean, 
/**
 * 演示模式（D5）：内置 data/meta-stats.json 是 `_sample: true` 的合成占位数。
 * 默认关闭——云统计关掉时宁可空着留换建议与胜率，也不拿伪造数字上屏；
 * 只有用户显式打开本开关（截图 / 演示）才让样本数据参与显示。
 * /
 */
metaDemoMode: boolean, 
/**
 * 出网代理（M4）：system=跟随系统（默认）；direct=不走代理；manual=用 proxyUrl。
 * 「跟随系统」在 Windows 上按系统代理设置逐个请求地址取代理（WinHTTP，IR2-D-02）：自动检测（WPAD）→
 * 设置脚本（PAC）→ 固定代理（ProxyServer，按 ProxyOverride 绕过）→ 直连；自动来源成功即以脚本结果为准，
 * 全不可用才回落固定代理；本机地址恒直连。进程设了 HTTP(S)_PROXY / ALL_PROXY 时以环境变量为准；
 * 其它平台只认环境变量。仍连不上时选 manual。
 * /
 */
proxyMode: ProxyMode, 
/**
 * 手动代理地址，如 http://127.0.0.1:7890 / socks5://127.0.0.1:1080；仅 proxyMode=manual 生效
 */
proxyUrl: string, 
/**
 * 国服官网卡库兜底（WP-4F / F1-08，缺省关闭）：HearthstoneJSON 卡图连不上时，
 * 按卡名去国服官网卡牌浏览器取中文整卡图；只发卡名，不发账号 / 设备 / 对局信息
 */
cnCardsFallback: boolean, 
/**
 * 构筑云统计段位切片（白名单）
 */
constructedRank: ConstructedRankSlice, 
/**
 * 构筑云统计时间窗（白名单）
 */
constructedTime: ConstructedTimeSlice, 
/**
 * 战棋英雄统计 MMR 切片（白名单）
 */
bgMmrSlice: BgMmrSlice, 
/**
 * 战棋英雄统计时间窗（白名单）
 */
bgTimeSlice: BgTimeSlice, 
/**
 * 竞技场云统计时间窗（白名单五档，见 hm-data `cloud::slices::ARENA_TIME_SLICES`）
 */
arenaTimeSlice: ArenaTimeSlice, 
/**
 * 实验性只读内存侧车（unityspy 风格）。
 * 只读进程内存、不注入、不修改游戏；默认开启。
 * /
 */
memoryReaderEnabled: boolean, 
/**
 * 主播模式：悬浮层在游戏画面对手名位置盖不透明遮罩贴片，
 * 并对广播 state / 战绩 IPC 中的对手名脱敏（底层存储不动）。
 * /
 */
streamerMode: boolean, 
/**
 * 主播遮罩整局常驻；false = 仅对局开始约 20 秒（覆盖 VS 加载画面时段）
 */
streamerMaskAlways: boolean, 
/**
 * 主播遮罩位置（屏幕比例 0–1，分辨率无关）；{-1,-1} 表示用默认位置
 */
overlayPosStreamerMask: OverlayRatioPos, 
/**
 * 战棋排行榜遮罩位置（屏幕比例 0–1）；{-1,-1} 表示用默认位置
 */
overlayPosStreamerMaskBg: OverlayRatioPos, 
/**
 * 当前主题预设 id；`custom:<slug>` 表示用户槽，故是 str 而非 enum
 */
skinPreset: string, 
/**
 * 基底明暗；light 时 html[data-base="light"] 生效，悬浮层 alpha 由 JS 钳 ≥.55。
 * `auto` = 跟随系统深浅色，由渲染层在注入 token 前解析成 dark / light。
 * /
 */
skinBase: SkinBase, 
/**
 * 背景：纯色或图片，二选一
 */
skinBgMode: SkinBgMode, 
/**
 * 纯色背景色（#rgb / #rrggbb / #rrggbbaa）
 */
skinBgColor: string, 
/**
 * 图片背景：`asset:<file>`（随包只读）或 userData/skins 下的 file:// 路径；空串 = 未设置
 */
skinBgImage: string, 
/**
 * 底图色罩强度 .3–.9（三处同值：简单层 range / SETTING_NUM_RANGES / 高级层 image.mask）
 */
skinBgMask: number, 
/**
 * 底图模糊 0–20px；只作用于底图自身，不模糊游戏画面
 */
skinBgBlur: number, 
/**
 * 底图铺法
 */
skinBgFit: SkinBgFit, 
/**
 * 强调色（全产品唯一强调色）
 */
skinAccent: string, 
/**
 * 职业色表：WoW 职业色 / 卡框色
 */
skinClassScheme: SkinClassScheme, 
/**
 * 色盲方案：替换 ok / err / sample 三色（warn 按方案例外处理）
 */
skinSemanticScheme: SkinSemanticScheme, 
/**
 * 高级层 token JSON（≤64KB）；只在 validateSkin.ok 时落盘
 */
skinAdvancedJson: string, 
/**
 * 五步就绪旅程是否走完；老用户由 v2→v3 迁移置 true
 */
onboardingDone: boolean, 
/**
 * 就绪旅程当前步 0–5
 */
onboardingStep: number, 
/**
 * 信息量档位；老用户由 v2→v3 迁移落 'expert'（不改现状）
 */
uiMode: UiMode, 
/**
 * 首启信息量改写前的设置快照（≤16 KB，按 UTF-8 字节计），供「恢复上次设置」回滚
 */
prevSettingsSnapshot: string, 
/**
 * 悬浮层教练提示已展示次数 0–9。
 * **只由主进程经 IPC `overlayHintShown()` 自增**：悬浮层不在写入白名单里（§7.5）。
 * /
 */
overlayHintsSeen: number, 
/**
 * 更新横幅「永久关闭」记住的版本号
 */
lastSeenVersion: string, 
/**
 * 跨局记住的置顶随从（cardId）；`bgPinsRemember` 为 false 时恒空（置顶只在本局内存里）
 */
bgPinnedMinions: Array<string>, 
/**
 * 跨局记住的置顶种族（`MURLOC` / `MECH` …）；同上
 */
bgPinnedRaces: Array<string>, 
/**
 * 置顶跨局记住（缺省 false = 只在本局有效）
 */
bgPinsRemember: boolean, 
/**
 * 磁盘 settings.json 版本。缺省视为 v1（历史无版本文件）。
 * 由主进程迁移管线维护，渲染进程不可写。
 * /
 */
settingsVersion: number, 
/**
 * 悬浮层 / 独立面板窗的渲染层：`ts`（出厂，出货 TS 悬浮层）/ `wasm`（hm-ui 悬浮层包，真机验收用）。
 * 下次建悬浮层 / 面板窗时生效；包里没有 hm-ui 悬浮层页时宿主回落 `ts` 并告警
 */
overlayEngine: OverlayEngine, 
/**
 * 主窗位置与内尺寸（逻辑像素；x/y=-1 表示按主屏工作区居中）。宿主另存外框左上角物理像素 px / py
 * 与显示器布局指纹 sig（契约不列）；布局变了退回居中
 */
mainWinBounds: ExtraWinBounds, };

export type OverlayEngine = "ts" | "wasm";
