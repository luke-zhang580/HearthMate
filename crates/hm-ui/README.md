# hm-ui · 渲染层 WASM 重写（Leptos CSR）

HearthMate 渲染层 Rust→WASM 重写（用户已拍板档 3）：Leptos CSR + trunk + 手写 wasm-bindgen 桥（仍经
`window.__TAURI__`），依赖宿主共用的契约 crate `hm-contract`。批 0（r7-wasm0b）是骨架 + PoC 实测；**批 1**
（WASM-BRIEF-w1；各批 `WASM-BRIEF-*` 规约都不入库）起是正式实现：主窗壳 M-00 + 反馈 M-09 + 公共卡牌部件 + 卡组页 M-03 / 竞技场页 M-07 /
分享图 M-10；**批 2**（r9）已完成状态页 M-01 / 首启 M-02 / 卡组库 M-04 / 组卡器 M-05 / 战绩页 M-06。批 1–2 均不切发布；**批 3**（r12）已合入设置页 / 皮肤单源 / 主窗投影；**r13 起主窗、r15 起悬浮层与独立面板都由本 crate 出货**，TS 主窗与 TS 悬浮层已在 r15 删除。

**已接入构建、发布与 CI**（r13 w3-switch；现行的装配、CSP、回退与 CI 见 [docs/rust/02-装配现状与出包.md](../../docs/rust/02-装配现状与出包.md) §7 / §8）：`tauri.conf.json`
主窗 url 是 `index.html`，`beforeBuildCommand` / `beforeDevCommand` 是 `cargo xtask build-ui [--dev]`（调 trunk）→ `cargo xtask stage-tauri` →
`cargo xtask verify-bundle`，stage 把主窗包与悬浮层包装进 `dist/tauri` 根；6 个 CI 作业装 wasm32 + trunk 0.21.14 并先出本 crate 的产物，`rust.yml` 的 `package` 出包作业
（r15b 从 windows 测试作业拆出，`1c323b1e`）另跑两包体积门禁。r13 时「主窗 url 改回 `renderer/index.html` 即回退」（R13-X1）随 r15 删 TS 主窗取消，没有运行期回退。本 crate 仍被根
`Cargo.toml` 的 `exclude` 排除，是自带 `[workspace]` 的独立工作区：根 `Cargo.lock` 与 `cargo test --workspace` 不含它（理由见
`Cargo.toml` 头注释）。

## 结构

入口按「主窗 main + 悬浮层 overlay」组织，**两个 wasm 包**（w-size 报告 §3.5 / §10.5：悬浮层窗最多
5 个 webview 各实例化一次，只该载自己的代码；报告不入库，拆包提交 `602e967c`）：

| 包       | bin（Cargo `[[bin]]`）                        | 页面           | 内容                                                                              |
| -------- | --------------------------------------------- | -------------- | --------------------------------------------------------------------------------- |
| 主窗包   | `hm-ui`（`src/main.rs`）                      | `index.html`   | `run_main_window`：主窗壳与全部页签                                               |
| 悬浮层包 | `hm-ui-overlay`（`src/bin/hm-ui-overlay.rs`） | `overlay.html` | `run_overlay_window`：悬浮层与独立面板窗；`?page=status` 时是状态页 PoC（打点页） |

全部模块在库（`src/lib.rs`，模块都是私有 `mod`）里，两个 bin 各调一个入口函数；悬浮层包的调用图里没有主窗页面，
链接期剥掉。选包在 `boot.js`：`overlay.html` 直接载悬浮层包；`index.html` 若带 `?page=overlay|status`，或 Tauri
窗口 label 不是 `main`（规则同 `src/boot.rs` 的 `Params::parse`：`?page=` 优先，其次 label），改载悬浮层包，
其余载主窗包——所以旧的 `index.html?page=overlay` / `?page=status` 入口照旧可用（同一文档、DOM 不变）。
包内再由 `boot::Entry::page` 收口：主窗包只挂主窗，悬浮层包挂悬浮层或状态页 PoC。悬浮层包内再按 `?panel=deck|opp|bg|arena`
（`src/overlay/route.rs`，不进 `boot::Params`）分全屏悬浮层与 4 扇独立面板窗——同一份 DOM，独立窗只显示自己那一块。

