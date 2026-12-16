//! A pane = one shell process (PTY) + one terminal state machine (alacritty_terminal).
//! Tabs hold one or more panes arranged by a split layout.
//!
//! Threading model (same idea as Alacritty): a dedicated reader thread per pane reads PTY
//! output and feeds it straight into the VT parser under a lock, then pokes the UI thread
//! to redraw. The UI thread never blocks on I/O, and redraws are coalesced by winit.

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Config as TermConfig, Term};
use alacritty_terminal::vte::ansi::Processor;
use parking_lot::Mutex;
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use winit::event_loop::EventLoopProxy;

use crate::config::Config;

pub type PaneId = u64;

#[derive(Debug)]
pub enum UserEvent {
    Sessions(Vec<crate::agents::Session>),
    /// New PTY output was parsed; redraw.
    Wakeup,
    /// A screen reader connected, asked for something, or went away.
    Access(accesskit_winit::Event),
    /// A pane's shell exited.
    Exited(PaneId),
    /// Config file changed on disk.
    ConfigChanged,
    /// A background image finished decoding (RGBA8, width, height).
    BackgroundImage(Option<(Vec<u8>, u32, u32)>),
    /// A pane rang the bell or sent a desktop notification (agents waiting for input).
    Notify(PaneId, Option<String>),
    /// A newer release exists.
    UpdateAvailable(crate::update::Release),
    /// A menu bar or popup item was chosen (its id).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Menu(String),
    /// A manual update check found nothing newer (None), or failed (Some(reason)).
    UpdateNone(Option<String>),
    /// An in-place install finished: the app bundle to relaunch, or why it failed.
    UpdateInstalled(Result<std::path::PathBuf, String>),
    /// One step of a scripted UI session (STECAK_DEMO), used for automated visual tests.
    Demo(String),
    /// "Ask AI" finished: (pane, request generation, command or error).
    AiReply(PaneId, u64, Result<String, String>),
    /// An agent started in a new split has settled: deliver the text waiting for it.
    AgentReady(PaneId),
    /// `/context` finished for a folder (None if it failed).
    ContextBreakdown(std::path::PathBuf, Option<crate::context::Breakdown>),
    /// CI status for a folder's repo (None: not a GitHub/GitLab repo, or the request failed).
    Ci(std::path::PathBuf, Option<crate::ci::Status>),
    /// Herdr's agents (None: Herdr didn't answer).
    Herdr(Option<Vec<crate::herdr::Agent>>),
    /// How many observations claude-mem holds (None: its worker isn't running).
    Mem(Option<crate::mem::Stats>),
}

pub struct GridSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Keep terminal replies and keyboard input ordered. A full queue must never
/// block the reader while it holds the grid lock, even if the child stops reading.
struct Input {
    bytes: Vec<u8>,
    submit: bool,
}

// Only the reader owns the input channel. Pane and Listener can enqueue
// input, but keeping either alive past EOF must not keep the writer alive.
type Writer = std::sync::Weak<std::sync::mpsc::SyncSender<Input>>;

fn queue(writer: &Writer, bytes: Vec<u8>, submit: bool) -> bool {
    let Some(writer) = writer.upgrade() else { return false };
    if let Err(e) = writer.try_send(Input { bytes, submit }) {
        log::warn!("could not queue PTY input: {e}");
        return false;
    }
    true
}

/// Receives events emitted by the terminal state machine (title changes, replies to queries…).
impl From<accesskit_winit::Event> for UserEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        UserEvent::Access(e)
    }
}

#[derive(Clone)]
pub struct Listener {
    writer: Writer,
    title: Arc<Mutex<String>>,
    size: Arc<Mutex<WindowSize>>,
    bell: Arc<AtomicBool>,
}

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        match event {
            // Replies to device status / cursor position queries etc. Shells and TUIs need these.
            // Primary device attributes: add 4 (sixel graphics), which apps like chafa,
            // yazi and img2sixel check before sending images.
            TermEvent::PtyWrite(s) if s == "\x1b[?6c" => {
                queue(&self.writer, b"\x1b[?62;4;22c".to_vec(), false);
            }
            TermEvent::PtyWrite(s) => {
                queue(&self.writer, s.into_bytes(), false);
            }
            TermEvent::TextAreaSizeRequest(f) => {
                let s = f(*self.size.lock());
                queue(&self.writer, s.into_bytes(), false);
            }
            TermEvent::Title(t) => *self.title.lock() = t,
            TermEvent::Bell => self.bell.store(true, Ordering::Release),
            TermEvent::ResetTitle => self.title.lock().clear(),
            // OSC 52: programs (e.g. vim/tmux over ssh) copying to the system clipboard.
            TermEvent::ClipboardStore(_, text) => {
                if let Ok(mut c) = arboard::Clipboard::new() {
                    let _ = c.set_text(text);
                }
            }
            TermEvent::ClipboardLoad(_, format) => {
                if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                    queue(&self.writer, format(&text).into_bytes(), false);
                }
            }
            _ => {}
        }
    }
}

