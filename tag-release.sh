#!/usr/bin/env bash
# Annotierten Tag mit verpflichtendem Hinweis anlegen.
set -euo pipefail
[[ $# -eq 2 ]] || { echo "Aufruf: $0 vX.Y.Z \"Beschreibung\"" >&2; exit 64; }
[[ $1 =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "ungültige Version: $1" >&2; exit 64; }
git tag -a "$1" -F - <<MSG
$1: $2

HINWEIS: Keine validierte klinische Software, kein Medizinprodukt.
Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.

NOTICE: Not a validated clinical product, not a medical device.
Not suitable for medical diagnosis. Technical experiment only.
MSG
echo "Tag $1 angelegt. Veröffentlichen: git push origin $1"
