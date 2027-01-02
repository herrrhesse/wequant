//! Updates for the page (plan P6, decided 2026-12-13): `update_check` asks the updater's sources (src/sources.rs: the
//! mirror, if the build has one, and GitHub) whether there is a newer version and keeps what it found;
//! `update_download` downloads exactly that version and keeps the package, its progress as the `wq:update` event;
//! `update_install` installs the package kept, after the page has asked the user, unless a background job is running.
//! The download comes before the question and the look at the jobs, since it may take half an hour: the app then closes
//! right after the user's yes, and no job started meanwhile is cut off.
//! When to check and what to tell the user is the page's (frontend/src/update/): at start, once a day while the app
//! stays open, and from 关于.
//!
//! Errors are a code the page words in Chinese and the updater's own message, for the details.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State, Url};
use tauri_plugin_updater::{Error, Update};
use wq_service::jobs::Queue;

use crate::jobs::Jobs;
use crate::sources::{Offer, Received, Sources};

/// The event the download's progress comes as; the capability lets the page listen to any event.
pub const PROGRESS_EVENT: &str = "wq:update";

/// The update the last check found, and the package downloaded: what `update_install` installs.
#[derive(Default)]
pub struct Found(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    offer: Option<Offer>,
    package: Option<Package>,
    /// The sources whose download failed since the app started.
    failed: Vec<Url>,
}

