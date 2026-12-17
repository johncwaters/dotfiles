import assert from "node:assert/strict";
import { test } from "node:test";
import { chooseNextAction, isThumbedUpSinceLastEdit, type PullRequestFacts } from "../pr-state.ts";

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
  failingChecks: [],
  pendingCheckNames: [],
  reportedCheckCount: 1,
  unresolvedThreads: [],
  unansweredComments: [],
  mergePath: "directSquash",
  isInMergeQueue: false,
};

const unansweredComment = { id: "C1", kind: "reviewBody" as const, author: "reviewer", isBot: false, url: "", body: "LGTM, but rename this" };
const openThread = { id: "T1", author: "bot", isBot: true, path: "a.ts", firstComment: "finding" };

test("a PR merges only once checks, threads, approval, and mergeability all clear", () => {
  const blockers: [Partial<PullRequestFacts>, string][] = [
    [{ isDraft: true }, "markReady"],
    [{ mergeable: "CONFLICTING" }, "resolveConflict"],
    [{ failingChecks: [{ name: "test", link: "" }] }, "fixChecks"],
    [{ unresolvedThreads: [openThread] }, "answerThreads"],
    [{ unansweredComments: [unansweredComment] }, "answerThreads"],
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
