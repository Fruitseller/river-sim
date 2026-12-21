extends Node3D
## Wald aus Einzelbäumen (#236). Nimmt die Entscheidung aus #152 zurück,
## Instanzbäume abzuschaffen; das Kronendach im Terrain-Shader bleibt als
## Waldboden (`tree_instances` dort).
##
## GPU-getrieben wie die Vegetation in Horizon Zero Dawn: ein Compute-Pass
## (`tree_place.glsl`) geht jedes Bild ein festes, verwackeltes Gitter je
## Stufe um die Kamera ab, liest Höhe, Verschiebung und Waldmaske aus
## denselben Texturen wie das Terrain-Material und schreibt nur die Bäume, die
## gerade stehen und zu sehen sind, in vier indirekte MultiMeshes (Nadel-
## und Laubbaum in voller Form nah, grobe Mischform fern und nur für die
## Schattenkarte). Die CPU
## schreibt keinen Transform; sie startet den Pass mit Kamera und Blenden. Im
## Zeitraffer lädt sie weiter nur die Waldmaske hoch (Main).
##
## Warum nicht Kacheln mit festen Instanzen (der erste Wurf, gemessen in
## docs/graphics-quality.md § Einzelbäume): jede Instanz kostet dort ihren
## Vertex-Shader, auch wenn ihr Baum gerade ausgedünnt oder ohne Wald ist. In
## `nah` waren das 42 Mio. Primitive im Hauptpass für rund 20.000 sichtbare
## Bäume, mit Schatten 134 Mio. Der Compute-Pass verwirft solche Bäume, bevor
## sie gezeichnet werden, und cullt gegen das Kamera-Frustum.
##
## Kartensymbol: die Baumgröße wächst mit dem Abstand d zur Kamera,
## k(d) = K_NEAR · (d / D_NEAR)^K_EXP (1 … K_MAX). Damit der Wald gleich dicht
## wirkt, dünnt er mit 1/k^THIN_EXP aus: jeder Baum hat einen Rang und
## schrumpft weg, sobald Rang · k^THIN_EXP gegen 1 geht. Stufe L trägt die Ränge
## [2^−(L+1), 2^−L) (die letzte [0, 2^−L)) mit dem Gitterabstand
## `BASE_SPACING · 2^((L+1)/2)`; ab `level_range(L)` zeigt sie keinen Baum mehr,
## dort endet ihr Fenster.
##
## Bestandsstruktur und Offenland (#341): Lichtungen, lichte Stellen,
## ausfransende Ränder, Größenklassen (Gebüsch bis Überhälter) und Bewuchs
## außerhalb der Waldmaske rechnet derselbe Pass (s. Kopf von tree_place.glsl).
## Fürs Offenland liest er zusätzlich Materialgewichte, Makrofarbe und
## Bodenbedeckung vom Terrain-Material und die Schutzmaske von Main
## (`protect_tex`, sie hängt nicht am Terrain-Material).
##
## Ohne RenderingDevice (Compatibility-Renderer, headless) gibt es keine
## Einzelbäume: `available()` ist falsch, Main zeigt das Kronendach von #152.

const TreeMesh = preload("res://scripts/TreeMesh.gd")
const LookPreset = preload("res://scripts/LookPreset.gd")
const SHADER := "res://shaders/tree.gdshader"
## Experiment „Wald" (#341, `RS_EXPERIMENT=1`): die nahen Laubbäume als
## Krone aus Laubbüscheln (TreeMesh.build_broadleaf_clumps, tree_wood.gdshader),
## Bestandswerte in tree_place.glsl (`wood`) und Waldboden (terrain.gdshader,
## `tree_wood`). Nadelbäume, ferne Mischform und Schatten bleiben bei SHADER.
## Ohne den Schalter zeichnet alles wie zuvor.
const WOOD_SHADER := "res://shaders/tree_wood.gdshader"
const PLACE_SHADER := "res://shaders/tree_place.glsl"

