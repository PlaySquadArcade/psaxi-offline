#!/usr/bin/env bash
# One-time CI setup for PlaySquadArcade/psaxi-offline (run by a repo admin):
#  - a read-only deploy key on PlaySquadArcade/psaxi, its private half as PSAXI_DEPLOY_KEY
#  - the update signing key (~/.tauri/psaxi-offline-update.key) as TAURI_SIGNING_PRIVATE_KEY
set -euo pipefail
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
ssh-keygen -q -t ed25519 -N "" -C psaxi-offline-ci -f "$d/key"
gh repo deploy-key add "$d/key.pub" --repo PlaySquadArcade/psaxi --title "psaxi-offline CI (read-only)"
gh secret set PSAXI_DEPLOY_KEY --repo PlaySquadArcade/psaxi-offline < "$d/key"
gh secret set TAURI_SIGNING_PRIVATE_KEY --repo PlaySquadArcade/psaxi-offline < ~/.tauri/psaxi-offline-update.key
gh secret list --repo PlaySquadArcade/psaxi-offline
