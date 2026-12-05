## Gischt an Stufen und Kaskaden der Fluss-Bänder (Issue #293).
##
## WO Gischt entsteht, wählt SimRender.RiverSpray aus dem Band-Mesh; die
## Quellen reisen im selben Frame wie die Bänder (`spray`, je Quelle STRIDE
## Floats: x, y, z, Richtung x, Richtung z, Fallhöhe, Breite, Rate). Hier wird
## daraus EIN MultiMesh mit einem Partikel je Instanz; die Bahn rechnet
## `shaders/spray.gdshader` aus der Zeit. Kein GPUParticles3D: das bräuchte
## je Quelle einen eigenen Knoten samt Prozess-Pass, und Compatibility einen
## zweiten Weg (CPUParticles3D). Main.gd ruft nur `setup`, `configure`,
## `upload` und `advance`; `RS_NO_SPRAY` lässt die Gischt weg (A/B).
extends RefCounted

const SprayShader := preload("res://shaders/spray.gdshader")

const STRIDE := 8
## Partikel je Quelle: Rate × Lebenszeit, gedeckelt.
const MIN_PARTICLES := 6
const MAX_PARTICLES := 64
## Anteil der Lebenszeit nach dem Aufschlag, wie AFTER_IMPACT im Shader.
const AFTER_IMPACT := 0.35

var mmi: MultiMeshInstance3D
var mat: ShaderMaterial
var gravity := 0.0
var emitter_count := 0
var particle_count := 0

func setup(parent: Node) -> void:
	mat = ShaderMaterial.new()
	mat.shader = SprayShader
	# Nach dem Wasser (Priorität 0): der Schleier liegt über dem Band.
	mat.render_priority = 1
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_colors = true
	mm.use_custom_data = true
	mm.mesh = quad
	mmi = MultiMeshInstance3D.new()
	mmi.multimesh = mm
	mmi.material_override = mat
	mmi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mmi.extra_cull_margin = 1000.0 # Bahnen liegen im Shader, nicht in der AABB
	parent.add_child(mmi)

func materials() -> Array[ShaderMaterial]:
	return [mat]

## Werte der Gruppe `spray`, die GDScript selbst braucht (Lebenszeit je Quelle).
func configure(calib: Dictionary) -> void:
	gravity = calib.get("spray_gravity", 0.0)

## Partikelzahl einer Quelle: Rate (Partikel/s) über ihre Lebenszeit, die aus
## der Fallhöhe folgt. Statisch für den Godot-Wächter.
static func particles_for(rate: float, drop: float, g: float) -> int:
	var life := sqrt(2.0 * maxf(drop, 0.0) / maxf(g, 1e-4)) * (1.0 + AFTER_IMPACT)
	return clampi(int(round(rate * life)), MIN_PARTICLES, MAX_PARTICLES)

## Neuer Band-Stand: Quellen aus dem Frame in das MultiMesh.
func upload(frame: Dictionary) -> void:
	if not frame.has("spray"):
		return
	var data: PackedFloat32Array = frame["spray"]
	emitter_count = data.size() / STRIDE
	var counts := PackedInt32Array()
	counts.resize(emitter_count)
	var total := 0
	for e in emitter_count:
		var b := e * STRIDE
		counts[e] = particles_for(data[b + 7], data[b + 5], gravity)
		total += counts[e]
	particle_count = total
	var mm := mmi.multimesh
	mm.instance_count = total
	# Feste Streuung je Partikel, damit ein Neubau der Bänder nicht flimmert.
	var rng := RandomNumberGenerator.new()
	var i := 0
	for e in emitter_count:
		var b := e * STRIDE
		var origin := Vector3(data[b], data[b + 1], data[b + 2])
		var custom := Color(data[b + 3], data[b + 4], data[b + 5], data[b + 6])
		rng.seed = hash(Vector2i(int(origin.x * 64.0), int(origin.z * 64.0)))
		for k in counts[e]:
			mm.set_instance_transform(i, Transform3D(Basis.IDENTITY, origin))
			mm.set_instance_custom_data(i, custom)
			# Phase gleichmäßig verteilt plus Zittern: ein stetiger Strom.
			var phase := (float(k) + rng.randf() * 0.8) / float(counts[e])
			mm.set_instance_color(i, Color(phase, rng.randf(), rng.randf(), rng.randf()))
			i += 1
	if OS.has_environment("RS_SPRAY_STATS"):
		_print_stats(data)

func advance(u_time: float) -> void:
	mat.set_shader_parameter("u_time", u_time)

func _print_stats(data: PackedFloat32Array) -> void:
	print("RS_SPRAY_STATS quellen=", emitter_count, " partikel=", particle_count)
	for e in mini(emitter_count, 12):
		var b := e * STRIDE
		print("  spray[%d] x=%.2f y=%.2f z=%.2f fall=%.3f breite=%.3f rate=%.1f" % [
			e, data[b], data[b + 1], data[b + 2], data[b + 5], data[b + 6], data[b + 7]])
