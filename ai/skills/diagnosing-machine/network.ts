import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export type InterfaceCounter = {
  name: string;
  rxBytes: number;
  rxPackets: number;
  rxDrops: number;
  txBytes: number;
  txPackets: number;
  txDrops: number;
};

export type TcpSocketSample = {
  local: string;
  peer: string;
  processLabel: string;
  rxBytes: number;
  txBytes: number;
  rttMs: number | null;
  minRttMs: number | null;
  retransBytes: number;
};

export type PingSummary = {
  target: string;
  transmitted: number;
  received: number;
  lossPercent: number | null;
  minMs: number | null;
  avgMs: number | null;
  maxMs: number | null;
  mdevMs: number | null;
  errorMessage: string | null;
};

const MIN_DELTA_SECONDS = 0.01;
const BITS_PER_MEGABIT = 1e6;
const BYTES_PER_MEGABYTE = 1e6;
const TOP_SOCKET_LIMIT = 15;
const PUBLIC_PING_TARGET = "1.1.1.1";
const MTR_PACKET_COUNT = "8";

export function parseNetDev(rawText: string): Map<string, InterfaceCounter> {
  const counters = new Map<string, InterfaceCounter>();
  for (const line of rawText.split("\n").slice(2)) {
    const colonIndex = line.indexOf(":");
    if (colonIndex < 0) continue;
    const name = line.slice(0, colonIndex).trim();
    const fields = line.slice(colonIndex + 1).trim().split(/\s+/).map(Number);
    const rxBytes = fields[0];
    const rxPackets = fields[1];
    const rxDrops = fields[3];
    const txBytes = fields[8];
    const txPackets = fields[9];
    const txDrops = fields[11];
    if (
      rxBytes === undefined ||
      rxPackets === undefined ||
      rxDrops === undefined ||
      txBytes === undefined ||
      txPackets === undefined ||
      txDrops === undefined ||
      fields.slice(0, 12).some((value) => Number.isNaN(value))
    ) {
      continue;
    }
    counters.set(name, { name, rxBytes, rxPackets, rxDrops, txBytes, txPackets, txDrops });
  }
  return counters;
}

export function detectSandboxedNetwork(interfaces: Map<string, InterfaceCounter>): boolean {
  for (const interfaceName of interfaces.keys()) {
    if (interfaceName !== "lo") return false;
  }
  return true;
}

export function parseDefaultGateway(routeText: string): string | null {
  const match = routeText.match(/^default\s+via\s+(\S+)/m);
  return match?.[1] ?? null;
}

export function parseTcpSockets(rawText: string): Map<string, TcpSocketSample> {
  const sockets = new Map<string, TcpSocketSample>();
  let headerLine: string | null = null;
  for (const line of rawText.split("\n").slice(1)) {
    if (!line.startsWith("\t") && !line.startsWith(" ")) {
      headerLine = line.trim();
      continue;
    }
    if (!headerLine) continue;
    const parsed = parseSocketPair(headerLine, line);
    if (parsed) sockets.set(`${parsed.local}->${parsed.peer}`, parsed);
    headerLine = null;
  }
  return sockets;
}

