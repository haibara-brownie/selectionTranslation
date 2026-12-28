import type { Provider } from "../lib/api";

// null tracks future remote additions. An explicit array (even all current IDs)
// is a fixed per-provider allow-list. Missing IDs remain selected for a later refresh.
export function inventory(p: Provider): string[] {
  return [...new Set([...p.manualModels, ...p.models].filter(id => id.trim()))];
}

export function visible(p: Provider): string[] {
  const enabled = p.visibleModels === null ? null : new Set(p.visibleModels);
  return inventory(p).filter(id => !enabled || enabled.has(id));
}

export function normalize(p: Provider) {
  const available = visible(p);
  if (!available.includes(p.model)) p.model = available[0] ?? "";
}

export function draftOf(p: Provider): Provider {
  const next = { ...p, models: [...p.models], manualModels: [...(p.manualModels ?? [])],
    visibleModels: p.visibleModels ? [...p.visibleModels] : null };
  if (p.model && !inventory(next).includes(p.model)) next.manualModels.push(p.model);
  normalize(next);
  return next;
}

export function addManual(p: Provider, raw: string) {
  const id = raw.trim();
  if (!id) return;
  if (!p.manualModels.includes(id)) p.manualModels.push(id);
  if (p.visibleModels && !p.visibleModels.includes(id)) p.visibleModels.push(id);
  p.model = id;
}

export function refreshed(p: Provider, ids: string[]) {
  const next = draftOf(p);
  next.models = [...new Set(ids.filter(id => id.trim()))];
  normalize(next);
  return next;
}

export function toggle(p: Provider, id: string, on: boolean) {
  const ids = new Set(p.visibleModels ?? inventory(p));
  if (on) ids.add(id);
  else ids.delete(id);
  p.visibleModels = [...ids];
  normalize(p);
}
