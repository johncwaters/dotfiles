import { defaultAgyBrainDir, defaultCodexSessionsDir, defaultPiSessionsDir, defaultProjectsDir, digestTranscript, findTranscript, listTranscriptsSince } from "./lib/digest.ts";

type DigestArguments = { target?: string; since?: string; projectsDir: string; agyDir: string; codexDir: string; piDir: string; includeGit: boolean };
type ParsedArguments = { target?: string; since?: string; projectsDir?: string; agyDir?: string; codexDir?: string; piDir?: string; includeGit: boolean };

const VALUE_OPTION_KEYS: Record<string, "since" | "projectsDir" | "agyDir" | "codexDir" | "piDir"> = {
  "--since": "since",
  "--projects-dir": "projectsDir",
  "--agy-dir": "agyDir",
  "--codex-dir": "codexDir",
  "--pi-dir": "piDir",
};

function resolveDirectories(parsedOptions: ParsedArguments): { projectsDir: string; agyDir: string; codexDir: string; piDir: string } {
  if (parsedOptions.projectsDir !== undefined || parsedOptions.agyDir !== undefined || parsedOptions.codexDir !== undefined || parsedOptions.piDir !== undefined) {
    return {
      projectsDir: parsedOptions.projectsDir ?? "",
      agyDir: parsedOptions.agyDir ?? "",
      codexDir: parsedOptions.codexDir ?? "",
      piDir: parsedOptions.piDir ?? "",
    };
  }
  return { projectsDir: defaultProjectsDir(), agyDir: defaultAgyBrainDir(), codexDir: defaultCodexSessionsDir(), piDir: defaultPiSessionsDir() };
}

function parseArguments(argumentsList: string[]): DigestArguments {
  const parsedOptions: ParsedArguments = { includeGit: true };
  for (let index = 0; index < argumentsList.length; index += 1) {
    const argument = argumentsList[index] ?? "";
    if (argument === "--no-git") {
      parsedOptions.includeGit = false;
      continue;
    }
    const optionKey = VALUE_OPTION_KEYS[argument];
    if (optionKey) {
      const optionValue = argumentsList[index + 1];
      if (!optionValue || optionValue.startsWith("--")) throw new Error(`Missing value for ${argument}`);
      index += 1;
      parsedOptions[optionKey] = optionValue;
      continue;
    }
    if (!argument || argument.startsWith("-") || parsedOptions.target) throw new Error(`Unexpected argument: ${argument}`);
    parsedOptions.target = argument;
  }
  if (Boolean(parsedOptions.target) === Boolean(parsedOptions.since)) throw new Error("Provide one session id, transcript path, or --since date");
  if (parsedOptions.since && !Number.isFinite(Date.parse(parsedOptions.since))) {
    throw new Error("Invalid --since date; expected YYYY-MM-DD or ISO timestamp");
  }
  return { target: parsedOptions.target, since: parsedOptions.since, includeGit: parsedOptions.includeGit, ...resolveDirectories(parsedOptions) };
}

try {
  const options = parseArguments(process.argv.slice(2));
  if (options.since) {
    const digests = [];
    for (const transcriptPath of listTranscriptsSince(options.projectsDir, options.since, options.agyDir, options.codexDir, options.piDir)) {
      digests.push(await digestTranscript(transcriptPath, options));
    }
    process.stdout.write(`${JSON.stringify(digests)}\n`);
  }
  if (options.target) {
    const transcriptPath = findTranscript(options.target, options.projectsDir, options.agyDir, options.codexDir, options.piDir);
    if (!transcriptPath) throw new Error(`Transcript not found: ${options.target}`);
    process.stdout.write(`${JSON.stringify(await digestTranscript(transcriptPath, options))}\n`);
  }
} catch (error) {
  process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
  process.exitCode = 2;
}
