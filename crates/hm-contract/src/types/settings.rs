//! 设置：悬浮层尺寸与位置（锚边 + 比例）、独立窗口边界、语言、代理、各页切片、界面模式、`AppSettings` 与出厂值，以及从整份设置抄出皮肤设置。

use super::*;

/* ═════════════════════════ 悬浮层几何与设置 ═════════════════════════ */

contract! {
    /// 悬浮层尺寸。
    pub struct OverlaySize {
        pub w: f64,
        pub h: f64,
    }
}

/* ───── 悬浮层位置的「锚边 + 比例」 ───── */

/// 悬浮层位置的水平锚边。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OverlayAnchorEdge {
    /// 贴客户区左缘：`x` = 面板左缘距左缘 ÷ 客户区宽
    #[default]
    #[serde(rename = "left")]
    Left,
    /// 贴客户区右缘：`x` = 面板右缘距右缘 ÷ 客户区宽
    #[serde(rename = "right")]
    Right,
    /// 舞台类（留牌 / 三选一 / 对手手牌标记，内容按客户区高缩放并水平居中）：
    /// `x` = 相对缺省（居中）落位的水平偏移 ÷ 客户区**高**，取值 −2…2
    #[serde(rename = "center")]
    Center,
}

contract! {
    /// 悬浮层位置的「锚边 + 比例」：按「贴哪条边、离边多远（占客户区的比例）」存，换分辨率 /
    /// 窗口化 / DPI 之后面板仍落在同一相对位置；`y` 一律是上缘 ÷ 客户区高（炉石 UI 纵向随
    /// 客户区高等比缩放）。挂在 [`OverlayPixelPos::anchor`] 上；渲染层只按它落位。
    pub struct OverlayAnchor {
        pub h: OverlayAnchorEdge,
        pub x: f64,
        pub y: f64,
    }
}

/// 以**像素**记忆位置的悬浮层设置值。
///
/// 像素位与比例位（[`OverlayRatioPos`]）是两个独立结构体，类型上互不兼容，不会混写进同一个设置键。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OverlayPixelPos {
    pub x: f64,
    pub y: f64,
    /// 锚边 + 比例，渲染层只按它落位；缺省或不合法 = 没有锚点，按缺省落位（出厂值与复位都写不带锚点的
    /// `{-1,-1}`）；`x` / `y` 渲染层不读，只用来认拖动提交的宿主回显。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<OverlayAnchor>,
}

impl OverlayPixelPos {
    /// 未设置（使用默认落位）的像素位哨兵，与 [`AppSettings::default`] 及 `sanitize_pixel_pos` 同口径。
    #[must_use]
    pub const fn unset() -> Self {
        Self {
            x: -1.0,
            y: -1.0,
            anchor: None,
        }
    }
}

/// 以 **0–1 屏幕比例**记忆位置的悬浮层设置值（主播遮罩贴片），与 [`OverlayPixelPos`] 互不兼容。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OverlayRatioPos {
    pub x: f64,
    pub y: f64,
}

contract! {
    /// 独立面板窗口的位置与尺寸；x/y=-1 表示居中偏移。
    ///
    /// 线上是平铺的 `x` / `y` / `w` / `h` 四个字段。
    pub struct ExtraWinBounds {
        pub x: f64,
        pub y: f64,
        pub w: f64,
        pub h: f64,
    }
}

/// `AppSettings.lang`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
}

impl Lang {
    /// 语言标签 → 界面语言。`zh` 开头（不分大小写：`zh-CN`、`zh_CN.UTF-8`、`zh-Hant`、卡库语言 `zhCN`）是中文，
    /// 其余非空标签一律按英文；空串没有信息，取出厂语言（中文）。
    #[must_use]
    pub fn from_tag(tag: &str) -> Self {
        let zh = tag
            .get(..2)
            .is_some_and(|head| head.eq_ignore_ascii_case("zh"));
        if zh || tag.is_empty() {
            Self::ZhCn
        } else {
            Self::EnUs
        }
    }

    /// 线上值（`AppSettings.lang` 的取值）：`zh-CN` / `en-US`。
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 卡库与卡图的语言段（HearthstoneJSON）：`zhCN` / `enUS`。
    #[must_use]
    pub const fn card_locale(self) -> &'static str {
        match self {
            Self::ZhCn => "zhCN",
            Self::EnUs => "enUS",
        }
    }

    /// 暴雪官网卡牌检索的 `locale` 参数：`zh_CN` / `en_US`。
    #[must_use]
    pub const fn official_locale(self) -> &'static str {
        match self {
            Self::ZhCn => "zh_CN",
            Self::EnUs => "en_US",
        }
    }

    /// 两字母语言码（原型库按它取名字）：`zh` / `en`。
    #[must_use]
    pub const fn short(self) -> &'static str {
        match self {
            Self::ZhCn => "zh",
            Self::EnUs => "en",
        }
    }
}

