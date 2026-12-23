"""The App's merge of BaoStock raw data in Python, as the answer crates/wq-data's merge is checked against.

    flags.py       the data_issues kinds the App adds, the checks raising them and what their detail holds
    screen.py      one day's snapshot rows checked: skipped and recorded, never a stop
    factors.py     the factor data of the codes to rebuild checked
    reference.py   merge(store, raw_root, days, factor_codes): wequant's plan_merge with the App's rules around it
    scope.py       which days of which stocks the data scope owes
    histories.py   the first version, earlier years, a wider scope and new members, from stocks' histories

python -m tools.fixtures merge writes the synthetic cases (tools.diff.merge_fixtures).
"""
