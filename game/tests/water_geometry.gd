extends SceneTree
## Headless-Wächter für die Wasser-Geometrie (Issue #34) — GPU-frei ausführbar:
##   godot --headless --path game --script res://tests/water_geometry.gd
##
## Prüft, was von den Zusagen aus #34 erst über die Brücke sichtbar wird
## (seit Issue #258 nur noch das, ohne GDScript-Nachbau des Renderers):
##  - TYPEN: der Frame trägt Fluss-Bänder, Delta-Arme (Typ 0.5) und Altarme
##    (Typ 1.0) mit bekanntem Typ im UV2.x-Kanal; auf der Produktionswelt
##    entstehen Delta-Arme und Altarme (die Swift-Wächter rechnen auf
##    gepinnten Kalibrierwelten).
##  - ALTARME kommen mit Stillwasser-Kodierung (COLOR.rg == 0.5) und
##    Deckkraft höchstens `oxbowMaximumOpacity` an.
##  - Physik-Neutralität des Frame-Baus.
## Die GEOMETRIE der Übergabe prüfen die Swift-Wächter gegen den echten
## Renderer und sein Bauergebnis (`bandCoverage`):
##  - Mündung geschlossen (kein Spalt vor erreichbarem Wasser, Zusammenfluss
##    in das Band des Hauptlaufs) und kein doppeltes Wasser (Band-Deckkraft im
##    Raster-Seewasser):
##    `WaterRendererTests.testBuiltBandsAndRasterHandOverWithoutGapOrDoubleWater`
##    (Kalibrierwelt) und auf der Welt der Brücke ab Jahr 20.000, wie der
##    frühere Strict-Lauf dieses Skripts:
##    `WaterRendererTests.testProductionWorldRibbonsHoldGeometryAndHandover`
##  - Zubringer-Ende im Band des Hauptlaufs:
##    `RiverContinuityTests.testTributaryEndFollowsItsReceiverIntoTheMainBand`
##  - Determinismus des Band-Baus: `RenderStateTests.testRibbonBuildIsDeterministic`
##
## Zahlen werden mitgedruckt (Messprotokoll: docs/geometry-water-measurements.md).
## Exit-Code != 0 bei Fehler.

const BuildStamp = preload("res://scripts/BuildStamp.gd")
const Main = preload("res://scripts/Main.gd")

# Vertragswerte aus SimCore/WaterRender.swift (dort begründet), über die
# Brücke geholt (Gruppe `water_contract` des Kalibrier-Registers, Issue #213)
# statt als eigene Konstanten kopiert; die Paarung Name ↔ Konstante pinnt
# SimCoreTests/CalibrationRegistryTests.swift ausführbar.
var kind_river: float
var kind_delta: float
var kind_oxbow: float
var max_oxbow_opacity: float

var done := false

func _process(_delta: float) -> bool:
	if done:
		return true
	done = true
	_run()
	return true

