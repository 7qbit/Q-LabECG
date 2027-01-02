//! Aufnahmen als Dateien: `<id>.ecg` (Rohdaten) und `<id>.pdf`. Die id ist der Zeitpunkt
//! `JJJJMMTT-HHMMSS`, dadurch sortieren die Namen zeitlich.
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use ecg_core::recording::{self, Recording};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub seconds: u32,
    pub bpm: Option<f32>,
    pub single: bool,
}

pub struct Library {
    pub dir: PathBuf,
}

/// `JJJJMMTT-HHMMSS` als "TT.MM.JJJJ HH:MM".
pub fn date_of(id: &str) -> String {
    match (id.get(0..4), id.get(4..6), id.get(6..8), id.get(9..11), id.get(11..13)) {
        (Some(y), Some(mo), Some(d), Some(h), Some(mi)) => format!("{d}.{mo}.{y} {h}:{mi}"),
        _ => id.to_owned(),
    }
}

/// Nur für den Dienstbenutzer lesbar (Gesundheitsdaten); erst ganz schreiben, dann umbenennen.
pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
    io::Write::write_all(&mut file, data)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

impl Library {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, id: &str, extension: &str) -> PathBuf {
        self.dir.join(format!("{id}.{extension}"))
    }

    pub fn pdf_path(&self, id: &str) -> PathBuf {
        self.path(id, "pdf")
    }

    pub fn save(&self, id: &str, data: &Recording, pdf: &[u8]) -> io::Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        write_private(&self.pdf_path(id), pdf)?;
        // zuletzt: erst damit erscheint die Aufnahme im Verlauf
        write_private(&self.path(id, "ecg"), &recording::encode(data))
    }

    /// Vormerken, dass das PDF noch in die Freigabe muss; übersteht Neustarts.
    pub fn queue(&self, id: &str) -> io::Result<()> {
        write_private(&self.path(id, "send"), b"")
    }

    pub fn queued(&self, id: &str) -> bool {
        self.path(id, "send").exists()
    }

    pub fn unqueue(&self, id: &str) {
        let _ = fs::remove_file(self.path(id, "send"));
    }

    pub fn load(&self, id: &str) -> Option<Recording> {
        recording::decode(&fs::read(self.path(id, "ecg")).ok()?)
    }

    pub fn delete(&self, id: &str) -> io::Result<()> {
        fs::remove_file(self.path(id, "ecg"))?;
        self.unqueue(id);
        match fs::remove_file(self.pdf_path(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Kennungen aller Aufnahmen, neueste zuerst.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".ecg").map(str::to_owned))
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids
    }

    /// Nur die Kopfzeilen lesen.
    pub fn entry(&self, id: &str) -> Option<Entry> {
        let mut head = [0u8; 200];
        let mut file = fs::File::open(self.path(id, "ecg")).ok()?;
        let n = io::Read::read(&mut file, &mut head).ok()?;
        let text = String::from_utf8_lossy(&head[..n]);
        let head = text.split("\n\n").next()?;
        let value = |key: &str| head.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        Some(Entry {
            id: id.to_owned(),
            seconds: value("seconds")?.parse().ok()?,
            bpm: value("bpm").and_then(|v| v.parse().ok()),
            single: value("single") == Some("true"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_list_load_delete() {
        let dir = std::env::temp_dir().join(format!("qlab-store-{}", std::process::id()));
        let library = Library::new(dir.clone());
        let data = Recording { single: true, samples: vec![Some((1, 2)); 3000], bpm: Some(64.0), rmssd_ms: None };
        library.save("20270102-100000", &data, b"%PDF").unwrap();
        library.save("20270102-110000", &data, b"%PDF").unwrap();
        assert_eq!(library.ids(), ["20270102-110000", "20270102-100000"]);
        let entry = library.entry("20270102-100000").unwrap();
        assert_eq!((entry.seconds, entry.bpm, entry.single), (10, Some(64.0), true));
        assert_eq!(library.load("20270102-100000"), Some(data));
        library.queue("20270102-100000").unwrap();
        assert!(library.queued("20270102-100000") && !library.queued("20270102-110000"));
        library.delete("20270102-100000").unwrap();
        assert_eq!(library.ids().len(), 1);
        assert!(!library.queued("20270102-100000"));
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(date_of("20270102-100000"), "02.01.2027 10:00");
    }
}
