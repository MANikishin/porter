/**
 * Builds the public history of Porter from one commit of the private history
 * (spec docs/superpowers/specs/2026-11-26-porter-v2-design.md, section 12a;
 * the steps around it: docs/superpowers/plans/2026-12-07-publication.md).
 *
 *   PUBLIC_AUTHOR_NAME='…' PUBLIC_AUTHOR_EMAIL='…' \
 *     node scripts/publish/new-history.ts --from origin/main --to <new dir> \
 *       [--terms <file>] [--allow <file>] [--allow-non-main]
 *
 * `--from` must be origin/main unless `--allow-non-main` is given. Commit dates
 * are UTC unless GIT_AUTHOR_DATE / GIT_COMMITTER_DATE are set.
 *
 * It writes only into `--to`, a directory that must not exist yet (its parent
 * must), and removes it again on any failure. It makes
 * there a new repository with two commits on `main`:
 *
 *   1. the tree of `--from`, byte for byte, with no parent;
 *   2. `trailerSince` of `docs-audit.config.json` set to commit 1. The value
 *      names a commit, so it cannot be written inside the commit it names.
 *
 * The source repository is only read: no ref, tag, remote or object is added
 * to it, and nothing is pushed anywhere. The new repository has no remote and
 * no tags, and none of the private history's objects.
 *
 * `--terms` is a file of personal values, one per line, kept outside the
 * repository (`#` starts a comment). The commit is searched for each,
 * case-insensitively — text, binary files and file names — before anything is
 * written; a hit stops the run. The report names the file, the line and the
 * term's number, never the term, so it can be pasted into a report. `--allow`
 * lists accepted hits as `<path> <term number>` lines (the author's name in
 * LICENSE, say). Term numbers count the lines of the terms file: append new
 * terms at its end, or rebuild the allow file.
 */
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'

type Options = { from: string; to: string; terms?: string; allow?: string; allowNonMain: boolean }

class Refusal extends Error {}

function parseArgs(argv: string[]): Options {
  const opts: Partial<Options> = { allowNonMain: false }
  for (let i = 0; i < argv.length; i += 2) {
    const key = argv[i]
    if (key === '--allow-non-main') {
      opts.allowNonMain = true
      i -= 1
      continue
    }
    const value = argv[i + 1]
    if (value === undefined) throw new Refusal(`${key} needs a value`)
    if (key === '--from') opts.from = value
    else if (key === '--to') opts.to = value
    else if (key === '--terms') opts.terms = value
    else if (key === '--allow') opts.allow = value
    else throw new Refusal(`unknown option ${key}`)
  }
  if (!opts.from || !opts.to) {
    throw new Refusal('usage: new-history.ts --from <commit> --to <new dir> [--terms <file>] [--allow <file>] [--allow-non-main]')
  }
  return opts as Options
}

/** Git with no user or system configuration that could add hooks, signing or line-ending conversion. */
function git(cwd: string, args: string[], env: NodeJS.ProcessEnv = {}): string {
  return execFileSync(
    'git',
    ['-c', 'core.autocrlf=false', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=/dev/null', ...args],
    { cwd, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] },
  ).trimEnd()
}

function readLines(file: string): string[] {
  return fs
    .readFileSync(file, 'utf8')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l !== '' && !l.startsWith('#'))
}

/** Exit 1 of `git grep` means "no match", not a failure. */
function grep(repo: string, args: string[]): string {
  try {
    return git(repo, ['grep', ...args])
  } catch (e) {
    if ((e as { status?: number }).status === 1) return ''
    throw e
  }
}

/**
 * Hits of personal terms in the commit `sha`: `path:line: term N` in text,
 * `path: binary, term N` anywhere in a binary file, `path: file name, term N`
 * in a path. An allow entry `<path> <N>` accepts every hit of term N in that
 * file, which is why a home path is a term of its own and not covered by the
 * user name's entry.
 */
