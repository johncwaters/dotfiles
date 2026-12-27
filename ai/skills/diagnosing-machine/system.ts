import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export type ZramStats = {
  originalBytes: number;
  compressedBytes: number;
  memUsedTotalBytes: number;
};

export type ProcessMemory = {
  pid: number;
  name: string;
  rssKb: number;
  swapKb: number;
};

const MIN_HOST_PID_COUNT = 10;
const TOP_CPU_LINE_LIMIT = 22;
const TOP_MEMORY_PROCESS_LIMIT = 15;
const BYTES_PER_GIGABYTE = 1e9;
const KILOBYTES_PER_MEGABYTE = 1024;
const HWMON_SENSOR_PREFIXES = ["k10temp", "coretemp", "amdgpu", "nvme", "r8169"];

export function parseZramMmStat(rawText: string): ZramStats | null {
  const fields = rawText.trim().split(/\s+/).map(Number);
  const [originalBytes, compressedBytes, memUsedTotalBytes] = fields;
  if (originalBytes === undefined || compressedBytes === undefined || memUsedTotalBytes === undefined) return null;
  if (Number.isNaN(originalBytes) || Number.isNaN(compressedBytes) || Number.isNaN(memUsedTotalBytes)) return null;
  return { originalBytes, compressedBytes, memUsedTotalBytes };
}

export function parseProcStatus(rawText: string): ProcessMemory | null {
  let name = "";
  let pid = 0;
  let rssKb = 0;
  let swapKb = 0;
  for (const line of rawText.split("\n")) {
    if (line.startsWith("Name:")) name = line.slice(5).trim();
    if (line.startsWith("Pid:")) pid = Number(line.slice(4).trim());
    if (line.startsWith("VmRSS:")) rssKb = Number(line.slice(6).trim().split(/\s+/)[0] ?? 0);
    if (line.startsWith("VmSwap:")) swapKb = Number(line.slice(7).trim().split(/\s+/)[0] ?? 0);
  }
  if (!pid || !name) return null;
  return {
    pid,
    name,
    rssKb: Number.isFinite(rssKb) ? rssKb : 0,
    swapKb: Number.isFinite(swapKb) ? swapKb : 0,
  };
}

export function parseTopSecondFrame(rawText: string, maxLines: number): string[] {
  const lines = rawText.split("\n");
  const frameStarts: number[] = [];
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index];
    if (line !== undefined && line.startsWith("top -")) frameStarts.push(index);
  }
  const secondStart = frameStarts[1] ?? frameStarts[0] ?? 0;
  return lines.slice(secondStart, secondStart + maxLines);
}

export function detectSandboxedPids(visiblePidCount: number): boolean {
  return visiblePidCount < MIN_HOST_PID_COUNT;
}

function readOptionalFile(filePath: string): string | null {
  try {
    return fs.readFileSync(filePath, "utf8");
  } catch {
    return null;
  }
}

function runOptionalCommand(binary: string, commandArguments: string[]): string | null {
  const execution = spawnSync(binary, commandArguments, { encoding: "utf8" });
  if (execution.status !== 0 || execution.stdout === null) return null;
  return execution.stdout.trim();
}

function listDirectoryEntries(directoryPath: string): string[] {
  const listing = runOptionalCommand("ls", ["-1", directoryPath]);
  if (!listing) return [];
  return listing.split("\n").filter((entry) => entry.length > 0);
}

function detectPlatform(): string {
  const kernel = runOptionalCommand("uname", ["-s"]);
  return kernel ? kernel.toLowerCase() : "unknown";
}

function readTopMemoryProcesses(pids: number[]): ProcessMemory[] {
  const processes: ProcessMemory[] = [];
  for (const pid of pids) {
    const statusText = readOptionalFile(`/proc/${pid}/status`);
    if (!statusText) continue;
    const parsed = parseProcStatus(statusText);
    if (parsed && parsed.rssKb + parsed.swapKb > 0) processes.push(parsed);
  }
  processes.sort((left, right) => right.swapKb + right.rssKb - (left.swapKb + left.rssKb));
  return processes.slice(0, TOP_MEMORY_PROCESS_LIMIT);
}

function readSensorTemperatures(sensorPath: string): string[] {
  const readings: string[] = [];
  const tempFiles = listDirectoryEntries(sensorPath)
    .filter((entry) => /^temp\d+_input$/.test(entry))
    .sort()
    .slice(0, 4);
  for (const tempFile of tempFiles) {
    const rawMilliC = (readOptionalFile(path.join(sensorPath, tempFile)) ?? "").trim();
    if (!/^\d+$/.test(rawMilliC)) continue;
    const labelFile = tempFile.replace("_input", "_label");
    const label = (readOptionalFile(path.join(sensorPath, labelFile)) ?? tempFile).trim();
    readings.push(`${label}=${(Number(rawMilliC) / 1000).toFixed(1)}C`);
  }
  return readings;
}

