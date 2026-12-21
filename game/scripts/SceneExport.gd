extends RefCounted
## Szenen-Export für den Rust-Renderer (Issue #344, Format `river-sim-scene`,
## Vertrag: experiments/river-renderer/docs/EXPORT_FORMAT.md).
##
##   RS_EXPORT=<ordner> RS_SHOT=<bild.png> godot --path game --maximized
##
## Nur zusammen mit `RS_SHOT`: der Export schreibt im Moment der Aufnahme den
## GEZEIGTEN Stand, also genau das Bild, das RS_SHOT speichert. Ohne den
## Schalter legt `Main.gd` dieses Objekt gar nicht an; Verhalten und Bild
## bleiben unverändert.
##
## Ein Frame (`SimNode.packFrame`) bringt nur, was neu ist. `collect` merkt
## sich deshalb je Schlüssel den zuletzt gelieferten Wert, und `write` setzt
## daraus den vollständigen Stand zusammen. Einen zusätzlichen `renderFrame`
## ruft der Export bewusst NICHT: der veränderte den Render-Zustand (Drosseln,
## EWMA des Wasserfelds, Dirty-Stand der Bänder).
##
## Kanalbelegungen stehen in `BUFFER_SPECS` und sind aus SimRender
## abgelesen (`TerrainColorRenderer.Buffers`, `WaterFieldRenderer.bytes`,
## `RibbonMesh`, `RiverCorridorMesh`, `SprayEmitter`); wer dort einen Kanal
## umwidmet, zieht die Beschreibung hier mit.

const Lighting = preload("res://scripts/Lighting.gd")
const RenderScale = preload("res://scripts/RenderScale.gd")

const FORMAT := "river-sim-scene"
const VERSION := 1
## Alle Gruppen des Kalibrier-Registers (`SimRender.CalibrationRegistry.Group`).
const CALIBRATION_GROUPS := ["water", "water_contract", "relief", "canopy", "material",
	"spray", "contract"]
## Umgebungsvariablen, die das Bild bestimmen und ins Manifest gehören.
const ENV_PREFIX := "RS_"

