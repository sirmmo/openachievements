//! `openachievements`: checks a manifest and turns it into what each platform's portal needs.
//!
//! ```text
//! openachievements check achievements.json
//! openachievements wavedash achievements.json > wavedash-import.json   # Developer Portal → Achievements → Import JSON
//! openachievements wavedash-icons achievements.json [-c wavedash.toml]  # uploads icons with the wavedash CLI
//! openachievements steam achievements.json        # what to enter in Steamworks → Stats & Achievements
//! openachievements newgrounds achievements.json   # medals to create on Newgrounds → API Tools
//! openachievements gamejolt achievements.json     # trophies to create on Game Jolt → Game API
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use openachievements::{Manifest, StatKind};
use serde_json::{json, Value};

const USAGE: &str = "usage: openachievements <check|wavedash|wavedash-icons|steam|newgrounds|gamejolt> <achievements.json> [-c wavedash.toml]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("openachievements: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<String, String> {
    let (cmd, path) = match args {
        [c, p, ..] => (c.as_str(), PathBuf::from(p)),
        _ => return Err(USAGE.into()),
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let m = Manifest::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    match cmd {
        "check" => check(&m, dir),
        "wavedash" => Ok(format!("{:#}\n", wavedash(&m))),
        "wavedash-icons" => {
            let config = match args.iter().position(|a| a == "-c") {
                Some(i) => args.get(i + 1).cloned().ok_or("-c needs a path")?,
                None => "wavedash.toml".into(),
            };
            wavedash_icons(&m, dir, &config)
        }
        "steam" => Ok(steam(&m)),
        "newgrounds" => Ok(newgrounds(&m)),
        "gamejolt" => Ok(gamejolt(&m)),
        _ => Err(USAGE.into()),
    }
}

fn check(m: &Manifest, dir: &Path) -> Result<String, String> {
    let mut out = format!(
        "{}: {} stats, {} achievements",
        m.game,
        m.stats.len(),
        m.achievements.len()
    );
    let secret = m.achievements.iter().filter(|a| a.secret).count();
    if secret > 0 {
        out.push_str(&format!(" ({secret} secret)"));
    }
    let platforms: Vec<&str> = [
        m.platforms.wavedash.as_ref().map(|_| "wavedash"),
        m.platforms.steam.as_ref().map(|_| "steam"),
        m.platforms.newgrounds.as_ref().map(|_| "newgrounds"),
        m.platforms.gamejolt.as_ref().map(|_| "gamejolt"),
    ]
    .into_iter()
    .flatten()
    .collect();
    out.push_str(&format!(
        "; platforms: {}\n",
        if platforms.is_empty() {
            "none (local only)".into()
        } else {
            platforms.join(", ")
        }
    ));
    let mut problems = Vec::new();
    for a in &m.achievements {
        match &a.icon {
            Some(icon) if !dir.join(icon).is_file() => {
                problems.push(format!("{}: icon {icon} not found", a.id))
            }
            None => problems.push(format!(
                "{}: no icon (Steam needs one; Wavedash shows a default)",
                a.id
            )),
            _ => {}
        }
    }
    if let Some(ng) = &m.platforms.newgrounds {
        let missing = m
            .achievements
            .iter()
            .filter(|a| !ng.medals.contains_key(&a.id))
            .count();
        if missing > 0 {
            problems.push(format!(
                "newgrounds: {missing} achievements have no medal id yet"
            ));
        }
    }
    if let Some(gj) = &m.platforms.gamejolt {
        let missing = m
            .achievements
            .iter()
            .filter(|a| !gj.trophies.contains_key(&a.id))
            .count();
        if missing > 0 {
            problems.push(format!(
                "gamejolt: {missing} achievements have no trophy id yet"
            ));
        }
    }
    for p in problems {
        out.push_str(&format!("  note: {p}\n"));
    }
    Ok(out)
}

/// The Developer Portal's bulk-import JSON (Achievements → Add achievement → Import JSON).
/// Items are matched by identifier, so importing again updates them in place.
fn wavedash(m: &Manifest) -> Value {
    json!({
        "achievements": m.achievements.iter().map(|a| json!({
            "identifier": a.id,
            "display_name": a.title,
            "description": a.description,
            "secret": a.secret,
            "stat_requirement": match (&a.stat, a.threshold) {
                (Some(s), Some(t)) => json!({ "stat": s, "threshold": t }),
                _ => Value::Null,
            },
        })).collect::<Vec<_>>(),
        "stats": m.stats.iter().map(|s| json!({ "identifier": s.id, "display_name": s.name })).collect::<Vec<_>>(),
    })
}

/// Uploads each achievement's icon with `wavedash achievement update --image` (the import JSON
/// carries no images). Needs the wavedash CLI on PATH and WAVEDASH_TOKEN set.
fn wavedash_icons(m: &Manifest, dir: &Path, config: &str) -> Result<String, String> {
    let list = Command::new("wavedash")
        .args(["achievement", "list", "--json", "-c", config])
        .output()
        .map_err(|e| format!("cannot run wavedash: {e}"))?;
    if !list.status.success() {
        return Err(format!(
            "wavedash achievement list: {}",
            String::from_utf8_lossy(&list.stderr)
        ));
    }
    let listed: Value = serde_json::from_slice(&list.stdout)
        .map_err(|e| format!("wavedash achievement list: {e}"))?;
    let mut out = String::new();
    for a in &m.achievements {
        let Some(icon) = &a.icon else { continue };
        let found = listed
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["identifier"].as_str() == Some(a.id.as_str()));
        let Some(id) = found.and_then(|x| x["id"].as_str().or(x["_id"].as_str())) else {
            out.push_str(&format!(
                "{}: not on Wavedash yet (import the JSON first)\n",
                a.id
            ));
            continue;
        };
        let image = dir.join(icon);
        let status = Command::new("wavedash")
            .args(["achievement", "update", "-c", config, "--id", id, "--image"])
            .arg(&image)
            .status()
            .map_err(|e| format!("cannot run wavedash: {e}"))?;
        out.push_str(&format!(
            "{}: {}\n",
            a.id,
            if status.success() {
                "icon uploaded"
            } else {
                "upload FAILED"
            }
        ));
    }
    Ok(out)
}

