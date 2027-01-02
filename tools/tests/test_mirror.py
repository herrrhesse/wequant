"""A published release copied to the mirror in China (tools/desktop/ci.py mirror, .github/workflows/mirror.yml), against a
CNB of the test's own on this computer: no app ever finds half a release there, and the token stays where it belongs."""

import hashlib
import json
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest

from tools.desktop import ci
from tools.tests.test_desktop_ci import CHANGES, DEB, EXE, OURS, WORKFLOWS, pubkey, signature

REPO, TOKEN = "some-org/wequant", "the-secret-token"
ENV = {"CNB_REPO": REPO, "CNB_TOKEN": TOKEN}
SUMS = "SHA256SUMS.txt"


class Cnb(ThreadingHTTPServer):
    """What the mirror uses of CNB, from api.cnb.cool/swagger.json: a file belongs to a release once it is confirmed."""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Answers)
        self.at = f"http://127.0.0.1:{self.server_port}"
        self.releases: dict[str, dict] = {}  # by tag: id, files, the form it was made with
        self.latest: str | None = None
        self.sent: dict[str, bytes] = {}  # uploaded, not confirmed
        self.log: list[str] = []
        self.token_seen_by: set[str] = set()
        self.fails: dict[str, int] = {}  # a file's name: how many of its uploads break
        self.changes: str | None = None  # this file is served with other bytes
        self.token = TOKEN


class Answers(BaseHTTPRequestHandler):
    server: Cnb

    def log_message(self, *args):
        pass

    def answer(self, code: int, body: object = b"") -> None:
        body = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def handle_any(self) -> None:
        cnb, body = self.server, self.rfile.read(int(self.headers.get("Content-Length") or 0))
        kind = "files" if "/download/" in self.path or self.command == "PUT" else "api"
        if "Authorization" in self.headers:
            cnb.token_seen_by.add(kind)
        if kind == "api" and self.headers.get("Authorization") != f"Bearer {cnb.token}":
            return self.answer(401, {"errcode": 401, "errmsg": f"bad token {self.headers.get('Authorization')}"})
        path = self.path.removeprefix(f"/{REPO}/-/releases")
        by_id = {release["id"]: (tag, release) for tag, release in cnb.releases.items()}
        if found := re.fullmatch(r"/(?:latest/download|download/([^/]+))/([^/]+)", path):
            release = cnb.releases.get(found[1] or cnb.latest or "", {"files": {}})
            served = release["files"].get(found[2])
            if served is None:
                return self.answer(404)
            return self.answer(200, served[::-1] if found[2] == cnb.changes else served)
        if found := re.fullmatch(r"/tags/([^/]+)", path):
            release = cnb.releases.get(found[1])
            return self.answer(200, {"id": release["id"]}) if release else self.answer(404)
        if self.command == "POST" and path == "":
            form = json.loads(body)
            release = {"id": f"id{len(cnb.releases)}", "files": {}, "form": form}
            cnb.releases[form["tag_name"]] = release
            cnb.log.append(f"release {form['tag_name']}")
            return self.answer(201, {"id": release["id"]})
        if found := re.fullmatch(r"/(\w+)/asset-upload-url", path):
            name = json.loads(body)["asset_name"]
            verify = f"https://api.cnb.cool/{REPO}/-/releases/{found[1]}/asset-upload-confirmation/once/{name}"
            return self.answer(201, {"upload_url": f"{cnb.at}/put/{name}?signed=1", "verify_url": verify})
        if self.command == "PUT":
            name = self.path.removeprefix("/put/").removesuffix("?signed=1")
            if cnb.fails.get(name, 0) > 0:
                cnb.fails[name] -= 1
                return self.answer(503)
            cnb.sent[name] = body
            return self.answer(200)
        if found := re.fullmatch(r"/(\w+)/asset-upload-confirmation/once/([^/]+)", path):
            by_id[found[1]][1]["files"][found[2]] = cnb.sent.pop(found[2])
            cnb.log.append(found[2])
            return self.answer(200)
        if self.command == "PATCH" and json.loads(body) == {"make_latest": "true"}:
            cnb.latest = by_id[path.removeprefix("/")][0]
            cnb.log.append(f"latest {cnb.latest}")
            return self.answer(200)
        return self.answer(404)

    do_GET = do_POST = do_PUT = do_PATCH = handle_any


@pytest.fixture
def cnb(monkeypatch):
    server = Cnb()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    monkeypatch.setattr(ci, "CNB", server.at)
    monkeypatch.setattr(ci, "CNB_API", server.at)
    monkeypatch.setattr(ci.time, "sleep", lambda seconds: None)
    yield server
    server.shutdown()
    server.server_close()


@pytest.fixture
def published(tmp_path, monkeypatch):
    """Makes the folder with a published release's files, as `gh release download` leaves it."""
    (tmp_path / "CHANGELOG.md").write_text(CHANGES, encoding="utf-8")
    monkeypatch.setattr(ci, "CHANGELOG", tmp_path / "CHANGELOG.md")

    def make(version: str):
        built, out = tmp_path / f"built-{version}", tmp_path / f"release-{version}"
        built.mkdir()
        for name in (DEB, EXE):
            file = built / name.replace("0.3.0", version)
            file.write_bytes(f"{file.name} itself".encode())
            (built / f"{file.name}.sig").write_text(signature(OURS, version))
        ci.assets(version, out, [built])
        for file in (*out.glob("*.sig"), out / "release-notes.md"):
            file.unlink()
        return out

    return make


