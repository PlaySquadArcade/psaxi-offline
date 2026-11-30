// Server settings tab: the PSA XI modifications as friendly controls, the PSA XI
// modules, and every LandSandBoat setting (from the bundle's schema/settings.json).
//
// Values: player override (settings.serverEnv) > PSA XI preset > LandSandBoat default.
// An override of "" means "LandSandBoat's default" (drops a preset value).
// Uses $, invoke, state, setMsg, errText, busy, savePartial (main.js), esc/restartServer (server.js).

let schema = null; // server_schema result
let lsbDefaults = {}; // env -> default (string)
let lsbMeta = {}; // env -> setting entry

const CURATED = [
  {
    title: "Experience",
    items: [
      { env: "XI_MAP_EXP_RATE", label: "EXP from defeating monsters", unit: "×", step: 0.1 },
      { env: "XI_MAIN_EXP_RATE", label: "EXP from quests and missions", unit: "×", step: 0.1 },
      { env: "XI_MAIN_BOOK_EXP_RATE", label: "Fields/Grounds of Valor page EXP", unit: "×", step: 0.1 },
      { env: "XI_MAIN_ROE_EXP_RATE", label: "Records of Eminence EXP", unit: "×", step: 0.1 },
      { env: "XI_MAP_EXP_LOSS_RATE", label: "EXP lost when knocked out (0 = none)", unit: "×", step: 0.1 },
      { env: "XI_MAP_MAX_MERIT_POINTS", label: "Merit points a character can hold (retail 30)" },
    ],
  },
  {
    title: "Skills and crafting",
    items: [
      { env: "XI_MAP_SKILLUP_AMOUNT_MULTIPLIER", label: "Combat and magic skill-up amount", unit: "×" },
      { env: "XI_MAP_CRAFT_CHANCE_MULTIPLIER", label: "Crafting skill-up chance", unit: "×", step: 0.1 },
      { env: "XI_MAP_CRAFT_HQ_CHANCE_MULTIPLIER", label: "Crafting high-quality chance", unit: "×", step: 0.1 },
      { env: "XI_MAP_CRAFT_COMMON_CAP", label: "Craft level cap without specializing (1100 = no limit)" },
      { env: "XI_MAP_FISHING_ENABLE", label: "Fishing", type: "bool" },
      { env: "XI_MAP_FISHING_SKILL_MULTIPLIER", label: "Fishing skill-up chance", unit: "×", step: 0.1 },
    ],
  },
  {
    title: "Getting around and quality of life",
    items: [
      { env: "XI_MAP_BASE_SPEED", label: "Movement speed (retail 50)" },
      { env: "XI_MAP_SPEED_LIMIT", label: "Movement speed cap with Flee etc. (retail 80)" },
      { env: "XI_MAP_HEALING_TICK_DELAY", label: "Seconds between resting ticks (retail 10)" },
      { env: "XI_MAIN_UNLOCK_OUTPOST_WARPS", label: "Outpost warps", type: "select", options: [["0", "Earned by playing"], ["1", "All open (except Tu'Lia and Tavnazia)"], ["2", "All open"]] },
      { env: "XI_MAIN_START_GIL", label: "Gil for new characters" },
      { env: "XI_MAIN_NEW_CHARACTER_CUTSCENE", label: "Opening cutscene for new characters", type: "bool01" },
      { env: "XI_MAIN_NM_LOTTERY_CHANCE", label: "Lottery NM spawn chance (1000 = always on the first placeholder)", unit: "×" },
      { env: "PSAXI_SP_ABILITY_RECAST", label: "One-hour abilities (SP1/SP2) recast, seconds (retail 3600)" },
    ],
  },
  {
    title: "Auction House",
    items: [
      { env: "PSAXI_AH_MARKET", label: "AH Market: the AH is stocked and buys your listings (needs the dashboard)", type: "bool" },
      { env: "PSAXI_AH_PRICE_BAND", label: "Market price above the price history (0.1 = +10%)", step: 0.01 },
      { env: "PSAXI_AH_BUY_CAP", label: "Most the Market pays for one listing (gil)" },
      { env: "PSAXI_AH_BUY_DELAY_MIN", label: "Minutes before the Market buys a listing" },
      { env: "PSAXI_AH_ENDGAME_CRAFT_SKILL", label: "Craft skill needed to sell end-game crafts to the Market" },
      { env: "XI_MAP_AH_BASE_FEE_SINGLE", label: "Listing fee, single items (gil)" },
      { env: "XI_MAP_AH_BASE_FEE_STACKS", label: "Listing fee, stacks (gil)" },
      { env: "XI_MAP_AH_TAX_RATE_SINGLE", label: "Sales tax, single items (%)", step: 0.1 },
      { env: "XI_MAP_AH_TAX_RATE_STACKS", label: "Sales tax, stacks (%)", step: 0.1 },
    ],
  },
];

