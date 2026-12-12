//! The P.E.T.'s news.

use std::collections::BTreeMap;

use orbiter_protocol::{Message, PetBuffCommandAction};

use super::{Ms, World};

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_pet(&mut self, message: &Message, now: Ms) {
        match message {
            Message::PetInitializationCommand(init) => {
                self.pet.has_pet = init.hasPet;
                self.pet.has_fuel = init.hasFuel;
                self.pet.repaired = init.petIsAlive;
            }
            Message::PetPurchasedCommand(_) => self.pet.has_pet = true,
            Message::PetHeroActivationCommand(pet) => {
                self.pet_out(pet.ownerId, pet.petId, (pet.x, pet.y), &pet.petName);
            }
            Message::PetActivationCommand(pet) => {
                self.pet_out(pet.ownerId, pet.petId, (pet.x, pet.y), &pet.petName);
            }
            Message::PetDeactivationCommand(pet) if pet.petId == self.pet.id => {
                self.pet.active = false;
                self.pet.gear = None;
                self.pet.motion = None;
            }
            Message::PetStatusCommand(status)
                if status.petId != 0 && status.petId == self.pet.id =>
            {
                self.pet.has_fuel = status.petCurrentFuel > 0;
                self.pet.fuel = Some(i64::from(status.petCurrentFuel));
                self.pet.hp = Some((status.petHitPoints, status.petHitPointsMax));
                self.pet.shield = Some((status.petShieldEnergyNow, status.petShieldEnergyMax));
                self.pet.fuel_max = i64::from(status.petMaxFuel);
                self.pet.level = status.petLevel;
                self.pet.name.clone_from(&status.petName);
                self.pet.loot.clone_from(&status.petLootId);
            }
            Message::PetShieldUpdateCommand(shield) => {
                self.pet.shield = Some((shield.petShieldNow, shield.petShieldMax));
            }
            Message::PetHitpointsUpdateCommand(hp) => {
                self.pet.hp = Some((hp.hitpointsNow, hp.hitpointsMax));
            }
            // A cooldown starts with the buff's seconds; removed, it's over.
            Message::PetBuffCommand(buff) => match buff.effectAction {
                PetBuffCommandAction::ADD => {
                    let seconds = buff.addingParameters.first().copied().unwrap_or(0);
                    if seconds > 0 {
                        let until = now + u64::try_from(seconds).unwrap_or(0) * 1000;
                        self.pet.cooldowns.insert(buff.effectId, until);
                    }
                }
                PetBuffCommandAction::REMOVE => {
                    self.pet.cooldowns.remove(&buff.effectId);
                }
            },
            Message::PetFuelUpdateCommand(fuel) => {
                self.pet.has_fuel = fuel.petFuelNow > 0;
                self.pet.fuel = Some(i64::from(fuel.petFuelNow));
                self.pet.fuel_max = i64::from(fuel.petFuelMax);
            }
            Message::PetOutOfFuelCommand(_) => {
                self.pet.has_fuel = false;
                self.pet.fuel = Some(0);
            }
            Message::PetIsDestroyedCommand(_) => {
                self.pet.active = false;
                self.pet.repaired = false;
                self.pet.gear = None;
            }
            Message::PetRepairCompleteCommand(_) => self.pet.repaired = true,
            Message::PetGearAddCommand(add) => {
                if let Some(gear) = &add.gearType {
                    self.pet.gears.insert(gear.typeValue as i16, true);
                }
            }
            Message::PetGearRemoveCommand(remove) => {
                if let Some(gear) = &remove.gearType {
                    self.pet.gears.remove(&(gear.typeValue as i16));
                }
            }
            Message::PetGearResetCommand(_) => self.pet.gears.clear(),
            Message::PetGearActivationChangeCommand(change) => {
                if let Some(gear) = &change.gearType {
                    self.pet.gears.insert(gear.typeValue as i16, change.active);
                }
            }
            Message::PetGearSelectCommand(select) => {
                self.pet.gear = select.gearType.as_ref().map(|g| g.typeValue as i16);
            }
            // Negative: none of the NPC in the locator's range (no place to go to).
            Message::PetGearLocatorUpdate(ping) => {
                self.locator = (ping.x >= 0 && ping.y >= 0).then_some((ping.x, ping.y, now));
            }
            Message::PetLocatorGearInitializationCommand(init) => {
                if let Some(gear) = &init.locatorType {
                    let gear = gear.typeValue as i16;
                    let targets = init.possibleTargetValues.clone();
                    tracing::info!("pet: locator {gear} can find {targets:?}");
                    self.pet.locator_targets.insert(gear, targets);
                }
            }
            _ => {}
        }
    }
}

/// The hero's P.E.T.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pet {
    pub has_pet: bool,
    pub has_fuel: bool,
    /// The fuel it has, once the server said (`PetStatusCommand`, `PetFuelUpdateCommand`).
    pub fuel: Option<i64>,
    /// Not destroyed (or repaired since).
    pub repaired: bool,
    /// Out in space.
    pub active: bool,
    pub id: i32,
    /// The gears it has, by id, and whether each can be used (`PetGearActivationChangeCommand`).
    pub gears: BTreeMap<i16, bool>,
    /// The gear on: the last asked for (`bot::send`), or the server's later word.
    pub gear: Option<i16>,
    /// Its hull now and at most (`PetStatusCommand`, `PetHitpointsUpdateCommand`).
    pub hp: Option<(i32, i32)>,
    /// Gear cooldowns by their id (`PetBuffCommand`): until when.
    pub cooldowns: BTreeMap<i16, Ms>,
    /// Its shield now and at most, its tank, level, name and kind (`PetStatusCommand`).
    pub shield: Option<(i32, i32)>,
    pub fuel_max: i64,
    pub level: i32,
    pub name: String,
    pub loot: String,
    /// Where it flies, while out (its moves come like a ship's).
    pub motion: Option<super::Motion>,
    /// What each locator gear can find (`PetLocatorGearInitializationCommand`): NPC ids for the
    /// Enemy Locator.
    pub locator_targets: BTreeMap<i16, Vec<i32>>,
}
