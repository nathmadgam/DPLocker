//! Update checks against the project's GitHub Releases. Nothing installs without the user
//! clicking Update, and the download must match the release's SHA256SUMS.txt.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig};

const LATEST: &str = "https://api.github.com/repos/nathmadgam/DPLocker/releases/latest";
const CHECKSUMS: &str = "SHA256SUMS.txt";
const LARGEST_DOWNLOAD: u64 = 200 * 1024 * 1024;
pub const AFTER_UPDATE: &str = "--after-update";
const OLD_PROGRAM: &str = "DPLocker.old.exe";
const USER_AGENT: &str = concat!("DPLocker/", env!("CARGO_PKG_VERSION"));

/// Linux copies only tell the user about a new version; they don't replace themselves.
pub const CAN_INSTALL: bool = cfg!(windows);

#[derive(Deserialize, Clone, Default)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct Release {
    pub tag_name: String,
    #[serde(deserialize_with = "text_or_null")]
    pub body: String,
    pub html_url: String,
    pub draft: bool,
    pub assets: Vec<Asset>,
}

fn text_or_null<'de, D: serde::Deserializer<'de>>(source: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(source)?.unwrap_or_default())
}

/// "v1.2.3" becomes [1, 2, 3]; anything unreadable counts as 0.
fn parse_version(text: &str) -> [u32; 3] {
    let mut parts = [0; 3];
    for (part, piece) in parts.iter_mut().zip(text.trim().trim_start_matches('v').splitn(3, '.')) {
        *part = piece.split('-').next().and_then(|number| number.parse().ok()).unwrap_or(0);
    }
    parts
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    parse_version(candidate) > parse_version(current)
}

impl Release {
    pub fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }

    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// Newer than this copy, and with a download this copy can use.
    pub fn is_update(&self, portable: bool) -> bool {
        !self.draft && is_newer(self.version(), crate::VERSION) && self.asset(&asset_name(self.version(), portable)).is_some()
    }
}

/// DPLocker 1.x looks for these exact names too, so they can't change.
pub fn asset_name(version: &str, portable: bool) -> String {
    if cfg!(target_os = "linux") {
        format!("DPLocker-{version}-linux-x86_64.tar.gz")
    } else if portable {
        format!("DPLocker-{version}-portable.zip")
    } else {
        format!("DPLocker-{version}-setup.exe")
    }
}

/// Only GitHub's own download hosts are trusted for release files.
fn is_trusted(address: &Uri) -> bool {
    let host = address.host().unwrap_or("");
    address.scheme_str() == Some("https") && (matches!(host, "github.com" | "api.github.com") || host.ends_with(".githubusercontent.com"))
}

fn download(address: &str, limit: u64, time: Duration) -> Result<Vec<u8>, String> {
    // Only public release files travel here, so ring's missing post-quantum exchange doesn't
    // matter. The other choice puts the build computer's folder names into the program.
    // This fails only when it is already chosen.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(time))
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(USER_AGENT)
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .build()
        .into();
    let mut address = address.to_string();
    // Redirects are followed by hand so every hop is checked.
    for _ in 0..5 {
        if !address.parse().is_ok_and(|parsed| is_trusted(&parsed)) {
            return Err("refused a download from outside GitHub".into());
        }
        let mut response = agent.get(&address).call().map_err(|_| "couldn’t reach GitHub (offline?)")?;
        match response.status().as_u16() {
            200 => {
                return response.body_mut().with_config().limit(limit).read_to_vec().map_err(|error| match error {
                    ureq::Error::BodyExceedsLimit(_) => "download is larger than expected".into(),
                    _ => "download interrupted".to_string(),
                });
            }
            301 | 302 | 303 | 307 | 308 => {
                let next = response.headers().get("location").and_then(|value| value.to_str().ok());
                address = next.ok_or("GitHub sent an incomplete redirect")?.to_string();
            }
            404 => return Err("no releases published yet".into()),
            status => return Err(format!("GitHub answered {status}")),
        }
    }
    Err("too many redirects".into())
}

pub fn latest() -> Result<Release, String> {
    let body = download(LATEST, 2 * 1024 * 1024, Duration::from_secs(30))?;
    serde_json::from_slice(&body).map_err(|_| "couldn’t read the release information".into())
}

fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        (fields.len() == 2 && fields[1].trim_start_matches('*') == name).then(|| fields[0].to_lowercase())
    })
}

