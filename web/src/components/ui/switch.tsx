import * as React from "react"
import { cn } from "cn"
import { Switch as SwitchPrimitive } from "radix-ui"

// Вид Tech Spec: квадратный, тонкая линия вместо заливки; включён — акцент. Поведение и ARIA — Radix.
// Без расширенной зоны щелчка (after:-inset-*) из shadcn: в полосе 20 px она залезала на заголовок первой группы
// и перехватывала его щелчки; щёлкабельна подпись (Label htmlFor)
function Switch({
  className,
  size = "default",
  ...props
}: React.ComponentProps<typeof SwitchPrimitive.Root> & {
  size?: "sm" | "default"
}) {
  return (
    <SwitchPrimitive.Root
      data-slot="switch"
      data-size={size}
      className={cn(
        "peer group/switch relative inline-flex shrink-0 items-center rounded-sm border border-foreground p-px transition-colors outline-none focus-line aria-invalid:border-destructive data-[size=default]:h-[14px] data-[size=default]:w-[26px] data-[size=sm]:h-3 data-[size=sm]:w-[22px] data-checked:border-accent data-checked:bg-accent data-unchecked:bg-transparent data-disabled:cursor-not-allowed data-disabled:opacity-50",
        className
      )}
      {...props}
    >
      <SwitchPrimitive.Thumb
        data-slot="switch-thumb"
        className="pointer-events-none block rounded-[1px] transition-transform group-data-[size=default]/switch:size-2.5 group-data-[size=sm]/switch:size-2 data-checked:bg-background data-unchecked:bg-foreground data-unchecked:translate-x-0 group-data-[size=default]/switch:data-checked:translate-x-3 group-data-[size=sm]/switch:data-checked:translate-x-2.5"
      />
    </SwitchPrimitive.Root>
  )
}

export { Switch }
