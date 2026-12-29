//! What only the App has beside the Python version's contract, each item with why. All the rest is the Python
//! version's byte for byte: tests/schema.rs holds the schema without these items to the snapshot, tests/validation.rs
//! the labels answer, and both check that Python has none of them. frontend/contract/app-models.schema.json is the
//! schema of the App's own operations, for the frontend.

use std::collections::BTreeSet;

use indexmap::IndexMap;

use crate::json::{JsonValue, Object};
use crate::models::ServiceSchema;

/// Operations only the App has.
pub const OPERATIONS: &[(&str, &str)] = &[
    (
        "folder_check",
        "what a folder holds before it becomes the data root: the App picks folders with the system's dialog, not \
         fs_list",
    ),
    (
        "data_versions",
        "the App keeps versions by their roles, not a number of them: which one each role has, also where the version \
         in use does not read, which data_status refuses",
    ),
    (
        "data_version_change",
        "going back to a kept version, and which one is reliable or has problems. Python's data_use_version and \
         data_pin_version, a version to read beside the current one and a version to keep, are not the App's",
    ),
];

/// Error codes only the App gives.
pub const ERROR_CODES: &[(&str, &str)] = &[
    (
        "python_data_root",
        "the App cannot read the Python version's data (folder_check, data_use_home)",
    ),
    (
        "inside_app_folder",
        "an uninstall, an update or a cleanup may delete the App's own folders (folder_check, data_use_home)",
    ),
    (
        "home_is_given",
        "data_relocate of a data root that an argument or the environment names: Python uses the new place until it is \
         closed, and the next start finds the old one again; the App refuses and leaves the data where it is",
    ),
    (
        "not_a_setting",
        "settings_update with keep_versions, which Python sets: the App keeps versions by their roles, not a number of \
         them, and changes nothing",
    ),
    (
        "versions_changed",
        "data_version_change asked for with a list of versions that is no longer so",
    ),
    (
        "change_not_possible",
        "data_version_change of a version that cannot be changed so: marking the one in use as having problems, or \
         clearing the App's own choice of a reliable one",
    ),
    (
        "job_result_unreadable",
        "jobs_result of a job done before WeQuant was opened, whose result file does not read (DIFFERENT_ANSWERS, \
         INTERNAL)",
    ),
    (
        "saved_by_newer",
        "a run's record, a saved strategy or a stock pool that a newer WeQuant wrote (the unreadable of the lists, and \
         all that open, change or export one): it is sound and reads once the App is updated, so a page must tell it \
         from a damaged one, which its user may want to delete. Python fails on such a strategy and pool \
         (DIFFERENT_ANSWERS, INTERNAL and bad_file)",
    ),
    (
        "run_outdated",
        "runs_rerun of a run whose rules have changed since (RunRow's outdated): Python runs it again and shows what \
         differs",
    ),
];

/// Warnings only the App gives.
pub const WARNINGS: &[(&str, &str)] = &[
    (
        "version_unreadable",
        "a saved strategy's version file that does not read fails Python (INTERNAL); the App leaves that version out \
         and says which (wq_service::library)",
    ),
    (
        "meta_unreadable",
        "a saved strategy's meta.json the system does not let be read (no permission, open in another program) fails \
         Python (INTERNAL); the App reads the versions from their files and says why, never that it is damaged",
    ),
    (
        "pool_unreadable",
        "a strategy's stock pool whose file is damaged, a newer WeQuant's or not let be read fails Python (INTERNAL); \
         the App says why it cannot compare the list with it, never that the pool is gone (wq_service::pools)",
    ),
    (
        "fees_unknown",
        "runs_show of a run whose record has no fee rules, as Python ran it by another rule table than the export's: \
         Python shows the rules it has now as those of the run, the App none (fees is empty) and says so",
    ),
    (
        "run_replaced",
        "a backtest that is archived with other results: Python fails, the App replaces that run and says what is \
         different (wq_service::runs::Record::differs_from)",
    ),
];

/// What only the App's merge does with a row, a value or a list, as data_issues' action.
pub const ISSUE_ACTIONS: &[(&str, &str)] = &[
    (
        "value_dropped",
        "Python's merge stops at a turnover rate that does not read; the App leaves it empty and imports the bar",
    ),
    (
        "stored_kept",
        "Python's merge stops at factors, names or dates that do not read; the App keeps those it has",
    ),
    (
        "spans_kept",
        "Python's merge stops at a member list whose date does not read; with an empty one it goes on without members \
         for those days and says nothing. The App does without the list and keeps the one before",
    ),
];

/// Why only the App leaves a run's metric out.
pub const METRIC_REASONS: &[(&str, &str)] = &[(
    "too_large",
    "a metric no float holds, such as the annual return of a day of +10% at 10,000 periods a year, fails Python's \
     whole backtest: the App leaves that one out and gives the others",
)];

/// Version reasons only the App writes.
pub const VERSION_REASONS: &[(&str, &str)] = &[
    (
        "refill",
        "only the App fills a version's empty cells from the raw layer",
    ),
    (
        "rederive",
        "only the App recomputes the derived data with the overrides file",
    ),
    (
        "pipeline_export",
        "only the exporter writes it, for the App's version made from one of the Python version's (tools/app_export)",
    ),
];

/// Stages of a job only the App has.
pub const JOB_STAGES: &[(&str, &str)] = &[
    (
        "giving_way",
        "history that is being added stops for a data update and goes on after it (DIFFERENT_ANSWERS, \
         history_backfill)",
    ),
    (
        "relocate_compare",
        "data_relocate reads back what it copied, which takes as long as the copy; Python compares the sizes at once",
    ),
];

/// Label entries the App words otherwise: the table, Python's entry in it and why.
pub const LABELS: &[(&str, &str, &str)] = &[
    (
        "error_codes",
        r#"{"code":"no_job_queue","label":"没有任务队列","help":"后台任务只在 wequant serve 里运行"}"#,
        "no user of the App knows wequant serve",
    ),
    (
        "job_stages",
        r#"{"code":"crashed","label":"进程退出","template":"任务进程意外退出（退出码 {exit_code}）","params":["exit_code"]}"#,
        "the App runs a job on a thread, which has no exit code",
    ),
    (
        "job_stages",
        r#"{"code":"interrupted","label":"服务停止","template":"wequant serve 停止时任务还没有完成","params":[]}"#,
        "the App says that WeQuant was closed, and of a kind that goes on when started again that it can (more)",
    ),
    (
        "job_stages",
        r#"{"code":"relocate_switch","label":"切换目录","template":"复制完成并核对无误，正在改用新的数据目录","params":[]}"#,
        "what is saved in the App waits for the switch, and a folder that only gets another name was not copied",
    ),
];

