extends RefCounted
## Licht und Atmosphäre der normalen Darstellung (Issue #151): die EINE Quelle
## für Sonne, Himmel, Umgebungslicht, Tonemapping, Nebel und Wolkenschatten.
## Übernommen aus dem abgenommenen Hebel `light` der Flusstal-Studie (#116,
## docs/graphics-quality.md); Main.gd und die Studie lesen beide nur hier.
## Wächter: game/tests/lighting.gd (CI-Marke LIGHTING_OK).
##
## Rein visuell: nichts hier berührt Sim-Felder oder die Wasser-Kalibrierung.
## Die Wasser-Optik kommt weiter über die Brücke aus SimRender.CalibrationRegistry;
## der Himmel ändert nur, was das Wasser spiegelt.

const LookPreset = preload("res://scripts/LookPreset.gd")

## Feste Welt-Sonne (entschieden 2026-10-08): EINE Richtung, die aus allen
## Kamerarichtungen trägt; die Schatten wandern beim Drehen nicht mit.
## Azimut in Grad in der Kamera-Konvention von Main._update_camera (Yaw = Azimut
## der Kameraposition um das Ziel): eine Kamera mit Yaw = Azimut hat die Sonne
## im Rücken, Yaw = Azimut ± 180° blickt ins Gegenlicht.
## Azimut −50° hält die Startkamera (Yaw 0.7) im Seitenlicht wie in der Studie.
const SUN_AZIMUTH_DEG := -50.0
## Höhe 30° (Look-Iterationen 9/10; #151 hatte 38° aus einem Vergleich von 28°,
## 38° und 48°, docs/graphics-quality.md §Licht). Die tiefere, warme Sonne legt
## lange Schatten in Täler und hinter Grate und modelliert das Relief auch in
## der Totalen (Referenz d). Die Schwäche von 28° in #151, im Gegenlicht
## schwarze Flanken, fängt heute das kühlere, offenere Himmelslicht
## (AMBIENT_*) ab; die Energie gleicht den flacheren Einfall auf Ebenen aus.
const SUN_ELEVATION_DEG := 26.0
const SUN_COLOR := Color(1.0, 0.79, 0.56)
const SUN_ENERGY := 2.7

## Himmel: Horizontfarbe ist zugleich die Farbe der Luftperspektive, damit die
## Ferne ohne Kante in den Himmel übergeht.
## Look-Iteration 10: tiefes Blau oben, Horizont hell und klar. Nicht
## beige: das Wasser spiegelt bei tiefer Sonne vor allem den Horizont und
## wurde damit milchig (verworfener Zwischenstand); die Wärme der Ferne kommt
## aus der Sonnenstreuung des Dunsts (FOG_SUN_SCATTER).
const SKY_TOP := Color(0.14, 0.33, 0.68)
const SKY_HORIZON := Color(0.74, 0.80, 0.87)
const SKY_GROUND_BOTTOM := Color(0.22, 0.27, 0.32)

## Umgebungslicht: Himmelslicht allein färbt Schattenseiten blau (Fels las sich
## in der Studie als Schnee); ein Drittel neutral-warmes Licht dagegen.
## Look-Iteration 10: kühler als in #151 (Himmelsanteil 0,65 → 0,80, neutral
## statt warm), damit warme Sonnenseiten gegen blau-offene Schatten stehen.
## Die Energie liegt knapp unter #151 (0,5 → 0,48): Iteration 9 (0,42) ließ die
## langen Schatten fast schwarz zulaufen, ein Zwischenstand mit 0,55–0,62
## machte das Bild flau und milchig (verworfen, A 4 B 5). Der neutrale Anteil
## bleibt, sonst liest sich Fels im Schatten wieder als Schnee.
const AMBIENT_ENERGY := 0.52
const AMBIENT_SKY_CONTRIBUTION := 0.80
const AMBIENT_COLOR := Color(0.56, 0.57, 0.58)

