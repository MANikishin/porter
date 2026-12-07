/**
 * What v0.1 actually ran for a plain scalar in a service's `cmd` or `env`
 * (plan T5 review, B1): v0.1 read the registry with `yaml` 2.x — YAML 1.2
 * core schema, plus the `timestamp` tag (v0.1's `src/registry/parse.ts`) — and
 * passed every value through `String()` (v0.1's `src/daemon/supervisor.ts`; both
 * removed in T19, kept under the tag v0.1.0-node-legacy). `porter migrate`
 * must write the same strings.
 *
 * It needs only the `yaml` package at v0.1's version (a dev dependency), not the
 * removed v0.1 sources, so it still runs after T19 and reproduces the fixture:
 *
 *   node scripts/v01-cmd-scalars-golden.ts > crates/porter/tests/fixtures/v01-cmd-scalars.json
 */
import { parseDocument } from 'yaml'

/** Made-up plain scalars: every class of YAML 1.2 core value and the 1.1 look-alikes. */
const PLAIN = [
  '0755', '012', '007', '0', '-0', '+12', '42', '1_000', '12_3', '0o17', '0o0', '0x1F', '0xff', '0b101',
  '1.5', '3.0', '1.', '.5', '-.5', '1e3', '1.0e+3', '1e21', '1e-7', '2.5e-7', '0.1', '100000000000000000000',
  '9007199254740993', '.inf', '-.Inf', '+.INF', '.nan', '.NaN',
  'true', 'True', 'TRUE', 'false', 'False', 'yes', 'no', 'on', 'off', 'y', 'n',
  '1:20', '-1:30', '190:20:30', '2026-11-27x', 'NULLish', 'node', '--port', '8.8.8.8',
]

const rows = PLAIN.map((raw) => {
  const doc = parseDocument(`[${raw}]`, { customTags: ['timestamp'] })
  if (doc.errors.length) throw new Error(`${raw}: ${doc.errors[0].message}`)
  const value = (doc.toJS() as unknown[])[0]
  return { raw, ran: String(value), type: typeof value }
})

process.stdout.write(`${JSON.stringify(rows, null, 2)}\n`)