/// Fields only the App's models have, by model and field with why. An answer leaves out an empty one, so it is
/// Python's then; a build's estimate always has some of its own. A request without them is Python's.
pub const FIELDS: &[(&str, &str, &str)] = &[
    (
        "DataStatus",
        "unreadable_versions",
        "a kept version whose record does not read fails Python (INTERNAL), whichever version is asked for: the App \
         answers for the version asked for and names each such version, which versions and version_list leave out",
    ),
    (
        "DataStatus",
        "rolled_back_from",
        "Python's current version is always the newest: the App says that the data are those of an older version \
         the user went back to, and which was in use before",
    ),
    (
        "Delistings",
        "overrides_pending",
        "Python classifies by overrides/delisting.toml as it is now, whichever version is asked for: the App answers \
         with the kinds the version was made with, as a backtest on it uses them (overrides: it was made with such a \
         file), and says when the current version's file has changed since, or does not read",
    ),
    (
        "StrategyList",
        "unreadable",
        "a saved strategy that cannot be opened (hash_mismatch, bad_file) fails Python's whole list (INTERNAL): the App \
         lists the others and names it, archived or not",
    ),
    (
        "PoolList",
        "unreadable",
        "a stock pool's file that cannot be opened (bad_file, no_access, file_in_use) fails Python's whole list \
         (INTERNAL), and one named as no pool is (bad_name), such as a copy a file manager made, Python lists by the \
         id in it, a second time: the App lists the others and names both",
    ),
    (
        "StrategyVersions",
        "unreadable",
        "Python says nothing of a version meta.json lists whose file does not read, and fails on one it does not list \
         (INTERNAL): the App names both, as strategy_show refuses them. A version changed by hand is none of them, as \
         its file reads: both refuse it in the same words",
    ),
    (
        "StrategyInfo",
        "meta_unreadable",
        "a meta.json the system does not let be read fails Python's whole list (INTERNAL): the App lists the strategy \
         by its id, archived or not, and says why its name is missing",
    ),
    (
        "StrategyVersions",
        "meta_unreadable",
        "a meta.json the system does not let be read fails Python (INTERNAL): the App lists the versions from their \
         files and says why their notes and the strategy's name are missing",
    ),
    (
        "RunsPage",
        "unreadable",
        "a run that does not read fails Python's whole list (INTERNAL): the App lists the others and names it, as \
         runs_show refuses it; total does not count it",
    ),
    (
        "RunRow",
        "from_python",
        "a run converted from the Python version, which has only its own",
    ),
    (
        "RunRow",
        "outdated",
        "Python runs a run again whatever rules it was computed by, and shows what differs: the App says that they \
         have changed since, and does not offer to (rerunnable is false)",
    ),
    ("RunDetail", "from_python", "as RunRow's"),
    ("RunDetail", "outdated", "as RunRow's"),
    (
        "SettingsOut",
        "problem_hints",
        "Python says what is wrong in settings.json in English only (problems): the App says each in Chinese too",
    ),
    (
        "JobInfo",
        "home",
        "the data root a job works on: the App's list has the unfinished jobs of every data root, for a page to tell \
         apart; Python's queue keeps those of the data root in use alone",
    ),
    (
        "JobInfo",
        "cancellable",
        "Python stops a job anywhere: a cancel does nothing while the App writes a version or takes another place of \
         the data into use, and a page offers none then",
    ),
    (
        "Relocated",
        "left_files",
        "Python names the files a move left at the old place (left_behind) and not why: some are at the new one too, \
         others were changed since, and only the first may go unseen",
    ),
    (
        "StorageUsage",
        "folder",
        "Python counts what the versions read: the App says how much data_relocate takes along, the downloads included",
    ),
    (
        "StorageUsage",
        "runs_kept",
        "Python cleans up by the defaults while settings.json does not say which runs are to stay; the App removes \
         none then, and says why",
    ),
    (
        "BuildResult",
        "text",
        "what a page says of a build besides its status: listed stocks BaoStock has no data of, the days since that \
         are not added and why, the build before that was completed instead, downloads that were not used, a stock \
         pool that was not saved. Python says nothing of the first, and fails where one is of the Beijing exchange \
         (DIFFERENT_ANSWERS); it has none of the others",
    ),
    (
        "ExtendResult",
        "text",
        "as BuildResult's: listed stocks BaoStock has no data of, a stock pool that was not saved, and that the \
         versions only made the scope wider",
    ),
    (
        "ExtendEstimate",
        "bytes",
        "as BuildEstimate's: how much more of the disk the data takes with the stocks added, which may be gigabytes",
    ),
    (
        "BuildEstimateRequest",
        "home",
        "Python estimates for the data root in use: the setup estimates before the folder picked is the data root, and \
         what one build downloaded is no other's",
    ),
    (
        "BuildEstimate",
        "bytes",
        "Python does not say how much of the disk a build takes; the setup warns with it where less is free. In the App's \
         format, so never in Python's answer",
    ),
    (
        "BuildEstimate",
        "history_bytes",
        "as bytes, for the earlier years a backfill adds: the request does not say whether one follows the build",
    ),
    (
        "BuildEstimate",
        "history_seconds",
        "as history_bytes: seconds is of the build alone, and the setup says how long the earlier years take after it",
    ),
    (
        "ScopeStatus",
        "no_earlier",
        "Python says that no earlier history can be had only where an index's first member list is reached \
         (backfill_floor): the page of a list of stocks that were all listed later, or of data that goes back to 2000, \
         would go on offering it",
    ),
];

/// Fields of the Python version's models that are null in the App's answers, and never in Python's, by model and field
/// with why: in the App's schema their type takes null.
pub const NULLABLE: &[(&str, &str, &str)] = &[
    (
        "SettingsOut",
        "keep_versions",
        "the App keeps the current, previous, candidate and reliable version (wq_store::roles): no number to set",
    ),
    ("StorageUsage", "keep_versions", "as settings_show's"),
];

