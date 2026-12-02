use std::fs;
use std::io;
use std::path::PathBuf;

use super::SAVE_FILE;

/// Get the working directory for Monokrom files
/// - Debug mode: ./fs directory (relative to binary)
/// - Release mode: ~/.monokrom
pub fn get_working_directory() -> PathBuf {
    #[cfg(debug_assertions)]
    {
        let fs_dir = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("fs");
        if !fs_dir.exists() {
            fs::create_dir_all(&fs_dir).unwrap_or_else(|e| {
                panic!("Could not create working directory {:?}: {}", fs_dir, e)
            });
        }
        fs_dir
    }

    #[cfg(not(debug_assertions))]
    {
        if let Some(base_dirs) = directories::BaseDirs::new() {
            let monokrom_dir = base_dirs.home_dir().join(".monokrom");
            if !monokrom_dir.exists() {
                fs::create_dir_all(&monokrom_dir).unwrap_or_else(|e| {
                    panic!(
                        "Could not create working directory {:?}: {}",
                        monokrom_dir, e
                    )
                });
            }
            monokrom_dir
        } else {
            PathBuf::from(".")
        }
    }
}

/// List all files in the working directory (not directories)
pub fn list_files() -> io::Result<Vec<String>> {
    let dir = get_working_directory();
    let mut files = Vec::new();

    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() {
                if let Some(filename) = path.file_name() {
                    if let Some(name) = filename.to_str() {
                        if !name.starts_with('.') {
                            files.push(name.to_string());
                        }
                    }
                }
            }
        }
    }

    files.sort();
    Ok(files)
}

/// Read a file from the working directory
pub fn read_file(filename: &str) -> io::Result<String> {
    let path = get_working_directory().join(filename);
    fs::read_to_string(path)
}

/// Write a file to the working directory
pub fn write_file(filename: &str, content: &str) -> io::Result<()> {
    let dir = get_working_directory();

    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }

    let path = dir.join(filename);
    fs::write(path, content)
}

/// Delete a file from the working directory
pub fn delete_file(filename: &str) -> io::Result<()> {
    let path = get_working_directory().join(filename);
    fs::remove_file(path)
}

/// Read the persisted state file
pub fn read_save_file() -> io::Result<Vec<u8>> {
    fs::read(get_working_directory().join(SAVE_FILE))
}

/// Write the persisted state file
pub fn write_save_file(bytes: &[u8]) -> io::Result<()> {
    let dir = get_working_directory();

    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }

    fs::write(dir.join(SAVE_FILE), bytes)
}

/// Delete the persisted state file
pub fn clear_save_file() -> io::Result<()> {
    match fs::remove_file(get_working_directory().join(SAVE_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Duplicate a file in the working directory
/// Returns the name of the new file
pub fn duplicate_file(filename: &str) -> io::Result<String> {
    let dir = get_working_directory();
    let source_path = dir.join(filename);
    let content = fs::read_to_string(&source_path)?;
    let new_name = find_next_duplicate_name(filename);
    let dest_path = dir.join(&new_name);
    fs::write(dest_path, content)?;
    Ok(new_name)
}

/// Find the next available name for a duplicate file
fn find_next_duplicate_name(filename: &str) -> String {
    let dir = get_working_directory();
    let mut index = 0;
    loop {
        let candidate = format!("{}{}", filename, index);
        let candidate_path = dir.join(&candidate);
        if !candidate_path.exists() {
            return candidate;
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use crate::filesystem::storage::{
        clear_save_file, is_valid_filename, read_save_file, write_save_file, SAVE_TEST_LOCK,
    };

    #[test]
    fn test_is_valid_filename_empty() {
        assert!(!is_valid_filename(""));
    }

    #[test]
    fn test_is_valid_filename_simple() {
        assert!(is_valid_filename("hello"));
        assert!(is_valid_filename("hello.txt"));
        assert!(is_valid_filename("my_file_123"));
    }

    #[test]
    fn test_is_valid_filename_with_slash() {
        assert!(!is_valid_filename("path/to/file"));
        assert!(!is_valid_filename("path\\to\\file"));
    }

    #[test]
    fn test_is_valid_filename_special_names() {
        assert!(!is_valid_filename("."));
        assert!(!is_valid_filename(".."));
    }

    #[test]
    fn test_is_valid_filename_too_long() {
        let long_name = "a".repeat(256);
        assert!(!is_valid_filename(&long_name));

        let ok_name = "a".repeat(255);
        assert!(is_valid_filename(&ok_name));
    }

    #[test]
    fn test_is_valid_filename_spaces() {
        assert!(is_valid_filename("hello world"));
        assert!(is_valid_filename(" leading space"));
        assert!(is_valid_filename("trailing space "));
    }

    #[test]
    fn test_is_valid_filename_dots() {
        assert!(is_valid_filename("..."));
        assert!(is_valid_filename(".hidden"));
        assert!(is_valid_filename("file.name.txt"));
    }

    #[test]
    fn save_file_roundtrip() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file().unwrap();

        let data = [0x00, 0x01, 0x7F, 0x80, 0xAB, 0xFF];
        write_save_file(&data).unwrap();
        assert_eq!(read_save_file().unwrap(), data);

        clear_save_file().unwrap();
        assert!(read_save_file().is_err());
    }

    #[test]
    fn clear_missing_save_file_is_ok() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file().unwrap();
        clear_save_file().unwrap();
    }
}
