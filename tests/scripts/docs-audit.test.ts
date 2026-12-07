import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'

import {
  collectDeclaredIdentifiers,
  DEFAULT_CONFIG,
  diffAgainstBaseline,
  expandBraces,
  extractApiNames,
  extractPaths,
  findingKey,
  loadConfig,
  looksLikePath,
  needsTrailer,
  resolvePath,
  routeFromPageFile,
  routeMentionRegex,
  runAudit,
  type AuditConfig,
  type Baseline,
  type Finding,
} from '../../scripts/docs-audit.ts'

/** A virtual repository: we test resolution, not the real tree. */
const FILES = [
  'src/daemon/api.ts',
  'src/daemon/serve.ts',
  'src/registry/check.ts',
  'web/src/lib/api.ts',
  'app/(group)/items/page.tsx',
  'app/(group)/items/[itemId]/page.tsx',
]
const FILE_SET = new Set(FILES)

const temps: string[] = []
afterEach(() => {
  for (const d of temps.splice(0)) fs.rmSync(d, { recursive: true, force: true })
})

/** Creates a throwaway repository with the given files. */
function makeRepo(files: Record<string, string>): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'docs-audit-'))
  temps.push(dir)
  for (const [rel, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true })
    fs.writeFileSync(path.join(dir, rel), text)
  }
  return dir
}

/** git with a neutral identity and no signing, so the user's global config does not leak in. */
function git(dir: string, args: string[], env: Record<string, string> = {}): string {
  return execFileSync('git', ['-c', 'commit.gpgsign=false', '-c', 'init.defaultBranch=main', ...args], {
    cwd: dir,
    encoding: 'utf8',
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: 'Test',
      GIT_AUTHOR_EMAIL: 'test@example.com',
      GIT_COMMITTER_NAME: 'Test',
      GIT_COMMITTER_EMAIL: 'test@example.com',
      ...env,
    },
  }).trim()
}

const CONFIG: AuditConfig = {
  ...DEFAULT_CONFIG,
  docsDir: 'docs/functional',
  extraDocsDirs: ['docs/architecture'],
  codeDirs: ['src'],
  domainPrefixes: ['src/'],
  modulePatterns: ['^src/[^/]+/[^/]+\\.ts$'],
  pagePatterns: [],
  moduleDocExempt: { 'src/util/cn.ts': 'layout helper, no product behaviour' },
}

describe('expandBraces', () => {
  it('expands a brace group of files', () => {
    expect(expandBraces('daemon/{api,serve}.ts')).toEqual(['daemon/api.ts', 'daemon/serve.ts'])
  })

  it('leaves a token without braces as is', () => {
    expect(expandBraces('src/daemon/api.ts')).toEqual(['src/daemon/api.ts'])
  })
})

describe('looksLikePath', () => {
  it('accepts a repository file path', () => {
    expect(looksLikePath('src/daemon/api.ts')).toBe(true)
    expect(looksLikePath('app/(group)/items/page.tsx')).toBe(true)
    expect(looksLikePath('crates/porter/src/paths.rs')).toBe(true)
    expect(looksLikePath('crates/porter/Cargo.toml')).toBe(true)
  })

  it('rejects routes, URLs, home paths, prose and bare names', () => {
    expect(looksLikePath('/api/snapshot')).toBe(false)
    expect(looksLikePath('https://example.com/a.ts')).toBe(false)
    expect(looksLikePath('~/Library/Logs/porter/daemon.log')).toBe(false)
    expect(looksLikePath('src daemon.ts')).toBe(false)
    expect(looksLikePath('api.ts')).toBe(false) // no slash — not a path
    expect(looksLikePath('src/daemon')).toBe(false) // no extension
  })
})

describe('extractPaths', () => {
  it('takes backtick tokens only and expands brace groups', () => {
    const md = 'See `src/registry/check.ts` and `src/daemon/{api,serve}.ts`, but not src/plain.ts'
    expect(extractPaths(md).sort()).toEqual(['src/daemon/api.ts', 'src/daemon/serve.ts', 'src/registry/check.ts'])
  })
})

