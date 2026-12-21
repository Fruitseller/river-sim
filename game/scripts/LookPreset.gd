extends RefCounted
## Landschaftsentwürfe der Generationsrunde #341: drei Richtungen im selben
## Build, gewählt über `RS_LOOK` (Standard `golden`). Ein Entwurf ist ein Satz
## Stellwerte für Licht, Luft, Gelände, Verfeinerung und Wald; die Physik und
## jede Sim-Größe bleiben unberührt, und kein Wert hängt an Kamera, Welt oder
## Jahr. Fehlt ein Schlüssel, gilt der Standard der jeweiligen Datei (das ist
## der Stand von Entwurf 1, `golden` ist deshalb leer).
##
## - `golden`: Goldenes Flusstal. Tiefe warme Sonne, satte Auen, Hangnebel.
## - `alpin`: Hochalpines Relief. Klares, kühles Morgenlicht, viel offener
##   Fels und Schutt, kräftige Felsform, Schnee tiefer, lichter Nadelwald,
##   Wolkenmeer in den Tälern statt Schwaden an den Flanken.
## - `kueste`: Bewaldetes Küstengebirge. Weiches, feuchtes Licht unter hoher
##   Bewölkung, geschlossene dunkle Wälder bis an die Grate, wenig Fels,
##   Nebelbänke an den Flanken und über der Küste.
##
## Wächter: game/tests/lighting.gd (jeder Entwurf baut eine gültige Umgebung).

const DEFAULT := "golden"

const PRESETS := {
	"golden": {},
	"alpin": {
		# Licht: höher und kühler, klarer Himmel, harte Schatten.
		"sun_elevation": 34.0,
		"sun_color": Color(1.0, 0.93, 0.84),
		"sun_energy": 2.9,
		"sky_top": Color(0.10, 0.27, 0.62),
		"sky_horizon": Color(0.70, 0.79, 0.90),
		"ambient_energy": 0.50,
		"ambient_color": Color(0.52, 0.56, 0.62),
		"exposure": 1.0,
		"saturation": 0.98,
		"fog_density": 0.0014,
		"fog_sun_scatter": 0.25,
		# Wolkenmeer: Karten tief im Tal statt an der Flanke, größer, dichter.
		"mist_band": Vector2(0.0, 0.22),
		"mist_bank": Vector2(0.30, 0.62),
		"mist_size": 1.6,
		"mist_opacity": 0.75,
		# Gelände: mehr Fels und Schutt, Schnee tiefer, Wiesen trockener.
		"look_rock": 0.55,
		"look_snow": 0.5,
		"look_dry": 0.35,
		# Wolkenmeer im Talnebel (valley_fog.gdshader): Täler im Gebirge voll.
		"cloud_sea": 1.0,
		"fog_color": Color(0.98, 1.0, 1.04),
		# Felsform der Verfeinerung (TerrainAmplifier.params): kräftiger, mit
		# scharfen Graten, höheren Felsbändern schon an mittleren Hängen,
		# weiterer Schranke an den Wänden und mehr Schutt am Wandfuß.
		"rock_gain": 1.6,
		"amplify": {
			"rock_ridge": 1.2, "rock_band": 0.45, "rock_band_onset": 0.5,
			"bound_up": 0.42, "bound_down": 0.55, "strength_steep": 1.2,
			"thermal_rate": 0.08, "talus": 0.9,
		},
		# Wald: licht, mehr Nadelholz.
		"open_density": 0.18,
		"clear_cut": 0.40,
		"conifer_shift": -0.06,
	},
	"kueste": {
		# Licht: hohe Bewölkung, weiches Licht, offene Schatten.
		"sun_elevation": 40.0,
		"sun_color": Color(0.96, 0.95, 0.92),
		"sun_energy": 2.4,
		"sky_top": Color(0.36, 0.45, 0.56),
		"sky_horizon": Color(0.74, 0.78, 0.80),
		"ambient_energy": 0.72,
		"ambient_color": Color(0.58, 0.60, 0.60),
		"exposure": 1.05,
		"agx_contrast": 1.4,
		"saturation": 1.06,
		"fog_density": 0.0026,
		"fog_sun_scatter": 0.1,
		"cloud_strength": 0.30,
		# Nebelbänke an Flanken und Küste, breiter und häufiger.
		"mist_band": Vector2(0.05, 0.55),
		"mist_bank": Vector2(0.20, 0.52),
		"mist_size": 2.2,
		"mist_opacity": 0.75,
		"mist_coast": 0.0,
		# Nebelbank auf dem Meer und dem Küstenstreifen (coast_fog.gdshader).
		"coast_fog": 1.0,
		# Gelände: Fels tritt zurück, nasse satte Wiesen.
		"look_rock": -0.45,
		"look_dry": -0.4,
		"rock_gain": 0.7,
		# Wald: geschlossen, bis an die Grate, mehr Laub in den Tälern. Der
		# Hangwald legt ihn über die Waldmaske hinaus an jede Flanke unter der
		# Wand; immergrün, ohne Herbstgold, mit Krummholz zur Baumgrenze.
		"open_density": 0.45,
		"clear_cut": 0.22,
		"conifer_shift": 0.05,
		"forest_cloak": 1.0,
		"forest_cloak_slope": 2.4,
		"forest_cloak_flat": 0.9,
		"canopy_close": 0.8,
		"tree_scale": 1.12,
		"gold_share": 0.0,
		"leaf_tone": 0.95,
		"leaf_cool": 0.7,
		"treeline_stunt": 0.5,
	},
}

static var _unknown_reported := false

static func current() -> String:
	var name := OS.get_environment("RS_LOOK")
	if PRESETS.has(name):
		return name
	# Ein vertippter Entwurf misst sonst unbemerkt den Standard (A/B-Aufnahmen).
	if name != "" and not _unknown_reported:
		_unknown_reported = true
		push_error("RS_LOOK=%s ist kein Entwurf (%s), es gilt %s" % [
			name, ", ".join(PackedStringArray(PRESETS.keys())), DEFAULT])
	return DEFAULT

## Einzelne Stellwerte über den Entwurf hinaus setzen, für Versuche ohne
## Umbau: `RS_LOOK_SET='{"canopy_close": 0.5, "sun_color": [1, 0.8, 0.6]}'`
## (JSON; Farben und Vektoren als Liste). Gewinnt gegen den Entwurf.
static var _overrides: Variant = null

static func _override_map() -> Dictionary:
	if _overrides == null:
		_overrides = {}
		var raw := OS.get_environment("RS_LOOK_SET")
		if raw != "":
			var parsed: Variant = JSON.parse_string(raw)
			if parsed is Dictionary:
				_overrides = parsed
			else:
				push_error("RS_LOOK_SET ist kein JSON-Objekt: %s" % raw)
	return _overrides

## Wert aus JSON in den Typ des Standards bringen (Zahl, Farbe, Vektor).
static func _as_type_of(v: Variant, fallback: Variant) -> Variant:
	if v is Array:
		if fallback is Color:
			return Color(v[0], v[1], v[2], v[3] if v.size() > 3 else 1.0)
		if fallback is Vector2:
			return Vector2(v[0], v[1])
		if fallback is Vector3:
			return Vector3(v[0], v[1], v[2])
	if fallback is int and (v is float or v is int):
		return int(v)
	return v

## Stellwert `key` des gewählten Entwurfs, sonst `fallback` (Stand Entwurf 1).
static func value(key: String, fallback: Variant) -> Variant:
	var o := _override_map()
	if o.has(key):
		return _as_type_of(o[key], fallback)
	return PRESETS[current()].get(key, fallback)
