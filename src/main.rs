mod app;
mod audio;
mod compiler;
mod config;
mod editor;
mod filesystem;
mod input;
mod render;
mod terminal;
mod ui;
mod vm;

use macroquad::prelude::*;

use app::App;
use audio::format::write_sfx_memory;
use config::{
    APU_MASTER_VOLUME, APU_PANNING, MAP_REGION_SIZE, MAP_REGION_START, SPRITE_REGION_SIZE,
    SPRITE_REGION_START, WAVE_RAM_SIZE, WAVE_RAM_START, WAVE_TABLE_REGION_SIZE,
    WAVE_TABLE_REGION_START,
};

use vm::Vm;

#[cfg(not(target_arch = "wasm32"))]
use compiler::bytecode::Bytecode;

#[cfg(target_arch = "wasm32")]
use app::split_data_sections;
#[cfg(target_arch = "wasm32")]
use compiler::compile;
#[cfg(target_arch = "wasm32")]
use filesystem::web_io::{get_embedded_save_id, get_embedded_source};

fn window_conf() -> Conf {
    Conf {
        window_title: "Monokrom".to_string(),
        window_width: 480,  // 3x native (fits 1024x600)
        window_height: 432, // 3x native
        window_resizable: true,
        high_dpi: true,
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
    vm.memory[APU_MASTER_VOLUME] = 0xFF;
    vm.memory[APU_PANNING] = 0xFF;
    Some(vm)
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_data_sections(vm: &mut Vm, payload: &[u8], data_start: usize) {
    let spr_start = data_start;
    if payload.len() >= spr_start + SPRITE_REGION_SIZE {
        vm.memory[SPRITE_REGION_START..SPRITE_REGION_START + SPRITE_REGION_SIZE]
            .copy_from_slice(&payload[spr_start..spr_start + SPRITE_REGION_SIZE]);
    }
    let map_start = spr_start + SPRITE_REGION_SIZE;
    if payload.len() >= map_start + MAP_REGION_SIZE {
        vm.memory[MAP_REGION_START..MAP_REGION_START + MAP_REGION_SIZE]
            .copy_from_slice(&payload[map_start..map_start + MAP_REGION_SIZE]);
    }
    let waves_start = map_start + MAP_REGION_SIZE;
    if payload.len() >= waves_start + WAVE_TABLE_REGION_SIZE {
        vm.memory[WAVE_TABLE_REGION_START..WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE]
            .copy_from_slice(&payload[waves_start..waves_start + WAVE_TABLE_REGION_SIZE]);
        vm.memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]
            .copy_from_slice(&payload[waves_start..waves_start + WAVE_RAM_SIZE]);
    }
    let sfx_start = waves_start + WAVE_TABLE_REGION_SIZE;
    let sfx = if payload.len() > sfx_start {
        &payload[sfx_start..]
    } else {
        &[]
    };
    write_sfx_memory(sfx, &mut vm.memory);
}

#[cfg(target_arch = "wasm32")]
fn detect_embedded_game() -> Option<Vm> {
    let full_source = get_embedded_source()?;
    let (source, spr, map, waves, sfx) = split_data_sections(&full_source);
    let bc = compile(source).ok()?;
    let mut vm = Vm::new(&bc, 0.0).ok()?;
    vm.set_save_location(get_embedded_save_id().map(filesystem::project_save_location));
    vm.memory[SPRITE_REGION_START..SPRITE_REGION_START + SPRITE_REGION_SIZE].copy_from_slice(&spr);
    vm.memory[MAP_REGION_START..MAP_REGION_START + MAP_REGION_SIZE].copy_from_slice(&map);
    vm.memory[WAVE_TABLE_REGION_START..WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE]
        .copy_from_slice(&waves);
    write_sfx_memory(&sfx, &mut vm.memory);
    vm.memory[APU_MASTER_VOLUME] = 0xFF;
    vm.memory[APU_PANNING] = 0xFF;
    vm.memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]
        .copy_from_slice(&waves[..WAVE_RAM_SIZE]);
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
    use crate::audio::format::{read_sfx_memory, Event, SoundData};
    use crate::config::MUSIC_CHANNELS;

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
        assert_eq!(vm.memory[crate::config::SFX_SPEED_TABLE_START + 3], 123);
        assert_eq!(vm.memory[crate::config::SONG_LENGTH_TABLE_START + 3], 1);
        assert_eq!(read_sfx_memory(&vm.memory), data.to_sfx_bytes());
    }
}