// ---------- values ----------
const overrides = () => state.settings.serverEnv || {};

function baseValue(env) {
  if (env in (schema?.preset || {})) return schema.preset[env];
  return lsbDefaults[env] ?? "";
}

function effective(env) {
  const o = overrides();
  if (env in o) return o[env] === "" ? lsbDefaults[env] ?? "" : o[env];
  return baseValue(env);
}

function isChanged(env) {
  return env in overrides();
}

async function saveEnv(env, value, label) {
  const next = { ...overrides() };
  const base = baseValue(env);
  if (String(value) === String(base)) delete next[env];
  else if (env in (schema?.preset || {}) && String(value) === String(lsbDefaults[env] ?? "\u0000")) next[env] = "";
  else next[env] = String(value);
  await savePartial({ serverEnv: next }, "");
  setMsg($("ss-msg"), `${label || env} saved. Applies the next time the server starts.`, "ok");
  renderAll();
}

// ---------- controls ----------
function control(item) {
  const v = effective(item.env);
  const id = `ss-${item.env}`;
  const changed = isChanged(item.env);
  const reset = changed ? `<button type="button" class="link small" data-reset="${esc(item.env)}" title="Back to the PSA XI value">reset</button>` : "";
  const type = item.type || (lsbMeta[item.env]?.type === "bool" ? "bool" : "number");
  let input;
  if (type === "bool") {
    input = `<label class="switch"><input type="checkbox" id="${id}" data-env="${esc(item.env)}" data-kind="bool"${String(v) === "true" ? " checked" : ""} /><span class="slider"></span></label>`;
  } else if (type === "bool01") {
    input = `<label class="switch"><input type="checkbox" id="${id}" data-env="${esc(item.env)}" data-kind="bool01"${Number(v) ? " checked" : ""} /><span class="slider"></span></label>`;
  } else if (type === "select") {
    input = `<select id="${id}" data-env="${esc(item.env)}" data-kind="text">${item.options.map(([val, text]) => `<option value="${esc(val)}"${String(v) === val ? " selected" : ""}>${esc(text)}</option>`).join("")}</select>`;
  } else if (type === "text") {
    input = `<input id="${id}" data-env="${esc(item.env)}" data-kind="text" value="${esc(v)}" spellcheck="false" />`;
  } else {
    input = `<div class="input-row"><input id="${id}" type="number" step="${item.step || 1}" min="0" data-env="${esc(item.env)}" data-kind="number" value="${esc(v)}" />${item.unit ? `<span class="unit">${esc(item.unit)}</span>` : ""}</div>`;
  }
  return `<div class="ss-row${changed ? " changed" : ""}"><span class="ss-label">${esc(item.label)} ${reset}</span>${input}</div>`;
}

function serverGroup() {
  const s = state.settings;
  const ips = overview?.lanIps || [];
  return `<div class="group"><h3>Server</h3><div class="stack">
    <div class="ss-row"><span class="ss-label">Server name (lobby and LAN list)</span><input id="ss-name" maxlength="30" value="${esc(s.serverName)}" spellcheck="false" /></div>
    <div class="ss-row"><span class="ss-label">GM powers for every character on this server</span>
      <select id="ss-gm">${[[0, "None"], [1, "GM level 1"], [2, "GM level 2"], [3, "GM level 3"], [4, "GM level 4"], [5, "GM level 5 (everything)"]]
        .map(([v, t]) => `<option value="${v}"${s.gmLevel === v ? " selected" : ""}>${t}</option>`).join("")}</select></div>
    <div class="ss-row"><span class="ss-label">Web dashboard (AH Market, character tools, GM tools)</span><label class="switch"><input type="checkbox" id="ss-web"${s.webEnabled ? " checked" : ""} /><span class="slider"></span></label></div>
    <div class="ss-row"><span class="ss-label">Stop the server a minute after the game closes (Solo)</span><label class="switch"><input type="checkbox" id="ss-autostop"${s.autoStop ? " checked" : ""} /><span class="slider"></span></label></div>
    ${control({ env: "XI_LOGIN_ACCOUNT_CREATION", label: "Players can create accounts from the game/launcher", type: "bool" })}
    <div class="ss-row"><span class="ss-label">LAN address to give players (Host mode)</span>
      <select id="ss-hostip"><option value="">Automatic${ips[0] ? ` (${esc(ips[0])})` : ""}</option>${ips.map((ip) => `<option value="${esc(ip)}"${s.hostIp === ip ? " selected" : ""}>${esc(ip)}</option>`).join("")}</select></div>
  </div></div>`;
}

