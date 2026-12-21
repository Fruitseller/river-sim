extends SceneTree
## Headless-Wächter für die Terrain-Kacheln (Issue #235):
##   godot --headless --path game --script res://tests/terrain_tiles.gd
##
## Braucht die GDExtension nicht. Geprüft wird der Flächen-Vertrag von
## scripts/TerrainTiles.gd, auf dem die Flussbänder stehen (sie nehmen ihre
## Höhen von genau dieser Fläche, SimRender `renderSurfaceHeight`):
##  - die Kacheln zusammen bilden dieselbe Dreiecksmenge wie das frühere
##    PlaneMesh (gleiche Punkte, Teilung entlang der Anti-Diagonale), auch mit
##    schmaler letzter Kachel;
##  - die Zahl der Quads ist (grid − 1)², keine Lücke, keine Doppelung;
##  - jede Kachel-AABB enthält alle ihre Vertices (sonst cullt Godot eine
##    sichtbare Kachel), auch bei Dichte 2 und 4;
##  - `set_height_range` zieht die AABB aller Kacheln nach (eine geladene Welt
##    kann eine andere Untergrenze mitbringen, Issue #254);
##  - Dichte nach Abstand (#341): nahe Kacheln dichter als ferne, gemessen zur
##    Geländehöhe statt zur AABB, höchstens `max_rebuilds` Neubauten je Aufruf;
##  - eine explizit gesetzte Kachelgröße gewinnt gegen `RS_TILE_QUADS`.

const TerrainTiles = preload("res://scripts/TerrainTiles.gd")
var failures := 0

func _init() -> void:
	# Kleine Gitter mit voller, schmaler und einzelner letzter Kachel.
	for case in [[5, 4], [9, 4], [20, 4], [37, 8]]:
		_check_against_plane_mesh(case[0], case[1])
	_check_aabb_and_density()
	if failures > 0:
		quit(1)
		return
	print("TERRAIN_TILES_OK")
	quit(0)

func _check(value: bool, message: String) -> void:
	if not value:
		failures += 1
		print("FAIL: ", message)

func _build(grid: int, quads: int) -> Node3D:
	var t: Node3D = TerrainTiles.new()
	t.tile_quads = quads
	root.add_child(t)
	t.build(8.0, grid, StandardMaterial3D.new(), -1.0, 1.0)
	return t

## Dreiecke als Menge sortierter Eckpunkt-Schlüssel in Gitterindizes (das
## PlaneMesh summiert seine Positionen schrittweise auf, die Kacheln rechnen
## sie exakt; auf Weltkoordinaten unterschieden sie sich in der 4. Stelle).
static func _triangles(arrays: Array, out: Dictionary, grid: int) -> int:
	var cell := 8.0 / float(grid - 1)
	var v: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var ix: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	@warning_ignore("integer_division")
	var n := ix.size() / 3
	for t in n:
		var pts := []
		for c in 3:
			var p := v[ix[t * 3 + c]]
			pts.append("%d,%d" % [roundi((p.x + 4.0) / cell), roundi((p.z + 4.0) / cell)])
		pts.sort()
		out[" ".join(pts)] = true
	return n

func _check_against_plane_mesh(grid: int, quads: int) -> void:
	var pm := PlaneMesh.new()
	pm.size = Vector2(8.0, 8.0)
	pm.subdivide_width = grid - 2
	pm.subdivide_depth = grid - 2
	var plane := {}
	_triangles(pm.get_mesh_arrays(), plane, grid)
	var t := _build(grid, quads)
	_check(t.tile_quads == quads, "explizite Kachelgröße %d muss gelten" % quads)
	var tiles := {}
	var count := 0
	for mi: MeshInstance3D in t.instances:
		count += _triangles(mi.mesh.surface_get_arrays(0), tiles, grid)
	_check(count == 2 * (grid - 1) * (grid - 1),
		"Gitter %d: %d Dreiecke statt %d (Lücke oder Doppelung)" % [grid, count, 2 * (grid - 1) * (grid - 1)])
	var missing := 0
	for k in plane:
		if not tiles.has(k):
			missing += 1
	_check(missing == 0 and tiles.size() == plane.size(),
		"Gitter %d: Kacheln weichen vom PlaneMesh ab (%d fehlen, %d statt %d)"
		% [grid, missing, tiles.size(), plane.size()])
	t.free()