func _run() -> void:
	if not ClassDB.class_exists("SimNode"):
		push_error("FAIL: SimNode nicht registriert (godot --headless --path game --import)")
		quit(1)
		return
	var sim: Object = ClassDB.instantiate("SimNode")
	if not BuildStamp.check(sim):
		quit(1)
		return
	var contract := Main.calibration(sim, "water_contract")
	kind_river = contract["ribbonKindRiver"]
	kind_delta = contract["ribbonKindDelta"]
	kind_oxbow = contract["ribbonKindOxbow"]
	max_oxbow_opacity = contract["oxbowMaximumOpacity"]

	# Ohne Überschreibung ist dieser Lauf der WÄCHTER (feste Welt, feste
	# Erwartungen). Mit RS_SEED/RS_STEP ist er ein MESSLAUF über eine andere Welt:
	# dann bleiben die Invarianten (bekannte Typen, Stillwasser-Kodierung)
	# scharf, aber die Existenz-Zusagen entfallen — ob eine bestimmte Welt
	# gerade Altarme trägt, ist Physik, keine Render-Eigenschaft (Seed 907
	# hat nach 60.000 Jahren keinen einzigen wassergefüllten Altarm mehr).
	var strict := true
	# Der Wächter prüft den ERSTEN Zustand ab Jahr 20.000 (jedes Jahrtausend bis
	# 80.000), der Altarm- UND Delta-Bänder trägt, statt eines festen Jahres.
	# Bis Issue #174 stand hier fest 30.000 J., gemessen auf der damaligen Welt
	# (Seed 1337: 15.000 → 0, 20.000 → 0, 25.000 → 4, 30.000 → 4, 40.000 → 1
	# Altarm-Bänder). Ob eine Welt zu einem bestimmten Jahr gerade einen jungen
	# Altarm trägt, ist Physik: mit der Großform aus #174 und der System-libm des
	# CI-Runners (Linux) traf 30.000 J. eine Lücke. Die Zusage bleibt — Altarme
	# und Deltas entstehen, und ihre Bänder halten alle Invarianten unten —,
	# nur ohne festes Datum. Jedes Jahrtausend, nicht jedes fünfte: ein Altarm-
	# Band braucht offenes Wasser im eigenen Bogen, und auf der neuen Welt sind
	# gleichzeitig nur 0–4 junge Altarme wassergefüllt (gemessen Seed 1337,
	# Jahre 20.000–80.000 in 5.000er-Schritten, macOS) — im 5.000er-Raster
	# traf der Linux-Runner keinen.
	var years := 80000.0
	if OS.has_environment("RS_STEP"):
		years = float(OS.get_environment("RS_STEP"))
		strict = false
	if OS.has_environment("RS_SEED"):
		sim.generate(int(OS.get_environment("RS_SEED")))
		strict = false
	# Der letzte Frame mit frischem Band-Bau: seit #214 gibt es keinen
	# Einzelschritt mehr — die Bänder kommen aus dem Frame (`renderFrame`,
	# FRAME_SETTLED wie Main.gd am Ende eines Sprungs). Ohne Knoten-Bewegung
	# baut der Frame nicht neu; der Mesh-Stand der Schleife bleibt dann der
	# aktuelle.
	var now := 0.0
	var banded: Dictionary = {}
	var y := 0.0
	while y < years:
		sim.step(1000.0)
		y += 1000.0
		if strict and y >= 20000.0:
			sim.recomputeFlow()
			now += 1.0
			var frame: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, now)
			if frame.has("ribbons"):
				banded = frame
			if _has_kind(banded, kind_oxbow) and _has_kind(banded, kind_delta):
				break
	years = y
	sim.recomputeFlow()
	now += 1.0
	var frame: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, now)
	if frame.has("ribbons"):
		banded = frame
	if banded.is_empty():
		push_error("FAIL: kein Frame mit Band-Bau nach %d Jahren" % int(years))
		quit(1)
		return

	var h_before: PackedFloat32Array = sim.heights()
	var t0 := Time.get_ticks_usec()
	now += 1.0
	sim.renderFrame(Main.FRAME_SETTLED, now)
	var build_ms := (Time.get_ticks_usec() - t0) / 1000.0
	if sim.heights() != h_before:
		push_error("FAIL: der Frame verändert die Sim-Höhen")
		quit(1)
		return

	var verts: PackedVector3Array = banded["ribbon_verts"]
	var cols: PackedColorArray = banded["ribbon_colors"]
	var uv2s: PackedVector2Array = banded["ribbon_uv2s"]
	var starts: PackedInt32Array = banded["ribbon_strip_starts"]
	if verts.size() < 4 or starts.size() < 1:
		push_error("FAIL: keine Wasser-Geometrie nach %d Jahren" % int(years))
		quit(1)
		return
	if uv2s.size() != verts.size():
		push_error("FAIL: UV2-Puffer (Typ-Kanal) hat die falsche Länge")
		quit(1)
		return

	# --- Zählung je Typ + Altarm-Kodierung -----------------------------------
	var strip_kind := {kind_river: 0, kind_delta: 0, kind_oxbow: 0}
	var oxbow_alpha_max := 0.0
	var oxbow_still := true
	for s in starts.size():
		var from: int = starts[s]
		var to: int = (starts[s + 1] if s + 1 < starts.size() else verts.size())
		var kind: float = uv2s[from].x
		if not strip_kind.has(kind):
			push_error("FAIL: unbekannter Band-Typ %f in UV2.x" % kind)
			quit(1)
			return
		strip_kind[kind] += 1
		for a in range(from, to, 2):
			if kind == kind_oxbow:
				oxbow_alpha_max = maxf(oxbow_alpha_max, cols[a].a)
				# Stillwasser-Kodierung: Richtung exakt 0 (COLOR.rg == 0.5).
				if absf(cols[a].r - 0.5) > 0.002 or absf(cols[a].g - 0.5) > 0.002:
					oxbow_still = false
	print("frame_ms=", build_ms, " verts=", verts.size(), " bänder=", strip_kind)
	print("oxbow_alpha_max=", oxbow_alpha_max)
	if strict and strip_kind[kind_oxbow] < 1:
		push_error("FAIL: keine Altarm-Bänder nach %d Jahren" % int(years))
		quit(1)
		return
	if not oxbow_still:
		push_error("FAIL: Altarm-Band trägt eine Fließrichtung (kein Stillwasser)")
		quit(1)
		return
	if oxbow_alpha_max > max_oxbow_opacity + 0.001:
		push_error("FAIL: Altarm-Deckkraft über dem Maximum (%f)" % oxbow_alpha_max)
		quit(1)
		return
	if strict and strip_kind[kind_delta] < 1:
		push_error("FAIL: kein einziger Delta-Arm — Mündungen ohne Auffächerung")
		quit(1)
		return

	print("WATER_GEOMETRY_OK")
	quit(0)

# Trägt der letzte Band-Bau mindestens ein Band dieses Typs? Seit #214 aus
# dem Frame (die Einzelschritt-Callables sind weg); ein Frame ohne „ribbons"
# hat nicht neu gebaut und sagt nichts.
func _has_kind(frame: Dictionary, kind: float) -> bool:
	if not frame.has("ribbons"):
		return false
	var uv2s: PackedVector2Array = frame["ribbon_uv2s"]
	var starts: PackedInt32Array = frame["ribbon_strip_starts"]
	for s in starts.size():
		if starts[s] < uv2s.size() and uv2s[starts[s]].x == kind:
			return true
	return false
