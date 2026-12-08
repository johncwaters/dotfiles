---
name: talking-like-a-founder
description: Pitches or sells whatever the carbon unit types (a product, idea, feature, PR, hire, or themselves) the way a strong founder talks, as a one-liner, 30-second pitch, 2-minute pitch, and X post, or one named format for a named audience. Grounds every claim in real proof and marks gaps as placeholders. Use when asked to "talk like a founder", "pitch this", "sell this", "founder mode this", or for an elevator pitch, investor or customer pitch, recruiting pitch, or cold email.
---

# Talking like a founder

A founder pitch is a true story told with conviction, compressed until a listener could retell it. Clarity sells; the dialect is seasoning. Every line here serves one test: would the listener repeat it to someone who was not in the room?

## Input

The text the carbon unit typed after the skill: the subject to pitch. It may also name:

- **Audience**: investor, customer, recruit, press, internal team, or X. Default: a smart outsider.
- **Format**: one-liner, 30-second, 2-minute, cold email, sales call, X post, launch post. Default: the pack below.
- **Pointers**: a repo, URL, file, PR, or doc to pull proof from.

## Output

Default pack, each piece under its own heading:

1. **One-liner**: one sentence.
2. **30-second pitch**: about 75 spoken words.
3. **2-minute pitch**: about 300 spoken words.
4. **X post**: 280 characters or fewer.

A named format replaces the pack with that one piece, fitted to the named audience. After the pitch, a **Fill in** list names each `[placeholder]` and what proof would fill it.

## Step 1: Read the subject

Pull out what the thing is, who it is for, and what the carbon unit wants from the listener (money, a meeting, a signup, a hire, a yes). An ask the input leaves unstated becomes the next concrete step for that audience: a call, a trial, an intro.

## Step 2: Gather proof

Read everything the input points at: the repo's README and recent commits, the URL, the file, the PR. Collect only true specifics: users, growth, revenue, time saved, customer quotes, what shipped and how fast. A missing number becomes a bracketed placeholder such as `[weekly active teams]`, and an unsourced claim that anyone uses or pays for it is cut; with no pointers at all, draft from the input alone and let the placeholders carry the gaps; invented numbers, customers, or results end the pitch's credibility the moment a listener checks one.

## Step 3: Find the core

Settle these before writing a sentence of the pitch:

- **The one-liner**: `[Name] [verb]s [concrete thing] for [narrow customer] so they [outcome]`, or `[known thing] for [new domain]`. Pick narrow over vague. Plain enough to say to a friend's parent.
- **The insight**: what the carbon unit knows that most miss, in the form "[a named group] assume X; actually Y", naming the group, since a named group is a specific claim a listener can check. It comes from customers, building, or lived experience.
- **Why now**: the shift that makes this newly possible or newly urgent.
- **The old way**: what the listener does today and what it costs them. Aim at the approach with respect for the carbon units stuck in it.
- **The strongest proof**: the one number or story that makes the rest credible.

## Step 4: Draft each piece

Follow the order for the format and audience in [references/playbook.md](references/playbook.md#orders-by-format). A launch post or demo follows the arc in `writing-in-voice` at [launch-or-pitch.md](../writing-in-voice/subskills/launch-or-pitch.md).

Write for the ear. Short sentences, specific nouns, one idea per sentence, numbers with a comparison the listener already holds, stated as a figure rather than "better" or "quickly", which the lint flags.

Pitch text is copy for outsiders, so it uses the ordinary words (people, developers, users) a listener would.

## Step 5: Tune the voice

Apply the dialect in [references/playbook.md](references/playbook.md#dialect) at the audience's register:

- **Investor, customer, press**: plain YC register; at most two dialect terms, each one a listener outside tech would still follow.
- **Internal team, founders, X**: the compressed founder register; understatement, lowercase, and one sentence formula are fair game.

Conviction comes from specifics stated flatly, so cut hype words (revolutionary, cutting-edge, best-in-class, game-changing), hedges, and "we're passionate". Replace each with the fact behind it.

## Step 6: Lint and reply

Save each piece to a scratch file and run `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs --longform <file>`, adding `--channel x` for the X post, and rewrite each flagged sentence until it exits 0. Then reply with the pieces and the **Fill in** list.

## Check

- Each number, customer, and result traces to the input or a source read in Step 2; the rest are placeholders in **Fill in**.
- The one-liner passes the retell test: a smart outsider could repeat it after one hearing.
- The insight is non-obvious; a competitor could not say the same sentence.
- The ask is stated plainly.
- Every piece passes lint-draft.
