# 从 GTK 版切到 Tauri 版（已完成）

**迁移在 0.3.0 完成，GTK 代码在 0.3.3 删除。** 这份文档留作记录：当时为什么切、
怎么切的、以及万一要退回去怎么退。日常开发不用读它，看
[`架构.md`](架构.md) 就够了。

---

## 为什么切

GTK4 / libadwaita 只在 Linux 上够用。要支持 macOS 和 Windows，界面层得换成三家
系统都有原生 WebView 的方案。真正让这件事可行的是**在换界面之前先做了 P0**：
把业务逻辑抽成不依赖任何 GUI 工具包的 `seltrans-core`。换界面时核心那半边原样
搬走，只重写了界面和平台胶水。

| 阶段 | 内容 |
|---|---|
| P0 | 抽出 `seltrans-core`，核心逻辑与 GUI 解耦 |
| P1 | Tauri 骨架 + 翻译弹窗 |
| P2 | 设置界面四页搬到 Tauri |
| P3 | mac / Windows 取词、托盘、自启、单实例 |
| P4 | 三平台打包 CI |
| P5 | Tauri 版取代 GTK 版成为发布产物（0.3.0），删掉 GTK 代码（0.3.3） |

## 切换期是怎么安排的

两个二进制**共用同一份配置和日志**，可以随时来回切、互不影响。所以切换不是
一刀切，而是先让 Tauri 版和 GTK 版并存了一段时间，日常用下来没问题才换掉
`install.sh` 的构建目标。**下次真要再换界面，这条仍然值得照做。**

换掉的时候动了这几处：

- 编译目标换成 `src-tauri`；装进去的名字**仍叫 `seltrans`**，这样 niri 配置里的
  `spawn "seltrans" "popup"` 不用改（迁移期二进制一度叫 `seltrans-tauri`，
  是为了跟并存的 GTK 版错开，0.3.3 删掉 GTK 版之后改回 `seltrans`）
- 运行时依赖 `gtk4 libadwaita` → `webkit2gtk-4.1 gtk3`
  （**不需要 libayatana-appindicator**：Linux 托盘走 ksni，纯 D-Bus）
- 构建依赖多了 `nodejs` 和 `pnpm`

## 怎么退回去

```bash
git checkout v0.1.0-gtk
./install.sh
```

配置文件格式没变，退回去之后设置全在。那个 tag 就是为这件事打的。

## 从这次迁移里留下来的坑

**别用 `cargo build --release` 编 Tauri 版。** 那样编出来的二进制**跑不起来**：
窗口一片空白，左上角写着 `Could not connect to localhost. Connection refused`。

原因是 Tauri 靠 `tauri` 依赖有没有开 `custom-protocol` 特性来判断 dev / 生产
（`tauri` 的 build.rs：`let dev = !has_feature("custom-protocol")`）。只有
`tauri build` 会加上这个特性；不加就走 `devUrl`，去连一个没起的 vite。
**跟 `--release` 与否无关**，这一点最容易误判。

**mac 托盘图标不是模板图标。** 现有图标是彩色的，切成单色会变成两坨看不出内容
的黑块。真要做模板图标得另配一张 `icons/tray-mono.png`，当时没做。
