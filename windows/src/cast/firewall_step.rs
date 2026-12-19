//! What to do about the firewall before the first cast.

use super::firewall::FirewallStatus;

/// What to do about the firewall before the TV can read from Lanterna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirewallStep {
    /// Go on (allowed, or the state is unknown: the connection watchdog catches a block).
    Proceed,
    /// Explain, then ask Windows to add the rule (one UAC prompt).
    AskThenAllow,
    /// The network is public: the rule does not apply. Warn and offer the network settings; do not start.
    WarnPublic,
}

pub fn firewall_step(status: &FirewallStatus) -> FirewallStep {
    match status {
        FirewallStatus::Allowed | FirewallStatus::Unknown(_) => FirewallStep::Proceed,
        FirewallStatus::NotAllowed => FirewallStep::AskThenAllow,
        FirewallStatus::PublicNetwork => FirewallStep::WarnPublic,
    }
}

/// What came out of asking Windows for the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowOutcome {
    Proceed,
    /// The user declined the Windows prompt.
    Declined,
    /// The rule could not be added.
    Failed,
}

pub fn allow_outcome<E>(result: &Result<bool, E>) -> AllowOutcome {
    match result {
        Ok(true) => AllowOutcome::Proceed,
        Ok(false) => AllowOutcome::Declined,
        Err(_) => AllowOutcome::Failed,
    }
}

/// What the status read right after the rule was added says: a rule that still leaves the TV
/// blocked (a block rule of the same program outranks an allow rule) is a failure, not a go-ahead.
pub fn allowed_after_prompt(status: &FirewallStatus) -> AllowOutcome {
    match status {
        FirewallStatus::Allowed | FirewallStatus::Unknown(_) => AllowOutcome::Proceed,
        FirewallStatus::NotAllowed | FirewallStatus::PublicNetwork => AllowOutcome::Failed,
    }
}
