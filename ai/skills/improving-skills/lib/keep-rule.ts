export type Run = { score: number; tokens: number; seconds: number };
export type CaseRuns = { caseName: string; runs: Run[] };
export type Interval = { point: number; low: number; high: number };
export type Comparison = {
  current: CaseRuns[];
  candidate: CaseRuns[];
  anchor: CaseRuns[] | null;
  currentBytes: number;
  candidateBytes: number;
  isIdentical: boolean;
  fullRuns: number;
};
export type Verdict = {
  verdict: "keep" | "revert" | "extend";
  reasons: string[];
  qualityDelta: Interval;
  tokenRatio: Interval;
  secondsRatio: Interval;
};
type RunPair = { reference: Run[]; candidate: Run[] };

const RESAMPLES = 2000;
const RELIABLE = 0.95;
const RELIABLE_FOR_ONE_CASE = 0.99;
const ROUNDING_SLACK = 1e-9;
const ALLOWED_QUALITY_DIP = 0.02;
const SMALLEST_SIZE_GAIN = 0.02;
export const KEEP_RULE = `quality dip ${ALLOWED_QUALITY_DIP}, size gain ${SMALLEST_SIZE_GAIN}`;

function mean(values: number[]): number {
  return values.reduce((sum, value) => sum + value, 0) / values.length;
}

function seededRandom(): () => number {
  let state = 20261222;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

function resample(runs: Run[], random: () => number): Run[] {
  return runs.map(() => runs[Math.floor(random() * runs.length)] as Run);
}

function bootstrap(pairs: RunPair[], confidence: number, difference: (pair: RunPair) => number): Interval {
  const random = seededRandom();
  const samples = Array.from({ length: RESAMPLES }, () => mean(pairs.map((pair) => difference({
    reference: resample(pair.reference, random),
    candidate: resample(pair.candidate, random),
  })))).sort((first, second) => first - second);
  const tail = Math.floor(((1 - confidence) / 2) * RESAMPLES);
  return { point: mean(pairs.map(difference)), low: samples[tail] as number, high: samples[RESAMPLES - 1 - tail] as number };
}

const scoreDifference = ({ reference, candidate }: RunPair): number =>
  mean(candidate.map((run) => run.score)) - mean(reference.map((run) => run.score));

function logRatioOf(measure: "tokens" | "seconds"): (pair: RunPair) => number {
  return ({ reference, candidate }) => Math.log(mean(candidate.map((run) => run[measure])) / mean(reference.map((run) => run[measure])));
}

function ratio(pairs: RunPair[], measure: "tokens" | "seconds"): Interval {
  const logInterval = bootstrap(pairs, RELIABLE, logRatioOf(measure));
  return { point: Math.exp(logInterval.point), low: Math.exp(logInterval.low), high: Math.exp(logInterval.high) };
}

function pairByCase(reference: CaseRuns[], candidate: CaseRuns[]): RunPair[] {
  const referenceRunsByCase = new Map(reference.map((entry) => [entry.caseName, entry.runs]));
  return candidate.map(({ caseName, runs }) => {
    const referenceRuns = referenceRunsByCase.get(caseName);
    if (!referenceRuns?.length || runs.length === 0) throw new Error(`case ${caseName} has no runs to compare`);
    return { reference: referenceRuns, candidate: runs };
  });
}

function brokenCaseCount(pairs: RunPair[]): number {
  return pairs.filter((pair) => bootstrap([pair], RELIABLE_FOR_ONE_CASE, scoreDifference).high < -ROUNDING_SLACK).length;
}

const isBeyondAllowedDip = (qualityDifference: number): boolean => qualityDifference < -ALLOWED_QUALITY_DIP - ROUNDING_SLACK;

function gains(comparison: Comparison, quality: Interval, tokens: Interval, seconds: Interval): string[] {
  const areTokensUp = tokens.point > 1;
  const hasQualityDipped = quality.point < -ROUNDING_SLACK;
  const isClearlySmaller = comparison.candidateBytes < comparison.currentBytes && comparison.candidateBytes <= comparison.currentBytes * (1 - SMALLEST_SIZE_GAIN);
  return [
    quality.low > ROUNDING_SLACK ? "quality is reliably higher" : "",
    tokens.high < 1 ? "it reliably uses fewer tokens" : "",
    !areTokensUp && seconds.high < 1 ? "it is reliably faster" : "",
    !hasQualityDipped && !areTokensUp && isClearlySmaller ? "it is smaller and uses no more tokens" : "",
  ].filter(Boolean);
}

export function judgeCandidate(comparison: Comparison): Verdict {
  const againstCurrent = pairByCase(comparison.current, comparison.candidate);
  const againstAnchor = comparison.anchor ? pairByCase(comparison.anchor, comparison.candidate) : [];
  const qualityDelta = bootstrap(againstCurrent, RELIABLE, scoreDifference);
  const tokenRatio = ratio(againstCurrent, "tokens");
  const secondsRatio = ratio(againstCurrent, "seconds");
  const decide = (verdict: Verdict["verdict"], reasons: string[]): Verdict => ({ verdict, reasons, qualityDelta, tokenRatio, secondsRatio });

  if (comparison.isIdentical) return decide("revert", ["the candidate is identical to the current version"]);
  const brokenCases = brokenCaseCount(againstCurrent);
  if (brokenCases > 0) return decide("revert", [`${brokenCases} case(s) reliably worse than the current version`]);
  const casesBrokenSinceAnchor = brokenCaseCount(againstAnchor);
  if (casesBrokenSinceAnchor > 0) return decide("revert", [`${casesBrokenSinceAnchor} case(s) reliably worse than before the loop`]);
  if (tokenRatio.low > 1 && qualityDelta.high <= ROUNDING_SLACK) return decide("revert", ["it reliably uses more tokens with no chance of better quality"]);

  const runsPerCase = Math.min(...againstCurrent.flatMap((pair) => [pair.reference.length, pair.candidate.length]));
  if (runsPerCase < comparison.fullRuns) return decide("extend", [`${runsPerCase} of ${comparison.fullRuns} runs per case are in`]);
  if (isBeyondAllowedDip(qualityDelta.point)) return decide("revert", [`average quality is more than ${ALLOWED_QUALITY_DIP} below the current version`]);
  if (againstAnchor.length > 0 && isBeyondAllowedDip(mean(againstAnchor.map(scoreDifference)))) return decide("revert", [`average quality is more than ${ALLOWED_QUALITY_DIP} below the version from before the loop`]);
  const provenGains = gains(comparison, qualityDelta, tokenRatio, secondsRatio);
  if (provenGains.length === 0) return decide("revert", ["no measured gain that counts, and a tie reverts"]);
  return decide("keep", provenGains);
}
