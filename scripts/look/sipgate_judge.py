#!/usr/bin/env python3
"""Ein Bewerter-Urteil direkt über die sipgate-API (#341).

    scripts/look/sipgate_judge.py <modell> <prompt-datei> <ausgabe> <bild1> <bild2> <bild3>

Schickt den Prompt und die drei Bilder (Referenz, X, Y) als eine Nachricht an
den OpenAI-kompatiblen Endpunkt des sipgate Coding Gateway und schreibt die
Antwort nach <ausgabe>. Ersetzt für `judge.sh` den Weg über `opencode run`:
dessen Hintergrunddienst lag bei mehreren parallelen Bewertungen gemessen bei
~200 % CPU und ~12 GB Speicher, und das Modell rechnete dort mit Werkzeugen
Pixelstatistiken aus, statt nur hinzusehen. Hier gibt es keine Werkzeuge.

Schlüssel aus ~/.secrets/sipgate-key (wie in der opencode-Konfiguration).
HTTP 5xx und Abbrüche werden mit wachsender Pause wiederholt; bleibt es beim
Fehler, steht er in <ausgabe> und `auswertung.py` wertet den Lauf als
„kein Urteil“.
"""

import base64
import http.client
import io
import json
import os
import sys
import time
import urllib.error
import urllib.request

from PIL import Image

URL = "https://coding-gateway.tools.sipgate.net/v1/chat/completions"
VERSUCHE = 4
# Längste Bildkante. Das Gateway lehnt größere Anfragen mit
# „500 ext_proc failed“ ab: drei Bilder mit 2048 px (zusammen ~3,5 MB)
# scheiterten jedes Mal, mit 1536 px (~1,2 MB) kam das Urteil in 8 s
# (gemessen 2026-12-21). Das war der Großteil der „Ausfälle“ des Bewerters.
KANTE = 1536


def bild(pfad):
    im = Image.open(pfad).convert("RGB")
    im.thumbnail((KANTE, KANTE), Image.LANCZOS)
    puffer = io.BytesIO()
    im.save(puffer, "JPEG", quality=88)
    return {"type": "image_url",
            "image_url": {"url": "data:image/jpeg;base64," + base64.b64encode(puffer.getvalue()).decode()}}


def main():
    modell, prompt_datei, ausgabe, *bilder = sys.argv[1:]
    with open(prompt_datei, encoding="utf-8") as fh:
        prompt = fh.read()
    with open(os.path.expanduser("~/.secrets/sipgate-key"), encoding="utf-8") as fh:
        schluessel = fh.read().strip()
    inhalt = [{"type": "text", "text": prompt}] + [bild(b) for b in bilder]
    daten = json.dumps({"model": modell, "max_tokens": 16000, "reasoning_effort": "high",
                        "messages": [{"role": "user", "content": inhalt}]}).encode()
    fehler = ""
    for versuch in range(VERSUCHE):
        anfrage = urllib.request.Request(URL, data=daten, headers={
            "Authorization": "Bearer " + schluessel, "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(anfrage, timeout=600) as antwort:
                d = json.load(antwort)
            text = (d.get("choices") or [{}])[0].get("message", {}).get("content") or ""
            if text.strip():
                with open(ausgabe, "w", encoding="utf-8") as fh:
                    fh.write(text.rstrip() + "\n")
                return 0
            fehler = "leere Antwort: " + json.dumps(d)[:500]
        except urllib.error.HTTPError as e:
            fehler = "HTTP %d: %s" % (e.code, e.read()[:300].decode(errors="replace"))
            if e.code < 500 and e.code != 429:
                break
        except (urllib.error.URLError, TimeoutError, ConnectionError,
                http.client.HTTPException) as e:
            fehler = "Verbindung: %s" % e
        except ValueError as e:  # HTTP 200 ohne gültiges JSON
            fehler = "Antwort kein JSON: %s" % e
        if versuch + 1 < VERSUCHE:
            time.sleep(min(10 * 2 ** versuch, 120))
    with open(ausgabe, "w", encoding="utf-8") as fh:
        fh.write("FEHLER " + fehler + "\n")
    return 1


if __name__ == "__main__":
    sys.exit(main())
