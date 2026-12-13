/** Picking another source in the automation form: the name, zone and steps stay; the prompt stays too unless it is still the old source's untouched example. */
export function switchSource<T extends { name: string; prompt: string; zoneId?: string | null }>(draft: T, fresh: T, oldExample: string): T {
  return { ...fresh, name: draft.name, zoneId: draft.zoneId ?? fresh.zoneId, prompt: draft.prompt === oldExample || !draft.prompt.trim() ? fresh.prompt : draft.prompt, steps: (draft as any).steps ?? (fresh as any).steps, enabled: (draft as any).enabled, maxPerHour: (draft as any).maxPerHour };
}
