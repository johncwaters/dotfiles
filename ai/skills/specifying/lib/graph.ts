import { isMissingPathError, listPathWithAncestors, resolveExistingPath, validateItemIds, validateOwners } from "./build-plan.ts";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { NO_UPSTREAM } from "./spec-location.mjs";

export type Goal = {
  id: "G1";
  kind: "goal";
  text: string;
  risk?: "low" | "medium" | "high" | "critical";
  criteria?: string[];
  inventory?: string[];
  upstream?: string;
  problem?: string;
};
export type NonGoal = { id: `N${number}`; kind: "nonGoal"; text: string };
export type Branch = { id: `B${number}`; kind: "branch"; question: string; leaning: string; upstream: string };
export type Decision = {
  id: `D${number}`;
  kind: "decision";
  question: string;
  answer: string;
  why: string;
  source: "decided" | "read" | "assumed";
  evidence?: string;
  isConstraint?: boolean;
  lifecycle?: "none";
  mockup?: "none";
};
export type OpenQuestion = { id: `Q${number}`; kind: "openQuestion"; question: string; settledBy: string };
export type Unit = {
  id: `U${number}`;
  kind: "unit";
  title: string;
  reads: string[];
  changes: string[];
  checks: { run: string }[];
  checksWaiver?: string;
  serves?: number[];
  covers?: string[];
  budgetWaiver?: string;
  splits?: string;
  bet?: UnitBet;
};
export type UnitBet = { assumption: string; signal: string; rollback: string };
export type Design = {
  id: `I${number}`;
  kind: "design";
  layer: "behavior" | "architecture" | "program" | "machine";
  title: string;
  code?: string;
  at?: string;
  states?: string[];
  transitions?: [string, string, string][];
  mockups?: string[];
};
export type Node = Goal | NonGoal | Branch | Decision | OpenQuestion | Unit | Design;
export type EdgeKind = "blocks" | "implements" | "dependsOn" | "deferredBy";
export type Edge = { from: Node["id"]; kind: EdgeKind; to: Node["id"] };
export type LedgerVerdict = { step?: number; lane: string; verdict: "CUT" | "SHRINK" | "KEEP"; because: string; evidence: string };
export type LedgerStep = { step: number; unitIds: string[]; verdicts: LedgerVerdict[]; outcome: "kept" | "shrunk" | "cut"; rebuttal?: string };
export type ChallengeLedger = { lanes: string[]; steps: LedgerStep[] };
export const REVIEW_GATES = ["gating-reviews"] as const;
export type ReviewGate = (typeof REVIEW_GATES)[number];
export type DesignSpec = {
  status: "sketch" | "grilled" | "sliced" | "challenged";
  request: string;
  repoRoot: string;
  nodes: Node[];
  edges: Edge[];
  challengeStamp?: string;
  challengedUnitIds?: string[];
  challengeLedger?: ChallengeLedger;
  reviewGate?: ReviewGate;
};

