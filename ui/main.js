// 设置界面逻辑：仅调用 Rust 后端命令（window.__TAURI__，withGlobalTauri），
// 所有真实功能（快捷键注册、剪贴板、登录/同步、本地列表）都在 Rust + OS 层。
// 注意：这里的键盘事件只用于“录制新快捷键”这一配置行为，
// 全局快捷键监听本身是操作系统级的，与网页事件无关。

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
const isMac = navigator.userAgent.includes("Mac");
let recording = false;
let pendingCombo = null; // 冲突警告（warn）下待用户确认的快捷键

const STATUS_LABEL = { synced: "已同步", pending: "待同步", local: "仅本地" };

function addLog(text, isError = false) {
  const list = $("capture-log");
  const item = document.createElement("li");
  if (isError) item.className = "error";
  item.textContent = text;
  list.prepend(item);
  while (list.children.length > 30) list.removeChild(list.lastChild);
}

function renderWords(words) {
  const list = $("word-list");
  list.innerHTML = "";
  // 最新采集的在最上面；服务端/采集箱侧按加入时间升序是另一回事。
  const shown = [...words].reverse();
  for (const entry of shown) {
    const li = document.createElement("li");
    const word = document.createElement("span");
    word.className = "word";
    word.textContent = entry.word;
    const tag = document.createElement("span");
    tag.className = `tag ${entry.status}`;
    tag.textContent = STATUS_LABEL[entry.status] || entry.status;
    const copy = document.createElement("button");
    copy.className = "copy-btn";
    copy.textContent = "复制";
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(entry.word);
        copy.textContent = "已复制";
        setTimeout(() => { copy.textContent = "复制"; }, 1200);
      } catch (err) {
        addLog(`复制失败：${err}`, true);
      }
    });
    li.append(word, tag, copy);
    list.appendChild(li);
  }
  $("word-empty").classList.toggle("hidden", words.length > 0);
}

async function refresh() {
  try {
    const [cfg, status, auth, words] = await Promise.all([
      invoke("get_config"),
      invoke("get_runtime_status"),
      invoke("get_auth_status"),
      invoke("get_words"),
    ]);
    // 账号区
    $("avatar").textContent = (auth.username || "W").slice(0, 1).toUpperCase();
    $("account-name").textContent = auth.username || "未登录";
    $("account-sub").textContent = auth.loggedIn
      ? `设备：${auth.deviceName}`
      : "登录 Word Island 账号后开始采集";
    $("pill-bound").classList.toggle("hidden", !auth.loggedIn);
    const conn = $("pill-conn");
    conn.textContent = auth.connected ? "已连接" : "未连接";
    conn.classList.toggle("on", auth.connected);
    $("btn-logout").classList.toggle("hidden", !auth.loggedIn);
    $("login-card").classList.toggle("hidden", auth.loggedIn);
    if (!auth.loggedIn) {
      $("login-server").value = cfg.serverUrl;
      $("login-device").value = cfg.deviceName;
      if (!$("login-user").value && cfg.username) $("login-user").value = cfg.username;
    }
    if (auth.needsRelogin) {
      addLog("登录已过期或被撤销，请重新登录", true);
    }
    // 模式
    $("mode-sync").classList.toggle("selected", cfg.mode === "sync");
    $("mode-local").classList.toggle("selected", cfg.mode === "local");
    $("mode-hint").textContent =
      cfg.mode === "sync"
        ? auth.loggedIn
          ? "同步模式：采集后发到采集箱；离线时先存本地，联网后自动补发。"
          : "同步模式：尚未登录，采集的词先存在本机，登录后自动补发。"
        : "本机模式：只存本机列表，不上传。";
    // 列表与待同步数
    renderWords(words);
    $("pending-count").textContent = `${status.pendingCount} 个`;
    // 设置
    $("opt-notify").checked = cfg.notificationsEnabled;
    $("opt-autostart").checked = cfg.autostart;
    $("setting-server").value = cfg.serverUrl;
    $("setting-device").value = cfg.deviceName;
    $("shortcut-hint").textContent = `当前：${status.shortcutDisplay}（按此快捷键采集选中单词）`;
    // 底部状态栏：只显示 连接/未连接
    $("status-dot").classList.toggle("off", !auth.connected);
    $("status-dot").classList.toggle("paused", status.paused);
    $("status-text").textContent = status.paused
      ? "已暂停"
      : auth.connected
        ? "已连接"
        : "未连接";
    $("status-pending").textContent = `待同步 ${status.pendingCount} 个`;
    $("status-collected").textContent = `本次已采集 ${status.collected} 个`;
    $("btn-pause").textContent = status.paused ? "恢复采集" : "暂停";
    $("btn-pause").dataset.paused = status.paused ? "1" : "0";
    if (status.lastError) addLog(`出错：${status.lastError}`, true);
    // 辅助功能权限横幅仅 macOS 显示
    $("ax-banner").classList.toggle("hidden", !isMac || status.accessibilityGranted);
    $("shortcut-rec").textContent = "点击录制";
    $("shortcut-rec").classList.remove("recording");
    $("shortcut-force").classList.add("hidden");
    $("shortcut-hint").classList.remove("err", "warn");
    if (!recording) $("shortcut-hint").textContent = `当前：${status.shortcutDisplay}（按此快捷键采集选中单词）`;
    pendingCombo = null;
    recording = false;
  } catch (err) {
    addLog(`读取状态失败：${err}`, true);
  }
}

