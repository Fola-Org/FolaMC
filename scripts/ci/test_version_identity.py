#!/usr/bin/env python3
"""Run the Build workflow's `version_identity` step against a matrix of
dispatch-form inputs, with the GitHub release-page reads stubbed.

The step is lifted OUT of `.github/workflows/build.yml` — never copied —
so this checks the exact shell the runner would run. The form's inputs
reach the step the way the workflow hands them over (environment
variables), the three release-page reads are answered from fixtures that
mirror the two channel repos, and the script's `GITHUB_OUTPUT` is read
back the way the build legs consume it.

    python3 scripts/ci/test_version_identity.py [path/to/build.yml]

Exit 0 = every case matched (the composed version string, the channel
flag, the target repo, or the expected refusal). Any mismatch prints the
case, the expected and the actual output and exits 1.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import yaml

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "build.yml"

# ── The release pages, as the two channel repos publish them today ──────
#
# FolaAssets: the stable line as full releases (r1..r4), and the retired
# Beta line (b1..b3) as the pre-releases it used to live as. FolaAssets-
# BETA: the Beta line's full releases from b4 on. The id bar the step
# enforces comes out of these: Release must beat 4, Beta must beat 6.
def _release(tag: str, name: str, prerelease: bool = False) -> dict:
    return {
        "tag_name": tag,
        "name": name,
        "draft": False,
        "prerelease": prerelease,
        "published_at": "2026-12-29T00:00:00Z",
        "assets": [],
    }


FOLAASSETS = [
    _release("r4", "0.1.1"),
    _release("b3", "0.1.1 (3) Beta", prerelease=True),
    _release("r3", "0.1.0"),
    _release("r2", "FolaMC 0.1.0"),
    _release("b2", "0.1.1 (Beta)", prerelease=True),
    _release("b1", "0.1.1 (Beta)", prerelease=True),
]
FOLAASSETS_BETA = [
    _release("b6", "0.1.2 Beta 3"),
    _release("b5", "0.1.2 Beta 2"),
    _release("b4", "0.1.2 Beta"),
]

# The curl stand-in: answers the two release pages and refuses anything
# else, so a step that starts reading somewhere new fails loudly here.
CURL_STUB = r"""#!/usr/bin/env bash
for arg in "$@"; do
  case "$arg" in
    *Fola-Org/FolaAssets-BETA/releases*) cat "$STUB_BETA_JSON"; exit 0 ;;
    *Fola-Org/FolaAssets/releases*)     cat "$STUB_RELEASE_JSON"; exit 0 ;;
  esac
done
echo "curl stub: unexpected request: $*" >&2
exit 1
"""


def identity_step(doc: dict) -> dict:
    """The one step of the version_identity job."""
    job = doc["jobs"]["version_identity"]
    steps = job["steps"]
    if len(steps) != 1:
        raise SystemExit(
            f"version_identity has {len(steps)} steps; this harness runs the single identity step"
        )
    step = steps[0]
    # Every build leg reads `steps.identity.outputs.*`; a step without
    # this id exports nothing and every binary bakes an empty identity.
    if step.get("id") != "identity":
        raise SystemExit(
            "the identity step must carry `id: identity` — the job outputs and every leg "
            f"read steps.identity.outputs (found id={step.get('id')!r})"
        )
    return step


def render(value: str, inputs: dict, secrets: dict) -> str:
    """Resolve the `${{ inputs.x }}` / `${{ secrets.x }}` references of a
    workflow value the way the runner does before the step starts."""

    def sub(match: re.Match) -> str:
        expr = match.group(1).strip()
        if expr.startswith("inputs."):
            return inputs[expr[len("inputs.") :]]
        if expr.startswith("secrets."):
            return secrets[expr[len("secrets.") :]]
        raise KeyError(f"the identity step references {expr!r}, which this harness does not model")

    return re.sub(r"\$\{\{\s*(.*?)\s*\}\}", sub, value)


def run_case(step: dict, inputs: dict) -> tuple[int, str, dict]:
    """Run the identity step once. Returns (exit code, log, outputs)."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        release_json = tmp / "release.json"
        beta_json = tmp / "beta.json"
        release_json.write_text(json.dumps(FOLAASSETS))
        beta_json.write_text(json.dumps(FOLAASSETS_BETA))
        stub_bin = tmp / "bin"
        stub_bin.mkdir()
        curl = stub_bin / "curl"
        curl.write_text(CURL_STUB)
        curl.chmod(0o755)

        github_output = tmp / "github_output"
        github_output.touch()

        env = {
            "PATH": f"{stub_bin}:{os.environ.get('PATH', '')}",
            "HOME": os.environ.get("HOME", "/tmp"),
            "STUB_RELEASE_JSON": str(release_json),
            "STUB_BETA_JSON": str(beta_json),
            "GITHUB_OUTPUT": str(github_output),
            # Every other input the form knows, at its default — the step
            # must not read one it does not declare.
            **{k: "" for k in ("windows_universal", "release_draft")},
        }
        for key, value in (step.get("env") or {}).items():
            env[key] = render(str(value), inputs, {"GITHUB_TOKEN": "stub-token"})

        script = step["run"]
        if "${{" in script:
            raise SystemExit(
                "the identity step splices a ${{ … }} expression into its shell text — "
                "pass it through env: instead (a quote in an input would break the script)"
            )
        (tmp / "step.sh").write_text(script)
        proc = subprocess.run(
            ["bash", str(tmp / "step.sh")],
            env=env,
            capture_output=True,
            text=True,
            timeout=60,
        )
        outputs: dict[str, str] = {}
        for line in github_output.read_text().splitlines():
            if "=" in line:
                key, value = line.split("=", 1)
                outputs[key] = value
        log = proc.stdout + proc.stderr
        return proc.returncode, log, outputs


