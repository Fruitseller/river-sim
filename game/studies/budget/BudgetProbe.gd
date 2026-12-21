extends "res://scripts/Main.gd"
## Messbühne für #235 (Bildzeit-Budget): Wohin geht die Bildzeit?
## Schaltet im SELBEN Prozess blockweise zwischen Zuständen um (Reihenfolge je
## Runde gedreht, Runde 0 wärmt nur) und misst je Bild den Abstand der
## gezeichneten Bilder (Vsync und Bildraten-Deckel aus). Kein Produktionsweg.
## Messreihe und Aufruf: docs/perf-measurements.md § V. GPU-Zeitstempel je
## Pass gibt es unter Metal nicht (viewport_get_measured_render_time_gpu
## liefert 0), deshalb Zerlegung durch Abschalten.
##
##   RS_PROBE_STATES  Komma-Liste der Zustände (Standard "base,noshadow").
##                    Ein Zustand ist eine Folge von Schaltern, z. B.
##                    "native-noshadow": noshadow, noterrain, noclouds,
##                    noocean, noriver, nodetail, nomaterial, nocanopy,
##                    nomsaa, nossao, nofog, notrees (Einzelbäume
##                    ausgeblendet, der Platzierungs-Pass läuft weiter),
##                    nodof, novalleyfog, nospray, nocorridor,
##                    nosunbake (Geländeschatten aus den Kaskaden statt
##                    aus der Schattenkarte, scripts/SunBake.gd), notreecast
##                    (Bäume werfen keinen Schatten), nomist (Hangnebel,
##                    #341), d1 (alle Kacheln Dichte 1 statt Dichte nach
##                    Abstand, #341); noshadow schaltet
##                    Kaskaden UND Schattenkarte ab,
##                    native (Skalierung 1),
##                    scale50/scale67 (bilinear), mfxs67/mfxt67/fsr167/fsr267
##                    (Verfahren + Prozent), grid360 (halbes PlaneMesh, nur
##                    alter Stand), tilesNN (Kacheln im alten Stand), am,
##                    rev…, …tight (Diagnose der Dreiecks-Reihenfolge).
##   RS_PROBE_ROUNDS  gezählte Runden (Standard 6)
##   RS_PROBE_FIXED   Zustände in fester Reihenfolge statt je Runde gedreht
##                    (für GPU-Spuren, die die Blöcke am Muster wiederfinden)
const BLOCK_FRAMES := 120
const SKIP_FRAMES := 20

var probe_states: PackedStringArray
var probe_rounds := 6
var probe_frame := -1
var probe_last := 0
var probe_data := {} # "runde:zustand" -> Bildabstände (ms)
var probe_sun: DirectionalLight3D
var probe_mesh_full: Mesh
var probe_mesh_half: Mesh
var probe_elapsed := 0.0
var probe_state := ""
## Alter Stand: das eine PlaneMesh (`terrain_mi`); neuer Stand: die Kacheln.
var probe_terrain: Node3D
var probe_defaults := {}
var probe_tiles := {} # Gitterabstände je Kachel -> TerrainTiles
var probe_mesh_am: ArrayMesh
var probe_mesh_rev: ArrayMesh
var probe_lod_off := false

func _ready() -> void:
	super._ready()
	if sim == null:
		get_tree().quit(1)
		return
	probe_states = OS.get_environment("RS_PROBE_STATES").split(",", false) \
		if OS.has_environment("RS_PROBE_STATES") else PackedStringArray(["base", "noshadow"])
	if OS.has_environment("RS_PROBE_ROUNDS"):
		probe_rounds = maxi(1, int(OS.get_environment("RS_PROBE_ROUNDS")))
	for c in get_children():
		if c is DirectionalLight3D:
			probe_sun = c
		if c is CanvasLayer:
			c.visible = false
	brush_mi.visible = false
	probe_terrain = get("terrain_mi") if get("terrain_mi") != null else get("terrain_tiles")
	if probe_terrain is MeshInstance3D:
		probe_mesh_full = probe_terrain.mesh
	else:
		# Neuer Stand (Kacheln): die Diagnose-Zustände für das alte PlaneMesh
		# schalten hier nichts um und würden trotzdem eine Zahl unter ihrem
		# Namen liefern. Deshalb laut abbrechen statt still mitzählen.
		for st in probe_states:
			for only_old in ["grid360", "tiles", "am", "rev", "tight"]:
				if st.contains(only_old):
					push_error("Zustand '%s' gibt es nur im alten Stand (PlaneMesh)" % st)
					get_tree().quit(1)
					return
	active_fps_cap = 0
	var vp := get_viewport()
	probe_defaults = {"mode": vp.scaling_3d_mode, "scale": vp.scaling_3d_scale, "msaa": vp.msaa_3d}
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	RenderingServer.frame_post_draw.connect(_probe_drawn)
	print("PROBE ", JSON.stringify({"viewport": str(get_viewport().size),
		"quality": render_quality, "terrain_grid": terrain_grid, "states": probe_states,
		"target": str(cam_target), "distance": cam_dist, "yaw": cam_yaw, "pitch": cam_pitch}))

