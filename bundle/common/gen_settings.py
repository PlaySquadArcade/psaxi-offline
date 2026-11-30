#!/usr/bin/env python3
"""Builds schema/settings.json from LandSandBoat settings/default/*.lua.

Values come from evaluating the files with luajit (exact defaults, including string
concatenations); comments and order come from scanning the source text.

Each entry: {file, key, env, default, type, comment, section}
  env      XI_<FILE>_<KEY>: the binaries read it over the Lua settings (src/common/settings.cpp).
           Only applies to keys that exist in the defaults; non-numeric values arrive as strings,
           so in Lua a bool env var is the string "true"/"false" (C++ settings::get<bool> copes).
  type     number | bool | string | table (tables can't be set through env vars; hide them).
usage: gen_settings.py <lsb_dir> <out.json> [luajit]
"""
import json, pathlib, re, subprocess, sys

lsb, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
luajit = sys.argv[3] if len(sys.argv) > 3 else "luajit"
sdir = lsb / "settings" / "default"

DUMP = r"""
-- Control chars, quotes and bytes >= 0x80 (FFXI Shift-JIS glyphs) become \u00XX: a string
-- containing raw bytes is flagged "raw" so the launcher shows it read-only.
local function esc(s) return (s:gsub('[%c"\\\128-\255]', function(c) return string.format('\\u%04x', c:byte()) end)) end
xi = {}; xi.settings = {}
dofile(arg[1])
for file, t in pairs(xi.settings) do
  for k, v in pairs(t) do
    local ty = type(v)
    local val, raw = nil, 'false'
    if ty == 'number' then val = string.format('%.17g', v)
    elseif ty == 'boolean' then val = tostring(v); ty = 'bool'
    elseif ty == 'string' then val = '"' .. esc(v) .. '"'; if v:find('[\128-\255]') then raw = 'true' end
    else val = 'null'; ty = 'table' end
    io.write(string.format('{"file":"%s","key":"%s","type":"%s","default":%s,"raw":%s}\n', file, k, ty, val, raw))
  end
end
"""

entries = []
for path in sorted(sdir.glob("*.lua")):
    if path.stem == "test":
        continue
    raw = subprocess.run([luajit, "-e", DUMP.replace("arg[1]", json.dumps(str(path)))],
                         check=True, capture_output=True, text=True).stdout
    values = {}
    for line in raw.splitlines():
        e = json.loads(line)
        if not e.pop("raw"):
            pass
        else:
            e["raw"] = True
        values[e["key"]] = e
    # Scan source for order, comments and section headers.
    lines = path.read_text(encoding="utf-8").splitlines()
    pending, section, depth, seen, group = [], None, 0, [], ""

    in_settings = False
    for ln in lines:
        s = ln.strip()
        if re.match(r"xi\.settings\.\w+\s*=", s):
            in_settings = True
            continue
        if not in_settings:
            continue
        m = re.match(r"^\s{4}([A-Z][A-Z0-9_]*)\s*=\s*(.*)$", ln) if depth <= 1 else None
        if m and m.group(1) in values:
            key, rest = m.group(1), m.group(2)
            trail = re.search(r"--\s?(.*)$", rest) if not rest.lstrip().startswith(("'", '"')) or "--" in rest.split("'")[-1] else None
            if pending:
                group = " ".join(pending)
            comment = " ".join(pending + ([trail.group(1).strip()] if trail else [])).strip()
            if not comment and group:
                comment = group  # shared comment above a block of related keys (ENABLE_COP etc.)
            e = dict(values[key])
            e.update(env=f"XI_{e['file'].upper()}_{key}", comment=comment, section=section)
            entries.append(e)
            seen.append(key)
            pending = []
        elif s.startswith("--"):
            text = s.lstrip("-").strip()
            if not text:
                continue
            if depth <= 1 and text.isupper() and len(text) > 2 and not pending and ln.startswith("    --"):
                section = text.title()
                continue
            if depth <= 1:
                pending.append(text)
        elif not s:
            group = ""
            if pending and depth <= 1:
                # a blank line after a comment block: it's a section header if it was a single short line
                if len(pending) == 1 and len(pending[0]) < 60:
                    section = pending[0].rstrip(":.")
                pending = []
        depth += ln.count("{") - ln.count("}")
    for key in values:
        if key not in seen:
            e = dict(values[key]); e.update(env=f"XI_{e['file'].upper()}_{key}", comment="", section=None)
            entries.append(e)

out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps(entries, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"settings: {len(entries)} keys ({sum(e['type'] == 'table' for e in entries)} tables)")
