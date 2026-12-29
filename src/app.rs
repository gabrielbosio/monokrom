use macroquad::prelude::*;

use crate::audio::engine::{SoundEngine, DEFAULT_SAMPLE_RATE};
use crate::audio::format::{read_sfx_memory, write_sfx_memory, SoundData};
use crate::audio::output::AudioOutput;
use crate::compiler;
use crate::config::{
    APU_MASTER_VOLUME, APU_PANNING, COLOR_BLACK, COLOR_DARK_GRAY, COLOR_LIGHT_GRAY, COLOR_WHITE,
    CURSOR_BLINK_RATE, EDITOR_TILES_X, EDITOR_TILES_Y, GAME_FRAME_TIME, MAP_REGION_SIZE,
    MAP_REGION_START, MAX_CATCH_UP_STEPS, SCREEN_BUTTONS, SCREEN_HEIGHT, SCREEN_TILES_X,
    SCREEN_TILES_Y, SCREEN_WIDTH, SCROLLBAR_WIDTH, SPRITE_REGION_SIZE, SPRITE_REGION_START,
    TILE_HEIGHT, TILE_WIDTH, WAVE_RAM_SIZE, WAVE_RAM_START, WAVE_TABLE_REGION_SIZE,
    WAVE_TABLE_REGION_START,
};
use crate::editor::{
    operations, Cursor, CursorPosition, EditorCommand, History, MapEditor, Selection, SfxEditor,
    SpriteEditor, TextBuffer, WaveEditor,
};
use crate::filesystem;
use crate::input::{
    get_editor_action, get_terminal_action, is_shift_pressed, is_shortcut_modifier_pressed,
    EditorAction,
};
use crate::launcher::{LaunchTarget, Launcher};
use crate::render::highlight::{self, CharStyle};
use crate::render::{BitmapFont, DrawHelpers, ScrollbarState};
use crate::terminal::{complete, parse_command, TerminalCommand, TerminalState, COMMAND_NAMES};
use crate::ui::{ConfirmDialog, DialogResult, InputDialog, MessageDialog};
use crate::vm::{Vm, VmResult};

#[cfg(target_arch = "wasm32")]
use crate::filesystem::web_io;

