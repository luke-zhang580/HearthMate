# W1-frontend：前端 Tauri 桥、资产装配与协议 / CSP

> **归档，只读。** 原 `docs/rust/01-前端桥.md`（波次 1 W1-frontend 的 TS 宿主桥交付说明），2026-11 文档清理（P8）时整份移到这里，正文未改（相对链接按新位置调整），章节编号不变。TS 桥已随 r15 删除；仍现行的口径已写进 [rust/00](../rust/00-架构与阶段.md) §2.2（命令登记面、每窗 Channel、合帧语义）与 §2.4（可交互矩形、卡图协议、皮肤底图），CSP 见 [rust/02](../rust/02-装配现状与出包.md) §7.2，以那里为准。

> **r15 现状（2026-10-10）**：本文记录的 TS 桥已随 TS 主窗 / TS 悬浮层一并删除——下表五个文件、`src/test/tauriBridge.test.ts`、
> TS 登记面 `IPC_ARG_NAMES` 都不在主线了。现在主窗与悬浮层 / 独立面板窗都是 hm-ui（Rust → WASM）：宿主桥在
> `crates/hm-ui/src/bridge.rs`（仍经 `window.__TAURI__.core.invoke` / `core.Channel` / `event.listen`，合帧在 `state.rs` 的
> `FrameMerger`，沿用 §2.1 的语义），页面引导在 `crates/hm-ui/boot.js` / `src/boot.rs`，底图 URL 改写在 `src/skin.rs`，
> 命中矩形上报在 `src/overlay/hit.rs`；装配与 CSP 自检是 `cargo xtask stage-tauri` / `cargo xtask verify-production-build`
> （`xtask/src/tasks/`）。入参名以 Rust `IPC_CHANNEL_POLICY` 为准，真实形参名由 `ipc::tests::command_args_match_real_signatures` 锁。
> §2 的差异、§2.3 的 Channel、§3 的矩形上报、§4.2–4.4 的 CSP / 协议 / 底图口径照旧适用（实现换到 hm-ui）；
> 凡写 `api.ts` / `bridge.ts` / `skin.ts` / `stage-tauri-frontend.mjs` 的段落是 r15 之前的实现记录。

本文是波次 1 的 **W1-frontend** 包交付说明（规格：`docs/rust/00-架构与阶段.md` §2.2 / §2.4 / §4）。
它回答三个问题：桥的职责边界在哪、Tauri 与 Electron 到底差在哪、前端资产怎么装配进 Tauri。

实现面只有五个文件 + 两处注入点：

| 文件 | 角色 |
| --- | --- |
| `src/renderer/src/tauri/api.ts` | Tauri shim：`MainApi`（48 员）/ `OverlayApi`（14 员）的同形实现 |
| `src/renderer/src/shared/bridge.ts` | 选桥 + 两处 URL 注入点的接线 |
| `src/shared/cardArt.ts` | 注入点一：`artScheme()` / `setArtScheme()`（卡图协议前缀） |
| `src/renderer/src/skin.ts` | 注入点二：`--hm-panel-image` 经 `hostBgImageCss()` 改写 |
| `scripts/stage-tauri-frontend.mjs` | 资产装配 + Tauri 版 CSP 改写 + 装配后自检 |

测试：`src/test/tauriBridge.test.ts`（2026-09-23 C3-02 从归档用例移回，只保留依赖 `api.ts` 的部分）锁住
状态流合并（seq 单调去旧、晚订阅回放最大 seq、getState 不旧盖新、六片合回且键表对拍 Rust
`STATE_SHARD_KEYS`、i18n 并回、rendererReady 排在订阅之后）、悬浮层 `setSetting` 白名单、事件载荷校验与退订、
矩形上报节流，以及 `clean-dist` 保留 `dist/tauri` / `publishStage` / CSP 追加三条装配用例。
归档分支上的 `archive/electron-ts:src/main/test/tauriBridge.test.ts`（37 条）断言的是 Tauri shim 与 Electron preload
的同形性，后者已不在主线。shim 的入参契约另由 Rust 侧 `crates/hm-app/src/ipc` 的 arg_names 测试直接读
`src/renderer/src/tauri/api.ts` 守住（`cargo test -p hm-app ipc`）。

