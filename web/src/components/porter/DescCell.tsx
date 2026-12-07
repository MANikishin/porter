import { useLayoutEffect, useState, type ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { blurAfterMouse } from '@/lib/focus'
import { isOpenClick, MAC } from '@/lib/platform'
import { cn } from 'cn'

// Сколько пикселей «вылезания» считать округлением, а не обрезкой: scrollWidth и clientWidth округляются по-разному
const SLACK_PX = 1

// Ячейка описания строки (колонка 1fr сетки). Ширина — по тексту (justify-self-start), но не шире колонки:
// пустое место справа принадлежит строке. Текст целиком влез — это просто текст: не кнопка, без aria-expanded и Tab.
// Обрезан — переключатель разворота без вида кнопки: одна строка с многоточием и полным текстом в title;
// развёрнуто — текст переносится, строка растёт вниз. Обрезан ли — ResizeObserver: смена ширины окна или текста.
// Щелчок всплывает к строке (у служб — выбор и лог); ⌘-клик — только открытие службы строкой, без разворота.
// Выделение протяжкой не переключает и не уходит к строке (ни выбора, ни лога) — развёрнутый текст можно скопировать;
// двойной щелчок — как два щелчка: первый переключает, второй (выделить слово) — нет. Enter и Space с клавиатуры
// переключают всегда, даже при выделенном в описании тексте.
// После щелчка мышью фокус снимается: следующий Enter — снова «лог выбранной»; с клавиатуры фокус остаётся.
// Enter на нём не доходит до «Enter — лог выбранной»: глобальный обработчик пропускает кнопки (App.tsx)
export function DescCell({ title, expanded, onExpand, children }: { title: string; expanded: boolean; onExpand: () => void; children: ReactNode }) {
  const [el, setEl] = useState<HTMLElement | null>(null)
  // Начальное — expanded: развёрнутое описание, созданное заново (фильтр спрятал строку и вернул), остаётся кнопкой
  // и при сворачивании с клавиатуры, пока замер не скажет иное, — иначе подмена на span уронила бы фокус
  const [cut, setCut] = useState(expanded)
  // Развёрнутый текст не меряем (он переносится); при сворачивании эффект перезапускается и меряет обрезанный.
  // useLayoutEffect: обрезанный текст становится переключателем до отрисовки, без кадра-«текста»
  useLayoutEffect(() => {
    if (!el || expanded) return
    const check = () => setCut(el.scrollWidth - el.clientWidth > SLACK_PX)
    check()
    const ro = new ResizeObserver(check)
    ro.observe(el)
    return () => ro.disconnect()
  }, [el, expanded, title])

  // cap-line: one 19 px line with the cap height centred (index.css); expanded, the text grows by whole 19 px lines
  // and its first line stays where the dot and the button are
  const base = 'cap-line block max-w-full min-w-0 justify-self-start font-sans select-text'
  if (!expanded && !cut) {
    return <span ref={setEl} data-testid="desc" title={title} className={cn(base, 'truncate')}>{children}</span>
  }
  return (
    <Button
      ref={setEl}
      data-testid="desc"
      variant="ghost"
      aria-expanded={expanded}
      title={title}
      onClick={(e) => {
        const node = e.currentTarget
        const sel = getSelection()
        // Только мышь (detail > 0): второй щелчок двойного или конец протяжки, выделившей текст в описании
        const selecting = e.detail > 1 || (e.detail > 0 && !!sel && !sel.isCollapsed && node.contains(sel.anchorNode))
        // Выделение — не щелчок по строке: не выбирает её и не открывает лог
        if (selecting) e.stopPropagation()
        // Страховка к замеру: свёрнутый и целиком влезший текст не разворачиваем (щелчок остаётся щелчком по строке)
        const fits = !expanded && node.scrollWidth - node.clientWidth <= SLACK_PX
        if (!isOpenClick(e, MAC) && !selecting && !fits) onExpand()
        blurAfterMouse(e)
      }}
      // Геометрия кнопки снята целиком: высота строки текста 19 px, без рамки, отступов и фона — строка остаётся 20 px;
      // px-0, not p-0: the block padding is cap-line's
      className={cn(
        base,
        'h-auto rounded-sm border-0 px-0 text-left text-[length:inherit] font-normal',
        'hover:bg-transparent aria-expanded:bg-transparent active:not-aria-[haspopup]:translate-y-0',
        expanded ? 'whitespace-normal wrap-break-word' : 'truncate',
      )}
    >
      {children}
    </Button>
  )
}
