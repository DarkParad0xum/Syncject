//! Tresor-Schluessel fuer geplante Laeufe: per DPAPI an das Windows-Konto gebunden
//! (`CryptProtectData` ohne `CRYPTPROTECT_LOCAL_MACHINE`). Nur dieses Konto auf diesem
//! Rechner kann ihn oeffnen; auf einer Kopie des Ordners ist er wertlos.

use base64::{engine::general_purpose::STANDARD, Engine};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use zeroize::Zeroizing;

use crate::error::{CoreError, Result};
use crate::model::{Config, MachineKey};
use crate::vault::Vault;

const ENTROPY: &[u8] = b"syncject-schedule-v1";

/// Das Windows-Konto, unter dem dieser Prozess laeuft.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    /// `<COMPUTERNAME>\<SID>`: Schluessel in `ScheduleState.keys` und `Schedule.host`.
    pub id: String,
    /// `<COMPUTERNAME>\<Benutzer>` zur Anzeige.
    pub label: String,
    pub user: String,
    /// `<USERDOMAIN>\<Benutzer>`: Anmeldename fuer die Aufgabenplanung.
    pub logon: String,
}

fn account_err(detail: impl std::fmt::Display) -> CoreError {
    CoreError::new("schedule.account_failed").arg("detail", detail)
}

fn current_sid() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(account_err)?;
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        // u64-Puffer: TOKEN_USER braucht Zeiger-Ausrichtung.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let got = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        );
        let _ = CloseHandle(token);
        got.map_err(account_err)?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).map_err(account_err)?;
        let out = s.to_string().map_err(account_err);
        let _ = LocalFree(HLOCAL(s.0.cast()));
        out
    }
}

pub fn account() -> Result<Account> {
    let pc = std::env::var("COMPUTERNAME").map_err(account_err)?;
    let user = std::env::var("USERNAME").map_err(account_err)?;
    let sid = current_sid()?;
    let domain = std::env::var("USERDOMAIN").unwrap_or_else(|_| pc.clone());
    Ok(Account {
        logon: format!("{domain}\\{user}"),
        id: format!("{pc}\\{sid}"),
        label: format!("{pc}\\{user}"),
        user,
    })
}

fn unreadable() -> CoreError {
    CoreError::new("schedule.key_unreadable")
}

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    }
}

/// Kopiert den von DPAPI gelieferten Puffer und gibt ihn frei.
unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    let v = Zeroizing::new(std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec());
    // Kann der Klartext-Schluessel sein: vor dem Freigeben nullen.
    std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
    let _ = LocalFree(HLOCAL(out.pbData.cast()));
    v
}

/// Versiegelt den Tresor-Schluessel fuer dieses Konto (base64).
pub fn seal(key: &[u8; 32]) -> Result<String> {
    let input = blob(key);
    let entropy = blob(ENTROPY);
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
        .map_err(|e| CoreError::new("schedule.key_seal_failed").arg("detail", e))?;
        Ok(STANDARD.encode(take(out).as_slice()))
    }
}

