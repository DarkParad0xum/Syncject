use std::fmt;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::{CoreError, Result};
use crate::model::{Config, Sealed, VaultHeader};

const M_COST: u32 = 65536;
const T_COST: u32 = 3;
const P_COST: u32 = 1;
use crate::edition::VAULT_CHECK as CHECK_PLAIN;

/// Der entsperrte Tresor: Schluessel nur im Speicher, nie auf der Platte.
/// `Clone`, damit lange Aufrufe eine Kopie halten statt der Sperre des App-Zustands.
#[derive(Clone)]
pub struct Vault {
    key: Zeroizing<[u8; 32]>,
    fp_key: Zeroizing<[u8; 32]>,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Vault(..)")
    }
}

fn corrupt() -> CoreError {
    CoreError::new("vault.corrupt")
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

fn derive(password: &str, salt: &[u8], m: u32, t: u32, p: u32) -> Result<Zeroizing<[u8; 32]>> {
    let params = Params::new(m, t, p, Some(32)).map_err(|_| corrupt())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), salt, out.as_mut())
        .map_err(|_| corrupt())?;
    Ok(out)
}

impl Vault {
    fn with_keys(key: Zeroizing<[u8; 32]>, fp_key: Zeroizing<[u8; 32]>) -> Vault {
        Vault { key, fp_key }
    }

    fn header(&self, salt: &[u8]) -> VaultHeader {
        VaultHeader {
            salt: STANDARD.encode(salt),
            m_cost: M_COST,
            t_cost: T_COST,
            p_cost: P_COST,
            check: self.seal(CHECK_PLAIN),
            fp_key: self.seal(&STANDARD.encode(self.fp_key.as_ref())),
        }
    }

    pub fn create(password: &str) -> (Vault, VaultHeader) {
        let salt: [u8; 16] = random();
        let key = derive(password, &salt, M_COST, T_COST, P_COST)
            .expect("feste Argon2-Parameter sind gueltig");
        let vault = Vault::with_keys(key, Zeroizing::new(random()));
        let header = vault.header(&salt);
        (vault, header)
    }

    /// Tresor ohne Master-Passwort: zufaelliger Schluessel, den `machinekey` per DPAPI beim
    /// Windows-Konto ablegt. Zu erkennen am leeren Salt.
    pub fn create_open() -> (Vault, VaultHeader) {
        let vault = Vault::with_keys(Zeroizing::new(random()), Zeroizing::new(random()));
        let header = vault.header(&[]);
        (vault, header)
    }

    pub fn unlock(h: &VaultHeader, password: &str) -> Result<Vault> {
        if (h.m_cost, h.t_cost, h.p_cost) != (M_COST, T_COST, P_COST) {
            return Err(corrupt());
        }
        let salt = STANDARD.decode(&h.salt).map_err(|_| corrupt())?;
        if salt.len() != 16 {
            return Err(corrupt());
        }
        let key = derive(password, &salt, h.m_cost, h.t_cost, h.p_cost)?;
        Vault::from_key(h, &key)
    }

    /// Tresor aus dem rohen Schluessel (geplanter Lauf, Schluessel aus DPAPI). Falscher
    /// Schluessel: `vault.wrong_password`.
    pub fn from_key(h: &VaultHeader, key: &[u8; 32]) -> Result<Vault> {
        let probe = Vault::with_keys(Zeroizing::new(*key), Zeroizing::new([0u8; 32]));
        match probe.open(&h.check) {
            Ok(p) if p == CHECK_PLAIN => {}
            _ => return Err(CoreError::new("vault.wrong_password")),
        }
        let raw = Zeroizing::new(probe.open(&h.fp_key)?);
        let bytes = Zeroizing::new(STANDARD.decode(raw.as_bytes()).map_err(|_| corrupt())?);
        let fp: [u8; 32] = bytes.as_slice().try_into().map_err(|_| corrupt())?;
        Ok(Vault::with_keys(probe.key.clone(), Zeroizing::new(fp)))
    }

