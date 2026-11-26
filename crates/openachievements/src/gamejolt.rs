//! Game Jolt trophies, through the Game API v1.2 (<https://gamejolt.com/game-api/doc>).
//!
//! On gamejolt.com a game's URL carries the player as `gjapi_username` and `gjapi_token`. Every
//! request is signed: `signature` is the MD5 of the whole URL followed by the game's private key.

use serde_json::Value;

use crate::http::{encode, HttpRequest};
use crate::manifest::GameJolt;
use crate::{Error, Remote};

pub const API: &str = "https://api.gamejolt.com/api/game/v1_2";

/// The URL parameters Game Jolt passes the player in.
pub const USER_PARAM: &str = "gjapi_username";
pub const TOKEN_PARAM: &str = "gjapi_token";

fn signed(cfg: &GameJolt, path: &str, params: &[(&str, String)]) -> HttpRequest {
    let mut url = format!("{API}/{path}/?game_id={}", cfg.game_id);
    for (k, v) in params {
        url.push_str(&format!("&{k}={}", encode(v)));
    }
    url.push_str("&format=json");
    let signature = format!("{:x}", md5::compute(format!("{url}{}", cfg.private_key)));
    HttpRequest {
        method: "GET".into(),
        url: format!("{url}&signature={signature}"),
        headers: Vec::new(),
        body: None,
    }
}

/// Loads the trophies, with whether this player has each.
pub fn read(cfg: &GameJolt, user: &str, token: &str) -> HttpRequest {
    signed(
        cfg,
        "trophies",
        &[("username", user.into()), ("user_token", token.into())],
    )
}

/// The answer to [`read`]: the trophies the player has, as achievement ids.
pub fn parse_read(cfg: &GameJolt, body: &str) -> Result<Remote, Error> {
    let r = response(body)?;
    let mut remote = Remote::default();
    for t in r["trophies"].as_array().into_iter().flatten() {
        let achieved = match &t["achieved"] {
            Value::Bool(b) => *b,
            Value::String(s) => s != "false" && !s.is_empty(),
            _ => false,
        };
        let id = t["id"]
            .as_u64()
            .or_else(|| t["id"].as_str().and_then(|s| s.parse().ok()));
        if let (true, Some(id)) = (achieved, id) {
            if let Some((a, _)) = cfg.trophies.iter().find(|(_, &k)| k == id) {
                remote.unlocked.insert(a.clone());
            }
        }
    }
    Ok(remote)
}

/// Gives the player one trophy.
pub fn unlock(cfg: &GameJolt, user: &str, token: &str, trophy: u64) -> HttpRequest {
    signed(
        cfg,
        "trophies/add-achieved",
        &[
            ("username", user.into()),
            ("user_token", token.into()),
            ("trophy_id", trophy.to_string()),
        ],
    )
}

/// The answer to [`unlock`]: `Ok` when the player has the trophy (now, or already).
pub fn parse_unlock(body: &str) -> Result<(), Error> {
    match response(body) {
        Err(Error::Response(m)) if m.to_lowercase().contains("already") => Ok(()),
        r => r.map(|_| ()),
    }
}

fn response(body: &str) -> Result<Value, Error> {
    let v: Value =
        serde_json::from_str(body).map_err(|e| Error::Response(format!("gamejolt: {e}")))?;
    let r = v["response"].clone();
    let ok = match &r["success"] {
        Value::Bool(b) => *b,
        Value::String(s) => s == "true",
        _ => false,
    };
    if ok {
        Ok(r)
    } else {
        Err(Error::Response(format!(
            "gamejolt: {}",
            r["message"].as_str().unwrap_or("failed")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> GameJolt {
        GameJolt {
            game_id: 42,
            private_key: "secret".into(),
            trophies: [("SECRET_DOOR".to_string(), 9)].into(),
        }
    }

    #[test]
    fn requests_are_signed_over_the_whole_url() {
        let r = unlock(&cfg(), "Ann B", "tok", 9);
        let (url, sig) = r.url.split_once("&signature=").unwrap();
        assert_eq!(
            url,
            "https://api.gamejolt.com/api/game/v1_2/trophies/add-achieved/?game_id=42&username=Ann%20B&user_token=tok&trophy_id=9&format=json"
        );
        assert_eq!(sig, format!("{:x}", md5::compute(format!("{url}secret"))));
        assert!(read(&cfg(), "a", "t")
            .url
            .contains("/trophies/?game_id=42&username=a&user_token=t&format=json&signature="));
    }

    #[test]
    fn answers_are_read() {
        let body = r#"{"response":{"success":"true","trophies":[
            {"id":"9","title":"x","achieved":"5 minutes ago"},
            {"id":10,"achieved":"false"},
            {"id":"11","achieved":"1 day ago"}]}}"#;
        let remote = parse_read(&cfg(), body).unwrap();
        assert_eq!(
            remote.unlocked.into_iter().collect::<Vec<_>>(),
            vec!["SECRET_DOOR"]
        );
        assert!(parse_unlock(r#"{"response":{"success":"true"}}"#).is_ok());
        assert!(parse_unlock(
            r#"{"response":{"success":"false","message":"The user already has this trophy."}}"#
        )
        .is_ok());
        assert!(parse_unlock(
            r#"{"response":{"success":"false","message":"No such user could be found."}}"#
        )
        .is_err());
    }
}
