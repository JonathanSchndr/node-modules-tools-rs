import { copyFile, mkdir, readdir } from 'node:fs/promises'
import { join } from 'node:path'

const src = join(process.cwd(), 'native')
const dest = process.cwd()

await mkdir(src, { recursive: true })
for (const name of await readdir(src)) {
  if (name.endsWith('.node') || name === 'index.js' || name === 'index.d.ts')
    await copyFile(join(src, name), join(dest, name))
}