| 路径                                       | 归属         | 内容                                                                                                                                 |
| ------------------------------------------ | ------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| `Cargo.toml`                               | w1-shell     | 独立工作区；`leptos = "=0.8.20"`（csr）、wasm-bindgen `=0.2.128` / js-sys / web-sys `=0.3.105`、serde、`hm-contract`                 |
| `Trunk.toml` / `index.html` / `boot.js`    | w1-shell     | trunk 配置与主窗页：CSP（加 `'wasm-unsafe-eval'`）、两条 rel="rust"（两个包）、外链引导脚本（选包）、拷样式表 / 图标 / 字典 / 样例帧 |
| `overlay.html`                             | w-size-apply | 悬浮层页（静态，由 `index.html` 的 copy-file 拷进 dist）：固定指向悬浮层包                                                           |
| `src/lib.rs`                               | w1-shell     | 声明全部模块；两个入口函数 `run_main_window` / `run_overlay_window`（panic hook → URL 参数 → 文档准备 → 挂根组件）                   |
| `src/main.rs` / `src/bin/hm-ui-overlay.rs` | w-size-apply | 两个 bin：各一行，调上面的入口函数                                                                                                   |
| `src/boot.rs`                              | w1-shell     | URL 参数（`Page::{Main, Overlay, Status}`、包内收口 `Entry`）、`<html>` 属性、按页插样式表、注入 `icons.svg`、就绪闸门               |
| `src/app/`                                 | w1-shell     | M-00 主窗壳：`AppCtx` / `Tab` / `use_app()`、侧栏导航、横幅栈、页签路由、`#hm-tip` tooltip 与下拉菜单委托                            |
| `src/tip_observer.rs`                      | 两窗共用     | 当前提示锚点的属性观察与原生标题暂存；语言 / 数据变化和同任务移开时保留当前文案，各窗口负责渲染与定位                                |
| `src/state.rs`                             | w1-shell     | 三流合帧器 `FrameMerger`（复刻 TS `createStateBridge`）→ `AppCtx.state`                                                              |
| `src/bridge.rs`                            | w1-shell     | 类型化命令 `cmd<Req, Resp>`、`subscribe_frames`、单播事件、Promise → Future、同源 fetch、localStorage                                |
| `src/i18n.rs`                              | w1-shell     | 字典信号 `Tr`：`t` / `get` / `fmt` / `fmt_plural` / `enum_or_empty` / `now`（zh / en 两档手写复数）                                  |
| `src/skin.rs`                              | w1-shell     | 皮肤注入：宿主 `SkinFrameVM` 挑一套写 token / 宿主属性 / 缓存（主窗 `install`，悬浮层 `install_with` + `overlay_vm`）                |
| `src/feedback/`                            | w1-shell     | M-09：`toast` / `toast_with_action` / `confirm(ConfirmSpec)` 与 `#toast-host` / `#hm-modal` / `#hm-info` 宿主                        |
| `src/components/`                          | w1-cards     | 主窗卡牌行 `CardRow`、悬浮层 `OverlayCardRow` + O-07b 卡牌大图 `CardZoomHost` / `show_card_zoom` / `hide_card_zoom`                  |
| `src/pages/`                               | w1-pages     | M-01 首页、M-02 首启、M-03 卡组页、M-04 卡组库、M-05 组卡器、M-06 战绩页、M-07 竞技场页、M-08 设置页、M-10 分享图                    |
| `src/overlay/`                             | w4-shell 等  | 悬浮层（批 4 / 5）：壳 `mod` / `frame` / `ctx` / `phase` / `route` / `host` / `hotkey` / `chime` / `replay`，面板分包                |
| `src/status.rs`                            | PoC          | 悬浮层包：状态页结论条（`?page=status`，帧耗时打点页）                                                                               |
| `src/perf.rs`                              | PoC          | 帧驱动与打点，结果写 `#hm-perf` 隐藏节点（状态页 PoC 与悬浮层回放 `overlay/replay.rs` 共用）                                         |
| `fixtures/*`                               | PoC / w4-d2  | 状态页样例帧 `status-frame.json`；悬浮层回放帧 `overlay-replay.ndjson`（w4-d2 产出，一行一帧；没有时用样例快照两帧交替）             |
| `tools/measure.mjs`                        | PoC          | 已删（r15 去 npm），由 `crates/hm-browser` 的 `hm-browser measure` 接替                                                              |

出货包无宿主时显示初始化失败横幅（`fatal.init`）；预览请用 `cargo xtask build-ui --measure` 或 hm-browser 的替身宿主。
测量包（feature `replay`）无宿主时读的样例整帧是 `crates/hm-core/tests/fixtures/appstate.sample.json`（契约往返测试那份），
由 `index.html` 拷到 `dist/samples/`，不另存副本。

手写 JS 的检查面（r15 去 npm 后）：本包的 `boot.js`，以及 `crates/hm-browser/assets/` 下的宿主替身和回归探针，
由 hm-browser 在 Chromium 中执行（`.github/workflows/cascade-smoke-rs.yml`；这些路径均在触发面里）。目前没有 ESLint 门禁。
`tauri-mock.js` 经 `include_str!` 作为 init script 注入主窗与 WASM 悬浮层场景（`smoke/mod.rs` 的 `MOCK_JS`、
`smoke/wovl.rs`），语法错误时宿主替身 `window.__TAURI__` 不存在，依赖它回包的场景都会红；`boot.js` 是两页唯一的引导脚本
（`index.html` 经 trunk `pattern_script`、`overlay.html` 直接引用），语法错误时 wasm 挂不上、全部页面场景红，另有
TSPORT-B-01～03（`smoke/tsport_b.rs`）直接跑产物里的 `boot.js` 逐条断言预写皮肤、致命横幅、日志 / 诊断按钮。
`async-*.js`、`tooltip-updates.js`、`export-focus.js` 与 `overlay-count-contrast.js` 由各自 Rust 场景载入，针对真实 WASM 验证异步结果、提示更新等行为；提示场景使用合成 DOM 指针事件和程序化聚焦，不作为物理输入可达性的证据。
冒烟覆盖实际执行到的语法和行为；未执行的分支、未用变量等仍需审阅，语法检查也不能代替完整场景运行。

