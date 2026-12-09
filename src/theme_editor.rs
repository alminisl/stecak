//! Theme editor (palette → "Theme editor", or Settings → "Customize theme…"): a modal panel
//! with a color picker for every theme color, opacity and blur sliders, and "save as theme"
//! into the user's themes folder. Every change is previewed live on the terminal behind it;
//! Cancel puts the config from before the editor opened back.

use crate::config::{hex_or, parse_hex, ColorConfig, Config};
use crate::layout::Rect;
use crate::renderer::{Renderer, Shape};
use crate::settings::Key;
use crate::theme::{self, luma, rgba, to_hex, Theme};

const UI: [&str; 8] = ["Foreground", "Background", "Cursor", "Selection", "Tab bar", "Active tab", "Search match", "Current match"];
const ANSI: [&str; 8] = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];
const SLOTS: usize = 24;
const MAX_BLUR: f32 = 64.0;
const WHITE: [f32; 4] = [1.0; 4];

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    SatVal,
    Hue,
    Opacity,
    Blur,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Hex,
    Name,
}

/// Where things were drawn last frame, for clicks.
#[derive(Default)]
struct Layout {
    sv: Rect,
    hue: Rect,
    opacity: Rect,
    blur: Rect,
    slots: Vec<Rect>,
    hex: Rect,
    name: Rect,
    prev: Rect,
    next: Rect,
    close: Rect,
    cancel: Rect,
    save: Rect,
    apply: Rect,
}

pub enum Outcome {
    None,
    /// Show this config live, without saving it.
    Preview(Config),
    /// Keep it: save the config.
    Apply(Config),
    /// Save the colors as a theme with this name, and the config.
    Save(Config, String),
    /// Put this (the config from before) back.
    Cancel(Config),
}

#[derive(Default)]
pub struct Editor {
    pub open: bool,
    /// Shown in the footer instead of the hint, e.g. why saving failed.
    pub status: String,
    original: Config,
    themes: Vec<(String, ColorConfig)>,
    themes_dir: String,
    slot: usize,
    /// Hue, saturation, value of the selected color. Kept here (not re-derived from the hex)
    /// so the hue survives dragging through gray.
    hsv: [f32; 3],
    drag: Option<Drag>,
    focus: Option<Field>,
    hex: String,
    name: String,
    layout: Layout,
}

fn slot_mut(c: &mut ColorConfig, i: usize) -> &mut String {
    match i {
        0 => &mut c.foreground,
        1 => &mut c.background,
        2 => &mut c.cursor,
        3 => &mut c.selection,
        4 => &mut c.tab_bar,
        5 => &mut c.tab_active,
        6 => &mut c.search_match,
        7 => &mut c.search_current,
        _ => &mut c.palette[i - 8],
    }
}

/// A full 16-color palette, so every slot exists.
fn complete(mut c: ColorConfig) -> ColorConfig {
    let d = ColorConfig::default();
    let n = c.palette.len();
    c.palette.extend(d.palette.into_iter().skip(n));
    c
}

fn slot_rgb(c: &ColorConfig, i: usize) -> [f32; 3] {
    let mut c = complete(c.clone());
    hex_or(slot_mut(&mut c, i), [0.5; 3])
}

fn slot_name(i: usize) -> String {
    match i {
        0..8 => UI[i].to_string(),
        8..16 => format!("{} · ANSI {}", ANSI[i - 8], i - 8),
        _ => format!("Bright {} · ANSI {}", ANSI[i - 16].to_lowercase(), i - 8),
    }
}

fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, if max == 0.0 { 0.0 } else { d / max }, max]
}

fn from_hsv([h, s, v]: [f32; 3]) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

