extends Node
## Gebackener Sonnenschatten des Geländes (shaders/sun_bake/bake.glsl).
## Die Sonne steht fest (Lighting.gd), das Gelände ändert sich höchstens im
## Sim-Takt: statt das Gelände je Bild in vier Schattenkaskaden zu zeichnen,
## rechnet ein Compute-Pass einmal je Gelände-Update seine Schattenhöhe in
## eine Textur. Alle Materialien, die die Sonne beleuchtet, lesen sie
## (shaders/sun_bake.gdshaderinc). Die Kaskaden zeichnen nur noch die Bäume.
## Im Zeitraffer blendet der Schatten vom alten zum neuen Stand, so lange
## wie die Höhe selbst (Main gibt die Dauer ihrer Blende mit): bei
## gleichmäßigem Takt ist die Blende fertig, wenn der nächste Stand kommt, und
## der Schatten läuft mit dem Gelände. Ein neuer Stand wartet, bis die
## laufende Blende fertig ist; jede Blende gehört damit zu genau einem Stand
## und springt nie zurück (#170).
##
## Main schaltet das nur auf dem Standardweg ein (Gelände-Verfeinerung und
## Einzelbäume, also Forward+ ab `balanced`); `RS_SUN_BAKE=0` nimmt die
## Kaskaden wie vorher (A/B im selben Build). Messung und Bildvergleich:
## docs/perf-measurements.md § XXI.
const Lighting = preload("res://scripts/Lighting.gd")
const SHADER := "res://shaders/sun_bake/bake.glsl"
## Kantenlänge der Schattenkarte in Texeln (zwei je Sim-Zelle bei n = 720).
const SIZE := 1440

var enabled := true
var dirty := true
var fade_next := 0.0             # Dauer der Blende zum nächsten Stand, 0 = sofort
var fade_seconds := 0.0          # Dauer der laufenden Blende
var blend := 1.0
var bakes := 0

var terrain_mat: ShaderMaterial
var mats: Array[ShaderMaterial] = []
var tiles: Node3D
var world_size := 0.0
var grid_n := 0
var hscale := 0.0

var _rd: RenderingDevice
var _shaders := {}
var _pipelines := {}
var _sampler: RID
var _tex: Array[RID] = []          # 0/1 Ergebnis (Ping-Pong), 2/3 Zwischenstände
var _tex2d: Array[Texture2DRD] = []
var _sets := {}
var _init_set: RID
var _init_key: Array[RID] = []
var _front := 0
var _steps := 1
var _shown := false                # die Materialien lesen die Karte
var _baking := false               # ein Stand ist unterwegs zum Render-Thread

static func available() -> bool:
	return RenderingServer.get_rendering_device() != null

## `max_height`: höchster Punkt über dem Meer in Welt-Y (Reichweite des
## längsten Schattens). `false`, wenn kein RenderingDevice da ist oder der
## Shader nicht übersetzt.
func setup(p_terrain_mat: ShaderMaterial, p_mats: Array[ShaderMaterial], p_tiles: Node3D,
		p_world_size: float, p_n: int, p_hscale: float, max_height: float) -> bool:
	terrain_mat = p_terrain_mat
	mats = p_mats
	tiles = p_tiles
	world_size = p_world_size
	grid_n = p_n
	hscale = p_hscale
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return false
	for variant in ["init", "step"]:
		var source := RDShaderSource.new()
		source.source_compute = "#version 450\n" + ("#define INIT\n" if variant == "init" else "") \
			+ FileAccess.get_file_as_string(SHADER)
		var spirv := _rd.shader_compile_spirv_from_source(source)
		if spirv.compile_error_compute != "":
			push_error("SunBake: %s übersetzt nicht: %s" % [variant, spirv.compile_error_compute])
			return false
		_shaders[variant] = _rd.shader_create_from_spirv(spirv)
		_pipelines[variant] = _rd.compute_pipeline_create(_shaders[variant])
	var ss := RDSamplerState.new()
	ss.min_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.mag_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.mip_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.repeat_u = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	ss.repeat_v = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	_sampler = _rd.sampler_create(ss)
	for i in 4:
		var fmt := RDTextureFormat.new()
		fmt.format = RenderingDevice.DATA_FORMAT_R32G32_SFLOAT
		fmt.width = SIZE
		fmt.height = SIZE
		fmt.usage_bits = RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT \
			| RenderingDevice.TEXTURE_USAGE_STORAGE_BIT | RenderingDevice.TEXTURE_USAGE_CAN_COPY_FROM_BIT
		_tex.append(_rd.texture_create(fmt, RDTextureView.new(), []))
	for i in 2:
		var t := Texture2DRD.new()
		t.texture_rd_rid = _tex[i]
		_tex2d.append(t)
	# So viele Verdopplungen, dass der längste Schatten in die Reichweite passt.
	var reach := max_height / tan(deg_to_rad(Lighting.sun_elevation_deg()))
	_steps = maxi(1, int(ceil(log(reach / (world_size / SIZE)) / log(2.0))))
	for mat in mats:
		mat.set_shader_parameter("sun_bake_world", world_size)
	return true

