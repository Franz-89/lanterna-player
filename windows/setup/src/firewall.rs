//! Removes the inbound firewall rule the app adds for casting to a TV (see the app's cast
//! firewall module, which creates it). The rule lives in the machine-wide firewall, so removing it
//! needs administrator rights, while Setup itself runs as the user.

use std::io;
use std::process::Command;

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::PCWSTR;

use lanterna_kit::platform::system::{FIREWALL_RULE_NAME, system_tool, system32};

use crate::win::wide;

/// Name of the rule the app adds, shared with it through the kit.
const RULE_NAME: &str = FIREWALL_RULE_NAME;

/// What the uninstall does about the rule.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// No rule, or nothing may be changed (sandbox): nothing to do.
    Nothing,
    /// Delete the rule from this process; works when Setup already runs as administrator.
    Delete,
    /// Delete the rule from an elevated helper behind one UAC prompt.
    DeleteElevated,
}

/// Decides from facts only. A silent uninstall never shows a prompt (it could hang a script), so
/// it deletes directly and leaves the rule when it lacks the rights.
pub(crate) fn decide(rule_exists: bool, is_admin: bool, may_prompt: bool) -> Action {
    match (rule_exists, is_admin, may_prompt) {
        (false, _, _) => Action::Nothing,
        (true, true, _) | (true, false, false) => Action::Delete,
        (true, false, true) => Action::DeleteElevated,
    }
}

/// Arguments of `netsh` that delete the rule by name.
pub(crate) fn delete_arguments() -> Vec<String> {
    vec![
        "advfirewall".into(),
        "firewall".into(),
        "delete".into(),
        "rule".into(),
        format!("name={RULE_NAME}"),
    ]
}

/// Arguments of `netsh` that list the rule; they succeed only when it exists (no rights needed).
pub(crate) fn show_arguments() -> Vec<String> {
    vec![
        "advfirewall".into(),
        "firewall".into(),
        "show".into(),
        "rule".into(),
        format!("name={RULE_NAME}"),
    ]
}

/// Parameters for `netsh` as one command-line string, for the elevated helper.
fn delete_parameters() -> String {
    format!("advfirewall firewall delete rule name=\"{RULE_NAME}\"")
}

fn netsh(args: &[String]) -> io::Result<bool> {
    let mut command = Command::new(system_tool("netsh.exe"));
    command.args(args);
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(command.output()?.status.success())
}

fn rule_exists() -> bool {
    netsh(&show_arguments()).unwrap_or(false)
}

fn is_admin() -> bool {
    // `net session` needs administrator rights and succeeds only then.
    let mut command = Command::new(system_tool("net.exe"));
    command.arg("session");
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.output().is_ok_and(|o| o.status.success())
}

fn delete_elevated() -> io::Result<bool> {
    let verb = wide("runas")?;
    // By full path and from System32: a bare name is looked up in the current folder first.
    let file = wide(system_tool("netsh.exe").to_string_lossy().as_ref())?;
    let dir = wide(system32().to_string_lossy().as_ref())?;
    let params = wide(delete_parameters())?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the wide strings it points to outlive the call.
    if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
        return if error.code() == ERROR_CANCELLED.to_hresult() {
            // The user declined the prompt.
            Ok(false)
        } else {
            Err(io::Error::other(error.to_string()))
        };
    }
    let process = info.hProcess;
    if process.is_invalid() {
        return Err(io::Error::other("no process handle from ShellExecuteEx"));
    }
    // SAFETY: `process` is the handle ShellExecuteExW returned for us to close.
    let (waited, code) = unsafe {
        let waited = WaitForSingleObject(process, INFINITE);
        let mut code = 1u32;
        let read = GetExitCodeProcess(process, &mut code).is_ok();
        let _ = CloseHandle(process);
        (waited, read.then_some(code))
    };
    elevated_outcome(waited == WAIT_OBJECT_0, code)
}

/// What the elevated `netsh` did: removed the rule (exit code 0), or failed.
fn elevated_outcome(finished: bool, exit_code: Option<u32>) -> io::Result<bool> {
    match (finished, exit_code) {
        (true, Some(0)) => Ok(true),
        (true, Some(code)) => Err(io::Error::other(format!("netsh exited with code {code}"))),
        _ => Err(io::Error::other(
            "the elevated netsh did not report a result",
        )),
    }
}

/// Removes the rule when there is one. Never fails the uninstall: a rule that stays is only
/// logged (it allows nothing without the app, and the user can delete it in Windows Firewall).
pub(crate) fn remove(may_prompt: bool) {
    let exists = rule_exists();
    let admin = exists && is_admin();
    let result = match decide(exists, admin, may_prompt) {
        Action::Nothing => return,
        Action::Delete => netsh(&delete_arguments()),
        Action::DeleteElevated => delete_elevated(),
    };
    match result {
        Ok(true) => log::info!("Removed the firewall rule {RULE_NAME:?}"),
        Ok(false) => {
            log::warn!("Left the firewall rule {RULE_NAME:?} in place (the prompt was declined)")
        }
        Err(error) => log::warn!("Could not remove the firewall rule {RULE_NAME:?}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_do_without_a_rule() {
        for admin in [false, true] {
            for prompt in [false, true] {
                assert_eq!(decide(false, admin, prompt), Action::Nothing);
            }
        }
    }

    #[test]
    fn administrators_delete_directly() {
        assert_eq!(decide(true, true, true), Action::Delete);
        assert_eq!(decide(true, true, false), Action::Delete);
    }

    #[test]
    fn interactive_users_get_one_prompt_and_silent_runs_none() {
        assert_eq!(decide(true, false, true), Action::DeleteElevated);
        assert_eq!(decide(true, false, false), Action::Delete);
    }

    #[test]
    fn the_elevated_run_counts_only_with_exit_code_zero() {
        assert!(elevated_outcome(true, Some(0)).unwrap());
        assert!(elevated_outcome(true, Some(1)).is_err());
        assert!(elevated_outcome(true, None).is_err());
        assert!(elevated_outcome(false, Some(0)).is_err());
    }

    #[test]
    fn commands_name_the_rule_the_app_creates() {
        assert_eq!(
            delete_arguments(),
            [
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                "name=Lanterna (trasmissione alla TV)"
            ]
        );
        assert_eq!(show_arguments()[2], "show");
        assert_eq!(
            delete_parameters(),
            "advfirewall firewall delete rule name=\"Lanterna (trasmissione alla TV)\""
        );
    }
}
