import { brandImage } from "../lib/icons";
/**
 * 「关于」页：版本、日志、依赖自检（对照 GTK 版的 `settings_ui.rs::build_about`）。
 *
 * 这一页的真正用处不是显示版本号，而是**出问题时的自助排查入口** ——
 * 日志在哪、怎么看、缺哪个依赖，都在这里一次讲清楚，省掉一轮来回。
 */

import license from "../../LICENSE?raw";
import { api, type AboutInfo, type DepCheck } from "../lib/api";
import { actionRow, addRow, button, group, h, notice, statusRow } from "../lib/dom";
import { modal, type Ctx } from "../lib/shell";

/** 平台标识给个人话的说法，`std::env::consts::OS` 那几个字母不是给人看的 */
const OS_LABEL: Record<string, string> = {
  linux: "Linux",
  macos: "macOS",
  windows: "Windows",
};

/** 取所在目录。文件管理器里定位配置文件比直接用编辑器打开它更安全 */
function parentDir(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i > 0 ? path.slice(0, i) : path;
}

/** 执行前说清楚会做什么。还有软件依赖它时只说明原因，不给移除按钮 */
async function confirmDependency(d: DepCheck, remove: boolean): Promise<boolean> {
  const plan = await api.dependencyPlan(d.id!, remove);
  if (plan.blockers.length > 0) {
    await modal<boolean>(`不能移除 ${d.name}`, (body, done) => body.append(
      h("p", { class: "row-sub" }, `这些软件还依赖它：${plan.blockers.join("、")}。`),
      plan.blockers.includes("seltrans")
        ? h("p", { class: "row-sub" }, "其中 seltrans 就是划词翻译自己，取词要靠它。")
        : "",
      h("div", { class: "modal-foot" }, button("知道了", () => done(null))),
    ));
    return false;
  }
  const lines = [...plan.steps];
  if (remove) {
    if (plan.optional.length > 0) {
      lines.push(`这些软件可选用到它，移除后可能少一些功能：${plan.optional.join("、")}。`);
    }
    if (d.id !== "niri") {
      lines.push("没有软件包必须依赖它。你自己写的脚本或快捷键如果用到它，这里查不出来，请自行确认。");
    }
  }
  const verb = remove ? "移除" : "安装";
  const r = await modal<boolean>(`${verb} ${d.name}？`, (body) => {
    body.append(...lines.map((l) => h("p", { class: "row-sub" }, l)));
  }, { okLabel: verb, onOk: () => true });
  return r === true;
}

export async function render(pane: HTMLElement, ctx: Ctx): Promise<void> {
  let info: AboutInfo;
  try {
    info = await api.about();
  } catch (e) {
    ctx.status(`读取版本信息失败：${e}`, "error");
    pane.append(notice(`读取版本信息失败：${e}`, "warn"));
    return;
  }

  // 打开动作统一走这里：openPath 走的是系统默认程序，失败原因五花八门（没装
  // xdg-open、路径不存在……），每处都得把原因说出来，不能静悄悄没反应
  const open = (path: string, what: string) => async () => {
    try {
      await api.openPath(path);
    } catch (e) {
      ctx.status(`打不开${what}：${e}`, "error");
    }
  };

  // ---------- 程序本身 ----------

  const g = group("划词翻译");
  const head = g.querySelector<HTMLElement>(".group-head")!;
  head.classList.add("about-identity");
  const details = h("div", {}, ...Array.from(head.childNodes),
    h("p", { class: "group-sub" }, `selectionTranslation  ·  v${info.version}  ·  ${OS_LABEL[info.os] ?? info.os}`));
  head.append(brandImage(72), details);
  addRow(
    g,
    h("div", { class: "row row-block" },
      h("details", { class: "license" },
        h("summary", {}, `许可 · ${license.split("\n", 1)[0]}`),
        h("pre", {}, license),
      ),
    ),
  );
  addRow(
    g,
    actionRow("仓库地址", info.repoUrl, button("打开", open(info.repoUrl, "仓库主页"))),
  );
  addRow(
    g,
    actionRow(
      "配置文件",
      `${info.configPath}　含明文 API key，请勿分享。`,
      button("打开所在目录", open(parentDir(info.configPath), "配置目录")),
    ),
  );
  pane.append(g);

  // ---------- 日志 ----------

  const gLog = group(
    "运行日志",
    "排查取词和模型连接问题。分享前请检查是否包含敏感信息。",
  );
  addRow(
    gLog,
    actionRow(
      "日志文件",
      `${info.logPath}　当前 ${info.logSizeKb} KB`,
      button("打开", open(info.logPath, "日志文件")),
    ),
  );
  addRow(
    gLog,
    actionRow("轮转与隐私", "超过 1 MB 自动轮转。旧版日志可能含原文。"),
  );
  pane.append(gLog);

  // ---------- 依赖自检 ----------

  const gDeps = group("依赖自检", "查看当前系统的取词支持和限制。");
  gDeps.id = "deps";
  for (const d of info.deps) {
    const row = statusRow(d.name, d.ok, d.note);
    const act = (label: string, remove: boolean) => {
      const b = button(label, async () => {
        const all = gDeps.querySelectorAll<HTMLButtonElement>("button");
        try {
          if (!await confirmDependency(d, remove)) return;
          all.forEach((x) => (x.disabled = true));
          b.textContent = "处理中…";
          await api.changeDependency(d.id!, remove);
          ctx.status(`${d.name} 已${remove ? "移除" : "就绪"}`);
        } catch (e) {
          ctx.status(String(e), "error");
        }
        // 装到一半失败也要重查，界面以系统的实际状态为准
        if (!gDeps.isConnected) return;
        pane.replaceChildren();
        await render(pane, ctx);
        pane.querySelector("#deps")?.scrollIntoView({ block: "nearest" });
      }, remove ? "normal" : "accent");
      row.lastElementChild!.prepend(b);
    };
    if (d.canRemove) act("移除", true);
    if (d.canInstall) act(d.canRemove && d.id === "ydotool" ? "启用" : "安装", false);
    addRow(gDeps, row);
  }
  pane.append(gDeps);

  const bad = info.deps.filter((d) => !d.ok && d.id !== "ydotool"); // 可选项不算缺
  if (info.deps.length === 0) {
    pane.append(notice("这个平台还没有依赖自检项。", "info"));
  } else if (bad.length === 0) {
    pane.append(notice("必需项都已就绪。取词结果仍取决于目标程序。", "ok"));
  } else {
    pane.append(
      notice(
        `有 ${bad.length} 项没通过：${bad.map((d) => d.name).join("、")}。` +
          "能一键处理的，那一行有按钮；其他的请看说明。",
        "warn",
      ),
    );
  }
}