const LEVELS := 7
## Mittlerer Baumabstand über alle Stufen bei k = 1, Welteinheiten (1 ≈ 100 m).
const BASE_SPACING := 0.10
## Kartensymbol: in der Nahsicht (Abstand 16) etwa maßstäblich, im Diorama
## (≈ 150) gut fünffach.
const K_NEAR := 1.2
const D_NEAR := 16.0
const K_EXP := 0.64
const K_MAX := 12.0
## Ausdünnung: Dichte ∝ 1/k^THIN_EXP (2 hielte die Deckung genau gleich,
## etwas weniger lässt die Kronen in der Ferne überlappen: geschlossener Wald).
const THIN_EXP := 1.7
const TREE_HEIGHT := 0.22
## Krone, unter der die Waldmaske tragen muss (× k × Größe), Welteinheiten;
## seit #341 relativ zur Baumhöhe auf die Kronenbreite je Klasse umgelegt.
const CROWN_REACH := 0.07
## Schwelle der Waldmaske je Baum: MASK_LO + MASK_SPREAD · Zufall.
## ENTWURF #341: der Pass liest beide nicht mehr (Dichte aus Maske, Lichtungs-
## und Randrauschen, s. tree_place.glsl); sie bleiben bis zum Aufräumen im Block.
const MASK_LO := 0.22
const MASK_SPREAD := 0.33
## Offenland: Anteil der Gitterplätze mit Baum oder Busch in Gruppen
## (außerhalb ein Siebtel davon, am Waldrand mehr).
const OPEN_DENSITY := 0.36
## Lichtungs-Rauschen (fBm 0 … 1, Mittel 0,5) unterhalb: kein Wald.
const CLEAR_CUT := 0.32
## Grundanteil Gebüsch im Bestand (das Bestandsalter verschiebt ihn ±0,25).
const SHRUB_SHARE := 0.22
## Randverwackelung: so weit verschiebt feines Rauschen die Waldmaske (±½).
const FRAY := 0.45
## Stellwerte der Landschaftsentwürfe (#341, `RS_LOOK`, scripts/LookPreset.gd)
## samt Standard; der Standard ist der Stand von Entwurf 1 und lässt jede
## Formel in tree_place.glsl unverändert. `open_density` und `clear_cut`
## überschreiben OPEN_DENSITY und CLEAR_CUT oben.
## - `conifer_shift`: verschiebt die Höhenbänder des Nadelbaum-Anteils
##   (negativ: Nadelholz reicht tiefer).
## - `forest_cloak`: Hangwald außerhalb der Waldmaske (0 = keiner, 1 = jeder
##   Hang, der ihn trägt), bis zur Steigung `forest_cloak_slope` (Welt-Y je
##   Welteinheit, 1 = 45°). `forest_cloak_flat`: Anteil davon als Auwald auf
##   flachem, bewachsenem Land (große Lichtungen und Talboden-Wiesen bleiben).
## - `canopy_close`: 0 … 1, schließt lichte Stellen im Bestand, weniger
##   Gebüsch, mehr Überhälter.
## - `tree_scale`: Baumhöhe ×. `gold_share`: Gold-Akzente ×.
## - `leaf_tone`: Helligkeit des Laubs ×. `leaf_cool`: 0 … 1, Laub zum kühlen
##   Immergrün.
## - `treeline_stunt`: 0 … 1, Krummholz (Bäume schrumpfen über der
##   Nadelwald-Obergrenze um diesen Anteil).
const LOOK_DEFAULTS := {
	"open_density": OPEN_DENSITY, "clear_cut": CLEAR_CUT, "conifer_shift": 0.0,
	"forest_cloak": 0.0, "forest_cloak_slope": 1.0, "forest_cloak_flat": 0.0, "canopy_close": 0.0,
	"tree_scale": 1.0, "gold_share": 1.0, "leaf_tone": 1.0, "leaf_cool": 0.0,
	"treeline_stunt": 0.0,
}
## Ab hier grobe Form (je Baum ±15 % gestreut).
const LOD_DIST := 45.0
## Bäume werfen Schatten bis hier (Abstand zur Kamera); Schattenwerfer
## außerhalb des Bilds bis SHADOW_MARGIN Einheiten neben dem Frustum.
const SHADOW_RANGE := 400.0
const SHADOW_MARGIN := 3.0
## Kapazität je MultiMesh (16 Floats je Baum).
const CONIFER_CAP := 65536
const BROAD_CAP := 65536
const FAR_CAP := 131072
const SHADOW_CAP := 131072