## Tonemapping (Look-Iterationen 9/10): AgX entsättigt und verflacht; mehr
## AgX-Kontrast und Sättigung nehmen den Grauschleier, ohne Schnee auszubrennen.
## Das Wiesengrün im Terrain-Shader ist dafür etwas blauärmer (satter) gestellt.
const TONEMAP_EXPOSURE := 1.06
const TONEMAP_AGX_CONTRAST := 1.45
const ADJUST_CONTRAST := 1.08
const ADJUST_SATURATION := 1.06

## Luftperspektive (exponentieller Nebel mit Himmelsanteil) und Talnebel, der
## knapp über dem Meer in Tälern und Becken liegt.
## Look-Iteration 9/10: dünner (0,0016 → 0,0011), damit die Übersicht nicht
## milchig wird; die Ferne staffelt trotzdem, zur Sonne hin warm gestreut
## (FOG_SUN_SCATTER 0,12 → 0,40). Dichterer Dunst (0,0024) machte die Totale
## flau und verlor im Urteil.
const FOG_DENSITY := 0.0011
const FOG_AERIAL_PERSPECTIVE := 0.6
const FOG_SUN_SCATTER := 0.40
## Der Himmel selbst nimmt nur einen Teil des Dunsts an, sonst überdeckt die
## Nebelfarbe den Blauverlauf über dem Horizont (Look-Iteration 9).
const FOG_SKY_AFFECT := 0.35
const VALLEY_FOG_ABOVE_SEA := 1.5 # Welteinheiten über dem Meeresspiegel
const VALLEY_FOG_DENSITY := 0.035

## Wolkenschatten (game/shaders/clouds.gdshaderinc): Abdunklung im Schatten und
## Raumfrequenz (Zellgröße ~3–4 km bei 1 Einheit ≈ 100 m).
const CLOUD_STRENGTH := 0.24
const CLOUD_SCALE := 0.028
## Weiche Blende unter der Wolkenbasis (Welteinheiten ≈ 100 m): der Schatten
## läuft dort aus, statt an der Basis hart abzuschneiden — Gipfel, die die
## Basis durchstoßen, trügen sonst eine CLOUD_STRENGTH-Helligkeitsstufe als
## Höhenlinie. Einige Zehntel: breiter als die Körnung der Deckung, schmaler
## als der Ebenen-Abstand CLOUD_LAYER_STEP der Wolkenkörper.
const CLOUD_BASE_FADE := 0.8

## Wolkenkörper über dem Kamm (#174 D, game/shaders/cloud_body.gdshader).
## Die Wolkenbasis liegt knapp über dem oberen Felsband der Welt
## (HeightBands.rockFull, über Main.gd `place_clouds`), sichtbar sind die
## Körper nur über Gelände zwischen rockStart und rockFull: dort steht der
## Kamm. Gemessen auf den Matrix-Welten (#174 D, testMaterialCoverageDiagnostic):
## rockStart 0,50, rockFull 0,57–0,59, Gipfel 0,58–0,66 Sim-Höhe, also Basis
## bei Welt-Y ≈ 14,5; die höchsten Gipfel stechen durch.
## Bis zum ersten Höhenband gilt FALLBACK (dieselben Werte in Welt-Y).
const CLOUD_BASE_ABOVE_RIDGE := 0.6  # Welteinheiten über rockFull
const CLOUD_RIDGE_FALLBACK := Vector2(12.0, 13.9)  # rockStart, rockFull in Welt-Y
## Drei Ebenen im Abstand CLOUD_LAYER_STEP (Welteinheiten ≈ 100 m) wölben die
## Wolke; jede deckt mit CLOUD_BODY_OPACITY.
const CLOUD_LAYERS := 3
const CLOUD_LAYER_STEP := 0.45
const CLOUD_BODY_OPACITY := 0.55
## Tuning der Wolkenkörper (cloud_body.gdshader, Wächter game/tests/lighting.gd):
## höhere Ebenen zeigen nur den Kern (Schwelle je Ebene um CLOUD_BODY_LIFT
## angehoben); der Selbstschatten probiert die Dichte
## CLOUD_BODY_SELF_SHADOW_DIST Welteinheiten zur Sonne und hellt/abdunkelt um
## die Dichte-Differenz mal CLOUD_BODY_SELF_SHADOW_GAIN auf.
const CLOUD_BODY_LIFT := 0.10
const CLOUD_BODY_SELF_SHADOW_DIST := 0.9
const CLOUD_BODY_SELF_SHADOW_GAIN := 2.5

