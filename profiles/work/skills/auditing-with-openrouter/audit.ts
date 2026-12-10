import { randomBytes } from "node:crypto";
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, cpSync, createWriteStream, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { createServer as createSocketServer, type AddressInfo, type Server } from "node:net";
import { homedir, userInfo } from "node:os";
import { basename, dirname, join, relative, resolve, sep } from "node:path";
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
const isMacHost = process.platform === "darwin";
const linuxSandboxImage = process.env.AUDIT_SANDBOX_IMAGE ?? `openrouter-audit-sandbox:${testedOpencodeVersionPrefix}6`;
const containerDefaultPath = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const maxExcerptsPerFinding = 8;
const maxProofOutputCharacters = 32768;
const findingIdPattern = /^[A-Za-z0-9_-]+$/;
const proofOutputNames = ["build-run.txt", "verify-run.txt", "verify.json", "verify-edits.diff"];
const opencodeEnvironmentNames = ["PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TMPDIR"];
const unbilledUsage: Usage = { prompt_tokens: 0, completion_tokens: 0, cost: 0 };
const rubricStepNames = ["rate", "rate-with-proof", ...jobNames];
const usageText = `usage:
  audit.ts rate <finding.json|finding.md> [--file <path>[:<start>-<end>]]... [--poc-output <path>] [--votes <n>]
  audit.ts job <threat-model|poc-build|poc-verify|chain-search> --target <repo path> --audit-dir <dir> [--finding <file>] [--poc-dir <dir>]
  audit.ts pipeline --target <repo path> --audit-dir <new dir> [--parallel <n>] [--votes <n>]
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

type CallCharge = { usd: number; promptTokens: number; completionTokens: number; isEstimate: boolean };

class SpendLedger {
  spentUsd = 0;
  reservedUsd = 0;
  promptTokens = 0;
  completionTokens = 0;
  calls = 0;
  hasEstimatedCost = false;
  readonly settleWaiters: (() => void)[] = [];
  readonly route: RouteOptions;
  readonly parent: SpendLedger | undefined;

  constructor(route: RouteOptions, parent?: SpendLedger) {
    this.route = route;
    this.parent = parent;
  }

  private lineage(): SpendLedger[] {
    return this.parent ? [this, ...this.parent.lineage()] : [this];
  }

  private budgetHolder(): SpendLedger {
    return this.parent ? this.parent.budgetHolder() : this;
  }

  worstCaseUsd(bodyBytes: number): number {
    return (bodyBytes * this.route.maxPricePromptUsdPerMillion + this.route.outputCapTokens * this.route.maxPriceCompletionUsdPerMillion) / 1e6;
  }

  refuseUnlessCovered(bodyBytes: number, callCount: number): void {
    const worstCaseUsd = this.worstCaseUsd(bodyBytes) * callCount;
    const budgetHolder = this.budgetHolder();
    if (budgetHolder.spentUsd + worstCaseUsd <= budgetHolder.route.budgetUsd) return;
    throw new BudgetExceeded(`budget: ${callCount} calls needing up to $${worstCaseUsd.toFixed(4)} would pass the $${budgetHolder.route.budgetUsd} budget; raise --budget-usd, lower --output-cap or lower --votes. Nothing was sent.`);
  }

  async reserve(bodyBytes: number): Promise<number> {
    const worstCaseUsd = this.worstCaseUsd(bodyBytes);
    const budgetHolder = this.budgetHolder();
    if (budgetHolder.spentUsd + worstCaseUsd > budgetHolder.route.budgetUsd) {
      throw new BudgetExceeded(
        `budget: a call needing up to $${worstCaseUsd.toFixed(4)} would pass the $${budgetHolder.route.budgetUsd} budget ($${budgetHolder.spentUsd.toFixed(4)} spent); raise --budget-usd to continue`,
      );
    }
    if (budgetHolder.spentUsd + budgetHolder.reservedUsd + worstCaseUsd > budgetHolder.route.budgetUsd) {
      await new Promise<void>((wake) => budgetHolder.settleWaiters.push(wake));
      return this.reserve(bodyBytes);
    }
    for (const ledger of this.lineage()) ledger.reservedUsd += worstCaseUsd;
    return worstCaseUsd;
  }

  private priceCall(reservationUsd: number, callUsage: Usage | undefined): CallCharge {
    if (!callUsage) return { usd: reservationUsd, promptTokens: 0, completionTokens: 0, isEstimate: true };
    const promptTokens = callUsage.prompt_tokens ?? 0;
    const completionTokens = callUsage.completion_tokens ?? 0;
    if (typeof callUsage.cost === "number") return { usd: callUsage.cost, promptTokens, completionTokens, isEstimate: false };
    const estimatedUsd = (promptTokens * this.route.maxPricePromptUsdPerMillion + completionTokens * this.route.maxPriceCompletionUsdPerMillion) / 1e6;
    return { usd: estimatedUsd, promptTokens, completionTokens, isEstimate: true };
  }

  settle(reservationUsd: number, callUsage: Usage | undefined): void {
    const charge = this.priceCall(reservationUsd, callUsage);
    for (const ledger of this.lineage()) {
      ledger.reservedUsd -= reservationUsd;
      ledger.calls += 1;
      ledger.promptTokens += charge.promptTokens;
      ledger.completionTokens += charge.completionTokens;
      ledger.spentUsd += charge.usd;
      ledger.hasEstimatedCost ||= charge.isEstimate;
    }
    const budgetHolder = this.budgetHolder();
    for (const wake of budgetHolder.settleWaiters.splice(0)) wake();
  }

  summary(): string {
    const estimateMark = this.hasEstimatedCost ? " (upper-bound estimate)" : "";
    return `spend: $${this.spentUsd.toFixed(4)}${estimateMark} over ${this.calls} call${this.calls === 1 ? "" : "s"} (prompt ${this.promptTokens} tok, completion ${this.completionTokens} tok), model ${this.route.model}, budget $${this.route.budgetUsd}`;
  }
}

async function callChat(body: JsonObject, ledger: SpendLedger, apiKey: string): Promise<JsonObject> {
  const routedBody = JSON.stringify(forceRouting({ ...body, stream: false }, ledger.route));
  const reservationUsd = await ledger.reserve(Buffer.byteLength(routedBody));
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
    reservationUsd = await ledger.reserve(Buffer.byteLength(routedBody));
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

type ProxyListener = { kind: "loopback" } | { kind: "socket"; socketPath: string; containerPort: number };

async function startProxy(ledger: SpendLedger, apiKey: string, onBudgetRefusal: (message: string) => void, listener: ProxyListener): Promise<RunningProxy> {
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
  await new Promise<void>((resolveListen, rejectListen) => {
    server.once("error", rejectListen);
    if (listener.kind === "socket") server.listen(listener.socketPath, resolveListen);
    if (listener.kind === "loopback") server.listen(0, "127.0.0.1", resolveListen);
  });
  const port = listener.kind === "socket" ? listener.containerPort : (server.address() as AddressInfo).port;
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
  if (!isMacHost) return undefined;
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

type BlindRateRequest = { findingPath: string; codeExcerpts: string[]; pocOutput: string | undefined; rubricTexts: string[]; voteCount: number };
type BlindVote = { rating: JsonObject; ratings: JsonObject[] };

async function rateBlind(request: BlindRateRequest, ledger: SpendLedger, apiKey: string): Promise<BlindVote> {
  const systemPrompt = [readPrompt("safety.md"), readPrompt("rate.md"), ...request.rubricTexts].join("\n\n");
  const userPrompt = [
    `## Finding\n${readFindingWithoutClaim(request.findingPath)}`,
    ...(request.codeExcerpts.length ? [`## Code excerpts\n${request.codeExcerpts.join("\n\n")}`] : []),
    ...(request.pocOutput ? [`## Output of an independent run of the proof\n\`\`\`\n${request.pocOutput}\n\`\`\``] : []),
  ].join("\n\n");
  const ratingRequest = {
    messages: [
      { role: "system", content: systemPrompt },
      { role: "user", content: userPrompt },
    ],
    response_format: { type: "json_object" },
    reasoning_effort: "high",
  };
  ledger.refuseUnlessCovered(Buffer.byteLength(JSON.stringify(forceRouting({ ...ratingRequest, stream: false }, ledger.route))), request.voteCount);
  const ratings: JsonObject[] = [];
  for (let voteIndex = 0; voteIndex < request.voteCount; voteIndex++) ratings.push(parseRating(await callChat(ratingRequest, ledger, apiKey)));
  return { rating: pickMedianRating(ratings), ratings };
}