## Frame-Schlüssel → [dtype, Komponenten je Element (0 = Raster n×n ohne
## Komponentenachse), Beschreibung]. Raster: Form [n, n] bzw. [n, n, k],
## Zeilen j zuerst (idx = j*n + i). Meshes: Form [Anzahl, k].
const BUFFER_SPECS := {
	"heights": ["f32", -1, "Sim-Höhe je Zelle (Sim-Einheiten; Welt-Y = Wert * height_scale), R32F wie height_tex."],
	"filled": ["f32", -1, "Seespiegel je Zelle (Sim-Einheiten, Terrain.waterLevel). Wo filled > heights steht Wasser; der Terrain-Shader hebt See-Zellen auf diesen Spiegel (hf_tex)."],
	"bands": ["f32", 0, "Höhenbänder (Sim-Einheiten): [vegFull, vegNone, rockStart, rockFull, snowStart, snowFull, coniferLow, coniferHigh]; snowStart/snowFull aus dem Schneefeld (HeightBands)."],
	"water": ["u8", 4, "Raster-Wasserfeld RGBA8 (WaterFieldRenderer.bytes, nach Blur/EWMA): R Fluss-Intensität (log-skalierter, dilatierter Abfluss), G See-Gate (Komponenten-Fade, geblurt; Uferkontur/Tiefe rechnet der Shader aus filled − heights), B Fließrichtung dx (+i = +x Welt), A Fließrichtung dz (+j = +z Welt), je dir*0.5+0.5."],
	"color": ["u8", 4, "Makrofarbe RGBA8 (TerrainColorRenderer.Buffers.colors): RGB Makrofarbe (sRGB-Bytes), A Sandgewicht max(Strand, Bank), 0 = kein Sand."],
	"surface": ["u8", 4, "Materialgewichte RGBA8 (Buffers.surfaces): R Vegetation, G freier Fels, B Schnee/Eis, A Lithologie-Härte −1…+1 auf 0…1."],
	"cover": ["u8", 4, "Bodenbedeckung RGBA8 (Buffers.covers): R Schutthalde, G blankes Gletschereis als Anteil an B von surface, B Rohboden (frisch gestört), A Talboden-Wiese (Tönung)."],
	"flow": ["u8", 1, "R8 log-normierte MFD-Abflussdichte unterhalb der Wasser-Sichtbarkeit (WaterFieldRenderer.flowDetailField), moduliert die kosmetischen Erosionsrinnen (flow_tex)."],
	"protect": ["u8", 1, "R8 Schutzmaske (WaterProtectMask): 0 frei, 255 geschützt (Rasterwasser + Bandabdeckung + Saum, Bank-Sand); hält Kronendach und Relief-Verschiebung vom Wasser fern."],
	"forest": ["u8", 1, "R8 Waldmaske des Kronendachs (ForestCanopyMask): 0 kein Wald … 255 geschlossener Bestand."],
	"plume": ["f32", -1, "Sedimentfahnen-Dichte 0…1 je Meereszelle (SedimentPlume), ocean.gdshader liest sie auf niedriger Mip-Stufe."],
	"ribbon_verts": ["f32", 3, "Fluss-Band-Vertices, Welt (Godot-Achsen)."],
	"ribbon_colors": ["f32", 4, "Band COLOR: rg Fließrichtung xz (dir*0.5+0.5; exakt 0 = Stillwasser), b Strahler-Rang/6, a Deckkraft."],
	"ribbon_uvs": ["f32", 2, "Band UV: x Quer-Position 0…1, y Bogenlänge (Welt)."],
	"ribbon_uv2s": ["f32", 2, "Band UV2: x Typ (0 Fluss, 0.5 Delta-Arm, 1 Altarm; WaterRender.ribbonKind*), y signierte Bogenstärke −1…+1 (+ = Linksbogen, Prallhang bei UV.x = 0)."],
	"ribbon_flows": ["f32", 4, "Band CUSTOM0 Lauf-Größen: x Riffel (0 Kolk … 1 Riffel), y Weißwasser 0…1, z Gefälle 0…1 (WaterRender.ribbonSlopeLo/Hi), w gemalte Bandbreite (Welt)."],
	"ribbon_profile": ["f32", 4, "Band CUSTOM1 Korridor: x Korridor-Anteil 0…1, y Deckel-Höhe (Welt-Y; ohne Korridor die eigene Vertex-Höhe), z Wasser-Halbbreite (Welt), w reserviert (0)."],
	"ribbon_indices": ["i32", 3, "Band-Dreiecke (Indizes in ribbon_verts)."],
	"ribbon_strip_starts": ["i32", 1, "Vertex-Index je Band-Anfang (nur für Zählungen; das Mesh ist eine Dreiecksliste)."],
	"corridor_verts": ["f32", 3, "Korridor (Ufer und Bett unter den Bändern, RiverCorridorMesh), Vertices Welt."],
	"corridor_normals": ["f32", 3, "Korridor-Normalen, Welt."],
	"corridor_colors": ["f32", 4, "Korridor COLOR: rg Band-Tangente (*0.5+0.5), b Strahler-Rang/6, a Deckkraft."],
	"corridor_uvs": ["f32", 2, "Korridor UV: x Querlage −1…+1 (Uferkante links … rechts), y Bogenlänge (Welt)."],
	"corridor_uv2s": ["f32", 2, "Korridor UV2: x signierte Bogenstärke (wie ribbon_uv2s.y), y Gleithang-Anteil 0…1 (Kiesbank)."],
	"corridor_custom": ["f32", 4, "Korridor CUSTOM0: x Tiefe unter dem Wasserspiegel (Welt-Y, negativ über Wasser), y Deckel-Höhe (Welt-Y), z Querversatz zur Zentrumslinie (Welt, signiert), w Wasser-Halbbreite (Welt)."],
	"corridor_indices": ["i32", 3, "Korridor-Dreiecke (Indizes in corridor_verts)."],
	"spray": ["f32", 9, "Gischt-Quellen (SprayEmitter.flatten): x, y, z Wasserfläche Bandmitte an der Kante (Welt), Richtung x, Richtung z (Fallrichtung xz, Einheitsvektor), Fallhöhe (Welt-Y), Breite (Welt), Rate (Partikel/s), Deckel (Welt-Y)."],
}
## Skalare Frame-Schlüssel (ins Manifest statt in Puffer).
const SCALAR_KEYS := ["trigger", "year", "water_blend", "ribbons"]

