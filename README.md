# Word Collector — Word Island 官方采集应用

**选中英文单词 → 按全局快捷键 → 单词同步到 Word Island 采集箱。**

> 本分支（`word-island`）是 Word Island 定制版，长期独立维护，**不合回 main**。
> main 分支保持 Obsidian 原版不变。本分支已砍掉全部 Obsidian 功能
> （不选 vault、不写 md、不做 md 去重；`src-tauri/src/markdown.rs` 文件
> 仍留在仓库里但已断开引用、不再编译）。

不打开浏览器、不弹输入框、不需要手动复制粘贴。
核心业务全部由 Rust 后端 + 操作系统 API 完成（Tauri 2 架构），HTML/JS 界面仅承载设置项。

支持 **Windows** 与 **macOS** 双平台（PC 优先；移动端见 Word Island Issue #116）。

---

## 工作原理

```
你选中单词 → 按下全局快捷键
    ↓
备份剪贴板（含图片）
    ↓
向当前前台应用合成一次复制键（Windows: Ctrl+C / macOS: ⌘C）
    ↓
轮询读取新剪贴板内容 → 校验（只采单字：字母、连字符、撇号）
    ↓
恢复原剪贴板 → 按模式路由：
    ├─ 同步到采集箱：记待同步 + 进离线队列 → POST /api/inbox/words
    │   （离线时先存队列，联网后按序补发，服务端确认后才清除）
    └─ 仅保存在本机：记入本机列表（words.json），一行一个词，自己复制
    ↓
系统通知
```

全程约 1 秒，剪贴板恢复原样，不打断你的工作流。采集时不去重：
同一词采两次，采集箱出现两行（去重只在 Word Island 导入词库时做）。

## 功能

| 能力 | 实现方式 |
| --- | --- |
| 全局快捷键（默认 `Ctrl+Alt+W` / `⌃⌥W`，可录制更换） | `tauri-plugin-global-shortcut`：macOS Carbon `RegisterEventHotKey`，Windows `RegisterHotKey`，后台/未聚焦均生效 |
| 获取选中文本 | OS 原生键盘模拟（Windows `SendInput`，macOS `CGEventPost`），注入前自动等待修饰键松开，避免快捷键组合键干扰 |
| 快捷键冲突检测 | 内置系统级/高频编辑键清单，录制新快捷键时实时提示 blocked / warn |
| 登录/绑定 | 应用内输入 Word Island 账号密码登录，登录成功自动绑定；密码只用于本次登录交换，不存储；令牌只存系统钥匙串（macOS Keychain / Windows Credential Manager），绝不写配置文件与日志；每账号最多绑定 5 台设备 |
| 同步到采集箱 | `POST /api/inbox/words`（Bearer 应用令牌，超时 10 秒，单次上限 100 词）；401 时提示重新登录（令牌被撤销/过期） |
| 离线待发队列 | 本地 `outbox.json` 按序排队；断网采集不丢词，联网后自动补发（启动、登录、切模式、点“立即同步”时触发）；服务端确认（2xx + accepted 清单）后才清除；待同步数界面可见 |
| 本机单词列表 | 本地 `words.json`，一行一个纯单词，可复制；同步模式下每行带小标签：已同步 / 待同步 / 仅本地 |
| 采集模式（二选一，按设备） | 同步到采集箱 / 仅保存在本机；登录后选一次，设置里可切换；未登录或离线时自动落到本机模式 |
| 后台常驻 | 原生系统托盘/菜单栏（打开设置 / 暂停采集 / 恢复采集 / 退出）；关闭设置窗口 = 隐藏窗口，进程与快捷键继续运行 |
| 系统通知 | `tauri-plugin-notification`（可关闭） |
| 开机启动 | Windows：`HKCU\...\CurrentVersion\Run` 注册表项；macOS：`~/Library/LaunchAgents/com.wordcollector.desktop.plist` + `launchctl` |
| 配置持久化 | 系统配置目录 JSON（见下文"配置文件位置"） |