describe('extractApiNames', () => {
  it('takes the name from a backtick call', () => {
    expect(extractApiNames('Calls `checkRegistry(text)` and `goneFunction()`.').sort()).toEqual([
      'checkRegistry',
      'goneFunction',
    ])
  })

  it('skips method calls and keywords', () => {
    expect(extractApiNames('`supervisor.start(p, s)` `if (x)` `map.get(key)`')).toEqual([])
  })

  it('takes the last segment of a Rust path call', () => {
    expect(extractApiNames('`PorterPaths::from_env()` and `paths::daemon_port()`').sort()).toEqual([
      'daemon_port',
      'from_env',
    ])
  })

  it('does not fire on a name without parentheses', () => {
    expect(extractApiNames('field `canStop` and module `src/daemon/api.ts`')).toEqual([])
  })
})

describe('resolvePath', () => {
  it('resolves an exact match', () => {
    expect(resolvePath('src/daemon/api.ts', FILES, FILE_SET)).toEqual({ kind: 'resolved', file: 'src/daemon/api.ts' })
  })

  it('resolves a shortened path by its unique suffix', () => {
    expect(resolvePath('daemon/serve.ts', FILES, FILE_SET)).toEqual({ kind: 'resolved', file: 'src/daemon/serve.ts' })
  })

  it('resolves a differently named dynamic segment', () => {
    expect(resolvePath('app/(group)/items/[id]/page.tsx', FILES, FILE_SET)).toEqual({
      kind: 'resolved',
      file: 'app/(group)/items/[itemId]/page.tsx',
    })
  })

  it('does NOT guess when a suffix matches several files', () => {
    expect(resolvePath('lib/api.ts', [...FILES, 'src/lib/api.ts'], new Set([...FILES, 'src/lib/api.ts']))).toEqual({
      kind: 'ambiguous',
      candidates: ['web/src/lib/api.ts', 'src/lib/api.ts'],
    })
  })

  it('does NOT resolve a deleted file — that is the point of the check', () => {
    expect(resolvePath('src/daemon/gone.ts', FILES, FILE_SET)).toEqual({ kind: 'missing' })
  })
})

describe('collectDeclaredIdentifiers', () => {
  it('sees declarations, imports, destructuring and class methods, but not comments', () => {
    const dir = makeRepo({
      'src/sample.ts': [
        "import { useState } from 'react'",
        "import { checkRegistry as check } from './check'",
        'export function reconcile() {}',
        'const [selected, setSelected] = useState(null)',
        'const { snapshot } = deps',
        'class Supervisor {',
        '  async start(p: Project, s: Service): Promise<Result> {',
        '  }',
        '}',
        '// Replaces the old launchAgentLegacy.',
      ].join('\n'),
    })
    const known = collectDeclaredIdentifiers(['src/sample.ts'], dir, ['src'])

    expect(known.has('reconcile')).toBe(true)
    expect(known.has('check')).toBe(true)
    expect(known.has('setSelected')).toBe(true)
    expect(known.has('snapshot')).toBe(true)
    expect(known.has('start')).toBe(true)
    // The key point: a name left only in a comment is not alive.
    expect(known.has('launchAgentLegacy')).toBe(false)
  })

  it('reads Rust declarations: fn, types, consts, modules, use lists', () => {
    const dir = makeRepo({
      'crates/demo/src/sample.rs': [
        'use std::path::{Path, PathBuf as Buf};',
        'pub mod paths;',
        'pub(crate) const DEFAULT_PORT: u16 = 7722;',
        'static GREETING: &str = "hi";',
        'pub struct DemoPaths { home: Buf }',
        'pub enum DemoCode { Ok = 0 }',
        'pub trait Probe {}',
        'type Alias = u8;',
        'impl DemoPaths {',
        '    pub fn from_env() -> Self { todo!() }',
        '    pub async fn refresh(&self) {}',
        '    pub(crate) unsafe fn raw_handle(&self) {}',
        '}',
        'pub const fn daemon_port() -> u16 { 7722 }',
        'macro_rules! say { () => {} }',
        '// Replaces the old legacy_lookup.',
      ].join('\n'),
    })
    const known = collectDeclaredIdentifiers(['crates/demo/src/sample.rs'], dir, ['crates'])

    for (const name of [
      'Path',
      'Buf',
      'paths',
      'DEFAULT_PORT',
      'GREETING',
      'DemoPaths',
      'DemoCode',
      'Probe',
      'Alias',
      'from_env',
      'refresh',
      'raw_handle',
      'daemon_port',
      'say',
    ]) {
      expect(known.has(name), name).toBe(true)
    }
    expect(known.has('legacy_lookup')).toBe(false)
  })
})

