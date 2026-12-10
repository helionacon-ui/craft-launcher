//! The Android backend: what the browser build does, with threads and `ureq` in place of
//! `fetch`.
//!
//! Android has no way for an app to install another one silently, so this backend does not
//! manage apps ([`Capabilities::manage_apps`] is off): the UI lists each Craft App with its latest
//! release and, where the release ships an Android build (`<app>-<version>-android-<arch>.apk`),
//! offers it as the download. Opening that link hands the APK to the system, which downloads it
//! and asks the person to install it.
//!
//! Everything here is plain Rust, so it builds and is tested on the desktop too.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use artcraft_launcher_core::details::{AppDetails, MAX_SCREENSHOT_BYTES, looks_like_jpeg};
use artcraft_launcher_core::hosted_catalog::{
    CATALOG_URL, MAX_CATALOG_BYTES, MAX_ICON_BYTES, MAX_SIGNATURE_BYTES, SIGNATURE_URL, VerifiedCatalog, valid_icon,
};
use artcraft_launcher_core::protocol::{Backend, Capabilities, Command, Event, LatestRelease, Origin, Source};
use artcraft_launcher_core::{Platform, catalog, release, version};

/// Releases per page of the pre-release lookup, as in the browser build.
const PRERELEASE_PAGE: usize = 30;

/// Where the Android builds of Craft Apps are published while their own repositories have none:
/// the `android-<version>` release (marked latest) of each app's Android fork, whose
/// `.github/workflows/android.yml` builds `<app>-<version>-android-<arch>.apk`.
pub const ANDROID_BUILDS: &[(&str, &str)] =
    &[("pdfcraft", "helionacon-ui/pdfcraft"), ("lightcraft", "helionacon-ui/lightcraft"), ("solidcraft", "helionacon-ui/solidcraft")];

/// The repository that publishes `app`'s Android build, if it is not the app's own.
pub fn android_repo(app: &str) -> Option<&'static str> {
    ANDROID_BUILDS.iter().find(|(id, _)| *id == app).map(|(_, repo)| *repo)
}

/// Events waiting for the UI, shared with the worker threads.
type Events = Arc<Mutex<Vec<Event>>>;

/// Wakes the UI when a worker has something new (egui's `request_repaint`).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct AndroidBackend {
    events: Events,
    wake: Wake,
    platform: Option<Platform>,
    checking: Arc<AtomicBool>,
    prereleases: bool,
    /// Apps whose details pictures are on their way.
    pictures_busy: Arc<Mutex<HashSet<&'static str>>>,
    /// The app's own files folder (`Context.getFilesDir()`): the signed catalog is kept here.
    data_dir: Option<PathBuf>,
}

impl AndroidBackend {
    pub fn new(wake: Wake, data_dir: Option<PathBuf>) -> Self {
        Self {
            events: Arc::default(),
            wake,
            platform: Platform::current(),
            checking: Arc::default(),
            prereleases: false,
            pictures_busy: Arc::default(),
            data_dir,
        }
    }

    /// For tests and the desktop preview: pretend to be a given device.
    pub fn with_platform(mut self, platform: Option<Platform>) -> Self {
        self.platform = platform;
        self
    }

    fn push(events: &Events, wake: &Wake, event: Event) {
        if let Ok(mut queue) = events.lock() {
            queue.push(event);
        }
        wake();
    }

    fn check(&self) {
        if self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        let (events, wake, checking, pre, data_dir) =
            (self.events.clone(), self.wake.clone(), self.checking.clone(), self.prereleases, self.data_dir.clone());
        spawn("release-check", move || {
            let agent = agent();
            Self::push(&events, &wake, Event::CheckStarted);
            refresh_catalog(&agent, data_dir.as_deref());
            Self::push(&events, &wake, Event::CatalogUpdated);
            let mut limited = None;
            for app in artcraft_launcher_core::hosted_catalog::apps() {
                // An app with an Android build elsewhere: that release, the one with the APK.
                if let Some(repo) = android_repo(app.id)
                    && let Ok(LatestRelease::Found(r)) = latest(&agent, &release::ReleaseQuery::for_app(app, repo), false)
                {
                    Self::push(&events, &wake, Event::Latest { app: app.id.to_string(), latest: LatestRelease::Found(r), from: Origin::GitHub });
                    continue;
                }
                let query = release::ReleaseQuery::for_app(app, app.repo);
                let mut found = latest(&agent, &query, pre);
                // No release under `repo`: its former name may have one (storytold/craft-launcher#1593).
                if let (Ok(LatestRelease::None), Some(former)) = (&found, query.former()) {
                    found = latest(&agent, &former, pre);
                }
                if let Err(Some(reset)) = &found {
                    limited = Some(*reset);
                }
                let found = found.unwrap_or_else(|e| {
                    LatestRelease::Failed(if e.is_some() { "GitHub's hourly limit was reached".into() } else { "couldn't reach GitHub".into() })
                });
                Self::push(&events, &wake, Event::Latest { app: app.id.to_string(), latest: found, from: Origin::GitHub });
            }
            if let Ok(LatestRelease::Found(r)) = latest(&agent, &release::ReleaseQuery::for_app(&catalog::LAUNCHER, catalog::LAUNCHER_REPO), false)
                && let (Some(l), Some(c)) = (r.version.as_ref(), version::parse(env!("CARGO_PKG_VERSION")))
                && version::is_newer(l, &c)
            {
                Self::push(&events, &wake, Event::LauncherUpdate(r));
            }
            Self::push(&events, &wake, Event::CheckFinished { at: unix_now(), source: Source::GitHubApi, rate_limited_until: limited });
            checking.store(false, Ordering::SeqCst);
        });
    }

