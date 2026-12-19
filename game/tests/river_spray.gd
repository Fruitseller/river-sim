extends SceneTree
## Headless-Wächter für die Gischt an Stufen der Fluss-Bänder (Issue #293):
##   godot --headless --path game --script res://tests/river_spray.gd
## Prüft das Marshalling über den Frame (derselbe Weg wie `Main.gd`):
##  - nach einem Band-Bau trägt der Frame `spray`, je Quelle STRIDE Floats,
##    jede Quelle liegt in der Mitte eines Kantenpaars der Bänder, mit
##    Fallrichtung als Einheitsvektor, Fallhöhe, Breite und Rate > 0 und dem
##    Deckel nicht unter dem Wasser; die Instanzdaten geben die Richtung als
##    Winkel verlustfrei zurück,
##  - `RiverSpray.gd` legt daraus genau die Partikel an, die
##    `particles_for` verlangt,
##  - jede `spray_*`-Uniform des Shaders kommt aus der Gruppe `spray` des
##    Kalibrier-Registers.
## Die Auswahl selbst (Schwellen, Abstand, Rate) prüft
## SimCoreTests/RiverSprayTests.swift. Exit-Code != 0 bei Fehler.

const BuildStamp = preload("res://scripts/BuildStamp.gd")
const Main = preload("res://scripts/Main.gd")
const RiverSpray = preload("res://scripts/RiverSpray.gd")

var done := false
var failed := false

func _process(_delta: float) -> bool:
	if done:
		return true
	done = true
	_run()
	return true

func _check(ok: bool, msg: String) -> void:
	if not ok:
		failed = true
		push_error("FAIL: " + msg)

func _run() -> void:
	if not ClassDB.class_exists("SimNode"):
		push_error("FAIL: SimNode nicht registriert (Projekt importiert? godot --headless --path game --import)")
		quit(1)
		return
	var sim: Object = ClassDB.instantiate("SimNode")
	if not BuildStamp.check(sim):
		quit(1)
		return
	sim.step(4000.0)
	var frame: Dictionary = sim.renderFrame(Main.FRAME_SETTLED, 1.0)
	_check(frame.has("ribbons"), "erster Frame baut die Bänder nicht")
	_check(frame.has("spray"), "Frame mit Band-Bau ohne spray")
	if failed:
		quit(1)
		return
	var data: PackedFloat32Array = frame["spray"]
	var verts: PackedVector3Array = frame["ribbon_verts"]
	var stride := RiverSpray.STRIDE
	_check(data.size() % stride == 0, "spray hat %d Werte, kein Vielfaches von %d" % [data.size(), stride])
	var count := data.size() / stride
	print("spray_emitters=", count)
	_check(count > 0, "keine Gischt-Quelle nach 4000 Jahren")
	var centers := {}
	for v in range(0, verts.size() - 1, 2):
		centers[(verts[v] + verts[v + 1]) * 0.5] = true
	for e in count:
		var b := e * stride
		var pos := Vector3(data[b], data[b + 1], data[b + 2])
		var dir := Vector2(data[b + 3], data[b + 4])
		_check(centers.has(pos), "Quelle %d (%s) liegt auf keinem Kantenpaar der Bänder" % [e, pos])
		_check(absf(dir.length() - 1.0) < 1e-3, "Quelle %d: Fallrichtung %s ist kein Einheitsvektor" % [e, dir])
		_check(data[b + 5] > 0.0 and data[b + 6] > 0.0 and data[b + 7] > 0.0,
			"Quelle %d: Fallhöhe, Breite und Rate müssen > 0 sein" % e)
		_check(data[b + 8] >= data[b + 1],
			"Quelle %d: Deckel %.3f liegt unter dem Wasser %.3f" % [e, data[b + 8], data[b + 1]])
		var back := RiverSpray.instance_custom(data, b)
		_check(Vector2(cos(back.r), sin(back.r)).is_equal_approx(dir.normalized()),
			"Quelle %d: Winkel %.4f gibt die Fallrichtung %s nicht zurück" % [e, back.r, dir])

	# Godot-Seite: Partikel je Quelle und Kalibrierung.
	var spray := RiverSpray.new()
	var parent := Node3D.new()
	root.add_child(parent)
	spray.setup(parent)
	var calib := Main.apply_calibration(sim, "spray", spray.materials())
	spray.configure(calib)
	spray.upload(frame)
	var expected := 0
	for e in count:
		var b := e * stride
		expected += RiverSpray.particles_for(data[b + 7], calib["spray_cycle_seconds"])
	_check(spray.emitter_count == count, "RiverSpray.gd zählt %d Quellen, Frame %d" % [spray.emitter_count, count])
	_check(spray.mmi.multimesh.instance_count == expected,
		"MultiMesh hat %d Partikel, erwartet %d" % [spray.mmi.multimesh.instance_count, expected])
	print("spray_particles=", expected)
	# Instanzdaten: die erste Instanz trägt Ort, Richtung, Fallhöhe und
	# Breite der ersten Quelle. Headless speichert der RenderingServer keine
	# Instanzen (Dummy); geprüft wird dann nur die Zahl oben.
	if count > 0 and DisplayServer.get_name() != "headless":
		var mm := spray.mmi.multimesh
		var o := mm.get_instance_transform(0).origin
		var c := mm.get_instance_custom_data(0)
		_check(o.is_equal_approx(Vector3(data[0], data[1], data[2])),
			"Instanz 0 sitzt bei %s, Quelle 0 bei %s" % [o, Vector3(data[0], data[1], data[2])])
		_check(c.is_equal_approx(RiverSpray.instance_custom(data, 0)),
			"Instanz 0 trägt Zusatzdaten %s" % c)
	var declared := 0
	for u in spray.mat.shader.get_shader_uniform_list():
		var name: String = u["name"]
		if not name.begins_with("spray_"):
			continue
		declared += 1
		_check(calib.has(name), "%s am Kalibrier-Register vorbei" % name)
		_check(spray.mat.get_shader_parameter(name) == calib.get(name), "%s nicht gesetzt" % name)
	_check(declared == calib.size(), "Shader deklariert %d spray_*-Uniforms, Register führt %d" % [declared, calib.size()])
	# Ein Frame ohne Band-Bau lässt die Partikel stehen.
	spray.upload({})
	_check(spray.mmi.multimesh.instance_count == expected, "Frame ohne spray verwirft die Partikel")
	parent.queue_free()
	sim.free()
	if failed:
		quit(1)
		return
	print("RIVER_SPRAY_OK")
	quit(0)
