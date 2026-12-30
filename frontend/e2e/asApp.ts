// The desktop app posed in a browser: the pages speak to a fake app, which sends every operation on over HTTP, so what
// answers is what the test has there (a `wq` of its own, or routes); only the system's dialogs are the test's.
import type { Page } from "@playwright/test";

/** Before the page is opened: it is the App's from then on. picked: the folder or the files chosen in the dialog; saved:
 * the path the save dialog answers with for the name it suggests, given the text too where the page made the file
 * itself. */
export async function asApp(page: Page, picked: () => string | string[], saved: (name: string, text?: string) => string = (name) => name) {
  await page.exposeFunction("wqPick", picked);
  await page.exposeFunction("wqSave", saved);
  await page.addInitScript(() => {
    if (location.protocol === "about:") return; // between two pages
    localStorage.setItem("wequant.transport", "ipc");
    const w = window as unknown as Record<string, unknown> & { wqPick: () => Promise<string | string[]>; wqSave: (name: string, text?: string) => Promise<string> };
    let token: Promise<string> | null = null;
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      unregisterCallback: () => undefined,
      invoke: async (command: string, args: { name: string; request?: object; fileName?: string; text?: string; options?: { defaultPath?: string } }) => {
        if (command === "plugin:dialog|open") return w.wqPick();
        if (command === "plugin:dialog|save") return w.wqSave(args.options?.defaultPath ?? "");
        if (command === "save_text") return w.wqSave(args.fileName ?? "", args.text);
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