func _process(delta: float) -> void:
	last_activity_msec = Time.get_ticks_msec()
	probe_elapsed += delta
	super._process(delta)

func _update_camera() -> void:
	if probe_lod_off:
		var keep: int = terrain_tiles.lod_fine_texels
		terrain_tiles.lod_fine_texels = 0
		super._update_camera()
		terrain_tiles.lod_fine_texels = keep
	else:
		super._update_camera()

func _probe_set(state: String) -> void:
	probe_state = state
	var vp := get_viewport()
	probe_sun.shadow_enabled = not state.contains("noshadow")
	# Schatten-Reichweite "shdNNN" (Welteinheiten, sonst 420) und Atlas 4096 ("atl4k").
	var sd := state.find("shd")
	probe_sun.directional_shadow_max_distance = float(state.substr(sd + 3, 3).to_int()) if sd >= 0 else 420.0
	RenderingServer.directional_shadow_atlas_set_size(4096 if state.contains("atl4k") else 8192, true)
	# "noshadow" heißt ganz ohne Sonnenschatten, also auch ohne Schattenkarte.
	var bake_on := not (state.contains("nosunbake") or state.contains("noshadow"))
	if sun_bake != null and sun_bake.enabled != bake_on:
		sun_bake.set_enabled(bake_on)
	vp.scaling_3d_mode = probe_defaults["mode"]
	vp.scaling_3d_scale = probe_defaults["scale"]
	if state.contains("native"):
		vp.scaling_3d_scale = 1.0
	if state.contains("scale50"):
		vp.scaling_3d_mode = Viewport.SCALING_3D_MODE_BILINEAR
		vp.scaling_3d_scale = 0.5
	elif state.contains("scale67"):
		vp.scaling_3d_mode = Viewport.SCALING_3D_MODE_BILINEAR
		vp.scaling_3d_scale = 0.67
	for m in [["mfxs", Viewport.SCALING_3D_MODE_METALFX_SPATIAL], ["mfxt", Viewport.SCALING_3D_MODE_METALFX_TEMPORAL],
			["fsr2", Viewport.SCALING_3D_MODE_FSR2], ["fsr1", Viewport.SCALING_3D_MODE_FSR]]:
		var at := state.find(m[0])
		if at >= 0:
			vp.scaling_3d_mode = m[1]
			vp.scaling_3d_scale = int(state.substr(at + 4, 2)) / 100.0
	probe_terrain.visible = not state.contains("noterrain")
	cloud_bodies.visible = not state.contains("noclouds")
	water_mi.visible = not state.contains("noocean")
	if river_mi != null:
		river_mi.visible = not state.contains("noriver")
	terrain_mat.set_shader_parameter("detail_enabled", not state.contains("nodetail"))
	terrain_mat.set_shader_parameter("material_enabled", not state.contains("nomaterial"))
	terrain_mat.set_shader_parameter("canopy_enabled", not state.contains("nocanopy"))
	vp.msaa_3d = Viewport.MSAA_DISABLED if state.contains("nomsaa") else probe_defaults["msaa"]
	var env: Environment = get_world_3d().environment if get_world_3d().environment != null else null
	for c in get_children():
		if c is WorldEnvironment:
			env = c.environment
	if env != null:
		env.ssao_enabled = not state.contains("nossao")
		env.fog_enabled = not state.contains("nofog")
	# Lagen, die nach #235 dazukamen (#236 Bäume, #237 Tiefenschärfe und
	# Talnebel, #239 Ufer, #293 Gischt).
	if atmosphere != null:
		var atmo := Atmosphere.enabled(render_quality)
		if atmosphere.fog != null:
			atmosphere.fog.visible = atmo and not state.contains("novalleyfog")
		atmosphere.attrs.dof_blur_near_enabled = atmo and not state.contains("nodof")
		atmosphere.attrs.dof_blur_far_enabled = atmo and not state.contains("nodof")
	if forest_trees != null:
		# Die Baumlisten sind RenderingServer-Instanzen, keine Kinder des Nodes:
		# `visible` am Node erreicht sie nicht. Liste 3 wirft nur Schatten.
		for i in forest_trees.lists.size():
			RenderingServer.instance_set_visible(forest_trees.lists[i]["inst"],
				not state.contains("notrees") and not (i == 3 and state.contains("notreecast")))
	if spray != null and spray.mmi != null:
		spray.mmi.visible = not state.contains("nospray")
	if atmosphere != null and atmosphere.mist != null:
		atmosphere.mist.visible = Atmosphere.enabled(render_quality) and not state.contains("nomist")
	if terrain_tiles != null and terrain_tiles.lod_fine_texels > 0:
		# Dichte 1 überall (#341): Abstands-Dichte aus, Kacheln zurückbauen.
		probe_lod_off = state.contains("d1")
		if probe_lod_off:
			for t in terrain_tiles.instances.size():
				terrain_tiles.set_density(t, 1)
		else:
			# Alle Kacheln sofort auf ihre Dichte, nicht eine je Bild.
			terrain_tiles.update_lod(cam.global_position, vp.get_visible_rect().size.y
				* vp.scaling_3d_scale / (2.0 * tan(deg_to_rad(cam.fov) * 0.5)), _ground_y, 1000)
			var hist := [0, 0, 0, 0, 0]
			for t in terrain_tiles.instances.size():
				hist[terrain_tiles.density(t)] += 1
			print("PROBE_DENSITY %s d1/d2/d4 = %d/%d/%d" % [state, hist[1], hist[2], hist[4]])
	if corridor != null:
		# Über die Render-Lage statt `visible`: die ausblendende Fassung
		# (prev_mi) schaltet ihr `visible` im Zeitraffer selbst.
		for inst in [corridor.mi, corridor.wet_mi, corridor.prev_mi]:
			if inst != null:
				inst.layers = 0 if state.contains("nocorridor") else 1
	# Im alten Stand (PlaneMesh) dieselben Kacheln im SELBEN Prozess: "tilesNN"
	# (NN Gitterabstände je Kachel), "am" = PlaneMesh als ArrayMesh.
	if probe_mesh_full != null:
		var tq := state.find("tiles")
		# Schlüssel: Kachelgröße.
		var key := state.substr(tq + 5, 3).to_int()
		for k in probe_tiles:
			probe_tiles[k].visible = tq >= 0 and k == key
		if tq >= 0:
			var q := state.substr(tq + 5, 3).to_int()
			if not probe_tiles.has(key):
				var tt: Node3D = load("res://scripts/TerrainTiles.gd").new()
				tt.tile_quads = q
				add_child(tt)
				tt.build(world_size, terrain_grid, terrain_mat, -3.5, hscale + 3.5)
				probe_tiles[key] = tt
			var q2 := key
			probe_tiles[q2].visible = true
			probe_terrain.visible = false
		if state.contains("am") and probe_mesh_am == null:
			probe_mesh_am = ArrayMesh.new()
			probe_mesh_am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, probe_mesh_full.get_mesh_arrays())
	if probe_mesh_full != null and state.contains("rev") and probe_mesh_rev == null:
		# Kachel-Mesh (eine Kachel) mit umgekehrter Vertex-Reihenfolge wie PlaneMesh.
		var tt: Node3D = load("res://scripts/TerrainTiles.gd").new()
		tt.tile_quads = 720
		add_child(tt)
		tt.build(world_size, terrain_grid, terrain_mat, -3.5, hscale + 3.5)
		var arr: Array = tt.instances[0].mesh.surface_get_arrays(0)
		var v: PackedVector3Array = arr[Mesh.ARRAY_VERTEX]
		var nv := v.size()
		var v2 := PackedVector3Array(); v2.resize(nv)
		for i in nv:
			v2[i] = v[nv - 1 - i]
		var ix: PackedInt32Array = arr[Mesh.ARRAY_INDEX]
		if state.contains("tri"):
			# nur die Reihenfolge der Dreiecke umdrehen, Vertices bleiben
			var t2 := PackedInt32Array(); t2.resize(ix.size())
			var nt := ix.size() / 3
			for t in nt:
				for c in 3:
					t2[t * 3 + c] = ix[(nt - 1 - t) * 3 + c]
			ix = t2
			v2 = v
		elif state.contains("uvt"):
			v2 = v
			var uv := PackedVector2Array(); uv.resize(nv)
			var tg := PackedFloat32Array(); tg.resize(nv * 4)
			for i in nv:
				tg[i * 4] = 1.0
				tg[i * 4 + 3] = 1.0
			arr[Mesh.ARRAY_TEX_UV] = uv
			arr[Mesh.ARRAY_TANGENT] = tg
		else:
			for i in ix.size():
				ix[i] = nv - 1 - ix[i]
		arr[Mesh.ARRAY_VERTEX] = v2
		arr[Mesh.ARRAY_INDEX] = ix
		probe_mesh_rev = ArrayMesh.new()
		probe_mesh_rev.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arr)
		tt.queue_free()
	if probe_mesh_full != null:
		probe_terrain.extra_cull_margin = 0.0 if state.contains("tight") else 1000.0
		if probe_mesh_am != null:
			probe_mesh_am.custom_aabb = AABB(Vector3(-world_size / 2, -3.5, -world_size / 2),
				Vector3(world_size, hscale + 7.0, world_size)) if state.contains("tight") else AABB()
		if probe_mesh_rev != null:
			probe_mesh_rev.custom_aabb = AABB(Vector3(-world_size / 2, -3.5, -world_size / 2),
				Vector3(world_size, hscale + 7.0, world_size)) if state.contains("tight") else AABB()
	if probe_mesh_full == null:
		pass
	elif state.contains("rev"):
		probe_terrain.mesh = probe_mesh_rev
	elif state.contains("am"):
		probe_terrain.mesh = probe_mesh_am
	elif state.contains("grid360"):
		if probe_mesh_half == null:
			var pm := PlaneMesh.new()
			pm.size = Vector2(world_size, world_size)
			pm.subdivide_width = terrain_grid / 2 - 2
			pm.subdivide_depth = terrain_grid / 2 - 2
			probe_mesh_half = pm
		probe_terrain.mesh = probe_mesh_half
	else:
		probe_terrain.mesh = probe_mesh_full

