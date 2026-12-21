extends SceneTree
## Headless-Wächter für Licht und Atmosphäre (Issue #151):
##   godot --headless --path game --script res://tests/lighting.gd
##
## Braucht die GDExtension nicht. Geprüft wird das äußere Verhalten von
## scripts/Lighting.gd, der EINEN Quelle für Sonne, Atmosphäre und Wolken:
##  - feste Welt-Sonne: das Licht fällt von oben aus der vereinbarten Richtung,
##    unabhängig von der Kamera (Main ruft configure_sun nur beim Aufbau);
##  - Atmosphäre: AgX, Luftperspektive, Talnebel knapp über dem Meer, Anteil
##    neutral-warmes Umgebungslicht;
##  - Qualitätsstufen: `performance` ist billiger als `balanced`;
##  - Wolkenschatten: jede `cloud*`-Uniform ist in allen drei Shadern und im
##    Wolkenkörper deklariert, default-frei (die Werte reisen nur über
##    Lighting.gd) und wird gesetzt; die Shader kompilieren mit dem gemeinsamen
##    Include;
##  - Wolkenkörper (#174 D): über dem Kamm, auf der Basis der Schatten, in
##    `performance` aus, Schatten fallen entlang der Sonne;
##  - Talnebel (#237): jede Uniform außer der Höhentextur (bindet Main.gd)
##    setzt Atmosphere.gd, die Kantenblende bezieht sich auf die halbe
##    Kantenlänge der Nebel-Ebene (`fog_half_size`, #263).

const Lighting = preload("res://scripts/Lighting.gd")
const Atmosphere = preload("res://scripts/Atmosphere.gd")
const SHADERS := [
	"res://shaders/terrain.gdshader",
	"res://shaders/water.gdshader",
	"res://shaders/ocean.gdshader",
	"res://shaders/cloud_body.gdshader",
]
const CLOUD_UNIFORMS := ["clouds_enabled", "cloud_strength", "cloud_scale", "cloud_height",
	"cloud_sun_shift", "cloud_base_fade"]
## Tuning-Werte des Wolkenkörpers (Review zu #174 D): reisen nur über
## Lighting.gd, deklariert default-frei im Shader.
const BODY_TUNING_UNIFORMS := ["cloud_body_lift", "cloud_body_self_shadow_dist",
	"cloud_body_self_shadow_gain"]

var failures := 0

func _initialize() -> void:
	_check_sun()
	_check_environment()
	_check_quality()
	_check_clouds()
	_check_cloud_bodies()
	_check_valley_fog()
	if failures > 0:
		quit(1)
		return
	print("LIGHTING_OK")
	quit(0)

func _check(value: bool, message: String) -> void:
	if not value:
		failures += 1
		print("FAIL: ", message)

## Wolkenschatten als Albedo-Faktor und Wolken-Ebenen über dem Kamm: im
## „Licht und Luft" ersetzt sie die Wolkenschicht des Luft-Passes.
func _old_clouds(quality: String) -> bool:
	return Lighting.profile(quality)["clouds"] and not Lighting.air(quality)

func _check_sun() -> void:
	var to_sun := Lighting.sun_direction()
	_check(is_equal_approx(to_sun.length(), 1.0), "Sonnenrichtung muss normiert sein")
	_check(to_sun.y > 0.0, "Sonne muss über dem Horizont stehen")
	var sun := DirectionalLight3D.new()
	Lighting.configure_sun(sun, "balanced")
	# Ein DirectionalLight3D leuchtet entlang seiner −Z-Achse.
	var shines := -sun.basis.z
	_check(shines.is_equal_approx(-to_sun), "Licht muss von der Sonnenrichtung her einfallen")
	_check(sun.shadow_enabled, "Die Sonne muss Schatten werfen")
	sun.free()

