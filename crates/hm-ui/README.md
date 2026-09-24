# hm-ui · 渲染层 WASM 重写 PoC（r7-wasm0b）

HearthMate 渲染层 Rust→WASM 重写（用户已拍板档 3）的**批 0 骨架 + PoC**：Leptos CSR + trunk +
手写 wasm-bindgen 桥（仍经 `window.__TAURI__`），用来实测台账 `ir2/raw/C.md` §4 标 ⚑ 的数值——wasm
体积与帧应用耗时。

**不接入现有构建、发布与 CI，产品行为零变化**：本 crate 被根 `Cargo.toml` 的 `exclude` 排除，是自带
`[workspace]` 的独立工作区；根 `Cargo.lock`、`cargo test --workspace`、各 CI 工作流、`tauri.conf.json`
一概不变（理由见 `Cargo.toml` 头注释）。

## 结构

| 路径                         | 内容                                                                                                                                        |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `Cargo.toml`                 | 独立工作区；`leptos = "=0.8.20"`（csr）、wasm-bindgen `=0.2.128` / js-sys / web-sys `=0.3.105`、serde、serde_json、console_error_panic_hook |
| `Trunk.toml`                 | trunk 配置：`pattern_script` 外链引导脚本（CSP）、`minify`、wasm-opt 版本                                                                   |
| `index.html`                 | trunk 入口：CSP（加 `'wasm-unsafe-eval'`）、`data-trunk` 拷样式表 / 图标 / 字典 / 样例帧                                                    |
| `boot.js`                    | 引导脚本（替代 trunk 默认的内联 `<script>`）                                                                                                |
| `src/main.rs`                | 入口：panic hook → 解析 URL 参数 → 文档准备 → 按 `?page=` 挂根组件                                                                          |
| `src/boot.rs`                | URL 参数、`<html>` 属性、按页插样式表、注入 `icons.svg`、就绪闸门                                                                           |
| `src/bridge.rs`              | `window.__TAURI__.core.invoke` / `event.listen`、同源 fetch、Promise 回调                                                                   |
| `src/contract.rs`            | 契约镜像（临时；hm-contract 合入后删除）                                                                                                    |
| `src/i18n.rs`                | 字典信号、`t` / `fmt` / `fmt_plural`（zh / en 两档手写复数）                                                                                |
| `src/overlay.rs`             | 悬浮层卡组面板（`#deck-panel`）                                                                                                             |
| `src/status.rs`              | 主窗壳 + 状态页结论条（`.status-hero`）                                                                                                     |
| `src/perf.rs`                | 帧驱动与打点，结果写 `#hm-perf` 隐藏节点                                                                                                    |
| `fixtures/deck-frame.json`   | 悬浮层样例帧（AppState 子集，17 行 / 30 张）                                                                                                |
| `fixtures/status-frame.json` | 状态页样例帧（健康汇总）                                                                                                                    |
| `tools/measure.mjs`          | 实测驱动：体积 + Chromium 读帧耗时 + 每帧 DOM 变更数                                                                                        |

CSS 零改动：`src/renderer/styles/*.css` 由 trunk 原样拷到 `dist/styles/`；DOM 结构与类名对齐 TS 渲染层
（`overlay.html` 的 `#deck-panel`、`shared/cardRow.ts` 的卡牌行槽位、`index.html` 的主窗壳与 `.status-hero`），
可与 TS 构建逐元素截图对拍。

## PoC 覆盖范围

- **悬浮层卡组面板**（`?page=overlay`，缺省）：标题、职业点、副标题 chip、工具条按钮（静态）、主列表卡牌行
  （`.shade/.gem/.name/.marks/.cnt/.pct`：稀有度宝石、品质标记、剩余计数、抽光压暗、模型污染降级、抽牌概率列
  与悬停提示）、底栏「牌库 / 手牌」。宿主帧进来时按「结构没变只写行级信号、结构变了整表重建」打补丁。
- **主窗状态页结论条**（`?page=status`）：侧栏 / 内容区外壳、页头、`.status-hero` 的档位类 / 图标 / 文案
  （口径同 `app.ts` `renderStatusHero`）、常驻三颗按钮 + 「更多」菜单三项。
- **桥**：有 `window.__TAURI__`（真 Tauri 或 D2 / cascade-smoke 替身）时 `get_state` + `state` / `state-shard` /
  `i18n` 三条流 + `renderer_ready`；没有时读 `fixtures/*.json` 与 `locales/<lang>.json`。
- **未覆盖**（批 1–4 正式实现）：回合行、告警行、阶段区块、手牌区、牌库顶 / 底已知、备牌 / 衍生 / 墓地、计数器徽章、
  今日 / 思考胶囊、chip 溢出截断、关联高亮、卡牌大图、拖拽 / 缩放 / 落位几何（面板固定在左上 24px / 96px）、卡图懒加载、
  皮肤引擎（只写 `--panel-alpha` 兜底）、状态页四组行 / 首启引导 / err 态修复按钮、致命横幅逻辑（只留隐藏骨架）。

