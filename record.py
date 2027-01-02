#!/usr/bin/env python3
"""BLE-Spike: Kardia 6L suchen, M2 starten, Rohpakete in SQLite speichern."""
from __future__ import annotations

import argparse
import asyncio
import sys
import time

from bleak import BleakClient, BleakScanner
from bleak.exc import BleakError

from kardia import protocol, store
from kardia.stats import summarize


def is_kardia(device, adv) -> bool:
    name = adv.local_name or device.name or ""
    return name.startswith("Kardia") or protocol.SERVICE_UUID in adv.service_uuids


async def read_battery(client: BleakClient) -> int | None:
    try:
        return (await client.read_gatt_char(protocol.BATTERY_UUID))[0]
    except (BleakError, IndexError):
        return None


async def run(args) -> int:
    print("Suche ... jetzt die beiden oberen Elektroden beruehren und halten.")
    device = await BleakScanner.find_device_by_filter(is_kardia, timeout=args.scan)
    if device is None or not device.name:
        print("Kein Kardia 6L gefunden (Handy-App beendet?)", file=sys.stderr)
        return 1

    db = store.connect(args.db)
    lost = asyncio.Event()
    queue: asyncio.Queue[tuple[int, int, bytes]] = asyncio.Queue()
    seq = 0

    def on_ecg(_char, data: bytearray) -> None:
        nonlocal seq
        queue.put_nowait((seq, time.monotonic_ns(), bytes(data)))
        seq += 1

    def on_reply(_char, data: bytearray) -> None:
        print(f"Antwort auf Kommando: 0x{data.hex()}")

    async with BleakClient(device, disconnected_callback=lambda _: lost.set()) as client:
        battery = await read_battery(client)
        print(f"Verbunden: {device.name}, Batterie: {battery} %")
        # Reihenfolge: Indications, Kommando, erst dann EKG-Notifications
        await client.start_notify(protocol.COMMAND_UUID, on_reply)
        await client.write_gatt_char(
            protocol.COMMAND_UUID, protocol.start_command(device.name), response=True
        )
        rec = store.create_recording(db, device.name, battery)
        await client.start_notify(protocol.ECG_UUID, on_ecg)

        end = time.monotonic() + args.seconds
        while time.monotonic() < end and not lost.is_set():
            await asyncio.sleep(1)
            rows = [queue.get_nowait() for _ in range(queue.qsize())]
            store.add_packets(db, rec, rows)
            print(f"\r{seq} Pakete", end="", flush=True)
        # Vor dem Verlassen merken: das eigene Trennen löst den Callback auch aus
        dropped = lost.is_set()

    store.add_packets(db, rec, [queue.get_nowait() for _ in range(queue.qsize())])
    print(f"\nAufnahme {rec}: {summarize(store.load_packets(db, rec))}")
    if dropped:
        print("Verbindung vorzeitig getrennt", file=sys.stderr)
    return 0 if seq else 2


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--seconds", type=float, default=60)
    ap.add_argument("--scan", type=float, default=60)
    ap.add_argument("--db", default="ecg.db")
    try:
        return asyncio.run(run(ap.parse_args()))
    except (BleakError, TimeoutError) as exc:
        print(f"\nBLE-Fehler: {exc!r} (Gerät gebondet?)", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
