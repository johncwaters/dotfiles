export async function importOrReport(importModule) {
  try {
    return await importModule();
  } catch (loadError) {
    process.stderr.write(`${loadError?.stack ?? loadError}\n`);
    process.exit(1);
  }
}
