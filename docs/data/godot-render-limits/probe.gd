extends SceneTree
# Prüft drei Godot-Grenzen aus docs/research-river-rendering.md (§ Godot-Grenzen).
# T1: Liegt ein Objekt je Transparenz-Modus in hint_depth_texture?
# T2: Liegt es in hint_screen_texture?
# T3: Bekommt ein spiegelnder Boden je Transparenz-Modus SSR? (nur Forward+)
# Aufruf (mit Fenster, sonst kein RenderingDevice):
#   "$GODOT" --path docs/data/godot-render-limits --script res://probe.gd
#   "$GODOT" --path docs/data/godot-render-limits --rendering-method gl_compatibility --script res://probe.gd
# PROBE_OUT=<Ordner> legt die Bilder ab.

const SZ := 256
var out_dir := ""

func _initialize() -> void:
	out_dir = OS.get_environment("PROBE_OUT")
	_run.call_deferred()

func _quad(size: Vector2, pos: Vector3, mat: Material) -> MeshInstance3D:
	var m := MeshInstance3D.new()
	var q := QuadMesh.new()
	q.size = size
	m.mesh = q
	m.position = pos
	m.material_override = mat
	return m

func _std(col: Color, transp: int, extra := {}) -> StandardMaterial3D:
	var s := StandardMaterial3D.new()
	s.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	s.albedo_color = col
	s.transparency = transp
	for k in extra:
		s.set(k, extra[k])
	return s

func _probe_mat(code: String) -> ShaderMaterial:
	var sh := Shader.new()
	sh.code = code
	var m := ShaderMaterial.new()
	m.shader = sh
	if code.contains("gl_ndc"):
		m.set_shader_parameter("gl_ndc", RenderingServer.get_current_rendering_method() == "gl_compatibility")
	m.render_priority = 100
	return m

const DEPTH_PROBE := """
shader_type spatial;
render_mode unshaded, depth_draw_never, depth_test_disabled, cull_disabled;
uniform sampler2D depth_tex : hint_depth_texture, filter_nearest;
uniform bool gl_ndc;
void fragment() {
	float d = texture(depth_tex, SCREEN_UV).r;
	vec4 ndc = vec4(SCREEN_UV * 2.0 - 1.0, gl_ndc ? d * 2.0 - 1.0 : d, 1.0);
	vec4 v = INV_PROJECTION_MATRIX * ndc;
	float lin = -v.z / v.w;
	ALBEDO = vec3(lin / 20.0);
	ALPHA = 1.0;
}
"""

const SCREEN_PROBE := """
shader_type spatial;
render_mode unshaded, depth_draw_never, depth_test_disabled, cull_disabled;
uniform sampler2D screen_tex : hint_screen_texture, filter_nearest;
void fragment() {
	ALBEDO = texture(screen_tex, SCREEN_UV).rgb;
	ALPHA = 1.0;
}
"""

func _viewport(env: Environment) -> SubViewport:
	var vp := SubViewport.new()
	vp.size = Vector2i(SZ, SZ)
	vp.own_world_3d = true
	vp.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	vp.msaa_3d = Viewport.MSAA_DISABLED
	var we := WorldEnvironment.new()
	we.environment = env
	vp.add_child(we)
	root.add_child(vp)
	return vp

func _grab(vp: SubViewport) -> Image:
	for i in 6:
		await RenderingServer.frame_post_draw
	var img := vp.get_texture().get_image()
	img.convert(Image.FORMAT_RGBF)
	return img

func _flat_env() -> Environment:
	var e := Environment.new()
	e.background_mode = Environment.BG_COLOR
	e.background_color = Color(0, 0, 0)
	e.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	return e

# Szene: blaue opake Wand bei z=-10 (ganzes Bild), Testobjekt bei z=-5 nur links.
func _t1_t2(probe_code: String, label: String, test_mat: Material) -> Array:
	var vp := _viewport(_flat_env())
	var cam := Camera3D.new()
	cam.fov = 60
	vp.add_child(cam)
	vp.add_child(_quad(Vector2(40, 40), Vector3(0, 0, -10), _std(Color(0, 0, 1), BaseMaterial3D.TRANSPARENCY_DISABLED)))
	vp.add_child(_quad(Vector2(10, 10), Vector3(-5, 0, -5), test_mat))
	vp.add_child(_quad(Vector2(10, 10), Vector3(0, 0, -1), _probe_mat(probe_code)))
	var img: Image = await _grab(vp)
	if out_dir != "":
		img.save_png(out_dir + "/" + label + ".png")
	var left := img.get_pixel(SZ / 4, SZ / 2)
	var right := img.get_pixel(3 * SZ / 4, SZ / 2)
	vp.queue_free()
	return [left, right]

