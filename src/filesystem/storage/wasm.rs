use std::io;

use super::{bytes_to_hex, hex_to_bytes, is_valid_project_filename, wasm_save_key, SaveLocation};

const KEY_PREFIX: &str = "mkr:";

fn validate_project_filename(filename: &str) -> io::Result<()> {
    if is_valid_project_filename(filename) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid project filename",
        ))
    }
}

pub fn project_save_location(id: String) -> SaveLocation {
    SaveLocation::new(id, std::path::PathBuf::new())
}

extern "C" {
    fn monokrom_storage_persistent() -> i32;
}

fn ensure_storage_persistent() -> io::Result<()> {
    if unsafe { monokrom_storage_persistent() } == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "browser storage unavailable",
        ));
    }
    Ok(())
}

fn prefixed(name: &str) -> String {
    format!("{}{}", KEY_PREFIX, name)
}

/// List `.mkr` project files stored in LocalStorage with mkr: prefix
pub fn list_files() -> io::Result<Vec<String>> {
    let storage = quad_storage::STORAGE.lock().unwrap();
    let mut files = Vec::new();
    for i in 0..storage.len() {
        if let Some(key) = storage.key(i) {
            if let Some(name) = key.strip_prefix(KEY_PREFIX) {
                if is_valid_project_filename(name) {
                    files.push(name.to_string());
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Read a `.mkr` project file from LocalStorage
pub fn read_file(filename: &str) -> io::Result<String> {
    validate_project_filename(filename)?;
    let storage = quad_storage::STORAGE.lock().unwrap();
    storage
        .get(&prefixed(filename))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file not found"))
}

/// Write a `.mkr` project file to LocalStorage
pub fn write_file(filename: &str, content: &str) -> io::Result<()> {
    validate_project_filename(filename)?;
    let mut storage = quad_storage::STORAGE.lock().unwrap();
    storage.set(&prefixed(filename), content);
    Ok(())
}

/// Delete a `.mkr` project file from LocalStorage
pub fn delete_file(filename: &str) -> io::Result<()> {
    validate_project_filename(filename)?;
    let mut storage = quad_storage::STORAGE.lock().unwrap();
    storage.remove(&prefixed(filename));
    Ok(())
}

/// Read the persisted state file for a game
pub fn read_save_file(location: &SaveLocation) -> io::Result<Vec<u8>> {
    ensure_storage_persistent()?;
    let key = wasm_save_key(&location.id)?;
    let storage = quad_storage::STORAGE.lock().unwrap();
    let content = storage
        .get(&key)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file not found"))?;
    hex_to_bytes(&content)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid save data"))
}

/// Write the persisted state file for a game
pub fn write_save_file(location: &SaveLocation, bytes: &[u8]) -> io::Result<()> {
    ensure_storage_persistent()?;
    let key = wasm_save_key(&location.id)?;
    {
        let mut storage = quad_storage::STORAGE.lock().unwrap();
        storage.set(&key, &bytes_to_hex(bytes));
    }
    ensure_storage_persistent()
}

/// Delete the persisted state file for a game
pub fn clear_save_file(location: &SaveLocation) -> io::Result<()> {
    ensure_storage_persistent()?;
    let key = wasm_save_key(&location.id)?;
    let mut storage = quad_storage::STORAGE.lock().unwrap();
    storage.remove(&key);
    Ok(())
}

/// Duplicate a `.mkr` project file in LocalStorage
pub fn duplicate_file(filename: &str) -> io::Result<String> {
    validate_project_filename(filename)?;
    let content = read_file(filename)?;
    let new_name = find_next_duplicate_name(filename);
    write_file(&new_name, &content)?;
    Ok(new_name)
}

/// Find the next available `.mkr` name for a duplicate file
fn find_next_duplicate_name(filename: &str) -> String {
    let storage = quad_storage::STORAGE.lock().unwrap();
    let stem = filename.strip_suffix(".mkr").unwrap_or(filename);
    let mut index = 0;
    loop {
        let candidate = format!("{stem}{index}.mkr");
        if storage.get(&prefixed(&candidate)).is_none() {
            return candidate;
        }
        index += 1;
    }
}
