//! Steam achievements and stats, through the Steamworks SDK. Define them in the Steamworks
//! partner site with the manifest's identifiers as API names (`openachievements steam` lists
//! them); the game must be started by Steam, or have a `steam_appid.txt`, while testing.

use openachievements::{Error, Manifest, Op, Platform, Remote};
use steamworks::Client;

use crate::Backend;

/// The running Steam client.
pub struct SteamBackend {
    client: Client,
}

impl SteamBackend {
    /// Starts the Steamworks API for `app_id`.
    pub fn init(app_id: u32) -> Result<SteamBackend, Error> {
        let client =
            Client::init_app(app_id).map_err(|e| Error::Platform(format!("steam: {e}")))?;
        Ok(SteamBackend { client })
    }

    /// For a game that already started Steamworks itself.
    pub fn from_client(client: Client) -> SteamBackend {
        SteamBackend { client }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }
}

fn fail(what: &str, id: &str) -> Error {
    Error::Platform(format!(
        "steam: {what} {id:?} (is it defined, with this type, and published?)"
    ))
}

impl Backend for SteamBackend {
    fn platform(&self) -> Platform {
        Platform::Steam
    }
    fn account(&self) -> String {
        format!("steam:{}", self.client.user().steam_id().raw())
    }
    fn read(&mut self, m: &Manifest) -> Result<Remote, Error> {
        self.client.run_callbacks();
        let us = self.client.user_stats();
        let mut remote = Remote::default();
        for s in &m.stats {
            let v = if s.float {
                us.get_stat_f32(&s.id).map(f64::from)
            } else {
                us.get_stat_i32(&s.id).map(f64::from)
            };
            remote
                .stats
                .insert(s.id.clone(), v.map_err(|_| fail("no stat", &s.id))?);
        }
        for a in &m.achievements {
            if us
                .achievement(&a.id)
                .get()
                .map_err(|_| fail("no achievement", &a.id))?
            {
                remote.unlocked.insert(a.id.clone());
            }
        }
        Ok(remote)
    }
    fn write(&mut self, m: &Manifest, op: &Op) -> Result<(), Error> {
        let us = self.client.user_stats();
        match op {
            Op::Unlock { id, .. } => us
                .achievement(id)
                .set()
                .map_err(|_| fail("cannot unlock", id)),
            Op::Stat { id, value } => {
                let float = m.stat(id).is_some_and(|s| s.float);
                let r = if float {
                    us.set_stat_f32(id, *value as f32)
                } else {
                    us.set_stat_i32(id, value.min(i32::MAX as f64) as i32)
                };
                r.map_err(|_| fail("cannot set stat", id))
            }
        }
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.client
            .user_stats()
            .store_stats()
            .map_err(|_| Error::Platform("steam: StoreStats failed".into()))
    }
}
