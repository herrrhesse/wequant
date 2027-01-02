//! Where updates come from: the mirror in China when the build has one, then GitHub (the updater's `endpoints`, which
//! tools/desktop/ci.py writes). A mirror that is behind, down, slow or broken never keeps an update from the user:
//! - a check asks all sources at once and takes the first in this order that has a newer version;
//! - a download that fails at one source (no connection, an HTTP error, no byte for 30 s, a wrong signature) starts anew
//!   with the same version from the next, and only then is an error;
//! - a source whose download failed comes last from then on, until the app closes.
//!
//! The updater would ask one endpoint after the other and take the first that answers, newer or not, so each source is
//! an updater of its own here. The signature is checked by the updater, for every source.

use std::time::Duration;

use tauri::async_runtime::spawn;
use tauri::{AppHandle, Runtime, Url};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::updates::Failure;

/// How long to wait for a source.
#[derive(Clone, Copy)]
pub struct Limits {
    /// For its latest.json.
    check: Duration,
    /// For the next bytes of a download.
    stall: Duration,
    /// For a whole download: the updater would otherwise apply the check's limit to it, which a slow connection cannot
    /// keep.
    download: Duration,
}

const LIMITS: Limits = Limits {
    check: Duration::from_secs(10),
    stall: Duration::from_secs(30),
    download: Duration::from_secs(30 * 60),
};

/// A newer version, and the source that has it.
#[derive(Clone)]
pub struct Offer {
    pub source: Url,
    pub update: Update,
}

/// A download so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received {
    pub bytes: u64,
    /// Of this many, when the server says it.
    pub total: Option<u64>,
    /// An earlier source failed, and the download began anew.
    pub again: bool,
}

pub struct Sources<R: Runtime> {
    app: AppHandle<R>,
    order: Vec<Url>,
    limits: Limits,
}

impl<R: Runtime> Sources<R> {
    /// The sources the app was built with; those in `failed` after the others.
    pub fn of(app: &AppHandle<R>, failed: &[Url]) -> Self {
        let updater = app.config().plugins.0.get("updater");
        let endpoints = updater.and_then(|u| serde_json::from_value(u["endpoints"].clone()).ok());
        let mut order: Vec<Url> = endpoints.unwrap_or_default();
        order.sort_by_key(|source| failed.contains(source));
        Sources {
            app: app.clone(),
            order,
            limits: LIMITS,
        }
    }

    /// The newer version of the first source that has one; None when there is none and a source said so.
    pub async fn check(&self) -> Result<Option<Offer>, Failure> {
        let answers: Vec<_> = (self.order.iter())
            .map(|source| (source, spawn(ask(self.app.clone(), source.clone(), self.limits))))
            .collect();
        let mut failures = Vec::new();
        for (source, answer) in answers {
            match answer.await {
                Ok(Ok(Some(offer))) => return Ok(Some(offer)),
                Ok(Ok(None)) => {}
                Ok(Err(error)) => failures.push(failed(source, error)),
                Err(stopped) => failures.push(failed(source, Error::Network(stopped.to_string()))),
            }
        }
        if failures.len() < self.order.len() {
            return Ok(None);
        }
        Err(all(failures))
    }

    /// The package of the version offered, from its source or else from the next that has this version, and the offer it
    /// was taken from. The sources that failed are added to `failed`.
    pub async fn download(
        &self,
        offer: Offer,
        failed_at: &mut Vec<Url>,
        mut on_bytes: impl FnMut(Received),
    ) -> Result<(Offer, Vec<u8>), Failure> {
        let version = offer.update.version.clone();
        let others = self.order.iter().filter(|source| **source != offer.source);
        let mut failures = Vec::new();
        for (tried, source) in std::iter::once(&offer.source).chain(others).enumerate() {
            let again = tried > 0;
            let found = if again {
                on_bytes(Received {
                    bytes: 0,
                    total: None,
                    again,
                });
                ask(self.app.clone(), source.clone(), self.limits).await
            } else {
                Ok(Some(offer.clone()))
            };
            let failure = match found {
                Ok(Some(found)) if found.update.version == version => {
                    match self.fetch(&found, again, &mut on_bytes).await {
                        Ok(package) => return Ok((found, package)),
                        Err(error) => failed(source, error),
                    }
                }
                // Not the version the user said yes to: the next check finds it, since this source now comes first.
                Ok(Some(other)) => {
                    let message = format!("has version {} instead of {version}", other.update.version);
                    failures.push(Failure::new("not_found", at(source, &message)));
                    continue;
                }
                Ok(None) => continue, // it is behind: what failed is the other source
                Err(error) => failed(source, error),
            };
            failures.push(failure);
            failed_at.push(source.clone());
        }
        Err(all(failures))
    }

    /// The package of this offer, its signature checked.
    async fn fetch(&self, offer: &Offer, again: bool, on_bytes: &mut impl FnMut(Received)) -> Result<Vec<u8>, Error> {
        let mut update = offer.update.clone();
        update.timeout = Some(self.limits.download);
        let mut bytes = 0;
        let on_chunk = |chunk: usize, total| {
            bytes += chunk as u64;
            on_bytes(Received { bytes, total, again });
        };
        update.download(on_chunk, || {}).await
    }
}

