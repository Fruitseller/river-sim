extends SceneTree
## Headless-Wächter für die Fluss-Ribbons (Issue #31) — GPU-frei ausführbar mit:
##   godot --headless --path game --script res://tests/river_ribbons.gd
## Prüft den GDExtension-Vertrag des Ribbon-Pfads — seit Issue #214 alles über
## den Frame (`SimNode.renderFrame`, derselbe Weg wie `Main.gd`). Nur, was
## erst die Brücke zeigen kann (Issue #258):
##  - der Frame liefert vollständige, gleich lange Band- und Korridor-Puffer
##    (Verts/Colors/UVs/UV2s/Flows/Profile, Indizes im Bereich, Band-Anfänge
##    stimmig, bekannte Typen), mit Signal (Höhen nicht flach, Lauf-Größen
##    nicht null, Breite variiert, Fluss-Bänder erreichen Strahler-Ordnung 3)
##  - Dirty-Vertrag über die Brücke: der erste Frame baut die Bänder, nach
##    einem Sim-Schritt baut der nächste wieder (Migration bewegt die
##    Zentrumslinien)
##  - der Frame-Bau ändert die Sim-Physik nicht (Höhen bit-gleich vor/nach)
## Die GEOMETRIE prüfen die Swift-Wächter gegen den echten Renderer, ohne
## GDScript-Nachbau:
##  - Bandkanten im Gelände oder auf dem Wasserspiegel, Alpha längs
##    kohärent, Breite ∝ Abfluss, Strahler-Anschluss:
##    `WaterRendererTests.testRibbonMeshIsPODDeterministicAndPhysicsNeutral`
##    (Kalibrierwelt); Kanten, versunkene Mitten und Alpha-Sprung auf der
##    Welt der Brücke (`SimConfig.production`, wie dieses Skript sie bisher
##    prüfte): `WaterRendererTests.testProductionWorldRibbonsHoldGeometryAndHandover`
##  - Wasserlinie schwebt nicht, Bandmitte versinkt nicht:
##    `RibbonFloatTests.testRibbonWaterlineDoesNotFloat`
##  - Korridor-Geometrie: `RiverCorridorTests`
##  - Dirty-Vertrag und Determinismus am Renderer: `RenderStateTests`,
##    `RenderFrameTests`
## Exit-Code != 0 bei Fehler.

const BuildStamp = preload("res://scripts/BuildStamp.gd")
const Main = preload("res://scripts/Main.gd")

## Monotone Uhr der Drosseln: aufsteigend, damit kein Deckel einen Frame schluckt.
var now := 0.0

# Vertragswerte aus SimCore/WaterRender.swift (dort begründet), über die
# Brücke geholt (Gruppe `water_contract` des Kalibrier-Registers, Issue #213)
# statt als eigene Konstanten kopiert; die Paarung Name ↔ Konstante pinnt
# SimCoreTests/CalibrationRegistryTests.swift ausführbar.
var kind_river: float
var kind_delta: float
var kind_oxbow: float
var kind_delta_lo: float
var min_rank: float

var done := false

func _process(_delta: float) -> bool:
	if done:
		return true
	done = true
	_run()
	return true