const EXAMPLES: &[(&str, &str)] = &[
    ("bricks", include_str!("../examples/bricks.mkr")),
    ("crates", include_str!("../examples/crates.mkr")),
    ("tictactoe", include_str!("../examples/tictactoe.mkr")),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum PendingAction {
    #[default]
    None,
    NewFile,
    OpenNamed(String),
    #[cfg(not(target_os = "android"))]
    ImportSave,
}

struct EditorState {
    buffer: TextBuffer,
    cursor: Cursor,
    selection: Selection,
    history: History,
}

struct ViewState {
    scroll_x: usize,
    scroll_y: usize,
    scrollbar_state: ScrollbarState,
}

struct SearchState {
    query: String,
    replace_text: String,
    match_pos: Option<usize>,
    is_replacing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunOrigin {
    Editor,
    Standalone,
    Launcher,
}

/// Application state modes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMode {
    /// Terminal mode
    Terminal,
    /// Normal editing mode
    Editing,
    /// Save dialog open
    SaveDialog,
    /// Close confirmation dialog
    CloseConfirm,
    /// Find dialog open
    FindDialog,
    /// Replace dialog open
    ReplaceDialog,
    /// Go to line dialog
    GoToLineDialog,
    /// Message dialog (error/info)
    Message,
    /// Running a program
    Running,
    /// Sprite editor
    SpriteEditor,
    /// Map editor
    MapEditor,
    /// Wave editor
    WaveEditor,
    /// SFX editor
    SfxEditor,
    /// Standalone game launcher
    Launcher,
}

impl AppMode {
    fn is_editor_mode(self) -> bool {
        matches!(
            self,
            AppMode::Editing
                | AppMode::SpriteEditor
                | AppMode::MapEditor
                | AppMode::WaveEditor
                | AppMode::SfxEditor
        )
    }
}

const EDITOR_FUNCTION_SHORTCUTS: &[(KeyCode, AppMode)] = &[
    (KeyCode::F1, AppMode::Editing),
    (KeyCode::F2, AppMode::SpriteEditor),
    (KeyCode::F3, AppMode::MapEditor),
    (KeyCode::F4, AppMode::WaveEditor),
    (KeyCode::F5, AppMode::SfxEditor),
];

const EDITOR_DIGIT_SHORTCUTS: &[(KeyCode, AppMode)] = &[
    (KeyCode::Key1, AppMode::Editing),
    (KeyCode::Key2, AppMode::SpriteEditor),
    (KeyCode::Key3, AppMode::MapEditor),
    (KeyCode::Key4, AppMode::WaveEditor),
    (KeyCode::Key5, AppMode::SfxEditor),
];

pub struct App {
    editor: EditorState,
    view: ViewState,
    search: SearchState,
    terminal: TerminalState,

    // File state
    current_filename: Option<String>,
    is_modified: bool,

    // UI state
    mode: AppMode,
    last_editor: AppMode,
    input_dialog: InputDialog,
    confirm_dialog: ConfirmDialog,
    message_dialog: MessageDialog,
    message_return_mode: AppMode,
    save_return_mode: AppMode,
    pending_action: PendingAction,
    pending_import: Option<(String, String)>,
    #[cfg(target_arch = "wasm32")]
    export_save_reset_pending: bool,

    // Clipboard
    clipboard: operations::Clipboard,
    paste_cache: Option<String>,

    // Cursor blink
    cursor_blink_timer: f64,
    cursor_visible: bool,

    // Rendering
    font: BitmapFont,
    render_target: RenderTarget,
    game_texture: Texture2D,
    game_pixels: Vec<u8>,

    // Syntax highlighting
    highlight_styles: Vec<CharStyle>,
    highlight_valid: bool,

    // VM
    run_state: Option<Box<Vm>>,
    run_origin: RunOrigin,
    /// True while the Enter used to launch the program is still held, so it
    /// isn't delivered to the game.
    run_enter_held: bool,
    game_time_accumulator: f64,

    // Sprite editor
    sprite_editor: SpriteEditor,

    // Map editor
    map_editor: MapEditor,

    // Sound data and editors
    sound_data: SoundData,
    wave_editor: WaveEditor,
    sfx_editor: SfxEditor,

    // Audio
    audio_engine: SoundEngine,
    audio_output: Option<AudioOutput>,

    // Game explorer
    launcher: Option<Launcher>,
}

impl App {
    pub async fn new() -> Self {
        let mut t = TerminalState::new();
        t.push_output("monokrom");
        t.push_output("type 'help' for commands");
        t.push_output("");
        Self::init(AppMode::Terminal, t, None, RunOrigin::Editor).await
    }

    pub async fn new_player(vm: Vm) -> Self {
        Self::init(
            AppMode::Running,
            TerminalState::new(),
            Some(vm),
            RunOrigin::Standalone,
        )
        .await
    }

    pub async fn new_launcher(initial_directory: Option<std::path::PathBuf>) -> Self {
        let mut app = Self::init(
            AppMode::Launcher,
            TerminalState::new(),
            None,
            RunOrigin::Launcher,
        )
        .await;
        app.launcher = Some(Launcher::new(initial_directory));
        app
    }

    async fn init(
        mode: AppMode,
        terminal: TerminalState,
        mut run_state: Option<Vm>,
        run_origin: RunOrigin,
    ) -> Self {
        let sound_data = if let Some(vm) = run_state.as_mut() {
            let mut data = SoundData::default();
            data.set_wave_bytes(
                &vm.memory
                    [WAVE_TABLE_REGION_START..WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE],
            );
            data.set_sfx_bytes(&read_sfx_memory(&vm.memory));
            data
        } else {
            SoundData::default()
        };
        #[cfg(target_os = "android")]
        crate::android::init_context();
        let audio_output = AudioOutput::new();
        let sample_rate = audio_output
            .as_ref()
            .map(|output| output.sample_rate())
            .unwrap_or(DEFAULT_SAMPLE_RATE);
        let mut audio_engine = SoundEngine::new(sample_rate, sound_data.clone());
        if let Some(vm) = &run_state {
            let mut wave_ram = [0u8; WAVE_RAM_SIZE];
            wave_ram.copy_from_slice(&vm.memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]);
            let master = vm.memory[APU_MASTER_VOLUME];
            audio_engine.set_apu_state(
                master >> 4,
                master & 0x0F,
                vm.memory[APU_PANNING],
                wave_ram,
            );
        }

        let font = BitmapFont::new().await;
        let rt = render_target_ex(
            SCREEN_WIDTH,
            SCREEN_HEIGHT,
            RenderTargetParams {
                sample_count: 0,
                depth: false,
            },
        );
        rt.texture.set_filter(FilterMode::Nearest);
        let game_pixels = vec![0u8; SCREEN_WIDTH as usize * SCREEN_HEIGHT as usize * 4];
        let game_texture =
            Texture2D::from_rgba8(SCREEN_WIDTH as u16, SCREEN_HEIGHT as u16, &game_pixels);
        game_texture.set_filter(FilterMode::Nearest);
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        let clipboard = arboard::Clipboard::new().ok();
        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
        let clipboard: operations::Clipboard = None;

        Self {
            editor: EditorState {
                buffer: TextBuffer::new(),
                cursor: Cursor::new(),
                selection: Selection::new(),
                history: History::new(),
            },
            view: ViewState {
                scroll_x: 0,
                scroll_y: 0,
                scrollbar_state: ScrollbarState::default(),
            },
            search: SearchState {
                query: String::new(),
                replace_text: String::new(),
                match_pos: None,
                is_replacing: false,
            },
            terminal,

            current_filename: None,
            is_modified: false,

            mode,
            last_editor: AppMode::Editing,
            input_dialog: InputDialog::new(),
            confirm_dialog: ConfirmDialog::new(),
            message_dialog: MessageDialog::new(),
            message_return_mode: AppMode::Editing,
            save_return_mode: AppMode::Editing,
            pending_action: PendingAction::None,
            pending_import: None,
            #[cfg(target_arch = "wasm32")]
            export_save_reset_pending: false,

            clipboard,
            paste_cache: None,

            cursor_blink_timer: 0.0,
            cursor_visible: true,

            font,
            render_target: rt,
            game_texture,
            game_pixels,

            highlight_styles: Vec::new(),
            highlight_valid: false,

            run_state: run_state.map(Box::new),
            run_origin,
            run_enter_held: false,
            game_time_accumulator: 0.0,

            sprite_editor: SpriteEditor::new(),
            map_editor: MapEditor::new(),

            sound_data,
            wave_editor: WaveEditor::new(),
            sfx_editor: SfxEditor::new(),

            audio_engine,
            audio_output,

            launcher: None,
        }
    }

    fn is_in_search_mode(&self) -> bool {
        !self.search.query.is_empty()
    }

    fn switch_to_editor(&mut self, mode: AppMode) {
        if self.mode == mode {
            return;
        }
        if matches!(self.mode, AppMode::WaveEditor | AppMode::SfxEditor) {
            self.audio_engine.stop_all();
        }
        self.last_editor = mode;
        self.mode = mode;
    }

    fn apply_editor_shortcut(&mut self, shortcuts: &[(KeyCode, AppMode)]) -> bool {
        for &(key, mode) in shortcuts {
            if is_key_pressed(key) {
                while get_char_pressed().is_some() {}
                self.switch_to_editor(mode);
                return true;
            }
        }
        false
    }

    fn handle_editor_shortcut(&mut self) -> bool {
        if self.mode != AppMode::Terminal && !self.mode.is_editor_mode() {
            return false;
        }
        if !is_shortcut_modifier_pressed()
            && !is_shift_pressed()
            && self.apply_editor_shortcut(EDITOR_FUNCTION_SHORTCUTS)
        {
            return true;
        }
        if is_shortcut_modifier_pressed() && !is_shift_pressed() {
            return self.apply_editor_shortcut(EDITOR_DIGIT_SHORTCUTS);
        }
        false
    }

    /// After cursor movement: clear selection and ensure cursor is visible
    fn after_cursor_move(&mut self) {
        self.editor
            .selection
            .clear_and_sync(self.editor.cursor.position);
        self.ensure_cursor_visible();
    }

    /// Start selection if not already selecting
    fn start_selection(&mut self) {
        if self.editor.selection.anchor.is_none() {
            self.editor.selection.anchor = Some(self.editor.cursor.position);
        }
    }

    /// After expanding selection: sync selection cursor and ensure visible
    fn after_selection_move(&mut self) {
        self.editor.selection.cursor = self.editor.cursor.position;
        self.ensure_cursor_visible();
    }

    pub fn update(&mut self) {
        if self.mode == AppMode::Running {
            self.update_running();
            return;
        }
        if self.mode == AppMode::Launcher {
            self.update_launcher();
            return;
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(result) = web_io::take_export_result() {
            let reset_save = self.export_save_reset_pending;
            self.export_save_reset_pending = false;
            match result {
                Ok(Some(filename)) => {
                    if reset_save {
                        let save_id = strip_html_extension(&filename);
                        if let Err(e) = filesystem::clear_save_file(
                            &filesystem::project_save_location(save_id.to_string()),
                        ) {
                            self.terminal
                                .push_output(&format!("warning: could not clear saved state: {e}"));
                        }
                    }
                    self.terminal.push_output(&format!("exported: {filename}"));
                }
                Ok(None) => {}
                Err(e) => self.terminal.push_output(&format!("error: {e}")),
            }
        }

        #[cfg(target_arch = "wasm32")]
        if let Some((name, content)) = web_io::take_pending_upload() {
            self.begin_import(name, content);
        }

        if self.mode.is_editor_mode() {
            self.last_editor = self.mode;
        }

        if self.handle_editor_shortcut() {
            return;
        }

        if matches!(
            self.mode,
            AppMode::SpriteEditor | AppMode::MapEditor | AppMode::WaveEditor | AppMode::SfxEditor
        ) {
            self.update_asset_editor();
            return;
        }

        // Update cursor blink
        self.cursor_blink_timer += get_frame_time() as f64;
        if self.cursor_blink_timer >= CURSOR_BLINK_RATE {
            self.cursor_blink_timer = 0.0;
            self.cursor_visible = !self.cursor_visible;
        }

        match self.mode {
            AppMode::Terminal => self.update_terminal(),
            AppMode::Editing => self.update_editing(),
            AppMode::SaveDialog => self.update_save_dialog(),
            AppMode::CloseConfirm => self.update_close_confirm(),
            AppMode::FindDialog => self.update_find_dialog(),
            AppMode::ReplaceDialog => self.update_replace_dialog(),
            AppMode::GoToLineDialog => self.update_goto_line_dialog(),
            AppMode::Message => self.update_message_dialog(),
            AppMode::Launcher
            | AppMode::Running
            | AppMode::SpriteEditor
            | AppMode::MapEditor
            | AppMode::WaveEditor
            | AppMode::SfxEditor => {
                unreachable!()
            }
        }

        // Update scrollbar state
        let visible_cols = self.visible_cols();
        let visible_lines = self.visible_lines();
        self.view.scrollbar_state.update(
            self.editor.buffer.line_count().max(1),
            visible_lines,
            self.view.scroll_y,
            self.editor.buffer.max_line_width(),
            visible_cols,
            self.view.scroll_x,
        );

        // Recompute syntax highlighting if needed
        if !self.highlight_valid {
            let source = self.editor.buffer.to_string();
            self.highlight_styles = highlight::highlight(&source);
            self.highlight_valid = true;
        }
    }

    fn visible_cols(&self) -> usize {
        (if self.view.scrollbar_state.vertical_visible {
            EDITOR_TILES_X
        } else {
            SCREEN_TILES_X
        }) as usize
    }

    fn visible_lines(&self) -> usize {
        (if self.view.scrollbar_state.horizontal_visible {
            EDITOR_TILES_Y
        } else {
            SCREEN_TILES_Y
        }) as usize
    }

    fn update_editing(&mut self) {
        if let Some(action) = get_editor_action() {
            self.cursor_visible = true;
            self.cursor_blink_timer = 0.0;

            match action {
                EditorAction::InsertChar(_)
                | EditorAction::InsertNewline
                | EditorAction::InsertTab => self.handle_text_input(action),
                EditorAction::MoveLeft
                | EditorAction::MoveRight
                | EditorAction::MoveUp
                | EditorAction::MoveDown
                | EditorAction::MoveWordLeft
                | EditorAction::MoveWordRight
                | EditorAction::MoveToLineStart
                | EditorAction::MoveToLineEnd => self.handle_movement(action),
                EditorAction::SelectLeft
                | EditorAction::SelectRight
                | EditorAction::SelectUp
                | EditorAction::SelectDown
                | EditorAction::SelectWordLeft
                | EditorAction::SelectWordRight
                | EditorAction::SelectToLineStart
                | EditorAction::SelectToLineEnd
                | EditorAction::SelectAll => self.handle_selection(action),
                EditorAction::Backspace
                | EditorAction::BackspaceWord
                | EditorAction::Delete
                | EditorAction::DeleteWord
                | EditorAction::RemoveTab => self.handle_delete(action),
                EditorAction::Cut | EditorAction::Copy | EditorAction::Paste => {
                    self.handle_clipboard(action)
                }
                EditorAction::Undo | EditorAction::Redo => self.handle_history(action),
                EditorAction::ScrollUp
                | EditorAction::ScrollDown
                | EditorAction::ScrollLineUp
                | EditorAction::ScrollLineDown => self.handle_scroll(action),
                EditorAction::Save
                | EditorAction::Find
                | EditorAction::Replace
                | EditorAction::GoToLine => self.handle_file_action(action),
                EditorAction::RunProgram => self.run_program(),
                EditorAction::DialogCancel => {
                    if !self.search.query.is_empty() {
                        self.search.query.clear();
                        self.search.replace_text.clear();
                        self.search.match_pos = None;
                        self.search.is_replacing = false;
                        self.editor.selection.clear();
                    } else {
                        self.mode = AppMode::Terminal;
                    }
                }
                _ => {}
            }
        }
    }

    fn handle_text_input(&mut self, action: EditorAction) {
        match action {
            EditorAction::InsertChar(c) => {
                if self.is_in_search_mode() {
                    return;
                }
                operations::insert_char(
                    &mut self.editor.buffer,
                    &mut self.editor.cursor,
                    &mut self.editor.selection,
                    &mut self.editor.history,
                    c,
                );
                self.is_modified = true;
                self.highlight_valid = false;
                self.ensure_cursor_visible();
            }
            EditorAction::InsertNewline => {
                if self.search.is_replacing && self.search.match_pos.is_some() {
                    self.replace_and_find_next();
                    return;
                }
                if self.is_in_search_mode() {
                    self.find_next();
                    return;
                }
                operations::insert_newline(
                    &mut self.editor.buffer,
                    &mut self.editor.cursor,
                    &mut self.editor.selection,
                    &mut self.editor.history,
                );
                self.smart_indent();
                self.is_modified = true;
                self.highlight_valid = false;
                self.ensure_cursor_visible();
            }
            EditorAction::InsertTab => {
                if self.is_in_search_mode() {
                    return;
                }
                let multiline = self
                    .editor
                    .selection
                    .get_ordered_positions()
                    .is_some_and(|(s, e)| s.line != e.line);
                if multiline {
                    operations::indent_lines(
                        &mut self.editor.buffer,
                        &mut self.editor.cursor,
                        &mut self.editor.selection,
                        &mut self.editor.history,
                    );
                } else {
                    self.editor
                        .history
                        .push(&self.editor.buffer, self.editor.cursor.position);
                    if let Some((start, end)) = self.editor.selection.get_range(&self.editor.buffer)
                    {
                        if start != end {
                            let (line, col) = self.editor.buffer.char_to_line_col(start);
                            self.editor.buffer.delete_range(start, end);
                            self.editor.cursor.set_position(line, col);
                            self.editor.selection.clear();
                        }
                    }
                    let idx = self.editor.cursor.char_index(&self.editor.buffer);
                    self.editor.buffer.insert(idx, "  ");
                    self.editor
                        .cursor
                        .set_position(self.editor.cursor.line(), self.editor.cursor.col() + 2);
                }
                self.is_modified = true;
                self.highlight_valid = false;
                self.ensure_cursor_visible();
            }
            _ => {}
        }
    }

    fn handle_movement(&mut self, action: EditorAction) {
        match action {
            EditorAction::MoveLeft => self.editor.cursor.move_left(&self.editor.buffer),
            EditorAction::MoveRight => self.editor.cursor.move_right(&self.editor.buffer),
            EditorAction::MoveUp => self.editor.cursor.move_up(&self.editor.buffer),
            EditorAction::MoveDown => self.editor.cursor.move_down(&self.editor.buffer),
            EditorAction::MoveWordLeft => self.editor.cursor.move_word_left(&self.editor.buffer),
            EditorAction::MoveWordRight => self.editor.cursor.move_word_right(&self.editor.buffer),
            EditorAction::MoveToLineStart => self.editor.cursor.move_to_line_start(),
            EditorAction::MoveToLineEnd => self.editor.cursor.move_to_line_end(&self.editor.buffer),
            _ => return,
        }
        self.after_cursor_move();
    }

    fn handle_selection(&mut self, action: EditorAction) {
        if action == EditorAction::SelectAll {
            self.editor.selection.anchor = Some(CursorPosition::new(0, 0));
            let last_line = self.editor.buffer.line_count().saturating_sub(1);
            let last_col = self.editor.buffer.line_len(last_line);
            self.editor.cursor.set_position(last_line, last_col);
            self.editor.selection.cursor = self.editor.cursor.position;
            return;
        }
        self.start_selection();
        match action {
            EditorAction::SelectLeft => self.editor.cursor.move_left(&self.editor.buffer),
            EditorAction::SelectRight => self.editor.cursor.move_right(&self.editor.buffer),
            EditorAction::SelectUp => self.editor.cursor.move_up(&self.editor.buffer),
            EditorAction::SelectDown => self.editor.cursor.move_down(&self.editor.buffer),
            EditorAction::SelectWordLeft => self.editor.cursor.move_word_left(&self.editor.buffer),
            EditorAction::SelectWordRight => {
                self.editor.cursor.move_word_right(&self.editor.buffer)
            }
            EditorAction::SelectToLineStart => self.editor.cursor.move_to_line_start(),
            EditorAction::SelectToLineEnd => {
                self.editor.cursor.move_to_line_end(&self.editor.buffer)
            }
            _ => return,
        }
        self.after_selection_move();
    }

    fn handle_delete(&mut self, action: EditorAction) {
        if self.is_in_search_mode() {
            return;
        }
        match action {
            EditorAction::Backspace => operations::delete_before(
                &mut self.editor.buffer,
                &mut self.editor.cursor,
                &mut self.editor.selection,
                &mut self.editor.history,
            ),
            EditorAction::BackspaceWord => operations::delete_word_before(
                &mut self.editor.buffer,
                &mut self.editor.cursor,
                &mut self.editor.selection,
                &mut self.editor.history,
            ),
            EditorAction::Delete => operations::delete_at(
                &mut self.editor.buffer,
                &mut self.editor.cursor,
                &mut self.editor.selection,
                &mut self.editor.history,
            ),
            EditorAction::DeleteWord => operations::delete_word_after(
                &mut self.editor.buffer,
                &mut self.editor.cursor,
                &mut self.editor.selection,
                &mut self.editor.history,
            ),
            EditorAction::RemoveTab => {
                let multiline = self
                    .editor
                    .selection
                    .get_ordered_positions()
                    .is_some_and(|(s, e)| s.line != e.line);
                if multiline {
                    operations::dedent_lines(
                        &mut self.editor.buffer,
                        &mut self.editor.cursor,
                        &mut self.editor.selection,
                        &mut self.editor.history,
                    );
                } else {
                    operations::dedent(
                        &mut self.editor.buffer,
                        &mut self.editor.cursor,
                        &mut self.editor.history,
                    );
                }
            }
            _ => return,
        }
        self.is_modified = true;
        self.highlight_valid = false;
        self.ensure_cursor_visible();
    }

    fn handle_clipboard(&mut self, action: EditorAction) {
        match action {
            EditorAction::Cut => {
                if self.is_in_search_mode() {
                    return;
                }
                let (text, clipboard_ok) = operations::cut_selection(
                    &mut self.editor.buffer,
                    &mut self.editor.cursor,
                    &mut self.editor.selection,
                    &mut self.editor.history,
                    &mut self.clipboard,
                );
                if let Some(ref text) = text {
                    self.paste_cache = Some(text.clone());
                    self.is_modified = true;
                    self.highlight_valid = false;
                    if !clipboard_ok && self.clipboard.is_some() {
                        self.show_message("Warning: Clipboard error");
                    }
                }
            }
            EditorAction::Copy => {
                let (text, clipboard_ok) = operations::copy_selection(
                    &self.editor.buffer,
                    &self.editor.selection,
                    &mut self.clipboard,
                );
                if let Some(ref text) = text {
                    self.paste_cache = Some(text.clone());
                    if !clipboard_ok && self.clipboard.is_some() {
                        self.show_message("Warning: Clipboard error");
                    }
                }
            }
            EditorAction::Paste => {
                if self.is_in_search_mode() {
                    return;
                }
                operations::refresh_system_clipboard(&mut self.paste_cache);
                if let Some(text) = self.paste_cache.as_deref() {
                    operations::paste(
                        &mut self.editor.buffer,
                        &mut self.editor.cursor,
                        &mut self.editor.selection,
                        &mut self.editor.history,
                        text,
                    );
                    self.is_modified = true;
                    self.highlight_valid = false;
                    self.ensure_cursor_visible();
                }
            }
            _ => {}
        }
    }

    fn handle_history(&mut self, action: EditorAction) {
        if self.is_in_search_mode() {
            return;
        }
        match action {
            EditorAction::Undo => operations::undo(
                &mut self.editor.buffer,
                &mut self.editor.cursor,
                &mut self.editor.selection,
                &mut self.editor.history,
            ),
            EditorAction::Redo => operations::redo(
                &mut self.editor.buffer,
                &mut self.editor.cursor,
                &mut self.editor.selection,
                &mut self.editor.history,
            ),
            _ => return,
        }
        self.highlight_valid = false;
        self.ensure_cursor_visible();
    }

    fn handle_scroll(&mut self, action: EditorAction) {
        match action {
            EditorAction::ScrollUp | EditorAction::ScrollDown => {
                let page = self.visible_lines().saturating_sub(1).max(1);
                let new_line = match action {
                    EditorAction::ScrollUp => self.editor.cursor.line().saturating_sub(page),
                    _ => {
                        let last = self.editor.buffer.line_count().saturating_sub(1);
                        (self.editor.cursor.line() + page).min(last)
                    }
                };
                let line_len = self.editor.buffer.line_len(new_line);
                let col = self.editor.cursor.col().min(line_len);
                self.editor.cursor.set_position(new_line, col);
                self.after_cursor_move();
            }
            EditorAction::ScrollLineUp if self.view.scroll_y > 0 => {
                self.view.scroll_y -= 1;
            }
            EditorAction::ScrollLineDown => {
                let max = self
                    .editor
                    .buffer
                    .line_count()
                    .saturating_sub(self.visible_lines());
                if self.view.scroll_y < max {
                    self.view.scroll_y += 1;
                }
            }
            _ => {}
        }
    }

    fn run_program(&mut self) {
        let source = self.editor.buffer.to_string();
        let save_location = self
            .current_filename
            .as_ref()
            .map(|id| filesystem::project_save_location(id.clone()));
        if source.is_empty() {
            self.terminal.push_output("(empty buffer)");
            self.mode = AppMode::Terminal;
            return;
        }

        let sprites = self.sprite_editor.data;
        let map = self.map_editor.data;
        let sound_data = self.sound_data.clone();
        match self.start_project(&source, &sprites, &map, sound_data, save_location, true) {
            Ok(Some(warning)) => self.terminal.push_output(&warning),
            Ok(None) => {}
            Err(errors) => {
                for error in errors {
                    self.terminal.push_output(&error);
                }
                self.mode = AppMode::Terminal;
            }
        }
    }

    fn start_project(
        &mut self,
        source: &str,
        sprites: &[u8; SPRITE_REGION_SIZE],
        map: &[u8; MAP_REGION_SIZE],
        sound_data: SoundData,
        save_location: Option<filesystem::SaveLocation>,
        clear_save: bool,
    ) -> Result<Option<String>, Vec<String>> {
        let start_time = get_time();
        let mut vm = std::thread::scope(|scope| {
            let handle = std::thread::Builder::new()
                .name("monokrom-compile".to_string())
                .stack_size(16 * 1024 * 1024)
                .spawn_scoped(scope, || -> Result<Box<Vm>, Vec<String>> {
                    let bc = compiler::compile(source).map_err(|errors| {
                        errors
                            .iter()
                            .map(|e| format!("error: {e}"))
                            .collect::<Vec<_>>()
                    })?;
                    let vm = Vm::new(&bc, start_time).map_err(|e| vec![format!("error: {e}")])?;
                    Ok(Box::new(vm))
                })
                .map_err(|e| vec![format!("error: {e}")])?;
            handle
                .join()
                .map_err(|_| vec!["error: compiler thread panicked".to_string()])?
        })?;
        let mut warning = None;
        if clear_save {
            if let Some(location) = save_location.as_ref() {
                if let Err(e) = filesystem::clear_save_file(location) {
                    warning = Some(format!("warning: could not clear saved state: {e}"));
                }
            }
        }
        vm.set_save_location(save_location);
        let waves = sound_data.to_wave_bytes();
        let sfx = sound_data.to_sfx_bytes();
        apply_project_data(&mut vm.memory, sprites, map, &waves, &sfx);
        self.audio_engine.stop_all();
        self.audio_engine.set_data(sound_data.clone());
        self.audio_engine
            .set_apu_state(15, 15, 0xFF, sound_data.waves[0]);
        self.sprite_editor.data.copy_from_slice(sprites);
        self.map_editor.data.copy_from_slice(map);
        self.sound_data = sound_data;
        self.run_state = Some(vm);
        self.run_enter_held = true;
        self.game_time_accumulator = 0.0;
        self.mode = AppMode::Running;
        Ok(warning)
    }

    fn update_launcher(&mut self) {
        let Some(launcher) = self.launcher.as_mut() else {
            return;
        };
        let Some(target) = launcher.update() else {
            return;
        };
        self.launch_from_launcher(target);
    }

    fn launch_from_launcher(&mut self, target: LaunchTarget) {
        let (source, sprites, map, waves, sfx) = split_data_sections(&target.content);
        let mut sound_data = SoundData::default();
        sound_data.set_wave_bytes(waves.as_slice());
        sound_data.set_sfx_bytes(&sfx);

        match self.start_project(
            source,
            sprites.as_ref(),
            map.as_ref(),
            sound_data,
            Some(target.save_location),
            false,
        ) {
            Ok(_) => {
                #[cfg(target_arch = "wasm32")]
                {
                    crate::launcher::web::clear_pointer_events();
                    crate::launcher::web::set_running(true);
                }
            }
            Err(errors) => {
                if let Some(launcher) = self.launcher.as_mut() {
                    launcher.show_error(errors.join("\n"));
                }
            }
        }
    }

    fn default_export_name(&self) -> String {
        default_export_name(self.current_filename.as_deref())
    }

    fn export_player(&mut self) {
        let source = self.editor.buffer.to_string();
        if source.is_empty() {
            self.terminal.push_output("(empty buffer)");
            return;
        }
        let bc = match compiler::compile(&source) {
            Ok(bc) => bc,
            Err(errors) => {
                for e in &errors {
                    self.terminal.push_output(&format!("error: {e}"));
                }
                return;
            }
        };
        let default_name = self.default_export_name();
        #[cfg(target_os = "android")]
        {
            let _ = (bc, default_name);
            self.terminal
                .push_output("error: native export is not supported on android");
            return;
        }
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Export Game")
                .set_file_name(&default_name)
                .save_file()
            else {
                return;
            };
            let Some(file_name) = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .map(|name| name.to_string())
            else {
                self.terminal.push_output("error: invalid filename");
                return;
            };
            let save_location = filesystem::SaveLocation::new(
                file_name.clone(),
                path.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
            );
            if let Err(e) = filesystem::clear_save_file(&save_location) {
                self.terminal
                    .push_output(&format!("warning: could not clear saved state: {e}"));
            }
            let bc_bytes = bc.serialize();
            let mut payload: Vec<u8> = Vec::new();
            let id_bytes = file_name.as_bytes();
            payload.extend(&(id_bytes.len() as u32).to_le_bytes());
            payload.extend(id_bytes);
            payload.extend(&(bc_bytes.len() as u32).to_le_bytes());
            payload.extend(&bc_bytes);
            payload.extend(&self.sprite_editor.data);
            payload.extend(&self.map_editor.data);
            payload.extend(&self.sound_data.to_wave_bytes());
            payload.extend(&self.sound_data.to_sfx_bytes());
            self.export_native(&path, &payload);
        }
        #[cfg(target_arch = "wasm32")]
        {
            drop(bc);
            self.export_save_reset_pending = true;
            let full_source = self.project_source();
            let html = build_export_html(&full_source);
            let filename = format!("{default_name}.html");
            web_io::export_game(&filename, &html);
        }
    }

    fn export_project(&mut self) {
        let content = self.project_source();
        let filename = format!("{}.mkr", self.default_export_name());
        #[cfg(target_os = "android")]
        {
            let _ = (content, filename);
            self.terminal
                .push_output("error: exporting projects is not supported on android");
            return;
        }
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Export Project")
                .add_filter("Monokrom", &["mkr"])
                .set_file_name(&filename)
                .save_file()
            else {
                return;
            };
            let path = ensure_mkr_extension(path);
            match std::fs::write(&path, &content) {
                Ok(()) => self
                    .terminal
                    .push_output(&format!("exported: {}", path.display())),
                Err(e) => self
                    .terminal
                    .push_output(&format!("error writing file: {e}")),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            web_io::save_project(&filename, &content);
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    fn export_native(&mut self, out_path: &std::path::Path, payload: &[u8]) {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.terminal
                    .push_output(&format!("error reading executable: {e}"));
                return;
            }
        };
        let exe_bytes = match std::fs::read(&exe) {
            Ok(b) => b,
            Err(e) => {
                self.terminal
                    .push_output(&format!("error reading executable: {e}"));
                return;
            }
        };
        let mut output = exe_bytes;
        output.extend(payload);
        output.extend(&(payload.len() as u32).to_le_bytes());
        output.extend(b"MKRM");

        match std::fs::write(out_path, &output) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(out_path, std::fs::Permissions::from_mode(0o755));
                }
                self.terminal
                    .push_output(&format!("exported: {}", out_path.display()));
            }
            Err(e) => {
                self.terminal
                    .push_output(&format!("error writing file: {e}"));
            }
        }
    }

    fn handle_file_action(&mut self, action: EditorAction) {
        match action {
            EditorAction::Save => self.save_and_show_message(),
            EditorAction::Find => {
                self.search.is_replacing = false;
                self.mode = AppMode::FindDialog;
                let initial = find_initial_text(&self.editor.selection, &self.editor.buffer);
                self.input_dialog.show_with_text_selected("Find:", &initial);
            }
            EditorAction::Replace => {
                self.search.is_replacing = true;
                self.mode = AppMode::FindDialog;
                let initial = find_initial_text(&self.editor.selection, &self.editor.buffer);
                self.input_dialog.show_with_text_selected("Find:", &initial);
            }
            EditorAction::GoToLine => {
                let line = self.editor.cursor.line() + 1;
                let col = self.editor.cursor.col() + 1;
                self.mode = AppMode::GoToLineDialog;
                self.input_dialog.show(&format!("Line ({line}:{col}):"));
            }
            _ => {}
        }
    }

    fn update_save_dialog(&mut self) {
        let Some(result) = self
            .input_dialog
            .update(&mut self.clipboard, &mut self.paste_cache)
        else {
            return;
        };
        let filename = match result {
            DialogResult::Confirm(name) => name,
            DialogResult::Reject | DialogResult::Cancel => {
                self.pending_action = PendingAction::None;
                self.pending_import = None;
                self.mode = self.save_return_mode;
                return;
            }
        };
        if filename.is_empty() {
            self.input_dialog.show("Save as:");
            self.show_message("Error: Filename cannot be empty");
            return;
        }
        let filename = match filesystem::normalize_project_filename(&filename) {
            Some(filename) => filename,
            None => {
                self.input_dialog.show("Save as:");
                self.show_message("Error: Invalid filename");
                return;
            }
        };
        self.current_filename = Some(filename.clone());
        self.mode = self.save_return_mode;
        if !self.save_current_file() {
            return;
        }
        if self.pending_action != PendingAction::None {
            self.after_close_confirm_action();
        } else {
            self.show_message(&format!("Saved {filename}"));
        }
    }

    fn update_close_confirm(&mut self) {
        let Some(result) = self.confirm_dialog.update() else {
            return;
        };
        match result {
            DialogResult::Confirm(_) => {
                // User wants to save ('y')
                self.save_return_mode = AppMode::Editing;
                if self.current_filename.is_some() {
                    self.save_current_file();
                    self.after_close_confirm_action();
                    return;
                } else {
                    // Need to ask for filename first
                    self.mode = AppMode::SaveDialog;
                    self.input_dialog.show("Save as:");
                    return; // Don't change mode yet, save dialog will handle it
                }
            }
            DialogResult::Reject => {
                // User doesn't want to save ('n')
                self.after_close_confirm_action();
                return;
            }
            DialogResult::Cancel => {
                // User pressed Escape - cancel the prompt, go back to editing
                self.pending_action = PendingAction::None;
                self.pending_import = None;
            }
        }
        self.mode = AppMode::Editing;
    }

    fn after_close_confirm_action(&mut self) {
        let action = std::mem::take(&mut self.pending_action);
        match action {
            PendingAction::OpenNamed(name) => {
                if self.open_file(&name) {
                    self.terminal.push_output(&format!("opened {name}"));
                    self.mode = AppMode::Editing;
                } else {
                    self.terminal
                        .push_output(&format!("error: could not open {name}"));
                }
            }
            PendingAction::NewFile => {
                self.create_new_file();
                self.mode = AppMode::Editing;
            }
            #[cfg(not(target_os = "android"))]
            PendingAction::ImportSave => self.finish_pending_import(),
            PendingAction::None => {}
        }
    }

    fn stage_close_confirm(&mut self, action: PendingAction) {
        self.pending_action = action;
        self.mode = AppMode::CloseConfirm;
        self.confirm_dialog.show("Save changes?");
    }

    fn normalize_terminal_filename(&mut self, name: &str, error: &str) -> Option<String> {
        match filesystem::normalize_project_filename(name) {
            Some(name) => Some(name),
            None => {
                self.terminal.push_output(error);
                None
            }
        }
    }

    fn update_find_dialog(&mut self) {
        if let Some(result) = self
            .input_dialog
            .update(&mut self.clipboard, &mut self.paste_cache)
        {
            match result {
                DialogResult::Confirm(query) => {
                    self.search.query = query;
                    if self.search.is_replacing {
                        // Move to replace dialog to get replacement text
                        self.mode = AppMode::ReplaceDialog;
                        self.input_dialog.show("Replace with:");
                    } else {
                        // Just find - search for first match
                        self.mode = AppMode::Editing;
                        self.find_next();
                    }
                }
                DialogResult::Reject | DialogResult::Cancel => {
                    self.mode = AppMode::Editing;
                }
            }
        }
    }

    fn update_replace_dialog(&mut self) {
        if let Some(result) = self
            .input_dialog
            .update(&mut self.clipboard, &mut self.paste_cache)
        {
            match result {
                DialogResult::Confirm(replacement) => {
                    self.search.replace_text = replacement;
                    self.mode = AppMode::Editing;
                    // Find first match
                    self.find_next();
                }
                DialogResult::Reject | DialogResult::Cancel => {
                    self.mode = AppMode::Editing;
                }
            }
        }
    }

    fn update_goto_line_dialog(&mut self) {
        if let Some(result) = self
            .input_dialog
            .update(&mut self.clipboard, &mut self.paste_cache)
        {
            match result {
                DialogResult::Confirm(input) => {
                    let input = input.trim();
                    let (line_str, col_str) = input
                        .split_once(':')
                        .map(|(l, c)| (l, Some(c)))
                        .unwrap_or((input, None));
                    if let Ok(n) = line_str.parse::<usize>() {
                        let line = n
                            .saturating_sub(1)
                            .min(self.editor.buffer.line_count().saturating_sub(1));
                        let col = col_str
                            .and_then(|s| s.parse::<usize>().ok())
                            .map(|c| c.saturating_sub(1).min(self.editor.buffer.line_len(line)))
                            .unwrap_or(0);
                        self.editor.cursor.set_position(line, col);
                        self.after_cursor_move();
                    }
                }
                DialogResult::Reject | DialogResult::Cancel => {}
            }
            self.mode = AppMode::Editing;
        }
    }

    fn update_message_dialog(&mut self) {
        if self.message_dialog.update() {
            self.mode = self.message_return_mode;
        }
    }

    fn show_message(&mut self, message: &str) {
        self.message_dialog.show(message);
        self.message_return_mode = self.mode;
        self.mode = AppMode::Message;
    }

    fn find_next(&mut self) {
        if self.search.query.is_empty() {
            return;
        }

        let text = self.editor.buffer.to_string();
        let query = &self.search.query;

        // Start searching from current cursor position
        let cursor_idx = self.editor.cursor.char_index(&self.editor.buffer);
        let search_start = if self.search.match_pos == Some(cursor_idx) {
            // If we're at a match, search from after it
            cursor_idx + query.len()
        } else {
            cursor_idx
        };

        // Search from cursor to end
        if let Some(rel_pos) = text[search_start..].find(query) {
            let match_pos = search_start + rel_pos;
            self.select_match(match_pos, query.len());
            return;
        }

        // Wrap around: search from beginning to cursor
        if let Some(match_pos) = text[..cursor_idx].find(query) {
            self.select_match(match_pos, query.len());
            return;
        }

        // No match found
        self.search.match_pos = None;
    }

    fn select_match(&mut self, char_idx: usize, len: usize) {
        self.search.match_pos = Some(char_idx);

        // Move cursor to start of match
        let (line, col) = self.editor.buffer.char_to_line_col(char_idx);
        self.editor.cursor.set_position(line, col);

        // Select the match
        self.editor.selection.start(self.editor.cursor.position);
        let end_idx = char_idx + len;
        let (end_line, end_col) = self.editor.buffer.char_to_line_col(end_idx);
        self.editor.selection.cursor = CursorPosition {
            line: end_line,
            col: end_col,
        };

        self.ensure_cursor_visible();
    }

    fn replace_and_find_next(&mut self) {
        let Some(match_pos) = self.search.match_pos else {
            return;
        };
        if self.search.query.is_empty() {
            return;
        }

        let query_len = self.search.query.len();

        // Save for undo
        self.editor
            .history
            .push(&self.editor.buffer, self.editor.cursor.position);

        // Delete the matched text
        self.editor
            .buffer
            .delete_range(match_pos, match_pos + query_len);

        // Insert replacement
        self.editor
            .buffer
            .insert(match_pos, &self.search.replace_text);

        // Update cursor position
        let new_pos = match_pos + self.search.replace_text.len();
        let (line, col) = self.editor.buffer.char_to_line_col(new_pos);
        self.editor.cursor.set_position(line, col);
        self.editor.selection.clear();

        self.is_modified = true;
        self.highlight_valid = false;
        self.search.match_pos = None;

        // Find next match
        self.find_next();
    }

    /// After insert_newline, adjust indent based on previous line content
    fn smart_indent(&mut self) {
        let cur_line = self.editor.cursor.line();
        if cur_line == 0 {
            return;
        }
        let prev = self.editor.buffer.get_line(cur_line - 1);
        let trimmed = prev.trim();

        if trimmed == "end" {
            self.dedent_closing_keyword(cur_line);
            return;
        }

        // Dedent else/else-if line if needed, then fall through to add body indent
        if trimmed == "else" || trimmed.starts_with("else if ") {
            self.dedent_closing_keyword(cur_line);
        }

        let opens_block = trimmed == "else"
            || trimmed.starts_with("fn ")
            || trimmed.starts_with("if ")
            || trimmed.starts_with("else if ")
            || trimmed.starts_with("while ")
            || trimmed.starts_with("for ")
            || trimmed.starts_with("struct ");
        if opens_block {
            let idx = self.editor.cursor.char_index(&self.editor.buffer);
            self.editor.buffer.insert(idx, "  ");
            self.editor
                .cursor
                .set_position(cur_line, self.editor.cursor.col() + 2);
        }
    }

    /// Dedent both the previous (closing keyword) line and the current line by 2 spaces,
    /// if the closing keyword is over-indented relative to its block opener.
    fn dedent_closing_keyword(&mut self, cur_line: usize) {
        if !self.should_dedent(cur_line - 1) {
            return;
        }
        self.dedent_line(cur_line - 1);
        self.dedent_line(cur_line);
        let col = self.editor.cursor.col().saturating_sub(2);
        self.editor.cursor.set_position(cur_line, col);
    }

    /// Check if a line should be dedented by finding the matching block opener
    fn should_dedent(&self, line: usize) -> bool {
        self.leading_spaces(line) > self.block_opener_indent(line)
    }

    /// Scan upward to find the indent of the block opener matching this line
    fn block_opener_indent(&self, line: usize) -> usize {
        let mut depth = 0usize;
        for i in (0..line).rev() {
            let trimmed = self.editor.buffer.get_line(i).trim().to_string();
            if trimmed == "end" {
                depth += 1;
            } else if trimmed.starts_with("if ")
                || trimmed.starts_with("while ")
                || trimmed.starts_with("for ")
                || trimmed.starts_with("fn ")
                || trimmed.starts_with("struct ")
            {
                if depth == 0 {
                    return self.leading_spaces(i);
                }
                depth -= 1;
            }
        }
        0
    }

    fn leading_spaces(&self, line: usize) -> usize {
        self.editor
            .buffer
            .get_line(line)
            .chars()
            .take_while(|c| *c == ' ')
            .count()
    }

    /// Remove up to 2 leading spaces from a line
    fn dedent_line(&mut self, line: usize) {
        let content = self.editor.buffer.get_line(line);
        let leading: usize = content.chars().take_while(|c| *c == ' ').count();
        if leading == 0 {
            return;
        }
        let remove = leading.min(2);
        let start = self.editor.buffer.line_col_to_char(line, 0);
        self.editor.buffer.delete_range(start, start + remove);
    }

    fn ensure_cursor_visible(&mut self) {
        let visible_cols = self.visible_cols();
        let mut visible_lines = self.visible_lines();
        // Search hint bar covers 2 rows at the bottom
        if self.is_in_search_mode() {
            visible_lines = visible_lines.saturating_sub(2);
        }

        // Vertical scrolling
        if self.editor.cursor.line() < self.view.scroll_y {
            self.view.scroll_y = self.editor.cursor.line();
        } else if self.editor.cursor.line() >= self.view.scroll_y + visible_lines {
            self.view.scroll_y = self.editor.cursor.line() - visible_lines + 1;
        }

        // Horizontal scrolling
        if self.editor.cursor.col() < self.view.scroll_x {
            self.view.scroll_x = self.editor.cursor.col();
        } else if self.editor.cursor.col() >= self.view.scroll_x + visible_cols {
            self.view.scroll_x = self.editor.cursor.col() - visible_cols + 1;
        }
    }

    fn project_source(&self) -> String {
        let mut content = self.editor.buffer.to_string();
        self.sprite_editor.append_data(&mut content);
        self.map_editor.append_data(&mut content);
        self.sound_data.append_to_source(&mut content);
        content
    }

    fn save_current_file(&mut self) -> bool {
        if let Some(ref filename) = self.current_filename {
            let content = self.project_source();
            match filesystem::write_file(filename, &content) {
                Ok(()) => {
                    self.is_modified = false;
                    true
                }
                Err(_) => {
                    self.show_message("Error: Could not save file");
                    false
                }
            }
        } else {
            false
        }
    }

    fn reset_editor(&mut self, buffer: TextBuffer, filename: Option<String>) {
        self.editor.buffer = buffer;
        self.editor.cursor = Cursor::new();
        self.editor.selection = Selection::new();
        self.editor.history.clear();
        self.view.scroll_x = 0;
        self.view.scroll_y = 0;
        self.search.query.clear();
        self.search.replace_text.clear();
        self.search.match_pos = None;
        self.search.is_replacing = false;
        self.current_filename = filename;
        self.is_modified = false;
        self.highlight_valid = false;
    }

    fn reset_assets(&mut self) {
        self.sprite_editor = SpriteEditor::new();
        self.map_editor = MapEditor::new();
        self.sound_data = SoundData::default();
        self.wave_editor = WaveEditor::new();
        self.sfx_editor = SfxEditor::new();
        self.audio_engine.stop_all();
    }

    fn open_file(&mut self, filename: &str) -> bool {
        match filesystem::read_file(filename) {
            Ok(content) => {
                self.load_project(&content, Some(filename));
                true
            }
            Err(_) => false,
        }
    }

    fn load_project(&mut self, content: &str, filename: Option<&str>) {
        let (source, spr, map, waves, sfx) = split_data_sections(content);
        let mut data = SoundData::default();
        data.set_wave_bytes(waves.as_slice());
        data.set_sfx_bytes(&sfx);
        self.reset_assets();
        self.sprite_editor.data.copy_from_slice(spr.as_slice());
        self.map_editor.data.copy_from_slice(map.as_slice());
        self.sound_data = data;
        self.audio_engine.set_data(self.sound_data.clone());
        self.reset_editor(
            TextBuffer::from_str(source),
            filename.map(|name| name.to_string()),
        );
    }

    #[cfg(not(target_os = "android"))]
    fn begin_import(&mut self, filename: String, content: String) {
        if !filesystem::is_valid_project_filename(&filename) {
            self.terminal
                .push_output("error: import requires a valid .mkr filename");
            return;
        }
        self.pending_import = Some((filename, content));
        if self.is_modified {
            self.stage_close_confirm(PendingAction::ImportSave);
        } else {
            self.finish_pending_import();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn finish_pending_import(&mut self) {
        let Some((filename, content)) = self.pending_import.take() else {
            return;
        };
        self.load_project(&content, None);
        self.is_modified = true;
        self.terminal.push_output(&format!("imported {filename}"));
        self.mode = AppMode::Editing;
    }

    fn create_new_file(&mut self) {
        self.reset_assets();
        self.audio_engine.set_data(self.sound_data.clone());
        self.reset_editor(TextBuffer::new(), None);
    }

    fn update_terminal(&mut self) {
        // Update cursor blink (reuse existing timer)
        if let Some(action) = get_terminal_action() {
            self.cursor_visible = true;
            self.cursor_blink_timer = 0.0;

            match action {
                EditorAction::DialogConfirm => {
                    let input = self.terminal.submit_input();
                    self.terminal.push_output(&format!("> {input}"));
                    if !input.is_empty() {
                        self.execute_terminal_command(&input);
                    }
                }
                EditorAction::DialogCancel => self.mode = self.last_editor,
                EditorAction::InsertChar(c) => self.terminal.insert_char(c),
                EditorAction::Backspace => self.terminal.backspace(),
                EditorAction::Delete => self.terminal.delete(),
                EditorAction::MoveLeft => self.terminal.move_left(),
                EditorAction::MoveRight => self.terminal.move_right(),
                EditorAction::MoveToLineStart => self.terminal.move_to_start(),
                EditorAction::MoveToLineEnd => self.terminal.move_to_end(),
                EditorAction::MoveUp => self.terminal.recall_prev(),
                EditorAction::MoveDown => self.terminal.recall_next(),
                EditorAction::ScrollUp | EditorAction::ScrollLineUp => self.terminal.scroll_up(),
                EditorAction::ScrollDown | EditorAction::ScrollLineDown => {
                    self.terminal.scroll_down()
                }
                EditorAction::Autocomplete => self.handle_terminal_autocomplete(),
                EditorAction::RunProgram => self.run_program(),
                _ => {}
            }
        }
    }

    fn stop_running(&mut self) {
        self.audio_engine.stop_all();
        self.run_state = None;
        self.game_time_accumulator = 0.0;
        self.mode = AppMode::Terminal;
    }

    fn finish_launcher_run(&mut self, error: Option<String>) {
        self.audio_engine.stop_all();
        self.run_state = None;
        self.game_time_accumulator = 0.0;
        self.run_enter_held = false;
        let final_error = error;
        #[cfg(target_os = "android")]
        let final_error = {
            let save_error = crate::android::take_last_save_error();
            if final_error.is_none() {
                save_error
            } else {
                final_error
            }
        };
        if let Some(launcher) = self.launcher.as_mut() {
            launcher.refresh();
            if let Some(error) = final_error {
                launcher.show_error(error);
            }
        }
        self.mode = AppMode::Launcher;
        #[cfg(target_arch = "wasm32")]
        {
            crate::launcher::web::set_running(false);
            crate::launcher::web::clear_pointer_events();
        }
    }

    fn update_running(&mut self) {
        // Drain char queue so keypresses during gameplay don't leak into terminal
        while get_char_pressed().is_some() {}

        #[cfg(target_os = "android")]
        let (touch_buttons, touch_back) = if self.run_origin == RunOrigin::Launcher {
            crate::gamepad::sample_touches()
        } else {
            (0, false)
        };
        #[cfg(target_os = "android")]
        if touch_back {
            self.finish_launcher_run(None);
            return;
        }

        if is_key_pressed(KeyCode::Escape) {
            match self.run_origin {
                RunOrigin::Standalone => {
                    // TODO: prompt for confirmation before quitting an exported game.
                    std::process::exit(0);
                }
                RunOrigin::Launcher => {
                    self.finish_launcher_run(None);
                    return;
                }
                RunOrigin::Editor => {
                    self.terminal.push_output("stopped");
                    self.stop_running();
                    return;
                }
            }
        }

        let steps = game_steps_due(&mut self.game_time_accumulator, get_frame_time() as f64);
        if steps == 0 {
            return;
        }

        let mut buttons = sample_buttons();
        #[cfg(target_os = "android")]
        if self.run_origin == RunOrigin::Launcher {
            buttons |= touch_buttons;
        }
        if self.run_enter_held {
            if is_key_down(KeyCode::Enter) || is_key_down(KeyCode::KpEnter) {
                buttons &= !(1 << 6); // button 6: Enter
            } else {
                self.run_enter_held = false;
            }
        }

        for _ in 0..steps {
            if !self.step_running(buttons) {
                break;
            }
        }
    }

    fn step_running(&mut self, buttons: u8) -> bool {
        let vm = match self.run_state.as_mut() {
            Some(vm) => vm,
            None => return false,
        };

        vm.memory[SCREEN_BUTTONS] = buttons;
        vm.current_time = get_time();

        match vm.run_until_flip() {
            Ok(VmResult::Flip) => {
                for line in vm.trace_output.drain(..) {
                    self.terminal.push_output(&line);
                }
                let mut wave_ram = [0u8; WAVE_RAM_SIZE];
                wave_ram
                    .copy_from_slice(&vm.memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]);
                let master = vm.memory[APU_MASTER_VOLUME];
                self.audio_engine.set_apu_state(
                    master >> 4,
                    master & 0x0F,
                    vm.memory[APU_PANNING],
                    wave_ram,
                );
                for (song, frame) in vm.sfx_queue.drain(..) {
                    self.audio_engine.apply_song_frame(song, frame);
                }
                vm.memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]
                    .copy_from_slice(&self.audio_engine.wave_ram());
                true
            }
            Ok(VmResult::Halted) => {
                for line in vm.trace_output.drain(..) {
                    self.terminal.push_output(&line);
                }
                match self.run_origin {
                    RunOrigin::Standalone => std::process::exit(0),
                    RunOrigin::Launcher => self.finish_launcher_run(None),
                    RunOrigin::Editor => self.stop_running(),
                }
                false
            }
            Ok(VmResult::Continue) => true,
            Err(e) => {
                match self.run_origin {
                    RunOrigin::Launcher => {
                        self.finish_launcher_run(Some(format!("runtime error: {e}")))
                    }
                    RunOrigin::Editor | RunOrigin::Standalone => {
                        self.terminal.push_output(&format!("runtime error: {e}"));
                        self.stop_running();
                    }
                }
                false
            }
        }
    }

    fn execute_terminal_command(&mut self, input: &str) {
        match parse_command(input) {
            TerminalCommand::Ls => match filesystem::list_files() {
                Ok(files) => {
                    if files.is_empty() {
                        self.terminal.push_output("(no files)");
                    } else {
                        for f in &files {
                            self.terminal.push_output(f);
                        }
                    }
                }
                Err(e) => self.terminal.push_output(&format!("error: {e}")),
            },
            TerminalCommand::New => {
                if self.is_modified {
                    self.stage_close_confirm(PendingAction::NewFile);
                } else {
                    self.create_new_file();
                    self.terminal.push_output("new file created");
                    self.mode = AppMode::Editing;
                }
            }
            TerminalCommand::Save(name_arg) => {
                let name = match name_arg {
                    Some(n) => {
                        match self.normalize_terminal_filename(&n, "error: invalid filename") {
                            Some(name) => name,
                            None => return,
                        }
                    }
                    None => match self.current_filename.clone() {
                        Some(n) => n,
                        None => {
                            self.terminal.push_output("save: missing filename");
                            return;
                        }
                    },
                };
                let content = self.project_source();
                match filesystem::write_file(&name, &content) {
                    Ok(()) => {
                        self.current_filename = Some(name.clone());
                        self.is_modified = false;
                        self.terminal.push_output(&format!("saved {name}"));
                    }
                    Err(e) => self.terminal.push_output(&format!("error: {e}")),
                }
            }
            TerminalCommand::Open(name) => {
                let Some(name) = self.normalize_terminal_filename(&name, "error: invalid filename")
                else {
                    return;
                };
                if self.is_modified {
                    self.stage_close_confirm(PendingAction::OpenNamed(name));
                } else if self.open_file(&name) {
                    self.terminal.push_output(&format!("opened {name}"));
                    self.mode = AppMode::Editing;
                } else {
                    self.terminal
                        .push_output(&format!("error: could not open {name}"));
                }
            }
            TerminalCommand::Rm(name) => {
                let Some(name) = self.normalize_terminal_filename(&name, "error: invalid filename")
                else {
                    return;
                };
                match filesystem::delete_file(&name) {
                    Ok(()) => self.terminal.push_output(&format!("removed {name}")),
                    Err(e) => self.terminal.push_output(&format!("error: {e}")),
                }
            }
            TerminalCommand::Cp(src, dst) => {
                let Some(src) =
                    self.normalize_terminal_filename(&src, "error: invalid source name")
                else {
                    return;
                };
                let Some(dst) =
                    self.normalize_terminal_filename(&dst, "error: invalid destination name")
                else {
                    return;
                };
                match filesystem::read_file(&src) {
                    Ok(content) => match filesystem::write_file(&dst, &content) {
                        Ok(()) => self.terminal.push_output(&format!("copied {src} -> {dst}")),
                        Err(e) => self.terminal.push_output(&format!("error: {e}")),
                    },
                    Err(e) => self.terminal.push_output(&format!("error: {e}")),
                }
            }
            TerminalCommand::Example(name) => match name {
                None => {
                    for (name, _) in EXAMPLES {
                        self.terminal.push_output(&format!("  {name}"));
                    }
                }
                Some(name) => match EXAMPLES.iter().find(|(n, _)| *n == name) {
                    Some((_, content)) => {
                        let filename = format!("{name}.mkr");
                        match filesystem::write_file(&filename, content) {
                            Ok(()) => {
                                if self.is_modified {
                                    self.stage_close_confirm(PendingAction::OpenNamed(filename));
                                } else {
                                    self.open_file(&filename);
                                    self.terminal.push_output(&format!("opened {filename}"));
                                    self.mode = AppMode::Editing;
                                }
                            }
                            Err(e) => self.terminal.push_output(&format!("error: {e}")),
                        }
                    }
                    None => self
                        .terminal
                        .push_output(&format!("unknown example: {name}")),
                },
            },
            TerminalCommand::Export { project } => {
                if project {
                    self.export_project();
                } else {
                    self.export_player();
                }
            }
            TerminalCommand::Import => {
                #[cfg(target_os = "android")]
                {
                    self.terminal
                        .push_output("error: import is not supported on android");
                }
                #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
                {
                    let Some(path) = rfd::FileDialog::new()
                        .set_title("Import Project")
                        .add_filter("Monokrom", &["mkr"])
                        .pick_file()
                    else {
                        return;
                    };
                    let filename = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name.to_string());
                    let Some(filename) = filename else {
                        self.terminal.push_output("error: invalid filename");
                        return;
                    };
                    if !filesystem::is_valid_project_filename(&filename) {
                        self.terminal
                            .push_output("error: import requires a valid .mkr filename");
                        return;
                    }
                    match std::fs::read_to_string(&path) {
                        Ok(content) => self.begin_import(filename, content),
                        Err(e) => {
                            self.terminal
                                .push_output(&format!("error reading file: {e}"));
                        }
                    }
                }
                #[cfg(target_arch = "wasm32")]
                {
                    web_io::request_upload();
                }
            }
            TerminalCommand::Run => self.run_program(),
            TerminalCommand::Stat => {
                let source = self.editor.buffer.to_string();
                if source.is_empty() {
                    self.terminal.push_output("(empty buffer)");
                } else {
                    match compiler::compile(&source) {
                        Ok(bc) => {
                            let size = bc.serialize().len();
                            let pct = size * 100 / compiler::BYTECODE_LIMIT;
                            self.terminal.push_output(&format!(
                                "{size} / {} bytes ({pct}%)",
                                compiler::BYTECODE_LIMIT
                            ));
                        }
                        Err(errors) => {
                            for e in &errors {
                                self.terminal.push_output(&format!("error: {e}"));
                            }
                        }
                    }
                }
            }
            TerminalCommand::Clear => {
                self.terminal.clear();
            }
            TerminalCommand::Help => {
                self.terminal.push_output("commands:");
                self.terminal.push_output("  ls          list files");
                self.terminal.push_output("  new         new file");
                self.terminal.push_output("  save <name> save file");
                self.terminal.push_output("  open <name> open file");
                self.terminal.push_output("  rm <name>   remove file");
                self.terminal.push_output("  cp <s> <d>  copy file");
                self.terminal.push_output("  example     list/load example");
                self.terminal
                    .push_output("  export [-m] export game or project");
                self.terminal.push_output("  import      import mkr file");
                self.terminal.push_output("  run         run program");
                self.terminal.push_output("  stat        bytecode size");
                self.terminal.push_output("  clear       clear screen");
                self.terminal.push_output("  help        show this");
                self.terminal.push_output("");
                self.terminal.push_output("shortcuts:");
                self.terminal.push_output("  pgup/pgdn   scroll output");
                self.terminal.push_output("  tab         autocomplete");
                self.terminal.push_output("  escape      back to editor");
            }
            TerminalCommand::Unknown(msg) => {
                if !msg.is_empty() {
                    self.terminal.push_output(&msg);
                }
            }
        }
    }

    fn handle_terminal_autocomplete(&mut self) {
        let input = &self.terminal.input_line;
        let already_shown = self.terminal.last_tab_input.as_deref() == Some(input);
        if let Some((cmd, prefix)) = input.split_once(' ') {
            let files = match filesystem::list_files() {
                Ok(f) => f,
                Err(_) => return,
            };
            let file_refs: Vec<&str> = files.iter().map(|s| s.as_str()).collect();
            if let Some((common, matches)) = complete(prefix, &file_refs) {
                self.terminal.input_line = format!("{cmd} {common}");
                self.terminal.cursor_pos = self.terminal.input_line.len();
                self.terminal.last_tab_input = Some(self.terminal.input_line.clone());
                if matches.len() > 1 && !already_shown {
                    for m in &matches {
                        self.terminal.push_output(m);
                    }
                }
            }
        } else if let Some((common, matches)) = complete(input, COMMAND_NAMES) {
            self.terminal.input_line = common;
            self.terminal.cursor_pos = self.terminal.input_line.len();
            self.terminal.last_tab_input = Some(self.terminal.input_line.clone());
            if matches.len() > 1 && !already_shown {
                for m in &matches {
                    self.terminal.push_output(m);
                }
            }
        }
    }

    fn update_asset_editor(&mut self) {
        while get_char_pressed().is_some() {}
        let output = match self.mode {
            AppMode::SpriteEditor => self.sprite_editor.update(),
            AppMode::MapEditor => self.map_editor.update(),
            AppMode::WaveEditor => self.wave_editor.update(&mut self.sound_data),
            AppMode::SfxEditor => self.sfx_editor.update(&mut self.sound_data),
            _ => return,
        };
        if output.modified {
            self.is_modified = true;
            match self.mode {
                AppMode::WaveEditor => {
                    self.audio_engine.set_data(self.sound_data.clone());
                    if self.audio_engine.is_previewing() {
                        self.audio_engine
                            .update_wave_preview(self.wave_editor.wave());
                    }
                }
                AppMode::SfxEditor => {
                    self.audio_engine.set_data(self.sound_data.clone());
                }
                _ => {}
            }
        }
        match output.action {
            EditorCommand::None => {}
            EditorCommand::ExitToTerminal => {
                self.audio_engine.stop_all();
                self.mode = AppMode::Terminal;
            }
            EditorCommand::Save => self.save_and_show_message(),
            EditorCommand::Run => self.run_program(),
            EditorCommand::PreviewWave(wave) => {
                if self.audio_engine.is_previewing() {
                    self.audio_engine.stop_all();
                } else {
                    self.start_audio_preview();
                    self.audio_engine.preview_wave(wave);
                }
            }
            EditorCommand::PreviewSfx {
                song,
                frame,
                toggle,
            } => {
                if toggle && self.audio_engine.is_previewing() {
                    self.audio_engine.stop_all();
                } else {
                    self.start_audio_preview();
                    self.audio_engine.start_preview(song, frame);
                }
            }
            EditorCommand::Stop => self.audio_engine.stop_all(),
        }
    }

    fn start_audio_preview(&mut self) {
        self.audio_engine.stop_all();
        self.reset_preview_apu();
        self.audio_engine.set_data(self.sound_data.clone());
    }

    pub fn process_audio(&mut self) {
        let dt = get_frame_time() as f64;
        let mut samples = Vec::new();
        self.audio_engine.advance(dt, &mut samples);
        if let Some(output) = &mut self.audio_output {
            output.push_samples(&samples);
        }
    }

    fn reset_preview_apu(&mut self) {
        let wave_ram = self.audio_engine.wave_ram();
        self.audio_engine.set_apu_state(15, 15, 0xFF, wave_ram);
    }

    fn save_and_show_message(&mut self) {
        if self.current_filename.is_some() {
            if self.save_current_file() {
                let name = self.current_filename.as_deref().unwrap_or("");
                self.show_message(&format!("Saved {name}"));
            }
        } else {
            self.save_return_mode = self.mode;
            self.mode = AppMode::SaveDialog;
            self.input_dialog.show("Save as:");
        }
    }

    fn draw_terminal(&self, helpers: &DrawHelpers) {
        let visible_lines = SCREEN_TILES_Y as usize - 1; // bottom row for input
        let tw = TILE_WIDTH as f32;
        let th = TILE_HEIGHT as f32;

        // Draw output lines
        for i in 0..visible_lines {
            let line_idx = self.terminal.scroll_offset + i;
            if line_idx >= self.terminal.output_lines.len() {
                break;
            }
            let line = &self.terminal.output_lines[line_idx];
            let y = (i as f32) * th;
            for (j, c) in line.chars().enumerate() {
                if j >= SCREEN_TILES_X as usize {
                    break;
                }
                helpers.draw_char(c, j as f32 * tw, y, COLOR_WHITE);
            }
        }

        // Draw input line at bottom
        let input_y = (visible_lines as f32) * th;
        helpers.draw_char('>', 0.0, input_y, COLOR_WHITE);
        for (j, c) in self.terminal.input_line.chars().enumerate() {
            let x = (j + 1) as f32 * tw;
            if j + 1 >= SCREEN_TILES_X as usize {
                break;
            }
            helpers.draw_char(c, x, input_y, COLOR_WHITE);
        }

        // Draw cursor
        if self.cursor_visible {
            let cursor_x = (self.terminal.cursor_pos + 1) as f32 * tw;
            helpers.draw_rect(cursor_x, input_y, tw + 1.0, th + 1.0, COLOR_WHITE);
            // Draw char under cursor in inverted color
            let c = self
                .terminal
                .input_line
                .chars()
                .nth(self.terminal.cursor_pos)
                .unwrap_or(' ');
            if c != ' ' {
                helpers.draw_char(c, cursor_x, input_y, COLOR_BLACK);
            }
        }
    }

    pub fn draw(&mut self) {
        if self.mode == AppMode::Running {
            self.update_game_texture();
        }
        let helpers = DrawHelpers::new(&self.font, 1.0);

        // Set camera to render target (160x144, top-left origin)
        let camera = Camera2D {
            render_target: Some(self.render_target.clone()),
            zoom: vec2(2.0 / SCREEN_WIDTH as f32, -2.0 / SCREEN_HEIGHT as f32),
            target: vec2(SCREEN_WIDTH as f32 / 2.0, SCREEN_HEIGHT as f32 / 2.0),
            ..Default::default()
        };
        set_camera(&camera);

        if self.mode == AppMode::Running {
            clear_background(COLOR_BLACK);
            self.draw_running();
        } else {
            let background_mode = match self.mode {
                AppMode::SaveDialog => self.save_return_mode,
                AppMode::Message if self.message_return_mode == AppMode::SaveDialog => {
                    self.save_return_mode
                }
                AppMode::Message => self.message_return_mode,
                mode => mode,
            };

            match background_mode {
                AppMode::SpriteEditor => {
                    clear_background(COLOR_BLACK);
                    self.sprite_editor.draw(&helpers);
                }
                AppMode::MapEditor => {
                    clear_background(COLOR_BLACK);
                    self.map_editor.draw(&self.sprite_editor, &helpers);
                }
                AppMode::WaveEditor => {
                    clear_background(COLOR_BLACK);
                    self.wave_editor.draw(&self.sound_data, &helpers);
                }
                AppMode::SfxEditor => {
                    clear_background(COLOR_BLACK);
                    self.sfx_editor.draw(&self.sound_data, &helpers);
                }
                AppMode::Terminal => {
                    clear_background(COLOR_BLACK);
                    self.draw_terminal(&helpers);
                }
                AppMode::Launcher => {
                    clear_background(COLOR_BLACK);
                    if let Some(launcher) = self.launcher.as_ref() {
                        launcher.draw(&helpers);
                    }
                }
                _ => {
                    clear_background(COLOR_DARK_GRAY);
                    self.draw_editor(&helpers);
                    self.draw_scrollbars_scaled(&helpers);
                    if self.mode == AppMode::Editing && !self.search.query.is_empty() {
                        self.draw_search_hint(&helpers);
                    }
                }
            }

            match self.mode {
                AppMode::SaveDialog
                | AppMode::FindDialog
                | AppMode::ReplaceDialog
                | AppMode::GoToLineDialog => self.input_dialog.draw_scaled(&helpers),
                AppMode::CloseConfirm => self.confirm_dialog.draw_scaled(&helpers),
                AppMode::Message => self.message_dialog.draw_scaled(&helpers),
                _ => {}
            }
        }

        // Blit render target to window with integer scaling + letterboxing
        set_default_camera();
        clear_background(BLACK);
        #[cfg(target_os = "android")]
        let android_gamepad =
            self.mode == AppMode::Running && self.run_origin == RunOrigin::Launcher;
        #[cfg(target_os = "android")]
        let (x, y, scale) = if android_gamepad {
            let area = crate::gamepad::game_area(screen_width(), screen_height());
            crate::gamepad::viewport_scale(area)
        } else {
            viewport_placement(screen_width(), screen_height())
        };
        #[cfg(not(target_os = "android"))]
        let (x, y, scale) = viewport_placement(screen_width(), screen_height());
        let w = SCREEN_WIDTH as f32 * scale;
        let h = SCREEN_HEIGHT as f32 * scale;
        draw_texture_ex(
            &self.render_target.texture,
            x,
            y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(w, h)),
                flip_y: true,
                ..Default::default()
            },
        );
        #[cfg(target_os = "android")]
        if android_gamepad {
            crate::gamepad::draw();
        }
    }

    fn update_game_texture(&mut self) {
        const PALETTE: [[u8; 4]; 4] = [
            [0, 0, 0, 255],
            [85, 85, 85, 255],
            [170, 170, 170, 255],
            [255, 255, 255, 255],
        ];
        let Some(vm) = self.run_state.as_ref() else {
            return;
        };
        let width = SCREEN_WIDTH as usize;
        for y in 0..SCREEN_HEIGHT {
            for x in 0..SCREEN_WIDTH {
                let pixel = vm.pget(x as i32, y as i32) as usize;
                let offset = (y as usize * width + x as usize) * 4;
                self.game_pixels[offset..offset + 4].copy_from_slice(&PALETTE[pixel]);
            }
        }
        self.game_texture
            .update_from_bytes(SCREEN_WIDTH, SCREEN_HEIGHT, &self.game_pixels);
    }

    fn draw_running(&self) {
        draw_texture_ex(
            &self.game_texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(SCREEN_WIDTH as f32, SCREEN_HEIGHT as f32)),
                ..Default::default()
            },
        );
    }

    fn draw_search_hint(&self, helpers: &DrawHelpers) {
        // Draw hint at bottom of screen for active search
        let hint = if self.search.is_replacing {
            "Enter:Replace+Next  Esc:Done"
        } else {
            "Enter:Find Next  Esc:Done"
        };
        let hint_x = TILE_WIDTH as f32;
        let hint_y = (SCREEN_HEIGHT - TILE_HEIGHT * 2) as f32;

        // Draw background
        helpers.draw_rect(
            0.0,
            hint_y - 2.0,
            SCREEN_WIDTH as f32,
            (TILE_HEIGHT + 4) as f32,
            COLOR_BLACK,
        );

        for (i, c) in hint.chars().enumerate() {
            helpers.draw_char_with_shadow(
                c,
                hint_x + (i as f32 * TILE_WIDTH as f32),
                hint_y,
                COLOR_WHITE,
                COLOR_DARK_GRAY,
            );
        }
    }

    fn draw_editor(&self, helpers: &DrawHelpers) {
        let visible_cols = self.visible_cols();
        let visible_lines = self.visible_lines();
        // Draw each visible line
        for screen_line in 0..visible_lines {
            let buffer_line = self.view.scroll_y + screen_line;
            if buffer_line >= self.editor.buffer.line_count() {
                break;
            }

            let line_text = self.editor.buffer.get_line(buffer_line);
            let y = (screen_line * TILE_HEIGHT as usize) as f32;
            let line_start_char = self.editor.buffer.line_col_to_char(buffer_line, 0);

            // Get selection range for this line if any
            let selection_range = self
                .editor
                .selection
                .get_line_selection(buffer_line, &self.editor.buffer);

            // Draw each visible character
            for screen_col in 0..visible_cols {
                let buffer_col = self.view.scroll_x + screen_col;
                let x = (screen_col * TILE_WIDTH as usize) as f32;

                let c = line_text.chars().nth(buffer_col).unwrap_or(' ');

                let is_selected = selection_range
                    .is_some_and(|(start, end)| buffer_col >= start && buffer_col < end);

                if is_selected {
                    // Draw selection background
                    helpers.draw_rect(x, y, TILE_WIDTH as f32, TILE_HEIGHT as f32, COLOR_WHITE);
                    // Draw character in inverted colors
                    helpers.draw_char(c, x, y, COLOR_BLACK);
                } else if c != ' ' {
                    let char_idx = line_start_char + buffer_col;
                    let style = self
                        .highlight_styles
                        .get(char_idx)
                        .copied()
                        .unwrap_or(CharStyle::Normal);
                    if style == CharStyle::Comment {
                        helpers.draw_char(c, x, y, COLOR_LIGHT_GRAY);
                    } else {
                        let fg = if style == CharStyle::Keyword {
                            COLOR_LIGHT_GRAY
                        } else {
                            COLOR_WHITE
                        };
                        helpers.draw_char_with_shadow(c, x, y, fg, COLOR_BLACK);
                    }
                }
            }
        }

        // Draw cursor (only in editing mode and when visible)
        if self.mode == AppMode::Editing && self.cursor_visible {
            let cursor_screen_line = self.editor.cursor.line().saturating_sub(self.view.scroll_y);
            let cursor_screen_col = self.editor.cursor.col().saturating_sub(self.view.scroll_x);

            // Only draw if cursor is in visible area
            if self.editor.cursor.line() >= self.view.scroll_y
                && self.editor.cursor.line() < self.view.scroll_y + visible_lines
                && self.editor.cursor.col() >= self.view.scroll_x
                && self.editor.cursor.col() < self.view.scroll_x + visible_cols
            {
                let cursor_x = (cursor_screen_col * TILE_WIDTH as usize) as f32;
                let cursor_y = (cursor_screen_line * TILE_HEIGHT as usize) as f32;

                // Draw cursor as a block (slightly larger to cover text shadow)
                helpers.draw_rect(
                    cursor_x,
                    cursor_y,
                    TILE_WIDTH as f32 + 1.0,
                    TILE_HEIGHT as f32 + 1.0,
                    COLOR_WHITE,
                );

                // Draw character under cursor in inverted colors
                let line_text = self.editor.buffer.get_line(self.editor.cursor.line());
                let c = line_text
                    .chars()
                    .nth(self.editor.cursor.col())
                    .unwrap_or(' ');
                helpers.draw_char(c, cursor_x, cursor_y, COLOR_BLACK);
            }
        }
    }

    fn draw_scrollbars_scaled(&self, helpers: &DrawHelpers) {
        let state = &self.view.scrollbar_state;
        let track_color = Color::new(0.3, 0.3, 0.3, 1.0);
        let handle_color = COLOR_WHITE;

        // Vertical scrollbar (right edge)
        if state.vertical_visible {
            let track_x = (SCREEN_WIDTH - SCROLLBAR_WIDTH) as f32;
            let track_y = 0.0;
            let track_height = if state.horizontal_visible {
                SCREEN_HEIGHT - SCROLLBAR_WIDTH
            } else {
                SCREEN_HEIGHT
            } as f32;

            helpers.draw_rect(
                track_x,
                track_y,
                SCROLLBAR_WIDTH as f32,
                track_height,
                track_color,
            );

            let handle_height = (track_height * state.vertical_size).max(TILE_HEIGHT as f32);
            let handle_y = track_y + (track_height - handle_height) * state.vertical_position;
            helpers.draw_rect(
                track_x,
                handle_y,
                SCROLLBAR_WIDTH as f32,
                handle_height,
                handle_color,
            );
        }

        // Horizontal scrollbar (bottom edge)
        if state.horizontal_visible {
            let track_x = 0.0;
            let track_y = (SCREEN_HEIGHT - SCROLLBAR_WIDTH) as f32;
            let track_width = if state.vertical_visible {
                SCREEN_WIDTH - SCROLLBAR_WIDTH
            } else {
                SCREEN_WIDTH
            } as f32;

            helpers.draw_rect(
                track_x,
                track_y,
                track_width,
                SCROLLBAR_WIDTH as f32,
                track_color,
            );

            let handle_width = (track_width * state.horizontal_size).max(TILE_WIDTH as f32);
            let handle_x = track_x + (track_width - handle_width) * state.horizontal_position;
            helpers.draw_rect(
                handle_x,
                track_y,
                handle_width,
                SCROLLBAR_WIDTH as f32,
                handle_color,
            );
        }

        // Corner square when both are visible
        if state.vertical_visible && state.horizontal_visible {
            let corner_x = (SCREEN_WIDTH - SCROLLBAR_WIDTH) as f32;
            let corner_y = (SCREEN_HEIGHT - SCROLLBAR_WIDTH) as f32;
            helpers.draw_rect(
                corner_x,
                corner_y,
                SCROLLBAR_WIDTH as f32,
                SCROLLBAR_WIDTH as f32,
                track_color,
            );
        }
    }
}