/// Downloads, checks and applies the update. The caller closes the program when this succeeds.
pub fn install(release: &Release, portable: bool) -> Result<(), String> {
    let name = asset_name(release.version(), portable);
    let (Some(asset), Some(sums)) = (release.asset(&name), release.asset(CHECKSUMS)) else {
        return Err("This release is missing its download or checksum file.".into());
    };
    let sums = download(&sums.url, 64 * 1024, Duration::from_secs(30))?;
    let expected = checksum_for(&String::from_utf8_lossy(&sums), &name).ok_or(format!("The checksum list doesn’t include {name}."))?;
    let data = download(&asset.url, LARGEST_DOWNLOAD, Duration::from_secs(600))?;
    if hex::encode(Sha256::digest(&data)) != expected {
        return Err("The download didn’t match its checksum, so it wasn’t installed.".into());
    }
    if portable {
        let current = std::env::current_exe().map_err(|error| error.to_string())?;
        replace_program(&data, &current)?;
        Command::new(current).arg(AFTER_UPDATE).spawn().map_err(|error| format!("couldn’t start the new version: {error}"))?;
        return Ok(());
    }
    // The installed edition runs the new setup, which replaces the files once this copy closes.
    // A folder of its own keeps other programs' files in the temporary folder away from it.
    let folder = std::env::temp_dir().join(format!("DPLocker-{}", hex::encode(crate::crypto::random_bytes::<8>())));
    let setup = folder.join(name);
    fs::create_dir(&folder).and_then(|()| fs::write(&setup, data)).map_err(|error| format!("couldn’t save the installer: {error}"))?;
    crate::platform::launch(&setup.to_string_lossy())
}

/// Windows lets a running program be renamed but not overwritten, so the current one steps
/// aside as DPLocker.old.exe and the new one takes its name. The next start removes the old one.
fn replace_program(package: &[u8], current: &Path) -> Result<(), String> {
    let damaged = "the update package is damaged";
    let mut package = zip::ZipArchive::new(Cursor::new(package)).map_err(|_| damaged)?;
    let mut program = Vec::new();
    for index in 0..package.len() {
        let file = package.by_index(index).map_err(|_| damaged)?;
        let is_program = file.name().is_ok_and(|name| name.rsplit(['/', '\\']).next().unwrap_or("").eq_ignore_ascii_case("DPLocker.exe"));
        if is_program {
            program.clear();
            file.take(LARGEST_DOWNLOAD).read_to_end(&mut program).map_err(|_| damaged)?;
        }
    }
    if program.is_empty() {
        return Err("the update package has no DPLocker.exe".into());
    }
    let (staged, old) = (current.with_file_name("DPLocker.new.exe"), current.with_file_name(OLD_PROGRAM));
    let written = fs::File::create(&staged).and_then(|mut file| std::io::Write::write_all(&mut file, &program).and_then(|()| file.sync_all()));
    if written.is_err() {
        let _ = fs::remove_file(&staged);
        return Err("couldn’t write the update to the USB drive (full or read-only?)".into());
    }
    let _ = fs::remove_file(&old);
    if let Err(error) = fs::rename(current, &old) {
        let _ = fs::remove_file(&staged);
        return Err(format!("couldn’t replace DPLocker.exe: {error}"));
    }
    if let Err(error) = fs::rename(&staged, current) {
        // Put the running version back so the drive still has a working DPLocker.exe.
        let _ = fs::rename(&old, current);
        return Err(format!("couldn’t install the update: {error}"));
    }
    Ok(())
}

/// Runs at startup: waits for the previous copy to let go of the drive, then removes the
/// program file it left behind.
pub fn finish_pending() {
    let pause = |milliseconds| std::thread::sleep(Duration::from_millis(milliseconds));
    if std::env::args().any(|argument| argument == AFTER_UPDATE) {
        pause(1500);
    }
    let old: Option<PathBuf> = std::env::current_exe().ok().map(|current| current.with_file_name(OLD_PROGRAM));
    let Some(old) = old.filter(|old| old.exists()) else { return };
    for _ in 0..5 {
        if fs::remove_file(&old).is_ok() {
            break;
        }
        pause(500);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v1.10.0", "1.9.9") && is_newer("2.0", "1.1.0"));
        assert!(!is_newer("1.1.0", "1.1.0") && !is_newer("junk", "1.0.0"));
    }

    #[test]
    fn trusts_only_github() {
        for (address, expected) in [
            ("https://github.com/a", true),
            ("https://objects.githubusercontent.com/a", true),
            ("http://github.com/a", false),
            ("https://github.com.evil.example/a", false),
            ("https://evilgithubusercontent.com/a", false),
        ] {
            assert_eq!(is_trusted(&address.parse().unwrap()), expected, "{address}");
        }
        assert!(download("https://example.com/", 10, Duration::from_secs(5)).unwrap_err().contains("outside GitHub"));
    }

    #[test]
    fn reads_checksums() {
        assert_eq!(checksum_for("ABC  one.zip\ndef *two.exe\n", "two.exe").unwrap(), "def");
        assert_eq!(checksum_for("abc  one.zip\n", "one").as_deref(), None);
    }

    #[test]
    fn swaps_the_program_and_keeps_the_old_one() {
        let folder = std::env::temp_dir().join(format!("dplocker-update-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let current = folder.join("DPLocker.exe");
        fs::write(&current, "old").unwrap();
        let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
        package.start_file("DPLocker/DPLocker.exe", zip::write::SimpleFileOptions::default()).unwrap();
        package.write_all(b"new").unwrap();
        replace_program(&package.finish().unwrap().into_inner(), &current).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"new");
        assert_eq!(fs::read(folder.join(OLD_PROGRAM)).unwrap(), b"old");
        assert!(replace_program(b"not a zip", &current).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"new");
        fs::remove_dir_all(&folder).unwrap();
    }
}
