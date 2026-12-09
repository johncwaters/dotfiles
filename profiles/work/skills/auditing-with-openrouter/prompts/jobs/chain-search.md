# Job: chain search

Goal: find chains across the findings in the audit directory, where one finding makes another reachable or worse.

1. Read every `findings/*.json`. For each pair, ask whether what the first gives an attacker is what the second requires.
2. Check each candidate against the code at both ends in the target path.
3. Record each real chain in `chains.md`: the steps, the finding ids, the link kind (`enables` or `escalates`), and the `path:line` evidence. A chain that reaches more than its parts becomes its own finding.

Rate each finding by its own impact, and link on evidence in the code, beyond matching tags.
