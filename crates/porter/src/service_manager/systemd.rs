//! The `systemd --user` unit: `$XDG_CONFIG_HOME/systemd/user/<label>.service`
//! (`~/.config` by default), enabled for the user's default target.

use std::path::PathBuf;

use super::{
    args, may, must, refuse_foreign, InstallError, Installed, Runner, Spec, Target, Uninstalled,
    MARKER,
};

pub(super) fn file(target: &Target, label: &str) -> PathBuf {
    target
        .config_home
        .join("systemd")
        .join("user")
        .join(format!("{label}.service"))
}

fn unit(label: &str) -> String {
    format!("{label}.service")
}

/// One word of a unit file line, in double quotes: `\` and `"` escaped as
/// in C, `%` (a specifier) and `$` (a variable) doubled.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The unit. `Restart=on-failure` restarts the daemon after a crash and not
/// after a clean stop, `RestartPreventExitStatus=4` not when its port is
/// held by somebody else, and the start limit stops a daemon that keeps
/// failing.
pub fn render(spec: &Spec) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# Porter daemon, {MARKER}; `porter daemon uninstall` removes it.\n"
    ));
    out.push_str("[Unit]\nDescription=Porter daemon: ports and dev services\n");
    out.push_str("# At most 5 starts in 5 minutes, then systemd gives up.\n");
    out.push_str("StartLimitIntervalSec=300\nStartLimitBurst=5\n\n");
    out.push_str("[Service]\n");
    out.push_str(&format!(
        "ExecStart={} daemon run\n",
        quoted(&spec.exe.display().to_string())
    ));
    for (name, value) in &spec.env {
        out.push_str(&format!(
            "Environment={}\n",
            quoted(&format!("{name}={value}"))
        ));
    }
    out.push_str("Restart=on-failure\nRestartSec=10\n");
    out.push_str("# 4: the daemon's port is held by another process; a restart cannot help.\n");
    out.push_str("RestartPreventExitStatus=4\n\n");
    out.push_str("[Install]\nWantedBy=default.target\n");
    out
}

/// The `Environment=` lines of a unit [`render`] wrote, unquoted, in
/// order; and the lines that are not in [`quoted`]'s form.
pub(super) fn env_of(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut env = Vec::new();
    let mut unreadable = Vec::new();
    for line in text.lines() {
        let Some(word) = line.strip_prefix("Environment=") else {
            continue;
        };
        match unquoted(word)
            .as_deref()
            .and_then(|pair| pair.split_once('='))
        {
            Some((name, value)) => env.push((name.to_string(), value.to_string())),
            None => unreadable.push(line.to_string()),
        }
    }
    (env, unreadable)
}

/// Undoes [`quoted`]; `None` for a word that is not one.
fn unquoted(word: &str) -> Option<String> {
    let inner = word.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' | '%' | '$' => {
                let next = chars.next()?;
                if c == '\\' && (next == '\\' || next == '"') || c == next {
                    out.push(next);
                } else {
                    return None;
                }
            }
            // [`quoted`] escapes every `"` inside.
            '"' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

pub(super) fn install(
    target: &Target,
    spec: &Spec,
    runner: &dyn Runner,
) -> Result<Installed, InstallError> {
    let file = file(target, &spec.label);
    refuse_foreign(&file)?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&file, render(spec))?;
    let unit = unit(&spec.label);
    must(runner, "systemctl", &args(&["--user", "daemon-reload"]))?;
    must(runner, "systemctl", &args(&["--user", "enable", &unit]))?;
    // `restart` starts it, or reloads a running older copy.
    must(runner, "systemctl", &args(&["--user", "restart", &unit]))?;
    let place = file.display().to_string();
    Ok(Installed { file, place })
}

pub(super) fn uninstall(
    target: &Target,
    label: &str,
    runner: &dyn Runner,
) -> Result<Uninstalled, InstallError> {
    let file = file(target, label);
    let was_installed = refuse_foreign(&file)?;
    if was_installed {
        may(
            runner,
            "systemctl",
            &args(&["--user", "disable", "--now", &unit(label)]),
        )?;
        // `disable --now` waits for the stop. `is-active` then answers
        // "inactive", "failed" (it crashed) or "unknown" for a unit that no
        // longer runs; anything else (still active, or no bus to ask) is an
        // error, and the file is kept.
        let ask = args(&["--user", "is-active", &unit(label)]);
        let ran = runner.run("systemctl", &ask)?;
        match ran.output.trim() {
            "inactive" | "failed" | "unknown" if !ran.ok => {}
            "active" | "activating" | "deactivating" | "reloading" | "refreshing" => {
                return Err(InstallError::StillRunning(label.to_string()))
            }
            _ => {
                return Err(InstallError::Command {
                    line: format!("systemctl {}", ask.join(" ")),
                    output: ran.output,
                })
            }
        }
        std::fs::remove_file(&file)?;
        may(runner, "systemctl", &args(&["--user", "daemon-reload"]))?;
    }
    Ok(Uninstalled {
        was_installed,
        file,
    })
}