export const READING_BUDGET_BYTES = 200000;
const CHANGED_ONLY_PATH_CAP_BYTES = 20000;
const REPO_GATE_COMMAND = /^(npm|pnpm|yarn)\s+(run\s+)?(typecheck|lint|test)$/;
const UNIT_TITLE_LIMIT = 120;
const UPSTREAM_PATH_OR_COMMAND = /[\w./-]+\.[A-Za-z]\w*:\d+|`[^`\s]+\s[^`]*[-/.=]\w[^`]*`|https?:\/\/[\w-]+(?:\.[\w-]+)+/;
const HEX_RUN = /(?<![\w-])[0-9a-f]{7,40}(?![\w-])/g;
const SHA_SHAPE = /^(?=.*\d)(?=.*[a-f])/;
const COMMIT_LOOKUP_TIMEOUT_MS = 2000;
const IDENTIFIER_LOOKUP_TIMEOUT_MS = 2000;
const RISK_NEUTRAL_PATH = /(^|\/)(test|tests|__tests__|spec)\/|(^|\/)test\.[^./]+$|[._](test|spec)\.[^./]+$|(^|\/)CHANGELOG[^/]*$|(^|\/)(pnpm-lock\.yaml|package-lock\.json|yarn\.lock|uv\.lock|poetry\.lock|Cargo\.lock|go\.sum)$/;
const REPO_PATH_LINE = /([\w./-]+\.[A-Za-z]\w*):\d+/g;
const CODE_IDENTIFIER = /(?<![\w$])(?:_*[a-z][a-z0-9_]*[A-Z]\w*|[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+)\b/g;
const CITATION_FORMS = "path:line, the sha of a commit in repoRoot, a fetched page's URL, or a backticked command with its arguments";
const CITATION_EXAMPLE = 'such as "evidence": "src/export/index.ts:14" or "evidence": "`git log -3 -- src/export`"';

function titleCutToLimit(title: string): string {
  const cutTitle = title.slice(0, UNIT_TITLE_LIMIT);
  const lastSpaceIndex = cutTitle.lastIndexOf(" ");
  return lastSpaceIndex > 0 ? cutTitle.slice(0, lastSpaceIndex) : cutTitle;
}

export function oneLine(text: string): string {
  return text.replace(/[\s\x00-\x1f\x7f-\x9f]+/g, " ").trim();
}

export function unitTicketCriteria(unit: Unit, goalCriteria: string[]): string[] {
  return [...new Set([
    ...(unit.serves ?? []).map((criterionNumber) => oneLine(goalCriteria[criterionNumber - 1] ?? "")),
    ...unit.checks.map((check) => oneLine(`The command ${check.run} exits 0.`)),
    ...(unit.checksWaiver ? [oneLine(`No command proves this unit: ${unit.checksWaiver}`)] : []),
  ])];
}

const UI_FILE_EXTENSIONS = new Set(["tsx", "jsx", "vue", "svelte", "astro", "html", "htm", "css", "scss", "sass", "less", "mdx", "erb", "hbs", "ejs", "pug", "njk", "liquid", "twig", "jinja"]);
const SKIPPED_DIRECTORIES = new Set(["node_modules", ".git"]);
const NODE_FIELDS = {
  goal: ["id", "kind", "text", "risk", "criteria", "inventory", "upstream", "problem"],
  nonGoal: ["id", "kind", "text"],
  branch: ["id", "kind", "question", "leaning", "upstream"],
  decision: ["id", "kind", "question", "answer", "why", "source", "evidence", "isConstraint", "lifecycle", "mockup"],
  openQuestion: ["id", "kind", "question", "settledBy"],
  unit: ["id", "kind", "title", "reads", "changes", "checks", "checksWaiver", "serves", "covers", "budgetWaiver", "splits", "bet"],
  design: ["id", "kind", "layer", "title", "code", "at", "states", "transitions", "mockups"],
} satisfies Record<Node["kind"], string[]>;
const NODE_ID_PATTERNS = {
  goal: /^G1$/,
  nonGoal: /^N[1-9]\d*$/,
  branch: /^B[1-9]\d*$/,
  decision: /^D[1-9]\d*$/,
  openQuestion: /^Q[1-9]\d*$/,
  unit: /^U[1-9]\d*$/,
  design: /^I[1-9]\d*$/,
};
const EDGE_ENDPOINT_KINDS = {
  blocks: ["branch", ["branch"]],
  implements: ["unit", ["decision", "design"]],
  dependsOn: ["unit", ["unit"]],
  deferredBy: ["unit", ["openQuestion"]],
} satisfies Record<EdgeKind, [Node["kind"], Node["kind"][]]>;
const CHALLENGE_STAMP_PATTERN = /^CHALLENGE: \d+ kept, \d+ shrunk, \d+ cut\b/;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function addError(errors: string[], rule: number, subject: string, fix: string): void {
  errors.push(`Rule ${rule}: ${subject}: ${fix}`.replace(/[\r\n]+/g, " "));
}

function rejectUnknownFields(value: Record<string, unknown>, allowedFields: string[], subject: string, errors: string[]): void {
  for (const field of Object.keys(value)) {
    if (allowedFields.includes(field)) continue;
    addError(errors, 1, subject, `remove unknown field ${field}`);
  }
}

function requireString(value: unknown, subject: string, errors: string[]): void {
  if (typeof value === "string" && value.trim().length > 0) return;
  addError(errors, 1, subject, "supply a non-empty string");
}

const BET_FIELDS = ["assumption", "signal", "rollback"];

function validateBet(bet: unknown, subject: string, errors: string[]): void {
  if (typeof bet !== "object" || bet === null || Array.isArray(bet)) {
    addError(errors, 1, subject, "supply bet as { assumption, signal, rollback }, or omit it");
    return;
  }
  const betFields = bet as Record<string, unknown>;
  rejectUnknownFields(betFields, BET_FIELDS, subject, errors);
  for (const field of BET_FIELDS) requireString(betFields[field], `${subject}.${field}`, errors);
}

function listHexRuns(text: string): string[] {
  return text.match(HEX_RUN) ?? [];
}

function readCitedText(node: unknown): string {
  if (!isRecord(node)) return "";
  const citedText = node.kind === "decision" ? node.evidence : node.upstream;
  return typeof citedText === "string" ? citedText : "";
}

function readCommitsCited(nodes: unknown[], repoRoot: unknown): Set<string> | undefined {
  const citationsNeedingACommit = nodes.map(readCitedText).filter((citedText) => !NO_UPSTREAM.test(citedText) && !UPSTREAM_PATH_OR_COMMAND.test(citedText));
  const hexRuns = [...new Set(citationsNeedingACommit.flatMap(listHexRuns))];
  if (hexRuns.length === 0) return new Set();
  if (typeof repoRoot !== "string" || !path.isAbsolute(repoRoot)) return undefined;
  const gitProcess = spawnSync("git", ["-C", repoRoot, "cat-file", "--batch-check"], {
    input: hexRuns.map((hexRun) => `${hexRun}^{commit}\n`).join(""),
    encoding: "utf8",
    env: { ...process.env, GIT_NO_LAZY_FETCH: "1", GIT_ALLOW_PROTOCOL: "" },
    timeout: COMMIT_LOOKUP_TIMEOUT_MS,
  });
  if (gitProcess.error || gitProcess.status !== 0) return undefined;
  const answers = gitProcess.stdout.split("\n");
  return new Set(hexRuns.filter((_, hexRunIndex) => / commit \d+$/.test(answers[hexRunIndex] ?? "")));
}

function runGitLookup(repoRoot: string, gitArguments: string[]): number | undefined {
  const gitProcess = spawnSync("git", ["-C", repoRoot, ...gitArguments], {
    stdio: "ignore",
    env: { ...process.env, GIT_NO_LAZY_FETCH: "1", GIT_ALLOW_PROTOCOL: "" },
    timeout: IDENTIFIER_LOOKUP_TIMEOUT_MS,
  });
  return gitProcess.error ? undefined : (gitProcess.status ?? undefined);
}

function listCitedRepoPaths(evidence: string): string[] {
  return [...evidence.replace(/https?:\/\/\S+/g, " ").matchAll(REPO_PATH_LINE)].map((match) => match[1] ?? "");
}

function validateReadDecisionsAgainstRepo(spec: DesignSpec, errors: string[]): void {
  const repoReadDecisions = spec.nodes.filter((node): node is Decision => node.kind === "decision" && node.source === "read");
  for (const decision of repoReadDecisions) {
    const citedPaths = listCitedRepoPaths(decision.evidence ?? "");
    const identifiers = [...new Set(decision.answer.match(CODE_IDENTIFIER) ?? [])];
    if (citedPaths.length === 0 || identifiers.length === 0) continue;
    if (runGitLookup(spec.repoRoot, ["ls-files", "--error-unmatch", "--", ...citedPaths]) !== 0) continue;
    for (const identifier of identifiers) {
      if (runGitLookup(spec.repoRoot, ["grep", "-q", "-w", "-F", "--untracked", "-e", identifier]) !== 1) continue;
      addError(errors, 19, `node ${decision.id}`, `its answer names ${identifier}, which repoRoot does not contain; a read decision states what the repo already shows, so mark a new design assumed with a cited source, or decided`);
    }
  }
}

function citesCommit(upstream: string, commitsCited: Set<string> | undefined): boolean {
  const hexRuns = listHexRuns(upstream);
  if (commitsCited === undefined) return hexRuns.some((hexRun) => SHA_SHAPE.test(hexRun));
  return hexRuns.some((hexRun) => commitsCited.has(hexRun));
}

function citesSource(citedText: string, commitsCited: Set<string> | undefined, allowsNone: boolean): boolean {
  if (allowsNone && NO_UPSTREAM.test(citedText)) return true;
  return UPSTREAM_PATH_OR_COMMAND.test(citedText) || citesCommit(citedText, commitsCited);
}

function isStringList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((entry) => typeof entry === "string" && entry.trim() !== "");
}

function listUnreachableStates(states: string[], transitions: [string, string, string][]): string[] {
  const reachedStates = new Set([states[0]]);
  const pendingStates = [states[0]];
  for (let index = 0; index < pendingStates.length; index += 1) {
    for (const [fromState, , toState] of transitions) {
      if (fromState !== pendingStates[index] || reachedStates.has(toState)) continue;
      reachedStates.add(toState);
      pendingStates.push(toState);
    }
  }
  return states.filter((state) => !reachedStates.has(state));
}

function isUiFileName(fileName: string): boolean {
  return fileName.toLowerCase().split(".").slice(1).some((extension) => UI_FILE_EXTENSIONS.has(extension));
}

function directoryHoldsUiFile(directory: string): boolean {
  const pendingDirectories = [directory];
  for (const directoryPath of pendingDirectories) {
    for (const entry of fs.readdirSync(directoryPath, { withFileTypes: true })) {
      if (entry.isDirectory() && !SKIPPED_DIRECTORIES.has(entry.name)) pendingDirectories.push(path.join(directoryPath, entry.name));
      if (entry.isFile() && isUiFileName(entry.name)) return true;
    }
  }
  return false;
}

function changesUiPath(repoRoot: string, changedPath: string): boolean {
  const trimmedPath = changedPath.trim().replace(/[\\/]+$/, "");
  if (isUiFileName(path.basename(trimmedPath))) return true;
  const resolvedPath = path.resolve(repoRoot, trimmedPath);
  if (!fs.existsSync(resolvedPath) || !fs.statSync(resolvedPath).isDirectory()) return false;
  return directoryHoldsUiFile(resolvedPath);
}

function validateMockupPages(value: Record<string, unknown>, subject: string, errors: string[]): void {
  const mockupsSubject = `${subject}.mockups`;
  if (value.layer !== "behavior") addError(errors, 1, mockupsSubject, "remove mockups, which only a behavior layer design carries");
  const pages = value.mockups;
  if (!Array.isArray(pages) || pages.length === 0) {
    addError(errors, 1, mockupsSubject, "supply mockups as a non-empty array of absolute .html paths");
    return;
  }
  for (const [pageIndex, page] of pages.entries()) {
    const isHtmlFile = typeof page === "string" && path.isAbsolute(page) && page.endsWith(".html") && fs.existsSync(page);
    if (!isHtmlFile) addError(errors, 1, `${mockupsSubject}[${pageIndex}]`, `save the mockup as an absolute path to an existing .html file beside the spec, not an image or SVG (got ${page})`);
  }
}

function validateMachineShape(value: Record<string, unknown>, subject: string, errors: string[]): void {
  if (!Object.hasOwn(value, "at")) addError(errors, 1, `${subject}.at`, "supply at, the one module that owns writes to this machine");
  if (Object.hasOwn(value, "code")) requireString(value.code, `${subject}.code`, errors);
  const states = value.states;
  if (!isStringList(states) || states.length < 2 || new Set(states).size !== states.length) {
    addError(errors, 1, `${subject}.states`, "supply 2 or more distinct state names, the initial state first");
    return;
  }
  const transitions = value.transitions;
  const isTransitionList = Array.isArray(transitions) && transitions.length > 0 && transitions.every((transition) => isStringList(transition) && transition.length === 3);
  if (!isTransitionList) {
    addError(errors, 1, `${subject}.transitions`, "supply 1 or more [from, event, to] triples of non-empty strings");
    return;
  }
  const declaredStates = new Set(states);
  const undeclaredStates = [...new Set(transitions.flatMap(([fromState, , toState]) => [fromState, toState]).filter((state) => !declaredStates.has(state)))];
  if (undeclaredStates.length > 0) {
    addError(errors, 1, `${subject}.transitions`, `declare ${undeclaredStates.join(", ")} in states or fix the transitions naming them`);
    return;
  }
  const unreachableStates = listUnreachableStates(states, transitions as [string, string, string][]);
  if (unreachableStates.length > 0) {
    addError(errors, 1, `${subject}.transitions`, `add a transition reaching ${unreachableStates.join(", ")} from ${states[0]}, or drop the state`);
  }
}

export function machineText(design: Design): string {
  const transitionLines = (design.transitions ?? []).map(([fromState, event, toState]) => `${fromState} --${event}--> ${toState}`);
  return [`owner: ${design.at ?? ""}`, `states: ${(design.states ?? []).join(", ")}`, ...transitionLines, ...(design.code ? [design.code] : [])].join("\n");
}

function validateNodeFields(value: Record<string, unknown>, nodeKind: Node["kind"], subject: string, errors: string[]): void {
  for (const field of NODE_FIELDS[nodeKind]) {
    if (["id", "kind", "reads", "changes", "checks", "checksWaiver", "serves", "evidence", "isConstraint", "budgetWaiver", "splits", "bet", "risk", "criteria", "inventory", "covers", "layer", "at", "upstream", "problem", "lifecycle", "mockup", "code", "states", "transitions", "mockups"].includes(field)) continue;
    requireString(value[field], `${subject}.${field}`, errors);
  }
  validateItemIds(value, subject, errors);
}

function validateNodeShape(value: unknown, index: number, errors: string[], commitsCited: Set<string> | undefined): void {
  const subject = isRecord(value) && typeof value.id === "string" ? `node ${value.id}` : `node[${index}]`;
  if (!isRecord(value)) {
    addError(errors, 1, subject, "supply a node object");
    return;
  }
  const kind = value.kind;
  if (typeof kind !== "string" || !Object.hasOwn(NODE_FIELDS, kind)) {
    addError(errors, 1, subject, "set kind to goal, nonGoal, branch, decision, openQuestion, unit, or design");
    return;
  }
  const nodeKind = kind as Node["kind"];
  rejectUnknownFields(value, NODE_FIELDS[nodeKind], subject, errors);
  if (typeof value.id !== "string" || !NODE_ID_PATTERNS[nodeKind].test(value.id)) {
    addError(errors, 2, subject, `use ${nodeKind === "goal" ? "G1" : `${NODE_ID_PATTERNS[nodeKind].source[1]}<positive integer>`} for a ${nodeKind} id`);
  }
  validateNodeFields(value, nodeKind, subject, errors);
  if (nodeKind === "goal") {
    if (Object.hasOwn(value, "risk") && !["low", "medium", "high", "critical"].includes(value.risk as string)) {
      addError(errors, 1, `${subject}.risk`, "set risk to low, medium, high, or critical, or omit it");
    }
    const isGoalUpstreamCited = typeof value.upstream === "string" && citesSource(value.upstream, commitsCited, true);
    if (Object.hasOwn(value, "upstream") && !isGoalUpstreamCited) addError(errors, 1, `${subject}.upstream`, `say what simplest trigger and source one level up would remove the most branches and cite what you read (${CITATION_FORMS}), or write 'none: <why nothing sits above this feature>'`);
    if (Object.hasOwn(value, "problem")) requireString(value.problem, `${subject}.problem`, errors);
    if (!Object.hasOwn(value, "criteria")) return;
    if (!Array.isArray(value.criteria) || value.criteria.length < 1 || value.criteria.length > 12) {
      addError(errors, 1, `${subject}.criteria`, "supply an array of 1 to 12 non-empty strings or omit it");
      return;
    }
    value.criteria.forEach((criterion: unknown, criterionIndex: number) => requireString(criterion, `${subject}.criteria[${criterionIndex}]`, errors));
    return;
  }
  if (nodeKind === "decision") {
    if (!["decided", "read", "assumed"].includes(String(value.source))) {
      addError(errors, 1, subject, "set source to decided, read, or assumed");
    }
    if (Object.hasOwn(value, "isConstraint") && typeof value.isConstraint !== "boolean") {
      addError(errors, 1, subject, "set isConstraint to a boolean or omit it");
    }
    if (Object.hasOwn(value, "lifecycle") && value.lifecycle !== "none") {
      addError(errors, 1, `${subject}.lifecycle`, "set lifecycle to none, on a decision saying why the feature adds or changes no lifecycle, or omit it");
    }
    if (Object.hasOwn(value, "mockup") && value.mockup !== "none") {
      addError(errors, 1, `${subject}.mockup`, "set mockup to none, on a decision saying why a UI change has no mockup, or omit it");
    }
    const evidence = typeof value.evidence === "string" ? value.evidence : "";
    const isEvidenceCited = /^\S(?:.*\S)?:[1-9]\d*$/.test(evidence) || citesSource(evidence, commitsCited, false);
    if (value.source === "read" && !isEvidenceCited) addError(errors, 1, `${subject}.evidence`, `cite what you read for a read decision: ${CITATION_FORMS}, ${CITATION_EXAMPLE}`);
    if (value.source === "assumed" && !isEvidenceCited) addError(errors, 1, `${subject}.evidence`, `research before assuming: find an outside source with WebSearch, read it with WebFetch (load both through ToolSearch where they are deferred), and cite ${CITATION_FORMS}, ${CITATION_EXAMPLE} or "evidence": "https://nodejs.org/api/fs.html"`);
    return;
  }
  if (nodeKind === "branch") {
    const upstream = typeof value.upstream === "string" ? value.upstream : "";
    if (citesSource(upstream, commitsCited, true)) return;
    addError(errors, 1, `${subject}.upstream`, `say what one level up would make this question unnecessary and cite what you read (${CITATION_FORMS}), or write 'none: <why nothing sits above this choice>'`);
    return;
  }
  if (nodeKind === "design") {
    if (!["behavior", "architecture", "program", "machine"].includes(value.layer as string)) {
      addError(errors, 1, `${subject}.layer`, "set layer to behavior, architecture, program, or machine");
    }
    if (Object.hasOwn(value, "at")) requireString(value.at, `${subject}.at`, errors);
    if (value.layer === "program" && !Object.hasOwn(value, "at")) addError(errors, 1, `${subject}.at`, "supply at, the path a program design lands in");
    if (Object.hasOwn(value, "mockups")) validateMockupPages(value, subject, errors);
    if (value.layer === "machine") {
      validateMachineShape(value, subject, errors);
      return;
    }
    requireString(value.code, `${subject}.code`, errors);
    for (const machineField of ["states", "transitions"]) {
      if (Object.hasOwn(value, machineField)) addError(errors, 1, `${subject}.${machineField}`, `remove ${machineField}, which only a machine layer design carries`);
    }
    return;
  }
  if (nodeKind !== "unit") return;
  if (typeof value.title === "string" && value.title.length > UNIT_TITLE_LIMIT) {
    addError(errors, 1, `${subject}.title`, `shorten the title to ${UNIT_TITLE_LIMIT} characters (has ${value.title.length}), such as "title": ${JSON.stringify(titleCutToLimit(value.title))}; a challenge bound belongs in the hand off`);
  }
  for (const field of ["reads", "changes"] as const) {
    const paths = value[field];
    if (!Array.isArray(paths)) {
      addError(errors, 1, subject, `supply ${field} as an array of paths`);
      continue;
    }
    paths.forEach((entry: unknown, pathIndex: number) => requireString(entry, `${subject}.${field}[${pathIndex}]`, errors));
  }
  if (Object.hasOwn(value, "budgetWaiver")) requireString(value.budgetWaiver, `${subject}.budgetWaiver`, errors);
  if (Object.hasOwn(value, "checksWaiver")) requireString(value.checksWaiver, `${subject}.checksWaiver`, errors);
  if (Object.hasOwn(value, "splits")) requireString(value.splits, `${subject}.splits`, errors);
  if (Object.hasOwn(value, "bet")) validateBet(value.bet, `${subject}.bet`, errors);
  if (Object.hasOwn(value, "serves") && (!Array.isArray(value.serves) || !value.serves.every((criterionNumber: unknown) => Number.isInteger(criterionNumber) && Number(criterionNumber) >= 1))) {
    addError(errors, 1, `${subject}.serves`, "supply serves as an array of goal criterion numbers starting at 1, or omit it");
  }
  if (!Array.isArray(value.checks)) {
    addError(errors, 1, subject, "supply checks as an array of { run: string } objects");
    return;
  }
  value.checks.forEach((check: unknown, checkIndex: number) => {
    const checkSubject = `${subject}.checks[${checkIndex}]`;
    if (!isRecord(check)) {
      addError(errors, 1, checkSubject, "supply a { run: string } object");
      return;
    }
    rejectUnknownFields(check, ["run"], checkSubject, errors);
    requireString(check.run, `${checkSubject}.run`, errors);
  });
}

const LEDGER_OUTCOMES = ["kept", "shrunk", "cut"];
const LEDGER_VERDICTS = ["CUT", "SHRINK", "KEEP"];

function validateLedgerStepShape(ledgerStep: unknown, subject: string, errors: string[]): void {
  if (!isRecord(ledgerStep)) {
    addError(errors, 1, subject, "supply a ledger step object");
    return;
  }
  rejectUnknownFields(ledgerStep, ["step", "unitIds", "verdicts", "outcome", "rebuttal"], subject, errors);
  if (!Number.isInteger(ledgerStep.step)) addError(errors, 1, `${subject}.step`, "supply the plan step number");
  if (!Array.isArray(ledgerStep.unitIds) || ledgerStep.unitIds.length === 0) addError(errors, 1, `${subject}.unitIds`, "supply the ids of the units this step judged");
  if (Array.isArray(ledgerStep.unitIds)) ledgerStep.unitIds.forEach((unitId: unknown, unitIndex: number) => requireString(unitId, `${subject}.unitIds[${unitIndex}]`, errors));
  if (!LEDGER_OUTCOMES.includes(ledgerStep.outcome as string)) addError(errors, 1, `${subject}.outcome`, "use kept, shrunk, or cut");
  if (Object.hasOwn(ledgerStep, "rebuttal")) requireString(ledgerStep.rebuttal, `${subject}.rebuttal`, errors);
  if (!Array.isArray(ledgerStep.verdicts) || ledgerStep.verdicts.length === 0) {
    addError(errors, 1, `${subject}.verdicts`, "supply every lane verdict the workflow returned for this step");
    return;
  }
  ledgerStep.verdicts.forEach((laneVerdict: unknown, verdictIndex: number) => {
    const verdictSubject = `${subject}.verdicts[${verdictIndex}]`;
    if (!isRecord(laneVerdict)) {
      addError(errors, 1, verdictSubject, "supply a lane verdict object");
      return;
    }
    rejectUnknownFields(laneVerdict, ["step", "lane", "verdict", "because", "evidence"], verdictSubject, errors);
    if (!LEDGER_VERDICTS.includes(laneVerdict.verdict as string)) addError(errors, 1, `${verdictSubject}.verdict`, "use CUT, SHRINK, or KEEP");
    for (const field of ["lane", "because", "evidence"]) requireString(laneVerdict[field], `${verdictSubject}.${field}`, errors);
  });
}

function validateLedgerShape(ledger: unknown, errors: string[]): void {
  if (!isRecord(ledger)) {
    addError(errors, 1, "spec.challengeLedger", "supply { lanes, steps }");
    return;
  }
  rejectUnknownFields(ledger, ["lanes", "steps"], "spec.challengeLedger", errors);
  if (!Array.isArray(ledger.lanes) || ledger.lanes.length === 0) addError(errors, 1, "spec.challengeLedger.lanes", "supply the names of the lanes the challenge ran");
  if (!Array.isArray(ledger.steps) || ledger.steps.length === 0) {
    addError(errors, 1, "spec.challengeLedger.steps", "supply one ledger step per judged plan step");
    return;
  }
  ledger.steps.forEach((ledgerStep: unknown, stepIndex: number) => validateLedgerStepShape(ledgerStep, `spec.challengeLedger.steps[${stepIndex}]`, errors));
}

function validateShape(value: unknown): string[] {
  const errors: string[] = [];
  if (!isRecord(value)) {
    addError(errors, 1, "spec", "supply a DesignSpec object");
    return errors;
  }
  rejectUnknownFields(value, ["status", "request", "repoRoot", "nodes", "edges", "challengeStamp", "challengedUnitIds", "challengeLedger", "reviewGate"], "spec", errors);
  if (Object.hasOwn(value, "reviewGate") && !(REVIEW_GATES as readonly unknown[]).includes(value.reviewGate)) {
    addError(errors, 1, "spec.reviewGate", `use one of ${REVIEW_GATES.join(", ")}`);
  }
  if (typeof value.status !== "string" || !["sketch", "grilled", "sliced", "challenged"].includes(value.status)) {
    addError(errors, 1, "spec.status", "use sketch, grilled, sliced, or challenged");
  }
  requireString(value.request, "spec.request", errors);
  requireString(value.repoRoot, "spec.repoRoot", errors);
  if (Object.hasOwn(value, "challengeStamp")) requireString(value.challengeStamp, "spec.challengeStamp", errors);
  if (Object.hasOwn(value, "challengedUnitIds") && !Array.isArray(value.challengedUnitIds)) addError(errors, 1, "spec.challengedUnitIds", "supply an array of unit ids");
  if (Array.isArray(value.challengedUnitIds)) {
    value.challengedUnitIds.forEach((unitId: unknown, index: number) => requireString(unitId, `spec.challengedUnitIds[${index}]`, errors));
  }
  if (Object.hasOwn(value, "challengeLedger")) validateLedgerShape(value.challengeLedger, errors);
  if (!Array.isArray(value.nodes)) addError(errors, 1, "spec.nodes", "supply an array of nodes");
  if (Array.isArray(value.nodes)) {
    const commitsCited = readCommitsCited(value.nodes, value.repoRoot);
    value.nodes.forEach((node: unknown, index: number) => validateNodeShape(node, index, errors, commitsCited));
  }
  if (!Array.isArray(value.edges)) addError(errors, 1, "spec.edges", "supply an array of edges");
  if (!Array.isArray(value.edges)) return errors;
  value.edges.forEach((edge: unknown, index: number) => {
    const subject = `edge[${index}]`;
    if (!isRecord(edge)) {
      addError(errors, 1, subject, "supply an edge object");
      return;
    }
    rejectUnknownFields(edge, ["from", "kind", "to"], subject, errors);
    requireString(edge.from, `${subject}.from`, errors);
    requireString(edge.to, `${subject}.to`, errors);
    if (typeof edge.kind !== "string" || !Object.hasOwn(EDGE_ENDPOINT_KINDS, edge.kind)) {
      addError(errors, 1, subject, "set kind to blocks, implements, dependsOn, or deferredBy");
    }
  });
  return errors;
}

function edgeSubject(edge: Edge): string {
  return `edge ${edge.from} ${edge.kind} ${edge.to}`;
}

function validateAcyclic(edges: Edge[], kind: "dependsOn" | "blocks", errors: string[]): void {
  const edgesByFrom = new Map<string, Edge[]>();
  for (const edge of edges) {
    if (edge.kind !== kind) continue;
    const outgoingEdges = edgesByFrom.get(edge.from) ?? [];
    outgoingEdges.push(edge);
    edgesByFrom.set(edge.from, outgoingEdges);
  }
  const visiting = new Set<string>();
  const visited = new Set<string>();
  function visit(id: string): void {
    if (visited.has(id)) return;
    visiting.add(id);
    for (const edge of edgesByFrom.get(id) ?? []) {
      if (visiting.has(edge.to)) {
        addError(errors, 4, edgeSubject(edge), `remove or redirect this edge to break the ${kind} cycle`);
        continue;
      }
      visit(edge.to);
    }
    visiting.delete(id);
    visited.add(id);
  }
  for (const id of edgesByFrom.keys()) visit(id);
}

function staysInside(root: string, target: string): boolean {
  const relativePath = path.relative(root, target);
  return relativePath !== ".." && !relativePath.startsWith(`..${path.sep}`) && !path.isAbsolute(relativePath);
}

function isRelativeRepoPath(repoRoot: string, candidate: string): boolean {
  if (candidate !== candidate.trim()) return false;
  if (path.isAbsolute(candidate) || path.win32.isAbsolute(candidate)) return false;
  const normalizedCandidate = candidate.replace(/\\/g, "/");
  return staysInside(repoRoot, path.resolve(repoRoot, normalizedCandidate));
}

function failureCodeOf(error: unknown): string {
  if (isRecord(error) && typeof error.code === "string") return error.code;
  return String(error);
}

function resolveExistingDirectory(target: string): string | undefined {
  try {
    const resolvedTarget = fs.realpathSync(target);
    return fs.statSync(resolvedTarget).isDirectory() ? resolvedTarget : undefined;
  } catch {
    return undefined;
  }
}

function listedPathProblem(repoRoot: string, resolvedRoot: string | undefined, candidate: string, isRead: boolean, pathsOtherUnitsChange: string[]): string | undefined {
  if (!isRelativeRepoPath(repoRoot, candidate)) return `replace path ${candidate} with a relative path inside repoRoot`;
  if (resolvedRoot === undefined) return undefined;
  const listedPath = path.resolve(repoRoot, candidate);
  let resolvedPath: string;
  try {
    resolvedPath = resolveExistingPath(listedPath);
  } catch (error) {
    return `path ${candidate} cannot be resolved (${failureCodeOf(error)}); replace it with a readable path inside the repo`;
  }
  if (!staysInside(resolvedRoot, resolvedPath)) return `path ${candidate} resolves outside repoRoot; replace it with a path inside the repo`;
  if (!isRead || fs.existsSync(resolvedPath)) return undefined;
  if (pathsOtherUnitsChange.some((changedPath) => staysInside(changedPath, listedPath))) return undefined;
  return `reads path ${candidate} is missing under repoRoot; correct it, or list it under the changes of another unit that creates it`;
}

function unitPairKey(unitId: string, otherUnitId: string): string {
  return JSON.stringify([unitId, otherUnitId].sort());
}

function findSharedRepoPathsByUnitPair(rootPath: string, changedPathsById: Map<string, string[]>): Map<string, string> {
  const unitIdsByChangedPath = new Map<string, Set<string>>();
  for (const [unitId, changedPaths] of changedPathsById) {
    for (const changedPath of changedPaths) {
      const unitIds = unitIdsByChangedPath.get(changedPath) ?? new Set<string>();
      unitIds.add(unitId);
      unitIdsByChangedPath.set(changedPath, unitIds);
    }
  }
  const sharedRepoPathsByUnitPair = new Map<string, string>();
  for (const [unitId, changedPaths] of changedPathsById) {
    for (const changedPath of changedPaths) {
      for (const containingPath of listPathWithAncestors(changedPath)) {
        for (const otherUnitId of unitIdsByChangedPath.get(containingPath) ?? []) {
          const unitPair = unitPairKey(unitId, otherUnitId);
          if (otherUnitId === unitId || sharedRepoPathsByUnitPair.has(unitPair)) continue;
          sharedRepoPathsByUnitPair.set(unitPair, path.relative(rootPath, changedPath) || ".");
        }
      }
    }
  }
  return sharedRepoPathsByUnitPair;
}

type ReadingMeasurement = { totalBytes: number; unmeasurablePaths: string[]; hasUncountedPaths: boolean };

const BINARY_SNIFF_BYTES = 8000;
const WIDE_TEXT_BYTE_ORDER_MARKS = [
  Buffer.from([0x00, 0x00, 0xfe, 0xff]),
  Buffer.from([0xff, 0xfe]),
  Buffer.from([0xfe, 0xff]),
];

function isBinaryFile(filePath: string): boolean {
  const fileDescriptor = fs.openSync(filePath, "r");
  try {
    const leadingBytes = Buffer.alloc(BINARY_SNIFF_BYTES);
    const bytesRead = fs.readSync(fileDescriptor, leadingBytes, 0, BINARY_SNIFF_BYTES, 0);
    const sniffedBytes = leadingBytes.subarray(0, bytesRead);
    const startsWithWideTextMark = WIDE_TEXT_BYTE_ORDER_MARKS.some((byteOrderMark) => sniffedBytes.subarray(0, byteOrderMark.length).equals(byteOrderMark));
    return !startsWithWideTextMark && sniffedBytes.includes(0);
  } finally {
    fs.closeSync(fileDescriptor);
  }
}

const CHANGELOG_BASENAME_PATTERN = /(^|\/)CHANGELOG[^/]*$/;
function measureReadingBytes(resolvedRoot: string, listedPaths: string[], stopAboveBytes: number, visitedPaths = new Set<string>()): ReadingMeasurement {
  const unmeasurablePaths: string[] = [];
  let totalBytes = 0;
  let hasUncountedPaths = false;
  function measure(target: string): void {
    if (totalBytes > stopAboveBytes) {
      hasUncountedPaths = true;
      return;
    }
    try {
      const resolvedTarget = fs.realpathSync(target);
      if (!staysInside(resolvedRoot, resolvedTarget) || visitedPaths.has(resolvedTarget)) return;
      visitedPaths.add(resolvedTarget);
      const fileStatus = fs.statSync(resolvedTarget);
      if (fileStatus.isFile()) {
        if (!isBinaryFile(resolvedTarget)) totalBytes += CHANGELOG_BASENAME_PATTERN.test(resolvedTarget.replace(/\\/g, "/")) ? Math.min(fileStatus.size, CHANGED_ONLY_PATH_CAP_BYTES) : fileStatus.size;
        return;
      }
      if (!fileStatus.isDirectory()) return;
      for (const entry of fs.readdirSync(resolvedTarget)) {
        if (entry !== ".git" && entry !== "node_modules") measure(path.join(resolvedTarget, entry));
      }
    } catch (error) {
      if (isMissingPathError(error)) {
        hasUncountedPaths = true;
        return;
      }
      unmeasurablePaths.push(`${target} (${failureCodeOf(error)})`);
    }
  }
  for (const listedPath of new Set(listedPaths)) measure(listedPath);
  return { totalBytes, unmeasurablePaths, hasUncountedPaths };
}

function validateLedgerAgainstStamp(spec: DesignSpec, errors: string[]): void {
  const ledger = spec.challengeLedger;
  if (ledger === undefined) {
    addError(errors, 7, "spec.challengeLedger", "record the challenge's lane verdicts and step outcomes as challenging-plans step 3 says, or set status back to sliced and challenge again");
    return;
  }
  const challengedUnitIds = new Set(spec.challengedUnitIds ?? []);
  const ledgerUnitIds = new Set(ledger.steps.flatMap((ledgerStep) => ledgerStep.unitIds));
  const unitIdsInGraph = new Set<string>(spec.nodes.filter((node) => node.kind === "unit").map((node) => node.id));
  const unjudgedUnitIds = [...challengedUnitIds].filter((unitId) => !ledgerUnitIds.has(unitId));
  const strayUnitIds = [...ledgerUnitIds].filter((unitId) => unitIdsInGraph.has(unitId) && !challengedUnitIds.has(unitId));
  if (unjudgedUnitIds.length > 0 || strayUnitIds.length > 0) addError(errors, 7, "spec.challengeLedger", `the ledger's unitIds must cover exactly challengedUnitIds; missing ${unjudgedUnitIds.join(", ") || "none"}, extra ${strayUnitIds.join(", ") || "none"}`);
  for (const ledgerStep of ledger.steps) {
    const lanesWithoutVerdict = ledger.lanes.filter((lane) => !ledgerStep.verdicts.some((laneVerdict) => laneVerdict.lane === lane));
    const unlistedLanes = ledgerStep.verdicts.map((laneVerdict) => laneVerdict.lane).filter((lane) => !ledger.lanes.includes(lane));
    if (lanesWithoutVerdict.length > 0 || unlistedLanes.length > 0) addError(errors, 7, `spec.challengeLedger step ${ledgerStep.step}`, `record one verdict per lane in challengeLedger.lanes; missing ${lanesWithoutVerdict.join(", ") || "none"}, unlisted ${unlistedLanes.join(", ") || "none"}`);
    const hasAggressiveVerdict = ledgerStep.verdicts.some((laneVerdict) => laneVerdict.verdict !== "KEEP");
    const subject = `spec.challengeLedger step ${ledgerStep.step}`;
    if (ledgerStep.outcome !== "kept" && !hasAggressiveVerdict) addError(errors, 7, subject, `outcome ${ledgerStep.outcome} needs a lane CUT or SHRINK behind it; set outcome kept`);
    if (ledgerStep.outcome === "kept" && hasAggressiveVerdict && ledgerStep.rebuttal === undefined) addError(errors, 7, subject, "a kept step that drew a CUT or SHRINK needs the rebuttal that escaped it");
  }
  const countOutcome = (outcome: LedgerStep["outcome"]) => ledger.steps.filter((ledgerStep) => ledgerStep.outcome === outcome).length;
  const ledgerStamp = `CHALLENGE: ${countOutcome("kept")} kept, ${countOutcome("shrunk")} shrunk, ${countOutcome("cut")} cut`;
  if (spec.challengeStamp?.startsWith(ledgerStamp)) return;
  addError(errors, 7, "spec.challengeStamp", `the ledger's outcomes give ${ledgerStamp}; write that stamp or correct the ledger`);
}

