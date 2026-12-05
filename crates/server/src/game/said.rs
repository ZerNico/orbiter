//! A line said once: logged only when it differs from the last one. A status shown as it's
//! set, and logged so.

/// The last line said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said(Option<String>);

impl Said {
    /// Logs `who: what` unless it's the last line said.
    pub fn say(&mut self, who: &str, what: &str) {
        if self.changed(what) {
            tracing::info!("{who}: {what}");
        }
    }

    /// As [`Said::say`], logged only if `log` (a feature's "Log status"); said either way.
    pub fn say_if(&mut self, log: bool, who: &str, what: &str) {
        if self.changed(what) && log {
            tracing::info!("{who}: {what}");
        }
    }

    /// Whether `what` differs from the last line said; it's the last from now.
    pub fn changed(&mut self, what: &str) -> bool {
        if self.0.as_deref() == Some(what) {
            return false;
        }
        self.0 = Some(what.to_owned());
        true
    }

    pub fn get(&self) -> Option<&str> {
        self.0.as_deref()
    }

    /// Nothing said yet: the next line is logged whatever it is.
    pub fn forget(&mut self) {
        self.0 = None;
    }
}

/// A status shown as it's set, logged once per change ([`Said`]).
#[derive(Debug, Default)]
pub struct Shown {
    pub now: Option<String>,
    said: Said,
}

impl Shown {
    /// Shown, and logged as `who: what` unless it's the last line said.
    pub fn show(&mut self, who: &str, what: impl Into<String>) {
        let what = what.into();
        self.said.say(who, &what);
        self.now = Some(what);
    }

    /// Logged as [`Shown::show`] does, not shown.
    pub fn say(&mut self, who: &str, what: &str) {
        self.said.say(who, what);
    }

    /// Nothing said yet: the next line is logged whatever it is.
    pub fn forget(&mut self) {
        self.said.forget();
    }
}
