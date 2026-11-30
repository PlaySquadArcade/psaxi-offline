const { invoke } = window.__TAURI__.core;

const $ = (id) => document.getElementById(id);
let state = null; // LauncherState from Rust

// ---------- helpers ----------
function setMsg(el, text, kind = "info") {
  el.textContent = text || "";
  el.className = `msg ${kind}`;
}

async function busy(button, label, fn) {
  const original = button.textContent;
  button.disabled = true;
  button.textContent = label;
  try {
    return await fn();
  } finally {
    button.disabled = false;
    button.textContent = original;
  }
}

function errText(e) {
  return typeof e === "string" ? e : e?.message || String(e);
}

function showTab(name) {
  document.querySelectorAll(".tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === name));
  document.querySelectorAll(".view").forEach((v) => v.classList.toggle("active", v.id === `view-${name}`));
  // Game settings (game.js) depend on the linked folder, so reload them on open.
  if (name === "settings" && typeof loadGameTab === "function") loadGameTab();
}

// ---------- state ----------
async function refreshState() {
  state = await invoke("get_state");
  const s = state.settings;

  $("dir-banner").hidden = !state.gameDirError;
  $("dir-banner-text").textContent = state.gameDirError || "";

  $("set-dir").value = s.gameDir || "";
  $("set-client-source").value = s.clientSource;
  $("set-client-key").value = s.clientPubkey || "";
  $("set-release-source").value = s.releaseSource;
  $("set-check-updates").checked = !!s.checkUpdates;
  $("set-legacy-login").checked = !!s.legacyLogin;
  showBootProfiles();
  $("set-close").checked = s.closeOnLaunch || !!state.gamescope;
  // Steam Deck Game Mode can only show the game once the launcher has closed.
  $("set-close").disabled = !!state.gamescope;
  $("set-close").closest("label").title = state.gamescope ? "Always on in Steam Deck Game Mode: the game only shows once the launcher has closed." : "";
  $("set-multi").checked = !!s.allowMultipleClients;
  $("set-multi-hint").hidden = !s.allowMultipleClients;
  showRunners();
  showFps(s.fpsLimit);
  showDirState(s.gameDir ? state.gameDirError : null, !!s.gameDir);

  if (!$("play-user").value) $("play-user").value = s.username || "";
  if (!$("play-user2").value) $("play-user2").value = s.username2 || "";
  $("play-remember-pass").checked = s.rememberPassword;
  $("play-dual").checked = !!s.dualBox;
  $("dual-box").hidden = !s.dualBox;
  updateSavedPasswordHint();
  if (typeof offlineStateChanged === "function") offlineStateChanged();
  if (typeof updatesStateChanged === "function") updatesStateChanged();
  if (typeof renderMods === "function") renderMods();
}

// Linux (Steam Deck): which Proton build (or Wine) runs the game.
function showRunners() {
  const linux = state.platform === "linux";
  $("set-runner-row").hidden = !linux;
  if (!linux) return;
  $("set-dir").placeholder = "e.g. /home/deck/Games/PSAXI";
  const runners = state.runners || [];
  const saved = state.settings.linuxRunner || "";
  const opts = [["", runners.length ? `Automatic (${runners[0].name})` : "Automatic (none found)"], ...runners.map((r) => [r.path, r.name])];
  if (saved && !runners.some((r) => r.path === saved)) opts.push([saved, `${saved} (not found)`]);
  const sel = $("set-runner");
  sel.innerHTML = "";
  for (const [value, label] of opts) {
    const o = document.createElement("option");
    o.value = value;
    o.textContent = label;
    sel.appendChild(o);
  }
  sel.value = saved;
  const hint = $("set-runner-hint");
  if (runners.length) {
    hint.textContent = "Proton runs the Windows game on Linux. Automatic picks Proton Experimental or the newest Proton installed.";
    hint.className = "hint";
  } else {
    hint.textContent = "No Proton found. In Steam (Desktop Mode), search your Library for \"Proton Experimental\", install it, then reopen the launcher.";
    hint.className = "hint err";
  }
}

function updateSavedPasswordHint() {
  const saved =
    state?.hasSavedPassword &&
    $("play-user").value.trim().toLowerCase() === (state.settings.username || "").toLowerCase();
  $("play-pass").placeholder = saved ? "Saved password (leave blank)" : "";
}

// Boot configs found in the client folder (other client flavors ship their own).
function showBootProfiles() {
  const sel = $("set-boot");
  const saved = state.settings.bootProfile || "";
  const profiles = state.bootProfiles || [];
  const opts = [["", profiles.includes("psaxi.ini") ? "Automatic (psaxi.ini)" : "Automatic (built-in)"], ["builtin", "Built-in PSAXI-Offline config"], ...profiles.map((p) => [p, `config/boot/${p}`])];
  sel.innerHTML = "";
  for (const [value, label] of opts) {
    const o = document.createElement("option");
    o.value = value;
    o.textContent = label;
    sel.appendChild(o);
  }
  sel.value = opts.some(([v]) => v === saved) ? saved : "";
}

const PRESET_FPS = ["30", "60", "0"];

// Selected frame rate as a number (0 = uncapped), or null if the custom value is invalid.
function selectedFps() {
  const v = $("set-fps").value;
  if (v !== "custom") return Number(v);
  const n = Number($("set-fps-custom").value);
  return Number.isInteger(n) && n >= state.fpsMin && n <= state.fpsMax ? n : null;
}

function showFps(fps) {
  const preset = PRESET_FPS.includes(String(fps));
  $("set-fps").value = preset ? String(fps) : "custom";
  $("set-fps-custom").min = state.fpsMin;
  $("set-fps-custom").max = state.fpsMax;
  if (!preset) $("set-fps-custom").value = fps;
  updateFpsHint();
}

function updateFpsHint() {
  const el = $("set-fps-hint");
  const custom = $("set-fps").value === "custom";
  $("set-fps-custom-row").hidden = !custom;
  const fps = selectedFps();
  let text;
  let warn = false;
  if (fps === null) {
    text = `Enter a whole number from ${state.fpsMin} to ${state.fpsMax}.`;
    warn = true;
  } else if (fps === 30) {
    text = "The game's original frame rate.";
  } else if (fps === 0) {
    text = "No limit. Can cause visual glitches and high GPU use; use 60 FPS if you see problems.";
    warn = true;
  } else if (60 % fps === 0) {
    text = `${fps === 60 ? "Smoother. " : ""}Uses the game's own limiter. Some cutscenes and animations may play slightly differently.`;
  } else {
    text = `Uses the launcher's frame limiter (in game: /fpscap <n>).${fps > 60 ? " Above 60 FPS some animations and effects may misbehave; use 60 FPS if you see problems." : ""}`;
    warn = fps > 60;
  }
  el.textContent = fps === null ? text : `${text} Applies the next time you press Play.`;
  el.className = warn ? "hint warn" : "hint";
}

function showDirState(error, hasDir) {
  const el = $("set-dir-state");
  if (!hasDir) {
    el.textContent = "Select the client folder that contains Ashita-cli.exe (and the SquareEnix folder), or choose an empty folder and download the game into it.";
    el.className = "hint";
  } else if (error) {
    el.textContent = error;
    el.className = "hint err";
  } else {
    el.textContent = "Game folder looks good.";
    el.className = "hint ok";
  }
}

// ---------- events ----------
document.querySelectorAll(".tab").forEach((t) => t.addEventListener("click", () => showTab(t.dataset.tab)));
document.querySelectorAll("[data-goto]").forEach((b) => b.addEventListener("click", () => showTab(b.dataset.goto)));
$("status").addEventListener("click", () => showTab("server"));
$("play-user").addEventListener("input", updateSavedPasswordHint);

$("form-create").addEventListener("submit", async (e) => {
  e.preventDefault();
  const msg = $("create-msg");
  const user = $("create-user").value.trim();
  const pass = $("create-pass").value;
  if (!/^[A-Za-z0-9]{3,15}$/.test(user)) return setMsg(msg, "Username must be 3–15 letters or numbers.", "err");
  if (pass.length < 6 || pass.length > 32) return setMsg(msg, "Password must be 6–32 characters.", "err");

  await busy(e.submitter, "Creating…", async () => {
    try {
      const ok = await invoke("create_account", { server: state.loginAddress, username: user, password: pass });
      setMsg(msg, ok, "ok");
      $("form-create").reset();
      if (typeof refreshAccounts === "function") refreshAccounts();
    } catch (err) {
      setMsg(msg, errText(err), "err");
    }
  });
});

$("form-password").addEventListener("submit", async (e) => {
  e.preventDefault();
  const msg = $("pw-msg");
  const np = $("pw-new").value;
  if (np !== $("pw-new2").value) return setMsg(msg, "New passwords do not match.", "err");
  if (np.length < 6 || np.length > 32) return setMsg(msg, "New password must be 6–32 characters.", "err");

  await busy(e.submitter, "Changing…", async () => {
    try {
      const ok = await invoke("change_password", {
        server: state.loginAddress,
        username: $("pw-user").value,
        password: $("pw-old").value,
        newPassword: np,
        otp: $("pw-otp").value,
      });
      setMsg(msg, ok, "ok");
      $("form-password").reset();
    } catch (err) {
      setMsg(msg, errText(err), "err");
    }
  });
});

$("set-browse").addEventListener("click", async () => {
  const dir = await invoke("pick_game_dir");
  if (!dir) return;
  $("set-dir").value = dir;
  await saveGameDir(dir);
});

// Saves only the given fields on top of the saved settings, so unsaved edits
// in other fields (e.g. a half-typed server address) are not committed.
async function savePartial(partial, okText) {
  const msg = $("settings-msg");
  try {
    await invoke("save_settings", { newSettings: { ...state.settings, ...partial } });
    state.settings = { ...state.settings, ...partial };
    setMsg(msg, okText, "ok");
  } catch (err) {
    setMsg(msg, errText(err), "err");
  }
}

async function saveFps() {
  updateFpsHint();
  const fps = selectedFps();
  if (fps === null) return;
  const label = fps === 0 ? "uncapped" : `${fps} FPS`;
  await savePartial({ fpsLimit: fps }, `Frame rate set to ${label}.`);
}

$("set-fps").addEventListener("change", () => {
  if ($("set-fps").value === "custom") {
    if (!$("set-fps-custom").value) $("set-fps-custom").value = 120;
    $("set-fps-custom").focus();
  }
  saveFps();
});
$("set-fps-custom").addEventListener("input", updateFpsHint);
$("set-fps-custom").addEventListener("change", saveFps);

$("set-close").addEventListener("change", () =>
  savePartial({ closeOnLaunch: $("set-close").checked }, "Saved."),
);

$("set-runner").addEventListener("change", () =>
  savePartial({ linuxRunner: $("set-runner").value || null }, "Saved."),
);

$("set-multi").addEventListener("change", async () => {
  const on = $("set-multi").checked;
  await savePartial({ allowMultipleClients: on }, on ? "More than one game window allowed." : "One game window at a time.");
  $("set-multi-hint").hidden = !on;
});

async function saveGameDir(dir) {
  await savePartial({ gameDir: dir || null }, dir ? "Game folder saved." : "Game folder cleared.");
  await refreshState();
  if (typeof loadGameTab === "function") loadGameTab();
}

$("set-dir").addEventListener("change", async () => {
  await saveGameDir($("set-dir").value.trim());
});

async function saveSource(field, input, value, label) {
  input.value = value;
  await savePartial({ [field]: value }, `${label} set to ${value}.`);
}

$("set-client-source").addEventListener("change", () =>
  saveSource("clientSource", $("set-client-source"), $("set-client-source").value.trim() || state.defaultClientSource, "Client download address"),
);
$("set-client-source-reset").addEventListener("click", () => saveSource("clientSource", $("set-client-source"), state.defaultClientSource, "Client download address"));
$("set-release-source").addEventListener("change", () =>
  saveSource("releaseSource", $("set-release-source"), $("set-release-source").value.trim() || state.defaultReleaseSource, "Release address"),
);
$("set-release-source-reset").addEventListener("click", () => saveSource("releaseSource", $("set-release-source"), state.defaultReleaseSource, "Release address"));
$("set-client-key").addEventListener("change", () =>
  savePartial({ clientPubkey: $("set-client-key").value.trim() || null }, $("set-client-key").value.trim() ? "Client source key saved." : "Using the PSA XI client key."),
);
$("set-boot").addEventListener("change", async () => {
  await savePartial({ bootProfile: $("set-boot").value || null }, "Boot config saved.");
  if (typeof loadGameTab === "function") loadGameTab();
});
$("set-legacy-login").addEventListener("change", () => savePartial({ legacyLogin: $("set-legacy-login").checked }, "Saved."));
$("set-check-updates").addEventListener("change", async () => {
  const on = $("set-check-updates").checked;
  await savePartial({ checkUpdates: on }, on ? "The launcher checks for updates when it starts and before Play." : "Update checks are off: the launcher stays offline unless you ask.");
  if (on && typeof runUpdateChecks === "function") runUpdateChecks();
});

// ---------- boot ----------
(async () => {
  try {
    const v = await window.__TAURI__.app.getVersion();
    document.querySelector(".version").textContent = `PSAXI-Offline v${v}`;
  } catch {}
  await refreshState();
  if (state.gameDirError && !state.settings.gameDir) showTab("settings");
})();
