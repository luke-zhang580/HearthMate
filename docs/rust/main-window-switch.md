# 主窗切换到 WASM（hm-ui）

r13 `w3-switch`（2026-10-07，基线 int/r12 `49745b13`）：出货的主窗从 TS 渲染层（`src/renderer/index.html`）换成 hm-ui
的主窗包（Leptos CSR → wasm，`crates/hm-ui`）。悬浮层与独立面板窗出厂**仍是 TS**（r14 起 hm-ui 另有悬浮层页 `overlay.html`，见 §2.1，由设置 `overlayEngine` 切换，真机通过后切默认）；TS 主窗本波不删（r14 真机验收之后再删），
所以随时可以一行回退。

> **r15 悬浮层切换（r15-del-ovl-ts）**：悬浮层与 4 扇独立面板窗已改为恒载 hm-ui 悬浮层页（`windows.rs` 的
> `OVERLAY_PAGE = "overlay.html"`），TS 悬浮层 `renderer/overlay.html` 与试用开关 `overlayEngine` 已删。下文写「悬浮层 / 独立面板
> 仍是 TS」「`renderer/overlay.html`」「hm-ui 只在主窗是 WASM 时装配」处一律以本注为准：hm-ui 产物不论主窗是哪种构建都构建
> （`build:ui` 不再跳过）、装配、核对；主窗一行回退到 TS 时悬浮层照样是 hm-ui。悬浮层没有运行期回退，见
> [Windows 真机验收计划](../Windows真机验收计划-2026-09-22.md) §3.11 与 `impl/r15/reports/r15-del-ovl-ts-prep.md` §6。

## 1. 切换了什么

| 面                                                  | 切换前                                 | 切换后                                                                                                                             |
| --------------------------------------------------- | -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| 主窗页（`tauri.conf.json` 的 `app.windows[0].url`） | `renderer/index.html`                  | `index.html`（hm-ui 主窗页，装配在 `dist/tauri` 根）                                                                               |
| 构建链（`beforeBuildCommand`）                      | `npm run build && npm run stage:tauri` | `npm run build:ui && npm run build && npm run stage:tauri`                                                                         |
| 开发态（`beforeDevCommand`）                        | 同上                                   | `npm run build:ui -- --dev && npm run build && npm run stage:tauri`                                                                |
| frontendDist（`dist/tauri`）                        | `renderer/` + `shared/`                | 另加根下的 hm-ui 产物：`index.html`、`boot.js`、`hm-ui-<hash>.js`、`hm-ui-<hash>_bg.wasm`、`styles/`、`icons.svg`、`assets/skins/` |
| 宿主 CSP（`app.security.csp`）                      | `script-src 'self' tauri: …`           | `script-src 'self' 'wasm-unsafe-eval' tauri: …`（只加这一项）                                                                      |
| `build.rs` 的前端产物判据                           | 写死 `renderer/index.html`             | 跟 `tauri.conf.json` 主窗 url 走（`main_entry`）                                                                                   |
| 主窗 label                                          | `main`                                 | `main`（不变）                                                                                                                     |

宿主侧没有任何按 URL 判断的逻辑：帧裁剪（`state.rs` 的 `FrameAudience`，`label == MAIN_LABEL` 即主窗投影）、托盘双击 /
菜单「显示」、单实例唤起、`focus-main` 深链、关窗藏托盘、渲染进程崩溃后的 `reload()`、capability（`capabilities/main.json`
按窗口 label）全部按 label `main` 找窗，切换不用改。悬浮层 / 面板窗按 `windows.rs` 的 `overlay_page_choice` 在运行期建：出厂（`overlayEngine` 缺省 / `"ts"`）载 `OVERLAY_PAGE`
（`renderer/overlay.html`），设为 `"wasm"` 且包里有 hm-ui 悬浮层页时载 `OVERLAY_PAGE_WASM`（根下 `overlay.html`），不受主窗切换影响。

## 2. 构建与装配