## ---------------------------------------------------------------------------
## „Licht und Luft" (#341, seit E3 Standard; `RS_AIR=0` nimmt das Licht von
## E1). Ersetzt Himmel, Umgebungslicht, Nebel und Wolken (scripts/Air.gd);
## ohne sie gilt alles darüber unverändert. Einheiten: 1 Welteinheit
## ≈ 100 m.
## Nur wo der Luft-Pass laufen kann: nicht in `performance`, nicht ohne
## RenderingDevice (gl_compatibility). Sonst bliebe ein Himmel ohne Luft und
## ohne Wolken. Headless (Vertragstests) hat keinen Renderer und zählt mit.
static func air(quality: String = "balanced") -> bool:
	if OS.get_environment("RS_AIR") == "0" or quality == "performance":
		return false
	return RenderingServer.get_rendering_device() != null or DisplayServer.get_name() == "headless"

## Streuung der Luft je Welteinheit auf Meereshöhe (shaders/air_model.gdshaderinc).
## Rayleigh: die Literaturwerte 5,8 / 13,5 / 33,1 · 10⁻⁶ m⁻¹ mal 100 m,
## Skalenhöhe 8 km. Mie: klarer Tag, bodennaher Dunst (Skalenhöhe 1,2 km).
const AIR_RAYLEIGH := Vector3(0.00058, 0.00135, 0.00331)
const AIR_RAYLEIGH_HEIGHT := 80.0
const AIR_MIE := Vector3(0.00048, 0.00048, 0.00048)
const AIR_MIE_HEIGHT := 12.0
const AIR_MIE_G := 0.76
## Bestrahlung der Luft durch die Sonne. Weißer und stärker als SUN_COLOR:
## die Luft streut das Licht vor seiner Rötung, und die Einfachstreuung des
## Modells steht für die ganze (Mehrfach-)Streuung. Geeicht am Verhältnis
## Zenit zu besonnter Graukarte (rund 1 : 2 bei 26° Sonnenhöhe).
const AIR_SUN := Vector3(14.0, 13.6, 12.9)
## Isotroper Zuschlag (Mehrfachstreuung): hält die Luft im Geländeschatten
## blau statt schwarz.
const AIR_FILL := Vector3(0.14, 0.20, 0.30)
## Dichte der Luft VOR dem Gelände relativ zum Himmel. Das Diorama ist ein
## Modell: mit der vollen Dichte läge die Totale (15 km Abstand) hinter einem
## blauen Schleier, wie ein unbearbeitetes Luftbild.
const AIR_SCENE_DENSITY := 0.24
## Das Meer blendet zwischen diesen Anteilen der fernen Schnittebene in die
## Luft des Horizonts (dahinter zeigt der Himmel dieselbe Farbe).
const AIR_FAR_FADE := Vector2(0.55, 0.98)
## Abgriffe gegen die Schattenkarte je Pixel: die Sonne streut nur in
## besonnter Luft. 0 = aus.
const AIR_SHAFT_TAPS := 6.0
## Sonnenscheibe: Strahldichte und Winkelradius (Rand, weicher Saum) in Grad.
const AIR_DISC := Vector3(60.0, 52.0, 40.0)
const AIR_DISC_DEG := Vector2(0.45, 0.75)
## Untere Halbkugel des Radiance-Würfels (air_sky.gdshader).
const AIR_GROUND := Vector3(0.10, 0.11, 0.10)
## Umgebungslicht: der Himmel selbst, ohne neutralen Anteil. Die Himmelskarte
## (SkyBake.gd) nimmt es in Tälern zurück und gibt das Streulicht der Hänge
## dazu: Faktor auf Sonnenfarbe × Energie und Grundlicht der Werfer.
const AIR_AMBIENT_ENERGY := 0.72
const AIR_BOUNCE_GAIN := 1.8
## Exponent auf der Himmelssicht der Karte: kosinusgewichtet nimmt selbst
## eine Schlucht dem Boden nur ein Fünftel des Himmels (gemessen in der
## Nah-Ansicht), das trägt im Bild nicht. Der Exponent hebt den Unterschied
## Tal gegen Grat, Grate bleiben bei 1.
const AIR_SKY_CONTRAST := 3.0
const AIR_BOUNCE_BASE := 0.25
## Belichtung und Gradation der Variante: wärmere Sonne, mehr Kontrast und
## Sättigung als E1 (der Bewerter las die neutralere erste Fassung als
## ausgewaschen, 6:5 gegen 0:12 danach).
const AIR_SUN_COLOR := Color(1.0, 0.75, 0.48)
const AIR_SUN_ENERGY := 3.6
const AIR_EXPOSURE := 1.0
const AIR_AGX_CONTRAST := 1.5
const AIR_CONTRAST := 1.09
const AIR_SATURATION := 1.22
## Kumulus (shaders/air/pass.glsl): Basis über dem Meer, Dicke der Schicht,
## Kachelgröße der Wolkenkarte, Bedeckungsgrad; über der Insel (Radien als
## Anteil der Weltgröße, innen/außen) bleibt nur `KEEP` davon.
## Mit 0,9 verdeckte ein dichtes Feld im Test die halbe Insel; so bleiben
## über Land einzelne kleine Wolken.
const AIR_CLOUD_BASE := 9.0
const AIR_CLOUD_THICKNESS := 4.5
const AIR_CLOUD_TILE := 300.0
const AIR_CLOUD_AMOUNT := 0.44
const AIR_CLOUD_CLEAR := Vector2(0.40, 0.68)
const AIR_CLOUD_KEEP := 0.4
const AIR_CLOUD_DENSITY := 0.6
## Detailrauschen: Raumfrequenz (je Welteinheit) und Stärke.
const AIR_CLOUD_DETAIL := Vector2(0.11, 0.95)
const AIR_CLOUD_SUN := Vector3(1.12, 0.96, 0.74)
const AIR_CLOUD_AMBIENT := Vector3(0.17, 0.22, 0.31)
## Reichweite des Strahls (Welteinheiten), Schritte je Pixel, Drift je
## Einheit der Shader-Uhr, Abdunklung im Wolkenschatten.
const AIR_CLOUD_REACH := 520.0
const AIR_CLOUD_STEPS := 160.0
const AIR_CLOUD_WIND := Vector2(0.30, 0.11)
const AIR_CLOUD_SHADOW := 0.72
const AIR_CLOUD_SHADOW_SKY := 0.6

