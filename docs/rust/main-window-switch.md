# 主窗切换到 WASM（hm-ui）

r13 `w3-switch`（2026-10-07，基线 int/r12 `49745b13`）：出货的主窗从 TS 渲染层（`src/renderer/index.html`）换成 hm-ui
的主窗包（Leptos CSR → wasm，`crates/hm-ui`）。r14 起 hm-ui 另有悬浮层页 `overlay.html`（当时只经隐藏设置键试用）。

**r15c 现状（2026-10-10 用户裁定，`wp15/r15c-switch`）**：切默认 WASM、删 TS、去 npm 已在 r15c 一步完成，Windows 真机验收
（§7 与 [Windows 真机验收计划](../Windows真机验收计划-2026-09-22.md) §3.10 / §3.11）移到其后。

- 主窗只能是 hm-ui 主窗页 `index.html`；悬浮层与 4 扇独立面板窗恒载 hm-ui 悬浮层页（`windows.rs` 的 `OVERLAY_PAGE = "overlay.html"`）。
- TS 主窗（`src/renderer/index.html` 与主窗专用模块、用例）、TS 悬浮层（`renderer/overlay.html` 与悬浮层专用模块、用例）、悬浮层试用
  开关 `overlayEngine`、两窗共用的 TS 与全部 npm 物件（`package.json`、`node_modules`、`scripts/*.mjs`）均已删除；构建链只剩
  `cargo xtask`（§2）。
- **没有运行期回退**：r13 的「改主窗 url 一行回退」与 r14 的悬浮层试用开关都已取消，回退需 revert 删除提交或装回删除前的
  安装包（§4）。

删除清单与用例去向见审阅归档 `impl/r14/reports/r15-del-main-ts.md`、`impl/r15/reports/r15-del-ovl-ts-prep.md` §6 与
[ts-test-ledger.md](ts-test-ledger.md)。下文按 r15c 后的现状写；r13 / r14 时的口径只在标明「历史」处保留作对照。

## 1. 切换了什么

| 面                                                  | 切换前（r12）                          | 现状（r15c）                                                                                                                                                                                       |
| --------------------------------------------------- | -------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 主窗页（`tauri.conf.json` 的 `app.windows[0].url`） | `renderer/index.html`                  | `index.html`（hm-ui 主窗页，装配在 `dist/tauri` 根）；写回 `renderer/index.html` 即构建报错（§4）                                                                                                  |
| 悬浮层 / 独立面板页（`windows.rs` 运行期建窗）      | `renderer/overlay.html`                | `overlay.html`（hm-ui 悬浮层页，`OVERLAY_PAGE`；面板窗再拼查询串）                                                                                                                                 |
| 构建链（`beforeBuildCommand`）                      | `npm run build && npm run stage:tauri` | `cargo xtask build-ui && cargo xtask stage-tauri && cargo xtask verify-bundle`                                                                                                                     |
| 开发态（`beforeDevCommand`）                        | 同上                                   | `cargo xtask build-ui --dev && cargo xtask stage-tauri && cargo xtask verify-bundle`（`wait: true`）                                                                                               |
| frontendDist（`dist/tauri`）                        | `renderer/` + `shared/`                | 只有根下的 hm-ui 产物：`index.html`、`overlay.html`、`boot.js`、`hm-ui-<hash>.js`、`hm-ui-<hash>_bg.wasm`、`hm-ui-overlay.js`、`hm-ui-overlay_bg.wasm`、`styles/`、`icons.svg`、`assets/skins/` |
| 宿主 CSP（`app.security.csp`）                      | `script-src 'self' tauri: …`           | `script-src 'self' 'wasm-unsafe-eval' tauri: …`（只加这一项）                                                                                                                                      |
| `build.rs` 的前端产物判据                           | 写死 `renderer/index.html`             | r13 跟主窗 url 走（`main_entry`）；r15 起写死 `MAIN_ENTRY = "index.html"`                                                                                                                          |
| 主窗 label                                          | `main`                                 | `main`（不变）                                                                                                                                                                                     |

