// The setting texts, shown by the "i" after a setting's label (`Info` in fields.tsx) and found by
// the settings search. Keyed by the setting's path in the profile (api/settings, camelCase as in
// `generated/`), or the section's.

const CORNER_RULE =
  "An NPC that flees (under 25% HP) toward or into the top-left or bottom-right corner is left alone while anything else can be fought, and an NPC running for its corner is left while another NPC is on the ship. The corners are cleaned up last, nearest first. On by default";
const LOG_STATUS = "Print status messages to log for debugging";
const NO_ATTEMPTS_ACTION =
  "Stop, pause and re-check, load another profile, hand the floor to another module, or farm the working map until the gate opens again (comes back by itself)";
const RECHECK =
  "When the gate portal is missing (event not running), look again after this long. Kept per account across restarts";
const AUTO_ROTATION =
  "Not used while this account's Auto Rotation plan has a rule for this gate: Auto Rotation decides what is next then";
const RESPECT_NPC_TABLE = (where: string) =>
  `Use every NPC marked for killing in the NPC Killer table while working any mission in the ${where} section. Turn this off to attack only the NPCs still required by the current mission.`;
const PLAYERS_TO_KILL = (which: string) =>
  `Who gets shot for the kill-players missions${which}. (everyone) attacks any player on the map; a tag attacks only players carrying that tag on the Players page, meant for your own helper account, parked on the map the bot is on when it reaches those missions.`;
const SATURN =
  'While a push mission is active and no player to shoot is on the map, kill Saturn NPCs (only Saturn, ignoring the NPC Killer table and "Respect NPC table list") instead of waiting. A player matching "Players to kill" always takes priority.';
const ROTATE_MAPS =
  "With several maps selected, move on to the next one after this many minutes without firing at anything, for when the Saturn NPCs stop spawning on a map. 0 never rotates. Shooting the push target counts, so a helper being worked on is never left.";
const MAPS_TO_VISIT =
  "Temporary working maps for the push missions only. The bot flies to the first selected map when the kill-players missions come up and works them there; leave it empty to stay on whatever map the previous mission ended on.";
const INSTA_SHIELD =
  "Raise the Insta-shield (ISH-01) when a Missile-Storm starts hitting you. Only when you have it and it is off cooldown";