describe('routeFromPageFile / routeMentionRegex', () => {
  it('drops route groups and the page.tsx suffix', () => {
    expect(routeFromPageFile('app/(group)/items/[itemId]/page.tsx')).toBe('/items/[itemId]')
    expect(routeFromPageFile('app/page.tsx')).toBe('/')
  })

  it('matches any placeholder form and requires the full route', () => {
    const re = routeMentionRegex('/items/[itemId]')!
    expect(re.test('page `/items/[id]`')).toBe(true)
    expect(re.test('page `/items/:id`')).toBe(true)
    expect(re.test('`app/items/{page,layout}.tsx`')).toBe(false)
    expect(re.test('`/items/[id]/edit`')).toBe(false)
  })

  it('does not check the root route — it would match everywhere', () => {
    expect(routeMentionRegex('/')).toBeNull()
  })
})

describe('findingKey', () => {
  it('does not depend on the note', () => {
    const base = { check: 'api' as const, doc: 'docs/functional/a.md', target: 'foo' }
    expect(findingKey({ ...base })).toBe(findingKey({ ...base }))
  })

  it('distinguishes commits for drift — otherwise a doc ↔ file pair would go silent forever', () => {
    const a = { check: 'drift' as const, doc: 'docs/functional/a.md', target: 'src/x.ts', sha: 'aaa' }
    expect(findingKey(a)).not.toBe(findingKey({ ...a, sha: 'bbb' }))
  })
})

describe('diffAgainstBaseline', () => {
  const baseline: Baseline = {
    entries: [
      { check: 'api', doc: 'docs/functional/a.md', target: 'oldName' },
      { check: 'module', doc: null, target: 'src/x.ts' },
    ],
  }
  const finding = (over: Partial<Finding>): Finding => ({
    check: 'api',
    doc: 'docs/functional/a.md',
    target: 'oldName',
    note: 'n/a',
    ...over,
  })

  it('stays quiet about findings already in the baseline', () => {
    expect(diffAgainstBaseline([finding({})], baseline).fresh).toHaveLength(0)
  })

  it('a closed old finding does NOT pay for a new one — the baseline is a list, not a counter', () => {
    const { fresh, stale } = diffAgainstBaseline(
      [finding({ target: 'newName' }), finding({ check: 'module', doc: null, target: 'src/x.ts' })],
      baseline,
    )
    expect(fresh.map((f) => f.target)).toEqual(['newName'])
    expect(stale.map((e) => e.target)).toEqual(['oldName'])
  })
})

describe('needsTrailer', () => {
  const domain = { domainPrefixes: ['src/', 'web/src/'], domainFiles: ['schema/port-registry.v1.json'] }

  it('domain code and the schema need a trailer', () => {
    expect(needsTrailer(['src/daemon/api.ts'], domain)).toBe(true)
    expect(needsTrailer(['web/src/App.tsx'], domain)).toBe(true)
    expect(needsTrailer(['schema/port-registry.v1.json'], domain)).toBe(true)
  })

  it('tests, scripts and docs do not', () => {
    expect(needsTrailer(['tests/registry.test.ts', 'scripts/docs-audit.ts', 'docs/PASSPORT.md'], domain)).toBe(false)
  })

  it('a mixed commit needs one if any file is in the domain; an empty commit does not', () => {
    expect(needsTrailer(['README.md', 'src/cli.ts'], domain)).toBe(true)
    expect(needsTrailer([], domain)).toBe(false)
  })
})

