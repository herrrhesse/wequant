//! The way to BaoStock, gone once and part by part, for a user who wants to know where it ends.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::client::Session;
use crate::config::Config;
use crate::connection::Making;
use crate::error::{Error, Result};
use crate::query::Query;

/// A part of the way, each after the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The server's name is looked up.
    Name,
    /// It takes a connection.
    Port,
    Login,
    /// It answers a small request.
    Request,
}

/// What came of a part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub part: Part,
    pub time: Duration,
    /// Why the way ends here.
    pub error: Option<Error>,
}

/// Goes the way to the config's server, each part tried once: the steps up to the one that fails, or all four. day is
/// one BaoStock's calendar has. An error where something else than BaoStock is wrong, or the user stops it.
///
/// What BaoStock is spared holds here too: where it may not be sent a login now, that is the step that fails.
pub fn check(config: Config, day: &str) -> Result<Vec<Step>> {
    let mut session = Session::closed(config)?;
    let mut steps = Vec::new();
    match go(&mut session, day, &mut steps) {
        Err(error) if error.trouble().is_none() => Err(error),
        _ => Ok(steps),
    }
}

fn go(session: &mut Session, day: &str, steps: &mut Vec<Step>) -> Result<()> {
    let mut gone = |part, time, error: Option<&Error>| {
        let error = error.cloned();
        steps.push(Step { part, time, error });
    };
    let allowed = session.may_log_in(); // it may wait some seconds, which are no part's

    let (making, began) = (Arc::new(Making::default()), Instant::now());
    let made = session.connect(&making);
    let (took, error) = (began.elapsed(), made.as_ref().err());
    let Some(looked_up) = making.looked_up() else {
        gone(Part::Name, took, error);
        return made.map(drop);
    };
    gone(Part::Name, looked_up, None);
    gone(Part::Port, took.saturating_sub(looked_up), error);
    let connection = made?;

    let began = Instant::now();
    let logged_in = allowed.and_then(|()| session.log_in(connection));
    gone(Part::Login, began.elapsed(), logged_in.as_ref().err());
    logged_in?;

    let began = Instant::now();
    let answer = session.attempt(&Query::trade_dates(day, day)).result;
    let answered = answer.and_then(|days| match days.rows.is_empty() {
        true => Err(Error::protocol("no such day in the calendar")),
        false => Ok(()),
    });
    gone(Part::Request, began.elapsed(), answered.as_ref().err());
    answered
}