function renderCurated() {
  $("ss-curated").innerHTML =
    serverGroup() + CURATED.map((g) => `<div class="group"><h3>${esc(g.title)}</h3><div class="stack">${g.items.map(control).join("")}</div></div>`).join("");
  bindControls($("ss-curated"));
  $("ss-name").addEventListener("change", async () => {
    await savePartial({ serverName: $("ss-name").value.trim() || "PSAXI-Offline" }, "");
    setMsg($("ss-msg"), "Server name saved.", "ok");
  });
  $("ss-gm").addEventListener("change", async () => {
    await savePartial({ gmLevel: Number($("ss-gm").value) }, "");
    setMsg($("ss-msg"), Number($("ss-gm").value) ? "Every character gets GM powers from the next server start (log in again to see them)." : "GM powers are no longer handed out (characters that have them keep them).", "ok");
  });
  $("ss-web").addEventListener("change", async () => {
    await savePartial({ webEnabled: $("ss-web").checked }, "");
    setMsg($("ss-msg"), "Saved. Applies the next time the server starts.", "ok");
  });
  $("ss-autostop").addEventListener("change", async () => {
    await savePartial({ autoStop: $("ss-autostop").checked }, "");
    setMsg($("ss-msg"), "Saved. Applies the next time the server starts.", "ok");
  });
  $("ss-hostip").addEventListener("change", async () => {
    await savePartial({ hostIp: $("ss-hostip").value || null }, "");
    await refreshState();
    setMsg($("ss-msg"), "Saved. Applies the next time the server starts.", "ok");
  });
}

function bindControls(root) {
  root.querySelectorAll("[data-env]").forEach((el) =>
    el.addEventListener("change", () => {
      const env = el.dataset.env;
      let value;
      if (el.dataset.kind === "bool") value = el.checked ? "true" : "false";
      else if (el.dataset.kind === "bool01") value = el.checked ? "1" : "0";
      else if (el.dataset.kind === "number") {
        if (el.value === "" || !Number.isFinite(Number(el.value))) return setMsg($("ss-msg"), "Enter a number.", "err");
        value = String(Number(el.value));
      } else value = el.value;
      const label = el.closest(".ss-row")?.querySelector(".ss-label")?.firstChild?.textContent?.trim();
      saveEnv(env, value, label).catch((e) => setMsg($("ss-msg"), errText(e), "err"));
    }),
  );
  root.querySelectorAll("[data-reset]").forEach((b) =>
    b.addEventListener("click", async () => {
      const next = { ...overrides() };
      delete next[b.dataset.reset];
      await savePartial({ serverEnv: next }, "");
      setMsg($("ss-msg"), "Back to the PSA XI value.", "ok");
      renderAll();
    }),
  );
}

function renderModules() {
  const mods = schema?.modules || [];
  $("ss-modules").innerHTML = mods.length
    ? mods
        .map(
          (m) => `<div class="ss-row module"><span class="ss-label"><strong>${esc(m.name)}</strong>${m.description ? `<small>${esc(m.description)}</small>` : ""}</span>
        <label class="switch" title="${m.required ? "Needed by the launcher and dashboard" : ""}"><input type="checkbox" data-module="${esc(m.id)}"${m.enabled ? " checked" : ""}${m.required ? " disabled" : ""} /><span class="slider"></span></label></div>
        ${(m.settings || []).map((t) => `<div class="module-setting">${control({ env: t.env, label: t.description || t.env, step: t.step || (Number.isInteger(Number(t.default)) ? 1 : 0.01) })}</div>`).join("")}`,
        )
        .join("")
    : `<p class="hint">Install the server to see its modules.</p>`;
  bindControls($("ss-modules"));
  $("ss-modules").querySelectorAll("[data-module]").forEach((el) =>
    el.addEventListener("change", async () => {
      const off = new Set(state.settings.disabledModules || []);
      if (el.checked) off.delete(el.dataset.module);
      else off.add(el.dataset.module);
      await savePartial({ disabledModules: [...off] }, "");
      setMsg($("ss-msg"), "Saved. Applies the next time the server starts.", "ok");
    }),
  );
}