---

## Windows 与 macOS 的差异

| | Windows | macOS |
| --- | --- | --- |
| 默认快捷键 | `Ctrl + Alt + W` | `⌃ Control + ⌥ Option + W` |
| 系统权限 | 无需任何额外权限 | **必须授予辅助功能权限**（系统设置 > 隐私与安全性 > 辅助功能），否则无法模拟 ⌘C，应用会明确报错引导授权 |
| 安装产物 | NSIS 安装包 `.exe` / MSI 安装包 / 独立单文件 exe | `.app`（建议拖入 /Applications）/ `.dmg` |
| 开机启动机制 | 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | LaunchAgent plist + `launchctl` |
| 配置文件位置 | `%APPDATA%\word-collector\config.json` | `~/Library/Application Support/word-collector/config.json` |
| 令牌存储 | Windows Credential Manager | macOS Keychain |
| 构建环境要求 | Rust (MSVC) + Visual Studio Build Tools (C++ 桌面) + Node ≥ 18；WebView2 Runtime（Win11 自带） | Rust + Xcode Command Line Tools + Node ≥ 18 |
| 托盘 | 系统托盘图标 | 菜单栏图标（template 样式，随系统深浅色适配） |

其余功能（通知、暂停采集、录制快捷键、模式切换）两个平台完全一致。

---

## 安装

### 方式一：从源码构建（推荐，两个平台相同）

```bash
npm install
npm run tauri build
```

产物位置：

- **Windows**：
  - NSIS 安装包：`src-tauri/target/release/bundle/nsis/Word Collector_0.1.0_x64-setup.exe`
  - MSI 安装包：`src-tauri/target/release/bundle/msi/Word Collector_0.1.0_x64_en-US.msi`
  - 独立可执行文件：`src-tauri/target/release/word-collector.exe`（单文件即可运行）
- **macOS**：
  - App：`src-tauri/target/release/bundle/macos/Word Collector.app`
  - 安装包：`src-tauri/target/release/bundle/dmg/*.dmg`

可选：Windows 下用 Inno Setup 生成另一份安装包：`iscc windows\word-collector.iss`

### 方式二：直接运行单文件（Windows）

`word-collector.exe` 是独立的单文件程序，复制到任意位置双击即可运行，无需安装。

## 首次使用

1. 运行程序（安装版或单文件均可），设置窗口弹出，托盘出现图标。
2. 在登录卡片输入服务器地址（默认树莓派 Tailscale 地址）、Word Island
   用户名、密码、设备名（默认取 OS 名，可改），点“登录并绑定”。
   登录成功即自动绑定，令牌存入系统钥匙串。
3. 选一次采集模式：同步到采集箱 / 仅保存在本机（设置里可切换）。
4. 之后在任意软件选中英文单词，按 `Ctrl + Alt + W`（macOS `⌃ + ⌥ + W`）即可采集。

### macOS 补充

App 会提示辅助功能权限：点击"打开系统设置"，把 **Word Collector** 加入
隐私与安全性 > 辅助功能，然后回到 App。

### 日常使用（两平台一致）

- **采集**：在目标应用中选中单词 → 直接按全局快捷键。注意触发瞬间前台必须是
  选词的那个应用（设置窗口本身不算）。
- **后台运行**：关闭设置窗口只是隐藏，进程与快捷键继续工作；托盘/菜单栏
  右键可打开设置、暂停采集、恢复采集、退出。
- **暂停采集**：托盘菜单勾选"暂停采集"后快捷键不采集；恢复后正常。
- **更换快捷键**：设置界面点击"点击录制"，按下新组合键即可；与系统/高频
  快捷键冲突的组合会被直接拒绝，与常见应用快捷键冲突的可确认后强制保存。
- **退出登录**：账号区点“退出登录”，服务端令牌会被撤销，本地钥匙串里的
  令牌一并删除（离线时服务端撤销可能未完成，令牌 90 天后过期）。
