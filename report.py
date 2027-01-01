#!/usr/bin/env python3
"""Kontroll-PDF (6 Ableitungen, 25 mm/s, 10 mm/mV) aus der letzten Aufnahme."""
from __future__ import annotations

import argparse

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
from matplotlib.ticker import MultipleLocator
from scipy.signal import butter, iirnotch, sosfiltfilt, tf2sos

from kardia import protocol, store

FS = protocol.SAMPLE_RATE_HZ
SECONDS = 10
MM = 1 / 25.4


def clean(x: np.ndarray) -> np.ndarray:
    """Nur Darstellung: 0,5-40 Hz plus 50-Hz-Notch, nullphasig.
    Fuer ST-Beurteilung ungeeignet (Hochpass 0,5 Hz verzerrt ST)."""
    x = sosfiltfilt(butter(2, (0.5, 40), "bandpass", fs=FS, output="sos"), x)
    return sosfiltfilt(tf2sos(*iirnotch(50, 30, fs=FS)), x)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--db", default="ecg.db")
    ap.add_argument("--id", type=int)
    ap.add_argument("--start", type=float, default=5, help="Beginn in s")
    ap.add_argument("--counts-per-mv", type=float, default=6553.6,
                    help="VORLAEUFIG, nicht kalibriert")
    ap.add_argument("--out", default="ecg.pdf")
    args = ap.parse_args()

    packets = store.load_packets(store.connect(args.db), args.id)
    raw = np.array(
        [s for _, p in packets if p and len(p) % 4 == 0 for s in protocol.decode(p)],
        dtype=float,
    )
    if len(raw) < 2 * FS:
        raise SystemExit("zu wenig Daten (< 2 s)")
    i, ii = (clean(raw[:, n] / args.counts_per_mv) for n in (0, 1))
    first = max(0, min(int(args.start * FS), len(i) - SECONDS * FS))
    window = slice(first, first + SECONDS * FS)
    leads = protocol.derive(i[window], ii[window])

    # Achsen exakt in mm: 250 x 30 mm je Ableitung (+/-1,5 mV)
    width, height, row = 270, 200, 30
    fig = plt.figure(figsize=(width * MM, height * MM))
    t = np.arange(len(leads[0])) / FS
    for n, (name, y) in enumerate(zip(protocol.LEADS, leads)):
        ax = fig.add_axes((15 / width, (height - 12 - row * (n + 1)) / height,
                           250 / width, row / height))
        ax.plot(t, y, color="black", lw=0.6)
        ax.set_xlim(0, SECONDS)
        ax.set_ylim(-1.5, 1.5)
        ax.xaxis.set_major_locator(MultipleLocator(0.2))
        ax.xaxis.set_minor_locator(MultipleLocator(0.04))
        ax.yaxis.set_major_locator(MultipleLocator(0.5))
        ax.yaxis.set_minor_locator(MultipleLocator(0.1))
        ax.grid(which="major", color="#e08080", lw=0.5)
        ax.grid(which="minor", color="#f4cccc", lw=0.25)
        ax.tick_params(which="both", length=0, labelbottom=False, labelleft=False)
        ax.set_ylabel(name, rotation=0, labelpad=12, va="center")
    fig.text(15 / width, 1 - 7 / height,
             "25 mm/s, 10 mm/mV (Skala unkalibriert), 0,5-40 Hz, Notch 50 Hz", fontsize=8)
    fig.text(15 / width, 4 / height,
             "Technisches Experiment, nicht klinisch validiert, nicht für medizinische Diagnosen.",
             fontsize=7)
    fig.savefig(args.out)
    print(args.out)


if __name__ == "__main__":
    main()
