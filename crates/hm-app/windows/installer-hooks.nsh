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
; （crates/hm-app/src/secrets.rs：keyring 3 windows-native，普通凭据，
; Target Name = <键>.<服务名 HearthMate>）。同一条件下逐条 CredDeleteW(…, CRED_TYPE_GENERIC=1, 0)；
; 条目不存在时 API 只返回失败（ERROR_NOT_FOUND），不影响卸载。凭据按用户存放：卸载程序以当前
; 用户身份运行时删的就是写入它们的那个账户的条目。

; C13（用户裁定 2026-10-10）：发布版保留 PDB（根 Cargo.toml [profile.release] 的 strip = "none" +
; debug = "line-tables-only"），装到与 hearthmate.exe 并列，崩溃堆栈经 dbghelp 解析出函数名与行号。
; 不走 bundle.resources：tauri-build 在 hm-app 的 build.rs 阶段就校验 / 拷贝资源，那时 exe 和 PDB 都还没链接。
;
; 源路径：由模板的 MAINBINARYSRCPATH（tauri-bundler 2.9.4 nsis/installer.nsi 的
; `!define MAINBINARYSRCPATH "{{main_binary_path}}"`，值是 nsis/mod.rs 的 settings.binary_path(main_binary)，
; 即 <cargo 产物目录>/hearthmate.exe）在编译期把 .exe 换成 .pdb 得到——与模板 `File "${MAINBINARYSRCPATH}"`
; 装 exe 用的是同一个目录，不依赖 installer.nsi 生成在哪（target/release/nsis/x64）、也不依赖 CARGO_TARGET_DIR /
; --target。本文件在模板里 !include 得比这些 !define 早，但宏体里的 ${...} 在 !insertmacro 处才展开
; （模板 utils.nsh 的宏同样引用后定义的 ${BUNDLEID}）。PDB 不在时 makensis 编译期就 !error，不出无 PDB 的包。
;
; 升级：/UPDATE（Tauri 更新器）不跑旧卸载器，File 默认覆盖同名文件；普通重装 / 升级先跑旧卸载器，
; 它会按下面 POSTUNINSTALL 删掉旧 PDB，再由本段写入新的。
!macro NSIS_HOOK_POSTINSTALL
  !searchreplace HM_PDB_SRCPATH "${MAINBINARYSRCPATH}" "${MAINBINARYNAME}.exe" "${MAINBINARYNAME}.pdb"
  !if "${HM_PDB_SRCPATH}" == "${MAINBINARYSRCPATH}"
    !error "C13：MAINBINARYSRCPATH（${MAINBINARYSRCPATH}）里找不到 ${MAINBINARYNAME}.exe，推不出 PDB 路径"
  !endif
  !if /FileExists "${HM_PDB_SRCPATH}"
  !else
    !error "C13：找不到 ${HM_PDB_SRCPATH}——发布档须 strip = none 且带 debug（见根 Cargo.toml [profile.release]）"
  !endif
  SetOutPath $INSTDIR
  File "${HM_PDB_SRCPATH}"
!macroend

; IR2-J-16：静默卸载（/S）不显示卸载页，复选框状态恒为 0——下面这段删除从没被任何门禁真正执行过。
; 给一个与复选框等价的命令行开关 /DELETEAPPDATA（CI 的 Windows 装卸步骤用它真跑一遍并断言结果，
; 管理员静默卸载也可以用）。在 PREUNINSTALL 里置位，模板自己的删除块（identifier 目录）与下面的
; POSTUNINSTALL 都据此生效；/UPDATE 升级照旧不删（两处都另判 $UpdateMode）。
;
; 已知限制（README「卸载与数据清理」同步写明）：按机器安装时卸载程序提权运行，标准用户以管理员凭据
; 「过肩提权」（OTS）卸载时，SetShellVarContext current 与凭据管理器都是**管理员账户**的——真正用过
; 应用的标准用户的 %APPDATA%\HearthMate 与四条 HearthMate 凭据不会被删，需在该用户下手动清理。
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
  ; C13：PDB 与 exe 同生同灭——不看 /UPDATE、不看复选框（模板删 exe 也是无条件的）。模板自己的
  ; `RMDir "$INSTDIR"` 在本钩子之前就执行过，那时 PDB 还在、目录删不掉，这里删完 PDB 再补一次（不带 /r，
  ; 只删空目录，语义同模板）。放在 POST 而不是 PRE：PRE 在模板的 CheckIfAppIsRunning 之前，应用若还开着且
  ; dbghelp 已打开过 PDB（抓过一次堆栈），那时删不掉。
  Delete "$INSTDIR\${MAINBINARYNAME}.pdb"
  ; C13 CI 首轮（3ca1fbe6）卸后只剩 uninstall.exe：NSIS 卸载器把自己拷到 %TEMP% 起子进程后不等它、直接退出
  ; （exehead/Main.c：CreateProcess 后 CloseHandle + ExitProcess），静默模式下子进程很快走到模板的
  ; `Delete "$INSTDIR\uninstall.exe"`，原进程映像此刻可能还没释放，Delete 失败且不重试，目录就留下了。
  ; 这里补删：每 100 ms 一次、最多约 5 s。_?= 就地运行（安装器重装路径 ExecWait 旧卸载器）时正在跑的就是它，
  ; 删不掉也不该删，跳过，不白等。
  ${If} $EXEPATH != "$INSTDIR\uninstall.exe"
    Push $R0
    StrCpy $R0 0
    ${Do}
      ${IfNot} ${FileExists} "$INSTDIR\uninstall.exe"
        ${ExitDo}
      ${EndIf}
      ${If} $R0 >= 50
        ${ExitDo}
      ${EndIf}
      Sleep 100
      Delete "$INSTDIR\uninstall.exe"
      IntOp $R0 $R0 + 1
    ${Loop}
    Pop $R0
  ${EndIf}
  RMDir "$INSTDIR"

  ; U14：应用发第一条系统通知前在 HKCU\Software\Classes\AppUserModelId\<identifier> 登记的通知来源
  ; （crates/hm-app/src/clipboard.rs 的 ensure_toast_aumid_registered）。与模板删开始菜单快捷方式同一条件：
  ; /UPDATE 升级不删，普通卸载删（不看「删除应用程序数据」复选框——它不是用户数据）。
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
  ${EndIf}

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
