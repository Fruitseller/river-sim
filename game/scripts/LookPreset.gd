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
			"rock_ridge": 0.6, "rock_band": 0.45, "rock_band_onset": 0.5,
			"bound_up": 0.32, "bound_down": 0.40, "strength_steep": 1.6,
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
		"sun_energy": 1.7,
		"sky_top": Color(0.36, 0.45, 0.56),
		"sky_horizon": Color(0.74, 0.78, 0.80),
		"ambient_energy": 0.85,
		"ambient_color": Color(0.58, 0.60, 0.60),
		"exposure": 1.05,
		"agx_contrast": 1.3,
		"saturation": 1.02,
		"fog_density": 0.0026,
		"fog_sun_scatter": 0.1,
		"cloud_strength": 0.12,
		# Nebelbänke an Flanken und Küste, breiter und häufiger.
		"mist_band": Vector2(0.05, 0.55),
		"mist_bank": Vector2(0.28, 0.60),
		"mist_size": 1.4,
		"mist_opacity": 0.7,
		"mist_coast": 1.0,
		# Gelände: Fels tritt zurück, nasse satte Wiesen.
		"look_rock": -0.45,
		"look_dry": -0.4,
		"rock_gain": 0.7,
		# Wald: geschlossen, bis an die Grate, mehr Laub in den Tälern.
		"open_density": 0.55,
		"clear_cut": 0.22,
		"conifer_shift": 0.05,
	},
}

static func current() -> String:
	var name := OS.get_environment("RS_LOOK")
	return name if PRESETS.has(name) else DEFAULT

## Stellwert `key` des gewählten Entwurfs, sonst `fallback` (Stand Entwurf 1).
static func value(key: String, fallback: Variant) -> Variant:
	return PRESETS[current()].get(key, fallback)
