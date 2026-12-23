# Release: RiverSim für macOS (Apple Silicon)

Eine Version entsteht NUR, wenn der Eigner auf GitHub ein Release veröffentlicht
(oder den Workflow von Hand startet), nie bei einem Push. Workflow:
`.github/workflows/release.yml`, Paketierung: `scripts/package-macos.sh`.

Stand Dezember 2026: Workflow und Paketierung sind hier nur unter Linux geprüft
(Syntax, `actionlint`, `shellcheck`, Bundle-Struktur mit `--layout-only`). Ein
echter Lauf auf macOS steht noch aus, s. § Erster Probelauf.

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
6. Unter **Actions → Release** läuft der Job `macos-arm64` (Kaltbau geschätzt
   10–20 min, nicht gemessen). Am Ende hängen am Release:
   - `RiverSim-v0.3.0-macos-arm64.zip`
   - `RiverSim-v0.3.0-macos-arm64.zip.sha256`
7. Schlägt der Lauf fehl, bleibt das Release ohne Dateien stehen. Nach der
   Korrektur: **Actions → Release → Run workflow**, `tag` = `v0.3.0`. Der Lauf
   ersetzt vorhandene Dateien gleichen Namens (`--clobber`). Achtung: er baut den
   Stand des TAGS, eine Korrektur auf `main` braucht also einen neuen Tag.

Den Workflow per Hand starten geht erst, wenn `release.yml` auf dem
Standard-Branch liegt (GitHub zeigt „Run workflow“ nur dann).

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
an den Abhängigkeiten neu erzeugen (`cargo-about` 0.9.3, Regeln in `about.toml`, Vorlage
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

## Erster Probelauf (gefahrlos)

Reihenfolge mit dem geringsten Risiko:

1. **Ohne Release, nur Artefakt:** nachdem `release.yml` auf `main` liegt,
   **Actions → Release → Run workflow**, `tag` = `main` (Branch-Namen gehen auch).
   Weil es kein Release „main“ gibt, lädt der Lauf nichts hoch; ZIP, Prüfsumme
   und ggf. das Offscreen-Bild liegen 14 Tage als Workflow-Artefakt
   `RiverSim-macos-arm64` am Lauf. Herunterladen, Gatekeeper-Weg oben
   durchspielen, Doppelklick testen.
2. **Vorab-Release auf einem Test-Tag:** Release mit Tag z. B. `v0.0.1-test`,
   **Set as a pre-release** angekreuzt, veröffentlichen. Prüft den echten
   Auslöser und das Hochladen.
3. Danach Release UND Tag wieder löschen (Release-Seite → Delete; Tag unter
   **Tags** oder `git push origin :refs/tags/v0.0.1-test`).

Risiken: Das Repo ist öffentlich, ein Vorab-Release (auch ein Test) ist für
alle sichtbar und lädt Watcher per Benachrichtigung ein; es erscheint nicht
als „Latest“. Ein gelöschter Tag kann in fremden Klonen weiterleben. Der Lauf
kostet macOS-Runner-Minuten (für öffentliche Repos frei, sonst Faktor 10 auf
das Kontingent). Der Cargo-Cache eines Tag-Laufs gilt nur für diesen Tag, der
erste Release-Lauf ist also immer ein Kaltbau. Der Rauchtest „Offscreen-Bild“
darf rot sein, ohne dass der Job fehlschlägt: ob die Apple-Silicon-VM von
GitHub wgpu ein Metal-Gerät gibt, ist nicht zugesagt (Ergebnis in der
Zusammenfassung des Laufs).

## Verschiebbare Ressourcen

Alle Ordner sucht EIN Helfer, `crates/renderer/src/resources.rs`: **Umgebungsvariable →
Bundle (`<exe>/../Resources/<name>`) → neben dem Binary → Quellbaum
(`CARGO_MANIFEST_DIR`, für Entwickler)**. Geprüft per Test am Ordnerbaum, noch nicht
an einem fertigen Bundle.

| Was | Variable | Bundle | Quellbaum |
| --- | --- | --- | --- |
| Shader | `RR_SHADERS` (`rr --shaders` geht vor) | `Resources/shaders` | `shaders/` |
| Material-Scans | `RR_MATERIALS` | `Resources/materials` | `game/assets/materials/` |
| Kamerafahrten nach Namen | `RR_PATHS` | `Resources/paths` | `paths/` |
| Schreib-Cache (flora, lithos; 66 MB) | `RR_CACHE` | nie im Bundle | `~/Library/Caches/io.github.fruitseller.riversim/`, Linux `$XDG_CACHE_HOME` bzw. `~/.cache` |

Der Cache liegt damit je Nutzer und nicht mehr je Checkout: Zwei Checkouts mit
verschiedenen Quellen von `flora` oder `lithos` rechnen ihn sich gegenseitig neu.
Wer das vermeiden will, setzt `RR_CACHE=target/cache`.

Weiter offen:

| Stelle | braucht heute | Vorschlag |
| --- | --- | --- |
| `crates/viewer/src/lock.rs` | `/tmp/rr-schwer.lock`, Netzteil-Pflicht für `shot`, `path`, `bench` … | gilt nur für die Messwerkzeuge in `rr`; das Spiel (`crates/game`) kennt keine Sperre |
| `crates/viewer/src/path.rs`, `steady.rs` | `ffmpeg`/`ffprobe` aus dem `PATH` | nur Entwicklerbefehle; Meldung mit Hinweis oder `RR_FFMPEG` |
| `crates/columns/src/main.rs` (`rc`, Säulenwelt) | `shaders/columns/` relativ zum Crate | erst wenn `rc` ausgeliefert wird |

Nur Tests und Entwickler-Werkzeuge, bleiben am Quellbaum (kein Handlungsbedarf):
`crates/viewer/src/path.rs:509` (Test), `crates/scene/src/floodplain/tests.rs:763`, `:796`,
`crates/columns/src/render.rs:639` (Test), `crates/flora/src/bin/flora-preview.rs:614`,
`crates/lithos/src/bin/lithos-preview.rs:958`, `crates/*/build.rs` (Quellen-Hash zur
Bauzeit, nicht zur Laufzeit).

## Swift-Brücke

Liegt `experiments/river-renderer/simbridge/Package.swift` im gebauten Stand,
baut der Workflow sie VOR `cargo` mit dem Swift aus Xcode des Runners
(`swift build -c release --package-path simbridge`) und setzt
`SIMBRIDGE_LIB_DIR` auf `simbridge/.build/release`. `package-macos.sh` nimmt
alle `lib*.dylib` von dort (oder die per `--dylib` genannten) nach
`Contents/Frameworks`, setzt ihre Install-Namen auf `@rpath/<name>`, biegt die
Verweise in `rr` darauf um und ergänzt `@executable_path/../Frameworks` als
rpath. Es bricht ab, wenn `rr` oder eine Bibliothek an einem Pfad außerhalb von
System und Bundle hängt. Die Swift-Laufzeit liegt im System (Mindestversion macOS 13) und
wird nicht mitgeliefert.

Abzustimmen mit der Brücke, sobald sie da ist: wie `crates/simbridge` die
Bibliothek beim Linken findet (Name der Variable im Workflow) und ob die
Bibliothek weitere SwiftPM-Dylibs nachzieht (die Prüfung oben meldet das).

## Lokal paketieren

```sh
cd experiments/river-renderer
cargo build --release --locked -p game --features bridge
scripts/package-macos.sh --version v0.0.0-lokal     # → dist/
```

`dist/` ist gitignoriert; jeder Lauf ersetzt Bundle, ZIP und Prüfsumme dort.
