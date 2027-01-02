/** Files in the browser's private storage that the user can take out. */

async function folder(path: string) {
  let at = await navigator.storage.getDirectory()
  for (const p of path.split('/').filter(Boolean)) at = await at.getDirectoryHandle(p)
  return at
}

export function save(file: Blob, name: string) {
  const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(file), download: name })
  a.click()
  // The browser may still be reading it for a while.
  setTimeout(() => URL.revokeObjectURL(a.href), 600_000)
}

export async function take(path: string, name: string) {
  const cut = path.lastIndexOf('/')
  save(await (await (await folder(path.slice(0, cut))).getFileHandle(path.slice(cut + 1))).getFile(), name)
}

const RECORDINGS = '/data/music/Recordings'
export interface Recorded { name: string; size: number; at: number }

export async function recordings(): Promise<Recorded[]> {
  const out: Recorded[] = []
  try {
    for await (const e of (await folder(RECORDINGS)).values()) {
      if (e.kind !== 'file' || e.name.endsWith('.part')) continue
      const f = await (e as FileSystemFileHandle).getFile()
      out.push({ name: e.name, size: f.size, at: f.lastModified })
    }
  } catch { /* Nothing has been recorded yet. */ }
  return out.sort((a, b) => b.at - a.at || a.name.localeCompare(b.name))
}
export const takeRecording = (name: string) => take(`${RECORDINGS}/${name}`, name)
export const deleteRecording = async (name: string) => (await folder(RECORDINGS)).removeEntry(name)
