#!/usr/bin/env python3
"""Writes the licences of the Rust libraries built into Periscope.

    python3 packaging/notices.py OUTPUT
"""

import json
import os
import subprocess
import sys


def main():
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        capture_output=True, check=True, encoding="utf-8").stdout)
    libraries, texts = [], {}
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if package["source"] is None:  # part of Periscope
            continue
        label = f"{package['name']} {package['version']}"
        libraries.append(f"{label}: {package.get('license') or 'see its licence below'}"
                         f"  {package.get('repository') or ''}".rstrip())
        folder = os.path.dirname(package["manifest_path"])
        for name in sorted(os.listdir(folder)):
            path = os.path.join(folder, name)
            if name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")) and os.path.isfile(path):
                with open(path, encoding="utf-8", errors="replace") as file:
                    # Many libraries ship identical texts; print each once.
                    texts.setdefault(file.read().strip(), []).append(label)
    parts = ["Periscope includes the following libraries, each under its own licence.\n\n",
             "\n".join(libraries), "\n"]
    for text, used_by in texts.items():
        parts.append(f"\n{'=' * 70}\nFor: {', '.join(used_by)}\n\n{text}\n")
    with open(sys.argv[1], "w", encoding="utf-8") as out:
        out.write("".join(parts))


if __name__ == "__main__":
    main()
