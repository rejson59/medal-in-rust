//! Minimal SIGINT/SIGTERM handling: the handler only flips an atomic flag, so it
//! is async-signal-safe, and the control loop shuts FFmpeg down cleanly.

#[cfg(unix)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};

    pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
    }

    extern "C" fn on_signal(_sig: i32) {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }

    pub fn install() {
        // SIGINT = 2, SIGTERM = 15
        unsafe {
            signal(2, on_signal as *const () as usize);
            signal(15, on_signal as *const () as usize);
        }
    }

    pub fn interrupted() -> bool {
        INTERRUPTED.load(Ordering::Relaxed)
    }
}

#[cfg(not(unix))]
mod imp {
    pub fn install() {}
    pub fn interrupted() -> bool {
        false
    }
}

pub use imp::{install, interrupted};
