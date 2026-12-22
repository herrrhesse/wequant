// The name of a saved strategy whose meta.json could not be read when it was opened (meta_unreadable): the backend
// gives its id in place of the name, and an id must never be saved as a name.

interface Saved {
  id: string;
  name: string;
}

/** What the name field shows for what it holds (typed): once the name can be read, it takes the place of the id. A name
 * that was typed stays. */
export const shownName = (typed: string, saved: Saved | null): string => (saved && typed === saved.id ? saved.name : typed);

/** The name to save a new version with: null, which leaves the saved name as it is, while the id stands in for it. */
export const nameToSave = (name: string, saved: Saved | null): string | null => (saved && name === saved.id ? null : name);

/** What a copy of the strategy is named after: its name, or unnamed (what a new strategy is called) while the id stands
 * in for it. */
export const nameToCopy = (name: string, id: string | null, unnamed: string): string => (id !== null && name === id ? unnamed : name);
