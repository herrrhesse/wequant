//! The versions a history job makes, one a piece (wq_data::backfill, wq_data::extend): of every run of the job, which
//! gives way to an update and is run again after it.

use std::time::Instant;

use wq_data::backfill::Added;

use super::build::{nothing, tenths};
use super::data::day_of;
use crate::Context;
use crate::models::{BuildResult, BuildStatus};

/// A version, and how many stocks it has that the one before did not.
#[derive(Clone, Debug)]
pub(crate) struct Segment {
    pub version: BuildResult,
    pub new: i64,
}

pub(super) struct Segments<'a> {
    context: &'a Context,
    /// When the piece that comes next began.
    since: Instant,
    made: Vec<Segment>,
}

impl Segments<'_> {
    /// Those of the job's runs before this one.
    pub fn begin(context: &Context) -> Segments<'_> {
        Segments {
            context,
            since: Instant::now(),
            made: context.progress.added(),
        }
    }

    pub fn add(&mut self, piece: Added) {
        let began = std::mem::replace(&mut self.since, Instant::now());
        let segment = Segment {
            new: piece.new as i64,
            version: BuildResult {
                version: Some(piece.version as i64),
                version_name: Some(piece.name),
                first: Some(day_of(piece.first)),
                last: Some(day_of(piece.last)),
                days: piece.days as i64,
                requests: piece.requests as i64,
                seconds: tenths(began.elapsed()),
                stocks: piece.stocks as i64,
                ..nothing(BuildStatus::Built)
            },
        };
        self.context.progress.add(segment.clone());
        self.made.push(segment);
    }

    /// How many stocks they brought, all together.
    pub fn brought(&self) -> i64 {
        self.made.iter().map(|segment| segment.new).sum()
    }

    pub fn versions(self) -> Vec<BuildResult> {
        self.made.into_iter().map(|segment| segment.version).collect()
    }
}