    /// Kopie des Schluessels, nur fuer die DPAPI-Versiegelung (`machinekey`).
    pub fn key_bytes(&self) -> Zeroizing<[u8; 32]> {
        self.key.clone()
    }

    pub fn seal(&self, plain: &str) -> Sealed {
        let cipher = Aes256Gcm::new_from_slice(self.key.as_ref()).expect("Schluessel hat 32 Byte");
        let nonce: [u8; 12] = random();
        let data = cipher
            .encrypt(Nonce::from_slice(&nonce), plain.as_bytes())
            .expect("AES-GCM Verschluesselung");
        Sealed {
            nonce: STANDARD.encode(nonce),
            data: STANDARD.encode(data),
        }
    }

    pub fn open(&self, s: &Sealed) -> Result<String> {
        let nonce = STANDARD.decode(&s.nonce).map_err(|_| corrupt())?;
        if nonce.len() != 12 {
            return Err(corrupt());
        }
        let data = STANDARD.decode(&s.data).map_err(|_| corrupt())?;
        let cipher = Aes256Gcm::new_from_slice(self.key.as_ref()).expect("Schluessel hat 32 Byte");
        let plain = cipher
            .decrypt(Nonce::from_slice(&nonce), data.as_slice())
            .map_err(|_| corrupt())?;
        String::from_utf8(plain).map_err(|_| corrupt())
    }

