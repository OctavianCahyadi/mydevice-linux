//! Crisp 32x32 RGBA pixel-font renderer for live Windows Taskbar / System Tray temperature icons (Core Temp style).
//! Zero external font/rendering dependencies, razor-sharp legibility on both Dark and Light Windows taskbars.

use tauri::image::Image;

const SIZE: usize = 32;

/// Bold 5x7 pixel font for digits 0-9 (each byte's lower 5 bits represent 1 row, MSB on left).
const DIGITS_5X7: [[u8; 7]; 10] = [
    // 0
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    // 1
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    // 2
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
    // 3
    [0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110],
    // 4
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    // 5
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    // 6
    [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
    // 7
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    // 8
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    // 9
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];

fn set_px(buf: &mut [u8], x: usize, y: usize, rgba: [u8; 4]) {
    if x < SIZE && y < SIZE {
        let idx = (y * SIZE + x) * 4;
        buf[idx..idx + 4].copy_from_slice(&rgba);
    }
}

fn fill_rounded_badge(buf: &mut [u8], bg: [u8; 4], border: [u8; 4]) {
    // 30x30 rounded pill centered inside 32x32 (1px transparent margin for crisp taskbar alignment)
    for y in 1..31 {
        for x in 1..31 {
            // Cut 2px corners for smooth rounded square
            let dx = if x < 4 { 4 - x } else if x > 27 { x - 27 } else { 0 };
            let dy = if y < 4 { 4 - y } else if y > 27 { y - 27 } else { 0 };
            if dx + dy > 3 {
                continue;
            }
            let is_edge = x == 1 || x == 30 || y == 1 || y == 30 || (dx + dy == 3);
            set_px(buf, x, y, if is_edge { border } else { bg });
        }
    }
}

fn draw_digit(buf: &mut [u8], digit: u8, ox: usize, oy: usize, sx: usize, sy: usize, color: [u8; 4]) {
    let glyph = DIGITS_5X7[(digit as usize).min(9)];
    for (row, &bits) in glyph.iter().enumerate() {
        for col in 0..5 {
            if (bits & (1 << (4 - col))) != 0 {
                for dy in 0..sy {
                    for dx in 0..sx {
                        set_px(buf, ox + col * sx + dx, oy + row * sy + dy, color);
                    }
                }
            }
        }
    }
}

fn draw_degree_mark(buf: &mut [u8], ox: usize, oy: usize, color: [u8; 4]) {
    // Crisp 4x4 hollow degree ring
    for dy in 0..4 {
        for dx in 0..4 {
            let is_ring = dx == 0 || dx == 3 || dy == 0 || dy == 3;
            if is_ring {
                set_px(buf, ox + dx, oy + dy, color);
            }
        }
    }
}

/// Renders a high-contrast 32x32 taskbar temperature icon (e.g. `42°`, `68°`, `85°`).
/// Color-coded: Cyan/Emerald (< 55°C), Amber (55–74°C), Coral Red (>= 75°C).
pub fn render_temperature_rgba(celsius: f32) -> Vec<u8> {
    let mut buf = vec![0u8; SIZE * SIZE * 4];
    let temp_int = celsius.round().clamp(0.0, 199.0) as u32;

    let (fg, bg, border) = if temp_int >= 75 {
        ([251, 113, 133, 255], [32, 11, 18, 255], [225, 29, 72, 255]) // Hot: Rose
    } else if temp_int >= 55 {
        ([251, 191, 36, 255], [30, 21, 8, 255], [217, 119, 6, 255]) // Warm: Amber
    } else {
        ([56, 189, 248, 255], [11, 18, 32, 255], [37, 99, 235, 255]) // Cool: Sky/Blue
    };

    fill_rounded_badge(&mut buf, bg, border);

    if temp_int >= 100 {
        // 3 digits (e.g. 102): compact 1x2 scale across 32px
        let d0 = ((temp_int / 100) % 10) as u8;
        let d1 = ((temp_int / 10) % 10) as u8;
        let d2 = (temp_int % 10) as u8;
        draw_digit(&mut buf, d0, 4, 9, 1, 2, fg);
        draw_digit(&mut buf, d1, 11, 9, 1, 2, fg);
        draw_digit(&mut buf, d2, 18, 9, 1, 2, fg);
        draw_degree_mark(&mut buf, 25, 7, fg);
    } else if temp_int >= 10 {
        // 2 digits (most common, e.g. 42°): big bold 2x2 scale (10x14 per digit) + degree ring
        let d0 = (temp_int / 10) as u8;
        let d1 = (temp_int % 10) as u8;
        draw_digit(&mut buf, d0, 3, 9, 2, 2, fg);
        draw_digit(&mut buf, d1, 15, 9, 2, 2, fg);
        draw_degree_mark(&mut buf, 26, 5, fg);
    } else {
        // Single digit (0-9°C)
        draw_digit(&mut buf, temp_int as u8, 8, 9, 2, 2, fg);
        draw_degree_mark(&mut buf, 20, 6, fg);
    }

    buf
}

/// Fallback icon when a desktop motherboard exposes no thermal sensor: renders live CPU % in crisp Emerald.
pub fn render_cpu_fallback_rgba(cpu_percent: f32) -> Vec<u8> {
    let mut buf = vec![0u8; SIZE * SIZE * 4];
    let val = cpu_percent.round().clamp(0.0, 99.0) as u32;
    let fg = [52, 211, 153, 255]; // Emerald
    let bg = [11, 24, 22, 255];
    let border = [16, 185, 129, 255];
    fill_rounded_badge(&mut buf, bg, border);

    if val >= 10 {
        draw_digit(&mut buf, (val / 10) as u8, 4, 9, 2, 2, fg);
        draw_digit(&mut buf, (val % 10) as u8, 17, 9, 2, 2, fg);
    } else {
        draw_digit(&mut buf, val as u8, 11, 9, 2, 2, fg);
    }
    buf
}

pub fn build_temperature_tray_image(celsius: f32) -> Image<'static> {
    Image::new_owned(render_temperature_rgba(celsius), SIZE as u32, SIZE as u32)
}

pub fn build_cpu_fallback_tray_image(cpu_percent: f32) -> Image<'static> {
    Image::new_owned(render_cpu_fallback_rgba(cpu_percent), SIZE as u32, SIZE as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_32x32_rgba_icons_across_temp_ranges() {
        for temp in [8.0_f32, 36.4, 62.0, 84.5, 102.0] {
            let rgba = render_temperature_rgba(temp);
            assert_eq!(rgba.len(), 32 * 32 * 4);
            let opaque_pixels = rgba.chunks_exact(4).filter(|px| px[3] == 255).count();
            assert!(opaque_pixels > 700, "Badge should fill most of 32x32 canvas");
        }
        let cpu_rgba = render_cpu_fallback_rgba(24.0);
        assert_eq!(cpu_rgba.len(), 32 * 32 * 4);
    }
}
