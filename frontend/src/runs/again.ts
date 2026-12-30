// A backtest with the settings of an earlier run, on the data there is now.
import type { BacktestRequest, RunDetail } from "../api/types.gen";

/** What such a run asks for: the strategy as it was then, by its saved version where there is one, so that the page can
 * say its name; all else that a run is made with; and the run's own name, where it has one. */
export function sameSettings(run: RunDetail): BacktestRequest {
  const saved = run.saved_as[0];
  const strategy = saved ? { saved: { id: saved.id, n: saved.n } } : { strategy: run.strategy };
  return { ...strategy, start: run.start, end: run.end, cash: run.cash, execution: run.execution, data: run.data, benchmark: run.benchmark, metrics: run.metrics_spec, save: true, ...(run.name ? { name: run.name } : {}) };
}
