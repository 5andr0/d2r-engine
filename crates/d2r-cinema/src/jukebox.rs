//! The front end's music: the jukebox (sounds.txt `jukebox_music_group1`).
//!
//! SOURCE (installed tables, 3.3.93847): `jukebox_music_group1` (`Redirect` `jukebox_music_group_hd1`) heads a group
//! of 8 rows (`Group Size` 8, `Group Weight` 0): `introedit`, `act5\icecaves`, `act5\xtemple`, `act2\desert`,
//! `act2\sewer`, `act3\kurast`, `act3\kurastsewer`, `act4\diablo` (HD: the `_hd` files), channel `music/ui_hd`
//! (`music/ui_sd`), `Volume` 112 (SD 160), `Loop` 0, `Fade Out` 75. The credits layout (`creditsmodalhd.json`) and the
//! title screen (`titlescreenpanelhd.json`) mark their `MoviePlayer` `jukeboxManaged: true`; the cinematics' players
//! do not. Group selection: `d2r_audio::tables::Selector` (the original selector; zero weights draw at
//! random; a group of 4 or more avoids its last two picks, so the 8 songs do not repeat within three songs; community documentation of the `Group Size` column: one row of the group plays
//! at random).
//!
//! STATIC: every audio tick while the jukebox flag is set,
//! the music director skips the level music and, when no jukebox song plays, stops the other music voices and starts
//! `jukebox_music_group1` (so each song plays once, then the next is drawn); a movie player without
//! `jukeboxManaged` stops the jukebox song and clears the flag when its movie starts; when a movie ends, and on the
//! front-end screens' setup, the flag is set again when the setting named `Options Music` is on.
//!
//! STATIC: `Options Music` defaults to 1 (on), range 0..1. AUTHORED: the setting is not in this client's
//! options store, so the jukebox plays as with the default unless `D2R_CINEMA_JUKEBOX=0`. The selector's start state
//! comes from the clock (the game's is unknown). The stop uses the row's `Fade Out` (75 ticks); the value 25 the
//! original passes to its stop call is UNRESOLVED. The first song starts when its file is ready (extracted on the first
//! use of a build, a few seconds).

use crate::{audio, source};
use std::sync::mpsc::{Receiver, channel};

/// The sound the original starts (the HD row through `Redirect`).
pub const SOUND: &str = "jukebox_music_group1";

pub fn enabled() -> bool {
    audio::enabled() && std::env::var("D2R_CINEMA_JUKEBOX").map_or(true, |v| v != "0")
}

/// One drawn song: its row and the files to try (HD, then SD).
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub sound: String,
    pub files: [String; 2],
    pub channel: String,
    /// row volume 0..255
    pub volume: u32,
    pub fade_out: i64,
}

/// Draws the next song of the group (independent of the device).
pub fn draw(sel: &mut d2r_audio::tables::Selector) -> Result<Song, String> {
    let bank = audio::bank()?;
    let c = sel.select(bank, SOUND)?;
    let row = &bank.rows[c.row];
    Ok(Song { sound: row.sound.clone(), files: row.paths(), channel: row.channel.clone(), volume: c.volume, fade_out: row.fade_out })
}

pub struct Jukebox {
    sel: d2r_audio::tables::Selector,
    #[cfg(feature = "device")]
    loading: Option<Receiver<Result<Loaded, String>>>,
    #[cfg(feature = "device")]
    playing: Option<(audio::Out, u64)>,
    stopping: bool,
    /// the song now playing (or loading)
    pub song: Option<Song>,
    pub note: Option<String>,
}

#[cfg(feature = "device")]
type Loaded = (Song, Box<d2r_audio::mix::Stream>);

impl Default for Jukebox {
    fn default() -> Self {
        Self::new()
    }
}

