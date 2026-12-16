//! Support for AI coding agents (Claude Code, Codex) running inside the terminal:
//! desktop-notification escape sequences, discovering their saved sessions so they can be
//! resumed, and telling whether a pane's foreground process is an agent.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Extract desktop notifications from raw PTY output: OSC 9 (iTerm2 style, which Claude
/// Code's `iterm2` notification channel uses) and OSC 777;notify (rxvt/Ghostty style).
pub fn notifications(buf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(pos) = find(&buf[i..], b"\x1b]") {
        let start = i + pos + 2;
        // The payload ends at BEL or ST (ESC \).
        let end = buf[start..].iter().position(|&b| b == 0x07 || b == 0x1b).map(|e| start + e).unwrap_or(buf.len());
        let body = String::from_utf8_lossy(&buf[start..end]);
        if let Some(msg) = body.strip_prefix("9;") {
            // "9;4;…" is ConEmu's progress bar and "9;9;…" the shell's folder (see
            // `reported_cwd`), not notifications.
            if !msg.starts_with("4;") && !msg.starts_with("9;") && !msg.is_empty() {
                out.push(msg.to_string());
            }
        } else if let Some(rest) = body.strip_prefix("777;notify;") {
            let (title, text) = rest.split_once(';').unwrap_or((rest, ""));
            out.push(if text.is_empty() { title.to_string() } else { format!("{title}: {text}") });
        }
        i = end.max(start);
    }
    out
}

/// The last folder a shell reported with OSC 9;9 ("ESC ] 9;9;"C:\path" BEL", the ConEmu /
/// Windows Terminal sequence; PowerShell's `cd` doesn't change the process's own folder, so
/// this is how Windows learns it).
pub fn reported_cwd(buf: &[u8]) -> Option<PathBuf> {
    let mut found = None;
    let mut i = 0;
    while let Some(pos) = find(&buf[i..], b"\x1b]9;9;") {
        let start = i + pos + 6;
        let Some(len) = buf[start..].iter().position(|&b| b == 0x07 || b == 0x1b) else { break };
        let path = String::from_utf8_lossy(&buf[start..start + len]);
        let path = path.trim_matches('"');
        if !path.is_empty() {
            found = Some(PathBuf::from(path));
        }
        i = start + len;
    }
    found
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    memchr::memmem::find(hay, needle)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Claude,
    Codex,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    pub tool: Tool,
    pub id: String,
    pub cwd: PathBuf,
    pub title: String,
    pub branch: String,
    pub modified: SystemTime,
    path: PathBuf,
}

impl Session {
    /// Command that resumes this session (run through the user's login shell).
    pub fn resume_command(&self) -> String {
        match self.tool {
            Tool::Claude => format!("claude --resume {}", self.id),
            Tool::Codex => format!("codex resume {}", self.id),
        }
    }

    /// Modified within the last two minutes: almost certainly still running somewhere.
    pub fn is_live(&self) -> bool {
        self.modified.elapsed().is_ok_and(|d| d.as_secs() < 120)
    }

    pub fn matches(&self, query: &str) -> bool {
        let q = query.to_lowercase();
        q.split_whitespace().all(|w| {
            self.title.to_lowercase().contains(w)
                || self.cwd.to_string_lossy().to_lowercase().contains(w)
                || self.branch.to_lowercase().contains(w)
                || self.tool.name().contains(w)
        })
    }
}

/// Saved Claude Code and Codex sessions, newest first (capped, since listing is done on open).
pub fn list_sessions(limit: usize, cached: &[Session]) -> Vec<Session> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let mut files: Vec<(SystemTime, PathBuf, Tool)> = Vec::new();
    // Claude Code: ~/.claude/projects/<encoded cwd>/<session id>.jsonl
    for dir in claude_dirs().iter().flat_map(|c| read_dirs(&c.join("projects"))) {
        collect_jsonl(&dir, Tool::Claude, &mut files);
    }
    // Codex: ~/.codex/sessions/YYYY/MM/DD/rollout-…-<id>.jsonl
    for y in read_dirs(&home.join(".codex/sessions")) {
        for m in read_dirs(&y) {
            for d in read_dirs(&m) {
                collect_jsonl(&d, Tool::Codex, &mut files);
            }
        }
    }
    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    let previous: std::collections::HashMap<_, _> = cached.iter().map(|s| (&s.path, s)).collect();
    files.into_iter().take(limit).filter_map(|(modified, path, tool)| {
        previous.get(&path).filter(|s| s.modified == modified).map(|s| (*s).clone())
            .or_else(|| read_session(&path, tool, modified))
    }).collect()
}

