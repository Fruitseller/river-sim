extends RefCounted
## Tilt-Shift-Tiefenschärfe und Talnebel (#237).
##
## Tiefenschärfe: der Miniatur-Eindruck aus der Optik.
## Eine scharfe Tiefen-Schicht um den Fokuspunkt, davor und dahinter Bokeh
## (Godots Nah- und Fern-Unschärfe zusammen ergeben den Tilt-Shift, s.
## CameraAttributesPractical). Der Fokus liegt auf dem Pinselpunkt, wenn die
## Kuppel steht, sonst auf dem Kameraziel in der Bildmitte; beide liegen auf
## der sichtbaren Fläche. Rein visuell, nichts hier berührt die Sim.
##
## Kopplung: die scharfe Schicht ist ein ANTEIL des Fokusabstands, die Stärke
## wächst mit dem Kameraabstand (Totale = Modell auf dem Tisch, Nahsicht nur
## ein Hauch) und mit flacherem Blick (steil von oben gibt es kaum Tiefe, die
## Schicht wird breiter, damit nicht das halbe Bild verschwimmt).
## Geschmackswerte, Abnahme am Bild (docs/look/c-materials/).

const LookPreset = preload("res://scripts/LookPreset.gd")
const Lighting = preload("res://scripts/Lighting.gd")

## Halbe Breite der scharfen Schicht als Anteil des Fokusabstands: flacher
## Blick (Neigung 0) bzw. steil (Neigung 90°).
const SHARP_HALF_FLAT := 0.16
const SHARP_HALF_STEEP := 0.32
## Übergang in die volle Unschärfe, als Anteil des Fokusabstands.
const NEAR_TRANSITION := 0.45
const FAR_TRANSITION := 0.9
## Unschärfe (Godot `dof_blur_amount`) in der Nahsicht bzw. Totale, dazwischen
## nach Kameraabstand (Welteinheiten ≈ 100 m).
const AMOUNT_NEAR := 0.006
const AMOUNT_FAR := 0.035
const DIST_NEAR := 20.0
const DIST_FAR := 160.0
## Glättung des Fokusabstands (s): der Pinsel springt sonst an jeder Kante
## zwischen Grat und Tal.
const FOCUS_SMOOTH_SECONDS := 0.15

## `performance` ohne Tiefenschärfe (Bokeh ist ein eigener Vollbild-Pass).
static func enabled(quality: String) -> bool:
	return quality != "performance"

static func make_camera_attributes(quality: String) -> CameraAttributesPractical:
	var a := CameraAttributesPractical.new()
	a.dof_blur_near_enabled = enabled(quality)
	a.dof_blur_far_enabled = enabled(quality)
	if enabled(quality):
		# Billigste Form: Box-Bokeh, niedrige Qualität, ohne Jitter. Hexagon
		# in mittlerer Qualität mit Jitter kostete gemessen 3,2 ms je Bild bei
		# 3456×2104 (Zeitraffer, Detail-Kamera, docs/look/c-materials/).
		RenderingServer.camera_attributes_set_dof_blur_bokeh_shape(
			RenderingServer.DOF_BOKEH_BOX)
		RenderingServer.camera_attributes_set_dof_blur_quality(
			RenderingServer.DOF_BLUR_QUALITY_LOW, false)
	return a

## Zielwerte der Tiefenschärfe für Fokusabstand `focus` (Kamera → Fokuspunkt),
## Kameraabstand `cam_dist` und Neigung `pitch` (Radiant, 0 = waagerecht).
static func dof_for(focus: float, cam_dist: float, pitch: float) -> Dictionary:
	var steep := clampf(sin(pitch), 0.0, 1.0)
	var half := lerpf(SHARP_HALF_FLAT, SHARP_HALF_STEEP, steep)
	var t := smoothstep(DIST_NEAR, DIST_FAR, cam_dist)
	return {
		"near": focus * (1.0 - half),
		"near_transition": focus * NEAR_TRANSITION,
		"far": focus * (1.0 + half),
		"far_transition": focus * FAR_TRANSITION,
		"amount": lerpf(AMOUNT_NEAR, AMOUNT_FAR, t),
	}

