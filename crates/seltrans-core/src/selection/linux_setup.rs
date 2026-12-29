//! Linux 缺什么，在「关于」页一键装好；不用了一键移除。
//!
//! - 只认 `Item` 里这三项，界面传不进任意包名或命令。
//! - 装卸系统包经 `pkexec` 请求管理员授权，主程序始终是普通权限。
//! - 移除前查有没有别的软件包依赖它。真正执行用 `dpkg -r` / `pacman -R` / `rpm -e`，
//!   它们遇到依赖会自己拒绝，所以查完到执行之间有变化也不会连带删掉别的软件。
//!
//! 本文件只用标准库，解析部分都是纯函数，方便单独测试。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const UDEV_RULE: &str = "/etc/udev/rules.d/70-seltrans-uinput.rules";
const UNIT: &str = "ydotool.service";
const UNIT_MARK: &str = "# 由划词翻译创建";
const INCLUDE: &str = "include \"selectiontranslation.kdl\"";
const INCLUDE_NOTE: &str = "// selectionTranslation 划词翻译";
const SNIPPET: &str = include_str!("../../../../data/niri-snippet.kdl");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Clipboard,
    Ydotool,
    Niri,
}
impl Item {
    pub fn id(self) -> &'static str {
        match self {
            Item::Clipboard => "wl-clipboard",
            Item::Ydotool => "ydotool",
            Item::Niri => "niri",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        [Item::Clipboard, Item::Ydotool, Item::Niri]
            .into_iter()
            .find(|i| i.id() == id)
    }
    /// 别的软件可能按文件路径声明依赖
    fn files(self) -> &'static [&'static str] {
        match self {
            Item::Clipboard => &["/usr/bin/wl-copy", "/usr/bin/wl-paste"],
            Item::Ydotool => &["/usr/bin/ydotool", "/usr/bin/ydotoold"],
            Item::Niri => &[],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Apt,
    Pacman,
    Dnf,
    Zypper,
}

/// 执行前给用户看的说明
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// 依赖它的软件包。不为空就不能移除
    pub blockers: Vec<String>,
    /// 只是推荐或可选用到它的软件包，移除后它们会少一些功能
    pub optional: Vec<String>,
    pub steps: Vec<String>,
}

// ---------- 执行命令 ----------

