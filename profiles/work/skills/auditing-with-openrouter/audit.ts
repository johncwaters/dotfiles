import { randomBytes } from "node:crypto";
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, cpSync, createWriteStream, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { createServer as createSocketServer, type AddressInfo, type Server } from "node:net";
import { homedir, userInfo } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const skillDirectory = dirname(fileURLToPath(import.meta.url));
const defaultModel = "deepseek/deepseek-v4.1-flash-1017";
const defaultEndpointUrl = "https://openrouter.ai/api/v1/chat/completions";
const keychainService = "openrouter-api-key";
const blindFindingFieldNames = ["title", "summary", "description", "details", "locations", "reproduction", "code", "cwe", "component", "endpoint"];
const severityOrder = ["info", "low", "medium", "high", "critical"];
const jobNames = ["threat-model", "poc-build", "poc-verify", "chain-search"];
const testedOpencodeVersionPrefix = "1.19.";
const loopbackPortsPerJob = 4;
const proofOutputNames = ["build-run.txt", "verify-run.txt", "verify.json", "verify-edits.diff"];
const opencodeEnvironmentNames = ["PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TMPDIR"];
const unbilledUsage: Usage = { prompt_tokens: 0, completion_tokens: 0, cost: 0 };
const rubricStepNames = ["rate", "rate-with-proof", ...jobNames];
const usageText = `usage:
  audit.ts rate <finding.json|finding.md> [--file <path>[:<start>-<end>]]... [--poc-output <path>] [--votes <n>]
  audit.ts job <threat-model|poc-build|poc-verify|chain-search> --target <repo path> --audit-dir <dir> [--finding <file>] [--poc-dir <dir>]
  common flags: --rubric-config <file> --model <id> --budget-usd <n> --max-price-prompt <usd per 1M> --max-price-completion <usd per 1M> --output-cap <tokens>`;

type RouteOptions = {
  model: string;
  maxPricePromptUsdPerMillion: number;
  maxPriceCompletionUsdPerMillion: number;
  outputCapTokens: number;
  budgetUsd: number;
  endpointUrl: string;
};

type Usage = { prompt_tokens?: number; completion_tokens?: number; cost?: number };
type JsonObject = Record<string, unknown>;

class UsageError extends Error {}
class BudgetExceeded extends Error {}

const isJsonObject = (value: unknown): value is JsonObject => !!value && typeof value === "object" && !Array.isArray(value);

function forceRouting(body: JsonObject, route: RouteOptions): JsonObject {
  const routedBody: JsonObject = { ...body };
  delete routedBody.models;
  delete routedBody.route;
  delete routedBody.max_completion_tokens;
  delete routedBody.plugins;
  delete routedBody.transforms;
  routedBody.model = route.model;
  routedBody.provider = {
    data_collection: "deny",
    max_price: { prompt: route.maxPricePromptUsdPerMillion, completion: route.maxPriceCompletionUsdPerMillion },
  };
  routedBody.usage = { include: true };
  const askedTokens = typeof body.max_tokens === "number" ? body.max_tokens : route.outputCapTokens;
  routedBody.max_tokens = Math.max(1, Math.min(Math.trunc(askedTokens), route.outputCapTokens));
  if (routedBody.stream) {
    routedBody.stream_options = { ...(isJsonObject(body.stream_options) ? body.stream_options : {}), include_usage: true };
  }
  return routedBody;
}

class SpendLedger {
  spentUsd = 0;
  reservedUsd = 0;
  promptTokens = 0;
  completionTokens = 0;
  calls = 0;
  hasEstimatedCost = false;
  readonly route: RouteOptions;

  constructor(route: RouteOptions) {
    this.route = route;
  }

  worstCaseUsd(bodyBytes: number): number {
    return (bodyBytes * this.route.maxPricePromptUsdPerMillion + this.route.outputCapTokens * this.route.maxPriceCompletionUsdPerMillion) / 1e6;
  }

  refuseUnlessCovered(bodyBytes: number, callCount: number): void {
    const worstCaseUsd = this.worstCaseUsd(bodyBytes) * callCount;
    if (this.spentUsd + this.reservedUsd + worstCaseUsd <= this.route.budgetUsd) return;
    throw new BudgetExceeded(`budget: ${callCount} calls needing up to $${worstCaseUsd.toFixed(4)} would pass the $${this.route.budgetUsd} budget; raise --budget-usd or lower --votes. Nothing was sent.`);
  }

  reserve(bodyBytes: number): number {
    const worstCaseUsd = this.worstCaseUsd(bodyBytes);
    if (this.spentUsd + this.reservedUsd + worstCaseUsd > this.route.budgetUsd) {
      throw new BudgetExceeded(
        `budget: a call needing up to $${worstCaseUsd.toFixed(4)} would pass the $${this.route.budgetUsd} budget ($${this.spentUsd.toFixed(4)} spent); raise --budget-usd to continue`,
      );
    }
    this.reservedUsd += worstCaseUsd;
    return worstCaseUsd;
  }

