// PSAXI-Offline: play modes (solo / host / join), dual box, the local server
// (start/stop/status/logs/install) and the Accounts tab.
// Uses $, invoke, state, setMsg, errText, busy, refreshState, showTab, savePartial (main.js),
// banner/hideBanner/fmtBytes/ensureClientUpToDate (updates.js), listen.

let overview = null;  // server_overview result
let srvStatus = null; // supervisor status (null = not running)
let serverUpdate = null;
let installing = false;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const mode = () => state?.settings.mode || "solo";
const usesLocalServer = () => mode() !== "join";

// ---------- mode ----------
const MODE_HINTS = {
  solo: "Runs the PSA XI server on this PC just for you. It starts when you press Play and stops a minute after you close the game.",
  host: "Runs the server on this PC and lets other PCs on your network join. Friends pick \"Join LAN game\" in their PSAXI-Offline.",
  join: "Plays on another PC's PSAXI-Offline server (Host LAN game). Your account is created on the host the first time you play.",
};

function showMode() {
  const m = mode();
  document.querySelectorAll(".segmented [data-mode]").forEach((b) => b.classList.toggle("active", b.dataset.mode === m));
  $("join-box").hidden = m !== "join";
  if (!$("join-address").matches(":focus")) $("join-address").value = state.settings.joinAddress || "";
  let hint = MODE_HINTS[m];
  if (m === "host" && overview) {
    const ip = state.loginAddress || overview.lanIps?.[0];
    hint += ip ? ` Friends join at ${ip}.` : " No LAN address found: connect to a network first.";
    hint += " Windows may ask to allow the server through the firewall: allow it on private networks.";
  }
  $("mode-hint").textContent = hint;
}

document.querySelectorAll(".segmented [data-mode]").forEach((b) =>
  b.addEventListener("click", async () => {
    if (b.dataset.mode === mode()) return;
    if (srvStatus && b.dataset.mode !== mode()) {
      setMsg($("play-msg"), "The server is running: the new mode applies the next time it starts (Server > Restart).", "info");
    }
    await savePartial({ mode: b.dataset.mode }, "");
    await refreshState();
  }),
);

$("join-address").addEventListener("change", async () => {
  await savePartial({ joinAddress: $("join-address").value.trim() }, "");
  await refreshState();
});

$("lan-scan").addEventListener("click", () =>
  busy($("lan-scan"), "Searching…", async () => {
    const list = $("lan-list");
    list.innerHTML = `<p class="hint">Listening for LAN games…</p>`;
    try {
      const hosts = await invoke("scan_lan");
      if (!hosts.length) {
        list.innerHTML = `<p class="hint">No games found. Make sure the host picked "Host LAN game" and its server is running, and that both PCs are on the same network. You can also type the host's address.</p>`;
        return;
      }
      list.innerHTML = hosts
        .map((h) => `<button type="button" class="lan-host" data-addr="${esc(h.address)}"><strong>${esc(h.name)}</strong><span>${esc(h.address)} · v${esc(h.version)} · ${h.players} playing</span></button>`)
        .join("");
      list.querySelectorAll("[data-addr]").forEach((b) =>
        b.addEventListener("click", async () => {
          $("join-address").value = b.dataset.addr;
          await savePartial({ joinAddress: b.dataset.addr }, "");
          await refreshState();
          setMsg($("play-msg"), `Joining ${b.dataset.addr}. Enter your account and press Play.`, "ok");
        }),
      );
    } catch (err) {
      list.innerHTML = `<p class="hint err">${esc(errText(err))}</p>`;
    }
  }),
);

$("play-dual").addEventListener("change", async () => {
  const on = $("play-dual").checked;
  $("dual-box").hidden = !on;
  await savePartial({ dualBox: on }, "");
});

// ---------- status ----------
const PHASE_TEXT = { starting: "Starting", running: "Running", stopping: "Stopping", stopped: "Stopped", error: "Error" };

