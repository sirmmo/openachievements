//! Badge Collector (<https://badgecollector.org>): achievements pinned as badges on a public wall
//! the player owns, through the relay Worker's `POST /award`.
//!
//! Badge Collector knows a player only by `email_hash = sha256(lowercase(nfc(email)))`, and their
//! wall is [`wall`]`(email_hash)`. It is write-only: nothing is read back, so a host merges an
//! empty [`crate::Remote`] for the account `badgecollector:<email_hash>` and then sends what
//! [`crate::Tracker::pending`] lists, every unlock once.
//!
//! Two ways to be let in:
//!
//! * a **public game client** (a browser game, which cannot keep a key): no key, the request's
//!   `Origin` must be one the client registered, and each badge must name the client in its
//!   `issuers`. Badge Collector shows these awards as reported by the game.
//! * a **keyed client** (a desktop game or a server holding a `bk_*` key): the key goes as a
//!   bearer token.

use serde_json::{json, Value};

use crate::http::HttpRequest;
use crate::manifest::BadgeCollector;
use crate::Error;

/// The relay Worker used when the manifest names none.
pub const WORKER: &str = "https://badgecollector-worker.sirmmo.workers.dev";

/// The public site.
pub const SITE: &str = "https://badgecollector.org";

fn slug(s: &str, min: usize, max: usize) -> bool {
    let b = s.as_bytes();
    let inner = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    b.len() >= min
        && b.len() <= max
        && inner(&b[0])
        && inner(&b[b.len() - 1])
        && b.iter().all(|c| inner(c) || *c == b'-')
}

/// Badge Collector's badge ids: `^[a-z0-9][a-z0-9-]{1,40}[a-z0-9]$` (3 to 42 characters).
pub fn valid_badge_id(id: &str) -> bool {
    slug(id, 3, 42)
}

/// Badge Collector's client ids: `^[a-z0-9][a-z0-9-]{1,30}[a-z0-9]$` (3 to 32 characters).
pub fn valid_client_id(id: &str) -> bool {
    slug(id, 3, 32)
}

