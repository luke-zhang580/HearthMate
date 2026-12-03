//! 断言表与各条的量取 / 判定：主窗与悬浮层几何、WASM 悬浮层接线场景（[`super::wovl`]）、
//! 主窗接线场景（[`super::wmain`]）等。detail 的键序固定，便于前后两次的 `summary.json` 逐条比较。

use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, js_num, js_round, to_fixed, IntoJs, JsExt};

use super::{OpenOpts, Smoke};
use serde_json::Value;

/// 一条断言的结论（`{ pass, detail, expect }`）。
pub struct Outcome {
    pub pass: bool,
    pub detail: Value,
    pub expect: Value,
}

fn outcome(pass: bool, detail: Value, expect: impl IntoJs) -> Outcome {
    Outcome {
        pass,
        detail,
        expect: expect.into_js(),
    }
}

pub struct Check {
    pub id: &'static str,
    pub title: &'static str,
    pub needs_settings_schema: bool,
    pub run: CheckFn,
}

#[derive(Clone, Copy, Debug)]
pub enum CheckFn {
    H01,
    H02,
    E01,
    E02,
    E203,
    E202,
    E204,
    E07,
    E04,
    E31,
    E05,
    E08,
    E24,
    E43,
    E1232,
    F02,
    F03,
    F04,
    F05,
    F06,
    W01,
    W02,
    W03,
    W04,
    W05,
    W06,
    W07,
    W08,
    W09,
    W10,
    W11,
    W12,
    W13,
    W14,
    W15,
    W16,
    TspB01,
    TspB02,
    TspB03,
    TspB04,
    W17,
    W18,
    W19,
    W20,
    W21,
    W22,
    W23,
    W24,
    W25,
    W26,
    W27,
    W28,
    W29,
    W30,
    W31,
    AuditA04,
    AuditA05,
    AuditA06,
    RrBuilder,
    RrSkin,
    RrRestore,
    CardPreviewRemoved,
    AsyncMatchPages,
    AsyncReplayRetry,
    TooltipUpdates,
    ExportFocus,
    OverlayPreviewRemoved,
    OnboardingWithoutDemo,
    OverlayCountContrast,
    OverlayNameContrast,
    OverlayStateContrast,
    OverlayPanelDrag,
    OverlayMaxHealth,
    WU3,
    WO6,
    StreamTransport,
    OverlayArenaReset,
    OvlSubChips,
    W32,
    TspB05,
    LayoutStylesheets,
    LayoutSettings,
    LayoutPages,
    LayoutOvlLock,
    LayoutOvlPanel,
    LayoutOvlStage,
    LayoutOvlSolo,
    LayoutOvlBg,
    LayoutOvlText,
    LayoutOvlSkin,
    LayoutOvlArena,
    D63Side,
    D63Zones,
    D63ExactId,
    D63Coexist,
    D63Lifecycle,
}

