//! Settings model (Cmd+,): every row, its value, its control and how it changes. Shown in
//! the Settings window (`prefs.rs`); every change is applied live and written to the config.

use crate::config::{ColorConfig, Config};
use crate::theme;

#[derive(Clone, Copy, PartialEq)]
pub enum Item {
    Theme,
    ThemeEditor,
    Font,
    FontSize,
    LineHeight,
    Ligatures,
    Bosancica,
    Opacity,
    Blur,
    BlurRadius,
    Padding,
    ImagePath,
    ImageOpacity,
    ImageTint,
    ImageFit,
    Scrollback,
    OptionAsAlt,
    AlwaysShowTabs,
    Welcome,
    RestoreSession,
    AgentNotifications,
    ContextBar,
    CheckUpdates,
    OpenFile,
}

/// Rows in section order (↑↓ walks them all; the window shows the selected row's section).
pub const ITEMS: &[Item] = &[
    Item::Theme,
    Item::ThemeEditor,
    Item::Font,
    Item::FontSize,
    Item::LineHeight,
    Item::Ligatures,
    Item::Bosancica,
    Item::Opacity,
    Item::Blur,
    Item::BlurRadius,
    Item::Padding,
    Item::AlwaysShowTabs,
    Item::ImagePath,
    Item::ImageOpacity,
    Item::ImageTint,
    Item::ImageFit,
    Item::Scrollback,
    Item::OptionAsAlt,
    Item::Welcome,
    Item::RestoreSession,
    Item::CheckUpdates,
    Item::AgentNotifications,
    Item::ContextBar,
    Item::OpenFile,
];

/// Sidebar sections: (title, subtitle, range of ITEMS).
pub const SECTIONS: &[(&str, &str, std::ops::Range<usize>)] = &[
    ("Appearance", "Theme, colors and font", 0..7),
    ("Window", "Transparency, blur and layout", 7..12),
    ("Background", "An image behind the terminal, like iTerm2", 12..16),
    ("Terminal", "Scrollback, keyboard and startup", 16..21),
    ("AI & Agents", "Claude Code and Codex helpers", 21..23),
    ("Advanced", "Everything else lives in the config file", 23..24),
];

/// How a row is edited in the Settings window.
#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    Toggle,
    Slider,
    Stepper,
    Choice,
    Text,
    Button,
}

pub fn section_of(item: usize) -> usize {
    SECTIONS.iter().position(|(_, _, r)| r.contains(&item)).unwrap_or(0)
}

const MAX_BLUR: f32 = 64.0;

const FITS: [&str; 4] = ["cover", "contain", "stretch", "center"];

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    pub selected: usize,
    /// Some while the background-image path is being typed.
    pub editing: Option<String>,
    /// Whether the configured Bosančica font is installed (shown next to the toggle).
    pub bosancica_font_ok: bool,
    /// Installed monospace families the Font row cycles through.
    pub fonts: Vec<String>,
    /// Built-in and user themes the Theme row cycles through (read when the page opens).
    pub themes: Vec<(String, ColorConfig)>,
}

pub enum Outcome {
    None,
    Changed(Config),
    OpenFile,
    ThemeEditor,
}

