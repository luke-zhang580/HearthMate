; HearthMate 的 NSIS 安装器钩子（tauri.conf.json → bundle.windows.nsis.installerHooks）。
;
; F2-17：Tauri 模板（tauri-bundler nsis/installer.nsi 的卸载段）在勾选「删除应用程序数据」时
; 只删 identifier 目录（$APPDATA\com.hearthmate.app、$LOCALAPPDATA\com.hearthmate.app）。
; 而 HearthMate 的用户数据按 productName 落在 %APPDATA%\HearthMate（与 Electron 时代同一处，
; 见 crates/hm-app/src/paths.rs）：战绩、卡库缓存、卡图缓存、备份、设置、日志全在这里，
; 模板一个不删。这里在同一条件下（勾选且不是 /UPDATE 升级）补删它。
;
; 模板在删 identifier 目录前已 SetShellVarContext current，$APPDATA 指当前用户的漫游目录；
; 本钩子再设一次，不依赖模板内部顺序。

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$APPDATA\HearthMate"
  ${EndIf}
!macroend
