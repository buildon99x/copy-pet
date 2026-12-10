"""Exercise the actual macOS app on an ephemeral GitHub-hosted runner.

The CI-only guard prevents replacing a developer's real ClipCat preferences.
Screen capture is optional: macOS screen-recording permission may be unavailable.
App survival, clipboard capture and saved state are required independently.
"""
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time


def validate_catalog(output, pid):
    """Run the already-built production collector test, without building.

    Cargo's dependency file distinguishes the library-test executable from the
    actual app binary, so probing --list can never accidentally launch the app.
    """
    deps = Path("target/release/deps")
    candidates = []
    for dependency in deps.glob("clipcat-*.d"):
        sources = dependency.read_text()
        executable = dependency.with_suffix("")
        if ("src/lib.rs" in sources and "src/main.rs" not in sources
                and "src/platform/app_catalog.rs" in sources
                and executable.is_file() and os.access(executable, os.X_OK)):
            candidates.append(executable)
    test_name = "platform::app_catalog::tests::mac_catalog_finds_known_fixture_application"
    for executable in sorted(candidates, key=lambda path: path.stat().st_mtime, reverse=True):
        listing = subprocess.run([str(executable), "--list"], capture_output=True, text=True,
                                 check=True, timeout=20)
        if test_name + ": test" not in listing.stdout:
            continue
        environment = dict(os.environ, CLIPCAT_CATALOG_FIXTURE_PID=str(pid))
        with (output / "catalog-test.log").open("w") as log:
            subprocess.run([str(executable), "--ignored", "--exact", test_name, "--nocapture"],
                           env=environment, stdout=log, stderr=log, check=True, timeout=30)
        result = json.loads((output / "catalog-result.json").read_text())
        assert result["known_fixture_pid"] == pid and result["production_catalog_verified"], result
        return result
    raise RuntimeError("The current native library-test executable lacks the production catalog regression.")


def main():
    if sys.platform != "darwin" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Run this smoke test only on an ephemeral macOS CI runner.")
    output = Path(os.environ["RUNNER_TEMP"]) / "clipcat-macos-validation"
    output.mkdir(parents=True, exist_ok=True)
    profile = Path.home() / "Library/Application Support/ClipCat"
    profile.mkdir(parents=True, exist_ok=True)
    state_path = profile / "state.json"
    state_path.write_text(json.dumps({
        "cat_kind": "british-shorthair", "lang": "ko", "auto_update": False,
        "sound_mode": 0, "onboarded": True, "clip_capture": True,
        "total_xp": 12345, "total_copies": 0,  # legacy fields must disappear on save
    }))
    tokens = [f"ClipCat macOS CI synthetic capture {os.getpid()} {n}" for n in range(3)]
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/clipcat").resolve()
    result = {"platform": platform.platform(), "architecture": platform.machine(), "binary": str(binary)}
    with (output / "app.log").open("w") as log:
        app = subprocess.Popen([str(binary)], stdout=log, stderr=log)
        try:
            time.sleep(3)
            if app.poll() is not None:
                raise RuntimeError(f"macOS app exited during startup: {app.returncode}")
            result["app_catalog"] = validate_catalog(output, app.pid)
            for token in tokens:
                subprocess.run(["pbcopy"], input=token.encode(), check=True)
                time.sleep(1.3)
                if app.poll() is not None:
                    raise RuntimeError(f"macOS app exited while collecting: {app.returncode}")
            # Normal autosave runs every 30 seconds; do not add a test-only
            # production hook or pretend SIGTERM performs a graceful save.
            deadline = time.monotonic() + 40
            while time.monotonic() < deadline:
                if app.poll() is not None:
                    raise RuntimeError(f"macOS app exited before autosave: {app.returncode}")
                state = json.loads(state_path.read_text())
                clips_path = profile / "clips.json"
                clips = json.loads(clips_path.read_text()) if clips_path.exists() else {}
                contents = {clip["text"] for clip in clips.get("clips", [])}
                if "total_xp" not in state and all(t in contents for t in tokens):
                    break
                time.sleep(1)
            else:
                raise RuntimeError("Three native clipboard captures were not saved before timeout.")
            assert state["cat_kind"] == "british-shorthair", state
            assert "total_xp" not in state and "total_copies" not in state, state
            # CoreGraphics reports window bounds in screen points. This catches
            # physical-pixel window requests shrinking the UI on Retina screens.
            probe = subprocess.run(["swift", "-e", r'''
import AppKit
import CoreGraphics
import Foundation
let pid = Int(CommandLine.arguments.last!)!
let all = (CGWindowListCopyWindowInfo(.optionAll, kCGNullWindowID) as? [[String: Any]]) ?? []
let bounds = all.filter { ($0[kCGWindowOwnerPID as String] as? Int) == pid }
    .compactMap { $0[kCGWindowBounds as String] as? [String: Any] }
let result: [String: Any] = ["backing_scale": NSScreen.main?.backingScaleFactor ?? 1.0,
                           "windows_points": bounds]
let data = try! JSONSerialization.data(withJSONObject: result, options: [.sortedKeys])
print(String(data: data, encoding: .utf8)!)
''', str(app.pid)], capture_output=True, text=True, check=True)
            geometry = json.loads(probe.stdout)
            assert any(abs(b.get("Width", 0) - 240) <= 1 and
                       abs(b.get("Height", 0) - 256) <= 1
                       for b in geometry["windows_points"]), geometry
            result["window_geometry"] = geometry
            result.update(app_survived=True, captured_synthetic_clips=3,
                          saved_cat=state["cat_kind"], saved_synthetic_clips=sorted(contents.intersection(tokens)))
            capture = subprocess.run(["screencapture", "-x", str(output / "desktop.png")],
                                     capture_output=True, text=True)
            result["screenshot_available"] = capture.returncode == 0
            if capture.returncode:
                result["screenshot_limitation"] = capture.stderr.strip()
            (output / "smoke-result.json").write_text(json.dumps(result, indent=2))
            print(json.dumps(result), flush=True)
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


if __name__ == "__main__":
    main()