/// 64 lowercase hex characters.
pub fn valid_email_hash(h: &str) -> bool {
    h.len() == 64
        && h.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// The badge an achievement is pinned as: the manifest's mapping, else
/// `<client>-<id lowercased, _ as ->` (`FIRST_X` in `opendorf` → `opendorf-first-x`).
pub fn badge_id(cfg: &BadgeCollector, achievement: &str) -> String {
    if let Some(b) = cfg.badges.get(achievement) {
        return b.clone();
    }
    format!(
        "{}-{}",
        cfg.client,
        achievement.to_ascii_lowercase().replace('_', "-")
    )
}

/// The relay Worker's base URL, without a trailing `/`.
pub fn worker(cfg: &BadgeCollector) -> String {
    cfg.worker
        .as_deref()
        .unwrap_or(WORKER)
        .trim_end_matches('/')
        .to_string()
}

/// The player's wall.
pub fn wall(email_hash: &str) -> String {
    format!("{SITE}/m/{email_hash}/")
}

/// Pins one achievement's badge for a player. `evidence` is a URL (a browser game's page);
/// `api_key` is a keyed client's `bk_*` key, `None` for a public game client (the browser then
/// sends its `Origin` itself).
pub fn award(
    cfg: &BadgeCollector,
    achievement: &str,
    email_hash: &str,
    evidence: Option<&str>,
    api_key: Option<&str>,
) -> Result<HttpRequest, Error> {
    let badge = badge_id(cfg, achievement);
    if !valid_badge_id(&badge) {
        return Err(Error::Platform(format!(
            "badgecollector: {achievement}: badge id {badge:?} is not valid there (map it under platforms.badgecollector.badges)"
        )));
    }
    let email_hash = email_hash.to_ascii_lowercase();
    if !valid_email_hash(&email_hash) {
        return Err(Error::Platform(
            "badgecollector: the email hash must be 64 hex characters".into(),
        ));
    }
    let mut body = json!({
        "client_id": cfg.client,
        "badge_id": badge,
        "email_hash": email_hash,
    });
    if let Some(e) = evidence.filter(|e| !e.is_empty()) {
        body["evidence"] = json!(e);
    }
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if let Some(k) = api_key {
        headers.push(("Authorization".into(), format!("Bearer {k}")));
    }
    Ok(HttpRequest {
        method: "POST".into(),
        url: format!("{}/award", worker(cfg)),
        headers,
        body: Some(body.to_string()),
    })
}

/// The answer to [`award`], from its HTTP status and body: `Ok` once Badge Collector has the
/// award, including when it already had it (`duplicate`, or 409). The award shows on the wall
/// a few minutes later, when the site has rebuilt.
pub fn parse_award(status: u16, body: &str) -> Result<(), Error> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if status == 409 || v["duplicate"].as_bool() == Some(true) {
        return Ok(());
    }
    if (200..300).contains(&status) && v["ok"].as_bool() != Some(false) {
        return Ok(());
    }
    let why = v["error"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| body.chars().take(200).collect());
    Err(Error::Response(format!("badgecollector: {status} {why}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Manifest;
    use crate::{Op, Platform, Remote, Tracker};

    fn cfg() -> BadgeCollector {
        BadgeCollector {
            client: "opendorf".into(),
            worker: None,
            badges: [("RIVER_MOUTH".to_string(), "opendorf-estuary".to_string())].into(),
        }
    }

    #[test]
    fn badge_ids_follow_badge_collector_rules() {
        let c = cfg();
        assert_eq!(badge_id(&c, "FIRST_X"), "opendorf-first-x");
        assert_eq!(badge_id(&c, "RIVER_MOUTH"), "opendorf-estuary");
        assert!(valid_badge_id("opendorf-first-x"));
        assert!(!valid_badge_id("opendorf-first-x-"));
        assert!(!valid_badge_id("ab"));
        assert!(!valid_badge_id(&format!("a{}", "b".repeat(42))));
        assert!(valid_badge_id(&format!("a{}", "b".repeat(41))));
        assert!(!valid_badge_id("Opendorf"));
        assert!(!valid_badge_id("open_dorf"));
        assert!(valid_client_id("opendorf"));
        assert!(!valid_client_id(&"a".repeat(33)));
    }

    #[test]
    fn an_award_is_a_post_without_a_key_for_a_public_client() {
        let hash = "ab".repeat(32);
        let r = award(
            &cfg(),
            "FIRST_X",
            &hash,
            Some("https://ingmmo.com/opendorf/"),
            None,
        )
        .unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, format!("{WORKER}/award"));
        assert!(!r.headers.iter().any(|(k, _)| k == "Authorization"));
        let body: Value = serde_json::from_str(r.body.as_deref().unwrap()).unwrap();
        assert_eq!(
            body,
            json!({"client_id": "opendorf", "badge_id": "opendorf-first-x", "email_hash": hash,
                   "evidence": "https://ingmmo.com/opendorf/"})
        );
        let mut c = cfg();
        c.worker = Some("http://localhost:9/".into());
        let r = award(&c, "FIRST_X", &hash.to_uppercase(), None, Some("bk_x")).unwrap();
        assert_eq!(r.url, "http://localhost:9/award");
        assert!(r
            .headers
            .contains(&("Authorization".into(), "Bearer bk_x".into())));
        assert!(r.body.unwrap().contains(&hash));
        assert!(award(&cfg(), "FIRST_X", "nothex", None, None).is_err());
        assert!(award(&cfg(), &"X".repeat(40), &hash, None, None).is_err());
    }

    #[test]
    fn duplicates_count_as_done() {
        assert!(parse_award(200, r#"{"ok":true}"#).is_ok());
        assert!(parse_award(200, r#"{"ok":true,"duplicate":true}"#).is_ok());
        assert!(parse_award(409, "").is_ok());
        assert!(
            parse_award(403, r#"{"ok":false,"error":"origin not allowed"}"#)
                .unwrap_err()
                .to_string()
                .contains("origin not allowed")
        );
        assert!(parse_award(429, "slow down").is_err());
        assert!(parse_award(200, r#"{"ok":false,"error":"x"}"#).is_err());
    }

    #[test]
    fn every_unlock_is_pending_once_the_account_is_linked() {
        let m = Manifest::from_json(
            r#"{"game": "g", "achievements": [
                {"id": "A", "title": "A", "description": "a"},
                {"id": "B", "title": "B", "description": "b"},
                {"id": "TOO_LONG_TO_BE_A_BADGE_ID_ON_BADGE_COLLECTOR", "title": "C", "description": "c"}],
              "platforms": {"badgecollector": {"client": "game"}}}"#,
        )
        .unwrap();
        let mut t = Tracker::new(m, None);
        t.unlock("A", 1).unwrap();
        t.unlock("TOO_LONG_TO_BE_A_BADGE_ID_ON_BADGE_COLLECTOR", 1)
            .unwrap();
        let account = format!("badgecollector:{}", "0".repeat(64));
        assert!(t.pending(Platform::BadgeCollector, &account).is_empty());
        t.merge(&account, &Remote::default(), 2);
        let ops = t.pending(Platform::BadgeCollector, &account);
        assert_eq!(
            ops,
            vec![Op::Unlock {
                id: "A".into(),
                key: None
            }]
        );
        t.done(&account, &ops[0]);
        t.unlock("B", 3).unwrap();
        // Merging again (the next sync) keeps what was sent.
        t.merge(&account, &Remote::default(), 4);
        assert_eq!(t.pending(Platform::BadgeCollector, &account).len(), 1);
        // Stopping forgets the account (and so the hash) entirely.
        t.forget(&account);
        assert!(!t.progress().synced.contains_key(&account));
        assert!(t.pending(Platform::BadgeCollector, &account).is_empty());
    }

    #[test]
    fn the_manifest_checks_the_client_and_the_mapping() {
        let base = |p: &str| {
            format!(
                r#"{{"game": "g", "achievements": [{{"id": "A", "title": "A", "description": "a"}}],
                    "platforms": {{"badgecollector": {p}}}}}"#
            )
        };
        assert!(Manifest::from_json(&base(r#"{"client": "g-1x"}"#)).is_ok());
        assert!(Manifest::from_json(&base(r#"{"client": "G"}"#)).is_err());
        assert!(
            Manifest::from_json(&base(r#"{"client": "ggg", "badges": {"B": "ggg-b"}}"#)).is_err()
        );
        assert!(Manifest::from_json(&base(r#"{"client": "ggg", "typo": 1}"#)).is_err());
        let m = Manifest::from_json(&base(
            r#"{"client": "ggg", "worker": "http://localhost:1", "badges": {"A": "ggg-a"}}"#,
        ))
        .unwrap();
        assert_eq!(
            m.platforms.badgecollector.unwrap().worker.as_deref(),
            Some("http://localhost:1")
        );
    }
}
