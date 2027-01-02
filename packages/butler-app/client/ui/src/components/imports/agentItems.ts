import type { AgentImportSource } from "../settings/agentImportApi";

export type Choice = { instructions: boolean; servers: string[] };

/** What a tool holds that can be imported: its instruction file label and its servers. */
export function agentItems(source: AgentImportSource) {
  return source.items ?? { instructions: [], servers: [] };
}

export function allItems(source: AgentImportSource): Choice {
  const items = agentItems(source);
  return {
    instructions: !source.instructions_existing && items.instructions.length > 0,
    servers: items.servers.filter(server => !server.existing).map(server => server.name),
  };
}

export function countItems(source: AgentImportSource, choice: Choice): number {
  const available = allItems(source);
  return Number(choice.instructions && available.instructions) + choice.servers.filter(name => available.servers.includes(name)).length;
}