function scanTerms(repo: string, sha: string, termsFile: string, allowFile?: string): string[] {
  const terms = readLines(termsFile)
  const allowed = new Set(allowFile ? readLines(allowFile).map((l) => l.replace(/\s+/g, ' ')) : [])
  const names = git(repo, ['ls-tree', '-r', '-z', '--name-only', sha]).split('\0').filter(Boolean)
  const stripSha = (s: string) => s.slice(sha.length + 1)
  // A path may hold a term itself: print it with every term masked.
  const masks = terms.map((term, i) => ({ re: new RegExp(term.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi'), label: `[term ${i + 1}]` }))
  const show = (file: string) => masks.reduce((s, m) => s.replace(m.re, m.label), file)
  const hits: string[] = []
  terms.forEach((term, i) => {
    const n = i + 1
    const ok = (file: string) => allowed.has(`${file} ${n}`)
    const lower = term.toLowerCase()
    for (const file of names) {
      if (file.toLowerCase().includes(lower) && !ok(file)) hits.push(`${show(file)}: file name, term ${n}`)
    }
    const textFiles = new Set<string>()
    for (const line of grep(repo, ['-z', '-n', '-I', '-i', '-F', '-e', term, sha]).split('\n')) {
      if (!line) continue
      const [file, lineNo] = stripSha(line).split('\0')
      textFiles.add(file)
      if (!ok(file)) hits.push(`${show(file)}:${lineNo}: term ${n}`)
    }
    // Without -I, git grep also lists binary files; those not seen as text are binary.
    for (const entry of grep(repo, ['-z', '-l', '-i', '-F', '-e', term, sha]).split('\0')) {
      if (!entry) continue
      const file = stripSha(entry)
      if (!textFiles.has(file) && !ok(file)) hits.push(`${show(file)}: binary, term ${n}`)
    }
  })
  return hits
}

function main(): void {
  const opts = parseArgs(process.argv.slice(2))
  const name = process.env.PUBLIC_AUTHOR_NAME?.trim()
  const email = process.env.PUBLIC_AUTHOR_EMAIL?.trim()
  if (!name || !email) {
    throw new Refusal('set PUBLIC_AUTHOR_NAME and PUBLIC_AUTHOR_EMAIL: the identity of the public commits')
  }
  // UTC unless the publisher gives dates: the local zone says where the author lives.
  const now = `@${Math.floor(Date.now() / 1000)} +0000`
  const identity = {
    GIT_AUTHOR_NAME: name,
    GIT_AUTHOR_EMAIL: email,
    GIT_COMMITTER_NAME: name,
    GIT_COMMITTER_EMAIL: email,
    GIT_AUTHOR_DATE: process.env.GIT_AUTHOR_DATE || now,
    GIT_COMMITTER_DATE: process.env.GIT_COMMITTER_DATE || now,
  }

  const source = git(process.cwd(), ['rev-parse', '--show-toplevel'])
  const sha = git(source, ['rev-parse', '--verify', `${opts.from}^{commit}`])
  const sourceTree = git(source, ['rev-parse', `${sha}^{tree}`])
  if (!opts.allowNonMain) {
    let main = ''
    try {
      main = git(source, ['rev-parse', '--verify', 'refs/remotes/origin/main^{commit}'])
    } catch {
      throw new Refusal('origin/main is not known here: fetch it, or pass --allow-non-main')
    }
    if (main !== sha) {
      throw new Refusal(`--from is ${sha.slice(0, 12)}, origin/main is ${main.slice(0, 12)}: publish origin/main, or pass --allow-non-main`)
    }
  }
  const dest = path.resolve(opts.to)
  if (fs.existsSync(dest)) throw new Refusal(`${dest} already exists: give a new directory`)
  if (!fs.existsSync(path.dirname(dest))) {
    throw new Refusal(`the parent of ${dest} does not exist: create it first, so a failed run leaves nothing behind`)
  }

  if (opts.terms) {
    const hits = scanTerms(source, sha, opts.terms, opts.allow)
    if (hits.length > 0) {
      throw new Refusal(`personal terms in the tree of ${sha.slice(0, 12)} (${hits.length}):\n${hits.join('\n')}`)
    }
  }

  fs.mkdirSync(dest)
  try {
    git(dest, ['init', '-q', '-b', 'main'])
    const tar = execFileSync('git', ['archive', '--format=tar', sha], { cwd: source, maxBuffer: 1024 * 1024 * 1024 })
    execFileSync('tar', ['-x', '-f', '-', '-C', dest], { input: tar })
    git(dest, ['add', '-A'])
    git(
      dest,
      [
        'commit', '-q',
        '-m', 'Porter: initial public commit',
        '-m', 'The tree of the private history, without that history (spec docs/superpowers/specs/2026-11-26-porter-v2-design.md, section 12a).',
        '-m', 'Docs-Touch: none (the whole tree, imported as it is)',
      ],
      identity,
    )
    const root = git(dest, ['rev-parse', 'HEAD'])
    const tree = git(dest, ['rev-parse', 'HEAD^{tree}'])
    if (tree !== sourceTree) {
      throw new Refusal(`the new tree ${tree} differs from the source tree ${sourceTree}: a file changed on the way`)
    }

    const configPath = path.join(dest, 'docs-audit.config.json')
    if (!fs.existsSync(configPath)) throw new Refusal('docs-audit.config.json is not in the tree')
    const config = fs.readFileSync(configPath, 'utf8')
    const pattern = /("trailerSince"\s*:\s*")[^"]*(")/g
    const matches = config.match(pattern) ?? []
    if (matches.length !== 1) throw new Refusal(`docs-audit.config.json has ${matches.length} trailerSince keys, expected 1`)
    fs.writeFileSync(configPath, config.replace(pattern, `$1${root}$2`))
    git(dest, ['add', 'docs-audit.config.json'])
    git(
      dest,
      [
        'commit', '-q',
        '-m', 'Docs audit: trailerSince is the first commit of the public history',
        '-m', 'The trailer check walks trailerSince..HEAD; the private value is not a commit here. Nothing lies between the two commits, so nothing is amnestied (docs/DOCUMENTING.md, section 4).',
        '-m', 'Docs-Touch: none (audit configuration only)',
      ],
      identity,
    )

    if (fs.existsSync(path.join(dest, 'scripts', 'docs-audit.ts'))) {
      execFileSync(process.execPath, ['scripts/docs-audit.ts', '--check'], { cwd: dest, stdio: 'inherit' })
    }

    console.log(`Public history in ${dest}:`)
    console.log(git(dest, ['log', '--format=  %h %s']))
    console.log(`Source: ${sha} (tree ${sourceTree}). Nothing was pushed; the new repository has no remote.`)
  } catch (e) {
    fs.rmSync(dest, { recursive: true, force: true })
    throw e
  }
}

try {
  main()
} catch (e) {
  console.error(`new-history: ${(e as Error).message}`)
  process.exitCode = 1
}
