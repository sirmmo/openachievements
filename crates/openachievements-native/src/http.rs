//! Newgrounds, Game Jolt and Badge Collector over HTTP (blocking, through ureq).

use openachievements::http::HttpRequest;
use openachievements::{
    badgecollector, gamejolt, newgrounds, Error, Manifest, Op, Platform, Remote,
};

use crate::Backend;

/// Sends a request; answers its status and body, whatever the status.
fn send_status(req: &HttpRequest) -> Result<(u16, String), Error> {
    let mut r = ureq::request(&req.method, &req.url);
    for (k, v) in &req.headers {
        r = r.set(k, v);
    }
    let resp = match &req.body {
        Some(b) => r.send_string(b),
        None => r.call(),
    };
    let resp = match resp {
        Ok(resp) | Err(ureq::Error::Status(_, resp)) => resp,
        Err(e) => return Err(Error::Response(e.to_string())),
    };
    let status = resp.status();
    let body = resp
        .into_string()
        .map_err(|e| Error::Response(e.to_string()))?;
    Ok((status, body))
}

fn send(req: &HttpRequest) -> Result<String, Error> {
    let mut r = ureq::request(&req.method, &req.url);
    for (k, v) in &req.headers {
        r = r.set(k, v);
    }
    let resp = match &req.body {
        Some(b) => r.send_string(b),
        None => r.call(),
    };
    match resp {
        Ok(resp) => resp
            .into_string()
            .map_err(|e| Error::Response(e.to_string())),
        // Game Jolt answers failures with a JSON body and an error status.
        Err(ureq::Error::Status(_, resp)) => resp
            .into_string()
            .map_err(|e| Error::Response(e.to_string())),
        Err(e) => Err(Error::Response(e.to_string())),
    }
}

/// Newgrounds medals for a signed-in session (`ngio_session_id`, or one from App.startSession).
pub struct NewgroundsBackend {
    session: String,
    user: Option<String>,
}

impl NewgroundsBackend {
    pub fn new(session: impl Into<String>) -> NewgroundsBackend {
        NewgroundsBackend {
            session: session.into(),
            user: None,
        }
    }
}

fn ng(m: &Manifest) -> Result<&openachievements::manifest::Newgrounds, Error> {
    m.platforms
        .newgrounds
        .as_ref()
        .ok_or_else(|| Error::Platform("the manifest has no newgrounds platform".into()))
}

impl Backend for NewgroundsBackend {
    fn platform(&self) -> Platform {
        Platform::Newgrounds
    }
    fn account(&self) -> String {
        format!("newgrounds:{}", self.user.as_deref().unwrap_or("?"))
    }
    fn read(&mut self, m: &Manifest) -> Result<Remote, Error> {
        let cfg = ng(m)?;
        let (user, remote) =
            newgrounds::parse_read(cfg, &send(&newgrounds::read(cfg, &self.session))?)?;
        self.user = Some(user);
        Ok(remote)
    }
    fn write(&mut self, m: &Manifest, op: &Op) -> Result<(), Error> {
        let Op::Unlock {
            key: Some(medal), ..
        } = op
        else {
            return Ok(());
        };
        newgrounds::parse_unlock(&send(&newgrounds::unlock(ng(m)?, &self.session, *medal))?)
    }
}

/// Game Jolt trophies for a player (`gjapi_username` and `gjapi_token`).
pub struct GameJoltBackend {
    user: String,
    token: String,
}

impl GameJoltBackend {
    pub fn new(user: impl Into<String>, token: impl Into<String>) -> GameJoltBackend {
        GameJoltBackend {
            user: user.into(),
            token: token.into(),
        }
    }
}

fn gj(m: &Manifest) -> Result<&openachievements::manifest::GameJolt, Error> {
    m.platforms
        .gamejolt
        .as_ref()
        .ok_or_else(|| Error::Platform("the manifest has no gamejolt platform".into()))
}

impl Backend for GameJoltBackend {
    fn platform(&self) -> Platform {
        Platform::GameJolt
    }
    fn account(&self) -> String {
        format!("gamejolt:{}", self.user)
    }
    fn read(&mut self, m: &Manifest) -> Result<Remote, Error> {
        let cfg = gj(m)?;
        gamejolt::parse_read(cfg, &send(&gamejolt::read(cfg, &self.user, &self.token))?)
    }
    fn write(&mut self, m: &Manifest, op: &Op) -> Result<(), Error> {
        let Op::Unlock {
            key: Some(trophy), ..
        } = op
        else {
            return Ok(());
        };
        gamejolt::parse_unlock(&send(&gamejolt::unlock(
            gj(m)?,
            &self.user,
            &self.token,
            *trophy,
        ))?)
    }
}

