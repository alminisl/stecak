//! Color resolution for terminal cells, built-in theme presets, and user themes from
//! `<config dir>/themes`: iTerm2 `.itermcolors` files, or `.yaml` files with the `colors:` fields.

use std::path::{Path, PathBuf};

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

use crate::config::{hex_or, ColorConfig, Config};

pub struct Theme {
    pub palette: [[f32; 3]; 256],
    pub fg: [f32; 3],
    pub bg: [f32; 3],
    pub cursor: [f32; 3],
    pub tab_bar: [f32; 3],
    pub tab_active: [f32; 3],
    pub selection: [f32; 3],
    pub search_match: [f32; 3],
    pub search_current: [f32; 3],
}

impl Theme {
    pub fn from_config(cfg: &Config) -> Theme {
        let c = &cfg.colors;
        let defaults = ColorConfig::default();
        let mut palette = [[0.0; 3]; 256];
        for (i, slot) in palette.iter_mut().take(16).enumerate() {
            let fallback = hex_or(&defaults.palette[i], [0.5; 3]);
            *slot = c.palette.get(i).map(|s| hex_or(s, fallback)).unwrap_or(fallback);
        }
        // xterm 6x6x6 color cube + 24-step grayscale ramp.
        let steps = [0.0, 95.0, 135.0, 175.0, 215.0, 255.0];
        for i in 0..216 {
            palette[16 + i] = [steps[i / 36] / 255.0, steps[(i / 6) % 6] / 255.0, steps[i % 6] / 255.0];
        }
        for i in 0..24 {
            palette[232 + i] = [(8.0 + i as f32 * 10.0) / 255.0; 3];
        }
        let h = |s: &str, d: &str| hex_or(s, hex_or(d, [0.5; 3]));
        Theme {
            palette,
            fg: h(&c.foreground, &defaults.foreground),
            bg: h(&c.background, &defaults.background),
            cursor: h(&c.cursor, &defaults.cursor),
            tab_bar: h(&c.tab_bar, &defaults.tab_bar),
            tab_active: h(&c.tab_active, &defaults.tab_active),
            selection: h(&c.selection, &defaults.selection),
            search_match: h(&c.search_match, &defaults.search_match),
            search_current: h(&c.search_current, &defaults.search_current),
        }
    }

    pub fn resolve(&self, color: Color, overrides: &Colors) -> [f32; 3] {
        let rgb = |c: Rgb| [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0];
        match color {
            Color::Spec(c) => rgb(c),
            Color::Indexed(i) => overrides[i as usize].map(rgb).unwrap_or(self.palette[i as usize]),
            Color::Named(n) => {
                if let Some(c) = overrides[n] {
                    return rgb(c);
                }
                let idx = n as usize;
                match n {
                    NamedColor::Foreground | NamedColor::BrightForeground => self.fg,
                    NamedColor::Background => self.bg,
                    NamedColor::Cursor => self.cursor,
                    NamedColor::DimForeground => dim(self.fg),
                    _ if idx < 16 => self.palette[idx],
                    // Dim{Black..White} follow DimForeground in the enum ordering.
                    _ => dim(self.palette[(idx - NamedColor::DimBlack as usize) % 8]),
                }
            }
        }
    }
}

pub fn dim(c: [f32; 3]) -> [f32; 3] {
    [c[0] * 0.66, c[1] * 0.66, c[2] * 0.66]
}