function showStatus() {
  const box = $("status");
  const text = $("status-text");
  if (mode() === "join") {
    box.dataset.state = "checking";
    text.textContent = state.settings.joinAddress ? `Joining ${state.settings.joinAddress}` : "Join: no host chosen";
  } else if (!srvStatus) {
    box.dataset.state = overview?.bundle ? "idle" : "offline";
    text.textContent = overview?.bundle ? "Server stopped" : "Server not installed";
  } else {
    box.dataset.state = srvStatus.phase === "running" ? "online" : srvStatus.phase === "error" ? "offline" : "degraded";
    text.textContent = srvStatus.phase === "running" ? `Server running${srvStatus.gameWindows ? ` · ${srvStatus.gameWindows} playing` : ""}` : PHASE_TEXT[srvStatus.phase] || srvStatus.phase;
  }

  $("srv-phase").textContent = srvStatus ? `${PHASE_TEXT[srvStatus.phase] || srvStatus.phase}: ${srvStatus.message}` : overview?.bundle ? "Stopped." : "The server isn't installed yet (see Server files below).";
  $("srv-phase").dataset.phase = srvStatus?.phase || "stopped";
  const procs = srvStatus?.procs || [];
  $("srv-procs").innerHTML = procs.length
    ? procs.map((p) => `<span class="proc" data-on="${p.running}"><span class="dot"></span>${esc(p.label)}${p.restarts ? ` <small>(restarted ${p.restarts}×)</small>` : ""}</span>`).join("")
    : "";
  const running = !!srvStatus && srvStatus.phase !== "stopped" && srvStatus.phase !== "error";
  $("srv-start").disabled = running || !overview?.bundle || mode() === "join" || installing;
  $("srv-stop").disabled = !running;
  $("srv-restart").disabled = !running;
  $("srv-web").disabled = !srvStatus?.webUrl;
  if (srvStatus?.mode === "host") {
    $("srv-address").textContent = `LAN players connect to ${srvStatus.zoneIp}. Dashboard: http://${srvStatus.zoneIp}:${overview?.webPort ?? ""}/`;
  } else if (srvStatus) {
    $("srv-address").textContent = "Only this PC can connect (Solo). Pick \"Host LAN game\" on the Play tab to let others join.";
  } else {
    $("srv-address").textContent = "";
  }
  $("bundle-banner").hidden = !overview || !!overview.bundle || mode() === "join";
  $("bundle-banner-text").textContent = overview?.portable
    ? "The server files next to the launcher are missing or damaged."
    : "The PSA XI server isn't installed yet. Download it once on the Server tab (or use the portable download that includes it).";
}

function showBundle() {
  if (!overview) return;
  const b = overview.bundle;
  const lines = [];
  if (b) {
    lines.push(`Server ${b.version} · LandSandBoat ${String(b.lsbRef || "").slice(0, 8)} · PSA XI ${String(b.psaxiRef || "").slice(0, 8)} · MariaDB ${b.mariadbVersion || "?"}`);
  } else {
    lines.push(overview.bundleError || "Not installed.");
  }
  lines.push(`Server folder: ${overview.bundleDir}`);
  lines.push(`Your data (database, logs): ${overview.dataDir}${overview.portable ? " (portable)" : ""}`);
  if (serverUpdate?.available) lines.push(`Update available: ${serverUpdate.latest.version} (${fmtBytes(serverUpdate.latest.size)}).`);
  $("srv-bundle").textContent = lines.join("\n");
  $("srv-install").textContent = b ? (serverUpdate?.available ? `Update to ${serverUpdate.latest.version}` : "Reinstall the server") : "Download the server";
  $("srv-install").hidden = !!b && !serverUpdate?.available && !b.version;
  $("set-paths").textContent = `Data folder: ${overview.dataDir}${overview.portable ? " (portable: everything stays next to the launcher)" : ""}`;
}

async function refreshOverview() {
  try {
    overview = await invoke("server_overview");
    srvStatus = overview.status;
  } catch (err) {
    console.warn(err);
  }
  showBundle();
  showStatus();
  showMode();
}

async function pollStatus() {
  try {
    srvStatus = await invoke("local_server_status");
  } catch {
    srvStatus = null;
  }
  showStatus();
}

