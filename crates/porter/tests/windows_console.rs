//! Spike for spec open question 4 (plan T12): how the Windows daemon can
//! stop its services gracefully and without console windows, under a
//! Task Scheduler logon task. It measures and prints `SPIKE …` lines; it
//! asserts nothing, and it changes nothing outside a temp folder and the
//! tasks it creates and deletes. Windows only, on demand
//! (`PORTER_SPIKE=windows-console`); its result (Checks #116) is the spec
//! log row "Windows graceful stop".
//!
//! Its own runner (`harness = false`): the binary is re-run in roles given
//! as `--role <name> <args…>`, also by Task Scheduler, which passes
//! arguments but not this process's environment.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--role") {
        #[cfg(windows)]
        spike::role(&args[2..]);
        return;
    }
    if args.iter().any(|a| a == "--list") {
        println!("windows_console_spike: test");
        return;
    }
    #[cfg(windows)]
    {
        // Decided in T12 (spec log row "Windows graceful stop"); kept to be
        // run again on demand, since it creates scheduled tasks.
        if std::env::var("PORTER_SPIKE").as_deref() == Ok("windows-console") {
            spike::run();
            println!("\ntest result: ok. 1 passed; 0 failed");
            return;
        }
        eprintln!(
            "SKIPPED windows_console_spike: on demand only (PORTER_SPIKE=windows-console), since it creates scheduled tasks; its result is the spec log row \"Windows graceful stop\""
        );
    }
    #[cfg(not(windows))]
    {
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED windows_console_spike: Windows only (consoles, Job Objects, Task Scheduler)"
        );
    }
    println!("\ntest result: ok. 0 passed; 0 failed; 1 skipped");
}

