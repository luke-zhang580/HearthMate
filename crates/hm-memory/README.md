# HmReader（Rust 内存侧车）

HearthMate 的只读内存读取库 + 侧车二进制。读的是日志拿不到的信息：当前场景、天梯段位、战棋分、
竞技场三选一与权威牌集、悬停卡、对局中的拼装界面候选、战棋商店、可用部落，以及炉石窗口矩形 / DPI /
前台状态。

**两种用法**（REVIEW §3.1）：

- **应用本体（lib）**：`hm-app::memory` 在进程内 OS 线程里直接调本 crate 的
  `runner::App` / `WindowTracker`，**不 spawn 子进程**，安装包也不带 `HmReader.exe`。
- **外部工具（bin `HmReader`）**：独立进程，stdout 逐行输出 JSON（协议见 `docs/侧车协议v2.md`，
  逐字节不变）。Electron 版曾以子进程方式消费它，该实现是原 TS
  `src/main/memoryReader.ts`（`git show dab45be:src/main/memoryReader.ts`）；主线上没有 bin 的消费者。

**边界**：只做 `OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION)` + `ReadProcessMemory`
（读进程创建时间时另开一个只带 `PROCESS_QUERY_LIMITED_INFORMATION` 的句柄），
不注入、不写内存、不创建远程线程、不调用游戏内函数。交叉编译产物的导入表可自证：
`x86_64-w64-mingw32-objdump -p HmReader.exe` 里只有 kernel32 / psapi / user32 / dwmapi /
version / shell32 的读类符号（shell32 只有判独占全屏用的 `SHQueryUserNotificationState`），
没有 `WriteProcessMemory` / `VirtualAllocEx` / `CreateRemoteThread`。

