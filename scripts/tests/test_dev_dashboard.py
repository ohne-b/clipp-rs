"""Windows regression checks using a throwaway Git workspace and recorder scope."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from uuid import uuid4

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
spec = importlib.util.spec_from_file_location("dev_dashboard", SCRIPTS / "dev-dashboard.py")
dev = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dev)


class Dashboard:
    closed = False

    def poll(self):
        return 0 if self.closed else None


class LocalMainTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory(prefix="clipp-dev-fixture-")
        self.addCleanup(temporary.cleanup)
        work = Path(temporary.name)
        self.repo = work / "original checkout"
        self.repo.mkdir()
        self.git(self.repo, "init", "--initial-branch=main")
        self.put(self.repo, "Cargo.toml",
                 '[workspace]\nmembers = ["apps/dashboard", "apps/engine"]\nresolver = "2"\n')
        self.put(self.repo, "Cargo.lock",
                 'version = 4\n[[package]]\nname = "clipp-dashboard"\nversion = "0.1.0"\n'
                 '[[package]]\nname = "clipp-engine"\nversion = "0.1.0"\n')
        for folder, package in (("dashboard", "clipp-dashboard"), ("engine", "clipp-engine")):
            self.put(self.repo, f"apps/{folder}/Cargo.toml",
                     f'[package]\nname = "{package}"\nversion = "0.1.0"\nedition = "2021"\n')
        self.dashboard_source(self.repo, "first")
        self.put(self.repo, "apps/engine/src/main.rs", 'fn main() { println!("recorder-one"); }\n')
        self.put(self.repo, "tools/fetch-media.ps1",
                 '$ErrorActionPreference = "Stop"\n'
                 'if (!(Test-Path Cargo.toml)) { throw "wrong cwd" }\n'
                 '$null = New-Item -ItemType Directory -Force tools/media\n'
                 'Set-Content tools/media/fixture.txt "media-one"\n')
        self.put(self.repo, ".gitignore", "/target/\n")
        self.commit(self.repo, "initial main")
        self.first = dev.main_commit(self.repo)
        self.git(self.repo, "update-ref", "refs/remotes/origin/main", self.first)
        self.original = work / "linked checkout"
        self.git(self.repo, "worktree", "add", "-b", "feature", str(self.original))
        self.dashboard_source(self.original, "feature")
        self.commit(self.original, "feature branch")
        self.dashboard_source(self.original, "dirty feature")
        self.put(self.original, ".cargo/config.toml", "invalid TOML")
        self.git(self.repo, "switch", "-c", "mixed")
        self.put(self.repo, ".cargo/config.toml", "also invalid TOML")
        self.main = work / "main checkout"
        self.git(self.repo, "worktree", "add", str(self.main), "main")
        self.stage = dev.stage_directory(self.original)
        self.stage.mkdir(parents=True)
        scope = "watch-test-" + uuid4().hex[:12]
        self.env = dict(os.environ, LOCALAPPDATA=str(work / "appdata"), CLIPP_SCOPE=scope)
        self.library = Path(self.env["LOCALAPPDATA"]) / "clipp-rs-tests" / scope
        self.library.mkdir(parents=True)
        self.engine = self.library / "engine.lock"
        self.assertTrue(self.stage.samefile(self.repo / "target/dev-dashboard"))

    def git(self, root, *args):
        return dev.git(root, "-c", "user.name=Watcher Fixture", "-c", "user.email=fixture@example.invalid",
                       "-c", "commit.gpgsign=false", *args).stdout

    def put(self, root, name, content):
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")

    def dashboard_source(self, root, value):
        self.put(root, "apps/dashboard/src/main.rs", f'fn main() {{ println!("{value}"); }}\n')

    def commit(self, root, message):
        self.git(root, "add", "-A")
        self.git(root, "commit", "-m", message)

    def merge_dashboard(self, value):
        self.git(self.main, "switch", "-c", "approved-" + value)
        self.dashboard_source(self.main, value)
        self.commit(self.main, value)
        self.git(self.main, "switch", "main")
        self.git(self.main, "merge", "--no-ff", "--no-edit", "approved-" + value)

    def test_existing_watcher_keeps_ownership(self):
        scope = self.env["CLIPP_SCOPE"]
        with dev.lease(self.library.parent / f"{scope}.watch.lock") as locked, \
                patch.object(dev, "ROOT", self.original), patch.object(dev, "SCOPE", scope), \
                patch.dict(os.environ, self.env), patch.object(dev, "watch") as watch:
            self.assertTrue(locked)
            with self.assertRaisesRegex(SystemExit, "already running"):
                dev.main()
            watch.assert_not_called()

    def test_local_merges_keep_the_recorder_and_failed_build_keeps_the_window(self):
        self.exercise_reload(close_during_restart=False)

    def test_closing_the_window_during_handoff_leaves_only_the_replacement_engine(self):
        self.exercise_reload(close_during_restart=True)

    def test_busy_or_lost_reply_does_not_confirm_a_running_recorder_restart(self):
        reply = self.stage / "reply.json"
        def busy(*args, **kwargs):
            reply.write_text(json.dumps({"Err": "Engine busy or shutting down"}))

        with patch.object(dev.subprocess, "run", side_effect=busy):
            self.assertFalse(dev.request_restart("engine", 17, self.env, reply))
        with patch.object(dev.subprocess, "run"), patch.object(dev, "process_exited") as exited:
            for exited.return_value in (False, True):
                self.assertEqual(dev.request_restart("engine", 17, self.env, reply), exited.return_value)

    def exercise_reload(self, close_during_restart):
        launches = []
        requests = []
        engine_starts = []
        ready = dialog = False
        engine_binary = None
        holder = None
        exited = False
        recorder = self.library / "recorder-state"
        recorder.write_text("recording")
        original_popen = subprocess.Popen

        def unlock():
            nonlocal holder
            if holder is not None:
                holder.__exit__(None, None, None)
                holder = None

        self.addCleanup(unlock)

        def launch(command, **kwargs):
            nonlocal engine_binary, holder
            program = Path(command[0])
            if program.name == "clipp-engine.exe" and command[1:] == ["--background"]:
                self.assertIsNone(holder)
                child = Dashboard()
                engine_starts.append(program)
                if len(engine_starts) == 2:
                    child.closed = True  # First replacement exits before opening its pipe.
                    return child
                holder = dev.lease(self.engine)
                self.assertTrue(holder.__enter__())
                engine_binary = program
                return child
            if program.name != "clipp-dashboard.exe":
                return original_popen(command, **kwargs)
            self.assertEqual(kwargs["env"]["CLIPP_SCOPE"], self.env["CLIPP_SCOPE"])
            self.assertEqual(kwargs["env"]["CLIPP_DEV_WATCHER"], "1")
            with original_popen(command, env=kwargs["env"], stdout=subprocess.PIPE, text=True) as process:
                version = process.communicate(timeout=10)[0].strip()
                self.assertEqual(process.returncode, 0)
            binary = program.with_name("clipp-engine.exe")
            self.assertIsNotNone(holder)
            self.assertEqual(engine_binary, binary)
            dashboard = Dashboard()
            dashboard.pid = len(launches) + 1
            launches.append((version, dashboard, binary))
            return dashboard

        def close(dashboard, _marker):
            self.assertIs(dashboard, launches[-1][1])
            if dialog:
                return False
            dashboard.closed = True
            return True

        def restart(binary, pid, env, _reply):
            self.assertEqual((binary, pid, env["CLIPP_SCOPE"]), (engine_binary, 17, self.env["CLIPP_SCOPE"]))
            bundles = self.stage / "main"
            staged = next(bundle for bundle in bundles.iterdir() if bundle != binary.parent)
            self.assertTrue((staged / "clipp-dashboard.exe").is_file())
            self.assertEqual((staged / "media/fixture.txt").read_text().strip(), "media-one")
            state = recorder.read_text()
            requests.append(state)
            return state == "idle"

        def ticks():
            nonlocal exited, ready, dialog
            yield
            self.assertEqual(len(engine_starts), 1)
            self.assertFalse(launches)
            ready = True
            yield
            self.assertEqual([item[0] for item in launches], ["first"])
            self.git(self.original, "switch", "-f", "-c", "other-feature")
            self.dashboard_source(self.original, "different feature")
            self.commit(self.original, "another feature")
            yield
            self.assertEqual(len(launches), 1)
            self.merge_dashboard("local-merge")
            self.assertEqual(self.git(self.original, "rev-parse", "origin/main").decode().strip(), self.first)
            yield
            self.assertEqual([item[0] for item in launches], ["first", "local-merge"])
            self.assertTrue(launches[0][1].closed)
            self.assertEqual(launches[0][2], launches[1][2])
            self.put(self.main, "apps/dashboard/src/main.rs", "compile_error!(\"fixture failure\");\n")
            self.commit(self.main, "broken dashboard")
            yield
            self.assertEqual(len(launches), 2)
            self.assertFalse(launches[1][1].closed)
            self.dashboard_source(self.main, "after-restart")
            self.put(self.main, "apps/engine/src/main.rs", 'fn main() { println!("recorder-two"); }\n')
            self.commit(self.main, "recorder update")
            yield
            self.assertEqual(recorder.read_text(), "recording")
            self.assertFalse(launches[1][1].closed)
            recorder.write_text("exporting")
            yield
            self.assertEqual(recorder.read_text(), "exporting")
            self.assertEqual(len(launches), 2)
            self.assertFalse(launches[1][1].closed)
            recorder.write_text("idle")
            yield
            self.assertEqual(requests, ["recording", "exporting", "idle"])
            self.assertFalse(launches[1][1].closed)
            if close_during_restart:
                launches[1][1].closed = True
            self.put(self.main, "apps/dashboard/src/main.rs", "compile_error!(\"newer commit\");\n")
            self.commit(self.main, "main advances while recorder shuts down")
            unlock()
            yield
            exited = True
            ready = False
            yield
            self.assertEqual(len(engine_starts), 2)
            yield
            self.assertEqual(len(engine_starts), 3)
            yield
            self.assertEqual(len(launches), 2)
            self.assertTrue(launches[1][2].is_file())
            ready = True
            if close_during_restart:
                yield  # The watcher exits once the new engine is ready.
                self.fail("Manually closed dashboard reopened")
            dialog = True
            yield
            self.assertFalse(launches[1][1].closed)
            self.assertEqual(engine_binary, engine_starts[-1])
            dialog = False
            yield
            self.assertEqual([item[0] for item in launches], ["first", "local-merge", "after-restart"])
            self.assertNotEqual(launches[1][2], launches[2][2])
            self.assertEqual(subprocess.check_output([engine_binary], text=True).strip(), "recorder-two")
            self.assertTrue(launches[1][1].closed)
            yield
            self.assertFalse(launches[2][1].closed)
            launches[2][1].closed = True
            yield

        steps = ticks()

        with patch.object(dev.subprocess, "Popen", side_effect=launch), \
                patch.object(dev.time, "sleep", side_effect=lambda _: next(steps)), \
                patch.object(dev, "window", return_value=None), \
                patch.object(dev, "running_engine", side_effect=lambda _: (engine_binary, 17)), \
                patch.object(dev, "engine_ready", side_effect=lambda *args: ready), \
                patch.object(dev, "close_dashboard", side_effect=close), \
                patch.object(dev, "process_exited", side_effect=lambda _: exited), \
                patch.object(dev, "request_restart", side_effect=restart):
            dev.watch(self.original, self.stage, self.library, self.env)
        if close_during_restart:
            self.assertEqual(len(launches), 2)
            self.assertEqual(len(engine_starts), 3)
            self.assertIsNotNone(holder)


if __name__ == "__main__":
    unittest.main()