function parseSocketPair(headerLine: string, metricsLine: string): TcpSocketSample | null {
  if (headerLine.includes("127.0.0.1") || headerLine.includes("[::1]")) return null;
  const columns = headerLine.split(/\s+/);
  const local = columns[2];
  const peer = columns[3];
  if (!local || !peer) return null;
  const processLabel = columns.length > 4 ? columns.slice(4).join(" ") : "(root/other)";
  const rxMatch = metricsLine.match(/bytes_received:(\d+)/);
  const txMatch = metricsLine.match(/bytes_sent:(\d+)/);
  const rttMatch = metricsLine.match(/\brtt:([\d.]+)\//);
  const minRttMatch = metricsLine.match(/\bminrtt:([\d.]+)/);
  const retransMatch = metricsLine.match(/bytes_retrans:(\d+)/);
  return {
    local,
    peer,
    processLabel,
    rxBytes: rxMatch ? Number(rxMatch[1]) : 0,
    txBytes: txMatch ? Number(txMatch[1]) : 0,
    rttMs: rttMatch ? Number(rttMatch[1]) : null,
    minRttMs: minRttMatch ? Number(minRttMatch[1]) : null,
    retransBytes: retransMatch ? Number(retransMatch[1]) : 0,
  };
}

function parseDecimal(rawValue: string | undefined): number | null {
  if (!rawValue) return null;
  const parsed = Number(rawValue.replace(",", "."));
  return Number.isFinite(parsed) ? parsed : null;
}

export function parsePingOutput(target: string, rawText: string): PingSummary {
  const packetMatch = rawText.match(/(\d+)\s+packets transmitted,\s+(\d+)\s+received.*?([\d.,]+)%\s+packet loss/);
  const rttMatch = rawText.match(/rtt min\/avg\/max\/mdev = ([\d.,]+)\/([\d.,]+)\/([\d.,]+)\/([\d.,]+)/);
  const transmitted = packetMatch ? Number(packetMatch[1]) : 0;
  const received = packetMatch ? Number(packetMatch[2]) : 0;
  const firstLine = rawText.trim().split("\n")[0] ?? "";
  return {
    target,
    transmitted,
    received,
    lossPercent: parseDecimal(packetMatch?.[3]),
    minMs: parseDecimal(rttMatch?.[1]),
    avgMs: parseDecimal(rttMatch?.[2]),
    maxMs: parseDecimal(rttMatch?.[3]),
    mdevMs: parseDecimal(rttMatch?.[4]),
    errorMessage: transmitted === 0 ? firstLine || "ping failed to run" : null,
  };
}

function readOptionalFile(filePath: string): string {
  try {
    return fs.readFileSync(filePath, "utf8");
  } catch {
    return "";
  }
}

function runOptionalCommand(binary: string, commandArguments: string[]): string {
  const execution = spawnSync(binary, commandArguments, {
    encoding: "utf8",
    env: { ...process.env, LC_ALL: "C" },
  });
  return `${execution.stdout ?? ""}${execution.stderr ?? ""}`.trim();
}

function detectPlatform(): string {
  const execution = spawnSync("uname", ["-s"], { encoding: "utf8" });
  return execution.status === 0 && execution.stdout ? execution.stdout.trim().toLowerCase() : "unknown";
}

function formatPingLine(label: string, summary: PingSummary): string {
  if (summary.transmitted === 0) {
    return `  ${label.padEnd(16)} (${summary.target}): ping error (${summary.errorMessage ?? "failed to run"})`;
  }
  if (summary.avgMs === null) {
    return `  ${label.padEnd(16)} (${summary.target}): unreachable (${summary.lossPercent ?? 100}% loss)`;
  }
  return `  ${label.padEnd(16)} (${summary.target}): min=${summary.minMs}ms avg=${summary.avgMs}ms max=${summary.maxMs}ms jitter=${summary.mdevMs}ms loss=${summary.lossPercent ?? 0}%`;
}

function formatInterfaceDeltas(
  before: Map<string, InterfaceCounter>,
  after: Map<string, InterfaceCounter>,
  elapsedSeconds: number,
): string[] {
  const lines: string[] = [`=== INTERFACE RATES (${elapsedSeconds.toFixed(2)}s) ===`];
  for (const name of Array.from(after.keys()).sort()) {
    const start = before.get(name);
    const end = after.get(name);
    if (!start || !end) continue;
    if (end.rxBytes === start.rxBytes && end.txBytes === start.txBytes) continue;
    const rxMbps = (((end.rxBytes - start.rxBytes) * 8) / BITS_PER_MEGABIT / elapsedSeconds).toFixed(2).padStart(7);
    const txMbps = (((end.txBytes - start.txBytes) * 8) / BITS_PER_MEGABIT / elapsedSeconds).toFixed(2).padStart(7);
    const rxPps = Math.round((end.rxPackets - start.rxPackets) / elapsedSeconds).toString().padStart(6);
    const txPps = Math.round((end.txPackets - start.txPackets) / elapsedSeconds).toString().padStart(6);
    const rxDrops = end.rxDrops - start.rxDrops;
    const txDrops = end.txDrops - start.txDrops;
    lines.push(`  ${name.padEnd(12)} RX=${rxMbps} Mbps (${rxPps} pps, +${rxDrops} drop) | TX=${txMbps} Mbps (${txPps} pps, +${txDrops} drop)`);
  }
  return lines;
}

function formatSocketDeltas(
  before: Map<string, TcpSocketSample>,
  after: Map<string, TcpSocketSample>,
  elapsedSeconds: number,
): string[] {
  const ranked = Array.from(after.entries()).map(([socketKey, end]) => {
    const start = before.get(socketKey);
    const deltaRx = Math.max(0, end.rxBytes - (start?.rxBytes ?? 0));
    const deltaTx = Math.max(0, end.txBytes - (start?.txBytes ?? 0));
    return { end, deltaRx, deltaTx, score: deltaRx + deltaTx };
  });
  ranked.sort((left, right) => right.score - left.score || right.end.rxBytes + right.end.txBytes - (left.end.rxBytes + left.end.txBytes));
  const lines: string[] = ["=== TOP EXTERNAL TCP SOCKETS ==="];
  for (const item of ranked.slice(0, TOP_SOCKET_LIMIT)) {
    const rxRate = ((item.deltaRx * 8) / BITS_PER_MEGABIT / elapsedSeconds).toFixed(2).padStart(6);
    const txRate = ((item.deltaTx * 8) / BITS_PER_MEGABIT / elapsedSeconds).toFixed(2).padStart(5);
    const totalRxMb = (item.end.rxBytes / BYTES_PER_MEGABYTE).toFixed(1).padStart(7);
    const rttLabel = item.end.rttMs !== null ? `${item.end.rttMs.toFixed(1)}ms` : "-";
    const retransLabel = item.end.retransBytes > 0 ? `retrans=${item.end.retransBytes}B` : "";
    lines.push(`  dRX=${rxRate}M dTX=${txRate}M totRX=${totalRxMb}MB rtt=${rttLabel.padEnd(8)} ${retransLabel.padEnd(16)} ${item.end.peer.padEnd(22)} ${item.end.processLabel}`);
  }
  return lines;
}

export function runNetworkCheck(commandArguments: string[] = [], platform: string = detectPlatform()): number {
  if (platform !== "linux") {
    process.stdout.write(`skipped: linux only (current platform: ${platform})\n`);
    return 0;
  }
  const includeMtr = commandArguments.includes("--mtr");
  const startTimeMs = Date.now();
  const netBefore = parseNetDev(readOptionalFile("/proc/net/dev"));
  if (detectSandboxedNetwork(netBefore)) {
    process.stdout.write("NOTE sandboxed: only loopback interface visible (isolated network namespace); rerun outside the sandbox for host traffic and latency.\n");
    return 0;
  }
  const socketsBefore = parseTcpSockets(runOptionalCommand("ss", ["-tnpi", "state", "established"]));
  const gateway = parseDefaultGateway(runOptionalCommand("ip", ["route"]));
  const pingLines: string[] = ["=== LATENCY ==="];
  if (gateway) {
    const gatewayOutput = runOptionalCommand("ping", ["-c", "5", "-i", "0.2", "-W", "1", gateway]);
    pingLines.push(formatPingLine("router", parsePingOutput(gateway, gatewayOutput)));
  }
  const publicOutput = runOptionalCommand("ping", ["-c", "6", "-i", "0.3", "-W", "1", PUBLIC_PING_TARGET]);
  pingLines.push(formatPingLine("public", parsePingOutput(PUBLIC_PING_TARGET, publicOutput)));
  const elapsedSeconds = Math.max((Date.now() - startTimeMs) / 1000, MIN_DELTA_SECONDS);
  const netAfter = parseNetDev(readOptionalFile("/proc/net/dev"));
  const socketsAfter = parseTcpSockets(runOptionalCommand("ss", ["-tnpi", "state", "established"]));
  const outputLines: string[] = [
    ...formatInterfaceDeltas(netBefore, netAfter, elapsedSeconds),
    ...pingLines,
    ...formatSocketDeltas(socketsBefore, socketsAfter, elapsedSeconds),
  ];
  if (includeMtr) {
    const mtrOutput = runOptionalCommand("mtr", ["-n", "-r", "-c", MTR_PACKET_COUNT, PUBLIC_PING_TARGET]);
    if (mtrOutput) outputLines.push("=== MTR ===", mtrOutput);
  }
  process.stdout.write(`${outputLines.join("\n")}\n`);
  return 0;
}

function canonicalPath(targetPath: string): string {
  const execution = spawnSync("node", ["-p", "fs.realpathSync(process.argv[1])", targetPath], { encoding: "utf8" });
  return execution.status === 0 && execution.stdout ? execution.stdout.trim() : path.resolve(targetPath);
}

const invokedScript = process.argv[1];
const isRunDirectly = Boolean(invokedScript) && canonicalPath(invokedScript ?? "") === canonicalPath(fileURLToPath(import.meta.url));
if (isRunDirectly) process.exit(runNetworkCheck(process.argv.slice(2)));
