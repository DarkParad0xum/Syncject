//! Updater: Releases auf Gitea oder GitHub, eine signierte `update.json` mit den SHA-256 der Pakete, Tausch der exe
//! ueber `.new`/`.old`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use base64::{engine::general_purpose::STANDARD, Engine};

use crate::error::{CoreError, Result};
use crate::install::Kind;

pub use crate::edition::{UPDATE_KEY as PUBLIC_KEY_HEX, UPDATE_URL as DEFAULT_URL};
use crate::edition::{packages, zip_name, EXE_IN_ZIP, RCLONE_IN_ZIP, UPDATE_EDITABLE};

/// Namen neben der laufenden exe
pub const EXE: &str = "syncject.exe";
pub const RCLONE: &str = "rclone.exe";

/// Zugang zu Gitea: Benutzer und Passwort, oder nur ein Token (Benutzer leer).
#[derive(Clone, Default, PartialEq)]
pub struct Creds {
    pub user: String,
    pub pass: String,
}

impl std::fmt::Debug for Creds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Creds({}, ***)", self.user)
    }
}

impl Creds {
    pub fn header(&self) -> Option<String> {
        match (self.user.trim(), self.pass.as_str()) {
            (_, "") => None,
            ("", token) => Some(format!("token {}", token.trim())),
            (user, pass) => Some(format!(
                "Basic {}",
                STANDARD.encode(format!("{user}:{pass}"))
            )),
        }
    }
}

pub fn with_builtin(c: Creds, builtin: Option<&str>) -> Creds {
    match builtin.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) if c.user.trim().is_empty() && c.pass.is_empty() => Creds {
            user: String::new(),
            pass: t.to_string(),
        },
        _ => c,
    }
}

/// Token fuer diese Adresse: der zur Laufzeit gesetzte (zum Testen), sonst der eingebaute, der aber nur an die eingebaute
/// Adresse geht und nie an eine selbst eingetragene.
pub fn token_for(url: &str, runtime: Option<String>, builtin: Option<&str>) -> Option<String> {
    let page = |u: &str| u.trim().trim_end_matches('/').to_string();
    runtime.or_else(|| builtin.filter(|_| page(url) == page(DEFAULT_URL)).map(str::to_string))
}

/// API zur Release-Seite, bei GitHub liegt sie auf einem eigenen Host.
pub fn api_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let mut parts = rest.trim_end_matches('/').split('/');
    let host = parts.next().filter(|h| !h.is_empty())?;
    let owner = parts.next().filter(|o| !o.is_empty())?;
    let repo = parts.next().filter(|r| !r.is_empty())?;
    if host.eq_ignore_ascii_case("github.com") {
        return Some(format!("https://api.github.com/repos/{owner}/{repo}"));
    }
    Some(format!("{scheme}://{host}/api/v1/repos/{owner}/{repo}"))
}

pub fn version(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse::<u32>().ok());
    match (it.next()?, it.next()?, it.next()?, it.next()) {
        (Some(a), Some(b), Some(c), None) => Some((a, b, c)),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

pub fn pick<'a>(list: &'a [Release], own: &str, beta: bool) -> Option<&'a Release> {
    let own = version(own)?;
    list.iter()
        .filter(|r| !r.draft && (beta || !r.prerelease))
        .filter_map(|r| version(&r.tag_name).filter(|v| *v > own).map(|v| (v, r)))
        .max_by_key(|(v, _)| *v)
        .map(|(_, r)| r)
}

/// Signierter Text. Eigene Kennung, damit eine update.json eines anderen Programms hier nie passt.
fn message(m: &Manifest) -> String {
    let mut s = format!("syncject-update\n{}\n", m.version);
    for (name, sha) in &m.files {
        s.push_str(&format!("{name} {sha}\n"));
    }
    s
}

fn not_signed() -> CoreError {
    CoreError::new("update.not_signed")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub files: BTreeMap<String, String>,
    pub sig: String,
}

pub fn sign(m: &mut Manifest, pkcs8: &[u8]) -> Result<()> {
    let key = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8)
        .map_err(|e| CoreError::new("update.bad_key").arg("detail", e))?;
    m.sig = hex::encode(key.sign(message(m).as_bytes()).as_ref());
    Ok(())
}

pub fn verify(m: &Manifest, public_hex: &str) -> Result<()> {
    let public = hex::decode(public_hex)
        .ok()
        .filter(|k| k.len() == 32)
        .ok_or_else(not_signed)?;
    let sig = hex::decode(&m.sig).map_err(|_| not_signed())?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
        .verify(message(m).as_bytes(), &sig)
        .map_err(|_| not_signed())
}