const listVotes = (vote: BlindVote) => vote.ratings.map((rating) => rating.severity).join(", ");

async function rateFinding(commandArguments: string[], apiKey: string, ledgerHolder: { ledger?: SpendLedger }): Promise<number> {
  const { values: flags, positionals } = parseArgs({
    args: commandArguments,
    allowPositionals: true,
    options: { ...commonFlags, file: { type: "string", multiple: true }, "poc-output": { type: "string" }, votes: { type: "string" } },
  });
  if (positionals.length !== 1) throw new UsageError("rate takes exactly one finding file");
  const route = readRoute(flags, 0.25, 65536);
  const pocOutputPath = flags["poc-output"];
  const pocOutput = pocOutputPath ? readFileSync(pocOutputPath, "utf8") : undefined;
  const request = {
    findingPath: positionals[0],
    codeExcerpts: (flags.file ?? []).map(readCodeExcerpt),
    pocOutput,
    rubricTexts: fetchRubricTexts(readRubricConfig(flags["rubric-config"]), pocOutput ? ["rate", "rate-with-proof"] : ["rate"]),
    voteCount: readCountFlag(flags.votes, 3, "votes"),
  };
  const ledger = new SpendLedger(route);
  ledgerHolder.ledger = ledger;
  const vote = await rateBlind(request, ledger, apiKey);
  process.stdout.write(`severity: ${vote.rating.severity} (votes: ${listVotes(vote)})  impact_class: ${vote.rating.impact_class}  access: ${vote.rating.access}\nevidence: ${vote.rating.evidence}\n`);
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

function checkJobHost(): void {
  if (!isMacHost) {
    checkLinuxJobHost();
    return;
  }
  if (process.env.OPENROUTER_API_KEY) {
    throw new UsageError(`jobs read the key from the login Keychain item ${keychainService} only: any process of yours, the sandboxed agent included, can read an environment variable of audit.ts or its parents, so unset OPENROUTER_API_KEY`);
  }
  if (spawnSync("sandbox-exec", ["-p", "(version 1)(allow default)", "/usr/bin/true"], { stdio: "ignore" }).status !== 0) {
    throw new UsageError("sandbox-exec is unavailable; on macOS job mode runs inside a sandbox that keeps the agent off the Keychain and the internet");
  }
  requireTestedOpencode(spawnSync("opencode", ["--version"], { encoding: "utf8" }), "opencode is not on PATH; converge the work profile's packages topic, which installs opencode-ai");
}

function requireTestedOpencode(opencodeVersion: ReturnType<typeof spawnSync>, missingMessage: string): void {
  if (opencodeVersion.status !== 0) throw new UsageError(missingMessage);
  const versionText = String(opencodeVersion.stdout).trim();
  if (!versionText.startsWith(testedOpencodeVersionPrefix)) {
    throw new UsageError(`opencode ${versionText} is untested here; audit.ts writes the ${testedOpencodeVersionPrefix}x config and flags, so install that (npm i -g opencode-ai@${testedOpencodeVersionPrefix}6) or update audit.ts`);
  }
}

function checkLinuxJobHost(): void {
  if (spawnSync("docker", ["info"], { stdio: "ignore" }).status !== 0) {
    throw new UsageError("docker is unavailable; on Linux job mode runs each job in a container with no network, which keeps the agent off the key and the internet");
  }
  if (spawnSync("docker", ["image", "inspect", linuxSandboxImage], { stdio: "ignore" }).status !== 0) {
    process.stderr.write(`audit.ts: building the job sandbox image ${linuxSandboxImage}\n`);
    const build = spawnSync("docker", ["build", "-q", "-t", linuxSandboxImage, join(skillDirectory, "sandbox")], { stdio: ["ignore", "ignore", "inherit"] });
    if (build.status !== 0) throw new UsageError(`could not build ${linuxSandboxImage} from ${join(skillDirectory, "sandbox")}`);
  }
  requireTestedOpencode(
    spawnSync("docker", ["run", "--rm", "--network", "none", linuxSandboxImage, "opencode", "--version"], { encoding: "utf8" }),
    `opencode does not run in ${linuxSandboxImage}; rebuild it with docker build -t ${linuxSandboxImage} ${join(skillDirectory, "sandbox")}`,
  );
}

type ContainerMount = { path: string; isReadOnly: boolean };

function findNixToolDirectories(): string[] {
  const toolDirectories = ["python3", "node", "git"].flatMap((tool) => {
    const lookup = spawnSync("sh", ["-c", `command -v ${tool}`], { encoding: "utf8" });
    if (lookup.status !== 0) return [];
    const resolvedTool = realpathSync(lookup.stdout.trim());
    return resolvedTool.startsWith("/nix/") ? [dirname(resolvedTool)] : [];
  });
  return [...new Set(toolDirectories)];
}

function buildDockerRunArguments(containerName: string, mounts: ContainerMount[], environment: Record<string, string>, workDirectory: string, proxySocketPath: string, proxyPort: number, command: string[]): string[] {
  const unmountablePath = mounts.find((mount) => /[,\n]/.test(mount.path))?.path;
  if (unmountablePath) throw new UsageError(`cannot bind-mount ${JSON.stringify(unmountablePath)} into the job container: rename it without commas or line breaks`);
  const bridgeScript = `socat TCP-LISTEN:${proxyPort},bind=127.0.0.1,fork,reuseaddr UNIX-CONNECT:${proxySocketPath} & until (exec 3<>/dev/tcp/127.0.0.1/${proxyPort}) 2>/dev/null; do sleep 0.05; done; exec "$@"`;
  return [
    "run", "--rm", "--init", "--name", containerName,
    "--network", "none", "--read-only", "--tmpfs", "/tmp:exec,mode=1777",
    "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
    "--user", `${userInfo().uid}:${userInfo().gid}`,
    "--workdir", workDirectory,
    ...mounts.flatMap((mount) => ["--mount", `type=bind,source=${mount.path},target=${mount.path}${mount.isReadOnly ? ",readonly" : ""}`]),
    ...Object.entries(environment).flatMap(([name, value]) => ["--env", `${name}=${value}`]),
    linuxSandboxImage,
    "bash", "-c", bridgeScript, "audit-sandbox", ...command,
  ];
}

type JobRequest = {
  jobName: string;
  targetDirectory: string;
  auditDirectory: string;
  findingPath?: string;
  pocDirectory?: string;
  route: RouteOptions;
  rubricTexts: string[];
  echoesOutput: boolean;
};
type JobOutcome = { exitCode: number; runDirectory: string };

function listContainerMounts(request: JobRequest, runDirectory: string, proofCopyDirectory: string | undefined, proxySocketDirectory: string): ContainerMount[] {
  const ownRunDirectories = ["opencode-data", "opencode-state", "opencode-home"].map((name) => join(runDirectory, name));
  for (const directory of ownRunDirectories) mkdirSync(directory, { recursive: true });
  const workMounts = proofCopyDirectory
    ? [proofCopyDirectory]
    : [request.auditDirectory, ...(request.pocDirectory ? [request.pocDirectory] : [])];
  const proofReadOnlyMounts = proofCopyDirectory ? listProofEntries(proofCopyDirectory).map((pathInProof) => ({ path: join(proofCopyDirectory, pathInProof), isReadOnly: true })) : [];
  return [
    ...(existsSync("/nix") ? [{ path: "/nix", isReadOnly: true }] : []),
    { path: request.targetDirectory, isReadOnly: false },
    ...workMounts.map((path) => ({ path, isReadOnly: false })),
    ...proofReadOnlyMounts,
    ...ownRunDirectories.map((path) => ({ path, isReadOnly: false })),
    { path: join(runDirectory, "opencode.json"), isReadOnly: true },
    { path: proxySocketDirectory, isReadOnly: false },
  ];
}

function linuxContainerEnvironment(opencodeEnvironment: Record<string, string | undefined>, runDirectory: string): Record<string, string> {
  const home = join(runDirectory, "opencode-home");
  const passedEnvironment = Object.fromEntries(Object.entries(opencodeEnvironment).filter((entry): entry is [string, string] => entry[1] !== undefined));
  return {
    ...passedEnvironment,
    PATH: [...findNixToolDirectories(), containerDefaultPath].join(":"),
    HOME: home,
    TMPDIR: "/tmp",
    XDG_CACHE_HOME: join(home, ".cache"),
    XDG_CONFIG_HOME: join(home, ".config"),
  };
}

async function runOpencodeJob(request: JobRequest, ledger: SpendLedger, apiKey: string): Promise<JobOutcome> {
  const { jobName, targetDirectory, auditDirectory, findingPath, pocDirectory, route } = request;
  const loopbackPorts = await allocateLoopbackPorts(loopbackPortsPerJob);
  const runsRoot = `${auditDirectory}.runs`;
  mkdirSync(runsRoot, { recursive: true });
  const runDirectory = mkdtempSync(join(runsRoot, `${new Date().toISOString().replace(/[:.]/g, "-")}-${jobName}-`));
  const proofCopyDirectory = jobName === "poc-verify" && pocDirectory ? join(runDirectory, "proof") : undefined;
  if (proofCopyDirectory && pocDirectory) cpSync(pocDirectory, proofCopyDirectory, { recursive: true, filter: (sourcePath) => isProofSource(pocDirectory, sourcePath) && !lstatSync(sourcePath).isSymbolicLink() });
  const workDirectory = proofCopyDirectory ?? auditDirectory;
  const inputLines = [
    `- target repository: ${targetDirectory}`,
    ...(proofCopyDirectory ? [`- proof directory: ${proofCopyDirectory}`] : [`- audit directory: ${auditDirectory}`]),
    ...(findingPath ? [`- finding: ${findingPath}\n\n\`\`\`\n${readFileSync(findingPath, "utf8")}\n\`\`\``] : []),
    ...(pocDirectory && !proofCopyDirectory ? [`- proof directory: ${pocDirectory}`] : []),
    `- loopback ports open to this job, also in $AUDIT_LOOPBACK_PORTS: ${loopbackPorts.join(",")}`,
  ];
  const prompt = [readPrompt("safety.md"), readPrompt(`jobs/${jobName}.md`), readPrompt("jobs/common.md"), `## Inputs\n${inputLines.join("\n")}`, ...request.rubricTexts].join("\n\n");
  writeFileSync(join(runDirectory, "prompt.md"), prompt);
  let budgetRefusal: string | undefined;
  let stopOpencode = () => {};
  const proxySocketDirectory = mkdtempSync(join("/tmp", "openrouter-audit-"));
  const [containerProxyPort] = isMacHost ? [0] : await allocateLoopbackPorts(1);
  const proxySocketPath = join(proxySocketDirectory, "proxy.sock");
  const proxyListener: ProxyListener = isMacHost ? { kind: "loopback" } : { kind: "socket", socketPath: proxySocketPath, containerPort: containerProxyPort };
  const proxy = await startProxy(ledger, apiKey, (message) => {
    budgetRefusal = message;
    stopOpencode();
  }, proxyListener);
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
    const opencodeArguments = ["run", "--pure", "--dir", workDirectory, "--model", `auditor/${route.model}`, prompt];
    const sandboxPaths: SandboxPaths = {
      runDirectory,
      runsRoot,
      ownRunDirectoryNames: ["opencode-data", "opencode-state", ...(proofCopyDirectory ? ["proof"] : [])],
      deniedDirectories: proofCopyDirectory && pocDirectory ? [auditDirectory, pocDirectory] : [],
      readOnlyPaths: proofCopyDirectory ? [proofCopyDirectory, ...listProofEntries(proofCopyDirectory).map((pathInProof) => join(proofCopyDirectory, pathInProof))] : [],
    };
    const containerName = `openrouter-audit-${basename(runDirectory).toLowerCase().replace(/[^a-z0-9_.-]/g, "-")}`;
    const opencode = isMacHost
      ? spawn("sandbox-exec", ["-f", writeSandboxProfile(sandboxPaths, new URL(proxy.baseUrl).port, loopbackPorts), "opencode", ...opencodeArguments], {
          cwd: workDirectory,
          env: opencodeEnvironment,
          stdio: ["ignore", "pipe", "pipe"],
          detached: true,
        })
      : spawn("docker", buildDockerRunArguments(containerName, listContainerMounts(request, runDirectory, proofCopyDirectory, proxySocketDirectory), linuxContainerEnvironment(opencodeEnvironment, runDirectory), workDirectory, proxySocketPath, containerProxyPort, ["opencode", ...opencodeArguments]), {
          cwd: workDirectory,
          env: Object.fromEntries(Object.entries(process.env).filter(([name]) => name !== "OPENROUTER_API_KEY")),
          stdio: ["ignore", "pipe", "pipe"],
          detached: true,
        });
    stopOpencode = () => {
      signalProcessGroup(opencode.pid, "SIGTERM");
      if (!isMacHost) spawnSync("docker", ["kill", containerName], { stdio: "ignore" });
    };
    process.once("SIGINT", stopOpencode);
    for (const output of [opencode.stdout, opencode.stderr]) {
      output.on("data", (chunk: Buffer) => {
        if (request.echoesOutput) process.stdout.write(chunk);
        transcript.write(chunk);
      });
    }
    const opencodeExitCode = await new Promise<number>((resolveExit) => opencode.on("exit", (exitCode) => resolveExit(exitCode ?? 1)));
    process.removeListener("SIGINT", stopOpencode);
    stopOpencode();
    opencode.stdout.destroy();
    opencode.stderr.destroy();
    transcript.end();
    if (proofCopyDirectory && pocDirectory) recordVerifyResults(pocDirectory, proofCopyDirectory);
    if (budgetRefusal) throw new BudgetExceeded(`${budgetRefusal} (run directory: ${runDirectory})`);
    return { exitCode: opencodeExitCode, runDirectory };
  } finally {
    await proxy.close();
    rmSync(proxySocketDirectory, { recursive: true, force: true });
  }
}