宿主侧没有任何按 URL 判断的逻辑：帧裁剪（`state.rs` 的 `FrameAudience`，`label == MAIN_LABEL` 即主窗投影）、托盘双击 /
菜单「显示」、单实例唤起、`focus-main` 深链、关窗藏托盘、渲染进程崩溃后的 `reload()`、capability（`capabilities/main.json`
按窗口 label）全部按 label `main` 找窗，切换不用改。悬浮层 / 面板窗由 `windows.rs` 的 `overlay_window_path` 在运行期建，恒载
`OVERLAY_PAGE`（根下 `overlay.html`）；r14 的 `overlay_page_choice` / `OVERLAY_PAGE_WASM` 与设置键 `overlayEngine` 已随 r15c 删除
（旧值经 `RETIRED_SETTING_KEYS` 静默丢弃）。

## 2. 构建与装配

三步都是 `cargo xtask` 子命令（`xtask/src/tasks/{build_ui,stage_tauri,verify_production_build}.rs`，主窗页与 hm-ui 产物口径共用
`xtask/src/main_window.rs`），由 `tauri.conf.json` 的 before*Command 依次调用。JS 版（`scripts/build-ui.mjs`、
`scripts/stage-tauri-frontend.mjs`、`scripts/lib/mainWindow.mjs` 等）与两版对拍已随 r15 去 npm 删除。

1. `cargo xtask build-ui`：先核主窗页（`main_window::assert_main_page`，主窗 url 不是 `index.html` 直接红），再在 `crates/hm-ui`
   里跑 `trunk build`，主窗包与悬浮层包同出，产物落 `crates/hm-ui/dist`。
   - 缺省 release 档（带路径前缀映射 `--remap-path-prefix`）；`--dev`：trunk 的 debug 档（不跑 fat LTO / wasm-opt，增量快几倍，
     带 debug 断言；wasm 大很多，不代表体积与帧耗时）。
   - `--measure`：给 trunk 加 `--features replay` 出测量包（给 `hm-browser measure` 用，体积不作数）。
   - `--locked`，或环境变量 `CI` 为真时自动加：`crates/hm-ui/Cargo.lock` 没跟上即红。
   - `HM_UI_TARGET_DIR`：给了就作为 trunk 子进程的 `CARGO_TARGET_DIR`（本机约定放数据盘，如
     `<大盘>/hm-target-hmui`，与根工作区的目标目录分开；`<大盘>` 指本机数据盘上放构建产物的目录）。
   - r13 的「主窗是 TS 时跳过、`--force` 照跑」随 r15 删 TS 主窗去掉（`--force` 与其它未知参数一样忽略）。
2. `cargo xtask stage-tauri`：把 `crates/hm-ui/dist` 按排除表装配到旁路目录 `dist/.tauri-next-<pid>`，自检后发布到 `dist/tauri`
   **根**（`Trunk.toml` 的 `public_url = "/"` 与此绑定）。TS 产物树 `dist/{renderer,shared}` 不再装配，r15 前留下的由清残骸步骤删掉。
3. `cargo xtask verify-bundle`（= `verify-production-build` 的别名）：生产构建自检（§2.2），排在 stage 之后核装配结果。

### 2.1 装配口径

- **排除表**（`xtask/src/main_window.rs` 的 `HM_UI_SKIP`，其余整棵装配）：`fixtures/`（测试夹具）、`samples/`（无宿主时的样例
  整帧）、`locales/`（有宿主时字典随 `get-state` 来）、隐藏文件。r13 时还排除悬浮层页 `overlay.html` 与悬浮层包，r14 起它们随包。
- **两页都过 `stage_html`**：主窗页与悬浮层页的源码 meta 追加 Tauri 专属来源（`ipc:` / `*.localhost` / `asset:` 等），装配后
  的 CSP 必须与 `tauri.conf.json` 的 `app.security.csp` **逐字相同**，否则构建红（页面 meta 与响应头同时生效、取交集）。
- **装配自检**（`main_window::hm_ui_page_problems`，按 `HmUiEntry` 分主窗 / 悬浮层两套口径）：
  - 主窗页：`data-hm-boot` 引导脚本恰好一个、它的 `src` / `data-js` / `data-wasm` 指向在位的主窗包产物、预载链接在位、
    `type=module`、没有内联脚本；`styles/{tokens,components-main,main}.css`、`icons.svg`、`assets/skins/texture-1.jpg`
    （皮肤预设「photo」的内置纹理，`src/skin.rs` 的 `asset_url` 按页面 baseURI 解析到这里）在位。
  - 悬浮层页：引导脚本带 `data-entry="overlay"`、指向 `hm-ui-overlay.js` / `hm-ui-overlay_bg.wasm`，
    `styles/{tokens,components-overlay,overlay}.css`、`icons.svg`、内置纹理在位；产物里缺任一页即红。
