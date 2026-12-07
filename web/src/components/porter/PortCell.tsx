import { blurAfterMouse } from '@/lib/focus'

// Ячейка порта строки (колонка 40 px сетки). Живой HTTP-порт — ссылка: обычная ссылка открывается вкладкой
// браузера и из установленного PWA. Щелчок по ней не всплывает — строка не выбирается и лог не открывается.
// После щелчка мышью (detail > 0) фокус снимается: следующий Enter — снова «лог выбранной», а не повторное открытие;
// с клавиатуры (Enter, detail 0) фокус остаётся на ссылке
// justify-self-start: кольцо фокуса и подчёркивание — по ширине номера, а не всей ячейки
export function PortCell({ port, url }: { port: number; url?: string }) {
  if (!url) return <span className="cap-line font-bold">{port}</span>
  return (
    <a
      href={url}
      target="_blank"
      rel="noopener noreferrer"
      onClick={(e) => (e.stopPropagation(), blurAfterMouse(e))}
      className="cap-line justify-self-start font-bold no-underline outline-none hover:underline focus-line"
    >
      {port}
    </a>
  )
}
