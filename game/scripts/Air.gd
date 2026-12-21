extends Node
## „Licht und Luft" (#341, Standard, `RS_AIR=0` aus): der
## EINE Knoten, über den Main sie einschaltet. Sie ersetzt drei Entscheidungen
## des bisherigen Renderers:
##  - Umgebungslicht: statt überall gleich aus dem Himmel eine Himmelskarte
##    je Gelände-Update (SkyBake.gd): Himmelsanteil und Streulicht der Hänge.
##  - Ferne: statt Godots exponentiellem Nebel ein Luft-Pass über Farbe und
##    Tiefe (AirEffect.gd, shaders/air/pass.glsl) mit derselben Streuformel
##    wie der Himmel (shaders/air_model.gdshaderinc, air_sky.gdshader).
##  - Wolken: statt Ebenen über dem Kamm Kumulus als Volumen über der ganzen
##    Welt, im selben Pass; ihre Schatten fallen als Sonnenschatten (nicht als
##    Albedo-Faktor) auf Land, Wasser und Bäume (sun_bake.gdshaderinc).
## Alle Werte stehen in Lighting.gd (`AIR_*`). Nur Darstellung, nichts geht in
## die Sim zurück. Standard sind die Wolken aus „Wolken und offenes Meer" (pass_skysea.glsl, cloud_map_skysea.glsl,
## Werte `SKYSEA_*`). Braucht ein RenderingDevice (Forward+); ohne bleibt es bei
## der Umgebung aus Lighting.make_environment.
const Lighting = preload("res://scripts/Lighting.gd")
const AirEffect = preload("res://scripts/AirEffect.gd")
const SkyBake = preload("res://scripts/SkyBake.gd")
const SHADER_DIR := "res://shaders/air/"
const MODEL := "res://shaders/air_model.gdshaderinc"
const COVER := "res://shaders/air_cloud_cover.gdshaderinc"
## Wolkenkarte: Kantenlänge in Texeln und Mip-Stufen; Detailrauschen (3D).
const MAP_SIZE := 1024
const MAP_MIPS := 7
const NOISE_SIZE := 32
## Standard (`RS_SKYSEA=0` nimmt die Werte darüber): zwei Kanäle je Texel (cloud_map_skysea.glsl), die Karte
## hat 0,23 Welteinheiten je Texel, das Rauschen 0,07: Quellkuppen und
## Fransen bleiben auch in der Nähe scharf.
const SKYSEA_MAP_SIZE := 2048
const SKYSEA_MAP_MIPS := 8
const SKYSEA_NOISE_SIZE := 128
## Floats in `Params` von pass.glsl: mat4 + 13 vec4; pass_skysea.glsl liest
## ein vec4 mehr (`cloud_form`). Der Puffer hat immer die längere Fassung.
const PARAM_FLOATS := 72

var effect: AirEffect
var sky_bake: SkyBake
var mats: Array[ShaderMaterial] = []
var sun_bake: Node
var cam: Camera3D
var world_size := 0.0
var sea_y := 0.0
var clouds := true
## Werte der Wolken (Lighting.air_clouds: Standard, mit `RS_SKYSEA=0` die von E3).
var cloud := {}

var _rd: RenderingDevice
var _rids: Array[RID] = []
var _map: RID
var _map_views: Array[RID] = []
var _noise: RID
var _map_tex: Texture2DRD

static func available() -> bool:
	return RenderingServer.get_rendering_device() != null

