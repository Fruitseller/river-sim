extends Node
## Experiment „Wiese und Boden" (#341, `RS_EXPERIMENT=1`): statische
## Rauschkarte der Bodenbedeckung (shaders/ground/noise.glsl), einmal beim
## Start samt Mip-Kette. Der Terrain-Shader liest sie im Build mit
## `GROUND_V2` (shaders/ground_cover.gdshaderinc) als `ground_noise_tex`.
## Weltfest über die ganze Karte statt kachelnd: kein Muster wiederholt sich.
const SHADER := "res://shaders/ground/noise.glsl"
## 2×2-Mittel der Wolkenkarte, hier mit rgba8.
const MIP_SHADER := "res://shaders/air/mip.glsl"
## 4096 Texel auf ~112 Welteinheiten: ~2,7 m je Texel, die feinsten Flecken
## (~6 m) liegen noch auf gut zwei Texeln.
const SIZE := 4096
const MIPS := 13

var _rd: RenderingDevice
var _rids: Array[RID] = []
var _tex: Texture2DRD
var _mat: ShaderMaterial

func setup(terrain_mat: ShaderMaterial, world_size: float) -> bool:
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return false
	var shader := _compile(SHADER, "")
	var mip_shader := _compile(MIP_SHADER, "#define MAP_FORMAT rgba8\n")
	if not (shader.is_valid() and mip_shader.is_valid()):
		return false
	var fmt := RDTextureFormat.new()
	fmt.format = RenderingDevice.DATA_FORMAT_R8G8B8A8_UNORM
	fmt.width = SIZE
	fmt.height = SIZE
	fmt.mipmaps = MIPS
	fmt.usage_bits = RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT \
		| RenderingDevice.TEXTURE_USAGE_STORAGE_BIT | RenderingDevice.TEXTURE_USAGE_CAN_COPY_FROM_BIT
	var map := _keep(_rd.texture_create(fmt, RDTextureView.new(), []))
	var views: Array[RID] = []
	for mip in MIPS:
		views.append(_keep(_rd.texture_create_shared_from_slice(RDTextureView.new(), map, 0, mip, 1)))
	var ss := RDSamplerState.new()
	ss.min_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.mag_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	ss.repeat_u = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	ss.repeat_v = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	var linear := _keep(_rd.sampler_create(ss))
	RenderingServer.call_on_render_thread(_generate.bind(
		_keep(_rd.compute_pipeline_create(shader)), shader,
		_keep(_rd.compute_pipeline_create(mip_shader)), mip_shader, linear, views, world_size))
	_tex = Texture2DRD.new()
	_tex.texture_rd_rid = map
	_mat = terrain_mat
	_mat.set_shader_parameter("ground_noise_tex", _tex)
	return true

## Render-Thread, einmal.
func _generate(pipeline: RID, shader: RID, mip_pipeline: RID, mip_shader: RID, linear: RID,
		views: Array[RID], world_size: float) -> void:
	_dispatch(pipeline, _rd.uniform_set_create([_image(0, views[0])], shader, 0),
		PackedFloat32Array([SIZE, world_size, 0.0, 0.0]), SIZE)
	for mip in range(1, MIPS):
		var size := SIZE >> mip
		var src := RDUniform.new()
		src.uniform_type = RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE
		src.binding = 0
		src.add_id(linear)
		src.add_id(views[mip - 1])
		_dispatch(mip_pipeline, _rd.uniform_set_create([src, _image(1, views[mip])], mip_shader, 0),
			PackedFloat32Array([size, size, 0.0, 0.0]), size)

func _dispatch(pipeline: RID, uniform_set: RID, pc: PackedFloat32Array, size: int) -> void:
	var bytes := pc.to_byte_array()
	var cl := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(cl, pipeline)
	_rd.compute_list_bind_uniform_set(cl, uniform_set, 0)
	_rd.compute_list_set_push_constant(cl, bytes, bytes.size())
	@warning_ignore("integer_division")
	_rd.compute_list_dispatch(cl, (size + 7) / 8, (size + 7) / 8, 1)
	_rd.compute_list_end()

func _compile(path: String, prefix: String) -> RID:
	var source := RDShaderSource.new()
	source.source_compute = "#version 450\n" + prefix + FileAccess.get_file_as_string(path)
	var spirv := _rd.shader_compile_spirv_from_source(source)
	if spirv.compile_error_compute != "":
		push_error("GroundNoise: %s übersetzt nicht: %s" % [path, spirv.compile_error_compute])
		return RID()
	return _keep(_rd.shader_create_from_spirv(spirv))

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
	if _mat != null:
		_mat.set_shader_parameter("ground_noise_tex", null)
	_tex = null
	var rids := _rids.duplicate()
	rids.reverse()
	var rd := _rd
	RenderingServer.call_on_render_thread(func() -> void:
		for rid in rids:
			if rid.is_valid():
				rd.free_rid(rid))
	_rids.clear()
