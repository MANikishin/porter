//! The environment services start with (spec §7.3).
//!
//! On macOS and Linux the daemon is started by launchd or systemd with a
//! bare `PATH` (`/usr/bin:/bin:…`): no Homebrew, nvm or `~/.local/bin`, so
//! `npm` would not be found. So once, at daemon start, it runs the user's
//! shell as an interactive login shell (`$SHELL -lic 'env -0'`; `-i`
//! because nvm is usually set up in `.zshrc`, which only an interactive
//! shell reads) and takes the environment it prints. On Windows the logon
//! task already inherits the user's environment, so it is used as it is.
//!
//! The shell is `$SHELL`, else the user's shell from the user database,
//! else `/bin/sh`. It must accept `-lic` together, as `sh`, `bash`, `zsh`
//! and `fish` do; `csh` and `tcsh` take `-l` only as their sole flag and
//! fail here (`LoginEnvError::NoPath`); their users point `SHELL` at a
//! POSIX shell for the daemon. A profile that puts a job in the background
//! does not hold the capture up: once the shell exits, what it printed is
//! taken. A shell that does not finish in 15 s is killed with its group.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Environment variables by name.
pub type Env = BTreeMap<String, String>;

/// How long the login shell may take.
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(15);

/// Why the login environment could not be taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginEnvError {
    /// The shell could not be started, or did not finish in time.
    Shell(String),
    /// The shell ran but printed no `PATH`.
    NoPath { shell: String, stderr: String },
}

impl fmt::Display for LoginEnvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoginEnvError::Shell(e) => write!(f, "cannot run the login shell: {e}"),
            LoginEnvError::NoPath { shell, stderr } => {
                write!(f, "the login shell {shell} printed no PATH: {stderr}")
            }
        }
    }
}

impl std::error::Error for LoginEnvError {}

/// Parses `env -0` output: `NAME=value` records separated by NUL. Text an
/// interactive `.zshrc` prints before the first variable is dropped, and a
/// value may span lines.
pub fn parse_env0(out: &str) -> Env {
    let mut env = Env::new();
    for record in out.split('\0') {
        // Noise before the first variable ends at a newline.
        let record = if is_variable(record) {
            record
        } else {
            match record.rfind('\n') {
                Some(nl) if is_variable(&record[nl + 1..]) => &record[nl + 1..],
                _ => continue,
            }
        };
        if let Some((name, value)) = record.split_once('=') {
            env.insert(name.to_string(), value.to_string());
        }
    }
    env
}

/// `NAME=…` with a name of letters, digits and `_`, not starting with a digit.
fn is_variable(record: &str) -> bool {
    let Some((name, _)) = record.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Runs `shell -lic 'env -0'` starting from `base` and returns what it
/// prints.
pub fn capture(shell: &Path, base: &Env) -> Result<Env, LoginEnvError> {
    capture_within(shell, base, CAPTURE_TIMEOUT)
}

/// [`capture`] with an explicit limit, for tests.
pub(crate) fn capture_within(
    shell: &Path,
    base: &Env,
    limit: Duration,
) -> Result<Env, LoginEnvError> {
    let mut command = super::spawn::quiet(shell);
    // A NUL before `env -0` ends whatever the profile printed, so noise
    // without a newline cannot run into the first variable.
    command
        .args(["-lic", "printf '\\0'; env -0"])
        .env_clear()
        .envs(base)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own group: a shell that hangs is killed together with whatever
    // its profile started.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|e| LoginEnvError::Shell(format!("{}: {e}", shell.display())))?;
    let stdout = collect(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = collect(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                kill_group(&mut child);
                return Err(LoginEnvError::Shell(format!(
                    "{} did not finish in {} ms",
                    shell.display(),
                    limit.as_millis()
                )));
            }
            Err(e) => return Err(LoginEnvError::Shell(e.to_string())),
        }
    }
    // The shell is done. A job its profile put in the background may keep
    // the pipe open for good: what was read by now is the answer.
    let _ = stdout.done.recv_timeout(AFTER_EXIT);
    let out = stdout.text();
    let env = parse_env0(&out);
    if !env.contains_key("PATH") {
        let _ = stderr.done.recv_timeout(AFTER_EXIT);
        let stderr: String = stderr.text().chars().take(200).collect();
        return Err(LoginEnvError::NoPath {
            shell: shell.display().to_string(),
            stderr,
        });
    }
    Ok(env)
}