fn command(cmd: &str, args: &[&str]) -> Command {
    let mut c = Command::new(cmd);
    c.args(args)
        .env("LC_ALL", "C")
        // AppImage 会把自带的库塞进来，系统命令不能用那一套
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null());
    c
}
fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = command(cmd, args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
fn succeeds(cmd: &str, args: &[&str]) -> bool {
    command(cmd, args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
pub fn have(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
}

/// 以管理员身份执行一段写死的脚本。
fn as_root(script: &str) -> Result<(), String> {
    let out = command("pkexec", &["/bin/sh", "-c", script])
        .output()
        .map_err(|e| format!("无法请求管理员权限：{e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(root_error(
        out.status.code(),
        &String::from_utf8_lossy(&out.stderr),
    ))
}
fn root_error(code: Option<i32>, stderr: &str) -> String {
    match code {
        Some(126) => "已取消，没有改动。".into(),
        Some(127) => {
            "没能取得管理员授权。密码可能不对，或者桌面没有运行授权弹窗程序（polkit 代理）。".into()
        }
        _ => {
            let mut tail: Vec<_> = stderr
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .rev()
                .take(3)
                .collect();
            tail.reverse();
            format!("系统包管理器报错：{}", tail.join(" / "))
        }
    }
}

// ---------- 识别发行版 ----------

fn manager_of(os_release: &str) -> Option<Manager> {
    let field = |key: &str| {
        os_release
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(|v| v.trim_matches(['"', '\'']).to_lowercase())
            .unwrap_or_default()
    };
    let ids = format!("{} {}", field("ID"), field("ID_LIKE"));
    ids.split_whitespace().find_map(|id| match id {
        "debian" | "ubuntu" => Some(Manager::Apt),
        "arch" => Some(Manager::Pacman),
        "fedora" | "rhel" | "centos" => Some(Manager::Dnf),
        id if id == "suse" || id.starts_with("opensuse") => Some(Manager::Zypper),
        _ => None,
    })
}
pub fn manager() -> Option<Manager> {
    // 不可变系统（Silverblue 之类）装包要重启换镜像，不代劳
    if Path::new("/run/ostree-booted").exists() || !have("pkexec") {
        return None;
    }
    let m = manager_of(&std::fs::read_to_string("/etc/os-release").ok()?)?;
    let tool = match m {
        Manager::Apt => "apt-get",
        Manager::Pacman => "pacman",
        Manager::Dnf => "dnf",
        Manager::Zypper => "zypper",
    };
    have(tool).then_some(m)
}

// ---------- 查询软件包 ----------

/// 已装的版本。没装、或不是包管理器装的都是 None
fn installed(m: Manager, pkg: &str) -> Option<String> {
    let v = match m {
        Manager::Apt => output(
            "dpkg-query",
            &["-W", "-f=${db:Status-Status} ${Version}", pkg],
        )?
        .strip_prefix("installed ")?
        .to_string(),
        Manager::Pacman => output("pacman", &["-Q", pkg])?
            .split_whitespace()
            .nth(1)?
            .to_string(),
        Manager::Dnf | Manager::Zypper => output("rpm", &["-q", "--qf", "%{VERSION}", pkg])?,
    };
    Some(v.trim().to_string())
}
/// 将要装上的版本。只有 Debian 系需要查，别家仓库里都是 1.x
fn candidate(m: Manager, pkg: &str) -> Option<String> {
    if m != Manager::Apt {
        return None;
    }
    parse_candidate(&output("apt-cache", &["policy", pkg])?)
}
fn parse_candidate(policy: &str) -> Option<String> {
    policy
        .lines()
        .find_map(|l| l.trim().strip_prefix("Candidate:"))
        .map(str::trim)
        .filter(|v| *v != "(none)")
        .map(String::from)
}
/// 0.x 的 `ydotool key` 不认我们发的键码，装了也没用
fn too_old(version: &str) -> bool {
    let v = version.split_once(':').map_or(version, |(_, v)| v);
    v.starts_with("0.")
}

fn dependents(m: Manager, item: Item) -> Result<(Vec<String>, Vec<String>), String> {
    let pkg = item.id();
    let fail = || "查不到哪些软件依赖它，为安全起见没有移除。".to_string();
    Ok(match m {
        Manager::Apt => parse_dpkg(
            &output(
                "dpkg-query",
                &[
                    "-W",
                    "-f=${db:Status-Status}\t${Package}\t${Pre-Depends}, ${Depends}\t${Recommends}, ${Suggests}\n",
                ],
            )
            .ok_or_else(fail)?,
            pkg,
        ),
        Manager::Pacman => parse_pacman(&output("pacman", &["-Qi", pkg]).ok_or_else(fail)?),
        Manager::Dnf | Manager::Zypper => {
            if !succeeds("rpm", &["-q", pkg]) {
                return Err(fail());
            }
            // 查不到时 rpm 也返回非零并打印一句话，所以只认带制表符前缀的行
            let ask = |what: &str| {
                let mut args = vec!["-q", "--qf", "\t%{NAME}\n", what, pkg];
                args.extend(item.files());
                let out = command("rpm", &args).output().map_err(|_| fail())?;
                Ok::<_, String>(parse_rpm(&String::from_utf8_lossy(&out.stdout), pkg))
            };
            let hard = ask("--whatrequires")?;
            let mut soft = ask("--whatrecommends")?;
            soft.extend(ask("--whatsuggests")?);
            (hard, tidy(soft))
        }
    })
}
fn tidy(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}
fn parse_rpm(out: &str, pkg: &str) -> Vec<String> {
    tidy(
        out.lines()
            .filter_map(|l| l.strip_prefix('\t'))
            .filter(|n| *n != pkg)
            .map(String::from)
            .collect(),
    )
}
fn parse_pacman(info: &str) -> (Vec<String>, Vec<String>) {
    let field = |key: &str| {
        info.lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                (k.trim() == key).then_some(v)
            })
            .map(|v| {
                v.split_whitespace()
                    .filter(|n| *n != "None")
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    (tidy(field("Required By")), tidy(field("Optional For")))
}
fn parse_dpkg(list: &str, pkg: &str) -> (Vec<String>, Vec<String>) {
    let rows: Vec<Vec<&str>> = list
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .filter(|r| r.len() == 4 && r[0] == "installed")
        .collect();
    // `foo:any (>= 1.2)` → `foo`
    let name = |s: &str| {
        s.trim()
            .split([' ', '(', ':', '['])
            .next()
            .unwrap_or_default()
            .to_string()
    };
    // `a | b` 里另一个也装着的话，移除 a 不影响它
    let needs = |field: &str| {
        field.split(',').any(|clause| {
            let alts: Vec<String> = clause.split('|').map(name).collect();
            alts.iter().any(|a| a == pkg)
                && !alts
                    .iter()
                    .any(|a| a != pkg && rows.iter().any(|r| r[1] == a))
        })
    };
    let pick = |col: usize| {
        tidy(
            rows.iter()
                .filter(|r| r[1] != pkg && needs(r[col]))
                .map(|r| r[1].to_string())
                .collect(),
        )
    };
    (pick(2), pick(3))
}

// ---------- 管理员脚本 ----------

fn install_script(m: Manager, item: Item) -> String {
    let pkg = item.id();
    let mut s = String::from("set -e\n");
    s += &match m {
        Manager::Apt => format!(
            "export DEBIAN_FRONTEND=noninteractive\n\
             get() {{ apt-get -o DPkg::Lock::Timeout=60 \"$@\"; }}\n\
             get install -y --no-install-recommends {pkg} || {{ get update; get install -y --no-install-recommends {pkg}; }}\n"
        ),
        Manager::Pacman => format!("pacman -S --needed --noconfirm {pkg}\n"),
        Manager::Dnf => format!("dnf install -y {pkg}\n"),
        Manager::Zypper => format!("zypper --non-interactive install {pkg}\n"),
    };
    if item == Item::Ydotool {
        // 发行版要么只给 input 组、要么完全不给权限。uaccess 只给当前坐在电脑前登录的人，
        // 立即生效，不用改用户组再重新登录。文件名要排在 73-seat-late 之前。
        s += &format!(
            "mkdir -p /etc/udev/rules.d\n\
             cat > {UDEV_RULE} <<'RULE'\n\
             {UNIT_MARK}：让当前登录的用户能用 ydotool 模拟按键\n\
             KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", OPTIONS+=\"static_node=uinput\"\n\
             RULE\n\
             chmod 644 {UDEV_RULE}\n\
             modprobe uinput || true\n\
             udevadm control --reload || true\n\
             udevadm trigger --settle /dev/uinput || true\n"
        );
    }
    s
}
fn remove_script(m: Manager, item: Item) -> String {
    let pkg = item.id();
    let mut s = String::from("set -e\n");
    s += &match m {
        Manager::Apt => format!("dpkg -r {pkg}\n"),
        Manager::Pacman => format!("pacman -R --noconfirm {pkg}\n"),
        Manager::Dnf | Manager::Zypper => format!("rpm -e {pkg}\n"),
    };
    if item == Item::Ydotool {
        // 先清掉已经给出去的权限再触发，别的规则（比如 Steam 手柄）会重新加上自己那份
        s += &format!(
            "if [ -e {UDEV_RULE} ]; then\n\
             rm -f {UDEV_RULE}\n\
             udevadm control --reload || true\n\
             if command -v setfacl >/dev/null; then setfacl -b /dev/uinput || true; fi\n\
             udevadm trigger --settle /dev/uinput || true\n\
             fi\n"
        );
    }
    s
}

// ---------- ydotool 用户服务 ----------

fn user(args: &[&str]) -> bool {
    let mut all = vec!["--user"];
    all.extend(args);
    succeeds("systemctl", &all)
}
fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".config")
        })
}
fn own_unit() -> PathBuf {
    config_dir().join("systemd/user").join(UNIT)
}
pub fn service_running() -> bool {
    user(&["is-active", "--quiet", UNIT])
}
fn start_service() -> Result<(), String> {
    user(&["daemon-reload"]);
    if !user(&["cat", UNIT]) {
        // Fedora 只带系统级服务，那个以 root 运行，普通用户连不上它
        let path = own_unit();
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                std::fs::write(
                    &path,
                    format!(
                        "{UNIT_MARK}\n[Unit]\nDescription=ydotool daemon\n\n[Service]\nExecStart=/usr/bin/ydotoold\nRestart=on-failure\n\n[Install]\nWantedBy=default.target\n"
                    ),
                )
            })
            .map_err(|e| format!("写不了 {}：{e}", path.display()))?;
        user(&["daemon-reload"]);
    }
    user(&["enable", UNIT]);
    user(&["reset-failed", UNIT]);
    user(&["restart", UNIT]);
    // 没有权限时它会启动后立刻退出，等一下再下结论
    std::thread::sleep(Duration::from_millis(1500));
    if service_running() {
        Ok(())
    } else {
        Err("ydotool 已装好，但服务没有启动。请注销后重新登录，再点一次「启用」。仍不行可查看：systemctl --user status ydotool".into())
    }
}

