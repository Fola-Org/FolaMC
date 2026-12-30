#!/usr/bin/env python3
"""Derive the host contract from the pinned LWJGL component and write it
as JSON, so the GL bridge's tests compare against the real jars instead
of a hand-kept list.

The component the engine downloads declares `native` methods on three
classes and reads eleven function pointers from `GLFW$Functions`; the
host must implement exactly those. This script reads the class files
(no JDK needed — a small class-file parser) and prints:

    { "jars": { "<name>": "<sha256>" },
      "classes": { "org/lwjgl/glfw/GLFW": {
                      "natives": [["nativeInitializeGLFWNativeBridge", "()V"], ...],
                      "functions": ["Init", "CreateContext", ...] }, ... } }

Usage:
  lwjgl_contract.py --download DIR --out FILE
                                     fetch the pinned jar into DIR and
                                     write the contract file the GL bridge
                                     test reads (one entry per line:
                                     `native <class> <name> <signature>`
                                     and `function <name>`)
  lwjgl_contract.py JAR              (prints JSON for reading)

The download is the one jar that carries the three classes; its URL and
SHA-256 are the pins launcher-core's java/engine.rs uses (keep them in
step when the engine catalog is bumped).
"""
import hashlib
import json
import os
import struct
import sys
import urllib.request
import zipfile

MERGED_JAR_URL = (
    "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/"
    "8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/"
    "app_runtime/lwjgl/3.3.3/lwjgl-3.3.3-merged-modules.jar"
)
MERGED_JAR_SHA256 = "a207df7018110cb5f3982a0b88147e81ece53df555bad4478bf154a06f721fc4"

CLASSES = [
    "org/lwjgl/glfw/GLFW",
    "org/lwjgl/glfw/GLFW$Functions",
    "org/lwjgl/glfw/CallbackBridge",
    "org/lwjgl/opengl/PojavRendererInit",
]

ACC_STATIC = 0x0008
ACC_NATIVE = 0x0100


def parse_class(data):
    """The static fields and the native methods of one class file."""
    if data[:4] != b"\xca\xfe\xba\xbe":
        raise ValueError("not a class file")
    pos = 8
    cp_count = struct.unpack(">H", data[pos:pos + 2])[0]
    pos += 2
    cp = [None] * cp_count
    i = 1
    while i < cp_count:
        tag = data[pos]
        pos += 1
        if tag == 1:
            length = struct.unpack(">H", data[pos:pos + 2])[0]
            pos += 2
            cp[i] = data[pos:pos + length].decode("utf-8", "replace")
            pos += length
        elif tag in (3, 4):
            pos += 4
        elif tag in (5, 6):
            pos += 8
            i += 1
        elif tag in (7, 8, 16, 19, 20):
            cp[i] = struct.unpack(">H", data[pos:pos + 2])[0]
            pos += 2
        elif tag in (9, 10, 11, 12, 17, 18):
            pos += 4
        elif tag == 15:
            pos += 3
        else:
            raise ValueError(f"unknown constant pool tag {tag}")
        i += 1

    def utf(index):
        value = cp[index]
        return value if isinstance(value, str) else None

    def class_name(index):
        value = cp[index]
        return utf(value) if isinstance(value, int) else None

    pos += 6  # access, this_class, super_class
    pos += 2 + 2 * struct.unpack(">H", data[pos:pos + 2])[0]  # interfaces
    members = []
    for _kind in ("fields", "methods"):
        count = struct.unpack(">H", data[pos:pos + 2])[0]
        pos += 2
        for _ in range(count):
            access, name, descriptor, attributes = struct.unpack(">HHHH", data[pos:pos + 8])
            pos += 8
            for _ in range(attributes):
                pos += 6 + struct.unpack(">I", data[pos + 2:pos + 6])[0]
            members.append((access, utf(name), utf(descriptor)))
    return members


def contract(jars):
    out = {"jars": {}, "classes": {}}
    for jar in jars:
        with open(jar, "rb") as fh:
            out["jars"][os.path.basename(jar)] = hashlib.sha256(fh.read()).hexdigest()
        with zipfile.ZipFile(jar) as archive:
            for name in CLASSES:
                entry = f"{name}.class"
                if entry not in archive.namelist():
                    continue
                members = parse_class(archive.read(entry))
                natives = sorted(
                    (n, d) for a, n, d in members if a & ACC_NATIVE and n
                )
                functions = sorted(
                    n for a, n, d in members
                    if a & ACC_STATIC and n and d == "J" and name.endswith("$Functions")
                )
                out["classes"][name] = {
                    "natives": [list(n) for n in natives],
                    "functions": functions,
                }
    return out


def download(dest):
    path = os.path.join(dest, os.path.basename(MERGED_JAR_URL))
    if not os.path.exists(path):
        urllib.request.urlretrieve(MERGED_JAR_URL, path)
    with open(path, "rb") as fh:
        digest = hashlib.sha256(fh.read()).hexdigest()
    if digest != MERGED_JAR_SHA256:
        raise SystemExit(f"{path}: sha256 {digest} is not the pinned jar ({MERGED_JAR_SHA256})")
    return path


def main(argv):
    if "--download" in argv:
        dest = argv[argv.index("--download") + 1]
        os.makedirs(dest, exist_ok=True)
        return main([a for a in argv if a not in ("--download", dest)] + [download(dest)])
    out = None
    if "--out" in argv:
        out = argv[argv.index("--out") + 1]
        argv = [a for a in argv if a not in ("--out", out)]
    jars = [a for a in argv[1:] if not a.startswith("--")]
    if not jars:
        print(__doc__)
        return 2
    if out:
        data = contract(jars)
        lines = ["# Generated by scripts/android/lwjgl_contract.py — do not edit by hand."]
        for jar, digest in sorted(data["jars"].items()):
            lines.append(f"jar {jar} {digest}")
        for cls, body in sorted(data["classes"].items()):
            for name, signature in body["natives"]:
                lines.append(f"native {cls} {name} {signature}")
            for name in body["functions"]:
                lines.append(f"function {name}")
        with open(out, "w") as fh:
            fh.write("\n".join(lines) + "\n")
        print(f"wrote {out} ({len(lines) - 1} entries)")
    else:
        print(json.dumps(contract(jars), indent=1, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