- 「禁止进包」检查（IR2-H-16）后发布：不先删 live 目录，运行时文件先覆盖、入口 HTML 最后覆盖，再清掉新树里没有的旧文件。
  hm-ui 源比产物新时只告警（`build.rs` 同样把 `crates/hm-ui/dist` 计入过期判断）。

### 2.2 `verify-production-build` 的前端核对

- 主窗 url 只能是 `index.html`（r13 时还认 TS 主窗 `renderer/index.html`；r15 起写回去即红，报「回退需 revert」）。
- hm-ui 主窗页源码 CSP 的 `script-src` 带 `'wasm-unsafe-eval'`，`tauri.conf.json` 的 csp == `tauri_csp(hm-ui 源码 CSP)`；悬浮层页
  源码 `crates/hm-ui/overlay.html` 的 CSP 与主窗页源码逐字相同。
- 恒核 `crates/hm-ui/dist`（r15 起不再按主窗构建分支）：主窗页与悬浮层页各按 §2.1 自检、CSP 与源码一致、wasm 文件头 `\0asm`、
  胶水 JS 有缺省导出的 `init`。
- 反证：仓库里不得有 r15 已删的 TS 产物树 `dist/renderer/`。

### 2.3 开发态的取舍

`beforeDevCommand` 用 `cargo xtask build-ui --dev`：改 hm-ui 后的增量构建不跑 fat LTO 与 wasm-opt，快几倍，且带 Leptos 的 debug
断言；代价是 wasm 体积大、不代表出货的体积与帧耗时（这两项由编排者 ui-gate 按 release 量）。要在开发态看 release 行为：先
`cargo xtask build-ui && cargo xtask stage-tauri`，再直接编译运行 hm-app（不经 `cargo tauri dev`——它的 beforeDevCommand 会按
debug 档重出一遍 hm-ui）。

## 3. CSP：为什么只加 `'wasm-unsafe-eval'` 就够

- WebAssembly 编译（`WebAssembly.instantiateStreaming` / `compile`）在 CSP 下要 `'wasm-unsafe-eval'`（Chromium 97+ /
  WebView2 支持）；这是 hm-ui 唯一需要的放宽。
- 页面里没有内联脚本：trunk 缺省注入的内联 `<script type="module">` 已由 `Trunk.toml` 的 `pattern_script` 换成同源外链
  `boot.js`；胶水 JS 不用 `eval` / `new Function`。所以不需要 `'unsafe-eval'` / `'unsafe-inline'`。
- 样式与图片来源与 TS 期相同（同一份样式表、同一套卡图 / 资产协议）。
- 历史：r13 / r14 时 TS 页的 meta 不带 `'wasm-unsafe-eval'`，响应头虽放行，页面 meta 取交集后 TS 页上照样不能编译 wasm——放宽
  只落在 hm-ui 页。r15c 删 TS 后两扇窗都是 hm-ui 页，悬浮层页源码 CSP 与主窗页逐字相同。
- 构建期锁：`cargo xtask verify-production-build`（源码 CSP 带 `'wasm-unsafe-eval'`、宿主 CSP 与装配结果同源）、
  `cargo xtask stage-tauri`（装配后逐字相同）、`windows.rs` 单测 `tauri_conf_main_window_is_the_wasm_page`；TS 期还有
  `src/test/tauriBridge.test.ts` 的 D1-19，随 TS 删除（去向见 [ts-test-ledger.md](ts-test-ledger.md)）。

## 4. 回退

**r15c 起没有运行期回退**：TS 主窗与 TS 悬浮层都已删除，`renderer/index.html`、`renderer/overlay.html` 及其 TS 模块都不存在了。
`tauri.conf.json` 主窗 `url` 写回 `renderer/index.html` 时 `cargo xtask build-ui` / `stage-tauri` / `verify-production-build`
直接报「r15 已删除的 TS 主窗页——一行回退已不可用，回退需 revert 删除 TS 主窗的提交」（`xtask/src/main_window.rs` 的
`assert_main_page`），`windows.rs` 的 `tauri_conf_main_window_is_the_wasm_page` 也红；悬浮层试用开关 `overlayEngine` 已删，旧设置
值静默丢弃。

