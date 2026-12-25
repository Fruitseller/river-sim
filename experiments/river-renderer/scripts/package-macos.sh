#!/usr/bin/env bash
# Baut aus dem Spiel `riversim` (crates/game) ein App-Bundle `RiverSim.app`, signiert es
# ad hoc, packt es als ZIP und schreibt die SHA-256-Prüfsumme daneben.
# Ablauf und Hintergrund: docs/RELEASE.md.
#
# Aufruf (aus beliebigem Ordner, Pfade relativ zu experiments/river-renderer/):
#
#   scripts/package-macos.sh --version v0.3.0 [--out dist] [--binary target/release/riversim]
#                            [--dylib pfad/libX.dylib]… [--layout-only]
#
#   --version      Tag oder Version; `v0.3.0-rc1` → CFBundleShortVersionString 0.3.0,
#                  der volle Tag steht zusätzlich unter `RRReleaseTag` in der Info.plist.
#   --out          Zielordner (Vorgabe: dist/). Bundle, ZIP und .sha256 darin werden
#                  bei jedem Lauf ERSETZT (idempotent), sonst wird nichts angefasst.
#   --binary       das gebaute Spiel (Vorgabe: target/release/riversim).
#   --dylib        mitzuliefernde Bibliothek (mehrfach). Ohne Angabe werden die
#                  Dylibs der Swift-Brücke aus simbridge/.build/release/ genommen,
#                  falls es sie gibt.
#   --layout-only  nur den Bundle-Baum bauen, ohne otool/install_name_tool/codesign/
#                  ZIP. Einziger Modus, der auch außerhalb von macOS läuft (zum Prüfen
#                  der Struktur); taugt NICHT zum Ausliefern.
#
# Ausgabe: <out>/RiverSim.app, <out>/RiverSim-<version>-macos-arm64.zip und
# <out>/RiverSim-<version>-macos-arm64.zip.sha256 (Format von `shasum -a 256`).
set -euo pipefail

fail() { echo "package-macos: FEHLER: $*" >&2; exit 1; }
note() { echo "package-macos: $*"; }

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rr_root="$(cd "$here/.." && pwd)"              # experiments/river-renderer
repo_root="$(cd "$rr_root/../.." && pwd)"      # Repo-Wurzel

version=""
out="$rr_root/dist"
binary="$rr_root/target/release/riversim"
dylibs=()
layout_only=0

while [ $# -gt 0 ]; do
    case "$1" in
        --version) [ $# -ge 2 ] || fail "--version braucht einen Wert"; version="$2"; shift 2 ;;
        --out) [ $# -ge 2 ] || fail "--out braucht einen Wert"; out="$2"; shift 2 ;;
        --binary) [ $# -ge 2 ] || fail "--binary braucht einen Wert"; binary="$2"; shift 2 ;;
        --dylib) [ $# -ge 2 ] || fail "--dylib braucht einen Wert"; dylibs+=("$2"); shift 2 ;;
        --layout-only) layout_only=1; shift ;;
        -h|--help) sed -n '2,25p' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) fail "unbekanntes Argument: $1 (--help zeigt die Optionen)" ;;
    esac
done

[ -n "$version" ] || fail "--version fehlt (z. B. --version v0.3.0)"
if [ "$layout_only" -eq 0 ] && [ "$(uname -s)" != "Darwin" ]; then
    fail "nur unter macOS (otool, install_name_tool, codesign, ditto). Zum Prüfen der Struktur: --layout-only"
fi

# --- Version ------------------------------------------------------------------
# CFBundleShortVersionString erlaubt nur bis zu drei Zahlen mit Punkten.
tag="$version"
short="$(printf '%s' "$tag" | sed -E 's/^[vV]//' | grep -oE '^[0-9]+(\.[0-9]+){0,2}' || true)"
if [ -z "$short" ]; then
    note "WARNUNG: '$tag' enthält keine Versionsnummer, Bundle-Version 0.0.0"
    short="0.0.0"
fi
# Dateiname: alles außer [A-Za-z0-9._-] wird zu '-'.
file_tag="$(printf '%s' "$tag" | tr -c 'A-Za-z0-9._-' '-')"

