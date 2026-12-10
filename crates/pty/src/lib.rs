//! Interactive shells in a pseudo console (ConPTY on Windows).

mod shell;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

pub use shell::{Shell, shells};

/// Output chunks the receiver may have unprocessed before the shell is paused.
const MAX_UNACKED: u32 = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Output(String),
    /// The shell ended. Always the last event.
    Exit(u32),
}

#[derive(Default)]
struct FlowState {
    unacked: u32,
    closed: bool,
}

/// Pauses reading while the receiver is behind, so a command that floods the
/// terminal cannot fill memory.
#[derive(Default)]
struct Flow {
    state: Mutex<FlowState>,
    changed: Condvar,
}

type Master = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;

/// A running shell; dropping it ends the shell.
pub struct Terminal {
    master: Master,
    input: mpsc::Sender<Vec<u8>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    flow: Arc<Flow>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.max(1),
        rows: rows.max(1),
        ..PtySize::default()
    }
}

impl Terminal {
    /// Starts `shell` in `cwd`. `on_event` is called from a background
    /// thread; each output event must be answered with [`Terminal::ack`].
    pub fn spawn(
        shell: &Shell,
        cwd: &Path,
        cols: u16,
        rows: u16,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(io::Error::other)?;
        let mut cmd = CommandBuilder::new(&shell.path);
        cmd.args(shell.args);
        // cmd.exe needs native separators.
        cmd.cwd(cwd.components().collect::<PathBuf>());
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        allow_ctrl_c();
        let mut child = pair.slave.spawn_command(cmd).map_err(io::Error::other)?;
        drop(pair.slave);
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let mut writer = pair.master.take_writer().map_err(io::Error::other)?;
        let master: Master = Arc::new(Mutex::new(Some(pair.master)));
        let flow = Arc::new(Flow::default());

        // A shell that is not reading its input must not block the caller.
        let (input, queued) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            for data in queued {
                if writer
                    .write_all(&data)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });

        // The output only ends once the pseudo console is closed.
        let waiter = thread::spawn({
            let master = master.clone();
            move || {
                let code = child.wait().map_or(1, |status| status.exit_code());
                let console = lock(&master).take();
                drop(console);
                code
            }
        });

        thread::spawn({
            let flow = flow.clone();
            move || {
                let mut buf = vec![0; 16 * 1024];
                let mut text = Utf8Stream::default();
                while let Ok(n @ 1..) = reader.read(&mut buf) {
                    let chunk = text.push(&buf[..n]);
                    if chunk.is_empty() {
                        continue;
                    }
                    let mut state = flow
                        .changed
                        .wait_while(lock(&flow.state), |s| !s.closed && s.unacked >= MAX_UNACKED)
                        .unwrap_or_else(|e| e.into_inner());
                    // Once closed, keep reading so the console can shut down.
                    if !state.closed {
                        state.unacked += 1;
                        drop(state);
                        on_event(Event::Output(chunk));
                    }
                }
                on_event(Event::Exit(waiter.join().unwrap_or(1)));
            }
        });

        Ok(Self {
            master,
            input,
            killer: Mutex::new(killer),
            flow,
        })
    }

    /// Queues `data` as keyboard input. Ignored once the shell has ended.
    pub fn write(&self, data: String) {
        let _ = self.input.send(data.into_bytes());
    }

    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        match &*lock(&self.master) {
            Some(master) => master.resize(size(cols, rows)).map_err(io::Error::other),
            None => Ok(()),
        }
    }

    /// Reports that `chunks` output events have been processed.
    pub fn ack(&self, chunks: u32) {
        let mut state = lock(&self.flow.state);
        state.unacked = state.unacked.saturating_sub(chunks);
        self.flow.changed.notify_all();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        lock(&self.flow.state).closed = true;
        self.flow.changed.notify_all();
        // Fails if the shell has already ended.
        let _ = lock(&self.killer).kill();
    }
}

/// Child processes inherit whether Ctrl+C is ignored, and some launchers start
/// the app with it ignored.
fn allow_ctrl_c() {
    #[cfg(windows)]
    // SAFETY: with no handler routine this only clears a flag of this process.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
    }
}

/// Decodes UTF-8 that may be split between reads.
#[derive(Default)]
struct Utf8Stream {
    partial: Vec<u8>,
}

impl Utf8Stream {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.partial.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest = self.partial.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    out.push_str(text);
                    rest = &[];
                    break;
                }
                Err(e) => {
                    let (valid, after) = rest.split_at(e.valid_up_to());
                    out.push_str(&String::from_utf8_lossy(valid));
                    rest = after;
                    match e.error_len() {
                        Some(len) => {
                            out.push(char::REPLACEMENT_CHARACTER);
                            rest = &rest[len..];
                        }
                        None => break,
                    }
                }
            }
        }
        self.partial = rest.to_vec();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Utf8Stream;

    #[test]
    fn decodes_characters_split_between_reads() {
        let mut s = Utf8Stream::default();
        let bytes = "a€b".as_bytes();
        assert_eq!(s.push(&bytes[..2]), "a");
        assert_eq!(s.push(&bytes[2..3]), "");
        assert_eq!(s.push(&bytes[3..]), "€b");
        assert_eq!(s.push(b"x\xffy"), "x\u{fffd}y");
    }
}
