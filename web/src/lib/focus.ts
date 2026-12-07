import type { MouseEvent } from 'react'

// Chrome оставляет фокус на кнопке и ссылке после щелчка мышью, и следующий Enter нажал бы её снова
// вместо «лог выбранной строки». Поэтому после щелчка мышью (detail > 0) фокус снимается;
// с клавиатуры (Enter/Space — detail 0) остаётся. :focus-visible тут не помощник: после первой же клавиши
// он срабатывает и на кнопке, сфокусированной мышью
export function blurAfterMouse(e: MouseEvent<HTMLElement>) {
  if (e.detail > 0) e.currentTarget.blur()
}