# --- Eingaben prüfen ----------------------------------------------------------
[ -f "$binary" ] || fail "Binary fehlt: $binary (erst: cargo build --release --locked -p game --features bridge)"
[ -x "$binary" ] || fail "Binary nicht ausführbar: $binary"
shaders="$rr_root/shaders"
materials="$rr_root/assets/materials"
paths_dir="$rr_root/paths"
[ -d "$shaders" ] || fail "Shader-Ordner fehlt: $shaders"
for f in scan_albedo.png scan_normal.png MANIFEST.md; do
    [ -f "$materials/$f" ] || fail "Material-Scan fehlt: $materials/$f"
done
for f in LICENSE NOTICE; do
    [ -f "$repo_root/$f" ] || fail "Lizenztext fehlt: $repo_root/$f"
done

# Die eingecheckte Lizenzliste muss jede Bibliothek nennen, die im Programm steckt.
licenses="$rr_root/THIRD-PARTY-LICENSES.txt"
[ -f "$licenses" ] || fail "Lizenzliste fehlt: $licenses"
crates="$(cd "$rr_root" && cargo tree -p game --features bridge -e normal --locked \
    --target aarch64-apple-darwin --prefix none --format '{p}')" || fail "cargo tree scheitert"
missing="$(printf '%s\n' "$crates" | grep -v '(/' | sed -E 's/^([^ ]+) v([^ ]+).*/  \1 \2/' | sort -u \
    | while IFS= read -r c; do grep -qE "^$c( |\$)" "$licenses" || echo "$c"; done)"
[ -z "$missing" ] || fail "THIRD-PARTY-LICENSES.txt ist veraltet (docs/RELEASE.md § Drittlizenzen), es fehlt:
$missing"

