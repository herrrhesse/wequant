# WeQuant 微框

A local A-share stock selection and backtesting tool. The core is Python on numpy and polars; data lives in a
versioned Parquet store under `$WEQUANT_HOME` (default `~/.wequant`).

```bash
uv sync                      # core and tests
uv run pytest                # offline tests; network tests are skipped
uv sync --extra baostock     # BaoStock data source alone (the server extra includes it)
```

## Quick start (快速开始)

Use an existing data root, or make the synthetic demo home (60 made-up stocks over 2023–2025, about two seconds; first
run setup on real data comes later, S2.9):

```bash
uv sync --extra server                                   # Python dependencies, the web server and BaoStock included
uv run python -m tools.demo_home --out ~/wequant-demo    # or skip this and use your own data root below
(cd frontend && npm ci && npm run build)                 # the browser app, into frontend/dist
uv run wequant serve --home ~/wequant-demo               # or --home /path/to/your/Database
```

Then open http://127.0.0.1:8731 . The demo home holds two saved strategies (`demo-momentum`, `demo-csi300`); the same
seed always writes the same bytes, so end-to-end tests run on it.

## Layout

- `wequant/data/`: table definitions (`schema.py`), the versioned store, data sources, the raw layer and the merge of
  raw BaoStock data into the store.
- `wequant/rules/`: dated A-share trading rules: price limits, lots, ticks, stamp tax and transfer fees.
- `wequant/panel/`: date × stock matrices of one store version, with day status and limit masks.
- `wequant/ops/`: TDX-style operators on those matrices.
- `wequant/expr/`: signal expressions: checked trees of panel fields and operators with one canonical JSON form,
  evaluated once per distinct subexpression and cached.
- `wequant/account/`: cash, positions and order execution on raw prices: lots, T+1, fees, corporate actions and one order
  validation, plus the batch protocol every engine trades by.
- `wequant/analytics/`: the metrics of a run, and its daily and period views from the same definitions.
- `wequant/strategy/`: strategy descriptions (universe, pool items, filters, ranked factors, top N, hold rank, schedule
  and weights) with one canonical form, the screen (a strategy's selection at one day's close), the saved-strategy
  library under `$WEQUANT_HOME/strategies/` and the Chinese summary sentence.
- `wequant/pools/`: stock pools, the user's named lists of stocks under `$WEQUANT_HOME/pools/`, and the reading of
  a pasted list or a CSV/TXT file of codes and names.
- `wequant/backtest/`: the rebalance engine: decides at each decision day's close, trades the next day through one
  account and returns the run with its metrics and warnings; it reports progress and can be cancelled.
- `wequant/runs/`: runs and the archive under `$WEQUANT_HOME/runs/`: each run with each decision day's selection, kept
  write-once and re-run byte for byte.
- `wequant/service/`: the operations: one function each, pydantic models in and out; `queue.py` and `worker.py` run
  long ones as background jobs under `wequant serve`.
- `wequant/cli/`: the `wequant` command; it only calls the service.
- `wequant/api/`: `wequant serve`, the operations over local HTTP; every route is built from the operation list and,
  like the command, only calls the service.
- `tools/`: command-line jobs: fetch, merge, data checks and reports. `tools/investment_data/` is a temporary seed
  import and not part of the package.
- `crates/`: the Rust rewrite, one Cargo workspace with a crate per layer (see "The Rust rewrite" below).

## Windows and Linux (W0)

wequant runs on Linux and Windows alike; GitHub Actions runs the tests on both on every push to main and every pull
request (`.github/workflows/ci.yml`: Linux also runs ruff, Windows also times the first numba compile and runs the
frontend's `npm run e2e`; on both, the Rust workspace is formatted, linted with warnings as errors, tested and its
dependencies checked by `cargo deny`).

- **Default places** (`wequant/paths.py`): the data root is `$WEQUANT_HOME`, else `~/.wequant` (Windows:
  `%LOCALAPPDATA%\WeQuant\data`); settings outside any data root go to `~/.config/wequant` (`$XDG_CONFIG_HOME`;
  Windows: `%APPDATA%\WeQuant`); caches to `~/.cache/wequant` (`$XDG_CACHE_HOME`; Windows:
  `%LOCALAPPDATA%\WeQuant\cache`).
- **numba's compile cache** goes to the cache folder (`numba/`) unless `NUMBA_CACHE_DIR` names one, so a program
  installed where it cannot write still compiles its operators once: about 7 s on a first start, 0.3 s after
  (`uv run python -m tools.compile_time`).
- **Locks** are the same on both: one writer at a time (`flock` on Linux, a locked byte past the holder text on
  Windows), a second one refused at once.
- **Files in use:** Windows refuses to replace or delete a file another handle has open; writes, renames and deletes
  try again a few times, then stop with `file_in_use` (exit 5) and nothing changed. A panel folder a reader still maps
  stays until the next cleanup.
- **Workers:** background jobs start `python -m wequant.service.worker`, or the hidden `wequant job-worker` command in
  a frozen build (W2). Text files are read and written as UTF-8 everywhere; paths with Chinese characters and spaces
  work.

## The Rust rewrite (`crates/`)

The Rust version grows beside the Python one, layer by layer, and each layer must answer as the Python one does before
it replaces it. The toolchain is pinned in `rust-toolchain.toml` (rustup installs it on the first `cargo` call).

```bash
uv run python -m tools.fixtures              # the test fixtures cargo test reads (generated, not committed: D20)
cargo test                                   # the default members: every crate but the desktop shell
cargo build -p wq-cli                        # target/debug/wq
echo '{}' | target/debug/wq op labels        # an operation's request on stdin, its JSON on stdout (or its ErrorBody)
uv run python -m tools.diff labels --home DIR   # the same requests through both versions, differences by JSON path
```

- **Crates:** `wq-kernels` (the operators), `wq-store` (the data format), `wq-source` and `wq-data` (BaoStock, merge,
  checks), `wq-core` (panel, expressions, account, backtest), `wq-service` (the operations and their contract types),
  `wq-cli` (`wq`). Unsafe code is denied in every crate; `deny.toml` admits MIT, Apache-2.0 and Unicode-3.0 licenses
  from crates.io only.
- **`wq op <name>`** takes the operation names of the schema snapshot and answers through `wq-service`: a body that is
  not a JSON object fails as the HTTP API's does (`not_json`, `wrong_type`, json.loads' messages), a request as
  pydantic refuses it; then the ported operations (labels, schema, formula_vocab, strategy_schema) answer, the others
  fail with USAGE `not_ported` (exit 2); an unknown name fails with `unknown_operation`.
- **`tools.diff.service_types`** sends request bodies through both versions' contract layers (`--wq` through `wq op`);
  its cases and Python's answers are the fixture `crates/wq-service/tests/validation.rs` replays.
- **`tools.diff`** compares parsed JSON: keys in any order, floats by their bits (NaN equals NaN, 0.0 is not -0.0),
  int, float and bool never mixed. `--home` is required; `--wq` or `$WQ_BIN` names another binary. The schema
  operation is compared on the operations the Rust version lists; the Python ones it does not list yet are named apart.
- **Test fixtures** are generated, not committed (D20): `uv run python -m tools.fixtures [NAME...]` writes every set
  of its registry (`kernels`, `service`) or the named ones, each into a new directory that takes the old one's place
  only once it is whole. A test whose fixture is missing fails and names the command. CI caches the sets under a key
  of `uv.lock`, `wequant/` and the generators, and generates them only when that key changes.
- **`wq-kernels` (P1)** has the 45 operators of `wequant.ops`, with the same names in lower case (`ref_`, `if_`) and
  the same drivers: a kernel sees one stock's (or one date's) finite cells in order and every other cell is NaN, so
  the result does not depend on the thread count (rayon). Inputs are 2-D views of any layout and strides; a scalar is
  a `Value`. A result is column-major when its input is, as numpy's is.
- **Bit for bit:** the same operations in the same order as numba (compensated window sums, `mean` summed in order,
  `std` as `sqrt`, ties of `max`/`min` taking the second argument), no fast-math and no fused multiply-add.
  `uv run python -m tools.fixtures kernels` writes fixed-seed grids and every operator's Python results on them
  (142 cases: suspensions, late listings, delistings, a column with fewer bars than the windows, an empty column,
  ±inf, ties, constant runs, signed zeros, large values) into `crates/wq-kernels/tests/fixtures/`, which is not
  committed (D20), so run it before `cargo test`; the Rust tests compare them bit for bit, in C, column-major and
  strided layouts and on 1 and 4 threads, and `tools/tests` checks the Python results against the naive definitions
  of `tests/ops/reference.py`. **LN alone may be one unit in the last place off:** `np.log`
  picks its code by CPU (numpy's own AVX-512 log on X86_V4, else the C library's) and Rust's `ln` is the C library's,
  which differs between Linux and Windows; `cargo test -- --show-output` prints how many LN cells differ where it
  runs. `tests/golden.rs` keeps the hand-computed values of `tests/ops/test_golden.py`.
