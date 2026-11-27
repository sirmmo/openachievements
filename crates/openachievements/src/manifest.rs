//! The manifest: a game's stats and achievements, written once (usually `achievements.json`),
//! plus how each platform names them.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Error;

/// Everything a game can earn, and where it is reported.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The game's short name, e.g. `opendorf`: it keys the saved progress.
    pub game: String,
    /// Numbers that only grow: things counted, or a best.
    #[serde(default)]
    pub stats: Vec<Stat>,
    /// Milestones, unlocked by the game or by a stat reaching a threshold.
    pub achievements: Vec<Achievement>,
    /// Per-platform settings; a platform left out is not used.
    #[serde(default)]
    pub platforms: Platforms,
}

/// A number kept per player.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Stat {
    /// Identifier, e.g. `tiles_dug`: letters, digits and `_`.
    pub id: String,
    /// What players see, e.g. "Tiles dug".
    pub name: String,
    /// `total` (the default) counts up with `add`; `best` keeps the highest value `set` reports.
    #[serde(default)]
    pub kind: StatKind,
    /// A fractional value (Steam keeps FLOAT and INT stats apart); whole numbers otherwise.
    #[serde(default, skip_serializing_if = "is_false")]
    pub float: bool,
}

/// How a stat changes. Either way it never goes down, so copies on two devices or platforms
/// merge by keeping the higher value.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StatKind {
    /// A running count: `add` adds to it.
    #[default]
    Total,
    /// A record: `set` keeps the highest value it is given.
    Best,
}

/// A milestone.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Achievement {
    /// Identifier, e.g. `FIRST_WIN`: letters, digits and `_`. Wavedash and Steam use it as is.
    pub id: String,
    pub title: String,
    pub description: String,
    /// Hidden from the list until unlocked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub secret: bool,
    /// Icon path, relative to the manifest (PNG, 256 x 256 or more, square).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Unlocks by itself when this stat reaches `threshold`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
}

/// Which platforms a game reports to.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Platforms {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wavedash: Option<Wavedash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam: Option<Steam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newgrounds: Option<Newgrounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamejolt: Option<GameJolt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badgecollector: Option<BadgeCollector>,
}

/// Wavedash (wavedash.com): stats and achievements use the manifest's identifiers.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Wavedash {
    /// The Wavedash project id (`game_id` in wavedash.toml); for the tools only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
}

/// Steam: stats and achievements use the manifest's identifiers as their API names.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Steam {
    pub app_id: u32,
}

/// Newgrounds: medals have numeric ids Newgrounds assigns.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Newgrounds {
    /// The App ID from the project's API Tools page, e.g. `"12345:AbCdEf"`.
    pub app_id: String,
    /// Achievement id → medal id. Achievements left out are not reported to Newgrounds.
    #[serde(default)]
    pub medals: BTreeMap<String, u64>,
}

/// Game Jolt: trophies have numeric ids Game Jolt assigns.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GameJolt {
    pub game_id: u64,
    /// The private key from Game API → API Settings. It signs requests; a browser game ships
    /// it in the page, as every Game Jolt web game does.
    pub private_key: String,
    /// Achievement id → trophy id. Achievements left out are not reported to Game Jolt.
    #[serde(default)]
    pub trophies: BTreeMap<String, u64>,
}

/// Badge Collector (badgecollector.org): each achievement can be pinned as a badge on the
/// player's wall, once the player opts in with an email (only its hash leaves the device).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BadgeCollector {
    /// The game's client id on Badge Collector (`data/clients/<client>.yaml`), e.g. `opendorf`.
    pub client: String,
    /// The relay Worker; [`crate::badgecollector::WORKER`] when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    /// Achievement id → badge id, where the default (`<client>-<id lowercased, _ as ->`) does
    /// not fit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub badges: BTreeMap<String, String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Manifest {
    /// Reads and checks a manifest.
    pub fn from_json(text: &str) -> Result<Manifest, Error> {
        let m: Manifest = serde_json::from_str(text).map_err(|e| Error::Manifest(e.to_string()))?;
        m.check()?;
        Ok(m)
    }

    /// Checks identifiers, references and thresholds.
    pub fn check(&self) -> Result<(), Error> {
        let bad = |msg: String| Err(Error::Manifest(msg));
        if self.game.is_empty() {
            return bad("`game` is empty".into());
        }
        let mut stats = BTreeSet::new();
        for s in &self.stats {
            if !valid_id(&s.id) {
                return bad(format!("stat id {:?}: use letters, digits and _", s.id));
            }
            if !stats.insert(s.id.as_str()) {
                return bad(format!("stat {:?} is defined twice", s.id));
            }
        }
        let mut ids = BTreeSet::new();
        for a in &self.achievements {
            if !valid_id(&a.id) {
                return bad(format!(
                    "achievement id {:?}: use letters, digits and _",
                    a.id
                ));
            }
            if !ids.insert(a.id.as_str()) {
                return bad(format!("achievement {:?} is defined twice", a.id));
            }
            if a.title.trim().is_empty() || a.description.trim().is_empty() {
                return bad(format!(
                    "achievement {:?} needs a title and a description",
                    a.id
                ));
            }
            match (&a.stat, a.threshold) {
                (None, None) => {}
                (Some(s), Some(t)) => {
                    if !stats.contains(s.as_str()) {
                        return bad(format!("achievement {:?}: no stat {:?}", a.id, s));
                    }
                    if !(t.is_finite() && t > 0.0) {
                        return bad(format!(
                            "achievement {:?}: the threshold must be above 0",
                            a.id
                        ));
                    }
                }
                _ => {
                    return bad(format!(
                        "achievement {:?}: `stat` and `threshold` go together",
                        a.id
                    ))
                }
            }
        }
        if let Some(ng) = &self.platforms.newgrounds {
            for k in ng.medals.keys() {
                if !ids.contains(k.as_str()) {
                    return bad(format!("newgrounds medal for unknown achievement {k:?}"));
                }
            }
        }
        if let Some(gj) = &self.platforms.gamejolt {
            for k in gj.trophies.keys() {
                if !ids.contains(k.as_str()) {
                    return bad(format!("gamejolt trophy for unknown achievement {k:?}"));
                }
            }
        }
        if let Some(bc) = &self.platforms.badgecollector {
            if !crate::badgecollector::valid_client_id(&bc.client) {
                return bad(format!(
                    "badgecollector client {:?}: use 3 to 32 of a-z, 0-9 and -",
                    bc.client
                ));
            }
            for k in bc.badges.keys() {
                if !ids.contains(k.as_str()) {
                    return bad(format!(
                        "badgecollector badge for unknown achievement {k:?}"
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn stat(&self, id: &str) -> Option<&Stat> {
        self.stats.iter().find(|s| s.id == id)
    }

    pub fn achievement(&self, id: &str) -> Option<&Achievement> {
        self.achievements.iter().find(|a| a.id == id)
    }
}
