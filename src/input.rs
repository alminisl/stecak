//! Keyboard → app shortcut or bytes for the PTY (xterm encoding).

use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::layout::Dir;

pub enum Action {
    NewTab,
    ClosePane,
    NextTab,
    PrevTab,
    SelectTab(usize),
    Split(Dir),
    NextPane,
    PrevPane,
    OpenSettings,
    Copy,
    Paste,
    Find,
    FindNext,
    FindPrev,
    ClearScrollback,
    ToggleBosancica,
    AgentSplit,
    /// Show / hide the tab's agent as a side panel (opening one if there's none).
    ToggleAgent,
    Shortcuts,
    Sessions,
    Palette,
    AskAi,
    ExplainError,
    SendToAgent,
    FontBigger,
    FontSmaller,
    FontReset,
    /// Move the focused pane's divider (see `Node::nudge`).
    ResizePane(Dir, f32),
    ZoomPane,
    ToggleFullscreen,
    Write(Vec<u8>),
}

/// App shortcuts use Cmd on macOS and Ctrl+Shift elsewhere, so plain Ctrl+letter
/// always reaches the shell.
pub fn is_app_modifier(m: ModifiersState) -> bool {
    if cfg!(target_os = "macos") {
        m.super_key()
    } else {
        m.control_key() && m.shift_key()
    }
}

/// Canonical form of a user keybinding ("Shift+Cmd+ArrowLeft" → "shift+cmd+left").
/// Unknown modifiers give "", which never matches a key press.
pub fn normalize(combo: &str) -> String {
    let combo = combo.trim().to_lowercase();
    // "cmd++" binds the + key itself.
    let (mods, key) = match combo.strip_suffix("++") {
        Some(m) => (m, "+"),
        None => combo.rsplit_once('+').unwrap_or(("", combo.as_str())),
    };
    let mut on = [false; 4];
    for m in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
        match m {
            "ctrl" | "control" => on[0] = true,
            "alt" | "opt" | "option" => on[1] = true,
            "shift" => on[2] = true,
            "cmd" | "command" | "super" | "win" | "meta" => on[3] = true,
            _ => return String::new(),
        }
    }
    let key = key.trim();
    let key = match key.strip_prefix("arrow").unwrap_or(key) {
        "return" => "enter",
        "esc" => "escape",
        k => k,
    };
    ["ctrl", "alt", "shift", "cmd"].iter().zip(on).filter(|(_, on)| *on).map(|(n, _)| *n).chain([key]).collect::<Vec<_>>().join("+")
}

/// A key press as a canonical combo (see `normalize`); None for a bare modifier.
pub fn combo(event: &KeyEvent, m: ModifiersState) -> Option<String> {
    let key = match &event.logical_key {
        Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super | NamedKey::Meta | NamedKey::Hyper) => return None,
        Key::Named(n) => format!("{n:?}"),
        _ => match event.key_without_modifiers() {
            Key::Character(c) => c.to_string(),
            _ => return None,
        },
    };
    let mods = [(m.control_key(), "ctrl+"), (m.alt_key(), "alt+"), (m.shift_key(), "shift+"), (m.super_key(), "cmd+")];
    Some(normalize(&(mods.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect::<String>() + &key)))
}

