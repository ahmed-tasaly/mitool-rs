pub mod app;
pub mod cli;
pub mod events;
pub mod icons;
pub mod platform;
pub mod tasks;
pub mod theme;
pub mod views;

pub use app::MiToolApp;

/// Android NativeActivity entry point and JNI bridge to `MainActivity.kt`.
#[cfg(target_os = "android")]
pub(crate) mod android_bridge {
    use jni::objects::{JObject, JString, JValue};
    use jni::JavaVM;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static ANDROID_VM: OnceLock<usize> = OnceLock::new();
    static ANDROID_ACTIVITY: OnceLock<usize> = OnceLock::new();

    pub fn init(app: &android_activity::AndroidApp) {
        let vm_ptr = app.vm_as_ptr() as usize;
        let act_ptr = app.activity_as_ptr() as usize;
        let _ = ANDROID_VM.set(vm_ptr);
        let _ = ANDROID_ACTIVITY.set(act_ptr);

        if let Some(files_dir) = get_files_dir() {
            mitool_core::auth::session::set_default_session_dir(files_dir.join("sessions"));
        }

        mitool_core::usb::transport::set_android_fd_provider(Box::new(get_usb_fd));
    }

    fn with_activity<R>(f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> Option<R>) -> Option<R> {
        let vm_ptr = *ANDROID_VM.get()? as *mut jni::sys::JavaVM;
        let act_ptr = *ANDROID_ACTIVITY.get()? as jni::sys::jobject;
        if vm_ptr.is_null() || act_ptr.is_null() {
            return None;
        }
        // SAFETY: `vm_ptr` and `act_ptr` come from `android_activity::AndroidApp` and live for the process.
        let vm = unsafe { JavaVM::from_raw(vm_ptr).ok()? };
        let mut env = vm.attach_current_thread().ok()?;
        let activity = unsafe { JObject::from_raw(act_ptr) };
        let res = f(&mut env, &activity);
        // Prevent dropping global activity reference
        std::mem::forget(activity);
        res
    }

    pub fn get_files_dir() -> Option<PathBuf> {
        with_activity(|env, activity| {
            let val = env
                .call_method(activity, "getFilesDirPath", "()Ljava/lang/String;", &[])
                .ok()?;
            let obj = val.l().ok()?;
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr).ok()?.into();
            Some(PathBuf::from(s))
        })
    }

    pub fn get_usb_fd() -> Option<i32> {
        with_activity(|env, activity| {
            let fd = env
                .call_method(activity, "getUsbDeviceFd", "()I", &[])
                .ok()?
                .i()
                .ok()?;
            if fd >= 0 { Some(fd) } else { None }
        })
    }

    pub fn open_url(url: &str) {
        let _ = with_activity(|env, activity| {
            let jurl = env.new_string(url).ok()?;
            let _ = env.call_method(
                activity,
                "openUrl",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&jurl)],
            );
            Some(())
        });
    }

    pub fn set_wake_lock(acquire: bool) {
        let method = if acquire {
            "acquireWakeLock"
        } else {
            "releaseWakeLock"
        };
        let _ = with_activity(|env, activity| {
            let _ = env.call_method(activity, method, "()V", &[]);
            Some(())
        });
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(android_app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_bridge::init(&android_app);

    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(move |builder| {
            builder.with_android_app(android_app);
        })),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "MiTool-RS",
        options,
        Box::new(|cc| Ok(Box::new(MiToolApp::new(cc)))),
    );
}
