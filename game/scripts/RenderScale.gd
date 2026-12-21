extends RefCounted
## Render-Skalierung je Qualitätsstufe (#235): die 3D-Szene rendert mit
## weniger Pixeln und wird auf die Fenstergröße hochskaliert; die Bedienung
## (2D) bleibt nativ.
##
## Warum: Die Bildzeit folgt den Pixeln, nicht der Vertexzahl. Gemessen am
## alten Stand, 6016×3260, je Kamera im selben Prozess umgeschaltet
## (docs/perf-measurements.md § V): halbe Auflösung je Achse sparte 20 bis
## 24 ms von 31 bis 41 ms, ein Viertel der Terrain-Vertices nur 3 bis 6 ms.
##
## Verfahren: auf dem Mac MetalFX Spatial (Godot ≥ 4.4, nur Metal-Treiber),
## sonst FSR 1.0. Beide sind räumlich, sie brauchen keine Bewegungsvektoren.
## MetalFX Temporal kostete gemessen genauso viel (22,3 statt 22,4 ms in
## `nah` bei 6016×3260) und brächte also keine Zeit. Dazu verschiebt das
## Gelände seine Vertices aus Texturen, die im Zeitraffer gleiten, und dafür
## kennt Godot keine Bewegungsvektoren: Schlieren wären zu erwarten. Deshalb
## räumlich; im Bild geprüft ist Temporal nicht.
## Die Kantenglättung (SMAA, s. `apply`) wirkt auf der kleineren Auflösung.
##
## A/B ohne Umbau: `RS_RENDER_SCALE=<0,25…1>` setzt den Faktor,
## `RS_SCALING=bilinear|fsr|metalfx` das Verfahren.

## Anteil je Achse. `quality` rendert nativ wie bisher.
const SCALE := {"performance": 0.5, "balanced": 0.67, "quality": 1.0}

static func scale_for(quality: String) -> float:
	return SCALE.get(quality, SCALE["balanced"])

## Verfahren für den laufenden Grafiktreiber. FSR gibt es nur auf den
## RenderingDevice-Treibern; Kompatibilität (OpenGL) und `--headless`
## skalieren bilinear (sonst warnt Godot und fällt selbst darauf zurück).
static func mode_for(driver: String) -> Viewport.Scaling3DMode:
	match driver:
		"metal":
			return Viewport.SCALING_3D_MODE_METALFX_SPATIAL
		"vulkan", "d3d12":
			return Viewport.SCALING_3D_MODE_FSR
	return Viewport.SCALING_3D_MODE_BILINEAR

static func apply(vp: Viewport, quality: String) -> void:
	var scale := scale_for(quality)
	var env_scale := OS.get_environment("RS_RENDER_SCALE").replace(",", ".")
	if env_scale.is_valid_float():
		scale = clampf(env_scale.to_float(), 0.25, 1.0)
	var driver := RenderingServer.get_current_rendering_driver_name()
	var mode := mode_for(driver)
	# Override nur, wenn der Treiber das Verfahren kann; sonst fiele Godot still
	# auf bilinear zurück, und die Messung stünde unter dem falschen Namen.
	var wanted := OS.get_environment("RS_SCALING")
	var supported := {"bilinear": true, "fsr": driver in ["vulkan", "d3d12"], "metalfx": driver == "metal"}
	if supported.has(wanted):
		if supported[wanted]:
			mode = {"bilinear": Viewport.SCALING_3D_MODE_BILINEAR, "fsr": Viewport.SCALING_3D_MODE_FSR,
				"metalfx": Viewport.SCALING_3D_MODE_METALFX_SPATIAL}[wanted]
		else:
			push_warning("RS_SCALING=%s gibt es auf dem Treiber '%s' nicht, bleibe beim Standard" % [wanted, driver])
	if scale >= 1.0:
		mode = Viewport.SCALING_3D_MODE_BILINEAR # nativ: kein Hochskalierer
	vp.scaling_3d_mode = mode
	vp.scaling_3d_scale = scale
	# Kantenglättung (#341): SMAA aus project.godot statt MSAA 2×. MSAA
	# kostete in `nah` 8,5 ms im Mittel und 10,7 ms im p95 (29,1/34,2 gegen
	# 20,6/23,5 ms, Zeitraffer, 3456×2104, balanced): das dichte Gelände-Netz
	# hat viele kleine Dreiecke, deren Kanten MSAA mehrfach schattiert, und der
	# Luft-Pass löst Farbe und Tiefe zusätzlich auf. Im 1:1-Ausschnitt sind
	# Ufer, Fels und Bäume gleich sauber (docs/look-hillclimb/341-gen/README.md
	# § Bildzeit-Budget). `RS_AA=msaa` nimmt MSAA 2× zurück (A/B im selben Build).
	if OS.get_environment("RS_AA") == "msaa":
		vp.msaa_3d = Viewport.MSAA_2X
		vp.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED

const MODE_NAMES := {
	Viewport.SCALING_3D_MODE_BILINEAR: "bilinear",
	Viewport.SCALING_3D_MODE_FSR: "fsr",
	Viewport.SCALING_3D_MODE_METALFX_SPATIAL: "metalfx",
}

## Aufnahmebedingungen einer Aufnahme in einer Zeile: Treiber, Renderer,
## Bildgröße, Stufe, Faktor, Verfahren. `scripts/look/shots.sh` legt sie in
## `bedingungen.txt` ab, der Vergleich bricht bei Abweichung ab (#341).
static func describe(vp: Viewport, quality: String, size: Vector2i) -> String:
	return "%s %s %dx%d %s %.2f %s" % [RenderingServer.get_current_rendering_driver_name(),
		RenderingServer.get_current_rendering_method(), size.x, size.y, quality,
		vp.scaling_3d_scale, MODE_NAMES.get(vp.scaling_3d_mode, str(vp.scaling_3d_mode))]
