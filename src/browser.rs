//! Session browser (Cmd+Shift+S): a searchable list of saved Claude Code and Codex
//! sessions; Enter or a click resumes one in a new tab.

use crate::agents::{self, Session};

#[derive(Default)]
pub struct Browser {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub loading: bool,
    all: Vec<Session>,
}

pub enum Key<'a> {
    Up,
    Down,
    Enter,
    Escape,
    Backspace,
    Text(&'a str),
}

impl Browser {
    pub fn open(&mut self, proxy: winit::event_loop::EventLoopProxy<crate::pane::UserEvent>) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        if self.loading { return; }
        let cached = self.all.clone();
        self.loading = std::thread::Builder::new().name("session-scan".into()).spawn(move || {
            let _ = proxy.send_event(crate::pane::UserEvent::Sessions(agents::list_sessions(300, &cached)));
        }).map_err(|e| log::warn!("session scan: {e}")).is_ok();
    }

    pub fn refresh(&mut self, sessions: Vec<Session>) {
        let selection = self.visible().get(self.selected).map(|s| (s.tool, s.id.clone()));
        self.all = sessions;
        self.loading = false;
        self.selected = self.visible().iter().position(|s| selection.as_ref().is_some_and(|(tool, id)| *tool == s.tool && *id == s.id)).unwrap_or(0);
    }

    pub fn visible(&self) -> Vec<&Session> {
        self.all.iter().filter(|s| s.matches(&self.query)).collect()
    }

    /// Returns the session to resume, if Enter picked one.
    pub fn handle(&mut self, key: Key) -> Option<Session> {
        let n = self.visible().len();
        match key {
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = (self.selected + 1).min(n.saturating_sub(1)),
            Key::Escape => self.open = false,
            Key::Backspace => {
                self.query.pop();
                self.selected = 0;
            }
            Key::Text(t) => {
                self.query.push_str(t);
                self.selected = 0;
            }
            Key::Enter => return self.pick(self.selected),
        }
        None
    }

    pub fn pick(&mut self, index: usize) -> Option<Session> {
        let s = self.visible().get(index).map(|s| (*s).clone());
        if s.is_some() {
            self.open = false;
        }
        s
    }
}

/// "3m", "5h", "2d" since `t`.
pub fn ago(t: std::time::SystemTime) -> String {
    let s = t.elapsed().map_or(0, |d| d.as_secs());
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// Paths under the home directory shown as `~/…`.
pub fn tilde(path: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| path.strip_prefix(h).ok().map(|p| p.to_path_buf())) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
