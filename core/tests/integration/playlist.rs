//! Folder navigation and explicit playlists.

use std::path::PathBuf;

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::common::poll::poll_until;
use crate::support::*;
use lanterna_core::library::playlist::can_step;
use lanterna_core::media::file_end::{FileEnd, FileEndFacts, decide_file_end};

/// Copies the sample under each episode name into a fresh folder (kept alive by the returned guard).
fn copy_episode_samples<const N: usize>(names: [&str; N]) -> (tempfile::TempDir, [PathBuf; N]) {
    let dir = tempfile::tempdir().unwrap();
    let paths = names.map(|name| dir.path().join(name));
    for path in &paths {
        std::fs::copy(sample("multi-audio-subs.mkv", true), path).unwrap();
    }
    (dir, paths)
}

#[test]
fn folder_navigation_walks_natural_order() {
    run_mpv(120, |dll| {
        let (_dir, [ep2, _ep10]) = copy_episode_samples(["ep2.mkv", "ep10.mkv"]);
        let f = start(&dll, |_| {});
        f.player.open(&ep2).unwrap();
        wait_for(20, "ep2 loaded", || f.rec.loaded.lock().unwrap().len() == 1);
        assert!(!f.player.previous_in_folder().unwrap());
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep10 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep10.mkv"));
        assert!(!f.player.next_in_folder().unwrap());
        assert!(f.player.previous_in_folder().unwrap());
        wait_for(20, "back to ep2", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        f.player.shutdown();
    });
}

#[test]
fn explicit_playlist_replaces_folder_order_and_can_repeat() {
    run_mpv(90, |dll| {
        let (_dir, paths) = copy_episode_samples(["ep1.mkv", "ep2.mkv", "ep10.mkv"]);
        let f = start(&dll, |_| {});
        f.player.set_repeat(lanterna_core::Repeat::Folder).unwrap();
        f.player.open_files([&paths[2], &paths[0]]).unwrap();
        wait_for(20, "ep10 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        assert!(f.rec.loaded.lock().unwrap()[0].path.ends_with("ep10.mkv"));
        assert_eq!(f.player.folder_position(), Some((0, 2)));
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep1 loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep1.mkv"));
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep10 loaded again", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        assert!(f.rec.loaded.lock().unwrap()[2].path.ends_with("ep10.mkv"));
        f.player.shutdown();
    });
}

#[test]
fn playlist_jump_keeps_playback_order_and_ignores_a_stale_row() {
    run_mpv(60, |dll| {
        let (_dir, paths) = copy_episode_samples(["ep1.mkv", "ep2.mkv", "ep10.mkv"]);
        let f = start(&dll, |_| {});
        f.player
            .open_files([&paths[2], &paths[0], &paths[1]])
            .unwrap();
        wait_for(20, "first playlist file loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        assert!(!f.player.play_playlist_item(2, &paths[0]).unwrap());
        assert!(f.player.play_playlist_item(2, &paths[1]).unwrap());
        wait_for(20, "selected playlist file loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep2.mkv"));
        let list = f.player.playlist().unwrap();
        assert_eq!(list.index(), 2);
        assert_eq!(
            list.items(),
            [paths[2].clone(), paths[0].clone(), paths[1].clone()]
        );
        f.player.set_shuffle(true).unwrap();
        let shuffled = f.player.playlist().unwrap();
        assert_eq!(shuffled.index(), 0);
        assert_eq!(shuffled.current(), Some(paths[1].as_path()));
    });
}

const EPISODE_1: &str = "series/Some Show - S01E01 - Pilot.mkv";
const EPISODE_2: &str = "series/Some Show - S01E02 - Second.mkv";
const EPISODE_10: &str = "series/Some Show - S01E10 - Tenth.mkv";

#[test]
fn episode_samples_open_in_season_order_with_their_skippable_chapters() {
    if ![EPISODE_1, EPISODE_2, EPISODE_10]
        .iter()
        .all(|name| sample_or_skip(name, true))
    {
        return;
    }
    run_mpv(120, |dll| {
        let f = start(&dll, |_| {});
        f.player.open(&sample(EPISODE_1, true)).unwrap();
        wait_for(20, "episode 1 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        let segments = lanterna_core::media::chapters::skip_segments(&info.chapters, info.duration);
        let kinds: Vec<_> = segments.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                lanterna_core::media::chapters::ChapterKind::Recap,
                lanterna_core::media::chapters::ChapterKind::Intro,
                lanterna_core::media::chapters::ChapterKind::Credits,
            ]
        );
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "episode 2 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        let second = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(second.path.ends_with("S01E02 - Second.mkv"));
        assert!(
            lanterna_core::media::chapters::skip_segments(&second.chapters, second.duration)
                .is_empty()
        );
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "episode 10 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        assert!(
            f.rec.loaded.lock().unwrap()[2]
                .path
                .ends_with("S01E10 - Tenth.mkv")
        );
        f.player.shutdown();
    });
}

