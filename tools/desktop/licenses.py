"""The app's third-party license file: frontend/public/THIRD-PARTY-LICENSES.md.

It lists every open-source component built into what the installers ship, with its license text:
- the Rust crates in wq-app's executable on either release target (x86_64 Linux and Windows): `cargo tree -e
  normal,no-proc-macro` says which crates those are, so build scripts, proc-macros and dev tools stay out; cargo about
  (about.toml) finds their license texts;
- the npm packages in frontend/dist: the Vite build lists them in target/licenses/npm.json (frontend/scripts/
  npm-licenses.mjs).
For each MPL-2.0 component in the executable it also says where its source is (MPL-2.0 section 3.2).

The file ships in dist (the 关于 dialog, from the link at the foot of every page, shows it) and beside the installed
app (tauri.conf.json bundle.resources).

  python tools/desktop/licenses.py    (after `npm run build` in frontend/) writes the file; commit it. CI (desktop.yml)
                                      makes it again and fails if it differs from the committed one.

Needs cargo-about 0.9.3 on PATH (cargo install cargo-about --version 0.9.3 --locked --features cli).
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "frontend" / "public" / "THIRD-PARTY-LICENSES.md"
NPM = ROOT / "target" / "licenses" / "npm.json"
ABOUT = ROOT / "about.toml"
TARGETS = {"x86_64-unknown-linux-gnu": "Linux", "x86_64-pc-windows-msvc": "Windows"}
# npm packages may also use 0BSD (tslib, via echarts), as permissive as it gets. Never anything of the GPL family
# (tools/tests/test_license_policy.py).
NPM_EXTRA = ["0BSD"]
PACKAGE = re.compile(r"^(\S+) v(\S+)(?: \((.+)\))?$")


# The licenses an npm package may have: those about.toml accepts for every crate, and NPM_EXTRA.
NPM_ACCEPTED = tomllib.loads(ABOUT.read_text(encoding="utf-8"))["accepted"] + NPM_EXTRA


@dataclass
class Text:
    """One license text and the components using it."""

    id: str
    name: str
    text: str
    users: list[str] = field(default_factory=list)


def release_crates() -> dict[tuple[str, str], list[str]]:
    """(name, version) of each registry crate in wq-app's executable -> the release targets it is in."""
    found: dict[tuple[str, str], list[str]] = {}
    for target, system in TARGETS.items():
        lines = subprocess.run(
            ["cargo", "tree", "-p", "wq-app", "-e", "normal,no-proc-macro", "--target", target, "--prefix", "none"]
            + ["--format", "{p}", "--locked"],
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.splitlines()
        for line in lines:
            match = PACKAGE.match(line.removesuffix(" (*)").strip())
            if match and not match[3]:  # a path in parentheses: one of the workspace's own crates
                found.setdefault((match[1], match[2]), [])
                if system not in found[(match[1], match[2])]:
                    found[(match[1], match[2])].append(system)
    return found


def cargo_about() -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "about.json"
        subprocess.run(
            ["cargo", "about", "generate", "--format", "json", "--offline", "--locked", "--fail"]
            + ["-m", "src-tauri/Cargo.toml", "-c", str(ABOUT), "-o", str(out)],
            cwd=ROOT,
            check=True,
        )
        return json.loads(out.read_text(encoding="utf-8"))


def crates_part(about: dict, release: dict[tuple[str, str], list[str]]) -> tuple[list[dict], list[Text]]:
    crates = []
    for entry in about["crates"]:
        p = entry["package"]
        key = (p["name"], p["version"])
        if key in release:
            crates.append(p | {"systems": release[key]})
    missing = set(release) - {(c["name"], c["version"]) for c in crates}
    if missing:
        sys.exit(f"cargo about did not report these crates of the executable: {sorted(missing)}")
    texts = []
    for lic in about["licenses"]:
        users = sorted(
            {f"{u['crate']['name']} {u['crate']['version']}" for u in lic["used_by"]} & {f"{n} {v}" for n, v in release}
        )
        if users:
            texts.append(Text(lic["id"], lic["name"], plain(lic["text"]), users))
    return sorted(crates, key=lambda c: (c["name"], c["version"])), texts


def npm_part(names: dict[str, str]) -> tuple[list[dict], list[Text]]:
    if not NPM.exists():
        sys.exit(f"{NPM.relative_to(ROOT)} is missing: run `npm run build` in frontend/ first")
    packages = json.loads(NPM.read_text(encoding="utf-8"))["packages"]
    bad = [p for p in packages if not licensed(p["license"])]
    if bad:
        sys.exit(
            "npm packages in the bundle with a license not accepted: "
            + ", ".join(f"{p['name']} ({p['license']})" for p in bad)
        )
    texts = []
    for p in packages:
        if not p["files"]:
            sys.exit(f"npm package {p['name']} {p['version']} has no license file to reproduce")
        for f in p["files"]:
            kind = "NOTICE" if f["name"].upper().startswith("NOTICE") else p["license"]
            texts.append(Text(kind, names.get(kind, kind), plain(f["text"]), [f"{p['name']} {p['version']}"]))
    return packages, texts


def licensed(expression: str | None) -> bool:
    """An npm license expression is fine if one of its OR alternatives uses accepted licenses only. With both AND and
    OR in it (grouped by parentheses), every license in it must be accepted."""
    if not expression:
        return False
    flat = expression.replace("(", " ").replace(")", " ")
    if " AND " in flat and " OR " in flat:
        return all(part.strip() in NPM_ACCEPTED for part in re.split(r" AND | OR ", flat))
    return any(all(part.strip() in NPM_ACCEPTED for part in alt.split(" AND ")) for alt in flat.split(" OR "))


def plain(text: str) -> str:
    """A license text with LF line ends and no blank lines around it, the same on every system."""
    return text.replace("\r\n", "\n").replace("\r", "\n").strip("\n")


def merged(texts: list[Text]) -> list[Text]:
    """One entry per distinct text, with all its users."""
    by_text: dict[tuple[str, str], Text] = {}
    for t in texts:
        key = (t.id, t.text)
        if key in by_text:
            by_text[key].users = sorted(set(by_text[key].users) | set(t.users))
        else:
            by_text[key] = Text(t.id, t.name, t.text, sorted(t.users))
    return sorted(by_text.values(), key=lambda t: (t.id, t.users[0]))


def source(c: dict) -> str:
    url = f"https://crates.io/crates/{c['name']}/{c['version']}"
    return f"{url}, {c['repository']}" if c.get("repository") else url


def render(crates: list[dict], packages: list[dict], texts: list[Text]) -> str:
    out = [
        "# WeQuant: third-party licenses",
        "",
        "WeQuant is released under the MIT license. It is built with the open-source components below, each under",
        "its own license; their license texts follow. Made by tools/desktop/licenses.py from the dependencies; do not",
        "edit by hand.",
        "",
        "## Rust crates in the app's executable",
        "",
        "| Crate | Version | License | In | Source |",
        "|---|---|---|---|---|",
    ]
    for c in crates:
        out.append(f"| {c['name']} | {c['version']} | {c['license']} | {', '.join(c['systems'])} | {source(c)} |")
    mpl = [c for c in crates if "MPL" in (c["license"] or "")]
    if mpl:
        out += [
            "",
            "### Source code of the MPL-2.0 components",
            "",
            "These components are covered by the Mozilla Public License 2.0 and are in the app in executable form.",
            "As its section 3.2 asks, this is where their Source Code Form is available:",
            "",
        ]
        out += [f"- {c['name']} {c['version']}: {source(c)}" for c in mpl]
    out += [
        "",
        "## npm packages in the app's pages",
        "",
        "| Package | Version | License | Source |",
        "|---|---|---|---|",
    ]
    for p in packages:
        out.append(f"| {p['name']} | {p['version']} | {p['license']} | {p['repository'] or p['homepage'] or ''} |")
    out += ["", "## License texts"]
    for t in texts:
        out += ["", f"### {t.name}", "", "Used by: " + ", ".join(t.users) + ".", "", "````text", t.text, "````"]
    return "\n".join(out) + "\n"


def generate() -> str:
    subprocess.run(["cargo", "fetch", "--locked"], cwd=ROOT, check=True)
    about = cargo_about()
    crates, crate_texts = crates_part(about, release_crates())
    packages, npm_texts = npm_part({lic["id"]: lic["name"] for lic in about["licenses"]})
    return render(crates, packages, merged(crate_texts + npm_texts))


def main() -> None:
    text = generate()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(text):,} characters")


if __name__ == "__main__":
    main()
