export type GrownRule = { name: string; added: number; samples: { repositoryPath: string; sample: string }[]; reason: string };
export function grownRules(repositoryTop: string, beforeTree: string, afterTree: string): GrownRule[];