- **查看采集箱**：去 Word Island 网页端词库页，左侧栏“词库”标题下方置顶的
  采集箱入口，批量勾选导入词库。

## 配置文件

JSON 配置随改随存，字段如下（均为设置界面可改项）：

```json
{
  "serverUrl": "http://100.104.168.34:3000",  // Word Island 服务器地址（配置项）
  "deviceName": "macOS",                       // 设备名（默认取 OS 名）
  "username": "perez",                         // 上次登录的用户名（仅展示用）
  "mode": "sync",                              // 采集模式：sync 同步到采集箱 / local 仅保存在本机
  "shortcut": "ctrl+alt+w",                    // 规范化后的全局快捷键
  "autostart": true,                           // 开机自启动
  "notificationsEnabled": true                 // 采集成功/失败的系统通知
}
```

本地数据（与 config.json 同目录）：`words.json`（本机单词列表）、
`outbox.json`（离线待发队列）。旧 Obsidian 版 config.json 里的
`vaultDir` / `targetFile` / `dedupEnabled` 会被忽略，不影响使用。

服务器地址是配置项：以后公网迁移只改这个地址 + 用令牌鉴权，绝不用 Tailscale 身份。

---

## 项目结构

```
word-collector/
├── ui/                        # Word Island 风格设置界面（HTML/CSS/JS，仅设置 UI）
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json        # 窗口 880px（Word Island 预览 v2）
│   ├── capabilities/default.json
│   ├── icons/                 # icns / ico / png（tools/gen_icons.py 生成）
│   └── src/
│       ├── main.rs            # 入口：插件、全局快捷键、托盘、窗口隐藏策略、启动补发
│       ├── commands.rs        # Tauri 命令 + 采集总入口 + 登录/同步/通知/事件
│       ├── collector.rs       # 采集管线：备份剪贴板→模拟复制→读取→恢复→单字校验
│       ├── sync.rs            # Word Island API 客户端 + 钥匙串 token + outbox 补发
│       ├── store.rs           # 本机单词列表 + 离线待发队列（words.json / outbox.json）
│       ├── config.rs          # 配置持久化 + 服务器地址/快捷键规范化（含单元测试）
│       ├── shortcut_conflict.rs # 快捷键冲突检测（平台化清单）
│       ├── state.rs           # 运行时状态（暂停/计数/最近错误/重登录标记）
│       ├── autostart.rs       # 开机启动（注册表 / LaunchAgent）
│       ├── tray.rs            # 系统托盘菜单
│       ├── markdown.rs        # ⚠️ 已废弃：文件留存但不再引用、不编译（Obsidian 原版遗留）
│       └── platform/
│           ├── mod.rs         # 平台分发
│           ├── macos.rs       # CGEvent / AXIsProcessTrusted / Dock 显隐（手写 FFI）
│           └── windows.rs     # SendInput 合成 Ctrl+C（含修饰键等待）
├── windows/word-collector.iss # Inno Setup 安装包脚本（可选，NSIS 为默认）
└── tools/gen_icons.py         # 图标生成（纯 Python，无依赖）
```

## 自动化测试

```bash
cd src-tauri
cargo test        # 单元 + 集成（集成测试需要 X 服务：Xvfb :99 & DISPLAY=:99 cargo test）
cargo clippy --all-targets
```

**36 个测试全部通过**（29 单元 + 3 API 端到端 + 4 集成），覆盖：

- 单元测试：单字校验（多词短语拒绝、弯撇号归一、拉丁扩展字母）、服务器地址
  校验、旧 Obsidian 配置兼容解析、快捷键规范化与平台化展示、快捷键冲突检测
  （含 Windows/macOS 专属用例）、本地列表/队列顺序与按序清除（含重复词）、
  登录 200/401/403（5 台上限文案）/429、投递鉴权头与 accepted 清单、撤销、
  网络错误时队列保留、钥匙串存取往返。
