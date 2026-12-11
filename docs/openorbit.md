# Testing against OpenOrbit

OpenOrbit is a local single-player server for the DarkOrbit Unity client 1.1.119, the protocol
Orbiter speaks. With `ORBITER_TEST_SERVER` set, nothing goes to DarkOrbit: the website's calls go to
the test server's (`ORBITER_TEST_WEBSITE`, by default the game address). OpenOrbit's
`orbiter-hangars` branch answers there what sign-in and the hangar switch ask: `login.php` with the
pilot's ships as hangars, `maps.php` and `activate.php`. Without it, sign-in makes up a session with
no hangars, and the website's other calls (vouchers, Username Updater, the company check) fail.

## Run the pair

OpenOrbit needs Python 3.10+ (macOS's `python3` is 3.9: use Homebrew's or `uv python find 3.12`).
Keep its checkout clean: its save and logs go to a temp folder, and `-B` keeps Python from writing
`__pycache__` there.

```sh
OO=~/path/to/openorbit-src/server
T=$(mktemp -d)
mkdir -p $T/save/slots/main $T/save/slots/second $T/logs
export OO_SAVE_DIR=$T/save OO_LOG_DIR=$T/logs

# Two pilots, as the panel's wizard makes them
for s in main second; do
  (cd $OO && python3 -B -I panel/profile_tool.py new $T/save/slots/$s/profile.json Pilot-$s 1 --level=12)
done

# The game server (8081) with its chat (7771), in multi-client mode
cd $OO && OO_MULTIPLAYER='{"guest":false,"address":"127.0.0.1","local":"mainkey","key":"mgmtkey"}' \
  python3 -B -I game.py $T/logs --multiplayer --profile=$T/save/slots/main/profile.json \
  --settings=$T/save/settings.json &

# The second pilot's session id
curl -s -X POST http://127.0.0.1:8081/local/add -H 'content-type: application/json' \
  --data "{\"key\":\"mgmtkey\",\"record\":\"second\",\"route\":\"$T/save/slots/second/profile.json\"}"

# Orbiter
cargo build --bin orbiter
ORBITER_DATA=$T/orbiter ORBITER_BIND=127.0.0.1:7420 ORBITER_PASSWORD=test \
  ORBITER_TEST_SERVER=127.0.0.1:8081 ./target/debug/orbiter-headless
```

Add the accounts as session id logins (any server): the first with `mainkey`, the second with the
`session` from `/local/add`. The session id is the game login's; that's how OpenOrbit tells its
players apart. Its single-player mode (without `--multiplayer`) takes one player, and binds any
connection to 8081 to it: anything else that knocks there (a Metro bundler's client, say) drops
the bot's connection.

Game settings go in `$T/save/settings.json` and are read again within a second, e.g.
`{"npc_damage": 200, "ship_hp": 0.1}` to get the ship killed, or `{"player_damage": 5,
"npc_damage": 0.1}` to get through a galaxy gate with a starter ship. The names are in OpenOrbit's
`server/settings.py`.

A pilot's save is read when it's added (`/local/add`) and written back when it's removed, so give
it items (`panel/profile_tool.py give`), gate parts (`gates.gates.<gate>.parts` in the JSON) or a
trip home (`profile_tool.py home_base`) between `/local/remove` (`{"key", "session"}`) and
`/local/add`; then give the account the new session id.

A pilot's ships are its hangars: each stays on the map and at the place it was logged out on, the
active one is flown at login, and the ores are the pilot's, so they come along to the other ship as
live. `activate.php` switches only a logged-out pilot.

## Palladium hangar mode

`orbiter-re/oo-test/pal-loop.sh <tmpdir> <orbiter checkout> [rounds] [minutes]` runs it end to end:
a pilot with a Goliath on 5-3's palladium field (active) and a Citadel docked in the 5-2 base, both
fitted to live on 5-x; a profile in hangar mode that sells at 10% (`SELL_AT`) and prefers 5-3's
field; then it watches until the rounds are done and prints the timeline from Orbiter's log. A round
(2026-12-07): about 9.5 min collecting 200 palladium, 30 s to the sell ship, a second to sell, 20 s
back. New box and NPC types come in off: the script turns Palladium boxes and the 5-x NPCs on.

## Skylab transport

`orbiter-re/oo-test/sky-run.sh <tmpdir> <orbiter checkout>`, then `node sky.mjs <tmpdir>`: a pilot with
Promerium and Seprom in its Skylab and the transport module active, transports 20x faster (`cooldown`
0.05). It sends 100 Promerium from the Skylab window, then turns the Skylab task on; Auto Lab puts
what lands into the speed slot. OpenOrbit answers `skylab_history_transfer_ship_started` at once and
`..._finished` when it lands, both in `errorId` (2026-12-08: both ways went and landed).

## What works

- Sign-in, the map, other ships, NPCs, boxes, portals, map travel (1-1 to 1-2).
- Kill & Collect: targets the NPCs set to kill, fights, collects, flees to repair.
- Death: the replay is saved and served (`/api/recordings/<name>.rec/replay`), the revive works,
  no reconnects on the kill screen.
- In-Game Windows: all open; Assembly, Auction, Galaxy Gates, Dispatch, Gate Dispatch, Hangar,
  Equipment (docked), Skylab, Shop, Starmap, Quests fill in.
- Stop, Disconnect, Connect, Log out, and the Fleet bulk actions on two accounts.
- Account backup export, read and import.
- Long runs (2026-12-04, about 2.5 h): Kill & Collect 25 min on 1-1 without a stall; Galaxy Gates
  (α placed from the In-Game window, waves I to V, lives, rejoining the gate after a restart);
  travel 1-1 to 5-3 and the pirate maps' company gates; Scheduler (hour switch, off hours log out
  and back); Auto Rotation (prime time and farming by the clock); Quests (giver visit, taking one,
  working and finishing it); a group (invite, Follow, Help attack); User Settings and Key Bindings
  saved and read back.