/// Fields the App answers with another value than Python does for the same data, by operation and field with why.
/// The rest of such an answer is Python's byte for byte.
pub const DIFFERENT_FIELDS: &[(&str, &str, &str)] = &[
    (
        "data_status",
        "update_due",
        "estimated by the weekdays where the trading calendar is missing or ends before today: Python answers null \
         without one and false after its last day, but an update is what brings the App a calendar, and the page \
         offers one only where this is true. True, too, where the calendar does not read, which an update writes anew, \
         and while the history of new index members is not finished: the next update goes on with it, Python's never \
         does",
    ),
    (
        "data_status",
        "limit_check_current",
        "the App computes and checks the price limits as it writes a version, so it compares the rules and the limit \
         format the version records with its own; Python compares the inputs of a check run by itself",
    ),
    (
        "data_status",
        "tables",
        "empty: an App version holds grids and lists, not Python's tables",
    ),
    (
        "data_status",
        "meta",
        "what an App version records of its making: source and derived, not Python's manifest keys",
    ),
    (
        "settings_show",
        "keep_versions",
        "null: the App keeps versions by their roles, no number to set (NULLABLE). The setting stays in settings.json as \
         the Python version left it, and settings_update and runs_pin answer the same",
    ),
    (
        "settings_show",
        "version_in_use",
        "null: the App has no version in use but the current one yet; the setting stays in settings.json",
    ),
    (
        "settings_show",
        "pinned_versions",
        "empty: the App has no pinned version yet; the setting stays in settings.json",
    ),
    (
        "data_build_estimate",
        "already",
        "the stocks a build asked for now would not download again: of its own days, and files the App reads. Python \
         counts the history files of its stopped builds whatever days they are for, though a build of other years or \
         on a later day fetches them again",
    ),
    (
        "data_build_estimate",
        "requests",
        "as already; the factors and the indexes' lists that are there are left out too",
    ),
    ("data_build_estimate", "seconds", "as requests"),
    (
        "storage_usage",
        "current",
        "bytes of the App's files, which hold the same data in another format",
    ),
    (
        "storage_usage",
        "versions",
        "bytes of the App's files; a version no longer kept that is still read counts here, not as free",
    ),
    ("storage_usage", "cache", "0: the App keeps no panels on disk"),
    ("storage_usage", "free_cache", "0, as cache"),
    (
        "storage_usage",
        "runs",
        "bytes of the App's records, one file a run in another format; those that do not read count too",
    ),
    ("storage_usage", "free_runs", "bytes of the App's records, as runs"),
    (
        "storage_usage",
        "keep_versions",
        "null: the App keeps versions by their roles, no number to set (NULLABLE)",
    ),
    (
        "storage_usage",
        "free_versions",
        "what a clean-up of the App's removes: files no kept or still-read version needs, half-written files, and the \
         check records and reader files of versions gone",
    ),
    (
        "storage_usage",
        "free",
        "the App's free_versions and free_runs: it keeps no panels on disk",
    ),
    ("storage_cleanup", "before", "as storage_usage's fields"),
    ("storage_cleanup", "after", "as storage_usage's fields"),
    (
        "runs_delete",
        "bytes",
        "of the App's one file; Python's are several, in another format",
    ),
    (
        "runs_export",
        "bytes",
        "the App's file is the record itself, Python's a zip of several files and the strategy",
    ),
];