渲染迁移已经结束，维护时不再要求与归档 TS 逐行对应。组件、状态与异步操作按 Rust / Leptos 边界组织，行为由共享契约与回归场景验证；历史 TS 文件名仅用于追溯来源。

`src/renderer/styles/*.css` 由 trunk 复制到 `dist/styles/`。两窗文本统一使用 `--hm-fs-11/12/13/14/16/20/24` 字号阶梯，英文最小 11px、中文最小 12px。悬浮层与舞台仍保留用户倍率；几何尺寸和行高独立于文本字号。

### 批 1 模块约定（WASM-BRIEF-w1 §2）

- 页面用 `crate::app::use_app()` 取 `AppCtx { state, tr, tab }`：`state` 是合帧后的整帧
  `Option<Arc<crate::app::MainState>>`——`AppState` 的主窗投影（r12：只含主窗读的 14 个顶层字段，字段名与 `AppState`
  相同；r14 起 `hs` / `opp` / `game` / `cards_db` 四个子树是二级投影精简结构 `MainHs` / `MainOpp` / `MainGame` / `MainCardsDb`，之后 `settings` / `deck` / `cloud` 也换成 `MainSettings` / `MainDeck` / `MainCloud`（`937c62ff`），`status` 换成 `MainStatus`（其中 `health` 是 `MainHealth`，`0d595cdf`）；这 8 个字段的类型不再与 `AppState` 相同，其余 6 个字段类型相同；清单与读点见 `src/app/frame.rs` 与 `src/app/frame/slim.rs`；页面要读投影里没有的字段时先在那里加），不含 `i18n`——取词一律走
  `tr`；`crate::app::activate(ctx, tab)` 切页并保留滚动位置，切到当前模式下不可见的竞技场 / 卡组库等于「点名」，壳会就地露出（同 TS `activateTab`）。
- 页面组件的根节点是 `<section id="tab-<key>" class="tab">`（与原 TS 主窗 `src/renderer/index.html` 相同，该文件已在 r15 删除）；壳只挂当前页，并在它
  上屏后按 id 给 `.tab` 补 `.active`，页面自己写 `class:active` 也不冲突。
- 取数据：只读 `AppCtx.state` 与 `bridge::cmd::<Req, Resp>("<通道名>", &req)` 的类型化回包，不在前端重算宿主已有的口径。
- 反馈：`feedback::toast(kind, text)`、`feedback::toast_with_action(kind, text, label, on_action, duration_ms)`、
  `feedback::confirm(ConfirmSpec { title, body, confirm_label, danger }).await`。
- 事件回调 / 异步任务里取词用 `tr.now().text(..)`（不订阅）；视图里用 `tr.t("…")` / `tr.get(..)`。

## 批 1 主窗覆盖范围

- **壳**（`?page=main`）：侧栏 logo / 6 个导航（普通 / 专家显隐、竞技场有上下文才出现、卡组库被点名即露出）/ 版本号 /
  更新红点 / 语言快捷切换；横幅栈（致命：`get-state` 失败；剪贴板卡组 → `import-deck`；更新横幅 → 写 `lastSeenVersion`）；
  深链（`focus-main`）、悬浮层提示转 toast（`overlay-notify`，锁定条带「解锁」）、托盘提示；`<html lang>` 与标题。
- **页签**：卡组页 / 竞技场页路由到 `pages`；状态 / 卡组库（含组卡器）/ 战绩页批 1 时为占位、已在批 2（r9）落地，设置页已在批 3（r12）落地，见下节。
- **反馈**：toast（六态：ok / info / warn / err / sample / unknown，r10 补齐；停留时长、hover 暂停、叠放保护）、确认框、说明框（r10 `show_info`）；`#hm-tip` 自绘 tooltip；下拉菜单收起。
- **批 1 时暂缺、之后已补**：侧栏健康胶囊 / 就绪进度、关于对话框、恢复通知 toast（r9 w2-ui-status 落地）；皮肤引擎本体已下沉宿主
  （r10 `hm-contract::skin` / `SkinFrameVM`），hm-ui 已在 r12 接上（`src/skin.rs` 直接应用宿主 `SkinFrameVM`，前端不再派生）。

## 批 3 设置页与主窗投影（r12）

- **设置页**（`src/pages/settings/`，`#tab-settings`）：7 组 / 导航 / 普通专家显隐；**80 行由宿主 `get-settings-ui-schema` 驱动的通用行**（`rows.rs`，行 / 控件 / 依赖灰显 / 普通模式排布全来自宿主元数据，前端不另存清单）；`set-setting` 每键保存点 + `skinIssues`；动作行（`actions.rs`：恢复上一个、恢复默认、布局复位等）。三个子组件：
  - `CountersSection`（`counters.rs`）：`counter_table` 五小节 / 三态格 / 待确认层 `counter_pending`；
  - `HotkeyRow`（`hotkey.rs`）：`capture_keydown` / `hotkey_clash` / 注册失败提示；
  - `SkinEditor(children)`（`skin.rs` / `skin/`）：画廊 / 简单层即时预览 / 高级层校验导入导出 / 用户预设（命名走页内取名框 `feedback::prompt`，r13 w3-feedback-prompt；`window.prompt` 只在缺 `#hm-modal` 宿主节点时作退路）。
