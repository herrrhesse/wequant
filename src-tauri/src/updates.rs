//! Updates for the page (plan P6, decided 2026-12-13): `update_check` asks the updater's endpoints whether there is a
//! newer version and keeps what it found; `update_download` downloads exactly that version and keeps the package,
//! its progress as the `wq:update` event; `update_install` installs the package kept, after the page has asked the
//! user, unless a background job is running. The download comes before the question and the look at the jobs, since it
//! may take half an hour: the app then closes right after the user's yes, and no job started meanwhile is cut off.
//! When to check and what to tell the user is the page's (frontend/src/update/): at start, once a day while the app
//! stays open, and from 关于.
//!
//! Errors are a code the page words in Chinese and the updater's own message, for the details.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Runtime, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

/// How long a check waits for an endpoint before trying the next one (GitHub may not answer at all where users
/// are, and the mirror comes after it).
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// The download's own limit: the updater would otherwise apply the check's timeout to the whole download, which a
/// slow connection cannot finish in 10 seconds.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The event the download's progress comes as; the capability lets the page listen to any event.
pub const PROGRESS_EVENT: &str = "wq:update";

/// The update the last check found, and the package downloaded: what `update_install` installs.
#[derive(Default)]
pub struct Found(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    update: Option<Update>,
    package: Option<Package>,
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
    fn update(&self, version: &str) -> Result<Update, Failure> {
        let found = self.update.as_ref().filter(|u| u.version == version);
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

/// The download so far: bytes received, of the total when the server says it.
#[derive(Serialize, Clone)]
struct Progress {
    version: String,
    downloaded: u64,
    total: Option<u64>,
}

/// Why the app could not check or install: a code (see [`code`] and the job checks) and the message behind it.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Failure {
    code: &'static str,
    message: String,
}

impl Failure {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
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
        // No endpoint answered at all (offline, a proxy, a timeout).
        Error::Reqwest(_) | Error::Network(_) => "network",
        // The endpoints answered without a release: none published yet (GitHub's 404), or not found there.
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

/// Ask the endpoints for a newer version, waiting at most CHECK_TIMEOUT for each.
async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<Option<Update>, Error> {
    app.updater_builder().timeout(CHECK_TIMEOUT).build()?.check().await
}

/// Download the update's package and check its signature, giving the bytes received and the total as they come.
/// Update::install then installs the package; Windows exits inside it once the installer has started, which starts the
/// new version when it is done.
async fn download(update: &mut Update, on_chunk: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>, Error> {
    let mut on_chunk = on_chunk;
    let mut downloaded = 0u64;
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                on_chunk(downloaded, total);
            },
            || {},
        )
        .await
}

/// `invoke("update_check")`: this version and the newer one found, if any; the update is kept for update_install.
#[tauri::command]
pub async fn update_check<R: Runtime>(app: AppHandle<R>, found: State<'_, Found>) -> Result<Checked, Failure> {
    let update = check(&app).await?;
    let release = update.as_ref().map(|u| Release {
        version: u.version.clone(),
        notes: u.body.clone().unwrap_or_default(),
        date: u.raw_json["pub_date"].as_str().map(str::to_owned),
    });
    let mut kept = found.lock();
    kept.update = update;
    // A package of another version than the one found now is not installed any more.
    kept.package = kept.update.as_ref().and_then(|update| kept.package(update));
    drop(kept);
    Ok(Checked {
        current: app.package_info().version.to_string(),
        os: std::env::consts::OS,
        update: release,
    })
}

/// `invoke("update_download", {version})`: download the version the last check found and keep its package for
/// update_install, the progress as `wq:update`; at once when the package is kept already (the user said no before, or
/// waited for a job). `not_found` when the last check did not find this version (check again).
#[tauri::command]
pub async fn update_download<R: Runtime>(
    app: AppHandle<R>,
    found: State<'_, Found>,
    version: String,
) -> Result<(), Failure> {
    let (mut update, package) = {
        let kept = found.lock();
        let update = kept.update(&version)?;
        let package = kept.package(&update);
        (update, package)
    };
    if package.is_some() {
        return Ok(());
    }
    let bytes = download(&mut update, |downloaded, total| {
        let progress = Progress {
            version: version.clone(),
            downloaded,
            total,
        };
        let _ = app.emit(PROGRESS_EVENT, progress);
    })
    .await?;
    found.lock().package = Some(Package {
        version: update.version,
        signature: update.signature,
        bytes: Arc::new(bytes),
    });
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
    install(&found, &version).await?;
    app.restart()
}

/// Install the package kept of version. Refused while a job is queued or running (`jobs_running`), since the app
/// closes to install: looked at last, so that nothing slow comes between the look and the install. `not_found` when
/// the last check did not find this version, or its package is not kept.
pub async fn install(found: &Found, version: &str) -> Result<(), Failure> {
    let (update, package) = {
        let kept = found.lock();
        let update = kept.update(version)?;
        let package = kept.package(&update);
        (update, package)
    };
    let Some(package) = package else {
        return Err(Failure::new(
            "not_found",
            format!("version {version} is not downloaded"),
        ));
    };
    let jobs = tauri::async_runtime::spawn_blocking(|| wq_service::call("jobs_list", json!({})))
        .await
        .map_err(|e| Failure::new("failed", e.to_string()))?;
    let busy = busy(&jobs)?;
    if busy > 0 {
        return Err(Failure::new("jobs_running", format!("{busy} job(s) queued or running")));
    }
    update.install(package.bytes.as_slice())?;
    Ok(())
}

/// How many jobs jobs_list's answer has queued or running, and `jobs_unknown` when it could not say.
pub fn busy(answer: &Result<Value, Value>) -> Result<usize, Failure> {
    match answer {
        Ok(list) => Ok(list["jobs"].as_array().map_or(0, |jobs| {
            jobs.iter()
                .filter(|job| matches!(job["state"].as_str(), Some("queued" | "running")))
                .count()
        })),
        Err(body) => Err(Failure::new("jobs_unknown", body.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn queued_and_running_jobs_hold_an_install_back() {
        let list = json!({"limit": 1, "jobs": [
            {"id": 1, "state": "succeeded"}, {"id": 2, "state": "running"}, {"id": 3, "state": "queued"},
            {"id": 4, "state": "failed"}, {"id": 5, "state": "cancelled"}
        ]});
        assert_eq!(busy(&Ok(list)), Ok(2));
        assert_eq!(busy(&Ok(json!({"limit": 1, "jobs": []}))), Ok(0));
    }

    #[test]
    fn no_jobs_while_the_app_runs_none() {
        let answer = wq_service::call("jobs_list", json!({}));
        assert_eq!(answer.as_ref().unwrap()["jobs"], json!([]));
        assert_eq!(busy(&answer), Ok(0));
    }

    #[test]
    fn jobs_the_app_cannot_list_hold_an_install_back() {
        let body = json!({"exit": 70, "name": "INTERNAL", "detail": [{"code": "internal"}]});
        assert_eq!(busy(&Err(body)).unwrap_err().code, "jobs_unknown");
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