def copy(release, tag="v0.3.0", env=ENV):
    ci.mirror(release, tag, pubkey(OURS), env)


def test_a_release_becomes_the_latest_only_once_all_its_files_are_there(cnb, published):
    release = published("0.3.0")
    copy(release)
    assert cnb.log == ["release v0.3.0", DEB, EXE, SUMS, "latest.json", "latest v0.3.0"]
    assert cnb.releases["v0.3.0"]["form"]["make_latest"] == "false"
    assert hashlib.sha256(f"{DEB} itself".encode()).hexdigest() in cnb.releases["v0.3.0"]["form"]["body"]
    files = cnb.releases["v0.3.0"]["files"]
    assert {name: files[name] for name in (DEB, EXE, SUMS)} == {
        name: (release / name).read_bytes() for name in (DEB, EXE, SUMS)
    }
    assert cnb.token_seen_by == {"api"}


def test_its_latest_json_differs_from_githubs_only_in_where_the_files_are(cnb, published):
    release = published("0.3.0")
    copy(release)
    github = json.loads((release / "latest.json").read_text())
    mirrors = json.loads(cnb.releases["v0.3.0"]["files"]["latest.json"])
    for target, name in (("linux-x86_64-deb", DEB), ("windows-x86_64-nsis", EXE)):
        assert mirrors["platforms"][target].pop("url") == f"{cnb.at}/{REPO}/-/releases/download/v0.3.0/{name}"
        github["platforms"][target].pop("url")
    assert mirrors == github


def test_an_upload_that_breaks_is_tried_again_and_what_is_there_is_not_sent_twice(cnb, published):
    cnb.fails = {EXE: 1}
    copy(published("0.3.0"))
    assert cnb.log == ["release v0.3.0", DEB, EXE, SUMS, "latest.json", "latest v0.3.0"]


def test_a_copy_that_fails_leaves_the_mirrors_latest_and_the_next_run_finishes_it(cnb, published):
    copy(published("0.2.0"), "v0.2.0")
    release, before = published("0.3.0"), len(cnb.log)
    cnb.fails = {"latest.json": 3}
    with pytest.raises(SystemExit, match="Run this once more"):
        copy(release)
    assert cnb.latest == "v0.2.0"
    copy(release)
    assert cnb.log[before:] == ["release v0.3.0", DEB, EXE, SUMS, "latest.json", "latest v0.3.0"]
    copy(release)
    assert len(cnb.log) == before + 6, "a third run changes nothing"


def test_a_file_that_comes_back_changed_keeps_the_release_from_becoming_the_latest(cnb, published):
    cnb.changes = EXE
    with pytest.raises(SystemExit, match="is not the file sent"):
        copy(published("0.3.0"))
    assert (cnb.latest, cnb.log) == (None, ["release v0.3.0", DEB, EXE])


def test_an_older_release_copied_later_does_not_become_the_latest(cnb, published):
    copy(published("0.3.0"))
    copy(published("0.2.0"), "v0.2.0")
    assert cnb.latest == "v0.3.0"
    assert set(cnb.releases["v0.2.0"]["files"]) == {
        DEB.replace("0.3.0", "0.2.0"),
        EXE.replace("0.3.0", "0.2.0"),
        SUMS,
        "latest.json",
    }


@pytest.mark.parametrize(
    ("env", "unset"),
    [({}, "CNB_REPO and CNB_TOKEN"), ({**ENV, "CNB_TOKEN": ""}, "CNB_TOKEN"), ({**ENV, "CNB_REPO": ""}, "CNB_REPO")],
)
def test_without_a_mirror_it_says_so_and_ends_well(env, unset, cnb, published, capsys):
    copy(published("0.3.0"), env=env)
    assert f"{unset} not set" in capsys.readouterr().out
    assert cnb.releases == {}


def test_a_refused_token_is_not_shown(cnb, published, capsys):
    cnb.token = "another"
    with pytest.raises(SystemExit, match="CNB refused to look the release up: HTTP 401") as refused:
        copy(published("0.3.0"))
    said = capsys.readouterr()
    assert TOKEN not in str(refused.value) + said.out + said.err


def test_a_release_that_is_not_signed_by_our_key_is_not_copied(cnb, published):
    with pytest.raises(SystemExit, match="another key"):
        ci.mirror(published("0.3.0"), "v0.3.0", pubkey(bytes(8)), ENV)
    assert cnb.releases == {}


def test_only_the_mirror_workflow_has_the_token_and_no_pull_request_starts_it():
    assert [f.name for f in sorted(WORKFLOWS.glob("*.yml")) if "CNB_TOKEN" in f.read_text("utf-8")] == ["mirror.yml"]
    text = (WORKFLOWS / "mirror.yml").read_text(encoding="utf-8")
    triggers = text.split("\non:\n")[1].split("\npermissions:")[0]
    assert re.findall(r"^  (\w+):", triggers, re.MULTILINE) == ["release", "workflow_dispatch"]
    assert text.count("secrets.") == 1