fn read_dirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
}

fn collect_jsonl(dir: &Path, tool: Tool, out: &mut Vec<(SystemTime, PathBuf, Tool)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "jsonl") {
            if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                out.push((t, p, tool));
            }
        }
    }
}

/// Read just the head of a session file: enough for its folder, branch and first prompt.
fn read_session(path: &Path, tool: Tool, modified: SystemTime) -> Option<Session> {
    use std::io::{BufRead, BufReader};
    let file = std::fs::File::open(path).ok()?;
    let mut s = Session {
        path: path.to_owned(),
        tool,
        id: String::new(),
        cwd: PathBuf::new(),
        title: String::new(),
        branch: String::new(),
        modified,
    };
    if tool == Tool::Claude {
        s.id = path.file_stem()?.to_string_lossy().into_owned();
    }
    for line in BufReader::new(file).lines().take(200).map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        match tool {
            Tool::Claude => {
                if s.cwd.as_os_str().is_empty() {
                    if let Some(c) = v["cwd"].as_str() {
                        s.cwd = c.into();
                        s.branch = v["gitBranch"].as_str().unwrap_or_default().to_string();
                    }
                }
                if v["type"] == "user" && v["isMeta"] != true {
                    if let Some(t) = user_text(&v["message"]["content"]) {
                        s.title = t;
                        break;
                    }
                }
            }
            Tool::Codex => {
                if v["type"] == "session_meta" {
                    s.id = v["payload"]["id"].as_str().unwrap_or_default().to_string();
                    s.cwd = v["payload"]["cwd"].as_str().unwrap_or_default().into();
                    s.branch = v["payload"]["git"]["branch"].as_str().unwrap_or_default().to_string();
                } else if v["type"] == "response_item" && v["payload"]["role"] == "user" {
                    if let Some(t) = user_text(&v["payload"]["content"]) {
                        s.title = t;
                        break;
                    }
                }
            }
        }
    }
    if s.id.is_empty() || s.cwd.as_os_str().is_empty() {
        return None;
    }
    if s.title.is_empty() {
        s.title = "(no prompt yet)".into();
    }
    Some(s)
}

/// The first line of a user message, skipping tool/command wrappers like `<command-name>`.
fn user_text(content: &serde_json::Value) -> Option<String> {
    let text = match content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(" "),
        _ => return None,
    };
    let text = text.trim();
    if text.is_empty() || text.starts_with('<') {
        return None;
    }
    Some(text.lines().next().unwrap_or(text).chars().take(120).collect())
}

/// Prefer the rollout held open by this specific process. A folder or
/// modification time cannot disambiguate two Codex panes in the same project.
pub fn codex_session_id(pid: i32) -> Option<String> {
    let mut found = None;
    for path in open_files(pid) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(stem) = name.strip_prefix("rollout-").and_then(|s| s.strip_suffix(".jsonl")) else { continue };
        let Some(id) = stem.get(stem.len().saturating_sub(36)..) else { continue };
        if id.len() != 36 || !id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        }) { continue; }
        if found.as_deref().is_some_and(|other| other != id) { return None; }
        found = Some(id.to_owned());
    }
    found
}

#[cfg(target_os = "linux")]
fn open_files(pid: i32) -> Vec<PathBuf> {
    std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten()
        .filter_map(|e| std::fs::read_link(e.path()).ok()).collect()
}