var main: Node
var dir: String
## Schlüssel → zuletzt gelieferter Wert.
var latest := {}
## Schlüssel → Index des Frames, der ihn zuletzt brachte (Kontrolle).
var latest_frame := {}
var frames: Array = []

func _init(p_main: Node, p_dir: String) -> void:
	main = p_main
	dir = p_dir

## Aus `Main._apply_frame`: merkt sich jeden Schlüssel dieses Frames.
func collect(frame: Dictionary) -> void:
	var index := frames.size()
	frames.append({"trigger": frame.get("trigger", -1), "year": frame.get("year", 0.0),
		"keys": frame.keys()})
	for key in frame:
		latest[key] = frame[key]
		latest_frame[key] = index

## Schreibt den gezeigten Stand nach `dir`. `img` ist das RS_SHOT-Bild.
func write(img: Image) -> void:
	var err := DirAccess.make_dir_recursive_absolute(dir.path_join("buffers"))
	if err != OK:
		push_error("RS_EXPORT: Ordner %s nicht anlegbar (%d)" % [dir, err])
		return
	img.save_png(dir.path_join("godot.png"))
	var sim: Object = main.sim
	var n: int = main.N
	var manifest := {
		"format": FORMAT,
		"version": VERSION,
		"source": _source(sim),
		"world": _world(sim),
		"camera": _camera(img.get_size()),
		"light": _light(),
		"calibration": _calibration(sim),
		"frame": _frame_info(),
		"buffers": {},
		"meshes": {},
		"materials": _materials(),
	}
	var buffers: Dictionary = manifest["buffers"]
	for key in BUFFER_SPECS:
		if not latest.has(key):
			push_error("RS_EXPORT: Frame-Schlüssel '%s' kam nie an" % key)
			continue
		var spec: Array = BUFFER_SPECS[key]
		var bytes := _bytes_of(latest[key])
		var shape := _shape(spec[0], spec[1], bytes.size(), n)
		buffers[key] = _store(key, bytes, spec[0], shape, "frame", spec[2])
	for key in latest:
		if not BUFFER_SPECS.has(key) and not SCALAR_KEYS.has(key):
			push_error("RS_EXPORT: unbekannter Frame-Schlüssel '%s' (BUFFER_SPECS mitziehen)" % key)
	manifest["meshes"] = {
		"ribbons": {"attributes": {"position": "ribbon_verts", "color": "ribbon_colors",
			"uv": "ribbon_uvs", "uv2": "ribbon_uv2s", "custom0": "ribbon_flows",
			"custom1": "ribbon_profile"}, "indices": "ribbon_indices",
			"transform": _mat4(_node_transform(main.river_mi)),
			"desc": "Fluss-Bänder (water.gdshader), Dreiecksliste, Positionen schon in Welt."},
		"corridor": {"attributes": {"position": "corridor_verts", "normal": "corridor_normals",
			"color": "corridor_colors", "uv": "corridor_uvs", "uv2": "corridor_uv2s",
			"custom0": "corridor_custom"}, "indices": "corridor_indices",
			"desc": "Ufer und Bett unter den Bändern (corridor.gdshader trocken, corridor_wet.gdshader unter Wasser), Positionen in Welt."},
	}
	_amplifier(buffers, n)
	_air(buffers)
	var ext: String = sim.worldFileExtension()
	var world_path := dir.path_join("world." + ext)
	var save_err: String = sim.saveWorld(world_path)
	if save_err != "":
		push_error("RS_EXPORT: saveWorld: " + save_err)
	manifest["world"]["file"] = "world." + ext
	var f := FileAccess.open(dir.path_join("manifest.json"), FileAccess.WRITE)
	f.store_string(JSON.stringify(manifest, "  ", false, true))
	f.close()
	print("RS_EXPORT ", dir, " buffers=", buffers.size())

