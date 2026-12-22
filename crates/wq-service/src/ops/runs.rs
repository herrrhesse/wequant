//! runs list (wequant/service/runs.py) while the App runs no backtest: none, as Python answers before the first.

use crate::Context;
use crate::models::{RunsListRequest, RunsPage};
use crate::operations::Answer;

/// The archived runs: none, since no operation the App has archives one.
pub fn runs_list(request: RunsListRequest, _: &Context) -> Answer<RunsPage> {
    Ok(RunsPage {
        total: 0,
        offset: request.offset,
        limit: request.limit,
        rows: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use crate::operations::listed;

    /// The operations that archive a run: a backtest, called or started as a job, and the import of a run.
    const ARCHIVERS: [&str; 3] = ["backtest", "jobs_start", "runs_import"];

    /// Fails once one of them is ported: runs_list must then list the archive, and this test goes.
    #[test]
    fn the_fixed_answer_goes_with_the_first_operation_that_archives_a_run() {
        for name in ARCHIVERS {
            let (_, ported) = listed().into_iter().find(|(n, _)| *n == name).expect("an operation");
            assert!(
                !ported,
                "{name} is ported, but runs_list still answers that there is no run"
            );
        }
    }
}
