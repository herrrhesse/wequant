// The desktop app posed in a browser: the pages speak to a fake app, which sends every operation on over HTTP, so what
// answers is what the test has there (a `wq` of its own, or routes); only the system's folder dialog is the test's.
import type { Page } from "@playwright/test";

/** Before the page is opened: it is the App's from then on. picked: the folder chosen in the dialog. */
export async function asApp(page: Page, picked: () => string) {
  await page.exposeFunction("wqPick", picked);
  await page.addInitScript(() => {
    if (location.protocol === "about:") return; // between two pages
    localStorage.setItem("wequant.transport", "ipc");
    const w = window as unknown as Record<string, unknown> & { wqPick: () => Promise<string> };
    let token: Promise<string> | null = null;
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      unregisterCallback: () => undefined,
      invoke: async (command: string, args: { name: string; request?: object }) => {
        if (command === "plugin:dialog|open") return w.wqPick();
        if (command === "update_check") return { current: "0.1.0", os: "windows", update: null };
        if (command !== "op") throw `no ${command} here`; // the page then asks for a job's news by itself
        token ??= fetch("/api/token").then((r) => r.json()).then((t: { token: string }) => t.token);
        const r = await fetch(`/api/${args.name}`, { method: "POST", headers: { "content-type": "application/json", "X-WeQuant-Token": await token }, body: JSON.stringify(args.request ?? {}) });
        if (!r.ok) throw await r.text();
        return r.arrayBuffer();
      },
    };
  });
}