#[cfg(windows)]
mod spike {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{GetLastError, HANDLE};
    use windows_sys::Win32::System::Console::{
        AllocConsole, AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleCP,
        GetConsoleWindow, SetConsoleCtrlHandler, CTRL_BREAK_EVENT,
    };
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
        DETACHED_PROCESS,
    };

    fn say(line: String) {
        let _ = writeln!(std::io::stderr(), "SPIKE {line}");
    }

    fn exe() -> String {
        std::env::current_exe().unwrap().display().to_string()
    }

    fn me(role: &[&str]) -> Command {
        let mut c = Command::new(exe());
        c.arg("--role").args(role);
        c
    }

    fn wait_for(file: &Path, word: &str, limit: Duration) -> String {
        let deadline = Instant::now() + limit;
        loop {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            if text.contains(word) || Instant::now() > deadline {
                return text;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn alive(pid: u32) -> bool {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output();
        out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    }

    /// The facts about the current process's console and job.
    fn facts() -> String {
        // SAFETY: plain queries of this process.
        unsafe {
            let cp = GetConsoleCP();
            let window = !GetConsoleWindow().is_null();
            let mut in_job: BOOL = 0;
            IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job);
            let station = GetProcessWindowStation();
            let mut name = [0u16; 256];
            let mut needed = 0u32;
            GetUserObjectInformationW(
                station as HANDLE,
                UOI_NAME,
                name.as_mut_ptr().cast(),
                (name.len() * 2) as u32,
                &mut needed,
            );
            let len = name.iter().position(|c| *c == 0).unwrap_or(0);
            format!(
                "console_cp={cp} console_window={window} in_job={} station={}",
                in_job != 0,
                String::from_utf16_lossy(&name[..len])
            )
        }
    }

    static GRACEFUL: OnceLock<PathBuf> = OnceLock::new();

    unsafe extern "system" fn on_ctrl(kind: u32) -> BOOL {
        if let Some(file) = GRACEFUL.get() {
            let _ = std::fs::OpenOptions::new()
                .append(true)
                .open(file)
                .and_then(|mut f| writeln!(f, "graceful ctrl={kind}"));
        }
        std::process::exit(0);
    }

    pub fn role(args: &[String]) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args.as_slice() {
            // A service: waits for CTRL_BREAK and says so.
            ["listen", file] => {
                let file = PathBuf::from(file);
                let _ = GRACEFUL.set(file.clone());
                // SAFETY: a handler with the right signature.
                unsafe {
                    SetConsoleCtrlHandler(Some(on_ctrl), 1);
                }
                let _ = std::fs::write(&file, format!("ready {}\n", facts()));
                std::thread::sleep(Duration::from_secs(30));
            }
            // A daemon with no console of its own, started DETACHED_PROCESS:
            // starts a service, sends CTRL_BREAK, measures.
            ["supervise", mode, file] => {
                let file = PathBuf::from(file);
                let mut report = format!("mode={mode} before: {}", facts());
                if *mode == "alloc" {
                    // SAFETY: plain call.
                    let ok = unsafe { AllocConsole() };
                    report.push_str(&format!(" | alloc_ok={} after_alloc: {}", ok != 0, facts()));
                }
                let listen_file = file.with_extension("listen.txt");
                let mut flags = CREATE_NEW_PROCESS_GROUP;
                if *mode == "nowindow" {
                    flags |= CREATE_NO_WINDOW;
                }
                let mut child = me(&["listen", &listen_file.display().to_string()])
                    .creation_flags(flags)
                    .stdin(Stdio::null())
                    .spawn()
                    .unwrap();
                let pid = child.id();
                let ready = wait_for(&listen_file, "ready", Duration::from_secs(10));
                let started = Instant::now();
                // SAFETY: console calls on our own process and our child.
                let (sent, error) = unsafe {
                    if *mode == "nowindow" {
                        FreeConsole();
                        let attached = AttachConsole(pid);
                        let sent = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid);
                        let error = GetLastError();
                        FreeConsole();
                        report.push_str(&format!(" attached={}", attached != 0));
                        (sent, error)
                    } else {
                        let sent = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid);
                        (sent, GetLastError())
                    }
                };
                let mut exited = None;
                while started.elapsed() < Duration::from_secs(5) {
                    if let Ok(Some(status)) = child.try_wait() {
                        exited = Some(status);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let elapsed = started.elapsed();
                if exited.is_none() {
                    let _ = child.kill();
                }
                let _ = child.wait();
                let listened = std::fs::read_to_string(&listen_file).unwrap_or_default();
                report.push_str(&format!(
                    " | sent={} error={error} exited={exited:?} after_ms={} | service: {} graceful={}",
                    sent != 0,
                    elapsed.as_millis(),
                    ready.lines().next().unwrap_or("not ready"),
                    listened.contains("graceful"),
                ));
                let _ = std::fs::write(&file, report + "\nDONE\n");
            }
            // What a task's process gets; then two children, one asking to
            // leave the task's job, and it lingers as a daemon does.
            ["probe", file] => {
                let mut report = format!("task process: {}", facts());
                let plain = me(&["linger"]).stdin(Stdio::null()).spawn();
                let away = me(&["linger"])
                    .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
                    .stdin(Stdio::null())
                    .spawn();
                report.push_str(&format!(
                    " | child={} breakaway_child={}",
                    plain
                        .as_ref()
                        .map(|c| c.id().to_string())
                        .unwrap_or_else(|e| e.to_string()),
                    away.as_ref()
                        .map(|c| c.id().to_string())
                        .unwrap_or_else(|e| format!("refused: {e}")),
                ));
                let _ = std::fs::write(file, report + "\nDONE\n");
                std::thread::sleep(Duration::from_secs(60));
            }
            ["linger"] => std::thread::sleep(Duration::from_secs(60)),
            other => panic!("unknown role {other:?}"),
        }
    }

    fn task_xml(name: &str, logon: &str, user: &str, file: &Path) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><URI>{name}</URI></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>{logon}</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--role probe "{file}"</Arguments></Exec></Actions>
</Task>
"#,
            exe = exe(),
            file = file.display()
        )
    }

    /// `ok=true` alone, or the start of the error.
    fn short(result: &str) -> String {
        if result.starts_with("ok=true") {
            "ok".into()
        } else {
            result.chars().take(90).collect()
        }
    }

    fn schtasks(args: &[&str]) -> String {
        match Command::new("schtasks").args(args).output() {
            Ok(o) => format!(
                "ok={} {}{}",
                o.status.success(),
                String::from_utf8_lossy(&o.stdout).trim(),
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => format!("error {e}"),
        }
    }

    pub fn run() {
        let dir = std::env::temp_dir().join(format!("porter-spike-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        say(format!("test process: {}", facts()));

        // A. A daemon with no console, three ways to stop a service.
        for mode in ["shared", "nowindow", "alloc"] {
            let file = dir.join(format!("{mode}.txt"));
            let spawned = me(&["supervise", mode, &file.display().to_string()])
                .creation_flags(DETACHED_PROCESS)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Err(e) = spawned {
                say(format!("console mode={mode}: cannot start: {e}"));
                continue;
            }
            let text = wait_for(&file, "DONE", Duration::from_secs(30));
            say(format!(
                "console {}",
                text.lines().next().unwrap_or("no report")
            ));
        }

        // B. What a logon task gives its process, and what ending it kills.
        let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
            (Ok(d), Ok(n)) => format!(r"{d}\{n}"),
            (_, Ok(n)) => n,
            _ => String::new(),
        };
        for logon in ["InteractiveToken", "S4U"] {
            let name = format!(r"\porter-spike-{logon}-{}", std::process::id());
            let file = dir.join(format!("task-{logon}.txt"));
            let xml = dir.join(format!("task-{logon}.xml"));
            let text = task_xml(&name, logon, &user, &file).replace('\n', "\r\n");
            let mut bytes = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            std::fs::write(&xml, bytes).unwrap();
            let created = schtasks(&[
                "/Create",
                "/TN",
                &name,
                "/XML",
                &xml.display().to_string(),
                "/F",
            ]);
            let ran = schtasks(&["/Run", "/TN", &name]);
            let report = wait_for(&file, "DONE", Duration::from_secs(30));
            let pids: Vec<(String, u32)> = report
                .split([' ', '|'])
                .filter_map(|w| {
                    let (k, v) = w.split_once('=')?;
                    Some((k.to_string(), v.parse().ok()?))
                })
                .filter(|(k, _)| k == "child" || k == "breakaway_child")
                .collect();
            let ended = schtasks(&["/End", "/TN", &name]);
            std::thread::sleep(Duration::from_secs(3));
            let mut after = Vec::new();
            for (k, pid) in &pids {
                after.push(format!("{k}_alive={}", alive(*pid)));
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/F"])
                    .output();
            }
            let deleted = schtasks(&["/Delete", "/TN", &name, "/F"]);
            // One line per task, short enough to copy by hand.
            say(format!(
                "task {logon}: create {} run {} | {} | end {} after_end: {} | delete {}",
                short(&created),
                short(&ran),
                report
                    .lines()
                    .next()
                    .unwrap_or("no report: the task did not run"),
                short(&ended),
                after.join(" "),
                short(&deleted),
            ));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
