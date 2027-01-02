use std::process::Command;

/// Stand des Quelltexts für die Systemseite. Ohne git: "unbekannt".
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        // im Build-Container gehört das Verzeichnis einem anderen Benutzer
        .args(["-c", "safe.directory=*", "-C", "../.."])
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    let mut commit = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unbekannt".into());
    if git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty()) {
        commit.push_str(" + lokale Änderungen");
    }
    let date = git(&["log", "-1", "--format=%cs"]).unwrap_or_else(|| "unbekannt".into());
    println!("cargo:rustc-env=GIT_COMMIT={commit}");
    println!("cargo:rustc-env=GIT_DATE={date}");
    for path in ["../../.git/HEAD", "../../.git/index", "../../.git/refs/heads/main"] {
        println!("cargo:rerun-if-changed={path}");
    }

    slint_build::compile("ui/main.slint").expect("Slint");
}
