#!/usr/bin/env python3
"""Wirksame Streukoeffizienten der Luft für lineares sRGB.

Der Himmel wird je Farbkanal mit EINEM Koeffizienten gerechnet. Nimmt man dafür
die Werte einzelner Wellenlängen (680/550/440 nm), wird er graulila, weil sRGB-
Kanäle breite, überlappende Bänder sind (Bruneton 2017, § Precomputed
luminance). Hier wird spektral gerechnet (400–700 nm, 5 nm), mit den
Normalbetrachter-Kurven nach sRGB gewandelt und der Satz aus drei Koeffizienten
für Rayleigh und Ozon gesucht, der Sonnenfarbe und Himmel (Einfachstreuung) über
die vorkommenden Luftmassen am besten trifft. Ergebnis: Konstanten RAYLEIGH und
OZONE in crates/renderer/src/fields/light/atmosphere.rs.
"""
import numpy as np

lam = np.arange(400.0, 701.0, 5.0)


def lobe(x, m, a, b):
    return np.exp(-0.5 * ((x - m) * np.where(x < m, a, b)) ** 2)


# CIE 1931 nach Wyman, Sloan, Shirley 2013 (mehrgipflige Näherung).
X = 1.056 * lobe(lam, 599.8, 0.0264, 0.0323) + 0.362 * lobe(lam, 442.0, 0.0624, 0.0374) - 0.065 * lobe(lam, 501.1, 0.0490, 0.0382)
Y = 0.821 * lobe(lam, 568.8, 0.0213, 0.0247) + 0.286 * lobe(lam, 530.9, 0.0613, 0.0322)
Z = 1.217 * lobe(lam, 437.0, 0.0845, 0.0278) + 0.681 * lobe(lam, 459.0, 0.0385, 0.0725)
M = np.array([[3.2406, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570]])
# Sonne über der Atmosphäre als Schwarzer Körper, 5778 K.
sun = lam**-5 / (np.exp(1.4388e7 / (lam * 5778.0)) - 1.0)


def rgb(spectrum):
    v = M @ np.array([(spectrum * c).sum() for c in (X, Y, Z)])
    w = M @ np.array([(sun * c).sum() for c in (X, Y, Z)])
    return v / w  # die Sonne im All ist weiß


# Optische Dicken im Zenit: Rayleigh (Bodhaine 1999), Ozon 300 DU
# (Chappuis-Band als zwei Gauß-Kurven, Maximum 5,0e-25 m² bei 603 nm).
tau_r = 0.00864 * (lam / 1000) ** -(3.916 + 0.074 * lam / 1000 + 0.050 / (lam / 1000))
sigma = 4.6e-25 * np.exp(-0.5 * ((lam - 603) / 38) ** 2) + 1.0e-25 * np.exp(-0.5 * ((lam - 540) / 40) ** 2)
tau_o = sigma * 300 * 2.687e20

cases = []
for m_sun in (1.0, 2.3, 4.5, 8.0):
    cases.append(("sonne", m_sun, 0.0))
    for m_view in (1.0, 2.0, 5.0, 12.0):
        cases.append(("himmel", m_sun, m_view))


def model(kind, ms, mv, r, o):
    if kind == "sonne":
        return np.exp(-(r + o) * ms)
    # Einfachstreuung: Sonne bis in halbe Tiefe, Aufbau entlang des Blicks.
    return np.exp(-(0.4 * r + o) * ms) * (1 - np.exp(-r * mv))


target = [rgb(sun * model(k, a, b, tau_r, tau_o)) for k, a, b in cases]


def error(p):
    r, o = np.exp(p[:3]), np.exp(p[3:])
    e = 0.0
    for (k, a, b), t in zip(cases, target):
        v = model(k, a, b, r, o)
        # Farbe zählt mehr als Helligkeit, sehr dunkle Fälle wenig.
        w = t.sum() ** 0.5
        e += w * ((v / v.sum() - t / t.sum()) ** 2).sum() * 9 + 0.3 * w * ((v - t) ** 2).sum()
    return e


rng = np.random.default_rng(1)
best = np.log(np.array([0.0464, 0.108, 0.265, 0.0098, 0.028, 0.0013]))
start = best.copy()
e_best = error(best)
step = 0.3
for k in range(60000):
    p = best + rng.normal(size=6) * step
    p[3:] = np.maximum(p[3:], np.log(1e-5))
    e = error(p)
    if e < e_best:
        best, e_best = p, e
        step *= 1.05
    else:
        step = max(step * 0.9995, 1e-4)
r, o = np.exp(best[:3]), np.exp(best[3:])
print(f"Fehler Einzelwellenlängen {error(start):.4f}, angepasst {e_best:.4f}")
print("RAYLEIGH je km:", r / 8.0)
print("OZONE je km:   ", o / 15.0)
for (k, a, b), t in zip(cases, target):
    v0 = model(k, a, b, np.exp(start[:3]), np.exp(start[3:]))
    v = model(k, a, b, r, o)
    print(k, a, b, "spektral", np.round(t / t.max(), 2), "neu", np.round(v / v.max(), 2), "alt", np.round(v0 / v0.max(), 2))
