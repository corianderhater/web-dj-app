// Copies the finished browser version into the website, next to this folder or where the
// first argument says. Nothing is published: that happens when the website is pushed.
import { cpSync, existsSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../..', import.meta.url))
const from = join(root, 'ui/dist-web')
const site = resolve(process.argv[2] ?? join(root, '../primordial-web'))
const to = join(site, 'public/tools/dj')
if (!existsSync(join(from, 'index.html'))) throw new Error('Build it first: npm run build:web')
if (!existsSync(join(site, 'public/_headers'))) throw new Error(`${site} does not look like the website: it has no public/_headers.`)
// Old files have other names, so they would pile up.
rmSync(to, { recursive: true, force: true })
cpSync(from, to, { recursive: true })
console.log(`Copied to ${to}`)
