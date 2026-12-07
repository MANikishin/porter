import { execFileSync, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'

// End to end: the script is run as the publisher runs it, against a made-up
// private repository with history, a tag and a remote.

const SCRIPT = path.resolve('scripts/publish/new-history.ts')
const OLD_SINCE = '1111111111111111111111111111111111111111'

const temps: string[] = []
afterEach(() => {
  for (const d of temps.splice(0)) fs.rmSync(d, { recursive: true, force: true })
})

function tmp(): string {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'porter-new-history-'))
  temps.push(d)
  return d
}

function git(cwd: string, args: string[], env: NodeJS.ProcessEnv = {}): string {
  return execFileSync('git', args, {
    cwd,
    encoding: 'utf8',
    env: { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1', ...env },
  }).trim()
}

const PRIVATE_ID = {
  GIT_AUTHOR_NAME: 'Private Person',
  GIT_AUTHOR_EMAIL: 'private@example.com',
  GIT_COMMITTER_NAME: 'Private Person',
  GIT_COMMITTER_EMAIL: 'private@example.com',
}

/** A private repository: two commits (the first holds a file later deleted), a tag, a remote. */
function privateRepo(): { dir: string; head: string } {
  const dir = tmp()
  git(dir, ['init', '-q', '-b', 'main'])
  fs.writeFileSync(path.join(dir, 'old-notes.md'), 'made-up private note\n')
  fs.writeFileSync(path.join(dir, 'README.md'), 'v1\n')
  git(dir, ['add', '.'])
  git(dir, ['commit', '-q', '-m', 'old'], PRIVATE_ID)
  git(dir, ['tag', 'v0-private'])
  fs.rmSync(path.join(dir, 'old-notes.md'))
  fs.writeFileSync(path.join(dir, 'README.md'), 'Porter\n')
  fs.mkdirSync(path.join(dir, 'bin'))
  fs.writeFileSync(path.join(dir, 'bin', 'run.sh'), '#!/bin/sh\necho ok\n', { mode: 0o755 })
  fs.writeFileSync(path.join(dir, 'LICENSE'), 'Copyright (c) 2026 Ex Ample\n')
  fs.writeFileSync(
    path.join(dir, 'docs-audit.config.json'),
    `{\n  "docsDir": "docs",\n  "trailerSince": "${OLD_SINCE}",\n  "domainFiles": []\n}\n`,
  )
  git(dir, ['add', '-A'])
  git(dir, ['commit', '-q', '-m', 'current'], PRIVATE_ID)
  git(dir, ['remote', 'add', 'origin', 'https://example.invalid/private.git'])
  git(dir, ['update-ref', 'refs/remotes/origin/main', 'HEAD'])
  return { dir, head: git(dir, ['rev-parse', 'HEAD']) }
}

/** One more commit on main, also published as origin/main. */
function commitFiles(dir: string, files: Record<string, string | Buffer>): string {
  for (const [name, content] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, name)), { recursive: true })
    fs.writeFileSync(path.join(dir, name), content)
  }
  git(dir, ['add', '-A'])
  git(dir, ['commit', '-q', '-m', 'more'], PRIVATE_ID)
  git(dir, ['update-ref', 'refs/remotes/origin/main', 'HEAD'])
  return git(dir, ['rev-parse', 'HEAD'])
}

function exitsWithoutDest(r: ReturnType<typeof run>, out: string, message: RegExp): void {
  expect(r.status).not.toBe(0)
  expect(r.stderr).toMatch(message)
  expect(fs.existsSync(out)).toBe(false)
}

const PUBLIC_ID = { PUBLIC_AUTHOR_NAME: 'Public Name', PUBLIC_AUTHOR_EMAIL: 'public@example.org' }

