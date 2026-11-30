// Game settings tab: FFXI registry values written to [ffxi.registry] at launch.
// Uses $, invoke, state, setMsg, errText from main.js.
// Key reference: https://docs.ashitaxi.com/usage/configurations/ ([ffxi.registry])

let gameDefaults = null; // client's psaxi.ini values for managed keys
let gameControllers = []; // attached DirectInput game controllers: { guid, name }

// Used when psaxi.ini doesn't set a key.
const GAME_FALLBACK = {
  "0000": "6", "0001": "1920", "0002": "1080", "0003": "4096", "0004": "4096",
  "0007": "1", "0011": "2", "0017": "1", "0018": "2", "0019": "1", "0021": "1",
  "0022": "0", "0023": "0", "0029": "20", "0034": "1", "0035": "1", "0036": "2",
  "0037": "1920", "0038": "1080", "0040": "0", "0044": "1",
  padmode000: "-1", padsin000: "-1", padguid000: "-1",
};

// Value 2/3 are swapped in the client vs. their documented names; labels describe actual behavior.
const WINDOW_MODES = [["0", "Fullscreen"], ["1", "Windowed"], ["3", "Borderless fullscreen"], ["2", "Borderless window"]];
const BG_RES = [["1024", "1024 (low)"], ["2048", "2048"], ["4096", "4096 (recommended)"], ["8192", "8192 (high)"]];
const RES_PRESETS = ["1280x720", "1366x768", "1600x900", "1920x1080", "2560x1080", "2560x1440", "3440x1440", "3840x2160"];

const SELECTS = {
  "0000": ["Mip mapping", [["0", "Off"], ["1", "1 (lowest)"], ["2", "2"], ["3", "3"], ["4", "4"], ["5", "5"], ["6", "6 (best)"]]],
  "0011": ["Environment animation", [["0", "Off"], ["1", "Normal"], ["2", "Smooth"]]],
  "0018": ["Texture compression", [["0", "High"], ["1", "Low"], ["2", "Uncompressed (best)"]]],
  "0019": ["On-screen maps", [["0", "Compressed"], ["1", "Uncompressed (best)"]]],
  "0036": ["Font quality", [["0", "Compressed"], ["1", "Uncompressed"], ["2", "High quality (best)"]]],
  "0029": ["Max sounds", ["12", "13", "14", "15", "16", "17", "18", "19", "20"].map((n) => [n, n === "20" ? "20 (most)" : n])],
};

const TOGGLES = {
  "0017": "Bump mapping",
  "0040": "Graphics stabilization",
  "0044": "Keep window aspect ratio",
  "0021": "Hardware mouse cursor",
  "0007": "Sound enabled",
  "0035": "Play sound in the background",
  "0022": "Play opening movie",
  "0023": "Simplified character creation visuals",
};

const PAD_FLAGS = ["Enable gamepad", "Force feedback (rumble)", "Sliders", "Hat switches (D-pad)", "Work when game is in background", "XInput mode (Xbox-style controllers)"];
// Same as FFXiPadConfig's XInput defaults (sliders/hat switches off).
const PAD_FLAGS_DEFAULT = "1,1,0,0,0,1";

const PAD_ACTIONS = [
  "Toggle auto-run", "CTRL macro bar", "First/third person view", "ALT macro bar", "/heal, lock target",
  "Cancel", "Main menu", "Select / confirm", "Select active window", "Show/hide menus",
  "Menu navigation (hold)", "Camera with move stick (hold)", "Logout window",
  "Move up", "Move down", "Move left", "Move right",
  "Camera up", "Camera down", "Camera left", "Camera right",
  "Menu up / target", "Menu down / target", "Menu left / target", "Menu right / target",
  "Screenshot", "Toggle movement/menu/camera controls",
];