1. `npm run build:ui`（`scripts/build-ui.mjs`）：在 `crates/hm-ui` 里跑 `trunk --skip-version-check build --release`，产物落
   `crates/hm-ui/dist`。
   - `--dev`：trunk 的 debug 档（不跑 fat LTO / wasm-opt，增量快几倍，带 debug 断言；wasm 大很多，不代表体积与帧耗时）。
   - `--locked`，或环境变量 `CI` 为真时自动加：`crates/hm-ui/Cargo.lock` 没跟上即红。
   - `HM_UI_TARGET_DIR`：给了就作为 trunk 子进程的 `CARGO_TARGET_DIR`（本机约定放数据盘，如
     `<大盘>/hm-target-hmui`，与根工作区的目标目录分开；`<大盘>` 指本机数据盘上放构建产物的目录）。
   - 主窗 url 是 TS 主窗时直接跳过（`--force` 照跑）。
2. `npm run build`：TS 两棵树 + `verify-production-build`（见 §2.2）+ 装配。
3. `npm run stage:tauri`（`scripts/stage-tauri-frontend.mjs`）：主窗 url 是 `index.html` 时把 `crates/hm-ui/dist` 装配到
   `dist/tauri` **根**（`Trunk.toml` 的 `public_url = "/"` 与此绑定），与 `renderer/`、`shared/` 并存。

### 2.1 装配口径

- **排除表**（`scripts/lib/mainWindow.mjs` 的 `HM_UI_SKIP`，其余整棵装配；悬浮层页 `overlay.html` 与悬浮层包 `hm-ui-overlay.js` / `hm-ui-overlay_bg.wasm` 已不在表内，会装到 `dist/tauri` 根，由设置 `overlayEngine: "wasm"` 时 `windows.rs` 的 `OVERLAY_PAGE_WASM` 载入，出厂仍载 TS 的 `renderer/overlay.html`，两者不同名、互不覆盖）：`fixtures/`（测试夹具）、`samples/`（无宿主时的样例整帧）、`locales/`（有宿主时字典随 `get-state` 来）、隐藏文件。
- **主窗页过 `stageHtml`**：与 TS 两页同一做法，源码 meta 追加 Tauri 专属来源（`ipc:` / `*.localhost` / `asset:` 等），装配后
  的 CSP 必须与 `tauri.conf.json` 的 `app.security.csp` **逐字相同**，否则构建红（页面 meta 与响应头同时生效、取交集）。
- **装配自检**（`hmUiPageProblems`）：`data-hm-boot` 引导脚本恰好一个、它的 `src` / `data-js` / `data-wasm` 指向在位的主窗包
  产物、预载链接在位、`type=module`、没有内联脚本；`styles/{tokens,components-main,main}.css`、`icons.svg`、
  `assets/skins/texture-1.jpg`（皮肤预设「photo」的内置纹理，`src/skin.rs` 的 `asset_url` 按页面 baseURI 解析到这里）在位。
- 与 `renderer/` / `shared/` 同名即红；hm-ui 源比产物新时只告警（`build.rs` 同样把 `crates/hm-ui/dist` 计入过期判断）。

### 2.2 `verify-production-build` 新增的核对

- 主窗 url 只能是 `index.html` 或 `renderer/index.html`。
- hm-ui 主窗页源码 CSP 只比 TS 页多 `script-src` 的 `'wasm-unsafe-eval'`；`tauri.conf.json` 的 csp == `tauriCsp(hm-ui 源码 CSP)`。
- 主窗是 WASM 时核 `crates/hm-ui/dist`：§2.1 的自检全部条目、CSP 与源码一致、wasm 文件头 `\0asm`、胶水 JS 有缺省导出的 `init`。

### 2.3 开发态的取舍

`beforeDevCommand` 用 `build:ui -- --dev`：改 hm-ui 后的增量构建不跑 fat LTO 与 wasm-opt，快几倍，且带 Leptos 的 debug 断言；
代价是 wasm 体积大、不代表出货的体积与帧耗时（这两项由编排者 ui-gate 按 release 量）。要在开发态看 release 行为：先
`npm run build:ui && npm run build && npm run stage:tauri`，再直接编译运行 hm-app（不经 `cargo tauri dev`——它的
beforeDevCommand 会按 debug 档重出一遍 hm-ui）。

## 3. CSP：为什么只加 `'wasm-unsafe-eval'` 就够

- WebAssembly 编译（`WebAssembly.instantiateStreaming` / `compile`）在 CSP 下要 `'wasm-unsafe-eval'`（Chromium 97+ /
  WebView2 支持）；这是 hm-ui 唯一需要的放宽。