## URL 参数

| 参数       | 取值                        | 缺省                 | 说明                                                                                       |
| ---------- | --------------------------- | -------------------- | ------------------------------------------------------------------------------------------ |
| `page`     | `overlay` / `status`        | `overlay`            | 页面                                                                                       |
| `mode`     | `fine` / `json` / `rebuild` | `fine`               | 帧更新方式：细粒度信号 / 每帧先 `serde_json::from_str` 整帧 / 每帧整表重建（对照 TS 现状） |
| `frames`   | 整数                        | 无宿主 600，有宿主 0 | 计入统计的帧数；`0` = 不开帧驱动（静态页，截图对拍用）                                     |
| `warmup`   | 整数                        | 30                   | 预热帧（不计入）                                                                           |
| `interval` | 毫秒                        | 16                   | 帧间隔                                                                                     |
| `lang`     | `zh-CN` / `en-US`           | `zh-CN`              | 无宿主时读哪份字典                                                                         |
| `base`     | `light`                     | 深色                 | 浅色基底（`html[data-base=light]`）                                                        |
| `art`      | `cdn`                       | 不加载               | 卡牌行背景走 HearthstoneJSON 小图（需联网）                                                |

帧耗时口径（`src/perf.rs`）：t0 → 写信号 → `MessageChannel` 投递；消息回调开头 t1（Leptos 渲染副作用在微任务里，
回调时本帧 DOM 已写完）→ **apply = t1 − t0**；随后读一次 `body.offsetHeight` 强制样式 / 布局，**layout = t2 − t1**
（单列）。结果写进 `<div id="hm-perf" hidden>`：`data-state` = `off / waiting / warmup / running / done`，`data-avg-ms /
data-p50-ms / data-p95-ms / data-max-ms / data-layout-avg-ms / data-layout-max-ms`，textContent 是完整 JSON；同一份打到
console（`[hm-ui perf] {...}`）。

## 实测步骤（测试代理执行；实现代理不编译）

所有编译 / 安装 / 浏览器任务经全机锁 `/home/ubuntu/work/hm-wt/heavy.sh`（全机串行、`CARGO_BUILD_JOBS` 按时段
2 / 4、cgroup 内存上限 9.5 GB）。下面的内存 / 时长是按依赖规模估的，首次实测后请回填。

### 1. 工具链（一次性）

```bash
# wasm32 目标：只下载 rust-std（约 20–30 MB），不编译，内存可忽略。仓库钉 1.98.1（rust-toolchain.toml）
rustup target add wasm32-unknown-unknown --toolchain 1.98.1

# trunk：源码编译约 350 个 crate（tokio / axum / reqwest / rustls 等）。
# 估计：jobs=2 时峰值 RSS 1.5–2.5 GB、8–15 分钟；中间产物约 1.5 GB，放 /data，装完可删。
/home/ubuntu/work/hm-wt/heavy.sh cargo install --locked trunk --version 0.21.14 \
  --target-dir /data/build/trunk-install-target
#（不想编译：GitHub releases 的 trunk-x86_64-unknown-linux-gnu.tar.gz 解压到 ~/.cargo/bin，不占 CPU）
```

`wasm-bindgen-cli` 与 `wasm-opt` 不必手装：首次 `trunk build` 时 trunk 按 hm-ui 的 `Cargo.lock`（wasm-bindgen
0.2.128）与 `Trunk.toml`（binaryen `version_123`）从 GitHub 下载预编译件到 `~/.cache/trunk`。离线或下载失败时：
`heavy.sh cargo install --locked wasm-bindgen-cli --version 0.2.128`（约 1 GB 峰值），binaryen 用发行包；PATH 上有同版
工具时 trunk 直接用。

### 2. 构建

```bash
cd /home/ubuntu/work/hm-wt/r7-wasm0b/crates/hm-ui
# 独立目标目录：与根工作区产物（/data/build/hm-target）隔离，删起来也方便
CARGO_TARGET_DIR=/data/build/hm-ui-target /home/ubuntu/work/hm-wt/heavy.sh trunk build --release
```

- 首次构建要联网拉 Leptos 一系（本机 cargo 缓存里没有），并生成 `crates/hm-ui/Cargo.lock`——**请提交它**（bin crate，
  锁住 leptos_macro / tachys / reactive_graph 等子 crate 的版本）。
- 估计：依赖约 150 个 crate；`view!` 宏展开的 hm-ui 本体 + `lto = true`、`codegen-units = 1` 的最终链接是峰值，
  预计单 rustc 2–3 GB（远低于 9.5 GB 上限）、首次 5–12 分钟；之后改 hm-ui 源码约 1–3 分钟（release 有 LTO）。
