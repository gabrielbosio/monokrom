use macroquad::prelude::Color;

// Tile dimensions
pub const TILE_WIDTH: u32 = 4;
pub const TILE_HEIGHT: u32 = 6;

// Screen dimensions in tiles
pub const SCREEN_TILES_X: u32 = 40;
pub const SCREEN_TILES_Y: u32 = 24;

// Screen dimensions in pixels (native resolution)
pub const SCREEN_WIDTH: u32 = SCREEN_TILES_X * TILE_WIDTH; // 160
pub const SCREEN_HEIGHT: u32 = SCREEN_TILES_Y * TILE_HEIGHT; // 144

// Color palette (4-color monochrome)
pub const COLOR_BLACK: Color = Color::new(0.0, 0.0, 0.0, 1.0);
pub const COLOR_DARK_GRAY: Color = Color::new(1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 1.0);
pub const COLOR_LIGHT_GRAY: Color = Color::new(2.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0, 1.0);
pub const COLOR_WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);

// Cursor blink rate (in seconds)
pub const CURSOR_BLINK_RATE: f64 = 0.5;

// Console frame pacing
pub const GAME_FPS: f64 = 60.0;
pub const GAME_FRAME_TIME: f64 = 1.0 / GAME_FPS;
pub const MAX_CATCH_UP_STEPS: u32 = 4;

// Scrollbar dimensions
pub const SCROLLBAR_WIDTH: u32 = 4;

// Editor area (accounting for potential scrollbars)
pub const EDITOR_TILES_X: u32 = SCREEN_TILES_X - 1; // 39 tiles for text, 1 for scrollbar
pub const EDITOR_TILES_Y: u32 = SCREEN_TILES_Y - 1; // 23 tiles for text, 1 for scrollbar

// Terminal
pub const TERMINAL_MAX_SCROLLBACK: usize = 200;

// Memory map
pub const MEMORY_SIZE: usize = 0x10000;

pub const PROGRAM_REGION_END: usize = 0x3000;

pub const VIDEO_REGION_START: usize = 0x3000;
pub const VIDEO_REGION_SIZE: usize = 0x1940;

pub const SCREEN_REGION_START: usize = VIDEO_REGION_START;
pub const SCREEN_REGION_SIZE: usize = 5760;
pub const SCREEN_STRIDE: usize = (SCREEN_WIDTH / 4) as usize;

pub const SCREEN_PALT: usize = 0x4680;
pub const SCREEN_BUTTONS: usize = 0x4681;
pub const SCREEN_PREV_BUTTONS: usize = 0x4682;
pub const SCREEN_REGISTERS_START: usize = 0x4680;
pub const SCREEN_REGISTERS_SIZE: usize = 128;

pub const FONT_REGION_START: usize = 0x4700;
pub const FONT_REGION_SIZE: usize = 576;
pub const FONT_FIRST_CHAR: u32 = 32;
pub const FONT_CHAR_COUNT: usize = 96;
pub const FONT_CHAR_WIDTH: usize = 4;
pub const FONT_CHAR_HEIGHT: usize = 6;
pub const FONT_CHAR_SIZE: usize = FONT_CHAR_HEIGHT;

// Sprites
pub const SPRITE_REGION_START: usize = 0x4A00;
pub const SPRITE_COUNT: usize = 384;
pub const SPRITE_SIZE: usize = 16; // bytes per sprite (8x8, 2bpp)
pub const SPRITE_REGION_SIZE: usize = SPRITE_COUNT * SPRITE_SIZE; // 6144

// Map
pub const MAP_REGION_START: usize = 0x6200;
pub const MAP_WIDTH: usize = 240;
pub const MAP_HEIGHT: usize = 96;
pub const MAP_REGION_SIZE: usize = MAP_WIDTH * MAP_HEIGHT; // 23040

// Audio
pub const MUSIC_CHANNELS: usize = 4;

pub const WAVE_TABLE_REGION_START: usize = 0xBC00;
pub const WAVE_TABLE_COUNT: usize = 64;
pub const WAVE_TABLE_SIZE: usize = 16; // 32 samples of 4 bits
pub const WAVE_TABLE_REGION_SIZE: usize = WAVE_TABLE_COUNT * WAVE_TABLE_SIZE; // 1024

pub const WAVE_RAM_START: usize = WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE;
pub const WAVE_RAM_SIZE: usize = 16;

pub const APU_REGION_START: usize = WAVE_RAM_START + WAVE_RAM_SIZE;
pub const APU_REGION_SIZE: usize = 16;
pub const APU_MASTER_VOLUME: usize = APU_REGION_START;
pub const APU_PANNING: usize = APU_REGION_START + 1;

pub const WAVE_REGION_START: usize = WAVE_TABLE_REGION_START;
pub const WAVE_REGION_SIZE: usize = WAVE_TABLE_REGION_SIZE + WAVE_RAM_SIZE + APU_REGION_SIZE;
pub const WAVE_REGION_END: usize = WAVE_REGION_START + WAVE_REGION_SIZE;

pub const MAX_SONG_COUNT: usize = 256;
pub const SFX_REGION_START: usize = 0xC100;
pub const SONG_LENGTH_TABLE_START: usize = SFX_REGION_START;
pub const SONG_LENGTH_TABLE_SIZE: usize = MAX_SONG_COUNT; // 256

