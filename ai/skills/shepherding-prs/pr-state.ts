import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import fs from "node:fs";

export type MergePath = "repoSkill" | "githubQueue" | "directSquash" | "unknown";
export type NextAction =
  | "done"
  | "handBack"
  | "markReady"
  | "resolveConflict"
  | "mergeBase"
  | "fixChecks"
  | "answerThreads"
  | "requestApproval"
  | "waitChecks"
  | "waitQueue"
  | "waitReview"
  | "merge";
export type UnresolvedThread = { id: string; author: string; isBot: boolean; askedBy: string | null; path: string | null; firstComment: string; latestComment: string };
export type UnansweredComment = { id: string; kind: "conversation" | "reviewBody"; author: string; isBot: boolean; askedBy: string | null; url: string; body: string };
export type CheckSummary = { name: string; link: string };
export type PullRequestFacts = {
  repo: string;
  number: number;
  url: string;
  headSha: string;
  headBranch: string;
  baseBranch: string;
  state: "OPEN" | "MERGED" | "CLOSED";
  isDraft: boolean;
  isCrossRepository: boolean;
  mergeable: "MERGEABLE" | "CONFLICTING" | "UNKNOWN";
  mergeStateStatus: string;
  reviewDecision: string | null;
  humanApproversOfHead: string[];
  changesRequestedBy: string[];
  requestedReviewers: string[];
  failingChecks: CheckSummary[];
  pendingCheckNames: string[];
  reportedCheckCount: number;
  unresolvedThreads: UnresolvedThread[];
  unansweredComments: UnansweredComment[];
  mergePath: MergePath;
  isInMergeQueue: boolean;
};
export type PullRequestState = PullRequestFacts & { next: NextAction; reason: string };

const FAILING_CHECK_RUN_CONCLUSIONS = new Set(["FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE"]);
const FAILING_STATUS_STATES = new Set(["FAILURE", "ERROR"]);
const PENDING_STATUS_STATES = new Set(["PENDING", "EXPECTED"]);
const REPO_MERGE_SKILL_PATHS = [".agents/skills/merging-prs/SKILL.md", ".claude/skills/merging-prs/SKILL.md"];
const REPO_INSTRUCTION_FILES = ["AGENTS.md", "CLAUDE.md", "CONTRIBUTING.md"];
const MERGE_QUEUE_MENTION = /merge queue|trunk merge|gh pr merge|merging-prs/i;
const UNREADABLE_EXIT_CODE = 2;
const MAX_EXCERPT_CHARACTERS = 300;

function chooseReviewAction(facts: PullRequestFacts): { next: NextAction; reason: string } | null {
  const openItems = [...facts.unresolvedThreads, ...facts.unansweredComments];
  const askers = [...new Set(openItems.flatMap((item) => (item.askedBy ? [item.askedBy] : [])))];
  const askersNote = askers.length > 0 ? `; hand the questions from ${askers.join(", ")} to the carbon unit before any reply` : "";
  if (askers.length > 0 && openItems.every((item) => item.askedBy)) return { next: "handBack", reason: `question(s) for the author from ${askers.join(", ")}; the carbon unit answers before any reply` };
  if (facts.unresolvedThreads.length > 0) return { next: "answerThreads", reason: `${facts.unresolvedThreads.length} unresolved thread(s)${askersNote}` };
  if (facts.unansweredComments.length > 0) return { next: "answerThreads", reason: `${facts.unansweredComments.length} unanswered comment(s) or review body(ies)${askersNote}` };
  if (facts.reviewDecision !== "CHANGES_REQUESTED") return null;
  const awaitingNote = facts.changesRequestedBy.filter((login) => !facts.requestedReviewers.includes(login));
  if (awaitingNote.length === 0 && facts.requestedReviewers.length > 0) return { next: "waitReview", reason: "every reviewer who requested changes is re-requested; waiting on their review" };
  return { next: "answerThreads", reason: "changes requested; answer the review body, then hand back the re-review note" };
}

