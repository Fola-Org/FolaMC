#!/usr/bin/env python3
"""Check that an Android Archive (.aar) packed by build.sh carries everything
a host app needs from the FolaMC mobile library.

    python3 -I scripts/android/verify_aar.py <file.aar> <abi-dir> [<abi-dir>...]

<abi-dir> is a jni/ directory name build.sh packed for (arm64-v8a,
armeabi-v7a, x86, x86_64).

Every missing or malformed item is one line of the report:

  * AndroidManifest.xml — text XML, package org.fola.folamc, a <uses-sdk>
    floor (the host app's manifest merger merges it in)
  * classes.jar — holds .class files, no R.class / R$*.class (the host app
    generates its own org.fola.folamc.R from R.txt with the IDs of its
    merged resource table) and no .dex (the host app dexes the classes)
  * R.txt — aapt2's text symbol table that R is generated from
  * res/ — the resources in SOURCE form: the host's aapt2 compiles them, so
    a compiled (binary) XML or a missing res/values/ would break the host
    build (strings, colors, styles and ids only exist there)
  * jni/<abi>/libfolamc_mobile.so for every <abi-dir>, STORED (uncompressed)
  * proguard.txt, public.txt and
    META-INF/com/android/build/gradle/aar-metadata.properties

Prints "aar OK: ..." and exits 0 when everything is there; prints one line
per problem and exits 1 otherwise. Needs only the Python standard library.
"""

import io
import os
import re
import sys
import zipfile
import xml.etree.ElementTree as ET

PACKAGE = "org.fola.folamc"
ANDROID = "{http://schemas.android.com/apk/res/android}"
LIBRARY = "libfolamc_mobile.so"
REQUIRED_FILES = (
    "AndroidManifest.xml",
    "classes.jar",
    "R.txt",
    "proguard.txt",
    "public.txt",
    "META-INF/com/android/build/gradle/aar-metadata.properties",
)
# aapt2's compiled XML starts with its binary chunk header (type RES_XML_TYPE).
BINARY_XML_MAGIC = b"\x03\x00\x08\x00"
R_CLASS = re.compile(r"(^|/)R(\$.*)?\.class$")


def verify(path, abi_dirs):
    """Return (problems, entry count) for the archive at `path`."""
    problems = []
    try:
        with zipfile.ZipFile(path) as aar:
            names = aar.namelist()
            problems += check_contents(aar, names, abi_dirs)
    except zipfile.BadZipFile as exc:
        problems.append("not a zip archive: %s" % exc)
        return problems, 0
    return problems, len(names)


def check_contents(aar, names, abi_dirs):
    problems = []
    files = set(names)
    duplicates = sorted({n for n in names if names.count(n) > 1})
    for name in duplicates:
        problems.append("%s is in the archive more than once" % name)

    for name in REQUIRED_FILES:
        if name not in files:
            problems.append("missing %s" % name)

    if len(set(abi_dirs)) != len(abi_dirs):
        problems.append("the same ABI directory is listed twice: %s" % " ".join(abi_dirs))
    for abi in abi_dirs:
        if not abi or "/" in abi or abi in (".", ".."):
            problems.append("not an ABI directory name: %r" % abi)

    # ── The manifest ────────────────────────────────────────────────
    if "AndroidManifest.xml" in files:
        raw = aar.read("AndroidManifest.xml")
        try:
            root = ET.fromstring(raw.decode("utf-8"))
        except (UnicodeDecodeError, ET.ParseError) as exc:
            root = None
            problems.append("AndroidManifest.xml is not text XML a host can merge: %s" % exc)
        if root is not None:
            if root.tag != "manifest":
                problems.append("AndroidManifest.xml: the root element is <%s>, expected <manifest>" % root.tag)
            package = root.get("package")
            if package != PACKAGE:
                problems.append("AndroidManifest.xml: package is %r, expected %r" % (package, PACKAGE))
            if root.find("uses-sdk") is None:
                problems.append("AndroidManifest.xml: no <uses-sdk> element (the library's minSdk floor)")

    # ── classes.jar ─────────────────────────────────────────────────
    if "classes.jar" in files:
        try:
            with zipfile.ZipFile(io.BytesIO(aar.read("classes.jar"))) as jar:
                jnames = jar.namelist()
        except zipfile.BadZipFile as exc:
            jnames = None
            problems.append("classes.jar is not a jar: %s" % exc)
        if jnames is not None:
            classes = [n for n in jnames if n.endswith(".class")]
            if not classes:
                problems.append("classes.jar holds no .class files")
            dex = [n for n in jnames if n.endswith(".dex")]
            if dex:
                problems.append("classes.jar holds dex files (%s) — the host app dexes the classes" % ", ".join(dex))
            r_classes = [n for n in classes if R_CLASS.search(n)]
            if r_classes:
                problems.append(
                    "classes.jar holds the library's R class (%s) — it would shadow the host app's "
                    "org.fola.folamc.R; compile against --non-final-ids and drop R.class / R$*.class"
                    % ", ".join(r_classes)
                )

    # ── R.txt ───────────────────────────────────────────────────────
    if "R.txt" in files and not aar.read("R.txt").strip():
        problems.append("R.txt is empty")

    # ── res/: source-form resources ─────────────────────────────────
    res_files = [n for n in names if n.startswith("res/") and not n.endswith("/")]
    if not res_files:
        problems.append("res/ holds no resources")
    if not [n for n in res_files if n.startswith("res/values/") and n.endswith(".xml")]:
        problems.append(
            "res/values/ holds no XML — an AAR carries its resources in source form, so the "
            "strings, colors, styles and ids must be there as text for the host's aapt2"
        )
    for name in res_files:
        if name.endswith(".xml") and aar.read(name)[:4] == BINARY_XML_MAGIC:
            problems.append("%s is compiled (binary) XML — an AAR's res/ must be source XML" % name)

    # ── The native library, per ABI, STORED ─────────────────────────
    for abi in abi_dirs:
        if not abi or "/" in abi:
            continue
        entry = "jni/%s/%s" % (abi, LIBRARY)
        if entry not in files:
            problems.append("missing %s" % entry)
            continue
        info = aar.getinfo(entry)
        if info.file_size == 0:
            problems.append("%s is empty" % entry)
        if info.compress_type != zipfile.ZIP_STORED:
            problems.append("%s is compressed — the native library is packed STORED" % entry)

    return problems


def main(argv):
    if len(argv) < 3:
        sys.stderr.write("usage: verify_aar.py <file.aar> <abi-dir> [<abi-dir>...]\n")
        sys.stderr.write("       abi-dir: arm64-v8a | armeabi-v7a | x86 | x86_64 (the jni/ directory names)\n")
        return 2
    path, abi_dirs = argv[1], argv[2:]
    if not os.path.isfile(path):
        print("aar FAIL: %s: no such file" % path)
        return 1
    problems, entries = verify(path, abi_dirs)
    if problems:
        print("aar FAIL: %s" % path)
        for problem in problems:
            print("  - %s" % problem)
        return 1
    print("aar OK: %s (%d entries, ABIs: %s)" % (path, entries, ", ".join(abi_dirs)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
