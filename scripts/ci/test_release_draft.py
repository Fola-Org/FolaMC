#!/usr/bin/env python3
"""Run the Build workflow's release-draft patch-notes pieces against a
matrix of repository states.

The pieces are lifted OUT OF `.github/workflows/build.yml` — never
copied — so this checks the exact shell the runner would run:

* the `Stage the patch notes` step (the one that copies the repo's
  `patches.md` into the release's asset folder) runs in a temporary
  checkout with and without the file, and its `GITHUB_OUTPUT` is read
  back the way the job's last step reads it;
* the `asset_type` rule of the upload step (Markdown for `patches.md`,
  binary for everything else) runs as the same shell function.

    python3 scripts/ci/test_release_draft.py [path/to/build.yml]

Exit 0 = every case matched. Any mismatch prints the case, the expected
and the actual outcome and exits 1.
"""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
from pathlib import Path

import yaml

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "build.yml"


def draft_steps(doc: dict) -> dict[str, dict]:
    """The release_draft job's steps, keyed by the leading phrase of
    their names (the names carry parentheticals and tails)."""
    job = doc["jobs"]["release_draft"]
    steps: dict[str, dict] = {}
    for step in job["steps"]:
        name = step.get("name", "")
        for phrase in STEP_PHRASES:
            if name.startswith(phrase):
                steps[phrase] = step
    return steps


STEP_PHRASES = (
    "Check out the patch notes",
    "Rename the payloads",
    "Stage the patch notes",
    "Create the untagged draft",
)


def run_stage(step: dict, checkout: Path) -> tuple[int, str, dict[str, str]]:
    """Run the staging step once inside `checkout`."""
    with tempfile.TemporaryDirectory() as tmp:
        github_output = Path(tmp) / "github_output"
        github_output.touch()
        script = step["run"]
        if "${{" in script:
            raise SystemExit(
                "the staging step splices a ${{ … }} expression into its shell text — "
                "pass it through env: instead"
            )
        proc = subprocess.run(
            ["bash", "-e", "-c", script],
            cwd=checkout,
            env={
                "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
                "HOME": os.environ.get("HOME", "/tmp"),
                "GITHUB_OUTPUT": str(github_output),
            },
            capture_output=True,
            text=True,
            timeout=60,
        )
        outputs: dict[str, str] = {}
        for line in github_output.read_text().splitlines():
            if "=" in line:
                key, value = line.split("=", 1)
                outputs[key] = value
        return proc.returncode, proc.stdout + proc.stderr, outputs


def run_asset_type(step: dict, name: str) -> str:
    """Run the upload step's `asset_type` shell function for one name."""
    script = step["run"]
    start = script.index("asset_type() {")
    # The function ends at the first line that is a lone closing brace
    # (the YAML block scalar already dropped the common indentation).
    end = script.index("\n}\n", start) + len("\n}\n")
    proc = subprocess.run(
        ["bash", "-c", script[start:end] + f'\necho "$(asset_type {name})"'],
        capture_output=True,
        text=True,
        timeout=60,
    )
    if proc.returncode != 0:
        raise SystemExit(f"asset_type {name} failed: {proc.stderr}")
    return proc.stdout.strip()


NOTES = "# What changed\n\n## One\n\n- a\n\n## Two\n\n- b\n"


def case_checkout(tmp: Path, patches: str | None) -> Path:
    """A checkout with `release/` made (the rename step ran) and the
    repo's `patches.md` as given (None = the file is absent)."""
    (tmp / "release").mkdir()
    (tmp / "release" / "folamc-linux-universal.zip").write_bytes(b"PK\x05\x06")
    if patches is not None:
        (tmp / "patches.md").write_text(patches)
    return tmp


