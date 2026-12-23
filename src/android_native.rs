//! Нативные JNI-вызовы Android: доступ ко всем файлам (MANAGE_EXTERNAL_STORAGE).

#[cfg(target_os = "android")]
use std::sync::OnceLock;

#[cfg(target_os = "android")]
static ANDROID_PTRS: OnceLock<(usize, usize)> = OnceLock::new();

#[cfg(target_os = "android")]
static PENDING_FILES: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

#[cfg(target_os = "android")]
static PERMS_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Только сохраняет указатели JVM/Activity; никаких JNI-вызовов на старте.
#[cfg(target_os = "android")]
pub fn store_app(app: winit::platform::android::activity::AndroidApp) {
    let _ = ANDROID_PTRS.set((app.vm_as_ptr() as usize, app.activity_as_ptr() as usize));
}

#[cfg(not(target_os = "android"))]
pub fn store_app<T>(_app: T) {}

/// Сбрасывает поднятое Java-исключение, возвращая true, если оно было.
#[cfg(target_os = "android")]
fn had_exception(env: &mut jni::JNIEnv) -> bool {
    let has = env.exception_check().unwrap_or(false);
    if has { let _ = env.exception_clear(); }
    has
}

#[cfg(target_os = "android")]
fn with_env<F: FnOnce(&mut jni::JNIEnv, &jni::objects::JObject)>(f: F) {
    // Каждое замыкание само проверяет исключения; страховка на выходе.
    use jni::objects::JObject;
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
    f(&mut env, &activity);
    let _ = env.exception_clear();
}

/// FLAG_KEEP_SCREEN_ON на окно Activity.
#[cfg(target_os = "android")]
pub fn keep_screen_on() {
    use jni::objects::JValue;
    with_env(|env, activity| {
        if had_exception(env) { return; }
        let Ok(win_val) = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[]) else {
            let _ = env.exception_clear(); return;
        };
        if had_exception(env) { return; }
        let Ok(window) = win_val.l() else { return; };
        let _ = env.call_method(&window, "addFlags", "(I)V", &[JValue::from(0x00000080i32)]);
        if had_exception(env) { return; }
    });
}

#[cfg(not(target_os = "android"))]
pub fn keep_screen_on() {}

/// Чтение системного буфера обмена (для кнопки «Вставить из буфера»).
#[cfg(target_os = "android")]
pub fn read_clipboard() -> Option<String> {
    use jni::objects::{JString, JValue};
    let mut out: Option<String> = None;
    with_env(|env, activity| {
        if had_exception(env) { return; }
        let Ok(name) = env.new_string("clipboard") else { return; };
        let Ok(svc) = env.call_method(
            activity,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::from(&name)],
        ) else { let _ = env.exception_clear(); return; };
        if had_exception(env) { return; }
        let Ok(cm) = svc.l() else { return; };
        let Ok(clip) = env.call_method(&cm, "getPrimaryClip", "()Landroid/content/ClipData;", &[]) else {
            let _ = env.exception_clear(); return;
        };
        if had_exception(env) { return; }
        let Ok(clip) = clip.l() else { return; };
        let Ok(count) = env.call_method(&clip, "getItemCount", "()I", &[]) else { return; };
        let Ok(count) = count.i() else { return; };
        if count <= 0 { return; }
        let Ok(item) = env.call_method(&clip, "getItemAt", "(I)Landroid/content/ClipData$Item;", &[JValue::from(0i32)]) else { return; };
        let Ok(item) = item.l() else { return; };
        let Ok(text) = env.call_method(&item, "getText", "()Ljava/lang/CharSequence;", &[]) else { return; };
        if had_exception(env) { return; }
        let Ok(text) = text.l() else { return; };
        let Ok(text) = env.call_method(&text, "toString", "()Ljava/lang/String;", &[]) else { return; };
        let Ok(text) = text.l() else { return; };
        let text = JString::from(text);
        let value = match env.get_string(&text) {
            Ok(rust) => Some(rust.to_string_lossy().into_owned()),
            Err(_) => None,
        };
        if let Some(v) = value { out = Some(v); }
    });
    out
}