// Called by main.js refreshState().
function offlineStateChanged() {
  showMode();
  showStatus();
  $("acc-target").textContent = mode() === "join"
    ? `Accounts on ${state.settings.joinAddress || "the host"} (Join mode).`
    : "Accounts on your own server. Play creates new accounts automatically; use this to add more or change a password.";
}

// ---------- start / stop ----------
async function startServer(msgEl) {
  if (!overview?.bundle) throw new Error("The server isn't installed. Download it on the Server tab first.");
  await invoke("server_start");
  await pollStatus();
}

// Waits until the map server is ready; shows progress in msgEl.
async function waitReady(msgEl, timeoutMs = 300000) {
  const until = Date.now() + timeoutMs;
  while (Date.now() < until) {
    await pollStatus();
    if (!srvStatus) throw new Error("The server stopped while starting. See the Server tab for its logs.");
    if (srvStatus.phase === "error") throw new Error(srvStatus.message);
    if (srvStatus.ready) return;
    if (msgEl) setMsg(msgEl, srvStatus.message || "Starting the server…", "info");
    await sleep(1000);
  }
  throw new Error("The server is taking too long to start. See the Server tab for its logs.");
}

async function stopServer() {
  await invoke("server_stop");
  await pollStatus();
}

$("srv-start").addEventListener("click", () =>
  busy($("srv-start"), "Starting…", async () => {
    const msg = $("srv-msg");
    try {
      await startServer(msg);
      await waitReady(msg);
      setMsg(msg, "Server is running.", "ok");
      refreshPatches();
    } catch (err) {
      setMsg(msg, errText(err), "err");
    }
  }),
);

$("srv-stop").addEventListener("click", () =>
  busy($("srv-stop"), "Stopping…", async () => {
    const msg = $("srv-msg");
    if (srvStatus?.gameWindows && !confirm("The game is still running. Log out first so your character is saved. Stop the server anyway?")) return;
    try {
      setMsg(msg, "Stopping the server…", "info");
      await stopServer();
      setMsg(msg, "Server stopped.", "ok");
    } catch (err) {
      setMsg(msg, errText(err), "err");
    }
  }),
);

async function restartServer(msg) {
  if (srvStatus?.gameWindows && !confirm("The game is still running and will be disconnected. Restart the server anyway?")) return;
  setMsg(msg, "Stopping the server…", "info");
  await stopServer();
  await startServer(msg);
  await waitReady(msg);
  setMsg(msg, "Server restarted.", "ok");
}

$("srv-restart").addEventListener("click", () =>
  busy($("srv-restart"), "Restarting…", async () => {
    try {
      await restartServer($("srv-msg"));
    } catch (err) {
      setMsg($("srv-msg"), errText(err), "err");
    }
  }),
);

$("srv-web").addEventListener("click", () => srvStatus?.webUrl && invoke("open_external", { target: srvStatus.webUrl }).catch((e) => setMsg($("srv-msg"), errText(e), "err")));
$("srv-logs-dir").addEventListener("click", async () => {
  try {
    await invoke("open_external", { target: await invoke("server_log_dir") });
  } catch (err) {
    setMsg($("srv-msg"), errText(err), "err");
  }
});

async function refreshLog() {
  try {
    const text = await invoke("server_log", { name: $("srv-log-name").value, maxBytes: 48000 });
    const pre = $("srv-log");
    const atBottom = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 30;
    pre.textContent = text || "(empty)";
    if (atBottom) pre.scrollTop = pre.scrollHeight;
  } catch (err) {
    $("srv-log").textContent = errText(err);
  }
}
$("srv-log-name").addEventListener("change", refreshLog);
$("srv-log-refresh").addEventListener("click", refreshLog);