describe('runAudit on a throwaway repository', () => {
  const code = {
    'src/daemon/api.ts': 'export function createApi() {}\n',
    'src/daemon/poller.ts': 'export class Poller {}\n',
    'src/util/cn.ts': 'export const cn = () => ""\n',
  }

  it('reports a dead path, an unknown function and an undocumented module', () => {
    const root = makeRepo({
      ...code,
      'docs/functional/a.md': 'Uses `src/daemon/api.ts`, `createApi()`, `removedThing()` and `src/daemon/gone.ts`.\n',
    })
    const { findings } = runAudit(root, CONFIG)
    const got = findings.map((f) => `${f.check}:${f.target}`).sort()
    expect(got).toEqual(['api:removedThing', 'module:src/daemon/poller.ts', 'path:src/daemon/gone.ts'])
  })

  it('reads extra doc directories, and an exempt module is not reported', () => {
    const root = makeRepo({ ...code, 'docs/architecture/c3.md': 'Components: `src/daemon/api.ts`, `src/daemon/poller.ts`.\n' })
    const { findings } = runAudit(root, CONFIG)
    expect(findings).toEqual([])
  })

  it('reports drift when a referenced file is committed after the doc', () => {
    const root = makeRepo({ ...code, 'docs/architecture/c3.md': 'Components: `src/daemon/api.ts`, `src/daemon/poller.ts`.\n' })
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'], { GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' })
    fs.appendFileSync(path.join(root, 'src/daemon/api.ts'), '// change\n')
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'change api'], { GIT_COMMITTER_DATE: '2026-02-01T00:00:00Z' })
    const drift = runAudit(root, CONFIG).findings.filter((f) => f.check === 'drift')
    expect(drift.map((f) => `${f.doc} → ${f.target}`)).toEqual(['docs/architecture/c3.md → src/daemon/api.ts'])
  })

  it('compares commit times as instants, not as strings with different time zones', () => {
    // A doc committed in UTC+3 and a file committed later in UTC: as strings
    // "T21:00:00+00:00" sorts before "T23:30:00+03:00", yet 21:00 UTC is
    // after 20:30 UTC. GitHub's merge commits are UTC; local commits are not.
    const docs = { ...code, 'docs/architecture/c3.md': 'Components: `src/daemon/api.ts`, `src/daemon/poller.ts`.\n' }

    const later = makeRepo(docs)
    git(later, ['init', '-q'])
    git(later, ['add', '.'])
    git(later, ['commit', '-q', '-m', 'docs'], { GIT_COMMITTER_DATE: '2026-01-01T23:30:00+03:00' })
    fs.appendFileSync(path.join(later, 'src/daemon/api.ts'), '// change\n')
    git(later, ['commit', '-qam', 'change api'], { GIT_COMMITTER_DATE: '2026-01-01T21:00:00+00:00' })
    const drift = runAudit(later, CONFIG).findings.filter((f) => f.check === 'drift')
    expect(drift.map((f) => f.target)).toEqual(['src/daemon/api.ts'])

    // And the other way round: the file is earlier in real time, so no drift.
    const earlier = makeRepo(docs)
    git(earlier, ['init', '-q'])
    git(earlier, ['add', 'src'])
    git(earlier, ['commit', '-q', '-m', 'code'], { GIT_COMMITTER_DATE: '2026-01-01T22:00:00+03:00' })
    git(earlier, ['add', '.'])
    git(earlier, ['commit', '-q', '-m', 'docs'], { GIT_COMMITTER_DATE: '2026-01-01T20:00:00+00:00' })
    expect(runAudit(earlier, CONFIG).findings.filter((f) => f.check === 'drift')).toEqual([])
  })

  it('a commit just after local midnight is compared in real time, not by its local date', () => {
    // 00:10 on Jan 2 in UTC+3 is 21:10 UTC on Jan 1, before the doc at 22:00 UTC.
    const root = makeRepo({ ...code, 'docs/architecture/c3.md': 'Components: `src/daemon/api.ts`, `src/daemon/poller.ts`.\n' })
    git(root, ['init', '-q'])
    git(root, ['add', 'src'])
    git(root, ['commit', '-q', '-m', 'code'], { GIT_COMMITTER_DATE: '2026-01-02T00:10:00+03:00' })
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'docs'], { GIT_COMMITTER_DATE: '2026-01-01T22:00:00+00:00' })
    expect(runAudit(root, CONFIG).findings.filter((f) => f.check === 'drift')).toEqual([])
  })

  describe('merges', () => {
    const docText = 'Components: `src/daemon/api.ts`, `src/daemon/poller.ts`.\n'

    /** main: code at T0; branch: doc at T2; main: api.ts changed at `mainChange`; branch merges main at T4. */
    function mergedRepo(mainChange: string, resolveDoc: boolean): string {
      const root = makeRepo({ ...code, 'docs/architecture/c3.md': docText })
      git(root, ['init', '-q'])
      git(root, ['add', 'src'])
      git(root, ['commit', '-q', '-m', 'code'], { GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' })
      git(root, ['checkout', '-q', '-b', 'feature'])
      git(root, ['add', '.'])
      git(root, ['commit', '-q', '-m', 'docs on the branch'], { GIT_COMMITTER_DATE: '2026-01-02T00:00:00Z' })
      git(root, ['checkout', '-q', 'main'])
      fs.appendFileSync(path.join(root, 'src/daemon/api.ts'), '// main change\n')
      git(root, ['commit', '-qam', 'change api on main'], { GIT_COMMITTER_DATE: mainChange })
      git(root, ['checkout', '-q', 'feature'])
      git(root, ['merge', '--no-ff', '--no-commit', 'main'], { GIT_COMMITTER_DATE: '2026-01-04T00:00:00Z' })
      if (resolveDoc) {
        // The merge itself updates the doc, as a conflict resolution would.
        fs.appendFileSync(path.join(root, 'docs/architecture/c3.md'), 'Checked against the merged api.ts.\n')
        git(root, ['add', 'docs/architecture/c3.md'])
      }
      git(root, ['commit', '-q', '-m', 'merge main'], { GIT_COMMITTER_DATE: '2026-01-04T00:00:00Z' })
      return root
    }
    const drift = (root: string) =>
      runAudit(root, CONFIG).findings.filter((f) => f.check === 'drift').map((f) => `${f.doc} → ${f.target}`)

    it('code brought in by a merge but older than the doc is no drift', () => {
      expect(drift(mergedRepo('2026-01-01T12:00:00Z', false))).toEqual([])
    })

    it('a doc edited in the merge commit itself counts as touched by the merge', () => {
      expect(drift(mergedRepo('2026-01-03T00:00:00Z', true))).toEqual([])
    })

    it('newer code brought in by a merge that leaves the doc alone is real drift', () => {
      // The doc was written before api.ts changed on main and nobody re-read it.
      expect(drift(mergedRepo('2026-01-03T00:00:00Z', false))).toEqual(['docs/architecture/c3.md → src/daemon/api.ts'])
    })
  })

  it('reports a domain commit without a trailer and accepts one with it, even after Co-Authored-By', () => {
    const root = makeRepo({ ...code, 'docs/architecture/c3.md': 'Components: `src/daemon/api.ts`, `src/daemon/poller.ts`.\n' })
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'])
    const since = git(root, ['rev-parse', 'HEAD'])

    fs.appendFileSync(path.join(root, 'src/daemon/api.ts'), '// a\n')
    git(root, ['commit', '-qam', 'no trailer'])
    const bare = git(root, ['rev-parse', 'HEAD'])

    fs.appendFileSync(path.join(root, 'src/daemon/api.ts'), '// b\n')
    git(root, ['commit', '-qam', 'with trailer\n\nDocs-Touch: docs/architecture/c3.md\nDocs-Touch: ?\nCo-Authored-By: X <x@example.com>'])

    fs.appendFileSync(path.join(root, 'README.md'), 'readme\n')
    git(root, ['add', '.'])
    git(root, ['commit', '-qm', 'outside the domain'])

    const trailer = runAudit(root, { ...CONFIG, trailerSince: since }).findings.filter((f) => f.check === 'trailer')
    expect(trailer.map((f) => f.target)).toEqual([bare.slice(0, 12)])
  })
})