/// Notify the UI on both EOF and a reader panic. Unwinding drops the
/// reader's locks and parser before the UI removes the affected pane.
struct ReaderExit(PaneId, EventLoopProxy<UserEvent>);

impl Drop for ReaderExit {
    fn drop(&mut self) {
        let _ = self.1.send_event(UserEvent::Exited(self.0));
    }
}

/// Only the shell-integration observers need framing. The VT parser gets the
/// original bytes immediately. Retain at most one incomplete OSC between reads.
#[derive(Default)]
struct OscStream {
    pending: Vec<u8>,
}

impl OscStream {
    fn feed(&mut self, input: &[u8], mut emit: impl FnMut(&[u8], bool)) {
        let mut joined;
        let mut bytes = if self.pending.is_empty() {
            input
        } else {
            joined = std::mem::take(&mut self.pending);
            joined.extend_from_slice(input);
            &joined
        };
        while let Some(i) = memchr::memmem::find(bytes, b"\x1b]") {
            if i > 0 { emit(&bytes[..i], false); }
            bytes = &bytes[i..];
            let Some(pos) = memchr::memchr2(7, 27, &bytes[2..]) else { break };
            let end = pos + 2;
            if bytes[end] == 27 && end + 1 == bytes.len() { break; }
            let len = if bytes[end] == 7 {
                end + 1
            } else if bytes[end + 1] == b'\\' {
                end + 2
            } else {
                // A new escape cancels a malformed sequence.
                emit(&bytes[..end], false);
                bytes = &bytes[end..];
                continue;
            };
            emit(&bytes[..len], true);
            bytes = &bytes[len..];
        }
        let keep = if bytes.starts_with(b"\x1b]") && bytes.len() <= 65536 {
            bytes.len()
        } else {
            usize::from(bytes.last() == Some(&27))
        };
        let (text, pending) = bytes.split_at(bytes.len() - keep);
        if !text.is_empty() { emit(text, false); }
        self.pending.extend_from_slice(pending);
    }
}

pub struct Pane {
    pub term: Arc<Mutex<Term<Listener>>>,
    /// Set by the reader thread when output arrived since this pane was last drawn.
    pub fresh: Arc<AtomicBool>,
    /// Milliseconds since the Unix epoch when output last arrived (agent "working" detection).
    pub last_output: Arc<AtomicU64>,
    pub title: Arc<Mutex<String>>,
    /// The last command that finished, when the shell reports commands (shell integration).
    pub last_command: Arc<Mutex<Option<crate::ai::CommandRecord>>>,
    /// The folder the shell last reported (OSC 9;9; PowerShell integration).
    reported_cwd: Arc<Mutex<Option<PathBuf>>>,
    writer: Writer,
    master: Box<dyn MasterPty + Send>,
    window_size: Arc<Mutex<WindowSize>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    /// Last size sent to the PTY, to avoid redundant resizes (which make shells redraw).
    last_size: (usize, usize),
    /// The shell (profile) this pane was started with; splits and session restore reuse it.
    pub shell: crate::config::ShellConfig,
    /// Exact Codex resume requested by the session browser or saved layout.
    codex_resume: Option<String>,
    codex_pid: std::cell::Cell<Option<i32>>,
    /// Sixel images shown in this pane (decoded by the reader thread).
    pub images: Arc<Mutex<crate::sixel::Store>>,
}