/// Answers the App gives where the Python version answers otherwise, each by its error code with why; by the exit
/// INTERNAL where Python fails and the App has a result.
pub const DIFFERENT_ANSWERS: &[(&str, &str)] = &[
    (
        "unknown_run",
        "runs pin of a run that is deleted, by a clean-up say, while the settings' lock is waited for: Python pins it \
         and answers as if it were kept; the App looks again under the lock, and leaves the settings as they are",
    ),
    (
        "not_a_choice",
        "a number of years beyond 64 bits (2**63) in data build, data build-estimate and setup save: Python cannot \
         read the integer (wrong_type); the App says that the choices are 1, 3 and 5, as for any other wrong number",
    ),
    (
        "not_json",
        "a body nesting deeper than 500 levels (wq_service::pyjson::MAX_DEPTH): json.loads reads 9,996 levels and \
         fails past them with a plain-text 500; the App refuses past 500 so that reading, checking and dropping a \
         request stay well within a 2 MB stack",
    ),
    (
        "too_deep",
        "formula text nesting a few hundred levels of parentheses, calls and signs (330 to 495, by their shape) fails \
         Python's recursion (INTERNAL): the App reads 500 levels and refuses deeper ones (wq_core::formula::MAX_NESTING). \
         A strategy form whose formula nests that deep (a chain of 3,000 additions, say) fails Strategy.from_form the \
         same way; the App refuses it with too_deep at the formula. \
         A formula whose tree is 256 levels deep (about 100 on Windows) fails Python building formula check's answer, \
         as pydantic validates its tree, a JsonValue, no deeper (INTERNAL): the App answers the check. Strategy \
         code-check and import-preview of such formula texts and trees are the same. A form nesting \
         deeper than 9,996 levels (about 3,000 on Windows) fails expr check's json.loads (INTERNAL): the App reads on \
         and answers as from_form refuses it",
    ),
    (
        "needs_series",
        "formula check of a formula with an unused line whose value is a quoted name that is no finite number ('abc', \
         'inf'): Python's FormulaVariable takes the value as a float, so pydantic reads the text as a number and fails \
         (INTERNAL); the App refuses the line as Python refuses the name used (a quoted name 'abc' cannot be computed \
         with), at the quoted name",
    ),
    (
        "bad_constant",
        "formula check of a formula with an unused constant line that is not finite (1e999, 1e308*10, 1e999-1e999): \
         Python's FormulaVariable refuses inf and nan (INTERNAL); the App refuses the line at its constant (A must be a \
         finite number, not inf). An integer beyond any float (10**400) in a form given to formula format: Python \
         answers with an error of that form; the App refuses the request at the integer in it (a constant must be a \
         finite number, not 1000…)",
    ),
    (
        "needs_integer",
        "formula format of a form with an int beyond u64 where an integer belongs (10**30): the App reads a JsonValue \
         field's number as serde_json holds it, such an int as a float, so the form's error is needs_integer (must be an \
         integer constant, not 1e+30) where Python's is out_of_range (must be at most 4611686018427387904, not \
         1000000000000000000000000000000); both answer the request with exit 0",
    ),
    (
        "unknown_key",
        "a formula object in a strategy form ({text, period, tree}) with more than one key it does not have: Python names \
         one of them, picked by a set's order, which varies with PYTHONHASHSEED; the App always names the first in the \
         form. With one unknown key both name it",
    ),
    (
        "out_of_range",
        "an execution whose commission rate has more than 18 decimal places, whose slippage has more than 14 (in \
         basis points) or whose minimum commission is more than 1e12 yuan: Python computes costs with unbounded \
         fractions and takes it (a rate of 1e-300 is 1/10^300); the App computes with 64-bit amounts in 厘 and 128-bit \
         products and refuses it at execution.<field> (wq_core::account::execution). The backtest form sends 12 \
         significant digits, so every rate of 1e-7 or more and every slippage of 0.001 basis points or more is taken",
    ),
    (
        "out_of_range",
        "a backtest whose initial cash is more than 1e12 yuan: Python counts money with unbounded integers and takes it; \
         the App counts it in 64-bit 厘 and refuses it at cash, after every check of Python's. The room above the limit \
         is for the run: one whose money still grows beyond 9.2e15 yuan fails and says so \
         (wq_core::account::AccountError::Overflow), where Python goes on",
    ),
    (
        "out_of_range",
        "an integer beyond 64 bits (2**63) in any field of a request, or in a strategy Python saved with one: Python \
         has no such limit and takes it, or looks for a version of that number and refuses with another name and exit \
         code (unknown_version, version_not_kept, exit 3); the App refuses it at that field with exit 2, before it \
         checks the strategy as a whole. Where Python's own bounds refuse the integer, the App answers the same; a \
         version number that fits 64 bits and is not there gets Python's answer. Strategy code-check and \
         import-preview say so at the integer in the text. A run of such a strategy is listed, reported and compared \
         as any other; only runs_show, whose answer has the strategy in it, refuses it so. A strategy with a version \
         file numbered 2**63 - 1 takes no new version (no later number fits 64 bits)",
    ),
    (
        "exists",
        "strategy export and runs export to a path that is a folder fail Python (INTERNAL): the App refuses it with \
         exists at path, asking for a file name after it",
    ),
    (
        "bad_name",
        "strategy export and runs export to a file name the system does not take (too long, empty, with characters it \
         forbids) fail Python (INTERNAL), or on Windows write elsewhere (a:b into a stream of a, NUL nowhere): the App \
         refuses it with bad_name at path. So it does, on Windows, with a data folder of such a name in its path \
         before anything is made (data use-home and folder_check at path, setup save at its field, every other \
         operation as USAGE), where Python fails (INTERNAL) or uses another place; setup status then says that the \
         setup is needed",
    ),
    (
        "no_directory",
        "strategy save, archive, import and export, runs import and export into a folder that is missing and cannot be \
         made (a file in its way, a drive that is gone) fail Python (INTERNAL): the App names the file with \
         no_directory, at path for an export",
    ),
    (
        "no_access",
        "strategy save, archive, import and export into a folder the user may not write to fail Python (INTERNAL): the \
         App names the file with no_access, at path for an export. So does all that reads a strategy whose folder the \
         user may not list: the App refuses it at its id, never as a strategy that is not there, and strategy_list \
         names it (unreadable). While the folder of them all is not listed, strategy_list and strategy import are \
         refused, and validate, code-check and import-preview answer without saved_as. A meta.json the user may not \
         read may be whole: strategy save, archive and export are refused and write nothing, while the operations that \
         show the strategy read its version files (meta_unreadable). A stock pool's file the user may not read or \
         delete, and a pools folder that is not listed or not written to, are refused the same way: nothing is \
         changed, and pools_list says which file (unreadable). A settings.json the user may not read is refused so by \
         settings show, settings update, storage usage, storage cleanup, runs list and runs show, where \
         Python says that another program has it open (file_in_use)",
    ),
    (
        "store_busy",
        "settings update, runs pin and a storage cleanup that removes runs while another program changes the settings, \
         and storage cleanup while one writes the data, fail Python (INTERNAL, StoreLocked): the App refuses with \
         LOCKED, and nothing is changed or deleted",
    ),
    (
        "store_busy",
        "while data_relocate puts the last files in place, what is saved in the App waits up to 10 seconds, then is \
         refused with LOCKED; Python saves into the old folder. While a data_relocate job waits to start, data \
         use-home is refused so too; Python uses the other folder, and the job then moves that one",
    ),
    (
        "relocate_copy",
        "data_relocate: Python compares the sizes of what it copied and the manifest, the App the contents. A \
         strategy, a stock pool or a setting that is saved while the data is copied stays behind in Python, and a \
         move deletes it with the old file; the App takes it along, and deletes no old file that changed since \
         (left_behind). A move into an empty folder is a copy in Python; the App renames the folder. Closed \
         meanwhile, Python takes the copy back; the App keeps it and goes on another time. Cut short by a power \
         cut, Python leaves a folder it refuses from then on (not_empty); the App knows it by its mark and goes on. \
         An unfinished first build is put elsewhere as it is (Python: no_store), and so is data whose manifest does \
         not read (Python: INTERNAL)",
    ),
    (
        "not_empty",
        "data_relocate into a folder that holds WeQuant's data: the App's hint says whose, how far, and what to do",
    ),
    (
        "outside_data_root",
        "data_relocate of data with a link in it: Python copies what a linked file or a linked folder at the top leads \
         to, a move deletes that, and other linked folders are left out without a word; the App refuses and names the \
         link. Of a data root that is a link itself, Python's move gives the link its new name, or empties the folder \
         behind it and fails (INTERNAL); the App refuses the move and makes the copy",
    ),
    (
        "no_access",
        "data_relocate where a file is not let be read, or the new place or the settings not written, fails Python \
         (INTERNAL): the App names the file, and the data stays in use where it was; a disk that fills up meanwhile \
         is answered the same way with no_space",
    ),
    (
        "outside_data_root",
        "storage cleanup of a data root where manifest.json or a folder is a link: Python refuses it only where the link \
         leads out of the data root, and never the preview (dry_run); the App refuses both, wherever it leads, and \
         names the link. Storage usage answers there in both; as nothing is removed, the App says that nothing is free",
    ),
    (
        "file_in_use",
        "a meta.json or a stock pool's file another program has open and shares with none (Windows) fails Python \
         (INTERNAL): the App tries again for 3 seconds, then answers as for one the user may not read, with file_in_use",
    ),
    (
        "no_space",
        "strategy save, archive, import and export, runs pin, import and export on a full disk fail Python (INTERNAL): \
         the App names the file with no_space, at path for an export",
    ),
    (
        "trial_failed",
        "strategy code-check's trial on data that does not read, which fails Python (INTERNAL): the App checks the \
         text as without data and the trial's reason is what the folder check says of the folder \
         (data_root_incomplete)",
    ),
    (
        "not_a_choice",
        "strategy code-check and import-preview of a list or an object where one of a few texts belongs (period: \
         [\"week\"]) fail Python, which looks it up among the texts to suggest one (INTERNAL): the App refuses it with \
         not_a_choice and no suggestion, as Python does a number there",
    ),
    (
        "wrong_type",
        "strategy code-check and import-preview of a text that Python takes for a number and then cannot read as one \
         (\"²\", \"①\", \"--5\", more than 4300 digits) where a number belongs fail Python (INTERNAL): the App refuses \
         it with wrong_type and no suggestion, as Python does any other text there",
    ),
    (
        "json_bad_escape",
        "half of a surrogate pair written as an escape (\\ud800) in a strategy's code or an imported file, which no \
         answer in UTF-8 can hold: Python fails where the text appears in its answer (INTERNAL) and passes over it \
         where it does not; the App refuses it at the escape with json_bad_escape (jsontext)",
    ),
    (
        "json_bad_number",
        "a hexadecimal number in a strategy's code or an imported file whose decimal form has more than 4300 digits, \
         or whose percent is beyond any float: Python fails writing the number to suggest (INTERNAL); the App refuses it \
         with json_bad_number and no suggestion",
    ),
    (
        "band_large",
        "an integer beyond 128 bits among a strategy code issue's params (1e300 read as a percent, 10**40 out of \
         range), which Python writes with all its digits: the App writes it as a float (1e+300), the same number to \
         any reader that holds numbers as floats, such as the page. Its text has every digit in both",
    ),
    (
        "take_profit_as_percent",
        "as band_large: an integer beyond 128 bits among the issue's params is written as a float",
    ),
    (
        "meta_rebuilt",
        "a saved strategy's meta.json that does not read as WeQuant writes it (not JSON, a key missing, a value of \
         another type, such as n 1.0): Python fails on most (INTERNAL) and reads some as they are; the App reads it as \
         missing, its versions rebuilt from their files, with meta_rebuilt. A version file meta.json does not list that \
         does not read (not UTF-8 JSON of finite numbers, a lone surrogate, more than 500 levels, a number beyond i64 \
         in its name) fails Python (INTERNAL); the App leaves that version out, of saved_as too, and reading its \
         strategy says which (version_unreadable). Python's strategy validate of any strategy and its runs list fail \
         on such a file, as they read every saved strategy; the App's do not (wq_service::library). Strategy save and \
         archive rename the damaged meta.json to meta.damaged-1.json (2, 3 … while taken) before they write the \
         rebuilt one, and an unlisted file that does not read keeps its bytes and its number: a new version takes the \
         number after the largest",
    ),
    (
        "mode_mismatch",
        "a strategy whose current version does not read is a form's or a code's as its newest version that reads is, \
         else as its last one's files say, and saving the other way is refused with mode_mismatch, where Python fails \
         (INTERNAL) or judges by the current one alone. A code file a power cut left without its version: saving a \
         form takes the number after it, as with its number Python's version reads as written in that code",
    ),
    (
        "json_unexpected",
        "strategy export of several strategies, or with history, one of them written as code after a byte order mark: \
         Python fails reading it (INTERNAL), the App reads it as strategy save and code-check do, without the mark",
    ),
    (
        "hash_mismatch",
        "a saved version whose file does not read (not UTF-8 JSON of finite numbers, a lone surrogate, more than 500 \
         levels), or whose code file is not UTF-8, fails Python reading it (INTERNAL); the App refuses it with \
         hash_mismatch (x@2: its file cannot be read), and a hint naming the version. A saved strategy none of whose \
         versions reads is refused with the versions that do not (x: none of its version files can be read: 1、2), \
         whether meta.json lists them or not; it is left out of saved_as and of strategy_list's rows, where Python \
         keeps it while its meta.json reads, and named by strategy_list (unreadable). A version changed by hand, whose \
         file reads, is refused in Python's words. Strategy save makes a new version whenever the current one, listed \
         in meta.json, does not read, whatever version its content equals, so that the strategy opens again; strategy \
         archive refuses a strategy as strategy show does. Strategy export refuses at ids[k] a strategy whose current \
         version does not read or was changed by hand, and with history one with any such version, the unlisted ones \
         too (x@1 cannot be read: its history cannot be exported). A folder or a meta.json the system cannot read for \
         another reason than a permission is refused as no_access says, with hash_mismatch and the system's reason",
    ),
    (
        "INTERNAL",
        "a saved strategy whose meta.json has a newer format (an integer above 1) fails Python, and so do the check of \
         every other strategy (saved_as) and strategy_list: the App leaves it out of saved_as, names it in \
         strategy_list (unreadable), and refuses to read, save, archive or export it with saved_by_newer at its id, \
         asking to update WeQuant; nothing is written, also where no version file is left",
    ),
    (
        "unknown_key",
        "a saved strategy's version of a newer STRATEGY_VERSION with something this program does not know, such as a \
         field: Python refuses it as a mistake of the user's (unknown_key, not_a_choice, or what else its reader finds \
         first), or as changed by hand (hash_mismatch) where the newer program hashes otherwise. The App says \
         saved_by_newer wherever that version is read, the current one too, and never reads an earlier one in its \
         place; strategy_versions names it (unreadable). The other versions open, and saving adds one after it. A \
         strategy none of whose versions opens for that is refused as one of a newer meta.json is (INTERNAL). One the \
         program knows all of opens in both, with strategy_version_changed. The cost: a newer version that its user \
         did change by hand is called sound too, until WeQuant is updated and finds it changed",
    ),
    (
        "bad_file",
        "a stock pool's file that is not as WeQuant writes it (not UTF-8 JSON, a key missing, another type, a format \
         other than 1) fails Python (INTERNAL) or is read as it is: the App refuses to show, save, delete or export the \
         pool (with saved_by_newer where the format is newer) and leaves its file, names it in pools_list \
         (unreadable), and checks a strategy that copied it with pool_unreadable, without pool_drift",
    ),
    (
        "bad_file",
        "an overrides/delisting.toml that is not UTF-8 fails Python's data bars and data delistings (INTERNAL), as \
         opening a panel reads it, and one with a mistake its data delistings (USAGE): the App answers, the kinds being \
         the version's own, and data delistings says what is wrong with the file (FIELDS, overrides_pending)",
    ),
    (
        "bad_file",
        "settings.json, written by settings update. Of a file that is no JSON object Python keeps nothing: the App \
         renames it to settings.damaged-1.json (2, 3 … while taken) first, and saves nothing where it cannot. The new \
         file's runs_limit_gb is null until the user sets it, so no run is cleaned up; Python writes the default. A \
         wrong value of a setting that is not being set stays, where Python replaces it by the default. What is no \
         setting stays too, after the settings and as it was written, where Python drops it: a newer WeQuant's \
         setting is not lost by saving with an older one. keep_versions, version_in_use and pinned_versions mean \
         nothing to the App, so none of their values is a problem. Nothing is cleaned up, as every commit does it. A \
         runs_limit_gb no float holds (Infinity, 1 and 400 zeros) fails settings show, storage usage and cleanup in \
         Python (INTERNAL): the App reads the default and says so (problems). A runs_limit of 2**63 bytes or more is \
         2**63 - 1 in the App",
    ),
    (
        "bad_file",
        "data update with a mistake in overrides/delisting.toml, which Python updates without reading: the App \
         classifies the delisted stocks as it writes a version, so it stops before it connects, with the sentence of \
         overrides_pending; so it does with no_access or file_in_use where the system does not let the file be read",
    ),
    (
        "bad_file",
        "a run that does not read (a file damaged or missing, another run than its folder says) fails Python's runs \
         list whichever is asked for, storage usage and cleanup, and all that open it (INTERNAL): the App lists the \
         others and names it (FIELDS, unreadable), and refuses it with bad_file, with bad_name where the file has \
         another run than its name says, or with no_access or file_in_use where the system does not let it be read. It \
         counts for the archive's limit, and only runs delete removes it",
    ),
    (
        "bad_file",
        "settings.json with a limit of the archive or pinned runs that do not read: Python cleans the runs up by the \
         defaults, the App removes none, whoever asks, and says why (FIELDS, runs_kept). Of such a list of pinned \
         runs, runs pin keeps those it does name; Python drops them all",
    ),
    (
        "bad_file",
        "runs import: the App's export is the record as it is, so it refuses a file of Python's, a zip, and says how \
         that version's runs come along. A run that is here with the same results but for the last digits of some \
         numbers, computed on another computer (wq_service::runs::Record::differs_from), is the same to it; Python \
         refuses that too",
    ),
    (
        "version_not_kept",
        "a pinned run keeps its data version from every clean-up in Python; the App keeps versions by their roles, so \
         the run stays and can be looked at, but not run again once its version is gone",
    ),
    (
        "version_not_kept",
        "a run converted from the Python version cannot be run again in the App, which does not have the data it read: \
         runs list and show say so (rerunnable is false, FIELDS from_python), where Python runs it again while it has \
         its data version. runs report of a run whose data version is gone names that as the run noted it, where \
         Python has its number only",
    ),
    (
        "source_unreachable",
        "data update while another program logs in to BaoStock again and again: Python takes the session back each \
         time, which ends the other's; the App does so once in ten minutes, then stops and says that another program \
         uses BaoStock. An outdated client is not tried again",
    ),
    (
        "source_missing",
        "data update in a build that may not connect to BaoStock, a development build or a test: Python lacks its \
         package baostock there",
    ),
    (
        "no_space",
        "data update on a full disk fails Python (INTERNAL): the App stops with no_space, what was downloaded stays. \
         So it does with no_access where a file cannot be written",
    ),
    (
        "outside_data_root",
        "data update of a data root where manifest.json, raw or a folder of the data is a link: Python writes through \
         it, or refuses it only where it leads out of the data root; the App refuses it wherever it leads",
    ),
    (
        "daily_update",
        "data update makes the version a build of all the days would, where Python's differs from it: a trading day \
         on which no stock of the data has a row is a day of the calendar; the index members are asked for once a \
         month, on the first trading day and the last, not only on the update's last day; a stock that was a member on \
         any of the days, in any layer of the scope, gets its rows; an index's new members are given their earlier \
         history also when an earlier update was cut short before it. Checks mark rows, they hold none back: status is \
         never conflicts. Without a new day the App still makes a version where the rules or the overrides file \
         changed, and its text says so. A kept older version whose record does not read fails Python (INTERNAL): the \
         App updates and cleans nothing up. An index's bars are asked for from the first day it lacks, not from the \
         update's first, so that a day that came late is filled in; the text says when the last day has none yet. A \
         version an earlier update left without a check is checked. Once the days are a version nothing fails the \
         update: where the new members' history did not come, or the job was stopped, it has succeeded and its text \
         says that the days are saved, what is left, why, and that the next update goes on with it; Python fails \
         (UNREACHABLE, INTERRUPTED, INTERNAL). More than 250 new days come as several versions, each committed before \
         the next one's days are asked for; cut short among them, the update has succeeded too, and its text says up \
         to which day the data are, how many days are left and why",
    ),
    (
        "first_build",
        "data build makes the version of the years up to yesterday, not up to today's close, and then adds the days \
         since as data update does: a stock asked for before BaoStock published a day would lack that day for good. A \
         build cut short goes on with its own days while the same years are asked for (docs/app-format.md, \
         build.json), so that no stock is asked for again on a later day; Python begins anew. One that lacked only \
         manifest.json is completed as it was asked for, whatever is asked for now. Nothing after the first version \
         fails the build: the days since that did not come, or a stock pool that was not saved, are in its text, \
         where Python fails or does not add them. requests counts those of the whole job",
    ),
    (
        "history_backfill",
        "data backfill adds up to five years a version, where Python adds three: the same data from fewer requests. It \
         ends as a build of all the days would (docs/app-format.md): a stock that only the earlier years have gets its \
         days up to the data's last one, where Python leaves those between out, and a stock's factor table that had an \
         event since it was asked for, or a day BaoStock's answer of which is not there, is asked for again, where \
         Python uses it as it is. Years without a row of any stock go into the version before them, where Python ends \
         there. A listing date after a stock's first row is wrong and says nothing of the years before, for which \
         Python does not ask. An oldest beyond the year 9999 adds nothing, as any other after the data's first day, \
         where Python fails (INTERNAL). A job of it gives way to a data update, which waits behind it in Python: it \
         stops, waits as a queued job at the stage giving_way with its start and progress, and goes on after the \
         update, behind which jobs_list has it despite its lower number; where another program's login ended that, it \
         fails as the update does",
    ),
    (
        "scope_extend",
        "data extend adds up to five years a version and gives way to a data update, and its data are those of a build \
         of the wider scope, as history_backfill says of data backfill: the days updates added since it was cut short \
         are asked for too, which Python leaves out. It asks for a stock's history of the years the stock was listed \
         in alone; years in which none of those lacking was go into the version before them, so that the scope always \
         holds from the data's first day on, where Python ends with two layers and says covered. A scope that lacks no \
         stock and is not the data's yet is made so by a version of its own, and its estimate says 0 stocks but not \
         covered; Python says covered and leaves it out, so that no update brings the scope's later stocks. A list of \
         stocks of the Beijing exchange alone is refused before it connects (no_data), where Python says covered. \
         requests and seconds in the estimate are those of the one session and the five years a version. Without a \
         list of stocks downloaded, every stock is estimated by the market's measured size, as for a first build, and \
         is one at least, where Python counts the data's own stocks alone and says covered",
    ),
    (
        "unknown_pool",
        "a stock pool's id that is not p- and eight lowercase hexadecimal digits, as every id Python gives, is none: \
         Python puts it into the path, so that ../x names a file of another folder. A pool's id is its file's name: \
         where the file says another id, Python answers with that one, which names no pool or another one",
    ),
    (
        "no_data",
        "data build of a list with a stock of the Beijing exchange, of which BaoStock has no data, fails Python \
         (INTERNAL), whatever else is asked for: the App refuses a list of such stocks alone before it connects, and \
         builds any other without them, its text naming them",
    ),
    (
        "no_data",
        "formula trial of days with a start or an end, and of weeks or months where the data from the anchor on holds \
         none that has ended, fail Python (INTERNAL): the App answers with the bars from start to end, or with no rows \
         and the last day as open_period (null with an end, as in every trial)",
    ),
    (
        "no_store",
        "a data root whose current version does not read (its version file, its securities list) fails Python's scope \
         warnings (INTERNAL), and so strategy validate, code-check and import-preview: the App checks the strategy as \
         on a data root without data, without stocks_not_in_data, scope_beyond_data and bars_beyond_data; the data's \
         own checks report the damage. The stock pools are shown, saved and deleted there without their stocks' names",
    ),
    (
        "source_unreachable",
        "pools parse and pools import where neither a version nor the downloads list a stock ask BaoStock for its \
         list, as in Python. The App tries once, for 20 seconds at most, and keeps the list in memory for the day \
         alone: the setup asks before the user has said where the data is to be. Python tries for longer, and \
         writes the list into the raw layer of the data root in use. While a job runs, of any data root, the App \
         refuses before it connects (store_busy): Python refuses for a job of the same one, after a login of its \
         own that ends the job's. Data that does not read, or such a list among the downloads, fails Python \
         (INTERNAL): the App does as without it, since the user may be about to build elsewhere for that reason",
    ),
    (
        "data_root_incomplete",
        "data status, data calendar, data index-bars and strategy schedule where the manifest, the current version or \
         the version asked for does not read, or its index bars, or where it has no trading day (status and schedule), \
         fail Python (INTERNAL): the App refuses with what the folder check says of the folder, or names the version \
         asked for. Another kept version that does not read is no error (FIELDS, unreadable_versions). So are data \
         securities, data bars (whose names are the current version's), data issues, data delistings, expr indicators \
         and pools from-index and export, where a file they read does not read; and storage usage and \
         storage cleanup where a version that stays does not read, as nothing tells then which files are needed: \
         nothing is deleted. Nor is anything where such a version lacks a file, which Python's storage cleanup does not \
         look at, or where data files are there but neither manifest.json nor a version, which Python deletes; storage \
         usage answers there, with nothing free. Data build in such a folder, or in one whose data does not read, \
         would write beside what may be restored: it is refused, where Python builds or answers exists. A data root \
         with versions but no manifest.json is refused by all of these in the folder check's words, to restore the \
         file from a backup, where Python says that no version is kept (version_not_kept) or answers as without a \
         current one (expr indicators, storage usage and cleanup). Sound data fails Python too (INTERNAL) where a \
         delisted stock never traded, in data delistings: the App answers, its last close null. A published trading \
         calendar that does not read fails Python too (INTERNAL): the App refuses strategy schedule and formula \
         trial of weeks or months, which need the day after the data's last; data status answers, next_trading_day \
         null, and the folder check names the file",
    ),
    (
        "no_job_queue",
        "jobs list on Python's command line, which has no job queue, is refused; the App answers as wequant serve does \
         before the first job: none. Two WeQuants may be open, where one wequant serve has a data root: while one \
         has jobs that have not finished, the other starts and cancels none (jobs start, jobs cancel). Nor does one \
         that is closing start any",
    ),
    (
        "INTERRUPTED",
        "a job that was cut short because WeQuant was closed, or crashed, is cancelled in the App, running or queued; \
         Python says failed. Its stage is interrupted in both, which tells it from one the user cancelled",
    ),
    (
        "unknown_job",
        "Python keeps the jobs in the data root: each has a job 1, and those of the one left are unknown. The App \
         keeps them beside its settings: a number is one job's whichever data root is in use, and jobs show, cancel \
         and result know them all; jobs list leaves out the finished ones of other data roots",
    ),
    (
        "INTERNAL",
        "jobs result of a succeeded job whose result file does not read fails Python: the App has the results of the \
         jobs done since it was opened, and says job_result_unreadable of an earlier one",
    ),
    (
        "INTERNAL",
        "a backtest with a rebalance band whose sell rules (rules, min_hold_days or keep_when) keep a stock that has \
         had no price since yesterday, outside its band: Python's trade_target raises, which fails the backtest; the \
         App leaves that holding as it is this time, and gives neither its slot nor its money to another stock \
         (wq_core::account::trade_target). A new buy or a stand-in without a price is refused by both",
    ),
    (
        "INTERNAL",
        "a backtest whose account is worth exactly 0 one day (all its cash spent, its last holding delisted without a \
         recovery) fails Python: the App gives its result, -100% in all, and counts every later day's return, turnover \
         and share in stocks as 0 (wq_core::analytics)",
    ),
    (
        "INTERNAL",
        "runs orders and runs day where the manifest or the list of stocks does not read fail Python: the App answers \
         without the stocks' names (name is null), which is all these take from the data",
    ),
    (
        "INTERNAL",
        "runs day on a day with a target that has no score, a holding a sell rule keeps, fails Python, which archives \
         that as NaN: the App answers, its score is null",
    ),
    (
        "INTERNAL",
        "strategy schedule from an anchor beyond the days estimated (400 after the last known one) fails Python: the App \
         answers with no day, as both do where a long interval has none",
    ),
];

