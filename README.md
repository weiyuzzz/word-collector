<div align="center">
  <img src="src-tauri/icons/icon.png" width="96" alt="Word Collector" />
  <h1>Word Collector</h1>
  <p><strong>遇到好词，一键收进 Obsidian。</strong></p>
  <p>选中单词 · 按下快捷键 · 自动保存到 Vault</p>
  <p>
    <img src="https://img.shields.io/badge/Windows-macOS-4C7DFF?style=flat-square" alt="Windows and macOS" />
    <img src="https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/Rust-1.77%2B-000000?style=flat-square&logo=rust" alt="Rust" />
  </p>
</div>

---

> 本页介绍 \`main\` 分支的 **Obsidian 本地版**。仓库中 \`wi-*\` Release 属于独立的 [Word Island 定制版](https://github.com/weiyuzzz/word-collector/tree/word-island)，两者用途不同。

## 功能

- **全局快捷键采集**：在浏览器、PDF、编辑器等应用中选中单词或短语即可采集。
- **直接写入 Obsidian**：自动追加到 Vault 指定的 Markdown 文件，每个词一行。
- **剪贴板自动恢复**：采集前备份文本或图片，读取选区后恢复原内容。
- **后台运行**：关闭设置窗口后仍可使用快捷键；支持托盘菜单、暂停和开机启动。
- **重复检测与通知**：可跳过已收录单词，并选择是否显示系统通知。

## 工作流程

选中单词 → 按下快捷键 → 读取并校验 → 恢复剪贴板 → 写入 Markdown。

默认快捷键：Windows \`Ctrl + Alt + W\` · macOS \`⌃ + ⌥ + W\`

## 安装

### 环境要求

- **Windows**：Rust（MSVC）、Visual Studio Build Tools（C++ 桌面开发）、Node.js 18+、WebView2 Runtime。
- **macOS**：Rust、Xcode Command Line Tools、Node.js 18+。

### 从源码构建

~~~bash
git clone https://github.com/weiyuzzz/word-collector.git
cd word-collector
npm install
npm run tauri build
~~~

构建产物位于 \`src-tauri/target/release/bundle/\`：

- Windows：NSIS / MSI 安装包；独立程序位于 \`src-tauri/target/release/word-collector.exe\`。
- macOS：\`macos/Word Collector.app\` 或 \`dmg/\`。

### 首次使用

1. 启动应用，在设置中选择 Obsidian Vault。
2. 设置目标文件，默认是 \`word-collector.md\`，也可以使用 \`Vocabulary/words.md\` 这样的子路径。
3. macOS 用户需在 **系统设置 → 隐私与安全性 → 辅助功能** 中授权 Word Collector。
4. 在其他应用中选中单词，按下全局快捷键即可。

## 日常操作

- **打开设置 / 暂停 / 恢复 / 退出**：通过系统托盘（Windows）或菜单栏（macOS）操作。
- **修改快捷键**：在设置页点击录制，再按下新的组合键。
- **注意**：触发快捷键时，选词的应用必须仍处于前台；关闭设置窗口只是隐藏应用，不会退出。

## 配置

配置文件保存在系统配置目录：

- Windows：\`%APPDATA%/word-collector/config.json\`
- macOS：\`~/Library/Application Support/word-collector/config.json\`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| \`vaultDir\` | 未设置 | Obsidian Vault 路径 |
| \`targetFile\` | \`word-collector.md\` | Vault 内的 Markdown 相对路径 |
| \`shortcut\` | \`ctrl+alt+w\` | 全局快捷键 |
| \`dedupEnabled\` | \`true\` | 是否跳过重复单词 |
| \`autostart\` | \`false\` | 是否开机启动 |
| \`notificationsEnabled\` | \`true\` | 是否显示系统通知 |

目标文件必须是 Vault 内的相对路径，并以 \`.md\` 结尾。

## 数据与隐私

Obsidian 版本在本机完成采集和文件写入，不需要登录或上传词汇。采集时会临时读取系统剪贴板，并在完成后尝试恢复原有文本或图片。

## 开发

主要目录：

~~~text
word-collector/
├── ui/                 # 设置界面
├── src-tauri/
│   └── src/
│       ├── collector.rs    # 剪贴板采集与文本校验
│       ├── markdown.rs     # Markdown 写入与去重
│       ├── config.rs       # 配置管理
│       ├── commands.rs     # Tauri 命令
│       └── platform/       # Windows / macOS 原生能力
├── windows/            # Windows 安装脚本
└── tools/              # 开发工具
~~~

运行测试：

~~~bash
cd src-tauri
cargo test
~~~

## 常见问题

- **没有采集到内容**：确认选词应用仍处于前台，并支持标准复制快捷键（\`Ctrl + C\` / \`⌘ + C\`）。
- **macOS 权限错误**：在系统设置的“隐私与安全性 → 辅助功能”中授权。
- **没有新增单词**：检查 Vault 和目标文件设置；若开启去重，已存在的单词会被跳过。

更多诊断信息可通过环境变量 \`WORD_COLLECTOR_DIAG=1\` 开启。也可以运行 \`word-collector.exe --test-capture\`（macOS 使用 App 内可执行文件加同一参数）进行诊断。

---

<div align="center">
  <sub>Built with Rust · Tauri 2</sub>
</div>
