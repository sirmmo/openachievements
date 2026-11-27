//! openachievements in the browser. `web/openachievements.js` sends JSON requests and gets JSON
//! answers through three functions, with no generated glue:
//!
//! ```js
//! const bytes = new TextEncoder().encode(JSON.stringify(request));
//! const ptr = wasm.oa_alloc(bytes.length);
//! new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
//! const out = wasm.oa_call(ptr, bytes.length);       // frees the request
//! const answer = JSON.parse(new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, out, wasm.oa_out_len())));
//! ```
//!
//! Requests (`op`): `new` (`manifest`, saved `progress`), `add`, `set`, `unlock`, `progress`,
//! `view`, `merge`, `pending`, `done`, `forget`, and for the HTTP platforms `ng_read`, `ng_parse_read`,
//! `ng_unlock`, `ng_parse_unlock`, `gj_read`, `gj_parse_read`, `gj_unlock`, `gj_parse_unlock`,
//! and for Badge Collector `bc_award` (`id`, `email_hash`, `evidence`) and `bc_parse_award`
//! (`status`, `body`).
//! Calls that can unlock take `now` (seconds since 1970) and answer the new unlocks as `unlocked`.
//! Answers carry `error` when something went wrong.

use std::cell::RefCell;

use openachievements::{
    badgecollector, gamejolt, newgrounds, Manifest, Op, Platform, Progress, Remote, Tracker,
};
use serde_json::{json, Value};

thread_local! {
    static TRACKER: RefCell<Option<Tracker>> = const { RefCell::new(None) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for a request of `len` bytes; `oa_call` frees it.
#[no_mangle]
pub extern "C" fn oa_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Handles the JSON request at `ptr` (from `oa_alloc`); returns the answer, `oa_out_len` bytes
/// long, valid until the next call.
///
/// # Safety
/// `ptr` must come from `oa_alloc(len)`, hold `len` bytes, and not be used again.
#[no_mangle]
pub unsafe extern "C" fn oa_call(ptr: *mut u8, len: usize) -> *const u8 {
    let bytes = Vec::from_raw_parts(ptr, len, len.max(1));
    let answer = match serde_json::from_slice::<Value>(&bytes) {
        Ok(req) => handle(&req).unwrap_or_else(|e| json!({ "error": e })),
        Err(e) => json!({ "error": format!("bad request: {e}") }),
    };
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        *o = answer.to_string().into_bytes();
        o.as_ptr()
    })
}

/// Length of the last answer.
#[no_mangle]
pub extern "C" fn oa_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

fn str_arg<'a>(req: &'a Value, k: &str) -> Result<&'a str, String> {
    req[k].as_str().ok_or_else(|| format!("`{k}` is missing"))
}

fn num_arg(req: &Value, k: &str) -> Result<f64, String> {
    req[k].as_f64().ok_or_else(|| format!("`{k}` is missing"))
}

fn now(req: &Value) -> u64 {
    req["now"].as_f64().map_or(0, |t| t.max(0.0) as u64)
}

fn from<T: serde::de::DeserializeOwned>(v: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("{what}: {e}"))
}

