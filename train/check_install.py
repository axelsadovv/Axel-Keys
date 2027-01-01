"""Check the actual setup, without running a keyboard hook: a clean install, the silent update from
every published layout and removal. The model must end up next to the program as it was built, with
the encrypted one of 1.7.3 and 1.7.4 gone. Each case gets a LOCALAPPDATA and APPDATA of its own; the setup
then leaves the registry and the Start menu alone, and this script makes sure it did.
Usage: python train/check_install.py AxelKeysSetup.exe target/clean/release/axelkeys.exe [model.bin]
The model is the one given to `prep installer`, model/compact.bin unless named. Keep the unchanged old installers as target/AxelKeysSetup-1.5.{0,1,2}.exe and -1.6.0.exe, -1.7.0.exe, -1.7.1.exe, -1.7.2.exe,
-1.7.3.exe, -1.7.4.exe, -1.8.0.exe, -1.9.0.exe, -1.9.1.exe, -1.9.2.exe, -1.9.3.exe, -1.9.4.exe, -1.9.5.exe, -1.9.6.exe and -1.9.7.exe. It also checks that no library planted next to the setup or an installed program gets
into it (train/check_dlls.py), and that the setup leaves a newer installation alone.

Set AXELKEYS_OLD when the old setups are not in target.
"""
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import winreg

import check_dlls

LEGACY = {
    "1.5.0": "fc544ac3f69d581701c52e9282502e484bebc6cf2256b016fd0e6f0f3c4ff8a9",
    "1.5.1": "837cd4ee9b84db9f17e104fde707f043742e3d476e7e4729cef74dddaddaf0b5",
    "1.5.2": "245b126369638a0f37a6b8d04063af5b74cecc34d067ea9f08cf4b6b80074608",
    "1.6.0": "6fc694b38ca35604fa04ff9550d2db18ca84fb91b66be602e73b5c5a050d4550",
    "1.7.0": "f210e169645de369f34954f8d8b0ce7c093c5c6b88baf2c8afadc5794385b87c",
    "1.7.1": "ff80fa43e6bcca7ab9dd68fd994d67a84a013085708fb92feb9e0f13ac782838",
    "1.7.2": "ad4d629dccd0c0843729e881384ad9d2289880900f17b8e38d060a84fa46c214",
    "1.7.3": "753bf904ec2fecf9d5c8af04293d31f0748ce7318d145c15b20716018618195f",
    "1.7.4": "b8502e726d0519c9c5d5662e19d648da5b7135877fe38ca7eb2250c45d516e20",
    "1.8.0": "b4f219c076af16c83a21e716ce93ec6589825bcd046df66e33a7e25457e64a9a",
    "1.9.0": "e115d748d91b25652ef001e582b3cb02f8a6287df428ba64fea20df1f2383b77",
    "1.9.1": "cd4d8b76eee9abe60238bb27ad9d7b86019b496d6c19a897cce212b6a3e15c5f",
    "1.9.2": "a55c5a317d709c5720cc3473b58ede8543c12162e0c47528e12a53d027f59737",
    "1.9.3": "831e0c735fad01a7415b1df76859120021ae822c82de6f90dcb009fca81e94f6",
    "1.9.4": "170396dee84a4a90282f8748cdf5bd3d896f7650c49c49b433ed39ffbae1e16f",
    "1.9.5": "0f176a7b7fb7aedc2ac1fd2f4ad563c0b2f321c4eceb058641e649cf607b8ba0",
    "1.9.6": "5ff9296fab6e3bfec7bdb349abe6bca7d612ebb08bc95e0497db8364b7a1cce6",
    "1.9.7": "ea3c518f934d7823ea22ecace51dced8c51fa787494225a674022e8c15d9a90e",
}
# Where the released setups lie, `target` unless named.
OLD = Path(os.environ.get("AXELKEYS_OLD", "target"))
# The model of 1.5.x, which the old layouts have.
MODEL = "model-a97f7d6442e0cf9b.bin"
MODEL_HASH = "c297bb618389324c56991ead8bacf56148225b01ee469cab8669351655b3a1bd"
# What the setup carries.
PAYLOAD = ["APP", "UNINSTALL", "MODEL", "KEYS", "TEXTS"]


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def old_files(version, folder, env):
    source = (OLD / f"AxelKeysSetup-{version}.exe").resolve()
    assert digest(source) == LEGACY[version]
    if version in ("1.7.3", "1.7.4"):
        # The layouts with a sealed model.
        subprocess.run([source, "--install", "--no-autostart"], env=env, check=True, timeout=90)
        assert len(list(folder.glob("model-*.axk"))) == 1
        return
    if version in ("1.6.0", "1.7.0", "1.7.1", "1.7.2", "1.8.0", "1.9.0", "1.9.1", "1.9.2", "1.9.3", "1.9.4", "1.9.5", "1.9.6", "1.9.7"):
        # Our own setup: into a LOCALAPPDATA of its own it leaves registry and shortcuts alone.
        subprocess.run([source, "--install", "--no-autostart"], env=env, check=True, timeout=90)
        assert digest(folder / MODEL) == MODEL_HASH
        return
    if version == "1.5.2":
        # NSIS into another folder is a portable copy: no registry, no shortcut.
        # It requires /D last and unquoted even when it contains spaces. No shell is involved.
        cmd = f'"{source}" --install --no-autostart /D={folder}'
        subprocess.run(cmd, executable=source, env=env, check=True, timeout=90)
        assert digest(folder / MODEL) == MODEL_HASH
        # A portable copy gets no uninstaller; a real installation has one.
        (folder / "Uninstall.exe").write_bytes(b"MZ")
        return
    # Old --install always touches HKCU and stops the user's copy. Recreate its two files instead.
    payload = source.read_bytes()
    app, packed, mark = struct.unpack("<QQ8s", payload[-24:])
    assert mark == b"AXELPACK" and app + packed + 24 == len(payload)
    (folder / "AxelKeys.exe").write_bytes(payload[:app])
    cab = C.WinDLL("cabinet.dll")
    h, size = C.c_void_p(), C.c_size_t()
    assert cab.CreateDecompressor(5, None, C.byref(h))  # Windows LZMS
    try:
        model = C.create_string_buffer(89711168)
        assert cab.Decompress(h, payload[app:-24], C.c_size_t(packed),
                              model, C.c_size_t(len(model)), C.byref(size))
        assert size.value == len(model)
        (folder / MODEL).write_bytes(model.raw)
        assert digest(folder / MODEL) == MODEL_HASH
    finally:
        cab.CloseDecompressor(h)


