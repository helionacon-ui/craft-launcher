//! ArtCraft Launcher for Android (Galaxy A54, Galaxy Tab S9 FE and other phones and tablets
//! running Android 8 or later, ARM64 or x86_64).
//!
//! The same [`LauncherUi`] the desktop and browser builds draw, in a NativeActivity:
//!
//! * [`backend`] reads the catalog and each app's latest release, and offers its Android build.
//! * [`adaptive`] fits the layout to the screen: desktop-like on a tablet, zoomed and with larger
//!   tap targets on a phone, inside the system bars.
//! * The shell here maps Android's Back to Escape (closing a dialog, leaving a page), raises and
//!   lowers the on-screen keyboard as text fields gain and lose focus, and keeps settings in the
//!   app's private files.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod adaptive;
pub mod backend;

use std::path::PathBuf;
use std::sync::Arc;

use artcraft_launcher_ui_egui::{Host, LauncherUi, Settings};

pub const APP_ID: &str = if cfg!(feature = "jnse") { "jnseLauncher" } else { "ArtCraft Launcher" };

/// jnseLauncher lists only the apps with an Android build: every other catalog app is hidden
/// (the launcher's own Hidden list, so the Hidden filter still shows them), community apps too.
/// Applied every frame, as the catalog can grow when it refreshes.
pub fn only_android_builds(settings: &mut Settings) {
    let others =
        artcraft_launcher_core::hosted_catalog::apps().iter().map(|app| app.id).filter(|id| backend::android_repo(id).is_none()).map(str::to_string);
    for id in others {
        if !settings.hidden.contains(&id) {
            settings.hidden.insert(id);
        }
    }
    for (id, _) in backend::ANDROID_BUILDS {
        settings.hidden.remove(*id);
    }
    settings.hide_community_apps = true;
}
const SETTINGS_KEY: &str = "settings";

/// What the shell can ask of the platform. On Android it is the activity; on the desktop preview,
/// a fixed device.
pub trait Platform {
    /// The window's content rect in pixels (left, top, right, bottom): the part system bars leave.
    fn content_rect(&self) -> Option<[i32; 4]> {
        None
    }
    /// Shows (`true`) or hides the on-screen keyboard.
    fn soft_keyboard(&self, _show: bool) {}
}

/// Android has no tray, title bar of ours, or login items: only the reduce-motion setting matters.
struct AndroidHost {
    reduce_motion: bool,
}

impl Host for AndroidHost {
    fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }
}

pub struct AndroidLauncher {
    ui: LauncherUi,
    host: AndroidHost,
    platform: Box<dyn Platform>,
    layout: Option<adaptive::Layout>,
    keyboard_shown: bool,
}

impl AndroidLauncher {
    pub fn new(cc: &eframe::CreationContext<'_>, platform: Box<dyn Platform>, data_dir: Option<PathBuf>) -> Self {
        // jnseLauncher says its own name wherever the launcher names itself.
        if cfg!(feature = "jnse") {
            artcraft_launcher_ui_egui::i18n::set_product_name("jnseLauncher");
        }
        let ctx = cc.egui_ctx.clone();
        let mut settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, SETTINGS_KEY)).unwrap_or_default();
        // Rows must stay big enough for a finger (adaptive::Layout::allow_compact).
        settings.compact_density = false;
        let wake_ctx = ctx.clone();
        let wake: backend::Wake = Arc::new(move || wake_ctx.request_repaint());
        let backend = backend::AndroidBackend::new(wake, data_dir);
        Self {
            ui: LauncherUi::new(&ctx, Box::new(backend), settings),
            host: AndroidHost { reduce_motion: false },
            platform,
            layout: None,
            keyboard_shown: false,
        }
    }

    /// Re-fits the layout when the screen turns or changes size (split screen, DeX, a fold).
    fn fit(&mut self, ctx: &egui::Context) {
        // The screen in dp: points at zoom 1 (the zoom this shell set is undone).
        let zoom = ctx.zoom_factor().max(0.1);
        let size = ctx.content_rect().size() * zoom;
        let layout = adaptive::layout(size.x, size.y);
        if self.layout != Some(layout) {
            log::info!("layout {:?} for {:.0}×{:.0} dp", layout.form, size.x, size.y);
            self.ui.set_zoom(ctx, layout.zoom);
            self.layout = Some(layout);
        }
        if !layout.allow_compact {
            self.ui.settings.compact_density = false;
        }
        if ctx.global_style().spacing.interact_size.y < layout.touch_target {
            ctx.all_styles_mut(|style| adaptive::touch_style(style, &layout));
        }
    }

    /// The on-screen keyboard follows text focus.
    fn keyboard(&mut self, ctx: &egui::Context) {
        let wants = ctx.egui_wants_keyboard_input();
        if wants != self.keyboard_shown {
            self.platform.soft_keyboard(wants);
            self.keyboard_shown = wants;
        }
    }
}

