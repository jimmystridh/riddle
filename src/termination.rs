use std::ffi::OsStr;
use std::io;
use std::process::Command;

#[cfg(target_os = "linux")]
use std::os::fd::RawFd;

#[cfg(target_os = "linux")]
pub struct Termination {
    fd: RawFd,
    requested: bool,
}

#[cfg(target_os = "linux")]
impl Termination {
    pub fn block() -> io::Result<Self> {
        let mut mask: libc::sigset_t = unsafe { std::mem::zeroed() };
        let mut previous: libc::sigset_t = unsafe { std::mem::zeroed() };
        if unsafe { libc::sigemptyset(&mut mask) } != 0
            || unsafe { libc::sigaddset(&mut mask, libc::SIGINT) } != 0
            || unsafe { libc::sigaddset(&mut mask, libc::SIGTERM) } != 0
        {
            return Err(io::Error::last_os_error());
        }
        let result = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &mask, &mut previous) };
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        let fd = unsafe { libc::signalfd(-1, &mask, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK) };
        if fd < 0 {
            let error = io::Error::last_os_error();
            unsafe {
                libc::pthread_sigmask(libc::SIG_SETMASK, &previous, std::ptr::null_mut());
            }
            return Err(error);
        }
        Ok(Self {
            fd,
            requested: false,
        })
    }

    pub fn requested(&mut self) -> bool {
        if self.requested {
            return true;
        }
        let mut info: libc::signalfd_siginfo = unsafe { std::mem::zeroed() };
        let read = unsafe {
            libc::read(
                self.fd,
                (&mut info as *mut libc::signalfd_siginfo).cast(),
                std::mem::size_of::<libc::signalfd_siginfo>(),
            )
        };
        if read == std::mem::size_of::<libc::signalfd_siginfo>() as isize
            || (read < 0 && io::Error::last_os_error().kind() != io::ErrorKind::WouldBlock)
        {
            self.requested = true;
        }
        self.requested
    }
}

/// Construct a child command that receives the termination signals the parent
/// blocks for signalfd. The hook runs after fork and before exec on Linux.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;

        let mut command = Command::new(program);
        unsafe {
            command.pre_exec(|| {
                let mut mask: libc::sigset_t = std::mem::zeroed();
                if libc::sigemptyset(&mut mask) != 0
                    || libc::sigaddset(&mut mask, libc::SIGINT) != 0
                    || libc::sigaddset(&mut mask, libc::SIGTERM) != 0
                    || libc::sigprocmask(libc::SIG_UNBLOCK, &mask, std::ptr::null_mut()) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command
    }
    #[cfg(not(target_os = "linux"))]
    Command::new(program)
}

#[cfg(target_os = "linux")]
impl Drop for Termination {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct Termination {
    signal_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    requested: bool,
}

#[cfg(not(target_os = "linux"))]
impl Termination {
    pub fn block() -> io::Result<Self> {
        let signal_requested = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        signal_hook::flag::register(libc::SIGINT, std::sync::Arc::clone(&signal_requested))?;
        signal_hook::flag::register(libc::SIGTERM, std::sync::Arc::clone(&signal_requested))?;
        Ok(Self {
            signal_requested,
            requested: false,
        })
    }

    pub fn requested(&mut self) -> bool {
        self.requested |= self
            .signal_requested
            .load(std::sync::atomic::Ordering::Relaxed);
        self.requested
    }
}
