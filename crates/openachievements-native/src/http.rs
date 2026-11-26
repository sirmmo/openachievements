//! Newgrounds and Game Jolt over HTTP (blocking, through ureq).

use openachievements::http::HttpRequest;
use openachievements::{gamejolt, newgrounds, Error, Manifest, Op, Platform, Remote};

use crate::Backend;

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