- 页面里没有内联脚本：trunk 缺省注入的内联 `<script type="module">` 已由 `Trunk.toml` 的 `pattern_script` 换成同源外链
  `boot.js`；胶水 JS 不用 `eval` / `new Function`。所以不需要 `'unsafe-eval'` / `'unsafe-inline'`。
- 样式与图片来源与 TS 页完全相同（同一份 `styles/`、同一套卡图 / 资产协议）。
- TS 两页的 meta 不带 `'wasm-unsafe-eval'`：响应头虽放行，页面 meta 取交集后 TS 页上照样不能编译 wasm——放宽只落在 hm-ui
  主窗页。
- 构建期三处锁：`verify-production-build`（源码 CSP 只差一项、宿主 CSP 与装配结果同源）、`stage-tauri-frontend`（装配后
  逐字相同）、单测（`src/test/tauriBridge.test.ts` 的 D1-19、`windows.rs` 的 `tauri_conf_main_window_is_one_of_the_two_pages`）。

## 4. 回退（一处）

**唯一开关**是 `crates/hm-app/tauri.conf.json` 主窗的 `url`。回退到 TS 主窗只改这一行：

```diff
-        "url": "index.html",
+        "url": "renderer/index.html",
```

然后照常构建（`cargo tauri build --config crates/hm-app/tauri.conf.json`，或 `npm run build:ui && npm run build && npm run stage:tauri`
后编 hm-app）。各环节自动跟着走（`scripts/lib/mainWindow.mjs`）：

- `npm run build:ui` 打印「主窗是 TS，跳过」并退出 0（不需要 trunk / wasm32）；
- `node scripts/check-ui-size.mjs` / `cargo xtask ui-size`（`rust.yml` `package` 作业的「hm-ui size budget」步骤）校验完预算
  文件即打印「主窗是 TS …体积门禁跳过」并退出 0，不量体积（`--force` 照量，配合 `build:ui --force`）；
- `stage:tauri` 不装配 hm-ui，产物与切换前相同；上一次装配留在 `dist/tauri` 根的 hm-ui 文件由清残骸步骤删掉；
- `verify-production-build` 不再核 hm-ui 产物（CSP 同源的源码级核对照旧）；
- `build.rs` 的 `main_entry` 认出 TS 主窗，核 `dist/tauri/renderer/index.html`；
- cascade-smoke 缺省开 TS 主窗。

不需要动的：宿主 CSP 里的 `'wasm-unsafe-eval'`（TS 页的 meta 不带它，取交集后不生效）、CI 工作流（wasm32 / trunk 照装，
只是多装了工具；`build:ui` 与体积步骤自己跳过）、`beforeBuildCommand`。再切回 WASM 时把这一行改回 `"url": "index.html"`。

**「只改一行」的前提**：凡读 hm-ui 产物（`crates/hm-ui/dist`）的脚本 / CI 步骤都先经 `scripts/lib/mainWindow.mjs`（xtask 侧
`xtask/src/main_window.rs`）判开关。r13 首版不满足：r13-size-ratchet 在 w3-switch 之后往 `rust.yml` windows 作业加的体积
步骤无条件跑 `check-ui-size`，回退后 `build:ui` 跳过 → 产物目录不存在 → 退出 1 → windows 作业红 → `release.yml` 的 ci-gate
（要求该作业绿）拦发版，CI 也出不了 TS 对照安装包；本地门禁用 `build:ui --force` 构建，盖住了这一点（R13-X1）。修后脚本
自己跟开关走，`src/test/uiSizeBudget.test.ts` 与 `xtask` 的 `ts_main_window_skips_and_exits_zero` 锁「主窗为 TS 时跳过且退出
0」；本地回退演练（改 url → `build:ui` → `check-ui-size` → `npm run build`，再改回重跑）三步不红，日志在编排机
`<大盘>/hm-verify-r13/rollback-drill/`。以后新加读 hm-ui 产物的步骤同样要判开关。

单测接受两种取值（`src/test/mainWindowSwitch.test.ts`、`windows.rs`），回退不必同时改测试。

## 5. CI

所有先装配 `dist/tauri` 的作业都要 hm-ui 产物（`src/test/ciWorkflows.test.ts` 锁住）：