## Talnebel (game/shaders/valley_fog.gdshader): Lagen über dem geglätteten
## Gelände, sichtbar nur, wo das Gelände darunter abfällt (Täler, Becken,
## Meer). Stärke nach Kameraabstand: in der Nahsicht aus, damit `nah` keinen
## Kontrast verliert (Look-Iterationen 9 und 17 verloren mit Dunst überall).
const FOG_LAYERS := 2
const FOG_GRID := 96
const FOG_DIST_LO := 18.0
const FOG_DIST_HI := 60.0
## Kantenlänge der Nebel-Ebene relativ zur Welt: über den Inselrand hinaus,
## der Dunst liegt auch flach über dem Meer. Die Kantenblende im Shader
## bezieht sich auf die halbe Kantenlänge (Uniform `fog_half_size`).
const FOG_EXTENT := 1.6
## Sonnenfarbe, aufgehellt: der Nebel streut das warme Licht.
const FOG_COLOR := Color(1.05, 1.0, 0.92)
## Zeichenreihenfolge der transparenten Flächen: Flussbänder (Priorität 0),
## Gischt an den Stufen (RiverSpray.gd, SPRAY_PRIORITY), dann der Nebel, die
## Wolkenkörper über den Kämmen danach (Main.gd hebt sie auf CLOUD_PRIORITY),
## die Pinselkuppel zuletzt (RENDER_PRIORITY_MAX). Eigene Stufen statt
## gleicher Priorität: Godot sortierte sonst nach der AABB-Mitte, und die
## liegt bei Gischt und Nebel beide etwa in der Weltmitte (Review #302).
const SPRAY_PRIORITY := 1
const FOG_PRIORITY := 2
const CLOUD_PRIORITY := 3

var attrs: CameraAttributesPractical
var fog: Node3D
var _fog_mats: Array[ShaderMaterial] = []
var _focus := -1.0
## Stärke des Talnebels (Faktor auf die Abstands-Rampe). Mit „Licht und Luft"
## 0: von oben lagen seine Lagen als graue Flecken über dem Talboden (#341,
## Bildvergleich in docs/look-hillclimb/341-gen/README.md), die Tiefe trägt
## dort die Luftperspektive. `RS_LOOK_SET` mit `valley_fog` überschreibt.
var _valley_fog_gain := 1.0

func _init(cam: Camera3D, quality: String) -> void:
	attrs = make_camera_attributes(quality)
	cam.attributes = attrs

## Nebel-Lagen als eigener Knoten; `performance` ohne. Die Höhentextur
## bindet Main.gd (FieldTexture.mirror_to auf `fog_materials()`).
func make_valley_fog(quality: String, world_size: float, hscale: float, grid_n: int,
		sea_y: float) -> Node3D:
	fog = Node3D.new()
	fog.name = "ValleyFog"
	_valley_fog_gain = float(LookPreset.value("valley_fog", 0.0 if Lighting.air(quality) else 1.0))
	fog.visible = enabled(quality) and _valley_fog_gain > 0.0
	var shader: Shader = load("res://shaders/valley_fog.gdshader")
	for i in FOG_LAYERS:
		var mi := MeshInstance3D.new()
		var plane := PlaneMesh.new()
		plane.size = Vector2(world_size, world_size) * FOG_EXTENT
		plane.subdivide_width = FOG_GRID
		plane.subdivide_depth = FOG_GRID
		mi.mesh = plane
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		mi.extra_cull_margin = 200.0 # die Lagen liegen per Vertex-Shader in der Höhe
		var mat := ShaderMaterial.new()
		mat.shader = shader
		# Nach den Flussbändern (ebenfalls transparent) zeichnen: sonst lägen
		# die Bänder auf dem Nebel statt darunter.
		mat.render_priority = FOG_PRIORITY
		mat.set_shader_parameter("world_size", world_size)
		mat.set_shader_parameter("fog_half_size", plane.size.x * 0.5)
		mat.set_shader_parameter("grid_n", float(grid_n))
		mat.set_shader_parameter("hscale", hscale)
		mat.set_shader_parameter("sea_y", sea_y)
		mat.set_shader_parameter("fog_layer", float(i) / float(max(FOG_LAYERS - 1, 1)))
		mat.set_shader_parameter("fog_strength", 0.0)
		mat.set_shader_parameter("u_time", 0.0)
		mat.set_shader_parameter("fog_ref_dist", 100.0)
		# Wolkenmeer und Farbe des Entwurfs (#341, scripts/LookPreset.gd).
		mat.set_shader_parameter("cloud_sea", LookPreset.value("cloud_sea", 0.0))
		mat.set_shader_parameter("fog_color", LookPreset.value("fog_color", FOG_COLOR))
		mi.material_override = mat
		fog.add_child(mi)
		_fog_mats.append(mat)
	return fog

