//! Starting Visual Pinball on macOS as a program of its own.
//!
//! macOS asks for the camera in the name of the program it holds responsible,
//! and a program started by another one is not: its parent is. A table with a
//! webcam for head tracking then depends on how PinReady itself was opened.
//! From Terminal the question names "Terminal"; from the PinReady shortcut or
//! at login there is no question at all, macOS refuses the camera silently.
//!
//! So PinReady starts itself with [`CHILD_ARG`], and that short-lived copy
//! turns into Visual Pinball (same process id, same pipes) while asking macOS
//! to hold it responsible for itself. The question then names Visual Pinball
//! and shows its own sentence, whatever opened PinReady.

use std::ffi::{CString, OsString, c_int};
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::Command;

/// Hidden argument: what follows is the program to become, and its arguments.
pub const CHILD_ARG: &str = "--become-app";

/// The command that starts `exe` as its own program.
pub fn command(exe: &Path) -> Command {
    match std::env::current_exe() {
        // A missing program is reported by the plain spawn, with its path.
        Ok(me) if exe.is_file() => {
            let mut cmd = Command::new(me);
            cmd.arg(CHILD_ARG).arg(exe);
            cmd
        }
        _ => Command::new(exe),
    }
}

/// Turns this process into the program named by `args`. Returns on failure only.
pub fn run_child(args: impl Iterator<Item = OsString>) -> anyhow::Error {
    let args: Result<Vec<CString>, _> = args.map(|a| CString::new(a.into_vec())).collect();
    match args {
        Ok(args) if !args.is_empty() => become_program(&args),
        Ok(_) => anyhow::anyhow!("{CHILD_ARG}: no program given"),
        Err(e) => anyhow::anyhow!("{CHILD_ARG}: {e}"),
    }
}

fn become_program(args: &[CString]) -> anyhow::Error {
    unsafe extern "C" {
        static environ: *const *mut libc::c_char;
    }
    type SetDisclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, c_int) -> c_int;

    let mut argv: Vec<*mut libc::c_char> = args.iter().map(|a| a.as_ptr().cast_mut()).collect();
    argv.push(std::ptr::null_mut());
    // SAFETY: `attr` and `sigs` are initialised by their own functions before
    // any use; `argv` is NULL-terminated and points into `args`, alive until
    // the call returns; nothing else runs in this process.
    let error = unsafe {
        let mut attr: libc::posix_spawnattr_t = std::mem::zeroed();
        libc::posix_spawnattr_init(&mut attr);
        // Rust ignores SIGPIPE at startup and an ignored signal stays so in
        // the next program: put it back, as `Command` does.
        let mut sigs: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut sigs);
        libc::sigaddset(&mut sigs, libc::SIGPIPE);
        libc::posix_spawnattr_setsigdefault(&mut attr, &sigs);
        let flags = libc::POSIX_SPAWN_SETEXEC | libc::POSIX_SPAWN_SETSIGDEF;
        libc::posix_spawnattr_setflags(&mut attr, flags as libc::c_short);
        // Not in Apple's headers (Chromium and LLDB use it too), hence the
        // lookup: without it Visual Pinball still starts, under PinReady's name.
        let set = libc::dlsym(
            libc::RTLD_DEFAULT,
            c"responsibility_spawnattrs_setdisclaim".as_ptr(),
        );
        if !set.is_null() {
            let set = std::mem::transmute::<*mut libc::c_void, SetDisclaim>(set);
            set(&mut attr, 1);
        }
        libc::posix_spawn(
            std::ptr::null_mut(),
            argv[0],
            std::ptr::null(),
            &attr,
            argv.as_ptr(),
            environ,
        )
    };
    anyhow::anyhow!(
        "cannot start {}: {}",
        args[0].to_string_lossy(),
        std::io::Error::from_raw_os_error(error)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_through_a_copy_of_ourselves() {
        let cmd = command(Path::new("/bin/ls"));
        assert_eq!(cmd.get_program(), std::env::current_exe().unwrap());
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, [CHILD_ARG, "/bin/ls"]);
    }

    #[test]
    fn a_missing_program_is_started_plainly() {
        let missing = Path::new("/nowhere/VPinballX_BGFX");
        assert_eq!(command(missing).get_program(), missing);
    }

    #[test]
    fn failures_name_the_program() {
        let error = run_child(["/nowhere/vpx".into()].into_iter()).to_string();
        assert!(error.contains("/nowhere/vpx"), "{error}");
        assert!(
            run_child(std::iter::empty())
                .to_string()
                .contains(CHILD_ARG)
        );
    }
}