- **Timings:** `uv run python -m tools.diff.kernel_bench --out DIR` writes 2500 × 5500 grids and times numba on them;
  `WQ_BENCH_DIR=DIR cargo bench -p wq-kernels --bench kernels` times Rust on the same (without `WQ_BENCH_DIR`, on a
  synthetic grid). `NUMBA_NUM_THREADS=1` and `RAYON_NUM_THREADS=1` time one thread.

## The wequant command

```bash
uv sync                      # the dev group includes the cli extra
uv sync --no-dev --extra cli # the command without the test tools
uv run wequant --help
```

```text
wequant data status [--data-version N]
wequant data calendar [--start D] [--end D] [--data-version N]
wequant data securities [--query Q] [--limit N] [--data-version N]
wequant data bars --codes C... [--start YYYY-MM-DD] [--end YYYY-MM-DD] [--fields F...] [--data-version N]
wequant data issues [--table T] [--kind K] [--codes C...] [--start D] [--end D] [--limit N] [--data-version N]
wequant data check [--commit]
wequant data update
wequant data names [--commit]
wequant data use [VERSION]
wequant data pin VERSION [--unpin]
wequant data export [--data-version N] [--path FILE]
wequant data import FILE
wequant data delistings [--delisting RULE] [--failure-recovery X] [--data-version N]
wequant data index-check [--data-version N]
wequant data index-bars --codes C... [--start D] [--end D] [--data-version N]
wequant data verify submit FILE|-
wequant data verify list [--id V] [--table T] [--code C] [--start D] [--end D] [--source-type T] [--source S]
                         [--verifier NAME] [--limit N] [--offset N]
wequant data resolve list [--code C] [--date D] [--kind K] [--category G] [--start D] [--end D] [--status S]
                          [--limit N] [--offset N]
wequant data resolve approve|reject --note NOTE [--code C] [--date D] [--kind K] [--category G] [--start D] [--end D]
wequant expr check --form JSON
wequant expr eval --form JSON --codes C... [--start D] [--end D] [--data-version N]
wequant strategy validate --strategy S
wequant strategy summary --strategy S
wequant strategy schema
wequant strategy save FILE [--id ID] [--name NAME] [--note NOTE] [--code]
wequant strategy code-check FILE [--static]
wequant strategy code-reference [--markdown]
wequant strategy list [--archived]
wequant strategy versions ID
wequant strategy show ID[@N]
wequant strategy archive ID [--restore]
wequant screen --strategy S [--date D] [--data-version N] [--anomalies MODE] [--exclude-suspicious]
wequant backtest --strategy S [--start D] [--end D] [--cash X] [--benchmark CODE | --no-benchmark]
                 [--price open|close] [--commission-rate X] [--min-commission X] [--slippage-bps X]
                 [--delisting RULE] [--failure-recovery X] [--anomalies MODE] [--exclude-suspicious]
                 [--data-version N] [--no-save] [--report]
wequant explain (--strategy S | --run ID) --code C --date D [--data-version N] [--anomalies MODE]
wequant runs list [--strategy-hash H] [--limit N] [--offset N]
wequant runs show ID | report ID | rerun ID | diff A B | day ID DATE
wequant runs orders ID [--code C] [--status S] [--side S] [--start D] [--end D] [--limit N] [--offset N]
wequant runs anomalies ID [--channel C] [--code C] [--limit N] [--offset N]
wequant runs pin ID [--unpin] | delete ID | export ID [--path FILE] | import FILE
wequant strategy export ID... [--history] [-o FILE] | import FILE [--pick 1,3 | --all]
wequant strategy schedule --strategy S [--count N] [--data-version N]
wequant settings show | set [--runs-limit-gb X] [--keep-versions N]
wequant storage usage | cleanup [--dry-run]
wequant schema
wequant labels
```

```bash
uv run wequant data bars --codes 600000.SH 000001.SZ --start 2024-01-02 --fields close adj_close
uv run wequant expr eval --form '["MA","adj_close",20]' --codes 600000.SH --start 2024-01-02 --json
uv run wequant strategy save my.json --id momentum --note "first version"
uv run wequant screen --strategy momentum --date 2024-06-28
echo '{"factors":[{"name":"mom","expr":["DIV","adj_close",["REF","adj_close",20]]}],"top_n":20}' \
  | uv run wequant backtest --strategy - --start 2016-11-07 --report
uv run wequant explain --run 0123456789abcdef --code 600000.SH --date 2024-06-28
```

Every command also takes `--json`, `-v`/`--verbose` (`-vv` for debug), `--profile`, `--home PATH` (the data root,
default `$WEQUANT_HOME`) and `--cache PATH` (panels go under `PATH/panel/`, default `HOME/cache`), after the command
name.

- **Output:** stdout carries the result. `--json` prints the result model exactly as `model_dump_json()` gives it, the
  same JSON the HTTP API returns; NaN and infinity are `null`. Logs and errors go to stderr. When a command fails,
  stdout is empty, or with `--json` holds its `ErrorBody` (below); Ctrl-C included (`INTERRUPTED`, exit 130).
- **`--profile`:** times each stage (opening the store and the panel, each expression, the cross-section, the day
  loop, metrics, frames, archiving, rendering) and writes the table to stderr, or one `ProfileReport` JSON line with
  `--json`; the result on stdout is unchanged.
