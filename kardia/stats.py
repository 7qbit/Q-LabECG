"""Transportqualitaet einer Aufnahme."""
from __future__ import annotations

from collections import Counter

from .protocol import decode

RAIL = 30_000  # Rohwert nahe Vollausschlag: Elektrodenkontakt pruefen


def summarize(packets: list[tuple[int, bytes]]) -> dict:
    sizes: Counter[int] = Counter(len(p) for _, p in packets)
    good = [(t, decode(p)) for t, p in packets if p and len(p) % 4 == 0]
    pairs = sum(len(s) for _, s in good)
    rate = gap_ms = 0.0
    if len(good) > 1:
        duration = (good[-1][0] - good[0][0]) / 1e9
        if duration > 0:
            rate = (pairs - len(good[0][1])) / duration
        gap_ms = max(b[0] - a[0] for a, b in zip(good, good[1:])) / 1e6
    railed = sum(1 for _, s in good for i, ii in s if abs(i) >= RAIL or abs(ii) >= RAIL)
    return {
        "pakete": len(packets),
        "ungueltig": len(packets) - len(good),
        "paketgroessen": dict(sizes),
        "samplepaare": pairs,
        "rate_hz": round(rate, 1),
        "max_luecke_ms": round(gap_ms, 1),
        "uebersteuert_pct": round(100 * railed / pairs, 2) if pairs else 0.0,
    }