## Diese Texturen liest der Pass vom Terrain-Material (Bindungen 0 … 5).
const TEXTURES := [&"height_tex", &"height_prev_tex", &"forest_tex", &"forest_prev_tex",
	&"relief_tex", &"relief_prev_tex"]
## Offenland (#341): Bindungen 16 … 20; `protect_tex` kommt von Main.
const OPEN_TEXTURES := [&"surface_tex", &"surface_prev_tex", &"protect_tex", &"color_tex",
	&"cover_tex"]
const OPEN_BINDING := 16

var terrain_mat: ShaderMaterial
var camera: Camera3D
var world_size: float
var n: int
var hscale: float
var material: ShaderMaterial
## Experiment „Wald": Material der nahen Laubbäume (WOOD_SHADER), sonst null.
var wood_material: ShaderMaterial
## Experiment „Wald" an (s. WOOD_SHADER).
var wood := false
## LOOK_DEFAULTS mit den Werten des gewählten Entwurfs, einmal in `setup` gelesen.
var look := {}
## [Nadelbaum nah, Laubbaum nah, grob fern, Schatten]: {mm, inst, cap, mesh}
var lists: Array[Dictionary] = []
# Nur auf dem Render-Thread benutzt.
var _rd: RenderingDevice
var _shader: RID
var _pipeline: RID
var _params: RID
var _counts: RID
var _sampler: RID
var _uniform_set: RID
var _uniform_key: Array[RID] = []
## MultiMesh-RIDs für den Render-Thread, einmal in `setup` erfasst (`lists`
## leert `_exit_tree` auf dem Haupt-Thread).
var _mm_rids: Array[RID] = []
## relief_tex des letzten Bilds: tauscht Main die Backtextur, ist die neue in
## diesem Bild noch nicht gerendert (s. `_process`).
var _last_relief: RID

## Experiment „Wald" (#341): `RS_EXPERIMENT=1`.
static func experiment() -> bool:
	return OS.get_environment("RS_EXPERIMENT") == "1"

static func available() -> bool:
	return RenderingServer.get_rendering_device() != null

static func spacing(level: int) -> float:
	return BASE_SPACING * pow(2.0, (level + 1) * 0.5)

static func rank_lo(level: int) -> float:
	return 0.0 if level == LEVELS - 1 else pow(2.0, -(level + 1))

static func rank_hi(level: int) -> float:
	return pow(2.0, -level)

## Symbolfaktor, ab dem die Stufe keinen Baum mehr zeigt: Rang 2^−(L+1) ·
## k^THIN_EXP = 1. Die letzte Stufe zeigt immer welche.
static func level_k_end(level: int) -> float:
	if level == LEVELS - 1:
		return INF
	return pow(2.0, (level + 1) / THIN_EXP)

## Abstand dazu; INF, wenn die Stufe bis K_MAX Bäume zeigt.
static func level_range(level: int) -> float:
	var k := level_k_end(level)
	if k >= K_MAX:
		return INF
	return D_NEAR * pow(k / K_NEAR, 1.0 / K_EXP)

