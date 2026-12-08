//! Clan Credit Sender: once a day, at Send
//! time (this machine's clock) or after, every member ticked is paid their max payout (the
//! ceiling the server sets per member) out of the clan treasury, with Reason in the tax log, one
//! at a time (`PayoutClanRequest`, answered by `PayoutClanCommand`). Before each payout the clan
//! record (`LoginInitClanRequest`) must be at most 10 minutes old, and this account's rank must
//! have the payout right.
//!
//! It spends clan credits, so a member is never paid twice in a day: each payout is written to
//! the data directory (the account's [`Ledger`]) before it's sent, and one the server didn't
//! answer counts as paid for the day. A refused payout is tried again, 3 times a day at most.
//! An unanswered one stops the payouts until the next connection.

use std::collections::BTreeMap;

use chrono::{NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

use crate::api::{ClanMemberView, ClanPaid, ClanView, Profile};
use crate::game::bot::Orders;
use crate::game::world::{Ms, World, due};

use crate::game::said::Said;

const TASK: &str = "clan credit sender";
/// How often it looks (`TICK_INTERVAL_MS`).
const TICK: Ms = 5000;
/// A payout's answer is waited for this long (`ANSWER_TIMEOUT_MS`).
const ANSWER_TIMEOUT: Ms = 30_000;
/// The clan record is asked for again when older (`FRESH_RECORD_MS`), and again when it didn't
/// come in a minute (`RECORD_TIMEOUT_MS`).
const FRESH_RECORD: Ms = 600_000;
const RECORD_TIMEOUT: Ms = 60_000;
/// Payouts to a member a day, refused ones included.
const MAX_ATTEMPTS: u8 = 3;

/// What to ask of the clan: its record, or a payout.
#[derive(Debug, PartialEq, Clone)]
pub enum ClanOrder {
    Record,
    Payout {
        user_id: i32,
        amount: i32,
        reason: String,
    },
}

/// A member's payouts: the day they were last paid, and today's tries (`day`, how many, one sent
/// and not answered yet). Days are `yyyy-mm-dd`, local.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Payee {
    pub last_paid: String,
    pub day: String,
    pub attempts: u8,
    pub unanswered: bool,
}

/// The account's payouts by member (`clan_payouts/<account>.json`). One that couldn't be read
/// pays no one.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    pub members: BTreeMap<i32, Payee>,
    #[serde(skip)]
    pub unreadable: bool,
}

impl Ledger {
    /// Paid today, or done trying: 3 tries, or one the server never answered.
    pub fn done_today(&self, user_id: i32, today: &str) -> bool {
        self.members.get(&user_id).is_some_and(|p| {
            p.last_paid == today || (p.day == today && (p.attempts >= MAX_ATTEMPTS || p.unanswered))
        })
    }

    fn today(&mut self, user_id: i32, today: &str) -> &mut Payee {
        let payee = self.members.entry(user_id).or_default();
        if payee.day != today {
            payee.day = today.into();
            payee.attempts = 0;
            payee.unanswered = false;
        }
        payee
    }

    /// A payout about to be sent: a try, unanswered until it is.
    fn sending(&mut self, user_id: i32, today: &str) -> u8 {
        let payee = self.today(user_id, today);
        payee.attempts += 1;
        payee.unanswered = true;
        payee.attempts
    }

    fn answered(&mut self, user_id: i32, today: &str, paid: bool) {
        let payee = self.today(user_id, today);
        payee.unanswered = false;
        if paid {
            payee.last_paid = today.into();
        }
    }

    /// Nothing more for the member today.
    fn give_up(&mut self, user_id: i32, today: &str) {
        self.today(user_id, today).attempts = MAX_ATTEMPTS;
    }

    pub fn paid(&self) -> Vec<ClanPaid> {
        (self.members.iter())
            .filter(|(_, p)| !p.last_paid.is_empty())
            .map(|(&user_id, p)| ClanPaid {
                user_id,
                day: p.last_paid.clone(),
            })
            .collect()
    }
}

/// The payout sent and not answered yet.
struct InFlight {
    user_id: i32,
    name: String,
    amount: i32,
    day: String,
    at: Ms,
}

