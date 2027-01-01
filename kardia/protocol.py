"""KardiaMobile 6L, M2-Modus. Inoffiziell, aus oeffentlichem Reverse Engineering.

Quellen: github.com/ShaneBreazeale/kardia-rs, cmorche/cardiolocal,
Skjld-labs/kardia-ecg-reader-macos-public
"""
from __future__ import annotations

import hashlib
import struct

SERVICE_UUID = "ac060001-328c-a28f-9846-5a8aa212661b"
COMMAND_UUID = "ac060002-328c-a28f-9846-5a8aa212661b"  # write + indicate
ECG_UUID = "ac060003-328c-a28f-9846-5a8aa212661b"      # notify
BATTERY_UUID = "00002a19-0000-1000-8000-00805f9b34fb"

SAMPLE_RATE_HZ = 300
LEADS = ("I", "II", "III", "aVR", "aVL", "aVF")


def start_command(device_name: str) -> bytes:
    """'M2 K' + erste 8 Bytes von SHA-256("Triangle" + Advertising-Name) als Hex."""
    digest = hashlib.sha256(f"Triangle{device_name}".encode()).hexdigest()
    return f"M2 K{digest[:16]}".encode()


def decode(payload: bytes) -> list[tuple[int, int]]:
    """Notification -> [(I, II), ...] als int16 LE.

    Beobachtet wurden 36 Bytes (9 Paare) und bei kleiner MTU 20 Bytes (5 Paare).
    """
    if not payload or len(payload) % 4:
        raise ValueError(f"unerwartete Paketlaenge: {len(payload)}")
    return list(struct.iter_unpack("<hh", payload))


def derive(lead_i: float, lead_ii: float) -> tuple[float, ...]:
    """Reihenfolge wie LEADS (Einthoven/Goldberger)."""
    return (
        lead_i,
        lead_ii,
        lead_ii - lead_i,
        -(lead_i + lead_ii) / 2,
        lead_i - lead_ii / 2,
        lead_ii - lead_i / 2,
    )
