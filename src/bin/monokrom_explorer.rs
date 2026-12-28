use macroquad::prelude::*;

use monokrom::app::App;
use monokrom::launcher::parse_initial_directory;

fn window_conf() -> Conf {
    Conf {
        window_title: "Monokrom Explorer".to_string(),
        window_width: 480,
        window_height: 432,
        window_resizable: true,
        high_dpi: true,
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
