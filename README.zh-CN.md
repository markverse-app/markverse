<div align="center">

<img src="resources/icon.png" width="88" height="88" alt="MarkVerse" />

# MarkVerse

<p>
  <strong>落笔如诗，存稿如初。</strong><br />
  基于 Rust 与 GPUI 原生构建的本地优先 Markdown 编辑器——无 Electron，块级源码保真，内置带 Diff 审阅的 AI 伴写。
</p>

<p>
  <a href="https://markverse.cc"><strong>官方网站</strong></a> ·
  <a href="https://markverse.cc/#download"><strong>立即下载</strong></a> ·
  <a href="https://markverse.cc/docs"><strong>使用文档</strong></a> ·
  <a href="https://markverse.cc/changelog"><strong>更新日志</strong></a> ·
  <a href="https://cnb.cool/xddcode/markverse"><strong>CNB 国内镜像</strong></a>
</p>

<p>
  <a href="https://github.com/markverse-app/markverse/releases/latest"><img src="https://img.shields.io/github/v/release/markverse-app/markverse?color=d16441&label=release" alt="最新版本" /></a>
  <a href="https://github.com/markverse-app/markverse/actions/workflows/rust.yml"><img src="https://github.com/markverse-app/markverse/actions/workflows/rust.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-52525b.svg" alt="MIT 许可证" /></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-52525b.svg" alt="支持平台" />
  <a href="https://cnb.cool/xddcode/markverse"><img src="https://img.shields.io/badge/CNB-国内镜像-d16441.svg" alt="CNB 国内镜像" /></a>
</p>

<p>
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

<br />

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/design/images/showcase/markverse-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/design/images/showcase/markverse-light.png" />
    <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse 写作界面" width="900" />
  </picture>
</p>

</div>

## 核心亮点

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>纯 Rust + GPUI 原生绘制</h3>
      <p>基于 Rust 与 <a href="https://github.com/longbridge/gpui-kit">GPUI Kit</a> 直接调用 Metal / Direct3D / Vulkan 绘制。单原生可执行文件（Windows x64 约 33 MB），不捆绑 Chromium 或 WebView 运行时。</p>
    </td>
    <td width="50%" valign="top">
      <h3>所见即所得，块级源码保真</h3>
      <p>默认在渲染画布中直接编写，按 <code>Ctrl+Shift+M</code> 随时切换源码视图。底层采用块级源码拼接落盘，未修改的段落保持字节原样，保留原有列表符号、围栏后缀与 <code>CRLF</code> / <code>LF</code> 换行。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>AI 伴写与独立 Diff 审阅抽屉</h3>
      <p>按 <code>Ctrl+J</code> 唤起侧边伴写并自动关联当前文档，点击「对比改动」在最右侧展开双行号 Diff 抽屉一键应用或撤销；选中正文按 <code>Ctrl+Shift+K</code> 原地流式改写。支持主流模型接口与本地 Ollama，API Key 存于系统钥匙串。</p>
    </td>
    <td width="50%" valign="top">
      <h3>16 套主题 × 5 种语言 × 原生交互</h3>
      <p>内置 8 组日夜主题家族（16 套 WCAG AA 调色板）、界面/正文/代码三槽可搜索字体、5 种原生语言（简体中文 / 繁體中文 / English / 日本語 / 한국어）与全量可录制快捷键。</p>
    </td>
  </tr>
</table>

## 界面一览

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse 素白浅色界面" />
      <br />
      <sub><strong>素白 · 浅色模式</strong> — 纯白中性画布与朱红签名色，融合画布大纲、提示块与原地表格</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse 素白深色界面" />
      <br />
      <sub><strong>素白 · 深色模式</strong> — 低眩光分层深灰工作台，适合夜间长文写作</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-settings.png" alt="MarkVerse 设置与 16 套主题" />
      <br />
      <sub><strong>外观与 8 组日夜主题</strong> — 浅色 / 深色 / 跟随系统独立切换与三槽字体选择器</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-palette.png" alt="MarkVerse 全局命令面板" />
      <br />
      <sub><strong>全局命令面板</strong> — <code>Ctrl+P</code> / <code>⌘P</code> 统一搜索文档、大纲、主题与常用命令</sub>
    </td>
  </tr>
</table>

## 主要能力