- **主窗投影 `MainState`**（`src/app/frame.rs`）：主窗整帧解码只保留 14 个顶层字段——`seq` / `arena_revision` / `matches_revision` / `lang` / `settings` / `hs` / `cards_db` / `deck` / `opp` / `game` / `session` / `cloud` / `status` / `skin`；悬浮层 / 对局态的 18 个子树不解码（主窗包 gz 1 013 628 → 919 230 B）。页面要读投影外的字段时先在 `frame.rs` 加。
- **两包体积门禁口径**（R12-X1 起进仓库）：上限、量法、步长 / 余量 / 预警比例、上次实测与每次改上限的理由都在 [`size-budget.json`](size-budget.json)（唯一来源，当前值以文件为准），校验 `cargo xtask ui-size`（JS 版 `check-ui-size.mjs` 已随 r15 去 npm 删除；CI 在 rust.yml 的 `package` 作业（tauri build + installer smoke (windows)）、release 档构建之后跑）：量法 GNU `gzip -9 -n` 的输出字节数；断言各包的 wasm 与伴随文件（主窗胶水 JS、`overlay.html`、悬浮层胶水 JS）各恰好一个；超上限红、余量（上限 − 实测）不足 warnRatio × 该包 margin 时预警（当前 0.5：主窗 < 5 000 B、悬浮层 < 2 500 B）、比登记的上次实测涨超步长预警；实测比上限低超过步长时 `--update` 自动下调，上调只能手改预算文件并在 `history` 追加 reason + approvedBy（`--base <提交>` 核 history 只许追加）。产物须经 `cargo xtask build-ui` 构建（release 档带 `--remap-path-prefix`，消掉随 worktree / 机器浮动的构建路径）；直调 trunk 的产物里留有构建机绝对路径，会被判「体积含路径噪声，不作数」。
- **`--base` 守卫（R13-X7）**：`--base <上一放行头>` 比较时除各包 `last`、`history` 追加与随 history 改动的 `max` 外**一字不许改**（`step` / `margin` / `roundTo` / `warnRatio` / 正则 / `companions` / `method` / 说明文字 / 新增包都算），逐处报改动路径；确需改规则在顶层 `ruleChanges` 追加 `{ date, path, reason, approvedBy }`（只许追加；path 写改动处或其上级）。基线提交里没有预算文件时明说「跳过 --base 比较」并记一条预警。静态校验 `max − last.gz > step` 记预警「应 --update 下调」。CI（rust.yml 的 `package` 作业，r15b 起从 windows 测试作业拆出）的上一放行头：推 `feat/rust-rewrite` 取推送前的分支头，其余取与 `origin/feat/rust-rewrite` 的 merge-base。**噪声**：同源、同映射的 release 构建主窗包 gz 仍浮动约 ±0.7 KB（r13 验收三份 1 114 846 / 1 115 444 / 1 114 771 B），远小于 margin / step；几百字节的涨落不能当作代码变化的证据。

## 批 4 / 5 悬浮层（r14，WASM-BRIEF-w4）

r14 不切发布（出货 TS 悬浮层，hm-ui 悬浮层页由隐藏设置键 `overlayEngine = "wasm"` 试用）；**r15 已切换**（U1 一步到位）：
试用开关与 TS 悬浮层（`src/renderer/overlay.html` + `overlay.entry.ts` 闭包）一并删除，悬浮层与 4 扇独立面板恒载本包的
`overlay.html`（宿主 `windows.rs` 的 `OVERLAY_PAGE`），`cargo xtask build-ui` / `stage-tauri` / `verify-production-build` 恒构建、装配、核对本包产物。

- **入口**：`overlay::page(params, ready)`（签名同 PoC，`lib.rs` 不改）。PoC 的 `DeckStore` / 宽松镜像类型 / 合成帧与
  它的 JSON 夹具已删。模块与归属表见 `src/overlay/mod.rs` 头注释。
- **整帧**：悬浮层投影 `overlay::frame::OverlayState`（`AppState` 32 个顶层键里的 25 个；`counters` / `metaStats` / `cardsDb` 是瘦身结构，`settings` / `hs` / `game` / `opp` / `deck` / `bg` 走 `overlay/frame/slim.rs` 的二级投影）。
  合帧器只拷 `OVERLAY_FRAME_KEYS`（`state::Frame::KEYS`）；受众不声明，宿主按窗口 label 给全量。
- **上下文**：`overlay::ctx::use_overlay()` → `OverlayCtx { state, tr, solo, frame, ui }`。面板读 `ctx.frame.<子树>`（`Memo`，
  子树内容不变不通知），渲染层状态在 `ctx.ui`（折叠表 / 热键收起 / Alt 窥视 / 工具弹层 / 指针操作 / 淡入）。面板根
  class 一律 `panel_root_class(PanelName::…, extra)`，折叠区块头一律 `FoldHead`，卡牌行一律 `OverlayCardRow` + `overlay_row_style()`（竞技场候选行、HUD 行、对手手牌行与它共用骨架 `row_shell`）。
  根上另 `provide_context(tr)` 给两窗通用的 `components::use_tr()`。
