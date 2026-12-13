"""The desktop release rules that tools/desktop/ci.py enforces on CI: which installers ship, where the app looks for
updates, when a release build refuses to start, and that a release's latest.json and SHA256SUMS.txt agree with its
files."""

import base64
import hashlib
import json

import pytest

from tools.desktop import ci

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


@pytest.fixture
def built(tmp_path):
    """Two installers with their .sig files, as the installer jobs leave them."""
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
    assert ci.endpoints({"WQ_UPDATE_MIRROR": "  "}) == ci.endpoints({})


def test_a_mirror_is_asked_after_github():
    mirror = "https://mirror.example/wequant/latest.json"
    assert ci.endpoints({"WQ_UPDATE_MIRROR": mirror}) == [ci.LATEST, mirror]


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