---

## 1. 职责边界

**桥做的事**：把宿主能力（IPC 调用、事件订阅、URL 生成）包成一份**与 preload 逐字段相同**的暴露面。

**桥不做的事**：任何业务判断。渲染层（`app.ts` / `overlay.ts` 及其下游几十个模块）一行未改，
也看不出自己跑在哪个宿主上。整个渲染层对宿主的感知收敛到三处：

1. `app.ts:79` / `overlay.ts:88` —— `const api = initMainBridge()` / `initOverlayBridge()`；
2. `shared/cardArt.cardArtUrl()` —— 前缀由 `artScheme()` 给出；
3. `skin.ts` 的 `resolveSkin()` —— 底图 URL 过一次 `hostBgImageCss()`。

判据是 `window.__TAURI__` 是否存在（`tauri.conf.json` 的 `app.withGlobalTauri: true` 注入
`scripts/bundle.global.js`）。**不装 `@tauri-apps/api` 包**（r15 起仓库已无 npm；hm-ui 同样不引 `tauri-sys`）：当时 `node_modules` 是符号链接，
且全局面已经够用（本桥只要 `core.invoke` / `core.convertFileSrc` / `event.listen` 三个，外加状态流用的
`core.Channel`——没有它就退回事件路径，见 §2.3）。

---

## 2. Tauri 与 Electron 差异表

| 维度 | Electron（preload） | Tauri v2（shim） | 桥怎么抹平 |
| --- | --- | --- | --- |
| 调用通道名 | `ipcRenderer.invoke('get-card-details', …)` | 命令名恒等于 Rust 函数名，不可重命名 | `channel.replace(/-/g,'_')`（字符集只有 `[a-z0-9-]`，单射；现 62→62，`ipc::tests::command_list_matches_policy` 等四条自锁） |
| 入参 | 位置参数 `invoke(ch, a, b)` | 具名对象 `invoke(cmd, { a, b })` | `IPC_ARG_NAMES` 逐通道登记；`undefined` 整键省略（Rust 侧 `Option<T>` = `None`） |
| 无返回值的信号 | `ipcRenderer.send('renderer-ready')` | 没有 send，一律是命令 | `rendererReady()` 走 `invoke('renderer_ready')`，返回值丢弃 |
| 事件订阅 | `ipcRenderer.on` 同步注册 | `event.listen()` 要走一次 IPC，**异步** | 桥构造时立刻订阅三条状态流（优先每窗 Channel，§2.3）；`rendererReady()` 排在订阅 Promise 之后 |
| 事件目标 | `webContents.send` 天然只到这一个窗口 | `WebviewWindow::emit` 是**全局广播**；`listen` 缺省目标 Any，会吃掉发往任何窗口的定向事件 | Rust 一律 `emit_to(EventTarget::webview_window(label))`；shim 的 `listen` 带 `{ target: { kind: 'WebviewWindow', label } }`（AR-04，两边同改） |
| 退订 | `removeListener` 同步 | `listen` 返回 `Promise<UnlistenFn>` | 本地订阅集 + 只挂一次底层监听；`onState()` 仍同步返回退订句柄 |
| 事件载荷 | `(event, payload)` | `{ event, id, payload }` 信封 | 桥内拆信封，渲染层只看 payload |
| 页面来源 | `file://` | `tauri://localhost`；Windows / Android 降级 `http://tauri.localhost` | CSP 追加（见 §4） |
| IPC 传输 | Chromium 内部通道，不受 CSP 约束 | `fetch(convertFileSrc(cmd,'ipc'))` → `ipc://localhost/<cmd>` 或 `http://ipc.localhost/<cmd>` | CSP 的 `connect-src` 必须放行，否则每次调用先失败一次再退化 postMessage |
| 卡图协议 | `card-art://tile/X.png`（首段落在 host 上） | `card-art://localhost/tile/X.png`；Windows `http://card-art.localhost/tile/X.png` | `setArtScheme(convertFileSrc('', 'card-art'))`，键整段落在 path 上 |
| 本地图片 | `file:///…/skins/current/bg.png` 直接可用 | webview 拦截 `file://`，须走资产协议 | `hostBgImageCss()` → `convertFileSrc(<文件系统路径>)` |
| 悬浮层穿透 | `overlay-set-ignore` 送一个布尔，Chromium 在 webview 命中 | 窗口整体穿透后 webview 收不到事件，命中测试必须在 Rust 侧 | 改送 `{ ignore, rects }`（见 §3） |
| 角色 ACL | 按 `event.sender` 判 + preload 暴露面裁剪 | capabilities 只管插件命令；自注册命令要在命令体内按 `Window::label()` 判 | shim 仍只暴露该角色该有的成员（纵深第一道） |