func setup(p_terrain_mat: ShaderMaterial, p_camera: Camera3D, p_world_size: float,
		p_n: int, p_hscale: float) -> void:
	terrain_mat = p_terrain_mat
	camera = p_camera
	world_size = p_world_size
	n = p_n
	hscale = p_hscale
	for key: String in LOOK_DEFAULTS:
		look[key] = float(LookPreset.value(key, LOOK_DEFAULTS[key]))
	wood = experiment()
	material = ShaderMaterial.new()
	material.shader = load(SHADER)
	if wood:
		wood_material = ShaderMaterial.new()
		wood_material.shader = load(WOOD_SHADER)
	var coarse := TreeMesh.build_shadow()
	# Nie von Godot gecullt: das Frustum prüft der Pass je Baum.
	var top := TREE_HEIGHT * 1.4 * K_MAX
	var aabb := AABB(Vector3(-world_size, -top, -world_size),
		Vector3(world_size * 2.0, hscale * 2.0 + top * 2.0, world_size * 2.0))
	var scenario := get_world_3d().scenario
	var broad := TreeMesh.build_broadleaf_clumps() if wood else TreeMesh.build_broadleaf()
	var broad_mat := wood_material if wood else material
	for spec in [[TreeMesh.build_conifer(), CONIFER_CAP, RenderingServer.SHADOW_CASTING_SETTING_OFF, material],
			[broad, BROAD_CAP, RenderingServer.SHADOW_CASTING_SETTING_OFF, broad_mat],
			[coarse, FAR_CAP, RenderingServer.SHADOW_CASTING_SETTING_OFF, material],
			[coarse, SHADOW_CAP, RenderingServer.SHADOW_CASTING_SETTING_SHADOWS_ONLY, material]]:
		var mm := RenderingServer.multimesh_create()
		# Erst allozieren, dann das Mesh: erst dann füllt Godot den
		# Kommando-Puffer ([Indexzahl, Instanzen, 0, 0, 0], gemessen 4.7.2).
		RenderingServer.multimesh_allocate_data(mm, spec[1],
			RenderingServer.MULTIMESH_TRANSFORM_3D, false, true, true)
		RenderingServer.multimesh_set_mesh(mm, (spec[0] as Mesh).get_rid())
		RenderingServer.multimesh_set_custom_aabb(mm, aabb)
		var inst := RenderingServer.instance_create2(mm, scenario)
		RenderingServer.instance_geometry_set_material_override(inst, (spec[3] as ShaderMaterial).get_rid())
		RenderingServer.instance_geometry_set_cast_shadows_setting(inst, spec[2])
		lists.append({"mm": mm, "inst": inst, "cap": spec[1], "mesh": spec[0]})
		_mm_rids.append(mm)
	RenderingServer.call_on_render_thread(_create_pipeline)
	# Der Waldboden des Terrain-Shaders folgt derselben Bestandsdichte (#341).
	terrain_mat.set_shader_parameter(&"tree_clear_cut", look["clear_cut"])
	terrain_mat.set_shader_parameter(&"tree_fray", FRAY)
	terrain_mat.set_shader_parameter(&"tree_canopy_close", look["canopy_close"])
	terrain_mat.set_shader_parameter(&"tree_cloak", look["forest_cloak"])
	terrain_mat.set_shader_parameter(&"tree_cloak_slope", look["forest_cloak_slope"])
	terrain_mat.set_shader_parameter(&"tree_cloak_flat", look["forest_cloak_flat"])
	if wood:
		terrain_mat.set_shader_parameter(&"tree_wood", true)

func _create_pipeline() -> void:
	_rd = RenderingServer.get_rendering_device()
	var file: RDShaderFile = load(PLACE_SHADER)
	_shader = _rd.shader_create_from_spirv(file.get_spirv())
	_pipeline = _rd.compute_pipeline_create(_shader)
	_params = _rd.uniform_buffer_create(params_bytes_size())
	_counts = _rd.storage_buffer_create(16)
	var ss := RDSamplerState.new()
	ss.min_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.mag_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.repeat_u = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	ss.repeat_v = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	_sampler = _rd.sampler_create(ss)

func _exit_tree() -> void:
	for l in lists:
		RenderingServer.free_rid(l["inst"])
		RenderingServer.free_rid(l["mm"])
	lists.clear()
	if _rd != null:
		RenderingServer.call_on_render_thread(_free_pipeline)

func _free_pipeline() -> void:
	# Der Uniform-Satz hängt am Shader und fällt mit ihm.
	for rid in [_pipeline, _shader, _params, _counts, _sampler]:
		if rid.is_valid():
			_rd.free_rid(rid)
	_pipeline = RID()
	_shader = RID()
	_params = RID()
	_counts = RID()
	_sampler = RID()
	_uniform_set = RID()

