//! Achievements and stats for games, written once and reported wherever the game runs.
//!
//! The game tells a [`Tracker`] what happened ([`Tracker::add`], [`Tracker::set`],
//! [`Tracker::unlock`]); the tracker keeps the player's progress, unlocks achievements whose stat
//! reached its threshold, and works out what each platform still has to be told
//! ([`Tracker::pending`]). It does no I/O: a host (the browser's `openachievements.js`, or
//! `openachievements-native`) saves [`Progress`], talks to the platforms (Wavedash, Steam,
//! Newgrounds, Game Jolt) and reports back with [`Tracker::merge`] and [`Tracker::done`]. For
//! the platforms reached over HTTP, [`newgrounds`], [`gamejolt`] and [`badgecollector`] build the
//! requests and read the answers, so hosts only have to send them.
//!
//! Progress only moves forward: stats never go down and unlocks are never taken back, so any two
//! copies (two devices, a device and a platform) merge by keeping the higher value and every
//! unlock. A platform is told about a stat only after its own value has been read
//! ([`Tracker::merge`]), so a fresh device never overwrites a better score kept online.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

pub mod badgecollector;
pub mod gamejolt;
pub mod http;
pub mod manifest;
pub mod newgrounds;

pub use http::HttpRequest;
pub use manifest::{Achievement, Manifest, Stat, StatKind};

/// What went wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The manifest is malformed or inconsistent.
    Manifest(String),
    /// No such stat or achievement, or the wrong call for this kind of stat.
    Unknown(String),
    /// The game does not report to this platform, or the platform lacks something it needs.
    Platform(String),
    /// A platform's answer could not be read or reported a failure.
    Response(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Manifest(m) => write!(f, "manifest: {m}"),
            Error::Unknown(m) => write!(f, "{m}"),
            Error::Platform(m) => write!(f, "platform: {m}"),
            Error::Response(m) => write!(f, "response: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// A place achievements are reported to, besides the player's own saved progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Wavedash,
    Steam,
    Newgrounds,
    #[serde(rename = "gamejolt")]
    GameJolt,
    #[serde(rename = "badgecollector")]
    BadgeCollector,
}

impl Platform {
    pub const ALL: [Platform; 5] = [
        Platform::Wavedash,
        Platform::Steam,
        Platform::Newgrounds,
        Platform::GameJolt,
        Platform::BadgeCollector,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Platform::Wavedash => "wavedash",
            Platform::Steam => "steam",
            Platform::Newgrounds => "newgrounds",
            Platform::GameJolt => "gamejolt",
            Platform::BadgeCollector => "badgecollector",
        }
    }

    pub fn parse(name: &str) -> Option<Platform> {
        Platform::ALL.into_iter().find(|p| p.name() == name)
    }

    /// Whether the platform keeps stats (Newgrounds, Game Jolt and Badge Collector only keep
    /// unlocks).
    pub fn has_stats(self) -> bool {
        matches!(self, Platform::Wavedash | Platform::Steam)
    }
}

/// Something a platform has to be told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    /// Set the stat to this value (whole numbers for stats that are not `float`).
    Stat { id: String, value: f64 },
    /// Unlock the achievement; `key` is the platform's own id for it (Newgrounds medal, Game Jolt
    /// trophy), absent where the platform uses the manifest's id.
    Unlock {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<u64>,
    },
}

/// What a platform holds for the player, as read from it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    #[serde(default)]
    pub stats: BTreeMap<String, f64>,
    #[serde(default)]
    pub unlocked: BTreeSet<String>,
}

/// What a platform account is known to hold.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Synced {
    #[serde(default)]
    pub stats: BTreeMap<String, f64>,
    #[serde(default)]
    pub unlocked: BTreeSet<String>,
}

/// A player's progress in one game: what the host saves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub stats: BTreeMap<String, f64>,
    /// Achievement id → when it was unlocked (seconds since 1970).
    #[serde(default)]
    pub unlocked: BTreeMap<String, u64>,
    /// Account (e.g. `wavedash`, `newgrounds:someone`) → what that account is known to hold.
    #[serde(default)]
    pub synced: BTreeMap<String, Synced>,
}

