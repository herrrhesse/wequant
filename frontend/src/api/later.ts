// What the desktop app does not offer for now.
import type { Operation } from "./operations.gen";

/** Operations the desktop app does without until its picks and backtests are done. What needs one is not shown there,
 * rather than shown to say that it cannot be done yet; the Python version has them all. Once the backend has one, its
 * name goes from here, and the pages show it again: later.spec.ts fails until then. Some have no place in the app's
 * pages at all yet: its versions are kept by their roles, and it settles data problems by itself.
 * Those soon to come (picks, backtests and their runs) are not here: they are shown, and say so. */
export const LATER: readonly Operation[] = ["data_own_check", "data_own_import", "data_export", "data_import", "data_resolve_approve", "data_resolve_reject"];
