/**
 * 「供应商」页：模型供应商的增删改、模型列表拉取、连通性测试。
 *
 * 对照 GTK 版的 `src/settings_ui.rs::rebuild_providers / edit_provider / pick_model`。
 *
 * 两条贯穿全页的原则：
 * 1. **模型名不写死**。各家迭代太快（deepseek-chat 已停用、moonshot-v1 要退役），
 *    一律靠「拉取模型」实时从服务端取，拉到的顺手缓存进 `provider.models`。
 * 2. **API key 只出现在 password 输入框里**。状态栏、日志、错误提示一概不带它。
 */

import { draftOf, visible, inventory, normalize, toggle, refreshed, addManual } from "./models";
import { api, newId, type Provider, type ProviderPreset } from "../lib/api";
import {
  actionRow,
  addRow,
  button,
  comboRow,
  entryRow,
  group,
  h,
  notice,
  textAreaRow,
} from "../lib/dom";
import { confirm, modal, type Ctx } from "../lib/shell";

/**
 * 给控件挂一个稳定的 id，供新手引导定位。
 *
 * 引导的锚点必须是**稳定的 id**，不能用 `.rows > .row:nth-child(2)` 这种位置
 * 选择器 —— 中间加一行就指错地方了。挂 id 是零成本，还能自说明"这里被引导指着"。
 */
function tourAnchor<T extends HTMLElement>(el: T, id: string): T {
  el.id = id;
  return el;
}

/** 接口协议。选错了不会报"协议不对"，只会 404，所以副标题里要点明 */
const KINDS: [string, string][] = [
  ["openai", "OpenAI 兼容 · /chat/completions"],
  ["anthropic", "Anthropic · /v1/messages"],
];

/** 一次最多渲染多少个模型 —— 聚合平台动辄上千个，全画出来会卡住界面 */
const MAX_ITEMS = 300;

// ---------------------------------------------------------------- 列表页

export async function render(pane: HTMLElement, ctx: Ctx): Promise<void> {
  let presets: ProviderPreset[] = [];
  try {
    presets = await api.providerPresets();
  } catch (e) {
    // 预设拉不到不该让整页白掉：已有供应商照样能改，只是新建时少了自动填充
    ctx.status(`读取供应商预设失败：${e}`, "error");
  }

  const g = group(
    "连接管理",
    "翻译请求只发给使用中的供应商。编辑时可拉取可用模型。",
  );

  addRow(
    g,
    actionRow(
      "添加供应商",
      "从预设开始，或配置自定义接口。",
      tourAnchor(button("添加", () => void addProvider(ctx, presets), "accent"), "tour-add-provider"),
    ),
  );

  const providers = ctx.config.providers;
  // 配置里 activeProvider 可能是空串（首次运行）；此时按 GTK 版的规矩认第一个
  const active = ctx.config.activeProvider !== "" ? ctx.config.activeProvider : (providers[0]?.id ?? "");

  if (providers.length && !providers.some(p => p.id === active)) {
    addRow(g, actionRow("尚未启用供应商", "请明确选择下一家供应商。翻译已暂停。"));
  }
  if (providers.length === 0) {
    addRow(
      g,
      h(
        "div",
        { class: "empty" },
        "还没有配置任何供应商。点上面的「添加」挑一家（DeepSeek、智谱、Kimi… 或自定义），填上 API key 就能用了。",
      ),
    );
  }

  for (const p of providers) {
    const current = p.id === active;
    const tail: (Node | string)[] = [];
    if (current) {
      tail.push(h("span", { class: "badge" }, "使用中"));
    } else {
      tail.push(
        button("启用", () => {
          ctx.config.activeProvider = p.id;
          ctx.save();
          ctx.status(`已切换到「${p.name}」`);
          ctx.rerender();
        }),
      );
    }
    const draft = draftOf(p);
    const manage = button(`模型 ${visible(draft).length}/${inventory(draft).length}`, async () => {
      const next = await pickModels(p);
      if (!next) return;
      Object.assign(p, next);
      ctx.save();
      ctx.rerender();
    });
    manage.classList.add("manage-models");
    tail.push(manage, button("编辑", () => void editProvider(ctx, draftOf(p), false, presets)));
    tail.push(button("删除", () => void removeProvider(ctx, p.id, p.name), "danger"));

    const row = actionRow(p.name !== "" ? p.name : "未命名供应商", describe(p), ...tail);
    if (current) row.classList.add("current");
    addRow(g, row);
  }

  pane.append(g);
}