#[cfg(target_os = "macos")]
fn open_files(pid: i32) -> Vec<PathBuf> {
    use std::mem::{size_of, size_of_val};
    // sys/proc_info.h: vnode_fdinfowithpath = proc_fileinfo followed by vnode_info_path.
    #[repr(C)]
    struct VnodePath {
        flags: u32, status: u32, offset: i64, kind: i32, guard: u32,
        vnode: libc::vnode_info_path,
    }
    const PROC_PIDFDVNODEPATHINFO: i32 = 2;
    let mut fds = [libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; 512];
    let capacity = size_of_val(&fds) as i32;
    // SAFETY: the initialized fd array is writable for exactly capacity bytes.
    let bytes = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), capacity) };
    if bytes <= 0 || bytes >= capacity { return Vec::new(); }
    fds[..bytes as usize / size_of::<libc::proc_fdinfo>()].iter().filter_map(|fd| {
        if fd.proc_fdtype != libc::PROX_FDTYPE_VNODE as u32 { return None; }
        let size = size_of::<VnodePath>() as i32;
        // SAFETY: this C structure contains only integers and arrays, zero is valid.
        let mut info: VnodePath = unsafe { std::mem::zeroed() };
        // SAFETY: only use complete records, and bound the path to the kernel buffer.
        let n = unsafe { libc::proc_pidfdinfo(pid, fd.proc_fd, PROC_PIDFDVNODEPATHINFO, (&mut info as *mut VnodePath).cast(), size) };
        if n != size { return None; }
        let bytes = info.vnode.vip_path.as_flattened();
        // SAFETY: c_char and u8 have identical size and alignment.
        let bytes = unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<u8>(), bytes.len()) };
        let name = std::ffi::CStr::from_bytes_until_nul(bytes).ok()?;
        Some(PathBuf::from(name.to_str().ok()?))
    }).collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn open_files(_: i32) -> Vec<PathBuf> { Vec::new() }

/// The pid to treat as a PTY's foreground job, given its process group leader. A pane started
/// with a command (a restored `zsh -lc "claude --resume …; exec $SHELL -l"`) runs it without
/// job control, inside the shell's own group, so the leader is the shell: look through it to
/// the child sharing its group.
#[cfg(unix)]
pub fn foreground_job(leader: i32) -> i32 {
    let is_shell = process_name(leader).is_some_and(|n| matches!(n.trim_start_matches('-'), "zsh" | "bash" | "sh" | "fish" | "dash" | "ksh"));
    if !is_shell {
        return leader;
    }
    // SAFETY: getpgid only reads the process table.
    child_pids(leader).into_iter().filter(|&c| unsafe { libc::getpgid(c) } == leader).max().unwrap_or(leader)
}

#[cfg(unix)]
pub fn foreground(leader: i32) -> Option<(i32, String)> {
    let pid = foreground_job(leader);
    let name = process_name(pid)?;
    // npm's Codex launcher runs the native client as a child of Node.
    if name == "node" {
        for child in child_pids(pid) {
            if let Some(client) = process_name(child).filter(|n| n.starts_with("codex")) {
                return Some((child, client));
            }
        }
    }
    Some((pid, name))
}

#[cfg(target_os = "macos")]
fn child_pids(pid: i32) -> Vec<i32> {
    let mut buf = [0i32; 64];
    // SAFETY: proc_listchildpids writes at most buf's size in bytes and returns the pid count.
    let n = unsafe { libc::proc_listchildpids(pid, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as i32) };
    buf[..n.clamp(0, buf.len() as i32) as usize].to_vec()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn child_pids(pid: i32) -> Vec<i32> {
    std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default().split_whitespace().filter_map(|p| p.parse().ok()).collect()
}

/// Name of the foreground process of a PTY (e.g. "claude", "codex", "zsh").
#[cfg(target_os = "macos")]
pub fn process_name(pid: i32) -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: proc_name writes at most buf.len() bytes and returns the length written.
    let n = unsafe { libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let name = (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())?;
    // Claude Code's native installer runs ~/.local/share/claude/versions/<version>, so the
    // process is named like "2.1.295": recognize it by its path.
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: proc_pidpath writes at most path.len() bytes and returns the length written.
        let n = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        if n > 0 && String::from_utf8_lossy(&path[..n as usize]).contains("/claude/versions/") {
            return Some("claude".into());
        }
    }
    Some(name)
}

