#!/usr/bin/env python3
"""Copies the PSA XI Lua modules into the bundle and writes schema/modules.json.

- name/description come from each module's header comment ("-- PSA XI <name>" + the
  lines under it).
- A few gameplay constants are made tunable from the launcher WITHOUT changing the psaxi
  sources: in the bundled copy, `local NAME = 3` becomes
  `local NAME = tonumber(os.getenv('PSAXI_<MODULE>_<NAME>') or '') or 3`
  (LSB's Lua state has the os library). They are listed under "settings".
The launcher enables modules by writing their "file" lines into lsb/modules/init.txt.
usage: gen_modules.py <psaxi_modules_dir> <bundle_lsb_modules_dir> <out.json>
"""
import json, pathlib, re, shutil, sys

src, dst, out = map(pathlib.Path, sys.argv[1:4])

# module stem -> [(constant, description, min, max)]
TUNABLES = {
    "daily_life": [("FOOD_MULTIPLIER", "Food lasts this many times as long", 1, 10),
                   ("RERAISE_UNDER_LEVEL", "Characters below this level always have Reraise", 0, 99)],
    "rest_mp": [("MULTIPLIER", "MP recovered while resting (x normal)", 1, 10)],
    "mount_speed": [("BONUS", "Mount speed bonus in % on top of normal", 0, 300)],
    "storage": [("SIZE", "Slots in every bag (client limit 80)", 30, 80)],
    "rebirth": [("UNLOCK_LEVEL", "Job level needed to be reborn", 1, 99),
                ("EXP_RATE", "Kill EXP multiplier for reborn accounts", 1, 50)],
    "subjob_exp": [("SHARE", "Share of kill EXP the support job earns (0-1)", 0, 1)],
    "skillup": [("BONUS", "Extra combat skill-up rate in %", 0, 400)],
    "adventurer_aid": [("DAILY_GIL", "Daily gil allowance from (Not) Lilisette", 0, 10000000)],
}
REQUIRED = {"web_bridge"}  # the dashboard's GM bridge; other modules don't depend on it

def header(text):
    lines = text.splitlines()
    name, desc = None, []
    for ln in lines[1:]:
        if not ln.startswith("--"):
            break
        body = ln[2:]
        if body.startswith("---"):
            break
        body = body.strip() if name is None else body.rstrip()
        if name is None:
            if body:
                name = re.sub(r"^PSA XI\s*", "", body.strip()).replace('"', "").replace(":", " -")
                name = name[:1].upper() + name[1:]
            continue
        desc.append(body[1:] if body.startswith(" ") else body)
    return (name or "").strip(), "\n".join(desc).strip()

dst.mkdir(parents=True, exist_ok=True)
modules = []
for path in sorted(src.glob("*.lua")):
    text = path.read_text(encoding="utf-8")
    stem = path.stem
    name, desc = header(text)
    settings = []
    for const, what, lo, hi in TUNABLES.get(stem, []):
        pat = re.compile(rf"^(local {const}\s*=\s*)([-0-9.]+)(.*)$", re.M)
        m = pat.search(text)
        if not m:
            sys.exit(f"{path.name}: constant {const} not found (psaxi changed? update TUNABLES)")
        env = f"PSAXI_{stem.upper()}_{const}"
        default = float(m.group(2)) if "." in m.group(2) else int(m.group(2))
        text = pat.sub(lambda m: f"{m.group(1)}tonumber(os.getenv('{env}') or '') or {m.group(2)}{m.group(3)}", text, count=1)
        settings.append({"env": env, "default": default, "description": what, "min": lo, "max": hi})
    (dst / path.name).write_text(text, encoding="utf-8")
    modules.append({"id": stem, "file": f"psaxi/{path.name}", "name": name or stem.replace("_", " ").title(),
                    "description": desc, "required": stem in REQUIRED, "settings": settings})

missing = set(TUNABLES) - {m["id"] for m in modules}
if missing:
    sys.exit(f"tunable modules not found: {missing}")
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps(modules, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"modules: {len(modules)} ({sum(len(m['settings']) for m in modules)} tunables)")