func _process(_delta: float) -> void:
	if OS.has_environment("RS_TREE_STATS"):
		_print_stats()
	# Angehaltener Renderloop (Leerlauf, Main): kein Bild, also auch kein
	# Pass. Sonst sammelten sich die Aufträge im nie abgeschickten Bild an.
	if lists.is_empty() or not RenderingServer.render_loop_enabled:
		return
	var tex_rids: Array[RID] = []
	for name in TEXTURES:
		var t: Texture2D = terrain_mat.get_shader_parameter(name)
		if t == null and String(name).begins_with("relief"):
			t = terrain_mat.get_shader_parameter(&"height_tex")  # Verschiebung aus
		if t == null:
			return  # vor dem ersten Frame: noch nichts zu platzieren
		tex_rids.append(t.get_rid())
	for name in OPEN_TEXTURES:
		var t: Texture2D
		if name == &"protect_tex":
			t = get_parent().get(&"protect_tex") if get_parent() != null else null
		else:
			t = terrain_mat.get_shader_parameter(name)
			if t == null and name == &"surface_prev_tex":
				t = terrain_mat.get_shader_parameter(&"surface_tex")
		if t == null:
			return
		tex_rids.append(t.get_rid())
	# Main tauscht die Backtextur der Verschiebung, und die neue rendert erst
	# NACH diesem Pass (SubViewport im selben Bild). Dann gilt hier noch der
	# zuletzt gerenderte Stand, also relief_prev_tex (Blende 0).
	var swapped := tex_rids[4] != _last_relief
	_last_relief = tex_rids[4]
	# Ohne Kronendach (Diagnose-Bühnen schalten es ab) auch keine Bäume:
	# leere Fenster, der Abschluss schreibt 0 Instanzen.
	var windows := _windows() if terrain_mat.get_shader_parameter(&"canopy_enabled") == true else []
	RenderingServer.call_on_render_thread(_dispatch.bind(_params_bytes(swapped), windows, tex_rids))

## Skalare Felder des std140-Blocks `Params` in tree_place.glsl, in
## Byte-Reihenfolge (#265); `padN` bleibt 0, danach folgen die sechs
## Frustum-Ebenen. Wächter: SimCoreTests/TreePlaceParamsTests.swift.
const PARAMS := ["eye_x", "eye_y", "eye_z", "hscale",
	"height_blend", "overlay_blend", "bake_blend", "relief_on",
	"relief_height_code", "relief_geometry_age", "sim_year", "world_size",
	"grid_n", "conifer_lo", "conifer_hi", "sea_level",
	"k_near", "d_near", "k_exp", "k_max",
	"thin_exp", "tree_height", "crown_reach", "mask_lo",
	"mask_spread", "lod_dist", "shadow_range", "shadow_margin",
	"cap_conifer", "cap_broad", "cap_far", "cap_shadow",
	"open_density", "clear_cut", "shrub_share", "fray",
	"cloak", "cloak_slope", "canopy_close", "tree_scale",
	"gold_share", "leaf_tone", "leaf_cool", "stunt",
	"cloak_flat", "wood", "pad1", "pad2"]
## Frustum-Ebenen hinter den Skalaren (`vec4 planes[6]` in tree_place.glsl).
const PLANE_COUNT := 6

## Größe des Blocks `Params` in Byte: die Skalare aus PARAMS plus die
## Frustum-Ebenen, je 4 Byte je float. Aus der Liste abgeleitet, damit kein
## zweites Abbild des Blocks übrig bleibt.
static func params_bytes_size() -> int:
	return (PARAMS.size() + PLANE_COUNT * 4) * 4