impl Editor {
    /// `themes`: built-in and user themes; `themes_dir`: shown in the footer hint.
    pub fn open(&mut self, cfg: &Config, themes: Vec<(String, ColorConfig)>, themes_dir: String) {
        // A user theme keeps its name (saving updates it); a built-in one gets a new name.
        let user = themes.iter().position(|(n, _)| Some(n.as_str()) == theme::name_of(&themes, &cfg.colors)).filter(|i| *i >= theme::PRESETS.len());
        let name = match (user, theme::name_of(&themes, &cfg.colors)) {
            (Some(_), Some(n)) => n.to_string(),
            (None, Some(n)) => format!("{n} custom"),
            _ => "My theme".into(),
        };
        *self = Editor { open: true, original: cfg.clone(), themes, themes_dir, name, ..Default::default() };
        self.select(0, cfg);
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn select(&mut self, i: usize, cfg: &Config) {
        self.slot = i;
        let rgb = slot_rgb(&cfg.colors, i);
        self.hex = to_hex(rgb);
        self.hsv = to_hsv(rgb);
    }

    fn with_color(&self, cfg: &Config, hex: String) -> Outcome {
        let mut c = cfg.clone();
        c.colors = complete(c.colors);
        *slot_mut(&mut c.colors, self.slot) = hex;
        if c == *cfg { Outcome::None } else { Outcome::Preview(c) }
    }

    fn set_hsv(&mut self, cfg: &Config) -> Outcome {
        self.hex = to_hex(from_hsv(self.hsv));
        self.with_color(cfg, self.hex.clone())
    }

    fn step_theme(&mut self, dir: i32, cfg: &Config) -> Outcome {
        if self.themes.is_empty() {
            return Outcome::None;
        }
        let cur = self.themes.iter().position(|(n, _)| Some(n.as_str()) == theme::name_of(&self.themes, &cfg.colors)).map_or(-1, |i| i as i32);
        let mut c = cfg.clone();
        c.colors = self.themes[(cur + dir).rem_euclid(self.themes.len() as i32) as usize].1.clone();
        self.select(self.slot, &c);
        Outcome::Preview(c)
    }

    pub fn cancel(&mut self) -> Outcome {
        self.open = false;
        Outcome::Cancel(std::mem::take(&mut self.original))
    }

    fn save(&mut self, cfg: &Config) -> Outcome {
        Outcome::Save(cfg.clone(), self.name.trim().to_string())
    }

    pub fn press(&mut self, x: f32, y: f32, cfg: &Config) -> Outcome {
        let l = &self.layout;
        let hit = |r: &Rect| r.contains(x, y);
        self.focus = None;
        if hit(&l.hex) {
            self.focus = Some(Field::Hex);
        } else if hit(&l.name) {
            self.focus = Some(Field::Name);
        } else if hit(&l.close) || hit(&l.cancel) {
            return self.cancel();
        } else if hit(&l.apply) {
            return Outcome::Apply(cfg.clone());
        } else if hit(&l.save) {
            return self.save(cfg);
        } else if hit(&l.prev) || hit(&l.next) {
            return self.step_theme(if hit(&l.prev) { -1 } else { 1 }, cfg);
        } else if let Some(i) = l.slots.iter().position(hit) {
            self.select(i, cfg);
        } else if let Some(d) = [(l.sv, Drag::SatVal), (l.hue, Drag::Hue), (l.opacity, Drag::Opacity), (l.blur, Drag::Blur)].iter().find(|(r, _)| hit(r)).map(|(_, d)| *d) {
            self.drag = Some(d);
            return self.motion(x, y, cfg);
        }
        Outcome::None
    }

    pub fn motion(&mut self, x: f32, y: f32, cfg: &Config) -> Outcome {
        let Some(drag) = self.drag else { return Outcome::None };
        let l = &self.layout;
        let fx = |r: Rect| ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
        let mut c = cfg.clone();
        match drag {
            Drag::SatVal => {
                self.hsv[1] = fx(l.sv);
                self.hsv[2] = 1.0 - ((y - l.sv.y) / l.sv.h.max(1.0)).clamp(0.0, 1.0);
                return self.set_hsv(cfg);
            }
            Drag::Hue => {
                self.hsv[0] = fx(l.hue).min(0.999);
                return self.set_hsv(cfg);
            }
            Drag::Opacity => c.window.opacity = (fx(l.opacity) * 100.0).round() / 100.0,
            Drag::Blur => {
                let radius = (fx(l.blur) * MAX_BLUR).round() as u32;
                c.window.blur = radius > 0;
                c.window.blur_radius = radius.max(1);
            }
        }
        if c == *cfg { Outcome::None } else { Outcome::Preview(c) }
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    pub fn key(&mut self, key: Key, cfg: &Config) -> Outcome {
        match (self.focus, key) {
            (Some(_), Key::Escape) => self.focus = None,
            (None, Key::Escape) => return self.cancel(),
            (_, Key::Tab) => {
                self.focus = match self.focus {
                    None => Some(Field::Hex),
                    Some(Field::Hex) => Some(Field::Name),
                    Some(Field::Name) => None,
                }
            }
            (Some(Field::Hex), Key::Text(t)) => {
                for ch in t.chars().filter(char::is_ascii_hexdigit) {
                    if self.hex.len() < 7 {
                        self.hex.push(ch.to_ascii_lowercase());
                    }
                }
                if let Some(rgb) = parse_hex(&self.hex) {
                    self.hsv = to_hsv(rgb);
                    return self.with_color(cfg, self.hex.clone());
                }
            }
            (Some(Field::Hex), Key::Backspace) => {
                if self.hex.len() > 1 {
                    self.hex.pop();
                }
            }
            (Some(Field::Name), Key::Text(t)) => {
                if self.name.chars().count() < 40 {
                    self.name.push_str(t);
                }
            }
            (Some(Field::Name), Key::Backspace) => {
                self.name.pop();
            }
            (Some(Field::Name), Key::Enter) => return self.save(cfg),
            (_, Key::Enter) => return Outcome::Apply(cfg.clone()),
            (None, Key::Up) => self.select((self.slot + SLOTS - 1) % SLOTS, cfg),
            (None, Key::Down) => self.select((self.slot + 1) % SLOTS, cfg),
            (None, Key::Left) => return self.step_theme(-1, cfg),
            (None, Key::Right) => return self.step_theme(1, cfg),
            _ => {}
        }
        Outcome::None
    }

    pub fn draw(&mut self, r: &mut Renderer, t: &Theme, cfg: &Config) {
        let s = r.scale;
        let (cw, ch) = r.cell();
        let (win_w, win_h) = r.size();
        let fg = |a: f32| rgba(t.fg, a);
        let accent = t.palette[4];
        let surface = t.tab_bar;
        let text_w = |r: &Renderer, text: &str| r.text_end(text, 0.0, f32::MAX);
        let mid = |y: f32, h: f32| (y + (h - ch) / 2.0).round();

        let pad = (22.0 * s).round();
        let row = (ch * 1.6).max(26.0 * s).round();
        let label_h = (ch + 12.0 * s).round();
        let gap = (28.0 * s).round();
        let w = (780.0 * s).min(win_w - 24.0 * s).max(0.0);
        let col_w = ((w - 2.0 * pad - gap) / 2.0).floor();
        let sw_gap = (7.0 * s).round();
        let sw = ((col_w - 7.0 * sw_gap) / 8.0).min(row * 1.25).floor();
        let header_h = pad + row + 10.0 * s;
        let left_h = label_h + 8.0 * row + 14.0 * s + label_h + 2.0 * sw + sw_gap;
        let footer_h = 18.0 * s + row + 8.0 * s + 12.0 * s + ch + pad;
        let h = header_h + left_h + footer_h;
        let (x, y) = (((win_w - w) / 2.0).round(), ((win_h - h) / 2.0).round().max(0.0));
        let colors = complete(cfg.colors.clone());

        // Backdrop light enough to see the live preview, soft shadow, hairline border, panel.
        r.rect(0.0, 0.0, win_w, win_h, [0.0, 0.0, 0.0, 0.22]);
        let blur = 36.0 * s;
        r.shape(Shape::Fill, x - blur * 0.6, y - blur * 0.4, w + blur * 1.2, h + blur * 1.2, 14.0 * s + blur * 0.6, blur, [0.0, 0.0, 0.0, 0.5]);
        r.rounded(x - s, y - s, w + 2.0 * s, h + 2.0 * s, 13.0 * s, fg(0.12));
        r.rounded(x, y, w, h, 12.0 * s, rgba(surface, 1.0));

        // Header: title, theme switcher, close.
        r.text("Theme editor", x + pad, mid(y + pad, row), x + w / 2.0, fg(1.0));
        let close = Rect { x: x + w - pad - row, y: y + pad, w: row, h: row };
        r.text("✕", close.x + ((row - cw) / 2.0).round(), mid(close.y, row), close.x + row, fg(0.55));
        let base = theme::name_of(&self.themes, &colors).unwrap_or("Custom");
        let chip_w = (24.0 * cw).max(text_w(r, base) + 2.0 * row + 16.0 * s).round();
        let chip = Rect { x: close.x - 10.0 * s - chip_w, y: y + pad, w: chip_w, h: row };
        r.rounded(chip.x, chip.y, chip.w, chip.h, 8.0 * s, fg(0.07));
        let prev = Rect { w: row, ..chip };
        let next = Rect { x: chip.x + chip.w - row, w: row, ..chip };
        r.text("‹", prev.x + ((row - cw) / 2.0).round(), mid(chip.y, row), prev.x + row, fg(0.8));
        r.text("›", next.x + ((row - cw) / 2.0).round(), mid(chip.y, row), next.x + row, fg(0.8));
        r.text(base, (chip.x + (chip.w - text_w(r, base)) / 2.0).round(), mid(chip.y, row), next.x, fg(0.9));

        // Left column: interface colors, then the 16 ANSI colors.
        let (lx, rx) = (x + pad, x + pad + col_w + gap);
        let section = |r: &mut Renderer, title: &str, x: f32, y: f32| r.text(title, x, y, x + col_w, fg(0.45));
        let mut slots = Vec::with_capacity(SLOTS);
        let mut cy = y + header_h;
        section(r, "INTERFACE", lx, cy);
        cy += label_h;
        for (i, name) in UI.iter().enumerate() {
            let rect = Rect { x: lx, y: cy, w: col_w, h: row };
            if i == self.slot {
                r.rounded(rect.x, rect.y, rect.w, rect.h, 8.0 * s, rgba(t.tab_active, 1.0));
            }
            let d = (row - 12.0 * s).round();
            let (sx, sy) = (lx + 6.0 * s, cy + ((row - d) / 2.0).round());
            r.rounded(sx - s, sy - s, d + 2.0 * s, d + 2.0 * s, 6.0 * s, fg(0.18));
            r.rounded(sx, sy, d, d, 5.0 * s, rgba(slot_rgb(&colors, i), 1.0));
            r.text(name, sx + d + 12.0 * s, mid(cy, row), lx + col_w * 0.6, fg(if i == self.slot { 1.0 } else { 0.8 }));
            let hex = to_hex(slot_rgb(&colors, i));
            r.text(&hex, lx + col_w - 10.0 * s - text_w(r, &hex), mid(cy, row), lx + col_w, fg(0.45));
            slots.push(rect);
            cy += row;
        }
        cy += 14.0 * s;
        section(r, "ANSI COLORS", lx, cy);
        cy += label_h;
        for i in 0..16 {
            let rect = Rect { x: lx + (i % 8) as f32 * (sw + sw_gap), y: cy + (i / 8) as f32 * (sw + sw_gap), w: sw, h: sw };
            if i + 8 == self.slot {
                r.rounded(rect.x - 3.0 * s, rect.y - 3.0 * s, sw + 6.0 * s, sw + 6.0 * s, 9.0 * s, rgba(accent, 1.0));
                r.rounded(rect.x - 1.5 * s, rect.y - 1.5 * s, sw + 3.0 * s, sw + 3.0 * s, 7.5 * s, rgba(surface, 1.0));
            } else {
                r.rounded(rect.x - s, rect.y - s, sw + 2.0 * s, sw + 2.0 * s, 7.0 * s, fg(0.15));
            }
            r.rounded(rect.x, rect.y, sw, sw, 6.0 * s, rgba(slot_rgb(&colors, i + 8), 1.0));
            slots.push(rect);
        }

        // Right column: picker for the selected color, then window sliders.
        let rest = 12.0 * s + 12.0 * s + 16.0 * s + row + 18.0 * s + label_h + 2.0 * row;
        let sv = Rect { x: rx, y: y + header_h + label_h, w: col_w, h: (left_h - label_h - rest).max(80.0 * s) };
        section(r, "COLOR", rx, y + header_h);
        r.shape(Shape::SatVal, sv.x, sv.y, sv.w, sv.h, 8.0 * s, 0.0, rgba(from_hsv([self.hsv[0], 1.0, 1.0]), 1.0));
        let current = from_hsv(self.hsv);
        let (kx, ky) = (sv.x + self.hsv[1] * sv.w, sv.y + (1.0 - self.hsv[2]) * sv.h);
        knob(r, s, kx, ky, current);
        let hue = Rect { x: rx, y: sv.y + sv.h + 14.0 * s, w: col_w, h: 12.0 * s };
        r.shape(Shape::Hue, hue.x, hue.y, hue.w, hue.h, 6.0 * s, 0.0, WHITE);
        let hx = (hue.x + self.hsv[0] * hue.w).round();
        r.rounded(hx - 4.0 * s, hue.y - 3.0 * s, 8.0 * s, hue.h + 6.0 * s, 4.0 * s, [0.0, 0.0, 0.0, 0.35]);
        r.rounded(hx - 3.0 * s, hue.y - 2.0 * s, 6.0 * s, hue.h + 4.0 * s, 3.0 * s, WHITE);
        // Hit areas a bit taller than the thin bar.
        let hue_hit = Rect { y: hue.y - 6.0 * s, h: hue.h + 12.0 * s, ..hue };

        let hy = hue.y + hue.h + 16.0 * s;
        r.rounded(rx, hy, row, row, 8.0 * s, fg(0.18));
        r.rounded(rx + s, hy + s, row - 2.0 * s, row - 2.0 * s, 7.0 * s, rgba(slot_rgb(&colors, self.slot), 1.0));
        let hex_field = Rect { x: rx + row + 10.0 * s, y: hy, w: (10.0 * cw + 20.0 * s).round(), h: row };
        let caret = |on: bool| if on { "▏" } else { "" };
        field(r, s, hex_field, self.focus == Some(Field::Hex), t);
        let hex_on = self.focus == Some(Field::Hex);
        r.text(&format!("{}{}", self.hex, caret(hex_on)), hex_field.x + 10.0 * s, mid(hy, row), hex_field.x + hex_field.w, fg(if parse_hex(&self.hex).is_some() { 1.0 } else { 0.5 }));
        r.text(&slot_name(self.slot), hex_field.x + hex_field.w + 12.0 * s, mid(hy, row), rx + col_w, fg(0.55));

        let mut wy = hy + row + 18.0 * s;
        section(r, "WINDOW", rx, wy);
        wy += label_h;
        let blur_on = cfg.window.blur;
        let blur_value = if !blur_on {
            "off".to_string()
        } else if cfg!(target_os = "macos") {
            format!("{}", cfg.window.blur_radius)
        } else {
            "on".to_string()
        };
        let sliders = [
            ("Opacity", format!("{:.0}%", cfg.window.opacity * 100.0), cfg.window.opacity.clamp(0.0, 1.0)),
            ("Blur", blur_value, if blur_on { (cfg.window.blur_radius as f32 / MAX_BLUR).min(1.0) } else { 0.0 }),
        ];
        let mut tracks = [Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }; 2];
        for (i, (label, value, frac)) in sliders.iter().enumerate() {
            let ry = wy + i as f32 * row;
            let tx = rx + 10.0 * cw;
            let tw = col_w - 10.0 * cw - 6.0 * cw;
            let c = ry + row / 2.0;
            r.text(label, rx, mid(ry, row), tx, fg(0.8));
            r.text(value, rx + col_w - text_w(r, value), mid(ry, row), rx + col_w, fg(0.55));
            r.rounded(tx, c - 2.0 * s, tw, 4.0 * s, 2.0 * s, fg(0.15));
            r.rounded(tx, c - 2.0 * s, (tw * frac).max(4.0 * s), 4.0 * s, 2.0 * s, rgba(accent, 1.0));
            let kx = tx + tw * frac;
            r.shape(Shape::Fill, kx - 11.0 * s, c - 10.0 * s, 22.0 * s, 22.0 * s, 11.0 * s, 6.0 * s, [0.0, 0.0, 0.0, 0.35]);
            r.rounded(kx - 8.0 * s, c - 8.0 * s, 16.0 * s, 16.0 * s, 8.0 * s, WHITE);
            tracks[i] = Rect { x: tx, y: ry, w: tw, h: row };
        }

        // Footer: divider, theme name, buttons, hint.
        let fy = y + header_h + left_h + 18.0 * s;
        r.rect(x + s, fy - 9.0 * s, w - 2.0 * s, s.max(1.0), fg(0.08));
        let bh = row + 8.0 * s;
        let name_field = Rect { x: lx, y: fy, w: col_w, h: bh };
        let name_on = self.focus == Some(Field::Name);
        field(r, s, name_field, name_on, t);
        if self.name.is_empty() && !name_on {
            r.text("Theme name", lx + 12.0 * s, mid(fy, bh), lx + col_w, fg(0.4));
        } else {
            r.text(&format!("{}{}", self.name, caret(name_on)), lx + 12.0 * s, mid(fy, bh), lx + col_w - 8.0 * s, fg(1.0));
        }
        let button = |r: &mut Renderer, right: f32, label: &str, kind: u8| -> Rect {
            let bw = (text_w(r, label) + 32.0 * s).round();
            let b = Rect { x: right - bw, y: fy, w: bw, h: bh };
            let color = match kind {
                0 => {
                    r.rounded(b.x, b.y, b.w, b.h, 8.0 * s, rgba(accent, 1.0));
                    if luma(accent) > 0.55 { [0.06, 0.06, 0.08, 1.0] } else { WHITE }
                }
                1 => {
                    r.rounded(b.x, b.y, b.w, b.h, 8.0 * s, fg(0.10));
                    fg(1.0)
                }
                _ => fg(0.7),
            };
            r.text(label, b.x + 16.0 * s, mid(fy, bh), b.x + b.w, color);
            b
        };
        let apply = button(r, x + w - pad, "Apply", 0);
        let save = button(r, apply.x - 8.0 * s, "Save as theme", 1);
        let cancel = button(r, save.x - 8.0 * s, "Cancel", 2);
        let hint = if self.status.is_empty() {
            format!("Drop .itermcolors files on the window to import · themes live in {}", self.themes_dir)
        } else {
            self.status.clone()
        };
        let hint_color = if self.status.is_empty() { fg(0.4) } else { rgba(t.palette[1], 1.0) };
        r.text(&hint, lx, fy + bh + 12.0 * s, x + w - pad, hint_color);

        self.layout = Layout {
            sv,
            hue: hue_hit,
            opacity: tracks[0],
            blur: tracks[1],
            slots,
            hex: hex_field,
            name: name_field,
            prev,
            next,
            close,
            cancel,
            save,
            apply,
        };
    }
}

/// Round picker handle: shadow, white ring, the color inside.
fn knob(r: &mut Renderer, s: f32, x: f32, y: f32, color: [f32; 3]) {
    r.shape(Shape::Fill, x - 11.0 * s, y - 10.0 * s, 22.0 * s, 22.0 * s, 11.0 * s, 6.0 * s, [0.0, 0.0, 0.0, 0.4]);
    r.rounded(x - 8.0 * s, y - 8.0 * s, 16.0 * s, 16.0 * s, 8.0 * s, WHITE);
    r.rounded(x - 5.5 * s, y - 5.5 * s, 11.0 * s, 11.0 * s, 5.5 * s, rgba(color, 1.0));
}

/// Text input background; an accent outline while it has focus.
fn field(r: &mut Renderer, s: f32, f: Rect, focused: bool, t: &Theme) {
    if focused {
        r.rounded(f.x - 2.0 * s, f.y - 2.0 * s, f.w + 4.0 * s, f.h + 4.0 * s, 10.0 * s, rgba(t.palette[4], 0.9));
        r.rounded(f.x, f.y, f.w, f.h, 8.0 * s, rgba(t.tab_bar, 1.0));
    }
    r.rounded(f.x, f.y, f.w, f.h, 8.0 * s, rgba(t.fg, 0.07));
}
