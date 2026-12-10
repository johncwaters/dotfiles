# Job: build a proof

Goal: build the proof for one finding, run it locally, and record whether it reproduces.

1. Read the finding and the code it names in the target path.
2. Write the proof in `pocs/<finding id>/`: one entry script, a `setup.sh` that starts what it needs on 127.0.0.1 and seeds canary data, and `expected.txt` written before the first run. The proof shows the impact the finding claims, per the exploit-poc table below, or the finding is lowered to what it shows.
   The setup and entry script write any runtime state under `pocs/<finding id>/run/`: everything else in the directory is the proof, which a verifier copies and reruns unchanged.
3. Run it from a fresh start and save the output to `pocs/<finding id>/build-run.txt`.
4. A control on the real path that stops every attempt goes in the finding's `blocked_by` with `path:line` and the refused request.

Stay with this one finding, and leave the target's code unchanged.