pub const CHECKS: &[Check] = &[
    Check {
        id: "OVERLAY-MAX-HEALTH",
        title: "双方生命上限变化即时显示，护甲独立，未知上限不猜默认值",
        needs_settings_schema: false,
        run: CheckFn::OverlayMaxHealth,
    },
    Check {
        id: "OVERLAY-PANEL-DRAG",
        title: "记牌器拖动松手后保留位置（高分辨率、非默认缩放和已保存锚点）",
        needs_settings_schema: false,
        run: CheckFn::OverlayPanelDrag,
    },
    Check { id: "IR-H-01", title: "模态框居中（点侧栏版本号弹「关于」，dialog 不贴左上角）", needs_settings_schema: false, run: CheckFn::H01 },
    Check { id: "IR-H-02", title: "结论条不溢出（状态页长错误原因，图标 + 文案同一行、不越出卡片）", needs_settings_schema: false, run: CheckFn::H02 },
    Check {
        id: "IR2-E-01",
        title: "结论条文案可见（最小 820×600 / 出厂 1000×700 × 中英 × 健康态 / 多错误态；放不下时按钮行先折，文案最多两行）",
        needs_settings_schema: false,
        run: CheckFn::E01,
    },
    Check {
        id: "IR2-E-02",
        title: "竞技场职业梯队职业名不截断（出厂 1000×700 / 两列窄档 986×700 / 最小 820×600 × 中英，普通 + 地下各 11 行）",
        needs_settings_schema: false,
        run: CheckFn::E02,
    },
    Check {
        id: "IR-E2-03",
        title: "表头 sticky（R5-X1：战绩表 / 战棋英雄表，滚动前后表头都在页头之下且不压首行，滚动后吸在页头正下方）",
        needs_settings_schema: false,
        run: CheckFn::E203,
    },
    Check { id: "IR-E2-02", title: "条形统计数值列右对齐（战绩页「按职业」桶，胜负/胜率贴列右缘）", needs_settings_schema: false, run: CheckFn::E202 },
    Check { id: "IR-E2-04", title: "页头无横向溢出（英文长导出路径不撑出 #content 横向滚动条）", needs_settings_schema: false, run: CheckFn::E204 },
    Check {
        id: "IR2-E-07",
        title: "计数器表头「我 / 对手」各落在对应下拉列正上方（专家模式设置页，1000×700 zh / en）",
        needs_settings_schema: true,
        run: CheckFn::E07,
    },
    Check {
        id: "IR2-E-04",
        title: "设置页依赖未开启的行：说明段 / 行名的透明度链为 1（不再整行 .45），行名与说明同为三级字色",
        needs_settings_schema: true,
        run: CheckFn::E04,
    },
    Check {
        id: "IR2-E-31",
        title: "依赖行缩进：不透明度、缩放、字号三滑杆归外观组，与同组依赖行同一起点；浏览器源地址键值行与同组依赖行同一起点",
        needs_settings_schema: true,
        run: CheckFn::E31,
    },
    Check { id: "IR2-E-05", title: "取色行「恢复默认」是 ≥24×24 的图标按钮且带 tooltip（强调色 / 背景色两枚）", needs_settings_schema: true, run: CheckFn::E05 },
    Check { id: "IR2-E-08", title: "战绩首页拉取失败：页顶错误横幅与「重试」在出厂 1000×700 首屏内，四格「—」指标收起", needs_settings_schema: false, run: CheckFn::E08 },
    Check {
        id: "IR2-E-24",
        title: "战绩表（地下竞技场 / 战棋 / 天梯混排，1000×700 英文）行高一致、无横向溢出；筛选条两颗按钮同一行",
        needs_settings_schema: false,
        run: CheckFn::E24,
    },
    Check {
        id: "IR2-E-43",
        title: "卡组库（最小尺寸 820×600 中文）每行「使用 / ⋯」贴行右缘，长名卡组不再把按钮挤到第二行最左",
        needs_settings_schema: false,
        run: CheckFn::E43,
    },
    Check { id: "IR2-E-12/32", title: "竞技场：1000×700 英文右栏不溢出栅格 / 视口；1280×800 英文选牌卡名截断 ≤5%", needs_settings_schema: false, run: CheckFn::E1232 },
    Check { id: "IR2-F-02", title: "对手 9 张手牌（真实金标形态）的标记胶囊互不压盖：任意两枚重叠 ≤10%", needs_settings_schema: false, run: CheckFn::F02 },
    Check { id: "IR2-F-03", title: "奥秘候选浮窗不压我方面板（缺省落位与面板停在屏顶两种）", needs_settings_schema: false, run: CheckFn::F03 },
    Check { id: "IR2-F-04", title: "留牌评分格不压两侧面板（16:10 / 4:3 / 1080p × 1.4）", needs_settings_schema: false, run: CheckFn::F04 },
    Check { id: "IR2-F-05", title: "我方面板缺省落位不压结束回合按钮估算区（1366×768 / 1280×800）", needs_settings_schema: false, run: CheckFn::F05 },
    Check { id: "IR2-F-06", title: "独立卡组窗（300×640）不放大、只在装不下且缩得下时缩小；头部 ≤64px", needs_settings_schema: false, run: CheckFn::F06 },
    // A10-W-01 ~ 03：hm-ui 悬浮层（WASM overlay.html）的 DOM 接线，替代悬浮层源码锁的 W 类（见 [`super::wovl`]）
    Check {
        id: "A10-W-01",
        title: "WASM 悬浮层留牌格：卡牌锚点与宿主一致（G23），混合统计状态下各格水平对齐",
        needs_settings_schema: false,
        run: CheckFn::W01,
    },
    Check {
        id: "A10-W-02",
        title: "WASM 悬浮层运行期错误：#overlay-fatal 一行 role=alert、无按钮、不画通栏横幅，8 s 后收起",
        needs_settings_schema: false,
        run: CheckFn::W02,
    },
    Check {
        id: "A10-W-03",
        title: "WASM 悬浮层留牌舞台 / 对手手牌标记层拖开：宿主不回显时超时弹回、回显时不弹回，拖动中只随指针",
        needs_settings_schema: false,
        run: CheckFn::W03,
    },
    // A10-W-04 ~ 06：hm-ui 主窗（WASM）设置页的 DOM 接线，替代 A10 清理删掉的主窗源码锁（见 [`super::wmain`]）
    Check {
        id: "A10-W-04",
        title: "WASM 主窗深链露出收回（IR-A10-L1）：再点设置导航或宿主切专家时摘掉露出标记，回到普通模式仅外观组常驻",
        needs_settings_schema: true,
        run: CheckFn::W04,
    },
    Check {
        id: "A10-W-05",
        title: "WASM 主窗皮肤写失败（IR-A10-R1a）：退回原色后再点同一预设仍当场换肤",
        needs_settings_schema: true,
        run: CheckFn::W05,
    },
    Check {
        id: "A10-W-06",
        title: "WASM 主窗皮肤失败信封（IR-A10-R1b）：拒列预设 / 取图失败落宿主日志，用户取消不落",
        needs_settings_schema: true,
        run: CheckFn::W06,
    },
    // A10-W-07 ~ 10：悬浮层（WASM overlay.html）里余下 5 条 W 类锁的场景替代（见 [`super::wovl`]，W-10 一条替两条锁）
    Check {
        id: "A10-W-07",
        title: "WASM 悬浮层战棋随从池：行进可见区才挂卡图背景、滚进来补上，行卸下后观察器不留脱离文档的行（C-41）",
        needs_settings_schema: false,
        run: CheckFn::W07,
    },
    Check {
        id: "A10-W-08",
        title: "WASM 悬浮层墓地：区块卸下期间换局（matchKey 变），重新挂上时两侧墓地回到展开；同局卸下再挂仍折叠（#103）",
        needs_settings_schema: false,
        run: CheckFn::W08,
    },
    Check {
        id: "A10-W-09",
        title: "WASM 悬浮层对手副标题：只改对手面板宽（overlaySizeOpp）280 → 420 → 280，面板实宽到位、拉宽后补回 chip（同当场重画）、不溢出（#66）",
        needs_settings_schema: false,
        run: CheckFn::W09,
    },
    Check {
        id: "A10-W-10",
        title: "WASM 悬浮层字体就绪：fonts.ready 落定后卡组 / 对手副标题 chip 与 9 张对手手牌标记按新字宽重量一次（标记须先构成压盖，r15 ②）",
        needs_settings_schema: false,
        run: CheckFn::W10,
    },
    // A10-W-11 ~ 13：A10 删锁后主窗三处接线里 W-04 ~ 06 没覆盖到的调用点（见 [`super::wmain`]）
    Check {
        id: "A10-W-11",
        title: "WASM 主窗设置页元数据拉取失败（IR-A10-L1）：在途切走不 panic；卡片挂失败提示 +「重试」，点了先收起再重拉，宿主恢复后复原",
        needs_settings_schema: true,
        run: CheckFn::W11,
    },
    Check {
        id: "A10-W-12",
        title: "WASM 主窗外观写失败的其余调用点（IR-A10-R1a）：色点（actions.rs）/「全部重置外观」（advanced.rs）预览后退回原色，再点仍当场换肤",
        needs_settings_schema: true,
        run: CheckFn::W12,
    },
    Check {
        id: "A10-W-13",
        title: "WASM 主窗皮肤失败信封的其余调用点（IR-A10-R1b）：删除预设 / 导入 / 导出 / 移除底图被拒落宿主日志，导入导出取消不落",
        needs_settings_schema: true,
        run: CheckFn::W13,
    },
    // W-09 补强：卡组副标题拉宽、窗口缩放、面板显隐三路（见 [`super::wovl`]）
    Check {
        id: "A10-W-14",
        title: "WASM 悬浮层卡组副标题：只改卡组面板宽（overlaySizeDeck）280 → 420 → 280，拉宽后补回 chip、改回窄后再删（NEW-GW-02）",
        needs_settings_schema: false,
        run: CheckFn::W14,
    },
    Check {
        id: "A10-W-15",
        title: "WASM 悬浮层窗口缩放：1920×1080 → 1280×720 → 1920×1080，卡组 / 对手副标题每步不溢出、chip 数同当场重画（#66 viewport 一路）",
        needs_settings_schema: false,
        run: CheckFn::W15,
    },
    Check {
        id: "A10-W-16",
        title: "WASM 悬浮层面板显隐：隐藏期间两面板 280 → 420，重新显示后副标题按新宽补回 chip、同当场重画（#66 visible 一路）",
        needs_settings_schema: false,
        run: CheckFn::W16,
    },
    // 出货的 boot.js 与主窗样式中文最小字号兜底的行为锁（见 [`super::tsport_b`]）
    Check {
        id: "TSPORT-B-01",
        title: "hm-ui boot.js 首屏预写皮肤（R13-X2）：主窗包在 import 胶水 JS 之前按缓存预写 <html>（白名单 / ≤200 字 / meta）；关闭 / 损坏 / 存储不可用 / 悬浮层包静默跳过，都照常 init",
        needs_settings_schema: false,
        run: CheckFn::TspB01,
    },
    Check {
        id: "TSPORT-B-02",
        title: "hm-ui boot.js wasm 起不来（P2-2）：落 renderer_log、写双语致命横幅（复用隐藏的静态横幅、不覆盖 wasm 已挂出的）；「打开日志目录」只在主窗包 + 有宿主时加",
        needs_settings_schema: false,
        run: CheckFn::TspB02,
    },
    Check {
        id: "TSPORT-B-03",
        title: "hm-ui boot.js 致命横幅「打开日志目录」失败给日志路径、「导出诊断」成功给目录 / 失败说一句 / 取消不提示（外部审阅 U7）",
        needs_settings_schema: false,
        run: CheckFn::TspB03,
    },
    Check {
        id: "TSPORT-B-04",
        title: "主窗样式 UI10 中文最小字号：无 lang / 英文照原 11px，中文兜底到 12px，竞技场收窄档选牌胜率数字仍为 0",
        needs_settings_schema: false,
        run: CheckFn::TspB04,
    },
    // ovl-pre-1 四项（悬浮层切默认 WASM 前）补真 DOM 场景（见 [`super::wovl`] 的子模块 ovlpre1）
    Check {
        id: "A10-W-17",
        title: "WASM 悬浮层 html[lang] 跟帧（ovl-pre-1 ①）：中文首帧不重写；推 en-US 帧后 lang / --hm-font / 文案随帧换，同值与空串不写，切回复原",
        needs_settings_schema: false,
        run: CheckFn::W17,
    },
    Check {
        id: "A10-W-18",
        title: "WASM 悬浮层样式换代（ovl-pre-1 ②）：开 / 关强制配色、换语言后对手手牌标记胶囊重排不压盖，卡组 / 对手副标题重删不溢出",
        needs_settings_schema: false,
        run: CheckFn::W18,
    },
    Check {
        id: "A10-W-19",
        title: "WASM 悬浮层战棋副标题补量（ovl-pre-1 ③）：样式表落定 / 开强制配色换代后清掉旧摘除数，chip 数同当场重画",
        needs_settings_schema: false,
        run: CheckFn::W19,
    },
    Check {
        id: "A10-W-20",
        title: "WASM 悬浮层 tip 跟随锚点（ovl-pre-1 ④）：悬停手牌第 3 行，打出第 1 张后 tip 按新矩形落位；行被摘 / 面板关掉后 tip 收起",
        needs_settings_schema: false,
        run: CheckFn::W20,
    },
    // 锁定角标、切语言、区块折叠和工具弹层的真实 DOM 覆盖，见 [`super::wovl_lock`]。
    Check {
        id: "A10-W-21",
        title: "WASM 悬浮层锁定角标（G26 DOM 半边）：锁定后卡组 / 对手各露一枚 button.lock-badge、说明随语言、html[data-locked]、工具条隐藏；点角标解锁，解锁后复原",
        needs_settings_schema: false,
        run: CheckFn::W21,
    },
    Check {
        id: "A10-W-22",
        title: "WASM 悬浮层对手面板切语言（L5）：zh → en 后手牌 / 已使用行不丢、行文案换英文且同当场重建，切回中文复原",
        needs_settings_schema: false,
        run: CheckFn::W22,
    },
    Check {
        id: "A10-W-23",
        title: "WASM 悬浮层区块折叠（O21）：对手墓地 / 卡组墓地区头键盘折叠 → 行卸下、正文变矮、焦点留在区头；展开复原行数与尺寸",
        needs_settings_schema: false,
        run: CheckFn::W23,
    },
    Check {
        id: "A10-W-24",
        title: "WASM 悬浮层工具弹层（O12 / IR-F-06）：至多一个弹层、再点收起、点面板外收起、图例开关、锁定那一刻收起弹层与图例、锁定按钮点两次才锁",
        needs_settings_schema: false,
        run: CheckFn::W24,
    },
    // 命中矩形上报与 panic 自动恢复（真机清单 O01 / O02 / O04 / O25 / O30 / O32 的浏览器半段，
    // 见 [`super::wovl_hit`]）
    Check {
        id: "A10-W-25",
        title: "WASM 悬浮层命中矩形：首帧即发；面板关 / 开、拖动中、松手、锁定 / 解锁后宿主收到的矩形 = DOM，锁定态拖柄不上报，同内容不重发",
        needs_settings_schema: false,
        run: CheckFn::W25,
    },
    Check {
        id: "A10-W-26",
        title: "WASM 悬浮层命中矩形被宿主拒绝：同内容按 50 / 200 / 800 ms 退避补排、用尽后不再发；内容变了照常发，成功后补排从头再来",
        needs_settings_schema: false,
        run: CheckFn::W26,
    },
    Check {
        id: "A10-W-27",
        title: "WASM 悬浮层 panic 自动恢复：藏内容 + 空矩形穿透 + 致命行倒数 1 / 5 秒，按退避自动重载、重载账递增，重载后恢复",
        needs_settings_schema: false,
        run: CheckFn::W27,
    },
    Check {
        id: "A10-W-28",
        title: "WASM 悬浮层 panic 退避用尽：第 3 次倒数 30 秒，第 4 次停在「已停止自动恢复」、不再重载、致命行常驻",
        needs_settings_schema: false,
        run: CheckFn::W28,
    },
    Check {
        id: "A10-W-29",
        title: "WASM 悬浮层提示（P-G27）：卡名仅截断时显示，双方底部徽章只显示一份提示，悬停摘 title 移开装回",
        needs_settings_schema: false,
        run: CheckFn::W29,
    },
    Check {
        id: "A10-W-30",
        title: "WASM 悬浮层锁定翻转收起浮层（P-G25）：图例和工具弹层随锁定帧收起，卡名提示也可由锁定热键收起",
        needs_settings_schema: false,
        run: CheckFn::W30,
    },
    // 出货包没有 Twitch 应用 ID 时设置页不露「连接 Twitch」（见 [`super::wmain`]）
    Check {
        id: "A10-W-31",
        title: "WASM 主窗「连接 Twitch」按宿主应用 ID 显隐（r15d d-twitch）：twitch-auth 回包标未配置时整块不在、手工令牌行照旧；标已配置时块在、排在手工令牌行之前",
        needs_settings_schema: true,
        run: CheckFn::W31,
    },
    // 审阅 2026-10-11 A04 ~ A06：异步乱序回归，断言正确行为（产品修复合入前红，见 [`super::wmain`]）
    Check {
        id: "AUDIT-A04",
        title: "WASM 主窗笔记乱序保存（审阅 A04）：A 在途时 B 只排队，A 存失败后 B 续发成功，不回滚 B、不亮失败提示，收起再展开仍是 B",
        needs_settings_schema: false,
        run: CheckFn::AuditA04,
    },
    Check {
        id: "AUDIT-A05",
        title: "WASM 卡组库统计错过修订（审阅 A05）：修订 42 的统计在途时推修订 43，旧回包落定后补取 43 并显示其统计",
        needs_settings_schema: false,
        run: CheckFn::AuditA05,
    },
    Check {
        id: "AUDIT-A06",
        title: "WASM 主窗回放快速开关（审阅 A06）：关闭再打开后旧请求的失败回包不覆盖新请求的战报",
        needs_settings_schema: false,
        run: CheckFn::AuditA06,
    },
    // wp17 真机疑点实测定论（编排者 2026-10-13）：W-U3 见 [`super::wmain`]，W-O6 见本文件 `w_o6`
    Check {
        id: "W-U3",
        title: "WASM 主窗「另存为预设」取名框（wp17 真机疑点）：真鼠标开框、CDP 按 Esc 关框后焦点回触发按钮；写 80 个 N 真点确认，交给宿主的名字截到 64、不落错误 toast",
        needs_settings_schema: true,
        run: CheckFn::WU3,
    },
    Check {
        id: "W-O6",
        title: "WASM 独立卡组窗 / 对手窗皮肤面一致（wp17 真机疑点，象牙 + 深色基底）：两扇窗 html[data-tile-tone] 都是 light、--hm-surface-rgb 相同、面板根节点计算背景色相同",
        needs_settings_schema: true,
        run: CheckFn::WO6,
    },
    Check {
        id: "RR-BUILDER",
        title: "组卡快照、乱序载入、无损备牌与只读格式",
        needs_settings_schema: false,
        run: CheckFn::RrBuilder,
    },
    Check {
        id: "RR-SKIN",
        title: "外观旧失败不撤新预览，当前失败仍回滚",
        needs_settings_schema: true,
        run: CheckFn::RrSkin,
    },
    Check {
        id: "RR-RESTORE",
        title: "恢复预览覆盖范围、坏行提示、取消与确认单飞",
        needs_settings_schema: true,
        run: CheckFn::RrRestore,
    },
    Check {
        id: "R25-CARD-PREVIEW-REMOVED",
        title: "主窗和悬浮层的卡牌行无预览弹层",
        needs_settings_schema: false,
        run: CheckFn::CardPreviewRemoved,
    },
    Check {
        id: "R25-MATCH-PAGES",
        title: "战绩分页在途期间新增、清除与切排序（中英文）",
        needs_settings_schema: false,
        run: CheckFn::AsyncMatchPages,
    },
    Check {
        id: "R25-REPLAY-RETRY",
        title: "回放 busy 原地重试、关闭与卡库换代（中英文）",
        needs_settings_schema: false,
        run: CheckFn::AsyncReplayRetry,
    },
    Check {
        id: "R25-TOOLTIP-UPDATES",
        title: "悬停与聚焦期间切语言、更新和清空提示（主窗及悬浮层）",
        needs_settings_schema: false,
        run: CheckFn::TooltipUpdates,
    },
    Check {
        id: "R25-EXPORT-FOCUS",
        title: "CSV、回放、分享图保存结束后的焦点与异步卸载（中英文）",
        needs_settings_schema: false,
        run: CheckFn::ExportFocus,
    },
    Check {
        id: "R25-OVERLAY-PREVIEW-REMOVED",
        title: "移除悬浮层预览与截图中的两个入口，正常设置可用（中英文）",
        needs_settings_schema: true,
        run: CheckFn::OverlayPreviewRemoved,
    },
    Check {
        id: "HOME-ONBOARDING",
        title: "首页首启四步、就绪进度和界面模式入口",
        needs_settings_schema: false,
        run: CheckFn::OnboardingWithoutDemo,
    },
    Check {
        id: "R25-OVERLAY-COUNT-CONTRAST",
        title: "覆盖窗单张与多张数量在卡图、跨明暗底色和透明度下可读（中英文）",
        needs_settings_schema: false,
        run: CheckFn::OverlayCountContrast,
    },
    Check {
        id: "R25-OVERLAY-NAME-CONTRAST",
        title: "覆盖窗普通、已知和耗尽卡名与独立行色的配对（中英文）",
        needs_settings_schema: false,
        run: CheckFn::OverlayNameContrast,
    },
    Check {
        id: "R25-OVERLAY-STATE-CONTRAST",
        title: "覆盖窗排除、已见与关联卡名的底片和状态语义（中英文）",
        needs_settings_schema: false,
        run: CheckFn::OverlayStateContrast,
    },
    Check {
        id: "H-95-STREAM-TRANSPORT",
        title: "状态流两条路：默认走 Channel（订阅一次、按条回执）；替身不给 Channel 时回落事件，推帧照常上屏、不订阅也不回执",
        needs_settings_schema: false,
        run: CheckFn::StreamTransport,
    },
    Check {
        id: "OVERLAY-ARENA-STAGE-RESET",
        title: "竞技场三选一舞台拖柄双击复位：只发一个复位补丁、回缺省位置；拖动刚松手或第二下有位移的双击不复位",
        needs_settings_schema: false,
        run: CheckFn::OverlayArenaReset,
    },
    Check {
        id: "OVL-SUBCHIPS",
        title: "WASM 悬浮层副标题胶囊：战棋头部随字号倍率 / 窗口客户区重删、同当场重画、不溢出；拖拽调窄对手 / 卡组面板期间胶囊只摘不插（不先画未删减的整行）",
        needs_settings_schema: false,
        run: CheckFn::OvlSubChips,
    },
    // 源码文本锁换成真页面场景（hm-ui 悬浮层壳的本地重建观察，见 [`super::wovl`] 的子模块 rebuild）
    Check {
        id: "A10-W-32",
        title: "WASM 悬浮层：炉石内悬停联动在面板子节点变动后重涂",
        needs_settings_schema: false,
        run: CheckFn::W32,
    },
    // boot.js 与 Rust 两侧的共享向量在 Chromium 里对拍（见 [`super::tsport_b`]）
    Check {
        id: "TSPORT-B-05",
        title: "hm-ui boot.js 跑共享向量 boot-vectors.json：选包规则逐条同 Rust，首屏预写的 token 白名单与 200 个 UTF-16 码元上限同 Rust（含满 emoji 的边界）",
        needs_settings_schema: false,
        run: CheckFn::TspB05,
    },
    // 布局类源码锁迁来的主窗场景：量层叠之后的几何与计算样式（见 [`super::layout`]）
    Check {
        id: "LAYOUT-STYLESHEETS",
        title: "主窗 / 悬浮层样式表按令牌 → 组件层 → 宿主自有加载、不串宿主，data-host 只在悬浮层页",
        needs_settings_schema: false,
        run: CheckFn::LayoutStylesheets,
    },
    Check {
        id: "LAYOUT-SETTINGS",
        title: "设置页两列断点 / 普通模式不留空列 / 导航只在两列时粘顶；窄宽档行说明另起一行、行高随内容、输入框与按钮中线齐、行内结果长串折行",
        needs_settings_schema: true,
        run: CheckFn::LayoutSettings,
    },
    Check {
        id: "LAYOUT-PAGES",
        title: "卡组 / 竞技场两列断点与粘顶；卡组库展开行长高、toast 长串折行、组卡器搜索框皮肤；卡组元信息间距、卡组行插图；战绩筛选宽度、行焦点环、条形统计列线",
        needs_settings_schema: false,
        run: CheckFn::LayoutPages,
    },
    // 布局类源码锁迁来的悬浮层场景（见 [`super::wovl`] 的子模块 ovl_layout）
    Check {
        id: "LAYOUT-OVL-LOCK",
        title: "WASM 悬浮层锁定态三类拖柄都在且淡出不接指针、拉伸把手收起、锁标是带锁图标的按钮；Alt 窥视时锁标换强调色接指针、面板描强调线、主播遮罩不描；解锁态开锁角标说明随语言",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlLock,
    },
    Check {
        id: "LAYOUT-OVL-PANEL",
        title: "WASM 悬浮层第 2 档节点都在；窄面板配超长卡组名 / 告警单行省略不撑宽；HUD 胶囊塞满时挤窄且单行折走；卡牌行插图贴右、淡出跟 --art-w；无 backdrop-filter",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlPanel,
    },
    Check {
        id: "LAYOUT-OVL-STAGE",
        title: "WASM 悬浮层留牌舞台 / 手牌标记层空白处穿透、拖柄松手落盘、评分行在 16vh、胶囊横排全圆角且缩放绕中心、胶囊各格与面板行通道样式；奥秘浮窗穿透、11vh 起最高 20vh",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlStage,
    },
    Check {
        id: "LAYOUT-OVL-SOLO",
        title: "WASM 独立卡组窗：面板去掉圆角 / 边框 / 投影；整窗打底可拖、面板挖回不可拖、标题栏可拖、大图不可拖",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlSolo,
    },
    Check {
        id: "LAYOUT-OVL-BG",
        title: "WASM 悬浮层战棋：环境区纵向单列、6 个部落换行全可见、超长英文 MMR 行折行不裁、较长英文饰品名不截；英雄组悬停展开上次交手阵容、宽限后收起",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlBg,
    },
    Check {
        id: "LAYOUT-OVL-TEXT",
        title: "WASM 悬浮层：协同来源行悬停时保留描边、普通行悬停照常描边；英文图例弹层内层不宽于宿主、文字不被裁",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlText,
    },
    Check {
        id: "LAYOUT-OVL-SKIN",
        title: "WASM 悬浮层：最小档字号不低于语言下限；奥秘候选随字号 / 用户倍率变、随自动基准只缩放一次；面板高度上限屏上恒为 82vh；低不透明度挂光晕、行底变透、浅色面板面亮晕、主播遮罩不吃光晕",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlSkin,
    },
    Check {
        id: "LAYOUT-OVL-ARENA",
        title: "WASM 悬浮层三选一舞台：空白处穿透、拖柄接指针且进穿透载荷；评分区顶对齐、注记横跨三格垫深底；推荐胶囊定位 / 字号 / 内距守下限随视口放大；英文界面伪元素无中文",
        needs_settings_schema: false,
        run: CheckFn::LayoutOvlArena,
    },
    Check { id: "D63-HIGHLIGHT-SIDE", title: "真实宿主高亮只命中我方拥有者", needs_settings_schema: false, run: CheckFn::D63Side },
    Check { id: "D63-HIGHLIGHT-ZONES", title: "真实分支区域与牌库及非牌库节点边界", needs_settings_schema: false, run: CheckFn::D63Zones },
    Check { id: "D63-HIGHLIGHT-EXACT-ID", title: "高亮按精确卡号匹配，前缀变体不互染", needs_settings_schema: false, run: CheckFn::D63ExactId },
    Check { id: "D63-HIGHLIGHT-COEXIST", title: "动态关联与精确高亮目标同时生效", needs_settings_schema: false, run: CheckFn::D63Coexist },
    Check { id: "D63-HIGHLIGHT-LIFECYCLE", title: "炉石内悬停高亮随面板重绘及结束清除", needs_settings_schema: false, run: CheckFn::D63Lifecycle },
];