/** 列表行的副标题：模型 · key 有没有填 · base_url 的主机名 */
function describe(p: Provider): string {
  const model = draftOf(p).model || "无可用模型";
  const key = p.apiKey.trim() !== "" ? "key 已填" : "未填 key";
  return `${model} · ${key} · ${hostOf(p.baseUrl)}`;
}

function hostOf(baseUrl: string): string {
  try {
    return new URL(baseUrl).host;
  } catch {
    // 用户可能还没填完 / 填了个不合法的地址，原样显示比抛错强
    return baseUrl !== "" ? baseUrl : "未填 base_url";
  }
}

async function removeProvider(ctx: Ctx, id: string, name: string): Promise<void> {
  const yes = await confirm("删除供应商？", `「${name}」的配置和 API key 会一并删除，此操作不可撤销。`);
  if (!yes) return;

  ctx.config.providers = ctx.config.providers.filter((x) => x.id !== id);
  // 删掉的正好是当前启用项时得改指向，否则翻译会去调一个已经不存在的供应商
  if (ctx.config.activeProvider === id) {
    ctx.config.activeProvider = ctx.config.providers[0]?.id ?? "";
  }
  ctx.save();
  ctx.status(`已删除「${name}」`);
  ctx.rerender();
}

// ---------------------------------------------------------------- 添加流程

async function addProvider(ctx: Ctx, presets: ProviderPreset[]): Promise<void> {
  const list = withCustom(presets);
  const preset = await pickPreset(ctx, list);
  if (preset === null) return;

  await editProvider(
    ctx,
    {
      id: newId("p"),
      name: preset.name,
      preset: preset.id,
      kind: preset.kind !== "" ? preset.kind : "openai",
      baseUrl: preset.baseUrl,
      apiKey: "",
      model: "",
      models: [],
      visibleModels: null,
      manualModels: [],
      extraBody: "",
    },
    true,
    list,
  );
}

/** 预设里本来就带一项 custom；万一后端没给（版本不匹配），补一个兜底，别让"自定义"这条路断掉 */
function withCustom(presets: ProviderPreset[]): ProviderPreset[] {
  if (presets.some((p) => p.id === "custom")) return presets;
  return [
    ...presets,
    {
      id: "custom",
      name: "自定义（OpenAI 兼容）",
      kind: "openai",
      baseUrl: "",
      keysUrl: "",
      hint: "任何提供 OpenAI 兼容 /chat/completions 接口的服务都可以填在这里。",
    },
  ];
}

function pickPreset(ctx: Ctx, presets: ProviderPreset[]): Promise<ProviderPreset | null> {
  return modal<ProviderPreset>("选一家供应商", (body, done) => {
    const g = group(
      "内置预设",
      "选中后自动填好接口类型和 base_url。下面的说明里写了各家哪个模型适合划词、哪个已经停用。",
    );
    for (const p of presets) {
      const tail: (Node | string)[] = [];
      if (p.keysUrl !== "") tail.push(button("申请 Key", () => void openUrl(ctx, p.keysUrl)));
      tail.push(button("选这个", () => done(p), "accent"));
      addRow(g, actionRow(p.name, p.hint, ...tail));
    }
    body.append(g);
  });
}

async function openUrl(ctx: Ctx, url: string): Promise<void> {
  try {
    await api.openPath(url);
  } catch (e) {
    ctx.status(`打不开 ${url}：${e}`, "error");
  }
}

// ---------------------------------------------------------------- 编辑对话框