## Aus: Materialien und Kaskaden wie ohne Karte (Messbühne, A/B im selben
## Prozess). An: der nächste Stand wird gebacken und dann gezeigt.
func set_enabled(on: bool) -> void:
	enabled = on
	if on:
		mark_dirty(0.0)
	else:
		_show(false)

## Das Gelände hat sich geändert; der neue Stand blendet über `seconds` ein
## (Zeitraffer: die Dauer der Höhenblende), mit 0 gilt er sofort.
func mark_dirty(seconds: float) -> void:
	dirty = true
	fade_next = seconds
	# Ein Sofort-Stand (Pinsel, Sprung, Laden, Neu) wartet nicht auf eine
	# laufende Zeitraffer-Blende: das Gelände springt auch.
	if seconds <= 0.0 and blend < 1.0:
		blend = 1.0
		_apply_blend()

## Ein Stand ist ausstehend, unterwegs oder blendet noch ein. Main hält so
## lange den Renderloop an (Leerlauf-Drossel): sonst fröre das Pausenbild mit
## dem Schatten des vorigen Stands ein.
func busy() -> bool:
	return enabled and (dirty or _baking or blend < 1.0)

## Die Materialien lesen die Karte, und das Gelände fällt aus den Kaskaden,
## erst wenn ein Stand gebacken ist: sonst stünde es einige Bilder ohne
## Schatten da.
func _show(on: bool) -> void:
	if on == _shown:
		return
	_shown = on
	for mat in mats:
		mat.set_shader_parameter("sun_bake_enabled", on)
	for mi: MeshInstance3D in tiles.instances:
		mi.cast_shadow = (GeometryInstance3D.SHADOW_CASTING_SETTING_OFF if on
			else GeometryInstance3D.SHADOW_CASTING_SETTING_ON)

func _process(delta: float) -> void:
	# Angehaltener Renderloop (Leerlauf, Main): kein Bild, also auch kein Pass.
	if not enabled or _tex.is_empty() or not RenderingServer.render_loop_enabled:
		return
	if blend < 1.0:
		blend = minf(blend + delta / fade_seconds, 1.0)
		_apply_blend()
	if not dirty or blend < 1.0 or _baking:
		return
	var inputs: Array[RID] = []
	for name in [&"height_tex", &"relief_tex"]:
		var t: Texture2D = terrain_mat.get_shader_parameter(name)
		if t == null:
			t = terrain_mat.get_shader_parameter(&"height_tex")  # Verschiebung aus
		if t == null:
			return  # vor dem ersten Frame
		inputs.append(t.get_rid())
	dirty = false
	_baking = true
	var relief_on: bool = terrain_mat.get_shader_parameter(&"relief_enabled") == true \
		and terrain_mat.get_shader_parameter(&"relief_tex") != null
	var relief_scale := 0.0
	if relief_on:
		relief_scale = 1.0 / maxf(_num(&"relief_height_code", 1.0), 1e-6) \
			* smoothstep(0.0, _num(&"relief_geometry_age", 1.0), _num(&"sim_year", 0.0))
	RenderingServer.call_on_render_thread(_bake.bind(inputs, 1 - _front, relief_scale,
		_num(&"amplify_vertex_lod", 0.0), fade_next))

## Hauptthread, nach dem Pass: erst jetzt lesen die Materialien den neuen
## Stand. Scheitert das Backen (eine Eingabe hat gerade keine RD-Textur),
## bleibt der alte Stand stehen und der nächste Durchlauf versucht es neu.
func _baked(ok: bool, target: int, fade_wanted: float) -> void:
	_baking = false
	if not ok:
		dirty = true
		return
	if not enabled or _tex2d.is_empty():
		return
	# Der erste gezeigte Stand hat keinen Vorgänger.
	# Auch nicht, wenn inzwischen ein Sofort-Stand ansteht.
	var fade := _shown and fade_wanted > 0.0 and not (dirty and fade_next <= 0.0)
	fade_seconds = fade_wanted
	_front = target
	bakes += 1
	for mat in mats:
		mat.set_shader_parameter("sun_bake_tex", _tex2d[_front])
		mat.set_shader_parameter("sun_bake_prev_tex", _tex2d[1 - _front] if fade else _tex2d[_front])
	blend = 0.0 if fade else 1.0
	_apply_blend()
	_show(true)

func _apply_blend() -> void:
	for mat in mats:
		mat.set_shader_parameter("sun_bake_blend", blend)

