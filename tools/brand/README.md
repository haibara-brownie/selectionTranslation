# 双层译文 · 品牌资源

三个自包含 SVG 直接定义卡片、字形和轮廓。A 与「文」是手绘路径，无文本元素、外部文件或字体请求。图标画板透明，原对比稿不参与构建。

| 源文件 | 用途 |
|---|---|
| data/xyz.brownie.SelectionTranslation.svg | 主图标。渐变底、倾斜卡片、边缘反光与层间阴影 |
| data/tray-small.svg | 简化的彩色双卡。Windows、Linux 托盘，小规格应用图标，窗口标题栏及站点图标 |
| data/tray-mono.svg | macOS 菜单栏。前卡遮挡后卡，卡内透明，使用 alpha 模板 |

在仓库根用 `pnpm icons` 重新生成，`pnpm icons:check` 逐字节检查输出。无需启动应用。生成工具是独立的 Rust workspace，锁定 resvg，和应用共用 `src-tauri/src/icon_render.rs`。以预乘 RGBA 进行小尺寸面积采样，最终输出透明 PNG。

- Windows ICO 有 16、20、24、32、40、48、64、96、128 和 256 px 十档，首帧为 64 px，供 Tauri 原生窗口解码。托盘复用 32 px 小尺寸 PNG。
- macOS ICNS 含 16、32、128、256、512 pt 各自的标准与 Retina 表示，最大 1024 px，保留 Dock 留白。16 和 32 px 的 1× 槽使用系统可识别的 ic04/ic05 平面 ARGB，避免 IconServices 将 PNG 格式小图标解码成条纹。当前 tray-icon 把 NSImage 设为 18 pt，应用提供 36 px 的模板。
- 提供可缩放 SVG 及多档 PNG。SNI 托盘从专用彩色源渲染 11 档图像。
- 浮窗和导航使用内联小尺寸 SVG，关于与居中引导使用 128 px 主图。其他按钮仍来自原功能图标集。

在 macOS 上可使用 `iconutil -c iconset src-tauri/icons/icon.icns -o /tmp/seltrans.iconset` 检查 10 个槽位。修改资源后请分别核对 Finder 和聚焦搜索的 App 网格，两个界面可能不同步。