## Hangnebel (game/shaders/mist_wisps.gdshader, #341): ein festes Raster von
## Karten, WO Schwaden hängen, entscheidet der Shader aus der Höhe. Abstand
## der Kartenmitten in Welteinheiten (≈ 100 m); die Zahl folgt der Weltgröße.
const MIST_SPACING := 1.6
## Warmweiß wie der Talnebel, etwas heller: die Schwaden stehen in der Sonne.
const MIST_COLOR := Color(1.0, 0.97, 0.92)
## Stärke in der Nahsicht bzw. Totale (Kameraabstand wie beim Talnebel). Anders
## als der Talnebel auch nah sichtbar: Schwaden an der Flanke nehmen keinen
## Kontrast vom Talboden, sie verdecken nur Teile der Wand.
const MIST_NEAR := 0.85
const MIST_FAR := 1.0
## Flankenband (relative Lage zwischen Tal 0 und Grat 1), Schwellen der Bänke
## im Rauschen und Deckkraft; die Entwürfe (scripts/LookPreset.gd) verschieben
## sie, `alpin` etwa legt die Karten als Wolkenmeer in die Täler.
const MIST_BAND := Vector2(0.18, 0.62)
const MIST_BANK := Vector2(0.36, 0.70)
const MIST_OPACITY := 0.62

## Küstennebel (game/shaders/coast_fog.gdshader, #341): waagerechte Lagen knapp
## über dem Meer, nur wenn der Entwurf `coast_fog` > 0 setzt (Standard 0: kein
## Knoten, kein Shader). Sie hängen als Kinder am Hangnebel und teilen dessen
## Sichtbarkeit und `RS_MIST`.
const COAST_LAYERS := 3
const COAST_GRID := 72
## Kühles Weiß: die Bank liegt unter Bewölkung, nicht in der Abendsonne.
const COAST_COLOR := Color(0.93, 0.95, 0.96)
## Oberkante der Bank über dem Meer (Welteinheiten) und Schwellen der Bänke.
const COAST_TOP := 1.3
const COAST_BANK := Vector2(0.52, 0.74)

var mist: MultiMeshInstance3D
var _mist_mat: ShaderMaterial
var _coast_mats: Array[ShaderMaterial] = []

func make_mist(quality: String, world_size: float, hscale: float, grid_n: int,
		sea_y: float) -> MultiMeshInstance3D:
	mist = MultiMeshInstance3D.new()
	mist.name = "MistWisps"
	mist.visible = enabled(quality)
	mist.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.mesh = quad
	var cells := int(ceil(world_size / MIST_SPACING))
	mm.instance_count = cells * cells
	var half := world_size * 0.5
	for j in cells:
		for i in cells:
			var x := -half + (float(i) + 0.5) * MIST_SPACING
			var z := -half + (float(j) + 0.5) * MIST_SPACING
			mm.set_instance_transform(j * cells + i, Transform3D(Basis(), Vector3(x, 0.0, z)))
	mist.multimesh = mm
	# Die Karten liegen per Vertex-Shader in der Höhe.
	mist.custom_aabb = AABB(Vector3(-half, -5.0, -half), Vector3(world_size, hscale + 10.0, world_size))
	_mist_mat = ShaderMaterial.new()
	_mist_mat.shader = load("res://shaders/mist_wisps.gdshader")
	_mist_mat.render_priority = FOG_PRIORITY
	_mist_mat.set_shader_parameter("world_size", world_size)
	_mist_mat.set_shader_parameter("grid_n", float(grid_n))
	_mist_mat.set_shader_parameter("hscale", hscale)
	_mist_mat.set_shader_parameter("sea_y", sea_y)
	_mist_mat.set_shader_parameter("u_time", 0.0)
	_mist_mat.set_shader_parameter("mist_color", MIST_COLOR)
	_mist_mat.set_shader_parameter("mist_strength", MIST_NEAR)
	_mist_mat.set_shader_parameter("mist_spacing", MIST_SPACING)
	_mist_mat.set_shader_parameter("mist_band", LookPreset.value("mist_band", MIST_BAND))
	_mist_mat.set_shader_parameter("mist_bank", LookPreset.value("mist_bank", MIST_BANK))
	_mist_mat.set_shader_parameter("mist_size", LookPreset.value("mist_size", 1.0))
	_mist_mat.set_shader_parameter("mist_opacity", LookPreset.value("mist_opacity", MIST_OPACITY))
	_mist_mat.set_shader_parameter("mist_coast", LookPreset.value("mist_coast", 0.0))
	mist.material_override = _mist_mat
	var coast: float = LookPreset.value("coast_fog", 0.0)
	if coast > 0.0:
		_add_coast_fog(coast, world_size, hscale, grid_n, sea_y)
	return mist