  settle(reservationUsd: number, callUsage: Usage | undefined): void {
    this.reservedUsd -= reservationUsd;
    this.calls += 1;
    if (!callUsage) {
      this.spentUsd += reservationUsd;
      this.hasEstimatedCost = true;
      return;
    }
    const promptTokens = callUsage.prompt_tokens ?? 0;
    const completionTokens = callUsage.completion_tokens ?? 0;
    this.promptTokens += promptTokens;
    this.completionTokens += completionTokens;
    if (typeof callUsage.cost === "number") {
      this.spentUsd += callUsage.cost;
      return;
    }
    this.hasEstimatedCost = true;
    this.spentUsd += (promptTokens * this.route.maxPricePromptUsdPerMillion + completionTokens * this.route.maxPriceCompletionUsdPerMillion) / 1e6;
  }

  summary(): string {
    const estimateMark = this.hasEstimatedCost ? " (upper-bound estimate)" : "";
    return `spend: $${this.spentUsd.toFixed(4)}${estimateMark} over ${this.calls} call${this.calls === 1 ? "" : "s"} (prompt ${this.promptTokens} tok, completion ${this.completionTokens} tok), model ${this.route.model}, budget $${this.route.budgetUsd}`;
  }
}

async function callChat(body: JsonObject, ledger: SpendLedger, apiKey: string): Promise<JsonObject> {
  const routedBody = JSON.stringify(forceRouting({ ...body, stream: false }, ledger.route));
  const reservationUsd = ledger.reserve(Buffer.byteLength(routedBody));
  let callUsage: Usage | undefined;
  try {
    const response = await fetch(ledger.route.endpointUrl, {
      method: "POST",
      headers: { authorization: `Bearer ${apiKey}`, "content-type": "application/json" },
      body: routedBody,
    }).catch((error: unknown) => {
      callUsage = unbilledUsage;
      throw error;
    });
    const responseText = await response.text();
    if (!response.ok) {
      callUsage = unbilledUsage;
      throw new Error(`OpenRouter answered ${response.status}: ${responseText.slice(0, 500)}`);
    }
    const answer = JSON.parse(responseText) as JsonObject;
    callUsage = isJsonObject(answer.usage) ? (answer.usage as Usage) : undefined;
    return answer;
  } finally {
    ledger.settle(reservationUsd, callUsage);
  }
}

function readRequestBody(request: IncomingMessage): Promise<string> {
  return new Promise((resolveBody, rejectBody) => {
    const chunks: Buffer[] = [];
    request.on("data", (chunk: Buffer) => chunks.push(chunk));
    request.on("end", () => resolveBody(Buffer.concat(chunks).toString("utf8")));
    request.on("error", rejectBody);
  });
}

function findUsageInStream(streamText: string): Usage | undefined {
  const usageEvents = streamText
    .split("\n")
    .filter((line) => line.startsWith("data:") && line.includes('"usage"'))
    .map((line) => {
      try {
        return JSON.parse(line.slice(5)) as JsonObject;
      } catch {
        return undefined;
      }
    })
    .filter((event) => isJsonObject(event?.usage));
  return usageEvents.at(-1)?.usage as Usage | undefined;
}

function refuseRequest(response: ServerResponse, status: number, message: string): void {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify({ error: { message, code: status } }));
}

async function relayChatRequest(request: IncomingMessage, response: ServerResponse, ledger: SpendLedger, apiKey: string, onBudgetRefusal: (message: string) => void): Promise<void> {
  let requestBody: unknown;
  try {
    requestBody = JSON.parse(await readRequestBody(request));
  } catch {
    refuseRequest(response, 400, "body is not JSON");
    return;
  }
  if (!isJsonObject(requestBody)) {
    refuseRequest(response, 400, "body is not a JSON object");
    return;
  }
  const routedBody = JSON.stringify(forceRouting(requestBody, ledger.route));
  let reservationUsd: number;
  try {
    reservationUsd = ledger.reserve(Buffer.byteLength(routedBody));
  } catch (error) {
    onBudgetRefusal((error as Error).message);
    refuseRequest(response, 402, (error as Error).message);
    return;
  }
  let relayedText = "";
  let callUsage: Usage | undefined;
  try {
    const upstream = await fetch(ledger.route.endpointUrl, {
      method: "POST",
      headers: { authorization: `Bearer ${apiKey}`, "content-type": "application/json" },
      body: routedBody,
    });
    if (!upstream.ok) callUsage = unbilledUsage;
    const contentType = upstream.headers.get("content-type") ?? "application/json";
    response.writeHead(upstream.status, { "content-type": contentType });
    const decoder = new TextDecoder();
    for await (const chunk of upstream.body ?? []) {
      relayedText += decoder.decode(chunk as Uint8Array, { stream: true });
      response.write(chunk);
    }
    response.end();
    if (contentType.includes("event-stream")) {
      callUsage = findUsageInStream(relayedText) ?? callUsage;
      return;
    }
    const answer = JSON.parse(relayedText) as JsonObject;
    callUsage = isJsonObject(answer.usage) ? (answer.usage as Usage) : callUsage;
  } catch (error) {
    if (!response.headersSent) callUsage = unbilledUsage;
    if (!response.headersSent) refuseRequest(response, 502, `upstream failed: ${(error as Error).message}`);
    if (!response.writableEnded) response.end();
  } finally {
    ledger.settle(reservationUsd, callUsage);
  }
}