# ---------------------------------------------------------------- Abschnitte

func _source(sim: Object) -> Dictionary:
	var env := {}
	for key in _env_keys():
		env[key] = OS.get_environment(key)
	var repo := ProjectSettings.globalize_path("res://").path_join("..")
	var out := []
	var sha := ""
	if OS.execute("git", ["-C", repo, "rev-parse", "HEAD"], out) == 0 and out.size() > 0:
		sha = String(out[0]).strip_edges()
	var dirty := []
	OS.execute("git", ["-C", repo, "status", "--porcelain", "--untracked-files=no"], dirty)
	return {
		"git_sha": sha,
		"git_dirty": dirty.size() > 0 and String(dirty[0]).strip_edges() != "",
		"build_stamp": sim.buildStamp(),
		"godot": Engine.get_version_info()["string"],
		"rendering_driver": RenderingServer.get_current_rendering_driver_name(),
		"rendering_method": RenderingServer.get_current_rendering_method(),
		"created_utc": Time.get_datetime_string_from_system(true) + "Z",
		"env": env,
	}

## Alle gesetzten RS_*-Variablen. Godot listet die Umgebung nicht auf; die
## Namen kommen deshalb aus `env` des Betriebssystems.
func _env_keys() -> Array:
	var out := []
	var keys := []
	if OS.execute("env", [], out) == 0 and out.size() > 0:
		for line in String(out[0]).split("\n"):
			var eq := line.find("=")
			if eq > 0 and line.begins_with(ENV_PREFIX):
				keys.append(line.substr(0, eq))
	keys.sort()
	return keys

func _world(sim: Object) -> Dictionary:
	var n: int = main.N
	var ws: float = main.world_size
	return {
		"seed": main.sim_seed,
		"year": main.shown_year,
		"n": n,
		"world_size": ws,
		"sea_level": main.sea,
		"height_scale": main.hscale,
		"height_floor": sim.heightFloor(),
		"height_ceiling": sim.heightCeiling(),
		"grid_origin": [-ws * 0.5, -ws * 0.5],
		"cell": main.step,
		"axes": "godot",
		"desc": "Zelle (i, j) liegt bei x = grid_origin[0] + i*cell, z = grid_origin[1] + j*cell, cell = world_size/(n−1) (Mesh: TerrainTiles, Main.step). Als Textur ist Zelle k Texel k mit Mitte (k+½)/n (shaders/grid.gdshaderinc grid_uv). Welt-Y der Sim-Fläche = Sim-Höhe * height_scale; der Terrain-Shader zeichnet mix(heights, filled, lift)*height_scale + Relief-Verschiebung (relief_lift, Welt).",
		"terrain_grid": main.terrain_grid,
	}

func _camera(size: Vector2i) -> Dictionary:
	var cam: Camera3D = main.cam
	var vp: Viewport = main.get_viewport()
	return {
		"world_from_camera": _mat4(cam.global_transform),
		"projection": _projection(cam.get_camera_projection()),
		"fov_y_deg": cam.fov,
		"keep_aspect": "height" if cam.keep_aspect == Camera3D.KEEP_HEIGHT else "width",
		"near": cam.near, "far": cam.far,
		"viewport": [size.x, size.y],
		"visible_rect": [vp.get_visible_rect().size.x, vp.get_visible_rect().size.y],
		"window": [DisplayServer.window_get_size().x, DisplayServer.window_get_size().y],
		"screen_scale": DisplayServer.screen_get_scale(),
		"render_scale": vp.scaling_3d_scale,
		"scaling_mode": RenderScale.describe(vp, main.render_quality, size).split(" ")[-1],
		"quality": main.render_quality,
		"msaa_3d": vp.msaa_3d,
		"screen_space_aa": vp.screen_space_aa,
		"use_taa": vp.use_taa,
		"orbit": {"target": _vec(main.cam_target), "dist": main.cam_dist,
			"yaw": main.cam_yaw, "pitch": main.cam_pitch},
		"rs_shot_conditions": RenderScale.describe(vp, main.render_quality, size),
	}

