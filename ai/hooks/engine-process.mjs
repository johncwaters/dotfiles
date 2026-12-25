import { spawnSync } from "node:child_process";
import path from "node:path";

const MAX_ENGINE_OUTPUT_BYTES = 512 * 1024 * 1024;
const PROCESS_TREE_RUNNER = path.join(import.meta.dirname, "run-process-tree.mjs");
export const STOPPABLE_TREE_COMMAND = [process.execPath, PROCESS_TREE_RUNNER];

export function explanationLineOf(failureText) {
  const lines = failureText.trim().split("\n");
  return lines[0].startsWith("Traceback") ? lines.at(-1) : lines[0];
}

export function runEngine({ engine, command, root, workingDirectory = root, timeoutMs, environment = {}, readOutput = JSON.parse, findingsOf }) {
  const engineRun = spawnSync(command[0], command.slice(1), {
    cwd: workingDirectory, encoding: "utf8", timeout: timeoutMs, maxBuffer: MAX_ENGINE_OUTPUT_BYTES, env: { ...process.env, ...environment },
  });
  try {
    return { findings: findingsOf(readOutput(engineRun.stdout)).map((finding) => ({ ...finding, engine })), unjudged: [] };
  } catch (outputError) {
    const ownExplanation = outputError instanceof UnjudgedOutput ? outputError.message : "";
    const explanation = [engineRun.error?.message, ownExplanation, engineRun.stderr, engineRun.stdout].find((text) => text?.trim()) ?? `exit ${engineRun.status}`;
    return { findings: [], unjudged: [{ engine, explanation: explanationLineOf(explanation).replaceAll(root, "").slice(0, 200) }] };
  }
}

export class UnjudgedOutput extends Error {}