- **根属性只有壳写**（`phase.rs`）：`html[lang|data-locked|data-calib|data-halo|data-peek]`、`--overlay-scale` /
  `--overlay-user-scale` / `--overlay-font-scale`、`body[data-phase]`、`body.solo-panel`。阶段与显隐的结论读宿主 `OverlayVM`，
  前端只留帧间记账（每局每个折叠键只自动展开一次、热键收起本局有效、淡入）。
- **命令与事件**：`overlay::host`（`set-setting` 白名单与宿主 `settings.rs` 对拍、`overlay-set-ignore` 同内容不重发、
  `overlay-hotkey` / `overlay-peek` 只收本窗口的）。

### `overlay/**` 模块树（WASM-BRIEF-w4 §1.2，压缩）

| 路径                                                            | 内容                                                                                       |
| --------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `mod` / `frame` / `ctx` / `phase` / `route` / `host`            | 壳：根视图与帧接线、`OverlayState` 投影、`OverlayCtx`、阶段显隐、`?panel=` 路由、命令薄壳  |
| `hotkey` / `chime` / `replay`                                   | 热键分派、回合提示音、`?frames=N` 回放驱动                                                 |
| `layout` / `drag` / `hit` / `geometry`                          | 落位 / 缩放 / 自动高、拖拽 / 拉伸 / 待回显、穿透与命中矩形上报 / Alt 窥视、几何纯函数      |
| `tools` / `tools_pop` / `legend` / `calib` / `streamer` / `tip` | 工具条与弹层、图例、校准层、主播遮罩、`#hm-tip` 自绘 tooltip 委托                          |
| `deck/` · `opp/` · `hud/`                                       | 卡组面板（含等待卡 / 回合行 / 告警行 / 底栏）、对手面板、两面板共用 HUD 区块与贴屏奥秘候选 |
| `sub_chips`                                                     | 三块面板（卡组 / 对手 / 战棋）头部的副标题胶囊；放不下时按保留优先级摘掉                   |
| `badges` · `stage/`                                             | 计数徽章；留牌舞台与对手手牌标记层                                                         |
| `zoom`（连同 `components/card_zoom`、`card_row`）               | 悬浮层卡牌大图宿主、协同高亮、内存读卡悬停（`components/**` 去掉对主窗 `AppCtx` 的硬依赖） |
| `bg/` · `arena/`                                                | 战棋面板（全屏 + 独立窗）；竞技场三选一舞台与独立竞技场窗列表                              |

### 体积预算

两个包的上限以 `crates/hm-ui/size-budget.json` 为准（GNU `gzip -9 -n` 的字节数；现为主窗 1 023 000 B、悬浮层 709 000 B），`cargo xtask ui-size` 与 CI 共读这一份。上限只许经该文件的 `history` 改动：实测比上限低出一档时棘轮下调；上调须写理由与批准人，主窗 2026-10-11 经用户一次性上调到 1 023 000 B、下不为例，此后超限须先削减（[ROADMAP](../../docs/ROADMAP.md) §4 D9、D11 第 ③ 项）。超限时先看 twiggy top，不得靠砍功能。悬浮层从 r11 拆包时的 150 000 B、r14 按实测上调到 760 000 B，再棘轮降到现值的经过，逐条见 `history`；实测以最近一次 `cargo xtask ui-size` 为准。安装包体积另见 `scripts/installer-size-baseline.json`（`cargo xtask installer-size`）。

## PoC 覆盖范围（批 0，保留作打点页）

- **主窗状态页结论条**（`?page=status`）：侧栏 / 内容区外壳、页头、`.status-hero` 的档位类 / 图标 / 文案
  （口径同原 TS 主窗 `src/renderer/src/app.ts` 的 `renderStatusHero`，该文件已在 r15 删除）、常驻三颗按钮 + 「更多」菜单三项。
- 悬浮层卡组面板 PoC 已由批 4 正式实现取代（见上节）。

## URL 参数

| 参数       | 取值                          | 缺省                      | 说明                                                                                                                                                                    |
| ---------- | ----------------------------- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `page`     | `main` / `overlay` / `status` | 按窗口 label，无则 `main` | 根页面（Tauri 窗口 `main` → 主窗，其余窗口 → 悬浮层）；`index.html` 上选 `overlay` / `status` 时 `boot.js` 改载悬浮层包，`overlay.html` 只认 `status`（其余都是悬浮层） |
| `mode`     | `fine` / `json` / `rebuild`   | `fine`                    | 帧更新方式：细粒度信号 / 每帧先 `serde_json::from_str` 整帧 / 每帧整表重建（对照原 TS 渲染层的做法）                                                                    |
| `frames`   | 整数                          | 无宿主 600，有宿主 0      | 计入统计的帧数；`0` = 不开帧驱动（静态页，截图对拍用）                                                                                                                  |
| `panel`    | `deck`/`opp`/`bg`/`arena`     | 全屏悬浮层                | 悬浮层包：独立面板窗（宿主开窗时带上，白名单外按全屏层）；`frames` > 0 时悬浮层的帧驱动是回放（`src/overlay/replay.rs`）                                                |
| `warmup`   | 整数                          | 30                        | 预热帧（不计入）                                                                                                                                                        |
| `interval` | 毫秒                          | 16                        | 帧间隔                                                                                                                                                                  |
| `lang`     | `zh-CN` / `en-US`             | `zh-CN`                   | 无宿主时读哪份字典（测量包的样例整帧也按它改 `lang`；出货包无宿主时显示初始化失败横幅）                                                                                 |
| `base`     | `light`                       | 深色                      | 浅色基底（`html[data-base=light]`）                                                                                                                                     |
| `art`      | `cdn`                         | 不加载                    | 卡牌行背景走 HearthstoneJSON 小图（需联网）                                                                                                                             |