## What differs from the real server

- **Chat**: OpenOrbit's chat answers in `0x50` JSON frames; Orbiter reads the
  binary `0x53` ones. The link opens but never logs in, so no lines and no sending.
- **Silence**: OpenOrbit sends nothing while nothing happens near the ship, and Orbiter's
  KeepAlive goes every 15 s, so the default Reconnect after server silence (10 s) reconnects again
  and again. Set it to 0 (60 s) in the profile's Misc.
- **A ship that left destroyed** is repaired at the next login; the real server shows the kill
  screen again, so Orbiter's join-dead path isn't reached.
- **Mode portals** on X-1 (Deep Space Echoes and the like, designs 300 to 307) open a window
  instead of jumping (their places come from an official server recording); the safety may still
  pick them to flee to, and gives up on them after a few tries.
- **Repair bot**: it repairs only once its item is clicked (`MenuActionRequest` on
  `equipment_extra_repbot_rep`), and stops in a fight. Orbiter never clicks it (the
  live server starts it by itself), so a hurt ship flees and waits forever; in a galaxy gate the
  Stuck Detector then reconnects and finally flies into the radiation. Use the live map's Repair
  (`MapAction` `repair`), or a script that does it now and then.
- **Galaxy gate builder**: with a gate built and nothing changed, a `GalaxyGateBuilderInfoRequest`
  goes unanswered (OpenOrbit's `info_request`), so a gate module's spinning waits for fresh info and never
  places it. Place it once from the In-Game Galaxy Gates window; after that the answers come.
- **A gate's way home** isn't in the atlas: a Follow ship in a galaxy gate finds no way to its
  master's map.
- **Beacons**: the server sends `BeaconCommand` only when something changes near the ship (a gate,
  a station, a safe zone), as in live recordings; one far flight is never confirmed.
- **Laser range** is 600, and out of range is said once per target (`AttackRangeExceededCommand`)
  with `CombatStateCommand`; the attack goes on, unseen, until back in range.
- **Aliens flee** at low hull and come back; Kill & Collect gives them up after its 13 to 16 s.
- **Palladium** spawns only in 5-3's palladium area (the `ShieldDamage` POI); one ship roaming the
  whole map rarely gets there without a preferred zone over it.
- **A logged-out ship's place** is the last `MoveRequest`'s target, not where it stood; Orbiter stops
  before a logout, so they match.
- **Quest giver**: it lists about 157 quests, and a visit asks about each once a second, so a
  visit by hand stays about 2.5 min.
- Rewards, prices and NPC behaviour follow OpenOrbit's tables and settings, not the live game.