#[cfg(target_os = "linux")]
pub fn process_name(pid: i32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn process_name(_pid: i32) -> Option<String> {
    None
}

#[cfg(windows)]
struct WinProcess {
    pid: u32,
    parent: u32,
    /// Lowercase, without ".exe" ("claude", "pwsh").
    name: String,
}

/// Every running process, from a Toolhelp snapshot.
#[cfg(windows)]
fn windows_processes() -> Vec<WinProcess> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let mut out = Vec::new();
    // SAFETY: plain Win32 calls; the entry's dwSize is set before use and the handle is closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = crate::shell::program_stem(&String::from_utf16_lossy(&e.szExeFile[..len]));
            out.push(WinProcess { pid: e.th32ProcessID, parent: e.th32ParentProcessID, name });
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// The process list, shared by every caller. A snapshot takes ~30 ms with a few hundred
/// processes, and the UI thread asks per pane several times a second, so it reads the last
/// snapshot and a background thread takes a new one when that is over 500 ms old.
#[cfg(windows)]
fn processes() -> std::sync::Arc<Vec<WinProcess>> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    static CACHE: parking_lot::Mutex<Option<(Instant, Arc<Vec<WinProcess>>)>> = parking_lot::Mutex::new(None);
    static REFRESHING: AtomicBool = AtomicBool::new(false);
    let cached = CACHE.lock().clone();
    let Some((at, procs)) = cached else {
        let procs = Arc::new(windows_processes());
        *CACHE.lock() = Some((Instant::now(), procs.clone()));
        return procs;
    };
    if at.elapsed() > Duration::from_millis(500) && !REFRESHING.swap(true, Ordering::AcqRel) {
        let spawned = std::thread::Builder::new().name("processes".into()).spawn(|| {
            let procs = Arc::new(windows_processes());
            *CACHE.lock() = Some((Instant::now(), procs));
            REFRESHING.store(false, Ordering::Release);
        });
        if spawned.is_err() {
            REFRESHING.store(false, Ordering::Release);
        }
    }
    procs
}

/// Windows has no foreground process group, so the pane's "foreground process" is found in
/// the shell's process tree: the outermost agent if one runs, else the most deeply nested
/// child (what you just started), else the shell itself.
#[cfg(windows)]
pub fn foreground(shell_pid: u32) -> Option<(u32, String)> {
    let procs = processes();
    let children = |pid: u32| procs.iter().filter(move |p| p.parent == pid && p.pid != pid && !matches!(p.name.as_str(), "conhost" | "openconsole"));
    let mut level: Vec<&WinProcess> = children(shell_pid).collect();
    let mut deepest = None;
    while !level.is_empty() {
        // Herdr counts too: its own children (an ssh bridge for remote workspaces) aren't what runs here.
        if let Some(agent) = level.iter().find(|p| is_agent(&p.name) || p.name.contains("herdr")) {
            return Some((agent.pid, agent.name.clone()));
        }
        deepest = level.last().map(|p| (p.pid, p.name.clone()));
        level = level.iter().flat_map(|p| children(p.pid)).collect();
    }
    deepest.or_else(|| procs.iter().find(|p| p.pid == shell_pid).map(|p| (p.pid, p.name.clone())))
}

