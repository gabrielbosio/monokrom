use std::ffi::{CStr, CString};
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, Once};

pub use macroquad::miniquad::native::android::ndk_sys;
use macroquad::miniquad::native::android::{self, ndk_utils};

pub enum DirectoryLoadResult {
    Directory {
        label: String,
        files: Vec<(String, String)>,
    },
    NoDirectory,
    Error(String),
}

struct LoadBuilder {
    label: String,
    files: Vec<(String, String)>,
}

static CONTEXT_INIT: Once = Once::new();
static LOAD_BUILDER: Mutex<Option<LoadBuilder>> = Mutex::new(None);
static LOAD_RESULT: Mutex<Option<DirectoryLoadResult>> = Mutex::new(None);
static LAST_SAVE_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub fn init_context() {
    CONTEXT_INIT.call_once(|| unsafe {
        let env = android::attach_jni_env();
        let mut vm: *mut ndk_sys::JavaVM = std::ptr::null_mut();
        ((**env).GetJavaVM.unwrap())(env, &mut vm);
        ndk_context::initialize_android_context(vm.cast(), android::ACTIVITY.cast());
    });
}

unsafe fn activity() -> ndk_sys::jobject {
    android::ACTIVITY
}

unsafe fn jstring_to_string(env: *mut ndk_sys::JNIEnv, value: ndk_sys::jstring) -> String {
    if value.is_null() {
        return String::new();
    }
    let chars = ((**env).GetStringUTFChars.unwrap())(env, value, std::ptr::null_mut());
    if chars.is_null() {
        return String::new();
    }
    let text = CStr::from_ptr(chars).to_string_lossy().into_owned();
    ((**env).ReleaseStringUTFChars.unwrap())(env, value, chars);
    text
}

unsafe fn new_jstring(env: *mut ndk_sys::JNIEnv, text: &str) -> ndk_sys::jstring {
    let text = CString::new(text).unwrap_or_else(|_| CString::new("").unwrap());
    ((**env).NewStringUTF.unwrap())(env, text.as_ptr())
}

unsafe fn jbyte_array_to_vec(env: *mut ndk_sys::JNIEnv, array: ndk_sys::jbyteArray) -> Vec<u8> {
    if array.is_null() {
        return Vec::new();
    }
    let len = ((**env).GetArrayLength.unwrap())(env, array);
    if len <= 0 {
        return Vec::new();
    }
    let elements = ((**env).GetByteArrayElements.unwrap())(env, array, std::ptr::null_mut());
    if elements.is_null() {
        return Vec::new();
    }
    let data = std::slice::from_raw_parts(elements as *const u8, len as usize).to_vec();
    ((**env).ReleaseByteArrayElements.unwrap())(env, array, elements, 2);
    data
}

unsafe fn vec_to_jbyte_array(env: *mut ndk_sys::JNIEnv, data: &[u8]) -> ndk_sys::jbyteArray {
    let array = ((**env).NewByteArray.unwrap())(env, data.len() as i32);
    if array.is_null() || data.is_empty() {
        return array;
    }
    ((**env).SetByteArrayRegion.unwrap())(
        env,
        array,
        0,
        data.len() as i32,
        data.as_ptr() as *const ndk_sys::jbyte,
    );
    array
}

pub fn open_directory_picker() {
    unsafe {
        let env = android::attach_jni_env();
        ndk_utils::call_void_method!(env, activity(), "ExplorerOpenDirectory", "()V");
    }
}

pub fn load_saved_directory() {
    unsafe {
        let env = android::attach_jni_env();
        ndk_utils::call_void_method!(env, activity(), "ExplorerLoadSavedDirectory", "()V");
    }
}

pub fn take_directory_load() -> Option<DirectoryLoadResult> {
    LOAD_RESULT.lock().unwrap().take()
}

pub fn take_last_save_error() -> Option<String> {
    LAST_SAVE_ERROR.lock().unwrap().take()
}

pub fn files_dir() -> PathBuf {
    unsafe {
        let env = android::attach_jni_env();
        let file =
            ndk_utils::call_object_method!(env, activity(), "getFilesDir", "()Ljava/io/File;");
        let path =
            ndk_utils::call_object_method!(env, file, "getAbsolutePath", "()Ljava/lang/String;");
        let result = PathBuf::from(jstring_to_string(env, path));
        ((**env).DeleteLocalRef.unwrap())(env, file);
        ((**env).DeleteLocalRef.unwrap())(env, path);
        result
    }
}