impl Smoke {
    pub async fn run_check(&self, which: CheckFn) -> R<Outcome> {
        match which {
            CheckFn::H01 => self.h01().await,
            CheckFn::H02 => self.h02().await,
            CheckFn::E01 => self.e01().await,
            CheckFn::E02 => self.e02().await,
            CheckFn::E203 => self.e203().await,
            CheckFn::E202 => self.e202().await,
            CheckFn::E204 => self.e204().await,
            CheckFn::E07 => self.e07().await,
            CheckFn::E04 => self.e04().await,
            CheckFn::E31 => self.e31().await,
            CheckFn::E05 => self.e05().await,
            CheckFn::E08 => self.e08().await,
            CheckFn::E24 => self.e24().await,
            CheckFn::E43 => self.e43().await,
            CheckFn::E1232 => self.e1232().await,
            CheckFn::F02 => self.f02().await,
            CheckFn::F03 => self.f03().await,
            CheckFn::F04 => self.f04().await,
            CheckFn::F05 => self.f05().await,
            CheckFn::F06 => self.f06().await,
            CheckFn::W01 => self.w01().await,
            CheckFn::W02 => self.w02().await,
            CheckFn::W03 => self.w03().await,
            CheckFn::W04 => self.w04().await,
            CheckFn::W05 => self.w05().await,
            CheckFn::W06 => self.w06().await,
            CheckFn::W07 => self.w07().await,
            CheckFn::W08 => self.w08().await,
            CheckFn::W09 => self.w09().await,
            CheckFn::W10 => self.w10().await,
            CheckFn::W11 => self.w11().await,
            CheckFn::W12 => self.w12().await,
            CheckFn::W13 => self.w13().await,
            CheckFn::W14 => self.w14().await,
            CheckFn::W15 => self.w15().await,
            CheckFn::W16 => self.w16().await,
            CheckFn::TspB01
            | CheckFn::TspB02
            | CheckFn::TspB03
            | CheckFn::TspB04
            | CheckFn::W17
            | CheckFn::W18
            | CheckFn::W19
            | CheckFn::W20
            | CheckFn::W21
            | CheckFn::W22
            | CheckFn::W23
            | CheckFn::W24
            | CheckFn::W25
            | CheckFn::W26
            | CheckFn::W27
            | CheckFn::W28
            | CheckFn::W29
            | CheckFn::W30
            | CheckFn::W31
            | CheckFn::AuditA04
            | CheckFn::AuditA05
            | CheckFn::AuditA06
            | CheckFn::RrBuilder
            | CheckFn::RrSkin
            | CheckFn::RrRestore
            | CheckFn::CardPreviewRemoved
            | CheckFn::AsyncMatchPages
            | CheckFn::AsyncReplayRetry
            | CheckFn::TooltipUpdates
            | CheckFn::ExportFocus
            | CheckFn::OverlayPreviewRemoved
            | CheckFn::OnboardingWithoutDemo
            | CheckFn::WU3
            | CheckFn::WO6
            | CheckFn::W32
            | CheckFn::TspB05
            | CheckFn::LayoutStylesheets
            | CheckFn::LayoutSettings
            | CheckFn::LayoutPages
            | CheckFn::LayoutOvlLock
            | CheckFn::LayoutOvlPanel
            | CheckFn::LayoutOvlStage
            | CheckFn::LayoutOvlSolo
            | CheckFn::LayoutOvlBg
            | CheckFn::LayoutOvlText
            | CheckFn::LayoutOvlSkin
            | CheckFn::LayoutOvlArena
            | CheckFn::OverlayCountContrast
            | CheckFn::OverlayNameContrast
            | CheckFn::OverlayPanelDrag
            | CheckFn::OverlayMaxHealth
            | CheckFn::OverlayStateContrast => self.run_late_check(which).await,
            CheckFn::StreamTransport
            | CheckFn::OverlayArenaReset
            | CheckFn::OvlSubChips
            | CheckFn::D63Side
            | CheckFn::D63Zones
            | CheckFn::D63ExactId
            | CheckFn::D63Coexist
            | CheckFn::D63Lifecycle => self.run_tail_check(which).await,
        }
    }

    /// boot.js / 主窗样式补锁（TSPORT-B-01 ~ 04）、切默认 WASM 悬浮层前补的场景（A10-W-17 ~ 30）
    /// 及其后的主窗场景：从 [`Self::run_check`] 拆出来，压住单个 match 的认知复杂度
    /// （clippy cognitive_complexity 上限 40）。
    async fn run_late_check(&self, which: CheckFn) -> R<Outcome> {
        match which {
            CheckFn::TspB01 => self.tsp_b01().await,
            CheckFn::TspB02 => self.tsp_b02().await,
            CheckFn::TspB03 => self.tsp_b03().await,
            CheckFn::TspB04 => self.tsp_b04().await,
            CheckFn::W17 => self.w17().await,
            CheckFn::W18 => self.w18().await,
            CheckFn::W19 => self.w19().await,
            CheckFn::W20 => self.w20().await,
            CheckFn::W21 => self.w21().await,
            CheckFn::W22 => self.w22().await,
            CheckFn::W23 => self.w23().await,
            CheckFn::W24 => self.w24().await,
            CheckFn::W25 => self.w25().await,
            CheckFn::W26 => self.w26().await,
            CheckFn::W27 => self.w27().await,
            CheckFn::W28 => self.w28().await,
            CheckFn::W29 => self.w29().await,
            CheckFn::W30 => self.w30().await,
            CheckFn::W31 => self.w31().await,
            CheckFn::AuditA04 => self.audit_a04().await,
            CheckFn::AuditA05 => self.audit_a05().await,
            CheckFn::AuditA06 => self.audit_a06().await,
            CheckFn::RrBuilder
            | CheckFn::RrSkin
            | CheckFn::RrRestore
            | CheckFn::CardPreviewRemoved
            | CheckFn::AsyncMatchPages
            | CheckFn::AsyncReplayRetry
            | CheckFn::TooltipUpdates
            | CheckFn::ExportFocus
            | CheckFn::OverlayPreviewRemoved
            | CheckFn::OnboardingWithoutDemo
            | CheckFn::OverlayCountContrast
            | CheckFn::OverlayNameContrast
            | CheckFn::OverlayStateContrast
            | CheckFn::OverlayPanelDrag
            | CheckFn::OverlayMaxHealth
            | CheckFn::WU3
            | CheckFn::WO6
            | CheckFn::W32
            | CheckFn::TspB05
            | CheckFn::LayoutStylesheets
            | CheckFn::LayoutSettings
            | CheckFn::LayoutPages
            | CheckFn::LayoutOvlLock
            | CheckFn::LayoutOvlPanel
            | CheckFn::LayoutOvlStage
            | CheckFn::LayoutOvlSolo
            | CheckFn::LayoutOvlBg
            | CheckFn::LayoutOvlText
            | CheckFn::LayoutOvlSkin
            | CheckFn::LayoutOvlArena => self.run_tail_check(which).await,
            other => Err(format!(
                "run_late_check 收到前段场景 {other:?}（应由 run_check 派发）"
            )),
        }
    }

    /// 后补场景的分派：[`Self::run_check`] 与 [`Self::run_late_check`] 都已到 clippy cognitive_complexity 上限 40，
    /// 后补的场景由两边转派到这里。
    async fn run_tail_check(&self, which: CheckFn) -> R<Outcome> {
        match which {
            CheckFn::RrBuilder => self.rr_builder().await,
            CheckFn::RrSkin => self.rr_skin().await,
            CheckFn::RrRestore => self.rr_restore().await,
            CheckFn::CardPreviewRemoved => self.card_preview_removed().await,
            CheckFn::AsyncMatchPages => self.async_match_pages().await,
            CheckFn::AsyncReplayRetry => self.async_replay_retry().await,
            CheckFn::TooltipUpdates => self.tooltip_updates().await,
            CheckFn::ExportFocus => self.export_focus().await,
            CheckFn::OverlayPreviewRemoved => self.overlay_preview_removed().await,
            CheckFn::OnboardingWithoutDemo => self.onboarding_without_demo().await,
            CheckFn::OverlayCountContrast => self.overlay_count_contrast().await,
            CheckFn::OverlayNameContrast => self.overlay_name_contrast().await,
            CheckFn::OverlayStateContrast => self.overlay_state_contrast().await,
            CheckFn::OverlayPanelDrag => self.overlay_panel_drag().await,
            CheckFn::OverlayMaxHealth => self.overlay_max_health().await,
            CheckFn::WU3 => self.w_u3().await,
            CheckFn::WO6 => self.w_o6().await,
            CheckFn::W32 => self.w32().await,
            CheckFn::TspB05 => self.tsp_b05().await,
            CheckFn::LayoutStylesheets => self.layout_stylesheets().await,
            CheckFn::LayoutSettings => self.layout_settings().await,
            CheckFn::LayoutPages => self.layout_pages().await,
            CheckFn::LayoutOvlLock => self.layout_ovl_lock().await,
            CheckFn::LayoutOvlPanel => self.layout_ovl_panel().await,
            CheckFn::LayoutOvlStage => self.layout_ovl_stage().await,
            CheckFn::LayoutOvlSolo => self.layout_ovl_solo().await,
            CheckFn::LayoutOvlBg => self.layout_ovl_bg().await,
            CheckFn::LayoutOvlText => self.layout_ovl_text().await,
            CheckFn::LayoutOvlSkin => self.layout_ovl_skin().await,
            CheckFn::LayoutOvlArena => self.layout_ovl_arena().await,
            CheckFn::StreamTransport => self.stream_transport().await,
            CheckFn::OverlayArenaReset => self.overlay_arena_reset().await,
            CheckFn::OvlSubChips => self.ovl_subchips().await,
            CheckFn::D63Side => self.d63_highlights("SIDE").await,
            CheckFn::D63Zones => self.d63_highlights("ZONES").await,
            CheckFn::D63ExactId => self.d63_highlights("EXACT-ID").await,
            CheckFn::D63Coexist => self.d63_highlights("COEXIST").await,
            CheckFn::D63Lifecycle => self.d63_highlights("LIFECYCLE").await,
            other => Err(format!(
                "run_tail_check 收到 {other:?}（应由 run_check / run_late_check 派发）"
            )),
        }
    }

    async fn goto_tab(tab: &Tab, name: &str) -> R<()> {
        tab.click(&format!(".nav-btn[data-tab=\"{name}\"]"), true)
            .await?;
        tab.settle(400).await
    }

    /// 战绩页一次只渲染一个视图（games / stats / bg），量统计卡、战棋卡之前先切过去。
    async fn goto_matches_view(tab: &Tab, view: &str) -> R<()> {
        tab.click(&format!("#matches-views [data-view=\"{view}\"]"), true)
            .await?;
        tab.settle(300).await
    }

