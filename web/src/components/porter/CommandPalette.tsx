import { Command, CommandDialog, CommandEmpty, CommandInput, CommandItem, CommandList } from '@/components/ui/command'
import type { Snapshot } from '@/lib/snapshot'
import { strings } from '@/lib/strings'

export function CommandPalette({ open, onOpenChange, snap, onPick }: { open: boolean; onOpenChange: (o: boolean) => void; snap: Snapshot; onPick: (key: string) => void }) {
  return (
    <CommandDialog open={open} onOpenChange={onOpenChange} title={strings.palette.title} description={strings.palette.description}>
      {/* CommandDialog этой версии shadcn не оборачивает детей в Command — контекст cmdk даём сами */}
      <Command>
        <CommandInput placeholder={strings.palette.placeholder} />
        <CommandList>
          <CommandEmpty>{strings.palette.empty}</CommandEmpty>
          {snap.services.map((s) => (
            <CommandItem key={s.key} value={`${s.port} ${s.key} ${s.title} ${s.pid ?? ''}`} onSelect={() => (onPick(s.key), onOpenChange(false))}>
              <span className="w-10 font-bold">{s.port}</span>{s.key}
            </CommandItem>
          ))}
        </CommandList>
      </Command>
    </CommandDialog>
  )
}