fn viewport_placement(width: f32, height: f32) -> (f32, f32, f32) {
    let sx = (width / SCREEN_WIDTH as f32).floor().max(1.0);
    let sy = (height / SCREEN_HEIGHT as f32).floor().max(1.0);
    let scale = sx.min(sy);
    let w = SCREEN_WIDTH as f32 * scale;
    let h = SCREEN_HEIGHT as f32 * scale;
    ((width - w) / 2.0, (height - h) / 2.0, scale)
}

fn find_initial_text(selection: &Selection, buffer: &TextBuffer) -> String {
    match selection.get_text(buffer) {
        Some(text) if !text.contains('\n') => text,
        _ => String::new(),
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn escape_js_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('<', "\\x3c")
}

fn default_export_name(current_filename: Option<&str>) -> String {
    let stem = current_filename.unwrap_or("game");
    let stem = stem.strip_suffix(".mkr").unwrap_or(stem);
    if stem.is_empty() {
        "game".to_string()
    } else {
        stem.to_string()
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn ensure_mkr_extension(path: std::path::PathBuf) -> std::path::PathBuf {
    match path.file_name().and_then(|name| name.to_str()) {
        Some(name) if filesystem::is_mkr_filename(name) => path,
        Some(name) => path.with_file_name(format!("{name}.mkr")),
        None => path,
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn strip_html_extension(name: &str) -> &str {
    if name.len() >= 5 && name[name.len() - 5..].eq_ignore_ascii_case(".html") {
        &name[..name.len() - 5]
    } else {
        name
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn build_export_html(full_source: &str) -> String {
    const SCRIPTS_START: &str = "    <!--MKR_RUNTIME_SCRIPTS_START-->";
    const SCRIPTS_END: &str = "    <!--MKR_RUNTIME_SCRIPTS_END-->";
    let escaped_source = escape_js_string(full_source);
    let embedded = format!(
        r#"    <script>
    var MONOKROM_GAME_SOURCE = "{escaped_source}";
    var MONOKROM_SAVE_ID = "__MKR_EXPORT_SAVE_ID__";
    </script>
    <!--MKR_RUNTIME_SCRIPTS-->
    <script>
    (function () {{
        var b64 = "__MKR_WASM_BASE64__";
        var bin = atob(b64);
        var bytes = new Uint8Array(bin.length);
        for (var i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        load(bytes);
    }})();
    </script>"#
    );
    let html = include_str!("../web/index.html").replace(
        "<title>Monokrom</title>",
        "<title>__MKR_EXPORT_TITLE__</title>",
    );
    let start = html
        .find(SCRIPTS_START)
        .expect("missing runtime scripts start");
    let end = html.find(SCRIPTS_END).expect("missing runtime scripts end") + SCRIPTS_END.len();
    let mut output = String::new();
    output.push_str(&html[..start]);
    output.push_str(&embedded);
    output.push_str(&html[end..]);
    output
}

pub fn apply_project_data(memory: &mut [u8], sprites: &[u8], map: &[u8], waves: &[u8], sfx: &[u8]) {
    if sprites.len() >= SPRITE_REGION_SIZE {
        memory[SPRITE_REGION_START..SPRITE_REGION_START + SPRITE_REGION_SIZE]
            .copy_from_slice(&sprites[..SPRITE_REGION_SIZE]);
    }
    if map.len() >= MAP_REGION_SIZE {
        memory[MAP_REGION_START..MAP_REGION_START + MAP_REGION_SIZE]
            .copy_from_slice(&map[..MAP_REGION_SIZE]);
    }
    if waves.len() >= WAVE_TABLE_REGION_SIZE {
        memory[WAVE_TABLE_REGION_START..WAVE_TABLE_REGION_START + WAVE_TABLE_REGION_SIZE]
            .copy_from_slice(&waves[..WAVE_TABLE_REGION_SIZE]);
        memory[WAVE_RAM_START..WAVE_RAM_START + WAVE_RAM_SIZE]
            .copy_from_slice(&waves[..WAVE_RAM_SIZE]);
    }
    write_sfx_memory(sfx, memory);
    memory[APU_MASTER_VOLUME] = 0xFF;
    memory[APU_PANNING] = 0xFF;
}

pub type DataSections<'a> = (
    &'a str,
    Box<[u8; SPRITE_REGION_SIZE]>,
    Box<[u8; MAP_REGION_SIZE]>,
    Box<[u8; WAVE_TABLE_REGION_SIZE]>,
    Vec<u8>,
);

pub fn split_data_sections(content: &str) -> DataSections<'_> {
    const SPR: &str = "\n__spr__\n";
    const MAP: &str = "\n__map__\n";
    const WAV: &str = "\n__wav__\n";
    const SFX: &str = "\n__sfx__\n";
    let markers = [SPR, MAP, WAV, SFX];

    let mut sections: Vec<(&str, usize)> = markers
        .iter()
        .filter_map(|&marker| content.find(marker).map(|pos| (marker, pos)))
        .collect();
    sections.sort_by_key(|(_, pos)| *pos);

    let source_end = sections
        .first()
        .map(|(_, pos)| *pos)
        .unwrap_or(content.len());
    let source = &content[..source_end];

    let mut spr = Box::new([0u8; SPRITE_REGION_SIZE]);
    let mut map = Box::new([0u8; MAP_REGION_SIZE]);
    let mut waves = Box::new([0u8; WAVE_TABLE_REGION_SIZE]);
    let mut sfx = Vec::new();

    for (index, (marker, pos)) in sections.iter().enumerate() {
        let start = pos + marker.len();
        let end = sections
            .get(index + 1)
            .map(|(_, next)| *next)
            .unwrap_or(content.len());
        let hex = &content[start..end];
        match *marker {
            SPR => crate::hex::parse_section_into(hex, spr.as_mut_slice()),
            MAP => crate::hex::parse_section_into(hex, map.as_mut_slice()),
            WAV => crate::hex::parse_section_into(hex, waves.as_mut_slice()),
            SFX => sfx = crate::hex::parse_section(hex),
            _ => {}
        }
    }

    (source, spr, map, waves, sfx)
}

fn game_steps_due(accumulator: &mut f64, elapsed: f64) -> u32 {
    const EPSILON: f64 = 1e-9;
    let max_elapsed = GAME_FRAME_TIME * MAX_CATCH_UP_STEPS as f64;
    *accumulator += elapsed.clamp(0.0, max_elapsed);

    let mut steps = 0;
    while steps < MAX_CATCH_UP_STEPS && *accumulator + EPSILON >= GAME_FRAME_TIME {
        *accumulator = (*accumulator - GAME_FRAME_TIME).max(0.0);
        steps += 1;
    }
    if *accumulator >= GAME_FRAME_TIME {
        *accumulator %= GAME_FRAME_TIME;
    }
    steps
}

fn sample_buttons() -> u8 {
    let mut b = 0u8;
    if is_key_down(KeyCode::Left) {
        b |= 1;
    }
    if is_key_down(KeyCode::Right) {
        b |= 2;
    }
    if is_key_down(KeyCode::Up) {
        b |= 4;
    }
    if is_key_down(KeyCode::Down) {
        b |= 8;
    }
    if is_key_down(KeyCode::Z) {
        b |= 16;
    }
    if is_key_down(KeyCode::X) {
        b |= 32;
    }
    if is_key_down(KeyCode::Enter) || is_key_down(KeyCode::KpEnter) {
        b |= 64;
    }
    if is_key_down(KeyCode::RightShift) {
        b |= 128;
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::format::Event;
    use crate::audio::notes::NOTE_OFF;

    #[test]
    fn bricks_sections_parse() {
        let content = include_str!("../examples/bricks.mkr");
        let (source, _, _, waves, sfx) = split_data_sections(content);
        assert!(source.contains("fn main()"));
        assert_eq!(waves.len(), WAVE_TABLE_REGION_SIZE);
        let mut data = SoundData::default();
        data.set_wave_bytes(waves.as_slice());
        data.set_sfx_bytes(&sfx);
        assert_eq!(
            sfx.len(),
            crate::config::SONG_LENGTH_TABLE_SIZE
                + data.used_frames() * crate::config::FRAME_SIZE
                + crate::config::SFX_SPEED_TABLE_SIZE
                + crate::config::MAX_SONG_COUNT
        );
        assert_eq!(data.songs[0].length(), 16);
        assert_eq!(data.songs[1].length(), 6);
        assert_eq!(data.songs[4].length(), 17);
        assert_eq!(data.songs[5].length(), 16);
        for song in &data.songs[..6] {
            let last = song.frames.last().unwrap();
            assert_eq!(last[0].param, NOTE_OFF);
        }
        assert!(data.waves[0].iter().any(|&byte| byte != 0));
    }

    #[test]
    fn audio_sections_roundtrip() {
        let mut data = SoundData::default();
        data.waves[3][0] = 0xAB;
        data.songs[2].frames.push([Event::default(); 4]);
        data.songs[2].frames[0][0].param = 34;
        data.songs[2].frames[0][0].volume_timbre = 0xF2;
        data.songs[5].speed = 120;
        let mut content = String::from("fn main()\nend");
        data.append_to_source(&mut content);
        assert!(!content.contains("__ui__"));
        let (source, _, _, waves, sfx) = split_data_sections(&content);
        assert_eq!(source, "fn main()\nend");
        let mut decoded = SoundData::default();
        decoded.set_wave_bytes(waves.as_slice());
        decoded.set_sfx_bytes(&sfx);
        assert_eq!(decoded.waves[3][0], 0xAB);
        assert_eq!(decoded.songs[2].frames[0][0], data.songs[2].frames[0][0]);
        assert_eq!(decoded.songs[5].speed, 120);
    }

    #[test]
    fn find_initial_text_uses_single_line_selection() {
        let buffer = TextBuffer::from_str("hello world");
        let mut selection = Selection::new();
        selection.start(CursorPosition::new(0, 0));
        selection.cursor = CursorPosition::new(0, 5);

        assert_eq!(find_initial_text(&selection, &buffer), "hello");
    }

    #[test]
    fn find_initial_text_ignores_multiline_selection() {
        let buffer = TextBuffer::from_str("hello\nworld");
        let mut selection = Selection::new();
        selection.start(CursorPosition::new(0, 3));
        selection.cursor = CursorPosition::new(1, 3);

        assert_eq!(find_initial_text(&selection, &buffer), "");
    }

    #[test]
    fn find_initial_text_is_empty_without_selection() {
        let buffer = TextBuffer::from_str("hello world");
        let selection = Selection::new();

        assert_eq!(find_initial_text(&selection, &buffer), "");
    }

    #[test]
    fn export_html_includes_runtime_placeholders_and_banner() {
        let html = build_export_html("fn main()\nend </script>");
        assert!(html.contains("<title>__MKR_EXPORT_TITLE__</title>"));
        assert!(html.contains("<canvas id=\"glcanvas\""));
        assert!(!html.contains("src=\"gl.js\""));
        assert!(!html.contains("src=\"monokrom_bindgen.js\""));
        assert!(html.contains("<!--MKR_RUNTIME_SCRIPTS-->"));
        assert!(html.contains("__MKR_WASM_BASE64__"));
        assert!(html.contains("var MONOKROM_GAME_SOURCE = \"fn main()\\nend \\x3c/script>\";"));
        assert!(html.contains("var MONOKROM_SAVE_ID = \"__MKR_EXPORT_SAVE_ID__\";"));
        assert!(html.contains("id=\"storage-warning\""));
        assert!(html.contains("Browser storage is unavailable. Saves are disabled."));
    }

    #[test]
    fn default_export_name_uses_project_stem() {
        assert_eq!(default_export_name(Some("mygame.mkr")), "mygame");
        assert_eq!(default_export_name(Some("mygame")), "mygame");
        assert_eq!(default_export_name(None), "game");
        assert_eq!(default_export_name(Some(".mkr")), "game");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn mkr_export_extension_is_enforced() {
        assert_eq!(
            ensure_mkr_extension(std::path::PathBuf::from("/tmp/game")),
            std::path::PathBuf::from("/tmp/game.mkr")
        );
        assert_eq!(
            ensure_mkr_extension(std::path::PathBuf::from("/tmp/game.mkr")),
            std::path::PathBuf::from("/tmp/game.mkr")
        );
    }

    #[test]
    fn html_extension_is_stripped_case_insensitively() {
        assert_eq!(strip_html_extension("mygame.html"), "mygame");
        assert_eq!(strip_html_extension("mygame.HTML"), "mygame");
        assert_eq!(strip_html_extension("mygame"), "mygame");
    }

    #[test]
    fn game_clock_runs_at_60_hz_on_60_hz_display() {
        let mut accumulator = 0.0;
        let ticks: u32 = (0..600)
            .map(|_| game_steps_due(&mut accumulator, 1.0 / 60.0))
            .sum();
        assert_eq!(ticks, 600);
        assert!(accumulator < GAME_FRAME_TIME);
    }

    #[test]
    fn game_clock_runs_at_60_hz_on_120_hz_display() {
        let mut accumulator = 0.0;
        let ticks: u32 = (0..1200)
            .map(|_| game_steps_due(&mut accumulator, 1.0 / 120.0))
            .sum();
        assert_eq!(ticks, 600);
        assert!(accumulator < GAME_FRAME_TIME);
    }

    #[test]
    fn game_clock_catches_up_on_30_hz_display() {
        let mut accumulator = 0.0;
        assert_eq!(game_steps_due(&mut accumulator, 1.0 / 30.0), 2);
    }

    #[test]
    fn game_clock_caps_long_stall() {
        let mut accumulator = 0.0;
        assert_eq!(game_steps_due(&mut accumulator, 10.0), MAX_CATCH_UP_STEPS);
        assert_eq!(game_steps_due(&mut accumulator, 0.0), 0);
        assert!(accumulator < GAME_FRAME_TIME);
    }
}
