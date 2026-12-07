// The release scripts of scripts/release/ against the archive contract that
// the install scripts and the Homebrew formula read (T17a): names, contents,
// SHA256SUMS, the version check, and the checks a release binary must pass.
// Everything runs on made-up files in a temp folder; nothing is built.
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'

const ROOT = path.resolve(import.meta.dirname, '../..')
const SCRIPTS = path.join(ROOT, 'scripts/release')

const temps: string[] = []
afterEach(() => {
  for (const d of temps.splice(0)) fs.rmSync(d, { recursive: true, force: true })
})
function tempDir(): string {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'porter-release-test-'))
  temps.push(d)
  return d
}

function run(script: string, args: string[], env: Record<string, string> = {}) {
  return spawnSync('bash', [path.join(SCRIPTS, script), ...args], {
    cwd: ROOT,
    encoding: 'utf8',
    env: { ...process.env, ...env },
  })
}

function fakeBinary(dir: string, name: string, content = 'fake porter binary\n'): string {
  const file = path.join(dir, name)
  fs.writeFileSync(file, content)
  fs.chmodSync(file, 0o755)
  return file
}

describe('version.sh', () => {
  const cargoVersion = /^version = "([^"]+)"/m.exec(
    fs.readFileSync(path.join(ROOT, 'crates/porter/Cargo.toml'), 'utf8'),
  )![1]

  it('prints the version of crates/porter/Cargo.toml without a tag', () => {
    const r = run('version.sh', [])
    expect(r.status, r.stderr).toBe(0)
    expect(r.stdout.trim()).toBe(cargoVersion)
  })

  it('accepts the tag v<version> and prints the version without the v', () => {
    const r = run('version.sh', [`v${cargoVersion}`])
    expect(r.status, r.stderr).toBe(0)
    expect(r.stdout.trim()).toBe(cargoVersion)
  })

  it('refuses a tag that does not match Cargo.toml', () => {
    const r = run('version.sh', ['v9.9.9'])
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('v9.9.9')
    expect(r.stderr).toContain(cargoVersion)
  })
})

