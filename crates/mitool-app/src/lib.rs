pub mod app;
pub mod cli;
pub mod theme;
pub mod views;

pub use app::MiToolApp;

/// Android NativeActivity entry point.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(android_app: android_activity::AndroidApp) {
    let options = eframe::NativeOptions {
        android_app: Some(android_app),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "MiTool-RS",
        options,
        Box::new(|cc| Ok(Box::new(MiToolApp::new(cc)))),
    );
}