## Abstands-Dichte: Kamera dicht über Kachel 0, Gelände flach auf Höhe 0.
func _check_lod(t: Node3D) -> void:
	for tile in t.tile_count():
		t.set_density(tile, 1)
	t.enable_lod((t.grid - 1) * 4 + 1)
	_check(is_equal_approx(t.lod_for(4), 0.0) and t.lod_for(1) > 1.9,
		"Mip-Stufe je Dichte: fein bei 4, grob bei 1 (%s, %s)" % [t.lod_for(4), t.lod_for(1)])
	var box: AABB = t.tile_aabb(0)
	var eye := Vector3(box.position.x + 0.1, 0.5, box.position.z + 0.1)
	var flat := func(_x: float, _z: float) -> float: return 0.0
	t.update_lod(eye, 1000.0, flat, 1)
	var changed := 0
	for tile in t.tile_count():
		if t.density(tile) != 1:
			changed += 1
	_check(t.density(0) == 4 and changed == 1,
		"Die nächste Kachel wird zuerst dicht, eine je Aufruf (Kachel 0: %d, geändert: %d)" % [t.density(0), changed])
	t.update_lod(eye, 1000.0, flat, 1000)
	var far: int = t.tile_count() - 1
	t.update_lod(Vector3(eye.x, 1e4, eye.z), 1000.0, flat, 1000)
	_check(t.density(0) == 1 and t.density(far) == 1,
		"Aus großer Höhe fallen alle Kacheln auf Dichte 1 zurück")
	# Hoch über einer flachen Welt mit hoher AABB: maßgeblich ist das Gelände.
	t.set_height_range(-3.0, 1e4)
	t.update_lod(Vector3(eye.x, 5e3, eye.z), 1000.0, flat, 1000)
	_check(t.density(0) == 1, "Die AABB-Höhe macht keine Kachel dicht")
	t.lod_fine_texels = 0
	for tile in t.tile_count():
		t.set_density(tile, 1)

func _check_aabb_and_density() -> void:
	var t := _build(20, 4)
	for d in [1, 2, 4]:
		for tile in t.tile_count():
			t.set_density(tile, d)
			var box: AABB = t.tile_aabb(tile).grow(1e-4)
			var v: PackedVector3Array = t.instances[tile].mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
			var r: Rect2i = t.tile_range(tile)
			var surface: int = (r.size.x * d + 1) * (r.size.y * d + 1)
			# Ab Dichte 2 hängt an jedem Rand eine Schürze (#341): jede
			# Randreihe noch einmal, mit UV2.x = 1, sonst gleich.
			var skirt: int = 2 * (r.size.x * d + 1) + 2 * (r.size.y * d + 1) if d > 1 else 0
			_check(v.size() == surface + skirt,
				"Kachel %d, Dichte %d: falsche Vertexzahl" % [tile, d])
			if d > 1 and v.size() == surface + skirt:
				var uv2: PackedVector2Array = t.instances[tile].mesh.surface_get_arrays(0)[Mesh.ARRAY_TEX_UV2]
				var flags_ok := uv2.size() == v.size()
				for k in uv2.size():
					if uv2[k].x != (1.0 if k >= surface else 0.0):
						flags_ok = false
				_check(flags_ok, "Kachel %d, Dichte %d: UV2 markiert nicht genau die Schürze" % [tile, d])
				var w: int = r.size.x * d
				_check(v[surface] == v[0] and v[surface + w] == v[w],
					"Kachel %d, Dichte %d: Schürze liegt nicht unter der Randreihe" % [tile, d])
			for p in v:
				if not box.has_point(Vector3(p.x, (t.y_lo + t.y_hi) * 0.5, p.z)):
					_check(false, "Kachel %d, Dichte %d: Vertex %s außerhalb der AABB" % [tile, d, p])
					break
			_check(t.instances[tile].mesh.custom_aabb.is_equal_approx(t.tile_aabb(tile)),
				"Kachel %d: Mesh-AABB ist nicht die Kachel-AABB" % tile)
	_check_lod(t)
	t.set_height_range(-3.0, 5.0)
	for tile in t.tile_count():
		var box: AABB = t.instances[tile].mesh.custom_aabb
		_check(is_equal_approx(box.position.y, -3.0) and is_equal_approx(box.end.y, 5.0),
			"Kachel %d: set_height_range zieht die Mesh-AABB nicht nach" % tile)
		_check(box.is_equal_approx(t.tile_aabb(tile)),
			"Kachel %d: Mesh-AABB nach set_height_range nicht die Kachel-AABB" % tile)
	t.free()
