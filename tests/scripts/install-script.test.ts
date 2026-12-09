// The install scripts (`packaging/install.sh`, `packaging/install.ps1`) against
// a local release server: fake archives holding a fake `porter`, served on a
// test port. Nothing touches GitHub, the real PATH entries, or a real service:
// HOME is a temp folder and `uname` is faked to pick the target.
//
// Binds 7724: run under the port lock (AGENTS.md).
import { spawn, spawnSync } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest'

const PORT = 7724
const ROOT = path.resolve(import.meta.dirname, '../..')
const SH = path.join(ROOT, 'packaging/install.sh')
const PS1 = path.join(ROOT, 'packaging/install.ps1')
const BASE = `http://127.0.0.1:${PORT}/releases`
const MARKER = 'written by `porter daemon install`'
const LATEST = '2.0.1'

/** Release files by URL path, and every path asked for. */
const served = new Map<string, Buffer>()
const requests: string[] = []
let server: http.Server

beforeAll(async () => {
  server = http.createServer((req, res) => {
    const url = req.url ?? ''
    requests.push(url)
    if (url === '/releases/latest') {
      res.writeHead(302, { Location: `/releases/tag/v${LATEST}` }).end()
      return
    }
    if (url.startsWith('/releases/tag/')) {
      res.writeHead(200, { 'Content-Type': 'text/html' }).end('a release page')
      return
    }
    const body = served.get(url)
    if (!body) {
      res.writeHead(404).end('not found')
      return
    }
    res.writeHead(200, { 'Content-Length': body.length }).end(req.method === 'HEAD' ? undefined : body)
  })
  await new Promise<void>((resolve, reject) => {
    server.once('error', reject)
    server.listen(PORT, '127.0.0.1', resolve)
  })
})

afterAll(async () => {
  await new Promise<void>((resolve) => server.close(() => resolve()))
})

const temps: string[] = []
afterEach(() => {
  served.clear()
  requests.length = 0
  for (const d of temps.splice(0)) fs.rmSync(d, { recursive: true, force: true })
})

function tempDir(): string {
  const d = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'porter-install-test-')))
  temps.push(d)
  return d
}

/** A stand-in `porter`: logs its version and arguments, answers --version. */
function fakePorter(version: string): string {
  return [
    '#!/bin/sh',
    `echo "porter-${version} $*" >> "$PORTER_FAKE_LOG"`,
    `if [ "$1" = --version ]; then echo "porter ${version}"; fi`,
    `if [ "$1" = daemon ]; then echo "installed a fake service for porter ${version}"; fi`,
    '',
  ].join('\n')
}

const sha256 = (b: Buffer) => crypto.createHash('sha256').update(b).digest('hex')

/** Serves release `version` with a tar.gz for `target` and its SHA256SUMS. */
function publishTarGz(version: string, target: string, opts: { badSum?: boolean } = {}): string {
  const work = tempDir()
  const content = path.join(work, 'content')
  fs.mkdirSync(content)
  fs.writeFileSync(path.join(content, 'porter'), fakePorter(version), { mode: 0o755 })
  fs.writeFileSync(path.join(content, 'LICENSE'), 'MIT\n')
  fs.writeFileSync(path.join(content, 'README.md'), '# Porter\n')
  const name = `porter-${version}-${target}.tar.gz`
  const file = path.join(work, name)
  const tar = spawnSync('tar', ['-czf', file, '-C', content, 'porter', 'LICENSE', 'README.md'])
  expect(tar.status, String(tar.stderr)).toBe(0)
  const bytes = fs.readFileSync(file)
  const sum = opts.badSum ? sha256(Buffer.from('something else')) : sha256(bytes)
  const decoy = `porter-${version}-riscv64-unknown-linux-musl.tar.gz`
  served.set(`/releases/download/v${version}/${name}`, bytes)
  served.set(
    `/releases/download/v${version}/SHA256SUMS`,
    Buffer.from(`${'0'.repeat(64)}  ${decoy}\n${sum}  ${name}\n`),
  )
  return name
}

interface Run {
  code: number | null
  out: string
  err: string
}

/**
 * Runs a command without blocking the event loop the server lives on. On
 * macOS and Linux it runs in a session of its own, with no controlling
 * terminal: a script that asks on /dev/tty must never reach the terminal
 * the tests were started from.
 */
function run(cmd: string, args: string[], env: Record<string, string>, input?: string): Promise<Run> {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { env, detached: process.platform !== 'win32' })
    child.stdin.end(input ?? '')
    let out = ''
    let err = ''
    child.stdout.on('data', (d) => (out += d))
    child.stderr.on('data', (d) => (err += d))
    child.on('error', reject)
    child.on('close', (code) => resolve({ code, out, err }))
  })
}

// A Porter entry as `porter daemon install` renders it: the golden files
// `crates/porter/tests/service_manager.rs` holds equal to the renderers,
// with their binary swapped for `exe`, escaped the same way.
const GOLDEN = path.join(ROOT, 'crates/porter/tests/fixtures/service_manager')
const GOLDEN_EXE = '/opt/example & co/bin/porter'
const xmlEscaped = (t: string) =>
  t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&apos;')
const unitQuoted = (t: string) =>
  `"${t.replace(/\\/g, '\\\\').replace(/"/g, '\\"').replace(/%/g, '%%').replace(/\$/g, '$$$$')}"`

function renderedEntry(sys: 'Linux' | 'Darwin', exe: string, opts: { marked?: boolean } = {}): string {
  const golden = (name: string) => fs.readFileSync(path.join(GOLDEN, name), 'utf8').replace(/\r\n/g, '\n')
  let text =
    sys === 'Darwin'
      ? golden('launchd.plist').replace(xmlEscaped(GOLDEN_EXE), () => xmlEscaped(exe))
      : golden('systemd.service').replace(unitQuoted(GOLDEN_EXE), () => unitQuoted(exe))
  expect(text, 'the golden binary was swapped').not.toContain('/opt/example')
  if (opts.marked === false) text = text.replace(MARKER, 'hand-written')
  return text
}

const entryPath = (sys: 'Linux' | 'Darwin', name = 'org.example.porter') =>
  sys === 'Darwin' ? `Library/LaunchAgents/${name}.plist` : `.config/systemd/user/${name}.service`

/**
 * This machine's PATH without any folder that holds a `porter`: the scripts
 * look for one, and the developer's own copy must not change what they print.
 */
const PATH_WITHOUT_PORTER = (process.env.PATH ?? '')
  .split(path.delimiter)
  .filter((d) => d && !['porter', 'porter.exe'].some((f) => fs.existsSync(path.join(d, f))))
  .join(path.delimiter)

const WITH_TTY = path.join(ROOT, 'tests/scripts/with-tty.py')
const PROMPT = 'Add Porter to your PATH so you can type `porter`? [Y/n] '
const hasPython = spawnSync('python3', ['-c', '1'], { stdio: 'ignore' }).status === 0
if (!hasPython) console.warn('SKIPPED install.sh terminal tests: no python3 on PATH')

