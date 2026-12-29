# 划词翻译 · Windows x64 本地验收

普通用户直接用 `-setup.exe` 或 `.msi` 安装包即可，取词助手已随包附带，在设置里点「安装」启用，不需要本文的部署脚本。本文供不用安装包、想逐个核对文件的人使用。两种装法的目录相同，不要混用：用安装包装过之后，升级和卸载也用安装包。

这是未签名的本地候选。仅在可信来源、可审阅文件和部署脚本的前提下使用。建议先在独立 Windows 10/11 x64 测试账户中验收。需要 WebView2 Runtime、Windows 任务计划程序，以及启用 UAC 分离令牌的同一管理员账户。标准用户借用另一管理员身份打开的窗口不支持，那属于另一个账户。不要关闭 UAC、SmartScreen、脚本执行策略或组织安全策略。

## 获取验收包

- 打开 GitHub Actions 的 CI，选择对应 `main` 提交。Windows x64 验收任务成功后，在 Artifacts 下载 `seltrans-windows-x64-<完整提交号>`，保留 14 天。0.3.5 及更早的 Release 安装包不包含这套助手。
- 也可在干净的 Windows x64 源码目录自行构建。使用普通权限、Node.js 24 x64、pnpm 11、Rustup、Visual Studio C++ 桌面开发工具、Windows SDK 和 CMake。依次运行 `rustup toolchain install --no-self-update`、`pnpm install --frozen-lockfile`、`pnpm build:windows`。构建产物在 `review/windows-x64`。重新构建前，保留好之前的包并使用空输出目录。
- 原生 MSVC 包含三个 EXE 和 LICENSE，WebView2 加载器已静态链接。macOS 上用 LLVM-MinGW 和 Rust 的 `x86_64-pc-windows-gnullvm` 目标运行 `LLVM_MINGW=/path/to/llvm-mingw sh review/build-windows.sh` 生成的包另带 WebView2Loader.dll。两种包都需要 WebView2 Runtime。
- 在包目录用普通 PowerShell 校验所有文件，发现差异就停止。请先确认来源和提交号。

```powershell
foreach ($line in Get-Content .\SHA256SUMS) {
    $hash, $file = $line -split '  ', 2
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $hash) { throw "Hash mismatch: $file" }
}
```

## 安装文件

1. 解压到独立目录，对照随包的 SHA256SUMS 和可信交付来源核对文件。散列不替代签名。检查 Deploy.ps1 内容及其中的固定散列。先从托盘退出正在运行的所有版本。
2. 若策略允许，在管理员身份的 **64 位 Windows PowerShell 5.1** 中切到此解压目录，先执行 `.\Deploy.ps1 -Action Install -WhatIf`，确认目标为系统 Program Files 下的 Seltrans。执行 `.\Deploy.ps1 -Action Install` 并按提示确认。该脚本仅安装三份 EXE、LICENSE 和随包提供的加载器（如有）到全新受保护目录。不会启动 GUI、写个人配置或自动注册登录任务。
3. 如组织禁止脚本，请由可信管理员按部署流程复制本包 Deploy.ps1 中列明的应用文件。安装目录及应用文件须由 Administrators 或 SYSTEM 拥有，只有这两者有修改权，普通用户为读取和执行。禁止链接、用户可写目录或父目录的非受信写权限。不要改整个 Program Files 的 ACL。
4. 关闭管理员终端。通过资源管理器以普通权限打开已安装的 seltrans.exe。也可以在普通 PowerShell 执行 `& "$env:ProgramFiles\Seltrans\seltrans.exe" tray`。从管理员终端启动时，主程序会自动换成普通权限重新打开。关闭了 UAC 的系统没有普通权限可换，主程序直接运行，本身就能读取管理员窗口，不需要助手。

## 安装助手与使用

- 打开设置 → 通用 → 管理员窗口取词助手 → 安装。阅读作用范围后继续，核对 UAC 中的 seltrans-login.exe 来自已验证的安装目录，再核对 Windows 确认框中的账户和路径。取消不注册。授权工具会退出，不常驻。
- 安装后当前会话立即尝试连接。看到「已安装」「运行中」后，在同账户管理员应用中选中非敏感文字，按原翻译快捷键，默认 Alt+Shift+T。主程序按当前供应商和模型翻译，助手只处理前台的管理员窗口，先读 UI Automation 选区，读不到时按「取词方式」模拟复制并还原剪贴板。选「仅 UI Automation」则完全不碰剪贴板。命令行窗口只发 Ctrl+Insert，不会中断命令。密码、锁屏、安全桌面、权限不明及失焦时停止取词，不会使用旧剪贴板。必要时自行复制并预览确认。
- 下次本人登录时由可见的 Seltrans Login 任务启动普通权限托盘，再由其连接同账户的 Seltrans Selection Reader 按需任务。任务名称带当前用户 SID，均为交互式登录令牌，不保存密码。正常恢复路径不会主动调用 UAC。组织策略限制时会降级。无需再勾选「单独启动托盘」，它是原有的独立选项，不随助手变化。
- 助手不设运行时限。「本次暂停」只停止当前连接，重新连接、重新打开应用或下一次登录均可恢复。退出应用即停止助手。取词一次超时为 2.5 秒。超时或热键被占用时检查状态并点「重新连接」。
- 改键前先暂停。支持含 Alt 或 Ctrl 的字母、数字或 F1–F11 组合，可叠加 Shift 或 Win。改键、任务缺失或禁用时点「修复」并确认 UAC。不会移除或改写无法核验身份的同名任务。

## 升级和卸载

- 升级前退出所有会话的程序。用新包执行 `.\Deploy.ps1 -Action Upgrade`，原目录会保留在同级备份位置。新文件经过核验后接替相同安装路径。重新启动检查状态，旧的单次授权版需要首次开启，任务版一般可复用已授权的任务。不要从备份目录启用助手。
- 卸载助手请在设置中点击「卸载」并确认。删除本账户的两项任务，停止当前助手，保留程序和个人设置。中途取消则保持原样。已有其他独立自启方式不受影响。
- 若无法打开 GUI，在同一账户管理员 PowerShell 中从已验证的安装位置运行 `& "$env:ProgramFiles\Seltrans\seltrans-login.exe" --uninstall-login`，核对提示后确认。该命令只清理本账户的匹配任务。若程序文件受损，请先恢复可信安装，再卸载。
- 卸载前，所有使用者应分别在设置中卸载助手并退出。若本人还曾单独开启托盘自启，可在退出前自行关闭。使用与当前安装匹配的包执行 `.\Deploy.ps1 -Action Uninstall`。遇到其他账户的登录任务、运行中的应用、内容不符或额外文件时停止。不会删除个人配置或日志。