/// Android's Back (and the back gesture) closes what Escape closes on the desktop.
pub fn back_is_escape(raw: &mut egui::RawInput) {
    for event in &mut raw.events {
        if let egui::Event::Key { key, .. } = event
            && *key == egui::Key::BrowserBack
        {
            *key = egui::Key::Escape;
        }
    }
}

impl eframe::App for AndroidLauncher {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.fit(ctx);
        if cfg!(feature = "jnse") {
            only_android_builds(&mut self.ui.settings);
        }
        self.ui.logic(ctx, &mut self.host);
        self.keyboard(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let ppp = ctx.pixels_per_point();
        let [left, top, right, bottom] =
            self.platform.content_rect().map(|r| adaptive::insets(r, [screen.width() * ppp, screen.height() * ppp], ppp)).unwrap_or([0.0; 4]);
        let inner = egui::Rect::from_min_max(screen.min + egui::vec2(left, top), screen.max - egui::vec2(right, bottom));
        // Behind the bars, the launcher's own background, so they don't show a black strip.
        ui.painter().rect_filled(screen, 0.0, ui.visuals().panel_fill);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            self.ui.ui(ui, &mut self.host);
        });
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        back_is_escape(raw_input);
        self.ui.raw_input(ctx, raw_input);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.ui.settings);
    }
}

#[cfg(target_os = "android")]
mod android {
    use winit::platform::android::activity::AndroidApp;

    struct Activity(AndroidApp);

    impl super::Platform for Activity {
        fn content_rect(&self) -> Option<[i32; 4]> {
            let r = self.0.content_rect();
            Some([r.left, r.top, r.right, r.bottom])
        }
        fn soft_keyboard(&self, show: bool) {
            if show { self.0.show_soft_input(true) } else { self.0.hide_soft_input(true) }
        }
    }

    /// The entry point NativeActivity calls (`android.app.lib_name` in the manifest).
    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    fn android_main(app: AndroidApp) {
        android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag(if cfg!(feature = "jnse") {
            "jnseLauncher"
        } else {
            "ArtCraftLauncher"
        }));
        let data_dir = app.internal_data_path();
        let options = eframe::NativeOptions {
            android_app: Some(app.clone()),
            persistence_path: data_dir.as_ref().map(|d| d.join("settings.ron")),
            ..Default::default()
        };
        let result = eframe::run_native(
            super::APP_ID,
            options,
            Box::new(move |cc| Ok(Box::new(super::AndroidLauncher::new(cc, Box::new(Activity(app)), data_dir)))),
        );
        if let Err(e) = result {
            log::error!("ArtCraft Launcher stopped: {e}");
        }
        // Android may start the activity again in this same process, and winit's event loop can
        // be made only once: leave, so the next start is a fresh process (settings were saved).
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jnse_shows_the_android_builds_and_hides_the_rest() {
        let mut settings = Settings::default();
        settings.hidden.insert("pdfcraft".into());
        only_android_builds(&mut settings);
        for (id, _) in backend::ANDROID_BUILDS {
            assert!(!settings.hidden.contains(*id), "{id} stays listed");
        }
        for app in artcraft_launcher_core::hosted_catalog::apps() {
            assert_eq!(settings.hidden.contains(app.id), backend::android_repo(app.id).is_none(), "{}", app.id);
        }
    }

    #[test]
    fn back_closes_like_escape() {
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::BrowserBack,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        back_is_escape(&mut raw);
        assert!(matches!(raw.events[0], egui::Event::Key { key: egui::Key::Escape, .. }));
    }

    /// The edition's name replaces the launcher's in the UI's texts, and leaves the others alone.
    #[cfg(feature = "jnse")]
    #[test]
    fn jnse_names_itself_in_the_texts() {
        use artcraft_launcher_ui_egui::i18n;
        i18n::set_product_name("jnseLauncher");
        assert_eq!(i18n::t("ArtCraft Launcher is still running"), "jnseLauncher is still running");
        assert_eq!(i18n::t("Launcher"), "Launcher");
        assert_eq!(i18n::product_name(), "jnseLauncher");
    }
}