/// One-second recordings under these names; a name that starts with "broken" is no recording at all.
fn short_clips<const N: usize>(names: [&str; N]) -> (tempfile::TempDir, [PathBuf; N]) {
    let dir = tempfile::tempdir().unwrap();
    let paths = names.map(|name| dir.path().join(name));
    for (path, name) in paths.iter().zip(names) {
        let broken = name.starts_with("broken");
        let bytes = if broken { b"nothing".to_vec() } else { wav(1) };
        std::fs::write(path, bytes).unwrap();
    }
    (dir, paths)
}

/// The names of the files that have loaded, in order.
fn played(f: &Fixture) -> Vec<String> {
    let loaded = f.rec.loaded.lock().unwrap();
    let name = |path: &str| {
        let name = std::path::Path::new(path).file_name().unwrap();
        name.to_string_lossy().into_owned()
    };
    loaded.iter().map(|info| name(&info.path)).collect()
}

/// Does what the apps do: at each end of a file it follows the rule, until playback stays (or
/// `ends` files have ended). Returns whether it stayed.
fn play_like_an_app(f: &Fixture, repeat: lanterna_core::Repeat, ends: usize) -> bool {
    for ended in 1..=ends {
        wait_for(20, "the end of a file", || {
            f.rec.eof.lock().unwrap().len() == ended
        });
        let end = decide_file_end(FileEndFacts {
            selection: f.player.plays_selection(),
            repeat,
            is_last: !can_step(f.player.folder_position(), true, lanterna_core::Repeat::Off),
            can_step: can_step(f.player.folder_position(), true, repeat),
            ..FileEndFacts::default()
        });
        if end != FileEnd::Advanced {
            return true;
        }
        assert!(f.player.next_in_folder().unwrap());
    }
    false
}

#[test]
fn files_opened_together_play_to_the_end_of_the_last_one() {
    run_mpv(60, |dll| {
        let (_dir, [a, b, c, _other]) = short_clips(["c.wav", "a.wav", "b.wav", "other.wav"]);
        let f = start(&dll, |_| {});
        f.player.open_files([&a, &b, &c]).unwrap();
        assert!(f.player.plays_selection());
        assert!(play_like_an_app(&f, lanterna_core::Repeat::Off, 9));
        assert_eq!(played(&f), ["c.wav", "a.wav", "b.wav"]);
        assert_eq!(f.player.folder_position(), Some((2, 3)));
        assert!(f.player.state().eof_reached);
        f.player.shutdown();
    });
}

#[test]
fn a_selection_starts_again_with_repeat_folder() {
    run_mpv(60, |dll| {
        let (_dir, [a, b]) = short_clips(["a.wav", "b.wav"]);
        let f = start(&dll, |_| {});
        let repeat = lanterna_core::Repeat::Folder;
        f.player.set_repeat(repeat).unwrap();
        f.player.open_files([&a, &b]).unwrap();
        assert!(!play_like_an_app(&f, repeat, 3));
        wait_for(20, "the fourth start", || played(&f).len() == 4);
        assert_eq!(played(&f), ["a.wav", "b.wav", "a.wav", "b.wav"]);
        f.player.shutdown();
    });
}