// ---------- niri ----------

pub fn uses_niri() -> bool {
    config_dir().join("niri/config.kdl").is_file()
}
/// niri 按 PATH 找程序。AppImage 和没进 PATH 的装法要写全路径
fn snippet(program: Option<&str>) -> String {
    match program {
        None => SNIPPET.to_string(),
        Some(p) => {
            let p = p.replace('\\', "\\\\").replace('"', "\\\"");
            SNIPPET.replace("spawn \"seltrans\"", &format!("spawn \"{p}\""))
        }
    }
}
fn program() -> Option<String> {
    std::env::var("APPIMAGE").ok().or_else(|| {
        (!have("seltrans"))
            .then(|| Some(std::env::current_exe().ok()?.to_str()?.to_string()))
            .flatten()
    })
}
/// 手写的引用可能带 `./` 或全路径，也要认，否则会重复添加
fn is_include(line: &str) -> bool {
    let l = line.trim();
    l.starts_with("include") && l.contains("selectiontranslation.kdl")
}
fn included(config: &str) -> bool {
    config.lines().any(is_include)
}
fn without_include(config: &str) -> String {
    config
        .lines()
        .filter(|l| !is_include(l) && l.trim() != INCLUDE_NOTE)
        .map(|l| format!("{l}\n"))
        .collect::<String>()
        .trim_end()
        .to_string()
        + "\n"
}
pub fn niri_ready(dir: &Path) -> bool {
    dir.join("selectiontranslation.kdl").is_file()
        && std::fs::read_to_string(dir.join("config.kdl")).is_ok_and(|c| included(&c))
}
fn backup(path: &Path) -> Result<(), String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut to = path.as_os_str().to_owned();
    to.push(format!(".bak-{stamp}"));
    std::fs::copy(path, &to)
        .map(|_| ())
        .map_err(|e| format!("备份 {} 失败，没有改动：{e}", path.display()))
}
fn install_niri(dir: &Path, text: &str, valid: impl Fn(&Path) -> bool) -> Result<(), String> {
    let (config, part) = (dir.join("config.kdl"), dir.join("selectiontranslation.kdl"));
    let old = std::fs::read_to_string(&config).map_err(|e| format!("读不了 niri 配置：{e}"))?;
    let previous = std::fs::read(&part).ok();
    if !valid(&config) {
        return Err("现有的 niri 配置没通过 niri validate，请先修好它。没有改动。".into());
    }
    backup(&config)?;
    let write = |p: &Path, c: &str| {
        std::fs::write(p, c).map_err(|e| format!("写不了 {}：{e}", p.display()))
    };
    let result = write(&part, text)
        .and_then(|()| {
            if included(&old) {
                return Ok(());
            }
            write(
                &config,
                &format!("{}\n\n{INCLUDE_NOTE}\n{INCLUDE}\n", old.trim_end()),
            )
        })
        .and_then(|()| {
            valid(&config).then_some(()).ok_or_else(|| {
                "niri 不接受这份配置，已还原。快捷键可能和现有的重复，或者 niri 版本太旧，不支持 include。"
                    .to_string()
            })
        });
    if result.is_err() {
        let _ = std::fs::write(&config, &old);
        let _ = match previous {
            Some(p) => std::fs::write(&part, p),
            None => std::fs::remove_file(&part),
        };
    }
    result
}
fn remove_niri(dir: &Path) -> Result<(), String> {
    let (config, part) = (dir.join("config.kdl"), dir.join("selectiontranslation.kdl"));
    // 先去掉引用再删文件，反过来 niri 会读到一份坏配置
    if let Ok(old) = std::fs::read_to_string(&config)
        && included(&old)
    {
        backup(&config)?;
        std::fs::write(&config, without_include(&old))
            .map_err(|e| format!("写不了 {}：{e}", config.display()))?;
    }
    if part.is_file() {
        backup(&part)?; // 里面可能有用户改过的键位
        std::fs::remove_file(&part).map_err(|e| format!("删不了 {}：{e}", part.display()))?;
    }
    Ok(())
}
fn niri_valid(config: &Path) -> bool {
    !have("niri")
        || config
            .to_str()
            .is_some_and(|c| succeeds("niri", &["validate", "--config", c]))
}

