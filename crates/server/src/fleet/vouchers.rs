//! Voucher codes redeemed on the website: one account's (its Vouchers window's Redeem) or every
//! account's in the game at once (Redeem voucher on the Fleet).

use std::sync::{Arc, Weak};
use std::time::Duration;

use super::{Fleet, Status, WEB_CALL_TIMEOUT, saved_dosid};
use crate::api::{ApiError, Reply, VoucherOutcome};
use crate::game::windows::{Redeem, RedeemStatus};
use crate::login::{self, Dosid};

/// Redeem voucher on the Fleet asks the website for this many accounts at a time…
const PARALLEL: usize = 4;
/// …and reports an account without an answer by then as failed.
const FLEET_TIMEOUT: Duration = Duration::from_secs(120);

/// The website's verdict and words, or why it wasn't asked.
type Answer = Result<(RedeemStatus, String), String>;

impl Fleet {
    /// A voucher code redeemed on the website (the Vouchers page's Redeem), its outcome
    /// kept in the account's game for the Vouchers window, which, when it went, asks for the
    /// list again.
    pub(super) fn redeem_voucher(self: &Arc<Self>, id: &str, dosid: Dosid, code: String) {
        let fleet = Arc::downgrade(self);
        let id = id.to_owned();
        tokio::spawn(async move { redeem_and_keep(&fleet, &id, &dosid, code).await });
    }

    /// Redeem voucher on the Fleet: `code` on every account in the game, [`PARALLEL`] at a time,
    /// each answer kept as its Vouchers window's Redeem keeps it.
    pub async fn redeem_voucher_all(self: &Arc<Self>, code: &str) -> Result<Reply, ApiError> {
        let code = code.trim().to_owned();
        if code.is_empty() {
            return Err(ApiError::new("Type a voucher code"));
        }
        let accounts: Vec<_> = {
            let state = self.state.lock().unwrap();
            (state.accounts.iter())
                .filter(|a| state.status_of(&a.id) == Status::Online)
                .map(|a| (a.id.clone(), a.name.clone(), saved_dosid(a)))
                .collect()
        };
        if accounts.is_empty() {
            return Err(ApiError::new("No account is in the game"));
        }
        let permits = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
        let tasks: Vec<_> = (accounts.into_iter())
            .map(|(id, name, dosid)| {
                let fleet = Arc::downgrade(self);
                let permits = Arc::clone(&permits);
                let code = code.clone();
                let task = tokio::spawn(async move {
                    let dosid = dosid.ok_or("No website session for this account")?;
                    let _permit = permits.acquire_owned().await;
                    redeem_and_keep(&fleet, &id, &dosid, code).await
                });
                (name, task)
            })
            .collect();
        let deadline = tokio::time::Instant::now() + FLEET_TIMEOUT;
        let mut outcomes = Vec::with_capacity(tasks.len());
        for (account, mut task) in tasks {
            let answer = match tokio::time::timeout_at(deadline, &mut task).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => {
                    task.abort();
                    Err(format!("no answer in {} s", FLEET_TIMEOUT.as_secs()))
                }
            };
            outcomes.push(outcome(account, answer));
        }
        Ok(Reply::RedeemVoucherAll { outcomes })
    }
}

/// `code` redeemed on the website for account `id`, the answer kept in its game for the
/// Vouchers window, which, when it went, asks for the list again.
async fn redeem_and_keep(fleet: &Weak<Fleet>, id: &str, dosid: &Dosid, code: String) -> Answer {
    let asked = tokio::time::timeout(WEB_CALL_TIMEOUT, login::redeem_voucher(dosid, &code));
    let answer = match asked.await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(format!("no answer in {} s", WEB_CALL_TIMEOUT.as_secs())),
    };
    let (status, message) = (answer.clone()).unwrap_or_else(|e| (RedeemStatus::Unknown, e));
    tracing::info!(account = %id, "voucher {code}: {status:?} {message}");
    let Some(fleet) = fleet.upgrade() else {
        return answer;
    };
    let state = fleet.state.lock().unwrap();
    let Some(events) = (state.live.get(id))
        .and_then(|l| l.connection.as_ref())
        .map(|c| &c.events)
    else {
        return answer;
    };
    let at = events.now();
    let redeem = Redeem {
        code,
        status,
        message,
        at,
    };
    events.world().seen.redeems.insert(0, redeem);
    if status == RedeemStatus::Success {
        events.send_all([orbiter_protocol::Message::EvoucherHistoryListRequest(
            orbiter_protocol::EvoucherHistoryListRequest {},
        )]);
    }
    events.touch();
    answer
}

/// One account's line in Redeem voucher's report.
fn outcome(account: String, answer: Answer) -> VoucherOutcome {
    let (redeemed, verdict, words) = match answer {
        Ok((status, message)) => {
            let redeemed = status == RedeemStatus::Success;
            let verdict = if redeemed { "redeemed" } else { status.name() };
            (redeemed, verdict, message)
        }
        Err(e) => (false, "failed", e),
    };
    let answer = if words.is_empty() {
        verdict.to_owned()
    } else {
        format!("{verdict}: {words}")
    };
    VoucherOutcome {
        account,
        redeemed,
        answer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_is_worded_as_the_report_shows_it() {
        let line = |answer| outcome("Main".into(), answer);
        assert_eq!(
            line(Ok((RedeemStatus::Success, String::new()))),
            VoucherOutcome {
                account: "Main".into(),
                redeemed: true,
                answer: "redeemed".into(),
            }
        );
        let used = line(Ok((RedeemStatus::AlreadyUsed, "Code already used".into())));
        assert!(!used.redeemed);
        assert_eq!(used.answer, "ALREADY_USED: Code already used");
        let failed = line(Err("No website session for this account".into()));
        assert!(!failed.redeemed);
        assert_eq!(failed.answer, "failed: No website session for this account");
    }
}
