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
use config::{
    APU_MASTER_VOLUME, APU_PANNING, MAP_REGION_START, SFX_REGION_SIZE, SFX_REGION_START,
    SPRITE_REGION_START, WAVE_RAM_SIZE, WAVE_RAM_START, WAVE_TABLE_REGION_SIZE,
    WAVE_TABLE_REGION_START,
};

#[cfg(not(target_arch = "wasm32"))]
use config::{FRAME_SIZE, MAX_TOTAL_FRAMES, SONG_LENGTH_TABLE_SIZE, UI_SECTION_SIZE};
use vm::Vm;

#[cfg(not(target_arch = "wasm32"))]
use compiler::bytecode::Bytecode;

#[cfg(target_arch = "wasm32")]
use app::split_data_sections;
#[cfg(target_arch = "wasm32")]
use compiler::compile;
#[cfg(target_arch = "wasm32")]
use filesystem::web_io::get_embedded_source;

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
    let data = std::fs::read(exe).ok()?;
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
    let bc_len = u32::from_le_bytes(payload[..4].try_into().ok()?) as usize;
    if payload.len() < 4 + bc_len {
        return None;
    }
    let bc = Bytecode::deserialize(&payload[4..4 + bc_len]).ok()?;
    let mut vm = Vm::new(&bc, 0.0).ok()?;
    apply_data_sections(&mut vm, payload, bc_len);
    vm.memory[APU_MASTER_VOLUME] = 0xFF;
    vm.memory[APU_PANNING] = 0xFF;
    Some(vm)
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_data_sections(vm: &mut Vm, payload: &[u8], bc_len: usize) {
    let spr_start = 4 + bc_len;
    if payload.len() >= spr_start + 4096 {
        vm.memory[SPRITE_REGION_START..SPRITE_REGION_START + 4096]
            .copy_from_slice(&payload[spr_start..spr_start + 4096]);
    }
    let map_start = spr_start + 4096;
    if payload.len() >= map_start + 4096 {
        vm.memory[MAP_REGION_START..MAP_REGION_START + 4096]
            .copy_from_slice(&payload[map_start..map_start + 4096]);
    }
    let waves_start = map_start + 4096;
    if payload.len() >= waves_start + WAVE_TABLE_REGION_SIZE {
        vm.memory[WAVE_TABLE_REGION_START..WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE]
            .copy_from_slice(&payload[waves_start..waves_start + WAVE_TABLE_REGION_SIZE]);
        vm.memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]
            .copy_from_slice(&payload[waves_start..waves_start + WAVE_RAM_SIZE]);
    }
    let sfx_start = waves_start + WAVE_TABLE_REGION_SIZE;
    let mut sfx_len = 0;
    if payload.len() >= sfx_start + SONG_LENGTH_TABLE_SIZE {
        let total_frames: usize = payload[sfx_start..sfx_start + SONG_LENGTH_TABLE_SIZE]
            .iter()
            .map(|byte| *byte as usize)
            .sum();
        sfx_len = SONG_LENGTH_TABLE_SIZE + total_frames.min(MAX_TOTAL_FRAMES) * FRAME_SIZE;
    }
    if payload.len() > sfx_start {
        vm.memory[SFX_REGION_START..SFX_REGION_START + SFX_REGION_SIZE].fill(0);
        let sfx_end = (sfx_start + sfx_len).min(payload.len());
        let sfx = &payload[sfx_start..sfx_end];
        let copy_len = sfx.len().min(SFX_REGION_SIZE);
        vm.memory[SFX_REGION_START..SFX_REGION_START + copy_len].copy_from_slice(&sfx[..copy_len]);
    }
    let ui_start = sfx_start + sfx_len;
    if payload.len() >= ui_start + UI_SECTION_SIZE {
        vm.set_sfx_speeds(&payload[ui_start..ui_start + UI_SECTION_SIZE]);
    }
}

#[cfg(target_arch = "wasm32")]
fn detect_embedded_game() -> Option<Vm> {
    let full_source = get_embedded_source()?;
    let (source, spr, map, waves, sfx, ui) = split_data_sections(&full_source);
    let bc = compile(source).ok()?;
    let mut vm = Vm::new(&bc, 0.0).ok()?;
    vm.set_sfx_speeds(&ui);
    vm.memory[SPRITE_REGION_START..SPRITE_REGION_START + 4096].copy_from_slice(&spr);
    vm.memory[MAP_REGION_START..MAP_REGION_START + 4096].copy_from_slice(&map);
    vm.memory[WAVE_TABLE_REGION_START..WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE]
        .copy_from_slice(&waves);
    vm.memory[SFX_REGION_START..SFX_REGION_START + SFX_REGION_SIZE].fill(0);
    let sfx_len = sfx.len().min(SFX_REGION_SIZE);
    vm.memory[SFX_REGION_START..SFX_REGION_START + sfx_len].copy_from_slice(&sfx[..sfx_len]);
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
    use crate::audio::format::{Event, SoundData};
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

        let mut payload = Vec::new();
        payload.extend(&(bc_bytes.len() as u32).to_le_bytes());
        payload.extend(&bc_bytes);
        payload.extend(&[0u8; 4096]);
        payload.extend(&[0u8; 4096]);
        payload.extend(&[0u8; WAVE_TABLE_REGION_SIZE]);
        payload.extend(&data.to_sfx_bytes());
        payload.extend(&data.to_ui_bytes());

        let mut vm = Vm::new(&bc, 0.0).unwrap();
        apply_data_sections(&mut vm, &payload, bc_bytes.len());
        assert_eq!(vm.sfx_speeds()[3], 123);
        assert_eq!(vm.memory[SFX_REGION_START + 3], 1);
    }
}
