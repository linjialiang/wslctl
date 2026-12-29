import { readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, normalize, relative, sep } from 'node:path'
import { navigation } from '../docs/.vitepress/navigation.mjs'

const errors = []
const pages = new Set(['docs/index.md', 'docs/zh/index.md'])
for (const chinese of [false, true]) {
  for (const section of navigation(chinese).sidebar) {
    for (const { link } of section.items) {
      const path = 'docs' + link + (link.endsWith('/') ? 'index.md' : '.md')
      if (pages.has(path)) errors.push('Duplicate route ' + path)
      pages.add(path)
    }
  }
}

for (const path of readdirSync('docs', { recursive: true })) {
  const route = path.split(sep).join('/')
  if (route.startsWith('.vitepress/') || !route.endsWith('.md')) continue
  if (!pages.has('docs/' + route)) errors.push('Page missing from navigation ' + route)
}

const rootFiles = ['README.md', 'README-CN.md', 'AGENTS.md', 'AGENTS-CN.md', 'CHANGELOG.md']
for (const path of [...rootFiles, ...pages]) {
  if (!statSync(path, { throwIfNoEntry: false })?.isFile()) {
    errors.push('Missing file ' + path)
    continue
  }
  const text = readFileSync(path, 'utf8')
  const chinese = path.includes('/zh/') || path.endsWith('-CN.md')
  if (chinese && !/\p{Script=Han}/u.test(text)) errors.push('Missing Chinese content ' + path)
  if (path.startsWith('AGENTS')) {
    const lines = text.trim().split(/\r?\n/)
    const entryPoints = chinese ? ['README-CN.md', 'AGENTS.md'] : ['README.md', 'AGENTS-CN.md']
    for (const line of lines) {
      const link = /^- \[([^\]]+)\]\(([^)]+)\)$/.exec(line)
      if (link && entryPoints.includes(link[2])) continue
      if (link && pages.has(link[2]) && link[2].startsWith('docs/zh/') === chinese) continue
      errors.push(path + ' must contain only links to the matching handbook and entry points: ' + line)
    }
  }

  const body = text.replace(/^(?:```|~~~)[\s\S]*?^(?:```|~~~)\s*$/gm, '')
  for (const match of body.matchAll(/\[[^\]]*\]\(([^)\s]+)\)/g)) {
    const target = match[1].split(/[?#]/)[0]
    if (!target || /^(?:https?:|mailto:)/.test(target)) continue
    const base = target.startsWith('/') ? 'docs' : dirname(path)
    let local = normalize(join(base, decodeURIComponent(target)))
    if (local.endsWith(sep)) local += 'index.md'
    if (!/\.[^./\\]+$/.test(local)) local += '.md'
    if (relative('.', local).startsWith('..') || !statSync(local, { throwIfNoEntry: false })?.isFile()) {
      errors.push(path + ' links to missing file ' + target)
    }
  }
}
if (errors.length) {
  console.error(errors.join('\n'))
  process.exitCode = 1
} else {
  console.log('Checked ' + pages.size / 2 + ' bilingual page pairs and repository entry points.')
}
