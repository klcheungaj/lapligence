#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import re
import sys
import tarfile
import zipfile
from pathlib import Path

PLATFORMS = (
    "linux-x86_64",
    "linux-arm64",
    "windows-x86_64",
    "windows-arm64",
    "macos-arm64",
)
LSP_ONLY_PLATFORMS = frozenset({"windows-arm64"})
CI_RUN_EVENTS = frozenset({"push", "workflow_dispatch"})

VERSION_LINE = re.compile(r'version\s*=\s*"([^"]+)"\s*(#.*)?')
FULL_SHA = re.compile(r"[0-9a-f]{40}")


class ReleaseError(Exception):
    pass


def package_version(manifest):
    in_package = False
    for line in Path(manifest).read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            header = stripped.split("#", 1)[0].replace(" ", "")
            in_package = header == "[package]"
            continue
        if not in_package or not re.match(r"version\b", stripped):
            continue
        match = VERSION_LINE.fullmatch(stripped)
        if match is None:
            raise ReleaseError(f"{manifest}: [package] version is not a quoted string: {stripped}")
        return match.group(1)
    raise ReleaseError(f"{manifest}: [package] has no version")


def tag_problem(tag, version):
    if tag == f"v{version}":
        return None
    return f"tag {tag} does not name the package version {version} (expected v{version})"


def archive_name(version, platform):
    extension = "zip" if platform.startswith("windows-") else "tar.gz"
    return f"lapligence-{version}-{platform}.{extension}"


def artifact_name(platform):
    return f"lapligence-{platform}"


def artifact_names():
    return [artifact_name(platform) for platform in PLATFORMS]


def release_files(version):
    names = []
    for platform in PLATFORMS:
        archive = archive_name(version, platform)
        names += [archive, f"{archive}.sha256"]
    return names


def expected_members(platform):
    suffix = ".exe" if platform.startswith("windows-") else ""
    members = {f"llg_ls{suffix}", "LICENSE", "readme.md"}
    if platform not in LSP_ONLY_PLATFORMS:
        members.add(f"llg{suffix}")
    return members


def archive_members(path):
    if path.name.endswith(".zip"):
        with zipfile.ZipFile(path) as archive:
            return archive.namelist()
    with tarfile.open(path) as archive:
        return archive.getnames()


def digest(path):
    hasher = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            hasher.update(block)
    return hasher.hexdigest()


def json_documents(text):
    decoder = json.JSONDecoder()
    documents = []
    position = 0
    while True:
        while position < len(text) and text[position].isspace():
            position += 1
        if position == len(text):
            return documents
        document, position = decoder.raw_decode(text, position)
        documents.append(document)


def items(documents, key=None):
    found = []
    for document in documents:
        if isinstance(document, list):
            found.extend(document)
        elif key is not None and isinstance(document, dict) and key in document:
            found.extend(document[key])
        else:
            found.append(document)
    return found


def name_difference(present, expected):
    missing = sorted(set(expected) - set(present))
    unexpected = sorted(set(present) - set(expected))
    parts = []
    if missing:
        parts.append(f"missing {', '.join(missing)}")
    if unexpected:
        parts.append(f"unexpected {', '.join(unexpected)}")
    return "; ".join(parts)


def latest_ci_run(runs, commit, tag):
    candidates = [
        run for run in runs if run.get("event") in CI_RUN_EVENTS and run.get("head_sha") == commit
    ]
    if not candidates:
        raise ReleaseError(
            f"no push or dispatch CI run of {commit} exists yet. If it was just pushed to "
            f"master, rerun this workflow after that CI run passes; otherwise run CI on {tag} "
            "(Actions, CI, Run workflow) and rerun this workflow after it passes"
        )
    run = max(candidates, key=lambda run: (run.get("created_at", ""), run.get("id", 0)))
    url = run.get("html_url", run.get("id"))
    if run.get("status") != "completed":
        raise ReleaseError(
            f"the latest CI run of {commit} is {run.get('status')} ({url}); "
            "rerun this workflow after it passes"
        )
    if run.get("conclusion") != "success":
        raise ReleaseError(
            f"the latest CI run of {commit} concluded {run.get('conclusion')} ({url}); "
            "rerun or fix that CI run, then rerun this workflow"
        )
    return run["id"]