export function chooseNextAction(facts: PullRequestFacts): { next: NextAction; reason: string } {
  if (facts.state === "MERGED") return { next: "done", reason: "merged" };
  if (facts.state === "CLOSED") return { next: "handBack", reason: "closed without merging" };
  if (facts.isCrossRepository) return { next: "handBack", reason: "head is on a fork; the carbon unit decides how it lands" };
  if (facts.isDraft) return { next: "markReady", reason: "draft; mark ready unless a repo rule keeps it a draft" };
  if (facts.mergeable === "CONFLICTING") return { next: "resolveConflict", reason: `conflicts with ${facts.baseBranch}` };
  if (facts.failingChecks.length > 0) return { next: "fixChecks", reason: `failing: ${facts.failingChecks.map((check) => check.name).join(", ")}` };
  const reviewAction = chooseReviewAction(facts);
  if (reviewAction) return reviewAction;
  if (facts.isInMergeQueue) return { next: "waitQueue", reason: "in the merge queue" };
  if (facts.reviewDecision === "REVIEW_REQUIRED") return { next: "requestApproval", reason: "required approval missing" };
  if (facts.pendingCheckNames.length > 0) return { next: "waitChecks", reason: `pending: ${facts.pendingCheckNames.join(", ")}` };
  if (facts.mergeable === "UNKNOWN") return { next: "waitChecks", reason: "GitHub is still computing mergeability" };
  if (facts.reportedCheckCount === 0) return { next: "waitChecks", reason: "no check has reported on the head yet" };
  if (facts.mergeStateStatus === "BEHIND" && facts.mergePath === "directSquash") return { next: "mergeBase", reason: `behind ${facts.baseBranch} and the branch must be up to date` };
  if (facts.mergeStateStatus === "BLOCKED" && facts.mergePath === "directSquash") return { next: "handBack", reason: "blocked by a rule with checks green and threads resolved; read the ruleset's required reviewers" };
  if (facts.mergePath === "unknown") return { next: "handBack", reason: "repo instructions name a merge queue but no merge skill or merge_queue rule was found; name the merge path" };
  return { next: "merge", reason: `ready to merge via ${facts.mergePath}` };
}

type PullRequestReference = { owner: string; name: string; number: number };