- 调试可用 `trunk build`（debug 档，不跑 wasm-opt，体积大很多，不用于量体积）。
- 若 wasm-opt 报特性校验错误（rustc 新版默认开了更多 wasm 特性），在 `index.html` 的 `data-wasm-opt-params` 里补
  相应 `--enable-*`（或临时换成 `--all-features` 对照）。
- 可选的静态检查：`CARGO_TARGET_DIR=/data/build/hm-ui-target heavy.sh cargo clippy --manifest-path crates/hm-ui/Cargo.toml --target wasm32-unknown-unknown -- -D warnings`。

### 3. 体积

```bash
cd /home/ubuntu/work/hm-wt/r7-wasm0b/crates/hm-ui
ls -l dist/*.wasm dist/*.js
gzip -9 -c dist/hm-ui-*_bg.wasm | wc -c     # gzip 后字节数
node tools/measure.mjs --sizes-only          # 同上，并给出 brotli 与预算判定
```

预算参考台账 §4.3：**wasm gz ≤ 600 KB ⚑**（估计 Leptos 基线 150–400 KB gz；serde_json 与 Leptos 自带的 server_fn
是主要变量）。

### 4. 帧耗时

用 `scripts/cascade-smoke` 同款 playwright-core（1.61.1）与 Chromium（本机 `~/.cache/ms-playwright/chromium-1228`），
仓库 node_modules 里没有 playwright-core，借审阅工具 D2 已装好的那份：

```bash
cd /home/ubuntu/work/hm-wt/r7-wasm0b
HM_PLAYWRIGHT_CORE=/data/build/hm-review-shots/D2/node_modules/playwright-core \
HM_CHROMIUM=$HOME/.cache/ms-playwright/chromium-1228/chrome-linux/chrome \
/home/ubuntu/work/hm-wt/heavy.sh node crates/hm-ui/tools/measure.mjs --runs 3 \
  --out /data/build/review-archive/hearthmate-2026-09-23/impl/r7/hm-ui-perf.json
```

- 每个场景（page × mode）开一个新上下文（1280×800、dpr 1、深色），等 `#hm-perf[data-state="done"]`（缺省 600 帧 +
  30 帧预热，约 10 秒 / 场景），读 apply / layout 统计、`window.__HM_MUT__`（running 期间的 DOM 变更记录数，
  不含打点节点）与 `window.__HM_BOOT__.initMs`（取胶水 JS + wasm + 编译实例化 + `main()` 同步部分）。
- 对照指标（台账 §5.1 批 4 ⚑）：**帧应用耗时 p95 ≤ 2 ms**；每帧 DOM 变更数 ≤ TS 版（TS 版需用同一 MutationObserver
  在 D2 的悬浮层场景上另量）。`rebuild` 模式是「整表重建」对照组，预期明显慢于 `fine`。
- 手动读法：打开 `http://<服务>/index.html?page=overlay&mode=fine&frames=600`，CDP / devtools 里
  `document.getElementById('hm-perf').dataset`。

### 5. 截图对拍（可选）

`?frames=0` 是静态页（不开帧驱动）。有 `window.__TAURI__` 替身时页面走 `get_state`，所以 D2 的
`mock/tauri-mock.js` + 场景数据可原样驱动 WASM 页面；对拍取元素截图（`#deck-panel`、`.status-hero`），因为 PoC 的面板
落位与 TS 的几何算法不同。

## 已知风险

- **`view!` 宏编译成本**：宏展开大时 rustc 慢、内存高（台账 §4.2 ⚑）。PoC 的宏量很小；正式实现要按页 / 面板拆模块，
  必要时拆 crate，控制单个 rustc 的峰值。
- **体积**：Leptos 0.8 CSR 仍链接 `server_fn`（browser 特性），靠 LTO + wasm-opt 剥；`serde_json` 约占几十 KB gz。
  超预算时先看 `twiggy top dist/*.wasm`。
- **API 版本漂移**：钉死 `=0.8.20`；wasm-bindgen 0.2.12x 起闭包改为 `ScopedClosure`、js-sys 大量泛型化，按记忆写的
  旧 API 不一定编得过——批 1 起随包附《hm-ui API 速查》。
- **依赖白名单**：本 PoC 没有 `wasm-bindgen-futures`，桥用 Promise 回调；批 1 建议补上（Leptos 已把它拉进依赖树，
  零体积成本），桥改 `async fn`。
- **帧反序列化**：现在的 Tauri 事件载荷是 JS 对象，PoC 先 `JSON.stringify` 再 `serde_json`；`mode=json` 量的是台账
  §4.3 计划中「每窗 Channel 传字节、wasm 内 `from_slice`」那一步的成本。

## 合入 hm-contract 之后

删除 `src/contract.rs`，`Cargo.toml` 加 `hm-contract = { path = "../hm-contract" }`，`AppStateLite` → `AppState`、
`OverlaySettings` → `AppSettings`（字段名一致）；`HealthVM` / `StatusFrame` 等宿主补上 `StatusVM.health` 后再对齐。