- API 端到端（`tests/api_e2e.rs`，mock 服务端）：离线采 3 个词 → 服务端不可达
  时补发失败队列无丢失 → 联网后按序补发（重复词发两次）；token 被撤销后
  同步 401 且队列保留；登录换 token → 撤销往返。
- 集成测试（`tests/integration.rs`）：在**真实 OS 剪贴板 + 真实文件系统**上运行
  完整采集管线（备份→复制→读取→恢复→校验→记入本机列表），验证：连续采集
  三个单词各占一行、同一词采两次产生两行（不去重）、多词短语被拒且剪贴板
  恢复、无新复制时报错且剪贴板不破坏。与生产路径唯一差别是注入"复制动作的
  等效结果"替代 CGEventPost/SendInput 键盘注入（macOS 键盘注入需要用户手工
  授予辅助功能权限，无法在无人值守环境完成）。

## 实机验证

### Linux VM（本机开发环境，已完成）

- [x] `cargo test` 36 个测试全部通过（`DISPLAY=:99` 下，Xvfb 手动启动；
      注意：`xvfb-run -a` 下 arboard 连不上 X11，须手动起 `Xvfb :99`）。
- [x] `cargo clippy --all-targets` 通过。
- [ ] 真实 Word Island 服务端联调：服务端接口（`POST /api/auth/app-token`、
      `POST /api/inbox/words`、`DELETE /api/auth/app-token`）尚未落地，
      目前用本地 mock 验证；服务端就绪后须对着真服务再跑一遍端到端
      （登录绑定 → 划词采集 → 采集箱出现该词）。

### Windows / macOS（待实机验证）

- [ ] `npm run tauri build` 正常产出安装包。
- [ ] 登录绑定 → 划词采集 → Word Island 采集箱出现该词。
- [ ] 离线采 3 个词 → 联网后自动补发，无丢失。
- [ ] 撤销 token 后同步失败并提示重新登录。
- [ ] 同一词采两次 → 采集箱出现两行。

## 排障

### 诊断模式

```bash
# 用真实配置跑一次完整采集管线并打印结果，装好后的排障入口
# 注意：诊断模式只做采集 + 本机记录，不会自动同步
word-collector.exe --test-capture          # Windows
"src-tauri/target/release/bundle/macos/Word Collector.app/Contents/MacOS/word-collector" --test-capture
```

### 诊断日志

设置环境变量 `WORD_COLLECTOR_DIAG=1` 后运行，会输出前台窗口标题、修饰键等待
时长、剪贴板轮询结果等日志，便于定位"没采到"类问题：

- 报"没有检测到新的复制内容"：多为触发瞬间前台不是选词的应用
  （例如焦点在设置窗口/桌面），或目标应用自定义了复制键位。
- macOS 报辅助功能权限错误：按界面引导去系统设置授权。
- 报"仅支持单个英文单词"：选中了多词短语，请逐词采集。
- 同步失败、待同步数一直不减少：检查服务器地址与网络；令牌被撤销/过期
  时界面会提示重新登录。

## 已知边界

- 键盘模拟发送的是标准复制键（⌘C / Ctrl+C）。个别应用自定义复制键位时无法采集。
- 触发瞬间前台必须是选词的应用；设置窗口里的"立即采集"按钮因焦点转移通常
  无法用于采集其他应用中的选中文本。
- macOS 未授予辅助功能权限时不会静默失败，会明确报错并引导授权。
- 采集依赖剪贴板中转（系统级限制），采集后会恢复原剪贴板；期间剪贴板监听类
  工具可能短暂看到复制内容。
- 令牌有效期 90 天；到期或被撤销后同步会 401，重新登录即可。
- Linux 上令牌存内核钥匙串（keyutils）：登出后仍在，**重启后需重新登录**；
  macOS Keychain / Windows Credential Manager 不受此限，持久保存。