describe('package.sh', () => {
  it('packs a unix target as porter-<version>-<target>.tar.gz with porter, LICENSE and README.md', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter')
    const out = path.join(dir, 'out')
    const r = run('package.sh', ['2.0.0', 'aarch64-apple-darwin', bin, out])
    expect(r.status, r.stderr).toBe(0)
    const archive = path.join(out, 'porter-2.0.0-aarch64-apple-darwin.tar.gz')
    expect(r.stdout.trim()).toBe(archive)
    expect(fs.readdirSync(out)).toEqual(['porter-2.0.0-aarch64-apple-darwin.tar.gz'])

    const listing = execFileSync('tar', ['-tzf', archive], { encoding: 'utf8' })
    expect(listing.trim().split('\n').sort()).toEqual(['LICENSE', 'README.md', 'porter'])

    const x = path.join(dir, 'x')
    fs.mkdirSync(x)
    execFileSync('tar', ['-xzf', archive, '-C', x])
    expect(fs.readFileSync(path.join(x, 'porter'), 'utf8')).toBe('fake porter binary\n')
    expect(fs.statSync(path.join(x, 'porter')).mode & 0o111).toBe(0o111)
    expect(fs.readFileSync(path.join(x, 'LICENSE'))).toEqual(fs.readFileSync(path.join(ROOT, 'LICENSE')))
    expect(fs.readFileSync(path.join(x, 'README.md'))).toEqual(fs.readFileSync(path.join(ROOT, 'README.md')))
  })

  it('stores no owner name in the tar (the archive is published)', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter')
    const out = path.join(dir, 'out')
    const r = run('package.sh', ['2.0.0', 'x86_64-unknown-linux-musl', bin, out])
    expect(r.status, r.stderr).toBe(0)
    const verbose = execFileSync('tar', ['-tvzf', path.join(out, 'porter-2.0.0-x86_64-unknown-linux-musl.tar.gz')], {
      encoding: 'utf8',
    })
    expect(verbose).not.toContain(os.userInfo().username)
    // No AppleDouble companions or extended-attribute entries from macOS.
    expect(verbose).not.toMatch(/\._/)
  })

  it('packs the Windows target as a zip holding porter.exe', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter.exe')
    const out = path.join(dir, 'out')
    const r = run('package.sh', ['2.0.0', 'x86_64-pc-windows-msvc', bin, out])
    expect(r.status, r.stderr).toBe(0)
    const archive = path.join(out, 'porter-2.0.0-x86_64-pc-windows-msvc.zip')
    expect(fs.existsSync(archive)).toBe(true)
    const listing = execFileSync('unzip', ['-Z1', archive], { encoding: 'utf8' })
    expect(listing.trim().split('\n').sort()).toEqual(['LICENSE', 'README.md', 'porter.exe'])
  })

  it('gives byte-identical archives for the same binary packed twice (tar.gz and zip)', async () => {
    const dir = tempDir()
    const env = { SOURCE_DATE_EPOCH: '1767225600' } // 2026-01-01T00:00:00Z
    for (const [target, exe, ext] of [
      ['x86_64-unknown-linux-musl', 'porter', 'tar.gz'],
      ['x86_64-pc-windows-msvc', 'porter.exe', 'zip'],
    ]) {
      const bin = fakeBinary(dir, exe)
      const hashes: string[] = []
      for (const round of ['a', 'b']) {
        const out = path.join(dir, `${target}-${round}`)
        // A second apart: a timestamp taken from the clock would differ.
        if (round === 'b') await new Promise((r) => setTimeout(r, 1100))
        const r = run('package.sh', ['2.0.0', target, bin, out], env)
        expect(r.status, r.stderr).toBe(0)
        const bytes = fs.readFileSync(path.join(out, `porter-2.0.0-${target}.${ext}`))
        hashes.push(createHash('sha256').update(bytes).digest('hex'))
      }
      expect(hashes[0], target).toBe(hashes[1])
    }
  })

  it('stamps the files with SOURCE_DATE_EPOCH', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter')
    const out = path.join(dir, 'out')
    const r = run('package.sh', ['2.0.0', 'x86_64-unknown-linux-musl', bin, out], { SOURCE_DATE_EPOCH: '1767225600' })
    expect(r.status, r.stderr).toBe(0)
    const x = path.join(dir, 'x')
    fs.mkdirSync(x)
    execFileSync('tar', ['-xzf', path.join(out, 'porter-2.0.0-x86_64-unknown-linux-musl.tar.gz'), '-C', x])
    for (const f of ['porter', 'LICENSE', 'README.md']) {
      expect(fs.statSync(path.join(x, f)).mtimeMs, f).toBe(1767225600 * 1000)
    }
  })

  it('refuses a target outside the contract', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter')
    const r = run('package.sh', ['2.0.0', 'x86_64-unknown-linux-gnu', bin, path.join(dir, 'out')])
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('x86_64-unknown-linux-gnu')
  })

  it('refuses a version with a leading v', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter')
    const r = run('package.sh', ['v2.0.0', 'aarch64-apple-darwin', bin, path.join(dir, 'out')])
    expect(r.status).not.toBe(0)
  })
})

describe('checksums.sh', () => {
  it('writes SHA256SUMS in sha256sum format, one line per archive, sorted', () => {
    const dir = tempDir()
    const names = [
      'porter-2.0.0-x86_64-pc-windows-msvc.zip',
      'porter-2.0.0-aarch64-apple-darwin.tar.gz',
      'porter-2.0.0-x86_64-unknown-linux-musl.tar.gz',
    ]
    for (const n of names) fs.writeFileSync(path.join(dir, n), `content of ${n}`)
    fs.writeFileSync(path.join(dir, 'notes.txt'), 'not an archive')
    const r = run('checksums.sh', [dir])
    expect(r.status, r.stderr).toBe(0)
    const lines = fs.readFileSync(path.join(dir, 'SHA256SUMS'), 'utf8').split('\n').filter(Boolean)
    const expected = [...names].sort().map((n) => {
      const hash = createHash('sha256').update(`content of ${n}`).digest('hex')
      return `${hash}  ${n}`
    })
    expect(lines).toEqual(expected)
  })

  it('refuses a folder with no archives', () => {
    const r = run('checksums.sh', [tempDir()])
    expect(r.status).not.toBe(0)
  })

  it('with --expect-all, refuses a folder missing one of the five targets', () => {
    const dir = tempDir()
    fs.writeFileSync(path.join(dir, 'porter-2.0.0-aarch64-apple-darwin.tar.gz'), 'x')
    const r = run('checksums.sh', ['--expect-all', '2.0.0', dir])
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('x86_64-pc-windows-msvc')
    expect(fs.existsSync(path.join(dir, 'SHA256SUMS'))).toBe(false)
  })
})

