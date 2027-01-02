"""The desktop release rules that tools/desktop/ci.py enforces on CI: which installers ship, where the app looks for
updates, when a release build refuses to start, that a release's latest.json and SHA256SUMS.txt agree with its files,
and what the NSIS installer says when it cannot install WebView2."""

import base64
import hashlib
import json
import re
import tomllib
from pathlib import Path

import pytest

from tools.desktop import ci

REPO = Path(__file__).resolve().parents[2]
WORKFLOWS = REPO / ".github" / "workflows"
DEB, EXE = "WeQuant_0.3.0_amd64.deb", "WeQuant_0.3.0_x64-setup.exe"
OURS, THEIRS = bytes(range(8)), bytes(range(8, 16))


def b64(data: bytes) -> str:
    return base64.b64encode(data).decode()


def pubkey(key_id: bytes) -> str:
    """An updater public key as cargo tauri writes it: base64 of minisign's two-line text."""
    text = f"untrusted comment: minisign public key: {key_id.hex().upper()}\n{b64(b'Ed' + key_id + bytes(32))}\n"
    return b64(text.encode())


def signature(key_id: bytes, version: str | None) -> str:
    comment = "timestamp:1797125574\tfile:x" + (f"\tversion:{version}" if version else "")
    text = f"untrusted comment: signature from tauri secret key\n{b64(b'ED' + key_id + bytes(64))}\n"
    return b64((text + f"trusted comment: {comment}\n{b64(bytes(64))}\n").encode())


CHANGES = "# 更新记录\n\n## 0.3.0\n\n- 修好了一处\n- 加了一处\n\n## 0.2.0\n\n- 以前的\n"


@pytest.fixture
def built(tmp_path, monkeypatch):
    """Two installers with their .sig files, as the installer jobs leave them."""
    (tmp_path / "CHANGELOG.md").write_text(CHANGES, encoding="utf-8")
    monkeypatch.setattr(ci, "CHANGELOG", tmp_path / "CHANGELOG.md")
    d = tmp_path / "installers"
    d.mkdir()
    for name, content in ((DEB, b"a deb"), (EXE, b"an exe")):
        (d / name).write_bytes(content)
        (d / f"{name}.sig").write_text(signature(OURS, "0.3.0"))
    (d / "WeQuant_0.3.0_amd64.deb.unrelated").write_text("not an installer")
    return d


@pytest.fixture
def release(built, tmp_path):
    out = tmp_path / "release"
    ci.assets("0.3.0", out, [built])
    return out


def test_the_app_ships_only_a_deb_and_an_nsis_installer():
    config = json.loads(ci.CONFIG.read_text(encoding="utf-8"))
    assert sorted(config["bundle"]["targets"]) == ["deb", "nsis"]


def test_an_update_must_be_signed_for_the_version_it_is_announced_as():
    config = json.loads(ci.CONFIG.read_text(encoding="utf-8"))
    assert config["plugins"]["updater"]["requireSignedVersion"] is True


def test_without_a_mirror_the_app_looks_for_updates_on_github_only():
    assert ci.endpoints({}) == ["https://github.com/herrrhesse/wequant/releases/latest/download/latest.json"]
    assert ci.endpoints({"CNB_REPO": "  "}) == ci.endpoints({})


def test_the_mirror_comes_before_github():
    mirror = "https://cnb.cool/some-org/wequant/-/releases/latest/download/latest.json"
    assert ci.endpoints({"CNB_REPO": "some-org/wequant"}) == [mirror, ci.LATEST]
    with pytest.raises(SystemExit, match="not organisation/repository"):
        ci.endpoints({"CNB_REPO": "https://cnb.cool/some-org/wequant"})


@pytest.mark.parametrize(
    ("key", "env", "reason"),
    [
        ("", {"TAURI_SIGNING_PRIVATE_KEY": "secret"}, "pubkey in src-tauri/tauri.conf.json is empty"),
        ("not a key", {"TAURI_SIGNING_PRIVATE_KEY": "secret"}, "not an updater public key"),
        (pubkey(OURS), {}, "TAURI_SIGNING_PRIVATE_KEY"),
        (pubkey(OURS), {"TAURI_SIGNING_PRIVATE_KEY": " "}, "TAURI_SIGNING_PRIVATE_KEY"),
    ],
)
def test_a_release_build_refuses_to_start_without_both_keys(key, env, reason):
    with pytest.raises(SystemExit, match=reason):
        ci.release_keys(key, env)


