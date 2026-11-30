// Mods tab: optional mods from the launcher's mod table (src-tauri/src/mods.rs).
// Turning one on downloads it right away; Play keeps it up to date.
// Uses $, invoke, state, setMsg, errText, refreshState from main.js.

const modEsc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

// The mod being downloaded: { id, name, text, progress } (one at a time).
let modBusy = null;

function modStatus(m) {
  if (modBusy?.id === m.id) return modBusy.text;
  if (m.installedVersion) return m.enabled ? `Installed (${m.installedVersion})` : `Installed (${m.installedVersion}), turned off`;
  if (m.enabled) return `Not downloaded yet (${m.size})`;
  if (m.filesPresent) return "Files found but turned off. Turn it on to use them; only missing files download.";
  return m.size;
}

function modButtons(m) {
  if (modBusy) return "";
  const btns = [];
  if (m.enabled && !m.installedVersion) btns.push(`<button type="button" class="primary small" data-install-mod="${modEsc(m.id)}">Download</button>`);
  if (m.installedVersion || m.filesPresent) btns.push(`<button type="button" class="secondary small" data-remove-mod="${modEsc(m.id)}">Remove files</button>`);
  return btns.join(" ");
}

function renderMods() {
  const list = $("mods-list");
  if (!list || !state) return;
  if (!state.settings.gameDir) {
    list.innerHTML = `<p class="hint" style="margin:0">Choose your game folder in Settings first.</p>`;
    return;
  }
  list.innerHTML = (state.mods || []).map((m) => {
    const busy = modBusy?.id === m.id;
    return `
    <div class="group mod-card${m.enabled ? " on" : ""}" data-card="${modEsc(m.id)}">
      <div class="mod-head">
        <h3>${modEsc(m.name)}</h3>
        <label class="switch" title="${m.enabled ? "Turn off" : "Turn on"}">
          <input type="checkbox" data-mod="${modEsc(m.id)}"${m.enabled ? " checked" : ""}${modBusy ? " disabled" : ""} />
          <span class="slider"></span>
        </label>
      </div>
      <p class="mod-desc">${modEsc(m.description)}</p>
      <p class="hint mod-credit">${modEsc(m.credit)}</p>
      <div class="progress mod-progress"${busy ? "" : " hidden"}><div class="bar" style="width:${((modBusy?.progress || 0) * 100).toFixed(1)}%"></div></div>
      <div class="mod-foot">
        <span class="hint mod-status">${modEsc(modStatus(m))}</span>
        <span class="btns">${modButtons(m)}</span>
      </div>
    </div>`;
  }).join("");

  list.querySelectorAll("input[data-mod]").forEach((el) =>
    el.addEventListener("change", async () => {
      const id = el.dataset.mod, on = el.checked;
      const m = state.mods.find((x) => x.id === id);
      try {
        await invoke("set_mod", { id, enabled: on });
        await refreshState();
      } catch (err) {
        el.checked = !on;
        return setMsg($("mods-msg"), errText(err), "err");
      }
      if (!on) return setMsg($("mods-msg"), `${m.name} off. It won't load next time you start the game.`, "info");
      if (m.installedVersion) return setMsg($("mods-msg"), `${m.name} on. It loads next time you start the game.`, "ok");
      installMod(m);
    }),
  );

  list.querySelectorAll("button[data-install-mod]").forEach((el) =>
    el.addEventListener("click", () => installMod(state.mods.find((x) => x.id === el.dataset.installMod))),
  );

  list.querySelectorAll("button[data-remove-mod]").forEach((el) =>
    el.addEventListener("click", async () => {
      const m = state.mods.find((x) => x.id === el.dataset.removeMod);
      if (!confirm(`Delete the ${m.name} files and turn it off?`)) return;
      try {
        await invoke("remove_mod", { id: m.id });
        await refreshState();
        setMsg($("mods-msg"), `${m.name} removed.`, "ok");
      } catch (err) {
        setMsg($("mods-msg"), errText(err), "err");
      }
    }),
  );
}

async function installMod(m) {
  if (modBusy) return;
  modBusy = { id: m.id, name: m.name, text: "Starting download…", progress: 0 };
  setMsg($("mods-msg"), `Downloading ${m.name}…`, "info");
  renderMods();
  try {
    const version = await invoke("install_mod", { id: m.id });
    modBusy = null;
    await refreshState();
    setMsg($("mods-msg"), `${m.name} installed (${version}). It loads next time you start the game.`, "ok");
  } catch (err) {
    modBusy = null;
    renderMods();
    setMsg($("mods-msg"), `${m.name} didn't download: ${errText(err)} Press Download to try again.`, "err");
  }
}

// Progress for the mod being downloaded (the update banner ignores these).
window.__TAURI__.event.listen("client-update-progress", ({ payload: p }) => {
  if (!modBusy || p.label !== modBusy.name) return;
  if (p.phase === "checking") {
    modBusy.text = `Checking files… ${p.doneFiles} / ${p.totalFiles}`;
    modBusy.progress = p.totalFiles ? p.doneFiles / p.totalFiles : 0;
  } else {
    modBusy.text = `Downloading… ${fmtBytes(p.doneBytes)} / ${fmtBytes(p.totalBytes)}`;
    modBusy.progress = p.totalBytes ? p.doneBytes / p.totalBytes : 0;
  }
  const card = document.querySelector(`[data-card="${modBusy.id}"]`);
  if (!card) return;
  card.querySelector(".mod-status").textContent = modBusy.text;
  card.querySelector(".mod-progress .bar").style.width = `${(modBusy.progress * 100).toFixed(1)}%`;
});

// main.js may load the state before this file has run; render once it has,
// and whenever the tab is opened.
document.querySelector('[data-tab="mods"]').addEventListener("click", renderMods);
renderMods();
