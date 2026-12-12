"""Export a WeQuant home to the App's data format (docs/app-format.md), and check the export against the panel.

    python -m tools.app_export.export --home H --out DIR     write a new version of the App data directory DIR
    python -m tools.app_export.compare --home H --app DIR    the Rust reader's matrices against the Python panel
    python -m tools.app_export.measure --app DIR             disk use by field and year, open times cold and warm
    python -m tools.app_export.fixture                       regenerate crates/wq-store/tests/fixtures/demo-small

Only reads the home (its panel cache goes to --cache, never into the home); writes only the App directory.
"""