def profile(d, version):
    d.mkdir(parents=True)
    def save(name, obj):
        (d / name).write_text(json.dumps(obj, ensure_ascii=False), encoding="utf-8")
    raw = version != "1.5.0"
    settings = dict(welcomed=1, theme="Light", lang="En", eco=True, keys_on=True, keys_set=10,
                    keys_own="test.wav", paused=True, options={"boldness": 0.6},
                    lists=dict(own=["Североград"], banned=["проба*"], short=[["пт", "пятница"]]))
    samples = struct.pack("<hh", 600, -700) * 100
    (d / "keys.bin").write_bytes(struct.pack("<II", 1, len(samples)) + samples)
    if raw:
        settings["keys_raw"] = True
        (d / "keys-raw.bin").write_bytes(struct.pack("<I", 44100) + samples)
    save("settings.json", settings)
    save("drill.json", dict(rating=1220, rain=37, wins=2, runs=[
        dict(day=20900, mode="Time", amount=30, level=0, ru=True, help=False, wpm=74, accuracy=0.99)
    ]))
    save("stats.json", dict(days={"20900": dict(fixed=12, undone=1, completed=5, saved=81, words=210)}))
    # Older learned data must be left alone, even when the current profile doesn't use it.
    for f in ["personal.bin", "habits.bin", "context-v2.bin", "context-phrases-v2.bin"]:
        (d / f).write_bytes(os.urandom(64))


