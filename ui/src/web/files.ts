/** Folders from `<input webkitdirectory>`, for browsers that cannot open real ones. They look
 *  like those to the disk thread, but can only be read. */

export type AnyFile = Pick<FileSystemFileHandle, 'kind' | 'name' | 'getFile' | 'createWritable'>
export interface AnyFolder {
  readonly kind: 'directory'; readonly name: string
  getDirectoryHandle(name: string, o?: { create?: boolean }): Promise<AnyFolder>
  getFileHandle(name: string, o?: { create?: boolean }): Promise<AnyFile>
  removeEntry(name: string): Promise<void>
  values(): AsyncIterable<{ kind: 'file' | 'directory'; name: string }>
}

const missing = () => new DOMException('not there', 'NotFoundError')
const refused = () => new DOMException('read only', 'NotAllowedError')

export class FileFolder implements AnyFolder {
  readonly kind = 'directory'
  #inside = new Map<string, FileFolder | File>()
  constructor(readonly name: string) {}

  static of(files: File[]) {
    const root = new FileFolder('')
    for (const f of files) {
      // The first part is the name of the chosen folder.
      const path = f.webkitRelativePath.split('/').slice(1, -1)
      let at: FileFolder = root
      for (const p of path) {
        let next = at.#inside.get(p)
        if (!(next instanceof FileFolder)) at.#inside.set(p, (next = new FileFolder(p)))
        at = next
      }
      at.#inside.set(f.name, f)
    }
    return root
  }

  async getDirectoryHandle(name: string, o?: { create?: boolean }) {
    const f = this.#inside.get(name)
    if (f instanceof FileFolder) return f
    throw f ? new DOMException('a file', 'TypeMismatchError') : o?.create ? refused() : missing()
  }
  async getFileHandle(name: string, o?: { create?: boolean }): Promise<AnyFile> {
    const f = this.#inside.get(name)
    if (f instanceof File) return { kind: 'file', name, getFile: async () => f, createWritable: async () => { throw refused() } }
    throw f ? new DOMException('a folder', 'TypeMismatchError') : o?.create ? refused() : missing()
  }
  async removeEntry() { throw refused() }
  async *values() {
    for (const [name, f] of this.#inside) yield { kind: f instanceof FileFolder ? 'directory' as const : 'file' as const, name }
  }
}
