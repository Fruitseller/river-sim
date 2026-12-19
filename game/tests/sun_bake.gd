extends SceneTree
## Vertrags-Wächter der Schattenkarte des Geländes (scripts/SunBake.gd):
##   scripts/godot-test.sh res://tests/sun_bake.gd SUN_BAKE_OK
##
## Die Karte rechnet auf dem RenderingDevice. Headless, im
## Compatibility-Renderer und damit in CI gibt es keins: dann prüft der Test
## nur, dass `setup` das meldet und nichts umschaltet, und überspringt den
## Rest mit Meldung (wie tests/amplify.gd). Lokal mit Fenster:
##   "$GODOT" --path game --script res://tests/sun_bake.gd
##
## Mit Device backt er eine kleine Testfläche (Ebene mit einem Block) und
## prüft die Schattenhöhe gegen die Geometrie: hinter dem Block liegt sie über
## dem Boden, und zwar um den Abfall des Sonnenstrahls unter der Blockhöhe,
## davor, daneben und jenseits der Schattenlänge darunter. Das deckt
## bake.glsl, die Reihenfolge der Push-Konstanten und die Sonnenrichtung.
## Dazu der Umschalt-Vertrag: die Materialien lesen die Karte und die Kacheln
## fallen aus den Kaskaden erst NACH dem ersten Stand, `set_enabled(false)`
## stellt beides zurück. `busy()` hält, bis der Stand gezeigt ist (Main hält
## so lange den Renderloop an), und ein Sofort-Stand bricht eine laufende
## Blende ab.

const SunBake = preload("res://scripts/SunBake.gd")
const Lighting = preload("res://scripts/Lighting.gd")

const N := 64                ## Zellen je Kante der Testfläche
const WORLD := 64.0          ## Kantenlänge in Welteinheiten (Zelle = 1)
const BLOCK := 10.0          ## Blockhöhe in Welt-Y
const BLOCK_HALF := 3        ## halbe Blockbreite in Zellen
const MAX_FRAMES := 240

## Stellvertreter für TerrainTiles: SunBake fasst nur `instances` an.
class Tiles extends Node3D:
	var instances: Array[MeshInstance3D] = []

var failures := 0
var bake: Node
var mat: ShaderMaterial
var tiles: Tiles
var frames := 0
var done := false
var phase := 0

func _initialize() -> void:
	mat = ShaderMaterial.new()
	tiles = Tiles.new()
	var mi := MeshInstance3D.new()
	tiles.add_child(mi)
	tiles.instances.append(mi)
	root.add_child(tiles)
	mat.set_shader_parameter("height_tex", _height_texture())
	bake = SunBake.new()
	root.add_child(bake)
	var mats: Array[ShaderMaterial] = [mat]
	var ok: bool = bake.setup(mat, mats, tiles, WORLD, N, 1.0, BLOCK)
	if SunBake.available():
		_check(ok, "setup übersetzt bake.glsl")
		return
	_check(not ok, "Ohne RenderingDevice meldet setup false")
	_check(mat.get_shader_parameter("sun_bake_enabled") != true and _casts(),
		"Ohne RenderingDevice bleibt alles bei den Kaskaden")
	print("SUN_BAKE: kein RenderingDevice, GPU-Teil übersprungen")
	_finish()

func _process(_delta: float) -> bool:
	if done or bake == null or not SunBake.available():
		return false
	frames += 1
	if frames > MAX_FRAMES:
		_check(false, "Phase %d nach %d Bildern nicht erreicht" % [phase, MAX_FRAMES])
		_finish()
		return false
	match phase:
		0:  # erster Stand
			var img: Image = bake.shadow_image()
			if img == null or img.is_empty():
				_check_once(bake.busy(), "busy() hält, solange der erste Stand aussteht")
				return false
			_check_heights(img)
			_check(mat.get_shader_parameter("sun_bake_enabled") == true and not _casts(),
				"Nach dem ersten Stand lesen die Materialien die Karte, die Kacheln werfen nicht mehr")
			_check(not bake.busy(), "busy() endet mit dem gezeigten Stand")
			bake.mark_dirty(10.0)  # Zeitraffer-Stand mit langer Blende
			phase = 1
		1:  # die Blende läuft
			if bake.bakes < 2:
				return false
			_check(bake.blend < 1.0 and bake.busy(), "Ein Zeitraffer-Stand blendet ein und hält busy()")
			bake.mark_dirty(0.0)  # Sofort-Stand (Pinsel, Laden)
			_check(bake.blend == 1.0, "Ein Sofort-Stand bricht die laufende Blende ab")
			phase = 2
		2:  # der Sofort-Stand
			if bake.bakes < 3:
				return false
			_check(bake.blend == 1.0 and not bake.busy(), "Der Sofort-Stand gilt ohne Blende")
			bake.set_enabled(false)
			_check(mat.get_shader_parameter("sun_bake_enabled") == false and _casts(),
				"set_enabled(false) stellt Materialien und Kaskaden zurück")
			_check(not bake.busy(), "Abgeschaltet hält busy() nichts auf")
			_finish()
	return false

