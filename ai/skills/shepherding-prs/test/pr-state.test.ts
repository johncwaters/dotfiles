import assert from "node:assert/strict";
import { test } from "node:test";
import { askerOf, chooseNextAction, isThumbedUpSinceLastEdit, type PullRequestFacts } from "../pr-state.ts";

const readyToMerge: PullRequestFacts = {
  repo: "owner/repo",
  number: 1,
  url: "https://github.com/owner/repo/pull/1",
  headSha: "abc",
  headBranch: "feature",
  baseBranch: "main",
  state: "OPEN",
  isDraft: false,
  isCrossRepository: false,
  mergeable: "MERGEABLE",
  mergeStateStatus: "CLEAN",
  reviewDecision: "APPROVED",
  humanApproversOfHead: ["reviewer"],
  changesRequestedBy: [],
  requestedReviewers: [],
  failingChecks: [],
  pendingCheckNames: [],
  reportedCheckCount: 1,
  unresolvedThreads: [],
  unansweredComments: [],
  mergePath: "directSquash",
  isInMergeQueue: false,
};

const unansweredComment = { id: "C1", kind: "reviewBody" as const, author: "reviewer", isBot: false, askedBy: null, url: "", body: "LGTM, but rename this" };
const openThread = { id: "T1", author: "bot", isBot: true, askedBy: null, path: "a.ts", firstComment: "finding", latestComment: "finding" };

test("a PR merges only once checks, threads, approval, and mergeability all clear, and a teammate's question waits for the carbon unit", () => {
  const blockers: [Partial<PullRequestFacts>, string][] = [
    [{ isDraft: true }, "markReady"],
    [{ mergeable: "CONFLICTING" }, "resolveConflict"],
    [{ failingChecks: [{ name: "test", link: "" }] }, "fixChecks"],
    [{ unresolvedThreads: [openThread] }, "answerThreads"],
    [{ unansweredComments: [unansweredComment] }, "answerThreads"],
    [{ reviewDecision: "CHANGES_REQUESTED", changesRequestedBy: ["reviewer"] }, "answerThreads"],
    [{ reviewDecision: "CHANGES_REQUESTED", changesRequestedBy: ["reviewer"], requestedReviewers: ["reviewer"] }, "waitReview"],
    [{ reviewDecision: "CHANGES_REQUESTED", requestedReviewers: ["reviewer"] }, "waitReview"],
    [{ reviewDecision: "CHANGES_REQUESTED" }, "answerThreads"],
    [{ reviewDecision: "REVIEW_REQUIRED" }, "requestApproval"],
    [{ pendingCheckNames: ["test"] }, "waitChecks"],
    [{ mergeable: "UNKNOWN" }, "waitChecks"],
    [{ reportedCheckCount: 0 }, "waitChecks"],
    [{ isInMergeQueue: true }, "waitQueue"],
    [{ mergeStateStatus: "BEHIND" }, "mergeBase"],
    [{ mergeStateStatus: "BLOCKED" }, "handBack"],
    [{ mergePath: "unknown" }, "handBack"],
    [{ isCrossRepository: true }, "handBack"],
    [{ state: "CLOSED" }, "handBack"],
    [{ state: "MERGED" }, "done"],
  ];
  for (const [blocker, expectedNext] of blockers) {
    assert.equal(chooseNextAction({ ...readyToMerge, ...blocker }).next, expectedNext, JSON.stringify(blocker));
  }
  assert.equal(chooseNextAction(readyToMerge).next, "merge");
  const teammate = { __typename: "User", login: "teammate" };
  const asks = (body: string, author = teammate) => askerOf(body, author, "viewer");
  assert.equal(asks("@viewer OK I validated it. The Rust side could be three lines?"), "teammate");
  assert.equal(asks("@viewer please rename this"), "teammate");
  assert.equal(asks("> Can we build it once?\n\nDone in ci.yml."), null);
  assert.equal(asks("Rename `maybe?` to `value`."), null);
  assert.equal(asks("Use https://github.com/o/r/blob/main/a.ts?plain=1#L10 here."), null);
  assert.equal(asks("See [the dashboard](https://x.io/i?insight=TRENDS) and rename foo."), null);
  assert.equal(asks("cc @viewer-bot for the deploy"), null);
  assert.equal(asks("Why not reuse this?", { __typename: "Bot", login: "reviewbot" }), null);
  assert.equal(asks("Does this cover the retry?", { __typename: "User", login: "viewer" }), null);
  const question = { ...unansweredComment, askedBy: "reviewer" };
  const onlyQuestion = chooseNextAction({ ...readyToMerge, unansweredComments: [question] });
  assert.equal(onlyQuestion.next, "handBack");
  assert.match(onlyQuestion.reason, /from reviewer/);
  const botThreadWithQuestion = { ...openThread, askedBy: "alice", latestComment: "Is this real?" };
  assert.match(chooseNextAction({ ...readyToMerge, unresolvedThreads: [botThreadWithQuestion] }).reason, /from alice/);
  const mixed = chooseNextAction({ ...readyToMerge, unresolvedThreads: [openThread], unansweredComments: [question] });
  assert.equal(mixed.next, "answerThreads");
  assert.match(mixed.reason, /hand the questions from reviewer to the carbon unit before any reply/);
  assert.equal(chooseNextAction({ ...readyToMerge, mergePath: "repoSkill", mergeStateStatus: "BLOCKED" }).next, "merge");
});

test("a comment counts as answered only by the viewer's thumbs-up given after its last edit", () => {
  const viewerThumbsUp = { createdAt: "2026-12-09T10:00:00Z", user: { login: "viewer" } };
  const otherThumbsUp = { createdAt: "2026-12-11T10:00:00Z", user: { login: "someone" } };
  assert.equal(isThumbedUpSinceLastEdit({ lastEditedAt: null, reactions: { nodes: [viewerThumbsUp] } }, "viewer"), true);
  assert.equal(isThumbedUpSinceLastEdit({ lastEditedAt: "2026-12-10T10:00:00Z", reactions: { nodes: [viewerThumbsUp] } }, "viewer"), false);
  assert.equal(isThumbedUpSinceLastEdit({ lastEditedAt: null, reactions: { nodes: [otherThumbsUp] } }, "viewer"), false);
  assert.equal(isThumbedUpSinceLastEdit({ lastEditedAt: null, reactions: null }, "viewer"), false);
});