def run_artifact_problem(artifacts, run_id, tag):
    available = {artifact["name"] for artifact in artifacts if not artifact.get("expired")}
    missing = [name for name in artifact_names() if name not in available]
    if not missing:
        return None
    return (
        f"CI run {run_id} no longer has {', '.join(missing)} (expired, or deleted by a newer "
        f"master run); run CI on {tag} (Actions, CI, Run workflow) and rerun this workflow "
        "after it passes"
    )


def release_target(releases, tag, commit):
    matches = [release for release in releases if release.get("tag_name") == tag]
    if not matches:
        return None
    if len(matches) > 1:
        ids = ", ".join(str(release.get("id")) for release in matches)
        raise ReleaseError(f"{len(matches)} releases name {tag} ({ids}); delete the extra drafts")
    release = matches[0]
    if not release.get("draft"):
        raise ReleaseError(
            f"release {tag} ({release.get('id')}) is already published; this workflow only "
            "fills drafts"
        )
    target = release.get("target_commitish", "")
    if FULL_SHA.fullmatch(target or "") and target != commit:
        raise ReleaseError(
            f"draft {tag} ({release.get('id')}) was made for commit {target}, but {tag} now "
            f"points at {commit}; delete the draft and rerun this workflow"
        )
    upload_url = release.get("upload_url", "").split("{", 1)[0]
    if not upload_url:
        raise ReleaseError(f"release {tag} ({release.get('id')}) has no upload_url")
    return release["id"], upload_url


def replaced_assets(assets, version):
    names = set(release_files(version))
    return [asset["id"] for asset in assets if asset.get("name") in names]


def delete_candidates(artifacts, run_id):
    names = set(artifact_names())
    ids = []
    for artifact in artifacts:
        run = artifact.get("workflow_run") or {}
        if (
            artifact.get("name") in names
            and not artifact.get("expired")
            and isinstance(run.get("id"), int)
            and run["id"] < run_id
        ):
            ids.append(artifact["id"])
    return sorted(set(ids))


def verify(version, directory):
    directory = Path(directory)
    present = [path.name for path in directory.iterdir() if path.is_file()]
    difference = name_difference(present, release_files(version))
    if difference:
        return [f"{directory}: {difference}"]
    problems = []
    for platform in PLATFORMS:
        archive = directory / archive_name(version, platform)
        recorded = (directory / f"{archive.name}.sha256").read_text(encoding="ascii").split()
        actual = [digest(archive), archive.name]
        if recorded != actual:
            problems.append(f"{archive.name}.sha256 records {recorded}, expected {actual}")
        try:
            members = sorted(archive_members(archive))
        except (OSError, tarfile.TarError, zipfile.BadZipFile) as error:
            problems.append(f"{archive.name}: unreadable archive: {error}")
            continue
        wanted = sorted(expected_members(platform))
        if members != wanted:
            problems.append(f"{archive.name} holds {members}, expected {wanted}")
    return problems


def uploaded_problems(version, directory, uploaded):
    directory = Path(directory)
    attached = {asset.get("name"): asset for asset in uploaded}
    problems = []
    for name in release_files(version):
        path = directory / name
        asset = attached.get(name)
        if not path.is_file():
            problems.append(f"{name}: missing from {directory}")
        elif asset is None:
            problems.append(f"{name}: not uploaded to the release")
        elif asset.get("state") != "uploaded":
            problems.append(f"{name}: release asset state is {asset.get('state')}")
        elif asset.get("size") != path.stat().st_size:
            problems.append(
                f"{name}: release asset holds {asset.get('size')} bytes, "
                f"expected {path.stat().st_size}"
            )
        elif asset.get("digest") and asset["digest"] != f"sha256:{digest(path)}":
            problems.append(f"{name}: release asset digest {asset['digest']} differs")
    return problems