async function editProvider(
  ctx: Ctx,
  draft: Provider,
  isNew: boolean,
  presets: ProviderPreset[],
): Promise<void> {
  const preset = presets.find((x) => x.id === draft.preset);

  // 对话框内的结果条：测试结果、拉取失败的原文、保存时的校验提示都往这儿写。
  // 不用 ctx.status 是因为状态栏被模态遮罩压在底下，用户不一定看得见。
  const result = notice("", "info");
  result.hidden = true;
  const say = (text: string, kind: "info" | "warn") => {
    result.hidden = false;
    result.className = `notice ${kind}`;
    result.textContent = text;
  };

  // dom.ts 的 entryRow 只返回整行，拿不到里面的 input；拉取模型要往回写值，只能捞一下


  const saved = await modal<boolean>(
    isNew ? "添加供应商" : "编辑供应商",
    (body) => {
      if (preset) {
        const hg = group("预设说明");
        const tail: (Node | string)[] = [];
        if (preset.keysUrl !== "") {
          tail.push(button("申请 API Key", () => void openUrl(ctx, preset.keysUrl)));
        }
        addRow(hg, actionRow(preset.name, preset.hint, ...tail));
        body.append(hg);
      }

      const g = group("连接");
      addRow(
        g,
        entryRow("名称", draft.name, (v) => { draft.name = v; }, {
          placeholder: "显示在列表里的名字",
        }),
      );
      addRow(
        g,
        comboRow("接口类型", "填错不会提示协议不对，只会 404", KINDS, draft.kind, (v) => {
          draft.kind = v;
        }),
      );
      addRow(
        g,
        entryRow("base_url", draft.baseUrl, (v) => { draft.baseUrl = v; }, {
          placeholder: "https://api.example.com/v1",
        }),
      );
      addRow(
        g,
        tourAnchor(
          entryRow("API Key", draft.apiKey, (v) => { draft.apiKey = v; }, {
            password: true,
            subtitle: "只写进本机配置文件，不会出现在日志或状态栏里",
          }),
          "tour-api-key",
        ),
      );

      const modelInfo = h("div", {class:"model-info"});
      const summary = () => {
        modelInfo.textContent = (draft.model || "无可用模型") + " · " +
          (draft.visibleModels === null ? "全部可见" : `已选 ${visible(draft).length} / ${inventory(draft).length}`);
      };
      const manage = button("管理模型", async () => {
        const next = await pickModels(draft);
        if (next) { Object.assign(draft, next); summary(); }
      });
      manage.classList.add("manage-models");
      const modelRow = actionRow("默认模型", undefined, manage);
      modelRow.querySelector(".row-text")!.append(modelInfo);
      summary();
      addRow(g, modelRow);

      const fetchBtn = tourAnchor(button("拉取模型", () => void doFetch()), "tour-fetch-models");
      const testBtn = tourAnchor(button("测试连接", () => void doTest()), "tour-test-conn");
      addRow(
        g,
        actionRow(
          "模型列表 / 连通性",
          "两个都会真的发一次网络请求，慢的时候要等几秒",
          fetchBtn,
          testBtn,
        ),
      );
      body.append(g);

      const eg = group("高级");
      addRow(
        eg,
        textAreaRow(
          "附加请求体（JSON 对象，可留空）",
          draft.extraBody,
          (v) => { draft.extraBody = v; },
          '这里填的键会原样合并进请求体，用来塞各家特有的参数，例如 {"reasoning_effort": "none"}。' +
            '注意：程序默认不发 temperature（Claude 当前世代收到会直接 400），确实需要就在这里自己加 {"temperature": 0.3}。',
        ),
      );
      body.append(eg);
      body.append(result);

      /** 两个网络按钮期间一起禁用：并发点两下既浪费额度，回来的顺序也没法保证 */
      async function busy(btn: HTMLButtonElement, label: string, run: () => Promise<void>) {
        const original = btn.textContent ?? "";
        manage.disabled = true;
        fetchBtn.disabled = true;
        testBtn.disabled = true;
        btn.textContent = label;
        try {
          await run();
        } finally {
          manage.disabled = false;
          fetchBtn.disabled = false;
          testBtn.disabled = false;
          btn.textContent = original;
        }
      }

      async function doFetch() {
        await busy(fetchBtn, "拉取中…", async () => {
          let models: string[];
          try {
            models = await api.listModels(draft);
          } catch (e) {
            // 服务端原文照抄。401/404 的响应体是排查 key 填错、base_url 少写 /v1 的主要线索
            say(`拉取模型失败：${e}`, "warn");
            return;
          }
          if (models.length === 0) {
            say("服务端返回了空的模型列表，可能这个 key 还没开通任何模型。", "warn");
            return;
          }
          if (!body.isConnected) return;
          const next = await pickModels(refreshed(draft, models));
          if (!next) return;
          Object.assign(draft, next);
          summary();
          say(`已更新清单，${visible(draft).length} 个模型可见。保存供应商后生效。`, "info");
        });
      }

      async function doTest() {
        if (!draft.model || !visible(draft).includes(draft.model)) {
          say("请先选择可见的默认模型。", "warn");
          return;
        }
        await busy(testBtn, "请求中…", async () => {
          say("正在请求，等一下…", "info");
          try {
            const reply = await api.testConnection(draft);
            say(`✅ 连通。模型回了：${reply}`, "info");
          } catch (e) {
            say(`❌ 连接失败：${e}`, "warn");
          }
        });
      }
    },
    {
      okLabel: isNew ? "添加" : "保存",
      // 校验不过就返回 null —— modal() 靠这个把对话框留在原地，不然用户填的东西全没了
      onOk: () => {
        if (draft.name.trim() === "") {
          say("名称不能为空。", "warn");
          return null;
        }
        if (draft.baseUrl.trim() === "") {
          say("base_url 不能为空。", "warn");
          return null;
        }
        const extra = draft.extraBody.trim();
        if (extra !== "") {
          let parsed: unknown;
          try {
            parsed = JSON.parse(extra);
          } catch (e) {
            say(`附加请求体不是合法 JSON：${e}`, "warn");
            return null;
          }
          // 必须是对象：数组和裸标量没法合并进请求体，存进去只会在调用时炸
          if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
            say('附加请求体必须是 JSON 对象，例如 {"reasoning_effort": "none"}。', "warn");
            return null;
          }
        }
        draft.name = draft.name.trim();
        draft.baseUrl = draft.baseUrl.trim();
        draft.extraBody = extra;
        return true;
      },
    },
  );

  if (saved !== true) return;

  const at = ctx.config.providers.findIndex((x) => x.id === draft.id);
  if (at >= 0) ctx.config.providers[at] = draft;
  else ctx.config.providers.push(draft);
  if (ctx.config.activeProvider === "") ctx.config.activeProvider = draft.id;

  ctx.save();

  ctx.rerender();
}