/// `AppSettings.overlayCountersLayout`：计数器布局模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayCountersLayout {
    #[default]
    Panel,
    Hub,
    Both,
}

impl OverlayCountersLayout {
    /// 线上枚举字面量。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Hub => "hub",
            Self::Both => "both",
        }
    }
}

const fn default_counters_hub_scale() -> f64 {
    1.0
}

const fn default_true() -> bool {
    true
}

/// `AppSettings.assemblePoolSort`：37.2 拼装浮窗排序口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssemblePoolSort {
    /// 按出现率降序（默认）
    #[default]
    Appearance,
    /// 按选取率降序
    PickRate,
}

impl AssemblePoolSort {
    /// 线上枚举字面量。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::PickRate => "pickRate",
        }
    }
}

/// `AppSettings.mulliganLingerMode`：留牌确认后的驻留时长模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MulliganLingerMode {
    /// 确认后立即收起
    #[serde(rename = "off")]
    Off,
    /// 确认后驻留 5 秒（默认）
    #[default]
    #[serde(rename = "5")]
    Sec5,
    /// 确认后驻留 10 秒
    #[serde(rename = "10")]
    Sec10,
    /// 持续驻留直到手动关闭或对局结束
    #[serde(rename = "persist")]
    Persist,
}

/// `AppSettings.mulliganCoinFilter`：留牌统计先后手筛选。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MulliganCoinFilter {
    /// 跟随当前对局先后手（默认）
    #[default]
    Auto,
    /// 不限先后手
    All,
    /// 仅先手
    Play,
    /// 仅后手
    Coin,
}

/// `AppSettings.mulliganOppFilter`：留牌统计对阵职业筛选。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MulliganOppFilter {
    /// 当前对阵职业（默认）
    #[default]
    Current,
    /// 全部职业
    All,
}

/// `AppSettings.mulliganDataSource`：留牌统计数据来源（双显 / 社区 / 个人）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MulliganDataSource {
    /// 社区与个人同时展示（默认）
    #[default]
    Both,
    /// 仅社区云端统计
    Community,
    /// 仅个人历史统计
    Personal,
}

/// `AppSettings.oppShowArenaLegendaryBuckets`：竞技场对手记牌器「推测传说卡牌包」展示方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OppArenaLegendaryBucketsMode {
    /// 默认折叠（点击标题展开）
    #[default]
    Collapsed,
    /// 默认展开
    Expanded,
    /// 关闭不显示
    Off,
}

/// `AppSettings.proxyMode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ProxyMode {
    /// 跟随系统（默认）：Windows 按 WinHTTP 逐地址解析 WPAD / PAC / 固定代理，其它平台认代理环境变量
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "direct")]
    Direct,
    #[serde(rename = "manual")]
    Manual,
}

/// `AppSettings.constructedRank`：构筑云统计段位切片（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConstructedRankSlice {
    #[default]
    #[serde(rename = "legend-diamond")]
    LegendDiamond,
    #[serde(rename = "legend")]
    Legend,
}

/// `AppSettings.constructedTime`：构筑云统计时间窗（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConstructedTimeSlice {
    #[default]
    #[serde(rename = "last-patch")]
    LastPatch,
    #[serde(rename = "past-seven")]
    PastSeven,
    #[serde(rename = "past-three")]
    PastThree,
}

/// `AppSettings.bgMmrSlice`：战棋英雄统计 MMR 切片（白名单，上游目前只有一档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BgMmrSlice {
    #[default]
    #[serde(rename = "mmr-100")]
    Mmr100,
}

/// `AppSettings.bgTimeSlice`：战棋英雄统计时间窗（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BgTimeSlice {
    #[default]
    #[serde(rename = "last-patch")]
    LastPatch,
    #[serde(rename = "past-seven")]
    PastSeven,
    #[serde(rename = "past-three")]
    PastThree,
}

/// `AppSettings.arenaTimeSlice`：竞技场云统计时间窗（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArenaTimeSlice {
    #[default]
    #[serde(rename = "last-patch")]
    LastPatch,
    #[serde(rename = "current-season")]
    CurrentSeason,
    #[serde(rename = "past-3")]
    Past3,
    #[serde(rename = "past-7")]
    Past7,
    #[serde(rename = "past-20")]
    Past20,
}

/// `AppSettings.uiMode`：信息量档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiMode {
    #[default]
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "expert")]
    Expert,
}