/// How long to wait for the rest of the output once the shell has exited.
const AFTER_EXIT: Duration = Duration::from_millis(500);

/// Output read so far by a reader thread, and a signal when it ended.
struct Collected {
    bytes: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Receiver<()>,
}

impl Collected {
    fn text(&self) -> String {
        let bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Reads `pipe` on a thread, so neither pipe can fill up and block the
/// shell, and so a pipe held open by a background job blocks nobody.
fn collect(pipe: Option<Box<dyn Read + Send>>) -> Collected {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let (tx, done) = mpsc::channel();
    let sink = bytes.clone();
    std::thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = pipe.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                sink.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(&chunk[..n]);
            }
        }
        let _ = tx.send(());
    });
    Collected { bytes, done }
}

fn kill_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    if let Ok(pgid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: the shell leads its own group (process_group(0)).
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The user's login shell: `$SHELL`, else the one in the user database,
/// else `/bin/sh`.
#[cfg(unix)]
fn user_shell(own: &Env) -> String {
    if let Some(shell) = own.get("SHELL").filter(|s| !s.is_empty()) {
        return shell.clone();
    }
    // SAFETY: getpwuid returns a pointer into static storage or null; it
    // is read at once and not kept.
    let from_db = unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            None
        } else {
            std::ffi::CStr::from_ptr((*entry).pw_shell)
                .to_str()
                .ok()
                .map(str::to_string)
        }
    };
    from_db
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".into())
}