// ---------------------------------------------------------------- 模型选择框

/** The editor always owns a deep draft, including when opened inside the connection form. */
async function pickModels(provider: Provider): Promise<Provider | null> {
  const d = draftOf(provider);
  return modal<Provider>(`显示模型 · ${d.name || "新供应商"}`, (body) => {
    const summary = h("div", {class:"model-summary", role:"status"});
    const search = h("input", {class:"entry", type:"search", "aria-label":"搜索模型", placeholder:"搜索模型 ID", spellcheck:"false"});
    const list = h("div", {class:"model-list"});
    const custom = h("input", {class:"entry", "aria-label":"手填模型 ID", placeholder:"手填模型 ID", spellcheck:"false"});
    const add = () => {
      if (!custom.value.trim()) return;
      addManual(d,custom.value);
      custom.value = "";
      search.value = "";
      draw();
    };
    custom.addEventListener("keydown", e => {
      if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); add(); }
    });
    const set = (ids: string[] | null) => { d.visibleModels=ids; normalize(d); draw(); };
    const tools = h("div",{class:"model-tools"},search,
      button("全选当前",()=>set(inventory(d))), button("清空",()=>set([])),
      button("恢复全部",()=>set(null)));
    const hint = h("p",{class:"group-sub"},"全选当前只包含现有模型。恢复全部后，新增模型也会显示。取消勾选不会删除模型。");
    const draw = (changedId?: string) => {
      const ids = inventory(d);
      const available = new Set(visible(d));
      const q = search.value.trim().toLowerCase();
      const matches = ids.filter(id => id.toLowerCase().includes(q));
      const count = d.visibleModels === null ? "全部可见" : "自定义清单";
      const missing = d.visibleModels ? d.visibleModels.length - available.size : 0;
      summary.replaceChildren(h("b",{},count),h("span",{},`已选 ${available.size} / ${ids.length}${missing > 0 ? " · 暂缺 "+missing : ""}`),
        h("span",{class:"model-active"},d.model ? "默认 · "+d.model : "无可用模型，翻译将停用"));
      const scroll = list.scrollTop;
      list.replaceChildren();
      for(const id of matches.slice(0,MAX_ITEMS)) {
        const box = h("input",{type:"checkbox","aria-label":id});
        box.checked = available.has(id);
        box.addEventListener("change",()=>{
          toggle(d,id,box.checked);
          draw(id);
          Array.from(list.querySelectorAll("input")).find(n=>n.getAttribute("aria-label")===id)?.focus({preventScroll:true});
        });
        const row = h("div",{class:"model-line"},h("label",{},box,h("span",{title:id},id)));
        if (changedId === id) row.classList.add("choice-changed");
        if (d.manualModels.includes(id)) row.append(h("small",{},"手填"));
        if (id===d.model) row.append(h("span",{class:"badge"},"默认"));
        else if (box.checked) row.append(button("设为默认",()=>{d.model=id;draw(id);}));
        else row.append(h("small",{},"隐藏"));
        list.append(row);
      }
      if (!matches.length) list.append(h("div",{class:"empty"},ids.length?"没有匹配的模型":"请先手填模型，或在编辑页拉取模型。"));
      if (matches.length>MAX_ITEMS) list.append(h("div",{class:"empty"},"仅显示前 300 项，请搜索缩小范围。"));
      list.scrollTop=scroll;
    };
    search.addEventListener("input",()=>{list.scrollTop=0;draw();});
    body.append(summary,tools,hint,list,h("div",{class:"model-tools"},custom,button("添加并设为默认",add)));
    draw();
  }, {okLabel:"保存清单",onOk:()=>d});
}