def report(problems):
    prefix = "::error::" if os.environ.get("GITHUB_ACTIONS") == "true" else "error: "
    for problem in problems:
        print(prefix + " ".join(str(problem).split()), file=sys.stderr)
    return 1 if problems else 0


def stdin_documents():
    return json_documents(sys.stdin.read())


def parser():
    root = argparse.ArgumentParser(
        description="Name, list and check the release packages CI builds and the release "
        "workflow attaches. Subcommands that read GitHub API responses take them on stdin "
        "(gh api --paginate output: one or more JSON documents)."
    )
    root.add_argument("--manifest", default="Cargo.toml")
    commands = root.add_subparsers(dest="command", required=True)
    version = commands.add_parser(
        "version", help="print the package version; with --tag, fail unless the tag names it"
    )
    version.add_argument("--tag")
    for command, text in (
        ("archive", "print one platform's archive name"),
        ("artifact", "print one platform's CI artifact name"),
    ):
        commands.add_parser(command, help=text).add_argument("platform", choices=PLATFORMS)
    commands.add_parser("artifacts", help="print the CI artifact name of each package")
    ci_run = commands.add_parser(
        "ci-run",
        help="print the id of the commit's latest push or dispatch CI run; fail unless it "
        "passed (stdin: workflow runs)",
    )
    ci_run.add_argument("--commit", required=True)
    ci_run.add_argument("--tag", required=True)
    run_artifacts = commands.add_parser(
        "run-artifacts", help="fail unless a run has every package artifact (stdin: its artifacts)"
    )
    run_artifacts.add_argument("--run-id", required=True)
    run_artifacts.add_argument("--tag", required=True)
    release = commands.add_parser(
        "release",
        help="print 'create', or the id and upload URL of the tag's draft to fill; fail for a "
        "published release (stdin: releases, or a create response)",
    )
    release.add_argument("--tag", required=True)
    release.add_argument("--commit", required=True)
    commands.add_parser(
        "replaced-assets", help="print the ids of a release's package assets (stdin: its assets)"
    )
    candidates = commands.add_parser(
        "delete-candidates",
        help="print the ids of unexpired package artifacts of earlier runs (stdin: artifacts)",
    )
    candidates.add_argument("--run-id", type=int, required=True)
    verify_command = commands.add_parser(
        "verify", help="check a directory holds exactly the packages and their checksums"
    )
    verify_command.add_argument("directory")
    uploaded = commands.add_parser(
        "uploaded",
        help="check every package of a directory was uploaded with its size and digest "
        "(stdin: the upload responses)",
    )
    uploaded.add_argument("directory")
    return root


def run(args):
    if args.command == "artifact":
        print(artifact_name(args.platform))
    elif args.command == "artifacts":
        print("\n".join(artifact_names()))
    elif args.command == "ci-run":
        print(latest_ci_run(items(stdin_documents(), "workflow_runs"), args.commit, args.tag))
    elif args.command == "run-artifacts":
        problem = run_artifact_problem(items(stdin_documents(), "artifacts"), args.run_id, args.tag)
        return report([problem] if problem else [])
    elif args.command == "release":
        target = release_target(items(stdin_documents()), args.tag, args.commit)
        print("create" if target is None else f"{target[0]}\t{target[1]}")
    elif args.command == "delete-candidates":
        for artifact_id in delete_candidates(items(stdin_documents(), "artifacts"), args.run_id):
            print(artifact_id)
    else:
        version = package_version(args.manifest)
        if args.command == "version":
            problem = tag_problem(args.tag, version) if args.tag is not None else None
            if problem is not None:
                return report([problem])
            print(version)
        elif args.command == "archive":
            print(archive_name(version, args.platform))
        elif args.command == "replaced-assets":
            for asset_id in replaced_assets(items(stdin_documents()), version):
                print(asset_id)
        elif args.command == "verify":
            return report(verify(version, args.directory))
        else:
            return report(uploaded_problems(version, args.directory, items(stdin_documents())))
    return 0


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        return run(args)
    except (OSError, ValueError, KeyError, ReleaseError) as error:
        return report([error])


if __name__ == "__main__":
    sys.exit(main())