`page=status` 与 `mode` / `frames` / `warmup` / `interval` 只在测量包里起作用（cargo feature `replay`，见「测量包（W10）」）。

帧耗时口径（`src/perf.rs`）：t0 → 写信号 → `MessageChannel` 投递；消息回调开头 t1（Leptos 渲染副作用在微任务里，
回调时本帧 DOM 已写完）→ **apply = t1 − t0**；随后读一次 `body.offsetHeight` 强制样式 / 布局，**layout = t2 − t1**
（单列）。结果写进 `<div id="hm-perf" hidden>`：`data-state` = `off / waiting / warmup / running / done`，`data-avg-ms /
data-p50-ms / data-p95-ms / data-max-ms / data-layout-avg-ms / data-layout-max-ms`，textContent 是完整 JSON；同一份打到
console（`[hm-ui perf] {...}`）。

## 实测步骤（测试代理执行；实现代理不编译）

共享开发机上，所有编译 / 安装 / 浏览器任务经全机锁脚本（路径放环境变量 `HM_HEAVY`，下文命令里写作 `$HM_HEAVY`；全机串行、`CARGO_BUILD_JOBS` 按时段
2 / 4、cgroup 内存上限 9.5 GB）。下面的内存 / 时长是按依赖规模估的，首次实测后请回填。

### 1. 工具链（一次性）

```bash
# wasm32 目标：只下载 rust-std（约 20–30 MB），不编译，内存可忽略。仓库钉 1.98.1（rust-toolchain.toml）
rustup target add wasm32-unknown-unknown --toolchain 1.98.1

# trunk：源码编译约 350 个 crate（tokio / axum / reqwest / rustls 等）。
# 估计：jobs=2 时峰值 RSS 1.5–2.5 GB、8–15 分钟；中间产物约 1.5 GB，放大盘（<大盘> 指有空间的数据盘目录），装完可删。
$HM_HEAVY cargo install --locked trunk --version 0.21.14 \
  --target-dir <大盘>/trunk-install-target
#（不想编译：GitHub releases 的 trunk-x86_64-unknown-linux-gnu.tar.gz 解压到 ~/.cargo/bin，不占 CPU）
```

`wasm-bindgen-cli` 与 `wasm-opt` 不必手装：首次 `trunk build` 时 trunk 按 hm-ui 的 `Cargo.lock`（wasm-bindgen
0.2.128）与 `Trunk.toml`（binaryen `version_123`）从 GitHub 下载预编译件到 `~/.cache/trunk`。离线或下载失败时：
`$HM_HEAVY cargo install --locked wasm-bindgen-cli --version 0.2.128`（约 1 GB 峰值），binaryen 用发行包；PATH 上有同版
工具时 trunk 直接用。

### 2. 构建

```bash
cd <worktree>/crates/hm-ui
# 独立目标目录：与根工作区产物（<大盘>/hm-target）隔离，删起来也方便
CARGO_TARGET_DIR=<大盘>/hm-ui-target $HM_HEAVY trunk build --release
```

一条命令出两个包：trunk 按 `index.html` 的两条 `rel="rust"` 链接各跑一遍 `cargo build --release --bin <名>` →
wasm-bindgen（`--target=web`）→ wasm-opt（参数相同）。两次 cargo 共用一份依赖与库的编译产物（cargo 的目录锁让两次
链接先后进行，峰值内存不叠加），各自做一次 fat LTO 链接（悬浮层包只链入它用到的代码，比主窗包快得多）。
产物（`dist/`）：

| 文件                                                                              | 包                         | 文件名                                                      |
| --------------------------------------------------------------------------------- | -------------------------- | ----------------------------------------------------------- |
| `index.html`                                                                      | 主窗页（trunk 改写、压缩） | 固定                                                        |
| `hm-ui-<hash>_bg.wasm` / `hm-ui-<hash>.js`                                        | 主窗包                     | `<hash>` 至多 16 位十六进制；glob `hm-ui-[0-9a-f]*_bg.wasm` |
| `overlay.html`                                                                    | 悬浮层页（原样拷贝）       | 固定                                                        |
| `hm-ui-overlay_bg.wasm` / `hm-ui-overlay.js`                                      | 悬浮层包                   | 固定（trunk 对 `data-type="worker"` 的链接不加 hash）       |
| `boot.js`、`styles/`、`assets/`、`icons.svg`、`locales/`、`fixtures/`、`samples/` | 两页共用                   | 固定                                                        |

注意 `dist/hm-ui-*_bg.wasm` 会同时匹配两个包；量主窗包用 `hm-ui-[0-9a-f]*_bg.wasm`。

#### 测量包（W10）

