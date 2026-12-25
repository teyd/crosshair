//! Finds, verifies and installs new releases.
//!
//! A release is one executable per platform plus `latest.json`, which lists their checksums and
//! is signed with Ed25519. The new executable replaces this one on disk and runs from the next
//! start on; nothing here interrupts a running game.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, io};

use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::feed::{FeedOutcome, StaticJsonFeed};
use rune_update::model::{Checksum, InstallKind, LinuxPkgKind, TargetArch, TargetOs, TargetPlatform};
use rune_update::store::MemoryUpdateStore;
use rune_update::transport::{Transport, UreqTransport};
use rune_update::trust::{SignatureMode, TrustPolicy};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What changed in this version. Without the file, the program doesn't build.
pub const CHANGELOG: &str = include_str!(concat!("../docs/releases/", env!("CARGO_PKG_VERSION"), ".md"));
pub const DOWNLOAD_PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");
const MANIFEST: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest/download/latest.json");

/// The hex public key releases are signed for. Only the release workflow sets it, so a build
/// from source never replaces itself.
const PUBLIC_KEY: Option<&str> = option_env!("CROSSHAIR_UPDATE_KEY");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Current,
    /// This version is on disk and starts next time.
    Installed(String),
    /// This version exists, but the executable can't be replaced here, as when a package
    /// manager owns it.
    Available(String),
}

pub struct Updater {
    engine: UpdateEngine,
    platform: TargetPlatform,
    exe: PathBuf,
    /// Held during a check, so two never overlap.
    installed: Mutex<Option<String>>,
}

impl Updater {
    /// The updater of an official release; `None` in any other build.
    pub fn official() -> Option<Self> {
        let Checksum::Sha256(key) = Checksum::from_hex_sha256(PUBLIC_KEY?).ok()? else { return None };
        // Asked for now, because Linux reports a replaced executable as deleted.
        let exe = std::env::current_exe().and_then(fs::canonicalize).ok()?;
        fs::remove_file(replaced(&exe)).ok();
        Self::new(exe, key, Arc::new(UreqTransport::new()))
    }

    fn new(exe: PathBuf, key: [u8; 32], transport: Arc<dyn Transport>) -> Option<Self> {
        let (os, arch) = (TargetOs::current()?, TargetArch::current()?);
        let install = match os {
            TargetOs::Macos => InstallKind::MacosApp,
            TargetOs::Windows => InstallKind::WindowsBundle,
            TargetOs::Linux => InstallKind::Linux(LinuxPkgKind::Unpacked),
        };
        let mut config = UpdaterConfig::new("Crosshair", VERSION);
        config.trust = TrustPolicy {
            ed25519_public_keys: vec![key],
            signature_mode: SignatureMode::Required,
            ..TrustPolicy::default()
        };
        let feed = StaticJsonFeed::new(MANIFEST).with_expected_identity("crosshair", "desktop", "stable");
        let store = Arc::new(MemoryUpdateStore::default());
        Some(Self {
            engine: UpdateEngine::new(config, Arc::new(feed), transport, store),
            platform: TargetPlatform { os, arch, install },
            exe,
            installed: Mutex::default(),
        })
    }

    /// Looks for a newer release and installs it. Blocks on the network: keep it off the UI thread.
    pub fn check(&self) -> Result<Outcome, String> {
        let mut installed = self.installed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(version) = &*installed {
            return Ok(Outcome::Installed(version.clone()));
        }
        let found = self.engine.check_feed(self.platform, &[]).map_err(|e| e.to_string())?;
        let FeedOutcome::Available(found) = found else { return Ok(Outcome::Current) };
        let version = found.offer.version;
        // Beside the executable, so that the final move stays on one disk.
        let staging = self.exe.with_file_name(".crosshair-update");
        let (Some(payload), Ok(())) = (found.offer.payload, fs::create_dir_all(&staging)) else {
            return Ok(Outcome::Available(version));
        };
        let result = self
            .engine
            .download_verified_payload(&payload, &staging, "crosshair.exe", |_| {})
            .map_err(|e| e.to_string())
            .and_then(|new| {
                try_out(&new, &version)?;
                replace(&self.exe, &new).map_err(|e| format!("can't replace {}: {e}", self.exe.display()))
            });
        fs::remove_dir_all(&staging).ok();
        result?;
        *installed = Some(version.clone());
        Ok(Outcome::Installed(version))
    }

    /// Starts the executable on disk. The caller ends this process right after.
    pub fn launch(&self, args: &[&str]) -> io::Result<()> {
        Command::new(&self.exe).args(args).spawn().map(drop)
    }
}