#[cfg(not(target_os = "android"))]
pub fn read_clipboard() -> Option<String> { None }

/// Безопасный (с защитой от исключений) запрос доступа к файлам; вызывается
/// спустя несколько секунд после первого кадра либо по кнопке в проводнике.
#[cfg(target_os = "android")]
pub fn maybe_request_all_files_safely() {
    if PERMS_REQUESTED.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    ensure_all_files_access();
}

#[cfg(not(target_os = "android"))]
pub fn maybe_request_all_files_safely() {}

/// Забирает файл из Intent (ACTION_VIEW) и кладёт в очередь автозагрузки.
#[cfg(target_os = "android")]
pub fn poll_intent_file() {
    use jni::objects::{JObject, JString, JValue};
    let mut path_opt: Option<std::path::PathBuf> = None;
    with_env(|env, activity| {
        if had_exception(env) { return; }
        let Ok(intent_val) = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[]) else {
            let _ = env.exception_clear();
            return;
        };
        if had_exception(env) { return; }
        let Ok(intent) = intent_val.l() else { return; };
        let Ok(data_val) = env.call_method(&intent, "getData", "()Landroid/net/Uri;", &[]) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(uri) = data_val.l() else { return; };
        if uri.is_null() { return; }
        let Ok(uri_str_val) = env.call_method(&uri, "toString", "()Ljava/lang/String;", &[]) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(uri_obj) = uri_str_val.l() else { return; };
        let uri_str: String = match env.get_string(&JString::from(uri_obj)) {
            Ok(s) => s.into(),
            Err(_) => return,
        };
        if let Some(rest) = uri_str.strip_prefix("file://") {
            let p = std::path::PathBuf::from(rest);
            if p.is_file() { path_opt = Some(p); return; }
        }
        let Ok(resolver_val) = env.call_method(activity, "getContentResolver", "()Landroid/content/ContentResolver;", &[]) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(resolver) = resolver_val.l() else { return; };
        let mut name = "shared_file".to_string();
        if let Ok(last_val) = env.call_method(&uri, "getLastPathSegment", "()Ljava/lang/String;", &[]) {
            if let Ok(last_obj) = last_val.l() {
                if !last_obj.is_null() {
                    if let Ok(s) = env.get_string(&JString::from(last_obj)) {
                        let s: String = s.into();
                        if !s.is_empty() { name = s; }
                    }
                }
            }
        }
        if !name.contains('.') { name.push_str(".bin"); }
        let Ok(stream_val) = env.call_method(
            &resolver,
            "openInputStream",
            "(Landroid/net/Uri;)Ljava/io/InputStream;",
            &[JValue::Object(&uri)],
        ) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(stream) = stream_val.l() else { return; };
        if stream.is_null() { return; }
        let Ok(cache_val) = env.call_method(activity, "getCacheDir", "()Ljava/io/File;", &[]) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(cache_dir) = cache_val.l() else { return; };
        let Ok(cache_path_val) = env.call_method(&cache_dir, "getAbsolutePath", "()Ljava/lang/String;", &[]) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(cache_path_obj) = cache_path_val.l() else { return; };
        let cache_path: String = match env.get_string(&JString::from(cache_path_obj)) {
            Ok(s) => s.into(),
            Err(_) => return,
        };
        let dst = std::path::PathBuf::from(cache_path).join(&name);
        let Ok(byte_arr) = env.new_byte_array(65536) else { return; };
        let Ok(mut out) = std::fs::File::create(&dst) else { return; };
        use std::io::Write;
        let mut tmp = vec![0i8; 65536];
        loop {
            let byte_obj: &jni::objects::JObject = &byte_arr;
            let Ok(n_val) = env.call_method(&stream, "read", "([B)I", &[JValue::Object(byte_obj)]) else {
                let _ = env.exception_clear();
                break;
            };
            let Ok(n) = n_val.i() else { break; };
            if n <= 0 { break; }
            if env.get_byte_array_region(&byte_arr, 0, &mut tmp[..n as usize]).is_err() { break; }
            let bytes: Vec<u8> = tmp[..n as usize].iter().map(|&b| b as u8).collect();
            if out.write_all(&bytes).is_err() { break; }
        }
        let _ = env.call_method(&stream, "close", "()V", &[]);
        let _ = env.exception_clear();
        if dst.is_file() { path_opt = Some(dst); }
    });
    if let Some(p) = path_opt {
        if let Ok(mut q) = PENDING_FILES.lock() { q.push(p); }
    }
}

