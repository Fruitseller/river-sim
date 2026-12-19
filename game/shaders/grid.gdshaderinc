// Welt-xz → Texturkoordinate des Sim-Gitters (Issue #264: EINE Quelle für
// Terrain, Fluss-Bänder, Korridor und Ozean). Texelzentriert: Zelle k liegt
// bei −world_size/2 + k·world_size/(grid_n − 1) (Mesh, Main.gd `step`) und ist
// Texel k mit Mitte (k + ½)/grid_n. Bis zum Review zu #174 stand im Terrain
// (x + world_size/2)/world_size; das traf die Mitte, wich zum Rand hin aber
// um bis zu einen halben Texel ab (am Rand ~8 m).
// Erwartet die Uniforms `world_size` und `grid_n` beim Einbinder.
#ifndef GRID_GDSHADERINC
#define GRID_GDSHADERINC

vec2 grid_uv(vec2 xz) {
	float n = max(grid_n, 2.0);
	return ((xz / world_size + 0.5) * (n - 1.0) + 0.5) / n;
}

#endif