func _run() -> void:
	if not ClassDB.class_exists("SimNode"):
		push_error("FAIL: SimNode nicht registriert (Projekt importiert? godot --headless --path game --import)")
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
	kind_delta_lo = contract["ribbonDeltaLo"]
	min_rank = contract["ribbonMinimumRank"]

	# Mäander brauchen etwas Laufzeit, bis Kanäle getraced und migriert sind.
	sim.step(4000.0)

	# Dirty-Vertrag: vor dem ersten Build ist das Delta „riesig" (kein
	# Vergleichsstand) — der erste Frame MUSS die Bänder bauen.
	now += 1.0
	var frame: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, now)
	if not frame.has("ribbons"):
		push_error("FAIL: erster Frame baut die Bänder nicht (Delta-Meldung versagt)")
		quit(1)
		return
	print("delta_initial=", "rebuild")

	# Physik-Neutralität: der Frame-Bau darf die Höhen nicht anfassen. (Ob der
	# zweite Frame dabei neu baut, sagt er nicht — ein laufender Übergang darf
	# weiterbauen; die Delta-0-Seite des Vertrags pins der direkte Renderer-Test
	# `RenderStateTests` am `RiverRibbonRenderer`.)
	var h_before: PackedFloat32Array = sim.heights()
	now += 1.0
	sim.renderFrame(Main.FRAME_SETTLED, now)
	var h_after: PackedFloat32Array = sim.heights()
	if h_before != h_after:
		push_error("FAIL: der Frame verändert die Sim-Höhen")
		quit(1)
		return

	var verts: PackedVector3Array = frame["ribbon_verts"]
	var cols: PackedColorArray = frame["ribbon_colors"]
	var uvs: PackedVector2Array = frame["ribbon_uvs"]
	var idx: PackedInt32Array = frame["ribbon_indices"]
	print("verts=", verts.size(), " indices=", idx.size())
	if verts.size() < 4:
		push_error("FAIL: keine Ribbon-Geometrie nach 4000 Jahren")
		quit(1)
		return
	var uv2s: PackedVector2Array = frame["ribbon_uv2s"]
	if cols.size() != verts.size() or uvs.size() != verts.size() or uv2s.size() != verts.size():
		push_error("FAIL: Puffer-Längen inkonsistent (verts=%d cols=%d uvs=%d uv2s=%d)"
			% [verts.size(), cols.size(), uvs.size(), uv2s.size()])
		quit(1)
		return
	# Lauf-Größen je Vertex (`RibbonMesh.flows`, CUSTOM0 in water.gdshader):
	# vier Floats je Vertex, Kolk/Riffel, Weißwasser und Gefälle in 0 … 1,
	# Breite ≥ 0; auf Flüssen nicht überall null (Marshalling, Review Neon
	# Nr. 7). Die Verteilung selbst prüft SimCoreTests/RibbonFlowTests.
	if not frame.has("ribbon_flows"):
		push_error("FAIL: Frame ohne ribbon_flows")
		quit(1)
		return
	var flows: PackedFloat32Array = frame["ribbon_flows"]
	if flows.size() != 4 * verts.size():
		push_error("FAIL: ribbon_flows hat %d Werte, erwartet 4 × %d" % [flows.size(), verts.size()])
		quit(1)
		return
	var flow_sum := Vector4.ZERO
	for v in verts.size():
		for c in 3:
			if flows[4 * v + c] < 0.0 or flows[4 * v + c] > 1.0:
				push_error("FAIL: ribbon_flows[%d][%d] = %f außerhalb 0 … 1" % [v, c, flows[4 * v + c]])
				quit(1)
				return
		if flows[4 * v + 3] < 0.0:
			push_error("FAIL: ribbon_flows[%d].w = %f < 0" % [v, flows[4 * v + 3]])
			quit(1)
			return
		flow_sum += Vector4(flows[4 * v], flows[4 * v + 1], flows[4 * v + 2], flows[4 * v + 3])
	if flow_sum.x <= 0.0 or flow_sum.z <= 0.0 or flow_sum.w <= 0.0:
		push_error("FAIL: ribbon_flows trägt keine Lauf-Größen (Summe %s)" % flow_sum)
		quit(1)
		return
	# Korridor (Look E, #239): `ribbon_profile` je Band-Vertex (CUSTOM1 in
	# water.gdshader) und Ufer/Bett als eigenes Mesh (`corridor_*`,
	# RiverCorridor.gd). Geometrie-Verträge prüft SimCoreTests/RiverCorridorTests;
	# hier, dass das Marshalling vollständig und in sich stimmig ankommt.
	var corridor_err := _check_corridor(frame, verts.size())
	if corridor_err != "":
		push_error("FAIL: " + corridor_err)
		quit(1)
		return
	if idx.size() % 3 != 0:
		push_error("FAIL: Index-Puffer ist kein Dreiecks-Vielfaches")
		quit(1)
		return
	var vmax := 0
	for i in idx:
		vmax = maxi(vmax, i)
	if vmax >= verts.size():
		push_error("FAIL: Index zeigt hinter das Vertex-Ende")
		quit(1)
		return

	# Band-Anfänge: aufsteigend, gerade (Kantenpaare), innerhalb des Puffers;
	# jedes Band trägt einen bekannten Typ im UV2.x-Kanal.
	var starts: PackedInt32Array = frame["ribbon_strip_starts"]
	var strip_err := _check_strips(starts, uv2s, verts.size())
	if strip_err != "":
		push_error("FAIL: " + strip_err)
		quit(1)
		return
	# Nicht-null-Signal: die Höhen kommen endlich und nicht flachgedrückt an
	# (ein auf 0 marshalltes Band hätte überall dieselbe Höhe). WO die Kanten
	# liegen, prüft SimCoreTests (Kopfkommentar).
	var y_min := INF
	var y_max := -INF
	for v in verts:
		if not (is_finite(v.x) and is_finite(v.y) and is_finite(v.z)):
			push_error("FAIL: Band-Vertex nicht endlich: %s" % v)
			quit(1)
			return
		y_min = minf(y_min, v.y)
		y_max = maxf(y_max, v.y)
	print("y_min=", y_min, " y_max=", y_max)
	if y_max - y_min <= 0.0:
		push_error("FAIL: alle Band-Vertices auf derselben Höhe %f" % y_min)
		quit(1)
		return

	# Fluss-Bänder: jedes erreicht Strahler-Ordnung 3 (min_rank, Historie:
	# WaterRender.ribbonMinimumRank; die Rangstufe reist in COLOR.b), und die
	# Querbreite (Kantenpaar-Abstand) VARIIERT mit dem Abfluss — ein
	# konstantes Band wäre das alte 1-Zellen-Deckel-Verhalten. Delta-Arme und
	# Altarme (Issue #34) haben weder eigene Strahler-Ordnung noch
	# Abfluss-Breite und werden übersprungen.
	var river_strips := 0
	var wmin := INF
	var wmax := 0.0
	for s in starts.size():
		var from: int = starts[s]
		var to: int = (starts[s + 1] if s + 1 < starts.size() else verts.size())
		if uv2s[from].x > kind_delta_lo:
			continue
		river_strips += 1
		var strip_max_rank := 0.0
		for a in range(from, to, 2):
			strip_max_rank = maxf(strip_max_rank, cols[a].b)
			var w := Vector2(verts[a].x, verts[a].z).distance_to(Vector2(verts[a + 1].x, verts[a + 1].z))
			wmin = minf(wmin, w)
			wmax = maxf(wmax, w)
		if strip_max_rank < min_rank:
			push_error("FAIL: Ribbon ohne Strahler-3-Anschluss emittiert")
			quit(1)
			return
	print("fluss_bänder=", river_strips, " width_min=", wmin, " width_max=", wmax)
	if river_strips < 1:
		push_error("FAIL: keine Fluss-Bänder emittiert")
		quit(1)
		return
	if wmax <= 0.0 or wmax / maxf(wmin, 1e-6) < 1.5:
		push_error("FAIL: Bandbreite variiert nicht mit dem Abfluss (min=%f max=%f)" % [wmin, wmax])
		quit(1)
		return

	# … und nach einem Sim-Schritt baut der nächste Frame wieder (Mäander
	# migrieren, das Delta übersteigt die Rebuild-Schwelle).
	sim.step(1000.0)
	now += 1.0
	var d2: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, now)
	print("delta_after_step=", "rebuild" if d2.has("ribbons") else "still")
	if not d2.has("ribbons"):
		push_error("FAIL: Migration meldet kein Delta")
		quit(1)
		return

	print("RIVER_RIBBONS_OK")
	quit(0)

