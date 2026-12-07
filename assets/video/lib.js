// Drawing kit of the Porter video: robots, project windows, docks, captions. Everything is SVG text in a 1280 x 720 stage
const C = { cream:'#fef5e8', ink:'#1a2226', red:'#82241f', orange:'#f99d1b', violet:'#4f4086', slate:'#34454c', sky:'#6f8f9c',
  lilac:'#7b6bc0', ok:'#2F7D4F', muted:'#eee6da', line:'#d0cbc1', paper:'#fffcf9', err:'#C2410C', btn:'#946521', dark:'#28353b', grey:'#6c6e6b' }
const AG = [ { id:'r1', color:C.orange, project:'shop-app' }, { id:'r2', color:C.lilac, project:'blog' }, { id:'r3', color:C.sky, project:'crm-bot' } ]
const WORDMARK_VB = '0 0 328.6 64'
const WORDMARK = (fill, x, y, w) => `<svg x="${x}" y="${y}" width="${w}" height="${w * 64 / 328.6}" viewBox="${WORDMARK_VB}" fill="${fill}"><path class="porter-accent" fill="#82241f" d="M71.88 56L97.33 56L97.33 50.6L71.88 50.6ZM71.88 13.4L97.33 13.4L97.33 8L71.88 8Z"/><path fill-rule="evenodd" d="M8 56L8 8.07L48 8.07Q50.2 8.07 52.03 9.17Q53.87 10.27 54.93 12.07Q56 13.87 56 16.07L56 30.13Q56 32.33 54.93 34.13Q53.87 35.93 52.03 37.03Q50.2 38.13 48 38.13L13.4 38.13L13.4 56ZM16 32.67L48 32.67Q49.07 32.67 49.83 31.93Q50.6 31.2 50.6 30.13L50.6 16.07Q50.6 15 49.83 14.23Q49.07 13.47 48 13.47L16 13.47Q14.93 13.47 14.17 14.23Q13.4 15 13.4 16.07L13.4 30.13Q13.4 31.2 14.17 31.93Q14.93 32.67 16 32.67ZM68.6 56L74.58 56L74.58 50.6L68.6 50.6Q67.53 50.6 66.77 49.83Q66 49.07 66 48L66 16Q66 14.93 66.77 14.17Q67.53 13.4 68.6 13.4L74.58 13.4L74.58 8L68.6 8Q66.4 8 64.57 9.07Q62.73 10.13 61.67 11.97Q60.6 13.8 60.6 16L60.6 48Q60.6 50.2 61.67 52.03Q62.73 53.87 64.57 54.93Q66.4 56 68.6 56ZM100.6 56L94.62 56L94.62 50.6L100.6 50.6Q101.67 50.6 102.43 49.83Q103.2 49.07 103.2 48L103.2 16Q103.2 14.93 102.43 14.17Q101.67 13.4 100.6 13.4L94.62 13.4L94.62 8L100.6 8Q102.8 8 104.63 9.07Q106.47 10.13 107.53 11.97Q108.6 13.8 108.6 16L108.6 48Q108.6 50.2 107.53 52.03Q106.47 53.87 104.63 54.93Q102.8 56 100.6 56ZM156.47 56L141.47 38.13L121.33 38.13L121.33 56L115.93 56L115.93 8.07L155.93 8.07Q158.13 8.07 159.97 9.17Q161.8 10.27 162.87 12.07Q163.93 13.87 163.93 16.07L163.93 30.13Q163.93 32.33 162.87 34.13Q161.8 35.93 159.97 37.03Q158.13 38.13 155.93 38.13L148.53 38.13L163.6 55.93L163.6 56ZM123.93 32.67L155.93 32.67Q157 32.67 157.77 31.93Q158.53 31.2 158.53 30.13L158.53 16.07Q158.53 15 157.77 14.23Q157 13.47 155.93 13.47L123.93 13.47Q122.87 13.47 122.1 14.23Q121.33 15 121.33 16.07L121.33 30.13Q121.33 31.2 122.1 31.93Q122.87 32.67 123.93 32.67ZM189.87 56L189.87 13.4L168.53 13.4L168.53 8L216.53 8L216.53 13.4L195.27 13.4L195.27 56ZM221.67 56L221.67 8L265.47 8L265.47 13.4L227.07 13.4L227.07 29.27L257.93 29.27L257.93 34.73L227.07 34.73L227.07 50.6L265.47 50.6L265.47 56ZM313.13 56L298.13 38.13L278 38.13L278 56L272.6 56L272.6 8.07L312.6 8.07Q314.8 8.07 316.63 9.17Q318.47 10.27 319.53 12.07Q320.6 13.87 320.6 16.07L320.6 30.13Q320.6 32.33 319.53 34.13Q318.47 35.93 316.63 37.03Q314.8 38.13 312.6 38.13L305.2 38.13L320.27 55.93L320.27 56ZM280.6 32.67L312.6 32.67Q313.67 32.67 314.43 31.93Q315.2 31.2 315.2 30.13L315.2 16.07Q315.2 15 314.43 14.23Q313.67 13.47 312.6 13.47L280.6 13.47Q279.53 13.47 278.77 14.23Q278 15 278 16.07L278 30.13Q278 31.2 278.77 31.93Q279.53 32.67 280.6 32.67ZM83.15 46.61L86.05 46.61Q87.12 46.61 87.88 45.84Q88.65 45.08 88.65 44.01L88.65 41.11Q88.65 40.04 87.88 39.28Q87.12 38.51 86.05 38.51L83.15 38.51Q82.08 38.51 81.32 39.28Q80.55 40.04 80.55 41.11L80.55 44.01Q80.55 45.08 81.32 45.84Q82.08 46.61 83.15 46.61ZM83.15 25.73L86.05 25.73Q87.12 25.73 87.88 24.96Q88.65 24.2 88.65 23.13L88.65 20.23Q88.65 19.16 87.88 18.4Q87.12 17.63 86.05 17.63L83.15 17.63Q82.08 17.63 81.32 18.4Q80.55 19.16 80.55 20.23L80.55 23.13Q80.55 24.2 81.32 24.96Q82.08 25.73 83.15 25.73Z"/></svg>`