    /* ────────────────── */
    async fn onboarding_without_demo(&self) -> R<Outcome> {
        self.with_page(
            "onboarding",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                let detail = tab.eval(r#"(() => {
                    const steps = [...document.querySelectorAll('#onboard-card .step')].map(step => step.dataset.step);
                    const progress = document.querySelector('.readiness');
                    return {
                        expectedSteps: steps.join(',') === 'hsPath,logConfig,cards,uiMode',
                        ready: progress?.querySelector('.txt').textContent.trim(),
                        width: progress?.querySelector('.readiness-bar i').style.width,
                        modeOptions: document.querySelectorAll('#onboard-ui-mode button[role=radio]').length,
                    };
                })()"#).await?;
                let pass = detail.prop("expectedSteps").truthy()
                    && detail.prop("ready").as_str() == Some("就绪 2 / 4")
                    && detail.prop("width").as_str() == Some("50%")
                    && detail.prop("modeOptions").num() == 2.0;
                Ok(outcome(pass, detail, "四步引导，完成两步时进度为 50%，普通与专家模式可选"))
            }
        ).await
    }

    /// 同一份首页帧开两次：默认替身给 `core.Channel`，场景 `status-ok-events` 不给。两次都经 `__HM_MOCK__.patchState`
    /// 推一帧改卡组名，等首页卡组卡换字，再数订阅与回执——回执只在 Channel 路径发，回落事件时一条都不该有。
    async fn stream_transport(&self) -> R<Outcome> {
        const PROBE: &str = "(async () => { \
            const n = (cmd) => window.__HM_CALLS__.filter((c) => c.cmd === cmd).length; \
            const name = () => document.querySelector('#home-deck .home-deck-name')?.textContent ?? ''; \
            const target = 'H-95 推帧到达'; \
            const st = await window.__TAURI__.core.invoke('get_state'); \
            window.__HM_MOCK__.patchState({ deck: Object.assign({}, st.deck, { name: target }) }); \
            const t0 = performance.now(); \
            while (!name().includes(target) && performance.now() - t0 < 3000) await new Promise((r) => setTimeout(r, 50)); \
            await new Promise((r) => setTimeout(r, 1500)); \
            return { channel: typeof window.__TAURI__.core.Channel, subscribe: n('subscribe_state_stream'), \
              acks: n('state_stream_ack'), arrived: name().includes(target), name: name(), \
              unhandled: (window.__HM_UNHANDLED__ || []).length }; })()";
        let opts = || OpenOpts::main(1000, 700, "zh-CN");
        let channel = self
            .with_page("status-ok", opts(), async |tab: &Tab| tab.eval(PROBE).await)
            .await?;
        let events = self
            .with_page("status-ok-events", opts(), async |tab: &Tab| {
                tab.eval(PROBE).await
            })
            .await?;
        let pass = channel.prop("channel").as_str() == Some("function")
            && channel.prop("subscribe").num() == 1.0
            && channel.prop("acks").num() >= 1.0
            && channel.prop("arrived").truthy()
            && channel.prop("unhandled").num() == 0.0
            && events.prop("channel").as_str() == Some("undefined")
            && events.prop("subscribe").num() == 0.0
            && events.prop("acks").num() == 0.0
            && events.prop("arrived").truthy()
            && events.prop("unhandled").num() == 0.0;
        Ok(outcome(
            pass,
            jobj! { "channel" => channel, "events" => events },
            "Channel：订阅 1 次、回执 ≥ 1、推帧上屏；回落事件：没有 Channel、不订阅、不回执、推帧照常上屏；两次都没有未处理异常",
        ))
    }

    /* ────────────────── */
    /// 对话框真的居中（量对话框在视口里的几何位置，不看样式表怎么写）。
    async fn h01(&self) -> R<Outcome> {
        self.with_page("modal", OpenOpts::main(1280, 800, "zh-CN"), async |tab: &Tab| {
            tab.click("#version", true).await?;
            tab.settle(200).await?;
            let r = tab
                .eval(
                    "(() => { const d = document.getElementById('hm-info'); const rect = d.getBoundingClientRect(); \
                     return { x: rect.x, y: rect.y, w: rect.width, margin: getComputedStyle(d).margin, open: d.open }; })()",
                )
                .await?;
            let expect_x = (1280.0 - r.prop("w").num()) / 2.0;
            let pass = r.prop("open").truthy() && r.prop("y").num() > 0.0 && (r.prop("x").num() - expect_x).abs() <= 24.0;
            Ok(outcome(pass, r, format!("open && y>0 && x≈{}", to_fixed(expect_x, 0))))
        })
        .await
    }

    /* ────────────────── */
    /// 结论条的换行与截断，与 [`Self::e01`] 分工：
    /// 这里量文案不越出卡片、图标与文案同一行；[`Self::e01`] 量文案两行截断（-webkit-box + line-clamp 2 + overflow hidden）、
    /// overflow-wrap:anywhere 的计算值、按钮行先折到文案下方且贴右，并另加一例无断点超长原因。
    async fn h02(&self) -> R<Outcome> {
        self.with_page("logconfig-error", OpenOpts::main(1000, 700, "zh-CN"), async |tab: &Tab| {
            let r = tab
                .eval(
                    "(() => { const hero = document.querySelector('.status-hero').getBoundingClientRect(); \
                     const ic = document.querySelector('.status-hero > .ic').getBoundingClientRect(); \
                     const lead = document.getElementById('status-hero-lead').getBoundingClientRect(); \
                     return { heroRight: hero.right, leadRight: lead.right, icTop: ic.top, leadTop: lead.top }; })()",
                )
                .await?;
            let pass = r.prop("leadRight").num() <= r.prop("heroRight").num() + 1.0
                && (r.prop("icTop").num() - r.prop("leadTop").num()).abs() <= 4.0;
            Ok(outcome(pass, r, "leadRight<=heroRight && icTop≈leadTop（同一行）"))
        })
        .await
    }

    /* ────────────────── */
    async fn e01(&self) -> R<Outcome> {
        let cases: [(&str, &str, i64, i64); 8] = [
            ("status-ok", "zh-CN", 820, 600),
            ("status-ok", "en-US", 1000, 700),
            ("status-ok", "zh-CN", 1000, 700),
            ("status-ok", "en-US", 820, 600),
            ("status-err-many", "zh-CN", 1000, 700),
            ("status-err-many", "en-US", 1000, 700),
            ("status-err-many", "zh-CN", 820, 600),
            ("status-err-many", "en-US", 820, 600),
        ];
        let mut detail = Vec::new();
        for (scenario, lang, w, h) in cases {
            let m = self
                .with_page(scenario, OpenOpts::main(w, h, lang), async |tab: &Tab| {
                    tab.eval(READ_HERO_LEAD).await
                })
                .await?;
            let (pass, reasons) = judge_hero(scenario, &m);
            let row = jobj! {
                "scenario" => scenario,
                "lang" => lang,
                "viewport" => format!("{w}x{h}"),
                "pass" => pass,
                "reasons" => reasons,
            }
            .spread(m);
            detail.push(row);
        }
        let long = self
            .with_page(
                "status-err-many",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| tab.eval(HERO_OVERLONG_JS).await,
            )
            .await?;
        let long_reasons = judge_hero_overlong(&long);
        detail.push(
            jobj! {
                "scenario" => "status-err-many（超长原因）",
                "lang" => "zh-CN",
                "viewport" => "1000x700",
                "pass" => long_reasons.is_empty(),
                "reasons" => Value::Array(long_reasons.into_iter().map(json::js).collect()),
            }
            .spread(long),
        );
        let pass =
            detail.len() == cases.len() + 1 && detail.iter().all(|d| d.prop("pass").truthy());
        Ok(outcome(
            pass,
            Value::Array(detail),
            "所有用例：页头无悬浮层预览按钮，侧栏无悬浮层小卡，快捷操作无悬浮层设置；健康态：结论条隐藏；\
             多错误态：结论条显示，文案完整，或可见字符 >=60% 且复述的错误原因（前 16 字）与「n 项错误」计数都在可见区域；\
             文案计算样式为 -webkit-box（新版 Chromium 报 flow-root）+ line-clamp 2 + overflow-y hidden + overflow-wrap:anywhere；按钮行折到文案下方、右缘贴卡片内容区右缘（±1.5px）；\
             所有用例：可见行数 <=2、文案不越出卡片、图标与文案同一行（|icTop-leadTop|<=4）；\
             另加一例超长原因（无断点长标识 + 长句，zh-CN 1000×700）：恰两行、overflow-y hidden 且有被截掉的行（scrollHeight > clientHeight + 10）、scrollWidth<=clientWidth、不越出卡片、按钮行仍在下方贴右",
        ))
    }

    /* ────────────────── */
    /// 竞技场职业梯队窄列：量职业名不截断、细条宽在 32–100px、行内容不溢出行盒（细条可收缩、有下限，职业名不收缩）。
    async fn e02(&self) -> R<Outcome> {
        let mut detail = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            for (w, h) in [(1000, 700), (986, 700), (820, 600)] {
                let r = self
                    .with_page("arena-ladder", OpenOpts::main(w, h, lang), async |tab: &Tab| {
                        Self::goto_tab(tab, "arena").await?;
                        tab.wait_for(
                            "document.querySelectorAll('#arena-class-ladder-host .arena-ladder-name').length >= 11",
                            10_000,
                        )
                        .await?;
                        tab.settle(200).await?;
                        tab.eval(
                            "(() => { const side = document.getElementById('arena-side'); \
                             const host = document.getElementById('arena-class-ladder-host'); \
                             const rows = [...host.querySelectorAll('.arena-ladder-row')].map((row) => { \
                               const name = row.querySelector('.arena-ladder-name'); \
                               const track = row.querySelector('.arena-ladder-track'); \
                               return { text: name.textContent, clientWidth: name.clientWidth, scrollWidth: name.scrollWidth, \
                                 track: track ? Math.round(track.getBoundingClientRect().width) : null, \
                                 overflow: row.scrollWidth - row.clientWidth }; }); \
                             return { rows, sideRight: side ? side.getBoundingClientRect().right : null, \
                               hostRight: host.getBoundingClientRect().right }; })()",
                        )
                        .await
                    })
                    .await?;
                let rows = r.prop("rows").items();
                let truncated: Vec<Value> = rows
                    .iter()
                    .filter(|x| {
                        !matches!(
                            (x.prop("scrollWidth").as_num().as_ref(), x.prop("clientWidth").as_num().as_ref()),
                            (Some(sw), Some(cw)) if sw <= cw
                        )
                    })
                    .cloned()
                    .collect();
                let tracks: Vec<f64> = rows
                    .iter()
                    .map(|x| x.prop("track"))
                    .filter(|t| !t.is_null())
                    .map(Value::num)
                    .collect();
                let min = tracks.iter().copied().fold(f64::INFINITY, f64::min);
                let max = tracks.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let overflowing: Vec<Value> = rows
                    .iter()
                    .filter(
                        |x| !matches!(x.prop("overflow").as_num().as_ref(), Some(v) if *v <= 1.0),
                    )
                    .cloned()
                    .collect();
                let tracks_ok = tracks.len() == rows.len() && min >= 31.5 && max <= 100.5;
                detail.push(jobj! {
                    "lang" => lang,
                    "viewport" => format!("{w}x{h}"),
                    "pass" => rows.len() >= 11 && truncated.is_empty() && tracks_ok && overflowing.is_empty(),
                    "overflowing" => Value::Array(overflowing),
                    "rows" => rows.len(),
                    "truncated" => Value::Array(truncated),
                    "trackMin" => if tracks.is_empty() { Value::Null } else { json::num(min) },
                    "trackMax" => if tracks.is_empty() { Value::Null } else { json::num(max) },
                    "sideRight" => r.prop("sideRight"),
                    "hostRight" => r.prop("hostRight"),
                });
            }
        }
        let pass = detail.len() == 6 && detail.iter().all(|d| d.prop("pass").truthy());
        Ok(outcome(
            pass,
            Value::Array(detail),
            "每个 .arena-ladder-name scrollWidth<=clientWidth（职业名不出省略号；挤不下时由细条让宽到下限），\
             每行都有细条且宽在 32–100px（trackMin>=32、trackMax<=100），每行内容不溢出行盒（.arena-ladder-row scrollWidth - clientWidth <= 1），\
             且每个用例至少量到 11 行",
        ))
    }

    /* ────────────────── */
    async fn e203(&self) -> R<Outcome> {
        let tables = [
            (
                "matches-table",
                "#matches-table",
                "#matches-body tr.match-row",
            ),
            (
                "matches-bg",
                "#matches-bg-heroes",
                "#matches-bg-heroes-body tr[data-card-id]",
            ),
        ];
        // 战绩页分视图、每次 50 行后，对局视图和战棋视图都矮于 2600：高窗口滚不动，只量 top
        let viewports: [((i64, i64), &[&str]); 3] = [
            ((1000, 700), &["top", "shallow", "deep"]),
            ((1000, 2600), &["top"]),
            ((820, 520), &["top"]),
        ];
        let mut detail = Vec::new();
        for (scenario, table, ready) in tables {
            for ((w, h), states) in viewports {
                let rows = self
                    .with_page(
                        scenario,
                        OpenOpts::main(w, h, "zh-CN"),
                        async |tab: &Tab| {
                            Self::goto_tab(tab, "matches").await?;
                            if scenario == "matches-bg" {
                                Self::goto_matches_view(tab, "bg").await?;
                            }
                            tab.wait_for(
                                &format!(
                                    "!!document.querySelector({})",
                                    json::js(ready).to_compact()
                                ),
                                10_000,
                            )
                            .await?;
                            tab.settle(200).await?;
                            let mut out = Vec::new();
                            for state in states {
                                out.push(sticky_state(tab, table, state).await?);
                            }
                            Ok(out)
                        },
                    )
                    .await?;
                for r in rows {
                    detail.push(
                        jobj! { "table" => table, "viewport" => format!("{w}x{h}") }.spread(r),
                    );
                }
            }
        }
        let pass = !detail.is_empty() && detail.iter().all(|d| d.prop("pass").truthy());
        Ok(outcome(
            pass,
            Value::Array(detail),
            "top：thTop>=页头底-1 且 thTop<首行.top 且 thBottom<=首行.top+2（R5-X1 现状 thTop 比首行低 25px）；\
             shallow（表顶滚到页头底上方 12px）：|thTop-页头底|<=1 且 thTop<首行.top 且表头在最上层；\
             deep（滚进表内约一半）：|thTop-页头底|<=1 且表头在最上层 且表头下方第一条完整可见行在它之下；\
             820 宽（页头不粘顶一档）与 1000×2600（分视图后页面矮于窗口、滚不动）只测 top",
        ))
    }

    /* ────────────────── */
    /// 数值真的贴列右缘（量数值文字与列的几何，不看样式表怎么写）。
    async fn e202(&self) -> R<Outcome> {
        self.with_page("matches-table", OpenOpts::main(1280, 900, "zh-CN"), async |tab: &Tab| {
            Self::goto_tab(tab, "matches").await?;
            Self::goto_matches_view(tab, "stats").await?;
            let r = tab
                .eval(
                    "(() => { const rows = [...document.querySelectorAll('#stats-by-class .bar-row')]; \
                     return rows.slice(0, 5).map((row) => { \
                       const el = row.querySelector('.bar-text'); const box = el.getBoundingClientRect(); \
                       const range = document.createRange(); range.selectNodeContents(el); \
                       const textBox = range.getBoundingClientRect(); \
                       const pseudo = getComputedStyle(el, '::after'); \
                       const hasMark = pseudo.content !== 'none' && pseudo.content !== 'normal'; \
                       const mark = hasMark ? (parseFloat(pseudo.width) || 0) + (parseFloat(getComputedStyle(el).columnGap) || 0) : 0; \
                       return { text: el.textContent, boxRight: box.right, markWidth: mark, textRight: textBox.right, \
                         gap: box.right - mark - textBox.right }; }); })()",
                )
                .await?;
            let pass = r.len() > 0 && r.items().iter().all(|row| row.prop("gap").num() <= 2.0);
            Ok(outcome(pass, r, "每行 .bar-text 的文字右缘 == 列右缘减去 ::after 趋势标记（gap<=2px）"))
        })
        .await
    }

    /* ────────────────── */
    async fn e204(&self) -> R<Outcome> {
        self.with_page("matches-export", OpenOpts::main(1000, 700, "en-US"), async |tab: &Tab| {
            Self::goto_tab(tab, "matches").await?;
            tab.click("#btn-export-csv", true).await?;
            tab.wait_for(
                "(() => { const msg = document.getElementById('matches-io-msg'); \
                 return !!msg && msg.textContent && msg.textContent.trim().length > 0; })()",
                30_000,
            )
            .await?;
            tab.settle(200).await?;
            let r = tab
                .eval(
                    "(() => { const tools = document.querySelector('#tab-matches .page-tools'); \
                     const content = document.getElementById('content'); \
                     return { toolsScroll: tools.scrollWidth, toolsClient: tools.clientWidth, \
                       contentScroll: content.scrollWidth, contentClient: content.clientWidth }; })()",
                )
                .await?;
            let pass = r.prop("contentScroll").num() <= r.prop("contentClient").num() + 1.0;
            Ok(outcome(pass, r, "contentScroll<=contentClient（#content 无横向溢出）"))
        })
        .await
    }

    /* ────────────────── */
    async fn e07(&self) -> R<Outcome> {
        let mut detail = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let r = self
                .with_page("settings-expert", OpenOpts::main(1000, 700, lang), async |tab: &Tab| {
                    Self::goto_tab(tab, "settings").await?;
                    tab.eval(
                        "(() => { const fold = document.querySelector('details.fold[data-tone=\"turn\"]'); \
                         if (fold) fold.open = true; \
                         document.getElementById('counter-modes')?.scrollIntoView({ block: 'start' }); })()",
                    )
                    .await?;
                    tab.settle(300).await?;
                    tab.eval(
                        "(() => { const head = document.getElementById('counter-modes'); \
                         const spans = head ? [...head.children].filter((c) => c.tagName === 'SPAN') : []; \
                         const textCenter = (el) => { const range = document.createRange(); range.selectNodeContents(el); \
                           const b = range.getBoundingClientRect(); return b.left + b.width / 2; }; \
                         const row = [...document.querySelectorAll('.counter-tone-rows .cm-row')].find( \
                           (r) => (r.querySelector('select')?.getBoundingClientRect().height ?? 0) > 0); \
                         const sels = row ? [...row.querySelectorAll('select')] : []; \
                         if (spans.length < 3 || sels.length < 2) return { missing: true }; \
                         const box = (el) => { const b = el.getBoundingClientRect(); return [b.left, b.right]; }; \
                         return { mine: textCenter(spans[1]), opp: textCenter(spans[2]), mineSel: box(sels[0]), oppSel: box(sels[1]) }; })()",
                    )
                    .await
                })
                .await?;
            let inside = |x: &Value, range: &Value| {
                let x = x.num();
                x >= range.idx(0).num() && x <= range.idx(1).num()
            };
            let pass = !r.prop("missing").truthy()
                && inside(r.prop("mine"), r.prop("mineSel"))
                && inside(r.prop("opp"), r.prop("oppSel"));
            detail.push(jobj! { "lang" => lang, "pass" => pass }.spread(r));
        }
        let pass = detail.iter().all(|d| d.prop("pass").truthy());
        Ok(outcome(
            pass,
            Value::Array(detail),
            "表头「我」文字中心落在首行第一个下拉 [left,right] 内，「对手」落在第二个下拉内",
        ))
    }

    /* ────────────────── */
    async fn e04(&self) -> R<Outcome> {
        self.with_page("settings-expert", OpenOpts::main(1280, 800, "zh-CN"), async |tab: &Tab| {
            Self::goto_tab(tab, "settings").await?;
            tab.settle(300).await?;
            let r = tab
                .eval(
                    "(() => { const chain = (el) => { let o = 1; \
                       for (let cur = el; cur && cur !== document.documentElement; cur = cur.parentElement) o *= Number(getComputedStyle(cur).opacity); \
                       return Math.round(o * 1000) / 1000; }; \
                     const rows = [...document.querySelectorAll('.dep.off')].filter((r) => r.getBoundingClientRect().height > 0); \
                     const normalHint = document.querySelector('.setting-row:not(.dep) .hnt'); \
                     const text3 = normalHint ? getComputedStyle(normalHint).color : null; \
                     return { rows: rows.length, text3, items: rows.slice(0, 12).map((row) => { \
                       const lbl = row.querySelector('.lbl, .k'); const hnt = row.querySelector('.hnt'); \
                       return { row: row.className, lblOpacity: lbl ? chain(lbl) : null, hntOpacity: hnt ? chain(hnt) : null, \
                         lblColor: lbl ? getComputedStyle(lbl).color : null }; }) }; })()",
                )
                .await?;
            let text3 = r.prop("text3");
            let is_one_or_null = |v: &Value| v.is_null() || matches!(v.as_num().as_ref(), Some(n) if *n == 1.0);
            let pass = r.prop("rows").num() > 0.0
                && r.prop("items").items().iter().all(|it| {
                    is_one_or_null(it.prop("lblOpacity"))
                        && is_one_or_null(it.prop("hntOpacity"))
                        && (it.prop("lblColor").is_null() || it.prop("lblColor").same(text3))
                });
            Ok(outcome(
                pass,
                r,
                ".dep.off 行里 .lbl / .hnt 的祖先 opacity 连乘 = 1；行名颜色 = 普通行说明段颜色（--hm-text-3）",
            ))
        })
        .await
    }

    /* ────────────────── */
    async fn e31(&self) -> R<Outcome> {
        self.with_page("settings-expert", OpenOpts::main(1280, 800, "en-US"), async |tab: &Tab| {
            Self::goto_tab(tab, "settings").await?;
            tab.settle(300).await?;
            let r = tab
                .eval(
                    "(() => { const rowOf = (id) => document.getElementById(id)?.closest('.setting-row') ?? null; \
                     const lblLeft = (id) => rowOf(id)?.querySelector('.lbl')?.getBoundingClientRect().left ?? null; \
                     const kv = document.querySelector('.kv.dep.dep-http .k'); \
                     return { opacityGroup: rowOf('set-opacity')?.closest('.settings-fold')?.getAttribute('data-group') ?? null, \
                       appearanceDepOverlay: document.querySelectorAll('.settings-fold[data-group=\"appearance\"] .setting-row.dep-overlay').length, \
                       opacity: lblLeft('set-opacity'), sibling: lblLeft('set-scale'), \
                       kv: kv ? kv.getBoundingClientRect().left : null, port: lblLeft('set-http-overlay-port') }; })()",
                )
                .await?;
            let near = |a: &Value, b: &Value| !a.is_null() && !b.is_null() && (a.num() - b.num()).abs() <= 1.0;
            let pass = r.prop("opacityGroup").as_str() == Some("appearance")
                && matches!(r.prop("appearanceDepOverlay").as_num().as_ref(), Some(n) if *n == 3.0)
                && near(r.prop("opacity"), r.prop("sibling"))
                && near(r.prop("kv"), r.prop("port"));
            Ok(outcome(
                pass,
                r,
                "三滑杆在外观组；外观组 .dep-overlay 行数 = 3；|不透明度.lbl.left − 缩放.lbl.left| ≤ 1；|浏览器源地址.k.left − 端口.lbl.left| ≤ 1",
            ))
        })
        .await
    }

    /* ────────────────── */
    async fn e05(&self) -> R<Outcome> {
        self.with_page("settings-expert", OpenOpts::main(1000, 700, "zh-CN"), async |tab: &Tab| {
            Self::goto_tab(tab, "settings").await?;
            tab.settle(300).await?;
            let r = tab
                .eval(
                    "['btn-skin-accent-reset', 'btn-skin-bg-color-reset'].map((id) => { \
                     const el = document.getElementById(id); const b = el ? el.getBoundingClientRect() : null; \
                     return { id, w: b ? b.width : 0, h: b ? b.height : 0, tip: el ? el.getAttribute('data-tip') : null, \
                       icon: !!el?.querySelector('svg use') }; })",
                )
                .await?;
            let pass = r.items().iter().all(|x| {
                x.prop("w").num() >= 24.0 && x.prop("h").num() >= 24.0 && x.prop("tip").truthy() && x.prop("icon").truthy()
            });
            Ok(outcome(pass, r, "两枚复位控件 ≥24×24、有复位图标、data-tip 非空（修前 8×8 无字圆点）"))
        })
        .await
    }

    /* ────────────────── */
    async fn e08(&self) -> R<Outcome> {
        let mut detail = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let r = self
                .with_page("matches-fail", OpenOpts::main(1000, 700, lang), async |tab: &Tab| {
                    Self::goto_tab(tab, "matches").await?;
                    tab.settle(600).await?;
                    tab.eval(
                        "(() => { const banner = document.getElementById('matches-load-error'); \
                         const retry = document.getElementById('btn-matches-load-retry'); \
                         const metrics = document.getElementById('matches-metrics'); \
                         const vis = (el) => !!el && getComputedStyle(el).display !== 'none'; \
                         return { bannerVisible: vis(banner), bannerBottom: banner ? banner.getBoundingClientRect().bottom : null, \
                           retryBottom: retry ? retry.getBoundingClientRect().bottom : null, metricsVisible: vis(metrics), \
                           innerHeight: window.innerHeight }; })()",
                    )
                    .await
                })
                .await?;
            let ih = r.prop("innerHeight").num();
            let pass = r.prop("bannerVisible").truthy()
                && !r.prop("bannerBottom").is_null()
                && r.prop("bannerBottom").num() <= ih
                && !r.prop("retryBottom").is_null()
                && r.prop("retryBottom").num() <= ih
                && !r.prop("metricsVisible").truthy();
            detail.push(jobj! { "lang" => lang, "pass" => pass }.spread(r));
        }
        let pass = detail.iter().all(|d| d.prop("pass").truthy());
        Ok(outcome(
            pass,
            Value::Array(detail),
            "横幅可见且 bottom<=innerHeight、「重试」bottom<=innerHeight、#matches-metrics 不显示",
        ))
    }

    /* ────────────────── */
    async fn e24(&self) -> R<Outcome> {
        self.with_page("matches-mixed", OpenOpts::main(1000, 700, "en-US"), async |tab: &Tab| {
            Self::goto_tab(tab, "matches").await?;
            tab.wait_for("!!document.querySelector('#matches-body tr.match-row')", 10_000).await?;
            tab.settle(300).await?;
            let r = tab
                .eval(
                    "(() => { const rows = [...document.querySelectorAll('#matches-body tr.match-row')].slice(0, 24); \
                     const hs = rows.map((tr) => Math.round(tr.getBoundingClientRect().height)); \
                     const content = document.getElementById('content'); \
                     const more = document.getElementById('btn-filter-more').getBoundingClientRect(); \
                     const clear = document.getElementById('btn-filter-clear').getBoundingClientRect(); \
                     const noteRows = rows.filter((tr) => tr.classList.contains('has-note')); \
                     const noteMarks = noteRows.map((tr) => { const td = tr.querySelector('td'); \
                       const mark = td.querySelector('.match-note-mark'); const cellRect = td.getBoundingClientRect(); \
                       const mr = mark ? mark.getBoundingClientRect() : { width: 0, right: 0 }; \
                       const pad = parseFloat(getComputedStyle(td).paddingRight) || 0; \
                       return { w: Math.round(mr.width), slack: Math.round(cellRect.right - pad - mr.right), \
                         timeCut: (() => { const t = td.querySelector('.match-time'); return t ? t.scrollWidth > t.clientWidth : true; })() }; }); \
                     return { rows: rows.length, minH: Math.min(...hs), maxH: Math.max(...hs), \
                       contentScroll: content.scrollWidth, contentClient: content.clientWidth, \
                       moreTop: more.top, clearTop: clear.top, noteRows: noteRows.length, noteMarks }; })()",
                )
                .await?;
            let pass = r.prop("rows").num() > 0.0
                && r.prop("maxH").num() - r.prop("minH").num() <= 1.0
                && r.prop("contentScroll").num() <= r.prop("contentClient").num() + 1.0
                && (r.prop("moreTop").num() - r.prop("clearTop").num()).abs() <= 2.0
                && r.prop("noteRows").num() > 0.0
                && r.prop("noteMarks").items().iter().all(|m| m.prop("w").num() >= 12.0 && m.prop("slack").num() >= -1.0);
            Ok(outcome(
                pass,
                r,
                "行高 max−min ≤1（修前战棋 / 地下竞技场行 48、其余 36）；#content 无横向溢出；两颗按钮 top 相差 ≤2；\
                 有笔记的行笔记标记宽 ≥12 且右缘不越过单元格内容区（NEW-ui-css-02；timeCut 只记录时间文字是否被截）",
            ))
        })
        .await
    }

    /* ────────────────── */
    async fn e43(&self) -> R<Outcome> {
        self.with_page("decklib-long", OpenOpts::main(820, 600, "zh-CN"), async |tab: &Tab| {
            Self::goto_tab(tab, "decklib").await?;
            tab.wait_for("document.querySelectorAll('.decklib-head').length >= 5", 10_000).await?;
            tab.settle(300).await?;
            let r = tab
                .eval(
                    "[...document.querySelectorAll('.decklib-head')].map((head) => { \
                     const h = head.getBoundingClientRect(); const a = head.querySelector('.decklib-actions').getBoundingClientRect(); \
                     const n = head.querySelector('.decklib-name').getBoundingClientRect(); \
                     return { gap: Math.round(h.right - a.right), sameLine: Math.abs(a.top - n.top) < n.height }; })",
                )
                .await?;
            let pass = r.len() >= 5
                && r.items().iter().all(|x| x.prop("gap").num() <= 12.0 && x.prop("sameLine").truthy());
            Ok(outcome(pass, r, "每行 .decklib-actions 右缘与行右缘差 ≤12px，且与卡名同一行"))
        })
        .await
    }

    /* ───────── 竞技场历史选牌列表布局 ───────── */
    async fn e1232(&self) -> R<Outcome> {
        let mut detail = Vec::new();
        for (w, h) in [(1000i64, 700i64), (1280, 800)] {
            let r = self
                .with_page("arena-runs", OpenOpts::main(w, h, "en-US"), async |tab: &Tab| {
                    Self::goto_tab(tab, "arena").await?;
                    tab.click("[data-run-id=\"run-smoke-1\"] .arena-picks-toggle", true).await?;
                    tab.wait_for("document.querySelectorAll('.arena-picks .name').length >= 20", 10_000).await?;
                    tab.settle(300).await?;
                    let layout = tab.eval(
                        "(() => { const tab = document.getElementById('tab-arena').getBoundingClientRect(); \
                         const side = document.getElementById('arena-side').getBoundingClientRect(); \
                         const names = [...document.querySelectorAll('.arena-picks .name')]; \
                         const cut = names.filter((n) => n.scrollWidth > n.clientWidth + 1).length; \
                         return { tabRight: tab.right, sideRight: side.right, pageScroll: document.documentElement.scrollWidth, \
                           innerWidth: window.innerWidth, names: names.length, cut }; })()",
                    )
                    .await?;
                    let rows = tab.eval(r#"(async () => {
                      const sc = window.__HM_SCENARIO__;
                      const mock = window.__HM_MOCK__;
                      const card = (id) => document.querySelector(`#arena-list [data-run-id="${id}"]`);
                      const wait = async (check) => {
                        for (let i = 0; i < 200; i++) {
                          if (check()) return true;
                          await new Promise(resolve => setTimeout(resolve, 25));
                        }
                        return false;
                      };
                      const refresh = () => mock.patchState({arenaRevision: (mock.getState().arenaRevision || 0) + 1});
                      const original = sc.arenaRuns[0];
                      const history = card(original.id);
                      const toggle = history.querySelector('.arena-picks-toggle');
                      toggle.focus();
                      const live = {...original, id: 'run-smoke-live', done: false, picks: [], curve: [0, 0, 0, 0, 0, 0, 0, 0], displayCount: 0, heroName: 'Current run'};
                      const second = {...original, id: 'run-smoke-history-2', heroName: 'Second history'};
                      sc.arenaRuns = [live, original, second];
                      refresh();
                      if (!await wait(() => card(live.id) && card(second.id))) return {pass: false, stage: 'insert'};
                      const keptOnInsert = card(original.id) === history && history.querySelector('.arena-picks-toggle') === toggle;
                      sc.arenaRuns = [second, original, live];
                      refresh();
                      if (!await wait(() => document.querySelector('#arena-list .arena-run')?.dataset.runId === second.id)) return {pass: false, stage: 'reorder'};
                      const keptOnReorder = card(original.id) === history && document.activeElement === toggle && toggle.getAttribute('aria-expanded') === 'true';
                      let mutations = 0;
                      const observer = new MutationObserver(records => { mutations += records.length; });
                      observer.observe(history, {subtree: true, childList: true, attributes: true, characterData: true});
                      mock.patchState({hs: {...mock.getState().hs, arenaOffer: {source: 'memory', cards: [{cardId: 'SMOKE_NEW_OFFER', name: 'Live offer updated', cost: 2}]}}});
                      const offerVisible = await wait(() => card(live.id)?.querySelector('.arena-offer-list')?.textContent.includes('Live offer updated'));
                      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
                      observer.disconnect();
                      const historyQuiet = mutations === 0;
                      sc.arenaRuns = [live, {...original, heroName: 'Updated history'}];
                      refresh();
                      const updatedOwnRow = await wait(() => card(original.id)?.querySelector('.arena-run-hero-name')?.textContent === 'Updated history' && !card(second.id));
                      const stillExpanded = card(original.id)?.querySelector('.arena-picks-toggle')?.getAttribute('aria-expanded') === 'true';
                      return {pass: keptOnInsert && keptOnReorder && offerVisible && historyQuiet && updatedOwnRow && stillExpanded,
                        keptOnInsert, keptOnReorder, offerVisible, historyQuiet, mutations, updatedOwnRow, stillExpanded};
                    })()"#).await?;
                    Ok(layout.spread(jobj! { "rowUpdates" => rows }))
                })
                .await?;
            let pass = r.prop("sideRight").num() <= r.prop("tabRight").num() - 27.0
                && r.prop("pageScroll").num() <= r.prop("innerWidth").num()
                && (w < 1280 || r.prop("cut").num() <= (r.prop("names").num() * 0.05).floor())
                && r.prop("rowUpdates").prop("pass").truthy();
            detail.push(jobj! { "viewport" => format!("{w}x{h}"), "pass" => pass }.spread(r));
        }
        let pass = detail.iter().all(|d| d.prop("pass").truthy());
        Ok(outcome(
            pass,
            Value::Array(detail),
            "右栏不溢出，1280宽截断卡名≤5%；轮次插入/换序保留历史行及焦点，实时报价不改历史行，行更新/删除按id生效",
        ))
    }

    /* ───────────── 悬浮层几何（IR2） ───────────── */

    /// 逐个视口开悬浮层页、量一次，汇总成 `{ pass, detail }`。
    async fn overlay_cases(
        &self,
        cases: &[OvlCase],
        measure: &str,
        judge: impl Fn(&Value, &OvlCase) -> Vec<String>,
    ) -> R<(bool, Value)> {
        let mut detail = Vec::new();
        for c in cases {
            let opts = OpenOpts {
                page_overlay: true,
                lang: c.lang.to_owned(),
                width: c.w,
                height: c.h,
                light: false,
                settings: c.settings.clone(),
                query: c.query.map(str::to_owned),
            };
            let r = self
                .with_page(c.scenario, opts, async |tab: &Tab| {
                    let mounted = tab
                        .wait_for(OVL_FIRST_FRAME_JS, OVL_FIRST_FRAME_MS)
                        .await
                        .is_ok();
                    tab.settle(500).await?;
                    let prepared = match c.prepare {
                        Some(js) => {
                            let got = tab.eval(js).await?;
                            tab.settle(300).await?;
                            Some(got)
                        }
                        None => None,
                    };
                    let mut measured = tab
                        .eval(measure)
                        .await
                        .unwrap_or_else(|e| jobj! { "measureError" => e });
                    if let Some(got) = prepared {
                        measured.set("prepared", got);
                    }
                    let frame = jobj! { "mounted" => mounted, "bad" => frame_bad_logs(tab) };
                    Ok(measured.spread(jobj! { "frame" => frame }))
                })
                .await?;
            // 防假绿：空页面上量出的「没相交 / 没溢出」不算数，首帧与页面日志的判据排在各条自己的判据前面
            let mut reasons = frame_reasons(&r);
            reasons.extend(judge(&r, c));
            let label = format!(
                "{} {}x{} {}",
                c.scenario,
                c.w,
                c.h,
                c.label.as_deref().unwrap_or("")
            );
            detail.push(
                jobj! {
                    "case" => label.trim(),
                    "pass" => reasons.is_empty(),
                    "reasons" => Value::Array(reasons.into_iter().map(json::js).collect()),
                }
                .spread(r),
            );
        }
        let pass = !detail.is_empty() && detail.iter().all(|d| d.prop("pass").truthy());
        Ok((pass, Value::Array(detail)))
    }

    /* ────────────────── */
    async fn f02(&self) -> R<Outcome> {
        let cases: Vec<OvlCase> = [(1280, 800), (1366, 768), (1920, 1080), (2560, 1080)]
            .into_iter()
            .map(|(w, h)| OvlCase::new("ovl-constructed", w, h))
            .collect();
        let measure = format!(
            "(() => {{ {RECT_HELPERS}
            const chips = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')].map(window.__r7Rect);
            const pairs = [];
            for (let i = 0; i < chips.length; i += 1)
              for (let j = i + 1; j < chips.length; j += 1) {{
                const hit = window.__r7Hit(chips[i], chips[j]);
                if (hit) pairs.push([i, j, Math.round(hit.ratio * 100) / 100]);
              }}
            return {{ n: chips.length, pairs }};
          }})()"
        );
        let (pass, detail) = self
            .overlay_cases(&cases, &measure, |r, _| {
                let mut out = Vec::new();
                if r.prop("n").num() != 9.0 {
                    out.push(format!("胶囊 {} 枚（应为 9）", r.prop("n").js_string()));
                }
                for p in r.prop("pairs").items() {
                    if p.idx(2).num() > 0.1 {
                        out.push(format!(
                            "{}/{} 重叠 {}",
                            p.idx(0).js_string(),
                            p.idx(1).js_string(),
                            p.idx(2).js_string()
                        ));
                    }
                }
                out
            })
            .await?;
        Ok(outcome(
            pass,
            detail,
            "9 枚胶囊两两重叠比例（交叠面积 ÷ 较小者）≤ 0.1",
        ))
    }

    /* ────────────────── */
    async fn f03(&self) -> R<Outcome> {
        let views = [
            (1920, 1080, 1.6),
            (1280, 800, 1.6),
            (1366, 768, 1.4),
            (1024, 768, 1.0),
        ];
        let mut cases = Vec::new();
        for (w, h, s) in views {
            let mut a = OvlCase::new("ovl-constructed", w, h);
            a.label = Some(format!("s{} 缺省", js_num(s)));
            a.settings = jobj! { "overlayScale" => s };
            cases.push(a);
            let mut b = OvlCase::new("ovl-constructed", w, h);
            b.label = Some(format!("s{} 面板在屏顶", js_num(s)));
            b.pinned = true;
            b.settings = jobj! { "overlayScale" => s };
            b.prepare = Some(PIN_DECK_TOP_RIGHT);
            cases.push(b);
        }
        let measure = format!(
            "(() => {{ {RECT_HELPERS}
            const box = document.getElementById('secret-cands');
            const deck = document.getElementById('deck-panel');
            const b = window.__r7Rect(box);
            const d = window.__r7Rect(deck);
            return {{ shown: !box.classList.contains('hidden'), deckShown: !deck.classList.contains('hidden'), box: b, deck: d, hit: window.__r7Hit(b, d) }};
          }})()"
        );
        let (pass, detail) = self
            .overlay_cases(&cases, &measure, |r, c| {
                let mut out = Vec::new();
                if !r.prop("shown").truthy() {
                    out.push("奥秘浮窗没出来".to_owned());
                }
                if !r.prop("deckShown").truthy() {
                    out.push("我方面板没出来".to_owned());
                }
                if r.prop("hit").truthy() {
                    out.push(format!(
                        "浮窗与面板相交 {}px",
                        js_num(js_round(r.at(&["hit", "ix"]).num()))
                    ));
                }
                let (box_r, deck_l) = (r.at(&["box", "r"]).num(), r.at(&["deck", "l"]).num());
                if c.pinned && box_r > deck_l - 4.0 + 0.5 {
                    out.push(format!(
                        "浮窗右缘 {} > 面板左缘 {} − 4",
                        to_fixed(box_r, 1),
                        to_fixed(deck_l, 1)
                    ));
                }
                out
            })
            .await?;
        Ok(outcome(
            pass,
            detail,
            "#secret-cands 与 #deck-panel 不相交；面板在屏顶时浮窗右缘 ≤ 面板左缘 − 4",
        ))
    }

    /* ────────────────── */
    async fn f04(&self) -> R<Outcome> {
        let mut big = OvlCase::new("ovl-mulligan", 1920, 1080);
        big.label = Some("s1.4".to_owned());
        big.settings = jobj! { "overlayScale" => 1.4 };
        let cases = [
            OvlCase::new("ovl-mulligan", 1280, 800),
            OvlCase::new("ovl-mulligan", 1024, 768),
            big,
        ];
        let measure = format!(
            "(() => {{ {RECT_HELPERS}
            const cells = [...document.querySelectorAll('#mulligan-options .mulligan-card-stats')].map(window.__r7Rect);
            const hits = [];
            for (const id of ['opp-panel', 'deck-panel']) {{
              const el = document.getElementById(id);
              if (!el || el.classList.contains('hidden')) continue;
              const p = window.__r7Rect(el);
              cells.forEach((c, i) => {{ const hit = window.__r7Hit(p, c); if (hit) hits.push([id, i, Math.round(hit.ix)]); }});
            }}
            return {{ cells: cells.length, hits }};
          }})()"
        );
        let (pass, detail) = self
            .overlay_cases(&cases, &measure, |r, _| {
                let mut out = Vec::new();
                if r.prop("cells").num() != 4.0 {
                    out.push(format!(
                        "评分格 {} 个（应为 4）",
                        r.prop("cells").js_string()
                    ));
                }
                for hit in r.prop("hits").items() {
                    out.push(format!(
                        "{} 压第 {} 格 {}px",
                        hit.idx(0).js_string(),
                        hit.idx(1).js_string(),
                        hit.idx(2).js_string()
                    ));
                }
                out
            })
            .await?;
        Ok(outcome(
            pass,
            detail,
            "4 个 .mulligan-card-stats 与可见的 #opp-panel / #deck-panel 均不相交",
        ))
    }

    /* ────────────────── */
    async fn f05(&self) -> R<Outcome> {
        let cases = [
            OvlCase::new("ovl-constructed", 1366, 768),
            OvlCase::new("ovl-constructed", 1280, 800),
        ];
        let measure = format!(
            "(() => {{ {RECT_HELPERS}
            const boardRight = Math.min(innerWidth, innerWidth / 2 + 2 * innerHeight / 3);
            const x = boardRight - 0.17 * innerHeight;
            const l = Math.max(0, Math.round(x));
            const zone = {{ l, t: Math.round(0.4 * innerHeight), w: Math.min(innerWidth, Math.round(x + 0.15 * innerHeight)) - l, h: Math.round(0.14 * innerHeight) }};
            zone.r = zone.l + zone.w; zone.b = zone.t + zone.h;
            const d = window.__r7Rect(document.getElementById('deck-panel'));
            const hit = window.__r7Hit(d, zone);
            return {{ drawn: !!document.querySelector('#calib-zones, .calib-zone'), zone, deck: d, covered: hit ? Math.round((hit.area / (zone.w * zone.h)) * 100) : 0, bottomInView: d.b <= innerHeight + 0.5 }};
          }})()"
        );
        let (pass, detail) = self
            .overlay_cases(&cases, &measure, |r, _| {
                if r.prop("drawn").truthy() {
                    return vec!["仍在绘制棋盘区域框".to_owned()];
                }
                let mut out = Vec::new();
                if r.prop("covered").num() > 0.0 {
                    out.push(format!(
                        "我方面板盖住结束回合区 {}%",
                        r.prop("covered").js_string()
                    ));
                }
                if !r.prop("bottomInView").truthy() {
                    out.push("让位后面板底边越出客户区".to_owned());
                }
                out
            })
            .await?;
        Ok(outcome(
            pass,
            detail,
            "#deck-panel 与结束回合避让区不相交，底边仍在客户区内",
        ))
    }

    /* ────────────────── */
    async fn f06(&self) -> R<Outcome> {
        let cases: Vec<OvlCase> = ["ovl-mulligan", "ovl-waiting", "ovl-constructed"]
            .into_iter()
            .map(|s| {
                let mut c = OvlCase::new(s, 300, 640);
                c.query = Some("panel=deck");
                // 独立面板窗只在设置开着独立窗时存在：宿主据此收起全屏层的三块面板（场景照宿主口径改 `overlay.panels`）
                c.settings = jobj! { "extraWindows" => true };
                c
            })
            .collect();
        let measure = "(() => {
            const panel = document.getElementById('deck-panel');
            const body = document.getElementById('deck-body');
            const head = panel.querySelector('.panel-header');
            const zoom = parseFloat(getComputedStyle(panel).getPropertyValue('--body-zoom')) || 1;
            const rows = body.querySelectorAll('[data-deck-main]').length;
            return { shown: !panel.classList.contains('hidden'), rows, zoom, header: head.getBoundingClientRect().height, scroll: [body.scrollHeight, body.clientHeight] };
          })()";
        let (pass, detail) = self
            .overlay_cases(&cases, measure, |r, _| {
                let mut out = Vec::new();
                // 防假绿：面板没显示时头部高 0、zoom 缺省 1、scroll [0,0]，几条判据全都「满足」
                if !r.prop("shown").truthy() {
                    out.push("卡组面板没显示（#deck-panel.hidden）".to_owned());
                }
                if r.prop("header").num() <= 0.0 || r.prop("rows").num() <= 0.0 {
                    out.push(format!(
                        "卡组面板没渲染出来（头部 {}px、主列表 {} 行）",
                        r.prop("header").js_string(),
                        r.prop("rows").js_string()
                    ));
                }
                let header = r.prop("header");
                if header.num() > 64.0 {
                    out.push(format!("头部 {}px", header.js_string()));
                }
                let scroll = r.prop("scroll");
                let fits = scroll.idx(0).num() <= scroll.idx(1).num() + 2.0;
                let zoom = r.prop("zoom").num();
                if !((0.9..=1.1).contains(&zoom)) && !fits {
                    let joined = scroll
                        .items()
                        .iter()
                        .map(Value::js_string)
                        .collect::<Vec<_>>()
                        .join("/");
                    out.push(format!("缩放 {} 且仍要滚动 {joined}", js_num(zoom)));
                }
                if zoom > 1.001 {
                    out.push(format!("内容被放大到 {}", js_num(zoom)));
                }
                out
            })
            .await?;
        Ok(outcome(
            pass,
            detail,
            "bodyZoom ≤ 1，且 ∈[0.9,1.1] 或内容装得下（scrollHeight ≤ clientHeight + 2）；头部 ≤ 64px",
        ))
    }

    /* ───────── W-O6（wp17 真机疑点：象牙 + 深色基底时两扇独立面板窗的面色）───────── */
    async fn w_o6(&self) -> R<Outcome> {
        let vm = skin_vm_ivory_dark()?;
        let measure = format!(
            "(async () => {{ const s = window.__HM_MOCK__.getState(); \
             window.__HM_MOCK__.emit('state', {{ ...s, seq: (s.seq || 0) + 100, skin: {} }}); {WO6_MEASURE} }})()",
            vm.to_compact()
        );
        let cases: Vec<OvlCase> = [("panel=deck", "deck"), ("panel=opp", "opp")]
            .into_iter()
            .map(|(query, label)| {
                let mut c = OvlCase::new("ovl-constructed", 300, 640);
                c.query = Some(query);
                c.label = Some(label.to_owned());
                // 独立面板窗只在开着独立窗时存在；皮肤键同 hm-app 导出这份 VM 时的设置（两边同步改）
                c.settings = jobj! {
                    "extraWindows" => true,
                    "skinPreset" => "ivory",
                    "skinBase" => "dark",
                    "skinAccent" => "#2468c4",
                    "skinBgColor" => "#f2f2f5",
                };
                c
            })
            .collect();
        let (each, windows) = self
            .overlay_cases(&cases, &measure, |r, _| {
                let mut out = Vec::new();
                let which = r.prop("which").js_string();
                if !r.prop("shown").truthy() {
                    out.push(format!("#{which}-panel 没显示"));
                }
                if r.prop("tone").as_str() != Some("light") {
                    out.push(format!(
                        "html[data-tile-tone] = {}（应为 light）",
                        r.prop("tone").js_string()
                    ));
                }
                if r.prop("surface").as_str().unwrap_or("").is_empty() {
                    out.push("--hm-surface-rgb 为空".to_owned());
                }
                out
            })
            .await?;
        // 两扇窗逐项对拍：实测值直接写进说明
        let (deck, opp) = (windows.idx(0), windows.idx(1));
        let diff: Vec<Value> = ["tone", "surface", "panelBg"]
            .into_iter()
            .filter(|k| deck.prop(k).to_compact() != opp.prop(k).to_compact())
            .map(|k| {
                json::js(format!(
                    "{k}：卡组窗 {} ≠ 对手窗 {}",
                    deck.prop(k).js_string(),
                    opp.prop(k).js_string()
                ))
            })
            .collect();
        let ov = vm.prop("overlay");
        let host = jobj! {
            "base" => ov.prop("base").clone(),
            "tileTone" => ov.prop("tileTone").clone(),
            "panelAlpha" => ov.prop("panelAlpha").clone(),
            "surface" => ov.at(&["cssVars", "--hm-surface-rgb"]).clone(),
        };
        Ok(outcome(
            each && windows.len() == 2 && diff.is_empty(),
            jobj! { "diff" => Value::Array(diff), "hostVm" => host, "windows" => windows },
            "象牙 + 深色基底（宿主 VM 由 schema 导出步顺带写）：?panel=deck / ?panel=opp 两扇 300×640 独立窗都显示面板，\
             html[data-tile-tone] 都是 light、--hm-surface-rgb 相同、#deck-panel / #opp-panel 计算背景色相同",
        ))
    }
}