function parseReference(reference: string, currentRepo: () => string): PullRequestReference {
  const urlMatch = reference.match(/github\.com\/([^/]+)\/([^/]+)\/pull\/(\d+)/);
  if (urlMatch) return { owner: urlMatch[1], name: urlMatch[2], number: Number(urlMatch[3]) };
  const shortMatch = reference.match(/^([^/\s]+)\/([^#\s]+)#(\d+)$/);
  if (shortMatch) return { owner: shortMatch[1], name: shortMatch[2], number: Number(shortMatch[3]) };
  if (!/^\d+$/.test(reference)) throw new Error(`unreadable pull request reference '${reference}'`);
  const [owner, name] = currentRepo().split("/");
  return { owner, name, number: Number(reference) };
}

function runGh(ghArguments: string[]): { ok: boolean; stdout: string; stderr: string } {
  const ghProcess = spawnSync("gh", ghArguments, { encoding: "utf8" });
  return { ok: ghProcess.status === 0, stdout: ghProcess.stdout ?? "", stderr: ghProcess.stderr ?? "" };
}

const PULL_REQUEST_QUERY = `query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){
number url state isDraft isCrossRepository headRefOid headRefName baseRefName mergeable mergeStateStatus reviewDecision isInMergeQueue
latestReviews(first:100){nodes{state authorAssociation author{__typename login} commit{oid}}}
reviewRequests(first:100){nodes{requestedReviewer{__typename ... on User{login}}}}}}}`;

const CHECK_CONTEXTS_QUERY = `query($owner:String!,$name:String!,$number:Int!,$cursor:String){repository(owner:$owner,name:$name){pullRequest(number:$number){
commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100,after:$cursor){pageInfo{hasNextPage endCursor} nodes{__typename
... on CheckRun{name status conclusion detailsUrl}
... on StatusContext{context state targetUrl}}}}}}}}}}`;

const REVIEW_THREADS_QUERY = `query($owner:String!,$name:String!,$number:Int!,$cursor:String){repository(owner:$owner,name:$name){pullRequest(number:$number){
reviewThreads(first:100,after:$cursor){pageInfo{hasNextPage endCursor} nodes{id isResolved path comments(first:1){nodes{body author{__typename login}}} latest:comments(last:1){nodes{body author{__typename login}}}}}}}}`;

const COMMENT_FIELDS = "id url body lastEditedAt viewerDidAuthor isMinimized author{__typename login} reactions(last:100,content:THUMBS_UP){nodes{createdAt user{login}}}";

const CONVERSATION_COMMENTS_QUERY = `query($owner:String!,$name:String!,$number:Int!,$cursor:String){repository(owner:$owner,name:$name){pullRequest(number:$number){
comments(first:100,after:$cursor){pageInfo{hasNextPage endCursor} nodes{${COMMENT_FIELDS}}}}}}`;

const REVIEWS_QUERY = `query($owner:String!,$name:String!,$number:Int!,$cursor:String){repository(owner:$owner,name:$name){pullRequest(number:$number){
reviews(first:100,after:$cursor){pageInfo{hasNextPage endCursor} nodes{${COMMENT_FIELDS}}}}}}`;

const WRITE_ACCESS_ASSOCIATIONS = new Set(["OWNER", "MEMBER", "COLLABORATOR"]);

type Page<Node> = { pageInfo: { hasNextPage: boolean; endCursor: string | null }; nodes: Node[] };

type CheckContext = {
  __typename: string;
  name?: string;
  status?: string;
  conclusion?: string | null;
  detailsUrl?: string;
  context?: string;
  state?: string;
  targetUrl?: string;
};

type ReviewThreadNode = {
  id: string;
  isResolved: boolean;
  path: string | null;
  comments: { nodes: { body: string; author: { __typename: string; login: string } | null }[] };
  latest: { nodes: { body: string; author: { __typename: string; login: string } | null }[] };
};

type CommentNode = {
  id: string;
  url: string;
  body: string;
  viewerDidAuthor: boolean;
  isMinimized: boolean;
  author: { __typename: string; login: string } | null;
  lastEditedAt: string | null;
  reactions: { nodes: { createdAt: string; user: { login: string } | null }[] } | null;
};

type LatestReview = {
  state: string;
  authorAssociation: string;
  author: { __typename: string; login: string } | null;
  commit: { oid: string } | null;
};

function queryPullRequest(query: string, reference: PullRequestReference, cursor: string | null) {
  const graphqlArguments = ["api", "graphql", "-f", `query=${query}`, "-f", `owner=${reference.owner}`, "-f", `name=${reference.name}`, "-F", `number=${reference.number}`];
  if (cursor) graphqlArguments.push("-f", `cursor=${cursor}`);
  const response = runGh(graphqlArguments);
  const label = `${reference.owner}/${reference.name}#${reference.number}`;
  if (!response.ok) throw new Error(`${label}: ${response.stderr.trim()}`);
  const pullRequest = JSON.parse(response.stdout).data?.repository?.pullRequest;
  if (!pullRequest) throw new Error(`${label}: no such pull request`);
  return pullRequest;
}

function readAllPages<Node>(query: string, reference: PullRequestReference, selectPage: (pullRequest: any) => Page<Node> | null | undefined): Node[] {
  const collectedNodes: Node[] = [];
  let cursor: string | null = null;
  while (true) {
    const page = selectPage(queryPullRequest(query, reference, cursor));
    if (!page) return collectedNodes;
    collectedNodes.push(...page.nodes);
    if (!page.pageInfo.hasNextPage) return collectedNodes;
    cursor = page.pageInfo.endCursor;
  }
}

function summarizeChecks(contexts: CheckContext[]): { failingChecks: CheckSummary[]; pendingCheckNames: string[]; reportedCheckCount: number } {
  const failingChecks: CheckSummary[] = [];
  const pendingCheckNames: string[] = [];
  for (const context of contexts) {
    if (context.__typename === "CheckRun") {
      if (context.status !== "COMPLETED") {
        pendingCheckNames.push(context.name ?? "");
        continue;
      }
      if (FAILING_CHECK_RUN_CONCLUSIONS.has(context.conclusion ?? "")) failingChecks.push({ name: context.name ?? "", link: context.detailsUrl ?? "" });
      continue;
    }
    if (FAILING_STATUS_STATES.has(context.state ?? "")) failingChecks.push({ name: context.context ?? "", link: context.targetUrl ?? "" });
    if (PENDING_STATUS_STATES.has(context.state ?? "")) pendingCheckNames.push(context.context ?? "");
  }
  return { failingChecks, pendingCheckNames, reportedCheckCount: contexts.length };
}

function existsOnGitHub(apiPath: string): boolean {
  const response = runGh(["api", apiPath, "--silent"]);
  if (response.ok) return true;
  if (/HTTP 404/.test(response.stderr)) return false;
  throw new Error(`${apiPath}: ${response.stderr.trim()}`);
}

function readGitHubFile(repo: string, filePath: string): string {
  const apiPath = `repos/${repo}/contents/${filePath}`;
  const response = runGh(["api", apiPath, "-H", "Accept: application/vnd.github.raw"]);
  if (response.ok) return response.stdout;
  if (/HTTP 404/.test(response.stderr)) return "";
  throw new Error(`${apiPath}: ${response.stderr.trim()}`);
}

function readMergePath(repo: string, baseBranch: string): MergePath {
  const hasRepoMergeSkill = REPO_MERGE_SKILL_PATHS.some((skillPath) => existsOnGitHub(`repos/${repo}/contents/${skillPath}`));
  if (hasRepoMergeSkill) return "repoSkill";
  const branchRules = runGh(["api", "--paginate", "--slurp", `repos/${repo}/rules/branches/${baseBranch}`]);
  if (!branchRules.ok) throw new Error(`repos/${repo}/rules/branches/${baseBranch}: ${branchRules.stderr.trim()}`);
  const rules = (JSON.parse(branchRules.stdout) as { type: string }[][]).flat();
  if (rules.some((rule) => rule.type === "merge_queue")) return "githubQueue";
  return REPO_INSTRUCTION_FILES.some((filePath) => MERGE_QUEUE_MENTION.test(readGitHubFile(repo, filePath))) ? "unknown" : "directSquash";
}

type ReviewRequestNode = { requestedReviewer: { login?: string } | null };

function listChangesRequesters(latestReviews: LatestReview[]): string[] {
  return latestReviews.flatMap((review) => (review.state === "CHANGES_REQUESTED" && review.author?.__typename === "User" ? [review.author.login] : []));
}

function listRequestedReviewers(reviewRequests: ReviewRequestNode[]): string[] {
  return reviewRequests.flatMap((request) => (request.requestedReviewer?.login ? [request.requestedReviewer.login] : []));
}

function listHumanApproversOfHead(latestReviews: LatestReview[], headSha: string): string[] {
  return latestReviews
    .filter((review) => review.state === "APPROVED")
    .filter((review) => review.author?.__typename === "User" && WRITE_ACCESS_ASSOCIATIONS.has(review.authorAssociation))
    .filter((review) => review.commit?.oid === headSha)
    .map((review) => review.author?.login ?? "");
}

export function isThumbedUpSinceLastEdit(comment: Pick<CommentNode, "lastEditedAt" | "reactions">, viewerLogin: string): boolean {
  const lastEditedAt = comment.lastEditedAt ?? "";
  return (comment.reactions?.nodes ?? []).some((reaction) => reaction.user?.login === viewerLogin && reaction.createdAt >= lastEditedAt);
}

const SPANS_NOT_ASKING = [/^[ \t]*(```|~~~)[\s\S]*?^[ \t]*\1/gm, /`[^`\n]*`/g, /^[ \t]*>.*$/gm, /\]\([^)\s]*\)/g, /<[a-z][\w+.-]*:[^>\s]*>/gi, /\b[a-z][\w+.-]*:\/\/\S+/gi];

export function askerOf(body: string, author: { __typename: string; login: string } | null, viewerLogin: string): string | null {
  if (author?.__typename !== "User" || author.login === viewerLogin) return null;
  const ownWords = SPANS_NOT_ASKING.reduce((text, span) => text.replace(span, " "), body);
  const mentionsViewer = new RegExp(`@${viewerLogin.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\w-])`, "i").test(ownWords);
  return ownWords.includes("?") || mentionsViewer ? author.login : null;
}

function excerptBody(body: string): string {
  if (body.length <= MAX_EXCERPT_CHARACTERS) return body;
  return `${body.slice(0, MAX_EXCERPT_CHARACTERS)} [cut: ${body.length - MAX_EXCERPT_CHARACTERS} more characters on GitHub]`;
}

function listUnansweredComments(commentNodes: CommentNode[], kind: UnansweredComment["kind"], viewerLogin: string): UnansweredComment[] {
  return commentNodes
    .filter((comment) => comment.body.trim().length > 0)
    .filter((comment) => !comment.viewerDidAuthor && !comment.isMinimized)
    .filter((comment) => !isThumbedUpSinceLastEdit(comment, viewerLogin))
    .map((comment) => ({
      id: comment.id,
      kind,
      author: comment.author?.login ?? "ghost",
      isBot: comment.author?.__typename === "Bot",
      askedBy: askerOf(comment.body, comment.author, viewerLogin),
      url: comment.url,
      body: excerptBody(comment.body),
    }));
}

function readPullRequest(reference: PullRequestReference, viewerLogin: string): PullRequestState {
  const repo = `${reference.owner}/${reference.name}`;
  const pullRequest = queryPullRequest(PULL_REQUEST_QUERY, reference, null);
  const reviewers = pullRequest as { latestReviews: { nodes: LatestReview[] }; reviewRequests: { nodes: ReviewRequestNode[] } };
  const contexts = readAllPages<CheckContext>(CHECK_CONTEXTS_QUERY, reference, (page) => page.commits.nodes[0]?.commit.statusCheckRollup?.contexts);
  const reviewThreads = readAllPages<ReviewThreadNode>(REVIEW_THREADS_QUERY, reference, (page) => page.reviewThreads);
  const unresolvedThreads: UnresolvedThread[] = reviewThreads
    .filter((thread) => !thread.isResolved)
    .map((thread) => {
      const firstComment = thread.comments.nodes[0];
      const latestComment = thread.latest.nodes[0];
      return {
        id: thread.id,
        author: firstComment?.author?.login ?? "ghost",
        isBot: firstComment?.author?.__typename === "Bot",
        askedBy: askerOf(latestComment?.body ?? "", latestComment?.author ?? null, viewerLogin),
        path: thread.path,
        firstComment: excerptBody(firstComment?.body ?? ""),
        latestComment: excerptBody(latestComment?.body ?? ""),
      };
    });
  const unansweredComments = [
    ...listUnansweredComments(readAllPages<CommentNode>(CONVERSATION_COMMENTS_QUERY, reference, (page) => page.comments), "conversation", viewerLogin),
    ...listUnansweredComments(readAllPages<CommentNode>(REVIEWS_QUERY, reference, (page) => page.reviews), "reviewBody", viewerLogin),
  ];
  const facts: PullRequestFacts = {
    repo,
    number: pullRequest.number,
    url: pullRequest.url,
    headSha: pullRequest.headRefOid,
    headBranch: pullRequest.headRefName,
    baseBranch: pullRequest.baseRefName,
    state: pullRequest.state,
    isDraft: pullRequest.isDraft,
    isCrossRepository: pullRequest.isCrossRepository,
    mergeable: pullRequest.mergeable,
    mergeStateStatus: pullRequest.mergeStateStatus,
    reviewDecision: pullRequest.reviewDecision,
    humanApproversOfHead: listHumanApproversOfHead(pullRequest.latestReviews.nodes, pullRequest.headRefOid),
    changesRequestedBy: listChangesRequesters(reviewers.latestReviews.nodes),
    requestedReviewers: listRequestedReviewers(reviewers.reviewRequests.nodes),
    ...summarizeChecks(contexts),
    unresolvedThreads,
    unansweredComments,
    mergePath: readMergePath(repo, pullRequest.baseRefName),
    isInMergeQueue: pullRequest.isInMergeQueue,
  };
  return { ...facts, ...chooseNextAction(facts) };
}

function readCurrentRepo(): string {
  const response = runGh(["repo", "view", "--json", "nameWithOwner", "-q", ".nameWithOwner"]);
  if (!response.ok) throw new Error(`no current repo: ${response.stderr.trim()}`);
  return response.stdout.trim();
}

let cachedViewerLogin: string | null = null;

function readViewerLogin(): string {
  if (cachedViewerLogin) return cachedViewerLogin;
  const response = runGh(["api", "user", "-q", ".login"]);
  if (!response.ok || !response.stdout.trim()) throw new Error(`no viewer login: ${response.stderr.trim()}`);
  cachedViewerLogin = response.stdout.trim();
  return cachedViewerLogin;
}

function runCommandLine(references: string[]): void {
  if (references.length === 0) {
    process.stderr.write("usage: node pr-state.ts <pr-url|owner/repo#n|n>...\n");
    process.exit(UNREADABLE_EXIT_CODE);
  }
  const states: (PullRequestState | { reference: string; error: string })[] = references.map((reference) => {
    try {
      return readPullRequest(parseReference(reference, readCurrentRepo), readViewerLogin());
    } catch (error) {
      return { reference, error: error instanceof Error ? error.message : String(error) };
    }
  });
  process.stdout.write(`[\n${states.map((state) => JSON.stringify(state)).join(",\n")}\n]\n`);
  if (states.some((state) => "error" in state)) process.exit(UNREADABLE_EXIT_CODE);
}

const scriptPath = process.argv[1] ?? "";
const isRunDirectly = scriptPath !== "" && fs.realpathSync(scriptPath) === fs.realpathSync(fileURLToPath(import.meta.url));
if (isRunDirectly) runCommandLine(process.argv.slice(2));
