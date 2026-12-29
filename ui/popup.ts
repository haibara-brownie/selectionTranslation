import { icons, applyTheme } from "./lib/icons";
/**
 * 翻译弹窗。
 *
 * 只做三件事：把 Rust 给的状态渲染出来、把用户操作转成命令、把流式事件贴到译文区。
 * 任何"业务判断"（该用哪个供应商、提示词怎么渲染、什么算空输入）都在 Rust 侧，
 * 这里不做第二套。
 */

import { invoke, Channel } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";

import { enhanceAll } from "./lib/dropdown";
import { startTour, syncTour } from "./lib/tour";
import { buildSteps } from "./lib/tour-steps";

type PromptOption = { id: string; name: string; icon: string };
type ProviderOption = { id: string; name: string; model: string; models: string[] };

type UiState = {
  css: string;
  prompts: PromptOption[];
  activePrompt: string;
  providers: ProviderOption[];
  activeProvider: string;
  targetLang: string;
  selectionMode: string;
  configured: boolean;
  /** 首次使用提示还没被关掉 */
  onboarding: boolean;
  /** 当前生效的快捷键 [翻译, 设置]，来自后端 —— 不在前端写死 */
  hotkeys: [string, string];
  /** "linux" | "macos" | "windows" */
  os: string;
};

/**
 * 一轮翻译请求。
 *
 * `text` 到这儿时**已经是取好词的结果** —— 取词归 Rust，而且必须赶在这个窗口拿到
 * 焦点之前做完，否则模拟出来的复制键会发给我们自己。取不到就带着 `error` 过来，
 * 界面把原因显示出来并让用户直接手输。
 */
type TranslateRequest = {
  text: string | null;
  inputMode: boolean;
  error: string | null;
};

type UiEvent =
  | { kind: "delta"; text: string }
  | { kind: "done" }
  | { kind: "error"; message: string };

const el = <T extends HTMLElement>(id: string): T => {
  const node = document.getElementById(id);
  if (!node) throw new Error(`页面里没有 #${id}`);
  return node as T;
};

const ui = {
  clipboard: el<HTMLButtonElement>("clipboard"),
  language: el<HTMLSelectElement>("language"),
  pin: el<HTMLButtonElement>("pin"),
  notice: el<HTMLDivElement>("notice"),
  source: el<HTMLTextAreaElement>("source"),
  output: el<HTMLDivElement>("output"),
  srcCount: el<HTMLSpanElement>("src-count"),
  spinner: el<HTMLSpanElement>("spinner"),
  status: el<HTMLSpanElement>("status"),
  prompt: el<HTMLSelectElement>("prompt"),
  model: el<HTMLSelectElement>("model"),
  theme: el<HTMLStyleElement>("theme"),
  retranslate: el<HTMLButtonElement>("retranslate"),
  copy: el<HTMLButtonElement>("copy"),
  settings: el<HTMLButtonElement>("settings"),
  close: el<HTMLButtonElement>("close"),
};

let state: UiState | null = null;
/** 当前这轮翻译的序号。切提示词导致重译时，旧的那轮回来的分片要丢掉。 */
let run = 0;
let draft = true;
let languages: [string, string][] = [];
let statusTimer = 0;
function notice(title = "", body = "") {
  ui.notice.hidden = !title;
  ui.notice.querySelector("strong")!.textContent = title;
  ui.notice.querySelector("p")!.textContent = body;
  ui.output.hidden = !!title;
}
function invalidate() {
  ++run;
  draft = true;
  setBusy(false);
  ui.copy.disabled = true;
  ui.copy.classList.remove("copied");
  ui.output.replaceChildren();
  ui.output.classList.remove("error", "result-in");
  notice();
  setStatus("");
}

const win = getCurrentWindow();

function setStatus(text: string, isError = false) {
  clearTimeout(statusTimer);
  ui.status.textContent = text;
  if (text) statusTimer = window.setTimeout(() => { ui.status.textContent = ""; }, isError ? 4600 : 1700);
  ui.status.classList.toggle("error", isError);
}

function setBusy(busy: boolean) {
  ui.spinner.hidden = !busy;
  ui.output.setAttribute("aria-busy", String(busy));
  ui.output.classList.toggle("streaming", busy);
  // 收尾时把"已经在写"的标记摘掉，下一轮重新由第一个分片打上
  if (!busy) ui.output.classList.remove("typing");
}

/** 弹窗外壳。进场/退场动画都做在它身上（mac 上窗口不透明，动不了窗口本身）。 */
const shell = document.querySelector<HTMLElement>(".shell")!;