// A robot with its feet's bottom at y = 152 and its centre at x = 60. Faces: n normal, h happy, x bonk, s sad, k sneaky, w wow
function robot(color, show = 'n', opts = {}) {
  const v = k => `style="opacity:${show === k ? 1 : 0}"`
  const st = `stroke="${C.ink}" stroke-width="3"`
  const eye = `stroke="${C.cream}" stroke-width="4.5" stroke-linecap="round" fill="none"`
  const armUp = opts.armsUp ? 'transform="rotate(-150 23.5 90)"' : ''
  const armUpR = opts.armsUp ? 'transform="rotate(150 96.5 90)"' : ''
  return `
  <ellipse cx="60" cy="153" rx="34" ry="5" fill="${C.ink}" opacity=".14"/>
  <g class="tilt"><g class="bob">
    <rect x="44" y="124" width="10" height="20" rx="4" fill="${C.ink}"/><rect x="66" y="124" width="10" height="20" rx="4" fill="${C.ink}"/>
    <rect x="38" y="141" width="20" height="11" rx="5.5" fill="${C.ink}"/><rect x="62" y="141" width="20" height="11" rx="5.5" fill="${C.ink}"/>
    <g class="arm-l" ${armUp}><rect x="17" y="86" width="13" height="32" rx="6.5" fill="${color}" ${st}/></g>
    <g class="arm-r" ${armUpR}><rect x="90" y="86" width="13" height="32" rx="6.5" fill="${color}" ${st}/></g>
    <rect x="28" y="78" width="64" height="52" rx="17" fill="${C.cream}" ${st}/>
    <circle cx="60" cy="100" r="7" fill="${color}" stroke="${C.ink}" stroke-width="2.5"/>
    <rect x="47" y="114" width="26" height="4" rx="2" fill="${C.line}"/>
    <rect x="52" y="70" width="16" height="10" fill="${C.ink}"/>
    <line x1="60" y1="22" x2="60" y2="9" stroke="${C.ink}" stroke-width="3"/>
    <rect x="55" y="-8" width="3.5" height="9" rx="1" fill="${C.ink}"/><rect x="61.5" y="-8" width="3.5" height="9" rx="1" fill="${C.ink}"/>
    <rect x="50" y="0" width="20" height="12" rx="3.5" fill="${color}" stroke="${C.ink}" stroke-width="2.5"/>
    <rect x="12" y="22" width="96" height="56" rx="22" fill="${color}" ${st}/>
    <rect x="22" y="31" width="76" height="38" rx="14" fill="${C.ink}"/>
    <g class="e-n" ${v('n')}><g class="blink"><rect x="40" y="41" width="11" height="18" rx="5.5" fill="${C.cream}"/><rect x="69" y="41" width="11" height="18" rx="5.5" fill="${C.cream}"/></g></g>
    <g class="e-h" ${v('h')}><path d="M38 56 Q45.5 41 53 56 M67 56 Q74.5 41 82 56" ${eye}/><circle cx="33" cy="60" r="3.5" fill="${C.red}" opacity=".8"/><circle cx="87" cy="60" r="3.5" fill="${C.red}" opacity=".8"/></g>
    <g class="e-x" ${v('x')}><path d="M39 43 L52 56 M52 43 L39 56 M68 43 L81 56 M81 43 L68 56" ${eye}/></g>
    <g class="e-s" ${v('s')}><path d="M37 45 L51 40 M69 40 L83 45" ${eye} stroke-width="3.5"/><circle cx="45" cy="54" r="4.5" fill="${C.cream}"/><circle cx="75" cy="54" r="4.5" fill="${C.cream}"/><path d="M90 40 q4 7 0 9 q-4 -2 0 -9z" fill="#9fd3e6"/></g>
    <g class="e-k" ${v('k')}><rect x="38" y="48" width="14" height="6" rx="3" fill="${C.cream}"/><rect x="67" y="48" width="14" height="6" rx="3" fill="${C.cream}"/></g>
    <g class="e-w" ${v('w')}><circle cx="45.5" cy="50" r="9" fill="none" stroke="${C.cream}" stroke-width="3.5"/><circle cx="74.5" cy="50" r="9" fill="none" stroke="${C.cream}" stroke-width="3.5"/><circle cx="45.5" cy="50" r="3.5" fill="${C.cream}"/><circle cx="74.5" cy="50" r="3.5" fill="${C.cream}"/></g>
  </g></g>`
}
// Place a robot so that its feet stand at (cx, base)
const at = (cx, base, inner, s = 1) => `<g transform="translate(${cx - 60 * s} ${base - 152 * s}) scale(${s})">${inner}</g>`

