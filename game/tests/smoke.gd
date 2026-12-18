extends SceneTree
## Headless-Smoke-Test der GDExtension — GPU-frei ausführbar mit:
##   godot --headless --path game --script res://tests/smoke.gd
## Prüft: Library aktuell (Build-Stempel), SimNode registriert, Felder haben n*n
## Einträge, step() verändert das Terrain, Jahr läuft, der Pinsel hebt an.
## Exit-Code != 0 bei Fehler.

const BuildStamp = preload("res://scripts/BuildStamp.gd")
const Main = preload("res://scripts/Main.gd")

var done := false

func _process(_delta: float) -> bool:
	if done:
		return true
	done = true
	_run()
	return true

func _run() -> void:
	if not ClassDB.class_exists("SimNode"):
		# Häufigste Ursache in einem frischen Arbeitsverzeichnis: Godot lädt
		# GDExtensions NUR aus `.godot/extension_list.cfg`, und die entsteht erst
		# beim Projekt-Import. `game/.godot/` ist gitignoriert, also fehlt sie in
		# jedem neuen Klon/Worktree — die Library selbst ist dann völlig in
		# Ordnung. Ohne diesen Hinweis zeigt die Meldung auf die falsche Stelle.
		if not FileAccess.file_exists("res://.godot/extension_list.cfg"):
			push_error("FAIL: Projekt nicht importiert (res://.godot/extension_list.cfg "
				+ "fehlt) — GDExtension wurde nie geladen. Einmalig ausführen: "
				+ "godot --headless --path game --import")
		else:
			push_error("FAIL: SimNode nicht registriert")
		quit(1)
		return
	var sim: Object = ClassDB.instantiate("SimNode")

	# Zuerst prüfen, ob die geladene Library zum Quellstand passt: alles danach
	# testet sonst eine alte .so, und Fehlschläge sind dann irreführend
	# (historisch: "Nonexistent function brush" nach vergessenem Rebuild).
	if not BuildStamp.check(sim):
		quit(1)
		return

	var n: int = sim.gridSize()
	var h0: PackedFloat32Array = sim.heights()
	print("grid=", n, " sea=", sim.seaLevel(), " heights_len=", h0.size())
	if h0.size() != n * n:
		push_error("FAIL: heights-Länge %d != %d" % [h0.size(), n * n])
		quit(1)
		return

	# Render-Vertrag: Makrofarbe und Materialgewichte sind je ein RGBA8-Texel
	# pro Sim-Zelle. Ein fehlender Kanal würde erst als schwarzes Terrain auf der
	# GPU auffallen; deshalb Größe und tatsächliches Materialsignal hier prüfen.
	# Seit Issue #214 über den Frame (derselbe Weg wie Main.gd).
	var frame: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, 1.0)
	var color_bytes: PackedByteArray = frame["color"]
	var surface_bytes: PackedByteArray = frame["surface"]
	if color_bytes.size() != n * n * 4 or surface_bytes.size() != n * n * 4:
		push_error("FAIL: Terrain-Materialpuffer haben nicht n*n*4 Bytes")
		quit(1)
		return
	var material_signal := false
	for o in range(0, surface_bytes.size(), 4):
		if surface_bytes[o] > 0 or surface_bytes[o + 1] > 0 or surface_bytes[o + 2] > 0:
			material_signal = true
			break
	if not material_signal:
		push_error("FAIL: Terrain-Materialpuffer enthält keine Oberflächengewichte")
		quit(1)
		return

	sim.step(10000.0)
	var h1: PackedFloat32Array = sim.heights()
	var diff := 0.0
	for i in range(h1.size()):
		diff += absf(h1[i] - h0[i])
	print("year=", sim.currentYear(), " erosion_change_sum=", diff)
	if sim.currentYear() < 9999.0 or diff <= 0.0:
		push_error("FAIL: step() ohne Wirkung")
		quit(1)
		return

	# Welt-Formung über das Werkzeug: Zentrum anheben. Seit Issue #214 gibt es
	# keinen eigenen sculpt-Callable mehr (das Spiel hebt über den Pinsel);
	# das Werkzeug `raise` (`BrushTool.raise`) fährt auf Swift-Seite denselben
	# `terrain.sculpt(dir: 1)`-Weg. Das Verhalten von sculpt selbst pins
	# WorldSessionTests headless an der Sitzung.
	var before: PackedFloat32Array = sim.heights()
	var c := (n / 2) * n + (n / 2)
	for k in range(50):
		sim.brush(Main.tool_mode("raise"), float(n) / 2.0, float(n) / 2.0, 12.0, 1.0, 0.0)
	sim.recomputeFlow()
	var after: PackedFloat32Array = sim.heights()
	print("sculpt_delta_center=", after[c] - before[c])
	if after[c] - before[c] <= 0.0:
		push_error("FAIL: Heben wirkt nicht am Zentrum")
		quit(1)
		return

	# Brush-Werkzeuge (Modi aus Main.TOOLS): Spitzhacke senkt, Einebnen
	# zieht zur Zielhöhe, Glätten reduziert die lokale Rauheit.
	var cx := float(n) / 2.0
	before = sim.heights()
	for k in range(30):
		sim.brush(Main.tool_mode("pickaxe"), cx, cx, 8.0, 1.0, 0.0)
	after = sim.heights()
	print("pickaxe_delta_center=", after[c] - before[c])
	if after[c] - before[c] >= 0.0:
		push_error("FAIL: Spitzhacke senkt nicht ab")
		quit(1)
		return

	var target := after[c] + 0.1
	for k in range(200):
		sim.brush(Main.tool_mode("flatten"), cx, cx, 8.0, 2.0, target)
	after = sim.heights()
	print("flatten_dist_to_target=", absf(after[c] - target))
	if absf(after[c] - target) > 0.02:
		push_error("FAIL: Einebnen erreicht die Zielhöhe nicht")
		quit(1)
		return

	for k in range(20):
		sim.brush(Main.tool_mode("roughen"), cx, cx, 10.0, 1.0, 0.0)
	var rough: PackedFloat32Array = sim.heights()
	var vr_before := _local_roughness(rough, n, c)
	for k in range(60):
		sim.brush(Main.tool_mode("smooth"), cx, cx, 10.0, 2.0, 0.0)
	var smoothed: PackedFloat32Array = sim.heights()
	var vr_after := _local_roughness(smoothed, n, c)
	print("roughness_before=", vr_before, " after_smooth=", vr_after)
	if vr_after >= vr_before:
		push_error("FAIL: Glätten reduziert die Rauheit nicht")
		quit(1)
		return

	# Speichern/Laden über die Brücke (Issue #8). Die Bit-Identität des
	# Weiterlaufs prüft SimCore (`WorldSnapshotTests`); hier geht es um den
	# GDExtension-Vertrag: Datei entsteht, Zustand kommt zurück, eine Datei mit
	# fremder Formatversion wird ABGELEHNT, ohne die laufende Welt anzutasten.
	var save_path := "user://tests/smoke.%s" % sim.worldFileExtension()
	var abs_save := ProjectSettings.globalize_path(save_path)
	var saved_year: float = sim.currentYear()
	var saved_sum := _height_sum(sim.heights())
	var save_err: String = sim.saveWorld(abs_save)
	if not save_err.is_empty():
		push_error("FAIL: saveWorld: %s" % save_err)
		quit(1)
		return
	var bytes: int = sim.lastWorldFileBytes()
	print("world_saved_bytes=", bytes, " grid_from_file=", sim.worldFileGridSize(abs_save),
		" world_from_file=", sim.worldFileWorldSize(abs_save))
	if bytes <= 0 or not FileAccess.file_exists(save_path):
		push_error("FAIL: Welt-Datei fehlt")
		quit(1)
		return
	# Die Vorprüfung der Geometrie liest Kopf + Config, nicht die Felder — beide
	# Werte müssen zur laufenden Welt passen.
	if sim.worldFileGridSize(abs_save) != n:
		push_error("FAIL: Gitterauflösung der Datei stimmt nicht")
		quit(1)
		return
	if not is_equal_approx(sim.worldFileWorldSize(abs_save), sim.worldSize()):
		push_error("FAIL: Weltgröße der Datei stimmt nicht")
		quit(1)
		return
	if not _check_geometry_guard(n, sim.worldSize()):
		quit(1)
		return
	if not _check_sculpt_owns_clock():
		quit(1)
		return
	if not _check_background_step(sim, abs_save):
		quit(1)
		return

	sim.step(500.0) # Welt verändern, damit das Laden etwas zurückholen MUSS
	var load_err: String = sim.loadWorld(abs_save)
	if not load_err.is_empty():
		push_error("FAIL: loadWorld: %s" % load_err)
		quit(1)
		return
	var loaded_sum := _height_sum(sim.heights())
	print("year_after_load=", sim.currentYear(), " height_sum_delta=", loaded_sum - saved_sum)
	if absf(sim.currentYear() - saved_year) > 0.0 or loaded_sum != saved_sum:
		push_error("FAIL: geladener Zustand weicht vom gespeicherten ab")
		quit(1)
		return

	# Datei auf eine andere Formatversion umbiegen (Byte 8..11 = 0) → muss
	# abgelehnt werden, statt falsch geladen zu werden.
	var raw := FileAccess.get_file_as_bytes(save_path)
	for i in range(8, 12):
		raw[i] = 0
	var old_path := "user://tests/smoke_v0.%s" % sim.worldFileExtension()
	var f := FileAccess.open(old_path, FileAccess.WRITE)
	f.store_buffer(raw)
	f.close()
	var reject: String = sim.loadWorld(ProjectSettings.globalize_path(old_path))
	print("old_version_error=", reject)
	if reject.is_empty() or not reject.contains("Version"):
		push_error("FAIL: alte Formatversion wurde nicht abgelehnt")
		quit(1)
		return
	if absf(sim.currentYear() - saved_year) > 0.0:
		push_error("FAIL: abgelehntes Laden hat die Welt verändert")
		quit(1)
		return
	DirAccess.remove_absolute(ProjectSettings.globalize_path(save_path))
	DirAccess.remove_absolute(ProjectSettings.globalize_path(old_path))

	print("SMOKE_OK")
	quit(0)

