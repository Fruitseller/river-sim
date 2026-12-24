#!/usr/bin/env bash
# Installiert auf dem CI-Runner NUR die Pakete, die im Image fehlen:
#
#   scripts/ci-apt.sh g++ libxml2-dev
#
# Warum nicht direkt `apt-get install`: Der Aufruf hing in 8 von 54 Jobs 2,5 bis 11 min
# am Spiegel und hob nebenbei vorhandene Pakete an. Neue Systemheader wie die aus
# libc6-dev entwerten zwischengespeicherte Builds mit C-Modulen
# (docs/ci-measurements.md § apt-Hänger). Im Normalfall fasst dieses Skript apt gar nicht an.
#
# Der Zeitdeckel liegt nur auf `update` und dem Herunterladen. Ein mitten im Entpacken
# beendetes dpkg ließe jeden weiteren Versuch scheitern.
set -euo pipefail

fehlend=()
for paket in "$@"; do
	# Eine Zeile je Architektur: Ein Paket in amd64 und i386 meldet sich zweimal.
	status="$(dpkg-query -W -f='${db:Status-Status}\n' "$paket" 2>/dev/null || true)"
	grep -qx installed <<<"$status" || fehlend+=("$paket")
done
if [[ ${#fehlend[@]} -eq 0 ]]; then
	echo "Alle Pakete sind im Runner-Image."
	exit 0
fi

echo "Fehlt im Runner-Image: ${fehlend[*]}"
for versuch in 1 2 3; do
	if sudo timeout 180 apt-get update -qq &&
		sudo timeout 180 apt-get install -y -qq --download-only "${fehlend[@]}"; then
		sudo apt-get install -y -qq --no-download "${fehlend[@]}"
		exit 0
	fi
	echo "::warning::apt-Versuch $versuch gescheitert."
	# Sofort noch einmal träfe dieselbe Störung am Spiegel.
	[[ $versuch -eq 3 ]] || sleep 20
done
echo "::error::Pakete nicht installierbar: ${fehlend[*]}"
exit 1