async function runJob(commandArguments: string[], apiKey: string, ledgerHolder: { ledger?: SpendLedger }): Promise<number> {
  const { values: flags, positionals } = parseArgs({
    args: commandArguments,
    allowPositionals: true,
    options: { ...commonFlags, target: { type: "string" }, "audit-dir": { type: "string" }, finding: { type: "string" }, "poc-dir": { type: "string" } },
  });
  checkJobHost();
  const [jobName] = positionals;
  if (positionals.length !== 1 || !jobNames.includes(jobName)) throw new UsageError(`job takes one of ${jobNames.join(", ")}`);
  if (jobName === "poc-build" && !flags.finding) throw new UsageError("poc-build needs --finding");
  if (jobName === "poc-verify" && !flags["poc-dir"]) throw new UsageError("poc-verify needs --poc-dir");
  if (jobName === "poc-verify" && flags.finding) throw new UsageError("poc-verify takes no --finding: the verifier works from the proof alone");
  const targetDirectory = requireDirectory(flags.target, "target");
  if (!flags["audit-dir"]) throw new UsageError("--audit-dir is required");
  mkdirSync(resolve(flags["audit-dir"]), { recursive: true });
  const route = readRoute(flags, 2, 32768);
  const ledger = new SpendLedger(route);
  ledgerHolder.ledger = ledger;
  const request: JobRequest = {
    jobName,
    targetDirectory,
    auditDirectory: realpathSync(resolve(flags["audit-dir"])),
    findingPath: flags.finding ? resolve(flags.finding) : undefined,
    pocDirectory: flags["poc-dir"] ? requireDirectory(flags["poc-dir"], "poc-dir") : undefined,
    route,
    rubricTexts: fetchRubricTexts(readRubricConfig(flags["rubric-config"]), [jobName]),
    echoesOutput: true,
  };
  const outcome = await runOpencodeJob(request, ledger, apiKey);
  process.stdout.write(`run directory: ${outcome.runDirectory}\n`);
  return outcome.exitCode;
}