    /// HMAC-SHA256 mit dem Fingerabdruck-Schluessel, als Hex.
    pub fn fp_mac(&self, data: &[u8]) -> String {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(self.fp_key.as_ref())
            .expect("HMAC akzeptiert jede Schluessellaenge");
        mac.update(data);
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// Setzt ein neues Passwort oder nimmt es weg (`None`, danach `machinekey::store`): alles neu
/// versiegelt, der fp-Schluessel bleibt, damit bestehende Freigaben gueltig bleiben. Bei Fehler
/// bleibt `cfg` unveraendert.
pub fn change_password(cfg: &mut Config, old: &Vault, new_password: Option<&str>) -> Result<Vault> {
    let (salt, key) = match new_password {
        Some(p) => {
            let salt = random::<16>().to_vec();
            let key = derive(p, &salt, M_COST, T_COST, P_COST)?;
            (salt, key)
        }
        None => (Vec::new(), Zeroizing::new(random())),
    };
    let new = Vault::with_keys(key, old.fp_key.clone());

    let mut next = cfg.clone();
    for remote in &mut next.remotes {
        for s in remote.secrets.values_mut() {
            *s = new.seal(&old.open(s)?);
        }
    }
    for job in &mut next.jobs {
        for s in job.secret_flags.values_mut() {
            *s = new.seal(&old.open(s)?);
        }
    }
    if let Some(s) = &mut next.update.pass {
        *s = new.seal(&old.open(s)?);
    }
    // DPAPI-Schluessel passen nicht mehr; die App versiegelt den eigenen danach neu.
    next.schedule.keys.clear();
    next.vault = Some(new.header(&salt));
    *cfg = next;
    Ok(new)
}

/// Tresor vergessen: alle Geheimnisse und Freigaben weg, Jobs und Remotes bleiben.
pub fn reset(cfg: &mut Config) {
    cfg.vault = None;
    cfg.update.pass = None;
    cfg.schedule.keys.clear();
    for remote in &mut cfg.remotes {
        remote.secrets.clear();
    }
    for job in &mut cfg.jobs {
        job.secret_flags.clear();
        job.approved = None;
    }
}
#[cfg(test)]
mod tests {

    #[test]
    fn from_key_matches_unlock() {
        let (v, h) = Vault::create("pw");
        let w = Vault::from_key(&h, &v.key_bytes()).unwrap();
        assert_eq!(w.fp_mac(b"x"), v.fp_mac(b"x"));
        assert_eq!(w.open(&v.seal("a")).unwrap(), "a");
    }

    #[test]
    fn from_key_rejects_wrong_key() {
        let (_, h) = Vault::create("pw");
        assert_eq!(
            Vault::from_key(&h, &[1u8; 32]).unwrap_err().key,
            "vault.wrong_password"
        );
    }
    use super::*;
    use crate::model::{Endpoint, Job, Mode, Remote};
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::collections::BTreeMap;

    fn cfg_with_secrets(v: &Vault) -> Config {
        let mut secrets = BTreeMap::new();
        secrets.insert("pass".to_string(), v.seal("geheim"));
        let mut secret_flags = BTreeMap::new();
        secret_flags.insert("x".to_string(), v.seal("flagwert"));
        let mut cfg = Config::default();
        cfg.remotes.push(Remote {
            id: 1,
            name: "r".into(),
            backend: "sftp".into(),
            fields: BTreeMap::new(),
            secrets,
            host_key: None,
        });
        cfg.jobs.push(Job {
            id: 2,
            name: "j".into(),
            source: Endpoint {
                remote: None,
                path: "a".into(),
            },
            target: Endpoint {
                remote: Some(1),
                path: "b".into(),
            },
            mode: Mode::Sync,
            flags: BTreeMap::new(),
            secret_flags,
            approved: Some("abc".into()),
            group: None,
            schedule: None,
            skip_system: false,
            enabled: true,
        });
        cfg
    }

    #[test]
    fn create_then_unlock_with_same_password() {
        let (v, h) = Vault::create("pw");
        let s = v.seal("geheim");
        let v2 = Vault::unlock(&h, "pw").unwrap();
        assert_eq!(v2.open(&s).unwrap(), "geheim");
    }

    #[test]
    fn wrong_password_is_rejected() {
        let (_v, h) = Vault::create("pw");
        let err = Vault::unlock(&h, "falsch").err().unwrap();
        assert_eq!(err.key, "vault.wrong_password");
    }

    #[test]
    fn header_uses_spec_params() {
        let (_v, h) = Vault::create("pw");
        assert_eq!((h.m_cost, h.t_cost, h.p_cost), (65536, 3, 1));
        assert_eq!(STANDARD.decode(&h.salt).unwrap().len(), 16);
    }

    #[test]
    fn same_plain_gives_different_nonce() {
        let (v, _h) = Vault::create("pw");
        let a = v.seal("x");
        let b = v.seal("x");
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.data, b.data);
    }

    #[test]
    fn tampered_data_is_corrupt() {
        let (v, _h) = Vault::create("pw");
        let mut s = v.seal("x");
        s.data = STANDARD.encode(b"kaputt kaputt kaputt");
        assert_eq!(v.open(&s).err().unwrap().key, "vault.corrupt");
    }

    #[test]
    fn change_password_keeps_secrets_and_fingerprints() {
        let (v, h) = Vault::create("pw");
        let mut cfg = cfg_with_secrets(&v);
        cfg.vault = Some(h);
        let mac1 = v.fp_mac(b"a");
        let v2 = change_password(&mut cfg, &v, Some("neu")).unwrap();
        let hn = cfg.vault.clone().unwrap();
        let v3 = Vault::unlock(&hn, "neu").unwrap();
        assert_eq!(v3.open(&cfg.remotes[0].secrets["pass"]).unwrap(), "geheim");
        assert_eq!(v3.open(&cfg.jobs[0].secret_flags["x"]).unwrap(), "flagwert");
        assert_eq!(
            Vault::unlock(&hn, "pw").err().unwrap().key,
            "vault.wrong_password"
        );
        assert_eq!(v2.fp_mac(b"a"), mac1);
        assert_eq!(v3.fp_mac(b"a"), mac1);
        assert_eq!(cfg.jobs[0].approved.as_deref(), Some("abc"));
    }

    /// Passwort weg und wieder da: Geheimnisse und Freigaben ueberstehen beides.
    #[test]
    fn password_can_be_removed_and_set_again() {
        let (v, h) = Vault::create("pw");
        let mut cfg = cfg_with_secrets(&v);
        cfg.vault = Some(h);
        assert!(cfg.has_password());
        let open = change_password(&mut cfg, &v, None).unwrap();
        assert!(!cfg.has_password());
        let header = cfg.vault.clone().unwrap();
        assert_eq!(Vault::unlock(&header, "pw").unwrap_err().key, "vault.corrupt");
        assert_eq!(Vault::unlock(&header, "").unwrap_err().key, "vault.corrupt");
        let again = Vault::from_key(&header, &open.key_bytes()).unwrap();
        assert_eq!(again.open(&cfg.remotes[0].secrets["pass"]).unwrap(), "geheim");
        assert_eq!(again.fp_mac(b"a"), v.fp_mac(b"a"));
        change_password(&mut cfg, &open, Some("neu")).unwrap();
        let locked = Vault::unlock(cfg.vault.as_ref().unwrap(), "neu").unwrap();
        assert!(cfg.has_password() && Vault::from_key(cfg.vault.as_ref().unwrap(), &open.key_bytes()).is_err());
        assert_eq!(locked.open(&cfg.jobs[0].secret_flags["x"]).unwrap(), "flagwert");
        assert_eq!(locked.fp_mac(b"a"), v.fp_mac(b"a"));
    }

    #[test]
    fn reset_drops_secrets_and_approvals_keeps_jobs() {
        let (v, h) = Vault::create("pw");
        let mut cfg = cfg_with_secrets(&v);
        cfg.vault = Some(h);
        reset(&mut cfg);
        assert!(cfg.vault.is_none());
        assert!(cfg.remotes[0].secrets.is_empty());
        assert_eq!(cfg.remotes.len(), 1);
        assert_eq!(cfg.jobs.len(), 1);
        assert!(cfg.jobs[0].secret_flags.is_empty());
        assert!(cfg.jobs[0].approved.is_none());
    }

    #[test]
    fn reset_drops_update_password() {
        let (v, h) = Vault::create("pw");
        let mut cfg = cfg_with_secrets(&v);
        cfg.vault = Some(h);
        cfg.update.pass = Some(v.seal("gitea-pw"));
        reset(&mut cfg);
        assert_eq!(cfg.update.pass, None);
    }

    #[test]
    fn change_password_reseals_update_password() {
        let (v, h) = Vault::create("pw");
        let mut cfg = cfg_with_secrets(&v);
        cfg.vault = Some(h);
        cfg.update.pass = Some(v.seal("gitea-pw"));
        change_password(&mut cfg, &v, Some("neu")).unwrap();
        let v3 = Vault::unlock(cfg.vault.as_ref().unwrap(), "neu").unwrap();
        assert_eq!(
            v3.open(cfg.update.pass.as_ref().unwrap()).unwrap(),
            "gitea-pw"
        );
    }

    #[test]
    fn sealed_json_contains_no_plaintext() {
        let (v, h) = Vault::create("pw");
        let mut cfg = cfg_with_secrets(&v);
        cfg.vault = Some(h);
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(!json.contains("geheim"));
        assert!(!json.contains("flagwert"));
    }

    #[test]
    fn fp_mac_is_hex_and_key_dependent() {
        let (v, _) = Vault::create("pw");
        let (w, _) = Vault::create("pw");
        let m = v.fp_mac(b"data");
        assert_eq!(m.len(), 64);
        assert!(m.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(m, w.fp_mac(b"data"));
    }

    #[test]
    fn absurd_header_params_are_corrupt_not_a_crash() {
        let (_v, h) = Vault::create("pw");
        let mut big = h.clone();
        big.m_cost = u32::MAX;
        assert_eq!(
            Vault::unlock(&big, "pw").err().unwrap().key,
            "vault.corrupt"
        );
        let mut slow = h.clone();
        slow.t_cost = u32::MAX;
        assert_eq!(
            Vault::unlock(&slow, "pw").err().unwrap().key,
            "vault.corrupt"
        );
    }

    #[test]
    fn short_salt_is_corrupt() {
        let (_v, mut h) = Vault::create("pw");
        h.salt = STANDARD.encode([0u8; 15]);
        assert_eq!(Vault::unlock(&h, "pw").err().unwrap().key, "vault.corrupt");
    }
}
