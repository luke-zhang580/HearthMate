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
;
; IR-D-24：OBS 密码、Twitch OAuth 令牌、覆盖页 token 不在数据目录里，而在 Windows 凭据管理器
; （crates/hm-app/src/integrations/secrets.rs：keyring 3 windows-native，普通凭据，
; Target Name = <键>.<服务名 HearthMate>）。同一条件下逐条 CredDeleteW(…, CRED_TYPE_GENERIC=1, 0)；
; 条目不存在时 API 只返回失败（ERROR_NOT_FOUND），不影响卸载。凭据按用户存放：卸载程序以当前
; 用户身份运行时删的就是写入它们的那个账户的条目。

; IR2-J-16：静默卸载（/S）不显示卸载页，复选框状态恒为 0——下面这段删除从没被任何门禁真正执行过。
; 给一个与复选框等价的命令行开关 /DELETEAPPDATA（CI 的 Windows 装卸步骤用它真跑一遍并断言结果，
; 管理员静默卸载也可以用）。在 PREUNINSTALL 里置位，模板自己的删除块（identifier 目录）与下面的
; POSTUNINSTALL 都据此生效；/UPDATE 升级照旧不删（两处都另判 $UpdateMode）。
;
; 已知限制（README「卸载与数据清理」同步写明）：按机器安装时卸载程序提权运行，标准用户以管理员凭据
; 「过肩提权」（OTS）卸载时，SetShellVarContext current 与凭据管理器都是**管理员账户**的——真正用过
; 应用的标准用户的 %APPDATA%\HearthMate 与三条凭据不会被删，需在该用户下手动清理。
!macro NSIS_HOOK_PREUNINSTALL
  Push $R0
  ClearErrors
  ${GetOptions} $CMDLINE "/DELETEAPPDATA" $R0
  ${IfNot} ${Errors}
    StrCpy $DeleteAppDataCheckboxState 1
  ${EndIf}
  Pop $R0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$APPDATA\HearthMate"
    System::Call 'advapi32::CredDeleteW(w "twitchOauth.HearthMate", i 1, i 0)'
    System::Call 'advapi32::CredDeleteW(w "twitchRefresh.HearthMate", i 1, i 0)'
    System::Call 'advapi32::CredDeleteW(w "obsPassword.HearthMate", i 1, i 0)'
    System::Call 'advapi32::CredDeleteW(w "httpOverlayToken.HearthMate", i 1, i 0)'
  ${EndIf}
!macroend
