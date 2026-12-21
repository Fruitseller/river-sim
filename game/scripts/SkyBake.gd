extends Node
## Himmelskarte des Geländes (shaders/sun_bake/sky.glsl), Teil der
## experimentellen Variante „Licht und Luft" (#341, `RS_EXPERIMENT=1`).
## Godots Umgebungslicht ist überall gleich: ein Schluchtboden bekommt so viel
## Himmel wie ein Grat, und kein Hang streut Licht auf seinen Nachbarn. Ein
## Compute-Pass rechnet deshalb je Gelände-Update, wie viel Himmel jede
## Stelle sieht und welches Licht die Nachbarhänge dorthin streuen. Alle
## Materialien, die die Sonne beleuchtet, lesen die Karte über
## shaders/sun_bake.gdshaderinc (`AO` und `EMISSION`).
##
## Ablauf wie SunBake.gd: ein Stand zur Zeit, im Zeitraffer blendet der neue
## über den alten. Die Sichtbarkeit ändert sich mit der Großform und damit
## langsam: im Zeitraffer entsteht höchstens alle MIN_INTERVAL Sekunden ein
## Stand, damit der Pass (rund 150 Mio. Abgriffe) nicht jedes Bild trifft.
const Lighting = preload("res://scripts/Lighting.gd")
const SHADER := "res://shaders/sun_bake/sky.glsl"
## Kantenlänge der Karte in Texeln (eins je Sim-Zelle bei n = 720): feiner
## als die Großform braucht es nicht, Rinnen und Fugen dunkelt SSAO.
const SIZE := 720
const MIN_INTERVAL := 0.5

var dirty := true
var fade_next := 0.0
var fade_seconds := 0.0
var blend := 1.0
var bakes := 0

var terrain_mat: ShaderMaterial
var mats: Array[ShaderMaterial] = []
var world_size := 0.0
var grid_n := 0
var hscale := 0.0
var sea_y := 0.0

var _rd: RenderingDevice
var _shader: RID
var _pipeline: RID
var _sampler: RID
var _tex: Array[RID] = []
var _tex2d: Array[Texture2DRD] = []
var _sets := {}
var _front := 0
var _shown := false
var _baking := false
var _since := MIN_INTERVAL

func setup(p_terrain_mat: ShaderMaterial, p_mats: Array[ShaderMaterial], p_world_size: float,
		p_n: int, p_hscale: float, p_sea_y: float) -> bool:
	terrain_mat = p_terrain_mat
	mats = p_mats
	world_size = p_world_size
	grid_n = p_n
	hscale = p_hscale
	sea_y = p_sea_y
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return false
	var source := RDShaderSource.new()
	source.source_compute = "#version 450\n" + FileAccess.get_file_as_string(SHADER)
	var spirv := _rd.shader_compile_spirv_from_source(source)
	if spirv.compile_error_compute != "":
		push_error("SkyBake: übersetzt nicht: %s" % spirv.compile_error_compute)
		return false
	_shader = _rd.shader_create_from_spirv(spirv)
	_pipeline = _rd.compute_pipeline_create(_shader)
	var ss := RDSamplerState.new()
	ss.min_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.mag_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.repeat_u = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	ss.repeat_v = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	_sampler = _rd.sampler_create(ss)
	for i in 2:
		var fmt := RDTextureFormat.new()
		fmt.format = RenderingDevice.DATA_FORMAT_R16G16B16A16_SFLOAT
		fmt.width = SIZE
		fmt.height = SIZE
		fmt.usage_bits = RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT \
			| RenderingDevice.TEXTURE_USAGE_STORAGE_BIT | RenderingDevice.TEXTURE_USAGE_CAN_COPY_FROM_BIT
		_tex.append(_rd.texture_create(fmt, RDTextureView.new(), []))
		var t := Texture2DRD.new()
		t.texture_rd_rid = _tex[i]
		_tex2d.append(t)
	for mat in mats:
		mat.set_shader_parameter("sun_bake_world", world_size)
		mat.set_shader_parameter("sky_bake_gain", Lighting.sky_bake_gain())
		mat.set_shader_parameter("sky_bake_power", Lighting.AIR_SKY_CONTRAST)
	return true