pub fn read_save(name: &str) -> io::Result<Vec<u8>> {
    unsafe {
        let env = android::attach_jni_env();
        let jname = new_jstring(env, name);
        let array = ndk_utils::call_object_method!(
            env,
            activity(),
            "ExplorerReadSave",
            "(Ljava/lang/String;)[B",
            jname
        );
        ((**env).DeleteLocalRef.unwrap())(env, jname);
        if array.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "save file not found",
            ));
        }
        let data = jbyte_array_to_vec(env, array);
        ((**env).DeleteLocalRef.unwrap())(env, array);
        Ok(data)
    }
}

unsafe fn call_save_string_method(
    env: *mut ndk_sys::JNIEnv,
    method: &[u8],
    signature: &[u8],
    name: ndk_sys::jstring,
    data: Option<ndk_sys::jbyteArray>,
) -> Option<String> {
    let class = ((**env).GetObjectClass.unwrap())(env, activity());
    let method_id =
        ((**env).GetMethodID.unwrap())(env, class, method.as_ptr() as _, signature.as_ptr() as _);
    ((**env).DeleteLocalRef.unwrap())(env, class);
    if method_id.is_null() {
        return Some("native save bridge is unavailable".to_string());
    }
    let result = if let Some(data) = data {
        ((**env).CallObjectMethod.unwrap())(env, activity(), method_id, name, data)
    } else {
        ((**env).CallObjectMethod.unwrap())(env, activity(), method_id, name)
    };
    if result.is_null() {
        return None;
    }
    let message = jstring_to_string(env, result);
    ((**env).DeleteLocalRef.unwrap())(env, result);
    Some(message)
}

pub fn write_save(name: &str, data: &[u8]) -> io::Result<()> {
    unsafe {
        let env = android::attach_jni_env();
        let jname = new_jstring(env, name);
        let array = vec_to_jbyte_array(env, data);
        let error = call_save_string_method(
            env,
            b"ExplorerWriteSave\0",
            b"(Ljava/lang/String;[B)Ljava/lang/String;\0",
            jname,
            Some(array),
        );
        ((**env).DeleteLocalRef.unwrap())(env, jname);
        ((**env).DeleteLocalRef.unwrap())(env, array);
        match error {
            None => {
                *LAST_SAVE_ERROR.lock().unwrap() = None;
                Ok(())
            }
            Some(message) => {
                *LAST_SAVE_ERROR.lock().unwrap() = Some(format!(
                    "cannot save game: {message}. Select a writable directory with BROWSE."
                ));
                Err(io::Error::new(io::ErrorKind::PermissionDenied, message))
            }
        }
    }
}

pub fn clear_save(name: &str) -> io::Result<()> {
    unsafe {
        let env = android::attach_jni_env();
        let jname = new_jstring(env, name);
        let error = call_save_string_method(
            env,
            b"ExplorerClearSave\0",
            b"(Ljava/lang/String;)Ljava/lang/String;\0",
            jname,
            None,
        );
        ((**env).DeleteLocalRef.unwrap())(env, jname);
        match error {
            None => Ok(()),
            Some(message) => {
                *LAST_SAVE_ERROR.lock().unwrap() = Some(format!(
                    "cannot update saves: {message}. Select a writable directory with BROWSE."
                ));
                Err(io::Error::new(io::ErrorKind::PermissionDenied, message))
            }
        }
    }
}

pub unsafe fn handle_load_begin(env: *mut ndk_sys::JNIEnv, js_label: ndk_sys::jstring) {
    let label = jstring_to_string(env, js_label);
    *LOAD_BUILDER.lock().unwrap() = Some(LoadBuilder {
        label: if label.is_empty() {
            "games".to_string()
        } else {
            label
        },
        files: Vec::new(),
    });
    *LOAD_RESULT.lock().unwrap() = None;
}

pub unsafe fn handle_load_file(
    env: *mut ndk_sys::JNIEnv,
    js_name: ndk_sys::jstring,
    js_content: ndk_sys::jbyteArray,
) {
    let name = jstring_to_string(env, js_name);
    let content = jbyte_array_to_vec(env, js_content);
    if let Some(builder) = LOAD_BUILDER.lock().unwrap().as_mut() {
        builder
            .files
            .push((name, String::from_utf8_lossy(&content).into_owned()));
    }
}

pub unsafe fn handle_load_end(
    env: *mut ndk_sys::JNIEnv,
    status: ndk_sys::jint,
    js_message: ndk_sys::jstring,
) {
    let message = jstring_to_string(env, js_message);
    let builder = LOAD_BUILDER.lock().unwrap().take();
    let result = match (status, builder) {
        (1, Some(builder)) => DirectoryLoadResult::Directory {
            label: builder.label,
            files: builder.files,
        },
        (2, _) => DirectoryLoadResult::NoDirectory,
        _ => DirectoryLoadResult::Error(if message.is_empty() {
            "cannot read selected directory".to_string()
        } else {
            message
        }),
    };
    *LOAD_RESULT.lock().unwrap() = Some(result);
}
