/** name as a file name every system takes: without the characters Windows refuses, no dot or blank at the ends, and no
 * longer than Linux takes (255 bytes, of which 200 here). "" where nothing is left, or a name Windows keeps for itself. */
export function fileName(name: string): string {
  // eslint-disable-next-line no-control-regex
  const taken = name.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "");
  let [cut, bytes] = ["", 0];
  for (const c of taken) {
    bytes += new TextEncoder().encode(c).length;
    if (bytes > 200) break;
    cut += c;
  }
  cut = cut.trim().replace(/[. ]+$/, "");
  return /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(cut) ? "" : cut;
}