要回到 TS 只有两条路：

- **装回删除前的安装包**（用户侧）：r15c 之前出的包（主窗 WASM、悬浮层 TS）；与 r15c 包互相覆盖安装的数据核对见 §7 第 10 条。
- **逆序 revert 删除提交**（开发侧）：提交号以 `wp15/r15c-switch` 的合并记录为准，删 TS 悬浮层 / 删 TS 主窗 / 去 npm 各批逆序
  revert。revert 后先回到 r14 末的形态（TS 两窗与 npm 构建链恢复，主窗 url 仍是 `index.html`，悬浮层由 `overlayEngine` 决定），
  再按下面 r13 的历史口径改主窗 url 才真正换回 TS 主窗。

**r13 时的回退口径（历史，r15c 前有效，留作对照）**：唯一开关是 `crates/hm-app/tauri.conf.json` 主窗的 `url`，改成
`"url": "renderer/index.html"` 即换回 TS 主窗；当时 `build:ui` 打印「主窗是 TS，跳过」、体积门禁校验完预算即跳过、stage 不装配
hm-ui、`verify-production-build` 不核 hm-ui 产物、`build.rs` 的 `main_entry` 核 `dist/tauri/renderer/index.html`、cascade-smoke
缺省开 TS 主窗。R13-X1 曾因 `rust.yml` 的体积步骤不判开关，回退后 CI 红、出不了 TS 对照包，修后凡读 hm-ui 产物的步骤都先判开关。
build-ui / stage / verify / `build.rs` / cascade-smoke 里的这些分支随 r15 删 TS 主窗一并去掉。

## 5. CI

所有先装配 `dist/tauri` 的作业都要 hm-ui 产物，统一走 `cargo xtask build-ui [--dev]` → `verify-production-build` → `stage-tauri`
（出包作业由 `cargo tauri build` 的 beforeBuildCommand 跑同一条构建链）：

| 作业                              | hm-ui 档位 | 说明                                                                       |
| --------------------------------- | ---------- | -------------------------------------------------------------------------- |
| `ci.yml` check                    | `--dev`    | xtask 的 verify / stage 要产物                                             |
| `rust.yml` linux / windows-clippy | `--dev`    | `generate_context!` 编译期内嵌 frontendDist                                |
| `rust.yml` windows                | `--dev`    | 只跑测试（`cargo test`）；出包 r15b 起拆到 `package` 作业                  |
| `rust.yml` package                | release    | 出包（`needs: windows`）；体积门禁紧跟 release 档 build-ui，`cargo tauri build` 的 beforeBuildCommand 再跑一遍（增量） |
| `release.yml` build               | release    | 由 beforeBuildCommand 构建；不读写缓存（E1-01）                            |
| `windows-verify.yml` test         | `--dev`    | `cargo xtask build-ui --dev` 后 verify / stage                             |
| `cascade-smoke-rs.yml`            | release    | 冒烟开 WASM 主窗与 hm-ui 悬浮层页，与出货同口径；2026-10-10 起必过、进 ci-gate |

- release 档 hm-ui 带 `--remap-path-prefix`（经 `CARGO_ENCODED_RUSTFLAGS` 进 cargo 指纹）：`rust.yml` package 与
  `cascade-smoke-rs.yml` 的 rust-cache 加 `key: hm-ui-remap-v1`，映射口径变了就改后缀换键。JS 版 `cascade-smoke.yml` 已随去 npm 删除。
- 工具链按 `rust-toolchain.toml` 装并加 `targets: wasm32-unknown-unknown`。
- trunk 钉 **0.21.14**（`Trunk.toml` 的 `trunk-version = ">=0.21.14"` 实际所用版本），`cargo install trunk --version 0.21.14 --locked`
  装进 `~/.cargo/bin`；Swatinem/rust-cache 缓存 `~/.cargo/bin`，命中即跳过源码编译。
