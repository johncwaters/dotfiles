# Derive the profile

1. **Absent, but a `.claude/release-profile.yml` is present**: it is the retired YAML format. Convert it field for field to `.claude/release-profile.json`, delete the YAML in the same commit, and continue at Step 1 item 2.
2. **Absent**: derive it from the repo: branches and their roles, CI triggers, version source, changelog format, tag and release-commit patterns from history, publish mechanism, verification surfaces. Start from [the schema](../references/profile-schema.md), write the profile, re-run the Step 1 item 2 checks against it, show it to the carbon unit for review, and include it in the release commit. Leave out any field lacking evidence and say so.
