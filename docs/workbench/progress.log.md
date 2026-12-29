# 进度日志（滚动）

格式：`- [时间] 环节 | 做了什么(产物/结论) | 下一步`
一行一条，不粘贴产物内容。超约 300 行时把本月之前的条目挪进 `progress.YYYY-MM.log.md`。

---

- [2026-08-20 12:36] 环境 | 在 Arch 工作站接入个人技能库(agents-config)，装 Claude + Codex 两条通道，适配块落 CLAUDE.local.md，体检干净 | 切工作台为入库模式
- [2026-08-20 12:36] 环境 | 工作台从 `.scratch/`(本地)切到 `docs/workbench/`(入库)，为 Arch ↔ Mac 接续开发同步过程状态；占用锁仍留本地 `.worktrees/.claims/` | push 后到 Mac 上 pull
- [2026-08-20 12:36] 交接 | 代码侧最新为 26e6d07(修 Windows 编译：0600 权限是 Unix 专属)，之前两提交完成三平台打包与版本 0.2.0 | Mac 上先跑 install-skills + /setup-adapter 再继续
- [2026-08-20 18:00] 环境 | Mac 侧装 rustc 1.97.1(aarch64-apple-darwin)，mac 分支**首次原生编译通过**；注意本机没有 gtk4，所有 cargo 命令要带 `--exclude seltrans` | 见 cross-platform-ready/progress.log.md
- [2026-08-20 18:00] 定级 | 「三平台可用」定为重度，走 HEAVY；规格与 13 张票入库 `cross-platform-ready/` | 12 张 done，只剩 T-12
- [2026-08-20 18:00] 修 bug | mac 真机跑出 4 个只有运行时才暴露的缺陷：启动即 abort(缺 global-shortcut 插件注册)、常驻后首次触发开空弹窗、取词一次触发跑两遍、托盘模式关设置窗口整个程序退出 | **后三个都影响 Linux**，见 T-12
- [2026-08-20 18:00] 功能 | 快捷键改默认值并做成可配置(T-07)、Windows 加 UIA 取词(T-06)、下拉全部改自绘并挂 body 做浮层、动效四项、README 三平台化 | Linux 侧全部待回归
- [2026-08-20 18:00] 图标 | 新图标在 22px 托盘尺寸下字形糊掉，补了 `data/tray-small.svg` 供 Linux 托盘 22/32 档用，单色版重做 | Arch 上要肉眼确认托盘观感
- [2026-08-20 18:00] 交接 | 代码侧最新 ea36869；检查全绿(fmt/clippy -D warnings/33 测试/pnpm build/Windows 目标 0 问题) | **Arch 上先做 T-12，清单已可直接执行**
- [2026-08-20 18:40] 发布 | 版本号三处对齐到 0.3.0；**只在本机打了 macOS 包**（.app + .dmg，arm64，5MB），没打 tag、没走发版 CI、其他平台不发布 | 要发正式版先过 T-12
- [2026-08-20 18:40] 修 CI | 上一次 push 把 ci.yml 弄挂了：python 切片 end<start 把 tray.rs 的 Linux 段复制了一遍，加一处 dead_code。mac 上发现不了（那段是 cfg(linux)，本机不编译）。已修并绿 | 教训：改编不了的代码前先用 rustfmt 验结构 + /tmp 壳子做交叉检查
- [2026-08-20 18:40] 文档 | README 加三张截图（弹窗/风格下拉/设置页），用 screencapture -o -l <windowid> 只截窗口带 alpha，GitHub 浅深两种主题都验过 | —
- [2026-08-20 18:45] 交接 | **T-13（首次使用提示）做到一半**：后端全完成但前端还没用（字段惰性，不影响现有行为），前端只抽出了 ui/lib/keys.ts | **剩余三处都在前端，T-13 票里写了逐步骤的接续说明**
- [2026-08-20 21:22] 回归 | **T-12 Linux 回归九条全过**（真机 niri）：常驻首次触发、单次取词、关设置不掉托盘、niri 摆位、自绘下拉、动效、托盘图标、快捷键只读列表、依赖自检。详见 cross-platform-ready/ | 只剩 T-13
- [2026-08-20 21:22] 坑 | **Tauri 二进制必须用 `pnpm tauri build`，`cargo build --release` 编出来的跑不起来**（`dev = !has_feature("custom-protocol")`，只有 tauri build 会加，跟 profile 无关）。已写进 README 与 docs/切到-tauri-版.md | —
- [2026-08-20 21:22] 环境 | Tauri 的 niri 窗口规则此前从没装到 Arch 上（install.sh 是安装动作，验证时不跑）。已备份后手工加进 ~/.config/niri/selectiontranslation.kdl | —
- [2026-08-20 21:22] 工具 | safekey.sh（带 trap 的安全按键）与 shoot.sh（无头嵌套会话截图）从 .scratch 挪进 docs/workbench/tools/，两台机器共用 | —
- [2026-08-20 22:00] 功能 | T-13 首次提示做完（前端三处 + UiState.os）。修两个 CSS 坑：`.shell` 缺 position:relative 会让罩子把圆角画成方角；`.onboard[hidden]` 要显式 display:none | 打包
- [2026-08-20 22:15] 打包 | 首次在 Arch 上打 Linux 包。deb/rpm 各 6.7MB 正常；AppImage 两个坑：linuxdeploy 的 strip 不认 .relr.dyn（NO_STRIP=1 可绕），且它强制 GDK_BACKEND=x11 让 AppImage 跑在 XWayland 上、app-id 首字母变大写导致 niri 规则失效（已用 (?i) 修）| 见 T-14
- [2026-08-20 23:50] P5 | **install.sh 改装 Tauri 版**（用户说旧的不用留）。依赖换 webkit2gtk-4.1+gtk3+pnpm，编译走 `pnpm tauri build --no-bundle`。~/.local/bin/seltrans 现在是 0.3.0 Tauri 版 | 引导
- [2026-08-20 23:55] CI | **加 mac/Windows 编译检查**。原来只跑 Linux，理由是 runner 计费倍率，但那只对私有仓库生效、本仓库是公开的。这次 push 第一次真正编译了 Mac 侧写的 Windows UIA 取词代码，全过 | —
- [2026-08-21 00:30] 功能 | 新手引导从静态卡片换成**跨窗口七步指引**（onboarding-tour/T-01）。实机验过前四步含跨窗口交接与对话框锚点；修掉「锚点脱落后气泡指着空气」的 bug | 打 Arch 包
- [2026-08-21 01:00] 发布 | 打了 **v0.3.0 tag**，三平台 CI 全绿，七个产物挂在**草稿** Release 上（deb/rpm/AppImage/dmg/app.tar.gz/msi/nsis-exe）。打 tag 的目的是拿 Windows 安装包——比在 Windows 上装 Rust+pnpm+NASM 从源码编省事得多，顺带验了发出去的包本身能不能装 | 用户下 .msi 去 Windows 试
- [2026-08-21 01:00] 打包 | **AUR PKGBUILD 从 0.1.0/GTK 版更新到 0.3.0/Tauri 版**，从 tag tarball 完整构建验过（2m04s，6.1MB，包内七个文件都对），.SRCINFO 重生成。仍没 AUR 账号，只改对不发布 | —
- [2026-08-21 01:00] 纠错 | 迁移期写在 PKGBUILD 里的切换清单有两条是错的：① **不需要 libayatana-appindicator**，Linux 托盘走 ksni（纯 D-Bus SNI），`readelf -d` 查 NEEDED 里根本没有；② **不需要为 pnpm 做离线依赖**，「AUR 构建环境不允许联网」这个前提就不成立（用户自己机器上 makepkg，makechrootpkg 也不隔离网络），照 Arch 的 Rust 惯例把联网放 prepare()、build() 用 --frozen 即可。原以为是最大的一块工作量，实际两行 | 已写进 packaging/aur/README.md
- [2026-08-21 01:00] 修 bug | `--help` 写死印 `seltrans-tauri`，但包里装出来的命令叫 `seltrans`，用户照着复制会 command not found。改成取 argv[0]；对齐改成算出来的（exe 名长度会变，且 `<文本>` 全角占两列，chars().count() 会少算）| **在 tag 之后，不在 v0.3.0 二进制里**
- [2026-08-21 09:30] 修 CI | **Rust 1.98.0（2026-08-18 发布）新增 `clippy::chunks_exact_to_as_chunks`**，`tray.rs` 四处中招，CI 的 Linux 与 macOS 两个 job 一起挂（Windows 绿，因为那四处都在 `cfg(any(linux, macos))` 里）。改用 `as_chunks::<4>()`，1.97/1.98 双工具链都验过 | 起因不是代码改动，是 CI 用浮动的 `stable`
- [2026-08-21 09:50] CI | **工具链钉到 1.98.0**（新增仓库根 `rust-toolchain.toml`），三个 workflow 不再用浮动的 `dtolnay/rust-toolchain@stable`，改 `rustup toolchain install`（不带参数=读该文件）。发版的 target 按 matrix 单独 `rustup target add` | 升级约每季度一次，步骤写在 rust-toolchain.toml 里
- [2026-08-21 10:10] 清理 | 删掉 v0.2.0 / v0.3.0 两个**草稿** Release（各 7 个产物），线上只留正式发布的 v0.3.1。**tag 全部保留**——`packaging/aur/.SRCINFO` 从 v0.3.0 的 tag tarball 取源码，所以没带 `--cleanup-tag` | AUR 仍指向 0.3.0，见下条
- [2026-08-21 10:10] 待办 | **AUR 的 PKGBUILD 还停在 `pkgver=0.3.0`**，而线上最新是 v0.3.1（Windows 白屏修复在 0.3.1 里）。要更新得改 pkgver + 重算 sha256 + 重生成 .SRCINFO | 仍没 AUR 账号，只能改对不发布
- [2026-08-27 00:10] 修 bug | **开机自启时托盘图标不出现**：XDG autostart 和面板并行拉起，seltrans(pid 2096) 抢在 quickshell(pid 2191) 前面，注册托盘时 `org.kde.StatusNotifierWatcher` 还没人占，D-Bus 报 `ServiceUnknown`（面板不是可激活服务，拉不起来）。ksni 默认把这当硬错误，spawn 返回 Err，**面板后来起来也不补注册**；手动启动反而正常，因为那时面板早在了。修法是 `assume_sni_available(true)`——ksni 自带的能力，把 ServiceUnknown 降级成软错误并盯 NameOwnerChanged 补注册，我们没开而已 | 已装 0.3.2-1 并验过
- [2026-08-27 00:10] 工具 | 加 `tools/fake-sni-watcher.py`：最小 StatusNotifierWatcher，配 dbus-run-session 在干净总线上把「应用先起、面板后到」的时序倒过来复现。实测走通：无 watcher 时软等待+进程存活 → 面板上线 → 自动补注册 → `RegisteredStatusNotifierItems` 里出现。坑：dbus-python 的 BusName 不保引用会被 GC，名字 claim 完当场释放，看起来像被测程序的锅 | —
- [2026-08-27 00:10] 环境 | 本机自启项**有两份**（`seltrans.desktop` 插件管的 + `xyz.brownie.SelectionTranslation.desktop` install.sh 时代的）。设置里的自启开关只认前者，留着后者会让开关变成谎话。旧那份改名 `.bak-20260827` 挪走 | —
- [2026-08-27 00:20] 发布 | 版本提到 **0.3.3**（四处对齐 + Cargo.lock），打了 tag 并推送。本机用 Arch 包升级到 0.3.3-1 并验过：托盘直接挂上面板、`--version` 对 | AUR PKGBUILD 也跟到 0.3.3 并从 tag tarball 实编验证（6.1MB，二进制版本对），.SRCINFO 重生成
- [2026-08-27 00:20] 阻塞 | **GitHub Actions 从 8-22 起完全不跑了**，v0.3.3 的发版 CI 没触发，GitHub 上没有 0.3.3 安装包。不是 tag 的问题——同日推的普通提交也没触发 ci.yml。仓库侧全查过是好的（public / Actions enabled / 两个 workflow active / YAML 有效 / .github 未改动 / 无 startup_failure / 构件 0MB）。缓存 10.9GB 超了每仓库 10GB 上限但那只触发淘汰不禁用。**结论是账号层面，命令行看不到（查账单要额外 OAuth scope）**，要人去网页看 Actions 页顶部横幅和 settings/billing | 修好后 `git push origin :refs/tags/v0.3.3 && git push origin v0.3.3` 重推即可触发
- [2026-08-27 00:35] 清理 | **删掉上一代 GTK4/libadwaita 界面**（`src/` 七个文件 + 根 Cargo.toml 的 `[package]` 段与 gtk4/libadwaita/ksni 依赖）。根 Cargo.toml 变成纯 workspace 根，**`--exclude seltrans` 这个别扭之处随之消失**；CI 里那个专为编它而设、跑在 preview 镜像 ubuntu-26.04 上的 `gtk` job 也整个删掉。退路是 `v0.1.0-gtk` tag | fmt/clippy/测试全过
- [2026-08-27 00:35] 文档 | 全仓文档校准。README 有一批**实质错误**：还写着「运行时只依赖 gtk4/libadwaita」「单文件约 9MB」、Linux 安装只讲 Arch+install.sh 而不提我们发的 deb/rpm/AppImage、「日常用的是 GTK 版，Tauri 版还只有弹窗」。交接.md 更糟——Windows 早在 8-21 就真机验收完了（`d6fe699`、delivery.md 列了逐项结果），它还写着「从没在真机跑过」「最大的未知数」。整份重写 | 切到-tauri-版.md 改成回顾；架构/发版/niri 片段的 GTK 残留一并清掉
- [2026-08-27 00:50] 清理 | **crate 从 `seltrans-tauri` 改回 `seltrans`**。那个后缀当年是为了跟并存的 GTK 版错开二进制名，GTK 版删掉后只剩「装出来叫 seltrans、编出来叫别的」的困扰。产物现在是 `target/release/seltrans`，与 tauri.conf.json 的 productName 一致；`[[bin]]` 段可以整个删掉（默认就取包名）。顺带去掉启动日志里的 `tauri:` 前缀（也是当年区分两版用的）| 打包 → 装 0.3.3-1 → 托盘挂上面板、--help 印 seltrans，全过
- [2026-08-27 00:50] 坑 | 删掉根 package 之后 cargo 警告 **virtual workspace 默认退回 `resolver = "1"`**——之前是根包的 `edition = "2024"` 隐含 resolver 3。两者 feature 统一规则不同，不显式写会让依赖特性集悄悄变。已在根 Cargo.toml 写死 `resolver = "3"` | —
- [2026-08-27 00:50] 文档 | 发版 Release 说明里写着「Arch Linux 走 AUR 装，别用这里的包」，但 AUR 包根本没发布过，等于把 Arch 用户指到死路。改成指 `packaging/arch` 的 PKGBUILD | —
- [2026-08-27 01:20] 发布 | **v0.3.4 已正式发布**（非草稿、标为 Latest），三平台七个产物齐。内容是 0.3.3 之后的仓库清理：删 GTK 界面、crate 改名回 seltrans、显式 resolver=3、文档校准。打 tag 前用 workflow_dispatch 手动跑了一遍 CI，确认改名在 macOS / Windows 上也编得过 | AUR PKGBUILD 跟到 0.3.4（sha256 验过），.SRCINFO 重生成
- [2026-08-27 01:20] 坑 | GitHub 那次故障的余波：**tag 推上去仍然不触发发版 workflow**（普通 push 也丢过两次）。这次靠先前加的 `workflow_dispatch` 在 v0.3.4 上手动补触发解决——比删 tag 再推干净。注意手动触发用的是**所选 ref 上的** workflow 文件，所以这个开关只对加了它之后打的 tag 有效 | —
- [2026-09-01 10:40] 文档 | **发版说明里的 macOS 放行方法是错的**：一直写「右键 →打开」，但 **macOS 15 (Sequoia) 起 Apple 把这条旁路删了**，未签名应用只能走「系统设置 → 隐私与安全性 → 仍要打开」。在 26.6.2 上装 0.3.4 实测撞到。README / docs/发版.md / release.yml 三处已同步改 | 下次发版的 Release 说明会自动带上新文案
- [2026-09-01 10:40] 环境 | Mac 侧清理：`cargo clean`(12G) + registry/src(632M) + pnpm store prune(1.27G) + 删 stable 工具链(1.7G，本机已无其他 Rust 项目)，默认工具链设为 1.98.0 | 磁盘 61G→74G
- [2026-09-03 11:05] 修 bug | **mac 上辅助功能怎么勾都不生效（0.3.4，用户实测）**。不是用户操作问题：CI 的 universal 包 arm64 slice 只有 `linker-signed`、x86_64 slice 完全没签、bundle 没封印，Security 框架判定 `code object is not signed at all`，TCC 记授权时自己合成 cdhash（c8ea…/1a3e…），而内核跑 arm64 slice 用的是真实链接器签名（e5ceb…），`csops(CS_OPS_CDHASH)` 亲测。两套身份永不匹配 → `AXIsProcessTrusted()` 永远 false。本机修法：`codesign --force --deep --sign -` + `tccutil reset` + 重启，TCC 与内核随即对上（c541…）| 根治：`tauri.conf.json` 加 `bundle.macOS.signingIdentity: "-"`，本地打包验证中
- [2026-09-03 11:05] 手法 | 三方对账：TCC 库里 `csreq` 解码（`xxd -r -p | csreq -r- -t`）vs 内核 `csops` vs 磁盘 `codesign -dvvv --arch`。只看 `codesign` 会被骗——它报的是文件里的签名，不是 Security 框架实际采信的身份 | 写进 docs/发版.md
- [2026-09-03 11:40] 发布 | 打 **v0.3.5** tag（macOS ad-hoc 签名修复 + Sequoia 放行说明）。AUR PKGBUILD/.SRCINFO 在 Mac 上手工跟到 0.3.5（没有 makepkg，`.SRCINFO` 是照上次的 diff 手改的，只动了 pkgver/source/sha256 三行）| 等发版 CI 出七个产物，验 dmg 签名后再点发布
- [2026-09-03 11:20] 发布 | **v0.3.5 正式发布**（非草稿，7 个产物）。CI 打的 universal dmg 验过：两个 slice 都有 ad-hoc 签名、资源封印、Security 采信的身份 = 两个 slice 的 cdhash，`AXIsProcessTrusted` 能对上。本机 /Applications 里仍是手工补签的 0.3.4，功能等价，没换——换了 cdhash 又变，要重新授权 | Release: https://github.com/haibara-brownie/selectionTranslation/releases/tag/v0.3.5
- [2026-12-29 15:50] 修 bug | **Windows 取词助手永远授权不了**：任务计划程序把登录触发器里的 SID 存成 `电脑名\用户名`，回读校验只认 SID，于是每次都回滚。改为同时接受由 SID 反查出的账户名。单测原来只校验自己生成的 XML，补了 Windows 实际存下来的样子 | `login.rs` / `scheduler.rs`
- [2026-12-29 15:50] 修 bug | **Windows 恢复模拟复制兜底**，普通窗口和管理员窗口共用 `seltrans-assist/src/copy.rs`。剪贴板图片只备份原始格式：位图经 CF_DIB 转一圈，Windows 会让像素偏移 3 列。等字母键松开再抬修饰键，否则按住不放会把字母连发进原文 | 真机矩阵：WPF / WinForms / conhost / Windows Terminal 普通与管理员各一遍，加 Chrome、计算器
- [2026-12-29 21:00] 打包 | **取词助手进正式安装包**，默认不启用，用户在「设置 → 通用」里安装 / 卸载（类似 Clash Verge 的服务模式）。安装包改为装到 Program Files；`-setup.exe` 自动迁移用户目录里的旧版。坑：提权后 NSIS 新建的文件仍归当前用户所有，普通程序能替换助手 EXE，所以安装前先把默认所有者改成 Administrators | 真机：两种安装包的安装、软件内装卸、管理员窗口取词、卸载无残留；`-setup.exe` 另测了迁移 0.3.4 和覆盖升级
- [2026-12-29 22:30] 功能 | **Linux 依赖一键安装 / 移除**（「关于」页，`selection/linux_setup.rs`），deb / rpm 声明 wl-clipboard 依赖。移除用 `dpkg -r` / `pacman -R` / `rpm -e`，有别的包依赖时它们自己会拒绝。坑：ydotool 各家打包差很多，Ubuntu ≤25.10 是按键格式不兼容的 0.1.8，Debian / Arch 只给 input 组权限，Fedora 只有 root 服务，所以统一加 uaccess 规则和用户服务 | 一次性容器里真装真卸：Debian 13、Ubuntu 24.04、Fedora 43、Arch；openSUSE 没测
