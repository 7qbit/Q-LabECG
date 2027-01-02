//! Profil, PIN und Netzwerkziele. Enthält Passwörter im Klartext (für den Versand nötig),
//! deshalb nur für den Dienstbenutzer lesbar.
use std::{fs, io, io::Read, path::PathBuf};

use sha2::{Digest, Sha256};

use crate::store::write_private;

pub const TARGETS: usize = 3;
pub const PIN_LENGTH: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Kind {
    /// Windows-Freigabe, NAS oder Mac ("Dateifreigabe"), SMB 2/3.
    #[default]
    Smb,
    /// WebDAV (https) oder FTPS.
    Web,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub kind: Kind,
    /// SMB: Servername oder IP. Web: vollständige Adresse des Ordners.
    pub address: String,
    pub share: String,
    pub folder: String,
    pub user: String,
    pub password: String,
}

impl Target {
    pub fn configured(&self) -> bool {
        !self.address.is_empty() && (self.kind == Kind::Web || !self.share.is_empty())
    }

    pub fn summary(&self) -> String {
        if !self.configured() {
            return "nicht eingerichtet".into();
        }
        match self.kind {
            Kind::Web => self.address.clone(),
            Kind::Smb => {
                let folder = self.folder.trim_matches('/');
                let slash = if folder.is_empty() { "" } else { "/" };
                format!("smb://{}/{}{slash}{folder}", self.address, self.share)
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Personal {
    pub name: String,
    pub birthday: String,
    /// Salz und Hash. Eine Bildschirmsperre, kein Schutz der Daten auf der Karte.
    pin: Option<(String, String)>,
    pub targets: [Target; TARGETS],
}

fn hash(salt: &str, pin: &str) -> String {
    Sha256::digest(format!("{salt}:{pin}")).iter().map(|b| format!("{b:02x}")).collect()
}

impl Personal {
    pub fn has_pin(&self) -> bool {
        self.pin.is_some()
    }

    pub fn check_pin(&self, pin: &str) -> bool {
        self.pin.as_ref().is_none_or(|(salt, expected)| hash(salt, pin) == *expected)
    }

    pub fn set_pin(&mut self, pin: Option<&str>) -> io::Result<()> {
        self.pin = match pin {
            None => None,
            Some(pin) => {
                let mut random = [0u8; 16];
                fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
                let salt: String = random.iter().map(|b| format!("{b:02x}")).collect();
                let hashed = hash(&salt, pin);
                Some((salt, hashed))
            }
        };
        Ok(())
    }

    fn parse(text: &str) -> Self {
        let mut personal = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.to_owned();
            match key {
                "name" => personal.name = value,
                "birthday" => personal.birthday = value,
                "pin" => personal.pin = value.split_once(':').map(|(s, h)| (s.to_owned(), h.to_owned())),
                _ => {
                    let Some((index, field)) = key.strip_prefix("target").and_then(|k| k.split_once('.')) else { continue };
                    let Some(target) = index.parse().ok().and_then(|i: usize| personal.targets.get_mut(i)) else { continue };
                    match field {
                        "kind" => target.kind = if value == "web" { Kind::Web } else { Kind::Smb },
                        "address" => target.address = value,
                        "share" => target.share = value,
                        "folder" => target.folder = value,
                        "user" => target.user = value,
                        "password" => target.password = value,
                        _ => {}
                    }
                }
            }
        }
        personal
    }

    fn render(&self) -> String {
        let mut text = format!("name={}\nbirthday={}\n", self.name, self.birthday);
        if let Some((salt, hashed)) = &self.pin {
            text += &format!("pin={salt}:{hashed}\n");
        }
        for (i, t) in self.targets.iter().enumerate() {
            let kind = if t.kind == Kind::Web { "web" } else { "smb" };
            text += &format!(
                "target{i}.kind={kind}\ntarget{i}.address={}\ntarget{i}.share={}\ntarget{i}.folder={}\ntarget{i}.user={}\ntarget{i}.password={}\n",
                t.address, t.share, t.folder, t.user, t.password
            );
        }
        text
    }

    fn path() -> PathBuf {
        crate::settings::state_dir().join("personal")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path()).map_or_else(|_| Self::default(), |t| Self::parse(&t))
    }

    pub fn save(&self) -> io::Result<()> {
        write_private(&Self::path(), self.render().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_pin_and_targets() {
        let mut personal = Personal { name: "Erika Muster".into(), birthday: "01.01.1980".into(), ..Personal::default() };
        personal.targets[1] = Target {
            kind: Kind::Smb,
            address: "nas.local".into(),
            share: "ecg".into(),
            folder: "a/b".into(),
            user: "u".into(),
            password: "p=ss wort".into(),
        };
        personal.set_pin(Some("1234")).unwrap();
        let read = Personal::parse(&personal.render());
        assert_eq!(read, personal);
        assert!(read.check_pin("1234") && !read.check_pin("4321"));
        assert_eq!(read.targets[1].summary(), "smb://nas.local/ecg/a/b");
        assert_eq!(read.targets[0].summary(), "nicht eingerichtet");
    }
}
