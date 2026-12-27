#!/usr/bin/env python3
"""U7. Makes the next version of Swoomo out of what is under "Next" in
CHANGELOG.md: gives it a number and today's date, and changes the number in
Cargo.toml.

scripts/version.py new     there is something new: 0.12.3 becomes 0.13.0
scripts/version.py fix     it only repairs something: 0.12.3 becomes 0.12.4
scripts/version.py 1.0.0   exactly this number, if it is higher
scripts/version.py now     says the number of today, and changes nothing
scripts/version.py notes   says what this version brought, for its page at GitHub
"""
import datetime
import pathlib
import re
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parent.parent
log, manifest = root / "CHANGELOG.md", root / "Cargo.toml"
PARTS = ["New", "Changed", "Fixed", "Removed"]


def next_number(now, how):
    a, b, c = map(int, now.split("."))
    if how == "new":
        return f"{a}.{b + 1}.0"
    if how == "fix":
        return f"{a}.{b}.{c + 1}"
    if not re.fullmatch(r"\d+\.\d+\.\d+", how):
        sys.exit(__doc__)
    if tuple(map(int, how.split("."))) <= (a, b, c):
        sys.exit(f"{how} is not higher than {now}")
    return how


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    text, cargo = log.read_text(), manifest.read_text()
    now = re.search(r'^version = "(.+)"', cargo, re.M)[1]
    if sys.argv[1] == "now":
        return print(now)
    if sys.argv[1] == "notes":
        return print(re.search(rf"^## {re.escape(now)}[^\n]*\n(.+?)(?=^## |\Z)", text, re.M | re.S)[1].strip())
    to = next_number(now, sys.argv[1])
    before, rest = text.split("## Next\n", 1)
    new, older = rest.split("\n## ", 1)
    if not re.search(r"^- ", new, re.M):
        sys.exit('There is nothing under "Next" in CHANGELOG.md yet.')
    wrong = [p for p in re.findall(r"^### (.+)", new, re.M) if p not in PARTS]
    if wrong:
        sys.exit(f"Under \"Next\", only these parts are usual: {', '.join(PARTS)}. Not: {', '.join(wrong)}")
    if sys.argv[1] == "fix" and "### New" in new:
        sys.exit('There is something new under "Next", so this is not only a repair: use "new".')
    day = datetime.date.today()
    log.write_text(f"{before}## Next\n\n## {to} ({day.day} {day:%B %Y})\n{new}\n## {older}")
    manifest.write_text(cargo.replace(f'version = "{now}"', f'version = "{to}"', 1))
    # The number also stands in Cargo.lock.
    subprocess.run(["cargo", "update", "--workspace", "--offline", "--quiet"], cwd=root, check=True)
    print(f"Swoomo {to}, after {now}. Write packaging/news.json, build and check it, then commit, and after that: git tag v{to}")


main()