function validateChallengeStamp(spec: DesignSpec, units: Unit[], errors: string[]): void {
  if (spec.status !== "challenged") {
    if (spec.challengeLedger !== undefined) addError(errors, 7, "spec.challengeLedger", "omit challengeLedger until status is challenged");
    if (spec.challengeStamp !== undefined) addError(errors, 7, "spec.challengeStamp", "omit challengeStamp until status is challenged");
    if (spec.challengedUnitIds !== undefined) addError(errors, 7, "spec.challengedUnitIds", "omit challengedUnitIds until status is challenged");
    return;
  }
  if (!spec.challengeStamp || !CHALLENGE_STAMP_PATTERN.test(spec.challengeStamp)) {
    addError(errors, 7, "spec.challengeStamp", "supply CHALLENGE: <n> kept, <n> shrunk, <n> cut for challenged status");
  }
  validateLedgerAgainstStamp(spec, errors);
  if (spec.challengedUnitIds === undefined) {
    addError(errors, 7, "spec.challengedUnitIds", "supply the ids of the units without a deferredBy edge that the challenge judged");
    return;
  }
  const deferredUnitIds = new Set<string>(spec.edges.filter((edge) => edge.kind === "deferredBy").map((edge) => edge.from));
  const readyUnitIds: string[] = units.filter((unit) => !deferredUnitIds.has(unit.id)).map((unit) => unit.id);
  const challengedUnitIds = new Set(spec.challengedUnitIds);
  if (spec.challengedUnitIds.length === readyUnitIds.length && readyUnitIds.every((unitId) => challengedUnitIds.has(unitId))) return;
  addError(
    errors,
    7,
    "spec.challengedUnitIds",
    `the challenge judged ${spec.challengedUnitIds.join(", ") || "zero units"} while the units without a deferredBy edge are ${readyUnitIds.join(", ") || "none"}; set status back to sketch, grilled, or sliced and remove challengeLedger, challengeStamp, and challengedUnitIds before changing units`,
  );
}

