//! Stopping well. On SIGTERM (`docker stop`, a Kubernetes rollout) or SIGINT (Ctrl+C), what was typed in
//! pads and not yet written is written, then the server ends with 0. The signal handler itself only writes
//! one byte to a pipe; a thread that waits on the pipe does the rest. Kubernetes waits 30 seconds by default
//! before it ends a program for good: writing gets `MOST`, then the server ends anyway.

use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

/// How long writing may take before the server ends without it.
const MOST: Duration = Duration::from_secs(20);

/// The two ends of the pipe (-1: no signals are caught, as in tests and the picture program).
static READ_END: AtomicI32 = AtomicI32::new(-1);
static WRITE_END: AtomicI32 = AtomicI32::new(-1);

extern "C" fn heard(_signal: libc::c_int) {
    // (Only what may be done in a signal handler: one write of one byte.)
    let fd = WRITE_END.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte = 1u8;
        unsafe {
            libc::write(fd, (&byte as *const u8).cast(), 1);
        }
    }
}

/// From now on SIGTERM and SIGINT are caught (said once, by `main`, before the server starts).
pub fn catch() -> Result<(), String> {
    let mut fds = [-1 as libc::c_int; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(format!("no pipe for stopping well: {}", std::io::Error::last_os_error()));
    }
    for fd in fds {
        // (Not handed to the helper programs Fileflop starts.)
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    // (The write end never blocks: a signal while the pipe is full has nothing more to say.)
    unsafe {
        libc::fcntl(fds[1], libc::F_SETFL, libc::fcntl(fds[1], libc::F_GETFL) | libc::O_NONBLOCK);
    }
    READ_END.store(fds[0], Ordering::Relaxed);
    WRITE_END.store(fds[1], Ordering::Relaxed);
    for signal in [libc::SIGTERM, libc::SIGINT] {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = heard as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(format!("signal {signal} can't be caught: {}", std::io::Error::last_os_error()));
            }
        }
    }
    Ok(())
}

/// Starts the thread that waits for a stop: it writes the pads that are open, then ends the program.
/// Nothing is done when signals aren't caught (`catch` wasn't said).
pub fn watch(app: std::sync::Arc<crate::http::App>) {
    let fd = READ_END.load(Ordering::Relaxed);
    if fd < 0 {
        return;
    }
    std::thread::spawn(move || {
        let mut byte = [0u8; 1];
        loop {
            let n = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), 1) };
            if n == 1 {
                break;
            }
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        eprintln!("fileflop: stopping; writing what was typed in pads first");
        std::thread::spawn(|| {
            std::thread::sleep(MOST);
            eprintln!("fileflop: writing the pads took longer than {} seconds; stopping without it", MOST.as_secs());
            std::process::exit(1);
        });
        crate::authors::write_all();
        // (Held until the end: no edit is taken after what is written.)
        app.pads.write_all_then(|written, failed| {
            if failed > 0 {
                eprintln!("fileflop: {failed} pad(s) couldn't be written; stopping");
                std::process::exit(1);
            }
            eprintln!("fileflop: stopped; {written} pad(s) written");
            std::process::exit(0);
        });
    });
}