## `p_mats`: alle Materialien, die die Sonne beleuchtet (dieselben wie für
## SunBake). `p_sun_bake` darf fehlen (`RS_SUN_BAKE=0`): dann streut die Luft
## auch im Geländeschatten.
func setup(env: WorldEnvironment, p_cam: Camera3D, terrain_mat: ShaderMaterial,
		p_mats: Array[ShaderMaterial], p_sun_bake: Node, p_world_size: float, n: int,
		hscale: float, p_sea_y: float, quality: String) -> bool:
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return false
	cam = p_cam
	mats = p_mats
	sun_bake = p_sun_bake
	world_size = p_world_size
	sea_y = p_sea_y
	clouds = Lighting.profile(quality)["clouds"]
	cloud = Lighting.air_clouds()
	var v2: bool = cloud["v2"]
	var suffix := "_skysea" if v2 else ""
	var map_size := SKYSEA_MAP_SIZE if v2 else MAP_SIZE
	var map_mips := SKYSEA_MAP_MIPS if v2 else MAP_MIPS
	var noise_size := SKYSEA_NOISE_SIZE if v2 else NOISE_SIZE
	var format := RenderingDevice.DATA_FORMAT_R8G8_UNORM if v2 else RenderingDevice.DATA_FORMAT_R8_UNORM
	var model := FileAccess.get_file_as_string(MODEL) + "\n" + FileAccess.get_file_as_string(COVER)
	var pass_shader := _compile("pass" + suffix, model)
	var map_shader := _compile("cloud_map" + suffix, "")
	var noise_shader := _compile("cloud_map" + suffix, "#define VOLUME\n")
	var mip_shader := _compile("mip", "#define MAP_FORMAT %s\n" % ("rg8" if v2 else "r8"))
	if not (pass_shader.is_valid() and map_shader.is_valid() and noise_shader.is_valid()
			and mip_shader.is_valid()):
		return false
	_map = _texture(RenderingDevice.TEXTURE_TYPE_2D, map_size, 1, map_mips, format)
	for mip in map_mips:
		_map_views.append(_keep(_rd.texture_create_shared_from_slice(RDTextureView.new(), _map, 0, mip, 1)))
	_noise = _texture(RenderingDevice.TEXTURE_TYPE_3D, noise_size, noise_size, 1, format)
	var linear := _sampler(false, false)
	var repeat := _sampler(true, true)
	var nearest_state := RDSamplerState.new()
	var nearest := _keep(_rd.sampler_create(nearest_state))
	RenderingServer.call_on_render_thread(_generate.bind(
		_keep(_rd.compute_pipeline_create(map_shader)), map_shader,
		_keep(_rd.compute_pipeline_create(noise_shader)), noise_shader,
		_keep(_rd.compute_pipeline_create(mip_shader)), mip_shader, linear, map_size, map_mips,
		noise_size))
	_map_tex = Texture2DRD.new()
	_map_tex.texture_rd_rid = _map

	effect = AirEffect.new()
	effect.bind(_rd, pass_shader, _keep(_rd.compute_pipeline_create(pass_shader)), _map, _noise,
		linear, repeat, nearest, PARAM_FLOATS)
	_keep(effect.buffer())
	var compositor := Compositor.new()
	compositor.compositor_effects = [effect]
	env.compositor = compositor

	sky_bake = SkyBake.new()
	add_child(sky_bake)
	if not sky_bake.setup(terrain_mat, mats, world_size, n, hscale, sea_y):
		sky_bake.queue_free()
		sky_bake = null
	var to_sun := Lighting.sun_direction()
	for mat in mats:
		mat.set_shader_parameter("air_clouds", clouds)
		mat.set_shader_parameter("air_cloud_v2", v2)
		mat.set_shader_parameter("air_cloud_map", _map_tex)
		mat.set_shader_parameter("air_cloud_alt", Vector4(sea_y + Lighting.AIR_CLOUD_BASE,
			cloud["thickness"], cloud["tile"], cloud["amount"]))
		mat.set_shader_parameter("air_cloud_shape", Vector4(Lighting.AIR_CLOUD_CLEAR.x * world_size,
			Lighting.AIR_CLOUD_CLEAR.y * world_size, cloud["keep"], cloud["shadow"]))
		mat.set_shader_parameter("air_cloud_sun_shift", Vector2(to_sun.x, to_sun.z) / to_sun.y)
		mat.set_shader_parameter("air_cloud_drift", Vector2.ZERO)
		mat.set_shader_parameter("air_cloud_sky", cloud["shadow_sky"])
	return true