func _add_coast_fog(strength: float, world_size: float, hscale: float, grid_n: int,
		sea_y: float) -> void:
	var shader: Shader = load("res://shaders/coast_fog.gdshader")
	var to_sun := Lighting.sun_direction()
	for i in COAST_LAYERS:
		var mi := MeshInstance3D.new()
		var plane := PlaneMesh.new()
		plane.size = Vector2(world_size, world_size) * FOG_EXTENT
		plane.subdivide_width = COAST_GRID
		plane.subdivide_depth = COAST_GRID
		mi.mesh = plane
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		mi.extra_cull_margin = 200.0 # die Lagen liegen per Vertex-Shader in der Höhe
		var mat := ShaderMaterial.new()
		mat.shader = shader
		mat.render_priority = FOG_PRIORITY
		mat.set_shader_parameter("world_size", world_size)
		mat.set_shader_parameter("fog_half_size", plane.size.x * 0.5)
		mat.set_shader_parameter("grid_n", float(grid_n))
		mat.set_shader_parameter("hscale", hscale)
		mat.set_shader_parameter("sea_y", sea_y)
		mat.set_shader_parameter("u_time", 0.0)
		mat.set_shader_parameter("fog_color", COAST_COLOR)
		mat.set_shader_parameter("fog_layer", float(i) / float(max(COAST_LAYERS - 1, 1)))
		mat.set_shader_parameter("coast_fog", strength)
		mat.set_shader_parameter("coast_fog_top", LookPreset.value("coast_fog_top", COAST_TOP))
		mat.set_shader_parameter("coast_fog_bank", LookPreset.value("coast_fog_bank", COAST_BANK))
		mat.set_shader_parameter("sun_xz", Vector2(to_sun.x, to_sun.z).normalized())
		mi.material_override = mat
		mist.add_child(mi)
		_coast_mats.append(mat)

## Meeresspiegel (Welt-Y) aller Nebel-Materialien nachziehen, wenn eine
## geladene Welt einen anderen mitbringt (Main._load_world).
func set_sea_y(y: float) -> void:
	for mat in fog_materials():
		mat.set_shader_parameter("sea_y", y)

func fog_materials() -> Array[ShaderMaterial]:
	var mats := _fog_mats.duplicate()
	if _mist_mat != null:
		mats.append(_mist_mat)
	mats.append_array(_coast_mats)
	return mats

## Je Bild aus Main._update_camera: `focus_point` auf der sichtbaren Fläche,
## `u_time` die Shader-Uhr von Main (steht im Leerlauf, läuft im Zeitraffer
## schneller, ist in Aufnahmen gepinnt) wie für Wasser und Wolken.
func update(cam: Camera3D, focus_point: Vector3, cam_dist: float, pitch: float,
		delta: float, u_time: float) -> void:
	var f := cam.global_position.distance_to(focus_point)
	if _focus < 0.0 or delta <= 0.0:
		_focus = f
	else:
		_focus = lerpf(_focus, f, 1.0 - exp(-delta / FOCUS_SMOOTH_SECONDS))
	if fog != null and fog.visible:
		var strength := smoothstep(FOG_DIST_LO, FOG_DIST_HI, cam_dist) * _valley_fog_gain
		for mat in _fog_mats:
			mat.set_shader_parameter("fog_strength", strength)
			mat.set_shader_parameter("u_time", u_time)
			mat.set_shader_parameter("fog_ref_dist", _focus)
	if mist != null and mist.visible:
		_mist_mat.set_shader_parameter("mist_strength",
			lerpf(MIST_NEAR, MIST_FAR, smoothstep(FOG_DIST_LO, FOG_DIST_HI, cam_dist)))
		_mist_mat.set_shader_parameter("u_time", u_time)
		for mat in _coast_mats:
			mat.set_shader_parameter("u_time", u_time)
	if not attrs.dof_blur_far_enabled:
		return
	var d := dof_for(_focus, cam_dist, pitch)
	attrs.dof_blur_near_distance = d["near"]
	attrs.dof_blur_near_transition = d["near_transition"]
	attrs.dof_blur_far_distance = d["far"]
	attrs.dof_blur_far_transition = d["far_transition"]
	attrs.dof_blur_amount = d["amount"]
