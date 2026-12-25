//! Finds newer releases on GitHub and downloads them. Installing is left to
//! each app, as every system does it differently.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/douggreenak/Periscope/releases/latest";
/// Nothing is downloaded from anywhere else.
const DOWNLOADS: &str = "https://github.com/douggreenak/Periscope/releases/download/";
const CHECKSUMS: &str = "SHA256SUMS.txt";
/// Far above any real package; stops a runaway reply from filling the disk.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// Which of a release's files suits this installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    Deb,
    LinuxTar,
    MacDmg,
    WindowsSetup,
    WindowsZip,
}

impl Package {
    fn suffix(self) -> &'static str {
        match self {
            Package::Deb => "_amd64.deb",
            Package::LinuxTar => "-linux-x86_64.tar.gz",
            Package::MacDmg => "-macos-universal.dmg",
            Package::WindowsSetup => "-windows-x64-setup.exe",
            Package::WindowsZip => "-windows-x64.zip",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// The newest release, if it is newer than `current`.
pub fn check(current: &str, package: Package) -> Result<Option<Update>, String> {
    let release = text(LATEST)?;
    let Some((version, name, url, size, sums)) = pick(&release, current, package)? else {
        return Ok(None);
    };
    let sha256 = checksum(&text(&sums)?, &name)
        .ok_or_else(|| format!("release {version} lists no checksum for {name}"))?;
    Ok(Some(Update {
        version,
        url,
        size,
        sha256,
    }))
}

type Picked = (String, String, String, u64, String);

/// Version, file name, address, size and checksum list of the wanted file.
fn pick(release: &str, current: &str, package: Package) -> Result<Option<Picked>, String> {
    let release: serde_json::Value =
        serde_json::from_str(release).map_err(|_| "GitHub sent an unreadable reply")?;
    let tag = release["tag_name"].as_str().ok_or("no release was found")?;
    let version = tag.trim_start_matches('v');
    if !newer(version, current) {
        return Ok(None);
    }
    let assets = release["assets"].as_array().ok_or("the release is empty")?;
    let find = |wanted: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            let url = a["browser_download_url"].as_str()?;
            (wanted(name) && url.starts_with(DOWNLOADS)).then(|| {
                let size = a["size"].as_u64().unwrap_or(0);
                (name.to_string(), url.to_string(), size)
            })
        })
    };
    let (name, url, size) = find(&|n| n.ends_with(package.suffix()))
        .ok_or_else(|| format!("release {version} has no file for this system"))?;
    let (_, sums, _) =
        find(&|n| n == CHECKSUMS).ok_or_else(|| format!("release {version} has no checksums"))?;
    Ok(Some((version.to_string(), name, url, size, sums)))
}

/// Whether version `a` comes after `b`, comparing number by number.
fn newer(a: &str, b: &str) -> bool {
    fn parts(v: &str) -> Option<[u64; 3]> {
        let mut out = [0; 3];
        let mut fields = v.split('.');
        for slot in &mut out {
            *slot = fields.next().unwrap_or("0").parse().ok()?;
        }
        fields.next().is_none().then_some(out)
    }
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b)
}

fn checksum(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        let wanted = file.trim_start().trim_start_matches('*') == name;
        (wanted && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| sum.to_ascii_lowercase())
    })
}

fn agent() -> ureq::Agent {
    // Deprecated for lacking post-quantum key exchange, which GitHub does not
    // need; the alternative wants a C toolchain for every target.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .user_agent("Periscope")
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into()
}

fn explain(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(403 | 429) => {
            "GitHub is limiting requests; try again later".to_string()
        }
        e => format!("could not reach GitHub: {e}"),
    }
}

fn text(url: &str) -> Result<String, String> {
    let mut reply = agent()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .call()
        .map_err(explain)?;
    reply.body_mut().read_to_string().map_err(explain)
}

