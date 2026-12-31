//! How far a long job is (wequant.data.pace and update.Progress): each stage's part of the whole by its expected
//! seconds, spread anew as the work ahead becomes known, and the seconds left at the pace so far.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::Watch;

/// Seconds before any time left is told: the first requests say too little about the pace.
const MIN_ELAPSED: f64 = 15.0;
/// The share done before any time left is told.
const MIN_DONE: f64 = 0.02;

/// Where a job is: a stage (a code of labels.job_stages), the share of the whole done and the stage's params, with
/// eta_seconds among them.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub stage: &'static str,
    pub fraction: f64,
    pub params: Map<String, Value>,
}

/// A stage and the seconds it is expected to take.
pub type Expected = (&'static str, f64);

pub struct Pace {
    watch: Arc<dyn Watch>,
    began: Instant,
    /// The share done never goes back.
    done: f64,
    /// The share of it that took no request, and so no time to speak of.
    kept: f64,
    costs: bool,
    /// Each stage ahead with where it starts and its width, of the whole.
    parts: Vec<(&'static str, f64, f64)>,
    /// What every stage's params say too.
    about: Map<String, Value>,
    /// The step reported last.
    last: Option<Step>,
}

impl Pace {
    pub fn new(watch: Arc<dyn Watch>) -> Pace {
        Pace {
            watch,
            began: Instant::now(),
            done: 0.0,
            kept: 0.0,
            costs: true,
            parts: Vec::new(),
            about: Map::new(),
            last: None,
        }
    }

    /// Spread what is left among the stages ahead.
    pub fn plan(&mut self, ahead: &[Expected]) {
        self.parts = shares(ahead, self.done);
    }

    /// Whether what is done from here on takes a request each time; the answers downloaded before say nothing of the
    /// pace.
    pub fn costs(&mut self, costs: bool) {
        self.costs = costs;
    }

    /// From here on every stage's params say this too.
    pub fn about(&mut self, params: Value) {
        self.about = object(params);
    }

    pub fn done(&self) -> f64 {
        self.done
    }

    /// The job is at a stage, part of it done; params is the object its sentence is filled from.
    pub fn at(&mut self, stage: &'static str, part: f64, params: Value) {
        let found = self.parts.iter().find(|(name, ..)| *name == stage);
        let reached = found.map_or(0.0, |(_, start, width)| start + width * part.clamp(0.0, 1.0));
        let done = self.done.max(reached).min(1.0);
        if !self.costs {
            self.kept += done - self.done;
        }
        self.done = done;
        let mut params = object(params);
        let left = seconds_left(self.done, self.kept, self.began.elapsed().as_secs_f64());
        params.extend(self.about.clone());
        params.insert("eta_seconds".into(), json!(left));
        let step = Step {
            stage,
            fraction: self.done,
            params,
        };
        self.last = Some(step.clone());
        self.watch.report(step);
    }

    /// So long nothing could be done: it says nothing of the pace.
    pub fn waited(&mut self, time: Duration) {
        self.began += time;
    }

    /// The job goes on where it was when it began to wait.
    pub fn again(&self) {
        if let Some(step) = &self.last {
            self.watch.report(step.clone());
        }
    }
}

fn object(params: Value) -> Map<String, Value> {
    match params {
        Value::Object(params) => params,
        _ => panic!("a stage's params are an object"),
    }
}

/// The whole from start to 1 split among the stages in order.
fn shares(ahead: &[Expected], start: f64) -> Vec<(&'static str, f64, f64)> {
    let total: f64 = ahead.iter().map(|(_, seconds)| seconds).sum();
    let mut at = start;
    let part = |&(stage, seconds): &Expected| {
        let width = if total > 0.0 {
            (1.0 - start) * seconds / total
        } else {
            0.0
        };
        at += width;
        (stage, at - width, width)
    };
    ahead.iter().map(part).collect()
}

/// At the pace of the share done less the one kept from before; None while that is too little, or too little time has
/// passed, to tell.
fn seconds_left(done: f64, kept: f64, elapsed: f64) -> Option<u64> {
    let now = done - kept;
    (elapsed >= MIN_ELAPSED && now >= MIN_DONE).then(|| (elapsed * (1.0 - done) / now).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_is_split_by_the_seconds_each_stage_is_expected_to_take() {
        let halves = shares(&[("a", 30.0), ("b", 0.0), ("c", 10.0)], 0.2);
        let expected = [("a", 0.2, 0.6), ("b", 0.8, 0.0), ("c", 0.8, 0.2)];
        for ((stage, start, width), (name, from, wide)) in halves.into_iter().zip(expected) {
            assert_eq!(stage, name);
            assert!(
                (start - from).abs() < 1e-12 && (width - wide).abs() < 1e-12,
                "{stage}: {start} {width}"
            );
        }
        assert_eq!(shares(&[("a", 0.0)], 0.5), [("a", 0.5, 0.0)], "nothing expected");
    }

    #[test]
    fn the_time_left_is_told_at_the_pace_so_far_once_there_is_one() {
        assert_eq!(seconds_left(0.25, 0.0, 60.0), Some(180));
        assert_eq!(seconds_left(1.0, 0.0, 60.0), Some(0));
        assert_eq!(seconds_left(0.25, 0.0, 14.0), None);
        assert_eq!(seconds_left(0.01, 0.0, 60.0), None);
        assert_eq!(seconds_left(0.75, 0.5, 60.0), Some(60), "half was there before");
        assert_eq!(seconds_left(0.75, 0.74, 60.0), None);
    }
}
