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
  <a href="https://atomgit.com/markverse-app/markverse"><img src="https://atomgit.com/markverse-app/markverse/star/new_badge.svg" alt="AtomGitStars" /></a>
</p>

<p>
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

<br />

<p>
  <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse 写作界面" width="900" />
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
      <h3>真正懂写作的智能 Agent</h3>
      <p>按 <code>Ctrl+J</code> 唤起侧边写作 Agent，<strong>自动识别意图</strong>、无需手动切模式：需要查证时会自主翻阅你已打开的笔记与工作区文档，改长文时只精准手术目标段落（未改章节字节原样），每一处改动都能在右侧 Diff 抽屉<strong>逐条勾选采纳或跳过</strong>；还可记住项目级 <code>.markverse/style.md</code> 文风规范。支持主流模型与本地 Ollama，API Key 存于系统钥匙串。</p>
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
      <sub><strong>素白 · 浅色模式</strong> — 纯白中性画布与朱红签名色，融合侧边大纲、提示块与待办清单</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse 素白深色界面" />
      <br />
      <sub><strong>素白 · 深色模式</strong> — 低眩光分层深灰工作台，适合夜间长文写作</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-ai-diff.png" alt="MarkVerse AI 伴写与双行号 Diff 审阅抽屉" />
      <br />
      <sub><strong>AI 伴写与双行号 Diff 审阅</strong> — 思考过程可折叠、<code>+N / -M</code> 提案卡片与独立审阅抽屉</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-settings.png" alt="MarkVerse 设置与 16 套主题" />
      <br />
      <sub><strong>外观与 8 组日夜主题</strong> — 浅色 / 深色 / 跟随系统独立切换，支持自定义 <code>.toml</code> 主题</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-slash.png" alt="MarkVerse 双栏斜杠菜单" />
      <br />
      <sub><strong>双栏斜杠菜单</strong> — 空行输入 <code>/</code> 快速检索块类型，右侧实时展示块级结构预览</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-shortcuts.png" alt="MarkVerse 快捷键速查弹窗" />
      <br />
      <sub><strong>双栏快捷键速查</strong> — <code>⌘/</code> / <code>Ctrl+/</code> 一屏查阅按系统定制的全套零冲突快捷键</sub>
    </td>
  </tr>
</table>

## 主要能力

- **完整富文本块支持**：标题、嵌套列表、待办清单、引用、GitHub Callouts（`[!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`）、行内 GFM 表格（`Tab` 格间流转）、`syntect` 语法高亮代码卡片、**LaTeX 2D 数学公式**、**Mermaid 图表**以及 **S3 / Cloudflare R2 / 阿里云 OSS** 图床上传。
- **零摩擦写作交互**：空行输入 `/` 唤起双栏斜杠菜单与块级预览、选区浮动格式条、粘贴链接自动成链、完整中文输入法（IME）支持、`F8` 段落聚焦与 `F9` 打字机模式。
- **聪明、克制、透明的写作 Agent**：自动判断你是「讨论请教」还是「直接改稿」，专注写作、不闲聊、不编造、不擅自塞免责声明；跨文档写作时能自主查阅工作区与已打开笔记并全程展示查阅轨迹；改长文精准定位变动段落、支持**逐处采纳 / 跳过**与单步撤销；放入 `.markverse/style.md` 即可沉淀项目专属文风与术语记忆，选中正文按 `Ctrl+Shift+K` 还能原地流式改写。
- **本地优先、导出与系统集成**：外部双击 `.md` 默认以只读预览打开防误改；修订校验安全写入、崩溃恢复检查点、带书签目录的 **PDF 与主题化 HTML 导出**、**macOS 访达空格快速预览（Quick Look 扩展）**以及官方源 / CNB 双通道应用内更新。
- **移动文档**。在侧栏文件树中，将文档拖到目标文件夹，或拖到顶部的根目录名称移回根目录。已有同名文件时不会覆盖。若要显示空文件夹，请在设置中关闭「自动隐藏不含 Markdown 的空目录」。

## 下载安装

前往 [官网下载页](https://markverse.cc/#download)（支持自动识别系统与一键切换官方源 / CNB 国内镜像），或直接访问 [GitHub Releases](https://github.com/markverse-app/markverse/releases/latest) / [CNB 发行版](https://cnb.cool/xddcode/markverse/-/releases)：

| 系统 | 架构 | 安装包规格 |
| :--- | :--- | :--- |
| **macOS** | Apple Silicon (`arm64`) / Intel (`x64`) | `.dmg` 安装映像（推荐，打开后将 `MarkVerse.app` 拖入「应用程序」）· `.zip` 便携版 / 应用内更新包 |
| **Windows** | `x64` | `.exe` 安装程序 · `.zip` 便携版 Zip |
| **Linux** | `x64` (Wayland / X11) | `.tar.gz` 压缩包 · [FlatPark (Flatpak)](https://flatpark.org/apps/dev.markverse.app/) |

### Linux (通过 FlatPark 安装 Flatpak)

```bash
flatpak remote-add --if-not-exists --user flatpark https://dl.flatpark.org/flatpark.flatpakrepo
flatpak install --user flatpark dev.markverse.app
```

> [!NOTE]
> [FlatPark](https://flatpark.org/apps/dev.markverse.app/) 直接从官方 GitHub Releases 下载发布包，后续可通过 `flatpak update` 更新。通过 FlatPark 安装的用户如遇问题，请优先反馈给 FlatPark 排查跟进。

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
| 快捷键速查弹窗 | `⌘/` | `Ctrl+/` |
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

### 友情链接

- [LINUX DO](https://linux.do) — 新的理想型社区

## 开源协议

采用 [MIT](LICENSE) 协议开源。署名与第三方材料见 [NOTICE](NOTICE)、[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 与 [THIRD_PARTY.md](THIRD_PARTY.md)。MarkVerse 名称与 Logo 不以 MIT 授权。