type RunningProxy = { baseUrl: string; token: string; close(): Promise<void> };

async function startProxy(ledger: SpendLedger, apiKey: string, onBudgetRefusal: (message: string) => void): Promise<RunningProxy> {
  const token = randomBytes(24).toString("hex");
  const server = createServer((request, response) => {
    if (request.headers.authorization !== `Bearer ${token}`) {
      refuseRequest(response, 401, "missing or wrong proxy token");
      return;
    }
    if (request.method !== "POST" || !request.url?.endsWith("/chat/completions")) {
      refuseRequest(response, 404, "only POST /v1/chat/completions is relayed");
      return;
    }
    relayChatRequest(request, response, ledger, apiKey, onBudgetRefusal).catch((error: Error) => {
      if (!response.headersSent) refuseRequest(response, 500, error.message);
    });
  });
  await new Promise<void>((resolveListen) => server.listen(0, "127.0.0.1", resolveListen));
  const { port } = server.address() as AddressInfo;
  return {
    baseUrl: `http://127.0.0.1:${port}/v1`,
    token,
    close: () => new Promise<void>((resolveClose) => server.close(() => resolveClose())),
  };
}

type RubricConfig = { repository: string; ref: string; files: Record<string, string[]> };

function findRubricConfigPath(flagValue: string | undefined): string | undefined {
  const configuredPath = flagValue ?? process.env.AUDIT_RUBRIC_CONFIG;
  if (configuredPath) return configuredPath;
  const defaultConfigPath = join(homedir(), ".config", "openrouter-audit", "rubric.json");
  return existsSync(defaultConfigPath) ? defaultConfigPath : undefined;
}

function readRubricConfig(flagValue: string | undefined): RubricConfig | undefined {
  const configPath = findRubricConfigPath(flagValue);
  if (!configPath) {
    process.stderr.write("audit.ts: no rubric config (--rubric-config, AUDIT_RUBRIC_CONFIG or ~/.config/openrouter-audit/rubric.json); running on this skill's own prompts only\n");
    return undefined;
  }
  const config = JSON.parse(readFileSync(configPath, "utf8")) as Partial<RubricConfig>;
  const isSafePath = (path: unknown) => typeof path === "string" && /^[\w./-]+$/.test(path) && !path.split("/").includes("..");
  const hasValidFiles = isJsonObject(config.files) && Object.entries(config.files).every(([stepName, paths]) => rubricStepNames.includes(stepName) && Array.isArray(paths) && paths.every(isSafePath));
  if (!/^[\w.-]+\/[\w.-]+$/.test(config.repository ?? "") || !/^[0-9a-f]{40}$/.test(config.ref ?? "") || !hasValidFiles) {
    throw new UsageError(`${configPath} needs {"repository": "<owner>/<name>", "ref": "<40-hex commit>", "files": {<${rubricStepNames.join("|")}>: [<paths>]}}`);
  }
  return config as RubricConfig;
}

function fetchRubricTexts(config: RubricConfig | undefined, stepNames: string[]): string[] {
  if (!config) return [];
  return stepNames.flatMap((stepName) => config.files[stepName] ?? []).map((pathInRepository) => {
    const ghProcess = spawnSync(
      "gh",
      ["api", `repos/${config.repository}/contents/${pathInRepository}?ref=${config.ref}`, "-H", "Accept: application/vnd.github.raw"],
      { encoding: "utf8" },
    );
    if (ghProcess.error || ghProcess.status !== 0) {
      throw new Error(`could not fetch rubric file ${pathInRepository} with gh: ${(ghProcess.stderr || ghProcess.error?.message || "").trim()}`);
    }
    return `<<<RUBRIC ${pathInRepository}\n${ghProcess.stdout}\nRUBRIC>>>`;
  });
}

function resolveApiKey(): string | undefined {
  if (process.env.OPENROUTER_API_KEY) return process.env.OPENROUTER_API_KEY;
  const keychainProcess = spawnSync("security", ["find-generic-password", "-a", userInfo().username, "-s", keychainService, "-w"], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
  });
  if (keychainProcess.error || keychainProcess.status !== 0) return undefined;
  return keychainProcess.stdout.trim() || undefined;
}