| 作业                              | hm-ui 档位 | 说明                                                             |
| --------------------------------- | ---------- | ---------------------------------------------------------------- |
| `ci.yml` check                    | `--dev`    | `npm run build` 末段的 verify / stage 要产物                     |
| `rust.yml` linux / windows-clippy | `--dev`    | `generate_context!` 编译期内嵌 frontendDist                      |
| `rust.yml` windows                | release    | 出包；`cargo tauri build` 的 beforeBuildCommand 再跑一遍（增量） |
| `release.yml` build               | release    | 由 beforeBuildCommand 构建；不读写缓存（E1-01）                  |
| `windows-verify.yml` test         | `--dev`    | `npm run build`                                                  |
| `cascade-smoke.yml`               | release    | 冒烟开 WASM 主窗，与出货同口径                                   |

- release 档 hm-ui 带 `--remap-path-prefix`（经 RUSTFLAGS 进 cargo 指纹）：`rust.yml` windows 与 `cascade-smoke.yml` 的 rust-cache 加 `key: hm-ui-remap-v1`，映射口径变了就改后缀换键。
- 工具链按 `rust-toolchain.toml` 装并加 `targets: wasm32-unknown-unknown`。
- trunk 钉 **0.21.14**（`Trunk.toml` 的 `trunk-version = ">=0.21.14"` 实际所用版本），`cargo install trunk --version 0.21.14 --locked`
  装进 `~/.cargo/bin`；Swatinem/rust-cache 缓存 `~/.cargo/bin`，命中即跳过源码编译。
- wasm-bindgen-cli（0.2.128，按 `crates/hm-ui/Cargo.lock`）与 binaryen（`version_123`，`Trunk.toml` 的 `[tools]`）由 trunk 首次
  构建时从 GitHub Releases 下载到它的工具缓存：Linux `~/.cache/trunk`，Windows `%LOCALAPPDATA%\trunkrs\trunk\cache`；经
  rust-cache 的 `cache-directories` 一并缓存。hm-ui 是独立工作区，rust-cache 的 `workspaces` 另列 `crates/hm-ui -> target`。
- `release.yml` 的 build 作业按 E1-01 不读写任何缓存：每次源码装 trunk、现下工具（时长上限 90 → 120 分钟）。

## 6. cascade-smoke

- 缺省开 `tauri.conf.json` 的主窗（现为 `index.html`）；`node scripts/cascade-smoke/run.mjs --main ts`（或 `HM_SMOKE_MAIN=ts`）
  开 TS 主窗作对照。悬浮层几何五条始终开 TS 的 `renderer/overlay.html`。`summary.json` 每条带 `main` 字段。
- 选择器不分构建（hm-ui 主窗 DOM / 类名与 TS 1:1）。替身与场景按契约收紧（hm-ui 严格解码回包）：`coinPlay` 只认
  `coin` / `play`、关于信息带 `licensesDir`、战绩摘要附宿主派生的 `barRows` / `bgStats`、状态页场景给 `status.page` 结论条与
  err 行、`status.health` 胶囊。
- 设置页四条（IR2-E-04 / 05 / 07 / 31）在 WASM 主窗上要宿主 `settings_ui_schema()` 的真实产出：
  `HM_SMOKE_SETTINGS_SCHEMA=<JSON 路径>`；没给时记 SKIP（不算失败）。
- 本机：`npm run build:ui && npm run build && npm run stage:tauri` 后跑 `run.mjs`，再 `summarize.mjs`。

## 7. 真机核对清单（Windows，WebView2）

切换只能在真机上确认的项，逐条对照 TS 构建（回退那一行即可出 TS 对照包，R13-X1 起 CI 也能出，见第 10 条）。逐条的操作步骤、
期望与失败时收集什么在 [Windows 真机验收计划 §3.10](../Windows真机验收计划-2026-09-22.md)（设置页细项——取名框中文输入法、
普通 / 专家往返、外观即时预览与宿主回推、热键——也在那里），本节是切换本身的要点；对照来源：对等审计
`impl/r13/reports/w3-parity-audit.md` §8.6、`w3-parity-fix.md` §8、`ir2/ACCEPTANCE-LOG-r13.md` §6.1。

