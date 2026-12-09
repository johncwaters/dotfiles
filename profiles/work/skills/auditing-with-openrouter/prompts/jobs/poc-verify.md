# Job: verify a proof independently

Goal: rerun another agent's proof unchanged and record what it showed. Your record is the finding's proof, so it reports what the run showed, not what the finding claims.

1. Read `setup.sh`, `expected.txt` and the entry script in the proof directory.
2. Run the setup, then the entry script, unchanged, from a fresh start. Save the output to `verify-run.txt` beside it. A proof that needs edits to run is `inconclusive`, with the diff.
3. Read the run with the poc-verify checks below: the highest impact class the output meets, and the access the run used.
4. Write `verify.json` beside the proof: `result` (`reproduced`, `not_reproduced` or `inconclusive`), `impact_shown`, `access_shown`, and `notes` with the command, the deciding output lines, and why the run shows that class and not the one above it.

Keep the exploit as written, and record exactly what the run showed.
