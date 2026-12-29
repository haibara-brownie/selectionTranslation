//! 划词翻译 —— Tauri 界面层。
//!
//! 迁移中的第二套界面，跟 GTK 版并存到功能追平为止（迁移方案的 P5）。
//! 业务逻辑全在 `seltrans-core`，这里只有窗口、命令层和平台胶水。

// Windows 下 release 构建不要弹控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assistant;
mod cmds;
mod headless;
mod hotkey;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod icon_render;
mod settings_cmds;
mod state;
mod tray;
mod windows;

use seltrans_core::logging;
use windows::TranslateRequest;

/// 新窗口起来后要的东西，前端用 `launch_args` 命令取。
///
/// 之所以不走 URL 参数：待翻译的文本可能很长、可能带任意字符，塞进 URL 要转义两次，
/// 出了问题极难排查。放在 Rust 侧让前端来取，文本原样不动。
///
/// 里面的 `text` **已经是取好词的结果**（取词必须赶在窗口拿到焦点之前，见
/// `windows::prepare`）。
///
/// **这是一个会被改写的槽位，不是「进程启动参数」。** 每次新建弹窗前都由
/// `windows::open_popup` 写入当轮的内容 —— 托盘常驻模式下进程启动时这里是空的，
/// 只用启动值的话，常驻后的第一次触发会开出一个空弹窗（取词成功了，文本却丢在
/// 新建窗口这条路上）。
pub struct Launch(pub std::sync::Mutex<TranslateRequest>);

#[tauri::command]
fn launch_args(window: tauri::WebviewWindow, state: tauri::State<'_, Launch>) -> TranslateRequest {
    if window.label() != windows::POPUP {
        return TranslateRequest::default();
    }
    state
        .0
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

/// 打开设置窗口。弹窗里的齿轮按钮和新手引导走这个（托盘菜单在 tray.rs 里自己分发）。
///
/// **必须是 `async`，且经 `run_on_main_thread` 投递，两步缺一不可。** Windows 真机
/// 踩了整整一轮才踩明白：
///
/// 同步命令在 Tauri 里本来就跑在主线程上，但执行点在 **WebView2 的 IPC 回调内部**。
/// 在一个 webview 的事件回调里再建第二个 WebView2，它的异步初始化推进不下去，
/// webview 建出来却**永远停在 about:blank** —— 弹窗点齿轮，设置窗必现白屏
/// （CDP 里能看到那个页面目标一直是 about:blank）。
///
/// 光套一层 `run_on_main_thread` 治不了：它发现自己已经在主线程时是**原地立即执行**，
/// 还是在同一个回调栈里，白屏照旧（试过）。改成 `async` 后命令挪到工作线程，
/// 那里的 `run_on_main_thread` 只能走消息投递，闭包在**干净的主循环迭代**里执行，
/// 跟托盘 / 快捷键那两条正常路（tray.rs / hotkey.rs）殊途同归。
///
/// 投递出去之后开窗结果拿不回来（fire-and-forget），失败记日志。
#[tauri::command]
async fn open_settings(app: tauri::AppHandle, page: Option<String>) -> Result<(), String> {
    let h = app.clone();
    app.run_on_main_thread(move || {
        if let Err(e) = windows::open_settings(&h, page.as_deref()) {
            logging::error(&format!("打不开设置窗口：{e}"));
        }
    })
    .map_err(|e| format!("打不开设置窗口：{e}"))
}

/// 从参数里取 `--text` 的值
fn arg_text(args: &[String]) -> Option<String> {
    let i = args.iter().position(|a| a == "--text" || a == "-t")?;
    args.get(i + 1).cloned()
}

/// 从一批命令行参数里解析出「用户想干什么」
fn parse(args: &[String]) -> (String, TranslateRequest, Option<String>) {
    let cmd = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("popup")
        .to_string();
    let page = args
        .get(2)
        .map(|s| s.trim_start_matches("--").to_string())
        .filter(|s| matches!(s.as_str(), "general" | "providers" | "prompts" | "about"));
    let req = TranslateRequest {
        text: arg_text(args),
        input_mode: args.iter().any(|a| a == "--input"),
        // 取词还没做，在 windows::prepare 里填
        error: None,
    };
    (cmd, req, page)
}

fn help() {
    // 印哪个名字取决于用户实际是怎么调起来的。现在包里和 target/release 下
    // 都叫 `seltrans`，但 mac 的 .app 里是 `Contents/MacOS/seltrans`、用户也
    // 可能自己改名，写死一个的话照着复制就可能 command not found。
    let exe = std::env::args()
        .next()
        .as_deref()
        .map(std::path::Path::new)
        .and_then(std::path::Path::file_name)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "seltrans".into());

    let rows = [
        ("popup [--text <文本>]", "取当前选中的文本并弹窗翻译"),
        ("popup --input", "打开弹窗并聚焦输入框"),
        (
            "settings [页面]",
            "打开设置，页面可选 general/providers/prompts/about",
        ),
        ("tray", "常驻后台并在托盘显示图标"),
        ("translate [--text <文本>]", "在终端里翻译并打印，不开窗口"),
        ("log [-f]", "查看运行日志"),
        ("--version", "显示版本"),
    ];
    // 对齐得算出来不能手数：exe 名长度不固定，而且 `<文本>` 这类全角字符
    // 占两列，chars().count() 会少算。
    let width = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii() { 1 } else { 2 })
            .sum::<usize>()
    };
    let col = rows.iter().map(|(u, _)| width(u)).max().unwrap_or(0);
    let usage = rows
        .iter()
        .map(|(u, d)| format!("  {exe} {u}{:pad$}   {d}", "", pad = col - width(u)))
        .collect::<Vec<_>>()
        .join("\n");

    println!(
        "\
seltrans {ver} —— 划词翻译（Tauri 界面）

用法：
{usage}

translate 的输入优先级：--text > 管道输入 > 当前选中的文本

配置文件：{cfg}
日志文件：{log}

全局快捷键：{hk}",
        ver = seltrans_core::VERSION,
        cfg = seltrans_core::config::config_path().display(),
        log = logging::log_path().display(),
        hk = hotkey::describe(),
    );
}