1. **首帧白屏时长**：冷启动从窗口 `show` 到首帧可交互（侧栏 + 状态页结论条）的时长，深 / 浅两种皮肤各量三次，记 TS 构建的同口径
   数字。浅色 / 自定义皮肤从第一帧起就是本皮肤底色，不先见深底（窗口底色 `#151517`）再变浅（R13-X2 修后：要求 `boot.js` 在加载
   wasm 之前按 `hm.skin.vars` / `hm.skin.meta` 缓存预写 `<html>`，同 TS `primeSkinFromCache`；修前要等 wasm 挂载才套缓存皮肤）。
   「启动时最小化到托盘」后第一次唤起同样量。
2. **托盘**：双击图标 / 菜单「显示」把主窗前置，内容不重载、页内状态（当前页签、滚动位置、展开的折叠组）保留；关窗藏进托盘时首次
   常驻提示出现，「去设置」深链到托盘那一行；关掉「最小化到托盘」后点关闭是真退出：悬浮层与独立面板窗一并销毁、进程退出（审计
   §8.6-3）。
3. **单实例**：再启动一个实例，已有主窗前置、不重载；退出过程中再启动按 IR2-J-13 收尾后重启一次。
4. **深链**：悬浮层「更多设置…」/ 状态页「去设置」（`focus-main`）在普通模式露出整组并高亮约 1.2 s；剪贴板卡组码横幅在主窗 `show`
   后出现。
5. **窗口位置记忆**：主窗本身每次居中（`center: true`，与切换无关，确认无回归）；独立面板窗的几何记忆与多屏 refit 照旧。
6. **DPI**：100% / 125% / 150% 下侧栏、tooltip、卡牌大图、确认框 / 说明框的落位与缩放；跨屏拖动主窗后重排。
7. **CSP / 协议**：`http://card-art.localhost` 卡图、用户自选底图（asset 协议）、内置纹理「photo」预设都显示；DevTools 控制台无
   CSP 拦截、无 IPC 退回 postMessage 的警告；wasm 正常编译（`'wasm-unsafe-eval'` 生效）。
8. **渲染进程崩溃恢复**：结束 WebView2 渲染进程后宿主 `reload()`，hm-ui 重新订阅状态流、页面恢复。
9. **安装包**：msi / nsis 体积较 TS 主窗包 +0.9～1.2 MB 左右（`scripts/check-installer-size.mjs` 头注释的估计），回填
   `scripts/installer-size-baseline.json`；装好的包 `--smoke` 通过（主窗与悬浮层都发 `renderer-ready`）。
10. **回退包**（§4、R13-X1）：主窗 url 改 `renderer/index.html` 出一个 TS 对照包（本地 `cargo tauri build`，或推一个分支让
    `rust.yml` `package` 作业出 `hearthmate-windows-installers`）。装上后主窗 DevTools 里 `location.pathname` 是
    `/renderer/index.html`，悬浮层 / 独立面板照旧；WASM 包与 TS 包互相覆盖安装（升级、降级各一次）后设置、战绩、竞技场、卡组库、
    用户皮肤都在；两种包 `--smoke` 都过。
11. **文件对话框全套**（审计 §8.6-7）：选安装目录、选底图、皮肤导入 / 导出、CSV、分享图、回放、诊断包、备份、恢复（两段式重启）
    各做一次「成功」与「取消」：成功有反馈 toast，取消不弹错；原生对话框以主窗为父窗、在主窗之上；恢复重启后数据在。
12. **剪贴板写入**（审计 §8.6-8）：四处 `navigator.clipboard.writeText`（组卡器「复制卡组码」、卡组库行「复制卡组码」、设置页「复制浏览器源地址」、状态页「复制日志配置」）在 WebView2 下
    复制成功并有反馈、粘贴内容正确；权限被拒时有提示而不是静默。
13. **主窗跟随系统深浅色**（审计 §8.6-9 前半）：基底「跟随系统」时切换 Windows 深 / 浅色、不重启，主窗立即换套；WebView2 不派发
    `prefers-color-scheme` 的 `change` 时记录 Windows 版本。
14. **panic 后「重新载入」**（审计 §8.6-10、w3-parity-fix §8-3、R13-X5）：开发构建里注入一次 panic：横幅出现、末尾带「界面已停止
    响应…」、日志落盘；「重新载入」「关闭」可点，点「重新载入」能恢复。另做两种：先把内容区滚到底再 panic，以及确认框 / 取名框
    开着时 panic——横幅都在视口内、能直接点（R13-X5 修后；修前横幅在滚动区顶端、对话框打开时处于 inert 区）。