// A browser window; `body` is drawn in a content box w x (h - 30) below the title bar. off: text of the "not running" cover, or ''
function win(id, x, y, w, h, url, body, off = '', err = '') {
  return `<g id="${id}" transform="translate(${x} ${y})">
    <rect width="${w}" height="${h}" rx="8" fill="${C.paper}" stroke="${C.ink}" stroke-width="2.5"/>
    <path d="M0 30 V8 a8 8 0 0 1 8 -8 H${w - 8} a8 8 0 0 1 8 8 V30 Z" fill="${C.muted}" stroke="${C.ink}" stroke-width="2.5"/>
    <circle cx="16" cy="15" r="4.5" fill="${C.red}"/><circle cx="30" cy="15" r="4.5" fill="${C.orange}"/><circle cx="44" cy="15" r="4.5" fill="${C.line}"/>
    <rect x="58" y="7" width="${w - 70}" height="16" rx="8" fill="${C.paper}"/>
    <text class="url" x="68" y="19" font-family="JetBrains Mono" font-size="11" fill="${C.ink}">${url}</text>
    <g transform="translate(0 30)">${body(w)}</g>
    ${off ? `<g class="off"><rect x="1.5" y="31.5" width="${w - 3}" height="${h - 33}" fill="${C.muted}"/>
      <text x="${w / 2}" y="${h / 2 + 22}" text-anchor="middle" font-family="JetBrains Mono" font-size="14" fill="${C.grey}">${off}</text></g>` : ''}
    ${err ? `<g class="err"><rect x="22" y="${h / 2 - 14}" width="${w - 44}" height="58" rx="6" fill="${C.err}"/>
      ${err.split('|').map((t, i) => `<text x="${w / 2}" y="${h / 2 + 10 + i * 20}" text-anchor="middle" font-family="JetBrains Mono" font-weight="600" font-size="13.5" fill="#fff">${t}</text>`).join('')}</g>` : ''}
  </g>`
}