## „Wolken und offenes Meer" (#341, seit dem Urteil des Eigners Standard;
## `RS_SKYSEA=0` nimmt die Werte darüber, A/B im selben Build;
## docs/look-hillclimb/341-gen/README.md § Wolken und offenes Meer):
## dichte Kumuli mit Quellkuppen (shaders/air/pass_skysea.glsl,
## cloud_map_skysea.glsl) und das Windfeld des offenen Meers
## (ocean_coast.gdshaderinc `sea_open_enabled`). Nur Darstellung, braucht
## wie die Luft ein RenderingDevice.
static func skysea() -> bool:
	return OS.get_environment("RS_SKYSEA") != "0"

## Größte Dicke der Schicht (die Türme sind je nach Deckung 1,5 bis 6
## Einheiten hoch), Kachelgröße der Karte, Bedeckungsgrad. Über der Insel
## bleibt nichts (`KEEP` 0): dichte Reste standen als weiße Flecken vor den
## Bergen, und die Tiefenschärfe las die Tiefe des Geländes dahinter.
const SKYSEA_CLOUD_THICKNESS := 6.0
const SKYSEA_CLOUD_TILE := 480.0
const SKYSEA_CLOUD_AMOUNT := 0.5
const SKYSEA_CLOUD_KEEP := 0.0
## Extinktion je Welteinheit im Inneren. Echter Kumulus ist nach wenigen
## Dutzend Metern undurchsichtig; mit 0,6 schien das Meer durch die Wolken,
## sie lasen sich als Watte.
const SKYSEA_CLOUD_DENSITY := 3.0
## Form (Welteinheiten): Tiefe des Rands, bis zu der die Deckung voll
## ansteigt; Tiefe der Quellkuppen; Tiefe der Fransen am Rand. `w`: Anteil
## des Sonnenlichts, den der Wolkenschatten nimmt (Gelände, Meer; die Luft
## darunter ein Drittel davon).
const SKYSEA_CLOUD_FORM := Vector4(2.5, 2.0, 0.5, 0.65)
## Mehr Schritte: sonst endeten die streifenden Strahlen der Tal-Kamera vor
## der Wolkenbank am Horizont.
const SKYSEA_CLOUD_STEPS := 192.0
const SKYSEA_CLOUD_SHADOW_SKY := 0.45

