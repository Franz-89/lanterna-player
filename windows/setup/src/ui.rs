//! Interactive setup and uninstall. The page model is independent of Win32.

mod model;
mod shell;
mod view;
mod window;

use std::io;

use lanterna_kit::strings::{Key, Lang, choose_language, text_in};

use crate::cli::Args;
use crate::registry::{INNO_KEY, PRODUCT_KEY, UNINSTALL_KEY, Value};
use crate::{Engine, match_language, ownership, payload, win};

use model::{Mode, Page, Setup};

fn system_language(requested: Option<&str>) -> Lang {
    let requested = requested.and_then(match_language);
    choose_language(None, requested.map(Lang::code), &win::windows_languages()).0
}

fn interface_language(
    settings: Option<&str>,
    installer: Option<&str>,
    requested: Option<&str>,
    system: &[String],
) -> Lang {
    let installer = installer
        .and_then(match_language)
        .or_else(|| requested.and_then(match_language));
    choose_language(settings, installer.map(Lang::code), system).0
}

fn registry_language(engine: &Engine) -> io::Result<Option<String>> {
    Ok(match engine.registry.get(PRODUCT_KEY, "Language")? {
        Some(Value::String(tag)) => Some(tag),
        _ => None,
    })
}

fn installed_version(engine: &Engine) -> io::Result<Option<Option<String>>> {
    for key in [UNINSTALL_KEY, INNO_KEY] {
        if engine.registered_here(key)? {
            if let Some(Value::String(version)) = engine.registry.get(key, "DisplayVersion")?
                && !version.trim().is_empty()
            {
                return Ok(Some(Some(version)));
            }
            return Ok(Some(ownership::installed_version(
                &engine.paths.install_dir,
            )));
        }
    }
    let dir = &engine.paths.install_dir;
    Ok(dir
        .join(crate::PLAYER)
        .is_file()
        .then(|| ownership::installed_version(dir)))
}

/// Opens the setup window. The fixture build shows its welcome page but cannot install.
pub fn install(args: &Args, data: &'static [u8], fixture: bool) -> io::Result<()> {
    let mode = Mode::Install { data, fixture };
    let mut lang = system_language(args.language.as_deref());
    let mut prepare = || -> io::Result<_> {
        let engine = Engine::for_environment(args.test_root.as_deref(), args.dir.clone())?;
        let installed = installed_version(&engine)?;
        let settings = if installed.is_some() {
            engine.app_settings().unwrap_or_else(|error| {
                log::warn!("Could not read the app preferences: {error}");
                None
            })
        } else {
            None
        };
        let registry_lang = if installed.is_some() {
            registry_language(&engine)?
        } else {
            None
        };
        lang = interface_language(
            settings.as_ref().and_then(|s| s.ui_language.as_deref()),
            registry_lang.as_deref(),
            args.language.as_deref(),
            &win::windows_languages(),
        );
        let auto_update = settings.and_then(|s| s.auto_update).or_else(|| {
            match engine.registry.get(PRODUCT_KEY, "AutoUpdate") {
                Ok(Some(Value::Dword(value))) => Some(value != 0),
                Ok(_) => None,
                Err(error) => {
                    log::warn!("Could not read the automatic update preference: {error}");
                    None
                }
            }
        });
        let desktop =
            installed.is_some() && engine.paths.desktop_dir.join(crate::LINK).try_exists()?;
        let page = Page::welcome(payload::version(data)?, installed, desktop, auto_update);
        Ok((engine, page))
    };
    match prepare() {
        Ok((engine, page)) => show(args, mode, lang, page, Some(engine)),
        Err(error) => show(args, mode, lang, Page::error(error, true), None),
    }
}

/// Presents confirmation only in the process that can remove the installed executable.
pub fn uninstall(args: &Args) -> io::Result<()> {
    let mut lang = system_language(None);
    let mut prepare = || -> io::Result<_> {
        let engine = Engine::for_environment(args.test_root.as_deref(), args.dir.clone())?;
        let app = engine.app_language().unwrap_or_else(|error| {
            log::warn!("Could not read the app language: {error}");
            None
        });
        let installer = registry_language(&engine)?;
        lang = interface_language(
            app.as_deref(),
            installer.as_deref(),
            None,
            &win::windows_languages(),
        );
        if engine.prepare_uninstall(args.forwarded()?, args.wait_handle)? {
            Ok(Some(engine))
        } else {
            Ok(None)
        }
    };
    match prepare() {
        Ok(None) => Ok(()),
        Ok(Some(engine)) => show(
            args,
            Mode::Uninstall,
            lang,
            Page::Confirm { remove_data: false },
            Some(engine),
        ),
        Err(error) => show(args, Mode::Uninstall, lang, Page::error(error, true), None),
    }
}

fn show(args: &Args, mode: Mode, lang: Lang, page: Page, engine: Option<Engine>) -> io::Result<()> {
    if let Page::Error { error, .. } = &page {
        log::error!("{error}");
    }
    let path = crate::cli::resolved_log_path(args);
    let log = crate::normalize(&path).unwrap_or(path);
    if matches!(mode, Mode::Uninstall)
        && let Some(engine) = &engine
    {
        engine.leave_install_dir();
    }
    window::run(
        Setup::new(mode, lang, page),
        engine,
        args.test_root.is_some(),
        log,
    )
}

pub(crate) fn argument_error(uninstall: bool, error: io::Error) -> io::Result<()> {
    let mode = if uninstall {
        Mode::Uninstall
    } else {
        Mode::Install {
            data: &[],
            fixture: true,
        }
    };
    window::run(
        Setup::new(mode, system_language(None), Page::error(error, true)),
        None,
        false,
        Default::default(),
    )
}

fn message(lang: Lang, key: Key, value: &str) -> String {
    let template = text_in(lang, key);
    let Some((before, rest)) = template.split_once('{') else {
        return template.to_owned();
    };
    let Some((_, after)) = rest.split_once('}') else {
        return template.to_owned();
    };
    format!("{before}{value}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_and_uninstall_share_the_app_language_precedence() {
        let windows = ["ja-JP".into()];
        assert_eq!(
            interface_language(Some("ru"), Some("italian"), Some("de"), &windows),
            Lang::Ru
        );
        assert_eq!(
            interface_language(Some("invalid"), Some("italian"), Some("de"), &windows),
            Lang::It
        );
        assert_eq!(
            interface_language(None, None, Some("de"), &windows),
            Lang::De
        );
        assert_eq!(interface_language(None, None, None, &windows), Lang::Ja);
        assert_eq!(interface_language(None, None, None, &[]), Lang::En);
    }
}