暴露面本身**零差异**：归档前 `tauriBridge.test.ts` 把 shim 的键集与两份 preload 的真实键集逐字比对；
preload 归档后，主线的 `src/test/tauriBridge.test.ts` 锁数目（主窗 62、悬浮层 15）并断言特权成员不下发悬浮层。

### 2.1 状态流合并语义（逐行复刻 `preload.ts:14-55`）

- `seq` 单调：`seq <= deliveredSeq` 的帧丢弃；`lastPushed` 只被 `seq` 不小于它的快照替换。
- 晚订阅回放：订阅时若已有 `lastPushed` 立刻交付一帧。
- `i18n`：字典走独立事件，缓存最近一份，合回每个交付的 `state`；自带 `i18n` 的完整快照优先且成为新缓存。
- `state-shard`：六片（`settings` / `metaStats` / `metaStatsSources` / `metaStatsSample` / `cloud` / `bgPool`）
  按引用缓存，热帧缺什么补什么；`get-state` 的完整快照自带的分片并入缓存，免得随后的热帧把它们补成旧值。
- `getState()` 把 invoke 结果并入回放缓存后返回 `withI18n(lastPushed)`——比推送更旧的结果不得盖掉新帧。

**对 W1-shell 的要求**：`state` 首帧必须在收到 `renderer-ready` 之后才发。Electron 的 preload 是同步注册
监听器，Tauri 的 `listen()` 要走一次 IPC 才挂上；shim 已把 `rendererReady()` 排在三条订阅之后，
主进程只要遵守「先等 renderer-ready 再推首帧」就没有订阅窗口期。

### 2.2 命令形参名登记面

`IPC_ARG_NAMES`（`src/renderer/src/tauri/api.ts`）是**唯一**登记面，Rust 侧 `#[tauri::command]` 的形参名
必须与之逐条一致（Tauri 默认 `rename_all = "camelCase"`）。取名口径：

- Electron 侧传**对象**的通道一律叫 `payload`，例外是 `set-setting` 沿用 `patch`、
  `export-matches-csv` 沿用 `opts`、`focus-main` 叫 `target`、`overlay-notify` 叫 `notice`、
  `get-match-page` / `get-match-summary` / `search-cards` 叫 `query`；
- 传**标量**的按 `MainApi` / `OverlayApi` 的形参名：`lang` / `text` / `code` / `id` / `key` /
  `cardId` / `premium` / `cardClass` / `dataUrl`。

多位置参数合并成对象的四条（Electron 侧本就是对象或多参）：

| 通道 | 前端调用 | Tauri 入参 |
| --- | --- | --- |
| `set-arena-mode` | `setArenaMode(runId, mode)` | `{ payload: { runId, mode } }` |
| `set-match-note` | `setMatchNote(key, note)` | `{ payload: { key, note } }` |
| `get-deck-stats` | `getDeckStats(deckCode, name?)` | `{ payload: { deckCode, deckName } }` |
| `get-card-details` | `getCardDetails(cardId, prem?)` | `{ cardId, premium }`（两个位置参数各自具名） |

### 2.3 状态流改走每窗 Channel（WASM 批 0 ②，w0-channel）