const XINPUT_BUTTONS = [
  ["-1", "None"], ["0", "B"], ["1", "X"], ["2", "Y"], ["3", "A"],
  ["4", "D-pad right"], ["5", "D-pad left"], ["6", "D-pad up"], ["7", "D-pad down"],
  ["8", "LB"], ["9", "LT"], ["10", "L-stick press"], ["11", "RB"], ["12", "RT"], ["13", "R-stick press"],
  ["14", "Start"], ["15", "Back"],
  ["32", "Left stick ←→"], ["-32", "Left stick ←→ (reversed)"], ["33", "Left stick ↑↓"], ["-33", "Left stick ↑↓ (reversed)"],
  ["35", "Right stick ←→"], ["-35", "Right stick ←→ (reversed)"], ["36", "Right stick ↑↓"], ["-36", "Right stick ↑↓ (reversed)"],
];

const DINPUT_BUTTONS = [
  ["-1", "None"], ["0", "Square / 1"], ["1", "Cross / 2"], ["2", "Circle / 3"], ["3", "Triangle / 4"],
  ["4", "L1"], ["5", "R1"], ["6", "L2"], ["7", "R2"], ["8", "Select / Share"], ["9", "Start / Options"],
  ["10", "L3"], ["11", "R3"], ["12", "PS button"], ["13", "Touchpad"], ["14", "Mute"],
  ["32", "Left stick ←→"], ["-32", "Left stick ←→ (reversed)"], ["33", "Left stick ↑↓"], ["-33", "Left stick ↑↓ (reversed)"],
  ["34", "Right stick ←→"], ["-34", "Right stick ←→ (reversed)"], ["37", "Right stick ↑↓"], ["-37", "Right stick ↑↓ (reversed)"],
  ["40", "D-pad ←→"], ["-40", "D-pad ←→ (reversed)"], ["41", "D-pad ↑↓"], ["-41", "D-pad ↑↓ (reversed)"],
];

// Common XInput layout: LT/RT macro bars, A confirm, B cancel, X menu, Y active window, D-pad menus.
// 32 slots like FFXiPadConfig writes (27 actions + 5 unused).
const XINPUT_LAYOUT = "8,9,13,12,10,0,1,3,2,15,-1,-1,14,-33,-33,32,32,-36,-36,35,35,6,7,5,4,11,-1,-1,-1,-1,-1,-1";

// ---------- values ----------
function gameOverrides() {
  return state.settings.gameRegistry || {};
}

function gv(key) {
  return gameOverrides()[key] ?? gameDefaults?.[key] ?? GAME_FALLBACK[key];
}

async function setGame(values, okText = "Saved.") {
  const msg = $("settings-msg");
  const gameRegistry = { ...gameOverrides(), ...values };
  // Any gamepad change also saves the gamepad options, so the game never
  // launches with a controller set but the gamepad itself left off.
  const touchesPad = ["padsin000", "padguid000"].some((k) => k in values);
  if (touchesPad && (gameRegistry.padmode000 ?? gv("padmode000")) === "-1") {
    gameRegistry.padmode000 = PAD_FLAGS_DEFAULT;
  }
  try {
    await invoke("save_settings", { newSettings: { ...state.settings, gameRegistry } });
    state.settings.gameRegistry = gameRegistry;
    setMsg(msg, okText, "ok");
  } catch (err) {
    setMsg(msg, errText(err), "err");
  }
}

// ---------- rendering ----------
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function optionsHtml(options, value) {
  const known = options.some(([v]) => v === value);
  const extra = known ? [] : [[value, value === "-1" ? "Game default" : value]];
  return [...extra, ...options].map(([v, l]) => `<option value="${esc(v)}"${v === value ? " selected" : ""}>${esc(l)}</option>`).join("");
}

function selectField(key, cls = "") {
  const [label, options] = SELECTS[key];
  return `<label class="${cls}">${esc(label)}<select data-key="${key}">${optionsHtml(options, gv(key))}</select></label>`;
}

function toggleField(key) {
  return `<label class="check"><input type="checkbox" data-toggle="${key}"${gv(key) === "1" ? " checked" : ""} /> ${esc(TOGGLES[key])}</label>`;
}

function nativeRes() {
  return `${Math.round(screen.width * devicePixelRatio)}x${Math.round(screen.height * devicePixelRatio)}`;
}

