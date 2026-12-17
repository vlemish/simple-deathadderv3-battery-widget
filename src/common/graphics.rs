//! Anti-aliased drawing of simple shapes by supersampling.
//! Pixels are 0xAARRGGBB with straight (not premultiplied) alpha.

/// Samples per pixel along each axis.
const SAMPLES: u32 = 4;

/// Lightning bolt in a unit box.
const BOLT: [(f32, f32); 6] = [(0.62, 0.0), (0.0, 0.58), (0.42, 0.58), (0.30, 1.0), (1.0, 0.38), (0.56, 0.38)];

pub struct Pixels {
    pub width: i32,
    pub height: i32,
    pub data: Vec<u32>,
}

/// What the mouse icon shows. Colors are 0xRRGGBB.
#[derive(Clone, Default, PartialEq)]
pub struct Gauge {
    pub level: Option<u8>,
    pub charging: bool,
    pub outline: u32,
    pub fill: u32,
}

/// Mouse outline that fills from the bottom like a battery, with a bolt on the right while charging.
pub fn mouse_gauge(size: i32, gauge: &Gauge) -> Pixels {
    let s = size as f32;
    let stroke = (s / 14.0).max(1.0);
    let gap = stroke * 0.7;
    let height = s * 0.875;
    let top = (s - height) / 2.0;
    let bottom = top + height;
    let width = height * if gauge.charging { 0.58 } else { 0.64 };
    let radius = width / 2.0;
    let center_x = if gauge.charging { s * 0.04 + radius } else { s / 2.0 };
    let seam_end = top + height * 0.38;
    let seam_half_width = stroke * 0.4;

    let fill_top_limit = top + stroke + gap;
    let fill_bottom = bottom - stroke - gap;
    let fill_radius = radius - stroke - gap;
    let fill_top = gauge.level.map(|level| {
        let edge = fill_bottom - (fill_bottom - fill_top_limit) * f32::from(level) / 100.0;
        // Keep a sliver visible for any non-zero level.
        if level > 0 { edge.min(fill_bottom - 1.0) } else { edge }
    });

    let bolt_left = center_x + radius + s * 0.06;
    let bolt_box = Rect { x: bolt_left, y: s * 0.15, width: s * 0.98 - bolt_left, height: s * 0.7 };

    rasterize(size, size, |x, y| {
        if gauge.charging && in_polygon(x, y, &BOLT, &bolt_box) {
            return Some(gauge.outline);
        }
        if !in_vertical_capsule(x, y, center_x, top, bottom, radius) {
            return None;
        }
        if !in_vertical_capsule(x, y, center_x, top + stroke, bottom - stroke, radius - stroke) {
            return Some(gauge.outline);
        }
        let on_seam = (x - center_x).abs() <= seam_half_width && y <= seam_end;
        let in_fill = fill_top.is_some_and(|edge| y >= edge)
            && in_vertical_capsule(x, y, center_x, fill_top_limit, fill_bottom, fill_radius);
        match (on_seam, in_fill) {
            (true, false) => Some(gauge.outline),
            (false, true) => Some(gauge.fill),
            _ => None,
        }
    })
}

/// Rounded progress bar.
#[cfg(windows)]
pub fn bar(width: i32, height: i32, level: Option<u8>, track: u32, fill: u32) -> Pixels {
    let radius = height as f32 / 2.0;
    let fill_right = level.map(|level| (width as f32 * f32::from(level) / 100.0).max(height as f32));
    rasterize(width, height, |x, y| {
        let center_y = radius;
        if !in_capsule(x, y, (radius, center_y), (width as f32 - radius, center_y), radius) {
            return None;
        }
        let filled = fill_right.is_some_and(|right| in_capsule(x, y, (radius, center_y), (right - radius, center_y), radius));
        Some(if filled { fill } else { track })
    })
}

fn rasterize(width: i32, height: i32, shade: impl Fn(f32, f32) -> Option<u32>) -> Pixels {
    let step = 1.0 / SAMPLES as f32;
    let mut data = Vec::with_capacity((width * height) as usize);
    for pixel_y in 0..height {
        for pixel_x in 0..width {
            let (mut red, mut green, mut blue, mut covered) = (0, 0, 0, 0);
            for sample_y in 0..SAMPLES {
                for sample_x in 0..SAMPLES {
                    let x = pixel_x as f32 + (sample_x as f32 + 0.5) * step;
                    let y = pixel_y as f32 + (sample_y as f32 + 0.5) * step;
                    if let Some(color) = shade(x, y) {
                        red += (color >> 16) & 0xFF;
                        green += (color >> 8) & 0xFF;
                        blue += color & 0xFF;
                        covered += 1;
                    }
                }
            }
            data.push(if covered == 0 {
                0
            } else {
                let alpha = covered * 255 / (SAMPLES * SAMPLES);
                (alpha << 24) | (red / covered) << 16 | (green / covered) << 8 | (blue / covered)
            });
        }
    }
    Pixels { width, height, data }
}

struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn in_vertical_capsule(x: f32, y: f32, center_x: f32, top: f32, bottom: f32, radius: f32) -> bool {
    in_capsule(x, y, (center_x, top + radius), (center_x, bottom - radius), radius)
}

/// Inside the set of points within `radius` of the segment a–b.
fn in_capsule(x: f32, y: f32, a: (f32, f32), b: (f32, f32), radius: f32) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / length_squared).clamp(0.0, 1.0) } else { 0.0 };
    let (nearest_x, nearest_y) = (a.0 + t * dx, a.1 + t * dy);
    (x - nearest_x).powi(2) + (y - nearest_y).powi(2) <= radius * radius
}

/// Even-odd test against a polygon given in unit coordinates of `area`.
fn in_polygon(x: f32, y: f32, points: &[(f32, f32)], area: &Rect) -> bool {
    let to_area = |(u, v): (f32, f32)| (area.x + u * area.width, area.y + v * area.height);
    let mut inside = false;
    let mut previous = to_area(points[points.len() - 1]);
    for &point in points {
        let current = to_area(point);
        if (current.1 > y) != (previous.1 > y)
            && x < (previous.0 - current.0) * (y - current.1) / (previous.1 - current.1) + current.0
        {
            inside = !inside;
        }
        previous = current;
    }
    inside
}
