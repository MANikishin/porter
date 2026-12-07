import wordmark from '../../../../assets/brand/porter-wordmark.svg?raw'
import { strings } from '@/lib/strings'

// The asset is the one source of the shape: a new wordmark is a swap of that file. It is inlined, not masked or put in
// an <img>, because it has two colours: the letters take currentColor and the bridges their own layer (.porter-accent,
// #82241f on every surface). The wrapper carries the accessible name, so the SVG's own label and title are hidden
// from the accessibility tree and from the hover tooltip; the file is the repository's own, never user input
const svg = wordmark
  .replace(/<title>[^<]*<\/title>/, '')
  .replace(/\s(role|aria-label)="[^"]*"/g, '')
  .replace('<svg ', '<svg aria-hidden="true" focusable="false" ')

export function Wordmark({ className }: { className?: string }) {
  return (
    <span
      role="img"
      aria-label={strings.header.wordmark}
      className={`inline-flex shrink-0 [&>svg]:h-full [&>svg]:w-auto ${className ?? ''}`}
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  )
}