def test_a_release_build_with_both_keys_knows_the_key_its_signatures_must_carry():
    assert ci.release_keys(pubkey(OURS), {"TAURI_SIGNING_PRIVATE_KEY": "secret"}) == OURS


def test_a_release_build_without_keys_stops_before_cargo_runs(tmp_path, monkeypatch):
    monkeypatch.delenv("TAURI_SIGNING_PRIVATE_KEY", raising=False)

    def cargo(*args, **kwargs):
        raise AssertionError(f"ran {args}")

    monkeypatch.setattr(ci.subprocess, "run", cargo)
    with pytest.raises(SystemExit, match="release build refused"):
        ci.main(["build", "--release", "--version", "0.3.0", "--bundles", "deb", "--out", str(tmp_path)])


def test_an_update_test_build_never_takes_the_release_key(tmp_path):
    with pytest.raises(SystemExit):
        ci.main(
            ["build", "--release", "--update-test", "--version", "0.1.0", "--bundles", "deb", "--out", str(tmp_path)]
        )


@pytest.mark.parametrize(
    ("options", "features"),
    [
        (["--release"], ["real-server"]),
        (["--key", "{key}"], []),
        (["--key", "{key}", "--real-server"], ["real-server"]),
        (["--key", "{key}", "--update-test"], ["update-test"]),
    ],
)
def test_only_a_release_or_a_build_asked_for_can_reach_baostock(options, features, tmp_path, monkeypatch):
    (tmp_path / "test.key.pub").write_text(pubkey(OURS))
    monkeypatch.setattr(ci, "committed_pubkey", lambda: pubkey(OURS))
    monkeypatch.setenv("TAURI_SIGNING_PRIVATE_KEY", "secret")
    monkeypatch.setattr(ci, "BUNDLES", tmp_path / "bundles")
    monkeypatch.setattr(ci, "changes", lambda version: "- 修好了一处")
    commands = []

    def cargo(command, **kwargs):
        commands.append(command)
        raise SystemExit

    monkeypatch.setattr(ci.subprocess, "run", cargo)
    options = [option.format(key=tmp_path) for option in options]
    with pytest.raises(SystemExit):
        ci.main(["build", *options, "--version", "0.3.0", "--bundles", "deb", "--out", str(tmp_path / "out")])
    [command] = commands
    assert [command[i + 1] for i, word in enumerate(command) if word == "--features"] == features


def test_an_update_test_build_which_ci_starts_cannot_be_asked_to_reach_baostock(tmp_path, capsys):
    options = ["--key", str(tmp_path), "--update-test", "--real-server", "--version", "0.1.0", "--bundles", "deb"]
    with pytest.raises(SystemExit):
        ci.main(["build", *options, "--out", str(tmp_path)])
    assert "not allowed with argument" in capsys.readouterr().err


def _steps(workflow: str) -> list[str]:
    """The steps of a workflow file, as their text."""
    return re.split(r"\n +- (?=uses:|run:|name:)", (WORKFLOWS / workflow).read_text(encoding="utf-8"))


def test_a_workflow_builds_what_reaches_baostock_only_when_a_person_asked():
    """Compiling, linting and testing the feature is for every run; an app that has it is for release.yml's tags and for
    a run started by hand with the box ticked."""
    by_hand = "if: github.event_name == 'workflow_dispatch' && inputs.real_server"
    checks = re.compile(r"run: cargo (clippy|test) -p wq-(app|source) .*--features real-server")
    named = [step for f in sorted(WORKFLOWS.glob("*.yml")) for step in _steps(f.name) if "real-server" in step]
    assert [step for step in named if not checks.match(step) and by_hand not in step] == []
    assert [f.name for f in sorted(WORKFLOWS.glob("*.yml")) if "--release --version" in f.read_text("utf-8")] == [
        "release.yml"
    ]


@pytest.mark.parametrize(("workflow", "crate"), [("ci.yml", "wq-source"), ("desktop.yml", "wq-app")])
def test_the_code_a_release_adds_is_linted_and_tested_before_it(workflow, crate):
    steps = [step.splitlines()[0] for step in _steps(workflow)]
    assert f"run: cargo clippy -p {crate} --all-targets --features real-server -- -D warnings" in steps
    assert f"run: cargo test -p {crate} --features real-server" in steps