describe('verify-binary.sh', () => {
  const SCRIPT_LINE = '    <script type="module" crossorigin src="/assets/index-Ab12Cd34.js"></script>'
  function panel(dir: string): string {
    const dist = path.join(dir, 'dist')
    fs.mkdirSync(path.join(dist, 'assets'), { recursive: true })
    fs.writeFileSync(
      path.join(dist, 'index.html'),
      `<!doctype html>\n<html lang="en">\n  <head>\n${SCRIPT_LINE}\n  </head>\n</html>\n`,
    )
    fs.writeFileSync(path.join(dist, 'assets/index-Ab12Cd34.js'), 'console.log(1)')
    return dist
  }
  const PANEL_BYTES = `x${SCRIPT_LINE}y assets/index-Ab12Cd34.js z`

  it('passes a binary that carries the panel files and no home path', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter', PANEL_BYTES)
    const r = run('verify-binary.sh', [bin, panel(dir)], { HOME: '/home/somebody-else' })
    expect(r.status, r.stderr).toBe(0)
  })

  it('fails a binary built without the panel', () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter', 'no panel here')
    const r = run('verify-binary.sh', [bin, panel(dir)], { HOME: '/home/somebody-else' })
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('panel')
  })

  it("fails a binary holding only the index's doctype, not this build's index", () => {
    // The first line of any HTML page proves nothing about which panel is inside.
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter', '<!doctype html> assets/index-Ab12Cd34.js')
    const r = run('verify-binary.sh', [bin, panel(dir)], { HOME: '/home/somebody-else' })
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('panel')
  })

  it("fails a binary that holds the builder's home path", () => {
    const dir = tempDir()
    const bin = fakeBinary(dir, 'porter', `${PANEL_BYTES} /home/somebody-else/.cargo/registry/src/x.rs`)
    const r = run('verify-binary.sh', [bin, panel(dir)], { HOME: '/home/somebody-else' })
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('home')
  })

  it("fails a binary that holds the Windows form of the builder's home path", () => {
    // Git Bash shows HOME as /c/Users/x; rustc and the binary see C:\Users\x.
    const dir = tempDir()
    const fakeBin = path.join(dir, 'bin')
    fs.mkdirSync(fakeBin)
    fs.writeFileSync(
      path.join(fakeBin, 'cygpath'),
      '#!/bin/sh\ncase "$1" in -w) echo \'C:\\Users\\somebody-else\' ;; -m) echo C:/Users/somebody-else ;; esac\n',
    )
    fs.chmodSync(path.join(fakeBin, 'cygpath'), 0o755)
    const bin = fakeBinary(dir, 'porter', `${PANEL_BYTES} C:\\Users\\somebody-else\\.cargo\\registry\\x.rs`)
    const r = run('verify-binary.sh', [bin, panel(dir)], {
      HOME: '/c/Users/somebody-else',
      PATH: `${fakeBin}:${process.env.PATH}`,
    })
    expect(r.status).not.toBe(0)
    expect(r.stderr).toContain('home')
  })
})