/// Downloads into `folder` and returns the file once its checksum matches.
/// `progress` gets bytes done and in all; returning false gives up.
pub fn download(
    update: &Update,
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<PathBuf, String> {
    let name = update
        .url
        .strip_prefix(DOWNLOADS)
        .and_then(|rest| rest.rsplit('/').next())
        .filter(|n| !n.is_empty() && !n.starts_with('.') && !n.contains(['\\', ':']))
        .ok_or("the download address is not one of Periscope's")?;
    let failed = |e: std::io::Error| format!("could not save the download: {e}");
    fs::create_dir_all(folder).map_err(failed)?;
    // Already here, say after an install that failed.
    let done = folder.join(name);
    if File::open(&done).is_ok_and(|f| hash_of(f).is_ok_and(|h| h == update.sha256)) {
        progress(update.size, update.size);
        return Ok(done);
    }
    // Earlier downloads are of no more use.
    for old in fs::read_dir(folder).map_err(failed)?.flatten() {
        if old.file_name().to_string_lossy().starts_with("periscope")
            || old.file_name().to_string_lossy().starts_with("Periscope")
        {
            let _ = fs::remove_file(old.path());
        }
    }
    let part = folder.join(format!("{name}.part"));
    fetch(update, &part, progress)?;
    fs::rename(&part, &done).map_err(failed)?;
    Ok(done)
}

/// Downloads to exactly `file`, and removes it again unless its checksum matches.
pub(crate) fn fetch(
    update: &Update,
    file: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), String> {
    let mut reply = agent().get(&update.url).call().map_err(explain)?;
    let reader = reply.body_mut().with_config().limit(MAX_BYTES).reader();
    let to = File::create(file).map_err(|e| format!("could not save the download: {e}"))?;
    receive(reader, to, update, progress).inspect_err(|_| {
        let _ = fs::remove_file(file);
    })
}

fn receive(
    mut from: impl Read,
    mut to: File,
    update: &Update,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0;
    loop {
        let n = from
            .read(&mut buffer)
            .map_err(|e| format!("the download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        to.write_all(&buffer[..n])
            .map_err(|e| format!("could not save the download: {e}"))?;
        hash.update(&buffer[..n]);
        done += n as u64;
        if !progress(done, update.size) {
            return Err("cancelled".to_string());
        }
    }
    if hex(hash) != update.sha256 {
        return Err("the download is damaged: its checksum does not match".to_string());
    }
    Ok(())
}

fn hash_of(mut file: File) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(hex(hash))
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE: &str = r#"{"tag_name":"v1.2.0","assets":[
        {"name":"periscope_1.2.0_amd64.deb","size":5,
         "browser_download_url":"https://github.com/douggreenak/Periscope/releases/download/v1.2.0/periscope_1.2.0_amd64.deb"},
        {"name":"Periscope-1.2.0-windows-x64.zip","size":6,
         "browser_download_url":"https://elsewhere.example/Periscope-1.2.0-windows-x64.zip"},
        {"name":"SHA256SUMS.txt","size":1,
         "browser_download_url":"https://github.com/douggreenak/Periscope/releases/download/v1.2.0/SHA256SUMS.txt"}]}"#;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.2.9", "0.3.0"));
        assert!(!newer("nonsense", "0.1.0"));
    }

    #[test]
    fn picks_the_file_for_this_system() {
        let (version, name, _, size, sums) = pick(RELEASE, "1.0.0", Package::Deb).unwrap().unwrap();
        assert_eq!(
            (version.as_str(), name.as_str(), size),
            ("1.2.0", "periscope_1.2.0_amd64.deb", 5)
        );
        assert!(sums.ends_with("/SHA256SUMS.txt"));
        assert_eq!(pick(RELEASE, "1.2.0", Package::Deb).unwrap(), None);
        // Missing, or hosted somewhere else.
        assert!(pick(RELEASE, "1.0.0", Package::MacDmg).is_err());
        assert!(pick(RELEASE, "1.0.0", Package::WindowsZip).is_err());
    }

    #[test]
    fn reads_checksum_lists() {
        let list = format!(
            "{}  a.deb\n{} *b.exe\nshort  c\n",
            "A".repeat(64),
            "1".repeat(64)
        );
        assert_eq!(checksum(&list, "a.deb"), Some("a".repeat(64)));
        assert_eq!(checksum(&list, "b.exe"), Some("1".repeat(64)));
        assert_eq!(checksum(&list, "c"), None);
        assert_eq!(checksum(&list, "d"), None);
    }

    #[test]
    fn a_wrong_checksum_or_a_cancel_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let update = Update {
            version: "1".into(),
            url: String::new(),
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        };
        let file = || File::create(dir.path().join("f")).unwrap();
        assert!(receive(&b"abc"[..], file(), &update, &mut |_, _| true).is_ok());
        assert!(receive(&b"abd"[..], file(), &update, &mut |_, _| true).is_err());
        assert!(receive(&b"abc"[..], file(), &update, &mut |_, _| false).is_err());
    }
}