/// Hints of the errors only the App gives, in hints::HINTS' form: their patterns fit no message Python gives, so they
/// come first without changing a hint of Python's.
pub const HINTS: &[(&str, Option<&str>, &str, &str)] = &[
    (
        "out_of_range",
        None,
        "less than or equal to 9223372036854775807$",
        "这个数太大了，请改小一些",
    ),
    (
        "out_of_range",
        None,
        "greater than or equal to -9223372036854775808$",
        "这个数太小了，请改大一些",
    ),
    (
        "saved_by_newer",
        Some("id"),
        "^[a-z0-9-]+ was saved by a newer WeQuant",
        "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看",
    ),
    (
        "out_of_range",
        Some("id"),
        "no later number fits 64 bits",
        "这个策略的版本号太大，存不下更新的版本；请另存为新策略",
    ),
    (
        "hash_mismatch",
        None,
        ": none of its version files can be read: ",
        "这个策略的版本文件都读不出来，打不开",
    ),
    (
        "out_of_range",
        Some("commission_rate"),
        "decimal places",
        "佣金率最多 18 位小数，例如万分之三填 0.0003",
    ),
    (
        "out_of_range",
        Some("slippage_bps"),
        "decimal places",
        "滑点最多 14 位小数（按基点计，1 基点是万分之一）",
    ),
    (
        "out_of_range",
        Some("min_commission"),
        "more than 1e12 yuan",
        "最低佣金最多 1 万亿元",
    ),
    (
        "out_of_range",
        Some("cash"),
        "more than 1e12 yuan",
        "初始资金最多 1 万亿元",
    ),
];