function isSplitWellFormed(splitPath: string, readPaths: string[], changedPaths: string[], subject: string, errors: string[]): boolean {
  if (!readPaths.includes(splitPath) || !changedPaths.includes(splitPath)) {
    addError(errors, 13, subject, `list the splits path in both reads and changes, or remove splits`);
    return false;
  }
  if (changedPaths.some((changedPath) => changedPath !== splitPath)) return true;
  addError(errors, 13, subject, `add the file the split moves blocks into to changes, or remove splits`);
  return false;
}

function validateCoverage(goal: Goal | undefined, units: Unit[], isSliced: boolean, errors: string[]): void {
  validateOwners(goal?.inventory, units, isSliced, errors);
  const goalCriteria = goal?.criteria ?? [];
  const isGoalMissingCriteria = isSliced && goal !== undefined && goalCriteria.length === 0;
  const servedCriterionNumbers = new Set(units.flatMap((unit) => unit.serves ?? []));
  for (const unit of units) {
    for (const criterionNumber of unit.serves ?? []) {
      if (isGoalMissingCriteria || criterionNumber <= goalCriteria.length) continue;
      addError(errors, 17, `node ${unit.id}`, `remove serves ${criterionNumber}; the goal has ${goalCriteria.length} criteria`);
    }
  }
  for (const [criterionIndex, criterion] of goalCriteria.entries()) {
    if (!isSliced || servedCriterionNumbers.has(criterionIndex + 1)) continue;
    addError(errors, 17, "node G1", `add ${criterionIndex + 1} to the serves of each unit that makes criterion ${criterionIndex + 1} true: ${criterion}`);
  }
}

