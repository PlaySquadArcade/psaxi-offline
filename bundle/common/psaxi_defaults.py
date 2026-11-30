#!/usr/bin/env python3
"""Writes schema/psaxi-defaults.json: the PSA XI server's own settings, read from the psaxi
docker-compose.yml, so the offline server starts exactly like the live one.

  env           XI_* overrides from the x-common block (the launcher's defaults; players can
                change them in the launcher), minus the docker-only network/SQL ones.
  web_env       PSAXI_* settings of the web (dashboard / AH Market) service with their defaults.
  init_modules  non-psaxi lines of the psaxi modules/init.txt (upstream defaults kept there).
usage: psaxi_defaults.py <psaxi_dir> <out.json>
"""
import json, pathlib, re, sys
import yaml

root, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
compose = yaml.safe_load((root / "docker-compose.yml").read_text(encoding="utf-8"))
env = dict(compose["x-common"]["environment"])
env = {k: str(v) for k, v in env.items()
       if k.startswith("XI_") and not k.startswith(("XI_NETWORK_SQL_", "XI_NETWORK_ZMQ_"))}

def default_of(v):
    # "${PSAXI_AH_MARKET:-true}" -> "true"
    m = re.fullmatch(r"\$\{[A-Z0-9_]+:-(.*)\}", str(v))
    return m.group(1) if m else str(v)

web = compose["services"]["web"]["environment"]
web_env = {k: default_of(v) for k, v in web.items()
           if k.startswith("PSAXI_") and k not in ("PSAXI_XIMESH_DIR", "PSAXI_CLIENT_DIR")}
# The SP recast the database-update service applies (also baked into db/psaxi.sql).
dbu = compose["services"]["database-update"]["environment"]
sp = default_of(dbu.get("PSAXI_SP_ABILITY_RECAST", "120"))

init = []
for line in (root / "modules" / "init.txt").read_text(encoding="utf-8").splitlines():
    s = line.split("#", 1)[0].strip()
    if s and s.rstrip("/") != "psaxi":
        init.append(s)

out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps({"env": env, "web_env": web_env, "sp_ability_recast": int(sp),
                           "init_modules": init}, indent=1) + "\n", encoding="utf-8")
print(f"psaxi defaults: {len(env)} XI_* overrides, {len(web_env)} web settings")
