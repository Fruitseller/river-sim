# Release: RiverSim für macOS (Apple Silicon)

Eine Version entsteht NUR, wenn der Eigner auf GitHub ein Release veröffentlicht
(oder den Workflow von Hand startet), nie bei einem Push. Workflow:
`.github/workflows/release.yml`, Paketierung: `scripts/package-macos.sh`.

Stand Dezember 2026: Der Workflow lief für `v0.0.1-pre` bis `v0.0.5` durch.

## Eine Version veröffentlichen

1. Stand wählen: der Commit, aus dem gebaut werden soll, muss
   `.github/workflows/release.yml` enthalten (GitHub nimmt den Workflow aus dem
   getaggten Commit), in der Regel also `main`.
2. Auf GitHub: **Releases → Draft a new release**.
3. **Choose a tag** → neuen Tag eintippen, z. B. `v0.3.0`, Ziel `main`
   („Create new tag on publish“). Die Bundle-Version nimmt die ersten bis zu
   drei Zahlen (`v0.3.0-rc1` → `0.3.0`); ohne Zahl wird es `0.0.0`.
4. Titel und Text schreiben. Zum Ausprobieren **Set as a pre-release** ankreuzen.
5. **Publish release**. Ein bloß gespeicherter Entwurf („Save draft“) löst
   NICHTS aus.
6. Unter **Actions → Release** läuft der Job `macos-arm64` (gemessen
   10–14 min). Am Ende hängen am Release:
   - `RiverSim-v0.3.0-macos-arm64.zip`
   - `RiverSim-v0.3.0-macos-arm64.zip.sha256`
7. Schlägt der Lauf fehl, bleibt das Release ohne Dateien stehen. Nach der
   Korrektur: **Actions → Release → Run workflow**, `tag` = `v0.3.0`. Der Lauf
   ersetzt vorhandene Dateien gleichen Namens (`--clobber`). Achtung: er baut den
   Stand des TAGS, eine Korrektur auf `main` braucht also einen neuen Tag.

Die macOS-Minuten sind für öffentliche Repos frei, sonst zählen sie zehnfach. Der Cargo-Cache
eines Tag-Laufs gilt nur für diesen Tag. Warm baut ein Release nur, wenn vorher ein Lauf von `main` den
Cache gefüllt hat.

**Probelauf ohne Release:** „Run workflow“ mit `tag` = `main` lädt nichts hoch, ZIP und Prüfsumme
liegen 14 Tage als Artefakt `RiverSim-macos-arm64` am Lauf. Der Schritt „Rauchtest Vorführung
(nicht blockierend)“ darf rot sein: Ob die Apple-Silicon-VM von GitHub wgpu ein Metal-Gerät gibt,
ist nicht zugesagt. Ein Vorab-Release dagegen ist öffentlich und benachrichtigt Watcher.
Danach Release UND Tag löschen (`git push origin :refs/tags/<tag>`), sonst baut derselbe Tag wieder den
alten Stand.

## Was im ZIP liegt

```
RiverSim.app/
  Contents/
    Info.plist            Version aus dem Tag, Bundle-ID io.github.fruitseller.riversim, ab macOS 13
    MacOS/
      RiverSim            das Spiel (cargo build --release --locked -p game --features bridge)
    Frameworks/           libRiverSimBridge.dylib, die Simulation (Swift), @rpath-verdrahtet
    Resources/
      shaders/            Kopie von experiments/river-renderer/shaders/
      materials/          scan_albedo.png, scan_normal.png, MANIFEST.md (CC0, Herkunft dort)
      paths/              Kamerafahrten (Kamerafahrten für `rr path`)
      LICENSE, NOTICE, THIRD-PARTY-LICENSES.txt
```

Alles ist ad hoc signiert (`codesign --sign -`), nicht notarisiert. Die
Prüfsumme prüft man nach dem Herunterladen mit:

```sh
shasum -a 256 -c RiverSim-v0.3.0-macos-arm64.zip.sha256
```

Bedienung: **Doppelklick** erzeugt die Insel zu Seed 1337 (Ladebild rund 10 s, beim allerersten Start rund 30 s) und
startet das Spiel. Die Tasten zeigt `H` im Spiel, sie stehen auch in `crates/game/README.md`. Weitere
Aufrufe:

```sh
RiverSim.app/Contents/MacOS/RiverSim --help
```