describe('draft.sh', () => {
  // A fake `gh` on PATH: FAKE_STATE is none | draft | published, FAKE_ASSETS
  // the draft's asset names; every call is appended to FAKE_LOG.
  const FAKE_GH = `#!/bin/sh
echo "$*" >> "$FAKE_LOG"
case "$1 $2" in
  "release view")
    [ "$FAKE_STATE" = none ] && exit 1
    case "$*" in
      *isDraft*) [ "$FAKE_STATE" = draft ] && echo true || echo false ;;
      *assets*) for a in $FAKE_ASSETS; do echo "$a"; done ;;
    esac ;;
esac
exit 0
`
  function setup(state: string, assets = '') {
    const dir = tempDir()
    const fakeBin = path.join(dir, 'bin')
    fs.mkdirSync(fakeBin)
    fs.writeFileSync(path.join(fakeBin, 'gh'), FAKE_GH)
    fs.chmodSync(path.join(fakeBin, 'gh'), 0o755)
    const dist = path.join(dir, 'dist')
    fs.mkdirSync(dist)
    fs.writeFileSync(path.join(dist, 'porter-2.0.0-x86_64-unknown-linux-musl.tar.gz'), 'x')
    const log = path.join(dir, 'gh.log')
    const summary = path.join(dir, 'summary.md')
    fs.writeFileSync(log, '')
    const r = run('draft.sh', [dist], {
      PATH: `${fakeBin}:${process.env.PATH}`,
      FAKE_STATE: state,
      FAKE_ASSETS: assets,
      FAKE_LOG: log,
      GITHUB_STEP_SUMMARY: summary,
      GITHUB_SHA: '0123456789abcdef0123456789abcdef01234567',
      TAG: '',
    })
    const calls = fs.readFileSync(log, 'utf8').trim().split('\n').filter(Boolean)
    const sum = fs.existsSync(summary) ? fs.readFileSync(summary, 'utf8') : ''
    return { r, calls, sum }
  }
  const version = /^version = "([^"]+)"/m.exec(fs.readFileSync(path.join(ROOT, 'crates/porter/Cargo.toml'), 'utf8'))![1]

  it('creates the draft at GITHUB_SHA and uploads the archives when there is none', () => {
    const { r, calls } = setup('none')
    expect(r.status, r.stderr).toBe(0)
    expect(calls.some((c) => c.startsWith(`release create v${version} --draft --target 0123456789abcdef`))).toBe(true)
    expect(calls.some((c) => c.startsWith(`release upload v${version}`) && c.includes('--clobber'))).toBe(true)
  })

  it('deletes a stale SHA256SUMS from the draft and says publish-macos.sh must run again', () => {
    const { r, calls, sum } = setup('draft', 'SHA256SUMS porter-x.tar.gz')
    expect(r.status, r.stderr).toBe(0)
    expect(calls).toContain(`release delete-asset v${version} SHA256SUMS -y`)
    expect(calls.some((c) => c.startsWith('release create'))).toBe(false)
    expect(sum).toContain(`publish-macos.sh v${version}`)
    expect(sum).toMatch(/SHA256SUMS.*removed/)
  })

  it('leaves a draft without SHA256SUMS alone apart from the upload', () => {
    const { r, calls } = setup('draft', 'porter-x.tar.gz')
    expect(r.status, r.stderr).toBe(0)
    expect(calls.some((c) => c.startsWith('release delete-asset'))).toBe(false)
  })

  it('never touches a published release', () => {
    const { r, calls } = setup('published', 'SHA256SUMS')
    expect(r.status).not.toBe(0)
    expect(calls.some((c) => c.startsWith('release upload') || c.startsWith('release delete-asset'))).toBe(false)
  })
})

describe('smoke.sh', () => {
  it('refuses to start when something already listens on its port', async () => {
    const dir = tempDir()
    // A fake binary: the version is right, and its "daemon" would answer.
    const bin = fakeBinary(dir, 'porter', '#!/bin/sh\n[ "$1" = --version ] && echo "porter 2.0.0" && exit 0\nexec sleep 30\n')
    const net = await import('node:net')
    const { spawn } = await import('node:child_process')
    const server = net.createServer((s) => s.destroy())
    await new Promise<void>((res) => server.listen(7723, '127.0.0.1', () => res()))
    try {
      // Spawned, not spawnSync: the listener lives on this event loop.
      const child = spawn('bash', [path.join(SCRIPTS, 'smoke.sh'), bin, '2.0.0', dir, '7723'])
      let stderr = ''
      child.stderr.on('data', (d) => (stderr += d))
      const status = await new Promise<number | null>((res) => child.on('close', res))
      expect(status).not.toBe(0)
      expect(stderr).toContain('7723')
      expect(stderr).toContain('already')
    } finally {
      await new Promise((res) => server.close(res))
    }
  })
})