function readPrompt(name: string): string {
  return readFileSync(join(skillDirectory, "prompts", name), "utf8");
}

function readFindingWithoutClaim(findingPath: string): string {
  const findingText = readFileSync(findingPath, "utf8");
  if (!findingPath.endsWith(".json")) {
    process.stderr.write("audit.ts: a non-JSON finding is sent as written; remove any severity or rating from it first\n");
    return findingText;
  }
  const finding = JSON.parse(findingText) as unknown;
  if (!isJsonObject(finding)) throw new UsageError(`${findingPath} is not a JSON object`);
  const blindFinding = Object.fromEntries(blindFindingFieldNames.filter((fieldName) => fieldName in finding).map((fieldName) => [fieldName, finding[fieldName]]));
  const droppedFieldNames = Object.keys(finding).filter((fieldName) => !blindFindingFieldNames.includes(fieldName));
  if (droppedFieldNames.length) process.stderr.write(`audit.ts: kept out of the blind vote: ${droppedFieldNames.join(", ")}\n`);
  return JSON.stringify(blindFinding, null, 2);
}

function readCodeExcerpt(fileArgument: string): string {
  const rangeMatch = /^(.*):(\d+)-(\d+)$/.exec(fileArgument);
  const filePath = rangeMatch ? rangeMatch[1] : fileArgument;
  const fileLines = readFileSync(filePath, "utf8").split("\n");
  const firstLine = rangeMatch ? Number(rangeMatch[2]) : 1;
  const lastLine = rangeMatch ? Number(rangeMatch[3]) : fileLines.length;
  const numberedLines = fileLines.slice(firstLine - 1, lastLine).map((line, index) => `${firstLine + index}\t${line}`);
  return `### ${filePath}:${firstLine}-${lastLine}\n\`\`\`\n${numberedLines.join("\n")}\n\`\`\``;
}

function readCountFlag(flagValue: string | undefined, fallback: number, flagName: string): number {
  const count = readNumberFlag(flagValue, fallback, flagName);
  if (!Number.isInteger(count)) throw new UsageError(`--${flagName} must be a positive whole number`);
  return count;
}

function readNumberFlag(flagValue: string | undefined, fallback: number, flagName: string): number {
  if (flagValue === undefined) return fallback;
  const parsedNumber = Number(flagValue);
  if (!Number.isFinite(parsedNumber) || parsedNumber <= 0) throw new UsageError(`--${flagName} must be a positive number`);
  return parsedNumber;
}

const commonFlags = {
  "rubric-config": { type: "string" },
  model: { type: "string" },
  "budget-usd": { type: "string" },
  "max-price-prompt": { type: "string" },
  "max-price-completion": { type: "string" },
  "output-cap": { type: "string" },
} as const;

function readRoute(flags: Record<string, string | string[] | boolean | undefined>, defaultBudgetUsd: number, defaultOutputCapTokens: number): RouteOptions {
  return {
    model: (flags.model as string | undefined) ?? defaultModel,
    budgetUsd: readNumberFlag(flags["budget-usd"] as string | undefined, defaultBudgetUsd, "budget-usd"),
    maxPricePromptUsdPerMillion: readNumberFlag(flags["max-price-prompt"] as string | undefined, 0.3, "max-price-prompt"),
    maxPriceCompletionUsdPerMillion: readNumberFlag(flags["max-price-completion"] as string | undefined, 1.2, "max-price-completion"),
    outputCapTokens: Math.trunc(readNumberFlag(flags["output-cap"] as string | undefined, defaultOutputCapTokens, "output-cap")),
    endpointUrl: process.env.OPENROUTER_CHAT_URL ?? defaultEndpointUrl,
  };
}

type ChatChoice = { message?: { content?: string }; finish_reason?: string; error?: { message?: string; code?: number } };

function parseRating(answer: JsonObject): JsonObject {
  const [choice] = (answer.choices ?? []) as ChatChoice[];
  if (choice?.error) throw new Error(`the provider failed mid-answer (transient, worth a rerun): ${choice.error.message ?? JSON.stringify(choice.error)}`);
  if (choice?.finish_reason === "length") throw new Error("the answer hit the output cap before the rating; raise --output-cap");
  const content = choice?.message?.content ?? "";
  const jsonStart = content.indexOf("{");
  const jsonEnd = content.lastIndexOf("}");
  if (jsonStart < 0 || jsonEnd < jsonStart) throw new Error(`the model answered without a JSON rating: ${content.slice(0, 300)}`);
  const rating = JSON.parse(content.slice(jsonStart, jsonEnd + 1)) as JsonObject;
  const hasEveryField = ["impact_class", "access", "evidence"].every((fieldName) => typeof rating[fieldName] === "string" && rating[fieldName] !== "");
  if (!severityOrder.includes(rating.severity as string) || !hasEveryField) throw new Error(`the model's rating is incomplete or off the rubric: ${content.slice(0, 300)}`);
  return rating;
}