func _check_environment() -> void:
	var e := Lighting.make_environment("balanced", 10.0)
	_check(e.tonemap_mode == Environment.TONE_MAPPER_AGX, "Filmisches Tonemapping (AgX)")
	if Lighting.air("balanced"):
		# „Licht und Luft" (Standard, `RS_AIR=0` aus): die Luft rechnet der Luft-Pass
		# (Air.gd), der Himmel dasselbe Modell; Godots Nebel wäre doppelt, und
		# das Umgebungslicht kommt ganz vom Himmel (die Himmelskarte nimmt es
		# in Tälern zurück).
		_check(not e.fog_enabled, "Licht und Luft: Luftperspektive kommt aus dem Luft-Pass, nicht aus dem Nebel")
		_check(e.sky.sky_material is ShaderMaterial, "Licht und Luft: Himmel aus dem Luftmodell (air_sky.gdshader)")
		_check(is_equal_approx(e.ambient_light_sky_contribution, 1.0),
			"Licht und Luft: Umgebungslicht ganz vom Himmel")
		return
	_check(e.fog_enabled and e.fog_mode == Environment.FOG_MODE_EXPONENTIAL,
		"Luftperspektive braucht exponentiellen Nebel")
	_check(e.fog_aerial_perspective > 0.0, "Ferne muss die Himmelsfarbe annehmen")
	_check(e.fog_height > 10.0 and e.fog_height_density > 0.0,
		"Talnebel liegt knapp über dem Meeresspiegel")
	_check(e.ambient_light_sky_contribution < 1.0,
		"Ein Anteil neutral-warmes Umgebungslicht gegen blaue Schattenseiten")

func _check_quality() -> void:
	var perf := Lighting.profile("performance")
	var bal := Lighting.profile("balanced")
	_check(Lighting.profile("unbekannt") == bal, "Unbekannte Stufe fällt auf balanced zurück")
	_check(perf["shadow_atlas"] < bal["shadow_atlas"], "performance spart Schattenatlas")
	_check(perf["shadow_splits"] < bal["shadow_splits"], "performance spart Kaskaden")
	_check(not perf["clouds"] and bal["clouds"], "performance spart Wolkenschatten")
	_check(bal["shadow_splits"] == 4, "balanced trägt vier Schattenkaskaden")
	var sun := DirectionalLight3D.new()
	Lighting.configure_sun(sun, "performance")
	_check(sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS,
		"performance setzt zwei Kaskaden am Licht")
	sun.free()
	_check(not Lighting.make_environment("performance", 0.0).ssao_enabled,
		"performance ohne SSAO")

func _check_clouds() -> void:
	var decl_re := RegEx.new()
	decl_re.compile("(?m)^uniform\\s+\\w+\\s+(clouds?_\\w+)([^;]*);")
	var include := FileAccess.get_file_as_string("res://shaders/clouds.gdshaderinc")
	var declared := {}
	for m in decl_re.search_all(include):
		declared[m.get_string(1)] = true
		_check(m.get_string(2).find("=") < 0,
			"%s trägt einen Literal-Default — der Wert gehört nach Lighting.gd" % m.get_string(1))
	_check(declared.keys().size() == CLOUD_UNIFORMS.size(),
		"clouds.gdshaderinc deklariert genau %s" % str(CLOUD_UNIFORMS))
	for quality in ["performance", "balanced"]:
		var mats: Array[ShaderMaterial] = []
		for path in SHADERS:
			var mat := ShaderMaterial.new()
			mat.shader = load(path)
			mats.append(mat)
		Lighting.apply_clouds(mats, quality)
		for i in mats.size():
			var names := {}
			for u in mats[i].shader.get_shader_uniform_list():
				names[u["name"]] = true
			for name in CLOUD_UNIFORMS:
				_check(names.has(name), "%s muss %s liefern (Include fehlt oder Kompilierfehler?)"
					% [SHADERS[i], name])
				_check(mats[i].get_shader_parameter(name) != null,
					"%s: %s nicht gesetzt (%s)" % [SHADERS[i], name, quality])
			_check(mats[i].get_shader_parameter("clouds_enabled") == _old_clouds(quality),
				"%s: Wolkenschatten folgen der Qualitätsstufe %s" % [SHADERS[i], quality])