describe('trailerSince that cannot be reached', () => {
  const code = { 'src/daemon/api.ts': 'export function createApi() {}\n' }

  it('an unknown commit is an error, not silence', () => {
    const root = makeRepo(code)
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'])
    const { errors, findings } = runAudit(root, { ...CONFIG, trailerSince: 'deadbeefdeadbeefdeadbeefdeadbeefdeadbeef' })
    expect(errors).toHaveLength(1)
    expect(errors[0]).toMatch(/is not a commit in this repository/)
    expect(findings.filter((f) => f.check === 'trailer')).toEqual([])
  })

  it('a commit squashed or rebased out of the branch is an error too', () => {
    const root = makeRepo(code)
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'])
    git(root, ['checkout', '-q', '-b', 'feature'])
    fs.appendFileSync(path.join(root, 'src/daemon/api.ts'), '// feature\n')
    git(root, ['commit', '-qam', 'feature work'])
    const gone = git(root, ['rev-parse', 'HEAD'])
    git(root, ['checkout', '-q', 'main'])
    // The object still exists, but main no longer contains it — as after a squash merge.
    const { errors } = runAudit(root, { ...CONFIG, trailerSince: gone })
    expect(errors).toHaveLength(1)
    expect(errors[0]).toMatch(/is not an ancestor of HEAD/)
  })

  it('a reachable commit gives no error', () => {
    const root = makeRepo(code)
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'])
    expect(runAudit(root, { ...CONFIG, trailerSince: git(root, ['rev-parse', 'HEAD']) }).errors).toEqual([])
  })
})