impl Jukebox {
    pub fn new() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Self {
            sel: d2r_audio::tables::Selector::new(t as u32, (t >> 32) as u32),
            #[cfg(feature = "device")]
            loading: None,
            #[cfg(feature = "device")]
            playing: None,
            stopping: false,
            song: None,
            note: None,
        }
    }

    /// Every frame. `wanted`: the jukebox flag (false while a cinematic plays).
    pub fn tick(&mut self, wanted: bool) {
        if !enabled() {
            return;
        }
        #[cfg(feature = "device")]
        {
            if let Some((out, id)) = &self.playing {
                let alive = out.pump(*id);
                if !wanted && !self.stopping {
                    out.stop(*id);
                    self.stopping = true;
                }
                if alive {
                    return;
                }
                self.playing = None;
                self.song = None;
                self.stopping = false;
            }
            if !wanted {
                self.loading = None;
                self.song = None;
                return;
            }
            if let Some(rx) = &self.loading {
                match rx.try_recv() {
                    Ok(Ok((song, stream))) => {
                        self.loading = None;
                        let started = audio::Out::open().and_then(|out| {
                            let id = out.start(d2r_audio::mix::Source::Stream(stream), &song.channel, song.volume as f32 / 255., song.fade_out)?;
                            Ok((out, id))
                        });
                        match started {
                            Ok(p) => {
                                self.playing = Some(p);
                                self.song = Some(song);
                            }
                            Err(e) => self.fail(e),
                        }
                    }
                    Ok(Err(e)) => self.fail(e),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => self.fail("jukebox loader ended".into()),
                }
                return;
            }
            if self.note.is_some() {
                return; // failed once: stay silent
            }
            match draw(&mut self.sel) {
                Ok(song) => {
                    let (tx, rx) = channel();
                    self.song = Some(song.clone());
                    std::thread::Builder::new()
                        .name("cinema jukebox".into())
                        .spawn(move || {
                            let mut why = Vec::new();
                            for f in &song.files {
                                let r = source::locate(f).and_then(|b| match b {
                                    source::Bytes::File(p) => d2r_audio::mix::Stream::open_file(f, &p, false),
                                    source::Bytes::Memory(m) => d2r_audio::mix::Stream::open(f, m.to_vec(), false),
                                });
                                match r {
                                    Ok(st) => {
                                        let _ = tx.send(Ok((song.clone(), Box::new(st))));
                                        return;
                                    }
                                    Err(e) => why.push(e),
                                }
                            }
                            let _ = tx.send(Err(why.join("; ")));
                        })
                        .expect("cinema jukebox thread");
                    self.loading = Some(rx);
                }
                Err(e) => self.fail(e),
            }
        }
        #[cfg(not(feature = "device"))]
        let _ = wanted;
    }

    #[cfg(feature = "device")]
    fn fail(&mut self, e: String) {
        self.loading = None;
        self.song = None;
        self.note = Some(e);
    }

    /// Stops the song now (its fade) and drops any pending async load.
    pub fn stop(&mut self) {
        #[cfg(feature = "device")]
        {
            self.loading = None;
            if let Some((out, id)) = &self.playing {
                if !self.stopping {
                    out.stop(*id);
                    self.stopping = true;
                }
            } else {
                self.song = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn group_rows_and_draws() {
        // synthetic bank: a redirected group of 4 zero-weight rows (groups of 4 or more avoid the last two picks)
        use d2r_audio::tables::{Bank, Selector, Tsv};
        let head = "Sound\t*Index\tRedirect\tChannel\tFileName\tIsLocal\tIsMusic\tVolume Min\tVolume Max\tPitch Min\tPitch Max\tGroup Size\tGroup Weight\tLoop\tFade In\tFade Out\tStream\tIs2D";
        let rows = [
            "g1\t0\tg_hd1\tmusic/ui_sd\ta.flac\t0\t1\t160\t160\t100\t100\t4\t0\t0\t0\t75\t1\t1",
            "g_hd1\t1\t\tmusic/ui_hd\ta_hd.flac\t0\t1\t112\t112\t100\t100\t4\t0\t0\t0\t75\t1\t1",
            "g_hd2\t2\t\tmusic/ui_hd\tact5\\b_hd.flac\t0\t1\t112\t112\t100\t100\t0\t0\t0\t0\t75\t1\t1",
            "g_hd3\t3\t\tmusic/ui_hd\tc_hd.flac\t0\t1\t112\t112\t100\t100\t0\t0\t0\t0\t75\t1\t1",
            "g_hd4\t4\t\tmusic/ui_hd\td_hd.flac\t0\t1\t112\t112\t100\t100\t0\t0\t0\t0\t75\t1\t1",
        ];
        let t = Tsv::parse(format!("{head}\n{}\n", rows.join("\n")).as_bytes());
        let ch = serde_json::json!({"channels": [{"id": "master", "volume": 1.0}, {"id": "music", "parentid": "master", "volume": 1.0}, {"id": "music/ui_hd", "parentid": "music", "volume": 1.0}]});
        let bank = Bank::from_tables(&t, &ch).unwrap();
        let mut sel = Selector::new(7, 9);
        let mut seen = std::collections::BTreeSet::new();
        let mut last: Vec<String> = Vec::new();
        for i in 0..60 {
            let c = sel.select(&bank, "g1").unwrap();
            assert_eq!((c.count, c.volume), (4, 112));
            // the history starts at [0, 0]: only from the third pick on are both remembered picks real
            if i >= 2 {
                assert!(!last[last.len() - 2..].contains(&c.sound), "{} repeats one of {:?}", c.sound, &last[last.len() - 2..]);
            }
            last.push(c.sound.clone());
            seen.insert(c.sound);
        }
        assert_eq!(seen.len(), 4);
        assert_eq!(bank.row_named("g_hd2").unwrap().paths()[0], "data/hd/global/music/act5/b_hd.flac");
    }
}