function run(cwd: string, args: string[], env: NodeJS.ProcessEnv = PUBLIC_ID) {
  const clean = { ...process.env }
  delete clean.PUBLIC_AUTHOR_NAME
  delete clean.PUBLIC_AUTHOR_EMAIL
  return spawnSync(process.execPath, [SCRIPT, ...args], {
    cwd,
    encoding: 'utf8',
    env: { ...clean, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1', ...env },
  })
}

describe('new-history', () => {
  it('builds a root commit with the same tree and a second commit that moves trailerSince to it', () => {
    const { dir, head } = privateRepo()
    const out = path.join(tmp(), 'public')
    const r = run(dir, ['--from', 'main', '--to', out])
    expect(r.status, r.stderr).toBe(0)

    const commits = git(out, ['rev-list', '--reverse', 'HEAD']).split('\n')
    expect(commits).toHaveLength(2)
    const [root, second] = commits
    expect(git(out, ['rev-list', '--parents', '-n', '1', root])).toBe(root)

    // Content-addressed: equal tree hashes mean every byte and mode came over.
    expect(git(out, ['rev-parse', `${root}^{tree}`])).toBe(git(dir, ['rev-parse', `${head}^{tree}`]))
    expect(git(out, ['ls-files', '-s', 'bin/run.sh'])).toMatch(/^100755 /)

    expect(git(out, ['diff', '--name-only', root, second])).toBe('docs-audit.config.json')
    const config = JSON.parse(git(out, ['show', `${second}:docs-audit.config.json`]))
    expect(config.trailerSince).toBe(root)
    // Only the value changed: formatting and the other keys stay as they were.
    expect(git(out, ['show', `${second}:docs-audit.config.json`])).toBe(
      `{\n  "docsDir": "docs",\n  "trailerSince": "${root}",\n  "domainFiles": []\n}`,
    )

    for (const sha of commits) {
      expect(git(out, ['show', '-s', '--format=%an <%ae>|%cn <%ce>', sha])).toBe(
        'Public Name <public@example.org>|Public Name <public@example.org>',
      )
      expect(git(out, ['show', '-s', '--format=%(trailers:key=Docs-Touch,valueonly)', sha])).not.toBe('')
    }

    expect(git(out, ['tag', '-l'])).toBe('')
    expect(git(out, ['remote'])).toBe('')
    expect(git(out, ['for-each-ref', '--format=%(refname)'])).toBe('refs/heads/main')
    expect(git(out, ['status', '--porcelain'])).toBe('')
    // Nothing of the old history reached the new object store.
    expect(spawnSync('git', ['cat-file', '-e', `${head}^{commit}`], { cwd: out }).status).not.toBe(0)
  })

  it('leaves the source repository as it was', () => {
    const { dir } = privateRepo()
    const refs = git(dir, ['for-each-ref'])
    const status = git(dir, ['status', '--porcelain'])
    const r = run(dir, ['--from', 'main', '--to', path.join(tmp(), 'public')])
    expect(r.status, r.stderr).toBe(0)
    expect(git(dir, ['for-each-ref'])).toBe(refs)
    expect(git(dir, ['status', '--porcelain'])).toBe(status)
  })

  it('refuses a destination that already exists', () => {
    const { dir } = privateRepo()
    const out = tmp()
    fs.writeFileSync(path.join(out, 'keep.txt'), 'x')
    const r = run(dir, ['--from', 'main', '--to', out])
    expect(r.status).not.toBe(0)
    expect(r.stderr).toMatch(/already exists/)
    expect(fs.readdirSync(out)).toEqual(['keep.txt'])
  })

  it('refuses without the public identity', () => {
    const { dir } = privateRepo()
    const out = path.join(tmp(), 'public')
    const r = run(dir, ['--from', 'main', '--to', out], {})
    expect(r.status).not.toBe(0)
    expect(r.stderr).toMatch(/PUBLIC_AUTHOR_NAME/)
    expect(fs.existsSync(out)).toBe(false)
  })

  it('stops before committing when a personal term is in the tree, unless that file allows it', () => {
    const { dir } = privateRepo()
    const terms = path.join(tmp(), 'terms.txt')
    fs.writeFileSync(terms, '# comment\nex ample\n\nPorter\n')
    const out = path.join(tmp(), 'public')
    const r = run(dir, ['--from', 'main', '--to', out, '--terms', terms])
    expect(r.status).not.toBe(0)
    // Where and which term by number, never the term itself.
    expect(r.stderr).toContain('LICENSE:1: term 1')
    expect(r.stderr).toContain('README.md:1: term 2')
    expect(r.stderr).not.toMatch(/ex ample/i)
    expect(fs.existsSync(out)).toBe(false)

    const allow = path.join(tmp(), 'allow.txt')
    fs.writeFileSync(allow, 'LICENSE 1\nREADME.md 2\n')
    const ok = run(dir, ['--from', 'main', '--to', out, '--terms', terms, '--allow', allow])
    expect(ok.status, ok.stderr).toBe(0)
  })

  it('finds a term in a file name and in a binary file', () => {
    const { dir } = privateRepo()
    commitFiles(dir, {
      'notes/Secretname-plan.md': 'nothing here\n',
      'assets/logo.bin': Buffer.concat([Buffer.from([0, 1, 2, 0]), Buffer.from('xSECRETNAMEx'), Buffer.from([0, 255])]),
    })
    const terms = path.join(tmp(), 'terms.txt')
    fs.writeFileSync(terms, 'secretname\n')
    const out = path.join(tmp(), 'public')
    const r = run(dir, ['--from', 'origin/main', '--to', out, '--terms', terms])
    exitsWithoutDest(r, out, /term 1/)
    // The path is printed with the term masked, so the report never carries it.
    expect(r.stderr).toContain('notes/[term 1]-plan.md: file name, term 1')
    expect(r.stderr).toContain('assets/logo.bin: binary, term 1')
    expect(r.stderr).not.toMatch(/secretname/i)

    const allow = path.join(tmp(), 'allow.txt')
    fs.writeFileSync(allow, 'notes/Secretname-plan.md 1\nassets/logo.bin 1\n')
    const ok = run(dir, ['--from', 'origin/main', '--to', out, '--terms', terms, '--allow', allow])
    expect(ok.status, ok.stderr).toBe(0)
  })

  it('refuses a commit other than origin/main unless told', () => {
    const { dir } = privateRepo()
    commitFiles(dir, { 'extra.txt': 'x\n' })
    const out = path.join(tmp(), 'public')
    exitsWithoutDest(run(dir, ['--from', 'HEAD~1', '--to', out]), out, /origin\/main/)
    const ok = run(dir, ['--from', 'HEAD~1', '--to', out, '--allow-non-main'])
    expect(ok.status, ok.stderr).toBe(0)
  })

  it('refuses a destination whose parent does not exist', () => {
    const { dir } = privateRepo()
    const parent = path.join(tmp(), 'missing')
    const out = path.join(parent, 'public')
    exitsWithoutDest(run(dir, ['--from', 'main', '--to', out]), out, /parent/)
    expect(fs.existsSync(parent)).toBe(false)
  })

  it('removes the destination when the exported tree differs from the source', () => {
    const { dir } = privateRepo()
    // export-ignore drops the file from git archive: the new tree misses it.
    commitFiles(dir, { '.gitattributes': 'LICENSE export-ignore\n' })
    const out = path.join(tmp(), 'public')
    exitsWithoutDest(run(dir, ['--from', 'main', '--to', out]), out, /differs from the source tree/)
  })

  it('removes the destination when trailerSince is not exactly one key', () => {
    const { dir } = privateRepo()
    commitFiles(dir, {
      'docs-audit.config.json': `{\n  "trailerSince": "${OLD_SINCE}",\n  "x": { "trailerSince": "${OLD_SINCE}" }\n}\n`,
    })
    const out = path.join(tmp(), 'public')
    exitsWithoutDest(run(dir, ['--from', 'main', '--to', out]), out, /2 trailerSince keys/)
  })

  it('dates the commits in UTC unless the dates are given', () => {
    const { dir } = privateRepo()
    const out = path.join(tmp(), 'public')
    const r = run(dir, ['--from', 'main', '--to', out], { ...PUBLIC_ID, TZ: 'Asia/Kolkata' })
    expect(r.status, r.stderr).toBe(0)
    expect(git(out, ['log', '--format=%ai|%ci'])).toMatch(/^(\S+ \S+ \+0000\|\S+ \S+ \+0000\n?){2}$/)

    const out2 = path.join(tmp(), 'public2')
    const given = { ...PUBLIC_ID, GIT_AUTHOR_DATE: '2026-01-02T03:04:05+0500', GIT_COMMITTER_DATE: '2026-01-02T03:04:05+0500' }
    const r2 = run(dir, ['--from', 'main', '--to', out2], given)
    expect(r2.status, r2.stderr).toBe(0)
    expect(git(out2, ['log', '-1', '--format=%ai|%ci'])).toBe('2026-01-02 03:04:05 +0500|2026-01-02 03:04:05 +0500')
  })
})