export function validateGraph(value: unknown): string[] {
  const errors = validateShape(value);
  if (errors.length > 0) return errors;
  const spec = value as DesignSpec;
  const nodesById = new Map<string, Node>();
  for (const node of spec.nodes) {
    if (nodesById.has(node.id)) addError(errors, 2, `node ${node.id}`, "give each node a unique id");
    nodesById.set(node.id, node);
  }
  if (spec.nodes.filter((node) => node.kind === "goal").length !== 1) addError(errors, 2, "node G1", "include exactly one goal node");
  const seenEdges = new Set<string>();
  for (const edge of spec.edges) {
    const subject = edgeSubject(edge);
    const edgeKey = JSON.stringify([edge.from, edge.kind, edge.to]);
    if (seenEdges.has(edgeKey)) addError(errors, 3, subject, "remove the duplicate edge");
    seenEdges.add(edgeKey);
    if (edge.from === edge.to) addError(errors, 3, subject, "remove the self edge");
    const [fromKind, toKinds] = EDGE_ENDPOINT_KINDS[edge.kind];
    if (nodesById.get(edge.from)?.kind !== fromKind) addError(errors, 3, subject, `set from to an existing ${fromKind} node`);
    if (!(toKinds as Node["kind"][]).includes(nodesById.get(edge.to)?.kind as Node["kind"])) addError(errors, 3, subject, `set to to an existing ${toKinds.join(" or ")} node`);
  }
  validateAcyclic(spec.edges, "dependsOn", errors);
  validateAcyclic(spec.edges, "blocks", errors);
  const deferredIds = new Set<string>(spec.edges.filter((edge) => edge.kind === "deferredBy").map((edge) => edge.from));
  const dependentsById = new Map<string, string[]>();
  for (const edge of spec.edges) {
    if (edge.kind !== "dependsOn") continue;
    const dependents = dependentsById.get(edge.to) ?? [];
    dependents.push(edge.from);
    dependentsById.set(edge.to, dependents);
  }
  const pendingDeferredIds: string[] = [...deferredIds];
  for (let index = 0; index < pendingDeferredIds.length; index++) {
    for (const dependentId of dependentsById.get(pendingDeferredIds[index] ?? "") ?? []) {
      if (deferredIds.has(dependentId)) continue;
      deferredIds.add(dependentId);
      pendingDeferredIds.push(dependentId);
      addError(errors, 5, `node ${dependentId}`, "add a deferredBy edge because its dependency is deferred");
    }
  }
  const resolvedRoot = path.isAbsolute(spec.repoRoot) ? resolveExistingDirectory(spec.repoRoot) : undefined;
  if (resolvedRoot === undefined) addError(errors, 6, "spec.repoRoot", "supply the absolute path of an existing repository directory");
  const units = spec.nodes.filter((node): node is Unit => node.kind === "unit");
  for (const unit of units) {
    const pathsOtherUnitsChange = units
      .filter((otherUnit) => otherUnit.id !== unit.id)
      .flatMap((otherUnit) => otherUnit.changes.map((changedPath) => path.resolve(spec.repoRoot, changedPath)));
    for (const field of ["reads", "changes"] as const) {
      for (const candidate of unit[field]) {
        const problem = listedPathProblem(spec.repoRoot, resolvedRoot, candidate, field === "reads", pathsOtherUnitsChange);
        if (problem !== undefined) addError(errors, 6, `node ${unit.id}`, problem);
      }
    }
  }
  validateChallengeStamp(spec, units, errors);
  if (spec.status !== "sketch") {
    for (const node of spec.nodes) {
      if (node.kind === "branch") addError(errors, 8, `node ${node.id}`, "settle and remove this branch before grilled, sliced, or challenged status");
    }
  }
  const isSliced = spec.status === "sliced" || spec.status === "challenged";
  if (isSliced && units.length === 0) addError(errors, 9, "spec.nodes", "add at least one unit for sliced or challenged status");
  const implementedIds = new Set(spec.edges.filter((edge) => edge.kind === "implements").map((edge) => edge.to));
  const implementingIds = new Set(spec.edges.filter((edge) => edge.kind === "implements").map((edge) => edge.from));
  const goal = spec.nodes.find((node): node is Goal => node.kind === "goal");
  const goalCriteria = goal?.criteria ?? [];
  if (spec.status === "sketch" && goal !== undefined && goal.upstream === undefined) addError(errors, 1, "node G1.upstream", "write the goal's upstream at sketch, as sketch.md step 4 says");
  if (spec.status === "sketch" && goal !== undefined && goal.problem === undefined) addError(errors, 1, "node G1.problem", "write the problem the goal answers at sketch, as sketch.md step 4 says");
  const isGoalMissingCriteria = isSliced && goal !== undefined && goalCriteria.length === 0;
  const needsUnitChecks = goal?.risk !== "low";
  if (isGoalMissingCriteria) addError(errors, 17, "node G1", "add criteria, 1 to 12 observable results; every unit serves one at sliced status");
  for (const unit of units) {
    if (!isSliced) continue;
    if (unit.changes.length === 0) addError(errors, 10, `node ${unit.id}`, "add at least one changes path");
    if (needsUnitChecks && unit.checks.length === 0 && unit.checksWaiver === undefined) {
      addError(errors, 14, `node ${unit.id}`, `add a check a reviewer can rerun, such as a committed script, or supply checksWaiver saying why no command proves this unit (goal risk is ${goal?.risk ?? "unset"})`);
    }
    for (const [checkIndex, check] of unit.checks.entries()) {
      const normalizedCommand = check.run.replace(/[\t\r\n]/g, " ");
      const shellCharacters = [...new Set(normalizedCommand.match(/[;&|<>$`'"\x00-\x1f\x7f-\x9f]/g) ?? [])];
      if (shellCharacters.length > 0) {
        addError(errors, 14, `node ${unit.id}.checks[${checkIndex}].run`, `supply one command without shell operators, quotes, or control characters (found ${JSON.stringify(shellCharacters.join(" "))}); move the pipeline into a committed script and run it, such as "run": "bash scripts/check-${unit.id.toLowerCase()}.sh"`);
      }
      if (REPO_GATE_COMMAND.test(normalizedCommand.trim())) {
        addError(errors, 14, `node ${unit.id}.checks[${checkIndex}].run`, `drop ${oneLine(check.run)}: build.md already runs the repo typecheck, lint and tests; name a check specific to the unit or none`);
      }
    }
    for (const changedPath of unit.changes) {
      if (!/[*?\[\]]/.test(changedPath)) continue;
      addError(errors, 15, `node ${unit.id}`, `replace changes path ${changedPath} with a literal path without wildcards`);
    }
    if (!implementingIds.has(unit.id)) addError(errors, 11, `node ${unit.id}`, "add an implements edge to a decision");
    if (!isGoalMissingCriteria && (unit.serves ?? []).length === 0) addError(errors, 17, `node ${unit.id}`, "add serves naming the goal criteria this unit makes true; a unit serving none is a horizontal layer, so fold it into the vertical slice that needs it");
  }
  validateCoverage(goal, units, isSliced, errors);
  for (const node of spec.nodes) {
    if (!isSliced) continue;
    if (node.kind === "design" && !implementedIds.has(node.id)) addError(errors, 12, `node ${node.id}`, "add an implements edge from the unit that builds this design");
    if (node.kind !== "decision" || node.isConstraint === true || implementedIds.has(node.id)) continue;
    addError(errors, 12, `node ${node.id}`, "add an implements edge from a unit or mark the decision isConstraint: true");
  }
  const goalRisk = goal?.risk;
  const nonTestChangedPaths = [...new Set(units.filter((unit) => !deferredIds.has(unit.id)).flatMap((unit) => unit.changes.map((changedPath) => changedPath.trim().replace(/\\/g, "/"))))].filter((changedPath) => !RISK_NEUTRAL_PATH.test(changedPath));
  if (isSliced && goalRisk === "low" && nonTestChangedPaths.length > 1) {
    addError(errors, 19, "node G1.risk", `set risk to medium or above: the units change ${nonTestChangedPaths.length} paths beyond tests, changelogs and lockfiles (${nonTestChangedPaths.join(", ")}), and grill.md step 4 rates behavior changed across files medium`);
  }
  const needsDesign = goalRisk !== "low";
  if (isSliced && needsDesign && !spec.nodes.some((node) => node.kind === "design")) {
    addError(errors, 18, "spec.nodes", `add design nodes from subskills/design.md; a spec settles its design before slicing unless its risk is low (risk is ${goalRisk ?? "unset"})`);
  }
  const hasMachine = spec.nodes.some((node) => node.kind === "design" && node.layer === "machine");
  const hasNoLifecycleDecision = spec.nodes.some((node) => node.kind === "decision" && node.lifecycle === "none");
  if (isSliced && needsDesign && !hasMachine && !hasNoLifecycleDecision) {
    addError(errors, 18, "spec.nodes", "add a design node with layer machine (states, transitions, at) for each lifecycle the feature adds or changes, or a decision with lifecycle: none saying why it adds or changes none");
  }
  const changesUi = isSliced && units.some((unit) => unit.changes.some((changedPath) => changesUiPath(spec.repoRoot, changedPath)));
  const hasMockupPages = spec.nodes.some((node) => node.kind === "design" && node.layer === "behavior" && node.mockups !== undefined);
  const hasNoMockupDecision = spec.nodes.some((node) => node.kind === "decision" && node.mockup === "none");
  if (isSliced && changesUi && !hasMockupPages && !hasNoMockupDecision) {
    addError(errors, 18, "spec.nodes", "add a behavior design with mockups listing the HTML pages shown in the Display pane, as subskills/design.md says, or a decision with mockup: none saying why this UI change has none");
  }
  for (const machine of spec.nodes) {
    if (!isSliced || machine.kind !== "design" || machine.layer !== "machine" || machine.at === undefined) continue;
    const ownerPath = path.posix.normalize(machine.at.trim().replace(/\\/g, "/"));
    const builderIds = spec.edges.filter((edge) => edge.kind === "implements" && edge.to === machine.id).map((edge) => edge.from);
    const isOwnerChanged = units.some((unit) => builderIds.includes(unit.id) && unit.changes.some((changedPath) => path.posix.normalize(changedPath.trim().replace(/\\/g, "/")) === ownerPath));
    if (!isOwnerChanged) addError(errors, 12, `node ${machine.id}`, `list ${machine.at} in the changes of a unit implementing this machine; the owner is the one module that writes it`);
  }
  if (resolvedRoot === undefined || errors.some((error) => error.startsWith("Rule 6:"))) return errors;
  validateReadDecisionsAgainstRepo(spec, errors);
  if (isSliced) {
    const resolvedChangedPathsById = new Map(units.map((unit) => [unit.id, unit.changes.map((candidate) => resolveExistingPath(path.resolve(spec.repoRoot, candidate)))]));
    const lexicalChangedPathsById = new Map(units.map((unit) => [unit.id, unit.changes.map((candidate) => path.resolve(spec.repoRoot, candidate.trim().replace(/\\/g, "/")))]));
    const reachableDependentsById = new Map<string, Set<string>>();
    for (const unit of units) {
      const reachableDependents = new Set<string>();
      const pendingIds: string[] = [unit.id];
      for (const pendingId of pendingIds) {
        for (const dependentId of dependentsById.get(pendingId) ?? []) {
          if (reachableDependents.has(dependentId)) continue;
          reachableDependents.add(dependentId);
          pendingIds.push(dependentId);
        }
      }
      reachableDependentsById.set(unit.id, reachableDependents);
    }
    const resolvedSharedRepoPathsByUnitPair = findSharedRepoPathsByUnitPair(resolvedRoot, resolvedChangedPathsById);
    const lexicalSharedRepoPathsByUnitPair = findSharedRepoPathsByUnitPair(spec.repoRoot, lexicalChangedPathsById);
    for (const [unitIndex, unit] of units.entries()) {
      for (const otherUnit of units.slice(unitIndex + 1)) {
        if (reachableDependentsById.get(unit.id)?.has(otherUnit.id) || reachableDependentsById.get(otherUnit.id)?.has(unit.id)) continue;
        const unitPair = unitPairKey(unit.id, otherUnit.id);
        const sharedRepoPath = resolvedSharedRepoPathsByUnitPair.get(unitPair) ?? lexicalSharedRepoPathsByUnitPair.get(unitPair);
        if (sharedRepoPath === undefined) continue;
        const [dependentUnit, dependencyUnit] = deferredIds.has(unit.id) && !deferredIds.has(otherUnit.id) ? [unit, otherUnit] : [otherUnit, unit];
        addError(errors, 16, `node ${unit.id}`, `add a direct or transitive dependsOn path in either direction with ${otherUnit.id} to order changes sharing ${sharedRepoPath}, such as the edge {"from":"${dependentUnit.id}","kind":"dependsOn","to":"${dependencyUnit.id}"}`);
      }
    }
    for (const unit of units) validateUnitReadingBudget(unit, spec.repoRoot, resolvedRoot, errors);
  }
  return errors;
}

function validateUnitReadingBudget(unit: Unit, repoRoot: string, resolvedRoot: string, errors: string[]): void {
  const changedPaths = unit.changes.map((candidate) => path.resolve(repoRoot, candidate));
  const splitPath = unit.splits === undefined ? undefined : path.resolve(repoRoot, unit.splits);
  const allReadPaths = unit.reads.map((candidate) => path.resolve(repoRoot, candidate));
  if (splitPath !== undefined && !isSplitWellFormed(splitPath, allReadPaths, changedPaths, `node ${unit.id}`, errors)) return;
  const readPaths = allReadPaths.filter((readPath) => readPath !== splitPath);
  const changedOnlyPaths = changedPaths.filter((changedPath) => fs.existsSync(changedPath) && !readPaths.some((readPath) => staysInside(readPath, changedPath)));
  const stopAboveBytes = unit.budgetWaiver !== undefined ? READING_BUDGET_BYTES : Number.POSITIVE_INFINITY;
  const visitedPaths = new Set<string>();
  const readMeasurement = measureReadingBytes(resolvedRoot, readPaths, stopAboveBytes, visitedPaths);
  const changedOnlyMeasurements = changedOnlyPaths.map((changedPath) => measureReadingBytes(resolvedRoot, [changedPath], stopAboveBytes, visitedPaths));
  const allMeasurements = [readMeasurement, ...changedOnlyMeasurements];
  const totalBytes = changedOnlyMeasurements.reduce((runningBytes, measurement) => runningBytes + Math.min(measurement.totalBytes, CHANGED_ONLY_PATH_CAP_BYTES), readMeasurement.totalBytes);
  const unmeasurablePaths = allMeasurements.flatMap((measurement) => measurement.unmeasurablePaths);
  if (unit.budgetWaiver !== undefined) {
    if (unmeasurablePaths.length === 0 && allMeasurements.every((measurement) => !measurement.hasUncountedPaths) && totalBytes <= READING_BUDGET_BYTES) addError(errors, 13, `node ${unit.id}`, `drop budgetWaiver: reads plus capped changes total ${totalBytes} bytes, within ${READING_BUDGET_BYTES} bytes`);
    return;
  }
  for (const unmeasurablePath of unmeasurablePaths) addError(errors, 13, `node ${unit.id}`, `path ${unmeasurablePath} cannot be measured; narrow reads and changes to readable paths or supply budgetWaiver`);
  if (totalBytes > READING_BUDGET_BYTES) addError(errors, 13, `node ${unit.id}`, `reads plus capped changes total ${totalBytes} bytes above ${READING_BUDGET_BYTES} bytes; narrow the paths or supply budgetWaiver`);
}