// FFXI's 3D view supports up to 16:9. Full-screen modes stretch the picture to
// the screen, so a resolution that doesn't match the screen, or a screen wider
// than 16:9 (21:9 / 32:9 ultrawides), distorts characters.
function aspectHtml() {
  const [sw, sh] = nativeRes().split("x").map(Number);
  const w = Number(gv("0001")), h = Number(gv("0002"));
  const mode = gv("0034");
  const fullscreen = mode === "0" || mode === "3";
  const wide = sw / sh > 16 / 9 + 0.05;
  const fitW = Math.round((sh * 16) / 9);
  const notes = [];
  if (fullscreen && (w !== sw || h !== sh)) {
    notes.push(`Full-screen modes stretch ${w} × ${h} to your ${sw} × ${sh} screen, which distorts the picture. Use your screen's resolution or a windowed mode.`);
  }
  if (wide) {
    notes.push(`Your screen is wider than 16:9, the widest FFXI draws without stretching. For correct proportions use a ${fitW} × ${sh} borderless window; the launcher centers it.`);
  } else if (mode === "1" || mode === "2") {
    notes.push("Windowed modes are centered on your screen.");
  }
  if (!notes.length) return "";
  const button = wide && !(mode === "2" && w === fitW && h === sh)
    ? `<button type="button" class="secondary small" id="g-aspect-fix">Use ${fitW} × ${sh} (16:9), centered</button>` : "";
  return `<div class="full aspect-note"><p class="hint ${fullscreen && (w !== sw || h !== sh) ? "warn" : ""}" style="margin:0">${esc(notes.join(" "))}</p>${button}</div>`;
}

function resolutionHtml() {
  const cur = `${gv("0001")}x${gv("0002")}`;
  const native = nativeRes();
  const presets = [...new Set([...RES_PRESETS, native])].sort((a, b) => {
    const [aw, ah] = a.split("x").map(Number);
    const [bw, bh] = b.split("x").map(Number);
    return aw - bw || ah - bh;
  });
  const isPreset = presets.includes(cur);
  const opts = presets.map((r) => [r, r.replace("x", " × ") + (r === native ? " (your screen)" : "")]);
  opts.push(["custom", "Custom…"]);
  const uiMatch = gv("0037") === gv("0001") && gv("0038") === gv("0002");
  return `
    <label class="full">Resolution
      <select id="g-res">${optionsHtml(opts, isPreset ? cur : "custom")}</select>
    </label>
    <div class="res-row full" id="g-res-custom"${isPreset ? " hidden" : ""}>
      <input type="number" id="g-res-w" min="320" max="7680" value="${esc(gv("0001"))}" />
      <span>×</span>
      <input type="number" id="g-res-h" min="240" max="4320" value="${esc(gv("0002"))}" />
    </div>
    <label class="check full"><input type="checkbox" id="g-ui-match"${uiMatch ? " checked" : ""} /> Menu (UI) resolution matches window</label>
    <div class="full" id="g-ui-custom"${uiMatch ? " hidden" : ""}>
      <p class="hint" style="margin:0 0 6px">Menu resolution: lower values make menus and text bigger.</p>
      <div class="res-row">
        <input type="number" id="g-ui-w" min="320" max="7680" value="${esc(gv("0037"))}" />
        <span>×</span>
        <input type="number" id="g-ui-h" min="240" max="4320" value="${esc(gv("0038"))}" />
      </div>
    </div>`;
}

// Linux (Steam Deck): no Windows mixer, DirectInput list or FFXiPadConfig.
const onLinux = () => state?.platform === "linux";

function controllerOptions() {
  const cur = gv("padguid000");
  const opts = [["-1", "Automatic (first controller found)"], ...gameControllers.map((c) => [c.guid, c.name])];
  if (cur !== "-1" && !gameControllers.some((c) => c.guid.toUpperCase() === cur.toUpperCase())) {
    opts.push([cur, "Saved controller (not connected)"]);
  }
  const selected = opts.find(([v]) => v.toUpperCase() === cur.toUpperCase())?.[0] ?? "-1";
  return optionsHtml(opts, selected);
}

function controllerHint() {
  const n = gameControllers.length;
  if (n === 0) return "No controllers detected. Connect one and press Refresh.";
  return `${n} controller${n === 1 ? "" : "s"} detected. Pick one if the game grabs the wrong device (e.g. a flight stick or racing wheel). Xbox-style controllers: keep XInput mode on. Other controllers (DualShock, sticks, wheels): turn XInput mode off.`;
}

