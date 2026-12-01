import os from "node:os";
import path from "node:path";

export { specsDirectory } from "./spec-location.mjs";

export function specArchiveDirectory(): string {
  return path.join(os.homedir(), ".agents", "spec-archive");
}