func _light() -> Dictionary:
	var out := {}
	var suns := []
	for node in _all_nodes(main):
		if node is DirectionalLight3D:
			var light: DirectionalLight3D = node
			# Godot leuchtet entlang −Z der Lichtbasis: +Z zeigt ZUR Sonne.
			var to_sun := light.global_transform.basis.z.normalized()
			suns.append({"path": str(main.get_path_to(light)), "sun_direction": _vec(to_sun),
				"sun_color": _color(light.light_color), "sun_energy": light.light_energy,
				"properties": _resource_dict(light, 0)})
	if suns.size() > 0:
		out["sun_direction"] = suns[0]["sun_direction"]
		out["sun_color"] = suns[0]["sun_color"]
		out["sun_energy"] = suns[0]["sun_energy"]
	out["sun_direction_lighting_gd"] = _vec(Lighting.sun_direction())
	out["suns"] = suns
	for node in _all_nodes(main):
		if node is WorldEnvironment and node.environment != null:
			out["environment"] = _resource_dict(node.environment, 3)
			var e: Environment = node.environment
			out["ambient"] = {"source": e.ambient_light_source, "color": _color(e.ambient_light_color),
				"energy": e.ambient_light_energy, "sky_contribution": e.ambient_light_sky_contribution,
				"tonemap_mode": e.tonemap_mode, "tonemap_exposure": e.tonemap_exposure,
				"tonemap_white": e.tonemap_white}
			break
	return out

func _calibration(sim: Object) -> Dictionary:
	var out := {}
	for group in CALIBRATION_GROUPS:
		var calib: Dictionary = sim.calibration(group)
		if calib.is_empty():
			push_error("RS_EXPORT: Kalibrier-Gruppe '%s' leer" % group)
		var g := {}
		for name in calib:
			g[name] = _jsonable(calib[name], 0)
		out[group] = g
	return out

func _frame_info() -> Dictionary:
	var scalars := {}
	for key in SCALAR_KEYS:
		if latest.has(key):
			scalars[key] = latest[key]
	var src := {}
	for key in latest_frame:
		src[key] = latest_frame[key]
	return {"scalars": scalars, "frames": frames, "key_from_frame": src,
		"desc": "frames: alle in _apply_frame angekommenen Frames (Auslöser FRAME_*, Jahr, Schlüssel); key_from_frame: aus welchem Frame der exportierte Wert stammt."}

## Uniforms aller ShaderMaterials der Szene (material_override), je Material
## einmal, mit den Knoten, die es tragen. Texturen nur beschrieben.
func _materials() -> Dictionary:
	var out := {}
	for node in _all_nodes(main):
		if not node is GeometryInstance3D:
			continue
		var mat: Material = node.material_override
		if not mat is ShaderMaterial or mat.shader == null:
			continue
		var id := str(mat.get_instance_id())
		if not out.has(id):
			var params := {}
			for u in mat.shader.get_shader_uniform_list(true):
				var uname: String = u["name"]
				params[uname] = _jsonable(mat.get_shader_parameter(uname), 0)
			out[id] = {"shader": mat.shader.resource_path, "params": params, "nodes": 0,
				"first_node": str(main.get_path_to(node))}
		out[id]["nodes"] += 1
	return out