describe('extraDocFiles', () => {
  it('checks single root documents and reports their drift', () => {
    const root = makeRepo({
      'src/daemon/api.ts': 'export function createApi() {}\n',
      'src/daemon/poller.ts': 'export class Poller {}\n',
      'SECURITY.md': 'Guards live in `src/daemon/api.ts`; see `createApi()` and `src/daemon/gone.ts`.\n',
      'NOT-CHECKED.md': 'Mentions `src/daemon/also-gone.ts`.\n',
    })
    const config = { ...CONFIG, extraDocFiles: ['SECURITY.md'], modulePatterns: [] }
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'], { GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' })
    fs.appendFileSync(path.join(root, 'src/daemon/api.ts'), '// change\n')
    git(root, ['commit', '-qam', 'change api'], { GIT_COMMITTER_DATE: '2026-02-01T00:00:00Z' })

    const got = runAudit(root, config).findings.map((f) => `${f.check}:${f.doc}:${f.target}`).sort()
    expect(got).toEqual(['drift:SECURITY.md:src/daemon/api.ts', 'path:SECURITY.md:src/daemon/gone.ts'])
  })

  it('does not report drift on a reference to another Markdown document', () => {
    const root = makeRepo({
      'src/daemon/api.ts': 'export function createApi() {}\n',
      'AGENTS.md': 'Map of docs: `docs/DOCUMENTING.md`.\n',
      'docs/DOCUMENTING.md': 'Map.\n',
    })
    const config = { ...CONFIG, extraDocFiles: ['AGENTS.md'], modulePatterns: [] }
    git(root, ['init', '-q'])
    git(root, ['add', '.'])
    git(root, ['commit', '-q', '-m', 'init'], { GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' })
    fs.appendFileSync(path.join(root, 'docs/DOCUMENTING.md'), 'More.\n')
    git(root, ['commit', '-qam', 'edit the map'], { GIT_COMMITTER_DATE: '2026-02-01T00:00:00Z' })
    expect(runAudit(root, config).findings).toEqual([])
  })
})

describe('this repository', () => {
  it('has a config the audit can load, with existing directories', () => {
    const config = loadConfig(process.cwd())
    for (const dir of [config.docsDir, ...config.extraDocsDirs, ...config.extraDocFiles, ...config.codeDirs]) {
      expect(fs.existsSync(path.join(process.cwd(), dir)), dir).toBe(true)
    }
    for (const [mod, reason] of Object.entries(config.moduleDocExempt)) {
      expect(fs.existsSync(path.join(process.cwd(), mod)), `${mod} exists`).toBe(true)
      expect(reason.trim(), `reason for ${mod}`).not.toBe('')
    }
  })
})