@warning_ignore("integer_division")
func _probe_drawn() -> void:
	var now := Time.get_ticks_usec()
	if probe_elapsed < 3.0:
		probe_last = now
		return
	probe_frame += 1
	var block := probe_frame / BLOCK_FRAMES
	var in_block := probe_frame % BLOCK_FRAMES
	var n := probe_states.size()
	var round_index := block / n
	var state: String = probe_states[block % n if OS.has_environment("RS_PROBE_FIXED")
		else (block % n + round_index) % n]
	if in_block == 0:
		_probe_set(state)
	elif in_block >= SKIP_FRAMES and round_index > 0:
		var key := "%d:%s" % [round_index, state]
		if not probe_data.has(key):
			probe_data[key] = []
		probe_data[key].append((now - probe_last) / 1000.0)
	probe_last = now
	if round_index > probe_rounds:
		RenderingServer.frame_post_draw.disconnect(_probe_drawn)
		_probe_report()
		get_tree().quit()

@warning_ignore("integer_division")
static func _med(values: Array) -> float:
	var s := values.duplicate()
	s.sort()
	return s[s.size() / 2] if s.size() > 0 else -1.0

static func _p95(values: Array) -> float:
	var s := values.duplicate()
	s.sort()
	return s[int((s.size() - 1) * 0.95)] if s.size() > 0 else -1.0

func _probe_report() -> void:
	var out := {}
	for state in probe_states:
		var dt_meds := []
		var dt_p95s := []
		for r in range(1, probe_rounds + 1):
			var d: Array = probe_data.get("%d:%s" % [r, state], [])
			dt_meds.append(_med(d))
			dt_p95s.append(_p95(d))
		out[state] = {"frame_ms": snappedf(_med(dt_meds), 0.01), "frame_p95_ms": snappedf(_med(dt_p95s), 0.01),
			"rounds_ms": dt_meds}
	print("PROBE_RESULT ", JSON.stringify({"viewport": str(get_viewport().size), "rounds": probe_rounds,
		"states": out}))