/// One achievement as a list or a toast shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    pub title: String,
    pub description: String,
    pub secret: bool,
    /// Icon path from the manifest; `null` when there is none.
    pub icon: Option<String>,
    /// When it was unlocked (seconds since 1970); `null` while locked.
    pub unlocked: Option<u64>,
    /// For stat achievements: the stat's value, capped at the threshold, and the threshold;
    /// `null` for the others.
    pub progress: Option<(f64, f64)>,
}

/// The player's achievements and stats in one game.
#[derive(Clone, Debug)]
pub struct Tracker {
    manifest: Manifest,
    progress: Progress,
}

impl Tracker {
    /// Starts from saved progress (or none). Saved values the manifest no longer knows are
    /// dropped. Call [`Tracker::settle`] next: a threshold may have been added or lowered.
    pub fn new(manifest: Manifest, saved: Option<Progress>) -> Tracker {
        let mut progress = saved.unwrap_or_default();
        progress.game = manifest.game.clone();
        progress
            .stats
            .retain(|k, v| manifest.stat(k).is_some() && v.is_finite());
        progress
            .unlocked
            .retain(|k, _| manifest.achievement(k).is_some());
        for s in progress.synced.values_mut() {
            s.stats.retain(|k, _| manifest.stat(k).is_some());
            s.unlocked.retain(|k| manifest.achievement(k).is_some());
        }
        Tracker { manifest, progress }
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// What to save.
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    pub fn stat(&self, id: &str) -> f64 {
        self.progress.stats.get(id).copied().unwrap_or(0.0)
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        self.progress.unlocked.contains_key(id)
    }

    /// Adds to a `total` stat. Returns the achievements this unlocked.
    pub fn add(&mut self, stat: &str, by: f64, now: u64) -> Result<Vec<String>, Error> {
        let def = self
            .manifest
            .stat(stat)
            .ok_or_else(|| Error::Unknown(format!("no stat {stat:?}")))?;
        if def.kind != StatKind::Total {
            return Err(Error::Unknown(format!("stat {stat:?} is a best: use set")));
        }
        if !(by.is_finite() && by >= 0.0) {
            return Err(Error::Unknown(format!(
                "stat {stat:?}: add a number of 0 or more"
            )));
        }
        let v = self.stat(stat) + by;
        self.raise(stat, v);
        Ok(self.settle(now))
    }

    /// Raises a stat to at least `value` (a new best, or a count the game keeps itself).
    /// Returns the achievements this unlocked.
    pub fn set(&mut self, stat: &str, value: f64, now: u64) -> Result<Vec<String>, Error> {
        if self.manifest.stat(stat).is_none() {
            return Err(Error::Unknown(format!("no stat {stat:?}")));
        }
        if !value.is_finite() {
            return Err(Error::Unknown(format!("stat {stat:?}: not a number")));
        }
        self.raise(stat, value);
        Ok(self.settle(now))
    }

    /// Unlocks an achievement. Returns whether it is new.
    pub fn unlock(&mut self, id: &str, now: u64) -> Result<bool, Error> {
        if self.manifest.achievement(id).is_none() {
            return Err(Error::Unknown(format!("no achievement {id:?}")));
        }
        if self.is_unlocked(id) {
            return Ok(false);
        }
        self.progress.unlocked.insert(id.to_string(), now);
        Ok(true)
    }

    fn raise(&mut self, stat: &str, value: f64) {
        let float = self.manifest.stat(stat).is_some_and(|s| s.float);
        let value = if float { value } else { value.floor() };
        let e = self.progress.stats.entry(stat.to_string()).or_insert(0.0);
        if value > *e {
            *e = value;
        }
    }

    /// Unlocks every stat achievement whose threshold is reached. Returns the new ones.
    pub fn settle(&mut self, now: u64) -> Vec<String> {
        let mut new = Vec::new();
        for a in &self.manifest.achievements {
            if let (Some(s), Some(t)) = (&a.stat, a.threshold) {
                let v = self.progress.stats.get(s).copied().unwrap_or(0.0);
                if v >= t && !self.progress.unlocked.contains_key(&a.id) {
                    self.progress.unlocked.insert(a.id.clone(), now);
                    new.push(a.id.clone());
                }
            }
        }
        new
    }

    /// Takes in what a platform account holds: the higher stat values and every unlock become
    /// the player's, and the account counts as read (so [`Tracker::pending`] may now write to
    /// it). Returns the achievements that became unlocked here (earned elsewhere earlier).
    pub fn merge(&mut self, account: &str, remote: &Remote, now: u64) -> Vec<String> {
        let mut synced = Synced::default();
        for (k, &v) in &remote.stats {
            if self.manifest.stat(k).is_some() && v.is_finite() {
                self.raise(k, v);
                synced.stats.insert(k.clone(), v);
            }
        }
        let mut new = Vec::new();
        for id in &remote.unlocked {
            if self.manifest.achievement(id).is_some() {
                synced.unlocked.insert(id.clone());
                if !self.progress.unlocked.contains_key(id) {
                    self.progress.unlocked.insert(id.clone(), now);
                    new.push(id.clone());
                }
            }
        }
        // Keep what this account was told before and the read did not show (Newgrounds and
        // Game Jolt only list the achievements they map; a read may lag a write).
        if let Some(old) = self.progress.synced.get(account) {
            for (k, &v) in &old.stats {
                let e = synced.stats.entry(k.clone()).or_insert(v);
                if v > *e {
                    *e = v;
                }
            }
            synced.unlocked.extend(old.unlocked.iter().cloned());
        }
        self.progress.synced.insert(account.to_string(), synced);
        new.extend(self.settle(now));
        new
    }

    /// Whether this account has been read (by [`Tracker::merge`]).
    pub fn is_read(&self, account: &str) -> bool {
        self.progress.synced.contains_key(account)
    }

    /// What `account` on `platform` still has to be told: nothing until the account has been
    /// read. Unlocks come before stats.
    pub fn pending(&self, platform: Platform, account: &str) -> Vec<Op> {
        let Some(synced) = self.progress.synced.get(account) else {
            return Vec::new();
        };
        let mut ops = Vec::new();
        for a in &self.manifest.achievements {
            if !self.progress.unlocked.contains_key(&a.id) || synced.unlocked.contains(&a.id) {
                continue;
            }
            match self.platform_key(platform, &a.id) {
                Some(key) => ops.push(Op::Unlock {
                    id: a.id.clone(),
                    key,
                }),
                None => continue,
            }
        }
        if platform.has_stats() {
            for s in &self.manifest.stats {
                let v = self.stat(&s.id);
                let known = synced.stats.get(&s.id).copied().unwrap_or(0.0);
                if v > known {
                    ops.push(Op::Stat {
                        id: s.id.clone(),
                        value: v,
                    });
                }
            }
        }
        ops
    }

    /// The platform's own id for an achievement: `Some(None)` where it uses the manifest's id,
    /// `None` where the achievement is not reported there.
    fn platform_key(&self, platform: Platform, id: &str) -> Option<Option<u64>> {
        let p = &self.manifest.platforms;
        match platform {
            Platform::Wavedash | Platform::Steam => Some(None),
            Platform::Newgrounds => p.newgrounds.as_ref()?.medals.get(id).map(|&k| Some(k)),
            Platform::GameJolt => p.gamejolt.as_ref()?.trophies.get(id).map(|&k| Some(k)),
            // Reported under its badge id, which the host gets from `badgecollector::award`;
            // an achievement whose badge id Badge Collector would refuse is left out.
            Platform::BadgeCollector => {
                let bc = p.badgecollector.as_ref()?;
                badgecollector::valid_badge_id(&badgecollector::badge_id(bc, id)).then_some(None)
            }
        }
    }

    /// Forgets what `account` was told and that it was read (e.g. a player who stopped reporting
    /// there): nothing is pending for it until it is read again, and then everything is.
    pub fn forget(&mut self, account: &str) {
        self.progress.synced.remove(account);
    }

    /// Records that `account` took `op`.
    pub fn done(&mut self, account: &str, op: &Op) {
        let s = self.progress.synced.entry(account.to_string()).or_default();
        match op {
            Op::Stat { id, value } => {
                let e = s.stats.entry(id.clone()).or_insert(*value);
                if *value > *e {
                    *e = *value;
                }
            }
            Op::Unlock { id, .. } => {
                s.unlocked.insert(id.clone());
            }
        }
    }

    /// Every achievement, in manifest order, as a list shows it.
    pub fn view(&self) -> Vec<View> {
        self.manifest
            .achievements
            .iter()
            .map(|a| self.view_of(a))
            .collect()
    }

    /// One achievement as a toast shows it.
    pub fn view_one(&self, id: &str) -> Option<View> {
        self.manifest.achievement(id).map(|a| self.view_of(a))
    }

    fn view_of(&self, a: &Achievement) -> View {
        View {
            id: a.id.clone(),
            title: a.title.clone(),
            description: a.description.clone(),
            secret: a.secret,
            icon: a.icon.clone(),
            unlocked: self.progress.unlocked.get(&a.id).copied(),
            progress: match (&a.stat, a.threshold) {
                (Some(s), Some(t)) => Some((self.stat(s).min(t), t)),
                _ => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn manifest() -> Manifest {
        Manifest::from_json(
            r#"{
              "game": "demo",
              "stats": [
                {"id": "kills", "name": "Monsters defeated"},
                {"id": "best_depth", "name": "Deepest level", "kind": "best"}
              ],
              "achievements": [
                {"id": "FIRST_BLOOD", "title": "First blood", "description": "Defeat a monster", "stat": "kills", "threshold": 1},
                {"id": "HUNDRED", "title": "Hunter", "description": "Defeat 100 monsters", "stat": "kills", "threshold": 100},
                {"id": "DEEP", "title": "Deep", "description": "Reach level 10", "stat": "best_depth", "threshold": 10},
                {"id": "SECRET_DOOR", "title": "Behind the wall", "description": "Find the hidden door", "secret": true}
              ],
              "platforms": {
                "wavedash": {},
                "newgrounds": {"app_id": "1:x", "medals": {"HUNDRED": 77}},
                "gamejolt": {"game_id": 5, "private_key": "k", "trophies": {"SECRET_DOOR": 9}}
              }
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn stats_unlock_at_their_threshold() {
        let mut t = Tracker::new(manifest(), None);
        assert_eq!(t.add("kills", 1.0, 10).unwrap(), vec!["FIRST_BLOOD"]);
        assert!(t.add("kills", 98.0, 11).unwrap().is_empty());
        assert_eq!(t.add("kills", 1.0, 12).unwrap(), vec!["HUNDRED"]);
        assert_eq!(t.progress().unlocked["FIRST_BLOOD"], 10);
        assert!(t.set("best_depth", 4.0, 13).unwrap().is_empty());
        assert!(t.set("best_depth", 2.0, 13).unwrap().is_empty());
        assert_eq!(t.stat("best_depth"), 4.0);
        assert_eq!(t.set("best_depth", 12.0, 14).unwrap(), vec!["DEEP"]);
        assert!(t.add("best_depth", 1.0, 15).is_err());
        assert!(t.add("kills", -1.0, 15).is_err());
        assert!(t.add("nope", 1.0, 15).is_err());
        assert!(t.unlock("SECRET_DOOR", 16).unwrap());
        assert!(!t.unlock("SECRET_DOOR", 17).unwrap());
        assert_eq!(t.progress().unlocked["SECRET_DOOR"], 16);
    }

    #[test]
    fn whole_number_stats_stay_whole() {
        let mut t = Tracker::new(manifest(), None);
        t.add("kills", 0.6, 1).unwrap();
        assert_eq!(t.stat("kills"), 0.0);
    }

    #[test]
    fn nothing_is_written_to_an_account_before_it_is_read() {
        let mut t = Tracker::new(manifest(), None);
        t.add("kills", 3.0, 1).unwrap();
        assert!(t.pending(Platform::Wavedash, "wavedash").is_empty());
        // Wavedash already has 50 kills from another device: they are kept, and only the
        // unlock it lacks is sent.
        let remote = Remote {
            stats: [("kills".into(), 50.0)].into(),
            unlocked: BTreeSet::new(),
        };
        assert!(t.merge("wavedash", &remote, 2).is_empty());
        assert_eq!(t.stat("kills"), 50.0);
        assert_eq!(
            t.pending(Platform::Wavedash, "wavedash"),
            vec![Op::Unlock {
                id: "FIRST_BLOOD".into(),
                key: None
            }]
        );
        t.done(
            "wavedash",
            &Op::Unlock {
                id: "FIRST_BLOOD".into(),
                key: None,
            },
        );
        assert!(t.pending(Platform::Wavedash, "wavedash").is_empty());
        t.add("kills", 1.0, 3).unwrap();
        assert_eq!(
            t.pending(Platform::Wavedash, "wavedash"),
            vec![Op::Stat {
                id: "kills".into(),
                value: 51.0
            }]
        );
    }

    #[test]
    fn unlocks_earned_elsewhere_come_back() {
        let mut t = Tracker::new(manifest(), None);
        let remote = Remote {
            stats: BTreeMap::new(),
            unlocked: ["SECRET_DOOR".to_string(), "GONE".to_string()].into(),
        };
        assert_eq!(t.merge("gamejolt:ann", &remote, 7), vec!["SECRET_DOOR"]);
        assert!(t.is_unlocked("SECRET_DOOR"));
        assert!(t.pending(Platform::GameJolt, "gamejolt:ann").is_empty());
    }

    #[test]
    fn platforms_hear_only_about_what_they_map() {
        let mut t = Tracker::new(manifest(), None);
        t.add("kills", 100.0, 1).unwrap();
        t.unlock("SECRET_DOOR", 1).unwrap();
        for acc in ["newgrounds:a", "gamejolt:a", "steam:1"] {
            t.merge(acc, &Remote::default(), 2);
        }
        assert_eq!(
            t.pending(Platform::Newgrounds, "newgrounds:a"),
            vec![Op::Unlock {
                id: "HUNDRED".into(),
                key: Some(77)
            }]
        );
        assert_eq!(
            t.pending(Platform::GameJolt, "gamejolt:a"),
            vec![Op::Unlock {
                id: "SECRET_DOOR".into(),
                key: Some(9)
            }]
        );
        let steam = t.pending(Platform::Steam, "steam:1");
        assert_eq!(steam.len(), 4); // three unlocks and the kills stat
        assert_eq!(
            steam[3],
            Op::Stat {
                id: "kills".into(),
                value: 100.0
            }
        );
    }

    #[test]
    fn saved_progress_survives_a_changed_manifest() {
        let mut t = Tracker::new(manifest(), None);
        t.add("kills", 5.0, 1).unwrap();
        let mut saved = t.progress().clone();
        saved.stats.insert("old_stat".into(), 3.0);
        saved.unlocked.insert("OLD".into(), 1);
        let json = serde_json::to_string(&saved).unwrap();
        let back: Progress = serde_json::from_str(&json).unwrap();
        let mut m = manifest();
        m.achievements[1].threshold = Some(5.0); // HUNDRED now needs 5
        let mut t = Tracker::new(m, Some(back));
        assert!(!t.progress().stats.contains_key("old_stat"));
        assert!(!t.progress().unlocked.contains_key("OLD"));
        assert_eq!(t.settle(9), vec!["HUNDRED"]);
    }

    #[test]
    fn bad_manifests_are_refused() {
        let base = serde_json::to_value(manifest()).unwrap();
        let broken = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut v = base.clone();
            f(&mut v);
            Manifest::from_json(&v.to_string()).unwrap_err()
        };
        broken(&|v| v["achievements"][0]["id"] = "bad id".into());
        broken(&|v| v["achievements"][1]["id"] = "FIRST_BLOOD".into());
        broken(&|v| v["achievements"][0]["stat"] = "nope".into());
        broken(&|v| v["achievements"][0]["threshold"] = serde_json::Value::Null);
        broken(&|v| v["achievements"][0]["threshold"] = 0.into());
        broken(&|v| v["platforms"]["newgrounds"]["medals"]["NOPE"] = 1.into());
        broken(&|v| v["stats"][0]["typo"] = 1.into());
        assert!(Manifest::from_json(&base.to_string()).is_ok());
    }

    #[test]
    fn the_view_hides_nothing_and_caps_progress() {
        let mut t = Tracker::new(manifest(), None);
        t.add("kills", 250.0, 4).unwrap();
        let v = t.view();
        assert_eq!(v[1].progress, Some((100.0, 100.0)));
        assert_eq!(v[1].unlocked, Some(4));
        assert_eq!(v[2].progress, Some((0.0, 10.0)));
        assert!(v[3].secret && v[3].unlocked.is_none());
    }
}