    fn fetch_screenshots(&self, app: &str) {
        let Some(details) = AppDetails::by_id(app) else { return };
        if let Ok(mut busy) = self.pictures_busy.lock()
            && !busy.insert(details.id)
        {
            return;
        }
        let (events, wake, busy) = (self.events.clone(), self.wake.clone(), self.pictures_busy.clone());
        spawn("screenshots", move || {
            let agent = agent();
            // Once the network has failed the rest would fail the same way: say so at once.
            let mut offline: Option<String> = None;
            for shot in details.shots {
                let result = match (&offline, details.screenshot_url(shot.key)) {
                    (Some(why), _) => Err(why.clone()),
                    (None, Some(url)) => picture_or_fallback(&agent, details, shot.key, &url).map_err(|failure| match failure {
                        PictureError::Network(why) => {
                            offline = Some(why.clone());
                            why
                        }
                        PictureError::Picture(why) => why,
                    }),
                    (None, None) => Err("this page has no such picture".to_string()),
                };
                Self::push(&events, &wake, Event::Screenshot { app: details.id.to_string(), key: shot.key.to_string(), result });
            }
            if let Ok(mut busy) = busy.lock() {
                busy.remove(details.id);
            }
        });
    }
}

impl Backend for AndroidBackend {
    fn send(&mut self, command: Command) {
        match command {
            Command::CheckForUpdates { .. } => self.check(),
            Command::FetchScreenshots { app } => self.fetch_screenshots(&app),
            Command::Configure(o) => {
                let changed = o.prereleases != self.prereleases;
                self.prereleases = o.prereleases;
                if changed {
                    self.check();
                }
            }
            _ => {}
        }
    }

    fn poll(&mut self) -> Vec<Event> {
        self.events.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { manage_apps: false, reveal_label: "", self_update: false, desktop_shortcuts: false }
    }

    fn platform(&self) -> Option<Platform> {
        self.platform
    }

