<div align="center">

<img src="resources/icon.png" width="84" height="84" alt="MarkVerse" />

# MarkVerse

<p><strong>落笔如诗，存稿如初。</strong><br />纯 Rust 与 GPUI 原生驱动，轻如一页纸。</p>

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/design/images/showcase/markverse-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/design/images/showcase/markverse-light.png" />
    <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse 写作界面" width="880" />
  </picture>
</p>

<p>
  <a href="https://github.com/markverse-app/markverse/actions/workflows/rust.yml"><img src="https://github.com/markverse-app/markverse/actions/workflows/rust.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-2f6398.svg" alt="Apache-2.0 许可证" /></a>
  <a href="rust-toolchain.toml"><img src="https://img.shields.io/badge/Rust-1.100-b45309.svg?logo=rust&logoColor=white" alt="Rust 1.100" /></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-555555.svg" alt="支持平台" />
  <a href="https://cnb.cool/xddcode/markverse"><img src="https://img.shields.io/badge/CNB-国内镜像-F76945.svg" alt="CNB 国内镜像" /></a>
</p>

<p>
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

</div>

## 为什么选择 MarkVerse？

<table>
  <tr>
    <td width="50%">
      <h3>纯 Rust 与 GPUI，轻如一页纸</h3>
      <p>基于 Rust 与 <a href="https://github.com/longbridge/gpui-kit">GPUI Kit</a> 原生 GPU 绘制，无需 WebView 与浏览器内核。瞬时冷启动、克制内存占用、丝滑滚动，让工具安静退到文字背后。</p>
    </td>
    <td width="50%">
      <h3>落笔如诗，存稿如初</h3>
      <p>内置纯 Rust ProseMirror 风格文档内核，享受所见即所得、原地表格编辑、Callout 与语法高亮代码卡片，同时磁盘上始终保存 100% 纯净的标准 <code>.md</code> 文本。</p>
    </td>
  </tr>
  <tr>
    <td>
      <h3>8 套明暗双生主题 × 三槽字体</h3>
      <p>外观模式（<code>浅色 / 深色 / 跟随系统</code>）与 8 套专为长文调校的配色家族（共 16 套通过 WCAG 校验的调色盘）正交解耦，支持<strong>界面 / 正文 / 代码</strong>独立可搜索系统字体。</p>
    </td>
    <td>
      <h3>原汁原味的三端原生体验</h3>
      <p>macOS 左上角红黄绿三点与全屏避让、<code>⌘</code> 快捷键、未保存红点与 Dock 唤醒；Windows 内嵌应用/文档双图标、Snap 分屏与中文「最近」任务栏列表；Linux 动态桌面边框适配。</p>
    </td>
  </tr>
</table>

## 界面一览

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse 素白浅色写作界面" />
      <sub><strong>素白 · 浅色模式</strong> — 克制无边纸面，融合画布大纲、Callout 与原地编辑表格</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse 石墨深色写作界面" />
      <sub><strong>石墨 · 深色模式</strong> — 柔和低眩光深灰纸面，专注夜间长文阅读与写作</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-settings.png" alt="MarkVerse 设置页与 8 套日夜双生主题" />
      <sub><strong>外观与 8 套日夜双生主题</strong> — 浅色 / 深色 / 跟随系统正交解耦与三槽字体选择</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-palette.png" alt="MarkVerse 全局命令面板" />
      <sub><strong>全局命令面板</strong> — <code>⌘P</code> / <code>Ctrl+P</code> 一键切文档、跳大纲、换主题与执行命令</sub>
    </td>
  </tr>
</table>

## 功能特性

### 瞬时阅读预览 ↔ 沉浸式写作
从系统双击打开本地 `.md` 默认进入纯净只读的**预览模式**，避免误触改坏原文件；一键切换至**写作模式**，在同一张纸面上保持完全一致的排版、字距与滚动位置，零跳动。