三条状态流原先全局 `emit_str`：tauri 在每个有监听的 webview 里把整份载荷当 JS 字面量 `eval` 一次。现在桥在构造时：

1. `new __TAURI__.core.Channel()`，`onmessage` 按首字节分流（`i` 字典 / `h` 分片 / `s` 热帧，`STATE_STREAM_TAGS`，与
   Rust `hm_contract::ipc::StreamKind::tag` 对拍），其余字节 `TextDecoder` + `JSON.parse`——载荷与事件的 `payload`
   逐字节相同，合并语义（§2.1）一行没改；消息可能是 `ArrayBuffer`（小消息 eval、大消息走 `plugin:__TAURI_CHANNEL__|fetch`）、
   `Uint8Array` 或数字数组（IPC 退到 postMessage 时），三种都认；
2. `invoke('subscribe_state_stream', { onFrame: channel })`，回包 `{ ok: true, format: 1 }` 才算订阅成功；
   之后宿主把三条流与 `renderer-ready` 的整份补发都写进这条 Channel，本窗口**不挂**这三个事件的监听；
3. **回落**：`core.Channel` 不存在（审阅 / cascade 替身、单测替身）时直接挂事件监听，时序与改造前逐 tick 相同；
   订阅被拒 / 回包不是 `{ ok: true, format: 1 }` 时把 Channel 回调置空、改挂事件监听。两种情形 `rendererReady()`
   都排在最终生效的那条订阅之后。

宿主侧：订阅表按窗口 label 一条（页面重载后新页面再订阅即替换）；窗口销毁、页面开始加载（`on_page_load` 的
`Started`）、窗口已不在、写失败时摘掉，不再往死 Channel 写。锁：订阅表带秩（`frame_channels`，存储锁之后、`Ctx` 之前）。

**订阅时声明受众**（r14-frame-keys）：入参另有可选的 `audience`。hm-ui 主窗包传 `"mainProjection"`
（`hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN`，只在主窗 label 上认），宿主经这条 Channel 只写主窗投影的 14 个顶层键
（`MAIN_PROJECTION_KEYS`）：热帧少 `secrets` / `grave` / `board` / `counters` / `effects` / `discover` / `bg` 与悬浮层类字段，
分片少 `metaStats` / `metaStatsSources` / `metaStatsSample` / `bgPool`。不传时受众照旧按窗口 label 定，
收到的帧与改造前逐字节相同（TS 桥恒不传；TS 两窗与「主窗一行回退到 TS 页」都已随 r15 删除）。事件回落不按订阅区分，仍是全量。

**`get-state` 同样可声明受众**（r14-getstate-audience）：`get-state` 也有可选的 `audience` 入参，取值与归一同上（只在主窗
label 上认 `"mainProjection"`；没声明、`null`、不认识的值、非主窗声明，一律按没声明处理）。hm-ui 主窗包首帧传它，回包只带
`MAIN_PROJECTION_KEYS` 与字典 `i18n`：热帧部分就是这扇窗经 Channel 收的那份，分片只留 `settings` / `cloud` / `skin`，字典不裁。
本桥 `getState()` 恒不传，入参仍是 `{}`，回包与改造前逐字节相同。

**事件回落不裁**，原因有二：

- 全局 `emit_str` 只有一份载荷，裁了会连带没订阅 Channel 的 TS 窗口；
- hm-ui 主窗在真宿主上走 Channel，回落只在替身宿主（没有 `core.Channel`）或订阅失败时出现。替身宿主根本不经 hm-app，
  hm-ui 合帧器的键集照样兜住。

---

## 3. `overlay-set-ignore`：从布尔改为可交互矩形列表

Electron 版：`overlayFrame.updateIgnoreAt()` 用 `document.elementFromPoint()` 命中
`OVERLAY_IGNORE_CLOSEST_SEL` 白名单，把结论（一个布尔）发给主进程做
`setIgnoreMouseEvents(ignore, { forward: true })`。