## Kamera, Blenden und Werte als std140-Block (s. `Params` im Compute-Shader).
func _params_bytes(relief_swapped := false) -> PackedByteArray:
	var eye := camera.global_position
	var m := terrain_mat
	var relief_on: bool = m.get_shader_parameter(&"relief_enabled") == true \
		and m.get_shader_parameter(&"relief_tex") != null
	var values := {
		"eye_x": eye.x, "eye_y": eye.y, "eye_z": eye.z, "hscale": hscale,
		"height_blend": _num(m, &"height_blend", 1.0), "overlay_blend": _num(m, &"overlay_blend", 1.0),
		"bake_blend": 0.0 if relief_swapped else _num(m, &"bake_blend", 1.0),
		"relief_on": 1.0 if relief_on else 0.0,
		"relief_height_code": _num(m, &"relief_height_code", 1.0),
		"relief_geometry_age": _num(m, &"relief_geometry_age", 1.0),
		"sim_year": _num(m, &"sim_year", 0.0), "world_size": world_size,
		"grid_n": float(n), "conifer_lo": _num(m, &"conifer_lo", 0.3) + look["conifer_shift"],
		"conifer_hi": _num(m, &"conifer_hi", 0.6) + look["conifer_shift"], "sea_level": _num(m, &"sea_level", 0.15),
		"k_near": K_NEAR, "d_near": D_NEAR, "k_exp": K_EXP, "k_max": K_MAX,
		"thin_exp": THIN_EXP, "tree_height": TREE_HEIGHT, "crown_reach": CROWN_REACH, "mask_lo": MASK_LO,
		"mask_spread": MASK_SPREAD, "lod_dist": LOD_DIST, "shadow_range": SHADOW_RANGE,
		"shadow_margin": SHADOW_MARGIN,
		"cap_conifer": float(CONIFER_CAP), "cap_broad": float(BROAD_CAP),
		"cap_far": float(FAR_CAP), "cap_shadow": float(SHADOW_CAP),
		"open_density": look["open_density"], "clear_cut": look["clear_cut"], "shrub_share": SHRUB_SHARE,
		"fray": FRAY,
		"cloak": look["forest_cloak"], "cloak_slope": look["forest_cloak_slope"],
		"canopy_close": look["canopy_close"], "tree_scale": look["tree_scale"],
		"gold_share": look["gold_share"], "leaf_tone": look["leaf_tone"],
		"leaf_cool": look["leaf_cool"], "stunt": look["treeline_stunt"],
		"cloak_flat": look["forest_cloak_flat"],
		"wood": 1.0 if wood else 0.0,
	}
	var f := PackedFloat32Array()
	for field: String in PARAMS:
		assert(field.begins_with("pad") or values.has(field), "tree_place.glsl: Feld %s fehlt" % field)
		# Ohne `get`-Fallback: ein fehlender Schlüssel scheitert auch im Release laut.
		f.append(0.0 if field.begins_with("pad") else values[field])
	assert(values.keys().all(func(k: String) -> bool: return k in PARAMS),
		"tree_place.glsl: unbekannte Felder in %s" % [values.keys()])
	# Frustum mit Normalen nach außen: ein Punkt mitten im Sichtkegel muss
	# innen liegen, sonst wird die Ebene umgedreht.
	var inside := eye - camera.global_transform.basis.z * (camera.near + 1.0)
	var planes := camera.get_frustum()
	assert(planes.size() == PLANE_COUNT, "tree_place.glsl: %d Frustum-Ebenen erwartet" % PLANE_COUNT)
	for plane: Plane in planes:
		var pl := plane
		if pl.distance_to(inside) > 0.0:
			pl = -pl
		f.append_array([pl.normal.x, pl.normal.y, pl.normal.z, pl.d])
	return f.to_byte_array()

static func _num(m: ShaderMaterial, name: StringName, fallback: float) -> float:
	var v: Variant = m.get_shader_parameter(name)
	return float(v) if v != null else fallback

## Je Stufe das Gitterfenster um die Kamera (erste Zelle, Größe), so weit die
## Stufe Bäume zeigt; außerhalb der Insel abgeschnitten.
func _windows() -> Array:
	var eye := camera.global_position
	var half := world_size * 0.5
	var out := []
	for level in LEVELS:
		var s := spacing(level)
		var cells := int(ceil(world_size / s))
		var reach := level_range(level)
		var lo := Vector2i.ZERO
		var hi := Vector2i(cells, cells)
		if reach < INF:
			# Horizontaler Abstand reicht: der echte ist nur größer.
			lo = Vector2i(int(floor((eye.x + half - reach) / s)), int(floor((eye.z + half - reach) / s)))
			hi = Vector2i(int(ceil((eye.x + half + reach) / s)), int(ceil((eye.z + half + reach) / s)))
			lo = lo.clamp(Vector2i.ZERO, Vector2i(cells, cells))
			hi = hi.clamp(Vector2i.ZERO, Vector2i(cells, cells))
		var size := hi - lo
		if size.x <= 0 or size.y <= 0:
			continue
		var pc := PackedByteArray()
		pc.resize(32)
		pc.encode_s32(0, lo.x)
		pc.encode_s32(4, lo.y)
		pc.encode_s32(8, size.x)
		pc.encode_s32(12, size.y)
		pc.encode_float(16, s)
		pc.encode_float(20, rank_lo(level))
		pc.encode_float(24, rank_hi(level))
		pc.encode_s32(28, level)
		out.append([pc, size])
	return out

