use std::fs;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;

fn main() {
    lalrpop::process_root().unwrap();
    generate_icon();
}

fn generate_icon() {
    let source_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon.png");
    println!("cargo:rerun-if-changed={}", source_path.display());

    let source = image::open(&source_path).unwrap().to_rgba8();
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    for (size, file) in [
        (16, "icon_16.rgba"),
        (32, "icon_32.rgba"),
        (64, "icon_64.rgba"),
    ] {
        let resized = image::imageops::resize(&source, size, size, FilterType::Nearest);
        fs::write(out_dir.join(file), resized.into_raw()).unwrap();
    }
}
