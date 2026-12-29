use std::cell::RefCell;

use macroquad::prelude::*;

use crate::config::{SCREEN_HEIGHT, SCREEN_WIDTH};

const SPRITE_SIZE: f32 = 16.0;
const SPRITE_UP: f32 = 0.0;
const SPRITE_LEFT: f32 = 3.0;
const SPRITE_DOWN: f32 = 2.0;
const SPRITE_RIGHT: f32 = 1.0;
const SPRITE_A: f32 = 4.0;
const SPRITE_B: f32 = 5.0;
const SPRITE_META: f32 = 6.0;

const LABEL_START: (f32, f32) = (0.0, 20.0);
const LABEL_SELECT: (f32, f32) = (24.0, 24.0);
const LABEL_BACK: (f32, f32) = (52.0, 16.0);

struct GamepadTextures {
    sprites: Texture2D,
    labels: Texture2D,
}

thread_local! {
    static TEXTURES: RefCell<Option<GamepadTextures>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
struct Layout {
    up: Rect,
    down: Rect,
    left: Rect,
    right: Rect,
    a: Rect,
    b: Rect,
    start: Rect,
    select: Rect,
    back: Rect,
}

#[derive(Clone, Copy)]
enum MetaLabel {
    Start,
    Select,
    Back,
}

fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Rect {
    Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
}

pub fn game_area(width: f32, height: f32) -> Rect {
    if width <= height {
        let controls_height = (height * 0.36)
            .min(width * 0.68)
            .max(150.0)
            .min(height * 0.5);
        Rect::new(0.0, 0.0, width, height - controls_height)
    } else {
        let side = (width * 0.23)
            .min(height * 0.58)
            .max(120.0)
            .min(width * 0.32);
        Rect::new(side, 0.0, width - 2.0 * side, height)
    }
}

fn layout(width: f32, height: f32) -> Layout {
    let area = game_area(width, height);
    if width <= height {
        let controls_top = area.y + area.h;
        let controls_height = height - controls_top;
        let b = (controls_height * 0.21)
            .min(width * 0.128)
            .clamp(28.0, 130.0);
        let cy = controls_top + controls_height * 0.37;
        let dx = width * 0.20;
        let up = centered(dx, cy - b, b, b);
        let left = centered(dx - b, cy, b, b);
        let down = centered(dx, cy + b, b, b);
        let right = centered(dx + b, cy, b, b);

        let action = b * 1.35;
        let a = centered(width * 0.68, cy, action, action);
        let b_button = centered(width * 0.86, cy, action, action);

        let meta_w = b * 1.6;
        let meta_h = b * 1.1;
        let meta_gap = b * 0.15;
        let margin = width * 0.04;
        let meta_y = controls_top + controls_height * 0.85;
        let select_x = width - margin - meta_w / 2.0;
        let start_x = select_x - meta_w - meta_gap;
        let back_x = margin + meta_w / 2.0;
        let back = centered(back_x, meta_y, meta_w, meta_h);
        let start = centered(start_x, meta_y, meta_w, meta_h);
        let select = centered(select_x, meta_y, meta_w, meta_h);

        Layout {
            up,
            down,
            left,
            right,
            a,
            b: b_button,
            start,
            select,
            back,
        }
    } else {
        let side = area.x;
        let left_cx = side / 2.0;
        let right_cx = width - side / 2.0;
        let b = (side * 0.255).min(height * 0.155).clamp(26.0, 140.0);
        let cy = height * 0.42;
        let up = centered(left_cx, cy - b, b, b);
        let left = centered(left_cx - b, cy, b, b);
        let down = centered(left_cx, cy + b, b, b);
        let right = centered(left_cx + b, cy, b, b);

        let action = b * 1.35;
        let a = centered(right_cx - b * 0.78, cy, action, action);
        let b_button = centered(right_cx + b * 0.78, cy, action, action);

        let meta_w = b * 1.5;
        let meta_h = b * 1.15;
        let meta_y = height * 0.83;
        let meta_offset = meta_w / 2.0 + b * 0.125;
        let back = centered(left_cx, meta_y, meta_w, meta_h);
        let start = centered(right_cx - meta_offset, meta_y, meta_w, meta_h);
        let select = centered(right_cx + meta_offset, meta_y, meta_w, meta_h);

        Layout {
            up,
            down,
            left,
            right,
            a,
            b: b_button,
            start,
            select,
            back,
        }
    }
}

fn rect_contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x && x <= rect.x + rect.w && y >= rect.y && y <= rect.y + rect.h
}

fn touch_in(rect: Rect) -> bool {
    touches().iter().any(|touch| {
        !matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled)
            && rect_contains(rect, touch.position.x, touch.position.y)
    })
}

pub fn sample_touches() -> (u8, bool) {
    let layout = layout(screen_width(), screen_height());
    let mut buttons = 0u8;
    let mut back = false;

    for touch in touches() {
        if matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            continue;
        }
        let x = touch.position.x;
        let y = touch.position.y;
        if rect_contains(layout.left, x, y) {
            buttons |= 1;
        }
        if rect_contains(layout.right, x, y) {
            buttons |= 2;
        }
        if rect_contains(layout.up, x, y) {
            buttons |= 4;
        }
        if rect_contains(layout.down, x, y) {
            buttons |= 8;
        }
        if rect_contains(layout.a, x, y) {
            buttons |= 16;
        }
        if rect_contains(layout.b, x, y) {
            buttons |= 32;
        }
        if rect_contains(layout.start, x, y) {
            buttons |= 64;
        }
        if rect_contains(layout.select, x, y) {
            buttons |= 128;
        }
        if touch.phase == TouchPhase::Started && rect_contains(layout.back, x, y) {
            back = true;
        }
    }

    (buttons, back)
}