/// 把 Wayland 的 app-id 设成反向域名标识。
///
/// 为什么需要这一步：合成器靠 app-id 认窗口 —— niri 的窗口规则（浮动、尺寸、
/// 停在右上角）全靠它匹配，图标查找也靠它。而 GTK3 在 Wayland 下的 app-id
/// 取自 `g_get_prgname()`，默认就是**二进制文件名**（`seltrans`），而规则匹配的是
/// `xyz.brownie.SelectionTranslation`，一条都对不上，弹窗会被当成普通窗口平铺进布局里。
///
/// `tauri.conf.json` 的 `enableGTKAppId` 只管 GtkApplication 的 id（D-Bus 那套），
/// 管不到 Wayland 的 app-id，两者是两回事。所以这里显式设 prgname。
/// 必须赶在 gtk 初始化之前。
///
/// `id` 直接取自编译进来的 tauri 配置，不另外写一份常量 —— 两份迟早对不上。
#[cfg(target_os = "linux")]
fn set_wayland_app_id(id: &str) {
    glib::set_prgname(Some(id));
    // X11 下走的是 WM_CLASS，顺手一起设，XWayland 回退时也能对上
    glib::set_application_name(id);
}

#[cfg(not(target_os = "linux"))]
fn set_wayland_app_id(_id: &str) {}