#[cfg(not(target_os = "android"))]
pub fn poll_intent_file() {}

#[cfg(target_os = "android")]
pub fn take_pending_file() -> Option<std::path::PathBuf> {
    PENDING_FILES.lock().ok().and_then(|mut q| {
        if q.is_empty() { None } else { Some(q.remove(0)) }
    })
}

#[cfg(not(target_os = "android"))]
pub fn take_pending_file() -> Option<std::path::PathBuf> { None }
/// Забирает путь, переданный из Java-класса MainActivity через System property.
#[cfg(target_os = "android")]
pub fn take_open_file_path() -> Option<std::path::PathBuf> {
    let mut out: Option<std::path::PathBuf> = None;
    with_env(|env, _activity| {
        use jni::objects::JObject;
        let Ok(key_j) = env.new_string("OPEN_FILE_PATH") else { return; };
        let key_obj = JObject::from(key_j);
        let Ok(val) = env.call_static_method(
            "java/lang/System",
            "getProperty",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[jni::objects::JValue::Object(&key_obj)],
        ) else {
            let _ = env.exception_clear();
            return;
        };
        if had_exception(env) { return; }
        if let Ok(obj) = val.l() {
            if !obj.is_null() {
                if let Ok(s) = env.get_string(&jni::objects::JString::from(obj)) {
                    let s: String = s.into();
                    if !s.is_empty() { out = Some(std::path::PathBuf::from(s)); }
                }
            }
        }
        let _ = env.call_static_method(
            "java/lang/System",
            "clearProperty",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[jni::objects::JValue::Object(&key_obj)],
        );
        let _ = env.exception_clear();
    });
    out
}

#[cfg(not(target_os = "android"))]
pub fn take_open_file_path() -> Option<std::path::PathBuf> { None }

/// Забирает файловый дескриптор SAF (OPEN_FILE_FD + OPEN_FILE_NAME), переданный из MainActivity.
#[cfg(target_os = "android")]
pub fn take_open_file_fd() -> Option<(i32, String)> {
    let mut out: Option<(i32, String)> = None;
    with_env(|env, _activity| {
        use jni::objects::JObject;
        let read_prop = |env: &mut jni::JNIEnv, key: &str| -> Option<String> {
            let key_j = env.new_string(key).ok()?;
            let key_obj = JObject::from(key_j);
            let val = env.call_static_method(
                "java/lang/System",
                "getProperty",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[jni::objects::JValue::Object(&key_obj)],
            ).ok()?;
            if had_exception(env) { return None; }
            let obj = val.l().ok()?;
            if obj.is_null() { return None; }
            let s: String = env.get_string(&jni::objects::JString::from(obj)).ok()?.into();
            if s.is_empty() { None } else { Some(s) }
        };
        let fd_str = read_prop(env, "OPEN_FILE_FD");
        let name = read_prop(env, "OPEN_FILE_NAME");
        if let Some(fd_s) = fd_str {
            if let (Ok(fd), Some(name)) = (fd_s.parse::<i32>(), name) {
                out = Some((fd, name));
            }
            for key in ["OPEN_FILE_FD", "OPEN_FILE_NAME"] {
                if let Ok(k) = env.new_string(key) {
                    let k_obj = JObject::from(k);
                    let _ = env.call_static_method(
                        "java/lang/System",
                        "clearProperty",
                        "(Ljava/lang/String;)Ljava/lang/String;",
                        &[jni::objects::JValue::Object(&k_obj)],
                    );
                    let _ = env.exception_clear();
                }
            }
        }
    });
    out
}

