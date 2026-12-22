//! The sleep timer and intro marking submenus.

use super::*;

/// The choices of the "Sleep timer" submenu: what to wait for, then what to do at the end. An
/// action the system says it cannot do is not offered.
pub(crate) fn sleep_entries(sleep: &SleepMenu) -> Vec<Entry> {
    let mut items: Vec<Entry> = lanterna_core::media::sleep::LADDER
        .iter()
        .map(|setting| {
            radio(
                Action::SleepSetting(*setting),
                crate::series::sleep::setting_label(*setting),
                sleep.setting == *setting,
            )
        })
        .collect();
    items.push(Entry::Separator);
    items.extend(
        SleepAction::ALL
            .into_iter()
            .filter(|action| match action {
                SleepAction::Suspend => sleep.can_suspend,
                SleepAction::Shutdown => sleep.can_shutdown,
                SleepAction::Pause | SleepAction::Close => true,
            })
            .map(|action| {
                radio(
                    Action::SleepAction(action),
                    crate::series::sleep::action_label(action),
                    sleep.action == action,
                )
            }),
    );
    items
}

/// The "Series intro" submenu: mark where the opening starts and ends, or forget it.
pub(super) fn intro_submenu(intro: &IntroMenu) -> Entry {
    let start = plain(
        Action::MarkIntroStart,
        menu_keys(i18n::text(Key::IntroMarkStart), &[Command::MarkIntro]),
        intro.can_mark,
        None,
    );
    let end_label = match intro.start_at {
        Some(at) => i18n::text_with(
            Key::IntroMarkEndFrom,
            &[(
                "time",
                &lanterna_core::common::time_format::format_clock(at),
            )],
        ),
        None => i18n::text(Key::IntroMarkEnd).to_string(),
    };
    let end = plain(
        Action::MarkIntroEnd,
        end_label,
        intro.can_mark && intro.start_at.is_some(),
        None,
    );
    let forget = plain(
        Action::ClearIntro,
        i18n::text(Key::IntroForget),
        intro.has_mark,
        None,
    );
    Entry::Submenu {
        label: i18n::text(Key::MenuIntro).to_string(),
        enabled: true,
        items: vec![start, end, Entry::Separator, forget],
    }
}

/// The "Sleep timer" submenu; while the timer runs its label says how long is left.
pub(super) fn sleep_submenu(sleep: &SleepMenu) -> Entry {
    let title = i18n::text(Key::MenuSleepTimer);
    let label = if sleep.setting == SleepSetting::Off {
        menu_keys(title, &[Command::CycleSleepTimer])
    } else {
        let state = crate::series::sleep::setting_text(sleep.setting, sleep.minutes_left);
        menu_keys(
            &i18n::text_with(Key::MenuSleepTimerOn, &[("value", &state)]),
            &[Command::CycleSleepTimer],
        )
    };
    Entry::Submenu {
        label,
        enabled: true,
        items: sleep_entries(sleep),
    }
}
