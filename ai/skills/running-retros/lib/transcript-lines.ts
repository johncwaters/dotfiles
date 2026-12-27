import { createReadStream, existsSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";

export type JsonObject = Record<string, unknown>;

const SKILL_FILE_PATH = /[\\/]skills[\\/]([\w.-]+)[\\/]SKILL\.md\b/;

export function asObject(candidate: unknown): JsonObject | null {
  if (candidate === null || typeof candidate !== "object" || Array.isArray(candidate)) return null;
  return candidate as JsonObject;
}

export function asText(candidate: unknown): string {
  return typeof candidate === "string" ? candidate : "";
}

function readObject(line: string): JsonObject | null {
  try {
    return asObject(JSON.parse(line));
  } catch {
    return null;
  }
}

export async function* transcriptEntries(transcriptPath: string): AsyncGenerator<JsonObject | null> {
  const transcriptStream = createReadStream(transcriptPath, { encoding: "utf8" });
  const lines = createInterface({ input: transcriptStream, crlfDelay: Infinity });
  try {
    for await (const line of lines) yield readObject(line);
  } finally {
    lines.close();
    transcriptStream.destroy();
  }
}

export function skillNameAt(skillFilePath: string): string | undefined {
  const folderName = skillFilePath.match(SKILL_FILE_PATH)?.[1];
  if (!folderName) return undefined;
  const skillFile = skillFilePath.match(/\S*[\\/]skills[\\/][\w.-]+[\\/]SKILL\.md/)?.[0]?.replace(/^["'`]/, "");
  const frontmatterName = skillFile && existsSync(skillFile) ? /^name:\s*(\S+)/m.exec(readFileSync(skillFile, "utf8"))?.[1] : undefined;
  return frontmatterName ?? folderName;
}