## Render-Thread: Zähler leeren, je Stufe ein Durchlauf, dann die Zähler in
## die Kommando-Puffer (gedeckelt). Alles in EINER Compute-Liste vor dem Bild.
func _dispatch(params: PackedByteArray, windows: Array, tex_rids: Array[RID]) -> void:
	if not _pipeline.is_valid():
		return
	var rd_tex: Array[RID] = []
	for rid in tex_rids:
		var t := RenderingServer.texture_get_rd_texture(rid)
		if not t.is_valid():
			return
		rd_tex.append(t)
	if rd_tex != _uniform_key or not _rd.uniform_set_is_valid(_uniform_set):
		# Der alte Satz fiele sonst erst mit dem Shader (Ping-Pong der
		# Verschiebung: mehrmals je Sekunde ein neuer).
		if _uniform_set.is_valid() and _rd.uniform_set_is_valid(_uniform_set):
			_rd.free_rid(_uniform_set)
		_uniform_set = _make_uniform_set(rd_tex)
		_uniform_key = rd_tex
	_rd.buffer_update(_params, 0, params.size(), params)
	_rd.buffer_clear(_counts, 0, 16)
	var cl := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(cl, _pipeline)
	_rd.compute_list_bind_uniform_set(cl, _uniform_set, 0)
	for w in windows:
		var pc: PackedByteArray = w[0]
		var size: Vector2i = w[1]
		_rd.compute_list_set_push_constant(cl, pc, pc.size())
		_rd.compute_list_dispatch(cl, (size.x + 7) / 8, (size.y + 7) / 8, 1)
	_rd.compute_list_add_barrier(cl)
	var fin := PackedByteArray()
	fin.resize(32)
	fin.encode_s32(28, -1)
	_rd.compute_list_set_push_constant(cl, fin, fin.size())
	_rd.compute_list_dispatch(cl, 1, 1, 1)
	_rd.compute_list_end()

func _make_uniform_set(rd_tex: Array[RID]) -> RID:
	var uniforms: Array[RDUniform] = []
	for i in rd_tex.size():
		var u := RDUniform.new()
		u.uniform_type = RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE
		u.binding = i if i < TEXTURES.size() else OPEN_BINDING + i - TEXTURES.size()
		u.add_id(_sampler)
		u.add_id(rd_tex[i])
		uniforms.append(u)
	for i in _mm_rids.size():
		var mm := _mm_rids[i]
		uniforms.append(_storage(6 + i, RenderingServer.multimesh_get_buffer_rd_rid(mm)))
		uniforms.append(_storage(11 + i, RenderingServer.multimesh_get_command_buffer_rd_rid(mm)))
	uniforms.append(_storage(10, _counts))
	var ub := RDUniform.new()
	ub.uniform_type = RenderingDevice.UNIFORM_TYPE_UNIFORM_BUFFER
	ub.binding = 15
	ub.add_id(_params)
	uniforms.append(ub)
	return _rd.uniform_set_create(uniforms, _shader, 0)

static func _storage(binding: int, rid: RID) -> RDUniform:
	var u := RDUniform.new()
	u.uniform_type = RenderingDevice.UNIFORM_TYPE_STORAGE_BUFFER
	u.binding = binding
	u.add_id(rid)
	return u

## Wie viele Bäume der letzte Pass je Liste [Nadelbaum nah, Laubbaum nah,
## fern, Schatten] geschrieben hat, vor dem Deckel (Diagnose; liest den Zähler zurück, Render-Thread).
func read_counts() -> PackedInt32Array:
	if not _counts.is_valid():
		return PackedInt32Array()
	return _rd.buffer_get_data(_counts).to_int32_array()

## `RS_TREE_STATS`: alle 30 Bilder die Baumzahlen je Liste.
func _print_stats() -> void:
	if Engine.get_process_frames() % 30 == 0:
		RenderingServer.call_on_render_thread(func() -> void:
			print("TREE_STATS counts=", read_counts()))
