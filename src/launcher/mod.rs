use std::io;
use std::path::PathBuf;

use macroquad::prelude::*;

#[cfg(target_os = "android")]
use crate::android;
use crate::config::{
    COLOR_BLACK, COLOR_DARK_GRAY, COLOR_LIGHT_GRAY, COLOR_WHITE, SCREEN_HEIGHT, SCREEN_WIDTH,
    TILE_HEIGHT, TILE_WIDTH,
};
#[cfg(target_arch = "wasm32")]
use crate::filesystem;
use crate::filesystem::SaveLocation;
use crate::input::{
    is_modifier_pressed, is_shift_pressed, is_shortcut_modifier_pressed, should_key_fire,
};
use crate::render::DrawHelpers;

#[cfg(not(target_arch = "wasm32"))]
use crate::filesystem::is_valid_project_filename;
#[cfg(target_arch = "wasm32")]
pub mod web;

pub const LIST_TOP: f32 = 12.0;
pub const LIST_ROW_HEIGHT: f32 = 8.0;
pub const LIST_VISIBLE_ROWS: usize = 14;
pub const LIST_BOTTOM: f32 = LIST_TOP + LIST_ROW_HEIGHT * LIST_VISIBLE_ROWS as f32;
pub const BROWSE_TEXT_X: f32 = 2.0;
pub const BROWSE_TEXT_Y: f32 = 132.0;
pub const RUN_TEXT_X: f32 = 40.0;
pub const RUN_TEXT_Y: f32 = 132.0;
pub const BROWSE_TEXT: &str = "BROWSE";
pub const RUN_TEXT: &str = "RUN";
pub const BROWSE_HIT_LEFT: f32 = 0.0;
pub const BROWSE_HIT_RIGHT: f32 = 32.0;
pub const RUN_HIT_LEFT: f32 = 32.0;
pub const RUN_HIT_RIGHT: f32 = 64.0;
pub const BUTTON_HIT_TOP: f32 = 126.0;
pub const BUTTON_HIT_BOTTOM: f32 = SCREEN_HEIGHT as f32;
pub const DRAG_THRESHOLD: f32 = 3.0;
pub const BIG_STEP: isize = 8;
pub const HEADER_MAX_CHARS: usize = 38;
pub const LIST_NAME_MAX_CHARS: usize = 37;

#[derive(Clone, Debug)]
pub struct LaunchTarget {
    pub name: String,
    pub content: String,
    pub save_location: SaveLocation,
}

#[derive(Clone, Debug)]
enum EntrySource {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    File(PathBuf),
    #[cfg(target_arch = "wasm32")]
    BrowserFile(String),
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    Memory(String),
}

#[derive(Clone, Debug)]
struct GameEntry {
    name: String,
    key: String,
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    save_id: String,
    source: EntrySource,
}

impl GameEntry {
    fn load(&self) -> io::Result<String> {
        match &self.source {
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            EntrySource::File(path) => std::fs::read_to_string(path),
            #[cfg(target_arch = "wasm32")]
            EntrySource::BrowserFile(name) => filesystem::read_file(name),
            #[cfg(any(target_arch = "wasm32", target_os = "android"))]
            EntrySource::Memory(content) => Ok(content.clone()),
        }
    }

