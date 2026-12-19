## Gischt an Stufen und Kaskaden der Fluss-Bänder (Issue #293).
##
## WO Gischt entsteht, wählt SimRender.RiverSpray aus dem Band-Mesh; die
## Quellen reisen im selben Frame wie die Bänder (`spray`, je Quelle STRIDE
## Floats: x, y, z, Richtung x, Richtung z, Fallhöhe, Breite, Rate, Deckel).
## Hier wird daraus EIN MultiMesh mit einem Partikel je Instanz; die Bahn rechnet
## `shaders/spray.gdshader` aus der Zeit. Kein GPUParticles3D: das bräuchte
## je Quelle einen eigenen Knoten samt Prozess-Pass, und Compatibility einen
## zweiten Weg (CPUParticles3D). Main.gd ruft nur `setup`, `configure`,
## `upload` und `advance`; `RS_NO_SPRAY` lässt die Gischt weg (A/B).
extends RefCounted

const SprayShader := preload("res://shaders/spray.gdshader")
const Atmosphere := preload("res://scripts/Atmosphere.gd")

const STRIDE := 9
const GOLDEN := 0.6180339887
## Phasenversatz je Quelle (Zyklen je Welt-Einheit in x bzw. z), stetig im
## Ort: Ohne ihn liefe Partikel k an jeder Quelle im Gleichtakt mit derselben
## Querlage und demselben Wurf, alle Quellen im Bild wären Klone. Wandert
## eine Quelle beim Band-Bau um eine Zelle (0,156), verschiebt sich ihre Phase
## nur um ~0,05 bis 0,07 Zyklen statt neu zu würfeln; Quellen im Mindestabstand
## (6 Zellen) liegen rund ein Viertel Zyklus auseinander (Review #302).
const PHASE_PER_X := 0.31
const PHASE_PER_Z := 0.47
## Partikel je Quelle: Rate × Zyklusdauer, ohne eigene Grenzen. Die Rate
## kommt aus SimRender auf höchstens `SprayRender.rateMax` geklemmt (64
## Partikel) und mit der Band-Deckkraft ausgeblendet; eine fast ausgeblendete
## Quelle hat damit 0 Partikel, die Gischt blendet bis zum Ende mit.
var mmi: MultiMeshInstance3D
var mat: ShaderMaterial
var cycle_seconds := 0.0
## Streuung je Partikel-Index (Phase-Zittern, Querlage, Wurf, Rang), fest:
## ein Band-Bau verschiebt die Quellen nur, er würfelt sie nicht neu.
var _jitter := PackedFloat32Array()
var emitter_count := 0
var particle_count := 0

func setup(parent: Node) -> void:
	mat = ShaderMaterial.new()
	mat.shader = SprayShader
	# Eigene Stufe zwischen Bändern und Talnebel (Atmosphere.gd).
	mat.render_priority = Atmosphere.SPRAY_PRIORITY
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

## Wert der Gruppe `spray`, den GDScript selbst braucht: die Zyklusdauer,
## mit der auch der Shader die Phase rechnet.
func configure(calib: Dictionary) -> void:
	cycle_seconds = calib.get("spray_cycle_seconds", 0.0)

## Partikelzahl einer Quelle: Rate (Partikel/s) über die Zyklusdauer, in der
## jedes Partikel einmal fällt. Statisch für den Godot-Wächter.
static func particles_for(rate: float, cycle: float) -> int:
	return int(round(rate * cycle))

## Neuer Band-Stand: Quellen aus dem Frame in das MultiMesh. Je Instanz drei
## `set_instance_*`-Aufrufe; ein in GDScript gefüllter `MultiMesh.buffer` war
## im Deckelfall (96 × 64 Partikel) gemessen langsamer, s.
## `docs/look/river-spray/README.md` § Hochladen.
func upload(frame: Dictionary) -> void:
	if not frame.has("spray"):
		return
	var data: PackedFloat32Array = frame["spray"]
	emitter_count = data.size() / STRIDE
	var counts := PackedInt32Array()
	counts.resize(emitter_count)
	var total := 0
	var most := 0
	for e in emitter_count:
		var b := e * STRIDE
		counts[e] = particles_for(data[b + 7], cycle_seconds)
		total += counts[e]
		most = maxi(most, counts[e])
	particle_count = total
	_ensure_jitter(most)
	var mm := mmi.multimesh
	mm.instance_count = total
	var i := 0
	for e in emitter_count:
		var b := e * STRIDE
		var n := counts[e]
		var place := Transform3D(Basis.IDENTITY, Vector3(data[b], data[b + 1], data[b + 2]))
		var custom := instance_custom(data, b)
		var shift := data[b] * PHASE_PER_X + data[b + 2] * PHASE_PER_Z
		for k in n:
			var j := k * 4
			mm.set_instance_transform(i, place)
			mm.set_instance_custom_data(i, custom)
			# Phase nach dem goldenen Schnitt (k · 0,618… mod 1): für jede
			# Partikelzahl gleichmäßig verteilt und unabhängig von ihr, ein
			# Band-Bau mit anderem `n` lässt die Phasen der übrigen Partikel
			# stehen (Review #302); dazu wenig Zittern und der Versatz der
			# Quelle. Querlage, Wurf-Streuung, Rang.
			mm.set_instance_color(i, Color(fposmod(float(k) * GOLDEN + _jitter[j] * 0.1 + shift, 1.0),
				_jitter[j + 1], _jitter[j + 2], _jitter[j + 3]))
			i += 1
	if OS.has_environment("RS_SPRAY_STATS"):
		_print_stats(data)

## INSTANCE_CUSTOM einer Quelle ab `b`: Fallrichtung als Winkel, Fallhöhe,
## Breite und Abstand des Band-Deckels über dem Wasser an der Kante
## (spray.gdshader). Der Winkel macht den vierten Kanal für den Deckel frei.
## Statisch für den Godot-Wächter.
static func instance_custom(data: PackedFloat32Array, b: int) -> Color:
	return Color(atan2(data[b + 4], data[b + 3]), data[b + 5], data[b + 6],
		maxf(data[b + 8] - data[b + 1], 0.0))

## Wächst nur; derselbe Seed, also bleibt die Tabelle vorn gleich.
func _ensure_jitter(n: int) -> void:
	if _jitter.size() >= n * 4:
		return
	var rng := RandomNumberGenerator.new()
	rng.seed = 293
	_jitter.resize(n * 4)
	for i in _jitter.size():
		_jitter[i] = rng.randf()

func advance(u_time: float) -> void:
	mat.set_shader_parameter("u_time", u_time)

func _print_stats(data: PackedFloat32Array) -> void:
	print("RS_SPRAY_STATS quellen=", emitter_count, " partikel=", particle_count)
	for e in mini(emitter_count, 12):
		var b := e * STRIDE
		print("  spray[%d] x=%.2f y=%.2f z=%.2f fall=%.3f breite=%.3f rate=%.1f" % [
			e, data[b], data[b + 1], data[b + 2], data[b + 5], data[b + 6], data[b + 7]])