#[cfg(not(target_os = "android"))]
pub fn take_open_file_fd() -> Option<(i32, String)> { None }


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
    {
        let handled = with_env(|env, activity| {
            if had_exception(env) { return; }
            let ok = env.call_method(activity, "requestAllFileAccess", "()V", &[]).is_ok();
            let _ = env.exception_clear();
            if ok {
                // Метод выполнился — дальше ничего не делаем.
            }
            return;
        });
        let _ = handled;
    }
}

/// Реальный статус разрешения MANAGE_EXTERNAL_STORAGE на Android.
#[cfg(target_os = "android")]
pub fn is_all_files_access_granted() -> bool {
    let mut granted = false;
    with_env(|env, activity| {
        if had_exception(env) { return; }
        if let Ok(v) = env.call_method(activity, "isAllFilesAccessGranted", "()Z", &[]) {
            granted = v.z().unwrap_or(false);
        } else {
            let _ = env.exception_clear();
        }
        if !granted {
            if let Ok(v) = env.call_static_method(
                "android/os/Environment",
                "isExternalStorageManager",
                "()Z",
                &[],
            ) {
                granted = v.z().unwrap_or(false);
            } else {
                let _ = env.exception_clear();
            }
        }
    });
    granted
}

#[cfg(not(target_os = "android"))]
pub fn is_all_files_access_granted() -> bool { true }

/// Открывает системные настройки «Доступ ко всем файлам» для текущего пакета.
#[cfg(target_os = "android")]
pub fn open_all_files_settings() {
    with_env(|env, activity| {
        if had_exception(env) { return; }
        let _ = env.call_method(activity, "openAllFilesSettings", "()V", &[]);
        let _ = had_exception(env);
    });
}

#[cfg(not(target_os = "android"))]
pub fn open_all_files_settings() {}

/// Сбрасывает флаг RESCAN_FILES после возврата из системных настроек.
#[cfg(target_os = "android")]
pub fn take_rescan_request() -> bool {
    use jni::objects::JObject;
    let mut requested = false;
    with_env(|env, _activity| {
        let Ok(key_j) = env.new_string("RESCAN_FILES") else { return; };
        let key_obj = JObject::from(key_j);
        if let Ok(val) = env.call_static_method(
            "java/lang/System",
            "getProperty",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[jni::objects::JValue::Object(&key_obj)],
        ) {
            if let Ok(obj) = val.l() {
                if !obj.is_null() {
                    if let Ok(s) = env.get_string(&jni::objects::JString::from(obj)) {
                        let s: String = s.into();
                        requested = s == "1";
                    }
                }
            }
        }
        let _ = env.call_static_method(
            "java/lang/System",
            "clearProperty",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[jni::objects::JValue::Object(&key_obj)],
        );
        let _ = env.exception_clear();
    });
    requested
}

#[cfg(not(target_os = "android"))]
pub fn take_rescan_request() -> bool { false }