## Wolkenkörper (#174 D): drei Ebenen über dem Kamm, Basis = Schattenbasis,
## in `performance` unsichtbar; der Schatten wandert gegen die Sonne. Das
## Tuning des Körpers reist nur über Lighting.gd (default-frei deklariert,
## gesetzt), die Deckungs-Schwelle teilt er mit dem Schatten über
## cloud_cover_at — keine Kopie im Körper-Shader.
func _check_cloud_bodies() -> void:
	var body_src := FileAccess.get_file_as_string("res://shaders/cloud_body.gdshader")
	var decl_re := RegEx.new()
	decl_re.compile("(?m)^uniform\\s+\\w+\\s+(\\w+)([^;]*);")
	var declared := {}
	for m in decl_re.search_all(body_src):
		declared[m.get_string(1)] = m.get_string(2)
	for name in BODY_TUNING_UNIFORMS:
		_check(declared.has(name), "cloud_body.gdshader muss %s deklarieren" % name)
		if declared.has(name):
			_check(declared[name].find("=") < 0,
				"%s trägt einen Literal-Default — der Wert gehört nach Lighting.gd" % name)
	_check(body_src.find("cloud_cover_at(") >= 0,
		"Körper teilt die Deckungs-Schwelle mit dem Schatten (cloud_cover_at aus dem Include)")
	_check(body_src.find("smoothstep(0.56") < 0 and body_src.find("smoothstep(0.70") < 0,
		"Körper darf die Schwelle nicht aus clouds.gdshaderinc kopieren")
	for quality in ["performance", "balanced"]:
		var bodies := Lighting.make_cloud_bodies(quality, 100.0, 24.0, 256)
		var mats := Lighting.cloud_body_materials(bodies)
		_check(mats.size() == Lighting.CLOUD_LAYERS, "%d Wolkenebenen" % Lighting.CLOUD_LAYERS)
		_check(bodies.visible == _old_clouds(quality),
			"Wolkenkörper folgen der Qualitätsstufe %s" % quality)
		var ground := ShaderMaterial.new()
		ground.shader = load("res://shaders/terrain.gdshader")
		var all: Array[ShaderMaterial] = [ground]
		all.append_array(mats)
		Lighting.apply_clouds(all, quality)
		Lighting.place_clouds(all, 12.0, 14.0, bodies)
		var base: float = ground.get_shader_parameter("cloud_height")
		_check(base > 14.0, "Wolkenbasis liegt über dem Kamm (%.2f)" % base)
		var lowest := INF
		for child in bodies.get_children():
			lowest = minf(lowest, child.position.y)
		_check(is_equal_approx(lowest, base), "Unterste Wolkenebene liegt auf der Schattenbasis")
		for mat in mats:
			_check(mat.get_shader_parameter("cloud_height") == base, "Körper und Schatten teilen die Basis")
			_check(mat.get_shader_parameter("cloud_body_ridge_lo") == 12.0
				and mat.get_shader_parameter("cloud_body_ridge_hi") == 14.0, "Kamm-Fenster gesetzt")
			for name in BODY_TUNING_UNIFORMS:
				_check(mat.get_shader_parameter(name) != null,
					"Wolkenkörper-Tuning %s nicht gesetzt (%s)" % [name, quality])
		var shift: Vector2 = ground.get_shader_parameter("cloud_sun_shift")
		var to_sun := Lighting.sun_direction()
		_check(shift.dot(Vector2(to_sun.x, to_sun.z)) > 0.0,
			"Schatten kommen von der Wolke in Richtung Sonne")
		bodies.free()

func _check_valley_fog() -> void:
	var cam := Camera3D.new()
	var atmosphere := Atmosphere.new(cam, "balanced")
	var world_size := 112.0
	var fog: Node3D = atmosphere.make_valley_fog("balanced", world_size, 30.0, 96, 0.5)
	var shader: Shader = load("res://shaders/valley_fog.gdshader")
	# Ohne Übersetzung ist die Liste leer, und get_shader_parameter liefert
	# lokal gesetzte Werte auch ohne deklarierte Uniform: dann prüfte der
	# Rest nichts.
	var uniforms := shader.get_shader_uniform_list()
	_check(not uniforms.is_empty(), "Talnebel-Shader muss kompilieren")
	_check(uniforms.any(func(u): return u["name"] == "fog_half_size"),
		"Talnebel-Shader deklariert fog_half_size")
	_check(fog.get_child_count() == Atmosphere.FOG_LAYERS, "Talnebel muss FOG_LAYERS Lagen haben")
	for mi in fog.get_children():
		var mat: ShaderMaterial = mi.material_override
		for u in uniforms:
			if u["name"] == "height_tex":
				continue
			_check(mat.get_shader_parameter(u["name"]) != null,
				"Talnebel-Uniform %s wird nicht gesetzt" % u["name"])
		var plane: PlaneMesh = mi.mesh
		var half = mat.get_shader_parameter("fog_half_size")
		_check(half is float and is_equal_approx(half, plane.size.x * 0.5),
			"fog_half_size muss die halbe Kantenlänge der Nebel-Ebene sein")
	fog.free()
	cam.free()