pub fn rgba(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// Perceived brightness, used to pick readable text on highlighted cells.
pub fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

pub struct Preset {
    pub name: &'static str,
    /// fg, bg, cursor, tab_bar, tab_active, selection, then 16 ANSI colors.
    colors: [&'static str; 22],
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Catppuccin Mocha",
        colors: [
            "#cdd6f4", "#1e1e2e", "#f5e0dc", "#181825", "#313244", "#585b70", //
            "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de", //
            "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
        ],
    },
    Preset {
        name: "Tokyo Night",
        colors: [
            "#c0caf5", "#1a1b26", "#c0caf5", "#16161e", "#292e42", "#33467c", //
            "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6", //
            "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
        ],
    },
    Preset {
        name: "Dracula",
        colors: [
            "#f8f8f2", "#282a36", "#f8f8f2", "#21222c", "#44475a", "#44475a", //
            "#21222c", "#ff5555", "#50fa7b", "#f1fa8c", "#bd93f9", "#ff79c6", "#8be9fd", "#f8f8f2", //
            "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5", "#d6acff", "#ff92df", "#a4ffff", "#ffffff",
        ],
    },
    Preset {
        name: "Gruvbox Dark",
        colors: [
            "#ebdbb2", "#282828", "#ebdbb2", "#1d2021", "#3c3836", "#504945", //
            "#282828", "#cc241d", "#98971a", "#d79921", "#458588", "#b16286", "#689d6a", "#a89984", //
            "#928374", "#fb4934", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#ebdbb2",
        ],
    },
    Preset {
        name: "Solarized Light",
        colors: [
            "#586e75", "#fdf6e3", "#586e75", "#eee8d5", "#fdf6e3", "#eee8d5", //
            "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5", //
            "#002b36", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
        ],
    },
    // Black-background themes, for OLED screens or a plain iTerm2-style look.
    Preset {
        // iTerm2's default "Dark Background" profile.
        name: "iTerm Dark",
        colors: [
            "#c7c7c7", "#000000", "#c7c7c7", "#000000", "#1c1c1c", "#3a4a5e", //
            "#000000", "#c91b00", "#00c200", "#c7c400", "#2225c4", "#ca30c7", "#00c5c7", "#c7c7c7", //
            "#686868", "#ff6e67", "#5ffa68", "#fffc67", "#6871ff", "#ff77ff", "#60fdff", "#ffffff",
        ],
    },
    Preset {
        // macOS Terminal's "Pro" profile.
        name: "Pro",
        colors: [
            "#f2f2f2", "#000000", "#4d4d4d", "#000000", "#1a1a1a", "#414141", //
            "#000000", "#990000", "#00a600", "#999900", "#2009db", "#b200b2", "#00a6b2", "#bfbfbf", //
            "#666666", "#e50000", "#00d900", "#e5e500", "#0000ff", "#e500e5", "#00e5e5", "#e5e5e5",
        ],
    },
    Preset {
        name: "Tomorrow Night Bright",
        colors: [
            "#eaeaea", "#000000", "#9f9f9f", "#000000", "#1c1c1c", "#424242", //
            "#000000", "#d54e53", "#b9ca4a", "#e7c547", "#7aa6da", "#c397d8", "#70c0b1", "#ffffff", //
            "#969896", "#d54e53", "#b9ca4a", "#e7c547", "#7aa6da", "#c397d8", "#70c0b1", "#ffffff",
        ],
    },
    Preset {
        // Catppuccin Mocha's palette on true black.
        name: "Catppuccin OLED",
        colors: [
            "#cdd6f4", "#000000", "#f5e0dc", "#000000", "#1e1e2e", "#45475a", //
            "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de", //
            "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
        ],
    },
    Preset {
        // Tokyo Night's palette on a near-black that keeps its blue tint.
        name: "Tokyo Night Midnight",
        colors: [
            "#c0caf5", "#0b0c12", "#c0caf5", "#07080c", "#1a1b26", "#283457", //
            "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6", //
            "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
        ],
    },
];

impl Preset {
    pub fn colors(&self) -> ColorConfig {
        let s = |i: usize| self.colors[i].to_string();
        ColorConfig {
            foreground: s(0),
            background: s(1),
            cursor: s(2),
            tab_bar: s(3),
            tab_active: s(4),
            selection: s(5),
            palette: (6..22).map(s).collect(),
            ..ColorConfig::default()
        }
    }
}

/// Every theme by name: the built-in presets, then the user's themes sorted by name.
/// Read from disk on each call, so files dropped into the folder show up without a restart.
pub fn all(dir: &Path) -> Vec<(String, ColorConfig)> {
    let mut user: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| load_file(&e.path())).collect();
    user.sort_by_key(|(name, _)| name.to_lowercase());
    PRESETS.iter().map(|p| (p.name.to_string(), p.colors())).chain(user).collect()
}

