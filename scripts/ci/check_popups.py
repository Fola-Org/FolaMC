#!/usr/bin/env python3
"""The popup rule, enforced: no popup in the launcher's screens may slide,
fade in dead, or open through the kit's own overlay motion.

Every popup travels — it grows out of the control that shows it and shrinks
back into that control when it is closed — through the one primitive,
`container_transform` (src/lib/screens/src/javaclient/preparing.rs), and
every menu travels through `SuckMenu` (suck_menu.rs). The rule itself is
Docs/POPUPS.md. This script reads the screens crate and fails on the calls
that would break it:

  DialogAnimation::SlideUp / SlideDown   the kit's slide
  .modal(…)                              the kit's modal overlay
  MenuPopup::new(                        the kit's menu (reveals from the top)
  SplitButton::new( … .menu(             the kit's split-button menu

A line may be waived when it has a reason: put `// popups: allow — <why>`
on that line or the line above. A waiver without a reason is a violation
too, so the list cannot grow silently.

Usage: check_popups.py [--root <repo root>] [--self-test]
Exit: 0 when the tree follows the rule, 1 otherwise.
"""

from __future__ import annotations

import re
import sys
import tempfile
from pathlib import Path

SCREENS = Path("src/lib/screens/src/javaclient")
# The headless view tests drive popups by their debug selectors; they do
# not choose motion.
SKIP_FILES = {"rust_view_tests.rs"}

WAIVER = re.compile(r"//\s*popups:\s*allow\b")
RULES: list[tuple[str, re.Pattern[str], str]] = [
    (
        "slide",
        re.compile(r"DialogAnimation::Slide(?:Up|Down)"),
        "a popup slides; give it a travel through container_transform",
    ),
    (
        "modal",
        re.compile(r"\.modal\("),
        "the kit's modal overlay slides up; use dialog_layer_over with enter = false and a Travel",
    ),
    (
        "menu",
        re.compile(r"\bMenuPopup::new\("),
        "the kit's menu reveals from the top; use a SuckMenu",
    ),
]
# A split button that owns a menu: `SplitButton::new(` with `.menu(` a few
# lines later, in the same statement.
SPLIT = re.compile(r"\bSplitButton::new\(")
SPLIT_MENU = re.compile(r"\.menu\(")
SPLIT_LOOKAHEAD = 20


def waived(lines: list[str], index: int) -> bool:
    """Whether the line carries a waiver with a reason (itself or the line above)."""
    for i in (index, index - 1):
        if 0 <= i < len(lines):
            match = WAIVER.search(lines[i])
            if match:
                reason = lines[i][match.end():].strip()
                return reason.startswith("—") and len(reason) > 1
    return False


def check_file(path: Path, rel: str) -> list[str]:
    lines = path.read_text(encoding="utf-8").splitlines()
    found: list[str] = []

    def breaks(line: str, index: int) -> tuple[bool, str, str]:
        """Whether the line breaks the rule, and the rule's kind and advice."""
        for kind, rule, advice in RULES:
            if rule.search(line):
                return True, kind, advice
        if SPLIT.search(line):
            window = "\n".join(lines[index : index + SPLIT_LOOKAHEAD])
            if SPLIT_MENU.search(window):
                return True, "split-menu", "the split button owns the kit's menu; use a SuckMenu"
        return False, "", ""

    for index, line in enumerate(lines):
        if line.lstrip().startswith("//"):
            # A waiver on its own line covers the line under it; one that
            # covers nothing is stale and must go.
            match = WAIVER.search(line)
            if match:
                under = lines[index + 1] if index + 1 < len(lines) else ""
                reason = line[match.end():].strip()
                stale = not (reason.startswith("—") and len(reason) > 1) or not breaks(under, index + 1)[0]
                if stale:
                    found.append(f"{rel}:{index + 1}: waiver that covers no break — remove it or give it a reason")
            continue
        hit, kind, advice = breaks(line, index)
        if not hit:
            continue
        if waived(lines, index):
            continue
        found.append(f"{rel}:{index + 1}: {kind}: {advice} (Docs/POPUPS.md)")
    return found


def check_tree(root: Path) -> list[str]:
    base = root / SCREENS
    if not base.is_dir():
        return [f"{SCREENS}: not a directory — run from the repository root or pass --root"]
    found: list[str] = []
    for path in sorted(base.rglob("*.rs")):
        if path.name in SKIP_FILES:
            continue
        found.extend(check_file(path, str(path.relative_to(root))))
    return found


def self_test() -> int:
    """The script passes a tree that follows the rule and fails each planted break."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        base = root / SCREENS
        base.mkdir(parents=True)
        good = base / "good.rs"
        good.write_text(
            "let t = Travel::new(a, b, 1.0, 2.0, c).at(u);\n"
            "// popups: allow — the specimen in a settings preview\n"
            "let d = MaterialDialog::new(\"x\").animation(DialogAnimation::SlideUp);\n"
            "let popup = self.suck_menu.render(id, cx);\n",
            encoding="utf-8",
        )
        assert check_tree(root) == [], check_tree(root)
        breaks = {
            "a.rs": "let d = MaterialDialog::new(\"x\").animation(DialogAnimation::SlideUp);\n",
            "b.rs": "let d = MaterialDialog::new(\"x\").modal(true);\n",
            "c.rs": "let p = MenuPopup::new(\"id\", trigger, menu);\n",
            "d.rs": "let b = SplitButton::new(\"id\", \"Play\", \"t\")\n    .icon(i)\n    .menu(menu);\n",
            "e.rs": "// popups: allow\nlet d = MaterialDialog::new(\"x\").modal(true);\n",
            "g.rs": "let d = MaterialDialog::new(\"x\").modal(self.open);\n",
            "f.rs": "// popups: allow — nothing here\nlet x = 1;\n",
        }
        for name, text in breaks.items():
            path = base / name
            path.write_text(text, encoding="utf-8")
            found = check_tree(root)
            path.unlink()
            assert found and name in found[0], (name, found)
        (base / "rust_view_tests.rs").write_text("MenuPopup::new(\"a\", b, c);\n", encoding="utf-8")
        assert check_tree(root) == [], "the view tests are not motion"
    print("check_popups: self-test passed")
    return 0


def main(argv: list[str]) -> int:
    root = Path.cwd()
    args = list(argv[1:])
    while args:
        arg = args.pop(0)
        if arg == "--self-test":
            return self_test()
        if arg == "--root" and args:
            root = Path(args.pop(0)).resolve()
            continue
        print(__doc__)
        return 2
    found = check_tree(root)
    if found:
        print("check_popups: the popup rule is broken (Docs/POPUPS.md):")
        for line in found:
            print(f"  {line}")
        print(
            "\nA popup travels out of the control that shows it and back into it when it is "
            "closed, through container_transform; a menu through SuckMenu. To keep a line as "
            "it is, end it with `// popups: allow — <the reason>`."
        )
        return 1
    print("check_popups: every popup and menu travels")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
