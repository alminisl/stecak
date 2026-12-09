//! The Settings window (Cmd+,): a separate native window with a sidebar of sections and a
//! control per setting (switch, slider, −/+ stepper, ‹ › picker, text field, button). It
//! draws with its own `Renderer`; the rows, values and changes come from `settings.rs`.

use std::sync::Arc;

use winit::window::Window;

use crate::config::Config;
use crate::layout::Rect;
use crate::renderer::{Renderer, Shape};
use crate::settings::{self, Control, Item, Key, Outcome, Settings, ITEMS, SECTIONS};
use crate::theme::{luma, rgba, Theme};

const WHITE: [f32; 4] = [1.0; 4];

#[derive(Clone, Copy)]
enum Hit {
    Section(usize),
    Row(usize),
    /// Act like this key on the row: Left / Right (‹ ›, −/+, switch) or Enter (buttons, fields).
    Key(usize, i8),
    Slider(usize),
}

pub struct Prefs {
    pub window: Arc<Window>,
    pub renderer: Renderer,
    pub mouse: (f32, f32),
    pub focused: bool,
    /// Sidebar section shown; `SECTIONS.len()` is the keyboard shortcut list.
    pub section: usize,
    /// Slider being dragged, and where its track is.
    drag: Option<(usize, Rect)>,
    hits: Vec<(Rect, Hit)>,
}

impl Prefs {
    pub fn new(window: Arc<Window>, renderer: Renderer, section: usize) -> Self {
        Prefs { window, renderer, mouse: (0.0, 0.0), focused: true, section, drag: None, hits: Vec::new() }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// A click: select what's under it and act on it like the matching key.
    pub fn press(&mut self, s: &mut Settings, cfg: &Config) -> Outcome {
        let (x, y) = self.mouse;
        let Some(hit) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h) else {
            s.editing = None;
            return Outcome::None;
        };
        if !matches!(hit, Hit::Key(i, 0) if ITEMS[i] == Item::ImagePath) {
            s.editing = None;
        }
        match hit {
            Hit::Section(i) => {
                self.section = i;
                if let Some((_, _, r)) = SECTIONS.get(i) {
                    s.selected = r.start;
                }
                Outcome::None
            }
            Hit::Row(i) => {
                s.selected = i;
                Outcome::None
            }
            Hit::Key(i, dir) => {
                s.selected = i;
                if ITEMS[i] == Item::ImagePath && s.editing.is_some() {
                    return Outcome::None;
                }
                s.handle(
                    match dir {
                        -1 => Key::Left,
                        1 => Key::Right,
                        _ => Key::Enter,
                    },
                    cfg,
                )
            }
            Hit::Slider(i) => {
                s.selected = i;
                let track = self.hits.iter().find_map(|(r, h)| matches!(h, Hit::Slider(j) if *j == i).then_some(*r)).unwrap_or_default();
                self.drag = Some((i, track));
                self.motion(cfg)
            }
        }
    }

    /// Mouse moved: while dragging a slider, the config with its new value (not saved yet).
    pub fn motion(&mut self, cfg: &Config) -> Outcome {
        let Some((i, track)) = self.drag else { return Outcome::None };
        let mut c = cfg.clone();
        ITEMS[i].set_fraction(&mut c, (self.mouse.0 - track.x) / track.w.max(1.0));
        if c == *cfg { Outcome::None } else { Outcome::Changed(c) }
    }

