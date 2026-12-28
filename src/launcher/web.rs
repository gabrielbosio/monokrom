use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use sapp_jsutils::JsObject;

use super::PointerEvent;

extern "C" {
    fn monokrom_explorer_request_directory();
    fn monokrom_explorer_set_running(running: i32);
}

pub enum FolderUploadResult {
    Folder {
        label: String,
        files: Vec<(String, String)>,
    },
    Error(String),
}

struct PartialUpload {
    label: String,
    files: Vec<(String, String)>,
}

static POINTER_EVENTS: Mutex<VecDeque<PointerEvent>> = Mutex::new(VecDeque::new());
static UPLOAD_BUILDER: Mutex<Option<PartialUpload>> = Mutex::new(None);
static UPLOAD_RESULT: Mutex<Option<FolderUploadResult>> = Mutex::new(None);
static BROWSE_INTERCEPT: AtomicBool = AtomicBool::new(false);

pub fn request_directory_browse() {
    unsafe {
        monokrom_explorer_request_directory();
    }
}

pub fn set_running(running: bool) {
    unsafe {
        monokrom_explorer_set_running(if running { 1 } else { 0 });
    }
}

pub fn take_pointer_event() -> Option<PointerEvent> {
    POINTER_EVENTS.lock().unwrap().pop_front()
}

pub fn clear_pointer_events() {
    POINTER_EVENTS.lock().unwrap().clear();
}

pub fn set_browse_intercept(enabled: bool) {
    BROWSE_INTERCEPT.store(enabled, Ordering::Relaxed);
}

#[no_mangle]
pub extern "C" fn monokrom_explorer_browse_intercept() -> i32 {
    if BROWSE_INTERCEPT.load(Ordering::Relaxed) {
        1
    } else {
        0
    }
}

pub fn take_folder_upload() -> Option<FolderUploadResult> {
    UPLOAD_RESULT.lock().unwrap().take()
}

fn js_string(value: JsObject) -> String {
    let mut text = String::new();
    value.to_string(&mut text);
    text
}

#[no_mangle]
pub extern "C" fn monokrom_explorer_pointer_event(kind: i32, id: i32, x: i32, y: i32) {
    POINTER_EVENTS
        .lock()
        .unwrap()
        .push_back(PointerEvent { kind, id, x, y });
}

#[no_mangle]
pub extern "C" fn monokrom_explorer_upload_begin(js_label: JsObject) {
    let label = js_string(js_label);
    let label = if label.is_empty() {
        "folder".to_string()
    } else {
        label
    };
    *UPLOAD_BUILDER.lock().unwrap() = Some(PartialUpload {
        label,
        files: Vec::new(),
    });
    *UPLOAD_RESULT.lock().unwrap() = None;
}

#[no_mangle]
pub extern "C" fn monokrom_explorer_upload_file(js_name: JsObject, js_content: JsObject) {
    let name = js_string(js_name);
    let content = js_string(js_content);
    if let Some(upload) = UPLOAD_BUILDER.lock().unwrap().as_mut() {
        upload.files.push((name, content));
    }
}

#[no_mangle]
pub extern "C" fn monokrom_explorer_upload_end(status: i32) {
    let builder = UPLOAD_BUILDER.lock().unwrap().take();
    let result = match (status, builder) {
        (1, Some(upload)) => FolderUploadResult::Folder {
            label: upload.label,
            files: upload.files,
        },
        _ => FolderUploadResult::Error("could not read selected directory".to_string()),
    };
    *UPLOAD_RESULT.lock().unwrap() = Some(result);
}
