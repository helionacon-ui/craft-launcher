//! The Android launcher on the desktop, in a window the size of a phone or tablet screen, so the
//! layout can be checked without a device:
//!
//! ```sh
//! cargo run -p artcraft-launcher-android -- --device a54           # Galaxy A54, portrait
//! cargo run -p artcraft-launcher-android -- --device tab-s9-fe     # Galaxy Tab S9 FE, portrait
//! cargo run -p artcraft-launcher-android -- --device tab-s9-fe --landscape
//! ```
//!
//! The window is measured in dp, as the device's screen is, with the system bars drawn as insets.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() {
    use artcraft_launcher_android::{APP_ID, AndroidLauncher, Platform};

    /// A device's screen in dp (portrait) and its status and navigation bars, in dp.
    struct Device {
        size: [f32; 2],
        status_bar: f32,
        nav_bar: f32,
    }

    /// Insets as Android reports them: a content rect, in the window's pixels.
    struct Preview {
        size: [f32; 2],
        bars: [f32; 2],
        scale: f32,
    }

    impl Platform for Preview {
        fn content_rect(&self) -> Option<[i32; 4]> {
            let s = self.scale;
            Some([0, (self.bars[0] * s) as i32, (self.size[0] * s) as i32, ((self.size[1] - self.bars[1]) * s) as i32])
        }
    }

    env_logger::init();
    let args: Vec<String> = std::env::args().collect();
    let device = args.iter().position(|a| a == "--device").and_then(|i| args.get(i + 1)).map_or("a54", String::as_str);
    let landscape = args.iter().any(|a| a == "--landscape");
    let d = match device {
        "tab-s9-fe" | "tab" => Device { size: [800.0, 1280.0], status_bar: 24.0, nav_bar: 20.0 },
        _ => Device { size: [412.0, 892.0], status_bar: 24.0, nav_bar: 16.0 },
    };
    // One window point is one device dp (at the desktop's 100% scaling), so the layout is the device's.
    let size = if landscape { [d.size[1], d.size[0]] } else { d.size };
    let options =
        eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size(size).with_resizable(true), ..Default::default() };
    let result = eframe::run_native(
        APP_ID,
        options,
        Box::new(move |cc| {
            let scale = cc.egui_ctx.pixels_per_point();
            let platform = Preview { size, bars: [d.status_bar, d.nav_bar], scale };
            Ok(Box::new(AndroidLauncher::new(cc, Box::new(platform), None)))
        }),
    );
    if let Err(e) = result {
        eprintln!("preview stopped: {e}");
    }
}