function padHtml() {
  const flagsRaw = gv("padmode000");
  // Linux: the launcher turns the gamepad on (XInput, background) until it's set here.
  const flags = (flagsRaw === "-1" ? (onLinux() ? "1,1,0,0,1,1" : PAD_FLAGS_DEFAULT) : flagsRaw).split(",");
  const xinput = flags[5] === "1";
  const map = gv("padsin000");
  const custom = map !== "-1";
  const buttons = xinput ? XINPUT_BUTTONS : DINPUT_BUTTONS;
  const slots = custom ? map.split(",") : [];

  const flagHtml = PAD_FLAGS.map((label, i) =>
    `<label class="check"><input type="checkbox" data-padflag="${i}"${flags[i] === "1" ? " checked" : ""} /> ${esc(label)}</label>`,
  ).join("");

  const grid = custom
    ? `<div class="pad-grid">${PAD_ACTIONS.map((a, i) => `<span>${esc(a)}</span><select data-padslot="${i}">${optionsHtml(buttons, (slots[i] ?? "-1").trim())}</select>`).join("")}</div>`
    : `<p class="hint" style="margin:0">Using the game's default button mapping.</p>`;

  const device = onLinux()
    ? `<p class="hint" style="margin:0 0 14px">Steam Input passes the Steam Deck controls (or a connected controller) to the game as an Xbox controller. Keep XInput mode on and gamepad enabled.</p>`
    : `
    <label class="full">Controller
      <div class="input-row">
        <select id="g-pad-device">${controllerOptions()}</select>
        <button type="button" class="secondary" id="g-pad-refresh" title="Re-scan connected controllers">Refresh</button>
      </div>
    </label>
    <p class="hint" style="margin:6px 0 14px">${controllerHint()}</p>`;
  return `
    ${device}
    <div class="grid2">${flagHtml}</div>
    ${flagsRaw === "-1" ? `<p class="hint" style="margin:10px 0 0">${onLinux() ? "Steam Deck defaults: gamepad on in XInput mode. Change any option to use your own." : "Showing typical values; the game's own gamepad defaults are used until you change one."}</p>` : ""}
    <details class="pad-map"${custom ? " open" : ""}>
      <summary>Button mapping</summary>
      <div class="pad-tools">
        <button type="button" class="secondary small" id="g-pad-layout"${xinput ? "" : " disabled"}>Load standard XInput layout</button>
        <button type="button" class="secondary small" id="g-pad-default"${custom ? "" : " disabled"}>Use game default</button>
        ${onLinux() ? "" : `<button type="button" class="secondary small" id="g-pad-tool" title="Opens Square Enix's FFXiPadConfig, then copies what you set there into the launcher">Use FFXI gamepad tool…</button>`}
        ${xinput ? "" : `<span class="hint" style="margin:0">Standard layout is for XInput mode.</span>`}
      </div>
      ${grid}
    </details>`;
}

// Overall game volume through the Windows mixer (music vs. effects balance stays
// in the in-game Config menu). null = not managed by the launcher.
function volumeLabel(v) {
  return v == null ? "Game volume (Windows mixer)" : `Game volume: ${v}%`;
}

function volumeHtml() {
  if (onLinux()) return "";
  const v = state.settings.gameVolume;
  return `<label class="full">
      <span id="g-volume-label">${volumeLabel(v)}</span>
      <input type="range" id="g-volume" min="0" max="100" step="1" value="${v ?? 100}" />
      <small>Sets the game's volume in Windows' volume mixer, applied when the game starts and right away while it runs. Balance music and sound effects in the in-game Config menu.</small>
    </label>`;
}