## Meeresspiegel in Welt-Y nach dem Laden einer Welt (Main._load_world): die
## Wolkenbasis der Materialien, die Push-Konstanten des Luft-Passes (lesen
## `sea_y` je Bild) und die Himmelskarte (rechnet relativ dazu, beim nächsten
## Gelände-Update neu).
func set_sea_y(y: float) -> void:
	if is_equal_approx(y, sea_y):
		return
	sea_y = y
	for mat in mats:
		mat.set_shader_parameter("air_cloud_alt", Vector4(sea_y + Lighting.AIR_CLOUD_BASE,
			cloud["thickness"], cloud["tile"], cloud["amount"]))
	if sky_bake != null:
		sky_bake.sea_y = sea_y
		sky_bake.mark_dirty(0.0)

## Das Gelände hat sich geändert (wie SunBake.mark_dirty).
func terrain_changed(seconds: float) -> void:
	if sky_bake != null:
		sky_bake.mark_dirty(seconds)

func busy() -> bool:
	return sky_bake != null and sky_bake.busy()

## Je Bild aus Main: `u_time` ist die Shader-Uhr (steht im Leerlauf, in
## Aufnahmen gepinnt), mit ihr driften die Wolken.
func advance(u_time: float) -> void:
	if effect == null:
		return
	var drift := Lighting.AIR_CLOUD_WIND * u_time
	for mat in mats:
		mat.set_shader_parameter("air_cloud_drift", drift)
	var to_sun := Lighting.sun_direction()
	var shadow := RID()
	if sun_bake != null and sun_bake.shadow_texture() != null:
		shadow = RenderingServer.texture_get_rd_texture(sun_bake.shadow_texture().get_rid())
	var scale: float = Lighting.AIR_SCENE_DENSITY
	var r: Vector3 = Lighting.AIR_RAYLEIGH * scale
	var m: Vector3 = Lighting.AIR_MIE * scale
	var s: Vector3 = Lighting.AIR_SUN
	var f: Vector3 = Lighting.AIR_FILL
	var cs: Vector3 = Lighting.AIR_CLOUD_SUN
	var ca: Vector3 = Lighting.AIR_CLOUD_AMBIENT
	var detail: Vector2 = cloud["detail"]
	var cf: Vector4 = cloud["form"]
	effect.set_frame(PackedFloat32Array([
		to_sun.x, to_sun.y, to_sun.z, 1.0 if shadow.is_valid() else 0.0,
		r.x, r.y, r.z, Lighting.AIR_RAYLEIGH_HEIGHT,
		m.x, m.y, m.z, Lighting.AIR_MIE_HEIGHT,
		s.x, s.y, s.z, Lighting.AIR_MIE_G,
		f.x, f.y, f.z, sea_y,
		cam.far * Lighting.AIR_FAR_FADE.x, cam.far * Lighting.AIR_FAR_FADE.y, world_size,
			float(Lighting._look("air_shaft_taps", Lighting.AIR_SHAFT_TAPS)),
		sea_y + Lighting.AIR_CLOUD_BASE, cloud["thickness"], cloud["tile"], cloud["amount"],
		Lighting.AIR_CLOUD_CLEAR.x * world_size, Lighting.AIR_CLOUD_CLEAR.y * world_size,
			cloud["keep"], cloud["density"],
		drift.x, drift.y, detail.x, detail.y,
		cs.x, cs.y, cs.z, Lighting.AIR_CLOUD_REACH,
		ca.x, ca.y, ca.z, cloud["steps"] if clouds else 0.0,
		cf.x, cf.y, cf.z, cf.w,
	]), cam.near, cam.far, shadow)

