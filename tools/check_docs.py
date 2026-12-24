"""Check repository-local Markdown references and GitHub's issue forms."""
import argparse
import re
import subprocess
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
REPORT = "https://github.com/jkswoods/haven-client-rs/security/advisories/new"
LINK = re.compile(r"""\]\(\s*<?([^\s)>]+)>?(?:\s+"[^"]*")?\)|(?:src|href)=["']([^"']+)["']""")


def headings(text):
    seen = set()
    for title in re.findall(r"^#{1,6}\s+(.+)$", text, re.M):
        title = re.sub(r"\[([^]]+)\]\([^)]+\)", r"\1", title)
        base = re.sub(r"[^\w -]", "", title.strip().lower()).replace(" ", "-")
        name = base
        count = 0
        while name in seen:
            count += 1
            name = f"{base}-{count}"
        seen.add(name)
    return seen


def links(root, sources):
    anchors = {name: headings(content) for name, content in sources.items()}
    count = 0
    for source, content in sources.items():
        for markdown, html in LINK.findall(content):
            url = markdown or html
            ref = urlsplit(url)
            if ref.scheme in ("https", "http", "mailto"):
                continue
            path = unquote(ref.path)
            target = (source.parent / path).resolve() if path else source
            if (ref.scheme or ref.netloc or not target.is_relative_to(root) or not target.exists()
                    or (ref.fragment and target.suffix == ".md"
                        and unquote(ref.fragment) not in anchors.get(target, set()))):
                raise ValueError(f"Broken local link in {source.relative_to(root)} → {url}")
            count += 1
    return count


def issue_forms(folder):
    import yaml  # The Ubuntu runner supplies python3-yaml. Ordinary local checks need no pip.
    config = yaml.safe_load((folder / "config.yml").read_text(encoding="utf-8"))
    if not config["blank_issues_enabled"] or not any(
        link["url"] == REPORT for link in config["contact_links"]
    ):
        raise ValueError("Keep blank issues and the private reporting link available")
    forms = [path for path in folder.glob("*.yml") if path.name != "config.yml"]
    if not forms:
        raise ValueError("No issue forms found")
    for path in forms:
        form = yaml.safe_load(path.read_text(encoding="utf-8"))
        if not (form["name"] and form["description"] and form["labels"]):
            raise ValueError(f"Incomplete form in {path}")
        ids, labels = set(), set()
        for field in form["body"]:
            attrs = field["attributes"]
            if field["type"] == "markdown":
                if not attrs["value"]:
                    raise ValueError(f"Empty guidance in {path}")
                continue
            if (not re.fullmatch(r"[a-zA-Z0-9_-]+", field["id"]) or field["id"] in ids
                    or not attrs["label"] or attrs["label"] in labels
                    or field["type"] not in ("input", "textarea", "dropdown", "checkboxes")
                    or (field["type"] in ("dropdown", "checkboxes") and not attrs["options"])
                    or not isinstance(field.get("validations", {}).get("required", False), bool)):
                raise ValueError(f"Invalid or duplicate field in {path}")
            ids.add(field["id"])
            labels.add(attrs["label"])
        if not ids:
            raise ValueError(f"No input fields in {path}")
    print(f"Checked {len(forms)} issue forms and private contact link")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--forms", action="store_true")
    args = parser.parse_args()
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.md"],
        cwd=ROOT
    ).decode("utf-8").split("\0")
    docs = {}
    for item in files:
        path = ROOT / item
        if item and path.is_file() and not path.is_symlink():
            content = path.read_text(encoding="utf-8")
            docs[path] = re.sub(r"^\s*(?:```|~~~).*?^\s*(?:```|~~~)\s*$", "", content, flags=re.M | re.S)
    print(f"Checked {links(ROOT, docs)} local links in {len(docs)} Markdown files")
    if args.forms:
        issue_forms(ROOT / ".github/ISSUE_TEMPLATE")