/** A machine for install.sh: a temp HOME, a faked `uname`, an install dir. */
function shMachine(sys: 'Linux' | 'Darwin', arch: string, dirName = '.local/bin', opts: { shell?: string; env?: Record<string, string> } = {}) {
  const home = tempDir()
  const fakeBin = path.join(home, 'fake-bin')
  fs.mkdirSync(fakeBin)
  fs.writeFileSync(
    path.join(fakeBin, 'uname'),
    `#!/bin/sh\ncase "$1" in -m) echo ${arch};; *) echo ${sys};; esac\n`,
    { mode: 0o755 },
  )
  const dir = path.join(home, dirName)
  const log = path.join(home, 'porter-calls.log')
  const env: Record<string, string> = {
    PATH: `${fakeBin}:${PATH_WITHOUT_PORTER}`,
    HOME: home,
    PORTER_DOWNLOAD_URL: BASE,
    PORTER_FAKE_LOG: log,
    SHELL: opts.shell ?? '/bin/zsh',
    ...opts.env,
  }
  const calls = () => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n') : [])
  const install = (...args: string[]) => run('sh', [SH, ...args], env)
  /**
   * The script as `curl … | sh` runs it in a terminal: standard input is not
   * the terminal, /dev/tty is. `answer` is typed when the PATH question shows.
   */
  const inTerminal = (answer: string, ...args: string[]) =>
    run('python3', [WITH_TTY, answer, PROMPT.trimEnd(), '--', 'sh', '-c', 'sh "$0" "$@" </dev/null', SH, ...args], env)
  /** What a new login shell of `shell` would find for `porter`, after reading `profile`. */
  const found = (profile: string) =>
    spawnSync('sh', ['-c', '. "$1" && command -v porter', 'sh', profile], {
      env: { PATH: '/usr/bin:/bin', HOME: home },
      encoding: 'utf8',
    }).stdout.trim()
  /** The script as `curl … | sh` runs it: from standard input. */
  const piped = (text: string) => run('sh', ['-s', '--', '--dir', dir], env, text)
  /** Writes a Porter entry into HOME. */
  const entry = (text: string, name?: string) => {
    const file = path.join(home, entryPath(sys, name))
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, text)
    return file
  }
  return { home, dir, dest: path.join(dir, 'porter'), env, calls, install, inTerminal, found, piped, entry }
}

/** Shell profiles in `home`, and fish's own folder. */
function rcFiles(home: string): string[] {
  const files = fs.readdirSync(home).filter((f) => /^\.(profile|bash|zsh|zprofile)/.test(f))
  if (fs.existsSync(path.join(home, '.config/fish'))) files.push('.config/fish')
  return files
}

/** The lines from "Next steps:" to the end; they must be the last lines printed. */
function nextSteps(out: string): string[] {
  const lines = out.trimEnd().split('\n')
  const at = lines.lastIndexOf('Next steps:')
  expect(at, `no "Next steps:" in\n${out}`).toBeGreaterThanOrEqual(0)
  return lines.slice(at + 1)
}

const MARK = '# Added by the Porter installer: puts `porter` on your PATH.'
const marks = (file: string) => fs.readFileSync(file, 'utf8').split(MARK).length - 1
const DAEMON_STEP = 'Run: porter daemon install   (starts Porter now and at every login)'
const OPEN_STEP = 'Open http://127.0.0.1:7720 in your browser'

