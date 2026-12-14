import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location(
    "validate_macos", Path(__file__).parents[1] / "scripts/validate_macos.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def artifact(executable, *, kind="lib", test=True, name="clipcat"):
    return {"reason": "compiler-artifact", "target": {"name": name, "kind": [kind]},
            "profile": {"test": test}, "executable": str(executable)}


class MacCatalogTests(unittest.TestCase):
    def test_catalog_runs_reported_library_test_outside_deps_and_never_main(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            library = output / "target/release/build/clipcat/hash/out/clipcat-test"
            main = output / "target/release/build/clipcat/other/out/clipcat-main"
            library.parent.mkdir(parents=True)
            main.parent.mkdir(parents=True)
            library.touch()
            main.touch()
            records = [artifact(main, kind="bin"), artifact(main, test=False),
                       artifact(main, name="other"), artifact(library)]
            calls = []

            def run(command, **kwargs):
                calls.append(command)
                if command[0] == "cargo":
                    return subprocess.CompletedProcess(command, 0, "\n".join(map(json.dumps, records)), "")
                self.assertEqual(command, [str(library.resolve()), "--ignored", "--exact",
                    "platform::app_catalog::tests::mac_catalog_finds_known_fixture_application", "--nocapture"])
                self.assertEqual(kwargs["env"]["CLIPCAT_CATALOG_FIXTURE_PID"], "123")
                (output / "catalog-result.json").write_text(json.dumps({
                    "known_fixture_pid": 123, "production_catalog_verified": True}))
                return subprocess.CompletedProcess(command, 0)

            with patch.object(module.subprocess, "run", side_effect=run):
                result = module.validate_catalog(output, 123)
            self.assertTrue(result["production_catalog_verified"])
            self.assertEqual(calls[0], ["cargo", "test", "--offline", "--locked", "--release",
                                      "--lib", "--no-run", "--message-format=json"])
            self.assertEqual(len(calls), 2)
            self.assertTrue(all("--list" not in command for command in calls))
            self.assertTrue(all(command[0] != str(main.resolve()) for command in calls))

    def test_missing_library_test_artifact_fails_closed_without_executing_main(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            main = output / "clipcat-main"
            main.touch()
            records = [artifact(main, kind="bin"), artifact(main, test=False),
                       artifact(output / "missing-test-executable")]
            with patch.object(module.subprocess, "run", return_value=subprocess.CompletedProcess(
                    [], 0, "\n".join(map(json.dumps, records)), "")) as run:
                with self.assertRaisesRegex(RuntimeError, "library-test"):
                    module.validate_catalog(output, 123)
            self.assertEqual(run.call_count, 1)
            self.assertEqual(run.call_args.args[0][0], "cargo")

    def test_known_prebuilt_library_test_does_not_repeat_cargo_resolution(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            library = output / "known-library-test"
            library.touch()
            def produce_result(command, **kwargs):
                (output / "catalog-result.json").write_text(json.dumps({
                    "known_fixture_pid": 123, "production_catalog_verified": True}))
                return subprocess.CompletedProcess(command, 0)

            with patch.object(module.subprocess, "run", side_effect=produce_result) as run:
                module.validate_catalog(output, 123, library)
            self.assertEqual(run.call_count, 1)
            self.assertEqual(run.call_args.args[0][0], str(library.resolve()))
            self.assertNotIn("--list", run.call_args.args[0])

    def test_success_exit_without_fresh_evidence_rejects_old_matching_pid_result(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            library = output / "known-library-test"
            library.touch()
            (output / "catalog-result.json").write_text(json.dumps({
                "known_fixture_pid": 123, "production_catalog_verified": True}))
            # A libtest --exact name mismatch exits successfully with zero
            # tests. Its absence of fresh output must not accept an old report.
            with patch.object(module.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)):
                with self.assertRaisesRegex(RuntimeError, "fresh"):
                    module.validate_catalog(output, 123, library)

    def test_missing_artifact_prevents_starting_smoke_gui_child(self):
        with tempfile.TemporaryDirectory() as directory:
            with patch.object(module.sys, "platform", "darwin"), \
                    patch.dict(os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_TEMP": directory}), \
                    patch.object(module.Path, "home", return_value=Path(directory)), \
                    patch.object(module.time, "sleep"), \
                    patch.object(module.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "", "")), \
                    patch.object(module.subprocess, "Popen") as launch:
                with self.assertRaisesRegex(RuntimeError, "library-test"):
                    module.main()
                launch.assert_not_called()


if __name__ == "__main__":
    unittest.main()