#[test]
fn a_single_file_stays_at_its_end() {
    run_mpv(60, |dll| {
        let (_dir, [a, _b]) = short_clips(["a.wav", "b.wav"]);
        let f = start(&dll, |_| {});
        f.player.open(&a).unwrap();
        assert!(!f.player.plays_selection());
        assert!(play_like_an_app(&f, lanterna_core::Repeat::Off, 9));
        assert_eq!(played(&f), ["a.wav"]);
        assert_eq!(f.player.folder_position(), Some((0, 2)));
        assert!(f.player.state().eof_reached);
        f.player.shutdown();
    });
}

#[test]
fn files_added_to_the_one_that_plays_make_a_selection() {
    run_mpv(60, |dll| {
        let (_dir, [a, b, _other]) = short_clips(["a.wav", "b.wav", "other.wav"]);
        let f = start(&dll, |_| {});
        f.player.open(&a).unwrap();
        wait_for(20, "a loaded", || played(&f).len() == 1);
        f.player.set_selection(&[a, b]).unwrap();
        assert!(f.player.plays_selection());
        assert!(play_like_an_app(&f, lanterna_core::Repeat::Off, 9));
        assert_eq!(played(&f), ["a.wav", "b.wav"]);
        f.player.shutdown();
    });
}

#[test]
fn a_selection_goes_past_files_that_cannot_be_opened() {
    run_mpv(90, |dll| {
        let (_dir, [first, a, broken, gone, b, model, last]) = short_clips([
            "broken1.wav",
            "a.wav",
            "broken2.wav",
            "gone.wav",
            "b.wav",
            "broken.glb",
            "broken3.wav",
        ]);
        let f = start(&dll, |_| {});
        let all = [&first, &a, &broken, &gone, &b, &model, &last];
        f.player.open_files(all).unwrap();
        std::fs::remove_file(&gone).unwrap();
        assert!(!play_like_an_app(&f, lanterna_core::Repeat::Off, 2));
        // Nothing comes after the last one: its failure is told as any other.
        wait_for(20, "the last file failed", || {
            f.rec.errors.lock().unwrap().len() == 1
        });
        assert_eq!(played(&f), ["a.wav", "b.wav"]);
        assert_eq!(f.rec.skipped.lock().unwrap().len(), 4);
        assert_eq!(f.player.folder_position(), Some((6, 7)));

        // Going back to a broken file, or picking it, does not jump away from it.
        f.player.play_playlist_item(4, &b).unwrap();
        wait_for(20, "b again", || played(&f).len() == 3);
        f.player.play_playlist_item(2, &broken).unwrap();
        wait_for(20, "the picked file failed", || {
            f.rec.errors.lock().unwrap().len() == 2
        });
        assert_eq!(f.player.folder_position(), Some((2, 7)));
        f.player.shutdown();
    });
}

#[test]
fn a_repeated_selection_without_a_playable_file_ends() {
    run_mpv(60, |dll| {
        let (_dir, [a, b, c]) = short_clips(["broken1.wav", "broken2.wav", "broken3.wav"]);
        let f = start(&dll, |_| {});
        f.player.set_repeat(lanterna_core::Repeat::Folder).unwrap();
        f.player.open_files([&a, &b, &c]).unwrap();
        wait_for(20, "the failure is told", || {
            f.rec.errors.lock().unwrap().len() == 1
        });
        assert_eq!(f.rec.skipped.lock().unwrap().len(), 2);
        assert!(played(&f).is_empty());
        // Going on again tries every entry once more, not only the next one.
        for errors in 2..=3 {
            f.player.next_in_folder().unwrap();
            wait_for(20, "the failure is told again", || {
                f.rec.errors.lock().unwrap().len() == errors
            });
            assert_eq!(f.rec.skipped.lock().unwrap().len(), 2 * errors);
        }
        f.player.shutdown();
    });
}

