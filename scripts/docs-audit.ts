/**
 * Docs audit: checks that the documentation still matches the code.
 *
 * A rule like "update the docs after every change", written only in a README,
 * does not work: nothing fails when it is skipped, so it is skipped, and the gap
 * is found when a doc already describes a removed API. This script is the
 * mechanical replacement for hoping everyone remembers.
 *
 * Checks:
 *
 *   path      — code paths mentioned in a doc exist;
 *   ambiguous — a shortened path matches several files (gives no coverage);
 *   api       — function names a doc mentions as `name(...)` are declared in code;
 *   screen    — every page of the app is mentioned in at least one doc;
 *   module    — every domain module is mentioned in at least one doc;
 *   drift     — a file was committed later than a doc that references it;
 *   trailer   — a commit touched the domain without a `Docs-Touch` trailer.
 *
 * Modes:
 *   npm run docs:audit                      — print the report;
 *   npm run docs:audit -- --check           — exit 1 on NEW findings (not in the baseline);
 *   npm run docs:audit -- --update-baseline — overwrite the baseline with the current snapshot.
 *
 * The baseline is a list of concrete findings, NOT a counter: a counter would let
 * a new finding be "paid for" by a closed old one, and the guard would be fake.
 *
 * The only project-specific part is `docs-audit.config.json`. The algorithm is
 * generic and the script moves between repositories by copying.
 *
 * Runs on a clean checkout: no database, no network. Only git is needed (for
 * `drift` and `trailer`; without git they are skipped, the rest still runs).
 */
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

// ─────────────────────────────────────────────────────────────────────────────
// Project configuration
// ─────────────────────────────────────────────────────────────────────────────

export type AuditConfig = {
  /** Docs that are checked against the code. The baseline lives here too. */
  docsDir: string
  /** More doc directories checked the same way (for example, architecture). */
  extraDocsDirs: string[]
  /** Single doc files checked the same way, outside the doc directories (README.md, SECURITY.md…). */
  extraDocFiles: string[]
  /** Where to look for declarations for the `api` check. */
  codeDirs: string[]
  /** Directory names skipped everywhere (file search and declarations). */
  ignoredDirs: string[]
  /** A commit touching these must carry a `Docs-Touch` trailer. */
  domainPrefixes: string[]
  domainFiles: string[]
  /** Trailers are required for commits after this one; empty disables the `trailer` check. */
  trailerSince: string
  /** What counts as a domain module for the `module` check: regexes over the repo path. */
  modulePatterns: string[]
  /** What counts as an app page for the `screen` check; empty disables the check. */
  pagePatterns: string[]
  /** Modules that need no doc by their nature: path → reason. */
  moduleDocExempt: Record<string, string>
}

export const DEFAULT_CONFIG: AuditConfig = {
  docsDir: 'docs/functional',
  extraDocsDirs: [],
  extraDocFiles: [],
  codeDirs: ['src', 'lib', 'app', 'scripts', 'tests'],
  // A closed list rather than "everything starting with a dot": docs may mention
  // `.github/workflows/*.yml`, and skipping dot-directories would make those
  // existing files look like dead links.
  ignoredDirs: ['node_modules', '.git', 'dist', 'coverage', 'build'],
  domainPrefixes: ['src/'],
  domainFiles: [],
  trailerSince: '',
  modulePatterns: ['^lib/[^/]+\\.tsx?$', '^lib/[^/]+/index\\.tsx?$'],
  pagePatterns: ['^app/(.+/)?page\\.tsx$'],
  moduleDocExempt: {},
}

export function loadConfig(root: string = process.cwd()): AuditConfig {
  const file = path.join(root, 'docs-audit.config.json')
  if (!fs.existsSync(file)) return DEFAULT_CONFIG
  const raw = JSON.parse(fs.readFileSync(file, 'utf8')) as Partial<AuditConfig>
  return { ...DEFAULT_CONFIG, ...raw }
}

export function baselinePath(config: AuditConfig): string {
  return path.join(config.docsDir, '.audit-baseline.json')
}