const shop = (w) => `
  <text x="16" y="28" font-family="Inter" font-weight="700" font-size="17" fill="${C.ink}">MUG &amp; CO</text>
  <text x="${w - 16}" y="28" text-anchor="end" font-family="Inter" font-size="12" fill="${C.ink}">cart (2)</text>
  ${[0, 1, 2].map(i => { const cw = (w - 52) / 3, x = 16 + i * (cw + 10)
    const art = [
      `<rect x="${x + cw / 2 - 16}" y="62" width="30" height="34" rx="5" fill="${C.orange}" stroke="${C.ink}" stroke-width="2"/><path d="M${x + cw / 2 + 14} 70 a9 9 0 0 1 0 18" fill="none" stroke="${C.ink}" stroke-width="3"/>`,
      `<path d="M${x + cw / 2 - 24} 94 v-16 q14 0 20 -10 l16 6 q4 8 14 10 v10 z" fill="${C.violet}" stroke="${C.ink}" stroke-width="2"/><rect x="${x + cw / 2 - 26}" y="92" width="52" height="6" rx="3" fill="${C.ink}"/>`,
      `<path d="M${x + cw / 2 - 12} 80 h24 l-4 18 h-16 z" fill="${C.red}" stroke="${C.ink}" stroke-width="2"/><path d="M${x + cw / 2} 80 q-18 -6 -14 -22 q14 4 14 22 q2 -18 16 -20 q2 16 -16 20" fill="${C.ok}" stroke="${C.ink}" stroke-width="2"/>`][i]
    return `<rect x="${x}" y="44" width="${cw}" height="150" rx="6" fill="${C.cream}" stroke="${C.line}" stroke-width="1.5"/>${art}
      <text x="${x + 10}" y="124" font-family="Inter" font-weight="600" font-size="12" fill="${C.ink}">${['Morning mug', 'Runner', 'Fern'][i]}</text>
      <text x="${x + 10}" y="142" font-family="JetBrains Mono" font-size="12" fill="${C.ink}">$${[18, 64, 25][i]}</text>
      <rect x="${x + 10}" y="152" width="${cw - 20}" height="22" rx="3" fill="${C.btn}"/><text x="${x + cw / 2}" y="167" text-anchor="middle" font-family="Inter" font-weight="600" font-size="11" fill="#fff">Add to cart</text>` }).join('')}`

const blog = (w) => `
  <rect x="16" y="14" width="${w - 32}" height="92" rx="6" fill="#d9d2ec"/>
  <circle cx="${w - 70}" cy="44" r="16" fill="${C.orange}"/>
  <path d="M16 106 L90 50 L150 96 L200 62 L${w - 16} 106 Z" fill="${C.violet}" opacity=".85"/>
  <text x="16" y="132" font-family="Inter" font-weight="700" font-size="18" fill="${C.ink}">Tiny Kitchen</text>
  <text x="16" y="150" font-family="Inter" font-size="12" fill="${C.grey}">Soup in 15 minutes · Dec 7</text>
  <rect x="16" y="162" width="${w - 60}" height="7" rx="3.5" fill="${C.line}"/><rect x="16" y="176" width="${w - 100}" height="7" rx="3.5" fill="${C.line}"/><rect x="16" y="190" width="${w - 140}" height="7" rx="3.5" fill="${C.line}"/>`

const crm = (w) => `
  <rect x="0" y="0" width="${w}" height="34" fill="${C.slate}"/><circle cx="22" cy="17" r="9" fill="${C.sky}"/>
  <text x="38" y="22" font-family="Inter" font-weight="600" font-size="13" fill="${C.cream}">Support bot · online</text>
  <rect x="16" y="48" width="190" height="34" rx="12" fill="${C.muted}"/><text x="28" y="70" font-family="Inter" font-size="12.5" fill="${C.ink}">Where is my order #1042?</text>
  <rect x="${w - 206}" y="92" width="190" height="34" rx="12" fill="${C.sky}"/><text x="${w - 194}" y="114" font-family="Inter" font-size="12.5" fill="#fff">Shipped today, arrives Fri</text>
  <rect x="16" y="136" width="120" height="34" rx="12" fill="${C.muted}"/><text x="28" y="158" font-family="Inter" font-size="12.5" fill="${C.ink}">Thank you!</text>
  <rect x="12" y="180" width="${w - 24}" height="22" rx="11" fill="none" stroke="${C.line}" stroke-width="1.5"/><text x="26" y="195" font-family="Inter" font-size="11" fill="${C.grey}">Type a message…</text>`

