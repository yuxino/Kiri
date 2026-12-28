"""Exercise the current job's NSIS bundle on one disposable hosted Windows VM."""
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

REF = "refs/heads/qa/windows-installer-r3"
ARP = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\kiri"
CLIENT = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
UPDATES = ("/S /UPDATE", "/P /UPDATE", "/S")


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def check_host(env):
    for key, value in {
        "GITHUB_ACTIONS": "true", "GITHUB_REPOSITORY": "yuxino/Kiri",
        "GITHUB_EVENT_NAME": "workflow_dispatch", "GITHUB_REF": REF,
        "GITHUB_RUN_ATTEMPT": "1", "GITHUB_JOB": "build-windows",
        "KIRI_QA_HOST": "github-hosted", "KIRI_QA_PROFILE": "windows",
        "RUNNER_OS": "Windows", "RUNNER_ARCH": "X64",
    }.items():
        require(env.get(key) == value, f"Wrong QA context: {key}")


def digest(path):
    with path.open("rb") as stream:
        return sha256(stream.read()).hexdigest()


def nsis_digest(built):
    # Tauri stamps NSS in the NSIS payload and can restore UNK in target/release.
    plain = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
    nsis = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
    require(built.count(plain) + built.count(nsis) == 1, "Ambiguous Tauri package marker")
    return sha256(built.replace(plain, nsis, 1)).hexdigest()