pub fn open(b64: &str) -> Result<Zeroizing<[u8; 32]>> {
    let raw = STANDARD.decode(b64).map_err(|_| unreadable())?;
    let input = blob(&raw);
    let entropy = blob(ENTROPY);
    let mut out = CRYPT_INTEGER_BLOB::default();
    let plain = unsafe {
        CryptUnprotectData(
            &input,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
        .map_err(|_| unreadable())?;
        take(out)
    };
    let key: [u8; 32] = plain.as_slice().try_into().map_err(|_| unreadable())?;
    Ok(Zeroizing::new(key))
}

/// Legt den Schluessel dieses Kontos in `cfg` ab (ersetzt einen alten).
pub fn store(cfg: &mut Config, vault: &Vault) -> Result<()> {
    let id = account()?.id;
    let blob = seal(&vault.key_bytes())?;
    cfg.schedule.keys.insert(id, MachineKey { blob });
    Ok(())
}

/// Tresor fuer einen geplanten Lauf. Fehlt der Schluessel: `schedule.key_missing`; passt er
/// nicht mehr zum Tresor (Passwort geaendert, Tresor neu): `schedule.key_stale`.
pub fn vault_for(cfg: &Config) -> Result<Vault> {
    let missing = || CoreError::new("schedule.key_missing");
    let header = cfg.vault.as_ref().ok_or_else(missing)?;
    let id = account()?.id;
    let entry = cfg.schedule.keys.get(&id).ok_or_else(missing)?;
    let key = open(&entry.blob)?;
    Vault::from_key(header, &key).map_err(|e| {
        if e.key == "vault.wrong_password" {
            CoreError::new("schedule.key_stale")
        } else {
            e
        }
    })
}

/// Tresor ohne Master-Passwort oeffnen. Traegt der PC inzwischen einen anderen Namen, passt der
/// Eintrag unter dem alten noch; `true` heisst dann: mit `store` neu ablegen.
pub fn open_vault(cfg: &Config) -> Result<(Vault, bool)> {
    let first = match vault_for(cfg) {
        Ok(v) => return Ok((v, false)),
        Err(e) => e,
    };
    let header = cfg.vault.as_ref().ok_or_else(|| first.clone())?;
    let other = |k: &MachineKey| Vault::from_key(header, &*open(&k.blob).ok()?).ok();
    cfg.schedule.keys.values().find_map(other).map(|v| (v, true)).ok_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Config;
    use crate::vault::{self, Vault};

    fn cfg_with(password: &str) -> (Config, Vault) {
        let (v, h) = Vault::create(password);
        let mut cfg = Config::default();
        cfg.vault = Some(h);
        (cfg, v)
    }

    #[test]
    fn account_has_computer_and_sid() {
        let a = account().unwrap();
        let (pc, sid) = a.id.split_once('\\').unwrap();
        assert!(!pc.is_empty());
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert!(a.label.starts_with(pc));
        assert!(!a.user.is_empty());
    }

    #[test]
    fn seal_open_roundtrip() {
        let key = [7u8; 32];
        let blob = seal(&key).unwrap();
        assert!(!blob.contains("BwcH"), "Klartext im Blob");
        assert_eq!(*open(&blob).unwrap(), key);
    }

    #[test]
    fn open_rejects_garbage() {
        assert_eq!(open("kein base64 !").unwrap_err().key, "schedule.key_unreadable");
        assert_eq!(open("AAAA").unwrap_err().key, "schedule.key_unreadable");
    }

    #[test]
    fn vault_for_after_store_matches() {
        let (mut cfg, v) = cfg_with("pw");
        store(&mut cfg, &v).unwrap();
        let got = vault_for(&cfg).unwrap();
        assert_eq!(got.fp_mac(b"x"), v.fp_mac(b"x"));
        assert_eq!(got.open(&v.seal("geheim")).unwrap(), "geheim");
    }

    #[test]
    fn open_vault_survives_a_renamed_pc() {
        let (v, h) = Vault::create_open();
        let mut cfg = Config { vault: Some(h), ..Default::default() };
        assert_eq!(open_vault(&cfg).unwrap_err().key, "schedule.key_missing");
        let blob = seal(&v.key_bytes()).unwrap();
        cfg.schedule.keys.insert(r"ALT\S-1-5-21".into(), MachineKey { blob });
        let (got, stale) = open_vault(&cfg).unwrap();
        assert!(stale && got.fp_mac(b"x") == v.fp_mac(b"x"));
        store(&mut cfg, &got).unwrap();
        assert!(!open_vault(&cfg).unwrap().1);
    }

    #[test]
    fn vault_for_reports_missing() {
        let (cfg, _) = cfg_with("pw");
        assert_eq!(vault_for(&cfg).unwrap_err().key, "schedule.key_missing");
        assert_eq!(vault_for(&Config::default()).unwrap_err().key, "schedule.key_missing");
    }

    #[test]
    fn vault_for_with_other_vault_is_stale() {
        let (mut cfg, v) = cfg_with("pw");
        store(&mut cfg, &v).unwrap();
        // Tresor neu angelegt, Blob vom alten geblieben
        let (_, h2) = Vault::create("pw");
        cfg.vault = Some(h2);
        assert_eq!(vault_for(&cfg).unwrap_err().key, "schedule.key_stale");
    }

    #[test]
    fn change_password_drops_keys_and_reset_too() {
        let (mut cfg, v) = cfg_with("pw");
        store(&mut cfg, &v).unwrap();
        let v2 = vault::change_password(&mut cfg, &v, Some("neu")).unwrap();
        assert!(cfg.schedule.keys.is_empty());
        store(&mut cfg, &v2).unwrap();
        assert_eq!(vault_for(&cfg).unwrap().fp_mac(b"x"), v.fp_mac(b"x"));
        vault::reset(&mut cfg);
        assert!(cfg.schedule.keys.is_empty());
    }
}