Tauri 版命中测试在 Rust（规格 §2.4：60 fps 轮询 `GetCursorPos` + 前端上报的面板矩形），
因此载荷变成：

```ts
{ ignore: boolean, rects: [{ x, y, w, h }] }   // 视口 CSS 像素，左上原点，整数
```

- **取哪些矩形**：`OVERLAY_RECT_SEL`（与 `src/shared/overlay/geometry.ts` 的
  `OVERLAY_IGNORE_CLOSEST_SEL` 逐字相同，有测试锁）命中的元素的 `getBoundingClientRect()`；
  零尺寸（`.hidden` 是 `display:none`）不进列表。
- **何时采样**：`overlaySetIgnore()` 调用时，**外加** `MutationObserver`（`class` / `style` / `hidden`
  属性 + 子树增删）与 `window.resize`。这一条是必需的：`overlayFrame.setIgnore()` 经
  `nextIgnoreSend()` 去重后，面板拖拽 / 拉伸 / 显隐**不会**再发一次，而这些恰恰都改变矩形。
- **节流**：rAF 合并同一帧的多次触发，且两次真实上报间隔不小于 `OVERLAY_RECT_MIN_INTERVAL_MS`（16 ms）。
- **去重**：按 `ignore + 全部矩形整数坐标` 生成的键比对，键没变不发 IPC——静止时零流量。
- **Electron 桥不变**：`window.api.overlaySetIgnore(boolean)` 原样，适配只发生在 Tauri 桥内部。

`ignore` 仍照发：它是 webview 自己的命中结论，可作 Rust 侧的交叉校验；`rects` 才是权威依据。

---

## 4. 资产装配与 CSP

### 4.1 为什么要装配

（r15 之前）TS 渲染层的构建产出三棵**并列**的树：

```
dist/renderer/js/app.js   import '../../shared/i18n.js'
dist/shared/i18n.js
```

即 `dist/renderer/js/../../shared/x.js` = `dist/shared/x.js`，落在 `dist/renderer` **之外**。
Electron 用 `file://` 加载，跨父目录无所谓；Tauri 的资产协议只服务 `frontendDist` 这一棵子树，
于是 `frontendDist: "../../dist/renderer"` 时每个 `../../shared/*.js` 都 404（阶段 0 汇报的已知问题，
本机已复现：`tauri::manager [ERROR] asset not found: shared/overlay.js` 共 16 个文件 × 4 行）。

当时的装配脚本 `scripts/stage-tauri-frontend.mjs` 把两棵树并进 `dist/tauri/renderer`、`dist/tauri/shared`，相对关系原样成立、
整棵树都在 frontendDist 内。r15 起 TS 两窗删除，装配改由 `cargo xtask stage-tauri`（`xtask/src/tasks/stage_tauri.rs`）做，只装 hm-ui 产物：

```
dist/tauri/{index.html, overlay.html, boot.js, hm-ui-*.js, hm-ui-*_bg.wasm, styles/**, assets/**, icons.svg, …}
   ← hm-ui 主窗页 + 悬浮层 / 独立面板页（trunk 的 copy-dir 从 src/renderer/{styles,assets} 原样拷入）
```

旧装配留下的 `renderer/`、`shared/` 在发布到 `dist/tauri` 时清掉，`verify-production-build` 在构建期反证包里没有它们。

`tauri.conf.json` 随之三处改动（其余窗口配置归 W1-shell）：

```jsonc
"build": {
  "frontendDist": "../../dist/tauri",
  "beforeDevCommand": {
    "script": "cargo xtask build-ui --dev && cargo xtask stage-tauri && cargo xtask verify-bundle",
    "wait": true
  },
  "beforeBuildCommand": "cargo xtask build-ui && cargo xtask stage-tauri && cargo xtask verify-bundle"
},
"app": { "windows": [{ "url": "index.html", … }] }
```

