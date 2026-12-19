#!/usr/bin/env python3
"""Pins the Tracersaurus images in a chart's values.yaml to a release.

  pin-images.py VALUES_FILE REGISTRY_PREFIX VERSION BACKEND_DIGEST FRONTEND_DIGEST

Sets repository (REGISTRY_PREFIX/name), tag (VERSION) and digest (sha256:...) of
the backend and the UI image, so the packaged chart installs exactly the images
the release built. The gateway image keeps the tag and digest it already has.
Only the `images:` block is rewritten; comments elsewhere stay.
"""
import re
import sys


def main() -> int:
    if len(sys.argv) != 6:
        print(__doc__, file=sys.stderr)
        return 2
    path, prefix, version, backend, frontend = sys.argv[1:]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?", version):
        print(f"error: '{version}' is not X.Y.Z or X.Y.Z-prerelease", file=sys.stderr)
        return 1
    for digest in (backend, frontend):
        if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
            print(f"error: '{digest}' is not a sha256 digest", file=sys.stderr)
            return 1
    if not re.fullmatch(r"[a-z0-9.-]+(:[0-9]+)?(/[a-z0-9._-]+)+", prefix):
        print(f"error: '{prefix}' is not a registry path", file=sys.stderr)
        return 1

    pins = {
        "backend": (f"{prefix}/tracersaurus-backend", backend),
        "frontend": (f"{prefix}/tracersaurus-ui", frontend),
    }
    lines = open(path, encoding="utf-8").read().split("\n")
    out, component, done = [], None, set()
    in_images = False
    for line in lines:
        if re.match(r"^\S", line):
            in_images = line.startswith("images:")
            component = None
        elif in_images:
            m = re.match(r"^  (\w+):\s*$", line)
            if m:
                component = m.group(1)
            elif component in pins:
                repo, digest = pins[component]
                if re.match(r"^    repository:", line):
                    line = f"    repository: {repo}"
                    done.add((component, "repository"))
                elif re.match(r"^    tag:", line):
                    line = f'    tag: "{version}"'
                    done.add((component, "tag"))
                elif re.match(r"^    digest:", line):
                    line = f'    digest: "{digest}"'
                    done.add((component, "digest"))
        out.append(line)
    want = {(c, k) for c in pins for k in ("repository", "tag", "digest")}
    if done != want:
        print(f"error: values.yaml lacks {sorted(want - done)}", file=sys.stderr)
        return 1
    open(path, "w", encoding="utf-8").write("\n".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
