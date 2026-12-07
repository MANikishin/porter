//! The launchd agent: `~/Library/LaunchAgents/<label>.plist`, loaded into
//! the user's GUI session with `launchctl bootstrap gui/<uid>`.

use std::path::PathBuf;

use super::{
    args, may, must, refuse_foreign, xml_escape, xml_unescape, InstallError, Installed, Runner,
    Spec, Target, Uninstalled, MARKER,
};

const BOOTSTRAP_TRIES: usize = 3;
const BOOTSTRAP_PAUSE: std::time::Duration = std::time::Duration::from_millis(500);
/// `launchctl print` after a bootout: the pause between asks whether the
/// job is gone, and what it says when it is.
const GONE_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);
const NOT_FOUND: &str = "Could not find service";

pub(super) fn file(target: &Target, label: &str) -> PathBuf {
    target
        .home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{label}.plist"))
}

/// The agent. `KeepAlive { SuccessfulExit = false }` restarts the daemon
/// after a crash and not after a clean exit; `ThrottleInterval` keeps a
/// daemon that cannot start (its port taken) from restarting more than
/// twice a minute.
pub fn render(spec: &Spec) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n");
    out.push_str(&format!(
        "<!-- Porter daemon, {MARKER}; `porter daemon uninstall` removes it. -->\n"
    ));
    out.push_str("<plist version=\"1.0\">\n<dict>\n");
    out.push_str(&format!(
        "\t<key>Label</key>\n\t<string>{}</string>\n",
        xml_escape(&spec.label)
    ));
    out.push_str("\t<key>ProgramArguments</key>\n\t<array>\n");
    for arg in [&spec.exe.display().to_string(), "daemon", "run"] {
        out.push_str(&format!("\t\t<string>{}</string>\n", xml_escape(arg)));
    }
    out.push_str("\t</array>\n");
    if !spec.env.is_empty() {
        out.push_str("\t<key>EnvironmentVariables</key>\n\t<dict>\n");
        for (name, value) in &spec.env {
            out.push_str(&format!(
                "\t\t<key>{}</key>\n\t\t<string>{}</string>\n",
                xml_escape(name),
                xml_escape(value)
            ));
        }
        out.push_str("\t</dict>\n");
    }
    out.push_str("\t<key>RunAtLoad</key>\n\t<true/>\n");
    out.push_str("\t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>\n");
    out.push_str("\t<key>ThrottleInterval</key>\n\t<integer>30</integer>\n");
    out.push_str("</dict>\n</plist>\n");
    out
}

/// The `EnvironmentVariables` of an agent [`render`] wrote: one
/// `<key>`/`<string>` pair per line pair, as rendered; and the lines inside
/// the dict that are not in that form.
pub(super) fn env_of(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let inner = |line: &str, tag: &str| {
        line.trim()
            .strip_prefix(&format!("<{tag}>"))
            .and_then(|rest| rest.strip_suffix(&format!("</{tag}>")))
            .map(xml_unescape)
    };
    let mut env = Vec::new();
    let mut unreadable = Vec::new();
    let mut lines = text
        .lines()
        .skip_while(|l| l.trim() != "<key>EnvironmentVariables</key>")
        .skip(1);
    if lines.next().map(str::trim) != Some("<dict>") {
        return (env, unreadable);
    }
    while let Some(line) = lines.next() {
        if line.trim() == "</dict>" {
            break;
        }
        let Some(name) = inner(line, "key") else {
            unreadable.push(line.trim().to_string());
            continue;
        };
        match lines.next() {
            Some(next) => match inner(next, "string") {
                Some(value) => env.push((name, value)),
                None => unreadable.push(format!("{} {}", line.trim(), next.trim())),
            },
            None => unreadable.push(line.trim().to_string()),
        }
    }
    (env, unreadable)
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
    // An earlier copy may be loaded: out first, so the new file is read.
    let domain = format!("gui/{}", target.uid);
    may(
        runner,
        "launchctl",
        &args(&["bootout", &format!("{domain}/{}", spec.label)]),
    )?;
    // Right after `bootout` launchd may still be tearing the old job down
    // and refuse for a moment: three tries, half a second apart.
    let bootstrap = args(&["bootstrap", &domain, &file.display().to_string()]);
    let mut tries = 0;
    loop {
        tries += 1;
        match must(runner, "launchctl", &bootstrap) {
            Ok(_) => break,
            Err(e) if tries >= BOOTSTRAP_TRIES => return Err(e),
            Err(_) => std::thread::sleep(BOOTSTRAP_PAUSE),
        }
    }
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
        let job = format!("gui/{}/{label}", target.uid);
        may(runner, "launchctl", &args(&["bootout", &job]))?;
        // A failed bootout leaves the job loaded: keep its file, so the
        // label stays visible (`porter status`) and can be removed again.
        // launchd may take a moment to let go of the job; only "Could not
        // find service" means it is gone, any other failure of `print` is
        // an error.
        let print = args(&["print", &job]);
        let deadline = std::time::Instant::now() + target.stop_wait;
        loop {
            let ran = runner.run("launchctl", &print)?;
            if !ran.ok {
                if ran.output.contains(NOT_FOUND) {
                    break;
                }
                return Err(InstallError::Command {
                    line: format!("launchctl {}", print.join(" ")),
                    output: ran.output,
                });
            }
            if std::time::Instant::now() >= deadline {
                return Err(InstallError::StillRunning(label.to_string()));
            }
            std::thread::sleep(GONE_PAUSE);
        }
        std::fs::remove_file(&file)?;
    }
    Ok(Uninstalled {
        was_installed,
        file,
    })
}
