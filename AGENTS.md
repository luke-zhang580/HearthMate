# HearthMate 本地构建

- Windows 下从仓库根目录用 `./scripts/cargo-shared.ps1` 代替 `cargo` 执行构建、测试和 xtask。参数分隔符写成 `'--'`。脚本沿用外部 `CARGO_TARGET_DIR`，并让本机同一登录会话内的构建等到上一次测试退出。
- 分支、工作树和代理共用缓存。不要按任务另建 `target`、传独立的 `--target-dir` 或设置单独的 `HM_UI_TARGET_DIR`。用 `cargo metadata` 返回的 `target_directory` 定位程序。
- 共享缓存还可能有其他项目的产物。不要对它做整库清理。临时下载和回放与编译缓存分开，结果写进对应测试或文档，只留必要的脱敏记录。
