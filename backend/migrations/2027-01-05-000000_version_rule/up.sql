-- The optional rule for new version strings of a service (REQ-SVC-008,
-- REQ-VER-012). Approved by the user on 2026-12-26; design:
-- docs/designs/version-rule.md. Expand only: existing services have no rule.
ALTER TABLE services
  ADD COLUMN version_format text,
  ADD COLUMN version_pattern text,
  ADD CONSTRAINT services_version_rule CHECK (
    (version_format IS NULL OR version_format IN ('semver', 'regex'))
    AND (version_pattern IS NOT NULL) = (version_format IS NOT DISTINCT FROM 'regex')
    AND (version_pattern IS NULL OR char_length(version_pattern) BETWEEN 1 AND 200));