function renderAllSettings() {
  const box = $("ss-all");
  const list = (schema?.settings || []).filter((s) => s.type !== "table" && !s.raw && !/^XI_NETWORK_/.test(s.env));
  if (!list.length) {
    box.innerHTML = `<p class="hint">Install the server to see its settings.</p>`;
    return;
  }
  const q = $("ss-filter").value.trim().toLowerCase();
  const shown = q ? list.filter((s) => `${s.env} ${s.key} ${s.comment || ""} ${s.section || ""}`.toLowerCase().includes(q)) : list;
  const limit = 400;
  let lastFile = "";
  const rows = [];
  for (const s of shown.slice(0, limit)) {
    if (s.file !== lastFile) {
      rows.push(`<h4>${esc(s.file)}.lua</h4>`);
      lastFile = s.file;
    }
    const v = effective(s.env);
    const changed = isChanged(s.env) || s.env in schema.preset;
    const id = `ss-all-${s.env}`;
    let input;
    if (s.type === "bool") input = `<label class="switch"><input type="checkbox" id="${id}" data-env="${esc(s.env)}" data-kind="bool"${String(v) === "true" ? " checked" : ""} /><span class="slider"></span></label>`;
    else if (s.type === "number") input = `<input type="number" step="any" id="${id}" data-env="${esc(s.env)}" data-kind="number" value="${esc(v)}" />`;
    else input = `<input id="${id}" data-env="${esc(s.env)}" data-kind="text" value="${esc(v)}" spellcheck="false" />`;
    const reset = isChanged(s.env) ? ` <button type="button" class="link small" data-reset="${esc(s.env)}">reset</button>` : "";
    const tag = s.env in schema.preset ? ` <span class="tag" title="PSA XI changes this setting">PSA</span>` : "";
    rows.push(`<div class="ss-row${changed ? " changed" : ""}"><span class="ss-label"><code>${esc(s.key)}</code>${tag}${reset}${s.comment ? `<small>${esc(s.comment)}</small>` : ""}<small class="def">LandSandBoat default: ${esc(s.default ?? "")}</small></span>${input}</div>`);
  }
  if (shown.length > limit) rows.push(`<p class="hint">${shown.length - limit} more: narrow the search.</p>`);
  box.innerHTML = rows.join("") || `<p class="hint">No settings match.</p>`;
  bindControls(box);
}

function renderAll() {
  if (!schema) return;
  renderCurated();
  renderModules();
  renderAllSettings();
}

let filterTimer = null;
$("ss-filter").addEventListener("input", () => {
  clearTimeout(filterTimer);
  filterTimer = setTimeout(renderAllSettings, 200);
});

async function loadServerSettings() {
  try {
    schema = await invoke("server_schema");
  } catch (err) {
    setMsg($("ss-msg"), errText(err), "err");
    return;
  }
  lsbDefaults = {};
  lsbMeta = {};
  for (const s of schema.settings || []) {
    lsbMeta[s.env] = s;
    if (s.default !== null && s.default !== undefined) lsbDefaults[s.env] = String(s.default);
  }
  for (const m of schema.modules || []) {
    for (const t of m.settings || []) if (t.env && t.default !== undefined) lsbDefaults[t.env] = String(t.default);
  }
  renderAll();
}

$("ss-psa").addEventListener("click", async () => {
  if (!confirm("Put every server setting back to the PSA XI values?")) return;
  await savePartial({ serverEnv: {} }, "");
  setMsg($("ss-msg"), "PSA XI settings restored. Applies the next time the server starts.", "ok");
  renderAll();
});

$("ss-retail").addEventListener("click", async () => {
  if (!confirm("Use LandSandBoat's own (retail-like) values for everything PSA XI changes? The PSA XI modules stay as they are (turn them off below).")) return;
  const next = {};
  for (const env of Object.keys(schema?.preset || {})) next[env] = schema.retailExtras?.[env] ?? "";
  await savePartial({ serverEnv: next }, "");
  setMsg($("ss-msg"), "Retail values set. Applies the next time the server starts.", "ok");
  renderAll();
});

$("ss-restart").addEventListener("click", async () => {
  const msg = $("ss-msg");
  try {
    if (!srvStatus) {
      setMsg(msg, "The server isn't running; the settings apply when it starts.", "info");
      return;
    }
    await restartServer(msg);
  } catch (err) {
    setMsg(msg, errText(err), "err");
  }
});

document.querySelector('.tab[data-tab="srvset"]').addEventListener("click", loadServerSettings);