// A reuse event can arrive before IPC finishes refreshing the model list.
// Cancel the old exit synchronously, not after that await.
const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
let closeTimer: number | undefined;

function playEnter() {
  clearTimeout(closeTimer);
  closeTimer = undefined;
  document.documentElement.classList.remove("leaving");
  shell.classList.remove("enter");
  void shell.offsetWidth;
  shell.classList.add("enter");
}

function dismiss() {
  if (closeTimer !== undefined) return;
  ++run;
  draft = true;
  document.documentElement.classList.add("leaving");
  const finish = () => {
    invalidate();
    ui.source.value = "";
    updateCount();
    void win.close();
  };
  if (reduced.matches) { closeTimer = 0; finish(); }
  else closeTimer = window.setTimeout(finish, 95);
}

/** 等首个 token 的那几百毫秒里的占位 */
function showSkeleton() {
  const box = document.createElement("div");
  box.className = "skeleton";
  for (let i = 0; i < 3; i++) {
    const line = document.createElement("div");
    line.className = "skeleton-line";
    box.append(line);
  }
  ui.output.replaceChildren(box);
}

function clearSkeleton() {
  ui.output.querySelector(".skeleton")?.remove();
}

function updateCount() {
  const n = [...ui.source.value].length;
  ui.srcCount.textContent = n > 0 ? `${n} 字` : "";
}

/**
 * 新手引导。
 *
 * 从 T-13 那张静态卡片换成了**跨窗口的分步指引** —— 静态卡片只能"告诉你有哪些键"，
 * 解决不了本程序真正的门槛：一个供应商都没配的时候，按什么键都翻不出东西。
 *
 * 快捷键一律来自后端（`s.hotkeys`），三个平台不同、用户还能改，写死就是教错人。
 */
async function startOnboarding(s: UiState) {
  if (!s.onboarding) return;

  const steps = buildSteps({ hotkeys: s.hotkeys, os: s.os });
  await startTour({
    window: "popup",
    steps,
    getStep: () => invoke<number>("tour_step"),
    setStep: async (step) => {
      await invoke("set_tour_step", { step });
      // 第 3 步开始在设置窗口里，顺手替用户开一下 —— 让他自己找齿轮
      // 就等于引导断在这儿了
      if (steps[step]?.window === "settings") {
        try {
          await invoke("open_settings", { page: "providers" });
        } catch (e) {
          setStatus(String(e), true);
        }
      }
    },
    finish: async () => {
      try {
        await invoke("dismiss_onboarding");
      } catch (e) {
        setStatus(`引导已关闭，但没能记住（${e}）`, true);
      }
    },
  });
}

function renderState(s: UiState) {
  state = s;
  applyTheme(ui.theme, s.css);
  ui.clipboard.hidden = true;
  const options = [...languages];
  if (!options.some(([v]) => v === s.targetLang)) options.unshift([s.targetLang, s.targetLang]);
  ui.language.replaceChildren(...options.map(([v, label]) => new Option(label, v, false, v === s.targetLang)));

  ui.prompt.replaceChildren(
    ...s.prompts.map((p) => {
      const o = document.createElement("option");
      o.value = p.id;
      o.textContent = p.name;
      o.selected = p.id === s.activePrompt;
      return o;
    }),
  );

  const provider = s.providers.find((p) => p.id === s.activeProvider);
  const models = provider?.models ?? [];
  ui.model.replaceChildren(
    ...models.map((m) => {
      const o = document.createElement("option");
      o.value = m;
      o.textContent = m;
      o.selected = m === provider?.model;
      return o;
    }),
  );
  if (!provider?.model || !models.includes(provider.model)) ui.model.selectedIndex = -1;
  ui.model.disabled = models.length === 0;

  ui.model.title = providerLabel();
}