/** Extensions that make a backtick token look like a file path. */
const PATH_EXTENSIONS = /\.(tsx?|jsx?|mjs|cjs|json|prisma|css|md|html?|ya?ml|py|sh|sql|svg|txt|webmanifest|rs|toml)$/i

/**
 * Names that look like a call inside backticks but are not project functions.
 * Without this list the `api` check drowns in noise.
 */
const API_IGNORE = new Set([
  'if', 'for', 'while', 'switch', 'catch', 'return', 'function', 'typeof', 'await',
  'new', 'do', 'else', 'try', 'throw', 'yield', 'void', 'delete', 'in', 'of',
  'and', 'or', 'not', 'select', 'where', 'from', 'insert', 'update',
])

export type CheckId = 'path' | 'ambiguous' | 'api' | 'screen' | 'module' | 'drift' | 'trailer'

export type Finding = {
  check: CheckId
  /** The doc that produced the finding; `null` for reverse checks (screen/module/trailer). */
  doc: string | null
  /** What did not match: a path, a function name or a file. */
  target: string
  /** The file's commit at snapshot time — `drift` only. Part of the key. */
  sha?: string
  /** Human-readable explanation. NOT part of the key, so it can be reworded freely. */
  note: string
}

export type Baseline = {
  /** Not a counter. A list: a closed old finding does not pay for a new one. */
  entries: Array<Omit<Finding, 'note'> & { note?: string }>
  head?: string
  generatedAt?: string
}

// ─────────────────────────────────────────────────────────────────────────────
// Finding key
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Identity of a finding when comparing with the baseline.
 *
 * `note` is not part of the key. `sha` is, but only for `drift`: without it a
 * baselined "doc ↔ file" pair would go silent forever — exactly on the hottest
 * pairs. With the sha, any NEW commit to the file is a new finding again.
 */
export function findingKey(f: Pick<Finding, 'check' | 'doc' | 'target' | 'sha'>): string {
  return [f.check, f.doc ?? '-', f.target, f.sha ?? '-'].join('|')
}

// ─────────────────────────────────────────────────────────────────────────────
// File system
// ─────────────────────────────────────────────────────────────────────────────

export function walk(root: string, ignored: Set<string>, dir = '', acc: string[] = []): string[] {
  let entries: fs.Dirent[]
  try {
    entries = fs.readdirSync(path.join(root, dir), { withFileTypes: true })
  } catch {
    return acc
  }
  for (const e of entries) {
    const rel = dir ? `${dir}/${e.name}` : e.name
    if (e.isDirectory()) {
      if (ignored.has(e.name)) continue
      walk(root, ignored, rel, acc)
    } else if (e.isFile()) {
      acc.push(rel)
    }
  }
  return acc
}

// ─────────────────────────────────────────────────────────────────────────────
// Parsing docs
// ─────────────────────────────────────────────────────────────────────────────

