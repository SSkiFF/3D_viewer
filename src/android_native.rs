//! Нативные JNI-вызовы Android: доступ ко всем файлам (MANAGE_EXTERNAL_STORAGE).

#[cfg(target_os = "android")]
use std::sync::OnceLock;

#[cfg(target_os = "android")]
static ANDROID_PTRS: OnceLock<(usize, usize)> = OnceLock::new();

#[cfg(target_os = "android")]
pub fn init(app: winit::platform::android::activity::AndroidApp) {
    let _ = ANDROID_PTRS.set((app.vm_as_ptr() as usize, app.activity_as_ptr() as usize));
    ensure_all_files_access();
}

#[cfg(not(target_os = "android"))]
pub fn init_placeholder() {}

#[cfg(target_os = "android")]
pub fn ensure_all_files_access() {
    use jni::objects::{JObject, JString, JValue};
    use jni::JavaVM;

    let Some(&(vm_ptr, activity_ptr)) = ANDROID_PTRS.get() else { return; };
    let vm = match unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) } {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut env = match vm.attach_current_thread() {
        Ok(e) => e,
        Err(_) => return,
    };
    let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };

    let granted = match env.call_static_method(
        "android/os/Environment",
        "isExternalStorageManager",
        "()Z",
        &[],
    ) {
        Ok(v) => v.z().unwrap_or(false),
        Err(_) => {
            let _ = env.exception_clear();
            false
        }
    };
    if granted { return; }

    let pkg: Option<String> = match env.call_method(&activity, "getPackageName", "()Ljava/lang/String;", &[]) {
        Ok(v) => match v.l() {
            Ok(obj) => env
                .get_string(&JString::from(obj))
                .ok()
                .map(|s| s.into()),
            Err(_) => None,
        },
        Err(_) => {
            let _ = env.exception_clear();
            None
        }
    };

    let mut launched = false;
    if let Some(pkg) = &pkg {
        if let Ok(uri_str) = env.new_string(format!("package:{}", pkg)) {
            if let Ok(uri_cls) = env.find_class("android/net/Uri") {
                if let Ok(uri_val) = env.call_static_method(
                    &uri_cls,
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[JValue::Object(&JObject::from(uri_str))],
                ) {
                    if let Ok(uri) = uri_val.l() {
                        if let Ok(action) = env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION") {
                            if let Ok(intent) = env.new_object(
                                "android/content/Intent",
                                "(Ljava/lang/String;)V",
                                &[JValue::Object(&JObject::from(action))],
                            ) {
                                let _ = env.call_method(
                                    &intent,
                                    "setData",
                                    "(Landroid/net/Uri;)Landroid/content/Intent;",
                                    &[JValue::Object(&uri)],
                                );
                                launched = env.call_method(
                                    &activity,
                                    "startActivity",
                                    "(Landroid/content/Intent;)V",
                                    &[JValue::Object(&intent)],
                                ).is_ok();
                                if !launched { let _ = env.exception_clear(); }
                            }
                        }
                    }
                }
            }
        }
    }
    if !launched {
        if let Ok(action) = env.new_string("android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION") {
            if let Ok(intent) = env.new_object(
                "android/content/Intent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&JObject::from(action))],
            ) {
                let _ = env.call_method(
                    &activity,
                    "startActivity",
                    "(Landroid/content/Intent;)V",
                    &[JValue::Object(&intent)],
                );
                let _ = env.exception_clear();
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn ensure_all_files_access() {}

pub fn request_all_files_access() {
    #[cfg(target_os = "android")]
    ensure_all_files_access();
}