def test_no_crate_turns_the_feature_on():
    for manifest in [REPO / "src-tauri" / "Cargo.toml", *sorted((REPO / "crates").glob("*/Cargo.toml"))]:
        found = tomllib.loads(manifest.read_text(encoding="utf-8"))
        assert "real-server" not in found.get("features", {}).get("default", []), manifest
        for table in ("dependencies", "dev-dependencies", "build-dependencies"):
            for name, spec in found.get(table, {}).items():
                on = spec.get("features", []) if isinstance(spec, dict) else []
                assert "real-server" not in on, f"{manifest}: {name}"


def test_a_signature_names_its_key_and_its_version():
    assert ci.key_id(signature(THEIRS, "1.2.3"), "signature") == THEIRS
    assert ci.signed_version(signature(THEIRS, "1.2.3")) == "1.2.3"
    assert ci.signed_version(signature(THEIRS, None)) is None


def test_the_newest_glibc_a_program_needs_is_read_from_objdump():
    dump = "0000 DF *UND* 0000 (GLIBC_2.2.5) malloc\n0000 DF *UND* 0000 (GLIBC_2.34) pthread\n0000 (GLIBC_2.17) x\n"
    assert ci.glibc_versions(dump)[-1] == (2, 34)
    assert ci.glibc_versions("(GLIBC_2.9) a\n(GLIBC_2.10) b\n")[-1] == (2, 10)  # as numbers, not text


def test_latest_json_has_exactly_one_entry_per_install_format(release):
    latest = json.loads((release / "latest.json").read_text())
    assert latest["version"] == "0.3.0"
    assert latest["platforms"] == {
        "linux-x86_64-deb": {
            "signature": signature(OURS, "0.3.0"),
            "url": f"https://github.com/herrrhesse/wequant/releases/download/v0.3.0/{DEB}",
        },
        "windows-x86_64-nsis": {
            "signature": signature(OURS, "0.3.0"),
            "url": f"https://github.com/herrrhesse/wequant/releases/download/v0.3.0/{EXE}",
        },
    }


def test_sha256sums_lists_every_installer_with_its_hash(release):
    expected = {f"{hashlib.sha256(b'a deb').hexdigest()}  {DEB}", f"{hashlib.sha256(b'an exe').hexdigest()}  {EXE}"}
    assert set((release / "SHA256SUMS.txt").read_text().splitlines()) == expected


def test_both_notes_say_what_is_new_in_the_version(release):
    said = "- 修好了一处\n- 加了一处"
    assert json.loads((release / "latest.json").read_text())["notes"] == said
    text = (release / "release-notes.md").read_text(encoding="utf-8")
    assert said in text and "以前的" not in text


def test_a_version_the_changelog_says_nothing_of_is_refused():
    for text in (CHANGES, "## 0.4.0\n\n## 0.3.0\n\n- 修好了一处\n"):
        with pytest.raises(SystemExit, match=r"no text under a heading '## 0\.4\.0'"):
            ci.changes("0.4.0", text)