pub const EVENT_SIZE: usize = 3;
pub const FRAME_SIZE: usize = MUSIC_CHANNELS * EVENT_SIZE; // 12

pub const SFX_METADATA_START: usize = SONG_LENGTH_TABLE_START;
pub const SFX_FRAME_TABLE_START: usize = SFX_METADATA_START + SONG_LENGTH_TABLE_SIZE;
pub const SFX_FRAME_TABLE_SIZE: usize = MAX_SONG_COUNT; // 256
pub const SFX_SPEED_TABLE_START: usize = SFX_FRAME_TABLE_START + SFX_FRAME_TABLE_SIZE;
pub const SFX_SPEED_TABLE_SIZE: usize = MAX_SONG_COUNT; // 256
pub const SFX_LOOP_START_TABLE_START: usize = SFX_SPEED_TABLE_START + SFX_SPEED_TABLE_SIZE;
pub const SFX_LOOP_START_TABLE_SIZE: usize = MAX_SONG_COUNT; // 256
pub const SFX_METADATA_SIZE: usize = SONG_LENGTH_TABLE_SIZE
    + SFX_FRAME_TABLE_SIZE
    + SFX_SPEED_TABLE_SIZE
    + SFX_LOOP_START_TABLE_SIZE; // 1024
pub const SFX_FRAME_INACTIVE: u8 = 0xFF;
pub const SFX_LOOP_OFF: u8 = 0xFF;

pub const FRAME_POOL_START: usize = 0xC500;
pub const FRAME_POOL_END: usize = 0xFFF8;
pub const FRAME_POOL_SIZE: usize = FRAME_POOL_END - FRAME_POOL_START; // 15096
pub const MAX_TOTAL_FRAMES: usize = 1258;
pub const SFX_REGION_SIZE: usize = FRAME_POOL_END - SFX_REGION_START; // 16120
pub const SFX_TAIL_SIZE: usize = MEMORY_SIZE - FRAME_POOL_END; // 8

pub const DEFAULT_SFX_SPEED: u8 = 60;

// Layout checks
const _: () = assert!(MEMORY_SIZE == 0x10000);
const _: () = assert!(SCREEN_REGION_SIZE == 5760);
const _: () = assert!(VIDEO_REGION_SIZE == 6464);
const _: () = assert!(VIDEO_REGION_START + VIDEO_REGION_SIZE == 0x4940);
const _: () = assert!(SPRITE_REGION_START == 0x4A00);
const _: () = assert!(SPRITE_REGION_START - (VIDEO_REGION_START + VIDEO_REGION_SIZE) == 0xC0);
const _: () = assert!(SPRITE_REGION_SIZE == 6144);
const _: () = assert!(SPRITE_REGION_START + SPRITE_REGION_SIZE == MAP_REGION_START);
const _: () = assert!(MAP_REGION_SIZE == 23040);
const _: () = assert!(MAP_REGION_START + MAP_REGION_SIZE == WAVE_REGION_START);
const _: () = assert!(WAVE_TABLE_REGION_START == 0xBC00);
const _: () = assert!(WAVE_TABLE_REGION_SIZE == 1024);
const _: () = assert!(WAVE_REGION_END == 0xC020);
const _: () = assert!(SFX_REGION_START == 0xC100);
const _: () = assert!(SFX_REGION_START - WAVE_REGION_END == 0xE0);
const _: () = assert!(SFX_METADATA_START + SFX_METADATA_SIZE == FRAME_POOL_START);
const _: () = assert!(FRAME_POOL_SIZE == 15096);
const _: () = assert!(MAX_TOTAL_FRAMES * FRAME_SIZE == FRAME_POOL_SIZE);
const _: () = assert!(SFX_REGION_START + SFX_REGION_SIZE == FRAME_POOL_END);
const _: () = assert!(FRAME_POOL_END + SFX_TAIL_SIZE == MEMORY_SIZE);
const _: () = assert!(SCREEN_REGION_START + SCREEN_REGION_SIZE == SCREEN_REGISTERS_START);
const _: () = assert!(SCREEN_REGISTERS_START + SCREEN_REGISTERS_SIZE == FONT_REGION_START);
const _: () =
    assert!(FONT_REGION_START + FONT_REGION_SIZE == VIDEO_REGION_START + VIDEO_REGION_SIZE);
const _: () = assert!(FONT_CHAR_COUNT * FONT_CHAR_SIZE == FONT_REGION_SIZE);

// All top-level regions start on a 0x100 boundary.
const _: () = assert!(PROGRAM_REGION_END.is_multiple_of(0x100));
const _: () = assert!(VIDEO_REGION_START.is_multiple_of(0x100));
const _: () = assert!(SPRITE_REGION_START.is_multiple_of(0x100));
const _: () = assert!(MAP_REGION_START.is_multiple_of(0x100));
const _: () = assert!(WAVE_REGION_START.is_multiple_of(0x100));
const _: () = assert!(SFX_REGION_START.is_multiple_of(0x100));
const _: () = assert!(FRAME_POOL_START.is_multiple_of(0x100));
