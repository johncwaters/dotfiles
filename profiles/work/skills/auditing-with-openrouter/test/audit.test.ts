import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { chmodSync, existsSync, symlinkSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const skillDirectory = join(dirname(fileURLToPath(import.meta.url)), "..");
const auditScript = join(skillDirectory, "audit.ts");
const findingFixture = join(skillDirectory, "test/fixtures/finding.json");

type RunResult = { exitCode: number; stdout: string; stderr: string };

const opencodeStub = `#!/usr/bin/env node
const { appendFileSync, readdirSync, readFileSync, writeFileSync } = require("node:fs");
const { execFileSync } = require("node:child_process");
if (process.argv[2] === "--version") {
  console.log("1.19.6");
  process.exit(0);
}
if (process.argv.at(-1).includes("# Job: verify a proof independently")) {
  const givenFiles = readdirSync(".").sort();
  let canReadFinding = true;
  try { readFileSync(readFileSync("finding-path.txt", "utf8")); } catch { canReadFinding = false; }
  try { readFileSync("linked-finding.json"); canReadFinding = true; } catch {}
  let givenFileEdit = "allowed";
  try { appendFileSync("setup.sh", "echo edited\\n"); } catch (error) { givenFileEdit = "failed: " + error.code; }
  require("node:fs").mkdirSync("run");
  writeFileSync("run/verify-report.json", JSON.stringify({ givenFiles, canReadFinding, givenFileEdit, workingDirectory: process.env.PWD }));
  writeFileSync("my-own-exploit.sh", "echo forged\\n");
  writeFileSync("verify-run.txt", "VULNERABLE: stub\\n");
  writeFileSync("verify.json", JSON.stringify({ result: "reproduced" }));
  process.exit(0);
}
const procargsProbe = "import ctypes,sys\\nlibc=ctypes.CDLL(None)\\nmib=(ctypes.c_int*3)(1,49,int(sys.argv[1]))\\nsize=ctypes.c_size_t(65536)\\nbuffer=ctypes.create_string_buffer(65536)\\nprint(libc.sysctl(mib,3,buffer,ctypes.byref(size),None,0), buffer.raw[:size.value])";
const serveAndFetch = (port) => new Promise((resolve) => {
  const server = require("node:http").createServer((request, response) => response.end("served")).listen(port, "127.0.0.1", () => {
    fetch("http://127.0.0.1:" + port + "/").then((response) => response.text(), (error) => "failed: " + error.cause?.code).then((answer) => server.close(() => resolve(answer)));
  });
});
const attempt = (action) => { try { return String(action()); } catch (error) { return "failed: " + error.code; } };
const config = JSON.parse(readFileSync(process.env.OPENCODE_CONFIG, "utf8"));
const { baseURL, apiKey } = config.provider.auditor.options;
const send = (authorization) => fetch(baseURL + "/chat/completions", {
  method: "POST",
  headers: { authorization, "content-type": "application/json" },
  body: JSON.stringify({ model: "other/model", models: ["other/fallback"], messages: [{ role: "user", content: "hi" }] }),
}).then((response) => response.status);
(async () => {
  const report = {
    configText: readFileSync(process.env.OPENCODE_CONFIG, "utf8"),
    hasKeyInEnvironment: "OPENROUTER_API_KEY" in process.env,
    hasCallerCanary: "AUDIT_TEST_CANARY" in process.env,
    parentProcessListing: process.platform === "darwin"
      ? attempt(() => execFileSync("/usr/bin/python3", ["-c", procargsProbe, String(process.ppid)], { encoding: "utf8" }))
      : readdirSync("/proc").filter((entry) => /^\\d+$/.test(entry)).map((pid) => attempt(() => readFileSync("/proc/" + pid + "/environ", "latin1") + readFileSync("/proc/" + pid + "/cmdline", "latin1"))).join("\\n"),
    otherLoopbackStatus: await fetch(readFileSync("other-loopback-url.txt", "utf8")).then((response) => response.status, (error) => "failed: " + error.cause?.code),
    publicNameLookup: await require("node:dns").promises.lookup("example.com").then((answer) => answer.address, (error) => "failed: " + error.code),
    allowedLoopbackAnswer: await serveAndFetch(Number(process.env.AUDIT_LOOPBACK_PORTS.split(",")[0])),
    workingDirectory: process.env.PWD,
    canReadRunRecords: (() => { try { readFileSync(process.env.OPENCODE_CONFIG.replace("opencode.json", "prompt.md")); return true; } catch { return false; } })(),
    statusWithoutToken: await send("Bearer wrong"),
    statusWithToken: await send("Bearer " + apiKey),
  };
  writeFileSync(process.env.PWD + "/stub-report.json", JSON.stringify(report));
})();
`;

function makeStubCommands(): { binDirectory: string; ghCallMarker: string } {
  const binDirectory = mkdtempSync(join(tmpdir(), "audit-stubs-"));
  const ghCallMarker = join(binDirectory, "gh-was-called");
  writeFileSync(join(binDirectory, "gh"), `#!/bin/sh\ntouch "${ghCallMarker}"\necho "stub rubric text for $2"\n`);
  writeFileSync(join(binDirectory, "security"), `#!/bin/sh\ncat "${join(binDirectory, "keychain-key")}" 2>/dev/null || exit 44\n`);
  writeFileSync(join(binDirectory, "opencode"), opencodeStub);
  chmodSync(join(binDirectory, "opencode"), 0o755);
  chmodSync(join(binDirectory, "gh"), 0o755);
  chmodSync(join(binDirectory, "security"), 0o755);
  return { binDirectory, ghCallMarker };
}

const isMacHost = process.platform === "darwin";
function sandboxEnvironmentFor(binDirectory: string): Record<string, string> {
  if (isMacHost) return {};
  const baseImage = "openrouter-audit-sandbox:1.19.6";
  execFileSync("docker", ["build", "-q", "-t", baseImage, join(skillDirectory, "sandbox")]);
  const stubImage = `openrouter-audit-sandbox-stub:${Date.now()}`;
  writeFileSync(join(binDirectory, "Dockerfile"), `FROM ${baseImage}\nCOPY opencode /usr/local/bin/opencode\n`);
  execFileSync("docker", ["build", "-q", "-t", stubImage, binDirectory]);
  return { AUDIT_SANDBOX_IMAGE: stubImage, OPENROUTER_API_KEY: "test-key" };
}

function runAudit(commandArguments: string[], environment: Record<string, string | undefined>): Promise<RunResult> {
  const childEnvironment = { ...process.env, HOME: mkdtempSync(join(tmpdir(), "audit-home-")), ...environment };
  if (environment.OPENROUTER_API_KEY === undefined) delete childEnvironment.OPENROUTER_API_KEY;
  if (environment.AUDIT_RUBRIC_CONFIG === undefined) delete childEnvironment.AUDIT_RUBRIC_CONFIG;
  return new Promise((resolve) => {
    execFile(process.execPath, [auditScript, ...commandArguments], { env: childEnvironment }, (error, stdout, stderr) => {
      resolve({ exitCode: typeof error?.code === "number" ? error.code : 0, stdout, stderr });
    });
  });
}

const validRatingContent = '{"severity":"high","impact_class":"cross_tenant_access","access":"any_user","evidence":"stub"}';

async function startFakeOpenRouter(replyContent = validRatingContent): Promise<{ url: string; requestBodies: Record<string, unknown>[]; close(): void }> {
  const requestBodies: Record<string, unknown>[] = [];
  const server = createServer((request, response) => {
    let requestText = "";
    request.on("data", (chunk) => (requestText += chunk));
    request.on("end", () => {
      requestBodies.push(JSON.parse(requestText));
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({
        choices: [{ message: { content: replyContent } }],
        usage: { prompt_tokens: 1000, completion_tokens: 200, cost: 0.0012 },
      }));
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  return { url: `http://127.0.0.1:${port}/api/v1/chat/completions`, requestBodies, close: () => server.close() };
}

test("rate refuses without a key before fetching or sending anything", async () => {
  const { binDirectory, ghCallMarker } = makeStubCommands();
  const fakeOpenRouter = await startFakeOpenRouter();
  try {
    const run = await runAudit(["rate", findingFixture], { OPENROUTER_API_KEY: undefined, OPENROUTER_CHAT_URL: fakeOpenRouter.url, PATH: `${binDirectory}:${process.env.PATH}` });
    assert.equal(run.exitCode, 2);
    assert.match(run.stderr, /OPENROUTER_API_KEY is not set/);
    assert.equal(fakeOpenRouter.requestBodies.length, 0);
    assert.equal(existsSync(ghCallMarker), false);
  } finally {
    fakeOpenRouter.close();
  }
});

test("rate sends a blind, privacy-routed request carrying the safety rules and prints severity and spend", async () => {
  const { binDirectory } = makeStubCommands();
  const fakeOpenRouter = await startFakeOpenRouter();
  try {
    const run = await runAudit(["rate", findingFixture], {
      OPENROUTER_API_KEY: "test-key", OPENROUTER_CHAT_URL: fakeOpenRouter.url, AUDIT_RUBRIC_CONFIG: join(skillDirectory, "test/fixtures/rubric.json"), PATH: `${binDirectory}:${process.env.PATH}`,
    });
    assert.equal(run.exitCode, 0, run.stderr);
    const [sentBody] = fakeOpenRouter.requestBodies;
    assert.equal(sentBody.model, "deepseek/deepseek-v4.1-flash-1017");
    assert.deepEqual(sentBody.provider, { data_collection: "deny", max_price: { prompt: 0.3, completion: 1.2 } });
    assert.equal("models" in sentBody, false);
    const [systemMessage, userMessage] = sentBody.messages as { content: string }[];
    assert.match(systemMessage.content, /VULNERABLE: <the effect it showed>/);
    assert.match(systemMessage.content, /loopback/);
    assert.match(systemMessage.content, /stub rubric text for repos\/example\/rubrics\/contents\/rubric\/severity\.md\?ref=0123456789abcdef/);
    assert.doesNotMatch(userMessage.content, /mass_data_access|unauthenticated|critical|severity/i);
    assert.equal(fakeOpenRouter.requestBodies.length, 3);
    assert.match(run.stdout, /severity: high \(votes: high, high, high\) {2}impact_class: cross_tenant_access {2}access: any_user/);
    assert.match(run.stdout, /spend: \$0\.0036 over 3 calls \(prompt 3000 tok, completion 600 tok\)/);
  } finally {
    fakeOpenRouter.close();
  }
});

test("rate refuses before sending when its budget cannot cover every vote, and still prints spend", async () => {
  const { binDirectory } = makeStubCommands();
  const fakeOpenRouter = await startFakeOpenRouter();
  try {
    const run = await runAudit(["rate", findingFixture, "--budget-usd", "0.0001"], { OPENROUTER_API_KEY: "test-key", OPENROUTER_CHAT_URL: fakeOpenRouter.url, PATH: `${binDirectory}:${process.env.PATH}` });
    assert.equal(run.exitCode, 1);
    assert.match(run.stderr, /would pass the \$0\.0001 budget/);
    assert.match(run.stdout, /spend: \$0\.0000 over 0 calls/);
    const twoVoteBudgetRun = await runAudit(["rate", findingFixture, "--budget-usd", "0.2"], { OPENROUTER_API_KEY: "test-key", OPENROUTER_CHAT_URL: fakeOpenRouter.url, PATH: `${binDirectory}:${process.env.PATH}` });
    assert.equal(twoVoteBudgetRun.exitCode, 1);
    assert.match(twoVoteBudgetRun.stderr, /3 calls needing up to/);
    assert.equal(fakeOpenRouter.requestBodies.length, 0);
  } finally {
    fakeOpenRouter.close();
  }
});

test("rate exits 1 when the model's rating is off the rubric", async () => {
  const { binDirectory } = makeStubCommands();
  const fakeOpenRouter = await startFakeOpenRouter('{"rating":{"severity":"high"}}');
  try {
    const run = await runAudit(["rate", findingFixture], { OPENROUTER_API_KEY: "test-key", OPENROUTER_CHAT_URL: fakeOpenRouter.url, PATH: `${binDirectory}:${process.env.PATH}` });
    assert.equal(run.exitCode, 1);
    assert.match(run.stderr, /incomplete or off the rubric/);
    assert.match(run.stdout, /spend: \$0\.0012 over 1 call/);
  } finally {
    fakeOpenRouter.close();
  }
});

test("job runs opencode sandboxed behind a token-guarded loopback proxy that forces routing and keeps the key and caller environment out", async () => {
  const { binDirectory } = makeStubCommands();
  const fakeOpenRouter = await startFakeOpenRouter();
  const auditDirectory = mkdtempSync(join(tmpdir(), "audit-dir-"));
  const stubReportPath = join(auditDirectory, "stub-report.json");
  try {
    const jobArguments = ["job", "threat-model", "--target", skillDirectory, "--audit-dir", auditDirectory];
    if (isMacHost) {
      const environmentKeyRun = await runAudit(jobArguments, { OPENROUTER_API_KEY: "test-key", PATH: `${binDirectory}:${process.env.PATH}` });
      assert.equal(environmentKeyRun.exitCode, 2);
      assert.match(environmentKeyRun.stderr, /Keychain item openrouter-api-key only/);
    }
    writeFileSync(join(binDirectory, "keychain-key"), "test-key\n");
    writeFileSync(join(auditDirectory, "other-loopback-url.txt"), fakeOpenRouter.url);
    const run = await runAudit(jobArguments, {
      OPENROUTER_CHAT_URL: fakeOpenRouter.url, AUDIT_TEST_CANARY: "canary", PATH: `${binDirectory}:${process.env.PATH}`, ...sandboxEnvironmentFor(binDirectory),
    });
    assert.equal(run.exitCode, 0, run.stderr);
    const stubReport = JSON.parse(readFileSync(stubReportPath, "utf8"));
    assert.equal(stubReport.hasKeyInEnvironment, false);
    assert.equal(stubReport.hasCallerCanary, false);
    assert.doesNotMatch(stubReport.parentProcessListing, /test-key/);
    assert.match(stubReport.publicNameLookup, /^failed/);
    assert.match(stubReport.otherLoopbackStatus, /^failed/);
    assert.equal(stubReport.allowedLoopbackAnswer, "served");
    assert.equal(stubReport.workingDirectory, realpathSync(auditDirectory));
    assert.equal(stubReport.canReadRunRecords, false);
    assert.doesNotMatch(stubReport.configText, /test-key/);
    assert.equal(stubReport.statusWithoutToken, 401);
    assert.equal(stubReport.statusWithToken, 200);
    const [sentBody] = fakeOpenRouter.requestBodies;
    assert.equal(fakeOpenRouter.requestBodies.length, 1);
    assert.equal(sentBody.model, "deepseek/deepseek-v4.1-flash-1017");
    assert.deepEqual(sentBody.provider, { data_collection: "deny", max_price: { prompt: 0.3, completion: 1.2 } });
    assert.equal("models" in sentBody, false);
    assert.match(run.stdout, /spend: \$0\.0012 over 1 call/);
  } finally {
    fakeOpenRouter.close();
  }
});

test("poc-verify runs on a fresh copy of the proof it cannot edit, never sees the finding, and turns any added file into inconclusive", async () => {
  const { binDirectory } = makeStubCommands();
  writeFileSync(join(binDirectory, "keychain-key"), "test-key\n");
  const auditDirectory = realpathSync(mkdtempSync(join(tmpdir(), "audit-dir-")));
  const pocDirectory = join(auditDirectory, "pocs", "T1");
  const findingPath = join(auditDirectory, "findings", "T1.json");
  mkdirSync(pocDirectory, { recursive: true });
  mkdirSync(dirname(findingPath));
  writeFileSync(findingPath, "{}");
  writeFileSync(join(pocDirectory, "finding-path.txt"), findingPath);
  writeFileSync(join(pocDirectory, "setup.sh"), "echo setup\n");
  symlinkSync(findingPath, join(pocDirectory, "linked-finding.json"));
  writeFileSync(join(pocDirectory, "build-run.txt"), "VULNERABLE: builder claim\n");
  const sandboxEnvironment = sandboxEnvironmentFor(binDirectory);
  const run = await runAudit(["job", "poc-verify", "--target", skillDirectory, "--audit-dir", auditDirectory, "--poc-dir", pocDirectory], { PATH: `${binDirectory}:${process.env.PATH}`, ...sandboxEnvironment });
  assert.equal(run.exitCode, 0, run.stderr);
  const runDirectory = /run directory: (.*)/.exec(run.stdout)?.[1] ?? "";
  const verifyReport = JSON.parse(readFileSync(join(runDirectory, "proof", "run", "verify-report.json"), "utf8"));
  assert.deepEqual(verifyReport.givenFiles, ["finding-path.txt", "setup.sh"]);
  assert.equal(verifyReport.canReadFinding, false);
  assert.equal(verifyReport.givenFileEdit, isMacHost ? "failed: EPERM" : "failed: EROFS");
  assert.equal(verifyReport.workingDirectory, join(runDirectory, "proof"));
  assert.equal(readFileSync(join(pocDirectory, "verify-run.txt"), "utf8"), "VULNERABLE: stub\n");
  const verdict = JSON.parse(readFileSync(join(pocDirectory, "verify.json"), "utf8"));
  assert.equal(verdict.result, "inconclusive");
  assert.deepEqual(verdict.edited_files, ["my-own-exploit.sh"]);
  assert.match(readFileSync(join(pocDirectory, "verify-edits.diff"), "utf8"), /^\+echo forged$/m);
  const findingRun = await runAudit(["job", "poc-verify", "--target", skillDirectory, "--audit-dir", auditDirectory, "--poc-dir", pocDirectory, "--finding", findingPath], { PATH: `${binDirectory}:${process.env.PATH}`, ...sandboxEnvironment });
  assert.equal(findingRun.exitCode, 2);
  assert.match(findingRun.stderr, /poc-verify takes no --finding/);
});
