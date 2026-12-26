use std::sync::Mutex;

extern "C" {
    fn monokrom_save_project(name: *const u8, name_len: u32, data: *const u8, data_len: u32);
    fn monokrom_export_game(name: *const u8, name_len: u32, html: *const u8, html_len: u32);
    fn monokrom_request_upload();
    fn monokrom_has_embedded_source() -> i32;
    fn monokrom_get_embedded_source() -> sapp_jsutils::JsObject;
    fn monokrom_get_save_id() -> sapp_jsutils::JsObject;
}

struct PendingSave {
    fallback_name: String,
    error: &'static str,
}

static PENDING_SAVE: Mutex<Option<PendingSave>> = Mutex::new(None);
static SAVE_RESULT: Mutex<Option<Result<Option<String>, String>>> = Mutex::new(None);
static PENDING_UPLOAD: Mutex<Option<(String, String)>> = Mutex::new(None);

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

fn begin_save(filename: &str, error: &'static str) {
    *SAVE_RESULT.lock().unwrap() = None;
    *PENDING_SAVE.lock().unwrap() = Some(PendingSave {
        fallback_name: filename.to_string(),
        error,
    });
}

/// Save an editable project file through a browser save dialog
pub fn save_project(filename: &str, content: &str) {
    begin_save(filename, "could not save project");
    unsafe {
        monokrom_save_project(
            filename.as_ptr(),
            filename.len() as u32,
            content.as_ptr(),
            content.len() as u32,
        );
    }
}

/// Bundle runtime files into an exported game and save it through a browser dialog
pub fn export_game(filename: &str, html: &str) {
    begin_save(filename, "could not export game");
    unsafe {
        monokrom_export_game(
            filename.as_ptr(),
            filename.len() as u32,
            html.as_ptr(),
            html.len() as u32,
        );
    }
}

/// Poll for the result of the most recent save operation.
/// Ok(Some(name)) completed, Ok(None) cancelled, Err(message) failed.
pub fn take_export_result() -> Option<Result<Option<String>, String>> {
    SAVE_RESULT.lock().unwrap().take()
}

/// Callback from JS when a save dialog operation finishes
#[no_mangle]
pub extern "C" fn monokrom_save_complete(status: i32, js_name: sapp_jsutils::JsObject) {
    let pending = PENDING_SAVE.lock().unwrap().take();
    let mut name = String::new();
    js_name.to_string(&mut name);
    let result = match status {
        1 => {
            if name.is_empty() {
                name = pending.map(|p| p.fallback_name).unwrap_or_default();
            }
            Ok(Some(name))
        }
        2 => Ok(None),
        _ => Err(pending
            .map(|p| p.error.to_string())
            .unwrap_or_else(|| "could not save file".to_string())),
    };
    *SAVE_RESULT.lock().unwrap() = Some(result);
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