func _t3(transp: int, ssr: bool, label: String) -> float:
	var e := Environment.new()
	e.background_mode = Environment.BG_COLOR
	e.background_color = Color(0, 0, 0)
	e.ambient_light_source = Environment.AMBIENT_SOURCE_DISABLED
	e.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	e.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	e.ssr_enabled = ssr
	e.ssr_max_steps = 128
	var vp := _viewport(e)
	var cam := Camera3D.new()
	cam.fov = 60
	cam.position = Vector3(0, 1.5, 4)
	vp.add_child(cam)
	cam.look_at(Vector3(0, 0.5, -2))
	# Spiegelnder Boden
	var floor_mat := StandardMaterial3D.new()
	floor_mat.albedo_color = Color(0.05, 0.05, 0.05, 0.95 if transp != BaseMaterial3D.TRANSPARENCY_DISABLED else 1.0)
	floor_mat.metallic = 1.0
	floor_mat.roughness = 0.0
	floor_mat.transparency = transp
	var fl := _quad(Vector2(30, 30), Vector3(0, 0, -2), floor_mat)
	fl.rotation_degrees = Vector3(-90, 0, 0)
	vp.add_child(fl)
	# Helle, selbstleuchtende Wand hinten (über dem Boden)
	var wall := _std(Color(1, 1, 1), BaseMaterial3D.TRANSPARENCY_DISABLED)
	vp.add_child(_quad(Vector2(6, 2), Vector3(0, 1.5, -5), wall))
	var img: Image = await _grab(vp)
	if out_dir != "":
		img.save_png(out_dir + "/" + label + ".png")
	# Helligkeit im unteren Bilddrittel (nur Boden + Spiegelung)
	var s := 0.0
	for y in range(2 * SZ / 3, SZ):
		for x in SZ:
			var c := img.get_pixel(x, y)
			s += c.r + c.g + c.b
	vp.queue_free()
	return s / float(SZ * SZ / 3)

func _run() -> void:
	await process_frame
	print("PROBE renderer=", RenderingServer.get_current_rendering_method(), " device=", RenderingServer.get_video_adapter_name())
	var red := Color(1, 0, 0, 0.9)
	var variants := {
		"alpha_blend": _std(red, BaseMaterial3D.TRANSPARENCY_ALPHA),
		"alpha_blend_depth_always": _std(red, BaseMaterial3D.TRANSPARENCY_ALPHA, {"depth_draw_mode": BaseMaterial3D.DEPTH_DRAW_ALWAYS}),
		"alpha_depth_prepass": _std(red, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS),
		"alpha_scissor": _std(red, BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR),
		"alpha_hash": _std(red, BaseMaterial3D.TRANSPARENCY_ALPHA_HASH),
		"opaque": _std(Color(1, 0, 0), BaseMaterial3D.TRANSPARENCY_DISABLED),
	}
	for name in variants:
		var d: Array = await _t1_t2(DEPTH_PROBE, "t1_depth_" + name, variants[name])
		# Rohwerte; unter Forward+ sRGB-kodiert gelesen. Gewertet wird nur, ob links
		# (Testobjekt bei 5 m) etwas anderes steht als rechts (Wand bei 10 m).
		var inside: bool = absf(d[0].r - d[1].r) > 0.02
		print("T1 depth  %-26s links=%.3f rechts=%.3f -> %s" % [name, d[0].r, d[1].r, "IM Depth-Puffer" if inside else "NICHT im Depth-Puffer"])
		var s: Array = await _t1_t2(SCREEN_PROBE, "t2_screen_" + name, variants[name])
		var c: Color = s[0]
		print("T2 screen %-26s links=(%.2f,%.2f,%.2f) -> %s" % [name, c.r, c.g, c.b, "IM Screen-Puffer" if c.r > 0.5 else "NICHT im Screen-Puffer"])
	if RenderingServer.get_current_rendering_method() != "gl_compatibility":
		var base := await _t3(BaseMaterial3D.TRANSPARENCY_DISABLED, false, "t3_opaque_nossr")
		var op := await _t3(BaseMaterial3D.TRANSPARENCY_DISABLED, true, "t3_opaque_ssr")
		var tr_base := await _t3(BaseMaterial3D.TRANSPARENCY_ALPHA, false, "t3_alpha_nossr")
		var tr := await _t3(BaseMaterial3D.TRANSPARENCY_ALPHA, true, "t3_alpha_ssr")
		var pp := await _t3(BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS, true, "t3_prepass_ssr")
		print("T3 SSR opak:        ohne=%.4f mit=%.4f" % [base, op])
		print("T3 SSR alpha:       ohne=%.4f mit=%.4f" % [tr_base, tr])
		var hs := await _t3(BaseMaterial3D.TRANSPARENCY_ALPHA_HASH, true, "t3_hash_ssr")
		var sc := await _t3(BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR, true, "t3_scissor_ssr")
		print("T3 SSR depth_prepass: mit=%.4f" % pp)
		print("T3 SSR alpha_hash:    mit=%.4f" % hs)
		print("T3 SSR alpha_scissor: mit=%.4f" % sc)
	print("PROBE_DONE")
	quit(0)
