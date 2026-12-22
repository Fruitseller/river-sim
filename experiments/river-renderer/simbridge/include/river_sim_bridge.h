/*
 * river_sim_bridge.h: C-ABI der river-sim-Simulation (Bibliothek RiverSimBridge).
 *
 * Von Hand geschrieben. Gegenstücke: simbridge/Sources/RiverSimBridge/Bridge.swift
 * und crates/simbridge/src/ffi.rs (crates/simbridge/tests/header.rs vergleicht
 * die Funktionsnamen aller drei).
 *
 * Threads: ein Handle gehört EINEM Thread zur Zeit. Es darf den Besitzer
 * wechseln, aber nie von zwei Threads gleichzeitig benutzt werden. Verschiedene
 * Handles sind unabhängig.
 *
 * Hintergrund-Schritt: rsb_step_ready und rsb_step_in_flight blockieren nie.
 * Jede ANDERE Funktion mit Handle wartet zuerst einen rechnenden Schritt ab.
 *
 * Fehler: Funktionen mit int32_t liefern RSB_OK oder einen negativen Code,
 * Funktionen mit int64_t eine Größe oder einen negativen Code. Die deutsche
 * Meldung dazu liefert rsb_last_error auf DEMSELBEN Thread; sie gilt nur, wenn
 * der letzte Aufruf gescheitert ist.
 *
 * Koordinaten: x, z und Radien in Welteinheiten, Weltmitte = (0, 0);
 * Zelle (i, j) liegt bei x = -welt/2 + i*zelle, z = -welt/2 + j*zelle.
 * Höhen sind Sim-Höhen; Welt-Y = Höhe * rsb_height_scale().
 */
#ifndef RIVER_SIM_BRIDGE_H
#define RIVER_SIM_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct RSBWorld RSBWorld; /* undurchsichtig */

enum {
    RSB_OK = 0,
    RSB_ERR_ARGUMENT = -1, /* ungültiges Argument, auch NULL-Handle */
    RSB_ERR_STEP = -2,     /* Schritt schon unterwegs bzw. keiner unterwegs */
    RSB_ERR_IO = -3,       /* Speichern oder Laden gescheitert */
    RSB_ERR_FRAME = -4     /* Frame-Feld ohne gültiges rsb_prepare_frame */
};

/* Version dieser ABI. rsb_abi_version nennt die der Bibliothek; ist sie eine
 * andere, passen Programm und Bibliothek nicht zusammen: sonst nichts aufrufen. */
#define RSB_ABI_VERSION 1
int32_t rsb_abi_version(void);

/* Größter einzelner Schritt. Weiter kommt man in Stücken. */
#define RSB_MAX_STEP_YEARS 100000.0

/* Elementtypen der Felder */
enum { RSB_F32 = 0, RSB_I32 = 1, RSB_U32 = 2, RSB_U8 = 3 };

/* Werkzeuge, Werte wie SimCore.BrushTool */
enum {
    RSB_TOOL_RAISE = 0,
    RSB_TOOL_LOWER = 1,
    RSB_TOOL_SMOOTH = 2,
    RSB_TOOL_FLATTEN = 3,
    RSB_TOOL_ROUGHEN = 4,
    RSB_TOOL_PICKAXE = 5
};

/* Letzte Fehlermeldung dieses Threads als UTF-8 mit Null-Byte. Rückgabe: Länge
 * samt Null-Byte. Ist capacity kleiner (oder buffer NULL), wird nichts kopiert. */
int64_t rsb_last_error(char *buffer, int64_t capacity);

/* --- Welt --------------------------------------------------------------- */

/* Erzeugt eine Welt mit SimConfig.production; blockiert bis zum Ende des
 * Einlaufs. n = 0: Produktionsgitter; sonst 64…4096 bei gleicher Zellgröße
 * (kleinere Welt, für Tests). settle_years < 0: Einlauf der Produktion.
 * NULL bei Fehler. */
RSBWorld *rsb_create(uint32_t seed, int32_t n, double settle_years);
/* Beginnt mit einem Spielstand, erzeugt also keine Welt; Gitter und Config aus
 * der Datei, Prüfungen wie rsb_load. NULL bei Fehler. */
RSBWorld *rsb_open(const char *path);
/* Gibt das Handle frei, wartet einen rechnenden Schritt ab. NULL ist erlaubt. */
void rsb_destroy(RSBWorld *world);
/* Neue Welt im selben Handle, Gitter und Config bleiben. */
int32_t rsb_generate(RSBWorld *world, uint32_t seed, double settle_years);

/* Rechnet synchron, 0 < years <= RSB_MAX_STEP_YEARS, sonst RSB_ERR_ARGUMENT. */
int32_t rsb_step(RSBWorld *world, double years);
/* Startet denselben Schritt im Hintergrund und kehrt sofort zurück.
 * RSB_ERR_STEP, solange der vorige nicht abgeholt ist. */
