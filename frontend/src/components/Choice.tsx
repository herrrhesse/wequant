/** The keys of a table of names, in its order. */
function keysOf<T extends Readonly<Record<string, string>>>(names: T): Extract<keyof T, string>[] {
  const keys: Extract<keyof T, string>[] = [];
  for (const k in names) keys.push(k);
  return keys;
}

/** A select of a setting's values by a table of their names. The table takes its keys from the contract's type of the
 * setting (Record<the setting's type, string>): a value the backend does not accept, or one without a name, fails the
 * type check. */
export function Choice<T extends Readonly<Record<string, string>>>({ label, value, names, onChange }: { label: string; value: Extract<keyof T, string>; names: T; onChange: (v: Extract<keyof T, string>) => void }) {
  const keys = keysOf(names);
  return (
    <select className="select" aria-label={label} value={value} onChange={(e) => onChange(keys[e.target.selectedIndex]!)}>
      {keys.map((k) => (
        <option key={k} value={k}>
          {names[k]}
        </option>
      ))}
    </select>
  );
}
