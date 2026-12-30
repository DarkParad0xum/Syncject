use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Temporaerer Ordner fuer Tests (`TEMP`).
pub fn test_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("Testordner anlegen")
}

/// Zip ohne Kompression aus Name und Inhalt.
pub fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let at = out.len() as u32;
        let size = data.len() as u32;
        // Version, Flags, Methode, Zeit, Datum, CRC (prueft der Leser nicht), Groessen, Laenge des Namens, Extra
        let mut common = vec![20u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        common.extend(size.to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0, 0]);
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(*data);
        dir.extend(0x0201_4b50u32.to_le_bytes());
        dir.extend([20, 0]);
        dir.extend(&common);
        dir.extend([0; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let (n, at, len) = (files.len() as u16, out.len() as u32, dir.len() as u32);
    out.extend(dir);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0; 2]);
    out
}

/// Pfad von `<target>\debug\rclone-fake.exe`. Baut den Fake einmal je Testprozess
/// (`cargo build -p rclone-fake`, ohne Aenderung ein No-op), damit nie ein veralteter
/// Fake laeuft. `<target>` ist `CARGO_TARGET_DIR`, sonst `target` im Workspace.
pub fn fake_rclone() -> PathBuf {
    static FAKE: OnceLock<PathBuf> = OnceLock::new();
    FAKE.get_or_init(|| {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = match std::env::var_os("CARGO_TARGET_DIR") {
            Some(dir) => workspace.join(dir),
            None => workspace.join("target"),
        };
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let out = std::process::Command::new(cargo)
            .args(["build", "-p", "rclone-fake"])
            .current_dir(&workspace)
            .output()
            .expect("cargo build -p rclone-fake starten");
        assert!(
            out.status.success(),
            "rclone-fake bauen fehlgeschlagen: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let exe = target.join("debug").join("rclone-fake.exe");
        exe.canonicalize().expect("rclone-fake.exe fehlt")
    })
    .clone()
}

/// Eine Antwort des Fake-Servers.
#[derive(Clone)]
pub struct Route {
    pub path: String,
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

/// Kleiner HTTP-Server auf 127.0.0.1 fuer Update-Tests. Antwortet je Pfad mit der Route, sonst
/// 404. Ist `auth` gesetzt, bekommt eine Anfrage ohne genau diesen Authorization-Header 401.
/// Gibt die Basisadresse zurueck (`http://127.0.0.1:<port>`); der Server laeuft bis Prozessende.
pub fn fake_http(routes: Vec<Route>, auth: Option<String>) -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("Fake-Server binden");
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut header_auth = None;
            let mut body_len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("authorization") {
                        header_auth = Some(v.trim().to_string());
                    }
                    if k.eq_ignore_ascii_case("content-length") {
                        body_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            // Rumpf lesen: sonst setzt Windows die Verbindung beim Schliessen zurueck (RST),
            // bevor der Client die Antwort hat.
            let mut body_in = vec![0u8; body_len];
            let _ = std::io::Read::read_exact(&mut reader, &mut body_in);
            let (status, ctype, body) = match (&auth, header_auth) {
                (Some(want), got) if got.as_deref() != Some(want.as_str()) => {
                    (401, "text/plain", b"unauthorized".to_vec())
                }
                _ => match routes.iter().find(|r| r.path == path) {
                    Some(r) => (r.status, r.content_type, r.body.clone()),
                    None => (404, "text/plain", b"not found".to_vec()),
                },
            };
            let mut s = stream;
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
            // Sauber schliessen: erst die Schreibseite (FIN), dann lesen, bis der Client zu ist.
            // Ein hartes Schliessen setzt unter Windows die Verbindung zurueck (os error 10054).
            let _ = s.shutdown(std::net::Shutdown::Write);
            let mut sink = [0u8; 512];
            while matches!(std::io::Read::read(&mut reader, &mut sink), Ok(n) if n > 0) {}
        }
    });
    base
}

