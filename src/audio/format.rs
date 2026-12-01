use crate::config::{
    DEFAULT_SFX_SPEED, EVENT_SIZE, FRAME_POOL_SIZE, FRAME_POOL_START, FRAME_SIZE, MAX_SONG_COUNT,
    MAX_TOTAL_FRAMES, MUSIC_CHANNELS, SFX_LOOP_OFF, SFX_LOOP_START_TABLE_SIZE,
    SFX_LOOP_START_TABLE_START, SFX_SPEED_TABLE_SIZE, SFX_SPEED_TABLE_START,
    SONG_LENGTH_TABLE_SIZE, SONG_LENGTH_TABLE_START, WAVE_TABLE_COUNT, WAVE_TABLE_SIZE,
};

pub type Wave = [u8; WAVE_TABLE_SIZE];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub param: u8,
    pub volume_timbre: u8,
    pub extra: u8,
}

impl Event {
    pub fn volume(self) -> u8 {
        self.volume_timbre >> 4
    }

    pub fn timbre(self) -> u8 {
        self.volume_timbre & 0x0F
    }

    pub fn set_volume(&mut self, volume: u8) {
        self.volume_timbre = (self.volume_timbre & 0x0F) | ((volume & 0x0F) << 4);
    }

    pub fn set_timbre(&mut self, timbre: u8) {
        self.volume_timbre = (self.volume_timbre & 0xF0) | (timbre & 0x0F);
    }

    pub fn is_empty(self) -> bool {
        self.param == 0 && self.volume_timbre == 0 && self.extra == 0
    }

