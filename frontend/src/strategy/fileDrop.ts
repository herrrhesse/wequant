// Files dragged onto the strategy pages. With the code window open they load into it (an edit Ctrl+Z undoes); on the
// other strategy pages (the list, 新建, a form strategy) a dropped file starts a new code strategy. While these pages
// are open a file dropped anywhere in the window lands here: the browser never opens it in place of the app. Text
// dragged inside the page (e.g. a selection in the code box) is not a file and is left to the browser.
import { useEffect, useRef, useSyncExternalStore } from "react";

type Load = (files: File[]) => void;

let target: Load | null = null;
let dragging = false;
let unsaved = false;
let opened: string | null = null;
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());
const subscribe = (f: () => void) => {
  subs.add(f);
  return () => {
    subs.delete(f);
  };
};

/** Files are being dragged over the window. */
export const useDragging = () => useSyncExternalStore(subscribe, () => dragging);
/** The code window is open to take them. */
export const useHasCodeTarget = () => useSyncExternalStore(subscribe, () => target !== null);

/** The code window takes dropped files while it is on the page. */
export function useCodeDropTarget(load: Load) {
  const ref = useRef(load);
  ref.current = load;
  useEffect(() => {
    const fn: Load = (files) => ref.current(files);
    target = fn;
    emit();
    return () => {
      if (target === fn) target = null;
      emit();
    };
  }, []);
}

/** The form editor says whether it has unsaved changes, which a new strategy from a dropped file would replace. */
export function useUnsavedMark(on: boolean) {
  useEffect(() => {
    unsaved = on;
    return () => {
      unsaved = false;
    };
  }, [on]);
}
export const hasUnsaved = () => unsaved;

/** What the code window says when it opens on a strategy just made from a file. */
export function setOpenedNote(note: string) {
  opened = note;
}
export const peekOpenedNote = () => opened;
export function clearOpenedNote() {
  opened = null;
}

const isFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes("Files");

/** While mounted: dropped files go to the code window if one is open, else to onNew. */
export function useWindowFileDrop(onNew: Load) {
  const ref = useRef(onNew);
  ref.current = onNew;
  useEffect(() => {
    let depth = 0;
    const set = (v: boolean) => {
      if (dragging !== v) {
        dragging = v;
        emit();
      }
    };
    const enter = (e: DragEvent) => {
      if (!isFiles(e)) return;
      depth++;
      set(true);
    };
    const over = (e: DragEvent) => {
      if (!isFiles(e)) return;
      e.preventDefault();
      e.dataTransfer!.dropEffect = "copy";
      set(true);
    };
    const leave = (e: DragEvent) => {
      if (!isFiles(e)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) set(false);
    };
    const drop = (e: DragEvent) => {
      if (!isFiles(e)) return;
      e.preventDefault();
      depth = 0;
      set(false);
      const files = Array.from(e.dataTransfer!.files);
      if (files.length === 0) return;
      if (target) target(files);
      else ref.current(files);
    };
    const end = () => {
      depth = 0;
      set(false);
    };
    window.addEventListener("dragenter", enter);
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    window.addEventListener("dragend", end);
    return () => {
      window.removeEventListener("dragenter", enter);
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
      window.removeEventListener("dragend", end);
      end();
    };
  }, []);
}