/// The hint of an integer beyond 64 bits in a saved strategy, which the App cannot open to have it made smaller.
pub const SAVED_BEYOND_HINT: &str = "这个策略里保存的数太大，打不开；请新建一个策略，把这个数填小一些";

/// So of an archived run: the list has it, and its report and its differences from another run are answered.
pub const RUN_BEYOND_HINT: &str =
    "这次回测的设置里有一个数太大，桌面版打不开；记录没有坏，可以用 Python 版（wequant）看";

/// Hints of the errors only the App gives that name a part of the message, in hints::FORMATS' form; they come first
/// too.
pub const FORMATS: &[(&str, &str, &str)] = &[
    (
        "hash_mismatch",
        r"@(?P<n>\d+): its file cannot be read$",
        "这个策略的第 {n} 版读不出来，打不开。可以在「修改历史」里打开其他版本",
    ),
    (
        "saved_by_newer",
        r"@(?P<n>\d+) was saved by a newer WeQuant",
        "这个策略的第 {n} 版是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看。可以先在「修改历史」里打开其他版本",
    ),
];

/// Issue kinds only the App records: its merge flags or skips rows where the Python merge stops for a decision, and only
/// it refills empty cells from the raw layer (wq_store::issue_kinds::APP_ISSUE_KINDS, with their levels).
pub fn issue_kinds() -> impl Iterator<Item = &'static str> {
    wq_store::issue_kinds::APP_ISSUE_KINDS.iter().map(|k| k.kind)
}

