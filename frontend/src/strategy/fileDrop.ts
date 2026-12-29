// Files dragged onto the strategy pages. With the code window open they load into it (an edit Ctrl+Z undoes); on
// 我的策略 they import (the import dialog); on the other strategy pages (新建, a form strategy) a dropped file starts a
// new code strategy. While these pages are open a file dropped anywhere in the window lands here: the browser never
// opens it in place of the app. Text dragged inside the page (e.g. a selection in the code box) is not a file and is
// left to the browser. The small stores below let any strategy page ask for the import dialog or a new code strategy,
// which the strategy page's file layer shows.
import { useEffect, useRef, useSyncExternalStore } from "react";
import type { ImportPreview } from "../api/types.gen";

type Load = (files: File[]) => void;
/** What takes a dropped file: the code window, or 我的策略's import. */
export type DropKind = "code" | "import";

let target: { kind: DropKind; load: Load } | null = null;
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
/** What on the page takes them, if anything (else a dropped file starts a new code strategy). */
export const useDropTarget = () => useSyncExternalStore(subscribe, () => target?.kind ?? null);

/** The code window (or 我的策略) takes dropped files while it is on the page. */
export function useDropTargetOf(kind: DropKind, load: Load) {
  const ref = useRef(load);
  ref.current = load;
  useEffect(() => {
    const t = { kind, load: (files: File[]) => ref.current(files) };
    target = t;
    emit();
    return () => {
      if (target === t) target = null;
      emit();
    };
  }, [kind]);
}

/** A strategy file's text, as the import preview and import take it (line breaks as in the file). */
export interface StrategyFileText {
  text: string;
  fileName: string;
}
/** The import dialog asked for: a file to preview (its preview, when the asker already has it), and a line above it. */
export interface ImportAsk extends StrategyFileText {
  preview?: ImportPreview;
  lead?: string;
}
/** A new code strategy asked for: its code and name, what the code window says, and the file it came from. */
export interface NewCodeAsk {
  text: string;
  name: string;
  said: string;
  file: string;
}
/** What was just imported, for 我的策略 to say and mark. */
export interface Imported {
  ids: string[];
  names: string[];
}

let importAsk: ImportAsk | null = null;
let newCodeAsk: NewCodeAsk | null = null;
let imported: Imported | null = null;
export const askImport = (x: ImportAsk | null) => ((importAsk = x), emit());
export const useImportAsk = () => useSyncExternalStore(subscribe, () => importAsk);
export const askNewCode = (x: NewCodeAsk | null) => ((newCodeAsk = x), emit());
export const useNewCodeAsk = () => useSyncExternalStore(subscribe, () => newCodeAsk);
export const setImported = (x: Imported | null) => ((imported = x), emit());
export const useImported = () => useSyncExternalStore(subscribe, () => imported);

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

/** What the editor says when it opens on a strategy just made from a file or a template. */
export function setOpenedNote(note: string) {
  opened = note;
}
export const peekOpenedNote = () => opened;
export function clearOpenedNote() {
  opened = null;
}

const isFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes("Files");

/** While mounted: dropped files go to the page's target (the code window, 我的策略) if there is one, else to onNew. */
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
      if (target) target.load(files);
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