fn steam(m: &Manifest) -> String {
    let mut out = format!("# Steamworks: {}\n\nApp Admin → Stats & Achievements. Enter these, then publish the changes.\n\n", m.game);
    if !m.stats.is_empty() {
        out.push_str("## Stats\n\n| API name | Type | Set by | Increment only | Display name |\n|---|---|---|---|---|\n");
        for s in &m.stats {
            let ty = if s.float { "FLOAT" } else { "INT" };
            let inc = if s.kind == StatKind::Total {
                "yes"
            } else {
                "no"
            };
            out.push_str(&format!(
                "| `{}` | {ty} | Client | {inc} | {} |\n",
                s.id, s.name
            ));
        }
        out.push('\n');
    }
    out.push_str("## Achievements\n\n| API name | Display name | Description | Hidden | Progress stat |\n|---|---|---|---|---|\n");
    for a in &m.achievements {
        let progress = match (&a.stat, a.threshold) {
            (Some(s), Some(t)) => format!("`{s}` 0 → {t}"),
            _ => String::new(),
        };
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {progress} |\n",
            a.id,
            a.title,
            a.description,
            if a.secret { "yes" } else { "no" }
        ));
    }
    out.push_str("\nEach achievement needs two 256 x 256 icons on Steam (achieved, and unachieved: usually a grey copy).\n");
    out
}

fn newgrounds(m: &Manifest) -> String {
    let mut out = format!(
        "# Newgrounds: {}\n\nYour project → API Tools → Medals: create one medal per row (leave encryption off), then copy\neach medal's numeric id into `platforms.newgrounds.medals` in the manifest.\n\n| Achievement | Medal name | Description | Secret | Medal id |\n|---|---|---|---|---|\n",
        m.game
    );
    let ids = m
        .platforms
        .newgrounds
        .as_ref()
        .map(|n| n.medals.clone())
        .unwrap_or_default();
    for a in &m.achievements {
        let id = ids.get(&a.id).map_or("(to fill)".into(), |k| k.to_string());
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {id} |\n",
            a.id,
            a.title,
            a.description,
            if a.secret { "yes" } else { "no" }
        ));
    }
    out
}

fn gamejolt(m: &Manifest) -> String {
    let mut out = format!(
        "# Game Jolt: {}\n\nYour game → Game API → Trophies: create one trophy per row, then copy each trophy's id into\n`platforms.gamejolt.trophies` in the manifest (and the game id and private key from API Settings).\n\n| Achievement | Trophy title | Description | Secret | Trophy id |\n|---|---|---|---|---|\n",
        m.game
    );
    let ids = m
        .platforms
        .gamejolt
        .as_ref()
        .map(|g| g.trophies.clone())
        .unwrap_or_default();
    for a in &m.achievements {
        let id = ids.get(&a.id).map_or("(to fill)".into(), |k| k.to_string());
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {id} |\n",
            a.id,
            a.title,
            a.description,
            if a.secret { "yes" } else { "no" }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Manifest {
        Manifest::from_json(include_str!("../../../examples/demo/achievements.json")).unwrap()
    }

    #[test]
    fn the_wavedash_import_matches_the_portal_format() {
        let v = wavedash(&demo());
        assert_eq!(v["achievements"][1]["identifier"], "HUNTER");
        assert_eq!(
            v["achievements"][1]["stat_requirement"],
            json!({"stat": "monsters_defeated", "threshold": 25.0})
        );
        assert_eq!(v["achievements"][3]["stat_requirement"], Value::Null);
        assert_eq!(v["achievements"][3]["secret"], true);
        assert_eq!(
            v["stats"][1],
            json!({"identifier": "deepest_floor", "display_name": "Deepest floor"})
        );
    }

    #[test]
    fn checklists_name_every_achievement() {
        let m = demo();
        for text in [steam(&m), newgrounds(&m), gamejolt(&m)] {
            for a in &m.achievements {
                assert!(text.contains(&format!("`{}`", a.id)));
            }
        }
        assert!(steam(&m).contains("| `deepest_floor` | INT | Client | no |"));
    }
}