#[derive(Default)]
pub struct ClanCredits {
    next: Ms,
    in_flight: Option<InFlight>,
    /// No more payouts until the next connection.
    halted: bool,
    record_asked: Option<Ms>,
    /// The day the missing payout right was last warned of.
    warned_right: String,
    said: Said,
    /// The ledger, changed: written before the tick's messages are sent.
    pub to_save: Option<Ledger>,
}

/// Send time, `H:mm`.
pub fn send_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

impl ClanCredits {
    /// The ledger couldn't be written: the payout isn't sent, and none after it.
    pub fn halt(&mut self) {
        tracing::error!("{TASK}: the payout record couldn't be saved - nothing more is sent");
        self.halted = true;
        self.in_flight = None;
    }

    /// The ledger as it is now, to be written.
    fn save(&mut self, world: &World) {
        self.to_save = Some(world.clan_paid.clone());
    }

    pub fn tick(
        &mut self,
        world: &mut World,
        profile: &Profile,
        now: Ms,
        local: NaiveDateTime,
        orders: &mut Orders,
    ) {
        let s = &profile.tasks.clan_credits;
        if !s.enabled || self.halted {
            return;
        }
        if let Some(f) = self.in_flight.take() {
            match world.clan.payout.take_if(|a| a.at >= f.at) {
                Some(answer) => {
                    if answer.ok {
                        tracing::info!("{TASK}: Paid {} credits to {}", f.amount, f.name);
                    } else {
                        let attempts = world.clan_paid.members.get(&f.user_id);
                        let why = if answer.error.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", answer.error)
                        };
                        tracing::warn!(
                            "{TASK}: Payout to {} refused (attempt {} of {MAX_ATTEMPTS}){why}",
                            f.name,
                            attempts.map_or(1, |p| p.attempts),
                        );
                    }
                    world.clan_paid.answered(f.user_id, &f.day, answer.ok);
                    self.save(world);
                }
                None if now >= f.at + ANSWER_TIMEOUT => {
                    tracing::warn!(
                        "{TASK}: No answer for the payout to member {} in 30s, giving up on it - \
                         counted as paid today, and no more payouts until reconnect",
                        f.name
                    );
                    self.halted = true;
                    return;
                }
                None => {
                    self.in_flight = Some(f);
                    return;
                }
            }
        }
        if now < self.next {
            return;
        }
        self.next = now + TICK;
        let Some(at) = send_time(&s.send_time) else {
            let line = format!(
                "Send time '{}' is not HH:MM - nothing will be sent until it is fixed",
                s.send_time
            );
            return self.said.say(TASK, &line);
        };
        if local.time() < at {
            return;
        }
        let today = local.date().format("%Y-%m-%d").to_string();
        if world.clan_paid.unreadable {
            let line = "The payout record couldn't be read - nothing will be sent";
            return self.said.say(TASK, line);
        }
        let Some(payee) =
            (s.members.iter()).find(|m| !world.clan_paid.done_today(m.user_id, &today))
        else {
            return;
        };
        if !self.fresh(world, now, orders) {
            return;
        }
        let (Some(clan), Some(hero)) = (&world.clan.record, &world.hero) else {
            return;
        };
        if !clan.can_payout(hero.user_id) {
            if self.warned_right != today {
                self.warned_right.clone_from(&today);
                let rank = (clan.member(hero.user_id)).map_or("not in the roster", |m| {
                    clan.rank(m.rank_id).map_or("no rank", |r| &r.name)
                });
                let ticked = (s.members.iter())
                    .filter(|m| !world.clan_paid.done_today(m.user_id, &today))
                    .count();
                tracing::warn!(
                    "{TASK}: This account's clan rank ({rank}) has no payout right - {ticked} \
                     member(s) ticked, nothing sent"
                );
            }
            return;
        }
        let Some(member) = clan.member(payee.user_id) else {
            tracing::info!("{TASK}: {} is no longer in the clan, skipped", payee.name);
            world.clan_paid.give_up(payee.user_id, &today);
            self.save(world);
            return;
        };
        let amount = member.max_payout;
        if amount <= 0 {
            tracing::info!(
                "{TASK}: {} has a payout ceiling of {amount}, skipped",
                member.name
            );
            world.clan_paid.give_up(payee.user_id, &today);
            self.save(world);
            return;
        }
        let attempt = world.clan_paid.sending(member.user_id, &today);
        tracing::info!(
            "{TASK}: Sending {amount} credits to {} (their max payout; attempt {attempt} of \
             {MAX_ATTEMPTS})",
            member.name
        );
        self.save(world);
        orders.clan.push(ClanOrder::Payout {
            user_id: member.user_id,
            amount,
            reason: s.reason.clone(),
        });
        self.in_flight = Some(InFlight {
            user_id: member.user_id,
            name: member.name.clone(),
            amount,
            day: today,
            at: now,
        });
    }

    /// The clan record is at most 10 minutes old; if not, it's asked for (again after a
    /// minute without it).
    fn fresh(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        if (world.clan.record.as_ref()).is_some_and(|c| now as i64 - c.at < FRESH_RECORD as i64) {
            return true;
        }
        if due(self.record_asked, RECORD_TIMEOUT, now) {
            self.record_asked = Some(now);
            orders.clan.push(ClanOrder::Record);
        }
        false
    }
}