# ── The cases ────────────────────────────────────────────────────────────
#
# (name, inputs, expect) — expect is either ("ok", version, is_beta,
# target_repo) or ("error", a fragment the ::error line must contain).
CASES: list[tuple[str, dict, tuple]] = [
    # The dispatch form's table — every row of the header comment.
    (
        "Beta 3: 0.1.2 / 6 → Beta / 3",
        {"version_string": "0.1.2", "version_id": "7", "channel": "Beta", "channel_label": "3"},
        ("ok", "0.1.2 Beta 3", "true", "Fola-Org/FolaAssets-BETA"),
    ),
    (
        "Beta, no label",
        {"version_string": "0.1.2", "version_id": "7", "channel": "Beta", "channel_label": ""},
        ("ok", "0.1.2 Beta", "true", "Fola-Org/FolaAssets-BETA"),
    ),
    (
        "Beta + a word label",
        {"version_string": "0.1.2", "version_id": "7", "channel": "Beta", "channel_label": "Preview"},
        ("ok", "0.1.2 Beta Preview", "true", "Fola-Org/FolaAssets-BETA"),
    ),
    (
        "Release 1",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "1"},
        ("ok", "0.1.2 Release 1", "false", "Fola-Org/FolaAssets"),
    ),
    (
        "Release Preview",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "Preview"},
        ("ok", "0.1.2 Release Preview", "false", "Fola-Org/FolaAssets"),
    ),
    (
        "Release, no label — the plain stable form",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": ""},
        ("ok", "0.1.2", "false", "Fola-Org/FolaAssets"),
    ),
    # Label hygiene: trimmed, inner spaces folded, other legal characters.
    (
        "label is trimmed and its spaces folded",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "  Preview   1  "},
        ("ok", "0.1.2 Release Preview 1", "false", "Fola-Org/FolaAssets"),
    ),
    (
        "label may carry digits, dots, plus, dash, underscore",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "RC1.2+b4_x"},
        ("ok", "0.1.2 Release RC1.2+b4_x", "false", "Fola-Org/FolaAssets"),
    ),
    # Backwards compatibility: the channel word used to ride Version String.
    (
        "legacy '0.1.1 beta' in Version String is peeled, the dropdown re-adds it",
        {"version_string": "0.1.1 beta", "version_id": "7", "channel": "Beta", "channel_label": ""},
        ("ok", "0.1.1 Beta", "true", "Fola-Org/FolaAssets-BETA"),
    ),
    (
        "legacy '0.1.1 Beta' in Version String + a label",
        {"version_string": "0.1.1 Beta", "version_id": "7", "channel": "Beta", "channel_label": "3"},
        ("ok", "0.1.1 Beta 3", "true", "Fola-Org/FolaAssets-BETA"),
    ),
    # ── Refusals — each must fail BEFORE any build minute, with a clear
    #    ::error, and must NOT export a version.
    (
        "label repeats the channel word 'beta' on Release",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "beta"},
        ("error", "must not repeat a channel word"),
    ),
    (
        "label repeats the channel word 'Beta' on Beta",
        {"version_string": "0.1.2", "version_id": "7", "channel": "Beta", "channel_label": "Beta 2"},
        ("error", "must not repeat a channel word"),
    ),
    (
        "label is the word 'Release' on Release",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "Release"},
        ("error", "must not repeat a channel word"),
    ),
    (
        "label carries a slash",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "Preview/1"},
        ("error", "may only use letters, digits, spaces"),
    ),
    (
        "label carries a quote — data, never shell",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "it's"},
        ("error", "may only use letters, digits, spaces"),
    ),
    (
        "label carries a command substitution — data, never shell",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "$(whoami)"},
        ("error", "may only use letters, digits, spaces"),
    ),
    (
        "label is longer than 32 characters",
        {"version_string": "0.1.2", "version_id": "5", "channel": "Release", "channel_label": "x" * 33},
        ("error", "too long"),
    ),
    (
        "Version String carries the whole composed form",
        {"version_string": "0.1.2 Beta 3", "version_id": "7", "channel": "Beta", "channel_label": "3"},
        ("error", "just the dotted version"),
    ),
    (
        "Version String is not a version",
        {"version_string": "beta", "version_id": "7", "channel": "Beta", "channel_label": ""},
        ("error", "must look like 0.1.2"),
    ),
    (
        "VersionID is zero",
        {"version_string": "0.1.2", "version_id": "0", "channel": "Beta", "channel_label": "3"},
        ("error", "positive integer"),
    ),
    (
        "VersionID is not a number",
        {"version_string": "0.1.2", "version_id": "six", "channel": "Beta", "channel_label": "3"},
        ("error", "positive integer"),
    ),
    (
        "VersionID repeats the Beta bar (b6)",
        {"version_string": "0.1.2", "version_id": "6", "channel": "Beta", "channel_label": "4"},
        ("error", "not newer than the Beta channel's last published id (6"),
    ),
    (
        "VersionID repeats the Release bar (r4)",
        {"version_string": "0.1.2", "version_id": "4", "channel": "Release", "channel_label": "1"},
        ("error", "not newer than the Release channel's last published id (4"),
    ),
]