fn load_textures() -> GamepadTextures {
    let sprites = Texture2D::from_file_with_format(include_bytes!("../web/gamepad.png"), None);
    sprites.set_filter(FilterMode::Nearest);
    let labels =
        Texture2D::from_file_with_format(include_bytes!("../web/gamepad-labels.png"), None);
    labels.set_filter(FilterMode::Nearest);
    GamepadTextures { sprites, labels }
}

fn draw_sprite(texture: &Texture2D, frame: f32, rect: Rect, tint: Color) {
    draw_texture_ex(
        texture,
        rect.x,
        rect.y,
        tint,
        DrawTextureParams {
            source: Some(Rect::new(
                frame * SPRITE_SIZE,
                0.0,
                SPRITE_SIZE,
                SPRITE_SIZE,
            )),
            dest_size: Some(vec2(rect.w, rect.h)),
            ..Default::default()
        },
    );
}

fn draw_label(
    texture: &Texture2D,
    label: MetaLabel,
    center_x: f32,
    y: f32,
    scale: f32,
    tint: Color,
) {
    let (source_x, source_w) = match label {
        MetaLabel::Start => LABEL_START,
        MetaLabel::Select => LABEL_SELECT,
        MetaLabel::Back => LABEL_BACK,
    };
    let dest_w = source_w * scale;
    let dest_h = 6.0 * scale;
    draw_texture_ex(
        texture,
        center_x - dest_w / 2.0,
        y,
        tint,
        DrawTextureParams {
            source: Some(Rect::new(source_x, 0.0, source_w, 6.0)),
            dest_size: Some(vec2(dest_w, dest_h)),
            ..Default::default()
        },
    );
}

fn draw_sprite_button(
    textures: &GamepadTextures,
    rect: Rect,
    frame: f32,
    active: bool,
    offset: f32,
) {
    let tint = if active {
        Color::new(0.65, 0.65, 0.65, 1.0)
    } else {
        WHITE
    };
    let shifted = Rect::new(
        rect.x,
        rect.y + if active { offset } else { 0.0 },
        rect.w,
        rect.h,
    );
    draw_sprite(&textures.sprites, frame, shifted, tint);
}

fn draw_meta_button(
    textures: &GamepadTextures,
    rect: Rect,
    label: MetaLabel,
    active: bool,
    offset: f32,
    label_scale: f32,
) {
    let tint = if active {
        Color::new(0.65, 0.65, 0.65, 1.0)
    } else {
        WHITE
    };
    let label_tint = if active {
        Color::new(1.0, 1.0, 1.0, 0.7)
    } else {
        WHITE
    };
    let shift = if active { offset } else { 0.0 };
    let sprite_size = rect.h;
    let sprite = Rect::new(
        rect.x + (rect.w - sprite_size) / 2.0,
        rect.y + shift,
        sprite_size,
        sprite_size,
    );
    draw_sprite(&textures.sprites, SPRITE_META, sprite, tint);

    let label_h = 6.0 * label_scale;
    let label_y = rect.y + shift + rect.h - label_h;
    draw_label(
        &textures.labels,
        label,
        rect.x + rect.w / 2.0,
        label_y,
        label_scale,
        label_tint,
    );
}

pub fn draw() {
    let width = screen_width();
    let height = screen_height();
    let layout = layout(width, height);
    let b = layout.up.w;
    let label_scale = (b / 24.0).round().clamp(1.0, 4.0);
    let offset = b * 0.04;

    TEXTURES.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.is_none() {
            *cell = Some(load_textures());
        }
        let textures = cell.as_ref().unwrap();
        draw_sprite_button(textures, layout.up, SPRITE_UP, touch_in(layout.up), offset);
        draw_sprite_button(
            textures,
            layout.left,
            SPRITE_LEFT,
            touch_in(layout.left),
            offset,
        );
        draw_sprite_button(
            textures,
            layout.down,
            SPRITE_DOWN,
            touch_in(layout.down),
            offset,
        );
        draw_sprite_button(
            textures,
            layout.right,
            SPRITE_RIGHT,
            touch_in(layout.right),
            offset,
        );
        draw_sprite_button(textures, layout.a, SPRITE_A, touch_in(layout.a), offset);
        draw_sprite_button(textures, layout.b, SPRITE_B, touch_in(layout.b), offset);
        draw_meta_button(
            textures,
            layout.start,
            MetaLabel::Start,
            touch_in(layout.start),
            offset,
            label_scale,
        );
        draw_meta_button(
            textures,
            layout.select,
            MetaLabel::Select,
            touch_in(layout.select),
            offset,
            label_scale,
        );
        draw_meta_button(
            textures,
            layout.back,
            MetaLabel::Back,
            touch_in(layout.back),
            offset,
            label_scale,
        );
    });
}

pub fn viewport_scale(area: Rect) -> (f32, f32, f32) {
    let scale = (area.w / SCREEN_WIDTH as f32)
        .floor()
        .min((area.h / SCREEN_HEIGHT as f32).floor())
        .max(1.0);
    let w = SCREEN_WIDTH as f32 * scale;
    let h = SCREEN_HEIGHT as f32 * scale;
    (
        area.x + (area.w - w) / 2.0,
        area.y + (area.h - h) / 2.0,
        scale,
    )
}