## Werte der Wolken für die gewählte Fassung (Standard oder E3 mit `RS_SKYSEA=0`).
## `form` mit den Entwurfsschlüsseln `air_cloud_edge`, `air_cloud_billow`,
## `air_cloud_wisp`, `air_cloud_shadow`, dazu `air_cloud_density`
## (RS_LOOK_SET, nur mit dem Schalter).
static func air_clouds() -> Dictionary:
	if not skysea():
		return {"v2": false, "thickness": AIR_CLOUD_THICKNESS, "tile": AIR_CLOUD_TILE,
			"amount": AIR_CLOUD_AMOUNT, "keep": AIR_CLOUD_KEEP, "density": AIR_CLOUD_DENSITY,
			"detail": AIR_CLOUD_DETAIL, "steps": AIR_CLOUD_STEPS, "shadow": AIR_CLOUD_SHADOW,
			"shadow_sky": AIR_CLOUD_SHADOW_SKY, "form": Vector4(0.0, 0.0, 0.0, AIR_CLOUD_SHADOW)}
	var form := Vector4(float(_look("air_cloud_edge", SKYSEA_CLOUD_FORM.x)),
		float(_look("air_cloud_billow", SKYSEA_CLOUD_FORM.y)),
		float(_look("air_cloud_wisp", SKYSEA_CLOUD_FORM.z)),
		float(_look("air_cloud_shadow", SKYSEA_CLOUD_FORM.w)))
	return {"v2": true, "thickness": SKYSEA_CLOUD_THICKNESS, "tile": SKYSEA_CLOUD_TILE,
		"amount": SKYSEA_CLOUD_AMOUNT, "keep": SKYSEA_CLOUD_KEEP,
		"density": float(_look("air_cloud_density", SKYSEA_CLOUD_DENSITY)),
		"detail": Vector2(AIR_CLOUD_DETAIL.x, 0.0), "steps": SKYSEA_CLOUD_STEPS,
		"shadow": form.w, "shadow_sky": SKYSEA_CLOUD_SHADOW_SKY, "form": form}

## Sonnenfarbe × Energie × Stärke: was die Himmelskarte als Streulicht der
## Hänge weitergibt (sun_bake.gdshaderinc `sky_bake_gain`).
static func sky_bake_gain() -> Vector3:
	var c := AIR_SUN_COLOR
	return Vector3(c.r, c.g, c.b) * AIR_SUN_ENERGY * float(_look("air_bounce", AIR_BOUNCE_GAIN))

