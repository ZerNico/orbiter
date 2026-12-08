//! The parts a page is built of: buttons, key numbers, sections, items, and the words for them.

use crate::api::{
    Act, ActStyle, Age, Cell, Chip, Coin, Column, Fill, Input, InputKind, Item, Kpi, Layout, Look,
    Money, PageState, Run, Section, Tab, Tone, WindowAction,
};
use crate::game::fmt::{capital, icon};
use crate::game::world::{Ms, World};

pub(super) fn w(action: impl Into<WindowAction>) -> Run {
    Run::Window {
        action: action.into(),
    }
}

impl Act {
    pub(super) fn new(label: impl Into<String>, run: Run, style: ActStyle) -> Self {
        Self {
            label: label.into(),
            run,
            style,
            disabled: None,
            inputs: Vec::new(),
            confirm: None,
        }
    }

    /// Can't now, and why.
    pub(super) fn off(mut self, why: Option<impl Into<String>>) -> Self {
        self.disabled = why.map(Into::into);
        self
    }

    pub(super) fn with(mut self, input: Input) -> Self {
        self.inputs.push(input);
        self
    }

    /// Asked before it runs.
    pub(super) fn confirm(mut self, question: impl Into<String>) -> Self {
        self.confirm = Some(question.into());
        self
    }
}

pub(super) fn primary(label: &str, action: impl Into<WindowAction>) -> Act {
    Act::new(label, w(action), ActStyle::Primary)
}

pub(super) fn go(label: &str, action: impl Into<WindowAction>) -> Act {
    Act::new(label, w(action), ActStyle::Go)
}

pub(super) fn plain(label: &str, action: impl Into<WindowAction>) -> Act {
    Act::new(label, w(action), ActStyle::Plain)
}

pub(super) fn menu(label: &str, action: impl Into<WindowAction>) -> Act {
    Act::new(label, w(action), ActStyle::Menu)
}

/// A number input: `field` of the action, from `min`, at most `max`.
pub(super) fn number(
    field: &str,
    label: Option<&str>,
    value: i64,
    min: i64,
    max: Option<i64>,
) -> Input {
    Input {
        field: field.into(),
        label: label.map(Into::into),
        kind: InputKind::Number {
            value,
            min,
            max,
            step: 1,
            each: None,
            have: None,
        },
    }
}

pub(super) fn choice(
    field: &str,
    label: Option<&str>,
    value: &str,
    options: Vec<(String, String)>,
) -> Input {
    Input {
        field: field.into(),
        label: label.map(Into::into),
        kind: InputKind::Choice {
            value: value.into(),
            options,
        },
    }
}

pub(super) fn toggle(field: &str, label: &str, value: bool) -> Input {
    Input {
        field: field.into(),
        label: Some(label.into()),
        kind: InputKind::Toggle { value },
    }
}

impl Kpi {
    pub(super) fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: Some(value.into()),
            ..Self::default()
        }
    }

    pub(super) fn sub(mut self, sub: impl Into<String>) -> Self {
        self.sub = Some(sub.into());
        self
    }

    pub(super) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

impl Item {
    pub(super) fn new(key: impl ToString, title: impl Into<String>) -> Self {
        Self {
            key: key.to_string(),
            title: title.into(),
            ..Self::default()
        }
    }

    /// With the game's icon for an item.
    pub(super) fn of(mut self, loot: &str) -> Self {
        self.icon = Some(icon(loot));
        self
    }

    pub(super) fn sub(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub(super) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub(super) fn chip(mut self, text: impl Into<String>, tone: Tone) -> Self {
        self.chip = Some(chip(text, tone));
        self
    }

    pub(super) fn act(mut self, act: Act) -> Self {
        self.actions.push(act);
        self
    }

    pub(super) fn cells(mut self, cells: Vec<Cell>) -> Self {
        self.cells = cells;
        self
    }

    pub(super) fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }
}

impl Section {
    pub(super) fn new(title: &str, layout: Layout, items: Vec<Item>, empty: &str) -> Self {
        Self {
            title: title.into(),
            count: None,
            layout,
            items,
            empty: empty.into(),
            filter: false,
            folded: false,
            side: false,
            tabs: Vec::new(),
        }
    }