/// Runs a downloaded executable once, so one that can't start here never replaces this one.
fn try_out(new: &Path, version: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(new, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    let output = version_of(new).map_err(|e| format!("version {version} won't run: {e}"))?;
    let reported = String::from_utf8_lossy(&output.stdout);
    if reported.trim() == format!("crosshair {version}") {
        Ok(())
    } else {
        Err(format!("version {version} reports itself as {reported:?}"))
    }
}

/// Runs `program --version`.
///
/// Linux refuses to run a file that is open for writing. A program that another thread starts
/// during the download inherits the open file for a moment, so this waits for it to let go.
fn version_of(program: &Path) -> io::Result<Output> {
    let mut tries = 0;
    loop {
        match Command::new(program).arg("--version").output() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Where Windows keeps the old executable until the next start.
fn replaced(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

fn replace(exe: &Path, new: &Path) -> io::Result<()> {
    if !cfg!(windows) {
        return fs::rename(new, exe);
    }
    // Windows won't overwrite a running executable, but lets it be renamed.
    let old = replaced(exe);
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        fs::rename(&old, exe).ok();
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::Cursor;

    use rune_update::packaging::manifest::{
        Ed25519Keypair, ManifestBuildInput, TargetArtifactInput, build_and_sign_manifest, generate_keypair,
        sha256_checksum,
    };
    use rune_update::transport::{HttpRequest, HttpResponse, TransportError};

    use super::*;

    /// A release server with one executable on it.
    struct Release {
        manifest: String,
        payload: Vec<u8>,
    }

    impl Release {
        fn new(version: &str, payload: &str, key: &Ed25519Keypair) -> Self {
            let targets = ["linux-x86_64", "linux-aarch64", "darwin-x86_64", "darwin-aarch64"].map(|target| {
                TargetArtifactInput {
                    target_key: target.into(),
                    url: "crosshair-test".into(),
                    size: payload.len() as u64,
                    checksum: sha256_checksum(payload.as_bytes()),
                    patches: Vec::new(),
                }
            });
            let input = ManifestBuildInput {
                app: "crosshair".into(),
                artifact: "desktop".into(),
                channel: "stable".into(),
                sequence: 1,
                version: version.into(),
                rollout_percent: 100,
                required: false,
                notes: None,
                targets: targets.into(),
            };
            let manifest = build_and_sign_manifest(&input, Some(key.secret_key())).unwrap();
            Self { manifest, payload: payload.into() }
        }
    }

    impl Transport for Release {
        fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            let body = if request.url == MANIFEST { self.manifest.clone().into() } else { self.payload.clone() };
            Ok(HttpResponse { status: 200, headers: Vec::new(), body: Box::new(Cursor::new(body)) })
        }
    }

    fn program(version: &str) -> String {
        format!("#!/bin/sh\necho crosshair {version}\n")
    }

    /// Checks `release` from an install that trusts `key`. Returns the outcome and what is then
    /// on disk, after making sure that nothing else is left there.
    fn update(name: &str, release: Release, key: &Ed25519Keypair) -> (Result<Outcome, String>, String) {
        let dir = std::env::temp_dir().join(format!("crosshair-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("crosshair");
        fs::write(&exe, "old").unwrap();
        let outcome = Updater::new(exe.clone(), key.public_key, Arc::new(release)).unwrap().check();
        let on_disk = fs::read_to_string(&exe).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "leftovers");
        fs::remove_dir_all(&dir).unwrap();
        (outcome, on_disk)
    }

    #[test]
    fn a_newer_signed_release_replaces_the_executable() {
        let key = generate_keypair().unwrap();
        let (outcome, on_disk) = update("newer", Release::new("99.0.0", &program("99.0.0"), &key), &key);
        assert_eq!(outcome, Ok(Outcome::Installed("99.0.0".into())));
        assert_eq!(on_disk, program("99.0.0"));
    }

    #[test]
    fn the_same_or_an_older_release_is_ignored() {
        let key = generate_keypair().unwrap();
        for version in [VERSION, "0.0.1"] {
            let (outcome, on_disk) = update("older", Release::new(version, &program(version), &key), &key);
            assert_eq!((outcome, on_disk.as_str()), (Ok(Outcome::Current), "old"));
        }
    }

    #[test]
    fn a_wrong_signature_a_changed_file_and_a_broken_program_are_refused() {
        let key = generate_keypair().unwrap();
        let forged = Release::new("99.0.0", &program("99.0.0"), &generate_keypair().unwrap());
        let mut changed = Release::new("99.0.0", &program("99.0.0"), &key);
        changed.payload[12] ^= 1;
        let broken = Release::new("99.0.0", &program("98.0.0"), &key);
        for (name, release) in [("forged", forged), ("changed", changed), ("broken", broken)] {
            let (outcome, on_disk) = update(name, release, &key);
            assert!(outcome.is_err(), "{name}: {outcome:?}");
            assert_eq!(on_disk, "old", "{name}");
        }
    }
}