contract_custom_default! {
    /// 应用设置。新增字段须同步出厂值、设置校验与界面 schema；当前版本的文件缺键时，读盘按出厂值补齐。
    ///
    /// [`Default`] 提供出厂设置；皮肤字段须与默认皮肤配置保持一致。
    pub struct AppSettings {
        pub lang: Lang,
        pub overlay_enabled: bool,
        pub overlay_preview: bool,
        pub overlay_scale: f64,
        pub overlay_opacity: f64,
        /// 悬浮层根字号缩放（相对 13px，范围约 0.85–1.3）
        pub overlay_font_scale: f64,
        pub click_through_locked: bool,
        #[serde(default = "crate::hotkey::default_pool_hold")]
        pub pool_scroll_binding: String,
        /// 37.2 拼装三列浮窗排序方式（`appearance` / `pickRate`）
        #[serde(default)]
        pub assemble_pool_sort: AssemblePoolSort,
        /// 起手留牌助手确认后的驻留时长（`off` / `5` / `10` / `persist`）
        #[serde(default)]
        pub mulligan_linger_mode: MulliganLingerMode,
        /// 起手留牌助手先后手切片（`auto` / `all` / `play` / `coin`）
        #[serde(default)]
        pub mulligan_coin_filter: MulliganCoinFilter,
        /// 起手留牌助手对阵职业切片（`current` / `all`）
        #[serde(default)]
        pub mulligan_opp_filter: MulliganOppFilter,
        /// 起手留牌助手数据源（`both` / `community` / `personal`）
        #[serde(default)]
        pub mulligan_data_source: MulliganDataSource,
        /// 竞技场侧栏在三选一舞台开启时是否常显当前候选与礼包子卡（默认开）
        #[serde(default = "default_true")]
        pub arena_show_current_options: bool,
        /// 手牌攻防增益/减益提示（如 `+2/+2`，默认开）
        #[serde(default = "default_true")]
        pub overlay_show_stats_change: bool,
        /// 将疫病 / 抽到时施放牌浮置牌库顶部并附合并抽中率（默认开）
        #[serde(default = "default_true")]
        pub overlay_show_plagues_on_top: bool,
        /// 我方手牌按区域顺序排列（true）还是按法力值排序（false）
        #[serde(default = "default_true")]
        pub sort_hand_by_zone_order: bool,
        pub show_opponent_panel: bool,
        /// 悬浮层模块：奥秘助手
        pub show_secrets: bool,
        /// 悬浮层模块：对手手牌标记层（贴在游戏对手手牌扇形上，Firestone 口径）
        pub show_opp_hand_markers: bool,
        /// 悬浮层模块：机制计数器
        pub show_counters: bool,
        /// 计数器显示布局：嵌入面板底部（`panel`）、独立双列中枢（`hub`）或同时显示（`both`）
        #[serde(default)]
        pub overlay_counters_layout: OverlayCountersLayout,
        /// 独立双列计数器中枢缩放倍率（0.7–1.4，默认 1.0）
        #[serde(default = "default_counters_hub_scale")]
        pub overlay_counters_hub_scale: f64,
        /// 各计数器双方 Auto/Always/Never；缺省全 auto
        pub counter_modes: CounterModes,
        /// 悬浮层模块：墓地
        pub show_grave: bool,
        /// 悬浮层模块：回合计时 / 思考时间
        pub show_timer: bool,
        /// 悬浮层模块：对手牌库推算
        pub show_opp_deck_guess: bool,
        /// 悬浮层模块：竞技场对手推测传说卡牌包（`collapsed` / `expanded` / `off`，默认折叠）
        #[serde(default)]
        pub opp_show_arena_legendary_buckets: OppArenaLegendaryBucketsMode,
        /// 我方记牌器主列表：已抽走的牌灰显留在原位（true，默认）还是整行隐藏（false）
        pub overlay_show_drawn: bool,
        /// 卡牌行右端显示「下一抽 %」（超几何；悬停给 2 / 3 抽内累计）。默认开
        pub overlay_draw_odds: bool,
        /// 悬浮层模块：场上持续物（武器/任务/地标）
        pub show_effects: bool,
        /// 悬浮层模块：场上随从入场序（亡语顺序参考；构筑）
        pub show_play_order: bool,
        /// 悬浮层模块：战场上叠加随从登场顺序徽章（`#board-play-order`，默认开，独立于侧栏列表）
        #[serde(default = "default_true")]
        pub show_board_play_order: bool,
        /// 悬浮层模块：酒馆战棋面板
        pub show_bg_panel: bool,
        /// 悬浮层模块：发现/三选助手
        pub show_discover: bool,
        /// 主窗口 / 悬浮层：今日会话摘要
        pub show_session: bool,
        pub auto_detect_deck: bool,
        pub hs_path: String,
        pub overlay_pos_deck: OverlayPixelPos,
        pub overlay_pos_opp: OverlayPixelPos,
        /// 战棋面板位置；{-1,-1} 表示用默认角落
        pub overlay_pos_bg: OverlayPixelPos,
        /// 竞技场逐 pick 评分面板位置
        pub overlay_pos_arena: OverlayPixelPos,
        /// 竞技场构筑就绪卡组列表面板位置；{-1,-1} 表示用默认落位
        #[serde(default = "OverlayPixelPos::unset")]
        pub overlay_pos_arena_deck: OverlayPixelPos,
        /// 留牌助手贴牌舞台位置；{-1,-1} 表示用默认居中
        pub overlay_pos_mulligan: OverlayPixelPos,
        /// 对手手牌标记层舞台位置；{-1,-1} 表示用缺省几何（居中方形舞台）
        pub overlay_pos_opp_hand_markers: OverlayPixelPos,
        /// 独立双列计数器中枢位置；{-1,-1} 表示用缺省几何
        #[serde(default = "OverlayPixelPos::unset")]
        pub overlay_pos_counters_hub: OverlayPixelPos,
        /// 贴屏奥秘候选浮窗位置；{-1,-1} 表示用缺省几何与面板避让
        #[serde(default = "OverlayPixelPos::unset")]
        pub overlay_pos_secret_cands: OverlayPixelPos,
        /// 局内发现 / 抉择 / 探底贴牌舞台位置；{-1,-1} 表示用缺省居中几何
        #[serde(default = "OverlayPixelPos::unset")]
        pub overlay_pos_discover: OverlayPixelPos,
        pub overlay_size_deck: OverlaySize,
        pub overlay_size_opp: OverlaySize,
        /// 炉石不在前台时隐藏悬浮层。默认 true：Alt+Tab 出去后面板不该继续盖在别的窗口上。
        /// 主播模式（遮罩必须常驻）与悬浮层预览为例外；侧车读不到前台状态时不隐藏（fail-open）。
        /// /
        pub overlay_hide_when_unfocused: bool,
        /// 我方回合开始时任务栏闪烁提醒
        pub notify_turn_flash: bool,
        /// 切换悬浮层的全局热键；空字符串=禁用
        pub hotkey_toggle_overlay: String,
        /// 锁定 / 解锁鼠标穿透；空字符串=禁用
        pub hotkey_toggle_lock: String,
        /// 逐面板显隐：我方卡组 / 对手 / 战棋 / 竞技场；空字符串=禁用
        pub hotkey_panel_deck: String,
        pub hotkey_panel_opp: String,
        pub hotkey_panel_bg: String,
        pub hotkey_panel_arena: String,
        /// 切换到卡组库里的下一套卡组；空字符串=禁用
        pub hotkey_next_deck: String,
        /// 常驻托盘图标；false 时不建托盘，`minimize_to_tray` 随之被纠正为 false
        pub tray_resident: bool,
        /// 关闭主窗口时最小化到托盘而非退出（需同时开启 trayResident）
        pub minimize_to_tray: bool,
        /// 启动时直接最小化到托盘（需同时开启关窗最小化到托盘 minimizeToTray）
        pub start_minimized: bool,
        /// 开机自启
        pub auto_launch: bool,
        /// 监听剪贴板中的卡组码
        pub clipboard_watch: bool,
        /// 主窗藏在托盘时识别到卡组码发系统通知（默认开，同一卡组码只发一次）
        pub clipboard_notify: bool,
        /// 启动后检查 GitHub Releases 更新
        pub check_updates: bool,
        /// 好友挑战（GT_VS_FRIEND）对局是否计入战绩；默认记录
        pub record_friendly_matches: bool,
        /// 保存本机对局日志片段，用于逐回合复盘；关闭后保留已有片段。
        pub save_replay_snippets: bool,
        /// HDT 式独立面板窗口（双屏）；开启时隐藏全屏悬浮层（主播模式遮罩除外）
        pub extra_windows: bool,
        /// 我方卡组独立窗口 bounds
        pub extra_win_deck_bounds: ExtraWinBounds,
        /// 对手独立窗口 bounds
        pub extra_win_opp_bounds: ExtraWinBounds,
        /// 战棋独立窗口 bounds
        pub extra_win_bg_bounds: ExtraWinBounds,
        /// 竞技场独立窗口 bounds
        pub extra_win_arena_bounds: ExtraWinBounds,
        /// 对局自动联动 OBS 录制（obs-websocket v5）
        pub obs_enabled: bool,
        /// OBS WebSocket 地址
        pub obs_url: String,
        /// OBS WebSocket 密码（可空）
        pub obs_password: String,
        /// 允许连接非本机 OBS 地址。默认 false：密码会派生鉴权材料发往对端，
        /// 非 loopback 地址必须用户显式 opt-in 才连；未开时状态页给 hs.obsRemoteBlocked 提示。
        /// /
        pub obs_allow_remote: bool,
        /// 我方回合开始时播放轻提示音
        pub turn_sound: bool,
        /// 回合提示音量 0.1-1
        pub turn_sound_volume: f64,
        /// Twitch 聊天机器人开关
        pub twitch_enabled: bool,
        /// Twitch 频道名（不含 #）
        pub twitch_channel: String,
        /// Twitch 机器人登录名。空则回退为频道名。
        /// bot 账号与频道不同名时必须填写，否则 IRC NICK 对不上 Token。
        /// /
        pub twitch_nick: String,
        /// Twitch OAuth token。内存中是明文；settings.json 里只写 `keyring:v1:` 占位，
        /// 真值存在凭据后端（Windows 凭据管理器 / 文件回落）。
        /// /
        pub twitch_oauth: String,
        /// OBS 浏览器源 HTTP 服务开关
        pub http_overlay_enabled: bool,
        /// OBS 浏览器源监听端口（仅 127.0.0.1）
        pub http_overlay_port: i64,
        /// 联网拉取 Firestone 公开环境统计（默认开启）
        pub cloud_stats_enabled: bool,
        /// 演示模式：内置 data/meta-stats.json 是 `_sample: true` 的合成占位数。
        /// 默认关闭——云统计关掉时宁可空着留换建议与胜率，也不拿伪造数字上屏；
        /// 只有用户显式打开本开关（截图 / 演示）才让样本数据参与显示。
        /// /
        pub meta_demo_mode: bool,
        /// 出网代理：system=跟随系统（默认）；direct=不走代理；manual=用 proxyUrl。
        /// 「跟随系统」在 Windows 上按系统代理设置逐个请求地址取代理（WinHTTP）：自动检测（WPAD）→
        /// 设置脚本（PAC）→ 固定代理（ProxyServer，按 ProxyOverride 绕过）→ 直连；自动来源成功即以脚本结果为准，
        /// 全不可用才回落固定代理；本机地址恒直连。进程设了 HTTP(S)_PROXY / ALL_PROXY 时以环境变量为准；
        /// 其它平台只认环境变量。仍连不上时选 manual。
        /// /
        pub proxy_mode: ProxyMode,
        /// 手动代理地址，如 http://127.0.0.1:7890 / socks5://127.0.0.1:1080；仅 proxyMode=manual 生效
        pub proxy_url: String,
        /// 国服官网卡库兜底（缺省关闭）：HearthstoneJSON 卡图连不上时，
        /// 按卡名去国服官网卡牌浏览器取中文整卡图；只发卡名，不发账号 / 设备 / 对局信息
        pub cn_cards_fallback: bool,
        /// 构筑云统计段位切片（白名单）
        pub constructed_rank: ConstructedRankSlice,
        /// 构筑云统计时间窗（白名单）
        pub constructed_time: ConstructedTimeSlice,
        /// 战棋英雄统计 MMR 切片（白名单）
        pub bg_mmr_slice: BgMmrSlice,
        /// 战棋英雄统计时间窗（白名单）
        pub bg_time_slice: BgTimeSlice,
        /// 竞技场云统计时间窗（白名单五档，见 hm-data `cloud::slices::ARENA_TIME_SLICES`）
        pub arena_time_slice: ArenaTimeSlice,
        /// 实验性只读内存侧车（unityspy 风格）。
        /// 只读进程内存、不注入、不修改游戏；默认开启。
        /// /
        pub memory_reader_enabled: bool,
        /// 主播模式：悬浮层在游戏画面对手名位置盖不透明遮罩贴片，
        /// 并对广播 state / 战绩 IPC 中的对手名脱敏（底层存储不动）。
        /// /
        pub streamer_mode: bool,
        /// 主播遮罩整局常驻；false = 仅对局开始约 20 秒（覆盖 VS 加载画面时段）
        pub streamer_mask_always: bool,
        /// 主播遮罩位置（屏幕比例 0–1，分辨率无关）；{-1,-1} 表示用默认位置
        pub overlay_pos_streamer_mask: OverlayRatioPos,
        /// 战棋排行榜遮罩位置（屏幕比例 0–1）；{-1,-1} 表示用默认位置
        pub overlay_pos_streamer_mask_bg: OverlayRatioPos,
        // ───── 外观 / 皮肤（UI-DESIGN-SPEC §4 设置页「外观组」；全部扁平键） ─────
        /// 当前主题预设 id；`custom:<slug>` 表示用户槽，故是 str 而非 enum
        pub skin_preset: String,
        /// 皮肤基底偏好；`auto` 跟随系统深浅色，宿主提供两种求值结果供渲染层选择。
        /// 悬浮层透明度下限按实际面板色调判定；联动预设可为悬浮层单独选择暗色。
        pub skin_base: SkinBase,
        /// 背景：纯色或图片，二选一
        pub skin_bg_mode: SkinBgMode,
        /// 纯色背景色（#rgb / #rrggbb / #rrggbbaa）
        pub skin_bg_color: String,
        /// 图片背景：`asset:<file>`（随包只读）或 userData/skins 下的 file:// 路径；空串 = 未设置
        pub skin_bg_image: String,
        /// 底图色罩强度 .3–.9（三处同值：简单层 range / SETTING_NUM_RANGES / 高级层 image.mask）
        pub skin_bg_mask: f64,
        /// 底图模糊 0–20px；只作用于底图自身，不模糊游戏画面
        pub skin_bg_blur: f64,
        /// 底图铺法
        pub skin_bg_fit: SkinBgFit,
        /// 强调色（全产品唯一强调色）
        pub skin_accent: String,
        /// 职业色表：WoW 职业色 / 卡框色
        pub skin_class_scheme: SkinClassScheme,
        /// 色盲方案：替换 ok / err / sample 三色（warn 按方案例外处理）
        pub skin_semantic_scheme: SkinSemanticScheme,
        /// 高级层 token JSON（≤64KB）；只在 validateSkin.ok 时落盘
        pub skin_advanced_json: String,

        // ───── 引导与提示 ─────
        /// 五步就绪旅程是否走完
        pub onboarding_done: bool,
        /// 就绪旅程当前步 0–5
        pub onboarding_step: i64,
        /// 信息量档位
        pub ui_mode: UiMode,
        /// 首启信息量改写前的设置快照（≤16 KB，按 UTF-8 字节计），供「恢复上次设置」回滚
        pub prev_settings_snapshot: String,
        /// 悬浮层教练提示已展示次数 0–9。
        /// **只由宿主经 IPC `overlay-hint-shown` 自增**：悬浮层不在写入白名单里。
        /// /
        pub overlay_hints_seen: i64,
        /// 更新横幅「永久关闭」记住的版本号
        pub last_seen_version: String,

        // ───── 战棋随从 / 种族置顶 ─────
        /// 跨局记住的置顶随从（cardId）；`bgPinsRemember` 为 false 时恒空（置顶只在本局内存里）
        pub bg_pinned_minions: Vec<String>,
        /// 跨局记住的置顶种族（`MURLOC` / `MECH` …）；同上
        pub bg_pinned_races: Vec<String>,
        #[serde(default)]
        pub bg_pinned_tiers: Vec<String>,
        #[serde(default)]
        pub bg_pinned_mechanics: Vec<String>,
        /// 置顶跨局记住（缺省 false = 只在本局有效）
        pub bg_pins_remember: bool,
        #[serde(default)]
        pub bg_shop_highlight_golden: bool,
        #[serde(default)]
        pub bg_shop_suggest_cards: bool,
        #[serde(default)]
        pub bg_shop_suggest_tribes: bool,

        /// 磁盘 settings.json 版本。读盘只认 [`CURRENT_SETTINGS_VERSION`]：缺键或别的版本整份按坏档
        /// 重置为出厂值。由宿主读写盘维护，界面不可写。
        /// /
        pub settings_version: i64,

        // ───── 主窗几何（隐藏键，宿主专用） ─────
        /// 主窗位置与内尺寸（逻辑像素；x/y=-1 表示按主屏工作区居中）。宿主另存外框左上角物理像素 px / py
        /// 与显示器布局指纹 sig（契约不列）；布局变了退回居中
        pub main_win_bounds: ExtraWinBounds,

        // ───── 备份占用上限（用户 2026-10-11 裁定） ─────
        /// `backups/` 下备份包的占用上限（GB，0 = 不限，0–200，步长 0.5；出厂 2）。超出时宿主先自动清理较旧的
        /// 自动备份（清除前 / 恢复前 / 撤销恢复留下的，每类保留最新一份）；手动备份从不自动删，仍超限由主窗弹窗请用户选择删除
        pub backup_quota_gb: f64,
    }
}