## Verfeinerte Höhe der Gelände-Verfeinerung (#238), nur Vergleichsmaterial.
func _amplifier(buffers: Dictionary, n: int) -> void:
	var amp = main.amplifier
	if amp == null or not amp.has_result():
		return
	var fine: int = n * amp.FACTOR
	var relief: PackedByteArray = amp.read_raw("relief")
	if relief.size() == fine * fine * 8:
		buffers["amplify_relief"] = _store("amplify_relief", relief, "f16", [fine, fine, 4], "godot",
			"Gelände-Verfeinerung (#238, TerrainAmplifier relief, Mip 0, %d² = %d Texel je Zelle). Kodierung wie relief_bake: R Höhenzuschlag (Welt) * relief_height_code + 0.5, GB Steigungszuschlag dh/duv * relief_slope_code + 0.5, A Rinne(−)/Rippe(+) * 0.5 + 0.5. Codes in materials (terrain.gdshader). Texel-Raster: fein-Texel t deckt (t+½)/%d der Weltkante. Gezeigter Stand nur bei relief_mix = 1 (s. amplify_state)." % [fine, amp.FACTOR, fine])
	var maps: PackedByteArray = amp.read_raw("maps")
	if maps.size() == fine * fine * 4:
		buffers["amplify_maps"] = _store("amplify_maps", maps, "u8", [fine, fine, 4], "godot",
			"Karten der Verfeinerung (amplify_tex, Mip 0): R Abtrag, G Ablagerung, B Abfluss, A Schutt, je 0…1.")
	if buffers.has("amplify_relief"):
		buffers["amplify_relief"]["state"] = {"relief_mix": main.relief_mix, "busy": amp.busy()}

## Werte des Luft-Passes (#341, AirEffect.gd), wie sie im letzten Bild an
## shaders/air/pass.glsl gingen. Nur Vergleichsmaterial.
func _air(buffers: Dictionary) -> void:
	for node in _all_nodes(main):
		if not node is WorldEnvironment or node.compositor == null:
			continue
		for effect in node.compositor.compositor_effects:
			var params = effect.get("_frame")
			if params is PackedFloat32Array and params.size() > 0:
				buffers["air_params"] = _store("air_params", params.to_byte_array(), "f32",
					[params.size()], "godot", "Luft-Pass (AirEffect.gd, %s): die Floats von `Params` in shaders/air/pass.glsl NACH cam, proj, size, wie im letzten Bild gesetzt (Belegung: Air.gd, `effect.set_frame`). Die Werte 32–33 (Wolkendrift) folgen der Laufzeit und unterscheiden sich zwischen zwei Läufen." % effect.get_script().resource_path)

# ---------------------------------------------------------------- Puffer

func _store(name: String, bytes: PackedByteArray, dtype: String, shape: Array, source: String,
		desc: String) -> Dictionary:
	var rel := "buffers/%s.bin" % name
	var f := FileAccess.open(dir.path_join(rel), FileAccess.WRITE)
	f.store_buffer(bytes)
	f.close()
	return {"file": rel, "dtype": dtype, "shape": shape, "source": source, "desc": desc}

## Form aus Komponenten und Bytezahl: -1 = Raster n×n, 0 = Vektor,
## k ≥ 1 Raster n×n×k, wenn die Zahl genau aufgeht (Overlays), sonst [Anzahl, k]
## (Meshes).
func _shape(dtype: String, comps: int, size: int, n: int) -> Array:
	var count := size / (1 if dtype == "u8" else 4)
	if comps == -1:
		return [n, n]
	if comps == 0:
		return [count]
	if count == n * n * comps:
		return [n, n] if comps == 1 else [n, n, comps]
	return [count / comps, comps] if comps > 1 else [count]

func _bytes_of(value) -> PackedByteArray:
	match typeof(value):
		TYPE_PACKED_BYTE_ARRAY:
			return value
		TYPE_PACKED_FLOAT32_ARRAY, TYPE_PACKED_INT32_ARRAY, TYPE_PACKED_VECTOR2_ARRAY, \
				TYPE_PACKED_VECTOR3_ARRAY, TYPE_PACKED_COLOR_ARRAY:
			return value.to_byte_array()
	push_error("RS_EXPORT: Typ %d nicht exportierbar" % typeof(value))
	return PackedByteArray()

# ---------------------------------------------------------------- JSON

