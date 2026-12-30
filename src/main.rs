use macroquad::prelude::*;

use monokrom::app::{self, App};
#[cfg(not(target_arch = "wasm32"))]
use monokrom::config::{MAP_REGION_SIZE, SPRITE_REGION_SIZE, WAVE_TABLE_REGION_SIZE};

#[cfg(not(target_arch = "wasm32"))]
use monokrom::compiler::bytecode::Bytecode;
use monokrom::filesystem;
#[cfg(not(target_arch = "wasm32"))]
use monokrom::vm::Vm;

#[cfg(target_arch = "wasm32")]
use monokrom::app::split_data_sections;
#[cfg(target_arch = "wasm32")]
use monokrom::compiler::compile;
#[cfg(target_arch = "wasm32")]
use monokrom::filesystem::web_io::{get_embedded_save_id, get_embedded_source};
#[cfg(target_arch = "wasm32")]
use monokrom::vm::Vm;

fn window_conf() -> Conf {
    Conf {
        window_title: "Monokrom".to_string(),
        window_width: 480,  // 3x native (fits 1024x600)
        window_height: 432, // 3x native
        window_resizable: true,
        high_dpi: true,
        icon: Some(monokrom::icon::ICON),
        ..Default::default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn detect_embedded_game() -> Option<Vm> {
    let exe = std::env::current_exe().ok()?;
    let save_dir = exe
        .parent()
        .map(|path| path.to_path_buf())
        .unwrap_or_default();
    let data = std::fs::read(&exe).ok()?;
    if data.len() < 8 {
        return None;
    }
    if &data[data.len() - 4..] != b"MKRM" {
        return None;
    }
    let payload_len =
        u32::from_le_bytes(data[data.len() - 8..data.len() - 4].try_into().ok()?) as usize;
    if data.len() < 8 + payload_len {
        return None;
    }
    let payload_start = data.len() - 8 - payload_len;
    let payload = &data[payload_start..data.len() - 8];
    if payload.len() < 4 {
        return None;
    }
    let id_len = u32::from_le_bytes(payload[..4].try_into().ok()?) as usize;
    if payload.len() < 4 + id_len + 4 {
        return None;
    }
    let save_id = std::str::from_utf8(&payload[4..4 + id_len]).ok()?;
    if save_id.is_empty() {
        return None;
    }
    let bc_len_start = 4 + id_len;
    let bc_len =
        u32::from_le_bytes(payload[bc_len_start..bc_len_start + 4].try_into().ok()?) as usize;
    let bc_start = bc_len_start + 4;
    if payload.len() < bc_start + bc_len {
        return None;
    }
    let bc = Bytecode::deserialize(&payload[bc_start..bc_start + bc_len]).ok()?;
    let mut vm = Vm::new(&bc, 0.0).ok()?;
    apply_data_sections(&mut vm, payload, bc_start + bc_len);
    vm.set_save_location(Some(filesystem::SaveLocation::new(save_id, save_dir)));
    Some(vm)
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_data_sections(vm: &mut Vm, payload: &[u8], data_start: usize) {
    let spr_start = data_start;
    let map_start = spr_start + SPRITE_REGION_SIZE;
    let waves_start = map_start + MAP_REGION_SIZE;
    let sfx_start = waves_start + WAVE_TABLE_REGION_SIZE;
    let sprites = payload
        .get(spr_start..spr_start + SPRITE_REGION_SIZE)
        .unwrap_or(&[]);
    let map = payload
        .get(map_start..map_start + MAP_REGION_SIZE)
        .unwrap_or(&[]);
    let waves = payload
        .get(waves_start..waves_start + WAVE_TABLE_REGION_SIZE)
        .unwrap_or(&[]);
    let sfx = payload.get(sfx_start..).unwrap_or(&[]);
    app::apply_project_data(&mut vm.memory, sprites, map, waves, sfx);
}

#[cfg(target_arch = "wasm32")]
fn detect_embedded_game() -> Option<Vm> {
    let full_source = get_embedded_source()?;
    let (source, spr, map, waves, sfx) = split_data_sections(&full_source);
    let bc = compile(source).ok()?;
    let mut vm = Vm::new(&bc, 0.0).ok()?;
    vm.set_save_location(get_embedded_save_id().map(filesystem::project_save_location));
    app::apply_project_data(
        &mut vm.memory,
        spr.as_slice(),
        map.as_slice(),
        waves.as_slice(),
        &sfx,
    );
    Some(vm)
}

#[macroquad::main(window_conf)]
async fn main() {
    let mut app = match detect_embedded_game() {
        Some(vm) => App::new_player(vm).await,
        None => App::new().await,
    };

    loop {
        app.update();
        app.draw();
        app.process_audio();

        next_frame().await;
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use monokrom::audio::format::{read_sfx_memory, Event, SoundData};
    use monokrom::compiler;
    use monokrom::config::MUSIC_CHANNELS;

    #[test]
    fn payload_loads_sfx_speeds() {
        let bc = compiler::compile("fn main()\nend").unwrap();
        let bc_bytes = bc.serialize();
        let mut data = SoundData::default();
        data.songs[3]
            .frames
            .push([Event::default(); MUSIC_CHANNELS]);
        data.songs[3].speed = 123;

        let save_id = "mygame";
        let mut payload = Vec::new();
        payload.extend(&(save_id.len() as u32).to_le_bytes());
        payload.extend(save_id.as_bytes());
        payload.extend(&(bc_bytes.len() as u32).to_le_bytes());
        payload.extend(&bc_bytes);
        payload.extend(&[0u8; SPRITE_REGION_SIZE]);
        payload.extend(&[0u8; MAP_REGION_SIZE]);
        payload.extend(&[0u8; WAVE_TABLE_REGION_SIZE]);
        payload.extend(&data.to_sfx_bytes());

        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let data_start = 4 + save_id.len() + 4 + bc_bytes.len();
        apply_data_sections(&mut vm, &payload, data_start);
        assert_eq!(vm.memory[monokrom::config::SFX_SPEED_TABLE_START + 3], 123);
        assert_eq!(vm.memory[monokrom::config::SONG_LENGTH_TABLE_START + 3], 1);
        assert_eq!(read_sfx_memory(&vm.memory), data.to_sfx_bytes());
    }
}
