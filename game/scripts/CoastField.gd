extends Node
## Abstandsfeld der Küste (shaders/coast/field.glsl, #341 Küste und Meer).
##
## Ein Compute-Pass rechnet einmal je Höhen-Update den Abstand jedes Punkts
## zur Küstenlinie in Welteinheiten (positiv im Meer, negativ an Land), aus
## subtexelgenauen Saatpunkten per Jump Flooding. ocean.gdshader baut daraus
## Brandung, Wellenkämme und Flachwasser, terrain.gdshader den nassen
## Strandsaum und den Spülsaum: alles läuft an der Küstenlinie entlang statt
## an den Zellen des Sim-Rasters.
##
## Muster und Takt wie SunBake.gd: im Zeitraffer blendet das Feld vom alten
## zum neuen Stand über die Dauer der Höhenblende; ein neuer Stand wartet, bis
## die laufende Blende fertig ist. Nur mit RenderingDevice (Forward+);
## `RS_COAST=0` nimmt den alten Weg (A/B im selben Build), ohne Feld zeichnen
## die Shader ebenfalls den alten Weg.
const SHADER := "res://shaders/coast/field.glsl"
## Kantenlänge des Felds in Texeln (knapp drei je Sim-Zelle bei n = 720).
const SIZE := 2048
## Reichweite des Felds in Welteinheiten; weiter draußen gilt der Wert als
## „offenes Meer" und die Wellen laufen mit dem Wind statt zur Küste.
const REACH := 16.0

var enabled := true
var dirty := true
var fade_next := 0.0
var fade_seconds := 0.0
var blend := 1.0
var bakes := 0

var height_mat: ShaderMaterial
var mats: Array[ShaderMaterial] = []
var world_size := 0.0
var grid_n := 0
var sea := 0.0

var _rd: RenderingDevice
var _shaders := {}
var _pipelines := {}
var _sampler: RID
var _tex: Array[RID] = []          # 0/1 Ergebnis (Ping-Pong), 2/3 Saat
var _tex2d: Array[Texture2DRD] = []
var _sets := {}
var _front := 0
var _shown := false
var _baking := false

static func available() -> bool:
	return RenderingServer.get_rendering_device() != null

## `p_height_mat` trägt `height_tex` (Sim-Höhe), `p_mats` lesen das Feld.
func setup(p_height_mat: ShaderMaterial, p_mats: Array[ShaderMaterial], p_world_size: float,
		p_n: int, p_sea: float, hscale: float) -> bool:
	height_mat = p_height_mat
	mats = p_mats
	world_size = p_world_size
	grid_n = p_n
	sea = p_sea
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return false
	for variant in ["INIT", "STEP", "FINAL"]:
		var source := RDShaderSource.new()
		source.source_compute = "#version 450\n#define %s\n" % variant \
			+ FileAccess.get_file_as_string(SHADER)
		var spirv := _rd.shader_compile_spirv_from_source(source)
		if spirv.compile_error_compute != "":
			push_error("CoastField: %s übersetzt nicht: %s" % [variant, spirv.compile_error_compute])
			return false
		_shaders[variant] = _rd.shader_create_from_spirv(spirv)
		_pipelines[variant] = _rd.compute_pipeline_create(_shaders[variant])
	var ss := RDSamplerState.new()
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
	for mat in mats:
		mat.set_shader_parameter("coast_reach", REACH)
		mat.set_shader_parameter("coast_hscale", hscale)
	return true

func mark_dirty(seconds: float) -> void:
	dirty = true
	fade_next = seconds
	if seconds <= 0.0 and blend < 1.0:
		blend = 1.0
		_apply_blend()

func busy() -> bool:
	return enabled and (dirty or _baking or blend < 1.0)

func _process(delta: float) -> void:
	if not enabled or _tex.is_empty() or not RenderingServer.render_loop_enabled:
		return
	if blend < 1.0:
		blend = minf(blend + delta / fade_seconds, 1.0)
		_apply_blend()
	if not dirty or blend < 1.0 or _baking:
		return
	var t: Texture2D = height_mat.get_shader_parameter(&"height_tex")
	if t == null:
		return  # vor dem ersten Frame
	dirty = false
	_baking = true
	RenderingServer.call_on_render_thread(_bake.bind(t.get_rid(), 1 - _front, fade_next))

