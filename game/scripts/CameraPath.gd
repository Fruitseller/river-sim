extends RefCounted
## Kamerafahrt für den Vergleich mit dem Rust-Renderer (Issue #344).
##
##   RS_PATH=<orbits.json> RS_PATH_VIDEO=<datei.mp4> godot --path game --maximized --fixed-fps 60
##   RS_PATH=<orbits.json> RS_PATH_TIMING=<datei.json> godot --path game --maximized --disable-vsync
##
## Die Tabelle schreibt `rr path <export> --path fluss --resolved <orbits.json>`:
## je Bild Ziel, Abstand, Gier und Nick absolut, also dieselben Größen wie
## `Main.cam_*`. Je gerendertem Bild gilt genau eine Zeile, unabhängig von der
## Bildrate. Ohne `RS_PATH` legt `Main.gd` dieses Objekt nicht an.
##
## Vor dem Start hält die Kamera auf der ersten Zeile, bis die Hintergrund-
## Pässe (Verfeinerung, Schattenkarte, Küste, Himmelskarte) fertig sind.
## Aufnahme und Messung laufen bei stehender Simulation, ohne Bedienung und Pinsel.
##
## - `RS_PATH_VIDEO` schickt jedes Bild roh an ffmpeg (H.264, halbe Breite;
##   `RS_PATH_WIDTH` und `RS_PATH_CRF` ändern das, volle Größe braucht über 1 GB).
## - `RS_PATH_OUT=<ordner>` speichert `NNNN.png`, mit `RS_PATH_KEEP="2-2.5,12-13"`
##   nur diese Sekunden-Abschnitte (ein Bild der Fahrt hat rund 14 MB).
## - `RS_PATH_TIMING` misst statt aufzunehmen: Abstände zwischen zwei Bildern
##   nach `WARMUP_FRAMES`. GPU-Zeiten gibt es nicht: Godots Zeitstempel liefern
##   unter Metal 0. Eine Tabelle mit einer Zeile (`--path kamera`) steht
##   dafür `RS_PATH_SECONDS` lang (Standard 10).

const RenderScale = preload("res://scripts/RenderScale.gd")

const SETTLE_FRAMES := 60
const WARMUP_FRAMES := 120

var main: Node
var frames: Array = []
var fps := 60.0
var timing := ""
var out_dir := ""
var keep: Array[Vector2] = []

var _index := -1 # -1 = noch auf der ersten Zeile einschwingen
var _calm := 0
var _pipe: Dictionary = {}
var _intervals: PackedFloat64Array = []
var _last_usec := 0
var _started_usec := 0
var _warm := 0

func _init(p_main: Node, table: String) -> void:
	main = p_main
	var data: Variant = JSON.parse_string(FileAccess.get_file_as_string(table))
	if data is Dictionary:
		frames = data.get("frames", [])
		fps = data.get("fps", 60.0)
	if frames.is_empty():
		push_error("RS_PATH: %s enthält keine Orbit-Tabelle (rr path … --resolved)" % table)
		main.get_tree().quit(1)
		return
	timing = OS.get_environment("RS_PATH_TIMING")
	out_dir = OS.get_environment("RS_PATH_OUT")
	if not out_dir.is_empty():
		DirAccess.make_dir_recursive_absolute(out_dir)
	for part in OS.get_environment("RS_PATH_KEEP").split(",", false):
		var ends := part.split("-")
		keep.append(Vector2(float(ends[0]), float(ends[ends.size() - 1])))

## Aus `Main._process`, vor allem anderen: das Bild der vorigen Zeile ist
## gezeichnet und wird abgeholt, dann gilt die nächste.
func advance() -> void:
	if frames.is_empty():
		return
	if _index < 0:
		_pose(0)
		_calm = 0 if _busy() else _calm + 1
		if _calm < SETTLE_FRAMES:
			return
		_index = 0
		_started_usec = Time.get_ticks_usec()
		return
	if timing.is_empty():
		_capture()
		_next()
	else:
		_measure()

func _pose(k: int) -> void:
	var f: Dictionary = frames[k]
	main.cam_target = Vector3(f["target"][0], f["target"][1], f["target"][2])
	main.cam_dist = f["dist"]
	main.cam_yaw = f["yaw"]
	main.cam_pitch = f["pitch"]

func _busy() -> bool:
	return (main.amplifier != null and (main.amplifier.busy() or main.relief_mix < 1.0)) \
		or (main.sun_bake != null and main.sun_bake.busy()) \
		or (main.air != null and main.air.busy()) \
		or (main.coast_field != null and main.coast_field.busy())

func _next() -> void:
	_index += 1
	if _index >= frames.size():
		_finish()
		return
	_pose(_index)

func _capture() -> void:
	var img: Image = main.get_viewport().get_texture().get_image()
	if img.get_format() != Image.FORMAT_RGBA8:
		img.convert(Image.FORMAT_RGBA8)
	var video := OS.get_environment("RS_PATH_VIDEO")
	if not video.is_empty():
		if _pipe.is_empty():
			_pipe = _encoder(video, img.get_size())
		if not _pipe.is_empty():
			(_pipe["stdio"] as FileAccess).store_buffer(img.get_data())
	if not out_dir.is_empty() and _kept(_index / fps):
		img.save_png(out_dir.path_join("%04d.png" % _index))
	if _index == 0:
		print("RS_PATH_BEDINGUNGEN ", _conditions())