/// W-O6 的宿主皮肤 VM 夹具文件名：在 `HM_SMOKE_SETTINGS_SCHEMA` 同目录，由同一步导出（hm-app
/// `tests/port_settings_schema.rs` 的 `export_settings_ui_schema_for_smoke` 顺带写，`SMOKE_SKIN_VM_FILE` 同名）。
/// 悬浮层 / 独立面板窗的皮肤只认宿主下发的 `AppState.skin`（hm-ui 不按设置现算），光改帧里的 `skinPreset` / `skinBase`
/// 量到的仍是回放夹具那套 slate。
const SKIN_VM_FILE: &str = "skin-vm-ivory-dark.json";

fn skin_vm_ivory_dark() -> R<Value> {
    let schema = std::env::var_os("HM_SMOKE_SETTINGS_SCHEMA")
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "W-O6 要 HM_SMOKE_SETTINGS_SCHEMA（皮肤 VM 夹具在它同目录）".to_owned())?;
    let path = std::path::Path::new(&schema).with_file_name(SKIN_VM_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "读 {} 失败：{e}（重跑 schema 导出步，它顺带写这份皮肤 VM）",
            path.display()
        )
    })?;
    json::parse(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))
}

/// W-O6 的页内量取（接在推皮肤帧之后）：等两拍 rAF + 300 ms，量根节点的 tone / base / `--hm-surface-rgb` /
/// `--panel-alpha`、本窗面板根节点（`?panel=` → `#<panel>-panel`）的计算背景色 / 背景图 / class、body 与 html 的背景色，
/// 以及面板矩形与视口（看截图均值会不会把面板外的透明区算进去）。
const WO6_MEASURE: &str = "await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); \
     await new Promise((r) => setTimeout(r, 300)); \
     const which = new URLSearchParams(location.search).get('panel'); \
     const root = document.documentElement; const rs = getComputedStyle(root); \
     const panel = document.getElementById(which + '-panel'); const ps = panel ? getComputedStyle(panel) : null; \
     const rect = panel ? panel.getBoundingClientRect() : null; \
     return { which, tone: root.getAttribute('data-tile-tone'), base: root.getAttribute('data-base'), \
       surface: rs.getPropertyValue('--hm-surface-rgb').trim(), panelAlpha: rs.getPropertyValue('--panel-alpha').trim(), \
       shown: !!panel && !panel.classList.contains('hidden') && panel.getClientRects().length > 0, \
       panelBg: ps ? ps.backgroundColor : null, panelBgImage: ps ? ps.backgroundImage : null, \
       panelClass: panel ? panel.className : null, bodyClass: document.body.className, \
       bodyBg: getComputedStyle(document.body).backgroundColor, htmlBg: rs.backgroundColor, \
       rect: rect ? [rect.x, rect.y, rect.width, rect.height].map(Math.round) : null, viewport: [innerWidth, innerHeight] };";