// ---------- server files ----------
listen("server-install-progress", ({ payload: p }) => {
  if (!installing) return;
  $("srv-progress").hidden = false;
  $("srv-bar").style.width = `${p.total ? Math.min(100, (p.done / p.total) * 100).toFixed(1) : 0}%`;
  const text = p.phase === "download" ? `Downloading the server… ${fmtBytes(p.done)} / ${fmtBytes(p.total)}` : "Unpacking the server…";
  setMsg($("srv-msg"), text, "info");
  if ($("play-progress")) {
    $("play-progress").hidden = false;
    $("play-bar").style.width = $("srv-bar").style.width;
    setMsg($("play-msg"), text, "info");
  }
});

async function installServer() {
  if (srvStatus) throw new Error("Stop the server first.");
  installing = true;
  showStatus();
  try {
    const info = await invoke("server_install");
    serverUpdate = null;
    return info;
  } finally {
    installing = false;
    $("srv-progress").hidden = true;
    $("play-progress").hidden = true;
    await refreshOverview();
  }
}

$("srv-install").addEventListener("click", () =>
  busy($("srv-install"), "Installing…", async () => {
    try {
      const info = await installServer();
      setMsg($("srv-msg"), `Server ${info.version} installed.`, "ok");
    } catch (err) {
      setMsg($("srv-msg"), errText(err), "err");
    }
  }),
);

// Returns the update info (or null). quiet=false shows a banner when one is available.
async function checkServerUpdate(showResult) {
  try {
    serverUpdate = await invoke("server_check_update");
  } catch (err) {
    if (showResult) setMsg($("srv-msg"), errText(err), "err");
    return null;
  }
  showBundle();
  if (serverUpdate.available && overview?.bundle) {
    banner({
      title: `Server update available: ${serverUpdate.latest.version}`,
      detail: serverUpdate.latest.notes || fmtBytes(serverUpdate.latest.size),
      button: "Open Server",
      onClick: () => showTab("server"),
    });
  }
  if (showResult) setMsg($("srv-msg"), serverUpdate.available ? `Server ${serverUpdate.latest.version} is available.` : "The server is up to date.", "ok");
  return serverUpdate;
}

$("srv-check").addEventListener("click", () => busy($("srv-check"), "Checking…", () => checkServerUpdate(true)));

$("srv-pick").addEventListener("click", async () => {
  try {
    const dir = await invoke("server_pick_dir");
    if (dir) setMsg($("srv-msg"), `Using the server in ${dir}.`, "ok");
    await refreshOverview();
  } catch (err) {
    setMsg($("srv-msg"), errText(err), "err");
  }
});

// ---------- play ----------
function credentials(second) {
  const user = $(second ? "play-user2" : "play-user").value.trim();
  const pass = $(second ? "play-pass2" : "play-pass").value;
  return { user, pass };
}

function checkAccount(user, pass, label, savedOk) {
  if (!/^[A-Za-z0-9]{3,15}$/.test(user)) throw new Error(`${label}: the username must be 3–15 letters or numbers.`);
  if (!pass && !savedOk) throw new Error(`${label}: enter a password.`);
  if (pass && (pass.length < 6 || pass.length > 32)) throw new Error(`${label}: the password must be 6–32 characters.`);
}

