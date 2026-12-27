//! What each phase of the panel shows, section by section.

use super::*;

impl Page<'_> {
    pub(super) fn choosing(&mut self, view: &View) {
        let add = [
            (Part::AddFiles, "convert_add_files"),
            (Part::AddFolder, "convert_add_folder"),
        ];
        let add = add.map(|(part, id)| (part, self.text(id), self.text(id)));
        self.row(add.to_vec(), GAP);
        self.y += SECTION_GAP;
        if view.groups.is_empty() {
            let empty = self.text(if view.scanning {
                "convert_preparing"
            } else {
                "convert_empty"
            });
            self.note(BlockId::Empty, BlockKind::Note, empty);
            self.y += SECTION_GAP;
        }
        for group in &view.groups {
            self.group(group, view.ready);
            self.y += SECTION_GAP;
        }
        self.destination(&view.destination, view.needs_folder);
        self.losses(&view.warnings, BlockId::Warning);
        self.y += SECTION_GAP;
        // A greyed Convert says why.
        if view.scanning && !view.groups.is_empty() {
            let text = self.text("convert_preparing");
            self.note(BlockId::Preparing, BlockKind::Note, text);
        }
        if let Some(convert) = self.button(Part::Convert, "convert_start") {
            convert.enabled = view.ready && view.can_start;
            convert.primary = !view.needs_folder;
        }
    }

    fn group(&mut self, group: &Group, ready: bool) {
        let id = match group.kind {
            Kind::Audio => "convert_audio",
            Kind::Picture => "convert_pictures",
            Kind::Video => "convert_videos",
        };
        let heading = self.counted(id, group.count);
        self.block(
            BlockId::Group(group.kind),
            BlockKind::Heading,
            HEADING_H,
            heading.clone(),
        );
        if !ready || group.waiting {
            let text = self.text("convert_preparing");
            self.note(BlockId::GroupNote(group.kind), BlockKind::Note, text);
            return;
        }
        if group.formats.is_empty() {
            let text = self.text("convert_nothing_to_write");
            self.note(BlockId::GroupNote(group.kind), BlockKind::Note, text);
            return;
        }
        // The audio formats of a video give only its sound.
        let audio = Format::all_for(Kind::Audio);
        let sound = |format: &Format| group.kind == Kind::Video && audio.contains(format);
        let (only_sound, rest): (Vec<_>, Vec<_>) = group
            .formats
            .iter()
            .copied()
            .enumerate()
            .partition(|(_, format)| sound(format));
        self.formats(group, &rest, &[&heading]);
        if !only_sound.is_empty() {
            let label = self.text("convert_sound_only");
            let id = BlockId::SoundOnly(group.kind);
            self.block(id, BlockKind::Line, LINE_H, label.clone());
            self.formats(group, &only_sound, &[&heading, &label]);
        }
        if group.choice.format.has_quality(group.kind) {
            self.quality(group, &heading);
        }
        if group.choice.format.has_size(group.kind) {
            self.size(group, &heading);
        }
        if group.copied > 0 {
            let text = self.counted("convert_copied", group.copied);
            self.note(BlockId::Copied, BlockKind::Note, text);
        }
    }

    fn quality(&mut self, group: &Group, heading: &str) {
        let label = self.text("convert_quality");
        let id = BlockId::Quality(group.kind);
        self.block(id, BlockKind::Line, LINE_H, label.clone());
        let buttons = QUALITIES
            .iter()
            .enumerate()
            .map(|(i, &(_, id))| {
                let text = self.text(id);
                let name = self.spoken(&[heading, &label, &text]);
                (Part::Quality(group.kind, i), text, name)
            })
            .collect();
        let row = self.row(buttons, 0.0);
        let side_by_side = row.windows(2).all(|two| two[0].rect.y == two[1].rect.y);
        for (part, (quality, _)) in row.iter_mut().zip(QUALITIES) {
            part.selected = Some(group.choice.quality == quality);
            part.joined = side_by_side;
        }
    }

    /// The sizes, and under them the longest side they give, between the steps of Custom.
    fn size(&mut self, group: &Group, heading: &str) {
        let (kind, size) = (group.kind, group.choice.size);
        let label = self.text("convert_size");
        let id = BlockId::Size(kind);
        self.block(id, BlockKind::Line, LINE_H, label.clone());
        let mut texts: Vec<String> = SIZES.iter().map(|&size| self.size_text(size)).collect();
        texts.push(self.text("convert_size_custom"));
        let chosen = SIZES.iter().position(|&s| s == size).unwrap_or(SIZES.len());
        // As the formats, in fewer columns when a word needs more room.
        let widest = texts
            .iter()
            .map(|text| self.button_width(text))
            .fold(FORMAT_MIN_W, f32::max);
        let columns = self.columns(widest);
        self.grid(FORMAT_H, columns, texts.len(), |page, i, rect| {
            let text = texts[i].clone();
            let name = page.spoken(&[heading, &label, &text]);
            if let Some(part) = page.push(Part::Size(kind, i), rect, text, name) {
                part.selected = Some(i == chosen);
            }
        });
        let Some(longest) = size.longest() else {
            return;
        };
        let line = self.longest_text(longest);
        let id = BlockId::SizeLongest(kind);
        if !matches!(size, Size::Custom(_)) {
            self.line_or_note(id, line);
            return;
        }
        let steps = [
            (false, "−", "convert_size_smaller"),
            (true, "+", "convert_size_larger"),
        ];
        let steps = steps.map(|(larger, text, what)| {
            let to = step(size, larger);
            // At an end of the list there is no side to lead to: the one of now is said.
            let side = self.longest_text(to.and_then(Size::longest).unwrap_or(longest));
            let what = self.text(what);
            let name = self.spoken(&[heading, &label, &what, &side]);
            (Part::SizeStep(kind, larger), text, name, to.is_some())
        });
        // The line stands between the two buttons; when it is too long for that, above them.
        let between = self.width - 2.0 * (SETTINGS_CONTROL_H + GAP);
        let beside = self.line_fits(&line, between);
        let w = if beside {
            SETTINGS_CONTROL_H
        } else {
            self.line_or_note(id, line.clone());
            ((self.width - GAP) / 2.0).max(0.0)
        };
        let y = self.y;
        for (x, (part, text, name, enabled)) in [SETTINGS_PAD, SETTINGS_PAD + self.width - w]
            .into_iter()
            .zip(steps)
        {
            let rect = Rect::new(x, y, w, SETTINGS_CONTROL_H);
            if let Some(part) = self.push(part, rect, text.to_owned(), name) {
                part.enabled = enabled;
            }
        }
        if beside {
            let x = SETTINGS_PAD + SETTINGS_CONTROL_H + GAP;
            self.blocks.push(Block {
                id,
                kind: BlockKind::Line,
                rect: Rect::new(x, y, between, SETTINGS_CONTROL_H),
                text: line,
            });
        }
        self.y += SETTINGS_CONTROL_H + GAP;
    }

    /// What is written on the button of a fixed size.
    fn size_text(&self, size: Size) -> String {
        match size {
            Size::Original => self.text("convert_size_original"),
            Size::Uhd => "4K".to_owned(),
            Size::FullHd => "1080p".to_owned(),
            Size::Hd => "720p".to_owned(),
            Size::Custom(_) => self.text("convert_size_custom"),
        }
    }

    fn longest_text(&self, longest: u32) -> String {
        self.counted("convert_size_longest", longest as usize)
    }

    /// A line for each loss. Two that are said with the same words are one line, of the files of
    /// both: no file has both, as one is of songs and videos and the other of pictures.
    fn losses(&mut self, losses: &[Warning], id: fn(Loss) -> BlockId) {
        let mut lines: Vec<(Loss, String, usize)> = Vec::new();
        for &Warning { loss, files } in losses {
            let words = self.text(loss_id(loss));
            match lines.iter_mut().find(|(_, said, _)| *said == words) {
                Some((.., sum)) => *sum += files,
                None => lines.push((loss, words, files)),
            }
        }
        for (loss, _, files) in lines {
            let text = self.counted(loss_id(loss), files);
            self.note(id(loss), BlockKind::Warning, text);
        }
    }

    /// The buttons of some formats of a group, each with its place in the group.
    fn formats(&mut self, group: &Group, formats: &[(usize, Format)], groups: &[&str]) {
        let columns = self.columns(FORMAT_MIN_W);
        self.grid(FORMAT_H, columns, formats.len(), |page, at, rect| {
            let (i, format) = formats[at];
            let name = page.spoken(&[groups, &[format.label()]].concat());
            let part = Part::Format(group.kind, i);
            if let Some(part) = page.push(part, rect, format.label().to_owned(), name) {
                part.selected = Some(group.choice.format == format);
            }
        });
    }

    fn destination(&mut self, destination: &Destination, needs_folder: bool) {
        let label = self.text("convert_save_in");
        self.block(
            BlockId::SaveIn,
            BlockKind::Heading,
            HEADING_H,
            label.clone(),
        );
        let folder = match destination {
            Destination::Beside => None,
            Destination::Folder(folder) => Some(shown_folder(folder)),
        };
        let beside = self.text("convert_beside");
        let name = self.spoken(&[&label, &beside]);
        let rect = self.take(SETTINGS_CONTROL_H);
        if let Some(part) = self.push(Part::Beside, rect, beside, name) {
            part.selected = Some(folder.is_none());
        }
        self.y += GAP;
        let choose = self.text("convert_choose_folder");
        let mut names = vec![label.as_str(), choose.as_str()];
        names.extend(folder.as_deref());
        let name = self.spoken(&names);
        let rect = self.take(SETTINGS_CONTROL_H);
        if let Some(part) = self.push(Part::ChooseFolder, rect, choose, name) {
            part.selected = Some(folder.is_some());
            part.primary = needs_folder;
        }
        self.y += GAP;
        if let Some(folder) = folder {
            self.block(BlockId::Folder, BlockKind::Path, NOTE_MIN_H, folder);
        }
        if needs_folder {
            let text = self.text("convert_cannot_write");
            self.note(BlockId::CannotWrite, BlockKind::Warning, text);
        }
    }

    pub(super) fn running(&mut self, progress: &Progress) {
        let values = [
            ("done", progress.done.to_string()),
            ("total", progress.total.to_string()),
        ];
        let values = values.each_ref().map(|(k, v)| (*k, v.as_str()));
        let text = fill(&self.texts.text, "convert_progress", &values);
        self.block(BlockId::Count, BlockKind::Line, LINE_H, text.clone());
        self.y += GAP;
        let bar = BlockKind::Progress(progress.share);
        self.block(BlockId::Progress, bar, BAR_H, text);
        self.y += GAP;
        let current = progress
            .current
            .as_deref()
            .map_or_else(String::new, name_of);
        self.block(BlockId::Current, BlockKind::Line, NOTE_MIN_H, current);
        self.y += SECTION_GAP;
        self.button(Part::Cancel, "setup_cancel");
    }

    /// The buttons come before the list of failures, which may be long.
    pub(super) fn done(&mut self, summary: &Summary, needs_folder: bool) {
        let full = summary.failed.iter().any(|(_, f)| *f == Failure::DiskFull);
        if full {
            let text = self.text("convert_disk_full");
            self.note(BlockId::DiskFull, BlockKind::Warning, text);
        }
        let made = self.counted("convert_done", summary.made.len());
        self.note(BlockId::Made, BlockKind::Note, made);
        for (what, id, count) in [
            (BlockId::Skipped, "convert_skipped", summary.skipped),
            (
                BlockId::NotSmaller,
                "convert_not_smaller",
                summary.not_smaller,
            ),
            (
                BlockId::WithoutCard,
                "convert_without_card",
                summary.without_card,
            ),
            (BlockId::Left, "convert_left", summary.left),
        ] {
            if count > 0 {
                let text = self.counted(id, count);
                self.note(what, BlockKind::Note, text);
            }
        }
        // What was warned of before the start, and what only the batch found out.
        let mut lost = Vec::new();
        for &(_, loss) in &summary.lost {
            Warning::count(&mut lost, loss);
        }
        self.losses(&lost, BlockId::Lost);
        self.y += SECTION_GAP;
        if needs_folder {
            let text = self.text("convert_cannot_write");
            self.note(BlockId::CannotWrite, BlockKind::Warning, text);
            if let Some(choose) = self.button(Part::ChooseFolder, "convert_choose_folder") {
                choose.primary = true;
            }
        }
        if !summary.made.is_empty()
            && let Some(show) = self.button(Part::ShowFolder, "convert_show_folder")
        {
            show.primary = !needs_folder;
        }
        self.button(Part::Again, "convert_again");
        if summary.failed.is_empty() {
            return;
        }
        self.y += SECTION_GAP;
        let heading = self.counted("convert_failed", summary.failed.len());
        let id = BlockId::FailedHeading;
        self.block(id, BlockKind::Heading, HEADING_H, heading);
        for (i, (path, failure)) in summary.failed.iter().take(FAILURES_SHOWN).enumerate() {
            let file = name_of(path);
            // A full disk has been said once, above.
            let reason = match failure {
                Failure::DiskFull => String::new(),
                _ => self.text(failure_id(failure)),
            };
            let (h, name) = if reason.is_empty() {
                let full = self.text(failure_id(failure));
                (LINE_H, self.spoken(&[&file, &full]))
            } else {
                let h = LINE_H + self.measure(&reason);
                (h, self.spoken(&[&file, &reason]))
            };
            let rect = self.take(h);
            if let Some(part) = self.push(Part::Failure(i), rect, file, name) {
                part.detail = reason;
            }
            self.y += GAP;
        }
        if let Some(more) = summary.failed.len().checked_sub(FAILURES_SHOWN)
            && more > 0
        {
            let text = self.counted("convert_more", more);
            self.note(BlockId::More, BlockKind::Note, text);
        }
    }
}

/// A folder as the user knows it. One that the document portal of Linux lends to the Flatpak has a
/// path of the portal (`/run/user/1000/doc/<id>/Music`): only what follows the id means something.
pub(super) fn shown_folder(folder: &Path) -> String {
    let lent = folder.strip_prefix("/run/flatpak/doc").ok().or_else(|| {
        let mut parts = folder.strip_prefix("/run/user").ok()?.components();
        parts.next()?;
        parts.as_path().strip_prefix("doc").ok()
    });
    let name = lent.map(|inside| inside.components().skip(1).collect::<PathBuf>());
    match name {
        Some(name) if !name.as_os_str().is_empty() => name.display().to_string(),
        _ => folder.display().to_string(),
    }
}