function readThermalLines(): string[] {
  const hwmonRoot = "/sys/class/hwmon";
  if (!fs.existsSync(hwmonRoot)) return [];
  const lines: string[] = [];
  for (const directory of listDirectoryEntries(hwmonRoot).sort()) {
    const sensorPath = path.join(hwmonRoot, directory);
    const sensorName = (readOptionalFile(path.join(sensorPath, "name")) ?? "").trim();
    if (!HWMON_SENSOR_PREFIXES.some((prefix) => sensorName.startsWith(prefix))) continue;
    const readings = readSensorTemperatures(sensorPath);
    if (readings.length > 0) lines.push(`  ${sensorName}: ${readings.join(", ")}`);
  }
  return lines;
}

function formatMemorySection(): string[] {
  const sections: string[] = ["=== MEMORY / ZRAM / SWAP ==="];
  const freeOutput = runOptionalCommand("free", ["-h"]);
  if (freeOutput) sections.push(freeOutput);
  const zramText = readOptionalFile("/sys/block/zram0/mm_stat");
  const zramStats = zramText ? parseZramMmStat(zramText) : null;
  if (zramStats) {
    const origGb = (zramStats.originalBytes / BYTES_PER_GIGABYTE).toFixed(2);
    const comprGb = (zramStats.compressedBytes / BYTES_PER_GIGABYTE).toFixed(2);
    const usedGb = (zramStats.memUsedTotalBytes / BYTES_PER_GIGABYTE).toFixed(2);
    sections.push(`zram0: orig=${origGb}GB compr=${comprGb}GB ram_used=${usedGb}GB`);
  }
  const swappiness = (readOptionalFile("/proc/sys/vm/swappiness") ?? "").trim();
  if (swappiness) sections.push(`vm.swappiness=${swappiness}`);
  const vmstatOutput = runOptionalCommand("vmstat", ["1", "2"]);
  if (vmstatOutput) sections.push("=== VMSTAT (1s) ===", vmstatOutput);
  return sections;
}

function formatHardwareSection(): string[] {
  const sections: string[] = [];
  const gpuOutput = runOptionalCommand("nvidia-smi", [
    "--query-gpu=temperature.gpu,utilization.gpu,memory.used,memory.total,pstate,clocks.gr",
    "--format=csv",
  ]);
  if (gpuOutput) sections.push("=== GPU ===", gpuOutput);
  const thermals = readThermalLines();
  if (thermals.length > 0) sections.push("=== THERMALS ===", ...thermals);
  return sections;
}

export function runSystemCheck(platform: string = detectPlatform()): number {
  if (platform !== "linux") {
    process.stdout.write(`skipped: linux only (current platform: ${platform})\n`);
    return 0;
  }
  const outputLines: string[] = [];
  const pids = listDirectoryEntries("/proc")
    .filter((entry) => /^\d+$/.test(entry))
    .map(Number);
  if (detectSandboxedPids(pids.length)) {
    outputLines.push(`NOTE sandboxed: only ${pids.length} PIDs visible (isolated PID namespace); rerun outside the sandbox for host processes.`);
  }
  const uptimeOutput = runOptionalCommand("uptime", []);
  if (uptimeOutput) outputLines.push("=== UPTIME ===", uptimeOutput);
  outputLines.push(...formatMemorySection());
  outputLines.push(...formatHardwareSection());
  const topOutput = runOptionalCommand("top", ["-b", "-c", "-w", "160", "-n", "2", "-d", "1", "-o", "%CPU"]);
  if (topOutput) outputLines.push("=== TOP LIVE CPU ===", ...parseTopSecondFrame(topOutput, TOP_CPU_LINE_LIMIT));
  const topMemory = readTopMemoryProcesses(pids);
  if (topMemory.length > 0) {
    outputLines.push("=== TOP MEMORY (RSS + SWAP) ===");
    for (const entry of topMemory) {
      const rssMb = Math.round(entry.rssKb / KILOBYTES_PER_MEGABYTE).toString().padStart(6);
      const swapMb = Math.round(entry.swapKb / KILOBYTES_PER_MEGABYTE).toString().padStart(6);
      outputLines.push(`  ${rssMb}MB rss ${swapMb}MB swap  pid=${String(entry.pid).padEnd(7)} ${entry.name}`);
    }
  }
  process.stdout.write(`${outputLines.join("\n")}\n`);
  return 0;
}

function canonicalPath(targetPath: string): string {
  const resolved = runOptionalCommand("node", ["-p", "fs.realpathSync(process.argv[1])", targetPath]);
  return resolved ?? path.resolve(targetPath);
}

const invokedScript = process.argv[1];
const isRunDirectly = Boolean(invokedScript) && canonicalPath(invokedScript ?? "") === canonicalPath(fileURLToPath(import.meta.url));
if (isRunDirectly) process.exit(runSystemCheck());