type FindingRow = { id: string; build: string; verify: string; severity: string; ledger: SpendLedger };

function readVerdictLine(runOutputPath: string): string | undefined {
  if (!existsSync(runOutputPath)) return undefined;
  const verdictLines = readFileSync(runOutputPath, "utf8")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => /^(NOT )?VULNERABLE:/.test(line));
  return verdictLines.at(-1);
}

function excerptLocations(locations: unknown, targetDirectory: string): string[] {
  if (!Array.isArray(locations)) return [];
  return locations
    .flatMap((location) => {
      const locationMatch = typeof location === "string" ? /^([^\s:]+):(\d+)(?:-(\d+))?/.exec(location) : null;
      if (!locationMatch) return [];
      const filePath = resolve(targetDirectory, locationMatch[1]);
      if (!existsSync(filePath) || !statSync(filePath).isFile() || !realpathSync(filePath).startsWith(`${targetDirectory}${sep}`)) return [];
      const firstLine = Math.max(1, Number(locationMatch[2]) - 5);
      const lastLine = Number(locationMatch[3] ?? locationMatch[2]) + 5;
      return [readCodeExcerpt(`${filePath}:${firstLine}-${lastLine}`)];
    })
    .slice(0, maxExcerptsPerFinding);
}

async function runWithConcurrency<Item>(items: Item[], concurrency: number, work: (item: Item) => Promise<void>): Promise<void> {
  let nextIndex = 0;
  const worker = async () => {
    while (nextIndex < items.length) await work(items[nextIndex++]);
  };
  await Promise.all(Array.from({ length: Math.min(concurrency, items.length) }, worker));
}

