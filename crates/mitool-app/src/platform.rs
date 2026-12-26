use std::path::PathBuf;

/// Open a URL using the native platform handler (Android JNI Intent on Android, `open` crate on desktop).
pub fn open_url(url: &str) {
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::open_url(url);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = open::that(url);
    }
}

/// Acquire or release a partial CPU wake lock during critical long-running operations on Android.
pub fn set_wake_lock(acquire: bool) {
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::set_wake_lock(acquire);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = acquire;
    }
}

/// Shared default download/output directory helper across views.
pub fn default_download_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        if let Some(dir) = crate::android_bridge::get_files_dir() {
            return dir;
        }
    }
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}
