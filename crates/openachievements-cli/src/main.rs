//! `openachievements`: checks a manifest and turns it into what each platform's portal needs.
//!
//! ```text
//! openachievements check achievements.json
//! openachievements wavedash achievements.json > wavedash-import.json   # Developer Portal → Achievements → Import JSON
//! openachievements wavedash-icons achievements.json [-c wavedash.toml]  # uploads icons with the wavedash CLI
//! openachievements steam achievements.json        # what to enter in Steamworks → Stats & Achievements
//! openachievements newgrounds achievements.json   # medals to create on Newgrounds → API Tools
//! openachievements gamejolt achievements.json     # trophies to create on Game Jolt → Game API
//! openachievements badgecollector achievements.json [--client id] [--origin https://…]… [-o badgecollector/]
//!                                                  # badges, their art and the client for badgecollector.org
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use openachievements::badgecollector::{self as bc, valid_badge_id};
use openachievements::{Manifest, StatKind};
use serde_json::{json, Value};

const USAGE: &str = "usage: openachievements <check|wavedash|wavedash-icons|steam|newgrounds|gamejolt|badgecollector> <achievements.json> [-c wavedash.toml]
       openachievements badgecollector <achievements.json> [--client id] [--name \"Game name\"] [--homepage url]
                                       [--origin https://…]… [--date YYYY-MM-DD] [-o <badgecollector repo>]";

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
        "badgecollector" => badgecollector(&m, dir, &args[2..]),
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
        m.platforms
            .badgecollector
            .as_ref()
            .map(|_| "badgecollector"),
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
    let errors = badge_errors(m);
    if !errors.is_empty() {
        for e in &errors {
            out.push_str(&format!("  error: {e}\n"));
        }
        print!("{out}");
        return Err(format!(
            "{} badge id(s) Badge Collector would refuse",
            errors.len()
        ));
    }
    Ok(out)
}

/// Badge ids Badge Collector would refuse (`^[a-z0-9][a-z0-9-]{1,40}[a-z0-9]$`), and two
/// achievements pinned as the same badge.
fn badge_errors(m: &Manifest) -> Vec<String> {
    let Some(cfg) = &m.platforms.badgecollector else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    let mut seen = std::collections::BTreeMap::new();
    for a in &m.achievements {
        let id = bc::badge_id(cfg, &a.id);
        if !valid_badge_id(&id) {
            let why = if id.len() > 42 {
                format!("{} characters, at most 42", id.len())
            } else {
                "use a-z, 0-9 and -, not first or last".into()
            };
            errors.push(format!(
                "{}: badge id {id:?} is not valid on Badge Collector ({why}): map it under platforms.badgecollector.badges",
                a.id
            ));
        } else if let Some(other) = seen.insert(id.clone(), a.id.clone()) {
            errors.push(format!("{} and {other} are both badge {id:?}", a.id));
        }
    }
    errors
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

/// Options of `badgecollector`.
#[derive(Default)]
struct BcOpts {
    client: Option<String>,
    name: Option<String>,
    homepage: Option<String>,
    origins: Vec<String>,
    date: Option<String>,
    hue: Option<f64>,
    out: Option<PathBuf>,
}

fn bc_opts(args: &[String]) -> Result<BcOpts, String> {
    let mut o = BcOpts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} needs a value"))
        };
        match a.as_str() {
            "--client" => o.client = Some(val()?),
            "--name" => o.name = Some(val()?),
            "--homepage" => o.homepage = Some(val()?),
            "--origin" => {
                let v = val()?;
                if !valid_origin(&v) {
                    return Err(format!(
                        "--origin {v}: an origin is scheme://host[:port], with * only as the first label (https://*.itch.zone)"
                    ));
                }
                o.origins.push(v)
            }
            "--date" => o.date = Some(val()?),
            "--hue" => {
                let v = val()?;
                o.hue = Some(
                    v.parse::<f64>()
                        .ok()
                        .filter(|h| (0.0..360.0).contains(h))
                        .ok_or_else(|| format!("--hue {v}: a number of degrees, 0 to 359"))?,
                )
            }
            "-o" | "--out" => o.out = Some(PathBuf::from(val()?)),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    Ok(o)
}

/// `https://example.com`, `http://localhost:8000`, `https://*.itch.zone`: no path, no trailing /.
fn valid_origin(o: &str) -> bool {
    let Some((scheme, host)) = o.split_once("://") else {
        return false;
    };
    let host = host.strip_prefix("*.").unwrap_or(host);
    matches!(scheme, "http" | "https")
        && !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
        && !host.starts_with('.')
        && !host.ends_with('.')
}

/// Today, as YYYY-MM-DD (UTC).
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A YAML double-quoted string (JSON's escaping is valid YAML).
fn yq(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// One generated file: where it goes in the Badge Collector repo, and its text.
struct Generated {
    path: String,
    text: String,
}

/// Badge definitions, their art and the public client's YAML for Badge Collector.
fn badgecollector(m: &Manifest, dir: &Path, args: &[String]) -> Result<String, String> {
    let o = bc_opts(args)?;
    let cfg = match (&m.platforms.badgecollector, &o.client) {
        (Some(c), None) => c.clone(),
        (Some(c), Some(id)) => openachievements::manifest::BadgeCollector {
            client: id.clone(),
            ..c.clone()
        },
        (None, Some(id)) => openachievements::manifest::BadgeCollector {
            client: id.clone(),
            ..Default::default()
        },
        (None, None) => {
            return Err("the manifest has no platforms.badgecollector: give --client".into())
        }
    };
    if !bc::valid_client_id(&cfg.client) {
        return Err(format!(
            "client id {:?}: use 3 to 32 of a-z, 0-9 and -",
            cfg.client
        ));
    }
    let with_cfg = Manifest {
        platforms: openachievements::manifest::Platforms {
            badgecollector: Some(cfg.clone()),
            ..m.platforms.clone()
        },
        ..m.clone()
    };
    let errors = badge_errors(&with_cfg);
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let date = o.date.clone().unwrap_or_else(today);
    let name = o.name.clone().unwrap_or_else(|| m.game.clone());
    let mut files = Vec::new();
    let mut palette = Palette::of(&cfg.client);
    if let Some(h) = o.hue {
        palette.hue = h;
    }
    for (i, a) in m.achievements.iter().enumerate() {
        let id = bc::badge_id(&cfg, &a.id);
        let svg = badge_svg(m, a, i, &palette, dir);
        files.push(Generated {
            path: format!("static/img/badges/{id}.svg"),
            text: svg,
        });
        files.push(Generated {
            path: format!("content/badges/{id}.md"),
            text: badge_md(m, a, &id, &cfg.client, &name, &date),
        });
    }
    files.push(Generated {
        path: format!("data/clients/{}.yaml", cfg.client),
        text: client_yaml(&cfg.client, &name, o.homepage.as_deref(), &o.origins, &date),
    });
    let Some(out) = o.out else {
        let mut s = String::new();
        for f in files {
            s.push_str(&format!("==> {} <==\n{}\n", f.path, f.text));
        }
        return Ok(s);
    };
    let mut report = String::new();
    for f in files {
        let path = out.join(&f.path);
        // A file written before keeps its created_at.
        let text = match std::fs::read_to_string(&path) {
            Ok(old) => keep_created_at(&old, &f.text),
            Err(_) => f.text,
        };
        let state = match std::fs::read_to_string(&path) {
            Ok(old) if old == text => "unchanged",
            Ok(_) => "updated",
            Err(_) => "written",
        };
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        std::fs::write(&path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
        report.push_str(&format!("{state}: {}\n", f.path));
    }
    Ok(report)
}

fn keep_created_at(old: &str, new: &str) -> String {
    let find = |t: &str| {
        t.lines()
            .find(|l| l.starts_with("created_at:"))
            .map(str::to_string)
    };
    match (find(old), find(new)) {
        (Some(o), Some(n)) => new.replacen(&n, &o, 1),
        _ => new.to_string(),
    }
}

fn number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        let s = format!("{}", v as i64);
        // 1000 → 1,000
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 3 == 0 && c.is_ascii_digit() {
                out.push(',');
            }
            out.push(c);
        }
        out
    } else {
        format!("{v}")
    }
}

fn badge_md(
    m: &Manifest,
    a: &openachievements::Achievement,
    id: &str,
    client: &str,
    game: &str,
    date: &str,
) -> String {
    let (description, criteria) = if a.secret {
        (
            format!("A secret achievement in {game}."),
            format!(
                "Reported by {game} when the player unlocks one of its secret achievements ({}). What it takes stays secret until it is earned.",
                a.id
            ),
        )
    } else {
        let how = match (&a.stat, a.threshold) {
            (Some(s), Some(t)) => {
                let stat = m.stat(s).map_or(s.as_str(), |s| s.name.as_str());
                format!(": {stat} reaches {}", number(t))
            }
            _ => String::new(),
        };
        (
            a.description.clone(),
            format!(
                "Reported by {game} when the player unlocks the achievement \"{}\" ({}){how}.",
                a.title, a.id
            ),
        )
    };
    let mut tags = vec![client.to_string(), "game".into(), "achievement".into()];
    if a.secret {
        tags.push("secret".into());
    }
    if a.stat.is_some() {
        tags.push("milestone".into());
    }
    format!(
        "---\nid: {id}\nname: {}\ndescription: {}\nimage: /img/badges/{id}.svg\nissuers: [{client}]\nrepeatable: false\ncriteria: >\n  {}\ntags: [{}]\ncreated_at: {date}\nschema: 1\n---\n\nAn achievement in {game}, pinned here by the game itself: {game} is a public game client, so the award is reported by the game from the player's browser rather than certified by a server.\n",
        yq(&a.title),
        yq(&description),
        criteria,
        tags.join(", ")
    )
}

fn client_yaml(
    client: &str,
    name: &str,
    homepage: Option<&str>,
    origins: &[String],
    date: &str,
) -> String {
    let mut s = format!(
        "id: {client}\nname: {}\nhomepage: {}\nowner_contact: \"set on registration, not stored\"\n# A public game client: a browser game, which cannot keep a key. It awards without one, from\n# the origins below only, and only badges whose issuers name it; its awards show as reported\n# by the game.\npublic: true\napi_key_hash: null\nhash_scheme: email-sha256\norigins:\n",
        yq(name),
        yq(homepage.unwrap_or(""))
    );
    if origins.is_empty() {
        s.push_str("  []\n");
        s = s.replace("origins:\n  []\n", "origins: []\n");
    }
    for o in origins {
        s.push_str(&format!("  - {}\n", yq(o)));
    }
    s.push_str(&format!("created_at: {date}\nrevoked: false\nschema: 1\n"));
    s
}

/// A game's style: one hue (from the client id, or `--hue`), three shades of it for the badges,
/// and one of two shield shapes.
struct Palette {
    hue: f64,
    pointed: bool,
}

impl Palette {
    fn of(client: &str) -> Palette {
        // FNV-1a, for a hue that stays the same for the same game.
        let mut h: u32 = 0x811c_9dc5;
        for b in client.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(0x0100_0193);
        }
        Palette {
            hue: f64::from(h % 360),
            pointed: (h >> 9) & 1 == 1,
        }
    }

    /// (field, ink, light) for the i-th badge: the hue swings a little from badge to badge.
    fn colours(&self, i: usize) -> (String, String, String) {
        let h = (self.hue + [0.0, 24.0, -20.0][i % 3]).rem_euclid(360.0);
        (hsl(h, 0.55, 0.6), hsl(h, 0.6, 0.19), hsl(h, 0.7, 0.94))
    }
}