func _baked(ok: bool, target: int, fade_wanted: float) -> void:
	_baking = false
	if not ok:
		dirty = true
		return
	if not enabled or _tex2d.is_empty():
		return
	var fade := _shown and fade_wanted > 0.0 and not (dirty and fade_next <= 0.0)
	fade_seconds = fade_wanted
	_front = target
	bakes += 1
	for mat in mats:
		mat.set_shader_parameter("coast_tex", _tex2d[_front])
		mat.set_shader_parameter("coast_prev_tex", _tex2d[1 - _front] if fade else _tex2d[_front])
	blend = 0.0 if fade else 1.0
	_apply_blend()
	if not _shown:
		_shown = true
		for mat in mats:
			mat.set_shader_parameter("coast_enabled", true)

func _apply_blend() -> void:
	for mat in mats:
		mat.set_shader_parameter("coast_blend", blend)

## Render-Thread: Saat, Sprungpässe, Abstand. Meldet an `_baked`.
func _bake(height_rid: RID, target: int, fade_wanted: float) -> void:
	var h := RenderingServer.texture_get_rd_texture(height_rid)
	if not h.is_valid():
		_baked.call_deferred(false, target, fade_wanted)
		return
	var texel := world_size / SIZE
	var cap := REACH / texel
	# INIT → 2, dann Sprünge 2 ↔ 3, FINAL → target.
	_run("INIT", [_image(0, _tex[2]), _sampled(2, h)], _push(0.0, cap, texel))
	var src := 2
	var k := 1
	while k * 2 < cap:
		k *= 2
	while k >= 1:
		var dst := 3 if src == 2 else 2
		var key := "s%d" % src
		if not _sets.has(key) or not _rd.uniform_set_is_valid(_sets[key]):
			_sets[key] = _rd.uniform_set_create([_image(0, _tex[dst]), _image(1, _tex[src])],
				_shaders["STEP"], 0)
		_run("STEP", _sets[key], _push(float(k), cap, texel))
		src = dst
		@warning_ignore("integer_division")
		k = k / 2
	_run("FINAL", [_image(0, _tex[target]), _image(1, _tex[src]), _sampled(2, h)],
		_push(0.0, cap, texel))
	_baked.call_deferred(true, target, fade_wanted)

## Abstandsfeld des gezeigten Stands (R, Welteinheiten), für Tests.
func field_image() -> Image:
	return _tex2d[_front].get_image() if _shown else null

## `uniforms` ist entweder ein fertiger Satz (RID) oder eine Liste, aus der
## ein einmaliger Satz entsteht (Eingabe-Textur wechselt je Höhen-Upload).
func _run(variant: String, uniforms: Variant, pc: PackedByteArray) -> void:
	var set_rid: RID
	var temp := false
	if uniforms is RID:
		set_rid = uniforms
	else:
		var list: Array[RDUniform] = []
		list.assign(uniforms)
		set_rid = _rd.uniform_set_create(list, _shaders[variant], 0)
		temp = true
	var cl := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(cl, _pipelines[variant])
	_rd.compute_list_bind_uniform_set(cl, set_rid, 0)
	_rd.compute_list_set_push_constant(cl, pc, pc.size())
	@warning_ignore("integer_division")
	var groups := (SIZE + 7) / 8
	_rd.compute_list_dispatch(cl, groups, groups, 1)
	_rd.compute_list_end()
	if temp:
		_rd.free_rid(set_rid)

## Push-Konstanten wie `Params` in field.glsl (acht Floats, 32 Byte).
func _push(jump: float, cap: float, texel: float) -> PackedByteArray:
	return PackedFloat32Array([float(SIZE), float(grid_n), sea, jump, cap, texel, 0.0, 0.0]) \
		.to_byte_array()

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
		mat.set_shader_parameter("coast_enabled", false)
		mat.set_shader_parameter("coast_tex", null)
		mat.set_shader_parameter("coast_prev_tex", null)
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
