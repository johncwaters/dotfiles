---
name: talking-like-a-founder
description: "Pitches or sells whatever the carbon unit types the way a strong founder talks: a one-liner, 30-second pitch, 2-minute pitch, and X post, or one named format. Use for \"talk like a founder\", \"pitch this\", \"sell this\", an elevator, investor, customer or recruiting pitch, or cold email."
---

# Talking like a founder

A founder pitch is a true story told with conviction, compressed until a listener could retell it to someone who was not in the room. Clarity sells; the dialect is seasoning.

## Output

Default pack for a smart outsider, each piece under its own heading:

1. **One-liner**: one sentence.
2. **30-second pitch**: about 75 spoken words.
3. **2-minute pitch**: about 300 spoken words.
4. **X post**: 280 characters or fewer.

A named format replaces the pack with that one piece, fitted to the named audience. After the pitch, a **Fill in** list names each `[placeholder]` and what proof would fill it.

## Step 1: Gather proof

Read everything the input points at: the file, URL, or PR, or a repo's README, docs, and recent commits. Collect only true specifics: users, growth, revenue, time saved, customer quotes, what shipped and how fast. Growth rate and shipping speed beat partnership announcements.

Every number, customer, and result traces to the input or a source read here. A missing one becomes a bracketed placeholder such as `[weekly active teams]`, and an unsourced claim that anyone uses or pays for it is cut; an invented one ends the pitch's credibility the moment a listener checks it. With no pointers at all, draft from the input alone and let the placeholders carry the gaps. Say a number when it is known; label what is weeks away.

## Step 2: Find the core

- **One-liner**: `[Name] [verb]s [concrete thing] for [narrow customer] so they [outcome]`, or `[known thing] for [new domain]`, plain enough to say to a friend's parent. A clarifying question from a smart friend means rewrite.
- **Insight**: "[a named group] assume X; actually Y", non-obvious enough that a competitor could not say it. It comes from customers, building, or lived experience, and a named group is a claim a listener can check.
- **Why now**: the shift that makes this newly possible or urgent.
- **Old way**: what the listener does today and what it costs. Aim at the approach, with respect for the carbon units stuck in it.
- **Strongest proof**: the one number or story that makes the rest credible.
- **Ask**: stated plainly, as in "We're raising $X to do Y" or "Can we set up a trial next week?"; "what do you think?" asks nothing. One the input leaves out becomes the next concrete step for that audience: a call, a trial, an intro.

## Step 3: Draft

Order by format:

- **30 seconds**: one-liner, strongest proof, insight, ask.
- **Investor, 2 minutes**: what it is and for whom; the problem, briefly; product and customer; market as customers times price; traction, moved up to right after what it is when strong; team strengths that bear on the problem; one business model; three points worth repeating; then the ask and what it buys as the closing line, with nothing after it. The goal is a second meeting, not a closed deal. Insight and why now sit where they explain the product.
- **Customer, 2 minutes or a call**: the shift that creates winners and losers; today's alternatives with honest trade-offs; the promised land; only the capabilities that set this apart, each tied to its value; proof; ask. For a live call, or any pitch that will face live questions, also read [playbook.md](references/playbook.md).
- **Recruit**: the mission, the hardest problem, why now, why this team wins, what they would own, ask.
- **Cold email**: under 150 words that stand alone. The most interesting true fact, what it is, one proof, a direct ask for a call.
- **Internal note**: the call to make, the evidence, what it costs, the yes needed.
- **X post**: one idea, the insight or the proof.
- **Launch post or demo**: the arc in [launch-or-pitch.md](../writing-in-voice/subskills/launch-or-pitch.md).

Write for the ear: short sentences, one idea in each, specific nouns, points in threes with each short enough to tweet, four or five numbers at most, each beside a comparison the listener already holds. Name a known worry candidly, then say why it is wrong. Answer a gap (no credential, small team, small market) with what was done, how the team covers it, or how the market grows. Use the ordinary words (people, developers, users) an outside listener would.

Match the register to the audience:

- **Investor, customer, recruit, press**: plain; at most two startup terms (wedge, painkiller), each one a listener outside tech would follow.
- **Internal team, founders, X**: compressed, lowercase, understated ("not ideal", "seems to be working"), with at most one slang term and one sentence formula (`X is the new Y`, `X is downstream of Y`). For more terms, speech patterns, and formulas in either register, read [dialect.md](references/dialect.md) in the same call as the proof; an internal note or X post always does.

Conviction comes from specifics stated flatly; swagger copied from veterans reads fake. Make it sound dumber than feels right. Cut hype words (revolutionary, cutting-edge, best-in-class, game-changing), jargon and acronyms ("platform", "leverage", "synergy", "AI-powered" with no task named), hedges, future tense for what already exists ("we would", "we hope to"), "we're passionate", "we have no competitors", feature tours, a menu of business models, credentials unrelated to the problem, and "1% of a huge market".

The lint below rejects these, so draft without them:

- em dashes, and the words just, finally, basically, a lot, soon, quickly, better, unlock, landscape
- a comma followed by "the", "we", "it", or another fresh subject, unless the sentence opens with a word like if, when, or because: reorder it or use two sentences
- a trailing ", and nobody / none / not one ..." clause: give the fact its own sentence

## Step 4: Lint and reply

In one command, write each piece to its own file (the path the input names, otherwise a scratch file), count its words, and run `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs --longform <file>...`, with a separate run adding `--channel x` for the X post. Rewrite only the flagged sentences and rerun until it exits 0. Then reply with the pieces and the **Fill in** list.