fn on_off(b: bool) -> String {
    if b { "on".into() } else { "off".into() }
}

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Theme => "Theme",
            Item::ThemeEditor => "Colors",
            Item::Font => "Font",
            Item::FontSize => "Font size",
            Item::LineHeight => "Line height",
            Item::Ligatures => "Ligatures",
            Item::Bosancica => "Bosančica mode (⌘⇧B)",
            Item::Opacity => "Window opacity",
            Item::Blur => "Background blur",
            Item::BlurRadius => "Blur strength",
            Item::Padding => "Padding",
            Item::ImagePath => "Image",
            Item::ImageOpacity => "Image opacity",
            Item::ImageTint => "Color tint over image",
            Item::ImageFit => "Image fit",
            Item::Scrollback => "Scrollback lines",
            Item::OptionAsAlt => "Option key as Alt",
            Item::AlwaysShowTabs => "Always show tab bar",
            Item::Welcome => "Welcome screen at launch",
            Item::RestoreSession => "Restore sessions at launch",
            Item::AgentNotifications => "Agent notifications",
            Item::ContextBar => "Claude context bar",
            Item::CheckUpdates => "Check for updates at launch",
            Item::OpenFile => "Config file",
        }
    }

    pub fn control(self) -> Control {
        match self {
            Item::Opacity | Item::BlurRadius | Item::ImageOpacity | Item::ImageTint => Control::Slider,
            Item::FontSize | Item::LineHeight | Item::Padding | Item::Scrollback => Control::Stepper,
            Item::Theme | Item::Font | Item::ImageFit => Control::Choice,
            Item::ImagePath => Control::Text,
            Item::ThemeEditor | Item::OpenFile => Control::Button,
            _ => Control::Toggle,
        }
    }

    /// Slider position, 0..1.
    pub fn fraction(self, c: &Config) -> f32 {
        match self {
            Item::Opacity => c.window.opacity,
            Item::BlurRadius => c.window.blur_radius as f32 / MAX_BLUR,
            Item::ImageOpacity => c.background_image.opacity,
            Item::ImageTint => c.background_image.tint,
            _ => 0.0,
        }
        .clamp(0.0, 1.0)
    }

    pub fn set_fraction(self, c: &mut Config, f: f32) {
        let pct = (f.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        match self {
            Item::Opacity => c.window.opacity = pct,
            Item::BlurRadius => c.window.blur_radius = ((f * MAX_BLUR).round() as u32).max(1),
            Item::ImageOpacity => c.background_image.opacity = pct,
            Item::ImageTint => c.background_image.tint = pct,
            _ => {}
        }
    }

    pub fn value(self, c: &Config) -> String {
        match self {
            Item::Theme => "Custom".into(),
            Item::ThemeEditor => "colors, opacity, blur".into(),
            Item::Font => c.font.family.first().cloned().unwrap_or_default(),
            Item::FontSize => format!("{:.0}", c.font.size),
            Item::LineHeight => format!("{:.2}", c.font.line_height),
            Item::Ligatures => on_off(c.font.ligatures),
            Item::Bosancica => on_off(c.bosancica.enabled),
            Item::Opacity => format!("{:.0}%", c.window.opacity * 100.0),
            Item::Blur => on_off(c.window.blur),
            Item::BlurRadius => format!("{}", c.window.blur_radius),
            Item::Padding => format!("{:.0}", c.window.padding),
            Item::ImagePath => c.background_image.path.clone(),
            Item::ImageOpacity => format!("{:.0}%", c.background_image.opacity * 100.0),
            Item::ImageTint => format!("{:.0}%", c.background_image.tint * 100.0),
            Item::ImageFit => c.background_image.fit.clone(),
            Item::Scrollback => format!("{}", c.scrollback),
            Item::OptionAsAlt => on_off(c.option_as_alt),
            Item::AlwaysShowTabs => on_off(c.tabs.always_show),
            Item::Welcome => on_off(c.welcome),
            Item::RestoreSession => on_off(c.restore_session),
            Item::AgentNotifications => on_off(c.agent.notifications),
            Item::ContextBar => on_off(c.agent.context_bar),
            Item::CheckUpdates => on_off(c.check_for_updates),
            Item::OpenFile => crate::config::find_config_path().map_or("creates ~/.config/stecak/config.yaml".into(), |p| crate::browser::tilde(&p)),
        }
    }

    /// Change the value by one step in `dir` (-1 or +1).
    fn adjust(self, c: &mut Config, dir: i32) -> bool {
        let d = dir as f32;
        match self {
            Item::FontSize => c.font.size = (c.font.size + d).clamp(6.0, 72.0),
            Item::LineHeight => c.font.line_height = ((c.font.line_height + 0.05 * d) * 100.0).round() / 100.0,
            Item::Ligatures => c.font.ligatures = !c.font.ligatures,
            Item::Bosancica => c.bosancica.enabled = !c.bosancica.enabled,
            Item::Opacity => c.window.opacity = ((c.window.opacity + 0.05 * d).clamp(0.0, 1.0) * 100.0).round() / 100.0,
            Item::Blur => c.window.blur = !c.window.blur,
            Item::BlurRadius => c.window.blur_radius = (c.window.blur_radius as i32 + 4 * dir).clamp(1, MAX_BLUR as i32) as u32,
            Item::Padding => c.window.padding = (c.window.padding + 2.0 * d).clamp(0.0, 64.0),
            Item::ImagePath => return false,
            Item::ImageOpacity => c.background_image.opacity = ((c.background_image.opacity + 0.05 * d).clamp(0.0, 1.0) * 100.0).round() / 100.0,
            Item::ImageTint => c.background_image.tint = ((c.background_image.tint + 0.05 * d).clamp(0.0, 1.0) * 100.0).round() / 100.0,
            Item::ImageFit => {
                let cur = FITS.iter().position(|f| *f == c.background_image.fit).unwrap_or(0) as i32;
                c.background_image.fit = FITS[(cur + dir).rem_euclid(FITS.len() as i32) as usize].into();
            }
            Item::Scrollback => c.scrollback = (c.scrollback as i64 + 1000 * dir as i64).clamp(0, 100_000) as usize,
            Item::OptionAsAlt => c.option_as_alt = !c.option_as_alt,
            Item::AlwaysShowTabs => c.tabs.always_show = !c.tabs.always_show,
            Item::Welcome => c.welcome = !c.welcome,
            Item::RestoreSession => c.restore_session = !c.restore_session,
            Item::AgentNotifications => c.agent.notifications = !c.agent.notifications,
            Item::ContextBar => c.agent.context_bar = !c.agent.context_bar,
            Item::CheckUpdates => c.check_for_updates = !c.check_for_updates,
            // Need the font / theme lists: see Settings::cycle_font and cycle_theme.
            Item::Theme | Item::Font | Item::ThemeEditor | Item::OpenFile => return false,
        }
        true
    }
}

