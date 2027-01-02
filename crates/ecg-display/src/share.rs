//! Eine Datei an ein Netzwerkziel schicken, im Hintergrund.
//! SMB 2/3 ist eingebaut, WebDAV und FTPS übernimmt das `curl` des Systems.
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use crate::personal::{Kind, Target};

const TIMEOUT: Duration = Duration::from_secs(15);

/// Pfad innerhalb der Freigabe.
fn join(folder: &str, name: &str) -> String {
    let folder = folder.trim_matches('/');
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

async fn smb(target: &Target, name: &str, data: &[u8]) -> Result<(), smb2::Error> {
    let address = if target.address.contains(':') { target.address.clone() } else { format!("{}:445", target.address) };
    let mut client = smb2::SmbClient::connect(smb2::ClientConfig {
        addr: address,
        timeout: TIMEOUT,
        username: target.user.clone(),
        password: target.password.clone(),
        ..Default::default()
    })
    .await?;
    let tree = client.connect_share(&target.share).await?;
    // Ordner stufenweise anlegen; "gibt es schon" zeigt sich spätestens beim Schreiben nicht
    let mut path = String::new();
    for part in target.folder.split('/').filter(|p| !p.is_empty()) {
        path = join(&path, part);
        let _ = client.create_directory(&tree, &path).await;
    }
    let file = join(&target.folder, name);
    // erst vollständig hochladen, dann die alte Fassung ersetzen
    let part = format!("{file}.part");
    let result = async {
        client.write_file(&tree, &part, data).await?;
        // beim ersten Mal gibt es noch nichts zu löschen
        let _ = client.delete_file(&tree, &file).await;
        client.rename(&tree, &part, &file).await
    }
    .await;
    if result.is_err() {
        let _ = client.delete_file(&tree, &part).await;
    }
    result?;
    let _ = client.disconnect_share(&tree).await;
    Ok(())
}

/// Wert für eine curl-Konfigurationszeile.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn web(target: &Target, name: &str, path: &PathBuf) -> Result<(), String> {
    // Gesundheitsdaten nie unverschlüsselt übertragen
    if !["https://", "ftps://"].iter().any(|p| target.address.starts_with(p)) {
        return Err("Adresse muss mit https:// oder ftps:// beginnen".into());
    }
    let url = format!("{}/{name}", target.address.trim_end_matches('/'));
    // Zugangsdaten über die Standardeingabe: nicht in der Prozessliste sichtbar
    let mut config = format!("url = {}\nupload-file = {}\n", quoted(&url), quoted(&path.to_string_lossy()));
    if !target.user.is_empty() {
        config += &format!("user = {}\n", quoted(&format!("{}:{}", target.user, target.password)));
    }
    let mut child = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--connect-timeout", "15", "--max-time", "120", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child.stdin.take().ok_or("keine Eingabe")?.write_all(config.as_bytes()).map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn transfer(target: &Target, name: &str, path: &PathBuf) -> Result<(), String> {
    match target.kind {
        Kind::Web => web(target, name, path),
        Kind::Smb => {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
            runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(120), smb(target, name, &data)).await })
                .map_err(|_| "Zeitüberschreitung".to_owned())?
                .map_err(|e| e.to_string())
        }
    }
}

pub fn send(target: Target, name: String, path: PathBuf) -> mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(transfer(&target, &name, &path));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_paths_and_refuses_plaintext() {
        assert_eq!(join("/a/b/", "x.pdf"), "a/b/x.pdf");
        assert_eq!(join("", "x.pdf"), "x.pdf");
        assert_eq!(quoted("a\"b\\c"), "\"a\\\"b\\\\c\"");
        let target = Target { kind: Kind::Web, address: "http://nas/dav".into(), ..Target::default() };
        assert!(web(&target, "x.pdf", &PathBuf::from("/dev/null")).is_err());
    }

    /// Gegen einen echten Server: `SMB_TEST=host:port cargo test -- --ignored`
    /// (Freigabe `ecg`, Benutzer und Passwort `test`).
    #[test]
    #[ignore = "braucht einen SMB-Server"]
    fn sends_to_real_smb_server() {
        let target = Target {
            kind: Kind::Smb,
            address: std::env::var("SMB_TEST").unwrap(),
            share: "ecg".into(),
            folder: "neu/unter ordner".into(),
            user: "test".into(),
            password: "test".into(),
        };
        let path = std::env::temp_dir().join("qlab-smb-test");
        std::fs::write(&path, vec![7u8; 300_000]).unwrap();
        // zweimal: Ordner gibt es dann schon, Datei wird ersetzt
        assert_eq!(transfer(&target, "Prüfung.pdf", &path), Ok(()));
        assert_eq!(transfer(&target, "Prüfung.pdf", &path), Ok(()));
        let wrong = Target { password: "falsch".into(), ..target };
        assert!(transfer(&wrong, "x.pdf", &path).is_err());
    }
}
