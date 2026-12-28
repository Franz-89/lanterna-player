use clap::Parser;
use lanterna_core::convert::{Format, Quality, Size};

use super::{Cli, Command, TextFormat};

fn parse(line: &str) -> Command {
    Cli::try_parse_from(line.split(' ')).unwrap().command
}

#[test]
fn convert_has_the_defaults_of_the_app() {
    let Command::Convert(args) = parse("lanterna convert a b --to JPG") else {
        panic!("not convert")
    };
    assert_eq!(args.files.len(), 2);
    assert_eq!(args.to, Format::Jpg);
    assert_eq!(args.quality, Quality::High);
    assert_eq!(args.size, Size::Original);
    assert_eq!(args.out, None);
}

#[test]
fn sizes_are_names_or_steps() {
    for (given, size) in [
        ("original", Size::Original),
        ("4K", Size::Uhd),
        ("1080p", Size::FullHd),
        ("720p", Size::Hd),
        ("1600", Size::Custom(1600)),
    ] {
        let Command::Convert(args) = parse(&format!("lanterna convert a --to png --size {given}"))
        else {
            panic!("not convert")
        };
        assert_eq!(args.size, size, "{given}");
    }
}

#[test]
fn a_size_between_two_steps_gives_both() {
    let said = |given: &str| super::size(given).unwrap_err();
    assert!(said("1000").ends_with("800 or 1024"), "{}", said("1000"));
    assert!(said("10").ends_with("320 or 480"), "{}", said("10"));
    assert!(said("9000").ends_with("5120 or 7680"), "{}", said("9000"));
}

#[test]
fn languages_are_the_codes_core_knows() {
    let Command::Transcribe(args) =
        parse("lanterna transcribe a --language ITA --translate pt --track 3")
    else {
        panic!("not transcribe")
    };
    assert_eq!(args.speech.language.as_deref(), Some("it"));
    assert_eq!(args.speech.translate, Some("pt-BR"));
    assert_eq!(args.speech.track, Some(3));
    assert_eq!(args.format, TextFormat::Txt);
    // Whisper knows more languages than have a name in the app.
    for (given, code) in [("ca", "ca"), ("cat", "ca"), ("cym", "cy")] {
        let line = format!("lanterna transcribe a --language {given}");
        let Command::Transcribe(args) = parse(&line) else {
            panic!("not transcribe")
        };
        assert_eq!(args.speech.language.as_deref(), Some(code), "{given}");
    }
}

#[test]
fn the_common_options_go_with_every_command() {
    for line in [
        "lanterna convert a --to mp3",
        "lanterna info a",
        "lanterna subtitles a",
        "lanterna transcribe a",
    ] {
        let command = parse(&format!("{line} --json --quiet --yes --profile-dir p"));
        let common = command.common();
        assert!(common.json && common.quiet && common.yes, "{line}");
        assert_eq!(common.profile_dir.as_deref(), Some("p".as_ref()));
    }
}