describe('install.sh', () => {
  it('installs the latest release for the detected target and checks its sum', async () => {
    const m = shMachine('Linux', 'x86_64')
    const archive = publishTarGz(LATEST, 'x86_64-unknown-linux-musl')
    const r = await m.install()
    expect(r.code, r.err).toBe(0)
    expect(requests).toContain('/releases/latest')
    expect(requests).toContain(`/releases/download/v${LATEST}/${archive}`)
    expect(fs.readFileSync(m.dest, 'utf8')).toBe(fakePorter(LATEST))
    expect(fs.statSync(m.dest).mode & 0o111).not.toBe(0)
    expect(r.out).toContain(`installed ${m.dest} (${LATEST})`)
    expect(r.out, 'no terminal: nothing is asked').not.toContain('[Y/n]')
    expect(r.out, 'nor said about asking').not.toContain('is not on your PATH yet')
    expect(nextSteps(r.out)).toEqual([
      '  1. Add Porter to your PATH: add this line to ~/.zshrc, then open a new terminal window:',
      `       export PATH="${m.dir}:$PATH"`,
      `  2. ${DAEMON_STEP}`,
      `  3. ${OPEN_STEP}`,
    ])
    expect(m.calls(), 'the binary is not run on a fresh install').toEqual([])
    expect(rcFiles(m.home), 'no terminal, no consent: no shell profile is written').toEqual([])
    expect(fs.readdirSync(m.dir), 'no temp file is left beside it').toEqual(['porter'])
  })

  it('takes a version with or without v, and picks the Apple silicon archive', async () => {
    const m = shMachine('Darwin', 'arm64')
    const archive = publishTarGz('2.0.0', 'aarch64-apple-darwin')
    const r = await m.install('--version', 'v2.0.0', '--dir', m.dir)
    expect(r.code, r.err).toBe(0)
    expect(requests).not.toContain('/releases/latest')
    expect(requests).toContain(`/releases/download/v2.0.0/${archive}`)
    expect(fs.readFileSync(m.dest, 'utf8')).toBe(fakePorter('2.0.0'))
  })

  it('refuses an archive whose checksum does not match and installs nothing', async () => {
    const m = shMachine('Linux', 'aarch64')
    publishTarGz(LATEST, 'aarch64-unknown-linux-musl', { badSum: true })
    fs.mkdirSync(m.dir, { recursive: true })
    fs.writeFileSync(m.dest, fakePorter('2.0.0'), { mode: 0o755 })
    const r = await m.install()
    expect(r.code).toBe(1)
    expect(r.err).toMatch(/checksum mismatch for porter-2\.0\.1-aarch64-unknown-linux-musl\.tar\.gz/)
    expect(fs.readFileSync(m.dest, 'utf8'), 'the old binary is untouched').toBe(fakePorter('2.0.0'))
    expect(fs.readdirSync(m.dir)).toEqual(['porter'])
  })

  it('stops on an unknown processor or system before downloading', async () => {
    for (const [sys, arch, says] of [
      ['Linux', 'riscv64', 'unsupported processor: riscv64'],
      ['Darwin', 'ppc', 'unsupported processor: ppc'],
    ] as const) {
      const m = shMachine(sys, arch)
      const r = await m.install()
      expect(r.code).toBe(1)
      expect(r.err).toContain(says)
      expect(fs.existsSync(m.dest)).toBe(false)
    }
    const m = shMachine('Linux', 'x86_64')
    const fakeUname = path.join(m.home, 'fake-bin', 'uname')
    fs.writeFileSync(fakeUname, '#!/bin/sh\ncase "$1" in -m) echo x86_64;; *) echo FreeBSD;; esac\n')
    const r = await m.install()
    expect(r.code).toBe(1)
    expect(r.err).toContain('unsupported system: FreeBSD')
    expect(requests, 'nothing is downloaded').toEqual([])
  })

  // The Darwin case installs into a folder whose name needs escaping in both
  // formats, so the match runs against the real rendering.
  for (const [sys, arch, target, dirName] of [
    ['Linux', 'x86_64', 'x86_64-unknown-linux-musl', '.local/bin'],
    ['Darwin', 'x86_64', 'x86_64-apple-darwin', `my & 50% $dir "q" 'a'`],
    ['Linux', 'aarch64', 'aarch64-unknown-linux-musl', `my & 50% $dir "q" \\ 'a'`],
  ] as const) {
    it(`upgrades over an existing binary and re-installs its service (${sys}, ${dirName})`, async () => {
      const m = shMachine(sys, arch, dirName)
      publishTarGz(LATEST, target)
      fs.mkdirSync(m.dir, { recursive: true })
      fs.writeFileSync(m.dest, fakePorter('2.0.0'), { mode: 0o755 })
      const inode = fs.statSync(m.dest).ino
      const file = m.entry(renderedEntry(sys, m.dest))
      const r = await m.install('--dir', m.dir)
      expect(r.code, r.err).toBe(0)
      expect(fs.readFileSync(m.dest, 'utf8')).toBe(fakePorter(LATEST))
      expect(fs.statSync(m.dest).ino, 'renamed over the old file, not written into it').not.toBe(inode)
      expect(r.out).toContain(`upgraded ${m.dest} to ${LATEST}`)
      expect(r.out).toContain(`a Porter service runs this binary (${file})`)
      expect(m.calls(), 'the new binary re-installs the service, keeping its overrides').toEqual([
        `porter-${LATEST} daemon install --keep-env`,
      ])
      expect(r.out).toContain(`installed a fake service for porter ${LATEST}`)
      expect(r.out, 'the restart is a status line').toContain(`porter-install: Porter already runs in the background and was restarted on ${LATEST}`)
      expect(nextSteps(r.out).slice(-1), 'no daemon step; the panel on the port the service sets').toEqual([
        '  2. Open http://127.0.0.1:7726 in your browser',
      ])
      expect(r.out).not.toContain('porter daemon install   (')
      expect(fs.readdirSync(m.dir)).toEqual(['porter'])
    })
  }

  for (const sys of ['Linux', 'Darwin'] as const) {
    it(`leaves a service that runs another binary alone, and an unmarked file too (${sys})`, async () => {
      const m = shMachine(sys, 'x86_64')
      publishTarGz(LATEST, sys === 'Linux' ? 'x86_64-unknown-linux-musl' : 'x86_64-apple-darwin')
      fs.mkdirSync(m.dir, { recursive: true })
      fs.writeFileSync(m.dest, fakePorter('2.0.0'), { mode: 0o755 })
      const brew = m.entry(renderedEntry(sys, '/home/linuxbrew/.linuxbrew/opt/porter/bin/porter'))
      // A path that merely contains this one is another binary.
      m.entry(renderedEntry(sys, `${m.dest}-old`), 'org.example.porter-old')
      m.entry(renderedEntry(sys, m.dest, { marked: false }), 'unrelated')
      const r = await m.install()
      expect(r.code, r.err).toBe(0)
      expect(m.calls()).toEqual([])
      expect(r.out).toMatch(/a Porter service runs another binary \(.*\); left as it is/)
      expect(r.out).toContain(path.dirname(brew))
      expect(nextSteps(r.out).slice(-2), 'by the absolute path: `porter` may be the other copy').toEqual([
        expect.stringMatching(/^ {2}2\. A Porter service runs another copy of porter \(.*\); to switch it to this one, run: \S+ daemon install$/),
        '  3. Open http://127.0.0.1:7726 in your browser',
      ])
      expect(nextSteps(r.out)[2]).toContain(`run: ${m.dest} daemon install`)
    })
  }

  // Around the label change (T17c) a machine can hold Porter's entry under
  // the old label, the new one, or both: install runs once, and the binary's
  // own `daemon install` moves the old one.
  for (const [sys, labels] of [
    ['Linux', ['org.example.porter', 'io.github.manikishin.porter']],
    ['Darwin', ['org.example.porter', 'io.github.manikishin.porter']],
    ['Darwin', ['org.example.porter']],
  ] as const) {
    it(`re-installs once with entries under ${labels.join(' and ')} (${sys})`, async () => {
      const m = shMachine(sys, 'x86_64')
      publishTarGz(LATEST, sys === 'Linux' ? 'x86_64-unknown-linux-musl' : 'x86_64-apple-darwin')
      fs.mkdirSync(m.dir, { recursive: true })
      fs.writeFileSync(m.dest, fakePorter('2.0.0'), { mode: 0o755 })
      for (const label of labels) m.entry(renderedEntry(sys, m.dest), label)
      const r = await m.install()
      expect(r.code, r.err).toBe(0)
      expect(m.calls()).toEqual([`porter-${LATEST} daemon install --keep-env`])
      expect(r.out).toMatch(/a Porter service runs this binary/)
    })
  }

  it('does nothing when the download is cut short', async () => {
    const text = fs.readFileSync(SH, 'utf8')
    // Cuts from the first function to just before the last line, as a
    // dropped connection leaves the script; found by text, so they do not
    // depend on how the script is wrapped.
    const start = text.indexOf('\nsay() {')
    const end = text.lastIndexOf('\n', text.length - 2)
    expect(start).toBeGreaterThan(0)
    const cuts = Array.from({ length: 16 }, (_, i) => start + Math.floor(((end - start) * (i + 1)) / 17))
    // Inside main(), a cut leaves the function unclosed: a syntax error.
    const bodyStart = text.indexOf('\nmain() {')
    const bodyEnd = text.lastIndexOf('\n}\n')
    const inBody = cuts.filter((c) => c > bodyStart && c <= bodyEnd)
    // (Checked only where main() exists, so a script without it fails on
    // what the cuts do, below.)
    if (bodyStart > 0) expect(inBody.length, 'most cuts land inside main()').toBeGreaterThan(8)
    for (const cut of cuts) {
      const m = shMachine('Linux', 'x86_64')
      publishTarGz(LATEST, 'x86_64-unknown-linux-musl')
      const r = await m.piped(text.slice(0, cut))
      const where = `cut at ${cut} (…${text.slice(cut - 30, cut)})`
      expect(requests, `${where}: nothing is downloaded`).toEqual([])
      expect(fs.existsSync(m.dir), `${where}: nothing is written`).toBe(false)
      expect(r.out, `${where}: nothing runs`).toBe('')
      if (cut > bodyStart && cut <= bodyEnd) expect(r.code, `${where}: exits non-zero`).not.toBe(0)
      requests.length = 0
    }
    // The whole script from standard input works.
    const m = shMachine('Linux', 'x86_64')
    publishTarGz(LATEST, 'x86_64-unknown-linux-musl')
    const r = await m.piped(text)
    expect(r.code, r.err).toBe(0)
    expect(fs.existsSync(m.dest)).toBe(true)
  })

  it('prints its help without downloading, also from standard input', async () => {
    const m = shMachine('Linux', 'x86_64')
    for (const r of [await m.install('--help'), await run('sh', ['-s', '--', '--help'], { PATH: process.env.PATH ?? '', HOME: m.home }, fs.readFileSync(SH, 'utf8'))]) {
      expect(r.code, r.err).toBe(0)
      expect(r.out).toContain('Usage: install.sh [--version X] [--dir D]')
    }
    expect(requests).toEqual([])
  })

  it('fails when SHA256SUMS has no line for the archive', async () => {
    const m = shMachine('Linux', 'x86_64')
    const archive = publishTarGz(LATEST, 'x86_64-unknown-linux-musl')
    served.set(`/releases/download/v${LATEST}/SHA256SUMS`, Buffer.from(`${'1'.repeat(64)}  other.tar.gz\n`))
    const r = await m.install()
    expect(r.code).toBe(1)
    expect(r.err).toContain(`SHA256SUMS has no line for ${archive}`)
    expect(fs.existsSync(m.dest)).toBe(false)
  })
})

