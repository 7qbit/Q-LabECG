"""SQLite-Speicher. Gespeichert werden die unveraenderten Notifications."""
from __future__ import annotations

import sqlite3
from pathlib import Path

SCHEMA = """
CREATE TABLE IF NOT EXISTS recording (
    id          INTEGER PRIMARY KEY,
    started_utc TEXT NOT NULL DEFAULT (datetime('now')),
    device_name TEXT NOT NULL,
    battery_pct INTEGER
);
CREATE TABLE IF NOT EXISTS packet (
    recording_id INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    seq          INTEGER NOT NULL,
    t_ns         INTEGER NOT NULL,  -- monotone Empfangszeit des Hosts
    payload      BLOB NOT NULL,
    PRIMARY KEY (recording_id, seq)
) WITHOUT ROWID;
"""


def connect(path: str | Path) -> sqlite3.Connection:
    db = sqlite3.connect(path)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA foreign_keys=ON")
    db.executescript(SCHEMA)
    return db


def create_recording(db, device_name: str, battery_pct: int | None) -> int:
    with db:
        cur = db.execute(
            "INSERT INTO recording (device_name, battery_pct) VALUES (?, ?)",
            (device_name, battery_pct),
        )
    return cur.lastrowid


def add_packets(db, recording_id: int, rows: list[tuple[int, int, bytes]]) -> None:
    with db:
        db.executemany(
            "INSERT INTO packet VALUES (?, ?, ?, ?)",
            [(recording_id, *row) for row in rows],
        )


def load_packets(db, recording_id: int | None = None) -> list[tuple[int, bytes]]:
    if recording_id is None:
        recording_id = db.execute("SELECT max(id) FROM recording").fetchone()[0]
    return db.execute(
        "SELECT t_ns, payload FROM packet WHERE recording_id = ? ORDER BY seq",
        (recording_id,),
    ).fetchall()