- wasm-bindgen-cli（0.2.128，按 `crates/hm-ui/Cargo.lock`）与 binaryen（`version_123`，`Trunk.toml` 的 `[tools]`）由 trunk 首次
  构建时从 GitHub Releases 下载到它的工具缓存：Linux `~/.cache/trunk`，Windows `%LOCALAPPDATA%\trunkrs\trunk\cache`；经
  rust-cache 的 `cache-directories` 一并缓存。hm-ui 是独立工作区，rust-cache 的 `workspaces` 另列 `crates/hm-ui -> target`。
- `release.yml` 的 build 作业按 E1-01 不读写任何缓存：每次源码装 trunk、现下工具（时长上限 90 → 120 分钟）。

## 6. cascade-smoke

由 `crates/hm-browser` 的 `hm-browser cascade-smoke` 驱动（JS 版 `scripts/cascade-smoke/*.mjs` 已随 r15 去 npm 删除）。

- 开 `tauri.conf.json` 的主窗（只能是 `index.html`）；r13 的 `--main ts` / `HM_SMOKE_MAIN=ts` 对照随 r15 删 TS 主窗去掉。悬浮层几何
  五条开 hm-ui 悬浮层页 `overlay.html`（TS 的 `renderer/overlay.html` 已删；DOM / 类名与 TS 1:1，选择器不变）。`summary.json`
  每条带 `main` 字段。
- 选择器不分构建（hm-ui 主窗 DOM / 类名与 TS 1:1）。替身与场景按契约收紧（hm-ui 严格解码回包）：`coinPlay` 只认
  `coin` / `play`、关于信息带 `licensesDir`、战绩摘要附宿主派生的 `barRows` / `bgStats`、状态页场景给 `status.page` 结论条与
  err 行、`status.health` 胶囊。
- 设置页 10 条（IR2-E-04 / 05 / 07 / 31 与 A10-W-04～06、11～13）在 WASM 主窗上要宿主 `settings_ui_schema()` 的真实产出：
  `HM_SMOKE_SETTINGS_SCHEMA=<JSON 路径>`；没给时记 SKIP（不算失败，汇总时每条发 `::warning`）。
- 本机：先 `cargo xtask build-ui && cargo xtask stage-tauri`，再 `cargo build --manifest-path crates/hm-browser/Cargo.toml`，然后
  `HM_CHROMIUM=<chrome 可执行文件> crates/hm-browser/target/debug/hm-browser cascade-smoke --out target/cascade-smoke`，最后
  `hm-browser cascade-smoke summarize --out target/cascade-smoke` 出汇总（子命令与缺省值见 `crates/hm-browser/src/main.rs` 头注释）。

## 7. 真机核对清单（Windows，WebView2）

切换只能在真机上确认的项。r15c 已删 TS，用户 10-10 裁定真机验收移到切换之后；要和 TS 对照只能用删除前出的安装包（或从删除前的
提交出包，见 §4），r13「改一行出 TS 对照包」的做法已不可用。逐条的操作步骤、
期望与失败时收集什么在 [Windows 真机验收计划 §3.10](../Windows真机验收计划-2026-09-22.md)（设置页细项——取名框中文输入法、
普通 / 专家往返、外观即时预览与宿主回推、热键——也在那里），本节是切换本身的要点；对照来源：对等审计
`impl/r13/reports/w3-parity-audit.md` §8.6、`w3-parity-fix.md` §8、`ir2/ACCEPTANCE-LOG-r13.md` §6.1。

1. **首帧白屏时长**：冷启动从窗口 `show` 到首帧可交互（侧栏 + 状态页结论条）的时长，深 / 浅两种皮肤各量三次，有删除前的包时记 TS 构建的
   同口径数字。浅色 / 自定义皮肤从第一帧起就是本皮肤底色，不先见深底（窗口底色 `#151517`）再变浅（R13-X2 修后：要求 `boot.js` 在加载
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
9. **安装包**：r13 估计 msi / nsis 较 TS 主窗包 +0.9～1.2 MB（JS 版 `check-installer-size.mjs` 头注释，已随去 npm 删除），r15 删
   TS 后略减；C13 起安装包含 `hearthmate.pdb`，每包预计再 +6～11 MB（`xtask/src/tasks/installer_size.rs` 头注释）。用
   `cargo xtask installer-size` 的实测（以含 PDB 的为准）回填 `scripts/installer-size-baseline.json`；装好的包 `--smoke` 通过（主窗
   与悬浮层都发 `renderer-ready`）。