## Ebene auf Höhe 0 mit einem Block in der Mitte.
func _height_texture() -> ImageTexture:
	var img := Image.create(N, N, false, Image.FORMAT_RF)
	@warning_ignore("integer_division")
	var mid := N / 2
	for j in N:
		for i in N:
			var inside := absi(i - mid) <= BLOCK_HALF and absi(j - mid) <= BLOCK_HALF
			img.set_pixel(i, j, Color(BLOCK if inside else 0.0, 0.0, 0.0))
	return ImageTexture.create_from_image(img)

func _check_heights(img: Image) -> void:
	var to_sun := Lighting.sun_direction()
	var flat := Vector2(to_sun.x, to_sun.z).normalized()
	var slope := to_sun.y / Vector2(to_sun.x, to_sun.z).length()
	var side := Vector2(-flat.y, flat.x)
	# Mitte des Blocks in Welt-XZ: Zelle N/2 liegt eine halbe Zelle neben 0.
	var center := Vector2.ONE * (float(N / 2) / float(N - 1) - 0.5) * WORLD
	# 8 Einheiten hinter der Blockmitte: der Strahl zur Sonne trifft die
	# Blockflanke nach `enter` Einheiten.
	var flank := (BLOCK_HALF + 0.5) / maxf(absf(flat.x), absf(flat.y))
	var enter := 8.0 - flank
	# Ende des Schattens auf dieser Achse, aus der Sonnenhöhe statt als feste
	# Zahl: die ist ein Look-Wert und wandert.
	var beyond := flank + BLOCK / slope + 3.0
	_check(beyond < 0.5 * WORLD / maxf(absf(flat.x), absf(flat.y)) - 1.0,
		"Der Schatten endet auf der Testfläche (%.1f Einheiten, sonst WORLD vergrößern)" % beyond)
	var behind := _sample(img, center - flat * 8.0)
	_check(absf(behind.r - (BLOCK - enter * slope)) < 1.0,
		"Schattenhöhe hinter dem Block: %.2f statt %.2f" % [behind.r, BLOCK - enter * slope])
	_check(absf(behind.g - enter) < 1.5,
		"Abstand zum Werfer hinter dem Block: %.2f statt %.2f" % [behind.g, enter])
	for probe: Array in [["vor dem Block", center + flat * 8.0],
			["neben dem Block", center + side * 10.0],
			["jenseits der Schattenlänge", center - flat * beyond]]:
		var h := _sample(img, probe[1]).r
		_check(h < 0.0, "Schattenhöhe %s liegt unter dem Boden (%.2f)" % [probe[0], h])

func _sample(img: Image, world_xz: Vector2) -> Color:
	var uv := world_xz / WORLD + Vector2(0.5, 0.5)
	return img.get_pixel(clampi(int(uv.x * img.get_width()), 0, img.get_width() - 1),
		clampi(int(uv.y * img.get_height()), 0, img.get_height() - 1))

func _casts() -> bool:
	return tiles.instances[0].cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_ON

## Wie `_check`, aber je Aussage nur einmal (Prüfungen, die jedes Bild laufen).
var _checked := {}
func _check_once(ok: bool, what: String) -> void:
	if not _checked.has(what) or not ok:
		_checked[what] = true
		_check(ok, what)

func _check(ok: bool, what: String) -> void:
	if ok:
		print("ok: ", what)
	else:
		failures += 1
		print("FAIL: ", what)

func _finish() -> void:
	done = true
	if failures > 0:
		quit(1)
		return
	print("SUN_BAKE_OK")
	quit(0)
