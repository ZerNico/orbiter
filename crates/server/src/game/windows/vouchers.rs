//! Vouchers: the website's redeem answers (read by the login), and the Vouchers page.

use std::collections::BTreeSet;

use orbiter_protocol::Message;

use super::Seen;
use super::parts::{age, loading, primary, table};
use crate::api::Look;
use crate::api::{Cell, Input, InputKind, Item, Kpi, Section, Tone, VoucherAction, WindowPage};
use crate::game::bot::Orders;
use crate::game::fmt::{ago, thousands};
use crate::game::world::{Ms, World};

/// A voucher code redeemed from here: how it went.
#[derive(Debug, Clone, PartialEq)]
pub struct Redeem {
    pub code: String,
    pub status: RedeemStatus,
    pub message: String,
    pub at: Ms,
}

/// How the website took a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedeemStatus {
    Success,
    AlreadyUsed,
    Expired,
    RateLimited,
    Invalid,
    NoToken,
    Unknown,
}

impl RedeemStatus {
    /// As the Vouchers page and Redeem voucher's report word it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::AlreadyUsed => "ALREADY_USED",
            Self::Expired => "EXPIRED",
            Self::RateLimited => "RATE_LIMITED",
            Self::Invalid => "INVALID",
            Self::NoToken => "NO_TOKEN",
            Self::Unknown => "UNKNOWN",
        }
    }
}

impl Redeem {
    /// As the Vouchers page words it.
    fn text(&self) -> String {
        let what = match self.status {
            RedeemStatus::Success => "accepted",
            status => status.name(),
        };
        if self.message.is_empty() {
            what.into()
        } else {
            format!("{what}: {}", self.message)
        }
    }
}

/// The phrases the website's answers are read by (`SUCCESS_PATTERNS`…`RATE_LIMITED_PATTERNS`,
/// their optional words spelled out), in the order they're tried.
const REDEEM_PHRASES: [(RedeemStatus, &[&str]); 5] = [
    (
        RedeemStatus::Success,
        &[
            "voucher successfully redeemed",
            "voucher successfully used",
            "voucher was successfully redeemed",
            "voucher was successfully used",
            "redeemed successfully",
            "code accepted",
        ],
    ),
    (
        RedeemStatus::AlreadyUsed,
        &[
            "already redeemed",
            "already used",
            "already been redeemed",
            "already been used",
        ],
    ),
    (
        RedeemStatus::Expired,
        &["voucher expired", "voucher has expired", "no longer valid"],
    ),
    (
        RedeemStatus::RateLimited,
        &["too many", "please wait", "please try again later"],
    ),
    (
        RedeemStatus::Invalid,
        &[
            "voucher invalid",
            "voucher is invalid",
            "invalid voucher",
            "invalid code",
            "code invalid",
            "code is invalid",
            "not a valid voucher",
        ],
    ),
];

/// Whitespace made single spaces, cut at 240 characters.
fn excerpt(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 240 {
        format!("{}…", text.chars().take(240).collect::<String>())
    } else {
        text
    }
}

/// A text with its tags taken out.
fn untagged(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                out.push(' ');
            }
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// A website page's answer to a code, by its words, on the text without tags.
pub fn redeem_page(html: &str) -> (RedeemStatus, String) {
    let text = excerpt(&untagged(html));
    let lower = text.to_lowercase();
    let status = (REDEEM_PHRASES.iter())
        .find(|(_, phrases)| phrases.iter().any(|p| lower.contains(p)))
        .map_or(RedeemStatus::Unknown, |(s, _)| *s);
    (status, text)
}

