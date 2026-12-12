// The npm side of the app's third-party license file. At build time this Vite plugin lists the npm packages whose code
// ends up in dist (the modules of the output chunks, so nothing tree-shaken away and no dev tool), with the license
// fields and license files of each, as JSON in `out`. tools/desktop/licenses.py joins it with the Rust crates and
// writes public/THIRD-PARTY-LICENSES.md. Also: the app's version, for the About page.
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const REPO = resolve(import.meta.dirname, "../..");
const NODE_MODULES = resolve(import.meta.dirname, "../node_modules");
const LICENSE_FILE = /^(licen[cs]e|copying|notice)([-._].*)?$/i;

/** The desktop app's version: [workspace.package] version in the root Cargo.toml, which the installers carry too. */
export function appVersion() {
  const cargo = readFileSync(join(REPO, "Cargo.toml"), "utf8");
  const found = cargo.match(/\[workspace\.package\][^[]*?\nversion\s*=\s*"([^"]+)"/);
  if (!found?.[1]) throw new Error("no [workspace.package] version in Cargo.toml");
  return found[1];
}

/** The package directory a bundled module comes from, or null for the app's own code. */
function packageRoot(id) {
  const file = id.replace(/^\0/, "").split("?")[0].replaceAll("\\", "/");
  // The bundler's own helpers (module preload, the chunk runtime) are virtual modules: their code is vite's or rolldown's.
  const helper = file.match(/^(vite|rolldown)\//);
  if (helper?.[1]) return join(NODE_MODULES, helper[1]);
  const at = file.lastIndexOf("/node_modules/");
  if (at < 0) return null;
  const rest = file.slice(at + "/node_modules/".length).split("/");
  const name = rest[0]?.startsWith("@") ? `${rest[0]}/${rest[1]}` : rest[0];
  return name ? file.slice(0, at + "/node_modules/".length + name.length) : null;
}

/** A package.json field that is a string or an object: license {type}, repository {url}. */
function field(value, key) {
  if (typeof value === "string") return value;
  return value && typeof value === "object" ? (value[key] ?? null) : null;
}

function describe(root) {
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  const files = readdirSync(root)
    .filter((f) => LICENSE_FILE.test(f))
    .sort()
    .map((f) => ({ name: f, text: readFileSync(join(root, f), "utf8") }));
  const repository = field(pkg.repository, "url")?.replace(/^git\+/, "").replace(/\.git$/, "") ?? null;
  return { name: pkg.name, version: pkg.version, license: field(pkg.license, "type"), repository, homepage: pkg.homepage ?? null, files };
}

/** The plugin: writes `out` once the bundle is known. */
export function npmLicenses(out) {
  return {
    name: "wq-npm-licenses",
    apply: "build",
    generateBundle(_options, bundle) {
      const roots = new Set();
      for (const chunk of Object.values(bundle)) {
        if (chunk.type !== "chunk") continue;
        for (const id of chunk.moduleIds) {
          const root = packageRoot(id);
          if (root && existsSync(join(root, "package.json"))) roots.add(root);
        }
      }
      const packages = [...roots].map(describe).sort((a, b) => (a.name === b.name ? a.version.localeCompare(b.version) : a.name.localeCompare(b.name)));
      mkdirSync(dirname(out), { recursive: true });
      writeFileSync(out, `${JSON.stringify({ packages }, null, 2)}\n`);
    },
  };
}