// ---------- 事件（来自 Rust 后端） ----------
listen("collector-event", (event) => {
  const p = event.payload;
  if (p.kind === "captured") {
    const suffix = p.syncStatus === "synced"
      ? "已同步到采集箱"
      : p.syncStatus === "pending"
        ? "已保存，待联网后同步"
        : "已保存到本机";
    addLog(`已采集：${p.word}（${suffix}）`);
  } else {
    addLog(`出错：${p.message}`, true);
  }
  refresh();
});
listen("status-changed", refresh);

// ---------- 登录 / 退出 ----------
$("btn-login").addEventListener("click", async () => {
  const errEl = $("login-error");
  errEl.classList.add("hidden");
  const username = $("login-user").value.trim();
  const password = $("login-pass").value;
  const deviceName = $("login-device").value.trim();
  const serverUrl = $("login-server").value.trim();
  if (!username || !password) {
    errEl.textContent = "请输入用户名和密码";
    errEl.classList.remove("hidden");
    return;
  }
  $("btn-login").disabled = true;
  $("btn-login").textContent = "登录中…";
  try {
    await invoke("login", { username, password, deviceName, serverUrl });
    $("login-pass").value = "";
    addLog(`已登录并绑定：${username}`);
  } catch (err) {
    errEl.textContent = String(err);
    errEl.classList.remove("hidden");
  } finally {
    $("btn-login").disabled = false;
    $("btn-login").textContent = "登录并绑定";
  }
  refresh();
});

$("btn-logout").addEventListener("click", async () => {
  try {
    await invoke("logout");
    addLog("已退出登录");
  } catch (err) {
    addLog(`退出登录失败：${err}`, true);
  }
  refresh();
});

// ---------- 模式切换 ----------
$("mode-sync").addEventListener("click", async () => {
  try {
    await invoke("set_mode", { mode: "sync" });
  } catch (err) {
    addLog(`切换模式失败：${err}`, true);
  }
  refresh();
});
$("mode-local").addEventListener("click", async () => {
  try {
    await invoke("set_mode", { mode: "local" });
  } catch (err) {
    addLog(`切换模式失败：${err}`, true);
  }
  refresh();
});

// ---------- 单词列表操作 ----------
$("btn-copy-all").addEventListener("click", async () => {
  try {
    const words = await invoke("get_words");
    if (words.length === 0) return;
    await navigator.clipboard.writeText(words.map((w) => w.word).join("\n"));
    addLog(`已复制 ${words.length} 个单词`);
  } catch (err) {
    addLog(`复制失败：${err}`, true);
  }
});

$("btn-flush").addEventListener("click", async () => {
  try {
    const report = await invoke("flush_outbox");
    addLog(report.sent > 0 ? `已补发 ${report.sent} 个单词，待同步 ${report.remaining} 个` : "没有待同步的单词");
  } catch (err) {
    addLog(`同步失败：${err}`, true);
  }
  refresh();
});

// ---------- 操作绑定 ----------
$("btn-pause").addEventListener("click", async () => {
  try {
    await invoke($("btn-pause").dataset.paused === "1" ? "resume_capture" : "pause_capture");
  } catch (err) {
    addLog(`操作失败：${err}`, true);
  }
  refresh();
});