func _num(name: StringName, fallback: float) -> float:
	var v: Variant = terrain_mat.get_shader_parameter(name)
	return float(v) if v != null else fallback

## Render-Thread: Anfangspass, dann `_steps` Verdopplungen; die letzte schreibt
## ins Ergebnis `target`. Meldet das Ergebnis an `_baked` auf dem Hauptthread
## und fasst selbst keinen Zustand an, den der Hauptthread liest.
func _bake(inputs: Array[RID], target: int, relief_scale: float, relief_lod: float,
		fade_wanted: float) -> void:
	var rd_in: Array[RID] = []
	for rid in inputs:
		var t := RenderingServer.texture_get_rd_texture(rid)
		if not t.is_valid():
			_baked.call_deferred(false, target, fade_wanted)
			return
		rd_in.append(t)
	if rd_in != _init_key or not _rd.uniform_set_is_valid(_init_set):
		if _init_set.is_valid() and _rd.uniform_set_is_valid(_init_set):
			_rd.free_rid(_init_set)
		var uniforms: Array[RDUniform] = [_image(0, _tex[2])]
		for i in rd_in.size():
			uniforms.append(_sampled(1 + i, rd_in[i]))
		_init_set = _rd.uniform_set_create(uniforms, _shaders["init"], 0)
		_init_key = rd_in
	var to_sun := Lighting.sun_direction()
	var flat := Vector2(to_sun.x, to_sun.z)
	var slope := to_sun.y / flat.length()       # Abfall je Welteinheit
	var texel := world_size / SIZE
	var e := flat.normalized() / SIZE            # ein Texel zur Sonne, in UV
	_run("init", _init_set, _push(e, texel * slope, texel, relief_scale, relief_lod))
	var src := 2
	for i in _steps:
		var m := float(1 << i)
		var dst := target if i == _steps - 1 else (3 if src == 2 else 2)
		var key := src * 4 + dst
		if not _sets.has(key) or not _rd.uniform_set_is_valid(_sets[key]):
			_sets[key] = _rd.uniform_set_create([_image(0, _tex[dst]), _sampled(1, _tex[src])],
				_shaders["step"], 0)
		_run("step", _sets[key], _push(e * m, texel * slope * m, texel * m, 0.0, 0.0))
		src = dst
	_baked.call_deferred(true, target, fade_wanted)

## Schattenkarte des gezeigten Stands (für den Luft-Pass, scripts/Air.gd);
## `null`, solange nichts gebacken ist.
func shadow_texture() -> Texture2DRD:
	return _tex2d[_front] if _shown else null

## Schattenhöhe (R, Welt-Y) und Abstand zum Werfer (G) des gezeigten Stands,
## für tests/sun_bake.gd. Leer, solange nichts gebacken ist.
func shadow_image() -> Image:
	return _tex2d[_front].get_image() if _shown else null

func _run(variant: String, uniform_set: RID, pc: PackedByteArray) -> void:
	var cl := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(cl, _pipelines[variant])
	_rd.compute_list_bind_uniform_set(cl, uniform_set, 0)
	_rd.compute_list_set_push_constant(cl, pc, pc.size())
	@warning_ignore("integer_division")
	var groups := (SIZE + 7) / 8
	_rd.compute_list_dispatch(cl, groups, groups, 1)
	_rd.compute_list_end()

## Push-Konstanten wie `Params` in bake.glsl (acht Floats, 32 Byte).
func _push(step_uv: Vector2, drop: float, dist: float, relief_scale: float,
		relief_lod: float) -> PackedByteArray:
	return PackedFloat32Array([step_uv.x, step_uv.y, drop, dist, hscale, relief_scale, relief_lod,
		float(grid_n)]).to_byte_array()

func _image(binding: int, texture: RID) -> RDUniform:
	var u := RDUniform.new()
	u.uniform_type = RenderingDevice.UNIFORM_TYPE_IMAGE
	u.binding = binding
	u.add_id(texture)
	return u

func _sampled(binding: int, texture: RID) -> RDUniform:
	var u := RDUniform.new()
	u.uniform_type = RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE
	u.binding = binding
	u.add_id(_sampler)
	u.add_id(texture)
	return u

func _exit_tree() -> void:
	if _rd == null:
		return
	for mat in mats:
		mat.set_shader_parameter("sun_bake_enabled", false)
		mat.set_shader_parameter("sun_bake_tex", null)
		mat.set_shader_parameter("sun_bake_prev_tex", null)
	_tex2d.clear()
	var rids: Array[RID] = [_sampler]
	rids.append_array(_tex)
	for v in _shaders:
		rids.append(_pipelines[v])
		rids.append(_shaders[v])
	var rd := _rd
	RenderingServer.call_on_render_thread(func() -> void:
		for rid in rids:
			if rid.is_valid():
				rd.free_rid(rid))
	_tex.clear()