## Band-Anfänge aus dem Frame: leere Meldung = stimmig.
func _check_strips(starts: PackedInt32Array, uv2s: PackedVector2Array, vert_count: int) -> String:
	if starts.is_empty():
		return "Frame ohne Band-Anfänge"
	if starts[0] != 0:
		return "erstes Band beginnt bei %d statt 0" % starts[0]
	for s in starts.size():
		var from: int = starts[s]
		var to: int = (starts[s + 1] if s + 1 < starts.size() else vert_count)
		if from % 2 != 0 or to <= from or to > vert_count:
			return "Band %d hat ungültige Spanne %d … %d (Vertices %d)" % [s, from, to, vert_count]
		var kind: float = uv2s[from].x
		if kind != kind_river and kind != kind_delta and kind != kind_oxbow:
			return "Band %d trägt unbekannten Typ %f in UV2.x" % [s, kind]
	return ""

## Korridor-Puffer aus dem Frame (Look E, #239): leere Meldung = stimmig.
func _check_corridor(frame: Dictionary, ribbon_verts: int) -> String:
	for key in ["ribbon_profile", "corridor_verts", "corridor_normals", "corridor_colors",
			"corridor_uvs", "corridor_uv2s", "corridor_custom", "corridor_indices"]:
		if not frame.has(key):
			return "Frame ohne " + key
	var profile: PackedFloat32Array = frame["ribbon_profile"]
	if profile.size() != 4 * ribbon_verts:
		return "ribbon_profile hat %d Werte, erwartet 4 × %d" % [profile.size(), ribbon_verts]
	var cv: PackedVector3Array = frame["corridor_verts"]
	if cv.size() < 3:
		return "kein Korridor-Mesh nach 4000 Jahren"
	var sizes := [(frame["corridor_normals"] as PackedVector3Array).size(),
		(frame["corridor_colors"] as PackedColorArray).size(),
		(frame["corridor_uvs"] as PackedVector2Array).size(),
		(frame["corridor_uv2s"] as PackedVector2Array).size(),
		(frame["corridor_custom"] as PackedFloat32Array).size() / 4]
	for size in sizes:
		if size != cv.size():
			return "Korridor-Puffer ungleich lang (%s gegen %d Vertices)" % [str(sizes), cv.size()]
	var ci: PackedInt32Array = frame["corridor_indices"]
	if ci.size() % 3 != 0:
		return "Korridor-Indizes kein Dreiecks-Vielfaches"
	for i in ci:
		if i < 0 or i >= cv.size():
			return "Korridor-Index %d außerhalb" % i
	var with_corridor := 0
	for v in ribbon_verts:
		if profile[4 * v] > 0.0:
			with_corridor += 1
	if with_corridor == 0:
		return "kein Band-Vertex trägt einen Korridor"
	print("corridor_verts=", cv.size(), " band_vertices_mit_korridor=", with_corridor)
	return ""
