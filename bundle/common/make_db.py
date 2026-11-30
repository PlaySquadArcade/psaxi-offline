#!/usr/bin/env python3
"""Builds the bundle's db/ folder from a LandSandBoat checkout.

Mirrors what tools/dbtool.py does on a fresh install / update, so the launcher
doesn't need Python or git at runtime:

  db/static.sql.gz         every non-player sql/*.sql in dbtool order (triggers.sql last),
                           each wrapped like dbtool's import_file(). Safe to re-run on
                           every bundle update: these files DROP+CREATE their tables.
  db/player-schema.sql.gz  the player tables (dbtool's player_data), rewritten to be
                           idempotent: no DROP TABLE, CREATE TABLE IF NOT EXISTS,
                           INSERT IGNORE for seed rows. Run it BEFORE static.sql.gz
                           (triggers.sql references player tables).
  db/psaxi.sql             PSA XI tweaks (from ~/ffxi docker-compose database-update),
                           run AFTER static.sql.gz (static re-imports abilities/item_latents).
  db/schema_version.txt    LSB commit.

Import order: player-schema -> static -> psaxi. Must be fed to the `mariadb` command-line
client (triggers.sql and some recipe files use DELIMITER, which only the CLI understands).

usage: make_db.py <lsb_dir> <out_dir> <lsb_ref> [sp_recast_seconds]
"""
import gzip, pathlib, re, sys

lsb, out, ref = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
recast = int(sys.argv[4]) if len(sys.argv) > 4 else 120
src = (lsb / "tools" / "dbtool.py").read_text(encoding="utf-8")
player = re.findall(r'"([^"]+\.sql)"', re.search(r"player_data = \[(.*?)\]", src, re.S).group(1))
sql = lsb / "sql"
files = sorted(p.name for p in sql.glob("*.sql"))
missing = [p for p in player if p not in files]
if missing:
    sys.exit(f"player tables missing from sql/: {missing}")

def wrap(name, body):
    # Same as dbtool import_file(): one transaction, checks off. SOURCE is replaced by the
    # file's text; a trailing "DELIMITER ;" guard keeps the next file parsing normally.
    return (f"-- {name}\nSET autocommit=0;\nSET unique_checks=0;\nSET foreign_key_checks=0;\n"
            f"{body}\nDELIMITER ;\nUNLOCK TABLES;\nSET unique_checks=1;\nSET foreign_key_checks=1;\nCOMMIT;\n\n")

out.mkdir(parents=True, exist_ok=True)
static = [f for f in files if f not in player and f != "triggers.sql"] + ["triggers.sql"]
with gzip.open(out / "static.sql.gz", "wt", encoding="utf-8", compresslevel=9) as z:
    for f in static:
        z.write(wrap(f, (sql / f).read_text(encoding="utf-8")))

def idempotent(text):
    text = re.sub(r"(?im)^\s*DROP TABLE IF EXISTS [^;]+;\s*$", "", text)
    text = re.sub(r"(?i)\bCREATE TABLE\s+(?!IF NOT EXISTS)", "CREATE TABLE IF NOT EXISTS ", text)
    text = re.sub(r"(?i)\bINSERT\s+INTO\b", "INSERT IGNORE INTO", text)
    text = re.sub(r"(?im)^\s*(UN)?LOCK TABLES[^;]*;\s*$", "", text)
    return text

with gzip.open(out / "player-schema.sql.gz", "wt", encoding="utf-8", compresslevel=9) as z:
    for f in player:
        z.write(wrap(f, idempotent((sql / f).read_text(encoding="utf-8"))))

(out / "psaxi.sql").write_text(f"""-- PSA XI database tweaks (psaxi docker-compose database-update service).
-- Re-applied after every static import, since static.sql.gz reloads these tables.
-- 1-hour abilities (SP1 recast 0, SP2 recast 254) on a shorter timer.
UPDATE abilities SET recastTime = {recast} WHERE recastId IN (0, 254) AND recastTime > 0;
-- Starter gear (modules/psaxi/starter_gear.lua): EXP bonus under Lv.31 on top of the items'
-- retail latents -- Destrier Beret +10%, Chocobo Shirt +5%.
DELETE FROM item_latents WHERE itemId IN (11811, 10293) AND modId = 382;
INSERT INTO item_latents VALUES (11811, 382, 10, 50, 31), (10293, 382, 5, 50, 31);
""", encoding="utf-8")
(out / "schema_version.txt").write_text(ref + "\n")
print(f"db: {len(static)} static files, {len(player)} player tables")