// ---------- 给界面用 ----------

/// (能一键安装, 能一键移除, 不能安装的原因)
pub fn options(item: Item, ready: bool) -> (bool, bool, Option<String>) {
    if item == Item::Niri {
        let dir = config_dir().join("niri");
        return (
            !ready && uses_niri(),
            dir.join("selectiontranslation.kdl").is_file(),
            None,
        );
    }
    let Some(m) = manager() else {
        return (false, false, None);
    };
    let now = installed(m, item.id());
    let mut why = None;
    if item == Item::Ydotool && !ready {
        if now
            .clone()
            .or_else(|| candidate(m, item.id()))
            .is_some_and(|v| too_old(&v))
        {
            why = Some("这个系统版本的软件仓库只有 0.x 旧版，与划词翻译不兼容".to_string());
        } else if !have("systemctl") {
            why = Some("这个系统没有 systemd，需要自己启动 ydotoold".to_string());
        }
    }
    (!ready && why.is_none(), now.is_some(), why)
}

pub fn plan(item: Item, remove: bool) -> Result<Plan, String> {
    let mut p = Plan::default();
    let mut step = |s: &str| p.steps.push(s.to_string());
    if item == Item::Niri {
        step(if remove {
            "从 niri 的 config.kdl 移除引用，删除 selectiontranslation.kdl。两份文件都会先备份。"
        } else {
            "写入 selectiontranslation.kdl（快捷键和浮窗规则），在 config.kdl 末尾引用它。原文件会先备份，niri 校验不通过就还原。"
        });
        return Ok(p);
    }
    let m = manager().ok_or("这个系统不支持一键处理，请用系统的包管理器。")?;
    if remove {
        step("用系统包管理器移除这个软件包。");
        if item == Item::Ydotool {
            step("停用 ydotool 服务，撤回划词翻译添加的模拟按键权限。");
        }
        (p.blockers, p.optional) = dependents(m, item)?;
    } else {
        step("从系统软件仓库安装，需要输入管理员密码。");
        if item == Item::Ydotool {
            step("允许当前登录的用户使用 /dev/uinput，并让 ydotool 服务随登录启动。");
            step(
                "注意：之后你运行的任何程序都可以模拟键盘和鼠标输入。只用主选区取词的话不需要装它。",
            );
        }
    }
    Ok(p)
}