impl Found {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A package downloaded, its signature checked: of which version, and signed how (a version published again has
/// another signature).
#[derive(Clone)]
struct Package {
    version: String,
    signature: String,
    bytes: Arc<Vec<u8>>,
}

impl Package {
    /// Whether this is the package latest.json announces as version, signed so.
    fn is_of(&self, version: &str, signature: &str) -> bool {
        self.version == version && self.signature == signature
    }
}

impl Kept {
    /// The update found, when it is version; else `not_found`.
    fn offer(&self, version: &str) -> Result<Offer, Failure> {
        let found = self.offer.as_ref().filter(|o| o.update.version == version);
        found
            .cloned()
            .ok_or_else(|| Failure::new("not_found", format!("the last check did not find version {version}")))
    }

    /// The package of update, when it is the one downloaded.
    fn package(&self, update: &Update) -> Option<Package> {
        let kept = self.package.as_ref();
        kept.filter(|p| p.is_of(&update.version, &update.signature)).cloned()
    }
}

/// What a check says: this app's version, its operating system (for the page's words about installing) and the
/// newer version found, if any.
#[derive(Serialize)]
pub struct Checked {
    current: String,
    os: &'static str,
    pub(crate) update: Option<Release>,
}

/// A newer version as latest.json announces it.
#[derive(Serialize)]
pub struct Release {
    pub(crate) version: String,
    /// latest.json's notes, "" when it has none.
    notes: String,
    /// latest.json's pub_date (RFC 3339), when it has one.
    date: Option<String>,
}

/// The download so far: bytes received, of the total when the server says it, and whether it began anew because an
/// earlier source failed.
#[derive(Serialize, Clone)]
struct Progress {
    version: String,
    downloaded: u64,
    total: Option<u64>,
    again: bool,
}

/// Why the app could not check or install: a code (see [`code`] and [`without_jobs`]) and the message behind it.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Failure {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

impl Failure {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Failure {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Failure::new(code(&error), error.to_string())
    }
}

/// The page's code for an updater error.
pub fn code(error: &Error) -> &'static str {
    match error {
        // The source did not answer at all (offline, a proxy, a timeout).
        Error::Reqwest(_) | Error::Network(_) => "network",
        // It answered without a release: none published yet (GitHub's 404), or not found there.
        Error::ReleaseNotFound | Error::EmptyEndpoints => "no_release",
        // latest.json has no package for this install format.
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => "no_package",
        Error::Semver(_)
        | Error::Serialization(_)
        | Error::UrlParse(_)
        | Error::FormatDate
        | Error::InvalidUpdaterFormat => "invalid",
        // The package is not signed by the app's key for the version announced: never installed.
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => "signature",
        // Linux: the system did not let the package be installed (the password dialog closed, no way to ask).
        Error::AuthenticationFailed | Error::DebInstallFailed | Error::PackageInstallFailed => "install_refused",
        _ => "failed",
    }
}

/// `invoke("update_check")`: this version and the newer one found, if any; the update is kept for update_install.
#[tauri::command]
pub async fn update_check<R: Runtime>(app: AppHandle<R>, found: State<'_, Found>) -> Result<Checked, Failure> {
    let failed = found.lock().failed.clone();
    let offer = Sources::of(&app, &failed).check().await?;
    let release = offer.as_ref().map(|Offer { update, .. }| Release {
        version: update.version.clone(),
        notes: update.body.clone().unwrap_or_default(),
        date: update.raw_json["pub_date"].as_str().map(str::to_owned),
    });
    let mut kept = found.lock();
    kept.offer = offer;
    // A package of another version than the one found now is not installed any more.
    kept.package = kept.offer.as_ref().and_then(|offer| kept.package(&offer.update));
    drop(kept);
    Ok(Checked {
        current: app.package_info().version.to_string(),
        os: std::env::consts::OS,
        update: release,
    })
}

/// `invoke("update_download", {version})`: download the version the last check found, from another source if the one it
/// was found at fails, and keep its package for update_install, the progress as `wq:update`; at once when the package
/// is kept already (the user said no before, or waited for a job). `not_found` when the last check did not find this
/// version (check again).
#[tauri::command]
pub async fn update_download<R: Runtime>(
    app: AppHandle<R>,
    found: State<'_, Found>,
    version: String,
) -> Result<(), Failure> {
    let (offer, package, mut failed) = {
        let kept = found.lock();
        let offer = kept.offer(&version)?;
        let package = kept.package(&offer.update);
        (offer, package, kept.failed.clone())
    };
    if package.is_some() {
        return Ok(());
    }
    let sources = Sources::of(&app, &failed);
    let on_bytes = |received: Received| {
        let progress = Progress {
            version: version.clone(),
            downloaded: received.bytes,
            total: received.total,
            again: received.again,
        };
        let _ = app.emit(PROGRESS_EVENT, progress);
    };
    let downloaded = sources.download(offer, &mut failed, on_bytes).await;
    let mut kept = found.lock();
    kept.failed = failed;
    let (offer, bytes) = downloaded?;
    kept.package = Some(Package {
        version: offer.update.version.clone(),
        signature: offer.update.signature.clone(),
        bytes: Arc::new(bytes),
    });
    // It may come from another source than the one found, and is installed as that one's.
    if kept.offer(&version).is_ok() {
        kept.offer = Some(offer);
    }
    Ok(())
}

/// `invoke("update_install", {version})`: install the package update_download kept, which the user agreed to, then
/// start the new version (Windows: the installer does).
#[tauri::command]
pub async fn update_install<R: Runtime>(
    app: AppHandle<R>,
    found: State<'_, Found>,
    version: String,
) -> Result<(), Failure> {
    install(&app, &found, &version)?;
    app.restart()
}

/// Install the package kept of version, while no job is queued or running and none can start ([`without_jobs`]), since
/// the app closes to install. `not_found` when the last check did not find this version, or its package is not kept.
pub fn install<R: Runtime>(app: &AppHandle<R>, found: &Found, version: &str) -> Result<(), Failure> {
    let (update, package) = {
        let kept = found.lock();
        let update = kept.offer(version)?.update;
        let package = kept.package(&update);
        (update, package)
    };
    let Some(package) = package else {
        return Err(Failure::new(
            "not_found",
            format!("version {version} is not downloaded"),
        ));
    };
    let queue = app.try_state::<Arc<Queue>>();
    let jobs = queue.as_ref().map(|queue| &***queue as &dyn Jobs);
    without_jobs(jobs, || Ok(update.install(package.bytes.as_slice())?))
}

/// Runs install with the queue closed, so that no job is cut off: refused while one is queued or running
/// (`jobs_running`). The queue takes jobs again when install failed. This WeQuant's own jobs are all there are to ask of:
/// it is open once (lib.rs).
fn without_jobs(jobs: Option<&dyn Jobs>, install: impl FnOnce() -> Result<(), Failure>) -> Result<(), Failure> {
    let Some(jobs) = jobs else {
        return install(); // an app without a settings folder runs no jobs
    };
    if !jobs.close_if_idle() {
        let message = format!("{} job(s) queued or running", jobs.unfinished().len());
        return Err(Failure::new("jobs_running", message));
    }
    install().inspect_err(|_| jobs.reopen())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::fake::Fake;

    #[test]
    fn a_package_is_only_of_its_own_version_and_signature() {
        let package = Package {
            version: "0.2.0".into(),
            signature: "a".into(),
            bytes: Arc::new(vec![1]),
        };
        assert!(package.is_of("0.2.0", "a"));
        assert!(!package.is_of("0.3.0", "a"));
        assert!(!package.is_of("0.2.0", "b"), "the version published again");
    }

    #[test]
    fn a_job_holds_an_install_back() {
        let queue = Fake::of(&["data_backfill", "backtest"]);
        let refused = without_jobs(Some(&queue), || panic!("installed all the same"));
        let two = Failure::new("jobs_running", "2 job(s) queued or running");
        assert_eq!(refused, Err(two));
        assert_eq!(queue.done(), ["close_if_idle"]);
    }

    #[test]
    fn no_job_starts_while_an_update_is_installed() {
        let queue = Fake::of(&[]);
        let installed = without_jobs(Some(&queue), || {
            queue.done.lock().unwrap().push("install");
            Ok(())
        });
        assert_eq!(installed, Ok(()));
        assert_eq!(queue.done(), ["close_if_idle", "install"]);
    }

    #[test]
    fn jobs_start_again_when_an_update_was_not_installed() {
        let queue = Fake::of(&[]);
        let refused = || Failure::new("install_refused", "the password dialog was closed");
        assert_eq!(without_jobs(Some(&queue), || Err(refused())), Err(refused()));
        assert_eq!(queue.done(), ["close_if_idle", "reopen"]);
    }

    #[test]
    fn updater_errors_have_the_pages_codes() {
        assert_eq!(code(&Error::ReleaseNotFound), "no_release");
        assert_eq!(code(&Error::Network("offline".into())), "network");
        assert_eq!(code(&Error::TargetNotFound("linux-x86_64-deb".into())), "no_package");
        assert_eq!(code(&Error::MissingSignedVersion), "signature");
        assert_eq!(code(&Error::PackageInstallFailed), "install_refused");
        assert_eq!(code(&Error::TempDirNotFound), "failed");
        let failure = Failure::from(Error::ReleaseNotFound);
        assert_eq!(failure.message, Error::ReleaseNotFound.to_string());
    }
}
