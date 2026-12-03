# openachievements

Achievements and stats for games, written once and reported wherever the game runs: Wavedash,
Steam, Newgrounds, Game Jolt, or nowhere at all (the player still gets them, saved locally). A
player can also pin them as badges on their own wall at [Badge Collector](https://badgecollector.org).

The game reports what happened (`add('monsters_defeated', 1)`, `set('deepest_floor', 7)`,
`unlock('HIDDEN_DOOR')`). A Rust core keeps the player's progress, unlocks what a stat earned,
and works out what each platform still has to be told. Thin hosts do the talking: a browser
script for web games, a Rust crate for native games and desktop wrappers.

Documentation, a live demo and the browser files: <https://ingmmo.com/openachievements/>.

```
game ── add / set / unlock
          │
   core (Rust): manifest · progress · thresholds · merge · what each platform lacks
          │                                  Newgrounds, Game Jolt, Badge Collector requests built here
   ┌──────┴───────────────┐
 browser host           native host
 openachievements.js    openachievements-native
 + .wasm (300 KB)       file save · HTTP · Steam (steamworks)
   │                      │
 localStorage, toasts,  your game, or a Tauri/Electron wrapper
 list panel             around a web game
   │
 Wavedash · Steam bridge · Newgrounds · Game Jolt · Badge Collector
```

## Rules that keep progress safe

* **Stats only go up.** A `total` stat counts (`add`); a `best` stat keeps its highest value
  (`set`). So two copies (two devices, a device and a platform) merge by keeping the higher value.
* **Unlocks are never taken back**, and an unlock anywhere comes back everywhere.
* **A platform is read before it is written.** A fresh device never overwrites a better score
  kept online: it first takes the platform's values, then sends only what the platform lacks.
* **Nothing breaks the game.** In the browser, calls made while loading are queued and replayed,
  and errors go to the console and `on('error')`, never up to the caller.

## The manifest: `achievements.json`

```json
{
  "game": "my-game",
  "stats": [
    { "id": "monsters_defeated", "name": "Monsters defeated" },
    { "id": "deepest_floor", "name": "Deepest floor", "kind": "best" }
  ],
  "achievements": [
    { "id": "FIRST_MONSTER", "title": "First Monster", "description": "Defeat a monster.",
      "icon": "icons/first-monster.png", "stat": "monsters_defeated", "threshold": 1 },
    { "id": "HIDDEN_DOOR", "title": "Behind the Wall", "description": "Find the hidden door.", "secret": true }
  ],
  "platforms": {
    "wavedash": { "game_id": "j97…" },
    "steam": { "app_id": 480 },
    "newgrounds": { "app_id": "12345:AbCdEf", "medals": { "FIRST_MONSTER": 81234 } },
    "gamejolt": { "game_id": 1234, "private_key": "…", "trophies": { "HIDDEN_DOOR": 5678 } },
    "badgecollector": { "client": "my-game", "badges": { "HIDDEN_DOOR": "my-game-behind-the-wall" } }
  }
}
```

* Identifiers: letters, digits and `_`. Wavedash and Steam use them as they are (Steam calls
  them API names). Newgrounds and Game Jolt assign numeric ids: map them under `platforms`;
  achievements left out are not reported there.
* `float: true` on a stat for fractional values (Steam keeps FLOAT and INT apart).
* `badgecollector`: `client` is the game's client id on Badge Collector; `worker` (optional) is
  the relay, `https://badgecollector-worker.sirmmo.workers.dev` by default; `badges` (optional)
  maps achievements to badge ids, which are otherwise `<client>-<id lowercased, _ as ->`
  (`FIRST_MONSTER` → `my-game-first-monster`). Badge ids must match
  `^[a-z0-9][a-z0-9-]{1,40}[a-z0-9]$`; `check` reports those that do not.
* Leave a platform out and it is not used. Unknown fields are refused, so typos show up.

## In a web game

Copy `dist/openachievements.js` and `dist/openachievements.wasm` (built by
`tools/build-web.sh`) next to the manifest, then:

```html
<script src="openachievements.js"></script>
<script>
  OpenAchievements.start({ manifest: 'achievements.json', wasm: 'openachievements.wasm' });
</script>
```

```js
window.openachievements?.add('monsters_defeated', 1);
window.openachievements?.set('deepest_floor', floor);
window.openachievements?.unlock('HIDDEN_DOOR');
window.openachievements?.toggleList();               // a panel over the game (or showList, hideList)
window.openachievements?.isListOpen();               // e.g. to pause, or to route a gamepad's B
window.openachievements?.on('unlock', (a) => …);     // a view, below
window.openachievements?.on('listclose', () => …);   // also 'listopen', 'ready', 'error'
window.openachievements?.view();                     // every achievement, as below
window.openachievements?.badgeCollectorWall();       // the player's badge wall, or null
```

A view is `{id, title, description, secret, icon, unlocked, progress}`: `unlocked` is when (seconds
since 1970) or `null`, `progress` is `[value, threshold]` for stat achievements or `null`.
`set` works on `total` stats too, for a count the game keeps itself.

While the list is open the game hears no keys (Esc closes it), so it cannot unpause or move
underneath. A list asked for while loading opens once loaded.

Options for `start`: `toasts` (`true`, `false`, or unset to show them unless the platform shows
its own), `toastPosition` (`bottom-right` by default, `bottom-left`, `bottom`, `top-right`,
`top-left`, `top`), `platforms` (names to report to; by default every one present), and
`unlockedText`, `listTitle`, `secretTitle`, `secretText`, `badgeOfferText`, `badgeExplainText`,
`badgeLinkedText` for translations, and `localize(view)`, which returns `{title, description}` in the
player's language for each achievement (the toasts and the list show them; platforms keep the
manifest's). The panel and toasts
use `.oa-*` classes whose stylesheet goes first in `<head>`, so a game restyles them with plain
rules of its own.

The `.wasm` is fetched and instantiated from its bytes, so the server's MIME type does not
matter.

Which platforms are present is found at start:

| Platform | Present when | Reports |
|---|---|---|
| Wavedash | the page has the `Wavedash` SDK global | stats and achievements |
| Steam | a desktop wrapper exposes `window.openachievementsSteam` (below) | stats and achievements |
| Newgrounds | the URL has `ngio_session_id` and the manifest has `newgrounds` | mapped medals |
| Game Jolt | the URL has `gjapi_username` and `gjapi_token` and the manifest has `gamejolt` | mapped trophies |
| Badge Collector | the manifest has `badgecollector` and the player opted in from the list | achievements, as badges |

### Badges on Badge Collector

[Badge Collector](https://badgecollector.org) gives each player a public wall of badges, keyed by
a hash of their email. With `badgecollector` in the manifest, the list panel offers "Collect these
as badges on Badge Collector": the player gives an email, the page hashes it
(`sha256(lowercase(nfc(email)))`, with SubtleCrypto) and keeps only the hash, in `localStorage`
under `openachievements:<game>:badgecollector`. The email itself is never stored or sent. From
then on every unlocked achievement, those earned before included, is sent once to the relay as
`POST /award` with `{client_id, badge_id, email_hash, evidence}` (the evidence is the game's page,
without its query). Badge Collector rebuilds its site after each award, so a badge shows on the
wall a few minutes later; the panel links to the wall (`https://badgecollector.org/m/<hash>/`)
and offers "Stop collecting", which forgets the hash and the record of what was sent for it.
Badges already pinned stay pinned (opting in again sends them again, as duplicates).

The relay is write-only, so nothing is read back: what was sent is remembered with the rest of
the progress, a duplicate (or a 409) counts as sent, and a failure goes again on the next sync
(a refused badge does not hold up the others). Errors go to `on('error')`, as for every platform.

A browser game cannot keep a key, so it is a *public game client* on Badge Collector: no key, but
the request must come from an origin the client registered, and each badge must name the client
in its `issuers`. Badge Collector shows these awards as reported by the game, since anyone could
send one for an email hash. `openachievements badgecollector` (below) writes the badges, their art
and the client's YAML for a pull request to Badge Collector.

Progress is saved in `localStorage` under `openachievements:<game>` (at once after an unlock,
otherwise at most once a second) and synced at start, after an unlock, every minute, and when the
page is hidden.

## In a native game

```rust
use openachievements::Manifest;
use openachievements_native::{Achievements, http::GameJoltBackend};

let manifest = Manifest::from_json(include_str!("achievements.json"))?;
let mut a = Achievements::open(manifest, save_dir.join("achievements.json"))?;
a.connect(openachievements_native::steam::SteamBackend::init(STEAM_APP_ID)?); // feature "steam"
for id in a.add("monsters_defeated", 1.0)? { show_toast(&a.tracker().view_one(&id).unwrap()); }
a.sync(); // off the main loop: it waits on the network
```

Features: `http` (default: `NewgroundsBackend`, `GameJoltBackend`, `BadgeCollectorBackend`,
blocking through ureq) and
`steam` (`SteamBackend`, through the steamworks crate, which ships the Steamworks redistributable).
Any other platform is a `Backend`: `read`, `write`, `flush`.

A desktop game or a server can pin badges as a *keyed* Badge Collector client, with the `bk_*` key
Badge Collector mailed it, and the player's email hash (`sha256(lowercase(nfc(email)))`, computed
by the game):

```rust
use openachievements_native::http::BadgeCollectorBackend;

a.connect(BadgeCollectorBackend::new(BC_API_KEY, email_hash).evidence("https://my.game/"));
```

### Steam for a web game

Wrap the game in Tauri (or Electron) and expose a bridge to the page:

```js
window.openachievementsSteam = {
  account(),   // e.g. 'steam:7656…'
  read(),      // → { stats: {id: value}, unlocked: [id] }
  write(op),   // {op: 'unlock', id} or {op: 'stat', id, value} → true when taken
  flush(),     // StoreStats
};
```

Each may return a promise. In Tauri these are commands calling `SteamBackend`'s `read`, `write`
and `flush`.

## The command line: what each portal needs

```sh
cargo run -p openachievements-cli -- check achievements.json        # errors, missing icons and ids
cargo run -p openachievements-cli -- wavedash achievements.json > import.json
#   Wavedash Developer Portal → Achievements → Add achievement → Import JSON (updates in place)
cargo run -p openachievements-cli -- wavedash-icons achievements.json -c wavedash.toml
#   uploads the icons with the wavedash CLI (WAVEDASH_TOKEN set)
cargo run -p openachievements-cli -- steam achievements.json        # Steamworks → Stats & Achievements
cargo run -p openachievements-cli -- newgrounds achievements.json   # medals to create
cargo run -p openachievements-cli -- gamejolt achievements.json     # trophies to create
cargo run -p openachievements-cli -- badgecollector achievements.json --name "My Game" \
    --homepage https://my.game/ --origin https://my.game --origin https://html-classic.itch.zone \
    -o ../badgecollector                                         # badges, art and client, for a PR
```

`badgecollector` writes, into a Badge Collector checkout (`-o`), or prints:

* `content/badges/<badge id>.md` for each achievement: `issuers: [<client>]`, `repeatable: false`,
  the title and description (a secret achievement's stays secret), criteria from the achievement
  and its stat threshold, tags and `created_at` (kept when the file exists; `--date` sets it);
* `static/img/badges/<badge id>.svg`: a shield in the game's colours (`--hue` picks them, else
  they come from the client id) with the title's initial, or the achievement's PNG icon embedded,
  one pip per tier for stat achievements and a star for secret ones;
* `data/clients/<client>.yaml`: a public game client allowed from each `--origin` (exact, or
  `https://*.itch.zone` for any subdomain).

`--client` names the client when the manifest has no `badgecollector` (or overrides it).

Wavedash can also unlock stat achievements by itself (the import carries each threshold); the
game unlocks them too, which does no harm.

## Platform notes

* **Wavedash**: stats are read only after the game calls `Wavedash.init()` (the script wraps it,
  so load `openachievements.js` before the game's own scripts; without an init it reads after
  20 s). They load a moment after `requestStats()`: until then Wavedash reads 0 and drops writes,
  and a dropped write stays pending and goes again on the next sync.
* **Steam**: define stats ("Set by: Client") and achievements in Steamworks with the manifest's
  identifiers, then publish them. Each achievement needs two 256 × 256 icons.
* **Newgrounds**: leave encryption off in API Tools. In a browser game the key would ship in the
  page anyway (Newgrounds calls it obfuscation), and medal unlocks then need no secure call.
* **Game Jolt**: the private key signs requests and, in a browser game, ships in the page, as in
  every Game Jolt web game. The v1.2 protocol here follows the published format; check a trophy
  on a real game before relying on it.
* **Badge Collector**: the client's origins are where the game's page runs, not where it is
  listed: `https://html-classic.itch.zone` on itch.io (an HTML5 game's iframe), a subdomain of
  `builds.wavedashcdn.com` on Wavedash (`https://*.builds.wavedashcdn.com`), and your own site.
  The relay answers with `Access-Control-Allow-Origin: *` and `Cross-Origin-Resource-Policy:
  cross-origin`, which Wavedash's cross-origin isolation needs.

## Layout

| Path | What |
|---|---|
| `crates/openachievements` | the core: manifest, `Tracker`, Newgrounds, Game Jolt and Badge Collector protocols; no I/O |
| `crates/openachievements-web` | the core as WebAssembly, JSON in and out through three raw exports |
| `crates/openachievements-native` | file save, `Backend` trait, HTTP (Newgrounds, Game Jolt, Badge Collector) and Steam backends |
| `crates/openachievements-cli` | `openachievements`: check, Wavedash import, checklists, Badge Collector files |
| `web/openachievements.js` | the browser host |
| `examples/demo` | a small page to try it (`sh tools/build-web.sh`, then serve the repo root) |
| `tests/browser.html` | the browser host against a fake Wavedash SDK |
| `tests/badgecollector.html` | the Badge Collector opt-in, backfill, retry and stop against a fake relay |
| `docs` | the documentation site, built from this README (`node build.mjs`, deployed by `pages.yml`) |

```sh
cargo test --workspace
cargo clippy --workspace --all-targets --features openachievements-native/steam -- -D warnings
sh tools/build-web.sh
```

## Licence

MIT or Apache-2.0, at your option.