describe('install.sh: PATH', () => {
  const linux = (opts: Parameters<typeof shMachine>[3] = {}, dirName?: string) => {
    const m = shMachine('Linux', 'x86_64', dirName, opts)
    publishTarGz(LATEST, 'x86_64-unknown-linux-musl')
    return m
  }
  const mac = (opts: Parameters<typeof shMachine>[3] = {}) => {
    const m = shMachine('Darwin', 'arm64', undefined, opts)
    publishTarGz(LATEST, 'aarch64-apple-darwin')
    return m
  }

  describe.skipIf(!hasPython)('in a terminal', () => {
    for (const answer of ['y', '', 'Yes']) {
      it(`asks, and "${answer}" adds the folder to ~/.zshrc once`, async () => {
        const m = mac()
        const r = await m.inTerminal(answer)
        expect(r.code, r.out).toBe(0)
        expect(r.out).toContain(`porter-install: ${m.dir} is not on your PATH yet, so typing \`porter\` would not work`)
        expect(r.out).toContain(PROMPT)
        const zshrc = path.join(m.home, '.zshrc')
        expect(fs.readFileSync(zshrc, 'utf8')).toBe(`\n${MARK}\nexport PATH="${m.dir}:$PATH"\n`)
        expect(m.found(zshrc), 'a new shell finds porter').toBe(m.dest)
        expect(r.out).toContain(`porter-install: added ${m.dir} to your PATH in ~/.zshrc`)
        expect(nextSteps(r.out)).toEqual([
          '  1. Open a new terminal window (or run: source ~/.zshrc)',
          `  2. ${DAEMON_STEP}`,
          `  3. ${OPEN_STEP}`,
        ])
      })
    }

    for (const answer of ['n', 'no', 'later', '<eof>']) {
      it(`asks, and "${answer}" leaves every profile alone`, async () => {
        const m = mac()
        fs.writeFileSync(path.join(m.home, '.zshrc'), 'alias ll="ls -l"\n')
        const r = await m.inTerminal(answer)
        expect(r.code, r.out).toBe(0)
        expect(r.out).toContain(PROMPT)
        expect(fs.readFileSync(path.join(m.home, '.zshrc'), 'utf8')).toBe('alias ll="ls -l"\n')
        expect(rcFiles(m.home)).toEqual(['.zshrc'])
        expect(nextSteps(r.out)).toEqual([
          '  1. Add Porter to your PATH: add this line to ~/.zshrc, then open a new terminal window:',
          `       export PATH="${m.dir}:$PATH"`,
          `  2. ${DAEMON_STEP}`,
          `  3. ${OPEN_STEP}`,
        ])
      })
    }

    for (const [how, args, env] of [
      ['--no-modify-path', ['--no-modify-path'], {}],
      ['PORTER_INSTALL_MODIFY_PATH=no', [], { PORTER_INSTALL_MODIFY_PATH: 'no' }],
      ['--no-modify-path over PORTER_INSTALL_MODIFY_PATH=yes', ['--no-modify-path'], { PORTER_INSTALL_MODIFY_PATH: 'yes' }],
    ] as const) {
      it(`${how}: does not ask and writes nothing`, async () => {
        const m = linux({ shell: '/bin/bash', env })
        const r = await m.inTerminal('y', ...args)
        expect(r.code, r.out).toBe(0)
        expect(r.out).not.toContain('[Y/n]')
        expect(rcFiles(m.home)).toEqual([])
        expect(nextSteps(r.out)[0]).toBe('  1. Add Porter to your PATH: add this line to ~/.bashrc, then open a new terminal window:')
      })
    }

    it('a folder already on PATH: nothing is asked, and the steps start with the daemon', async () => {
      const m = linux({ shell: '/bin/bash' })
      m.env.PATH = `${m.dir}:${m.env.PATH}`
      const r = await m.inTerminal('y')
      expect(r.code, r.out).toBe(0)
      expect(r.out).not.toContain('[Y/n]')
      expect(r.out).not.toContain('not on your PATH')
      expect(rcFiles(m.home)).toEqual([])
      expect(nextSteps(r.out)).toEqual([`  1. ${DAEMON_STEP}`, `  2. ${OPEN_STEP}`])
    })
  })

  // Without a terminal: --yes or the environment decide.
  for (const [sys, shell, profile, existing] of [
    ['Darwin', '/bin/zsh', '.zshrc', []],
    ['Linux', '/usr/bin/zsh', '.zshrc', []],
    ['Linux', '/bin/bash', '.bashrc', []],
    // A login Terminal on macOS runs bash as a login shell: it reads the
    // first of these that exists, so a new .bash_profile would hide .profile.
    ['Darwin', '/bin/bash', '.bash_profile', []],
    ['Darwin', '/bin/bash', '.bash_login', ['.bash_login', '.profile']],
    ['Darwin', '/bin/bash', '.profile', ['.profile']],
    ['Darwin', '/opt/homebrew/bin/bash', '.bash_profile', ['.bash_profile', '.profile']],
  ] as const) {
    it(`--yes with ${shell} on ${sys} (${existing.join(', ') || 'no profile yet'}) writes ${profile}`, async () => {
      const m = sys === 'Darwin' ? mac({ shell }) : linux({ shell })
      for (const f of existing) fs.writeFileSync(path.join(m.home, f), `# ${f} of the user`)
      const r = await m.install('--yes')
      expect(r.code, r.err).toBe(0)
      const file = path.join(m.home, profile)
      const before = existing.includes(profile as never) ? `# ${profile} of the user\n` : ''
      expect(fs.readFileSync(file, 'utf8')).toBe(`${before}\n${MARK}\nexport PATH="${m.dir}:$PATH"\n`)
      for (const f of existing.filter((f) => f !== profile)) {
        expect(fs.readFileSync(path.join(m.home, f), 'utf8'), `${f} is untouched`).toBe(`# ${f} of the user`)
      }
      expect(rcFiles(m.home).sort()).toEqual([...new Set([profile, ...existing])].sort())
      expect(m.found(file)).toBe(m.dest)
      expect(nextSteps(r.out)[0]).toBe(`  1. Open a new terminal window (or run: source ~/${profile})`)
    })
  }

  it('zsh with ZDOTDIR writes the .zshrc there', async () => {
    const m = mac()
    const zdot = path.join(m.home, 'zsh')
    m.env.ZDOTDIR = zdot
    const r = await m.install('--yes')
    expect(r.code, r.err).toBe(0)
    expect(marks(path.join(zdot, '.zshrc'))).toBe(1)
    expect(rcFiles(m.home)).toEqual([])
    expect(nextSteps(r.out)[0]).toBe('  1. Open a new terminal window (or run: source ~/zsh/.zshrc)')
  })

  it('fish gets a file of its own in conf.d', async () => {
    const m = linux({ shell: '/usr/bin/fish' })
    const r = await m.install('--yes')
    expect(r.code, r.err).toBe(0)
    const file = path.join(m.home, '.config/fish/conf.d/porter.fish')
    expect(fs.readFileSync(file, 'utf8')).toBe(
      `${MARK}\nif not contains -- '${m.dir}' $PATH\n    set -gx PATH '${m.dir}' $PATH\nend\n`,
    )
    expect(nextSteps(r.out)[0]).toBe('  1. Open a new terminal window (or run: source ~/.config/fish/conf.d/porter.fish)')
    const fish = spawnSync('fish', ['--version'], { stdio: 'ignore' })
    if (fish.status === 0) {
      const f = spawnSync('fish', ['--no-config', '-c', `source '${file}'; and command -v porter`], { encoding: 'utf8', env: { PATH: '/usr/bin:/bin', HOME: m.home } })
      expect(f.stdout.trim()).toBe(m.dest)
    }
  })

  // (An unset SHELL is not tried: bash, which is macOS's sh, fills it in
  // from the user database.)
  for (const shell of ['/bin/ksh', '/bin/sh', '']) {
    it(`--yes with an unknown shell (${shell || 'SHELL empty'}) writes nothing and prints the line`, async () => {
      const m = linux({ shell })
      const r = await m.install('--yes')
      expect(r.code, r.err).toBe(0)
      expect(rcFiles(m.home)).toEqual([])
      expect(nextSteps(r.out).slice(0, 2)).toEqual([
        "  1. Add Porter to your PATH: add this line to your shell's profile, then open a new terminal window:",
        `       export PATH="${m.dir}:$PATH"`,
      ])
    })
  }

  it('fish without consent prints its own line', async () => {
    const m = linux({ shell: '/usr/local/bin/fish' })
    const r = await m.install()
    expect(r.code, r.err).toBe(0)
    expect(rcFiles(m.home)).toEqual([])
    expect(nextSteps(r.out).slice(0, 2)).toEqual([
      '  1. Add Porter to your PATH: run this line, then open a new terminal window:',
      `       fish_add_path '${m.dir}'`,
    ])
  })

  it('PORTER_INSTALL_MODIFY_PATH=yes consents without a terminal', async () => {
    const m = linux({ shell: '/bin/bash', env: { PORTER_INSTALL_MODIFY_PATH: 'yes' } })
    const r = await m.install()
    expect(r.code, r.err).toBe(0)
    expect(marks(path.join(m.home, '.bashrc'))).toBe(1)
  })

  it('refuses a PORTER_INSTALL_MODIFY_PATH that is not yes or no, before downloading', async () => {
    const m = linux({ env: { PORTER_INSTALL_MODIFY_PATH: 'maybe' } })
    const r = await m.install()
    expect(r.code).toBe(1)
    expect(r.err).toContain("PORTER_INSTALL_MODIFY_PATH must be yes or no, not 'maybe'")
    expect(requests).toEqual([])
  })

  it('run twice, the profile holds one block, and the second run says so', async () => {
    const m = mac()
    fs.writeFileSync(path.join(m.home, '.zshrc'), 'export EDITOR=vi') // no final newline
    expect((await m.install('--yes')).code).toBe(0)
    const r = await m.install('--yes')
    expect(r.code, r.err).toBe(0)
    const zshrc = path.join(m.home, '.zshrc')
    expect(fs.readFileSync(zshrc, 'utf8')).toBe(`export EDITOR=vi\n\n${MARK}\nexport PATH="${m.dir}:$PATH"\n`)
    expect(r.out).toContain(`porter-install: ~/.zshrc already adds ${m.dir} to your PATH`)
    expect(nextSteps(r.out)[0], 'this terminal still lacks it').toBe('  1. Open a new terminal window (or run: source ~/.zshrc)')
  })

  for (const line of ['export PATH="$HOME/.local/bin:$PATH"', "export PATH=~/.local/bin:$PATH", 'path+=($HOME/.local/bin)']) {
    it(`a line the user wrote (${line}) counts as done`, async () => {
      const m = mac()
      fs.writeFileSync(path.join(m.home, '.zshrc'), `${line}\n`)
      const r = await m.install('--yes')
      expect(r.code, r.err).toBe(0)
      expect(fs.readFileSync(path.join(m.home, '.zshrc'), 'utf8')).toBe(`${line}\n`)
      expect(r.out).toContain('already adds')
    })
  }

  it('a folder whose name needs quoting is written so a shell reads it back', async () => {
    const m = linux({ shell: '/bin/bash' }, `odd "dir" $x 'q' \\ b`)
    const r = await m.install('--yes', '--dir', m.dir)
    expect(r.code, r.err).toBe(0)
    const bashrc = path.join(m.home, '.bashrc')
    expect(m.found(bashrc)).toBe(m.dest)
    expect(nextSteps(r.out)[0]).toBe('  1. Open a new terminal window (or run: source ~/.bashrc)')
    const r2 = await m.install('--yes', '--dir', m.dir)
    expect(r2.code, r2.err).toBe(0)
    expect(marks(bashrc), 'detected again by its marker').toBe(1)
    // Declined, the line printed reads the folder back too.
    const m2 = linux({ shell: '/bin/bash' }, `odd "dir" $x 'q' \\ b`)
    const r3 = await m2.install('--dir', m2.dir)
    const line = nextSteps(r3.out)[1].trim()
    fs.writeFileSync(path.join(m2.home, 'by-hand'), `${line}\n`)
    expect(m2.found(path.join(m2.home, 'by-hand'))).toBe(m2.dest)
  })

  // Lines that name the folder but do not put it on PATH: each still gets
  // the block (review M1).
  for (const [what, line] of [
    ['zsh completions in fpath', 'fpath=(~/.local/bin $fpath)'],
    ['a folder that starts with it', 'export PATH="$HOME/.local/bin2:$PATH"'],
    ['an alias, with PATH in a comment', "alias bins='ls ~/.local/bin' # check PATH"],
    ['our block for another --dir', `${MARK}\nexport PATH="/opt/elsewhere/bin:$PATH"`],
    ['a commented-out PATH line', '# export PATH="$HOME/.local/bin:$PATH"'],
  ] as const) {
    it(`${what} does not count as done`, async () => {
      const m = mac()
      const zshrc = path.join(m.home, '.zshrc')
      fs.writeFileSync(zshrc, `${line}\n`)
      const r = await m.install('--yes')
      expect(r.code, r.err).toBe(0)
      expect(r.out).not.toContain('already adds')
      expect(fs.readFileSync(zshrc, 'utf8')).toBe(`${line}\n\n${MARK}\nexport PATH="${m.dir}:$PATH"\n`)
    })
  }

  for (const line of ['export PATH="$HOME/.local/bin/:$PATH"', 'export PATH=${HOME}/.local/bin:$PATH', "set -gx PATH ~/.local/bin $PATH", 'fish_add_path ~/.local/bin', 'PATH="$PATH:$HOME/.local/bin" # mine']) {
    it(`and a PATH line of the user's (${line}) does`, async () => {
      const m = mac()
      fs.writeFileSync(path.join(m.home, '.zshrc'), `${line}\n`)
      const r = await m.install('--yes')
      expect(r.code, r.err).toBe(0)
      expect(fs.readFileSync(path.join(m.home, '.zshrc'), 'utf8')).toBe(`${line}\n`)
    })
  }

  it('a profile with CRLF line ends: a user line in it counts, and a new block is still read back', async () => {
    const m = linux({ shell: '/bin/bash' })
    const bashrc = path.join(m.home, '.bashrc')
    fs.writeFileSync(bashrc, 'export PATH="$HOME/.local/bin:$PATH"\r\n')
    expect((await m.install('--yes')).out).toContain('already adds')
    fs.writeFileSync(bashrc, 'alias ll="ls -l"\r\n')
    const r = await m.install('--yes')
    expect(r.code, r.err).toBe(0)
    expect(m.found(bashrc)).toBe(m.dest)
    expect(marks(bashrc)).toBe(1)
  })

  it('a symlinked .zshrc gets the block in its target, and stays a link', async () => {
    const m = mac()
    const target = path.join(m.home, 'dotfiles-zshrc')
    fs.writeFileSync(target, 'export EDITOR=vi\n')
    fs.symlinkSync(target, path.join(m.home, '.zshrc'))
    const r = await m.install('--yes')
    expect(r.code, r.err).toBe(0)
    expect(fs.lstatSync(path.join(m.home, '.zshrc')).isSymbolicLink()).toBe(true)
    expect(marks(target)).toBe(1)
  })

  for (const [what, prepare] of [
    ['read-only', (file: string) => fs.chmodSync(file, 0o444)],
    // As home-manager leaves it: a link into a store nobody may write.
    [
      'a link into a read-only folder',
      (file: string) => {
        const store = path.join(path.dirname(file), 'store')
        fs.mkdirSync(store)
        fs.renameSync(file, path.join(store, 'zshrc'))
        fs.symlinkSync(path.join(store, 'zshrc'), file)
        fs.chmodSync(path.join(store, 'zshrc'), 0o444)
        fs.chmodSync(store, 0o555)
      },
    ],
  ] as const) {
    it(`a profile that cannot be written (${what}) does not fail the install`, async () => {
      if (process.getuid?.() === 0) return // root writes anyway
      const m = mac()
      const zshrc = path.join(m.home, '.zshrc')
      fs.writeFileSync(zshrc, 'export EDITOR=vi\n')
      prepare(zshrc)
      try {
        const r = await m.install('--yes')
        expect(r.code, r.err).toBe(0)
        expect(fs.readFileSync(zshrc, 'utf8')).toBe('export EDITOR=vi\n')
        expect(r.out).toContain('porter-install: warning: cannot write to ~/.zshrc; nothing was changed there')
        expect(nextSteps(r.out).slice(0, 2)).toEqual([
          '  1. Add Porter to your PATH: add this line to ~/.zshrc, then open a new terminal window:',
          `       export PATH="${m.dir}:$PATH"`,
        ])
        expect(fs.existsSync(m.dest)).toBe(true)
      } finally {
        fs.chmodSync(path.join(m.home), 0o755)
        if (fs.existsSync(path.join(m.home, 'store'))) fs.chmodSync(path.join(m.home, 'store'), 0o755)
      }
    })
  }

  const zsh = spawnSync('zsh', ['-c', 'true'], { stdio: 'ignore' }).status === 0
  it.skipIf(!zsh)('ZDOTDIR set in ~/.zshenv (which sh never reads) is found through zsh', async () => {
    const zshPath = spawnSync('sh', ['-c', 'command -v zsh'], { encoding: 'utf8' }).stdout.trim()
    const m = mac({ shell: zshPath })
    fs.writeFileSync(path.join(m.home, '.zshenv'), 'ZDOTDIR=$HOME/zconf\n')
    const r = await m.install('--yes')
    expect(r.code, r.err).toBe(0)
    expect(marks(path.join(m.home, 'zconf/.zshrc'))).toBe(1)
    expect(fs.existsSync(path.join(m.home, '.zshrc'))).toBe(false)
  })

  it('--dir given through a symlink: PATH and a profile may name it either way', async () => {
    const m = linux({ shell: '/bin/bash' })
    const link = path.join(m.home, 'bin-link')
    fs.mkdirSync(m.dir, { recursive: true })
    fs.symlinkSync(m.dir, link)
    // On PATH as given (with a trailing /): nothing asked, nothing written.
    m.env.PATH = `${link}/:${m.env.PATH}`
    let r = await m.install('--yes', '--dir', link)
    expect(r.code, r.err).toBe(0)
    expect(rcFiles(m.home)).toEqual([])
    expect(nextSteps(r.out)[0]).toBe(`  1. ${DAEMON_STEP}`)
    // In the profile as given: already added.
    m.env.PATH = m.env.PATH.slice(link.length + 2)
    fs.writeFileSync(path.join(m.home, '.bashrc'), `export PATH="$HOME/bin-link:$PATH"\n`)
    r = await m.install('--yes', '--dir', link)
    expect(r.code, r.err).toBe(0)
    expect(r.out).toContain('already adds')
    expect(marks(path.join(m.home, '.bashrc'))).toBe(0)
  })

  for (const [shell, rc] of [['/bin/tcsh', '~/.tcshrc'], ['/bin/csh', '~/.cshrc']] as const) {
    it(`${shell}: prints a csh line, writes nothing`, async () => {
      const m = linux({ shell })
      const r = await m.install('--yes')
      expect(r.code, r.err).toBe(0)
      expect(rcFiles(m.home)).toEqual([])
      expect(nextSteps(r.out).slice(0, 2)).toEqual([
        `  1. Add Porter to your PATH: add this line to ${rc}, then open a new terminal window:`,
        `       set path = (${m.dir} $path)`,
      ])
    })
  }

  it('another porter first on PATH: the daemon step names this one by its path', async () => {
    const m = linux({ shell: '/bin/bash' })
    const elsewhere = path.join(m.home, 'brew/bin')
    fs.mkdirSync(elsewhere, { recursive: true })
    fs.writeFileSync(path.join(elsewhere, 'porter'), '#!/bin/sh\n', { mode: 0o755 })
    m.env.PATH = `${elsewhere}:${m.dir}:${m.env.PATH}`
    const r = await m.install()
    expect(r.code, r.err).toBe(0)
    expect(nextSteps(r.out)).toEqual([`  1. Run: ${m.dest} daemon install   (starts Porter now and at every login)`, `  2. ${OPEN_STEP}`])
  })

  it('the daemon is never mentioned before the PATH is sorted', async () => {
    const m = linux({ shell: '/bin/bash' })
    const r = await m.install()
    expect(r.code, r.err).toBe(0)
    const lines = r.out.trimEnd().split('\n')
    const first = lines.findIndex((l) => l.includes('daemon install'))
    expect(lines[first]).toBe(`  2. ${DAEMON_STEP}`)
    expect(lines[first - 2]).toMatch(/^ {2}1\. Add Porter to your PATH/)
  })
})

