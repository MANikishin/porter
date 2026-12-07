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

/** Runs a command without blocking the event loop the server lives on. */
function run(cmd: string, args: string[], env: Record<string, string>, input?: string): Promise<Run> {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { env })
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

/** A machine for install.sh: a temp HOME, a faked `uname`, an install dir. */
function shMachine(sys: 'Linux' | 'Darwin', arch: string, dirName = '.local/bin') {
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
  const env = {
    PATH: `${fakeBin}:${process.env.PATH}`,
    HOME: home,
    PORTER_DOWNLOAD_URL: BASE,
    PORTER_FAKE_LOG: log,
  }
  const calls = () => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n') : [])
  const install = (...args: string[]) => run('sh', [SH, ...args], env)
  /** The script as `curl … | sh` runs it: from standard input. */
  const piped = (text: string) => run('sh', ['-s', '--', '--dir', dir], env, text)
  /** Writes a Porter entry into HOME. */
  const entry = (text: string, name?: string) => {
    const file = path.join(home, entryPath(sys, name))
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, text)
    return file
  }
  return { home, dir, dest: path.join(dir, 'porter'), calls, install, piped, entry }
}

/** Files in `home` other than the ones the test made. */
function rcFiles(home: string): string[] {
  return fs.readdirSync(home).filter((f) => /^\.(profile|bash|zsh|zprofile|config\/fish)/.test(f))
}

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
    expect(r.out).toContain('next: run `porter daemon install` once')
    expect(r.out).toContain(`export PATH="${m.dir}:$PATH"`)
    expect(m.calls(), 'the binary is not run on a fresh install').toEqual([])
    expect(rcFiles(m.home), 'no shell rc file is written').toEqual([])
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
      expect(r.out).not.toContain('next: run')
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

  function psMachine(arch: string) {
    const dir = path.join(tempDir(), 'Programs', 'porter')
    const env = { ...(process.env as Record<string, string>), PORTER_DOWNLOAD_URL: BASE, PROCESSOR_ARCHITECTURE: arch }
    const install = (...args: string[]) => run(pwsh!, ['-NoProfile', '-NonInteractive', '-File', PS1, '-InstallDir', dir, ...args], env)
    return { dir, dest: path.join(dir, 'porter.exe'), install }
  }

  it('installs the latest release and checks its sum', async () => {
    const m = psMachine('AMD64')
    const archive = await publishZip(LATEST)
    const r = await m.install()
    expect(r.code, r.err + r.out).toBe(0)
    expect(requests).toContain(`/releases/download/v${LATEST}/${archive}`)
    expect(fs.readFileSync(m.dest, 'utf8')).toBe(`fake porter.exe ${LATEST}\n`)
    expect(r.out).toContain('next: run `porter daemon install` once')
  })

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
    const dir = path.join(tempDir(), 'Programs', 'porter')
    await publishZip(LATEST)
    const session = [
      `$script = Get-Content -Raw -LiteralPath '${PS1}'`,
      `$env:PORTER_INSTALL_DIR = '${dir}'`,
      // A failure: the session catches it and goes on.
      `$env:PROCESSOR_ARCHITECTURE = 'x86'`,
      `try { $script | iex } catch { "caught: $_" }`,
      // A success.
      `$env:PROCESSOR_ARCHITECTURE = 'AMD64'`,
      `$script | iex`,
      `"alive; EAP=$ErrorActionPreference; Dest=$([bool](Get-Variable Dest -ErrorAction SilentlyContinue))"`,
    ].join('\n')
    const env = { ...(process.env as Record<string, string>), PORTER_DOWNLOAD_URL: BASE }
    const r = await run(pwsh!, ['-NoProfile', '-NonInteractive', '-Command', '-'], env, session)
    expect(r.code, r.err + r.out).toBe(0)
    expect(r.out).toContain('caught: porter-install: error: unsupported processor: x86')
    expect(fs.readFileSync(path.join(dir, 'porter.exe'), 'utf8')).toBe(`fake porter.exe ${LATEST}\n`)
    expect(r.out, 'nothing the script set stays in the session').toContain('alive; EAP=Continue; Dest=False')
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
