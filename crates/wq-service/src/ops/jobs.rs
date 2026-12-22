//! jobs list (wequant/service/jobs.py) while the App runs no background jobs: none, as Python answers before the first.

use crate::Context;
use crate::models::{JobList, JobsListRequest};
use crate::operations::Answer;

/// Every job kept: none, since no operation the App has starts one.
pub fn jobs_list(_: JobsListRequest, _: &Context) -> Answer<JobList> {
    Ok(JobList {
        jobs: Vec::new(),
        limit: 1,
    })
}

#[cfg(test)]
mod tests {
    use crate::operations::listed;

    /// The operations that start a job, or do in one call what a job does with the data.
    const STARTERS: [&str; 7] = [
        "jobs_start",
        "data_update",
        "data_build",
        "data_backfill",
        "data_extend",
        "data_own_import",
        "data_relocate",
    ];

    /// Fails once one of them is ported: jobs_list must then list the jobs that run, and this test goes.
    #[test]
    fn the_fixed_answer_goes_with_the_first_operation_that_starts_a_job() {
        for name in STARTERS {
            let (_, ported) = listed().into_iter().find(|(n, _)| *n == name).expect("an operation");
            assert!(
                !ported,
                "{name} is ported, but jobs_list still answers that no job runs"
            );
        }
    }
}