// install.ps1 needs PowerShell. On Linux or macOS it runs too (CI's ubuntu
// runner has pwsh): the task lookup is skipped there, so the upgrade test
// covers the binary swap, not the task.
const pwsh = ['pwsh', 'powershell'].find((p) => spawnSync(p, ['-NoProfile', '-Command', '1'], { stdio: 'ignore' }).status === 0)
if (!pwsh) console.warn('SKIPPED install.ps1 tests: no pwsh or powershell on PATH')

describe.skipIf(!pwsh)('install.ps1', () => {
  const target = 'x86_64-pc-windows-msvc'

  async function publishZip(version: string, opts: { badSum?: boolean } = {}): Promise<string> {
    const work = tempDir()
    const content = path.join(work, 'content')
    fs.mkdirSync(content)
    fs.writeFileSync(path.join(content, 'porter.exe'), `fake porter.exe ${version}\n`)
    fs.writeFileSync(path.join(content, 'LICENSE'), 'MIT\n')
    fs.writeFileSync(path.join(content, 'README.md'), '# Porter\n')
    const name = `porter-${version}-${target}.zip`
    const file = path.join(work, name)
    const zip = await run(
      pwsh!,
      ['-NoProfile', '-Command', `Compress-Archive -Path '${content}${path.sep}*' -DestinationPath '${file}'`],
      process.env as Record<string, string>,
    )
    expect(zip.code, zip.err).toBe(0)
    const bytes = fs.readFileSync(file)
    const sum = opts.badSum ? sha256(Buffer.from('something else')) : sha256(bytes)
    served.set(`/releases/download/v${version}/${name}`, bytes)
    served.set(`/releases/download/v${version}/SHA256SUMS`, Buffer.from(`${sum}  ${name}\n`))
    return name
  }

  const q = (t: string) => `'${t.replace(/'/g, "''")}'`
  /**
   * The user's PATH in the registry, faked: with PORTER_INSTALL_TEST_HOOKS=1
   * the script calls these two functions when the caller already has them,
   * so no test reads or writes the real one (on Linux .NET would not keep it
   * anyway).
   */
  const userPathStubs = (file: string) =>
    [
      `function Get-PorterInstallUserPath { if (Test-Path -LiteralPath ${q(file)}) { Get-Content -Raw -LiteralPath ${q(file)} } else { $null } }`,
      `function Set-PorterInstallUserPath([string]$Value) { Set-Content -NoNewline -LiteralPath ${q(file)} -Value $Value }`,
    ].join('\n')

  function psMachine(
    arch: string,
    opts: { userPath?: string | ((dir: string, work: string) => string); env?: Record<string, string>; failSet?: boolean } = {},
  ) {
    const work = tempDir()
    const dir = path.join(work, 'Programs', 'porter')
    const userPathFile = path.join(work, 'user-path')
    if (opts.userPath !== undefined) {
      fs.writeFileSync(userPathFile, typeof opts.userPath === 'string' ? opts.userPath : opts.userPath(dir, work))
    }
    const env: Record<string, string> = {
      ...(process.env as Record<string, string>),
      PATH: PATH_WITHOUT_PORTER,
      PORTER_DOWNLOAD_URL: BASE,
      PROCESSOR_ARCHITECTURE: arch,
      PORTER_INSTALL_TEST_HOOKS: '1',
      ...opts.env,
    }
    /**
     * Runs the script in a session that has the fake user PATH and a session
     * PATH of its own; prints that session's PATH afterwards. With `answer`
     * (null: no answer, as at the end of input) the question is answered
     * through the answer hook.
     */
    const install = (...args: string[]) => installAnswering(undefined, ...args)
    const installAnswering = (answer: string | null | undefined, ...args: string[]) => {
      const wrapper = path.join(work, 'run.ps1')
      fs.writeFileSync(
        wrapper,
        [
          userPathStubs(userPathFile),
          opts.failSet ? `function Set-PorterInstallUserPath([string]$Value) { throw 'Requested registry access is not allowed.' }` : '',
          answer === undefined ? '' : `function Read-PorterInstallAnswer { ${answer === null ? '$null' : `Write-Host ${q(answer)}; ${q(answer)}`} }`,
          `$env:Path = 'C:\\Windows\\system32;C:\\Windows'`,
          `& ${q(PS1)} -InstallDir ${q(dir)} ${args.join(' ')}`,
          `"SESSION PATH: $env:Path"`,
        ].join('\n'),
      )
      return run(pwsh!, ['-NoProfile', '-NonInteractive', '-File', wrapper], env)
    }
    /** As a user's console would not: standard input redirected, `input` in it, no -NonInteractive. */
    const installWithStdin = (input: string, ...args: string[]) => {
      const wrapper = path.join(work, 'run-stdin.ps1')
      fs.writeFileSync(
        wrapper,
        [userPathStubs(userPathFile), `$env:Path = 'C:\\Windows'`, `& ${q(PS1)} -InstallDir ${q(dir)} ${args.join(' ')}`, `"SESSION PATH: $env:Path"`].join('\n'),
      )
      return run(pwsh!, ['-NoProfile', '-File', wrapper], env, input)
    }
    const userPath = () => (fs.existsSync(userPathFile) ? fs.readFileSync(userPathFile, 'utf8') : undefined)
    return { dir, work, userPathFile, dest: path.join(dir, 'porter.exe'), env, install, installAnswering, installWithStdin, userPath }
  }

  /** The script's own lines: without the wrapper's SESSION PATH line. */
  const own = (out: string) => out.replace(/^SESSION PATH: .*\n?/m, '')
  const session = (out: string) => /^SESSION PATH: (.*)$/m.exec(out)?.[1]
  const WIN_DAEMON = 'Run: porter daemon install   (starts Porter now and at every logon)'
  const manualSteps = (dir: string) => [
    '  1. Add Porter to your PATH: run the installer again and press Enter at the question, or run:',
    `       & ([scriptblock]::Create((irm https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.ps1))) -Yes -InstallDir '${dir}'`,
    `  2. ${WIN_DAEMON}`,
    `  3. ${OPEN_STEP}`,
  ]

  it('installs the latest release and checks its sum', async () => {
    const m = psMachine('AMD64')
    const archive = await publishZip(LATEST)
    const r = await m.install()
    expect(r.code, r.err + r.out).toBe(0)
    expect(requests).toContain(`/releases/download/v${LATEST}/${archive}`)
    expect(fs.readFileSync(m.dest, 'utf8')).toBe(`fake porter.exe ${LATEST}\n`)
    expect(r.out, 'not interactive: nothing is asked').not.toContain('[Y/n]')
    expect(m.userPath(), 'no consent: the user PATH is not written').toBeUndefined()
    expect(nextSteps(own(r.out))).toEqual(manualSteps(m.dir))
  })

  for (const [how, args, env] of [
    ['-Yes', ['-Yes'], {}],
    ['PORTER_INSTALL_MODIFY_PATH=yes', [], { PORTER_INSTALL_MODIFY_PATH: 'yes' }],
  ] as const) {
    it(`${how} adds the folder to the user PATH once, and to this session`, async () => {
      const m = psMachine('AMD64', { userPath: '%USERPROFILE%\\AppData\\Local\\Microsoft\\WindowsApps;C:\\Tools', env })
      await publishZip(LATEST)
      const r = await m.install(...args)
      expect(r.code, r.err + r.out).toBe(0)
      expect(m.userPath(), 'first, the rest kept as written').toBe(`${m.dir};%USERPROFILE%\\AppData\\Local\\Microsoft\\WindowsApps;C:\\Tools`)
      expect(session(r.out), 'porter works in this window at once').toBe(`${m.dir};C:\\Windows\\system32;C:\\Windows`)
      expect(r.out).toContain(`porter-install: added ${m.dir} to your user PATH`)
      expect(nextSteps(own(r.out)), 'no new window needed').toEqual([`  1. ${WIN_DAEMON}`, `  2. ${OPEN_STEP}`])
      const again = await m.install(...args)
      expect(again.code, again.err + again.out).toBe(0)
      expect(m.userPath(), 'run twice, added once').toBe(`${m.dir};%USERPROFILE%\\AppData\\Local\\Microsoft\\WindowsApps;C:\\Tools`)
    })
  }

  it('an empty user PATH becomes the folder alone', async () => {
    const m = psMachine('AMD64')
    await publishZip(LATEST)
    const r = await m.install('-Yes')
    expect(r.code, r.err + r.out).toBe(0)
    expect(m.userPath()).toBe(m.dir)
  })

  for (const [answer, added] of [['y', true], ['', true], ['Yes', true], ['n', false], ['nope', false], [null, false]] as const) {
    it(`asks, and "${answer}" ${added ? 'adds the folder' : 'changes nothing'}`, async () => {
      const m = psMachine('AMD64', { userPath: 'C:\\Tools' })
      await publishZip(LATEST)
      const r = await m.installAnswering(answer)
      expect(r.code, r.err + r.out).toBe(0)
      expect(r.out).toContain('Add Porter to your PATH so you can type `porter`? [Y/n] ')
      expect(m.userPath()).toBe(added ? `${m.dir};C:\\Tools` : 'C:\\Tools')
      expect(nextSteps(own(r.out))).toEqual(added ? [`  1. ${WIN_DAEMON}`, `  2. ${OPEN_STEP}`] : manualSteps(m.dir))
    })
  }

  it('-NoModifyPath wins over PORTER_INSTALL_MODIFY_PATH=yes and asks nothing', async () => {
    const m = psMachine('AMD64', { userPath: 'C:\\Tools', env: { PORTER_INSTALL_MODIFY_PATH: 'yes' } })
    await publishZip(LATEST)
    const r = await m.installAnswering('y', '-NoModifyPath')
    expect(r.code, r.err + r.out).toBe(0)
    expect(r.out).not.toContain('[Y/n]')
    expect(m.userPath()).toBe('C:\\Tools')
    expect(nextSteps(own(r.out))).toEqual(manualSteps(m.dir))
  })

  for (const [what, input] of [
    ['empty', ''],
    ['holding a yes', 'y\n'],
  ] as const) {
    it(`standard input redirected (${what}): no question, no change (review M3)`, async () => {
      const m = psMachine('AMD64', { userPath: 'C:\\Tools' })
      await publishZip(LATEST)
      const r = await m.installWithStdin(input)
      expect(r.code, r.err + r.out).toBe(0)
      expect(r.out).not.toContain('[Y/n]')
      expect(m.userPath()).toBe('C:\\Tools')
      expect(session(r.out)).toBe('C:\\Windows')
      expect(nextSteps(own(r.out))).toEqual(manualSteps(m.dir))
    })
  }

  it('a user PATH that cannot be written does not fail the install (review M4)', async () => {
    const m = psMachine('AMD64', { userPath: 'C:\\Tools', failSet: true })
    await publishZip(LATEST)
    const r = await m.install('-Yes')
    expect(r.code, r.err + r.out).toBe(0)
    expect(r.out).toContain('porter-install: warning: cannot change your user PATH (Requested registry access is not allowed.); nothing was changed')
    expect(session(r.out), 'nor this session').toBe('C:\\Windows\\system32;C:\\Windows')
    expect(nextSteps(own(r.out))).toEqual(manualSteps(m.dir))
    expect(fs.existsSync(m.dest)).toBe(true)
  })

  it('without PORTER_INSTALL_TEST_HOOKS, functions of the hook names are ignored', async () => {
    const m = psMachine('AMD64', { userPath: 'C:\\Tools', env: { PORTER_INSTALL_TEST_HOOKS: '' } })
    await publishZip(LATEST)
    const r = await m.install('-Yes')
    expect(r.code, r.err + r.out).toBe(0)
    expect(m.userPath(), 'the fake was not called').toBe('C:\\Tools')
    // The script's own functions ran: on Linux they cannot write a user PATH.
    expect(r.out).toContain('cannot change your user PATH (the user PATH can be changed on Windows only)')
  })

  it('another porter on PATH: the daemon step names this one by its path', async () => {
    const m = psMachine('AMD64', { userPath: 'C:\\Tools' })
    const elsewhere = path.join(m.work, 'other-bin')
    fs.mkdirSync(elsewhere)
    fs.writeFileSync(path.join(elsewhere, 'porter'), '#!/bin/sh\n', { mode: 0o755 })
    m.env.PATH = `${elsewhere}${path.delimiter}${m.env.PATH}`
    await publishZip(LATEST)
    const r = await m.install('-Yes')
    expect(r.code, r.err + r.out).toBe(0)
    expect(nextSteps(own(r.out))[0]).toBe(`  1. Run: & '${m.dest}' daemon install   (starts Porter now and at every logon)`)
  })

  it('refuses a PORTER_INSTALL_MODIFY_PATH that is not yes or no, before downloading', async () => {
    const m = psMachine('AMD64', { env: { PORTER_INSTALL_MODIFY_PATH: 'maybe' } })
    const r = await m.install()
    expect(r.code).not.toBe(0)
    // (pwsh wraps the error at the window's width.)
    expect(r.err + r.out).toContain('PORTER_INSTALL_MODIFY_PATH must be yes or no')
    expect(r.err + r.out).toContain("'maybe'")
    expect(requests).toEqual([])
  })

  for (const [how, written] of [
    ['as %VAR%', (dir: string, work: string) => `%PORTER_TEST_BASE%${dir.slice(work.length)}`],
    ['in another case', (dir: string) => dir.toUpperCase()],
    ['with a trailing \\', (dir: string) => `${dir}\\`],
  ] as const) {
    it(`a folder already in the user PATH (${how}) is not added again; this session gets it`, async () => {
      let base = ''
      const m = psMachine('AMD64', {
        userPath: (dir, work) => {
          base = work
          return `C:\\Tools;${written(dir, work)}`
        },
      })
      await publishZip(LATEST)
      m.env.PORTER_TEST_BASE = base
      {
        const r = await m.installAnswering('y')
        expect(r.code, r.err + r.out).toBe(0)
        expect(r.out, 'nothing is asked').not.toContain('[Y/n]')
        expect(m.userPath()).toBe(`C:\\Tools;${written(m.dir, base)}`)
        expect(session(r.out)).toBe(`${m.dir};C:\\Windows\\system32;C:\\Windows`)
        expect(nextSteps(own(r.out))).toEqual([`  1. ${WIN_DAEMON}`, `  2. ${OPEN_STEP}`])
      }
    })
  }

  it('refuses an archive whose checksum does not match and installs nothing', async () => {
    const m = psMachine('AMD64')
    await publishZip(LATEST, { badSum: true })
    const r = await m.install()
    expect(r.code).not.toBe(0)
    expect(r.err + r.out).toContain('checksum mismatch')
    expect(fs.existsSync(m.dest)).toBe(false)
  })

  it('stops on an unknown processor before downloading', async () => {
    const m = psMachine('x86')
    const r = await m.install()
    expect(r.code).not.toBe(0)
    expect(r.err + r.out).toContain('unsupported processor: x86')
    expect(requests).toEqual([])
  })

  it('run through iex, leaves the session alive and unchanged, failing or not', async () => {
    const work = tempDir()
    const dir = path.join(work, 'Programs', 'porter')
    const userPathFile = path.join(work, 'user-path')
    await publishZip(LATEST)
    const session = [
      userPathStubs(userPathFile),
      `$env:Path = 'C:\\Windows'`,
      `$script = Get-Content -Raw -LiteralPath '${PS1}'`,
      `$env:PORTER_INSTALL_DIR = '${dir}'`,
      // A failure: the session catches it and goes on.
      `$env:PROCESSOR_ARCHITECTURE = 'x86'`,
      `try { $script | iex } catch { "caught: $_" }`,
      // A success.
      `$env:PROCESSOR_ARCHITECTURE = 'AMD64'`,
      `$env:PORTER_INSTALL_MODIFY_PATH = 'yes'`,
      `$script | iex`,
      `"session path: $env:Path"`,
      `"alive; EAP=$ErrorActionPreference; Dest=$([bool](Get-Variable Dest -ErrorAction SilentlyContinue))"`,
    ].join('\n')
    const env = { ...(process.env as Record<string, string>), PORTER_DOWNLOAD_URL: BASE, PORTER_INSTALL_TEST_HOOKS: '1' }
    const r = await run(pwsh!, ['-NoProfile', '-NonInteractive', '-Command', '-'], env, session)
    expect(r.code, r.err + r.out).toBe(0)
    expect(r.out).toContain('caught: porter-install: error: unsupported processor: x86')
    expect(fs.readFileSync(path.join(dir, 'porter.exe'), 'utf8')).toBe(`fake porter.exe ${LATEST}\n`)
    expect(r.out, 'nothing the script set stays in the session').toContain('alive; EAP=Continue; Dest=False')
    expect(r.out, 'but porter works in it at once').toContain(`session path: ${dir};C:\\Windows`)
    expect(fs.readFileSync(userPathFile, 'utf8')).toBe(dir)
  })

  it('upgrades over an existing binary', async () => {
    const m = psMachine('AMD64')
    await publishZip('2.0.0')
    expect((await m.install('-Version', 'v2.0.0')).code).toBe(0)
    await publishZip(LATEST)
    const r = await m.install()
    expect(r.code, r.err + r.out).toBe(0)
    expect(r.out).toContain(`upgraded ${m.dest} to ${LATEST}`)
    expect(fs.readFileSync(m.dest, 'utf8')).toBe(`fake porter.exe ${LATEST}\n`)
    expect(fs.readdirSync(m.dir)).toEqual(['porter.exe'])
  })
})