function pickMedianRating(ratings: JsonObject[]): JsonObject {
  const ratingsBySeverity = [...ratings].sort((first, second) => severityOrder.indexOf(first.severity as string) - severityOrder.indexOf(second.severity as string));
  return ratingsBySeverity[Math.floor((ratingsBySeverity.length - 1) / 2)];
}

async function rateFinding(commandArguments: string[], apiKey: string, ledgerHolder: { ledger?: SpendLedger }): Promise<number> {
  const { values: flags, positionals } = parseArgs({
    args: commandArguments,
    allowPositionals: true,
    options: { ...commonFlags, file: { type: "string", multiple: true }, "poc-output": { type: "string" }, votes: { type: "string" } },
  });
  const voteCount = readCountFlag(flags.votes, 3, "votes");
  if (positionals.length !== 1) throw new UsageError("rate takes exactly one finding file");
  const route = readRoute(flags, 0.25, 65536);
  const findingText = readFindingWithoutClaim(positionals[0]);
  const codeExcerpts = (flags.file ?? []).map(readCodeExcerpt);
  const pocOutputPath = flags["poc-output"];
  const pocOutput = pocOutputPath ? readFileSync(pocOutputPath, "utf8") : undefined;
  const rubricConfig = readRubricConfig(flags["rubric-config"]);
  const rubricTexts = fetchRubricTexts(rubricConfig, pocOutput ? ["rate", "rate-with-proof"] : ["rate"]);
  const systemPrompt = [readPrompt("safety.md"), readPrompt("rate.md"), ...rubricTexts].join("\n\n");
  const userPrompt = [
    `## Finding\n${findingText}`,
    ...(codeExcerpts.length ? [`## Code excerpts\n${codeExcerpts.join("\n\n")}`] : []),
    ...(pocOutput ? [`## Output of an independent run of the proof\n\`\`\`\n${pocOutput}\n\`\`\``] : []),
  ].join("\n\n");
  const ledger = new SpendLedger(route);
  ledgerHolder.ledger = ledger;
  const ratingRequest = {
    messages: [
      { role: "system", content: systemPrompt },
      { role: "user", content: userPrompt },
    ],
    response_format: { type: "json_object" },
    reasoning_effort: "high",
  };
  ledger.refuseUnlessCovered(Buffer.byteLength(JSON.stringify(forceRouting({ ...ratingRequest, stream: false }, route))), voteCount);
  const ratings: JsonObject[] = [];
  for (let voteIndex = 0; voteIndex < voteCount; voteIndex++) ratings.push(parseRating(await callChat(ratingRequest, ledger, apiKey)));
  const rating = pickMedianRating(ratings);
  const voteList = ratings.map((vote) => vote.severity).join(", ");
  process.stdout.write(`severity: ${rating.severity} (votes: ${voteList})  impact_class: ${rating.impact_class}  access: ${rating.access}\nevidence: ${rating.evidence}\n`);
  return 0;
}

function requireDirectory(directoryPath: string | undefined, flagName: string): string {
  if (!directoryPath) throw new UsageError(`--${flagName} is required`);
  const absolutePath = resolve(directoryPath);
  if (!existsSync(absolutePath) || !statSync(absolutePath).isDirectory()) throw new UsageError(`--${flagName} ${directoryPath} is not a directory`);
  return realpathSync(absolutePath);
}