if [ ${#dylibs[@]} -eq 0 ] && [ -d "$rr_root/simbridge/.build/release" ]; then
    while IFS= read -r -d '' lib; do
        dylibs+=("$lib")
    done < <(find "$rr_root/simbridge/.build/release/" -maxdepth 1 -name 'lib*.dylib' -type f -print0)
    [ ${#dylibs[@]} -eq 0 ] || note "Swift-Brücke gefunden: ${dylibs[*]}"
fi
for lib in ${dylibs[@]+"${dylibs[@]}"}; do
    [ -f "$lib" ] || fail "Bibliothek fehlt: $lib"
done

# --- Bundle-Baum --------------------------------------------------------------
mkdir -p "$out"
out="$(cd "$out" && pwd)"
app="$out/RiverSim.app"
zip="$out/RiverSim-$file_tag-macos-arm64.zip"
rm -rf "$app" "$zip" "$zip.sha256"

contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$contents/Frameworks"

# Das Spiel ist selbst das Programm des Bundles: Es findet seine Ressourcen neben sich
# (crates/renderer/src/resources.rs) und startet ohne Argumente die Simulation.
game="$contents/MacOS/RiverSim"
cp "$binary" "$game"
chmod 755 "$game"

# Ressourcen. Shader und Fahrten als ganze Ordner (der Präprozessor löst
# #import relativ zur Shader-Wurzel auf), dazu die Material-Scans mit ihrem
# Herkunftsprotokoll.
cp -R "$shaders" "$contents/Resources/shaders"
mkdir -p "$contents/Resources/materials"
cp "$materials/scan_albedo.png" "$materials/scan_normal.png" "$materials/MANIFEST.md" \
    "$contents/Resources/materials/"
if [ -d "$paths_dir" ]; then
    cp -R "$paths_dir" "$contents/Resources/paths"
fi
cp "$repo_root/LICENSE" "$repo_root/NOTICE" "$licenses" "$contents/Resources/"

cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>de</string>
    <key>CFBundleExecutable</key>
    <string>RiverSim</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.fruitseller.riversim</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>RiverSim</string>
    <key>CFBundleDisplayName</key>
    <string>RiverSim</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$short</string>
    <key>CFBundleVersion</key>
    <string>$short</string>
    <key>RRReleaseTag</key>
    <string>$(printf '%s' "$tag" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g')</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSArchitecturePriority</key>
    <array>
        <string>arm64</string>
    </array>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.simulation-games</string>
    <key>LSSupportsGameMode</key>
    <true/>
</dict>
</plist>
PLIST

for lib in ${dylibs[@]+"${dylibs[@]}"}; do
    cp "$lib" "$contents/Frameworks/"
    chmod 644 "$contents/Frameworks/$(basename "$lib")"
done
rmdir "$contents/Frameworks" 2>/dev/null || true   # leer → weg

if [ "$layout_only" -eq 1 ]; then
    note "nur Struktur (--layout-only): $app"
    exit 0
fi

# --- Bibliotheken verdrahten (nur macOS) --------------------------------------
if ! plutil -lint "$contents/Info.plist" >/dev/null; then
    fail "Info.plist ungültig"
fi

[[ "$(file "$game")" == *arm64* ]] || fail "das Spiel ist kein arm64-Binary: $(file "$game")"

rpath="@executable_path/../Frameworks"
if [ -d "$contents/Frameworks" ]; then
    for lib in "$contents/Frameworks"/*.dylib; do
        name="$(basename "$lib")"
        install_name_tool -id "@rpath/$name" "$lib"
        # Verweise des Spiels auf die Bibliothek, egal mit welchem Pfad gelinkt
        # (absoluter Build-Pfad oder schon @rpath), auf @rpath/<name> biegen.
        old="$(otool -L "$game" | awk 'NR>1 {print $1}' | grep -E "/$name\$" | head -n1 || true)"
        if [ -n "$old" ] && [ "$old" != "@rpath/$name" ]; then
            install_name_tool -change "$old" "@rpath/$name" "$game"
        fi
    done
    # Suchpfade vom Arbeitsplatz (Bau-Ordner der Brücke) haben im Bundle nichts verloren.
    while IFS= read -r path; do
        [ "$path" = "$rpath" ] || install_name_tool -delete_rpath "$path" "$game"
    done < <(otool -l "$game" | awk '/LC_RPATH/ {f=1} f && $1 == "path" {print $2; f=0}')
    if [[ "$(otool -l "$game")" != *"path $rpath "* ]]; then
        install_name_tool -add_rpath "$rpath" "$game"
    fi
fi

# Jede Abhängigkeit muss im System liegen oder im Bundle mitkommen.
check_deps() {
    local bin="$1" dep name
    while IFS= read -r dep; do
        case "$dep" in
            /usr/lib/*|/System/Library/*) ;;
            @rpath/*)
                name="${dep#@rpath/}"
                [ -f "$contents/Frameworks/$name" ] \
                    || [ "$name" = "$(basename "$bin")" ] \
                    || fail "$(basename "$bin") braucht $dep, liegt nicht in Contents/Frameworks"
                ;;
            *) fail "$(basename "$bin") hängt an einem Pfad außerhalb des Bundles: $dep" ;;
        esac
    done < <(otool -L "$bin" | awk 'NR>1 {print $1}')
}
check_deps "$game"
if [ -d "$contents/Frameworks" ]; then
    for lib in "$contents/Frameworks"/*.dylib; do check_deps "$lib"; done
fi

# --- Ad-hoc-Signatur ----------------------------------------------------------
# install_name_tool macht vorhandene Signaturen ungültig; arm64 startet nichts
# Unsigniertes. Erst die Teile, dann das Bundle (--deep fängt den Rest).
if [ -d "$contents/Frameworks" ]; then
    for lib in "$contents/Frameworks"/*.dylib; do codesign --force --sign - "$lib"; done
fi
codesign --force --sign - "$game"
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app" || fail "Signatur des Bundles ungültig"

# --- ZIP und Prüfsumme --------------------------------------------------------
# ditto statt zip: behält Rechte, Symlinks und die erweiterten Attribute.
ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"
(cd "$out" && shasum -a 256 "$(basename "$zip")" > "$(basename "$zip").sha256")

note "fertig: $zip"
note "        $(cat "$zip.sha256")"