**Verteilt wird nur das ZIP aus CI.** Ein lokal gepacktes Bundle enthält Pfade aus dem
Home-Verzeichnis dessen, der es gebaut hat, und ist nur zum eigenen Ausprobieren da.

## Drittlizenzen

`THIRD-PARTY-LICENSES.txt` nennt die eingebundenen Rust-Crates samt Lizenztexten und ist
eingecheckt. `scripts/package-macos.sh` vergleicht sie mit `cargo tree` und bricht ab, wenn
eine Bibliothek fehlt; der Runner braucht dafür kein weiteres Werkzeug. Nach einer Änderung
an den Abhängigkeiten neu erzeugen, sie gilt auch für Windows (`cargo-about` 0.9.3, Regeln in `about.toml`, Vorlage
`about.hbs`), aus `experiments/river-renderer/`:

```sh
cargo about generate --locked -m crates/game/Cargo.toml --features bridge \
    about.hbs -o THIRD-PARTY-LICENSES.txt
```

## Öffnen ohne Notarisierung (Gatekeeper)

Es gibt kein bezahltes Apple-Entwicklerkonto, und es soll keins geben. Damit
kann die App nicht notarisiert werden, und macOS blockiert sie beim ersten
Start, weil der Browser die Datei als „aus dem Internet geladen“ markiert
(Attribut `com.apple.quarantine`). Das ist kein Defekt der App, sondern die
erwartete Reaktion auf jede nicht notarisierte Software. Die Ad-hoc-Signatur
ändert daran nichts; sie ist nur nötig, weil Apple Silicon unsignierten Code
gar nicht startet.

Wer der Quelle vertraut (Prüfsumme vergleichen!), hat zwei Wege:

**A. Über die Systemeinstellungen** (macOS 15 und neuer; der frühere Weg
„Rechtsklick → Öffnen“ wirkt dort nicht mehr):

1. ZIP entpacken, `RiverSim.app` z. B. nach `Programme` ziehen.
2. Doppelklick. macOS meldet, die App sei nicht geöffnet worden bzw. könne
   nicht auf Schadsoftware geprüft werden → **Fertig** (nicht „In den
   Papierkorb“).
3. **Systemeinstellungen → Datenschutz & Sicherheit**, ganz unten steht
   „RiverSim wurde blockiert …“ → **Trotzdem öffnen**, mit Passwort bzw.
   Touch ID bestätigen.
4. Beim nächsten Doppelklick noch einmal **Öffnen** bestätigen. Danach startet
   sie normal.

Unter macOS 13/14 genügt meist **Rechtsklick (Ctrl-Klick) → Öffnen → Öffnen**.

**B. Im Terminal** die Markierung entfernen (gleiche Wirkung, ohne Dialoge):

```sh
xattr -dr com.apple.quarantine /Applications/RiverSim.app
```

Ehrlich gesagt: beide Wege schalten die Prüfung für DIESE App ab. Sie
ersetzen keine Notarisierung, die Apple-seitig einen Schadsoftware-Scan und
eine widerrufbare Entwickler-Identität bedeutet. Jede neue Version muss man
erneut freigeben. Wird die Meldung „ist beschädigt und kann nicht geöffnet
werden“ angezeigt, ist meist die Signatur kaputt (z. B. ZIP mit einem Werkzeug
entpackt, das erweiterte Attribute verliert); dann mit dem Finder (Doppelklick
auf das ZIP) entpacken und `codesign --verify --deep --strict RiverSim.app`
prüfen.

## Eingabeüberwachung

Steckt in einem Controller auch eine Tastatur (vermutlich beim Xbox Elite Series 2 über Bluetooth) oder in einer
Tastatur ein Joystick, fragt macOS beim Start oder beim Verbinden, ob RiverSim Tasten mitlesen darf. Ohne Freigabe liest
das Spiel dieses Gerät nicht, und war es beim Start schon da, auch keinen anderen Controller. Es sagt das im Bild.
**Systemeinstellungen → Datenschutz & Sicherheit → Eingabeüberwachung** → RiverSim erlauben, neu starten. Wegen der
Ad-hoc-Signatur gilt die Freigabe vermutlich nur für diese eine Version. Beides ist aus den Quellen von Apple und
`gilrs` gelesen, nicht am Gerät geprüft.

## Verschiebbare Ressourcen