/// `unityApi/evoucher.php`'s answer: `{"res":{"evoucher":{"success",
/// "message"}}}`; its words decide when `success` isn't true, though never to a success.
pub fn redeem_unity(body: &str) -> (RedeemStatus, String) {
    if body.trim().is_empty() {
        return (RedeemStatus::Unknown, "empty answer".into());
    }
    let answer = serde_json::from_str::<serde_json::Value>(body).ok();
    let Some(evoucher) = answer
        .as_ref()
        .and_then(|v| v.get("res")?.get("evoucher"))
        .filter(|v| v.is_object())
    else {
        return (RedeemStatus::Unknown, excerpt(body));
    };
    let message = (evoucher.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or_default()
        .to_owned();
    if evoucher.get("success").and_then(serde_json::Value::as_bool) == Some(true) {
        return (RedeemStatus::Success, message);
    }
    match redeem_page(&message) {
        (RedeemStatus::Success, _) => (RedeemStatus::Unknown, message),
        found => found,
    }
}

/// The website's `reloadToken` in a page (`reloadToken=([^"]+)`).
pub fn reload_token(html: &str) -> Option<&str> {
    let start = html.find("reloadToken=")? + "reloadToken=".len();
    let token = html[start..].split('"').next()?;
    (!token.is_empty()).then_some(token)
}

pub(super) fn vouchers(page: &mut WindowPage, world: &World, now: Ms) {
    page.actions.push(
        primary(
            "Redeem",
            VoucherAction::VoucherRedeem {
                code: String::new(),
            },
        )
        .with(Input {
            field: "code".into(),
            label: None,
            kind: InputKind::Text {
                placeholder: "Voucher code".into(),
                optional: false,
            },
        }),
    );
    let list = world.seen.vouchers.as_ref();
    let history = list.map_or(&[][..], |(v, _)| &v[..]);
    if let Some((v, at)) = list {
        page.age = age("list", *at, now);
        page.kpis.push(Kpi::new("Redeemed", v.len().to_string()));
        if let Some(last) = v.first() {
            page.kpis
                .push(Kpi::new("Last", last.date.clone()).sub(last.item.clone()));
        }
    }
    let listed = |code: &str| history.iter().any(|v| v.code.eq_ignore_ascii_case(code));
    let attempt =
        |code: &str| (world.seen.redeems.iter()).find(|r| r.code.eq_ignore_ascii_case(code.trim()));
    // The codes tried here and not listed yet, then the list.
    let mut rows: Vec<Item> = Vec::new();
    let mut seen = BTreeSet::new();
    for r in &world.seen.redeems {
        if listed(&r.code) || !seen.insert(r.code.to_uppercase()) {
            continue;
        }
        let tone = if r.status == RedeemStatus::Success {
            Tone::Ok
        } else {
            Tone::Bad
        };
        rows.push(
            Item::new(format!("try{}", rows.len()), r.code.clone()).cells(vec![
                Cell::text(ago(r.at, now)).tone(Tone::Mute),
                Cell::text(r.code.clone()).mono(),
                Cell::text("–").tone(Tone::Mute),
                Cell::text(""),
                Cell::text(r.text()).tone(tone).chip(),
            ]),
        );
    }
    for (i, v) in history.iter().enumerate() {
        let here = attempt(&v.code).is_some_and(|r| r.status == RedeemStatus::Success);
        rows.push(Item::new(i, v.code.clone()).cells(vec![
            Cell::text(v.date.clone()).tone(Tone::Mute),
            Cell::text(v.code.clone()).mono(),
            Cell::text(v.item.clone()),
            Cell::text(thousands(i64::from(v.amount))),
            Cell::text(if here { "Redeemed here" } else { "Redeemed" })
                .tone(Tone::Mute)
                .chip(),
        ]));
    }
    if list.is_none() && rows.is_empty() {
        page.state = loading("Reading the vouchers…", 2, Look::Table);
        return;
    }
    page.sections.push(Section::new(
        "",
        table(&[
            ("Date", false),
            ("Code", false),
            ("Item", false),
            ("Amount", true),
            ("Status", false),
        ]),
        rows,
        "No vouchers redeemed",
    ));
}

pub(super) fn act(action: VoucherAction, orders: &mut Orders) -> Result<(), String> {
    match action {
        VoucherAction::VouchersRefresh => orders.requests.push(
            Message::EvoucherHistoryListRequest(orbiter_protocol::EvoucherHistoryListRequest {}),
        ),
        VoucherAction::VoucherRedeem { .. } => {
            return Err("A voucher is redeemed on the website, not in the game".into());
        }
    }
    Ok(())
}

/// A voucher redeemed, as the history lists it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Voucher {
    pub date: String,
    pub code: String,
    pub item: String,
    pub amount: i32,
}