## Prüft die Geometrie-Sperre der UI (`Main.gd._world_geometry_mismatch`): eine
## Welt-Datei darf nur geladen werden, wenn AUFLÖSUNG UND WELTGRÖSSE zur
## laufenden Sitzung passen — sonst liefe die Simulation in anderen
## Weltkoordinaten als Darstellung, Kamera und Werkzeuge. Die Funktion ist reine
## Entscheidungslogik und deshalb ohne Szene/Renderer prüfbar: das Skript wird
## instanziiert, aber nie in den Baum gehängt (kein `_ready`).
func _check_geometry_guard(n: int, world: float) -> bool:
	var main: Node = load("res://scripts/Main.gd").new()
	main.N = n
	main.world_size = world
	var ok := true
	if not (main._world_geometry_mismatch(n, world) as String).is_empty():
		push_error("FAIL: passende Geometrie wurde abgelehnt")
		ok = false
	if (main._world_geometry_mismatch(n / 2, world) as String).is_empty():
		push_error("FAIL: abweichende Gitterauflösung wurde NICHT abgelehnt")
		ok = false
	if (main._world_geometry_mismatch(n, world * 0.5) as String).is_empty():
		push_error("FAIL: abweichende Weltgröße wurde NICHT abgelehnt")
		ok = false
	# −1 = Datei nicht lesbar: die Sperre schweigt, die Meldung kommt aus loadWorld.
	if not (main._world_geometry_mismatch(-1, -1.0) as String).is_empty():
		push_error("FAIL: unlesbare Datei sollte die Geometrie-Sperre nicht auslösen")
		ok = false
	print("geometry_guard_ok=", ok)
	main.free()
	return ok

