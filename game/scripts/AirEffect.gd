extends CompositorEffect
## Luft-Pass der experimentellen Variante „Licht und Luft" (#341,
## `RS_EXPERIMENT=1`): führt shaders/air/pass.glsl je Bild über Farbe und
## Tiefe der 3D-Szene aus (nach den transparenten Flächen, vor Tiefenschärfe,
## Tonemapping und Hochskalierung). Besitzer ist scripts/Air.gd: der legt
## Shader, Texturen und Werte an; dieser Effekt bindet sie nur an die Puffer
## des laufenden Bilds.
##
## `_render_callback` läuft auf dem Render-Thread. Was der Hauptthread je Bild
## liefert (`set_frame`), liegt hinter einem Mutex.

var _rd: RenderingDevice
var _shader: RID
var _pipeline: RID
var _buffer: RID
var _linear: RID      # Sampler: linear, geklemmt
var _repeat: RID      # Sampler: linear mit Mips, kachelnd
var _nearest: RID
var _cloud_map: RID
var _cloud_noise: RID

var _mutex := Mutex.new()
var _frame := PackedFloat32Array()
var _near := 0.05
var _far := 1000.0
var _shadow: RID

func _init() -> void:
	effect_callback_type = EFFECT_CALLBACK_TYPE_POST_TRANSPARENT
	# Mit MSAA: Farbe und Tiefe vor dem Effekt auflösen, der Pass liest und
	# schreibt die aufgelösten Puffer.
	access_resolved_color = true
	access_resolved_depth = true

## Einmal von Air.gd: Pipeline und feste Texturen. `buffer_floats` ist die
## Länge von `Params` in pass.glsl (Floats).
func bind(rd: RenderingDevice, shader: RID, pipeline: RID, cloud_map: RID, cloud_noise: RID,
		linear: RID, repeat: RID, nearest: RID, buffer_floats: int) -> void:
	_rd = rd
	_shader = shader
	_pipeline = pipeline
	_cloud_map = cloud_map
	_cloud_noise = cloud_noise
	_linear = linear
	_repeat = repeat
	_nearest = nearest
	var zero := PackedFloat32Array()
	zero.resize(buffer_floats)
	_buffer = rd.uniform_buffer_create(buffer_floats * 4, zero.to_byte_array())

## Der Besitzer (Air.gd) gibt den Puffer mit seinen übrigen RIDs frei.
func buffer() -> RID:
	return _buffer

## Je Bild vom Hauptthread: alle Werte von `Params` NACH `cam`, `proj`, `size`
## (die liest der Effekt aus dem Bild selbst), Schnittebenen der Kamera und
## die Schattenkarte der Sonne (ungültig = ohne).
func set_frame(values: PackedFloat32Array, near: float, far: float, shadow: RID) -> void:
	_mutex.lock()
	_frame = values
	_near = near
	_far = far
	_shadow = shadow
	_mutex.unlock()

func _render_callback(_type: int, render_data: RenderData) -> void:
	if _rd == null or not _pipeline.is_valid():
		return
	var buffers := render_data.get_render_scene_buffers() as RenderSceneBuffersRD
	var scene := render_data.get_render_scene_data()
	if buffers == null or scene == null:
		return
	var size := buffers.get_internal_size()
	if size.x == 0 or size.y == 0:
		return
	_mutex.lock()
	var values := _frame
	var near := _near
	var far := _far
	var shadow := _shadow
	_mutex.unlock()
	if values.is_empty():
		return
	var cam := scene.get_cam_transform()
	var proj := scene.get_cam_projection()
	var data := PackedFloat32Array([
		cam.basis.x.x, cam.basis.x.y, cam.basis.x.z, 0.0,
		cam.basis.y.x, cam.basis.y.y, cam.basis.y.z, 0.0,
		cam.basis.z.x, cam.basis.z.y, cam.basis.z.z, 0.0,
		cam.origin.x, cam.origin.y, cam.origin.z, 1.0,
		1.0 / absf(proj.x.x), 1.0 / absf(proj.y.y), near, far,
		size.x, size.y, 1.0 / size.x, 1.0 / size.y])
	data.append_array(values)
	var bytes := data.to_byte_array()
	_rd.buffer_update(_buffer, 0, bytes.size(), bytes)
	var has_shadow := shadow.is_valid() and _rd.texture_is_valid(shadow)
	for view in buffers.get_view_count():
		var uniforms: Array[RDUniform] = [
			_image(0, buffers.get_color_layer(view)),
			_sampled(1, _nearest, buffers.get_depth_layer(view)),
			_sampled(2, _repeat, _cloud_map),
			_sampled(3, _repeat, _cloud_noise),
			_sampled(4, _linear, shadow if has_shadow else _cloud_map),
		]
		var ub := RDUniform.new()
		ub.uniform_type = RenderingDevice.UNIFORM_TYPE_UNIFORM_BUFFER
		ub.binding = 5
		ub.add_id(_buffer)
		uniforms.append(ub)
		var uniform_set := UniformSetCacheRD.get_cache(_shader, 0, uniforms)
		var cl := _rd.compute_list_begin()
		_rd.compute_list_bind_compute_pipeline(cl, _pipeline)
		_rd.compute_list_bind_uniform_set(cl, uniform_set, 0)
		@warning_ignore("integer_division")
		_rd.compute_list_dispatch(cl, (size.x + 7) / 8, (size.y + 7) / 8, 1)
		_rd.compute_list_end()

func _image(binding: int, texture: RID) -> RDUniform:
	var u := RDUniform.new()
	u.uniform_type = RenderingDevice.UNIFORM_TYPE_IMAGE
	u.binding = binding
	u.add_id(texture)
	return u

func _sampled(binding: int, sampler: RID, texture: RID) -> RDUniform:
	var u := RDUniform.new()
	u.uniform_type = RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE
	u.binding = binding
	u.add_id(sampler)
	u.add_id(texture)
	return u
