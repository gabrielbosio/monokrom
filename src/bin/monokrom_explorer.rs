use macroquad::prelude::*;

use monokrom::app::App;
use monokrom::launcher::parse_initial_directory;

#[cfg(target_os = "android")]
mod android_jni {
    use monokrom::android::{self, ndk_sys};

    #[no_mangle]
    pub extern "C" fn Java_monokrom_ExplorerBridge_nativeLoadBegin(
        env: *mut ndk_sys::JNIEnv,
        _class: ndk_sys::jclass,
        label: ndk_sys::jstring,
    ) {
        unsafe {
            android::handle_load_begin(env, label);
        }
    }

    #[no_mangle]
    pub extern "C" fn Java_monokrom_ExplorerBridge_nativeLoadFile(
        env: *mut ndk_sys::JNIEnv,
        _class: ndk_sys::jclass,
        name: ndk_sys::jstring,
        content: ndk_sys::jbyteArray,
    ) {
        unsafe {
            android::handle_load_file(env, name, content);
        }
    }

    #[no_mangle]
    pub extern "C" fn Java_monokrom_ExplorerBridge_nativeLoadEnd(
        env: *mut ndk_sys::JNIEnv,
        _class: ndk_sys::jclass,
        status: ndk_sys::jint,
        message: ndk_sys::jstring,
    ) {
        unsafe {
            android::handle_load_end(env, status, message);
        }
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Monokrom Explorer".to_string(),
        window_width: 480,
        window_height: 432,
        window_resizable: true,
        high_dpi: true,
        icon: Some(monokrom::icon::ICON),
        ..Default::default()
    }
}

fn initial_directory() -> Option<std::path::PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    let args = std::env::args().skip(1);
    #[cfg(target_arch = "wasm32")]
    let args = std::iter::empty();

    match parse_initial_directory(args) {
        Ok(directory) => directory,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let mut app = App::new_launcher(initial_directory()).await;

    loop {
        app.update();
        app.draw();
        app.process_audio();

        next_frame().await;
    }
}
