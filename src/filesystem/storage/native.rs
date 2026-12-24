use std::fs;
use std::io;
use std::path::PathBuf;

use super::{encode_save_id, is_valid_project_filename, SaveLocation};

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

pub fn project_save_location(id: String) -> SaveLocation {
    SaveLocation::new(id, get_working_directory())
}

/// List `.mkr` project files in the working directory (not directories)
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
                        if is_valid_project_filename(name) {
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

/// Read a `.mkr` project file from the working directory
pub fn read_file(filename: &str) -> io::Result<String> {
    validate_project_filename(filename)?;
    let path = get_working_directory().join(filename);
    fs::read_to_string(path)
}

/// Write a `.mkr` project file to the working directory
pub fn write_file(filename: &str, content: &str) -> io::Result<()> {
    validate_project_filename(filename)?;
    let dir = get_working_directory();

    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }

    let path = dir.join(filename);
    fs::write(path, content)
}

/// Delete a `.mkr` project file from the working directory
pub fn delete_file(filename: &str) -> io::Result<()> {
    validate_project_filename(filename)?;
    let path = get_working_directory().join(filename);
    fs::remove_file(path)
}

fn save_path(location: &SaveLocation) -> io::Result<PathBuf> {
    if location.id.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty save identity",
        ));
    }
    Ok(location
        .directory
        .join(format!("{}.save", encode_save_id(&location.id))))
}

/// Read the persisted state file for a game
pub fn read_save_file(location: &SaveLocation) -> io::Result<Vec<u8>> {
    fs::read(save_path(location)?)
}

/// Write the persisted state file for a game
pub fn write_save_file(location: &SaveLocation, bytes: &[u8]) -> io::Result<()> {
    let path = save_path(location)?;
    fs::write(path, bytes)
}

/// Delete the persisted state file for a game
pub fn clear_save_file(location: &SaveLocation) -> io::Result<()> {
    match fs::remove_file(save_path(location)?) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Duplicate a `.mkr` project file in the working directory
pub fn duplicate_file(filename: &str) -> io::Result<String> {
    validate_project_filename(filename)?;
    let dir = get_working_directory();
    let source_path = dir.join(filename);
    let content = fs::read_to_string(&source_path)?;
    let new_name = find_next_duplicate_name(filename);
    let dest_path = dir.join(&new_name);
    fs::write(dest_path, content)?;
    Ok(new_name)
}

/// Find the next available `.mkr` name for a duplicate file
fn find_next_duplicate_name(filename: &str) -> String {
    let dir = get_working_directory();
    let stem = filename.strip_suffix(".mkr").unwrap_or(filename);
    let mut index = 0;
    loop {
        let candidate = format!("{stem}{index}.mkr");
        let candidate_path = dir.join(&candidate);
        if !candidate_path.exists() {
            return candidate;
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::storage::{is_valid_filename, SAVE_TEST_LOCK};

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

    fn location(id: &str) -> SaveLocation {
        SaveLocation::new(id, get_working_directory())
    }

    #[test]
    fn save_file_roundtrip() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let location = location("roundtrip.mkr");
        clear_save_file(&location).unwrap();

        let data = [0x00, 0x01, 0x7F, 0x80, 0xAB, 0xFF];
        write_save_file(&location, &data).unwrap();
        assert_eq!(read_save_file(&location).unwrap(), data);

        clear_save_file(&location).unwrap();
        assert!(read_save_file(&location).is_err());
    }

    #[test]
    fn clear_missing_save_file_is_ok() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let location = location("missing.mkr");
        clear_save_file(&location).unwrap();
        clear_save_file(&location).unwrap();
    }

    #[test]
    fn save_files_are_isolated_by_identity() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let location_a = location("game a.mkr");
        let location_b = location("game b.mkr");
        clear_save_file(&location_a).unwrap();
        clear_save_file(&location_b).unwrap();

        write_save_file(&location_a, &[1, 2]).unwrap();
        write_save_file(&location_b, &[3, 4]).unwrap();
        assert_eq!(read_save_file(&location_a).unwrap(), vec![1, 2]);
        assert_eq!(read_save_file(&location_b).unwrap(), vec![3, 4]);

        clear_save_file(&location_a).unwrap();
        assert!(read_save_file(&location_a).is_err());
        assert_eq!(read_save_file(&location_b).unwrap(), vec![3, 4]);

        clear_save_file(&location_b).unwrap();
    }

    #[test]
    fn save_files_are_isolated_by_directory() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!("monokrom_save_test_{}", std::process::id()));
        let dir_a = base.join("a");
        let dir_b = base.join("b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let location_a = SaveLocation::new("same.mkr", &dir_a);
        let location_b = SaveLocation::new("same.mkr", &dir_b);
        write_save_file(&location_a, &[1]).unwrap();
        write_save_file(&location_b, &[2]).unwrap();
        assert_eq!(read_save_file(&location_a).unwrap(), vec![1]);
        assert_eq!(read_save_file(&location_b).unwrap(), vec![2]);
        assert!(dir_a.join("same.mkr.save").exists());
        assert!(dir_b.join("same.mkr.save").exists());

        clear_save_file(&location_a).unwrap();
        clear_save_file(&location_b).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn empty_save_identity_is_rejected() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let location = location("");
        assert!(write_save_file(&location, &[1]).is_err());
        assert!(read_save_file(&location).is_err());
        assert!(clear_save_file(&location).is_err());
    }

    #[test]
    fn project_storage_rejects_non_mkr_and_paths() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        assert!(write_file("game", "x").is_err());
        assert!(write_file("game.txt", "x").is_err());
        assert!(write_file("../escape.mkr", "x").is_err());
        assert!(write_file("path/game.mkr", "x").is_err());
        assert!(read_file("../escape.mkr").is_err());
        assert!(delete_file("other.txt").is_err());
    }

    #[test]
    fn list_files_only_shows_mkr() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let dir = get_working_directory();
        let mkr = "__list_test.mkr";
        let other = "__list_test.txt";
        std::fs::write(dir.join(mkr), "x").unwrap();
        std::fs::write(dir.join(other), "x").unwrap();
        let files = list_files().unwrap();
        assert!(files.iter().any(|f| f == mkr));
        assert!(!files.iter().any(|f| f == other));
        let _ = std::fs::remove_file(dir.join(mkr));
        let _ = std::fs::remove_file(dir.join(other));
    }

    #[test]
    fn duplicate_file_keeps_mkr_suffix() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let name = "__dup_test.mkr";
        let first = "__dup_test0.mkr";
        let second = "__dup_test1.mkr";
        let dir = get_working_directory();
        let _ = std::fs::remove_file(dir.join(name));
        let _ = std::fs::remove_file(dir.join(first));
        let _ = std::fs::remove_file(dir.join(second));
        write_file(name, "x").unwrap();
        let duplicate = duplicate_file(name).unwrap();
        assert_eq!(duplicate, first);
        assert!(duplicate_file(name).unwrap() == second);
        let _ = std::fs::remove_file(dir.join(name));
        let _ = std::fs::remove_file(dir.join(first));
        let _ = std::fs::remove_file(dir.join(second));
    }
}