/// The player is free: it plays when it is told to.
fn plays_when_told(f: &Fixture) {
    f.player.set_paused(false).unwrap();
    wait_for(10, "playing", || !f.player.state().paused);
}

/// A file for the TV is opened paused, and nothing plays until the hand-over is over.
#[test]
fn the_next_file_for_a_tv_opens_without_playing() {
    run_mpv(60, |dll| {
        let (_dir, [a, broken, b, c]) = short_clips(["a.wav", "broken.wav", "b.wav", "c.wav"]);
        let f = start(&dll, |_| {});
        f.player.open_files([&a, &broken, &b, &c]).unwrap();
        wait_for(20, "the end of a", || !f.rec.eof.lock().unwrap().is_empty());
        f.player.hand_over_next();
        assert!(!f.player.is_handed_over());
        assert!(f.player.next_in_folder().unwrap());
        f.player.set_paused(false).unwrap();
        wait_for(20, "b loaded", || played(&f) == ["a.wav", "b.wav"]);
        assert!(f.player.is_handed_over(), "also past a broken file");
        assert_eq!(f.rec.skipped.lock().unwrap().len(), 1);
        f.player.toggle_pause().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(f.player.state().paused);
        f.player.end_hand_over();
        assert!(!f.player.is_handed_over());
        plays_when_told(&f);
        f.player.shutdown();
    });
}

/// A hand-over that comes to nothing leaves the player free, and the file opened next is not for the TV.
#[test]
fn a_next_file_that_fails_ends_the_hand_over() {
    run_mpv(120, |dll| {
        let names = ["a.wav", "broken1.wav", "broken.glb", "b.wav"];
        let (_dir, [a, broken, model, b]) = short_clips(names);
        let f = start(&dll, |_| {});
        let first_of = |files: &[&PathBuf]| {
            let before = played(&f).len();
            f.player.open_files(files).unwrap();
            wait_for(20, "the first file", || played(&f).len() == before + 1);
            f.player.hand_over_next();
        };
        let opens_for_itself = |what: &str| {
            let before = played(&f).len();
            f.player.open(&b).unwrap();
            wait_for(20, what, || played(&f).len() == before + 1);
            assert!(!f.player.is_handed_over(), "{what}");
            plays_when_told(&f);
        };
        // There is no next file.
        first_of(&[&a]);
        assert!(!f.player.next_in_folder().unwrap());
        plays_when_told(&f);
        opens_for_itself("after a step that opened nothing");
        // It is refused before it starts, and none is left.
        first_of(&[&a, &model]);
        assert!(f.player.next_in_folder().is_err());
        plays_when_told(&f);
        opens_for_itself("after a refused file");
        // It fails after it started, and none is left.
        first_of(&[&a, &broken]);
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "the failure", || {
            f.rec.errors.lock().unwrap().len() == 1
        });
        opens_for_itself("after a file that failed");
        // The user does something else first.
        first_of(&[&a, &b]);
        opens_for_itself("another file");
        first_of(&[&a, &b]);
        f.player.previous_in_folder().unwrap();
        plays_when_told(&f);
        first_of(&[&a, &b]);
        assert!(f.player.play_playlist_item(1, &b).unwrap());
        wait_for(20, "the picked file", || {
            played(&f).last().unwrap() == "b.wav"
        });
        assert!(!f.player.is_handed_over());
        f.player.shutdown();
    });
}

