//! specs/D1 mutation run 1 (`specs/D1/mutation.md`, G row `sys/src/lib.rs:43`):
//! the error for a pid that no longer exists carries the OS's reason.
//!
//! Note: the triage suggested "`NotFound`". On macOS `proc_pidpath` of a
//! dead pid fails with `ESRCH` ("No such process", kind `Uncategorized`), and
//! `exe_path` passes that OS error on; it makes its own `NotFound` only when
//! the call fails without an errno. On Linux `/proc/<pid>/exe` fails with
//! `ENOENT`. The test checks that the OS error is passed on, which is what
//! the code does on both platforms (and what the `== Some(0)` → `!= Some(0)`
//! mutant breaks: it replaces every real errno with a made-up `NotFound`).

#[test]
fn dead_pid_error_is_the_os_error() {
    let exe = std::env::current_exe().expect("current_exe");
    let mut child = std::process::Command::new(exe)
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn a child");
    let pid = child.id();
    child.wait().expect("wait for the child");
    let e = phrone_sys::exe_path(pid).expect_err("dead pid");
    let code = e.raw_os_error();
    assert!(
        matches!(code, Some(c) if c != 0),
        "expected the OS error for dead pid {pid}, got {e:?} (raw {code:?})"
    );
    #[cfg(target_os = "macos")]
    assert_eq!(code, Some(3), "ESRCH on macOS: {e:?}");
    #[cfg(target_os = "linux")]
    assert_eq!(
        e.kind(),
        std::io::ErrorKind::NotFound,
        "ENOENT on Linux: {e:?}"
    );
}
