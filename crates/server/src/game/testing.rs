//! Test fixtures: a world built from the messages the server sends, and a module ticked once.

use orbiter_protocol::{
    JumpgateCreateCommand, Message, ShipCreateCommand, ShipInitializationCommand,
};

use crate::api::Profile;
use crate::game::atlas::Atlas;
use crate::game::behaviours::rotation::Setup;
use crate::game::bot::{FleetAsk, Module, Orders};
use crate::game::gates::GateMark;
use crate::game::hub::{Hub, Notes, Stamp, Who};
use crate::game::world::{Ms, World};

/// The hero's user id.
pub const ME: i32 = 1;

/// The hero on `map`: MMO, at (1000, 1000), a 100,000 hull full.
pub fn hero(map: i32) -> ShipInitializationCommand {
    ShipInitializationCommand {
        userId: ME,
        mapId: map,
        x: 1000,
        y: 1000,
        factionId: 1,
        hitPoints: 100_000,
        hitMax: 100_000,
        ..Default::default()
    }
}

/// A world with `hero` in it, as the server first says.
pub fn with_hero(hero: ShipInitializationCommand) -> World {
    let mut world = World::default();
    world.apply(&Message::ShipInitializationCommand(hero), 0);
    world
}

/// `ship` comes into sight.
pub fn spawn(world: &mut World, ship: ShipCreateCommand) {
    world.apply(&Message::ShipCreateCommand(ship), 0);
}

/// The hero (a 1,000 hull and shield) and players `(id, x, ship type, faction)` at y 1000, each
/// named `p{id}`.
pub fn world_with(ships: &[(i32, i32, &str, i32)]) -> World {
    let mut world = with_hero(ShipInitializationCommand {
        shield: 1000,
        shieldMax: 1000,
        hitPoints: 1000,
        hitMax: 1000,
        ..hero(1)
    });
    for &(id, x, ship_type, faction) in ships {
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: id,
                userName: format!("p{id}"),
                typeId: ship_type.into(),
                x,
                y: 1000,
                factionId: faction,
                ..Default::default()
            },
        );
    }
    world
}

/// An NPC named `name` at `at`.
pub fn npc(world: &mut World, id: i32, name: &str, at: (i32, i32)) {
    spawn(
        world,
        ShipCreateCommand {
            userId: id,
            userName: name.into(),
            npc: true,
            x: at.0,
            y: at.1,
            ..Default::default()
        },
    );
}

/// Jump gate `id` at `at`, its look `design` (1: a regular gate), as the server shows it.
pub fn gate(world: &mut World, id: i32, at: (i32, i32), design: i32) {
    world.apply(
        &Message::JumpgateCreateCommand(JumpgateCreateCommand {
            gateId: id,
            x: at.0,
            y: at.1,
            designId: design,
            ..Default::default()
        }),
        0,
    );
}

/// What `module` orders in one tick.
pub fn orders_of(module: &mut dyn Module, world: &World, profile: &Profile, now: Ms) -> Orders {
    let mut orders = Orders::default();
    module.tick(world, profile, now, &mut orders);
    orders
}

/// What a gate run orders in one tick on `setup`: its floor set, its map asked, then ticked.
pub fn gate_tick(
    module: &mut dyn Module,
    world: &World,
    profile: &Profile,
    setup: &Setup,
    now: Ms,
) -> Orders {
    module.gate_floor(setup);
    module.travel(world, profile, &Atlas::default(), now);
    orders_of(module, world, profile, now)
}

/// The gate marks `orders` ask the fleet for.
pub fn marks(orders: &Orders) -> Vec<&GateMark> {
    (orders.ask.iter())
        .filter_map(|a| match a {
            FleetAsk::Gate(m) => Some(m),
            _ => None,
        })
        .collect()
}

/// `world`'s hero as one of our accounts, `account`, running on game server `server` and `map`:
/// its `notes` in, its view of the hub into the world, at `now` on the fleet's clock.
pub fn exchange(
    hub: &mut Hub,
    (account, server, map): (&str, &str, u32),
    world: &mut World,
    notes: Notes,
    now: u64,
) {
    let hero = world.hero.as_ref();
    let who = Who {
        account,
        server: Some(server),
        user_id: hero.map_or(0, |h| h.user_id),
        name: hero.map_or("", |h| &h.name),
        map: Some(map),
        running: true,
    };
    world.hub = hub.exchange(&who, notes, Stamp(now));
}