/// Реальные корни внешнего хранилища Android (внутренняя память + SD-карты),
/// полученные через Environment.getExternalStorageDirectory() и getExternalFilesDirs(null),
/// плюс стандартные пути-кандидаты.
#[cfg(target_os = "android")]
pub fn storage_roots() -> Vec<(String, std::path::PathBuf)> {
    use jni::objects::{JObject, JObjectArray, JString, JValue};
    use std::path::PathBuf;
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut push = |p: PathBuf, label: String| {
        if p.as_os_str().is_empty() { return; }
        if out.iter().any(|(_, q)| q == &p) { return; }
        out.push((label, p));
    };
    with_env(|env, activity| {
        if had_exception(env) { return; }
        let abs_of = |env: &mut jni::JNIEnv, file: &JObject| -> Option<String> {
            let v = env.call_method(file, "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?;
            let obj = v.l().ok()?;
            if obj.is_null() { return None; }
            let binding = JString::from(obj);
            let s = env.get_string(&binding).ok()?;
            Some(String::from(s))
        };
        // 1. Environment.getExternalStorageDirectory()
        if let Ok(val) = env.call_static_method(
            "android/os/Environment",
            "getExternalStorageDirectory",
            "()Ljava/io/File;",
            &[],
        ) {
            if let Ok(obj) = val.l() {
                if !obj.is_null() {
                    if let Some(s) = abs_of(env, &obj) {
                        push(PathBuf::from(s), "📱 Внутренняя память".to_string());
                    }
                }
            }
        }
        let _ = env.exception_clear();
        // 2. activity.getExternalFilesDirs(null) — все тома (внутренняя + SD-карты).
        if let Ok(val) = env.call_method(
            activity,
            "getExternalFilesDirs",
            "(Ljava/lang/String;)[Ljava/io/File;",
            &[JValue::Object(&JObject::null())],
        ) {
            if let Ok(arr_obj) = val.l() {
                if !arr_obj.is_null() {
                    let arr = JObjectArray::from(arr_obj);
                    if let Ok(len) = env.get_array_length(&arr) {
                        for i in 0..len {
                            if let Ok(file_obj) = env.get_object_array_element(&arr, i) {
                                if file_obj.is_null() { continue; }
                                if let Some(mut s) = abs_of(env, &file_obj) {
                                    if let Some(pos) = s.find("/Android/data/") {
                                        s.truncate(pos);
                                    }
                                    let label = if i == 0 {
                                        "📱 Внутренняя память".to_string()
                                    } else {
                                        format!("💾 SD/том {}", i)
                                    };
                                    push(PathBuf::from(s), label);
                                }
                            }
                        }
                    }
                }
            }
        }
        let _ = env.exception_clear();
    });
    // 3. Стандартные пути-кандидаты.
    for (label, p) in [
        ("📱 Внутренняя память", "/storage/emulated/0"),
        ("📂 /sdcard", "/sdcard"),
        ("📂 /storage/self/primary", "/storage/self/primary"),
        ("📂 /mnt/sdcard", "/mnt/sdcard"),
    ] {
        push(PathBuf::from(p), label.to_string());
    }
    if let Ok(rd) = std::fs::read_dir("/storage") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "emulated" || name == "self" { continue; }
            push(e.path(), format!("💾 {}", name));
        }
    }
    out
}

#[cfg(not(target_os = "android"))]
pub fn storage_roots() -> Vec<(String, std::path::PathBuf)> { Vec::new() }

/// Запрос runtime-разрешений READ/WRITE_EXTERNAL_STORAGE через системный диалог Android.
#[cfg(target_os = "android")]
pub fn request_storage_permissions() {
    with_env(|env, activity| {
        if had_exception(env) { return; }
        if env.call_method(activity, "requestStoragePermissions", "()V", &[]).is_err() {
            let _ = env.exception_clear();
        }
        let _ = had_exception(env);
    });
}

#[cfg(not(target_os = "android"))]
pub fn request_storage_permissions() {}

#[cfg(target_os = "android")]
pub fn open_system_document_picker() {
    with_env(|env, activity| {
        if had_exception(env) { return; }
        let _ = env.call_method(activity, "openSystemDocumentPicker", "()V", &[]);
        let _ = had_exception(env);
    });
}

#[cfg(not(target_os = "android"))]
pub fn open_system_document_picker() {}