impl Seen {
    /// [`Seen::apply`] for the voucher history.
    pub(super) fn apply_vouchers(&mut self, message: &Message, now: Ms) {
        if let Message::EvoucherHistoryListCommand(list) = message {
            let vouchers = (list.list.iter().flatten())
                .map(|v| Voucher {
                    date: v.redeemDate.clone(),
                    code: v.code.clone(),
                    item: if v.description.is_empty() {
                        v.itemType.clone()
                    } else {
                        v.description.clone()
                    },
                    amount: v.amount,
                })
                .collect();
            self.vouchers = Some((vouchers, now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GameWindow;
    use crate::game::windows::testing::*;
    use crate::game::windows::{act, view};

    #[test]
    fn the_vouchers_and_the_clan_are_read() {
        let mut world = World::default();
        world.seen.apply(
            &Message::EvoucherHistoryListCommand(orbiter_protocol::EvoucherHistoryListCommand {
                list: vec![Some(Box::new(
                    orbiter_protocol::EvoucherHistoryInfoCommand {
                        redeemDate: "2026-01-02".into(),
                        code: "ABC".into(),
                        description: "Uridium".into(),
                        itemType: String::new(),
                        amount: 500,
                    },
                ))],
            }),
            0,
        );
        let v = view(GameWindow::Vouchers, &world, None, &context(), 0);
        assert_eq!(
            texts(items(&v).next().unwrap()),
            vec!["2026-01-02", "ABC", "Uridium", "500", "Redeemed"]
        );
        assert_eq!(kpi(&v, "Redeemed").as_deref(), Some("1"));
        // Codes tried here: one not listed comes first, with how it went; one listed is
        // "from here".
        let tried = |code: &str, status| Redeem {
            code: code.into(),
            status,
            message: String::new(),
            at: 0,
        };
        world.seen.redeems = vec![
            tried("XYZ", RedeemStatus::Invalid),
            tried("abc", RedeemStatus::Success),
        ];
        let v = view(GameWindow::Vouchers, &world, None, &context(), 60_000);
        let cells: Vec<_> = items(&v).map(texts).collect();
        assert_eq!(cells[0], vec!["1m ago", "XYZ", "–", "", "INVALID"]);
        assert_eq!(cells[1][4], "Redeemed here");
        assert_eq!(cells.len(), 2);
        // Redeeming goes over the website, not the game.
        assert!(
            act(
                VoucherAction::VoucherRedeem { code: "A".into() },
                &mut world
            )
            .is_err()
        );
    }

    #[test]
    fn a_voucher_answer_is_read_by_its_words() {
        let unity = |success: &str, message: &str| {
            redeem_unity(&format!(
                r#"{{"res":{{"evoucher":{{"success":{success},"message":"{message}"}}}}}}"#
            ))
        };
        assert_eq!(
            unity("true", "Thanks"),
            (RedeemStatus::Success, "Thanks".into())
        );
        assert_eq!(
            unity("false", "This voucher has already been used.").0,
            RedeemStatus::AlreadyUsed
        );
        assert_eq!(unity("false", "Invalid code").0, RedeemStatus::Invalid);
        // Words of success without `success` are no success.
        assert_eq!(unity("false", "Code accepted").0, RedeemStatus::Unknown);
        assert_eq!(
            redeem_unity("  "),
            (RedeemStatus::Unknown, "empty answer".into())
        );
        assert_eq!(
            redeem_unity("<html>\n oops </html>"),
            (RedeemStatus::Unknown, "<html> oops </html>".into())
        );
        assert_eq!(
            redeem_page("<div class=\"status\">Please   try again later</div>"),
            (RedeemStatus::RateLimited, "Please try again later".into())
        );
        assert_eq!(
            redeem_page("<p>Voucher expired</p>").0,
            RedeemStatus::Expired
        );
        assert_eq!(
            reload_token(r#"<a href="indexInternal.es?reloadToken=ab12">"#),
            Some("ab12")
        );
        assert_eq!(reload_token("no token"), None);
    }
}
