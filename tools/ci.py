"""Select CI work from the complete diff and validate the required check."""
import json
import os
import re
import subprocess
import sys

# docs/ also contains images compiled by include_bytes! and release metadata.
PROSE = re.compile(
    r"(?:README|CONTRIBUTING|SECURITY|AGENTS)\.md|docs/[\w-]+\.md|"
    r"\.github/(?:pull_request_template\.md|ISSUE_TEMPLATE/[\w-]+\.yml)", re.ASCII
)
BUILD_JOBS = ("linux", "platforms")


def classify(paths):
    if paths and all(PROSE.fullmatch(p) for p in paths):
        return "docs"
    return "full"


def plan(base):
    # PRs check out the synthetic merge commit, whose first parent is the base.
    # On pushes the previous tip may predate a shallow checkout.
    if not re.fullmatch("[0-9a-f]{40}", base) or set(base) == {"0"}:
        return "full"
    if subprocess.run(["git", "cat-file", "-e", base + "^{commit}"]).returncode:
        return "full"
    subprocess.run(["git", "diff", "--check", base, "HEAD"], check=True)
    changed = subprocess.check_output(
        ["git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD"]
    )
    paths = [os.fsdecode(name) for name in changed.split(b"\0") if name]
    print(f"Checked {len(paths)} changed paths, including both sides of renames")
    return classify(paths)


def passed(needs):
    mode = needs.get("plan", {}).get("outputs", {}).get("mode")
    if mode not in ("docs", "full"):
        return False
    expected = {"plan": "success", "osv": "success"}
    for job in BUILD_JOBS:
        expected[job] = "success" if mode == "full" else "skipped"
    return expected == {name: job.get("result") for name, job in needs.items()}


if __name__ == "__main__":
    if sys.argv[1] == "plan":
        mode = plan(os.environ["BASE_SHA"])
        print(f"Running {mode} checks")
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"mode={mode}", file=output)
    elif sys.argv[1] == "result":
        deps = json.loads(os.environ["NEEDS"])
        for name, job in deps.items():
            print(name, job.get("result"))
        if not passed(deps):
            sys.exit("A required check failed, was cancelled or did not run as planned.")
    else:
        sys.exit("Expected plan or result")