回放驱动（`src/overlay/replay.rs`，`?frames=N`）、状态页 PoC（`src/status.rs`，`?page=status`）与帧耗时打点
（`src/perf.rs`，`#hm-perf`）在 cargo feature `replay` 后面，缺省不开：出货包（上面的命令、
`cargo xtask build-ui`）不带它们，`?frames=` / `?mode=` / `?warmup=` / `?interval=` 不起作用，`?page=status` 按悬浮层挂。
原生单测（`cfg(test)`）照旧编译并跑它们的用例。`hm-browser measure`（替代已删的 `tools/measure.mjs`）量帧耗时要用测量包：

```bash
cd <worktree>
HM_UI_TARGET_DIR=<大盘>/hm-ui-target $HM_HEAVY cargo xtask build-ui --measure
# 直调 trunk 则是 trunk build --release --features replay
```

测量包同样落 `dist/`，体积不作数：多出回放 / 状态页 / 打点，只供 `hm-browser measure` 量帧耗时，不拿来对体积预算。
`cargo xtask ui-size` 与 `stage-tauri` 都不识别测量包（没有机器判定），门禁过与不过取决于当时的上限，都不说明出货包大小；
量体积、`stage-tauri` 出货前不带 `--measure` 重建一次。

- `crates/hm-ui/Cargo.lock` 已提交（批 0 首次实测生成；批 1 加 `hm-contract` path 依赖后 cargo 重写出的
  `hm-contract` 一项已在 `6750c126` 提交）。CI 里 `build-ui` 自动带 `--locked`，改依赖后要连锁文件一起提交。
  `hm-contract` 用 `*.workspace = true` 继承写法，cargo 按它所在的根工作区解析继承，hm-ui 仍是独立工作区。
- 估计：依赖约 150 个 crate；`view!` 宏展开的 hm-ui 本体 + `lto = true`、`codegen-units = 1` 的最终链接是峰值，
  预计单 rustc 2–3 GB（远低于 9.5 GB 上限）、首次 5–12 分钟；之后改 hm-ui 源码约 1–3 分钟（release 有 LTO）。
- 调试可用 `trunk build`（debug 档，不跑 wasm-opt，体积大很多，不用于量体积）。
- 若 wasm-opt 报特性校验错误（rustc 新版默认开了更多 wasm 特性），在 `index.html` 的 `data-wasm-opt-params` 里补
  相应 `--enable-*`（或临时换成 `--all-features` 对照）。
- 静态检查（批 1 验收项）：`CARGO_TARGET_DIR=<大盘>/hm-ui-target $HM_HEAVY cargo clippy --manifest-path crates/hm-ui/Cargo.toml --target wasm32-unknown-unknown --all-targets -- -D warnings`
  （库 + 两个 bin + 单测一起查）。
- 纯函数单测（原生，不需要浏览器）：`CARGO_TARGET_DIR=<大盘>/hm-ui-target $HM_HEAVY cargo test --manifest-path crates/hm-ui/Cargo.toml`
  （单测都在库里；合帧器、路由、导航可见性、i18n 复数、皮肤 token 清洗、toast 叠放、tooltip 落位等；只测不碰 DOM 的函数）。
- 格式：hm-ui 不在根工作区，根目录的 `cargo fmt --all` 管不到它，在 `crates/hm-ui` 里单独 `cargo fmt`。
- 全局类型擦除（Leptos `--cfg erase_components`）经用户 10-07 决定不启用（结构性重建约 2 倍耗时 / DOM 变更约
  5 倍），裁决见 [ROADMAP](../../docs/ROADMAP.md) §4 D9。

### 3. 体积

```bash
cd <worktree>/crates/hm-ui
ls -l dist/*.wasm dist/*.js
gzip -9 -n -c dist/hm-ui-[0-9a-f]*_bg.wasm | wc -c   # 主窗包 gzip 后字节数
gzip -9 -n -c dist/hm-ui-overlay_bg.wasm | wc -c     # 悬浮层包
../hm-browser/target/debug/hm-browser measure --sizes-only   # 逐文件 raw / gzip / brotli（先 cargo build --manifest-path ../hm-browser/Cargo.toml）
```

分包后两个包各量各的（测量工具（原 `measure.mjs`，现 `hm-browser measure`）的「wasm gzip 合计」把两个包加在一起，只作参考）；阈值按包设、以 `size-budget.json` 为准
（分包时依据 w-size 报告 §10.8 与 w-size-apply 报告的实测修订，两份报告都不入库），下面 600 KB 的合包预算已不适用。

预算参考（第二轮独立审阅时定的参考值）：**wasm gz ≤ 600 KB ⚑**（估计 Leptos 基线 150–400 KB gz；serde_json 与 Leptos 自带的 server_fn
是主要变量）。

### 4. 帧耗时

先出**测量包**（上文「测量包（W10）」：`cargo xtask build-ui --measure`）；出货包里没有回放驱动与
`#hm-perf`，场景会一直等到超时。
用 `crates/hm-browser`（无头 Chrome 经 CDP，chromiumoxide；替代已删的 `tools/measure.mjs` 与 playwright-core），
Chrome 由 `HM_CHROMIUM` 指定（未设时在 PATH 里找 chrome / chromium）：

```bash
cd <worktree>
cargo build --manifest-path crates/hm-browser/Cargo.toml
HM_CHROMIUM=<chrome 可执行文件> \
$HM_HEAVY crates/hm-browser/target/debug/hm-browser measure --dist crates/hm-ui/dist --runs 3 \
  --out <输出文件>.json
```

