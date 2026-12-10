# Job: verify a proof independently

Goal: rerun a proof another agent wrote and record what it showed. You did not write it, and you get the proof alone: the proof directory is a fresh copy of its setup, expected result, entry script and helpers, and the finding and the builder's notes are kept from you on purpose. Your record is the finding's proof, so it reports what the run showed, not what the finding claims.

1. Read `setup.sh`, `expected.txt` and the entry script in the proof directory.
2. Run the setup, then the entry script, unchanged, from a fresh start. Save the full output to `verify-run.txt` in the proof directory.
3. Every file you were given is read-only. Write runtime state under `run/` only: audit.ts compares the directory with the original after you finish, and any other new or changed file makes the result `inconclusive` with the diff. A proof that cannot run unchanged is `inconclusive`; say what stopped it.
4. Read the run with the poc-verify checks below: the highest impact class the output meets, and the access the run used.
5. Write `verify.json` in the proof directory: `result` (`reproduced`, `not_reproduced` or `inconclusive`), `impact_shown`, `access_shown`, and `notes` with the command, the deciding output lines, and why the run shows that class and not the one above it.

The audit-directory files the next section names are out of reach in this job; `verify-run.txt` and `verify.json` are your whole record.