/// A theme file, named after the file. None for other files or unreadable themes.
pub fn load_file(path: &Path) -> Option<(String, ColorConfig)> {
    let name = path.file_stem()?.to_str()?.to_string();
    let text = std::fs::read_to_string(path).ok()?;
    let colors = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "itermcolors" => parse_itermcolors(&text),
        "yaml" | "yml" => serde_yaml::from_str(&text).map_err(|e| log::warn!("theme {}: {e}", path.display())).ok(),
        _ => None,
    }?;
    Some((name, colors))
}

/// Name of the theme `c` uses, if it is one of `themes`.
pub fn name_of<'a>(themes: &'a [(String, ColorConfig)], c: &ColorConfig) -> Option<&'a str> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    themes
        .iter()
        .find(|(_, t)| same(&t.background, &c.background) && same(&t.foreground, &c.foreground) && t.palette.len() == c.palette.len() && t.palette.iter().zip(&c.palette).all(|(a, b)| same(a, b)))
        .map(|(n, _)| n.as_str())
}

/// Write `colors` as `<dir>/<name>.yaml`. The name is reduced to safe file-name characters.
pub fn save(dir: &Path, name: &str, colors: &ColorConfig) -> std::io::Result<PathBuf> {
    let file: String = name.trim().chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).collect();
    let file = file.trim_matches(['.', ' ']);
    if file.is_empty() {
        return Err(std::io::Error::other("the theme needs a name"));
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{file}.yaml"));
    std::fs::write(&path, serde_yaml::to_string(colors).map_err(std::io::Error::other)?)?;
    Ok(path)
}

pub fn to_hex(c: [f32; 3]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// An iTerm2 color preset (an XML plist of `<key>Ansi 0 Color</key><dict>…components…</dict>`).
/// shortcut: component values are taken as sRGB even when the file says P3 or calibrated;
/// convert color spaces if imported themes look off.
pub fn parse_itermcolors(text: &str) -> Option<ColorConfig> {
    let mut c = ColorConfig::default();
    let (mut fg, mut bg) = (None, None);
    let mut rest = text;
    while let Some(i) = rest.find("<key>") {
        rest = &rest[i + 5..];
        let end = rest.find("</key>")?;
        let name = &rest[..end];
        let after = rest[end + 6..].trim_start();
        let Some(body) = after.strip_prefix("<dict>") else {
            rest = after;
            continue;
        };
        let close = body.find("</dict>").unwrap_or(body.len());
        rest = &body[close..];
        let Some(rgb) = iterm_color(&body[..close]) else { continue };
        let hex = to_hex(rgb);
        match name {
            "Foreground Color" => fg = Some(rgb),
            "Background Color" => bg = Some(rgb),
            "Cursor Color" => c.cursor = hex,
            "Selection Color" => c.selection = hex,
            _ => {
                if let Some(n) = name.strip_prefix("Ansi ").and_then(|n| n.strip_suffix(" Color")).and_then(|n| n.parse::<usize>().ok()).filter(|n| *n < 16) {
                    c.palette[n] = hex;
                }
            }
        }
    }
    let (fg, bg) = (fg?, bg?);
    c.foreground = to_hex(fg);
    c.background = to_hex(bg);
    // iTerm presets have no tab colors: derive them from the background.
    c.tab_bar = to_hex(mix(bg, [0.0; 3], 0.25));
    c.tab_active = to_hex(mix(bg, fg, 0.12));
    Some(c)
}

/// Red/Green/Blue components (0..1, `<real>` or `<integer>`) of one plist color dict.
fn iterm_color(dict: &str) -> Option<[f32; 3]> {
    let comp = |name: &str| -> Option<f32> {
        let rest = &dict[dict.find(&format!("<key>{name} Component</key>"))?..];
        let rest = &rest[rest.find("</key>")? + 6..];
        let value = rest.trim_start().split_once('>')?.1;
        value[..value.find('<')?].trim().parse().ok()
    };
    Some([comp("Red")?, comp("Green")?, comp("Blue")?])
}