## Das Gelände hat sich geändert; der neue Stand blendet über `seconds` ein
## (Zeitraffer), mit 0 gilt er sofort (Pinsel, Sprung, Laden, Neu).
func mark_dirty(seconds: float) -> void:
	dirty = true
	fade_next = seconds
	if seconds <= 0.0:
		_since = MIN_INTERVAL
		if blend < 1.0:
			blend = 1.0
			_apply_blend()

func busy() -> bool:
	return dirty or _baking or blend < 1.0

func _process(delta: float) -> void:
	if _tex.is_empty() or not RenderingServer.render_loop_enabled:
		return
	_since += delta
	if blend < 1.0:
		blend = minf(blend + delta / fade_seconds, 1.0)
		_apply_blend()
	if not dirty or blend < 1.0 or _baking or _since < MIN_INTERVAL:
		return
	var inputs: Array[RID] = []
	for name in [&"height_tex", &"color_tex"]:
		var t: Texture2D = terrain_mat.get_shader_parameter(name)
		if t == null:
			return  # vor dem ersten Frame
		inputs.append(t.get_rid())
	dirty = false
	_baking = true
	_since = 0.0
	# Im Zeitraffer blendet der Stand bis zum nächsten möglichen.
	RenderingServer.call_on_render_thread(_bake.bind(inputs, 1 - _front,
		MIN_INTERVAL if fade_next > 0.0 else 0.0))

func _baked(ok: bool, target: int, fade_wanted: float) -> void:
	_baking = false
	if not ok:
		dirty = true
		return
	if _tex2d.is_empty():
		return
	var fade := _shown and fade_wanted > 0.0 and not (dirty and fade_next <= 0.0)
	fade_seconds = fade_wanted
	_front = target
	bakes += 1
	for mat in mats:
		mat.set_shader_parameter("sky_bake_tex", _tex2d[_front])
		mat.set_shader_parameter("sky_bake_prev_tex", _tex2d[1 - _front] if fade else _tex2d[_front])
		mat.set_shader_parameter("sky_bake_enabled", true)
	_shown = true
	blend = 0.0 if fade else 1.0
	_apply_blend()

func _apply_blend() -> void:
	for mat in mats:
		mat.set_shader_parameter("sky_bake_blend", blend)

## Render-Thread.
func _bake(inputs: Array[RID], target: int, fade_wanted: float) -> void:
	var rd_in: Array[RID] = []
	for rid in inputs:
		var t := RenderingServer.texture_get_rd_texture(rid)
		if not t.is_valid():
			_baked.call_deferred(false, target, fade_wanted)
			return
		rd_in.append(t)
	var key := [target, rd_in]
	if not _sets.has(key) or not _rd.uniform_set_is_valid(_sets[key]):
		var uniforms: Array[RDUniform] = [_image(0, _tex[target])]
		for i in rd_in.size():
			uniforms.append(_sampled(1 + i, rd_in[i]))
		_sets[key] = _rd.uniform_set_create(uniforms, _shader, 0)
	var to_sun := Lighting.sun_direction()
	var pc := PackedFloat32Array([to_sun.x, to_sun.y, to_sun.z, Lighting.AIR_BOUNCE_BASE,
		hscale, float(grid_n), world_size, sea_y]).to_byte_array()
	var cl := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(cl, _pipeline)
	_rd.compute_list_bind_uniform_set(cl, _sets[key], 0)
	_rd.compute_list_set_push_constant(cl, pc, pc.size())
	@warning_ignore("integer_division")
	var groups := (SIZE + 7) / 8
	_rd.compute_list_dispatch(cl, groups, groups, 1)
	_rd.compute_list_end()
	_baked.call_deferred(true, target, fade_wanted)

## RGB Streulicht, A Himmelsanteil des gezeigten Stands (Tests).
func sky_image() -> Image:
	return _tex2d[_front].get_image() if _shown else null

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
		mat.set_shader_parameter("sky_bake_enabled", false)
		mat.set_shader_parameter("sky_bake_tex", null)
		mat.set_shader_parameter("sky_bake_prev_tex", null)
	_tex2d.clear()
	var rids: Array[RID] = [_sampler, _pipeline, _shader]
	rids.append_array(_tex)
	var rd := _rd
	RenderingServer.call_on_render_thread(func() -> void:
		for rid in rids:
			if rid.is_valid():
				rd.free_rid(rid))
	_tex.clear()
