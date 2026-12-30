// The strategy page's unsaved draft as the other pages see it (选股 and 回测 can run it): its settings, its name, the
// saved strategy it started from, and how many errors the strategy page's last check found. A draft that is not
// complete yet is never sent from those pages (the backend would refuse it); they say what is missing instead, as the
// strategy page does, with a way back to it.
//
// The draft of the strategy open last is under PAGE_DRAFT. What was changed in others and not saved is kept under
// PARKED, one draft for each strategy and one for a new strategy, until it is saved or given up.
import type { StrategySpec } from "../api/types.gen";
import { href } from "../router.ts";

export const PAGE_DRAFT = "wequant.strategy.draft";
const PARKED = "wequant.strategy.drafts";
/** How many are kept beside the open one; the one left longest ago goes first. */
const MOST = 20;

export interface PageDraft {
  /** The saved strategy the draft started from; null: a new strategy. */
  id: string | null;
  spec: StrategySpec;
  name: string;
  /** Errors the strategy page's last check found (absent: not checked yet). */
  errors?: number;
  /** A code strategy's text as typed; spec is then the strategy of its last text without errors. */
  code?: string;
  /** false: as it is saved. Absent (a draft of before 2026-12-30): not known, so taken for changed. */
  dirty?: boolean;
}

/** A draft's settings without a weight formula that its weighting does not use. The strategy page once left one there,
 * which the backend refuses and the page did not show: such a draft is good again as it is. */
export function mendedDraft(spec: StrategySpec): StrategySpec {
  return spec?.formula && spec.weighting !== "formula" ? { ...spec, formula: null } : spec;
}

const isDraft = (v: PageDraft | null | undefined): v is PageDraft => !!v && typeof v === "object" && typeof v.spec === "object" && v.spec !== null;

function read<T>(key: string): T | null {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") as T | null;
  } catch {
    return null;
  }
}

/** Those kept beside the open one, the one left last at the end. */
function readParked(): PageDraft[] {
  const all = read<PageDraft[]>(PARKED);
  return Array.isArray(all) ? all.filter(isDraft) : [];
}

function writeParked(all: PageDraft[]) {
  try {
    if (all.length > 0) localStorage.setItem(PARKED, JSON.stringify(all.slice(-MOST)));
    else localStorage.removeItem(PARKED);
  } catch {
    // storage unavailable
  }
}

function mended(v: PageDraft | null): PageDraft | null {
  if (!isDraft(v)) return null;
  const spec = mendedDraft(v.spec);
  // The mended error was one of those counted.
  return spec === v.spec ? v : { ...v, spec, errors: v.errors ? v.errors - 1 : v.errors };
}

/** Whether there is something to lose: an untouched blank strategy (or empty code) is nothing to go on with. */
export function hasChanges(d: PageDraft): boolean {
  if (d.id !== null) return d.dirty !== false;
  if (typeof d.code === "string") return d.code.trim() !== "" && d.code.replace(/\s/g, "") !== "{}";
  return (d.spec.filters ?? []).length > 0 || (d.spec.factors ?? []).length > 0;
}

/** The draft of the strategy open last. */
export const readPageDraft = (): PageDraft | null => mended(read<PageDraft>(PAGE_DRAFT));

/** The draft the browser has of this strategy (null: of a new one). */
export function draftOf(id: string | null): PageDraft | null {
  const open = readPageDraft();
  return open?.id === id ? open : mended(readParked().find((d) => d.id === id) ?? null);
}

/** The strategies with changes not saved (null: a new one). */
export function changedDrafts(): (string | null)[] {
  const open = readPageDraft();
  return [...(open && hasChanges(open) ? [open.id] : []), ...readParked().map((d) => d.id)];
}

/** Makes this the draft of the strategy open last. What was changed in the one before stays, beside it. */
export function writePageDraft(d: PageDraft) {
  const before = readPageDraft();
  const parked = readParked();
  const rest = parked.filter((p) => p.id !== d.id && p.id !== before?.id);
  const leaves = !!before && before.id !== d.id;
  if (leaves && hasChanges(before)) rest.push(before);
  if (leaves || rest.length !== parked.length) writeParked(rest);
  try {
    localStorage.setItem(PAGE_DRAFT, JSON.stringify(d));
  } catch {
    // storage unavailable: the draft lasts for this visit
  }
}

/** Forgets the draft of this strategy, as it was saved or given up. */
export function dropDraft(id: string | null) {
  if (readPageDraft()?.id === id) localStorage.removeItem(PAGE_DRAFT);
  const parked = readParked();
  const rest = parked.filter((d) => d.id !== id);
  if (rest.length !== parked.length) writeParked(rest);
}

/** Changes the draft of this strategy, open or not; to null: it goes. */
export function changeDraft(id: string | null, change: (draft: PageDraft) => PageDraft | null) {
  const open = readPageDraft()?.id === id;
  const draft = draftOf(id);
  if (!draft) return;
  dropDraft(id);
  const next = change(draft);
  if (next && open) writePageDraft(next);
  else if (next) writeParked([...readParked().filter((d) => d.id !== next.id), next]);
}

/** No enabled factor: nothing to rank, so a hold count cannot be met (the strategy page asks without one). */
export const hasNoFactors = (spec: StrategySpec) => !(spec.factors ?? []).some((f) => f.enabled !== false);

export interface DraftGap {
  title: string;
  text: string;
  /** The strategy page on this draft. */
  fix: string;
}

/** What keeps the draft from being screened or backtested yet; null when it can be. */
export function draftGap(d: PageDraft | null): DraftGap | null {
  if (!d) return null;
  const fix = d.id ? href.strategy(d.id) : href.draftStrategy();
  if (hasNoFactors(d.spec)) return { title: "这个草稿还没有打分因子", text: "在策略页添加一个打分因子，才能排出入选名单、选股和回测。", fix };
  if (d.errors) return { title: `这个草稿还有 ${d.errors} 处要改`, text: "在策略页改好标出来的地方，才能选股和回测。", fix };
  return null;
}
