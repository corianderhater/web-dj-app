// Serves ui/dist-web on this computer the way the website does, for trying it out.
import { createReadStream, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { extname, join, normalize } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../../ui/dist-web', import.meta.url))
const port = Number(process.env.PORT ?? 5190)
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.svg': 'image/svg+xml' }

createServer((q, r) => {
  const path = normalize(decodeURIComponent(new URL(q.url, 'http://x').pathname))
  const file = join(root, path.endsWith('\\') || path.endsWith('/') ? join(path, 'index.html') : path)
  let size
  try {
    const s = statSync(file)
    if (!s.isFile() || !file.startsWith(root)) throw new Error()
    size = s.size
  } catch {
    r.writeHead(404).end('Not found')
    return
  }
  r.writeHead(200, {
    'content-type': TYPES[extname(file)] ?? 'application/octet-stream', 'content-length': size, 'cache-control': 'no-store',
    'cross-origin-opener-policy': 'same-origin', 'cross-origin-embedder-policy': 'require-corp',
  })
  createReadStream(file).pipe(r)
}).listen(port, '127.0.0.1', () => console.log(`Offline DJ is at http://localhost:${port}/`))