function readProofOutputForRating(runOutputPath: string): string {
  const runOutput = readFileSync(runOutputPath, "utf8");
  if (runOutput.length <= maxProofOutputCharacters) return runOutput;
  const keptHead = runOutput.slice(0, maxProofOutputCharacters / 4);
  const keptTail = runOutput.slice(-maxProofOutputCharacters / 2);
  return `${keptHead}\n[audit.ts cut ${runOutput.length - keptHead.length - keptTail.length} characters of run output here]\n${keptTail}`;
}

const truncateCell = (text: string, maxLength: number) => (text.length > maxLength ? `${text.slice(0, maxLength - 1)}…` : text).replaceAll("|", "\\|").replaceAll("\n", " ");

function formatTable(rows: FindingRow[]): string {
  const header = ["| id | build | verify | severity (votes) | spend |", "|---|---|---|---|---|"];
  const lines = rows.map((row) => `| ${row.id} | ${truncateCell(row.build, 90)} | ${truncateCell(row.verify, 60)} | ${truncateCell(row.severity, 60)} | $${row.ledger.spentUsd.toFixed(4)} |`);
  return [...header, ...lines].join("\n");
}

async function runPipeline(commandArguments: string[], apiKey: string, ledgerHolder: { ledger?: SpendLedger }): Promise<number> {
  const { values: flags } = parseArgs({
    args: commandArguments,
    options: { ...commonFlags, target: { type: "string" }, "audit-dir": { type: "string" }, parallel: { type: "string" }, votes: { type: "string" } },
  });
  checkJobHost();
  const targetDirectory = requireDirectory(flags.target, "target");
  if (!flags["audit-dir"]) throw new UsageError("--audit-dir is required");
  const requestedAuditDirectory = resolve(flags["audit-dir"]);
  if (existsSync(requestedAuditDirectory) && readdirSync(requestedAuditDirectory).length) throw new UsageError(`--audit-dir ${flags["audit-dir"]} is not empty; a pipeline starts in a new audit directory`);
  mkdirSync(requestedAuditDirectory, { recursive: true });
  const auditDirectory = realpathSync(requestedAuditDirectory);
  const parallelJobs = readCountFlag(flags.parallel, 4, "parallel");
  const voteCount = readCountFlag(flags.votes, 3, "votes");
  const route = readRoute(flags, 2, 32768);
  const rateRoute = { ...route, outputCapTokens: flags["output-cap"] ? route.outputCapTokens : 65536 };
  const rubricConfig = readRubricConfig(flags["rubric-config"]);
  const rubricTextsByStep = new Map(jobNames.map((jobName) => [jobName, fetchRubricTexts(rubricConfig, [jobName])]));
  const rateRubricTexts = fetchRubricTexts(rubricConfig, ["rate", "rate-with-proof"]);
  const rootLedger = new SpendLedger(route);
  ledgerHolder.ledger = rootLedger;
  const log = (line: string) => process.stdout.write(`pipeline: ${line}\n`);
  const runStep = async (jobName: string, stepLabel: string, ledger: SpendLedger, inputs: Pick<JobRequest, "findingPath" | "pocDirectory"> = {}) => {
    log(`${stepLabel} started`);
    const outcome = await runOpencodeJob({ jobName, targetDirectory, auditDirectory, route, rubricTexts: rubricTextsByStep.get(jobName) ?? [], echoesOutput: false, ...inputs }, ledger, apiKey);
    const transcriptPath = join(outcome.runDirectory, "transcript.txt");
    log(`${stepLabel} exited ${outcome.exitCode}, transcript ${transcriptPath}`);
    if (outcome.exitCode !== 0) throw new Error(`${jobName} exited ${outcome.exitCode}; see ${transcriptPath}`);
  };
  let isInterrupted = false;
  process.once("SIGINT", () => {
    isInterrupted = true;
  });

  const threatModelLedger = new SpendLedger(route, rootLedger);
  try {
    await runStep("threat-model", "threat-model", threatModelLedger);
  } catch (error) {
    log(`threat-model failed: ${(error as Error).message}`);
    return 1;
  }
  const findingsDirectory = join(auditDirectory, "findings");
  const findingIds = existsSync(findingsDirectory) ? readdirSync(findingsDirectory).filter((name) => name.endsWith(".json")).map((name) => basename(name, ".json")).sort() : [];
  if (!findingIds.length) {
    log("threat-model wrote no findings/*.json, so there is nothing to build");
    return 1;
  }
  log(`${findingIds.length} findings: ${findingIds.join(", ")}`);

  const rows: FindingRow[] = findingIds.map((id) => ({ id, build: "not run", verify: "-", severity: "-", ledger: new SpendLedger(route, rootLedger) }));
  const buildVerifyAndRate = async (row: FindingRow): Promise<void> => {
    if (isInterrupted) return;
    const findingPath = join(findingsDirectory, `${row.id}.json`);
    const pocDirectory = join(auditDirectory, "pocs", row.id);
    const finding = readJsonObject(findingPath);
    if (finding.id !== row.id || !findingIdPattern.test(row.id) || typeof finding.title !== "string") {
      row.build = "skipped: the finding needs a title and an id of letters, digits, - or _ equal to its file name";
      return;
    }
    let failingColumn: "build" | "verify" | "severity" = "build";
    try {
      await runStep("poc-build", `${row.id} poc-build`, row.ledger, { findingPath });
      row.build = readVerdictLine(join(pocDirectory, "build-run.txt")) ?? (existsSync(pocDirectory) ? "no verdict in build-run.txt" : "no proof written");
      if (!existsSync(pocDirectory) || isInterrupted) return;
      failingColumn = "verify";
      if (realpathSync(pocDirectory) !== pocDirectory || !statSync(pocDirectory).isDirectory()) throw new Error(`${pocDirectory} is a link or not a directory`);
      await runStep("poc-verify", `${row.id} poc-verify`, row.ledger, { pocDirectory });
      const verifyResult = readJsonObject(join(pocDirectory, "verify.json")).result;
      row.verify = typeof verifyResult === "string" ? `${verifyResult}${existsSync(join(pocDirectory, "verify-edits.diff")) ? " (proof edited)" : ""}` : "no verify.json";
      const verifyRunPath = join(pocDirectory, "verify-run.txt");
      if (!existsSync(verifyRunPath) || isInterrupted) return;
      failingColumn = "severity";
      const vote = await rateBlind(
        {
          findingPath,
          codeExcerpts: excerptLocations(finding.locations, targetDirectory),
          pocOutput: readProofOutputForRating(verifyRunPath),
          rubricTexts: rateRubricTexts,
          voteCount,
        },
        new SpendLedger(rateRoute, row.ledger),
        apiKey,
      );
      row.severity = `${vote.rating.severity} (${listVotes(vote)})`;
      log(`${row.id} rated ${row.severity}`);
    } catch (error) {
      row[failingColumn] = isInterrupted ? "interrupted" : `failed: ${(error as Error).message}`;
      log(`${row.id} ${failingColumn} ${row[failingColumn]}`);
    }
  };
  await runWithConcurrency(rows, parallelJobs, buildVerifyAndRate);
  for (const row of rows.filter((unfinishedRow) => isInterrupted && unfinishedRow.build === "not run")) row.build = "interrupted";

  const chainSearchLedger = new SpendLedger(route, rootLedger);
  if (findingIds.length > 1 && !isInterrupted) {
    try {
      await runStep("chain-search", "chain-search", chainSearchLedger);
    } catch (error) {
      log(`chain-search failed: ${(error as Error).message}`);
    }
  }
  const chainsPath = join(auditDirectory, "chains.md");
  process.stdout.write(`\n${formatTable(rows)}\n\nthreat-model $${threatModelLedger.spentUsd.toFixed(4)}, chain-search $${chainSearchLedger.spentUsd.toFixed(4)}\nchains: ${existsSync(chainsPath) ? chainsPath : "none written"}\n`);
  return isInterrupted ? 130 : 0;
}

async function main(commandLine: string[]): Promise<number> {
  const [command, ...commandArguments] = commandLine;
  const commandHandler = new Map([["rate", rateFinding], ["job", runJob], ["pipeline", runPipeline]]).get(command ?? "");
  if (!commandHandler) {
    process.stderr.write(`${usageText}\n`);
    return 2;
  }
  const apiKey = resolveApiKey();
  if (!apiKey) {
    const keyHint = isMacHost
      ? `the login Keychain has no ${keychainService} item; export it or add it with \`security add-generic-password -a "$USER" -s ${keychainService} -w\``
      : "run audit.ts under `glimmervoid secrets run --` with OPENROUTER_API_KEY in the vault";
    process.stderr.write(`audit.ts: OPENROUTER_API_KEY is not set and ${keyHint}. Nothing was sent.\n`);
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
