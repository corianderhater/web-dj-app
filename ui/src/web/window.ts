/** Stands in for `@tauri-apps/api/window` in the web version. A page has no title bar to colour. */
export const getCurrentWindow = () => ({ setTheme: async (_: 'light' | 'dark') => {} })