func _kept(t: float) -> bool:
	return keep.is_empty() or keep.any(func(r: Vector2) -> bool: return t >= r.x - 1e-4 and t <= r.y + 1e-4)

## Gleiche Einstellungen wie `rr path --mp4` (experiments/river-renderer/crates/viewer/src/path.rs).
func _encoder(file: String, size: Vector2i) -> Dictionary:
	# Godot erbt unter macOS nicht immer den PATH der Shell.
	var exe := OS.get_environment("RS_FFMPEG")
	var width := OS.get_environment("RS_PATH_WIDTH")
	var crf := OS.get_environment("RS_PATH_CRF")
	var target := int(width) if width.is_valid_int() else size.x / 4 * 2
	var pipe := OS.execute_with_pipe(exe if not exe.is_empty() else "ffmpeg", ["-y", "-loglevel", "error",
		"-f", "rawvideo", "-pix_fmt", "rgba", "-s", "%dx%d" % [size.x, size.y], "-r", str(fps), "-i", "-",
		"-vf", "scale=%d:-2:flags=area:out_color_matrix=bt709:out_range=tv" % target, "-c:v", "libx264", "-preset", "medium",
		"-crf", crf if crf.is_valid_int() else "23", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709",
		"-color_trc", "bt709", "-movflags", "+faststart", file])
	if pipe.is_empty():
		push_error("RS_PATH_VIDEO: ffmpeg nicht startbar (RS_FFMPEG=<pfad>)")
	return pipe

func _measure() -> void:
	var now := Time.get_ticks_usec()
	if _warm < WARMUP_FRAMES:
		_warm += 1
		_started_usec = now
		_last_usec = now
		return
	_intervals.append((now - _last_usec) / 1000.0)
	_last_usec = now
	if frames.size() > 1:
		_next()
		return
	_pose(0) # Mausrad und Tasten verstellen die Kamera sonst mitten in der Messung
	var seconds := OS.get_environment("RS_PATH_SECONDS")
	if now - _started_usec > 1e6 * (float(seconds) if seconds.is_valid_float() else 10.0):
		_finish()

func _finish() -> void:
	frames = []
	if not _pipe.is_empty():
		(_pipe["stdio"] as FileAccess).close()
		while OS.is_process_running(_pipe["pid"]):
			OS.delay_msec(50)
	if not timing.is_empty():
		var file := FileAccess.open(timing, FileAccess.WRITE)
		file.store_string(JSON.stringify(_report(), "  "))
		file.close()
	print("RS_PATH_SEKUNDEN ", (Time.get_ticks_usec() - _started_usec) / 1e6)
	print("RS_PATH_OK")
	main.get_tree().quit()

func _conditions() -> String:
	var vp: Viewport = main.get_viewport()
	return RenderScale.describe(vp, main.render_quality, vp.get_visible_rect().size)

func _report() -> Dictionary:
	var vp: Viewport = main.get_viewport()
	var size := Vector2i(vp.get_visible_rect().size)
	var env := {}
	for name in ["RS_SEED", "RS_STEP", "RS_QUALITY", "RS_AIR", "RS_AMPLIFY", "RS_RENDER_SCALE", "RS_SCALING"]:
		if OS.has_environment(name):
			env[name] = OS.get_environment(name)
	return {
		"renderer": "godot",
		"adapter": RenderingServer.get_video_adapter_name(),
		"mode": "Fenster maximiert" if DisplayServer.window_get_mode() == DisplayServer.WINDOW_MODE_MAXIMIZED \
			else "Fenster NICHT maximiert",
		"vsync": DisplayServer.window_get_vsync_mode() != DisplayServer.VSYNC_DISABLED,
		"output": [size.x, size.y],
		"internal": [roundi(size.x * vp.scaling_3d_scale), roundi(size.y * vp.scaling_3d_scale)],
		"conditions": _conditions(),
		"refresh_hz": DisplayServer.screen_get_refresh_rate(),
		"warmup_frames": WARMUP_FRAMES,
		"frame_ms": _stats(_intervals),
		"effects": {
			"msaa_3d": vp.msaa_3d,
			"dof": main.cam.attributes != null and main.cam.attributes.dof_blur_far_enabled,
			"amplifier": main.amplifier != null, "sun_bake": main.sun_bake != null,
			"trees": main.forest_trees != null, "air": main.air != null,
			"coast_field": main.coast_field != null, "spray": main.spray != null,
			"ui": false, "simulation": "steht",
		},
		"env": env,
	}

static func _stats(values: PackedFloat64Array) -> Dictionary:
	if values.is_empty():
		return {}
	var v := values.duplicate()
	v.sort()
	var sum := 0.0
	for x in v:
		sum += x
	var at := func(q: float) -> float: return v[mini(int(v.size() * q), v.size() - 1)]
	return {"count": v.size(), "mean": sum / v.size(), "median": at.call(0.5), "p95": at.call(0.95),
		"p99": at.call(0.99), "max": v[v.size() - 1]}