#[test]
fn a_file_of_a_selection_seen_before_starts_where_it_was_left() {
    run_mpv(120, |dll| {
        let (_dir, [left, seen]) = copy_episode_samples(["left.mkv", "seen.mkv"]);
        let (_clips, [first, second]) = short_clips(["first.wav", "second.wav"]);
        let data = tempfile::tempdir().unwrap();
        let (player, rec) = start_player(resume_config(&dll, data.path(), TEST_RESUME_RULES));
        let f = Fixture { player, rec, data };
        // One film is left in the middle, the other is seen to its end.
        f.player.open(&left).unwrap();
        wait_for(20, "left loaded", || played(&f).len() == 1);
        f.player.seek_absolute(9.0).unwrap();
        wait_for(20, "the jump", || f.player.state().position >= 9.0);
        f.player.open(&seen).unwrap();
        wait_for(20, "seen loaded", || played(&f).len() == 2);
        f.player.set_speed(4.0).unwrap();
        f.player.seek_absolute(18.0).unwrap();
        wait_for(30, "the end of seen", || {
            f.rec.eof.lock().unwrap().len() == 1
        });
        f.player
            .open_files([&first, &left, &second, &seen])
            .unwrap();
        wait_for(20, "the end of first", || {
            f.rec.eof.lock().unwrap().len() == 2
        });
        assert!(f.player.plays_selection());
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "left again", || played(&f).len() == 4);
        f.player.next_in_folder().unwrap();
        wait_for(20, "second", || played(&f).len() == 5);
        f.player.next_in_folder().unwrap();
        wait_for(20, "seen again", || played(&f).len() == 6);
        let loaded = f.rec.loaded.lock().unwrap().clone();
        let start = loaded[3].resume_position.expect("a remembered position");
        assert!((8.5..14.0).contains(&start), "{start}");
        assert_eq!(loaded[5].resume_position, None, "from the beginning");
        f.player.shutdown();
    });
}

/// Opens `path` and tells whether it plays by itself.
fn plays_when_opened(f: &Fixture, path: &std::path::Path) -> bool {
    let before = played(f).len();
    f.player.open(path).unwrap();
    wait_for(20, "the file opened by hand", || {
        played(f).len() == before + 1
    });
    poll_until(
        std::time::Duration::from_millis(1500),
        std::time::Duration::from_millis(20),
        || !f.player.state().paused && f.player.state().position > 0.1,
    )
}

/// The pause a cast leaves behind when its file ended on the TV is not the user's.
#[test]
fn a_file_opened_after_a_cast_ended_with_its_file_plays() {
    run_mpv(120, |dll| {
        let (_dir, [a, b, broken]) = short_clips(["a.wav", "b.wav", "broken.wav"]);
        let f = start(&dll, |_| {});
        let p = &f.player;
        // What a cast does: the file waits here, paused, until the TV has played it to its end.
        let cast = |ended: bool| {
            assert!(plays_when_opened(&f, &a), "before the cast");
            p.set_waiting(true);
            p.set_paused(true).unwrap();
            wait_for(10, "paused for the cast", || p.state().paused);
            let load = p.loaded_at().unwrap();
            p.move_from_elsewhere(load, 0.8);
            if ended {
                p.ended_elsewhere(load);
            }
            p.set_waiting(false);
            p.set_paused(true).unwrap();
        };
        cast(true);
        assert!(plays_when_opened(&f, &b), "a file opened by hand");
        // The user went on in the file first, and paused it: the pause is theirs.
        for jump in [true, false] {
            cast(true);
            if jump {
                p.seek_absolute(0.2).unwrap();
            } else {
                p.set_paused(false).unwrap();
                p.set_paused(true).unwrap();
            }
            assert!(!plays_when_opened(&f, &b), "jump: {jump}");
            p.set_paused(false).unwrap();
        }
        // The user stopped the cast while it was paused.
        cast(false);
        assert!(!plays_when_opened(&f, &b), "after a stop by the user");
        p.set_paused(false).unwrap();
        // An earlier end is nothing to a later cast, nor a load that is gone.
        cast(true);
        p.set_waiting(true);
        p.set_waiting(false);
        p.ended_elsewhere(std::time::Instant::now());
        assert!(!plays_when_opened(&f, &b), "after another cast");
        p.set_paused(false).unwrap();
        // The next file for the TV stays paused; when it fails, the one opened by hand plays.
        cast(true);
        p.open_files([&a, &b]).unwrap();
        wait_for(20, "the end of a", || {
            let st = p.state();
            st.eof_reached && st.paused && p.folder_position() == Some((0, 2))
        });
        p.ended_elsewhere(p.loaded_at().unwrap());
        p.hand_over_next();
        assert!(p.next_in_folder().unwrap());
        wait_for(20, "b for the TV", || p.is_handed_over());
        std::thread::sleep(std::time::Duration::from_millis(500));
        let st = p.state();
        assert!(st.paused && st.position < 0.1, "{st:?}");
        p.end_hand_over();
        assert!(plays_when_opened(&f, &a), "after the hand-over");
        cast(true);
        let errors = f.rec.errors.lock().unwrap().len();
        p.set_selection(&[a.clone(), broken.clone()]).unwrap();
        p.hand_over_next();
        assert!(p.next_in_folder().unwrap());
        wait_for(20, "the failure", || {
            f.rec.errors.lock().unwrap().len() > errors
        });
        assert!(plays_when_opened(&f, &b), "after a next file that failed");
        p.shutdown();
    });
}