（上面是 r13 主窗切到 WASM、r15 删掉 TS 两窗之后的现状：`build-ui` 出 hm-ui 主窗与悬浮层两个包，`stage-tauri` 装到
`dist/tauri` 根，`verify-bundle` 即 `verify-production-build`。主窗 `url` 只能是 `index.html`；r13 的「一行把 url 改回
TS 主窗页」随 r15 删除，回退需 revert 删除提交，见 [02-装配现状与出包.md](../rust/02-装配现状与出包.md) §7.3。）

`beforeDevCommand` 必须用**对象形式 + `wait: true`**：`tauri dev` 默认不等 before 命令跑完就启动
cargo（`BeforeDevCommand::ScriptWithOptions.wait` 默认 false，tauri-utils 2.9.3 `config.rs:3286-3298`），
而 `frontendDist` 模式下资产是在**编译期**由 `generate_context!` 内嵌的——不等就会嵌进半棵树。

装配脚本末步自检：遍历 `dist/tauri/**/*.js` 的每条相对 import，逐条断言目标文件存在且没越出装配根。
这正是本脚本要防的那类 404——静默漏拷在真机上表现为一屏空白，必须在构建期红。

> **已补**：`tauri-build` 只对 `tauri.conf.json` / resources / capabilities 发
> `cargo:rerun-if-changed`（tauri-build 2.6.3 `src/lib.rs:64/93/485`），**不**对 `frontendDist` 发，
> 于是「只改前端 → 重跑 stage → cargo build」曾不会重新内嵌。`crates/hm-app/build.rs` 现在对
> `dist/tauri` 发 rerun；2026-09-23（C3-21）起又对 `dist/{renderer,shared}` 发 rerun，源树比
> `dist/tauri` 新（改了前端没装配）时给 `cargo:warning`（r13 起也比 `crates/hm-ui/dist`）；`cargo xtask stage-tauri` 即装配。
> 缺 `dist/tauri` 时 `build.rs` 直接给出可读报错（EN-16），不再是 proc macro panicked。

### 4.2 CSP：为什么改在装配期而不是源码里

两份 HTML 的源码 CSP 保持 **Electron 的最小面**；Tauri 专属来源由装配脚本按
`TAURI_CSP_ADDITIONS` 追加到 `dist/tauri/renderer/*.html`。当初的理由：`ipc:` / `*.localhost` 这些来源
Electron 一条也用不上，写进源码只会白白扩大 Electron 侧的来源面。两份 HTML 的 `<head>` 里有注释指路。

> 2026-09-22 Electron 主进程归档后，这层「源码 / 装配期」拆分已经没有收益，只剩维护成本（C3-18）；
> 现状保持不动，改成源码里直接写全量 CSP 需另行立项（同时改 `stage-tauri-frontend.mjs` 与 `domI18n` 的 CSP 锁）。

追加的来源与依据（tauri 2.11.5 源码，比文档硬）：

| 指令 | 追加 | 依据 |
| --- | --- | --- |
| `connect-src` | `ipc:` `http://ipc.localhost` `https://ipc.localhost` + `tauri:` 三件 | 每次 `invoke()` 都是 `fetch(convertFileSrc(cmd,'ipc'))`（`scripts/ipc-protocol.js:37`）；URL 形态见 `scripts/core.js:13-20`。被 CSP 拦下会退化 postMessage 并每次打一条 console.warn（同文件 61-67 行的 catch） |
| `default-src` / `script-src` / `style-src` / `img-src` | `tauri:` `http://tauri.localhost` `https://tauri.localhost` | 页面由 `tauri` 协议提供（`src/manager/webview.rs:337` 注册，`src/manager/mod.rs:338-342` 给出 URL 形态）。本应被 `'self'` 覆盖，自定义 scheme 的 `'self'` 在各 webview 上历史行为不一，显式列出成本为零 |
| `img-src` | `http://card-art.localhost` `https://card-art.localhost`（`card-art:` 源码里已有） | Windows / Android 的 WebView2 不支持自定义 scheme，Tauri 降级成 `.localhost` 子域（`src/plugin.rs:632`） |
| `img-src` | `asset:` `http://asset.localhost` `https://asset.localhost` | 皮肤底图经 `convertFileSrc()` 走资产协议 |