## Himmel aus der Streuformel statt des gemalten Verlaufs.
static func make_air_sky() -> ShaderMaterial:
	var mat := ShaderMaterial.new()
	mat.shader = load("res://shaders/air_sky.gdshader")
	var r := AIR_RAYLEIGH
	var m := AIR_MIE
	var s := AIR_SUN
	mat.set_shader_parameter("air_beta_r", Vector4(r.x, r.y, r.z, AIR_RAYLEIGH_HEIGHT))
	mat.set_shader_parameter("air_beta_m", Vector4(m.x, m.y, m.z, AIR_MIE_HEIGHT))
	mat.set_shader_parameter("air_sun", Vector4(s.x, s.y, s.z, AIR_MIE_G))
	mat.set_shader_parameter("air_fill", AIR_FILL)
	mat.set_shader_parameter("air_sun_dir", sun_direction())
	mat.set_shader_parameter("air_disc", AIR_DISC)
	mat.set_shader_parameter("air_disc_cos", Vector2(cos(deg_to_rad(AIR_DISC_DEG.x)),
		cos(deg_to_rad(AIR_DISC_DEG.y))))
	mat.set_shader_parameter("air_ground", AIR_GROUND)
	return mat

## Umgebung der Variante: Himmel und Umgebungslicht aus der Streuformel, kein
## Godot-Nebel (den Luft-Pass hängt scripts/Air.gd an), neu geeichte
## Belichtung.
static func _apply_air(e: Environment) -> void:
	e.sky.sky_material = make_air_sky()
	e.ambient_light_energy = _look("air_ambient", AIR_AMBIENT_ENERGY)
	e.ambient_light_sky_contribution = 1.0
	e.fog_enabled = false
	e.tonemap_exposure = _look("air_exposure", AIR_EXPOSURE)
	e.tonemap_agx_contrast = AIR_AGX_CONTRAST
	e.adjustment_contrast = AIR_CONTRAST
	e.adjustment_saturation = AIR_SATURATION

## Was die Qualitätsstufen am Licht unterscheiden, gemessen im maximierten
## Fenster (docs/graphics-quality.md §Licht). `performance` spart Schatten-
## Auflösung, Kaskaden und die Wolkenschatten; `balanced` und `quality` tragen
## das abgenommene Bild der Studie.
const QUALITY := {
	"performance": {"shadow_atlas": 4096, "shadow_splits": 2, "clouds": false},
	"balanced": {"shadow_atlas": 8192, "shadow_splits": 4, "clouds": true},
	"quality": {"shadow_atlas": 8192, "shadow_splits": 4, "clouds": true},
}

static func profile(quality: String) -> Dictionary:
	return QUALITY.get(quality, QUALITY["balanced"])

## Stellwert des Landschaftsentwurfs (#341, `RS_LOOK`, scripts/LookPreset.gd),
## sonst die Konstante dieser Datei.
static func _look(key: String, fallback: Variant) -> Variant:
	return LookPreset.value(key, fallback)

## Sonnenhöhe in Grad (Entwurf oder SUN_ELEVATION_DEG).
static func sun_elevation_deg() -> float:
	return _look("sun_elevation", SUN_ELEVATION_DEG)

## Einheitsvektor ZUR Sonne.
## Sonnenrichtung in Grad (Entwurf oder SUN_AZIMUTH_DEG).
static func sun_azimuth_deg() -> float:
	return _look("sun_azimuth", SUN_AZIMUTH_DEG)

static func sun_direction() -> Vector3:
	var az := deg_to_rad(sun_azimuth_deg())
	var el := deg_to_rad(sun_elevation_deg())
	return Vector3(cos(el) * sin(az), sin(el), cos(el) * cos(az))