- **完整富文本块支持**：标题、嵌套列表、待办清单、引用、GitHub Callouts（`[!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`）、行内 GFM 表格（`Tab` 格间流转）、`syntect` 语法高亮代码卡片、**LaTeX 2D 数学公式**、**Mermaid 图表**以及 **S3 / Cloudflare R2 / 阿里云 OSS** 图床上传。
- **零摩擦写作交互**：空行输入 `/` 唤起双栏斜杠菜单与块级预览、选区浮动格式条、粘贴链接自动成链、完整中文输入法（IME）支持、`F8` 段落聚焦与 `F9` 打字机模式。
- **透明可控的 AI 协作**：模型思考过程自动折叠隔离、修改提案卡片展示 `+N / -M` 行级统计、最右侧双行号 Diff 审阅抽屉支持应用 / 拒绝 / 单步撤销、输入栏底部一键切模型与 `Enter` / `Ctrl+Enter` 发送方式。
- **本地优先与安全保护**：外部双击 `.md` 默认以只读预览打开防误改；修订校验安全写入、崩溃恢复检查点、带主题与目录的独立 HTML 导出（`Ctrl+Shift+E`）以及官方源 / CNB 双通道应用内更新。

## 下载安装

前往 [官网下载页](https://markverse.cc/#download)（支持自动识别系统与一键切换官方源 / CNB 国内镜像），或直接访问 [GitHub Releases](https://github.com/markverse-app/markverse/releases/latest) / [CNB 发行版](https://cnb.cool/xddcode/markverse/-/releases)：

| 系统 | 架构 | 安装包规格 |
| :--- | :--- | :--- |
| **macOS** | Apple Silicon (`arm64`) | `.dmg` 安装映像（推荐，打开后将 `MarkVerse.app` 拖入「应用程序」）· `.zip` 便携版 / 应用内更新包 |
| **Windows** | `x64` | `.exe` 安装程序 · `.zip` 便携版 Zip |
| **Linux** | `x64` (Wayland / X11) | `.tar.gz` 压缩包 |

## 常用快捷键

| 功能 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 全局命令面板 | `⌘P` | `Ctrl+P` |
| AI 伴写抽屉 | `⌘J` | `Ctrl+J` |
| 行内 AI 流式改写（Ghost Ink） | `⇧⌘K` | `Ctrl+Shift+K` |
| 切换 Markdown 源码视图 | `⇧⌘M` | `Ctrl+Shift+M` |
| 切换左侧文件栏 | `⌘\` | `Ctrl+\` |
| 查找与替换 | `⌘F` | `Ctrl+F` |
| 导出主题化 HTML | `⇧⌘E` | `Ctrl+Shift+E` |
| 段落聚焦 / 打字机模式 | `F8` / `F9` | `F8` / `F9` |
| 打开设置 | `⌘,` | `Ctrl+,` |

所有常用快捷键均可在「设置 → 快捷键」中点击录制自定义。

## 从源码构建

安装 [rustup](https://rustup.rs/) 与对应平台原生编译工具链（仓库已锁定 Rust 版本与 `Cargo.lock`）。

```bash
# 克隆仓库（国内推荐使用 CNB 镜像：https://cnb.cool/xddcode/markverse.git）
git clone https://github.com/markverse-app/markverse.git
cd markverse

# 隔离预览模式启动（不触碰真实本地文档、设置与草稿）
cargo run --locked -- --preview

# 常规启动
cargo run --locked

# 运行格式检查、Clippy 与核心单元测试
make check

# 构建 Release 可执行文件
cargo build --locked --release --bin markverse
```

Linux 编译依赖与打包脚本说明请见 [开发与贡献文档](https://markverse.cc/docs/development) 与 [构建指南](docs/development/setup.md)。

## 文档与社区

[官方网站](https://markverse.cc) · [使用文档](https://markverse.cc/docs) · [Markdown 教程](https://markverse.cc/docs/markdown-guide) · [竞品对比](https://markverse.cc/docs/comparison) · [更新日志](https://markverse.cc/changelog) · [路线图](https://markverse.cc/docs/roadmap) · [贡献指南](CONTRIBUTING.md)

## 代码签名

免费代码签名由 [SignPath.io](https://signpath.io) 提供，证书由 [SignPath Foundation](https://signpath.org) 颁发（Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org)）。

关于发布包构建、校验与签名流程，请参阅 [代码签名策略](SECURITY.md#code-signing-policy) 与 [隐私声明](PRIVACY.md)。

## 开源协议

采用 [MIT](LICENSE) 协议开源。署名与第三方材料见 [NOTICE](NOTICE)、[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 与 [THIRD_PARTY.md](THIRD_PARTY.md)。MarkVerse 名称与 Logo 不以 MIT 授权。