func _all_nodes(root: Node) -> Array:
	var out := [root]
	for child in root.get_children(true):
		out.append_array(_all_nodes(child))
	return out

func _node_transform(node: Node3D) -> Transform3D:
	return node.global_transform if node != null else Transform3D.IDENTITY

## Transform3D als 4×4, spaltenweise (Spalten: Basis x, y, z, Ursprung).
func _mat4(t: Transform3D) -> Array:
	var b := t.basis
	return [b.x.x, b.x.y, b.x.z, 0.0, b.y.x, b.y.y, b.y.z, 0.0,
		b.z.x, b.z.y, b.z.z, 0.0, t.origin.x, t.origin.y, t.origin.z, 1.0]

func _projection(p: Projection) -> Array:
	return [p.x.x, p.x.y, p.x.z, p.x.w, p.y.x, p.y.y, p.y.z, p.y.w,
		p.z.x, p.z.y, p.z.z, p.z.w, p.w.x, p.w.y, p.w.z, p.w.w]

func _vec(v: Vector3) -> Array:
	return [v.x, v.y, v.z]

func _color(c: Color) -> Array:
	return [c.r, c.g, c.b, c.a]

## Gespeicherte Eigenschaften eines Objekts; Unter-Ressourcen bis `depth`.
func _resource_dict(obj: Object, depth: int) -> Dictionary:
	var out := {"class": obj.get_class()}
	if obj is Resource and obj.resource_path != "":
		out["resource_path"] = obj.resource_path
	for prop in obj.get_property_list():
		if not (prop["usage"] & PROPERTY_USAGE_STORAGE):
			continue
		var pname: String = prop["name"]
		if pname in ["script", "resource_local_to_scene", "resource_name", "resource_path"]:
			continue
		out[pname] = _jsonable(obj.get(pname), depth)
	if obj is ShaderMaterial and obj.shader != null:
		var params := {}
		for u in obj.shader.get_shader_uniform_list(true):
			params[u["name"]] = _jsonable(obj.get_shader_parameter(u["name"]), 0)
		out["shader"] = obj.shader.resource_path
		out["shader_params"] = params
	return out

func _jsonable(v, depth: int):
	match typeof(v):
		TYPE_NIL, TYPE_BOOL, TYPE_INT, TYPE_FLOAT, TYPE_STRING:
			return v
		TYPE_STRING_NAME, TYPE_NODE_PATH:
			return str(v)
		TYPE_VECTOR2, TYPE_VECTOR2I:
			return [v.x, v.y]
		TYPE_VECTOR3, TYPE_VECTOR3I:
			return [v.x, v.y, v.z]
		TYPE_VECTOR4, TYPE_VECTOR4I, TYPE_QUATERNION:
			return [v.x, v.y, v.z, v.w]
		TYPE_COLOR:
			return [v.r, v.g, v.b, v.a]
		TYPE_TRANSFORM3D:
			return _mat4(v)
		TYPE_BASIS:
			return [v.x.x, v.x.y, v.x.z, v.y.x, v.y.y, v.y.z, v.z.x, v.z.y, v.z.z]
		TYPE_PACKED_FLOAT32_ARRAY, TYPE_PACKED_INT32_ARRAY, TYPE_PACKED_FLOAT64_ARRAY:
			return Array(v) if v.size() <= 64 else {"array_len": v.size()}
		TYPE_ARRAY:
			var arr := []
			for item in v:
				arr.append(_jsonable(item, depth))
			return arr
		TYPE_DICTIONARY:
			var d := {}
			for k in v:
				d[str(k)] = _jsonable(v[k], depth)
			return d
		TYPE_OBJECT:
			if v == null:
				return null
			if v is Texture:
				var t := {"texture": v.get_class()}
				if v is Texture2D:
					t["size"] = [v.get_width(), v.get_height()]
				if v.resource_path != "":
					t["resource_path"] = v.resource_path
				return t
			if v is Resource and depth > 0:
				return _resource_dict(v, depth - 1)
			return {"object": v.get_class()}
	return str(v)