static func make_environment(quality: String, sea_y: float) -> Environment:
	var e := Environment.new()
	# Prozeduraler Himmel → Umgebungslicht UND Reflexionen fürs Wasser.
	var sky_mat := ProceduralSkyMaterial.new()
	sky_mat.sky_top_color = _look("sky_top", SKY_TOP)
	var horizon: Color = _look("sky_horizon", SKY_HORIZON)
	sky_mat.sky_horizon_color = horizon
	sky_mat.ground_horizon_color = horizon
	sky_mat.ground_bottom_color = SKY_GROUND_BOTTOM
	sky_mat.sun_angle_max = 8.0
	sky_mat.energy_multiplier = 1.0
	var sky := Sky.new()
	sky.sky_material = sky_mat
	e.background_mode = Environment.BG_SKY
	e.sky = sky
	e.ambient_light_source = Environment.AMBIENT_SOURCE_SKY
	e.ambient_light_energy = _look("ambient_energy", AMBIENT_ENERGY)
	e.ambient_light_sky_contribution = AMBIENT_SKY_CONTRIBUTION
	e.ambient_light_color = _look("ambient_color", AMBIENT_COLOR)
	e.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	e.tonemap_mode = Environment.TONE_MAPPER_AGX
	e.tonemap_exposure = _look("exposure", TONEMAP_EXPOSURE)
	e.tonemap_agx_contrast = _look("agx_contrast", TONEMAP_AGX_CONTRAST)
	e.ssao_enabled = quality != "performance"
	e.ssao_radius = 2.5
	e.ssao_intensity = 2.2
	e.ssao_power = 1.4
	e.glow_enabled = false
	e.adjustment_enabled = true
	e.adjustment_contrast = ADJUST_CONTRAST
	e.adjustment_saturation = _look("saturation", ADJUST_SATURATION)
	e.fog_enabled = true
	e.fog_mode = Environment.FOG_MODE_EXPONENTIAL
	e.fog_light_color = horizon
	e.fog_density = _look("fog_density", FOG_DENSITY)
	e.fog_aerial_perspective = FOG_AERIAL_PERSPECTIVE
	e.fog_sun_scatter = _look("fog_sun_scatter", FOG_SUN_SCATTER)
	e.fog_sky_affect = FOG_SKY_AFFECT
	e.fog_height = sea_y + VALLEY_FOG_ABOVE_SEA
	e.fog_height_density = VALLEY_FOG_DENSITY
	if air(quality):
		_apply_air(e)
	return e

## Richtet die Sonne aus und setzt die Schatten der Qualitätsstufe. Der
## Schattenatlas ist global (RenderingServer), deshalb gehört er hierher.
static func configure_sun(sun: DirectionalLight3D, quality: String) -> void:
	var p := profile(quality)
	RenderingServer.directional_shadow_atlas_set_size(p["shadow_atlas"], true)
	RenderingServer.directional_soft_shadow_filter_set_quality(
		RenderingServer.SHADOW_QUALITY_SOFT_MEDIUM)
	sun.basis = Basis.looking_at(-sun_direction(), Vector3.UP)
	sun.light_color = _look("sun_color", SUN_COLOR)
	sun.light_energy = _look("sun_energy", SUN_ENERGY)
	if air(quality):
		sun.light_color = AIR_SUN_COLOR
		sun.light_energy = AIR_SUN_ENERGY
	sun.shadow_enabled = true
	sun.directional_shadow_mode = (DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
		if p["shadow_splits"] == 4 else DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS)
	sun.directional_shadow_max_distance = 420.0
	sun.directional_shadow_blend_splits = true
	sun.shadow_bias = 0.04
	sun.shadow_normal_bias = 1.2

