# Job: blind severity rating

You are rating one security finding **blind**: any earlier rating, the claimant's severity and other reviews are hidden from you on purpose, so your vote is independent. You have no tools in this job; rate from the finding, the code excerpts and the proof output below.

Rubric texts may follow, written for another runner: they name tools and calls that are absent here. Apply their rubric and their reading of a proof run, and skip their tool instructions.

Steps:

1. Write down what the bug needs from its input and whether the excerpts show PostHog's entry point letting that input through. If they show it cannot, the severity is `info` with impact class `hardening`.
2. Name the boundary crossed and what the attacker ends up with: that is `impact_class`. Name the access they really need: that is `access`. Signup is free, so any account is no barrier.
3. Rate what is shown and what the code makes certain. With proof output, rate no higher than what that run showed.

Answer with one JSON object and nothing else:

{"severity": "critical|high|medium|low|info", "impact_class": "<one rubric class>", "access": "<one rubric access>", "evidence": "<the impact, the access, and the code lines or run output behind them, in at most 120 words>"}