$("form-play").addEventListener("submit", async (e) => {
  e.preventDefault();
  const msg = $("play-msg");
  if (typeof modBusy !== "undefined" && modBusy) return setMsg(msg, `Wait for ${modBusy.name} to finish downloading (Mods tab).`, "info");
  setMsg(msg, "");
  await busy($("play-btn"), "Starting…", async () => {
    try {
      if (state.gameDirError) throw new Error(state.gameDirError);
      const dual = $("play-dual").checked;
      const a = credentials(false);
      const b = credentials(true);
      const savedA = state.hasSavedPassword && a.user.toLowerCase() === (state.settings.username || "").toLowerCase();
      checkAccount(a.user, a.pass, "Account", savedA);
      if (dual) {
        checkAccount(b.user, b.pass, "Second account", b.user.toLowerCase() === (state.settings.username2 || "").toLowerCase());
        if (a.user.toLowerCase() === b.user.toLowerCase()) throw new Error("Dual box needs two different accounts.");
      }
      if (mode() === "join" && !state.settings.joinAddress) throw new Error("Enter the host's address, or press Find LAN games.");

      // 1. The local server (Solo / Host): install if needed, start, wait until ready.
      if (usesLocalServer()) {
        if (!overview?.bundle) {
          if (overview?.portable) throw new Error("The server files next to the launcher are missing. Re-extract the portable download.");
          if (!confirm("The PSA XI server isn't installed yet. Download it now (one time, needs internet)?")) return;
          setMsg(msg, "Downloading the server…", "info");
          await installServer();
        }
        if (!srvStatus || srvStatus.phase === "stopped" || srvStatus.phase === "error") {
          setMsg(msg, "Starting the server…", "info");
          await startServer(msg);
        }
        await waitReady(msg);
      }

      // 2. Game files (only with "Check for updates" on).
      if (state.settings.checkUpdates && !(await ensureClientUpToDate(msg))) return;

      // 3. Accounts: created on the server the first time.
      const server = state.loginAddress;
      for (const [acct, label] of dual ? [[a, "account"], [b, "second account"]] : [[a, "account"]]) {
        if (!acct.pass) continue; // remembered password: the account already exists
        setMsg(msg, `Checking your ${label}…`, "info");
        const created = await invoke("ensure_account", { server, username: acct.user, password: acct.pass });
        if (created) setMsg(msg, `Created ${label} ${acct.user}.`, "ok");
      }

      // 4. The game window(s).
      setMsg(msg, dual ? "Starting the first game window…" : "Starting the game…", "info");
      const notice = await invoke("launch_game", {
        username: a.user,
        password: a.pass,
        otp: "",
        rememberUsername: true,
        rememberPassword: $("play-remember-pass").checked,
        lastWindow: !dual,
        secondAccount: false,
      });
      if (dual) {
        // Let the first xiloader log in before the second one starts.
        setMsg(msg, "Starting the second game window in a few seconds…", "info");
        await sleep(9000);
        await invoke("launch_game", {
          username: b.user,
          password: b.pass,
          otp: "",
          rememberUsername: true,
          rememberPassword: $("play-remember-pass").checked,
          lastWindow: true,
          secondAccount: true,
        });
      }
      $("play-pass").value = "";
      $("play-pass2").value = "";
      setMsg(msg, notice ? `Game starting. ${notice}` : dual ? "Both game windows starting… have fun!" : "Game starting… have fun!", notice ? "info" : "ok");
      await refreshState();
    } catch (err) {
      setMsg(msg, errText(err), "err");
    }
  });
});

// ---------- accounts ----------
async function refreshAccounts() {
  const list = $("acc-list");
  if (mode() === "join") {
    list.innerHTML = `<p class="hint">In Join mode the accounts live on the host's server.</p>`;
    return;
  }
  try {
    const accounts = await invoke("list_accounts");
    list.innerHTML = accounts.length
      ? `<table class="acc-table"><tr><th>Account</th><th>Characters</th></tr>${accounts
          .map((a) => `<tr><td>${esc(a.login)}</td><td>${a.characters.length ? esc(a.characters.join(", ")) : '<span class="hint">none yet</span>'}</td></tr>`)
          .join("")}</table>`
      : `<p class="hint">No accounts yet. Press Play with a new username, or create one below.</p>`;
  } catch (err) {
    list.innerHTML = `<p class="hint">${esc(errText(err))}</p>`;
  }
}
$("acc-refresh").addEventListener("click", refreshAccounts);
document.querySelector('.tab[data-tab="accounts"]').addEventListener("click", refreshAccounts);
document.querySelector('.tab[data-tab="server"]').addEventListener("click", () => {
  refreshOverview();
  refreshPatches();
  refreshLog();
});

