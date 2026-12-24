use std::sync::Mutex;

extern "C" {
    fn monokrom_download_file(name: *const u8, name_len: u32, data: *const u8, data_len: u32);
    fn monokrom_export_game(name: *const u8, name_len: u32, html: *const u8, html_len: u32);
    fn monokrom_request_upload();
    fn monokrom_has_embedded_source() -> i32;
    fn monokrom_get_embedded_source() -> sapp_jsutils::JsObject;
    fn monokrom_get_save_id() -> sapp_jsutils::JsObject;
}

static PENDING_UPLOAD: Mutex<Option<(String, String)>> = Mutex::new(None);
static PENDING_EXPORT_NAME: Mutex<Option<String>> = Mutex::new(None);
static EXPORT_RESULT: Mutex<Option<Result<String, String>>> = Mutex::new(None);

/// Check if this WASM instance has an embedded game source
pub fn get_embedded_source() -> Option<String> {
    unsafe {
        if monokrom_has_embedded_source() == 0 {
            return None;
        }
        let js_obj = monokrom_get_embedded_source();
        let mut source = String::new();
        js_obj.to_string(&mut source);
        if source.is_empty() {
            None
        } else {
            Some(source)
        }
    }
}

/// Get the save identity embedded in an exported game.
pub fn get_embedded_save_id() -> Option<String> {
    unsafe {
        let js_obj = monokrom_get_save_id();
        let mut id = String::new();
        js_obj.to_string(&mut id);
        if id.is_empty() {
            None
        } else {
            Some(id)
        }
    }
}

/// Trigger a browser file download
pub fn download(filename: &str, content: &str) {
    unsafe {
        monokrom_download_file(
            filename.as_ptr(),
            filename.len() as u32,
            content.as_ptr(),
            content.len() as u32,
        );
    }
}

/// Bundle runtime files into an exported game and trigger its download
pub fn export_game(filename: &str, html: &str) {
    *EXPORT_RESULT.lock().unwrap() = None;
    *PENDING_EXPORT_NAME.lock().unwrap() = Some(filename.to_string());
    unsafe {
        monokrom_export_game(
            filename.as_ptr(),
            filename.len() as u32,
            html.as_ptr(),
            html.len() as u32,
        );
    }
}

/// Poll for the result of the most recent game export
pub fn take_export_result() -> Option<Result<String, String>> {
    EXPORT_RESULT.lock().unwrap().take()
}

/// Callback from JS when game export bundling finishes
#[no_mangle]
pub extern "C" fn monokrom_export_complete(ok: i32) {
    let filename = PENDING_EXPORT_NAME
        .lock()
        .unwrap()
        .take()
        .unwrap_or_default();
    let result = if ok != 0 {
        Ok(filename)
    } else {
        Err("could not bundle runtime files".to_string())
    };
    *EXPORT_RESULT.lock().unwrap() = Some(result);
}

/// Open the browser file picker for uploading
pub fn request_upload() {
    unsafe {
        monokrom_request_upload();
    }
}

/// Poll for a pending upload result (called each frame)
pub fn take_pending_upload() -> Option<(String, String)> {
    PENDING_UPLOAD.lock().unwrap().take()
}

/// Callback from JS when a file has been read
#[no_mangle]
pub extern "C" fn monokrom_upload_complete(
    js_name: sapp_jsutils::JsObject,
    js_content: sapp_jsutils::JsObject,
) {
    let mut name = String::new();
    js_name.to_string(&mut name);
    let mut content = String::new();
    js_content.to_string(&mut content);
    *PENDING_UPLOAD.lock().unwrap() = Some((name, content));
}