    pub(super) fn count(mut self, count: impl ToString) -> Self {
        self.count = Some(count.to_string());
        self
    }
}

impl Cell {
    pub(super) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub(super) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub(super) fn chip(mut self) -> Self {
        self.chip = true;
        self
    }

    pub(super) fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub(super) fn of(mut self, loot: &str) -> Self {
        self.icon = Some(icon(loot));
        self
    }
}

pub(super) fn chip(text: impl Into<String>, tone: Tone) -> Chip {
    Chip {
        text: text.into(),
        tone,
    }
}

pub(super) fn cards(columns: u8) -> Layout {
    Layout::Cards { columns }
}

pub(super) fn table(columns: &[(&str, bool)]) -> Layout {
    Layout::Table {
        columns: (columns.iter())
            .map(|(label, numeric)| Column {
                label: (*label).into(),
                numeric: *numeric,
            })
            .collect(),
    }
}

/// `have` of `need`: green once full, else as `tone`.
pub(super) fn fill(have: i64, need: i64, tone: Tone) -> Fill {
    Fill {
        have,
        need,
        tone: if need > 0 && have >= need {
            Tone::Ok
        } else {
            tone
        },
    }
}

/// A hull's fill: red under a quarter, amber under half.
pub(super) fn hull(have: i64, need: i64) -> Fill {
    let tone = match (have * 100).checked_div(need) {
        Some(p) if p < 25 => Tone::Bad,
        Some(p) if p < 50 => Tone::Warn,
        _ => Tone::Ok,
    };
    Fill { have, need, tone }
}

pub(super) fn gate_icon(id: impl std::fmt::Display) -> String {
    format!("gate/{id}")
}

pub(super) fn age(what: &str, at: Ms, now: Ms) -> Option<Age> {
    read_age(what, at as i64, now)
}

/// [`age`] of a time that may be before the clock started (restored after a restart).
pub(super) fn read_age(what: &str, at: i64, now: Ms) -> Option<Age> {
    Some(Age {
        what: what.into(),
        secs: (now as i64 - at).max(0) / 1000,
    })
}

/// Being read the first time: a skeleton of `kpis` key numbers and rows of `look`.
pub(super) fn loading(text: &str, kpis: u8, look: Look) -> PageState {
    PageState::Loading {
        text: text.into(),
        kpis,
        look,
    }
}

/// Nothing to show, and there won't be (not in a clan, no P.E.T.).
pub(super) fn empty(text: &str) -> PageState {
    PageState::Empty { text: text.into() }
}

pub(super) fn credits(world: &World) -> Money {
    Money {
        coin: Coin::Credits,
        amount: world.credits() as f64,
    }
}

pub(super) fn uridium(world: &World) -> Money {
    Money {
        coin: Coin::Uridium,
        amount: world.uridium() as f64,
    }
}

/// A coin by the game's name of it.
pub(super) fn coin(name: &str) -> Option<Coin> {
    match name.trim_start_matches("currency_") {
        "credits" | "credit" => Some(Coin::Credits),
        "uridium" => Some(Coin::Uridium),
        _ => None,
    }
}

/// Two letters for something without an icon.
pub(super) fn initials(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

/// What the inventory holds of an item, the hero's wallet for credits and uridium.
pub(super) fn have(world: &World, loot: &str) -> i64 {
    match loot {
        "currency_credits" => world.credits(),
        "currency_uridium" => world.uridium(),
        _ => world.amount(loot),
    }
}

/// Tabs for these groups, in their order, with All first.
pub(super) fn tabs_of<'a>(groups: impl IntoIterator<Item = &'a str>) -> Vec<Tab> {
    let mut seen: Vec<&str> = Vec::new();
    for g in groups {
        if !seen.contains(&g) {
            seen.push(g);
        }
    }
    let all = Tab {
        id: String::new(),
        label: "All".into(),
        on: true,
        act: None,
        switch: false,
    };
    std::iter::once(all)
        .chain(seen.into_iter().map(|g| Tab {
            id: g.into(),
            label: capital(g),
            on: false,
            act: None,
            switch: false,
        }))
        .collect()
}