- 每个场景（page × mode）开一个新上下文（1280×800、dpr 1、深色），等 `#hm-perf[data-state="done"]`（缺省 600 帧 +
  30 帧预热，约 10 秒 / 场景），读 apply / layout 统计、`window.__HM_MUT__`（running 期间的 DOM 变更记录数，
  不含打点节点）与 `window.__HM_BOOT__.initMs`（取胶水 JS + wasm + 编译实例化 + `main()` 同步部分；r13 起还含等图标 sprite 并注入）。
- 对照指标（批 4，第二轮独立审阅时定的参考值）：**帧应用耗时 p95 ≤ 2 ms**；每帧 DOM 变更数 ≤ TS 版（TS 版当时需用同一 MutationObserver
  在 D2 的悬浮层场景上另量；TS 悬浮层已在 r15 删除）。`rebuild` 模式是「整表重建」对照组，预期明显慢于 `fine`。
- 手动读法：打开 `http://<服务>/overlay.html?mode=fine&frames=300`（悬浮层回放 `fixtures/overlay-replay.ndjson`），CDP / devtools 里
  `document.getElementById('hm-perf').dataset`。

### 5. 截图对拍（可选）

`?frames=0` 是静态页（不开帧驱动）。仓库里唯一的宿主替身是 hm-browser 冒烟用的 `crates/hm-browser/assets/tauri-mock.js`：同真宿主走 `get_state` 与 `core.Channel`（场景设 `noChannel: true` 时不给 Channel，hm-ui 回落三个事件），场景数据在 `crates/hm-browser/src/smoke/scenarios.rs`（`probe` / `dump-scenario` 的场景名也在这里解析），断言在 `checks.rs`。单场景量取用 `hm-browser cascade-smoke probe <场景> <语言> <宽> <高> <主题> '<JS 表达式>' [动作]`（动作用 `;;` 分隔，`click::<选择器>` / `eval::<JS>`；只对表达式求值并打印 JSON 结果，不截图），单个场景注入页面的数据用 `hm-browser cascade-smoke dump-scenario <场景> [语言]` 导出；Chrome 同上由 `HM_CHROMIUM` 指定，页面要先按根 README「冒烟测试」一节装配好（`cargo xtask build-ui && cargo xtask stage-tauri`）。

早先批 1 / 批 4 验收用的「D2 截图台」（`mock/tauri-mock.js` 与 `main-{deck,arena}-*` 场景）是 2026-09 审阅期间仓库外的一次性工具，从未入库，上面的替身就是从它移植来的。当时要先跑 TS 构建、读 TS 写进 localStorage 的皮肤 token 缓存，TS 渲染层随 r15 删除后都不再需要，hm-ui 自己注入皮肤。

## 已知风险

- **`view!` 宏编译成本**：宏展开大时 rustc 慢、内存高。PoC 的宏量很小；正式实现要按页 / 面板拆模块，
  必要时拆 crate，控制单个 rustc 的峰值。
- **体积**：Leptos 0.8 CSR 仍链接 `server_fn`（browser 特性），靠 LTO + wasm-opt 剥；`serde_json` 约占几十 KB gz。
  超预算时先看 `twiggy top dist/*.wasm`。
- **API 版本漂移**：钉死 `=0.8.20`；wasm-bindgen 0.2.12x 起闭包改为 `ScopedClosure`、js-sys 大量泛型化，按记忆写的
  旧 API 不一定编得过。实现代理不编译，API 以本机 `$CARGO_HOME/registry/src/index.crates.io-*/`（`CARGO_HOME` 若指到了别处就是那里）里的依赖源码为准。
- **依赖白名单**：除 `hm-contract` 外不加依赖。没有 `wasm-bindgen-futures` 直接依赖：`bridge.rs` 用 Promise 回调 +
  单次信道实现 `promise_future`，`async fn` 由 `leptos::task::spawn_local` 驱动。web-sys 特性只随 §2 约定接口增补
  （`DomRect`、`HtmlDialogElement`）；`Storage` / `matchMedia` / `scrollIntoView(options)` 这类少数 API 经 `js_sys::Reflect`。
- **dead_code**：hm-ui 的库里模块全是私有 `mod`（对外只有两个入口函数），`pub` 不豁免未使用告警（按整库判，两个包的
  调用图合起来算）；`clippy -D warnings` 下没人调用的公开函数会报错。各包只导出
  确有调用方的接口（w1-shell 的 `feedback::confirm`、`use_app` 等由 w1-pages / w1-cards 调用，单独编本包会报未使用）。
- **状态流传输**：`bridge::subscribe_frames` 先走 w0-channel 的每窗 Channel（`subscribe-state-stream`，1 字节标签 + JSON
  原始字节，wasm 内 `serde_json::from_slice`），没有 `core.Channel`（冒烟替身默认给，场景设 `noChannel: true` 时不给）或
  订阅失败时回落三个事件（JS 对象先 `JSON.stringify`）。依赖 w0-channel 追加到 `hm-contract` 的帧格式段，合并时须先合
  w0-channel。主窗每帧还要把合好的 JSON 反序列化进完整的 `AppState`。
