"""Stands in for the baostock package in the browser tests: scripts/e2e.mjs puts this folder first on PYTHONPATH, which
the server and the workers it starts for its jobs inherit. No test may reach BaoStock, so importing it is an error; not
a connection error, after which a build waits and connects again."""

raise RuntimeError("测试里不许连接 BaoStock")