function writeOpencodeConfig(runDirectory: string, route: RouteOptions, proxy: RunningProxy, workDirectories: string[]): string {
  const configPath = join(runDirectory, "opencode.json");
  const config = {
    $schema: "https://opencode.ai/config.json",
    model: `auditor/${route.model}`,
    small_model: `auditor/${route.model}`,
    autoupdate: false,
    share: "disabled",
    provider: {
      auditor: {
        name: "OpenRouter through audit.ts",
        npm: "@ai-sdk/openai-compatible",
        options: { baseURL: proxy.baseUrl, apiKey: proxy.token, timeout: 600000 },
        models: { [route.model]: { name: route.model, limit: { context: 1048576, output: route.outputCapTokens } } },
      },
    },
    permission: {
      edit: "allow",
      bash: "allow",
      webfetch: "deny",
      external_directory: Object.fromEntries([["*", "deny"], ...workDirectories.flatMap((directory) => [[directory, "allow"], [`${directory}/*`, "allow"]])]),
    },
  };
  writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`);
  return configPath;
}

const quoteForSandbox = (path: string) => JSON.stringify(path);

function allocateLoopbackPorts(count: number): Promise<number[]> {
  const listenOnFreePort = () =>
    new Promise<Server>((resolveListen, rejectListen) => {
      const server = createSocketServer();
      server.once("error", rejectListen);
      server.listen(0, "127.0.0.1", () => resolveListen(server));
    });
  return Promise.all(Array.from({ length: count }, listenOnFreePort)).then((servers) => {
    const ports = servers.map((server) => (server.address() as AddressInfo).port);
    return Promise.all(servers.map((server) => new Promise<void>((resolveClose) => server.close(() => resolveClose())))).then(() => ports);
  });
}

type SandboxPaths = { runDirectory: string; runsRoot: string; ownRunDirectoryNames: string[]; deniedDirectories: string[]; readOnlyPaths: string[] };

function writeSandboxProfile({ runDirectory, runsRoot, ownRunDirectoryNames, deniedDirectories, readOnlyPaths }: SandboxPaths, proxyPort: string, loopbackPorts: number[]): string {
  const profilePath = join(runDirectory, "sandbox.sb");
  const ownRunPaths = ownRunDirectoryNames.map((name) => `(subpath ${quoteForSandbox(join(runDirectory, name))})`).join(" ");
  const profile = [
    "(version 1)",
    "(allow default)",
    "(deny network-outbound)",
    ...[proxyPort, ...loopbackPorts].map((port) => `(allow network-outbound (remote ip "localhost:${port}"))`),
    '(deny mach-lookup (global-name "com.apple.mDNSResponder") (global-name "com.apple.mDNSResponderHelper") (global-name "com.apple.dnssd.service"))',
    '(deny mach-lookup (global-name "com.apple.SecurityServer") (global-name "com.apple.securityd") (global-name "com.apple.security.agent"))',
    ...[runsRoot, ...deniedDirectories].map((directory) => `(deny file-read* file-write* (subpath ${quoteForSandbox(directory)}))`),
    `(allow file-read* file-write* ${ownRunPaths})`,
    `(allow file-read* (literal ${quoteForSandbox(join(runDirectory, "opencode.json"))}) (literal ${quoteForSandbox(runsRoot)}) (literal ${quoteForSandbox(runDirectory)}))`,
    ...readOnlyPaths.map((path) => `(deny file-write* (literal ${quoteForSandbox(path)}))`),
  ].join("\n");
  writeFileSync(profilePath, `${profile}\n`);
  return profilePath;
}

function isProofSource(pocDirectory: string, sourcePath: string): boolean {
  const pathInProof = relative(pocDirectory, sourcePath);
  return !proofOutputNames.includes(pathInProof) && pathInProof.split(sep)[0] !== "run";
}

function listProofEntries(proofDirectory: string): string[] {
  return (readdirSync(proofDirectory, { recursive: true }) as string[]).filter((pathInProof) => isProofSource(proofDirectory, join(proofDirectory, pathInProof))).sort();
}

const isRegularFile = (path: string) => existsSync(path) && lstatSync(path).isFile();

function readJsonObject(path: string): JsonObject {
  try {
    const parsed = JSON.parse(readFileSync(path, "utf8")) as unknown;
    return isJsonObject(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function findProofEdits(pocDirectory: string, proofCopyDirectory: string): string[] {
  const originalFiles = listProofEntries(pocDirectory).filter((pathInProof) => isRegularFile(join(pocDirectory, pathInProof)));
  const changedFiles = originalFiles.filter((pathInProof) => {
    const copiedPath = join(proofCopyDirectory, pathInProof);
    return !isRegularFile(copiedPath) || !readFileSync(copiedPath).equals(readFileSync(join(pocDirectory, pathInProof)));
  });
  const originalEntries = new Set(listProofEntries(pocDirectory));
  const addedEntries = listProofEntries(proofCopyDirectory).filter((pathInProof) => !originalEntries.has(pathInProof));
  const irregularOutputs = ["verify-run.txt", "verify.json"].filter((outputName) => existsSync(join(proofCopyDirectory, outputName)) && !isRegularFile(join(proofCopyDirectory, outputName)));
  return [...changedFiles, ...addedEntries, ...irregularOutputs];
}

function describeEdit(pocDirectory: string, proofCopyDirectory: string, pathInProof: string): string {
  const originalPath = join(pocDirectory, pathInProof);
  const copiedPath = join(proofCopyDirectory, pathInProof);
  if (!isRegularFile(copiedPath)) return `${pathInProof} was deleted or replaced by something other than a regular file\n`;
  return spawnSync("diff", ["-u", isRegularFile(originalPath) ? originalPath : "/dev/null", copiedPath], { encoding: "utf8" }).stdout;
}

function recordVerifyResults(pocDirectory: string, proofCopyDirectory: string): void {
  const editedFiles = findProofEdits(pocDirectory, proofCopyDirectory);
  const editsPath = join(pocDirectory, "verify-edits.diff");
  for (const outputName of ["verify-run.txt", "verify.json", "verify-edits.diff"]) rmSync(join(pocDirectory, outputName), { force: true });
  for (const outputName of ["verify-run.txt", "verify.json"]) {
    if (isRegularFile(join(proofCopyDirectory, outputName))) copyFileSync(join(proofCopyDirectory, outputName), join(pocDirectory, outputName));
  }
  if (!editedFiles.length) return;
  writeFileSync(editsPath, editedFiles.map((pathInProof) => describeEdit(pocDirectory, proofCopyDirectory, pathInProof)).join(""));
  const verifyPath = join(pocDirectory, "verify.json");
  writeFileSync(verifyPath, `${JSON.stringify({ ...readJsonObject(verifyPath), result: "inconclusive", edited_files: editedFiles }, null, 2)}\n`);
}

function signalProcessGroup(processGroupId: number | undefined, signal: NodeJS.Signals): void {
  if (!processGroupId) return;
  try {
    process.kill(-processGroupId, signal);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ESRCH") throw error;
  }
}

async function runJob(commandArguments: string[], apiKey: string, ledgerHolder: { ledger?: SpendLedger }): Promise<number> {
  const { values: flags, positionals } = parseArgs({
    args: commandArguments,
    allowPositionals: true,
    options: { ...commonFlags, target: { type: "string" }, "audit-dir": { type: "string" }, finding: { type: "string" }, "poc-dir": { type: "string" } },
  });
  if (process.env.OPENROUTER_API_KEY) {
    throw new UsageError(`job reads the key from the login Keychain item ${keychainService} only: any process of yours, the sandboxed agent included, can read an environment variable of audit.ts or its parents, so unset OPENROUTER_API_KEY`);
  }
  const [jobName] = positionals;
  if (positionals.length !== 1 || !jobNames.includes(jobName)) throw new UsageError(`job takes one of ${jobNames.join(", ")}`);
  if (jobName === "poc-build" && !flags.finding) throw new UsageError("poc-build needs --finding");
  if (jobName === "poc-verify" && !flags["poc-dir"]) throw new UsageError("poc-verify needs --poc-dir");
  if (jobName === "poc-verify" && flags.finding) throw new UsageError("poc-verify takes no --finding: the verifier works from the proof alone");
  const targetDirectory = requireDirectory(flags.target, "target");
  if (!flags["audit-dir"]) throw new UsageError("--audit-dir is required");
  mkdirSync(resolve(flags["audit-dir"]), { recursive: true });
  const auditDirectory = realpathSync(resolve(flags["audit-dir"]));
  const pocDirectory = flags["poc-dir"] ? requireDirectory(flags["poc-dir"], "poc-dir") : undefined;
  if (spawnSync("sandbox-exec", ["-p", "(version 1)(allow default)", "/usr/bin/true"], { stdio: "ignore" }).status !== 0) {
    throw new UsageError("sandbox-exec is unavailable; job mode runs only on macOS, inside a sandbox that keeps the agent off the Keychain and the internet");
  }
  const findingPath = flags.finding ? resolve(flags.finding) : undefined;
  const opencodeVersion = spawnSync("opencode", ["--version"], { encoding: "utf8" });
  if (opencodeVersion.status !== 0) throw new UsageError("opencode is not on PATH; converge the work profile's packages topic, which installs opencode-ai");
  if (!opencodeVersion.stdout.trim().startsWith(testedOpencodeVersionPrefix)) {
    throw new UsageError(`opencode ${opencodeVersion.stdout.trim()} is untested here; audit.ts writes the ${testedOpencodeVersionPrefix}x config and flags, so install that (npm i -g opencode-ai@${testedOpencodeVersionPrefix}6) or update audit.ts`);
  }
  const route = readRoute(flags, 2, 32768);
  const loopbackPorts = await allocateLoopbackPorts(loopbackPortsPerJob);
  const runsRoot = `${auditDirectory}.runs`;
  mkdirSync(runsRoot, { recursive: true });
  const runDirectory = mkdtempSync(join(runsRoot, `${new Date().toISOString().replace(/[:.]/g, "-")}-${jobName}-`));
  const proofCopyDirectory = jobName === "poc-verify" && pocDirectory ? join(runDirectory, "proof") : undefined;
  if (proofCopyDirectory && pocDirectory) cpSync(pocDirectory, proofCopyDirectory, { recursive: true, filter: (sourcePath) => isProofSource(pocDirectory, sourcePath) });
  const workDirectory = proofCopyDirectory ?? auditDirectory;
  const inputLines = [
    `- target repository: ${targetDirectory}`,
    ...(proofCopyDirectory ? [`- proof directory: ${proofCopyDirectory}`] : [`- audit directory: ${auditDirectory}`]),
    ...(findingPath ? [`- finding: ${findingPath}\n\n\`\`\`\n${readFileSync(findingPath, "utf8")}\n\`\`\``] : []),
    ...(pocDirectory && !proofCopyDirectory ? [`- proof directory: ${pocDirectory}`] : []),
    `- loopback ports open to this job, also in $AUDIT_LOOPBACK_PORTS: ${loopbackPorts.join(",")}`,
  ];
  const prompt = [
    readPrompt("safety.md"),
    readPrompt(`jobs/${jobName}.md`),
    readPrompt("jobs/common.md"),
    `## Inputs\n${inputLines.join("\n")}`,
    ...fetchRubricTexts(readRubricConfig(flags["rubric-config"]), [jobName]),
  ].join("\n\n");
  writeFileSync(join(runDirectory, "prompt.md"), prompt);
  const ledger = new SpendLedger(route);
  ledgerHolder.ledger = ledger;
  let budgetRefusal: string | undefined;
  let stopOpencode = () => {};
  const proxy = await startProxy(ledger, apiKey, (message) => {
    budgetRefusal = message;
    stopOpencode();
  });
  try {
    const opencodeEnvironment = {
      ...Object.fromEntries(opencodeEnvironmentNames.filter((name) => process.env[name] !== undefined).map((name) => [name, process.env[name]])),
      OPENCODE_CONFIG: writeOpencodeConfig(runDirectory, route, proxy, proofCopyDirectory ? [proofCopyDirectory, targetDirectory] : [auditDirectory, targetDirectory, ...(pocDirectory ? [pocDirectory] : [])]),
      XDG_DATA_HOME: join(runDirectory, "opencode-data"),
      XDG_STATE_HOME: join(runDirectory, "opencode-state"),
      PWD: workDirectory,
      AUDIT_LOOPBACK_PORTS: loopbackPorts.join(","),
      OPENCODE_DISABLE_EXTERNAL_SKILLS: "1",
      OPENCODE_DISABLE_CLAUDE_CODE: "1",
    };
    const transcript = createWriteStream(join(runDirectory, "transcript.txt"));
    const sandboxProfilePath = writeSandboxProfile(
      {
        runDirectory,
        runsRoot,
        ownRunDirectoryNames: ["opencode-data", "opencode-state", ...(proofCopyDirectory ? ["proof"] : [])],
        deniedDirectories: proofCopyDirectory && pocDirectory ? [auditDirectory, pocDirectory] : [],
        readOnlyPaths: proofCopyDirectory ? [proofCopyDirectory, ...listProofEntries(proofCopyDirectory).map((pathInProof) => join(proofCopyDirectory, pathInProof))] : [],
      },
      new URL(proxy.baseUrl).port,
      loopbackPorts,
    );
    const opencode = spawn("sandbox-exec", ["-f", sandboxProfilePath, "opencode", "run", "--pure", "--dir", workDirectory, "--model", `auditor/${route.model}`, prompt], {
      cwd: workDirectory,
      env: opencodeEnvironment,
      stdio: ["ignore", "pipe", "pipe"],
      detached: true,
    });
    stopOpencode = () => signalProcessGroup(opencode.pid, "SIGTERM");
    process.once("SIGINT", stopOpencode);
    for (const output of [opencode.stdout, opencode.stderr]) {
      output.on("data", (chunk: Buffer) => {
        process.stdout.write(chunk);
        transcript.write(chunk);
      });
    }
    const opencodeExitCode = await new Promise<number>((resolveExit) => opencode.on("exit", (exitCode) => resolveExit(exitCode ?? 1)));
    process.removeListener("SIGINT", stopOpencode);
    signalProcessGroup(opencode.pid, "SIGTERM");
    opencode.stdout.destroy();
    opencode.stderr.destroy();
    transcript.end();
    if (proofCopyDirectory && pocDirectory) recordVerifyResults(pocDirectory, proofCopyDirectory);
    process.stdout.write(`run directory: ${runDirectory}\n`);
    if (budgetRefusal) throw new BudgetExceeded(budgetRefusal);
    return opencodeExitCode;
  } finally {
    await proxy.close();
  }
}

async function main(commandLine: string[]): Promise<number> {
  const [command, ...commandArguments] = commandLine;
  const commandHandler = new Map([["rate", rateFinding], ["job", runJob]]).get(command ?? "");
  if (!commandHandler) {
    process.stderr.write(`${usageText}\n`);
    return 2;
  }
  const apiKey = resolveApiKey();
  if (!apiKey) {
    process.stderr.write(`audit.ts: OPENROUTER_API_KEY is not set and the login Keychain has no ${keychainService} item; export it or add it with \`security add-generic-password -a "$USER" -s ${keychainService} -w\`. Nothing was sent.\n`);
    return 2;
  }
  const ledgerHolder: { ledger?: SpendLedger } = {};
  try {
    return await commandHandler(commandArguments, apiKey, ledgerHolder);
  } catch (error) {
    process.stderr.write(`audit.ts: ${(error as Error).message}\n`);
    if (error instanceof UsageError) process.stderr.write(`${usageText}\n`);
    return error instanceof UsageError ? 2 : 1;
  } finally {
    if (ledgerHolder.ledger) process.stdout.write(`${ledgerHolder.ledger.summary()}\n`);
  }
}

process.exitCode = await main(process.argv.slice(2));