15. **wasm 起不来**（w3-parity-fix §8-2，开发构建）：删掉 `dist/tauri` 里的主窗 wasm 或改坏页面 CSP 后启动：出现启动失败横幅
    （中英文各一句），主进程日志有 `[hm-ui] boot: …`，窗口不是空白。
16. **设置页元数据失败**（w3-parity-fix §8-4，开发构建）：让 `get-settings-ui-schema` 被拒或回坏包：约 1 s 出 `.note.err` +
    「重试」并有一条 err toast，点「重试」后恢复。
17. **首帧回包坏**（w3-parity-fix §8-5，开发构建）：`get-state` 回包缺一个必填字段：出现 `fatal.init` 横幅，日志有
    `[hm-ui] init: reply decode failed: …`。
18. **卡牌行提示与英雄卡图**（R13-X3 / X4）：对局中悬停卡组页一行，等它的悬停提示数据变空（如该牌抽完、提示消失）后移开，行上不再
    冒出旧的原生 title；竞技场英雄卡图某一档 404 时逐档回退，全部失败只剩占位，之后换英雄 / 网络恢复时槽位重新出图，不必切页
    （修前回退耗尽后槽位永久丢图，要切页重挂才恢复）。

## 8. 遗留与后续

- r14：真机验收通过后删 TS 主窗（`src/renderer/index.html`、`app*.ts` 等），届时 `MAIN_PAGES.ts` 与回退路径一并删除。
- 主窗首帧骨架（静态样式表 + 底色）、`boot.js` 起不来时的横幅、panic 后重新载入、设置页元数据失败提示由 r13
  `w3-parity-fix` 处理（对等审计 P2）。
- 切换前的构建步骤 / 主窗 URL 已随 R13-X6 订正：`docs/rust/01-前端桥.md`（`url` 示例）、`docs/rust/02-装配现状与出包.md`
  （构建命令）、根 `README.md`（`npm run build` 之前先 `npm run build:ui`）、`crates/hm-ui/README.md`（接入构建 / 发布 / CI、
  取名框）、`docs/REVIEW.md` §1.16 / `docs/ROADMAP.md` 的切换状态、Windows 真机验收计划 §3.9 / §3.10。
- `scripts/cross-build-windows.mjs` 与 `xtask/src/tasks/cross_win.rs` 编译前核的是 `dist/tauri/renderer/index.html`（TS 主窗本波仍随
  stage 产出，检查照样成立；权威判据在 `build.rs`），提示文案缺 `npm run build:ui`，随 r14 一起改。

## 9. r13 门禁数字（gate2 @ c87c334d，全绿；来源 `impl/r13/INT-r13.md` §4）

- **hm-ui**：build:ui（release，带路径映射）与 wasm32 clippy 0 警告；原生单测 380 条全过。
- **体积（check-ui-size，gz）**：
  - 主窗 **1 115 444 B**（上限 1 130 000，98.7% 预警，余量 14 556）；
  - 悬浮层 **143 389 B**（上限 150 000，95.6% 预警）；
  - 50be8a06 把实测写回 `size-budget.json` 的 `last`，上限不动，余量不足一个 step。
- **根门禁**：npm build / stage / ts-bless / golden-bless 0，bless 后零差异；npm test **140 / 1066**（下限回写为 133 / 1012）；
  lint / format / i18n 0；fmt / clippy 0 警告；cargo test **2682 / 0 / 9**；winclippy 0；golden-audit `--full` 通过。
- **cascade-smoke（WASM 主窗）**：@17634609 与 @c87c334d 均 **20/20 PASS**，设置页四条用宿主真实 schema。
- **xtask-parity** @350d49c6：对拍 40 例一致 39；唯一差异是用例本身写错（dry-run 不写文件），dff141d4 已修；信息用例 5 例，其中 2 例为异常输入报错文本不同（r10 已登记）。
- **release 构建**：`cargo build --release -p hm-app`，12 min 通过，产出 `hearthmate` 17.7 MB（aarch64 Linux），内嵌资源表含 `hm-ui-<hash>_bg.wasm`、`boot.js`、`renderer/overlay.html`、`assets/skins/texture-1.jpg`。Windows 安装包由 CI release.yml / 真机出。
- **棘轮**：死 pub fn / String 错误 / 无类型命令 / 命令数 / 锁秩用例全过。
