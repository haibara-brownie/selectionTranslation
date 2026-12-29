; 管理员窗口取词助手随安装包一起放进安装目录，但不注册、不运行。
; 用户在「设置 → 通用」里点「安装」并确认 UAC 后才会启用。
; 本文件须保存为带 BOM 的 UTF-8。

!define ASSISTANT_SRC "${__FILEDIR__}\..\..\target\assistant"

; 最先执行的隐藏步骤，必须早于创建安装目录。
; 提权后新建的文件默认仍归当前用户所有，任何普通程序都能换掉助手的 EXE，再借它拿到
; 管理员权限。所以先把默认所有者改成 Administrators，已有的默认目录也一并收回。
; 助手启动前会核对这一点（trust.rs），这里没做好它就不肯运行。
Section "-ProtectInstallDir"
  System::Call 'kernel32::GetCurrentProcess() p .r0'
  System::Call 'advapi32::OpenProcessToken(p r0, i 0x88, *p .r1) i .r0' ; QUERY | ADJUST_DEFAULT
  System::Call 'advapi32::ConvertStringSidToSidW(w "S-1-5-32-544", *p .r2) i .r0'
  System::Call '*(p r2) p .r3'
  System::Call 'advapi32::SetTokenInformation(p r1, i 4, p r3, i ${NSIS_PTR_SIZE}) i .r0' ; TokenOwner
  ${If} $0 = 0
    DetailPrint "没能设置安装目录的所有者，管理员窗口取词助手可能无法使用。"
  ${EndIf}
  System::Free $3
  System::Call 'kernel32::LocalFree(p r2)'
  System::Call 'kernel32::CloseHandle(p r1)'
  ; 只动默认目录。用户自选的位置可能有别的文件，不改它的权限
  ${If} $INSTDIR == "$PROGRAMFILES64\seltrans"
  ${AndIf} ${FileExists} "$INSTDIR\*.*"
    nsExec::Exec '"$SYSDIR\icacls.exe" "$INSTDIR" /setowner *S-1-5-32-544 /T /C /Q'
    Pop $0
    nsExec::Exec '"$SYSDIR\icacls.exe" "$INSTDIR" /reset /T /C /Q'
    Pop $0
  ${EndIf}
SectionEnd

; 删除各账户指向本目录的登录与取词任务，再删助手文件。
; 任务由 seltrans-login.exe 逐个核对归属，不认识的不动。
!macro PurgeAssistantTasks
  ${If} ${FileExists} "$INSTDIR\seltrans-login.exe"
    ExecWait '"$INSTDIR\seltrans-login.exe" --purge' $0
    ${If} $0 <> 0
      DetailPrint "部分取词助手任务没有清理，请在「任务计划程序」里删除名称以 Seltrans 开头的任务。"
    ${EndIf}
  ${EndIf}
!macroend
!macro DeleteAssistantFiles
  nsis_tauri_utils::KillProcess "seltrans-assist.exe"
  Pop $0
  Sleep 300
  Delete "$INSTDIR\seltrans-assist.exe"
  Delete "$INSTDIR\seltrans-login.exe"
!macroend

; 0.3.5 及更早的安装包装在用户目录。两份并存会抢快捷键，自启项也指向旧的那份。
; 卸载命令来自普通用户可写的注册表，所以用普通权限运行，不能沿用安装程序的管理员权限。
!macro RemovePerUserInstall
  ReadRegStr $R0 HKCU "${UNINSTKEY}" "InstallLocation"
  StrCpy $R0 $R0 -1 1 ; 去掉两端引号
  ${If} $R0 != ""
  ${AndIf} $R0 != $INSTDIR
  ${AndIf} ${FileExists} "$R0\uninstall.exe"
    DetailPrint "正在移除旧版：$R0（个人设置会保留）"
    ReadRegStr $R1 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
    nsis_tauri_utils::RunAsUser "$R0\uninstall.exe" "/S"
    StrCpy $R2 0
    ${Do}
      Sleep 500
      IntOp $R2 $R2 + 1
      ReadRegStr $R3 HKCU "${UNINSTKEY}" "InstallLocation"
    ${LoopUntil} $R3 == ""
    ${OrIf} $R2 >= 40
    ${If} $R3 != ""
      DetailPrint "旧版没有移除，请在 Windows「已安装的应用」里手动卸载。"
    ${Else}
      ; 不然 .msi 安装包会照这条记录装回用户目录
      DeleteRegValue HKCU "${MANUPRODUCTKEY}" ""
      ; 原来开着开机自启，改为指向新位置
      ${If} $R1 != ""
        WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}" '"$INSTDIR\${MAINBINARYNAME}.exe" tray'
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsis_tauri_utils::KillProcess "seltrans-assist.exe"
  Pop $0
  Sleep 300
  SetOutPath $INSTDIR
  File "${ASSISTANT_SRC}\seltrans-assist.exe"
  File "${ASSISTANT_SRC}\seltrans-login.exe"
  !insertmacro RemovePerUserInstall
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; 先确认主程序已退出，免得用户在那一步取消时助手已经没了
  !insertmacro CheckIfAppIsRunning "${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  ; 平时卸载程序会先把自己复制到临时目录。仍在安装目录里，说明是安装包在升级前调用的。
  StrCpy $R9 0
  ${If} $UpdateMode = 1
    StrCpy $R9 1
  ${ElseIf} $EXEDIR == $INSTDIR
    StrCpy $R9 1
    ; 有取词任务才问。安装程序是 32 位的，要经 Sysnative 才看得到真正的 System32
    ${If} $PassiveMode <> 1
    ${AndIf} ${FileExists} "$WINDIR\Sysnative\Tasks\Seltrans Selection Reader - *"
      MessageBox MB_YESNO|MB_ICONQUESTION "是否保留管理员窗口取词助手？$\r$\n$\r$\n升级请选「是」，装好后可以继续使用。不再使用请选「否」。" /SD IDYES IDYES +2
      StrCpy $R9 0
    ${EndIf}
  ${EndIf}
  ${If} $R9 = 0
    !insertmacro PurgeAssistantTasks
  ${EndIf}
  !insertmacro DeleteAssistantFiles
  ${If} $INSTDIR == "$PROGRAMFILES64\seltrans"
    Delete "$INSTDIR\LICENSE" ; 部署脚本装的旧版留下的
  ${EndIf}
!macroend