pub fn check_file(m: &Manifest, name: &str, data: &[u8]) -> Result<()> {
    match m.files.get(name) {
        Some(want) if want.eq_ignore_ascii_case(&sha256_hex(data)) => Ok(()),
        Some(_) => Err(CoreError::new("update.checksum").arg("name", name)),
        None => Err(CoreError::new("update.missing_file").arg("name", name)),
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(ring::digest::digest(&ring::digest::SHA256, data))
}

pub fn unzip_one(zip: &[u8], name: &str) -> Result<Vec<u8>> {
    use std::io::Read;
    let bad = || CoreError::new("update.bad_zip");
    let u16_at = |o: usize| {
        zip.get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let u32_at = |o: usize| {
        zip.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    // Ende-Satz von hinten suchen (dahinter hoechstens ein Kommentar)
    let eocd = (0..zip.len().saturating_sub(21))
        .rev()
        .take(65_557)
        .find(|&i| u32_at(i) == Some(0x0605_4b50))
        .ok_or_else(bad)?;
    let count = u16_at(eocd + 10).ok_or_else(bad)?;
    let mut p = u32_at(eocd + 16).ok_or_else(bad)?;
    for _ in 0..count {
        if u32_at(p) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let method = u16_at(p + 10).ok_or_else(bad)?;
        let packed = u32_at(p + 20).ok_or_else(bad)?;
        let size = u32_at(p + 24).ok_or_else(bad)?;
        let nlen = u16_at(p + 28).ok_or_else(bad)?;
        let xlen = u16_at(p + 30).ok_or_else(bad)?;
        let clen = u16_at(p + 32).ok_or_else(bad)?;
        let local = u32_at(p + 42).ok_or_else(bad)?;
        let entry = zip.get(p + 46..p + 46 + nlen).ok_or_else(bad)?;
        p += 46 + nlen + xlen + clen;
        if entry != name.as_bytes() {
            continue;
        }
        if u32_at(local) != Some(0x0403_4b50) {
            return Err(bad());
        }
        let start = local
            + 30
            + u16_at(local + 26).ok_or_else(bad)?
            + u16_at(local + 28).ok_or_else(bad)?;
        let data = zip.get(start..start + packed).ok_or_else(bad)?;
        let out = match method {
            0 => data.to_vec(),
            8 => {
                let mut v = Vec::with_capacity(size);
                flate2::read::DeflateDecoder::new(data)
                    .read_to_end(&mut v)
                    .map_err(|_| bad())?;
                v
            }
            _ => return Err(bad()),
        };
        return if out.len() == size {
            Ok(out)
        } else {
            Err(bad())
        };
    }
    Err(CoreError::new("update.not_in_zip").arg("name", name))
}

pub fn swap_file(target: &Path, new: &[u8]) -> Result<PathBuf> {
    let side = |suffix: &str| {
        let mut n = target.as_os_str().to_owned();
        n.push(suffix);
        PathBuf::from(n)
    };
    let fail = |e: std::io::Error| {
        CoreError::new("update.swap_failed")
            .arg("path", target.display())
            .arg("detail", e)
    };
    let fresh = side(".new");
    std::fs::write(&fresh, new).map_err(fail)?;
    let mut old = side(".old");
    let mut n = 1;
    while old.exists() && std::fs::remove_file(&old).is_err() {
        old = side(&format!(".old{n}"));
        n += 1;
    }
    // Eine laufende exe laesst sich unter Windows umbenennen, nicht ueberschreiben.
    if let Err(e) = std::fs::rename(target, &old) {
        let _ = std::fs::remove_file(&fresh);
        return Err(fail(e));
    }
    if let Err(e) = std::fs::rename(&fresh, target) {
        let _ = std::fs::rename(&old, target);
        let _ = std::fs::remove_file(&fresh);
        return Err(fail(e));
    }
    Ok(old)
}

/// Macht einen gelungenen `swap_file` rueckgaengig: die neue Datei weicht, die alte kommt
/// zurueck. Die neue Datei laeuft noch nicht, laesst sich also loeschen.
fn undo_swap(target: &Path, old: &Path) {
    if std::fs::remove_file(target).is_ok() {
        let _ = std::fs::rename(old, target);
    }
}

pub fn clean_old(dir: &Path, names: &[&str]) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let f = e.file_name().to_string_lossy().into_owned();
        let leftover = names.iter().any(|name| {
            f.strip_prefix(name)
                .is_some_and(|rest| rest == ".new" || rest.starts_with(".old"))
        });
        if leftover {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn auto_on(on: Option<bool>, kind: Kind) -> bool {
    on.unwrap_or(kind != Kind::SystemMsi)
}

pub fn auto_due(on: bool, days: u32, last: i64, now: i64) -> bool {
    on && (now - last >= i64::from(days.max(1)) * 86_400 || last > now)
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Neuer Schluessel (PKCS#8) nach `path`, oeffentlicher Teil als Hex nach `<path>.pub`.
/// Ueberschreibt nie: installierte Versionen nehmen nur Updates vom alten Schluessel an.
fn keygen(path: &Path) -> std::io::Result<()> {
    use ring::signature::KeyPair;
    let bad = |_| std::io::Error::other("Schluessel");
    let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
        .map_err(bad)?;
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(doc.as_ref())
        .map_err(|_| bad(ring::error::Unspecified))?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    std::io::Write::write_all(&mut f, doc.as_ref())?;
    std::fs::write(
        path.with_extension("key.pub"),
        hex::encode(pair.public_key().as_ref()),
    )
}

/// `--update-keygen <schluessel>` und `--update-sign <ordner> <schluessel> <version>`.
pub fn release_tool(args: &[String]) -> Option<i32> {
    if let [a, path] = args {
        if a == "--update-keygen" {
            return Some(i32::from(keygen(Path::new(path)).is_err()));
        }
    }
    let [a, dir, key, version] = args else {
        return None;
    };
    if a != "--update-sign" {
        return None;
    }
    Some(match sign_folder(Path::new(dir), Path::new(key), version) {
        Ok(()) => 0,
        Err(e) => {
            // Fenster-exe ohne Konsole: der Fehler landet in einer Datei im Ordner
            let _ = std::fs::write(Path::new(dir).join("update-error.txt"), e.to_string());
            1
        }
    })
}

/// update.json ueber alle Zips und MSIs im Ordner. Zip und MSIs dieser Version muessen
/// dabei sein, sonst haengt das Update einer Installationsart fest.
fn sign_folder(dir: &Path, key: &Path, version: &str) -> Result<()> {
    let io = |p: &Path, e: std::io::Error| {
        CoreError::new("update.release_io")
            .arg("path", p.display())
            .arg("detail", e)
    };
    let pkcs8 = std::fs::read(key).map_err(|e| io(key, e))?;
    let v = version.trim_start_matches('v').to_string();
    let mut files = BTreeMap::new();
    for e in std::fs::read_dir(dir).map_err(|e| io(dir, e))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_file() && (name.ends_with(".zip") || name.ends_with(".msi")) {
            let data = std::fs::read(e.path()).map_err(|x| io(&e.path(), x))?;
            if name.ends_with(".zip") {
                unzip_one(&data, EXE_IN_ZIP)?;
            }
            files.insert(name, sha256_hex(&data));
        }
    }
    for want in std::iter::once(zip_name(&v)).chain(packages(&v)) {
        if !files.contains_key(&want) {
            return Err(CoreError::new("update.release_missing").arg("name", want));
        }
    }
    let mut m = Manifest {
        version: v,
        files,
        sig: String::new(),
    };
    sign(&mut m, &pkcs8)?;
    // Falscher Schluessel: kein Release, das keine Installation annehmen wuerde
    // (Tests nehmen Wegwerf-Schluessel)
    if !cfg!(test) {
        verify(&m, PUBLIC_KEY_HEX)
            .map_err(|_| CoreError::new("update.wrong_key").arg("path", key.display()))?;
    }
    let out = dir.join("update.json");
    let json = serde_json::to_string_pretty(&m)
        .map_err(|e| CoreError::new("update.release_io").arg("detail", e))?;
    std::fs::write(&out, json).map_err(|e| io(&out, e))
}

/// Gefundenes Update samt geprüfter update.json
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub release: Release,
    pub manifest: Manifest,
}

fn get(url: &str, creds: &Creds, timeout_s: u32) -> Result<Vec<u8>> {
    download(url, creds, timeout_s, &|_, _| true)
}

/// Fehlertext von Windows. Die eigenen Meldungen von WinHTTP (12000 bis 12999) kennt nur dessen DLL.
fn winhttp_error(e: &windows::core::Error) -> String {
    use windows::core::{w, PWSTR};
    use windows::Win32::System::Diagnostics::Debug::{
        FormatMessageW, FORMAT_MESSAGE_FROM_HMODULE, FORMAT_MESSAGE_IGNORE_INSERTS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let code = e.code().0 as u32 & 0xFFFF;
    if !(12000..13000).contains(&code) {
        return e.message();
    }
    let mut buf = [0u16; 512];
    let n = unsafe {
        let dll = GetModuleHandleW(w!("winhttp.dll")).unwrap_or_default();
        FormatMessageW(
            FORMAT_MESSAGE_FROM_HMODULE | FORMAT_MESSAGE_IGNORE_INSERTS,
            Some(dll.0 as *const _),
            code,
            0,
            PWSTR(buf.as_mut_ptr()),
            buf.len() as u32,
            None,
        )
    };
    let text = String::from_utf16_lossy(&buf[..n as usize]);
    if text.trim().is_empty() {
        format!("WinHTTP {code}")
    } else {
        text.trim().to_string()
    }
}

/// Holt eine Adresse. `progress` bekommt geladene und erwartete Bytes (0: unbekannt), `false` bricht ab. `timeout_s` gilt
/// je Schritt, nicht fuer den ganzen Download.
pub fn download(
    url: &str,
    creds: &Creds,
    timeout_s: u32,
    progress: &dyn Fn(u64, u64) -> bool,
) -> Result<Vec<u8>> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;
    struct H(*mut core::ffi::c_void);
    impl Drop for H {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    let unreachable = |e: windows::core::Error| {
        CoreError::new("update.unreachable")
            .arg("url", url)
            .arg("detail", winhttp_error(&e))
    };
    let (secure, host, port, path) =
        split_url(url).ok_or_else(|| CoreError::new("update.bad_url").arg("url", url))?;
    unsafe {
        let s = H(WinHttpOpen(
            w!("Syncject-Update"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if s.0.is_null() {
            return Err(unreachable(windows::core::Error::from_win32()));
        }
        let ms = (timeout_s * 1000) as i32;
        let _ = WinHttpSetTimeouts(s.0, ms, ms, ms, ms);
        let c = H(WinHttpConnect(s.0, &HSTRING::from(host.as_str()), port, 0));
        if c.0.is_null() {
            return Err(unreachable(windows::core::Error::from_win32()));
        }
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let r = H(WinHttpOpenRequest(
            c.0,
            w!("GET"),
            &HSTRING::from(path.as_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if r.0.is_null() {
            return Err(unreachable(windows::core::Error::from_win32()));
        }
        let hdr: Vec<u16> = creds
            .header()
            .map(|h| format!("Authorization: {h}\r\n"))
            .unwrap_or_default()
            .encode_utf16()
            .collect();
        WinHttpSendRequest(
            r.0,
            (!hdr.is_empty()).then_some(hdr.as_slice()),
            None,
            0,
            0,
            0,
        )
        .map_err(unreachable)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(unreachable)?;
        let mut status = 0u32;
        let mut len = 4u32;
        WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(unreachable)?;
        let mut ctype = [0u16; 256];
        let mut clen = (ctype.len() * 2) as u32;
        let html = WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_CONTENT_TYPE,
            PCWSTR::null(),
            Some(ctype.as_mut_ptr() as *mut _),
            &mut clen,
            std::ptr::null_mut(),
        )
        .is_ok()
            && String::from_utf16_lossy(&ctype[..(clen as usize / 2).min(ctype.len())])
                .starts_with("text/html");
        let header = |name: PCWSTR| {
            let mut buf = [0u16; 64];
            let mut len = (buf.len() * 2) as u32;
            WinHttpQueryHeaders(
                r.0,
                WINHTTP_QUERY_CUSTOM,
                name,
                Some(buf.as_mut_ptr() as *mut _),
                &mut len,
                std::ptr::null_mut(),
            )
            .ok()
            .map(|()| String::from_utf16_lossy(&buf[..len as usize / 2]))
        };
        // GitHub erlaubt ohne Anmeldung nur eine begrenzte Zahl Abfragen je Stunde und Adresse
        if (status == 403 || status == 429) && header(w!("x-ratelimit-remaining")).as_deref() == Some("0") {
            return Err(CoreError::new("update.rate_limit"));
        }
        // Gitea mit Anmeldepflicht schickt ohne Zugang die Login-Seite, auch mit 200.
        if (UPDATE_EDITABLE && (status == 401 || status == 403)) || (status == 200 && html) {
            return Err(CoreError::new("update.denied").arg("url", url));
        }
        if !(200..300).contains(&status) {
            return Err(CoreError::new("update.server")
                .arg("status", status)
                .arg("url", url));
        }
        let total = header(w!("content-length")).and_then(|l| l.trim().parse().ok()).unwrap_or(0);
        let mut out = Vec::new();
        loop {
            if !progress(out.len() as u64, total) {
                return Err(CoreError::new("download.cancelled"));
            }
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(r.0, &mut avail).map_err(unreachable)?;
            if avail == 0 {
                break;
            }
            let start = out.len();
            out.resize(start + avail as usize, 0);
            let mut got = 0u32;
            WinHttpReadData(r.0, out[start..].as_mut_ptr() as *mut _, avail, &mut got)
                .map_err(unreachable)?;
            out.truncate(start + got as usize);
        }
        // Abgerissen: WinHTTP meldet das nicht als Fehler
        if total > 0 && (out.len() as u64) < total {
            return Err(CoreError::new("download.incomplete"));
        }
        Ok(out)
    }
}

/// `http(s)://host[:port]/pfad` zerlegt: sicher, Host, Port, Pfad samt Abfrage.
fn split_url(url: &str) -> Option<(bool, String, u16, String)> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        (false, url.strip_prefix("http://")?)
    };
    let (hostport, path) = rest
        .find('/')
        .map(|i| (&rest[..i], &rest[i..]))
        .unwrap_or((rest, "/"));
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (hostport, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then(|| (secure, host.to_string(), port, path.to_string()))
}

pub fn check(
    url: &str,
    creds: &Creds,
    beta: bool,
    own: &str,
    public_hex: &str,
) -> Result<Option<Found>> {
    let api = api_of(url).ok_or_else(|| CoreError::new("update.bad_url").arg("url", url))?;
    let raw = get(&format!("{api}/releases?limit=20"), creds, 30)?;
    let list: Vec<Release> = serde_json::from_slice(&raw)
        .map_err(|e| CoreError::new("update.bad_answer").arg("detail", e))?;
    let Some(rel) = pick(&list, own, beta) else {
        return Ok(None);
    };
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name == "update.json")
        .ok_or_else(|| CoreError::new("update.no_manifest").arg("version", &rel.tag_name))?;
    let manifest: Manifest = serde_json::from_slice(&get(&asset.browser_download_url, creds, 30)?)
        .map_err(|e| CoreError::new("update.bad_answer").arg("detail", e))?;
    verify(&manifest, public_hex)?;
    if version(&manifest.version) != version(&rel.tag_name) {
        return Err(not_signed());
    }
    Ok(Some(Found {
        release: rel.clone(),
        manifest,
    }))
}

/// Laedt das Zip, prueft es und tauscht die exe (und rclone, wenn es dabei ist), danach muss Syncject neu starten. Bei der
/// System-MSI nie, dort kommen Updates ueber die Softwareverteilung.
pub fn install(found: &Found, creds: &Creds, kind: Kind, program_dir: &Path) -> Result<()> {
    if kind == Kind::SystemMsi {
        return Err(CoreError::new("update.managed"));
    }
    let name = zip_name(&found.manifest.version);
    let asset = found
        .release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| CoreError::new("update.missing_file").arg("name", &name))?;
    let data = get(&asset.browser_download_url, creds, 600)?;
    check_file(&found.manifest, &name, &data)?;
    let exe = unzip_one(&data, EXE_IN_ZIP)?;
    let rclone = RCLONE_IN_ZIP.map(|n| unzip_one(&data, n)).transpose()?;
    // Erst die exe, dann rclone; scheitert rclone, kommt die alte exe zurueck. So bleibt nie
    // eine neue App mit altem rclone oder umgekehrt stehen.
    let exe_path = program_dir.join(EXE);
    let old_exe = swap_file(&exe_path, &exe)?;
    let Some(rclone) = rclone else { return Ok(()) };
    let rclone_path = program_dir.join(RCLONE);
    let same = std::fs::read(&rclone_path).is_ok_and(|old| sha256_hex(&old) == sha256_hex(&rclone));
    if !same {
        if let Err(e) = swap_file(&rclone_path, &rclone) {
            undo_swap(&exe_path, &old_exe);
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_dir;

    use crate::testutil::update_zip as fixture_zip;

    fn keypair() -> Vec<u8> {
        let rng = ring::rand::SystemRandom::new();
        ring::signature::Ed25519KeyPair::generate_pkcs8(&rng)
            .unwrap()
            .as_ref()
            .to_vec()
    }

    fn public_hex(pkcs8: &[u8]) -> String {
        use ring::signature::KeyPair;
        hex::encode(
            ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8)
                .unwrap()
                .public_key()
                .as_ref(),
        )
    }

    fn rel(tag: &str, pre: bool, draft: bool) -> Release {
        Release {
            tag_name: tag.into(),
            prerelease: pre,
            draft,
            body: String::new(),
            published_at: String::new(),
            assets: vec![],
        }
    }

    #[test]
    fn creds_header_token_basic_none() {
        assert_eq!(Creds::default().header(), None);
        assert_eq!(
            Creds {
                user: "".into(),
                pass: " abc ".into()
            }
            .header()
            .as_deref(),
            Some("token abc")
        );
        assert_eq!(
            Creds {
                user: "anna".into(),
                pass: "pw".into()
            }
            .header()
            .as_deref(),
            Some("Basic YW5uYTpwdw==")
        );
    }

    #[test]
    fn builtin_token_only_without_own_creds() {
        assert_eq!(with_builtin(Creds::default(), Some("t1")).pass, "t1");
        let own = Creds {
            user: "anna".into(),
            pass: "pw".into(),
        };
        assert_eq!(with_builtin(own.clone(), Some("t1")), own);
        assert_eq!(with_builtin(Creds::default(), Some("  ")), Creds::default());
        assert_eq!(with_builtin(Creds::default(), None), Creds::default());
    }

    #[test]
    fn api_from_release_page() {
        let want = Some("https://git.example.org/api/v1/repos/team/Syncject".to_string());
        assert_eq!(
            api_of("https://git.example.org/team/Syncject/releases"),
            want
        );
        assert_eq!(
            api_of("https://git.example.org/team/Syncject/releases/"),
            want
        );
        assert_eq!(
            api_of("https://git.example.org/team/Syncject"),
            want
        );
        assert_eq!(
            api_of("http://127.0.0.1:8080/a/b/releases"),
            Some("http://127.0.0.1:8080/api/v1/repos/a/b".to_string())
        );
        assert_eq!(
            api_of("https://github.com/a/b/releases").as_deref(),
            Some("https://api.github.com/repos/a/b")
        );
        assert_eq!(api_of("https://host/nurEins"), None);
        assert_eq!(api_of("ftp://host/a/b"), None);
    }

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(version("v0.10.1"), Some((0, 10, 1)));
        assert!(version("v0.10.1") > version("0.9.9"));
        assert_eq!(version("0.1"), None);
        assert_eq!(version("0.1.2.3"), None);
        assert_eq!(version("x.1.2"), None);
    }

    #[test]
    fn pick_newest_fitting() {
        let list = vec![
            rel("v0.1.1", false, false),
            rel("0.1.3", true, false),
            rel("v0.1.4", false, true),
            rel("0.2.1", false, false),
            rel("v0.1.9", false, false),
        ];
        assert_eq!(pick(&list, "0.1.2", false).unwrap().tag_name, "0.2.1");
        assert_eq!(pick(&list, "0.1.2", true).unwrap().tag_name, "0.2.1");
        assert!(pick(&list, "0.2.1", false).is_none());
        let only_pre = vec![rel("0.1.3", true, false)];
        assert!(pick(&only_pre, "0.1.2", false).is_none());
        assert_eq!(pick(&only_pre, "0.1.2", true).unwrap().tag_name, "0.1.3");
    }

    #[test]
    fn signature_roundtrip_and_tamper() {
        let key = keypair();
        let pubk = public_hex(&key);
        let mut files = BTreeMap::new();
        files.insert("Syncject-0.1.3.zip".to_string(), "aa".to_string());
        let mut m = Manifest {
            version: "0.1.3".into(),
            files,
            sig: String::new(),
        };
        sign(&mut m, &key).unwrap();
        verify(&m, &pubk).unwrap();
        let mut bad = m.clone();
        bad.files.insert("Syncject-0.1.3.zip".into(), "bb".into());
        assert_eq!(verify(&bad, &pubk).unwrap_err().key, "update.not_signed");
        assert_eq!(
            verify(&m, PUBLIC_KEY_HEX).unwrap_err().key,
            "update.not_signed"
        );
        // mit anderer Kennung signiert (etwa die update.json eines anderen Programms): passt nie
        let foreign = ring::signature::Ed25519KeyPair::from_pkcs8(&key).unwrap();
        let text = "anderes-update\n0.1.3\nSyncject-0.1.3.zip aa\n";
        let other = Manifest {
            sig: hex::encode(foreign.sign(text.as_bytes()).as_ref()),
            ..m.clone()
        };
        assert_eq!(verify(&other, &pubk).unwrap_err().key, "update.not_signed");
    }

    #[test]
    fn check_file_matches_sha() {
        let mut files = BTreeMap::new();
        files.insert("a.zip".to_string(), sha256_hex(b"inhalt"));
        let m = Manifest {
            version: "0.1.3".into(),
            files,
            sig: String::new(),
        };
        check_file(&m, "a.zip", b"inhalt").unwrap();
        assert_eq!(
            check_file(&m, "a.zip", b"anders").unwrap_err().key,
            "update.checksum"
        );
        assert_eq!(
            check_file(&m, "b.zip", b"inhalt").unwrap_err().key,
            "update.missing_file"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// Eine selbst eingetragene Adresse bekommt den eingebauten Token nie zu sehen.
    #[test]
    fn the_builtin_token_stays_with_its_address() {
        assert_eq!(token_for("https://git.example.org/a/b/releases", None, Some("t1")), None);
        assert_eq!(token_for(DEFAULT_URL, None, Some("t1")).as_deref(), Some("t1"));
        assert_eq!(token_for(&format!("{DEFAULT_URL}/ "), None, Some("t1")).as_deref(), Some("t1"));
        assert_eq!(token_for("https://git.example.org/a/b", Some("t2".into()), Some("t1")).as_deref(), Some("t2"));
    }

    #[test]
    fn unzip_compress_archive_entries() {
        let zip = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/update-test.zip"
        ))
        .unwrap();
        let exe = unzip_one(&zip, EXE).unwrap();
        assert_eq!(exe.len(), 4500);
        assert!(exe.starts_with(b"neue exe "));
        assert_eq!(unzip_one(&zip, "rclone.exe").unwrap(), b"r");
        assert_eq!(
            unzip_one(&zip, "fehlt.exe").unwrap_err().key,
            "update.not_in_zip"
        );
        assert_eq!(
            unzip_one(b"kein zip", EXE).unwrap_err().key,
            "update.bad_zip"
        );
    }

    #[test]
    fn swap_file_replaces_and_keeps_old() {
        let dir = test_dir();
        let t = dir.path().join("syncject.exe");
        std::fs::write(&t, b"alt").unwrap();
        let old = swap_file(&t, b"neu").unwrap();
        assert_eq!(std::fs::read(&t).unwrap(), b"neu");
        assert_eq!(std::fs::read(&old).unwrap(), b"alt");
        assert!(!dir.path().join("syncject.exe.new").exists());
    }

    #[test]
    fn swap_file_restores_on_failure() {
        // Ziel gibt es nicht: Umbenennen der alten Datei scheitert, nichts bleibt liegen
        let dir = test_dir();
        let t = dir.path().join("syncject.exe");
        assert_eq!(swap_file(&t, b"neu").unwrap_err().key, "update.swap_failed");
        assert!(!dir.path().join("syncject.exe.new").exists());
        assert!(!t.exists());
        // Ziel gesperrt (offen ohne Freigabe): Fehler, Original unveraendert
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::write(&t, b"alt").unwrap();
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&t)
            .unwrap();
        assert_eq!(swap_file(&t, b"neu").unwrap_err().key, "update.swap_failed");
        drop(hold);
        assert_eq!(std::fs::read(&t).unwrap(), b"alt");
        assert!(!dir.path().join("syncject.exe.new").exists());
    }

    #[test]
    fn clean_old_removes_leftovers() {
        let dir = test_dir();
        let d = dir.path();
        for f in [
            "syncject.exe",
            "syncject.exe.old",
            "syncject.exe.old2",
            "syncject.exe.new",
            "rclone.exe.old",
            "anders.old",
            "syncject.json",
        ] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        clean_old(d, &["syncject.exe", "rclone.exe"]);
        let mut left: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, vec!["anders.old", "syncject.exe", "syncject.json"]);
    }

    #[test]
    fn auto_due_after_days_and_clock_skew() {
        let day = 86_400;
        assert!(!auto_due(true, 7, 0, 6 * day));
        assert!(auto_due(true, 7, 0, 7 * day));
        assert!(auto_due(true, 7, 10 * day, day));
        assert!(!auto_due(false, 7, 0, 100 * day));
        assert!(auto_due(true, 0, 0, day));
        assert!(auto_on(None, Kind::Portable));
        assert!(auto_on(None, Kind::UserMsi));
        assert!(!auto_on(None, Kind::SystemMsi));
        assert!(auto_on(Some(true), Kind::SystemMsi));
        assert!(unix_now() > 1_700_000_000);
    }

    #[test]
    fn release_tool_signs_complete_folder_and_requires_all_packages() {
        let dir = test_dir();
        let d = dir.path();
        let key = d.join("key.bin");
        std::fs::write(&key, keypair()).unwrap();
        std::fs::write(d.join(zip_name("0.1.3")), fixture_zip()).unwrap();
        let args: Vec<String> = [
            "--update-sign",
            d.to_str().unwrap(),
            key.to_str().unwrap(),
            "v0.1.3",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for want in packages("0.1.3") {
            assert_eq!(release_tool(&args), Some(1));
            assert!(std::fs::read_to_string(d.join("update-error.txt"))
                .unwrap()
                .contains(&want));
            std::fs::write(d.join(want), b"msi").unwrap();
        }
        assert_eq!(release_tool(&args), Some(0));
        let m: Manifest =
            serde_json::from_str(&std::fs::read_to_string(d.join("update.json")).unwrap()).unwrap();
        assert_eq!(m.version, "0.1.3");
        assert_eq!(m.files.len(), 1 + packages("0.1.3").len());
        verify(&m, &public_hex(&std::fs::read(&key).unwrap())).unwrap();
        assert_eq!(release_tool(&["--anders".to_string()]), None);
    }

    // ---- Netz (gegen testutil::fake_http) ----

    use crate::testutil::{fake_http, fake_release, Route};

    fn route(path: &str, status: u16, ctype: &'static str, body: Vec<u8>) -> Route {
        Route {
            path: path.into(),
            status,
            content_type: ctype,
            body,
        }
    }

    #[test]
    fn check_finds_signed_update_on_fake_server() {
        let (url, pubk) = fake_release(fixture_zip(), None);
        let found = check(&url, &Creds::default(), false, "0.1.2", &pubk)
            .unwrap()
            .unwrap();
        assert_eq!(found.manifest.version, "0.1.3");
        assert_eq!(found.release.body, "Neu");
        assert!(check(&url, &Creds::default(), false, "0.1.3", &pubk)
            .unwrap()
            .is_none());
        assert_eq!(
            check(&url, &Creds::default(), false, "0.1.2", PUBLIC_KEY_HEX)
                .unwrap_err()
                .key,
            "update.not_signed"
        );
    }

    #[test]
    fn login_page_with_200_is_denied() {
        let base = fake_http(
            vec![route(
                "/api/v1/repos/team/Syncject/releases?limit=20",
                200,
                "text/html; charset=utf-8",
                b"<html>login</html>".to_vec(),
            )],
            None,
        );
        let err = check(
            &format!("{base}/team/Syncject/releases"),
            &Creds::default(),
            false,
            "0.1.2",
            PUBLIC_KEY_HEX,
        )
        .unwrap_err();
        assert_eq!(err.key, "update.denied");
    }

    #[test]
    fn token_is_sent_as_header() {
        let (url, pubk) = fake_release(fixture_zip(), Some("token abc".into()));
        let none = check(&url, &Creds::default(), false, "0.1.2", &pubk).unwrap_err();
        assert_eq!(none.key, if UPDATE_EDITABLE { "update.denied" } else { "update.server" });
        let tok = Creds {
            user: String::new(),
            pass: "abc".into(),
        };
        assert!(check(&url, &tok, false, "0.1.2", &pubk).unwrap().is_some());
    }

    #[test]
    fn unreachable_server_is_reported() {
        let err = check(
            "http://127.0.0.1:1/a/b/releases",
            &Creds::default(),
            false,
            "0.1.2",
            PUBLIC_KEY_HEX,
        )
        .unwrap_err();
        assert_eq!(err.key, "update.unreachable");
    }

    #[test]
    fn install_zip_swaps_exe_and_rclone_only_if_changed() {
        let (url, pubk) = fake_release(fixture_zip(), None);
        let found = check(&url, &Creds::default(), false, "0.1.2", &pubk)
            .unwrap()
            .unwrap();
        let dir = test_dir();
        let prog = dir.path();
        std::fs::write(prog.join("syncject.exe"), b"alt").unwrap();
        // rclone gleich wie im Zip: bleibt unangetastet (kein .old daneben)
        std::fs::write(prog.join("rclone.exe"), b"r").unwrap();
        // System-MSI: nichts wird getauscht
        let managed = install(&found, &Creds::default(), Kind::SystemMsi, prog).unwrap_err();
        assert_eq!(managed.key, "update.managed");
        assert_eq!(std::fs::read(prog.join("syncject.exe")).unwrap(), b"alt");
        install(&found, &Creds::default(), Kind::Portable, prog).unwrap();
        assert!(std::fs::read(prog.join("syncject.exe"))
            .unwrap()
            .starts_with(b"neue exe"));
        assert!(!prog.join("rclone.exe.old").exists());
        // rclone anders: wird getauscht, wenn es zum Paket gehoert, sonst nie angefasst
        std::fs::write(prog.join("rclone.exe"), b"alt-rclone").unwrap();
        install(&found, &Creds::default(), Kind::UserMsi, prog).unwrap();
        let bundled = RCLONE_IN_ZIP.is_some();
        assert_eq!(std::fs::read(prog.join("rclone.exe")).unwrap(), if bundled { &b"r"[..] } else { b"alt-rclone" });
        assert_eq!(prog.join("rclone.exe.old").exists(), bundled);
    }

    #[test]
    fn install_rolls_back_exe_when_rclone_swap_fails() {
        use std::os::windows::fs::OpenOptionsExt;
        if RCLONE_IN_ZIP.is_none() {
            return;
        }
        let (url, pubk) = fake_release(fixture_zip(), None);
        let found = check(&url, &Creds::default(), false, "0.1.2", &pubk)
            .unwrap()
            .unwrap();
        let dir = test_dir();
        let prog = dir.path();
        std::fs::write(prog.join("syncject.exe"), b"alt").unwrap();
        std::fs::write(prog.join("rclone.exe"), b"altes rclone").unwrap();
        // rclone.exe gesperrt: sein Tausch scheitert, die exe muss zurueck auf "alt"
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(prog.join("rclone.exe"))
            .unwrap();
        let err = install(&found, &Creds::default(), Kind::Portable, dir.path()).unwrap_err();
        drop(hold);
        assert_eq!(err.key, "update.swap_failed");
        assert_eq!(std::fs::read(prog.join("syncject.exe")).unwrap(), b"alt");
        assert_eq!(
            std::fs::read(prog.join("rclone.exe")).unwrap(),
            b"altes rclone"
        );
    }

    #[test]
    fn install_leaves_rclone_alone_when_exe_swap_fails() {
        use std::os::windows::fs::OpenOptionsExt;
        let (url, pubk) = fake_release(fixture_zip(), None);
        let found = check(&url, &Creds::default(), false, "0.1.2", &pubk)
            .unwrap()
            .unwrap();
        let dir = test_dir();
        let prog = dir.path();
        std::fs::write(prog.join("syncject.exe"), b"alt").unwrap();
        std::fs::write(prog.join("rclone.exe"), b"altes rclone").unwrap();
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(prog.join("syncject.exe"))
            .unwrap();
        let err = install(&found, &Creds::default(), Kind::Portable, prog).unwrap_err();
        drop(hold);
        assert_eq!(err.key, "update.swap_failed");
        assert_eq!(std::fs::read(prog.join("syncject.exe")).unwrap(), b"alt");
        assert_eq!(
            std::fs::read(prog.join("rclone.exe")).unwrap(),
            b"altes rclone"
        );
    }

    #[test]
    fn install_rejects_wrong_checksum() {
        // Server liefert ein anderes Zip als die update.json beschreibt
        let (url, pubk) = fake_release(fixture_zip(), None);
        let mut found = check(&url, &Creds::default(), false, "0.1.2", &pubk)
            .unwrap()
            .unwrap();
        found
            .manifest
            .files
            .insert(zip_name("0.1.3"), sha256_hex(b"etwas anderes"));
        let dir = test_dir();
        std::fs::write(dir.path().join("syncject.exe"), b"alt").unwrap();
        let err = install(&found, &Creds::default(), Kind::Portable, dir.path())
        .unwrap_err();
        assert_eq!(err.key, "update.checksum");
        assert_eq!(
            std::fs::read(dir.path().join("syncject.exe")).unwrap(),
            b"alt"
        );
    }

    #[test]
    fn keygen_never_overwrites_and_signs() {
        let dir = crate::testutil::test_dir();
        let key = dir.path().join("update-signing.key");
        let arg = || ["--update-keygen".to_string(), key.display().to_string()];
        assert_eq!(release_tool(&arg()), Some(0));
        let pkcs8 = std::fs::read(&key).unwrap();
        assert_eq!(release_tool(&arg()), Some(1));
        assert_eq!(std::fs::read(&key).unwrap(), pkcs8);
        let public = std::fs::read_to_string(dir.path().join("update-signing.key.pub")).unwrap();
        let mut m = Manifest {
            version: "1.2.3".into(),
            files: BTreeMap::from([("a.zip".to_string(), "00".to_string())]),
            sig: String::new(),
        };
        sign(&mut m, &pkcs8).unwrap();
        verify(&m, &public).unwrap();
    }
}
