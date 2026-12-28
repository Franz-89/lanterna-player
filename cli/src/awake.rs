//! Keeps the computer from going to sleep while a command works, where the system allows it.

#[cfg(unix)]
use std::process::{Child, Command, Stdio};

/// Holds the computer awake until it is dropped. When the system has nothing for it, or says no,
/// nothing happens and nothing is said.
pub struct Awake {
    /// The program that holds the computer awake for this one.
    #[cfg(unix)]
    helper: Option<Child>,
    /// The thread that holds it, which ends when this is dropped.
    #[cfg(windows)]
    holder: Option<(std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
}

/// `caffeinate` watches this program, so it ends with it however it ends.
#[cfg(target_os = "macos")]
pub fn hold() -> Awake {
    let mut command = Command::new("/usr/bin/caffeinate");
    command.args(["-i", "-w", &std::process::id().to_string()]);
    Awake {
        helper: start(command.stdin(Stdio::null())),
    }
}

/// The `cat` that `systemd-inhibit` holds the lock for reads from this program: it ends when the
/// pipe closes, so also when the program is killed. Without `systemd-inhibit`, as in a Flatpak,
/// nothing is started.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn hold() -> Awake {
    let mut command = Command::new("systemd-inhibit");
    command.args([
        "--what=sleep",
        "--who=Lanterna",
        "--why=A command is working",
        "cat",
    ]);
    // With no terminal on its input, no password is asked for.
    Awake {
        helper: start(command.stdin(Stdio::piped())),
    }
}

/// Starts a helper with nothing to say, in a group of its own so that Ctrl+C in the terminal does
/// not end it before the work has.
#[cfg(unix)]
fn start(command: &mut Command) -> Option<Child> {
    use std::os::unix::process::CommandExt;

    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()
}

/// Windows keeps the request for as long as the thread that made it lives.
#[cfg(windows)]
pub fn hold() -> Awake {
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    let (release, released) = std::sync::mpsc::channel::<()>();
    let thread = std::thread::Builder::new()
        .name("awake".into())
        .spawn(move || {
            // SAFETY: takes flags only and changes the state of the calling thread.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = released.recv();
            // SAFETY: as above.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
    Awake {
        holder: thread.ok().map(|thread| (release, thread)),
    }
}

impl Awake {
    /// The process started to hold the computer awake.
    #[cfg(all(test, unix))]
    fn helper(&self) -> Option<u32> {
        self.helper.as_ref().map(Child::id)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(mut helper) = self.helper.take() {
            drop(helper.stdin.take());
            let _ = helper.kill();
            let _ = helper.wait();
        }
        #[cfg(windows)]
        if let Some((release, thread)) = self.holder.take() {
            drop(release);
            let _ = thread.join();
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