fn shortcut(event: &KeyEvent, m: ModifiersState) -> Option<Action> {
    match event.logical_key {
        Key::Named(NamedKey::Tab) if m.control_key() => return Some(if m.shift_key() { Action::PrevTab } else { Action::NextTab }),
        Key::Named(NamedKey::PageDown) if m.control_key() && !m.shift_key() => return Some(Action::NextTab),
        Key::Named(NamedKey::PageUp) if m.control_key() && !m.shift_key() => return Some(Action::PrevTab),
        _ => {}
    }
    // Resize splits: Alt+Shift+arrows like Windows Terminal (Cmd+Ctrl+arrows on macOS, like iTerm2).
    let mac = cfg!(target_os = "macos");
    let resize = if mac { m.super_key() && m.control_key() } else { m.alt_key() && m.shift_key() && !m.control_key() };
    if let Key::Named(named) = &event.logical_key {
        let step = 0.05;
        match named {
            NamedKey::ArrowLeft if resize => return Some(Action::ResizePane(Dir::Horizontal, -step)),
            NamedKey::ArrowRight if resize => return Some(Action::ResizePane(Dir::Horizontal, step)),
            NamedKey::ArrowUp if resize => return Some(Action::ResizePane(Dir::Vertical, -step)),
            NamedKey::ArrowDown if resize => return Some(Action::ResizePane(Dir::Vertical, step)),
            // Zoom the focused pane: Cmd+Shift+Enter (iTerm2), Ctrl+Shift+Enter elsewhere.
            NamedKey::Enter if is_app_modifier(m) && (m.shift_key() || !mac) => return Some(Action::ZoomPane),
            // F11 like Windows Terminal; macOS uses the menu's Enter Full Screen (Ctrl+Cmd+F).
            NamedKey::F11 if !mac && m.is_empty() => return Some(Action::ToggleFullscreen),
            _ => {}
        }
    }
    if !is_app_modifier(m) {
        return None;
    }
    let Key::Character(c) = event.key_without_modifiers() else { return None };
    // On macOS Shift is a free extra modifier; elsewhere it is part of Ctrl+Shift already.
    let shift = mac && m.shift_key();
    Some(match c.as_str() {
        "t" => Action::NewTab,
        "w" => Action::ClosePane,
        "d" if shift => Action::Split(Dir::Vertical),
        "d" => Action::Split(Dir::Horizontal),
        "e" if shift => Action::ExplainError,
        "e" if !mac => Action::Split(Dir::Vertical),
        "x" if !mac => Action::ExplainError,
        "p" if shift || !mac => Action::Palette,
        "l" if shift || !mac => Action::SendToAgent,
        "i" => Action::AskAi,
        "," => Action::OpenSettings,
        "/" | "?" => Action::Shortcuts,
        "c" => Action::Copy,
        "v" => Action::Paste,
        "f" => Action::Find,
        "g" if shift => Action::FindPrev,
        "g" => Action::FindNext,
        "k" => Action::ClearScrollback,
        "b" if shift || !mac => Action::ToggleBosancica,
        "a" if shift || !mac => Action::AgentSplit,
        "j" => Action::ToggleAgent,
        "s" if shift || !mac => Action::Sessions,
        // iTerm2 conventions: Cmd+Shift+]/[ = tabs, Cmd+]/[ = panes.
        "]" | "}" if shift => Action::NextTab,
        "[" | "{" if shift => Action::PrevTab,
        "]" => Action::NextPane,
        "[" => Action::PrevPane,
        "=" | "+" => Action::FontBigger,
        "-" => Action::FontSmaller,
        "0" => Action::FontReset,
        d if d.len() == 1 && ('1'..='9').contains(&d.chars().next().unwrap()) => {
            Action::SelectTab(d.parse::<usize>().unwrap() - 1)
        }
        _ => return None,
    })
}

pub fn translate(event: &KeyEvent, m: ModifiersState, app_cursor: bool, option_as_alt: bool) -> Option<Action> {
    if let Some(a) = shortcut(event, m) {
        return Some(a);
    }
    if cfg!(target_os = "macos") && m.super_key() {
        // Cmd+Backspace deletes to line start, sent as Ctrl+U like iTerm2 and Ghostty.
        if event.logical_key == Key::Named(NamedKey::Backspace) {
            return Some(Action::Write(b"\x15".to_vec()));
        }
        return None; // Unbound Cmd shortcuts are swallowed, never sent to the shell.
    }
    let bytes = encode(event, m, app_cursor, option_as_alt)?;
    Some(Action::Write(bytes))
}

