import path from "node:path";
import type { DesignSpec, Unit } from "./graph.ts";
import fs from "node:fs";
import { unitsInDependencyOrder } from "./unit-order.ts";

type Id = Unit["id"];
const handoff = {
  launch: "await-spawn-reply",
  workerBrief: "Run the change and existing checks. For regression tests or contracts that could silently break, drive the program, browser, server or real client and assert observable results. For a CLI, invoke the command and check its output and exit status.",
} as const;

type Strategy =
  | { mode: "serial"; reason: "expired" | "dependent" | "critical" }
  | { mode: "swarm"; expires: string; waves: Id[][]; handoff: typeof handoff };

const expires = "2027-01-14T00:00:00Z";

function scopes(root: string, paths: string[]): string[] {
  return paths.flatMap(file => {
    const absolute = path.resolve(root, file.trim().replaceAll("\\", "/"));
    return [absolute.toLowerCase(), resolveExistingPath(absolute).toLowerCase()];
  });
}

function scopeIndex() {
  const exact = new Set<string>();
  const ancestors = new Set<string>();
  return {
    add(files: string[]) {
      for (const file of files) {
        exact.add(file);
        for (const parent of listPathWithAncestors(file)) ancestors.add(parent);
      }
    },
    overlaps(files: string[]) {
      return files.some(file => ancestors.has(file) || listPathWithAncestors(file).some(parent => exact.has(parent)));
    },
  };
}

function wave() {
  return { ids: new Set<string>(), reads: scopeIndex(), writes: scopeIndex() };
}

function strategy(spec: DesignSpec, units: Unit[], now: number): Strategy {
  if (now >= Date.parse(expires)) return { mode: "serial", reason: "expired" };
  if (spec.nodes.some(node => node.kind === "goal" && node.risk === "critical")) return { mode: "serial", reason: "critical" };
  const parents = new Map<string, string[]>();
  for (const edge of spec.edges) {
    if (edge.kind !== "dependsOn") continue;
    const list = parents.get(edge.from) ?? [];
    list.push(edge.to);
    parents.set(edge.from, list);
  }
  let active: Id[] = [];
  const waves: Id[][] = [active];
  let batch = wave();
  for (const unit of units) {
    const reads = scopes(spec.repoRoot, unit.reads);
    const writes = scopes(spec.repoRoot, unit.changes);
    if (parents.get(unit.id)?.some(id => batch.ids.has(id)) ||
        batch.writes.overlaps([...reads, ...writes]) || batch.reads.overlaps(writes)) {
      batch = wave();
      active = [];
      waves.push(active);
    }
    batch.ids.add(unit.id);
    batch.reads.add(reads);
    batch.writes.add(writes);
    active.push(unit.id);
  }
  return waves.some(group => group.length > 1)
    ? { mode: "swarm", waves, expires, handoff }
    : { mode: "serial", reason: "dependent" };
}

export function buildPlan(spec: DesignSpec, now = Date.now()) {
  const units = unitsInDependencyOrder(spec);
  const goal = spec.nodes.find(node => node.kind === "goal");
  if (!goal) throw new Error("Missing goal");
  const owners = new Map<string, Id[]>();
  for (const unit of units) {
    const items = goal.inventory ? unit.covers : unit.serves?.map(String);
    for (const item of items ?? []) {
      const ids = owners.get(item) ?? [];
      ids.push(unit.id);
      owners.set(item, ids);
    }
  }
  const items = goal.inventory ?? goal.criteria?.map((_, index) => String(index + 1)) ?? [];
  return {
    strategy: strategy(spec, units, now),
    source: goal.inventory ? "inventory" as const : "criteria" as const,
    items: items.map(id => ({ id, tickets: owners.get(id) ?? [] })),
  };
}

export type Proof = "verified" | "failed" | "unchecked" | "pending" | "blocked" | "stale";

export function coverage(spec: DesignSpec, proof: ReadonlyMap<Id, Proof>) {
  const plan = buildPlan(spec);
  const items = plan.items.map(item => {
    const states = item.tickets.map(id => proof.get(id) ?? "pending");
    const status = !states.length ? "unassigned" : states.find(state => state !== "verified") ?? "verified";
    return { ...item, status };
  });
  return { ...plan, items, total: items.length, verified: items.filter(item => item.status === "verified").length };
}

export function isMissingPathError(error: unknown): boolean {
  return typeof error === "object" && error !== null && "code" in error && ["ENOENT", "ENOTDIR"].includes(String(error.code));
}

export function resolveExistingPath(target: string): string {
  try {
    return fs.realpathSync(target);
  } catch (error) {
    if (!isMissingPathError(error)) throw error;
    const parentPath = path.dirname(target);
    if (parentPath === target) return target;
    return path.join(resolveExistingPath(parentPath), path.basename(target));
  }
}

export function listPathWithAncestors(targetPath: string): string[] {
  const parentPath = path.dirname(targetPath);
  if (parentPath === targetPath) return [targetPath];
  return [targetPath, ...listPathWithAncestors(parentPath)];
}

export function validateItemIds(value: Record<string, unknown>, subject: string, errors: string[]): void {
  for (const field of ["inventory", "covers"]) {
    const ids = value[field];
    if (!Object.hasOwn(value, field)) continue;
    if (!Array.isArray(ids) || !ids.length || ids.some(id => typeof id !== "string" || !id.trim() || id !== id.trim() || /[\r\n]/.test(id)) || new Set(ids).size !== ids.length) {
      errors.push(`Rule 1: ${subject}: supply ${field} as unique, non-empty single-line IDs`);
    }
  }
}

export function validateOwners(items: string[] | undefined, units: Unit[], isSliced: boolean, errors: string[]): void {
  const inventory = new Set(items);
  const covered = new Set<string>();
  for (const unit of units) {
    for (const id of unit.covers ?? []) {
      if (!inventory.has(id)) errors.push(`Rule 17: ${unit.id}: unknown inventory ID ${id}`);
      covered.add(id);
    }
  }
  if (isSliced) {
    for (const id of inventory) {
      if (!covered.has(id)) errors.push(`Rule 17: G1: unassigned inventory ID ${id}`);
    }
  }
}