async function translate() {
  const text = ui.source.value;
  if (text.trim() === "") {
    setStatus("没有可翻译的内容", true);
    return;
  }
  if (!state?.configured) {
    setStatus("还没有配置模型供应商，先去设置里加一个", true);
    return;
  }

  if (!ui.model.value) {
    notice("没有可用模型", "请在供应商中勾选模型并指定默认项，再点击翻译。");
    return;
  }
  draft = false;
  notice();
  setStatus("");
  ui.copy.disabled = true;
  ui.copy.classList.remove("copied");
  const mine = ++run;
  ui.output.classList.remove("error", "result-in");
  showSkeleton();
  setBusy(true);
  ui.output.scrollTop = 0;

  const channel = new Channel<UiEvent>();
  let stream: Text | undefined;
  channel.onmessage = (ev) => {
    if (mine !== run) return; // 已经被更新的一轮取代了

    switch (ev.kind) {
      case "delta": {
        if (!ev.text) break;
        if (!stream) {
          clearSkeleton();
          stream = document.createTextNode("");
          ui.output.append(stream);
          ui.output.classList.add("typing", "result-in");
        }
        stream.appendData(ev.text);
        // 只在已经贴着底部时才跟着滚，否则会打断用户往回看
        if (ui.output.scrollTop > 0 && isNearBottom(ui.output)) ui.output.scrollTop = ui.output.scrollHeight;
        break;
      }
      case "done":
        // 一个分片都没来过（空响应）时骨架屏还挂着，收尾时兜一下
        clearSkeleton();
        setBusy(false);
        ui.copy.disabled = !ui.output.textContent;
        if (ui.copy.disabled) notice("没有收到译文", "请检查模型设置，或点击翻译重试。");
        break;
      case "error":
        setBusy(false);
        ui.output.classList.add("error");
        ui.output.textContent = ev.message;
        setStatus("翻译失败", true);
        break;
    }
  };

  try {
    await invoke("translate", { text, providerId: state.activeProvider, model: ui.model.value, promptId: ui.prompt.value, targetLang: ui.language.value, onEvent: channel });
  } catch (e) {
    if (mine !== run) return;
    setBusy(false);
    ui.output.classList.add("error");
    ui.output.textContent = String(e);
    setStatus("翻译失败", true);
  }
}

function providerLabel(): string {
  if (!state) return "";
  const p = state.providers.find((x) => x.id === state!.activeProvider);
  return p ? `${p.name} · ${p.model}` : "";
}

function isNearBottom(node: HTMLElement): boolean {
  return node.scrollHeight - node.scrollTop - node.clientHeight < 40;
}

async function copyOutput() {
  const text = ui.output.textContent ?? "";
  if (!text || ui.copy.disabled) return;
  const mine = run;
  try {
    await writeText(text);
    if (mine !== run) return;
    ui.copy.classList.remove("copied");
    void ui.copy.offsetWidth;
    ui.copy.classList.add("copied");
    setStatus("译文已复制");
  } catch { setStatus("复制失败，请手动选择译文复制", true); }
}

function wire() {
  icons();
  ui.source.addEventListener("input", () => {
    invalidate();
    updateCount();
  });
  ui.pin.addEventListener("click", async () => {
    const next = ui.pin.getAttribute("aria-pressed") !== "true";
    try {
      await win.setAlwaysOnTop(next);
      ui.pin.setAttribute("aria-pressed", String(next));
      ui.pin.title = next ? "取消置顶" : "窗口置顶";
    } catch { setStatus("当前系统无法更改置顶状态", true); }
  });
  ui.clipboard.addEventListener("click", async () => {
    invalidate();
    const mine = run;
    ui.source.value = "";
    updateCount();
    try {
      const text = await invoke<string>("preview_clipboard");
      if (mine !== run) return;
      ui.source.value = text;
      updateCount();
      notice("预览中，尚未发送", "请核对原文，移除敏感信息。点击「翻译」后会发送给当前模型。");
    } catch (e) {
      if (mine === run) notice("无法预览剪贴板", String(e));
    }
  });
  ui.language.addEventListener("change", () => {
    if (!draft) void translate();
  });

  ui.retranslate.addEventListener("click", translate);
  ui.copy.addEventListener("click", copyOutput);
  ui.close.addEventListener("click", dismiss);
  ui.settings.addEventListener("click", async () => {
    try {
      await invoke("open_settings", { page: null });
    } catch (e) {
      setStatus(String(e), true);
    }
  });

  ui.prompt.addEventListener("change", async () => {
    const mine = run;
    try {
      await invoke("set_active_prompt", { id: ui.prompt.value });
      if (mine === run && !draft) void translate();
    } catch (e) { setStatus(String(e), true); }
  });

  ui.model.addEventListener("change", async () => {
    if (!state) return;
    const providerId = state.activeProvider;
    if (!providerId) return;
    const mine = run;
    try {
      await invoke("set_active_model", { providerId, model: ui.model.value });
    } catch (e) { setStatus(String(e), true); return; }
    if (mine !== run) return;
    const p = state.providers.find((x) => x.id === providerId);
    if (p) p.model = ui.model.value;
    ui.model.title = providerLabel();
    if (!draft) void translate();
  });

  document.addEventListener("keydown", (e) => {
    if (e.isComposing || e.defaultPrevented) return;
    if (!ui.clipboard.hidden && (e.ctrlKey || e.metaKey) && e.key.toLowerCase()==="v" && e.target!==ui.source) {
      e.preventDefault();
      ui.clipboard.click();
      return;
    }
    if (e.key === "Escape") {
      // 引导气泡自己带「跳过」，不劫持 Esc —— 引导是浮层不是模态，
      // 底下的功能照常能用，Esc 就该照常关窗
      dismiss();
      return;
    }
    if ((e.key === "Enter" && (e.ctrlKey || e.metaKey)) || e.key === "F5") {
      e.preventDefault();
      translate();
      return;
    }
    // Ctrl+C：有选区时让浏览器自己复制，没选区才复制整段译文
    if (e.key.toLowerCase() === "c" && (e.ctrlKey || e.metaKey) && !window.getSelection()?.toString() && !(e.target === ui.source && ui.source.selectionStart !== ui.source.selectionEnd)) {
      e.preventDefault();
      copyOutput();
    }
  });
}