/// 悬浮层用例。
#[derive(Clone)]
pub struct OvlCase {
    scenario: &'static str,
    w: i64,
    h: i64,
    lang: &'static str,
    label: Option<String>,
    pinned: bool,
    settings: Value,
    query: Option<&'static str>,
    /// 首帧稳定后、量取之前在页内执行（推帧改落位等），返回值记进 detail 的 `prepared`
    prepare: Option<&'static str>,
}

impl OvlCase {
    fn new(scenario: &'static str, w: i64, h: i64) -> Self {
        Self {
            scenario,
            w,
            h,
            lang: "en-US",
            label: None,
            pinned: false,
            settings: jobj! {},
            query: None,
            prepare: None,
        }
    }
}

/// 我方面板挪到屏顶右侧（`f03` 用它让面板与奥秘浮窗同处一排）：落位全按 DOM 量——缺省落位下面板的屏上宽与右侧留白
/// 原样保留，只把顶边推到视口高的 10%，推帧写带贴右锚点的 `overlayPosDeck`（宿主只放行带合法锚点的位置；不在驱动端抄
/// hm-ui 的缩放 / 留白公式）。
const PIN_DECK_TOP_RIGHT: &str = "(async () => {
    const deck = document.getElementById('deck-panel').getBoundingClientRect();
    const ratio = (v) => Math.round(v * 1e5) / 1e5;
    const pos = { x: Math.round(deck.left), y: Math.round(innerHeight * 0.1) };
    pos.anchor = { h: 'right', x: ratio((innerWidth - deck.right) / innerWidth), y: ratio(pos.y / innerHeight) };
    const s = window.__HM_MOCK__.getState();
    window.__HM_MOCK__.emit('state', { ...s, seq: (s.seq || 0) + 1, settings: { ...s.settings, overlayPosDeck: pos } });
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return { pos, defaultRight: Math.round(innerWidth - deck.right), width: Math.round(deck.width) };
  })()";