/// Claude Code's config folders: `~/.claude`, plus any set aside with `CLAUDE_CONFIG_DIR`
/// (e.g. `~/.claude-personal`). That variable lives in the shell running Claude, not in
/// stecak, so every `~/.claude*` folder with Claude's layout counts.
pub fn claude_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).into_iter().collect();
    if let Some(home) = dirs::home_dir() {
        let mut found: Vec<PathBuf> = std::fs::read_dir(&home)
            .map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".claude")).map(|e| e.path()).collect())
            .unwrap_or_default();
        found.retain(|d| d.join("projects").is_dir() || d.join("sessions").is_dir());
        found.sort();
        for d in found {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

/// `<config>/sessions/<pid>.json` of a running Claude Code, from whichever config folder it
/// uses. A pid can be left over in another folder from a process long gone: newest wins.
fn session_file(pid: i32) -> Option<serde_json::Value> {
    let path = claude_dirs()
        .into_iter()
        .map(|d| d.join("sessions").join(format!("{pid}.json")))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .max()?
        .1;
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The session a running Claude Code process is in: Claude Code keeps
/// `~/.claude/sessions/<pid>.json` with its current `sessionId` (updated on /clear, /resume).
pub fn claude_session_id(pid: i32) -> Option<String> {
    claude_session(pid).map(|s| s.0)
}

/// Whether a running Claude Code process is busy (working on a turn), from the `status` it
/// keeps in `~/.claude/sessions/<pid>.json`. None if it doesn't say.
pub fn claude_busy(pid: i32) -> Option<bool> {
    let v = session_file(pid)?;
    v["status"].as_str().map(|s| s == "busy")
}

/// The running Claude Code process's session id and folder.
pub fn claude_session(pid: i32) -> Option<(String, PathBuf)> {
    let v = session_file(pid)?;
    let id = v["sessionId"].as_str()?;
    // It becomes a shell argument: accept only what session ids look like.
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    ok.then(|| (id.to_string(), v["cwd"].as_str().unwrap_or_default().into()))
}

pub fn is_agent(process: &str) -> bool {
    let p = process.to_lowercase();
    p.contains("claude") || p.contains("codex")
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn looks_through_a_shell_running_a_command() {
        use std::os::unix::process::CommandExt;
        let mut sh = std::process::Command::new("/bin/sh").args(["-c", "sleep 5; :"]).process_group(0).spawn().unwrap();
        let leader = sh.id() as i32;
        let mut job = leader;
        for _ in 0..50 {
            job = foreground_job(leader);
            if job != leader { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        sh.kill().ok();
        assert_eq!(process_name(job).as_deref(), Some("sleep"));
    }

    use super::*;

    #[test]
    fn parses_osc_notifications() {
        let out = notifications(b"hi\x1b]9;Claude needs your permission\x07x\x1b]9;4;1;50\x07\x1b]777;notify;Codex;Done\x1b\\");
        assert_eq!(out, vec!["Claude needs your permission".to_string(), "Codex: Done".to_string()]);
        assert!(notifications(b"plain output").is_empty());
        assert!(notifications(b"\x1b]9;9;\"C:\\x\"\x07").is_empty());
    }

    #[test]
    fn reads_reported_cwd() {
        let out = b"PS> \x1b]9;9;\"C:\\Users\\a\"\x07ls\r\n\x1b]9;9;\"F:\\My Projects\"\x1b\\PS> ";
        assert_eq!(reported_cwd(out), Some(PathBuf::from("F:\\My Projects")));
        assert_eq!(reported_cwd(b"\x1b]9;9;/home/a\x07"), Some(PathBuf::from("/home/a")));
        assert_eq!(reported_cwd(b"no osc here"), None);
        // Unterminated (split across reads): ignored.
        assert_eq!(reported_cwd(b"\x1b]9;9;\"C:\\half"), None);
    }

    #[test]
    fn reads_claude_session_head() {
        let dir = std::env::temp_dir().join(format!("stecak-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("abc-123.jsonl");
        std::fs::write(
            &f,
            concat!(
                "{\"type\":\"mode\",\"sessionId\":\"abc-123\"}\n",
                "{\"type\":\"user\",\"cwd\":\"/tmp/proj\",\"gitBranch\":\"main\",\"message\":{\"content\":\"<command-name>/clear</command-name>\"}}\n",
                "{\"type\":\"user\",\"cwd\":\"/tmp/proj\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Fix the login bug\\nmore\"}]}}\n"
            ),
        )
        .unwrap();
        let s = read_session(&f, Tool::Claude, SystemTime::now()).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!((s.id.as_str(), s.title.as_str(), s.branch.as_str()), ("abc-123", "Fix the login bug", "main"));
        assert_eq!(s.cwd, PathBuf::from("/tmp/proj"));
        assert_eq!(s.resume_command(), "claude --resume abc-123");
        assert!(s.matches("login proj") && !s.matches("codex"));
    }
}
