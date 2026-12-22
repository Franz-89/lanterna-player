//! Which playback commands a menu offers for the state of the player, and the fixed choices of its submenus.
//! The apps build their own menus (native widgets, labels, shortcuts); only the rules are shared.

use crate::media::profile::MediaProfile;

/// Speeds the Speed submenu offers.
pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// The rotations of the Rotate submenu, in degrees clockwise.
pub const ROTATIONS: [u32; 4] = [0, 90, 180, 270];

/// What the menu rules need to know about the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandContext {
    /// A file is open.
    pub has_media: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    /// The video is shown as a sphere.
    pub is_360: bool,
    /// A file is being loaded.
    pub loading: bool,
    /// The window is the small Picture-in-Picture one.
    pub pip: bool,
    /// Files in the playlist.
    pub playlist_count: usize,
}

/// Which commands are available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandCapabilities {
    /// Subtitle tracks and files apply.
    pub subtitles: bool,
    /// The aspect ratio can be changed.
    pub aspect: bool,
    /// The 360 view can be chosen.
    pub view360: bool,
    /// Picture-in-Picture is available.
    pub pip: bool,
    /// The picture can be saved.
    pub screenshot: bool,
    /// The picture can fill the screen: flat and settled only (a sphere has its own view, and a file that is
    /// still loading has nothing to crop yet).
    pub fill_screen: bool,
    /// The picture can be turned: flat and settled only.
    pub rotate: bool,
    /// A log recording can be converted to Rec.709: video only.
    pub log_colors: bool,
    /// The playlist can be shuffled.
    pub shuffle: bool,
    /// The playlist can be opened.
    pub playlist: bool,
}

/// The commands available for `context`.
pub fn capabilities(context: &CommandContext) -> CommandCapabilities {
    let c = context;
    let p = c.profile;
    let flat = c.has_media && !c.is_360 && !c.loading;
    CommandCapabilities {
        subtitles: c.has_media && p.subtitles,
        aspect: c.has_media && p.aspect,
        view360: c.has_media && p.view360,
        pip: c.has_media && p.pip,
        screenshot: c.has_media && p.screenshot,
        fill_screen: flat && p.fill_screen,
        rotate: flat && p.rotate,
        log_colors: c.has_media && !c.loading && p.log_colors,
        shuffle: c.has_media && !c.loading && c.playlist_count > 1,
        playlist: c.has_media && !c.loading && c.playlist_count > 0 && !c.pip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::formats::MediaKind;

    fn ctx() -> CommandContext {
        CommandContext {
            has_media: true,
            playlist_count: 3,
            ..CommandContext::default()
        }
    }

    #[test]
    fn log_colours_are_for_video_only() {
        let mut c = ctx();
        c.profile = MediaProfile::for_kind(MediaKind::Video);
        assert!(capabilities(&c).log_colors);
        c.is_360 = true;
        assert!(capabilities(&c).log_colors, "a sphere takes them too");
        c.loading = true;
        assert!(!capabilities(&c).log_colors);
        for kind in [MediaKind::Audio, MediaKind::Image] {
            let c = CommandContext {
                profile: MediaProfile::for_kind(kind),
                ..ctx()
            };
            assert!(!capabilities(&c).log_colors, "{kind:?}");
        }
    }

    #[test]
    fn nothing_is_available_without_a_file() {
        let none = capabilities(&CommandContext {
            playlist_count: 5,
            ..CommandContext::default()
        });
        assert_eq!(none, CommandCapabilities::default());
    }

    fn picture_commands(c: &CommandContext) -> [bool; 5] {
        let can = capabilities(c);
        [
            can.subtitles,
            can.aspect,
            can.view360,
            can.pip,
            can.screenshot,
        ]
    }

    fn flat_commands(c: &CommandContext) -> [bool; 2] {
        let can = capabilities(c);
        [can.fill_screen, can.rotate]
    }

    #[test]
    fn the_profile_decides_the_picture_commands() {
        let audio = CommandContext {
            profile: MediaProfile::for_kind(MediaKind::Audio),
            ..ctx()
        };
        assert_eq!(picture_commands(&ctx()), [true; 5]);
        assert_eq!(picture_commands(&audio), [false; 5]);
        assert_eq!(flat_commands(&audio), [false; 2]);
    }

    #[test]
    fn crop_and_rotation_need_a_flat_settled_picture() {
        let sphere = CommandContext {
            is_360: true,
            ..ctx()
        };
        let loading = CommandContext {
            loading: true,
            ..ctx()
        };
        assert_eq!(flat_commands(&ctx()), [true; 2]);
        for c in [sphere, loading] {
            assert_eq!(flat_commands(&c), [false; 2]);
            // The other picture commands do not depend on it.
            assert_eq!(picture_commands(&c), [true; 5]);
        }
    }

    #[test]
    fn shuffle_needs_two_files_and_a_settled_player() {
        assert!(capabilities(&ctx()).shuffle);
        assert!(
            !capabilities(&CommandContext {
                playlist_count: 1,
                ..ctx()
            })
            .shuffle
        );
        assert!(
            !capabilities(&CommandContext {
                loading: true,
                ..ctx()
            })
            .shuffle
        );
        assert!(capabilities(&CommandContext { pip: true, ..ctx() }).shuffle);
    }

    #[test]
    fn the_playlist_needs_a_file_in_it_and_not_pip() {
        assert!(
            capabilities(&CommandContext {
                playlist_count: 1,
                ..ctx()
            })
            .playlist
        );
        assert!(
            !capabilities(&CommandContext {
                playlist_count: 0,
                ..ctx()
            })
            .playlist
        );
        assert!(!capabilities(&CommandContext { pip: true, ..ctx() }).playlist);
        assert!(
            !capabilities(&CommandContext {
                loading: true,
                ..ctx()
            })
            .playlist
        );
    }

    #[test]
    fn the_fixed_choices_keep_their_order() {
        assert_eq!(SPEEDS, [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]);
        assert_eq!(ROTATIONS, [0, 90, 180, 270]);
    }
}