// A single loose dock (a port before Porter) and a project's block of ports (after Porter)
function dock(cx, label, lit = '') {
  return `<g><rect x="${cx - 80}" y="600" width="160" height="26" rx="13" fill="${C.slate}"/>
    ${lit ? `<rect x="${cx - 70}" y="603" width="140" height="6" rx="3" fill="${lit}"/>` : ''}
    <text x="${cx}" y="652" text-anchor="middle" font-family="JetBrains Mono" font-weight="600" font-size="22" fill="${C.ink}">:${label}</text></g>`
}
function block(x, w, color, label, litAt = []) {
  return `<g><rect x="${x}" y="600" width="${w}" height="26" rx="13" fill="${C.slate}"/>
    <rect x="${x + 10}" y="603" width="${w - 20}" height="5" rx="2.5" fill="${color}" opacity=".45"/>
    ${litAt.map(px => `<rect x="${px - 60}" y="603" width="120" height="6" rx="3" fill="${color}"/>`).join('')}
    <text x="${x + w / 2}" y="652" text-anchor="middle" font-family="JetBrains Mono" font-weight="600" font-size="19" fill="${C.ink}">${label}</text></g>`
}
function bubble(x, y, text, fill, color = C.cream, tail = 'left') {
  const w = text.length * 9.4 + 28, tx = tail === 'left' ? x + 18 : x + w - 30
  return `<g><rect x="${x}" y="${y}" width="${w}" height="38" rx="12" fill="${fill}"/><path d="M${tx} ${y + 37} l8 12 l8 -12 z" fill="${fill}"/>
    <text x="${x + 14}" y="${y + 25}" font-family="JetBrains Mono" font-weight="600" font-size="15.5" fill="${color}">${text}</text></g>`
}
// A terminal card an agent holds up: lines starting with "$ " are commands, the others answers
// With an id, line i is clipped by the rect #<id>-c<i> (class "type"), which the scene widens to type the line
function term(x, y, lines, tail = 'left', id = '') {
  const w = Math.max(...lines.map(l => l.length)) * 10.2 + 36, h = lines.length * 26 + 22
  const tx = tail === 'left' ? x + 24 : x + w - 40
  const clip = i => id ? `clip-path="url(#${id}-c${i})"` : ''
  return `<g>${id ? `<defs>${lines.map((l, i) => `<clipPath id="${id}-c${i}"><rect class="type" x="${x + 16}" y="${y + 12 + i * 26}" width="${l.length * 10.2 + 4}" height="26"/></clipPath>`).join('')}</defs>` : ''}
    <rect x="${x}" y="${y}" width="${w}" height="${h}" rx="10" fill="${C.dark}" stroke="${C.ink}" stroke-width="2"/>
    <path d="M${tx} ${y + h - 1} l9 13 l9 -13 z" fill="${C.dark}"/>
    ${lines.map((l, i) => `<text ${clip(i)} x="${x + 18}" y="${y + 32 + i * 26}" font-family="JetBrains Mono" font-weight="600" font-size="17" fill="${l.startsWith('$') ? '#dfe1e2' : '#6fc48f'}">${l}</text>`).join('')}</g>`
}
// The caption plate: ink plate with cream text; [[word]] is drawn in orange. Sized to the text after render (fitCaptions)
function cap(text, y = 668) {
  const parts = text.split(/(\[\[.*?\]\])/).filter(Boolean)
    .map(p => p.startsWith('[[') ? `<tspan fill="${C.orange}">${p.slice(2, -2)}</tspan>` : p).join('')
  return `<g class="cap"><rect class="plate" x="0" y="${y}" width="0" height="56" rx="6" fill="${C.ink}"/>
    <text x="640" y="${y + 38}" text-anchor="middle" font-family="Inter" font-weight="700" font-size="32" fill="${C.cream}">${parts}</text></g>`
}
function fitCaptions(root) {
  root.querySelectorAll('.cap').forEach(g => {
    const b = g.querySelector('text').getBBox(), r = g.querySelector('.plate')
    r.setAttribute('x', b.x - 28); r.setAttribute('width', b.width + 56)
  })
}