/// A named pipe in place of a file: whoever reads the file waits until [`SlowFile::answers`].
#[cfg(unix)]
struct SlowFile(PathBuf);

#[cfg(unix)]
impl SlowFile {
    fn in_place_of(path: &std::path::Path) -> SlowFile {
        std::fs::remove_file(path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success());
        SlowFile(path.to_path_buf())
    }

    /// The read under way ends without anything read, and from now on there is a good file.
    fn answers(self) {
        let pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.0)
            .unwrap();
        let good = self.0.with_extension("good");
        std::fs::write(&good, wav(1)).unwrap();
        std::fs::rename(&good, &self.0).unwrap();
        // The reader has the pipe open by now, and finds it empty and closed.
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(pipe);
    }
}

/// While the next file is still being read (a slow share) the user opens another one: that one plays,
/// here, and the slow one does not come after it.
#[cfg(unix)]
#[test]
fn a_file_opened_while_the_next_one_is_read_wins() {
    run_mpv(120, |dll| {
        for (for_tv, picks) in [(true, false), (true, true), (false, false)] {
            let what = format!("for a TV: {for_tv}, picked: {picks}");
            let names = ["a.wav", "broken.wav", "slow.mp4", "own.wav", "last.wav"];
            let (_dir, [a, broken, slow, own, last]) = short_clips(names);
            let f = start(&dll, |_| {});
            let p = &f.player;
            // Without a TV it is the step past the broken file that reads the slow one.
            let files = if for_tv {
                vec![&a, &slow, &own, &last]
            } else {
                vec![&a, &broken, &slow, &own, &last]
            };
            p.open_files(files).unwrap();
            wait_for(20, "the end of a", || !f.rec.eof.lock().unwrap().is_empty());
            let pipe = SlowFile::in_place_of(&slow);
            if for_tv {
                p.ended_elsewhere(p.loaded_at().unwrap());
                p.hand_over_next();
            }
            std::thread::scope(|scope| {
                let step = scope.spawn(|| p.next_in_folder().unwrap());
                std::thread::sleep(std::time::Duration::from_millis(400));
                assert_eq!(step.is_finished(), !for_tv, "{what}: it is being read");
                assert_eq!(played(&f), ["a.wav"], "{what}");
                if picks {
                    assert!(p.play_playlist_item(2, &own).unwrap());
                } else {
                    p.open(&own).unwrap();
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
                pipe.answers();
                assert_eq!(step.join().unwrap(), !for_tv, "{what}");
            });
            wait_for(20, "the file opened by hand plays to its end", || {
                f.rec.eof.lock().unwrap().len() == 2
            });
            assert_eq!(played(&f), ["a.wav", "own.wav"], "{what}");
            assert!(!p.is_handed_over(), "{what}");
            let at = p.playlist().unwrap();
            assert!(at.current().unwrap().ends_with("own.wav"), "{what}");
            p.shutdown();
        }
    });
}