const APP_TITLE: &str = "WeQuant App models";
const APP_DESCRIPTION: &str = "The operations only the desktop App has, beside service-models.schema.json, the models \
                               only they use, and the models of that file with the fields only the App answers, or \
                               answers with null. From: \
                               WQ_SERVICE_BLESS=1 cargo test -p wq-service --test schema";

/// The schema document in two: the Python version's, and the App's own operations with the models only they use and
/// each model that has FIELDS or NULLABLE ones, whole (the Python version's has it without them).
pub fn split(document: &ServiceSchema) -> (ServiceSchema, ServiceSchema) {
    let (ours, theirs): (Vec<_>, Vec<_>) = document
        .operations
        .iter()
        .cloned()
        .partition(|o| OPERATIONS.iter().any(|(name, _)| *name == o.operation));
    let roots = |operations: &[crate::models::OperationModels]| -> Vec<String> {
        operations
            .iter()
            .flat_map(|o| [o.request.clone(), o.result.clone()])
            .collect()
    };
    let python_defs = without_fields(&document.defs);
    let python_models = reached(&python_defs, roots(&theirs).into_iter().chain(["ErrorBody".into()]));
    let extended = FIELDS.iter().chain(NULLABLE).map(|(model, ..)| model.to_string());
    let extended: BTreeSet<String> = extended.collect();
    let reached_by_app = reached(&document.defs, roots(&ours).into_iter().chain(extended.clone()));
    let app_models: BTreeSet<String> = &(&reached_by_app - &python_models) | &extended;
    let of = |defs: &IndexMap<String, JsonValue>, models: &BTreeSet<String>| -> IndexMap<String, JsonValue> {
        let kept = defs.iter().filter(|(name, _)| models.contains(*name));
        kept.map(|(name, schema)| (name.clone(), schema.clone())).collect()
    };
    let python = ServiceSchema {
        operations: theirs,
        defs: of(&python_defs, &python_models),
        ..document.clone()
    };
    let app = ServiceSchema {
        title: APP_TITLE.into(),
        description: APP_DESCRIPTION.into(),
        operations: ours,
        defs: of(&document.defs, &app_models),
        ..document.clone()
    };
    (python, app)
}

