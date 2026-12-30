//! Kleiner Client fuer die rc-Schnittstelle von `rclone rcd` (HTTP auf 127.0.0.1).
//! Nur Standardbibliothek: POST mit JSON, Basic-Auth, `Connection: close`.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;

use crate::error::{CoreError, Result};

/// So lange wartet ein Aufruf hoechstens (Verbindung, Senden, Antwort).
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// Zugang zu einem laufenden `rclone rcd`.
#[derive(Clone)]
pub struct Rc {
    addr: SocketAddr,
    auth: String,
}

impl std::fmt::Debug for Rc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rc({})", self.addr)
    }
}

fn down(e: impl std::fmt::Display) -> CoreError {
    CoreError::new("explorer.rc_down").arg("detail", e)
}

fn failed(detail: impl std::fmt::Display) -> CoreError {
    let detail = detail.to_string();
    // Von einem anderen Programm exklusiv geoeffnet (SMB: share access flags, lokal:
    // sharing violation): eigene, verstaendliche Meldung.
    let lower = detail.to_lowercase();
    let locked = lower.contains("share access flags are incompatible")
        || lower.contains("being used by another process")
        || lower.contains("sharing_violation")
        || lower.contains("sharing violation");
    let key = if locked { "explorer.file_locked" } else { "explorer.rc_failed" };
    CoreError::new(key).arg("detail", detail)
}

/// Body einer Antwort mit `Transfer-Encoding: chunked`.
fn dechunk(mut raw: &[u8]) -> Result<Vec<u8>> {
    let bad = || failed("chunked");
    let mut out = Vec::new();
    loop {
        let end = raw.windows(2).position(|w| w == b"\r\n").ok_or_else(bad)?;
        let size_text = std::str::from_utf8(&raw[..end]).map_err(|_| bad())?;
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| bad())?;
        raw = &raw[end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if raw.len() < size + 2 {
            return Err(bad());
        }
        out.extend_from_slice(&raw[..size]);
        raw = &raw[size + 2..];
    }
}

impl Rc {
    pub fn new(addr: SocketAddr, user: &str, pass: &str) -> Rc {
        Rc {
            addr,
            auth: format!("Basic {}", STANDARD.encode(format!("{user}:{pass}"))),
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Ruft `method` (etwa `operations/list`) mit `params` auf und liefert die JSON-Antwort.
    pub fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.call_with(method, params, Some(TIMEOUT))
    }

    /// Wie `call`, aber ohne Zeitlimit fuer die Antwort: rclone antwortet erst, wenn die
    /// Operation fertig ist (grosse Ordner loeschen, Datei laden oder hochladen).
    pub fn call_long(&self, method: &str, params: Value) -> Result<Value> {
        self.call_with(method, params, None)
    }

    fn call_with(&self, method: &str, params: Value, read_timeout: Option<Duration>) -> Result<Value> {
        let body = params.to_string();
        let mut s = TcpStream::connect_timeout(&self.addr, TIMEOUT).map_err(down)?;
        s.set_read_timeout(read_timeout).map_err(down)?;
        s.set_write_timeout(Some(TIMEOUT)).map_err(down)?;
        let head = format!(
            "POST /{method} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.addr,
            self.auth,
            body.len()
        );
        s.write_all(head.as_bytes()).map_err(down)?;
        s.write_all(body.as_bytes()).map_err(down)?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(down)?;
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| failed("keine HTTP-Antwort"))?;
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let mut payload = raw[split + 4..].to_vec();
        let status: u16 = head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| failed("keine HTTP-Antwort"))?;
        let chunked = head.lines().any(|l| {
            let l = l.to_ascii_lowercase();
            l.starts_with("transfer-encoding:") && l.contains("chunked")
        });
        if chunked {
            payload = dechunk(&payload)?;
        }
        if status == 401 || status == 403 {
            return Err(CoreError::new("explorer.rc_auth"));
        }
        let json: Option<Value> = serde_json::from_slice(&payload).ok();
        if status != 200 {
            let detail = json
                .as_ref()
                .and_then(|v| v.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(failed(detail));
        }
        json.ok_or_else(|| failed("keine JSON-Antwort"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{fake_http, Route};
    use serde_json::json;

    fn rc_at(base: &str, user: &str, pass: &str) -> Rc {
        let addr = base.trim_start_matches("http://").parse().unwrap();
        Rc::new(addr, user, pass)
    }

    fn basic(user: &str, pass: &str) -> String {
        use base64::Engine;
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
        )
    }

    #[test]
    fn call_returns_json_on_200() {
        let base = fake_http(
            vec![Route {
                path: "/operations/list".into(),
                status: 200,
                content_type: "application/json",
                body: br#"{"list":[{"Name":"a.txt","IsDir":false}]}"#.to_vec(),
            }],
            Some(basic("u", "p")),
        );
        let v = rc_at(&base, "u", "p").call("operations/list", json!({"fs": "R1:"})).unwrap();
        assert_eq!(v["list"][0]["Name"], "a.txt");
    }

    #[test]
    fn call_maps_rclone_error_json() {
        let base = fake_http(
            vec![Route {
                path: "/operations/list".into(),
                status: 500,
                content_type: "application/json",
                body: br#"{"error":"directory not found","input":{},"path":"operations/list","status":500}"#.to_vec(),
            }],
            None,
        );
        let e = rc_at(&base, "u", "p").call("operations/list", json!({})).unwrap_err();
        assert_eq!(e.key, "explorer.rc_failed");
        assert!(e.args["detail"].contains("directory not found"), "{e:?}");
    }

    #[test]
    fn call_maps_locked_file_to_own_key() {
        for msg in [
            "stat DumpStack.log.tmp: response error: A file cannot be opened because the share access flags are incompatible.",
            "open C:\\pagefile.sys: The process cannot access the file because it is being used by another process.",
            "STATUS_SHARING_VIOLATION",
        ] {
            let body = serde_json::json!({"error": msg, "status": 500}).to_string().into_bytes();
            let base = fake_http(
                vec![Route { path: "/operations/stat".into(), status: 500, content_type: "application/json", body }],
                None,
            );
            let e = rc_at(&base, "u", "p").call("operations/stat", json!({})).unwrap_err();
            assert_eq!(e.key, "explorer.file_locked", "{msg}");
            assert_eq!(e.args["detail"], msg);
        }
    }

    #[test]
    fn call_maps_401_to_auth() {
        let base = fake_http(vec![], Some(basic("u", "richtig")));
        let e = rc_at(&base, "u", "falsch").call("rc/noop", json!({})).unwrap_err();
        assert_eq!(e.key, "explorer.rc_auth");
    }

    #[test]
    fn call_maps_refused_to_down() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let rc = Rc::new(format!("127.0.0.1:{port}").parse().unwrap(), "u", "p");
        assert_eq!(rc.call("rc/noop", json!({})).unwrap_err().key, "explorer.rc_down");
    }

    #[test]
    fn dechunk_joins_chunks() {
        assert_eq!(dechunk(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n").unwrap(), b"Wikipedia");
    }

    #[test]
    fn debug_hides_password() {
        let rc = Rc::new("127.0.0.1:1".parse().unwrap(), "u", "Geheim-42");
        assert!(!format!("{rc:?}").contains("Geheim-42"));
    }
}
