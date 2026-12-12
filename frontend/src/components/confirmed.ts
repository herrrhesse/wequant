// window.confirm for the pages. In the desktop app's window (its dev window too) the dialog plugin replaces it with an
// async one that asks with the system's message box: it returns a Promise, which is truthy before it is awaited.

/** Whether the user said yes; no when the question could not be asked. */
export async function confirmed(question: string): Promise<boolean> {
  try {
    return (await (window.confirm(question) as boolean | Promise<boolean>)) === true;
  } catch {
    return false;
  }
}
