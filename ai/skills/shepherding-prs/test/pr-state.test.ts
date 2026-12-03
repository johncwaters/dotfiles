import assert from "node:assert/strict";
import { test } from "node:test";
import { chooseNextAction, type PullRequestFacts } from "../pr-state.ts";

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
  unresolvedThreads: [],
  mergePath: "directSquash",
  isInMergeQueue: false,
};

const openThread = { id: "T1", author: "bot", isBot: true, path: "a.ts", firstComment: "finding" };

test("a PR merges only once checks, threads, approval, and mergeability all clear", () => {
  const blockers: [Partial<PullRequestFacts>, string][] = [
    [{ isDraft: true }, "markReady"],
    [{ mergeable: "CONFLICTING" }, "resolveConflict"],
    [{ failingChecks: [{ name: "test", link: "" }] }, "fixChecks"],
    [{ unresolvedThreads: [openThread] }, "answerThreads"],
    [{ reviewDecision: "CHANGES_REQUESTED" }, "answerThreads"],
    [{ reviewDecision: "REVIEW_REQUIRED" }, "requestApproval"],
    [{ pendingCheckNames: ["test"] }, "waitChecks"],
    [{ mergeable: "UNKNOWN" }, "waitChecks"],
    [{ isInMergeQueue: true }, "waitQueue"],
    [{ mergeStateStatus: "BEHIND" }, "mergeBase"],
    [{ mergeStateStatus: "BLOCKED" }, "handBack"],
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