function renderGame() {
  const form = $("game-form");
  if (!gameDefaults) return;
  form.innerHTML = `
    <div class="group"><h3>Display</h3>
      <div class="grid2">
        <label class="full">Window mode
          <select data-key="0034">${optionsHtml(WINDOW_MODES, gv("0034"))}</select>
        </label>
        ${resolutionHtml()}
        ${aspectHtml()}
        <label>Background resolution
          <select id="g-bg">${optionsHtml(BG_RES, gv("0003"))}</select>
        </label>
        <div></div>
        ${toggleField("0044")}
        ${toggleField("0021")}
      </div>
    </div>
    <div class="group"><h3>Graphics</h3>
      <div class="grid2">
        ${selectField("0000")}
        ${selectField("0011")}
        ${selectField("0018")}
        ${selectField("0019")}
        ${selectField("0036")}
        <div></div>
        ${toggleField("0017")}
        ${toggleField("0040")}
      </div>
    </div>
    <div class="group"><h3>Sound</h3>
      <div class="grid2">
        ${volumeHtml()}
        ${toggleField("0007")}
        ${toggleField("0035")}
        ${selectField("0029")}
      </div>
    </div>
    <div class="group"><h3>Gamepad</h3>${padHtml()}</div>
    <div class="group"><h3>Other</h3>
      <div class="grid2">
        ${toggleField("0022")}
        ${toggleField("0023")}
      </div>
    </div>`;
  bindGame();
}

