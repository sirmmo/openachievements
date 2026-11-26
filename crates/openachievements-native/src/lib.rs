//! openachievements for native games and desktop wrappers (Tauri, or any Rust host).
//!
//! ```no_run
//! use openachievements::Manifest;
//! use openachievements_native::Achievements;
//!
//! let manifest = Manifest::from_json(include_str!("../../../examples/demo/achievements.json")).unwrap();
//! let mut a = Achievements::open(manifest, "save/achievements.json").unwrap();
//! #[cfg(feature = "steam")]
//! if let Ok(steam) = openachievements_native::steam::SteamBackend::init(480) {
//!     a.connect(steam);
//! }
//! for id in a.add("monsters_defeated", 1.0).unwrap() {
//!     println!("unlocked {id}");
//! }
//! for (platform, e) in a.sync() {
//!     eprintln!("{platform:?}: {e}");
//! }
//! ```
//!
//! Progress is saved to a JSON file after every change; [`Achievements::sync`] reads each
//! connected platform, then tells it what it lacks. Call it at start, after an unlock and every
//! minute or so: it blocks on the network for HTTP platforms, so run it off the game's main loop.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub use openachievements::{Error, Manifest, Op, Platform, Progress, Remote, Tracker, View};

#[cfg(feature = "http")]
pub mod http;
#[cfg(feature = "steam")]
pub mod steam;

/// A connected platform.
pub trait Backend: Send {
    fn platform(&self) -> Platform;
    /// The account progress is kept for, e.g. `steam:7656…` (known after [`Backend::read`]).
    fn account(&self) -> String;
    /// What the platform holds for the player.
    fn read(&mut self, manifest: &Manifest) -> Result<Remote, Error>;
    /// Tells the platform one thing.
    fn write(&mut self, manifest: &Manifest, op: &Op) -> Result<(), Error>;
    /// Commits what was written (Steam's StoreStats).
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

/// The player's achievements, saved to a file and reported to the connected platforms.
pub struct Achievements {
    tracker: Tracker,
    path: PathBuf,
    backends: Vec<Box<dyn Backend>>,
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Achievements {
    /// Loads the progress saved at `path` (none yet is fine; an unreadable file starts afresh).
    pub fn open(manifest: Manifest, path: impl Into<PathBuf>) -> io::Result<Achievements> {
        let path = path.into();
        let saved = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).ok(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut tracker = Tracker::new(manifest, saved);
        let fresh = tracker.settle(now());
        let a = Achievements {
            tracker,
            path,
            backends: Vec::new(),
        };
        if !fresh.is_empty() {
            a.save()?;
        }
        Ok(a)
    }

    /// Reports to one more platform from the next [`Achievements::sync`] on.
    pub fn connect(&mut self, backend: impl Backend + 'static) {
        self.backends.push(Box::new(backend));
    }

    pub fn tracker(&self) -> &Tracker {
        &self.tracker
    }

    pub fn view(&self) -> Vec<View> {
        self.tracker.view()
    }

    /// Adds to a `total` stat; returns what it unlocked.
    pub fn add(&mut self, stat: &str, by: f64) -> Result<Vec<String>, Error> {
        let r = self.tracker.add(stat, by, now())?;
        self.save_quietly();
        Ok(r)
    }

    /// Raises a stat to at least `value`; returns what it unlocked.
    pub fn set(&mut self, stat: &str, value: f64) -> Result<Vec<String>, Error> {
        let r = self.tracker.set(stat, value, now())?;
        self.save_quietly();
        Ok(r)
    }

    /// Unlocks an achievement; returns whether it is new.
    pub fn unlock(&mut self, id: &str) -> Result<bool, Error> {
        let r = self.tracker.unlock(id, now())?;
        if r {
            self.save_quietly();
        }
        Ok(r)
    }

    /// Reads every connected platform, merges, and writes what each lacks. Returns the
    /// platforms that failed (they are retried on the next sync).
    pub fn sync(&mut self) -> Vec<(Platform, Error)> {
        let mut failed = Vec::new();
        for b in &mut self.backends {
            if let Err(e) = sync_one(&mut self.tracker, b.as_mut()) {
                failed.push((b.platform(), e));
            }
        }
        self.save_quietly();
        failed
    }

    /// Writes the progress file.
    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            if !dir.as_os_str().is_empty() {
                fs::create_dir_all(dir)?;
            }
        }
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self.tracker.progress())?)?;
        fs::rename(tmp, &self.path)
    }

    fn save_quietly(&self) {
        // A full disk must not stop the game; the next change tries again.
        let _ = self.save();
    }
}

fn sync_one(t: &mut Tracker, b: &mut dyn Backend) -> Result<(), Error> {
    let remote = b.read(t.manifest())?;
    let account = b.account();
    t.merge(&account, &remote, now());
    let ops = t.pending(b.platform(), &account);
    let mut wrote = false;
    for op in ops {
        b.write(t.manifest(), &op)?;
        t.done(&account, &op);
        wrote = true;
    }
    if wrote {
        b.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    /// A platform kept in memory.
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Remote>>);

    impl Backend for Fake {
        fn platform(&self) -> Platform {
            Platform::Wavedash
        }
        fn account(&self) -> String {
            "wavedash".into()
        }
        fn read(&mut self, _: &Manifest) -> Result<Remote, Error> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn write(&mut self, _: &Manifest, op: &Op) -> Result<(), Error> {
            let mut r = self.0.lock().unwrap();
            match op {
                Op::Stat { id, value } => {
                    r.stats.insert(id.clone(), *value);
                }
                Op::Unlock { id, .. } => {
                    r.unlocked.insert(id.clone());
                }
            }
            Ok(())
        }
    }

    fn manifest() -> Manifest {
        Manifest::from_json(include_str!("../../../examples/demo/achievements.json")).unwrap()
    }

    #[test]
    fn progress_is_saved_and_synced() {
        let dir = std::env::temp_dir().join(format!("oa-native-{}", std::process::id()));
        let path = dir.join("progress.json");
        let _ = fs::remove_dir_all(&dir);
        let platform = Fake::default();
        platform.0.lock().unwrap().stats =
            BTreeMap::from([("monsters_defeated".to_string(), 40.0)]);

        let mut a = Achievements::open(manifest(), &path).unwrap();
        a.connect(platform.clone());
        a.add("monsters_defeated", 2.0).unwrap();
        assert!(a.sync().is_empty());
        // The platform's 40 wins over the device's 2, and the unlocks reach the platform.
        assert_eq!(a.tracker().stat("monsters_defeated"), 40.0);
        assert!(platform
            .0
            .lock()
            .unwrap()
            .unlocked
            .contains("FIRST_MONSTER"));
        a.add("monsters_defeated", 1.0).unwrap();
        a.sync();
        assert_eq!(platform.0.lock().unwrap().stats["monsters_defeated"], 41.0);

        let again = Achievements::open(manifest(), &path).unwrap();
        assert_eq!(again.tracker().stat("monsters_defeated"), 41.0);
        assert!(again.tracker().is_unlocked("FIRST_MONSTER"));
        let _ = fs::remove_dir_all(&dir);
    }
}