int32_t rsb_begin_step(RSBWorld *world, double years);
/* 1 = fertig, 0 = rechnet noch oder keiner unterwegs, negativ = Fehler. */
int32_t rsb_step_ready(const RSBWorld *world);
/* 1 = gestartet und noch nicht abgeholt, 0 = nein, negativ = Fehler. */
int32_t rsb_step_in_flight(const RSBWorld *world);
/* Holt den Schritt ab (wartet, falls er rechnet). RSB_ERR_STEP, wenn keiner
 * unterwegs ist. */
int32_t rsb_finish_step(RSBWorld *world);

/* --- Pinsel -------------------------------------------------------------- */

/* Ein Hieb. Beträge ab 1e9 sind ein Fehler. target ist die Zielhöhe von RSB_TOOL_FLATTEN, sonst ohne Wirkung.
 * RSB_TOOL_PICKAXE deckelt den Radius auf drei Zellen. */
int32_t rsb_brush(RSBWorld *world, int32_t tool, double x, double z,
                  double radius, double strength, double target);
/* Nachzug nach Pinselhieben: Abfluss, Seespiegel, Klima, Höhenbänder. */
int32_t rsb_recompute_flow(RSBWorld *world);

/* --- Spielstand (.rsworld) ------------------------------------------------ */

/* Rückgabe: geschriebene Byte. */
int64_t rsb_save(RSBWorld *world, const char *path);
/* Ersetzt die Welt samt Config, Gitter und Weltgröße können sich also ändern.
 * Prüft Prüfsumme und Werte. Bei Fehler bleibt alles, wie es war, auch der
 * vorbereitete Frame. */
int32_t rsb_load(RSBWorld *world, const char *path);

/* Gitter n bzw. Weltgröße (NaN bei Fehler) eines Spielstands. Liest nur den
 * Dateianfang: ob der Rest heil ist, sagt erst rsb_load. */
int32_t rsb_saved_grid_size(const char *path);
double rsb_saved_world_size(const char *path);

/* --- Kennzahlen (NaN bzw. negativ bei NULL-Handle) ------------------------- */

/* Seed der Welt, nach rsb_load der des Spielstands; 0 bei NULL-Handle. */
uint32_t rsb_seed(const RSBWorld *world);
double rsb_year(const RSBWorld *world);
int32_t rsb_grid_size(const RSBWorld *world);
double rsb_world_size(const RSBWorld *world);
double rsb_cell_size(const RSBWorld *world);
double rsb_sea_level(const RSBWorld *world);
/* Grenzen, in denen Sim und Werkzeuge die Höhe halten. */
double rsb_height_floor(const RSBWorld *world);
double rsb_height_ceiling(void);
double rsb_height_scale(void);
/* Fingerabdruck des kompletten Zustands, nur auf derselben Maschine
 * vergleichbar. */
int32_t rsb_fingerprint(const RSBWorld *world, uint64_t *out);

/* --- Felder --------------------------------------------------------------- */

/* Zwei Sorten. Felder mit Vorsatz sim_ liest rsb_read_field jederzeit aus der
 * Welt. Die übrigen (heights, filled, bands, water, color, surface, cover, flow,
 * protect, forest, plume) sind Render-Aufbereitung und kommen aus dem Frame, den
 * rsb_prepare_frame rechnet. Jede Änderung der Welt (generate, step, begin_step,
 * brush, recompute_flow, load) verwirft ihn, ein abgelehnter Aufruf nicht. Wer rsb_prepare_frame ruft und dann
 * beide Sorten liest, hat also immer EINEN Weltstand. Nach Pinselhieben vorher
 * rsb_recompute_flow, sonst ist der Abfluss alt. Mehrfach rufen kostet nichts.
 *
 * water, protect und forest hängen auch an früheren Frames DESSELBEN Handles:
 * Wald wächst über Jahre nach, das Wasser klingt über Frames ab. Dieselbe Welt
 * kann dort also anders aussehen, je nachdem, wie oft vorher ein Frame entstand.
 * generate, load und jeder Pinselhieb beginnen das Wald-Gedächtnis neu. */
int32_t rsb_prepare_frame(RSBWorld *world);

/* Zahl der Felder; Liste und Namen sind je Bibliothek fest. */
int32_t rsb_field_count(void);
/* Name (lebt so lange wie die Bibliothek), Elementtyp RSB_F32…, Komponenten je
 * Eintrag, is_grid 1 = Karte n×n (row-major, j*n + i), 0 = Liste. */
int32_t rsb_field_info(int32_t index, const char **name, int32_t *element,
                       int32_t *components, int32_t *is_grid);
/* Kopiert ein Feld nach buffer. Rückgabe: benötigte BYTES. Ist capacity
 * (Bytes) kleiner oder buffer NULL, wird nichts kopiert. 0 = Feld leer, die
 * zugehörige Physik ist aus. Little-Endian, buffer braucht keine Ausrichtung. */
int64_t rsb_read_field(const RSBWorld *world, const char *name, void *buffer,
                       int64_t capacity);

#ifdef __cplusplus
}
#endif
#endif
