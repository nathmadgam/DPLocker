//! Password and authenticator lock.
//!
//! `auth.json` version 2 holds one sealed block with the master key and the authenticator
//! secret. The only way in is to derive the right key from the password with Argon2id;
//! there is no password hash and no readable authenticator secret to work from.
//!
//! Version 1 (DPLocker 1.x) stored a bcrypt hash of the password and the authenticator
//! secret in the open. Those lockers are upgraded the first time they are unlocked. Only
//! this file changes: the master key stays the same, so no stored file is touched.

use crate::crypto::{self, Kdf, Key};
use crate::files::{shred, with_suffix, write_atomic};
use crate::totp;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

pub const MIN_PASSWORD: usize = 10;
const ATTEMPTS_PER_LOCKOUT: u32 = 5;
const FIRST_LOCKOUT: i64 = 30;
const LONGEST_LOCKOUT: i64 = 3600;

/// DPLocker 1.x treats a file without these two fields as "no locker yet" and would write
/// a new, empty one over it. With them it answers "Wrong password or code" and leaves the
/// locker alone.
const NOTE_FOR_1X: &str = "This locker needs DPLocker 2.0 or newer";

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct AuthFile {
    #[serde(skip_serializing_if = "is_zero")]
    version: u32,
    password_hash: String,
    totp_secret: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    account_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    kdf_salt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    wrapped_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    kdf: Option<Kdf>,
    #[serde(skip_serializing_if = "String::is_empty")]
    sealed: String,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Secrets {
    master_key: String,
    totp_secret: String,
    account_name: String,
}

impl Drop for Secrets {
    fn drop(&mut self) {
        self.master_key.zeroize();
        self.totp_secret.zeroize();
    }
}

impl Secrets {
    fn key(&self) -> Option<Key> {
        crypto::key_from_slice(&Zeroizing::new(hex::decode(&self.master_key).ok()?))
    }
}

/// Wrong attempts are kept on the drive, so restarting DPLocker doesn't clear them. This
/// slows down guessing through the program; the key derivation is what protects a stolen drive.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Attempts {
    failed: u32,
    locked_until: i64,
    last_step: i64,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum State {
    /// No locker on this drive yet.
    New,
    /// Ready to unlock. `old` lockers are upgraded when they are unlocked.
    Ready { old: bool },
    /// There are locked files here, but the key file is missing or unreadable.
    Damaged,
}

pub struct Unlocked {
    pub key: Key,
    /// The locker was moved to the current format just now.
    pub upgraded: bool,
    pub short_password: bool,
}

pub struct Auth {
    root: PathBuf,
    attempts: Attempts,
}

pub fn wrap_text(secret: &str) -> String {
    secret.as_bytes().chunks(4).map(|part| String::from_utf8_lossy(part)).collect::<Vec<_>>().join(" ")
}

impl Auth {
    pub fn new(root: &Path) -> Auth {
        let mut auth = Auth { root: root.to_path_buf(), attempts: Attempts::default() };
        auth.recover_interrupted_save();
        if let Ok(bytes) = fs::read(auth.attempts_path()) {
            auth.attempts = serde_json::from_slice(&bytes).unwrap_or_default();
        }
        auth
    }

    fn path(&self) -> PathBuf {
        self.root.join("auth.json")
    }

    fn old_path(&self) -> PathBuf {
        with_suffix(&self.path(), ".old")
    }

    fn attempts_path(&self) -> PathBuf {
        self.root.join("attempts.json")
    }

    fn load(&self) -> Option<AuthFile> {
        let file: AuthFile = serde_json::from_slice(&fs::read(self.path()).ok()?).ok()?;
        let complete = match file.version {
            2 => file.kdf.is_some() && !file.sealed.is_empty(),
            0 | 1 => !file.password_hash.is_empty() && !file.totp_secret.is_empty(),
            _ => false,
        };
        complete.then_some(file)
    }

    pub fn state(&self) -> State {
        if let Some(file) = self.load() {
            return State::Ready { old: file.version < 2 };
        }
        let has_files = fs::read_dir(self.root.join("store")).is_ok_and(|mut items| items.next().is_some());
        if self.path().exists() || self.root.join("index").exists() || has_files {
            State::Damaged
        } else {
            State::New
        }
    }

    /// A save swaps the old key file out before the new one goes in. If the drive was
    /// pulled between those two steps, the old one is put back.
    fn recover_interrupted_save(&self) {
        let old = self.old_path();
        if !old.exists() {
            return;
        }
        if self.path().exists() {
            if self.load().is_some() {
                let _ = shred(&old);
            }
        } else {
            let _ = fs::rename(&old, self.path());
        }
    }

    fn save(&self, password: &str, secrets: &Secrets) -> io::Result<()> {
        let kdf = Kdf::new();
        let key = kdf.derive(password).ok_or_else(|| io::Error::other("not enough memory to protect the password"))?;
        let plain = Zeroizing::new(serde_json::to_vec(secrets)?);
        let file = AuthFile {
            version: 2,
            password_hash: NOTE_FOR_1X.into(),
            totp_secret: "UPGRADED".into(),
            sealed: hex::encode(crypto::seal(&key, &plain, &kdf.context())),
            kdf: Some(kdf),
            ..AuthFile::default()
        };
        // Write the new file, read it back and prove it opens before the old one goes.
        let staged = with_suffix(&self.path(), ".new");
        write_atomic(&staged, &serde_json::to_vec_pretty(&file)?)?;
        let written: AuthFile = serde_json::from_slice(&fs::read(&staged)?)?;
        if open_current(&written, &key).is_none_or(|read| read.master_key != secrets.master_key) {
            let _ = fs::remove_file(&staged);
            return Err(io::Error::other("the drive didn’t store the new key file correctly"));
        }
        let had_old = self.path().exists();
        if had_old {
            fs::rename(self.path(), self.old_path())?;
        }
        if let Err(error) = fs::rename(&staged, self.path()) {
            if had_old {
                let _ = fs::rename(self.old_path(), self.path());
            }
            return Err(error);
        }
        // The old file holds the key wrapped under the old password, so don't leave it around.
        if had_old {
            let _ = shred(&self.old_path());
        }
        Ok(())
    }

    fn lockout(&self) -> Option<String> {
        // Limiting to the longest possible wait keeps a wrong clock from locking for years.
        let left = (self.attempts.locked_until - totp::now()).min(LONGEST_LOCKOUT);
        let wait = match left {
            ..=0 => return None,
            1 => "1 second".to_string(),
            2..=119 => format!("{left} seconds"),
            _ => format!("{} minutes", (left + 59) / 60),
        };
        Some(format!("Too many attempts. Try again in {wait}."))
    }

    fn save_attempts(&self) {
        if let Ok(bytes) = serde_json::to_vec(&self.attempts) {
            let _ = write_atomic(&self.attempts_path(), &bytes);
        }
    }

    fn register_failure(&mut self) {
        self.attempts.failed += 1;
        if self.attempts.failed % ATTEMPTS_PER_LOCKOUT == 0 {
            let doublings = (self.attempts.failed / ATTEMPTS_PER_LOCKOUT - 1).min(7);
            self.attempts.locked_until = totp::now() + (FIRST_LOCKOUT << doublings).min(LONGEST_LOCKOUT);
        }
        self.save_attempts();
    }

    fn register_success(&mut self, step: i64) {
        self.attempts = Attempts { last_step: step, ..Attempts::default() };
        self.save_attempts();
    }

    fn already_used(&self, step: i64) -> bool {
        // A step from the future can only be a damaged file; ignore it.
        step <= self.attempts.last_step && self.attempts.last_step <= totp::now() / totp::PERIOD + 2
    }

    /// Checks both factors. The message never says which one was wrong.
    fn check(&mut self, password: &str, code: &str) -> Result<Secrets, String> {
        if let Some(message) = self.lockout() {
            return Err(message);
        }
        let file = self.load().ok_or("The locker’s key file couldn’t be read.")?;
        let secrets = open_secrets(&file, password);
        let step = secrets.as_ref().and_then(|secrets| totp::verify(&secrets.totp_secret, code));
        match (secrets, step) {
            (Some(secrets), Some(step)) if !self.already_used(step) => {
                self.register_success(step);
                Ok(secrets)
            }
            (Some(_), Some(_)) => {
                self.register_failure();
                Err("That code was already used. Wait for the next one.".into())
            }
            _ => {
                self.register_failure();
                Err("Wrong password or code.".into())
            }
        }
    }

    pub fn unlock(&mut self, password: &str, code: &str) -> Result<Unlocked, String> {
        let old_file = self.load().filter(|file| file.version < 2);
        // Builds from before 1.0 had a login but no encryption, so the key only starts
        // to exist here and has to be saved before anything is encrypted with it.
        let never_encrypted = old_file.as_ref().is_some_and(|file| file.wrapped_key.is_empty());
        let secrets = self.check(password, code)?;
        let mut upgraded = false;
        if old_file.is_some() {
            match self.save(password, &secrets) {
                Ok(()) => upgraded = true,
                Err(error) if never_encrypted => return Err(format!("Could not set up encryption: {error}.")),
                // A full or read-only drive still opens; the upgrade is tried again next time.
                Err(_) => {}
            }
        }
        let key = secrets.key().ok_or("The locker’s key file is damaged.")?;
        Ok(Unlocked { key, upgraded, short_password: password.chars().count() < MIN_PASSWORD })
    }

    pub fn set_up(&mut self, password: &str, code: &str, account: &str, secret: &str) -> Result<Key, String> {
        if self.state() != State::New {
            return Err("This drive already has a locker.".into());
        }
        check_new_password(password)?;
        let step = totp::verify(secret, code).ok_or("That code doesn’t match. Check the authenticator and try again.")?;
        let key = crypto::new_key();
        let secrets = Secrets { master_key: hex::encode(*key), totp_secret: secret.into(), account_name: account.into() };
        self.save(password, &secrets).map_err(|error| format!("Could not save the locker: {error}."))?;
        self.register_success(step);
        Ok(key)
    }

    /// Seals the same master key under the new password, so files never need re-encrypting.
    pub fn change_password(&mut self, current: &str, code: &str, new: &str) -> Result<(), String> {
        check_new_password(new)?;
        let secrets = self.check(current, code)?;
        self.save(new, &secrets).map_err(|error| format!("Could not save: {error}."))
    }

    /// Switches to a new authenticator. Needs the password and a code from the new entry.
    pub fn relink(&mut self, password: &str, code: &str, account: &str, secret: &str) -> Result<(), String> {
        if let Some(message) = self.lockout() {
            return Err(message);
        }
        let file = self.load().ok_or("The locker’s key file couldn’t be read.")?;
        let Some(mut secrets) = open_secrets(&file, password) else {
            self.register_failure();
            return Err("Wrong password.".into());
        };
        let step = totp::verify(secret, code).ok_or("That code doesn’t match the new QR code.")?;
        secrets.totp_secret = secret.into();
        secrets.account_name = account.into();
        self.save(password, &secrets).map_err(|error| format!("Could not save: {error}."))?;
        self.register_success(step);
        Ok(())
    }

    /// Codes work once and wrong attempts add up, which tests can't wait for.
    #[cfg(feature = "dptest")]
    pub fn forget_attempts(&mut self) {
        self.attempts = Attempts::default();
        self.save_attempts();
    }
}

fn check_new_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!("Use at least {MIN_PASSWORD} characters. A few random words work well."));
    }
    Ok(())
}

fn open_current(file: &AuthFile, key: &Key) -> Option<Secrets> {
    let plain = crypto::open(key, &hex::decode(&file.sealed).ok()?, &file.kdf.as_ref()?.context())?;
    serde_json::from_slice(&plain).ok()
}

fn open_secrets(file: &AuthFile, password: &str) -> Option<Secrets> {
    if file.version == 2 {
        let key = file.kdf.as_ref()?.derive(password)?;
        return open_current(file, &key);
    }
    if !bcrypt::verify(password, &file.password_hash).unwrap_or(false) {
        return None;
    }
    let master_key = if file.wrapped_key.is_empty() || file.kdf_salt.is_empty() {
        crypto::new_key()
    } else {
        let wrapping = crypto::derive_scrypt(password, &hex::decode(&file.kdf_salt).ok()?)?;
        crypto::key_from_slice(&crypto::open(&wrapping, &hex::decode(&file.wrapped_key).ok()?, b"")?)?
    };
    Some(Secrets {
        master_key: hex::encode(*master_key),
        totp_secret: file.totp_secret.clone(),
        account_name: file.account_name.clone(),
    })
}
