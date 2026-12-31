//! Whether BaoStock can be used from this computer, looked at once when the user asks: the way there part by part, and
//! what the user does where it ends. No other server is asked anything.

use std::thread;
use std::time::{Duration, Instant};

use wq_data::update::today;
use wq_source::{Config, Error, Part, Pause, Step, check};
use wq_store::date::iso;

use super::source::{source, wrong};
use super::update::{DEVELOPMENT, now, refused};
use crate::events;
use crate::jobs::{closing, job_info};
use crate::models::{ErrorBody, SourceCheck, SourceCheckRequest, SourcePart, SourceStep};
use crate::operations::Answer;
use crate::types::Exit;
use crate::{Context, auto_update};

/// How long each part may take: a download waits longer, but an answer that slow is of no use.
const PATIENCE: Duration = Duration::from_secs(20);
/// How often a wait for BaoStock looks whether WeQuant closes.
const LOOK: Duration = Duration::from_millis(200);

/// Look how far the way to BaoStock leads: its name, its port, a login and a small request, up to the first that fails.
/// While a job is there nothing is asked, since BaoStock takes one connection at a time: the job says how it goes.
pub fn source_check(_: SourceCheckRequest, context: &Context) -> Answer<SourceCheck> {
    let Some(queue) = context.jobs.clone() else {
        return looked(context, || false); // a caller without jobs, for one answer (wq op)
    };
    let between = match queue.between_jobs(busy) {
        Ok(between) => between,
        Err(refusal) => {
            let unfinished = queue.list().map_or_else(|_| Vec::new(), |(unfinished, _)| unfinished);
            let job = unfinished.first().ok_or(refusal)?;
            return Ok(SourceCheck {
                steps: vec![],
                busy: Some(job_info(job)),
            });
        }
    };
    let found = looked(context, move || queue.is_closed());
    drop(between);
    found
}

fn looked(context: &Context, closes: impl Fn() -> bool + Send + Sync + 'static) -> Answer<SourceCheck> {
    let (source, _alone) = source(context)?;
    let config = Config {
        timeout: PATIENCE,
        pause: Pause::new(move |time| waited(time, &closes)),
        ..source
    };
    let steps = check(config, &iso(today(now(context)))).map_err(refusal)?;
    let wrong = steps.iter().find_map(|step| step.error.as_ref());
    if wrong.is_none() {
        auto_update::answered(context);
    }
    events::log(&match wrong {
        Some(error) => format!("检查连接：{error}"),
        None => "检查连接：BaoStock 能用".into(),
    });
    Ok(SourceCheck {
        steps: steps.iter().map(answered).collect(),
        busy: None,
    })
}

/// Whether so long went by before WeQuant closed.
fn waited(time: Duration, closes: &impl Fn() -> bool) -> bool {
    let end = Instant::now() + time;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if closes() || left.is_zero() {
            return left.is_zero();
        }
        thread::sleep(left.min(LOOK));
    }
}

fn answered(step: &Step) -> SourceStep {
    let wrong = step.error.as_ref().and_then(wrong);
    let (kind, hint) = wrong.unzip();
    SourceStep {
        step: match step.part {
            Part::Name => SourcePart::Name,
            Part::Port => SourcePart::Port,
            Part::Login => SourcePart::Login,
            Part::Request => SourcePart::Request,
        },
        ok: step.error.is_none(),
        seconds: step.time.as_secs_f64(),
        kind,
        number: step.error.as_ref().and_then(Error::code).map(String::from),
        hint,
    }
}

/// The refusal while another WeQuant, or a list of stocks being asked for, uses BaoStock.
fn busy() -> ErrorBody {
    refused(
        Exit::Locked,
        "store_busy",
        "BaoStock is in use".into(),
        "WeQuant 正在从 BaoStock 取别的东西，它一次只能连一个：请过一会儿再检查".into(),
    )
}

/// What is no answer about BaoStock.
fn refusal(error: Error) -> ErrorBody {
    let message = format!("BaoStock was not looked at: {error}");
    match error {
        Error::Refused { .. } => refused(Exit::Unreachable, "source_missing", message, DEVELOPMENT.into()),
        Error::Stopped => closing(),
        _ => ErrorBody::new(Exit::Internal, message, vec![], true),
    }
}