/// 页面里执行：两块矩形的交叠（像素面积）与比例（÷ 较小者面积）
const RECT_HELPERS: &str = "
  window.__r7Rect = (el) => { const x = el.getBoundingClientRect(); return { l: x.left, t: x.top, r: x.right, b: x.bottom, w: x.width, h: x.height }; };
  window.__r7Hit = (a, b) => { const ix = Math.min(a.r, b.r) - Math.max(a.l, b.l); const iy = Math.min(a.b, b.b) - Math.max(a.t, b.t); return ix > 0 && iy > 0 ? { area: ix * iy, ratio: (ix * iy) / Math.min(a.w * a.h, b.w * b.h), ix } : null; };
";

/// 悬浮层首帧已解出契约：`html[data-overlay-ready]` 只在首帧（`settings` 到手）之后由壳写（hm-ui `overlay/phase.rs` 根属性表，
/// 独立面板窗写 `off`）；帧解不出契约时页面停在空骨架，这个属性一直不在。
const OVL_FIRST_FRAME_JS: &str = "document.documentElement.hasAttribute('data-overlay-ready')";
const OVL_FIRST_FRAME_MS: u64 = 10_000;

/// 悬浮层页日志里判空页面 / 崩溃的标记：hm-ui `state.rs` 的「宿主帧不符合契约」（整帧拒收）、`fatal.rs` 的 fatal init
///（get-state 回包解不出）、`bridge.rs` 的 reply decode failed，以及 Rust panic / 未捕获异常（同 `wovl::crash_logs`）。
const OVL_BAD_LOG_MARKS: [&str; 6] = [
    "宿主帧不符合契约",
    "fatal init",
    "reply decode failed",
    "panicked",
    "Uncaught",
    "RuntimeError",
];

/// 页面日志里命中 [`OVL_BAD_LOG_MARKS`] 的行（去重、最多 5 条）。
fn frame_bad_logs(tab: &Tab) -> Value {
    let mut bad: Vec<String> = Vec::new();
    for line in tab.logs() {
        if OVL_BAD_LOG_MARKS.iter().any(|m| line.contains(m)) && !bad.contains(&line) {
            bad.push(line);
        }
    }
    bad.truncate(5);
    Value::Array(bad.into_iter().map(json::js).collect())
}

/// 防假绿判据：首帧没挂上、页面日志里有契约拒收 / fatal init / 崩溃、量取脚本抛错，都判该 case 失败。
fn frame_reasons(r: &Value) -> Vec<String> {
    let frame = r.prop("frame");
    let mut out = Vec::new();
    if !frame.prop("mounted").truthy() {
        out.push(format!(
            "悬浮层首帧没挂上（{OVL_FIRST_FRAME_MS} ms 内 html[data-overlay-ready] 未写，空页面）"
        ));
    }
    for line in frame.prop("bad").items() {
        out.push(format!("页面日志：{}", line.js_string()));
    }
    if let Some(err) = r.prop("measureError").as_str() {
        out.push(format!("量取脚本出错：{err}"));
    }
    out
}

/// 结论条文案的可见性与预览入口的位置（页面里执行）。
const READ_HERO_LEAD: &str = r"(() => {
    const hero = document.querySelector('.status-hero');
    const lead = document.getElementById('status-hero-lead');
    const ic = hero && hero.querySelector(':scope > .ic');
    const row = hero && hero.querySelector(':scope > .btn-row');
    if (!hero || !lead || !ic || !row)
      return { missing: { hero: !!hero, lead: !!lead, ic: !!ic, row: !!row } };
    const hr = hero.getBoundingClientRect();
    const lr = lead.getBoundingClientRect();
    const ir = ic.getBoundingClientRect();
    const rr = row.getBoundingClientRect();
    const cs = getComputedStyle(lead);
    const text = lead.textContent || '';
    const node = lead.firstChild && lead.firstChild.nodeType === 3 ? lead.firstChild : null;
    const inBox = (r) =>
      r.left >= lr.left - 1.5 &&
      r.right <= lr.right + 1.5 &&
      r.top >= lr.top - 2 &&
      r.bottom <= lr.bottom + 2;
    const rects = (start, end) => {
      const range = document.createRange();
      range.setStart(node, start);
      range.setEnd(node, end);
      return [...range.getClientRects()].filter((r) => r.width > 0);
    };
    const spanVisible = (start, len) => {
      if (!node || start < 0 || len <= 0) return false;
      const got = rects(start, Math.min(text.length, start + len));
      return got.length > 0 && got.every(inBox);
    };
    let chars = 0;
    let visibleChars = 0;
    if (node) {
      for (let i = 0; i < text.length; i += 1) {
        if (/\s/.test(text[i])) continue;
        chars += 1;
        if (spanVisible(i, 1)) visibleChars += 1;
      }
    }
    const errKvs = [...document.querySelectorAll('#tab-status .st-group .kv.err:not(.hidden)')];
    const reasons = errKvs
      .map((kv) => ((kv.querySelector('.v') || {}).textContent || '').trim())
      .filter(Boolean);
    const reason = reasons.find((r) => text.includes(r)) || null;
    const pill = document.querySelector('#health-pill .txt');
    const countPhrase = errKvs.length > 1 && pill ? (pill.textContent || '').trim() : '';
    const lineHeight = parseFloat(cs.lineHeight) || 20;
    const padTop = parseFloat(cs.paddingTop) || 0;
    const hcs = getComputedStyle(hero);
    return {
      kind: ['ok', 'warn', 'err'].find((k) => hero.classList.contains(k)) || '',
      clamp: cs.getPropertyValue('-webkit-line-clamp'),
      display: cs.display,
      overflowWrap: cs.overflowWrap,
      overflowY: cs.overflowY,
      rowRight: rr.right,
      heroInnerRight: hr.right - parseFloat(hcs.borderRightWidth) - parseFloat(hcs.paddingRight),
      text,
      clientWidth: lead.clientWidth,
      scrollWidth: lead.scrollWidth,
      clientHeight: lead.clientHeight,
      scrollHeight: lead.scrollHeight,
      visibleRatio: chars ? visibleChars / chars : 0,
      visibleLines: Math.round((lead.clientHeight - padTop) / lineHeight),
      errRows: errKvs.length,
      reason,
      reasonVisible: reason ? spanVisible(text.indexOf(reason), Math.min(16, reason.length)) : null,
      countPhrase,
      countVisible: countPhrase ? spanVisible(text.indexOf(countPhrase), countPhrase.length) : null,
      heroRight: hr.right,
      heroHeight: hr.height,
      leadRight: lr.right,
      leadWidth: lr.width,
      icTop: ir.top,
      leadTop: lr.top,
      buttonsWrapped: rr.top >= lr.bottom - 1,
      hidden: hero.classList.contains('hidden'),
      hasOverlayPreview: !!document.querySelector('#btn-preview'),
      hasSidebarOverlayCard: !!document.querySelector('#side-overlay'),
      hasOverlaySettingsQuick: [...document.querySelectorAll('#tab-status [data-i18n]')].some(el => el.dataset.i18n === 'home.overlaySettings'),
      diagnosticsInMenu: !!hero.querySelector('.hero-more .menu #btn-open-logs') &&
        !!hero.querySelector('.hero-more .menu #btn-export-diagnostics'),
    };
  })()";

/// 结论条超长原因（`e01` 另加的一例）：结论条文案换成一串无断点的长标识 + 长句，量两行截断、不横向撑开、按钮行仍折到下方贴右，量完还原。
const HERO_OVERLONG_JS: &str = r"(async () => {
    const hero = document.querySelector('.status-hero');
    const lead = document.getElementById('status-hero-lead');
    const row = hero && hero.querySelector(':scope > .btn-row');
    if (!hero || !lead || !row || hero.classList.contains('hidden')) return { missing: true };
    const keep = lead.textContent;
    lead.textContent = 'C:/HearthMate/Logs/' + 'corrupt1789819200000backup'.repeat(16) + ' — ' +
      '日志目录不可写，炉石日志无法读取，请检查权限后重试。'.repeat(8);
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const cs = getComputedStyle(lead);
    const hcs = getComputedStyle(hero);
    const hr = hero.getBoundingClientRect();
    const lr = lead.getBoundingClientRect();
    const rr = row.getBoundingClientRect();
    const out = {
      lines: Math.round((lead.clientHeight - (parseFloat(cs.paddingTop) || 0)) / (parseFloat(cs.lineHeight) || 20)),
      overflowY: cs.overflowY,
      clientHeight: lead.clientHeight,
      scrollHeight: lead.scrollHeight,
      clientWidth: lead.clientWidth,
      scrollWidth: lead.scrollWidth,
      leadRight: lr.right,
      heroInnerRight: hr.right - parseFloat(hcs.borderRightWidth) - parseFloat(hcs.paddingRight),
      buttonsWrapped: rr.top >= lr.bottom - 1,
      rowRight: rr.right,
    };
    lead.textContent = keep;
    return out;
  })()";

/// 超长原因用例的判定：恰两行且确有被截掉的行、宽度不被长标识撑开、按钮行在文案下方贴右。
fn judge_hero_overlong(m: &Value) -> Vec<String> {
    if m.prop("missing").truthy() {
        return vec!["结论条节点缺失或未显示".to_owned()];
    }
    let num = |k: &str| m.prop(k).as_num();
    let mut out = Vec::new();
    match (num("lines"), num("clientHeight"), num("scrollHeight")) {
        (Some(l), Some(ch), Some(sh))
            if (l - 2.0).abs() < 0.5
                && sh > ch + 10.0
                && m.prop("overflowY").as_str() == Some("hidden") => {}
        _ => out.push(format!(
            "超长原因应截成两行并裁掉其余行（实为 {} 行，overflow-y {}，scrollHeight {} / clientHeight {}）",
            m.prop("lines").to_compact(),
            m.prop("overflowY").to_compact(),
            m.prop("scrollHeight").to_compact(),
            m.prop("clientHeight").to_compact()
        )),
    }
    match (num("scrollWidth"), num("clientWidth"), num("leadRight"), num("heroInnerRight")) {
        (Some(sw), Some(cw), Some(lr), Some(ir)) if sw <= cw + 1.0 && lr <= ir + 1.0 => {}
        _ => out.push(format!(
            "无断点长标识把文案横向撑开：scrollWidth {} / clientWidth {}，右缘 {} / 卡片内容区右缘 {}",
            m.prop("scrollWidth").to_compact(),
            m.prop("clientWidth").to_compact(),
            m.prop("leadRight").to_compact(),
            m.prop("heroInnerRight").to_compact()
        )),
    }
    match (num("rowRight"), num("heroInnerRight")) {
        (Some(a), Some(b)) if m.prop("buttonsWrapped").truthy() && (a - b).abs() <= 1.5 => {}
        _ => out.push(format!(
            "超长原因下按钮行应折到文案下方并贴右：wrapped={} 右缘 {} / {}",
            m.prop("buttonsWrapped").to_compact(),
            m.prop("rowRight").to_compact(),
            m.prop("heroInnerRight").to_compact()
        )),
    }
    out
}

