import { useQueryClient } from "@tanstack/react-query";
import { lazy, Suspense, useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { unread, useCall } from "./api/client";
import { ApiError, backendState } from "./api/http";
import { AboutDialog } from "./components/AboutDialog";
import { Header } from "./components/Header";
import { BackendDown } from "./components/Problem";
import { setBook, useLabels } from "./labels";
import { usePrefs } from "./prefs";
import { href, useRoute } from "./router";
import { tx } from "./text";
import { UiContext } from "./ui";
import { TodayPage } from "./pages/today/TodayPage";
import { updates } from "./update";
import { UpdateBar } from "./update/UpdateBar";

// One chunk per page: klinecharts loads with the stock and picks pages, echarts with the backtest page.
const DataPage = lazy(() => import("./pages/data/DataPage").then((m) => ({ default: m.DataPage })));
const StockPage = lazy(() => import("./pages/stock/StockPage").then((m) => ({ default: m.StockPage })));
const PicksPage = lazy(() => import("./pages/picks/PicksPage").then((m) => ({ default: m.PicksPage })));
const BacktestPage = lazy(() => import("./pages/backtest/BacktestPage").then((m) => ({ default: m.BacktestPage })));
const StrategyPage = lazy(() => import("./pages/strategy/StrategyPage").then((m) => ({ default: m.StrategyPage })));
const SetupPage = lazy(() => import("./pages/setup/SetupPage").then((m) => ({ default: m.SetupPage })));

export function App() {
  const prefs = usePrefs();
  const [about, setAbout] = useState(false);
  const closeAbout = useCallback(() => setAbout(false), []);
  const route = useRoute();
  const down = useSyncExternalStore(backendState.subscribe, backendState.get);
  const client = useQueryClient();
  setBook(useLabels());
  // A data folder without data: every page leads to the first-run setup, which stays open until it is finished. No
  // page shows before the answer, so none asks an empty folder for its data (a 404 there).
  const setup = useCall("setup_status", {});
  // When that does not read, the data status tells whether the folder has data: without, the setup opens all the same
  // and says what failed; with data the pages are right, and the status bar says it.
  const unknown = unread(setup);
  const data = useCall("data_status", unknown ? {} : null);
  const noData = unknown && data.error instanceof ApiError && !!data.error.body.detail?.some((d) => d.code === "no_store");
  const needsSetup = setup.data?.needs_setup === true || noData;
  const loading = <main className="page"><p className="note">{tx.app.loading}</p></main>;
  // The page boundary below is keyed by the page shown: a page whose code is still loading never keeps the last page
  // mounted (hidden), to come back with its state when the user returns before it loaded. Each page opens as new; the
  // setup, which every page leads to until it is finished, stays the same one (its choices kept) whatever is clicked.
  const shown = route.page === "setup" || needsSetup ? "setup" : route.page;
  useEffect(() => {
    if (needsSetup && route.page !== "setup") location.replace(href.setup());
  }, [needsSetup, route.page]);
  // The desktop app checks for a newer version now and once a day (src/update/flow.ts).
  useEffect(() => updates?.start(), []);
  const retry = () => {
    backendState.reset();
    void client.resetQueries();
  };
  return (
    <UiContext.Provider value={{ dev: prefs.dev, conv: prefs.conv, look: `${prefs.theme}/${prefs.conv}` }}>
      <div className="app">
        <Header page={route.page} locked={needsSetup} {...prefs} />
        {down ? (
          <BackendDown onRetry={retry} />
        ) : (
          <Suspense key={shown} fallback={loading}>
            {route.page === "setup" || needsSetup ? (
              <SetupPage folder={route.page === "setup" ? route.folder : null} />
            ) : (unknown ? data.isPending && !unread(data) : setup.isPending) ? (
              loading
            ) : route.page === "today" ? (
              <TodayPage />
            ) : route.page === "strategy" ? (
              <StrategyPage route={route} />
            ) : route.page === "picks" ? (
              <PicksPage route={route} />
            ) : route.page === "backtest" ? (
              <BacktestPage route={route} />
            ) : route.page === "stock" ? (
              <StockPage key={route.code} route={route} />
            ) : (
              <DataPage key={`${route.code}/${route.date}`} route={route} />
            )}
          </Suspense>
        )}
        {updates && <UpdateBar updates={updates} />}
        <footer className="app-foot">
          {/* Needs no backend: it opens even when the backend is down or the data folder is not set up. */}
          <button type="button" className="link-btn" aria-haspopup="dialog" onClick={() => setAbout(true)}>
            {tx.about.footer(__APP_VERSION__)}
          </button>
        </footer>
        {about && <AboutDialog onClose={closeAbout} />}
      </div>
    </UiContext.Provider>
  );
}