`connect-src` 在源码 CSP 里没有显式声明（回落到 `default-src`），所以追加前先用 `default-src` 的
token 做种子——否则新增一条只含 `ipc:` 的 `connect-src` 会**收紧**其它连接。
`https://` 变体一并放行：`use_https_scheme(true)` 会把上述 `http://*.localhost` 整体切成 https
（`src/webview/mod.rs:1093`），现在默认关着，放行它不额外暴露任何东西（仍是同一批本地协议）。

**`app.security.csp` 写装配后的同一份策略作纵深（2026-09-23，D1-19；此前是 `null`）**。meta 仍保留、
仍是装配脚本唯一改写点；`tauri.conf.json` 里那份必须等于 `tauriCsp(<meta>)`，由装配 / 构建自检（`cargo xtask stage-tauri` /
`verify-production-build`；r15 前是 `src/test/tauriBridge.test.ts`）逐字对拍，改 meta 不同步 conf 即红（原先顾虑的「两个源头手工同步」由测试兜住）。Tauri 在配置非空时经
`inject_csp`（`tauri-utils/src/html.rs:161`）再注入一份，两份相同，取交集仍是同一条策略。
同批去掉 `style-src 'unsafe-inline'`：两份 HTML 的 57 处内联 `style=""`（`.skel` 宽度、图标 sprite 与四个初始隐藏节点）
改为 class / 样式表规则；运行期经 CSSOM 写的 `el.style.*` 不受 `style-src` 约束。WebView2 下的实际表现列入真机复核。

### 4.3 卡图协议：三种形态，一个 Rust 处理器

| 宿主 | `cardArtUrl()` 产出 | Rust / Electron 侧取键 |
| --- | --- | --- |
| Electron | `card-art://tile/EX1_001.png` | `url.hostname + url.pathname`（首段在 host） |
| Tauri Linux / macOS | `card-art://localhost/tile/EX1_001.png` | `uri().path()` 去掉前导 `/` |
| Tauri Windows/Android | `http://card-art.localhost/tile/EX1_001.png` | 同上 |

前缀由 `convertFileSrc('', 'card-art')` 给出——它产出的正是当前平台该协议的根 URL，
所以两种 Tauri 形态下键都整段落在 pathname 上，**W1-shell 的 `register_uri_scheme_protocol("card-art")`
不必分平台判 host**：取 `request.uri().path()`、去掉前导 `/`、交给 `parseCardArtKey` 的等价实现即可。

### 4.4 皮肤底图

`shared/skin.skinToCssVars()` 产出的 `--hm-panel-image` 恒是 `none` 或 `url("<src>")`，`<src>` 三选一：
内置纹理 `asset:xxx.jpg`、用户选图 `file://…`、小体积 `data:`。Tauri 下只有 `file://` 需要改写：
`convertFileSrc()` 收的是**文件系统路径**而不是 file URL（`src/protocol/asset.rs` 对 `uri().path()`
做一次百分号解码后直接 `File::open`），所以 `hostBgImageCss()` 先把 `file:///C:/x/y.png` 还原成
`C:/x/y.png`（正斜杠在 Windows 上同样能打开）再交给它。

> **放行方式（EN-02，2026-09-22）**：资产协议默认**不放行任何路径**（`src/protocol/asset.rs` 的
> `scope.is_allowed()` 不过就 403）。`tauri.conf.json` 只写 `assetProtocol.enable: true`，**不写静态 scope**——
> Tauri v2 的 `$APPDATA` 解析为 `%APPDATA%\com.hearthmate.app`（identifier 目录），与 userData
> `%APPDATA%\HearthMate` 不是一处，静态写法会拒掉全部自定义底图。改为 boot 时
> `asset_protocol_scope().allow_directory(<userData>/skins, true)`（`paths::asset_scope_dirs` 另补 canonicalize 形态）。
> 放行失败时 `skin.probeBgImage()` 捕获 403 后回退纯色（§7.6 的既有降级路径），不会白屏。
> 内置纹理 `asset:texture-1.jpg` 与 Tauri 的 `asset` 协议同名但不同形（前者是 opaque path）。
> 2026-09-23（D2-26）起纹理随包放在 `src/renderer/assets/skins/`（r15 起由 hm-ui 的 trunk `copy-dir` 拷进 `crates/hm-ui/dist/assets`，
> 随 `dist/tauri` 装配；此前是 `copy-assets` 拷进 `dist/renderer/assets`），`hostBgImageCss()`（r15 起是 hm-ui `skin.rs` 的 `host_bg_image_css`） 把 `asset:<名>` 映射成与页面同源的绝对地址；此前两边都解析不到，
> 画廊里的「底图示例」一选就提示「背景图加载失败，已改用纯色」。

