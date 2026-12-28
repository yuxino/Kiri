"""One visible Intel run. Raw application/guard logs never leave the runner."""
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import time

HERE = Path(__file__).resolve().parent
HOST = Path.cwd() / "host"


def require(condition, reason):
    if not condition:
        raise SystemExit("UNVERIFIED " + reason)


def run_once():
    require(os.environ.get("GITHUB_RUN_ATTEMPT") == "1" and os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("GITHUB_RUN_NUMBER") == "1"
            and os.environ.get("GITHUB_REF") == "refs/heads/qa/kiri-282-intel"
            and os.environ.get("GITHUB_REPOSITORY") == "yuxino/Kiri"
            and os.uname().machine == "x86_64", "runner scope")
    os.umask(0o077)
    os.chdir(HOST)
    for directory in ["home", "tmp"]:
        Path(directory).mkdir()
    args = [str(HOST / "target/debug/kiri-timing-lab")]
    for n, expected in [
        (18, "4130b7c195377854161872cf959127c31ccfab805f87bc6c534207dd4bd69d0d"),
        (24, "f4a6ee340af0bbb14e8e1a6e5f8e2b874ea3d198bab93e4446d4c7ae39f26fbd")
    ]:
        case = json.loads((HERE / f"fixtures/case{n}.json").read_text())
        movie = HERE / f"fixtures/case{n}.mp4"
        require(case["file"] == movie.name and case["duration"] == n and not movie.is_symlink()
                and hashlib.sha256(movie.read_bytes()).hexdigest() == expected
                and movie.stat().st_dev == Path("tmp").stat().st_dev, "fixture identity or volume")
        args.extend([case["id"] if n == 18 else "swap", str(movie), json.dumps(case["saved"])])
    env = dict(PATH="/usr/bin:/bin", HOME=str(HOST/"home"), CFFIXED_USER_HOME=str(HOST/"home"),
               TMPDIR=str(HOST/"tmp")+"/", TOKIO_WORKER_THREADS="1", RAYON_NUM_THREADS="1", LANG="en_US.UTF-8")
    Path("USED").touch(exist_ok=False)
    origin = ctypes.CDLL(str(HOST / "origin.dylib"))
    origin.markOrigin.restype = ctypes.c_uint64
    with open("run.log", "xb") as out:
        start = time.monotonic()
        mark = origin.markOrigin()
        require(mark and origin.sameOrigin(), "invalid GUI origin")
        try:
            result = subprocess.run(args, env=env, input=struct.pack("=Qi", mark, origin.transientHandle()),
                                    stdout=out, stderr=subprocess.DEVNULL, timeout=100)
        except subprocess.TimeoutExpired:
            raise SystemExit("UNVERIFIED process timeout")
        finally:
            restored = bool(origin.sameOrigin())
            print("restored", restored, "elapsed_ms", round((time.monotonic()-start)*1000))
    lines = Path("run.log").read_text().splitlines()
    print("exit", result.returncode)
    for line in lines:
        if re.fullmatch(r"t_ns=\d+ phase=\d+ event=\d+ owner=\d+ originalActive=\d selfActive=\d known=\d input=\d action=\d stop=\d+", line):
            print(line)
        elif re.fullmatch(r"WK PIXEL (draw|raf|video|open) [a-z-]+ \d+ [0-9.]+ [0-9.]+", line):
            print(line)
    require(result.returncode == 0 and restored, "guard, process or restore")
    return lines


def judge(lines):
    require(lines.count("sample audio tracks=0") == 2, "video tracks")
    actions = [int(m[1]) for line in lines if (m := re.fullmatch(
        r"t_ns=\d+ phase=\d+ event=\d+ owner=\d+ originalActive=\d selfActive=\d known=1 input=0 action=(\d+) stop=0",
        line)) and m[1] != "0"]
    require(actions == [1, 2, 4, 3], "ready, show, key or completion")
    require("display verified" in lines and "focus=true" in lines
            and any(x.startswith("WK visible focused visible true ") for x in lines), "visible focus")
    for stage in ("opening", "play", "original"):
        require(any(x.startswith("WK play " + stage + " ") for x in lines), "no play event in " + stage)
    require(lines.count("WK sequence ended") == 1 and "Exit done=true" in lines, "incomplete sequence")
    require(not any(x.startswith(("WK reject", "WK error", "WK UNREADABLE", "WK stopped", "WK timeout",
                                  "WK lost focus", "WK media-error")) for x in lines), "page error")
    reports = [json.loads(x[len("WK proof "):]) for x in lines if x.startswith("WK proof ")]
    require(len(reports) == 1, "missing pixel proof")
    p = reports[0]

    def continuous(seq, first, last):
        return (bool(seq) and all(type(x) is int and 0 <= x < 720 for x in seq)
                and seq[-1] >= last and seq == list(range(first, seq[-1]+1)))

    def near(value, expected):
        return math.isclose(value, expected, rel_tol=0, abs_tol=0.001)

    reset, seek, cross = p["restored"], p["seekEnd"], p["crossing"]
    tracks = []
    for kind in ("draw", "raf"):
        # The last paused sample belongs to the same channel. Only collapse
        # the identical first paint repeated after the play-list reset.
        seq = [seek[kind]] + cross[kind]
        if len(seq) > 1 and seq[0] == seq[1]:
            seq = seq[1:]
        tracks.append(seq)
        print(kind, seq)
    print("open", p["openIds"], "open_raf", p["openRaf"], "play", p["openPlay"],
          "restored", reset["pixels"], "removed", p["removed"], "raw", p["raw"])
    checks = {
        "first": p["openPlay"] == [90] and continuous(p["openIds"], 90, 95)
                 and continuous(p["openRaf"], 90, 95),
        "restore": reset["pixels"] == [390] and reset["final"] == 390 and near(reset["time"], 13),
        "continuity": near(seek["time"], 8.5) and cross["paused"] and all(
            s[:15] == list(range(255,270)) and continuous(s[15:], 360, 375) for s in tracks),
        "cut": all(s[14:17] == [269,360,361] for s in tracks),
        "no_removed": not p["removed"] and all(s and s[-1] >= 375 and not any(270 <= n < 360 for n in s) for s in tracks),
        "original": p["rawIndependent"] and p["rawTime"] >= .65 and continuous(p["raw"], 0, 19),
        "return": p["unchanged"] and p["canExport"] and near(p["back"], 12.015),
    }
    for name, passed in checks.items():
        print(name, "PASS" if passed else "FAIL")
    if not all(checks.values()):
        raise SystemExit("Incomplete or incorrect visible pixel sequence")


if __name__ == "__main__":
    judge(run_once())