### 所见即所得，零格式锁死
- **完整富文本块** — 标题、嵌套列表、可点击任务清单、引用、GitHub Callout（`[!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`）、分割线与本地图片
- **原地网格表格编辑** — 点击单元格直接编辑，支持 `Tab` 键格间流转以及单步可撤销的增删行列与对齐
- **语法高亮代码卡片** — 基于 `syntect` 的多语言高亮、对齐行号、语言切换与一键复制
- **上下文快捷交互** — 选区浮动格式条、分组 `/` 斜杠菜单、选中智能包裹（`*` `` ` `` `~` `=`）、粘贴网址自动成链、块拖拽排序，以及完整的中文输入法（IME）组合态支持
- **随时切回源码** — `Ctrl+Shift+M` / `⇧⌘M` 一键在所见即所得与精确字节 Markdown 源码之间双向同步切换

### 静谧导航与专注体验
- **克制顶栏设计** — 单文档时展示居中静音面包屑，打开 2 个及以上文档才平滑展开多文档标签条
- **三段式文件书架** — 可折叠的「已打开」「本地目录」（自动过滤非 Markdown 目录）与去重「最近浏览」
- **画布内大纲导航** — 实时高亮当前章节，点击标题平滑缓动滑行并轻柔提示落点
- **全局命令面板** — `Ctrl+P` / `⌘P` 快速切文档、跳大纲、换主题或触发常用操作
- **段落聚焦与打字机模式** — `F8` 柔和淡化非当前段落，`F9` 将光标始终保持在屏幕黄金中线

### 主题、排版与导出
- **8 套明暗成对主题** — `素白`、`暖陶`、`晨雾`、`青松`、`石墨`、`樱雾`、`暮紫`、`琥珀`，浅色净纸清爽、深色柔和低眩光
- **三槽可搜索系统字体** — 界面、编辑区正文、代码字体完全解耦，自由调节界面缩放与阅读栏宽（`640` / `720` / `840`）
- **查找替换与主题化导出** — 浮动查找替换（大小写 / 全词 / 正则 / 选区范围），以及携带当前主题配色与目录的独立 HTML 导出（`Ctrl+Shift+E` / `⇧⌘E`）

### 可靠的本地文件安全
主动保存与外部修改冲突保护 · 独占另存为 · 可撤销重新载入 · 独立有序的本地崩溃草稿恢复 · 明确的退出确认 · 无需账号、无遥测、不自动请求远程图片。

## 常用快捷键

| 功能 | macOS | Windows / Linux |
| --- | --- | --- |
| 全局命令面板 | `⌘P` / `⇧⌘P` | `Ctrl+P` / `Ctrl+Shift+P` |
| 新建文档 / 新建窗口 | `⌘N` / `⇧⌘N` | `Ctrl+N` / `Ctrl+Shift+N` |
| 打开文档 / 打开文件夹 | `⌘O` / `⇧⌘O` | `Ctrl+O` / `Ctrl+Shift+O` |
| 保存 / 另存为 | `⌘S` / `⇧⌘S` | `Ctrl+S` / `Ctrl+Shift+S` |
| 切换左侧文件栏 | `⌘\` | `Ctrl+\` |
| 查找与替换 | `⌘F` | `Ctrl+F` |
| 切换 Markdown 源码视图 | `⇧⌘M` | `Ctrl+Shift+M` |
| 导出主题化 HTML | `⇧⌘E` | `Ctrl+Shift+E` |
| 段落聚焦 / 打字机模式 | `F8` / `F9` | `F8` / `F9` |
| 设置与外观 | `⌘,` | `Ctrl+,` |

## 构建与运行

安装 [rustup](https://rustup.rs/) 与对应平台的原生编译工具链。仓库固定 **Rust 1.100.1** 并锁定 `Cargo.lock`。

```bash
# 克隆仓库（国内访问推荐使用 CNB 实时镜像：https://cnb.cool/xddcode/markverse.git）
git clone https://github.com/markverse-app/markverse.git
cd markverse

# 直接运行 MarkVerse
cargo run --locked

# 启动隔离内存预览（不触碰真实文档、设置与草稿）
cargo run --locked -- --preview

# 运行格式检查、Clippy 与全部核心/契约测试
make check

# 构建 Release 版本
cargo build --locked --release
```

各平台编译依赖及原生打包脚本（`scripts/bundle-macos.sh`、`scripts/bundle-windows.ps1`、`scripts/bundle-linux.sh`）详见 [构建与打包说明](docs/development/setup.md)。

## 文档与社区

[写作指南](docs/writing.md) · [设计规范](DESIGN.md) · [路线图](ROADMAP.md) · [更新日志](CHANGELOG.md) · [贡献指南](CONTRIBUTING.md) · [安全政策](SECURITY.md)

## 开源协议

采用 [Apache-2.0](LICENSE) 协议开源。署名与第三方材料见 [NOTICE](NOTICE)、[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 与 [THIRD_PARTY.md](THIRD_PARTY.md)。MarkVerse 名称与 Logo 不以 Apache-2.0 授权。
