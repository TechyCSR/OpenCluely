/**
 * Safely deep-clones Svelte 5 `$state` proxy objects and plain JSON settings trees
 * without throwing `DataCloneError` in WebView2 `structuredClone`.
 */
export function clonePlain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}