pub enum Key<'a> {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Tab,
    Text(&'a str),
}

impl Settings {
    /// The font in use: the first configured family that's installed.
    fn current_font(&self, cfg: &Config) -> Option<usize> {
        cfg.font.family.iter().find_map(|f| self.fonts.iter().position(|n| n == f))
    }

    /// Move to the previous/next installed font; it goes first in `font.family`, and the
    /// rest of the list stays as fallback.
    fn cycle_font(&self, c: &mut Config, dir: i32) -> bool {
        if self.fonts.is_empty() {
            return false;
        }
        let cur = self.current_font(c).map_or(-1, |i| i as i32);
        let next = self.fonts[(cur + dir).rem_euclid(self.fonts.len() as i32) as usize].clone();
        c.font.family.retain(|f| *f != next);
        c.font.family.insert(0, next);
        true
    }

    fn cycle_theme(&self, c: &mut Config, dir: i32) -> bool {
        if self.themes.is_empty() {
            return false;
        }
        let cur = self.themes.iter().position(|(n, _)| Some(n.as_str()) == theme::name_of(&self.themes, &c.colors)).map_or(-1, |i| i as i32);
        c.colors = self.themes[(cur + dir).rem_euclid(self.themes.len() as i32) as usize].1.clone();
        true
    }

    /// `themes_dir`: the user's theme folder, re-read on each open.
    pub fn toggle(&mut self, themes_dir: &std::path::Path) {
        self.open = !self.open;
        self.editing = None;
        if self.open {
            self.themes = theme::all(themes_dir);
        }
    }

    pub fn handle(&mut self, key: Key, cfg: &Config) -> Outcome {
        // Typing a background-image path.
        if let Some(buf) = self.editing.as_mut() {
            match key {
                Key::Text(t) => buf.push_str(t),
                Key::Backspace => {
                    buf.pop();
                }
                Key::Escape => self.editing = None,
                Key::Enter => {
                    let mut c = cfg.clone();
                    c.background_image.path = self.editing.take().unwrap_or_default().trim().to_string();
                    return Outcome::Changed(c);
                }
                _ => {}
            }
            return Outcome::None;
        }
        let item = ITEMS[self.selected];
        let mut c = cfg.clone();
        let changed = match key {
            Key::Up => {
                self.selected = (self.selected + ITEMS.len() - 1) % ITEMS.len();
                false
            }
            Key::Down => {
                self.selected = (self.selected + 1) % ITEMS.len();
                false
            }
            Key::Left | Key::Right | Key::Enter if item == Item::Theme => self.cycle_theme(&mut c, if matches!(key, Key::Left) { -1 } else { 1 }),
            Key::Left | Key::Right | Key::Enter if item == Item::Font => self.cycle_font(&mut c, if matches!(key, Key::Left) { -1 } else { 1 }),
            Key::Left => item.adjust(&mut c, -1),
            Key::Right => item.adjust(&mut c, 1),
            Key::Enter => match item {
                Item::OpenFile => return Outcome::OpenFile,
                Item::ThemeEditor => return Outcome::ThemeEditor,
                Item::ImagePath => {
                    self.editing = Some(cfg.background_image.path.clone());
                    false
                }
                _ => item.adjust(&mut c, 1),
            },
            Key::Backspace if item == Item::ImagePath => {
                c.background_image.path.clear();
                true
            }
            Key::Escape => {
                self.open = false;
                false
            }
            _ => false,
        };
        if changed { Outcome::Changed(c) } else { Outcome::None }
    }