def read_key(hive, key):
    import winreg
    try:
        with winreg.OpenKey(hive, key, 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as handle:
            count = winreg.QueryInfoKey(handle)[1]
            return dict(winreg.EnumValue(handle, i)[:2] for i in range(count))
    except FileNotFoundError:
        return None


def registration():
    import winreg
    require(read_key(winreg.HKEY_LOCAL_MACHINE, ARP) is None, "Unexpected machine install")
    return read_key(winreg.HKEY_CURRENT_USER, ARP)


def runtime_present():
    import winreg
    for hive, prefix in [(winreg.HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\"),
                         (winreg.HKEY_CURRENT_USER, "SOFTWARE\\")]:
        if (read_key(hive, prefix + CLIENT) or {}).get("pv") not in (None, "", "0.0.0.0"):
            return True
    return False


def invoke(exe, args, expected):
    # Raw /D= must be last and unquoted. Wait for a self-copying uninstaller's
    # children, but test the actual caller's exit code, never a substituted one.
    command = (
        "$ErrorActionPreference='Stop'\n"
        "$p=Start-Process -FilePath $env:QA_PROGRAM -ArgumentList $env:QA_ARGS -Wait -PassThru\n"
        "exit $p.ExitCode"
    )
    result = subprocess.run(
        ["pwsh", "-NoProfile", "-NonInteractive", "-Command", command],
        env={**os.environ, "QA_PROGRAM": str(exe), "QA_ARGS": args}, timeout=60,
    )
    print(exe.name, args.split(" /D=")[0], "exit", result.returncode, flush=True)
    require(result.returncode == expected, f"Expected caller exit {expected}")


@contextmanager
def same_name_process(root):
    # A different executable with a pending, in-memory edit. Never start or
    # terminate the app, use a system process as a stand-in, or read user files.
    exe = root / "kiri.exe"
    source = """
fn main() {
    let note = String::from("pending edit");
    println!("ready");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    println!("{note}");
}
"""
    subprocess.run(["rustc", "-", "--crate-name", "qa_edit", "-o", str(exe)],
                   input=source, text=True, cwd=root, check=True, timeout=45)
    with subprocess.Popen([str(exe)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as process:
        try:
            require(process.stdout.readline().strip() == "ready", "Fixture did not start")
            yield process
        finally:
            output, _ = process.communicate(timeout=10)
            require(process.returncode == 0 and output.strip() == "pending edit",
                    "Lost the in-memory edit")


def verify(folder, version, files):
    uninstaller = folder / "uninstall.exe"
    expected = {
        "DisplayName": "kiri", "DisplayVersion": version, "Publisher": "yuxino",
        "InstallLocation": f'"{folder}"', "MainBinaryName": "kiri.exe",
        "UninstallString": f'"{uninstaller}"',
        "QuietUninstallString": f'"{uninstaller}" /S',
    }
    entry = registration() or {}
    for key, value in expected.items():
        require(entry.get(key) == value, f"Wrong or absent HKCU {key}")
    for name, value in files.items():
        require(digest(folder / name) == value, f"Payload changed: {name}")
    return digest(uninstaller)


def remove(folder, version, files):
    verify(folder, version, files)
    # Do not execute arbitrary text read from the registry.
    invoke(folder / "uninstall.exe", "/S", 0)
    require(registration() is None, "Uninstall key remains")
    for name in [*files, "uninstall.exe"]:
        require(not (folder / name).exists(), f"Uninstall left {name}")


def exercise(setup, installed, root, version, files):
    # Consume the stock CI installation only after all existing gates and uploads.
    remove(installed, version, files)
    folder = root / "Kiri R3 Test"
    destination = f" /D={folder}"
    require(runtime_present(), "No WebView2. Do not attempt bootstrap")
    invoke(setup, "/S" + destination, 0)
    before = verify(folder, version, files)
    for index, flags in enumerate(UPDATES):
        # Prove a real rewrite of a temporary resource, not just a zero exit.
        (folder / "ocr-runtime/NOTICE.txt").rename(root / f"notice-{index}.old")
        require(runtime_present(), "Missing WebView2 before update")
        invoke(setup, flags + destination, 0)
        before = verify(folder, version, files)
    with same_name_process(root) as process:
        conflicts = [(setup, f + destination) for f in UPDATES]
        conflicts.append((folder / "uninstall.exe", "/S"))
        for exe, flags in conflicts:
            invoke(exe, flags, 32)
            require(process.poll() is None, "Same-name process exited")
            require(verify(folder, version, files) == before, "Uninstaller changed")
    remove(folder, version, files)
    print("NSIS same-version checks passed. Missing-runtime and WinGet flows not tested.")


def main():
    check_host(os.environ)
    require(os.name == "nt", "Windows only")
    require(Path.cwd() == Path(os.environ["GITHUB_WORKSPACE"]).resolve(), "Wrong workspace")
    temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    installed = temp / "kiri-installed-review"
    require(installed.resolve(strict=True) == installed and
            Path(os.environ["KIRI_QA_INSTALLED_EXE"]).resolve(strict=True) == installed / "kiri.exe",
            "Expected only the job's temporary NSIS install")
    print("WinGet on PATH:", bool(shutil.which("winget")), "(no client commands)", flush=True)
    tauri = Path("src-tauri")
    config = json.loads((tauri / "tauri.conf.json").read_text(encoding="utf-8"))
    windows = json.loads((tauri / "tauri.windows.conf.json").read_text(encoding="utf-8"))
    release = tauri / "target/release"
    setup, = (release / "bundle/nsis").glob("*-setup.exe")
    files = {"kiri.exe": nsis_digest((release / "kiri.exe").read_bytes())}
    for cfg in (config, windows):
        for src, name in cfg["bundle"]["resources"].items():
            require(name.startswith("ocr-runtime/") and ".." not in Path(name).parts,
                    "Unexpected bundled resource")
            files[name] = digest(tauri / src)
    require("ocr-runtime/nbocr.exe" in files, "Missing OCR helper")
    print("NSIS", setup.name, config["version"], digest(setup), "kiri.exe", files["kiri.exe"])
    require(runtime_present(), "Missing WebView2. Do not run the additional installer checks")
    # No forced cleanup on failure. The disposable VM owns the entire directory.
    root = Path(tempfile.mkdtemp(dir=temp, prefix="kiri-r3-"))
    exercise(setup.resolve(), installed, root, config["version"], files)


if __name__ == "__main__":
    main()