pub fn apply(item: Item, remove: bool) -> Result<(), String> {
    if item == Item::Niri {
        let dir = config_dir().join("niri");
        return if remove {
            remove_niri(&dir)
        } else {
            install_niri(&dir, &snippet(program().as_deref()), niri_valid)
        };
    }
    let m = manager().ok_or("这个系统不支持一键处理，请用系统的包管理器。")?;
    if !remove {
        if let (false, _, Some(why)) = options(item, false) {
            return Err(why);
        }
        as_root(&install_script(m, item))?;
        return if item == Item::Ydotool {
            start_service()
        } else {
            Ok(())
        };
    }
    let (blockers, _) = dependents(m, item)?;
    if !blockers.is_empty() {
        return Err(format!("{} 还依赖它，没有移除。", blockers.join("、")));
    }
    if item != Item::Ydotool {
        return as_root(&remove_script(m, item));
    }
    let enabled = user(&["is-enabled", "--quiet", UNIT]);
    let running = service_running();
    user(&["disable", "--now", UNIT]);
    if let Err(e) = as_root(&remove_script(m, item)) {
        if enabled {
            user(&["enable", UNIT]);
        }
        if running {
            user(&["start", UNIT]);
        }
        return Err(e);
    }
    let unit = own_unit();
    if std::fs::read_to_string(&unit).is_ok_and(|t| t.starts_with(UNIT_MARK)) {
        let _ = std::fs::remove_file(&unit);
    }
    user(&["daemon-reload"]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 按发行版选包管理器() {
        for (text, want) in [
            ("ID=debian\n", Some(Manager::Apt)),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
                Some(Manager::Apt),
            ),
            ("ID=cachyos\nID_LIKE=arch\n", Some(Manager::Pacman)),
            (
                "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n",
                Some(Manager::Dnf),
            ),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                Some(Manager::Zypper),
            ),
            ("ID=nixos\n", None),
            ("VERSION_ID=1\n", None),
        ] {
            assert_eq!(manager_of(text), want, "{text}");
        }
    }
    #[test]
    fn 旧版_ydotool_不装() {
        assert!(too_old("0.1.8-3build1") && too_old("1:0.1.8"));
        assert!(!too_old("1.0.4-2~bpo13+1") && !too_old("2:1.0.4"));
        let policy = "ydotool:\n  Installed: (none)\n  Candidate: 0.1.8-3\n";
        assert_eq!(parse_candidate(policy).as_deref(), Some("0.1.8-3"));
        assert_eq!(parse_candidate("x:\n  Candidate: (none)\n"), None);
    }
    #[test]
    fn dpkg_依赖关系() {
        let list = "installed\tseltrans\t, libgtk-3-0, wl-clipboard\t, \n\
                    installed\talt\t, wl-clipboard (>= 2) | xclip\t, \n\
                    installed\tmulti\twl-clipboard:any, libc6\t, \n\
                    installed\tsoft\t, libc6\txclip, wl-clipboard\n\
                    config-files\tgone\t, wl-clipboard\t, \n\
                    installed\tother\t, wl-clipboard-x11\t, \n\
                    installed\twl-clipboard\t, libc6\t, \n";
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_dpkg(list, "wl-clipboard"),
            (v(&["alt", "multi", "seltrans"]), v(&["soft"]))
        );
        let with = format!("{list}installed\txclip\t, \t, \n");
        assert_eq!(
            parse_dpkg(&with, "wl-clipboard").0,
            v(&["multi", "seltrans"])
        );
    }
    #[test]
    fn pacman_与_rpm_依赖关系() {
        let info = "Name            : wl-clipboard\nOptional Deps   : xdg-utils: x\nRequired By     : cliphist  seltrans\nOptional For    : neovim\n";
        let (hard, soft) = parse_pacman(info);
        assert_eq!(
            (hard.join(","), soft.join(",")),
            ("cliphist,seltrans".into(), "neovim".into())
        );
        assert_eq!(
            parse_pacman("Required By     : None\nOptional For    : None\n"),
            (vec![], vec![])
        );
        assert_eq!(
            parse_rpm(
                "no package requires wl-clipboard\n\tseltrans\n\tseltrans\n\twl-clipboard\n",
                "wl-clipboard"
            ),
            vec!["seltrans"]
        );
    }
    #[test]
    fn 移除绝不连带别的包() {
        for m in [Manager::Apt, Manager::Pacman, Manager::Dnf, Manager::Zypper] {
            for item in [Item::Clipboard, Item::Ydotool] {
                let s = remove_script(m, item);
                for bad in [
                    "apt-get",
                    "autoremove",
                    "-Rs",
                    "-Rc",
                    "-Rdd",
                    "--nodeps",
                    "--force",
                ] {
                    assert!(!s.contains(bad), "{s}");
                }
            }
        }
    }
    #[test]
    fn 取消授权不算出错() {
        assert!(root_error(Some(126), "").contains("已取消"));
        assert_eq!(
            root_error(Some(1), "a\n\nb\nc\nd\n"),
            "系统包管理器报错：b / c / d"
        );
    }
    #[test]
    fn niri_写入_还原_移除() {
        let dir = std::env::temp_dir().join(format!("seltrans-niri-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        let old = "binds {\n}\n";
        std::fs::write(dir.join("config.kdl"), old).unwrap();

        // niri 不接受新配置：完整还原
        let refuse = |p: &Path| !included(&std::fs::read_to_string(p).unwrap());
        assert!(
            install_niri(&dir, "x", refuse)
                .unwrap_err()
                .contains("已还原")
        );
        assert_eq!(read("config.kdl"), old);
        assert!(!dir.join("selectiontranslation.kdl").exists());

        for _ in 0..2 {
            install_niri(&dir, "x", |_| true).unwrap();
        }
        assert!(niri_ready(&dir));
        assert_eq!(read("config.kdl").matches(INCLUDE).count(), 1);

        remove_niri(&dir).unwrap();
        assert!(!niri_ready(&dir));
        assert_eq!(read("config.kdl"), old);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn 不在_path_里时写全路径() {
        assert_eq!(snippet(None).matches("spawn \"seltrans\"").count(), 2);
        let s = snippet(Some("/home/a b/x.AppImage"));
        assert_eq!(s.matches("spawn \"/home/a b/x.AppImage\"").count(), 2);
    }

    /// 真的装卸系统包，只在一次性环境里跑：SELTRANS_SETUP_ITEM=wl-clipboard
    #[test]
    #[ignore = "会真的安装和移除系统软件包"]
    fn 真机装卸() {
        let item = Item::from_id(&std::env::var("SELTRANS_SETUP_ITEM").unwrap()).unwrap();
        println!("{:?} 之前 {:?}", manager(), options(item, false));
        println!("安装 {:?} -> {:?}", plan(item, false), apply(item, false));
        println!("之后 {:?}", options(item, true));
        println!("移除 {:?} -> {:?}", plan(item, true), apply(item, true));
        println!("最后 {:?}", options(item, false));
    }
}