/// 一个结论条用例的判定
fn judge_hero(scenario: &str, m: &Value) -> (bool, Value) {
    if m.prop("missing").truthy() {
        return (false, Value::Array(vec![json::js("结论条节点缺失")]));
    }
    let mut reasons: Vec<String> = Vec::new();
    let full = m.prop("scrollWidth").num() <= m.prop("clientWidth").num()
        && m.prop("scrollHeight").num() <= m.prop("clientHeight").num();
    let kind = m.prop("kind").js_string();
    if m.prop("hasOverlayPreview").truthy() {
        reasons.push("首页页头仍残留 #btn-preview 预览按钮".to_owned());
    }
    if m.prop("hasSidebarOverlayCard").truthy() {
        reasons.push("侧栏仍有悬浮层小卡 #side-overlay".to_owned());
    }
    if m.prop("hasOverlaySettingsQuick").truthy() {
        reasons.push("首页快捷操作仍有悬浮层设置入口".to_owned());
    }
    if scenario == "status-ok" {
        if kind != "ok" {
            reasons.push(format!("健康态场景的结论条不是 ok（{kind}）——替身数据漂移"));
        }
        if !m.prop("hidden").truthy() {
            reasons.push("健康态不应显示结论条".to_owned());
        }
    } else {
        if m.prop("hidden").truthy() || !m.prop("diagnosticsInMenu").truthy() {
            reasons.push("修复态应显示结论条，并将日志 / 诊断放进更多".to_owned());
        }
        if kind != "err" {
            reasons.push(format!("多错误场景的结论条不是 err（{kind}）"));
        }
        if !matches!(m.prop("errRows").as_num().as_ref(), Some(n) if *n >= 2.0) {
            reasons.push(format!(
                "多错误场景只有 {} 条 err 行——替身数据漂移",
                m.prop("errRows").js_string()
            ));
        }
        if m.prop("clamp").as_str().map(str::trim) != Some("2")
            // 新版 Chromium 把 -webkit-box + 纵向 + line-clamp 的计算 display 报成 flow-root
            || !matches!(m.prop("display").as_str(), Some("-webkit-box" | "flow-root"))
            || m.prop("overflowWrap").as_str() != Some("anywhere")
            || m.prop("overflowY").as_str() != Some("hidden")
        {
            reasons.push(format!(
                "文案应两行截断（-webkit-box + line-clamp 2 + overflow hidden）且任意处可断：display={} clamp={} overflow-y={} overflow-wrap={}",
                m.prop("display").to_compact(),
                m.prop("clamp").to_compact(),
                m.prop("overflowY").to_compact(),
                m.prop("overflowWrap").to_compact()
            ));
        }
        if !m.prop("buttonsWrapped").truthy() {
            reasons.push("按钮行没有先折到文案下方".to_owned());
        }
        if !matches!(
            (m.prop("rowRight").as_num().as_ref(), m.prop("heroInnerRight").as_num().as_ref()),
            (Some(a), Some(b)) if (a - b).abs() <= 1.5
        ) {
            reasons.push(format!(
                "按钮行没贴卡片内容区右缘：{} vs {}",
                m.prop("rowRight").to_compact(),
                m.prop("heroInnerRight").to_compact()
            ));
        }
        if !full {
            if m.prop("visibleRatio").num() < 0.6 {
                reasons.push(format!(
                    "文案可见比例 {}% < 60%",
                    to_fixed(m.prop("visibleRatio").num() * 100.0, 0)
                ));
            }
            if !m.prop("reasonVisible").truthy() {
                reasons.push("复述的错误原因不在可见区域".to_owned());
            }
            if !m.prop("countVisible").truthy() {
                reasons.push(format!(
                    "错误计数「{}」不在可见区域",
                    m.prop("countPhrase").js_string()
                ));
            }
        }
    }
    if m.prop("visibleLines").num() > 2.0 {
        reasons.push(format!(
            "文案可见 {} 行（上限 2 行）",
            m.prop("visibleLines").js_string()
        ));
    }
    if m.prop("leadRight").num() > m.prop("heroRight").num() + 1.0 {
        reasons.push("文案越出卡片右缘".to_owned());
    }
    if (m.prop("icTop").num() - m.prop("leadTop").num()).abs() > 4.0 {
        reasons.push("图标与文案不在同一行（IR-H-02）".to_owned());
    }
    (
        reasons.is_empty(),
        Value::Array(reasons.into_iter().map(json::js).collect()),
    )
}

/* ───────────── 表头 sticky ───────────── */

/// 读当前滚动位置下表头 / 页头 / 行的几何
async fn read_sticky(tab: &Tab, table: &str) -> R<Value> {
    tab.eval(&format!(
        "((sel) => {{
    const content = document.getElementById('content');
    const tbl = document.querySelector(sel);
    const th = tbl && tbl.querySelector('thead th');
    const rows = tbl ? [...tbl.querySelectorAll('tbody tr')] : [];
    const head = document.querySelector('#tab-matches .page-head');
    if (!content || !tbl || !th || !rows.length || !head)
      return {{ missing: {{ table: !!tbl, th: !!th, rows: rows.length, head: !!head }} }};
    const t = th.getBoundingClientRect();
    const tb = tbl.getBoundingClientRect();
    const h = head.getBoundingClientRect();
    const firstRowTop = rows[0].getBoundingClientRect().top;
    const below = rows.map((r) => r.getBoundingClientRect().top).find((y) => y >= t.bottom - 1);
    const inView = t.top >= 0 && t.bottom <= window.innerHeight;
    const hit = inView
      ? document.elementFromPoint(t.left + Math.min(t.width / 2, 24), t.top + t.height / 2)
      : null;
    return {{
      scrollTop: content.scrollTop,
      headBottom: h.bottom,
      headPosition: getComputedStyle(head).position,
      thTop: t.top,
      thBottom: t.bottom,
      tableTop: tb.top,
      tableHeight: tb.height,
      firstRowTop,
      firstVisibleRowTop: below ?? null,
      thOnTop: !!hit && tbl.contains(hit) && !!hit.closest('thead'),
    }};
  }})({})",
        json::js(table).to_compact()
    ))
    .await
}

async fn scroll_content_to(tab: &Tab, y: f64) -> R<()> {
    tab.eval(&format!(
        "(() => {{ document.getElementById('content').scrollTop = {}; }})()",
        js_num(y)
    ))
    .await?;
    Ok(())
}

/// 把 #content 滚到「表顶 = 页头底 - offset」处；返回滚动后的实测
async fn scroll_table_under_head(
    tab: &Tab,
    table: &str,
    offset_of: impl Fn(&Value) -> f64,
) -> R<Value> {
    let before = read_sticky(tab, table).await?;
    if before.prop("missing").truthy() {
        return Ok(before);
    }
    let offset = offset_of(&before);
    let scroll_to = async |y: f64| -> R<Value> {
        scroll_content_to(tab, y).await?;
        tab.settle(200).await?;
        read_sticky(tab, table).await
    };
    let target_of = |m: &Value| {
        m.prop("scrollTop").num() + (m.prop("tableTop").num() - m.prop("headBottom").num()) + offset
    };
    let mut target = target_of(&before);
    let mut after = scroll_to(target).await?;
    if (after.prop("tableTop").num() - (after.prop("headBottom").num() - offset)).abs() > 1.0 {
        target = target_of(&after);
        after = scroll_to(target).await?;
    }
    let want = after.prop("headBottom").num() - offset;
    Ok(after.spread(jobj! { "wantTableTop" => want, "targetScrollTop" => target }))
}

/// JS `!(a < b)`（含 NaN 时为真）
fn not_lt(a: f64, b: f64) -> bool {
    a.partial_cmp(&b) != Some(std::cmp::Ordering::Less)
}

/// 一个滚动状态的量取 + 判定
async fn sticky_state(tab: &Tab, table: &str, state: &str) -> R<Value> {
    let m = match state {
        "top" => {
            tab.eval("(() => { document.getElementById('content').scrollTop = 0; })()")
                .await?;
            tab.settle(200).await?;
            read_sticky(tab, table).await?
        }
        "shallow" => scroll_table_under_head(tab, table, |_| 12.0).await?,
        _ => {
            scroll_table_under_head(tab, table, |b| {
                let th = b.prop("thBottom").num() - b.prop("thTop").num();
                // Math.max(40, Math.min(600, Math.floor(x)))：f64::clamp 同样让 NaN 原样传下去
                ((b.prop("tableHeight").num() - th) / 2.0)
                    .floor()
                    .clamp(40.0, 600.0)
            })
            .await?
        }
    };
    if m.prop("missing").truthy() {
        return Ok(jobj! { "state" => state, "pass" => false }.spread(m));
    }
    let mut reasons: Vec<String> = Vec::new();
    let n = |k: &str| m.prop(k).num();
    if n("thTop") < n("headBottom") - 1.0 {
        reasons.push("表头钻到页头底下（thTop < 页头底）".to_owned());
    }
    if state == "top" {
        if not_lt(n("thTop"), n("firstRowTop")) {
            reasons.push("表头压在首行上（thTop >= 首行.top）".to_owned());
        }
        if n("thBottom") > n("firstRowTop") + 2.0 {
            reasons.push("表头下缘盖住首行".to_owned());
        }
    } else {
        if !m.prop("wantTableTop").is_undef() && (n("tableTop") - n("wantTableTop")).abs() > 2.0 {
            reasons.push(format!(
                "滚动被夹住（表顶 {}，应为 {}）",
                to_fixed(n("tableTop"), 1),
                to_fixed(n("wantTableTop"), 1)
            ));
        }
        if (n("thTop") - n("headBottom")).abs() > 1.0 {
            reasons.push("没有吸在页头正下方（|thTop-页头底|>1）".to_owned());
        }
        if !m.prop("thOnTop").truthy() {
            reasons.push("表头中点被别的元素盖住".to_owned());
        }
        if state == "shallow" && not_lt(n("thTop"), n("firstRowTop")) {
            reasons.push("表头压在首行上".to_owned());
        }
        if state == "deep"
            && !(!m.prop("firstVisibleRowTop").is_null() && n("thTop") < n("firstVisibleRowTop"))
        {
            reasons.push("表头下方找不到完整可见的行".to_owned());
        }
    }
    Ok(jobj! {
        "state" => state,
        "pass" => reasons.is_empty(),
        "reasons" => Value::Array(reasons.into_iter().map(json::js).collect()),
    }
    .spread(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_checks_keep_their_order_then_a10_scenarios() {
        assert_eq!(CHECKS.len(), 96);
        assert_eq!(CHECKS[0].id, "OVERLAY-MAX-HEALTH");
        assert_eq!(CHECKS[1].id, "OVERLAY-PANEL-DRAG");
        assert_eq!(
            CHECKS[91..].iter().map(|c| c.id).collect::<Vec<_>>(),
            [
                "D63-HIGHLIGHT-SIDE",
                "D63-HIGHLIGHT-ZONES",
                "D63-HIGHLIGHT-EXACT-ID",
                "D63-HIGHLIGHT-COEXIST",
                "D63-HIGHLIGHT-LIFECYCLE"
            ]
        );
        let checks = &CHECKS[2..91];
        // 主窗 / 悬浮层几何 20 条在前，其后悬浮层 / 主窗接线 3 + 3 + 4 + 3 条（A10-W-01 ~ 13）、
        // W-09 补强 3 条（A10-W-14 ~ 16）；再后 boot.js / 主窗样式补锁 4 条（TSPORT-B-01 ~ 04）；
        // 切默认 WASM 悬浮层前补场景：ovl-pre-1 4 条（A10-W-17 ~ 20）、锁定角标 / 切语言 / 折叠 / 工具弹层 4 条
        // （`A10-W-21` ~ `A10-W-24`）、命中矩形 / panic 恢复 4 条（`A10-W-25` ~ `A10-W-28`）、台账 D2 探针
        // P-G27 / P-G25 2 条（A10-W-29 / 30）、「连接 Twitch」按应用 ID 显隐 1 条（A10-W-31）；
        // 审阅 2026-10-11 A04 ~ A06 竞态回归 3 条（AUDIT-A04 ~ 06）；wp17 真机疑点实测 2 条（都要设置页
        // 元数据：W-O6 的皮肤 VM 夹具由同一步导出）；RR-02～05 异步与无损回归 3 条；R25 异步详情 / 分页 / 回放重试及提示更新 4 条，导出焦点、皮肤预览对比度与四步首启引导各 1 条。
        // 其后是状态流两条路、竞技场舞台双击复位与副标题胶囊重删各 1 条；再后是悬浮层本地重建观察（`wovl_rebuild.rs`）与 boot.js
        // 共享向量对拍（`tsport_b.rs` 的 `tsp_b05`），最后是布局类源码锁迁来的场景（LAYOUT-*，设置页那条要设置页元数据）。
        assert_eq!(checks.len(), 89);
        assert_eq!(
            checks.iter().filter(|c| c.needs_settings_schema).count(),
            17
        );
        assert_eq!(checks[14].id, "IR2-E-12/32");
        assert!(checks[20..36].iter().all(|c| c.id.starts_with("A10-W-")));
        assert!(checks[36..40].iter().all(|c| c.id.starts_with("TSPORT-B-")));
        assert!(checks[40..55].iter().all(|c| c.id.starts_with("A10-W-")));
        assert_eq!(checks[52].id, "A10-W-29");
        assert_eq!(checks[53].id, "A10-W-30");
        assert_eq!(checks[54].id, "A10-W-31");
        let audit: Vec<&str> = checks[55..58].iter().map(|c| c.id).collect();
        assert_eq!(audit, ["AUDIT-A04", "AUDIT-A05", "AUDIT-A06"]);
        let wp17: Vec<&str> = checks[58..60].iter().map(|c| c.id).collect();
        assert_eq!(wp17, ["W-U3", "W-O6"]);
        let rr: Vec<&str> = checks[60..63].iter().map(|c| c.id).collect();
        assert_eq!(rr, ["RR-BUILDER", "RR-SKIN", "RR-RESTORE"]);
        assert_eq!(checks[63].id, "R25-CARD-PREVIEW-REMOVED");
        assert_eq!(checks[64].id, "R25-MATCH-PAGES");
        assert_eq!(checks[65].id, "R25-REPLAY-RETRY");
        assert_eq!(checks[66].id, "R25-TOOLTIP-UPDATES");
        assert_eq!(checks[67].id, "R25-EXPORT-FOCUS");
        assert_eq!(checks[68].id, "R25-OVERLAY-PREVIEW-REMOVED");
        assert_eq!(checks[69].id, "HOME-ONBOARDING");
        assert_eq!(checks[70].id, "R25-OVERLAY-COUNT-CONTRAST");
        assert_eq!(checks[71].id, "R25-OVERLAY-NAME-CONTRAST");
        assert_eq!(checks[72].id, "R25-OVERLAY-STATE-CONTRAST");
        assert_eq!(checks[73].id, "H-95-STREAM-TRANSPORT");
        assert_eq!(checks[74].id, "OVERLAY-ARENA-STAGE-RESET");
        assert_eq!(checks[75].id, "OVL-SUBCHIPS");
        assert_eq!(checks[76].id, "A10-W-32");
        assert_eq!(checks[77].id, "TSPORT-B-05");
        let layout: Vec<&str> = checks[78..89].iter().map(|c| c.id).collect();
        assert_eq!(
            layout,
            [
                "LAYOUT-STYLESHEETS",
                "LAYOUT-SETTINGS",
                "LAYOUT-PAGES",
                "LAYOUT-OVL-LOCK",
                "LAYOUT-OVL-PANEL",
                "LAYOUT-OVL-STAGE",
                "LAYOUT-OVL-SOLO",
                "LAYOUT-OVL-BG",
                "LAYOUT-OVL-TEXT",
                "LAYOUT-OVL-SKIN",
                "LAYOUT-OVL-ARENA",
            ]
        );
    }
}
