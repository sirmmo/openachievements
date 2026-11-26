//! Newgrounds medals, through the Newgrounds.io gateway (<https://www.newgrounds.io/help/>).
//!
//! On newgrounds.com a game runs in an iframe whose URL carries `ngio_session_id`; [`read`]
//! checks that session and loads the medals, [`unlock`] unlocks one. Leave encryption off in
//! the project's API Tools: in a browser game the key would ship in the page anyway (Newgrounds
//! calls it obfuscation, not security), and medal unlocks then need no secure call.

use serde_json::{json, Value};

use crate::http::{encode, HttpRequest};
use crate::manifest::Newgrounds;
use crate::{Error, Remote};

pub const GATEWAY: &str = "https://www.newgrounds.io/gateway_v3.php";

/// The URL parameter Newgrounds passes the session in.
pub const SESSION_PARAM: &str = "ngio_session_id";

fn post(cfg: &Newgrounds, session: &str, execute: Value) -> HttpRequest {
    let request = json!({ "app_id": cfg.app_id, "session_id": session, "execute": execute });
    HttpRequest {
        method: "POST".into(),
        url: GATEWAY.into(),
        headers: vec![(
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into(),
        )],
        body: Some(format!("request={}", encode(&request.to_string()))),
    }
}

/// Checks the session and loads the medals, in one request.
pub fn read(cfg: &Newgrounds, session: &str) -> HttpRequest {
    post(
        cfg,
        session,
        json!([
            { "component": "App.checkSession", "parameters": {} },
            { "component": "Medal.getList", "parameters": {} },
        ]),
    )
}

/// The answer to [`read`]: the signed-in player's name (the account is `newgrounds:<name>`) and
/// the unlocked medals, as achievement ids.
pub fn parse_read(cfg: &Newgrounds, body: &str) -> Result<(String, Remote), Error> {
    let results = results(body)?;
    let mut user = None;
    let mut remote = Remote::default();
    for r in &results {
        let data = data_of(r)?;
        match r["component"].as_str() {
            Some("App.checkSession") => {
                user = data["session"]["user"]["name"].as_str().map(str::to_string);
            }
            Some("Medal.getList") => {
                for m in data["medals"].as_array().into_iter().flatten() {
                    if m["unlocked"].as_bool() == Some(true) {
                        if let Some(id) = m["id"].as_u64().and_then(|k| achievement_of(cfg, k)) {
                            remote.unlocked.insert(id);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let user =
        user.ok_or_else(|| Error::Platform("newgrounds: the player is not signed in".into()))?;
    Ok((user, remote))
}

/// Unlocks one medal.
pub fn unlock(cfg: &Newgrounds, session: &str, medal: u64) -> HttpRequest {
    post(
        cfg,
        session,
        json!({ "component": "Medal.unlock", "parameters": { "id": medal } }),
    )
}

/// The answer to [`unlock`]: `Ok` when the medal is (now, or already) unlocked.
pub fn parse_unlock(body: &str) -> Result<(), Error> {
    let results = results(body)?;
    for r in &results {
        data_of(r)?;
    }
    Ok(())
}

fn achievement_of(cfg: &Newgrounds, medal: u64) -> Option<String> {
    cfg.medals
        .iter()
        .find(|(_, &k)| k == medal)
        .map(|(id, _)| id.clone())
}

fn results(body: &str) -> Result<Vec<Value>, Error> {
    let v: Value =
        serde_json::from_str(body).map_err(|e| Error::Response(format!("newgrounds: {e}")))?;
    if v["success"].as_bool() != Some(true) {
        return Err(Error::Response(format!(
            "newgrounds: {}",
            message(&v["error"])
        )));
    }
    Ok(match &v["result"] {
        Value::Array(a) => a.clone(),
        Value::Null => Vec::new(),
        r => vec![r.clone()],
    })
}

fn data_of(result: &Value) -> Result<&Value, Error> {
    let data = &result["data"];
    if data["success"].as_bool() == Some(true) {
        return Ok(data);
    }
    let msg = message(&data["error"]);
    if msg.to_lowercase().contains("already") {
        return Ok(data);
    }
    Err(Error::Response(format!(
        "newgrounds {}: {msg}",
        result["component"].as_str().unwrap_or("?")
    )))
}

fn message(error: &Value) -> String {
    error["message"].as_str().unwrap_or("failed").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::query_param;

    fn cfg() -> Newgrounds {
        Newgrounds {
            app_id: "123:Ab".into(),
            medals: [("HUNDRED".to_string(), 77)].into(),
        }
    }

    #[test]
    fn requests_carry_app_session_and_components() {
        let r = read(&cfg(), "s1");
        assert_eq!(r.method, "POST");
        let body = r.body.unwrap();
        let sent: Value =
            serde_json::from_str(&query_param(&format!("x?{body}"), "request").unwrap()).unwrap();
        assert_eq!(sent["app_id"], "123:Ab");
        assert_eq!(sent["session_id"], "s1");
        assert_eq!(sent["execute"][1]["component"], "Medal.getList");
        let u = unlock(&cfg(), "s1", 77).body.unwrap();
        let sent: Value =
            serde_json::from_str(&query_param(&format!("x?{u}"), "request").unwrap()).unwrap();
        assert_eq!(sent["execute"]["parameters"]["id"], 77);
    }

    #[test]
    fn answers_are_read() {
        let body = r#"{"success":true,"app_id":"123:Ab","result":[
            {"component":"App.checkSession","data":{"success":true,"session":{"id":"s1","user":{"id":5,"name":"Ann"}}}},
            {"component":"Medal.getList","data":{"success":true,"medals":[{"id":77,"unlocked":true},{"id":78,"unlocked":true},{"id":79,"unlocked":false}]}}]}"#;
        let (user, remote) = parse_read(&cfg(), body).unwrap();
        assert_eq!(user, "Ann");
        assert_eq!(
            remote.unlocked.into_iter().collect::<Vec<_>>(),
            vec!["HUNDRED"]
        );
        let guest = body.replace(r#","user":{"id":5,"name":"Ann"}"#, r#","user":null"#);
        assert!(parse_read(&cfg(), &guest).is_err());
        assert!(parse_unlock(r#"{"success":true,"result":{"component":"Medal.unlock","data":{"success":true,"medal":{"id":77}}}}"#).is_ok());
        assert!(parse_unlock(r#"{"success":true,"result":{"component":"Medal.unlock","data":{"success":false,"error":{"message":"You must be logged in"}}}}"#).is_err());
        assert!(parse_unlock(r#"{"success":false,"error":{"message":"Invalid app_id"}}"#).is_err());
    }
}
