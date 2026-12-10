<div align="center">
  <img src="src-tauri/icons/icon.png" width="112" alt="Word Collector icon" />
  <h1>Word Collector</h1>
  <p><strong>把遇见的英文单词，顺手收进 Obsidian。</strong></p>
  <p>选中单词 · 按下快捷键 · 自动写入你的 Vault</p>
  <p>
    <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-4C7DFF?style=flat-square" alt="Windows and macOS" />
    <img src="https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/Rust-1.77%2B-000000?style=flat-square&logo=rust" alt="Rust 1.77+" />
  </p>
  <p>
    <a href="#快速开始">快速开始</a> ·
    <a href="#日常使用">日常使用</a> ·
    <a href="#工作原理">工作原理</a> ·
    <a href="#排障">排障</a>
  </p>
</div>

---

> **分支与版本说明**
>
> 本 README 对应 <code>main</code> 分支的 **Obsidian 本地版**：单词会直接追加到你指定的 Vault Markdown 文件。
> 仓库中 <code>wi-v0.1.x</code> Release 安装包属于独立的 <code>word-island</code> 分支，是连接 Word Island 采集箱的定制版，**不是 main 分支的 Obsidian 版本**。
> 当前 Obsidian 版本请按下方说明从源码构建。想了解 Word Island 版，请看 [word-island 分支](https://github.com/weiyuzzz/word-collector/tree/word-island)。

## 它解决什么问题？

阅读文章、浏览网页或写作时遇到一个值得记住的英文单词，通常需要复制、切换窗口、打开笔记，再粘贴保存。

Word Collector 把这段流程缩短成一个动作：

**选中 → 快捷键 → 完成收藏。**

它常驻在系统后台。你不需要打开浏览器插件、不需要切换到 Obsidian，也不需要手动复制粘贴。采集完成后，单词会自动追加到 Vault 中指定的 Markdown 文件。

### 核心体验

- **随处采集**：在浏览器、PDF 阅读器、编辑器等支持标准复制操作的应用中使用。
- **一个快捷键完成**：默认 Windows <code>Ctrl + Alt + W</code>，macOS <code>⌃ + ⌥ + W</code>。
- **不打断当前工作**：设置窗口关闭后，程序仍在后台运行。
- **剪贴板自动恢复**：采集前备份文本或图片，读取选中内容后恢复原剪贴板。
- **直接写入 Markdown**：每个单词独占一行，不覆盖已有内容，可开启重复检测。
- **本地优先**：采集与写入在本机完成，运行时不依赖云端服务。

## 工作原理

~~~mermaid
flowchart TD
    A["在任意应用中选中英文单词 / 短语"] --> B["按下全局快捷键"]
    B --> C["备份当前剪贴板（文本或图片）"]
    C --> D["模拟标准复制键：Ctrl+C / ⌘C"]
    D --> E["读取并校验新复制的文本"]
    E --> F["恢复原剪贴板"]
    F --> G["追加写入 Obsidian Vault 的 Markdown"]
    G --> H["发送系统通知"]
~~~

整个过程通常约 1 秒。核心采集逻辑由 Rust 和操作系统 API 完成，前端只负责设置界面。

## 功能一览

| 功能 | 说明 |
| --- | --- |
| 全局快捷键 | 后台运行时也能触发；支持在设置界面录制新组合键 |
| 选中文本获取 | 使用系统原生键盘事件模拟复制，不依赖浏览器选区 API |
| 快捷键冲突检测 | 对系统级和常见编辑快捷键进行检测，降低误覆盖风险 |
| Obsidian 写入 | 直接追加到 Vault 内指定的 Markdown 文件，每个词一行 |
| 重复检测 | 可选择跳过已经存在于目标文件中的单词 |
| 后台常驻 | 关闭设置窗口只会隐藏窗口；托盘 / 菜单栏可打开设置、暂停、恢复或退出 |
| 系统通知 | 采集成功或失败时显示通知，可关闭 |
| 开机启动 | 支持 Windows 注册表和 macOS LaunchAgent |
| 配置持久化 | 设置保存在系统配置目录的 JSON 文件中 |

## 快速开始

### 1. 环境要求

| 平台 | 构建环境 |
| --- | --- |
| Windows | Rust（MSVC 工具链）、Visual Studio Build Tools（C++ 桌面开发）、Node.js 18+；需要 WebView2 Runtime |
| macOS | Rust、Xcode Command Line Tools、Node.js 18+；最低系统版本 macOS 10.15 |

### 2. 从源码构建

克隆仓库并安装前端构建依赖：

~~~bash
git clone https://github.com/weiyuzzz/word-collector.git
cd word-collector
npm install
npm run tauri build
~~~

构建产物位于 <code>src-tauri/target/release/bundle/</code>。

**Windows**

- NSIS 安装包：<code>src-tauri/target/release/bundle/nsis/Word Collector_0.1.0_x64-setup.exe</code>
- MSI 安装包：<code>src-tauri/target/release/bundle/msi/Word Collector_0.1.0_x64_en-US.msi</code>
- 独立可执行文件：<code>src-tauri/target/release/word-collector.exe</code>

**macOS**

- App：<code>src-tauri/target/release/bundle/macos/Word Collector.app</code>
- DMG：<code>src-tauri/target/release/bundle/dmg/</code>

Windows 也可以使用仓库提供的 Inno Setup 脚本生成安装包：<code>iscc windows/word-collector.iss</code>。

### 3. 首次设置

**Windows**

1. 启动 Word Collector，设置窗口会自动打开，系统托盘出现图标。
2. 点击“选择…”指定 Obsidian Vault 目录。
3. 设置目标文件名，默认是 <code>word-collector.md</code>；也可以填写子目录，例如 <code>Vocabulary/words.md</code>。
4. 无需额外系统权限，之后即可使用默认快捷键采集。

**macOS**

1. 打开 App，建议将它拖入 <code>/Applications</code>。
2. 选择 Obsidian Vault 目录，并设置目标 Markdown 文件。
3. 按照应用提示，在 **系统设置 → 隐私与安全性 → 辅助功能** 中授权 Word Collector。
4. 回到应用，之后即可使用默认快捷键采集。

> macOS 的辅助功能权限用于向当前前台应用发送模拟复制键。未授权时，应用会明确提示，不会静默地把失败当作采集成功。

## 日常使用

| 操作 | 方法 |
| --- | --- |
| 采集单词 | 在目标应用中选中单词或短语，按下全局快捷键 |
| 打开设置 | 点击系统托盘 / 菜单栏图标中的“打开设置” |
| 暂停采集 | 在托盘菜单中选择“暂停采集” |
| 恢复采集 | 在托盘菜单中选择“恢复采集” |
| 更换快捷键 | 在设置界面点击“点击录制”，再按下新的组合键 |
| 退出程序 | 在托盘 / 菜单栏菜单中选择“退出” |

**两个使用细节：**

- 触发快捷键的瞬间，焦点必须仍在你选中单词的那个应用中。不要先切换到 Word Collector 设置窗口再按快捷键。
- 关闭设置窗口只是隐藏窗口，不会退出程序；全局快捷键仍然有效。

## Windows 与 macOS

| 项目 | Windows | macOS |
| --- | --- | --- |
| 默认快捷键 | <code>Ctrl + Alt + W</code> | <code>⌃ Control + ⌥ Option + W</code> |
| 复制动作 | <code>Ctrl + C</code> | <code>⌘ Command + C</code> |
| 额外权限 | 无需额外授权 | 需要辅助功能权限 |
| 后台入口 | 系统托盘 | 系统菜单栏 |
| 开机启动 | <code>HKCU/Software/Microsoft/Windows/CurrentVersion/Run</code> | LaunchAgent + <code>launchctl</code> |
| 配置文件 | <code>%APPDATA%/word-collector/config.json</code> | <code>~/Library/Application Support/word-collector/config.json</code> |

除系统权限、托盘形态和开机启动机制外，两个平台的采集、去重、通知、暂停和快捷键设置体验一致。

## 配置文件

配置会自动保存到系统配置目录。字段与默认值如下：

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| <code>vaultDir</code> | 未设置 | Obsidian Vault 根目录 |
| <code>targetFile</code> | <code>word-collector.md</code> | Vault 内的相对 Markdown 路径 |
| <code>shortcut</code> | <code>ctrl+alt+w</code> | 规范化后的全局快捷键 |
| <code>dedupEnabled</code> | <code>true</code> | 是否跳过已存在的单词 |
| <code>autostart</code> | <code>false</code> | 是否开机自启动 |
| <code>notificationsEnabled</code> | <code>true</code> | 是否显示系统通知 |

配置示例：

~~~json
{
  "vaultDir": "/path/to/your/Obsidian/Vault",
  "targetFile": "Vocabulary/words.md",
  "shortcut": "ctrl+alt+w",
  "dedupEnabled": true,
  "autostart": false,
  "notificationsEnabled": true
}
~~~

目标文件必须是 Vault 内的相对路径，并以 <code>.md</code> 结尾；不允许使用绝对路径或 <code>..</code> 路径穿越。

## 数据与隐私

- 采集到的词汇直接写入你指定的本地 Markdown 文件。
- 采集过程会临时使用系统剪贴板读取选中文本，完成读取后会尝试恢复原有文本或图片。
- Word Collector 的 Obsidian 版本不需要登录账号，也不需要把单词发送到云端。
- 配置文件只保存 Vault 路径、快捷键和应用设置，不保存单词内容。

## 项目结构

~~~text
word-collector/
├── ui/                           # 设置界面：HTML / CSS / JavaScript
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── capabilities/
│   ├── icons/
│   └── src/
│       ├── main.rs               # 应用入口、插件、托盘与窗口行为
│       ├── commands.rs           # Tauri 命令、采集入口、通知与事件
│       ├── collector.rs          # 剪贴板备份、模拟复制、读取、恢复与校验
│       ├── markdown.rs           # Markdown 追加写入与去重
│       ├── config.rs             # 配置持久化、路径与快捷键规范化
│       ├── shortcut_conflict.rs  # 快捷键冲突检测
│       ├── state.rs              # 暂停状态、计数与最近错误
│       ├── autostart.rs          # Windows / macOS 开机启动
│       ├── tray.rs               # 系统托盘 / 菜单栏菜单
│       └── platform/
│           ├── mod.rs
│           ├── macos.rs          # macOS 原生键盘事件与辅助功能检查
│           └── windows.rs        # Windows SendInput 键盘事件
├── windows/
│   └── word-collector.iss        # 可选的 Inno Setup 脚本
└── tools/
    └── gen_icons.py              # 图标生成脚本
~~~

## 自动化测试

在 Rust 项目目录运行：

~~~bash
cd src-tauri
cargo test
~~~

当前项目记录的测试结果：**22 个测试全部通过（18 个单元测试 + 4 个集成测试）**。

覆盖范围包括：

- Markdown 追加写入：逐行追加、不覆盖已有内容、自动补齐末尾换行、重复检测开关、自动创建父目录。
- 配置与路径：目标文件路径校验、快捷键规范化、平台化快捷键展示。
- 快捷键冲突：系统级 / 高频编辑快捷键，以及 Windows、macOS 平台差异。
- 文本校验：空文本、换行、非英文字符、超长文本等无效输入。
- 集成流程：在真实系统剪贴板和文件系统上验证备份、读取、恢复、校验与写入。

## 实机验证

### Windows（Windows 10 x64）

- [x] Rust 测试通过。
- [x] NSIS、MSI 和独立 exe 构建成功。
- [x] 后台常驻、托盘和全局快捷键注册正常。
- [x] 在真实应用中选词并使用快捷键，成功写入目标 Markdown 文件。
- [x] 重复检测生效，采集后原剪贴板内容保持不变。
- [x] 已处理快捷键修饰键尚未释放时，目标应用误收到组合键的问题。

### macOS（Apple Silicon）

- [x] App 与 DMG 构建成功。
- [x] 进程常驻、菜单栏图标和全局快捷键注册正常。
- [x] 未授权辅助功能时会明确提示；诊断路径不会破坏剪贴板或写入错误内容。
- [x] 集成测试覆盖真实系统剪贴板与文件系统上的采集管线。

首次使用时仍需用户手动在系统设置中授予辅助功能权限，这是 macOS 的安全授权流程，无法由应用代替用户完成。

## 排障

### 按下快捷键后没有采集到单词

- 确认触发时焦点仍在选中单词的原应用，而不是桌面或设置窗口。
- 确认目标应用支持标准复制快捷键 <code>Ctrl + C</code> / <code>⌘ + C</code>。
- 检查是否已经选择 Obsidian Vault 和目标 Markdown 文件。

### macOS 提示辅助功能权限错误

打开 **系统设置 → 隐私与安全性 → 辅助功能**，将 Word Collector 添加到允许列表，然后重新尝试。

### 开启去重后没有新增内容

如果目标文件中已经存在相同单词，应用会跳过本次写入。可以在设置中关闭重复检测。

### 诊断模式

可以通过命令行执行一次采集，用于定位配置、权限或写入问题：

~~~bash
# Windows
word-collector.exe --test-capture

# macOS
"src-tauri/target/release/bundle/macos/Word Collector.app/Contents/MacOS/word-collector" --test-capture
~~~

需要更详细的剪贴板轮询信息时，设置环境变量 <code>WORD_COLLECTOR_DIAG=1</code> 后再启动程序。

## 已知边界

- 目前仅支持由英文字母、数字、空格、连字符和撇号组成的单词或短语，长度不超过 64 字节。
- 采集依赖系统标准复制操作；使用自定义复制键位的应用可能无法正常采集。
- 快捷键触发时，选词应用必须仍处于前台。
- 剪贴板会短暂经过被选中的文本，之后应用会恢复原内容；剪贴板监听类工具可能在这段时间内观察到复制内容。
- macOS 必须获得辅助功能权限，才能向其他应用模拟复制操作。

---

<div align="center">
  <sub>Built with Rust · Tauri 2 · Made for a quieter capture workflow.</sub>
</div>