/** All backtick tokens (inline code), including the contents of ``` blocks. */
function backtickTokens(md: string): string[] {
  return Array.from(md.matchAll(/`([^`\n]+)`/g), (m) => m[1].trim())
}

/** Expands a brace group: `daemon/{api,serve}.ts` → two paths. */
export function expandBraces(token: string): string[] {
  const m = token.match(/^(.*)\{([^{}]+)\}(.*)$/)
  if (!m) return [token]
  const [, head, body, tail] = m
  return body.split(',').flatMap((part) => expandBraces(`${head}${part.trim()}${tail}`))
}

/** Looks like a repository file path (not a route, URL or prose). */
export function looksLikePath(token: string): boolean {
  if (!token || token.startsWith('/') || token.startsWith('~') || token.startsWith('http')) return false
  if (/\s/.test(token)) return false
  if (!token.includes('/')) return false
  if (!PATH_EXTENSIONS.test(token)) return false
  return /^[\w@./()[\]{},*-]+$/.test(token)
}

/** Code paths mentioned in a doc (brace groups expanded). */
export function extractPaths(md: string): string[] {
  const out = new Set<string>()
  for (const token of backtickTokens(md)) {
    for (const candidate of expandBraces(token)) {
      if (looksLikePath(candidate)) out.add(candidate)
    }
  }
  return [...out]
}

/** Function names a doc mentions as `name(...)`. */
export function extractApiNames(md: string): string[] {
  const out = new Set<string>()
  for (const token of backtickTokens(md)) {
    // Only a whole-token call: `checkRegistry()`, `reconcile(input)`. A Rust path
    // call `PorterPaths::from_env()` checks its last segment; a method call
    // `supervisor.start()` is still skipped.
    const m = token.match(/^(?:[\p{L}_][\p{L}\p{N}_]*::)*([\p{L}_$][\p{L}\p{N}_$]*)\s*\(/u)
    if (!m) continue
    const name = m[1]
    if (API_IGNORE.has(name)) continue
    out.add(name)
  }
  return [...out]
}

// ─────────────────────────────────────────────────────────────────────────────
// Resolving paths
// ─────────────────────────────────────────────────────────────────────────────

const DYNAMIC_SEGMENT = /\[[^/\]]+\]|\{[^/}]+\}/g

function escapeRe(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

export type Resolution =
  | { kind: 'resolved'; file: string }
  | { kind: 'ambiguous'; candidates: string[] }
  | { kind: 'missing' }

/**
 * Resolves a path from a doc to a real repository file, from strict to loose:
 *
 *   1) exact match;
 *   2) unique suffix match — docs often shorten paths;
 *   3) the same with dynamic segments (`[id]` / `{id}`) as wildcards.
 *
 * A deleted file resolves at no step — that is the point of the check.
 *
 * **Several candidates are no reason to guess.** Picking the first one would make
 * `drift` silently watch the wrong file forever. It is reported as `ambiguous`
 * with a hint to write the path out.
 */
export function resolvePath(token: string, files: string[], fileSet: Set<string>): Resolution {
  if (fileSet.has(token)) return { kind: 'resolved', file: token }

  const bySuffix = files.filter((f) => f.endsWith(`/${token}`))
  if (bySuffix.length === 1) return { kind: 'resolved', file: bySuffix[0] }
  if (bySuffix.length > 1) return { kind: 'ambiguous', candidates: bySuffix }

  if (DYNAMIC_SEGMENT.test(token)) {
    DYNAMIC_SEGMENT.lastIndex = 0
    const pattern = new RegExp(
      `(^|/)${token
        .split('/')
        .map((seg) => (seg.replace(DYNAMIC_SEGMENT, '').length === 0 ? '[^/]+' : escapeRe(seg)))
        .join('/')}$`,
    )
    const loose = files.filter((f) => pattern.test(f))
    if (loose.length === 1) return { kind: 'resolved', file: loose[0] }
    if (loose.length > 1) return { kind: 'ambiguous', candidates: loose }
  }

  return { kind: 'missing' }
}

// ─────────────────────────────────────────────────────────────────────────────
// Declarations in code (for the `api` check)
// ─────────────────────────────────────────────────────────────────────────────

const DECLARATION_PATTERNS: RegExp[] = [
  /\b(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*([\p{L}_$][\p{L}\p{N}_$]*)/gu,
  /\b(?:const|let|var)\s+([\p{L}_$][\p{L}\p{N}_$]*)/gu,
  /\b(?:class|type|interface|enum|namespace)\s+([\p{L}_$][\p{L}\p{N}_$]*)/gu,
  /\bas\s+([\p{L}_$][\p{L}\p{N}_$]*)/gu,
  // Class methods: `  async start(p, s) {`, `private save() {`.
  /^[ \t]+(?:(?:private|public|protected|static|async|readonly)\s+)*([\p{L}_$][\p{L}\p{N}_$]*)\s*(?:<[^>\n]*>)?\([^)\n]*\)\s*(?::[^{\n]+)?\{/gmu,
]

/** `import {a, b}` / `export {a, b}` / `const {a, b} =` — braced lists. */
const BRACED_BINDINGS = /(?:import|export|const|let|var)\s*\{([^}]*)\}/g

/** `const [x, setX] = useState()` — otherwise hook setters are declared nowhere. */
const ARRAY_BINDINGS = /(?:const|let|var)\s*\[([^\]]*)\]/g

const RUST_IDENT = '([\\p{L}_][\\p{L}\\p{N}_]*)'

/** Rust items: `fn` (any qualifiers before it), types, consts, statics, modules, macros. */
const RUST_DECLARATION_PATTERNS: RegExp[] = [
  new RegExp(`\\bfn\\s+${RUST_IDENT}`, 'gu'),
  new RegExp(`\\b(?:struct|enum|union|trait|type|mod)\\s+${RUST_IDENT}`, 'gu'),
  new RegExp(`\\b(?:const|static)\\s+(?:mut\\s+)?${RUST_IDENT}`, 'gu'),
  new RegExp(`\\bmacro_rules!\\s*${RUST_IDENT}`, 'gu'),
]

/** `use a::b::{C, D as E};` — the whole statement, split into names below. */
const RUST_USE = /\buse\s+([^;]+);/g

function collectRustIdentifiers(src: string, known: Set<string>): void {
  // Comments are dropped first: a name left only in a comment is not alive.
  const code = src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '')
  for (const re of RUST_DECLARATION_PATTERNS) {
    for (const m of code.matchAll(re)) known.add(m[1])
  }
  for (const m of code.matchAll(RUST_USE)) {
    for (const raw of m[1].split(/[{},]/)) {
      const piece = raw.trim()
      if (!piece) continue
      const name = (piece.split(/\s+as\s+/)[1] ?? piece.split('::').pop() ?? '').trim()
      if (/^[\p{L}_][\p{L}\p{N}_]*$/u.test(name) && name !== 'self') known.add(name)
    }
  }
}

/**
 * Identifiers declared or imported in code.
 *
 * Declared, not merely "occurring": a name left only in a comment ("replaces the
 * old fooBar") would make a plain grep treat a removed function as alive and miss
 * the main class of defect.
 */
export function collectDeclaredIdentifiers(files: string[], root: string, codeDirs: string[]): Set<string> {
  const known = new Set<string>()
  for (const file of files) {
    if (!codeDirs.some((d) => file === d || file.startsWith(`${d}/`))) continue
    if (file.endsWith('.rs')) {
      collectRustIdentifiers(fs.readFileSync(path.join(root, file), 'utf8'), known)
      continue
    }
    if (!/\.(tsx?|jsx?|mjs|cjs)$/.test(file)) continue
    const src = fs.readFileSync(path.join(root, file), 'utf8')
    for (const re of DECLARATION_PATTERNS) {
      for (const m of src.matchAll(re)) known.add(m[1])
    }
    for (const re of [BRACED_BINDINGS, ARRAY_BINDINGS]) {
      for (const m of src.matchAll(re)) {
        for (const raw of m[1].split(',')) {
          const name = raw.split(/\s+as\s+/).pop()?.replace(/[^\p{L}\p{N}_$]/gu, '')
          if (name) known.add(name)
        }
      }
    }
  }
  return known
}

// ─────────────────────────────────────────────────────────────────────────────
// Pages (for the `screen` check)
// ─────────────────────────────────────────────────────────────────────────────

/** `app/(group)/streams/[id]/page.tsx` → `/streams/[id]` (Next.js app router layout). */
export function routeFromPageFile(file: string): string {
  const segments = file
    .replace(/^app\//, '')
    .replace(/(^|\/)page\.tsx$/, '')
    .split('/')
    .filter((s) => s.length > 0 && !/^\(.*\)$/.test(s)) // route groups are not part of the URL
  return `/${segments.join('/')}`
}

/**
 * Regex for "this route is mentioned in the text".
 *
 * A dynamic segment matches placeholder forms only — `[id]`, `{id}`, `:id`, `<id>`.
 * The braced form excludes commas and dots: `{id}` is a placeholder, while
 * `{page,layout}.tsx` is a brace group of files. The tail `(?![\w/-])` requires
 * the route to be named in full: `/a/[id]/edit` does not document `/a/[id]`.
 */
export function routeMentionRegex(route: string): RegExp | null {
  const segments = route.split('/').filter(Boolean)
  if (segments.length === 0) return null // the root `/` would match everywhere
  const body = segments
    .map((seg) =>
      /^\[.*\]$/.test(seg) ? '(?:\\[[^\\]/]+\\]|\\{[^},./]+\\}|:[\\w-]+|<[^>/]+>)' : escapeRe(seg),
    )
    .join('/')
  return new RegExp(`/${body}(?![\\w/-])`)
}

// ─────────────────────────────────────────────────────────────────────────────
// git (for `drift` and `trailer`)
// ─────────────────────────────────────────────────────────────────────────────

/**
 * `time` is seconds since the epoch and is what `drift` compares. `date` is
 * the ISO date with the committer's own offset, for the report only: two ISO
 * strings with different offsets do not sort in time order (a GitHub merge
 * commit is in UTC, a local commit is not).
 */
export type CommitInfo = { sha: string; date: string; time: number }

const QUIET = { stdio: ['ignore', 'pipe', 'ignore'] as ('ignore' | 'pipe')[] }

/**
 * One pass over history instead of `git log` per file: the latest commit time
 * of every file.
 *
 * Two traps of a plain `git log --name-only`, both seen after merging main
 * into a branch:
 *
 * - It lists no files for merge commits, so a doc fixed while resolving a
 *   merge conflict kept its older date and showed false drift. `-c` lists,
 *   for a merge, the files the merge itself changed against every parent —
 *   the resolution — and not the files that merely came in from one side.
 * - Its order is by commit time per branch walk, not a guarantee that the
 *   first mention of a file is its latest commit; so the maximum is taken.
 */
function lastCommitByFile(root: string): Map<string, CommitInfo> | null {
  const map = new Map<string, CommitInfo>()
  let out: string
  try {
    out = execFileSync('git', ['log', '-c', '--format=%x01%H%x09%cI%x09%ct', '--name-only'], {
      cwd: root,
      encoding: 'utf8',
      maxBuffer: 256 * 1024 * 1024,
      ...QUIET,
    })
  } catch {
    return null
  }
  let current: CommitInfo | null = null
  for (const line of out.split('\n')) {
    // \u0001 marks a commit header line: no file name starts with that byte.
    if (line.startsWith('\u0001')) {
      const [sha, date, time] = line.slice(1).split('\t')
      current = { sha, date, time: Number(time) }
      continue
    }
    const file = line.trim()
    if (!file || !current) continue
    const known = map.get(file)
    if (!known || current.time > known.time) map.set(file, current)
  }
  return map.size > 0 ? map : null
}

/** `2026-11-26 22:51 UTC`: one time zone for both dates of a drift note. */
function utc(seconds: number): string {
  return `${new Date(seconds * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC`
}

function headSha(root: string): string | undefined {
  try {
    return execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8', ...QUIET }).trim()
  } catch {
    return undefined
  }
}

export function needsTrailer(files: string[], config: Pick<AuditConfig, 'domainPrefixes' | 'domainFiles'>): boolean {
  return files.some(
    (f) => config.domainPrefixes.some((p) => f.startsWith(p)) || config.domainFiles.includes(f),
  )
}

/**
 * A trailer is the change author's hypothesis, not the truth: they see their
 * change but not everything that references the changed module. So the check
 * only requires an ANSWER to be present (a path, `none (reason)` or `?`), not a
 * correct one — correctness is the documentation pass's job.
 *
 * History before `trailerSince` is not checked: it predates the rule.
 * Moving `trailerSince` forward is an amnesty for everything in between — don't.
 *
 * An unknown or unreachable `trailerSince` is an ERROR, not silence. A squash or
 * rebase merge rewrites the commit it points to out of `main`; staying quiet then
 * would turn the check off for good while `--check` keeps reporting success.
 */
export type TrailerResult = { findings: Finding[]; error?: string }

export function collectTrailerFindings(root: string, config: AuditConfig): TrailerResult {
  if (!config.trailerSince) return { findings: [] }
  const since = config.trailerSince
  const hint =
    'Merge into main with a merge commit only (see docs/DOCUMENTING.md, section 4); ' +
    'a shallow clone needs fetch-depth: 0.'
  try {
    execFileSync('git', ['rev-parse', '--verify', '--quiet', `${since}^{commit}`], { cwd: root, ...QUIET })
  } catch {
    return { findings: [], error: `trailerSince ${since} is not a commit in this repository. ${hint}` }
  }
  try {
    execFileSync('git', ['merge-base', '--is-ancestor', since, 'HEAD'], { cwd: root, ...QUIET })
  } catch {
    return { findings: [], error: `trailerSince ${since} is not an ancestor of HEAD. ${hint}` }
  }
  let raw: string
  try {
    raw = execFileSync(
      'git',
      [
        'log',
        `${since}..HEAD`,
        '--format=%x01%H%x09%s%x09%(trailers:key=Docs-Touch,valueonly,separator=%x2C)',
        '--name-only',
      ],
      { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, ...QUIET },
    )
  } catch (e) {
    return { findings: [], error: `git log ${since}..HEAD failed: ${(e as Error).message}` }
  }

  const out: Finding[] = []
  for (const block of raw.split('\x01').slice(1)) {
    const [header, ...rest] = block.split('\n')
    const [sha, subject, trailer = ''] = header.split('\t')
    const files = rest.map((l) => l.trim()).filter(Boolean)
    if (!needsTrailer(files, config)) continue
    if (trailer.trim()) continue
    out.push({
      check: 'trailer',
      doc: null,
      target: sha.slice(0, 12),
      note: `commit "${subject.slice(0, 60)}" touched the domain without a Docs-Touch trailer (see docs/DOCUMENTING.md)`,
    })
  }
  return { findings: out }
}

// ─────────────────────────────────────────────────────────────────────────────
// The audit
// ─────────────────────────────────────────────────────────────────────────────

export type AuditResult = {
  findings: Finding[]
  /** Checks that could not run (currently only `drift` without git history). */
  skipped: string[]
  /** Configuration problems that make the result untrustworthy; `--check` fails on them. */
  errors: string[]
}

export function runAudit(root: string = process.cwd(), config: AuditConfig = loadConfig(root)): AuditResult {
  const files = walk(root, new Set(config.ignoredDirs))
  const fileSet = new Set(files)
  const skipped: string[] = []
  const errors: string[] = []
  const findings: Finding[] = []
  const docDirs = [config.docsDir, ...config.extraDocsDirs]

  const docs = files
    .filter(
      (f) =>
        (docDirs.some((d) => f.startsWith(`${d}/`)) && f.endsWith('.md')) || config.extraDocFiles.includes(f),
    )
    .sort()

  const declared = collectDeclaredIdentifiers(files, root, config.codeDirs)
  const docText = new Map(docs.map((d) => [d, fs.readFileSync(path.join(root, d), 'utf8')]))

  /** File → docs that reference it. The basis of `screen`/`module`/`drift`. */
  const referencedBy = new Map<string, Set<string>>()

  // ── 1. path + collect references ──
  for (const doc of docs) {
    for (const token of extractPaths(docText.get(doc)!)) {
      const resolution = resolvePath(token, files, fileSet)

      if (resolution.kind === 'missing') {
        findings.push({
          check: 'path',
          doc,
          target: token,
          note: 'path from the doc is not found in the repository (neither exactly nor by suffix)',
        })
        continue
      }

      if (resolution.kind === 'ambiguous') {
        // Deliberately NOT recorded as a reference: a guess would make `drift`
        // watch the wrong file. Better ask for a full path.
        const shown = resolution.candidates.slice(0, 3).join(', ')
        const rest = resolution.candidates.length - 3
        findings.push({
          check: 'ambiguous',
          doc,
          target: token,
          note:
            `shortened path matches ${resolution.candidates.length} files ` +
            `(${shown}${rest > 0 ? `, … ${rest} more` : ''}) — write it out in full`,
        })
        continue
      }

      if (!referencedBy.has(resolution.file)) referencedBy.set(resolution.file, new Set())
      referencedBy.get(resolution.file)!.add(doc)
    }
  }

  // ── 2. api ──
  for (const doc of docs) {
    for (const name of extractApiNames(docText.get(doc)!)) {
      if (declared.has(name)) continue
      findings.push({
        check: 'api',
        doc,
        target: name,
        note: 'the doc names a function that is not declared anywhere in the code',
      })
    }
  }

  // ── 3a. screen ──
  const pagePatterns = config.pagePatterns.map((p) => new RegExp(p))
  const pages = files.filter((f) => pagePatterns.some((re) => re.test(f))).sort()
  for (const page of pages) {
    if (referencedBy.has(page)) continue
    const route = routeFromPageFile(page)
    const re = routeMentionRegex(route)
    const mentioned = re ? docs.some((d) => re.test(docText.get(d)!)) : true
    if (mentioned) continue
    findings.push({ check: 'screen', doc: null, target: page, note: `page ${route} is not mentioned in any doc` })
  }

  // ── 3b. module ──
  const modulePatterns = config.modulePatterns.map((p) => new RegExp(p))
  const modules = files.filter((f) => modulePatterns.some((re) => re.test(f))).sort()
  for (const mod of modules) {
    if (referencedBy.has(mod)) continue
    if (mod in config.moduleDocExempt) continue
    findings.push({ check: 'module', doc: null, target: mod, note: 'module is not mentioned in any doc' })
  }

  // ── 4. drift ──
  const commits = lastCommitByFile(root)
  if (!commits) {
    skipped.push('drift (git unavailable or history empty)')
  } else {
    for (const [file, referrers] of [...referencedBy].sort()) {
      // Drift tracks code under docs. A doc naming another Markdown document is a
      // cross-reference: editing one doc must not flag every doc that mentions it.
      if (file.endsWith('.md')) continue
      const fileCommit = commits.get(file)
      if (!fileCommit) continue // never committed — nothing to compare with
      for (const doc of [...referrers].sort()) {
        const docCommit = commits.get(doc)
        if (!docCommit) continue
        if (fileCommit.time <= docCommit.time) continue
        findings.push({
          check: 'drift',
          doc,
          target: file,
          sha: fileCommit.sha.slice(0, 12),
          note: `file committed ${utc(fileCommit.time)}, doc ${utc(docCommit.time)}`,
        })
      }
    }
  }

  // ── 5. trailer ──
  const trailer = collectTrailerFindings(root, config)
  findings.push(...trailer.findings)
  if (trailer.error) errors.push(trailer.error)

  findings.sort((a, b) => findingKey(a).localeCompare(findingKey(b)))
  return { findings, skipped, errors }
}

// ─────────────────────────────────────────────────────────────────────────────
// Baseline
// ─────────────────────────────────────────────────────────────────────────────

export function readBaseline(root: string, config: AuditConfig): Baseline {
  const abs = path.join(root, baselinePath(config))
  if (!fs.existsSync(abs)) return { entries: [] }
  return JSON.parse(fs.readFileSync(abs, 'utf8')) as Baseline
}

export type Diff = { fresh: Finding[]; stale: Baseline['entries'] }

/** New findings (not in the baseline) and baseline entries no longer reported. */
export function diffAgainstBaseline(findings: Finding[], baseline: Baseline): Diff {
  const baselineKeys = new Set(baseline.entries.map(findingKey))
  const currentKeys = new Set(findings.map(findingKey))
  return {
    fresh: findings.filter((f) => !baselineKeys.has(findingKey(f))),
    stale: baseline.entries.filter((e) => !currentKeys.has(findingKey(e))),
  }
}

function writeBaseline(root: string, config: AuditConfig, findings: Finding[]): void {
  const baseline: Baseline = {
    head: headSha(root),
    generatedAt: new Date().toISOString(),
    entries: findings.map((f) => ({
      check: f.check,
      doc: f.doc,
      target: f.target,
      ...(f.sha ? { sha: f.sha } : {}),
      note: f.note,
    })),
  }
  const abs = path.join(root, baselinePath(config))
  fs.mkdirSync(path.dirname(abs), { recursive: true })
  fs.writeFileSync(abs, `${JSON.stringify(baseline, null, 2)}\n`)
}

// ─────────────────────────────────────────────────────────────────────────────
// Report
// ─────────────────────────────────────────────────────────────────────────────

const CHECK_TITLE: Record<CheckId, string> = {
  path: '1a · path from a doc does not exist',
  ambiguous: '1b · shortened path matches several files',
  api: '2 · doc names a function that does not exist',
  screen: '3a · page not mentioned in any doc',
  module: '3b · domain module not mentioned in any doc',
  drift: '4 · file changed after a doc that references it',
  trailer: '5 · commit touched the domain without a Docs-Touch trailer',
}

const CHECK_ORDER: CheckId[] = ['path', 'ambiguous', 'api', 'screen', 'module', 'drift', 'trailer']

function formatFinding(f: Finding): string {
  const where = f.doc ? `${f.doc} → ` : ''
  const sha = f.sha ? ` @${f.sha}` : ''
  return `  ${where}${f.target}${sha}\n      ${f.note}`
}

function printReport(findings: Finding[], baseline: Baseline, skipped: string[]): void {
  const baselineKeys = new Set(baseline.entries.map(findingKey))
  for (const check of CHECK_ORDER) {
    const group = findings.filter((f) => f.check === check)
    if (group.length === 0) continue
    const fresh = group.filter((f) => !baselineKeys.has(findingKey(f))).length
    const suffix = baseline.entries.length > 0 ? ` (new: ${fresh})` : ''
    console.log(`\n### Check ${CHECK_TITLE[check]} — ${group.length}${suffix}`)
    for (const f of group) console.log(formatFinding(f))
  }
  for (const s of skipped) console.log(`\n⚠️  skipped: ${s}`)
  console.log(`\nTotal findings: ${findings.length}`)
}

// ─────────────────────────────────────────────────────────────────────────────
// CLI
// ─────────────────────────────────────────────────────────────────────────────

function main(): void {
  const argv = process.argv.slice(2)
  const check = argv.includes('--check')
  const update = argv.includes('--update-baseline')
  const root = process.cwd() // npm run always starts at the repository root
  const config = loadConfig(root)

  const { findings, skipped, errors } = runAudit(root, config)
  for (const e of errors) console.error(`❌ ${e}`)

  if (update) {
    if (errors.length > 0) {
      console.error('Baseline not written: fix the configuration error first.')
      process.exitCode = 1
      return
    }
    writeBaseline(root, config, findings)
    console.log(`Baseline written: ${baselinePath(config)} (${findings.length} entries)`)
    return
  }

  const baseline = readBaseline(root, config)

  if (!check) {
    printReport(findings, baseline, skipped)
    if (baseline.entries.length > 0) {
      const { fresh, stale } = diffAgainstBaseline(findings, baseline)
      console.log(`In baseline: ${baseline.entries.length} · new: ${fresh.length} · closed: ${stale.length}`)
    }
    return
  }

  const { fresh, stale } = diffAgainstBaseline(findings, baseline)

  if (stale.length > 0) {
    // Not an error but progress: the baseline shrinks as docs get fixed.
    console.log(`✅ Closed relative to the baseline: ${stale.length}`)
    for (const e of stale) console.log(`  ${e.check}: ${e.doc ? `${e.doc} → ` : ''}${e.target}`)
    console.log('   Refresh the snapshot only with an explicit decision: npm run docs:audit -- --update-baseline')
  }

  for (const s of skipped) console.log(`⚠️  skipped: ${s}`)

  if (errors.length > 0) {
    console.error('\n❌ The audit cannot be trusted until the error above is fixed.')
    process.exitCode = 1
    return
  }

  if (fresh.length === 0) {
    console.log(`\n✅ No new findings (in baseline: ${baseline.entries.length}).`)
    return
  }

  console.log(`\n❌ New findings: ${fresh.length}\n`)
  for (const id of CHECK_ORDER) {
    const group = fresh.filter((f) => f.check === id)
    if (group.length === 0) continue
    console.log(`Check ${CHECK_TITLE[id]}:`)
    for (const f of group) console.log(formatFinding(f))
    console.log('')
  }
  console.log('Fix the doc, do not hand-edit the baseline — see docs/DOCUMENTING.md.')
  process.exitCode = 1
}

// Under vitest the file is only imported — main must not run then.
const entry = process.argv[1]
if (entry && import.meta.url === pathToFileURL(path.resolve(entry)).href) main()
