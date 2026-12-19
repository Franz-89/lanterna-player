//! Which playback commands a menu offers for the state of the player, and the fixed choices of its submenus.
//! The apps build their own menus (native widgets, labels, shortcuts); only the rules are shared.

/// Speeds the Speed submenu offers.
pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// The rotations of the Rotate submenu, in degrees clockwise.
pub const ROTATIONS: [u32; 4] = [0, 90, 180, 270];

/// What the menu rules need to know about the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandContext {
    /// A file is open.
    pub has_media: bool,
    /// The open file is an audio file: the features that need a picture are off.
    pub audio_file: bool,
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
    /// There is a picture: aspect ratio, 360 mode, Picture-in-Picture and screenshot apply.
    pub video: bool,
    /// Flat, settled video: fill screen and rotation apply (a sphere has its own view, and a file that
    /// is still loading has nothing to turn yet).
    pub flat_video: bool,
    /// The playlist can be shuffled.
    pub shuffle: bool,
    /// The playlist can be opened.
    pub playlist: bool,
}

/// The commands available for `context`.
pub fn capabilities(context: &CommandContext) -> CommandCapabilities {
    let c = context;
    let video = c.has_media && !c.audio_file;
    CommandCapabilities {
        video,
        flat_video: video && !c.is_360 && !c.loading,
        shuffle: c.has_media && !c.loading && c.playlist_count > 1,
        playlist: c.has_media && !c.loading && c.playlist_count > 0 && !c.pip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> CommandContext {
        CommandContext {
            has_media: true,
            playlist_count: 3,
            ..CommandContext::default()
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

    #[test]
    fn video_needs_a_picture() {
        assert!(capabilities(&ctx()).video);
        assert!(
            !capabilities(&CommandContext {
                audio_file: true,
                ..ctx()
            })
            .video
        );
    }

    #[test]
    fn flat_video_excludes_spheres_audio_and_loading() {
        assert!(capabilities(&ctx()).flat_video);
        assert!(
            !capabilities(&CommandContext {
                is_360: true,
                ..ctx()
            })
            .flat_video
        );
        assert!(
            !capabilities(&CommandContext {
                audio_file: true,
                ..ctx()
            })
            .flat_video
        );
        assert!(
            !capabilities(&CommandContext {
                loading: true,
                ..ctx()
            })
            .flat_video
        );
        // A sphere is still a video.
        assert!(
            capabilities(&CommandContext {
                is_360: true,
                ..ctx()
            })
            .video
        );
        assert!(
            capabilities(&CommandContext {
                loading: true,
                ..ctx()
            })
            .video
        );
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