Alle Ordner sucht EIN Helfer, `crates/renderer/src/resources.rs`: **Umgebungsvariable →
Bundle (`<exe>/../Resources/<name>`) → neben dem Binary → Quellbaum
(`CARGO_MANIFEST_DIR`, für Entwickler)**. Geprüft per Test am Ordnerbaum und im
Release-Lauf am Bundle (Rauchtest Vorführung).

| Was | Variable | Bundle | Quellbaum |
| --- | --- | --- | --- |
| Shader | `RR_SHADERS` (`rr --shaders` geht vor) | `Resources/shaders` | `shaders/` |
| Material-Scans | `RR_MATERIALS` | `Resources/materials` | `assets/materials/` |
| Kamerafahrten nach Namen | `RR_PATHS` | `Resources/paths` | `paths/` |
| Schreib-Cache (flora, lithos; 56 MB) | `RR_CACHE` | nie im Bundle | `~/Library/Caches/io.github.fruitseller.riversim/`, Linux `$XDG_CACHE_HOME` bzw. `~/.cache`, Windows `%LOCALAPPDATA%` |

Der Cache liegt damit je Nutzer, nicht je Checkout: Zwei Checkouts mit
verschiedenen Quellen von `flora`, `lithos` oder `bake` rechnen ihn sich gegenseitig neu.
Wer das vermeiden will, setzt `RR_CACHE=target/cache`. `rr` und die Renderer-Tests
suchen wie das Spiel. `rc` und die übrigen Tests lesen aus dem Quellbaum.

## Swift-Brücke

Der Workflow baut die Brücke VOR `cargo` mit dem Swift aus Xcode des Runners
(`swift build -c release --package-path simbridge`) und setzt
`SIMBRIDGE_LIB_DIR` auf `simbridge/.build/release`; damit nimmt
`crates/simbridge/build.rs` die fertige Bibliothek. `package-macos.sh` nimmt
alle `lib*.dylib` von dort (oder die per `--dylib` genannten) nach
`Contents/Frameworks`, setzt ihre Install-Namen auf `@rpath/<name>`, biegt die
Verweise des Spiels darauf um und ergänzt `@executable_path/../Frameworks` als
rpath. Es bricht ab, wenn das Spiel oder eine Bibliothek an einem Pfad außerhalb von
System und Bundle hängt. Die Swift-Laufzeit liegt im System (Mindestversion macOS 13) und
wird nicht mitgeliefert.

## Windows

Ein Paket für Windows 11 (x64) baut `.github/workflows/windows.yml`, von Hand gestartet oder bei einem PR, der den
Windows-Bau anfasst. Es liegt 14 Tage als Artefakt `RiverSim-windows-x64` am Lauf und hängt an keinem Release.
`scripts/package-windows.py` packt den Ordner `RiverSim/`:

```
RiverSim.exe              das Spiel
RiverSimBridge.dll        die Simulation
swift*.dll, Foundation*.dll, _FoundationICU.dll, dispatch.dll, BlocksRuntime.dll
                          die Swift-Laufzeit, soweit das Spiel sie lädt (aus den Importtabellen gelesen)
shaders/, materials/, paths/
LICENSE, NOTICE, THIRD-PARTY-LICENSES.txt, SWIFT-RUNTIME-LICENSES.txt, LIESMICH.txt
```

- **Nicht dabei ist die Visual-C++-Laufzeit** (`vcruntime140.dll`, `msvcp140.dll`), die die Swift-Laufzeit braucht: Sie
  steht unter einer Lizenz von Microsoft. `LIESMICH.txt` nennt das Redistributable als Voraussetzung.
- `SWIFT-RUNTIME-LICENSES.txt` gilt für die Swift-Version aus dem Workflow. Wer sie anhebt, holt `LICENSE.txt` aus
  `swiftlang/swift` und `NOTICE.txt` aus `swiftlang/swift-foundation` neu, dazu `LICENSE` der ICU-Version aus
  `swiftlang/swift-foundation-icu` (`uvernum.h`).
- Das Programm ist nicht signiert, SmartScreen warnt. Smart App Control kann es sperren.

## Lokal paketieren

```sh
cd experiments/river-renderer
cargo build --release --locked -p game --features bridge
scripts/package-macos.sh --version v0.0.0-lokal     # → dist/
```

`dist/` ist gitignoriert; jeder Lauf ersetzt Bundle, ZIP und Prüfsumme dort.
