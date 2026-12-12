"""Tests for guard-protected-paths.py. Run: python3 .claude/hooks/test_guard_protected_paths.py"""

import importlib.util
import pathlib
import sys

spec = importlib.util.spec_from_file_location(
    "guard", pathlib.Path(__file__).with_name("guard-protected-paths.py")
)
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)

MUST_ASK = [
    "sed -i 's/a/b/' api/openapi.yaml",
    "python3 scratch.py && sed -i s/x/y/ ./api/openapi.yaml",
    "echo hi > api/openapi.yaml",
    "echo hi >> docs/guardrails/security.md",
    "cat x | tee api/openapi.yaml",
    "mv tmp.yaml api/openapi.yaml",
    "cp /tmp/x tests/golden/answers.json",
    "rm api/openapi.yaml",
    "git checkout -- api/openapi.yaml",
    "git restore api/",
    "python3 -c \"open('api/openapi.yaml','w').write('')\"",
    "cd /home/maxrg/git/tracersaurus && sed -i s/a/b/ api/openapi.yaml",
    "touch backend/migrations/001/up.sql",
    "perl -pi -e 's/a/b/' /home/maxrg/git/tracersaurus/api/openapi.yaml",
    "rm docs/decisions/0001.md",
    # Known limit: a script is opaque, so even a read-only one asks. Use cat, grep or the Read tool to read.
    "python3 -c \"import yaml; yaml.safe_load(open('api/openapi.yaml'))\"",
]

MUST_PASS = [
    "cat api/openapi.yaml",
    "grep -n operationId api/openapi.yaml",
    "ls api docs",
    "git diff -- api/",
    "git log --oneline -- api/openapi.yaml",
    "git status --short",
    "sed -n 1,20p api/openapi.yaml",
    "head -50 api/openapi.yaml",
    "wc -l api/openapi.yaml",
    "cargo build",
    "cd backend && cargo test",
    "make verify",
    "npm test",
    "rm -rf frontend/dist",
    "cp README.md /tmp/readme.md",
    "echo rapid > notes.txt",
    "curl -s localhost:8080/api/v1/me",
]

failed = 0
for command in MUST_ASK:
    if guard.writes_to_protected(command) is None:
        print(f"FAIL (should ask): {command}")
        failed += 1
for command in MUST_PASS:
    reason = guard.writes_to_protected(command)
    if reason is not None:
        print(f"FAIL (should pass): {command}  [{reason}]")
        failed += 1
print(f"{len(MUST_ASK) + len(MUST_PASS) - failed} of {len(MUST_ASK) + len(MUST_PASS)} cases correct")
sys.exit(1 if failed else 0)