impl Pane {
    pub fn spawn(
        id: PaneId,
        config: &Config,
        size: GridSize,
        cell: (u16, u16),
        cwd: Option<&Path>,
        command: Option<&str>,
        proxy: EventLoopProxy<UserEvent>,
        wakeup_pending: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let (cell_w, cell_h) = cell;
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: size.rows as u16,
                cols: size.cols as u16,
                pixel_width: size.cols as u16 * cell_w,
                pixel_height: size.rows as u16 * cell_h,
            })
            .map_err(|e| e.to_string())?;

        let (shell, shell_args) = crate::shell::interactive(config);
        let integration_shell = if command.is_some() || !config.shell_integration { "" } else { shell.as_str() };
        let mut cmd = if let Some(command) = command {
            // Through the shell, with the PATH your interactive shell sets up (npm,
            // ~/.local/bin…), which a login shell alone may not have.
            let (program, args) = crate::shell::pane_command(command, config);
            let mut c = CommandBuilder::new(program);
            c.args(&args);
            if let Some(path) = crate::ai::user_path() {
                c.env("PATH", path);
            }
            c
        } else if cfg!(windows) || !config.shell.program.is_empty() {
            let mut c = CommandBuilder::new(&shell);
            c.args(&shell_args);
            c.args(crate::ai::integration_args(integration_shell, &shell_args));
            c
        } else {
            CommandBuilder::new_default_prog()
        };
        // Where a restored agent pane goes when you quit the agent (`shell::then_shell`).
        cmd.env("STECAK_SHELL", &shell);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "stecak");
        cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        for (k, v) in crate::ai::integration_env(integration_shell) {
            cmd.env(k, v);
        }
        match cwd.map(Path::to_path_buf).or_else(dirs::home_dir) {
            Some(dir) if dir.is_dir() => cmd.cwd(dir),
            _ => {}
        }

        let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pair.slave);

        let mut output = pair.master.take_writer().map_err(|e| e.to_string())?;
        let (sender, pending) = std::sync::mpsc::sync_channel::<Input>(1024);
        let sender = Arc::new(sender);
        let writer = Arc::downgrade(&sender);
        let alive = writer.clone();
        let writer_thread = std::thread::Builder::new().name(format!("pty-writer-{id}")).stack_size(128 * 1024).spawn(move || {
            for Input { bytes, submit } in pending {
                if alive.strong_count() == 0 { break; }
                if let Err(e) = output.write_all(&bytes).and_then(|_| output.flush()) {
                    log::warn!("pane {id} write failed: {e}");
                    break;
                }
                // The delay starts after the full paste reached the PTY, even under
                // backpressure. Never send Enter after a failed or partial write.
                if submit {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    if alive.strong_count() == 0 { break; }
                    if output.write_all(b"\r").and_then(|_| output.flush()).is_err() { break; }
                }
            }
        }).map_err(|e| e.to_string())?;
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;

        let title = Arc::new(Mutex::new(String::new()));
        let window_size = Arc::new(Mutex::new(WindowSize {
            num_lines: size.rows as u16,
            num_cols: size.cols as u16,
            cell_width: cell_w,
            cell_height: cell_h,
        }));
        let bell = Arc::new(AtomicBool::new(false));
        let listener = Listener { writer: writer.clone(), title: title.clone(), size: window_size.clone(), bell: bell.clone() };
        let term_config = TermConfig { scrolling_history: config.scrollback, ..Default::default() };
        let last_size = (size.cols, size.rows);
        let term = Arc::new(Mutex::new(Term::new(term_config, &size, listener)));

        let term_reader = term.clone();
        let fresh = Arc::new(AtomicBool::new(true));
        let fresh_reader = fresh.clone();
        let last_output = Arc::new(AtomicU64::new(0));
        let last_output_reader = last_output.clone();
        let last_command = Arc::new(Mutex::new(None));
        let reported_cwd = Arc::new(Mutex::new(None));
        let reported_cwd_reader = reported_cwd.clone();
        let last_command_reader = last_command.clone();
        let images = Arc::new(Mutex::new(crate::sixel::Store::default()));
        let images_reader = images.clone();
        let size_reader = window_size.clone();
        std::thread::Builder::new()
            .name(format!("pty-reader-{id}"))
            .stack_size(256 * 1024)
            .spawn(move || {
                let _exit = ReaderExit(id, proxy.clone());
                let mut reader = reader;
                let mut parser: Processor = Processor::new();
                let mut sixel = crate::sixel::Splitter::default();
                let mut osc = OscStream::default();
                let mut tracker = crate::ai::CommandTracker::default();
                let mut buf = vec![0u8; 1 << 16];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            sixel.feed(&buf[..n], |piece| match piece {
                                crate::sixel::Piece::Text(text) => parser.advance(&mut *term_reader.lock(), text),
                                crate::sixel::Piece::Image(img) => {
                                    let mut term = term_reader.lock();
                                    let size = *size_reader.lock();
                                    let cells = crate::sixel::place(&mut images_reader.lock(), img, &term, (size.cell_width, size.cell_height));
                                    parser.advance(&mut *term, cells.as_bytes());
                                }
                            });
                            fresh_reader.store(true, Ordering::Release);
                            last_output_reader.store(now_ms(), Ordering::Release);
                            osc.feed(&buf[..n], |part, is_osc| {
                                if !is_osc {
                                    tracker.text(part);
                                    return;
                                }
                                if let Some(record) = tracker.feed(part) {
                                    *last_command_reader.lock() = Some(record);
                                }
                                if let Some(dir) = crate::agents::reported_cwd(part) {
                                    *reported_cwd_reader.lock() = Some(dir);
                                }
                                for msg in crate::agents::notifications(part) {
                                    let _ = proxy.send_event(UserEvent::Notify(id, Some(msg)));
                                }
                            });
                            if bell.swap(false, Ordering::AcqRel) {
                                let _ = proxy.send_event(UserEvent::Notify(id, None));
                            }
                            // Coalesce: at most one wakeup in flight until the next frame is
                            // drawn, so a flood of output can't starve redraws and input.
                            if !wakeup_pending.swap(true, Ordering::AcqRel) {
                                let _ = proxy.send_event(UserEvent::Wakeup);
                            }
                        }
                    }
                }
                // On macOS, opening another PTY can race the last master close
                // (ENXIO). Retire both clones before ReaderExit notifies the UI.
                // Only this background thread waits, never the event loop.
                drop(reader);
                drop(sender);
                let _ = writer_thread.join();
            })
            .map_err(|e| e.to_string())?;

        let codex_resume = command.and_then(|cmd| cmd.strip_prefix("codex resume "))
            .and_then(|rest| rest.split(';').next()).filter(|id| crate::restore::valid_id(id)).map(str::to_owned);
        Ok(Self { codex_resume, codex_pid: std::cell::Cell::new(None), term, fresh, last_output, title, last_command, reported_cwd, writer, master: pair.master, window_size, child, last_size, shell: config.shell.clone(), images })
    }

    pub fn write(&self, bytes: &[u8]) {
        self.write_owned(bytes.to_vec(), false);
    }

    pub fn write_owned(&self, bytes: Vec<u8>, submit: bool) -> bool {
        queue(&self.writer, bytes, submit)
    }

    pub fn resize(&mut self, size: GridSize, cell_w: u16, cell_h: u16) {
        if self.last_size == (size.cols, size.rows) {
            return;
        }
        self.last_size = (size.cols, size.rows);
        *self.window_size.lock() = WindowSize {
            num_lines: size.rows as u16,
            num_cols: size.cols as u16,
            cell_width: cell_w,
            cell_height: cell_h,
        };
        let _ = self.master.resize(PtySize {
            rows: size.rows as u16,
            cols: size.cols as u16,
            pixel_width: size.cols as u16 * cell_w,
            pixel_height: size.rows as u16 * cell_h,
        });
        self.term.lock().resize(size);
    }

    pub fn display_title(&self) -> String {
        let t = self.title.lock();
        if t.is_empty() { "shell".to_string() } else { t.clone() }
    }

    /// Show text in the pane as if the program had printed it (the welcome screen).
    pub fn inject(&self, bytes: &[u8]) {
        let mut parser: Processor = Processor::new();
        parser.advance(&mut *self.term.lock(), bytes);
        self.fresh.store(true, Ordering::Release);
    }

    pub fn foreground(&self) -> Option<(i32, String)> {
        #[cfg(unix)]
        let job = crate::agents::foreground(self.master.process_group_leader()?)?;
        #[cfg(windows)]
        let job = crate::agents::foreground(self.child.process_id()?).map(|(pid, name)| (pid as i32, name))?;
        #[cfg(not(any(unix, windows)))]
        let job: (i32, String) = None?;
        if self.codex_resume.is_some() && self.codex_pid.get().is_none() && job.1.to_ascii_lowercase().contains("codex") {
            self.codex_pid.set(Some(job.0));
        }
        Some(job)
    }

    pub fn foreground_process(&self) -> Option<String> {
        self.foreground().map(|(_, name)| name)
    }

    pub fn foreground_pid(&self) -> Option<i32> {
        self.foreground().map(|(pid, _)| pid)
    }

    /// Never reuse a previous launch's ID for a different agent in this pane.
    pub fn codex_session(&self, pid: i32) -> Option<String> {
        crate::agents::codex_session_id(pid).or_else(|| {
            self.codex_resume.clone().filter(|_| self.codex_pid.get() == Some(pid))
        })
    }

    /// The shell's current working directory, so new tabs/splits can open there.
    pub fn cwd(&self) -> Option<PathBuf> {
        if let Some(dir) = self.reported_cwd.lock().clone() {
            return Some(dir);
        }
        process_cwd(self.child.process_id()?)
    }
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: u32) -> Option<PathBuf> {
    use std::ffi::CStr;
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`.
    let n = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDVNODEPATHINFO, 0, (&mut info as *mut libc::proc_vnodepathinfo).cast(), size) };
    if n != size {
        return None;
    }
    // SAFETY: the kernel NUL-terminates vip_path.
    let path = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()) };
    Some(PathBuf::from(path.to_str().ok()?))
}

#[cfg(target_os = "linux")]
fn process_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