    /// Text shown for each row: (label, value, selected).
    pub fn rows<'a>(&'a self, cfg: &'a Config) -> impl Iterator<Item = (&'static str, String, bool)> + 'a {
        ITEMS.iter().enumerate().map(move |(i, item)| {
            let value = match (&self.editing, item) {
                (Some(buf), Item::ImagePath) => format!("{buf}▏"),
                (_, Item::Theme) => theme::name_of(&self.themes, &cfg.colors).unwrap_or("Custom").to_string(),
                (_, Item::Font) => self.current_font(cfg).map_or_else(|| item.value(cfg), |i| self.fonts[i].clone()),
                (_, Item::Bosancica) if !self.bosancica_font_ok => format!("{} — font \"{}\" not found", item.value(cfg), cfg.bosancica.font),
                _ => item.value(cfg),
            };
            (item.label(), value, i == self.selected)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjust_and_theme_cycle() {
        let cfg = Config::default();
        let mut s = Settings { open: true, themes: theme::all(std::path::Path::new("")), ..Default::default() };
        // Theme: default colors are the first preset; Right moves to the second.
        match s.handle(Key::Right, &cfg) {
            Outcome::Changed(c) => assert_eq!(theme::name_of(&s.themes, &c.colors), Some(theme::PRESETS[1].name)),
            _ => panic!("theme should change"),
        }
        // Font: cycles installed families, keeping the old ones as fallback.
        s.fonts = vec!["Fira Code".into(), "JetBrains Mono".into(), "Menlo".into()];
        s.handle(Key::Down, &cfg);
        s.handle(Key::Down, &cfg);
        match s.handle(Key::Right, &cfg) {
            Outcome::Changed(c) => assert_eq!(c.font.family[..2], ["Menlo".to_string(), "JetBrains Mono".to_string()]),
            _ => panic!("font should change"),
        }
        s.handle(Key::Down, &cfg);
        match s.handle(Key::Right, &cfg) {
            Outcome::Changed(c) => assert_eq!(c.font.size, cfg.font.size + 1.0),
            _ => panic!("font size should change"),
        }
    }
}

/// Keyboard shortcut legend: (keys, action).
pub fn shortcuts() -> &'static [(&'static str, &'static str)] {
    if cfg!(target_os = "macos") {
        &[
            ("⌘T / ⌘W", "New tab / close pane"),
            ("⌘D / ⌘⇧D", "Split right / split down"),
            ("⌘] / ⌘[", "Next / previous pane"),
            ("⌘⇧] / ⌘⇧[  ⌘1…9", "Next / previous tab, go to tab"),
            ("⌘F  ⌘G / ⌘⇧G", "Find, next / previous match"),
            ("⌘C / ⌘V", "Copy / paste"),
            ("⌘K", "Clear scrollback"),
            ("⌘⌫", "Delete to start of line (Ctrl+U)"),
            ("⌘= / ⌘- / ⌘0", "Font bigger / smaller / reset"),
            ("⌘⇧A", "Open agent (claude) in a split"),
            ("⌘J", "Show / hide the agent chat panel"),
            ("⌘⇧S", "Session browser: resume Claude / Codex"),
            ("⌘I", "Ask AI for a command (typed, never run)"),
            ("⌘⇧E", "Explain the last error with the agent"),
            ("⌘⇧L", "Send selection (or last output) to agent"),
            ("⌘⇧P", "Command palette: actions, themes, fonts"),
            ("⇧⏎", "Newline in agent prompts"),
            ("⌘-click", "Open link, or file:line in your editor"),
            ("double / triple click", "Select word / line"),
            ("⌘⇧B", "Bosančica mode"),
            ("⌘,", "Settings (and the config file)"),
            ("⌘/", "This list"),
        ]
    } else {
        &[
            ("Ctrl+Shift+T / W", "New tab / close pane"),
            ("Ctrl+Shift+D / E", "Split right / split down"),
            ("Ctrl+Shift+] / [", "Next / previous pane"),
            ("Ctrl+Tab  Ctrl+Shift+1…9", "Next tab, go to tab"),
            ("Ctrl+Shift+F  G", "Find, next match"),
            ("Ctrl+Shift+C / V", "Copy / paste"),
            ("Ctrl+Shift+K", "Clear scrollback"),
            ("Ctrl+Shift+= / - / 0", "Font bigger / smaller / reset"),
            ("Ctrl+Shift+A", "Open agent (claude) in a split"),
            ("Ctrl+Shift+J", "Show / hide the agent chat panel"),
            ("Ctrl+Shift+S", "Session browser: resume Claude / Codex"),
            ("Ctrl+Shift+I", "Ask AI for a command (typed, never run)"),
            ("Ctrl+Shift+X", "Explain the last error with the agent"),
            ("Ctrl+Shift+L", "Send selection (or last output) to agent"),
            ("Ctrl+Shift+P", "Command palette: actions, themes, fonts"),
            ("Shift+Enter", "Newline in agent prompts"),
            ("Ctrl+click", "Open link, or file:line in your editor"),
            ("double / triple click", "Select word / line"),
            ("Ctrl+Shift+B", "Bosančica mode"),
            ("Ctrl+Shift+,", "Settings (and the config file)"),
            ("Ctrl+Shift+/", "This list"),
        ]
    }
}