/// Wegwerf-Schluessel (PKCS#8) und sein oeffentlicher Teil als hex.
pub fn test_keypair() -> (Vec<u8>, String) {
    use ring::signature::KeyPair;
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng)
        .unwrap()
        .as_ref()
        .to_vec();
    let public = hex::encode(
        ring::signature::Ed25519KeyPair::from_pkcs8(&pkcs8)
            .unwrap()
            .public_key()
            .as_ref(),
    );
    (pkcs8, public)
}

/// Release 0.1.3 auf zwei Fake-Servern: Liste unter `/api/v1/repos/team/Syncject/releases`,
/// ZIP und signierte update.json (Wegwerf-Schluessel). Gibt Release-Adresse und oeffentlichen
/// Schluessel zurueck.
pub fn fake_release(zip: Vec<u8>, auth: Option<String>) -> (String, String) {
    fake_release_version(zip, auth, "0.1.3")
}

/// Wie `fake_release`, mit eigener Version (Tests der App nehmen eine Version weit ueber der
/// eigenen, damit sie nicht mit jedem Release brechen).
pub fn fake_release_version(zip: Vec<u8>, auth: Option<String>, version: &str) -> (String, String) {
    use crate::update::{sha256_hex, sign, Manifest};
    let (key, public) = test_keypair();
    let mut files = std::collections::BTreeMap::new();
    files.insert(crate::edition::zip_name(version), sha256_hex(&zip));
    files.insert(format!("Syncject-{version}-system.msi"), sha256_hex(b"msi"));
    let mut m = Manifest {
        version: version.into(),
        files,
        sig: String::new(),
    };
    sign(&mut m, &key).unwrap();
    let route = |path: &str, ctype: &'static str, body: Vec<u8>| Route {
        path: path.into(),
        status: 200,
        content_type: ctype,
        body,
    };
    // Erst der Server fuer die Dateien, dann die Liste, die auf dessen Adresse verweist.
    let files_base = fake_http(
        vec![
            route("/f/zip", "application/zip", zip),
            route(
                "/f/update.json",
                "application/json",
                serde_json::to_vec(&m).unwrap(),
            ),
        ],
        auth.clone(),
    );
    let list = serde_json::json!([{
        "tag_name": format!("v{version}"), "prerelease": false, "draft": false,
        "body": "Neu", "published_at": "2026-11-21T08:00:00Z",
        "assets": [
            {"name": crate::edition::zip_name(version), "browser_download_url": format!("{files_base}/f/zip")},
            {"name": "update.json", "browser_download_url": format!("{files_base}/f/update.json")}
        ]
    }]);
    let api = fake_http(
        vec![route(
            "/api/v1/repos/team/Syncject/releases?limit=20",
            "application/json",
            serde_json::to_vec(&list).unwrap(),
        )],
        auth,
    );
    (format!("{api}/team/Syncject/releases"), public)
}

/// Zip eines Release: die exe ("neue exe ..."), in der hausinternen Fassung dazu rclone ("r").
pub fn update_zip() -> Vec<u8> {
    let mut files: Vec<(&str, &[u8])> = vec![(crate::edition::EXE_IN_ZIP, b"neue exe 0.1.3")];
    files.extend(crate::edition::RCLONE_IN_ZIP.map(|n| (n, b"r" as &[u8])));
    stored_zip(&files)
}

/// Setzt die Erstellzeit eines Ordners eine Stunde zurueck (alter Lauf-Ordner fuer `recover_work`).
pub fn age_dir(path: &Path) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    // FILE_FLAG_BACKUP_SEMANTICS: noetig, um einen Ordner zu oeffnen.
    let dir = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(0x0200_0000)
        .open(path)
        .expect("Ordner oeffnen");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    dir.set_times(std::fs::FileTimes::new().set_created(old))
        .expect("Erstellzeit setzen");
}

/// Das echte rclone für die ausdrücklichen Tests: `SYNCJECT_TEST_RCLONE`, sonst `bin\rclone.exe` im Projekt.
pub fn real_rclone() -> std::path::PathBuf {
    std::env::var_os("SYNCJECT_TEST_RCLONE").map_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../bin/rclone.exe").into(), Into::into)
}
