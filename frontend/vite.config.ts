import react from "@vitejs/plugin-react";
import { defineConfig, loadEnv } from "vite";
import { appVersion, npmLicenses } from "./scripts/npm-licenses.mjs";

// /api goes to `wequant serve` (127.0.0.1 only, no CORS). Its port comes from WQ_API_PORT (environment or .env.local);
// without it there is no proxy and the pages say the backend is not running.
// The proxy sends serve's own Host (changeOrigin), since serve answers only requests addressed to it; so it is Vite
// that turns away pages reaching this dev server under another name (DNS rebinding): keep its default allowedHosts,
// and keep CORS off so a page of another site cannot read /api/token through the proxy either.
// A build also lists the npm packages it bundles, for the third-party license file (tools/desktop/licenses.py).
// The version the pages show (关于) is the workspace's (Cargo.toml), or WQ_APP_VERSION: tools/desktop/ci.py sets it to
// the version it builds the app as, so that its test builds of other versions (the update test's 0.2.0) say theirs.
export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, ".", "WQ_");
  const proxy = env.WQ_API_PORT ? { "/api": { target: `http://127.0.0.1:${env.WQ_API_PORT}`, changeOrigin: true } } : undefined;
  return {
    plugins: [react(), npmLicenses("../target/licenses/npm.json")],
    base: "./",
    define: { __APP_VERSION__: JSON.stringify(env.WQ_APP_VERSION || appVersion()) },
    server: { host: "127.0.0.1", port: Number(env.WQ_WEB_PORT || 5173), proxy, cors: false },
    preview: { host: "127.0.0.1", port: Number(env.WQ_WEB_PORT || 4173), proxy, cors: false },
  };
});