## Während eines Werkzeugstrichs darf der globale Sim-Schritt nicht dieselben
## Höhen gleichzeitig weiterentwickeln. Das gewählte Tempo bleibt erhalten und
## läuft nach dem Loslassen weiter; nur die periodischen Schritte setzen aus.
func _check_sculpt_owns_clock() -> bool:
	var main: Node = load("res://scripts/Main.gd").new()
	var ok := true
	if not main._simulation_should_step(60.0, false):
		push_error("FAIL: Zeitraffer läuft ohne Werkzeug nicht")
		ok = false
	if main._simulation_should_step(60.0, true):
		push_error("FAIL: Zeitraffer konkurriert mit einem Werkzeugstrich")
		ok = false
	if main._simulation_should_step(0.0, false):
		push_error("FAIL: Pause führt einen Sim-Schritt aus")
		ok = false
	print("sculpt_owns_clock_ok=", ok)
	main.free()
	return ok

## Hintergrund-Schritt über die Brücke (docs/perf-measurements.md §L):
##  - ohne Job gibt `finishStep` nichts;
##  - ein Aufruf, der die Welt braucht, wartet den laufenden Job ab und LÄSST
##    dessen Ergebnis liegen (der Aufrufer muss es noch hochladen);
##  - ein zweiter Start, solange einer unterwegs ist, startet nichts;
##  - das Frame-Dictionary trägt Auslöser, Jahr und Höhen;
##  - Determinismus durch die Brücke: derselbe Schritt synchron (nach dem
##    Laden derselben Welt) ergibt dieselben Höhen, Seespiegel und dasselbe
##    Wasser. Die vollen Frames vergleicht SimCore (`BackgroundJobTests`).
##  - Beide Seiten starten nach `loadWorld`: `.replaced` beendet die Band-
##    Übergänge (Geisterarme, Einwachsen) — sonst erbte der Hintergrund-Schritt
##    Übergänge aus der Historie der Sitzung, die synchrone Gegenprobe nach
##    dem Laden nicht mehr hat. Die Übergänge selbst pins
##    `TimelapseTransitionTests` headless.
## Lädt am Ende die Welt aus `abs_save` zurück, der Aufrufer prüft danach das Laden.
func _check_background_step(sim: Object, abs_save: String) -> bool:
	var ok := true
	if sim.stepInFlight() or not (sim.finishStep() as Dictionary).is_empty():
		push_error("FAIL: ohne beginStep ist ein Schritt unterwegs")
		ok = false
	# Auf den GESPEICHERTEN Stand zurücksetzen: beide Seiten vergleichen dann
	# denselben Schritt ab demselben Welt- UND Render-Zustand (s. Doc oben).
	var reset: String = sim.loadWorld(abs_save)
	if not reset.is_empty():
		push_error("FAIL: loadWorld: %s" % reset)
		return false
	var year0: float = sim.currentYear()
	sim.beginStep(15.0, Main.FRAME_SETTLED, 100.0)
	if not sim.stepInFlight():
		push_error("FAIL: beginStep startet keinen Schritt")
		return false
	var live: PackedFloat32Array = sim.heights() # wartet den Job ab
	if not sim.stepInFlight():
		push_error("FAIL: ein wartender Aufruf hat das Ergebnis verworfen")
		ok = false
	print("(erwartet: ein Fehler 'beginStep: der vorige Schritt ist noch unterwegs')")
	sim.beginStep(15.0, Main.FRAME_SETTLED, 100.0)
	var frame: Dictionary = sim.finishStep()
	if sim.stepInFlight():
		push_error("FAIL: finishStep lässt den Schritt unterwegs")
		ok = false
	for key in ["trigger", "year", "heights", "water", "filled", "bands"]:
		if not frame.has(key):
			push_error("FAIL: Frame des Hintergrund-Schritts ohne Schlüssel %s" % key)
			return false
	var year: float = frame["year"]
	print("background_step_year=", year, " waited_ms=", sim.stepWaitMilliseconds())
	if year != year0 + 15.0 or sim.currentYear() != year:
		push_error("FAIL: Hintergrund-Schritt %s → %s (zweiter Start lief doch?)" % [year0, year])
		ok = false
	if (frame["heights"] as PackedByteArray) != live.to_byte_array():
		push_error("FAIL: Frame-Höhen ≠ Sim-Höhen nach dem Schritt")
		ok = false
	# Gegenprobe synchron, ab derselben Welt.
	var err: String = sim.loadWorld(abs_save)
	if not err.is_empty():
		push_error("FAIL: loadWorld: %s" % err)
		return false
	sim.step(15.0)
	var sync: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, 100.0)
	for key in ["year", "heights", "filled", "water"]:
		if sync[key] != frame[key]:
			push_error("FAIL: Hintergrund-Schritt weicht vom synchronen ab (%s)" % key)
			ok = false
	var reload: String = sim.loadWorld(abs_save)
	if not reload.is_empty():
		push_error("FAIL: loadWorld: %s" % reload)
		ok = false
	print("background_step_ok=", ok)
	return ok

## Summe der Höhen — kompakter Vergleichswert für „derselbe Zustand".
func _height_sum(h: PackedFloat32Array) -> float:
	var s := 0.0
	for v in h:
		s += v
	return s

## Mittlere absolute Nachbar-Differenz in einem 9×9-Fenster um Zelle c.
func _local_roughness(h: PackedFloat32Array, n: int, c: int) -> float:
	var ci := c % n
	var cj := c / n
	var s := 0.0
	var cnt := 0
	for j in range(cj - 4, cj + 5):
		for i in range(ci - 4, ci + 4):
			var k := j * n + i
			s += absf(h[k + 1] - h[k])
			cnt += 1
	return s / cnt
