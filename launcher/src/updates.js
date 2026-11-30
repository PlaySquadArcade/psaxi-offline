// Launcher self-updates and client (game folder) updates.
// Uses $, invoke, state, setMsg, errText, refreshState from main.js.

const { listen } = window.__TAURI__.event;

let clientPlan = null;    // last check_client_update result
let updating = false;     // an update is running
let launcherUpdate = null;

const fmtBytes = (n) =>
  n >= 1e9 ? `${(n / 1e9).toFixed(2)} GB` : n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`;

// ---------- banner + progress ----------
function banner({ title, detail = "", button = null, onClick = null, progress = null }) {
  $("update-banner").hidden = false;
  $("update-title").textContent = title;
  $("update-detail").textContent = detail;
  const btn = $("update-btn");
  btn.hidden = !button;
  btn.disabled = false;
  btn.textContent = button || "";
  btn.onclick = onClick;
  $("update-progress").hidden = progress === null;
  if (progress !== null) $("update-bar").style.width = `${Math.min(100, Math.max(0, progress * 100)).toFixed(1)}%`;
}

function hideBanner() {
  $("update-banner").hidden = true;
}

listen("client-update-progress", ({ payload: p }) => {
  if (!updating) return;
  const what = (p.label || "Game files").toLowerCase();
  if (p.phase === "checking") {
    banner({ title: `Checking ${what}…`, detail: `${p.doneFiles} / ${p.totalFiles}`, progress: p.totalFiles ? p.doneFiles / p.totalFiles : 0 });
  } else {
    banner({
      title: `Updating ${what}…`,
      detail: `${fmtBytes(p.doneBytes)} / ${fmtBytes(p.totalBytes)} · file ${p.doneFiles + 1} of ${p.totalFiles}`,
      progress: p.totalBytes ? p.doneBytes / p.totalBytes : 0,
    });
  }
});

listen("launcher-update-progress", ({ payload: p }) => {
  banner({
    title: `Updating launcher to v${launcherUpdate?.version ?? ""}…`,
    detail: p.totalBytes ? `${fmtBytes(p.doneBytes)} / ${fmtBytes(p.totalBytes)}` : fmtBytes(p.doneBytes),
    progress: p.totalBytes ? p.doneBytes / p.totalBytes : 0,
  });
});

// ---------- launcher ----------
async function checkLauncherUpdate() {
  try {
    launcherUpdate = await invoke("check_launcher_update");
  } catch (err) {
    console.warn("launcher update check failed:", err);
    return;
  }
  if (!launcherUpdate || updating) return;
  banner({
    title: `Launcher update available: v${launcherUpdate.version}`,
    detail: launcherUpdate.notes || "",
    button: "Update now",
    onClick: installLauncherUpdate,
  });
}

async function installLauncherUpdate() {
  updating = true;
  banner({ title: "Downloading launcher update…", progress: 0 });
  try {
    await invoke("install_launcher_update"); // restarts the launcher when done
  } catch (err) {
    updating = false;
    banner({ title: "Launcher update failed", detail: errText(err), button: "Retry", onClick: installLauncherUpdate });
  }
}

// ---------- client ----------
// Pending work for the banner. Mods that were never installed are left out:
// their card on the Mods tab already says they download when Play is pressed.
function bannerPlan() {
  if (!clientPlan) return null;
  const mods = clientPlan.mods || [];
  const modFiles = mods.reduce((n, m) => n + m.files, 0);
  const modBytes = mods.reduce((n, m) => n + m.bytes, 0);
  return {
    gameFiles: clientPlan.files - modFiles,
    gameBytes: clientPlan.bytes - modBytes,
    modsPending: mods.filter((m) => m.files > 0 && m.installedVersion),
    deletes: clientPlan.deletes,
  };
}

function clientPending() {
  const b = bannerPlan();
  return !!b && (b.gameFiles > 0 || b.modsPending.length > 0 || b.deletes > 0);
}

function showClientBanner() {
  if (updating || launcherUpdate) return; // launcher update banner wins
  if (!clientPending()) return hideBanner();
  // Game files vs. each installed mod's update, shown separately.
  const { gameFiles, gameBytes, modsPending } = bannerPlan();
  const parts = [];
  if (gameFiles > 0) parts.push(`Game: ${gameFiles} file${gameFiles === 1 ? "" : "s"} (${fmtBytes(gameBytes)})`);
  for (const m of modsPending) parts.push(`${m.name}: ${fmtBytes(m.bytes)}`);
  if (!parts.length) parts.push("cleanup");
  const addonsOnly = gameFiles <= 0 && modsPending.length > 0;
  banner({
    title: addonsOnly ? "Mod updates available" : `Game update available: ${clientPlan.version}`,
    detail: [parts.join(" · "), addonsOnly ? "" : clientPlan.notes].filter(Boolean).join(" · "),
    button: "Update now",
    onClick: () => runClientUpdate(false),
  });
}

async function checkClientUpdate(repair = false) {
  if (!state.settings.gameDir) return null;
  clientPlan = await invoke("check_client_update", { repair });
  updateVersionsLine();
  return clientPlan;
}

// Returns true when the game folder is up to date afterwards.
async function runClientUpdate(repair = false, msgEl = null) {
  if (updating) return false;
  updating = true;
  banner({ title: repair ? "Checking every game file…" : "Checking game files…", progress: 0 });
  try {
    const plan = await invoke("update_client", { repair });
    updating = false;
    clientPlan = { ...plan, files: 0, bytes: 0, deletes: 0, mods: (plan.mods || []).map((m) => ({ ...m, files: 0, bytes: 0 })) };
    const did = plan.files ? `Installed ${plan.files} file${plan.files === 1 ? "" : "s"} (${fmtBytes(plan.bytes)}).` : "All game files are up to date.";
    banner({ title: `Game files: ${plan.version}`, detail: did });
    setTimeout(() => !updating && !launcherUpdate && hideBanner(), 6000);
    await refreshState();
    return true;
  } catch (err) {
    updating = false;
    banner({ title: "Game update failed", detail: errText(err), button: "Retry", onClick: () => runClientUpdate(repair, msgEl) });
    if (msgEl) setMsg(msgEl, errText(err), "err");
    return false;
  }
}

// Called by Play before launching: installs any pending client update.
// If the update server can't be reached, the game still starts.
async function ensureClientUpToDate(msgEl) {
  let plan;
  try {
    plan = await checkClientUpdate(false);
  } catch (err) {
    console.warn("client update check failed:", err);
    setMsg(msgEl, "Couldn't reach the update server; starting with your current files.", "info");
    return true;
  }
  if (!plan || !(plan.files || plan.deletes)) return true;
  setMsg(msgEl, "Updating game files before starting…", "info");
  return runClientUpdate(false, msgEl);
}

// ---------- settings section ----------
function updateVersionsLine() {
  const el = $("upd-versions");
  if (!el) return;
  const client = clientPlan?.installedVersion || "linked folder";
  el.textContent = `Launcher v${$("upd-versions").dataset.launcher} · Game files: ${client}`;
}

// Called by main.js after refreshState().
function updatesStateChanged() {
  const s = state.settings;
  // A chosen folder that isn't a client yet (e.g. empty): offer to install there.
  $("upd-install").hidden = !(s.gameDir && state.gameDirError);
  updateVersionsLine();
}

$("upd-check").addEventListener("click", async () => {
  const msg = $("settings-msg");
  setMsg(msg, "Checking for updates…", "info");
  const notes = [];
  await checkLauncherUpdate();
  if (launcherUpdate) notes.push(`launcher v${launcherUpdate.version}`);
  if (typeof checkServerUpdate === "function") {
    const su = await checkServerUpdate(true);
    if (su?.available) notes.push(`server ${su.latest.version}`);
  }
  let plan = null;
  try {
    plan = await checkClientUpdate(false);
    showClientBanner();
    if (clientPending()) notes.push("game files");
  } catch (err) {
    notes.push(`(game files: ${errText(err)})`);
  }
  setMsg(msg, notes.length ? `Updates: ${notes.join(", ")}. See the banner above or the Server tab.` : `Everything is up to date (game files ${plan?.version ?? "—"}).`, "ok");
});

$("upd-repair").addEventListener("click", () => runClientUpdate(true, $("settings-msg")));
$("upd-install").addEventListener("click", () => runClientUpdate(false, $("settings-msg")));

// ---------- startup ----------
// Only with "Check for updates" on (off by default): the launcher stays offline otherwise.
async function runUpdateChecks() {
  await checkLauncherUpdate();
  if (typeof checkServerUpdate === "function") await checkServerUpdate(false);
  try {
    await checkClientUpdate(false);
    showClientBanner();
  } catch (err) {
    console.warn("client update check failed:", err);
  }
}

(async () => {
  $("upd-versions").dataset.launcher = (document.querySelector(".version")?.textContent || "").replace(/^PSAXI-Offline v/, "");
  while (!state) await new Promise((r) => setTimeout(r, 50));
  updateVersionsLine();
  if (state.settings.checkUpdates) runUpdateChecks();
})();