$("opt-notify").addEventListener("change", (e) =>
  invoke("update_settings", { notificationsEnabled: e.target.checked }).then(refresh)
);
$("opt-autostart").addEventListener("change", async (e) => {
  try {
    await invoke("update_settings", { autostart: e.target.checked });
  } catch (err) {
    addLog(`设置开机启动失败：${err}`, true);
    refresh();
  }
});

$("setting-server").addEventListener("change", async (e) => {
  try {
    await invoke("update_settings", { serverUrl: e.target.value });
  } catch (err) {
    addLog(`保存失败：${err}`, true);
  }
  refresh();
});

$("setting-device").addEventListener("change", async (e) => {
  try {
    await invoke("update_settings", { deviceName: e.target.value });
  } catch (err) {
    addLog(`保存失败：${err}`, true);
  }
  refresh();
});

$("btn-capture-now").addEventListener("click", async () => {
  try {
    const word = await invoke("capture_now");
    addLog(`已采集：${word}`);
  } catch (err) {
    addLog(`采集失败：${err}`, true);
  }
  refresh();
});

$("btn-open-ax").addEventListener("click", () => invoke("open_accessibility_settings"));

// ---------- 快捷键录制（仅写入配置，注册由 Rust 完成） ----------
$("shortcut-rec").addEventListener("click", () => {
  if (recording) return;
  recording = true;
  $("shortcut-rec").textContent = "请按下新的快捷键…";
  $("shortcut-rec").classList.add("recording");
});

const PUNCT_KEYS = {
  Comma: ",", Period: ".", Minus: "-", Equal: "=", Slash: "/", Backquote: "`",
  Semicolon: ";", Quote: "'", BracketLeft: "[", BracketRight: "]",
};

function keyFromEvent(e) {
  const code = e.code || "";
  if (code.startsWith("Key")) return code.slice(3).toLowerCase();
  if (code.startsWith("Digit")) return code.slice(5);
  if (PUNCT_KEYS[code]) return PUNCT_KEYS[code];
  const k = (e.key || "").toLowerCase();
  return /^[a-z0-9]$/.test(k) ? k : null;
}

window.addEventListener("keydown", async (e) => {
  if (!recording) return;
  e.preventDefault();
  e.stopPropagation();

  if (e.key === "Escape") {
    recording = false;
    $("shortcut-rec").textContent = "点击录制";
    $("shortcut-rec").classList.remove("recording");
    return;
  }

  const parts = [];
  if (e.ctrlKey) parts.push("ctrl");
  if (e.metaKey) parts.push("meta");
  if (e.altKey) parts.push("alt");
  if (e.shiftKey) parts.push("shift");
  const key = keyFromEvent(e);
  if (!key || parts.length === 0) return; // 必须包含至少一个修饰键

  const combo = [...parts, key].join("+");

  try {
    // 冲突检测：blocked 拒绝保存；warn 提示后允许强制保存；ok 直接保存
    const report = await invoke("check_shortcut_conflict", { shortcut: combo });
    if (report.level === "blocked") {
      $("shortcut-hint").textContent = `⛔ ${report.message}`;
      $("shortcut-hint").classList.add("err");
      addLog(`快捷键 ${combo} 被拒绝：${report.message}`, true);
      recording = false;
      $("shortcut-rec").textContent = "点击录制";
      $("shortcut-rec").classList.remove("recording");
      return;
    }
    if (report.level === "warn") {
      pendingCombo = combo;
      $("shortcut-hint").textContent = `⚠️ ${report.message}`;
      $("shortcut-hint").classList.add("warn");
      $("shortcut-force").classList.remove("hidden");
      return;
    }
    await saveShortcut(combo, report.display);
  } catch (err) {
    addLog(`快捷键设置失败：${err}`, true);
    recording = false;
    $("shortcut-rec").textContent = "点击录制";
    $("shortcut-rec").classList.remove("recording");
  }
});

async function saveShortcut(combo, display) {
  await invoke("set_shortcut", { shortcut: combo });
  addLog(`全局快捷键已更新为 ${display || combo}`);
  recording = false;
  refresh();
}

$("shortcut-force").addEventListener("click", async () => {
  if (!pendingCombo) return;
  try {
    await saveShortcut(pendingCombo);
  } catch (err) {
    addLog(`快捷键设置失败：${err}`, true);
    refresh();
  }
});

window.addEventListener("focus", refresh); // macOS 授权回来后刷新权限状态
refresh();