本目录取代了原 `sidecar/HmReader.cs`（C#，2026-09-19 删除），并于同日由仓库根的
`sidecar-rs/` 迁入 Cargo 工作区（`crates/hm-memory`，保留 bin 名 `HmReader`）。算法沿用
[unityspy](https://github.com/hackf5/unityspy)（MIT）的 AssemblyImageFactory / MonoLibraryOffsets，
竞技场读取参考 Zero to Heroes 以 MIT 开源的 [unity-spy-.net4.5](https://github.com/Zero-to-Heroes/unity-spy-.net4.5)
中 `HearthstoneLib/ArenaInfoReader` 的游戏字段路径与偏移值，为独立 Rust 实现，不包含 Firestone 应用本体代码。
另两处参照（都只对照字段路径与读取顺序，代码同为独立实现，未逐行移植）：对局中的拼装界面读取
（`hs/assemble.rs`）对照 [Hearthstone Deck Tracker](https://github.com/HearthSim/Hearthstone-Deck-Tracker) v1.59.8 的
`AssembleStateWatcher` / `GetAssembleChoice`；`hs.rs` 里若干游戏对象字段路径（如 `m_entityDef.m_cardIdInternal`、
`m_netCache.valueSlots`）参照 HearthSim 的 HearthMirror。**HDT 源码公开但未附开源许可证**（仓库 README：
「Copyright © HearthSim. All Rights Reserved.」，2026-11-07 查）；HearthMirror 的 HearthSim 仓库 2026-11-07 查已不可访问
（404），许可证无法核对——二者与 Firestone 同列为没有可用开源许可的参照来源，使用限于开发者自用（ROADMAP §4 D26，见 `NOTICE` 的「用途声明」）。
来源与许可全文见根目录 `NOTICE`（第 4、5 节）、`THIRD-PARTY-NOTICES.txt`。

## 架构

| 模块              | 职责                                                                                                     |
| ----------------- | -------------------------------------------------------------------------------------------------------- |
| `lib.rs`          | crate 根：声明各模块，导出 `Reader`、`Mem`、`MonoOffsets` / `OffsetsTable`、协议结构与 `WindowTracker`   |
| `mem.rs`          | `Mem` trait（读满才算成功）+ 测试用 `FakeMem`；上层全部泛型于它，因此可在 Linux 上跑用例                 |
| `proc.rs`         | 进程定位（Toolhelp 快照 + 8 s 存活 + 有顶层窗口）、模块枚举、RPM 封装、Unity 版本探测                    |
| `pe.rs`           | PE32+ 导出表解析，定位 `mono_get_root_domain`（纯读，不调用）                                            |
| `mono.rs`         | 根域、程序集链、`class_cache` 扫描、字段偏移试探、静态区、MonoString / List / 泛型定义                   |
| `hs.rs`           | 炉石语义层：SceneMgr、NetCache（段位 / 战棋分）、DraftDisplay / DraftManager、悬停、商店、部落           |
| `hs/assemble.rs`  | 对局中的拼装界面：`AssembleUIManager` → `ChoiceState` 候选实体与标签、已选、指向的半卡；整组前后复核     |
| `window.rs`       | 协议 §3 的 `hsWindow`：矩形、显示器、DPI、前台、最小化、mode 判定                                        |
| `offsets.rs`      | 偏移表加载（内嵌 / `--offsets`）与按 Unity 版本选表                                                      |
| `protocol.rs`     | hello 与 frame 的 serde 结构；v1 字段的名称、顺序、出现条件与 v1 逐字一致                                |
| `sched.rs`        | 采样节奏、变化检测、`offsets-suspect` 计数、退避                                                         |
| `runner.rs`       | 附着状态机（对应 v1 `Snapshot.Capture`）与排程事实 `SampleFacts`，侧车与 hm-app 的进程内读取线程共用；附着与扫表的诊断经 `App::diagnostics` 交给调用方 |
| `runner/sidecar.rs` | 侧车主循环：命令行、stdout 逐行 JSON（首行握手，之后是快照帧）、stderr 诊断、stdin 收到 `exit` 或 EOF 即退出；宿主进程内不走这里 |
| `bin/HmReader.rs` | 可执行入口，只调用 `runner::sidecar::main`                                                               |

Win32 调用只存在于 `proc.rs` 与 `window.rs` 的 `#[cfg(windows)]` 分支；非 Windows 有占位实现，
`cargo test` / `cargo build` 在开发机上可跑，侧车会稳定输出未附着帧。

## 构建

```bash
# Windows（发布口径）
rustup target add x86_64-pc-windows-msvc
cargo xtask build-sidecar --out-dir build/sidecar-dist

# Linux / macOS 交叉编译（需 mingw-w64）
rustup target add x86_64-pc-windows-gnu
cargo xtask build-sidecar --out-dir build/sidecar-dist

# 仅编译 / 仅跑用例（工作区成员，加 -p 免得把 hm-app 一起编）
cargo build -p hm-memory --release --target x86_64-pc-windows-gnu
cargo test -p hm-memory
```

`cargo xtask build-sidecar`（`xtask/src/tasks/build_sidecar.rs`；JS 版 `scripts/build-sidecar.mjs` 已随 de-npm 删除，
参数与指纹算法照旧：`--out-dir` 缺省 `build/sidecar-dist`，`--target <triple>` 可指定目标；Windows 优先 msvc、缺工具链回落 gnu）发布不可变产物 `HmReader.<sha256 前 16 位>.exe` 与 `current.json`
（`file` / `sourceHash` / `buildHash` / `binaryHash`），供外部工具与 `windows-verify.yml` 的证据产物使用；
`current.json` 在仓库内没有消费者（`dab45be` 里 `src/main/memoryReader.ts` 的 `resolveSidecarManifest` 曾对产物名与哈希前缀做硬校验，
格式因此保持不变，不要手工改名）。低配开发机可用 `HEARTHMATE_CARGO_JOBS=2` 限制 cargo 并行度。

## 命令行

```
HmReader [--offsets <path>] [--once]
  --offsets  用外部 JSON 偏移表覆盖内嵌表
  --once     只输出握手与一帧快照后退出（诊断用）
```

另有 `--version`（`-V`）打印侧车版本、`--help`（`-h`）打印用法，打印完以 0 退出；未知参数或 `--offsets`
缺路径时在 stderr 报错、以退出码 2 退出。`--offsets` 指向的表读不了或校验不过（JSON 坏、`schema` / `entries` 不合规、
缺键、偏移值超出 0–0x10000、`TypeDefinitionFieldSize` 为 0）不算致命：stderr 打一行原因后回落内嵌表，握手行的
`offsetsSource` 仍是 `embedded`。

stdin 收到 `exit` 或 EOF 即退出——父进程崩溃时不会留下孤儿进程。

## 二进制的输出协议

完整规格见 `docs/侧车协议v2.md`。要点：

- 首行握手：`{"ok":true,"hello":true,"sidecarVersion":…,"offsetsSchema":"unity2019-22/v2",
"capabilities":[…,"hsWindow","assemble"],"impl":"rust","offsetsSource":"embedded|file:<path>"}`。
  消费方应要求 `offsetsSchema` 以 `unity2019-22/` 开头（归档的 Node 端即如此，不符则判协议不兼容并杀掉侧车）。
- 帧：v1 字段（`ok/attached/pid/module/assemblies/assemblyCSharp/classCount/scene/rank/
bgRating/arenaMiss/arenaDraft/hoverCard/bgShop/bgRaces/l3note/diag`）名称、类型、出现条件不变；
  新增可选 `bgDuosRating`、诊断串 `netMiss` / `hoverMiss`、拼装界面 `assemble` / `assembleMiss` 与 `hsWindow`。
- 拼装界面只在对局场景（`scene=4`）读。`assemble` = 可见、未遮蔽的我方界面，整组候选前后复核一致；
  两者都没有 = 界面没开 / 被遮蔽 / 是对方的；只有 `assembleMiss` = 没读成（类或字段缺失、读中变化
  `assemble:changed` / `assemble:choicesChanged`、探针预算耗尽 `assemble:budget` 等），不能当成界面已关。
  悬停链路断了只丢 `hovered`，候选照发，同帧带 `assembleMiss: "assemble:hover:<步骤>"`。
- 节奏：完整帧按 v1——疑点 5 s＞选秀 / 悬停 / 拼装界面热态 200 ms＞附着且有关键数据 1 s＞默认 2 s
  （默认周期即协议要求的 2 s 心跳）。拼装界面开着，或对局中过了可见性关口却没读成，都算热态；
  `assemble:class` / `assemble:instanceField` / `assemble:instance` / `assemble:visibility` 这四种读取器自身的缺失
  不算（`hs/assemble.rs` 的 `assemble_miss_while_shown`）。
  `hsWindow` 附着后每 150 ms 采样，只在 `present/frame/client/foreground/minimized/mode` 任一变化时发帧。
- **窗口变化帧会带上最近一次完整帧的 v1 字段**（一次性的 `diag` 不重复带）。
  归档的 Node 端 `lineToMemState` 是「整行替换状态」，
  只发 `hsWindow` 的稀疏帧会把 `scene`/`rank` 抹掉；重复已知值对这类消费方是幂等的。
- 诊断：连续 10 次「已附着但关键读取全空」时在该帧附 `"diag":"offsets-suspect"`，只发一次，
  任一关键字段恢复或脱离进程即复位。炉石进程在、但 `OpenProcess` 被拒或句柄被剥掉读权限时，每个未附着帧都带
  `"diag":"access-denied"`（v2 新增），直到能重新打开为止；两种取值的处理方式不同，见 `docs/侧车协议v2.md` §3。

## 偏移表

`offsets/unity-mono-x64.json`，编译期以 `include_str!` 内嵌，`HmReader` 的 `--offsets <path>` 可整表覆盖；
应用本体（`hm-app::memory`）恒用内嵌表，没有覆盖入口（`docs/侧车协议v2.md` §5）。

```json
{
  "schema": "unity2019-22/v2",
  "entries": [
    {
      "unityVersionPrefix": "2022.",
      "arch": "x64",
      "offsets": { "AssemblyImage": "0x60", "…": "…" }
    }
  ]
}
```

- 偏移值可写十进制数字或 `"0x4d0"` 十六进制串；键名与原 `HmReader.cs` 的 `MonoOffsets`
  常量一一对应（`AssemblyImage`、`ReferencedAssemblies`、`ImageClassCache`、`HashTableSize`、
  `HashTableTable`、`TypeDefinitionFieldSize`、`TypeDefinitionParent`、`TypeDefinitionName`、
  `TypeDefinitionNamespace`、`TypeDefinitionVTableSize`、`TypeDefinitionFields`、
  `TypeDefinitionRuntimeInfo`、`TypeDefinitionFieldCount`、`TypeDefinitionNextClassCache`、
  `TypeDefinitionRuntimeInfoDomainVTables`、`VTable`）。
- 选表：读 `UnityPlayer.dll` 的版本资源得到 `"2022.3.20"` 形式的版本号，取匹配的**最长**
  `unityVersionPrefix`；读不到版本或无匹配时，按表内顺序依次试（等价于 v1 的「先 2021/2022
  再 2019/2020」）。侧车每次附着都在 stderr 打一行 `attached pid=… unity=… offsets=…`：`unity=?` 表示
  没读到版本，`offsets=` 后面是命中的前缀，按表序试时是 `fallback×<条数>`。

**更新流程**：炉石升级 Unity 后，① 用 `HmReader --offsets` 指向改好的表现场验证（验证本身不必重新发版；先看握手行的 `offsetsSource`
是不是 `file:<path>`，是 `embedded` 说明这张表没加载上）；② 验证通过后把条目并回 `offsets/unity-mono-x64.json`，
应用本体要等带新表的版本发布才用得上；③ 若结构语义变了（不只是数值），
`schema` 升位（改的是 `offsets/unity-mono-x64.json` 的 `schema` 字段，握手行的 `offsetsSchema` 就取自它；
`offsets.rs` 的 `EMBEDDED_SCHEMA` 只在测试里编译、给门禁用例作对照，要跟着改成同一个值），并在 `docs/侧车协议v2.md` 登记——外部消费方按
`offsetsSchema` 前缀判兼容。主线上已无需同步的 TS 常量（原 `SIDECAR_OFFSETS_FAMILY` 随
`src/main/memoryReader.ts` 删除，`git show dab45be:src/main/memoryReader.ts` 可取）。

## 测试

`cargo test` 全部在 host 上跑（无 Win32）：协议向量（抄自原 TS `src/main/test/memoryReader.test.ts`，`git show dab45be:src/main/test/memoryReader.test.ts` 可取）、
偏移表加载与选表、PE 导出表（合成 PE 夹具）、rip 相对地址解码、Mono 对象图（合成堆：类表、
静态区、MonoString、List、NetCache 字典、竞技场三选一与牌集、悬停 / 商店 / 部落、拼装界面的候选、
按钮映射、读中变化与预算耗尽）、`hsWindow` 的 mode 判定与矩形范围校验、采样节奏（含拼装热态）、
类表复用判定与变化检测（时间注入）、附着失败的分类（`OpenProcess` 被拒与句柄被剥权都报 `access-denied`）、
pid 查找不打开进程的源码守卫、侧车的命令行解析与窗口变化帧。

## 待真机复验（Windows + 炉石）

开发机没有 Windows 和炉石，以下各项在开发机上只做了编译与纯函数验证，要在真机上逐项复验。真机上的做法与结果记在
`docs/Windows真机验收计划-2026-10-11.md`：第 1–5 项对应 4.1-1～4.1-5，第 6–9 项依次对应 4.2-3、4.2-6、4.2-4、4.2-7，
第 10 项对应 4.1-7；第 4 项里 `assemble` 的验收状态见 `docs/ROADMAP.md` §3.14。进展以那两处为准，本节不记结果。

1. **进程附着**：战网启动期（闪屏 8 s 内）不附着；`Hearthstone.exe` 多开时选中正确进程；
   退出游戏后 `attached` 回落且不泄漏句柄。
2. **PE / 根域**：`mono_get_root_domain` 能在真实 `mono-2.0-bdwgc.dll` 中找到，rip 相对解码得到
   非空根域；`Assembly-CSharp` image 命中，`assemblies` 数量合理。
3. **偏移选表**：`UnityPlayer.dll` 版本资源能读出（stderr 的 `unity=` 不是 `?`），命中的条目与
   实际布局一致；`classCount` 非 0 且 `SceneMgr` 在表内。
4. **逐项读取**：`scene`（各场景枚举值）、`rank`（标准 / 狂野、传奇名次）、`bgRating`、
   `arenaDraft.choices` / `packages` / `packagePopup` / `undergroundActive` / `decks`（普通与地下）、
   `hoverCard`、`bgShop`、`bgRaces` —— 与 v1 的 C# 侧车输出逐字段对拍；`assemble`（v1 没有）对照游戏内
   拼装界面：候选顺序、已选、指向的半卡（前半 / 后半按钮），遮蔽与对方界面不出候选，首次拼装时
   `AssembleUIManager` 晚加载也能在 30 s 内读到。
5. **诊断**：偏移不匹配时 10 轮后出现一次 `offsets-suspect`；`arenaMiss` / `l3note` / `netMiss` / `hoverMiss` /
   `assembleMiss` 串可读。
6. **窗口跟踪**：`hsWindow.frame` / `client` 与实际窗口一致（物理像素）；移动 / 缩放 / 换显示器时
   150 ms 内出帧且静止时不刷帧。
7. **DPI**：125% / 150% / 多显示器混合缩放下 `dpi` 与 `client` 均为物理像素；`hm-app` 的首页「系统状态」按炉石
   窗口 DPI 换算成 DIP，悬浮层跟窗直接按物理像素贴合（IR-D-23），换到缩放不同的屏上也不偏移。
8. **mode 判定**：窗口化 → `windowed`；无边框全屏 → `borderless`；独占全屏 → `fullscreen`
   （判据是炉石在前台且 `SHQueryUserNotificationState == QUNS_RUNNING_D3D_FULL_SCREEN`，IR-D-28）；
   最小化 → `minimized:true`；无边框炉石切到另一个虚拟桌面（DWM cloaked）→ `mode:"unknown"`、
   `minimized:true`（看不见，悬浮层收起），不得判成 `fullscreen`。
9. **前台状态**：切到别的窗口后 `foreground:false` 在 150 ms 内到达；Alt-Tab 往返不抖动。
10. **收尾**（仅 bin）：stdin 写 `exit` 后进程 0 退出；父进程被杀时侧车随 EOF 退出，不留孤儿。