fn hsl(h: f64, s: f64, l: f64) -> String {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", to(r), to(g), to(b))
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                out.push(T[(n >> (18 - 6 * k)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The two shields of Badge Collector's own badges, and the band across the top of each.
const SHIELD: &str = "M22 14 L106 14 L106 62 Q106 98 64 118 Q22 98 22 62 Z";
const SHIELD_BAND: &str = "M22 14 L106 14 L106 28 L22 28 Z";
const POINTED: &str = "M64 8 L116 24 L116 70 Q116 100 64 120 Q12 100 12 70 L12 24 Z";
const POINTED_BAND: &str = "M12 24 L64 8 L116 24 L116 37 L64 21 L12 37 Z";

/// A badge in Badge Collector's style: a shield in two colours with a medallion. The medallion
/// holds the achievement's icon when it has a PNG one, else the title's initial; stat
/// achievements get one pip per tier (their rank among the stat's thresholds), secret ones a star.
fn badge_svg(
    m: &Manifest,
    a: &openachievements::Achievement,
    i: usize,
    palette: &Palette,
    dir: &Path,
) -> String {
    let (field, ink, light) = palette.colours(i);
    let (shield, band) = if palette.pointed {
        (POINTED, POINTED_BAND)
    } else {
        (SHIELD, SHIELD_BAND)
    };
    let clip = format!("clip-{}", a.id.to_ascii_lowercase().replace('_', "-"));
    let icon = a
        .icon
        .as_ref()
        .filter(|p| p.to_ascii_lowercase().ends_with(".png"))
        .and_then(|p| std::fs::read(dir.join(p)).ok());
    let mut g = String::new();
    // A band across the top, and a chevron below the medallion.
    g.push_str(&format!(
        "    <path d=\"{band}\" fill=\"{ink}\" opacity=\".22\"/>\n    <path d=\"M0 92 L64 106 L128 92 L128 128 L0 128 Z\" fill=\"{ink}\" opacity=\".18\"/>\n"
    ));
    match icon {
        Some(png) => {
            g.push_str(&format!(
                "    <clipPath id=\"{clip}-m\"><circle cx=\"64\" cy=\"60\" r=\"27\"/></clipPath>\n    <circle cx=\"64\" cy=\"60\" r=\"28.5\" fill=\"{light}\" stroke=\"{ink}\" stroke-width=\"2.5\"/>\n    <image href=\"data:image/png;base64,{}\" x=\"37\" y=\"33\" width=\"54\" height=\"54\" clip-path=\"url(#{clip}-m)\" preserveAspectRatio=\"xMidYMid slice\"/>\n",
                base64(&png)
            ));
        }
        None => {
            let initial = a
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .map_or("★".to_string(), |c| c.to_uppercase().to_string());
            g.push_str(&format!(
                "    <circle cx=\"64\" cy=\"60\" r=\"27\" fill=\"{light}\" stroke=\"{ink}\" stroke-width=\"2.5\"/>\n    <circle cx=\"64\" cy=\"60\" r=\"21\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"1.2\" stroke-dasharray=\"2 3\" opacity=\".6\"/>\n    <text x=\"64\" y=\"71\" text-anchor=\"middle\" font-family=\"Georgia, 'Times New Roman', serif\" font-weight=\"700\" font-size=\"32\" fill=\"{ink}\">{}</text>\n",
                xml(&initial)
            ));
        }
    }
    if let (Some(s), Some(t)) = (&a.stat, a.threshold) {
        let mut ts: Vec<f64> = m
            .achievements
            .iter()
            .filter(|x| x.stat.as_deref() == Some(s.as_str()))
            .filter_map(|x| x.threshold)
            .collect();
        ts.sort_by(|x, y| x.total_cmp(y));
        ts.dedup();
        let tier = ts.iter().position(|&x| x == t).map_or(1, |p| p + 1).min(5);
        let x0 = 64.0 - (tier as f64 - 1.0) * 5.0;
        for k in 0..tier {
            g.push_str(&format!(
                "    <circle cx=\"{}\" cy=\"98\" r=\"3.5\" fill=\"{light}\" stroke=\"{ink}\" stroke-width=\"1.5\"/>\n",
                x0 + 10.0 * k as f64
            ));
        }
    }
    if a.secret {
        g.push_str(&format!(
            "    <path d=\"M64 88 L66.6 94.4 L73.4 94.6 L68 98.8 L70 105.4 L64 101.4 L58 105.4 L60 98.8 L54.6 94.6 L61.4 94.4 Z\" fill=\"{light}\" stroke=\"{ink}\" stroke-width=\"1.5\" stroke-linejoin=\"round\"/>\n"
        ));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 128 128\" width=\"128\" height=\"128\">\n  <title>{}</title>\n  <defs>\n    <clipPath id=\"{clip}\"><path d=\"{shield}\"/></clipPath>\n  </defs>\n  <path d=\"{shield}\" fill=\"{field}\"/>\n  <g clip-path=\"url(#{clip})\">\n{g}  </g>\n  <path d=\"{shield}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"3\"/>\n</svg>\n",
        xml(&a.title)
    )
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

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn badge_collector_files_are_generated() {
        let m = demo();
        let dir = Path::new("../../examples/demo");
        let out = badgecollector(
            &m,
            dir,
            &args(&[
                "--client",
                "demo-game",
                "--name",
                "Demo: the game",
                "--origin",
                "https://ingmmo.com",
                "--origin",
                "https://*.itch.zone",
                "--date",
                "2026-11-27",
            ]),
        )
        .unwrap();
        assert!(out.contains("==> content/badges/demo-game-hunter.md <=="));
        assert!(out.contains("==> static/img/badges/demo-game-hunter.svg <=="));
        assert!(out.contains("issuers: [demo-game]\nrepeatable: false\n"));
        assert!(out.contains("name: \"Demo: the game\""));
        assert!(out.contains("Monsters defeated reaches 25"));
        assert!(out.contains("created_at: 2026-11-27"));
        assert!(out.contains("public: true\napi_key_hash: null"));
        assert!(out.contains("origins:\n  - \"https://ingmmo.com\"\n  - \"https://*.itch.zone\"\n"));
        assert!(badgecollector(
            &m,
            dir,
            &args(&["--client", "demo-game", "--origin", "https://x/y"])
        )
        .is_err());
        assert!(badgecollector(&m, dir, &args(&[])).is_err());
    }

    #[test]
    fn long_badge_ids_are_reported() {
        let mut m = demo();
        m.platforms.badgecollector = Some(openachievements::manifest::BadgeCollector {
            client: "a-rather-long-client-name-for-a-game".into(),
            ..Default::default()
        });
        let errors = badge_errors(&m);
        assert_eq!(errors.len(), m.achievements.len());
        assert!(errors[0].contains("at most 42"));
        m.platforms.badgecollector.as_mut().unwrap().client = "demo".into();
        assert!(badge_errors(&m).is_empty());
    }

    #[test]
    fn helpers() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(number(1000.0), "1,000");
        assert_eq!(number(25.0), "25");
        assert_eq!(hsl(0.0, 1.0, 0.5), "#ff0000");
        assert!(valid_origin("https://*.builds.wavedashcdn.com"));
        assert!(valid_origin("http://localhost:8000"));
        assert!(!valid_origin("https://ingmmo.com/"));
        assert!(!valid_origin("ingmmo.com"));
        assert_eq!(today().len(), 10);
        assert_eq!(
            keep_created_at("a\ncreated_at: 2020-01-01\n", "a\ncreated_at: 2026-11-27\n"),
            "a\ncreated_at: 2020-01-01\n"
        );
    }
}