/// Badge Collector, for a keyed client: a desktop game or a server holding a `bk_*` key (a browser
/// game is a public client instead, through `openachievements.js`). The game gives the player's
/// `email_hash = sha256(lowercase(nfc(email)))`, never the email. Badge Collector is
/// write-only: every unlock is sent once, and a duplicate counts as sent.
pub struct BadgeCollectorBackend {
    api_key: String,
    email_hash: String,
    evidence: Option<String>,
}

impl BadgeCollectorBackend {
    pub fn new(api_key: impl Into<String>, email_hash: impl Into<String>) -> BadgeCollectorBackend {
        BadgeCollectorBackend {
            api_key: api_key.into(),
            email_hash: email_hash.into().to_ascii_lowercase(),
            evidence: None,
        }
    }

    /// A URL sent with each award as its evidence (e.g. the game's page).
    pub fn evidence(mut self, url: impl Into<String>) -> BadgeCollectorBackend {
        self.evidence = Some(url.into());
        self
    }

    /// The player's wall on badgecollector.org.
    pub fn wall(&self) -> String {
        badgecollector::wall(&self.email_hash)
    }
}

fn bc(m: &Manifest) -> Result<&openachievements::manifest::BadgeCollector, Error> {
    m.platforms
        .badgecollector
        .as_ref()
        .ok_or_else(|| Error::Platform("the manifest has no badgecollector platform".into()))
}

impl Backend for BadgeCollectorBackend {
    fn platform(&self) -> Platform {
        Platform::BadgeCollector
    }
    fn account(&self) -> String {
        format!("badgecollector:{}", self.email_hash)
    }
    /// Nothing to read: Badge Collector has no read endpoint.
    fn read(&mut self, m: &Manifest) -> Result<Remote, Error> {
        bc(m)?;
        if !badgecollector::valid_email_hash(&self.email_hash) {
            return Err(Error::Platform(
                "badgecollector: the email hash must be 64 hex characters".into(),
            ));
        }
        Ok(Remote::default())
    }
    fn write(&mut self, m: &Manifest, op: &Op) -> Result<(), Error> {
        let Op::Unlock { id, .. } = op else {
            return Ok(());
        };
        let req = badgecollector::award(
            bc(m)?,
            id,
            &self.email_hash,
            self.evidence.as_deref(),
            Some(&self.api_key),
        )?;
        let (status, body) = send_status(&req)?;
        badgecollector::parse_award(status, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// A relay on localhost that answers each request with the next of `answers` and passes
    /// back what it was sent.
    fn relay(answers: Vec<(u16, &'static str)>) -> (String, mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut head = String::new();
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let mut b = vec![0; len];
                r.read_exact(&mut b).unwrap();
                tx.send(format!("{head}\n{}", String::from_utf8(b).unwrap()))
                    .unwrap();
                let mut s = s;
                write!(
                    s,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (url, rx)
    }

    #[test]
    fn keyed_awards_go_with_the_bearer_key_and_duplicates_count() {
        let (url, sent) = relay(vec![(200, r#"{"ok":true}"#), (409, "")]);
        let m = Manifest::from_json(&format!(
            r#"{{"game": "g", "achievements": [
                {{"id": "A", "title": "A", "description": "a"}},
                {{"id": "B", "title": "B", "description": "b"}}],
              "platforms": {{"badgecollector": {{"client": "my-game", "worker": "{url}"}}}}}}"#
        ))
        .unwrap();
        let dir = std::env::temp_dir().join(format!("oa-bc-{}", std::process::id()));
        let mut a = crate::Achievements::open(m, dir.join("p.json")).unwrap();
        let hash = "c".repeat(64);
        let backend = BadgeCollectorBackend::new("bk_test", &hash).evidence("https://x.test/");
        assert_eq!(
            backend.wall(),
            format!("https://badgecollector.org/m/{hash}/")
        );
        a.connect(backend);
        a.unlock("A").unwrap();
        a.unlock("B").unwrap();
        assert!(a.sync().is_empty());
        let first = sent.recv().unwrap();
        assert!(first.starts_with("POST /award "));
        assert!(first
            .to_ascii_lowercase()
            .contains("authorization: bearer bk_test"));
        assert!(first.contains(r#""badge_id":"my-game-a""#));
        assert!(first.contains(&hash));
        assert!(sent.recv().unwrap().contains(r#""badge_id":"my-game-b""#));
        // Both sent (the 409 counts): nothing goes again.
        assert!(a.sync().is_empty());
        assert!(sent.try_recv().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