/// The environment for services on this platform: the login shell's on
/// macOS and Linux (`$SHELL`, else `/bin/sh`, started from the daemon's own
/// environment), the daemon's own on Windows.
pub fn login_env() -> Result<Env, LoginEnvError> {
    let own: Env = std::env::vars().collect();
    #[cfg(unix)]
    {
        let shell = user_shell(&own);
        capture(Path::new(&shell), &own)
    }
    #[cfg(not(unix))]
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parse_env0_drops_shell_noise_and_keeps_multiline_values() {
        let out = "Welcome to the demo shell!\nPATH=/opt/demo/bin:/usr/bin\0MULTI=one\ntwo\0HOME=/home/demo\0";
        assert_eq!(
            parse_env0(out),
            env(&[
                ("PATH", "/opt/demo/bin:/usr/bin"),
                ("MULTI", "one\ntwo"),
                ("HOME", "/home/demo")
            ])
        );
    }

    #[test]
    fn parse_env0_skips_records_that_are_not_variables() {
        let out = "PATH=/usr/bin\0=nameless\0noise without equals\0_OK=1\0";
        assert_eq!(parse_env0(out), env(&[("PATH", "/usr/bin"), ("_OK", "1")]));
    }

    /// launchd and systemd start the daemon with a bare PATH. The made-up
    /// home's login profile adds a folder with an `npm`; the captured
    /// environment must find it, and the bare one must not.
    #[cfg(unix)]
    #[test]
    fn login_env_like_launchd_finds_npm() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("porter login Анна-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let bin = home.join("tools bin");
        std::fs::create_dir_all(&bin).unwrap();
        let npm = bin.join("npm");
        std::fs::write(&npm, "#!/bin/sh\necho 10.0.0-demo\n").unwrap();
        std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).unwrap();
        let profile = format!(
            "export PATH=\"{}:$PATH\"\necho 'profile noise'\n",
            bin.display()
        );
        std::fs::write(home.join(".bash_profile"), profile).unwrap();

        let bare = "/usr/bin:/bin:/usr/sbin:/sbin";
        let launchd = env(&[
            ("HOME", home.to_str().unwrap()),
            ("PATH", bare),
            ("SHELL", "/bin/bash"),
        ]);
        let found = |path: &str| {
            std::process::Command::new("/usr/bin/env")
                .args(["npm", "--version"])
                .env_clear()
                .env("PATH", path)
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default()
        };
        // Removes the made-up home after the asserts, even a failing one.
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(home.clone());
        let captured =
            capture(Path::new("/bin/bash"), &launchd).expect("capture the login environment");
        assert_eq!(
            found(&captured["PATH"]),
            "10.0.0-demo",
            "npm through the login PATH"
        );
        assert_ne!(
            found(bare),
            "10.0.0-demo",
            "control: the bare PATH does not have it"
        );
        assert_eq!(captured["HOME"], home.to_str().unwrap());
    }

    /// A made-up home whose `.bash_profile` is `profile`; removed on drop.
    #[cfg(unix)]
    struct Home(std::path::PathBuf);

    #[cfg(unix)]
    impl Home {
        fn with_profile(tag: &str, profile: &str) -> Home {
            let home =
                std::env::temp_dir().join(format!("porter login {tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            std::fs::write(home.join(".bash_profile"), profile).unwrap();
            Home(home)
        }

        fn base(&self) -> Env {
            env(&[
                ("HOME", self.0.to_str().unwrap()),
                ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
                ("SHELL", "/bin/bash"),
            ])
        }
    }

    #[cfg(unix)]
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A profile that leaves a job in the background (`sleeper &`) keeps the
    /// output pipe open after the shell exits; the capture must not wait
    /// for it.
    #[cfg(unix)]
    #[test]
    fn background_job_in_the_profile_does_not_hang_the_capture() {
        let home = Home::with_profile("bg", "sleep 8 &\nexport DEMO_MARK=from-profile\n");
        let started = Instant::now();
        let env = capture(Path::new("/bin/bash"), &home.base()).expect("captured");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "took {:?}",
            started.elapsed()
        );
        assert_eq!(
            env.get("DEMO_MARK").map(String::as_str),
            Some("from-profile")
        );
    }

    #[cfg(unix)]
    #[test]
    fn noise_without_a_newline_does_not_swallow_the_first_variable() {
        let quiet = Home::with_profile("quiet", "true\n");
        let noisy = Home::with_profile("noisy", "printf 'Welcome, no newline'\n");
        let keys = |home: &Home| -> Vec<String> {
            let env = capture(Path::new("/bin/bash"), &home.base()).expect("captured");
            env.into_keys().filter(|k| k != "_").collect()
        };
        assert_eq!(
            keys(&noisy),
            keys(&quiet),
            "every variable survives the noise"
        );
    }

    /// A shell that never finishes is killed with its whole group.
    #[cfg(unix)]
    #[test]
    fn a_shell_that_hangs_is_killed_with_its_group() {
        let home = Home::with_profile("hang", "sleep 60 &\necho $! > \"$HOME/sleep.pid\"\nwait\n");
        let err = capture_within(
            Path::new("/bin/bash"),
            &home.base(),
            Duration::from_millis(800),
        )
        .unwrap_err();
        assert!(matches!(err, LoginEnvError::Shell(_)), "{err:?}");
        let pid: i32 = std::fs::read_to_string(home.0.join("sleep.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        // Running, not a zombie: in a container without a reaping init a
        // killed orphan stays a zombie, which has ended all the same.
        let alive = {
            let mut sys = sysinfo::System::new().unwrap();
            let id = sysinfo::Pid::from_u32(pid as u32);
            sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[id]), true);
            sys.process(id).is_some_and(|p| {
                !matches!(
                    p.status(),
                    sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
                )
            })
        };
        if alive {
            // SAFETY: our own test's sleeper.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        assert!(!alive, "the shell's background sleeper went with its group");
    }

    #[cfg(windows)]
    #[test]
    fn windows_inherits_user_env() {
        let own: Env = std::env::vars().collect();
        let env = login_env().expect("the daemon's own environment");
        assert_eq!(env, own, "inherited unchanged, no shell is run");
        assert!(env.keys().any(|k| k.eq_ignore_ascii_case("PATH")));
    }

    #[test]
    fn capture_reports_a_shell_that_cannot_start() {
        let err = capture(Path::new("/no/such/shell"), &Env::new()).unwrap_err();
        assert!(matches!(err, LoginEnvError::Shell(_)), "{err:?}");
    }
}
