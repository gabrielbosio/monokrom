use macroquad::miniquad::conf::Icon;

pub const ICON: Icon = Icon {
    small: *include_bytes!(concat!(env!("OUT_DIR"), "/icon_16.rgba")),
    medium: *include_bytes!(concat!(env!("OUT_DIR"), "/icon_32.rgba")),
    big: *include_bytes!(concat!(env!("OUT_DIR"), "/icon_64.rgba")),
};