// ---------- events ----------
function bindGame() {
  const form = $("game-form");

  form.querySelectorAll("select[data-key]").forEach((el) =>
    el.addEventListener("change", () => setGame({ [el.dataset.key]: el.value })),
  );
  form.querySelectorAll("input[data-toggle]").forEach((el) =>
    el.addEventListener("change", () => setGame({ [el.dataset.toggle]: el.checked ? "1" : "0" })),
  );

  const applyRes = async (w, h) => {
    const values = { "0001": String(w), "0002": String(h) };
    if ($("g-ui-match").checked) Object.assign(values, { "0037": String(w), "0038": String(h) });
    await setGame(values, `Resolution set to ${w} × ${h}.`);
  };
  const validRes = (w, h) => Number.isInteger(w) && Number.isInteger(h) && w >= 320 && w <= 7680 && h >= 240 && h <= 4320;

  $("g-res").addEventListener("change", (e) => {
    const custom = e.target.value === "custom";
    $("g-res-custom").hidden = !custom;
    if (!custom) {
      const [w, h] = e.target.value.split("x").map(Number);
      $("g-res-w").value = w;
      $("g-res-h").value = h;
      applyRes(w, h);
    }
  });
  const customRes = () => {
    const w = Number($("g-res-w").value);
    const h = Number($("g-res-h").value);
    if (validRes(w, h)) applyRes(w, h);
    else setMsg($("settings-msg"), "Resolution must be between 320 × 240 and 7680 × 4320.", "err");
  };
  $("g-res-w").addEventListener("change", customRes);
  $("g-res-h").addEventListener("change", customRes);

  $("g-ui-match").addEventListener("change", (e) => {
    $("g-ui-custom").hidden = e.target.checked;
    if (e.target.checked) setGame({ "0037": gv("0001"), "0038": gv("0002") }, "Menu resolution matches window.");
  });
  const customUi = () => {
    const w = Number($("g-ui-w").value);
    const h = Number($("g-ui-h").value);
    if (validRes(w, h)) setGame({ "0037": String(w), "0038": String(h) }, `Menu resolution set to ${w} × ${h}.`);
    else setMsg($("settings-msg"), "Menu resolution must be between 320 × 240 and 7680 × 4320.", "err");
  };
  $("g-ui-w").addEventListener("change", customUi);
  $("g-ui-h").addEventListener("change", customUi);

  $("g-bg").addEventListener("change", (e) => setGame({ "0003": e.target.value, "0004": e.target.value }));

  $("g-volume")?.addEventListener("input", (e) => { $("g-volume-label").textContent = volumeLabel(Number(e.target.value)); });
  $("g-volume")?.addEventListener("change", async (e) => {
    const percent = Number(e.target.value);
    try {
      const applied = await invoke("set_game_volume", { percent });
      state.settings.gameVolume = percent;
      setMsg($("settings-msg"), applied ? `Game volume set to ${percent}%.` : `Game volume ${percent}%. Applies when the game starts.`, "ok");
    } catch (err) {
      setMsg($("settings-msg"), errText(err), "err");
    }
  });

  // Re-render so the aspect hints follow window mode / resolution changes.
  form.querySelectorAll('select[data-key="0034"], #g-res, #g-res-w, #g-res-h').forEach((el) =>
    el.addEventListener("change", () => setTimeout(renderGame, 0)),
  );
  $("g-aspect-fix")?.addEventListener("click", async () => {
    const sh = Number(nativeRes().split("x")[1]);
    const w = String(Math.round((sh * 16) / 9)), h = String(sh);
    await setGame({ "0034": "2", "0001": w, "0002": h, "0037": w, "0038": h }, `Borderless window ${w} × ${h} (16:9), centered on your screen.`);
    renderGame();
  });

  // Gamepad options are written as a full 6-flag list.
  form.querySelectorAll("input[data-padflag]").forEach((el) =>
    el.addEventListener("change", async () => {
      const flags = [...form.querySelectorAll("input[data-padflag]")].map((c) => (c.checked ? "1" : "0"));
      const xinputChanged = Number(el.dataset.padflag) === 5;
      await setGame({ padmode000: flags.join(",") });
      // Button ids mean different things in XInput and DirectInput modes.
      if (xinputChanged) renderGame();
    }),
  );
  form.querySelectorAll("select[data-padslot]").forEach((el) =>
    el.addEventListener("change", () => {
      const slots = [...form.querySelectorAll("select[data-padslot]")].map((s) => s.value);
      while (slots.length < 32) slots.push("-1"); // the game reads 32 slots
      setGame({ padsin000: slots.join(",") });
    }),
  );
  $("g-pad-device")?.addEventListener("change", (e) => {
    const name = e.target.selectedOptions[0].textContent;
    setGame({ padguid000: e.target.value }, e.target.value === "-1" ? "Controller: automatic." : `Controller: ${name}.`);
  });
  $("g-pad-refresh")?.addEventListener("click", async () => {
    await loadControllers();
    renderGame();
    setMsg($("settings-msg"), controllerHint(), "info");
  });
  $("g-pad-layout").addEventListener("click", async () => {
    await setGame({ padsin000: XINPUT_LAYOUT }, "Loaded the standard XInput layout.");
    renderGame();
    form.querySelector(".pad-map").open = true;
  });
  $("g-pad-tool")?.addEventListener("click", async (e) => {
    const btn = e.target;
    btn.disabled = true;
    setMsg($("settings-msg"), "Waiting for the FFXI gamepad tool to close…", "info");
    try {
      const found = await invoke("import_ffxi_pad_settings", { run: true });
      state.settings.gameRegistry = { ...gameOverrides(), ...found };
      renderGame();
      form.querySelector(".pad-map").open = true;
      setMsg($("settings-msg"), "Imported your controller setup from the FFXI gamepad tool.", "ok");
    } catch (err) {
      setMsg($("settings-msg"), errText(err), "err");
      btn.disabled = false;
    }
  });
  $("g-pad-default").addEventListener("click", async () => {
    await setGame({ padsin000: "-1" }, "Using the game's default button mapping.");
    renderGame();
  });
}

async function loadControllers() {
  if (onLinux()) return (gameControllers = []);
  try {
    gameControllers = await invoke("list_controllers");
  } catch (err) {
    gameControllers = [];
    setMsg($("settings-msg"), errText(err), "err");
  }
}

async function loadGameTab() {
  const msg = $("settings-msg");
  try {
    [gameDefaults] = await Promise.all([invoke("get_game_defaults"), loadControllers()]);
    renderGame();
  } catch (err) {
    // Usually no game folder linked yet; the Launcher section above says so.
    gameDefaults = null;
    $("game-form").innerHTML = `<p class="hint" style="margin:16px 0 0">Game settings appear here once a valid game folder is linked.</p>`;
  }
}


$("game-reset").addEventListener("click", async () => {
  try {
    await invoke("save_settings", { newSettings: { ...state.settings, gameRegistry: {} } });
    state.settings.gameRegistry = {};
    setMsg($("settings-msg"), "Game settings reset to the client defaults.", "ok");
    renderGame();
  } catch (err) {
    setMsg($("settings-msg"), errText(err), "err");
  }
});
