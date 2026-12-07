import { createServer } from 'node:http'

const port = Number(process.argv[2])
const host = process.argv[3] ?? '127.0.0.1'
createServer((_, res) => res.end('ok')).listen(port, host, () => console.log(`listening ${host}:${port}`))
setInterval(() => console.log(`tick ${Date.now()}`), 100)
