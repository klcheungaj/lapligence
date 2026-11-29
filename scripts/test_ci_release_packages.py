import contextlib
import hashlib
import io
import json
import os
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import ci_release_packages

COMMIT = "a" * 40
OTHER_COMMIT = "b" * 40


class ReleasePackagesTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.root = Path(self.scratch.name)
        self.manifest = self.root / "Cargo.toml"
        self.manifest.write_text(
            '[package]\nname = "lapligence"\nversion = "1.2.3"\n\n'
            '[dependencies]\nother = { version = "9.9.9" }\n',
            encoding="utf-8",
        )
        self.dist = self.root / "dist"
        self.dist.mkdir()
        environment = mock.patch.dict(os.environ)
        environment.start()
        self.addCleanup(environment.stop)
        os.environ.pop("GITHUB_ACTIONS", None)

    def tearDown(self):
        self.scratch.cleanup()

    def run_main(self, *arguments, stdin=""):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.object(sys, "stdin", io.StringIO(stdin)):
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                status = ci_release_packages.main(["--manifest", str(self.manifest), *arguments])
        return status, stdout.getvalue(), stderr.getvalue()

    def write_package(self, platform, members=None):
        archive = self.dist / ci_release_packages.archive_name("1.2.3", platform)
        members = sorted(members or ci_release_packages.expected_members(platform))
        if archive.name.endswith(".zip"):
            with zipfile.ZipFile(archive, "w") as handle:
                for member in members:
                    handle.writestr(member, member)
        else:
            source = self.root / "members"
            source.mkdir(exist_ok=True)
            with tarfile.open(archive, "w:gz") as handle:
                for member in members:
                    (source / member).write_text(member, encoding="utf-8")
                    handle.add(source / member, arcname=member)
        checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
        (self.dist / f"{archive.name}.sha256").write_text(
            f"{checksum}  {archive.name}\n", encoding="ascii"
        )
        return archive

    def write_all_packages(self):
        return [self.write_package(platform) for platform in ci_release_packages.PLATFORMS]

    def upload_responses(self, **overrides):
        responses = []
        for name in ci_release_packages.release_files("1.2.3"):
            path = self.dist / name
            response = {
                "name": name,
                "size": path.stat().st_size,
                "state": "uploaded",
                "digest": "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest(),
            }
            response.update(overrides.get(name, {}))
            responses.append(response)
        return "\n".join(json.dumps(response) for response in responses) + "\n"

    def test_version_reads_the_package_table(self):
        self.assertEqual(self.run_main("version"), (0, "1.2.3\n", ""))

    def test_version_allows_comments_and_ignores_other_tables(self):
        self.manifest.write_text(
            '[workspace]\nversion = "0.0.1"\n\n[ package ] # the crate\nname = "lapligence"\n'
            'version = "2.0.0"  # bumped\nedition = "2024"\n',
            encoding="utf-8",
        )
        self.assertEqual(self.run_main("version"), (0, "2.0.0\n", ""))

    def test_version_rejects_a_package_without_a_plain_version(self):
        self.manifest.write_text('[package]\nname = "lapligence"\n', encoding="utf-8")
        status, stdout, stderr = self.run_main("version")
        self.assertEqual((status, stdout), (1, ""))
        self.assertIn("[package] has no version", stderr)
        self.manifest.write_text("[package]\nversion.workspace = true\n", encoding="utf-8")
        status, _, stderr = self.run_main("version")
        self.assertEqual(status, 1)
        self.assertIn("not a quoted string", stderr)

    def test_version_accepts_only_the_matching_tag(self):
        self.assertEqual(self.run_main("version", "--tag", "v1.2.3"), (0, "1.2.3\n", ""))
        status, stdout, stderr = self.run_main("version", "--tag", "v1.2.4")
        self.assertEqual((status, stdout), (1, ""))
        self.assertIn("expected v1.2.3", stderr)
        status, _, stderr = self.run_main("version", "--tag", "1.2.3")
        self.assertEqual(status, 1)
        self.assertIn("expected v1.2.3", stderr)

    def test_errors_are_single_line_annotations_under_github_actions(self):
        os.environ["GITHUB_ACTIONS"] = "true"
        status, _, stderr = self.run_main("version", "--tag", "v9")
        self.assertEqual(status, 1)
        self.assertTrue(stderr.startswith("::error::tag v9"), stderr)
        self.assertEqual(stderr.count("\n"), 1)

    def test_archive_and_artifact_names_follow_the_platform(self):
        self.assertEqual(
            self.run_main("archive", "linux-arm64"),
            (0, "lapligence-1.2.3-linux-arm64.tar.gz\n", ""),
        )
        self.assertEqual(
            self.run_main("archive", "windows-x86_64"),
            (0, "lapligence-1.2.3-windows-x86_64.zip\n", ""),
        )
        self.assertEqual(
            self.run_main("artifact", "macos-arm64"), (0, "lapligence-macos-arm64\n", "")
        )
        with contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit):
                self.run_main("archive", "linux-riscv64")

    def test_artifacts_name_every_platform(self):
        status, stdout, _ = self.run_main("artifacts")
        self.assertEqual(status, 0)
        self.assertEqual(
            stdout.split(),
            [
                "lapligence-linux-x86_64",
                "lapligence-linux-arm64",
                "lapligence-windows-x86_64",
                "lapligence-windows-arm64",
                "lapligence-macos-arm64",
            ],
        )

    def test_windows_arm64_packages_only_the_language_server(self):
        self.assertEqual(
            ci_release_packages.expected_members("windows-arm64"),
            {"llg_ls.exe", "LICENSE", "readme.md"},
        )
        self.assertEqual(
            ci_release_packages.expected_members("macos-arm64"),
            {"llg", "llg_ls", "LICENSE", "readme.md"},
        )

    def test_api_pages_are_read_as_concatenated_documents(self):
        documents = ci_release_packages.json_documents('[{"a": 1}]\n[{"a": 2}][]{"b": 3}\n')
        self.assertEqual(documents, [[{"a": 1}], [{"a": 2}], [], {"b": 3}])
        self.assertEqual(
            ci_release_packages.items(documents), [{"a": 1}, {"a": 2}, {"b": 3}]
        )
        self.assertEqual(ci_release_packages.json_documents("  \n"), [])

    def ci_runs(self, *runs):
        return json.dumps({"total_count": len(runs), "workflow_runs": list(runs)})

    def ci_run(self, run_id, event, created, status="completed", conclusion="success"):
        return {
            "id": run_id,
            "event": event,
            "head_sha": COMMIT,
            "created_at": created,
            "status": status,
            "conclusion": conclusion,
            "html_url": f"https://example.invalid/runs/{run_id}",
        }

    def test_ci_run_takes_the_latest_push_or_dispatch_run(self):
        pages = self.ci_runs(
            self.ci_run(1, "push", "2026-11-27T01:00:00Z", conclusion="failure"),
            self.ci_run(2, "workflow_dispatch", "2026-11-27T03:00:00Z"),
            self.ci_run(3, "schedule", "2026-11-27T05:00:00Z", conclusion="failure"),
        )
        self.assertEqual(
            self.run_main("ci-run", "--commit", COMMIT, "--tag", "v1.2.3", stdin=pages),
            (0, "2\n", ""),
        )

    def test_ci_run_fails_when_the_latest_run_has_not_passed(self):
        running = self.ci_runs(
            self.ci_run(1, "push", "2026-11-27T01:00:00Z"),
            self.ci_run(2, "push", "2026-11-27T02:00:00Z", status="in_progress", conclusion=None),
        )
        status, stdout, stderr = self.run_main(
            "ci-run", "--commit", COMMIT, "--tag", "v1.2.3", stdin=running
        )
        self.assertEqual((status, stdout), (1, ""))
        self.assertIn("is in_progress", stderr)
        failed = self.ci_runs(self.ci_run(4, "push", "2026-11-27T01:00:00Z", conclusion="failure"))
        status, _, stderr = self.run_main(
            "ci-run", "--commit", COMMIT, "--tag", "v1.2.3", stdin=failed
        )
        self.assertEqual(status, 1)
        self.assertIn("concluded failure", stderr)

    def test_ci_run_without_a_run_says_to_wait_for_a_just_pushed_commit(self):
        only_schedule = self.ci_runs(self.ci_run(3, "schedule", "2026-11-27T05:00:00Z"))
        for pages in (self.ci_runs(), only_schedule):
            status, _, stderr = self.run_main(
                "ci-run", "--commit", COMMIT, "--tag", "v1.2.3", stdin=pages
            )
            self.assertEqual(status, 1)
            self.assertIn("If it was just pushed to master, rerun this workflow", stderr)

    def test_run_artifacts_require_every_unexpired_package(self):
        artifacts = [{"name": name, "expired": False} for name in ci_release_packages.artifact_names()]
        artifacts.append({"name": "nextest-archive-x86_64-unknown-linux-musl", "expired": True})
        pages = json.dumps({"artifacts": artifacts[:3]}) + json.dumps({"artifacts": artifacts[3:]})
        self.assertEqual(
            self.run_main("run-artifacts", "--run-id", "7", "--tag", "v1.2.3", stdin=pages),
            (0, "", ""),
        )
        artifacts[1]["expired"] = True
        del artifacts[4]
        status, _, stderr = self.run_main(
            "run-artifacts", "--run-id", "7", "--tag", "v1.2.3",
            stdin=json.dumps({"artifacts": artifacts}),
        )
        self.assertEqual(status, 1)
        self.assertIn("lapligence-linux-arm64, lapligence-macos-arm64", stderr)

    def release_item(self, release_id, tag, draft, target=COMMIT):
        return {
            "id": release_id,
            "tag_name": tag,
            "draft": draft,
            "target_commitish": target,
            "upload_url": f"https://uploads.example.invalid/releases/{release_id}/assets{{?name,label}}",
        }

    def release(self, stdin):
        return self.run_main("release", "--tag", "v1.2.3", "--commit", COMMIT, stdin=stdin)

    def test_release_creates_when_no_release_names_the_tag(self):
        pages = json.dumps([self.release_item(9, "v1.2.2", False)]) + "[]"
        self.assertEqual(self.release(pages), (0, "create\n", ""))
        self.assertEqual(self.release(""), (0, "create\n", ""))

    def test_release_reuses_the_tag_draft_or_a_create_response(self):
        url = "https://uploads.example.invalid/releases/7/assets"
        self.assertEqual(
            self.release(json.dumps([self.release_item(7, "v1.2.3", True)])),
            (0, f"7\t{url}\n", ""),
        )
        self.assertEqual(
            self.release(json.dumps(self.release_item(7, "v1.2.3", True))),
            (0, f"7\t{url}\n", ""),
        )
        branch_target = self.release_item(7, "v1.2.3", True, target="master")
        self.assertEqual(self.release(json.dumps([branch_target])), (0, f"7\t{url}\n", ""))

    def test_release_refuses_published_duplicate_or_other_commit_drafts(self):
        status, _, stderr = self.release(json.dumps([self.release_item(8, "v1.2.3", False)]))
        self.assertEqual(status, 1)
        self.assertIn("already published", stderr)
        pages = json.dumps([self.release_item(7, "v1.2.3", True)]) + json.dumps(
            [self.release_item(8, "v1.2.3", True)]
        )
        status, _, stderr = self.release(pages)
        self.assertEqual(status, 1)
        self.assertIn("2 releases name v1.2.3", stderr)
        moved = self.release_item(7, "v1.2.3", True, target=OTHER_COMMIT)
        status, _, stderr = self.release(json.dumps([moved]))
        self.assertEqual(status, 1)
        self.assertIn(f"was made for commit {OTHER_COMMIT}", stderr)

    def test_replaced_assets_are_the_package_assets_of_the_release(self):
        pages = json.dumps(
            [
                {"id": 1, "name": "lapligence-1.2.3-linux-x86_64.tar.gz"},
                {"id": 2, "name": "notes.txt"},
            ]
        ) + json.dumps([{"id": 3, "name": "lapligence-1.2.3-windows-arm64.zip.sha256"}])
        self.assertEqual(self.run_main("replaced-assets", stdin=pages), (0, "1\n3\n", ""))

    def test_delete_candidates_are_unexpired_packages_of_earlier_runs(self):
        artifacts = [
            {"id": 10, "name": "lapligence-linux-x86_64", "expired": False, "workflow_run": {"id": 5}},
            {"id": 11, "name": "lapligence-linux-x86_64", "expired": True, "workflow_run": {"id": 4}},
            {"id": 12, "name": "lapligence-linux-x86_64", "expired": False, "workflow_run": {"id": 9}},
            {"id": 13, "name": "lapligence-macos-arm64", "expired": False, "workflow_run": {"id": 3}},
            {"id": 14, "name": "nextest-archive-aarch64", "expired": False, "workflow_run": {"id": 3}},
            {"id": 15, "name": "lapligence-macos-arm64", "expired": False, "workflow_run": {}},
        ]
        pages = json.dumps({"artifacts": artifacts[:3]}) + json.dumps({"artifacts": artifacts[3:]})
        self.assertEqual(
            self.run_main("delete-candidates", "--run-id", "9", stdin=pages), (0, "10\n13\n", "")
        )

    def test_verify_accepts_the_complete_package_set(self):
        self.write_all_packages()
        self.assertEqual(self.run_main("verify", str(self.dist)), (0, "", ""))

    def test_verify_names_missing_and_unexpected_files(self):
        self.write_all_packages()
        (self.dist / "lapligence-1.2.3-macos-arm64.tar.gz").unlink()
        (self.dist / "extra.txt").write_text("x", encoding="ascii")
        status, _, stderr = self.run_main("verify", str(self.dist))
        self.assertEqual(status, 1)
        self.assertIn("missing lapligence-1.2.3-macos-arm64.tar.gz; unexpected extra.txt", stderr)

    def test_verify_rejects_a_package_of_another_version(self):
        self.write_all_packages()
        archive = self.dist / "lapligence-1.2.3-linux-x86_64.tar.gz"
        archive.rename(self.dist / "lapligence-1.2.2-linux-x86_64.tar.gz")
        self.assertEqual(self.run_main("verify", str(self.dist))[0], 1)

    def test_verify_rejects_a_wrong_checksum(self):
        self.write_all_packages()
        checksum = self.dist / "lapligence-1.2.3-windows-x86_64.zip.sha256"
        checksum.write_text("0" * 64 + "  lapligence-1.2.3-windows-x86_64.zip\n", encoding="ascii")
        status, _, stderr = self.run_main("verify", str(self.dist))
        self.assertEqual(status, 1)
        self.assertIn("windows-x86_64.zip.sha256 records", stderr)

    def test_verify_rejects_wrong_archive_members(self):
        self.write_all_packages()
        self.write_package("windows-arm64", members={"llg_ls.exe", "llg.exe", "LICENSE", "readme.md"})
        status, _, stderr = self.run_main("verify", str(self.dist))
        self.assertEqual(status, 1)
        self.assertIn("windows-arm64.zip holds", stderr)

    def test_uploaded_accepts_every_package_with_its_size_and_digest(self):
        self.write_all_packages()
        self.assertEqual(
            self.run_main("uploaded", str(self.dist), stdin=self.upload_responses()), (0, "", "")
        )
        no_digest = {name: {"digest": None} for name in ci_release_packages.release_files("1.2.3")}
        self.assertEqual(
            self.run_main("uploaded", str(self.dist), stdin=self.upload_responses(**no_digest)),
            (0, "", ""),
        )

    def test_uploaded_rejects_missing_short_pending_or_corrupt_uploads(self):
        self.write_all_packages()
        archive = "lapligence-1.2.3-linux-x86_64.tar.gz"
        lines = [
            line
            for line in self.upload_responses().splitlines()
            if json.loads(line)["name"] != f"{archive}.sha256"
        ]
        status, _, stderr = self.run_main("uploaded", str(self.dist), stdin="\n".join(lines))
        self.assertEqual(status, 1)
        self.assertIn(f"{archive}.sha256: not uploaded", stderr)
        for override, message in (
            ({"size": 1}, "holds 1 bytes"),
            ({"state": "new"}, "state is new"),
            ({"digest": "sha256:" + "0" * 64}, "digest sha256:"),
        ):
            status, _, stderr = self.run_main(
                "uploaded", str(self.dist), stdin=self.upload_responses(**{archive: override})
            )
            self.assertEqual(status, 1, override)
            self.assertIn(message, stderr)

    def test_uploaded_fails_for_an_empty_directory(self):
        status, _, stderr = self.run_main("uploaded", str(self.dist), stdin="")
        self.assertEqual(status, 1)
        self.assertIn("missing from", stderr)


if __name__ == "__main__":
    unittest.main()