/** 走一轮：把请求里的文本放进原文框，能翻就翻 */
async function apply(req: TranslateRequest) {
  invalidate();
  ui.source.value = req.text ?? "";
  updateCount();
  ui.source.scrollTop = 0;
  if (req.inputMode) ui.source.focus();
  ui.clipboard.hidden = state?.os !== "windows" || state.selectionMode === "primary"
    || !!req.error?.includes("受保护") || (!req.error && !req.inputMode);
  if (!state?.configured) {
    notice(req.error || "尚未连接模型", "打开设置 → 供应商，添加或启用供应商后再翻译。");
    return;
  }
  if (req.error !== null) {
    const guarded = req.error.includes("受保护");

    notice(req.error, state.os !== "windows" ? "可以粘贴到原文框，核对后再点击翻译。" : guarded ? "" : ui.clipboard.hidden
      ? "可将要翻译的文字粘贴到原文框。"
      : "在原应用复制，点「预览剪贴板」后确认翻译。也可在设置 → 通用开启取词助手。");
    return;
  }
  if (!req.inputMode && req.text) await translate();
}

async function boot() {
  wire();
  // 语言、翻译风格与模型共用自绘下拉。
  // mac 上是个 NSMenu，跟窗口里的深色卡片完全两套东西（见 lib/dropdown.ts）
  enhanceAll();

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  const [s, launch, langs] = await Promise.all([
    invoke<UiState>("load_state", { systemDark }),
    invoke<TranslateRequest>("launch_args"),
    invoke<[string, string][]>("target_langs"),
  ]);
  languages = langs;
  renderState(s);

  // 系统明暗变了要跟着换（主题设成"跟随系统"时才有效果，Rust 侧会判断）
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", async (e) => {
    const next = await invoke<UiState>("load_state", { systemDark: e.matches });
    applyTheme(ui.theme, next.css);
  });

  // 常驻模式下窗口是复用的：第二次按快捷键不会重建 webview（那要几百毫秒，
  // 划词翻译最忌讳这个），Rust 取完词直接发事件过来换一批内容。
  await listen("seltrans://providers", async () => {
    const next = await invoke<UiState>("load_state", { systemDark: dark() });
    const changed = state?.activeProvider !== next.activeProvider ||
      ui.model.value !== next.providers.find(p => p.id === next.activeProvider)?.model;
    const allowPreview = !ui.clipboard.hidden && next.selectionMode !== "primary";
    renderState(next);
    ui.clipboard.hidden = !allowPreview;
    if (changed) {
      invalidate();
      notice(ui.model.value ? "模型已更改" : "没有可用模型",
        ui.model.value ? "核对原文和当前模型后，点击翻译。" : "打开设置，在供应商中选择可见模型。");
    }
  });

  await listen<TranslateRequest>("seltrans://translate", async (ev) => {
    invalidate();
    ui.source.value = "";
    updateCount();
    playEnter();
    const mine = run;
    // 配置可能在设置页里改过了，顺手刷一遍供应商/提示词/配色
    try {
      const next = await invoke<UiState>("load_state", { systemDark: dark() });
      if (mine !== run) return;
      renderState(next);
    } catch {
      // 刷不动就用旧的接着跑，别把这一轮翻译卡死
    }
    if (mine !== run) return;
    await apply(ev.payload);
    // 用户可能刚在设置窗口里把引导推进了几步，回到弹窗要接上
    await syncTour();
  });

  if (run !== 0) return;
  playEnter();
  await apply(launch);

  // 引导放在最后：翻译先跑起来，引导盖在上面。反过来会让第一次打开
  // 白等一秒才看到译文开始流。
  await startOnboarding(s);
}

const dark = () => window.matchMedia("(prefers-color-scheme: dark)").matches;

boot().catch((e) => {
  setStatus(`启动失败：${e}`, true);
});