    fn now(&self) -> i64 {
        unix_now()
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.to_string()).spawn(work) {
        log::error!("couldn't start the {name} thread: {e}");
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(concat!("ArtCraft-Launcher-Android/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// GET `url` and read at most `max` bytes. `Ok((status, body))`; the body is empty unless 200.
fn get(agent: &ureq::Agent, url: &str, accept: Option<&str>, max: usize) -> Result<(u16, Vec<u8>, Option<i64>), String> {
    let mut request = agent.get(url);
    if let Some(accept) = accept {
        request = request.header("Accept", accept);
    }
    let mut response = request.call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let reset = response.headers().get("x-ratelimit-reset").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    if status != 200 {
        return Ok((status, Vec::new(), reset));
    }
    let body = response.body_mut().with_config().limit(max as u64 + 1).read_to_vec().map_err(|e| e.to_string())?;
    if body.len() > max {
        return Err(format!("{url} sent more than {max} bytes"));
    }
    Ok((status, body, reset))
}

/// The body of one GitHub answer, or `None` when the repository has no such release (404).
/// `Err(Some(reset))` when rate-limited, `Err(None)` on other failures.
fn release_answer(agent: &ureq::Agent, url: &str) -> Result<Option<String>, Option<i64>> {
    const MAX_RELEASE_BYTES: usize = 8 << 20;
    let (status, body, reset) = get(agent, url, Some("application/vnd.github+json"), MAX_RELEASE_BYTES).map_err(|_| None)?;
    match status {
        200 => String::from_utf8(body).map(Some).map_err(|_| None),
        404 => Ok(None),
        403 | 429 => Err(Some(reset.unwrap_or(0))),
        _ => Err(None),
    }
}

fn page_items(text: &str) -> Result<usize, Option<i64>> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| None)?;
    value.as_array().map(Vec::len).ok_or(None)
}

/// What a missing release page means: no releases when the first page is missing, an unfinished
/// lookup when a later page disappears (as in the browser build).
fn missing_page(page: usize) -> Result<LatestRelease, Option<i64>> {
    if page == 1 { Ok(LatestRelease::None) } else { Err(None) }
}

/// The latest release; `Err(Some(reset))` when rate-limited, `Err(None)` on other failures.
fn latest(agent: &ureq::Agent, query: &release::ReleaseQuery, prereleases: bool) -> Result<LatestRelease, Option<i64>> {
    let repo = query.repo.as_str();
    if !prereleases {
        let Some(text) = release_answer(agent, &format!("https://api.github.com/repos/{repo}/releases/latest"))? else {
            return Ok(LatestRelease::None);
        };
        let found = release::parse_github_release(&text, repo).map_err(|_| None)?;
        if !release::ordinary_release_allowed(&found) {
            return Err(None);
        }
        return Ok(LatestRelease::Found(found));
    }
    for page in 1..=release::ORDINARY_PAGES {
        let url = format!("https://api.github.com/repos/{repo}/releases?per_page={PRERELEASE_PAGE}&page={page}");
        let Some(text) = release_answer(agent, &url)? else {
            return missing_page(page);
        };
        if let Some(found) = release::parse_github_release_list(&text, repo, true).map_err(|_| None)? {
            if !release::ordinary_release_allowed(&found) {
                return Err(None);
            }
            return Ok(LatestRelease::Found(found));
        }
        if page_items(&text)? < PRERELEASE_PAGE {
            return Ok(LatestRelease::None);
        }
    }
    Err(None)
}

/// Refreshes the signed catalog once per check: the newest from getartcraft.com, else the last
/// verified copy kept in the app's files, else the catalog compiled in. Every copy is verified
/// against the launcher's public key before it is used.
fn refresh_catalog(agent: &ureq::Agent, data_dir: Option<&std::path::Path>) {
    let saved = data_dir.map(|d| (d.join("launcher-catalog.toml"), d.join("launcher-catalog.toml.sig")));
    let remote = get(agent, CATALOG_URL, None, MAX_CATALOG_BYTES)
        .and_then(|(s, toml, _)| if s == 200 { Ok(toml) } else { Err(format!("catalog: HTTP {s}")) })
        .and_then(|toml| get(agent, SIGNATURE_URL, None, MAX_SIGNATURE_BYTES).map(|(s, sig, _)| (s, toml, sig)))
        .and_then(|(s, toml, sig)| if s == 200 { Ok((toml, sig)) } else { Err(format!("signature: HTTP {s}")) });
    let verified = match remote {
        Ok((toml, sig)) => match VerifiedCatalog::verify(&toml, &sig) {
            Ok(verified) => {
                if let Some((t, s)) = &saved {
                    let _ = std::fs::write(t, &toml);
                    let _ = std::fs::write(s, &sig);
                }
                Some(verified)
            }
            Err(why) => {
                log::warn!("hosted catalog rejected: {why}");
                None
            }
        },
        Err(why) => {
            log::warn!("hosted catalog unavailable: {why}");
            None
        }
    }
    .or_else(|| {
        let (t, s) = saved.as_ref()?;
        VerifiedCatalog::verify(&std::fs::read(t).ok()?, &std::fs::read(s).ok()?).ok()
    });
    let Some(catalog) = verified else { return };
    let mut icons = std::collections::HashMap::new();
    for (id, url, digest) in catalog.icons() {
        if catalog::app_icon_png(id).is_some_and(|b| valid_icon(b, digest)) {
            continue;
        }
        match get(agent, url, None, MAX_ICON_BYTES) {
            Ok((200, bytes, _)) if valid_icon(&bytes, digest) => {
                icons.insert(id.to_string(), bytes);
            }
            Ok(_) => {}
            Err(_) => break, // Offline: don't wait one timeout per icon.
        }
    }
    catalog.activate(icons);
}

enum PictureError {
    Picture(String),
    Network(String),
}

fn picture_or_fallback(agent: &ureq::Agent, details: &AppDetails, key: &str, url: &str) -> Result<Vec<u8>, PictureError> {
    let primary = match picture(agent, url) {
        Ok(bytes) => return Ok(bytes),
        Err(primary) => primary,
    };
    let Some(fallback) = details.screenshot_fallback_url(key) else { return Err(primary) };
    match picture(agent, &fallback) {
        Ok(bytes) => Ok(bytes),
        Err(fallback @ PictureError::Picture(_)) => Err(fallback),
        Err(PictureError::Network(_)) => Err(primary),
    }
}

fn picture(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, PictureError> {
    let (status, bytes, _) = get(agent, url, None, MAX_SCREENSHOT_BYTES)
        .map_err(|why| if why.contains("more than") { PictureError::Picture(why) } else { PictureError::Network(why) })?;
    match status {
        200 => {}
        404 => return Err(PictureError::Picture("this picture isn't published".into())),
        status => return Err(PictureError::Network(format!("the server answered HTTP {status}"))),
    }
    if !looks_like_jpeg(&bytes) {
        return Err(PictureError::Picture("the answer isn't a JPEG picture".into()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_later_page_is_an_unfinished_lookup_not_an_empty_one() {
        assert!(matches!(missing_page(1), Ok(LatestRelease::None)));
        assert!(missing_page(2).is_err());
    }

    #[test]
    fn the_first_ported_apps_have_an_android_source() {
        for app in ["pdfcraft", "lightcraft", "solidcraft"] {
            assert!(android_repo(app).is_some(), "{app}");
        }
        assert!(android_repo("photocraft").is_none());
    }

    #[test]
    fn the_backend_offers_downloads_not_installs() {
        let backend = AndroidBackend::new(Arc::new(|| {}), None);
        assert!(!backend.capabilities().manage_apps);
        assert!(!backend.capabilities().self_update);
    }
}