## Wolkenschatten auf jedes übergebene Material (Terrain, Ozean, Bänder,
## Wolkenkörper). Alle bekommen dieselben Werte, sonst hätte der Schatten am
## Ufer eine Kante oder läge neben seiner Wolke.
static func apply_clouds(mats: Array[ShaderMaterial], quality: String) -> void:
	# In der experimentellen Variante fallen die Wolkenschatten als
	# Sonnenschatten (sun_bake.gdshaderinc), nicht als Albedo-Faktor.
	var enabled: bool = profile(quality)["clouds"] and not air(quality)
	var to_sun := sun_direction()
	for mat in mats:
		mat.set_shader_parameter("clouds_enabled", enabled)
		mat.set_shader_parameter("cloud_strength", _look("cloud_strength", CLOUD_STRENGTH))
		mat.set_shader_parameter("cloud_scale", CLOUD_SCALE)
		mat.set_shader_parameter("cloud_sun_shift", Vector2(to_sun.x, to_sun.z) / to_sun.y)
		mat.set_shader_parameter("cloud_base_fade", CLOUD_BASE_FADE)
	place_clouds(mats, CLOUD_RIDGE_FALLBACK.x, CLOUD_RIDGE_FALLBACK.y)

## Wolkenbasis und Kamm-Fenster aus den Höhenbändern der Welt (Welt-Y):
## Main.gd ruft das mit jedem Overlay-Upload, die Wolken folgen damit der
## alternden Landschaft. Schatten und Körper lesen dieselbe Basis.
static func place_clouds(mats: Array[ShaderMaterial], ridge_lo: float, ridge_hi: float,
		bodies: Node3D = null) -> void:
	var base := ridge_hi + CLOUD_BASE_ABOVE_RIDGE
	for mat in mats:
		mat.set_shader_parameter("cloud_height", base)
	if bodies == null:
		return
	var i := 0
	for child in bodies.get_children():
		if child is MeshInstance3D:
			child.position.y = base + i * CLOUD_LAYER_STEP
			child.material_override.set_shader_parameter("cloud_body_ridge_lo", ridge_lo)
			child.material_override.set_shader_parameter("cloud_body_ridge_hi", ridge_hi)
			i += 1

## Wolkenkörper als eigener Knoten mit CLOUD_LAYERS Ebenen (#174 D). In
## `performance` unsichtbar und ohne Zeichenaufwand; die Wolkenschatten sind
## dort ebenfalls aus (QUALITY).
static func make_cloud_bodies(quality: String, world_size: float, hscale: float,
		grid_n: int) -> Node3D:
	var root := Node3D.new()
	root.name = "CloudBodies"
	root.visible = profile(quality)["clouds"] and not air(quality)
	var shader: Shader = load("res://shaders/cloud_body.gdshader")
	var to_sun := sun_direction()
	for i in CLOUD_LAYERS:
		var mi := MeshInstance3D.new()
		var plane := PlaneMesh.new()
		plane.size = Vector2(world_size, world_size)
		mi.mesh = plane
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var mat := ShaderMaterial.new()
		mat.shader = shader
		mat.set_shader_parameter("world_size", world_size)
		mat.set_shader_parameter("grid_n", float(grid_n))
		mat.set_shader_parameter("hscale", hscale)
		mat.set_shader_parameter("cloud_body_layer", float(i) / float(max(CLOUD_LAYERS - 1, 1)))
		mat.set_shader_parameter("cloud_body_opacity", CLOUD_BODY_OPACITY)
		mat.set_shader_parameter("cloud_body_lift", CLOUD_BODY_LIFT)
		mat.set_shader_parameter("cloud_body_self_shadow_dist", CLOUD_BODY_SELF_SHADOW_DIST)
		mat.set_shader_parameter("cloud_body_self_shadow_gain", CLOUD_BODY_SELF_SHADOW_GAIN)
		mat.set_shader_parameter("cloud_body_sun", to_sun)
		mi.material_override = mat
		root.add_child(mi)
	var mats := cloud_body_materials(root)
	apply_clouds(mats, quality)
	place_clouds(mats, CLOUD_RIDGE_FALLBACK.x, CLOUD_RIDGE_FALLBACK.y, root)
	return root

static func cloud_body_materials(bodies: Node3D) -> Array[ShaderMaterial]:
	var mats: Array[ShaderMaterial] = []
	if bodies != null:
		for child in bodies.get_children():
			if child is MeshInstance3D:
				mats.append(child.material_override)
	return mats
