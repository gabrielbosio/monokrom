use std::fs;
use std::io;
use std::path::PathBuf;

use super::{encode_save_id, is_valid_project_filename, validate_project_filename, SaveLocation};
use crate::android;

pub fn get_working_directory() -> PathBuf {
    let dir = android::files_dir();
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn project_save_location(id: String) -> SaveLocation {
    SaveLocation::new(id, PathBuf::new())
}

pub fn list_files() -> io::Result<Vec<String>> {
    let dir = get_working_directory();
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| is_valid_project_filename(name))
            {
                files.push(name.to_string());
            }
        }
    }
    files.sort();
    Ok(files)
}

pub fn read_file(filename: &str) -> io::Result<String> {
    validate_project_filename(filename)?;
    fs::read_to_string(get_working_directory().join(filename))
}

pub fn write_file(filename: &str, content: &str) -> io::Result<()> {
    validate_project_filename(filename)?;
    let dir = get_working_directory();
    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }
    fs::write(dir.join(filename), content)
}

pub fn delete_file(filename: &str) -> io::Result<()> {
    validate_project_filename(filename)?;
    fs::remove_file(get_working_directory().join(filename))
}

fn save_name(location: &SaveLocation) -> String {
    format!("{}.save", encode_save_id(&location.id))
}

pub fn read_save_file(location: &SaveLocation) -> io::Result<Vec<u8>> {
    android::read_save(&save_name(location))
}

pub fn write_save_file(location: &SaveLocation, bytes: &[u8]) -> io::Result<()> {
    android::write_save(&save_name(location), bytes)
}

pub fn clear_save_file(location: &SaveLocation) -> io::Result<()> {
    android::clear_save(&save_name(location))
}