impl Default for AppSettings {
    /// 出厂设置不读取系统 locale，语言取 `ZhCn`（与 `Lang::default()` 一致）。
    /// 首次启动的语言选择由 hm-app 处理；普通模式的模块开关默认值也由这里提供。
    fn default() -> Self {
        AppSettings {
            lang: Lang::ZhCn,
            overlay_enabled: true,
            overlay_preview: false,
            overlay_scale: 1.0,
            overlay_opacity: 0.94,
            overlay_font_scale: 1.0,
            // 新用户首局不被面板挡住操作：锁定穿透，要看说明时按住 Alt 临时交互
            click_through_locked: true,
            pool_scroll_binding: crate::hotkey::default_pool_hold(),
            assemble_pool_sort: AssemblePoolSort::Appearance,
            mulligan_linger_mode: MulliganLingerMode::Sec5,
            mulligan_coin_filter: MulliganCoinFilter::Auto,
            mulligan_opp_filter: MulliganOppFilter::Current,
            mulligan_data_source: MulliganDataSource::Both,
            arena_show_current_options: true,
            show_board_play_order: true,
            overlay_show_stats_change: true,
            overlay_show_plagues_on_top: true,
            sort_hand_by_zone_order: true,
            // 模块开关按 uiMode='normal' 落，口径单源 shared/uiMode.uiModeShowPatch
            show_opponent_panel: true,
            show_secrets: true,
            show_opp_hand_markers: true,
            show_counters: false,
            overlay_counters_layout: OverlayCountersLayout::Panel,
            overlay_counters_hub_scale: 1.0,
            counter_modes: default_counter_modes(),
            show_grave: true,
            show_timer: true,
            show_opp_deck_guess: true,
            opp_show_arena_legendary_buckets: OppArenaLegendaryBucketsMode::Collapsed,
            overlay_show_drawn: true,
            overlay_draw_odds: true,
            show_effects: false,
            show_play_order: false,
            show_bg_panel: true,
            show_discover: false,
            show_session: true,
            auto_detect_deck: true,
            hs_path: String::new(),
            overlay_pos_deck: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_opp: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_bg: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_arena: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_arena_deck: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_mulligan: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_opp_hand_markers: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_counters_hub: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_secret_cands: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_discover: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_size_deck: OverlaySize { w: 280.0, h: -1.0 },
            overlay_size_opp: OverlaySize { w: -1.0, h: -1.0 },
            overlay_hide_when_unfocused: true,
            notify_turn_flash: true,
            // 热键组出厂全空，不设任何全局热键：注册了就在驻留托盘期间对全系统生效，会吞掉别的程序的同名
            // 快捷键（整层开关设成 Alt+H 就会吞掉 Office 功能区键提示与浏览器 / 编辑器里的 Alt+H）
            hotkey_toggle_overlay: String::new(),
            hotkey_toggle_lock: String::new(),
            hotkey_panel_deck: String::new(),
            hotkey_panel_opp: String::new(),
            hotkey_panel_bg: String::new(),
            hotkey_panel_arena: String::new(),
            hotkey_next_deck: String::new(),
            tray_resident: true,
            minimize_to_tray: true,
            start_minimized: false,
            auto_launch: false,
            clipboard_watch: false,
            clipboard_notify: true,
            check_updates: false,
            record_friendly_matches: true,
            save_replay_snippets: true,
            extra_windows: false,
            extra_win_deck_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            extra_win_opp_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            extra_win_bg_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            extra_win_arena_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            obs_enabled: false,
            obs_url: "ws://127.0.0.1:4455".to_string(),
            obs_password: String::new(),
            obs_allow_remote: false,
            turn_sound: false,
            turn_sound_volume: 0.5,
            twitch_enabled: false,
            twitch_channel: String::new(),
            twitch_nick: String::new(),
            twitch_oauth: String::new(),
            http_overlay_enabled: false,
            http_overlay_port: 9666,
            cloud_stats_enabled: true,
            meta_demo_mode: false,
            proxy_mode: ProxyMode::System,
            proxy_url: String::new(),
            cn_cards_fallback: false,
            constructed_rank: ConstructedRankSlice::LegendDiamond,
            constructed_time: ConstructedTimeSlice::LastPatch,
            bg_mmr_slice: BgMmrSlice::Mmr100,
            bg_time_slice: BgTimeSlice::LastPatch,
            arena_time_slice: ArenaTimeSlice::LastPatch,
            memory_reader_enabled: true,
            streamer_mode: false,
            streamer_mask_always: false,
            overlay_pos_streamer_mask: OverlayRatioPos { x: -1.0, y: -1.0 },
            overlay_pos_streamer_mask_bg: OverlayRatioPos { x: -1.0, y: -1.0 },
            // 皮肤出厂值与恢复默认外观共用的配置须一致；hm-app settings_compat 核对出厂设置夹具。
            skin_preset: "linked".to_string(),
            skin_base: SkinBase::Light,
            skin_bg_mode: SkinBgMode::Color,
            skin_bg_color: "#f4f3ef".to_string(),
            skin_bg_image: String::new(),
            skin_bg_mask: 0.55,
            skin_bg_blur: 6.0,
            skin_bg_fit: SkinBgFit::Cover,
            skin_accent: "#3568d4".to_string(),
            skin_class_scheme: SkinClassScheme::Wow,
            skin_semantic_scheme: SkinSemanticScheme::Default,
            skin_advanced_json: "{}".to_string(),
            onboarding_done: false,
            onboarding_step: 0,
            ui_mode: UiMode::Normal,
            prev_settings_snapshot: "{}".to_string(),
            overlay_hints_seen: 0,
            last_seen_version: String::new(),
            bg_pinned_minions: Vec::new(),
            bg_pinned_races: Vec::new(),
            bg_pinned_tiers: Vec::new(),
            bg_pinned_mechanics: Vec::new(),
            bg_pins_remember: false,
            bg_shop_highlight_golden: false,
            bg_shop_suggest_cards: false,
            bg_shop_suggest_tribes: false,
            settings_version: CURRENT_SETTINGS_VERSION,
            main_win_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 1000.0,
                h: 700.0,
            },
            backup_quota_gb: 2.0,
        }
    }
}