def test_the_changelog_has_the_version_that_is_built_next():
    assert ci.changes(tomllib.loads((REPO / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["version"])


def test_the_installers_name_the_project_and_no_person():
    bundle = json.loads(ci.CONFIG.read_text(encoding="utf-8"))["bundle"]
    assert (bundle["publisher"], bundle["homepage"]) == ("WeQuant", f"https://github.com/{ci.REPO}")
    assert "authors" not in tomllib.loads((REPO / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]


def test_the_release_notes_carry_the_sums_and_the_smartscreen_steps(release):
    text = (release / "release-notes.md").read_text(encoding="utf-8")
    assert hashlib.sha256(b"a deb").hexdigest() in text
    assert "Windows 已保护你的电脑" in text and "更多信息" in text and "仍要运行" in text
    assert f"sudo apt install ./{DEB}" in text


def test_a_bare_os_key_in_latest_json_is_refused(release):
    latest = json.loads((release / "latest.json").read_text())
    latest["platforms"]["linux-x86_64"] = latest["platforms"]["linux-x86_64-deb"]
    (release / "latest.json").write_text(json.dumps(latest))
    with pytest.raises(SystemExit, match="expected exactly"):
        ci.check_assets(release, "0.3.0")


def test_a_sum_that_is_not_the_files_is_refused(release):
    (release / DEB).write_bytes(b"changed after the sums")
    with pytest.raises(SystemExit, match=f"hash of {DEB}"):
        ci.check_assets(release, "0.3.0")


def test_a_signature_for_another_version_is_refused(release):
    latest = json.loads((release / "latest.json").read_text())
    latest["platforms"]["windows-x86_64-nsis"]["signature"] = signature(OURS, "0.2.0")
    (release / "latest.json").write_text(json.dumps(latest))
    with pytest.raises(SystemExit, match="signed for version 0.2.0"):
        ci.check_assets(release, "0.3.0")


def test_a_signature_by_another_key_than_the_committed_one_is_refused(release):
    ci.check_assets(release, "0.3.0", pubkey(OURS))
    with pytest.raises(SystemExit, match="another key"):
        ci.check_assets(release, "0.3.0", pubkey(THEIRS))


def test_two_installers_of_one_format_are_refused(built, tmp_path):
    (built / "WeQuant_0.3.1_amd64.deb").write_bytes(b"another deb")
    with pytest.raises(SystemExit, match="two installers for linux-x86_64-deb"):
        ci.assets("0.3.0", tmp_path / "out", [built])


def language_files() -> dict[str, str]:
    """NSIS language -> our file replacing tauri's (src-tauri/tauri.conf.json, relative to src-tauri)."""
    nsis = json.loads(ci.CONFIG.read_text(encoding="utf-8"))["bundle"]["windows"]["nsis"]
    assert sorted(nsis["customLanguageFiles"]) == sorted(nsis["languages"])
    return nsis["customLanguageFiles"]


def test_the_installer_says_to_go_online_when_it_cannot_install_webview2():
    assert sorted(language_files()) == sorted(ci.OFFLINE)
    for lang, path in language_files().items():
        strings = ci.lang_strings((ci.TAURI / path).read_text(encoding="utf-8"))
        assert strings["webview2AbortError"] == ci.OFFLINE[lang]
    assert ci.OFFLINE["SimpChinese"] == "安装 WeQuant 需要联网下载 WebView2。请连上网络后重新运行安装程序。"


@pytest.fixture
def nsis_script(tmp_path):
    """The NSIS script as cargo tauri leaves it: installer.nsi, its includes and the language files side by side."""
    d = tmp_path / "nsis"
    (d / "pages").mkdir(parents=True)
    script = ["\ufeff"]
    for lang in ci.OFFLINE:
        script += [f'!insertmacro MUI_LANGUAGE "{lang}"', 'LangString choowHowToInstall 0 ""']
    script += [f'  !include "C:\\a\\target\\release\\nsis\\x64\\{lang}.nsh"' for lang in ci.OFFLINE]
    script += ['MessageBox MB_OK "$(appRunning) $(^Name) $(choowHowToInstall)"']
    (d / "installer.nsi").write_text("\n".join(script) + "\n", encoding="utf-8")
    (d / "webview2.nsh").write_text('Abort "$(webview2AbortError)"\n')
    (d / "pages" / "Reinstall.nsh").write_text('${NSD_CreateLabel} 0 0 100% 10u "$(alreadyInstalled)"\n')
    for path in language_files().values():
        (d / Path(path).name).write_bytes(b"\xef\xbb\xbf" + (ci.TAURI / path).read_bytes())
    return d


def test_the_installer_texts_check_passes_on_the_language_files_in_the_repo(nsis_script):
    assert ci.nsis_problems(nsis_script) == []


def test_the_installer_texts_check_finds_a_text_a_newer_template_uses_and_a_file_does_not_define(nsis_script):
    with (nsis_script / "pages" / "Reinstall.nsh").open("a") as f:
        f.write('MessageBox MB_OK "$(somethingNew)"\n')
    assert ci.nsis_problems(nsis_script) == [
        "SimpChinese.nsh lacks somethingNew, which the installer uses",
        "English.nsh lacks somethingNew, which the installer uses",
    ]


def test_the_installer_texts_check_finds_tauris_own_webview2_message(nsis_script):
    english = nsis_script / "English.nsh"
    ours = f'"{ci.OFFLINE["English"]}"'
    english.write_text(english.read_text(encoding="utf-8-sig").replace(ours, '"Failed to install WebView2!"'))
    assert ci.nsis_problems(nsis_script) == [
        "English.nsh says 'Failed to install WebView2!' when WebView2 cannot be installed"
    ]
    (nsis_script / "SimpChinese.nsh").unlink()
    assert "no SimpChinese.nsh beside installer.nsi" in ci.nsis_problems(nsis_script)