// ---------- server patches (drag and drop) ----------
async function refreshPatches() {
  let res;
  try {
    res = await invoke("server_patches");
  } catch {
    return;
  }
  const list = $("patch-list");
  list.replaceChildren();
  for (const p of res.patches.slice(0, 8)) {
    const m = p.manifest;
    const row = document.createElement("div");
    row.className = "patch";
    const meta = document.createElement("div");
    meta.className = "meta";
    const title = document.createElement("b");
    title.textContent = m.name || p.file.split(/[\\/]/).pop();
    const desc = document.createElement("small");
    desc.textContent = m.description || (m.database ? "Database" : "") + (p.files ? ` · ${p.files} file(s)` : "");
    meta.append(title, desc);
    const right = document.createElement("span");
    right.className = "btns";
    const tag = document.createElement("span");
    tag.className = `tag ${p.state}`;
    tag.textContent = { pending: "Applies on next start", applied: "Applied", invalid: "Not a valid patch" }[p.state] || p.state;
    right.append(tag);
    if (p.state !== "applied") {
      const rm = document.createElement("button");
      rm.type = "button";
      rm.className = "secondary small";
      rm.textContent = "Remove";
      rm.addEventListener("click", async () => {
        try {
          await invoke("server_remove_patch", { file: p.file });
        } catch (err) {
          setMsg($("srv-msg"), errText(err), "err");
        }
        refreshPatches();
      });
      right.append(rm);
    }
    row.append(meta, right);
    list.append(row);
  }
  $("patch-folder").onclick = () => invoke("open_external", { target: res.dir }).catch((e) => setMsg($("srv-msg"), errText(e), "err"));
  $("patch-backups").onclick = () =>
    invoke("open_external", { target: res.backupsDir }).catch(() => setMsg($("srv-msg"), "No backups yet: one is made when a patch is applied.", "info"));
}

async function patchQueued(info) {
  const msg = $("srv-msg");
  showTab("server");
  await refreshPatches();
  const what = info.manifest.description || info.manifest.name;
  const replaces = info.manifest.replace_database ? " It replaces every account and character on this server (a backup is made first)." : "";
  if (srvStatus && srvStatus.phase !== "stopped" && srvStatus.phase !== "error") {
    if (confirm(`Patch added: ${what}.${replaces}\n\nRestart the server now to apply it?`)) {
      try {
        await restartServer(msg);
        setMsg(msg, "Patch applied and the server restarted.", "ok");
      } catch (err) {
        setMsg(msg, errText(err), "err");
      }
      refreshPatches();
      return;
    }
    setMsg(msg, "Patch added. It applies on the next server start.", "ok");
  } else {
    setMsg(msg, `Patch added: it applies when the server starts.${replaces}`, "ok");
  }
}

async function addPatch(path) {
  try {
    await patchQueued(await invoke("server_add_patch", { path }));
  } catch (err) {
    showTab("server");
    setMsg($("srv-msg"), errText(err), "err");
  }
}

$("patch-drop").addEventListener("click", async () => {
  try {
    const info = await invoke("server_pick_patch");
    if (info) await patchQueued(info);
  } catch (err) {
    setMsg($("srv-msg"), errText(err), "err");
  }
});
$("patch-drop").addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    $("patch-drop").click();
  }
});

// Files dropped anywhere on the window: a .zip is treated as a server patch.
(() => {
  const win = window.__TAURI__?.webviewWindow?.getCurrentWebviewWindow?.() || window.__TAURI__?.window?.getCurrentWindow?.();
  if (!win?.onDragDropEvent) return;
  win.onDragDropEvent((ev) => {
    const p = ev.payload;
    if (p.type === "enter" || p.type === "over") document.body.classList.add("drag-over");
    else document.body.classList.remove("drag-over");
    if (p.type !== "drop") return;
    const zips = (p.paths || []).filter((f) => f.toLowerCase().endsWith(".zip"));
    if (!zips.length) {
      if ((p.paths || []).length) setMsg($("srv-msg"), "Drop a server patch .zip file.", "err");
      return;
    }
    (async () => {
      for (const z of zips) await addPatch(z);
    })();
  });
})();

// ---------- boot ----------
(async () => {
  while (!state) await sleep(50);
  await refreshOverview();
  refreshPatches();
  if (!overview?.bundle && usesLocalServer() && state.settings.gameDir) showTab("server");
  setInterval(pollStatus, 3000);
  setInterval(() => {
    if ($("view-server").classList.contains("active")) refreshLog();
  }, 4000);
})();