/// The models without the fields only the App's have, and without null in the fields only the App answers so.
fn without_fields(defs: &IndexMap<String, JsonValue>) -> IndexMap<String, JsonValue> {
    let mut defs = defs.clone();
    let mut change = |model: &str, change: &dyn Fn(&mut Object)| {
        let model = defs.get_mut(model).and_then(JsonValue::as_object_mut);
        if let Some(JsonValue::Object(properties)) = model.and_then(|model| model.get_mut("properties")) {
            change(properties);
        }
    };
    for (model, field, _) in FIELDS {
        change(model, &|properties| drop(properties.shift_remove(*field)));
    }
    for (model, field, _) in NULLABLE {
        change(model, &|properties| {
            if let Some(schema) = properties.get_mut(*field) {
                *schema = never_null(schema);
            }
        });
    }
    defs
}

/// A nullable field's schema, {"anyOf": [T, null], …}, as T's: {…T, …}.
fn never_null(schema: &JsonValue) -> JsonValue {
    let mut found = schema.as_object().expect("a field's schema is an object").clone();
    let types = found.shift_remove("anyOf");
    let types = types.as_ref().and_then(JsonValue::as_array).expect("a nullable field");
    let own = types.iter().filter_map(JsonValue::as_object);
    for (key, value) in own.filter(|t| t.get("type") != Some(&"null".into())).flatten() {
        found.insert(key.clone(), value.clone());
    }
    crate::schema::sorted(&JsonValue::Object(found), None)
}

/// The models roots refer to, at any depth, roots included.
fn reached(defs: &IndexMap<String, JsonValue>, roots: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut todo: Vec<String> = roots.into_iter().collect();
    while let Some(name) = todo.pop() {
        if let Some(schema) = defs.get(&name)
            && found.insert(name)
        {
            references(schema, &mut todo);
        }
    }
    found
}

fn references(value: &JsonValue, into: &mut Vec<String>) {
    match value {
        JsonValue::String(text) => into.extend(text.strip_prefix("#/$defs/").map(String::from)),
        JsonValue::Array(items) => items.iter().for_each(|item| references(item, into)),
        JsonValue::Object(object) => object.values().for_each(|item| references(item, into)),
        _ => {}
    }
}

/// An answer in the bytes of the Python version's, for the operations whose answers always have more: labels, and those
/// with FIELDS that are always there. Any other stays as it is.
pub fn python_part(operation: &str, answer: &str) -> String {
    let cut = match operation {
        "labels" => python_labels,
        "data_build_estimate" => |answer| without_fields_of("BuildEstimate", answer),
        "storage_usage" => |answer| without_fields_of("StorageUsage", answer),
        "data_status" => python_status,
        _ => return answer.to_string(),
    };
    cut(JsonValue::parse(answer).expect("an answer is JSON")).to_json()
}

/// An answer that is of model, without the FIELDS of that.
fn without_fields_of(model: &str, mut answer: JsonValue) -> JsonValue {
    if let Some(object) = answer.as_object_mut() {
        for (_, field, _) in FIELDS.iter().filter(|(of, ..)| *of == model) {
            object.shift_remove(*field);
        }
    }
    answer
}

fn python_status(mut answer: JsonValue) -> JsonValue {
    let scope = answer.as_object_mut().and_then(|object| object.get_mut("scope"));
    if let Some(scope) = scope.and_then(JsonValue::as_object_mut) {
        scope.shift_remove("no_earlier");
    }
    answer
}

/// A labels answer without the App's issue kinds and actions, error codes, version reasons and warnings, and with
/// Python's words where the App has its own: the Python version's.
fn python_labels(mut answer: JsonValue) -> JsonValue {
    if let Some(object) = answer.as_object_mut() {
        let codes = |items: &[(&'static str, &str)]| items.iter().map(|(code, _)| *code).collect::<Vec<_>>();
        drop_codes(object, "issue_kinds", &issue_kinds().collect::<Vec<_>>());
        drop_codes(object, "issue_actions", &codes(ISSUE_ACTIONS));
        drop_codes(object, "metric_reasons", &codes(METRIC_REASONS));
        drop_codes(object, "error_codes", &codes(ERROR_CODES));
        drop_codes(object, "version_reasons", &codes(VERSION_REASONS));
        drop_codes(object, "warnings", &codes(WARNINGS));
        drop_codes(object, "job_stages", &codes(JOB_STAGES));
        for (table, entry, _) in LABELS {
            reword(object, table, JsonValue::parse(entry).expect("an entry is JSON"));
        }
    }
    answer
}

/// Puts entry in the place of the one of its code.
fn reword(object: &mut Object, key: &str, entry: JsonValue) {
    let entries = object.get_mut(key).and_then(|entries| match entries {
        JsonValue::Array(entries) => Some(entries),
        _ => None,
    });
    let same = |found: &&mut JsonValue| found.get("code") == entry.get("code");
    if let Some(found) = entries.into_iter().flatten().find(same) {
        *found = entry;
    }
}

fn drop_codes(object: &mut Object, key: &str, codes: &[&str]) {
    if let Some(JsonValue::Array(entries)) = object.get_mut(key) {
        entries.retain(|entry| {
            let code = entry.get("code").and_then(JsonValue::as_str);
            !codes.iter().any(|item| Some(*item) == code)
        });
    }
}
