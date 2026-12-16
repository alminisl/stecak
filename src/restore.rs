//! Restore tabs on relaunch: the tab/split layout and each pane's folder are saved when the
//! window closes and reopened at the next launch. Panes running Claude Code or Codex come
//! back in the exact conversation when known, or the latest one in that folder,
//! and drop to a shell when you quit the agent.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::Dir;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Saved {
    pub active: usize,
    pub tabs: Vec<SavedTab>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct SavedTab {
    pub root: SavedNode,
    /// Index of the focused pane among the tab's leaves, left to right.
    pub focus: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_agent: Option<SavedNode>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SavedNode {
    Pane {
        cwd: Option<PathBuf>,
        /// Run instead of the shell, e.g. "claude --continue".
        command: Option<String>,
        /// The pane's profile, when it wasn't the default shell (a WSL tab stays WSL).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell: Option<crate::config::ShellConfig>,
    },
    Split {
        /// true = side by side.
        horizontal: bool,
        ratio: f32,
        a: Box<SavedNode>,
        b: Box<SavedNode>,
    },
}

impl SavedNode {
    pub fn dir(horizontal: bool) -> Dir {
        if horizontal { Dir::Horizontal } else { Dir::Vertical }
    }
}

/// The command that brings a pane's agent back: its exact session when known,
/// else the latest conversation in the folder; then a shell once you quit the agent.
pub fn resume_command(process: &str, session: Option<&str>) -> Option<String> {
    let session = session.filter(|id| valid_id(id));
    let p = process.to_lowercase();
    let agent = if p.contains("claude") {
        match session {
            Some(id) => format!("claude --resume {id}"),
            None => "claude --continue".into(),
        }
    } else if p.contains("codex") {
        match session {
            Some(id) => format!("codex resume {id}"),
            None => "codex resume --last".into(),
        }
    } else {
        return None;
    };
    Some(crate::shell::then_shell(&agent))
}

pub fn valid_id(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphanumeric()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// Kept next to the config file (`~/.config/stecak/session.json`).
fn path(config_dir: &Path) -> PathBuf {
    config_dir.join("session.json")
}

pub fn load(config_dir: &Path) -> Option<Saved> {
    let primary = path(config_dir);
    [primary.clone(), primary.with_extension("json.bak")].into_iter().find_map(|file| {
        let text = std::fs::read(file).ok()?;
        serde_json::from_slice(&text).map_err(|e| log::warn!("ignoring saved session: {e}")).ok()
    })
}

pub fn save(saved: &Saved, config_dir: &Path) {
    if let Err(e) = persist(saved, config_dir) {
        log::warn!("could not save session: {e}");
    }
}

fn persist(saved: &Saved, config_dir: &Path) -> std::io::Result<()> {
    use std::fs;
    use crate::config::atomic_write;

    let path = path(config_dir);
    let backup = path.with_extension("json.bak");
    if saved.tabs.is_empty() {
        for file in [backup, path] {
            match fs::remove_file(file) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        return Ok(());
    }
    fs::create_dir_all(config_dir)?;
    let next = serde_json::to_vec(saved)?;
    if let Ok(previous) = fs::read(&path) {
        if previous == next { return Ok(()); }
        if serde_json::from_slice::<Saved>(&previous).is_ok() {
            atomic_write(&backup, &previous)?;
        }
    }
    atomic_write(&path, &next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_resumes_agents() {
        let s = Saved {
            active: 0,
            tabs: vec![SavedTab {
                root: SavedNode::Split {
                    horizontal: true,
                    ratio: 0.4,
                    a: Box::new(SavedNode::Pane { cwd: Some("/tmp".into()), command: None, shell: None }),
                    b: Box::new(SavedNode::Pane { cwd: None, command: resume_command("claude", Some("abc-1")), shell: Some(crate::config::ShellConfig { program: "wsl.exe".into(), args: vec!["-d".into(), "Ubuntu".into()] }) }),
                },
                focus: 1,
                name: Some("build".into()),
                color: Some(2),
                hidden_agent: None,
            }],
        };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Saved>(&text).unwrap(), s);
        assert_eq!(resume_command("zsh", None), None);
        assert_eq!(resume_command("claude", Some("abc-1")), Some(crate::shell::then_shell("claude --resume abc-1")));
        assert_eq!(resume_command("codex", None), Some(crate::shell::then_shell("codex resume --last")));
    }
}