/// The newer version this source has, if any.
async fn ask<R: Runtime>(app: AppHandle<R>, source: Url, limits: Limits) -> Result<Option<Offer>, Error> {
    let updater = app
        .updater_builder()
        .endpoints(vec![source.clone()])?
        .timeout(limits.check)
        .configure_client(move |client| client.read_timeout(limits.stall))
        .build()?;
    Ok(updater.check().await?.map(|update| Offer { source, update }))
}

fn at(source: &Url, message: &str) -> String {
    format!("{}: {message}", source.host_str().unwrap_or_default())
}

fn failed(source: &Url, error: Error) -> Failure {
    Failure::new(crate::updates::code(&error), at(source, &error.to_string()))
}

/// What failed at every source asked: the last one's code (GitHub's, unless it failed before) and all their messages.
fn all(failures: Vec<Failure>) -> Failure {
    let Some(last) = failures.last() else {
        return Error::EmptyEndpoints.into();
    };
    let messages: Vec<&str> = failures.iter().map(|f| f.message.as_str()).collect();
    Failure::new(last.code, messages.join("; "))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Instant;

    use serde_json::json;
    use tauri::App;
    use tauri::async_runtime::block_on;
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

    use super::*;

    /// A throwaway key's public half, and its signature of PACKAGE as version 0.2.0 (cargo tauri signer).
    const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDZBMUM1M0UwQ0MwNEMyRUQKUldUdHdnVE00Rk1jYXJVb0RCOFlVWVYrWC95RUZCMG83SS9JYytlaVhqbzZPWEtIUnhSLytWcDYK";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUdHdnVE00Rk1jYXVPaElkcEFEaHpmTEhxSEZnd1RxaWlLZVdQb1hXdjd6YlpQeUMwOGYzOElURjJQUXlLTnJZeXpPT0RKUmNyd2N3NkZSR0k2a2RxYTN4T2YyQXJIU1FzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4OTI0OTQyCWZpbGU6cGtnCXZlcnNpb246MC4yLjAKNytKV1BBeGJjdWhrNHRLblM5Q3JkMG9UN3ZWcjArNlVRUXl6dDJxdnRsZnJweG9JZ2ZGb1VTUU9oNG1NUGN4VjVSWE0raHhrM0JRQUpwTnd1RC9VQ1E9PQo=";
    const PACKAGE: &[u8] = b"the new version";

    /// What a source does when asked for its package.
    #[derive(Clone, Copy)]
    enum Gives {
        Package,
        /// Other bytes, as if changed on the way.
        Changed,
        /// The first bytes, then nothing more.
        Stalls,
        NotFound,
    }

    /// A source on this computer that announces `version` (the app is 0.1.0); None: it takes the connection and never
    /// answers.
    fn source(version: Option<&'static str>, gives: Gives) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let platform = json!({ "url": format!("{at}/package"), "signature": SIGNATURE });
        let platforms = json!({ "linux-x86_64": platform, "windows-x86_64": platform });
        let latest = json!({ "version": version, "notes": "", "platforms": platforms }).to_string();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, latest) = (stream.unwrap(), latest.clone());
                thread::spawn(move || {
                    let mut request = [0; 4096];
                    let length = stream.read(&mut request).unwrap();
                    let package = request[..length].starts_with(b"GET /package");
                    let (status, body, sent) = match (package, gives) {
                        (false, _) => ("200 OK", latest.as_bytes(), latest.len()),
                        (true, Gives::Package) => ("200 OK", PACKAGE, PACKAGE.len()),
                        (true, Gives::Changed) => ("200 OK", &b"the old version"[..], PACKAGE.len()),
                        (true, Gives::Stalls) => ("200 OK", PACKAGE, 4),
                        (true, Gives::NotFound) => ("404 Not Found", &b""[..], 0),
                    };
                    if version.is_some() {
                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        stream.write_all(head.as_bytes()).unwrap();
                        stream.write_all(&body[..sent]).unwrap();
                    }
                    if version.is_none() || sent < body.len() {
                        let _ = stream.read(&mut request); // until the app gives up
                    }
                });
            }
        });
        at.parse().unwrap()
    }

    /// A source that is down.
    fn down() -> Url {
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        format!("http://{free}").parse().unwrap()
    }

    fn app(sources: &[&Url]) -> App<MockRuntime> {
        let mut context = mock_context(noop_assets());
        let updater = json!({ "pubkey": PUBKEY, "endpoints": sources, "requireSignedVersion": true });
        context.config_mut().plugins.0.insert("updater".into(), updater);
        let updater = tauri_plugin_updater::Builder::new().build();
        mock_builder().plugin(updater).build(context).unwrap()
    }

    /// The app's sources, with limits a test can wait for.
    fn sources(app: &App<MockRuntime>, failed: &[Url]) -> Sources<MockRuntime> {
        let limits = Limits {
            check: Duration::from_secs(4),
            stall: Duration::from_secs(3),
            download: Duration::from_secs(20),
        };
        Sources {
            limits,
            ..Sources::of(app.handle(), failed)
        }
    }

    /// The version a check of these sources finds, and at which.
    fn found(order: &[&Url]) -> Result<Option<(String, Url)>, Failure> {
        let app = app(order);
        let offer = block_on(sources(&app, &[]).check())?;
        Ok(offer.map(|offer| (offer.update.version, offer.source)))
    }

    type Downloaded = (Result<(Url, Vec<u8>), Failure>, Vec<Url>, Vec<Received>);

    /// A check of these sources, then the download of what it found: the package and its source, the sources that
    /// failed, and the progress.
    fn downloaded(order: &[&Url]) -> Downloaded {
        let app = app(order);
        let sources = sources(&app, &[]);
        let (mut failed, mut progress) = (Vec::new(), Vec::new());
        let done = block_on(async {
            let offer = sources.check().await.unwrap().unwrap();
            sources.download(offer, &mut failed, |now| progress.push(now)).await
        });
        (done.map(|(offer, bytes)| (offer.source, bytes)), failed, progress)
    }

    fn two(source: &Url) -> Result<Option<(String, Url)>, Failure> {
        Ok(Some(("0.2.0".into(), source.clone())))
    }

    #[test]
    fn a_newer_version_on_the_mirror_does_not_wait_for_github() {
        let (mirror, github) = (source(Some("0.2.0"), Gives::Package), source(None, Gives::Package));
        let start = Instant::now();
        assert_eq!(found(&[&mirror, &github]), two(&mirror));
        assert!(start.elapsed() < Duration::from_secs(2), "waited for GitHub");
    }

    #[test]
    fn the_mirror_gives_the_version_both_have() {
        let (mirror, github) = (
            source(Some("0.2.0"), Gives::Package),
            source(Some("0.2.0"), Gives::Package),
        );
        assert_eq!(found(&[&mirror, &github]), two(&mirror));
    }

    #[test]
    fn a_mirror_that_is_behind_down_or_silent_does_not_hide_githubs_newer_version() {
        let github = source(Some("0.2.0"), Gives::Package);
        for mirror in [
            source(Some("0.1.0"), Gives::Package),
            down(),
            source(None, Gives::Package),
        ] {
            assert_eq!(found(&[&mirror, &github]), two(&github));
        }
    }

    #[test]
    fn the_app_is_up_to_date_when_one_source_says_so_and_the_other_is_down() {
        let current = source(Some("0.1.0"), Gives::Package);
        assert_eq!(found(&[&current, &down()]), Ok(None));
        assert_eq!(found(&[&down(), &current]), Ok(None));
    }

    #[test]
    fn a_check_fails_when_every_source_does_and_asks_them_at_once() {
        let silent = || source(None, Gives::Package); // given up after 3 s
        let start = Instant::now();
        let failure = found(&[&silent(), &silent()]).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5), "asked one after the other");
        assert_eq!(failure.code, "network");
        assert_eq!(failure.message.matches("127.0.0.1: ").count(), 2, "{}", failure.message);
    }

    #[test]
    fn a_download_that_fails_at_the_mirror_begins_anew_at_github() {
        let github = source(Some("0.2.0"), Gives::Package);
        for gives in [Gives::Stalls, Gives::NotFound, Gives::Changed] {
            let mirror = source(Some("0.2.0"), gives);
            let (done, failed, progress) = downloaded(&[&mirror, &github]);
            assert_eq!(done, Ok((github.clone(), PACKAGE.to_vec())));
            assert_eq!(failed, [mirror]);
            let (first, second): (Vec<Received>, Vec<Received>) = progress.iter().partition(|now| !now.again);
            assert!(
                progress.starts_with(&first),
                "the page is told before the bytes count from 0 again"
            );
            assert_eq!((second[0].bytes, second[0].total), (0, None));
            assert_eq!(second.last().unwrap().bytes, PACKAGE.len() as u64);
        }
    }

    #[test]
    fn a_download_fails_when_every_source_does_and_nothing_unsigned_is_kept() {
        let (mirror, github) = (
            source(Some("0.2.0"), Gives::NotFound),
            source(Some("0.2.0"), Gives::Changed),
        );
        let (done, failed, _) = downloaded(&[&mirror, &github]);
        let failure = done.unwrap_err();
        assert_eq!(failure.code, "signature");
        assert!(failure.message.contains("404"), "{}", failure.message);
        assert_eq!(failed, [mirror, github]);
    }

    /// The mirror is a version behind and its package is gone: GitHub's newer version is found by the next check.
    #[test]
    fn after_a_failed_download_the_next_check_asks_the_other_source_first() {
        let (mirror, github) = (
            source(Some("0.2.0"), Gives::NotFound),
            source(Some("0.3.0"), Gives::Package),
        );
        let (done, failed, _) = downloaded(&[&mirror, &github]);
        assert_eq!(done.unwrap_err().code, "not_found");
        let app = app(&[&mirror, &github]);
        let offer = block_on(sources(&app, &failed).check()).unwrap().unwrap();
        assert_eq!((offer.update.version.as_str(), &offer.source), ("0.3.0", &github));
    }
}
