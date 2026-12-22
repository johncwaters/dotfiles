import os from "node:os";
import path from "node:path";

export const NO_UPSTREAM = /^none(?::|(?:,\s*|\s+)(?:since|because)\b|,(?!\s*(?:since|because)\b))\s*\S*[A-Za-z]\S*\s+\S*[A-Za-z]/;

export function specsDirectory() {
  return path.join(os.homedir(), ".agents", "specs");
}