def main(argv: list[str]) -> int:
    workflow = Path(argv[1]) if len(argv) > 1 else DEFAULT_WORKFLOW
    doc = yaml.safe_load(workflow.read_text(encoding="utf-8"))
    steps = draft_steps(doc)
    order = [step.get("name", "") for step in doc["jobs"]["release_draft"]["steps"]]

    failures = 0

    def check(name: str, problems: list[str]) -> None:
        nonlocal failures
        if problems:
            failures += 1
            print(f"FAIL  {name}")
            for problem in problems:
                print(f"      - {problem}")
        else:
            print(f"ok    {name}")

    # ── The shape of the job ──────────────────────────────────────────
    # The checkout must come first (the staging step reads the working
    # tree), the staging step must carry the id the last step reads, and
    # the upload must type `patches.md` as Markdown.
    def at(phrase: str) -> int:
        for i, step_name in enumerate(order):
            if step_name.startswith(phrase):
                return i
        return -1

    shape: list[str] = []
    i_checkout, i_stage, i_upload = at("Check out the patch notes"), at("Stage the patch notes"), at("Create the untagged draft")
    if i_checkout < 0:
        shape.append("no 'Check out the patch notes file' step in release_draft")
    if i_stage < 0:
        shape.append("no 'Stage the patch notes' step in release_draft")
    if i_upload < 0:
        shape.append("no 'Create the untagged draft release' step in release_draft")
    if not (0 <= i_checkout < i_stage < i_upload):
        shape.append("the checkout, the staging and the upload must run in that order")
    if i_stage >= 0 and steps["Stage the patch notes"].get("id") != "patch_notes":
        shape.append("the staging step must carry `id: patch_notes` — the last step reads steps.patch_notes.outputs.staged")
    if i_checkout >= 0 and "patches.md" not in (steps["Check out the patch notes"].get("with") or {}).get("sparse-checkout", ""):
        shape.append("the checkout must sparse-checkout patches.md")
    if i_upload >= 0 and 'Content-Type: $(asset_type "$name")' not in steps["Create the untagged draft"]["run"]:
        shape.append("the upload must send Content-Type through asset_type")
    last = doc["jobs"]["release_draft"]["steps"][-1]["run"]
    if "steps.patch_notes.outputs.staged" not in last:
        shape.append("the last step must report steps.patch_notes.outputs.staged")
    check("the job checks out, stages and types patches.md in order", shape)

    # ── The staging step, run for real ────────────────────────────────
    stage = steps.get("Stage the patch notes")
    upload = steps.get("Create the untagged draft")
    if stage and upload:
        # (name, the repo's patches.md or None, expect staged?)
        cases: list[tuple[str, str | None, bool]] = [
            ("a written patches.md is staged byte for byte", NOTES, True),
            ("no patches.md in the repo — no asset, no failure", None, False),
            ("an empty patches.md is not an asset", "", False),
            ("a whitespace-only patches.md is not an asset", "  \n\t\n", False),
        ]
        for name, patches, staged in cases:
            problems: list[str] = []
            with tempfile.TemporaryDirectory() as tmp:
                checkout = case_checkout(Path(tmp), patches)
                code, log, outputs = run_stage(stage, checkout)
                asset = checkout / "release" / "patches.md"
                if code != 0:
                    problems.append(f"exit {code}")
                if outputs.get("staged") != ("true" if staged else "false"):
                    problems.append(f"staged={outputs.get('staged')!r}, expected {'true' if staged else 'false'}")
                if staged:
                    if not asset.is_file():
                        problems.append("release/patches.md was not written")
                    elif asset.read_text() != patches:
                        problems.append("release/patches.md differs from the repo's patches.md")
                    if "::warning" in log:
                        problems.append("a staged file must not warn")
                else:
                    if asset.exists():
                        problems.append("an unstaged file must not produce release/patches.md")
                    if "::warning" not in log:
                        problems.append("a missing/empty file must say so with ::warning")
                # The payloads are never touched by the staging step.
                if not (checkout / "release" / "folamc-linux-universal.zip").is_file():
                    problems.append("the staging step removed a payload")
            check(f"staging: {name}", problems)

        # ── The asset types ──────────────────────────────────────────
        problems = []
        for name, expected in [
            ("patches.md", "text/markdown; charset=utf-8"),
            ("folamc-linux-universal.zip", "application/octet-stream"),
            ("folamc-mac.dmg", "application/octet-stream"),
            ("folamc-android-arm.apk", "application/octet-stream"),
            ("folamc-android-arm.aar", "application/octet-stream"),
        ]:
            got = run_asset_type(upload, name)
            if got != expected:
                problems.append(f"asset_type {name}: expected {expected!r}, got {got!r}")
        check("asset_type: Markdown for patches.md, binary for payloads", problems)

        # ── The rename step: the Android .aar library joins the asset family ─
        # A downloaded folamc-android-aar artifact (one arm64 .aar) must be
        # staged as folamc-android-arm.aar, byte for byte.
        rename = steps.get("Rename the payloads")
        if rename:
            with tempfile.TemporaryDirectory() as tmp:
                checkout = case_checkout(Path(tmp), None)
                (checkout / "dist" / "folamc-android-aar").mkdir(parents=True)
                (checkout / "dist" / "folamc-android-aar" / "FolaMC-0.1.1-arm64.aar").write_bytes(b"PK\x05\x06aar")
                code, log, _ = run_stage(rename, checkout)
                asset = checkout / "release" / "folamc-android-arm.aar"
                problems = []
                if code != 0:
                    problems.append(f"exit {code}: {log}")
                if not asset.is_file() or asset.read_bytes() != b"PK\x05\x06aar":
                    problems.append("release/folamc-android-arm.aar was not staged from the arm64 .aar")
                check("rename: an arm64 .aar is staged as folamc-android-arm.aar", problems)

    print(f"\n{'FAILED' if failures else 'all checks passed'}: {failures} failing group(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