    pub fn to_bytes(self) -> [u8; EVENT_SIZE] {
        [self.param, self.volume_timbre, self.extra]
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        if bytes.len() < EVENT_SIZE {
            return Self::default();
        }
        Self {
            param: bytes[0],
            volume_timbre: bytes[1],
            extra: bytes[2],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
    pub frames: Vec<[Event; MUSIC_CHANNELS]>,
    pub speed: u8,
    pub loop_start: u8,
}

impl Song {
    pub fn new() -> Self {
        Self {
            frames: Vec::new(),
            speed: DEFAULT_SFX_SPEED,
            loop_start: SFX_LOOP_OFF,
        }
    }

    pub fn length(&self) -> usize {
        self.frames.len()
    }

    pub fn reset_loop_range(&mut self) {
        self.loop_start = SFX_LOOP_OFF;
    }

    pub fn normalize_loop(&mut self) {
        if self.frames.is_empty() {
            self.loop_start = SFX_LOOP_OFF;
            return;
        }
        if self.loop_start != SFX_LOOP_OFF {
            let last = (self.frames.len() - 1).min(u8::MAX as usize) as u8;
            self.loop_start = self.loop_start.min(last);
        }
    }

    pub fn loop_enabled(&self) -> bool {
        self.loop_start != SFX_LOOP_OFF
    }

    pub fn loop_range(&self) -> Option<(usize, usize)> {
        loop_range(self.loop_start, self.frames.len())
    }
}

pub fn loop_range(start: u8, length: usize) -> Option<(usize, usize)> {
    if start == SFX_LOOP_OFF || length == 0 {
        return None;
    }
    let start = start as usize;
    if start < length {
        Some((start, length - 1))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundData {
    pub waves: [Wave; WAVE_TABLE_COUNT],
    pub songs: Vec<Song>,
}

impl Default for SoundData {
    fn default() -> Self {
        let mut waves = [[0u8; WAVE_TABLE_SIZE]; WAVE_TABLE_COUNT];
        for byte in &mut waves[0][..8] {
            *byte = 0xFF;
        }
        let mut songs: Vec<Song> = (0..MAX_SONG_COUNT).map(|_| Song::new()).collect();
        songs[0]
            .frames
            .resize(8, [Event::default(); MUSIC_CHANNELS]);
        songs[0].reset_loop_range();
        Self { waves, songs }
    }
}

impl SoundData {
    pub fn used_frames(&self) -> usize {
        self.songs.iter().map(Song::length).sum()
    }

    pub fn unused_frames(&self) -> usize {
        MAX_TOTAL_FRAMES.saturating_sub(self.used_frames())
    }

    pub fn to_wave_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(WAVE_TABLE_COUNT * WAVE_TABLE_SIZE);
        for wave in &self.waves {
            bytes.extend_from_slice(wave);
        }
        bytes
    }

    pub fn set_wave_bytes(&mut self, bytes: &[u8]) {
        for (index, wave) in self.waves.iter_mut().enumerate() {
            let start = index * WAVE_TABLE_SIZE;
            if start + WAVE_TABLE_SIZE <= bytes.len() {
                wave.copy_from_slice(&bytes[start..start + WAVE_TABLE_SIZE]);
            }
        }
    }

    pub fn to_sfx_bytes(&self) -> Vec<u8> {
        let total_frames = self.used_frames().min(MAX_TOTAL_FRAMES);
        let speed_offset = SONG_LENGTH_TABLE_SIZE + total_frames * FRAME_SIZE;
        let loop_offset = speed_offset + SFX_SPEED_TABLE_SIZE;
        let mut bytes = vec![0u8; loop_offset + MAX_SONG_COUNT];
        for (index, song) in self.songs.iter().take(MAX_SONG_COUNT).enumerate() {
            bytes[index] = song.length().min(255) as u8;
        }
        let mut offset = SONG_LENGTH_TABLE_SIZE;
        'frames: for song in self.songs.iter().take(MAX_SONG_COUNT) {
            for frame in &song.frames {
                if offset + FRAME_SIZE > speed_offset {
                    break 'frames;
                }
                for event in frame {
                    bytes[offset..offset + EVENT_SIZE].copy_from_slice(&event.to_bytes());
                    offset += EVENT_SIZE;
                }
            }
        }
        bytes[speed_offset..loop_offset].copy_from_slice(&self.to_speed_bytes());
        for (index, song) in self.songs.iter().take(MAX_SONG_COUNT).enumerate() {
            bytes[loop_offset + index] = song.loop_start;
        }
        bytes
    }

    pub fn set_sfx_bytes(&mut self, bytes: &[u8]) {
        for song in &mut self.songs {
            song.frames.clear();
            song.loop_start = SFX_LOOP_OFF;
        }
        if bytes.len() < SONG_LENGTH_TABLE_SIZE {
            return;
        }
        let mut offset = SONG_LENGTH_TABLE_SIZE;
        for (index, song) in self.songs.iter_mut().take(MAX_SONG_COUNT).enumerate() {
            let length = bytes[index] as usize;
            let byte_len = length * FRAME_SIZE;
            if offset + byte_len > bytes.len() {
                break;
            }
            song.frames.reserve(length);
            for _ in 0..length {
                let mut frame = [Event::default(); MUSIC_CHANNELS];
                for cell in &mut frame {
                    *cell = Event::from_bytes(&bytes[offset..offset + EVENT_SIZE]);
                    offset += EVENT_SIZE;
                }
                song.frames.push(frame);
            }
        }
        for song in &mut self.songs {
            song.reset_loop_range();
        }
        let speed_offset = offset;
        self.set_speed_bytes(
            bytes
                .get(speed_offset..speed_offset + SFX_SPEED_TABLE_SIZE)
                .unwrap_or(&[]),
        );

        let loop_offset = speed_offset + SFX_SPEED_TABLE_SIZE;
        if let Some(starts) = bytes.get(loop_offset..loop_offset + SFX_LOOP_START_TABLE_SIZE) {
            for (index, song) in self.songs.iter_mut().take(MAX_SONG_COUNT).enumerate() {
                song.loop_start = starts[index];
                song.normalize_loop();
            }
        }
    }

    pub fn to_speed_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![DEFAULT_SFX_SPEED; SFX_SPEED_TABLE_SIZE];
        for (index, song) in self.songs.iter().take(SFX_SPEED_TABLE_SIZE).enumerate() {
            bytes[index] = song.speed.max(1);
        }
        bytes
    }

    pub fn set_speed_bytes(&mut self, bytes: &[u8]) {
        for (index, song) in self.songs.iter_mut().take(SFX_SPEED_TABLE_SIZE).enumerate() {
            let speed = bytes.get(index).copied().unwrap_or(DEFAULT_SFX_SPEED);
            song.speed = if speed == 0 { DEFAULT_SFX_SPEED } else { speed };
        }
    }

    pub fn append_to_source(&self, content: &mut String) {
        append_hex_section(content, "__wav__", &self.to_wave_bytes());
        if self.used_frames() > 0
            || self
                .songs
                .iter()
                .any(|song| song.speed != DEFAULT_SFX_SPEED)
        {
            append_hex_section(content, "__sfx__", &self.to_sfx_bytes());
        }
    }
}

pub fn write_sfx_memory(bytes: &[u8], memory: &mut [u8]) {
    let lengths =
        &mut memory[SONG_LENGTH_TABLE_START..SONG_LENGTH_TABLE_START + SONG_LENGTH_TABLE_SIZE];
    lengths.fill(0);
    let length_count = bytes.len().min(SONG_LENGTH_TABLE_SIZE);
    lengths[..length_count].copy_from_slice(&bytes[..length_count]);

    let total_frames = lengths
        .iter()
        .map(|byte| *byte as usize)
        .sum::<usize>()
        .min(MAX_TOTAL_FRAMES);
    let frame_bytes = total_frames * FRAME_SIZE;
    let frames = &mut memory[FRAME_POOL_START..FRAME_POOL_START + FRAME_POOL_SIZE];
    frames.fill(0);
    if bytes.len() > SONG_LENGTH_TABLE_SIZE {
        let available = bytes.len() - SONG_LENGTH_TABLE_SIZE;
        let copy_len = available.min(frame_bytes);
        frames[..copy_len]
            .copy_from_slice(&bytes[SONG_LENGTH_TABLE_SIZE..SONG_LENGTH_TABLE_SIZE + copy_len]);
    }

    let speeds = &mut memory[SFX_SPEED_TABLE_START..SFX_SPEED_TABLE_START + SFX_SPEED_TABLE_SIZE];
    speeds.fill(DEFAULT_SFX_SPEED);
    let speed_start = SONG_LENGTH_TABLE_SIZE + frame_bytes;
    if let Some(bytes) = bytes.get(speed_start..speed_start + SFX_SPEED_TABLE_SIZE) {
        speeds.copy_from_slice(bytes);
    }

    let loop_starts = &mut memory
        [SFX_LOOP_START_TABLE_START..SFX_LOOP_START_TABLE_START + SFX_LOOP_START_TABLE_SIZE];
    loop_starts.fill(SFX_LOOP_OFF);
    let loop_start = speed_start + SFX_SPEED_TABLE_SIZE;
    if let Some(starts) = bytes.get(loop_start..loop_start + SFX_LOOP_START_TABLE_SIZE) {
        loop_starts.copy_from_slice(starts);
    }
}

pub fn read_sfx_memory(memory: &[u8]) -> Vec<u8> {
    let lengths =
        &memory[SONG_LENGTH_TABLE_START..SONG_LENGTH_TABLE_START + SONG_LENGTH_TABLE_SIZE];
    let total_frames = lengths
        .iter()
        .map(|byte| *byte as usize)
        .sum::<usize>()
        .min(MAX_TOTAL_FRAMES);
    let loop_start =
        &memory[SFX_LOOP_START_TABLE_START..SFX_LOOP_START_TABLE_START + SFX_LOOP_START_TABLE_SIZE];
    let mut bytes = Vec::with_capacity(
        SONG_LENGTH_TABLE_SIZE + total_frames * FRAME_SIZE + SFX_SPEED_TABLE_SIZE + MAX_SONG_COUNT,
    );
    bytes.extend_from_slice(lengths);
    bytes
        .extend_from_slice(&memory[FRAME_POOL_START..FRAME_POOL_START + total_frames * FRAME_SIZE]);
    bytes.extend_from_slice(
        &memory[SFX_SPEED_TABLE_START..SFX_SPEED_TABLE_START + SFX_SPEED_TABLE_SIZE],
    );
    bytes.extend_from_slice(loop_start);
    bytes
}

fn append_hex_section(content: &mut String, marker: &str, bytes: &[u8]) {
    if bytes.iter().all(|&byte| byte == 0) {
        return;
    }
    content.push('\n');
    content.push_str(marker);
    content.push('\n');
    for chunk in bytes.chunks(16) {
        for byte in chunk {
            content.push_str(&format!("{byte:02x}"));
        }
        content.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_song_count_and_capacity() {
        let data = SoundData::default();
        assert_eq!(data.songs.len(), MAX_SONG_COUNT);
        assert_eq!(data.songs[0].length(), 8);
        assert_eq!(data.songs[0].loop_start, SFX_LOOP_OFF);
        assert!(!data.songs[0].loop_enabled());
        assert_eq!(data.used_frames(), 8);
        assert_eq!(data.unused_frames(), MAX_TOTAL_FRAMES - 8);
        assert_eq!(
            data.to_sfx_bytes().len(),
            SONG_LENGTH_TABLE_SIZE + 8 * FRAME_SIZE + SFX_SPEED_TABLE_SIZE + MAX_SONG_COUNT
        );
        assert_eq!(data.to_speed_bytes().len(), SFX_SPEED_TABLE_SIZE);
    }

    #[test]
    fn sfx_roundtrip() {
        let mut data = SoundData::default();
        data.songs[0].frames.clear();
        data.songs[0].reset_loop_range();
        data.songs[2].frames.resize(
            3,
            [Event {
                param: 0,
                volume_timbre: 0,
                extra: 0,
            }; MUSIC_CHANNELS],
        );
        data.songs[2].reset_loop_range();
        data.songs[2].frames[1][0] = Event {
            param: 34,
            volume_timbre: 0xC2,
            extra: 0x13,
        };
        data.songs[7]
            .frames
            .resize(2, [Event::default(); MUSIC_CHANNELS]);
        data.songs[7].reset_loop_range();
        data.songs[2].speed = 120;
        let bytes = data.to_sfx_bytes();
        assert_eq!(
            bytes.len(),
            SONG_LENGTH_TABLE_SIZE + 5 * FRAME_SIZE + SFX_SPEED_TABLE_SIZE + MAX_SONG_COUNT
        );
        let mut decoded = SoundData::default();
        decoded.set_sfx_bytes(&bytes);
        assert_eq!(decoded.songs[2].frames[1][0], data.songs[2].frames[1][0]);
        assert_eq!(decoded.songs[2].length(), 3);
        assert_eq!(decoded.songs[2].loop_start, SFX_LOOP_OFF);
        assert_eq!(decoded.songs[7].length(), 2);
        assert_eq!(decoded.songs[7].loop_start, SFX_LOOP_OFF);
        assert_eq!(decoded.songs[2].speed, 120);
        assert_eq!(decoded.used_frames(), 5);
    }

    #[test]
    fn sfx_loop_roundtrip() {
        let mut data = SoundData::default();
        data.songs[0].loop_start = 2;
        let bytes = data.to_sfx_bytes();
        assert_eq!(
            bytes.len(),
            SONG_LENGTH_TABLE_SIZE + 8 * FRAME_SIZE + SFX_SPEED_TABLE_SIZE + MAX_SONG_COUNT
        );
        let mut decoded = SoundData::default();
        decoded.set_sfx_bytes(&bytes);
        assert!(decoded.songs[0].loop_enabled());
        assert_eq!(decoded.songs[0].loop_start, 2);
        assert_eq!(decoded.songs[0].loop_range(), Some((2, 7)));
    }

    #[test]
    fn loop_range_uses_last_frame_and_off_sentinel() {
        assert_eq!(loop_range(0, 8), Some((0, 7)));
        assert_eq!(loop_range(3, 8), Some((3, 7)));
        assert_eq!(loop_range(7, 8), Some((7, 7)));
        assert_eq!(loop_range(8, 8), None);
        assert_eq!(loop_range(SFX_LOOP_OFF, 8), None);
        assert_eq!(loop_range(0, 0), None);
    }

    #[test]
    fn sfx_memory_roundtrip() {
        let mut data = SoundData::default();
        data.songs[2]
            .frames
            .resize(3, [Event::default(); MUSIC_CHANNELS]);
        data.songs[2].reset_loop_range();
        data.songs[2].frames[1][0] = Event {
            param: 34,
            volume_timbre: 0xC2,
            extra: 0x13,
        };
        let bytes = data.to_sfx_bytes();
        let mut memory = vec![0xAAu8; crate::config::MEMORY_SIZE];
        write_sfx_memory(&bytes, &mut memory);
        assert_eq!(read_sfx_memory(&memory), bytes);
        assert_eq!(memory[crate::config::SFX_FRAME_TABLE_START], 0xAA);
        assert_eq!(
            memory[crate::config::SFX_SPEED_TABLE_START],
            DEFAULT_SFX_SPEED
        );
        assert_eq!(memory[SFX_LOOP_START_TABLE_START], SFX_LOOP_OFF);
        assert_eq!(memory[SFX_LOOP_START_TABLE_START + 2], SFX_LOOP_OFF);
    }

    #[test]
    fn sfx_loop_memory_roundtrip() {
        let mut data = SoundData::default();
        data.songs[0].loop_start = 3;
        let bytes = data.to_sfx_bytes();
        let mut memory = vec![0u8; crate::config::MEMORY_SIZE];
        write_sfx_memory(&bytes, &mut memory);
        assert_eq!(memory[SFX_LOOP_START_TABLE_START], 3);
        assert_eq!(read_sfx_memory(&memory), bytes);
    }

    #[test]
    fn default_song_section_and_empty_section() {
        let data = SoundData::default();
        assert_eq!(
            data.to_sfx_bytes().len(),
            SONG_LENGTH_TABLE_SIZE + 8 * FRAME_SIZE + SFX_SPEED_TABLE_SIZE + MAX_SONG_COUNT
        );
        let mut content = String::new();
        data.append_to_source(&mut content);
        assert!(content.contains("__sfx__"));

        let mut empty = SoundData::default();
        for song in &mut empty.songs {
            song.frames.clear();
        }
        let mut content = String::new();
        empty.append_to_source(&mut content);
        assert!(!content.contains("__sfx__"));

        let mut loaded = SoundData::default();
        assert_eq!(loaded.songs[0].length(), 8);
        loaded.set_sfx_bytes(&[]);
        assert_eq!(loaded.songs[0].length(), 0);
    }

    #[test]
    fn wave_and_speed_roundtrip() {
        let mut data = SoundData::default();
        data.waves[3][0] = 0xAB;
        data.songs[5].speed = 120;
        let mut decoded = SoundData::default();
        decoded.set_wave_bytes(&data.to_wave_bytes());
        decoded.set_sfx_bytes(&data.to_sfx_bytes());
        assert_eq!(decoded.waves[3][0], 0xAB);
        assert_eq!(decoded.songs[5].speed, 120);
        assert_eq!(decoded.songs[0].speed, DEFAULT_SFX_SPEED);
    }

    #[test]
    fn event_bytes_roundtrip() {
        let event = Event {
            param: 73,
            volume_timbre: 0xF3,
            extra: 0x81,
        };
        assert_eq!(Event::from_bytes(&event.to_bytes()), event);
        assert_eq!(event.volume(), 15);
        assert_eq!(event.timbre(), 3);
    }
}
