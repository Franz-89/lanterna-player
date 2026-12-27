use std::collections::HashSet;
use std::path::PathBuf;

use lanterna_core::convert::{
    Choice, Destination, Failure, Format, Group, Loss, Phase, Quality, Size, Summary, View, Warning,
};

use super::*;
use crate::panels::settings::settings_panel::panel_texts;

fn group(kind: Kind, format: Format) -> Group {
    Group {
        kind,
        count: 2,
        formats: Format::all_for(kind).to_vec(),
        choice: Choice {
            format,
            quality: Quality::High,
            // Custom, so that the steps and the line under the sizes are there too.
            size: Size::Custom(1600),
        },
        waiting: false,
        copied: 0,
    }
}

/// Every group with every format, a folder chosen that cannot take the files.
fn choosing() -> View {
    View {
        phase: Phase::Choosing,
        groups: vec![
            group(Kind::Audio, Format::Mp3),
            group(Kind::Picture, Format::Jpg),
            group(Kind::Video, Format::Mp4),
        ],
        destination: Destination::Folder(PathBuf::from("out")),
        warnings: vec![
            Warning {
                loss: Loss::Cover,
                files: 1,
            },
            Warning {
                loss: Loss::Chapters,
                files: 1,
            },
        ],
        can_start: false,
        ready: true,
        needs_folder: true,
        scanning: true,
    }
}

fn done() -> View {
    let failed = |name: &str| (PathBuf::from(name), Failure::Missing);
    View {
        phase: Phase::Done(Summary {
            made: vec![PathBuf::from("one.wav")],
            skipped: 1,
            not_smaller: 1,
            left: 1,
            failed: vec![failed("a.mp3"), failed("b.mp3")],
            ..Summary::default()
        }),
        ..choosing()
    }
}

fn panel(view: View) -> ConvertPanel {
    ConvertPanel::new(view, 420.0, 600.0, panel_texts())
}

#[test]
fn the_pane_holds_every_part_and_text_once_with_the_failures_in_a_list() {
    for view in [choosing(), done()] {
        let panel = panel(view);
        let children = pane_children(&panel);
        let failed = failures(&panel);
        assert_eq!(children.contains(&ElemId::ConvertList), !failed.is_empty());
        let lists = usize::from(!failed.is_empty());
        assert_eq!(
            children.len(),
            panel.parts().len() - failed.len() + lists + panel.blocks().len()
        );
        for (i, child) in children.iter().enumerate() {
            assert!(!children[i + 1..].contains(child), "{child:?}");
        }
        assert_eq!(children[0], ElemId::ConvertPart(Part::Close));
    }
}

#[test]
fn every_part_and_text_has_its_own_number_and_name() {
    let (mut codes, mut names) = (HashSet::new(), HashSet::new());
    let mut seen = HashSet::new();
    for view in [choosing(), done()] {
        let panel = panel(view);
        for part in panel.parts().iter().map(|p| p.part) {
            if seen.insert(format!("{part:?}")) {
                assert!(codes.insert(part_code(part)), "{part:?}");
                assert!(names.insert(part_id(part)), "{part:?}");
            }
        }
        // Texts are numbered apart from the parts.
        let mut block_codes = HashSet::new();
        for block in panel.blocks() {
            assert!(block_codes.insert(block_code(block.id)), "{:?}", block.id);
            assert!(block_id(block.id).starts_with("ConvertText"));
        }
    }
    assert!(codes.len() > 20);
}

#[test]
fn a_warning_and_a_loss_never_share_a_number() {
    // The last one there is, so that its number is the highest.
    let last = block_code(BlockId::Warning(Loss::Damaged));
    assert!(last < block_code(BlockId::Lost(Loss::Cover)));
    assert!(block_code(BlockId::Quality(Kind::Video)) < block_code(BlockId::Warning(Loss::Cover)));
}