    /// Mouse up. True if a slider drag ended (the caller saves the config).
    pub fn release(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub fn draw(&mut self, t: &Theme, s: &Settings, cfg: &Config, themes_dir: &str) {
        let r = &mut self.renderer;
        let sc = r.scale;
        let (cw, ch) = r.cell();
        let (w, h) = r.size();
        let fg = |a: f32| rgba(t.fg, a);
        let accent = t.palette[4];
        let mid = |y: f32, h: f32| (y + (h - ch) / 2.0).round();
        let text_w = |r: &Renderer, text: &str| r.text_end(text, 0.0, f32::MAX);
        let mut hits = Vec::new();
        r.begin();

        // Sidebar.
        let side = (220.0 * sc).round();
        r.rect(0.0, 0.0, w, h, rgba(t.bg, 1.0));
        r.rect(0.0, 0.0, side, h, rgba(t.tab_bar, 1.0));
        r.rect(side, 0.0, sc.max(1.0), h, fg(0.08));
        let pad = (16.0 * sc).round();
        let item_h = (ch * 2.0).max(32.0 * sc).round();
        let mut y = pad;
        r.text("SETTINGS", side / 2.0 - text_w(r, "SETTINGS") / 2.0, y, side, fg(0.4));
        y += ch + 14.0 * sc;
        let names: Vec<&str> = SECTIONS.iter().map(|(n, _, _)| *n).chain(["Shortcuts"]).collect();
        for (i, name) in names.iter().enumerate() {
            let rect = Rect { x: pad / 2.0, y, w: side - pad, h: item_h };
            if i == self.section {
                r.rounded(rect.x, rect.y, rect.w, rect.h, 8.0 * sc, rgba(t.tab_active, 1.0));
                r.rounded(rect.x, rect.y + item_h * 0.25, 3.0 * sc, item_h * 0.5, 1.5 * sc, rgba(accent, 1.0));
            }
            r.text(name, rect.x + 14.0 * sc, mid(y, item_h), rect.x + rect.w, fg(if i == self.section { 1.0 } else { 0.7 }));
            hits.push((rect, Hit::Section(i)));
            y += item_h + 2.0 * sc;
        }
        let version = format!("Stećak {}", env!("CARGO_PKG_VERSION"));
        r.text(&version, pad, h - pad - ch, side - pad, fg(0.35));

        // Content: section title, subtitle, then a card of rows.
        let x0 = side + (32.0 * sc).round();
        let x1 = w - (32.0 * sc).round();
        let mut y = (28.0 * sc).round();
        let (title, subtitle) = SECTIONS.get(self.section).map_or(("Keyboard shortcuts", "Press these in the terminal window"), |(t, st, _)| (*t, *st));
        r.text(title, x0, y, x1, fg(1.0));
        y += ch + 6.0 * sc;
        r.text(subtitle, x0, y, x1, fg(0.5));
        y += ch + 20.0 * sc;
        let row_h = (ch * 2.5).max(46.0 * sc).round();
        let card_pad = (16.0 * sc).round();

        if self.section == SECTIONS.len() {
            let list = settings::shortcuts();
            let line = (ch * 1.9).round();
            r.rounded(x0, y, x1 - x0, line * list.len() as f32 + card_pad, 10.0 * sc, fg(0.04));
            let keys_w = 26.0 * cw;
            for (i, (keys, action)) in list.iter().enumerate() {
                let ry = y + card_pad / 2.0 + i as f32 * line;
                if i > 0 {
                    r.rect(x0 + card_pad, ry, x1 - x0 - 2.0 * card_pad, sc.max(1.0), fg(0.05));
                }
                r.text(keys, x0 + card_pad, mid(ry, line), x0 + card_pad + keys_w, rgba(accent, 1.0));
                r.text(action, x0 + card_pad + keys_w, mid(ry, line), x1 - card_pad, fg(0.85));
            }
        } else {
            let range = SECTIONS[self.section].2.clone();
            let rows: Vec<_> = s.rows(cfg).collect();
            r.rounded(x0, y, x1 - x0, row_h * range.len() as f32, 10.0 * sc, fg(0.04));
            for (n, i) in range.enumerate() {
                let item = ITEMS[i];
                let (label, value, selected) = (rows[i].0, rows[i].1.clone(), rows[i].2);
                let ry = y + n as f32 * row_h;
                let row = Rect { x: x0, y: ry, w: x1 - x0, h: row_h };
                hits.push((row, Hit::Row(i)));
                if n > 0 {
                    r.rect(x0 + card_pad, ry, x1 - x0 - 2.0 * card_pad, sc.max(1.0), fg(0.05));
                }
                if selected {
                    r.rounded(x0 + 3.0 * sc, ry + 3.0 * sc, x1 - x0 - 6.0 * sc, row_h - 6.0 * sc, 8.0 * sc, fg(0.04));
                }
                // A note after " — " (e.g. a missing font) goes under the label.
                let (shown, note) = match value.split_once(" — ") {
                    Some((v, n)) => (v.to_string(), Some(n.to_string())),
                    None => (value, None),
                };
                match &note {
                    Some(note) => {
                        r.text(label, x0 + card_pad, ry + row_h / 2.0 - ch, x1, fg(0.95));
                        r.text(note, x0 + card_pad, ry + row_h / 2.0, x0 + (x1 - x0) * 0.55, rgba(t.palette[1], 0.9));
                    }
                    None => r.text(label, x0 + card_pad, mid(ry, row_h), x1, fg(0.95)),
                }
                let right = x1 - card_pad;
                let cy = ry + row_h / 2.0;
                let ctrl_h = (ch * 1.6).max(26.0 * sc).round();
                let ctrl_y = (cy - ctrl_h / 2.0).round();
                match item.control() {
                    Control::Toggle => {
                        let on = shown == "on";
                        let (tw, th) = (38.0 * sc, 22.0 * sc);
                        let tx = right - tw;
                        r.rounded(tx, cy - th / 2.0, tw, th, th / 2.0, if on { rgba(accent, 1.0) } else { fg(0.2) });
                        let kx = if on { tx + tw - th + 2.0 * sc } else { tx + 2.0 * sc };
                        r.shape(Shape::Fill, kx - 2.0 * sc, cy - th / 2.0, th, th + 2.0 * sc, th / 2.0, 4.0 * sc, [0.0, 0.0, 0.0, 0.25]);
                        r.rounded(kx, cy - th / 2.0 + 2.0 * sc, th - 4.0 * sc, th - 4.0 * sc, th / 2.0, WHITE);
                        hits.push((row, Hit::Key(i, 1)));
                    }
                    Control::Slider => {
                        let tw = (220.0 * sc).round();
                        let tx = right - tw - 9.0 * sc;
                        let frac = item.fraction(cfg);
                        let value = if item == Item::BlurRadius { shown } else { format!("{:.0}%", frac * 100.0) };
                        r.text(&value, tx - 14.0 * sc - text_w(r, &value), mid(ry, row_h), tx, fg(0.6));
                        r.rounded(tx, cy - 2.0 * sc, tw, 4.0 * sc, 2.0 * sc, fg(0.15));
                        r.rounded(tx, cy - 2.0 * sc, (tw * frac).max(4.0 * sc), 4.0 * sc, 2.0 * sc, rgba(accent, 1.0));
                        let kx = tx + tw * frac;
                        r.shape(Shape::Fill, kx - 11.0 * sc, cy - 10.0 * sc, 22.0 * sc, 22.0 * sc, 11.0 * sc, 6.0 * sc, [0.0, 0.0, 0.0, 0.35]);
                        r.rounded(kx - 8.0 * sc, cy - 8.0 * sc, 16.0 * sc, 16.0 * sc, 8.0 * sc, WHITE);
                        hits.push((Rect { x: tx - 9.0 * sc, y: ry, w: tw + 18.0 * sc, h: row_h }, Hit::Slider(i)));
                    }
                    Control::Stepper => {
                        let bw = ctrl_h;
                        let vw = (8.0 * cw).round();
                        let plus = Rect { x: right - bw, y: ctrl_y, w: bw, h: ctrl_h };
                        let minus = Rect { x: plus.x - vw - bw, ..plus };
                        for (b, sym, dir) in [(minus, "−", -1), (plus, "+", 1)] {
                            r.rounded(b.x, b.y, b.w, b.h, 7.0 * sc, fg(0.08));
                            r.text(sym, (b.x + (b.w - text_w(r, sym)) / 2.0).round(), mid(b.y, b.h), b.x + b.w, fg(0.9));
                            hits.push((b, Hit::Key(i, dir)));
                        }
                        r.text(&shown, (minus.x + bw + (vw - text_w(r, &shown)) / 2.0).round(), mid(ry, row_h), plus.x, fg(1.0));
                    }
                    Control::Choice => {
                        let cw_ = (text_w(r, &shown) + 2.0 * ctrl_h + 24.0 * sc).clamp(180.0 * sc, (x1 - x0) * 0.55).round();
                        let chip = Rect { x: right - cw_, y: ctrl_y, w: cw_, h: ctrl_h };
                        r.rounded(chip.x, chip.y, chip.w, chip.h, 7.0 * sc, fg(0.08));
                        let prev = Rect { w: ctrl_h, ..chip };
                        let next = Rect { x: chip.x + chip.w - ctrl_h, w: ctrl_h, ..chip };
                        r.text("‹", (prev.x + (ctrl_h - text_w(r, "‹")) / 2.0).round(), mid(chip.y, ctrl_h), prev.x + ctrl_h, fg(0.7));
                        r.text("›", (next.x + (ctrl_h - text_w(r, "›")) / 2.0).round(), mid(chip.y, ctrl_h), next.x + ctrl_h, fg(0.7));
                        let vx = (chip.x + (chip.w - text_w(r, &shown)) / 2.0).max(prev.x + ctrl_h).round();
                        r.text(&shown, vx, mid(chip.y, ctrl_h), next.x, fg(1.0));
                        hits.push((prev, Hit::Key(i, -1)));
                        hits.push((next, Hit::Key(i, 1)));
                    }
                    Control::Text => {
                        let fw = ((x1 - x0) * 0.55).round();
                        let f = Rect { x: right - fw, y: ctrl_y, w: fw, h: ctrl_h };
                        let editing = s.editing.is_some();
                        if editing {
                            r.rounded(f.x - 2.0 * sc, f.y - 2.0 * sc, f.w + 4.0 * sc, f.h + 4.0 * sc, 9.0 * sc, rgba(accent, 0.9));
                            r.rounded(f.x, f.y, f.w, f.h, 7.0 * sc, rgba(t.bg, 1.0));
                        }
                        r.rounded(f.x, f.y, f.w, f.h, 7.0 * sc, fg(0.07));
                        let (text, alpha) = if shown.is_empty() && !editing { ("Click to type a path, or drop an image".to_string(), 0.4) } else { (shown, 1.0) };
                        // Long paths: show the end, where the file name is.
                        let max = ((f.w - 20.0 * sc) / cw).floor().max(4.0) as usize;
                        let n = text.chars().count();
                        let text = if n > max { format!("…{}", text.chars().skip(n - max + 1).collect::<String>()) } else { text };
                        r.text(&text, f.x + 10.0 * sc, mid(f.y, ctrl_h), f.x + f.w - 6.0 * sc, fg(alpha));
                        hits.push((f, Hit::Key(i, 0)));
                    }
                    Control::Button => {
                        let (text, primary) = if item == Item::ThemeEditor { ("Edit colors…", true) } else { ("Open in editor", false) };
                        let bw = (text_w(r, text) + 28.0 * sc).round();
                        let b = Rect { x: right - bw, y: ctrl_y, w: bw, h: ctrl_h };
                        let color = if primary {
                            r.rounded(b.x, b.y, b.w, b.h, 7.0 * sc, rgba(accent, 1.0));
                            if luma(accent) > 0.55 { [0.06, 0.06, 0.08, 1.0] } else { WHITE }
                        } else {
                            r.rounded(b.x, b.y, b.w, b.h, 7.0 * sc, fg(0.1));
                            fg(1.0)
                        };
                        r.text(text, b.x + 14.0 * sc, mid(b.y, ctrl_h), b.x + b.w, color);
                        if item == Item::OpenFile {
                            r.text(&shown, x0 + card_pad + 14.0 * cw, mid(ry, row_h), b.x - 12.0 * sc, fg(0.45));
                        }
                        hits.push((b, Hit::Key(i, 0)));
                    }
                }
            }
            let foot = match self.section {
                0 => format!("Your own themes: .itermcolors or .yaml files in {themes_dir} (or drop one on this window)."),
                _ => "Changes apply right away and are saved to your config.".to_string(),
            };
            r.text(&foot, x0, y + row_h * SECTIONS[self.section].2.len() as f32 + 14.0 * sc, x1, fg(0.4));
        }
        self.hits = hits;
    }
}