10. **覆盖安装往返**（原「回退包」，§4）：r13 的「改主窗 url 出 TS 对照包」r15c 起不可用。改用删除前出的安装包（主窗 WASM、
    悬浮层 TS）与 r15c 包互相覆盖安装（升级、降级各一次）后设置、战绩、竞技场、卡组库、用户皮肤都在；两种包 `--smoke` 都过。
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

- **r15c（已完成）**：删 TS 主窗（`src/renderer/index.html`、主窗专用 TS 模块与用例，`MAIN_PAGES.ts`、`--force`、`--main ts`、
  `build.rs` 的 `main_entry` 等回退路径）、删 TS 悬浮层与试用开关 `overlayEngine`、删两窗共用的 TS 与全部 npm 物件，构建链改
  `cargo xtask`。Windows 真机验收（§7、真机验收计划 §3.10 / §3.11）在其后。
- 主窗首帧骨架（静态样式表 + 底色）、`boot.js` 起不来时的横幅、panic 后重新载入、设置页元数据失败提示由 r13
  `w3-parity-fix` 处理（对等审计 P2）。
- 切换前的构建步骤 / 主窗 URL 已随 R13-X6 订正：`docs/rust/01-前端桥.md`（`url` 示例）、`docs/rust/02-装配现状与出包.md`
  （构建命令）、根 `README.md`、`crates/hm-ui/README.md`（接入构建 / 发布 / CI、取名框）、`docs/REVIEW.md` §1.16（2026-10-11 已并入 ROADMAP 后删除）/
  `docs/ROADMAP.md` 的切换状态、Windows 真机验收计划 §3.9 / §3.10；r15 去 npm 后这些文档的构建命令再改为 `cargo xtask`。
- `xtask/src/tasks/cross_win.rs` 编译前核 `dist/tauri/index.html`（与 `build.rs` 同口径；JS 版 `cross-build-windows.mjs` 已删）；
  它缺产物时的提示文案仍写 npm 命令，待改成 `cargo xtask build-ui && cargo xtask stage-tauri`。
- hm-ui / hm-app 源码注释里「对照 TS `app*.ts:行号` / `src/renderer/index.html`」一类的出处说明暂不改：那是平移时的对照依据，按
  r15c 删除前的提交去查即可；何时整体去掉见 [ROADMAP](../ROADMAP.md) §2 第 8 项 A12。

## 9. r13 门禁数字（gate2 @ c87c334d，全绿；来源 `impl/r13/INT-r13.md` §4）

历史记录：下面的 npm / xtask-parity / TS 页条目是 r13 当时的门禁，r15 去 npm 后已不存在。

- **hm-ui**：build:ui（release，带路径映射）与 wasm32 clippy 0 警告；原生单测 380 条全过。
- **体积（check-ui-size，gz）**：
  - 主窗 **1 115 444 B**（上限 1 130 000，98.7% 预警，余量 14 556）；
  - 悬浮层 **143 389 B**（上限 150 000，95.6% 预警）；
  - 50be8a06 把实测写回 `size-budget.json` 的 `last`，上限不动，余量不足一个 step。
- **根门禁**：npm build / stage / ts-bless / golden-bless 0，bless 后零差异；npm test **140 / 1066**（下限回写为 133 / 1012）；
  lint / format / i18n 0；fmt / clippy 0 警告；cargo test **2682 / 0 / 9**；winclippy 0；golden-audit `--full` 通过。
- **cascade-smoke（WASM 主窗）**：@17634609 与 @c87c334d 均 **20/20 PASS**，设置页四条用宿主真实 schema。
- **xtask-parity** @350d49c6：对拍 40 例一致 39；唯一差异是用例本身写错（dry-run 不写文件），dff141d4 已修；信息用例 5 例，其中 2 例为异常输入报错文本不同（r10 已登记）。
- **release 构建**：`cargo build --release -p hm-app`，12 min 通过，产出 `hearthmate` 17.7 MB（aarch64 Linux），内嵌资源表含 `hm-ui-<hash>_bg.wasm`、`boot.js`、当时的 TS 悬浮层页 `renderer/overlay.html`、`assets/skins/texture-1.jpg`。Windows 安装包由 CI release.yml / 真机出。
- **棘轮**：死 pub fn / String 错误 / 无类型命令 / 命令数 / 锁秩用例全过。
