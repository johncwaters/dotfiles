import { spawn, spawnSync } from "node:child_process";

const [command, ...commandArguments] = process.argv.slice(2);
const rootProcess = spawn(command, commandArguments, { stdio: "inherit" });

function descendantIdsOf(rootId) {
  const processTable = spawnSync("ps", ["-Ao", "pid=,ppid="], { encoding: "utf8" }).stdout ?? "";
  const childIdsByParent = Map.groupBy(processTable.trim().split("\n").map((row) => row.trim().split(/\s+/).map(Number)), ([, parentId]) => parentId);
  const treeIds = [rootId];
  for (const treeId of treeIds) treeIds.push(...(childIdsByParent.get(treeId) ?? []).map(([childId]) => childId));
  return treeIds;
}

function stopProcessTree() {
  for (const processId of descendantIdsOf(rootProcess.pid)) {
    try {
      process.kill(processId, "SIGKILL");
    } catch (killError) {
      if (killError.code !== "ESRCH") console.error(killError.message);
    }
  }
  process.exit(1);
}

for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"]) process.on(signal, stopProcessTree);
rootProcess.on("error", (startError) => {
  console.error(startError.message);
  process.exit(1);
});
rootProcess.on("close", (exitCode) => process.exit(exitCode ?? 1));
