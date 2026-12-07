//! The Windows task: `\<label>` in Task Scheduler, run at the user's logon
//! with the user's token, restarted after a failure. Created from an XML
//! file with `schtasks /Create /XML`, which wants UTF-16.

use std::path::PathBuf;

use super::{
    args, may, must, xml_escape, InstallError, Installed, Runner, Spec, Target, Uninstalled, MARKER,
};

pub(super) fn name(label: &str) -> String {
    format!(r"\{label}")
}

/// The task. `ExecutionTimeLimit` PT0S: never stopped for running long
/// (the default is 72 hours). `RestartOnFailure` (three tries a minute
/// apart) covers a task that fails to launch; it does not restart a daemon
/// that exited non-zero, which starts again at the next logon.
pub fn render(spec: &Spec) -> String {
    let user = xml_escape(&spec.user);
    let exe = xml_escape(&spec.exe.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Porter daemon, {MARKER}; `porter daemon uninstall` removes it.</Description>
    <URI>{uri}</URI>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>daemon run</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        uri = xml_escape(&name(&spec.label)),
    )
}

/// Writes the task's XML for schtasks: UTF-16 LE with a byte order mark,
/// CRLF line ends.
pub fn write_file(target: &Target, spec: &Spec) -> Result<PathBuf, InstallError> {
    std::fs::create_dir_all(&target.porter_home)?;
    let file = target.porter_home.join(format!("{}.task.xml", spec.label));
    let text = render(spec).replace('\n', "\r\n");
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&file, bytes)?;
    Ok(file)
}

/// Whether a task of this name exists, and whether Porter wrote it.
/// Existence comes from the task list (`/Query /FO CSV`): schtasks words
/// its "not found" error in the user's language, so a failed query of the
/// task itself cannot be told from any other failure. Any failure is an
/// error, never "not installed".
pub(super) fn existing(label: &str, runner: &dyn Runner) -> Result<Option<bool>, InstallError> {
    let list = must(runner, "schtasks", &args(&["/Query", "/FO", "CSV", "/NH"]))?;
    let quoted = format!("\"{}\"", name(label));
    let listed = list.output.lines().any(|line| {
        line.split(',')
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(&quoted))
    });
    if !listed {
        return Ok(None);
    }
    let task = must(
        runner,
        "schtasks",
        &args(&["/Query", "/TN", &name(label), "/XML"]),
    )?;
    Ok(Some(task.output.contains(MARKER)))
}

pub(super) fn install(
    target: &Target,
    spec: &Spec,
    runner: &dyn Runner,
) -> Result<Installed, InstallError> {
    let task = name(&spec.label);
    if existing(&spec.label, runner)? == Some(false) {
        return Err(InstallError::Foreign(format!("task {task}")));
    }
    let file = write_file(target, spec)?;
    let created = must(
        runner,
        "schtasks",
        &args(&[
            "/Create",
            "/TN",
            &task,
            "/XML",
            &file.display().to_string(),
            "/F",
        ]),
    );
    let _ = std::fs::remove_file(&file);
    created?;
    must(runner, "schtasks", &args(&["/Run", "/TN", &task]))?;
    Ok(Installed {
        file,
        place: format!("task {task}"),
    })
}

pub(super) fn uninstall(
    target: &Target,
    label: &str,
    runner: &dyn Runner,
) -> Result<Uninstalled, InstallError> {
    let task = name(label);
    let file = target.porter_home.join(format!("{label}.task.xml"));
    match existing(label, runner)? {
        None => Ok(Uninstalled {
            was_installed: false,
            file,
        }),
        Some(false) => Err(InstallError::Foreign(format!("task {task}"))),
        Some(true) => {
            may(runner, "schtasks", &args(&["/End", "/TN", &task]))?;
            must(runner, "schtasks", &args(&["/Delete", "/TN", &task, "/F"]))?;
            Ok(Uninstalled {
                was_installed: true,
                file,
            })
        }
    }
}
