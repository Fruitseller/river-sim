// Deckung der Kumulus-Schicht der experimentellen Variante „Licht und Luft"
// (#341, `RS_EXPERIMENT=1`), EINMAL für Körper (air/pass.glsl, scripts/Air.gd
// setzt die Datei davor) und Schatten (sun_bake.gdshaderinc). Eigene Datei,
// damit die Materialien nicht das ganze Atmosphärenmodell einbinden.
#ifndef AIR_CLOUD_COVER_GDSHADERINC
#define AIR_CLOUD_COVER_GDSHADERINC

// Kumulus als Feld über der ganzen Welt: die Wolkenkarte (air/cloud_map.glsl)
// trägt die Deckung als kachelbares Rauschen, sie driftet mit dem Wind; über
// der Insel dünnt eine feste Maske sie aus (Kumulus-Inseln über dem Meer, das
// Land bleibt sichtbar). Körper (air/pass.glsl) und Schatten
// (sun_bake.gdshaderinc) lesen dieselbe Deckung.

// Kartenwert (0 … 1) → Deckung 0 … 1 an `xz` (Weltmitte als Ursprung).
// `amount` 0 … 1 ist der Bedeckungsgrad, `clear` (x innen, y außen) der
// Radius der ausgedünnten Zone, `keep` was dort an Bedeckung bleibt.
float air_cloud_cover(float map_value, vec2 xz, float amount, vec2 clear, float keep) {
	float outside = smoothstep(clear.x, clear.y, length(xz));
	float a = amount * mix(keep, 1.0, outside);
	// Je weniger Bedeckung, desto höher die Schwelle: nur die Kerne bleiben.
	return clamp((map_value - (1.0 - a)) / max(a, 1e-3), 0.0, 1.0);
}

#endif
