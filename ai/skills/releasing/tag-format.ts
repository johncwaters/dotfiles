export function tagFormatPattern(tagFormat: string): RegExp {
  const escapedFormat = tagFormat.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`^${escapedFormat.replace(/[XYZ]/g, "(?:0|[1-9]\\d*)")}$`);
}
