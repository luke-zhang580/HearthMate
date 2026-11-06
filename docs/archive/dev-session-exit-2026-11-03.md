# 开发会话退出 101：原因与修复（2026-11-03）

> **归档，只读。** 2026-11-06 从 `docs/` 移入 `docs/archive/`。结论：开发会话以退出码 101 结束，是 `Cargo.lock` 未同步时 `--locked` 构建失败、而 Tauri CLI 没有把它识别为编译失败所致，不是原生堆损坏；`heap-debugger.cpp` 与 `start-dev.ps1` 已改为构建失败后监听器继续等待。锁文件修正后若没有自动重编译，保存一个被监听的源码文件或重启开发环境。

## 现场与复现

截图对应会话 `target/dev-sessions/20261103-213717-ea6b7f0f`。时间均为北京时间。

- 21:37 启动，21:45 的源码修改曾正常触发重编译和重启；21:48:25 日志追赶完成。
- 22:20:15，工作区和 `hm-app` 的 `Cargo.toml` 增加 `semver` 依赖，根 `Cargo.lock` 尚未同步。日志随后记录 `hm-app/Cargo.toml changed. Rebuilding application...`。
- Tauri 热重编译会先结束旧应用，再执行诊断 runner。其内部 `cargo build --locked` 因锁文件不一致返回 101，尚未启动新应用。
- `stderr.log` 最后是 `cannot update the lock file ... because --locked was passed`。该会话没有生成 `fault-*.dmp`；`debugger-status.json` 还停在 21:45 的 `running-with-debug-heap`，属于旧状态，不能作为退出时仍运行的证据。
- 现场运行 `cargo build -p hm-app --locked --offline`，同样返回 101，确认无须网络或真实对局即可复现。

这次弹窗由构建失败引起，没有证据表明是新的原生堆损坏或游戏日志处理崩溃。

## 为什么会结束整个开发会话

本机 `tauri-cli 2.11.5` 的 [desktop::run_dev](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-cli/src/interface/rust/desktop.rs) 仅在退出码为 101 且最后一行 stderr 包含 `could not compile` 时分类为编译失败。
Cargo 的锁文件错误没有这个尾行，因而被分类为普通退出；[on_app_exit](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-cli/src/dev.rs) 随后结束 CLI。外层 PowerShell 看到非零退出码而弹窗。

## 修复范围

- 根 `Cargo.lock` 仅增加 `hm-app -> semver` 关系，复用已锁定版本，没有升级外部包。
- `heap-debugger.cpp` 在构建开始/失败时分别写入 `building` / `build-failed`，清除上次运行遗留的阶段状态。
- 仅当 Cargo 构建阶段返回 101 时，追加 Tauri 能识别的失败摘要；原始诊断和退出码保留，监听器继续等待后续源码修正。应用进程自身返回 101 不走这条分支。
- `start-dev.ps1` 的异常处理保留原始退出码，不再把所有错误覆写成 1。

保留 `--locked` 和原生堆诊断，不自动更新依赖、不启动旧二进制掩盖构建失败。热重编译仍遵循 Tauri 先停止旧应用的行为；此修复保证构建失败后监听器可以恢复，不保证失败期间窗口继续存在。根锁文件修正后若尚无重编译，应保存一个被监听的源码文件或重新启动开发环境。

## 回归证据

入口：`powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/windows/heap-debugger.Tests.ps1`。隔离 fixture 仅使用本地依赖，实际调用本机 Cargo、Tauri CLI、MSVC 和 Windows 调试器。

- 旧 runner：`target/heap-debugger-tests/6db64cba414142f3a740b78b0f32d5bb`，锁文件场景按预期失败，Tauri 监听器提前退出，原始 Cargo 错误与现场相同。
- 修复 runner：`target/heap-debugger-tests/a59de5662eb04613a260c69940d727bf`，锁文件不一致与 Rust 语法错误两个场景通过；各自验证构建失败后监听器存活、状态更新、失败时未启动应用、修正后同一 Tauri 进程运行新程序，以及应用退出 101 仍正确传播。
- 首轮修复回归 `2cc3f3be72604b7e86d08ea115089f4b` 因 PowerShell 5.1 未保留进程句柄而读不到退出码，不能计为通过；测试驱动保留句柄后重跑通过。其调试器记录已显示应用退出 101。
- 当前 Windows 目标 `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1` 通过。未限定平台的离线 metadata 因本机没有 Android 依赖缓存而失败；不是 Windows 构建失败，也不将它记作通过。

## 真实开发版本验收

会话 `target/dev-sessions/20261103-222546-72b6b820`：重新执行 `build-ui --dev`、`stage-tauri`、`verify-bundle` 和 `--locked` 宿主构建后成功启动。期间工作区其它修改触发过一次正常热重编译，最终 22:26:48 启动的实例 PID 为 8956。

- 单个 HearthMate 主窗口，`Responding=True`；Windows 窗口检查实际显示状态页，随后观察到用户切至卡组库且内容正常加载。测试点击遇到用户输入提示后未继续干扰操作。
- 本地服务 `http://127.0.0.1:1430/` 返回 200，主窗 Channel 状态流已建立，卡库加载 36,390 张。
- 22:28:53 完成 26 局、66,452,652 字节历史日志追赶，续读偏移 87,859,356。
- 原生调试器保持 `running-with-debug-heap`；本次日志无 panic、CAPTURE 或 fatal 转储。原有日志解析告警仍可见，不把它们报告为零告警。
- 炉石当前未运行，UI 明确显示内存未附加，未声称通过实时对局或内存连接验收。
- PowerShell 两份脚本语法检查及 `git diff --check` 通过。

工作区同时存在其它审阅修改，本次修复不代表那些修改已全部通过回归。没有进行整体提交，以免把其它在途修改混入本次修复。