/// 发布版没有控制台，不弹框的话用户只会看到「双击没反应」。
#[cfg(windows)]
fn refuse_elevated() {
    use windows_sys::{Win32::UI::WindowsAndMessaging::*, w};
    logging::warn("无法切换到普通权限，已退出");
    // SAFETY: static strings, no owner window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            w!(
                "划词翻译不能以管理员身份运行，自动切换到普通权限也没有成功。\n\n请从开始菜单或资源管理器直接打开。要读取管理员窗口，可在设置 → 通用开启取词助手。"
            ),
            w!("划词翻译"),
            MB_OK | MB_ICONWARNING,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (cmd, req, page) = parse(&args);

    // 不需要窗口的子命令在这里就地了结。**必须赶在 Tauri 初始化之前** ——
    // 进了 Tauri 的 argv 会被 single-instance 插件转交给常驻实例、本进程立刻退出，
    // 那时候 `translate` 就变成「让常驻实例弹个窗口」而不是「在终端打印译文」。
    match cmd.as_str() {
        "-h" | "--help" | "help" => return help(),
        "-V" | "--version" => return println!("seltrans {}", seltrans_core::VERSION),
        _ => {}
    }
    if matches!(cmd.as_str(), "translate" | "log" | "logs" | "autostart") {
        logging::startup(&cmd);
        if let Some(code) = headless::run(&cmd, &args) {
            std::process::exit(code);
        }
    }

    #[cfg(windows)]
    {
        use seltrans_assist::client::{Start, start};
        match start() {
            Start::Here => {}
            // 从管理员终端或安装程序启动时，换成桌面的普通权限重新打开
            Start::Handed => return,
            Start::Refused => return refuse_elevated(),
        }
    }

    logging::startup(&cmd);

    // 配置在编译期就烘进来了，这里先拿出来设 app-id，最后再交给 run()
    let ctx = tauri::generate_context!();
    set_wayland_app_id(&ctx.config().identifier);

    // 托盘模式只常驻、不开窗口，等用户点图标或按快捷键
    let tray_mode = matches!(cmd.as_str(), "tray" | "daemon");

    // 裸启动（argv 里没有子命令，即双击 exe / 开始菜单快捷方式）也要常驻。
    //
    // 「关窗即退」的一次性语义是给**显式**子命令留的：在终端敲 `seltrans popup` 的人
    // 要的就是用完就走（Linux 上合成器按快捷键 spawn 的也是这条路），不能给他留一个
    // 看不见的后台进程。但 Windows / mac 用户的主入口是双击图标，双击的 argv 恰好
    // 没有子命令、落进默认的 popup —— 弹窗一关整个进程就没了，托盘图标和全局快捷键
    // 全部跟着消失。Windows 真机踩过：用户双击启动、点 ✕ 关窗，然后问「那我怎么用？」。
    // 按「用户有没有亲手写子命令」区分，两边的预期就都对了。
    let resident = tray_mode || args.get(1).is_none();

    // 取词**不在这里做**，交给 `windows::dispatch`（它在开窗之前取，时序照样是对的）。
    //
    // 早先这里会先取一次词再进 Tauri，结果是**一次触发取两遍**：本进程取一次，
    // 而一旦发现已有常驻实例，single-instance 插件会把 argv 转交过去、本进程立刻退出，
    // 刚取的结果直接丢掉；常驻实例在回调里又取一遍。兜底路径上这意味着两轮
    // 「抬修饰键 → 模拟复制 → 等剪贴板 → 还原」，Electron 场景实测剪贴板 changeCount
    // 被推 79 → 81，用户的剪贴板在一次翻译里被改写还原两遍。Linux 上这还是日常主路径。
    //
    // 为什么挪进去就够了：**次要进程根本走不到我们的 `setup()`** —— single-instance 是
    // 插件，它的 setup 钩子先于应用的 setup 跑，发现已有实例就直接 `exit`。于是
    // 「会开窗的路」只剩两条，都归 dispatch：主实例的 setup、常驻实例的 single-instance
    // 回调。一次触发只可能命中其中一条。
    let boot = (cmd.clone(), req.clone(), page);

    let builder = tauri::Builder::default()
        // single-instance 必须第一个注册（官方要求）。第二个进程的 argv 会送到这里，
        // 我们照常解析一遍再派活 —— 这就是 Wayland 下快捷键的通路：
        // 合成器 spawn 一个新进程，它把意图递给常驻实例然后自己退出。
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let (cmd, req, page) = parse(&argv);
            if matches!(cmd.as_str(), "tray" | "daemon") {
                return;
            }
            logging::info(&format!("常驻实例收到第二次启动：{cmd}"));
            windows::dispatch(app, &cmd, req, page.as_deref());
        }))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            // Linux 用 XDG autostart 的 .desktop；mac 用 LaunchAgent；Windows 写注册表
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            // 自启起来的是常驻模式，不是弹窗
            Some(vec!["tray"]),
        ));

    // 全局快捷键插件（Linux 上是空操作，理由见 hotkey.rs）。
    // 必须在 setup() 里调 hotkey::register 之前挂上，否则 mac / Windows 一启动就 abort。
    hotkey::plugin(builder)
        .manage(Launch(std::sync::Mutex::new(req)))
        // 托盘模式常驻：关窗口只藏不销毁，下次按快捷键立刻就出来
        .manage(windows::Resident(resident))
        .invoke_handler(tauri::generate_handler![
            launch_args,
            open_settings,
            assistant::assistant_status,
            assistant::set_assistant,
            cmds::load_state,
            cmds::grab_selection,
            cmds::preview_clipboard,
            cmds::translate,
            cmds::set_active_prompt,
            cmds::set_active_model,
            cmds::dismiss_onboarding,
            cmds::tour_step,
            cmds::set_tour_step,
            settings_cmds::load_config,
            settings_cmds::save_config,
            settings_cmds::theme_css,
            settings_cmds::theme_choices,
            settings_cmds::list_fonts,
            settings_cmds::font_covers_cjk,
            settings_cmds::has_cjk,
            settings_cmds::platform,
            settings_cmds::provider_presets,
            settings_cmds::prompt_presets,
            settings_cmds::target_langs,
            settings_cmds::list_models,
            settings_cmds::test_connection,
            settings_cmds::about_info,
            settings_cmds::open_path,
            settings_cmds::dependency_plan,
            settings_cmds::change_dependency,
            settings_cmds::autostart_enabled,
            settings_cmds::set_autostart,
            settings_cmds::hotkeys,
            settings_cmds::set_hotkeys,
        ])
        .setup(move |app| {
            // mac：常驻托盘的工具不该占 Dock 图标，也不该在启动时把前台应用挤下去。
            //
            // Accessory 等价于 Info.plist 里的 LSUIElement，但走代码设置能跟着 Tauri 的
            // 生命周期走，不必额外维护一份 plist 覆盖。窗口照样能开、能拿焦点 ——
            // Accessory 只是说"我不在 Dock 和 ⌘Tab 里露面"。
            //
            // 另两个平台没有对应概念：Linux 的托盘由 StatusNotifierItem 管，
            // Windows 的托盘程序本来就不占任务栏。
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();

            if let Err(e) = tray::spawn(&handle) {
                // 托盘起不来不该拖垮整个程序 —— 面板不支持 StatusNotifierItem 是常见情况
                logging::warn(&format!("托盘启动失败（不影响翻译功能）：{e}"));
            }
            if let Err(e) = hotkey::register(&handle) {
                // 快捷键被别的程序占了也不该拖垮程序，托盘和命令行还能用
                logging::warn(&format!("{e}（托盘和命令行不受影响）"));
            }

            #[cfg(windows)]
            if resident && !cfg!(debug_assertions) {
                assistant::resume(handle.clone());
            }
            if !tray_mode {
                let (cmd, req, page) = boot;
                // 走 dispatch 而不是自己分派：取词和开窗的时序归它管，和常驻实例那条路
                // 用同一套规矩。这也是「一次触发只取一次词」的落点（见上面 boot 处的注释）。
                //
                // 时序仍然成立：这会儿一个窗口都还没建出来，取词在 open_popup 之前完成。
                // mac 上更早一步已经把激活策略设成 Accessory，进程不会把前台应用挤下去。
                windows::dispatch(&handle, &cmd, req, page.as_deref());
            }
            Ok(())
        })
        .build(ctx)
        .expect("Tauri 启动失败")
        .run(move |_app, event| {
            // 常驻模式下，最后一个窗口关掉了也不能让程序退出。
            //
            // Tauri 的默认行为是「所有窗口都关了就退出」。弹窗那边靠 `prevent_close`
            // 只藏不销毁，绕开了这条；**设置窗口是真销毁的**，于是在托盘模式下按一次
            // Esc 关掉设置页，整个程序就跟着没了 —— 托盘图标消失、全局快捷键失效，
            // 用户完全不知道发生了什么。实测踩过。
            //
            // 设置窗口刻意不学弹窗去「只藏不销毁」：托盘菜单可以直接打开到某一个标签页
            // （`settings --providers` 之类），而复用已有窗口时是没法换页的，藏起来会让
            // 「打开到指定页」变成「打开上次那页」。宁可每次重建，也别让入口失真。
            //
            // 非常驻模式（命令行单次调用）保持默认：窗口关了就该退出，否则用户跑一次
            // `seltrans settings` 就多一个看不见的常驻进程。
            //
            // **只拦 `code: None`（窗口全关触发的那种）。** 显式的 `app.exit(0)` ——
            // 托盘菜单的「退出」走的就是它 —— 同样以 `ExitRequested` 的形式经过这里，
            // 但带着 `code: Some(0)`。不区分就把托盘的「退出」也拦死了：用户点了
            // 毫无反应，只能开任务管理器杀进程。实测踩过。
            #[cfg(windows)]
            let resident = resident || assistant::busy();
            if resident
                && let tauri::RunEvent::ExitRequested {
                    api, code: None, ..
                } = event
            {
                api.prevent_exit();
            }
        });
}
