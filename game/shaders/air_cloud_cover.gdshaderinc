// Deckung der Kumulus-Schicht von „Licht und Luft"
// (#341, Standard, `RS_AIR=0` aus), EINMAL für Körper (air/pass.glsl, scripts/Air.gd
// setzt die Datei davor) und Schatten (sun_bake.gdshaderinc). Eigene Datei,
// damit die Materialien nicht das ganze Atmosphärenmodell einbinden.
#ifndef AIR_CLOUD_COVER_GDSHADERINC
#define AIR_CLOUD_COVER_GDSHADERINC

// Kumulus als Feld über der ganzen Welt: die Wolkenkarte (air/cloud_map.glsl)
// trägt die Deckung als kachelbares Rauschen, sie driftet mit dem Wind; über
// der Insel dünnt eine feste Maske sie aus (Kumulus-Inseln über dem Meer, das
// Land bleibt sichtbar). Körper (air/pass.glsl) und Schatten
// (sun_bake.gdshaderinc) lesen dieselbe Deckung.

// Ab hier nur „Wolken und offenes Meer" (Standard; `RS_SKYSEA=0` nimmt E3: air/pass_skysea.glsl,
// air/cloud_map_skysea.glsl und der zweite Zweig von air_cloud_lit).

// Windrichtung (Lighting.AIR_CLOUD_WIND, normiert): die Karte ist längs
// ihrer x-Achse gestreckt (Wolkenstraßen), diese Achse zeigt in den Wind.
const vec2 AIR_CLOUD_AXIS = vec2(0.93897, 0.34429);

// Abstand zur Kamera (Welteinheiten), ab dem Wolken einblenden: eine
// Kamera in der Wolkenschicht (Tal-Ansicht) sähe sonst eine Wand aus Watte.
// Ihr Schatten blendet mit (air/pass_skysea.glsl, sun_bake.gdshaderinc): ein
// Schatten ohne sichtbare Wolke las sich als schmutziger Fleck.
const vec2 AIR_CLOUD_NEAR = vec2(18.0, 45.0);

// Welt-xz → Kartenkoordinate (kachelnd). `drift` verschiebt die Karte mit dem
// Wind, `tile` ist ihre Kantenlänge in Welteinheiten.
vec2 air_cloud_uv(vec2 xz, vec2 drift, float tile) {
	vec2 q = xz + drift;
	return vec2(dot(q, AIR_CLOUD_AXIS), dot(q, vec2(-AIR_CLOUD_AXIS.y, AIR_CLOUD_AXIS.x))) / tile;
}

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