- **`--strategy S`:** a JSON file (a path with `/` or `\`, or ending in `.json`), `-` for JSON on stdin, or a saved
  version `ID` (the current one) or `ID@N`. `wequant strategy schema` gives the JSON Schema of a strategy and of the
  execution block.
- **Strategy files:** `strategy save` writes `$WEQUANT_HOME/strategies/<id>/<n>.json` once and never changes it;
  `meta.json` beside it indexes the versions (hash, time, note). Saving unchanged content adds no version; restoring old
  content adds a new version with the old hash; `archive` only hides a strategy from the list. A version file changed
  by hand is refused (`hash_mismatch`). The data root is not a git repository: back up `strategies/` yourself.
- **`screen`** is one decision day of the backtest's own path without holdings: the funnel (how many pass each level,
  alone and along the chain), every scored stock by rank with its factor percentiles, contributions and comparison
  values, and every other listed stock as a reject at the first level it fails. `explain` reads one stock from the
  same cross-section; with `--run` it adds the run's role, holding, action and next-day orders, and the date may be
  the decision day or its fill day.
- **`backtest`** archives the run under `$WEQUANT_HOME/runs/<id>/` unless `--no-save`; `--report` adds a Markdown
  report. The execution options are flat (`--price`, `--slippage-bps`, ...); only those given override the defaults.
  `runs` reads the archive: `show` adds daily rows (nav, benchmark, excess, drawdown, exposure) and returns by year and
  month, `report` gives the Markdown report `--report` would have attached, `rerun` repeats a run on its store version
  and compares the bytes, `day` shows one day's holdings, decisions and fills. A full exit's `requested` is null (the
  whole holding).
- **Version names:** each store version is named `YYYYMMDD.N` when it is made: its last trade date, then which version
  of that day (`20261111.2` is the second version whose data end on 2026-11-11), with a reason (a code with params, and
  its Chinese sentence: `每日更新`, `合并 BaoStock …`, `提交涨跌停检查`). The name never changes, whatever cleanup
  removes; a version written before names (store v1 to v3) reads as its day and its own number with the reason `早期版本`.
  `data status` keeps `versions` (the ids, oldest first) and lists them in `version_list`, newest first, as {id, name,
  reason, last trade date, created at, pinned};
  every result that reports a `data_version` also gives `data_version_name` (runs: null once their version is gone).
  Requests still take the integer `data_version`.
- **`labels`** gives the Chinese name and one sentence of every code the operations return: warnings (a template whose
  `{param}`, `{param:.1%}` or `{param:,.2f}` placeholders are the warning's params, with optional clauses), data_issues
  kinds and actions, metrics, metric reasons and units, funnel kinds, order statuses and reasons, sell reasons,
  delisting treatments and kinds, anomaly classes and levels, error codes, exit codes and version reasons. English
  stays in the `text` fields for logs; a test keeps the tables and the code base's codes one to one.
- **`data calendar`** lists a store version's trading days in a range, with its first and last; **`data securities`**
  finds codes by a code prefix in any case (`600`, `600000.sh`) or part of a name, in code order, `--limit` of them
  (20 by default, at most 100) with the total.
- **Anomalous data:** `--anomalies flag` (the default) uses every value and reports what the result read
  (`data_anomaly`, `runs anomalies`). `exclude_day` reads error-level anomalous days as missing, and suspicious ones too
  with `--exclude-suspicious`. Excluding is a robustness check of whether a result rests on disputed data, not a
  point-in-time rule: some anomaly labels rest on the next day's exchange data.
- **`data verify`** keeps verification records under `$WEQUANT_HOME/verifications/`: what each source (BaoStock, the
  seed, an exchange, a data vendor, an announcement, a rule) says about a cell, who checked it (a person, or an agent
  and its model), how, the conclusion, the verified values and the level. `submit` takes a JSON list or JSON Lines
  (values in yuan, shares and percent, as the exchanges publish them); each record's id is the digest of its content,
  so a resubmitted record is not added again, and records are never changed or removed. Resolutions and `data_issues`
  cite them by id. This is the entry point for an agent that checks data; the checking itself (fetching from outside
  sources) stays out of the repository.
- **`data resolve`** shows and records the user's decisions in `$WEQUANT_HOME/resolutions/baostock.toml`, the merge's
  resolutions file: `list` filters entries and counts them by category and status; `approve` and `reject` set the status
  of every entry all the given selectors match (at least one), with a note on who decided and on what basis. They change
  only that file, rewriting just the chosen entries, never the store; the next merge applies the approved entries. An
  entry that takes `undetermined` needs evidence first: approving a selection with one refuses the whole decision.
- **`data delistings`** lists every delisted code with its kind, what classified it (the rule, or an entry of
  `$WEQUANT_HOME/overrides/delisting.toml` with its evidence and source) and how a holding is treated, with counts.
  **`data index-check`** compares each index's daily member count, as `member@` reads it, with its nominal size and
  exits 1 when any run of days is off.
- **Python:** the commands are thin wrappers over `wequant.service`, e.g.
  `data_bars(BarsRequest(codes=["600000.SH"], start="2024-01-02")).rows`.
- **`data bars`** gives the panel's values as an expression reads them: prices and amount in yuan, volume in shares,
  `adj_*` back-adjusted, masks as 1.0/0.0. A limit price is null both where the bar has no limit and where it is
  unknown; `limit_known` tells them apart (1.0 and 0.0).
- **`expr eval`** always computes from the store's first trading day, so the value on a day never depends on `--start`.
  `CS_*` operators rank among the given codes only.
- **`data check`** is read-only. `--commit` records the breaches and the check in a new store version under the writer
  lock and writes its report to `reports/check_limits_<last trade date>_v<version>.md`.
- **`schema`** gives one JSON Schema (2020-12) document of every operation's request and result model, of `ErrorBody`
  (the error body of the HTTP API) and of `ProfileReport`. `$defs` holds each model by name in alphabetical order and
  `operations` names each operation's request and result; requests are described as the operations accept them,
  results as they print them. The text form lists the operations, then each model with its description's first line.
- **Contract snapshot:** `frontend/contract/service-models.schema.json` is the output of `wequant schema --json` and the
  only file the backend writes under `frontend/`; the frontend generates its TypeScript types from it. Whenever a
  service model changes, regenerate it in the same commit:
  `uv run wequant schema --json > frontend/contract/service-models.schema.json`. `tests/service/test_contract.py` fails
  until it matches.

Exit codes (`wequant.service.Exit`):

| Code | Name | Meaning |
| --- | --- | --- |
| 0 | `OK` | success |
| 1 | `PROBLEMS` | a check found something to act on: `data check` found breaches the store does not record, recorded breaches that are gone, or no current limit check; `data index-check` found days off an index's nominal size; `data update` stopped at conflicts waiting for a decision or at BaoStock rows that fail the checks (the store is unchanged) |
| 2 | `USAGE` | bad arguments or input: a refused expression or strategy, a malformed `ID@N`, a changed version file, a date that is not a run's decision or fill day, an invalid verification record (none of the submission is added), a malformed resolutions file, a decision without a selector or one that would approve an `undetermined` entry (nothing is changed) |
| 3 | `NOT_FOUND` | no store, store version, code, trading day, saved strategy or version, run, stock pool, index members, or resolutions file to decide in |
| 4 | `UNREACHABLE` | a data source cannot be reached or logged in to, or its package is not installed (`source_missing`); the store is unchanged |
| 5 | `LOCKED` | another writer holds the store lock, a strategy's lock, the verification records' lock or the resolutions file's lock, or another BaoStock session holds `raw/baostock/.lock`; or another program kept a file open through every try (`file_in_use`, nothing changed); try again later |
| 70 | `INTERNAL` | a bug (the traceback is on stderr), or the cli extra is not installed |
| 130 | `INTERRUPTED` | Ctrl-C, or a cancelled run |

A failure's `ErrorBody` holds `exit`, `name`, `message`, `detail` and `complete`. Each detail has a stable `code`
(`unknown_key`, `missing_key`, `wrong_type`, `not_a_choice`, `out_of_range`, `requires`, `duplicate_name`,
`reserved_name`, `bad_ref`, `hash_mismatch`, `not_a_decision_day`, the expression codes such as `unknown_field` or
`future_function`, the NOT_FOUND codes `no_store`, `version_not_kept`, `unknown_code`, `not_a_trading_day`,
`unknown_strategy`, `unknown_version`, `unknown_run`, `no_stock_basic`, and `source_unreachable`, `source_missing`,
`store_busy`; `wequant labels` gives each its Chinese), its `loc` in the request (e.g. `["strategy", "filters", 2,
"expr"]`), inside an expression its `path`, and a `hint`: the broken rule in one Chinese sentence that says what is
missing and how to fix it (e.g. `requires` at `top_n`: a held count needs an enabled factor), for the codes that cover
several rules (`wequant/service/hints.py`); `hint` is null when the code's general sentence in `wequant labels` says it.
One failure reports every field error at once; `complete` is false when rules that relate fields to each other could
not run yet because a field failed.

## The HTTP API (`wequant serve`)

```bash
uv sync --extra server                       # fastapi, uvicorn and baostock (the dev group includes them)
uv run wequant serve --home /path/to/home    # http://127.0.0.1:8731, until Ctrl-C
```

- **One rule for every route:** operation `<name>` (as listed by `wequant schema`) is `POST /api/<name>`; the JSON body
  is its request model (`{}` or an empty body for all defaults) and the response is its result model, byte for byte
  what `wequant <command> --json` prints (without the final newline). The snapshot
  `frontend/contract/service-models.schema.json` carries each operation's `method` and `path`. Adding an operation needs
  no change in `wequant/api/`.
- **Errors:** the body is the ErrorBody the CLI prints, with the status: USAGE 422 (a malformed body or invalid fields
  included, located like pydantic), NOT_FOUND 404, UNREACHABLE 503, LOCKED 409, INTERNAL 500. A check that finds
  problems (`data check`, `data index-check`) is a 200 with `ok: false`.
- **One resident process:** evaluated expressions stay in memory between requests (`--cache-limit` GB, default 8);
  panels come from the on-disk panel cache (`--cache`). Each request runs in a worker thread, so a backtest does not hold up others. A client that
  disconnects cancels its backtest, which then archives nothing. Writes take the same locks as the CLI (409 when busy).
- **Background jobs (S5.2):** `jobs_start` with `{"kind": "backtest", "request": <BacktestRequest>}` queues a job and
  returns its JobInfo (id, state, place in the queue, fraction done, stage code and params, and the stage as one
  Chinese sentence). The request is checked at once (errors located under `request`), and a null `data_version` is
  pinned to the version current then, so a version committed while the job waits or runs changes nothing. A backtest
  job runs in a thread of the server and shares its warm panel and expression caches, so it takes as long as
  `POST /api/backtest`; the daily update (`{"kind": "data_update"}`) runs in a worker process of its own. One job
  runs at a time and at most one uses BaoStock, while the others wait in order.
  `GET /api/jobs/{id}/events` streams the job's JobInfo as server-sent events (`event: job`), one per change, and ends
  once the job has finished. `jobs_list`, `jobs_show` and `jobs_cancel` take `{"id": n}` (`jobs_list` none).
  `jobs_result` returns a succeeded job's result byte for byte as the operation run directly would, a failed or
  cancelled job's ErrorBody with its status, and NOT_FOUND `job_unfinished` before then. Cancel stops a queued job
  before it starts; a running one stops at its next check and leaves nothing behind, and a worker process still
  running 10 s later is killed. A worker that dies fails its job with its exit code (stage `crashed`), and an operation
  that raises fails it with an INTERNAL ErrorBody. Stopping the server fails the
  jobs it leaves unfinished (stage `interrupted`), and so does starting it after a crash. The CLI and the plain
  routes are unchanged. Job records live in `<home>/jobs/`, see `Database/README.md`.
- **Local only:** `--host` defaults to 127.0.0.1 and any other address prints a warning; there is no CORS. During
  frontend development Vite proxies `/api` to the server. `--port` defaults to 8731.
- **Token (P0):** other web pages open in the same browser must not reach the server, so it answers only requests
  that name it as their Host (`127.0.0.1:<port>`, `localhost:<port>`, `[::1]:<port>` or the `--host` address; 403
  `wrong_host` otherwise, on every path), and every `/api` request must carry this start's token in the
  `X-WeQuant-Token` header (403 `wrong_token`). A GET may give it as `?token=` instead, for the job event stream and
  download links; the access log shows it as `token=***`. A request that is not a GET must be
  `Content-Type: application/json` (415 `wrong_content_type`), except the file upload `PUT /api/imports/<name>`.
  The token is random at each start, or `$WEQUANT_TOKEN`, and is printed on stderr; `GET /api/token` returns it
  (`no-store`, no CORS headers, so only a page of this server can read it). The frontend reads it there by itself and
  reads it again when a request's token is refused (the server restarted):

  ```bash
  curl -s -X POST http://127.0.0.1:8731/api/labels -H 'content-type: application/json' -H "X-WeQuant-Token: $WEQUANT_TOKEN" -d '{}'
  ```
- **OpenAPI:** the generated document is at `/api/openapi.json`; there is no Swagger or ReDoc page, since those load
  their scripts from a CDN and stay blank offline. The schema snapshot remains the frontend's source of types.
- **The frontend at `/`:** the build in `--static DIR`, else `$WEQUANT_STATIC`, else the repository's `frontend/dist`.
  A file of the build is served as is and any other path outside `/api` gets its `index.html`. Without a build, `/`
  is a page saying how to build it; the API works either way. An unknown `/api/...` path is a 404 ErrorBody.
- **Demo home:** `uv run python -m tools.demo_home --out DIR [--seed N] [--scope ...]` writes a synthetic data root into a new
  directory: every board, two ST stocks, a suspension, a delisting, a new listing, limit-up and limit-down streaks, a
  bonus issue and a dividend, 000300.SH with synthetic members, data issues (one at error level), its limit check
  recorded and two saved strategies. Nothing comes from a real market. `--scope layered` holds every stock from
  2024-09-23 and only the index's members before (two scope layers); `--scope csi300` holds the members alone (S2.11).

## Daily update and stock names

```bash
uv sync --extra baostock
uv run wequant data update            # also a background job under wequant serve: jobs_start {"kind": "data_update"}
uv run wequant data names [--commit]  # "补充股票名称", once, from raw/baostock/meta/stock_basic.parquet
```

- **`data update` (S2.5)** fetches BaoStock's closed trading days after the store's last one and merges them as one
  version (reason "每日更新"). A day counts as closed once 18:00 has passed in Shanghai; missed days all come in
  together, and a day BaoStock has not published yet ends the fetch normally (`status: not_published`, or `updated`
  with `waiting` set). A second run with nothing new makes no version (`up_to_date`). Each day costs two requests
  (the day's snapshot of every SH/SZ stock and its adjustment events); the calendar, stock_basic and each offered
  index's bars and member list one per update, and a code new to the store or without a factor file one more.
- The fetched responses go to the raw layer (`daily/`, `daily_factor/`, `index/`, and `meta/stock_basic.parquet` and
  `meta/trade_dates.parquet` refreshed); the merge is the S2.4b one (`wequant.data.merge`): its checks write
  `data_issues` rows by level and never correct silently, and approved resolutions apply. A conflict without an
  approved resolution becomes a proposed entry in the resolutions file and stops the update with the store unchanged
  (`status: conflicts`, exit 1) until it is decided (`wequant data resolve`). Names and official listing and
  delisting dates come in with each update, and the offered indexes (CSI 300 `000300.SH`, CSI 500 `000905.SH`) get
  the new days' bars and members: BaoStock's member list as of the last new day, dated L, grows the spans current on
  the store's last day while their code stays a member (to the day before L once it left) and starts spans for new
  members on L. Other indexes' stored bars and members (CSI 800, CSI 1000, CSI All Share) stay as they are and are no
  longer updated.
- **A data root's scope (S2.11):** when its widest layer is not every stock, the update keeps only the stocks with
  bars, the members of its indexes on the last new day and its listed stocks (factors only for those). A new member
  without bars then gets its history from the layer's first day as a version of its own (reason 补新调入成分股,
  `UpdateResult.joined`). A scope of a short list alone fetches each stock's new days instead of each day's
  cross-section when that costs less (0.8 s a stock against 60 s a day, measured 2026-11-14: under 75 stocks a day).
- **Failures leave the store as it was:** BaoStock unreachable or refusing the login is exit 4
  (`source_unreachable`), the baostock package not installed exit 4 too (`source_missing`, its hint says how to install
  it; a build does not wait to reconnect for it), another writer or BaoStock session exit 5 (`store_busy`), cancel exit 130; a day already
  fetched stays in the raw layer and is not fetched again. The update holds `raw/baostock/.lock`, as the backfill does,
  so one BaoStock session runs at a time.
- **Names:** `securities` has `name`, `list_date` and `delist_date` (official, from BaoStock's stock_basic; null when
  unknown). `data names` fills them for the current version's codes from the raw stock_basic file and, with
  `--commit`, writes them as one version (reason "补充股票名称"); the daily update refreshes them. A code with an
  official listing date reads its official delisting date (null: still listed); one without approximates the day from
  its data. Results that list stocks name them as the newest version does: screen rows and rejects, explain, a run's
  orders, holdings and decisions, and `data bars` (`names`); `data securities --query` matches names.

## Stock pools and a strategy's scope

```bash
uv run wequant pools list | show ID | delete ID
uv run wequant pools save 600519.SH 000001.SZ --name 自选 [--id ID]   # a new pool, or pool ID renamed and refilled
uv run wequant pools parse "600519 平安银行 sh.600000"                  # or --file list.csv
uv run wequant pools from-index 000300.SH                             # CSI 300 or CSI 500 members, to start from
uv run wequant pools export ID > 自选.csv ; uv run wequant pools import 自选.csv --name 副本
```

- **Scopes (round 3):** a strategy reads all SH/SZ stocks, the members of an offered index (`pool.index`: CSI 300
  `000300.SH` or CSI 500 `000905.SH`) on each decision day, or a fixed list of stocks (`pool.stocks`); `labels`
  lists them in order (`scopes`), so the frontend shows what the backend offers. An index and a list together are
  refused (`requires`). A list is the scope itself: the funnel's `universe` level (范围) is the universe and the
  list, right after the bars, and no later level repeats it. Boards, ST, the delisting period and listing days apply on top as before. CSI 800 (`000906.SH`), CSI 1000
  (`000852.SH`) and CSI All Share (`000985.SH`) are older options: strategies and archived runs that use them validate
  and run as before where the store has their members, with the warning `legacy_index` (param `name`: the index's
  Chinese name), and are never offered again.
- **The delisting period (S2.10a):** `pool.exclude_delisting` (剔除退市整理期, on in the templates and new
  strategies; off when a saved strategy or an archived run lacks it, so they rerun byte for byte) leaves out a stock
  in its delisting period (退市整理期) on the decision day: the last N bars of a stock whose final name carries 退 and
  that has a delist_date, suspended days not counted, N by the rules in force on its last bar (30 trading days from
  2012-07-07, 15 from 2020-12-31, none before; `wequant/rules/delisting.toml` names the sources). The exchange
  announces the decision before the period and the stock trades under its 退 name during it, so the rule reads only
  what was public on each day. Delistings on trading measures (price, market value, volume) have had no period since
  2020-12-31 and are left to the rest of the strategy. The funnel gains the pool step `exclude_delisting`, the
  decision chain says 处于退市整理期（第 k/N 天）, and data without stock names cannot tell the period: the warning
  `delisting_unknown`. BaoStock drops a stock's ST flag when its period starts, so 剔除 ST alone lets these stocks back
  in during their last falling days.
- **Stock pools** are files under `<home>/pools/<id>.json` (id, name, codes in the user's order without repeats,
  created and modified times): the user's data, never in the repository. `pools parse` reads a pasted list or a file's
  text, split at line breaks, commas, spaces, tabs and semicolons; each item is a code (`600519`, `600519.SH`,
  `sh600519`, `sh.600519`, `SH600519`) or a stock's current name (exact). Every item ends up in exactly one place: the
  stocks found (in order, each once), `duplicates`, or `unparsed` with its reason (`not_found`, `ambiguous` with the
  candidates, `beijing`, `not_a_stock`, `header`). `pools export` writes CSV (a header row, then code and name; UTF-8
  with a byte order mark so spreadsheet programs read the names) and `pools import` reads it back as a new pool.
- **A strategy keeps its own copy:** `pool.stocks` holds the codes themselves, and the pool they were copied from
  (`pool_id`, `pool_name`, shown only), so a saved version's hash (D16) and an archived run name the exact list.
  Changing or deleting the pool later leaves strategies as they were; `strategy validate` and `strategy show` report
  `pool_drift` (codes added to and removed from the pool since) for the user to decide. Listed codes the data lacks
  are a warning (`stocks_not_in_data`), not an error. The summary reads 在自定义股票池“自选”（120 只）中…

## Strategy templates and indicators

```bash
uv run wequant strategy templates      # starting points for a new strategy, each a whole valid strategy
uv run wequant expr indicators         # every indicator a condition or factor can use, with the days the data has
```

- **`strategy templates` (S3.8):** six starting points built from prices and volumes only (20 日动量, 低波动, 短期反转,
  成交活跃的动量股, 长期均线之上的动量股, 沪深300里的低波动), each with a plain Chinese name, two or three sentences on
  what it does and when it may or may not work (no return figures), the whole strategy on an offered scope and its
  summary sentence. They live in `wequant/service/templates.py`.
- **`expr indicators` (S3.8, F-07):** every panel field and family parameter of `wequant.expr`'s vocabulary, the planned
  fields (`turn`, refused by expression checks with `not_available` until the BaoStock merge), and the common
  indicators built from fields (`change_N`, `volatility_N`, `avg_amount_N`, `vs_ma_N`, `from_high_N`), each with its
  expression form, Chinese name, unit (yuan, shares, fraction, ratio, trading_days, bool), category (`labels`
  `indicator_categories`), one sentence, whether it needs the BaoStock merge (S2.4b: ST, turnover), whether it is an
  older index's membership, and the first and last day the store version has a value for it (a common indicator's
  first day counts its lookback).

## Weekly and monthly bars (S4.8)

`["WEEK", expr]` and `["MONTH", expr]` compute expr on weekly or monthly bars and give its value back on the trading
days, so weekly and daily conditions combine as any others do (`["AND", ["WEEK", ...], ["GT", "close", 5]]`).

- **Bars:** a week is Monday to Sunday, a month a calendar month. A stock's bar takes its first open, highest high,
  lowest low, last close and summed volume and amount over the days it traded in the period (the amount is unknown
  when a traded day's is); its preclose is its previous bar's close (the first bar's: its first day's daily preclose);
  the `adj_` fields come from the back-adjusted days. A stock that did not trade in a period has no bar there, and
  REF, MA, SMA, HHV, COUNT and the other time-series operators count bars, skipping it as they skip a suspended day.
- **Back on the days:** a period ends on the day whose next trading day falls in another period, the rule the
  rebalance schedule follows, so a weekly value includes the week exactly on the weekly decision days. That day and
  the days after it, up to the next period's end, read the period; nothing reads a period before it ends. A stock reads
  its latest bar among the ended periods; a day without its own bar reads nothing.
- **The store's last day:** its next trading day comes from BaoStock's published calendar when the raw layer has it,
  else it is estimated as the next weekday (as `strategy schedule` counts). When only an estimate says the period goes
  on, the period waits and screen and explain warn `week_open` / `month_open`; a backtest never decides on its last day.
- **Inside a period** only `open high low close preclose volume amount` and their `adj_` versions can be read
  (`period_field` refuses ST, limits, list days, delisting, members, boards, the factor and stock lists), periods do not
  nest (`period_nested`) and cross-sectional operators are refused (`period_cross_section`): a rank is taken among a
  decision day's pool, so it goes outside, as in `["CS_RANK", ["WEEK", ...]]`.
- **Lookback:** a period counts 5 (week) or 23 (month) trading days a bar, plus the period a day inside the next one
  reads: `["WEEK", ["HHV", "high", 9]]` reaches 49 trading days back.
- **Explanations:** explain's steps name the week or month each weekly or monthly value came from (`periods`: its
  last trading day), screen names it per condition, factor and formula, and `labels.periods` gives the page's words
  (周线（截至 … 那周）). The funnel is unchanged.
- **Cost:** the bars are built once per store version and field from the panel cache's daily arrays and kept there
  (`cache/panel/<key>/week-<field>.npy`), the first week of a panel starting inside one remade from its own days. A
  strategy without WEEK or MONTH runs exactly as before.

## TDX-style formulas (S4.1)

```bash
uv run wequant formula check --text "N:=9; XG: C>MA(C,N);" --period week   # tree, lines, errors and warnings
uv run wequant formula trial --text "..." --period week --code 600000.SH  # every line on one stock's bars
uv run wequant formula format '["GT","adj_close",5]' close             # trees (JSON, or a field name) as text
uv run wequant formula vocab                                               # functions, fields, refused names, examples
```

- **Where:** every expression of a strategy (universe, conditions, factors, the weight formula) can be a formula
  object `{"text": ..., "period": "day" | "week" | "month"}` instead of a tree. The backend compiles the text (a
  weekly one under WEEK) and returns `tree` with it; a tree sent with the text is ignored. A strategy's hash and its
  runs' ids follow the trees, so comments, blanks and variable names change neither, and runs archive trees only.
  Saving keeps each version's text: a version whose text alone changed is a new version with the hash of the one
  before. A saved version whose text now compiles to another tree reads with `formula_recompiled`.
- **Syntax:** `NAME:=expr;` lines, `NAME:expr;` outputs (drawing styles after a comma are ignored), `{comments}`,
  `+ - * /`, `> < >= <= = <>`, `AND OR NOT` (`&&` `||` too), parentheses, the minus sign, calls; any case; full-width
  punctuation reads as ASCII. Constants (`N:=9`) serve as windows. The formula's value is its last output line (or its
  last unnamed line). A line may take a built-in name (`C:=...`): from there on the name is that line
  (`formula_shadows` warns).
- **Names:** C/CLOSE, O/OPEN, H/HIGH, L/LOW and PRECLOSE are back-adjusted (ratios, averages and KDJ come out as on
  TDX's forward-adjusted charts); RAW_CLOSE, RAW_OPEN, RAW_HIGH, RAW_LOW, RAW_PRECLOSE are unadjusted, for price levels
  (`adjusted_level` warns at a back-adjusted price compared with a constant). V/VOL is volume in lots (100 shares) and
  AMO/AMOUNT amount in yuan, as in TDX's function list; RAW_VOLUME is shares. Other fields go by their names (ST,
  LIST_DAYS, LIMIT_UP, ...); MEMBER('000300.SH'), BOARD('main'), EXCHANGE('BJ'), CODES('600000.SH', ...) and
  WEEK(x)/MONTH(x) are wequant's own. Functions named as in TDX map onto the operators (EXPMA → EMA, IFF → IF).
- **TDX's habits:** a comparison is 1/0; a number where a condition belongs is true when it is not 0; a condition in
  arithmetic is its 1/0. Conditions, the universe, sell and keep formulas need a condition as output
  (`formula_needs_bool`); factors and weights a number (a condition counts 1/0).
- **Refused:** TDX's future functions (`future_function`), functions whose data the store lacks (`formula_no_data`:
  financials, real-time quotes, share capital, chip distribution, dates, ...), the rest wequant has no operator for
  yet and drawing functions (`formula_unsupported`), unknown names with the nearest known one (`formula_unknown_name`).
  Each error names its line, columns and word (`ErrorDetail.position`, `FormulaIssue`) and a Chinese hint.
- **One difference from TDX:** HHV, LLV, MA and the other window functions are empty until a stock has N bars since
  the anchor; TDX's HHV and LLV take the bars there are. Only a stock's first bars differ (and SMA's start, which fades
  within about 30 bars); the help says so.
- **Trial:** each variable and output on each bar (a week, for a weekly formula: its last trading day and first), with
  the bar's prices as the formula reads them, VOL in lots, the unadjusted close, and `tdx` prices forward-adjusted to
  the store's last day for comparing levels with TDX's charts. A weekly trial leaves out a week not yet ended
  (`open_period`). A formula with a cross-sectional function ranks among every stock.

## Sell rules (S4.2)

A strategy's `sell` decides when holdings are sold; left at its defaults, a strategy runs exactly as before (the
rebalance engine). With any rule set it runs on the holding engine (`engine` holding), whose runs archive one more
file, `exits.parquet`.

- **Modes:** `rebalance` (default): a rebalance sells what is no longer chosen, and the rules sell on any day too.
  `rules`: being chosen only decides buys; holdings are sold by the rules alone, keep their slots, and free slots are
  filled at rebalances by rank (needs `top_n` and a rule that sells). Weights follow the strategy's weighting and band
  in both modes: with band null a kept holding is not resized.
- **Rules,** each checked at every close and selling the whole holding at the next day's fill: `stop_loss`,
  `take_profit` (against the holding's cost), `trailing_stop` (against its highest close since bought),
  `max_hold_days`, and the sell formula `sell_when` (a condition, a formula with its period allowed). Prices are
  back-adjusted, so an ex-date never sets off a stop; a close exactly at a rule's level sets it off (within a relative
  1e-9, so a -10% limit down meets a 10% stop whichever way rounding leans). A sale that cannot fill (limit down, suspended) is tried again
  each day until it fills.
- **Holding back:** `keep_when` holds back the sell formula and rebalance sales, and the stops too with
  `keep_over_stops` (by default the stops win). `min_hold_days` holds back rebalance sales only. A holding a rule marks
  is neither kept nor bought again that day; `cooldown_days` keeps a stock sold from being bought again for that many
  trading days after its sale.
- **Cost and days:** a holding's cost is the average fill price of its run of days held (back-adjusted; commission
  and slippage are costs, not part of the price); a buy while held averages in, a sale leaves it, selling out ends it.
  Days held count from that run's first fill, that day being 1.
- **Causes:** a rule's sale has cause `stop_loss`, `take_profit`, `trailing_stop`, `max_hold` or `sell_formula`, with
  the day the rule first marked it (`first`) and the cost, close and peak in that day's unadjusted yuan.
- **The screen's holdings:** there is no tracked portfolio yet. `screen` with `simulate` plays the strategy's backtest
  to the day (by default from about a year before) and screens with what it holds: targets count the holdings, and
  `holdings` lists each one with its cost, days, peak and each rule's state, and whether it is sold next; the page says
  these are simulated. A strategy selling by its rules alone screened without them warns `screen_without_holdings`.
  explain on a holding-engine run gives the rules' states on the stock that day (`rules`).
- **Not done:** buying a backup the day after a rule's sale (the cash waits for the next rebalance), which would need
  a ranking on every day.

## Strategies as code (S4.9)

A strategy can be written as its whole JSON text instead of in the form: the same `StrategySpec` the form edits, every
field optional except the names and expressions of what is written. `docs/strategy-json.md` lists every field in
Chinese with its type, default and choices, and four complete examples (`wequant strategy code-reference --markdown`
writes it; a test keeps it in step).

```bash
uv run wequant strategy code-check my.json            # each issue with its line:column, Chinese text and fix
uv run wequant strategy code-check my.json --static   # without the trial on the data's last day
uv run wequant strategy save my.json --code --id kdj  # saved only without errors; the text kept byte for byte
```

- **Layers,** each with its state (`ok`, `errors`, `warnings`, `skipped`): `syntax` (strict JSON, with the slips of a
  pasted chat answer named one by one: code fences, full-width punctuation, comments, trailing commas, single quotes,
  `True`/`None`, raw line breaks in a string, `10%`...), `structure` (unknown keys with the closest one, also for a
  key written as its Chinese name; types, choices and ranges; missing keys), `formulas` (each formula compiled on its
  own, even when the structure has errors), `rules` (the core's checks across fields), `sanity` (valid but hardly
  meant: a weight cap that never invests fully, a weekly formula on daily rebalances, a stop within a day's move, a
  take profit of 20 meaning 2000%, an expression reading more days than the data has...) and `trial` (a screen on the
  data's last day: a filter that leaves none or turns none away, fewer targets than `top_n`, a factor mostly without
  a value). Errors block saving; warnings do not.
- **Places:** lines and columns from 1, columns in UTF-16 code units as the editor counts (an emoji is 2); formula
  positions use the same unit (`formula check`, `ErrorDetail.position`). An unknown key is placed on the key, a wrong
  value on the value, a missing key on its object's `{`, a formula's error on its word through the string's escapes
  (with `formula_position` inside the formula). `replacement` is JSON text to put in place of that span.
- **Saving:** a code version keeps its text in `<n>.code.json` beside `<n>.json`, which is the canonical form as for
  any strategy, so the hash, the run ids and the backtests are those of the same strategy saved from the form. A new
  version is kept when the text changes even if the strategy does not. A strategy is all code or all form
  (`mode_mismatch`); `show`, `list` and `versions` give its `mode`, `show` the `code`; a strategy file carries each
  version's `code`, which must read as that version's strategy on import.

## Index bars, rebalance days and order causes

- **`data index-bars`** gives indices' daily bars from the `index_bars` table, prices in index points, with each day's
  change from the index's previous stored close (the first day in the range included); codes without rows are listed
  in `missing`.
- **`strategy schedule`** gives a strategy's next rebalance days (default 3) on or after the store's last trading day,
  counted as a backtest from its anchor (else the store's first day) counts them. Days come from the store's calendar
  (`stored`), then BaoStock's published calendar in the raw layer (`calendar`, refreshed by each update), then
  weekdays (`estimated`: 按工作日估算，节假日可能调整).
- **Order causes:** every order of a run (`runs orders`, `runs day`, explain with a run) has a `cause` and its
  `cause_params`, from the run's own decision of the day before: `enter` (rank), `backup` (rank), `rebalance` (weight,
  drift), `exit_pool` / `exit_filter` / `exit_no_score` (step), `exit_rank` / `exit_slots` (rank, limit), `delisting`,
  and `unrecorded` when no decision row explains it. They are read from the archive's decision frames, so runs archived
  before round 2 have them too and the archive format is unchanged. `labels` gives each cause's Chinese template.

## The data root's folder and the first-run setup

```bash
uv run wequant setup status                       # the folder in use, where it comes from, whether setup is needed
uv run wequant fs places ; uv run wequant fs list PATH ; uv run wequant fs mkdir PATH NAME
uv run wequant data use-home PATH                 # use another folder that holds complete WeQuant data
uv run wequant data copy TO ; uv run wequant data move TO   # also background jobs: kind data_relocate
```

- **Which folder:** `--home`, else `$WEQUANT_HOME`, else the folder chosen last (kept in the user's settings outside
  any data root: `config.json` in `~/.config/wequant`, Windows `%APPDATA%\WeQuant`), else the system's default.
  `setup status` says which (`home_source`) and whether the folder holds data; without data it reports
  `needs_setup` and every other operation refuses with a Chinese reason (`no_store`), never a 500, so `wequant serve`
  starts on an empty or missing folder. `data status` gives the folder (`home`).
- **Browsing** (`fs places | list | mkdir`): the home folder, then the drives (Windows) or the root and the mounted
  disks, with free space; a folder's visible subfolders, each marked when it holds WeQuant data (with its size); a
  new folder. Only folders: a file's name or content is never returned. A missing folder is NOT_FOUND
  `no_directory`; one that cannot be read or a bad name is USAGE (`no_access`, `bad_name`, `exists`).
- **Changing it:** `data use-home` takes a folder only when it holds complete data (`not_a_data_root`,
  `data_root_incomplete` otherwise); with `--empty-ok` (`empty_ok`, the setup's 换一个文件夹) also a new or empty
  folder, made when missing, a folder with other files staying refused (`not_empty`). After switching to an empty
  folder, `data status` is `no_store` and `setup status` says `needs_setup`. `data copy` / `data move` (job kind `data_relocate`, with progress and cancel)
  check that the target is a new or empty folder outside the data root with room for the data (`not_empty`,
  `inside`, `no_space`), hold the writer lock (LOCKED `store_busy`, HTTP 409, while another writer has it), copy file
  by file (the panel cache is rebuilt, not copied), check every file and that the copy reads as the same version, then
  use it; a move then removes the old folder (on one disk it is simply renamed). Cancelled or failed, the old folder
  stays as it was and the target is left as found. The choice is remembered; `wequant serve` switches every later
  request to the new folder at once (fresh caches, the job queue too), without a restart.
- **The first-run setup's progress** (`setup save`: step, source, home, years, job_id, import_path; `--clear`) is kept
  in the same user settings, so the frontend can carry on after the browser is closed.

## First build, scope, history and your own data (S2.9, S2.11)

```bash
uv sync --extra baostock
uv run wequant data build-estimate --years 3 [--scope ...]   # stocks, days, requests, about how long; no request
uv run wequant data build --years 3 [--scope 000300.SH --scope 000905.SH] [--stocks 600519.SH ...]   # data_build
uv run wequant data backfill [--oldest 2000]      # earlier years, one version per three years (data_backfill)
uv run wequant data extend-estimate --scope all   # what a wider scope adds and about how long; no request
uv run wequant data extend --scope all            # a wider scope, newest years first (job kind data_extend)
uv run wequant data own-check FOLDER ; uv run wequant data own-import FOLDER   # your own files (data_own_import)
```

- **Scope (S2.11):** what a data root holds bars for, said like a strategy's scope: `--scope all` (every SH/SZ
  stock), one or both of `000300.SH` and `000905.SH` (every stock that was a member at some time in the window, so a
  backtest has no survivorship), and `--stocks` (a list, saved as a stock pool, `--pool-name`); the default is CSI
  300 + CSI 500. The calendar, stock_basic (names and official dates across the market) and both indexes' bars and
  member lists are fetched whatever the scope, so lists resolve against the whole market. The manifest keeps the scope
  in layers, widest first, each from its own first day; `data status` shows them (`scope.layers`, with Chinese
  labels), which strategy scopes they cover from which day (`scope.covers`), and the stocks held. Data roots made
  before S2.11, merged or imported hold every stock.
- **Beyond the data:** a strategy whose scope the data does not hold still validates, screens and backtests, with
  the warning `scope_beyond_data`, or `scope_beyond_data_before` when the layer holding it starts after the run's or
  screen's day. A saved run keeps these warnings, so they still show once the data is widened.
- **`data extend`** adds an index, every stock or a list: from the day before the data first holds it (or the last
  day), three years per version, newest first (reason 扩大数据范围：name（first–last）), the stocks it picks beyond
  those held on the segment's first day, back to the data's first day. Every layer from the day reached holds the
  addition, and a layer with the scope of the one before it folds into it. Nothing is fetched when the first layer
  already holds it (`covered`). The same command again carries on after a stop; a cancel keeps the segments made.
  `data extend-estimate` counts the stocks to fetch (new ones and those held only from a later day) and their time,
  from the stored member spans and stock_basic (else the stored securities).
- **`data build`** fills an empty data root from BaoStock with the last 1, 3 or 5 years of its scope up to the latest
  closed trading day, fetched stock by stock (measured 2.4 times as fast as a cross-section per day on 2026-11-14):
  first stock_basic and the CSI 300 and CSI 500 bars and members (member lists of each month's first trading day,
  dated by BaoStock's `updateDate`), then for each stock the scope picks one `query_history_k_data_plus` request for
  its rows over the window (prices, preclose, volume, amount, turnover, trade status, ST), and each code's whole
  factor history (`query_adjust_factor`). Every response goes to the raw layer first and the S2.4b merge then builds every
  table from the raw files on an empty base, with its checks and `data_issues`; one version, reason 首次建库. A data
  root with data makes no version (`exists`, no BaoStock session). A cancel leaves no version and keeps what was
  fetched, so the next run carries on and makes the same tables as one run straight through. It holds
  `raw/baostock/.lock` like the daily update: one BaoStock session at a time.
- **Progress:** a build or backfill job's `JobInfo.eta_seconds` is the time left at the job's own pace so far (null
  before its first fetch); a backfill's steps carry `first_year` and `last_year`; an import reports `own_read` and
  `own_commit`.
- **`data build-estimate`** gives the stocks, days, requests and seconds of a build of a scope from the speeds and
  member counts measured (reports `Database/reports/round3_*.md`, `s2.11_*.md`); stocks already in the raw layer cost
  nothing again.
- **`data backfill`** adds the years before the store's first day for the oldest layer's scope (an index's members of
  each segment), three years per version (reason 补齐历史 first–last), down to the start of `--oldest` (2000) or to
  the first member list of an index the scope names (`BackfillResult.floor`, `data status`'s `scope.backfill_floor`,
  stage `backfill_floor`), merging each segment like the build; a cancel keeps the segments already
  added and leaves no half segment. Cleanup never removes the version in use (S2.6), so a backfill running alongside
  is safe. The frontend starts it after a first build unless the user turns it off.
- **Your own data:** a folder with `bars.parquet` or `bars.csv`, one row per stock and day, with `code` (600000.SH),
  `date` (YYYY-MM-DD), `open`, `high`, `low`, `close` (yuan), `volume` (shares) and `amount` (yuan); optionally
  `preclose` (yuan; else the previous close, marked derived), `factor` (the back adjustment factor), `st` (1/0) and
  `tradestatus` (1 traded, 0 suspended); optionally `securities.parquet` or `securities.csv` with `code`, `name`,
  `list_date`, `delist_date`. `data own-check` writes nothing and reports each rule rows break (`labels`
  `own_rules`): `missing_columns` (cannot import), `unreadable` and `duplicate` (not imported), `price_order` (kept,
  flagged) and `no_list_date`. `data own-import` makes the first version of an empty data root (reason 导入自备数据,
  `store_exists` otherwise); dropped rows that have a code and a date and flagged bars go to `data_issues`
  (`own_row_dropped`, `own_price_order`); nothing is corrected. A cancel before the commit leaves no version.

## Storage

- **Settings** live in `<home>/settings.json` (`wequant settings show|set`): the run archive's size limit
  (`runs_limit_gb`, default 2), how many data versions cleanup keeps (`keep_versions`, default 5), the version in use,
  and the pinned versions and runs. A value that is not valid reads as its default, and `settings show` says why.
- **The version in use** (`wequant data use VERSION`; without VERSION, the current one again) is what every request
  without a `data_version` reads, jobs included; it survives restarts. `data status` gives `version_in_use` and
  `using_old_version`, plus `next_trading_day` and `update_due` (by the raw layer's BaoStock calendar).
- **Cleanup** keeps the newest `keep_versions` versions, the pinned ones (`data pin`), the one in use, and those a
  pinned run reads (`runs pin`); it runs after every commit the operations make (update, names, data check, import)
  and after settings or pins change. Display names never change. Saving a backtest removes the oldest unpinned runs
  beyond the archive's limit; `runs delete` removes one. Panels are kept for the version in use only.
  `wequant storage usage` gives the bytes of the current data, other versions, panels and runs, the limits and what
  cleanup would free; `storage cleanup` frees it now.
- **Exports and imports:** `data export` writes a version (its manifest and every file it reads) as a `.wqver` file,
  `runs export` a run with its strategy as `.wqrun`; the default place is `<home>/exports/`. The same content always
  gives the same file. `data import` adds a version as a new one, not the current one (reason 从文件导入; use it with
  `data use`); `runs import` archives the run byte for byte under its id (rerunning it needs its version here). Under
  `wequant serve`, `GET /api/exports/<name>` downloads an export and `PUT /api/imports/<name>` keeps an uploaded
  `.wqver` or `.wqrun` for the import operations (its path comes back).
- **Strategy files (S4.10):** a plain JSON file, as docs/strategy-json.md's 策略文件 describes. `strategy export ID`
  writes one strategy as itself (a strategy written as code: its text byte for byte) to `<name>.json`; several ids,
  or `--history`, write an array of `{name, mode, note, strategy, history}` to `策略-<date>.json`. `strategy import
  FILE` lists the strategies a file holds with each one's static check; `--pick 1,3` or `--all` saves them under new
  ids (a name taken gets " (2)"), all or none: one with an error saves nothing. The service takes the file's text
  (`strategy_import_preview`, then `strategy_import` with the picks, each renamable and in form or code mode); at most
  2 MB and 500 strategies. A round 2 `.wqstrategy` still imports; nothing writes one any more.
- **A data root of links is read-only:** a commit, an import, a version cleanup, an update's raw fetch and deleting a
  run first check that the folders they would write or delete in resolve inside the data root; a folder that links
  elsewhere (a view built with symbolic links onto another store) refuses with USAGE `outside_data_root`, and
  nothing elsewhere changes. Reads through the links work, and panels in a cache outside the data root are never
  pruned.

## Fetching BaoStock raw data

`tools/baostock_backfill.py` fetches BaoStock's raw data into `$WEQUANT_HOME/raw/baostock/`. It can be stopped and
resumed at any time and never writes the store. **While it runs, nothing else may use BaoStock, network tests
included:** BaoStock keeps one session per user, so another login ends the running one.

```bash
tmux new -s backfill
systemd-inhibit --what=sleep --why="baostock backfill" uv run --extra baostock python -m tools.baostock_backfill run
# detach: Ctrl-b d    reattach: tmux attach -t backfill
```

- **Progress:** `uv run python -m tools.baostock_backfill status`, or `tail -f $WEQUANT_HOME/logs/baostock_backfill.log`.
  The log has one line per file with its rows, the seconds spent waiting for BaoStock (server) and the rest (local).
- **Stop:** Ctrl-C in tmux, or `kill -TERM <pid>`. It finishes the current file, logs out and exits 0.
- **Resume:** run the same command again.
- **Report:** when it has finished, run `uv run python -m tools.baostock_backfill report` (local files only).
- **Refetch:** `uv run --extra baostock python -m tools.baostock_backfill refetch 2020-06-17 2020-07-21` fetches those
  days again into `raw/baostock/refetch/` and never touches `daily/` or `progress.json`. `run` and `refetch` hold
  `raw/baostock/.lock`, so neither starts while the other is running (exit code 5).
- **Compare:** `uv run python -m tools.baostock_backfill compare [--rows resolutions.toml] [--out FILE]` compares each
  refetched day with its `daily/` file row by row; `--rows` adds whether each listed row's problem reproduces.
- **Sleep:** `systemd-inhibit --what=sleep` needs an active desktop session. From a non-interactive shell, use `--what=idle`.

## Merging BaoStock into the store

`tools/baostock_merge.py` merges the raw days into the store as one version. These conflicts need your decision, each
an approved entry in `$WEQUANT_HOME/resolutions/baostock.toml` (its header explains the format); while one lacks it, the
merge writes nothing and its report lists the conflicts awaiting a decision, those without any entry first:

- `price_mismatch`: open, high, low or close differ from the store's bar; `preclose_odd`: BaoStock's exchange preclose
  is not whole fen.
- `stale_volume`: a suspended row (tradestatus 0 and amount 0; tradestatus 0 alone is not enough) carries a volume.
- `volume_truncated`: on a day whose snapshot looks cut (at least 3% and 10 of an exchange's traded rows short of the
  seed's volume by over 0.1%), a volume short of the seed's.
- `amount_carried`: the amount repeats the code's previous bar to the fen while the volume differs, unless the seed's
  amount agrees.
- `average_price`: amount / volume outside [low, high] of the bar as its price entry leaves it.

Each bar gets at most one of the last four, in that order. Volumes and amounts count auction trading only, as BaoStock
and the data vendors do: block and after-hours trades are excluded, so an exchange's all-trades total can be slightly
higher. On days the store already has, a BaoStock volume more than one lot (100 shares) away from the store's is
recorded as `volume_mismatch` (BaoStock's kept); within a lot the sources agree, since they round to it.

```bash
uv run python -m tools.baostock_merge propose        # add a proposed entry for each conflict; reads only
uv run wequant data resolve list                      # review, then approve or reject with a note
uv run wequant data resolve approve --category GROUP --note "who decided, and on what basis"
uv run python -m tools.baostock_merge run            # dry run with the approved entries applied
uv run python -m tools.baostock_merge run --commit   # one version, its report in $WEQUANT_HOME/reports/
```

- **Proposals:** a price mismatch takes the prices of the source whose close the next trading day's exchange preclose
  repeats; it is `undetermined` (outside evidence needed, never approved) when the closes are equal, neither repeats,
  the preclose is missing or an adj_factor step lies between, and gets no proposal until that day's snapshot is fetched.
  A stale volume builds no bar; a truncated volume takes the seed's volume and amount; a carried amount takes the seed's
  when its bar has the same volume and passes the check. An average-price conflict takes the store's amount, or its
  volume and amount, when the store's bar passes the check, and otherwise a null amount. A preclose off the fen is
  `undetermined`. After changing a price entry, run `propose` again: amounts are checked on the prices it takes.
- **Record:** each applied entry is one `data_issues` row (`resolved_baostock`, `_seed`, `_null`, `_no_bar` or
  `_corrected`, the last with values from verification records) whose detail holds the fields, the store's values before
  the cell's first resolution, BaoStock's values, the values after, the category, level, verification ids and evidence.
  Its kind follows the level: the conflict kind for an error (contradicted the exchange, corrected), `price_noted` /
  `volume_noted` for a notice, `price_unverified` / `volume_unverified` for a suspicious one. The report also lists
  approved entries that met no conflict.
- **Flags:** every merge recomputes, over all bars, `close_preclose_off` (a close the next bar's exchange preclose does
  not repeat with no factor step between; suspicious) and `snapshot_truncated` (every bar of an exchange-day where at
  least 5% and 20 of such closes are off: the source's snapshot looks cut and no second source decides).
- **Null amount:** unknown, never 0. The panel shows NaN and operators and expressions skip it.
- **turn:** BaoStock's turnover in percent, kept on its bars; seed and BJ bars have none.
- **Memory:** a merge whose bars gain a column rewrites every year of bars; on the full store its commit peaks near 8 GB.

## Data checks and reports

These tools read the store under `$WEQUANT_HOME` (or `--home`). Without `--commit` they write nothing there: the report
goes to stdout (redirect it to keep it), or to `--out FILE` for the `tools` jobs. `--commit` writes a new store version
under the writer lock and its report to `reports/<tool>_<last trade date>_v<version>.md`, so never run it while another
writer (an import or a merge) is running.

```bash
uv run python -m tools.baostock_merge copy-store /tmp/wequant-copy   # copy the current snapshot, no lock
uv run python -m tools.baostock_merge run --home /tmp/wequant-copy --raw $WEQUANT_HOME/raw/baostock   # dry run
uv run wequant data check                                            # price-limit check, dry run
uv run python -m tools.panel_report --cache /tmp/wequant-cache       # panel timings, day status, limit masks
uv run python -m tools.ops_report --cache /tmp/wequant-cache         # operator speed and TDX comparison values
uv run python -m tools.metrics_report                                # metrics of index buy-and-hold
uv run python -m tools.expr_report --cache /tmp/wequant-cache        # expression timings, cache hits, equality with operators
uv run python -m tools.account_report --cache /tmp/wequant-cache     # buy-and-hold through ex-dates, account invariants, speed
uv run python -m tools.backtest_report --cache /tmp/wequant-cache    # no signal, buy-and-hold, speed, typical strategies
uv run python -m tools.runs_report --cache /tmp/wequant-cache        # one run saved, loaded, re-run byte for byte, indexed
```

The backtest and run archive reports open with the store version, the code version, the start time (ISO 8601 with
its UTC offset) and a summary table of every check: PASS or FAIL and what it measured, such as seconds, bytes or
whether a re-run was byte-identical. The sections below give the details.

Run `wequant data check --commit` again after every import: the panel applies the voids it records. Panels are cached
by store version under `$WEQUANT_HOME/cache/panel/`. The cache is derived data and can be deleted at any time.

## Backtest assumptions

- **Fills:** an order fills at the next trading day's raw open (`Execution(price="open")`).
- **Limits:** a buy is refused when the fill price is at the up limit, a sell when it is at the down limit.
- **Costs:** commission of 0.03% per order (at least 5 yuan), stamp tax and transfer fee as dated in
  `wequant/rules/rules.toml`, and slippage of 0.1% per side by default (`Execution(slippage_bps=10)`). Slippage is a
  cost on the trade value; it moves neither the fill price nor the limit checks.
- **Volume:** no cap on a fill's share of the stock's traded amount that day; the `capacity_*` metrics report it.
- **Corporate actions:** simulated with the adjustment factors, i.e. dividends are reinvested and dividend tax is
  ignored.
- **ST stocks:** on the seed store ST status is unknown, so ST stocks get the normal price band.
- **Halts:** a stock without a bar stays valued at its last close; one held more than 20 trading days without a bar is
  reported (`stale_holdings`).
- **Delistings:** `--delisting auto` (the default) writes a forced delisting down to zero, cashes a merger or
  privatisation at its last close without costs, and holds a long suspension. Until official delisting dates are in
  the store, the day comes from the data's last date and every delisting is written down (`delisting_approximate`).
  `--failure-recovery` returns a share of the last close for sensitivity checks; `hold` treats delistings as before.
  The result lists the delisted holdings it handled.
- **Anomalous data:** used and reported by default; see `--anomalies` above.