fn encode(event: &KeyEvent, m: ModifiersState, app_cursor: bool, option_as_alt: bool) -> Option<Vec<u8>> {
    // xterm modifier parameter: 1 + shift + 2*alt + 4*ctrl.
    let modp = 1 + m.shift_key() as u8 + 2 * m.alt_key() as u8 + 4 * m.control_key() as u8;
    let csi = |final_: char| -> Vec<u8> {
        if modp > 1 {
            format!("\x1b[1;{modp}{final_}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{final_}").into_bytes()
        } else {
            format!("\x1b[{final_}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modp > 1 { format!("\x1b[{n};{modp}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };

    if let Key::Named(named) = &event.logical_key {
        let out = match named {
            // Shift+Enter = newline in agent prompts (Claude Code reads ESC CR as "insert newline",
            // the same thing iTerm2's /terminal-setup configures).
            NamedKey::Enter if m.shift_key() => b"\x1b\r".to_vec(),
            NamedKey::Enter => b"\r".to_vec(),
            NamedKey::Backspace => if m.control_key() { b"\x08".to_vec() } else if m.alt_key() { b"\x1b\x7f".to_vec() } else { b"\x7f".to_vec() },
            NamedKey::Tab => if m.shift_key() { b"\x1b[Z".to_vec() } else { b"\t".to_vec() },
            NamedKey::Escape => b"\x1b".to_vec(),
            NamedKey::Space => if m.control_key() { vec![0] } else if m.alt_key() { b"\x1b ".to_vec() } else { b" ".to_vec() },
            NamedKey::ArrowUp => csi('A'),
            NamedKey::ArrowDown => csi('B'),
            NamedKey::ArrowRight => csi('C'),
            NamedKey::ArrowLeft => csi('D'),
            NamedKey::Home => csi('H'),
            NamedKey::End => csi('F'),
            NamedKey::Insert => tilde(2),
            NamedKey::Delete => tilde(3),
            NamedKey::PageUp => tilde(5),
            NamedKey::PageDown => tilde(6),
            NamedKey::F1 => b"\x1bOP".to_vec(),
            NamedKey::F2 => b"\x1bOQ".to_vec(),
            NamedKey::F3 => b"\x1bOR".to_vec(),
            NamedKey::F4 => b"\x1bOS".to_vec(),
            NamedKey::F5 => tilde(15),
            NamedKey::F6 => tilde(17),
            NamedKey::F7 => tilde(18),
            NamedKey::F8 => tilde(19),
            NamedKey::F9 => tilde(20),
            NamedKey::F10 => tilde(21),
            NamedKey::F11 => tilde(23),
            NamedKey::F12 => tilde(24),
            _ => return None,
        };
        return Some(out);
    }

    // Ctrl+key → C0 control codes.
    if m.control_key() {
        if let Key::Character(c) = event.key_without_modifiers() {
            let ch = c.chars().next()?;
            let code = match ch.to_ascii_lowercase() {
                'a'..='z' => Some(ch.to_ascii_lowercase() as u8 - b'a' + 1),
                '@' | '2' | ' ' => Some(0),
                '[' | '3' => Some(0x1b),
                '\\' | '4' => Some(0x1c),
                ']' | '5' => Some(0x1d),
                '^' | '6' => Some(0x1e),
                '_' | '-' | '7' => Some(0x1f),
                '8' => Some(0x7f),
                _ => None,
            };
            if let Some(code) = code {
                return Some(if m.alt_key() { vec![0x1b, code] } else { vec![code] });
            }
        }
    }

    // Alt/Option+key → ESC prefix (on macOS only when option_as_alt, otherwise Option composes characters).
    let alt_as_meta = m.alt_key() && (!cfg!(target_os = "macos") || option_as_alt);
    if alt_as_meta {
        if let Key::Character(c) = event.key_without_modifiers() {
            let s = if m.shift_key() { c.to_uppercase() } else { c.to_string() };
            let mut out = vec![0x1b];
            out.extend_from_slice(s.as_bytes());
            return Some(out);
        }
    }

    event.text.as_ref().map(|t| t.as_bytes().to_vec())
}