def main(argv: list[str]) -> int:
    workflow = Path(argv[1]) if len(argv) > 1 else DEFAULT_WORKFLOW
    doc = yaml.safe_load(workflow.read_text(encoding="utf-8"))
    step = identity_step(doc)

    # The form must offer the label box directly under the Channel
    # dropdown — the runner renders workflow_dispatch inputs in file
    # order, so the order here IS the order on the screen.
    inputs_order = list(doc[True]["workflow_dispatch"]["inputs"].keys())
    channel_at = inputs_order.index("channel")
    if inputs_order[channel_at + 1] != "channel_label":
        raise SystemExit(
            "the Channel label input must sit directly under the Channel dropdown "
            f"(found {inputs_order[channel_at + 1]!r} after 'channel')"
        )

    failures = 0
    for name, inputs, expect in CASES:
        code, log, outputs = run_case(step, inputs)
        problems: list[str] = []
        if expect[0] == "ok":
            _, version, is_beta, target_repo = expect
            if code != 0:
                problems.append(f"expected success, got exit {code}")
            if outputs.get("folamc_version") != version:
                problems.append(f"folamc_version: expected {version!r}, got {outputs.get('folamc_version')!r}")
            if outputs.get("is_beta") != is_beta:
                problems.append(f"is_beta: expected {is_beta!r}, got {outputs.get('is_beta')!r}")
            if outputs.get("target_repo") != target_repo:
                problems.append(
                    f"target_repo: expected {target_repo!r}, got {outputs.get('target_repo')!r}"
                )
            if outputs.get("folamc_verid") != inputs["version_id"]:
                problems.append(
                    f"folamc_verid: expected {inputs['version_id']!r}, got {outputs.get('folamc_verid')!r}"
                )
            # The human-readable line: the version, then the track in
            # parentheses — the shape the launcher itself shows.
            shown = f"The launcher shows: v{version} ({inputs['version_id']})"
            if shown not in log:
                problems.append(f"log lacks {shown!r}")
        else:
            fragment = expect[1]
            if code == 0:
                problems.append("expected a refusal, got exit 0")
            if f"::error::" not in log or fragment not in log:
                problems.append(f"no ::error mentioning {fragment!r}")
            if "folamc_version" in outputs:
                problems.append(f"a refused run must not export a version (got {outputs['folamc_version']!r})")
        if problems:
            failures += 1
            print(f"FAIL  {name}")
            for problem in problems:
                print(f"      - {problem}")
            print("      --- step log ---")
            for line in log.splitlines():
                print(f"      | {line}")
        else:
            print(f"ok    {name}")
    print(f"\n{len(CASES) - failures}/{len(CASES)} cases passed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