    fn save_location(&self) -> SaveLocation {
        match &self.source {
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            EntrySource::File(path) => SaveLocation::new(
                self.name.clone(),
                path.parent().map(PathBuf::from).unwrap_or_default(),
            ),
            #[cfg(target_arch = "wasm32")]
            EntrySource::BrowserFile(_) => SaveLocation::new(self.save_id.clone(), PathBuf::new()),
            #[cfg(any(target_arch = "wasm32", target_os = "android"))]
            EntrySource::Memory(_) => SaveLocation::new(self.save_id.clone(), PathBuf::new()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerEvent {
    pub kind: i32,
    pub id: i32,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PointerTarget {
    Browse,
    Run,
    Row(usize),
    Modal,
}

struct ActivePointer {
    id: i32,
    target: PointerTarget,
    start_y: f32,
    start_scroll: usize,
    dragging: bool,
}

pub struct Launcher {
    label: String,
    entries: Vec<GameEntry>,
    selected: usize,
    scroll: usize,
    error: Option<String>,
    pointer: Option<ActivePointer>,
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    directory: PathBuf,
    #[cfg(target_arch = "wasm32")]
    browser_storage: bool,
    #[cfg(target_os = "android")]
    pending_selection_key: Option<String>,
}

impl Launcher {
    pub fn new(initial_directory: Option<PathBuf>) -> Self {
        #[cfg_attr(target_os = "android", allow(unused_mut))]
        let mut launcher = Self {
            label: String::new(),
            entries: Vec::new(),
            selected: 0,
            scroll: 0,
            error: None,
            pointer: None,
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            directory: PathBuf::new(),
            #[cfg(target_arch = "wasm32")]
            browser_storage: false,
            #[cfg(target_os = "android")]
            pending_selection_key: None,
        };

        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        {
            let directory = initial_directory
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            launcher.set_directory(directory);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = initial_directory;
            launcher.browser_storage = true;
            launcher.label = "browser storage".to_string();
            launcher.load_browser_storage();
        }
        #[cfg(target_os = "android")]
        {
            let _ = initial_directory;
            android::load_saved_directory();
        }

        launcher
    }

    pub fn show_error(&mut self, message: impl Into<String>) {
        self.pointer = None;
        self.error = Some(message.into());
    }

    pub fn refresh(&mut self) {
        let previous_key = self
            .entries
            .get(self.selected)
            .map(|entry| entry.key.clone());

        #[cfg(target_os = "android")]
        {
            self.pending_selection_key = previous_key;
            android::load_saved_directory();
            return;
        }

        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        let result = scan_directory(&self.directory);
        #[cfg(target_arch = "wasm32")]
        let result = if self.browser_storage {
            scan_browser_storage()
        } else {
            Ok(self.entries.clone())
        };

        #[cfg(not(target_os = "android"))]
        match result {
            Ok(entries) => self.set_entries(entries, previous_key),
            Err(e) => self.show_error(format!("cannot read games: {e}")),
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub fn set_directory(&mut self, directory: PathBuf) {
        self.directory = directory;
        self.label = self.directory.display().to_string();
        self.pointer = None;
        self.error = None;
        match scan_directory(&self.directory) {
            Ok(entries) => {
                self.entries = entries;
                self.selected = 0;
                self.scroll = 0;
            }
            Err(e) => {
                self.entries.clear();
                self.selected = 0;
                self.scroll = 0;
                self.show_error(format!("cannot read {}: {e}", self.directory.display()));
            }
        }
    }

    fn set_entries(&mut self, entries: Vec<GameEntry>, previous_key: Option<String>) {
        self.entries = entries;
        self.pointer = None;
        self.error = None;

        if self.entries.is_empty() {
            self.selected = 0;
            self.scroll = 0;
            return;
        }

        self.selected = previous_key
            .and_then(|key| self.entries.iter().position(|entry| entry.key == key))
            .unwrap_or_else(|| self.selected.min(self.entries.len() - 1));
        self.ensure_selection_visible();
        self.clamp_scroll();
    }

    pub fn update(&mut self) -> Option<LaunchTarget> {
        #[cfg(target_arch = "wasm32")]
        {
            self.poll_web();
            web::set_browse_intercept(self.error.is_none() && self.pointer.is_none());
        }
        #[cfg(target_os = "android")]
        self.poll_android();

        self.scroll_with_wheel(mouse_wheel().1);

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(target) = self.poll_native_mouse() {
            return Some(target);
        }

        while let Some(event) = self.next_pointer_event() {
            if let Some(target) = self.handle_pointer_event(event) {
                return Some(target);
            }
        }

        self.handle_keyboard()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_native_mouse(&mut self) -> Option<LaunchTarget> {
        const MOUSE_ID: i32 = 0;
        let point = mouse_logical_position();

        if is_mouse_button_pressed(MouseButton::Left) {
            if let Some((x, y)) = point {
                if let Some(target) = self.handle_pointer_event(PointerEvent {
                    kind: 0,
                    id: MOUSE_ID,
                    x,
                    y,
                }) {
                    return Some(target);
                }
            }
        }

        if is_mouse_button_down(MouseButton::Left) {
            if let Some((x, y)) = point {
                if let Some(target) = self.handle_pointer_event(PointerEvent {
                    kind: 1,
                    id: MOUSE_ID,
                    x,
                    y,
                }) {
                    return Some(target);
                }
            }
        } else if is_mouse_button_released(MouseButton::Left) {
            let event = match point {
                Some((x, y)) => PointerEvent {
                    kind: 2,
                    id: MOUSE_ID,
                    x,
                    y,
                },
                None => PointerEvent {
                    kind: 3,
                    id: MOUSE_ID,
                    x: 0,
                    y: 0,
                },
            };
            return self.handle_pointer_event(event);
        }

        None
    }

    #[cfg(target_arch = "wasm32")]
    fn next_pointer_event(&mut self) -> Option<PointerEvent> {
        web::take_pointer_event()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn next_pointer_event(&mut self) -> Option<PointerEvent> {
        None
    }

    #[cfg(target_arch = "wasm32")]
    fn poll_web(&mut self) {
        if let Some(result) = web::take_folder_upload() {
            match result {
                web::FolderUploadResult::Folder { label, files } => {
                    self.browser_storage = false;
                    self.label = label.clone();
                    let mut entries: Vec<GameEntry> = files
                        .into_iter()
                        .filter(|(name, _)| is_game_filename(name))
                        .map(|(name, content)| GameEntry {
                            key: format!("folder:{label}:{name}"),
                            save_id: format!("explorer/folder/{label}/{name}"),
                            name,
                            source: EntrySource::Memory(content),
                        })
                        .collect();
                    entries.sort_by(|a, b| a.name.cmp(&b.name));
                    self.set_entries(entries, None);
                    self.selected = 0;
                    self.scroll = 0;
                }
                web::FolderUploadResult::Error(message) => self.show_error(message),
            }
        }
    }

    #[cfg(target_os = "android")]
    fn poll_android(&mut self) {
        let Some(result) = android::take_directory_load() else {
            return;
        };
        match result {
            android::DirectoryLoadResult::Directory { label, files } => {
                self.label = label;
                let mut entries: Vec<GameEntry> = files
                    .into_iter()
                    .filter(|(name, _)| is_game_filename(name))
                    .map(|(name, content)| GameEntry {
                        key: format!("android:{name}"),
                        save_id: name.clone(),
                        name,
                        source: EntrySource::Memory(content),
                    })
                    .collect();
                entries.sort_by(|a, b| a.name.cmp(&b.name));
                let previous_key = self.pending_selection_key.take();
                let existing_error = self.error.take();
                self.set_entries(entries, previous_key);
                if existing_error.is_some() {
                    self.error = existing_error;
                }
            }
            android::DirectoryLoadResult::NoDirectory => {
                self.label.clear();
                self.entries.clear();
                self.selected = 0;
                self.scroll = 0;
                self.error = None;
                self.pending_selection_key = None;
            }
            android::DirectoryLoadResult::Error(message) => {
                self.pending_selection_key = None;
                self.show_error(message);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn load_browser_storage(&mut self) {
        match scan_browser_storage() {
            Ok(entries) => {
                self.entries = entries;
                self.selected = 0;
                self.scroll = 0;
            }
            Err(e) => {
                self.entries.clear();
                self.show_error(format!("cannot read browser storage: {e}"));
            }
        }
    }

    fn handle_keyboard(&mut self) -> Option<LaunchTarget> {
        if self.error.is_some() {
            if is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::KpEnter)
                || is_key_pressed(KeyCode::Escape)
            {
                drain_char_queue();
                self.error = None;
            }
            return None;
        }

        if is_shortcut_modifier_pressed() && is_key_pressed(KeyCode::B) {
            drain_char_queue();
            self.browse_directory();
            return None;
        }

        if is_shortcut_modifier_pressed() && is_key_pressed(KeyCode::R) {
            drain_char_queue();
            return self.launch_selected();
        }

        if is_modifier_pressed() {
            return None;
        }

        let shift = is_shift_pressed();
        let step = if shift { BIG_STEP } else { 1 };

        if should_key_fire(KeyCode::Up, shift) {
            drain_char_queue();
            self.move_selection(-step);
        } else if should_key_fire(KeyCode::Down, shift) {
            drain_char_queue();
            self.move_selection(step);
        }

        if !shift && (is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter)) {
            drain_char_queue();
            return self.launch_selected();
        }

        None
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.entries.len();
        if len == 0 {
            return;
        }
        let current = self.selected.min(len - 1) as isize;
        self.selected = (current + delta).rem_euclid(len as isize) as usize;
        self.ensure_selection_visible();
    }

    fn scroll_with_wheel(&mut self, wheel_y: f32) {
        if self.error.is_some() || wheel_y == 0.0 {
            return;
        }
        let delta = if wheel_y > 0.0 { -1 } else { 1 };
        let max_scroll = self.entries.len().saturating_sub(LIST_VISIBLE_ROWS);
        self.scroll = (self.scroll as isize + delta).clamp(0, max_scroll as isize) as usize;
    }

    fn ensure_selection_visible(&mut self) {
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + LIST_VISIBLE_ROWS {
            self.scroll = self.selected + 1 - LIST_VISIBLE_ROWS;
        }
        self.clamp_scroll();
    }

    fn clamp_scroll(&mut self) {
        let max_scroll = self.entries.len().saturating_sub(LIST_VISIBLE_ROWS);
        self.scroll = self.scroll.min(max_scroll);
    }

    fn launch_selected(&mut self) -> Option<LaunchTarget> {
        let entry = self.entries.get(self.selected)?.clone();
        match entry.load() {
            Ok(content) => Some(LaunchTarget {
                name: entry.name.clone(),
                content,
                save_location: entry.save_location(),
            }),
            Err(e) => {
                self.show_error(format!("cannot read {}: {e}", entry.name));
                None
            }
        }
    }

    fn handle_pointer_event(&mut self, event: PointerEvent) -> Option<LaunchTarget> {
        let x = event.x as f32;
        let y = event.y as f32;
        match event.kind {
            0 => {
                if self.pointer.is_some() {
                    return None;
                }
                let target = if self.error.is_some() {
                    PointerTarget::Modal
                } else if hit_browse(x, y) {
                    PointerTarget::Browse
                } else if hit_run(x, y) {
                    PointerTarget::Run
                } else {
                    let row = list_row_at(y).and_then(|visible| {
                        let index = self.scroll + visible;
                        (index < self.entries.len()).then_some(index)
                    })?;
                    PointerTarget::Row(row)
                };
                self.pointer = Some(ActivePointer {
                    id: event.id,
                    target,
                    start_y: y,
                    start_scroll: self.scroll,
                    dragging: false,
                });
            }
            1 => {
                let pointer = self.pointer.as_mut()?;
                if pointer.id != event.id {
                    return None;
                }
                if matches!(pointer.target, PointerTarget::Row(_)) {
                    let dy = y - pointer.start_y;
                    if !pointer.dragging && dy.abs() >= DRAG_THRESHOLD {
                        pointer.dragging = true;
                    }
                    if pointer.dragging {
                        let start_scroll = pointer.start_scroll as f32;
                        let next = start_scroll - dy / LIST_ROW_HEIGHT;
                        self.scroll = next.round().max(0.0) as usize;
                        self.clamp_scroll();
                    }
                }
            }
            2 => {
                let pointer = self.pointer.take()?;
                if pointer.id != event.id {
                    self.pointer = Some(pointer);
                    return None;
                }
                match pointer.target {
                    PointerTarget::Modal => {
                        if self.error.is_some() {
                            self.error = None;
                        }
                    }
                    PointerTarget::Browse => {
                        if hit_browse(x, y) {
                            self.browse_directory();
                        }
                    }
                    PointerTarget::Run => {
                        if hit_run(x, y) {
                            return self.launch_selected();
                        }
                    }
                    PointerTarget::Row(row) if !pointer.dragging => {
                        if row < self.entries.len() {
                            self.selected = row;
                            self.ensure_selection_visible();
                            return self.launch_selected();
                        }
                    }
                    PointerTarget::Row(_) => {}
                }
            }
            3 if self.pointer.as_ref().is_some_and(|p| p.id == event.id) => {
                self.pointer = None;
            }
            _ => {}
        }
        None
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    fn browse_directory(&mut self) {
        drain_char_queue();
        let Some(path) = rfd::FileDialog::new()
            .set_title("Browse Games")
            .pick_folder()
        else {
            return;
        };
        drain_char_queue();
        self.set_directory(path);
    }

    #[cfg(target_arch = "wasm32")]
    fn browse_directory(&mut self) {
        drain_char_queue();
        web::request_directory_browse();
    }

    #[cfg(target_os = "android")]
    fn browse_directory(&mut self) {
        drain_char_queue();
        android::open_directory_picker();
    }

    pub fn draw(&self, helpers: &DrawHelpers) {
        #[cfg(target_arch = "wasm32")]
        web::set_browse_intercept(self.error.is_none() && self.pointer.is_none());

        let header = truncate_chars(&self.label, HEADER_MAX_CHARS);
        helpers.draw_text(&header, 1.0, 2.0, COLOR_LIGHT_GRAY);

        if self.entries.is_empty() {
            helpers.draw_text("(no games)", 6.0, LIST_TOP + 1.0, COLOR_LIGHT_GRAY);
        } else {
            for visible_row in 0..LIST_VISIBLE_ROWS {
                let index = self.scroll + visible_row;
                let Some(entry) = self.entries.get(index) else {
                    break;
                };
                let y = LIST_TOP + visible_row as f32 * LIST_ROW_HEIGHT;
                let name = truncate_chars(&entry.name, LIST_NAME_MAX_CHARS);
                if index == self.selected {
                    helpers.draw_rect(
                        2.0,
                        y,
                        SCREEN_WIDTH as f32 - 4.0,
                        LIST_ROW_HEIGHT,
                        COLOR_WHITE,
                    );
                    helpers.draw_text(&name, 4.0, y + 1.0, COLOR_BLACK);
                } else {
                    helpers.draw_text(&name, 4.0, y + 1.0, COLOR_WHITE);
                }
            }
            self.draw_scrollbar(helpers);
        }

        self.draw_browse_button(helpers);

        if let Some(error) = &self.error {
            self.draw_error(helpers, error);
        }
    }

    fn draw_browse_button(&self, helpers: &DrawHelpers) {
        draw_underlined_button(helpers, BROWSE_TEXT, BROWSE_TEXT_X, BROWSE_TEXT_Y);
        draw_underlined_button(helpers, RUN_TEXT, RUN_TEXT_X, RUN_TEXT_Y);
    }

    fn draw_scrollbar(&self, helpers: &DrawHelpers) {
        if self.entries.len() <= LIST_VISIBLE_ROWS {
            return;
        }
        let track_x = (SCREEN_WIDTH - 2) as f32;
        let track_top = LIST_TOP;
        let track_height = LIST_BOTTOM - LIST_TOP;
        helpers.draw_rect(track_x, track_top, 2.0, track_height, COLOR_DARK_GRAY);

        let visible_ratio = LIST_VISIBLE_ROWS as f32 / self.entries.len() as f32;
        let thumb_height = (track_height * visible_ratio).max(4.0);
        let max_scroll = self.entries.len() - LIST_VISIBLE_ROWS;
        let progress = if max_scroll == 0 {
            0.0
        } else {
            self.scroll as f32 / max_scroll as f32
        };
        let thumb_y = track_top + (track_height - thumb_height) * progress;
        helpers.draw_rect(track_x, thumb_y, 2.0, thumb_height, COLOR_WHITE);
    }

    fn draw_error(&self, helpers: &DrawHelpers, error: &str) {
        helpers.draw_dialog_frame(2.0, 2.0, 156.0, 140.0);
        let lines = wrap_text(error, 35, 16);
        for (index, line) in lines.iter().enumerate() {
            helpers.draw_text(
                line,
                6.0,
                8.0 + index as f32 * TILE_HEIGHT as f32,
                COLOR_WHITE,
            );
        }
        helpers.draw_text("Enter or tap to close", 37.0, 132.0, COLOR_LIGHT_GRAY);
    }
}

fn drain_char_queue() {
    while get_char_pressed().is_some() {}
}

#[cfg(not(target_arch = "wasm32"))]
fn mouse_logical_position() -> Option<(i32, i32)> {
    let (mouse_x, mouse_y) = mouse_position();
    let scale = (screen_width() / SCREEN_WIDTH as f32)
        .floor()
        .min((screen_height() / SCREEN_HEIGHT as f32).floor())
        .max(1.0);
    let origin_x = (screen_width() - SCREEN_WIDTH as f32 * scale) / 2.0;
    let origin_y = (screen_height() - SCREEN_HEIGHT as f32 * scale) / 2.0;
    let x = ((mouse_x - origin_x) / scale).floor() as i32;
    let y = ((mouse_y - origin_y) / scale).floor() as i32;
    (0..SCREEN_WIDTH as i32)
        .contains(&x)
        .then_some(())
        .and_then(|_| (0..SCREEN_HEIGHT as i32).contains(&y).then_some((x, y)))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn draw_underlined_button(helpers: &DrawHelpers, text: &str, x: f32, y: f32) {
    helpers.draw_text(text, x, y, COLOR_LIGHT_GRAY);
    helpers.draw_rect(
        x,
        y + TILE_HEIGHT as f32,
        TILE_WIDTH as f32 - 1.0,
        1.0,
        COLOR_LIGHT_GRAY,
    );
}

fn hit_browse(x: f32, y: f32) -> bool {
    (BROWSE_HIT_LEFT..BROWSE_HIT_RIGHT).contains(&x)
        && (BUTTON_HIT_TOP..BUTTON_HIT_BOTTOM).contains(&y)
}

fn hit_run(x: f32, y: f32) -> bool {
    (RUN_HIT_LEFT..RUN_HIT_RIGHT).contains(&x) && (BUTTON_HIT_TOP..BUTTON_HIT_BOTTOM).contains(&y)
}

fn list_row_at(y: f32) -> Option<usize> {
    if !(LIST_TOP..LIST_BOTTOM).contains(&y) {
        return None;
    }
    let row = ((y - LIST_TOP) / LIST_ROW_HEIGHT).floor() as usize;
    (row < LIST_VISIBLE_ROWS).then_some(row)
}

fn wrap_text(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();

    for raw_line in text.lines() {
        let chars: Vec<char> = raw_line.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        } else {
            for chunk in chars.chunks(width) {
                lines.push(chunk.iter().collect());
            }
        }
        if lines.len() >= max_lines {
            break;
        }
    }

    if lines.len() > max_lines {
        lines.truncate(max_lines);
    }
    if text.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn is_game_filename(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        is_valid_project_filename(name)
    }
    #[cfg(target_arch = "wasm32")]
    {
        name.ends_with(".mkr")
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn scan_directory(directory: &std::path::Path) -> io::Result<Vec<GameEntry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| is_game_filename(name))
            .map(|name| name.to_string())
        else {
            continue;
        };
        entries.push(GameEntry {
            key: path.to_string_lossy().into_owned(),
            name,
            source: EntrySource::File(path),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

#[cfg(target_arch = "wasm32")]
fn scan_browser_storage() -> io::Result<Vec<GameEntry>> {
    let mut entries = Vec::new();
    for name in filesystem::list_files()? {
        let key = format!("storage:{name}");
        let save_id = format!("explorer/storage/{name}");
        entries.push(GameEntry {
            key,
            save_id,
            source: EntrySource::BrowserFile(name.clone()),
            name,
        });
    }
    Ok(entries)
}

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
pub fn parse_initial_directory(
    _args: impl Iterator<Item = String>,
) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub fn parse_initial_directory(
    mut args: impl Iterator<Item = String>,
) -> Result<Option<PathBuf>, String> {
    let directory = args.next().map(PathBuf::from);
    if args.next().is_some() {
        return Err("usage: monokrom_explorer [directory]".to_string());
    }
    Ok(directory)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = TEST_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "monokrom_explorer_test_{}_{}_{}",
            name,
            std::process::id(),
            id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_game(dir: &std::path::Path, name: &str, content: &str) {
        std::fs::write(dir.join(name), content).unwrap();
    }

    #[test]
    fn scan_directory_filters_and_sorts_games() {
        let dir = temp_dir("scan");
        write_game(&dir, "zeta.mkr", "fn main()\nend");
        write_game(&dir, "alpha.mkr", "fn main()\nend");
        write_game(&dir, "notes.txt", "ignore");
        std::fs::write(dir.join("README"), "ignore").unwrap();
        std::fs::create_dir(dir.join("nested.mkr")).unwrap();
        write_game(&dir.join("nested.mkr"), "hidden.mkr", "fn main()\nend");

        let entries = scan_directory(&dir).unwrap();
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["alpha.mkr", "zeta.mkr"]);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_and_missing_directories() {
        let dir = temp_dir("empty");
        assert!(scan_directory(&dir).unwrap().is_empty());

        let launcher = Launcher::new(Some(dir.join("missing")));
        assert!(launcher.entries.is_empty());
        assert!(launcher.error.is_some());

        let launcher = Launcher::new(Some(dir.clone()));
        assert!(launcher.entries.is_empty());
        assert!(launcher.error.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn navigation_wraps_and_jumps() {
        let dir = temp_dir("navigation");
        for index in 0..30 {
            write_game(&dir, &format!("game_{index:02}.mkr"), "fn main()\nend");
        }
        let mut launcher = Launcher::new(Some(dir.clone()));
        assert_eq!(launcher.selected, 0);

        launcher.move_selection(-1);
        assert_eq!(launcher.selected, 29);
        assert_eq!(launcher.scroll, 16);

        launcher.move_selection(1);
        assert_eq!(launcher.selected, 0);
        assert_eq!(launcher.scroll, 0);

        launcher.move_selection(BIG_STEP);
        assert_eq!(launcher.selected, 8);
        assert_eq!(launcher.scroll, 0);

        launcher.move_selection(BIG_STEP);
        assert_eq!(launcher.selected, 16);
        assert_eq!(launcher.scroll, 3);

        launcher.move_selection(100);
        assert_eq!(launcher.selected, 26);
        assert_eq!(launcher.scroll, 13);

        launcher.move_selection(BIG_STEP);
        assert_eq!(launcher.selected, 4);
        assert_eq!(launcher.scroll, 4);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mouse_wheel_scrolls_without_moving_selection() {
        let dir = temp_dir("wheel");
        for index in 0..20 {
            write_game(&dir, &format!("game_{index:02}.mkr"), "fn main()\nend");
        }
        let mut launcher = Launcher::new(Some(dir.clone()));

        launcher.scroll_with_wheel(0.0);
        assert_eq!(launcher.scroll, 0);

        launcher.scroll_with_wheel(-1.0);
        assert_eq!(launcher.scroll, 1);
        assert_eq!(launcher.selected, 0);

        for _ in 0..10 {
            launcher.scroll_with_wheel(-1.0);
        }
        assert_eq!(launcher.scroll, 6);

        launcher.scroll_with_wheel(1.0);
        assert_eq!(launcher.scroll, 5);
        assert_eq!(launcher.selected, 0);

        launcher.show_error("bad");
        launcher.scroll_with_wheel(-1.0);
        assert_eq!(launcher.scroll, 5);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refresh_preserves_selection_by_key() {
        let dir = temp_dir("refresh");
        write_game(&dir, "a.mkr", "fn main()\nend");
        write_game(&dir, "b.mkr", "fn main()\nend");
        write_game(&dir, "c.mkr", "fn main()\nend");
        let mut launcher = Launcher::new(Some(dir.clone()));
        launcher.move_selection(1);
        assert_eq!(launcher.entries[launcher.selected].name, "b.mkr");

        write_game(&dir, "aa.mkr", "fn main()\nend");
        launcher.refresh();
        assert_eq!(launcher.entries[launcher.selected].name, "b.mkr");

        std::fs::remove_file(dir.join("b.mkr")).unwrap();
        launcher.refresh();
        assert_eq!(launcher.entries[launcher.selected].name, "c.mkr");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pointer_tap_launches_row_and_drag_scrolls_without_launch() {
        let dir = temp_dir("pointer");
        for index in 0..20 {
            write_game(&dir, &format!("game_{index:02}.mkr",), "fn main()\nend\n");
        }
        let mut launcher = Launcher::new(Some(dir.clone()));

        let row_y = (LIST_TOP + 2.0 * LIST_ROW_HEIGHT + 2.0) as i32;
        let target = launcher
            .handle_pointer_event(PointerEvent {
                kind: 0,
                id: 7,
                x: 20,
                y: row_y,
            })
            .or_else(|| {
                launcher.handle_pointer_event(PointerEvent {
                    kind: 2,
                    id: 7,
                    x: 20,
                    y: row_y,
                })
            })
            .unwrap();
        assert_eq!(launcher.selected, 2);
        assert_eq!(target.name, "game_02.mkr");

        let launcher = &mut launcher;
        launcher.pointer = None;
        assert!(launcher
            .handle_pointer_event(PointerEvent {
                kind: 0,
                id: 8,
                x: 20,
                y: row_y,
            })
            .is_none());
        assert!(launcher
            .handle_pointer_event(PointerEvent {
                kind: 1,
                id: 8,
                x: 20,
                y: row_y - (LIST_ROW_HEIGHT as i32 * 4),
            })
            .is_none());
        assert_eq!(launcher.scroll, 4);
        assert!(launcher
            .handle_pointer_event(PointerEvent {
                kind: 2,
                id: 8,
                x: 20,
                y: row_y - (LIST_ROW_HEIGHT as i32 * 4),
            })
            .is_none());
        assert_eq!(launcher.selected, 2);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pointer_tap_dismisses_modal_without_launching() {
        let dir = temp_dir("modal");
        write_game(&dir, "a.mkr", "fn main()\nend");
        let mut launcher = Launcher::new(Some(dir.clone()));
        launcher.show_error("bad game");

        let y = (LIST_TOP + 2.0) as i32;
        assert!(launcher
            .handle_pointer_event(PointerEvent {
                kind: 0,
                id: 1,
                x: 20,
                y,
            })
            .is_none());
        assert!(launcher
            .handle_pointer_event(PointerEvent {
                kind: 2,
                id: 1,
                x: 20,
                y,
            })
            .is_none());
        assert!(launcher.error.is_none());
        assert_eq!(launcher.selected, 0);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn launch_target_uses_project_directory_for_saves() {
        let dir = temp_dir("launch");
        write_game(&dir, "game.mkr", "fn main()\nend");
        let mut launcher = Launcher::new(Some(dir.clone()));
        let target = launcher.launch_selected().unwrap();
        assert_eq!(target.name, "game.mkr");
        assert_eq!(target.content, "fn main()\nend");
        assert_eq!(target.save_location.id, "game.mkr");
        assert_eq!(target.save_location.directory, dir);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn footer_button_hit_areas_do_not_overlap() {
        assert!(hit_browse(0.0, 126.0));
        assert!(hit_browse(31.0, 143.0));
        assert!(!hit_browse(32.0, 132.0));
        assert!(!hit_browse(10.0, 125.0));

        assert!(hit_run(32.0, 126.0));
        assert!(hit_run(63.0, 143.0));
        assert!(!hit_run(31.0, 132.0));
        assert!(!hit_run(64.0, 132.0));
        assert!(!hit_run(40.0, 125.0));
    }

    #[test]
    fn pointer_run_button_launches_selected_game() {
        let dir = temp_dir("run_button");
        write_game(&dir, "a.mkr", "fn main()\nend");
        write_game(&dir, "b.mkr", "fn main()\nend");
        let mut launcher = Launcher::new(Some(dir.clone()));
        launcher.move_selection(1);

        assert!(launcher
            .handle_pointer_event(PointerEvent {
                kind: 0,
                id: 1,
                x: 40,
                y: 132,
            })
            .is_none());
        let target = launcher
            .handle_pointer_event(PointerEvent {
                kind: 2,
                id: 1,
                x: 40,
                y: 132,
            })
            .unwrap();
        assert_eq!(target.name, "b.mkr");
        assert_eq!(launcher.selected, 1);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn parse_initial_directory_accepts_zero_or_one_argument() {
        assert_eq!(parse_initial_directory(std::iter::empty()).unwrap(), None);
        assert_eq!(
            parse_initial_directory(["games".to_string()].into_iter()).unwrap(),
            Some(PathBuf::from("games"))
        );
        assert!(parse_initial_directory(["a".to_string(), "b".to_string()].into_iter()).is_err());
    }
}
