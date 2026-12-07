export const VALID = `# yaml-language-server: $schema=https://masters.startend.ru/schemas/port-registry.v1.json
version: 1
allocation:
  block_size: 10
  first_block: 7600
avoid:
  - ports: [3000, 5173, 8000, 8080, 9000]
    reason: дефолты популярных инструментов
  - ports: [8787]
    reason: сторонний Python-процесс
    checked: "2026-08-13"
projects:
  - id: demo
    title: Демо-проект
    path: ~/Dev/demo
    blocks: [7600]
    booked: "2026-10-05"
    services:
      - port: 7600
        id: web
        title: next dev
        kind: process
        cmd: [npm, run, dev, --, -p, 7600]
        cwd: .
        env: { NODE_ENV: development }
        health: { http: / }
      - port: 7601
        id: db
        kind: docker
        compose: { file: docker-compose.yml, service: db }
      - port: 7602
        id: tunnel
        kind: reserved
      - port: 3737
        id: legacy
        kind: process
        cmd: [npm, run, legacy]
        outside_block: зашит в конфиг прода
    history:
      - date: "2026-10-01"
        note: 7603 освобождён
  - id: second
    title: Второй
    blocks: [7610, 7700]
    services:
      - port: 7700
        id: stand
        kind: docker
        container: second-stand
`

/** Замена ровно одного фрагмента; падает, если фрагмента нет — иначе тест проверял бы VALID. */
export function variant(from: string, to: string, base = VALID): string {
  if (!base.includes(from)) throw new Error(`фрагмент не найден: ${from}`)
  return base.replace(from, to)
}

export interface Case {
  name: string
  text: string
  code: string
  /** true — нарушение структуры: ajv-cli обязан его поймать; false — смысловое: ajv-cli его не видит. */
  structural: boolean
}

export const CASES: Case[] = [
  { name: 'дата без кавычек', text: variant('booked: "2026-10-05"', 'booked: 2026-10-05'), code: 'schema-type', structural: true },
  { name: 'дата не в формате YYYY-MM-DD', text: variant('booked: "2026-10-05"', 'booked: "05.10.2026"'), code: 'schema-pattern', structural: true },
  { name: 'cmd строкой', text: variant('cmd: [npm, run, legacy]', 'cmd: "npm run legacy"'), code: 'schema-type', structural: true },
  { name: 'process без cmd', text: variant('        cmd: [npm, run, legacy]\n', ''), code: 'schema-required', structural: true },
  { name: 'docker с container и compose', text: variant('        container: second-stand\n', '        container: second-stand\n        compose: { file: a.yml, service: b }\n'), code: 'schema-oneOf', structural: true },
  { name: 'неизвестный kind', text: variant('kind: reserved', 'kind: service'), code: 'schema-enum', structural: true },
  { name: 'пересечение блоков', text: variant('blocks: [7610, 7700]', 'blocks: [7605, 7700]'), code: 'block-overlap', structural: false },
  { name: 'повтор порта', text: variant('      - port: 7602\n', '      - port: 7601\n'), code: 'port-duplicate', structural: false },
  { name: 'порт вне блока без причины', text: variant('        outside_block: зашит в конфиг прода\n', ''), code: 'port-outside-block', structural: false },
  { name: 'бронь из avoid', text: variant('      - port: 3737\n', '      - port: 9000\n'), code: 'port-in-avoid', structural: false },
  { name: 'повтор id проекта', text: variant('  - id: second', '  - id: demo'), code: 'project-id-duplicate', structural: false },
  { name: 'повтор id службы', text: variant('        id: tunnel', '        id: db'), code: 'service-id-duplicate', structural: false },
  { name: 'порт в чужом блоке', text: variant('      - port: 3737\n', '      - port: 7612\n'), code: 'port-in-foreign-block', structural: false },
]
