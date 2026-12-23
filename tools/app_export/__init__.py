"""Export a WeQuant home to the App's data format (docs/app-format.md), and check the export against the panel.

    python -m tools.app_export.export --home H --out DIR     write a new version of the App data directory DIR
    python -m tools.app_export.trading_days --home H --app DIR    write its trading calendar alone
    python -m tools.app_export.compare --home H --app DIR    the Rust reader's matrices against the Python panel
    python -m tools.app_export.measure --app DIR             disk use by field and year, open times cold and warm
    python -m tools.fixtures store                           generate crates/wq-store/tests/fixtures/demo-small
    python -m tools.app_export.retention --home H --cache C --out DIR    the disk the four kept versions take

Only reads the home (its panel cache goes to --cache, never into the home); writes only the App directory.
"""