export const INFO = {
  // Blacklight (the Behemoth, Invoke and Strokelight pages)
  "blacklight.map.enableDeathCount": "Enables switch map after x deaths.",
  "blacklight.map.deathCount": "Switch map after x deaths",
  "blacklight.map.safety": "Find safety when low HP to repair",
  "blacklight.map.skipUnownedBoss":
    "Strokelight only. When another player gets the Strokelight first (the server never confirms our hit), stop shooting it and move on to the next map's spawn instead of helping them kill it.",
  "blacklight.map.huntWithLocator":
    "With the P.E.T. on the Enemy Locator hunting this module's boss (flag it Pet locator in the NPC table): when the locator says the boss is on this map but it is out of sight, for example dragged out of its field, fly to where the locator puts it in the roam config and fight it there. The map is never changed while the locator reports the boss here. When the locator says it is not on this map, nothing changes.",
  "blacklight.clear.cleanImpulse": "Cleans Impulse as well as Attend",
  "blacklight.clear.cleanAggressiveNpc":
    "Clear Aggressive NPC while waiting for Boss NPC if not cloaked",
  "blacklight.wait.timeToSpawnS":
    "Wait on portal or zone until x sec before spawn to fly to spot (0 to disable)",
  "blacklight.wait.waitForGroup":
    "After jumping to the next map, wait on the portal until every group member is on this map. A member whose ship is in sight counts as here at once, whatever the group window says; one out of sight is where the group window says. Members in a galaxy gate, logged out, or whose map is not known are not waited for. While waiting, NPCs that shoot the ship are answered.",
  "blacklight.wait.waitAfterJumpS":
    "Waits the selected amount of time in Seconds after jumping through a gate to the next map.",
  "blacklight.wait.waitForGroupMaxS":
    'With "Wait for group on portal" on: after this many seconds go on even if a member is still on another map, and log who is missing and where. 0 waits with no limit.',
  "blacklight.collect.collect": "Collect Behe Solar Boxes",
  "blacklight.collect.minExpBoost": "Minimum EXP Booster % required to collect, (0 to disable)",
  "blacklight.collect.collectHoldS": "Force Collect Config for x sec (Stroke and Invoke)",
  "blacklight.collect.collectNpcPercent":
    "Use Collect Config at specified Percentage (Stroke and Invoke)",
  "blacklight.collect.delayBeforeMapChangeS":
    "Set a delay to forcefully collect boxes after behe death or to manipulate next map spawn time",
  "blacklight.collect.collectDetourRadius":
    "A box this close to the hero mid-fight is picked up as a short detour from the orbit, then the fight carries on. Not while clearing a crowd, and not the boss boxes that want the collect configuration. 0 = only collect between fights.",
  "blacklight.pet.mapsToUseDmgBeacon": "Maps on which the damage beacon pet gear may be placed",
  "blacklight.pet.spawnBeaconS": "Put Damage beacon x seconds before next predicted spawn time",
  "blacklight.invoke.waitInRoamConfig":
    "Wait out the respawn, and fly to a boss sighted across the map, in the roam configuration instead of the attack one. Invoke is on a five-minute cycle, so a ship parked on the spawn spends most of its life not fighting. The attack configuration goes on when something is actually in range, and in the seconds before the boss is due. Off restores the old always-attack behaviour.",
  "blacklight.invoke.respawnS":
    "How long after a kill Invoke is expected back. Drives the spawn countdown and the map-change rule.",
  "blacklight.invoke.maxImpulseInField":
    "When more than this many Impulse sit in the Invoke spawn area and too few players are around to help, Impulse is cleared before Invoke is attacked. This cannot be switched off: a flooded field is what gets accounts killed, especially during Eternal Gate ranking events (5 Invokes per map).",
  "blacklight.invoke.impulseClearTarget":
    "Resume attacking Invoke once the spawn area is down to this many Impulse",
  "blacklight.invoke.impulseDropBuffer":
    "Added on top of the Impulse's own configured radius. Pick the nearest, then keep it until it drifts this far past the range you fight at. Without a gap the target flips to whatever is closest each tick and nothing dies. 0 disables the hysteresis.",
  "blacklight.invoke.impulseRepickS":
    "After this long on one Impulse, the nearest one takes over if it is at least 100 units nearer, often enough to keep the lap led from what is actually at the ship's heels, without the every-tick flapping that spreads damage across the crowd. 0 = only switch once the held one leaves the drop range.",
  "blacklight.invoke.gatherCircleRadius":
    "At the start of a clearing stint, fly a lap this wide in open space to pull the Impulse off the barriers before turning on them. The circle is searched for, not stored, so it works on all three BL maps. 0 turns gathering off.",
  "blacklight.invoke.gatherS":
    'How long one gathering lap may run before clearing starts regardless. A bound, not a plan: standing in the crowd not shooting is worse than shooting it from a bad spot. Ignored while "Kite for the whole stint" is on.',
  "blacklight.invoke.kiteWholeStint":
    'Keep flying the lap (a ring in open ground, or a line back and forth where no ring fits) for as long as the field is being cleared, shooting the held Impulse throughout, so the crowd stays strung out behind the ship and never catches it. Off: the lap lasts "Gather before clearing" and the normal orbit takes over.',
  "blacklight.invoke.kiteImpulse":
    "Fly the big continuous lap (ring, or line where no ring fits) whenever the target is an Impulse, not only while clearing, through the crowd, never dodging single ones. A fast ship that keeps moving takes almost no hits; one that stops to avoid an Impulse gets surrounded.",
  "blacklight.invoke.kiteImpulseCrowd":
    "How many Impulse have to be on the ship before the big lap is flown. Below this the ordinary orbit kills the add where it stands: the lap is the answer to being surrounded, and flown for one or two it is just a long walk away from a kill (on 1-BL a circle that wide does not fit at all). 1 flies it for every Impulse, the old behaviour.",
  "blacklight.invoke.playersToShareClearing":
    "With at least this many other players in the field, Invoke keeps priority: they are assumed to be clearing too. Raise it if the account is too weak to survive a busy field.",
  "blacklight.invoke.playersToLeaveBehind":
    "Only rotate away when this many other players remain to keep the map clear. Leaving an uncovered map means returning to a flooded field, and whoever stayed takes the Invoke you left.",
  "blacklight.invoke.arrivalMarginS":
    "Depart early enough to be sitting on the next map's spawn point this many seconds before the boss is due",
  "blacklight.invoke.fallbackTravelS":
    "Used only until a route has been flown and timed once; measured times are learned per map pair and reused afterwards",
  "blacklight.invoke.useHomeMap":
    "Always return to one main map for its Invoke respawns, and only take excursions whose full round trip fits before that spawn. Rotating freely across all three maps misses the respawns everywhere instead of catching them somewhere.",
  "blacklight.invoke.homeMapFromCompany":
    "Derive the home map from the hero's company: MMO uses 1-BL, EIC 2-BL, VRU 3-BL",
  "blacklight.invoke.homeMap": "Home map to use when it is not derived from the company",
  "blacklight.invoke.engageBudgetS":
    "How long an excursion is assumed to take once there. Counted in the round-trip check, so too low makes the bot leave before finishing and too high keeps it home.",
  "blacklight.invoke.killsBeforeMapChange":
    "Leave the map once this many Invoke respawns are queued on it and none is due soon",
  "blacklight.invoke.minToNextSpawnS":
    "Stay put when the next queued Invoke on this map is closer than this",
  "blacklight.behemoth.waitInRoamConfig":
    "Wait out the respawn, and fly to a sighted Behemoth, in the roam configuration instead of the attack one. Off by default: Behemoth's cycle is long and its field busy, so sitting ready is usually worth more than the speed. On for Invoke, whose five-minute rotation is mostly waiting.",
  "blacklight.behemoth.maxAttendInField":
    "Above this many Attend in the spawn area, stop shooting Behemoth and clear them, and only then start dragging. Set it well above the handful the boss keeps alive naturally, or the bot drags adds instead of killing the boss.",
  "blacklight.behemoth.attendClearTarget":
    "Go back to Behemoth once the field is down to this many Attend. Aim for roughly the number the boss sustains by itself: set it lower than that and the count never gets there, so the bot would clear forever and never kill the boss.",
  "blacklight.behemoth.maxClearingS":
    "Longest one clearing stint may run before returning to Behemoth anyway. 0 disables it. This is the backstop for a clear-down-to setting that is lower than the field can actually reach.",
  "blacklight.behemoth.playersToShareClearing":
    "With at least this many other players in the area, assume they are clearing too and keep Behemoth priority",
  "blacklight.behemoth.behemothDangerRadius":
    "Inside this range of Behemoth the boss reaches and slows the hero, so an Attend closer than this is dragged out before being fought. From play experience, not measured.",
  "blacklight.behemoth.dragDistance":
    "How far from Behemoth to walk an Attend before turning to fight it. Keep it comfortably above the danger radius so drift does not put the fight back in range.",
  "blacklight.behemoth.attendFollowRadius":
    "Largest gap to open on the Attend being dragged. Attend follows while the hero stays inside this and leashes back to Behemoth once the hero is further, so the drag pauses here to let it catch up.",
  "blacklight.behemoth.pullStandoff":
    "When clearing a crowd from outside it, stop this far from its nearest NPC instead of flying in. Creeps closer while nothing follows; backs off to the drag distance as soon as something does.",
  "blacklight.behemoth.crowdSize":
    "This many hostile NPCs within 500 units of an Attend make it part of the crowd, to be pulled from the edge rather than orbited, whatever its distance from Behemoth.",
  "blacklight.behemoth.kiteRadius":
    "Once Attend are following, fly a ring of this radius in open ground outside Behemoth's reach (or a line of twice this length where no ring fits), keeping them strung out behind. 0 = back off to the drag distance and hold, as before.",
  "blacklight.behemoth.maxImpulseInField":
    "Above this many Impulse in the spawn area they are cleared before the boss and the Attend, fought the Invoke way (the continuous lap, Invoke's drop buffer and re-pick interval). Attend cannot be kited through a wild Impulse crowd.",
  "blacklight.behemoth.impulseClearTarget":
    "Clear Impulse down to this many, then go back to the Attend. Same stint bound and player-sharing rule as the Attend gate.",
  "blacklight.behemoth.finishImpulseBeforeAttend":
    "Once the Impulse are down to the clear target, keep taking the ones left in the field ahead of an Attend until none it may shoot remain, because an Impulse crowd on the ship makes kiting Attend impossible. A stint that timed out or was left to other players ends as before. Off: the Attend come next as soon as the count is down.",
  "blacklight.pvpHelper.aggressiveChasePriorityTargets":
    "Aggressively chase blacklisted enemies or train leaders until destroyed, then return to Behemoth area",
  "blacklight.pvpHelper.clanWhitelist":
    'Comma-separated clan tags or clan IDs to never attack (e.g. "[TAG],1234567890")',
  "blacklight.pvpHelper.enemyRadius": "Radius to keep to the Enemy while attacking",
  "blacklight.pvpHelper.attackRadius": "Radius to attack Enemy",
  "blacklight.cloak.buyOnMainNpcDeath":
    "Buys Cloak directly after Main NPC Death (Disabling all other NPCs recommended)",
  "blacklight.cloak.buyOnNpcsCleared":
    "Buys Cloak directly after all Attend and Impulse (if enabled) are cleared",
  "blacklight.cloak.rebuy": "Buys Cloak directly after something uncloaked you",
  "blacklight.ammo.ablFirst": "A-BL shot first when Prometheus scatter is charged and loaded",
  "blacklight.ammo.doubleLockOnSpawn":
    "Strokelight module only: when the Strokelight spawns, lock and attack at once (even with Direct attack off) and send the lock + attack twice in a row",
  "blacklight.ammo.sab":
    "Swap to SAB against Blacklight NPCs. The thresholds are on the NPC Killer page under SAB-50, shared with the other modules so the two cannot drift.",
  "blacklight.pvpFormation":
    "The shield ladder for the PvP helper on BL maps, like the PvP module's and Trainwreck's. Off, the helper picks its mode from the distance to the target alone.",
  "blacklight.pvpFormation.smartFormation":
    'Automatically switch formations based on shield percentage (Ring → Heart → Star → Drill). A configuration with no shield generators fights in Drill. While on, "Run config below shield" is ignored',
  "blacklight.pvpFormation.ringToHeartPercent":
    "Switch from Ring to Heart when shield drops below this %",
  "blacklight.pvpFormation.heartToStarPercent":
    "Switch from Heart to Star when shield drops below this %",
  "blacklight.pvpFormation.starToDrillPercent":
    "Switch from Star to Drill when shield drops below this %",
  "blacklight.pvpFormation.smartConfigChange":
    'Switch to the other config in Ring when shield drops under "Config change %" (its shield pool has been refilling meanwhile) and start the formation ladder again there. Only after the shield was seen above the threshold on the current config (or 30 s later), so two drained configs do not flip back and forth; from a config with no shield, hull HP under "Config change HP %" decides instead',
  "blacklight.pvpFormation.configChangePercent":
    'Shield % under which Smart config change switches to the other config (with Smart config change off, "Run config below shield" applies instead)',
  "blacklight.pvpFormation.configChangeHpPercent":
    'On a configuration with no shield (maximum shield 0), Smart config change switches to the other config in Ring when hull HP drops below this %. 0 = use "Config change %" for the hull too. To never leave a no-shield config, turn Smart config change off',

  // Galaxy Gate
  "galaxyGate.spin":
    "Spin the enabled gates, highest priority first. Alpha, Beta and Gamma are one parts pool: enabling any of them spins all three",
  "hades.spin":
    "Spin and place this account's own Hades gate (every group member builds their own)",
  "gateSpin.enabled":
    "Spin and place this module's gates while it runs. Spinning spends free energy first, then uridium",
  "gateSpin.energyOnly": "Only spin with free energy; never pay uridium for a spin",
  "gateSpin.minUri": "Never spin a batch that would drop uridium below this",
  "gateSpin.maxSpinCost":
    "Pause when the server's uridium price per spin is above this (100 is the normal price)",
  "gateSpin.useMultiplier": "Spend the gate's accumulated multiplier on spins",
  "gateSpin.autoPlace": "Place a gate on the map as soon as it is fully built",
  "gateSpin.spinPastFullSibling":
    "Alpha, Beta and Gamma share parts. Off, spinning stops while one of them is 2/2 (one on the map and a full set built), since its rolls are thrown away. On, spinning carries on for the others",
  "gateSpin.x100UntilPercent": "Use x100 batches while the gate is below this completion",
  "gateSpin.x10UntilPercent": "Use x10 batches while the gate is below this completion",
  "gateSpin.x5UntilPercent":
    "Use x5 batches while the gate is below this completion; single spins after",
  "gateSpin.waitMs": "Delay between spin requests",
  "galaxyGate.spinForKronos":
    "Kronos is built from finished gates (4 Alpha, 3 Beta, 1 Gamma, 1 Delta, 4 Epsilon, 1 Zeta, 2 Kappa, 5 Lambda). On, only the enabled gates Kronos still needs are spun, in priority order. Once Kronos is complete, or before its progress is known, all enabled gates are spun",
  "galaxyGate.spinShipHangar":
    "Spins can pay out a hull, which goes onto the ship flown. Set: once a batch of 100 spins can be paid, outside any gate on a map with a station, the bot docks there and switches to this ship. The game puts it where that ship is parked: it spins there without moving, switches back and goes on. Nothing is spun on the ship flown meanwhile, and nothing flies the spin ship. None: spun on the ship flown",
  "galaxyGate.collectBeforeJump":
    "Needs Collect boxes. Once the next-wave portal is up, collect every box left on the map before jumping, one box at a time until it is collected or given up. Off: jump as soon as the portal is up and leave the boxes",
  "galaxyGate.dragTopLeft":
    "Keep the fight on the top-left side of the map: the ship backs off toward the top-left third when a herd pushes it, and circles its target the way that stays near a ring in the top-left quarter. Wounded NPCs then mostly flee into the same corner and the cleanup is short. On by default. A weak ship may take a little more damage than with it off; turn it off if a gate gets harder",
  "galaxyGate.corneredLast":
    "An NPC that flees (under 25% HP) into the top-left or bottom-right corner is left for last instead of chased; Protegits are finished first as they out-range the cleanup. Once only cornered NPCs remain, they're cleaned up nearest first from the corner attack radius. On by default.",
  "galaxyGate.cornerRadius":
    'How far the ship stands from an NPC parked on its flee corner while cleaning the corner up, instead of the NPC table radius. Used with "Leave cornered NPCs for last". 599 by default',
  "galaxyGate.avoidWalls":
    "Prefer the circling direction that stays away from the map edges. Only steers which way the ship circles; it never holds position. Off by default.",
  "galaxyGate.herdRetreat":
    "When enough other NPCs have the ship in their weapon range, stop circling and back off in a straight line away from them, slowly enough that the target stays in laser range. The direction is chosen once when the retreat starts; it ends when no other NPC is near its range, the target changes, or a wall is ahead",
  "galaxyGate.repairStraightFlee":
    "Pick the repair flee direction once, when the flee starts, and fly it in a straight line instead of re-deciding it every moment (which weaves left and right while fast NPCs chase). It changes direction only at a wall or when an NPC ahead blocks the way. Off: the flee takes the route that passes through the fewest NPC weapon ranges",
  "galaxyGate.endGateLeadHpPercent":
    "On the last wave (read from the NPC names, on Alpha, Beta, Gamma, Delta and Lambda), switch to the end-of-gate config once every NPC left is at or under this HP, so it is on before the payout. 0: switch when the last NPC dies",
  "galaxyGate.endGateClearS":
    "On every gate, switch to the end-of-gate config once the map has had no NPCs for this many seconds, and back when NPCs show up again. 0: off",
  "galaxyGate.stuckRadiationReset":
    "When the gate makes no progress (no kill, no new NPC, no damage on the target, no box, no wave change) for the time below, reconnect first and, if it is still stuck, fly out past the nearest map edge and die in the radiation: a ghost NPC survives a reconnect but not a death. Only while more lives are left than the gate's minimum lives and more than one",
  "galaxyGate.stuckResetS":
    "Running time with no progress before the radiation reset; the reconnect comes first, at three fifths of it",

  // Cubikon
  "cubikon.map":
    "Which x-6 map to hunt Cubikons on. Working map: no travel, the configured working map is used",
  "cubikon.firstCorner": "Corner waited at first. None skips this slot",
  "cubikon.secondCorner": "Corner waited at second. None skips this slot",
  "cubikon.thirdCorner": "Corner waited at third. None skips this slot",
  "cubikon.fourthCorner": "Corner waited at fourth. None skips this slot",
  "cubikon.rotation": "How the next corner is chosen",
  "cubikon.killNearCorner":
    "While no Cubikon is up, kill other NPCs (the NPC table decides which) that come close to the corner",
  "cubikon.attackRadius": "Another NPC is attacked only this close to the corner",
  "cubikon.dropRadius":
    "Another NPC is given up once it is further than this from the corner (at least the attack radius)",
  "cubikon.collectBifenon": "Pick up the Bifenon Cubikons drop, whatever the box table says",
  "cubikon.collectBoxes": "Also pick up the boxes the box table collects",
  "cubikon.collectRadius": "Boxes are fetched only this close to the ship or to the corner",
  "cubikon.corners": "Where each corner's Cubikon spawns (x, y)",

  // Hitac Assault
  "hitac.dockRingScalePercent":
    "Size of the hull ring docked escorts are held on, as a percentage of the measured one, so the bot orbits each escort where the game puts it instead of stacked on the mothership. The packets carry a single position for the boss and everything docked to it (the ring is applied by the client), so it is rebuilt here from per-slot offsets measured off a live Hitac 2.0. 0 stacks them on the boss",
  "hitac.farmWhileWaiting":
    "How to spend the gap between spawns. Off, the bot drifts around the nearest gate, which makes a spawn elsewhere a single jump away. On, it kills NPCs and sweeps boxes normally: which NPCs is the Kill column of the NPC table, this adds nothing of its own. Either way, chasing a sighting, holding an announced map, and collecting owed boxes all outrank it",
  "hitac.enemyMaps": "Chase a spawn on the other two companies' X-3 / X-4 as well as your own",
  "hitac.pvpMaps": "Chase a spawn on 4-1 / 4-2 / 4-3. These are open PvP",
  "hitac.chaseGraceS":
    "The per-map stay times are observed rather than published and tend to run long, so this is deliberately generous. Overshooting costs one wasted trip; undershooting misses the run entirely",

  // Eternal Blacklight
  "eternalBlacklight.lowCpu.confirmS":
    "How long the CPU stack must read empty before the low-CPU action fires. The inventory can lag the game after a login, reconnect or purchase",
  "eternalBlacklight.doubleLockOnSpawn":
    "When a Strokelight Barrage spawns in the gate, lock and attack it at once from the spawn and send the lock + attack twice in a row",
  "eternalBlacklight.cornerRule":
    "An NPC that flees (under 25% HP) toward or into the top-left or bottom-right corner is left alone while anything else can be fought, and an NPC running for its corner is left while another NPC is on the ship. The corners are cleaned up last, nearest first. On by default.",
  "eternalBlacklight.cornerAttackRadius":
    "How far the ship stands from an NPC parked on its flee corner while cleaning the corner up, instead of the NPC table radius. 599 by default",
  "eternalBlacklight.splitUberKristallons":
    "Under 25% HP an Uber Kristallon runs to the nearer of the top-left and bottom-right corners. With one already gone to a corner, the bot stops firing on the next one at 35% HP while it is on that corner's side, leads it across to the other side, then finishes it there, so the corner cleanup never faces both at once. Off by default",

  // Fiesta Gate
  "fiestaGate.difficulty":
    "Difficulty to enter with (1=Tranquil, 2=Standard, 3=Fierce, 4=Savage, 5=Mythic, or hardest available), capped to what the server has unlocked and to what the held Galaxy Coupons can pay for",
  "fiestaGate.couponReserve": "Never spend below this many Galaxy Coupons (0 = spend freely)",
  "fiestaGate.autoClaimRewards":
    "Claim reached activity-level rewards automatically while outside the gate",
  "fiestaGate.logStatus": LOG_STATUS,
  "fiestaGate.cornerRule": CORNER_RULE,

  // Trinity Trials
  "trinityTrials.difficulty":
    "Highest difficulty to run. Not unlocked yet (the gate refuses it): the next one down, then the next, down to Easy",
  "trinityTrials.noAttempts": `What to do when the gate is fully exhausted (no attribute has an attempt left). ${AUTO_ROTATION}`,
  "trinityTrials.noAttempts.action": NO_ATTEMPTS_ACTION,
  "trinityTrials.noAttempts.pauseS": "How long to wait before asking the gate again",
  "trinityTrials.noAttempts.profile":
    "Profile loaded when the action is Switch profile. Empty stops the bot instead",
  "trinityTrials.noAttempts.module":
    "Module switched to when the action is Switch module. Empty stops the bot instead",
  "trinityTrials.noAttempts.recheckS": RECHECK,
  "trinityTrials.logStatus": LOG_STATUS,
  "trinityTrials.cornerRule": CORNER_RULE,

  // Mimesis Mutiny
  "mimesisMutiny.collectBoxes":
    "Outside the escort, collect boxes by your box table; off collects none. Inside the escort every box is collected whatever this and the box table say: during the run those within 1800 of the EM Freighter, and when the exit gate appears every box left on the map before jumping out",
  "mimesisMutiny.leaveBelowHpPercent":
    "After the run the whole map is a radiation zone: stop sweeping the leftover boxes and jump out once hull drops below this. 0 sweeps everything",
  "mimesisMutiny.collectWhileFighting":
    "Pick up a box this close to the hero in the middle of a fight, never leaving a target under 25% HP. 0 collects only between fights",
  "mimesisMutiny.rotateElitesMs":
    "Inside the escort only (the key farm keeps its target like Kill & Collect): after this long on one elite (NPC priority -1000 or lower, such as Terror or Reflector), move to one not hit yet, so damage counts on several for their top-damage reward packages. 0 is off",
  "mimesisMutiny.leechAfterMin":
    "This many minutes into the escort, use Energy Leech when hull drops under the percent below. -1 never",
  "mimesisMutiny.leechBelowHpPercent":
    "Hull percent under which Energy Leech is used, once the minutes above have passed",
  "mimesisMutiny.useJumpCpu":
    "Leave the farm for the entrance with the fitted Jump CPU, straight to your X-1, only where it can jump from: Jump CPU 1 from X-2 to X-4 (not 4-X), Jump CPU 2 from everywhere but 5-X and the BL maps, neither in or just after battle. Elsewhere the bot flies to the nearer X-1 or X-8",
  "mimesisMutiny.endMode":
    "Ship config and formation once the EM Freighter is done: for sweeping the leftover boxes and leaving through the radiation (a fast formation, e.g. STAR)",
  "mimesisMutiny.startTravelS":
    "How long before the EM Freighter spawns to stop farming, fly to the entrance on X-1 / X-8 and wait there. The bot jumps in once the 5-minute entry window opens; the portal refuses anyone earlier. Leave room for the trip from your farm map",
  "mimesisMutiny.followRadius":
    "How far from the EM Freighter to wait when there is nothing to fight, and while repairing. Keep it inside the protection zone: the rest of the map is a radiation zone",
  "mimesisMutiny.logStatus": LOG_STATUS,
  "mimesisMutiny.cornerRule":
    "An NPC that flees (under 25% HP) toward or into the top-left or bottom-right corner is left alone while anything else can be fought. On by default",
  "mimesisMutiny.noAttempts":
    "What to do with no Escort Keys or while the next freighter is not due. Farm working map (the default) kills and collects on the working map (make it a map where the Mimesis squads drop keys, e.g. 4-2) and leaves for the entrance in time. Not used while this account's Auto Rotation plan has a rule for Mimesis Mutiny: Auto Rotation picks what runs then",
  "mimesisMutiny.noAttempts.action":
    "Farm the working map until the next escort (comes back by itself), stop, pause and re-check, load another profile, or switch to another module",
  "mimesisMutiny.noAttempts.pauseS": "How long to wait before checking the event again",
  "mimesisMutiny.noAttempts.profile":
    "Profile loaded when the action is Switch profile (point it at a key-farm profile). Empty stops the bot",
  "mimesisMutiny.noAttempts.module":
    "Module used when the action is Switch module. Empty stops the bot",
  "mimesisMutiny.noAttempts.recheckS":
    "When closed with no server time, look again after this long. Kept per account across restarts",

  // Follow
  "follow.masterId":
    "User id of the ship to follow. 0 = use the group leader (or any group member)",
  "follow.followGroupLeader": "With no master id set, follow the group leader",
  "follow.followRadius": "How far from the follow point the hero may drift before it moves again",
  "follow.followOffset":
    "Keep this far from the master at a fixed side picked once per session, instead of stacking on it. 0 = fly onto the master",
  "follow.helpAttack": "Attack the master's target",
  "follow.defendGroup":
    "When not helping the master, attack a player who is shooting the hero or a group member",
  "follow.collectWhileIdle": "Collect boxes near the master while it is idle",
  "follow.collectRadius": "Largest distance from the hero to a box worth collecting",
  "follow.copyFormation": "Use the same drone formation as the master",
  "follow.keepAtDeadLocation":
    "When the master disappears, wait where it was last seen for 30 s before parking at a portal",
  "follow.useIshAtHpPercent": "Fire ISH when the hero's HP falls to this share. 0 = never",
  "follow.useEmpAtHpPercent": "Fire EMP when the hero's HP falls to this share. 0 = never",
  "follow.travelToMasterMap":
    "Follow the master to other maps, through the portal it took or by map travel",
  "follow.acceptGroupInvites": "Accept the first group invite while not in a group",
  "follow.locateForMaster":
    "When the master (one of the fleet's accounts) sees none of its mission's NPCs, put the P.E.T. on its Enemy Locator to find them and tell the master where",
  "follow.reloadIfMasterMissing":
    "Reconnect when the group says the master is right here but its ship has not shown for 10 s (at most once a minute)",

  // Train Builder
  "trainBuilder.company":
    "Company to choose when a server asks for one at login: a new account often has none yet, and there is nowhere to read the intended one from. Choosing is permanent per server. Not set makes the login fail with a clear message instead of guessing. Use one profile per company. Applies whenever any levelling stage is enabled.",
  "trainBuilder.showLevel":
    "Add the account's level to the Train Builder status on the bot window. Turning it off leaves it out.",
  "trainBuilder.showQuestStatus":
    "Show every running mission in the Train Builder status, one objective each, including what must be killed or collected, current progress and how much is left.",
  "trainBuilder.levels07.enabled":
    "Level a new account through the starter quest chain. The bot flies to the home-base quest giver (1-1 / 2-1 / 3-1), talks to it and accepts the next starter quest, through the Devolarium Attack starter gate, then parks. Requires the Train Builder module to be the selected module.",
  "trainBuilder.levels07.clanTag":
    'The clan to apply to, by its tag or its name, used when you click Apply to clan below: the bot never applies on its own. Each account searches the clan directory on its own server and applies to the clan whose tag or name matches this exactly (case-insensitive). The server\'s own search is a loose match ("PvP" also returns clans merely containing it), so an inexact hit is never applied to. A member of that clan still has to accept; the clan quest finishes when they do, and the bot keeps levelling meanwhile.',
  "trainBuilder.levels07.applyToClan":
    "Send the clan application now: every connected account using this profile looks up the clan above and applies. This is the only way an application is sent: the bot never applies by itself. Asks before sending and shows how many applied. Accounts already in a clan, or that applied in the last minute, are skipped.",
  "trainBuilder.levels07.stopAtLevel7":
    "Stop the account the moment it reaches level 7, even mid-mission: it flies home, parks at the quest panel and logs that it needs you to take over. Turn it off to keep levelling with no ceiling: the missions still run, and afterwards the bot keeps hunting the home 3rd map until you stop it yourself.",
  "trainBuilder.levels717.enabled":
    "Levels 7 to 17 through the mission centers: mission 101001, then four batches of missions taken at the company's x-4, x-8 and x-5 mission centers and worked on their maps, the kill-players ones as push quests on the players chosen below. While no mission can be taken yet, easy kill quests from the home quest giver or kills on the home x-3 fill the gap. At level 17 it waits at the x-8 mission center. Only one stage may be enabled.",
  "trainBuilder.levels717.respectNpcTable": RESPECT_NPC_TABLE("7 - 17 levels"),
  "trainBuilder.levels717.push.playersTag": PLAYERS_TO_KILL(" (115003, 115005, 115006)"),
  "trainBuilder.levels717.push.useSaturnNpcs": SATURN,
  "trainBuilder.levels717.push.maps": MAPS_TO_VISIT,
  "trainBuilder.levels717.push.rotateAfterMin": ROTATE_MAPS,
  "trainBuilder.prometheus.enabled":
    "The Prometheus chain, missions 117041 to 117050: each taken at the company's x-8 mission center and worked on its BL map (1-BL / 2-BL / 3-BL), Promerium applied to the lasers and rockets where a mission asks. Only one stage may be enabled.",
  "trainBuilder.prometheus.respectNpcTable": RESPECT_NPC_TABLE("Prometheus quests"),
  "trainBuilder.prometheus.safeMode":
    "Off: hunt and circle the NPC as usual. On: engage the NPC, then, while in combat (CMBT), back off slowly to the nearest portal still shooting, and stay parked there. At the right distance the ship keeps shooting (CMBT) without taking damage; parked, it only moves a little to correct that distance: away from the NPC when hit, closer when the state drops to OOR.",
  "trainBuilder.afterwards.enabled":
    "Works the missions the account already holds, one after another, on the map chosen below: kills, collecting, and kill-players missions. No mission center is visited; a mission it can't work is skipped and logged. With none left it parks at the nearest portal. Only one stage may be enabled.",
  "trainBuilder.afterwards.workingMap":
    "The map the missions are worked on. Leave it unset to stay on whatever map the ship is on, so you can steer it by hand. Kill-players missions follow the Push quests maps below instead while they are up.",
  "trainBuilder.afterwards.respectNpcTable": RESPECT_NPC_TABLE("Afterwards"),
  "trainBuilder.afterwards.push.playersTag": PLAYERS_TO_KILL(
    " of whatever missions the account is holding",
  ),
  "trainBuilder.afterwards.push.useSaturnNpcs": SATURN,
  "trainBuilder.afterwards.push.maps": MAPS_TO_VISIT,
  "trainBuilder.afterwards.push.rotateAfterMin": ROTATE_MAPS,

  // Quarantine
  "quarantine.waitForMoreS":
    "Once the minimum is in the group, keep waiting on the staging map while it still grows: go in when the group is full or nobody joined for this many seconds. 0 = go in at the minimum",
  "quarantine.buyPrcBooster":
    "Buy the PRC booster (booster_prc-b00) from the shop while inside the gate when it is about to run out. Spends uridium",
  "quarantine.prcBoosterBuyBelowMin":
    "Buy once the booster has this many minutes or less left. 0 = only once it has run out",
  "quarantine.lowCpu.confirmS":
    "How long the CPU stack must read empty before the low-CPU action fires. The inventory can lag the game after a login, reconnect or purchase",
  "quarantine.cornerRule": CORNER_RULE,

  // Galaxy Trek Dailies
  "galaxyTrekDailies.quests": "Which of the 16 daily quests to attempt",
  "galaxyTrekDailies.mineType": 'Mine dropped for the "Use 30 mines" daily',
  "galaxyTrekDailies.assemblyRecipe":
    'Recipe built and collected for the "Collect 10 assembled items" daily',
  "galaxyTrekDailies.ggeuGate": 'Gate dispatched to spend a GGEU for the "Use 1 GGEU" daily',
  "galaxyTrekDailies.abgGate": "Which of the three gates to run for the ABG daily",
  "galaxyTrekDailies.dzkGate": "Which of the three gates to run for the DZK daily",
  "galaxyTrekDailies.permitRetriever": 'Dispatch retriever sent for the "Use 3 Permits" daily',
  "galaxyTrekDailies.permitPlusRetriever":
    'Dispatch retriever sent for the "Use 1 Permit Plus" daily',
  "galaxyTrekDailies.noAttempts": `What to do once every enabled daily is done, or only chores that need no hero (assembly, dispatch, gate spinning) are left. A pause lifts early as soon as a task appears. ${AUTO_ROTATION}`,
  "galaxyTrekDailies.noAttempts.action": NO_ATTEMPTS_ACTION,
  "galaxyTrekDailies.noAttempts.pauseS":
    "Longest wait before re-checking. Lifts early when a gate becomes enterable or a new day's list arrives",
  "galaxyTrekDailies.noAttempts.profile":
    "Profile loaded when the action is Switch profile. Empty stops the bot instead",
  "galaxyTrekDailies.noAttempts.module":
    'Module switched to when the action is Switch module. Empty stops the bot instead. Background chores only continue if "Run chores in the background" is on',
  "galaxyTrekDailies.noAttempts.recheckS": RECHECK,
  "galaxyTrekDailies.backgroundDailies":
    "Keep dropping mines, crafting, dispatching and spinning gates while another module flies. Off by default: it spends uridium and consumables without Galaxy Trek being the selected module",
  "galaxyTrekDailies.spin":
    "Build the gates the ABG, DZK and GGEU dailies need by spinning the gate builder. One daily spins at a time, in quest-table priority order; off, gates already built still run and unbuilt ones wait",
  "galaxyTrekDailies.buildGgeuAssembly":
    "Craft a GGEU in the assembly when the GGEU daily needs one and none is in the hangar",
  "galaxyTrekDailies.cornerRule": `${CORNER_RULE}. Only inside gate and Vortex of Greed maps`,

  // Voyager's Ascent
  "voyagersAscent.difficultyLevel":
    "Highest difficulty to run. Not unlocked yet: the highest one below it that is",
  "voyagersAscent.noAttempts": `What to do once a fresh gate window shows no free run and no token left. ${AUTO_ROTATION}`,
  "voyagersAscent.noAttempts.action": NO_ATTEMPTS_ACTION,
  "voyagersAscent.noAttempts.pauseS":
    "How long to wait before asking the gate again. The exhausted latch drops when it lapses",
  "voyagersAscent.noAttempts.profile":
    "Profile loaded when the action is Switch profile. Empty stops the bot instead",
  "voyagersAscent.noAttempts.module":
    "Module switched to when the action is Switch module. Empty stops the bot instead",
  "voyagersAscent.noAttempts.recheckS": RECHECK,
  "voyagersAscent.logStatus": LOG_STATUS,
  "voyagersAscent.cornerRule": CORNER_RULE,

  // Vortex of Terrors
  "vortexOfTerror.petLootsOddPriority":
    "The hero skips boxes whose priority is an odd number; after each wave the pet switches to Auto Looter and picks them up. The hero stays next to the boxes and does not jump to the next wave or leave until the pet has collected all of them, for up to about 3 minutes per wave; after that the hero collects whatever is left. Needs the Auto Looter gear and the pet out, otherwise the hero collects them as usual",
  "vortexOfTerror.noAttempts": `What to do after a run or when the entrance stays unavailable. ${AUTO_ROTATION}`,
  "vortexOfTerror.noAttempts.action":
    "Stop, pause and re-check, load another profile, switch to another module, or farm the working map until the gate opens again (comes back by itself)",
  "vortexOfTerror.noAttempts.pauseS": "How long to wait before checking the gate again",
  "vortexOfTerror.noAttempts.profile":
    "Profile loaded when the action is Switch profile. Empty stops the bot",
  "vortexOfTerror.noAttempts.module":
    "Module used when the action is Switch module. Empty stops the bot",
  "vortexOfTerror.noAttempts.recheckS": RECHECK,

  // Gauntlet of Plutus
  "gauntletOfPlutus.easyVersion": "Run the Easy gate (X-1 entry) instead of Normal (X-8)",
  "gauntletOfPlutus.endGateConfig": "Ship mode when Plutus HP drops below 30%",
  "gauntletOfPlutus.autoEmp": "Fire EMP when Plutus applies slow debuff",
  "gauntletOfPlutus.logStatus": LOG_STATUS,
  "gauntletOfPlutus.cornerRule": CORNER_RULE,

  // Vortex of Greed
  "vortexOfGreed.fightBoss":
    "Attack the boss that spawns at minute 10. Its last hit gives Bounty Target status, which makes the hero evacuate at once (and a target for every player); off leaves it to others",
  "vortexOfGreed.evacuateAtCoins":
    "Go to an Evacuation Zone once carrying this many Stellar Coins. Coins are only kept by evacuating; a death drops them. If enough of the session is left, the hero goes back in after evacuating. 0 evacuates as soon as a zone is found",
  "vortexOfGreed.evacuateBelowS":
    "Evacuate whatever is carried once the session has this many seconds left. Zones appear at minute 8, so up to 420",

  // Labyrinth module
  "labyrinth.chaseSynk":
    "Cross maps to wherever the Synk is; every portal costs a Labyrinth key. The Synk must be on in the NPC table. With both chases on, the one with the lower priority number there goes first; if they are equal, the nearer one",
  "labyrinth.chaseSkoll":
    "Cross maps to wherever a Skoll was announced; every portal costs a Labyrinth key. The Skoll must be on in the NPC table. With both chases on, the one with the lower priority number there goes first; if they are equal, the nearer one",
  "labyrinth.labMaps":
    "The maps the bot may go to, also when it chases. It crosses another one only when there is no other way",
  "labyrinth.zones":
    "The sides of those maps the bot may go to, also when it chases. It crosses another one only when there is no other way",
  "labyrinth.whenClosed":
    "What to do while the Labyrinth is closed. The bot finishes what is near, leaves through the exit and does this until 2 minutes before it opens, then waits beside the entrance on X-1",
  "labyrinth.whenClosed.action":
    "Stop, wait beside the entrance, load another profile, run another module, or farm the working map. After Switch profile the bot does not come back by itself",
  "labyrinth.whenClosed.pauseS":
    "Longest pause before looking again; it ends sooner when the Labyrinth opens",
  "labyrinth.whenClosed.profile":
    "Profile loaded when the action is Switch profile. Empty stops the bot instead",
  "labyrinth.whenClosed.module":
    "Module that runs when the action is Switch module. Empty stops the bot instead",

  // Palladium
  "palladium.sellAtCargoPercent":
    "Cargo fill at which the collect ship stops collecting and the palladium is sold",
  "palladium.sellHangars":
    "Ship that sells at the 5-2 refinery. Saved per account. With both hangars set, each ship only does its own job",
  "palladium.collectHangars":
    "The only ship that collects palladium, and only in 5-3. Saved per account",
  "palladium.sellShipLogoutInBase":
    "On: the sell ship flies into the 5-2 base and logs out there to switch back to the collect ship. Off: it logs out where it stands",
  "palladium.sellLoadout":
    "Auto Loadout puts this template on the sell ship, e.g. a repair bot. Rows it doesn't name stay as they are. None: the sell ship is left as it is",
  "palladium.usePet": "Manage the pet while the collect ship farms",
  "palladium.petGear": "Gear the pet uses while farming",

  // Quest Module
  "quest.respectWorkingMap":
    'Work the missions on the Working map set in the bot\'s General settings. Turn this off to let the ship travel by itself to a map that has what the mission asks for: its NPCs, its bonus boxes (x-1 to x-8) or its ore field. Either way, an objective whose mission names its own map (an ON_MAP condition, e.g. "on 5-1") is worked on that map.',
  "quest.respectNpcTable":
    "Use every NPC marked for killing in the NPC Killer table while working a mission. Turn this off to attack only the NPCs the current mission still requires.",
  "quest.showStatus":
    "Show every running mission in the module status on the bot window, one objective each, with current progress and how much is left. The mission being worked comes first.",
  "quest.onlyTaken":
    "Work only the missions ticked to take below (and, with Take event quests, the event missions). Other missions the account holds are left alone.",
  "quest.takeEvents":
    "Take the event missions the quest giver offers, so an event's mission chain goes on by itself, each next mission taken once the last is done or failed.",
  "dailyQuests.seasonPass": "Work the Season Pass's missions (always running, nothing to accept)",
  "dailyQuests.returnBattlePass":
    "Work the Return Battle Pass's missions (always running, nothing to accept)",
  "dailyQuests.missionControl":
    "Take the daily and weekly missions at your company's quest giver (once a day) and work them",
  "dailyQuests.season":
    "The Season Pass's season missions and the Return Battle Pass's one-off missions",
  "dailyQuests.tasks":
    "Damage, travel distance and laser / rocket missions fill up on their own while these are worked",
  "dailyQuests.tasks.sellingOre":
    "Sell an ore through the Ore Seller (it must be on). Prometium, Endurium and Terbium are mined first when the hold has too little; a refined ore is sold only from what the hold has. A mission that takes any ore never sells Seprom, Promerium or Osmium; palladium is sold on 5-2",
  "dailyQuests.tasks.usingMines":
    'For "use mines" missions: lays an ACM-01 every half minute while the other missions are worked, and with none of those left flies around your x-2 until they are done. Never near another player',
  "dailyQuests.tasks.saturnNpcs":
    "Take the missions that ask for players to be destroyed and do them on Saturn NPCs, on 4-1 to 4-5 and your company's x-BL. Never shoots a real player, but those are PvP maps: others may shoot you. Off: such missions are left alone",
  "dailyQuests.tasks.notDone":
    "Mission kinds this module cannot do, listed so you know to do them yourself. Galaxy gates include Trinity Trials and Voyager's Ascent: this module never flies a gate for a mission",
  "dailyQuests.tasks.rewards":
    "Tick a reward and every Mission Control mission that does not pay it is skipped. Both ticked: a mission that pays either one is done. None ticked: all missions are done. Season Pass and Return Battle Pass missions are always done",
  "dailyQuests.tasks.rewards.armoryTokens":
    "Skips the Mission Control missions that do not pay Armory tokens (with Echo keys ticked too, a mission that pays either is done)",
  "dailyQuests.tasks.rewards.echoKeys":
    "Skips the Mission Control missions that do not pay Echo keys, any colour (with Armory tokens ticked too, a mission that pays either is done)",
  "dailyQuests.usePetLocator":
    "Find a mission's NPCs that only an event spawns with the P.E.T.'s Enemy Locator: the P.E.T. is taken out for it and the ship flies to where it points. Off leaves the P.E.T.'s gear alone",
  "dailyQuests.rerollUnworkable":
    "Use a pass's free reroll on a daily or weekly mission to kill or damage players or upgrade lasers with ore. The free one is always used first; uridium only if you allow it below",
  "dailyQuests.uridiumRerollsADay":
    'How many times a day the bot may pay uridium to reroll a Season Pass daily or weekly mission it cannot do, once the free reroll is used. Each costs what the game asks (a weekly one was seen at 500). 0: never spends uridium. Needs "Reroll missions it cannot do"',
  "quest.petLocator":
    "Find NPCs that only an event spawns (the Ice Meteoroid, say) with the P.E.T.'s Enemy Locator: the P.E.T. is taken out for it even with the P.E.T. off, and the ship flies to where it points. Needs the Enemy Locator gear.",
  "quest.maps":
    "The maps the Quest Module may work quests on, the nearest with what a quest needs first. None ticked: any map. A quest that names its map is worked there anyway. Keep event NPC hunts to safer maps (your company's x-3 and x-4, say) instead of the PvP-heavy x-5 to x-8.",
  "quest.push.enabled":
    'Work the missions that ask for players to be shot ("push" missions), using the settings below, meant for your own helper account, brought to the map the bot is on. Off leaves those missions alone: without a helper to shoot, one would hold the module on that mission for good.',
  "quest.push.playersTag": PLAYERS_TO_KILL(""),
  "quest.push.useSaturnNpcs": SATURN,
  "quest.push.maps":
    "Temporary working maps for the push missions only. The bot flies to the first selected map when a kill-players mission comes up and works it there; leave it empty to work it where the module would anyway.",
  "quest.push.rotateAfterMin": ROTATE_MAPS,

  // Kristallon Apotheosis
  "kristallonApotheosis.entryMap":
    "Which X-1 to enter the Emperor Kristallon arena from. Own company is 1-1, 2-1 or 3-1 by faction; an enemy X-1 needs level 16",

  // Spaceball
  "spaceball.followDistance":
    "How far from the Spaceball to stay while shooting it to push it (laser range is about 600)",
  "spaceball.collectCargo":
    "Pick up the cargo destroyed ships drop (FROM_SHIP boxes), whatever the box table says",
  "spaceball.collectRadius":
    "Only cargo this close is fetched: other players take it within seconds",
  "spaceball.travelToMap": "Fly to 4-4, where the Spaceball is played, when on another map",

  // Deep Space Echoes
  "deepSpaceEchoes.killTarget.radiusPercent":
    "Scale of each NPC's table radius on destroy-one-enemy levels. 100 = the NPC table as it is, never above 600u (the laser's reach)",
  "deepSpaceEchoes.killTarget.targetOrder":
    "Target only: straight for the target. Its death ends the level and removes every other NPC; storms and adds only while it cannot be shot. Nearest: the nearest NPC first",
  "deepSpaceEchoes.killTarget.instaShield": INSTA_SHIELD,
  "deepSpaceEchoes.defense.radiusPercent":
    "Scale of each NPC's table radius on defense levels. The attackers shoot the ally, not you, so you can close in: 70% puts Saimon and Reflector (450u) at 315u. Never above 600u. Which attacker is fought first, and waiting near the ally for the next wave, is automatic",
  "deepSpaceEchoes.defense.targetOrder":
    "Protect the ally: fight what is hurting the Command Center / escort most near it, and wait for the next wave out from it. Nearest: the nearest NPC first. Bosses first: Missile-Storms, then the boss list, then the nearest (the order before October 2026)",
  "deepSpaceEchoes.defense.waitDistance":
    "Protect the ally only: how far out from the ally to wait while there is no enemy on the field. An incoming wave is flown out to and met. 0 waits right by the ally",
  "deepSpaceEchoes.defense.followTransport":
    "Transport Ship levels: while no enemy is on the map, fly along beside the Transport Ship, a little ahead of it on its course, instead of waiting where the last fight ended. Works with any target order.",
  "deepSpaceEchoes.defense.followDistance":
    "How far from the Transport Ship to fly while following it.",
  "deepSpaceEchoes.defense.instaShield": INSTA_SHIELD,
  "deepSpaceEchoes.killAll.radiusPercent":
    "Scale of each NPC's table radius on destroy-all levels. 100 = the NPC table as it is, never above 600u (the laser's reach)",
  "deepSpaceEchoes.killAll.targetOrder":
    "Missile-Storm first: kill Missile-Storms before anything else (they out-range you). Nearest: the nearest NPC first. Also used while a level's objective is not known yet",
  "deepSpaceEchoes.killAll.bossOnly":
    "While a boss from the boss list is alive, attack and circle only it; the rest of the wave is fought once it is dead. A Missile-Storm is still killed first",
  "deepSpaceEchoes.killAll.instaShield": INSTA_SHIELD,
  "deepSpaceEchoes.mode":
    "Farm replays low levels for damage and Echo chests; Push climbs toward level 50",
  "deepSpaceEchoes.farmResetAboveLevel":
    "Farm only: reset back to level 1 once the current level passes this",
  "deepSpaceEchoes.farmRestartAtLevel":
    "Farm only: level to restart at after a reset (the gate will not start without one). The highest offered level at or below this is used; levels above 1 cost uridium. Push always restarts at the highest level offered",
  "deepSpaceEchoes.uridiumReserve":
    "Uridium the module will not spend past: covers level jumps, entry permits and Echo keys. The only bound on what a session spends",
  "deepSpaceEchoes.bossNames":
    'Comma-separated NPC names (part of the name is enough, e.g. "Emperor Sibelon"). The boss for "Attack only the boss"',
  "deepSpaceEchoes.rsbEveryTarget":
    "On timed levels, fire RSB-75 at every NPC with 100,000 hull or more, not only at the NPC table's RSB ones. RSB is an extra shot every 3 s (about +40% damage) and uses premium ammo. Needs RSB-75 turned on on the NPC Killer page. Defense levels follow the NPC table; nearly dead NPCs never get RSB",
  "deepSpaceEchoes.leaveWhenDone":
    "Return to X-1 instead of parking in the Command Hall once the module stops",
  "deepSpaceEchoes.collectCommonChests":
    "Pick up green Echo chests: they need a Common Echo Key (80,000 in the shop)",
  "deepSpaceEchoes.collectRareChests":
    "Pick up blue Echo chests: they need a Rare Echo Key (100,000 in the shop)",
  "deepSpaceEchoes.collectEpicChests":
    "Pick up purple Echo chests: they need an Epic Echo Key (150,000 in the shop)",
  "deepSpaceEchoes.collectLegendaryChests":
    "Pick up red Echo chests: they need a Legendary Echo Key, which is not sold for units",
  "deepSpaceEchoes.autoBuyKeys":
    "Buy a key when an enabled chest is lying in the hall and you hold none. One at a time, never for Legendary, and never past the uridium reserve. To stock up ahead of time instead, enable the Echo Key rows in Auto Buy Items",
  "deepSpaceEchoes.pushStopAtLevel": "Push only: stop entering once the current level reaches this",
  "deepSpaceEchoes.shipHangar":
    "The one ship taken into the gate. Required: left unset the module loads your hangar into this list and waits rather than choosing for you",
  "deepSpaceEchoes.autoBuyTicket":
    "Buy a Travel Permit before each attempt, and for resets (8,000 each)",

  // ???-Traveller
  "unknownMap.onArrival": "What to do once the Jump CPU lands on the ??? map",
  "unknownMap.autoBuy":
    "When no JP-01 Jump CPU is fitted, it is always fitted from the inventory at the X-1 hangar (a full extras row gives up its ammo auto-buy, smart bomb or turbo CPU). On: when the inventory has none, buy one first",
  "unknownMap.keepTravelling":
    "After dying on the ??? map, travel there again. Off: wait at the home map",

  // Base Destroyer
  "baseDestroyer.modulesFirst":
    "Modules are what shoot back, so clearing them first is usually survivable where going straight for the hull is not. Boosters and wrecks are always skipped.",
  "baseDestroyer.defendersFirst": "Deal with defending players before touching the station.",
  "baseDestroyer.defendersLast": "Only turn on defenders once the station is unavailable.",
  "baseDestroyer.approachDistance":
    "Distance at which the bot stops closing in and starts fighting the station.",
  "baseDestroyer.orbit":
    "How to stand while shooting a station, and how much of its ring to clear before turning on the centre.",
  "baseDestroyer.orbit.mode":
    "Circling is the way the bot fights players: hardest to hit, and it drags the ship through the other modules' firing arcs, so it is only safe once the ring is empty. Kiting holds a chosen spot and shuffles inside it: a stationary ship is a free hit, a wandering one leaves the quiet spot. Standing still takes the least damage and is the easiest to hit.",
  "baseDestroyer.orbit.range":
    'How far from the module being shot to stand. Circling orbits at it; the other two modes hold it. The spot is picked to be the one the surviving laser and rocket modules can reach least, which is what "stand near a non-shooting module" means for a bot.',
  "baseDestroyer.orbit.onlyModulesThatShootBack":
    "Lasers and rockets only. Off also spends time on the repair module and the boosters: all modules before the centre. The repair module is worth it before a long hull grind; the boosters usually are not.",
  "baseDestroyer.orbit.clearWholeRing":
    "Kill every module before the centre, whatever the mode. Off, kiting and standing still stop once the LASERS are gone and leave the rockets alive: they are harder to evade but hit for less and can miss. Circling always clears everything regardless, because a circling ship turns its back on whatever it leaves standing.",
  "baseDefend.stationRepair.enabled":
    "Emergency-repair damaged modules of our own clan station while defending it. Costs URIDIUM, per module, at the price the server states on the module, which is why this is off by default.",
  "baseDefend.stationRepair.repairBelowPercent":
    "Repair a module once it drops under this share of its hitpoints. Low on purpose: repairing at the first scratch spends the budget on modules that were never in danger.",
  "baseDefend.stationRepair.maxUridiumPerModule":
    "Skip any module whose emergency repair costs more than this. The price is read from the server, not assumed. 0 means no ceiling.",
  "baseDefend.stationRepair.sessionUridiumBudget":
    "Stop repairing after committing this much uridium in one session. Counted from the prices the server quotes and reset when the bot restarts. 0 means no budget, which is not recommended for an unattended run.",
  "baseDefend.stationRestock.enabled":
    "When an attacker destroys a module on your clan station the slot is left empty. This puts one back from your own module stock: free, but the pool is shared with every other station you have contributed to, which is why it is off by default. Installing takes FOUR minutes on a built station, and flying out of range during it loses the module.",
  "baseDefend.stationRestock.minCentreLevel":
    "Lowest upgrade level accepted for a module going into a centre slot, the hull or the deflector.",
  "baseDefend.stationRestock.minSupportLevel":
    "Lowest upgrade level accepted for the repair module and the three boosters.",
  "baseDefend.stationRestock.minLaserLevel":
    "Lowest upgrade level accepted for lasers, which are wanted in numbers and so held to less.",
  "baseDefend.stationRestock.allowDegradedModules":
    "Once the modules that meet the levels above run out, use under-level lasers and rockets anyway. Off leaves the slot for a clan-mate with something better; on is the right answer for a station under sustained attack, where anything shooting back beats a hole.",
  "baseDefend.stationRestock.upgradeLowerLevelModules":
    "While defending, swap a module already on your clan station for a better one of the same kind out of your stock. Restocking fills holes; this raises the floor on a station built from whatever the clan could spare. Same type only and only for a strictly higher level, it spends from the same module pool and the same per-session limit, and it needs the clan's replace right.",
  "baseDefend.stationRestock.keepCentreModules":
    "Leave the two centre modules out of the upgrade above. Replacing one takes the old module off for the FOUR minutes the new one spends installing: a base loses its shield while its deflector is swapped and is one-shot while its hull is. On by default; turn it off only for a station nobody is shooting at.",
  "baseDefend.stationRestock.maxModulesPerSession":
    "Stop after putting this many modules into one station. The backstop for a base being ground down faster than it can be restocked, with the bot feeding an inventory into it one module at a time. 0 means no limit.",
  "baseDefend.stationOpening.enabled":
    "Take the deflector down inside the window below so the station banks time. A station that is shielded SPENDS its stacked time; one that is open FILLS it, at about 690 minutes per hour during prime time against 120 outside, so an hour in the window is worth nearly six outside. Off by default: an open station is an attackable station, which is the whole reason to do it while the clan is online.",
  "baseDefend.stationOpening.windowStartHour":
    "Hour the window starts, in SERVER local time. Prime time is 18:00 to 21:00 on most servers and an hour later on some, so set this to what the clock in the game says rather than your own. The minute is the field below.",
  "baseDefend.stationOpening.windowStartMinute":
    "Minute of that hour: 18 / 30 starts the window at 18:30.",
  "baseDefend.stationOpening.windowEndHour":
    "Hour the window ends, exclusive with its minute: 21 / 00 means up to 20:59, 21 / 30 up to 21:29. A window that wraps midnight works: 22:00 to 2:00 is four hours across the boundary.",
  "baseDefend.stationOpening.windowEndMinute":
    "Minute of the end hour, exclusive: 21 / 15 ends the window at 21:14.",
  "baseDefend.stationOpening.stackBelowH":
    "Skip a station that already has this much banked. The ceiling is 48 hours and anything past it is lost, so a nearly-full station gains nothing for the risk of being open.",
  "baseDefend.stationOpening.openForMin":
    "How long to leave it open. Clamped to what the server states for the station, never to this number alone.",
  "baseDefend.stationOpening.openBelowShieldMin":
    "Opens a station of ours whose shield has less than this many minutes left, outside the prime-time window (0: off). Opening it just before the shield runs out costs far less than the two hours it opens by itself. A station on another map is set off for in time, and one under attack is never left for it. The safeguards below still apply.",
  "baseDefend.stationOpening.lowShieldOpenForMin":
    "How long to open it for under the rule above. The server's minimum, 30, by default, and clamped to what the server states for the station like the prime-time duration.",
  "baseDefend.stationOpening.openAndMoveOn":
    "Open a station and go straight to the next one instead of staying to defend it. Only does anything with opening AND map cycling both on: the three together turn this account into a dedicated opener that walks the clan's stations and takes every deflector down as fast as it can reach them. One ship then covers all of them, the same way every day, instead of needing a person per base. It leaves each station undefended, which is what the safeguards below are for.",
  "baseDefend.stationOpening.maxEnemiesNearby":
    "Refuse to open while more than this many enemies are near the station. 0 means open only when nobody hostile is around, which is the safe default. Raise it only if the clan is actively escorting the opener.",
  "baseDefend.stationOpening.enemyRadius":
    "How close a player has to be to count. Generous on purpose: the question is not who can shoot the station this second, it is who is close enough to be here when the shield drops.",
  "baseDefend.stationOpening.ignorePveModePlayers":
    "Do not count players in PvE mode toward the limit above. They cannot shoot the hero and are not going to attack the station, and counting them makes a busy farming map permanently unopenable, which means the feature never fires on the maps with the most traffic.",
  "baseDefend.stationOpening.blockingClanTags":
    "Comma-separated clan tags. Blank means any enemy blocks an opening. Set it when one rival clan is the actual threat and the rest of the server is scenery: it opens far more often without opening into the fleet that matters.",
  "baseDefend.stationOpening.minModuleHealthPercent":
    "Every module must be above this before the station may be opened. The WEAKEST module decides, not the average: an average hides the one nearly-dead slot behind nine healthy ones, and that slot is exactly what an attacker finishes first.",
  "baseDefend.stationOpening.repairToOpen":
    "While a station is shielded and otherwise worth opening, repair it up to the health above instead of waiting for it to fall below the normal repair threshold. Behind the shield is the cheap moment to do it: nothing is shooting, so every repair sticks. Spends uridium from the Station repair budget, so that block has to be on as well.",
  "baseDestroyer.waitForShieldMin":
    "Stay on this map while the enemy station opens within this many minutes, instead of cycling away and coming back to find it shut again. Above this the shield is another map's problem and normal idle behaviour resumes. 0 disables it. Needs a deflector timer from the server; without one it does not wait.",
  "baseDestroyer.defendWhenNothingToDestroy":
    "When no enemy station is worth attacking and there is nowhere left to cycle to, borrow Base Defend and guard one of the clan's stations instead of sitting still. The ship comes back as soon as a recently seen enemy station is open again.",
  "baseDestroyer.buildFreeAsteroids":
    'A free asteroid met while touring is built on (with the build block\'s cap and limits), and when no enemy station is known to be open the tour heads for the nearest free asteroid not already known to be under construction, to claim it before an enemy does. Needs "Build a free asteroid" in the build block on.',

  // Base Builder
  "baseBuilder.buildMin":
    "How long the station takes to build. Clamped at send time to the minimum, maximum and step the server states on the build window, so the real bounds come from the server rather than from this field.",
  "baseBuilder.minCentreLevel":
    "Lowest upgrade level accepted for the two centre modules, the hull and the deflector.",
  "baseBuilder.minSupportLevel":
    "Lowest upgrade level accepted for the repair module and the three boosters.",
  "baseBuilder.minLaserLevel":
    "Lowest upgrade level accepted for lasers. Lower than the rest on purpose: four are wanted per station, and a level-13 laser on the ring is worth more than an empty slot.",
  "baseBuilder.allowDegradedModules":
    "Once the modules that meet the levels above run out, fill the remaining slots with under-level lasers and rockets. Off contributes only good modules and leaves the rest of the station to other clan members.",
  "baseBuilder.startBuild":
    "Press Build once the server enables it. Off makes the bot a contributor only: it fills slots and leaves the decision to start construction to a person.",
  "baseBuilder.repairDestroyedModules":
    "A module at zero hitpoints is refused and skipped, and an account whose repair modules and boosters are all broken builds a station of nothing but lasers. This repairs them for CREDITS over the game socket, no backpage. The price is read from the item, not assumed.",
  "baseBuilder.travelToRepair":
    "Repairing needs the hangar open and there is no hangar on a Blacklight map, so waiting to be docked never happens there. This flies to whichever of your clan station, home base or outpost is fewest hops away, repairs, and returns to the map it was building on. Only starts once the asteroid has nothing left to place and cannot be built.",
  "baseBuilder.surveyHangarOnStart":
    "A fallback that almost never fires: the login inventory already lists every station module you own with its current hitpoints, undocked. Kept for the session where that does not arrive: it then visits the nearest clan station, home base or outpost first, repairs everything broken, and only afterwards goes to build.",
  "baseBuilder.minModulesPerRepairTrip":
    "How many broken modules it takes before leaving an asteroid that still has slots worth filling with under-level modules. Ignored when there is nothing left to place at all: one broken module is then reason enough, because the trip costs only travel. Set to 1 to set off for every single one.",
  "baseBuilder.maxCreditsPerRepair":
    "Skip any module whose repair costs more than this. 0 means no ceiling.",
  "baseBuilder.buildWhenAvailable":
    "Press Build the moment the server enables it, without finishing the plan first. The build can usually be started while the last module is still installing, and an asteroid built now is one the bot can leave for the next one. Off places everything the inventory can first: a better station, more slowly.",
  "baseBuilder.huntNextAsteroid":
    "After a build starts, set the working map to the next free asteroid on the starmap and do it again. Needs the starmap's station list; without it the bot stays where it is and says so.",
  "baseBuilder.approachDistance":
    "Distance at which the bot stops closing in on the asteroid and starts working on it.",
  "baseBuilder.ignoredMaps":
    "Maps the builder never chooses to go to: not to build on, not to wait on, not to repair at and not to open a station on. Crossing one on the way somewhere else is allowed. A working map set by hand wins: the map in the settings, or one a person or another module set, is still worked and is not left for being on this list.",
  "baseBuilder.stationOpening":
    'The same block as Base Defend\'s. In the builder each opening is one trip: when a station of ours is due, the builder finishes the module placement in hand, flies there, opens it with every safeguard below and goes back to the map it was on. "Open and move on" and "Repair up to that health first" are Base Defend\'s and do nothing here.',

  // Base Defend
  "baseDefend.patrol.roamRing":
    "Walk the ring of module positions around the hull instead of sitting still.",
  "baseDefend.patrol.parkOnModule":
    "Sit on top of a module, which makes the hero harder to pick off in the open.",
  "baseDefend.patrol.driftInsideRing":
    "Move between random points inside the module ring: harder to predict than standing still.",
  "baseDefend.patrol.protectModulesFirst":
    "Target whoever is actually damaging the base ahead of whoever is nearest. Hull and critical modules outrank turrets.",

  // PvP
  "pvp.targeting.whitelistTag": "Never attack players with this tag.",
  "pvp.targeting.blacklistTag": "Only focus players with this tag.",
  "pvp.targeting.shootOthers": "Focus other enemies if no blacklisted players appear.",
  "pvp.targeting.clanBlacklist":
    'Comma-separated clan tags or clan IDs to blacklist (e.g. "[TAG],1234567890" or "TAG,1234567890").',
  "pvp.targeting.solaceFirst": "Prefer targeting Solace ships (or Solace Plus) first.",
  "pvp.targeting.spearheadFirst": "Prefer targeting Spearhead ships (or Spearhead Plus) first.",
  "pvp.targeting.citadelFirst":
    "Prefer targeting Citadel ships (or Citadel Plus) first, optionally filtered by player tag.",
  "pvp.targeting.ignoreDisruptor": "Never target enemy Disruptor ships.",
  "pvp.targeting.disruptorHigh": "Prioritize Disruptor ships as high-priority targets.",
  "pvp.targeting.disruptorLow": "De-prioritize Disruptor ships as low-priority targets.",
  "pvp.targeting.trainLeaderTag":
    "Highest priority tag: attack train leaders first (overrides all other priorities).",
  "pvp.targeting.citadelPriorityTag":
    "Only prioritize Citadel ships with this tag (leave empty to target all Citadels).",
  "pvp.targeting.invertPriority":
    "Invert targeting priority: matched ships/tags become the LEAST priority targets instead of highest.",
  "pvp.targeting.petPassiveOnDisruptor":
    "Disable the pet while a disruptor is targeting the hero, so it is not dragged into the redirect.",
  "pvp.targeting.onlyRespond": "Only attack enemies if they attacked you first.",
  "pvp.targeting.respondToSameCompany":
    "Attack players from the same company (MMO/EIC/VRU) if they are not in your group/clan or if they are attacking you.",
  "pvp.targeting.ignorePveMode":
    "Only attack players with PvP mode enabled (ignores PvE mode players).",
  "pvp.targeting.chaseEnemy":
    'Chases enemies even outside the preferred zone, as far as the NPC "distance ignore". Off: the PvP module and helper fight only inside the painted zone, and let a target go that leaves it.',
  "pvp.avoidPortals":
    "Players sitting on a portal jump the moment they are shot at, so engaging them is usually wasted ammo. Players already attacking you are still engaged.",
  "pvp.portalAvoidRadius": "How close to a portal a player has to be before they are ignored.",
  "pvp.defaultAmmo": "Ammo used against players when RSB is not firing.",

  // PvP Helper (its radii, and the shared PvP settings it uses)
  "behaviours.pvpHelper.radius": "Radius to keep to the Base, Module or Enemy while attacking.",
  "behaviours.pvpHelper.attackRadius": "Radius to attack Enemy.",
  "pvp.radius": "Radius to keep to the Base, Module or Enemy while attacking.",
  "pvp.attackRadius": "Radius to attack Enemy.",
  "pvp.baseRadius": "Forcefully flies Hero back to base if it is too far from base.",
  "pvp.cycleMapsAutomatically": "Cycle through the maps automatically.",
  "pvp.waitOnAsteroid": "Waits on Asteroid to defend or attack base.",
  "pvp.ignoredMapsForCycling":
    "Maps to ignore when cycling automatically (useful for bugged bases).",
  "pvp.useRsb": "Use RSB-75 ammo.",
  "pvp.ignoreCloakedEnemies":
    "Ignore cloaked enemies to avoid getting dragged away by Decoy/PvE mode ships.",
  "pvp.smartShieldRepair": "Heals both configs' shields when out of combat.",
  "pvp.runBelowShieldPercent":
    "Use the run config when the hero's shield is below x%. On a config with no shield (no shield generators, maximum shield 0) the same % is read against hull HP, so a suicide config runs to the shield config when the hull gets low, and stays there until the hull is back above it or the fight ends. Only with Smart formation off: with it on, the formation ladder and Smart config change decide the mode and this rule is ignored.",
  "pvp.smartFormation":
    'Automatically switch formations based on shield percentage (Ring → Heart → Star → Drill). A configuration with no shield generators fights in Drill. While on, "Run config below shield" is ignored.',
  "pvp.ringToHeartPercent": "Switch from Ring to Heart when shield drops below this %.",
  "pvp.heartToStarPercent": "Switch from Heart to Star when shield drops below this %.",
  "pvp.starToDrillPercent": "Switch from Star to Drill when shield drops below this %.",
  "pvp.smartConfigChange":
    'Switch to the other config in Ring when shield drops under "Change config below" (its shield pool has been refilling meanwhile) and start the formation ladder again there. Only after the shield was seen above the threshold on the current config (or 30 s later), so two drained configs do not flip back and forth; from a config with no shield, hull HP under "Change config below HP" decides instead.',
  "pvp.configChangePercent":
    'Shield % under which Smart config change switches to the other config (with Smart config change off, "Run config below shield" applies instead).',
  "pvp.configChangeHpPercent":
    'On a configuration with no shield (maximum shield 0), Smart config change switches to the other config in Ring when hull HP drops below this %. 0 = use "Change config below" for the hull too. To never leave a no-shield config, turn Smart config change off.',
  "behaviours.pvpHelper.attackWithBotPaused":
    "Fight only while the bot is paused, as an assistant for manual play, instead of alongside the running module. Exactly one of the two applies.",
  "behaviours.pvpDefense.style":
    "Flee: get away the best way from the first moment. Fight: fight back and never flee on its own. Mixed: fight, and flee when the fight is being lost",
  "behaviours.pvpDefense.respondTo":
    "PvP Defense never shoots players of an unticked group and flees when they hit you. Same company and friendlies, when ticked, are shot only while they keep hitting you: destroying one that stopped fighting costs honor",
  "behaviours.pvpDefense.postFightHoldS":
    "Seconds with no hostile player near before handing back to the farming module (0 = hand back at once). While holding: no config switch, no flying back toward NPCs, a hostile that hits or targets us resumes the same fight",
  "behaviours.pvpDefense.decisionMode":
    "Rules: the settings on this page. Neural: a trained network picks stance (fight, kite, flee through a portal, run away), target, item, config, formation, ammo and fire every 0.5 s; moving, firing and jumping stay the same. Neural model by PikaBot, used with permission.",
  "behaviours.pvpDefense.formationMode":
    "Optimize: every formation you own is raced (time to kill against time to die) and the best taken; with Neural deciding, its pick is what the race starts from. Neural: the network's formation as it is. A flee still flies Wheel",
  "behaviours.pvpDefense.useMines": "Off: PvP Defense never lays a mine",
  "behaviours.pvpDefense.fleeMine":
    "The mine laid while fleeing. Slow: SLM-01 (DDM-01 when there is no SLM). Damage: DDM-01 first. None: no mine while fleeing",
  "behaviours.pvpDefense.techs":
    "Energy Leech, Shield Backup (shield at or below 15% while hit), Battle Repair Bot (HP at or below 50% while hit), Precision Targeter (attacking), Chain Impulse and Explosive Charging Blob (attacking within 600), Speed Burst and Burning Trail (a chaser within 700), Anti-mine Transmitter (an enemy damage mine within 400, not under ISH). Unticked ones are never used",
  "behaviours.pvpDefense.fleeAtAttackers":
    "Flee as soon as this many players that hit us (or have us targeted) are within 1500. 0 = never by count. Clearly winning the damage race, it fights on",
  "behaviours.pvpDefense.escapeMethod":
    "Away: run straight away for up to 15 s. Portal: through the gate toward home, else the one leading away from the chaser; on your own X-1 / X-8 to the base",
  "behaviours.pvpDefense.finishOff":
    "Never start or keep a flee while one attacker near is nearly dead and we are clearly healthier: fight on",
  "behaviours.pvpDefense.targetChoice":
    "First attacker: the latest player to hit us. Lowest HP: the weakest attacker. Nearest: the nearest attacker. Scored: by time to kill, threat and distance, switching only for a clearly better one",
  "behaviours.pvpDefense.configGuard":
    "Strict: an in-fight switch into a config with (almost) no shield is always refused. Allow damage: allowed when that config hits at least 15% harder per laser volley, HP is at least 50%, one attacker is within 600, our shield is spent to 15% and the damage race is won by 10%",
  "behaviours.pvpDefense.laserAmmo":
    "Only ticked laser ammo is loaded; with none ticked the loaded ammo stays. RSB first, CBO-100 or SAB-50 with Use SAB, then IDB-125 while 1000 are left, RB-214 while more than 1000 are, else UCB-100",
  "behaviours.pvpDefense.rockets":
    "Damage rockets and DCR-250 it loads (in turn every 5 s), and the specials it fires when ready: PLD-8, R-IC3 (a runner or a nearly dead target), K-300M, SP-100X, SR-5",
  "behaviours.pvpDefense.launcherAmmo":
    "Best owned first: HSTRM-01, SAR-02, CBR, ECO-10, SAR-01. None ticked: the loaded ammo stays",
  "behaviours.pvpDefense.cannonAmmo":
    "One attacker: corrosive first; two or more within 1000: thermal and electro first; aurum (AUS) only when no other ticked slug is in stock; highest tier owned first. None ticked: the loaded slug stays",
  "behaviours.pvpDefense.useSab":
    "SAB-50 (CBO-100 first) while our shield is below half and the target still has a tenth of its shield. RSB goes first",
  "behaviours.pvpDefense.useFortify":
    "Off: never use Fortify. On: only with no enemy player within 700, no enemy mine within 400, and not while fleeing, kiting or about to flee by attacker count",
  "behaviours.pvpDefense.runThroughPortal":
    "Once the jump is charging, fly on past the portal away from the chaser so the jump finishes out of their range. Turn it off if jumps get cancelled",
  "behaviours.pvpDefense.holdFireOnRedirect":
    "A target running Redirect turns our fire on its mates or on us: switch to another attacker, or hold fire until it ends",

  // PvP Module
  "pvp.roamWhenEmpty": "Keep moving while hunting instead of idling on the spot.",

  // Trainwreck
  "trainwreck.playerTagEnabled": "Follow a player with the tag below, if one is around.",
  "trainwreck.playerTag": "Tag of the player to follow.",
  "trainwreck.groupMasterEnabled": "Follow the group master, if there is one.",
  "trainwreck.idMasterEnabled": "Follow the given ID or comma-separated IDs, if one is around.",
  "trainwreck.idMasterIds": 'Comma-separated player IDs to follow (e.g. "12345,67890").',
  "trainwreck.prioritizeGroupMaster": "Prioritize following the group master over the player tag.",
  "trainwreck.strictMode": "Always stay within 50 units of the master's position.",
  "trainwreck.strictModeDestination":
    "With Strict-mode follow on, follow the master's destination instead of its current position.",
  "trainwreck.chaseEnemy":
    "If an enemy is running and there is no closer target, chase it. Only with Strict-mode follow off.",
  "trainwreck.autoAttackEnemies":
    "Auto-attack enemies within the Auto-attack radius (from the master with Strict-mode follow on).",
  "trainwreck.attackPlayer": "Attack the players the master attacks.",
  "trainwreck.attackNpc": "Attack the NPCs the master attacks.",
  "trainwreck.defendMaster": "Defend the master from players while it attacks nothing.",
  "trainwreck.prioritizeDefendMaster":
    "Prioritize defending the master while it is attacked by any player or NPC, instead of attacking the target.",
  "trainwreck.defendYourself": "Defend yourself from players' attacks while idly following.",
  "trainwreck.alienDefendYourself": "Defend yourself from aliens while idly following.",
  "trainwreck.prioritizeDefendYourself":
    "Prioritize defending yourself over any master actions. Defend yourself needs to be on.",
  "trainwreck.useRsb": "Use RSB against NPCs.",
  "trainwreck.defaultAmmo": "Default ammo to use against enemy players.",
  "trainwreck.defaultNpcAmmo": "Default ammo to use against NPCs.",
  "trainwreck.enableSafety": "Enable general safety.",
  "trainwreck.collect": "Enable box collection.",
  "trainwreck.collectWhileAttacking": "Collect boxes while attacking enemies.",
  "trainwreck.collectRadius": "Collects a box if within the given radius (min 250, max 10000).",
  "trainwreck.bossBoxCollectMode":
    "Switch into the Collect configuration and formation before picking up a Behemoth, Invoke or Strokelight box, and wait for it to apply. Other boxes are collected as they are.",
  "trainwreck.attackRadius": "Radius to consider attacking enemies.",
  "trainwreck.autoAttackRadius": "Radius to consider attacking enemies for Auto-attack.",
  "trainwreck.attackCbs": "Attack enemy Clan Battle Stations.",
  "trainwreck.continueWithoutMaster": "Continue attacking without a ship to follow.",
  "trainwreck.copyMasterFormation": "Copy the formation your master is using.",
  "trainwreck.roamFormationDelayMs":
    "Hold the attack formation this long after the last target dies before dropping to the Roam formation. 0 switches immediately.",
  "trainwreck.fightOnAfterLeaderDiesS":
    "Keep fighting where you are for this long after the leader is destroyed instead of following it to its respawn. 0 follows immediately. Only a destroyed leader is held for.",
  "trainwreck.groupLeaderMapSync": "Built-in group leader map sync, to change maps correctly.",
  "trainwreck.mapSyncCheckIntervalS":
    "How often to check for group leader map changes (in seconds).",
  "trainwreck.followViaPortalJump":
    "Try to follow a non-group master via portal jump (useful when without group, following by tag/ID and the master disappears near a portal).",
  "trainwreck.stationBuild.enabled":
    "Take a bounded side trip to build a station on a free asteroid, then go back to what you were doing. Base Defend uses it on arriving at a map with nothing built; Base Destroyer uses it on the rock left behind by a station it has just destroyed; Trainwreck uses it when its leader is at a free asteroid. Off by default: it spends the account's own module stock, which is shared with every other station the clan is putting up.",
  "trainwreck.stationBuild.maxMin":
    "Hand the ship back after this long whatever the build is doing. The cap is what makes this safe to leave on: a build can stall for reasons nothing here can fix (no modules in stock, a clan right this account lacks, somebody else finishing first) and none of them should cost the rest of the session.",
  "trainwreck.stationBuild.maxAttackers":
    "Give the build up when more than this many enemies are ATTACKING: the hero, or a clan-mate or group member standing within the radius below. Attacking, not present: an enemy watching from the next grid square is not worth throwing a half-finished station away for, and on a contested map there is nearly always one. 0 means the first shot ends it, which is right for a builder that is not fighting back.",
  "trainwreck.stationBuild.allyRadius":
    "How close a clan-mate or group member has to be to count as standing with us. A fleet working through the people beside the asteroid is the same situation one tick before it becomes ours, and leaving then is worth more than leaving after.",
  "trainwreck.stationBuild.afterDestroyingS":
    "Base Destroyer only. A hull does not become a free asteroid the instant it dies; the server has to clear the wreck and re-send the asset, and a build aimed at an asteroid that has not appeared yet is refused rather than queued. Nothing announces the changeover, so this is a wait rather than a signal.",

  // Eternal Blacklight (Hagel)
  "eternalBlacklightHagel.pet.enabled":
    "Handle HP-Link and pet repair here instead of the separate Pet Gear Manager behaviour. Turn one of the two off: running both makes them fight over the gear.",
  "eternalBlacklightHagel.pet.hpLinkMinPetHpShare":
    "Do not spend a link while the pet is already hurt: it will just die and take the link with it.",
  "eternalBlacklightHagel.pet.hpLinkMaxDistance":
    "Do not start an HP-Link while the target is further away than this, so the link is not spent flying to an NPC. 0 links at any distance. Keep it above the repair standoff (2000 units).",
  "eternalBlacklightHagel.pet.hpLinkEveryTarget":
    "Ignore the NPC table's HP-Link column and allow the link against any NPC.",
  "eternalBlacklightHagel.pet.safetyChecks":
    "The hero is already mitigating damage, so the link would be wasted. Blocks if any selected effect is up.",
  "eternalBlacklightHagel.pet.useComboRepair":
    "While the module backs off to the wide repair orbit, put the pet on Combo Repair so it heals the hero during the retreat instead of idling.",
  "eternalBlacklightHagel.pet.stayInFightDuringLink":
    "Do not break off to the repair standoff while an HP-Link is running: it is already healing, so retreating spends the heal on travel. The standoff is re-allowed shortly before the link ends so a low-HP retreat still starts with the heal up.",
  "eternalBlacklightHagel.waves.finishWounded":
    "Ignore the repair standoff while the target is nearly dead, so the kill actually lands. Without this the ship orbits a 5% HP npc at 2000 units for as long as the repair band lasts, taking fire the whole time.",
  "eternalBlacklightHagel.waves.finishMinHeroHpShare":
    "Below this the standoff wins again: staying alive outranks the kill.",
  "eternalBlacklightHagel.waves.finishRadius":
    "Orbit radius used while finishing a wounded target. Deliberately small: it collapses the orbit onto the npc so every shot lands and the kill is over in seconds, instead of flying a wide circle at the edge of weapon range while it runs away.",
  "eternalBlacklightHagel.waves.useUberKristallonRepair":
    "Use a separate, safer repair band while the current target is an UberKristallon (or an npc flagged Careful). Any other target goes back to the normal range.",
  "eternalBlacklightHagel.waves.carefulWithUberKristallon":
    "Never chase an UberKristallon. While it is moving the ship shadows it from the safe radius below; once it stops in a corner the normal npc-table radius takes over and the ship opens fire.",
  "eternalBlacklightHagel.waves.uberKristallonSafeRadius":
    "Shadowing distance while a careful target is still moving. Keep it above its peak attack range (about 1200 units), not just its average.",
  "eternalBlacklightHagel.general.modePrepHpShare":
    "Start switching to the collect configuration/formation once a Strokelight (or an npc flagged Formation changer) drops to this HP. The server allows a config change only every 5s and a formation change every ~2s, so asking at the 15% reward window itself is often too late.",
  "eternalBlacklightHagel.general.modeReadyStandoff":
    "If the collect configuration and formation still are not active when the npc reaches 15% HP, back off instead of killing it in the wrong loadout and losing the reward.",
  "eternalBlacklightHagel.general.modeReadyTimeoutS":
    "How long the standoff may hold a formation-changer's kill while the collect configuration and formation are unconfirmed. Past it the NPC is finished in whatever loadout is live. 0 waits for ever. Usual cause of a long wait is a formation the account cannot equip: check it is owned and on the slotbar.",
  "eternalBlacklightHagel.general.autoCloaking":
    "Use a CL04K from the hold while travelling to the gate and waiting outside it, the two places an EBG runner is parked long enough to be worth ganking. Uses what the account already owns; buying one is the separate option below.",
  "eternalBlacklightHagel.general.buyCloak":
    "Spend uridium on a single-use CL04K-XS when the hold is empty, at most one per uncloaked stretch. Off by default: cloaking out of the hold is free, buying is not.",
  "eternalBlacklightHagel.general.onlyKillTableNpcs":
    "Off, only npcs named Abide/Steadfast are skipped and everything else is shot regardless of the table. On, an unticked row (or an npc missing from the table entirely) is ignored completely.",
  "eternalBlacklightHagel.general.logSmartItems":
    "Print why Energy Leech / ISH / EMP / Orcus / HP-Link did or did not fire, naming the gate that blocked it. Logs on every change of reason and at most once a second otherwise. Enable for a test run, then disable.",

  // General
  "safety.repairHpBelowPercent":
    "Go repair when HP drops below the first value, and stay until it is back up to the second",
  "safety.refillShieldToPercent":
    "A repair stop also waits until the shield is back to at least this much. 0 = only HP decides when the stop ends.",
  "safety.repairBothConfigs":
    'Shield is per config, and a repair stop only fills the one you are flying, so you return with half your shield pool and a mid-fight config swap lands you on the empty half. With this on, the hold briefly switches to the other config, fills it to the same shield level, and switches back before releasing. Off by default because it makes the stop longer. Ignored when "Also refill shield to" is 0, and every step is time-bounded.',
  "safety.instantRepair":
    "Use instant repairs to fully heal the ship after revive if there's at least these amount of instant repairs left",
  "safety.reviveAtBase":
    "When the ship is destroyed this many times in a row shortly after reviving at the portal or death location, revive at base once to escape whoever is camping the revive point, then go back to the configured location",
  "travel.respectMapLevels":
    "Never travel to or through a map the hero's level does not allow: an enemy company's Battle map below level 24, an enemy X-1 below 16, and so on. The levels come from community data and from the server when it refuses a jump. Turn it off if a map the hero can enter is being avoided.",
  "travel.avoidMines":
    "Route around dropped mines. On by default. Turn it off if the bot gets stuck: mines are dropped by players, in numbers, and a ring of them can wall the hero in with no route out. Off stops mines affecting movement everywhere: routing, obstacle detection and combat positioning.",
  "travel.useJumpCpu":
    "Cross maps in one jump with the AJP-01 instead of flying the portal chain, and keep the hero on the working map. Off by default: every jump costs currency at the price the server quotes. Maps that forbid the CPU (5-1 to 5-4, the Blacklight maps, and inside gates) are reached by jumping to the nearest permitted map and portalling the last leg.",
  "travel.jumpCpuMinPortals":
    "Only pay for a jump when the destination is at least this many portals away. A jump costs currency and about ten seconds of standing still that anything can interrupt, so short hops are cheaper to fly. Three suits a fleet working the Blacklight maps and the x-8 outposts, which are mostly one or two portals apart; lower it if you cross companies often. Measured to the destination, and a map with no route at all is never treated as close.",
  "serverRestart.hour":
    "The hour of the game server's daily restart, in server time. Urgent quests are not taken near it.",
  "serverRestart.minute": "The minute of the daily restart, to go with the hour above.",

  // Miscellaneous
  "misc.saveDeathReplay":
    "Each time the ship dies, save the last ten minutes of game traffic and the account's log (the newest 20 are kept). Watch or download them from the deaths on the Stats page.",
  "misc.deathLog":
    "Each time the ship dies, add an entry to logs/<account>.deaths.log: the time, map and position, the module, profile, config and formation, who or what killed it, its HP and shield over the last 10 seconds, the enemies around it and the deaths this session.",
  "misc.gameLogInAccountLog":
    "Write the messages of the game's own log window (the GAME lines) into the account's log. Off keeps them out of it.",
  "misc.gameLogFile":
    "Also write the game's log window messages to logs/<account>.game.log. With the setting above off, this file is the only place they are kept.",
  "misc.reconnectAfterSilenceS":
    "On a map the server sends something every second. If nothing at all arrives for this many seconds the link is dead and the bot reconnects, instead of playing blind while the ship sits still in game. 0 = only the 60 s backstop.",

  // Collect
  "collect.searchRadius":
    "How far from the ship (in game units) the bot looks for boxes to collect",
  "collect.prioritizeBoxes":
    "Kill & Collect: after a kill, collect every box within the box search radius before engaging the next NPC (an NPC already shooting you is still fought)",
  "collect.rememberOutOfView":
    "Keep the position of a box ticked for collection after it leaves view, so the bot can come back for it. Forgotten once collected, taken by someone else, or on map change",
  "collect.order":
    "Which box of the first priority to fly to next. Nearest first: the nearest, staying with the one it is after unless another is much nearer. Smart: the one most worth it, counting a box out of view for less the longer it has been, one a player gets to first for little, and boxes close together for more; best where players compete for boxes (Palladium). Planned route: along one route through them all (not with Prioritize boxes over NPCs), for boxes nobody else takes",

  // NPC Killer
  "npcKiller.rsb.minCount":
    "Switch to RSB only while you hold at least this many (and never with none left)",
  "npcKiller.sab.enabled":
    "Swap to SAB-50 to drain the target's shield into your own while yours is low. Off by default: SAB is ammo.",
  "npcKiller.sab.heroShieldAtMostPercent": "Only swap while your own shield is at or under this.",
  "npcKiller.sab.npcShieldPoints":
    'Only swap while the target still holds more shield than this, as an absolute amount: the honest form of "is there enough there to drain", since 25% of a small NPC is nothing and 5% of an Uber is a full tank. 0 disables it and leaves the percentage below in charge.',
  "npcKiller.sab.npcShieldPercent":
    "Only swap while the target still holds more than this fraction of its shield. Set it to 0 once you have a real number for the points above.",
  "npcKiller.sab.condition":
    "An optional extra gate, using the same condition editor the rule tables use.",
  "condition.subject": 'What to look at. "Always" means no gating.',
  "condition.comparator":
    'How the value is compared. "Is true"/"is false" ignore the number and suit the yes/no subjects.',
  "condition.value":
    'Threshold for the comparison. Percentages are 0-100. Ignored by "is true"/"is false".',
  "condition.effect": 'The effect to look for, when the condition uses a "has effect" subject.',
  "condition.join": "Whether a second condition applies, and how it joins the first",
  "condition.secondJoin":
    'Whether a third condition applies, and how it joins the first two. Read left to right: (first AND/OR second) AND/OR third. There is no precedence, so an "and" does not bind tighter than an "or". Leaving this on "only the first" stops the chain and the third condition is ignored.',
  "npcKiller.aggressiveFollowTightenPercent":
    "How much closer the ship circles an NPC flagged Aggro in the NPC table once it drops under 25% HP. 0 = no tightening",
  "npcKiller.dragSpot":
    "Where an NPC ticked Drag to spot in the NPC table is led before it is fought: your company's base, the nearest usable portal, or Safety, the nearer of the two. With neither on the map it is fought where it is",
  "npcKiller.dragArriveDistance":
    "How close to the drag spot the ship has to get before it turns and fights the dragged NPC there",

  // Anti Push
  "behaviours.antiPush.enabled":
    "Watch for the ways another player farms a botted account, repeated kills and draw fire, and disengage, flee, or stop the bot before it becomes a kill loop.",
  "behaviours.antiPush.trackKillers":
    "Count who kills the hero, using the name reported on the kill screen.",
  "behaviours.antiPush.maxDeaths":
    "Deaths caused by a single account within the tracking window before the death action runs.",
  "behaviours.antiPush.windowMin":
    "Deaths older than this are forgotten, so a bad session yesterday does not stop the bot today.",
  "behaviours.antiPush.deathAction":
    "What to do once one player has killed the hero too many times.",
  "behaviours.antiPush.deathLogoutMin":
    "How long to stay disconnected when the repeat-death action is a logout. The bot reconnects and resumes on its own when the time is up. 0 stays down until you resume manually.",
  "behaviours.antiPush.drawFire":
    "Detect a citadel using Draw Fire to seize the hero's targeting and force it into a fight it did not pick.",
  "behaviours.antiPush.drawFireAction": "What to do when an enemy lures the hero with Draw Fire.",
  "behaviours.antiPush.drawFireLogoutMin":
    "How long to stay disconnected when the draw-fire action is a logout. Shorter than the death default by design, since a lure is usually one citadel passing through. 0 stays down until you resume manually.",
  "behaviours.antiPush.ignoreLurerS":
    "After reacting to one lurer, ignore that account for this long. Also used as the blacklist duration, so combat modules stop re-picking them as a target.",
  "behaviours.antiPush.fleeTimeoutS":
    "Give up on reaching the safe point after this long and run the chosen action anyway, so a blocked path does not leave the bot flying forever.",

  // Shared Danger
  "behaviours.sharedDanger.enabled":
    "Every account tells the fleet which players fired at it or killed it. With this on, the accounts on the same game server act on it. Other game servers are never affected.",
  "behaviours.sharedDanger.rememberMin":
    "A player who fired at or killed one of our accounts is fled on sight for this long, as if it had attacked this one. Needs Run from enemies in Safety.",
  "behaviours.sharedDanger.keepOff":
    "Don't travel to a map where one player keeps killing our accounts; work on the company's home map meanwhile.",
  "behaviours.sharedDanger.keepOffKills":
    "Kills of our accounts on that map by the same player that make it deadly.",
  "behaviours.sharedDanger.keepOffMin":
    "Only kills within this window count; the map opens again once they're older.",
  "behaviours.sharedDanger.antiPush":
    "Anti Push's death count by one player includes the other accounts' deaths by that player on this game server.",

  // Fleet Help
  "behaviours.fleetHelp.enabled":
    "An NPC firing at one of our accounts on the same game server is fought as if it fired at this one, Passive NPCs too. NPCs our accounts hold aren't left as another player's. Only NPCs the NPC table has on Kill.",
  "behaviours.fleetHelp.radius": "Only for an account at most this far from this one.",

  // Auto Lab Upgrade
  "behaviours.autoLab.enabled":
    "Feed prime ore from cargo into the ship's four upgrade slots. Off by default; the per-slot settings are kept when this is off.",
  "behaviours.autoLab.lasers":
    "Prime ore fed into the laser slot. Prometid +15%, Promerium +30%, Osmium +50%, Seprom +60%.",
  "behaviours.autoLab.lasersTarget":
    "When the laser slot falls below this upgrade value it is topped up. The slot holds at most 1,000,000; one unit of ore is worth 10.",
  "behaviours.autoLab.rockets":
    "Prime ore fed into the rocket slot. Same scale as lasers: Prometid +15%, Promerium +30%, Osmium +50%, Seprom +60%.",
  "behaviours.autoLab.rocketsTarget":
    "When the rocket slot falls below this upgrade value it is topped up. The slot holds at most 1,000,000.",
  "behaviours.autoLab.speed":
    "Prime ore fed into the speed generator slot. Only Duranium (+10%) and Promerium (+20%) do anything here, so nothing else is offered.",
  "behaviours.autoLab.speedTarget":
    "When the speed slot falls below this upgrade value it is topped up. The slot holds at most 1,000,000.",
  "behaviours.autoLab.shield":
    "Prime ore fed into the shield generator slot. Duranium +10%, Promerium +20%, Seprom +40%, Osmium +50%.",
  "behaviours.autoLab.shieldTarget":
    "When the shield slot falls below this upgrade value it is topped up. The slot holds at most 1,000,000.",
  "behaviours.autoLab.applyMax":
    "Ore per top-up, as the game offers it: 1000, or Max (enough to fill the slot to 1,000,000). Never more than the slot has room for or the hold can spare; with less ore than that, what there is goes in.",
  "behaviours.autoLab.intervalMin":
    "How often the slot amounts are checked. The lab is asked only if the server has not reported them since the last check; every slot below its level then gets one top-up, 5 seconds apart.",
  "behaviours.autoLab.keepInCargo":
    "Never spend an ore below this many units, so upgrading with Seprom does not mean spending every last one of them.",

  // Ship Switcher (Auto Rotation's ship switching, kept per account)
  "shipSwitcher.primeTime":
    "Hangar to fly in Prime Time, and the config profile to load once it is active. Stored per account, not in the config profile: hangar ids mean a different ship on every account.",
  "shipSwitcher.farming":
    "Hangar to fly while farming, and the config profile to load once it is active. Stored per account, not in the config profile: hangar ids mean a different ship on every account.",
  "shipSwitcher.leaveGateEarly":
    "Inside a galaxy gate the switch is held. On: the run is asked to leave at its next exit portal. Off: the run finishes first.",
  "shipSwitcher.resumeAfterSwitch":
    "Start the bot once the switch lands, if it was paused. Off leaves a deliberately paused account paused.",
  "shipSwitcher.alignProfileOnStartup":
    "On startup, load the config profile that matches the ship actually being flown. The hangar survives a restart because it lives on the server, but the config profile does not, so switching to Prime Time in the evening and restarting the next morning leaves you flying the Prime Time ship with the farming settings. Only the profile moves, never the hangar, so this costs nothing: no travel, no dock, no uridium.",

  // Bonus Calendar
  "behaviours.bonusCalendar.enabled":
    "Claim the daily login calendar reward automatically when the server says one is available",
  "behaviours.bonusCalendar.startupDelayS":
    "How long to wait after login before the first claim attempt",

  // Trinity Trials Level Upgrade
  "behaviours.trinity.upgrade":
    "Automatically click Upgrade when not at max level (server rejects it if you don't have enough resources yet)",
  "behaviours.trinity.checkIntervalMin":
    "How often to poll drop-level progress and attempt the upgrade / gated skip",
  "behaviours.trinity.skip": "Allow spending resource to skip an active timed build",
  "behaviours.trinity.skipAboveMin":
    "Only skip a build with more than this many minutes left; set to 0 to spam skip as fast as possible instead (rush mode)",
  "behaviours.trinity.redeemPass":
    "Auto-collect claimable Trinity Pass rewards (free pass, plus VIP pass if the account owns VIP)",

  "behaviours.avoidNpcs.enabled":
    "Every route goes around the chosen NPCs, the distance off where each is and where it is heading. They are never attacked, and NPCs and boxes within the distance of them are left. One that comes within the distance anyway is flown away from until it is out of reach. Not in galaxy gates.",

  // Auto CPU Selector
  "autoCpu.repairBot":
    "Keep the NC-RRB CPU selected so an equipped repair bot runs itself whenever the ship is missing HP.",
  "autoCpu.rocket":
    "Keep the ARoL-X CPU selected so the chosen rocket fires automatically alongside laser attacks.",
  "autoCpu.rocketLauncher":
    "Keep the RL-LB1 CPU selected so the rocket launcher reloads and fires on its own during laser attacks.",
  "autoCpu.particleCannon":
    "Keep the RG-SL CPU selected so the chosen particle ammunition fires automatically during cannon attacks.",
  "autoCpu.singularityDrive":
    "Keep the AGS CPU selected so the default singularity ammunition fires automatically on laser attacks.",
  "autoCpu.manualFallback":
    "For a weapon whose CPU this ship does not own or has switched off, press the button the CPU would have pressed: fire the selected rocket, rocket-launcher round, slug or spool once per reload while attacking. Uses the same ammunition the CPU would have used. The repair bot is handled separately and is unaffected by this setting.",

  // Auto Auction
  "behaviours.auction.bidMax": "How much to bid on a lot inside its window",
  "behaviours.auction.raiseStep":
    "Smallest raise mode: credits added over the current highest bid (at least 10,000)",
  "behaviours.auction.slot.enabled": "Bid on the ticked lots of this slot inside the bid window",
  "behaviours.auction.slot.beforeMin":
    "The bid window opens this long (plus the seconds) before the slot ends",
  "behaviours.auction.slot.beforeS": "Added to the minutes",
  "behaviours.auction.slot.items":
    "Every lot the server lists in this slot shows here; tick Bid and set the max bid in credits. A row is saved once edited and kept when the lot is not listed.",

  // Clan Credit Sender
  "tasks.clanCredits.enabled":
    'Pay every ticked clan member their max payout, the ceiling the server sets per member, shown in the table, out of the clan treasury once a day, at the send time. Needs the "payout" clan right on this account: the status line under the table says whether it has it. Enable it on ONE account per clan: the treasury is shared, so a second account pays everyone twice.',
  "tasks.clanCredits.sendTime":
    "Local time of day (the clock of the machine Orbiter runs on) at which the daily round starts. Each member is paid once per calendar day, at or after this time: a bot that was offline at that moment pays when it comes back the same day.",
  "tasks.clanCredits.reason": "Free text written to the clan's tax log next to each payment.",
  "tasks.clanCredits.members":
    'The clan roster. Tick "Send credits" on the members to pay. Filled in from the clan record: press Refresh roster under the table if it is empty.',

  // Custom Events
  "behaviours.customEvents.runWhilePaused":
    "Apply these rules while the bot is paused, for manual play",
  "behaviours.customEvents.rules":
    'One block per rule. "Pick actions" picks one or more actions (abilities, items, pet gear, formations, ship configs, bot profiles, shop buys) and everything picked goes into a single rule. Rules are evaluated top to bottom and at most one action fires per tick.',
  "behaviours.customEvents.rules.expression":
    "The rule's condition written as text, for example all(if(hp-type(hp-percent, health(hero())) < percent(50)), has-effect(ish, target())). Empty means the condition built in the dialog applies; a text means only the text applies. A text that does not parse never fires, and the line below says why.",

  // Ammo Rules
  "behaviours.ammoRules.minLaserAmmo":
    "A laser rule with fewer rounds left than this is skipped so the next rule can apply. Lasers only; rockets and launcher ammo just need to be non-zero.",
  "behaviours.ammoRules.maxTargetDistance":
    "Only override while the target is this close. 0 = any distance. Around 730 stops a long approach from loading premium ammo before the shot is real.",
  "behaviours.ammoRules.rules":
    'Situational ammo. "Pick ammo" picks lasers, rockets or launcher ammo; "While" sets when the rule applies. The first matching rule per weapon slot wins, and when none match the module\'s own choice applies.',

  // Abilities
  "behaviours.abilities.solace.healSelf":
    "Heal myself when my HP is below the threshold, in or out of combat",
  "behaviours.abilities.solace.healGroup":
    "Fire Solace when a group member on the same map is low on HP",
  "behaviours.abilities.aegis.healGroup":
    "Lock onto the group member lowest on HP within reach on the same map, repair its hull, then back to the target",
  "behaviours.abilities.citadel.prismatic":
    "Citadel Plus: while being attacked and my HP or shield is below its threshold",
  "behaviours.abilities.citadel.drawFire":
    "In a group: an enemy player within 500 not already lured, and Prismatic ready or active, or an ISH ready with more than one left",
  "behaviours.abilities.citadel.drawFireOnlyOnLeaderAttack":
    "Draw Fire waits for an enemy within 500 shooting the group leader. Never while I am the leader",
  "behaviours.abilities.citadel.protection":
    "In a group with my P.E.T. within 500: an enemy player within 500, or more than 5 within 600",
  "behaviours.abilities.spearhead.jamx":
    "Jam-X, JamX Creed and Neutralizing Marker, when an enemy Citadel Plus within 500 has Prismatic Endurance up",
  "behaviours.abilities.spearhead.targetMarker":
    "When an enemy Citadel Plus within 500 has Prismatic Endurance up",
  "behaviours.abilities.berserker.berserk":
    "While I attack and enough enemy players are on the map",

  // Auto Loadout
  "behaviours.autoLoadout.saveServerProfile":
    "Overwrite the ship's server profile with the template after each apply, so a switch that loads the server-saved profile gets the template too. Off (the default) fits the template and leaves the server profile as it is; a server-saved switch that undoes the template is noticed and the template put back at the next dock. Never saved without a backup of the profile it overwrites.",
  "behaviours.autoLoadout.takeFromOtherShips":
    "Items the template wants that another ship of the account wears are taken off it: the configs of that ship holding them are cleared before the apply (its fit backed up first). Off, those items count as missing.",
} as const satisfies Record<string, string>;

export type InfoKey = keyof typeof INFO;