/// The clan record for the members table, with the `Payout right: …` line.
pub fn view(world: &World, now: Ms) -> Option<ClanView> {
    let clan = world.clan.record.as_ref()?;
    let rank = |id| clan.rank(id).map_or("no rank", |r| &r.name).to_owned();
    let hero = world.hero_id();
    let rights = match hero.and_then(|id| clan.member(id)) {
        None => "Payout right: NO - this account is not in the roster".into(),
        Some(m) => {
            let yes = if clan.can_payout(m.user_id) {
                "YES"
            } else {
                "NO"
            };
            format!("Payout right: {yes} ({})", rank(m.rank_id))
        }
    };
    Some(ClanView {
        credits: clan.credits,
        rights,
        members: (clan.members.iter())
            .map(|m| ClanMemberView {
                user_id: m.user_id,
                name: m.name.clone(),
                rank: rank(m.rank_id),
                max_payout: m.max_payout,
            })
            .collect(),
        age_s: ((now as i64 - clan.at).max(0) / 1000) as u32,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::api::ClanPayee;
    use crate::game::clan::{ClanMember, ClanRank, ClanRecord, PayoutAnswer};

    const HERO: i32 = 1;
    pub(crate) const ANN: i32 = 2;
    const BOB: i32 = 3;

    fn local(day: u32, hour: u32, min: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, day)
            .unwrap()
            .and_hms_opt(hour, min, 0)
            .unwrap()
    }

    pub(crate) fn profile(ticked: &[(i32, &str)]) -> Profile {
        let mut profile = Profile::default();
        let s = &mut profile.tasks.clan_credits;
        s.enabled = true;
        s.send_time = "8:30".into();
        s.members = (ticked.iter())
            .map(|&(user_id, name)| ClanPayee {
                user_id,
                name: name.into(),
            })
            .collect();
        profile
    }

    fn member(user_id: i32, name: &str, rank_id: i32, max_payout: i32) -> ClanMember {
        ClanMember {
            user_id,
            name: name.into(),
            rank_id,
            max_payout,
            ..ClanMember::default()
        }
    }

    /// The hero a treasurer (rank 2, with the payout right); Ann may get 5000, Bob 0.
    pub(crate) fn world(at: Ms) -> World {
        let mut world = World::default();
        let init = orbiter_protocol::ShipInitializationCommand {
            userId: HERO,
            ..Default::default()
        };
        world.apply(
            &orbiter_protocol::Message::ShipInitializationCommand(init),
            0,
        );
        world.clan.record = Some(ClanRecord {
            at: at as i64,
            credits: 1_000_000,
            leader_id: 99,
            members: vec![
                member(HERO, "me", 2, 0),
                member(ANN, "Ann", 1, 5000),
                member(BOB, "Bob", 1, 0),
            ],
            ranks: vec![
                ClanRank {
                    id: 1,
                    name: "Member".into(),
                    rights: vec![],
                },
                ClanRank {
                    id: 2,
                    name: "Treasurer".into(),
                    rights: vec!["payout".into()],
                },
            ],
            ..ClanRecord::default()
        });
        world
    }

    fn tick(
        task: &mut ClanCredits,
        world: &mut World,
        profile: &Profile,
        now: Ms,
        at: NaiveDateTime,
    ) -> Vec<ClanOrder> {
        let mut orders = Orders::default();
        task.tick(world, profile, now, at, &mut orders);
        orders.clan
    }

    fn pay(user_id: i32, amount: i32) -> ClanOrder {
        ClanOrder::Payout {
            user_id,
            amount,
            reason: "Daily credits".into(),
        }
    }

    fn answer(world: &mut World, ok: bool, at: Ms) {
        world.clan.payout = Some(PayoutAnswer {
            ok,
            at,
            ..PayoutAnswer::default()
        });
    }

    #[test]
    fn send_times_read_as_h_mm() {
        assert_eq!(send_time("0:00"), NaiveTime::from_hms_opt(0, 0, 0));
        assert_eq!(send_time(" 08:30 "), NaiveTime::from_hms_opt(8, 30, 0));
        assert_eq!(send_time("23:59"), NaiveTime::from_hms_opt(23, 59, 0));
        assert_eq!(send_time("24:00"), None);
        assert_eq!(send_time("8.30"), None);
    }

    #[test]
    fn pays_a_ticked_member_once_a_day_from_the_send_time() {
        let (mut task, mut world) = (ClanCredits::default(), world(0));
        let profile = profile(&[(ANN, "Ann")]);
        // Before the send time: nothing.
        assert_eq!(
            tick(&mut task, &mut world, &profile, 1000, local(3, 8, 29)),
            vec![]
        );
        // At it: Ann's max payout, written down before it's sent.
        task.next = 0;
        let at = local(3, 8, 30);
        assert_eq!(
            tick(&mut task, &mut world, &profile, 2000, at),
            vec![pay(ANN, 5000)]
        );
        let saved = task.to_save.take().unwrap();
        assert!(saved.members[&ANN].unanswered);
        assert!(saved.done_today(ANN, "2026-12-03"));
        // Paid: saved so, and not again today, past a reconnect too.
        answer(&mut world, true, 2500);
        assert_eq!(tick(&mut task, &mut world, &profile, 7000, at), vec![]);
        assert_eq!(
            task.to_save.take().unwrap().members[&ANN].last_paid,
            "2026-12-03"
        );
        let mut task = ClanCredits::default();
        assert_eq!(
            tick(&mut task, &mut world, &profile, 12_000, local(3, 23, 0)),
            vec![]
        );
        // The next day, again.
        let mut task = ClanCredits::default();
        assert_eq!(
            tick(&mut task, &mut world, &profile, 13_000, local(4, 9, 0)),
            vec![pay(ANN, 5000)]
        );
        assert_eq!(world.clan_paid.paid()[0].day, "2026-12-03");
    }

    #[test]
    fn a_refused_payout_is_tried_three_times_a_day() {
        let (mut task, mut world) = (ClanCredits::default(), world(0));
        let profile = profile(&[(ANN, "Ann")]);
        let at = local(3, 9, 0);
        let mut now = 1000;
        for _ in 0..3 {
            assert_eq!(
                tick(&mut task, &mut world, &profile, now, at),
                vec![pay(ANN, 5000)]
            );
            answer(&mut world, false, now + 500);
            now += 5000;
        }
        assert_eq!(tick(&mut task, &mut world, &profile, now, at), vec![]);
        assert_eq!(world.clan_paid.members[&ANN].attempts, 3);
        assert!(world.clan_paid.members[&ANN].last_paid.is_empty());
        assert_eq!(
            tick(&mut task, &mut world, &profile, now + 5000, at),
            vec![]
        );
    }

    #[test]
    fn an_unanswered_payout_counts_as_paid_and_stops_the_payouts() {
        let (mut task, mut world) = (ClanCredits::default(), world(0));
        let profile = profile(&[(ANN, "Ann"), (BOB, "Bob")]);
        let at = local(3, 9, 0);
        assert_eq!(
            tick(&mut task, &mut world, &profile, 1000, at),
            vec![pay(ANN, 5000)]
        );
        assert_eq!(tick(&mut task, &mut world, &profile, 31_000, at), vec![]);
        assert!(task.halted);
        assert_eq!(tick(&mut task, &mut world, &profile, 60_000, at), vec![]);
        // A new connection: Ann isn't paid again (it may have gone through); Bob's ceiling is 0.
        let mut task = ClanCredits::default();
        assert_eq!(tick(&mut task, &mut world, &profile, 61_000, at), vec![]);
        assert!(world.clan_paid.done_today(ANN, "2026-12-03"));
        assert!(world.clan_paid.done_today(BOB, "2026-12-03"));
    }

    #[test]
    fn a_stale_record_is_asked_for_first() {
        let (mut task, mut world) = (ClanCredits::default(), world(0));
        let profile = profile(&[(ANN, "Ann")]);
        let at = local(3, 9, 0);
        let now = FRESH_RECORD + 1;
        assert_eq!(
            tick(&mut task, &mut world, &profile, now, at),
            vec![ClanOrder::Record]
        );
        // Not again within the minute.
        assert_eq!(
            tick(&mut task, &mut world, &profile, now + 5000, at),
            vec![]
        );
        world.clan.record.as_mut().unwrap().at = now as i64 + 6000;
        assert_eq!(
            tick(&mut task, &mut world, &profile, now + 10_000, at),
            vec![pay(ANN, 5000)]
        );
    }

    #[test]
    fn without_the_payout_right_nothing_is_sent() {
        let (mut task, mut world) = (ClanCredits::default(), world(0));
        world.clan.record.as_mut().unwrap().ranks[1].rights.clear();
        let profile = profile(&[(ANN, "Ann")]);
        assert_eq!(
            tick(&mut task, &mut world, &profile, 1000, local(3, 9, 0)),
            vec![]
        );
        assert_eq!(task.warned_right, "2026-12-03");
        // The leader has every right.
        world.clan.record.as_mut().unwrap().leader_id = HERO;
        assert_eq!(
            tick(&mut task, &mut world, &profile, 6000, local(3, 9, 0)),
            vec![pay(ANN, 5000)]
        );
    }

    #[test]
    fn gone_members_and_unreadable_records_pay_no_one() {
        let (mut task, mut world) = (ClanCredits::default(), world(0));
        let profile = profile(&[(7, "Gone"), (ANN, "Ann")]);
        let at = local(3, 9, 0);
        assert_eq!(tick(&mut task, &mut world, &profile, 1000, at), vec![]);
        assert!(world.clan_paid.done_today(7, "2026-12-03"));
        assert_eq!(
            tick(&mut task, &mut world, &profile, 6000, at),
            vec![pay(ANN, 5000)]
        );
        let (mut task, mut world) = (ClanCredits::default(), self::world(0));
        world.clan_paid.unreadable = true;
        assert_eq!(tick(&mut task, &mut world, &profile, 1000, at), vec![]);
        // Off, nor a bad send time.
        let (mut task, mut world) = (ClanCredits::default(), self::world(0));
        let mut off = profile.clone();
        off.tasks.clan_credits.enabled = false;
        assert_eq!(tick(&mut task, &mut world, &off, 1000, at), vec![]);
        let mut bad = profile;
        bad.tasks.clan_credits.send_time = "noon".into();
        assert_eq!(tick(&mut task, &mut world, &bad, 1000, at), vec![]);
    }

    #[test]
    fn the_ledger_reads_back_what_it_wrote() {
        let mut ledger = Ledger::default();
        ledger.sending(ANN, "2026-12-03");
        ledger.answered(ANN, "2026-12-03", true);
        let json = serde_json::to_string(&ledger).unwrap();
        let back: Ledger = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ledger);
        assert!(back.done_today(ANN, "2026-12-03"));
        assert!(!back.done_today(ANN, "2026-12-04"));
    }

    #[test]
    fn the_view_says_whether_this_account_may_pay_out() {
        let world = world(0);
        let view = view(&world, 3000).unwrap();
        assert_eq!(view.rights, "Payout right: YES (Treasurer)");
        assert_eq!(view.members[1].rank, "Member");
        assert_eq!(view.age_s, 3);
    }
}