---

## 5. 验证记录（Linux / xvfb，2026-09-19）

| 项 | 结果 |
| --- | --- |
| 对照组：`dist/tauri/shared` 移走后重新内嵌再起 | `tauri::manager [ERROR] asset not found: shared/*.js` 共 64 行——复现阶段 0 的已知问题 |
| 正式组：完整装配后重新内嵌再起 | 日志里 **0 条** `not found` |
| 截图 | 主窗完整渲染（侧栏 / 状态页 / 图标 / 样式全部就位） |
| 端到端 IPC | 页面顶部横幅 `Unexpected error: Command renderer_ready not found`——即 `getState()`（`get_state`）**已成功**，`rendererReady()` 正确映射到 `renderer_ready` 而阶段 0 的壳只注册了 `get_state`；W1-shell 补齐 49 条后即消失 |
| i18n 键裸露 | 阶段 0 的 `AppState::default()` 不带字典，属预期 |

起法（无显示器）：

```sh
export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=<共享目标目录>   # 本机共用的 cargo 目标目录
cargo xtask build-ui --dev && cargo xtask stage-tauri
touch crates/hm-app/src/lib.rs && cargo build -p hm-app -j2      # 见 §4.1 的 rerun-if-changed 缺口
WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1 \
  xvfb-run -a $CARGO_TARGET_DIR/debug/hearthmate
tail -f ~/.config/HearthMate/logs/hearthmate.log                  # userData/logs（自写滚动日志，非 tauri-plugin-log）
```

两个环境变量不是可选项：缺了它们 WebKitGTK 在无 GPU 的 Xvfb 里起不了合成器，**页面根本不加载**，
日志干净得像一切正常（本机踩过一次）。

## 6. 待真机复验（Windows / WebView2）

1. `http://ipc.localhost` / `http://tauri.localhost` / `http://card-art.localhost` 在 WebView2 下的实际形态
   与 CSP 匹配行为（本机只验证了 WebKitGTK 的 `xxx://localhost/` 形态）。
2. 自定义协议 `card-art` 在 WebView2 下 `uri().path()` 是否确为 `/tile/X.png`（W1-shell 的处理器据此取键）。
3. `withGlobalTauri` 注入的 `bundle.global.js` 是初始化脚本，按理不受页面 `script-src 'self'` 约束——
   WebView2 的 `AddScriptToExecuteOnDocumentCreated` 行为需真机确认。
4. 皮肤底图 `convertFileSrc` + boot 时 `allow_directory(<userData>/skins)` 在 `%APPDATA%\HearthMate\skins` 下的实际放行结果（EN-02）。
5. 悬浮层矩形上报与 Rust 侧 `set_ignore_cursor_events` 的联动（本机无悬浮层窗口，W1-shell 合入后一并验）。
6. 状态流 Channel（w0-channel）：主窗 + 悬浮层 + 独立面板同时开时各窗都在更新、devtools 里三个状态事件无监听；
   F5 重载某一扇窗后它重新订阅并立即拿到整份快照、其它窗不受影响；关掉独立面板后宿主日志出现「摘掉状态流 Channel」且之后
   不再有写失败告警；大帧（战棋 / 竞技场）走 fetch 路径时 CSP 不拦 `plugin:__TAURI_CHANNEL__|fetch`。
