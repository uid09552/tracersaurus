#!/usr/bin/env python3
"""PreToolUse hook for the Bash tool.

The permission rules in .claude/settings.json ask before the edit and write tools touch
protected paths, but they do not cover shell commands. This hook closes that gap: when a
shell command looks like it writes to a protected path, it asks the user for approval.

It is a heuristic, not a sandbox. It cannot see writes made indirectly (a script file that
itself writes to a protected path, a build step, an alias). Real enforcement is CODEOWNERS
and the CI approval check (guardrail G1, task T0.8).

Protected paths mirror the "ask" rules in .claude/settings.json.
"""

import json
import re
import sys

PROTECTED = [
    r"api",
    r"docs/requirements",
    r"tests/golden",
    r"docs/guardrails",
    r"backend/migrations",
    r"docs/decisions",
]

# Commands that write, move or delete files, or run code that can.
WRITE_WORDS = (
    r"sed\s+(-\w*i|--in-place)",
    r"perl\s+(-\w*i)",
    r"tee",
    r"mv",
    r"cp",
    r"rm",
    r"rmdir",
    r"touch",
    r"truncate",
    r"install",
    r"ln",
    r"patch",
    r"dd",
    r"ed",
    r"rsync",
    r"curl\s+.*(-o|--output)",
    r"wget",
    r"git\s+(checkout|restore|apply|am|stash|reset|clean|rm|mv|cherry-pick|merge|rebase|revert|pull)",
    r"python3?",
    r"node",
    r"ruby",
    r"perl",
    r"php",
    r"bash\s+-c",
    r"sh\s+-c",
    r"yq\s+(-\w*i|--inplace)",
    r"jq\s+.*>",
)


def path_pattern() -> re.Pattern:
    alt = "|".join(PROTECTED)
    # A protected path as its own path segment, optionally after ./ or an absolute prefix.
    return re.compile(rf"(?:^|[\s'\"=:(<>,])(?:\./|/[^\s'\"]*/)?(?:{alt})(?:/|(?=[\s'\"),;&|<>]|$))")


def writes_to_protected(command: str) -> str | None:
    paths = path_pattern()
    if not paths.search(command):
        return None
    # Redirection that targets a protected path: `> api/x`, `>> docs/guardrails/y`.
    alt = "|".join(PROTECTED)
    if re.search(rf">>?\s*['\"]?(?:\./|/[^\s'\"]*/)?(?:{alt})(?:/|\b)", command):
        return "output redirection into a protected path"
    for word in WRITE_WORDS:
        if re.search(rf"(?:^|[\s;&|(`]){word}(?=[\s;&|)`]|$)", command):
            return f"command pattern '{word.split(chr(92))[0]}' with a protected path"
    return None


def main() -> int:
    try:
        event = json.load(sys.stdin)
    except json.JSONDecodeError:
        return 0  # Not our input. Do not interfere.
    if event.get("tool_name") != "Bash":
        return 0
    command = (event.get("tool_input") or {}).get("command", "")
    reason = writes_to_protected(command)
    if reason is None:
        return 0
    message = (
        "Guardrail: this shell command may change a protected path "
        f"({reason}). API specs, requirements, golden data, guardrails, migrations and "
        "ADRs change only with human approval. Prefer the edit tool, which shows the diff. "
        "Approve only if you have reviewed exactly this change."
    )
    print(
        json.dumps(
            {
                "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "ask",
                    "permissionDecisionReason": message,
                }
            }
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