## Render-Thread, einmal: Wolkenkarte samt Mips und Detailrauschen.
func _generate(map_pipeline: RID, map_shader: RID, noise_pipeline: RID, noise_shader: RID,
		mip_pipeline: RID, mip_shader: RID, linear: RID, map_size: int, map_mips: int,
		noise_size: int) -> void:
	_dispatch(map_pipeline, _rd.uniform_set_create([_image(0, _map_views[0])], map_shader, 0),
		Vector3i(map_size, map_size, 1))
	for mip in range(1, map_mips):
		var size := map_size >> mip
		var src := RDUniform.new()
		src.uniform_type = RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE
		src.binding = 0
		src.add_id(linear)
		src.add_id(_map_views[mip - 1])
		_dispatch(mip_pipeline, _rd.uniform_set_create([src, _image(1, _map_views[mip])], mip_shader, 0),
			Vector3i(size, size, 1))
	_dispatch(noise_pipeline, _rd.uniform_set_create([_image(0, _noise)], noise_shader, 0),
		Vector3i(noise_size, noise_size, noise_size))

func _dispatch(pipeline: RID, uniform_set: RID, size: Vector3i) -> void:
	var pc := PackedFloat32Array([size.x, size.y, size.z, 0.0]).to_byte_array()
	var cl := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(cl, pipeline)
	_rd.compute_list_bind_uniform_set(cl, uniform_set, 0)
	_rd.compute_list_set_push_constant(cl, pc, pc.size())
	@warning_ignore("integer_division")
	_rd.compute_list_dispatch(cl, (size.x + 7) / 8, (size.y + 7) / 8, size.z)
	_rd.compute_list_end()

func _compile(file: String, prefix: String) -> RID:
	var source := RDShaderSource.new()
	source.source_compute = "#version 450\n" + prefix + "\n" \
		+ FileAccess.get_file_as_string(SHADER_DIR + file + ".glsl")
	var spirv := _rd.shader_compile_spirv_from_source(source)
	if spirv.compile_error_compute != "":
		push_error("Air: %s.glsl übersetzt nicht: %s" % [file, spirv.compile_error_compute])
		return RID()
	return _keep(_rd.shader_create_from_spirv(spirv))

func _texture(type: int, size: int, depth: int, mips: int, format: int) -> RID:
	var fmt := RDTextureFormat.new()
	fmt.texture_type = type
	fmt.format = format
	fmt.width = size
	fmt.height = size
	fmt.depth = depth
	fmt.mipmaps = mips
	fmt.usage_bits = RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT \
		| RenderingDevice.TEXTURE_USAGE_STORAGE_BIT | RenderingDevice.TEXTURE_USAGE_CAN_COPY_FROM_BIT
	return _keep(_rd.texture_create(fmt, RDTextureView.new(), []))

func _sampler(repeat: bool, mips: bool) -> RID:
	var ss := RDSamplerState.new()
	ss.min_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.mag_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	if mips:
		ss.mip_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	var mode := RenderingDevice.SAMPLER_REPEAT_MODE_REPEAT if repeat \
		else RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	ss.repeat_u = mode
	ss.repeat_v = mode
	ss.repeat_w = mode
	return _keep(_rd.sampler_create(ss))

func _image(binding: int, texture: RID) -> RDUniform:
	var u := RDUniform.new()
	u.uniform_type = RenderingDevice.UNIFORM_TYPE_IMAGE
	u.binding = binding
	u.add_id(texture)
	return u

func _keep(rid: RID) -> RID:
	_rids.append(rid)
	return rid

func _exit_tree() -> void:
	if _rd == null:
		return
	for mat in mats:
		mat.set_shader_parameter("air_clouds", false)
		mat.set_shader_parameter("air_cloud_map", null)
	_map_tex = null
	if effect != null:
		effect.enabled = false
	var rids := _rids.duplicate()
	rids.reverse()
	var rd := _rd
	RenderingServer.call_on_render_thread(func() -> void:
		for rid in rids:
			if rid.is_valid():
				rd.free_rid(rid))
	_rids.clear()