def real_registry():
    """What the person's own installation has in the registry."""
    found = {}
    for key, only in [(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AxelKeys", None),
                      (r"Software\Microsoft\Windows\CurrentVersion\Run", "Axel Keys")]:
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as k:
                for i in range(winreg.QueryInfoKey(k)[1]):
                    name, value, _ = winreg.EnumValue(k, i)
                    if only in (None, name):
                        found[key, name] = value
        except FileNotFoundError:
            pass
    return found


def version_of(path):
    v = C.WinDLL("version.dll")
    n = v.GetFileVersionInfoSizeW(str(path), None)
    assert n, f"no version resource in {path}"
    data, at, size = C.create_string_buffer(n), C.c_void_p(), C.c_uint()
    assert v.GetFileVersionInfoW(str(path), 0, n, data)
    assert v.VerQueryValueW(data, "\\", C.byref(at), C.byref(size))
    d = C.cast(at, C.POINTER(C.c_uint32 * 4)).contents
    return f"{d[2] >> 16}.{d[2] & 0xffff}.{d[3] >> 16}"


def resources(path):
    """Which of the setup's resources a program file has."""
    k = C.WinDLL("kernel32.dll")
    k.LoadLibraryExW.restype = k.FindResourceW.restype = C.c_void_p
    k.FindResourceW.argtypes = [C.c_void_p, C.c_wchar_p, C.c_void_p]
    k.FreeLibrary.argtypes = [C.c_void_p]
    module = k.LoadLibraryExW(str(path), None, 0x22)  # as data
    assert module, path
    try:
        return [n for n in PAYLOAD if k.FindResourceW(module, n, 10)]
    finally:
        k.FreeLibrary(module)


def no_overlay(path):
    """Nothing is appended after the last section of the program."""
    b = path.read_bytes()
    pe = struct.unpack_from("<I", b, 0x3c)[0]
    count, optional = struct.unpack_from("<H", b, pe + 6)[0], struct.unpack_from("<H", b, pe + 20)[0]
    table = pe + 24 + optional
    end = max(sum(struct.unpack_from("<II", b, table + i * 40 + 16)) for i in range(count))
    assert end == len(b), f"{path}: {len(b) - end} bytes after the program"


def later_version(program):
    """A copy of a program that says it is one version later: only the numbers of its version
    resource differ. For the test of going back, never run."""
    data = bytearray(program.read_bytes())
    at = data.index(struct.pack("<I", 0xFEEF04BD)) + 8
    major_minor, patch = struct.unpack_from("<II", data, at)
    struct.pack_into("<II", data, at, major_minor, patch + 0x10000)
    return bytes(data)


def left_alone(setup, app, root):
    """An older setup over a newer installation changes nothing."""
    home = root / "newer"
    folder = home / "Local" / "Programs" / "AxelKeys"
    folder.mkdir(parents=True)
    (folder / "AxelKeys.exe").write_bytes(later_version(app))
    before = digest(folder / "AxelKeys.exe")
    env = dict(os.environ, LOCALAPPDATA=str(home / "Local"), APPDATA=str(home / "Roaming"),
               AXELKEYS_DATA=str(home / "Roaming" / "Axel Keys"))
    done = subprocess.run([setup, "--install", "--start"], env=env, cwd=home, timeout=90)
    assert done.returncode == 1
    assert [p.name for p in folder.iterdir()] == ["AxelKeys.exe"] and digest(folder / "AxelKeys.exe") == before
    print("older over newer OK: nothing changed", flush=True)


def check(setup, app, model, root, version):
    home = root / version
    folder = home / "Local" / "Programs" / "AxelKeys"
    folder.mkdir(parents=True)
    data = home / "Roaming" / "Axel Keys"
    env = dict(os.environ, LOCALAPPDATA=str(home / "Local"), APPDATA=str(data.parent), AXELKEYS_DATA=str(data))
    if version in LEGACY:
        old_files(version, folder, env)
        assert version_of(folder / "AxelKeys.exe") == version
        profile(data, version)
    def snapshot():
        return {p.name: digest(p) for p in data.glob("*")}
    before = snapshot()
    exe, new = folder / "AxelKeys.exe", version_of(setup)
    remover, built_remover = folder / "Uninstall.exe", app.parent / "uninstall.exe"
    # The command every published version runs after a download. A copy in a test folder is not
    # started: it would talk to the person's running program.
    subprocess.run([setup, "--install", "--start", "--no-autostart"], env=env, cwd=home, check=True, timeout=90)
    # The installed programs are the built ones to the last byte: nothing was cut from them.
    assert digest(exe) == digest(app) and digest(remover) == digest(built_remover)
    # The uninstaller may be an earlier one with the same code, see train/build_release.py.
    assert version_of(exe) == new
    assert resources(exe) == [] and resources(remover) == []
    no_overlay(exe)
    no_overlay(remover)
    # One model, as it was built: the encrypted one of 1.7.3 and 1.7.4 is gone.
    models = list(folder.glob("model-*"))
    assert len(models) == 1 and models[0].suffix == ".bin", models
    assert digest(models[0]) == digest(model)
    assets = Path(__file__).resolve().parent.parent / "crates" / "app" / "assets"
    for name in ["keys.bin", "texts.bin"]:
        assert digest(folder / name) == digest(assets / name)
    # The choice about the start with Windows is left for the program: the setup only notes it.
    assert (folder / "autostart.txt").read_text("ascii") == "0"
    expected = {"AxelKeys.exe", "Uninstall.exe", models[0].name, "keys.bin", "texts.bin", "autostart.txt"}
    marker = folder / "upgrade.txt"
    if version in LEGACY and tuple(map(int, version.split("."))) < tuple(map(int, new.split("."))):
        assert marker.read_text("ascii").strip() == new
        marker.unlink()
    assert {p.name for p in folder.iterdir()} == expected, list(folder.iterdir())
    assert snapshot() == before
    # Without the switch the note asks to start with Windows.
    if version == "new":
        subprocess.run([setup, "--install"], env=env, cwd=home, check=True, timeout=90)
        assert (folder / "autostart.txt").read_text("ascii") == "1"
        assert {p.name for p in folder.iterdir()} == expected
    if version in ("1.5.0", "1.5.1") and (reader := os.environ.get("AXELKEYS_TEST_EXE")):
        env["AXELKEYS_FIXTURE"] = version
        subprocess.run([reader, "--ignored", "--exact", "store::tests::upgraded_profile"], env=env, check=True)
        assert snapshot() == before
    # Nothing lying next to the installed uninstaller gets into it (a stray copy does nothing).
    if version == "new":
        assert not check_dlls.check(remover)
        # The program too: this argument ends it before it looks for a running copy or a keyboard.
        assert not check_dlls.check(exe, ["--export-layer"])
    # A copy of the uninstaller lying elsewhere removes nothing.
    stray = home / "Uninstall.exe"
    stray.write_bytes(remover.read_bytes())
    assert subprocess.run([stray, "--quiet"], env=env, cwd=home, timeout=90).returncode == 1
    assert {p.name for p in folder.iterdir()} == expected
    # Removal, as "Apps & features" runs it. The uninstaller moves itself into the temporary folder;
    # the clean case keeps the person's TEMP, which may be on another disk.
    if version in LEGACY:
        env["TEMP"] = env["TMP"] = str(home / "Temp")
    subprocess.run([remover, "--quiet"], env=env, cwd=home, check=True, timeout=90)
    assert not folder.exists(), list(folder.iterdir())
    assert snapshot() == before
    places = [Path(env["TEMP"]), home / "Local" / "Temp"]
    moved = [f for place in places for f in place.glob("AxelKeys-removed-*.tmp")]
    assert len(moved) == 1 and digest(moved[0]) == digest(built_remover), moved
    moved[0].unlink()
    print(version, "OK: install, files,", len(before), "profile files kept, removal", flush=True)


if __name__ == "__main__":
    setup, app = (Path(p).resolve(strict=True) for p in sys.argv[1:3])
    model = Path(sys.argv[3] if len(sys.argv) > 3 else "model/compact.bin").resolve(strict=True)
    root = Path(tempfile.mkdtemp(prefix="upgrade ", dir=Path("target").resolve()))
    print("Fixtures:", root, flush=True)
    assert resources(setup) == PAYLOAD and resources(app) == []
    no_overlay(setup)
    no_overlay(app)
    mine = real_registry()
    try:
        assert not check_dlls.check(setup, ["--install", "--no-autostart"])
        assert not check_dlls.check(setup, window=True)
        left_alone(setup, app, root)
        for source in [*LEGACY, "new"]:
            check(setup, app, model, root, source)
    finally:
        assert real_registry() == mine, "the person's registry entries changed"
    print("Registry untouched. Setup", setup.stat().st_size, "bytes")