/// 磁盘 settings.json 的当前版本；不是这个版本的文件读盘时按坏档重置。
pub const CURRENT_SETTINGS_VERSION: i64 = 3;

/// 回合提示音量 [`AppSettings::turn_sound_volume`] 的下限。单一来源：宿主设置净化
/// （`hm_domain::settings_rules::SETTING_NUM_RANGES` 的 `turnSoundVolume` 行）与 `hm-ui` 悬浮层提示音夹取
/// （`overlay/chime.rs`）都引用这里，改值两边同步生效。
pub const TURN_CHIME_VOLUME_MIN: f64 = 0.1;

/// 回合提示音量的上限（同 [`TURN_CHIME_VOLUME_MIN`] 的两处引用点）。
pub const TURN_CHIME_VOLUME_MAX: f64 = 1.0;

// 整份设置到领域切片的适配归聚合层，皮肤引擎只读取 SkinSettings。
impl SkinSettings {
    /// 从整份设置里抄出 12 个 `skin*` 键（`hm-ui` 设置页预览用；宿主从设置分片 JSON 取，见
    /// `hm_app::skin_vm`）。
    #[must_use]
    pub fn from_settings(s: &AppSettings) -> SkinSettings {
        SkinSettings {
            skin_preset: s.skin_preset.clone(),
            skin_base: s.skin_base,
            skin_bg_mode: s.skin_bg_mode,
            skin_bg_color: s.skin_bg_color.clone(),
            skin_bg_image: s.skin_bg_image.clone(),
            skin_bg_mask: s.skin_bg_mask,
            skin_bg_blur: s.skin_bg_blur,
            skin_bg_fit: s.skin_bg_fit,
            skin_accent: s.skin_accent.clone(),
            skin_class_scheme: s.skin_class_scheme,
            skin_semantic_scheme: s.skin_semantic_scheme,
            skin_advanced_json: s.skin_advanced_json.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_default_fields_match_app_settings_default() {
        let defaults = AppSettings::default();
        let mut obj = serde_json::to_value(&defaults)
            .expect("serialize AppSettings::default")
            .as_object()
            .cloned()
            .expect("AppSettings serializes as JSON object");
        // 删除全部带 #[serde(default)] 的键，确认缺键反序列化结果与 AppSettings::default() 逐字段一致。
        for key in [
            "poolScrollBinding",
            "assemblePoolSort",
            "mulliganLingerMode",
            "mulliganCoinFilter",
            "mulliganOppFilter",
            "mulliganDataSource",
            "arenaShowCurrentOptions",
            "showBoardPlayOrder",
            "overlayShowStatsChange",
            "overlayShowPlaguesOnTop",
            "sortHandByZoneOrder",
            "oppShowArenaLegendaryBuckets",
            "overlayCountersLayout",
            "overlayCountersHubScale",
            "overlayPosArenaDeck",
            "overlayPosCountersHub",
            "overlayPosSecretCands",
            "overlayPosDiscover",
            "bgPinnedTiers",
            "bgPinnedMechanics",
            "bgShopHighlightGolden",
            "bgShopSuggestCards",
            "bgShopSuggestTribes",
        ] {
            assert!(
                obj.remove(key).is_some(),
                "expected key {key} in serialized AppSettings"
            );
        }
        let decoded: AppSettings = serde_json::from_value(serde_json::Value::Object(obj))
            .expect("deserialize with defaults");
        assert_eq!(decoded, defaults);
    }
}
