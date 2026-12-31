import fs from "node:fs";
import path from "node:path";

type MockupProblem = { field: string; fix: string };
type ContentCitation = { isCited: (citedText: string) => boolean; forms: string };

function isMockupPage(page: unknown): boolean {
  return typeof page === "string" && path.isAbsolute(page) && page.endsWith(".html") && fs.existsSync(page);
}

export function listMockupProblems(design: Record<string, unknown>, citation: ContentCitation): MockupProblem[] {
  const suppliedFields = ["mockups", "mockupContent"].filter((field) => Object.hasOwn(design, field));
  if (suppliedFields.length === 0) return [];
  if (design.layer !== "behavior") {
    return [{ field: "mockups", fix: `remove ${suppliedFields.join(" and ")}, which only a behavior layer design carries` }];
  }
  const problems: MockupProblem[] = [];
  const { mockups: pages, mockupContent } = design;
  if (typeof mockupContent !== "string" || !citation.isCited(mockupContent)) {
    problems.push({ field: "mockupContent", fix: `draw the mockups from real content, its longest and messiest samples included, and cite where it came from (${citation.forms}), or write 'none: <why no real content exists>' in two words or more` });
  }
  if (!Array.isArray(pages) || pages.length === 0) {
    problems.push({ field: "mockups", fix: "supply mockups as a non-empty array of absolute .html paths" });
    return problems;
  }
  for (const [pageIndex, page] of pages.entries()) {
    if (isMockupPage(page)) continue;
    problems.push({ field: `mockups[${pageIndex}]`, fix: `save the mockup as an absolute path to an existing .html file beside the spec, not an image or SVG (got ${JSON.stringify(page)})` });
  }
  return problems;
}