/// One request, answered.
pub fn handle(req: &Value) -> Result<Value, String> {
    let op = str_arg(req, "op")?;
    if op == "new" {
        let manifest: Manifest = from(&req["manifest"], "manifest")?;
        manifest.check().map_err(|e| e.to_string())?;
        let progress: Option<Progress> = match &req["progress"] {
            Value::Null => None,
            // Unreadable saved progress starts afresh rather than stopping the game.
            p => serde_json::from_value(p.clone()).ok(),
        };
        let mut t = Tracker::new(manifest, progress);
        let unlocked = t.settle(now(req));
        let view = t.view();
        TRACKER.with(|c| *c.borrow_mut() = Some(t));
        return Ok(json!({ "unlocked": unlocked, "view": view }));
    }
    TRACKER.with(|c| {
        let mut c = c.borrow_mut();
        let t = c.as_mut().ok_or("no game: send `new` first")?;
        let m = t.manifest().platforms.clone();
        let ng = || m.newgrounds.clone().ok_or("the manifest has no newgrounds platform");
        let gj = || m.gamejolt.clone().ok_or("the manifest has no gamejolt platform");
        let bc = || m.badgecollector.clone().ok_or("the manifest has no badgecollector platform");
        let unlocked = |v: Vec<String>| json!({ "unlocked": v });
        Ok(match op {
            "add" => unlocked(t.add(str_arg(req, "stat")?, num_arg(req, "by")?, now(req)).map_err(|e| e.to_string())?),
            "set" => unlocked(t.set(str_arg(req, "stat")?, num_arg(req, "value")?, now(req)).map_err(|e| e.to_string())?),
            "unlock" => {
                let id = str_arg(req, "id")?;
                let new = t.unlock(id, now(req)).map_err(|e| e.to_string())?;
                unlocked(if new { vec![id.to_string()] } else { Vec::new() })
            }
            "progress" => serde_json::to_value(t.progress()).map_err(|e| e.to_string())?,
            "view" => serde_json::to_value(t.view()).map_err(|e| e.to_string())?,
            "merge" => {
                let remote: Remote = from(&req["remote"], "remote")?;
                unlocked(t.merge(str_arg(req, "account")?, &remote, now(req)))
            }
            "pending" => {
                let p = Platform::parse(str_arg(req, "platform")?).ok_or("unknown platform")?;
                serde_json::to_value(t.pending(p, str_arg(req, "account")?)).map_err(|e| e.to_string())?
            }
            "forget" => {
                t.forget(str_arg(req, "account")?);
                json!({})
            }
            "done" => {
                let op: Op = from(&req["done"], "done")?;
                t.done(str_arg(req, "account")?, &op);
                json!({})
            }
            "ng_read" => json!(newgrounds::read(&ng()?, str_arg(req, "session")?)),
            "ng_parse_read" => {
                let (user, remote) = newgrounds::parse_read(&ng()?, str_arg(req, "body")?).map_err(|e| e.to_string())?;
                json!({ "user": user, "remote": remote })
            }
            "ng_unlock" => json!(newgrounds::unlock(&ng()?, str_arg(req, "session")?, num_arg(req, "medal")? as u64)),
            "ng_parse_unlock" => {
                newgrounds::parse_unlock(str_arg(req, "body")?).map_err(|e| e.to_string())?;
                json!({})
            }
            "gj_read" => json!(gamejolt::read(&gj()?, str_arg(req, "user")?, str_arg(req, "token")?)),
            "gj_parse_read" => json!({ "remote": gamejolt::parse_read(&gj()?, str_arg(req, "body")?).map_err(|e| e.to_string())? }),
            "gj_unlock" => {
                json!(gamejolt::unlock(&gj()?, str_arg(req, "user")?, str_arg(req, "token")?, num_arg(req, "trophy")? as u64))
            }
            "gj_parse_unlock" => {
                gamejolt::parse_unlock(str_arg(req, "body")?).map_err(|e| e.to_string())?;
                json!({})
            }
            "bc_award" => json!(badgecollector::award(
                &bc()?,
                str_arg(req, "id")?,
                str_arg(req, "email_hash")?,
                req["evidence"].as_str(),
                None,
            )
            .map_err(|e| e.to_string())?),
            "bc_parse_award" => {
                badgecollector::parse_award(num_arg(req, "status")? as u16, req["body"].as_str().unwrap_or(""))
                    .map_err(|e| e.to_string())?;
                json!({})
            }
            other => return Err(format!("unknown op {other:?}")),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_runs_through_json() {
        let manifest = json!({
            "game": "demo",
            "stats": [{"id": "kills", "name": "Kills"}],
            "achievements": [{"id": "TEN", "title": "Ten", "description": "Ten kills", "stat": "kills", "threshold": 10}],
            "platforms": {"newgrounds": {"app_id": "1:a", "medals": {"TEN": 5}}}
        });
        let r = handle(&json!({"op": "new", "manifest": manifest, "progress": {"stats": {"kills": 9}}, "now": 1})).unwrap();
        assert_eq!(r["view"][0]["progress"], json!([9.0, 10.0]));
        assert_eq!(
            handle(&json!({"op": "add", "stat": "kills", "by": 1, "now": 2})).unwrap()["unlocked"],
            json!(["TEN"])
        );
        assert!(handle(&json!({"op": "add", "stat": "nope", "by": 1})).is_err());
        handle(&json!({"op": "merge", "account": "newgrounds:ann", "remote": {}})).unwrap();
        let ops = handle(
            &json!({"op": "pending", "platform": "newgrounds", "account": "newgrounds:ann"}),
        )
        .unwrap();
        assert_eq!(ops, json!([{"op": "unlock", "id": "TEN", "key": 5}]));
        let req = handle(&json!({"op": "ng_unlock", "session": "s", "medal": 5})).unwrap();
        assert_eq!(req["method"], "POST");
        handle(&json!({"op": "done", "account": "newgrounds:ann", "done": ops[0]})).unwrap();
        assert_eq!(
            handle(
                &json!({"op": "pending", "platform": "newgrounds", "account": "newgrounds:ann"})
            )
            .unwrap(),
            json!([])
        );
        assert_eq!(
            handle(&json!({"op": "progress"})).unwrap()["unlocked"]["TEN"],
            2
        );
        assert!(handle(&json!({"op": "gj_read", "user": "a", "token": "b"})).is_err());
        assert!(handle(&json!({"op": "bc_award", "id": "TEN", "email_hash": "0"})).is_err());
    }

    #[test]
    fn badge_collector_runs_through_json() {
        let manifest = json!({
            "game": "demo",
            "achievements": [{"id": "FIRST_WIN", "title": "Win", "description": "Win once"}],
            "platforms": {"badgecollector": {"client": "demo", "worker": "http://127.0.0.1:9"}}
        });
        handle(&json!({"op": "new", "manifest": manifest, "progress": null, "now": 1})).unwrap();
        handle(&json!({"op": "unlock", "id": "FIRST_WIN", "now": 2})).unwrap();
        let account = format!("badgecollector:{}", "a".repeat(64));
        handle(&json!({"op": "merge", "account": account, "remote": {}})).unwrap();
        let ops =
            handle(&json!({"op": "pending", "platform": "badgecollector", "account": account}))
                .unwrap();
        assert_eq!(ops, json!([{"op": "unlock", "id": "FIRST_WIN"}]));
        let req = handle(
            &json!({"op": "bc_award", "id": "FIRST_WIN", "email_hash": "a".repeat(64),
                                 "evidence": "https://ingmmo.com/demo/"}),
        )
        .unwrap();
        assert_eq!(req["url"], "http://127.0.0.1:9/award");
        assert!(req["body"]
            .as_str()
            .unwrap()
            .contains(r#""badge_id":"demo-first-win""#));
        assert!(handle(&json!({"op": "bc_parse_award", "status": 409, "body": ""})).is_ok());
        assert!(handle(&json!({"op": "bc_parse_award", "status": 502, "body": "{}"})).is_err());
    }

    #[test]
    fn the_raw_interface_round_trips() {
        let req = br#"{"op":"view"}"#;
        unsafe {
            let p = oa_alloc(req.len());
            std::ptr::copy_nonoverlapping(req.as_ptr(), p, req.len());
            let out = oa_call(p, req.len());
            let answer: Value =
                serde_json::from_slice(std::slice::from_raw_parts(out, oa_out_len())).unwrap();
            assert!(answer.is_array() || answer["error"].is_string());
        }
    }
}
