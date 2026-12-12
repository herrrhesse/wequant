import type { Plugin } from "vite";

/** The desktop app's version: [workspace.package] version in the root Cargo.toml. */
export function appVersion(): string;
/** Vite plugin: at build time, the npm packages in the bundle with their licenses, as JSON in `out`. */
export function npmLicenses(out: string): Plugin;