describe('Homebrew formula', () => {
  const RENDER = path.join(ROOT, 'packaging/homebrew/render-formula.sh')
  const TARGETS = ['aarch64-apple-darwin', 'x86_64-apple-darwin', 'aarch64-unknown-linux-musl', 'x86_64-unknown-linux-musl']

  function sums(version: string, targets: string[]): string {
    const file = path.join(tempDir(), 'SHA256SUMS')
    const lines = targets.map((t, i) => `${String(i + 1).repeat(64)}  porter-${version}-${t}.tar.gz`)
    lines.push(`${'f'.repeat(64)}  porter-${version}-x86_64-pc-windows-msvc.zip`)
    fs.writeFileSync(file, lines.join('\n') + '\n')
    return file
  }

  it('fills the version and each archive sum from SHA256SUMS', () => {
    const r = spawnSync('sh', [RENDER, 'v2.0.1', sums('2.0.1', TARGETS)], { encoding: 'utf8' })
    expect(r.status, r.stderr).toBe(0)
    expect(r.stdout).not.toMatch(/@[A-Z0-9:_-]+@/)
    expect(r.stdout.startsWith('class Porter < Formula'), 'the template header is dropped').toBe(true)
    expect(r.stdout, 'the version comes from the URLs').not.toContain('version "')
    TARGETS.forEach((t, i) => {
      const url = `https://github.com/MANikishin/porter/releases/download/v2.0.1/porter-2.0.1-${t}.tar.gz`
      expect(r.stdout).toContain(`url "${url}"\n      sha256 "${String(i + 1).repeat(64)}"`)
    })
    expect(r.stdout).toContain('shell_output("#{bin}/porter --version")')
    expect(r.stdout).toContain('porter daemon install')
    if (spawnSync('ruby', ['-v'], { stdio: 'ignore' }).status === 0) {
      const file = path.join(tempDir(), 'porter.rb')
      fs.writeFileSync(file, r.stdout)
      const syntax = spawnSync('ruby', ['-c', file], { encoding: 'utf8' })
      expect(syntax.status, syntax.stderr).toBe(0)
    }
  })

  it('prints nothing and fails when an archive is missing from SHA256SUMS', () => {
    const r = spawnSync('sh', [RENDER, '2.0.1', sums('2.0.1', TARGETS.slice(1))], { encoding: 'utf8' })
    expect(r.status).toBe(1)
    expect(r.stdout).toBe('')
    expect(r.stderr).toContain('has no SHA-256 for porter-2.0.1-aarch64-apple-darwin.tar.gz')
  })
})
